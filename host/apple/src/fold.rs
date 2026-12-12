//! The page's environment as the host sets it (LLP 1001 §2; LLP 1078 D4):
//! the safe-area insets, the layout regions, the title-bar area and the
//! viewport segments a fold makes, each a call
//! that re-sends the dictionaries of the nodes whose style reads the
//! environment and lays out again.

use super::{Batch, Host, Timed};
use exact_kernel::Env;
use exact_runner::DataSource;

/// A validated view or viewport change waiting for a yielded `needs_apply` step
/// to finish before applying.
#[derive(Debug)]
pub(crate) struct PendingView {
    pub(super) screen: Option<Option<(f32, f32)>>,
    pub(super) insets: Option<[f32; 4]>,
    pub(super) regions: Option<Option<[[f32; 4]; 5]>>,
    pub(super) size: Option<(f32, f32)>,
    pub(super) segments: Option<Vec<exact_kernel::Rect>>,
    pub(super) keyboard: Option<f64>,
    pub(super) fit: Option<Option<[f32; 4]>>,
    pub(super) window_mode: Option<(exact_runner::viewport::DisplayMode, bool)>,
    pub(super) blocks: Vec<(exact_kernel::ViewId, Option<exact_kernel::HostBlock>)>,
    pub(super) placements: Vec<(exact_kernel::ViewId, Option<exact_runner::BlockPlacement>)>,
    pub(super) owners: crate::host::OwnerReports,
    pub(super) at_ms: f64,
}

impl PendingView {
    pub(super) fn resize(size: (f32, f32), at_ms: f64) -> Self {
        Self {
            screen: None,
            insets: None,
            regions: None,
            size: Some(size),
            segments: None,
            keyboard: None,
            fit: None,
            window_mode: None,
            blocks: Vec::new(),
            placements: Vec::new(),
            owners: crate::host::OwnerReports::default(),
            at_ms,
        }
    }

    pub(super) fn merge(&mut self, next: Self) {
        if next.screen.is_some() {
            self.screen = next.screen;
        }
        if next.insets.is_some() {
            self.insets = next.insets;
        }
        if next.regions.is_some() {
            self.regions = next.regions;
        }
        if next.size.is_some() {
            self.size = next.size;
        }
        if next.segments.is_some() {
            self.segments = next.segments;
        }
        if next.keyboard.is_some() {
            self.keyboard = next.keyboard;
        }
        if next.fit.is_some() {
            self.fit = next.fit;
        }
        if next.window_mode.is_some() {
            self.window_mode = next.window_mode;
        }
        self.blocks.extend(next.blocks);
        self.placements.extend(next.placements);
        self.owners.updates.extend(next.owners.updates);
        self.owners.registrations.extend(next.owners.registrations);
        self.owners.bar_items.extend(next.owners.bar_items);
        self.owners.side_bars.extend(next.owners.side_bars);
        self.owners.sessions.extend(next.owners.sessions);
        self.owners.fit_unsettled.extend(next.owners.fit_unsettled);
        self.owners.fit_adopts.extend(next.owners.fit_adopts);
        self.at_ms = self.at_ms.max(next.at_ms);
    }
}

#[cfg(test)]
#[path = "regions_tests.rs"]
mod regions_tests;

impl<D: DataSource> Host<D> {
    /// The safe-area insets changed (a boot under `viewport-fit=cover`, a
    /// rotation): the kernel's environment is set, every node whose style
    /// holds an `env()` length gets its dictionary re-sent with the new
    /// points and is laid out again; the batch carries what moved. Empty
    /// when nothing reads the insets, or they did not change.
    pub fn set_insets(&mut self, top: f32, right: f32, bottom: f32, left: f32) -> String {
        let env = self
            .runner
            .kernel()
            .env()
            .with_insets(top, right, bottom, left);
        self.set_environment(env)
    }

    /// The layout regions' insets (LLP 1123 D10), five regions of four
    /// edges each, top right bottom left, in [`exact_kernel::style::Region`]'s
    /// order; `None`: every region is the safe area. As for the insets, every
    /// node whose style reads the environment is re-sent and laid out again.
    pub fn set_regions(&mut self, regions: Option<[[f32; 4]; 5]>) -> String {
        let env = self.runner.kernel().env().with_regions(regions);
        self.set_environment(env)
    }

