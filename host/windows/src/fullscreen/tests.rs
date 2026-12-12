use super::*;
use std::cell::Cell;

#[path = "edge_tests.rs"]
mod edge_tests;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    rect: [i32; 4],
    maximized: bool,
}

struct Window {
    placement: Cell<Placement>,
    monitor: Cell<[i32; 4]>,
    monitors: Cell<Option<([i32; 4], [i32; 4])>>,
    unavailable: Cell<Option<&'static str>>,
    requested: Cell<bool>,
    borderless: Cell<bool>,
    accept: Cell<bool>,
    stale_enter_bounds: Cell<bool>,
    enter_ignores_target: Cell<bool>,
    enter_lands_on: Cell<Option<[i32; 4]>>,
    refit_fails: Cell<bool>,
    refit_ignores_target: Cell<bool>,
    restore_fails: Cell<bool>,
    leave_strips_then_fails: Cell<bool>,
    captures: Cell<u8>,
    calls: Cell<(u8, u8, u8)>,
}

impl Window {
    fn matches_monitor(&self) -> bool {
        self.placement.get().rect == self.monitor.get()
    }

    fn update_current_monitor(&self, rect: [i32; 4]) {
        if let Some((a, b)) = self.monitors.get() {
            let cx = (rect[0] + rect[2]) / 2;
            let cy = (rect[1] + rect[3]) / 2;
            let in_rect = |m: [i32; 4]| cx >= m[0] && cx < m[2] && cy >= m[1] && cy < m[3];
            if in_rect(b) {
                self.monitor.set(b);
            } else if in_rect(a) {
                self.monitor.set(a);
            }
        }
    }
    fn resolved_target(&self, target: Option<[i32; 4]>) -> [i32; 4] {
        let Some(target) = target else {
            return self.monitor.get();
        };
        if let Some((a, b)) = self.monitors.get() {
            if target == b {
                return b;
            }
            if target == a {
                return a;
            }
        }
        self.monitor.get()
    }
}

impl Platform for Window {
    type Placement = Placement;

    fn unavailable(&self) -> Option<&'static str> {
        self.unavailable.get()
    }

    fn capture(&self) -> Result<Option<Placement>, String> {
        self.captures.set(self.captures.get() + 1);
        Ok(Some(self.placement.get()))
    }

    fn enter(&self, target: Option<[i32; 4]>) -> Result<[i32; 4], String> {
        assert!(
            !self.borderless.get(),
            "enter called while already borderless"
        );
        self.calls
            .update(|(enter, leave, refit)| (enter + 1, leave, refit));
        let expected = self.resolved_target(target);
        if self.accept.get() {
            let actual = if let Some(landed) = self.enter_lands_on.get() {
                self.monitor.set(landed);
                landed
            } else if self.enter_ignores_target.get() {
                self.monitor.get()
            } else {
                self.monitor.set(expected);
                expected
            };
            if !self.stale_enter_bounds.get() {
                self.placement.set(Placement {
                    rect: actual,
                    maximized: false,
                });
            }
            self.borderless.set(true);
            self.requested.set(true);
        }
        Ok(expected)
    }

    fn refit(&self, target: Option<[i32; 4]>) -> Result<[i32; 4], String> {
        assert!(self.unavailable.get().is_none());
        self.calls
            .update(|(enter, leave, refit)| (enter, leave, refit + 1));
        if self.refit_fails.get() {
            return Err("could not refit the window".into());
        }
        let expected = self.resolved_target(target);
        if !self.refit_ignores_target.get() {
            self.monitor.set(expected);
            self.placement.set(Placement {
                rect: expected,
                maximized: false,
            });
        }
        Ok(expected)
    }

    fn leave(&self, placement: Placement) -> Result<(), String> {
        assert!(self.unavailable.get().is_none());
        self.calls
            .update(|(enter, leave, refit)| (enter, leave + 1, refit));
        if self.leave_strips_then_fails.get() {
            self.requested.set(false);
            self.borderless.set(false);
            return Err("SetWindowPlacement failed".into());
        }
        if self.restore_fails.get() {
            return Err("could not restore the window".into());
        }
        self.requested.set(false);
        self.placement.set(placement);
        self.update_current_monitor(placement.rect);
        self.borderless.set(false);
        Ok(())
    }

    fn observation(&self) -> Result<Observation, String> {
        let minimized = self.unavailable.get() == Some("the window is minimized");
        let borderless = !minimized && self.borderless.get();
        Ok(Observation {
            borderless,
            matches_monitor: borderless && self.matches_monitor(),
            monitor: borderless.then(|| self.monitor.get()),
            minimized,
        })
    }
}

fn window(accept: bool) -> Window {
    Window {
        placement: Cell::new(Placement {
            rect: [2000, 16, 3700, 1030],
            maximized: true,
        }),
        monitor: Cell::new([1920, 0, 3840, 1080]),
        monitors: Cell::new(None),
        unavailable: Cell::new(None),
        requested: Cell::new(false),
        borderless: Cell::new(false),
        accept: Cell::new(accept),
        stale_enter_bounds: Cell::new(false),
        enter_ignores_target: Cell::new(false),
        enter_lands_on: Cell::new(None),
        refit_fails: Cell::new(false),
        refit_ignores_target: Cell::new(false),
        restore_fails: Cell::new(false),
        leave_strips_then_fails: Cell::new(false),
        captures: Cell::new(0),
        calls: Cell::new((0, 0, 0)),
    }
}

#[test]
fn commands_are_idempotent_and_restore_the_maximized_placement() {
    let window = window(true);
    let original = window.placement.get();
    let mut fullscreen = Fullscreen::new();
    assert!(fullscreen.set(&window, true).unwrap());
    assert!(fullscreen.confirmed());
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (true, None));
    assert_eq!(window.placement.get().rect, [1920, 0, 3840, 1080]);
    assert!(!window.placement.get().maximized);
    assert!(!fullscreen.set(&window, true).unwrap());

    assert!(fullscreen.set(&window, false).unwrap());
    assert!(!fullscreen.confirmed());
    assert!(!fullscreen.set(&window, false).unwrap());
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    assert_eq!(window.placement.get(), original);
    assert_eq!(window.calls.get(), (1, 1, 0));
}

