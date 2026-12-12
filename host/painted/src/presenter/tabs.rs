//! Painted radio groups, tablists and menus use the kernel's keys (LLP 1166.000 D2), and a menu
//! its type-ahead. An open surface of the top layer takes every key before these (`key_pressed`,
//! `surface_key`).
use super::*;
use std::collections::BTreeSet;

/// Bound on synchronous chained recovery when a recovered member's `focus`
/// handler removes it; further recovery continues on the next turn.
const MAX_RECOVERY_DEPTH: u8 = 16;

/// Snapshotted `focusout` path, pending group recovery, and focus move counter.
#[derive(Default)]
pub(crate) struct FocusState {
    pub(super) out: Vec<(ViewId, Event)>,
    pub(crate) pending: Option<PendingRecovery>,
    pub(super) record_batches: Option<Vec<u64>>,
    pub(crate) moves: u64,
    pub(super) recovery_depth: u8,
    pub(super) defer_recovery: u8,
    pub(super) draining_commands: u8,
    pub(super) drain_budget: Option<usize>,
    pub(super) servicing: u8,
}

/// Group recovery carried across `autofocus`, `arrive`, an invoker's default
/// action, event bubbling, queued commands, or the next turn (LLP 1166.000 D6).
pub(crate) struct PendingRecovery {
    pub(super) recovery: exact_kernel::RoleRecovery,
    pub(super) removed_id: Option<String>,
    pub(super) moves: u64,
    pub(super) batch: u64,
    pub(super) batches: Vec<u64>,
    pub(super) open_scope: bool,
    pub(super) next_turn: bool,
}

pub(super) fn push_unique(batches: &mut Vec<u64>, batch: u64) {
    if !batches.contains(&batch) {
        batches.push(batch);
    }
}

impl<D: DataSource> Presenter<D> {
    fn role_focusable(&self, id: ViewId, boxed: &BTreeSet<ViewId>) -> bool {
        self.focus_refusal(id).is_none()
            && self.focusable(id)
            && (boxed.contains(&id) || self.inline_shown(id))
    }

    pub(super) fn tab_key(&mut self, id: ViewId, name: &str, now_ms: f64) -> bool {
        let held = self.modifiers();
        if held.ctrl || held.alt || held.meta {
            return false;
        }
        // The kernel answers `None` for a view or key that is not a group's.
        let Some(step) = self.host.kernel().role_step_order(id, name, None) else {
            return false;
        };
        let boxed = self.shown_boxes();
        let next = step
            .order
            .into_iter()
            .find(|id| self.role_focusable(*id, &boxed))
            .unwrap_or(id);
        if next != id {
            if let Some(error) = self.set_focus(Some(next), now_ms) {
                eprintln!("exact: {error}");
            }
            if step.press {
                self.note_press(next);
                self.activate_with(next, now_ms, false);
            }
        }
        true
    }

    /// A printable key at a menu's item moves the focus to the next item it starts
    /// (`Kernel::role_type_ahead`). Whether the key was the menu's; one that starts no item, or
    /// Space with no search under way, is left to the page.
    pub(super) fn type_ahead_key(&mut self, id: ViewId, name: &str, now_ms: f64) -> bool {
        let held = self.modifiers();
        if held.ctrl || held.alt || held.meta {
            return false;
        }
        let mut typed = std::mem::take(&mut self.type_ahead);
        let step = self
            .host
            .kernel()
            .role_type_ahead(id, name, now_ms, &mut typed);
        self.type_ahead = typed;
        // Only for a menu's key: the shown boxes lay the page out.
        let Some(step) = step else {
            return false;
        };
        let boxed = self.shown_boxes();
        let Some(next) = step
            .order
            .into_iter()
            .find(|id| self.role_focusable(*id, &boxed))
        else {
            return false;
        };
        if next != id {
            if let Some(error) = self.set_focus(Some(next), now_ms) {
                eprintln!("exact: {error}");
            }
        }
        true
    }

    pub(super) fn tab_stop(&self, id: ViewId, boxed: &BTreeSet<ViewId>) -> bool {
        self.host
            .kernel()
            .role_tab_stop(id, self.focus, |id| self.role_focusable(id, boxed))
            .unwrap_or_else(|| self.focus_stop(id, boxed))
    }

