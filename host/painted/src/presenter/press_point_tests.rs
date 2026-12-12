//! LLP 1021 D2: a popover opened at the press. The button's `press` hears
//! where the pointer was and writes it as the popover's `left`/`top`; the
//! neutral surface opens there, held in the window near its edge, and a
//! key's press (at 0, 0) leaves it at its invoker. Each press reads its own
//! path's point, never an earlier press's.
use super::*;
use exact_runner::Value;

const APP: &str = r#"component App
  state x = 0
  state y = 0
  state pointed = false
  action open(e: MouseEvent)
    pointed = e.clientX != 0 or e.clientY != 0
    x = e.clientX
    y = e.clientY
    showPopover("pop", source="open")
  view
    column width="100%" height="100%"
      button press=open id="open" testId="open" width=460 height=300
        text "Open"
      column id="pop" testId="pop" popover="auto" margin=0 width=120 height=80 left=(pointed ? `${x}px` : "auto") top=(pointed ? `${y}px` : "auto")
        text "Inside"
"#;

fn boot() -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(APP),
        (),
        (480., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.frame();
    p
}

fn id(p: &Presenter<()>, name: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

/// A click at (`x`, `y`) and where the popover it opened is drawn.
fn click(p: &mut Presenter<()>, x: f32, y: f32, at: f64) -> (f32, f32, f32, f32) {
    p.pointer_down(x, y, at).unwrap();
    p.pointer_up(x, y, at + 50.).unwrap();
    p.run_commands(|| ());
    p.frame();
    p.rect_of(id(p, "pop")).expect("the popover is drawn")
}

#[test]
fn a_popover_opens_at_the_press_and_stays_in_the_window_by_its_edge() {
    let mut p = boot();
    let (x, y, ..) = click(&mut p, 30., 8., 0.);
    assert_eq!(p.host.runner().slot("x"), Some(&Value::Number(30.)));
    assert_eq!(p.host.runner().slot("y"), Some(&Value::Number(8.)));
    assert_eq!((x, y), (30., 8.));
    p.close_surface(200.);
    p.frame();
    // By the bottom-right corner: flips to the start side of the point, inside the window.
    let (x, y, w, h) = click(&mut p, 450., 290., 400.);
    assert!(x + w <= 480. && y + h <= 400., "{x},{y} {w}x{h}");
    assert_eq!((x, y), (450. - w, 290.));
}

#[test]
fn a_keys_press_leaves_it_at_its_invoker() {
    let mut p = boot();
    let open = id(&p, "open");
    p.dispatch_press(open, 0., false);
    p.run_commands(|| ());
    p.frame();
    assert_eq!(p.host.runner().slot("pointed"), Some(&Value::Bool(false)));
    assert_eq!(p.press_event(false), Event::Press);
}

/// A finger's press (the contact's own activation, not the mouse's click)
/// carries where it lifted, not where the mouse last clicked; a key's after
/// it carries none.
#[test]
fn a_touch_carries_its_own_point_and_a_key_none() {
    let mut p = boot();
    click(&mut p, 30., 8., 0.);
    p.close_surface(100.);
    p.frame();
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.pointer_down(200., 120., 200.).unwrap();
    p.pointer_up(200., 120., 250.).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.host.runner().slot("x"), Some(&Value::Number(200.)));
    assert_eq!(p.host.runner().slot("y"), Some(&Value::Number(120.)));
    p.close_surface(300.);
    let open = id(&p, "open");
    p.dispatch_press(open, 400., false);
    p.run_commands(|| ());
    assert_eq!(p.host.runner().slot("pointed"), Some(&Value::Bool(false)));
}

