//! Linux desktop window specification and lifecycle state (LLP 1133.025,
//! 2026-12-02; LLP 1015 §7). Pure Rust so the state machine, receipt parsing, token expiry,
//! and presenter page-visibility transitions are unit-tested on macOS too.

use crate::event_loop::LocalPlan;
use exact_painted::app::LaunchArgument;
use exact_painted::Presenter;
use exact_runner::DataSource;
use std::time::{Duration, Instant};

/// Activation tokens received from a panel (`ProvideXdgActivationToken`) or
/// launcher (`org.freedesktop.Application.Activate`) expire after five seconds
/// if unused, matching typical Wayland compositor token lifetimes.
pub(crate) const ACTIVATION_TOKEN_TTL: Duration = Duration::from_secs(5);

/// Refusal logged when an app calls `hideWindow()` without `keepRunning`.
pub(crate) const HIDE_WINDOW_REFUSED: &str = "hideWindow refused: the app ends without its window; it keeps running with host.linux.window.keepRunning";

/// The `host.linux.window` specification embedded in `compat.json`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct WindowSpec {
    /// Initial logical width, overridden by `EXACT_SIZE`.
    pub(crate) width: Option<f32>,
    /// Initial logical height, overridden by `EXACT_SIZE`.
    pub(crate) height: Option<f32>,
    /// Minimum logical width.
    pub(crate) min_width: Option<f32>,
    /// Minimum logical height.
    pub(crate) min_height: Option<f32>,
    /// Whether closing the window hides it while the session keeps running.
    pub(crate) keep_running: bool,
}

impl WindowSpec {
    /// Parse `compat.embedded.window` produced by `bake/src/receipt.rs`.
    pub(crate) fn from_receipt(receipt: &serde_json::Value) -> Self {
        let Some(window) = receipt
            .pointer("/embedded/window")
            .and_then(serde_json::Value::as_object)
        else {
            return Self::default();
        };
        let positive = |key: &str| {
            window
                .get(key)
                .and_then(serde_json::Value::as_f64)
                .filter(|v| v.is_finite() && *v > 0.0)
                .map(|v| v as f32)
        };
        Self {
            width: positive("width"),
            height: positive("height"),
            min_width: positive("minWidth"),
            min_height: positive("minHeight"),
            keep_running: window
                .get("keepRunning")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
        }
    }

    /// Initial logical window size. `EXACT_SIZE` wins over manifest defaults;
    /// otherwise manifest bounds apply and are clamped up to any minimums.
    pub(crate) fn initial_size(&self, fallback: (f32, f32), exact_size_set: bool) -> (f32, f32) {
        if exact_size_set {
            return fallback;
        }
        let mut width = self.width.unwrap_or(fallback.0);
        let mut height = self.height.unwrap_or(fallback.1);
        if let Some(min_w) = self.min_width {
            width = width.max(min_w);
        }
        if let Some(min_h) = self.min_height {
            height = height.max(min_h);
        }
        (width, height)
    }

    /// Minimum logical inner size for winit when either minimum is declared.
    pub(crate) fn min_size(&self) -> Option<(f32, f32)> {
        (self.min_width.is_some() || self.min_height.is_some()).then_some((
            self.min_width.unwrap_or(0.0),
            self.min_height.unwrap_or(0.0),
        ))
    }
}

/// Normalize an activation token from environment or D-Bus `platform_data`.
pub(crate) fn normalize_token(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Extract the best startup activation token from `XDG_ACTIVATION_TOKEN` or
/// `DESKTOP_STARTUP_ID`.
pub(crate) fn extract_startup_token(
    xdg: Option<&str>,
    desktop_startup: Option<&str>,
) -> Option<String> {
    normalize_token(xdg).or_else(|| normalize_token(desktop_startup))
}

/// Read the launch activation token once and remove both startup notification
/// variables from the process environment so child processes (e.g. shells)
/// never inherit a stale token.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn take_startup_activation_token() -> Option<String> {
    let xdg = std::env::var("XDG_ACTIVATION_TOKEN").ok();
    let desktop = std::env::var("DESKTOP_STARTUP_ID").ok();
    std::env::remove_var("XDG_ACTIVATION_TOKEN");
    std::env::remove_var("DESKTOP_STARTUP_ID");
    extract_startup_token(xdg.as_deref(), desktop.as_deref())
}

/// Single-use, short-lived Wayland activation token.
#[derive(Default)]
pub(crate) struct PendingToken {
    slot: Option<(String, Instant)>,
}

impl PendingToken {
    /// Store a fresh token, replacing any older unused one. Empty tokens are ignored.
    pub(crate) fn store(&mut self, token: &str, now: Instant) {
        if let Some(clean) = normalize_token(Some(token)) {
            self.slot = Some((clean, now));
        }
    }

    /// Consume the token if it has not expired.
    pub(crate) fn take(&mut self, now: Instant) -> Option<String> {
        let (token, at) = self.slot.take()?;
        (now.saturating_duration_since(at) <= ACTIVATION_TOKEN_TTL).then_some(token)
    }

    /// Discard any unused token (for example, after hiding the window).
    pub(crate) fn clear(&mut self) {
        self.slot = None;
    }
}

/// What a `WindowEvent::CloseRequested` should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseAction {
    /// Destroy the window surface and keep the session running (`keepRunning`).
    Hide,
    /// Ask `beforeunload`; exit if not vetoed.
    AskBeforeUnload,
    /// Exit immediately without asking `beforeunload` again (`close()` or already ending).
    Exit,
}

/// What a Contract `hideWindow()` command should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HideAction {
    /// Destroy the current window surface and put the page away.
    Hide,
    /// The window is already hidden; no-op.
    AlreadyHidden,
    /// Refused because closing ends the app; log the message to the journal.
    Refused(&'static str),
}

/// Pure lifecycle state shared by the desktop window event loop and unit tests.
pub(crate) struct LifecycleState<W: Copy + Eq> {
    /// Whether user close and `hideWindow()` keep the session running.
    pub(crate) keep_running: bool,
    /// Whether the window surface is intentionally hidden.
    pub(crate) hidden: bool,
    /// Whether the app called `close()` directly.
    pub(crate) closing: bool,
    /// Whether teardown has begun.
    pub(crate) ended: bool,
    /// Surface id intentionally dropped to hide; its `Destroyed` event must not exit.
    withdrawn: Option<W>,
    /// Last logical size remembered across hide/recreate.
    pub(crate) last_logical_size: Option<(f32, f32)>,
    /// Pending single-use activation token from tray or launcher handoff.
    pub(crate) pending_token: PendingToken,
    /// Single-instance hand-off arguments received before the session boots.
    pending_handoffs: Vec<LaunchArgument>,
}

