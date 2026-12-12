//! A finger is a finger (LLP 1115.001 D7.4, D7.6): what a shell that names
//! the pointer changes, and that a mouse, which is what the pointer is until
//! one does, is as it was.
use super::*;

fn boot(source: &str) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (400., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.boxes();
    p
}

fn id(p: &Presenter<()>, name: &str) -> ViewId {
    let k = p.host().kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

fn log(p: &Presenter<()>) -> String {
    let k = p.host().kernel();
    let node = k.node_by_key(k.find_by_test_id("log")[0]).unwrap();
    node.props.str(PropId::Text).unwrap_or_default().to_string()
}

/// Down and up at a point: a tap.
fn tap(p: &mut Presenter<()>, x: f32, y: f32, at: f64) {
    p.pointer_down(x, y, at).unwrap();
    p.pointer_up(x, y, at + 1.).unwrap();
}

const PAD: &str = r#"component App
  state seen = ""
  action down(e: PointerEvent)
    seen = `${seen} ${e.pointerType}${e.pointerId}/${e.pressure}`
  action hot(over)
    seen = `${seen} ${over ? "in" : "out"}`
  view
    column width=400 height=400
      box pointerdown=down testId="pad" width=200 height=100
      box hover=hot testId="row" width=200 height=100
      text seen testId="log" height=20
"#;

#[test]
fn a_finger_is_reported_as_a_touch_and_the_pointer_is_a_mouse_until_told() {
    let mut p = boot(PAD);
    tap(&mut p, 20., 20., 1.);
    assert_eq!(log(&p), " mouse1/0.5");
    p.set_pointer_kind(PointerKind::Touch);
    tap(&mut p, 20., 20., 3.);
    p.set_pointer_kind(PointerKind::Pen);
    tap(&mut p, 20., 20., 5.);
    assert_eq!(log(&p), " mouse1/0.5 touch2/0.5 pen3/0.5");
}

#[test]
fn a_finger_hovers_nothing_and_leaves_no_hover_behind() {
    let mut p = boot(PAD);
    // A mouse over the row hovers it, and stays hovering after a click there.
    p.pointer_move(20., 150., 1.).unwrap();
    tap(&mut p, 20., 150., 2.);
    assert_eq!(log(&p), " in");
    p.pointer_move(20., 350., 4.).unwrap();
    assert_eq!(log(&p), " in out");
    // A finger on the row, dragged within it and lifted: never hovered.
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(20., 150., 5.).unwrap();
    p.pointer_move(22., 152., 6.).unwrap();
    p.pointer_up(22., 152., 7.).unwrap();
    assert_eq!(log(&p), " in out");
    assert!(p.hovered.is_empty() && p.hover_point.is_none());
    // Nor does a repaint hover what is under where it lifted.
    let _ = p.frame();
    p.follow_pointer();
    assert_eq!(log(&p), " in out");
    // What a mouse left hovered goes with a finger's touch (by its lift).
    p.set_pointer_kind(PointerKind::Mouse);
    p.pointer_move(20., 150., 8.).unwrap();
    assert_eq!(log(&p), " in out in");
    p.set_pointer_kind(PointerKind::Touch);
    tap(&mut p, 20., 20., 9.);
    assert_eq!(log(&p), " in out in touch2/0.5 out");
    assert!(p.hovered.is_empty());
}

const BUTTONS: &str = r##"component App
  state pressed = 0
  action press
    pressed = pressed + 1
  view
    column width=400 height=300 background-color="white" align-items="flex-start"
      button "Native" appearance="auto" press=press width=120 height=40 accent-color="#ff0000" testId="native"
      button appearance="none" press=press width=120 height=40 accent-color="#ff0000" testId="bare"
        box width="100%" height="100%" background-color="blue"
          text "Bare"
      text `${pressed}` testId="log" height=20
"##;

/// The pixel on the top edge of a button, where its focus ring is drawn.
fn edge(p: &mut Presenter<()>, name: &str) -> [u8; 4] {
    let k = p.host().kernel();
    let f = k.node_by_key(k.find_by_test_id(name)[0]).unwrap().frame;
    let c = p.frame().pixel(f.x as u32 + 60, f.y as u32).unwrap();
    [c.red(), c.green(), c.blue(), c.alpha()]
}

fn middle(p: &Presenter<()>, name: &str) -> (f32, f32) {
    let k = p.host().kernel();
    let f = k.node_by_key(k.find_by_test_id(name)[0]).unwrap().frame;
    (f.x + f.width / 2., f.y + f.height / 2.)
}

const RING: [u8; 4] = [255, 0, 0, 255];

#[test]
fn before_any_key_a_windows_focus_shows_no_ring() {
    let mut p = boot(BUTTONS);
    assert_eq!(
        (p.brush.winui_focus, p.brush.pointer_modality),
        (cfg!(windows), cfg!(windows) || cfg!(target_os = "android"))
    );
    p.brush.winui_focus = true;
    p.brush.pointer_modality = true;
    let native = id(&p, "native");
    assert!(p.set_focus(Some(native), 1.).is_none());
    assert_ne!(
        edge(&mut p, "native"),
        RING,
        "the app's focus, before a key"
    );
    p.key_down("Control", 2.);
    assert_eq!(
        edge(&mut p, "native"),
        RING,
        "a modifier alone is a key to WinUI"
    );
    // To Chrome a modifier alone is none; the next key shows the ring.
    let mut p = boot(BUTTONS);
    (p.brush.winui_focus, p.brush.pointer_modality) = (false, false);
    let (x, y) = middle(&p, "native");
    tap(&mut p, x, y, 1.);
    p.key_down("Control", 2.);
    assert_ne!(edge(&mut p, "native"), RING, "a modifier alone is no key");
    p.key_down("ArrowDown", 3.);
    assert_eq!(edge(&mut p, "native"), RING, "a key shows the ring");
    let bare = id(&p, "bare");
    assert!(p.set_focus(Some(bare), 4.).is_none());
    assert_eq!(edge(&mut p, "bare"), RING, "after a key, Chrome's rule");

    // A chord is keyboard input to WinUI, though not to Chrome.
    for winui in [true, false] {
        let mut p = boot(BUTTONS);
        (p.brush.winui_focus, p.brush.pointer_modality) = (winui, winui);
        let (x, y) = middle(&p, "native");
        tap(&mut p, x, y, 1.);
        p.hold_modifier("ControlLeft", true);
        p.key_down("s", 3.);
        p.hold_modifier("ControlLeft", false);
        let bare = id(&p, "bare");
        assert!(p.set_focus(Some(bare), 4.).is_none());
        let ring = edge(&mut p, "bare") == RING;
        assert_eq!(ring, winui, "after Control+S, winui={winui}");
    }

    // A focus a reload keeps, before any key: a box
    // before it gained a child.
    let reloaded = |inner: &str| {
        format!(
            r##"component App
  view
    column width=400 height=300 background-color="white" align-items="flex-start"
      box{inner}
      button "Native" appearance="auto" width=120 height=40 accent-color="#ff0000" testId="native"
"##
        )
    };
    let mut p = boot(&reloaded(""));
    (p.brush.winui_focus, p.brush.pointer_modality) = (true, true);
    let native = id(&p, "native");
    assert!(p.set_focus(Some(native), 1.).is_none());
    assert_eq!(
        p.reload(&crate::test_plan(&reloaded("\n        text \"x\"")), ())
            .unwrap(),
        ReloadResult::Applied(None)
    );
    p.boxes();
    assert_eq!(
        p.focus,
        Some(id(&p, "native")),
        "the reload keeps the focus"
    );
    assert_eq!(
        p.focus,
        Some(native),
        "the button keeps its id: it matches by source place"
    );
    assert_ne!(
        edge(&mut p, "native"),
        RING,
        "a restored focus, before a key"
    );

    // After a key, a pressed control a reload keeps stays ringless.
    for winui in [true, false] {
        let mut p = boot(&reloaded(""));
        (p.brush.winui_focus, p.brush.pointer_modality) = (winui, winui);
        p.key_down("ArrowDown", 1.);
        let (x, y) = middle(&p, "native");
        tap(&mut p, x, y, 2.);
        assert_eq!(
            p.reload(&crate::test_plan(&reloaded("\n        text \"x\"")), ())
                .unwrap(),
            ReloadResult::Applied(None)
        );
        p.boxes();
        assert_eq!(p.focus, Some(id(&p, "native")));
        assert_ne!(
            edge(&mut p, "native"),
            RING,
            "pressed, then reloaded: winui={winui}"
        );
    }

    // The Menu key a field's edit menu takes is keyboard input too.
    let mut p = boot(
        r##"component App
  state value = ""
  action change(v: string)
    value = v
  view
    column width=400 height=300 background-color="white" align-items="flex-start"
      input value=value change=change width=200 testId="field"
      button "Native" appearance="auto" width=120 height=40 accent-color="#ff0000" testId="native"
"##,
    );
    (p.brush.winui_focus, p.brush.pointer_modality) = (true, true);
    assert!(p.set_focus(Some(id(&p, "field")), 1.).is_none());
    assert!(p.edit_menu_key("ContextMenu", "ContextMenu", false).0);
    assert!(!p.brush.pointer_modality, "the Menu key counts");
}

#[test]
fn a_press_leaves_no_focus_ring_and_a_key_shows_it() {
    for name in ["native", "bare"] {
        let other = if name == "native" { "bare" } else { "native" };
        // A mouse: the pressed button holds the focus without its ring, as
        // Chrome's `:focus-visible` has it, until a key.
        let mut p = boot(BUTTONS);
        let (x, y) = middle(&p, name);
        tap(&mut p, x, y, 1.);
        assert_eq!(p.focus, Some(id(&p, name)));
        assert_ne!(
            edge(&mut p, name),
            RING,
            "{name}: a mouse's press rings nothing"
        );
        p.key_down("ArrowDown", 2.);
        assert_eq!(edge(&mut p, name), RING, "{name}: a key shows the ring");
        // A finger: the focus, and no ring.
        let mut p = boot(BUTTONS);
        p.set_pointer_kind(PointerKind::Touch);
        tap(&mut p, x, y, 1.);
        assert_eq!(log(&p), "1", "{name}: the press went through");
        assert_eq!(p.focus, Some(id(&p, name)), "{name}: still the focus");
        assert_ne!(
            edge(&mut p, name),
            RING,
            "{name}: a finger's press rings nothing"
        );
        // A focus a key moves shows its ring, in touch mode too.
        let next = id(&p, other);
        p.key_down("ArrowDown", 3.);
        assert!(p.set_focus(Some(next), 3.).is_none());
        assert_eq!(edge(&mut p, other), RING, "{other}: a key's focus rings");
        assert_ne!(edge(&mut p, name), RING);
        // And a finger pressing that one takes its ring away.
        let (x, y) = middle(&p, other);
        tap(&mut p, x, y, 4.);
        assert_ne!(edge(&mut p, other), RING, "{other}: pressed by a finger");
    }
}

#[test]
fn a_tap_that_drifts_inside_the_systems_slop_still_presses() {
    let phone = Device {
        night: false,
        font_scale: 1.0,
        orientation: None,
        screen_reader: exact_runner::ScreenReader::Unknown,
        locale: "en-US".into(),
        rtl: false,
        hour24: false,
        reduced_motion: false,
        bold_text: false,
        high_contrast: false,
        touch: true,
        tv: false,
        touch_slop: 8.0,
        dates: String::new(),
        format_locale: String::new(),
    };
    let drift = |p: &mut Presenter<()>, by: f32, at: f64| {
        let (x, y) = middle(p, "bare");
        p.pointer_down(x, y, at).unwrap();
        p.pointer_move(x + by, y, at + 1.).unwrap();
        p.pointer_up(x + by, y, at + 2.).unwrap();
    };
    // A mouse can move within the button and still click it.
    let mut p = boot(BUTTONS);
    drift(&mut p, 6., 1.);
    assert_eq!(log(&p), "1");
    // Direct touch's default slop is 4 points: 6 is no tap.
    let mut p = boot(BUTTONS);
    p.set_pointer_kind(PointerKind::Touch);
    drift(&mut p, 6., 1.);
    assert_eq!(log(&p), "0");
    drift(&mut p, 3., 5.);
    assert_eq!(log(&p), "1");
    // A phone says its own (Android's is 8 dp): 6 points is still a tap.
    let mut p = boot(BUTTONS);
    assert!(p.set_device(&phone).is_none());
    p.set_pointer_kind(PointerKind::Touch);
    drift(&mut p, 6., 1.);
    assert_eq!(log(&p), "1");
    drift(&mut p, 10., 5.);
    assert_eq!(log(&p), "1", "past the slop it is not");
    // A device with no touch screen keeps the shared one, whatever it says.
    let mut p = boot(BUTTONS);
    let desk = Device {
        touch: false,
        ..phone
    };
    assert!(p.set_device(&desk).is_none());
    p.set_pointer_kind(PointerKind::Touch);
    drift(&mut p, 6., 1.);
    assert_eq!(log(&p), "0");
}

/// `pointerdown` and `pointerup` bubble, innermost first (Charlie,
/// 2026-10-15): a box hearing only `pointermove` holds the moves and takes
/// nothing from its ancestor's down and up; the up comes to every node the
/// down passed, wherever the pointer lifts.
#[test]
fn the_down_and_the_up_bubble_and_the_innermost_holds_the_moves() {
    const NESTED: &str = r#"component App
  state seen = ""
  action at(what: string)
    seen = `${seen} ${what}`
  action moved(e: PointerEvent)
    seen = `${seen} m:mid`
  view
    column width=400 height=400 pointerdown=at("d:outer") pointerup=at("u:outer")
      box pointermove=moved width=300 height=200
        box pointerdown=at("d:inner") pointerup=at("u:inner") width=100 height=100
      text seen testId="log" height=20
"#;
    let mut p = boot(NESTED);
    p.pointer_down(20., 20., 1.).unwrap();
    p.pointer_move(250., 150., 2.).unwrap();
    p.pointer_up(390., 390., 3.).unwrap();
    assert_eq!(log(&p), " d:inner d:outer u:inner u:outer");
    p.pointer_down(200., 150., 4.).unwrap();
    p.pointer_move(210., 150., 5.).unwrap();
    p.pointer_up(390., 390., 6.).unwrap();
    assert_eq!(
        log(&p),
        " d:inner d:outer u:inner u:outer d:outer m:mid u:outer"
    );
}

/// `stopPropagation()` ends one dispatch and nothing else (decided under
/// Charlie's delegation, 2026-10-15): a down stopped in the middle never
/// reaches the root, yet its up does and the pad keeps the moves; a stopped
/// wheel never reaches the root and still scrolls.
#[test]
fn a_stop_ends_one_dispatch_and_neither_the_up_nor_the_scroll() {
    const STOPS: &str = r#"component App
  state seen = ""
  action at(what: string)
    seen = `${seen} ${what}`
  action stop(what: string)
    seen = `${seen} ${what}`
    stopPropagation()
  action moved(e: PointerEvent)
    seen = `${seen} m:pad`
  view
    column width=400 height=400 pointerdown=at("d:root") pointerup=at("u:root") wheel=at("w:root")
      column pointerdown=stop("d:mid") wheel=stop("w:mid") width=300 height=200
        box pointermove=moved pointerup=at("u:pad") width=100 height=100
      scroll testId="list" height=100 wheel=stop("w:list")
        box height=400
      text seen testId="log" height=20
"#;
    let mut p = boot(STOPS);
    p.pointer_down(20., 20., 1.).unwrap();
    p.pointer_move(250., 150., 2.).unwrap();
    p.pointer_up(390., 390., 3.).unwrap();
    assert_eq!(log(&p), " d:mid m:pad u:pad u:root");
    p.wheel_at(20., 20., 0., 30.);
    let list = id(&p, "list");
    p.wheel_at(20., 250., 0., 40.);
    assert_eq!(log(&p), " d:mid m:pad u:pad u:root w:mid w:list");
    assert!(p.scroll_of(list).1 > 0., "a stopped wheel still scrolls");
}

/// A down handler that removes the pressed node and stops the down: the
/// contact is cancelled once the walk ends, so the ancestors hear no down
/// and then the cancel, never an up before a down.
#[test]
fn a_handler_that_removes_the_pressed_node_ends_the_walk_before_the_cancel() {
    const GONE: &str = r#"component App
  state seen = ""
  state shown = true
  action at(what: string)
    seen = `${seen} ${what}`
  action gone
    seen = `${seen} d:inner`
    shown = false
    stopPropagation()
  view
    column width=400 height=400 pointerdown=at("d:outer") pointercancel=at("c:outer")
      column pointerdown=at("d:mid") pointercancel=at("c:mid") width=300 height=200
        if shown
          box pointerdown=gone pointercancel=at("c:inner") width=100 height=100
      text seen testId="log" height=20
"#;
    let mut p = boot(GONE);
    p.pointer_down(20., 20., 1.).unwrap();
    p.pointer_up(20., 20., 2.).unwrap();
    assert_eq!(log(&p), " d:inner c:mid c:outer");
}

const PRESS_FOCUS: &str = r#"component App
  state pressed = 0
  state panned = 0
  action press
    pressed = pressed + 1
  action pan(dx: number, dy: number)
    panned = panned + dx
  view
    column width=400 height=400
      box testId="plain" press=press width=300 height=50
      box testId="pan" press=press pan=pan touch-action="none" width=300 height=50
      box pan=pan touch-action="none" width=300 height=100
        button "Nested" testId="nested" press=press width=300 height=50
        input testId="field" width=300 height=50
      button "Scale" testId="scale" press=press -exact-press-scale=0.9 width=300 height=50
      text `${pressed} ${panned}` testId="log" height=20
"#;

#[test]
fn pointerdown_defaults_decide_focus_for_mouse_taps_and_held_contacts() {
    for held in [false, true] {
        let mut p = boot(PRESS_FOCUS);
        for (name, focused) in [
            ("plain", "plain"),
            ("pan", "plain"),
            ("nested", "nested"),
            ("field", "field"),
        ] {
            let (x, y) = middle(&p, name);
            if held {
                let before = p.focus;
                p.pointer_down(x, y, 0.).unwrap();
                let after_down = if matches!(name, "plain" | "field") {
                    Some(id(&p, name))
                } else {
                    before
                };
                assert_eq!(
                    p.focus, after_down,
                    "{name}: ordinary mouse focus is decided on down"
                );
                p.pointer_up(x, y, 0.).unwrap();
            } else {
                p.press_at(x, y, 0.);
            }
            assert_eq!(p.focus, Some(id(&p, focused)), "{name}: held={held}");
        }
        assert_eq!(log(&p), "3 0", "preventing focus still allows the press");
    }
}

#[test]
fn a_finger_tap_focuses_a_press_scale_button_only_at_its_lift() {
    let mut p = boot(PRESS_FOCUS);
    p.set_pointer_kind(PointerKind::Touch);
    let (x, y) = middle(&p, "scale");
    p.pointer_down(x, y, 0.).unwrap();
    assert_eq!(p.focus, None);
    p.pointer_up(x, y, 1.).unwrap();
    assert_eq!(p.focus, Some(id(&p, "scale")));
    assert_eq!(p.brush.ringless, p.focus);
    assert_eq!(log(&p), "1 0");
    let (x, y) = middle(&p, "pan");
    tap(&mut p, x, y, 2.);
    assert_eq!(
        p.focus,
        Some(id(&p, "scale")),
        "the pan's tap retains focus"
    );
    assert_eq!(log(&p), "2 0");
}

#[test]
fn a_finger_can_drift_five_pixels_inside_a_press_scale_button() {
    let mut p = boot(PRESS_FOCUS);
    p.set_pointer_kind(PointerKind::Touch);
    let (x, y) = middle(&p, "scale");
    p.pointer_down(x, y, 0.).unwrap();
    p.pointer_move(x + 5., y, 1.).unwrap();
    assert_eq!(p.focus, None);
    p.pointer_up(x + 5., y, 2.).unwrap();
    assert_eq!(p.focus, Some(id(&p, "scale")));
    assert_eq!(log(&p), "1 0");
    p.set_focus(None, 3.);
    p.pointer_down(x, y, 4.).unwrap();
    p.pointer_move(x + 200., y, 5.).unwrap();
    p.pointer_up(x + 200., y, 6.).unwrap();
    assert_eq!(
        p.focus, None,
        "lifting outside the button does not focus it"
    );
    assert_eq!(log(&p), "1 0", "nor does it press");
}

#[test]
fn a_pan_does_not_focus_its_inner_button_even_with_the_default_mouse_kind() {
    for kind in [PointerKind::Mouse, PointerKind::Touch] {
        let mut p = boot(PRESS_FOCUS);
        p.set_pointer_kind(kind);
        let (x, y) = middle(&p, "nested");
        p.pointer_down(x, y, 0.).unwrap();
        assert_eq!(p.focus, None, "{kind:?}: down");
        p.pointer_move(x + 100., y, 1.).unwrap();
        p.pointer_up(x + 100., y, 2.).unwrap();
        assert_eq!(p.focus, None, "{kind:?}: pan");
        assert_eq!(log(&p), "0 100");
    }
}

#[test]
fn agent_contacts_use_the_mouse_flag_for_focus_timing() {
    for mouse in [false, true] {
        let mut p = boot(PRESS_FOCUS);
        let scale = id(&p, "scale");
        let down = crate::agent::handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{scale},"mouse":{mouse}}}"#),
        );
        assert!(!down.contains("error"), "{down}");
        assert_eq!(p.focus, mouse.then_some(scale));
        let up = crate::agent::handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"up","mouse":{mouse}}}"#),
        );
        assert!(!up.contains("error"), "{up}");
        assert_eq!(p.focus, Some(scale));
        assert_eq!(p.brush.ringless, Some(scale));
        assert_eq!(log(&p), "1 0");
    }
}

