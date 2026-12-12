//! A child's requests (LLP 1035.005.004). A resource a child declares is
//! owned by each instance of the child's use: one request per instance, with
//! its own value, `pending`, ticket and refresh, made with the instance and
//! let go with it.
//!
//! The render makes instances, so it is where an owned request starts: a new
//! instance's storage gets a request showing its placeholder. After the
//! render, [`Runner::reconcile_owned`] reads each live instance's gates and
//! arguments in that instance's frames, gives a new request a runtime row (a
//! row after the declared ones, as a list's members are), records what each
//! row wants, and lets go of the rows of instances the render destroyed. A
//! settlement then asks what changed, through the root's machinery: the row
//! settles as a root resource does, with the recorded gate and arguments in
//! place of its plan's code. The render that follows shows what it asked
//! (`pending`) or what answered, copied into each instance's storage before
//! the render ([`Runner::sync_owned`]). So an answer, even an immediate one,
//! lands in a render after the one that made the instance.
//!
//! A child used outside every region has one instance, as long-lived as the
//! root: its resources are the root's rows, marked `late`, which settle with
//! the root's once its slots are initialized at boot (D2).

use super::*;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// Outcome of a live owned resource instance after a launch boot.
#[derive(Clone, Debug, PartialEq)]
pub enum OwnedLaunch {
    /// Settled to a concrete value for its evaluated arguments.
    Settled(Vec<Value>, Value),
    /// Asked during launch but left pending, failed, showing a placeholder,
    /// reading the store, or tainted for its evaluated arguments.
    Unsettled(Vec<Value>),
}

/// The runner's row for one instance's request.
#[derive(Clone)]
#[cfg_attr(test, derive(Debug))]
pub(super) struct OwnedRow {
    /// The plan's resource.
    pub(super) site: usize,
    /// The instance's path, which finds its page's answer (`PageAnswers`)
    /// and names it in the agent's `state` and the journal.
    pub(super) path: String,
    /// The instance's storage: gone once the render destroys the instance.
    pub(super) storage: Weak<RefCell<vm::Owned>>,
    /// The gate and arguments the instance's frames read at the last render.
    pub(super) want: Want,
    /// Its instance was destroyed: its request was let go, and it settles to
    /// nothing until a new request takes its row.
    pub(super) gone: bool,
    /// Its instance is a launch instance, made by the boot render, and the
    /// request has not settled yet: it takes the bake's answer (D8).
    pub(super) launch: bool,
}

/// What an instance's request asks for.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Want {
    /// Its `when` holds (true when it has none).
    pub(super) open: bool,
    /// Its arguments, read while open or to match a launch checkpoint.
    pub(super) args: Vec<Value>,
}

/// How many renders one commit may make while owned requests answer at once
/// and ask again: past it, a request's arguments read its own answer.
pub(super) const RENDERS: usize = 64;

impl<D: DataSource> Runner<D> {
    /// Row `i`'s instance request, when it is one.
    pub(super) fn owned_row(&self, i: usize) -> Option<&OwnedRow> {
        self.resources.get(i).and_then(|row| row.owned.as_ref())
    }

    /// Whether settlement leaves row `i` alone: a declared resource a
    /// child's instances own (each has a row of its own), a `late` one before
    /// its instance's slots exist, or the row of a destroyed instance.
    pub(super) fn settles_to_nothing(&self, i: usize) -> bool {
        match self.owned_row(i) {
            Some(o) => o.gone,
            None if i < self.plan.resources.len() => {
                let row = &self.plan.resources[i];
                row.owner.is_some() || row.late && !self.late_ready
            }
            None => false,
        }
    }

    /// At boot, once the `late` slots exist: a child used outside every
    /// region asks what it owns, reading them (D2).
    pub(super) fn settle_late(&mut self, compiled: bool) -> Result<(), RunnerError> {
        self.late_ready = true;
        if self.plan.resources.iter().any(|r| r.late) {
            self.settle(compiled)?;
        }
        Ok(())
    }

