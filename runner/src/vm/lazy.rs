//! Lazy persistent-list dispatch around [`crate::machine::step`].
//!
//! When an expression loads a keyed resource family backed by a [`Held`]
//! [`crate::held::LazyList`], reads of `.length`, `.isEmpty`, `.first`, and
//! `.at(idx)` (including through locals and conditional index expressions)
//! query the persistent list directly without materializing a flat
//! [`Value::List`]. Any operation that needs a flat list materializes the
//! operand into its stack slot first and delegates to [`crate::machine::exec`],
//! preserving exact trap program counters, store provenance, and accounting.

use super::{owned, Run};
use crate::held::Held;
use crate::machine::{self, Host, Machine, Trap};
use exact_plan::{Opcode, Stdlib, Value};

/// Materialize any lazy entries at stack positions `>= from` into `m.stack`.
#[inline]
fn materialize_from(
    m: &mut Machine<Value, super::Extent>,
    lazy_stack: &mut Vec<(usize, Held)>,
    from: usize,
    plan: &exact_plan::Plan,
) {
    while let Some(&(pos, _)) = lazy_stack.last() {
        if pos < from {
            break;
        }
        let (pos, held) = lazy_stack.pop().expect("checked");
        debug_assert!(pos < m.stack.len());
        m.stack[pos] = held.read(plan);
    }
}

/// Evaluate `.length`, `.isEmpty`, `.first`, or `.at(idx)` directly against a
/// lazy [`Held::list`] on top of the call's argument slice `m.stack[at..]`.
fn try_lazy_call(
    f: u64,
    at: usize,
    m: &Machine<Value, super::Extent>,
    lazy_stack: &mut Vec<(usize, Held)>,
) -> Option<Value> {
    match Stdlib::from_wire(f as u8)? {
        Stdlib::Length => {
            if lazy_stack.last().is_some_and(|&(p, _)| p == at) {
                let (_, held) = lazy_stack.pop().expect("checked");
                let len = held.list().expect("lazy list").len();
                return Some(Value::Number(len as f64));
            }
        }
        Stdlib::IsEmpty => {
            if lazy_stack.last().is_some_and(|&(p, _)| p == at) {
                let (_, held) = lazy_stack.pop().expect("checked");
                let empty = held.list().expect("lazy list").is_empty();
                return Some(Value::Bool(empty));
            }
        }
        Stdlib::First => {
            if lazy_stack.last().is_some_and(|&(p, _)| p == at) {
                let (_, held) = lazy_stack.pop().expect("checked");
                return Some(held.list().expect("lazy list").first());
            }
        }
        Stdlib::At => {
            // Top lazy entry must be arg 0 (`at`), ensuring arg 1 (`at + 1`)
            // is a real `Value` rather than a lazy placeholder.
            if lazy_stack.last().is_some_and(|&(p, _)| p == at) {
                if let Value::Number(idx) = m.stack[at + 1] {
                    let (_, held) = lazy_stack.pop().expect("checked");
                    return Some(held.list().expect("lazy list").at(idx));
                }
            }
        }
        _ => {}
    }
    None
}

/// Lowest stack slot index that `op` reads or swaps; any lazy entry at or
/// above this index must be materialized before delegating to `machine::exec`.
#[inline]
fn stack_floor(op: Opcode, a0: u64, a1: u64, a2: u64, depth: usize) -> usize {
    match op {
        Opcode::Number
        | Opcode::Bool
        | Opcode::Str
        | Opcode::None
        | Opcode::Unit
        | Opcode::LoadSlot
        | Opcode::LoadDerive
        | Opcode::LoadResource
        | Opcode::LoadParam
        | Opcode::LoadIndex
        | Opcode::LoadItem
        | Opcode::LoadBound
        | Opcode::LoadLocal
        | Opcode::DropLocal
        | Opcode::Jump
        | Opcode::Refresh
        | Opcode::PendingResource
        | Opcode::FailedResource
        | Opcode::CurrentResource
        | Opcode::FailureResource
        | Opcode::FailedMutation
        | Opcode::FailureMutation
        | Opcode::PendingMutation => depth,
        Opcode::Some
        | Opcode::Field
        | Opcode::Neg
        | Opcode::Not
        | Opcode::JumpIfFalse
        | Opcode::JumpIfNone
        | Opcode::Unwrap
        | Opcode::StoreSlot
        | Opcode::Pop
        | Opcode::BindLocal
        | Opcode::Return => depth.saturating_sub(1),
        Opcode::Add
        | Opcode::Sub
        | Opcode::Mul
        | Opcode::Div
        | Opcode::Rem
        | Opcode::Lt
        | Opcode::Le
        | Opcode::Gt
        | Opcode::Ge
        | Opcode::Eq
        | Opcode::Ne
        | Opcode::Concat => depth.saturating_sub(2),
        Opcode::List => depth.saturating_sub(a0 as usize),
        Opcode::NativeProps => depth.saturating_sub((a0 as usize).saturating_mul(2)),
        Opcode::Command => depth.saturating_sub(a1 as usize),
        Opcode::Send => depth.saturating_sub(a2 as usize),
        Opcode::Record | Opcode::Map | Opcode::Filter | Opcode::Call | Opcode::CallFn => {
            unreachable!("handled directly in lazy::run")
        }
    }
}