#[test]
fn retained_focus_and_context_panel_buttons_leave_the_editor_focused() {
    let mut p = boot(
        r#"component App
  state count = 0
  action press
    count = count + 1
  view
    column width=400 height=400
      input testId="editor" width=300 height=40
      column retainFocus=true width=300 height=80
        button "Keep" testId="keep" press=press -exact-press-scale=0.9 width=300 height=40
        input testId="inner" width=300 height=40
      box position="absolute" top=140 width=300 height=120
        box contextTarget="editor" width=300 height=40
        button "Context" testId="context" press=press width=300 height=40
      box position="absolute" top=270 width=300 height=40 press=press -exact-press-scale=0.9
        box testId="kept-child" retainFocus=true width=300 height=40
      text `${count}` testId="log" height=20
"#,
    );
    let editor = id(&p, "editor");
    p.set_focus(Some(editor), 0.);
    for name in ["keep", "context", "kept-child"] {
        let (x, y) = middle(&p, name);
        let at = p.host.now();
        p.press_at(x, y, at);
        assert_eq!(p.focus, Some(editor), "{name}");
        p.set_pointer_kind(PointerKind::Touch);
        tap(&mut p, x, y, at);
        assert_eq!(p.focus, Some(editor), "{name}: held finger");
    }
    assert_eq!(log(&p), "6");
    let (x, y) = middle(&p, "inner");
    p.press_at(x, y, 2.);
    assert_eq!(
        p.focus,
        Some(id(&p, "inner")),
        "retainFocus leaves fields editable"
    );
}

