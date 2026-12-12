//! The desktop window's borderless presentation (LLP 1069.010, LLP 1039 D7).
use exact_kernel::Rect;
use exact_painted::Presenter;
use exact_runner::{viewport::DisplayMode, DataSource};

/// The native window's borderless presentation state and current monitor rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Observation {
    /// Not minimized, not maximized, and carrying neither `WS_CAPTION` nor `WS_THICKFRAME`.
    pub(crate) borderless: bool,
    /// Outer window bounds match the current monitor's full rectangle (`rcMonitor`).
    pub(crate) matches_monitor: bool,
    /// Full rectangle (`rcMonitor`) of the window's current monitor when borderless.
    pub(crate) monitor: Option<[i32; 4]>,
    /// Minimized (`IsIconic`), so the live window frame cannot confirm full screen.
    pub(crate) minimized: bool,
}

impl Observation {
    pub(crate) const fn confirmed(self) -> bool {
        self.borderless && self.matches_monitor
    }
}

pub(crate) trait Platform {
    type Placement: Copy;
    fn unavailable(&self) -> Option<&'static str>;
    fn capture(&self) -> Result<Option<Self::Placement>, String>;
    /// Enter borderless full screen on `target` (`rcMonitor`), or the window's current monitor,
    /// returning the resolved target monitor's rectangle.
    fn enter(&self, target: Option<[i32; 4]>) -> Result<[i32; 4], String>;
    /// Resize and move an already-borderless window to `target`, or its current monitor,
    /// returning the resolved target monitor's rectangle.
    fn refit(&self, target: Option<[i32; 4]>) -> Result<[i32; 4], String>;
    fn leave(&self, placement: Self::Placement) -> Result<(), String>;
    fn observation(&self) -> Result<Observation, String>;
}

/// What triggered a viewport publication check (LLP 1123 D6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UpdateSource {
    /// A Contract command, boot, hide, or programmatic show: never renews the budget.
    Command,
    /// An independently observed window or display event: renews unless a command caused it.
    External,
    /// A display geometry change (`WM_DISPLAYCHANGE`): refits active full screen and renews
    /// unless a command caused it.
    DisplayChange,
    /// Pre-paint sync: renews only when the native client size or scale changed independently.
    Draw,
}

/// Snapshot of the native window frame to publish to the presenter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowFrame {
    pub(crate) pixel_size: (u32, u32),
    pub(crate) scale: f64,
    pub(crate) minimized: bool,
    pub(crate) overlay: bool,
    pub(crate) measured_area: Option<Rect>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Command,
    External,
}

struct ObserveOutcome {
    confirmed: bool,
    error: Option<(Source, String)>,
    deferred_command_exit: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Windowed,
    Entered,
    Restoring,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ExitRollback<P> {
    placement: P,
    monitor: Option<[i32; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transition<P> {
    Enter,
    Exit(ExitRollback<P>),
}

/// Outcome of synchronizing the presenter with the native window before a paint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DrawFit {
    /// Presenter matches the current frame; `Some(scale)` when it changed.
    Ready(Option<f64>),
    /// Contract refused the viewport update (already journaled); skip painting this frame so the
    /// session stays alive until state or frame changes.
    Refused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RefusedDraw {
    pixel_size: (u32, u32),
    scale_bits: u64,
    minimized: bool,
    overlay: bool,
    measured_area: Option<[u32; 4]>,
    confirmed: bool,
    work_revision: u64,
    generation: u64,
}

impl RefusedDraw {
    fn of<D: DataSource>(frame: WindowFrame, confirmed: bool, p: &Presenter<D>) -> Self {
        let runner = p.host().runner();
        Self {
            pixel_size: frame.pixel_size,
            scale_bits: frame.scale.to_bits(),
            minimized: frame.minimized,
            overlay: frame.overlay,
            measured_area: frame.measured_area.map(|r| {
                [
                    r.x.to_bits(),
                    r.y.to_bits(),
                    r.width.to_bits(),
                    r.height.to_bits(),
                ]
            }),
            confirmed,
            work_revision: runner.work_revision(),
            generation: runner.generation(),
        }
    }

    fn matches_runner<D: DataSource>(&self, p: &Presenter<D>) -> bool {
        let runner = p.host().runner();
        self.work_revision == runner.work_revision() && self.generation == runner.generation()
    }
}

impl<P> Transition<P> {
    const fn command(&self) -> &'static str {
        match self {
            Self::Enter => "requestFullscreen",
            Self::Exit(_) => "exitFullscreen",
        }
    }

    const fn rollback_target(&self) -> &'static str {
        match self {
            Self::Enter => "the window",
            Self::Exit(_) => "full screen",
        }
    }
}

pub(crate) struct Fullscreen<P> {
    phase: Phase,
    placement: Option<P>,
    monitor: Option<[i32; 4]>,
    available: bool,
    confirmed: bool,
    /// Confirmed observation preserved while minimized, for agent `state.windows[].fullScreen`.
    visible_confirmed: bool,
    probe: bool,
    restore_source: Source,
    /// A Contract command changed the window frame and has not been published yet.
    command_pending: bool,
    /// A command-initiated enter or exit whose viewport update has not yet committed to Contract.
    pending_transition: Option<Transition<P>>,
    /// The last `(frame, confirmed, runner)` refused on `Draw`, to avoid spin or journal spam.
    refused_draw: Option<RefusedDraw>,
}

impl<P: Copy> Fullscreen<P> {
    pub(crate) const fn new() -> Self {
        Self {
            phase: Phase::Windowed,
            placement: None,
            monitor: None,
            available: false,
            confirmed: false,
            visible_confirmed: false,
            probe: false,
            restore_source: Source::Command,
            command_pending: false,
            pending_transition: None,
            refused_draw: None,
        }
    }