    /// The layout regions from the ABI's flat list (`exact_regions`): twenty
    /// values, region by region, each top right bottom left; anything else
    /// is none, when every region is the safe area.
    pub fn regions_from(insets: &[f32]) -> Option<[[f32; 4]; 5]> {
        (insets.len() == 20)
            .then(|| std::array::from_fn(|r| std::array::from_fn(|e| insets[r * 4 + e])))
    }

    /// The title-bar area beside the window's controls (Window Controls
    /// Overlay), what `env(titlebar-area-*)` reads: `None` where the window
    /// gives none, so each is undefined and its fallback applies. As for
    /// the insets, every node whose style reads the environment is re-sent
    /// and laid out again.
    pub fn set_titlebar_area(&mut self, area: Option<exact_kernel::Rect>) -> String {
        let env = self.runner.kernel().env().with_titlebar_area(area);
        self.set_environment(env)
    }

    /// The title-bar area from the ABI's flat list (`exact_titlebar_area`):
    /// x, y, width, height; anything else is none.
    pub fn titlebar_area_from(rect: &[f32]) -> Option<exact_kernel::Rect> {
        match *rect {
            [x, y, width, height] => Some(exact_kernel::Rect::new(x, y, width, height)),
            _ => None,
        }
    }

    /// The committed layout viewport size (distinct from the window span in `Env::screen`).
    pub(crate) fn viewport(&self) -> (f32, f32) {
        self.viewport
    }

    /// The window's own size, whatever is presented in it (LLP 1075.003
    /// §9.11): what every viewport unit (`vw`, `vh`, `vmin`, `vmax` and kin) resolves
    /// against everywhere, root and every sheet, never a sheet's viewport,
    /// so no length follows a sheet's height. `None`: the layout viewport.
    pub fn set_screen(&mut self, screen: Option<(f32, f32)>) -> String {
        self.set_screen_at(screen, None)
    }

    /// [`Host::set_screen`] at the presenter's sampled time, as [`Host::set_view_at`].
    pub(crate) fn set_screen_at(&mut self, screen: Option<(f32, f32)>, now: Option<f64>) -> String {
        let owners = crate::host::OwnerReports::default();
        self.set_view_at(
            Some(screen),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            &[],
            &[],
            owners,
            now,
        )
    }

    /// What the runner answers `exactViewport()` and media queries from: the
    /// window's width where the host told one (`Env::screen`), over the layout
    /// viewport's height, which a keyboard trims (LLP 1039 D9). A page laid
    /// out in one column of its window reads the window's width, as its `vw`
    /// does (LLP 1115.002 D8.2 item 7).
    fn read_size(&self, (width, height): (f32, f32)) -> (f64, f64) {
        let screen = self.runner.kernel().env().screen;
        let width = screen.map_or(width, |(w, _)| if w > 0.0 { w } else { width });
        (f64::from(width), f64::from(height))
    }

    pub(super) fn set_environment(&mut self, env: Env) -> String {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        let previous = self.runner.kernel().env();
        let mut batch = Batch::new();
        let changed = self.environment_into(env, None, &[], &mut batch);
        let mut error = changed.as_ref().err().cloned();
        if error.is_none() {
            match self.runner.refresh_geometry() {
                Ok(Some(receipt)) => {
                    return self.commit_into(
                        &[Timed {
                            at_ms: self.now_ms,
                            receipt,
                        }],
                        None,
                        batch,
                    )
                }
                Err(e) => {
                    let mut refused = Batch::new();
                    refused.refused = true;
                    return self.geometry_refused(
                        refused,
                        format!("viewport geometry: {e:?}"),
                        Some(previous),
                    );
                }
                Ok(None) => {}
            }
            if changed == Ok(true) || self.env_invalidated_pending_region(&previous) {
                error = self.layout(&mut batch).err();
            }
        } else {
            batch.refused = true;
        }
        self.finish(batch, error)
    }

    /// Whether an environment or segment change invalidated a pending content
    /// region so layout must re-enter to issue a replacement request.
    fn env_invalidated_pending_region(&self, previous: &Env) -> bool {
        self.runner.kernel().env() != *previous
            && (self.pending_region_request().is_some()
                || (self.native_mode() && !self.native_current()))
    }