#[test]
fn drag_bindings_prevent_focus_but_their_inner_buttons_and_a_swipe_do_not() {
    let mut p = boot(
        r#"component App
  state count = 0
  action press
    count = count + 1
  action height(h: number, v: number)
    count = count
  action geometry(w: number, h: number, pw: number, ph: number)
    count = count
  action transform(x: number, y: number, s: number, vx: number, vy: number, vs: number)
    count = count
  view
    column width=400 height=400
      box id="panel" width=300 height=100 box-sizing="border-box"
        box heightDragFor="panel" heightrelease=height press=press testId="height" width=300 height=50
        box heightDragFor="panel" heightrelease=height width=300 height=50
          button "Inner height" press=press testId="height-button" width=300 height=50
      box width=300 height=150 overflow="hidden" box-sizing="border-box"
        box id="photo" width="100%" height="100%" box-sizing="border-box" translate="0px 0px" scale=1
          box transformDragFor="photo" transformgeometry=geometry transformrelease=transform press=press testId="transform" width=300 height=50
          box transformDragFor="photo" transformgeometry=geometry transformrelease=transform width=300 height=50
            button "Inner transform" press=press testId="transform-button" width=300 height=50
      box swipe=press swipe-follow="right" touch-action="pan-y" press=press testId="swipe" width=300 height=50
      text `${count}` testId="log" height=20
"#,
    );
    for name in [
        "height",
        "transform",
        "height-button",
        "transform-button",
        "swipe",
    ] {
        p.set_focus(None, 0.);
        let target = id(&p, name);
        let (x, y) = middle(&p, name);
        let prevented = matches!(name, "height" | "transform");
        p.pointer_down(x, y, 0.).unwrap();
        let ordinary_button = matches!(name, "height-button" | "transform-button");
        assert_eq!(p.focus, ordinary_button.then_some(target), "{name}: down");
        p.pointer_up(x, y, 0.).unwrap();
        assert_eq!(p.focus, (!prevented).then_some(target), "{name}: up");
    }
    assert_eq!(log(&p), "5");
}

