use super::*;

#[test]
fn restored_normal_rect_preserves_logical_client_size_across_dpi_changes() {
    let standard_96 = [8, 31, 8, 8];
    let standard_144 = [12, 46, 12, 12];
    let overlay_96 = [8, 0, 8, 8];
    let overlay_144 = [12, 0, 12, 12];

    // Normal 800x600 client at 100% (96 DPI), changed to 150% (144 DPI) while full screen.
    let saved_96 = [100, 100, 100 + 816, 100 + 639];
    let logical = captured_client_logical(saved_96, Some([800, 600]), standard_96, 96);
    assert_eq!(logical, Some((800.0, 600.0)));
    let restored_150 = restored_normal_rect(
        saved_96,
        96,
        logical,
        144,
        standard_144,
        Some([0, 0, 1920, 1008]),
        (0.0, 0.0),
    );
    // Clamped up to stay above the 150% taskbar while keeping exact 1200x900 physical client
    // (800x600 CSS pixels).
    assert_eq!(restored_150, [100, 50, 100 + 1224, 1008]);
    assert_eq!(
        (
            restored_150[2] - restored_150[0] - (standard_144[0] + standard_144[2]),
            restored_150[3] - restored_150[1] - (standard_144[1] + standard_144[3]),
        ),
        (1200, 900)
    );

    // Same-DPI exit keeps the exact saved outer rectangle untouched.
    assert_eq!(
        restored_normal_rect(
            saved_96,
            96,
            logical,
            96,
            standard_96,
            Some([0, 0, 1920, 1032]),
            (0.0, 0.0),
        ),
        saved_96
    );

    // Scaling back down 150% -> 100% returns to exact 800x600 physical client.
    let logical_150 = captured_client_logical(restored_150, Some([1200, 900]), standard_144, 144);
    let restored_100 = restored_normal_rect(
        restored_150,
        144,
        logical_150,
        96,
        standard_96,
        Some([0, 0, 1920, 1032]),
        (0.0, 0.0),
    );
    assert_eq!(
        (
            restored_100[2] - restored_100[0] - (standard_96[0] + standard_96[2]),
            restored_100[3] - restored_100[1] - (standard_96[1] + standard_96[3]),
        ),
        (800, 600)
    );

    // Enabled window-controls-overlay keeps zero top margin when reconstructing at 150%.
    let saved_overlay = [100, 100, 100 + 816, 100 + 608];
    let logical_overlay = captured_client_logical(saved_overlay, Some([800, 600]), overlay_96, 96);
    let restored_overlay = restored_normal_rect(
        saved_overlay,
        96,
        logical_overlay,
        144,
        overlay_144,
        Some([0, 0, 1920, 1008]),
        (0.0, 0.0),
    );
    assert_eq!(
        (
            restored_overlay[2] - restored_overlay[0] - (overlay_144[0] + overlay_144[2]),
            restored_overlay[3] - restored_overlay[1] - (overlay_144[1] + overlay_144[3]),
        ),
        (1200, 900)
    );

    // Maximized window capture derives logical size from rcNormalPosition minus normal margins.
    let maximized_logical = captured_client_logical(saved_96, None, standard_96, 96);
    assert_eq!(maximized_logical, Some((800.0, 600.0)));

    // Top taskbar shifts workspace coordinates so work area starts at the monitor's origin.
    assert_eq!(
        workspace_work_area([0, 0, 1920, 1080], [0, 48, 1920, 1080]),
        [0, 0, 1920, 1032]
    );
    assert_eq!(
        workspace_work_area([0, 0, 1920, 1080], [60, 0, 1920, 1080]),
        [0, 0, 1860, 1080]
    );
}

