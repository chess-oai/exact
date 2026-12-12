//! The two lengths the presenter tells the host that no row of the tree
//! says: the root font size `rem` follows (LLP 1069.000 D3), and the
//! display's scale (LLP 1115.000 D10.3), the pixels a point this host draws
//! at, which a hairline (`-exact-hairline`) is one device pixel of. The
//! presenter says the scale at boot and whenever it changes
//! (`Presenter::resize_scaled`): a desktop's `EXACT_SCALE` (1 when unset),
//! the density an Android reader was told, a Windows window's scale factor.
use super::*;

/// Outcome of a viewport/window update against the runner and layout.
pub(crate) enum ViewOutcome {
    /// Nothing changed (no commit and no layout needed).
    Unchanged,
    /// Runner accepted the update; carries any post-commit layout error.
    Committed(Option<String>),
    /// Refused before commit; runner, basis, scale, and environment are unchanged.
    Refused(String),
}

impl ViewOutcome {
    pub(crate) fn into_error(self) -> Option<String> {
        match self {
            Self::Unchanged => None,
            Self::Committed(err) => err,
            Self::Refused(err) => Some(err),
        }
    }
}

impl<D: DataSource> Host<D> {
    pub(crate) fn canvas_performance_record(
        &mut self,
        name: &str,
        json: Option<&str>,
    ) -> Option<String> {
        let answer = self.runner.set_canvas_performance(name, json);
        self.told(answer, "canvas performance")
    }

    /// A live design batch or snapshot frame from the dev server (LLP 1121
    /// D13, stage 4), set in place in one commit: `None` when applied or
    /// already this build's design, else why not (`stale`: fetch the
    /// snapshot); whether the wide colour table refused a colour, which
    /// the presenter reports `unsupported` (LLP 1122 D4); and whether the
    /// session's role overrides moved (LLP 1121 stage 5): what was painted
    /// from them re-targets and is painted again.
    pub fn apply_live(&mut self, frame: &str) -> (Option<String>, bool, bool) {
        let Some(edit) = exact_runner::design::Edit::parse(frame) else {
            return (
                Some("live: not a forma batch or snapshot".into()),
                false,
                false,
            );
        };
        match self.runner.apply_live(&edit) {
            Ok(applied) => {
                // A scrub's frame shows with no transition (LLP 1121 D13).
                let _still = edit.scrub.is_some().then(exact_kernel::motion::still);
                let error = self.commit(
                    &[Timed {
                        at_ms: self.now_ms,
                        receipt: applied.receipt,
                    }],
                    None,
                );
                if applied.roles {
                    self.colors_changed(false);
                }
                (error, applied.full, applied.roles)
            }
            Err(exact_runner::LiveRefusal::Stale) => (Some("stale".into()), false, false),
            Err(exact_runner::LiveRefusal::Structure) => (Some("structure".into()), false, false),
            Err(exact_runner::LiveRefusal::Refused(why)) => {
                (Some(format!("refused: {why}")), false, false)
            }
        }
    }

    /// The root font size `rem` follows (LLP 1069.000 D3): a relayout in one
    /// commit, no resource asked again.
    pub fn set_root_font_size(&mut self, px: f64) -> Option<String> {
        match self.runner.set_root_font_size(px) {
            Ok(Some(receipt)) => {
                self.presence.unauthored = true;
                self.commit(
                    &[Timed {
                        at_ms: self.now_ms,
                        receipt,
                    }],
                    None,
                )
            }
            Ok(None) => None,
            Err(e) => Some(format!("root font size: {e:?}")),
        }
    }

