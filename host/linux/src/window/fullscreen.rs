//! Linux desktop window full-screen state machine (LLP 1039 D7, LLP 1015 §7).
//!
//! Pure Rust except for the `winit::window::Window` adapter so every transition
//! — async compositor confirmation, repeat no-ops, hidden/minimized refusals,
//! deferred exit on minimize, budget renewal on compositor-driven changes, and
//! rollback on a refused viewport commit — is unit-tested on macOS too.

use exact_painted::Presenter;
use exact_runner::{viewport::DisplayMode, DataSource};

/// Snapshot of the native Linux window frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowFrame {
    /// Physical inner surface size in pixels.
    pub(crate) pixel_size: (u32, u32),
    /// Output scale factor.
    pub(crate) scale: f32,
    /// Whether the window is currently minimized (iconified on X11; `false` on Wayland).
    pub(crate) minimized: bool,
    /// Whether the compositor/WM currently confirms the window is full screen.
    pub(crate) fullscreen: bool,
}

/// Minimal surface to read and request full-screen transitions on a Linux window.
pub(crate) trait Platform {
    /// Observe the window's current frame and full-screen state.
    fn frame(&self) -> WindowFrame;
    /// Request entering (`true`) or leaving (`false`) borderless full screen.
    fn set_fullscreen(&self, enter: bool);
}

#[cfg(target_os = "linux")]
impl Platform for winit::window::Window {
    fn frame(&self) -> WindowFrame {
        let size = self.inner_size();
        WindowFrame {
            pixel_size: (size.width, size.height),
            scale: self.scale_factor() as f32,
            minimized: self.is_minimized().unwrap_or(false),
            fullscreen: self.fullscreen().is_some(),
        }
    }

    fn set_fullscreen(&self, enter: bool) {
        self.set_fullscreen(enter.then_some(winit::window::Fullscreen::Borderless(None)));
    }
}

/// What triggered a viewport publication check (LLP 1123 D6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UpdateSource {
    /// A Contract command, boot, hide, or programmatic reopen: never renews the budget.
    Command,
    /// An independently observed window/compositor event: renews unless a command caused it.
    External,
    /// Pre-paint sync: renews only when an independent size, scale, or full-screen change occurred.
    Draw,
}

/// Outcome of synchronizing the presenter with the native window right before a paint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DrawFit {
    /// Presenter matches the current window frame and is ready to paint.
    Ready,
    /// Contract refused the viewport update (or a rollback is still in flight); skip this frame.
    Refused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RefusedDraw {
    pixel_size: (u32, u32),
    scale_bits: u32,
    minimized: bool,
    fullscreen: bool,
    work_revision: u64,
    generation: u64,
}

impl RefusedDraw {
    fn of<D: DataSource>(frame: WindowFrame, presenter: &Presenter<D>) -> Self {
        let runner = presenter.host().runner();
        Self {
            pixel_size: frame.pixel_size,
            scale_bits: frame.scale.to_bits(),
            minimized: frame.minimized,
            fullscreen: frame.fullscreen,
            work_revision: runner.work_revision(),
            generation: runner.generation(),
        }
    }
}

/// Tracks full-screen commands and confirmed compositor state for one Linux window session.
pub(crate) struct WindowFullscreen {
    extent: (u32, u32, f32),
    confirmed: bool,
    /// A Contract command target awaiting compositor confirmation and viewport publication.
    pending: Option<bool>,
    /// Target state after a refused command rolled the native window back.
    rolling_back: Option<bool>,
    /// `exitFullscreen()` arrived while minimized and waits for restore before calling the WM.
    deferred_exit: bool,
    /// Last refused `(frame, runner)` state so redraws journal once and skip safely.
    refused_draw: Option<RefusedDraw>,
}

impl WindowFullscreen {
    /// Construct from the initial surface extent and full-screen observation at boot.
    pub(crate) const fn new(extent: (u32, u32, f32), fullscreen: bool) -> Self {
        Self {
            extent,
            confirmed: fullscreen,
            pending: None,
            rolling_back: None,
            deferred_exit: false,
            refused_draw: None,
        }
    }

