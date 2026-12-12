//! An input that arrives while work is due before it (the timers RFC, D2):
//! that work runs first, then the input, at its arrival. A change action
//! yields for the host to apply its receipt (`needs_apply`), so an input
//! that arrives behind one waits here, held, until an advance has run what
//! was due by its arrival; [`Runner::timer_due_ms`] counts it, so a
//! wall-clock host advances again at once.
use super::super::{
    Advanced, CommitReceipt, DataSource, Event, InputCommit, NativeNavigation, Runner, RunnerError,
    Timed, ViewId, TIMER_FIRE_LIMIT,
};
use super::FocusMark;

/// An input waiting on the work due by its arrival.
pub(super) struct Held {
    input: Input,
    at: f64,
    seq: u64,
}

enum Input {
    Event(ViewId, Event, Option<Box<dyn FnOnce(InputCommit) + Send>>),
    /// A person's act ended (`Event::ActEnd`), in order behind the act's own events. It
    /// commits nothing, which its receipt callback is told ([`InputCommit::Refused`]) when it
    /// runs.
    Complete(Option<Box<dyn FnOnce(InputCommit) + Send>>),
    Navigation(NativeNavigation),
    ReorderTarget(exact_kernel::NodeKey, bool),
}

impl<D: DataSource> Runner<D> {
    /// [`Runner::dispatch_at`]'s input, held until the work due by `now_ms`
    /// has run.
    pub(super) fn hold_event(&mut self, view: ViewId, event: Event, now_ms: f64) -> Advanced {
        self.hold_input(Input::of(view, event, None), now_ms)
    }

    /// Dispatch as [`Runner::dispatch_at`], telling `committed` that the runner refused
    /// the event on arrival (at NaN, [`InputCommit::Refused`]) or what its own dispatch
    /// committed ([`InputCommit`]): work that falls due first, other input the
    /// call runs, and timer or later host errors are not its. A deferred event owns the
    /// callback until it is dispatched, in a later advance or dispatch, which reports it
    /// whether a handler runs or not; dropping the runner drops it without calling it.
    /// Hosts can keep imported resources here until the event publishes them.
    pub fn dispatch_at_with_receipt(
        &mut self,
        view: ViewId,
        event: Event,
        now_ms: f64,
        committed: impl FnOnce(InputCommit) + Send + 'static,
    ) -> Advanced {
        self.hold_input(Input::of(view, event, Some(Box::new(committed))), now_ms)
    }

    /// [`Runner::host_navigation_at`]'s input, likewise.
    pub(super) fn hold_navigation(&mut self, input: NativeNavigation, now_ms: f64) -> Advanced {
        self.hold_input(Input::Navigation(input), now_ms)
    }

    /// Whether the last arriving `contextmenu` or `cancel` dispatch prevented its default, which
    /// the host decides once that dispatch has run (LLP 1021 §4, §5.1): `None` if it was queued
    /// behind due work, refused, or another event arrived. Consumed once by the host batch.
    pub fn take_arrival_prevented(&self) -> Option<bool> {
        self.clock.arrival_prevented.take()
    }

    fn next_held_seq(&mut self) -> u64 {
        self.clock.next_held_seq = self.clock.next_held_seq.wrapping_add(1);
        self.clock.next_held_seq
    }

    fn hold_input(&mut self, input: Input, at: f64) -> Advanced {
        // Refuse an input at NaN: no cutoff ever passes it, so held it and every
        // input behind it would wait for ever. A time past the clock's bound is
        // held as any other: a cutoff at or past it passes it, and it runs once
        // its due work is refused with a clock error, at the time the clock then
        // gives: where it stopped, or a live clock's fresh sample.
        // Due work that stops first, at a change action's yield, leaves it at the
        // queue's front until a later cutoff passes it again.
        self.clock.arrival_prevented.set(None);
        if at.is_nan() {
            if let Input::Event(_, _, Some(committed)) | Input::Complete(Some(committed)) = input {
                committed(InputCommit::Refused);
            }
            return Advanced {
                receipts: Vec::new(),
                now_ms: self.now_ms,
                error: Some(RunnerError::NonFiniteClock),
                stopped_on_request: false,
                needs_apply: false,
            };
        }
        let seq = self.next_held_seq();
        self.clock.held.push_back(Held { input, at, seq });
        let mut a = self.run_held(self.seek_cutoff(at), false, true, Some(seq), false);
        a.now_ms = self.now_ms;
        a
    }