    /// The safe-area insets (top, right, bottom, left; points) that
    /// `env(safe-area-inset-*)` and the session band resolve to, laid out again
    /// when a node reads them. Whether anything changed.
    pub fn set_safe_area(&mut self, [top, right, bottom, left]: [f32; 4]) -> Result<bool, String> {
        let before = self.runner.kernel().env();
        let before_band = self.runner.kernel().session_band();
        let band = [top, right, bottom, left];
        let env = before.with_insets(top, right, bottom, left);
        let mut restyled = self
            .runner
            .kernel_mut()
            .set_env(env)
            .map_err(|e| format!("safe area: {e:?}"))?;
        restyled |= self
            .runner
            .kernel_mut()
            .set_session_band(band)
            .map_err(|e| {
                let _ = self.runner.kernel_mut().set_env(before.clone());
                format!("safe area: {e:?}")
            })?;
        if band != [before.top, before.right, before.bottom, before.left] || band != before_band {
            self.safe_area.owner_snapshot = None;
            if self.navigation.bars.room.is_some() {
                restyled |= self.project_bars();
            }
        }
        match self
            .runner
            .refresh_geometry()
            .map_err(|e| format!("safe area: {e:?}"))?
        {
            Some(receipt) => {
                self.presence.unauthored |= restyled;
                match self.commit(
                    &[Timed {
                        at_ms: self.now_ms,
                        receipt,
                    }],
                    None,
                ) {
                    Some(error) => Err(error),
                    None => Ok(true),
                }
            }
            None if restyled => self.layout_unauthored().map(|_| true),
            None => Ok(false),
        }
    }

    /// What a window's change brings at once, each part when given: the
    /// viewport, the safe-area insets `env(safe-area-inset-*)` resolves to
    /// and the software keyboard's overlap, answered to `exactViewport()`'s
    /// readers in one commit with one layout (LLP 1039 D9), so no reader sees
    /// the keys without the viewport they shrank, or a rotation's insets
    /// with the size before it. The readers are asked whether or not a style
    /// reads the environment. Whether anything changed; a size given always
    /// lays out, as a resize does. A refused change leaves the kernel's
    /// environment as it was.
    pub fn set_view(
        &mut self,
        size: Option<(f32, f32)>,
        insets: Option<[f32; 4]>,
        keyboard: Option<f32>,
    ) -> Result<bool, String> {
        match self.set_window_view_at(size, None, insets, None, None, keyboard, None, None) {
            ViewOutcome::Unchanged => Ok(false),
            ViewOutcome::Committed(None) => Ok(true),
            ViewOutcome::Committed(Some(e)) | ViewOutcome::Refused(e) => Err(e),
        }
    }