    pub(crate) fn exclude_probe(&mut self, probe: bool) {
        debug_assert!(self.placement.is_none());
        self.probe = probe;
    }

    pub(crate) fn confirmed(&self) -> bool {
        self.confirmed
    }

    /// Confirmed full-screen observation for agent state, preserving the last visible observation
    /// while the window is minimized.
    pub(crate) fn reported_fullscreen(&self) -> bool {
        self.visible_confirmed
    }

    pub(crate) fn has_pending_transition(&self) -> bool {
        self.pending_transition.is_some()
    }

    pub(crate) fn has_refused_draw(&self) -> bool {
        self.refused_draw.is_some()
    }

    fn record(&mut self, obs: Observation) {
        debug_assert!(!(obs.minimized && obs.confirmed()));
        self.confirmed = obs.confirmed();
        if !obs.minimized {
            self.visible_confirmed = self.confirmed;
        }
    }

    fn clear_pending_exit(&mut self) {
        if matches!(self.pending_transition, Some(Transition::Exit(_))) {
            self.pending_transition = None;
        }
    }

    fn clear_pending_enter(&mut self) {
        if matches!(self.pending_transition, Some(Transition::Enter)) {
            self.pending_transition = None;
        }
    }

    fn set_pending_exit(&mut self, exit: Option<ExitRollback<P>>) {
        self.clear_pending_enter();
        if let Some(exit) = exit {
            if !matches!(self.pending_transition, Some(Transition::Exit(_))) {
                self.pending_transition = Some(Transition::Exit(exit));
            }
        }
    }

    fn settle_pending(&mut self, committed_fullscreen: bool) {
        let settled = match self.pending_transition {
            Some(Transition::Enter) => committed_fullscreen,
            Some(Transition::Exit(_)) => !committed_fullscreen,
            None => false,
        };
        if settled {
            self.pending_transition = None;
        }
    }

    /// Whether a refused pre-paint viewport commit still matches the presenter's current state.
    pub(crate) fn draw_refused<D: DataSource>(&self, p: &Presenter<D>) -> bool {
        self.refused_draw
            .is_some_and(|refused| refused.matches_runner(p))
    }

    /// Enter or leave full screen. Returns `Ok(true)` when this call transitioned the native
    /// window's full-screen presentation.
    pub(crate) fn set(
        &mut self,
        window: &impl Platform<Placement = P>,
        enter: bool,
    ) -> Result<bool, String> {
        if self.probe {
            return if enter {
                Err("the window opened in the full-screen frame probe".into())
            } else {
                Ok(false)
            };
        }
        if !enter {
            let was_active = self.phase != Phase::Windowed || window.observation()?.confirmed();
            if was_active {
                self.restore(window, Source::Command)?;
                return Ok(self.phase == Phase::Windowed);
            }
            return Ok(false);
        }
        if let Some(reason) = window.unavailable() {
            return Err(reason.into());
        }
        let obs = window.observation()?;
        if obs.confirmed() {
            self.phase = Phase::Entered;
            self.record(obs);
            self.monitor = obs.monitor;
            self.clear_pending_exit();
            return Ok(false);
        }
        let was_restoring = self.phase == Phase::Restoring;
        if matches!(self.phase, Phase::Restoring | Phase::Entered) {
            self.restore(window, Source::Command)?;
        }
        if !was_restoring || self.placement.is_none() {
            self.placement = window.capture()?.or(self.placement);
        }
        if self.placement.is_none() {
            return Err("the window has no saved windowed placement".into());
        }
        self.phase = Phase::Entered;
        self.command_pending = true;
        match Self::enter_confirmed(window, None) {
            Ok(monitor) => {
                self.confirmed = true;
                self.visible_confirmed = true;
                self.monitor = monitor;
                self.clear_pending_exit();
                Ok(true)
            }
            Err(error) => Err(match self.restore(window, Source::Command) {
                Ok(()) => error,
                Err(restore) => {
                    if let Ok(obs) = window.observation() {
                        self.record(obs);
                    }
                    format!("{error}; restoring the window failed: {restore}")
                }
            }),
        }
    }

    #[cfg(test)]
    pub(crate) fn observe(
        &mut self,
        window: &impl Platform<Placement = P>,
        display_changed: bool,
    ) -> Result<(bool, Option<String>), String> {
        self.observe_inner(window, display_changed, true)
            .map(|outcome| (outcome.confirmed, outcome.error.map(|(_, error)| error)))
    }