/// Result of evaluating a body under [`run_with`]: either a materialized
/// [`Value`] or an unmaterialized [`Held`] persistent list returned from a
/// `CallFn` helper.
pub(super) enum LazyValue {
    Value(Value),
    Lazy(Held),
}

/// Step `m` until it returns a value or traps, serving `.length`, `.isEmpty`,
/// `.first`, and `.at(idx)` directly from [`Held::list`] when possible.
pub(super) fn run(
    host: &mut Run<'_, '_>,
    m: &mut Machine<Value, super::Extent>,
) -> Result<Value, Trap> {
    match run_with(host, m, Vec::new(), false)? {
        LazyValue::Value(v) => Ok(v),
        LazyValue::Lazy(held) => Ok(held.read(host.env.plan)),
    }
}

/// Step a `CallFn` body with `lazy_locals` carried from its caller's local
/// window, preserving lazy list returns to the caller without materializing.
pub(super) fn run_fn(
    host: &mut Run<'_, '_>,
    m: &mut Machine<Value, super::Extent>,
    lazy_locals: Vec<(usize, Held)>,
) -> Result<LazyValue, Trap> {
    run_with(host, m, lazy_locals, true)
}

fn run_with(
    host: &mut Run<'_, '_>,
    m: &mut Machine<Value, super::Extent>,
    mut lazy_locals: Vec<(usize, Held)>,
    allow_lazy_return: bool,
) -> Result<LazyValue, Trap> {
    if host.constant && host.observer.is_none() && lazy_locals.is_empty() {
        return machine::run(host, m).map(LazyValue::Value);
    }
    let mut lazy_stack: Vec<(usize, Held)> = Vec::new();
    let mut lazy_callers: Vec<Vec<(usize, Held)>> = Vec::new();
    loop {
        let cb_len = m.callbacks.len();
        if cb_len > 0 && m.pos == m.callbacks[cb_len - 1].end {
            if !lazy_stack.is_empty() {
                materialize_from(m, &mut lazy_stack, 0, host.env.plan);
            }
            let cb_locals = m.callbacks[cb_len - 1].locals;
            if let Some(v) = machine::step(host, m)? {
                return Ok(LazyValue::Value(v));
            }
            if m.callbacks.len() < cb_len {
                lazy_stack = lazy_callers
                    .pop()
                    .expect("lazy_callers stays balanced with m.callbacks");
                debug_assert!(lazy_stack.last().is_none_or(|&(p, _)| p < m.stack.len()));
            }
            debug_assert_eq!(lazy_callers.len(), m.callbacks.len());
            debug_assert!(lazy_locals.last().is_none_or(|&(p, _)| p < cb_locals));
            continue;
        }
        let Some((ins, next)) = host.fetch(m.pos)? else {
            return Err(Trap::NoResult);
        };
        m.pos = next;
        let pc = ins.pc;
        let a0 = ins.args[0];
        match ins.op {
            Opcode::LoadResource => {
                let resource = a0 as usize;
                if owned(host.env, resource, pc)?.is_none() {
                    if let Some(Some(held)) = host.env.resources.get(resource) {
                        if held.list().is_some() {
                            host.out.store_dependent |= host
                                .env
                                .store_dependent_resources
                                .get(resource)
                                .copied()
                                .unwrap_or(false);
                            let slot = m.stack.len();
                            m.stack.push(Value::Unit);
                            lazy_stack.push((slot, held.clone()));
                            debug_assert!(lazy_stack.windows(2).all(|w| w[0].0 < w[1].0));
                            continue;
                        }
                    }
                }
            }
            Opcode::Pop if !lazy_stack.is_empty() => {
                if lazy_stack
                    .last()
                    .is_some_and(|&(pos, _)| !m.stack.is_empty() && pos == m.stack.len() - 1)
                {
                    lazy_stack.pop();
                    m.stack.pop();
                    continue;
                }
            }
            Opcode::BindLocal if !lazy_stack.is_empty() => {
                if lazy_stack
                    .last()
                    .is_some_and(|&(pos, _)| !m.stack.is_empty() && pos == m.stack.len() - 1)
                {
                    let (_, held) = lazy_stack.pop().expect("checked");
                    m.stack.pop();
                    let lpos = m.locals.len();
                    m.locals.push(Value::Unit);
                    lazy_locals.push((lpos, held));
                    debug_assert!(lazy_locals.windows(2).all(|w| w[0].0 < w[1].0));
                    continue;
                }
            }
            Opcode::LoadLocal if !lazy_locals.is_empty() => {
                let idx = a0 as usize;
                if let Ok(k) = lazy_locals.binary_search_by_key(&idx, |&(p, _)| p) {
                    let held = lazy_locals[k].1.clone();
                    let slot = m.stack.len();
                    m.stack.push(Value::Unit);
                    lazy_stack.push((slot, held));
                    debug_assert!(lazy_stack.windows(2).all(|w| w[0].0 < w[1].0));
                    continue;
                }
            }
            Opcode::DropLocal if !lazy_locals.is_empty() => {
                let cb_ok = cb_len == 0 || m.locals.len() > m.callbacks[cb_len - 1].locals + 2;
                if cb_ok
                    && lazy_locals.last().is_some_and(|&(lpos, _)| {
                        !m.locals.is_empty() && lpos == m.locals.len() - 1
                    })
                {
                    lazy_locals.pop();
                    m.locals.pop();
                    continue;
                }
            }
            Opcode::Record if !lazy_stack.is_empty() => {
                let n = host.record_len(a0, pc)?;
                let from = m.stack.len().saturating_sub(n);
                materialize_from(m, &mut lazy_stack, from, host.env.plan);
            }
            Opcode::Map | Opcode::Filter => {
                if !lazy_stack.is_empty() {
                    let from = m.stack.len().saturating_sub(1);
                    materialize_from(m, &mut lazy_stack, from, host.env.plan);
                }
                if let Some(v) = machine::exec(host, m, ins)? {
                    return Ok(LazyValue::Value(v));
                }
                if m.callbacks.len() > cb_len {
                    lazy_callers.push(std::mem::take(&mut lazy_stack));
                }
                debug_assert_eq!(lazy_callers.len(), m.callbacks.len());
                continue;
            }
            Opcode::CallFn => {
                let callee_lazy = if !lazy_locals.is_empty() {
                    let base = ins.args[1] as usize;
                    let arity = usize::try_from(a0)
                        .ok()
                        .filter(|&id| id < host.env.plan.fn_count())
                        .map(|id| host.env.plan.fn_row(exact_plan::FnsId(id as u32)).arity as usize)
                        .unwrap_or(0);
                    if let Some(end) = base.checked_add(arity) {
                        lazy_locals
                            .iter()
                            .filter(|&&(lpos, _)| {
                                lpos >= base && lpos < end && lpos < m.locals.len()
                            })
                            .map(|(lpos, held)| (lpos - base, held.clone()))
                            .collect()
                    } else {
                        Vec::new()
                    }
                } else {
                    Vec::new()
                };
                match host.call_fn_lazy(a0, ins.args[1], &m.locals, callee_lazy, pc)? {
                    LazyValue::Value(v) => m.stack.push(v),
                    LazyValue::Lazy(held) => {
                        let slot = m.stack.len();
                        m.stack.push(Value::Unit);
                        lazy_stack.push((slot, held));
                        debug_assert!(lazy_stack.windows(2).all(|w| w[0].0 < w[1].0));
                    }
                }
                continue;
            }
            Opcode::Return if allow_lazy_return && !lazy_stack.is_empty() => {
                if m.callbacks.is_empty()
                    && lazy_stack
                        .last()
                        .is_some_and(|&(pos, _)| !m.stack.is_empty() && pos == m.stack.len() - 1)
                {
                    let (_, held) = lazy_stack.pop().expect("checked");
                    m.stack.pop();
                    return Ok(LazyValue::Lazy(held));
                }
                materialize_from(
                    m,
                    &mut lazy_stack,
                    m.stack.len().saturating_sub(1),
                    host.env.plan,
                );
            }
            Opcode::Call if !lazy_stack.is_empty() => {
                let arity = host.arity(a0, pc)?;
                if m.stack.len() >= arity {
                    let at = m.stack.len() - arity;
                    if lazy_stack.last().is_some_and(|&(p, _)| p >= at) {
                        if let Some(value) = try_lazy_call(a0, at, m, &mut lazy_stack) {
                            m.stack.truncate(at);
                            m.stack.push(value);
                            continue;
                        }
                        materialize_from(m, &mut lazy_stack, at, host.env.plan);
                    }
                }
            }
            op if !lazy_stack.is_empty() => {
                let from = stack_floor(op, a0, ins.args[1], ins.args[2], m.stack.len());
                materialize_from(m, &mut lazy_stack, from, host.env.plan);
            }
            _ => {}
        }
        if let Some(v) = machine::exec(host, m, ins)? {
            return Ok(LazyValue::Value(v));
        }
    }
}
