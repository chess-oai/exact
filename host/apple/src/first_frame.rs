//! Motion starts at the first frame that shows it (LLP 1003.001): the
//! display's frames start what the engine holds pending, and a frame task's
//! target time never becomes the engine's input clock. Split from host.rs.

use super::*;

impl<D: DataSource> Host<D> {
    /// Deliver only the timer whose independent platform callback ran.
    pub fn fire_native_timer(&mut self, index: u32, generation: u64, now: f64) -> String {
        let a = self.runner.fire_native_timer(index, generation, now);
        self.advanced(a)
    }

    /// A presented frame (LLP 1073 D2): the timers due by `now_ms`, then
    /// every frame task once at it, in one batch as [`Host::advance`]'s.
    pub fn frame(&mut self, now_ms: f64) -> String {
        // The frame source started: frame tasks are its, not the timers' (LLP 1073 D4).
        self.runner.present_frames(true);
        let a = if self.admitting_frame {
            self.runner.complete_frame_tasks(now_ms)
        } else {
            self.runner.frame(now_ms)
        };
        self.advanced(a)
    }

    /// Advance `self.now_ms` to `now_ms`, or refuse a non-finite clock sample
    /// before storing it.
    pub(super) fn advance_clock(&mut self, now_ms: f64) -> Result<f64, String> {
        if !now_ms.is_finite() {
            return Err(self.refuse_call("NonFiniteClock".into()));
        }
        self.now_ms = now_ms.max(self.now_ms);
        Ok(self.now_ms)
    }

    /// The platform's own Back from visit `id` (LLP 1115 D5), at `now_ms`.
    pub fn host_back(&mut self, id: u64, now_ms: f64) -> String {
        self.own_navigation(now_ms, |runner| runner.host_back(id))
    }

    /// Return to the visit selected in the platform's Back-history menu.
    pub fn host_back_to(&mut self, source: u64, destination: u64, now_ms: f64) -> String {
        self.own_navigation(now_ms, |runner| runner.host_back_to(source, destination))
    }

    /// Make `location` a rooted window's only visit (LLP 1030.004 D2).
    pub fn host_root(&mut self, location: &str, now_ms: f64) -> String {
        self.own_navigation(now_ms, |runner| runner.host_root(location))
    }

    /// Follow a declared route without an authored navigate handler.
    pub fn host_go(&mut self, location: &str, now_ms: f64) -> String {
        self.own_navigation(now_ms, |runner| runner.host_go(location, None))
    }

    /// System Back through the navigation root's `navigate` handler or direct pop.
    pub fn host_back_navigate(
        &mut self,
        root: ViewId,
        from: Option<u64>,
        to: Option<u64>,
        acted: bool,
        now_ms: f64,
    ) -> String {
        let now = match self.advance_clock(now_ms) {
            Ok(now) => now,
            Err(batch) => return batch,
        };
        let a = self.runner.host_navigation_at(
            exact_runner::runner::NativeNavigation::Back {
                root,
                from,
                to,
                acted,
            },
            now,
        );
        self.advanced(a)
    }

    /// Native Forward through the root's handler or the runner's own `go`.
    pub fn host_forward(&mut self, root: ViewId, now_ms: f64) -> String {
        let now = match self.advance_clock(now_ms) {
            Ok(now) => now,
            Err(batch) => return batch,
        };
        let a = self
            .runner
            .host_navigation_at(exact_runner::runner::NativeNavigation::Forward(root), now);
        self.commit(&a.receipts, a.error.map(|e| format!("{e:?}")))
    }