#[test]
fn destination_monitor_uses_screen_coordinates_with_stacked_monitors_and_top_appbar() {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Monitor {
        rect: [i32; 4],
        work: [i32; 4],
        dpi: u32,
    }
    let upper = Monitor {
        rect: [0, -1080, 1920, 0],
        work: [0, -1080, 1920, 0],
        dpi: 144,
    };
    let primary = Monitor {
        rect: [0, 0, 1920, 1080],
        work: [0, 48, 1920, 1080],
        dpi: 96,
    };
    let monitor_from_rect = |r: [i32; 4], monitors: [Monitor; 2]| -> Monitor {
        let overlap = |m: [i32; 4]| {
            let w = (r[2].min(m[2]) - r[0].max(m[0])).max(0) as i64;
            let h = (r[3].min(m[3]) - r[1].max(m[1])).max(0) as i64;
            w * h
        };
        if overlap(monitors[0].rect) > overlap(monitors[1].rect) {
            monitors[0]
        } else {
            monitors[1]
        }
    };

    // Window sits on the primary monitor near its top edge; the 48 px top appbar shifts its
    // `WINDOWPLACEMENT.rcNormalPosition` above y = 0 in workspace coordinates.
    let screen_bounds = [100, 0, 900, 80];
    let workspace_bounds = screen_to_workspace_rect(screen_bounds, primary.rect, primary.work);
    assert_eq!(workspace_bounds, [100, -48, 900, 32]);
    // Passing workspace coordinates directly to MonitorFromRect would mis-select the upper monitor.
    assert_eq!(monitor_from_rect(workspace_bounds, [upper, primary]), upper);

    // Normal and maximized captures both recover screen bounds, selecting the primary monitor.
    let normal_screen = captured_normal_screen(workspace_bounds, screen_bounds, true, false, None);
    let maximized_screen = captured_normal_screen(
        workspace_bounds,
        [-8, 40, 1928, 1088],
        false,
        false,
        Some((primary.rect, primary.work)),
    );
    assert_eq!(normal_screen, screen_bounds);
    assert_eq!(maximized_screen, screen_bounds);
    let dst = monitor_from_rect(normal_screen, [upper, primary]);
    assert_eq!(dst, primary);

    // Same-DPI exit on the primary monitor keeps rcNormalPosition untouched (no spurious rescale
    // or upper-monitor clamp).
    let standard_96 = [8, 31, 8, 8];
    let standard_144 = [12, 46, 12, 12];
    let logical = captured_client_logical(workspace_bounds, None, standard_96, 96);
    assert_eq!(
        restored_workspace_normal_rect(
            workspace_bounds,
            normal_screen,
            96,
            logical,
            dst.dpi,
            standard_96,
            dst.rect,
            dst.work,
            (0.0, 0.0),
            false,
        ),
        workspace_bounds
    );

    // When primary scales 100% -> 150% while full screen (and its top appbar grows 48 -> 72 px),
    // reconstruction clamps in screen work-area coordinates and converts back to workspace space.
    let saved_screen = [100, 48, 100 + 816, 48 + 639];
    let saved_ws = screen_to_workspace_rect(saved_screen, primary.rect, primary.work);
    let logical_800x600 = captured_client_logical(saved_ws, Some([800, 600]), standard_96, 96);
    let scaled_work = [0, 72, 1920, 1080];
    let restored_ws = restored_workspace_normal_rect(
        saved_ws,
        saved_screen,
        96,
        logical_800x600,
        144,
        standard_144,
        primary.rect,
        scaled_work,
        (0.0, 0.0),
        false,
    );
    let restored_screen = workspace_to_screen_rect(restored_ws, primary.rect, scaled_work);
    assert_eq!(restored_ws, [100, 0, 100 + 1224, 958]);
    assert_eq!(restored_screen, [100, 72, 100 + 1224, 72 + 958]);
    assert_eq!(
        (
            restored_screen[2] - restored_screen[0] - (standard_144[0] + standard_144[2]),
            restored_screen[3] - restored_screen[1] - (standard_144[1] + standard_144[3]),
        ),
        (1200, 900)
    );

    // WS_EX_TOOLWINDOW keeps screen coordinates directly in rcNormalPosition.
    assert_eq!(
        captured_normal_screen(saved_screen, [-8, 40, 1928, 1088], false, true, None),
        saved_screen
    );
    assert_eq!(
        restored_workspace_normal_rect(
            saved_screen,
            saved_screen,
            96,
            logical_800x600,
            144,
            standard_144,
            primary.rect,
            scaled_work,
            (0.0, 0.0),
            true,
        ),
        restored_screen
    );
}

const POST_COMMIT_RESIZE_APP: &str = r#"shape V
  displayMode: string