impl<W: Copy + Eq> LifecycleState<W> {
    /// Create lifecycle state for a desktop window session.
    pub(crate) fn new(keep_running: bool, initial_size: (f32, f32)) -> Self {
        Self {
            keep_running,
            hidden: false,
            closing: false,
            ended: false,
            withdrawn: None,
            last_logical_size: Some(initial_size),
            pending_token: PendingToken::default(),
            pending_handoffs: Vec::new(),
        }
    }

    /// Hold hand-off arguments that arrived before the session booted.
    pub(crate) fn queue_handoffs(&mut self, arguments: Vec<LaunchArgument>) {
        self.pending_handoffs.extend(arguments);
    }

    /// Drain queued pre-boot hand-off arguments in arrival order.
    pub(crate) fn take_handoffs(&mut self) -> Vec<LaunchArgument> {
        std::mem::take(&mut self.pending_handoffs)
    }

    /// Decide how to handle `WindowEvent::CloseRequested`.
    pub(crate) fn on_close_requested(&self) -> CloseAction {
        if self.ended || self.closing {
            return CloseAction::Exit;
        }
        if self.keep_running {
            CloseAction::Hide
        } else {
            CloseAction::AskBeforeUnload
        }
    }

    /// Decide how to handle `hideWindow()`.
    pub(crate) fn on_hide_window(&self) -> HideAction {
        if !self.keep_running {
            return HideAction::Refused(HIDE_WINDOW_REFUSED);
        }
        if self.hidden {
            HideAction::AlreadyHidden
        } else {
            HideAction::Hide
        }
    }

    /// Record that `window_id` was intentionally dropped to hide the window.
    pub(crate) fn mark_hidden(&mut self, window_id: W, logical_size: (f32, f32)) {
        self.hidden = true;
        self.withdrawn = Some(window_id);
        if logical_size.0 > 0.0 && logical_size.1 > 0.0 {
            self.last_logical_size = Some(logical_size);
        }
        self.pending_token.clear();
    }

    /// Record that a fresh window surface has been created.
    pub(crate) fn mark_shown(&mut self) {
        self.hidden = false;
        self.withdrawn = None;
    }

    /// Record an explicit app `close()`.
    pub(crate) fn mark_closing(&mut self) {
        self.closing = true;
    }

    /// Handle `WindowEvent::Destroyed`. Returns `true` when the event loop
    /// should exit, or `false` when `window_id` was intentionally withdrawn.
    pub(crate) fn on_window_destroyed(&mut self, window_id: W) -> bool {
        if self.withdrawn == Some(window_id) {
            self.withdrawn = None;
            return false;
        }
        !self.hidden
    }

    /// Begin teardown once; returns `true` only on the first call.
    pub(crate) fn begin_end(&mut self) -> bool {
        !std::mem::replace(&mut self.ended, true)
    }

    /// Logical size to open the recreated window at.
    pub(crate) fn reopen_size(&self, fallback: (f32, f32)) -> (f32, f32) {
        self.last_logical_size.unwrap_or(fallback)
    }
}

/// Deliver single-instance hand-off documents and locations to a booted
/// presenter, advancing its clock first so handlers observe the arrival time.
pub(crate) fn deliver_instance_arguments<D: DataSource>(
    presenter: &mut Presenter<D>,
    arguments: Vec<LaunchArgument>,
    now: f64,
) -> Option<String> {
    if arguments.is_empty() {
        return None;
    }
    let warning = presenter.advance(now);
    let host_now = presenter.host().now();
    for argument in arguments {
        match argument {
            LaunchArgument::Document(path) => presenter.open_document_when_active(path),
            LaunchArgument::Location(href) => {
                if let Some(refused) = presenter.open_location(&href, host_now) {
                    presenter.host_mut().log(refused);
                }
            }
        }
    }
    warning
}

/// Tell the presenter that this is a desktop session whose hidden window is
/// still running for the person, not a mobile background wake (LLP 1133.025
/// D11 item 7).
pub(crate) fn apply_initial_desktop_page<D: DataSource>(
    presenter: &mut Presenter<D>,
) -> Option<String> {
    presenter.defer_launch_documents(true);
    let mut page = presenter.host().runner().page();
    page.background = Some(false);
    presenter.set_page(page)
}

/// Put the page away when the desktop window is hidden under `keepRunning`,
/// matching `host/windows/src/window/lifecycle.rs`.
pub(crate) fn apply_hide_page<D: DataSource>(presenter: &mut Presenter<D>) -> Option<String> {
    let mut page = presenter.host().runner().page();
    page.hidden = true;
    page.persisted = true;
    page.background = Some(false);
    let error = presenter.set_page(page);
    presenter.timer_visibility(true);
    presenter.surface_lifecycle(true, true);
    presenter.update_foreground(false);
    error
}

fn append_warning(warning: &mut Option<String>, next: Option<String>) {
    if let Some(next) = next {
        match warning {
            Some(all) => {
                all.push('\n');
                all.push_str(&next);
            }
            None => *warning = Some(next),
        }
    }
}

/// Settle same-turn runnable work (bounded by `budget`) before delivering each
/// queued launch document. If the pass limit is reached, keep remaining
/// documents queued and wake another turn.
fn deliver_settled_launch_documents<D: DataSource>(
    presenter: &mut Presenter<D>,
    now: f64,
    data: &impl Fn() -> D,
    budget: &mut usize,
    record: &mut impl FnMut(Option<String>),
) {
    while !presenter.data_activating() && presenter.has_pending_launch_documents() {
        if !presenter.settle_turn(now, budget, data, &mut *record) {
            presenter.request_turn();
            return;
        }
        if presenter.data_activating() {
            return;
        }
        if !presenter.deliver_next_launch_document() {
            return;
        }
    }
}

/// Complete a visible desktop frame, report its presentation instant, and settle
/// same-turn runnable work before opening any queued launch document.
pub(crate) fn complete_visible_frame<D: DataSource>(
    presenter: &mut Presenter<D>,
    frame: &exact_painted::presenter::SubmittedFrame,
    presented_ms: f64,
    data: impl Fn() -> D,
) -> (bool, Option<String>) {
    let mut warning = None;
    let mut record = |next: Option<String>| append_warning(&mut warning, next);
    let completed = presenter.display_complete(frame);
    record(presenter.display_presented(frame, presented_ms));
    if completed && presenter.has_pending_launch_documents() && !presenter.data_activating() {
        let mut budget = Presenter::<D>::TURN_SETTLE_PASSES;
        deliver_settled_launch_documents(presenter, presented_ms, &data, &mut budget, &mut record);
    }
    (completed, warning)
}