    /// Target handlers run after the gesture operation publishes its preview.
    pub(in crate::runner) fn queue_reorder_target(
        &mut self,
        list: exact_kernel::NodeKey,
        on: bool,
    ) {
        let Some(node) = self.kernel.node_by_key(list) else {
            return;
        };
        if self
            .handlers_of(node.id)
            .contains(&exact_plan::EventKind::Reordertargetchange)
        {
            let seq = self.next_held_seq();
            self.clock.held.push_back(Held {
                input: Input::ReorderTarget(list, on),
                at: self.now_ms,
                seq,
            });
        }
    }

    /// When the first held input arrived.
    pub(in crate::runner) fn held_input_due(&self) -> Option<f64> {
        self.clock.held.front().map(|h| h.at)
    }

    pub(in crate::runner) fn focus_yield_mark(&self) -> FocusMark {
        FocusMark {
            removed: self.kernel.has_removed_focus(),
            autofocus: self.kernel.has_autofocus_yield(),
            fragment: self.kernel.watching_focus() && self.fragment_ready(),
            commands: self.commands.len(),
        }
    }

    pub(in crate::runner) fn focus_yield(&self, mark: FocusMark) -> bool {
        (!mark.removed && self.kernel.has_removed_focus())
            || (!mark.autofocus && self.kernel.has_autofocus_yield())
            || (self.kernel.watching_focus()
                && ((!mark.fragment && self.fragment_ready())
                    || self.commands[mark.commands..]
                        .iter()
                        .any(crate::Command::affects_focus)))
    }

    /// Share one timer-firing allowance across focus-yielding resumptions (`true` = owner).
    pub fn enter_fire_budget(&mut self) -> bool {
        let owned = self.clock.fire_budget.is_none();
        if owned {
            self.clock.fire_budget = Some(TIMER_FIRE_LIMIT);
        }
        owned
    }
    /// End the timer-firing allowance established by the enclosing host operation.
    pub fn clear_fire_budget(&mut self) {
        self.clock.fire_budget = None;
    }
    pub(in crate::runner) fn allow_fire(&mut self, local_fires: usize) -> bool {
        if local_fires >= TIMER_FIRE_LIMIT {
            return false;
        }
        let Some(remaining) = &mut self.clock.fire_budget else {
            return true;
        };
        if *remaining == 0 {
            return false;
        }
        *remaining -= 1;
        true
    }

    pub(in crate::runner) fn fire_limit(&self, receipts: Vec<Timed>) -> Advanced {
        Advanced::stopped(
            receipts,
            self.now_ms,
            Some(RunnerError::TimerFireLimit {
                limit: TIMER_FIRE_LIMIT,
            }),
        )
    }