    /// Advance the clock to `now_ms` and run `navigate` on the runner, as one
    /// batch.
    pub(crate) fn own_navigation(
        &mut self,
        now_ms: f64,
        navigate: impl FnOnce(&mut Runner<D>) -> Result<Option<CommitReceipt>, RunnerError>,
    ) -> String {
        let target = if now_ms.is_finite() {
            now_ms.max(self.now_ms)
        } else {
            now_ms
        };
        let mut a = self.runner.advance_timed(target);
        self.now_ms = a.now_ms.max(self.now_ms);
        if a.error.is_none() {
            match navigate(&mut self.runner) {
                Ok(receipt) => a.receipts.extend(receipt.map(|receipt| Timed {
                    at_ms: self.now_ms,
                    receipt,
                })),
                Err(e) => a.error = Some(e),
            }
        }
        self.commit(&a.receipts, a.error.map(|e| format!("{e:?}")))
    }

    /// A motion frame: seek the engine to `now_ms` and report every
    /// presentation value that changed. Nothing else moves.
    pub fn tick(&mut self, now_ms: f64) -> String {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        if let Err(batch) = self.advance_clock(now_ms) {
            return batch;
        }
        let mut batch = Batch::new();
        let seek = self
            .engine
            .advance((now_ms / 1000.0).max(self.engine.now()));
        debug_assert!(seek.is_ok(), "the clock never runs backwards here");
        // The frame is sampled before anything reads the engine (a reorder's
        // end, height layout); what the tick begins later starts at present.
        self.start_frame();
        if self.arrange_settled() {
            return self.arrange_settle();
        }
        let mut error = self.height_layout_if_needed(&mut batch).err();
        // A tick is never waited for where draws are deferred (LLP 1072
        // §9): it draws in its own turn.
        if let Some(canvas) = self.turn.canvas {
            (canvas.frame)(self);
            (canvas.draw_turn)(self, &mut batch);
        }
        // Only suspended ancestor mappings need a settle recheck. Normal
        // photo Translate/Scale frames keep the existing cheap tick path.
        if self.transform_drags.mapping_pending {
            if let Some(drag) = self.turn.drag {
                (drag.emit_transforms)(self, &mut batch);
            }
        }
        match self.heard_present() {
            Ok(Some(receipt)) => {
                let at_ms = self.now_ms;
                return self.commit_into(&[Timed { at_ms, receipt }], error, batch);
            }
            Ok(None) => {}
            Err(e) => error = error.or(Some(format!("presented: {e:?}"))),
        }
        self.present(&mut batch, false);
        self.finish(batch, error)
    }

    /// The present of the page's first picture since its runner booted
    /// (LLP 1069.000 D2 r7, LLP 1003.001 D9's table): the display-link tick
    /// at its target, or any tick once the agent's clock owns time, where
    /// each frame is presented at its commit. `presented` is true from the
    /// commit this returns, at the runner's clock.
    fn heard_present(&mut self) -> Result<Option<CommitReceipt>, exact_runner::RunnerError> {
        if self.runner.presented().seen
            || (self.engine.starts_on_frame() && self.presence.frame.is_none())
        {
            return Ok(None);
        }
        self.runner.page_presented()
    }

    /// Whether the page waits for the present of its first picture: the
    /// display link runs for it whether or not anything animates.
    pub(super) fn awaits_present(&self) -> bool {
        self.engine.starts_on_frame() && self.engine.presentable() && !self.runner.presented().seen
    }

    /// The page hid, froze or came back (LLP 1003.001 D9, "The bound"):
    /// while nothing will present, every hold is released at its commit and
    /// none is made. Whether a hold was released, so the caller presents it.
    pub(super) fn page_presentable(&mut self, page: exact_runner::Page) -> bool {
        let held = self.engine.held_since().is_some();
        match self.engine.set_presentable(!page.hidden && !page.frozen) {
            Ok(started) => {
                self.lower_started(&started);
                held && self.engine.held_since().is_none()
            }
            Err(e) => {
                debug_assert!(false, "releasing holds at their begin: {e:?}");
                false
            }
        }
    }