#[test]
fn a_focus_handler_moving_a_sibling_under_the_pointer_does_not_press_it() {
    let source = r#"component App
  state height = 80
  state seen = ""
  action collapse
    height = 0
  action press(name: string)
    seen = `${seen}${name}`
  view
    column width=400 height=400
      button testId="a" focus=collapse press=press("A") height=height width=300 SCALE
      button testId="b" press=press("B") height=80 width=300
      text seen testId="log" height=20
"#;
    for scale in ["", "-exact-press-scale=0.9"] {
        for held in [None, Some(PointerKind::Mouse), Some(PointerKind::Touch)] {
            let mut p = boot(&source.replace("SCALE", scale));
            let a = id(&p, "a");
            let (x, y) = middle(&p, "a");
            if let Some(kind) = held {
                p.set_pointer_kind(kind);
                tap(&mut p, x, y, 0.);
            } else {
                p.press_at(x, y, 0.);
            }
            assert_eq!(p.focus, Some(a), "{held:?}, {scale}");
            // Chrome focuses on down, so a mouse releases over B and clicks
            // the common parent, which has no press handler here.
            let pressed = if held == Some(PointerKind::Mouse) {
                ""
            } else {
                "A"
            };
            assert_eq!(log(&p), pressed, "{held:?}, {scale}");
            assert_eq!(p.hit(x, y), Some(id(&p, "b")), "B moved under the pointer");
        }
    }
}