/// A due timer sees queued replies, announcements and input commands.
/// A window hidden before its first present gets first pixel offscreen, and
/// both hidden and visible launches settle runnable work before `open-file`.
pub(crate) fn desktop_turn<D: DataSource>(
    presenter: &mut Presenter<D>,
    now: f64,
    hidden: bool,
    data: impl Fn() -> D,
) -> Option<String> {
    let mut warning: Option<String> = None;
    let mut record = |next: Option<String>| append_warning(&mut warning, next);
    record(if hidden {
        presenter.pump_without_activation(now)
    } else {
        presenter.pump(now)
    });
    presenter.poll_update();
    presenter.run_commands(&data);
    presenter.hatch_turn();
    let hidden_boot = hidden && first_pixel_pending(presenter);
    let settle_pending =
        hidden_boot || (!presenter.data_activating() && presenter.has_pending_launch_documents());
    let due = presenter.wake_due_ms().is_some_and(|due| due <= now);
    if due {
        record(presenter.follow_local_offset());
    }
    if !settle_pending {
        if due {
            record(presenter.advance(now));
        }
        record(presenter.admit_idle_timer(now));
        presenter.run_commands(&data);
    }
    presenter.poll_images();
    presenter.poll_development(&data);
    let mut budget = Presenter::<D>::TURN_SETTLE_PASSES;
    if hidden && first_pixel_pending(presenter) {
        if presenter.settle_turn(now, &mut budget, &data, &mut record) {
            probe_hidden_first_pixel(presenter);
        } else {
            presenter.request_turn();
            return warning;
        }
    }
    if !presenter.data_activating() && presenter.has_pending_launch_documents() {
        deliver_settled_launch_documents(presenter, now, &data, &mut budget, &mut record);
    }
    warning
}

/// Poll a local plan and report whether it replaced a hidden session's plan.
pub(super) fn poll_local_plan<D: DataSource>(
    plan: &mut LocalPlan,
    presenter: &mut Presenter<D>,
    hidden: bool,
    data: fn() -> D,
) -> bool {
    let generation = presenter.host().runner().generation();
    plan.poll(presenter, data);
    hidden && presenter.host().runner().generation() != generation
}

fn first_pixel_pending<D: DataSource>(presenter: &Presenter<D>) -> bool {
    !presenter.first_pixel_told() || presenter.data_activating()
}

/// A successful offscreen paint supplies first pixel (LLP 1133.025 D6).
fn probe_hidden_first_pixel<D: DataSource>(presenter: &mut Presenter<D>) {
    debug_assert!(first_pixel_pending(presenter));
    let had_pixel = presenter.first_pixel_told();
    presenter.first_pixel_unshown();
    // A replacement may still carry the previous plan's acknowledgement.
    let newly_acknowledged = !had_pixel && presenter.first_pixel_told();
    debug_assert!(!newly_acknowledged || presenter.last_frame_succeeded());
}

/// Restore the page when the desktop window is recreated and shown again.
pub(crate) fn apply_show_page<D: DataSource>(
    presenter: &mut Presenter<D>,
    focused: bool,
) -> Option<String> {
    let mut page = presenter.host().runner().page();
    page.hidden = false;
    if std::mem::take(&mut page.persisted) {
        page.restores = page.restores.wrapping_add(1);
    }
    page.background = Some(false);
    presenter.timer_visibility(false);
    let error = presenter.set_page(page);
    presenter.surface_lifecycle(false, !focused);
    presenter.repaint();
    error
}