    fn observe_inner(
        &mut self,
        window: &impl Platform<Placement = P>,
        display_changed: bool,
        capture_windowed: bool,
    ) -> Result<ObserveOutcome, String> {
        if self.probe {
            return Ok(ObserveOutcome {
                confirmed: false,
                error: None,
                deferred_command_exit: false,
            });
        }
        let obs = window.observation()?;
        self.record(obs);
        let available = window.unavailable().is_none();
        let was_available = std::mem::replace(&mut self.available, available);
        let mut error = None;
        let mut deferred_command_exit = false;
        match self.phase {
            Phase::Windowed if self.confirmed => {
                self.phase = Phase::Entered;
                self.monitor = obs.monitor;
                self.command_pending = false;
                self.clear_pending_exit();
            }
            Phase::Windowed if available && capture_windowed => {
                self.placement = window.capture()?.or(self.placement);
            }
            Phase::Entered if self.confirmed => {
                self.monitor = obs.monitor;
            }
            Phase::Entered if available && !self.confirmed => {
                // Keep an active borderless window in full screen when its monitor geometry
                // changes, instead of treating the temporary bounds mismatch as a user exit.
                let monitor_changed = obs.borderless
                    && (display_changed || (obs.monitor.is_some() && obs.monitor != self.monitor));
                if monitor_changed {
                    let refit = window.refit(None).and_then(|expected| {
                        let next = window.observation()?;
                        (next.confirmed() && next.monitor == Some(expected))
                            .then_some(next.monitor)
                            .ok_or_else(|| "Windows did not refit the full-screen frame".into())
                    });
                    match refit {
                        Ok(monitor) => {
                            self.monitor = monitor;
                            self.confirmed = true;
                            self.visible_confirmed = true;
                            self.command_pending = false;
                        }
                        Err(refit_error) => {
                            let message = match self.restore(window, Source::External) {
                                Ok(()) => refit_error,
                                Err(restore) => {
                                    format!("{refit_error}; restoring the window failed: {restore}")
                                }
                            };
                            error = Some((Source::External, message));
                            self.record(window.observation()?);
                            self.command_pending = false;
                        }
                    }
                } else {
                    error = self
                        .restore(window, Source::External)
                        .err()
                        .map(|message| (Source::External, message));
                    self.record(window.observation()?);
                    self.command_pending = false;
                }
            }
            Phase::Restoring if available && !was_available => {
                let source = self.restore_source;
                error = self
                    .restore(window, source)
                    .err()
                    .map(|message| (source, message));
                self.record(window.observation()?);
                deferred_command_exit = source == Source::Command && !self.confirmed;
            }
            _ => {}
        }
        Ok(ObserveOutcome {
            confirmed: self.confirmed,
            error,
            deferred_command_exit,
        })
    }

    fn enter_confirmed(
        window: &impl Platform<Placement = P>,
        target: Option<[i32; 4]>,
    ) -> Result<Option<[i32; 4]>, String> {
        let (expected, next) = if window.observation()?.borderless {
            let expected = window.refit(target)?;
            (expected, window.observation()?)
        } else {
            let mut expected = window.enter(target)?;
            let mut next = window.observation()?;
            if next.borderless && (!next.matches_monitor || next.monitor != Some(expected)) {
                expected = window.refit(Some(expected))?;
                next = window.observation()?;
            }
            (expected, next)
        };
        (next.confirmed() && next.monitor == Some(expected))
            .then_some(next.monitor)
            .ok_or_else(|| "Windows did not apply the full-screen frame".into())
    }

    /// Undo a native full-screen transition whose viewport publication was refused so the
    /// native window and Contract never disagree.
    fn rollback(
        &mut self,
        window: &impl Platform<Placement = P>,
        transition: Transition<P>,
    ) -> Result<(), String> {
        match transition {
            Transition::Enter => {
                let result = self.restore(window, Source::Command);
                if let Ok(obs) = window.observation() {
                    self.record(obs);
                }
                if result.is_ok() && self.phase == Phase::Windowed {
                    self.command_pending = false;
                }
                result
            }
            Transition::Exit(exit) => {
                self.placement = Some(exit.placement);
                if let Some(reason) = window.unavailable() {
                    if let Ok(obs) = window.observation() {
                        self.record(obs);
                    }
                    return Err(reason.into());
                }
                match Self::enter_confirmed(window, exit.monitor) {
                    Ok(monitor) => {
                        self.phase = Phase::Entered;
                        self.monitor = monitor;
                        self.confirmed = true;
                        self.visible_confirmed = true;
                        self.available = true;
                        self.command_pending = false;
                        Ok(())
                    }
                    Err(error) => {
                        if let Ok(obs) = window.observation() {
                            self.record(obs);
                            if obs.borderless {
                                self.phase = Phase::Entered;
                                self.monitor = obs.monitor;
                            }
                        }
                        self.command_pending = false;
                        Err(error)
                    }
                }
            }
        }
    }

