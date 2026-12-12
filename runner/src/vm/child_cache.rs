//! Per-instance cache for child `derive` rows (`derives.cached`; LLP 1017.000, expo/exact#2783).
//!
//! Each cached child derive evaluates lazily in its own evaluation budget and
//! remembers its result beside an O(1)-checked snapshot of the inputs it reads
//! (`Deps::derives[i]`). Top-level child uses (`owner.is_none()`) store entries
//! on the runner; arm- and row-owned uses (`owner.is_some()`) store entries on
//! the owning frame's [`Owned`] so destruction frees them with the instance.

use super::{Env, Frame, Owned, OwnedRequest};
use crate::compare::same;
use crate::failure::Failure;
use crate::held::Held;
use crate::instance::{DepReads as Reads, Deps, Input};
use exact_plan::{DerivesRow, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Runner-side cache for top-level (`owner.is_none()`) cached child derives
/// and evaluation counter across all cached child derives.
#[derive(Debug, Default)]
pub struct ChildDeriveCache {
    instance: RefCell<Vec<Option<CachedDerive>>>,
    evaluations: Cell<u64>,
}

impl ChildDeriveCache {
    /// Allocate cache slots for a plan with `derives` derive rows.
    pub fn new(derives: usize) -> Self {
        Self {
            instance: RefCell::new(vec![None; derives]),
            evaluations: Cell::new(0),
        }
    }

    /// Number of cached child derive evaluations (cache misses) since boot.
    pub fn evaluations(&self) -> u64 {
        self.evaluations.get()
    }

    pub(crate) fn record_eval(&self) {
        self.evaluations.set(self.evaluations.get() + 1);
    }
}

/// Borrowed dependency table and runner cache passed into [`Env`].
#[derive(Clone, Copy)]
pub struct ChildDerives<'a> {
    pub(crate) deps: &'a Deps,
    pub(crate) cache: &'a ChildDeriveCache,
}

impl<'a> ChildDerives<'a> {
    pub(crate) fn new(deps: &'a Deps, cache: &'a ChildDeriveCache) -> Self {
        Self { deps, cache }
    }
}

/// One cached child derive result and the exact input snapshot it was computed from.
#[derive(Debug, Clone)]
pub struct CachedDerive {
    /// The cached value (preserving identity across equivalent recomputations).
    pub value: Value,
    /// Whether evaluating this derive read a store-dependent input.
    pub store_dependent: bool,
    snapshot: InputSnapshot,
}

#[derive(Debug, Clone)]
enum RootInputSnap {
    Slot(usize, Value),
    Derive(usize, Option<Value>, bool),
    Resource(usize, Option<Held>, bool),
    PendingResource(usize, Option<bool>),
    CurrentResource(usize, Option<bool>),
    FailedResource(usize, Option<Option<Failure>>),
    PendingMutation(usize, bool, Option<Failure>),
    Clock(u64),
}

#[derive(Debug, Clone)]
struct FrameSnap {
    depth: usize,
    item: Option<Value>,
    index: Option<usize>,
    bound: Option<Value>,
}

#[derive(Debug, Clone)]
struct OwnedSnap {
    frame: usize,
    slots: BTreeMap<u32, Value>,
    requests: Vec<OwnedRequest>,
    sends: Vec<(u32, usize, bool, Option<Failure>)>,
}

#[derive(Debug, Clone)]
struct InputSnapshot {
    root: Vec<RootInputSnap>,
    frames: Vec<FrameSnap>,
    owned: Vec<OwnedSnap>,
}

fn opt_same(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn opt_held_same(a: Option<&Held>, b: Option<&Held>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Held::same(a, b),
        (None, None) => true,
        _ => false,
    }
}