#[test]
fn choosing_a_select_item_does_not_focus_or_press_the_button_under_it() {
    let mut p = boot(
        r#"component App
  state choice = "a"
  state seen = ""
  action choose(value: string)
    choice = value
  action focused
    seen = `${seen}focus`
  action pressed
    seen = `${seen}press`
  view
    column width=400 height=400
      select value=choice change=choose testId="select" tabindex=0 width=300 height=40
        option "First" value="a"
        option "Second" value="b"
      button focus=focused press=pressed testId="under" width=300 height=200
      text `${choice}:${seen}` testId="log" height=20
"#,
    );
    let (x, y) = middle(&p, "select");
    p.press_at(x, y, 0.);
    let select = id(&p, "select");
    assert_eq!(p.focus, Some(select));
    let menu = p.menu_paint().unwrap();
    let (x, y) = (
        menu.rect.0 + menu.rect.2 / 2.,
        menu.rect.1 + crate::paint::control::MENU_PAD + menu.row * 1.5,
    );
    assert_eq!(p.hit(x, y), Some(id(&p, "under")));
    p.pointer_down(x, y, 1.).unwrap();
    assert_eq!(p.focus, Some(select));
    assert_eq!(log(&p), "a:");
    p.pointer_up(x, y, 2.).unwrap();
    assert_eq!(p.focus, Some(select));
    assert_eq!(log(&p), "b:");
    assert!(p.menu_paint().is_none());
}

#[test]
fn direct_controls_keep_their_own_activation_through_press_feedback() {
    let mut actual = Vec::new();
    let mut expected = Vec::new();
    for pointer in [PointerKind::Touch, PointerKind::Pen] {
        for kind in ["range", "radio", "checkbox"] {
            for own in [false, true] {
                for feedback in ["", "-exact-press-opacity=0.5"] {
                    let value_type = match kind {
                        "range" => "number",
                        "checkbox" => "bool",
                        _ => "string",
                    };
                    let handler = if own { "press=pressed" } else { "" };
                    let mut p = boot(&format!(
                        r#"component App
  state seen = ""
  action pressed
    seen = `${{seen}}press `
  action changed(v: {value_type})
    seen = `${{seen}}change `
  view
    column width=400 height=400
      box press=pressed width=300 height=80 {feedback}
        input type="{kind}" testId="control" width=200 height=40 {handler} {feedback} change=changed
      text seen testId="log"
"#
                    ));
                    p.set_pointer_kind(pointer);
                    let (x, y) = middle(&p, "control");
                    p.pointer_down(x, y, 0.).unwrap();
                    let down = p.focus;
                    p.pointer_up(x, y, 1.).unwrap();
                    actual.push((pointer, kind, own, feedback, down, log(&p)));
                    let heard = match (own, kind, feedback.is_empty()) {
                        (true, "range", _) => "change press ",
                        (true, _, _) => "press change ",
                        (false, _, true) => "change ",
                        // The styled ancestor owns this activation.
                        (false, _, false) => "press ",
                    };
                    expected.push((pointer, kind, own, feedback, None, heard.to_string()));
                }
            }
        }
    }
    assert_eq!(actual, expected);
}

#[test]
fn a_computed_feedback_target_does_not_take_over_native_activation() {
    for pointer in [PointerKind::Touch, PointerKind::Pen] {
        for (drift, clear) in [(6., false), (0., false), (0., true)] {
            let mut p = boot(
                r##"component App
  state painted = false
  state checked = false
  state seen = ""
  action paint
    painted = !painted
  action pressed
    seen = `${seen}press `
  action changed(value: bool)
    checked = value
    seen = `${seen}change `
  view
    column width=400 height=400
      box press=pressed width=300 height=80 testId="feedback"
        :active
          opacity=(painted ? 0.5 : none)
        input type="checkbox" checked=checked change=changed testId="control" width=200 height=40
      button "Paint" press=paint testId="paint"
      text `${checked}:${seen}` testId="log"
"##,
            );
            p.set_pointer_kind(pointer);
            let (x, y) = middle(&p, "control");
            p.pointer_down(x, y, 0.).unwrap();
            p.pointer_move(x + drift, y, 1.).unwrap();
            p.clock(120.);
            let paint = id(&p, "paint");
            assert_eq!(p.host.dispatch_at(paint, Event::Press, 120.), None);
            assert_eq!(p.after_commit(), None);
            if clear {
                assert_eq!(p.host.dispatch_at(paint, Event::Press, 120.), None);
                assert_eq!(p.after_commit(), None);
            }
            p.clock(240.);
            assert_eq!(
                p.host.presented(id(&p, "feedback")).opacity,
                if drift == 0. && !clear { 0.5 } else { 1. },
                "{pointer:?}, drift={drift}, clear={clear}"
            );
            p.pointer_up(x + drift, y, 241.).unwrap();
            assert_eq!(
                log(&p),
                if drift == 0. {
                    "true:change "
                } else {
                    "false:"
                },
                "{pointer:?}, drift={drift}, clear={clear}"
            );
        }
    }
}