    /// Mark a native content region dirty when an environment or segment change
    /// restyled a captured node whose update was suppressed while protected.
    fn mark_native_env_dirty(&mut self) {
        if !self.native_mode() {
            return;
        }
        let dirty = self.preorder().into_iter().any(|id| {
            self.native_captured_id(id)
                && self
                    .runner
                    .kernel()
                    .node(id)
                    .is_some_and(|n| exact_kernel::uses_env(n.style))
        });
        if dirty {
            self.native_moved();
        }
    }

    /// Restore a refused environment while keeping any operations already
    /// committed into `batch` (whose state `self.mirror` has already observed).
    pub(super) fn geometry_refused(
        &mut self,
        mut batch: Batch,
        mut error: String,
        previous: Option<Env>,
    ) -> String {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        if let Some(env) = previous {
            let kernel = self.runner.kernel_mut();
            let _ = kernel.set_env(env.clone());
            let _ = kernel.set_segments(env.cols, env.rows, env.segments);
            let _ = kernel.set_viewport_basis(self.viewport.0, self.viewport.1);
            let _ = kernel.take_restated();
        }
        // Rebuild dictionaries after the runner restores a refused environment.
        for id in self.preorder() {
            self.update(id, &mut batch);
        }
        self.emit_paragraphs(&mut batch);
        if let Err(layout) = self.layout(&mut batch) {
            error.push_str(&format!("; restored layout: {layout}"));
        }
        self.finish(batch, Some(error))
    }

    fn set_basis(&mut self, (w, h): (f32, f32)) {
        let owed = self.runner.kernel_mut().set_viewport_basis(w, h).unwrap();
        debug_assert!(!owed);
    }

    /// `f`, the runner's view change, with retained viewport translates
    /// resolved against `(w, h)`, so a node it mounts starts at its new
    /// offset; a refusal restores the basis and drops what it restated.
    pub(super) fn commit_viewport_basis<R, E>(
        &mut self,
        (w, h): (f32, f32),
        f: impl FnOnce(&mut exact_runner::Runner<D>) -> Result<R, E>,
    ) -> Result<R, E> {
        let k = self.runner.kernel();
        let (before, had) = (k.viewport_basis(), !k.restated_is_empty());
        let set = w.is_finite() && h.is_finite() && w > 0. && h > 0. && before != (w, h);
        let _ = set.then(|| self.set_basis((w, h)));
        let out = f(&mut self.runner);
        if out.is_err() && set {
            self.set_basis(before);
            let _ = (!had).then(|| self.runner.kernel_mut().take_restated());
        }
        out
    }