#[test]
fn a_system_exit_restores_the_overlay_mode() {
    let window = window(true);
    let mut fullscreen = Fullscreen::new();
    let mode = |fullscreen: &mut Fullscreen<_>, overlay| {
        let (confirmed, error) = fullscreen.observe(&window, false).unwrap();
        assert_eq!(error, None);
        display_mode(confirmed, overlay)
    };
    assert_eq!(
        mode(&mut fullscreen, true),
        DisplayMode::WindowControlsOverlay
    );
    fullscreen.set(&window, true).unwrap();
    assert_eq!(mode(&mut fullscreen, true), DisplayMode::Fullscreen);
    assert_eq!(mode(&mut fullscreen, false), DisplayMode::Fullscreen);
    window.borderless.set(false);
    assert_eq!(
        mode(&mut fullscreen, true),
        DisplayMode::WindowControlsOverlay
    );
    fullscreen.set(&window, false).unwrap();
    assert_eq!(window.calls.get(), (1, 1, 0));
}

#[test]
fn hidden_minimized_and_unconfirmed_entries_are_refused() {
    let window = window(false);
    let mut fullscreen = Fullscreen::new();
    for reason in ["the window is hidden", "the window is minimized"] {
        window.unavailable.set(Some(reason));
        assert_eq!(fullscreen.set(&window, true).unwrap_err(), reason);
        assert_eq!(window.calls.get(), (0, 0, 0));
    }
    window.unavailable.set(None);
    assert!(fullscreen
        .set(&window, true)
        .unwrap_err()
        .contains("did not apply"));
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    assert_eq!(window.calls.get(), (1, 1, 0));
}

#[test]
fn a_hidden_window_still_reports_its_full_screen_frame() {
    let window = window(true);
    let mut fullscreen = Fullscreen::new();
    fullscreen.set(&window, true).unwrap();
    window.unavailable.set(Some("the window is hidden"));
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (true, None));
    assert_eq!(window.calls.get(), (1, 0, 0));
}

#[test]
fn an_exit_while_minimized_restores_the_frame_when_the_window_returns() {
    let window = window(true);
    let original = window.placement.get();
    let mut fullscreen = Fullscreen::new();
    fullscreen.set(&window, true).unwrap();
    window.unavailable.set(Some("the window is minimized"));
    window.borderless.set(false);
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    fullscreen.set(&window, false).unwrap();
    fullscreen.set(&window, false).unwrap();
    assert_eq!(window.calls.get(), (1, 0, 0));

    window.unavailable.set(None);
    window.borderless.set(true);
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    assert_eq!(window.placement.get(), original);
    assert_eq!(window.calls.get(), (1, 1, 0));
}

#[test]
fn a_new_entry_supersedes_a_deferred_exit() {
    let window = window(true);
    let original = window.placement.get();
    let mut fullscreen = Fullscreen::new();
    fullscreen.set(&window, true).unwrap();
    window.unavailable.set(Some("the window is hidden"));
    fullscreen.set(&window, false).unwrap();

    window.unavailable.set(None);
    fullscreen.set(&window, true).unwrap();
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (true, None));
    assert_eq!(window.calls.get(), (1, 0, 0));
    fullscreen.set(&window, false).unwrap();
    assert_eq!(window.placement.get(), original);
    assert_eq!(window.calls.get(), (1, 1, 0));
}

#[test]
fn a_failed_restore_does_not_hide_a_system_exit() {
    let window = window(true);
    let mut fullscreen = Fullscreen::new();
    fullscreen.set(&window, true).unwrap();
    window.borderless.set(false);
    window.restore_fails.set(true);
    assert_eq!(
        fullscreen.observe(&window, false).unwrap(),
        (false, Some("could not restore the window".into()))
    );
    for _ in 0..100 {
        assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    }
    assert_eq!(window.calls.get(), (1, 1, 0));
    window.unavailable.set(Some("the window is minimized"));
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    window.unavailable.set(None);
    assert_eq!(
        fullscreen.observe(&window, false).unwrap(),
        (false, Some("could not restore the window".into()))
    );
    assert_eq!(window.calls.get(), (1, 2, 0));
    window.restore_fails.set(false);
    fullscreen.set(&window, false).unwrap();
    assert_eq!(window.calls.get(), (1, 3, 0));
}

#[test]
fn a_native_entry_uses_the_last_windowed_placement() {
    let window = window(true);
    let original = window.placement.get();
    let mut fullscreen = Fullscreen::new();
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    window.placement.set(Placement {
        rect: [1920, 0, 3840, 1080],
        maximized: false,
    });
    window.borderless.set(true);
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (true, None));
    fullscreen.set(&window, true).unwrap();
    fullscreen.set(&window, false).unwrap();
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    assert_eq!(window.placement.get(), original);
    assert_eq!(window.calls.get(), (0, 1, 0));
}

#[test]
fn the_launch_probe_is_outside_the_window_command_state() {
    let window = window(true);
    let mut fullscreen = Fullscreen::new();
    fullscreen.exclude_probe(true);
    window.placement.set(Placement {
        rect: window.monitor.get(),
        maximized: false,
    });
    window.borderless.set(true);
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    assert!(!fullscreen.confirmed());
    assert!(fullscreen.set(&window, true).unwrap_err().contains("probe"));
    fullscreen.set(&window, false).unwrap();
    assert_eq!(window.calls.get(), (0, 0, 0));
}

