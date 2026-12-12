//! A settled resource's value, as the runner holds it and expressions read it.
//!
//! A resource that took its compiled value (LLP 1038 D5) holds what the
//! runner decoded from the plan's bytes. Once nothing outside the runner
//! holds that decoded object — a live tick replaced it on screen, or the
//! source adopted it (LLP 1027 D11) and answers its edits another way —
//! the copy is released: the plan's bytes stay in the executable, and a
//! later read decodes them again. Every holder inside the runner (the
//! settled state, the values expressions read, the tree's last inputs)
//! shares one cell, so "nothing else holds it" is one reference count.
//!
//! A value an expression had to decode again is kept from then on: a reader
//! that reads it and keeps nothing would otherwise decode it on every
//! evaluation. A read for inspection (the agent's `state`, a reload's carry,
//! a checkpoint) decodes into the cell and is released again after the next
//! update.

use exact_plan::{Bytes, Items, Plan, Value};
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

#[cfg(test)]
thread_local! {
    static COPIED_ELEMENTS: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn reset_copied_elements() {
    COPIED_ELEMENTS.with(|c| c.set(0));
}

#[cfg(test)]
pub(crate) fn take_copied_elements() -> usize {
    COPIED_ELEMENTS.with(|c| c.replace(0))
}

#[cfg(test)]
fn count_copied_elements(n: usize) {
    COPIED_ELEMENTS.with(|c| c.set(c.get() + n));
}

/// Branching factor of [`LazyList`]'s persistent radix tree: patching one
/// position clones at most one leaf of `LEAF_CAP` values plus `log_16(N)`
/// internal pointer nodes.
pub(crate) const LAZY_LIST_LEAF_CAP: usize = 16;
const LAZY_LIST_SHIFT: u32 = 4;
const LAZY_LIST_MASK: usize = LAZY_LIST_LEAF_CAP - 1;

#[derive(Clone, Debug)]
enum ListNode {
    Leaf(Rc<Vec<Value>>),
    Branch(Rc<Vec<ListNode>>),
}

/// Structurally shared persistent list for keyed resource families: single-key
/// updates copy at most one `LAZY_LIST_LEAF_CAP` leaf and its path to the root,
/// deferring flat [`Value::List`] materialization until a reader demands it.
#[derive(Clone, Debug)]
pub(crate) struct LazyList {
    len: usize,
    shift: u32,
    root: ListNode,
}

impl LazyList {
    /// Build a persistent list by moving `items` into leaves without cloning.
    pub(crate) fn from_vec(mut items: Vec<Value>) -> Self {
        let len = items.len();
        if len == 0 {
            return Self {
                len: 0,
                shift: 0,
                root: ListNode::Leaf(Rc::new(Vec::new())),
            };
        }
        let mut nodes: Vec<ListNode> = Vec::with_capacity(len.div_ceil(LAZY_LIST_LEAF_CAP));
        let mut drain = items.drain(..);
        loop {
            let chunk: Vec<Value> = drain.by_ref().take(LAZY_LIST_LEAF_CAP).collect();
            if chunk.is_empty() {
                break;
            }
            nodes.push(ListNode::Leaf(Rc::new(chunk)));
        }
        let mut shift = 0u32;
        while nodes.len() > 1 {
            let mut parents: Vec<ListNode> =
                Vec::with_capacity(nodes.len().div_ceil(LAZY_LIST_LEAF_CAP));
            {
                let mut drain = nodes.drain(..);
                loop {
                    let chunk: Vec<ListNode> = drain.by_ref().take(LAZY_LIST_LEAF_CAP).collect();
                    if chunk.is_empty() {
                        break;
                    }
                    parents.push(ListNode::Branch(Rc::new(chunk)));
                }
            }
            nodes = parents;
            shift += LAZY_LIST_SHIFT;
        }
        Self {
            len,
            shift,
            root: nodes.pop().expect("non-empty"),
        }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// First element as `option<T>` without materializing a flat [`Value::List`].
    #[inline]
    pub(crate) fn first(&self) -> Value {
        self.get(0)
            .cloned()
            .map_or(Value::Option(None), Value::some)
    }

    /// `Array.prototype.at` indexing over the persistent list without
    /// materializing a flat [`Value::List`] (matches `stdlib::call` for `Stdlib::At`).
    #[inline]
    pub(crate) fn at(&self, index: f64) -> Value {
        let i = if index.is_nan() { 0.0 } else { index.trunc() };
        let len = self.len as f64;
        let pos = if i < 0.0 { len + i } else { i };
        if (0.0..len).contains(&pos) {
            Value::some(self.get(pos as usize).expect("in bounds").clone())
        } else {
            Value::Option(None)
        }
    }

    #[inline]
    pub(crate) fn get(&self, idx: usize) -> Option<&Value> {
        if idx >= self.len {
            return None;
        }
        let mut node = &self.root;
        let mut shift = self.shift;
        while shift > 0 {
            let ListNode::Branch(children) = node else {
                unreachable!("LazyList shift > 0 must be Branch");
            };
            node = &children[(idx >> shift) & LAZY_LIST_MASK];
            shift -= LAZY_LIST_SHIFT;
        }
        let ListNode::Leaf(items) = node else {
            unreachable!("LazyList shift == 0 must be Leaf");
        };
        Some(&items[idx & LAZY_LIST_MASK])
    }

    /// Return a new list with `updates` applied, sharing all untouched chunks.
    pub(crate) fn patched(&self, updates: &[(usize, Value)]) -> Self {
        let mut out = self.clone();
        for &(idx, ref val) in updates {
            assert!(
                idx < out.len,
                "LazyList::patched index {idx} out of bounds (len {})",
                out.len
            );
            patch_node(&mut out.root, out.shift, idx, val.clone());
        }
        out
    }

    #[inline]
    pub(crate) fn ptr_eq(a: &Self, b: &Self) -> bool {
        a.len == b.len && a.shift == b.shift && node_ptr_eq(&a.root, &b.root)
    }

    /// Structural equivalence against another `LazyList`, skipping shared subtrees.
    pub(crate) fn equivalent(&self, other: &Self) -> bool {
        if self.len != other.len {
            return false;
        }
        debug_assert_eq!(self.shift, other.shift);
        nodes_equivalent(&self.root, &other.root)
    }

    /// Structural equivalence against a materialized [`Value::List`].
    pub(crate) fn equivalent_value(&self, other: &Value) -> bool {
        let Value::List(items) = other else {
            return false;
        };
        if self.len != items.len() {
            return false;
        }
        let mut offset = 0usize;
        node_equivalent_slice(&self.root, items, &mut offset) && offset == self.len
    }

    /// Materialize the flat [`Value::List`] once when a reader demands it.
    pub(crate) fn to_value(&self) -> Value {
        let mut out = Vec::with_capacity(self.len);
        collect_node(&self.root, &mut out);
        debug_assert_eq!(out.len(), self.len);
        #[cfg(test)]
        count_copied_elements(out.len());
        Value::list(out)
    }
}

fn patch_node(node: &mut ListNode, shift: u32, idx: usize, val: Value) {
    if shift == 0 {
        let ListNode::Leaf(items) = node else {
            unreachable!("LazyList shift == 0 must be Leaf");
        };
        #[cfg(test)]
        let will_clone = Rc::strong_count(items) > 1;
        let vec = Rc::make_mut(items);
        #[cfg(test)]
        if will_clone {
            count_copied_elements(vec.len());
        }
        vec[idx & LAZY_LIST_MASK] = val;
        return;
    }
    let ListNode::Branch(children) = node else {
        unreachable!("LazyList shift > 0 must be Branch");
    };
    let vec = Rc::make_mut(children);
    patch_node(
        &mut vec[(idx >> shift) & LAZY_LIST_MASK],
        shift - LAZY_LIST_SHIFT,
        idx,
        val,
    );
}

fn node_ptr_eq(a: &ListNode, b: &ListNode) -> bool {
    match (a, b) {
        (ListNode::Leaf(x), ListNode::Leaf(y)) => Rc::ptr_eq(x, y),
        (ListNode::Branch(x), ListNode::Branch(y)) => Rc::ptr_eq(x, y),
        _ => false,
    }
}

fn nodes_equivalent(a: &ListNode, b: &ListNode) -> bool {
    match (a, b) {
        (ListNode::Leaf(x), ListNode::Leaf(y)) => {
            Rc::ptr_eq(x, y)
                || (x.len() == y.len()
                    && x.iter()
                        .zip(y.iter())
                        .all(|(u, v)| crate::compare::equivalent(u, v)))
        }
        (ListNode::Branch(x), ListNode::Branch(y)) => {
            Rc::ptr_eq(x, y)
                || (x.len() == y.len()
                    && x.iter().zip(y.iter()).all(|(u, v)| nodes_equivalent(u, v)))
        }
        _ => false,
    }
}

fn node_equivalent_slice(node: &ListNode, slice: &[Value], offset: &mut usize) -> bool {
    match node {
        ListNode::Leaf(items) => {
            for item in items.iter() {
                if !crate::compare::equivalent(item, &slice[*offset]) {
                    return false;
                }
                *offset += 1;
            }
            true
        }
        ListNode::Branch(children) => children
            .iter()
            .all(|child| node_equivalent_slice(child, slice, offset)),
    }
}

fn collect_node(node: &ListNode, out: &mut Vec<Value>) {
    match node {
        ListNode::Leaf(items) => out.extend(items.iter().cloned()),
        ListNode::Branch(children) => {
            for child in children.iter() {
                collect_node(child, out);
            }
        }
    }
}

/// A settled resource's value: decoded, compiled and released to the plan's
/// bytes, or a deferred structurally shared list.
#[derive(Clone, Debug)]
pub struct Held(Rc<Inner>);

#[derive(Debug)]
struct Inner {
    /// Empty when released (`compiled`) or deferred (`list`).
    value: OnceCell<Value>,
    /// The plan's bytes this value decodes from, when it is the resource's
    /// compiled value.
    compiled: Option<Bytes>,
    /// Persistent chunked list for keyed resource families; materialized into
    /// `value` only when a reader calls [`Held::get`] or [`Held::read`].
    list: Option<LazyList>,
    /// An expression decoded it again after a release: kept from then on.
    kept: Cell<bool>,
}

impl Held {
    /// A value that is not the plan's (an answer, a carried or kept one).
    pub fn new(value: Value) -> Held {
        Held::with(value, None)
    }

    /// The plan's compiled value, decoded from `bytes`.
    pub fn compiled(value: Value, bytes: Bytes) -> Held {
        Held::with(value, Some(bytes))
    }

    /// A keyed resource family's structurally shared list, materialized into a
    /// flat [`Value::List`] only when a reader asks for it.
    pub(crate) fn lazy_list(list: LazyList) -> Held {
        Held(Rc::new(Inner {
            value: OnceCell::new(),
            compiled: None,
            list: Some(list),
            kept: Cell::new(false),
        }))
    }

    /// The persistent list backing this cell, if it holds one.
    #[inline]
    pub(crate) fn list(&self) -> Option<&LazyList> {
        self.0.list.as_ref()
    }

    /// Pointer identity of the backing cell (for fast unchanged-value checks).
    #[inline]
    pub(crate) fn ptr_eq(&self, other: &Held) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    fn with(value: Value, compiled: Option<Bytes>) -> Held {
        Held(Rc::new(Inner {
            value: OnceCell::from(value),
            compiled,
            list: None,
            kept: Cell::new(false),
        }))
    }

    /// The value, decoded again from `plan` or materialized from its
    /// [`LazyList`] when deferred.
    pub fn get(&self, plan: &Plan) -> &Value {
        self.0.value.get_or_init(|| {
            if let Some(list) = &self.0.list {
                return list.to_value();
            }
            let bytes = self
                .0
                .compiled
                .expect("only a compiled or lazy-list value is deferred");
            Value::from_bytes(plan.bytes(bytes))
                .expect("a compiled value decodes as it did when it settled")
        })
    }

    /// What an expression reads: [`Held::get`], and a value decoded again
    /// for it is kept from then on.
    pub fn read(&self, plan: &Plan) -> Value {
        if self.0.compiled.is_some() && self.0.value.get().is_none() {
            self.0.kept.set(true);
        }
        self.get(plan).clone()
    }

    /// The value, if it is decoded now.
    pub fn decoded(&self) -> Option<&Value> {
        self.0.value.get()
    }

    /// Whether this is the plan's compiled value.
    pub fn is_compiled(&self) -> bool {
        self.0.compiled.is_some()
    }

    /// Whether `a` and `b` are the same value for every reader: one cell,
    /// the same compiled bytes, the same persistent list root, or the same
    /// object ([`crate::compare::same`]).
    pub fn same(a: &Held, b: &Held) -> bool {
        Rc::ptr_eq(&a.0, &b.0)
            || (a.0.compiled.is_some() && a.0.compiled == b.0.compiled)
            || matches!((&a.0.list, &b.0.list), (Some(x), Some(y)) if LazyList::ptr_eq(x, y))
            || matches!((a.decoded(), b.decoded()), (Some(x), Some(y)) if crate::compare::same(x, y))
    }

    /// Whether `a` and `b` are indistinguishable to every expression:
    /// [`Held::same`], structurally equivalent lists, or decoded and
    /// [`crate::compare::equivalent`].
    pub fn equivalent(a: &Held, b: &Held) -> bool {
        if Held::same(a, b) {
            return true;
        }
        match (&a.0.list, &b.0.list) {
            (Some(x), Some(y)) => x.equivalent(y),
            (Some(x), None) => b.decoded().is_some_and(|y| x.equivalent_value(y)),
            (None, Some(y)) => a.decoded().is_some_and(|x| y.equivalent_value(x)),
            (None, None) => matches!(
                (a.decoded(), b.decoded()),
                (Some(x), Some(y)) if crate::compare::equivalent(x, y)
            ),
        }
    }

    /// The released form of a compiled value no one outside this cell
    /// holds, to put in place of every copy of this one; `None` when it
    /// is not compiled, already released, kept, or still held elsewhere.
    pub fn released(&self) -> Option<Held> {
        let compiled = self.0.compiled?;
        if self.0.kept.get() || !self.0.value.get().is_some_and(sole) {
            return None;
        }
        Some(Held(Rc::new(Inner {
            value: OnceCell::new(),
            compiled: Some(compiled),
            list: None,
            kept: Cell::new(false),
        })))
    }
}

/// Whether this cell's is the only reference to `value`'s allocation, so
/// dropping it frees the value. A scalar, and inline text, has nothing to
/// free.
fn sole(value: &Value) -> bool {
    match value {
        v @ exact_plan::str_value!() => v.str_strong_count() == Some(1),
        Value::List(items) | Value::Record(items) => Items::strong_count(items) == 1,
        Value::Option(Some(inner)) => Rc::strong_count(inner) == 1,
        Value::Number(_) | Value::Bool(_) | Value::Unit | Value::Option(None) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_plan::builder::PlanBuilder;

    fn plan_with(value: &Value) -> (Plan, Bytes) {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let bytes = b.data(value);
        (b.finish().expect("plan"), bytes)
    }

    #[test]
    fn a_sole_compiled_value_is_released_and_decodes_again() {
        let value = Value::list(vec![
            Value::str("a long enough string to be its own"),
            Value::Number(1.0),
        ]);
        let (plan, bytes) = plan_with(&value);
        let held = Held::compiled(Value::from_bytes(plan.bytes(bytes)).unwrap(), bytes);
        let released = held.released().expect("no one else holds it");
        assert!(released.decoded().is_none());
        assert!(
            Held::same(&held, &released),
            "the same value for every reader"
        );
        assert_eq!(released.get(&plan), &value);
        // Decoded for inspection: released again once no one holds it.
        assert!(released.released().is_some());
    }

    #[test]
    fn a_value_held_elsewhere_or_not_compiled_stays() {
        let value = Value::list(vec![Value::Number(1.0)]);
        let (plan, bytes) = plan_with(&value);
        let held = Held::compiled(Value::from_bytes(plan.bytes(bytes)).unwrap(), bytes);
        let reader = held.get(&plan).clone();
        assert!(held.released().is_none(), "a reader holds it");
        drop(reader);
        assert!(held.released().is_some());
        assert!(
            Held::new(value).released().is_none(),
            "an answer is not the plan's"
        );
        let scalar = Value::Number(2.0);
        let (plan, bytes) = plan_with(&scalar);
        let held = Held::compiled(Value::from_bytes(plan.bytes(bytes)).unwrap(), bytes);
        assert!(held.released().is_none(), "nothing to free");
    }

    #[test]
    fn an_expression_read_after_a_release_keeps_it() {
        let value = Value::list(vec![Value::Number(1.0)]);
        let (plan, bytes) = plan_with(&value);
        let held = Held::compiled(Value::from_bytes(plan.bytes(bytes)).unwrap(), bytes);
        let released = held.released().unwrap();
        drop(released.read(&plan));
        assert!(
            released.released().is_none(),
            "decoded again by an expression: kept"
        );
    }

    #[test]
    fn lazy_list_shares_structure_and_materializes_on_demand() {
        let (plan, _) = plan_with(&Value::Unit);
        for len in [0usize, 1, 15, 16, 17, 255, 256, 257, 1200] {
            let items: Vec<Value> = (0..len).map(|i| Value::Number(i as f64)).collect();
            let base = LazyList::from_vec(items.clone());
            assert_eq!(base.len(), len);
            for (i, expected) in items.iter().enumerate() {
                assert_eq!(base.get(i), Some(expected));
            }
            assert_eq!(base.get(len), None);
            let held = Held::lazy_list(base.clone());
            assert!(held.decoded().is_none());
            let flat = Held::new(Value::list(items.clone()));
            assert!(Held::equivalent(&held, &flat));
            assert!(Held::equivalent(&flat, &held));
            assert!(
                held.decoded().is_none(),
                "equivalent must not force materialization"
            );
            if len > 0 {
                let target = len / 2;
                let updated = base.patched(&[(target, Value::str("changed"))]);
                // Base remains untouched.
                assert_eq!(base.get(target), Some(&Value::Number(target as f64)));
                assert_eq!(updated.get(target), Some(&Value::str("changed")));
                let held2 = Held::lazy_list(updated);
                assert!(!Held::equivalent(&held, &held2));
                assert!(held2.decoded().is_none());
                let mut expected = items;
                expected[target] = Value::str("changed");
                assert_eq!(held2.get(&plan), &Value::list(expected));
                assert!(held2.decoded().is_some());
            } else {
                assert_eq!(held.get(&plan), &Value::list(Vec::new()));
            }
        }
    }
}