#[cfg(test)]
#[path = "spec/first_pixel_tests.rs"]
mod first_pixel_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use exact_painted::app::{boot_presenter, Config};
    use serde_json::json;

    #[test]
    fn window_spec_parses_all_five_keys_and_respects_exact_size_override() {
        let receipt = json!({
            "embedded": {
                "window": {
                    "width": 960,
                    "height": 640,
                    "minWidth": 480,
                    "minHeight": 320,
                    "keepRunning": true
                }
            }
        });
        let spec = WindowSpec::from_receipt(&receipt);
        assert_eq!(spec.width, Some(960.0));
        assert_eq!(spec.height, Some(640.0));
        assert_eq!(spec.min_width, Some(480.0));
        assert_eq!(spec.min_height, Some(320.0));
        assert!(spec.keep_running);
        assert_eq!(spec.initial_size((420.0, 860.0), false), (960.0, 640.0));
        assert_eq!(spec.initial_size((1024.0, 768.0), true), (1024.0, 768.0));
        assert_eq!(spec.min_size(), Some((480.0, 320.0)));

        let clamped = WindowSpec {
            width: Some(300.0),
            height: Some(200.0),
            min_width: Some(500.0),
            min_height: Some(400.0),
            keep_running: false,
        };
        assert_eq!(clamped.initial_size((420.0, 860.0), false), (500.0, 400.0));

        let empty = WindowSpec::from_receipt(&json!({}));
        assert_eq!(empty, WindowSpec::default());
        assert_eq!(empty.initial_size((420.0, 860.0), false), (420.0, 860.0));
        assert_eq!(empty.min_size(), None);

        // Single-axis minimums leave the unconstrained axis at 0.0 and stay valid on X11.
        let min_w_only = WindowSpec::from_receipt(&json!({
            "embedded": { "window": { "minWidth": 360 } }
        }));
        assert_eq!(min_w_only.min_size(), Some((360.0, 0.0)));
        assert!(crate::desktop_window::validate_x11_window_size(
            min_w_only.initial_size((420.0, 860.0), false),
            min_w_only.min_size(),
            &[1.0, 2.0],
        )
        .is_ok());

        let min_h_only = WindowSpec::from_receipt(&json!({
            "embedded": { "window": { "minHeight": 420 } }
        }));
        assert_eq!(min_h_only.min_size(), Some((0.0, 420.0)));
        assert!(crate::desktop_window::validate_x11_window_size(
            min_h_only.initial_size((420.0, 860.0), false),
            min_h_only.min_size(),
            &[1.0, 2.0],
        )
        .is_ok());
    }

    #[test]
    fn lifecycle_state_enforces_keep_running_close_hide_and_withdrawn_destroyed_guard() {
        let mut standard = LifecycleState::<u32>::new(false, (800.0, 600.0));
        assert_eq!(standard.on_close_requested(), CloseAction::AskBeforeUnload);
        assert_eq!(
            standard.on_hide_window(),
            HideAction::Refused(HIDE_WINDOW_REFUSED)
        );
        assert!(standard.on_window_destroyed(1));

        let mut resident = LifecycleState::<u32>::new(true, (800.0, 600.0));
        assert_eq!(resident.on_close_requested(), CloseAction::Hide);
        assert_eq!(resident.on_hide_window(), HideAction::Hide);

        // Hide surface #1 at a resized size; its async Destroyed must not exit.
        resident.mark_hidden(1, (1100.0, 720.0));
        assert!(resident.hidden);
        assert_eq!(resident.on_hide_window(), HideAction::AlreadyHidden);
        assert!(!resident.on_window_destroyed(1));
        assert_eq!(resident.reopen_size((800.0, 600.0)), (1100.0, 720.0));

        // Recreated surface #2 is live; an unexpected Destroyed exits.
        resident.mark_shown();
        assert!(!resident.hidden);
        assert!(resident.on_window_destroyed(2));

        // Explicit close() bypasses keepRunning hide.
        resident.mark_closing();
        assert_eq!(resident.on_close_requested(), CloseAction::Exit);
        assert!(resident.begin_end());
        assert!(!resident.begin_end());
    }

    #[test]
    fn pending_token_is_single_use_and_expires_after_ttl() {
        let t0 = Instant::now();
        let mut pending = PendingToken::default();
        pending.store("   ", t0);
        assert_eq!(pending.take(t0), None);

        pending.store("tok-1", t0);
        assert_eq!(
            pending.take(t0 + Duration::from_secs(1)),
            Some("tok-1".to_owned())
        );
        assert_eq!(pending.take(t0 + Duration::from_secs(1)), None);

        pending.store("tok-expired", t0);
        assert_eq!(
            pending.take(t0 + ACTIVATION_TOKEN_TTL + Duration::from_millis(1)),
            None
        );

        assert_eq!(
            extract_startup_token(Some("xdg-tok"), Some("x11-tok")),
            Some("xdg-tok".to_owned())
        );
        assert_eq!(
            extract_startup_token(Some(""), Some("x11-tok")),
            Some("x11-tok".to_owned())
        );
        assert_eq!(extract_startup_token(None, Some("  ")), None);
    }

    #[test]
    fn presenter_page_lifecycle_tracks_hidden_persisted_restores_and_timers() {
        let source = r#"shape Page
  visibilityState: string
  persisted: bool
  restores: number
component App
  resource page = exactPage() as shape Page
  state ticks = 0
  action tick
    ticks = ticks + 1
  task beat mount
    every(50, tick)
  view
    text `${page.visibilityState}:${page.persisted}:${page.restores}:${ticks}` testId="status"
"#;
        let plan = contract::compile(source).expect("compile contract");
        let baked = plan.encode();
        let mut config = Config::from_env(&baked, "{}");
        let (mut presenter, warning) =
            boot_presenter::<()>(&mut config, (640.0, 480.0)).expect("boot presenter");
        assert!(warning.is_none(), "unexpected warning: {warning:?}");

        assert_eq!(apply_initial_desktop_page(&mut presenter), None);
        assert!(!presenter.host().runner().page().hidden);
        assert_eq!(presenter.host().runner().page().background, Some(false));
        assert_eq!(presenter.host().runner().page().restores, 0);

        // Hide under keepRunning: page becomes hidden + persisted, still foreground-desktop.
        assert_eq!(apply_hide_page(&mut presenter), None);
        let hidden_page = presenter.host().runner().page();
        assert!(hidden_page.hidden);
        assert!(hidden_page.persisted);
        assert_eq!(hidden_page.background, Some(false));

        // Timers continue firing while hidden.
        assert_eq!(presenter.advance(120.0), None);
        let due = presenter.turn_due_ms(120.0);
        assert!(due.is_some(), "hidden session must still schedule timers");

        // Reopen window: page becomes visible, persisted clears, restores increments.
        assert_eq!(apply_show_page(&mut presenter, true), None);
        let shown_page = presenter.host().runner().page();
        assert!(!shown_page.hidden);
        assert!(!shown_page.persisted);
        assert_eq!(shown_page.restores, 1);

        // Second hide/show cycle increments restores again.
        assert_eq!(apply_hide_page(&mut presenter), None);
        assert_eq!(apply_show_page(&mut presenter, true), None);
        assert_eq!(presenter.host().runner().page().restores, 2);
    }

    #[test]
    fn hide_before_first_frame_activates_data_and_held_launch_documents() {
        use exact_painted::content_region::ContentRegionRegistration;
        use exact_painted::delivery::{Selection, Store};
        use exact_runner::{DataError, Value};
        use std::cell::{Cell, RefCell};
        use std::process::Command;
        use std::rc::Rc;
        use std::sync::{Arc, Mutex};

        // Hatch startup reads the process environment and consumes breadcrumbs.
        const CHILD: &str = "EXACT_TEST_HIDDEN_FIRST_FRAME_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let root = tempfile::tempdir().unwrap();
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap()])
                .current_dir(root.path())
                .env_clear()
                .env(CHILD, "1")
                .env("EXACT_HATCHES", "on")
                .env("XDG_DATA_HOME", root.path().join("data"))
                .env("XDG_CACHE_HOME", root.path().join("cache"))
                .env("TMPDIR", root.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }

        type Wake = Box<dyn FnOnce() + Send>;
        #[derive(Clone)]
        struct TrackedData {
            loaded: Rc<Cell<bool>>,
            wake: Rc<RefCell<Option<Wake>>>,
            activations: Rc<Cell<u32>>,
            asked: Rc<RefCell<Vec<String>>>,
            activation_error: Option<&'static str>,
            active: bool,
        }
        impl Default for TrackedData {
            fn default() -> Self {
                Self {
                    loaded: Rc::new(Cell::new(true)),
                    wake: Rc::new(RefCell::new(None)),
                    activations: Rc::new(Cell::new(0)),
                    asked: Rc::new(RefCell::new(Vec::new())),
                    activation_error: None,
                    active: false,
                }
            }
        }
        impl DataSource for TrackedData {
            fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
                self.asked.borrow_mut().push(name.to_owned());
                Ok(Value::str(name))
            }
            fn preload(&self) -> Result<bool, DataError> {
                Ok(self.loaded.get())
            }
            fn when_preloaded(&self, wake: Wake) {
                *self.wake.borrow_mut() = Some(wake);
            }
            fn activate(&mut self) -> Result<(), DataError> {
                if let Some(error) = self.activation_error {
                    return Err(DataError::Unavailable(error.into()));
                }
                self.activations.set(self.activations.get() + 1);
                self.active = true;
                Ok(())
            }
            fn ready(&self) -> bool {
                self.active
            }
        }

        #[derive(Default)]
        struct UpdateLog {
            blessed: u32,
            staged: Option<Arc<[u8]>>,
        }
        struct CountedStore(Arc<Mutex<UpdateLog>>);
        impl Store for CountedStore {
            fn prepare_selected(&mut self) -> Option<Selection> {
                None
            }
            fn boot_started(&mut self) {}
            fn entry_refused(&mut self, _: &str, _: &str) {}
            fn selection_corrupt(&mut self, _: &str) {}
            fn boot_succeeded(&mut self) {
                self.0.lock().unwrap().blessed += 1;
            }
            fn take_note(&mut self) -> Option<String> {
                None
            }
            #[cfg(unix)]
            fn fd(&self) -> std::os::unix::io::RawFd {
                -1
            }
            fn check(&self, _: fn()) -> bool {
                false
            }
            fn take_line(&mut self) -> Option<String> {
                None
            }
            fn prepare_activation(&self) -> Result<Option<Selection>, String> {
                let Some(plan) = self.0.lock().unwrap().staged.clone() else {
                    return Ok(None);
                };
                Ok(Some(Selection {
                    entry: Some("seq-2".into()),
                    seq: 2,
                    plan,
                    assets: Arc::new(|_| Ok(None)),
                    names: Vec::new(),
                    dir: None,
                    verify_assets: Box::new(|| Ok(())),
                }))
            }
            fn commit_activation(&mut self, _: Option<String>, _: u64) -> Result<(), String> {
                self.0.lock().unwrap().staged = None;
                Ok(())
            }
            fn staged_stream_into(&self, _: &mut exact_runner::Delivery) {}
            fn status_into(&self, _: &mut exact_runner::Delivery) {}
        }

        const SOURCE: &str = r#"shape Page
  visibilityState: string
  persisted: bool
  restores: number
