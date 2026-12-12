//! A resource over a list (LLP 1017.000 P4c, amended 2026-11-04): `resource
//! r = source(x) for x in list [key=k] as shape S`. The runner keeps one
//! request for each element, keyed as a `for` row is: each element is a
//! member, a runtime row of its own after the declared resources, that asks
//! the source with the element as its one parameter and settles as any
//! resource does. An element that joins adds a member; one that leaves lets
//! only its member's request go; the others go on. `r` itself asks nothing:
//! it reads its members' answers as `S[]` in the list's order, pending or
//! failed when any member is.

#[path = "each_index.rs"]
mod index;
pub(super) use index::{PositionSet, SecretReaders};

use super::settlement::{InputStatus, Progress, Work};
use super::{DataSource, FaultRow, Runner, RunnerError, Target};
use crate::held::{Held, LazyList};
use crate::vm::{self, Env, Trap};
use exact_plan::Value;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Where one member row appears in a keyed family's list order.
#[derive(Clone)]
pub(super) enum MemberPositions {
    One(usize),
    Many(Vec<usize>),
}

impl MemberPositions {
    #[inline]
    pub(super) fn first(&self) -> usize {
        match self {
            Self::One(p) => *p,
            Self::Many(ps) => ps[0],
        }
    }

    fn push(&mut self, pos: usize) {
        match self {
            Self::One(first) => {
                let first = *first;
                *self = Self::Many(vec![first, pos]);
            }
            Self::Many(ps) => ps.push(pos),
        }
    }

    fn for_each(&self, mut f: impl FnMut(usize)) {
        match self {
            Self::One(p) => f(*p),
            Self::Many(ps) => {
                for &p in ps {
                    f(p);
                }
            }
        }
    }
}

/// Committed snapshot of one keyed resource family for O(1) incremental
/// settlement when its list, keys, shared arguments, and gate are unchanged.
#[derive(Clone)]
pub(super) struct SettledFamily {
    pub(super) order: Rc<Vec<usize>>,
    /// Distinct listed member row -> position(s) in `order`.
    pub(super) positions: Rc<HashMap<usize, MemberPositions>>,
    /// Distinct listed members with `pending == true`.
    pub(super) pending_count: usize,
    /// Distinct listed members with `current == false`.
    pub(super) non_current_count: usize,
    /// First positions in `order` of failed members, so `first()` yields the
    /// earliest failed position in list order (`order[pos]` is its row).
    pub(super) failed_positions: PositionSet,
    /// First positions in `order` of listed members reading each granted secret
    /// ID (structurally shared 16-way radix map bounded by `Store::secret_id_len()`).
    pub(super) secret_readers: SecretReaders,
    /// First positions in `order` of listed members with unknown secret reads
    /// (`StoreReadSet::All`, e.g. `store_reader && !reads_known`).
    pub(super) wildcard_store_readers: PositionSet,
    /// First positions in `order` of awake listed members that matched an
    /// in-flight `UploadEnd::Sent(_)` mark, so later commits join authority
    /// into their live upload tickets via `keep_upload_context`.
    pub(super) sent_upload_members: PositionSet,
    /// Inputs actually read when establishing `order` (`list` and taken `key`
    /// branches), so untaken key branches do not force full family settlement.
    pub(super) each_reads: Rc<crate::instance::DepReads>,
    /// Inputs actually read by the family's `when` gate across listed members.
    pub(super) gate_reads: Rc<crate::instance::DepReads>,
    /// Per-argument inputs actually read across listed members, in arg order.
    pub(super) arg_reads: Rc<Vec<crate::instance::DepReads>>,
    pub(super) shown: Held,
    pub(super) answer: Held,
}