    /// Apply an optional full-screen command, observe native state, and publish the viewport.
    /// A command transition commits only when both the native window change and its viewport
    /// publication succeed; on publication refusal, roll back the native window (retaining
    /// saved placement and targeting the prior full-screen monitor on exit) and journal
    /// `{requestFullscreen|exitFullscreen} refused`.
    /// Returns `true` when a refused transition rolled back.
    pub(crate) fn sync<D: DataSource>(
        &mut self,
        window: &impl Platform<Placement = P>,
        presenter: &mut Presenter<D>,
        request: Option<bool>,
        concealed: bool,
        source: UpdateSource,
        mut publish: impl FnMut(&mut Self, &mut Presenter<D>, UpdateSource) -> Result<(), String>,
    ) -> bool {
        debug_assert!(request.is_none() || source == UpdateSource::Command);
        let published_fullscreen = presenter.host().runner().viewport().preferences.fullscreen;
        let prior_placement = self.placement;
        let prior_monitor = window
            .observation()
            .ok()
            .and_then(|obs| obs.monitor)
            .or(self.monitor);
        let exit_rollback = published_fullscreen
            .then(|| {
                prior_placement.map(|placement| ExitRollback {
                    placement,
                    monitor: prior_monitor,
                })
            })
            .flatten();
        let mut command_exited = false;
        if let Some(enter) = request {
            let result = if enter && concealed {
                Err("the window is hidden".into())
            } else {
                self.set(window, enter)
            };
            match result {
                Ok(true) => {
                    if enter {
                        self.pending_transition =
                            (!published_fullscreen).then_some(Transition::Enter);
                    } else {
                        command_exited = true;
                        self.set_pending_exit(exit_rollback);
                    }
                }
                Ok(false) => {
                    if enter {
                        self.clear_pending_exit();
                    } else if self.phase == Phase::Windowed {
                        self.clear_pending_enter();
                    }
                }
                Err(error) => {
                    let name = if enter {
                        "requestFullscreen"
                    } else {
                        "exitFullscreen"
                    };
                    presenter.host_mut().log(format!("{name} refused: {error}"));
                    if !enter && window.observation().is_ok_and(|obs| !obs.confirmed()) {
                        command_exited = true;
                        self.set_pending_exit(exit_rollback);
                    }
                }
            }
        }
        // Hold the saved windowed placement until a pending exit's publication succeeds.
        match self.observe_inner(
            window,
            source == UpdateSource::DisplayChange,
            !matches!(self.pending_transition, Some(Transition::Exit(_))),
        ) {
            Err(error) => {
                presenter.host_mut().log(format!("full screen: {error}"));
            }
            Ok(outcome) => {
                if let Some((origin, error)) = outcome.error {
                    let message = match origin {
                        Source::Command => format!("exitFullscreen refused: {error}"),
                        Source::External => format!("full screen: {error}"),
                    };
                    presenter.host_mut().log(message);
                }
                if outcome.deferred_command_exit && !command_exited {
                    self.set_pending_exit(exit_rollback);
                }
            }
        }
        if self.confirmed {
            self.clear_pending_exit();
        } else if self.phase == Phase::Windowed {
            self.clear_pending_enter();
        }
        let had_pending_exit = matches!(self.pending_transition, Some(Transition::Exit(_)));
        if let Err(error) = publish(self, presenter, source) {
            let now_fullscreen = presenter.host().runner().viewport().preferences.fullscreen;
            let transition = match self.pending_transition {
                Some(Transition::Enter) if !now_fullscreen && self.phase != Phase::Windowed => {
                    self.pending_transition.take()
                }
                Some(Transition::Exit(_)) if now_fullscreen && !self.confirmed => {
                    self.pending_transition.take()
                }
                _ => None,
            };
            let Some(transition) = transition else {
                self.settle_pending(now_fullscreen);
                presenter
                    .host_mut()
                    .log(format!("window viewport: {error}"));
                return false;
            };
            let rollback = self.rollback(window, transition);
            let command = transition.command();
            let target = transition.rollback_target();
            let message = match &rollback {
                Ok(()) => format!("{command} refused: {error}"),
                Err(restore) => {
                    format!("{command} refused: {error}; restoring {target} failed: {restore}")
                }
            };
            presenter.host_mut().log(message);
            if rollback.is_ok() {
                if let Err(refit) = publish(self, presenter, UpdateSource::Command) {
                    presenter
                        .host_mut()
                        .log(format!("window viewport: {refit}"));
                }
                return true;
            }
            return false;
        }
        let now_fullscreen = presenter.host().runner().viewport().preferences.fullscreen;
        self.settle_pending(now_fullscreen);
        if had_pending_exit
            && !now_fullscreen
            && self.phase == Phase::Windowed
            && window.unavailable().is_none()
        {
            if let Ok(Some(captured)) = window.capture() {
                self.placement = Some(captured);
            }
        }
        false
    }

    /// Synchronize the presenter with the native window right before a paint. A refused viewport
    /// commit is journaled once per unchanged `(frame, confirmed, runner)` state and skipped so
    /// redraws never terminate the session.
    pub(crate) fn publish_draw<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        now: f64,
        current_scale: f64,
        frame: WindowFrame,
    ) -> DrawFit {
        let before = RefusedDraw::of(frame, self.confirmed, p);
        if self.refused_draw == Some(before) {
            return DrawFit::Refused;
        }
        match self.publish_display(p, now, current_scale, frame, UpdateSource::Draw) {
            Ok(changed) => DrawFit::Ready(changed),
            Err(error) => {
                p.host_mut().log(format!("window viewport: {error}"));
                self.refused_draw = Some(RefusedDraw::of(frame, self.confirmed, p));
                DrawFit::Refused
            }
        }
    }