impl InputSnapshot {
    fn capture(env: &Env<'_>, deps: &Deps, reads: &Reads, owner_frames: &[Frame]) -> Self {
        let mut root = Vec::new();
        for input in deps.inputs(reads) {
            let snap = match input {
                Input::Slot(i) => {
                    RootInputSnap::Slot(i, env.slots.get(i).cloned().unwrap_or(Value::Unit))
                }
                Input::Derive(i) => RootInputSnap::Derive(
                    i,
                    env.derives.get(i).cloned().flatten(),
                    env.store_dependent_derives.get(i).copied().unwrap_or(false),
                ),
                Input::Resource(i) => RootInputSnap::Resource(
                    i,
                    env.resources.get(i).and_then(Option::clone),
                    env.store_dependent_resources
                        .get(i)
                        .copied()
                        .unwrap_or(false),
                ),
                Input::PendingResource(i) => RootInputSnap::PendingResource(
                    i,
                    env.resources
                        .get(i)
                        .and_then(Option::as_ref)
                        .map(|_| env.pending_resources.get(i).copied().unwrap_or(false)),
                ),
                Input::CurrentResource(i) => RootInputSnap::CurrentResource(
                    i,
                    env.resources
                        .get(i)
                        .and_then(Option::as_ref)
                        .map(|_| env.current_resources.get(i).copied().unwrap_or(false)),
                ),
                Input::FailedResource(i) => RootInputSnap::FailedResource(
                    i,
                    env.resources
                        .get(i)
                        .and_then(Option::as_ref)
                        .map(|_| crate::failure::state(env.failed_resources, env.failed_why, i)),
                ),
                Input::PendingMutation(i) => RootInputSnap::PendingMutation(
                    i,
                    env.pending_mutations.get(i).copied().unwrap_or(false),
                    env.failed_mutations.get(i).cloned().flatten(),
                ),
                Input::Clock => RootInputSnap::Clock(env.now_ms.to_bits()),
            };
            root.push(snap);
        }

        let mut frames = Vec::new();
        if reads.frames != 0 {
            for depth in 0..owner_frames.len() {
                let bit = 1u64 << depth.min(63);
                if reads.frames & bit == 0 {
                    continue;
                }
                let f = &owner_frames[owner_frames.len() - 1 - depth];
                frames.push(FrameSnap {
                    depth,
                    item: f.item.clone(),
                    index: if reads.positions & bit != 0 {
                        f.index
                    } else {
                        None
                    },
                    bound: f.bound.clone(),
                });
            }
        }

        let mut owned = Vec::new();
        if reads.row_slots || reads.owned_reads {
            for (frame, f) in owner_frames.iter().enumerate() {
                let Some(row_slots) = &f.row else {
                    continue;
                };
                let storage = row_slots.borrow();
                owned.push(OwnedSnap::capture(frame, &storage, env));
            }
        }

        Self {
            root,
            frames,
            owned,
        }
    }

    fn matches(&self, env: &Env<'_>, owner_frames: &[Frame]) -> bool {
        for snap in &self.root {
            let ok = match snap {
                RootInputSnap::Slot(i, old) => env.slots.get(*i).is_some_and(|v| same(old, v)),
                RootInputSnap::Derive(i, old, old_sd) => {
                    opt_same(old.as_ref(), env.derives.get(*i).and_then(Option::as_ref))
                        && *old_sd
                            == env
                                .store_dependent_derives
                                .get(*i)
                                .copied()
                                .unwrap_or(false)
                }
                RootInputSnap::Resource(i, old, old_sd) => {
                    opt_held_same(old.as_ref(), env.resources.get(*i).and_then(Option::as_ref))
                        && *old_sd
                            == env
                                .store_dependent_resources
                                .get(*i)
                                .copied()
                                .unwrap_or(false)
                }
                RootInputSnap::PendingResource(i, old) => {
                    let cur = env
                        .resources
                        .get(*i)
                        .and_then(Option::as_ref)
                        .map(|_| env.pending_resources.get(*i).copied().unwrap_or(false));
                    *old == cur
                }
                RootInputSnap::CurrentResource(i, old) => {
                    let cur = env
                        .resources
                        .get(*i)
                        .and_then(Option::as_ref)
                        .map(|_| env.current_resources.get(*i).copied().unwrap_or(false));
                    *old == cur
                }
                RootInputSnap::FailedResource(i, old) => {
                    let cur =
                        env.resources.get(*i).and_then(Option::as_ref).map(|_| {
                            crate::failure::state(env.failed_resources, env.failed_why, *i)
                        });
                    *old == cur
                }
                RootInputSnap::PendingMutation(i, old_p, old_f) => {
                    *old_p == env.pending_mutations.get(*i).copied().unwrap_or(false)
                        && *old_f == env.failed_mutations.get(*i).cloned().flatten()
                }
                RootInputSnap::Clock(bits) => env.now_ms.to_bits() == *bits,
            };
            if !ok {
                return false;
            }
        }

        for snap in &self.frames {
            let Some(pos) = owner_frames.len().checked_sub(snap.depth + 1) else {
                return false;
            };
            let f = &owner_frames[pos];
            if !opt_same(snap.item.as_ref(), f.item.as_ref())
                || !opt_same(snap.bound.as_ref(), f.bound.as_ref())
                || (snap.index.is_some() && snap.index != f.index)
            {
                return false;
            }
        }

        for snap in &self.owned {
            let Some(row_slots) = owner_frames.get(snap.frame).and_then(|f| f.row.as_ref()) else {
                return false;
            };
            if !snap.matches(&row_slots.borrow(), env) {
                return false;
            }
        }
        true
    }
}

