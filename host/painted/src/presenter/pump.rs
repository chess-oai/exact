//! The executor's replies into the runner, each a commit (LLP 1016 D2).
use super::*;
use crate::executor::pump::Pump;
use std::time::Instant;

#[cfg(all(test, unix))]
#[path = "abort_tests.rs"]
mod abort_tests;

#[cfg(test)]
#[path = "held_work_tests.rs"]
pub(in crate::presenter) mod held_work_tests;

impl<D: DataSource> Presenter<D> {
    /// The executor's replies into the runner (LLP 1016 D2), each a
    /// commit: the display loop calls this when the executor's fd is
    /// readable, the agent when it waits. A source may also wake it to
    /// release held work without a reply.
    pub fn pump(&mut self, now_ms: f64) -> Option<String> {
        self.pump_with_clock(now_ms, true, Instant::now)
    }

    /// Acknowledge the executor's wake and drain replies while leaving data
    /// activation to the host's later first-pixel probe.
    pub fn pump_without_activation(&mut self, now_ms: f64) -> Option<String> {
        self.pump_with_clock(now_ms, false, Instant::now)
    }

    fn pump_with_clock(
        &mut self,
        now_ms: f64,
        retry_activation: bool,
        clock: impl Fn() -> Instant,
    ) -> Option<String> {
        // Completion during the readiness probe must keep its wake, even
        // when there is no request reply to deliver.
        self.agent_reader_turn();
        self.poll_surfaces();
        let _pump = self.executor.pump_scope();
        self.host.runner_mut().take_fault_logs();
        if retry_activation {
            if self.unshown {
                self.activate_unshown();
            } else if self.painted && self.data_activating() {
                self.first_pixel();
            }
        }
        let performance_error = self.poll_canvas_performance();
        let region_error = self.poll_content_region().or(performance_error);
        self.finish_portal_picks();
        self.finish_url_opens();
        self.finish_file_imports();
        self.finish_file_exports();
        // Waiting admission can refuse without a completion to commit (LLP 1162 D1).
        if !self.host.has_ordered_request_refusals() {
            for (ticket, reason) in self.executor.resume_ordered() {
                self.host.refuse_request(ticket, reason, true);
                self.executor.notify();
            }
        }
        let region_error = region_error.or(self.dispatch_authored_scroll());
        // An abort a source heard off this thread (a worker's let-go).
        self.host.runner_mut().collect_aborts();
        if let Some(p) = self.focus_state.pending.as_mut() {
            p.next_turn = false;
        }
        let mut pump = Pump::new(clock);
        let mut first = if self.host.has_announced() || self.host.runner().has_deferred_replies() {
            None
        } else {
            let (ex, turn) = (&self.executor, &mut self.refusal_turn);
            pump.ready(
                self.host.runner_mut(),
                turn,
                || ex.ordered_idle(),
                || ex.drain(),
            )
        };
        if first.is_none()
            && !self.host.has_announced()
            && !self.host.runner().has_deferred_replies()
        {
            // A cancel with no answer to give (its request was retired) still goes.
            let aborted = self.host.runner_mut().take_explicit_aborts();
            self.executor.cancel(&aborted);
            self.release_held_work();
            let refined = self.refine_collections();
            let (_, recovery_error) = self.flush_pending_recovery();
            self.settle_wheel_snaps();
            self.settle_wheel_zooms();
            return region_error
                .or(refined)
                .or(recovery_error)
                .or(self.refresh_transform_geometry())
                .or(self.deliver_scroll_ends());
        }
        let e = self.fulfill_loop(
            now_ms,
            true,
            exact_runner::TIMER_FIRE_LIMIT,
            |r, ex, turn| {
                first
                    .take()
                    .or_else(|| pump.ready(r, turn, || ex.ordered_idle(), || ex.drain()))
            },
        );
        let (_, recovery_error) = self.flush_pending_recovery();
        self.settle_wheel_snaps();
        self.settle_wheel_zooms();
        region_error
            .or(e)
            .or(recovery_error)
            .or(self.deliver_scroll_ends())
    }

    fn fulfill_loop(
        &mut self,
        now_ms: f64,
        notify: bool,
        bound: usize,
        mut next: impl FnMut(
            &mut exact_runner::Runner<D>,
            &crate::executor::Executor,
            &mut bool,
        ) -> Option<crate::executor::pump::Completion>,
    ) -> Option<String> {
        let mut error = None;
        for _ in 0..=bound {
            let (ex, turn) = (&self.executor, &mut self.refusal_turn);
            let step = self.host.fulfill_ready(|r| next(r, ex, turn), now_ms, true);
            let focus_step = self.host.has_focus_yield();
            error = error.or(step);
            if notify
                && (self.host.has_request_refusals(self.executor.ordered_idle())
                    || self.host.runner().has_deferred_replies())
            {
                self.executor.notify();
            }
            error = error.or(self.after_commit());
            if focus_step || self.focus_state.pending.is_some() {
                self.finish_removed_commit();
            }
            if !focus_step || error.is_some() || self.host.runner().is_poisoned() {
                return error;
            }
        }
        Some(format!("focus service exceeded {bound} reply turns"))
    }

    pub(crate) fn fulfill_outcomes(
        &mut self,
        outcomes: Vec<crate::executor::pump::Completion>,
        now_ms: f64,
    ) -> Option<String> {
        if outcomes.is_empty()
            && !self.host.has_announced()
            && !self.host.runner().has_deferred_replies()
        {
            return None;
        }
        let bound = outcomes
            .len()
            .saturating_add(exact_runner::TIMER_FIRE_LIMIT);
        let mut outcomes = outcomes.into_iter();
        self.fulfill_loop(now_ms, false, bound, |_, _, _| outcomes.next())
    }

    pub(super) fn release_held_work(&mut self) {
        for (token, dispatch) in self.host.release_work() {
            if let Some(r) = self.parked.remove(&token) {
                self.run_dispatch(r, dispatch);
            }
        }
        // A request the runner let go (newer arguments, a refresh, a target
        // answered now) is never released; one it keeps for its effects is.
        let runner = self.host.runner();
        self.parked.retain(|_, r| runner.holds(r.ticket));
    }
}

#[cfg(test)]
#[path = "pump_tests.rs"]
mod tests;