#[test]
fn monitor_geometry_change_refits_active_full_screen_without_exiting() {
    let window = window(true);
    let original = window.placement.get();
    let mut fullscreen = Fullscreen::new();
    fullscreen.set(&window, true).unwrap();
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (true, None));

    // WM_DISPLAYCHANGE updates the monitor rectangle while the borderless HWND still has its old
    // bounds: refit keeps the window in full screen at the new resolution.
    window.monitor.set([1920, 0, 4480, 1440]);
    assert_eq!(fullscreen.observe(&window, true).unwrap(), (true, None));
    assert_eq!(window.placement.get().rect, [1920, 0, 4480, 1440]);
    assert_eq!(window.calls.get(), (1, 0, 1));

    // A follow-up resize/move arriving before WM_DISPLAYCHANGE also refits because the monitor
    // rectangle changed while the window remained borderless.
    window.monitor.set([0, 0, 1280, 720]);
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (true, None));
    assert_eq!(window.placement.get().rect, [0, 0, 1280, 720]);
    assert_eq!(window.calls.get(), (1, 0, 2));

    // Moving/snapping the borderless window on the SAME monitor without WM_DISPLAYCHANGE is an
    // external exit and restores the decorated placement.
    window.placement.set(Placement {
        rect: [0, 0, 640, 720],
        maximized: false,
    });
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    assert_eq!(window.placement.get(), original);
    assert_eq!(window.calls.get(), (1, 1, 2));

    // Re-enter, then simulate an external style restore before WM_DISPLAYCHANGE: a non-borderless
    // window is never refitted back into full screen.
    fullscreen.set(&window, true).unwrap();
    window.borderless.set(false);
    window.monitor.set([0, 0, 1920, 1080]);
    assert_eq!(fullscreen.observe(&window, true).unwrap(), (false, None));
    assert_eq!(window.placement.get(), original);
    assert_eq!(window.calls.get(), (2, 2, 2));

    // When refit itself fails, restore the saved placement and surface the refusal.
    fullscreen.set(&window, true).unwrap();
    window.monitor.set([0, 0, 2560, 1440]);
    window.refit_fails.set(true);
    let (confirmed, error) = fullscreen.observe(&window, true).unwrap();
    assert!(!confirmed);
    assert_eq!(error.as_deref(), Some("could not refit the window"));
    assert_eq!(window.placement.get(), original);
    assert_eq!(window.calls.get(), (3, 3, 3));
}

