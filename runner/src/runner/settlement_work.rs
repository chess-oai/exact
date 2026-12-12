//! Per-pass working storage and committed dependency snapshots for settlement.

use super::super::{
    advance::kept::Kept,
    each::SettledFamily,
    resources::{Enqueue, ResourceRow},
    DataSource, ResourceState, Runner, RunnerError, Target, UploadMark,
};
use crate::held::Held;
use crate::request::Request;
use exact_plan::Value;
use std::collections::HashMap;

/// O(1)-cloned header fields of [`Settled`].
#[derive(Clone)]
pub(in crate::runner) struct SettledHeader {
    pub(in crate::runner) slots: Vec<Value>,
    pub(in crate::runner) now_ms: f64,
    /// Failure state for declared resources (`0..declared`).
    pub(in crate::runner) failed_res: Vec<Option<crate::failure::Failure>>,
    pub(in crate::runner) pending_mut: Vec<bool>,
    pub(in crate::runner) failed_mut: Vec<Option<crate::failure::Failure>>,
    /// Store-reader provenance for declared resources (`0..declared`).
    pub(in crate::runner) store_readers: Vec<bool>,
    pub(in crate::runner) store_revision: u64,
    /// Last committed keyed-family snapshots for declared resources (`0..declared`).
    pub(in crate::runner) families: Vec<Option<SettledFamily>>,
    /// Live child-owned runtime resource rows (`>= declared`, `!gone`), sorted ascending.
    pub(in crate::runner) live_owned: Vec<usize>,
    /// Whether any optimistic write was active when the last settlement ran.
    pub(in crate::runner) had_writes: bool,
    /// Snapshot pointer of `uploads.marks` at the last settlement.
    pub(in crate::runner) uploads: std::rc::Rc<Vec<UploadMark>>,
}

enum SettledRowUndo {
    Pending(usize, bool),
    Current(usize, bool),
    Args(usize, Vec<Value>),
    Truncate(usize),
    PushBack(bool, bool, Vec<Value>),
}

/// Undo-logged per-row arrays of [`Settled`] (`0..resources.len()`) so
/// transactional checkpoints never clone all N rows on single-member updates.
struct SettledRows {
    pending_res: Vec<bool>,
    current_res: Vec<bool>,
    resource_args: Vec<Vec<Value>>,
    undo: Vec<SettledRowUndo>,
    checkpoint_depth: usize,
}

impl SettledRows {
    fn new(pending_res: Vec<bool>, current_res: Vec<bool>, resource_args: Vec<Vec<Value>>) -> Self {
        debug_assert_eq!(pending_res.len(), current_res.len());
        debug_assert_eq!(pending_res.len(), resource_args.len());
        Self {
            pending_res,
            current_res,
            resource_args,
            undo: Vec::new(),
            checkpoint_depth: 0,
        }
    }

    #[inline]
    fn record(&mut self, entry: SettledRowUndo) {
        debug_assert!(self.checkpoint_depth > 0);
        #[cfg(test)]
        super::super::each::count_checkpoint_copy();
        self.undo.push(entry);
    }

    fn resize(&mut self, n: usize) {
        let len = self.pending_res.len();
        if n == len {
            return;
        }
        if n > len {
            if self.checkpoint_depth > 0 {
                self.record(SettledRowUndo::Truncate(len));
            }
            self.pending_res.resize(n, false);
            self.current_res.resize(n, false);
            self.resource_args.resize(n, Vec::new());
        } else {
            while self.pending_res.len() > n {
                let p = self.pending_res.pop().expect("checked");
                let c = self.current_res.pop().expect("checked");
                let a = self.resource_args.pop().expect("checked");
                if self.checkpoint_depth > 0 {
                    self.record(SettledRowUndo::PushBack(p, c, a));
                }
            }
        }
    }

    #[inline]
    fn set_pending(&mut self, i: usize, value: bool) {
        let prev = self.pending_res[i];
        if prev != value {
            if self.checkpoint_depth > 0 {
                self.record(SettledRowUndo::Pending(i, prev));
            }
            self.pending_res[i] = value;
        }
    }

    #[inline]
    fn set_current(&mut self, i: usize, value: bool) {
        let prev = self.current_res[i];
        if prev != value {
            if self.checkpoint_depth > 0 {
                self.record(SettledRowUndo::Current(i, prev));
            }
            self.current_res[i] = value;
        }
    }

    #[inline]
    fn set_args(&mut self, i: usize, value: Vec<Value>) {
        if crate::compare::equivalent_all(&self.resource_args[i], &value) {
            return;
        }
        let prev = std::mem::replace(&mut self.resource_args[i], value);
        if self.checkpoint_depth > 0 {
            self.record(SettledRowUndo::Args(i, prev));
        }
    }

    #[inline]
    fn clear_args(&mut self, i: usize) {
        if self.resource_args[i].is_empty() {
            return;
        }
        let prev = std::mem::take(&mut self.resource_args[i]);
        if self.checkpoint_depth > 0 {
            self.record(SettledRowUndo::Args(i, prev));
        }
    }

    fn rollback_to(&mut self, undo_len: usize) {
        while self.undo.len() > undo_len {
            match self.undo.pop().expect("checked") {
                SettledRowUndo::Pending(i, prev) => self.pending_res[i] = prev,
                SettledRowUndo::Current(i, prev) => self.current_res[i] = prev,
                SettledRowUndo::Args(i, prev) => self.resource_args[i] = prev,
                SettledRowUndo::Truncate(len) => {
                    self.pending_res.truncate(len);
                    self.current_res.truncate(len);
                    self.resource_args.truncate(len);
                }
                SettledRowUndo::PushBack(p, c, a) => {
                    self.pending_res.push(p);
                    self.current_res.push(c);
                    self.resource_args.push(a);
                }
            }
        }
    }
}

/// Transactional checkpoint history for [`Runner::settled`], keeping nesting
/// depth intact across `Some -> None -> Some` replacements.
#[derive(Default)]
pub(in crate::runner) struct SettledHistory {
    replaced: Vec<Option<Settled>>,
    depth: usize,
}

/// Checkpoint handle for [`Runner::settled`].
pub(in crate::runner) enum SettledCheckpoint {
    WasNone {
        replaced_len: usize,
        prev_depth: usize,
    },
    Tracked {
        header: Box<SettledHeader>,
        undo_len: usize,
        replaced_len: usize,
        prev_depth: usize,
    },
}

