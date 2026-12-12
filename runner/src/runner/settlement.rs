//! Resource and derive settlement, split from the runner's commit shell.

#[path = "settlement_effects.rs"]
mod effects;
#[path = "settlement_work.rs"]
mod work;
pub(super) use work::{
    InputStatus, Progress, RequestEffect, Settled, SettledCheckpoint, SettledHistory, Work,
};

use super::{
    advance::kept::Kept,
    each::{EachReuse, FamilyMode, SettledFamily},
    resources::Enqueue,
    DataError, DataSource, ResourceState, Runner, RunnerError, Target,
};
use crate::held::Held;
use crate::request::Answer;
use crate::vm::{self, Trap};
use exact_plan::Value;

impl<D: DataSource> Runner<D> {
    pub(super) fn check_shape(&self, i: usize, value: &Value) -> Result<(), RunnerError> {
        let row = self.resource_row(i);
        #[cfg(test)]
        tests::SHAPE_CHECKS.with(|count| count.set(count.get() + 1));
        if self.conforms(value, row.ty) {
            Ok(())
        } else {
            Err(self.shape(self.plan.str(row.name).to_string(), value, row.ty))
        }
    }

    pub(super) fn settle_with_flags(
        &mut self,
        boot: bool,
        ordinary: Option<usize>,
        waiting: &[usize],
        mutations_unsynced: bool,
    ) -> Result<(), RunnerError> {
        debug_assert!(waiting.is_sorted());
        let declared = self.plan.resources.len();
        // LLP 1016: what an action asked to re-request, the requests this
        // pass hands the host, and the pending flags as they will be —
        // published with the rest only when the pass succeeds.
        let force = self.take_refresh_next();
        self.prune_live_children();
        let dirty_runtime = self.collect_dirty_runtime(declared, &force, ordinary, waiting);
        let can_be_sparse = !boot
            && !self.full
            && self.resources.len() > declared
            && self.writes.records.is_empty()
            && waiting.is_empty()
            && self.settled.as_ref().is_some_and(|base| {
                self.resources.len() >= base.pending_res().len()
                    && !base.had_writes
                    && std::rc::Rc::ptr_eq(&base.uploads, &self.uploads.marks)
            });
        #[cfg(debug_assertions)]
        debug_assert!(
            self.live_children_in_sync(),
            "processes.live diverged from pending child tickets"
        );
        let mut work = if can_be_sparse {
            Work::new_sparse(declared, &self.resources, &dirty_runtime, |r| {
                self.work_state(r)
            })
        } else {
            Work::new_dense(declared, &self.resources, |r| self.work_state(r))
        };
        let result = self.settle_pass(
            boot,
            ordinary,
            waiting,
            mutations_unsynced,
            force,
            &dirty_runtime,
            &mut work,
        );
        if result.is_err() {
            // A refused pass hands nothing out: the `Later` answers it
            // collected are dropped, and their sources forget the calls
            // (LLP 1027.002 D3, the cleanup of rolled-back calls).
            work.discard_effects(self);
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn settle_pass(
        &mut self,
        boot: bool,
        ordinary: Option<usize>,
        waiting: &[usize],
        mutations_unsynced: bool,
        mut force: Vec<usize>,
        dirty_runtime: &[usize],
        work: &mut Work,
    ) -> Result<(), RunnerError> {
        let deferred_reply = self.deferred_reply.take();
        let declared = self.plan.resources.len();
        // Store provenance as the derives below will see it (declared rows only).
        let store_readers: Vec<bool> = self.resources[..declared]
            .iter()
            .map(|row| row.store_reader)
            .collect();
        // A later store pass must keep the first ask's refresh policy and overrun streak.
        let mut refreshing = force.clone();
        let mut retired = super::writes::Retired::new();
        let mut pass_effects = effects::PassEffects::default();
        let mut passes = 0;
        let mut keep_order = 0usize;
        let mut limit = None;
        let slot_unchanged = vec![std::cell::Cell::new(0u8); self.slots.len()];
        let mut scratch = vm::Scratch::default();
        loop {
            passes += 1;
            let rev_at_pass_start = self.store.revision();
            // Over a list (`each.rs`), read anew in each pass: each family's
            // members in its list's order, and the members no element keys.
            let mut lists = std::collections::BTreeMap::<usize, FamilyMode>::new();
            let mut settled_families: Vec<Option<SettledFamily>> = vec![None; declared];
            let mut leaving = Vec::new();
            work.reset_pass(&self.resources);
            let mut derives: Vec<Option<Value>> = vec![None; self.plan.derives.len()];
            let mut derive_store_dependent = vec![false; self.plan.derives.len()];
            let mut derive_changed = vec![false; self.plan.derives.len()];
            loop {
                let mut progress = false;
                let mut all = true;
                for i in 0..self.plan.derives.len() {
                    if self.plan.derives[i].unsettled || derives[i].is_some() {
                        continue;
                    }
                    // Unchanged inputs, unchanged value: no evaluation.
                    let now = Progress {
                        derives: &derives,
                        derive_changed: &derive_changed,
                        resources: &work.settled_res[..declared],
                        resource_changed: &work.resource_changed[..declared],
                        pending_res: &work.pending_res[..declared],
                        current_res: &work.current_res[..declared],
                        slot_unchanged: &slot_unchanged,
                    };
                    if self.derives[i].is_some()
                        && self.unchanged(&self.sites.deps().derives[i], &now)
                    {
                        derives[i] = self.derives[i].clone();
                        derive_store_dependent[i] = self.derive_store_dependent[i];
                        progress = true;
                        continue;
                    }
                    let code = self.plan.derives[i].body;
                    self.derives_evaluated += 1;
                    let result = {
                        let env =
                            self.settle_env(declared, &derives, &derive_store_dependent, work, &[]);
                        vm::eval_reusing(self.plan.code(code), &env, &[], &mut scratch)
                    };
                    match result {
                        Ok(o) => {
                            if !self.conforms(&o.value, self.plan.derives[i].ty) {
                                if o.value.typed(&self.plan, self.plan.derives[i].ty) {
                                    return Err(RunnerError::NonFiniteValue {
                                        name: self.plan.str(self.plan.derives[i].name).to_string(),
                                    });
                                }
                                return Err(RunnerError::DeriveType {
                                    derive: self.plan.str(self.plan.derives[i].name).to_string(),
                                });
                            }
                            // Provenance is part of what a reader inherits.
                            derive_changed[i] =
                                self.derive_store_dependent.get(i) != Some(&o.store_dependent);
                            derive_store_dependent[i] = o.store_dependent;
                            // An equivalent result keeps the previous object,
                            // so identity survives for every memo downstream.
                            derives[i] = Some(match &self.derives[i] {
                                Some(old) if crate::compare::equivalent(old, &o.value) => {
                                    old.clone()
                                }
                                _ => {
                                    derive_changed[i] = true;
                                    o.value
                                }
                            });
                            progress = true;
                        }
                        Err(Trap::Pending { .. }) => all = false,
                        Err(t) => {
                            return Err(RunnerError::from(t).evaluated(|| {
                                format!("derive {:?}", self.plan.str(self.plan.derives[i].name))
                            }))
                        }
                    }
                }
                let sweep_row_limit = self.resources.len();
                let mut families_checked = false;
                let mut cursor = 0usize;
                let mut next_runtime_row = declared;
                loop {
                    if cursor == declared && !families_checked {
                        families_checked = true;
                        if self.resolve_incremental_families(
                            rev_at_pass_start,
                            &mut lists,
                            &derives,
                            &derive_store_dependent,
                            &derive_changed,
                            &slot_unchanged,
                            work,
                            &mut scratch,
                        ) {
                            progress = true;
                        }
                    }
                    let (i, slot) = if cursor < declared {
                        let row = cursor;
                        cursor += 1;
                        (row, row)
                    } else {
                        let pairs = work.runtime_pairs();
                        let pos = pairs.partition_point(|&(r, _)| r < next_runtime_row);
                        if pos >= pairs.len() || pairs[pos].0 >= sweep_row_limit {
                            break;
                        }
                        let pair = pairs[pos];
                        next_runtime_row = pair.0 + 1;
                        pair
                    };
                    if work.settled_res[slot] {
                        continue;
                    }
                    // @ref LLP 1035.005.004 D2 — what an instance owns
                    // settles in its own row (`owned.rs`).
                    if self.settles_to_nothing(i) {
                        self.reconciling.retain(|r| *r != i);
                        if self.owned_row(i).is_some() || self.plan.resources[i].owner.is_some() {
                            work.states[slot] = None;
                            self.clear_resource_readers(i);
                        }
                        work.settled_res[slot] = true;
                        work.current_res[slot] = false;
                        progress = true;
                        continue;
                    }
                    // A member settles once its family has read its list, and
                    // only while its element is listed.
                    if let Some((family, gone)) = self.member(i).map(|m| (m.family, m.gone)) {
                        let listed = match lists.get(&family) {
                            _ if gone => false,
                            None
                            | Some(FamilyMode::Incremental {
                                members_ready: false,
                                ..
                            }) => {
                                all = false;
                                continue;
                            }
                            Some(FamilyMode::Incremental {
                                dirty,
                                members_ready: true,
                            }) => dirty.binary_search(&i).is_ok(),
                            Some(FamilyMode::Full { order, rows, .. }) => {
                                super::each::has_member(order, rows, i)
                            }
                        };
                        if !listed {
                            self.reconciling.retain(|r| *r != i);
                            // One let go earlier holds nothing, whatever a reply to
                            // its child's ticket brought. One only unlisted keeps its
                            // answer and request: a later pass may list it.
                            if gone {
                                work.states[slot] = None;
                                self.resources[i].store_reader = false;
                                self.resources[i].fact_reader = false;
                                self.resources[i].ask_fact_reader = false;
                                self.resources[i].secret_reads = crate::StoreReadSet::None;
                                self.resources[i].reads_known = false;
                            }
                            work.settled_res[slot] = true;
                            progress = true;
                            continue;
                        }
                    }
                    if self.is_family(i) {
                        debug_assert_eq!(slot, i);
                        if let Some(mode) = lists.get(&i) {
                            let next_family = match mode {
                                FamilyMode::Incremental {
                                    dirty,
                                    members_ready,
                                } => {
                                    if !*members_ready
                                        || dirty.iter().any(|&m| {
                                            !work.settled_res[work.slot(m).expect("dirty active")]
                                        })
                                    {
                                        all = false;
                                        continue;
                                    }
                                    let dirty = dirty.clone();
                                    let next = self.gather_incremental(i, &dirty, work);
                                    work.pending_res[i] = next.pending_count > 0;
                                    let all_current = next.non_current_count == 0;
                                    work.current_res[i] =
                                        self.settle_list_current(i, &next.order, all_current);
                                    next
                                }
                                FamilyMode::Full {
                                    order,
                                    each_reads,
                                    gate_reads,
                                    arg_reads,
                                    ..
                                } => {
                                    if order.iter().any(|&m| {
                                        !work.settled_res[work.slot(m).expect("listed active")]
                                    }) {
                                        all = false;
                                        continue;
                                    }
                                    let order = order.clone();
                                    let each_reads = std::rc::Rc::clone(each_reads);
                                    let gate_reads = std::rc::Rc::new(gate_reads.clone());
                                    let arg_reads = std::rc::Rc::new(arg_reads.clone());
                                    #[cfg(debug_assertions)]
                                    self.verify_family_observed_reads(i, &gate_reads, &arg_reads);
                                    let (shown, answer, pending) =
                                        self.gather_from_work(i, &order, work);
                                    work.pending_res[i] = pending;
                                    let all_current = order.iter().all(|&m| {
                                        work.current_res[work.slot(m).expect("listed active")]
                                    });
                                    work.current_res[i] =
                                        self.settle_list_current(i, &order, all_current);
                                    SettledFamily::from_full(
                                        order,
                                        work,
                                        &self.resources,
                                        &self.store,
                                        each_reads,
                                        gate_reads,
                                        arg_reads,
                                        shown,
                                        answer,
                                    )
                                }
                            };
                            self.commit_family_slot(i, next_family, work, &mut settled_families);
                            progress = true;
                            continue;
                        }
                        let now = Progress {
                            derives: &derives,
                            derive_changed: &derive_changed,
                            resources: &work.settled_res[..declared],
                            resource_changed: &work.resource_changed[..declared],
                            pending_res: &work.pending_res[..declared],
                            current_res: &work.current_res[..declared],
                            slot_unchanged: &slot_unchanged,
                        };
                        match self.family_each_reuse(
                            i,
                            work.is_sparse(),
                            passes,
                            &force,
                            &refreshing,
                            ordinary,
                            waiting,
                            &now,
                        ) {
                            EachReuse::Reuse => {
                                let dirty: Vec<usize> = {
                                    let prev = self.settled.as_ref().expect("checked").families[i]
                                        .as_ref()
                                        .expect("checked");
                                    dirty_runtime
                                        .iter()
                                        .copied()
                                        .filter(|m| prev.positions.contains_key(m))
                                        .collect()
                                };
                                lists.insert(
                                    i,
                                    FamilyMode::Incremental {
                                        dirty,
                                        members_ready: false,
                                    },
                                );
                                all = false;
                                progress = true;
                                continue;
                            }
                            EachReuse::Wait => {
                                all = false;
                                continue;
                            }
                            EachReuse::Recompute => {}
                        }
                        let (elements, each_reads) = {
                            let env = self.settle_env(
                                declared,
                                &derives,
                                &derive_store_dependent,
                                work,
                                &[],
                            );
                            match self.elements(i, &env, &mut scratch) {
                                Ok(elements) => elements,
                                Err(RunnerError::Trap(Trap::Pending { .. })) => {
                                    all = false;
                                    continue;
                                }
                                Err(error) => return Err(error),
                            }
                        };
                        let (order, rows, gone, added) = self.join(i, elements);
                        for &m in &order {
                            self.ensure_work(work, m);
                        }
                        // A row a new member took may have settled empty in
                        // this pass already, while it was a left element's.
                        for m in added {
                            let m_slot = self.ensure_work(work, m);
                            force.retain(|r| *r != m);
                            refreshing.retain(|r| *r != m);
                            work.states[m_slot] = None;
                            work.invalidated[m_slot] = false;
                            work.resources[m_slot] = None;
                            work.pending_res[m_slot] = false;
                            work.awaiting[m_slot] = false;
                            work.settled_res[m_slot] = false;
                            work.resource_changed[m_slot] = false;
                        }
                        work.sort_runtime_order();
                        // Refresh each element once; marked in-flight members keep an equal
                        // request's ticket and bypass cache only when the request changes.
                        self.propagate_family_refresh(
                            i,
                            &order,
                            waiting,
                            &mut force,
                            &mut refreshing,
                        );
                        leaving.extend(gone);
                        lists.insert(
                            i,
                            FamilyMode::Full {
                                order,
                                rows,
                                each_reads: std::rc::Rc::new(each_reads),
                                gate_reads: Default::default(),
                                arg_reads: vec![
                                    Default::default();
                                    self.resource_row(i).args.len as usize
                                ],
                            },
                        );
                        all = false;
                        progress = true;
                        continue;
                    }
                    let rev_before = self.store.revision();
                    let row = self.resource_row(i).clone();
                    // The placeholder can land while its resource still waits on the same ask.
                    if row
                        .placeholder
                        .is_some_and(|p| !work.settled_res[p.0 as usize])
                    {
                        all = false;
                        continue;
                    }
                    let updated_placeholder = row
                        .placeholder
                        .filter(|p| work.resource_changed[p.0 as usize])
                        .and_then(|_| self.placeholder(i, &row, &work.resources[..declared]));
                    let mut ready = self.source_ready(self.plan.str(row.source));
                    // @ref LLP 1161.002 D2 — a closed gate asks nothing.
                    // An instance's request has the gate its frames read.
                    let want = self.owned_row(i).map(|o| o.want.clone());
                    // A launch instance's request takes the bake's answer as
                    // the root's does at boot; a later instance's asks (D8).
                    let launch = self.owned_row(i).map_or(boot, |o| o.launch);
                    let full_member_family = self
                        .member(i)
                        .map(|m| m.family)
                        .filter(|fam| matches!(lists.get(fam), Some(FamilyMode::Full { .. })));
                    let mut gate_obs = None;
                    let open = match row.gate.iter().next() {
                        _ if want.is_some() => want.as_ref().is_some_and(|w| w.open),
                        None => true,
                        Some(gate) => {
                            let code = self.plan.arg(gate).expr;
                            let observe = full_member_family
                                .is_some_and(|f| !self.sites.deps().resource_gate[f].is_constant());
                            let (result, obs) = {
                                let env = self.settle_env(
                                    declared,
                                    &derives,
                                    &derive_store_dependent,
                                    work,
                                    &[],
                                );
                                self.eval_settle_expr(code, &env, &mut scratch, observe, false)
                            };
                            gate_obs = obs;
                            match result {
                                Ok(o) => o.value == Value::Bool(true),
                                Err(Trap::Pending { .. }) => {
                                    all = false;
                                    continue;
                                }
                                Err(t) => {
                                    return Err(RunnerError::from(t).evaluated(|| {
                                        let name = self.plan.str(self.resource_row(i).name);
                                        format!("resource {name:?} gate")
                                    }))
                                }
                            }
                        }
                    };
                    if !open {
                        // Idle: a request in flight is let go when this
                        // settlement stands, except an upload's, which goes on;
                        // the value stays and stops being an answer. A refresh
                        // or a store change asks nothing of it and is not
                        // remembered: waking asks it anyway (LLP 1161.002 D2).
                        self.resources[i].landing_read = false;
                        force.retain(|f| *f != i);
                        self.reconciling.retain(|r| *r != i);
                        let upload = self.uploading(i);
                        // Replace an earlier pass's effect: `Answered` has the
                        // commit let a request in flight go, and none leaves an
                        // upload's ticket. A `Later` was never handed out.
                        let idle = if upload {
                            RequestEffect::None
                        } else {
                            RequestEffect::Answered
                        };
                        self.replace_effect(&mut work.effects[slot], idle);
                        work.pending_res[slot] = upload;
                        work.awaiting[slot] = false;
                        let kept = pass_effects.closed_state(
                            self,
                            i,
                            &mut work.states[slot],
                            want.as_ref().map(|w| w.args.as_slice()),
                        );
                        let state = match kept {
                            Some(mut s) => {
                                if let Some(v) = updated_placeholder.filter(|_| s.placeholder) {
                                    s.value = Held::new(v);
                                }
                                s.sleeping()
                            }
                            None => {
                                let Some(v) =
                                    self.placeholder(i, &row, &work.resources[..declared])
                                else {
                                    all = false;
                                    continue;
                                };
                                ResourceState {
                                    inspection_generation: 0,
                                    args: Vec::new(),
                                    value: Held::new(v),
                                    store_revision: self.store.revision(),
                                    placeholder: true,
                                    kept_seed: false,
                                    from_page: false,
                                    origin: 0,
                                    answered_for: None,
                                    asleep: true,
                                    slept: true,
                                }
                            }
                        };
                        let args = state.answered_args().to_vec();
                        let shown = self.shown(i, &args, &state.value, state.origin, &mut retired);
                        work.resource_changed[slot] = !matches!(
                            &self.resources[i].value,
                            Some(old) if Held::same(old, &shown)
                        );
                        work.resources[slot] = Some(shown);
                        work.resource_args[slot] = state.args.clone();
                        work.states[slot] = Some(state);
                        if let Some(fam) = full_member_family {
                            super::each::merge_member_reads(
                                &mut lists,
                                fam,
                                gate_obs.as_ref(),
                                None,
                            );
                        }
                        work.settled_res[slot] = true;
                        work.current_res[slot] = false;
                        #[cfg(test)]
                        if self.member(i).is_some() {
                            super::each::count_member_settled();
                        }
                        progress = true;
                        continue;
                    }
                    // Waking asks again, forced: no request is kept across
                    // idleness (LLP 1161.002 D3).
                    let waking = work.states[slot].as_ref().is_some_and(|s| s.asleep);
                    if waking && !force.contains(&i) {
                        debug_assert!(passes > 1 || waiting.binary_search(&i).is_err());
                        force.push(i);
                    }
                    let mut args = Vec::with_capacity(row.args.len as usize);
                    let mut pending = false;
                    let mut store_dependent = false;
                    let now = Progress {
                        derives: &derives,
                        derive_changed: &derive_changed,
                        resources: &work.settled_res[..declared],
                        resource_changed: &work.resource_changed[..declared],
                        pending_res: &work.pending_res[..declared],
                        current_res: &work.current_res[..declared],
                        slot_unchanged: &slot_unchanged,
                    };
                    let kept_args = self
                        .settled
                        .as_ref()
                        .filter(|_| self.member(i).is_none() && want.is_none() && !waking)
                        .filter(|_| self.unchanged(&self.sites.deps().resource_args[i], &now))
                        .and_then(|s| s.resource_args(i).map(<[Value]>::to_vec))
                        // A `late` row the last settlement left alone, before
                        // its slots existed, kept no arguments to reuse.
                        .filter(|a| a.len() == row.args.len as usize);
                    let evaluated = kept_args.is_none() && want.is_none();
                    let hold_stand_in = ready && !self.data_source_ready();
                    let mut arg_obs = (full_member_family.is_some() || hold_stand_in)
                        .then(|| Vec::with_capacity(row.args.len as usize));
                    for (k, a) in row.args.iter().filter(|_| evaluated).enumerate() {
                        let code = self.plan.arg(a).expr;
                        let observe = hold_stand_in
                            || full_member_family.is_some_and(|f| {
                                !self.sites.deps().resource_family_args[f][k].is_constant()
                            });
                        let (result, obs) = {
                            let env = self.settle_env(
                                declared,
                                &derives,
                                &derive_store_dependent,
                                work,
                                self.member_params(i),
                            );
                            self.eval_settle_expr(code, &env, &mut scratch, observe, true)
                        };
                        match result {
                            Ok(o) => {
                                store_dependent |= o.store_dependent;
                                args.push(o.value);
                                if let Some(obs_vec) = &mut arg_obs {
                                    obs_vec.push(obs);
                                }
                            }
                            Err(Trap::Pending { .. }) => {
                                pending = true;
                                break;
                            }
                            Err(t) => {
                                return Err(RunnerError::from(t).evaluated(|| {
                                    format!(
                                        "resource {:?} argument {}",
                                        self.plan.str(row.name),
                                        k + 1
                                    )
                                }))
                            }
                        }
                    }
                    if pending {
                        all = false;
                        continue;
                    }
                    if let Some(fam) = full_member_family {
                        super::each::merge_member_reads(
                            &mut lists,
                            fam,
                            gate_obs.as_ref(),
                            arg_obs.as_deref(),
                        );
                    }
                    if let Some(kept) = kept_args {
                        args = kept;
                    }
                    if let Some(want) = want {
                        args = want.args;
                    }
                    work.resource_args[slot] = args.clone();
                    // @ref LLP 1048.000 D6 — give a member or launch owned row
                    // its page's answer at its arguments, or a held geometry state.
                    self.seed_work_state(i, slot, launch, &args, &mut force, work);
                    // Store provenance follows the values used to form a
                    // resource query, including through derives. Such a
                    // resource is device data just like a direct reader.
                    if store_dependent && !self.resources[i].store_reader {
                        self.resources[i].store_reader = true;
                    }
                    let obs = evaluated.then_some(arg_obs.as_deref()).flatten();
                    if hold_stand_in && self.args_read_stand_in(i, obs, work) {
                        ready = false;
                    }
                    let forced = force.contains(&i);
                    let refreshed = ordinary != Some(i) && (forced || refreshing.contains(&i));
                    self.forget_refused(i, &args);
                    // Invalid arguments take the query's refusal path, which fails
                    // reconciliation without undoing the write's end.
                    let valid_args =
                        super::query::check_arguments(self.plan.str(row.name), &args).is_ok();
                    // A stand-in a refused activation failed holds for a kept
                    // seed's identifying arguments, whatever its context.
                    // NaN must keep its validation failure across unrelated commits.
                    let identity = &args[..self.identity_len(i)];
                    let stale = self.resources[i].stale;
                    let failed_for = |f: &Vec<Value>| {
                        crate::compare::unchanged_arguments(f, &args)
                            || (stale && crate::compare::unchanged_arguments(f, identity))
                    };
                    // @ref LLP 1016.000 D10 — an upload is asked once for its
                    // arguments: in flight, ended or failed, nothing asks it
                    // again at them, not a store write it read nor a refresh.
                    let mark = self.upload_at(i, &args).filter(|_| valid_args).cloned();
                    // An upload's failure stands through a refresh.
                    let upload_failed = matches!(mark, Some(super::UploadEnd::Failed(_)))
                        && self.resources[i]
                            .failed_args
                            .as_ref()
                            .is_some_and(failed_for);
                    if forced && !upload_failed
                        || self.resources[i]
                            .failed_args
                            .as_ref()
                            .is_some_and(|f| !failed_for(f))
                    {
                        self.clear_failed(i);
                    }
                    let failed = self.resources[i]
                        .failed_args
                        .as_ref()
                        .is_some_and(failed_for);
                    // The mark lets these arguments share the pending upload.
                    if let Some(super::UploadEnd::Sent(t)) = &mark {
                        work.sent_upload[slot] = true;
                        self.keep_upload_context(i, *t, &args);
                    }
                    // @ref LLP 1027.005 D3/D4 — only a persisted boot seed, or an entry waiting
                    // for its identity, ignores context, and only for known, equal identifying
                    // arguments (`kept_wait`). A refused commit restores `states` and the row.
                    pass_effects.note_open(self, i);
                    let (kept_seed, hold, kept_slept) = if i < declared {
                        let kept = self.admit_kept(
                            i,
                            &args,
                            valid_args,
                            ready,
                            &mut work.states[..declared],
                        );
                        if kept.admitted_early {
                            work.pending_res[slot] = false;
                            work.awaiting[slot] = false;
                        }
                        (kept.kept_seed, kept.hold, kept.slept)
                    } else {
                        debug_assert!(!work.states[slot].as_ref().is_some_and(|s| s.kept_seed));
                        debug_assert!(self.resources[i].waiting.is_none());
                        (false, false, false)
                    };
                    // The value may still answer older arguments while a
                    // request is in flight. Reuse follows the current ask;
                    // the standing value keeps its own provenance.
                    let asked_args = match &work.effects[slot] {
                        RequestEffect::Later { args, .. }
                        | RequestEffect::Wait { args, .. }
                        | RequestEffect::Keep { args, .. } => Some(args),
                        RequestEffect::Answered => None,
                        RequestEffect::None => self
                            .pending
                            .first_for_target(Target::Resource(i))
                            .map(|p| &p.args),
                    };
                    // A store-reading resource is reusable while none of the
                    // secrets it reads changed after the revision it observed.
                    // `answer` and `parse` both write through Store.
                    // Host facts always come from this candidate, never a baked
                    // or carried delivery answer (LLP 1030 D7).
                    let upload = mark.is_some() || self.uploading(i);
                    let reuse = work.states[slot]
                        .as_ref()
                        .filter(|_| valid_args || failed)
                        .filter(|_| !hold)
                        .filter(|s| {
                            kept_seed
                                || failed
                                || (asked_args.unwrap_or(&s.args) == &args
                                && (!exact_plan::runner_owned_source(self.plan.str(row.source))
                                    || ((self.origins.booting || self.projecting_tabs)
                                        && s.from_page))
                                && (upload
                                    || !forced
                                        && (!self.store_stale(i, s.store_revision)
                                            || self.asks_again_after_reply(i)))
                                // @ref LLP 1054.000.002 D4 — a placeholder stands
                                // in only while its answer is on the way.
                                && (!s.placeholder || work.pending_res[slot] || work.awaiting[slot]))
                        })
                        // A compiled answer a launch holding secrets passes
                        // over (LLP 1027 D4) is never reused, failed or not,
                        // even one that came to read the store at equal
                        // arguments.
                        .filter(|s| {
                            !(s.value.is_compiled()
                                && self.secrets_unseen(i, &row, &work.resources[..declared], ready))
                        })
                        .or_else(|| {
                            work.states[slot]
                                .as_ref()
                                .filter(|_| self.resources[i].landing_read)
                        })
                        .map(|s| s.value.clone());
                    // A child its ask would let go, or arguments refused for
                    // one, keeps what shows, and a refresh is spent (LLP
                    // 1133.007 D13).
                    let reuse = match reuse {
                        Some(v) => Some(v),
                        None => (work.states[slot].as_ref())
                            .filter(|_| valid_args && ready)
                            .map(|state| state.value.clone())
                            .filter(|_| self.keeps_resource(i, &args, forced))
                            .inspect(|_| force.retain(|f| *f != i)),
                    };
                    // A refresh an upload stood through is spent, not carried.
                    if reuse.is_some() && forced && upload {
                        force.retain(|f| *f != i);
                    }
                    let mut value_args = if reuse.is_some() {
                        work.states[slot].as_ref().expect("reused").args.clone()
                    } else {
                        args.clone()
                    };
                    // When the standing answer was asked; a fresh one's is now.
                    let mut origin = work.states[slot].as_ref().map_or(0, |s| s.origin);
                    let mut generation = work.states[slot]
                        .as_ref()
                        .map_or(0, |s| s.inspection_generation);
                    let mut answered_for = if reuse.is_some() {
                        work.states[slot]
                            .as_ref()
                            .expect("reused")
                            .answered_for
                            .clone()
                    } else {
                        None
                    };
                    // Whether what shows is a stand-in, not an answer (D4).
                    let mut placeholder = reuse.is_some()
                        && work.states[slot].as_ref().is_some_and(|s| s.placeholder);
                    // A reused answer already passed this immutable plan's shape check.
                    let reused = reuse.is_some();
                    let mut checked = false;
                    let compiled = std::mem::replace(&mut work.adopted[slot], false);
                    let mut fault_page = !hold
                        && self.resources[i].fault_row
                        && work.states[slot].as_ref().is_some_and(|s| s.from_page);
                    let keep_page =
                        self.keep_page_answer(i, work.states[slot].as_ref(), hold, launch, ready);
                    let mut from_ledger = false;
                    let value = match reuse {
                        Some(v) => {
                            self.reconciling.retain(|r| *r != i);
                            updated_placeholder
                                .filter(|_| placeholder)
                                .map_or(v, Held::new)
                        }
                        None if valid_args
                            && (launch || !ready && self.owned_row(i).is_none())
                            && !(hold && ready && work.states[slot].is_some())
                            && !(fault_page || keep_page)
                            && !self.answers_unready(self.plan.str(row.source))
                            && !self.declines_compiled(self.plan.str(row.source))
                            && row.initial.len > 0
                            && !self.secrets_unseen(
                                i,
                                &row,
                                &work.resources[..declared],
                                ready,
                            )
                            && (!ready
                                || (!forced
                                    && Value::from_bytes(self.plan.bytes(row.initial_args))
                                        .map_err(RunnerError::Plan)?
                                        == Value::list(args.clone())
                                    && (!self.resources[i].store_reader
                                        || self.resources[i].stale))) =>
                        {
                            self.reconciling.retain(|r| *r != i);
                            // Keep deferred placeholders until activation, even
                            // when timers or a deep launch change arguments after
                            // boot (LLP 1038 D5, LLP 1027 D4). The bake's answer
                            // is the first frame, not the answer: data_ready asks
                            // the current arguments once the executor can answer,
                            // as the web asks its module at launch (LLP 1048.003
                            // D6, 2026-10-04; feed F24). An `else` row is the
                            // bake's for every launch and is never asked again
                            // (each was a worker turn, c318ed04), unless forced.
                            if !ready
                                && (forced
                                    || self.resources[i].store_reader
                                    || !self.is_placeholder_row(i))
                            {
                                self.resources[i].stale = true;
                                self.note_deferred(i, &args);
                            }
                            work.adopted[slot] = true;
                            origin = 0;
                            generation = 0;
                            if let Ok(Value::List(baked)) =
                                Value::from_bytes(self.plan.bytes(row.initial_args))
                            {
                                answered_for = (baked[..] != args[..]).then(|| baked.to_vec());
                            }
                            // Shown for the bake's arguments, not these (state
                            // a launch restored changed them), it is a stand-in
                            // like a placeholder: pending until `data_ready`
                            // asks the source (LLP 1048.003 D6, 2026-10-27).
                            work.awaiting[slot] = answered_for.is_some() && self.resources[i].stale;
                            Held::compiled(
                                Value::from_bytes(self.plan.bytes(row.initial))
                                    .map_err(RunnerError::Plan)?,
                                row.initial,
                            )
                        }
                        // @ref LLP 1048.003 D6 — the source can't answer yet
                        // (its module isn't loaded) and nothing is compiled,
                        // or what is was passed over (`secrets_unseen`, LLP
                        // 1027 D4): the placeholder shows, pending;
                        // `data_ready` asks.
                        None if valid_args
                            && (deferred_reply
                                .as_ref()
                                .is_some_and(|(r, a, _)| *r == i && *a == args)
                                || ((!ready
                                    && !self.answers_unready(self.plan.str(row.source)))
                                    || (self.projecting && work.awaiting[slot]))
                                    && (fault_page
                                        || keep_page
                                        || self
                                            .placeholder(i, &row, &work.resources[..declared])
                                            .is_some())) =>
                        {
                            self.reconciling.retain(|r| *r != i);
                            let (kept, ph, va, af) = self
                                .stand_in(
                                    i,
                                    &args,
                                    work.states[slot].as_ref(),
                                    &work.resources[..declared],
                                    fault_page || keep_page,
                                    false,
                                )
                                .or_else(|| {
                                    deferred_reply
                                        .as_ref()
                                        .filter(|(r, a, fact)| {
                                            *r == i
                                                && *a == args
                                                && *fact
                                                && self.is_placeholder_row(i)
                                        })
                                        .and_then(|_| super::zero(&self.plan, row.ty))
                                        .map(|v| (Held::new(v), true, args.clone(), None))
                                })
                                .ok_or_else(|| self.unanswerable(i))?;
                            self.resources[i].stale = true;
                            self.note_deferred(i, &args);
                            work.pending_res[slot] = true;
                            work.awaiting[slot] = true;
                            (placeholder, value_args, answered_for) = (ph, va, af);
                            if !keep_page {
                                (origin, generation) = (0, 0);
                            }
                            kept
                        }
                        None => {
                            if forced || hold {
                                work.invalidated[slot] = true;
                            }
                            work.awaiting[slot] = false;
                            // A resource that consults the store is the device's,
                            // not the build's: bake gives it no compiled value
                            // (LLP 1018 D4).
                            let obs_before = self.store.observations();
                            let facts_before = self.store.fact_reads();
                            // Asked again in a later pass: an earlier
                            // `Later` answer was never handed out.
                            self.replace_effect(&mut work.effects[slot], RequestEffect::None);
                            pass_effects.clear_row(i);
                            work.pending_res[slot] = self.resources[i].pending;
                            self.store.take_topics();
                            self.store.take_secret_reads();
                            self.resources[i].ask_fact_reader = false;
                            let reconciling = self.reconciling.contains(&i);
                            self.reconciling.retain(|r| *r != i);
                            pass_effects.note_inspection(self, i);
                            self.inspect_request(i);
                            // An upload's arguments answer as it ended (D10).
                            let ledger = self.ledger_answer(i, mark.as_ref());
                            from_ledger = ledger.is_some();
                            let held = ledger.is_none()
                                && self.faults.source_held(self.plan.str(row.source));
                            let held_at = held
                                .then(|| self.faults.source_failures(self.plan.str(row.source)));
                            self.note_activation_ask(i, &args);
                            let asked = match ledger.unwrap_or_else(|| self.query_caused(i, &args))
                            {
                                Ok(Answer::Now(v)) => {
                                    checked = true;
                                    self.shaped_answer(i, v)
                                }
                                other => other,
                            };
                            self.note_ask(i);
                            let answer = match asked {
                                // A Rust module's seam that could not carry
                                // the call (an answer over its bound, a trap)
                                // fails the resource, as a failed reply does:
                                // the value it had stands and `failed` says
                                // so; so does any refusal of the ask that
                                // reconciles after a write ended, which never
                                // refuses publishing the end. A source's own
                                // refusal otherwise still refuses the commit.
                                // (a turn over its budget is asked again below, not failed)
                                Err(e @ (RunnerError::Data { .. } | RunnerError::Shape { .. }))
                                    if !super::overrun::is_overrun(&e)
                                        && (reconciling
                                            || matches!(
                                                e,
                                                RunnerError::Data {
                                                    error: DataError::Interface(_),
                                                    ..
                                                }
                                            ))
                                        && !exact_plan::runner_owned_source(
                                            self.plan.str(row.source),
                                        )
                                        && work.states[slot].is_some() =>
                                {
                                    let (eff, pend) = self.settle_failure(
                                        i,
                                        &args,
                                        crate::failure::Failure::of(&e),
                                        held_at.filter(|_| valid_args),
                                        &mut keep_order,
                                        &mut pass_effects,
                                    )?;
                                    force.retain(|forced| *forced != i);
                                    work.effects[slot] = eff;
                                    work.awaiting[slot] = false;
                                    work.pending_res[slot] = pend;
                                    // The failed ask woke it and read this store, as an
                                    // answer's state records below.
                                    let state = work.states[slot].as_mut().expect("checked");
                                    (state.store_revision, state.asleep) =
                                        (self.store.revision(), false);
                                    let state = state.clone();
                                    let shown = self.shown(
                                        i,
                                        state.answered_args(),
                                        &state.value,
                                        state.origin,
                                        &mut retired,
                                    );
                                    work.resource_changed[slot] = !matches!(
                                        &self.resources[i].value,
                                        Some(old) if Held::same(old, &shown)
                                    );
                                    // The failed ask watched what it read, as an
                                    // answer does, so a change there (a permission
                                    // granted) asks it again; the shown value's
                                    // topics stay with it.
                                    for topic in self.store.take_topics() {
                                        if !self.resources[i].watching.contains(&topic) {
                                            self.resources[i].watching.push(topic);
                                        }
                                    }
                                    // A failed ask that read the store makes a store
                                    // reader too, so a reply's write asks it again
                                    // (LLP 1146 §2.3).
                                    self.note_reads(i, obs_before, facts_before);
                                    work.resources[slot] = Some(shown);
                                    work.settled_res[slot] = true;
                                    work.current_res[slot] = self.is_current(
                                        i,
                                        work.states[slot].as_ref(),
                                        &work.resource_args[slot],
                                    );
                                    #[cfg(test)]
                                    if self.member(i).is_some() {
                                        super::each::count_member_settled();
                                    }
                                    if work.is_sparse()
                                        && i >= declared
                                        && self.store.revision() != rev_before
                                    {
                                        self.promote_store_reader_families(
                                            i, rev_before, &mut lists, work,
                                        );
                                    }
                                    progress = true;
                                    continue;
                                }
                                answer => answer,
                            };
                            force.retain(|forced| *forced != i);
                            self.note_reads(i, obs_before, facts_before);
                            // What a fresh answer watches replaces what the
                            // last one did; its reply's parse may add more.
                            self.resources[i].watching = self.store.take_topics();
                            match answer {
                                Err(RunnerError::Data {
                                    resource,
                                    error:
                                        DataError::DeferredAtBake {
                                            message: m,
                                            warning: w,
                                            fact,
                                        },
                                }) => {
                                    debug_assert!(!(w && fact));
                                    if w {
                                        let warning = format!(
                                            "warning [deferred-at-bake] resource `{resource}`: {m}; \
                                             keeping its placeholder until launch, where this option is refused"
                                        );
                                        if !self.bake_warnings.contains(&warning) {
                                            self.bake_warnings.push(warning);
                                        }
                                    }
                                    // Activation asks again; a fact-deferred `else` row uses its zero.
                                    let value = self
                                        .placeholder(i, &row, &work.resources[..declared])
                                        .or_else(|| {
                                            (fact && self.is_placeholder_row(i))
                                                .then(|| super::zero(&self.plan, row.ty))
                                                .flatten()
                                        })
                                        .ok_or_else(|| self.unanswerable(i))?;
                                    self.resources[i].stale = true;
                                    self.note_deferred(i, &args);
                                    fault_page = false;
                                    work.pending_res[slot] = true;
                                    work.awaiting[slot] = true;
                                    placeholder = true;
                                    origin = 0;
                                    generation = 0;
                                    Held::new(value)
                                }
                                // @ref LLP 1027.000 D3 — a TypeScript answer's
                                // failure belongs to its resource, not its input.
                                Err(RunnerError::Data {
                                    resource,
                                    error: DataError::Failed(code, why, reason),
                                }) => {
                                    let Some((kept, ph, va, af)) = self.stand_in(
                                        i,
                                        &args,
                                        work.states[slot].as_ref(),
                                        &work.resources[..declared],
                                        true,
                                        false,
                                    ) else {
                                        return Err(RunnerError::Data {
                                            resource,
                                            error: DataError::Failed(code, why, reason),
                                        });
                                    };
                                    (placeholder, value_args, answered_for) = (ph, va, af);
                                    let failure =
                                        crate::failure::Failure::source(code, why, reason);
                                    (work.effects[slot], work.pending_res[slot]) = self
                                        .settle_failure(
                                            i,
                                            &args,
                                            failure,
                                            held_at,
                                            &mut keep_order,
                                            &mut pass_effects,
                                        )?;
                                    kept
                                }
                                // A turn over its budget (`overrun.rs`): the
                                // resource keeps what it shows and is held to be
                                // asked again, an ask in flight; its streak
                                // spent, or the turn having written the store,
                                // which a re-ask would write again, it fails as
                                // any refusal does. The asking commit stands
                                // (LLP 1027.000 D3).
                                Err(e)
                                    if super::overrun::is_overrun(&e)
                                        && !self.streaming(i)
                                        && (work.states[slot].is_some()
                                            || self
                                                .placeholder(i, &row, &work.resources[..declared])
                                                .is_some()) =>
                                {
                                    let why = crate::failure::Failure::of(&e);
                                    let (kept, ph, va, af) = self
                                        .stand_in(
                                            i,
                                            &args,
                                            work.states[slot].as_ref(),
                                            &work.resources[..declared],
                                            true,
                                            false,
                                        )
                                        .expect("checked");
                                    (placeholder, value_args, answered_for) = (ph, va, af);
                                    let reasks =
                                        self.overrun_reasks(Target::Resource(i), &args, refreshed);
                                    if super::overrun::reask_after(reasks).is_some()
                                        && !self.resources[i].first_turn_wrote
                                    {
                                        work.effects[slot] = RequestEffect::Wait {
                                            args: args.clone(),
                                            reasks,
                                            forced: refreshed,
                                            why: why.message,
                                        };
                                        work.pending_res[slot] = true;
                                    } else {
                                        (work.effects[slot], work.pending_res[slot]) = self
                                            .settle_failure(
                                                i,
                                                &args,
                                                why,
                                                held_at,
                                                &mut keep_order,
                                                &mut pass_effects,
                                            )?;
                                    }
                                    kept
                                }
                                Err(error) => return Err(error),
                                // An upload's ended answer asks no source: not held (LLP 1103 D5a).
                                Ok(Answer::Now(v)) if held => {
                                    let Some((kept, ph, va, af)) = self.stand_in(
                                        i,
                                        &args,
                                        work.states[slot].as_ref(),
                                        &work.resources[..declared],
                                        true,
                                        true,
                                    ) else {
                                        self.refuse_held_at_once(i)?;
                                        unreachable!()
                                    };
                                    let cursor = self.sample_cursor(i, None);
                                    work.effects[slot] = self.keep_now(
                                        i,
                                        &args,
                                        Kept::Value(Held::new(v), cursor),
                                        &mut keep_order,
                                    )?;
                                    (placeholder, value_args, answered_for) = (ph, va, af);
                                    checked = false;
                                    work.pending_res[slot] = true;
                                    kept
                                }
                                Ok(Answer::Now(v)) => {
                                    generation = self.inspected_request(i);
                                    if work.pending_res[slot] || self.streaming(i) {
                                        // Newer arguments answered now: the older
                                        // request's reply is no longer wanted.
                                        work.effects[slot] = RequestEffect::Answered;
                                        work.pending_res[slot] = false;
                                    }
                                    self.revalidated(i, work.states[slot].as_ref(), &v);
                                    self.resources[i].stale = false;
                                    self.resources[i].fact_reader =
                                        self.resources[i].ask_fact_reader;
                                    self.resources[i].replay_unsafe = false;
                                    self.note_answered(i);
                                    pass_effects.keep_answer(i, args.clone(), v.clone());
                                    if !from_ledger {
                                        origin = self.writes.tick();
                                    }
                                    Held::new(v)
                                }
                                Ok(Answer::Later(request)) => {
                                    let source_turn = request.immediate_source_turn();
                                    if self.is_placeholder_row(i) && !source_turn {
                                        self.discard_request(&request);
                                        for request in self.data.more_for(Target::Resource(i)) {
                                            self.discard_request(&request);
                                        }
                                        return Err(self.unanswerable(i));
                                    }
                                    let requests = self
                                        .requests_for(Target::Resource(i), request)
                                        .map_err(|error| RunnerError::Data {
                                            resource: self.target_name(Target::Resource(i)),
                                            error,
                                        })?;
                                    let (kept, ph, va, af) = self
                                        .stand_in(
                                            i,
                                            &args,
                                            work.states[slot].as_ref(),
                                            &work.resources[..declared],
                                            true,
                                            true,
                                        )
                                        .or_else(|| {
                                            source_turn
                                                .then(|| super::zero(&self.plan, row.ty))
                                                .flatten()
                                                .map(|v| (Held::new(v), true, args.clone(), None))
                                        })
                                        .ok_or_else(|| self.unanswerable(i))?;
                                    (placeholder, value_args, answered_for) = (ph, va, af);
                                    let mode = if !refreshed {
                                        Enqueue::Ordinary
                                    } else if !forced
                                        && !work.invalidated[slot]
                                        && waiting.binary_search(&i).is_ok()
                                    {
                                        let secrets = self.secrets_unseen(
                                            i,
                                            &row,
                                            &work.resources[..declared],
                                            ready,
                                        );
                                        if self.waiting_invalidated(i, &row, secrets) {
                                            work.invalidated[slot] = true;
                                            Enqueue::Forced
                                        } else {
                                            Enqueue::Waiting
                                        }
                                    } else {
                                        Enqueue::Forced
                                    };
                                    work.effects[slot] = RequestEffect::Later {
                                        args: args.clone(),
                                        requests,
                                        mode,
                                    };
                                    work.pending_res[slot] = true;
                                    kept
                                }
                            }
                        }
                    };
                    let value = if reused {
                        work.adopted[slot] = compiled;
                        value
                    } else {
                        if !checked {
                            self.check_shape(i, value.get(&self.plan))?;
                        }
                        // A fresh answer equal to the last keeps its object,
                        // unless that would lose the compiled mark (a refused
                        // kept seed equal to the compiled fallback is still a
                        // fallback to an identity that reads it, kept.rs), or
                        // give a placeholder one (`secrets_unseen`).
                        match &work.states[slot] {
                            Some(s)
                                if Held::equivalent(&s.value, &value)
                                    && (s.value.is_compiled() || !value.is_compiled())
                                    && !(placeholder && s.value.is_compiled()) =>
                            {
                                s.value.clone()
                            }
                            _ => value,
                        }
                    };
                    // What derives and views read: the answer, with the
                    // writes that affect it laid over it.
                    let shown = self.shown(
                        i,
                        answered_for.as_deref().unwrap_or(&value_args),
                        &value,
                        origin,
                        &mut retired,
                    );
                    work.resource_changed[slot] = !matches!(
                        &self.resources[i].value,
                        Some(old) if Held::same(old, &shown)
                    );
                    work.resources[slot] = Some(shown);
                    // A value kept across idleness stays no answer until a
                    // fresh one, asked since, replaces it (LLP 1161.001 D1).
                    let was = work.states[slot]
                        .as_ref()
                        .map_or((kept_slept, 0), |s| (s.slept, s.origin));
                    let slept = !from_ledger && was.0 && was.1 == origin && !placeholder;
                    // The page's answer (or a fault row's placeholder) stands while
                    // its origin does, as no fresh stand-in.
                    let from_page = !from_ledger
                        && !value.is_compiled()
                        && work.states[slot].as_ref().is_some_and(|s| {
                            s.from_page
                                && s.origin == origin
                                && (!placeholder || (s.placeholder && fault_page))
                        });
                    let fallback = !reused
                        && (work.adopted[slot]
                            || work.states[slot].is_none() && value.is_compiled());
                    self.finish_settled_fault(i, placeholder || fallback);
                    work.states[slot] = Some(ResourceState {
                        inspection_generation: generation,
                        args: value_args,
                        value,
                        store_revision: self.store.revision(),
                        placeholder,
                        kept_seed,
                        from_page,
                        origin,
                        answered_for,
                        asleep: false,
                        slept,
                    });
                    pass_effects.note_inspection(self, i);
                    self.inspected_success(i, generation);
                    work.settled_res[slot] = true;
                    work.current_res[slot] =
                        self.is_current(i, work.states[slot].as_ref(), &work.resource_args[slot]);
                    #[cfg(test)]
                    if self.member(i).is_some() {
                        super::each::count_member_settled();
                    }
                    if work.is_sparse() && i >= declared && self.store.revision() != rev_before {
                        self.promote_store_reader_families(i, rev_before, &mut lists, work);
                    }
                    progress = true;
                }
                if all && work.all_settled() {
                    break;
                }
                if !progress {
                    return Err(RunnerError::Cycle);
                }
            }

            let revision = self.store.revision();
            // A resource later in plan order may have written after an
            // earlier reader settled, or asked a failed one again
            // (`answer_call`). Repeat against the tentative states;
            // the writer's state already carries the new revision, so it
            // does not refresh itself, and only live readers can ask again
            // (LLP 1161.002 D2).
            let asked = self.take_forced(&mut force);
            if asked || self.has_stale_store_reader(work, revision, rev_at_pass_start, &leaving) {
                // Bounded by the first pass's rows, so passes that each add rows end.
                if passes >= *limit.get_or_insert(self.resources.len() + 1) {
                    return Err(RunnerError::Cycle);
                }
                if work.is_sparse() {
                    work.ensure_all_with(&self.resources, |r| self.work_state(r));
                    work.sort_runtime_order();
                }
                continue;
            }

            // A list's refresh went to its members, and a member that leaves is owed
            // none; what a pass asked of it is never handed out.
            force.retain(|i| !lists.contains_key(i) && !leaving.contains(i));
            self.reconciling
                .retain(|i| !lists.contains_key(i) && !leaving.contains(i));
            for &m in &leaving {
                if let Some(slot) = work.slot(m) {
                    self.replace_effect(&mut work.effects[slot], RequestEffect::None);
                    work.states[slot] = None;
                }
            }
            self.publish_settlement(
                work,
                derives,
                derive_store_dependent,
                store_readers,
                revision,
                settled_families,
                &leaving,
                &retired,
                force,
                mutations_unsynced,
                pass_effects,
            );
            return Ok(());
        }
    }
}

#[cfg(test)]
#[path = "settlement_tests.rs"]
mod tests;