#[test]
fn a_pressed_field_keeps_its_ring_and_a_pressed_button_passes_no_ring_to_script_focus() {
    let source = r##"component App
  action next
    focus("other")
  view
    column width=400 height=300
      input testId="field" width=200 height=30
      button "Next" press=next width=120 height=40 testId="next"
      button "Other" id="other" width=120 height=40 testId="other"
"##;
    for kind in [PointerKind::Mouse, PointerKind::Touch] {
        let mut p = boot(source);
        p.set_pointer_kind(kind);
        let (x, y) = middle(&p, "field");
        tap(&mut p, x, y, 1.);
        assert_eq!(p.focus, Some(id(&p, "field")), "{kind:?}");
        assert_eq!(
            p.brush.ringless, None,
            "{kind:?}: a field stays focus-visible"
        );
        // A press whose action moves the focus: the button it leaves showed
        // no ring, so neither does the one it reaches.
        let (x, y) = middle(&p, "next");
        tap(&mut p, x, y, 2.);
        p.run_commands(<()>::default);
        let other = id(&p, "other");
        assert_eq!(p.focus, Some(other), "{kind:?}");
        assert_eq!(p.brush.ringless, Some(other), "{kind:?}");
        // Shift alone is keyboard input, as Chrome counts it.
        p.key_down("Shift", 3.);
        assert_eq!(p.brush.ringless, None, "{kind:?}: Shift shows the ring");
    }
}

#[test]
fn androids_touch_mode_shows_no_ring_until_a_key_and_a_touch_ends_it() {
    let source = r##"component App
  view
    column width=400 height=300
      input testId="field" width=200 height=30
      button "Native" accent-color="#ff0000" width=120 height=40 testId="native"
      button "Other" accent-color="#ff0000" width=120 height=40 testId="other"
"##;
    let mut p = boot(source);
    (p.brush.touch_mode, p.brush.pointer_modality) = (true, true);
    p.set_pointer_kind(PointerKind::Touch);
    let (x, y) = middle(&p, "field");
    tap(&mut p, x, y, 1.);
    assert_eq!(p.brush.ringless, Some(id(&p, "field")), "nor does a field");
    // A route popped back restores the row's focus from a field's: by
    // Chrome's rule it would show a ring, but no key has been pressed.
    let native = id(&p, "native");
    assert!(p.set_focus(Some(native), 2.).is_none());
    assert_ne!(edge(&mut p, "native"), RING, "touch mode, after a field");
    p.key_down("ArrowDown", 3.);
    assert_eq!(edge(&mut p, "native"), RING, "a key leaves touch mode");
    // A touch anywhere goes back to it, and takes the ring off with it.
    tap(&mut p, 390., 290., 4.);
    assert!(p.brush.pointer_modality);
    let other = id(&p, "other");
    assert!(p.set_focus(Some(other), 5.).is_none());
    assert_ne!(edge(&mut p, "other"), RING, "a touch re-enters touch mode");
}

#[test]
fn a_tapped_field_shows_no_ring_in_androids_touch_mode_while_typed_at() {
    let source = r##"component App
  view
    column width=400 height=300
      input testId="field" appearance="none" accent-color="#ff0000" width=200 height=30
"##;
    let mut p = boot(source);
    (p.brush.touch_mode, p.brush.pointer_modality) = (true, true);
    p.set_pointer_kind(PointerKind::Touch);
    let (x, y) = middle(&p, "field");
    tap(&mut p, x, y, 1.);
    assert_eq!(p.focus, Some(id(&p, "field")));
    assert_ne!(edge(&mut p, "field"), RING);
    p.key_down("a", 3.);
    p.key_down("Backspace", 4.);
    assert_ne!(edge(&mut p, "field"), RING, "nor once typed at");
    assert!(p.brush.pointer_modality, "typing keeps touch mode");
    p.key_down("ArrowLeft", 5.);
    assert_eq!(edge(&mut p, "field"), RING, "a key that types nothing");
}

#[test]
fn script_focus_remembers_pointer_input_on_empty_space_and_fields() {
    let source = r##"component App
  view
    column width=400 height=300
      input testId="field" width=200 height=30
      button "Native" width=120 height=40 testId="native"
      button "Other" width=120 height=40 testId="other"
"##;
    let mut actual = Vec::new();
    for (winui, android) in [(false, false), (true, false), (false, true)] {
        for target in ["empty", "miss", "field"] {
            let mut p = boot(source);
            p.brush.winui_focus = winui;
            p.brush.touch_mode = android;
            p.set_pointer_kind(if android {
                PointerKind::Touch
            } else {
                PointerKind::Mouse
            });
            let (x, y) = middle(&p, "native");
            tap(&mut p, x, y, 0.);
            p.key_down("Shift", 0.);
            assert!(p.set_focus(Some(id(&p, "native")), 0.).is_none());
            let (x, y) = match target {
                "empty" => (390., 290.),
                "miss" => {
                    assert_eq!(p.hit(390., 390.), None);
                    (390., 390.)
                }
                _ => middle(&p, target),
            };
            tap(&mut p, x, y, 1.);
            if target == "field" {
                let unringed = android.then(|| id(&p, "field"));
                assert_eq!(
                    p.brush.ringless, unringed,
                    "outside touch mode, focus-visible"
                );
            } else {
                assert_eq!(p.focus, None, "{target}: a background press blurs");
            }
            let other = id(&p, "other");
            assert!(p.set_focus(Some(other), 3.).is_none());
            actual.push((winui, android, target, p.brush.ringless == Some(other)));
        }
    }
    assert!(actual.iter().all(|case| case.3), "{actual:?}");
}

#[test]
fn windows_pointer_movement_changes_script_focus_without_hiding_the_current_ring() {
    for winui in [false, true] {
        let mut p = boot(BUTTONS);
        p.brush.winui_focus = winui;
        p.key_down("Shift", 0.);
        let native = id(&p, "native");
        assert!(p.set_focus(Some(native), 0.).is_none());
        p.pointer_move(390., 290., 1.).unwrap();
        assert_eq!(edge(&mut p, "native"), RING);
        let bare = id(&p, "bare");
        assert!(p.set_focus(Some(bare), 2.).is_none());
        assert_eq!(edge(&mut p, "bare") == RING, !winui, "winui={winui}");
    }
}