impl SettledFamily {
    #[inline]
    pub(super) fn has_wildcard_store_reader(&self) -> bool {
        self.wildcard_store_readers.count() > 0
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn has_any_secret_reader(&self) -> bool {
        self.has_wildcard_store_reader() || !self.secret_readers.is_empty()
    }

    pub(super) fn record_pos_reads(
        &mut self,
        first_pos: usize,
        reads: &crate::StoreReadSet,
        store: &crate::Store,
    ) {
        match reads {
            crate::StoreReadSet::None => {
                self.wildcard_store_readers.set(first_pos, false);
            }
            crate::StoreReadSet::All => {
                self.wildcard_store_readers.set(first_pos, true);
            }
            crate::StoreReadSet::Names(names) => {
                self.wildcard_store_readers.set(first_pos, false);
                for name in names {
                    if let Some(id) = store.secret_id(name) {
                        self.secret_readers.insert(id, first_pos);
                    } else {
                        debug_assert!(false, "secret {name:?} missing from Store::granted_index");
                        self.wildcard_store_readers.set(first_pos, true);
                    }
                }
            }
        }
    }

    pub(super) fn record_member_reads(
        &mut self,
        member_row: usize,
        reads: &crate::StoreReadSet,
        store: &crate::Store,
    ) {
        if let Some(pos) = self.positions.get(&member_row) {
            self.record_pos_reads(pos.first(), reads, store);
        }
    }

    pub(super) fn for_each_store_affected(
        &self,
        store: &crate::Store,
        since_rev: u64,
        mut f: impl FnMut(usize),
    ) {
        debug_assert!(!self.has_wildcard_store_reader());
        if store.revision() <= since_rev || self.secret_readers.is_empty() {
            return;
        }
        for id in store.changed_ids_since(since_rev) {
            if let Some(set) = self.secret_readers.get(id) {
                set.for_each_set(|pos| f(self.order[pos]));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn from_full(
        order: Vec<usize>,
        work: &Work,
        resources: &[super::resources::ResourceRow],
        store: &crate::Store,
        each_reads: Rc<crate::instance::DepReads>,
        gate_reads: Rc<crate::instance::DepReads>,
        arg_reads: Rc<Vec<crate::instance::DepReads>>,
        shown: Held,
        answer: Held,
    ) -> Self {
        let len = order.len();
        let mut positions: HashMap<usize, MemberPositions> = HashMap::with_capacity(len);
        let mut pending_count = 0usize;
        let mut non_current_count = 0usize;
        let mut failed_positions = PositionSet::empty(len);
        let mut secret_readers = SecretReaders::empty(store.secret_id_len(), len);
        let mut wildcard_store_readers = PositionSet::empty(len);
        let mut sent_upload_members = PositionSet::empty(len);
        for (pos, &m) in order.iter().enumerate() {
            match positions.entry(m) {
                std::collections::hash_map::Entry::Vacant(slot_entry) => {
                    slot_entry.insert(MemberPositions::One(pos));
                    let slot = work.slot(m).expect("listed member active in work");
                    if work.pending_res[slot] {
                        pending_count += 1;
                    }
                    if !work.current_res[slot] {
                        non_current_count += 1;
                    }
                    if resources[m].failed_args.is_some() {
                        failed_positions.set_failed(pos, true);
                    }
                    if work.sent_upload[slot] {
                        sent_upload_members.set(pos, true);
                    }
                    match resources[m].effective_secret_reads() {
                        crate::StoreReadSet::None => {}
                        crate::StoreReadSet::All => wildcard_store_readers.set(pos, true),
                        crate::StoreReadSet::Names(names) => {
                            for name in names {
                                if let Some(id) = store.secret_id(name) {
                                    secret_readers.insert(id, pos);
                                } else {
                                    debug_assert!(
                                        false,
                                        "secret {name:?} missing from Store::granted_index"
                                    );
                                    wildcard_store_readers.set(pos, true);
                                }
                            }
                        }
                    }
                }
                std::collections::hash_map::Entry::Occupied(mut existing) => {
                    existing.get_mut().push(pos);
                }
            }
        }
        debug_assert!(pending_count <= positions.len());
        debug_assert!(non_current_count <= positions.len());
        debug_assert!(failed_positions.count() <= positions.len());
        debug_assert!(wildcard_store_readers.count() <= positions.len());
        debug_assert!(sent_upload_members.count() <= positions.len());
        debug_assert!(shown.list().is_some() && answer.list().is_some());
        Self {
            order: Rc::new(order),
            positions: Rc::new(positions),
            pending_count,
            non_current_count,
            failed_positions,
            secret_readers,
            wildcard_store_readers,
            sent_upload_members,
            each_reads,
            gate_reads,
            arg_reads,
            shown,
            answer,
        }
    }
}

/// Whether keyed family `i` can reuse its committed list and key membership,
/// must wait for an unsettled input that establishing those keys actually read,
/// or must re-evaluate `list` and `key`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EachReuse {
    Reuse,
    Wait,
    Recompute,
}

/// How one keyed family is being settled in the current pass.
pub(super) enum FamilyMode {
    /// List and keys are unchanged from `SettledFamily`; `members_ready` turns
    /// `true` at the declared/runtime sweep boundary once shared arguments and
    /// gate are confirmed unchanged, so only `dirty` listed members settle.
    Incremental {
        dirty: Vec<usize>,
        members_ready: bool,
    },
    /// Full evaluation of list, keys, join, and every listed member.
    Full {
        order: Vec<usize>,
        rows: HashSet<usize>,
        each_reads: Rc<crate::instance::DepReads>,
        gate_reads: crate::instance::DepReads,
        arg_reads: Vec<crate::instance::DepReads>,
    },
}

#[cfg(test)]
pub(super) fn count_member_settled() {
    scale_tests::count_member_settled();
}

#[cfg(test)]
pub(super) fn count_publish_visit() {
    scale_tests::count_publish_visit();
}

#[cfg(test)]
pub(super) fn count_asks_again_scan() {
    scale_tests::count_asks_again_scan();
}

#[cfg(test)]
pub(super) fn count_pending_probe() {
    scale_tests::count_pending_probe();
}

#[cfg(test)]
pub(super) fn count_checkpoint_copy() {
    scale_tests::count_checkpoint_copy();
}

/// One element's request.
#[derive(Clone)]
pub(super) struct Member {
    pub(super) row: exact_plan::ResourcesRow,
    /// The resource over the list.
    pub(super) family: usize,
    /// The element's canonical key (strings, ECMA-262 numbers with `-0` as `0`, bools), shared with JS `each.js`.
    pub(super) key: String,
    /// The element, the one parameter its arguments read.
    pub(super) item: Value,
    /// Its element left the list: its request was let go, and it settles
    /// to nothing until an element that joins the family takes its row.
    pub(super) gone: bool,
}

/// A rendered page's answers for one list's elements, or for the instances
/// that own one resource.
#[derive(Clone)]
pub(super) struct PageAnswers {
    answers: Vec<FaultRow>,
    by_path: HashMap<String, Vec<usize>>,
    /// The answer after the last one taken.
    next: usize,
    /// The row and answer index of each take, in order.
    taken: Vec<(usize, usize)>,
    /// The store's revision when the boot took the page's answers, which an
    /// element's answer stands for, as a declared seed's does: a store write
    /// in the boot's own settlement asks a store reader again.
    store_revision: u64,
}

impl PageAnswers {
    pub(super) fn new(answers: Vec<FaultRow>, store_revision: u64) -> PageAnswers {
        let mut by_path = HashMap::<_, Vec<_>>::new();
        for (at, answer) in answers.iter().enumerate() {
            if let Some(path) = &answer.path {
                by_path.entry(path.clone()).or_default().push(at);
            }
        }
        PageAnswers {
            answers,
            by_path,
            next: 0,
            taken: Vec::new(),
            store_revision,
        }
    }

    pub(super) fn has_path(&self, path: &str) -> bool {
        self.by_path.contains_key(path)
    }

    /// An answer at `args`, the one of the instance at `path` for an
    /// instance, whose sibling at equal arguments may have shown another
    /// answer or none. Elements with equal arguments make the same request,
    /// so each takes an answer at those arguments, in the page's order. Look
    /// first at the answer after the last one taken: the boot makes the
    /// elements in the list's order, and the page wrote their answers in the
    /// order of their rows, which is the list's unless the list changed
    /// during the render. An element the list moved is found by a scan; one
    /// the render did not answer costs a scan that finds nothing.
    fn take(
        &mut self,
        row: usize,
        path: Option<&str>,
        fallback: bool,
        args: &[Value],
    ) -> Option<&FaultRow> {
        let keyed = path.and_then(|path| {
            let candidates = self.by_path.get(path)?;
            let next = candidates.partition_point(|&at| at < self.next);
            candidates[next..]
                .iter()
                .chain(&candidates[..next])
                .copied()
                // A row the render left asleep, or one a source rule settled, is
                // its path's at any arguments, as a declared resource's is;
                // settlement then decides from the arguments whether its failure
                // stands and whether to ask (`seed_page_row`).
                .find(|&at| {
                    let a = &self.answers[at];
                    a.asleep || a.is_fault() || a.match_args() == args
                })
        });
        let at = keyed.or_else(|| {
            (path.is_none() || fallback).then(|| {
                let count = self.answers.len();
                (0..count)
                    .map(|step| (self.next + step) % count)
                    .find(|&at| {
                        self.answers[at].path.is_none() && self.answers[at].match_args() == args
                    })
            })?
        })?;
        if keyed.is_none() || !fallback {
            self.next = at + 1;
        }
        self.taken.push((row, at));
        Some(&self.answers[at])
    }

    /// How many of the answers an element took.
    pub(super) fn taken(&self) -> usize {
        self.taken
            .iter()
            .map(|(_, at)| at)
            .collect::<HashSet<_>>()
            .len()
    }
}

enum GateWait {
    Open,
    Pending,
    ClosedOrError,
}

/// Merge a settled full-mode member's observed `gate` and per-arg reads into
/// its family's `FamilyMode::Full` accumulator.
pub(super) fn merge_member_reads(
    lists: &mut std::collections::BTreeMap<usize, FamilyMode>,
    family: usize,
    gate_obs: Option<&crate::instance::DepReads>,
    arg_obs: Option<&[Option<crate::instance::DepReads>]>,
) {
    let Some(FamilyMode::Full {
        gate_reads,
        arg_reads,
        ..
    }) = lists.get_mut(&family)
    else {
        return;
    };
    if let Some(obs) = gate_obs {
        gate_reads.merge(obs);
    }
    if let Some(obs_list) = arg_obs {
        debug_assert_eq!(obs_list.len(), arg_reads.len());
        for (dst, src) in arg_reads.iter_mut().zip(obs_list) {
            if let Some(obs) = src {
                dst.merge(obs);
            }
        }
    }
}

/// Whether member row `i` is listed in `order`, looked up through `rows`.
pub(super) fn has_member(order: &[usize], rows: &HashSet<usize>, i: usize) -> bool {
    #[cfg(test)]
    scale_tests::count_row();
    let hit = rows.contains(&i);
    debug_assert_eq!(hit, order.contains(&i));
    hit
}

impl<D: DataSource> Runner<D> {
    /// The resource rows the plan declares; the members follow them.
    pub fn declared_resources(&self) -> &[exact_plan::ResourcesRow] {
        &self.plan.resources
    }

    /// Whether row `i` is a resource over a list.
    pub(super) fn is_family(&self, i: usize) -> bool {
        self.resource_row(i).each.len != 0
    }

    /// Row `i`'s element, when it is a member.
    pub(super) fn member(&self, i: usize) -> Option<&Member> {
        self.resources.get(i).and_then(|row| row.member.as_ref())
    }

    /// Record that runtime resource row `i` mutated outside settlement and must
    /// be settled on the next pass.
    #[inline]
    pub(super) fn mark_member_dirty(&mut self, i: usize) {
        if i >= self.plan.resources.len() && !self.resources[i].dirty {
            self.resources[i].dirty = true;
            self.dirty_members.push(i);
        }
    }

    /// Clear all pending dirty runtime member markers after settlement publishes.
    pub(super) fn clear_dirty_members(&mut self) {
        for m in self.dirty_members.drain(..) {
            if let Some(row) = self.resources.get_mut(m) {
                row.dirty = false;
            }
        }
        debug_assert!(self.resources.iter().all(|row| !row.dirty));
    }

    /// Evaluate a settlement gate or argument expression, optionally recording
    /// executed input reads when settling a keyed family member in full mode.
    pub(super) fn eval_settle_expr(
        &self,
        code: exact_plan::Code,
        env: &Env<'_>,
        scratch: &mut vm::Scratch,
        observe: bool,
        allow_param0: bool,
    ) -> (Result<vm::Outcome, Trap>, Option<crate::instance::DepReads>) {
        if !observe {
            return (
                vm::eval_reusing(self.plan.code(code), env, &[], scratch),
                None,
            );
        }
        let observed = std::cell::RefCell::new(crate::instance::DepReads::default());
        let deps = self.sites.deps();
        let record = |env: &Env<'_>, ins: &vm::Instruction| {
            deps.record_observed(env.plan, &mut observed.borrow_mut(), ins, allow_param0);
        };
        let res = vm::eval_observing(self.plan.code(code), env, &[], scratch, &record);
        (res, Some(observed.into_inner()))
    }

    #[cfg(debug_assertions)]
    pub(super) fn verify_family_observed_reads(
        &self,
        fam: usize,
        gate_reads: &crate::instance::DepReads,
        arg_reads: &[crate::instance::DepReads],
    ) {
        let deps = self.sites.deps();
        let check = |observed: &crate::instance::DepReads,
                     static_reads: &crate::instance::DepReads,
                     what: &str| {
            if !static_reads.opaque && !static_reads.row_slots && static_reads.frames == 0 {
                debug_assert!(!observed.opaque && !observed.row_slots && observed.frames == 0);
                debug_assert!(
                    deps.inputs(observed)
                        .all(|inp| deps.inputs(static_reads).any(|s| s == inp)),
                    "observed {what} exceeded static deps"
                );
            }
        };
        check(gate_reads, &deps.resource_gate[fam], "gate_reads");
        debug_assert_eq!(arg_reads.len(), deps.resource_family_args[fam].len());
        for (obs, static_arg) in arg_reads.iter().zip(&deps.resource_family_args[fam]) {
            check(obs, static_arg, "arg_reads");
        }
    }

    /// Mark a rolled-back reply store reader dirty and ensure committed family
    /// metadata records its effective secret read set and effective store revision.
    pub(super) fn note_reply_reader_dirty(&mut self, i: usize) {
        self.mark_member_dirty(i);
        if let Some(family) = self.member(i).map(|m| m.family) {
            let reads = self.resources[i].effective_secret_reads().clone();
            if let Some(rev) = self.settled.as_ref().map(|s| s.store_revision) {
                if self.resources[i]
                    .state
                    .as_ref()
                    .is_some_and(|s| !s.asleep && rev > s.store_revision)
                    && !self.asks_again_after_reply(i)
                {
                    self.resources[i]
                        .state
                        .as_mut()
                        .expect("checked")
                        .store_revision = rev;
                }
            }
            if let Some(settled) = self.settled.as_mut() {
                if let Some(Some(sf)) = settled.families.get_mut(family) {
                    sf.record_member_reads(i, &reads, &self.store);
                }
            }
        }
    }

    /// Classify whether keyed family `i` can reuse its committed list and key
    /// membership, wait for an unsettled observed input, or recompute `elements`.
    /// Shared arguments and gates are checked separately at the declared/runtime
    /// sweep boundary ([`Self::resolve_incremental_families`]) so later-declared
    /// shared dependencies settle in the same sweep as full evaluation.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn family_each_reuse(
        &self,
        i: usize,
        sparse_work: bool,
        passes: usize,
        force: &[usize],
        refreshing: &[usize],
        ordinary: Option<usize>,
        waiting: &[usize],
        now: &Progress<'_>,
    ) -> EachReuse {
        if self.full || !sparse_work || passes > 1 || !waiting.is_empty() {
            return EachReuse::Recompute;
        }
        let Some(base) = self.settled.as_ref() else {
            return EachReuse::Recompute;
        };
        let Some(prev) = base.families.get(i).and_then(Option::as_ref) else {
            return EachReuse::Recompute;
        };
        let row = self.resource_row(i);
        debug_assert!(row.placeholder.is_none() && row.initial.len == 0 && row.context == 0);
        if !self.writes.records.is_empty()
            || base.had_writes
            || !Rc::ptr_eq(&base.uploads, &self.uploads.marks)
            || self.resources[i].page_answers.is_some()
            || exact_plan::runner_owned_source(self.plan.str(row.source))
            || crate::native_geometry::is_geometry(self.plan.str(row.source))
            || !self.source_ready(self.plan.str(row.source))
            || force.contains(&i)
            || self.reconciling.contains(&i)
            || refreshing.contains(&i)
            || ordinary == Some(i)
            || (self.store.revision() != base.store_revision && prev.has_wildcard_store_reader())
        {
            return EachReuse::Recompute;
        }
        match self.input_status(&prev.each_reads, now) {
            InputStatus::Unchanged => EachReuse::Reuse,
            InputStatus::Waiting => EachReuse::Wait,
            InputStatus::Changed => EachReuse::Recompute,
        }
    }

    /// Evaluate keyed family `fam`'s shared `when` gate once (`params = &[]`).
    fn family_gate_status(
        &self,
        fam: usize,
        declared: usize,
        derives: &[Option<Value>],
        derive_store_dependent: &[bool],
        work: &Work,
        scratch: &mut vm::Scratch,
    ) -> GateWait {
        let Some(gate) = self.resource_row(fam).gate.iter().next() else {
            return GateWait::Open;
        };
        let code = self.plan.arg(gate).expr;
        let env = self.settle_env(declared, derives, derive_store_dependent, work, &[]);
        match vm::eval_reusing(self.plan.code(code), &env, &[], scratch) {
            Ok(o) if o.value == Value::Bool(true) => GateWait::Open,
            Ok(_) => GateWait::ClosedOrError,
            Err(Trap::Pending { .. }) => GateWait::Pending,
            Err(_) => GateWait::ClosedOrError,
        }
    }

    /// Check keyed family `fam`'s arguments in evaluation order after confirming
    /// its shared gate is open and its combined arguments are `InputStatus::Waiting`.
    ///
    /// Returns `true` when evaluation hits `Trap::Pending` before reaching any
    /// item-dependent branch (`JumpIfFalse`, `JumpIfNone`, `Map`, `Filter` after
    /// `LoadParam(0)`), proving every member traps `Trap::Pending` identically so
    /// the family can defer to the next sweep in O(1).
    #[allow(clippy::too_many_arguments)]
    fn family_args_pending(
        &self,
        fam: usize,
        sample_member: usize,
        prev_arg_reads: &[crate::instance::DepReads],
        declared: usize,
        derives: &[Option<Value>],
        derive_store_dependent: &[bool],
        work: &Work,
        now: &Progress<'_>,
        scratch: &mut vm::Scratch,
    ) -> bool {
        let row = self.resource_row(fam);
        debug_assert_eq!(prev_arg_reads.len(), row.args.len as usize);
        let params = self.member_params(sample_member);
        for (a, obs_reads) in row.args.iter().zip(prev_arg_reads) {
            match self.input_status(obs_reads, now) {
                InputStatus::Unchanged => continue,
                InputStatus::Changed => return false,
                InputStatus::Waiting => {
                    let code = self.plan.arg(a).expr;
                    let env =
                        self.settle_env(declared, derives, derive_store_dependent, work, params);
                    let saw_param0 = std::cell::Cell::new(false);
                    let saw_item_branch = std::cell::Cell::new(false);
                    let observe = |_: &Env<'_>, ins: &vm::Instruction| match ins.op {
                        exact_plan::Opcode::LoadParam if ins.args[0] == 0 => saw_param0.set(true),
                        exact_plan::Opcode::JumpIfFalse
                        | exact_plan::Opcode::JumpIfNone
                        | exact_plan::Opcode::Map
                        | exact_plan::Opcode::Filter
                            if saw_param0.get() =>
                        {
                            saw_item_branch.set(true);
                        }
                        _ => {}
                    };
                    match vm::eval_observing(self.plan.code(code), &env, &[], scratch, &observe) {
                        Ok(_) => {
                            if saw_item_branch.get() {
                                return false;
                            }
                            continue;
                        }
                        Err(Trap::Pending { .. }) => return !saw_item_branch.get(),
                        Err(_) => return false,
                    }
                }
            }
        }
        false
    }