/// Under an authored `position-area` CSS lets the area win: the popover is
/// placed against its invoker, not at the press.
#[test]
fn an_authored_position_area_wins_over_the_insets() {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(&APP.replace(
            "margin=0 width=120",
            "margin=0 position-area=\"center\" width=120",
        )),
        (),
        (480., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.frame();
    let (x, y, w, h) = click(&mut p, 30., 8., 0.);
    let open = p.rect_of(id(&p, "open")).unwrap();
    assert_eq!(
        (x + w / 2., y + h / 2.),
        (open.0 + open.2 / 2., open.1 + open.3 / 2.),
        "centred on the invoker"
    );
}

/// An anchored surface's margin is its own length, read where it is (LLP
/// 1123 D9): a registered native target's inset places it as the written length.
#[test]
fn an_anchored_surfaces_margin_reads_its_own_inset() {
    let at = |margin: &str| {
        let source = APP.replace(
            "margin=0 width=120",
            &format!("margin=0 margin-top=\"{margin}\" position-area=\"bottom\" width=120"),
        );
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(&source),
            (),
            (480., 400.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.host
            .runner_mut()
            .kernel_mut()
            .set_registered_target(
                "bar",
                Some(exact_kernel::style::targets::NativeTarget {
                    id: 1,
                    generation: 1,
                    insets: Some([30., 0., 0., 0.]),
                    frame: None,
                }),
            )
            .unwrap();
        p.host.layout().unwrap();
        p.serve_overlays();
        p.frame();
        click(&mut p, 30., 8., 0.)
    };
    let written = at("30px");
    assert_ne!(at("0px"), written, "the margin places it");
    assert_eq!(at("var(--exact-target-bar-safe-area-inset-top)"), written);
}

#[test]
fn press_reports_click_count_and_device_from_its_own_contact() {
    const SOURCE: &str = r#"component App
  state log = ""
  action down(e: PointerEvent)
    log = `${log}d(${e.pointerType});`
  action hit(tag: string, e: MouseEvent)
    log = `${log}${tag}(${e.detail},${e.pointerType},${e.clientX != 0 or e.clientY != 0});`
  view
    column width="100%" height="100%" align-items="flex-start"
      button "Go" pointerdown=down press=hit("b") testId="go" width=200 height=40
      input type="checkbox" press=hit("c") testId="check"
      button "Menu" popovertarget="menu" testId="more" width=200 height=40
      column id="menu" popover="auto" role="menu"
        button "Rename" role="menuitem" press=hit("m") testId="row"
"#;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(SOURCE),
        (),
        (480., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.frame();

    let center = |p: &mut Presenter<()>, name: &str| {
        let view = id(p, name);
        let (x, y, w, h) = p.rect_of(view).unwrap();
        (x + w / 2., y + h / 2.)
    };
    let read_log = |p: &Presenter<()>| {
        p.host
            .runner()
            .slot("log")
            .and_then(|v| v.as_str())
            .unwrap()
            .to_string()
    };

    let (gx, gy) = center(&mut p, "go");
    // Mouse single click (1, mouse), then second of a double click (2, mouse).
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_down_with_clicks(gx, gy, 10., 1).unwrap();
    p.pointer_up(gx, gy, 20.).unwrap();
    p.pointer_down_with_clicks(gx, gy, 30., 2).unwrap();
    p.pointer_up(gx, gy, 40.).unwrap();

    // Touch tap (1, touch) and pen tap (1, pen).
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.pointer_down(gx, gy, 50.).unwrap();
    p.pointer_up(gx, gy, 60.).unwrap();
    p.set_pointer_kind(crate::presenter::PointerKind::Pen);
    p.pointer_down(gx, gy, 70.).unwrap();
    p.pointer_up(gx, gy, 80.).unwrap();

    // The checkbox's touch is pointed, and the following Space is eventless.
    let (cx, cy) = center(&mut p, "check");
    assert!(cx > 0. && cy > 0., "checkbox must be away from origin");
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.pointer_down(cx, cy, 82.).unwrap();
    p.pointer_up(cx, cy, 84.).unwrap();
    p.key_down(" ", 86.);

    // Enter after a click reads (0, "", unpointed), never the previous pointer.
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_down_with_clicks(gx, gy, 90., 2).unwrap();
    p.pointer_up(gx, gy, 100.).unwrap();
    p.key_down("Enter", 110.);

    // Accessibility press reads (0, "", unpointed), never the previous pointer.
    p.reader_access(1., false);
    let go_view = id(&p, "go");
    let go_access = p
        .access_told()
        .iter()
        .find(|n| n.view == go_view)
        .expect("go is exposed to accessibility")
        .id;
    assert!(p.access_act(go_access, crate::presenter::access::act::CLICK, 0., 120.));

    // The named tap uses the host's device while preserving the previous pointer kind.
    p.set_pointer_kind(crate::presenter::PointerKind::Pen);
    p.tap(go_view).unwrap();
    assert_eq!(p.pointer_kind(), crate::presenter::PointerKind::Pen);

    // Menu row picked by pointer (mouse) reports its contact.
    let (mx, my) = center(&mut p, "more");
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_down_with_clicks(mx, my, 130., 1).unwrap();
    p.pointer_up(mx, my, 140.).unwrap();
    p.frame();
    let row_view = id(&p, "row");
    let (_, (fx, fy)) = p.desktop_surface_access().expect("menu frame");
    let shown = p.surface().expect("menu is open");
    let target = shown.targets.iter().find(|t| t.node == row_view).unwrap();
    let (rx, ry) = (
        fx + target.rect.0 + target.rect.2 / 2.,
        fy + target.rect.1 + target.rect.3 / 2.,
    );
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_down_with_clicks(rx, ry, 150., 1).unwrap();
    p.pointer_up(rx, ry, 160.).unwrap();
    p.frame();

    // Menu row picked by key reports (0, "", unpointed).
    p.pointer_down_with_clicks(mx, my, 170., 1).unwrap();
    p.pointer_up(mx, my, 180.).unwrap();
    p.frame();
    p.key_down("ArrowDown", 190.);
    p.key_down("Enter", 200.);
    p.frame();

    // Menu row picked by accessibility reports (0, "", unpointed).
    p.pointer_down_with_clicks(mx, my, 202., 1).unwrap();
    p.pointer_up(mx, my, 204.).unwrap();
    p.frame();
    p.reader_access(1., false);
    let row_access = p
        .access_told()
        .iter()
        .find(|n| n.view == row_view)
        .expect("row is exposed to accessibility")
        .id;
    assert!(p.access_act(row_access, crate::presenter::access::act::CLICK, 0., 206.));
    p.frame();

    // Menu row picked via separate-window surface_tool uses the lifting pointer's tool
    // type (finger down + pen up -> "pen"; finger down + unknown up -> "").
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_down(mx, my, 210.).unwrap();
    p.pointer_up(mx, my, 220.).unwrap();
    p.frame();
    let shown = p.surface().expect("menu is open");
    let serial = shown.serial;
    let target = shown.targets.iter().find(|t| t.node == row_view).unwrap();
    let (sx, sy) = (
        target.rect.0 + target.rect.2 / 2.,
        target.rect.1 + target.rect.3 / 2.,
    );
    p.surface_tool(serial, 0, (sx, sy), 1, 230.);
    p.surface_tool(serial, 1, (sx, sy), 2, 240.);
    p.frame();

    p.set_pointer_kind(crate::presenter::PointerKind::Pen);
    p.pointer_down(mx, my, 250.).unwrap();
    p.pointer_up(mx, my, 260.).unwrap();
    p.frame();
    let shown = p.surface().expect("menu is open");
    let serial = shown.serial;
    let target = shown.targets.iter().find(|t| t.node == row_view).unwrap();
    let (sx, sy) = (
        target.rect.0 + target.rect.2 / 2.,
        target.rect.1 + target.rect.3 / 2.,
    );
    p.surface_tool(serial, 0, (sx, sy), 1, 270.);
    p.surface_tool(serial, 1, (sx, sy), 0, 280.);

    assert_eq!(
        read_log(&p),
        "d(mouse);b(1,mouse,true);d(mouse);b(2,mouse,true);d(touch);b(1,touch,true);d(pen);b(1,pen,true);c(1,touch,true);c(0,,false);d(mouse);b(2,mouse,true);b(0,,false);d(mouse);b(0,,false);d(mouse);b(1,mouse,true);m(1,mouse,true);m(0,,false);m(0,,false);m(1,pen,true);m(1,,true);"
    );
}

#[test]
fn interleaved_releases_unidentified_down_and_named_tap_preserve_ownership_and_pointer_events() {
    const SOURCE: &str = r#"component App
  state log = ""
  action down(e: PointerEvent)
    log = `${log}pd(${e.pointerType}#${e.pointerId});`
  action up(e: PointerEvent)
    log = `${log}pu(${e.pointerType}#${e.pointerId});`
  action cancel(e: PointerEvent)
    log = `${log}pc(${e.pointerType}#${e.pointerId});`
  action hit(tag: string, e: MouseEvent)
    log = `${log}${tag}(${e.detail},${e.pointerType});`
  view
    column width="100%" height="100%" align-items="flex-start"
      button "Go" pointerdown=down pointerup=up pointercancel=cancel press=hit("b") testId="go" width=200 height=40
      button "Menu" popovertarget="menu" testId="more" width=200 height=40
      column id="menu" popover="auto" role="menu"
        button "Rename" role="menuitem" press=hit("m") testId="row"
"#;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(SOURCE),
        (),
        (480., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.frame();

    let center = |p: &mut Presenter<()>, name: &str| {
        let view = id(p, name);
        let (x, y, w, h) = p.rect_of(view).unwrap();
        (x + w / 2., y + h / 2.)
    };
    let read_log = |p: &Presenter<()>| {
        p.host
            .runner()
            .slot("log")
            .and_then(|v| v.as_str())
            .unwrap()
            .to_string()
    };

    let (gx, gy) = center(&mut p, "go");
    // Finding 1: finger down, mouse down on the same button, finger lift at the same point, then
    // mouse lift. The finger lift must not emit `(1, "mouse")` or consume the mouse's contact.
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.pointer_down(gx, gy, 10.).unwrap();
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_down_with_clicks(gx, gy, 20., 1).unwrap();
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.pointer_up(gx, gy, 30.).unwrap();
    assert_eq!(read_log(&p), "pd(touch#2);pc(touch#2);pd(mouse#1);");
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_up(gx, gy, 40.).unwrap();
    assert_eq!(
        read_log(&p),
        "pd(touch#2);pc(touch#2);pd(mouse#1);pu(mouse#1);b(1,mouse);"
    );

    // Same sequence with finger jitter before lift: finger move must not drop the mouse contact.
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.pointer_down(gx, gy, 42.).unwrap();
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_down_with_clicks(gx, gy, 44., 1).unwrap();
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.pointer_move(gx + 30., gy, 46.).unwrap();
    p.pointer_up(gx + 30., gy, 47.).unwrap();
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_up(gx, gy, 48.).unwrap();
    assert!(
        read_log(&p).ends_with("pd(touch#3);pc(touch#3);pd(mouse#1);pu(mouse#1);b(1,mouse);"),
        "{}",
        read_log(&p)
    );

    // Reverse order: mouse down, finger down, mouse lift (no-op), finger lift emits touch.
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_down_with_clicks(gx, gy, 50., 1).unwrap();
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.pointer_down(gx, gy, 60.).unwrap();
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_up(gx, gy, 70.).unwrap();
    assert!(
        read_log(&p).ends_with("pd(mouse#1);pc(mouse#1);pd(touch#4);"),
        "{}",
        read_log(&p)
    );
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.pointer_up(gx, gy, 80.).unwrap();
    assert!(
        read_log(&p).ends_with("pd(touch#4);pu(touch#4);b(1,touch);"),
        "{}",
        read_log(&p)
    );

    // Same ownership check on desktop overlay menus: finger down, mouse down, finger up, mouse up.
    let (mx, my) = center(&mut p, "more");
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_down_with_clicks(mx, my, 90., 1).unwrap();
    p.pointer_up(mx, my, 100.).unwrap();
    p.frame();
    let row_view = id(&p, "row");
    let (_, (fx, fy)) = p.desktop_surface_access().expect("menu frame");
    let shown = p.surface().expect("menu is open");
    let target = shown.targets.iter().find(|t| t.node == row_view).unwrap();
    let (rx, ry) = (
        fx + target.rect.0 + target.rect.2 / 2.,
        fy + target.rect.1 + target.rect.3 / 2.,
    );
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.pointer_down(rx, ry, 110.).unwrap();
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_down_with_clicks(rx, ry, 120., 1).unwrap();
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.pointer_up(rx, ry, 130.).unwrap();
    assert!(
        !read_log(&p).contains("m("),
        "finger lift must not choose menu row"
    );
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    p.pointer_up(rx, ry, 140.).unwrap();
    assert!(read_log(&p).ends_with("m(1,mouse);"), "{}", read_log(&p));
    p.frame();

    // Finding 4: Android SurfaceView's `pointer_down_at` supplies no tool type and must report
    // `(1, "")` rather than mislabeling as `"touch"` when `pointer_kind` is Touch.
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.pointer_down_at(gx, gy, 150., 150.).unwrap();
    p.pointer_up_at(gx, gy, 160., 160.).unwrap();
    assert!(
        read_log(&p).ends_with("pd(touch#5);pu(touch#5);b(1,);"),
        "{}",
        read_log(&p)
    );

    // The pen's contact ends before the agent tap, whose three events share the host device.
    p.set_pointer_kind(crate::presenter::PointerKind::Pen);
    p.pointer_down(gx, gy, 170.).unwrap();
    p.pointer_up(gx, gy, 180.).unwrap();
    let go_view = id(&p, "go");
    p.tap(go_view).unwrap();
    assert!(
        read_log(&p).ends_with("pd(pen#6);pu(pen#6);b(1,pen);pd(mouse#1);pu(mouse#1);b(1,mouse);"),
        "{}",
        read_log(&p)
    );
    assert_eq!(p.pointer_kind(), PointerKind::Pen);
}

#[test]
fn access_click_preserves_pointerdown_revalidation_and_suppresses_press() {
    const SOURCE: &str = r#"component App
  state off = false
  state log = ""
  action down(e: PointerEvent)
    log = `${log}down;`
    off = true
  action up(e: PointerEvent)
    log = `${log}up;`
  action hit(e: MouseEvent)
    log = `${log}press(${e.detail},${e.pointerType});`
  view
    column width="100%" height="100%"
      button "Go" disabled=off pointerdown=down pointerup=up press=hit testId="go" width=200 height=40
"#;
    let run = |via_access: bool| {
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(SOURCE),
            (),
            (400., 200.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let go = id(&p, "go");
        if via_access {
            p.reader_access(1., false);
            let node = p.access_told().iter().find(|n| n.view == go).unwrap().id;
            assert!(p.access_act(node, crate::presenter::access::act::CLICK, 0., 10.));
        } else {
            p.tap(go).unwrap();
        }
        p.host
            .runner()
            .slot("log")
            .and_then(|v| v.as_str())
            .unwrap()
            .to_string()
    };
    assert_eq!(run(false), "down;up;");
    assert_eq!(run(true), "down;up;");
}

#[test]
fn bar_tab_and_up_press_report_lifting_tool_and_origin_coordinates() {
    struct NoopPainter;
    impl crate::presenter::top::SurfacePainter for NoopPainter {
        fn record(
            &mut self,
            _: (f32, f32),
            _: f32,
            _: &mut dyn FnMut(&mut dyn crate::paint::Backend),
        ) -> Vec<u32> {
            Vec::new()
        }
    }
    const SOURCE: &str = r#"routes nav
  tab home "/"
    detail "/detail"
  tab other "/other"
component App
  state log = ""
  action pick(name: string, e: MouseEvent)
    log = `${log}${name}(${e.detail},${e.pointerType},${e.clientX},${e.clientY});`
    nav = select(nav, name)
  action go_back(e: MouseEvent)
    log = `${log}up(${e.detail},${e.pointerType},${e.clientX},${e.clientY});`
  action open_detail
    nav = push(nav, "/detail")
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%" display="flex" flex-direction="column"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key = t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key = e.id
              column navigationKey=`${e.id}` position="absolute" inset=0
                if e.name == "detail"
                  header display="flex"
                    button id="back" press=go_back testId="back"
                      image "symbol:back"
                    text "Detail" role="heading"
                else
                  button "Open" press=open_detail testId="open-detail"
                text e.name
      row role="tablist"
        button role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home") press=pick("home") testId="tab-home"
          text "Home"
        button role="tab" aria-controls="panel-other" aria-selected=(nav.tab == "other") press=pick("other") testId="tab-other"
          text "Other"
"#;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(SOURCE),
        (),
        (412., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(p.serve_bars(Box::new(NoopPainter)), None);
    p.frame();
    // Push a detail route with an authored navigationBack control to test What::Up.
    let open = id(&p, "open-detail");
    p.tap(open).unwrap();
    p.frame();
    let back = id(&p, "back");
    let up_rect = p
        .bars()
        .0
        .expect("top bar")
        .targets
        .iter()
        .find(|t| t.what == crate::presenter::bars::What::Up)
        .expect("Up target")
        .rect;
    let up_at = (up_rect.0 + up_rect.2 / 2., up_rect.1 + up_rect.3 / 2.);
    // Finger down + finger up -> (1, "touch"); finger down + stylus lift -> (1, "pen");
    // Agent taps use the host's device. Accessibility and system back activations have no pointer.
    p.bar_tool(crate::presenter::bars::TOP, 0, up_at, 1, 10.);
    p.bar_tool(crate::presenter::bars::TOP, 1, up_at, 1, 20.);
    p.bar_tool(crate::presenter::bars::TOP, 0, up_at, 1, 30.);
    p.bar_tool(crate::presenter::bars::TOP, 1, up_at, 2, 40.);
    p.set_pointer_kind(crate::presenter::PointerKind::Mouse);
    assert!(p.bar_tap(back, true).unwrap().is_ok());
    p.reader_access(1., false);
    let up_access = p
        .access_told()
        .iter()
        .find(|n| n.role == crate::presenter::access::role::UP)
        .expect("Up arrow in accessibility tree")
        .id;
    assert!(p.access_act(up_access, crate::presenter::access::act::CLICK, 0., 50.));
    assert!(p.system_back(60.));

    let other = id(&p, "tab-other");
    let target = p
        .bars()
        .1
        .expect("bottom bar")
        .targets
        .iter()
        .find(|t| t.what == crate::presenter::bars::What::Tab(other))
        .expect("other tab target")
        .rect;
    let at = (target.0 + target.2 / 2., target.1 + target.3 / 2.);
    // Finger down + stylus lift -> "pen", finger lift -> "touch", unknown lift -> "", accessibility -> (0, "").
    for (i, up_tool) in [2, 1, 0].into_iter().enumerate() {
        let t = 100. + i as f64 * 20.;
        p.bar_tool(crate::presenter::bars::BOTTOM, 0, at, 1, t);
        p.bar_tool(crate::presenter::bars::BOTTOM, 1, at, up_tool, t + 10.);
    }
    assert!(p.bar_tap(other, false).unwrap().is_ok());
    let log = p
        .host
        .runner()
        .slot("log")
        .and_then(|v| v.as_str())
        .unwrap();
    assert_eq!(
        log,
        "up(1,touch,0,0);up(1,pen,0,0);up(1,mouse,0,0);up(0,,0,0);up(0,,0,0);other(1,pen,0,0);other(1,touch,0,0);other(1,,0,0);other(0,,0,0);"
    );
}

#[test]
fn hover_and_mouse_click_use_mouse_when_pointer_kind_is_touch() {
    const SOURCE: &str = r#"component App
  state log = ""
  action over(h: bool)
    log = `${log}hover(${h});`
  action cm(e: PointerEvent)
    log = `${log}cm(${e.pointerType}#${e.pointerId},${e.isPrimary});`
  view
    column width=300 height=200
      box hover=over contextmenu=cm testId="pad" width=200 height=100
"#;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(SOURCE),
        (),
        (300., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.frame();
    let pad = id(&p, "pad");
    // Starting from Touch, hover switches to Mouse and stays hovered.
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.hover(pad).unwrap();
    assert!(!p.hovered.is_empty());
    p.follow_pointer();
    assert!(!p.hovered.is_empty());
    // Secondary mouse_click from Touch uses Mouse and restores Touch afterwards.
    p.set_pointer_kind(crate::presenter::PointerKind::Touch);
    p.mouse_click(pad, None, true).unwrap();
    assert_eq!(p.pointer_kind(), crate::presenter::PointerKind::Touch);
    let log = p
        .host
        .runner()
        .slot("log")
        .and_then(|v| v.as_str())
        .unwrap();
    assert_eq!(log, "hover(true);cm(mouse#1,false);");
}

#[test]
fn default_pointer_kind_radio_unidentified_down_runs_press_and_checks() {
    const SOURCE: &str = r#"component App
  state picked = false
  state log = ""
  action choose(v: string)
    picked = v == "on"
  action pressed(e: MouseEvent)
    log = `${log}r(${e.detail},${e.pointerType});`
  view
    column width=200 height=120 align-items="flex-start"
      input type="radio" name="g" value="on" checked=picked change=choose press=pressed testId="rad"
"#;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(SOURCE),
        (),
        (200., 120.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    assert_eq!(p.pointer_kind(), crate::presenter::PointerKind::Mouse);
    let (x, y, w, h) = p.rect_of(id(&p, "rad")).unwrap();
    let (cx, cy) = (x + w / 2., y + h / 2.);
    // Unidentified `pointer_down_at` (Android SurfaceView `Command::Touch`) keeps `click_control`.
    p.pointer_down_at(cx, cy, 10., 10.).unwrap();
    p.pointer_up_at(cx, cy, 20., 20.).unwrap();
    assert_eq!(
        p.host.runner().slot("picked"),
        Some(&exact_runner::Value::Bool(true))
    );
    let log = p
        .host
        .runner()
        .slot("log")
        .and_then(|v| v.as_str())
        .unwrap();
    assert_eq!(log, "r(1,);");
}

#[test]
fn direct_control_press_reports_the_contact_and_runs_the_default_action() {
    let plan = crate::test_plan(
        r#"component App
  state log = ""
  action pressed(name: string, e: MouseEvent)
    log = `${log}${name}(${e.detail},${e.pointerType},${e.clientX > 0});`
  action choose(v: string)
    log = `${log}choose(${v});`
  view
    column align-items="flex-start"
      input type="radio" name="g" value="on" change=choose press=pressed("radio") testId="radio"
      input type="file" id="file" press=pressed("file") testId="file"
"#,
    );
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &plan,
        (),
        (240., 140.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    for (name, kind, now) in [
        ("radio", PointerKind::Touch, 10.),
        ("radio", PointerKind::Pen, 30.),
        ("file", PointerKind::Pen, 50.),
    ] {
        let (x, y, w, h) = p.rect_of(id(&p, name)).unwrap();
        let (x, y) = (x + w / 2., y + h / 2.);
        p.set_pointer_kind(kind);
        p.pointer_down(x, y, now).unwrap();
        p.pointer_up(x, y, now + 5.).unwrap();
    }
    assert!(p.radio_checked(id(&p, "radio")));
    assert_eq!(
        p.host.runner().slot("log").and_then(|v| v.as_str()),
        Some("radio(1,touch,true);choose(on);radio(1,pen,true);file(1,pen,true);")
    );
}

#[test]
fn direct_control_feedback_keeps_defaults_and_range_taps_dispatch_press() {
    let plan = crate::test_plan(
        r#"component App
  state log = ""
  state checked = false
  state rangeOff = false
  state checkX = 0
  state checkY = 0
  action pressed(name: string, e: MouseEvent)
    log = `${log}${name}(${e.detail},${e.pointerType});`
    if name == "c"
      checkX = e.clientX
      checkY = e.clientY
  action check(v: bool)
    checked = v
    log = `${log}checked(${v});`
  action radio(v: string)
    log = `${log}radio(${v});`
  action slide(v: number)
    log = `${log}range(${v > 50});`
  action disableRange(v: number)
    rangeOff = true
    log = `${log}disabled(${v > 50});`
  view
    column align-items="flex-start" padding-top=50
      input type="checkbox" checked=checked change=check press=pressed("c") -exact-press-opacity=0.5 testId="check"
      input type="radio" name="g" value="on" change=radio press=pressed("r") -exact-press-opacity=0.5 testId="radio"
      input type="range" value=0 change=slide press=pressed("s") testId="range"
      input type="range" value=0 disabled=rangeOff change=disableRange press=pressed("off") testId="off"
"#,
    );
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &plan,
        (),
        (240., 140.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    for (name, kind, now, offset) in [
        ("check", PointerKind::Touch, 10., 0.5),
        ("radio", PointerKind::Pen, 30., 0.5),
        ("range", PointerKind::Touch, 50., 0.75),
        ("range", PointerKind::Pen, 70., 0.9),
        ("off", PointerKind::Touch, 90., 0.75),
    ] {
        let (x, y, w, h) = p.rect_of(id(&p, name)).unwrap();
        let (x, y) = (x + w * offset, y + h / 2.);
        p.set_pointer_kind(kind);
        let down_x = if name == "check" { x - 1. } else { x };
        p.pointer_down(down_x, y, now).unwrap();
        p.pointer_up(x, y, now + 5.).unwrap();
        if name == "check" {
            assert_eq!(
                p.host.runner().slot("checkX"),
                Some(&Value::Number(x.into()))
            );
            assert_eq!(
                p.host.runner().slot("checkY"),
                Some(&Value::Number(y.into()))
            );
        }
    }
    assert_eq!(
        p.host.runner().slot("log").and_then(|v| v.as_str()),
        Some("c(1,touch);checked(true);r(1,pen);radio(on);range(true);s(1,touch);range(true);s(1,pen);disabled(true);")
    );
    assert!(p.radio_checked(id(&p, "radio")));
}

#[test]
fn agent_overlay_mouse_down_then_omitted_mouse_up_releases_and_presses() {
    const SOURCE: &str = r#"component App
  state log = ""
  action picked(e: MouseEvent)
    log = `${log}row(${e.detail},${e.pointerType});`
  view
    column width=300 height=300 align-items="flex-start"
      button "Open" popovertarget="m" testId="open" width=120 height=36
      column id="m" role="menu" popover="auto"
        button "Pick" role="menuitem" press=picked testId="row"
"#;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(SOURCE),
        (),
        (300., 300.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.frame();
    let open = id(&p, "open");
    p.tap(open).unwrap();
    p.frame();
    let (_, (ox, oy)) = p.desktop_surface_access().expect("overlay surface");
    let target = p.surface().expect("overlay menu open").targets[0].rect;
    let (rx, ry) = (ox + target.0 + target.2 / 2., oy + target.1 + target.3 / 2.);

    let ask = |p: &mut Presenter<()>, req: &str| -> serde_json::Value {
        serde_json::from_str(&crate::agent::answer(p, req)).unwrap()
    };
    let down = ask(
        &mut p,
        &format!(r#"{{"op":"tap","phase":"down","id":{open},"x":{rx},"y":{ry},"mouse":true}}"#),
    );
    assert_eq!(down["contact"], true, "{down}");
    assert!(p.overlay_pointer_held());
    // Omitting `mouse` on `up` must reuse the initiating `PointerKind::Mouse`.
    let up = ask(&mut p, r#"{"op":"tap","phase":"up"}"#);
    assert_eq!(up["contact"], false, "{up}");
    assert!(!p.overlay_pointer_held());
    assert_eq!(p.interaction_hold(), None);
    let log = p
        .host
        .runner()
        .slot("log")
        .and_then(|v| v.as_str())
        .unwrap();
    assert_eq!(log, "row(1,mouse);");
    // A subsequent phased `down` succeeds (no stranded overlay press).
    let next = ask(
        &mut p,
        &format!(r#"{{"op":"tap","phase":"down","id":{open},"mouse":true}}"#),
    );
    assert_eq!(next["contact"], true, "{next}");
    let done = ask(&mut p, r#"{"op":"tap","phase":"up"}"#);
    assert_eq!(done["contact"], false, "{done}");
}

#[test]
fn agent_overlay_conflicting_mouse_flag_on_up_keeps_contact_until_matching_release() {
    const SOURCE: &str = r#"component App
  state log = ""
  action hit(e: MouseEvent)
    log = `${log}row(${e.detail},${e.pointerType});`
  view
    column width=300 height=300
      button "Open" testId="open" popovertarget="menu" width=120 height=40
      column id="menu" popover="auto" role="menu"
        button "Item" press=hit
"#;
    let plan = crate::test_plan(SOURCE);
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &plan,
        (),
        (300., 300.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.frame();
    let open = id(&p, "open");
    p.tap(open).unwrap();
    p.frame();
    let (_, (ox, oy)) = p.desktop_surface_access().expect("overlay surface");
    let target = p.surface().expect("overlay menu open").targets[0].rect;
    let (rx, ry) = (ox + target.0 + target.2 / 2., oy + target.1 + target.3 / 2.);
    let ask = |p: &mut Presenter<()>, req: &str| -> serde_json::Value {
        serde_json::from_str(&crate::agent::answer(p, req)).unwrap()
    };

    let down = ask(
        &mut p,
        &format!(r#"{{"op":"tap","phase":"down","id":{open},"x":{rx},"y":{ry},"mouse":true}}"#),
    );
    assert_eq!(down["contact"], true, "{down}");
    // Conflicting explicit `"mouse":false` on `up` must be rejected before clearing contact.
    let bad_up = ask(&mut p, r#"{"op":"tap","phase":"up","mouse":false}"#);
    assert!(bad_up.get("error").is_some(), "{bad_up}");
    assert!(p.overlay_pointer_held());
    assert!(p.agent_contact.is_held());
    // Matching release completes the click cleanly and releases the replacement hold.
    let ok_up = ask(&mut p, r#"{"op":"tap","phase":"up","mouse":true}"#);
    assert_eq!(ok_up["contact"], false, "{ok_up}");
    assert!(!p.overlay_pointer_held());
    assert_eq!(p.interaction_hold(), None);
    assert_eq!(
        p.host.runner().slot("log").and_then(|v| v.as_str()),
        Some("row(1,mouse);")
    );
    assert_eq!(
        p.reload(&plan, ()).unwrap(),
        crate::presenter::ReloadResult::Applied(None)
    );
}

#[test]
fn interleaved_touch_and_mouse_desktop_scrollbar_and_outside_dismissed_overlay() {
    const SOURCE: &str = r#"component App
  state log = ""
  action noop
    log = log
  action over(h: bool)
    log = `${log}h(${h});`
  action pm(e: PointerEvent)
    log = `${log}pm(${e.pointerType});`
  action pd(e: PointerEvent)
    log = `${log}pd(${e.pointerType});`
  action pc(e: PointerEvent)
    log = `${log}pc(${e.pointerType});`
  view
    column width=260 height=260
      button "Open" testId="open" popovertarget="menu" width=100 height=30
      column id="menu" popover="auto" role="menu"
        button "Row" role="menuitem" press=noop
      column testId="list" width=240 height=160 overflow-y="auto"
        box testId="content" width=200 height=800 flex-shrink=0 pointerdown=pd pointercancel=pc hover=over pointermove=pm
"#;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(SOURCE),
        (),
        (260., 260.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.set_scrollbars(false);
    p.frame();
    let bar = p.brush.scrollbars.bars[0];
    let (tx, ty) = (
        bar.thumb.0 + bar.thumb.2 / 2.,
        bar.thumb.1 + bar.thumb.3 / 2.,
    );

    // Input A: Touch down on scrollable content, Mouse grabs scrollbar thumb, Mouse lifts,
    // unpressed Mouse moves, Touch lifts, then unpressed Mouse moves over content.
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(40., 80., 1.).unwrap();
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_down(tx, ty, 2.).unwrap();
    assert!(p.contact.is_none(), "scrollbar press cancels prior contact");
    assert!(p.brush.scrollbars.drag.is_some());
    p.pointer_move(tx, ty + 40., 3.).unwrap();
    let dragged = p.scroll_of(bar.id).1;
    assert!(dragged > 0.);
    p.pointer_up(tx, ty + 40., 4.).unwrap();
    assert!(p.brush.scrollbars.drag.is_none());
    assert!(p.brush.scrollbars.pressed.is_none());
    // Unpressed Mouse move must not keep dragging the scrollbar.
    p.pointer_move(tx, ty + 90., 5.).unwrap();
    assert_eq!(p.scroll_of(bar.id).1, dragged);
    // Touch lift after Mouse released must not jump the scrollbar or strand contact.
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_up(40., 10., 6.).unwrap();
    assert_eq!(p.scroll_of(bar.id).1, dragged);
    assert!(p.contact.is_none());
    // Subsequent unpressed Mouse move over content still hovers and fires free pointermove.
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_move(40., 80., 7.).unwrap();
    let log = p
        .host
        .runner()
        .slot("log")
        .and_then(|v| v.as_str())
        .unwrap();
    assert!(
        log.contains("pd(touch);pc(touch);") && log.ends_with("h(true);pm(mouse);"),
        "{log}"
    );

    // Input B: Touch dismisses desktop overlay by clicking outside, Mouse grabs scrollbar thumb,
    // Mouse lifts, Touch lifts, then unpressed Mouse moves: scrollbar must not remain stuck dragging.
    p.frame();
    let open = id(&p, "open");
    p.tap(open).unwrap();
    p.frame();
    assert!(p.surface().is_some());
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(250., 250., 20.).unwrap();
    assert!(p.surface().is_none());
    assert_eq!(p.top.overlay.pressed, Some(PointerKind::Touch));
    p.frame();
    let bar = p.brush.scrollbars.bars[0];
    let (tx, ty) = (
        bar.thumb.0 + bar.thumb.2 / 2.,
        bar.thumb.1 + bar.thumb.3 / 2.,
    );
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_down(tx, ty, 21.).unwrap();
    assert!(p.top.overlay.pressed.is_none());
    assert!(p.brush.scrollbars.drag.is_some());
    p.pointer_move(tx, ty - 20., 22.).unwrap();
    let settled = p.scroll_of(bar.id).1;
    p.pointer_up(tx, ty - 20., 23.).unwrap();
    assert!(p.brush.scrollbars.drag.is_none());
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_up(250., 250., 24.).unwrap();
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_move(tx, ty + 80., 25.).unwrap();
    assert_eq!(p.scroll_of(bar.id).1, settled);
}

#[test]
fn interleaved_touch_and_mouse_on_modal_sheet_preserve_device_ownership() {
    use super::stage::tests::{after, phone_source, tap};
    let mut p = phone_source(
        r##"routes nav
  home "/"
    sheet "/sheet"
component App
  state log = ""
  action open
    nav = push(nav, "/sheet")
  action pd(e: PointerEvent)
    log = `${log}pd(${e.pointerType});`
  action pc(e: PointerEvent)
    log = `${log}pc(${e.pointerType});`
  action pm(e: PointerEvent)
    log = `${log}pm(${e.pointerType});`
  action over(h: bool)
    log = `${log}h(${h});`
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            button press=open testId="open" width=120 height=48
              text "Open"
            box testId="home-hov" width=120 height=48 hover=over pointermove=pm
        if e.name == "sheet"
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" position="absolute" inset=0 padding=16
            box testId="body" width=200 height=120 pointerdown=pd pointercancel=pc
"##,
    );
    tap(&mut p, "open");
    after(&mut p, 1000.);
    p.frame();
    let (bx, by, bw, bh) = p.rect_of(id(&p, "body")).unwrap();
    let (cx, cy) = (bx + bw / 2., by + bh / 2.);

    let t = p.host.now();
    // Touch down on modal sheet sets pending sheet drag (`moving: false`, owner Touch) and page contact.
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(cx, cy, t + 10.).unwrap();
    assert!(p.stage_drag_pending());
    assert_eq!(p.contact_owner(), Some(PointerKind::Touch));
    // Unpressed Mouse move past 8 dp slop must NOT drag the sheet or cancel the Touch contact.
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_move(cx, cy + 40., t + 15.).unwrap();
    assert!(!p.stage_follows_finger());
    assert_eq!(p.contact_owner(), Some(PointerKind::Touch));
    // Mouse down on scrim cancels prior Touch contact; Touch up does not dismiss; Mouse up dismisses.
    p.pointer_down(20., 20., t + 20.).unwrap();
    assert!(p.contact.is_none());
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_up(cx, cy, t + 25.).unwrap();
    assert!(p.stage_contact().is_some(), "Touch lift keeps Mouse scrim");
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_up(20., 20., t + 30.).unwrap();
    after(&mut p, 1000.);
    p.frame();
    assert!(p.stage_contact().is_none());
    // Home screen hover + free pointermove work normally after the sheet closes.
    let (hx, hy, hw, hh) = p.rect_of(id(&p, "home-hov")).unwrap();
    let t2 = p.host.now();
    p.pointer_move(hx + hw / 2., hy + hh / 2., t2 + 10.)
        .unwrap();
    let log = p
        .host
        .runner()
        .slot("log")
        .and_then(|v| v.as_str())
        .unwrap();
    assert_eq!(log, "pd(touch);pc(touch);h(true);pm(mouse);");
}

#[test]
fn aux_mouse_pointer_held_does_not_strand_touch_press_contact() {
    const SOURCE: &str = r#"component App
  state log = ""
  action pressed(e: MouseEvent)
    log = `${log}press(${e.detail},${e.pointerType});`
  action pd(e: PointerEvent)
    log = `${log}pd(${e.pointerType});`
  action pu(e: PointerEvent)
    log = `${log}pu(${e.pointerType});`
  action pc(e: PointerEvent)
    log = `${log}pc(${e.pointerType},${e.clientX},${e.clientY});`
  action pm(e: PointerEvent)
    log = `${log}pm(${e.pointerType});`
  action over(h: bool)
    log = `${log}h(${h});`
  view
    column width=300 height=240 gap=10
      button "Go" press=pressed testId="btn" width=200 height=60
      box pointerdown=pd pointerup=pu pointercancel=pc testId="pad" width=200 height=60
      box hover=over pointermove=pm testId="hov" width=200 height=60
"#;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(SOURCE),
        (),
        (300., 240.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    let center = |p: &mut Presenter<()>, name: &str| {
        let (x, y, w, h) = p.rect_of(id(p, name)).unwrap();
        (x + w / 2., y + h / 2.)
    };
    let (bx, by) = center(&mut p, "btn");
    let (px, py) = center(&mut p, "pad");
    let (hx, hy) = center(&mut p, "hov");

    use crate::presenter::PointerKind::{Mouse, Touch};
    let read_log = |p: &Presenter<()>| {
        p.host
            .runner()
            .slot("log")
            .and_then(|v| v.as_str())
            .unwrap()
            .to_owned()
    };
    for (time, lost, expected) in [
        (
            10.,
            false,
            "pd(mouse);press(1,touch);pu(mouse);h(true);pm(mouse);".into(),
        ),
        (
            60.,
            true,
            format!("pd(mouse);pc(mouse,{px},{py});press(1,touch);h(true);pm(mouse);"),
        ),
    ] {
        assert!(p.hover_at(None, time).is_none());
        let before = read_log(&p).len();
        p.set_pointer_kind(Touch);
        p.pointer_down(bx, by, time).unwrap();
        p.set_pointer_kind(Mouse);
        p.pointer_aux(2, true, px, py, time + 10.);
        if lost {
            p.mouse_buttons_lost(time + 15.).unwrap();
        }
        p.set_pointer_kind(Touch);
        p.pointer_up(bx, by, time + 20.).unwrap();
        assert!(p.contact_position().is_none());
        p.set_pointer_kind(Mouse);
        if !lost {
            p.pointer_aux(2, false, px, py, time + 30.);
        }
        p.pointer_move(hx, hy, time + 40.).unwrap();
        assert_eq!(&read_log(&p)[before..], expected);
    }
}

#[test]
fn cancelled_chrome_grabs_stay_silent_until_mouse_release() {
    use super::stage::tests::{after, phone_source, tap};
    const SOURCE: &str = r#"component App
  state log = ""
  action pm(e: PointerEvent)
    log = `${log}pm(${e.pointerType},${e.buttons});`
  action open
    showPopover("menu", source="open")
  action noop
    log = `${log}noop;`
  view
    column width=300 height=280
      button "Open" id="open" testId="open" press=open width=100 height=32
      column id="menu" popover="auto" role="menu"
        button "Item" press=noop
      column width=240 height=160 overflow-y="auto" testId="list"
        box testId="pad" width=240 height=600 flex-shrink=0 pointermove=pm
"#;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(SOURCE),
        (),
        (300., 280.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.set_scrollbars(false);
    p.frame();
    let bar = p.brush.scrollbars.bars[0];
    let (tx, ty) = (
        bar.thumb.0 + bar.thumb.2 / 2.,
        bar.thumb.1 + bar.thumb.3 / 2.,
    );
    let slot = |p: &Presenter<()>| {
        p.host
            .runner()
            .slot("log")
            .and_then(|v| v.as_str())
            .unwrap()
            .to_owned()
    };

    // 1) Mouse holds scrollbar thumb; Touch presses and lifts on page content;
    // still-held Mouse moves over pointermove= box must stay silent until Mouse lifts.
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_down(tx, ty, 1.).unwrap();
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(40., 80., 2.).unwrap();
    p.pointer_up(40., 80., 3.).unwrap();
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_move(40., 90., 4.).unwrap();
    assert_eq!(
        slot(&p),
        "",
        "cancelled scrollbar Mouse stays silent while held"
    );
    p.pointer_up(40., 90., 5.).unwrap();
    p.pointer_move(40., 95., 6.).unwrap();
    assert_eq!(slot(&p), "pm(mouse,0);", "free move resumes after release");

    // 2) Mouse holds scrollbar thumb; Touch grabs the same scrollbar and lifts;
    // still-held Mouse stays silent until release.
    p.pointer_down(tx, ty, 10.).unwrap();
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(tx, ty, 11.).unwrap();
    p.pointer_up(tx, ty, 12.).unwrap();
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_move(40., 100., 13.).unwrap();
    assert_eq!(
        slot(&p),
        "pm(mouse,0);",
        "same-chrome takeover silences Mouse"
    );
    p.pointer_up(40., 100., 14.).unwrap();

    // 3) Direct pointer_cancel while Mouse holds scrollbar thumb silences Mouse until release.
    p.pointer_down(tx, ty, 20.).unwrap();
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_cancel(21.).unwrap();
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_move(40., 105., 22.).unwrap();
    assert_eq!(
        slot(&p),
        "pm(mouse,0);",
        "direct pointer_cancel silences Mouse"
    );
    p.pointer_up(40., 105., 23.).unwrap();

    // 4) Mouse dismisses desktop overlay; Touch presses page and lifts;
    // still-held Mouse stays silent until release.
    p.tap(id(&p, "open")).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert!(p.surface().is_some());
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_down(280., 260., 30.).unwrap();
    assert!(p.surface().is_none());
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(40., 80., 31.).unwrap();
    p.pointer_up(40., 80., 32.).unwrap();
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_move(40., 110., 33.).unwrap();
    assert_eq!(
        slot(&p),
        "pm(mouse,0);",
        "cancelled overlay Mouse stays silent"
    );
    p.pointer_up(40., 110., 34.).unwrap();

    // 5) Mouse holds modal sheet scrim; Touch presses and lifts on scrim;
    // still-held Mouse stays silent after sheet closes until Mouse lifts.
    let mut sheet = phone_source(
        r##"routes nav
  home "/"
    sheet "/sheet"
component App
  state log = ""
  action open
    nav = push(nav, "/sheet")
  action pm(e: PointerEvent)
    log = `${log}pm(${e.pointerType},${e.buttons});`
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            button press=open testId="open" width=120 height=48
              text "Open"
            box testId="home-pad" width=200 height=120 pointermove=pm
        if e.name == "sheet"
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" position="absolute" inset=0 padding=16
            text "Sheet"
"##,
    );
    tap(&mut sheet, "open");
    after(&mut sheet, 1000.);
    sheet.frame();
    let t = sheet.host.now();
    sheet.set_pointer_kind(PointerKind::Mouse);
    sheet.pointer_down(20., 20., t + 10.).unwrap();
    sheet.set_pointer_kind(PointerKind::Touch);
    sheet.pointer_down(20., 20., t + 15.).unwrap();
    sheet.pointer_up(20., 20., t + 20.).unwrap();
    after(&mut sheet, 1000.);
    sheet.frame();
    let (hx, hy, hw, hh) = sheet.rect_of(id(&sheet, "home-pad")).unwrap();
    let t2 = sheet.host.now();
    sheet.set_pointer_kind(PointerKind::Mouse);
    sheet
        .pointer_move(hx + hw / 2., hy + hh / 2., t2 + 10.)
        .unwrap();
    assert_eq!(
        slot(&sheet),
        "",
        "cancelled scrim Mouse stays silent until up"
    );
    sheet
        .pointer_up(hx + hw / 2., hy + hh / 2., t2 + 15.)
        .unwrap();
    sheet
        .pointer_move(hx + hw / 2. + 1., hy + hh / 2., t2 + 20.)
        .unwrap();
    assert_eq!(slot(&sheet), "pm(mouse,0);");
}
