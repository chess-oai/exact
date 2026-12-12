//! Expanded value extent tracking for the expression VM: bounds node count,
//! string bytes, and nesting depth without re-walking shared allocations.

use super::{Trap, MAX_VALUE_BYTES, MAX_VALUE_DEPTH, MAX_VALUE_NODES};
use exact_plan::Value;
use std::rc::Rc;

/// Only extents at least this large are remembered: smaller ones cost less
/// to walk again than to look up.
const REMEMBERED: u64 = 64;

/// A value's expanded extent: its values (a shared one counted once per
/// place), their string bytes, and how deep below it they nest.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Extent {
    pub(super) nodes: u64,
    pub(super) bytes: u64,
    pub(super) depth: u32,
}

impl Extent {
    fn scalar(v: &Value) -> Option<Extent> {
        match v {
            Value::List(_) | Value::Record(_) | Value::Option(Some(_)) => None,
            v if v.is_str() => Some(Extent {
                nodes: 1,
                bytes: v.text_len() as u64,
                depth: 0,
            }),
            _ => Some(Extent {
                nodes: 1,
                ..Extent::default()
            }),
        }
    }

    pub(super) fn check(self, pc: usize) -> Result<Extent, Trap> {
        if self.depth > MAX_VALUE_DEPTH {
            Err(Trap::ValueTooDeep { pc })
        } else if self.nodes > MAX_VALUE_NODES || self.bytes > MAX_VALUE_BYTES {
            Err(Trap::ValueTooLarge { pc })
        } else {
            Ok(self)
        }
    }

    /// Add `part` as one child of a value being built.
    pub(super) fn with(mut self, part: Extent, pc: usize) -> Result<Extent, Trap> {
        self.nodes += part.nodes;
        self.bytes += part.bytes;
        self.depth = self.depth.max(part.depth + 1);
        self.check(pc)
    }
}

/// The extents of the lists, records and options one evaluation met, by
/// allocation, so building from shared parts costs the parts' count and not
/// their expansion. Each entry pins its value: an address cannot be reused
/// for another while it is remembered.
#[derive(Default)]
pub(super) struct Extents(pub(super) exact_kernel::id::IdMap<usize, (Value, Extent)>);

impl Extents {
    fn key(v: &Value) -> Option<usize> {
        match v {
            Value::List(items) | Value::Record(items) => Some(items.addr()),
            Value::Option(Some(inner)) => Some(Rc::as_ptr(inner) as usize),
            _ => None,
        }
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// The extent of `v`, walked only if this evaluation has not measured
    /// that allocation, and only as far as the bounds.
    pub(super) fn of(&mut self, v: &Value, pc: usize) -> Result<Extent, Trap> {
        if let Some(e) = Extent::scalar(v) {
            return e.check(pc);
        }
        let key = Self::key(v);
        if let Some((_, e)) = key.and_then(|k| self.0.get(&k)) {
            return Ok(*e);
        }
        let mut total = Extent::default();
        measure(v, 0, &mut total, pc)?;
        self.remember(v, total);
        Ok(total)
    }

    /// The extent of a list or record of `items`.
    pub(super) fn built(&mut self, items: &[Value], pc: usize) -> Result<Extent, Trap> {
        let mut e = Extent {
            nodes: 1,
            ..Extent::default()
        };
        for item in items {
            e = e.with(self.of(item, pc)?, pc)?;
        }
        Ok(e)
    }

    pub(super) fn remember(&mut self, v: &Value, e: Extent) {
        if e.nodes >= REMEMBERED {
            if let Some(k) = Self::key(v) {
                self.0.insert(k, (v.clone(), e));
            }
        }
    }
}

/// Count `v`, `depth` below where the walk began, into `total`; stops at the
/// first bound passed, so neither its time nor its recursion outgrows them.
fn measure(v: &Value, depth: u32, total: &mut Extent, pc: usize) -> Result<(), Trap> {
    #[cfg(test)]
    MEASURED.with(|m| m.set(m.get() + 1));
    total.depth = total.depth.max(depth);
    // A `Some` is not a value of its own (LLP 1090 D2), only a level.
    if let Value::Option(Some(inner)) = v {
        total.check(pc)?;
        return measure(inner, depth + 1, total, pc);
    }
    total.nodes += 1;
    match v {
        v if v.is_str() => total.bytes += v.text_len() as u64,
        Value::List(items) | Value::Record(items) => {
            total.check(pc)?;
            for item in items.iter() {
                measure(item, depth + 1, total, pc)?;
            }
        }
        _ => {}
    }
    total.check(pc).map(|_| ())
}

#[cfg(test)]
thread_local! {
    /// Values `measure` walked on this thread: sizing, counted.
    pub(super) static MEASURED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
