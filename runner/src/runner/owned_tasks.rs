//! Tasks use the scheduler's runtime rows, one per live owning instance
//! (LLP 1035.005.004 D6). A recycled row gets a new arming generation, so
//! a native callback from its predecessor cannot run it.
use super::*;
use std::rc::{Rc, Weak};

pub(super) type TaskOwner = Option<Weak<std::cell::RefCell<vm::Owned>>>;

/// The instance half of the commit checkpoint. Tree clones share storage,
/// so each owner's contents must be saved separately from its identity.
pub(super) struct RenderCheckpoint {
    tree: Tree,
    ids: crate::instance::IdsCheckpoint,
    storage: Vec<(RowSlots, vm::Owned)>,
    rows: crate::instance::RowWrites,
    notes: Vec<String>,
    renewed: Vec<ViewId>,
    shown: crate::list_api::RowsShown,
    deferred_edges: Vec<(u32, Vec<Target>)>,
    held_edges: Vec<u32>,
}

pub(super) fn same_owner(a: &TaskOwner, b: &TaskOwner) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Weak::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

impl<D: DataSource> Runner<D> {
    pub(super) fn checkpoint_render(&self) -> Option<RenderCheckpoint> {
        if !self.transactional_render() {
            return None;
        }
        let tree = self.tree.as_ref()?;
        Some(RenderCheckpoint {
            tree: tree.clone(),
            ids: self.ids.checkpoint(),
            storage: tree.save_storage(),
            rows: self.row_writes.clone(),
            notes: self.notes.clone(),
            renewed: self.renewed.clone(),
            shown: self.shown.clone(),
            deferred_edges: self.deferred_edges.clone(),
            held_edges: self.held_edges.clone(),
        })
    }

    pub(super) fn restore_render(&mut self, saved: RenderCheckpoint) {
        self.tree = Some(saved.tree);
        self.ids.restore(saved.ids);
        self.row_writes = saved.rows;
        self.notes = saved.notes;
        self.renewed = saved.renewed;
        self.shown = saved.shown;
        self.deferred_edges = saved.deferred_edges;
        self.held_edges = saved.held_edges;
        for (storage, value) in saved.storage {
            *storage.borrow_mut() = value;
        }
    }

    pub(super) fn transactional_render(&self) -> bool {
        self.plan.resources.iter().any(|r| r.owner.is_some())
            || self.plan.mutations.iter().any(|m| m.owner.is_some())
            || self.plan.timers.iter().any(|t| t.owner.is_some())
    }

