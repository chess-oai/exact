//! The agent's clock (LLP 1012 `clock`): the runner's timers and the
//! motion engine's seek, moved to one instant; and the display's live clock
//! while it owns time (the timers RFC, D1), given to every host booted.
use super::*;

/// A live clock: milliseconds since the loop's start, the domain of the
/// times the loop passes the host.
pub type Wall = std::rc::Rc<dyn Fn() -> f64>;

/// The presenter's live clock and optional arrival-time anchor for buffered
/// wheel gestures (`snap.rs`, `zoom.rs`).
#[derive(Default)]
pub(super) struct LiveClock {
    wall: Option<Wall>,
    wheel_time: Option<f64>,
    hit_time_s: Option<f64>,
}

impl LiveClock {
    pub(super) fn is_some(&self) -> bool {
        self.wall.is_some()
    }
    pub(super) fn is_none(&self) -> bool {
        self.wall.is_none()
    }
    pub(super) fn as_ref(&self) -> Option<&Wall> {
        self.wall.as_ref()
    }
    pub(super) fn wheel_time(&self) -> Option<f64> {
        self.wheel_time
    }
    pub(super) fn hit_time_s(&self) -> Option<f64> {
        self.hit_time_s
    }
}

/// The live clock of a loop that started at `started`.
pub fn wall_since(started: std::time::Instant) -> Wall {
    std::rc::Rc::new(move || started.elapsed().as_secs_f64() * 1000.0)
}

impl<D: DataSource> Presenter<D> {
    /// A motion frame.
    pub fn tick(&mut self, now_ms: f64) {
        self.tick_turn(now_ms, true);
    }

    /// A motion step on a turn that is a display frame or not (the Canvas
    /// reader ticks on input turns too): a drag's `dragover` goes out at a
    /// display frame only (LLP 1094.000 D18).
    fn tick_turn(&mut self, now_ms: f64, display: bool) {
        let animating = self.arrange.is_some()
            || self.group.is_some()
            || self.focus.is_some()
            || self.brush.moving()
            || self.bars_ripple_moving()
            || self.surface_ripple_moving()
            || self.stage_moving();
        let pass_before = self.host.kernel().layout_stamp().2;
        let height_before = self.host.height_owner();
        let vis_before = self.host.visibility_generation;
        let (layout, paint) = self.host.tick_effects(now_ms);
        if self.host.visibility_generation != vis_before {
            if let Some(error) = self.blur_disabled_now() {
                self.host.log(error);
            }
        }
        if layout {
            self.note_motion_layout(pass_before, self.host.height_owner().or(height_before));
        }
        self.release_overdue();
        if layout {
            self.hatches.stale = true;
            self.dirty = true;
            self.clamp_scroll();
            self.queue_collections();
            if let Some(error) = self.refresh_transform_geometry() {
                self.host.log(error);
            }
        } else if paint {
            self.sync_scroll_state();
        }
        self.tick_arrange(self.host.now());
        self.tick_drag_edge(self.host.now(), display);
        // Motion moved what a drag may be over, its layout or its transforms: it is found again once the picture
        // shows it
        if layout || paint || animating {
            self.drag_moved();
        }
        self.tick_field_drag(self.host.now());
        self.settle_wheel_snaps();
        self.settle_wheel_zooms();
        self.step_glides(now_ms);
        self.step_zooms(now_ms);
        self.settle_stage_shift(self.host.now());
        if let Some(error) = self.deliver_scroll_ends() {
            self.host.log(error);
        }
        self.dirty |= paint || animating || (display && self.host.canvas_wants_frame());
        if let Some(error) = self.focus_landed() {
            self.host.log(error);
        }
        if !self.dirty
            && self
                .lowered_svg_hover_due_ms()
                .is_some_and(|due| due <= self.live_time().unwrap_or_else(|| self.host.now()))
        {
            self.follow_pointer();
        }
    }