    pub(crate) fn set_window_view(
        &mut self,
        size: Option<(f32, f32)>,
        insets: Option<[f32; 4]>,
        session_band: Option<[f32; 4]>,
        bar_safe: Option<([f32; 4], bool)>,
        keyboard: Option<f32>,
        segments: Option<(exact_runner::Fold, Vec<exact_kernel::Rect>)>,
    ) -> Result<bool, String> {
        match self.set_window_view_at(
            size,
            None,
            insets,
            session_band,
            bar_safe,
            keyboard,
            segments,
            None,
        ) {
            ViewOutcome::Unchanged => Ok(false),
            ViewOutcome::Committed(None) => Ok(true),
            ViewOutcome::Committed(Some(e)) | ViewOutcome::Refused(e) => Err(e),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_window_view_at(
        &mut self,
        size: Option<(f32, f32)>,
        scale: Option<f32>,
        insets: Option<[f32; 4]>,
        session_band: Option<[f32; 4]>,
        bar_safe: Option<([f32; 4], bool)>,
        keyboard: Option<f32>,
        segments: Option<(exact_runner::Fold, Vec<exact_kernel::Rect>)>,
        at_ms: Option<f64>,
    ) -> ViewOutcome {
        if let Some(s) = scale {
            if !s.is_finite() || s <= 0.0 {
                return ViewOutcome::Refused("display scale must be finite and positive".into());
            }
        }
        let before = self.runner.kernel().env();
        let before_session_band = self.runner.kernel().session_band();
        let mut restyled = false;
        if let Some([top, right, bottom, left]) = insets {
            let env = before.with_insets(top, right, bottom, left);
            restyled = match self.runner.kernel_mut().set_env(env) {
                Ok(changed) => changed,
                Err(e) => return ViewOutcome::Refused(format!("safe area: {e:?}")),
            };
            let band = session_band.unwrap_or([top, right, bottom, left]);
            restyled |= match self.runner.kernel_mut().set_session_band(band) {
                Ok(changed) => changed,
                Err(e) => {
                    let _ = self.runner.kernel_mut().set_env(before.clone());
                    return ViewOutcome::Refused(format!("safe area: {e:?}"));
                }
            };
        }
        let before_bars = (
            self.navigation.bars.window_safe,
            self.navigation.bars.whole_auto,
        );
        let safe_changed = if let Some((window_safe, whole_auto)) = bar_safe {
            let changed = self.navigation.bars.window_safe != Some(window_safe)
                || self.navigation.bars.whole_auto != whole_auto;
            self.navigation.bars.window_safe = Some(window_safe);
            self.navigation.bars.whole_auto = whole_auto;
            changed
        } else {
            false
        };
        let fold = segments.as_ref().map(|(fold, _)| *fold);
        if let Some((fold, rects)) = segments {
            let counts = u8::try_from(fold.cols)
                .ok()
                .zip(u8::try_from(fold.rows).ok());
            let updated = match counts {
                Some((cols, rows)) => self
                    .runner
                    .kernel_mut()
                    .set_segments(cols, rows, rects)
                    .map_err(|e| format!("segments: {e:?}")),
                None => Err(format!(
                    "segments: {}x{} is past the kernel's grid",
                    fold.cols, fold.rows
                )),
            };
            match updated {
                Ok(changed) => restyled |= changed,
                Err(error) => {
                    self.runner.kernel_mut().set_env(before.clone()).ok();
                    self.runner
                        .kernel_mut()
                        .set_session_band(before_session_band)
                        .ok();
                    (
                        self.navigation.bars.window_safe,
                        self.navigation.bars.whole_auto,
                    ) = before_bars;
                    return ViewOutcome::Refused(error);
                }
            }
        }
        let told = size.map(|(w, h)| (f64::from(w), f64::from(h)));
        let display = scale.map(|s| (self.runner.viewport().preferences.display_mode, Some(s)));
        let receipt = match self.commit_viewport_basis(size, |r| {
            r.set_view(told, keyboard.map(f64::from), fold, display, None)
        }) {
            Ok(receipt) => receipt,
            Err(e) => {
                let _ = self.runner.kernel_mut().set_env(before.clone());
                let _ = self
                    .runner
                    .kernel_mut()
                    .set_session_band(before_session_band);
                let _ = self.runner.kernel_mut().set_segments(
                    before.cols,
                    before.rows,
                    before.segments,
                );
                (
                    self.navigation.bars.window_safe,
                    self.navigation.bars.whole_auto,
                ) = before_bars;
                if restyled {
                    let _ = self.layout_unauthored();
                }
                return ViewOutcome::Refused(format!("viewport: {e:?}"));
            }
        };
        if let Some(size) = size {
            self.viewport = size;
            self.presence.snap = true;
        }
        if size.is_some()
            || scale.is_some()
            || insets.is_some()
            || session_band.is_some()
            || bar_safe.is_some()
            || keyboard.is_some()
            || fold.is_some()
        {
            self.safe_area.owner_snapshot = None;
        }
        if receipt.is_some() || size.is_some() || scale.is_some() || restyled {
            if let Some(t) = at_ms.filter(|t| t.is_finite()) {
                self.now_ms = t.max(self.now_ms);
            }
        }
        if let Some(receipt) = receipt {
            self.presence.unauthored |= restyled || (scale.is_some() && size.is_none());
            let at_ms = self.now_ms;
            return ViewOutcome::Committed(self.commit(&[Timed { at_ms, receipt }], None));
        }
        // A rotation can swap the cutout's side without changing the viewport
        // or producing a commit. A centered sheet's overlap also follows its width.
        if self.navigation.bars.room.is_some()
            && (size.is_some()
                || safe_changed
                || insets.is_some_and(|edges| {
                    edges != [before.top, before.right, before.bottom, before.left]
                }))
        {
            restyled |= self.project_bars();
        }
        if size.is_some() || scale.is_some() {
            let mut laid_out = self.layout().err();
            if laid_out.is_none()
                && self
                    .navigation
                    .bars
                    .authored_tablist
                    .is_some_and(|(id, was)| {
                        self.runner
                            .kernel()
                            .node(id)
                            .is_some_and(|n| n.frame != was)
                    })
                && self.project_bars()
            {
                laid_out = self.layout().err();
                if let Some((id, frame)) = &mut self.navigation.bars.authored_tablist {
                    if let Some(n) = self.runner.kernel().node(*id) {
                        *frame = n.frame;
                    }
                }
            }
            self.observe_layout();
            if self.restated_motion {
                self.present();
            }
            return ViewOutcome::Committed(laid_out);
        }
        match restyled {
            true => {
                let res = self.layout_unauthored().err();
                if let Some((id, frame)) = &mut self.navigation.bars.authored_tablist {
                    if let Some(n) = self.runner.kernel().node(*id) {
                        *frame = n.frame;
                    }
                }
                ViewOutcome::Committed(res)
            }
            false => ViewOutcome::Unchanged,
        }
    }

    /// Resize the viewport (and optionally update display scale atomically in one `set_view` call).
    pub(crate) fn resize_scaled_at(
        &mut self,
        width: f32,
        height: f32,
        scale: Option<f32>,
        at_ms: Option<f64>,
    ) -> ViewOutcome {
        if let Some(s) = scale {
            if !s.is_finite() || s <= 0.0 {
                return ViewOutcome::Refused("display scale must be finite and positive".into());
            }
        }
        let display = scale.map(|s| (self.runner.viewport().preferences.display_mode, Some(s)));
        let receipt = match self.commit_viewport_basis(Some((width, height)), |r| {
            r.set_view(
                Some((f64::from(width), f64::from(height))),
                None,
                None,
                display,
                None,
            )
        }) {
            Ok(receipt) => receipt,
            Err(e) => return ViewOutcome::Refused(format!("viewport: {e:?}")),
        };
        if let Some(t) = at_ms.filter(|t| t.is_finite()) {
            self.now_ms = t.max(self.now_ms);
        }
        ViewOutcome::Committed(self.fit_viewport_committed(width, height, receipt))
    }

    /// Publish the size, scale, display mode, full-screen state and title-bar area of one window frame.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn set_window_display(
        &mut self,
        width: f32,
        height: f32,
        scale: f32,
        mode: exact_runner::viewport::DisplayMode,
        fullscreen: bool,
        area: Option<exact_kernel::Rect>,
    ) -> Option<String> {
        self.set_window_display_at(width, height, scale, mode, fullscreen, area, None)
            .into_error()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_window_display_at(
        &mut self,
        width: f32,
        height: f32,
        scale: f32,
        mode: exact_runner::viewport::DisplayMode,
        fullscreen: bool,
        area: Option<exact_kernel::Rect>,
        at_ms: Option<f64>,
    ) -> ViewOutcome {
        if !scale.is_finite() || scale <= 0.0 {
            return ViewOutcome::Refused("display scale must be finite and positive".into());
        }
        let before = self.runner.kernel().env().titlebar_area;
        if before != area {
            let kernel = self.runner.kernel_mut();
            if let Err(error) = kernel.set_env(kernel.env().with_titlebar_area(area)) {
                return ViewOutcome::Refused(format!("title bar: {error:?}"));
            }
        }
        let receipt = self.commit_viewport_basis(Some((width, height)), |r| {
            r.set_view(
                Some((f64::from(width), f64::from(height))),
                None,
                None,
                Some((mode, Some(scale))),
                Some(fullscreen),
            )
        });
        let receipt = match receipt {
            Ok(receipt) => receipt,
            Err(e) => {
                if before != area {
                    let kernel = self.runner.kernel_mut();
                    kernel
                        .set_env(kernel.env().with_titlebar_area(before))
                        .expect("the previous title-bar area was valid");
                    let _ = self.layout_unauthored();
                }
                return ViewOutcome::Refused(format!("viewport: {e:?}"));
            }
        };
        if let Some(t) = at_ms.filter(|t| t.is_finite()) {
            self.now_ms = t.max(self.now_ms);
        }
        ViewOutcome::Committed(self.fit_viewport_committed(width, height, receipt))
    }

    pub(super) fn commit_viewport_basis<R, E>(
        &mut self,
        size: Option<(f32, f32)>,
        commit: impl FnOnce(&mut Runner<D>) -> Result<R, E>,
    ) -> Result<R, E> {
        let before = self.runner.kernel().viewport_basis();
        let had_restated = !self.runner.kernel().restated_is_empty();
        let next = size.filter(|&(w, h)| {
            w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 && before != (w, h)
        });
        if let Some((w, h)) = next {
            let owed = self
                .runner
                .kernel_mut()
                .set_viewport_basis(w, h)
                .expect("finite positive viewport basis is valid");
            debug_assert!(!owed, "set_viewport_basis must not owe layout");
        }
        let out = commit(&mut self.runner);
        if out.is_err() && next.is_some() {
            let k = self.runner.kernel_mut();
            let owed = k
                .set_viewport_basis(before.0, before.1)
                .expect("the previous viewport basis was valid");
            debug_assert!(!owed, "set_viewport_basis rollback must not owe layout");
            if !had_restated {
                let _ = k.take_restated();
            }
        }
        out
    }

    pub(super) fn fit_viewport(
        &mut self,
        width: f32,
        height: f32,
        receipt: Result<Option<exact_kernel::CommitReceipt>, exact_runner::RunnerError>,
    ) -> Option<String> {
        let receipt = match receipt {
            Ok(receipt) => receipt,
            Err(e) => return Some(format!("viewport: {e:?}")),
        };
        self.fit_viewport_committed(width, height, receipt)
    }

    fn fit_viewport_committed(
        &mut self,
        width: f32,
        height: f32,
        receipt: Option<exact_kernel::CommitReceipt>,
    ) -> Option<String> {
        // @ref LLP 1039 D2 — merge re-answer and relayout, once.
        self.viewport = (width, height);
        self.safe_area.owner_snapshot = None;
        self.presence.snap = true;
        if let Some(receipt) = receipt {
            return self.commit(
                &[Timed {
                    at_ms: self.now_ms,
                    receipt,
                }],
                None,
            );
        }
        let error = self.layout().err();
        self.observe_layout();
        if self.restated_motion {
            self.present();
        }
        error
    }

    /// Tell the runner the display's scale: a relayout in one commit where a
    /// row is a hairline, nothing where none is.
    pub fn set_display_scale(&mut self, scale: f64) -> Option<String> {
        match self.runner.set_display_scale(scale) {
            Ok(Some(receipt)) => {
                self.presence.unauthored = true;
                self.commit(
                    &[Timed {
                        at_ms: self.now_ms,
                        receipt,
                    }],
                    None,
                )
            }
            Ok(None) => None,
            Err(e) => Some(format!("display scale: {e:?}")),
        }
    }

    /// App modes (LLP 1121 D5, the agent's `prefer mode`): the window's
    /// slice set again in one commit, which paints.
    pub fn set_modes(&mut self, pins: &[(&str, &str)]) -> Option<String> {
        match self.runner.set_modes(pins) {
            Ok(Some(receipt)) => self.commit(
                &[Timed {
                    at_ms: self.now_ms,
                    receipt,
                }],
                None,
            ),
            Ok(None) => None,
            Err(e) => Some(format!("mode: {e:?}")),
        }
    }
}
