use super::accesskit::map_node;
use super::*;
use crate::presenter::access::{act, flag, role};
use ::accesskit::{Action, Role};

const APP: &str = r##"component App
  state log = ""
  state pressed = ""
  state dynTab = 0
  action onFocus(tag: string)
    log = log == "" ? `F:${tag}` : `${log} F:${tag}`
  action onBlur(tag: string)
    log = log == "" ? `B:${tag}` : `${log} B:${tag}`
  action onPress(tag: string)
    pressed = pressed == "" ? tag : `${pressed} ${tag}`
  action focusTriB
    focus("tri-b")
  action focusDef
    focus("def-circle")
  action dropFocus
    blur()
  action hideDyn
    dynTab = -1
  view
    column width=400 height=320 padding=10 gap=8
      button "Before" testId="before"
      svg width=160 height=120 viewBox="0 0 160 120" aria-label="Chart" testId="chart"
        defs
          circle id="def-circle" testId="def-circle" cx=10 cy=10 r=8 fill="#999999" tabindex=0 focus=onFocus("def") blur=onBlur("def")
          rect id="sym-box" x=0 y=0 width=20 height=20 fill="#8b5cf6" tabindex=0 focus=onFocus("sym") blur=onBlur("sym")
        path id="tri-a" testId="tri-a" d="M10 10 L90 10 L90 90 Z" fill="#2563eb" tabindex=0 focus=onFocus("a") blur=onBlur("a") press=onPress("a")
        path id="tri-b" testId="tri-b" d="M10 10 L10 90 L90 90 Z" fill="#16a34a" tabindex=-1 focus=onFocus("b") blur=onBlur("b") press=onPress("b")
        circle id="dyn" testId="dyn" cx=120 cy=30 r=14 fill="#f59e0b" tabindex=dynTab focus=onFocus("dyn") blur=onBlur("dyn")
        line id="ln" testId="ln" x1=100 y1=60 x2=150 y2=60 stroke="#111111" stroke-width=4 tabindex=0 focus=onFocus("ln") blur=onBlur("ln")
        use id="used" testId="used" href="#sym-box" x=110 y=70 tabindex=0 focus=onFocus("u") blur=onBlur("u") press=onPress("u")
        text "Slice" id="lbl" testId="lbl" textX=10 textY=112 fill="#111111" tabindex=0 focus=onFocus("txt") blur=onBlur("txt")
        rect id="gone" testId="gone" x=0 y=0 width=10 height=10 fill="#ef4444" display="none" tabindex=0 focus=onFocus("gone")
      button "After" testId="after"
      button "FocusB" testId="focus-b" press=focusTriB
      button "FocusDef" testId="focus-def" press=focusDef
      button "Blur" testId="blur-btn" press=dropFocus
      button "HideDyn" testId="hide-dyn" press=hideDyn
"##;

fn boot(source: &str) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 320.),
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