    /// Render `update` and every render owned requests need after it: while
    /// a render leaves an instance whose request changed, settle what it
    /// asks and render again (module doc).
    pub(super) fn render_owned(
        &mut self,
        settled: bool,
        update: impl FnOnce(&mut Tree, &mut Update<'_>) -> Result<(), crate::instance::InstanceError>,
    ) -> Result<CommitReceipt, RunnerError> {
        if self.transactional_render() {
            return self.render_task_owned(settled, update);
        }
        self.render_once(settled, update)
    }

    /// After the boot's first frame, whose `receipt` it extends: the renders
    /// its instances' requests need.
    pub(super) fn boot_owned(&mut self, receipt: &mut CommitReceipt) -> Result<(), RunnerError> {
        self.owned_launch = true;
        let result = (|| {
            let owners = self.tree.as_ref().expect("booted").owners();
            let asked = self.reconcile_owned(&owners)?;
            if !asked {
                self.reconcile_tasks(&owners)?;
                return Ok(());
            }
            drop(owners);
            // Keep `owned_launch` and checkpoint `page_answers` alive across
            // the boot's chained owned renders so a gated resource whose
            // prerequisite settles on render 1 can adopt its checkpoint answer
            // once its gate opens on render 2.
            let next = self.render_owned(true, |tree, u| tree.update(u))?;
            *receipt = merged(std::mem::take(receipt), next);
            Ok(())
        })();
        self.owned_launch = false;
        for r in 0..self.resources.len() {
            if self.resources[r].owned.as_ref().is_some_and(|o| o.launch) {
                if let Some(o) = self.resources[r].owned.as_mut() {
                    o.launch = false;
                }
            }
        }
        // The first frame's launch asks are made: their marks go, as the
        // boot's own do (`boot_inner`), so a later forced ask is a refresh.
        self.launch.clear();
        // A checkpoint's answers that no launch instance took are dropped,
        // so an instance made later asks.
        for i in 0..self.plan.resources.len() {
            if self.plan.resources[i].owner.is_some() {
                self.resources[i].page_answers = None;
            }
        }
        result
    }

    /// After a render: each live instance's requests' gates and arguments,
    /// read in its frames; a row for each new request; the requests of
    /// destroyed instances let go. When anything changed, settle it, and say
    /// so: the caller renders again. (A `refresh` is the commit's own
    /// settlement's, which settles every row.)
    pub(super) fn reconcile_owned(
        &mut self,
        owners: &[crate::instance::OwnerInst],
    ) -> Result<bool, RunnerError> {
        let requests = self.plan.resources.iter().any(|r| r.owner.is_some());
        // A destroyed instance's sends go with it (D6); nothing a live
        // instance shows reads them.
        if self.sends_live() {
            let live: Vec<_> = owners.iter().map(|o| o.storage.clone()).collect();
            self.reconcile_sends(&live);
        }
        if !requests {
            return Ok(false);
        }
        let mut changed = false;
        let mut live = vec![false; self.resources.len()];
        for owner in owners {
            let requests: Vec<(usize, Option<usize>)> = (owner.storage.borrow().requests)
                .iter()
                .map(|q| (q.resource as usize, q.row))
                .collect();
            for (k, (site, row)) in requests.into_iter().enumerate() {
                let mine = row.filter(|&r| {
                    self.owned_row(r).is_some_and(|o| {
                        !o.gone && std::ptr::eq(o.storage.as_ptr(), Rc::as_ptr(&owner.storage))
                    })
                });
                let waiting_launch_page = self.owned_launch
                    && mine.is_some_and(|r| {
                        self.resources[r]
                            .state
                            .as_ref()
                            .is_none_or(|s| s.placeholder && s.asleep)
                    });
                let page_path =
                    (mine.is_none() || waiting_launch_page).then_some(owner.path.as_str());
                let want = self.owned_want(site, &owner.frames, page_path)?;
                let r = match mine {
                    Some(r) => {
                        // Read immutably first so unchanged owned rows do not trigger
                        // a `ResourceTable` undo-log copy via `IndexMut`.
                        let (path_changed, same, prev_open) = {
                            let o = self.resources[r].owned.as_ref().expect("owned");
                            (
                                o.path != owner.path,
                                o.want.open == want.open
                                    && crate::compare::unchanged_arguments(
                                        &o.want.args,
                                        &want.args,
                                    ),
                                o.want.open,
                            )
                        };
                        if path_changed || !same {
                            let o = self.resources[r].owned.as_mut().expect("owned");
                            if path_changed {
                                o.path.clone_from(&owner.path);
                            }
                            if !same {
                                // Dropping the launch arguments needs no settlement.
                                let needs_settle = prev_open || want.open;
                                changed |= needs_settle;
                                o.want = want;
                                if needs_settle {
                                    self.mark_member_dirty(r);
                                }
                            }
                        }
                        r
                    }
                    None => {
                        let r = self.add_owned(site, owner, want);
                        owner.storage.borrow_mut().requests[k].row = Some(r);
                        changed = true;
                        r
                    }
                };
                if r >= live.len() {
                    live.resize(r + 1, false);
                }
                live[r] = true;
            }
        }
        let gone: Vec<usize> = (0..self.resources.len())
            .filter(|&r| {
                self.owned_row(r).is_some_and(|o| !o.gone) && !live.get(r).copied().unwrap_or(false)
            })
            .collect();
        if !gone.is_empty() {
            self.let_go_owned(&gone);
            changed = true;
        }
        if changed {
            self.settle(false)?;
            for r in 0..self.resources.len() {
                let still_waiting = self.owned_launch
                    && self.resources[r]
                        .state
                        .as_ref()
                        .is_none_or(|s| s.placeholder && s.asleep);
                if !still_waiting && self.resources[r].owned.as_ref().is_some_and(|o| o.launch) {
                    if let Some(o) = self.resources[r].owned.as_mut() {
                        o.launch = false;
                    }
                }
            }
        }
        Ok(changed)
    }

    /// Resource `site`'s gate and arguments in an instance's `frames`.
    fn owned_want(
        &self,
        site: usize,
        frames: &[Frame],
        page_path: Option<&str>,
    ) -> Result<Want, RunnerError> {
        let row = &self.plan.resources[site];
        let name = || self.plan.str(row.name).to_string();
        let open = match row.gate.iter().next() {
            None => true,
            Some(gate) => {
                let code = self.plan.arg(gate).expr;
                let value = self
                    .eval(code, &[], frames)
                    .map_err(|e| e.evaluated(|| format!("resource {:?} gate", name())))?;
                value == Value::Bool(true)
            }
        };
        let page = self.resources[site].page_answers.as_deref();
        if !open
            && !page_path
                .zip(page)
                .is_some_and(|(path, page)| page.has_path(path))
        {
            return Ok(Want {
                open,
                args: Vec::new(),
            });
        }
        let mut args = Vec::with_capacity(row.args.len as usize);
        for (k, a) in row.args.iter().enumerate() {
            let code = self.plan.arg(a).expr;
            let value = match self.eval(code, &[], frames) {
                Ok(value) => value,
                // The checkpoint admits answers only at this row's arity.
                // A trapping argument leaves it with no matching answer.
                Err(_) if !open => {
                    return Ok(Want {
                        open,
                        args: Vec::new(),
                    });
                }
                Err(e) => {
                    return Err(e.evaluated(|| format!("resource {:?} argument {}", name(), k + 1)));
                }
            };
            args.push(value);
        }
        Ok(Want { open, args })
    }

    /// A row for `owner`'s request for resource `site`: a destroyed
    /// instance's row of the same resource with nothing in flight, or a new
    /// one after the rest.
    fn add_owned(&mut self, site: usize, owner: &crate::instance::OwnerInst, want: Want) -> usize {
        let free = (0..self.resources.len()).find(|&r| {
            self.owned_row(r).is_some_and(|o| o.gone && o.site == site)
                && !self.pending.has_target(Target::Resource(r))
        });
        let mut row = resources::ResourceRow {
            owned: Some(OwnedRow {
                site,
                path: owner.path.clone(),
                storage: Rc::downgrade(&owner.storage),
                want,
                gone: false,
                launch: self.owned_launch,
            }),
            ..Default::default()
        };
        let r = match free {
            Some(r) => {
                self.refresh_next.retain(|x| *x != r);
                self.forget_resource_row(r);
                row.dirty = self.resources[r].dirty;
                self.resources[r] = row;
                r
            }
            None => {
                self.resources.push(row);
                self.resources.len() - 1
            }
        };
        self.mark_member_dirty(r);
        r
    }

    /// Let go of each row in `gone`, whose instance the render destroyed: its
    /// request goes, and a late answer to it is dropped (D4).
    fn let_go_owned(&mut self, gone: &[usize]) {
        for &r in gone {
            self.forget_ticket_removed(Target::Resource(r));
            let mut owned = self.resources[r].owned.take().expect("owned");
            owned.gone = true;
            owned.storage = Weak::new();
            let dirty = self.resources[r].dirty;
            self.resources[r] = resources::ResourceRow {
                owned: Some(owned),
                dirty,
                ..Default::default()
            };
            self.refresh_next.retain(|x| *x != r);
            self.mark_member_dirty(r);
        }
        self.sync_pending_flags();
    }

    /// Seed `work.states[slot]` from `page_answers` or a held geometry state
    /// when a member or launch owned row first enters open settlement (including
    /// a launch owned row waking from its initial placeholder sleep).
    pub(super) fn seed_work_state(
        &mut self,
        i: usize,
        slot: usize,
        launch: bool,
        args: &[Value],
        force: &mut Vec<usize>,
        work: &mut super::settlement::Work,
    ) {
        let adopt_launch_placeholder = launch
            && work.states[slot]
                .as_ref()
                .is_some_and(|s| s.placeholder && s.asleep);
        if work.states[slot].is_some() && !adopt_launch_placeholder {
            return;
        }
        let seeded = if adopt_launch_placeholder {
            let mut seeded_force = Vec::new();
            let state = self.seed_member(i, args, Some(&mut seeded_force));
            if state.is_some() {
                force.retain(|f| *f != i);
                for f in seeded_force {
                    if !force.contains(&f) {
                        force.push(f);
                    }
                }
            }
            state
        } else {
            self.seed_member(i, args, Some(force))
        };
        if let Some(state) = seeded {
            work.states[slot] = Some(state);
        } else if work.states[slot].is_none() {
            work.states[slot] = self.held_state(i);
        }
        if self.resources[i].awaiting {
            work.awaiting[slot] = true;
            work.pending_res[slot] = true;
        }
    }

    /// Copy what each live instance request's row shows into its instance's
    /// storage, which its view reads; the resources whose requests changed,
    /// whose readers the render must visit.
    pub(super) fn sync_owned(&mut self) -> Vec<usize> {
        if !self.plan.resources.iter().any(|r| r.owner.is_some()) {
            return Vec::new();
        }
        let mut changed = Vec::new();
        for r in 0..self.resources.len() {
            let Some(o) = self.owned_row(r).filter(|o| !o.gone) else {
                continue;
            };
            let Some(storage) = o.storage.upgrade() else {
                continue;
            };
            let site = o.site;
            let row = &self.resources[r];
            let failed = crate::failure::state(
                crate::vm::Column::rows(&self.resources, |row| &row.failed_args),
                crate::vm::Column::rows(&self.resources, |row| &row.failed_why),
                r,
            );
            let mut storage = storage.borrow_mut();
            let Some(request) = storage.requests.iter_mut().find(|q| q.row == Some(r)) else {
                continue;
            };
            let value = row.value.as_ref().unwrap_or(&request.value);
            let same = crate::held::Held::same(value, &request.value)
                && request.pending == row.pending
                && request.current == row.current
                && request.failed == failed;
            if !same {
                request.value = value.clone();
                request.pending = row.pending;
                request.current = row.current;
                request.failed = failed;
                if !changed.contains(&site) {
                    changed.push(site);
                }
            }
        }
        changed
    }

    /// Run an action's `refresh` of resource `i` in the frames it ran in: a
    /// child's reaches only the instance whose action ran (D5).
    pub(super) fn refresh_in(&mut self, i: usize, frames: &[Frame]) {
        let Some(arm) = self.plan.resources.get(i).and_then(|r| r.owner) else {
            self.force_refresh(i);
            return;
        };
        let region = self.plan.arm(arm).region.0;
        let row = Frame::row_of(frames, region)
            .and_then(|s| s.borrow().request(i as u32).and_then(|q| q.row));
        if let Some(r) = row {
            self.force_refresh(r);
        }
    }

    /// Compile into `b` the answers the launch instances' requests settled
    /// on (D8), by resource and arguments, under the root's skips: what
    /// waits, shows a placeholder, drew randomness, read the store or read
    /// the clock (`dated`). A resource whose launch instances settled on
    /// different arguments compiles the first; a launch with other
    /// arguments asks.
    pub fn bake_launch_answers(&self, b: &mut exact_plan::builder::PlanBuilder, dated: &[bool]) {
        for r in 0..self.resources.len() {
            let Some(o) = self.owned_row(r).filter(|o| !o.gone) else {
                continue;
            };
            let row = &self.resources[r];
            let Some(state) = row.state.as_ref().filter(|s| !s.placeholder) else {
                continue;
            };
            let (clock, entropy) = self.resource_ambient_taint(r);
            let skip = row.pending || entropy || clock || row.store_reader;
            let id = exact_plan::ResourcesId(o.site as u32);
            if skip
                || dated.get(o.site) == Some(&true)
                || b.plan().resources[o.site].initial.len > 0
            {
                continue;
            }
            b.set_resource_initial(id, state.value.get(&self.plan));
            b.set_resource_initial_args(id, &state.args);
        }
    }

    /// Every live owned instance's launch outcome on this boot: `(plan_row,
    /// Option<OwnedLaunch>)`. `None` when the instance was asleep;
    /// `Unsettled(args)` when it was pending, failed, showed a placeholder,
    /// read the store, or was tainted; `Settled(args, value)` when it
    /// settled cleanly.
    pub fn launch_owned_answers(&self, dated: &[bool]) -> Vec<(usize, Option<OwnedLaunch>)> {
        let mut out = Vec::new();
        for r in 0..self.resources.len() {
            let Some(o) = self.owned_row(r).filter(|o| !o.gone) else {
                continue;
            };
            let row = &self.resources[r];
            let (clock, entropy) = self.resource_ambient_taint(r);
            let skip = row.pending
                || entropy
                || clock
                || row.store_reader
                || dated.get(o.site) == Some(&true);
            let outcome = if !o.want.open {
                None
            } else if skip || row.failed_args.is_some() {
                Some(OwnedLaunch::Unsettled(o.want.args.clone()))
            } else if let Some(state) = row.state.as_ref().filter(|s| !s.placeholder) {
                Some(OwnedLaunch::Settled(
                    state.args.clone(),
                    state.value.get(&self.plan).clone(),
                ))
            } else {
                Some(OwnedLaunch::Unsettled(o.want.args.clone()))
            };
            out.push((o.site, outcome));
        }
        out
    }

    /// Each live instance request, for the agent's `state` (D8): its
    /// instance's path, its resource and the value its view shows.
    pub fn instance_resources(&self) -> Vec<(&str, usize, Option<&Value>)> {
        (0..self.resources.len())
            .filter_map(|r| {
                let o = self.owned_row(r).filter(|o| !o.gone)?;
                Some((o.path.as_str(), o.site, self.shown_resource_at(r)))
            })
            .collect()
    }
}

/// One commit's receipt for two renders, `a` then `b`: what a host reads
/// of the commit as if it had been one batch. A node made by `a` and
/// destroyed by `b` is in neither list.
pub(super) fn merged(mut a: CommitReceipt, b: CommitReceipt) -> CommitReceipt {
    use std::collections::BTreeSet;
    let gone: BTreeSet<_> = b.destroyed.iter().copied().collect();
    let made: BTreeSet<_> = a.created.iter().copied().collect();
    a.created.retain(|k| !gone.contains(k));
    a.created.extend(b.created);
    a.destroyed
        .extend(b.destroyed.into_iter().filter(|k| !made.contains(k)));
    a.exits
        .extend(b.exits.into_iter().filter(|e| !made.contains(&e.key)));
    a.handoffs.extend(b.handoffs);
    let created: BTreeSet<_> = a.created.iter().copied().collect();
    let live = |k: &exact_kernel::NodeKey| !gone.contains(k) && !created.contains(k);
    for (into, from) in [
        (&mut a.touched, b.touched),
        (&mut a.display_changed, b.display_changed),
        (&mut a.reparented, b.reparented),
        (&mut a.timelines, b.timelines),
        (&mut a.renewed, b.renewed),
        (&mut a.revealed, b.revealed),
    ] {
        into.extend(from);
        let mut seen = BTreeSet::new();
        into.retain(|k| seen.insert(*k));
    }
    a.touched.retain(live);
    a.display_changed.retain(|k| !gone.contains(k));
    a.reparented.retain(|k| !gone.contains(k));
    a.timelines.retain(|k| !gone.contains(k));
    a.renewed.retain(|k| !gone.contains(k));
    a.revealed.retain(|k| !gone.contains(k));
    a.layout_invalidated |= b.layout_invalidated;
    a.batch = b.batch;
    a.root_id = b.root_id;
    a.epoch = b.epoch;
    a
}