    /// Last confirmed full-screen observation published to Contract.
    #[cfg(test)]
    pub(crate) const fn confirmed(&self) -> bool {
        self.confirmed
    }

    /// Whether the window is confirmed full screen or entering full screen.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) const fn is_active(&self) -> bool {
        self.confirmed || matches!(self.pending, Some(true))
    }

    /// Handle a bare `requestFullscreen()` (`enter = true`) or `exitFullscreen()` (`enter = false`).
    /// Never flips `exactViewport().fullscreen` optimistically before the window confirms it.
    pub(crate) fn command<D: DataSource>(
        &mut self,
        window: Option<&impl Platform>,
        presenter: &mut Presenter<D>,
        now: f64,
        enter: bool,
    ) -> bool {
        let Some(window) = window else {
            if enter {
                presenter
                    .host_mut()
                    .log("requestFullscreen refused: the window is hidden");
            }
            return false;
        };
        let frame = window.frame();
        if frame.minimized {
            if enter {
                presenter
                    .host_mut()
                    .log("requestFullscreen refused: the window is minimized");
            } else {
                if self.pending == Some(true) {
                    self.pending = None;
                }
                if self.confirmed || frame.fullscreen {
                    self.deferred_exit = true;
                }
            }
            return false;
        }
        self.deferred_exit = false;
        self.rolling_back = None;
        let cancelling_opposite = self.pending == Some(!enter);
        if frame.fullscreen == enter && !cancelling_opposite {
            self.pending = Some(enter);
            return self.sync(window, presenter, now, UpdateSource::Command);
        }
        self.pending = Some(enter);
        window.set_fullscreen(enter);
        if window.frame().fullscreen == enter {
            return self.sync(window, presenter, now, UpdateSource::Command);
        }
        true
    }

    /// Clear transient full-screen state when `hideWindow()` destroys the surface under `keepRunning`.
    pub(crate) fn on_hidden<D: DataSource>(
        &mut self,
        presenter: &mut Presenter<D>,
        logical: (f32, f32),
        scale: f32,
    ) {
        self.pending = None;
        self.rolling_back = None;
        self.deferred_exit = false;
        self.refused_draw = None;
        let prefs = presenter.host().runner().viewport().preferences;
        let was_fullscreen =
            self.confirmed || prefs.fullscreen || prefs.display_mode == DisplayMode::Fullscreen;
        self.confirmed = false;
        if !was_fullscreen {
            return;
        }
        let error = if logical.0.is_finite()
            && logical.0 > 0.0
            && logical.1.is_finite()
            && logical.1 > 0.0
            && scale.is_finite()
            && scale > 0.0
        {
            presenter.set_window_display(logical, scale, DisplayMode::Standalone, false, None)
        } else {
            let mut next = prefs;
            next.display_mode = DisplayMode::Standalone;
            next.fullscreen = false;
            presenter.set_preferences(next)
        };
        if let Some(error) = error {
            presenter
                .host_mut()
                .log(format!("window viewport: {error}"));
        }
    }

    /// Synchronize a newly created surface after `bring_forward()` reopens a hidden window.
    pub(crate) fn on_shown<D: DataSource>(
        &mut self,
        window: &impl Platform,
        presenter: &mut Presenter<D>,
        now: f64,
    ) -> bool {
        self.pending = None;
        self.rolling_back = None;
        self.deferred_exit = false;
        self.refused_draw = None;
        self.sync(window, presenter, now, UpdateSource::Command)
    }

    /// Observe the window frame and publish any confirmed size, scale, display mode, and
    /// full-screen change atomically to Contract.
    pub(crate) fn sync<D: DataSource>(
        &mut self,
        window: &impl Platform,
        presenter: &mut Presenter<D>,
        now: f64,
        source: UpdateSource,
    ) -> bool {
        let mut frame = window.frame();
        if frame.minimized || frame.pixel_size.0 == 0 || frame.pixel_size.1 == 0 {
            return false;
        }
        if self.deferred_exit {
            self.deferred_exit = false;
            self.pending = Some(false);
            if frame.fullscreen {
                window.set_fullscreen(false);
                frame = window.frame();
                if frame.fullscreen {
                    return false;
                }
            }
        }
        if let Some(target) = self.rolling_back {
            if frame.fullscreen != target {
                return false;
            }
        }
        if !frame.scale.is_finite() || frame.scale <= 0.0 {
            return false;
        }
        let viewport = (
            frame.pixel_size.0 as f32 / frame.scale,
            frame.pixel_size.1 as f32 / frame.scale,
        );
        let mode = display_mode(frame.fullscreen);
        let extent = (frame.pixel_size.0, frame.pixel_size.1, frame.scale);
        let extent_changed = self.extent != extent || presenter.viewport() != viewport;
        let prefs = presenter.host().runner().viewport().preferences;
        let display_changed = prefs.display_mode != mode || prefs.fullscreen != frame.fullscreen;
        let matches_pending = self.pending == Some(frame.fullscreen);
        let matches_rollback = self.rolling_back == Some(frame.fullscreen);

        if !extent_changed && !display_changed {
            self.confirmed = frame.fullscreen;
            if matches_pending {
                self.pending = None;
            }
            if matches_rollback {
                self.rolling_back = None;
            }
            self.refused_draw = None;
            return false;
        }

        let from_command = matches_pending || matches_rollback || source == UpdateSource::Command;
        let person = !from_command
            && match source {
                UpdateSource::Command => false,
                UpdateSource::External => true,
                UpdateSource::Draw => extent_changed || display_changed,
            };
        let error = if person {
            presenter.person_window_display(
                now,
                viewport,
                frame.scale,
                mode,
                frame.fullscreen,
                None,
            )
        } else {
            presenter.set_window_display(viewport, frame.scale, mode, frame.fullscreen, None)
        };
        if let Some(error) = error {
            if matches_pending {
                let enter = self.pending.take().unwrap_or(frame.fullscreen);
                let command = if enter {
                    "requestFullscreen"
                } else {
                    "exitFullscreen"
                };
                presenter
                    .host_mut()
                    .log(format!("{command} refused: {error}"));
                self.rolling_back = Some(!enter);
                self.refused_draw = Some(RefusedDraw::of(frame, presenter));
                window.set_fullscreen(!enter);
                if window.frame().fullscreen == !enter {
                    self.sync(window, presenter, now, UpdateSource::Command);
                }
                return true;
            }
            let key = RefusedDraw::of(frame, presenter);
            if self.refused_draw != Some(key) {
                presenter
                    .host_mut()
                    .log(format!("window viewport: {error}"));
                self.refused_draw = Some(key);
            }
            return false;
        }
        self.extent = extent;
        self.confirmed = frame.fullscreen;
        if matches_pending {
            self.pending = None;
        }
        if matches_rollback {
            self.rolling_back = None;
        }
        self.refused_draw = None;
        true
    }

    /// Synchronize before painting; returns [`DrawFit::Refused`] when Contract refused the current
    /// frame or a rollback to the previous window state has not arrived yet.
    pub(crate) fn publish_draw<D: DataSource>(
        &mut self,
        window: &impl Platform,
        presenter: &mut Presenter<D>,
        now: f64,
    ) -> DrawFit {
        let frame = window.frame();
        if frame.minimized || frame.pixel_size.0 == 0 || frame.pixel_size.1 == 0 {
            return DrawFit::Refused;
        }
        if let Some(target) = self.rolling_back {
            if frame.fullscreen != target {
                return DrawFit::Refused;
            }
        }
        if self.refused_draw == Some(RefusedDraw::of(frame, presenter)) {
            return DrawFit::Refused;
        }
        self.sync(window, presenter, now, UpdateSource::Draw);
        let after = window.frame();
        if let Some(target) = self.rolling_back {
            if after.fullscreen != target {
                return DrawFit::Refused;
            }
        }
        if self.refused_draw == Some(RefusedDraw::of(after, presenter)) {
            DrawFit::Refused
        } else {
            DrawFit::Ready
        }
    }
}