    /// Android's painted loop: defer an ordinary timer behind a waiting paint,
    /// but bring a due motion sample's clock forward before testing frame demand.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn android_clock(
        &mut self,
        now: f64,
        vsync: bool,
        last_tick: &mut f64,
        frame_ms: f64,
    ) -> (bool, Option<String>) {
        let motion = self.host.motion_due_ms().is_some_and(|due| due <= now);
        if vsync && self.wants_frames() {
            *last_tick = now;
            (false, self.animation_frame(now))
        } else if self.wake_due_ms().is_some_and(|due| due <= now)
            && (motion || now - *last_tick >= frame_ms * 0.5)
        {
            *last_tick = now;
            if vsync && self.dirty() && !motion {
                (true, None)
            } else {
                (false, self.advance(now))
            }
        } else {
            (false, None)
        }
    }

    /// The Canvas reader's turn. Only a display callback delivers frame tasks.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn reader_clock(&mut self, now: f64, live: bool, vsync: bool) -> Option<String> {
        let date_error = if self.timers_hidden && live {
            self.follow_local_offset()
        } else {
            None
        };
        let due = if self.timers_hidden {
            self.background_due_ms()
        } else {
            self.wake_due_ms()
        };
        let error = if live && vsync && !self.timers_hidden && self.wants_frames() {
            self.animation_frame(now)
        } else if live && due.is_some_and(|due| due <= now) {
            self.advance(now)
        } else {
            None
        };
        if !self.timers_hidden && self.needs_animation_frame() {
            self.tick_turn(now, vsync);
        }
        self.release_overdue();
        // Asked on every turn: a replaced reader ends flights with no tick after.
        if let Some(error) = self.focus_landed() {
            self.host.log(error);
        }
        date_error.or(error)
    }

    /// No paint, motion sample or virtual display frame can wake a stopped reader.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn background_due_ms(&self) -> Option<f64> {
        self.host
            .timer_due_ms()
            .into_iter()
            .chain(self.module_due())
            .chain(self.host.runner().waits().next_check())
            .chain(self.idle_timer_retry.then_some(self.host.now()))
            .reduce(f64::min)
    }

    /// The runner's clock (timers), from the presenter's loop.
    pub fn advance(&mut self, now_ms: f64) -> Option<String> {
        self.advance_yielding(now_ms).0
    }

    fn focus_blocked(&self) -> bool {
        let s = &self.focus_state;
        s.servicing > 0
            || s.defer_recovery > 0
            || s.draining_commands > 0
            || self.host.acts.sync_dispatch > 0
    }

    fn step_budgeted<R>(&mut self, mut step: impl FnMut(&mut Self) -> Option<R>) -> Option<R> {
        let owned = self.host.runner_mut().enter_fire_budget();
        let mut out = None;
        // A change task can yield before its firing as well as after it.
        for _ in 0..=2 * exact_runner::TIMER_FIRE_LIMIT {
            if let Some(done) = step(self) {
                out = Some(done);
                break;
            }
        }
        if owned {
            self.host.runner_mut().clear_fire_budget();
        }
        out
    }

    fn fire_limit_error() -> String {
        let limit = exact_runner::TIMER_FIRE_LIMIT;
        format!("{:?}", exact_runner::RunnerError::TimerFireLimit { limit })
    }

    fn resume_focus_steps(
        &mut self,
        mut step: impl FnMut(&mut Self) -> (Option<String>, bool, bool),
    ) -> (Option<String>, bool) {
        self.step_budgeted(|p| {
            let (error, yielded, focus) = step(p);
            (!yielded || !focus || error.is_some() || p.host.runner().is_poisoned())
                .then_some((error, yielded))
        })
        .unwrap_or_else(|| (Some(Self::fire_limit_error()), true))
    }

    fn finish_advanced(
        &mut self,
        advanced: exact_runner::Advanced,
        extra_dirty: bool,
        release_overdue: bool,
    ) -> (Option<String>, bool, bool) {
        let (needs_apply, focus_yield) = (advanced.needs_apply, self.host.has_focus_yield());
        let committed = !advanced.receipts.is_empty() || advanced.error.is_some();
        let (e, paint) = self.host.advanced(advanced);
        self.dirty |= paint || extra_dirty;
        let released = release_overdue && self.release_overdue();
        let idle = self.host.acts.settling
            && !committed
            && !paint
            && !extra_dirty
            && !released
            && !focus_yield
            && self.focus_state.pending.is_none()
            && !self.owes_before_input();
        let after = if idle {
            // A sequence's own wake queues sounds with no commit.
            self.host.drain_outputs();
            None
        } else {
            self.finish_commit()
        };
        if focus_yield || self.focus_state.pending.is_some() {
            self.finish_removed_commit();
        }
        (e.or(after), needs_apply, focus_yield)
    }

    /// Whether a commit's finish has something to do that the next input can observe, though no
    /// commit landed: hand out the runner's work, ask again what waits parked, report a list's
    /// rest, deliver what came into view, move the focus, or step a drag.
    fn owes_before_input(&mut self) -> bool {
        self.host.runner().has_host_work()
            || !self.parked.is_empty()
            || self.collection.pending() && !self.collection.hold
            || !self.host.runner_mut().intersect_due().is_empty()
            || self.host.flights.landed
            || self.autofocus_waits()
            || self
                .focus
                .is_some_and(|id| self.focus_fixup(id) || self.in_hidden_mover(id))
            || (self.group.is_some() || self.arrange.is_some())
            || self.drag_over_window()
    }

    fn finish_advance_tail(&mut self) -> Option<String> {
        let held = self.release_held_tap(false);
        self.settle_wheel_snaps();
        self.settle_wheel_zooms();
        held.or(self.deliver_scroll_ends())
    }

    /// Run overdue timers and pending recovery before an input inspects focus or dispatches.
    pub(crate) fn advance_overdue(&mut self, now_ms: f64) {
        if self.focus_blocked() || !now_ms.is_finite() {
            return;
        }
        let cutoff = now_ms.max(self.host.now());
        let done = self.step_budgeted(|p| {
            if !p.host.runner().timer_due_ms().is_some_and(|d| d <= cutoff) {
                return Some(());
            }
            let (error, yielded) = p.not_the_persons(|p| p.advance_yielding(cutoff));
            let failed = error.is_some();
            if let Some(error) = error {
                p.host.log(error);
            }
            if yielded && !p.commands.is_empty() {
                p.not_the_persons(Self::finish_removed_commit);
            }
            (!yielded || failed || p.host.runner().is_poisoned()).then_some(())
        });
        if done.is_none() {
            self.host.log(Self::fire_limit_error());
        }
    }

    /// Drain overdue work up to `now_ms` before a dialog's `cancel` action, even under
    /// `defer_recovery`, advancing the cutoff as a live clock moves so `Event::Cancel` runs
    /// directly rather than being held behind a due `change()` task.
    pub(super) fn drain_due_for_cancel(&mut self, now_ms: f64) -> f64 {
        let mut cutoff = now_ms.max(self.host.now());
        if !cutoff.is_finite() {
            return cutoff;
        }
        let done = self.step_budgeted(|p| {
            let before = cutoff;
            if !p.host.runner().timer_due_ms().is_some_and(|d| d <= cutoff) {
                return Some(());
            }
            let (error, yielded) = p.not_the_persons(|p| p.advance_yielding(cutoff));
            let failed = error.is_some();
            if let Some(error) = error {
                p.host.log(error);
            }
            cutoff = cutoff.max(p.host.now());
            let more = yielded
                || (cutoff > before && p.host.runner().timer_due_ms().is_some_and(|d| d <= cutoff));
            (!more || failed || p.host.runner().is_poisoned()).then_some(())
        });
        if done.is_none() {
            self.host.log(Self::fire_limit_error());
        }
        cutoff
    }

    /// A key's target is the focus left by the preceding input and any due timers.
    pub(super) fn advance_before_key(&mut self, now_ms: f64) {
        if !self.focus_blocked()
            && (self.focus_state.pending.is_some()
                || self
                    .commands
                    .iter()
                    .any(exact_runner::Command::affects_focus))
        {
            self.finish_removed_commit();
        }
        self.advance_overdue(now_ms);
    }

    pub(super) fn drain_dispatch_focus_yield(&mut self) -> Option<String> {
        if !self.host.acts.dispatch_focus_yield || self.focus_blocked() {
            return None;
        }
        self.host.acts.dispatch_focus_yield = false;
        self.not_the_persons(Self::finish_removed_commit);
        if self.host.runner().is_poisoned() {
            return None;
        }
        let now_ms = self.host.now();
        let (error, _) = self.not_the_persons(|p| p.advance_yielding(now_ms));
        self.sync_accent_seed();
        error
    }

    pub(super) fn finish_removed_commit(&mut self) {
        let s = &self.focus_state;
        let blocked = s.servicing > 0
            || s.defer_recovery > 0
            || s.draining_commands > 0
            || s.pending.as_ref().is_some_and(|p| p.next_turn);
        if !blocked && (!self.commands.is_empty() || s.pending.is_some()) {
            self.host.acts.sync_dispatch += 1;
            self.run_commands_now();
            self.host.acts.sync_dispatch -= 1;
        }
    }

    fn has_wait_timers(&self) -> bool {
        self.live_clock.is_some() && self.host.runner().plan().timers.iter().any(|r| r.wait != 0)
    }

    /// [`Self::advance`], and whether the runner yielded with work still due by `now_ms`.
    pub(super) fn advance_yielding(&mut self, now_ms: f64) -> (Option<String>, bool) {
        let (error, yielded) = self.resume_focus_steps(|p| {
            let a = p.host.runner_mut().advance_timed(now_ms);
            p.finish_advanced(a, p.stage_moving(), true)
        });
        self.hatch_timers(now_ms);
        let err = error
            .or(self.finish_advance_tail())
            .or(self.admit_timer_waits(now_ms, false));
        (err, yielded)
    }

    /// Land what is due at the runner's clock without firing elapsed timers.
    pub(super) fn land_yielding(&mut self, at_ms: f64) -> (Option<String>, bool) {
        let advanced = self.host.runner_mut().land_then();
        let yielded = advanced.needs_apply;
        (self.apply_advance(at_ms, advanced), yielded)
    }

    /// Land due queue turns and their required `then` actions during exit.
    pub(crate) fn land_due_queues(&mut self) -> Option<String> {
        let a = self
            .host
            .runner_mut()
            .land_due(exact_runner::DueMode::Queues);
        let error = self.host.advanced(a).0;
        let after = self.finish_commit();
        error.or(after)
    }

    /// Apply what an advance of the runner's clock to `now_ms` returned.
    pub(super) fn apply_advance(
        &mut self,
        now_ms: f64,
        advanced: exact_runner::Advanced,
    ) -> Option<String> {
        let moving = self.stage_moving();
        let (e, _, _) = self.finish_advanced(advanced, moving, true);
        self.hatch_timers(now_ms);
        e.or(self.finish_advance_tail())
            .or(self.admit_timer_waits(now_ms, false))
    }

    /// A display frame for the frame tasks (LLP 1073 D5): timers due by `now_ms`, then frame tasks.
    pub fn animation_frame(&mut self, now_ms: f64) -> Option<String> {
        let (moving, admission, wait_timers) = (
            self.stage_moving(),
            self.admit_timer_waits(now_ms, true),
            self.has_wait_timers(),
        );
        let (error, _) = self.resume_focus_steps(|p| {
            let a = if wait_timers {
                p.host.runner_mut().complete_frame_tasks(now_ms)
            } else {
                p.host.frame(now_ms)
            };
            p.finish_advanced(a, moving, false)
        });
        self.hatch_presented(now_ms);
        self.settle_wheel_snaps();
        self.settle_wheel_zooms();
        admission.or(error).or(self.deliver_scroll_ends())
    }

    fn clock_steps(
        &mut self,
        stop_on_request: bool,
        mut step: impl FnMut(&mut Self) -> (Option<String>, bool, bool),
    ) -> (f64, Option<String>) {
        let mut landed = self.host.now();
        let (error, _) = self.resume_focus_steps(|p| {
            let (error, stopped, yielded) = step(p);
            let ticket = p.host.runner().next_ticket();
            let focus = p.host.has_focus_yield();
            landed = p.host.now();
            p.host.tick(landed);
            // Seeking can move motion without changing the commit epoch.
            p.dirty = true;
            let after = p.after_commit();
            if focus || p.focus_state.pending.is_some() {
                p.finish_removed_commit();
            }
            let sent = stop_on_request && p.host.runner().next_ticket() != ticket;
            (error.or(after), yielded && !stopped && !sent, focus)
        });
        (landed, error.or(self.finish_advance_tail()))
    }

    /// Move the clock: timers fire, motion is seeked to where the clock landed.
    pub fn clock(&mut self, to_ms: f64) -> (f64, Option<String>) {
        for _ in 0..=4096 {
            let mut needs_apply = false;
            let (landed, err) = self.clock_steps(false, |p| {
                let a = p.host.runner_mut().advance_timed(to_ms);
                needs_apply = a.needs_apply;
                (p.host.advanced(a).0, false, needs_apply)
            });
            if err.is_some() || !needs_apply {
                return (landed, err);
            }
        }
        (
            self.host.now(),
            Some("clock advance exceeded 4096 apply yields".into()),
        )
    }

    /// [`Presenter::clock`], stopping after a timer that sends as well.
    pub fn clock_until_request(&mut self, to_ms: f64) -> (f64, Option<String>) {
        self.clock_steps(true, |p| p.host.advance_in_layout_steps(to_ms))
    }

    /// The `then`s an agent's input settled, the clock unmoved (LLP 1012 §2).
    pub fn land_then(&mut self) -> (f64, Option<String>) {
        let (clock, error, _) = self.land_clock(false);
        (clock, error)
    }

    pub(crate) fn land_clock(&mut self, data: bool) -> (f64, Option<String>, bool) {
        for _ in 0..=64 {
            let mut needs_apply = false;
            let mut landing = false;
            let (landed, err) = self.clock_steps(false, |p| {
                let runner = p.host.runner_mut();
                let a = if data {
                    runner.land_due(exact_runner::DueMode::Data)
                } else {
                    runner.land_then()
                };
                needs_apply = a.needs_apply;
                landing = a.stopped_on_request;
                (p.host.advanced(a).0, false, needs_apply)
            });
            if err.is_some() || !needs_apply {
                return (landed, err, landing);
            }
        }
        (
            self.host.now(),
            Some("clock land exceeded 64 apply yields".into()),
            false,
        )
    }

    /// The display's clock owns time (`Some`), or a driver's seekable one
    /// does (`None`): the running runner and every one booted later take it.
    pub fn set_live_clock(&mut self, wall: Option<Wall>) {
        if wall.is_none() && self.live_clock.is_some() {
            self.driven_presented();
        }
        self.live_clock.wall = wall;
        self.give_clock();
    }

    pub(crate) fn live_time(&self) -> Option<f64> {
        self.live_clock.as_ref().map(|wall| wall())
    }

    /// Run `f` with wheel snap and zoom quiet deadlines anchored at `at_ms`
    /// while the runner's live clock keeps advancing.
    pub fn with_wheel_time<T>(&mut self, at_ms: f64, f: impl FnOnce(&mut Self) -> T) -> T {
        debug_assert!(at_ms.is_finite());
        let previous = self.live_clock.wheel_time.replace(at_ms);
        let out = f(self);
        self.live_clock.wheel_time = previous;
        out
    }

    /// Run `f` with hit-time sampling of reader-played transforms anchored at `now_ms`.
    pub(super) fn with_hit_time<T>(&mut self, now_ms: f64, f: impl FnOnce(&mut Self) -> T) -> T {
        let previous = now_ms
            .is_finite()
            .then(|| self.live_clock.hit_time_s.replace(now_ms / 1000.0));
        let out = f(self);
        if let Some(prev) = previous {
            self.live_clock.hit_time_s = prev;
        }
        out
    }

    /// Delegate ordinary live timers to per-task OS timers.
    pub fn use_native_timers(&mut self, enabled: bool) {
        if self.native_timers != enabled {
            self.native_timers = enabled;
            self.give_clock();
        }
    }

    /// Identity of the live clock and runner, including reload and takeover.
    pub fn native_timer_generation(&self) -> u64 {
        self.clock_generation
    }

    /// Deliver only the task whose native callback ran, preserving normal commit effects.
    pub fn fire_native_timer(
        &mut self,
        generation: u64,
        timer: &exact_runner::NativeTimer,
        now_ms: f64,
    ) -> Option<String> {
        if generation != self.clock_generation {
            return None;
        }
        let a = self
            .host
            .runner_mut()
            .fire_native_timer(timer.index, timer.generation, now_ms);
        // An idle firing, or a callback the runner no longer owes: nothing
        // committed, so there is nothing to lay out, service or paint.
        if a.receipts.is_empty() && a.error.is_none() {
            return None;
        }
        self.finish_advanced(a, false, false).0
    }

    pub(super) fn give_clock(&mut self) {
        self.clock_generation = self.clock_generation.wrapping_add(1);
        self.host.flights.enabled = self.brush.backend() == "canvas";
        // Without a live clock the rule stays as the boot or a takeover left it.
        if self.live_clock.is_some() {
            self.dirty |= self.host.frame_clock(self.presents);
        }
        self.refresh_presentable();
        self.host.runner_mut().use_native_timers(self.native_timers);
        let wall = self.live_clock.wall.clone();
        let sample = wall.map(|wall| Box::new(move || wall()) as Box<dyn FnMut() -> f64>);
        self.host
            .runner_mut()
            .hold_waits(exact_runner::WaitKinds::ALL);
        self.host
            .runner_mut()
            .present_frames(self.live_clock.is_some());
        self.host.runner_mut().set_live_clock(sample);
    }

    /// Whether the carrier reports that this session presents no frames.
    pub fn timer_visibility(&mut self, hidden: bool) {
        if self.timers_hidden != hidden {
            self.timers_hidden = hidden;
            self.refresh_presentable();
        }
    }

    /// Latest reader report: scrolling, animation sampling, and unapplied publications.
    pub fn timer_observation(&mut self, scrolling: bool, sampling: bool, applying: bool) {
        self.timer_observations = Some((scrolling, sampling, applying));
    }

    pub(crate) fn admit_timer_waits(&mut self, cutoff: f64, frame: bool) -> Option<String> {
        if !self.has_wait_timers() {
            return None;
        }
        let mut error = None;
        for _ in 0..=2 * exact_runner::TIMER_FIRE_LIMIT {
            let scrolling = !self.timers_hidden && self.scroll_activity();
            let demand = !self.timers_hidden
                && (self
                    .host
                    .motion_due_ms()
                    .is_some_and(|due| due <= self.host.now())
                    || self.host.canvas_wants_frame()
                    || self.wants_frames()
                    || scrolling
                    || self
                        .timer_observations
                        .is_some_and(|(_, sampling, _)| sampling));
            let mut kinds = exact_runner::WaitKinds::NONE;
            if frame || self.timers_hidden {
                kinds = kinds.union(exact_runner::WaitKinds::FRAME);
            }
            if frame || !demand {
                kinds = kinds.union(exact_runner::WaitKinds::UPDATE);
            }
            if !scrolling {
                kinds = kinds.union(exact_runner::WaitKinds::SCROLLEND);
            }
            let batch = self.host.runner_mut().release_waits(kinds, cutoff);
            let continuing = batch.continuing;
            error = error.or(self.finish_advanced(batch.advanced, false, false).0);
            if !continuing || self.host.runner().is_poisoned() {
                return error;
            }
        }
        error.or_else(|| Some(Self::fire_limit_error()))
    }

    /// Sample idle after applying ordinary and admitted batches, before the loop sleeps.
    pub fn admit_idle_timer(&mut self, now: f64) -> Option<String> {
        self.admit_idle_timer_yielding(now).0
    }

    /// Sample idle and report whether this batch yielded with more runner work to apply.
    pub(super) fn admit_idle_timer_yielding(&mut self, now: f64) -> (Option<String>, bool) {
        self.idle_timer_retry = false;
        if self.live_clock.is_none() {
            return (None, false);
        }
        let pending = self.host.runner().waits();
        let wait_error = if pending.frame.held || pending.update.held || pending.scrollend.held {
            self.admit_timer_waits(now, false)
        } else {
            None
        };
        if wait_error.is_some() || self.host.runner().now_ms() > now {
            return (wait_error, false);
        }
        let waits = self.host.runner().waits();
        if !waits.idle.held {
            return (wait_error, false);
        }
        let idle = exact_runner::IdleObservation {
            scrolling: !self.timers_hidden && self.scroll_activity(),
            demand: !self.timers_hidden
                && (self
                    .host
                    .motion_due_ms()
                    .is_some_and(|due| due <= self.host.now())
                    || self.host.canvas_wants_frame()
                    || self.wants_frames()
                    || self
                        .timer_observations
                        .is_some_and(|(_, sampling, _)| sampling)),
            applying: self.reader_requests_pending()
                || self
                    .timer_observations
                    .is_some_and(|(_, _, applying)| applying),
            ordinary: waits.frame.held || waits.update.held || waits.scrollend.held,
            next_ms: self
                .host
                .runner()
                .timer_due_ms()
                .into_iter()
                .chain(self.host.motion_due_ms().filter(|_| !self.timers_hidden))
                .chain(
                    self.host
                        .runner()
                        .native_timers()
                        .iter()
                        .map(|timer| timer.due_ms),
                )
                .reduce(f64::min),
        };
        if !idle.allows(now) {
            return (wait_error, false);
        }
        let batch = self
            .host
            .runner_mut()
            .release_waits(exact_runner::WaitKinds::IDLE, now);
        let (result, needs_apply, _) = self.finish_advanced(batch.advanced, false, false);
        let error = wait_error.or(result);
        self.idle_timer_retry = error.is_none() && self.host.runner().waits().idle.held;
        (error, needs_apply)
    }

    /// Schedule another turn without waiting for a deadline or reply.
    pub fn request_turn(&self) {
        self.executor.notify();
    }
}

#[cfg(test)]
#[path = "live_clock_tests.rs"]
mod live_clock_tests;