component App
  resource page = exactPage() as shape Page
  resource always = always() as shape string else empty()
  resource visible = visible() when page.visibilityState == "visible" as shape string else empty()
  state opened = ""
  action open(path: string)
    opened = opened + path + " "
  action hide
    hideWindow()
  action applyUpdate
    deliveryActivate()
  task hideEarly mount
    after(1, hide)
  view
    column
      input testId="open-file" change=open
      button -exact-menu="status" press=applyUpdate testId="apply-update"
        text "Apply"
      text opened testId="opened"
      text `${page.visibilityState}:${always}:${visible}` testId="resources"
"#;

        let baked = contract::compile(SOURCE)
            .expect("compile contract")
            .encode();
        let node_id = |presenter: &Presenter<TrackedData>, id: &str| {
            let kernel = presenter.host().kernel();
            kernel
                .node_by_key(kernel.find_by_test_id(id)[0])
                .unwrap()
                .id
        };
        let boot_with =
            |data: TrackedData, doc: &str| -> (Presenter<TrackedData>, Arc<Mutex<UpdateLog>>) {
                let (mut presenter, warning) = Presenter::boot_with(
                    &baked,
                    data,
                    (640.0, 480.0),
                    1.0,
                    std::path::PathBuf::new(),
                    exact_painted::presenter::PainterChoice::Cpu,
                )
                .expect("boot presenter");
                assert!(warning.is_none(), "unexpected warning: {warning:?}");
                presenter.presents_pictures(true);
                let updates = Arc::new(Mutex::new(UpdateLog::default()));
                presenter.set_updates(Some(Box::new(CountedStore(updates.clone()))));
                presenter.open_document_when_active(doc.into());
                assert_eq!(apply_initial_desktop_page(&mut presenter), None);
                (presenter, updates)
            };

        // 1. Preloaded data hidden via hideWindow() before first frame waits
        // for a hidden desktop turn's offscreen paint before activating data,
        // landing held launch documents, or blessing the update.
        let data = TrackedData::default();
        let (activations, asked) = (data.activations.clone(), data.asked.clone());
        let (mut presenter, updates) = boot_with(data, "launch.md");
        let hide_requested = Rc::new(Cell::new(false));
        let flag = hide_requested.clone();
        presenter.set_window_hider(move || flag.set(true));
        let mut lifecycle = LifecycleState::<u32>::new(true, (640.0, 480.0));

        assert_eq!(
            desktop_turn(&mut presenter, 1.0, false, TrackedData::default),
            None
        );
        assert!(hide_requested.get(), "hideWindow() command must fire");
        assert_eq!(lifecycle.on_hide_window(), HideAction::Hide);
        assert_eq!(presenter.data_state(), 0);
        assert!(!presenter.first_pixel_told());
        assert!(!presenter.last_frame_succeeded());
        assert_eq!(updates.lock().unwrap().blessed, 0);
        assert_eq!(activations.get(), 0);
        assert!(asked.borrow().is_empty());
        assert_eq!(text_of(&presenter, "opened"), "");

        lifecycle.mark_hidden(1, (640.0, 480.0));
        assert_eq!(apply_hide_page(&mut presenter), None);
        assert!(!presenter.last_frame_succeeded());
        assert!(!presenter.first_pixel_told());
        assert_eq!(
            updates.lock().unwrap().blessed,
            0,
            "boot_succeeded() must wait for a successful paint"
        );
        assert_eq!(presenter.data_state(), 0);

        assert_eq!(
            desktop_turn(&mut presenter, 1.0, true, TrackedData::default),
            None
        );
        assert!(presenter.last_frame_succeeded());
        assert!(presenter.first_pixel_told());
        assert_eq!(updates.lock().unwrap().blessed, 1);
        assert_eq!(presenter.data_state(), 1);
        assert_eq!(activations.get(), 1);
        assert_eq!(*asked.borrow(), ["always"]);
        assert_eq!(text_of(&presenter, "opened"), "launch.md ");
        assert_eq!(text_of(&presenter, "resources"), "hidden:always:");

        // Compare against the reference lifecycle: shown first, then hidden.
        let shown_data = TrackedData::default();
        let shown_activations = shown_data.activations.clone();
        let (mut shown, shown_updates) = boot_with(shown_data, "launch.md");
        let first = shown.display_frame().expect("initial display frame");
        assert_eq!(
            complete_visible_frame(&mut shown, &first, 0.0, TrackedData::default),
            (true, None)
        );
        assert_eq!(apply_hide_page(&mut shown), None);
        assert_eq!(presenter.data_state(), shown.data_state());
        assert_eq!(presenter.first_pixel_told(), shown.first_pixel_told());
        assert_eq!(
            presenter.last_frame_succeeded(),
            shown.last_frame_succeeded()
        );
        assert_eq!(
            updates.lock().unwrap().blessed,
            shown_updates.lock().unwrap().blessed
        );
        assert_eq!(activations.get(), shown_activations.get());
        assert_eq!(text_of(&presenter, "opened"), text_of(&shown, "opened"));
        assert_eq!(
            presenter.host().runner().page(),
            shown.host().runner().page()
        );

        // Reload and OTA update after display while hidden both paint offscreen
        // on the hidden desktop turn before activating and blessing.
        let shown_hidden_reload = TrackedData::default();
        let shown_hidden_activations = shown_hidden_reload.activations.clone();
        assert_eq!(
            shown
                .reload(&baked, shown_hidden_reload)
                .expect("reload after display while hidden"),
            exact_painted::presenter::ReloadResult::Applied(None)
        );
        assert!(!shown.first_pixel_told());
        assert_eq!(
            desktop_turn(&mut shown, 1.0, true, TrackedData::default),
            None
        );
        assert!(shown.first_pixel_told());
        assert!(shown.last_frame_succeeded());
        assert_eq!(shown_hidden_activations.get(), 1);
        assert_eq!(shown.data_state(), 1);

        let shown_update_data = TrackedData::default();
        let shown_update_activations = shown_update_data.activations.clone();
        shown_updates.lock().unwrap().staged = Some(Arc::from(baked.as_slice()));
        let apply_btn = node_id(&shown, "apply-update");
        shown.status_press(apply_btn, 1.5, false);
        assert_eq!(
            desktop_turn(&mut shown, 2.0, true, || shown_update_data.clone()),
            None
        );
        assert!(shown.first_pixel_told());
        assert!(shown.last_frame_succeeded());
        assert_eq!(shown_update_activations.get(), 1);
        assert_eq!(shown.data_state(), 1);
        assert_eq!(shown_updates.lock().unwrap().blessed, 2);

        // A reload and OTA update while still hidden before any displayed frame
        // also activate through desktop_turn (settled answers carry across reload).
        let hidden_reload = TrackedData::default();
        let (hidden_reload_activations, hidden_reload_asked) = (
            hidden_reload.activations.clone(),
            hidden_reload.asked.clone(),
        );
        assert_eq!(
            presenter
                .reload(&baked, hidden_reload)
                .expect("reload while hidden"),
            exact_painted::presenter::ReloadResult::Applied(None)
        );
        assert_eq!(
            desktop_turn(&mut presenter, 1.0, true, TrackedData::default),
            None
        );
        assert!(presenter.last_frame_succeeded());
        assert_eq!(hidden_reload_activations.get(), 1);
        assert_eq!(presenter.data_state(), 1);
        assert!(hidden_reload_asked.borrow().is_empty());

        let hidden_update_data = TrackedData::default();
        let (hidden_update_activations, hidden_update_asked) = (
            hidden_update_data.activations.clone(),
            hidden_update_data.asked.clone(),
        );
        updates.lock().unwrap().staged = Some(Arc::from(baked.as_slice()));
        let apply_btn = node_id(&presenter, "apply-update");
        presenter.status_press(apply_btn, 1.5, false);
        assert_eq!(
            desktop_turn(&mut presenter, 2.0, true, || hidden_update_data.clone()),
            None
        );
        assert!(presenter.last_frame_succeeded());
        assert_eq!(hidden_update_activations.get(), 1);
        assert_eq!(presenter.data_state(), 1);
        assert_eq!(updates.lock().unwrap().blessed, 2);

        // Reopening restores the page, runs visible-only resources, does not
        // double-activate or redeliver launch documents, and a reload while
        // shown waits for its own displayed frame.
        lifecycle.mark_shown();
        assert_eq!(apply_show_page(&mut presenter, true), None);
        assert_eq!(
            desktop_turn(&mut presenter, 2.0, false, TrackedData::default),
            None
        );
        assert_eq!(hidden_update_activations.get(), 1);
        assert_eq!(*hidden_update_asked.borrow(), ["visible"]);
        assert_eq!(text_of(&presenter, "opened"), "launch.md ");
        assert_eq!(text_of(&presenter, "resources"), "visible:always:visible");
        let reopened = presenter.display_frame().expect("reopened frame");
        assert_eq!(
            complete_visible_frame(&mut presenter, &reopened, 2.0, TrackedData::default),
            (true, None)
        );
        assert_eq!(hidden_update_activations.get(), 1);

        let reloaded_data = TrackedData::default();
        let reloaded_activations = reloaded_data.activations.clone();
        assert_eq!(
            presenter
                .reload(&baked, reloaded_data)
                .expect("reload while shown"),
            exact_painted::presenter::ReloadResult::Applied(None)
        );
        assert_eq!(
            desktop_turn(&mut presenter, 3.0, false, TrackedData::default),
            None
        );
        assert_eq!(
            reloaded_activations.get(),
            0,
            "a shown window's reload must still wait for its first displayed frame"
        );
        let reloaded_frame = presenter.display_frame().expect("reloaded frame");
        assert_eq!(
            complete_visible_frame(&mut presenter, &reloaded_frame, 3.0, TrackedData::default),
            (true, None)
        );
        assert_eq!(reloaded_activations.get(), 1);

        // 2. Async-preloading data hidden before first frame paints offscreen
        // without blessing yet, then activates and blesses on the hidden turn
        // after preload completes even with a dirty hidden tree.
        let async_data = TrackedData {
            loaded: Rc::new(Cell::new(false)),
            ..TrackedData::default()
        };
        let (loaded, wake, activations, asked) = (
            async_data.loaded.clone(),
            async_data.wake.clone(),
            async_data.activations.clone(),
            async_data.asked.clone(),
        );
        let (mut async_presenter, async_updates) = boot_with(async_data, "async.md");
        assert_eq!(apply_hide_page(&mut async_presenter), None);
        assert_eq!(
            desktop_turn(&mut async_presenter, 0.5, true, TrackedData::default),
            None
        );
        assert!(async_presenter.last_frame_succeeded());
        assert!(async_presenter.first_pixel_told());
        assert_eq!(async_presenter.data_state(), 0);
        assert_eq!(async_updates.lock().unwrap().blessed, 0);
        assert_eq!(text_of(&async_presenter, "opened"), "");

        async_presenter.repaint();
        assert!(async_presenter.dirty());
        loaded.set(true);
        wake.borrow_mut().take().expect("preload wake registered")();
        assert_eq!(
            desktop_turn(&mut async_presenter, 2.0, true, TrackedData::default),
            None
        );
        assert_eq!(async_presenter.data_state(), 1);
        assert_eq!(async_updates.lock().unwrap().blessed, 1);
        assert_eq!(activations.get(), 1);
        assert_eq!(*asked.borrow(), ["always"]);
        assert_eq!(text_of(&async_presenter, "opened"), "async.md ");

        // 3. Shown while preloading, then hidden before preload completes: the
        // page hide dirties the tree, so the hidden desktop turn still paints
        // offscreen, activates data, and blesses the update.
        let mid_data = TrackedData {
            loaded: Rc::new(Cell::new(false)),
            ..TrackedData::default()
        };
        let (mid_loaded, mid_wake, mid_activations) = (
            mid_data.loaded.clone(),
            mid_data.wake.clone(),
            mid_data.activations.clone(),
        );
        let (mut mid, mid_updates) = boot_with(mid_data, "mid.md");
        let mid_frame = mid.display_frame().expect("first frame while preloading");
        assert_eq!(
            complete_visible_frame(&mut mid, &mid_frame, 0.0, TrackedData::default),
            (true, None)
        );
        assert_eq!(mid.data_state(), 0);
        assert_eq!(mid_updates.lock().unwrap().blessed, 0);
        assert_eq!(apply_hide_page(&mut mid), None);
        assert!(mid.dirty());
        mid_loaded.set(true);
        mid_wake
            .borrow_mut()
            .take()
            .expect("preload wake registered")();
        assert_eq!(
            desktop_turn(&mut mid, 2.0, true, TrackedData::default),
            None
        );
        assert_eq!(mid.data_state(), 1);
        assert_eq!(mid_activations.get(), 1);
        assert_eq!(mid_updates.lock().unwrap().blessed, 1);
        assert_eq!(text_of(&mid, "opened"), "mid.md ");

        // 4. Failed activation while hidden before first frame records the
        // failure, refuses held launch documents once, and never blesses.
        let fail_data = TrackedData {
            activation_error: Some("data failed"),
            ..TrackedData::default()
        };
        let (mut failed, fail_updates) = boot_with(fail_data, "fail.md");
        assert_eq!(apply_hide_page(&mut failed), None);
        assert_eq!(
            desktop_turn(&mut failed, 0.5, true, TrackedData::default),
            None
        );
        assert!(failed.last_frame_succeeded());
        assert_eq!(failed.data_state(), -1);
        assert_eq!(fail_updates.lock().unwrap().blessed, 0);
        assert!(failed
            .activation_error()
            .is_some_and(|e| e.contains("data failed")));
        assert_eq!(text_of(&failed, "opened"), "");
        assert_eq!(
            desktop_turn(&mut failed, 1.0, true, TrackedData::default),
            None
        );
        assert_eq!(fail_updates.lock().unwrap().blessed, 0);
        let refusals = failed
            .host()
            .runner()
            .journal()
            .filter(|line| line.contains("open-file: fail.md was not opened:"))
            .count();
        assert_eq!(refusals, 1);

        // 5. An unpaintable view hidden before its first draw fails its
        // offscreen paint, leaving data unactivated and the update unblessed,
        // then recovers and activates once a same-generation change makes it
        // paintable again.
        const UNPAINTABLE: &str = r#"component App
  state opened = ""
  state tx = "10px 0px"
  action open(path: string)
    opened = opened + path + " "
  action repair
    tx = "none"
  task fixLater mount
    after(2, repair)
  view
    column
      input testId="open-file" change=open
      text opened testId="opened"
      view id="owner" translate=tx width=100 height=100 overflow-x="hidden" overflow-y="hidden"
        scroll id="content" width=100 height=100
          text "body"
        text "loading" id="pending" position="absolute"