fn boot_presenter(source: &str, marked: bool) -> Presenter<()> {
    let plan = contract::compile(source).unwrap().encode();
    let services = if marked {
        exact_painted::app::Services::default().marking_acts()
    } else {
        exact_painted::app::Services::default()
    };
    let (p, error) = Presenter::boot_with_services(
        &plan,
        (),
        (800., 600.),
        1.,
        Default::default(),
        exact_painted::presenter::PainterChoice::Cpu,
        services,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

fn frame_size(p: &Presenter<()>, test_id: &str) -> (f32, f32) {
    let kernel = p.host().kernel();
    let rect = kernel
        .node_by_key(kernel.find_by_test_id(test_id)[0])
        .unwrap()
        .frame;
    (rect.width, rect.height)
}

fn journal_end(p: &Presenter<()>) -> usize {
    let logs: serde_json::Value =
        serde_json::from_str(&exact_runner::agent::logs(p.host().runner(), 0)).unwrap();
    logs["next"].as_u64().unwrap() as usize
}

fn viewport_reads(p: &Presenter<()>, since: usize) -> (serde_json::Value, usize) {
    let runner = p.host().runner();
    let state: serde_json::Value =
        serde_json::from_str(&exact_runner::agent::state(runner)).unwrap();
    let logs = exact_runner::agent::logs(runner, since);
    (
        state["resources"]["v"].clone(),
        logs.matches("asked again)").count(),
    )
}

const WATCH_EXIT_APP: &str = r#"shape V
  displayMode: string
component App
  state armed = false
  resource v = exactViewport() as shape V
  derive full = v.displayMode == "fullscreen"
  action arm
    armed = true
  action disarm
    armed = false
  action noop
    let _ = 0
  task watchExit key=(armed and not full) ? 0 / 0 : 1
    after(1000, noop)
  view
    column
      text (full ? "Full" : "Window")
      button "Arm" press=arm testId="arm"
      button "Disarm" press=disarm testId="disarm"
"#;

struct SyncHarness {
    window: Window,
    fullscreen: Fullscreen<Placement>,
    p: Presenter<()>,
    scale: f64,
}

impl SyncHarness {
    fn new(source: &str, window: Window) -> Self {
        Self {
            window,
            fullscreen: Fullscreen::new(),
            p: boot_presenter(source, false),
            scale: 1.0,
        }
    }

    fn tap(&mut self, test_id: &str) {
        let k = self.p.host().kernel();
        let id = k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id;
        self.p.tap(id).unwrap();
    }

    fn window_frame(window: &Window) -> WindowFrame {
        let [l, t, r, b] = window.placement.get().rect;
        let minimized = window.unavailable.get() == Some("the window is minimized");
        let pixel_size = if minimized {
            (0, 0)
        } else if window.borderless.get() {
            ((r - l) as u32, (b - t) as u32)
        } else {
            (800, 600)
        };
        WindowFrame {
            pixel_size,
            scale: 1.0,
            minimized,
            overlay: false,
            measured_area: None,
        }
    }

    fn sync_with(
        &mut self,
        request: Option<bool>,
        source: UpdateSource,
        now: f64,
        empty: bool,
    ) -> bool {
        let window = &self.window;
        let scale = &mut self.scale;
        self.fullscreen.sync(
            window,
            &mut self.p,
            request,
            false,
            source,
            |fs, pr, src| {
                let mut frame = Self::window_frame(window);
                if empty {
                    frame.pixel_size = (0, 0);
                }
                if let Some(next) = fs.publish_display(pr, now, *scale, frame, src)? {
                    *scale = next;
                }
                Ok(())
            },
        )
    }

    fn sync(&mut self, request: Option<bool>, source: UpdateSource, now: f64) -> bool {
        self.sync_with(request, source, now, false)
    }

    fn draw(&mut self, now: f64) -> DrawFit {
        let frame = Self::window_frame(&self.window);
        self.fullscreen
            .publish_draw(&mut self.p, now, self.scale, frame)
    }

    fn mode(&self) -> DisplayMode {
        self.p.host().runner().viewport().preferences.display_mode
    }

    fn agent_fullscreen(&mut self) -> bool {
        let reported = self.fullscreen.reported_fullscreen();
        #[cfg(not(windows))]
        let reply = crate::window_agent::answer_window(
            &mut self.p,
            r#"{"op":"state"}"#,
            self.scale as f32,
            reported,
        );
        #[cfg(windows)]
        let reply = crate::window::agent::answer_window(
            &mut self.p,
            r#"{"op":"state"}"#,
            self.scale as f32,
            reported,
        );
        let parsed: serde_json::Value = serde_json::from_str(&reply).unwrap();
        parsed["windows"][0]["fullScreen"].as_bool().unwrap()
    }
}

#[test]
fn refused_viewport_publication_restores_placement_and_keeps_redraw_alive() {
    let mut h = SyncHarness::new(
        r#"shape V
  displayMode: string
component App
  resource v = exactViewport() as shape V
  derive full = v.displayMode == "fullscreen"
  action noop
    let _ = 0
  task watch key=full ? 0 / 0 : 1
    after(1000, noop)
  view
    text (full ? "Full" : "Window")
"#,
        window(true),
    );
    let original = h.window.placement.get();

    let since = journal_end(&h.p);
    assert!(h.sync(Some(true), UpdateSource::Command, 1.));
    assert!(!h.fullscreen.confirmed());
    assert!(!h.agent_fullscreen());
    assert_eq!(h.window.placement.get(), original);
    assert_eq!(h.window.calls.get(), (1, 1, 0));
    assert_eq!(h.mode(), DisplayMode::Standalone);
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("requestFullscreen refused:"),
        "expected requestFullscreen refusal in journal: {logs}"
    );
    // The next redraw's Draw sync must succeed cleanly rather than retrying the refused commit.
    assert_eq!(h.draw(2.), DrawFit::Ready(None));
    // Retrying the command after rollback also refuses cleanly without sticking in full screen.
    assert!(h.sync(Some(true), UpdateSource::Command, 3.));
    assert!(!h.fullscreen.confirmed());
    assert_eq!(h.window.placement.get(), original);
    assert_eq!(h.window.calls.get(), (2, 2, 0));

    // Entry with an empty first client frame retains its pending rollback until the first
    // publishable frame arrives (via either External resize or pre-paint Draw).
    for (step, source) in [(3.1, UpdateSource::External), (3.4, UpdateSource::Draw)] {
        assert!(!h.sync_with(Some(true), UpdateSource::Command, step, true));
        assert!(h.fullscreen.confirmed());
        assert!(h.fullscreen.has_pending_transition());
        assert_eq!(h.mode(), DisplayMode::Standalone);
        // A duplicate command while the frame is still empty preserves the pending entry.
        assert!(!h.sync_with(Some(true), UpdateSource::Command, step + 0.1, true));
        assert!(h.fullscreen.has_pending_transition());
        let since = journal_end(&h.p);
        assert!(h.sync(None, source, step + 0.2));
        assert!(!h.fullscreen.has_pending_transition());
        assert!(!h.fullscreen.confirmed());
        assert!(!h.window.borderless.get());
        assert_eq!(h.window.placement.get(), original);
        assert_eq!(h.mode(), DisplayMode::Standalone);
        let logs = exact_runner::agent::logs(h.p.host().runner(), since);
        assert!(
            logs.contains("requestFullscreen refused:"),
            "expected deferred-frame requestFullscreen refusal in journal: {logs}"
        );
        assert_eq!(h.draw(step + 0.25), DrawFit::Ready(None));
    }

    // When entry rollback itself fails (`restore_fails`), Draw stays non-fatal and agent state
    // reports the visible borderless frame even though Contract stayed standalone.
    h.window.restore_fails.set(true);
    assert!(!h.sync(Some(true), UpdateSource::Command, 4.));
    assert!(h.fullscreen.confirmed());
    assert!(h.agent_fullscreen());
    assert_eq!(h.draw(5.), DrawFit::Refused);
    assert!(h.fullscreen.draw_refused(&h.p));
    h.window.restore_fails.set(false);
    assert!(!h.sync(Some(false), UpdateSource::Command, 6.));
    assert!(!h.agent_fullscreen());
    assert_eq!(h.draw(7.), DrawFit::Ready(None));
    assert!(!h.fullscreen.has_refused_draw());
}

#[test]
fn refused_viewport_publication_on_exit_restores_fullscreen_and_keeps_redraw_alive() {
    let mut h = SyncHarness::new(WATCH_EXIT_APP, window(true));
    let original = h.window.placement.get();
    assert!(original.maximized);

    // Enter full screen cleanly from the maximized placement.
    assert!(!h.sync(Some(true), UpdateSource::Command, 1.));
    assert!(h.fullscreen.confirmed());
    assert_eq!(h.mode(), DisplayMode::Fullscreen);
    assert_eq!(h.window.calls.get(), (1, 0, 0));

    // Arm the task whose key divides by zero once not full screen, then exitFullscreen().
    h.tap("arm");
    let captures_before = h.window.captures.get();
    let since = journal_end(&h.p);
    assert!(h.sync(Some(false), UpdateSource::Command, 2.));
    assert_eq!(
        h.window.captures.get(),
        captures_before,
        "saved placement must not be overwritten before exit publication succeeds"
    );
    assert!(h.fullscreen.confirmed());
    assert!(h.window.borderless.get());
    assert_eq!(h.window.placement.get().rect, h.window.monitor.get());
    assert_eq!(h.window.calls.get(), (2, 1, 0));
    assert_eq!(h.mode(), DisplayMode::Fullscreen);
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("exitFullscreen refused:") && logs.contains("watchExit"),
        "expected exitFullscreen refusal in journal: {logs}"
    );
    assert_eq!(h.draw(3.), DrawFit::Ready(None));

    // A deferred exit requested while minimized also rolls back on return if publication refuses,
    // and agent state preserves the last visible full-screen observation while minimized.
    h.window.unavailable.set(Some("the window is minimized"));
    h.window.borderless.set(false);
    assert!(!h.sync(None, UpdateSource::External, 4.));
    assert!(!h.fullscreen.confirmed());
    assert!(h.agent_fullscreen());
    assert!(!h.sync(Some(false), UpdateSource::Command, 5.));
    assert!(h.agent_fullscreen());
    assert_eq!(h.window.calls.get(), (2, 1, 0));
    let since = journal_end(&h.p);
    h.window.unavailable.set(None);
    h.window.borderless.set(true);
    assert!(h.sync(None, UpdateSource::External, 6.));
    assert!(h.fullscreen.confirmed());
    assert!(h.window.borderless.get());
    assert_eq!(h.window.calls.get(), (3, 2, 0));
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("exitFullscreen refused:") && logs.contains("watchExit"),
        "expected deferred exitFullscreen refusal in journal: {logs}"
    );
    assert_eq!(h.draw(7.), DrawFit::Ready(None));

    // Deferred exit while minimized also rolls back when the monitor's resolution changed while
    // minimized, and when the first restored observation carries an empty client size.
    h.window.unavailable.set(Some("the window is minimized"));
    h.window.borderless.set(false);
    assert!(!h.sync(None, UpdateSource::External, 7.1));
    assert!(!h.sync(Some(false), UpdateSource::Command, 7.2));
    let resized_monitor = [1920, 0, 4480, 1440];
    h.window.monitor.set(resized_monitor);
    h.window.unavailable.set(None);
    h.window.borderless.set(true);
    assert!(!h.sync_with(None, UpdateSource::External, 7.3, true));
    assert!(h.fullscreen.has_pending_transition());
    let since = journal_end(&h.p);
    assert!(h.sync(None, UpdateSource::Draw, 7.4));
    assert!(!h.fullscreen.has_pending_transition());
    assert!(h.fullscreen.confirmed());
    assert_eq!(h.window.placement.get().rect, resized_monitor);
    assert_eq!(h.mode(), DisplayMode::Fullscreen);
    assert_eq!(h.p.viewport(), (2560., 1440.));
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("exitFullscreen refused:") && logs.contains("watchExit"),
        "expected resized deferred exit refusal in journal: {logs}"
    );
    assert_eq!(h.draw(7.5), DrawFit::Ready(None));

    // If rollback's enter strips styles with stale bounds, refit completes full screen instead of
    // restoring a windowed frame.
    h.window.stale_enter_bounds.set(true);
    assert!(h.sync(Some(false), UpdateSource::Command, 7.6));
    h.window.stale_enter_bounds.set(false);
    assert!(h.fullscreen.confirmed());
    assert!(h.window.borderless.get());
    assert_eq!(h.window.placement.get().rect, resized_monitor);
    assert_eq!(h.draw(7.7), DrawFit::Ready(None));
    assert_eq!(h.window.calls.get(), (5, 4, 1));

    // If leave strips the borderless frame and then SetWindowPlacement fails (directly or on a
    // deferred command exit), rollback still re-enters full screen when publication refuses.
    h.window.leave_strips_then_fails.set(true);
    let since = journal_end(&h.p);
    assert!(h.sync(Some(false), UpdateSource::Command, 7.75));
    assert!(h.fullscreen.confirmed());
    assert!(h.window.borderless.get());
    assert_eq!(h.mode(), DisplayMode::Fullscreen);
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("SetWindowPlacement failed") && logs.contains("watchExit"),
        "expected partial leave error and watchExit rollback in journal: {logs}"
    );
    h.window.unavailable.set(Some("the window is minimized"));
    h.window.borderless.set(false);
    assert!(!h.sync(None, UpdateSource::External, 7.76));
    assert!(!h.sync(Some(false), UpdateSource::Command, 7.77));
    h.window.unavailable.set(None);
    h.window.borderless.set(true);
    assert!(h.sync(None, UpdateSource::External, 7.78));
    assert!(h.fullscreen.confirmed());
    assert!(h.window.borderless.get());
    assert_eq!(h.mode(), DisplayMode::Fullscreen);
    h.window.leave_strips_then_fails.set(false);

    // Once disarmed, even a partial leave publishes standalone while retaining saved placement
    // until a follow-up exit completes the restore.
    h.tap("disarm");
    h.window.leave_strips_then_fails.set(true);
    assert!(!h.sync(Some(false), UpdateSource::Command, 7.9));
    assert!(!h.fullscreen.confirmed());
    assert_eq!(h.mode(), DisplayMode::Standalone);
    h.window.leave_strips_then_fails.set(false);
    assert!(!h.sync(Some(false), UpdateSource::Command, 8.));
    assert!(!h.fullscreen.confirmed());
    assert!(!h.window.borderless.get());
    assert_eq!(h.window.placement.get(), original);
    assert_eq!(h.mode(), DisplayMode::Standalone);
    assert_eq!(h.p.viewport(), (800., 600.));
    assert_eq!(h.window.calls.get(), (7, 8, 1));

    // When re-entering full screen itself fails during exit rollback, journal both causes, keep
    // `confirmed()` and agent `state.windows[0].fullScreen` aligned with the visible decorated
    // frame, keep redraws non-fatal without spinning or spamming, and recover once cleared.
    assert!(!h.sync(Some(true), UpdateSource::Command, 9.));
    assert!(h.agent_fullscreen());
    h.tap("arm");
    h.window.accept.set(false);
    let since = journal_end(&h.p);
    assert!(!h.sync(Some(false), UpdateSource::Command, 10.));
    assert!(!h.fullscreen.confirmed());
    assert_eq!(h.mode(), DisplayMode::Fullscreen);
    assert!(!h.agent_fullscreen());
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("exitFullscreen refused:") && logs.contains("restoring full screen failed:"),
        "expected failed rollback refusal in journal: {logs}"
    );
    assert_eq!(h.draw(11.), DrawFit::Refused);
    assert!(h.fullscreen.draw_refused(&h.p));
    let after_first_draw = journal_end(&h.p);
    assert_eq!(h.draw(12.), DrawFit::Refused);
    assert_eq!(
        journal_end(&h.p),
        after_first_draw,
        "unchanged refused redraw must not spam the journal"
    );
    h.tap("disarm");
    assert!(!h.fullscreen.draw_refused(&h.p));
    assert!(h.fullscreen.has_refused_draw());
    assert_eq!(h.draw(13.), DrawFit::Ready(Some(1.0)));
    assert!(!h.fullscreen.has_refused_draw());
    assert_eq!(h.mode(), DisplayMode::Standalone);
    assert_eq!(h.p.viewport(), (800., 600.));
    assert_eq!(h.draw(14.), DrawFit::Ready(None));
}