    /// [`Host::tick`] for the display frame presented at `frame_ms`
    /// (`targetTimestamp`, D5): every present until it returns starts what
    /// waits for that frame, whatever in the tick began it.
    pub fn tick_at(&mut self, now_ms: f64, frame_ms: f64) -> String {
        if !self.engine.starts_on_frame() {
            return self.tick(now_ms);
        }
        self.presence.frame = Some(frame_ms / 1000.0);
        let out = self.tick(now_ms);
        self.presence.frame = None;
        out
    }

    /// [`Host::frame`] at the display's target `frame_ms`, the wall at
    /// `wall_ms`: the runner and its frame tasks take the target (LLP 1073);
    /// the host's clock, which inputs and the engine's input clock follow,
    /// takes the wall (D5).
    pub fn frame_at(&mut self, frame_ms: f64, wall_ms: f64) -> String {
        if !self.engine.starts_on_frame() {
            return self.frame(frame_ms);
        }
        self.now_ms = wall_ms.max(self.now_ms);
        // What the frame's commits begin starts at this frame, as the same
        // callback's tick would start it (D5), so a curve a frame task
        // begins, and Core Animation's play of it, cost one batch, not two.
        self.presence.frame = Some(frame_ms / 1000.0);
        let out = self.frame(frame_ms);
        self.presence.frame = None;
        out
    }

    /// Present frame tasks after the host has applied timer admission batches.
    pub fn admitted_frame(&mut self, target_ms: f64, wall_ms: f64) -> String {
        self.admitting_frame = true;
        let out = self.frame_at(target_ms, wall_ms);
        self.admitting_frame = false;
        out
    }

    /// Turn the first-frame rule on or off (D7). Off, at the agent's
    /// takeover, what waits starts at `at_ms`, sampled there, in the batch
    /// returned; no timer fires.
    pub fn start_on_frame(&mut self, on: bool, at_ms: f64) -> String {
        if let Err(error) = self.set_start_on_frame(on, at_ms) {
            return self.finish(Batch::new(), Some(error));
        }
        // A tick at the takeover's instant: what the start ends (a height,
        // a reorder) settles as a frame's would; no timer fires.
        self.tick(at_ms.max(self.now_ms))
    }

    /// [`Host::start_on_frame`] with nothing presented: a prepared host's
    /// started plays reach the presenter in its first batch after commit.
    pub(crate) fn set_start_on_frame(&mut self, on: bool, at_ms: f64) -> Result<(), String> {
        let at = (at_ms / 1000.0).max(self.engine.now());
        if !on {
            // The agent's clock is the host's from here.
            self.now_ms = self.now_ms.max(at * 1000.0);
        }
        let started = self
            .engine
            .set_start_on_frame(on, at)
            .map_err(|e| format!("start on frame: {e:?}"))?;
        self.lower_started(&started);
        Ok(())
    }

    /// The engine time a commit at `ms` is heard at: never behind the engine,
    /// and never past the host's clock, which the runner may lead: with the
    /// rule on, a frame task puts it at its target (D5), and on a live clock
    /// an input's commit observes a sample taken after the input's time,
    /// whose gesture (a release ending its hold) runs on at that time.
    pub(super) fn engine_time(&self, ms: f64) -> f64 {
        (ms.min(self.now_ms) / 1000.0).max(self.engine.now())
    }

    /// While a motion tick's frame is set, start what waits for it, and send
    /// the started plays' lowered specs again (D4).
    pub(super) fn start_frame(&mut self) {
        let Some(frame) = self.presence.frame else {
            return;
        };
        match self.engine.present_frame(frame, frame) {
            Ok(started) => self.lower_started(&started),
            Err(e) => debug_assert!(false, "a frame instant is finite: {e:?}"),
        }
    }

    fn lower_started(&mut self, nodes: &[u64]) {
        for node in nodes {
            if let Some(view) = self
                .keys
                .get(&exact_kernel::motion::node_key(*node))
                .copied()
            {
                self.svg.element(self.runner.kernel(), view);
            }
        }
    }
}