    /// New task frames and immediate owned answers must all validate before
    /// any render reaches the kernel. A refusal keeps the previous instances.
    pub(super) fn render_task_owned(
        &mut self,
        settled: bool,
        update: impl FnOnce(&mut Tree, &mut Update<'_>) -> Result<(), crate::instance::InstanceError>,
    ) -> Result<CommitReceipt, RunnerError> {
        let (mut ops, mut surfaces, _) = self.update_ops(settled, update)?;
        let mut settled = settled;
        for _ in 0..super::owned::RENDERS {
            let owners = self.tree.as_ref().expect("booted").owners();
            let changed = self.reconcile_owned(&owners)?;
            if !changed {
                self.reconcile_tasks(&owners)?;
            }
            drop(owners);
            if !changed {
                return self.publish_render(ops, surfaces, settled);
            }
            let (next, next_surfaces, _) = self.update_ops(true, |tree, u| tree.update(u))?;
            ops.extend(next);
            surfaces.extend(next_surfaces);
            settled = true;
        }
        self.poison();
        Err(RunnerError::Cycle)
    }

    pub(super) fn timer_row(&self, i: usize) -> &exact_plan::TimersRow {
        &self.plan.timers[self.timers[i].site]
    }

    pub(super) fn task_name(&self, i: usize) -> String {
        let name = self.plan.str(self.timer_row(i).name);
        if self.timers[i].owner.is_some() {
            format!("{}@{}", name, self.timers[i].path)
        } else {
            name.to_string()
        }
    }

    /// This timer's interval in milliseconds: for a computed `after`, the delay
    /// it was armed with (LLP 1092 D8); for a literal timer, `row.interval_ms`.
    pub(super) fn timer_interval_ms(&self, i: usize) -> u32 {
        let (row, t) = (self.timer_row(i), &self.timers[i]);
        if row.computed_delay {
            debug_assert!(!t.armed || t.interval_ms >= 1);
            t.interval_ms
        } else {
            debug_assert!(!t.armed || row.frame || row.change || t.interval_ms == row.interval_ms);
            row.interval_ms
        }
    }

    pub(super) fn arm_task(&mut self, i: usize, on: bool, key: Option<String>, delay: Option<u32>) {
        let row = self.timer_row(i);
        let (frame, change, once, computed) = (row.frame, row.change, row.once, row.computed_delay);
        let cause = self.cause().scheduled();
        let t = &mut self.timers[i];
        if !on {
            t.armed = false;
            t.interval_ms = 0;
            t.next_ms = f64::INFINITY;
            t.key = None;
            t.completion = Default::default();
        } else if !t.armed || t.key != key {
            let interval = delay.expect("arming row must supply its interval");
            debug_assert!(frame || change || interval >= 1);
            debug_assert!(!computed || (once && !frame && !change));
            t.armed = true;
            t.interval_ms = interval;
            t.cause = cause;
            t.generation = t.generation.wrapping_add(1);
            t.completion = Default::default();
            t.key = key;
            t.base = self.now_ms;
            t.k = 1;
            t.next_ms = if frame {
                virtual_frame(self.now_ms, 1)
            } else {
                self.now_ms + f64::from(interval)
            };
        }
    }

    pub(super) fn task_gate(
        &self,
        i: usize,
        frames: &[Frame],
    ) -> Result<(bool, Option<String>, Option<u32>), RunnerError> {
        let row = self.timer_row(i);
        let name = || self.plan.str(row.name);
        let eval = |code, what| {
            self.eval(code, &[], frames)
                .map_err(|e| e.evaluated(|| format!("task {:?} {what}", name())))
        };
        let on = !row.gated || eval(row.gate, "gate")? == Value::Bool(true);
        let key = if row.keyed && on {
            Some(
                crate::instance::key_text(&eval(row.key, "key")?).ok_or_else(|| {
                    RunnerError::TaskKey {
                        task: name().to_string(),
                    }
                })?,
            )
        } else {
            None
        };
        let arming = on && (!self.timers[i].armed || self.timers[i].key != key);
        let delay = if !arming {
            None
        } else if !row.computed_delay {
            Some(row.interval_ms)
        } else {
            let valid = |ms: f64| {
                ms.is_finite() && ms.fract() == 0.0 && (1.0..=f64::from(u32::MAX)).contains(&ms)
            };
            match eval(row.delay, "delay")? {
                Value::Number(ms) if valid(ms) => Some(ms as u32),
                _ => {
                    return Err(RunnerError::TaskInterval {
                        task: name().to_string(),
                    })
                }
            }
        };
        Ok((on, key, delay))
    }

    pub(super) fn reconcile_tasks(
        &mut self,
        owners: &[crate::instance::OwnerInst],
    ) -> Result<(), RunnerError> {
        let first = self.plan.timers.len();
        let live_owners: std::collections::HashSet<*const std::cell::RefCell<vm::Owned>> =
            owners.iter().map(|o| Rc::as_ptr(&o.storage)).collect();
        let mut held_map: std::collections::HashMap<
            (*const std::cell::RefCell<vm::Owned>, usize),
            usize,
        > = std::collections::HashMap::new();
        let mut free_slots: Vec<usize> = Vec::new();
        let mut max_instance = self.timers[..first]
            .iter()
            .map(|t| t.instance)
            .max()
            .unwrap_or(0);
        for i in first..self.timers.len() {
            max_instance = max_instance.max(self.timers[i].instance);
            let owner_ptr = self.timers[i]
                .owner
                .as_ref()
                .and_then(|w| w.upgrade())
                .map(|s| Rc::as_ptr(&s))
                .filter(|p| live_owners.contains(p));
            match owner_ptr {
                Some(ptr) => {
                    held_map.insert((ptr, self.timers[i].site), i);
                }
                None => {
                    if self.timers[i].owner.is_some() || self.timers[i].armed {
                        self.arm_task(i, false, None, None);
                        self.timers[i].owner = None;
                    }
                    free_slots.push(i);
                }
            }
        }
        // Pop from the back so recycled slots still match the lowest-index order.
        free_slots.reverse();
        let mut seen = Vec::new();
        for owner in owners {
            let tasks: Vec<u32> = owner.storage.borrow().tasks.clone();
            let owner_ptr = Rc::as_ptr(&owner.storage);
            for site in tasks {
                let i = held_map
                    .get(&(owner_ptr, site as usize))
                    .copied()
                    .unwrap_or_else(|| {
                        let mut timer = self.timers[site as usize].clone();
                        max_instance += 1;
                        timer.instance = max_instance;
                        timer.owner = Some(Rc::downgrade(&owner.storage));
                        timer.path = owner.path.clone();
                        let slot = match free_slots.pop() {
                            Some(i) => {
                                timer.generation = self.timers[i].generation.wrapping_add(1);
                                self.timers[i] = timer;
                                i
                            }
                            None => {
                                self.timers.push(timer);
                                self.timers.len() - 1
                            }
                        };
                        held_map.insert((owner_ptr, site as usize), slot);
                        slot
                    });
                let (on, key, delay) = self.task_gate(i, &owner.frames)?;
                seen.push((i, on, key, delay));
            }
        }
        for (i, on, key, delay) in seen {
            self.arm_task(i, on, key, delay);
        }
        Ok(())
    }

    /// Fire task `i`: its commit, or `None` for an idle firing
    /// ([`Runner::run_task`]).
    pub(super) fn task_action(&mut self, i: usize) -> Result<Option<CommitReceipt>, RunnerError> {
        let frames = match &self.timers[i].owner {
            None => Vec::new(),
            Some(weak) => {
                let storage = weak
                    .upgrade()
                    .ok_or(crate::machine::Trap::BadScope { pc: 0, depth: 0 })?;
                self.tree
                    .as_ref()
                    .unwrap()
                    .owners()
                    .into_iter()
                    .find(|o| Rc::ptr_eq(&o.storage, &storage))
                    .map(|o| o.frames)
                    .ok_or(crate::machine::Trap::BadScope { pc: 0, depth: 0 })?
            }
        };
        let row = self.timer_row(i);
        let args = row
            .args
            .iter()
            .map(|a| self.eval(self.plan.arg(a).expr, &[], &frames))
            .collect::<Result<Vec<_>, _>>()?;
        let action = row.action;
        self.as_cause(self.timers[i].cause, |r| {
            let was_poisoned = r.poisoned;
            let result = r.run_task(action, &args, &frames);
            r.record_ran("task", r.plan.action(action).name, was_poisoned, &result);
            result
        })
    }
}

#[cfg(test)]
#[path = "owned_tasks_tests.rs"]
mod tests;