    /// Check shared arguments and gates for every keyed family currently in
    /// `FamilyMode::Incremental { members_ready: false }` at the boundary
    /// between declared rows (`0..declared`) and runtime rows (`declared..`).
    ///
    /// Activates members whose recorded secret reads changed during declared
    /// rows, promotes a family in place to `FamilyMode::Full` when a shared
    /// input changed, an unknown store dependency exists, or a statically
    /// `Waiting` argument expression can branch per item or resolves without
    /// trapping `Pending`, and marks `members_ready = true` when all shared
    /// inputs are unchanged. Returns whether any family advanced.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_incremental_families(
        &self,
        rev_at_pass_start: u64,
        lists: &mut std::collections::BTreeMap<usize, FamilyMode>,
        derives: &[Option<Value>],
        derive_store_dependent: &[bool],
        derive_changed: &[bool],
        slot_unchanged: &[std::cell::Cell<u8>],
        work: &mut Work,
        scratch: &mut vm::Scratch,
    ) -> bool {
        let declared = self.plan.resources.len();
        let pending_families: Vec<usize> = lists
            .iter()
            .filter_map(|(&fam, mode)| match mode {
                FamilyMode::Incremental {
                    members_ready: false,
                    ..
                } => Some(fam),
                _ => None,
            })
            .collect();
        if pending_families.is_empty() {
            return false;
        }
        let base = self.settled.as_ref().expect("incremental requires settled");
        let store_changed_in_pass = self.store.revision() > rev_at_pass_start;
        let mut advanced = false;
        for fam in pending_families {
            let prev = base.families[fam]
                .as_ref()
                .expect("incremental requires settled family");
            if store_changed_in_pass && prev.has_wildcard_store_reader() {
                let order = (*prev.order).clone();
                let rows: HashSet<usize> = prev.positions.keys().copied().collect();
                for &m in &order {
                    self.ensure_work(work, m);
                }
                work.sort_runtime_order();
                lists.insert(
                    fam,
                    FamilyMode::Full {
                        order,
                        rows,
                        each_reads: Rc::clone(&prev.each_reads),
                        gate_reads: Default::default(),
                        arg_reads: vec![
                            Default::default();
                            self.resource_row(fam).args.len as usize
                        ],
                    },
                );
                advanced = true;
                continue;
            }
            if store_changed_in_pass {
                let mut extra = Vec::new();
                prev.for_each_store_affected(&self.store, rev_at_pass_start, |m| extra.push(m));
                if !extra.is_empty() {
                    extra.sort_unstable();
                    extra.dedup();
                    for &m in &extra {
                        self.ensure_work(work, m);
                    }
                    work.sort_runtime_order();
                    if let Some(FamilyMode::Incremental { dirty, .. }) = lists.get_mut(&fam) {
                        for m in extra {
                            if let Err(at) = dirty.binary_search(&m) {
                                dirty.insert(at, m);
                            }
                        }
                    }
                }
            }
            let promote = if prev.order.is_empty() {
                false
            } else {
                let now = Progress {
                    derives,
                    derive_changed,
                    resources: &work.settled_res[..declared],
                    resource_changed: &work.resource_changed[..declared],
                    pending_res: &work.pending_res[..declared],
                    current_res: &work.current_res[..declared],
                    slot_unchanged,
                };
                let gate = self.input_status(&prev.gate_reads, &now);
                let mut args = InputStatus::Unchanged;
                for arg_reads in prev.arg_reads.iter() {
                    match self.input_status(arg_reads, &now) {
                        InputStatus::Unchanged => {}
                        InputStatus::Waiting => args = InputStatus::Waiting,
                        InputStatus::Changed => {
                            args = InputStatus::Changed;
                            break;
                        }
                    }
                }
                if gate == InputStatus::Changed || args == InputStatus::Changed {
                    true
                } else if gate == InputStatus::Unchanged && args == InputStatus::Unchanged {
                    false
                } else {
                    match self.family_gate_status(
                        fam,
                        declared,
                        derives,
                        derive_store_dependent,
                        work,
                        scratch,
                    ) {
                        GateWait::Pending => continue,
                        GateWait::ClosedOrError => true,
                        GateWait::Open => {
                            if gate == InputStatus::Unchanged
                                && args == InputStatus::Waiting
                                && self.family_args_pending(
                                    fam,
                                    prev.order[0],
                                    &prev.arg_reads,
                                    declared,
                                    derives,
                                    derive_store_dependent,
                                    work,
                                    &now,
                                    scratch,
                                )
                            {
                                continue;
                            }
                            true
                        }
                    }
                }
            };
            if promote {
                let order = (*prev.order).clone();
                let rows: HashSet<usize> = prev.positions.keys().copied().collect();
                for &m in &order {
                    self.ensure_work(work, m);
                }
                work.sort_runtime_order();
                lists.insert(
                    fam,
                    FamilyMode::Full {
                        order,
                        rows,
                        each_reads: Rc::clone(&prev.each_reads),
                        gate_reads: Default::default(),
                        arg_reads: vec![
                            Default::default();
                            self.resource_row(fam).args.len as usize
                        ],
                    },
                );
            } else if let Some(FamilyMode::Incremental { members_ready, .. }) = lists.get_mut(&fam)
            {
                *members_ready = true;
            }
            advanced = true;
        }
        advanced
    }

    fn populate_skipped_member_at_rev(
        &self,
        m: usize,
        m_slot: usize,
        rev_before: u64,
        base: &super::settlement::Settled,
        work: &mut Work,
    ) {
        debug_assert!(self.resources[m].state.is_some());
        debug_assert!(self.resources[m].value.is_some());
        debug_assert_eq!(self.resources[m].pending, base.pending_res()[m]);
        debug_assert_eq!(self.resources[m].current, base.current_res()[m]);
        if let Some(state) = work.states[m_slot].as_mut().filter(|s| !s.asleep) {
            state.store_revision = rev_before;
        }
        work.resources[m_slot] = self.resources[m].value.clone();
        work.resource_args[m_slot] = base.all_resource_args()[m].clone();
        work.pending_res[m_slot] = base.pending_res()[m];
        work.current_res[m_slot] = base.current_res()[m];
        work.awaiting[m_slot] = self.resources[m].awaiting;
        work.settled_res[m_slot] = true;
        work.resource_changed[m_slot] = false;
    }

    /// After runtime row `writer_row` (`>= declared`) wrote to `self.store`
    /// during a sparse sweep, activate only listed members whose recorded
    /// secret reads changed (or promote the family to `FamilyMode::Full` when a
    /// member has unknown store reads).
    ///
    /// Affected members `m < writer_row` that sparse mode skipped earlier in
    /// this sweep are populated from their committed state at `rev_before`
    /// (matching full evaluation, so `has_stale_store_reader` triggers Pass 2
    /// identically); affected members `m > writer_row` are ensured unsettled so
    /// the current sweep settles them in ascending row order at the new store
    /// revision.
    pub(super) fn promote_store_reader_families(
        &self,
        writer_row: usize,
        rev_before: u64,
        lists: &mut std::collections::BTreeMap<usize, FamilyMode>,
        work: &mut Work,
    ) {
        debug_assert!(work.is_sparse());
        debug_assert!(writer_row >= self.plan.resources.len());
        debug_assert!(self.store.revision() > rev_before);
        let base = self.settled.as_ref().expect("sparse requires settled");
        let candidates: Vec<usize> = lists
            .iter()
            .filter_map(|(&fam, mode)| match mode {
                FamilyMode::Incremental {
                    members_ready: true,
                    ..
                } if !work.settled_res[fam] => Some(fam),
                _ => None,
            })
            .collect();
        if candidates.is_empty() {
            return;
        }
        let mut ensured_any = false;
        for fam in candidates {
            let prev = base.families[fam]
                .as_ref()
                .expect("incremental requires settled family");
            if prev.has_wildcard_store_reader() {
                let order = (*prev.order).clone();
                let rows: HashSet<usize> = prev.positions.keys().copied().collect();
                for &m in &order {
                    let m_slot = self.ensure_work(work, m);
                    ensured_any = true;
                    if m < writer_row && !work.settled_res[m_slot] {
                        self.populate_skipped_member_at_rev(m, m_slot, rev_before, base, work);
                    }
                }
                lists.insert(
                    fam,
                    FamilyMode::Full {
                        order,
                        rows,
                        each_reads: Rc::clone(&prev.each_reads),
                        gate_reads: (*prev.gate_reads).clone(),
                        arg_reads: (*prev.arg_reads).clone(),
                    },
                );
                continue;
            }
            let mut affected = Vec::new();
            prev.for_each_store_affected(&self.store, rev_before, |m| affected.push(m));
            if affected.is_empty() {
                continue;
            }
            affected.sort_unstable();
            affected.dedup();
            let Some(FamilyMode::Incremental { dirty, .. }) = lists.get_mut(&fam) else {
                unreachable!();
            };
            for m in affected {
                let m_slot = self.ensure_work(work, m);
                ensured_any = true;
                if let Err(at) = dirty.binary_search(&m) {
                    dirty.insert(at, m);
                }
                if m < writer_row && !work.settled_res[m_slot] {
                    self.populate_skipped_member_at_rev(m, m_slot, rev_before, base, work);
                }
            }
        }
        if ensured_any {
            work.sort_runtime_order();
        }
    }

    /// Member `i`'s state at `args` from the page the runner boots from,
    /// while its list's answers are held. Make it a store reader when its
    /// answer read the store, and ask it again as a seeded resource is, when
    /// the page says so: now when its source can answer (`force`), as the
    /// launch's own ask, not a refresh (`ask_at_launch`, LLP 1162.000 D1),
    /// else at `data_ready`.
    pub(super) fn seed_member(
        &mut self,
        i: usize,
        args: &[Value],
        force: Option<&mut Vec<usize>>,
    ) -> Option<super::ResourceState> {
        // A launch instance's request takes its page's answer as an element
        // does (LLP 1035.005.004 D8).
        let family = match self.owned_row(i) {
            Some(o) => o.site,
            None => self.member(i)?.family,
        };
        self.resources[family].page_answers.as_ref()?;
        let (path, fallback) = match self.owned_row(i) {
            Some(o) => (Some(o.path.clone()), false),
            None => (self.member(i).map(|m| m.key.clone()), true),
        };
        let page = self.resources[family].page_answers.as_mut()?;
        let store_revision = page.store_revision;
        let answer = page.take(i, path.as_deref(), fallback, args)?.clone();
        let closed = force.is_none();
        Some(
            self.seed_page_row(i, answer, store_revision, force, closed)
                .0,
        )
    }

    /// What row `i`'s arguments read as parameters: a member's element.
    pub(super) fn member_params(&self, i: usize) -> &[Value] {
        self.member(i)
            .map_or(&[], |m| std::slice::from_ref(&m.item))
    }

    /// Family `i`'s elements in the list's order: each element's key and
    /// the element, read against this pass's values, together with the exact
    /// inputs observed while evaluating the list and taken key branches.
    pub(super) fn elements(
        &self,
        i: usize,
        env: &Env<'_>,
        scratch: &mut vm::Scratch,
    ) -> Result<(Vec<(String, Value)>, crate::instance::DepReads), RunnerError> {
        let (list, key) = self
            .plan
            .resource_each(self.resource_row(i))
            .expect("a family");
        let observed = std::cell::RefCell::new(crate::instance::DepReads::default());
        let deps = self.sites.deps();
        let observe_list = |env: &Env<'_>, ins: &vm::Instruction| {
            deps.record_observed(env.plan, &mut observed.borrow_mut(), ins, false);
        };
        let Value::List(items) =
            vm::eval_observing(self.plan.code(list), env, &[], scratch, &observe_list)
                .map_err(|t| {
                    RunnerError::from(t).evaluated(|| {
                        format!(
                            "resource {:?} each subject",
                            self.plan.str(self.resource_row(i).name)
                        )
                    })
                })?
                .value
        else {
            return Err(RunnerError::from(Trap::TypeMismatch {
                pc: 0,
                op: exact_plan::Opcode::LoadResource,
            })
            .evaluated(|| {
                format!(
                    "resource {:?} each subject",
                    self.plan.str(self.resource_row(i).name)
                )
            }));
        };
        let observe_key = |env: &Env<'_>, ins: &vm::Instruction| {
            deps.record_observed(env.plan, &mut observed.borrow_mut(), ins, true);
        };
        let mut out = Vec::with_capacity(items.len());
        for item in items.iter() {
            #[cfg(test)]
            scale_tests::count_element_evaluated();
            let params = std::slice::from_ref(item);
            let key = vm::eval_observing(
                self.plan.code(key),
                &Env { params, ..*env },
                &[],
                scratch,
                &observe_key,
            )
            .map_err(|t| {
                RunnerError::from(t).evaluated(|| {
                    format!(
                        "resource {:?} each key",
                        self.plan.str(self.resource_row(i).name)
                    )
                })
            })?
            .value;
            let Some(key) = member_key(&key) else {
                let resource = self.plan.str(self.resource_row(i).name).to_string();
                return Err(RunnerError::ResourceKey { resource });
            };
            out.push((key, item.clone()));
        }
        let each_reads = observed.into_inner();
        #[cfg(debug_assertions)]
        {
            let static_reads = &deps.resource_each[i];
            if !static_reads.opaque && !static_reads.row_slots && static_reads.frames == 0 {
                debug_assert!(
                    !each_reads.opaque && !each_reads.row_slots && each_reads.frames == 0
                );
                debug_assert!(
                    deps.inputs(&each_reads)
                        .all(|inp| deps.inputs(static_reads).any(|s| s == inp)),
                    "observed each_reads exceeded static resource_each"
                );
            }
        }
        Ok((out, each_reads))
    }

    /// The members of family `i` for `elements`, in their order (an element
    /// whose key repeats an earlier one's reads that one's answer), the set of
    /// those member rows, the family's live members no element keys (which
    /// leave), and the members added for new keys.
    pub(super) fn join(
        &mut self,
        i: usize,
        elements: Vec<(String, Value)>,
    ) -> (Vec<usize>, HashSet<usize>, Vec<usize>, Vec<usize>) {
        let mut by_key = HashMap::with_capacity(elements.len());
        let mut free_rows = Vec::new();
        for (m, row) in self.resources.iter().enumerate() {
            #[cfg(test)]
            scale_tests::count_row();
            let Some(member) = row.member.as_ref().filter(|row| row.family == i) else {
                continue;
            };
            if member.gone && !self.pending.has_target(Target::Resource(m)) {
                free_rows.push(m);
            } else if !member.gone {
                by_key.entry(member.key.clone()).or_insert(m);
            }
        }
        free_rows.reverse();
        let mut order = Vec::with_capacity(elements.len());
        let mut rows = HashSet::with_capacity(elements.len());
        let mut added = Vec::new();
        for (key, item) in elements {
            #[cfg(test)]
            scale_tests::count_row();
            let found = by_key.get(&key).copied();
            debug_assert_eq!(
                found,
                self.resources.iter().enumerate().find_map(|(m, row)| {
                    row.member
                        .as_ref()
                        .filter(|row| row.family == i && !row.gone && row.key == key)
                        .map(|_| m)
                }),
            );
            let m = match found {
                Some(m) => m,
                None => {
                    let m = self.add_member(i, free_rows.pop(), key.clone(), item.clone());
                    by_key.insert(key, m);
                    added.push(m);
                    m
                }
            };
            if self.resources[m].state.is_none() {
                self.join_member_writes(i, m);
            }
            // A repeated key reads the first element's request.
            #[cfg(test)]
            scale_tests::count_row();
            let first = rows.insert(m);
            debug_assert_eq!(!first, order.contains(&m));
            if first {
                if let Some(Some(row)) = self.resources.get_mut(m).map(|row| &mut row.member) {
                    row.item = item;
                }
            }
            order.push(m);
        }
        let leaving = (self.resources.iter().map(|row| &row.member).enumerate())
            .filter(|(m, row)| {
                #[cfg(test)]
                scale_tests::count_row();
                row.as_ref().is_some_and(|row| {
                    if row.family != i || row.gone {
                        return false;
                    }
                    let listed = rows.contains(m);
                    debug_assert_eq!(listed, order.contains(m));
                    !listed
                })
            })
            .map(|(m, _)| m)
            .collect();
        (order, rows, leaving, added)
    }

    /// A member of family `i` for the element `item` keyed `key`: a copy of
    /// the family's row that asks for one element and answers its type. It
    /// reuses a departed member's row to bound growth across settlements,
    /// unless a request still holds it (LLP 1133.007 D13). A member a pass
    /// leaves unlisted keeps its row until the settlement stands.
    fn add_member(&mut self, i: usize, free: Option<usize>, key: String, item: Value) -> usize {
        debug_assert!(free.is_none_or(|m| {
            self.resources[m]
                .member
                .as_ref()
                .is_some_and(|row| row.family == i && row.gone)
                && !self.pending.has_target(Target::Resource(m))
        }));
        let mut row = self.resource_row(i).clone();
        row.ty = self.plan.types[row.ty.0 as usize]
            .elem
            .expect("a list type");
        row.each = Default::default();
        let mut resource = super::resources::ResourceRow {
            member: Some(Member {
                row,
                family: i,
                key,
                item,
                gone: false,
            }),
            ..Default::default()
        };
        if let Some(m) = free {
            self.refresh_next.retain(|r| *r != m);
            self.launch.retain(|r| *r != m);
            self.forget_resource_row(m);
            resource.dirty = self.resources[m].dirty;
            self.resources[m] = resource;
            m
        } else {
            let m = self.resources.len();
            self.resources.push(resource);
            m
        }
    }

    /// Family `i`'s shown list, raw answer list, and pending flag from a full
    /// settlement in `work`.
    pub(super) fn gather_from_work(
        &mut self,
        i: usize,
        order: &[usize],
        work: &Work,
    ) -> (Held, Held, bool) {
        let mut shown_items = Vec::with_capacity(order.len());
        let mut same_as_answer = true;
        let mut pending = false;
        let mut failed: Option<usize> = None;
        for &m in order {
            let slot = work.slot(m).expect("listed member active in work");
            let member_shown = work.resources[slot].as_ref().expect("settled");
            let member_answer = &work.states[slot].as_ref().expect("settled").value;
            if !Held::same(member_shown, member_answer) {
                same_as_answer = false;
            }
            shown_items.push(member_shown.get(&self.plan).clone());
            pending |= work.pending_res[slot];
            if failed.is_none() && self.resources[m].failed_args.is_some() {
                failed = Some(m);
            }
        }
        self.resources[i].failed_args = failed.map(|_| Vec::new());
        self.resources[i].failed_why = failed.and_then(|m| self.resources[m].failed_why.clone());
        let fresh = Held::lazy_list(LazyList::from_vec(shown_items));
        let shown = match &self.resources[i].value {
            Some(old) if old.list().is_some() && Held::equivalent(old, &fresh) => old.clone(),
            _ => fresh,
        };
        let answer = if same_as_answer {
            shown.clone()
        } else {
            Held::lazy_list(LazyList::from_vec(
                order
                    .iter()
                    .map(|&m| {
                        let slot = work.slot(m).expect("listed member active in work");
                        work.states[slot]
                            .as_ref()
                            .expect("settled")
                            .value
                            .get(&self.plan)
                            .clone()
                    })
                    .collect(),
            ))
        };
        (shown, answer, pending)
    }

    /// Update family `i`'s committed snapshot for only its `dirty` listed
    /// members settled in `work`.
    pub(super) fn gather_incremental(
        &mut self,
        i: usize,
        dirty: &[usize],
        work: &Work,
    ) -> SettledFamily {
        let base = self.settled.as_ref().expect("incremental requires settled");
        let prev = base.families[i]
            .as_ref()
            .expect("incremental requires settled family");
        debug_assert!(dirty.windows(2).all(|w| w[0] < w[1]));
        #[cfg(debug_assertions)]
        if !self.uploads.marks.is_empty() {
            for &m in prev.positions.keys() {
                if dirty.binary_search(&m).is_ok() {
                    continue;
                }
                let awake = self.resources[m].state.as_ref().is_some_and(|s| !s.asleep);
                let args = &base.all_resource_args()[m];
                let valid =
                    super::query::check_arguments(self.plan.str(self.resource_row(m).name), args)
                        .is_ok();
                debug_assert!(
                    !(awake
                        && valid
                        && matches!(self.upload_at(m, args), Some(super::UploadEnd::Sent(_)))),
                    "skipped member {m} matched an active UploadEnd::Sent mark"
                );
            }
        }
        let mut next = prev.clone();
        if dirty.is_empty() {
            let failed = next.failed_positions.first().map(|pos| next.order[pos]);
            self.resources[i].failed_args = failed.map(|_| Vec::new());
            self.resources[i].failed_why =
                failed.and_then(|m| self.resources[m].failed_why.clone());
            return next;
        }
        let prev_shown_list = prev
            .shown
            .list()
            .expect("SettledFamily::shown must hold a LazyList");
        let prev_answer_list = prev
            .answer
            .list()
            .expect("SettledFamily::answer must hold a LazyList");
        let mut shown_patches: Vec<(usize, Value)> = Vec::new();
        let mut all_same_as_answer = Held::same(&prev.shown, &prev.answer);
        for &m in dirty {
            let slot = work.slot(m).expect("dirty member active in work");
            let pos = &prev.positions[&m];
            let first = pos.first();
            let old_pending = base.pending_res()[m];
            let new_pending = work.pending_res[slot];
            if new_pending != old_pending {
                if new_pending {
                    next.pending_count += 1;
                } else {
                    next.pending_count = next
                        .pending_count
                        .checked_sub(1)
                        .expect("family pending_count underflow");
                }
            }
            let old_current = base.current_res()[m];
            let new_current = work.current_res[slot];
            if new_current != old_current {
                if new_current {
                    next.non_current_count = next
                        .non_current_count
                        .checked_sub(1)
                        .expect("family non_current_count underflow");
                } else {
                    next.non_current_count += 1;
                }
            }
            let was_failed = prev.failed_positions.contains(first);
            let now_failed = self.resources[m].failed_args.is_some();
            if was_failed != now_failed {
                debug_assert_eq!(next.order[first], m);
                next.failed_positions.set_failed(first, now_failed);
            }
            next.record_pos_reads(
                first,
                self.resources[m].effective_secret_reads(),
                &self.store,
            );
            next.sent_upload_members.set(first, work.sent_upload[slot]);
            let new_shown = work.resources[slot].as_ref().expect("settled");
            let new_answer = &work.states[slot].as_ref().expect("settled").value;
            if !Held::same(new_shown, new_answer) {
                all_same_as_answer = false;
            }
            let new_shown_val = new_shown.get(&self.plan);
            let prev_shown_val = prev_shown_list.get(first).expect("valid member position");
            if !crate::compare::equivalent(prev_shown_val, new_shown_val) {
                pos.for_each(|p| shown_patches.push((p, new_shown_val.clone())));
            }
        }
        if !shown_patches.is_empty() {
            next.shown = Held::lazy_list(prev_shown_list.patched(&shown_patches));
        }
        if all_same_as_answer {
            next.answer = next.shown.clone();
        } else {
            let mut answer_patches: Vec<(usize, Value)> = Vec::new();
            for &m in dirty {
                let slot = work.slot(m).expect("dirty member active in work");
                let pos = &prev.positions[&m];
                let first = pos.first();
                let new_answer_val = work.states[slot]
                    .as_ref()
                    .expect("settled")
                    .value
                    .get(&self.plan);
                let prev_answer_val = prev_answer_list.get(first).expect("valid member position");
                if !crate::compare::equivalent(prev_answer_val, new_answer_val) {
                    pos.for_each(|p| answer_patches.push((p, new_answer_val.clone())));
                }
            }
            if !answer_patches.is_empty() {
                next.answer = Held::lazy_list(prev_answer_list.patched(&answer_patches));
            }
        }
        let failed = next.failed_positions.first().map(|pos| next.order[pos]);
        self.resources[i].failed_args = failed.map(|_| Vec::new());
        self.resources[i].failed_why = failed.and_then(|m| self.resources[m].failed_why.clone());
        debug_assert!(next.pending_count <= next.positions.len());
        debug_assert!(next.non_current_count <= next.positions.len());
        debug_assert!(next.failed_positions.count() <= next.positions.len());
        debug_assert!(next.sent_upload_members.count() <= next.positions.len());
        next
    }

    /// Let go of each member in `leaving`: its request goes, and it holds
    /// nothing from now on.
    pub(super) fn let_go_members(&mut self, leaving: &[usize]) {
        if leaving.is_empty() {
            return;
        }
        for &m in leaving {
            self.forget_ticket_removed(Target::Resource(m));
            let mut member = self.resources[m].member.take().expect("a member");
            if let Some(page) = self.resources[member.family].page_answers.as_mut() {
                page.taken.retain(|(row, _)| *row != m);
            }
            member.gone = true;
            let dirty = self.resources[m].dirty;
            self.resources[m] = super::resources::ResourceRow {
                member: Some(member),
                dirty,
                ..Default::default()
            };
            self.reconciling.retain(|r| *r != m);
        }
        self.sync_pending_flags();
    }

    /// A family is pending while any of its live members is.
    pub(super) fn pending_families(&mut self) {
        for m in 0..self.resources.len() {
            #[cfg(test)]
            scale_tests::count_publish_visit();
            if let Some(row) = self.resources[m].member.as_ref().filter(|row| !row.gone) {
                let family = row.family;
                self.resources[family].pending |= self.resources[m].pending;
            }
        }
    }
}

/// Canonical family member key, matching JS `each.js` (`keyText`): strings,
/// finite numbers formatted by ECMA-262 `Number::toString` (`-0` is `0`), bools.
fn member_key(v: &Value) -> Option<String> {
    Some(match v {
        v @ exact_plan::str_value!() => format!("s:{}", v.text()),
        Value::Number(n) if n.is_finite() => {
            let mut s = String::from("n:");
            exact_num::push_js(*n, &mut s);
            s
        }
        Value::Bool(b) => format!("b:{b}"),
        _ => return None,
    })
}

#[cfg(test)]
#[path = "each_deps_tests.rs"]
mod deps_tests;
#[cfg(test)]
#[path = "each_incremental_tests.rs"]
mod incremental_tests;
#[cfg(test)]
#[path = "each_parity_tests.rs"]
mod parity_tests;
#[cfg(test)]
#[path = "each_scale_tests.rs"]
pub(super) mod scale_tests;
#[cfg(test)]
#[path = "each_tests.rs"]
mod tests;