    pub(super) fn watch_focus(&mut self, id: Option<ViewId>) {
        let (shown, k) = (self.alert_roots(), self.host.kernel());
        let stop = id.filter(|_| !shown.is_empty()).and_then(|at| {
            std::iter::successors(k.node(at), |n| n.parent.and_then(|p| k.node(p)))
                .find_map(|n| shown.contains(&n.id).then_some(n.id))
        });
        let remote = self.remote();
        self.host
            .runner_mut()
            .kernel_mut()
            .watch_focus(id, remote, stop);
    }

    pub(super) fn sync_autofocus(&mut self) {
        let ids = self.autofocus_processed.iter().copied();
        self.host.runner_mut().kernel_mut().sync_autofocus(ids);
    }

    pub(super) fn is_host_command(c: &exact_runner::Command) -> bool {
        !matches!(c.name.as_str(), "preventDefault" | "stopPropagation")
    }

    pub(super) fn queue_commit_commands(&mut self, commands: Vec<exact_runner::Command>) {
        if commands.is_empty() {
            return;
        }
        for c in commands.iter().filter(|c| Self::is_host_command(c)) {
            if let Some(rec) = self.focus_state.record_batches.as_mut() {
                push_unique(rec, c.batch);
            }
            if let Some(p) = self.focus_state.pending.as_mut().filter(|p| p.open_scope) {
                push_unique(&mut p.batches, c.batch);
            }
        }
        self.commands.extend(commands);
        self.executor.notify();
    }

    fn recover_role_target(&mut self, recovery: &exact_kernel::RoleRecovery) -> Option<ViewId> {
        let probed = self
            .display
            .attached()
            .then(|| self.geometry_probe(&self.stage_shows(), false));
        if probed.is_none() {
            self.boxes();
        }
        let (boxes, inline) = probed.as_ref().map_or(
            (self.boxes.as_slice(), &self.brush.inline_text),
            |(b, i)| (b.as_slice(), i),
        );
        let shown = self.alert_roots();
        self.host.kernel().role_recover_in(recovery, &shown, |id| {
            self.focus_refusal(id).is_none()
                && self.focusable(id)
                && self.has_box_in(id, boxes, inline)
        })
    }

    /// Resolve `pending` immediately when unblocked, else retain it (LLP 1166.000 D6).
    pub(super) fn schedule_or_recover(&mut self, mut pending: PendingRecovery) -> Option<String> {
        if self.focus.is_some()
            || self.focus_state.moves != pending.moves
            || self.host.flights.focus.is_some()
            || self.menu.is_some()
            || pending.recovery.order.is_empty()
        {
            return None;
        }
        pending.next_turn |= self.focus_state.recovery_depth >= MAX_RECOVERY_DEPTH;
        let has_cmd = self
            .commands
            .iter()
            .any(|c| pending.batches.contains(&c.batch) && Self::is_host_command(c));
        let blocked = self.focus_state.defer_recovery > 0 || self.focus_state.draining_commands > 0;
        if pending.next_turn || blocked || has_cmd || self.has_pending_top_events() {
            self.focus_state.pending = Some(pending);
            if !blocked {
                self.executor.notify();
            }
            return None;
        }
        let next = self.recover_role_target(&pending.recovery)?;
        debug_assert!(self.focus.is_none());
        self.focus_state.recovery_depth += 1;
        self.host.acts.sync_dispatch += 1;
        let service = if self.focus_state.servicing > 0 {
            events::FocusService::Sync
        } else {
            events::FocusService::After
        };
        let (_, error) =
            self.move_focus_serviced(Some(next), self.host.now(), service, None, true, false);
        self.host.acts.sync_dispatch -= 1;
        self.focus_state.recovery_depth -= 1;
        error
    }

    pub(super) fn end_record_batches(&mut self, prev: Option<Vec<u64>>, merge: bool) -> Vec<u64> {
        let mut batches = self.focus_state.record_batches.take().unwrap_or_default();
        if let Some(mut outer) = prev {
            if merge {
                for &b in &outer {
                    push_unique(&mut batches, b);
                }
            }
            for &b in &batches {
                push_unique(&mut outer, b);
            }
            self.focus_state.record_batches = Some(outer);
        }
        batches
    }