#[test]
fn refused_exit_rollback_returns_to_the_monitor_the_window_was_full_screen_on() {
    let monitor_a = [0, 0, 1920, 1080];
    let monitor_b = [1920, 0, 3840, 1080];
    let original = Placement {
        rect: [100, 100, 900, 700],
        maximized: false,
    };
    let win = window(true);
    win.monitors.set(Some((monitor_a, monitor_b)));
    win.monitor.set(monitor_a);
    win.placement.set(original);
    let mut h = SyncHarness::new(WATCH_EXIT_APP, win);

    assert!(!h.sync(Some(true), UpdateSource::Command, 1.));
    assert_eq!(h.window.placement.get().rect, monitor_a);
    // Move the full-screen window to equal-sized monitor B while saved placement stays on A.
    h.window.monitor.set(monitor_b);
    h.window.placement.set(Placement {
        rect: monitor_b,
        maximized: false,
    });
    assert!(!h.sync(None, UpdateSource::External, 2.));

    // Direct refused exit: leave moves the window back to A, rollback must return it to B.
    h.tap("arm");
    assert!(h.sync(Some(false), UpdateSource::Command, 3.));
    assert!(h.fullscreen.confirmed());
    assert_eq!(h.window.placement.get().rect, monitor_b);
    assert_eq!(h.window.monitor.get(), monitor_b);
    assert_eq!(h.draw(4.), DrawFit::Ready(None));

    // Deferred refused exit while minimized on B must also roll back to monitor B.
    h.window.unavailable.set(Some("the window is minimized"));
    h.window.borderless.set(false);
    assert!(!h.sync(None, UpdateSource::External, 5.));
    assert!(!h.sync(Some(false), UpdateSource::Command, 6.));
    h.window.unavailable.set(None);
    h.window.borderless.set(true);
    assert!(h.sync(None, UpdateSource::External, 7.));
    assert!(h.fullscreen.confirmed());
    assert_eq!(h.window.placement.get().rect, monitor_b);
    assert_eq!(h.window.monitor.get(), monitor_b);

    // Corrective refit moves an entry that landed on monitor A back onto monitor B; if refit
    // fails or leaves the window on A, rollback must report failure rather than accept monitor A.
    h.window.enter_ignores_target.set(true);
    assert!(h.sync(Some(false), UpdateSource::Command, 7.2));
    assert_eq!(h.window.placement.get().rect, monitor_b);
    assert_eq!(h.window.monitor.get(), monitor_b);

    h.window.refit_fails.set(true);
    let since = journal_end(&h.p);
    assert!(!h.sync(Some(false), UpdateSource::Command, 7.4));
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("restoring full screen failed: could not refit the window"),
        "expected refit error in journal: {logs}"
    );
    h.window.refit_fails.set(false);
    // Return to monitor B and verify a silent wrong-monitor refit also fails rollback.
    h.window.monitor.set(monitor_b);
    h.window.placement.set(Placement {
        rect: monitor_b,
        maximized: false,
    });
    assert!(!h.sync(None, UpdateSource::External, 7.5));
    h.window.refit_ignores_target.set(true);
    let since = journal_end(&h.p);
    assert!(!h.sync(Some(false), UpdateSource::Command, 7.6));
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("restoring full screen failed: Windows did not apply the full-screen frame"),
        "expected target mismatch refusal in journal: {logs}"
    );
    h.window.enter_ignores_target.set(false);
    h.window.refit_ignores_target.set(false);

    // If monitor B is unplugged, rollback resolves to monitor A and succeeds there.
    h.window.monitor.set(monitor_b);
    h.window.placement.set(Placement {
        rect: monitor_b,
        maximized: false,
    });
    assert!(!h.sync(None, UpdateSource::External, 7.7));
    h.window.monitors.set(None);
    h.window.monitor.set(monitor_a);
    assert!(h.sync(Some(false), UpdateSource::Command, 7.8));
    assert!(h.fullscreen.confirmed());
    assert_eq!(h.window.placement.get().rect, monitor_a);
    h.window.monitors.set(Some((monitor_a, monitor_b)));

    // Once disarmed, exiting restores monitor A's original placement.
    h.tap("disarm");
    assert!(!h.sync(Some(false), UpdateSource::Command, 8.));
    assert!(!h.fullscreen.confirmed());
    assert_eq!(h.window.placement.get(), original);
    assert_eq!(h.window.monitor.get(), monitor_a);
}