/// What the published derives and incremental keyed families were computed
/// against: an input equal to its value here has not changed since the last
/// successful settlement.
pub(in crate::runner) struct Settled {
    header: SettledHeader,
    rows: SettledRows,
}

impl std::ops::Deref for Settled {
    type Target = SettledHeader;

    #[inline]
    fn deref(&self) -> &SettledHeader {
        &self.header
    }
}

impl std::ops::DerefMut for Settled {
    #[inline]
    fn deref_mut(&mut self) -> &mut SettledHeader {
        &mut self.header
    }
}

impl Settled {
    #[inline]
    pub(in crate::runner) fn pending_res(&self) -> &[bool] {
        &self.rows.pending_res
    }

    #[inline]
    pub(in crate::runner) fn current_res(&self) -> &[bool] {
        &self.rows.current_res
    }

    #[inline]
    pub(in crate::runner) fn resource_args(&self, i: usize) -> Option<&[Value]> {
        self.rows.resource_args.get(i).map(Vec::as_slice)
    }

    #[inline]
    pub(in crate::runner) fn all_resource_args(&self) -> &[Vec<Value>] {
        &self.rows.resource_args
    }
}

/// Which derives and declared resources this pass has settled, and which of
/// them differ from what was published last — in value or in store provenance,
/// which travels on even when the value does not change.
pub(in crate::runner) struct Progress<'a> {
    pub(in crate::runner) derives: &'a [Option<Value>],
    pub(in crate::runner) derive_changed: &'a [bool],
    pub(in crate::runner) resources: &'a [bool],
    pub(in crate::runner) resource_changed: &'a [bool],
    pub(in crate::runner) pending_res: &'a [bool],
    pub(in crate::runner) current_res: &'a [bool],
    // Lazily cached slot equivalence against `settled`: 0 = unknown, 1 = same, 2 = changed
    pub(in crate::runner) slot_unchanged: &'a [std::cell::Cell<u8>],
}

/// Result of checking a static read set against `Runner::settled` and `Progress`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::runner) enum InputStatus {
    /// Every input settled in this pass and matches `settled`.
    Unchanged,
    /// No settled input changed, and at least one input has not settled yet.
    Waiting,
    /// Full evaluation is on, reads are opaque, no `settled`, or an input changed.
    Changed,
}

pub(in crate::runner) enum RequestEffect {
    None,
    Answered,
    Later {
        args: Vec<Value>,
        requests: Vec<Request>,
        mode: Enqueue,
    },
    /// Refused by a turn over its budget: held to be asked again
    /// (`overrun.rs`), as an ask in flight.
    Wait {
        args: Vec<Value>,
        reasks: usize,
        forced: bool,
        why: String,
    },
    /// Answered at once with a value while its source is held (`advance/kept.rs`).
    Keep {
        args: Vec<Value>,
        value: super::super::advance::kept::Kept,
        order: usize,
    },
}

/// Working vectors for one settlement transaction.
///
/// Declared resources `0..declared` always occupy slots `0..declared` densely,
/// so `Env` and `Progress` borrow `&self.resources[..declared]` directly.
/// Runtime rows (`>= declared`, keyed family members and child-owned requests)
/// are materialized sparsely in `slots[declared..]` only when touched by the
/// pass; if a family falls back to full settlement or a store write forces a
/// second pass, additional rows are activated on demand without restarting.
pub(in crate::runner) struct Work {
    declared: usize,
    sparse: bool,
    /// Resource row index (`Runner::resources`) for each active slot.
    rows: Vec<usize>,
    /// Runtime row index (`>= declared`) -> slot index (`>= declared`).
    runtime_slot: HashMap<usize, usize>,
    /// Runtime `(row, slot)` pairs kept sorted by ascending `row`.
    runtime_order: Vec<(usize, usize)>,
    order_dirty: bool,
    pub(in crate::runner) states: Vec<Option<ResourceState>>,
    pub(in crate::runner) effects: Vec<RequestEffect>,
    pub(in crate::runner) adopted: Vec<bool>,
    pub(in crate::runner) invalidated: Vec<bool>,
    pub(in crate::runner) resource_args: Vec<Vec<Value>>,
    pub(in crate::runner) current_res: Vec<bool>,
    pub(in crate::runner) resources: Vec<Option<Held>>,
    pub(in crate::runner) pending_res: Vec<bool>,
    pub(in crate::runner) awaiting: Vec<bool>,
    pub(in crate::runner) settled_res: Vec<bool>,
    pub(in crate::runner) resource_changed: Vec<bool>,
    /// Whether row matched an in-flight `UploadEnd::Sent(_)` mark in this pass.
    pub(in crate::runner) sent_upload: Vec<bool>,
}

impl Work {
    /// Materialize all rows `0..rows.len()` densely (boot, full evaluation, or
    /// commits whose global preconditions disallow sparse settlement).
    pub(super) fn new_dense(
        declared: usize,
        rows: &[ResourceRow],
        state_of: impl Fn(usize) -> Option<ResourceState>,
    ) -> Self {
        let n = rows.len();
        let mut runtime_slot = HashMap::with_capacity(n.saturating_sub(declared));
        let mut runtime_order = Vec::with_capacity(n.saturating_sub(declared));
        for row in declared..n {
            runtime_slot.insert(row, row);
            runtime_order.push((row, row));
        }
        Self {
            declared,
            sparse: false,
            rows: (0..n).collect(),
            runtime_slot,
            runtime_order,
            order_dirty: false,
            states: (0..n).map(state_of).collect(),
            effects: (0..n).map(|_| RequestEffect::None).collect(),
            adopted: vec![false; n],
            invalidated: vec![false; n],
            resource_args: Vec::new(),
            current_res: Vec::new(),
            resources: Vec::new(),
            pending_res: Vec::new(),
            awaiting: Vec::new(),
            settled_res: Vec::new(),
            resource_changed: Vec::new(),
            sent_upload: Vec::new(),
        }
    }

