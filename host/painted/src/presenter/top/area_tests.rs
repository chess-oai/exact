//! Platform-menu `position-area` placement and persistent fallback history (#2788).
use crate::presenter::top::{SurfaceKind, SurfacePainter};
use crate::presenter::{PainterChoice, Presenter, Window};
use exact_kernel::ViewId;
use exact_runner::Value;
use std::path::PathBuf;

struct NoopPainter;

impl SurfacePainter for NoopPainter {
    fn record(
        &mut self,
        _size: (f32, f32),
        _scale: f32,
        _paint: &mut dyn FnMut(&mut dyn crate::paint::Backend),
    ) -> Vec<u32> {
        Vec::new()
    }
}

fn id(p: &Presenter<()>, name: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

fn menu_frame(p: &Presenter<()>) -> [i32; 4] {
    p.top.open.as_ref().expect("platform menu open").frame
}

fn boot_plan(plan: &[u8], size: (f32, f32), overlays: bool) -> Presenter<()> {
    let (mut p, error) =
        Presenter::boot_with_fixture_fonts(plan, (), size, 1., PathBuf::new(), PainterChoice::Cpu)
            .unwrap();
    assert!(error.is_none(), "{error:?}");
    if overlays {
        p.serve_overlays();
    } else {
        p.serve_windows(Box::new(NoopPainter));
    }
    p.frame();
    p
}

fn boot(source: &str, size: (f32, f32), overlays: bool) -> Presenter<()> {
    boot_plan(&crate::test_plan(source), size, overlays)
}

fn act(p: &mut Presenter<()>, action: &str, args: Vec<Value>) {
    let receipt = p.host.runner_mut().act(action, args).unwrap();
    let timed = exact_runner::Timed {
        at_ms: p.host.now(),
        receipt,
    };
    assert_eq!(p.host.commit(&[timed], None), None);
    assert_eq!(p.after_commit(), None);
    p.run_commands(|| ());
    p.frame();
}

/// Painted platform menus (desktop overlays and Android popup windows) honor
/// authored physical and logical `position-area` values, resolve logical areas
/// against the document direction, keep clear of Android system bars, and fall
/// back to platform placement when `position-area` is omitted or `none`.
#[test]
fn platform_menu_honors_physical_and_logical_position_area_on_overlays_and_windows() {
    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir = TempDir(std::env::temp_dir().join(format!(
        "exact-menu-area-rtl-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )));
    std::fs::create_dir_all(dir.0.join("strings")).unwrap();
    std::fs::write(dir.0.join("strings/en.json"), r#"{"ok":"ok"}"#).unwrap();
    std::fs::write(dir.0.join("strings/ar.json"), r#"{"ok":"حسنا"}"#).unwrap();
    std::fs::write(
        dir.0.join("app.json"),
        r#"{"name":"MenuAreaRtl","lang":"en","strings":{"base":"en"},"app":{"id":"test.menu.area.rtl","name":"MenuAreaRtl"}}"#,
    )
    .unwrap();
    let source = r#"component App
  state area = "top"
  action setArea(next: string)
    area = next
  action rtl
    setLocale("ar")
  action ltr
    setLocale("en")
  action noop
    area = area
  view
    main width="100%" height="100%"
      button "Anchor" id="anchor" testId="anchor" popovertarget="menu" position="absolute" left=160 top=220 width=80 height=40
      column id="menu" popover="auto" role="menu" position-area=area
        button "Rename" press=noop popovertarget="menu" popovertargetaction="hide"
        button "Delete" press=noop popovertarget="menu" popovertargetaction="hide"
"#;
    let entry = dir.0.join("app.contract");
    std::fs::write(&entry, source).unwrap();
    let plan = contract::compile_path_source(&entry, source)
        .unwrap()
        .encode();

    for overlays in [true, false] {
        let mut p = boot_plan(&plan, (480., 600.), overlays);
        let anchor_id = id(&p, "anchor");
        let anchor = p.rect_of(anchor_id).unwrap();

        // Physical `top`: menu sits above the anchor, not below it.
        p.tap(anchor_id).unwrap();
        p.run_commands(|| ());
        p.frame();
        assert_eq!(
            p.surface().map(|s| s.kind),
            Some(SurfaceKind::Menu),
            "overlays={overlays}"
        );
        let top_frame = menu_frame(&p);
        assert_eq!(
            top_frame[1] + top_frame[3],
            anchor.1.round() as i32,
            "overlays={overlays}: position-area=top sits above anchor ({anchor:?}), got {top_frame:?}"
        );

        // Logical `inline-end`: right of anchor in LTR, left of anchor in RTL.
        act(&mut p, "setArea", vec![Value::str("inline-end")]);
        let ltr = menu_frame(&p);
        assert_eq!(
            ltr[0],
            (anchor.0 + anchor.2).round() as i32,
            "overlays={overlays}: inline-end in LTR sits right of anchor: {ltr:?}"
        );

        act(&mut p, "rtl", vec![]);
        let rtl_frame = menu_frame(&p);
        assert_eq!(
            rtl_frame[0] + rtl_frame[2],
            anchor.0.round() as i32,
            "overlays={overlays}: inline-end in RTL sits left of anchor: {rtl_frame:?}"
        );

        // Clearing back to `none` restores platform placement (under anchor).
        act(&mut p, "ltr", vec![]);
        act(&mut p, "setArea", vec![Value::str("none")]);
        let default_frame = menu_frame(&p);
        assert_eq!(
            default_frame[1],
            (anchor.1 + anchor.3).round() as i32,
            "overlays={overlays}: position-area=none falls back to look::place: {default_frame:?}"
        );
    }

    // Android popup window with a top system bar: `position-area="top"` with
    // `flip-block` flips below an anchor right under the status bar instead of
    // overlapping the status bar.
    let bar_source = r#"component App
  action noop
    showPopover("menu", source="anchor")
  view
    main viewport-fit="cover" width="100%" height="100%"
      button "Anchor" id="anchor" testId="anchor" popovertarget="menu" position="absolute" left=120 top=60 width=80 height=40
      column id="menu" popover="auto" role="menu" position-area="top" position-try-fallbacks="flip-block"
        button "One" press=noop popovertarget="menu" popovertargetaction="hide"
        button "Two" press=noop popovertarget="menu" popovertargetaction="hide"
"#;
    let mut p = boot(bar_source, (360., 640.), false);
    p.set_window(Window {
        size: (360., 640.),
        bars: [48., 0., 48., 0.],
        ..Window::default()
    });
    p.frame();
    let anchor_id = id(&p, "anchor");
    let anchor = p.rect_of(anchor_id).unwrap();
    p.tap(anchor_id).unwrap();
    p.run_commands(|| ());
    p.frame();
    let frame = menu_frame(&p);
    assert_eq!(
        frame[1],
        (anchor.1 + anchor.3).round() as i32,
        "menu must flip below anchor rather than overlapping top status bar: {frame:?}"
    );
}

/// Platform menus keep persistent `area::History` on `top::Open`: a selected
/// fallback survives anchor movement while it still fits, and re-evaluates
/// cleanly when a menu's rows widen on re-measure (`sync_surface`).
#[test]
fn platform_menu_persists_fallback_history_across_anchor_moves_and_wide_menu_retries() {
    let source = r#"component App
  state y = 20
  state wide = false
  action moveY(next: number)
    y = next
  action widen
    wide = true
  action noop
    wide = wide
  view
    main width="100%" height="100%"
      button "Anchor" id="anchor" testId="anchor" popovertarget="menu" position="absolute" left=160 top=y width=80 height=40
      column id="menu" popover="auto" role="menu" position-area="top" position-try-fallbacks="flip-block"
        button (wide ? "A substantially wider platform menu row label" : "Short") press=noop popovertarget="menu" popovertargetaction="hide"
        button "Second" press=noop popovertarget="menu" popovertargetaction="hide"
"#;
    for overlays in [true, false] {
        let mut p = boot(source, (480., 600.), overlays);
        let anchor_id = id(&p, "anchor");

        // At y=20, `top` overflows the top edge so `flip-block` selects `bottom`.
        p.tap(anchor_id).unwrap();
        p.run_commands(|| ());
        p.frame();
        let initial = menu_frame(&p);
        assert_eq!(
            initial[1], 60,
            "overlays={overlays}: flipped below y=20..60"
        );

        // Moving the anchor down to y=260 leaves room for `top`, but `bottom`
        // still fits, so persistent fallback history keeps `bottom` (CSS Anchor
        // Positioning 1 §6.5).
        act(&mut p, "moveY", vec![Value::Number(260.)]);
        let moved = menu_frame(&p);
        assert_eq!(
            moved[1], 300,
            "overlays={overlays}: persistent fallback keeps bottom after anchor moves to 260: {moved:?}"
        );

        // Widening the menu re-measures it (`Options.size` changes), resetting
        // fallback selection to base `top`, which now fits at y=260.
        act(&mut p, "widen", vec![]);
        let widened = menu_frame(&p);
        assert!(
            widened[2] > moved[2],
            "overlays={overlays}: menu widened ({} > {})",
            widened[2],
            moved[2]
        );
        assert_eq!(
            widened[1] + widened[3],
            260,
            "overlays={overlays}: wide-menu retry returns to fitting base `top`: {widened:?}"
        );
    }
}