    /// The held inputs that arrived by `cutoff`, in order, each after the
    /// work due by its arrival. A refusal of that work rides along and the
    /// work after it goes on, so the input still runs, at its arrival; a
    /// change action's yield or a stop on a request leaves it held, for the
    /// host to apply the receipts, or land the reply, and advance again.
    pub(super) fn run_held(
        &mut self,
        cutoff: f64,
        until_request: bool,
        timers: bool,
        arriving: Option<u64>,
        had_receipts: bool,
    ) -> Advanced {
        let mut a = Advanced {
            receipts: Vec::new(),
            now_ms: self.now_ms,
            error: None,
            stopped_on_request: false,
            needs_apply: false,
        };
        let mut next_refused = false;
        let mark = self.focus_yield_mark();
        'held: while let Some(at) = self.held_input_due().filter(|at| *at <= cutoff) {
            if self.focus_yield(mark) {
                a.needs_apply = true;
                break 'held;
            }
            let due = self.seek_cutoff(at);
            for _ in 0..TIMER_FIRE_LIMIT {
                self.queues.stopped_on_next = false;
                let step = self.advance_due(
                    due,
                    until_request,
                    timers,
                    false,
                    had_receipts || !a.receipts.is_empty(),
                );
                a.receipts.extend(step.receipts);
                let stops = step.error.is_none()
                    || self.poisoned
                    || matches!(step.error, Some(RunnerError::TimerFireLimit { .. }))
                    || a.receipts.len() >= TIMER_FIRE_LIMIT;
                if let Some(error) = step.error {
                    if a.error.is_none() {
                        next_refused = self.queues.stopped_on_next;
                    }
                    a.error.get_or_insert(error);
                }
                if step.needs_apply || step.stopped_on_request {
                    a.needs_apply = step.needs_apply;
                    a.stopped_on_request = step.stopped_on_request;
                    break 'held;
                }
                if stops {
                    break;
                }
                // The receipts so far are applied before a change action
                // runs, as within one advance.
                if (had_receipts || !a.receipts.is_empty()) && self.change_due_by(due) {
                    a.needs_apply = true;
                    break 'held;
                }
            }
            let held = self.clock.held.pop_front().expect("a held input");
            // The input's own action, even when a wake's expiry reached here
            // from inside due work (`RouterChange::due`)
            let due = std::mem::replace(&mut self.clock.due, false);
            let ran: Result<Option<CommitReceipt>, RunnerError> = match held.input {
                Input::Event(view, event, committed) => {
                    let answers = Some(held.seq) == arriving
                        && matches!(
                            event.bare(),
                            Event::Contextmenu | Event::ContextmenuAt(_) | Event::Cancel
                        );
                    let start = self.commands.len();
                    // Clear what earlier commits opened so the event is told only of its own
                    self.take_router_opened();
                    let result = self.dispatch(view, event);
                    let opened = self.take_router_opened();
                    if answers {
                        let prevented = if result.is_ok() {
                            debug_assert!(start <= self.commands.len());
                            self.commands[start..]
                                .iter()
                                .any(|c| c.name == "preventDefault")
                        } else {
                            false
                        };
                        self.clock.arrival_prevented.set(Some(prevented));
                    }
                    if let Some(committed) = committed {
                        committed(match result {
                            Ok(_) => InputCommit::Committed { opened },
                            Err(_) => InputCommit::Refused,
                        });
                    }
                    result.map(Some)
                }
                Input::Complete(committed) => {
                    self.renew_geometry();
                    if let Some(committed) = committed {
                        committed(InputCommit::Refused);
                    }
                    Ok(None)
                }
                Input::Navigation(NativeNavigation::Forward(root)) => self.host_forward(root),
                Input::Navigation(NativeNavigation::Back {
                    root,
                    from,
                    to,
                    acted,
                }) => self.host_back_navigate(root, from, to, acted),
                Input::Navigation(NativeNavigation::BackToFirstTab { root, from }) => {
                    self.host_tab_back(root, from)
                }
                Input::ReorderTarget(list, on) => {
                    let view = self.kernel.node_by_key(list).map(|n| n.id);
                    view.map(|id| self.dispatch(id, Event::ReorderTargetChange(on)))
                        .transpose()
                }
            };
            self.clock.due = due;
            match ran {
                Ok(receipt) => a.receipts.extend(receipt.map(|receipt| Timed {
                    at_ms: at.max(self.now_ms),
                    receipt,
                })),
                Err(e) => {
                    a.error = Some(e);
                    next_refused = false;
                }
            }
        }
        self.queues.stopped_on_next = next_refused;
        a.now_ms = self.now_ms;
        a
    }
}

impl Input {
    /// A host's event, or the end of a person's act, marked or not, which commits nothing.
    fn of(
        view: ViewId,
        event: Event,
        committed: Option<Box<dyn FnOnce(InputCommit) + Send>>,
    ) -> Input {
        match event.bare() {
            Event::ActEnd => Input::Complete(committed),
            _ => Input::Event(view, event, committed),
        }
    }
}

#[cfg(test)]
#[path = "held_input_tests.rs"]
mod held_input_tests;

#[cfg(test)]
#[path = "input_commit_tests.rs"]
mod input_commit_tests;