#[test]
fn an_enabled_overlay_reports_zero_titlebar_area_in_full_screen() {
    let mut p = boot_presenter(
        r#"component App
  view
    main
      box width="env(titlebar-area-width, 40px)" height="env(titlebar-area-height, 40px)" testId="bar"
"#,
        false,
    );
    let window = window(true);
    let mut fullscreen = Fullscreen::new();
    let area = Rect::new(0., 0., 660., 32.);
    let mut scale = 1.0;

    let windowed = WindowFrame {
        pixel_size: (800, 600),
        scale: 1.0,
        minimized: false,
        overlay: true,
        measured_area: Some(area),
    };
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    scale = fullscreen
        .publish_display(&mut p, 0., scale, windowed, UpdateSource::Command)
        .unwrap()
        .unwrap();
    assert_eq!(frame_size(&p, "bar"), (660., 32.));
    assert_eq!(
        p.host().runner().viewport().preferences.display_mode,
        DisplayMode::WindowControlsOverlay
    );

    // Entering full screen hides the caption: the enabled overlay publishes zero so a nonzero
    // CSS fallback does not keep a title row.
    fullscreen.set(&window, true).unwrap();
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (true, None));
    let full = WindowFrame {
        pixel_size: (1920, 1080),
        scale: 1.0,
        minimized: false,
        overlay: true,
        measured_area: None,
    };
    scale = fullscreen
        .publish_display(&mut p, 1., scale, full, UpdateSource::Command)
        .unwrap()
        .unwrap();
    assert_eq!(p.host().kernel().env().titlebar_area, Some(Rect::default()));
    assert_eq!(frame_size(&p, "bar"), (0., 0.));
    assert_eq!(
        p.host().runner().viewport().preferences.display_mode,
        DisplayMode::Fullscreen
    );

    // Leaving full screen restores the measured overlay rectangle.
    fullscreen.set(&window, false).unwrap();
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    scale = fullscreen
        .publish_display(&mut p, 2., scale, windowed, UpdateSource::Command)
        .unwrap()
        .unwrap();
    assert_eq!(p.host().kernel().env().titlebar_area, Some(area));
    assert_eq!(frame_size(&p, "bar"), (660., 32.));

    // Without an enabled overlay, the title-bar area stays undefined and takes the CSS fallback.
    fullscreen.set(&window, true).unwrap();
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (true, None));
    let plain_full = WindowFrame {
        overlay: false,
        ..full
    };
    assert!(fullscreen
        .publish_display(&mut p, 3., scale, plain_full, UpdateSource::Command)
        .unwrap()
        .is_some());
    assert_eq!(p.host().kernel().env().titlebar_area, None);
    assert_eq!(frame_size(&p, "bar"), (40., 40.));
}