component App
  state armed = false
  state seenStandalone = false
  state childTrap = false
  resource v = exactViewport() as shape V
  derive full = v.displayMode == "fullscreen"
  action arm
    armed = true
  action parentResize(w: number, h: number)
    if armed and not full
      seenStandalone = true
  action childResize(w: number, h: number)
    if armed and not full
      childTrap = true
  action noop
    let _ = 0
  task blockReenter key=(seenStandalone and full) ? 0 / 0 : 1
    after(1000, noop)
  task childFail key=childTrap ? 0 / 0 : 1
    after(1000, noop)
  view
    column width="100%" height="100%" resize=parentResize
      box width="100%" height="100%" resize=childResize
        text (full ? "Full" : "Window")
        button "Arm" press=arm testId="arm"
"#;

const POST_COMMIT_ENTER_RESIZE_APP: &str = r#"shape V
  displayMode: string
component App
  state armed = false
  state seenFull = false
  state childTrap = false
  resource v = exactViewport() as shape V
  derive full = v.displayMode == "fullscreen"
  action arm
    armed = true
  action parentResize(w: number, h: number)
    if armed and full
      seenFull = true
  action childResize(w: number, h: number)
    if armed and full
      childTrap = true
  action noop
    let _ = 0
  task blockLeave key=(seenFull and not full) ? 0 / 0 : 1
    after(1000, noop)
  task childFail key=childTrap ? 0 / 0 : 1
    after(1000, noop)
  view
    column width="100%" height="100%" resize=parentResize
      box width="100%" height="100%" resize=childResize
        text (full ? "Full" : "Window")
        button "Arm" press=arm testId="arm"
"#;

#[test]
fn resize_handler_error_after_commit_keeps_committed_exit_and_entry() {
    // Exit: parent resize handler commits `seenStandalone = true` after Contract already observed
    // `standalone`, then child resize handler fails its task key. The owner must keep the committed
    // windowed frame rather than rolling back into full screen.
    let mut h = SyncHarness::new(POST_COMMIT_RESIZE_APP, window(true));
    assert!(!h.sync(Some(true), UpdateSource::Command, 1.));
    assert!(h.fullscreen.confirmed());
    assert_eq!(h.mode(), DisplayMode::Fullscreen);

    h.tap("arm");
    let since = journal_end(&h.p);
    assert!(!h.sync(Some(false), UpdateSource::Command, 2.));
    assert!(!h.fullscreen.confirmed());
    assert!(!h.window.borderless.get());
    assert!(!h.agent_fullscreen());
    assert!(!h.fullscreen.has_pending_transition());
    assert_eq!(h.mode(), DisplayMode::Standalone);
    assert_eq!(
        h.p.host().runner().slot("seenStandalone"),
        Some(&exact_runner::Value::Bool(true))
    );
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("window viewport:") && logs.contains("childFail"),
        "expected post-commit resize handler error in journal: {logs}"
    );
    assert!(
        !logs.contains("exitFullscreen refused:"),
        "committed exit must not be logged as refused: {logs}"
    );
    assert_eq!(h.draw(3.), DrawFit::Ready(None));

    // Entry: symmetric post-commit resize failure keeps the committed full-screen frame.
    let mut enter = SyncHarness::new(POST_COMMIT_ENTER_RESIZE_APP, window(true));
    enter.tap("arm");
    let since = journal_end(&enter.p);
    assert!(!enter.sync(Some(true), UpdateSource::Command, 1.));
    assert!(enter.fullscreen.confirmed());
    assert!(enter.window.borderless.get());
    assert!(enter.agent_fullscreen());
    assert!(!enter.fullscreen.has_pending_transition());
    assert_eq!(enter.mode(), DisplayMode::Fullscreen);
    assert_eq!(
        enter.p.host().runner().slot("seenFull"),
        Some(&exact_runner::Value::Bool(true))
    );
    let logs = exact_runner::agent::logs(enter.p.host().runner(), since);
    assert!(
        logs.contains("window viewport:") && logs.contains("childFail"),
        "expected post-commit resize handler error in journal: {logs}"
    );
    assert!(
        !logs.contains("requestFullscreen refused:"),
        "committed entry must not be logged as refused: {logs}"
    );
    assert_eq!(enter.draw(2.), DrawFit::Ready(None));
}