    /// The viewport's change into `batch`, after what it holds (`set_view`),
    /// with the keyboard's overlap when told. The boolean reports whether the
    /// runner accepted the change (true even if a later resize handler errored).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn resize_inner(
        &mut self,
        (width, height): (f32, f32),
        keyboard: Option<f64>,
        window_mode: Option<(exact_runner::viewport::DisplayMode, bool)>,
        refusable: bool,
        mut batch: Batch,
        error: Option<String>,
        previous: Option<Env>,
    ) -> (String, bool) {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
                                               // @ref LLP 1039 D2 — merge re-answer and relayout, once.
        let size = Some(self.read_size((width, height)));
        let (display, fullscreen) = window_mode.map(|(mode, full)| ((mode, None), full)).unzip();
        let set =
            |r: &mut exact_runner::Runner<D>| r.set_view(size, keyboard, None, display, fullscreen);
        let receipt = match self.commit_viewport_basis((width, height), set) {
            Ok(receipt) => receipt,
            Err(e) => {
                // With no blocks or aspect-fit guide applied, the whole call is refused
                batch.refused |= refusable;
                return (
                    self.geometry_refused(
                        batch,
                        join_error(error, format!("viewport: {e:?}")),
                        previous,
                    ),
                    false,
                );
            }
        };
        self.viewport = (width, height);
        self.height_targets_dirty = true;
        self.presence.snap = true;
        if let Some(receipt) = receipt {
            let at_ms = self.now_ms;
            return (
                self.commit_into(&[Timed { at_ms, receipt }], error, batch),
                true,
            );
        }
        // A restated translate is finished as a commit of its own (LLP 1008 §1)
        if !self.runner.kernel().restated_is_empty() {
            return (self.commit_into(&[], error, batch), true);
        }
        let laid_out = self.layout(&mut batch).err();
        if let Some(canvas) = self.turn.canvas {
            (canvas.turn)(self, &mut batch);
        }
        (self.finish(batch, error.or(laid_out)), true)
    }

    /// `env` set, and the segments' rects on the kernel's grid when given,
    /// and when either changed, what reads them re-sent into `batch`, not yet
    /// laid out.
    fn environment_into(
        &mut self,
        env: Env,
        segments: Option<Vec<exact_kernel::Rect>>,
        held_press: &[(exact_kernel::ViewId, exact_kernel::Vec2)],
        batch: &mut Batch,
    ) -> Result<bool, String> {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        let kernel = self.runner.kernel_mut();
        let moved = match segments {
            Some(rects) => {
                let (cols, rows) = (kernel.env().cols, kernel.env().rows);
                kernel
                    .set_segments(cols, rows, rects)
                    .map_err(|e| format!("view: segments: {e:?}"))?
            }
            None => false,
        };
        let changed = kernel.set_env(env).map_err(|e| format!("insets: {e:?}"))? || moved;
        if changed {
            self.presence.unauthored = true;
            self.height_targets_dirty = true;
            let _ = self.runner.kernel_mut().take_restated_styles();
            self.mark_native_env_dirty();
            let held: super::IdMap<_, _> = held_press.iter().copied().collect();
            for id in self.preorder() {
                if let Some(&prev) = held.get(&id) {
                    self.update_holding_press(id, prev, batch);
                } else {
                    self.update(id, batch);
                }
            }
            self.emit_paragraphs(batch);
        } else {
            self.send_restated_styles(batch);
        }
        Ok(changed)
    }

    /// Re-send views whose style or look rows resolved to new px outside a commit
    /// (viewport, container, or bar-type change) so the presenter draws the
    /// updated lengths.
    pub(super) fn send_restated_styles(&mut self, batch: &mut Batch) {
        let ids = self.runner.kernel_mut().take_restated_styles();
        if ids.is_empty() {
            return;
        }
        for id in ids {
            self.update(id, batch);
        }
        self.emit_paragraphs(batch);
    }

    /// What changed of the view at once, each part only when given: the
    /// window's size (`None` in it clears it), the safe-area insets, the
    /// layout regions, the viewport, the segments' rects on the grid the
    /// kernel has, the software keyboard's overlap and native containing
    /// blocks and placements, in one batch under one layout and one commit,
    /// as the calls one by one would leave them.
    /// An iOS boot's view takes the whole window as its tab bar comes (LLP
    /// 1123 D1), which changes the first four (`ExactView.fit`); a keyboard
    /// changes the viewport, the segments' extents and its overlap together
    /// (LLP 1078, the keyboard; LLP 1039 D9).
    #[allow(clippy::too_many_arguments)]
    pub fn set_view(
        &mut self,
        screen: Option<Option<(f32, f32)>>,
        insets: Option<[f32; 4]>,
        regions: Option<Option<[[f32; 4]; 5]>>,
        size: Option<(f32, f32)>,
        segments: Option<Vec<exact_kernel::Rect>>,
        keyboard: Option<f32>,
        blocks: &[(exact_kernel::ViewId, Option<exact_kernel::HostBlock>)],
        placements: &[(exact_kernel::ViewId, Option<exact_runner::BlockPlacement>)],
    ) -> String {
        self.set_view_at(
            screen,
            insets,
            regions,
            size,
            segments,
            keyboard,
            None,
            None,
            blocks,
            placements,
            crate::host::OwnerReports::default(),
            None,
        )
    }

    /// A combined view change at the presenter's sampled time. Due timers
    /// see the previous viewport, as they do through `resize_at`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_view_at(
        &mut self,
        screen: Option<Option<(f32, f32)>>,
        insets: Option<[f32; 4]>,
        regions: Option<Option<[[f32; 4]; 5]>>,
        size: Option<(f32, f32)>,
        segments: Option<Vec<exact_kernel::Rect>>,
        keyboard: Option<f32>,
        fit: Option<Option<[f32; 4]>>,
        window_mode: Option<(exact_runner::viewport::DisplayMode, bool)>,
        blocks: &[(exact_kernel::ViewId, Option<exact_kernel::HostBlock>)],
        placements: &[(exact_kernel::ViewId, Option<exact_runner::BlockPlacement>)],
        owners: crate::host::OwnerReports,
        now_ms: Option<f64>,
    ) -> String {
        self.set_view_checked(
            screen,
            insets,
            regions,
            size,
            segments,
            keyboard,
            fit,
            window_mode,
            blocks,
            placements,
            owners,
            now_ms,
        )
        .0
    }

    /// Like [`Host::set_view_at`], also returning whether the runtime accepted
    /// the view report (false on any refusal before or during `set_view`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_view_checked(
        &mut self,
        screen: Option<Option<(f32, f32)>>,
        insets: Option<[f32; 4]>,
        regions: Option<Option<[[f32; 4]; 5]>>,
        size: Option<(f32, f32)>,
        segments: Option<Vec<exact_kernel::Rect>>,
        keyboard: Option<f32>,
        fit: Option<Option<[f32; 4]>>,
        window_mode: Option<(exact_runner::viewport::DisplayMode, bool)>,
        blocks: &[(exact_kernel::ViewId, Option<exact_kernel::HostBlock>)],
        placements: &[(exact_kernel::ViewId, Option<exact_runner::BlockPlacement>)],
        owners: crate::host::OwnerReports,
        now_ms: Option<f64>,
    ) -> (String, bool) {
        // Its own, through every timer, commit and presentation below (LLP 1121 stage 5)
        let _roles = self.runner.bind_roles();
        let keyboard = keyboard.map(f64::from);
        // A window's mode at the size the viewport has moves no extent: due timers wait, motion goes on
        let size = size.filter(|&size| window_mode.is_none() || size != self.viewport);
        self.route_overflow.dirty |=
            keyboard.is_some_and(|height| height != self.runner.viewport().keyboard_height);
        let previous = self.runner.kernel().env();
        let mut env = previous.clone();
        if let Some(screen) = screen {
            env = env.with_screen(screen);
        }
        if let Some([top, right, bottom, left]) = insets {
            env = env.with_insets(top, right, bottom, left);
        }
        if let Some(regions) = regions {
            env = env.with_regions(regions);
        }
        if !env.is_finite() {
            return (self.refuse_call("view: invalid environment".into()), false);
        }
        if now_ms.is_some_and(|now| !now.is_finite()) {
            return (self.refuse_call("NonFiniteClock".into()), false);
        }
        if size.is_some() || keyboard.is_some() {
            let now = self.runner.viewport();
            let (width, height) =
                size.map_or((now.width, now.height), |(w, h)| (w as f64, h as f64));
            let candidate = exact_runner::Viewport {
                width,
                height,
                keyboard_height: keyboard.unwrap_or(now.keyboard_height),
                ..now
            };
            if let Err(e) = candidate.validate() {
                return (self.refuse_call(format!("viewport: {e:?}")), false);
            }
        }
        // Rects off the kernel's grid are refused before anything changes.
        if let Some(rects) = &segments {
            let next = env.with_segments(env.cols, env.rows, rects.clone());
            if !next.segments_consistent() || !next.is_finite() {
                return (
                    self.refuse_call("view: segments off the grid".into()),
                    false,
                );
            }
        }
        if let Some(why) = self.refused_report(&owners) {
            return (self.refuse_call(why), false);
        }
        // Validate the window's aspect-fit guide before settling timers so a
        // `needs_apply` yield leaves kernel state untouched (LLP 1123 D16).
        if let (Some(Some(r)), Some(_)) = (fit, self.runner.roots().first()) {
            if !r.iter().all(|v| v.is_finite()) || r[2] <= 0.0 || r[3] <= 0.0 {
                return (
                    self.refuse_call(format!(
                        "view: the aspect-fit guide is refused: {:?}",
                        exact_kernel::KernelError::Layout(exact_kernel::LayoutError::InvalidOffer)
                    )),
                    false,
                );
            }
        }
        // A window that widens beside a page that keeps its width is a resize to
        // what reads the width: due timers see the old one, and motion snaps. A
        // new screen that moves a retained viewport-relative translate's basis
        // restates it from the call's sample (LLP 1008 §1): due timers run before it too
        let told = screen.map(|s| f64::from(s.map_or(self.viewport.0, |(w, _)| w)));
        let widens = size.is_none() && told.is_some_and(|w| w != self.runner.viewport().width);
        let restates = self.runner.kernel().restates_viewport_translate(&env);
        let moves_viewport = size.is_none() && self.runner.kernel().reads_viewport_change(&env);
        let settle = size.is_some()
            || widens
            || restates
            || moves_viewport
            || self.presence.pending_view.is_some();
        let owned = self.runner.enter_fire_budget();
        let (batch, error) = if settle {
            if let Some(now) = now_ms {
                self.now_ms = now.max(self.now_ms);
            }
            self.settle_resize_clock(Batch::new(), None)
        } else {
            (Batch::new(), None)
        };
        let change = PendingView {
            screen,
            insets,
            regions,
            size,
            segments,
            keyboard,
            fit,
            window_mode,
            blocks: blocks.to_vec(),
            placements: placements.to_vec(),
            owners,
            at_ms: self.now_ms,
        };
        let out = if batch.needs_apply {
            self.defer_pending_view(change);
            (self.finish(batch, error), false)
        } else {
            let change = match self.presence.pending_view.take() {
                Some(mut pending) => {
                    pending.merge(change);
                    pending
                }
                None => change,
            };
            self.apply_pending_view(change, batch, error)
        };
        if owned {
            self.runner.clear_fire_budget();
        }
        out
    }

    pub(super) fn defer_pending_view(&mut self, change: PendingView) {
        match &mut self.presence.pending_view {
            Some(pending) => pending.merge(change),
            slot => *slot = Some(change),
        }
    }

    pub(super) fn take_ready_pending_view(&mut self) -> Option<PendingView> {
        if self.runner.is_poisoned() {
            self.presence.pending_view = None;
            return None;
        }
        let ready = self
            .presence
            .pending_view
            .as_ref()
            .is_some_and(|p| self.runner.timer_due_ms().is_none_or(|d| d > p.at_ms));
        ready.then(|| self.presence.pending_view.take()).flatten()
    }

    pub(super) fn finish_advanced(&mut self, a: exact_runner::Advanced) -> String {
        if !self.engine.starts_on_frame() {
            self.now_ms = a.now_ms.max(self.now_ms);
        }
        if let Some(canvas) = self.turn.canvas {
            (canvas.frame)(self);
        }
        let error = a.error.map(|e| format!("{e:?}"));
        let mut batch = Batch::new();
        batch.needs_apply = a.needs_apply;
        if !a.needs_apply && !a.stopped_on_request {
            if let Some(pending) = self.take_ready_pending_view() {
                let owned = self.runner.enter_fire_budget();
                let (batch, error) = self
                    .in_inert_entry(|host| host.commit_settled_receipts(&a.receipts, error, batch));
                let out = self.apply_pending_view(pending, batch, error).0;
                if owned {
                    self.runner.clear_fire_budget();
                }
                return out;
            }
        }
        self.in_inert_entry(|host| host.commit_into(&a.receipts, error, batch))
    }

    pub(super) fn apply_pending_view(
        &mut self,
        change: PendingView,
        mut batch: Batch,
        error: Option<String>,
    ) -> (String, bool) {
        let _roles = self.runner.bind_roles();
        let PendingView {
            screen,
            insets,
            regions,
            size,
            segments,
            keyboard,
            fit,
            window_mode,
            blocks,
            placements,
            owners,
            ..
        } = change;
        let previous = self.runner.kernel().env();
        let mut env = previous.clone();
        if let Some(screen) = screen {
            env = env.with_screen(screen);
        }
        if let Some([top, right, bottom, left]) = insets {
            env = env.with_insets(top, right, bottom, left);
        }
        if let Some(regions) = regions {
            env = env.with_regions(regions);
        }
        let fitted = match (fit, self.runner.roots().first().copied()) {
            (Some(fit), Some(root)) => match self.runner.kernel_mut().set_root_fit(root, fit) {
                Ok(fitted) => fitted,
                Err(e) => {
                    return (
                        self.refuse_call(format!("view: the aspect-fit guide is refused: {e:?}")),
                        false,
                    )
                }
            },
            _ => false,
        };
        let told = screen.map(|s| f64::from(s.map_or(self.viewport.0, |(w, _)| w)));
        let widens = size.is_none() && told.is_some_and(|w| w != self.runner.viewport().width);
        let restates = self.runner.kernel().restates_viewport_translate(&env);
        let moves_viewport = size.is_none() && self.runner.kernel().reads_viewport_change(&env);
        self.presence.snap |= widens;
        // A refusal past here keeps any blocks or aspect-fit guide already applied;
        // without them, a geometry or viewport error refuses the whole call.
        let live_blocks = blocks
            .iter()
            .any(|&(view, _)| !self.runner.kernel().view_was_removed(view));
        let live_placements = placements
            .iter()
            .any(|&(view, _)| !self.runner.kernel().view_was_removed(view));
        let refusable = !fitted
            && !live_blocks
            && !live_placements
            && owners == crate::host::OwnerReports::default();
        debug_assert!(window_mode.is_none() || refusable);
        let (blocked, owed) = self.blocks_into(&blocks, &placements, owners);
        let error = error.or(blocked);
        // With the screen cleared, viewport lengths read the pane: give them its
        // new size now, so none is restated through the old one. The runner can
        // still refuse that size, so the environment's re-send keeps each
        // `:active translate` at its current offset; an accepted size restates it
        let held_press = match (previous.screen, env.screen, size) {
            (Some(_), None, Some(s)) => {
                let held = self.runner.kernel().viewport_press_translates();
                self.set_basis(s);
                held
            }
            _ if restates => self.runner.kernel().viewport_press_translates(),
            _ => Vec::new(),
        };
        let changed = self.environment_into(env, segments, &held_press, &mut batch);
        if let Err(env_error) = changed {
            batch.refused |= refusable;
            return (
                self.geometry_refused(batch, join_error(error, env_error), Some(previous)),
                false,
            );
        }
        let region_owed = self.env_invalidated_pending_region(&previous);
        if region_owed {
            self.layout_owed = true;
        }
        match size {
            Some(size) => self.resize_inner(
                size,
                keyboard,
                window_mode,
                refusable,
                batch,
                error,
                Some(previous),
            ),
            None => {
                // A window that widened beside a page that did not: the width read follows it
                let read = screen.is_some().then(|| self.read_size(self.viewport));
                let (display, fullscreen) =
                    window_mode.map(|(mode, full)| ((mode, None), full)).unzip();
                match self
                    .runner
                    .set_view(read, keyboard, None, display, fullscreen)
                {
                    // A restated viewport translate moves from the call's sample
                    Ok(receipt) if !self.runner.kernel().restated_is_empty() => {
                        debug_assert!(restates || widens, "the timers due before it ran first");
                        let at_ms = self.now_ms;
                        let timed = receipt.map(|receipt| Timed { at_ms, receipt });
                        return (self.commit_into(timed.as_slice(), error, batch), true);
                    }
                    Ok(Some(receipt)) => {
                        return (
                            self.commit_into(
                                &[Timed {
                                    at_ms: self.now_ms,
                                    receipt,
                                }],
                                error,
                                batch,
                            ),
                            true,
                        )
                    }
                    Err(e) => {
                        batch.refused |= refusable;
                        return (
                            self.geometry_refused(
                                batch,
                                join_error(error, format!("viewport geometry: {e:?}")),
                                Some(previous),
                            ),
                            false,
                        );
                    }
                    Ok(None) => {}
                }
                if changed != Ok(true) && !owed && !fitted && !region_owed {
                    let laid_out = self.inert_layout(&mut batch, false).err();
                    return (self.finish(batch, error.or(laid_out)), true);
                }
                if widens || moves_viewport {
                    let seek = self.engine.advance(self.engine_time(self.now_ms));
                    debug_assert!(seek.is_ok(), "the clock never runs backwards here");
                }
                let laid_out = self.layout(&mut batch).err();
                if let Some(canvas) = self.turn.canvas {
                    (canvas.turn)(self, &mut batch);
                }
                (self.finish(batch, error.or(laid_out)), true)
            }
        }
    }

    /// The device's posture and the viewport segments a fold makes (LLP
    /// 1078 D4): the kernel's grid and `exactViewport`'s three fields in one
    /// batch — the nodes whose style reads the environment get their
    /// dictionaries re-sent and are laid out again, as for the insets, and
    /// every reader of the fields recommits. Empty when nothing changed. A
    /// malformed grid (the kernel's refusal, or a count past 255) is an
    /// error on the batch and changes nothing.
    pub fn set_segments(
        &mut self,
        posture: u32,
        cols: u32,
        rows: u32,
        rects: Vec<exact_kernel::Rect>,
    ) -> String {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        let (Ok(c), Ok(r)) = (u8::try_from(cols), u8::try_from(rows)) else {
            return self.finish(
                Batch::new(),
                Some(format!("segments: {cols}x{rows} is past the kernel's grid")),
            );
        };
        let previous = self.runner.kernel().env();
        let mut batch = Batch::new();
        let restyled = match self.runner.kernel_mut().set_segments(c, r, rects) {
            Ok(changed) => changed,
            Err(e) => return self.finish(batch, Some(format!("segments: {e:?}"))),
        };
        if restyled {
            self.presence.unauthored = true;
            self.height_targets_dirty = true;
            self.mark_native_env_dirty();
            for id in self.preorder() {
                self.update(id, &mut batch);
            }
            self.emit_paragraphs(&mut batch);
        }
        let region_owed = self.env_invalidated_pending_region(&previous);
        let fold = exact_runner::Fold {
            posture: exact_runner::Posture::from_bits(posture),
            cols,
            rows,
        };
        match self.runner.set_fold(fold) {
            Ok(Some(receipt)) => self.commit_into(
                &[Timed {
                    at_ms: self.now_ms,
                    receipt,
                }],
                None,
                batch,
            ),
            Ok(None) if restyled || region_owed => {
                let error = self.layout(&mut batch).err();
                self.finish(batch, error)
            }
            Ok(None) => self.finish(batch, None),
            Err(e) => self.geometry_refused(Batch::new(), format!("segments: {e:?}"), None),
        }
    }
}