"#;
        let bad_plan = contract::compile(UNPAINTABLE)
            .expect("compile unpaintable contract")
            .encode();
        let bad_data = TrackedData::default();
        let bad_activations = bad_data.activations.clone();
        let (mut unpaintable, warning) = Presenter::boot_with_content_region(
            &bad_plan,
            bad_data,
            (640.0, 480.0),
            1.0,
            std::path::PathBuf::new(),
            exact_painted::presenter::PainterChoice::Cpu,
            ContentRegionRegistration {
                activate: None,
                owner: "owner",
                content: "content",
                pending: "pending",
            },
        )
        .expect("boot unpaintable presenter");
        assert!(warning.is_none(), "unexpected warning: {warning:?}");
        thread_local! {
            static HATCH_CONSTRUCTS: Cell<u32> = const { Cell::new(0) };
        }
        struct CountedHatches;
        impl Default for CountedHatches {
            fn default() -> Self {
                HATCH_CONSTRUCTS.with(|n| n.set(n.get() + 1));
                Self
            }
        }
        impl exact_painted::Hatches for CountedHatches {}
        HATCH_CONSTRUCTS.with(|n| n.set(0));
        unpaintable.set_hatches(Some(exact_painted::hatches::install::<CountedHatches>(&[])));
        unpaintable.presents_pictures(true);
        let bad_updates = Arc::new(Mutex::new(UpdateLog::default()));
        unpaintable.set_updates(Some(Box::new(CountedStore(bad_updates.clone()))));
        unpaintable.open_document_when_active("blocked.md".into());
        assert_eq!(apply_initial_desktop_page(&mut unpaintable), None);
        assert_eq!(apply_hide_page(&mut unpaintable), None);
        assert_eq!(
            desktop_turn(&mut unpaintable, 1.0, true, TrackedData::default),
            None
        );
        assert!(!unpaintable.last_frame_succeeded());
        assert!(!unpaintable.first_pixel_told());
        assert_eq!(unpaintable.data_state(), 0);
        assert_eq!(bad_activations.get(), 0);
        assert_eq!(bad_updates.lock().unwrap().blessed, 0);
        assert_eq!(HATCH_CONSTRUCTS.with(Cell::get), 0);
        assert_eq!(text_of(&unpaintable, "opened"), "");

        // The one-shot timer removes the unsupported transform within the same
        // generation; the hidden turn must retry its pending first paint.
        assert_eq!(
            desktop_turn(&mut unpaintable, 2.0, true, TrackedData::default),
            None
        );
        assert!(
            unpaintable.last_frame_succeeded(),
            "same-generation repair must retry the failed offscreen first paint"
        );
        assert!(unpaintable.first_pixel_told());
        assert_eq!(unpaintable.data_state(), 1);
        assert_eq!(bad_activations.get(), 1);
        assert_eq!(bad_updates.lock().unwrap().blessed, 1);
        assert_eq!(HATCH_CONSTRUCTS.with(Cell::get), 1);
        assert_eq!(text_of(&unpaintable, "opened"), "blocked.md ");
    }

    #[test]
    fn desktop_turn_dispatches_input_commands_before_timers_and_timer_commands_after() {
        use exact_runner::{Answer, Changed, DataError, Store as RunnerStore, Value};
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        #[derive(Clone)]
        struct MeterData {
            meter: Rc<Cell<f64>>,
            changed: Rc<RefCell<Changed>>,
            active: bool,
        }
        impl Default for MeterData {
            fn default() -> Self {
                Self {
                    meter: Rc::new(Cell::new(0.0)),
                    changed: Rc::new(RefCell::new(Changed::noop())),
                    active: false,
                }
            }
        }
        impl DataSource for MeterData {
            fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
                unreachable!()
            }
            fn answer(
                &mut self,
                store: &mut RunnerStore,
                name: &str,
                _: &[Value],
            ) -> Result<Answer, DataError> {
                assert_eq!(name, "meter");
                store.observe_topic("meter");
                Ok(Answer::Now(Value::Number(self.meter.get())))
            }
            fn changes(&mut self, changed: Changed) {
                *self.changed.borrow_mut() = changed;
            }
            fn activate(&mut self) -> Result<(), DataError> {
                self.active = true;
                Ok(())
            }
            fn ready(&self) -> bool {
                self.active
            }
        }
        const METER_SOURCE: &str = r#"component App
  resource meter = meter() as shape number else empty()
  state focused = "before focus"
  state saved = "unsampled"
  action open(path: string)
    focus("editor")
  action onFocus
    focused = "after focus"
  action sample
    saved = `${meter}: ${focused}`
    hideWindow()
  task check mount
    every(10, sample)
  view
    column
      input testId="open-file" change=open
      input id="editor" focus=onFocus
      text saved testId="saved"