pub(crate) const fn display_mode(fullscreen: bool) -> DisplayMode {
    if fullscreen {
        DisplayMode::Fullscreen
    } else {
        DisplayMode::Standalone
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_painted::app::Config;
    use exact_painted::presenter::Presenter;
    use exact_runner::viewport::DisplayMode;
    use std::cell::{Cell, RefCell};

    struct FakeWindow {
        frame: Cell<WindowFrame>,
        windowed_size: (u32, u32),
        fullscreen_size: (u32, u32),
        sync_apply: bool,
        requests: RefCell<Vec<bool>>,
    }

    impl FakeWindow {
        fn new(sync_apply: bool) -> Self {
            Self {
                frame: Cell::new(WindowFrame {
                    pixel_size: (800, 600),
                    scale: 1.0,
                    minimized: false,
                    fullscreen: false,
                }),
                windowed_size: (800, 600),
                fullscreen_size: (1920, 1080),
                sync_apply,
                requests: RefCell::new(Vec::new()),
            }
        }

        fn apply_compositor(&self, fullscreen: bool) {
            let mut frame = self.frame.get();
            frame.fullscreen = fullscreen;
            frame.pixel_size = if fullscreen {
                self.fullscreen_size
            } else {
                self.windowed_size
            };
            self.frame.set(frame);
        }

        fn set_minimized(&self, minimized: bool) {
            let mut frame = self.frame.get();
            frame.minimized = minimized;
            self.frame.set(frame);
        }
    }

    impl Platform for FakeWindow {
        fn frame(&self) -> WindowFrame {
            self.frame.get()
        }

        fn set_fullscreen(&self, enter: bool) {
            self.requests.borrow_mut().push(enter);
            if self.sync_apply {
                self.apply_compositor(enter);
            }
        }
    }

    fn boot(source: &str) -> Presenter<()> {
        let plan = contract::compile(source).expect("compile").encode();
        let services = exact_painted::app::Services::default().marking_acts();
        let mut config = Config::from_bake::<true>(&plan, "{}", services);
        config.size = (800., 600.);
        config.mark_the_persons_acts();
        let (presenter, warning) =
            exact_painted::app::boot_presenter::<()>(&mut config, (800., 600.)).expect("boot");
        assert!(warning.is_none(), "unexpected boot warning: {warning:?}");
        presenter
    }

    fn text(p: &Presenter<()>, test_id: &str) -> String {
        let k = p.host().kernel();
        let node = k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap();
        node.props
            .str(exact_kernel::PropId::Text)
            .unwrap_or_default()
            .to_owned()
    }

    fn device_fullscreen(p: &mut Presenter<()>) -> bool {
        let reply = exact_painted::agent::handle_for_window(p, r#"{"op":"state"}"#);
        let parsed: serde_json::Value = serde_json::from_str(&reply).unwrap();
        parsed["device"]["fullscreen"].as_bool().unwrap()
    }

    fn journal_end(p: &Presenter<()>) -> usize {
        let logs: serde_json::Value =
            serde_json::from_str(&exact_runner::agent::logs(p.host().runner(), 0)).unwrap();
        logs["next"].as_u64().unwrap() as usize
    }

    #[test]
    fn async_compositor_confirms_fullscreen_atomically_without_optimistic_flip() {
        let mut p = boot(
            r#"shape V
  width: number
  displayMode: string
  fullscreen: bool
component App
  resource v = exactViewport() as shape V
  view
    text `${v.width}|${v.displayMode}|${v.fullscreen}` testId="out"
"#,
        );
        let window = FakeWindow::new(false);
        let mut fs = WindowFullscreen::new((800, 600, 1.0), false);

        assert_eq!(text(&p, "out"), "800|standalone|false");
        assert!(!device_fullscreen(&mut p));

        // Request entering full screen: compositor has not configured yet, so Contract must stay windowed.
        assert!(fs.command(Some(&window), &mut p, 1., true));
        assert_eq!(*window.requests.borrow(), vec![true]);
        assert!(!fs.confirmed());
        assert_eq!(text(&p, "out"), "800|standalone|false");
        assert!(!device_fullscreen(&mut p));

        // An intermediate about_to_wait sync before compositor confirmation stays windowed.
        assert!(!fs.sync(&window, &mut p, 2., UpdateSource::External));
        assert_eq!(text(&p, "out"), "800|standalone|false");

        // Compositor configures fullscreen + 1920x1080 together: published in one commit.
        window.apply_compositor(true);
        assert!(fs.sync(&window, &mut p, 3., UpdateSource::External));
        assert!(fs.confirmed());
        assert_eq!(text(&p, "out"), "1920|fullscreen|true");
        assert!(device_fullscreen(&mut p));
        assert_eq!(
            p.host().runner().viewport().preferences.display_mode,
            DisplayMode::Fullscreen
        );

        // Repeat requestFullscreen() while already full screen is a no-op.
        assert!(!fs.command(Some(&window), &mut p, 4., true));
        assert_eq!(*window.requests.borrow(), vec![true]);

        // Request leaving full screen, confirmed asynchronously.
        assert!(fs.command(Some(&window), &mut p, 5., false));
        assert_eq!(*window.requests.borrow(), vec![true, false]);
        assert!(fs.confirmed());
        window.apply_compositor(false);
        assert!(fs.sync(&window, &mut p, 6., UpdateSource::External));
        assert!(!fs.confirmed());
        assert_eq!(text(&p, "out"), "800|standalone|false");
        assert!(!device_fullscreen(&mut p));

        // Repeat exitFullscreen() while already windowed is a no-op.
        assert!(!fs.command(Some(&window), &mut p, 7., false));
        assert_eq!(*window.requests.borrow(), vec![true, false]);
    }

    #[test]
    fn hidden_and_minimized_refusals_and_deferred_exit_preserve_fullscreen_state() {
        let mut p = boot(
            r#"shape V
  fullscreen: bool
component App
  resource v = exactViewport() as shape V
  view
    text (v.fullscreen ? "full" : "win") testId="out"
"#,
        );
        let window = FakeWindow::new(true);
        let mut fs = WindowFullscreen::new((800, 600, 1.0), false);

        // Hidden window refuses requestFullscreen() and treats exitFullscreen() as a no-op.
        let since = journal_end(&p);
        assert!(!fs.command(None::<&FakeWindow>, &mut p, 1., true));
        assert!(exact_runner::agent::logs(p.host().runner(), since)
            .contains("requestFullscreen refused: the window is hidden"));
        let since = journal_end(&p);
        assert!(!fs.command(None::<&FakeWindow>, &mut p, 2., false));
        assert!(!exact_runner::agent::logs(p.host().runner(), since).contains("refused"));

        // Enter full screen, then minimize: requestFullscreen refuses, exitFullscreen defers until restore.
        assert!(fs.command(Some(&window), &mut p, 3., true));
        assert_eq!(text(&p, "out"), "full");
        window.set_minimized(true);

        let since = journal_end(&p);
        assert!(!fs.command(Some(&window), &mut p, 4., true));
        assert!(exact_runner::agent::logs(p.host().runner(), since)
            .contains("requestFullscreen refused: the window is minimized"));
        assert_eq!(fs.publish_draw(&window, &mut p, 5.), DrawFit::Refused);

        assert!(!fs.command(Some(&window), &mut p, 6., false));
        assert_eq!(window.requests.borrow().len(), 1);
        assert_eq!(text(&p, "out"), "full");

        // Unminimizing applies the deferred exit and updates Contract.
        window.set_minimized(false);
        assert!(fs.sync(&window, &mut p, 7., UpdateSource::External));
        assert_eq!(*window.requests.borrow(), vec![true, false]);
        assert!(!fs.confirmed());
        assert_eq!(text(&p, "out"), "win");

        // Hiding a full-screen surface under keepRunning clears full-screen state on Contract.
        assert!(fs.command(Some(&window), &mut p, 8., true));
        assert_eq!(text(&p, "out"), "full");
        fs.on_hidden(&mut p, (1920., 1080.), 1.0);
        assert!(!fs.confirmed());
        assert_eq!(text(&p, "out"), "win");
        assert!(!device_fullscreen(&mut p));

        // Reopening syncs the new windowed surface cleanly.
        window.apply_compositor(false);
        assert!(fs.on_shown(&window, &mut p, 9.));
        assert_eq!(p.viewport(), (800., 600.));
    }

    #[test]
    fn refused_command_rolls_back_window_and_skips_mismatched_frames() {
        let mut p = boot(
            r#"shape V
  fullscreen: bool
component App
  resource v = exactViewport() as shape V
  action noop
    let _ = 0
  task watch key=v.fullscreen ? 0 / 0 : 1
    after(1000, noop)
  view
    text (v.fullscreen ? "full" : "win") testId="out"
"#,
        );
        let window = FakeWindow::new(false);
        let mut fs = WindowFullscreen::new((800, 600, 1.0), false);

        let since = journal_end(&p);
        assert!(fs.command(Some(&window), &mut p, 1., true));
        window.apply_compositor(true);
        assert!(fs.sync(&window, &mut p, 2., UpdateSource::External));

        let logs = exact_runner::agent::logs(p.host().runner(), since);
        assert!(logs.contains("requestFullscreen refused:"), "{logs}");
        assert_eq!(*window.requests.borrow(), vec![true, false]);
        assert!(!fs.confirmed());
        assert_eq!(text(&p, "out"), "win");
        assert!(!device_fullscreen(&mut p));

        // While the compositor has not delivered the rollback frame yet, redraw skips safely.
        assert_eq!(fs.publish_draw(&window, &mut p, 3.), DrawFit::Refused);

        // Once the compositor restores the windowed frame, redraw is ready again.
        window.apply_compositor(false);
        assert_eq!(fs.publish_draw(&window, &mut p, 4.), DrawFit::Ready);
        assert_eq!(text(&p, "out"), "win");
    }

    #[test]
    fn command_fullscreen_never_renews_budget_while_compositor_fullscreen_renews_once() {
        let mut p = boot(
            r#"shape Rect
  x: number
  y: number
  width: number
  height: number
shape G
  frame: option<Rect>
component App
  resource g = exactGeometry("hero") as shape G
  derive last = match g.frame { case some(f) => f.width, case none => 0 }
  view
    main width="100%" height="100%"
      column id="hero" testId="hero" width=(last + 1) height=40
"#,
        );
        let hero = |p: &Presenter<()>| {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("hero")[0])
                .unwrap()
                .frame
                .width
        };
        assert_eq!(p.resize(800., 500.), None);
        let spent = hero(&p);
        assert_eq!(p.resize(800., 600.), None);
        assert_eq!(hero(&p), spent, "budget is spent");

        let window = FakeWindow::new(false);
        let mut fs = WindowFullscreen::new((800, 600, 1.0), false);

        // Command-driven enter must not renew the spent budget.
        assert!(fs.command(Some(&window), &mut p, 1., true));
        window.apply_compositor(true);
        assert!(fs.sync(&window, &mut p, 2., UpdateSource::External));
        assert_eq!(hero(&p), spent);

        // Compositor-driven exit (F11 / WM shortcut) renews the budget once.
        window.apply_compositor(false);
        assert!(fs.sync(&window, &mut p, 3., UpdateSource::External));
        assert_eq!(hero(&p), spent + 8.);
    }

    #[test]
    fn headless_presenter_refuses_bare_fullscreen_with_no_window() {
        let mut p = boot(
            r#"component App
  action go
    requestFullscreen()
  view
    button "Go" press=go testId="go"
"#,
        );
        let since = journal_end(&p);
        let button = {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("go")[0]).unwrap().id
        };
        p.person(1., |p| p.tap(button)).unwrap();
        p.run_commands(|| ());
        let logs = exact_runner::agent::logs(p.host().runner(), since);
        assert!(
            logs.contains("requestFullscreen refused: this host has no window"),
            "expected no-window refusal on headless host: {logs}"
        );
    }
}