impl OwnedSnap {
    fn capture(frame: usize, storage: &Owned, env: &Env<'_>) -> Self {
        let sends = storage
            .sends
            .iter()
            .map(|&(m, row)| {
                (
                    m,
                    row,
                    env.pending_mutations.get(row).copied().unwrap_or(false),
                    env.failed_mutations.get(row).cloned().flatten(),
                )
            })
            .collect();
        Self {
            frame,
            slots: storage.slots.clone(),
            requests: storage.requests.clone(),
            sends,
        }
    }

    fn matches(&self, storage: &Owned, env: &Env<'_>) -> bool {
        if storage.slots.len() != self.slots.len()
            || storage.requests != self.requests
            || storage.sends.len() != self.sends.len()
        {
            return false;
        }
        for (k, old) in &self.slots {
            if !storage.slots.get(k).is_some_and(|cur| same(old, cur)) {
                return false;
            }
        }
        for (&(m, row), &(old_m, old_row, old_p, ref old_f)) in
            storage.sends.iter().zip(&self.sends)
        {
            if m != old_m
                || row != old_row
                || env.pending_mutations.get(row).copied().unwrap_or(false) != old_p
                || env.failed_mutations.get(row).cloned().flatten() != *old_f
            {
                return false;
            }
        }
        true
    }
}

/// Look up a valid cached value for `derive` (`row.cached == true`) without
/// holding any `RefCell` borrow past return.
pub(crate) fn lookup(
    env: &Env<'_>,
    derive: usize,
    row: &DerivesRow,
    owner_frames: &[Frame],
) -> Option<(Value, bool)> {
    let cd = env.child_derives?;
    let reads = cd.deps.derives.get(derive)?;
    if reads.opaque {
        return None;
    }
    if row.owner.is_none() {
        let table = cd.cache.instance.borrow();
        let entry = table.get(derive)?.as_ref()?;
        return entry
            .snapshot
            .matches(env, owner_frames)
            .then(|| (entry.value.clone(), entry.store_dependent));
    }
    let row_slots = owner_frames.last()?.row.as_ref()?;
    let storage = row_slots.borrow();
    let entry = storage.derives.as_ref()?.get(&(derive as u32))?;
    entry
        .snapshot
        .matches(env, owner_frames)
        .then(|| (entry.value.clone(), entry.store_dependent))
}

/// Store a freshly computed value for `derive` (`row.cached == true`),
/// preserving the previous object when equivalent, and return the kept value.
pub(crate) fn store(
    env: &Env<'_>,
    derive: usize,
    row: &DerivesRow,
    owner_frames: &[Frame],
    value: Value,
    store_dependent: bool,
) -> Value {
    let Some(cd) = env.child_derives else {
        return value;
    };
    cd.cache.record_eval();
    let Some(reads) = cd.deps.derives.get(derive) else {
        return value;
    };
    if reads.opaque {
        return value;
    }
    let snapshot = InputSnapshot::capture(env, cd.deps, reads, owner_frames);
    let keep = |prev: Option<&CachedDerive>, new: Value| match prev {
        Some(old) if crate::compare::equivalent(&old.value, &new) => old.value.clone(),
        _ => new,
    };
    if row.owner.is_none() {
        let mut table = cd.cache.instance.borrow_mut();
        if derive < table.len() {
            let kept = keep(table[derive].as_ref(), value);
            table[derive] = Some(CachedDerive {
                value: kept.clone(),
                store_dependent,
                snapshot,
            });
            return kept;
        }
        return value;
    }
    let Some(row_slots) = owner_frames.last().and_then(|f| f.row.as_ref()) else {
        return value;
    };
    let mut storage = row_slots.borrow_mut();
    let derives = Rc::make_mut(storage.derives.get_or_insert_default());
    let kept = keep(derives.get(&(derive as u32)), value);
    derives.insert(
        derive as u32,
        CachedDerive {
            value: kept.clone(),
            store_dependent,
            snapshot,
        },
    );
    kept
}