    /// Materialize declared rows `0..declared` plus only the sorted, deduped
    /// runtime rows in `dirty_runtime`.
    pub(super) fn new_sparse(
        declared: usize,
        rows: &[ResourceRow],
        dirty_runtime: &[usize],
        state_of: impl Fn(usize) -> Option<ResourceState>,
    ) -> Self {
        debug_assert!(dirty_runtime.windows(2).all(|w| w[0] < w[1]));
        let cap = declared + dirty_runtime.len();
        let mut active_rows = Vec::with_capacity(cap);
        let mut states = Vec::with_capacity(cap);
        for i in 0..declared {
            active_rows.push(i);
            states.push(state_of(i));
        }
        let mut runtime_slot = HashMap::with_capacity(dirty_runtime.len());
        let mut runtime_order = Vec::with_capacity(dirty_runtime.len());
        for &r in dirty_runtime {
            debug_assert!(r >= declared && r < rows.len());
            let slot = active_rows.len();
            active_rows.push(r);
            states.push(state_of(r));
            runtime_slot.insert(r, slot);
            runtime_order.push((r, slot));
        }
        Self {
            declared,
            sparse: true,
            rows: active_rows,
            runtime_slot,
            runtime_order,
            order_dirty: false,
            states,
            effects: (0..cap).map(|_| RequestEffect::None).collect(),
            adopted: vec![false; cap],
            invalidated: vec![false; cap],
            resource_args: Vec::new(),
            current_res: Vec::new(),
            resources: Vec::new(),
            pending_res: Vec::new(),
            awaiting: Vec::new(),
            settled_res: Vec::new(),
            resource_changed: Vec::new(),
            sent_upload: Vec::new(),
        }
    }

    #[inline]
    pub(in crate::runner) fn is_sparse(&self) -> bool {
        self.sparse
    }

    #[inline]
    pub(in crate::runner) fn declared(&self) -> usize {
        self.declared
    }

    #[inline]
    pub(in crate::runner) fn slot(&self, row: usize) -> Option<usize> {
        if row < self.declared || (!self.sparse && row < self.rows.len() && self.rows[row] == row) {
            Some(row)
        } else {
            self.runtime_slot.get(&row).copied()
        }
    }

    /// Ensure resource row `row` has an active slot, seeding its committed
    /// state and flags if newly activated.
    pub(in crate::runner) fn ensure_with_state(
        &mut self,
        row: usize,
        resource: &ResourceRow,
        state: Option<ResourceState>,
    ) -> usize {
        if let Some(slot) = self.slot(row) {
            return slot;
        }
        debug_assert!(row >= self.declared);
        let slot = self.rows.len();
        self.rows.push(row);
        self.runtime_slot.insert(row, slot);
        if self
            .runtime_order
            .last()
            .is_some_and(|&(last, _)| last > row)
        {
            self.order_dirty = true;
        }
        self.runtime_order.push((row, slot));
        self.states.push(state);
        self.effects.push(RequestEffect::None);
        self.adopted.push(false);
        self.invalidated.push(false);
        if !self.settled_res.is_empty() {
            self.resource_args.push(Vec::new());
            self.current_res.push(false);
            self.resources.push(None);
            self.pending_res.push(resource.pending);
            self.awaiting.push(resource.awaiting);
            self.settled_res.push(false);
            self.resource_changed.push(false);
            self.sent_upload.push(false);
        }
        slot
    }

    /// Materialize every remaining row in `rows` (used when a store write
    /// triggers a second settlement pass).
    pub(super) fn ensure_all_with(
        &mut self,
        rows: &[ResourceRow],
        state_of: impl Fn(usize) -> Option<ResourceState>,
    ) {
        self.sparse = false;
        for (r, resource) in rows.iter().enumerate().skip(self.declared) {
            if self.slot(r).is_none() {
                self.ensure_with_state(r, resource, state_of(r));
            }
        }
    }

    /// Reset per-pass scratch arrays at the start of each settlement pass,
    /// carrying forward `states`, `effects`, `adopted`, and `invalidated`.
    pub(super) fn reset_pass(&mut self, rows: &[ResourceRow]) {
        let n = self.rows.len();
        self.resource_args.clear();
        self.resource_args.resize(n, Vec::new());
        self.current_res.clear();
        self.current_res.resize(n, false);
        self.resources.clear();
        self.resources.resize(n, None);
        self.pending_res.clear();
        self.pending_res.reserve(n);
        self.awaiting.clear();
        self.awaiting.reserve(n);
        for (&r, effect) in self.rows.iter().zip(&self.effects) {
            let mut pending = rows[r].pending;
            let mut awaiting = rows[r].awaiting;
            match effect {
                RequestEffect::None => {}
                RequestEffect::Answered => {
                    pending = false;
                    awaiting = false;
                }
                RequestEffect::Later { .. }
                | RequestEffect::Wait { .. }
                | RequestEffect::Keep { .. } => {
                    pending = true;
                    awaiting = false;
                }
            }
            self.pending_res.push(pending);
            self.awaiting.push(awaiting);
        }
        self.settled_res.clear();
        self.settled_res.resize(n, false);
        self.resource_changed.clear();
        self.resource_changed.resize(n, false);
        self.sent_upload.clear();
        self.sent_upload.resize(n, false);
    }

    /// Ensure `runtime_order` is sorted by ascending `row` index.
    pub(in crate::runner) fn sort_runtime_order(&mut self) {
        if self.order_dirty {
            self.runtime_order.sort_unstable_by_key(|&(row, _)| row);
            self.order_dirty = false;
        }
    }

    /// Active runtime `(row, slot)` pairs in ascending `row` order.
    pub(super) fn runtime_pairs(&self) -> &[(usize, usize)] {
        debug_assert!(!self.order_dirty);
        &self.runtime_order
    }

    /// Active `(row, slot)` pairs in ascending `row` order: declared rows first,
    /// then active runtime rows.
    pub(super) fn ordered_pairs(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        debug_assert!(!self.order_dirty);
        (0..self.declared)
            .map(|r| (r, r))
            .chain(self.runtime_order.iter().copied())
    }

    pub(super) fn all_settled(&self) -> bool {
        self.settled_res.iter().all(|s| *s)
    }

    /// Discard any staged `Later` requests on rollback, in ascending
    /// resource-row order to match full evaluation.
    pub(super) fn discard_effects<D: DataSource>(&mut self, runner: &mut Runner<D>) {
        self.sort_runtime_order();
        debug_assert_eq!(self.declared + self.runtime_order.len(), self.effects.len());
        for slot in 0..self.declared {
            runner.replace_effect(&mut self.effects[slot], RequestEffect::None);
        }
        for &(_, slot) in &self.runtime_order {
            runner.replace_effect(&mut self.effects[slot], RequestEffect::None);
        }
    }
}