    /// Publish a changed non-minimized window frame in one presenter update, returning the new
    /// display scale when anything changed. While minimized or empty, keep the last published
    /// mode, title-bar area, scale and viewport in place until the window returns.
    pub(crate) fn publish_display<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        now: f64,
        current_scale: f64,
        frame: WindowFrame,
        source: UpdateSource,
    ) -> Result<Option<f64>, String> {
        if frame.minimized || frame.pixel_size.0 == 0 || frame.pixel_size.1 == 0 {
            return Ok(None);
        }
        let scale = frame.scale as f32;
        if !scale.is_finite() || scale <= 0.0 {
            return Err("display scale must be finite and positive".into());
        }
        let viewport = (
            frame.pixel_size.0 as f32 / scale,
            frame.pixel_size.1 as f32 / scale,
        );
        let mode = display_mode(self.confirmed, frame.overlay);
        let area = titlebar_area(self.confirmed, frame.overlay, frame.measured_area);
        let runner = p.host().runner();
        let extent_changed = current_scale != frame.scale || p.viewport() != viewport;
        let display_changed = runner.viewport().preferences.display_mode != mode
            || runner.viewport().preferences.fullscreen != self.confirmed
            || runner.kernel().env().titlebar_area != area;
        if !display_changed && !extent_changed {
            self.command_pending = false;
            self.refused_draw = None;
            self.settle_pending(self.confirmed);
            return Ok(None);
        }
        let person = !self.command_pending
            && match source {
                UpdateSource::Command => false,
                UpdateSource::External | UpdateSource::DisplayChange => true,
                UpdateSource::Draw => extent_changed,
            };
        let error = if person {
            p.person_window_display(now, viewport, scale, mode, self.confirmed, area)
        } else {
            p.set_window_display(viewport, scale, mode, self.confirmed, area)
        };
        if let Some(error) = error {
            if viewport_committed(p, viewport, scale, mode, self.confirmed, area) {
                p.host_mut().log(format!("window viewport: {error}"));
                self.command_pending = false;
                self.refused_draw = None;
                self.settle_pending(self.confirmed);
                return Ok((p.viewport() == viewport).then_some(frame.scale));
            }
            return Err(error);
        }
        self.command_pending = false;
        self.refused_draw = None;
        self.settle_pending(self.confirmed);
        Ok(Some(frame.scale))
    }

    fn restore(
        &mut self,
        window: &impl Platform<Placement = P>,
        source: Source,
    ) -> Result<(), String> {
        self.phase = Phase::Restoring;
        self.restore_source = source;
        self.available = window.unavailable().is_none();
        // Applying placement can show a hidden window or unminimize it.
        if self.available {
            if source == Source::Command {
                self.command_pending = true;
            }
            window.leave(
                self.placement
                    .ok_or("the window has no saved windowed placement")?,
            )?;
            self.phase = Phase::Windowed;
            self.monitor = None;
            self.confirmed = false;
            self.visible_confirmed = false;
        }
        Ok(())
    }
}

fn viewport_committed<D: DataSource>(
    p: &Presenter<D>,
    viewport: (f32, f32),
    scale: f32,
    mode: DisplayMode,
    fullscreen: bool,
    area: Option<Rect>,
) -> bool {
    let runner = p.host().runner();
    let vp = runner.viewport();
    vp.width == f64::from(viewport.0)
        && vp.height == f64::from(viewport.1)
        && vp.device_pixel_ratio == Some(f64::from(scale))
        && vp.preferences.display_mode == mode
        && vp.preferences.fullscreen == fullscreen
        && runner.kernel().env().titlebar_area == area
}

pub(crate) fn display_mode(fullscreen: bool, overlay: bool) -> DisplayMode {
    match (fullscreen, overlay) {
        (true, _) => DisplayMode::Fullscreen,
        (false, true) => DisplayMode::WindowControlsOverlay,
        (false, false) => DisplayMode::Standalone,
    }
}

/// An enabled overlay reports a zero title-bar area while full screen hides the caption
/// (LLP 1039 D8); a window without an enabled overlay keeps the area undefined.
pub(crate) fn titlebar_area(
    fullscreen: bool,
    overlay: bool,
    measured: Option<Rect>,
) -> Option<Rect> {
    if !overlay {
        None
    } else if fullscreen {
        Some(Rect::default())
    } else {
        measured
    }
}

/// Capture the restored windowed client extent in CSS pixels from the live client size (when
/// normal) or from `rcNormalPosition` minus the normal frame margins (when maximized).
pub(crate) fn captured_client_logical(
    normal_rect: [i32; 4],
    client_px: Option<[i32; 2]>,
    margins: [i32; 4],
    dpi: u32,
) -> Option<(f64, f64)> {
    if dpi == 0 {
        return None;
    }
    let [width, height] = client_px.unwrap_or_else(|| {
        [
            (normal_rect[2] - normal_rect[0]) - (margins[0] + margins[2]),
            (normal_rect[3] - normal_rect[1]) - (margins[1] + margins[3]),
        ]
    });
    if width <= 0 || height <= 0 {
        return None;
    }
    let scale = f64::from(dpi) / 96.0;
    Some((f64::from(width) / scale, f64::from(height) / scale))
}

/// Convert a monitor's screen work area into `WINDOWPLACEMENT` workspace coordinates.
pub(crate) fn workspace_work_area(monitor: [i32; 4], work: [i32; 4]) -> [i32; 4] {
    screen_to_workspace_rect(work, monitor, work)
}

/// Convert a `WINDOWPLACEMENT` workspace rectangle into screen coordinates on its monitor.
pub(crate) fn workspace_to_screen_rect(
    workspace: [i32; 4],
    monitor: [i32; 4],
    work: [i32; 4],
) -> [i32; 4] {
    let dx = work[0] - monitor[0];
    let dy = work[1] - monitor[1];
    [
        workspace[0].saturating_add(dx),
        workspace[1].saturating_add(dy),
        workspace[2].saturating_add(dx),
        workspace[3].saturating_add(dy),
    ]
}

/// Convert a screen rectangle into `WINDOWPLACEMENT` workspace coordinates on its monitor.
pub(crate) fn screen_to_workspace_rect(
    screen: [i32; 4],
    monitor: [i32; 4],
    work: [i32; 4],
) -> [i32; 4] {
    let dx = work[0] - monitor[0];
    let dy = work[1] - monitor[1];
    [
        screen[0].saturating_sub(dx),
        screen[1].saturating_sub(dy),
        screen[2].saturating_sub(dx),
        screen[3].saturating_sub(dy),
    ]
}