#[test]
fn an_unchanged_mouse_focus_carries_its_ring_by_the_platforms_script_focus_policy() {
    for winui in [false, true] {
        let mut p = boot(BUTTONS);
        p.brush.winui_focus = winui;
        let (x, y) = middle(&p, "native");
        tap(&mut p, x, y, 0.);
        p.key_down("Shift", 1.);
        tap(&mut p, x, y, 2.);
        assert_eq!(edge(&mut p, "native"), RING);
        assert!(p.set_focus(Some(id(&p, "bare")), 4.).is_none());
        assert_eq!(edge(&mut p, "bare") == RING, !winui, "winui={winui}");
    }
}

#[test]
fn reloading_an_unchanged_mouse_focus_uses_the_platforms_ring_policy() {
    let source = BUTTONS.replace(
        "      button \"Native\"",
        "      box\n      button \"Native\"",
    );
    for winui in [false, true] {
        let mut p = boot(&source);
        p.brush.winui_focus = winui;
        let (x, y) = middle(&p, "native");
        tap(&mut p, x, y, 0.);
        p.key_down("Shift", 1.);
        tap(&mut p, x, y, 2.);
        let old = id(&p, "native");
        let changed = source.replace("      box\n", "      box\n        input\n");
        assert_eq!(
            p.reload(&crate::test_plan(&changed), ()).unwrap(),
            ReloadResult::Applied(None)
        );
        // The button matches by source place, so the focus keeps its node.
        assert_eq!(p.focus, Some(old));
        assert_eq!(id(&p, "native"), old);
        assert_eq!(edge(&mut p, "native") == RING, !winui, "winui={winui}");
    }
}

#[test]
fn a_mouse_focus_a_reload_restores_under_a_new_id_stays_ringless() {
    // Without its handler the button no longer matches its old node, so the
    // replacement makes it afresh, and the focus follows it by its place.
    let mut p = boot(BUTTONS);
    let (x, y) = middle(&p, "native");
    tap(&mut p, x, y, 0.);
    let old = id(&p, "native");
    assert_eq!(p.focus, Some(old));
    assert_ne!(edge(&mut p, "native"), RING, "a mouse focus");
    let changed = BUTTONS.replacen(" press=press width=120", " width=120", 1);
    assert_eq!(
        p.reload(&crate::test_plan(&changed), ()).unwrap(),
        ReloadResult::Applied(None)
    );
    let new = id(&p, "native");
    assert_ne!(new, old, "a new node");
    assert_eq!(p.focus, Some(new));
    assert_ne!(edge(&mut p, "native"), RING, "the restored mouse focus");
}

#[test]
fn multi_touch_tracks_siblings_same_node_independent_lifts_and_scroll_cancel() {
    let source = r#"component App
  state seen = ""
  state pressed = 0
  action note(tag: string, e: PointerEvent)
    seen = `${seen} ${tag}:${e.pointerType}${e.pointerId}`
  action tap
    pressed = pressed + 1
  view
    column width=400 height=400
      row width=400 height=100
        box pointerdown=note("a-d") pointermove=note("a-m") pointerup=note("a-u") pointercancel=note("a-c") press=tap testId="a" width=150 height=100
        box pointerdown=note("b-d") pointermove=note("b-m") pointerup=note("b-u") pointercancel=note("b-c") testId="b" width=150 height=100
      text `${seen}|${pressed}` testId="log" height=20
"#;
    let mut p = boot(source);
    p.set_pointer_kind(PointerKind::Touch);
    // Finger 1 lands on A (primary touch -> pointerId 2); Finger 2 lands on B (secondary -> pointerId 3).
    p.pointer_down(50., 50., 1.).unwrap();
    assert!(super::finger(
        &mut p,
        1,
        0,
        200.,
        50.,
        PointerKind::Touch,
        2.
    ));
    // Finger 2 moves independently; Finger 1 lifts (firing a-u and press=1) while Finger 2 stays down.
    assert!(super::finger(
        &mut p,
        1,
        2,
        220.,
        55.,
        PointerKind::Touch,
        3.
    ));
    p.pointer_up(50., 50., 4.).unwrap();
    // Finger 2 keeps moving and lifts cleanly after Finger 1 lifted.
    assert!(super::finger(
        &mut p,
        1,
        2,
        230.,
        60.,
        PointerKind::Touch,
        5.
    ));
    assert!(super::finger(
        &mut p,
        1,
        1,
        230.,
        60.,
        PointerKind::Touch,
        6.
    ));
    assert_eq!(
        log(&p),
        " a-d:touch2 b-d:touch3 b-m:touch3 a-u:touch2 b-m:touch3 b-u:touch3|1"
    );

    // Two simultaneous touches on the SAME node get distinct monotonic IDs (4 and 5) and scroll cancel cancels both.
    let mut p = boot(source);
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(50., 50., 1.).unwrap();
    assert!(super::finger(
        &mut p,
        1,
        0,
        80.,
        50.,
        PointerKind::Touch,
        2.
    ));
    p.pointer_cancel(3.).unwrap();
    assert_eq!(log(&p), " a-d:touch2 a-d:touch3 a-c:touch3 a-c:touch2|0");
}

fn slot_number(p: &Presenter<()>, slot: &str) -> f64 {
    match p.host().runner().slot(slot) {
        Some(exact_plan::Value::Number(n)) => *n,
        other => panic!("expected number in {slot}, got {other:?}"),
    }
}