#[test]
fn transient_placement_failure_recovers_on_subsequent_request_fullscreen() {
    let mut h = SyncHarness::new(WATCH_EXIT_APP, window(true));
    let original = h.window.placement.get();
    assert!(original.maximized);

    assert!(!h.sync(Some(true), UpdateSource::Command, 1.));
    assert!(h.fullscreen.confirmed());
    assert_eq!(h.mode(), DisplayMode::Fullscreen);

    // Partial leave strips the borderless frame then fails placement restore: Contract publishes
    // standalone, so the next toggle press will request entry.
    h.window.leave_strips_then_fails.set(true);
    let since = journal_end(&h.p);
    assert!(!h.sync(Some(false), UpdateSource::Command, 2.));
    assert!(!h.fullscreen.confirmed());
    assert_eq!(h.mode(), DisplayMode::Standalone);
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("exitFullscreen refused: SetWindowPlacement failed"),
        "expected leave failure in journal: {logs}"
    );

    // While placement restore is still failing, entry retries restore, refuses, and preserves the
    // saved maximized placement.
    let since = journal_end(&h.p);
    assert!(!h.sync(Some(true), UpdateSource::Command, 3.));
    assert!(!h.fullscreen.confirmed());
    assert_eq!(h.mode(), DisplayMode::Standalone);
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("requestFullscreen refused: SetWindowPlacement failed"),
        "expected retry failure in journal: {logs}"
    );

    // Once the platform recovers, requestFullscreen retries placement, enters full screen, and
    // a subsequent exit restores the original maximized placement.
    h.window.leave_strips_then_fails.set(false);
    assert!(!h.sync(Some(true), UpdateSource::Command, 4.));
    assert!(h.fullscreen.confirmed());
    assert!(h.window.borderless.get());
    assert!(h.agent_fullscreen());
    assert_eq!(h.mode(), DisplayMode::Fullscreen);

    assert!(!h.sync(Some(false), UpdateSource::Command, 5.));
    assert!(!h.fullscreen.confirmed());
    assert!(!h.window.borderless.get());
    assert_eq!(h.window.placement.get(), original);
    assert_eq!(h.mode(), DisplayMode::Standalone);
}

const WATCH_ENTER_APP: &str = r#"shape V
  displayMode: string
component App
  state armed = false
  resource v = exactViewport() as shape V
  derive full = v.displayMode == "fullscreen"
  action arm
    armed = true
  action noop
    let _ = 0
  task watchEnter key=(armed and full) ? 0 / 0 : 1
    after(1000, noop)
  view
    column
      text (full ? "Full" : "Window")
      button "Arm" press=arm testId="arm"
"#;

#[test]
fn failed_exit_without_frame_change_preserves_pending_entry_for_rollback() {
    let mut h = SyncHarness::new(WATCH_ENTER_APP, window(true));
    let original = h.window.placement.get();
    h.tap("arm");

    // Enter with an empty first client frame: native is full screen, Contract stays standalone.
    assert!(!h.sync_with(Some(true), UpdateSource::Command, 1., true));
    assert!(h.fullscreen.confirmed());
    assert!(h.fullscreen.has_pending_transition());
    assert_eq!(h.mode(), DisplayMode::Standalone);

    // An exit that fails before changing the native frame must keep the pending entry alive.
    h.window.restore_fails.set(true);
    let since = journal_end(&h.p);
    assert!(!h.sync_with(Some(false), UpdateSource::Command, 2., true));
    assert!(h.fullscreen.confirmed());
    assert!(h.fullscreen.has_pending_transition());
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("exitFullscreen refused: could not restore the window"),
        "expected failed exit in journal: {logs}"
    );

    // When the first nonempty full-screen viewport arrives and Contract refuses it, the preserved
    // pending entry rolls the native window back to its original placement.
    h.window.restore_fails.set(false);
    let since = journal_end(&h.p);
    assert!(h.sync(None, UpdateSource::External, 3.));
    assert!(!h.fullscreen.confirmed());
    assert!(!h.window.borderless.get());
    assert!(!h.fullscreen.has_pending_transition());
    assert_eq!(h.window.placement.get(), original);
    assert_eq!(h.mode(), DisplayMode::Standalone);
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("requestFullscreen refused:") && logs.contains("watchEnter"),
        "expected entry rollback refusal in journal: {logs}"
    );

    // A deferred exit requested while minimized after an empty-frame entry also preserves the
    // pending entry if restoration fails on return before changing the native frame.
    assert!(!h.sync_with(Some(true), UpdateSource::Command, 4., true));
    assert!(h.fullscreen.has_pending_transition());
    h.window.unavailable.set(Some("the window is minimized"));
    h.window.borderless.set(false);
    assert!(!h.sync_with(None, UpdateSource::External, 5., true));
    assert!(!h.sync_with(Some(false), UpdateSource::Command, 6., true));
    assert!(h.fullscreen.has_pending_transition());
    h.window.restore_fails.set(true);
    h.window.unavailable.set(None);
    h.window.borderless.set(true);
    assert!(!h.sync_with(None, UpdateSource::External, 7., true));
    assert!(h.fullscreen.has_pending_transition());
    h.window.restore_fails.set(false);
    assert!(h.sync(None, UpdateSource::External, 8.));
    assert!(!h.fullscreen.confirmed());
    assert_eq!(h.window.placement.get(), original);
}