impl<D: DataSource> Runner<D> {
    /// Build a VM evaluation environment for the current settlement pass.
    pub(in crate::runner) fn settle_env<'a>(
        &'a self,
        declared: usize,
        derives: &'a [Option<Value>],
        derive_store_dependent: &'a [bool],
        work: &'a Work,
        params: &'a [Value],
    ) -> crate::vm::Env<'a> {
        crate::vm::Env {
            plan: &self.plan,
            strings: &self.strings,
            router: self.router.as_deref(),
            traversal: None,
            lists: self.links.lists,
            format: self.links.format,
            #[cfg(not(target_arch = "wasm32"))]
            fold_accents: self.links.fold_accents,
            geometry: None,
            slots: &self.slots,
            derives,
            resources: (&work.resources[..declared]).into(),
            params,
            frames: &[],
            now_ms: self.now_ms,
            pending_resources: (&work.pending_res[..declared]).into(),
            current_resources: (&work.current_res[..declared]).into(),
            failed_resources: crate::vm::Column::rows(&self.resources[..declared], |row| {
                &row.failed_args
            }),
            failed_why: crate::vm::Column::rows(&self.resources[..declared], |row| &row.failed_why),
            pending_mutations: &self.pending_mut,
            failed_mutations: &self.failed_mut,
            store_dependent_derives: derive_store_dependent,
            store_dependent_resources: crate::vm::Column::rows(
                &self.resources[..declared],
                |row| &row.store_reader,
            ),
            child_derives: Some(crate::vm::ChildDerives::new(
                self.sites.deps(),
                &self.child_derives,
            )),
        }
    }

    /// Set the effect, discarding any replaced `Later` requests the host never received.
    pub(super) fn replace_effect(&mut self, effect: &mut RequestEffect, next: RequestEffect) {
        if let RequestEffect::Later { requests, .. } = std::mem::replace(effect, next) {
            for request in &requests {
                self.discard_request(request);
            }
        }
    }

    /// Classify every input `reads` names against the last committed settlement
    /// and this pass's `Progress`: unchanged, waiting on an unsettled input, or
    /// changed.
    pub(in crate::runner) fn input_status(
        &self,
        reads: &crate::instance::DepReads,
        now: &Progress<'_>,
    ) -> InputStatus {
        use crate::instance::Input;
        let Some(base) = self
            .settled
            .as_ref()
            .filter(|_| !self.full && !reads.opaque && !reads.row_slots && reads.frames == 0)
        else {
            return InputStatus::Changed;
        };
        let mut waiting = false;
        for input in self.sites.deps().inputs(reads) {
            match input {
                Input::Slot(k) => {
                    let same = match now.slot_unchanged[k].get() {
                        1 => true,
                        2 => false,
                        _ => {
                            let same = crate::compare::equivalent(&base.slots[k], &self.slots[k]);
                            now.slot_unchanged[k].set(if same { 1 } else { 2 });
                            same
                        }
                    };
                    if !same {
                        return InputStatus::Changed;
                    }
                }
                Input::Derive(j) => {
                    if now.derives[j].is_none() {
                        waiting = true;
                    } else if now.derive_changed[j] {
                        return InputStatus::Changed;
                    }
                }
                Input::Resource(r) => {
                    if !now.resources[r] {
                        waiting = true;
                    } else if now.resource_changed[r]
                        || base.store_readers[r] != self.resources[r].store_reader
                    {
                        return InputStatus::Changed;
                    }
                }
                Input::PendingResource(r) => {
                    if !now.resources[r] {
                        waiting = true;
                    } else if self.resources[r].value.is_none()
                        || base.pending_res()[r] != now.pending_res[r]
                    {
                        return InputStatus::Changed;
                    }
                }
                Input::CurrentResource(r) => {
                    if !now.resources[r] {
                        waiting = true;
                    } else if self.resources[r].value.is_none()
                        || base.current_res().get(r) != now.current_res.get(r)
                    {
                        return InputStatus::Changed;
                    }
                }
                Input::FailedResource(r) => {
                    if !now.resources[r] {
                        waiting = true;
                    } else if self.resources[r].value.is_none()
                        || base.failed_res[r]
                            != crate::failure::state(
                                crate::vm::Column::rows(&self.resources, |row| &row.failed_args),
                                crate::vm::Column::rows(&self.resources, |row| &row.failed_why),
                                r,
                            )
                    {
                        return InputStatus::Changed;
                    }
                }
                Input::PendingMutation(m) => {
                    if base.pending_mut[m] != self.pending_mut[m]
                        || base.failed_mut[m] != self.failed_mut[m]
                    {
                        return InputStatus::Changed;
                    }
                }
                Input::Clock => {
                    if base.now_ms.to_bits() != self.now_ms.to_bits() {
                        return InputStatus::Changed;
                    }
                }
            }
        }
        if waiting {
            InputStatus::Waiting
        } else {
            InputStatus::Unchanged
        }
    }

    /// Whether every input `reads` names has settled in this pass to the
    /// value it had when the published values were computed.
    pub(in crate::runner) fn unchanged(
        &self,
        reads: &crate::instance::DepReads,
        now: &Progress<'_>,
    ) -> bool {
        self.input_status(reads, now) == InputStatus::Unchanged
    }

    /// Clone resource `i`'s committed state for `Work`, bringing skipped live
    /// keyed-family members up to `effective_state_store_revision`.
    pub(in crate::runner) fn work_state(&self, i: usize) -> Option<ResourceState> {
        let mut state = self.resources[i].state.clone()?;
        state.store_revision = self.effective_state_store_revision(i, &state);
        Some(state)
    }

    /// Ensure runtime row `row` is materialized in `work` with its effective
    /// committed state.
    pub(in crate::runner) fn ensure_work(&self, work: &mut Work, row: usize) -> usize {
        if let Some(slot) = work.slot(row) {
            return slot;
        }
        work.ensure_with_state(row, &self.resources[row], self.work_state(row))
    }

    /// Sorted, deduped runtime resource rows (`>= declared`) touched outside
    /// settlement, queued for refresh/reconciliation, affected by changed
    /// secret keys, or currently live child-owned resource rows.
    pub(super) fn collect_dirty_runtime(
        &self,
        declared: usize,
        force: &[usize],
        ordinary: Option<usize>,
        waiting: &[usize],
    ) -> Vec<usize> {
        let len = self.resources.len();
        let live_owned = self
            .settled
            .as_ref()
            .map_or(&[][..], |s| s.live_owned.as_slice());
        let mut dirty = Vec::with_capacity(
            self.dirty_members.len()
                + force.len()
                + self.reconciling.len()
                + waiting.len()
                + live_owned.len()
                + 1,
        );
        debug_assert!(self
            .dirty_members
            .iter()
            .all(|&m| m >= declared && m < len && self.resources[m].dirty));
        for &r in self
            .dirty_members
            .iter()
            .chain(force)
            .chain(&self.reconciling)
            .chain(waiting)
            .chain(live_owned)
            .chain(ordinary.iter())
        {
            if r >= declared && r < len {
                dirty.push(r);
            }
        }
        for r in self.active_process_resource_rows() {
            if r >= declared && r < len {
                dirty.push(r);
            }
        }
        if let Some(base) = self.settled.as_ref() {
            for sf in base.families.iter().flatten() {
                sf.sent_upload_members.for_each_set(|pos| {
                    let m = sf.order[pos];
                    if m >= declared && m < len {
                        dirty.push(m);
                    }
                });
            }
            if self.store.revision() > base.store_revision {
                for sf in base.families.iter().flatten() {
                    if !sf.has_wildcard_store_reader() {
                        sf.for_each_store_affected(&self.store, base.store_revision, |m| {
                            if m >= declared && m < len {
                                dirty.push(m);
                            }
                        });
                    }
                }
            }
        }
        dirty.sort_unstable();
        dirty.dedup();
        dirty
    }

    #[cfg(debug_assertions)]
    pub(in crate::runner) fn pending_mut_in_sync(&self) -> bool {
        let mut expected = vec![false; self.mutation_rows()];
        for p in self.pending.iter_unchecked().filter(|p| p.in_flight()) {
            if let Target::Mutation(m) | Target::Sent(m, _) = p.target {
                expected[m] = true;
            }
        }
        for (m, flag) in expected.iter_mut().enumerate() {
            *flag |= self.queues.waits(m);
        }
        for m in self.unsent.iter().filter_map(|u| u.0.mutation()) {
            expected[m] = true;
        }
        self.pending_mut == expected
    }

    #[cfg(debug_assertions)]
    fn active_pending_in_sync(&self, work: &Work) -> bool {
        let declared = self.plan.resources.len();
        for (i, _) in work.ordered_pairs() {
            let expected = if self.is_family(i) {
                (declared..self.resources.len()).any(|m| {
                    self.member(m).is_some_and(|x| x.family == i && !x.gone)
                        && self.resources[m].pending
                })
            } else {
                self.resources[i].awaiting
                    || self
                        .pending
                        .iter_unchecked()
                        .any(|p| p.target == Target::Resource(i) && p.in_flight())
            };
            if self.resources[i].pending != expected {
                return false;
            }
        }
        true
    }

    #[cfg(debug_assertions)]
    pub(in crate::runner) fn pending_resources_in_sync(&self) -> bool {
        let declared = self.plan.resources.len();
        for i in 0..self.resources.len() {
            let expected = if self.is_family(i) {
                (declared..self.resources.len()).any(|m| {
                    self.member(m).is_some_and(|x| x.family == i && !x.gone)
                        && (self.resources[m].awaiting
                            || self
                                .pending
                                .iter_unchecked()
                                .any(|p| p.target == Target::Resource(m) && p.in_flight()))
                })
            } else {
                self.resources[i].awaiting
                    || self
                        .pending
                        .iter_unchecked()
                        .any(|p| p.target == Target::Resource(i) && p.in_flight())
            };
            if self.resources[i].pending != expected {
                return false;
            }
        }
        true
    }

    /// Open an undo checkpoint for `self.settled`, cloning only O(declared) header state.
    pub(in crate::runner) fn settled_checkpoint(&mut self) -> SettledCheckpoint {
        let prev_depth = self.settled_history.depth;
        self.settled_history.depth = prev_depth + 1;
        let replaced_len = self.settled_history.replaced.len();
        let Some(settled) = self.settled.as_mut() else {
            return SettledCheckpoint::WasNone {
                replaced_len,
                prev_depth,
            };
        };
        debug_assert_eq!(settled.rows.checkpoint_depth, prev_depth);
        settled.rows.checkpoint_depth = prev_depth + 1;
        SettledCheckpoint::Tracked {
            header: Box::new(settled.header.clone()),
            undo_len: settled.rows.undo.len(),
            replaced_len,
            prev_depth,
        }
    }

    /// Commit a `SettledCheckpoint`, discarding undo entries when outermost.
    pub(in crate::runner) fn settled_commit(&mut self, cp: SettledCheckpoint) {
        let prev_depth = match cp {
            SettledCheckpoint::WasNone { prev_depth, .. } => prev_depth,
            SettledCheckpoint::Tracked {
                undo_len,
                prev_depth,
                ..
            } => {
                if prev_depth == 0 {
                    debug_assert_eq!(undo_len, 0);
                }
                prev_depth
            }
        };
        debug_assert_eq!(self.settled_history.depth, prev_depth + 1);
        self.settled_history.depth = prev_depth;
        if let Some(settled) = self.settled.as_mut() {
            debug_assert_eq!(settled.rows.checkpoint_depth, prev_depth + 1);
            settled.rows.checkpoint_depth = prev_depth;
            if prev_depth == 0 {
                settled.rows.undo.clear();
            }
        }
        if prev_depth == 0 {
            self.settled_history.replaced.clear();
        }
    }

    /// Roll back `self.settled` to `cp`.
    pub(in crate::runner) fn settled_rollback(&mut self, cp: SettledCheckpoint) {
        match cp {
            SettledCheckpoint::WasNone {
                replaced_len,
                prev_depth,
            } => {
                debug_assert_eq!(self.settled_history.depth, prev_depth + 1);
                self.settled_history.depth = prev_depth;
                self.settled = None;
                self.settled_history.replaced.truncate(replaced_len);
            }
            SettledCheckpoint::Tracked {
                header,
                undo_len,
                replaced_len,
                prev_depth,
            } => {
                debug_assert_eq!(self.settled_history.depth, prev_depth + 1);
                self.settled_history.depth = prev_depth;
                if self.settled_history.replaced.len() > replaced_len {
                    self.settled = self
                        .settled_history
                        .replaced
                        .drain(replaced_len..)
                        .next()
                        .expect("checked");
                }
                let settled = self
                    .settled
                    .as_mut()
                    .expect("tracked settled must exist on rollback");
                debug_assert!(settled.rows.checkpoint_depth > prev_depth);
                settled.header = *header;
                settled.rows.rollback_to(undo_len);
                settled.rows.checkpoint_depth = prev_depth;
                if prev_depth == 0 {
                    debug_assert!(settled.rows.undo.is_empty());
                }
            }
        }
    }

    /// Replace `self.settled` wholesale, preserving the previous value in
    /// `self.settled_history` if inside a transactional checkpoint.
    pub(in crate::runner) fn replace_settled(&mut self, next: Option<Settled>) {
        let depth = self.settled_history.depth;
        let old = self.settled.take();
        if depth > 0 {
            self.settled_history.replaced.push(old);
        }
        self.settled = next.map(|mut s| {
            s.rows.checkpoint_depth = depth;
            s
        });
    }

    /// Reconcile resource `i`'s published `pending` flag (and, for a live
    /// keyed-family member, its family's `pending_count` and `pending` flag)
    /// after ticket cancellations, enqueues, or `awaiting` changes in sparse
    /// publication.
    fn reconcile_published_resource_pending(&mut self, i: usize) {
        debug_assert!(!self.is_family(i));
        let actual = self.resources[i].awaiting
            || self
                .pending
                .for_target(Target::Resource(i))
                .any(super::super::PendingReq::in_flight);
        if self.resources[i].pending == actual {
            return;
        }
        self.resources[i].pending = actual;
        let declared = self.plan.resources.len();
        if i < declared {
            return;
        }
        let family = self.member(i).filter(|m| !m.gone).map(|m| m.family);
        if let Some(settled) = self.settled.as_mut() {
            if i < settled.rows.pending_res.len() {
                settled.rows.set_pending(i, actual);
            }
            if let Some(fam) = family {
                if let Some(Some(sf)) = settled.families.get_mut(fam) {
                    if sf.positions.contains_key(&i) {
                        if actual {
                            sf.pending_count += 1;
                        } else {
                            sf.pending_count = sf
                                .pending_count
                                .checked_sub(1)
                                .expect("family pending_count underflow");
                        }
                        debug_assert!(sf.pending_count <= sf.positions.len());
                        self.resources[fam].pending = sf.pending_count > 0;
                        return;
                    }
                }
            }
        }
        if let Some(fam) = family {
            self.resources[fam].pending = (declared..self.resources.len()).any(|m| {
                #[cfg(test)]
                super::super::each::count_publish_visit();
                self.resources[m].pending
                    && self.member(m).is_some_and(|x| x.family == fam && !x.gone)
            });
        }
    }

    /// Reconcile runtime member pending/current snapshots and family counters
    /// after `sync_pending_flags`, leaving declared rows `0..declared` at the
    /// pass's values that derives were computed against.
    fn reconcile_settled_runtime_flags(&mut self) {
        let declared = self.plan.resources.len();
        let Some(settled) = self.settled.as_mut() else {
            return;
        };
        let n = self.resources.len();
        settled.rows.resize(n);
        for m in declared..n {
            #[cfg(test)]
            super::super::each::count_publish_visit();
            settled.rows.set_pending(m, self.resources[m].pending);
            settled.rows.set_current(m, self.resources[m].current);
        }
        for sf in settled.families.iter_mut().flatten() {
            let mut pending_count = 0usize;
            let mut non_current_count = 0usize;
            for &m in sf.positions.keys() {
                #[cfg(test)]
                super::super::each::count_publish_visit();
                if self.resources[m].pending {
                    pending_count += 1;
                }
                if !self.resources[m].current {
                    non_current_count += 1;
                }
            }
            sf.pending_count = pending_count;
            sf.non_current_count = non_current_count;
        }
    }

    /// Record a settled keyed family's shown list, raw answer, and state in `work`.
    pub(super) fn commit_family_slot(
        &mut self,
        i: usize,
        next_family: SettledFamily,
        work: &mut Work,
        settled_families: &mut [Option<SettledFamily>],
    ) {
        let shown = next_family.shown.clone();
        let answer = next_family.answer.clone();
        work.resource_changed[i] = !matches!(
            &self.resources[i].value,
            Some(old) if Held::same(old, &shown)
        );
        work.resources[i] = Some(shown);
        work.states[i] = Some(ResourceState {
            inspection_generation: 0,
            args: Vec::new(),
            value: answer,
            store_revision: self.store.revision(),
            placeholder: false,
            kept_seed: false,
            from_page: false,
            origin: 0,
            answered_for: None,
            asleep: false,
            slept: false,
        });
        settled_families[i] = Some(next_family);
        work.settled_res[i] = true;
    }

    /// Whether any live resource settled in this pass (or any inactive,
    /// non-leaving member when this pass wrote a secret it reads) observed an
    /// older store revision and needs another settlement pass.
    pub(super) fn has_stale_store_reader(
        &self,
        work: &Work,
        revision: u64,
        rev_at_pass_start: u64,
        leaving: &[usize],
    ) -> bool {
        let stale_active = work.ordered_pairs().any(|(i, slot)| {
            work.resources[slot].is_some()
                && work.states[slot]
                    .as_ref()
                    .is_some_and(|state| !state.asleep && self.store_stale(i, state.store_revision))
                && !self.asks_again_after_reply(i)
        });
        if stale_active || !work.is_sparse() || revision == rev_at_pass_start {
            return stale_active;
        }
        let Some(base) = self.settled.as_ref() else {
            return false;
        };
        let is_stale_inactive = |m: usize| -> bool {
            work.slot(m).is_none()
                && !leaving.contains(&m)
                && self.resources[m].value.is_some()
                && !self.member(m).is_some_and(|x| x.gone)
                && self.resources[m].state.as_ref().is_some_and(|state| {
                    !state.asleep
                        && self.store_stale(m, self.effective_state_store_revision(m, state))
                })
                && !self.asks_again_after_reply(m)
        };
        let mut stale_inactive = false;
        'families: for sf in base.families.iter().flatten() {
            if sf.has_wildcard_store_reader() {
                let mut hit = false;
                sf.wildcard_store_readers.for_each_set(|pos| {
                    if !hit && is_stale_inactive(sf.order[pos]) {
                        hit = true;
                    }
                });
                if hit {
                    stale_inactive = true;
                    break 'families;
                }
            }
            if !sf.secret_readers.is_empty() {
                for id in self.store.changed_ids_since(rev_at_pass_start) {
                    if let Some(set) = sf.secret_readers.get(id) {
                        let mut hit = false;
                        set.for_each_set(|pos| {
                            if !hit && is_stale_inactive(sf.order[pos]) {
                                hit = true;
                            }
                        });
                        if hit {
                            stale_inactive = true;
                            break 'families;
                        }
                    }
                }
            }
        }
        #[cfg(debug_assertions)]
        {
            let brute = (work.declared..self.resources.len()).any(is_stale_inactive);
            debug_assert_eq!(
                stale_inactive, brute,
                "indexed inactive stale store-reader check disagreed with full scan"
            );
        }
        stale_inactive
    }

    /// Commit one succeeded settlement pass into `self.settled`, `self.derives`,
    /// `self.resources`, pending tickets, and flags.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn publish_settlement(
        &mut self,
        work: &mut Work,
        derives: Vec<Option<Value>>,
        derive_store_dependent: Vec<bool>,
        store_readers: Vec<bool>,
        revision: u64,
        settled_families: Vec<Option<SettledFamily>>,
        leaving: &[usize],
        retired: &super::super::writes::Retired,
        force: Vec<usize>,
        mutations_unsynced: bool,
        pass_effects: super::effects::PassEffects,
    ) {
        let declared = self.plan.resources.len();
        let n = self.resources.len();
        let failed_res = (0..declared)
            .map(|r| {
                crate::failure::state(
                    crate::vm::Column::rows(&self.resources[..declared], |row| &row.failed_args),
                    crate::vm::Column::rows(&self.resources[..declared], |row| &row.failed_why),
                    r,
                )
            })
            .collect();
        if work.is_sparse() {
            let mut settled = self.settled.take().expect("sparse requires settled");
            settled.slots = self.slots.clone();
            settled.now_ms = self.now_ms;
            settled.rows.resize(n);
            for (i, slot) in (0..work.declared)
                .map(|r| (r, r))
                .chain(work.runtime_order.iter().copied())
            {
                settled.rows.set_pending(i, work.pending_res[slot]);
                settled.rows.set_current(i, work.current_res[slot]);
                settled
                    .rows
                    .set_args(i, std::mem::take(&mut work.resource_args[slot]));
            }
            for &m in leaving {
                settled.rows.set_pending(m, false);
                settled.rows.set_current(m, false);
                settled.rows.clear_args(m);
            }
            settled
                .live_owned
                .retain(|&r| r < n && self.resources[r].owned.as_ref().is_some_and(|o| !o.gone));
            for &(r, _) in work.runtime_pairs() {
                if self.resources[r].owned.as_ref().is_some_and(|o| !o.gone) {
                    settled.live_owned.push(r);
                }
            }
            settled.live_owned.sort_unstable();
            settled.live_owned.dedup();
            debug_assert_eq!(
                settled.live_owned,
                (declared..n)
                    .filter(|&r| self.resources[r].owned.as_ref().is_some_and(|o| !o.gone))
                    .collect::<Vec<_>>()
            );
            settled.failed_res = failed_res;
            settled.pending_mut = self.pending_mut.clone();
            settled.failed_mut = self.failed_mut.clone();
            settled.store_readers = store_readers;
            settled.store_revision = revision;
            settled.families = settled_families;
            settled.uploads = self.uploads.marks.clone();
            self.settled = Some(settled);
        } else {
            let mut pending_res = vec![false; n];
            let mut current_res = vec![false; n];
            let mut resource_args = vec![Vec::new(); n];
            for (i, slot) in (0..work.declared)
                .map(|r| (r, r))
                .chain(work.runtime_order.iter().copied())
            {
                pending_res[i] = work.pending_res[slot];
                current_res[i] = work.current_res[slot];
                resource_args[i] = std::mem::take(&mut work.resource_args[slot]);
            }
            let live_owned: Vec<usize> = (declared..n)
                .filter(|&r| self.resources[r].owned.as_ref().is_some_and(|o| !o.gone))
                .collect();
            self.replace_settled(Some(Settled {
                header: SettledHeader {
                    slots: self.slots.clone(),
                    now_ms: self.now_ms,
                    failed_res,
                    pending_mut: self.pending_mut.clone(),
                    failed_mut: self.failed_mut.clone(),
                    store_readers,
                    store_revision: revision,
                    families: settled_families,
                    live_owned,
                    had_writes: false,
                    uploads: self.uploads.marks.clone(),
                },
                rows: SettledRows::new(pending_res, current_res, resource_args),
            }));
        }
        self.derive_store_dependent = derive_store_dependent;
        self.derives = derives;
        let mut affected_pending: Vec<usize> = Vec::new();
        for (i, slot) in (0..work.declared)
            .map(|r| (r, r))
            .chain(work.runtime_order.iter().copied())
        {
            #[cfg(test)]
            super::super::each::count_publish_visit();
            let next_value = work.resources[slot].take();
            let next_state = work.states[slot].take();
            let next_awaiting = work.awaiting[slot];
            let value_same = match (&self.resources[i].value, &next_value) {
                (Some(a), Some(b)) => a.ptr_eq(b),
                (None, None) => true,
                _ => false,
            };
            let state_same = match (&self.resources[i].state, &next_state) {
                (Some(a), Some(b)) => a.same_as(b),
                (None, None) => true,
                _ => false,
            };
            if value_same && state_same && self.resources[i].awaiting == next_awaiting {
                continue;
            }
            let row = &mut self.resources[i];
            row.value = next_value;
            row.state = next_state;
            if row.awaiting != next_awaiting {
                row.awaiting = next_awaiting;
                affected_pending.push(i);
            }
        }
        for (idx, &adopted) in work.adopted.iter().enumerate().take(work.declared()) {
            if adopted {
                self.adopt_one(idx);
            }
        }
        for r_idx in 0..work.runtime_pairs().len() {
            let (i, slot) = work.runtime_pairs()[r_idx];
            if work.adopted[slot] {
                self.adopt_one(i);
            }
        }
        // Record write presence BEFORE retiring writes so a pass that showed
        // an optimistic overlay (including `show_landed` retiring in this
        // commit) runs dense settlement once on the next commit to clear it.
        let had_writes = !self.writes.records.is_empty();
        self.let_go_members(leaving);
        self.retire_writes(retired, leaving);
        if let Some(settled) = self.settled.as_mut() {
            settled.had_writes = had_writes;
        }
        debug_assert!(
            work.is_sparse() || had_writes || self.resources.iter().all(|r| r.overlay.is_none()),
            "dense settlement with no writes must leave no stale overlays"
        );
        for (idx, effect) in work.effects.iter().enumerate().take(work.declared()) {
            if matches!(effect, RequestEffect::Answered) {
                let (released, removed) = self.forget_ticket_removed(Target::Resource(idx));
                if removed || !released {
                    affected_pending.push(idx);
                }
            }
        }
        for r_idx in 0..work.runtime_pairs().len() {
            let (i, slot) = work.runtime_pairs()[r_idx];
            if matches!(work.effects[slot], RequestEffect::Answered) {
                let (released, removed) = self.forget_ticket_removed(Target::Resource(i));
                if removed || !released {
                    affected_pending.push(i);
                }
            }
        }
        let mut kept = Vec::new();
        let mut publish_effect = |runner: &mut Self, i: usize, effect: RequestEffect| match effect {
            RequestEffect::Later {
                args,
                requests,
                mode,
            } => {
                let source = runner.plan.str(runner.resource_row(i).source).to_string();
                runner.enqueue_requests(Target::Resource(i), source, args, requests, mode);
                affected_pending.push(i);
            }
            RequestEffect::Wait {
                args,
                reasks,
                forced,
                why,
            } => {
                let source = runner.plan.str(runner.resource_row(i).source).to_string();
                runner.hold_reask(i, source, args, reasks, forced, &why);
                affected_pending.push(i);
            }
            RequestEffect::Keep { args, value, order } => {
                kept.push((order, i, args, value));
                affected_pending.push(i);
            }
            RequestEffect::None | RequestEffect::Answered => {}
        };
        for idx in 0..work.declared() {
            let effect = std::mem::replace(&mut work.effects[idx], RequestEffect::None);
            publish_effect(self, idx, effect);
        }
        for r_idx in 0..work.runtime_pairs().len() {
            let (i, slot) = work.runtime_pairs()[r_idx];
            let effect = std::mem::replace(&mut work.effects[slot], RequestEffect::None);
            publish_effect(self, i, effect);
        }
        self.keep_settled_asks(kept);
        // The flags follow the tickets and what awaits its source.
        if work.is_sparse() && leaving.is_empty() && self.unsent.is_empty() && !mutations_unsynced {
            for (i, slot) in work.ordered_pairs() {
                if self.resources[i].pending != work.pending_res[slot] {
                    self.resources[i].pending = work.pending_res[slot];
                }
                if self.resources[i].current != work.current_res[slot] {
                    self.resources[i].current = work.current_res[slot];
                }
            }
            affected_pending.sort_unstable();
            affected_pending.dedup();
            for i in affected_pending {
                self.reconcile_published_resource_pending(i);
            }
            #[cfg(debug_assertions)]
            debug_assert!(self.pending_mut_in_sync());
            #[cfg(debug_assertions)]
            debug_assert!(self.active_pending_in_sync(work));
        } else {
            self.sync_pending_flags();
            self.reconcile_settled_runtime_flags();
        }
        // A forced resource not asked in this settlement (an argument
        // still pending, a source not ready) is forced at the next one
        // that can ask it (LLP 1054.000.000 D2).
        self.refresh_next = force;
        debug_assert!(self.reconciling.is_empty(), "{:?}", self.reconciling);
        pass_effects.publish(self);
        self.clear_dirty_members();
    }

    pub(super) fn keep_now(
        &mut self,
        i: usize,
        args: &[Value],
        value: Kept,
        keep_order: &mut usize,
    ) -> Result<RequestEffect, RunnerError> {
        if self.is_placeholder_row(i) {
            self.refuse_held_at_once(i)?;
            unreachable!()
        }
        let order = *keep_order;
        *keep_order += 1;
        Ok(RequestEffect::Keep {
            args: args.to_vec(),
            value,
            order,
        })
    }

    /// `hold` is, when the source is held, how many asks `fail source` had
    /// failed for it before this one: more now means it failed this one.
    pub(super) fn settle_failure(
        &mut self,
        i: usize,
        args: &[Value],
        failure: crate::failure::Failure,
        hold: Option<u64>,
        keep_order: &mut usize,
        pass_effects: &mut super::effects::PassEffects,
    ) -> Result<(RequestEffect, bool), RunnerError> {
        if let Some(before) = hold {
            self.source_fault_ask = None;
            let source = self.plan.str(self.resource_row(i).source);
            let kept = Kept::Failure(failure, self.faults.source_failures(source) > before);
            return Ok((self.keep_now(i, args, kept, keep_order)?, true));
        }
        let source_fault = self.source_fault_ask.take() == Some(i);
        pass_effects.record_failure(
            i,
            failure.message.clone(),
            failure.is_overrun(),
            source_fault,
        );
        self.resources[i].failed_args = Some(args.to_vec());
        self.resources[i].failed_why = Some(failure);
        Ok((RequestEffect::Answered, false))
    }

    /// Settle derives and resources in plan order, retrying pending inputs until
    /// all settle or a cycle refuses the commit. At boot a resource can take a
    /// compiled answer whose arguments match (LLP 1038 D5).
    pub(in crate::runner) fn settle(&mut self, boot: bool) -> Result<(), RunnerError> {
        self.settle_with_flags(boot, None, &[], false)
    }

    pub(in crate::runner) fn settle_with_mutations_unsynced(
        &mut self,
        boot: bool,
        mutations_unsynced: bool,
    ) -> Result<(), RunnerError> {
        self.settle_with_flags(boot, None, &[], mutations_unsynced)
    }

    pub(in crate::runner) fn settle_with_read(
        &mut self,
        boot: bool,
        ordinary: Option<usize>,
        waiting: &[usize],
    ) -> Result<(), RunnerError> {
        self.settle_with_flags(boot, ordinary, waiting, false)
    }
}