/// Resolve a window's normal outer bounds in screen coordinates: normal windows report them
/// directly in `window_rect`, while maximized/minimized non-tool windows convert
/// `normal_workspace` from workspace coordinates using the monitor's `(rcWork - rcMonitor)` offset.
pub(crate) fn captured_normal_screen(
    normal_workspace: [i32; 4],
    window_rect: [i32; 4],
    normal_state: bool,
    tool_window: bool,
    monitor: Option<([i32; 4], [i32; 4])>,
) -> [i32; 4] {
    if normal_state {
        return window_rect;
    }
    if tool_window {
        return normal_workspace;
    }
    match monitor {
        Some((mon, work)) => workspace_to_screen_rect(normal_workspace, mon, work),
        None => normal_workspace,
    }
}

/// Reconstruct `WINDOWPLACEMENT.rcNormalPosition` (workspace coordinates) from screen-space normal
/// bounds and the destination monitor's screen bounds and work area.
#[allow(clippy::too_many_arguments)]
pub(crate) fn restored_workspace_normal_rect(
    saved_workspace: [i32; 4],
    saved_screen: [i32; 4],
    captured_dpi: u32,
    client_logical: Option<(f64, f64)>,
    dst_dpi: u32,
    dst_margins: [i32; 4],
    dst_monitor: [i32; 4],
    dst_work: [i32; 4],
    min_size: (f32, f32),
    tool_window: bool,
) -> [i32; 4] {
    if dst_dpi == 0 || captured_dpi == 0 || dst_dpi == captured_dpi || client_logical.is_none() {
        return saved_workspace;
    }
    let screen = restored_normal_rect(
        saved_screen,
        captured_dpi,
        client_logical,
        dst_dpi,
        dst_margins,
        Some(dst_work),
        min_size,
    );
    if tool_window {
        screen
    } else {
        screen_to_workspace_rect(screen, dst_monitor, dst_work)
    }
}

/// Reconstruct `WINDOWPLACEMENT.rcNormalPosition` at `dst_dpi` so the restored windowed client
/// preserves its logical CSS size after a display-scale change in full screen.
pub(crate) fn restored_normal_rect(
    saved_normal: [i32; 4],
    captured_dpi: u32,
    client_logical: Option<(f64, f64)>,
    dst_dpi: u32,
    dst_margins: [i32; 4],
    dst_work: Option<[i32; 4]>,
    min_size: (f32, f32),
) -> [i32; 4] {
    if dst_dpi == 0 || captured_dpi == 0 || dst_dpi == captured_dpi {
        return saved_normal;
    }
    let Some((logical_w, logical_h)) = client_logical else {
        return saved_normal;
    };
    let scale = f64::from(dst_dpi) / 96.0;
    let client_w = (logical_w * scale).round().max(1.0) as i32;
    let client_h = (logical_h * scale).round().max(1.0) as i32;
    let outer_w = client_w
        .saturating_add(dst_margins[0])
        .saturating_add(dst_margins[2]);
    let outer_h = client_h
        .saturating_add(dst_margins[1])
        .saturating_add(dst_margins[3]);
    let rect = [
        saved_normal[0],
        saved_normal[1],
        saved_normal[0].saturating_add(outer_w),
        saved_normal[1].saturating_add(outer_h),
    ];
    let Some(work) = dst_work else {
        return rect;
    };
    let min_outer = (
        (f64::from(min_size.0) * scale).ceil() as i32 + dst_margins[0] + dst_margins[2],
        (f64::from(min_size.1) * scale).ceil() as i32 + dst_margins[1] + dst_margins[3],
    );
    crate::placement::fit_rect(rect, work, min_outer)
}