#[test]
fn a_scale_change_in_full_screen_commits_width_and_scale_together() {
    let mut p = boot_presenter(
        r#"shape V
  width: number
  height: number
  displayMode: string
  devicePixelRatio: option<number>
component App
  resource v = exactViewport() as shape V
  derive dpr = match v.devicePixelRatio { case some(n) => n, case none => 0 }
  view
    main
      if v.width * dpr == 1920
        input aria-label="Name" testId="name"
"#,
        false,
    );
    let window = window(true);
    let mut fullscreen = Fullscreen::new();
    fullscreen.set(&window, true).unwrap();
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (true, None));
    let mut scale = 1.0;
    let full_100 = WindowFrame {
        pixel_size: (1920, 1080),
        scale: 1.0,
        minimized: false,
        overlay: true,
        measured_area: None,
    };
    scale = fullscreen
        .publish_display(&mut p, 0., scale, full_100, UpdateSource::Command)
        .unwrap()
        .unwrap();
    let field = p.host().kernel().find_by_test_id("name");
    assert_eq!(field.len(), 1);

    // Scaling 100% -> 150% while already full screen keeps mode and title-bar area unchanged;
    // width (1920 -> 1280) and scale (1 -> 1.5) must still commit in one update.
    let since = journal_end(&p);
    let full_150 = WindowFrame {
        scale: 1.5,
        ..full_100
    };
    scale = fullscreen
        .publish_display(&mut p, 1., scale, full_150, UpdateSource::External)
        .unwrap()
        .unwrap();
    let (v, commits) = viewport_reads(&p, since);
    assert_eq!(
        v,
        serde_json::json!({
            "width": 1280, "height": 720,
            "displayMode": "fullscreen", "devicePixelRatio": 1.5
        })
    );
    assert_eq!(commits, 1);
    assert_eq!(p.host().kernel().find_by_test_id("name"), field);

    // The same holds when the DPI change is first seen in pre-paint draw sync.
    let since = journal_end(&p);
    assert!(fullscreen
        .publish_display(&mut p, 2., scale, full_100, UpdateSource::Draw)
        .unwrap()
        .is_some());
    let (v, commits) = viewport_reads(&p, since);
    assert_eq!(
        v,
        serde_json::json!({
            "width": 1920, "height": 1080,
            "displayMode": "fullscreen", "devicePixelRatio": 1
        })
    );
    assert_eq!(commits, 1);
    assert_eq!(p.host().kernel().find_by_test_id("name"), field);
}

#[test]
fn minimizing_preserves_the_published_display_mode_and_titlebar_area() {
    let mut p = boot_presenter(
        r#"shape V
  width: number
  height: number
  displayMode: string
component App
  resource v = exactViewport() as shape V
  view
    main
      box width="env(titlebar-area-width, 40px)" height="env(titlebar-area-height, 40px)" testId="bar"
"#,
        false,
    );
    let window = window(true);
    let original = window.placement.get();
    let mut fullscreen = Fullscreen::new();
    let area = Rect::new(0., 0., 660., 32.);
    let mut scale = 1.0;

    let windowed = WindowFrame {
        pixel_size: (800, 600),
        scale: 1.0,
        minimized: false,
        overlay: true,
        measured_area: Some(area),
    };
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    scale = fullscreen
        .publish_display(&mut p, 0., scale, windowed, UpdateSource::Command)
        .unwrap()
        .unwrap();

    // Minimizing a window-controls-overlay window leaves mode, area and viewport untouched.
    let since = journal_end(&p);
    let iconic = WindowFrame {
        pixel_size: (0, 0),
        minimized: true,
        measured_area: None,
        ..windowed
    };
    assert_eq!(
        fullscreen
            .publish_display(&mut p, 1., scale, iconic, UpdateSource::External)
            .unwrap(),
        None
    );
    assert_eq!(viewport_reads(&p, since).1, 0);
    assert_eq!(p.host().kernel().env().titlebar_area, Some(area));
    assert_eq!(
        p.host().runner().viewport().preferences.display_mode,
        DisplayMode::WindowControlsOverlay
    );
    assert_eq!(p.viewport(), (800., 600.));

    // Enter full screen, then minimize: observe marks availability false while the published
    // mode, title-bar area and viewport remain full screen.
    fullscreen.set(&window, true).unwrap();
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (true, None));
    let full = WindowFrame {
        pixel_size: (1920, 1080),
        scale: 1.0,
        minimized: false,
        overlay: true,
        measured_area: None,
    };
    scale = fullscreen
        .publish_display(&mut p, 2., scale, full, UpdateSource::Command)
        .unwrap()
        .unwrap();

    let since = journal_end(&p);
    window.unavailable.set(Some("the window is minimized"));
    window.borderless.set(false);
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    assert_eq!(
        fullscreen
            .publish_display(&mut p, 3., scale, iconic, UpdateSource::External)
            .unwrap(),
        None
    );
    // Zero client size without the minimized flag also preserves the published facts.
    let empty = WindowFrame {
        minimized: false,
        ..iconic
    };
    assert_eq!(
        fullscreen
            .publish_display(&mut p, 4., scale, empty, UpdateSource::External)
            .unwrap(),
        None
    );
    assert_eq!(viewport_reads(&p, since).1, 0);
    assert_eq!(
        p.host().runner().viewport().preferences.display_mode,
        DisplayMode::Fullscreen
    );
    assert_eq!(p.host().kernel().env().titlebar_area, Some(Rect::default()));
    assert_eq!(p.viewport(), (1920., 1080.));

    // A deferred exit requested while minimized still restores placement on return.
    fullscreen.set(&window, false).unwrap();
    assert_eq!(window.calls.get(), (1, 0, 0));
    window.unavailable.set(None);
    window.borderless.set(true);
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    assert_eq!(window.placement.get(), original);
    assert_eq!(window.calls.get(), (1, 1, 0));
    assert!(fullscreen
        .publish_display(&mut p, 5., scale, windowed, UpdateSource::External)
        .unwrap()
        .is_some());
    assert_eq!(
        p.host().runner().viewport().preferences.display_mode,
        DisplayMode::WindowControlsOverlay
    );
    assert_eq!(p.host().kernel().env().titlebar_area, Some(area));
    assert_eq!(p.viewport(), (800., 600.));
}