#[test]
fn bare_entry_refits_back_to_its_resolved_monitor_when_frame_lands_elsewhere() {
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
    win.enter_lands_on.set(Some(monitor_b));

    // Bare entry resolves monitor A, lands on monitor B, and corrective refit returns it to A.
    let mut fs = Fullscreen::new();
    assert!(fs.set(&win, true).unwrap());
    assert!(fs.confirmed());
    assert_eq!(win.monitor.get(), monitor_a);
    assert_eq!(win.placement.get().rect, monitor_a);
    assert_eq!(win.calls.get(), (1, 0, 1));
    assert!(fs.set(&win, false).unwrap());
    assert_eq!(win.placement.get(), original);

    // If refit silently ignores the target and stays on monitor B, bare entry refuses instead of
    // confirming B and restores the windowed placement on A.
    win.refit_ignores_target.set(true);
    let err = fs.set(&win, true).unwrap_err();
    assert!(err.contains("did not apply"), "{err}");
    assert!(!fs.confirmed());
    assert!(!win.borderless.get());
    assert_eq!(win.placement.get(), original);
    assert_eq!(win.monitor.get(), monitor_a);
    win.refit_ignores_target.set(false);

    // If refit fails, bare entry surfaces the refit error and restores A.
    win.refit_fails.set(true);
    let err = fs.set(&win, true).unwrap_err();
    assert_eq!(err, "could not refit the window");
    assert!(!fs.confirmed());
    assert_eq!(win.placement.get(), original);
    assert_eq!(win.monitor.get(), monitor_a);
}

#[test]
fn deferred_exit_restore_failure_on_return_journals_exit_fullscreen_refused() {
    let mut h = SyncHarness::new(WATCH_EXIT_APP, window(true));
    assert!(!h.sync(Some(true), UpdateSource::Command, 1.));
    assert!(h.fullscreen.confirmed());

    // Minimize while full screen and queue exitFullscreen().
    h.window.unavailable.set(Some("the window is minimized"));
    h.window.borderless.set(false);
    assert!(!h.sync(None, UpdateSource::External, 2.));
    assert!(!h.sync(Some(false), UpdateSource::Command, 3.));

    // Restoration fails on return: journal must keep the deferred command's name and platform error.
    h.window.restore_fails.set(true);
    h.window.unavailable.set(None);
    h.window.borderless.set(true);
    let since = journal_end(&h.p);
    assert!(!h.sync(None, UpdateSource::External, 4.));
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("exitFullscreen refused: could not restore the window"),
        "expected deferred exit command refusal in journal: {logs}"
    );
    assert!(
        !logs.contains("full screen: could not restore the window"),
        "deferred command failure must not lose its command name: {logs}"
    );

    // Complete recovery, then verify an external exit restore failure still logs `full screen:`.
    h.window.restore_fails.set(false);
    assert!(!h.sync(Some(false), UpdateSource::Command, 5.));
    assert!(!h.fullscreen.confirmed());
    assert!(!h.sync(Some(true), UpdateSource::Command, 6.));
    assert!(h.fullscreen.confirmed());

    h.window.borderless.set(false);
    h.window.restore_fails.set(true);
    let since = journal_end(&h.p);
    assert!(!h.sync(None, UpdateSource::External, 7.));
    let logs = exact_runner::agent::logs(h.p.host().runner(), since);
    assert!(
        logs.contains("full screen: could not restore the window"),
        "expected external restore failure in journal: {logs}"
    );
    assert!(
        !logs.contains("exitFullscreen refused:"),
        "external restore failure must not claim exitFullscreen: {logs}"
    );
}