#[cfg(windows)]
pub(crate) mod native {
    use super::*;
    use windows_sys::Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, HMONITOR, MONITORINFO,
            MONITOR_DEFAULTTONEAREST,
        },
        UI::{
            HiDpi::{
                AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI,
            },
            WindowsAndMessaging::{
                GetWindowInfo, GetWindowPlacement, IsZoomed, SetWindowLongW, SetWindowPlacement,
                SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                SWP_NOZORDER, SW_SHOWMAXIMIZED, WINDOWINFO, WINDOWPLACEMENT, WS_CAPTION,
                WS_EX_TOOLWINDOW, WS_MAXIMIZE, WS_MINIMIZE, WS_OVERLAPPEDWINDOW, WS_POPUP,
                WS_THICKFRAME,
            },
        },
    };
    use winit::{
        monitor::MonitorHandle,
        platform::windows::MonitorHandleExtWindows,
        raw_window_handle::{HasWindowHandle, RawWindowHandle},
        window::{Fullscreen as Mode, Window},
    };

    pub(crate) struct NativeWindow<'a> {
        window: &'a Window,
        hwnd: HWND,
        hiding: bool,
        overlay_frame: bool,
        min_size: (f32, f32),
    }

    #[derive(Clone, Copy)]
    pub(crate) struct Placement {
        bounds: WINDOWPLACEMENT,
        normal_screen: [i32; 4],
        frame_style: u32,
        captured_dpi: u32,
        client_logical: Option<(f64, f64)>,
    }

    const FRAME_STYLE: u32 = WS_OVERLAPPEDWINDOW | WS_POPUP;

    fn rect_array(rect: RECT) -> [i32; 4] {
        [rect.left, rect.top, rect.right, rect.bottom]
    }

    impl<'a> NativeWindow<'a> {
        pub(crate) fn new(
            window: &'a Window,
            hiding: bool,
            overlay_frame: bool,
            min_size: (f32, f32),
        ) -> Option<Self> {
            let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
                return None;
            };
            Some(Self {
                window,
                hwnd: handle.hwnd.get() as HWND,
                hiding,
                overlay_frame,
                min_size,
            })
        }

        fn info(&self) -> Result<WINDOWINFO, String> {
            let mut info = WINDOWINFO {
                cbSize: size_of::<WINDOWINFO>() as u32,
                ..Default::default()
            };
            check(unsafe { GetWindowInfo(self.hwnd, &mut info) }).map(|()| info)
        }

        fn monitor_bounds(&self) -> Result<([i32; 4], [i32; 4]), String> {
            let monitor = unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) };
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            check(unsafe { GetMonitorInfoW(monitor, &mut info) })?;
            Ok((rect_array(info.rcMonitor), rect_array(info.rcWork)))
        }

        fn monitor_rect(&self) -> Result<[i32; 4], String> {
            self.monitor_bounds().map(|(monitor, _)| monitor)
        }

        fn margins(&self, style: u32, ex_style: u32, dpi: u32) -> Option<[i32; 4]> {
            if dpi == 0 {
                return None;
            }
            let normal_style = style & !(WS_MAXIMIZE | WS_MINIMIZE);
            let mut rect = RECT::default();
            if unsafe { AdjustWindowRectExForDpi(&mut rect, normal_style, 0, ex_style, dpi) } == 0 {
                return None;
            }
            // An enabled title-bar overlay extends the client area to the window's top edge
            // (`titlebar.rs` WM_NCCALCSIZE), leaving zero top margin on a normal window.
            let top = if self.overlay_frame { 0 } else { -rect.top };
            Some([-rect.left, top, rect.right, rect.bottom])
        }

        fn destination_monitor(
            &self,
            normal_screen: [i32; 4],
        ) -> Option<(u32, [i32; 4], [i32; 4])> {
            let screen = RECT {
                left: normal_screen[0],
                top: normal_screen[1],
                right: normal_screen[2],
                bottom: normal_screen[3],
            };
            unsafe {
                let monitor = MonitorFromRect(&screen, MONITOR_DEFAULTTONEAREST);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(monitor, &mut info) == 0 {
                    return None;
                }
                let current = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                let dpi = if monitor == current {
                    GetDpiForWindow(self.hwnd)
                } else {
                    let (mut x, mut y) = (0, 0);
                    if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) >= 0 && x > 0 {
                        x
                    } else {
                        GetDpiForWindow(self.hwnd)
                    }
                };
                Some((dpi, rect_array(info.rcMonitor), rect_array(info.rcWork)))
            }
        }

        fn placement_for_current_dpi(
            &self,
            placement: Placement,
        ) -> Result<WINDOWPLACEMENT, String> {
            let mut bounds = placement.bounds;
            let info = self.info()?;
            let Some((dst_dpi, dst_monitor, dst_work)) =
                self.destination_monitor(placement.normal_screen)
            else {
                return Ok(bounds);
            };
            let Some(dst_margins) = self.margins(
                (info.dwStyle & !FRAME_STYLE) | placement.frame_style,
                info.dwExStyle,
                dst_dpi,
            ) else {
                return Ok(bounds);
            };
            let rect = restored_workspace_normal_rect(
                rect_array(bounds.rcNormalPosition),
                placement.normal_screen,
                placement.captured_dpi,
                placement.client_logical,
                dst_dpi,
                dst_margins,
                dst_monitor,
                dst_work,
                self.min_size,
                info.dwExStyle & WS_EX_TOOLWINDOW != 0,
            );
            bounds.rcNormalPosition = RECT {
                left: rect[0],
                top: rect[1],
                right: rect[2],
                bottom: rect[3],
            };
            Ok(bounds)
        }
        fn target_monitor(
            &self,
            target: Option<[i32; 4]>,
        ) -> Result<(MonitorHandle, [i32; 4]), String> {
            let wanted = target.map(|[left, top, right, bottom]| {
                let rect = RECT {
                    left,
                    top,
                    right,
                    bottom,
                };
                unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) as isize }
            });
            let monitor = wanted
                .and_then(|wanted| {
                    self.window
                        .available_monitors()
                        .find(|m| m.hmonitor() == wanted)
                })
                .or_else(|| self.window.current_monitor())
                .ok_or("the window has no monitor")?;
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            check(unsafe { GetMonitorInfoW(monitor.hmonitor() as HMONITOR, &mut info) })?;
            Ok((monitor, rect_array(info.rcMonitor)))
        }

        fn set_rect(&self, screen: [i32; 4]) -> Result<(), String> {
            let width = screen[2] - screen[0];
            let height = screen[3] - screen[1];
            if width <= 0 || height <= 0 {
                return Err("the monitor rectangle is empty".into());
            }
            check(unsafe {
                SetWindowPos(
                    self.hwnd,
                    std::ptr::null_mut(),
                    screen[0],
                    screen[1],
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
                )
            })
        }
    }

    impl Platform for NativeWindow<'_> {
        type Placement = Placement;

        fn unavailable(&self) -> Option<&'static str> {
            if self.hiding || self.window.is_visible() != Some(true) {
                Some("the window is hidden")
            } else if self.window.is_minimized() == Some(true) {
                Some("the window is minimized")
            } else {
                None
            }
        }

        fn capture(&self) -> Result<Option<Placement>, String> {
            let info = self.info()?;
            let frame_style = info.dwStyle & FRAME_STYLE;
            // A shell can change styles and bounds in separate calls. Preserve the last
            // decorated placement through the captionless frame between those calls.
            if frame_style & WS_CAPTION != WS_CAPTION {
                return Ok(None);
            }
            let mut bounds = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            check(unsafe { GetWindowPlacement(self.hwnd, &mut bounds) })?;
            let captured_dpi = unsafe { GetDpiForWindow(self.hwnd) };
            let normal_state =
                unsafe { IsZoomed(self.hwnd) } == 0 && self.window.is_minimized() != Some(true);
            let client_px = normal_state.then_some([
                info.rcClient.right - info.rcClient.left,
                info.rcClient.bottom - info.rcClient.top,
            ]);
            let normal_rect = rect_array(bounds.rcNormalPosition);
            let tool_window = info.dwExStyle & WS_EX_TOOLWINDOW != 0;
            let normal_screen = captured_normal_screen(
                normal_rect,
                rect_array(info.rcWindow),
                normal_state,
                tool_window,
                (!normal_state && !tool_window)
                    .then(|| self.monitor_bounds().ok())
                    .flatten(),
            );
            let client_logical = match client_px {
                Some(px) => captured_client_logical(normal_rect, Some(px), [0; 4], captured_dpi),
                None => self
                    .margins(info.dwStyle, info.dwExStyle, captured_dpi)
                    .and_then(|margins| {
                        captured_client_logical(normal_rect, None, margins, captured_dpi)
                    }),
            };
            Ok(Some(Placement {
                bounds,
                normal_screen,
                frame_style,
                captured_dpi,
                client_logical,
            }))
        }

        fn enter(&self, target: Option<[i32; 4]>) -> Result<[i32; 4], String> {
            let (monitor, screen) = self.target_monitor(target)?;
            // Winit saves placement after changing styles. Save it ourselves before unmaximizing
            // so its borderless frame starts with neither maximized sizing nor a stale restore frame.
            self.window.set_minimized(false);
            if unsafe { IsZoomed(self.hwnd) } != 0 {
                self.window.set_maximized(false);
            }
            self.window
                .set_fullscreen(Some(Mode::Borderless(Some(monitor))));
            // Winit skips set_fullscreen when its cache already matches, and applies bounds with
            // SWP_ASYNCWINDOWPOS. Finish stripping the frame and sizing synchronously if needed.
            let obs = self.observation()?;
            if !obs.confirmed() || obs.monitor != Some(screen) {
                let style = self.info()?.dwStyle;
                let borderless = style & !WS_OVERLAPPEDWINDOW;
                if borderless != style {
                    check(unsafe { SetWindowLongW(self.hwnd, GWL_STYLE, borderless as i32) })?;
                    if self.info()?.dwStyle & (WS_CAPTION | WS_THICKFRAME) != 0 {
                        return Err("Windows did not apply the full-screen frame".into());
                    }
                }
                self.set_rect(screen)?;
            }
            Ok(screen)
        }

        fn refit(&self, target: Option<[i32; 4]>) -> Result<[i32; 4], String> {
            debug_assert!(self.unavailable().is_none());
            let screen = match target {
                Some(_) => self.target_monitor(target)?.1,
                None => self.monitor_rect()?,
            };
            self.set_rect(screen)?;
            Ok(screen)
        }

        fn leave(&self, placement: Placement) -> Result<(), String> {
            debug_assert!(self.unavailable().is_none());
            // Resync winit's minimized flag from the HWND before it applies the frame.
            self.window.set_minimized(false);
            self.window.set_fullscreen(None);
            let style = self.info()?.dwStyle;
            if style & FRAME_STYLE != placement.frame_style {
                // A native transition can leave winit's fullscreen cache untouched.
                let style = (style & !FRAME_STYLE) | placement.frame_style;
                check(unsafe { SetWindowLongW(self.hwnd, GWL_STYLE, style as i32) })?;
                if self.info()?.dwStyle & FRAME_STYLE != placement.frame_style {
                    return Err("Windows did not restore the window frame".into());
                }
                check(unsafe {
                    SetWindowPos(
                        self.hwnd,
                        std::ptr::null_mut(),
                        0,
                        0,
                        0,
                        0,
                        SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
                    )
                })?;
            }
            // Re-apply once if moving across monitors triggers WM_DPICHANGED during placement.
            for _ in 0..2 {
                let before_dpi = unsafe { GetDpiForWindow(self.hwnd) };
                let bounds = self.placement_for_current_dpi(placement)?;
                check(unsafe { SetWindowPlacement(self.hwnd, &bounds) })?;
                let after_dpi = unsafe { GetDpiForWindow(self.hwnd) };
                if after_dpi == before_dpi || after_dpi == 0 {
                    break;
                }
            }
            let maximized = unsafe { IsZoomed(self.hwnd) } != 0;
            if maximized != (placement.bounds.showCmd == SW_SHOWMAXIMIZED as u32) {
                return Err("Windows did not restore the window placement".into());
            }
            Ok(())
        }

        fn observation(&self) -> Result<Observation, String> {
            // In winit 0.30.13, set_fullscreen writes its cache before applying styles
            // and SetWindowPos on the HWND thread (platform_impl/windows/window.rs).
            let minimized = self.window.is_minimized() == Some(true);
            let window = self.info()?;
            let borderless = unsafe {
                !minimized
                    && IsZoomed(self.hwnd) == 0
                    && window.dwStyle & (WS_CAPTION | WS_THICKFRAME) == 0
            };
            if !borderless {
                return Ok(Observation {
                    borderless: false,
                    matches_monitor: false,
                    monitor: None,
                    minimized,
                });
            }
            let monitor = self.monitor_rect()?;
            Ok(Observation {
                borderless: true,
                matches_monitor: rect_array(window.rcWindow) == monitor,
                monitor: Some(monitor),
                minimized: false,
            })
        }
    }

    fn check(result: i32) -> Result<(), String> {
        if result == 0 {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests;