fn join_error(prior: Option<String>, next: String) -> String {
    match prior {
        Some(mut prior) => {
            prior.push_str("; ");
            prior.push_str(&next);
            prior
        }
        None => next,
    }
}

impl<D: exact_runner::DataSource> crate::Host<D> {
    /// Change only the control text part of the existing environment and relayout.
    pub fn set_control_text_styles(&mut self, styles: exact_kernel::ControlTextStyles) -> String {
        let env = self.runner.kernel().env();
        self.measuring_traits_changed(Some(crate::control_text::ControlFonts {
            styles,
            button_fonts: env.button_fonts,
            field_fonts: env.field_fonts,
            bar_item_font: env.bar_item_font,
        }))
    }
    /// The text engine's line boxes round to another scale (LLP 1008 §3):
    /// every paragraph is measured again, and the auto heights running
    /// transitions target with them.
    pub(crate) fn text_scale_changed(&mut self) -> String {
        self.presence.unauthored = true;
        self.height_targets_dirty = true;
        self.runner.kernel_mut().remeasure_text();
        let mut batch = Batch::new();
        let error = self.layout(&mut batch).err();
        self.finish(batch, error)
    }
    /// The traits text and symbols are measured under changed (a scale, a
    /// content size, legibility, an appearance), with the control fonts they
    /// give when the host has them: everything is laid out again whether or
    /// not a control reads those fonts, and the auto heights running
    /// transitions target are measured again.
    pub(crate) fn measuring_traits_changed(
        &mut self,
        fonts: Option<crate::control_text::ControlFonts>,
    ) -> String {
        let mut env = self.runner.kernel().env().clone();
        if let Some(fonts) = fonts {
            env.control_text_styles = Some(fonts.styles);
            env.button_fonts = fonts.button_fonts;
            env.field_fonts = fonts.field_fonts;
            env.bar_item_font = fonts.bar_item_font;
        }
        self.presence.unauthored = true;
        self.height_targets_dirty = true;
        let mut batch = Batch::new();
        let error = match self.runner.kernel_mut().set_env(env) {
            Ok(changed) => {
                if changed {
                    for id in self.preorder() {
                        self.update(id, &mut batch);
                    }
                    self.emit_paragraphs(&mut batch);
                }
                self.layout(&mut batch).err()
            }
            Err(e) => Some(format!("control fonts: {e:?}")),
        };
        self.finish(batch, error)
    }
}