#[test]
fn reader_fast_flick_crossing_on_lift_fires_pan_and_panrelease_without_press() {
    let source = r#"
component App
  state moved = 0
  state released = 0
  state vx = 0
  state presses = 0
  action onPan(dx: number, dy: number)
    let _ = dy
    moved = moved + dx
  action onRelease(velX: number, velY: number)
    let _ = velY
    released = released + 1
    vx = velX
  action onPress
    presses = presses + 1
  view
    column width=300 height=300 pan=onPan panrelease=onRelease touch-action="pan-y"
      button testId="btn" width=200 height=150 press=onPress
        text "Tap"
      button testId="disabled" disabled=true width=200 height=150 press=onPress
        text "Disabled"
"#;
    let mut p = boot(source);
    p.set_pointer_kind(PointerKind::Touch);
    p.reader_touch_with_crossing(0, (40., 60.), "touch", (100., 100.), None)
        .unwrap();
    p.reader_touch_with_crossing(1, (120., 62.), "touch", (125., 125.), Some(1))
        .unwrap();
    assert!(slot_number(&p, "moved") > 0.);
    assert_eq!(slot_number(&p, "released"), 1.);
    assert!(slot_number(&p, "vx") > 500.);
    assert_eq!(slot_number(&p, "presses"), 0.);

    let mut disabled = boot(source);
    disabled.set_pointer_kind(PointerKind::Touch);
    disabled
        .reader_touch_with_crossing(0, (40., 200.), "touch", (100., 100.), None)
        .unwrap();
    disabled
        .reader_touch_with_crossing(1, (120., 202.), "touch", (125., 125.), Some(1))
        .unwrap();
    assert!(slot_number(&disabled, "moved") > 0.);
    assert_eq!(slot_number(&disabled, "released"), 1.);
    assert_eq!(slot_number(&disabled, "presses"), 0.);

    let mut tap = boot(source);
    tap.set_pointer_kind(PointerKind::Touch);
    tap.reader_touch_with_crossing(0, (40., 60.), "touch", (100., 100.), None)
        .unwrap();
    tap.reader_touch_with_crossing(1, (42., 60.), "touch", (120., 120.), Some(0))
        .unwrap();
    assert_eq!(slot_number(&tap, "moved"), 0.);
    assert_eq!(slot_number(&tap, "released"), 0.);
    assert_eq!(slot_number(&tap, "presses"), 1.);
}

#[test]
fn reader_disarm_lift_crossing_blocks_pan_and_press_directly_and_from_history() {
    let source = r#"
component App
  state movedX = 0
  state movedY = 0
  state released = 0
  state presses = 0
  action onPan(dx: number, dy: number)
    movedX = movedX + dx
    movedY = movedY + dy
  action onRelease(velX: number, velY: number)
    let _ = velX + velY
    released = released + 1
  action onPress
    presses = presses + 1
  view
    column width=300 height=300 pan=onPan panrelease=onRelease touch-action="pan-y"
      scroll width=300 height=300 overflow-x="hidden"
        column width=300 height=900
          button testId="btn" width=200 height=200 press=onPress
            text "Tap"
"#;
    // Direct scroller-owned lift crossing (DISARM = 64) disarms plain press and starts no pan.
    let mut direct = boot(source);
    direct.set_pointer_kind(PointerKind::Touch);
    direct
        .reader_touch_with_crossing(0, (100., 150.), "touch", (100., 100.), None)
        .unwrap();
    direct
        .reader_touch_with_crossing(1, (102., 60.), "touch", (125., 125.), Some(64))
        .unwrap();
    assert_eq!(slot_number(&direct, "movedX"), 0.);
    assert_eq!(slot_number(&direct, "movedY"), 0.);
    assert_eq!(slot_number(&direct, "released"), 0.);
    assert_eq!(slot_number(&direct, "presses"), 0.);

    // Batched lift whose historical sample carried DISARM (action=2, 64) before UP (action=1, 0).
    let mut batched = boot(source);
    batched.set_pointer_kind(PointerKind::Touch);
    batched
        .reader_touch_with_crossing(0, (100., 150.), "touch", (100., 100.), None)
        .unwrap();
    batched
        .reader_touch_with_crossing(2, (101., 90.), "touch", (112., 112.), Some(64))
        .unwrap();
    batched
        .reader_touch_with_crossing(1, (102., 60.), "touch", (125., 125.), Some(0))
        .unwrap();
    assert_eq!(slot_number(&batched, "movedX"), 0.);
    assert_eq!(slot_number(&batched, "movedY"), 0.);
    assert_eq!(slot_number(&batched, "released"), 0.);
    assert_eq!(slot_number(&batched, "presses"), 0.);

    // Plain press under touch-action="none" whose crossing landed in lift history must stay disarmed.
    let plain_source = r#"
component App
  state presses = 0
  action onPress
    presses = presses + 1
  view
    box width=300 height=200 press=onPress touch-action="none"
      text "Press"
"#;
    let mut plain = boot(plain_source);
    plain.set_pointer_kind(PointerKind::Touch);
    plain
        .reader_touch_with_crossing(0, (40., 100.), "touch", (100., 100.), None)
        .unwrap();
    plain
        .reader_touch_with_crossing(2, (120., 100.), "touch", (112., 112.), Some(1))
        .unwrap();
    plain
        .reader_touch_with_crossing(1, (160., 100.), "touch", (125., 125.), Some(0))
        .unwrap();
    assert_eq!(slot_number(&plain, "presses"), 0.);

    // Styled press_activates button inside a vertical scroller must also stay disarmed on DISARM.
    let styled_source = r#"
component App
  state presses = 0
  action onPress
    presses = presses + 1
  view
    scroll width=300 height=300 overflow-x="hidden"
      column width=300 height=900
        button width=200 height=200 -exact-press-opacity=0.5 press=onPress
          text "Styled"
"#;
    let mut styled = boot(styled_source);
    styled.set_pointer_kind(PointerKind::Touch);
    styled
        .reader_touch_with_crossing(0, (100., 150.), "touch", (100., 100.), None)
        .unwrap();
    styled
        .reader_touch_with_crossing(1, (102., 90.), "touch", (125., 125.), Some(64))
        .unwrap();
    assert_eq!(slot_number(&styled, "presses"), 0.);

    // An active pan started on an unowned MOVE must still receive its final delta and panrelease on DISARM lift.
    let mut active = boot(source);
    active.set_pointer_kind(PointerKind::Touch);
    active
        .reader_touch_with_crossing(0, (40., 150.), "touch", (100., 100.), None)
        .unwrap();
    active
        .reader_touch_with_crossing(2, (100., 150.), "touch", (112., 112.), Some(32))
        .unwrap();
    active
        .reader_touch_with_crossing(1, (140., 90.), "touch", (125., 125.), Some(64))
        .unwrap();
    assert_eq!(slot_number(&active, "movedX"), 100.);
    assert_eq!(slot_number(&active, "movedY"), -60.);
    assert_eq!(slot_number(&active, "released"), 1.);
    assert_eq!(slot_number(&active, "presses"), 0.);
}