"#;
        let meter_plan = contract::compile(METER_SOURCE)
            .expect("compile meter contract")
            .encode();
        let meter_data = MeterData::default();
        let (meter_val, meter_changed) = (meter_data.meter.clone(), meter_data.changed.clone());
        let (mut visible, warning) = Presenter::boot_with(
            &meter_plan,
            meter_data,
            (320.0, 240.0),
            1.0,
            std::path::PathBuf::new(),
            exact_painted::presenter::PainterChoice::Cpu,
        )
        .expect("boot meter presenter");
        assert!(warning.is_none(), "unexpected warning: {warning:?}");
        visible.presents_pictures(true);
        let hide_fired = Rc::new(Cell::new(false));
        let flag = hide_fired.clone();
        visible.set_window_hider(move || flag.set(true));
        let first = visible.display_frame().expect("initial visible frame");
        assert!(visible.display_complete(&first));
        assert_eq!(visible.data_state(), 1);
        assert_eq!(visible.advance(9.0), None);
        visible.open_document("notes.md".into()).unwrap();
        assert_eq!(
            desktop_turn(&mut visible, 10.0, false, MeterData::default),
            None
        );
        assert_eq!(text_of(&visible, "saved"), "0: after focus");
        assert!(
            hide_fired.get(),
            "commands emitted by due timers must still run in the same turn"
        );

        meter_val.set(5.0);
        meter_changed.borrow().topic("meter");
        assert_eq!(
            desktop_turn(&mut visible, 20.0, false, MeterData::default),
            None
        );
        assert_eq!(text_of(&visible, "saved"), "5: after focus");
    }

    #[test]
    fn hidden_local_reload_retries_a_failed_first_paint() {
        let compile = |text| {
            contract::compile(&format!("component App\n  view\n    text \"{text}\"\n"))
                .unwrap()
                .encode()
        };
        let baked = compile("original");
        let (mut presenter, warning) = Presenter::boot_with(
            &baked,
            (),
            (320.0, 240.0),
            1.0,
            std::path::PathBuf::new(),
            exact_painted::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        assert_eq!(warning, None);
        presenter.presents_pictures(true);
        assert_eq!(apply_initial_desktop_page(&mut presenter), None);
        assert_eq!(apply_hide_page(&mut presenter), None);
        assert_eq!(desktop_turn(&mut presenter, 1.0, true, || ()), None);
        assert!(presenter.last_frame_succeeded());
        assert!(presenter.first_pixel_told());
        assert_eq!(presenter.data_state(), 1);

        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("app.plan");
        let mut plan = LocalPlan::new(&path);
        std::fs::write(&path, compile("replacement")).unwrap();
        // Exceed the CPU painter's side limit without allocating a large fallback.
        assert_eq!(presenter.resize(1.0, 32_768.0), None);
        assert!(poll_local_plan(&mut plan, &mut presenter, true, || ()));
        assert_eq!(presenter.data_state(), 0);
        assert!(
            presenter.last_frame_succeeded(),
            "the local poll leaves painting to the turn"
        );
        assert_eq!(desktop_turn(&mut presenter, 2.0, true, || ()), None);
        assert!(presenter.first_pixel_told());
        assert!(!presenter.last_frame_succeeded());
        assert_eq!(presenter.data_state(), 0);

        assert_eq!(presenter.resize(320.0, 240.0), None);
        assert_eq!(desktop_turn(&mut presenter, 3.0, true, || ()), None);
        assert!(presenter.last_frame_succeeded());
        assert_eq!(presenter.data_state(), 1);
    }

    fn text_of<D: DataSource>(presenter: &Presenter<D>, id: &str) -> String {
        let kernel = presenter.host().kernel();
        let node = kernel.node_by_key(kernel.find_by_test_id(id)[0]).unwrap();
        node.props
            .iter()
            .find_map(|(prop, v)| match v {
                exact_kernel::PropValue::Str(s) if prop.name() == "text" => Some(s.to_string()),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn pre_boot_handoffs_queue_and_deliver_documents_and_location_after_boot() {
        const SOURCE: &str = r#"routes nav
  home "/"
  item "/item/:id"

component App
  state opened = ""
  action open(path: string)
    opened = `${opened}[${path}]`
  action goTo(url: string)
    nav = go(nav, url)
  view
    column navigationKey=`${top(nav).id}` navigationBack="back" navigate=goTo
      input testId="open-file" change=open
      text `${top(nav).name}:${opened}` testId="status"
"#;
        let mut lifecycle = LifecycleState::<u32>::new(false, (320.0, 240.0));
        lifecycle.queue_handoffs(vec![
            LaunchArgument::Document("first.md".into()),
            LaunchArgument::Location("/item/42".into()),
        ]);
        lifecycle.queue_handoffs(vec![LaunchArgument::Document("second.md".into())]);

        let plan = contract::compile(SOURCE).expect("compile").encode();
        let (mut presenter, warning) = Presenter::boot_with(
            &plan,
            (),
            (320.0, 240.0),
            1.0,
            std::path::PathBuf::new(),
            exact_painted::presenter::PainterChoice::Cpu,
        )
        .expect("boot presenter");
        assert_eq!(warning, None);
        presenter.presents_pictures(true);
        assert_eq!(apply_initial_desktop_page(&mut presenter), None);

        let pending = lifecycle.take_handoffs();
        assert_eq!(pending.len(), 3);
        assert!(lifecycle.take_handoffs().is_empty());
        assert_eq!(
            deliver_instance_arguments(&mut presenter, pending, 5.0),
            None
        );
        assert!(presenter.has_pending_launch_documents());

        let first = presenter.display_frame().expect("first frame");
        let (completed, frame_warn) = complete_visible_frame(&mut presenter, &first, 10.0, || ());
        assert!(completed);
        assert_eq!(frame_warn, None);
        assert!(!presenter.has_pending_launch_documents());
        assert_eq!(text_of(&presenter, "status"), "item:[first.md][second.md]");
    }
}