    /// Defer role-group recovery across a handler's bubbling walk and default action.
    pub(crate) fn defer_role_recovery<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        debug_assert!(self.focus_state.defer_recovery < u8::MAX);
        let outer = (self.focus_state.defer_recovery == 0)
            .then(|| self.focus_state.record_batches.replace(Vec::new()));
        self.focus_state.defer_recovery += 1;
        let out = f(self);
        self.focus_state.defer_recovery -= 1;
        if let Some(prev) = outer {
            self.end_record_batches(prev, false);
            if let Some(p) = self.focus_state.pending.as_mut() {
                p.open_scope = false;
            }
            if let Some(error) = self
                .flush_pending_recovery()
                .1
                .or(self.drain_dispatch_focus_yield())
            {
                self.host.log(error);
            }
        }
        out
    }

    pub(super) fn with_open_scope(&mut self, batch: Option<u64>, f: impl FnOnce(&mut Self)) {
        let prev = self
            .focus_state
            .pending
            .as_mut()
            .filter(|p| batch.is_none_or(|b| p.batches.contains(&b)))
            .map(|p| std::mem::replace(&mut p.open_scope, true));
        f(self);
        if let (Some(was), Some(p)) = (prev, self.focus_state.pending.as_mut()) {
            p.open_scope = was;
        }
    }

    /// Element-focus commands in the removing commit, bare `blur()`, and `blur(removed_id)`
    /// cancel pending recovery even if refused or finding focus already empty.
    pub(super) fn cancel_recovery_for_command(&mut self, c: &exact_runner::Command) {
        let Some(p) = self.focus_state.pending.as_ref() else {
            return;
        };
        let cancel = match c.name.as_str() {
            "blur" => {
                let target = c.args.first().and_then(exact_plan::Value::as_str);
                target.is_none()
                    || c.batch == p.batch
                    || (p.batches.contains(&c.batch) && p.removed_id.as_deref() == target)
            }
            "focus" | "selectText" => !c.args.is_empty() && p.batches.contains(&c.batch),
            _ => false,
        };
        if cancel {
            self.focus_state.pending = None;
        }
    }

    pub(super) fn flush_recovery_before_batch(
        &mut self,
        batch: u64,
        rest: &[exact_runner::Command],
    ) -> bool {
        let ready = self.focus_state.pending.as_ref().is_some_and(|p| {
            batch > p.batch
                && !p.batches.contains(&batch)
                && !rest
                    .iter()
                    .any(|c| p.batches.contains(&c.batch) && Self::is_host_command(c))
        });
        if !ready {
            return false;
        }
        debug_assert!(self.focus_state.draining_commands > 0);
        self.with_open_scope(None, |p| p.not_the_persons(Self::dispatch_toggles));
        self.focus_state.draining_commands -= 1;
        let (did, error) = self.flush_pending_recovery();
        if let Some(error) = error {
            self.host.log(error);
        }
        self.focus_state.draining_commands += 1;
        did
    }

    pub(crate) fn flush_pending_recovery(&mut self) -> (bool, Option<String>) {
        let Some(pending) = self.focus_state.pending.take() else {
            return (false, None);
        };
        let before = self.focus;
        let error = self.schedule_or_recover(pending);
        (self.focus != before, error)
    }
}

#[cfg(test)]
#[path = "tabs_tests.rs"]
mod tabs_tests;

#[cfg(test)]
#[path = "role_radio_tests.rs"]
mod role_radio_tests;

#[cfg(test)]
#[path = "role_menu_tests.rs"]
mod role_menu_tests;

#[cfg(test)]
#[path = "role_recovery_tests.rs"]
mod role_recovery_tests;

#[cfg(test)]
#[path = "role_recovery_edge_tests.rs"]
mod role_recovery_edge_tests;

#[cfg(test)]
#[path = "role_recovery_clock_tests.rs"]
mod role_recovery_clock_tests;

impl<D: DataSource> Presenter<D> {
    pub(super) fn has_pending_top_events(&self) -> bool {
        let (k, r) = (self.host.kernel(), self.host.runner());
        self.top.closes.iter().any(|&key| {
            k.node_by_key(key)
                .is_some_and(|n| r.handlers_of(n.id).contains(&exact_plan::EventKind::Close))
        }) || self.top.toggles.iter().any(|&(key, _, _)| {
            k.node_by_key(key).is_some_and(|n| {
                n.props.str(exact_kernel::PropId::Popover).is_some()
                    && r.handlers_of(n.id).contains(&exact_plan::EventKind::Toggle)
            })
        })
    }
}