#[test]
fn command_transitions_never_renew_the_geometry_budget() {
    let mut p = boot_presenter(
        r#"shape Rect
  x: number
  y: number
  width: number
  height: number
shape G
  frame: option<Rect>
component App
  state clicks = 0
  action toggle
    clicks = clicks + 1
    requestFullscreen()
  resource g = exactGeometry("hero") as shape G
  derive last = match g.frame { case some(f) => f.width, case none => 0 }
  view
    main width="100%" height="100%"
      column id="hero" testId="hero" width=(last + 1) height=40
      button "Full" press=toggle testId="toggle"
"#,
        true,
    );
    let hero = |p: &Presenter<()>| frame_size(p, "hero").0;
    let area = Rect::new(0., 0., 660., 32.);
    let window = window(true);
    let mut fullscreen = Fullscreen::new();
    let mut scale = 1.0;

    // Exhaust the boot's eight-correction budget without a person's act.
    assert_eq!(p.resize(800., 500.), None);
    let spent = hero(&p);
    assert_eq!(p.resize(800., 600.), None);
    assert_eq!(hero(&p), spent, "budget is spent");

    let windowed = WindowFrame {
        pixel_size: (800, 600),
        scale: 1.0,
        minimized: false,
        overlay: true,
        measured_area: Some(area),
    };
    let full = WindowFrame {
        pixel_size: (1920, 1080),
        scale: 1.0,
        minimized: false,
        overlay: true,
        measured_area: None,
    };

    // 1. A timer-driven requestFullscreen() must not renew the spent budget, nor may the
    // follow-up WindowEvent::Resized carrying the same confirmed frame.
    fullscreen.set(&window, true).unwrap();
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (true, None));
    scale = fullscreen
        .publish_display(&mut p, 1., scale, full, UpdateSource::Command)
        .unwrap()
        .unwrap();
    assert_eq!(hero(&p), spent);
    assert_eq!(
        fullscreen
            .publish_display(&mut p, 2., scale, full, UpdateSource::External)
            .unwrap(),
        None
    );
    assert_eq!(hero(&p), spent);

    // 2. A deferred command exit while minimized restores on return without renewing, even
    // though the unminimize arrives as an external resize event.
    window.unavailable.set(Some("the window is minimized"));
    window.borderless.set(false);
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    fullscreen.set(&window, false).unwrap();
    window.unavailable.set(None);
    window.borderless.set(true);
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    scale = fullscreen
        .publish_display(&mut p, 3., scale, windowed, UpdateSource::External)
        .unwrap()
        .unwrap();
    assert_eq!(hero(&p), spent);

    // 3. A button press renews the budget once; its queued requestFullscreen() confirmation
    // outside the act must not renew it a second time.
    let button = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("toggle")[0]).unwrap().id
    };
    p.person(4., |p| p.tap(button)).unwrap();
    let after_press = hero(&p);
    assert_eq!(after_press, spent + 8.);
    fullscreen.set(&window, true).unwrap();
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (true, None));
    scale = fullscreen
        .publish_display(&mut p, 5., scale, full, UpdateSource::Command)
        .unwrap()
        .unwrap();
    assert_eq!(hero(&p), after_press);

    // 4. A reload changing only the overlay on a draw sync must not renew the budget.
    let plain_full = WindowFrame {
        overlay: false,
        ..full
    };
    scale = fullscreen
        .publish_display(&mut p, 6., scale, plain_full, UpdateSource::Draw)
        .unwrap()
        .unwrap();
    assert_eq!(hero(&p), after_press);

    // 5. Independently observed user/system changes (an external exit and a native scale
    // change) each renew the budget once.
    window.borderless.set(false);
    assert_eq!(fullscreen.observe(&window, false).unwrap(), (false, None));
    scale = fullscreen
        .publish_display(&mut p, 7., scale, windowed, UpdateSource::External)
        .unwrap()
        .unwrap();
    assert_eq!(hero(&p), after_press + 8.);

    let scaled = WindowFrame {
        scale: 1.5,
        ..windowed
    };
    assert!(fullscreen
        .publish_display(&mut p, 8., scale, scaled, UpdateSource::External)
        .unwrap()
        .is_some());
    assert_eq!(hero(&p), after_press + 16.);
}

#[test]
fn fullscreen_fact_publishes_atomically_and_rolls_back_on_refusal() {
    let mut h = SyncHarness::new(
        r#"shape V
  width: number
  displayMode: string
  fullscreen: bool
component App
  resource v = exactViewport() as shape V
  view
    text `${v.width}|${v.displayMode}|${v.fullscreen}` testId="out"
"#,
        window(true),
    );
    let label = |p: &Presenter<()>| {
        let k = p.host().kernel();
        let node = k.node_by_key(k.find_by_test_id("out")[0]).unwrap();
        node.props
            .str(exact_kernel::PropId::Text)
            .unwrap_or_default()
            .to_owned()
    };
    let device_fs = |h: &mut SyncHarness| {
        #[cfg(not(windows))]
        let reply = crate::window_agent::answer_window(
            &mut h.p,
            r#"{"op":"state"}"#,
            h.scale as f32,
            h.fullscreen.reported_fullscreen(),
        );
        #[cfg(windows)]
        let reply = crate::window::agent::answer_window(
            &mut h.p,
            r#"{"op":"state"}"#,
            h.scale as f32,
            h.fullscreen.reported_fullscreen(),
        );
        let parsed: serde_json::Value = serde_json::from_str(&reply).unwrap();
        (
            parsed["device"]["fullscreen"].as_bool().unwrap(),
            parsed["windows"][0]["fullScreen"].as_bool().unwrap(),
        )
    };
    assert_eq!(label(&h.p), "800|standalone|false");
    assert_eq!(device_fs(&mut h), (false, false));

    assert!(!h.sync(Some(true), UpdateSource::Command, 1.));
    assert_eq!(label(&h.p), "1920|fullscreen|true");
    assert_eq!(device_fs(&mut h), (true, true));

    assert!(!h.sync(Some(false), UpdateSource::Command, 2.));
    assert_eq!(label(&h.p), "800|standalone|false");
    assert_eq!(device_fs(&mut h), (false, false));

    let mut trapped = SyncHarness::new(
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
        window(true),
    );
    assert!(trapped.sync(Some(true), UpdateSource::Command, 1.));
    assert!(!trapped.p.host().runner().viewport().preferences.fullscreen);
    assert_eq!(label(&trapped.p), "win");
    assert_eq!(device_fs(&mut trapped), (false, false));
}