fn id(p: &Presenter<()>, test_id: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

fn slot(p: &Presenter<()>, name: &str) -> String {
    p.host
        .runner()
        .slot(name)
        .and_then(|v| v.as_str())
        .unwrap_or_else(|| panic!("{name}: {:?}", p.host.runner().slot(name)))
        .to_string()
}

fn press_key(p: &mut Presenter<()>, name: &str) {
    p.key_down(name, 0.);
    p.run_commands(|| ());
}

#[test]
fn svg_shapes_join_tab_order_dispatch_focus_blur_and_activate_press_by_key() {
    let mut p = boot(APP);

    // Tab walks: before -> tri-a -> dyn -> ln -> used -> lbl -> after
    // Skipping tri-b (tabindex=-1), def-circle (inside defs), sym-box (inside defs), gone (display: none).
    let expected = ["before", "tri-a", "dyn", "ln", "used", "lbl", "after"];
    for stop in expected {
        press_key(&mut p, "Tab");
        assert_eq!(p.focus, Some(id(&p, stop)), "Tab to {stop}");
    }
    // Shift+Tab walks backward cleanly across SVG shapes.
    p.hold_modifier("ShiftLeft", true);
    for stop in ["lbl", "used", "ln", "dyn", "tri-a", "before"] {
        press_key(&mut p, "Tab");
        assert_eq!(p.focus, Some(id(&p, stop)), "Shift+Tab to {stop}");
    }
    p.hold_modifier("ShiftLeft", false);

    // Focus tri-a via Tab, activate press with Enter and Space.
    press_key(&mut p, "Tab");
    assert_eq!(p.focus, Some(id(&p, "tri-a")));
    press_key(&mut p, "Enter");
    press_key(&mut p, " ");
    assert_eq!(slot(&p, "pressed"), "a a");

    // Tab onto dyn (focus-only, no press): Enter/Space must not press anything.
    press_key(&mut p, "Tab");
    assert_eq!(p.focus, Some(id(&p, "dyn")));
    press_key(&mut p, "Enter");
    press_key(&mut p, " ");
    assert_eq!(slot(&p, "pressed"), "a a");

    // Programmatic focus(id) reaches tabindex=-1 tri-b, fires focus=, and Enter presses it.
    p.tap(id(&p, "focus-b")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.focus, Some(id(&p, "tri-b")));
    press_key(&mut p, "Enter");
    assert_eq!(slot(&p, "pressed"), "a a b");

    // From focused tabindex=-1 tri-b, Tab advances to the next stop in tree order (dyn).
    press_key(&mut p, "Tab");
    assert_eq!(p.focus, Some(id(&p, "dyn")));

    // Programmatic focus(id) on an element inside <defs> is refused and leaves focus unchanged.
    p.tap(id(&p, "focus-def")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.focus, Some(id(&p, "focus-def")));
    assert!(!slot(&p, "log").contains("F:def"), "{}", slot(&p, "log"));
    assert!(!slot(&p, "log").contains("F:sym"), "{}", slot(&p, "log"));

    // Dynamic tabindex change to -1 removes dyn from Tab order.
    p.tap(id(&p, "hide-dyn")).unwrap();
    p.run_commands(|| ());
    p.set_focus(Some(id(&p, "tri-a")), 1.);
    press_key(&mut p, "Tab");
    assert_eq!(p.focus, Some(id(&p, "ln")));

    // blur() clears focus and fires blur=.
    let before_log = slot(&p, "log");
    p.set_focus(Some(id(&p, "used")), 2.);
    assert!(slot(&p, "log").ends_with("F:u"), "{}", slot(&p, "log"));
    p.set_focus(None, 3.);
    assert!(
        slot(&p, "log").ends_with("F:u B:u") && slot(&p, "log").len() > before_log.len(),
        "{}",
        slot(&p, "log")
    );
}

#[test]
fn svg_positive_tabindex_orders_before_zero_stops() {
    let src = r##"component App
  view
    column width=300 height=200
      button "Btn" testId="btn"
      svg width=100 height=100 viewBox="0 0 100 100"
        rect x=0 y=0 width=30 height=30 fill="#111" tabindex=2 testId="second"
        circle cx=50 cy=50 r=10 fill="#222" tabindex=0 testId="zero"
        path d="M70 0 L100 0 L100 30 Z" fill="#333" tabindex=1 testId="first"
"##;
    let mut p = boot(src);
    for stop in ["first", "second", "btn", "zero"] {
        press_key(&mut p, "Tab");
        assert_eq!(p.focus, Some(id(&p, stop)), "Tab to {stop}");
    }
}

#[test]
fn svg_focus_ring_distinguishes_two_shapes_with_one_bounding_box() {
    // Two diagonal triangles sharing the exact bounding box (10, 10, 80, 80)
    // on a plain white canvas so ring pixels along each triangle's distinct
    // perimeter are unambiguous (LLP 1055.000 D17).
    let src = r##"component App
  view
    column width=120 height=120 background-color="#ffffff"
      svg width=100 height=100 viewBox="0 0 100 100" testId="chart"
        path d="M10 10 L90 10 L90 90 Z" fill="#e5e7eb" tabindex=0 testId="tri-a"
        path d="M10 10 L10 90 L90 90 Z" fill="#d1d5db" tabindex=0 testId="tri-b"
"##;
    let mut p = boot(src);
    let baseline = p.frame();

    // Pointer click focus draws no ring (matches `:focus-visible`).
    assert!(p.set_focus_press(Some(id(&p, "tri-a")), 1., true).is_none());
    let click_pixels = p.frame();
    assert_eq!(
        baseline.data(),
        click_pixels.data(),
        "pointer focus on SVG shape should not paint a keyboard focus ring"
    );

    // Keyboard focus (Tab) onto tri-a paints ring along top/right edges (y=10, x=90)
    // and NOT along tri-b's exclusive bottom/left edges (y=90, x=10).
    p.set_focus(None, 2.);
    press_key(&mut p, "Tab");
    assert_eq!(p.focus, Some(id(&p, "tri-a")));
    let pix_a = p.frame();

    press_key(&mut p, "Tab");
    assert_eq!(p.focus, Some(id(&p, "tri-b")));
    let pix_b = p.frame();

    let diff_count = |a: &tiny_skia::Pixmap,
                      b: &tiny_skia::Pixmap,
                      rx: std::ops::Range<u32>,
                      ry: std::ops::Range<u32>| {
        let mut n = 0usize;
        for y in ry {
            for x in rx.clone() {
                if a.pixel(x, y) != b.pixel(x, y) {
                    n += 1;
                }
            }
        }
        n
    };
    // Top edge midpoint (x in 45..65, y in 8..13) belongs ONLY to tri-a.
    let a_top = diff_count(&baseline, &pix_a, 45..65, 8..13);
    let b_top = diff_count(&baseline, &pix_b, 45..65, 8..13);
    // Bottom edge midpoint (x in 35..55, y in 88..93) belongs ONLY to tri-b.
    let a_bot = diff_count(&baseline, &pix_a, 35..55, 88..93);
    let b_bot = diff_count(&baseline, &pix_b, 35..55, 88..93);
    assert!(
        a_top > 20,
        "tri-a focus ring should paint top edge: {a_top}"
    );
    assert_eq!(
        b_top, 0,
        "tri-b focus ring must not paint tri-a's top edge: {b_top}"
    );
    assert!(
        b_bot > 20,
        "tri-b focus ring should paint bottom edge: {b_bot}"
    );
    assert_eq!(
        a_bot, 0,
        "tri-a focus ring must not paint tri-b's bottom edge: {a_bot}"
    );
}

#[test]
fn svg_shapes_publish_per_shape_accessibility_nodes_and_actions() {
    let mut p = boot(APP);
    p.reader_access(1., true);
    let nodes = p.access_told().to_vec();

    let find_node = |test_id: &str| {
        nodes
            .iter()
            .find(|n| n.test_id == test_id)
            .unwrap_or_else(|| panic!("missing access node {test_id} in {nodes:?}"))
    };
    let chart = find_node("chart");
    assert_eq!(chart.role, role::IMAGE);
    assert_eq!(chart.name, "Chart");

    let tri_a = find_node("tri-a");
    let tri_b = find_node("tri-b");
    let dyn_c = find_node("dyn");
    let line = find_node("ln");
    let used = find_node("used");
    let lbl = find_node("lbl");

    // All shapes sit under the named `svg` accessibility container.
    for n in [tri_a, tri_b, dyn_c, line, used, lbl] {
        assert_eq!(n.parent, chart.id, "parent of {}", n.test_id);
        assert!(
            n.rect[2] > 0.0 && n.rect[3] > 0.0,
            "non-empty bounds for {}: {:?}",
            n.test_id,
            n.rect
        );
        assert_ne!(
            n.flags & flag::FOCUSABLE,
            0,
            "focusable flag on {}",
            n.test_id
        );
    }
    // Definitions and hidden shapes do not appear in the accessibility tree.
    assert!(nodes
        .iter()
        .all(|n| n.test_id != "def-circle" && n.test_id != "gone"));

    // Pressable shapes map to AccessKit Button with Click + Focus; focus-only shapes map to Group with Focus;
    // SVG text exposes its text as accessible name.
    assert_eq!(tri_a.role, role::BUTTON);
    assert_ne!(tri_a.flags & flag::CLICK, 0);
    let ak_a = map_node(tri_a, (0., 0.), false, false, false);
    assert_eq!(ak_a.role(), Role::Button);
    assert!(ak_a.supports_action(Action::Click));
    assert!(ak_a.supports_action(Action::Focus));

    assert_eq!(dyn_c.role, role::GROUP);
    assert_eq!(dyn_c.flags & flag::CLICK, 0);
    let ak_dyn = map_node(dyn_c, (0., 0.), false, false, false);
    assert_eq!(ak_dyn.role(), Role::Group);
    assert!(ak_dyn.supports_action(Action::Focus));
    assert!(!ak_dyn.supports_action(Action::Click));

    assert_eq!(lbl.role, role::TEXT);
    assert_eq!(lbl.name, "Slice");

    // Accessibility focus and click actions reach both overlapping-bbox triangles cleanly.
    let (a_id, b_id, u_id) = (tri_a.id, tri_b.id, used.id);
    assert!(p.access_focus_node(b_id, 1.));
    assert_eq!(p.access_focus(), Some(b_id));
    assert_eq!(p.focus, Some(id(&p, "tri-b")));

    assert!(p.access_act(a_id, act::CLICK, 0., 2.));
    assert!(p.access_act(b_id, act::CLICK, 0., 3.));
    assert!(p.access_act(u_id, act::CLICK, 0., 4.));
    assert_eq!(slot(&p, "pressed"), "a b u");
}
