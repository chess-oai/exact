use super::{pointer_icon, pointer_kind, Hovering};
use crate::presenter::top::SurfacePainter;
use crate::presenter::{PainterChoice, PointerKind, Presenter};
use std::path::PathBuf;

struct Windows;
impl SurfacePainter for Windows {
    fn record(
        &mut self,
        _: (f32, f32),
        _: f32,
        _: &mut dyn FnMut(&mut dyn crate::paint::Backend),
    ) -> Vec<u32> {
        Vec::new()
    }
}

fn boot(source: &str, scale: f32, separate_windows: bool) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (400., 600.),
        scale,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    if separate_windows {
        p.serve_windows(Box::new(Windows));
    }
    p.frame();
    p
}

fn slot_str(p: &Presenter<()>, name: &str) -> String {
    p.host()
        .runner()
        .slot(name)
        .and_then(|v| v.as_str())
        .expect("string slot")
        .to_string()
}

fn deliver_touch(
    p: &mut Presenter<()>,
    scale: f32,
    action: i32,
    point: (f32, f32),
    tool: i32,
    (now, at): (f64, f64),
    crossing: Option<i32>,
) -> ((f32, f32), Result<(), String>) {
    super::deliver_touch(
        p,
        &mut Hovering::default(),
        scale,
        action,
        point,
        tool,
        (now, at, -1),
        crossing,
    )
}

#[test]
fn a_stylus_contact_lifts_without_hover_and_proximity_can_enter_and_leave() {
    let source = r#"component App
  state log = ""
  action hover(over: bool)
    log = `${log}h(${over});`
  action press(e: MouseEvent)
    log = `${log}p(${e.pointerType});`
  view
    button "Pad" width=100 height=100 hover=hover press=press
"#;
    let scale = 2.;
    let mut p = boot(source, scale, true);
    let sample = |p: &mut Presenter<()>, action, now| {
        deliver_touch(p, scale, action, (50., 50.), 2, (now, now), None)
            .1
            .unwrap();
    };
    sample(&mut p, 0, 1.);
    sample(&mut p, 2, 2.);
    sample(&mut p, 1, 3.);
    assert_eq!(slot_str(&p, "log"), "p(pen);");
    sample(&mut p, 6, 4.);
    sample(&mut p, 6, 5.);
    assert_eq!(slot_str(&p, "log"), "p(pen);h(true);");
    sample(&mut p, 7, 6.);
    p.follow_pointer();
    assert_eq!(slot_str(&p, "log"), "p(pen);h(true);h(false);");
}

#[test]
fn android_stylus_proximity_keeps_one_pointer_id_through_contact() {
    let source = r#"component App
  state log = ""
  action down(e: PointerEvent)
    log = `${log}d(${e.pointerType}#${e.pointerId});`
  action up(e: PointerEvent)
    log = `${log}u(${e.pointerType}#${e.pointerId});`
  action move(e: PointerEvent)
    log = `${log}m(${e.pointerType}#${e.pointerId});`
  view
    box width=100 height=100 pointerdown=down pointerup=up pointermove=move
"#;
    let mut p = boot(source, 1., true);
    // Android gives the hover exit and touchdown one sample time even if
    // the presenter handles them at different times.
    for (now, (tool, action, at_ns)) in [
        (1, 0, 1_000_000),
        (1, 1, 2_000_000),
        (2, 6, 3_000_000),
        (2, 7, 4_000_000),
        (2, 0, 4_000_000),
        (2, 1, 5_000_000),
        (2, 6, 6_000_000),
        (2, 7, 7_000_000),
        (2, 6, 8_000_000),
    ]
    .into_iter()
    .enumerate()
    {
        let now = now as f64 + 1.;
        super::deliver_touch(
            &mut p,
            &mut Hovering::default(),
            1.,
            action,
            (50., 50.),
            tool,
            (now, now, at_ns),
            None,
        )
        .1
        .unwrap();
    }
    assert_eq!(
        slot_str(&p, "log"),
        "d(touch#2);u(touch#2);m(pen#3);d(pen#3);u(pen#3);m(pen#3);m(pen#4);"
    );
}

#[test]
fn android_stylus_keeps_its_hover_id_when_a_finger_is_held() {
    use crate::presenter::{pointer, PointerKind};

    let mut p = boot(
        r#"component App
  state log = ""
  action down(e: PointerEvent)
    log = `${log}d(${e.pointerType}#${e.pointerId});`
  action up(e: PointerEvent)
    log = `${log}u(${e.pointerType}#${e.pointerId});`
  action move(e: PointerEvent)
    log = `${log}m(${e.pointerType}#${e.pointerId});`
  view
    box width=100 height=100 pointerdown=down pointerup=up pointermove=move
"#,
        1.,
        true,
    );
    for (now, (tool, action, at_ns)) in [(2, 6, 1_000_000), (1, 0, 2_000_000), (2, 7, 3_000_000)]
        .into_iter()
        .enumerate()
    {
        let now = now as f64 + 1.;
        super::deliver_touch(
            &mut p,
            &mut Hovering::default(),
            1.,
            action,
            (50., 50.),
            tool,
            (now, now, at_ns),
            None,
        )
        .1
        .unwrap();
    }
    assert!(pointer::android_finger(
        &mut p,
        7,
        0,
        (25., 25.),
        (PointerKind::Pen, Some(true)),
        (4., 3_000_000),
    ));
    assert!(pointer::android_finger(
        &mut p,
        7,
        1,
        (25., 25.),
        (PointerKind::Pen, None),
        (5., 4_000_000),
    ));
    super::deliver_touch(
        &mut p,
        &mut Hovering::default(),
        1.,
        6,
        (25., 25.),
        2,
        (6., 6., 4_000_000),
        None,
    )
    .1
    .unwrap();
    super::deliver_touch(
        &mut p,
        &mut Hovering::default(),
        1.,
        1,
        (50., 50.),
        1,
        (7., 7., 5_000_000),
        None,
    )
    .1
    .unwrap();
    assert_eq!(
        slot_str(&p, "log"),
        "m(pen#2);d(touch#3);d(pen#2);u(pen#2);m(pen#2);u(touch#3);"
    );
}

fn view_id(p: &Presenter<()>, test_id: &str) -> u32 {
    let k = p.host().kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

#[test]
fn reader_crossing_survives_density_rounding_and_yields_permitted_moves() {
    let source = r#"component App
  state log = ""
  action moved(e: PointerEvent)
    log = `${log}m`
  action ended(e: PointerEvent)
    log = `${log}u`
  action swiped
    log = `${log}s`
  view
    scroll width=400 height=300
      box width=400 height=160 swipe=swiped swipe-follow="right" touch-action="pan-right pan-y" pointermove=moved pointerup=ended
      box height=600
"#;
    let scale = 2.625;
    for (way, start, samples, expected) in [
        ("right", 88., &[(67., 0), (140., 1), (420., 0)][..], "mmmus"),
        ("left", 320., &[(160., 32), (40., 0)][..], "mmu"),
    ] {
        let mut p = boot(
            &source.replace("swipe-follow=\"right\"", &format!("swipe-follow=\"{way}\"")),
            scale,
            false,
        );
        assert!(p
            .set_device(&crate::presenter::Device {
                touch: true,
                touch_slop: 8.,
                night: false,
                font_scale: 1.,
                screen_reader: exact_runner::ScreenReader::Off,
                orientation: None,
                locale: "en-US".into(),
                rtl: false,
                hour24: false,
                reduced_motion: false,
                bold_text: false,
                high_contrast: false,
                tv: false,
                dates: String::new(),
                format_locale: String::new(),
            })
            .is_none());
        assert!(67. / scale - 88. / scale < -8.0_f32);
        deliver_touch(&mut p, scale, 0, (start, 100.), 1, (0., 0.), None)
            .1
            .unwrap();
        for (i, &(x, crossing)) in samples.iter().enumerate() {
            let at = (i + 1) as f64 * 64.;
            deliver_touch(&mut p, scale, 2, (x, 100.), 1, (at, at), Some(crossing))
                .1
                .unwrap();
        }
        let end = samples.last().unwrap().0;
        deliver_touch(&mut p, scale, 1, (end, 100.), 1, (256., 256.), None)
            .1
            .unwrap();
        assert_eq!(slot_str(&p, "log"), expected);
    }

    let mut p = boot(
        &source.replace("swipe-follow=\"right\"", "swipe-follow=\"left\""),
        1.,
        false,
    );
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(320., 80., 0.).unwrap();
    p.pointer_move(160., 80., 64.).unwrap();
    p.pointer_move(40., 80., 128.).unwrap();
    p.pointer_up(40., 80., 256.).unwrap();
    assert_eq!(slot_str(&p, "log"), "mmu");
}

#[test]
fn an_unowned_reader_crossing_can_pan_and_disarms_a_plain_press() {
    let source = r#"component App
  state log = ""
  action panned(dx: number, dy: number)
    log = `${log}p`
  action released(vx: number, vy: number)
    log = `${log}r`
  action pressed
    log = `${log}c`
  action moved(e: PointerEvent)
    log = `${log}m`
  action ended(e: PointerEvent)
    log = `${log}u`
  view
    box width=300 height=160 press=pressed pointermove=moved pointerup=ended
"#;
    for (bindings, expected) in [("", "mmu"), (" pan=panned panrelease=released", "pmpmur")] {
        let mut p = boot(
            &source.replace(" press=pressed", &format!("{bindings} press=pressed")),
            1.,
            false,
        );
        for (action, x, at, crossing) in [
            (0, 40., 0., None),
            (2, 60., 16., Some(32)),
            (2, 240., 32., Some(0)),
            (1, 240., 48., None),
        ] {
            deliver_touch(&mut p, 1., action, (x, 50.), 1, (at, at), crossing)
                .1
                .unwrap();
        }
        assert_eq!(slot_str(&p, "log"), expected);
    }
}

#[test]
fn a_reader_lift_past_slop_disarms_a_plain_press_without_a_move() {
    let source = r#"component App
  state log = ""
  action pressed
    log = `${log}c`
  action ended(e: PointerEvent)
    log = `${log}u`
  view
    box width=300 height=160 press=pressed pointerup=ended
"#;
    for (x, crossing, expected) in [(240., 1, "u"), (43., 0, "uc")] {
        let mut p = boot(source, 1., false);
        deliver_touch(&mut p, 1., 0, (40., 50.), 1, (0., 0.), None)
            .1
            .unwrap();
        deliver_touch(&mut p, 1., 1, (x, 50.), 1, (16., 16.), Some(crossing))
            .1
            .unwrap();
        assert_eq!(slot_str(&p, "log"), expected);
    }
}

#[test]
fn a_long_press_through_android_touch_delivers_contextmenu_point_and_contact() {
    let source = r##"component App
  state log = ""
  action pressed(e: MouseEvent)
    log = `${log}press(${e.clientX},${e.clientY});`
  action down(e: PointerEvent)
    log = `${log}down(${e.pointerType}#${e.pointerId});`
  action cancelled(e: PointerEvent)
    log = `${log}cancel(${e.pointerType}#${e.pointerId});`
  action held(e: PointerEvent)
    let p = frame("pad")
    log = `${log}held(${round(e.clientX - p.x)},${round(e.clientY - p.y)}@${e.offsetX},${e.offsetY}|${e.button}:${e.buttons}:${e.pressure}|${e.pointerType}#${e.pointerId}|${e.shiftKey},${e.ctrlKey},${e.altKey},${e.metaKey});`
  action heldPadded(e: PointerEvent)
    let p = frame("padded")
    log = `${log}padded(${round(e.clientX - p.x)},${round(e.clientY - p.y)}@${e.offsetX},${e.offsetY}|${e.button}:${e.buttons}:${e.pressure}|${e.pointerType}#${e.pointerId}|${e.shiftKey});`
  view
    main viewport-fit="cover" width="100%" height="100%"
      column padding="80px 24px" gap=20
        column id="pad" testId="pad" press=pressed contextmenu=held width=200 height=100 background-color="#8899aa"
        column id="padded" testId="padded" padding="6px 12px" pointerdown=down pointercancel=cancelled contextmenu=heldPadded width=200 height=100 background-color="#8899aa"
"##;
    let scale = 2.0_f32;
    let mut p = boot(source, scale, true);
    let pad = view_id(&p, "pad");
    let (ox, oy, ..) = p.rect_of(pad).unwrap();
    let px = ((ox + 60.) * scale, (oy + 35.) * scale);

    // Finger long press (Android tool 1) with Shift held: delivers client & content-box point,
    // button -1, buttons 0, pressure 0, pointerType "touch", and does not press on lift.
    p.hold_modifier("ShiftLeft", true);
    let (_, r) = deliver_touch(&mut p, scale, 0, px, 1, (0., 0.), None);
    r.unwrap();
    let (_, r) = deliver_touch(&mut p, scale, 4, px, 1, (500., 500.), None);
    r.unwrap();
    let (_, r) = deliver_touch(&mut p, scale, 1, px, 1, (600., 600.), None);
    r.unwrap();
    p.hold_modifier("ShiftLeft", false);
    assert_eq!(
        slot_str(&p, "log"),
        "held(60,35@60,35|-1:0:0|touch#2|true,false,false,false);"
    );

    // Stylus long press (Android tool 2) on a padded node with pointerdown + pointercancel:
    // keeps the active contact's pointerId and subtracts content-box padding from offsetX/Y.
    let padded = view_id(&p, "padded");
    let (px0, py0, ..) = p.rect_of(padded).unwrap();
    let pen = ((px0 + 42.) * scale, (py0 + 26.) * scale);
    let (_, r) = deliver_touch(&mut p, scale, 0, pen, 2, (700., 700.), None);
    r.unwrap();
    let (_, r) = deliver_touch(&mut p, scale, 4, pen, 2, (1200., 1200.), None);
    r.unwrap();
    let (_, r) = deliver_touch(&mut p, scale, 1, pen, 2, (1300., 1300.), None);
    r.unwrap();
    assert_eq!(
        slot_str(&p, "log"),
        "held(60,35@60,35|-1:0:0|touch#2|true,false,false,false);down(pen#2);cancel(pen#2);padded(42,26@30,20|-1:0:0|pen#2|false);"
    );
}

#[test]
fn a_long_press_on_visible_word_inside_hidden_inline_ancestor_keeps_client_point() {
    let source = r##"component App
  state log = ""
  action pressed
    log = `${log}press;`
  action held(e: PointerEvent)
    log = `${log}held(${round(e.clientX)},${round(e.clientY)}@${e.offsetX},${e.offsetY}|${e.button}:${e.buttons}:${e.pressure}|${e.pointerType}#${e.pointerId}|${e.shiftKey});`
  view
    main viewport-fit="cover" width="100%" height="100%"
      column padding="20px 20px"
        text width=200 font-size=20 line-height="40px"
          text visibility="hidden" contextmenu=held testId="hidden-inline"
            text visibility="visible" press=pressed testId="word" "Visible word"
"##;
    let scale = 2.0_f32;
    let mut p = boot(source, scale, true);
    let hidden = view_id(&p, "hidden-inline");
    let word = view_id(&p, "word");
    assert!(
        p.rect_of(hidden).is_none(),
        "hidden inline ancestor must have no painted box"
    );
    let (wx, wy, ww, wh) = p.rect_of(word).expect("visible inline word has a box");
    let (cx, cy) = ((wx + ww * 0.5).round(), (wy + wh * 0.5).round());
    let px = (cx * scale, cy * scale);
    p.hold_modifier("ShiftLeft", true);
    let (_, r) = deliver_touch(&mut p, scale, 0, px, 1, (0., 0.), None);
    r.unwrap();
    let (_, r) = deliver_touch(&mut p, scale, 4, px, 1, (500., 500.), None);
    r.unwrap();
    let (_, r) = deliver_touch(&mut p, scale, 1, px, 1, (600., 600.), None);
    r.unwrap();
    p.hold_modifier("ShiftLeft", false);
    assert_eq!(
        slot_str(&p, "log"),
        format!("held({cx},{cy}@0,0|-1:0:0|touch#2|true);")
    );
}

#[test]
fn android_agent_contextmenu_delivers_issue_3144_point() {
    let source = r##"component App
  state at = "none"
  action pressed(e: MouseEvent)
    let p = frame("pad")
    at = `press ${round(e.clientX - p.x)},${round(e.clientY - p.y)}`
  action held(e: PointerEvent)
    let p = frame("pad")
    at = `held ${round(e.clientX - p.x)},${round(e.clientY - p.y)}`
  view
    main viewport-fit="cover" width="100%" height="100%"
      column padding="80px 24px" gap=20
        text at testId="at"
        column id="pad" testId="pad" press=pressed contextmenu=held width=200 height=100 background-color="#8899aa"
"##;
    let mut p = boot(source, 1.0, true);
    let pad = view_id(&p, "pad");
    let reply: serde_json::Value = serde_json::from_str(&crate::agent::answer(
        &mut p,
        &format!(r#"{{"op":"tap","id":{pad},"contextmenu":true}}"#),
    ))
    .unwrap();
    assert_eq!(reply["tapped"], pad, "{reply}");
    assert_eq!(slot_str(&p, "at"), "held 100,50");

    let reply: serde_json::Value = serde_json::from_str(&crate::agent::answer(
        &mut p,
        &format!(r#"{{"op":"tap","id":{pad},"contextmenu":true,"at":[30,20]}}"#),
    ))
    .unwrap();
    assert_eq!(reply["tapped"], pad, "{reply}");
    assert_eq!(slot_str(&p, "at"), "held 30,20");
}

#[test]
fn android_touch_reports_pointer_type_and_detail_one() {
    let source = r##"component App
  state log = ""
  action pressed(e: MouseEvent)
    log = `${log}${e.detail}:${e.pointerType};`
  view
    main width="100%" height="100%"
      button "Hit" press=pressed testId="btn" width=200 height=80
"##;
    let scale = 2.0_f32;
    let mut p = boot(source, scale, true);
    let (x, y, w, h) = p.rect_of(view_id(&p, "btn")).unwrap();
    let px = ((x + w / 2.) * scale, (y + h / 2.) * scale);
    // Tool 1 = finger (touch), tool 2 = stylus (pen), tool 3 = mouse, tool 0 = unknown ("").
    for (i, tool) in [1, 2, 3, 0].into_iter().enumerate() {
        let t = i as f64 * 100.;
        deliver_touch(&mut p, scale, 0, px, tool, (t, t), None)
            .1
            .unwrap();
        deliver_touch(&mut p, scale, 1, px, tool, (t + 10., t + 10.), None)
            .1
            .unwrap();
    }
    assert_eq!(slot_str(&p, "log"), "1:touch;1:pen;1:mouse;1:;");
}

#[test]
fn android_tool_arrival_primary_bits_override_later_bar_changes() {
    let source = r#"component App
  state seen = ""
  action note(tag: string, e: PointerEvent)
    seen = `${seen} ${tag}:${e.pointerType}=${e.isPrimary}`
  view
    column width=400 height=300
      box pointerdown=note("d") pointermove=note("m") pointerup=note("u") testId="pad" width=200 height=120
      box testId="bg" width=200 height=120
"#;
    let mut p = boot(source, 1.0, true);
    let primary_finger = 1 | 0x100 | 0x200;
    let secondary_finger = 1 | 0x100;
    // Bar hold arrived after the queued page down: arrival-time primary bit still yields true.
    p.bar_tool(crate::presenter::bars::TOP, 0, (20., 20.), 1, 1.);
    deliver_touch(&mut p, 1., 0, (50., 50.), primary_finger, (2., 2.), None)
        .1
        .unwrap();
    deliver_touch(&mut p, 1., 2, (60., 50.), 1, (3., 3.), None)
        .1
        .unwrap();
    deliver_touch(&mut p, 1., 1, (60., 50.), 1, (4., 4.), None)
        .1
        .unwrap();
    // Bar lifted before the queued secondary page down replayed: arrival-time secondary bit yields false.
    p.bar_tool(crate::presenter::bars::TOP, 1, (20., 20.), 1, 5.);
    deliver_touch(&mut p, 1., 0, (50., 50.), secondary_finger, (6., 6.), None)
        .1
        .unwrap();
    deliver_touch(&mut p, 1., 1, (50., 50.), 1, (7., 7.), None)
        .1
        .unwrap();
    // Unhandled down on `bg` with primary bit must clear `down_primary` before the next secondary contact.
    deliver_touch(&mut p, 1., 0, (50., 180.), primary_finger, (8., 8.), None)
        .1
        .unwrap();
    assert!(p.pointers.down_primary.is_none());
    assert!(crate::presenter::pointer::finger(
        &mut p,
        1,
        0,
        50.,
        50.,
        crate::presenter::PointerKind::Touch,
        9.
    ));
    assert!(crate::presenter::pointer::finger(
        &mut p,
        1,
        1,
        50.,
        50.,
        crate::presenter::PointerKind::Touch,
        10.
    ));
    deliver_touch(&mut p, 1., 1, (50., 180.), 1, (11., 11.), None)
        .1
        .unwrap();
    assert_eq!(
        slot_str(&p, "seen"),
        " d:touch=true m:touch=true u:touch=true d:touch=false u:touch=false d:touch=false u:touch=false"
    );
}

fn boot_hover(source: &str, scale: f32) -> Presenter<()> {
    boot(source, scale, false)
}

const HOVERED: &str = r##"component App
  state log = ""
  action note(tag: string, over: bool)
    log = log == "" ? `${tag}${over ? "+" : "-"}` : `${log} ${tag}${over ? "+" : "-"}`
  action moved(e: PointerEvent)
    log = `${log} move(${e.pointerType}#${e.pointerId}:${e.buttons})`
  view
    main viewport-fit="cover" width="100%" height="100%"
      column width=400
        box hover=note("box") pointermove=moved cursor="pointer" width=200 height=100 testId="box"
        svg width=200 height=100 viewBox="0 0 200 100" hover=note("svg") cursor="crosshair" testId="svg"
          defs
            path id="piece" d="M0 0 L40 0 L40 40 L0 40 Z" fill="#ec4899" hover=note("piece")
          g hover=note("g")
            rect x=0 y=0 width=80 height=80 fill="#2563eb" hover=note("rect")
          use href="#piece" x=120 y=20 hover=note("use") cursor="grab"
"##;

const HAND: i32 = 1002;
const CROSSHAIR: i32 = 1007;
const GRAB: i32 = 1020;

/// A hover at `at`, points of the window at `scale` pixels a point, as
/// `CanvasHost::hover` tells it, then the icon the view is asked after
/// the turn, as `CanvasHost::pointer_icon` asks it.
fn hovered(
    p: &mut Presenter<()>,
    hovering: &mut Hovering,
    (scale, pen): (f32, bool),
    at: Option<(f32, f32)>,
    now: f64,
) -> Option<Option<i32>> {
    let at = at.map(|(x, y)| (x * scale, y * scale));
    hovering.hover(p, scale, pen, at, now, -1).unwrap();
    hovering.icon(p)
}

/// A touch by Android's `tool` at `at` points, as `CanvasHost::touch`
/// tells it. Its down comes after the shell's word that a touch is down
/// (`CanvasHost::touching`); the word that it let go is the test's to
/// give (`lifted`).
fn touch(
    p: &mut Presenter<()>,
    hovering: &mut Hovering,
    scale: f32,
    action: i32,
    at: (f32, f32),
    tool: i32,
    now: f64,
) {
    if action == 0 {
        hovering.touching(p, scale, Some(pointer_kind(tool)), now);
    }
    let at = (at.0 * scale, at.1 * scale);
    super::deliver_touch(p, hovering, scale, action, at, tool, (now, now, -1), None)
        .1
        .unwrap();
}

/// The shell's word that the touch let go: at its up, or later, when a
/// scroll took the touch whose cancel exact2 heard.
fn lifted(p: &mut Presenter<()>, hovering: &mut Hovering, scale: f32) {
    hovering.touching(p, scale, None, 0.);
}

#[test]
fn an_android_mouse_hovers_boxes_and_svg_shapes_and_the_view_is_told_the_icon_under_it() {
    let scale = 2.0_f32;
    let mut p = boot_hover(HOVERED, scale);
    let mut hovering = Hovering::default();
    let (bx, by, ..) = p.rect_of(view_id(&p, "box")).unwrap();
    let (sx, sy, ..) = p.rect_of(view_id(&p, "svg")).unwrap();
    let mouse = (scale, false);

    // A box hovers and hears the mouse move, as under a desktop's mouse;
    // the view is told its icon once.
    let at = Some((bx + 10., by + 10.));
    assert_eq!(
        hovered(&mut p, &mut hovering, mouse, at, 1.),
        Some(Some(HAND))
    );
    let at = Some((bx + 20., by + 20.));
    assert_eq!(hovered(&mut p, &mut hovering, mouse, at, 2.), None);
    let moved = "box+ move(mouse#1:0) move(mouse#1:0)";
    assert_eq!(slot_str(&p, "log"), moved);
    // A shape in a group takes the `svg`'s cursor; a `use` hovers as itself, with its own.
    let at = Some((sx + 40., sy + 40.));
    assert_eq!(
        hovered(&mut p, &mut hovering, mouse, at, 3.),
        Some(Some(CROSSHAIR))
    );
    let at = Some((sx + 140., sy + 40.));
    assert_eq!(
        hovered(&mut p, &mut hovering, mouse, at, 4.),
        Some(Some(GRAB))
    );
    let crossed = format!("{moved} box- svg+ g+ rect+ rect- g- use+");
    assert_eq!(slot_str(&p, "log"), crossed);
    // Leaving the view hovers nothing, and the view shows its own icon.
    assert_eq!(hovered(&mut p, &mut hovering, mouse, None, 5.), Some(None));
    let left = format!("{crossed} use- svg-");
    assert_eq!(slot_str(&p, "log"), left);

    // While a finger holds the box, the mouse coming to rest over a
    // shape changes nothing. Once the finger lifts, the mouse hovers
    // where it rests, with no move, and the view shows its icon.
    let finger = (bx + 50., by + 50.);
    touch(&mut p, &mut hovering, scale, 0, finger, 1, 6.);
    let at = Some((sx + 40., sy + 40.));
    assert_eq!(hovered(&mut p, &mut hovering, mouse, at, 7.), None);
    assert_eq!(slot_str(&p, "log"), left);
    touch(&mut p, &mut hovering, scale, 1, finger, 1, 8.);
    lifted(&mut p, &mut hovering, scale);
    assert_eq!(slot_str(&p, "log"), format!("{left} svg+ g+ rect+"));
    assert_eq!(hovering.icon(&mut p), Some(Some(CROSSHAIR)));
}

#[test]
fn a_pen_above_the_screen_hovers_as_a_pen_until_it_touches() {
    let scale = 2.0_f32;
    let mut p = boot_hover(HOVERED, scale);
    let mut hovering = Hovering::default();
    let (bx, by, ..) = p.rect_of(view_id(&p, "box")).unwrap();
    let pen = (scale, true);

    // A pen above the box hovers it and is heard moving as a pen, not as the mouse.
    let at = Some((bx + 10., by + 10.));
    assert_eq!(
        hovered(&mut p, &mut hovering, pen, at, 1.),
        Some(Some(HAND))
    );
    let log = slot_str(&p, "log");
    let id = log
        .strip_prefix("box+ move(pen#")
        .and_then(|rest| rest.strip_suffix(":0)"))
        .unwrap_or_else(|| panic!("a pen's move: {log}"));
    assert_ne!(id, "1", "a pen is not the mouse");
    // On the screen it is a contact, which hovers nothing, before and
    // after it lifts, and the view shows its own icon.
    let on = (bx + 10., by + 10.);
    touch(&mut p, &mut hovering, scale, 0, on, 2, 2.);
    touch(&mut p, &mut hovering, scale, 1, on, 2, 3.);
    lifted(&mut p, &mut hovering, scale);
    assert!(slot_str(&p, "log").starts_with(&format!("{log} box-")));
    assert!(!slot_str(&p, "log").ends_with("box+"));
    assert_eq!(hovering.icon(&mut p), Some(None));
    // Lifted above the screen again, it hovers.
    assert_eq!(
        hovered(&mut p, &mut hovering, pen, at, 4.),
        Some(Some(HAND))
    );
    let log = slot_str(&p, "log");
    let tail = log.rsplit(" box- ").next().unwrap();
    assert!(tail.starts_with("box+ move(pen#"), "{log}");
    assert_eq!(hovered(&mut p, &mut hovering, pen, None, 5.), Some(None));
    assert_eq!(slot_str(&p, "log"), format!("{log} box-"));
}

#[test]
fn a_touchpad_click_keeps_the_hover_through_its_release() {
    let scale = 2.0_f32;
    let mut p = boot_hover(HOVERED, scale);
    let mut hovering = Hovering::default();
    let (bx, by, ..) = p.rect_of(view_id(&p, "box")).unwrap();
    let at = (bx + 10., by + 10.);
    let hover = hovered(&mut p, &mut hovering, (scale, false), Some(at), 1.);
    assert_eq!(hover, Some(Some(HAND)));
    let log = slot_str(&p, "log");
    // Android's view names a touchpad's click the mouse (`MotionEvent.tool`):
    // the box stays hovered and its icon shown.
    touch(&mut p, &mut hovering, scale, 0, at, 3, 2.);
    touch(&mut p, &mut hovering, scale, 1, at, 3, 3.);
    lifted(&mut p, &mut hovering, scale);
    assert_eq!(slot_str(&p, "log"), log);
    assert_eq!(hovering.icon(&mut p), None);
}

const ROWS: &str = r##"component App
  state log = ""
  action note(tag: string, over: bool)
    log = log == "" ? `${tag}${over ? "+" : "-"}` : `${log} ${tag}${over ? "+" : "-"}`
  view
    main viewport-fit="cover" width="100%" height="100%"
      scroll testId="list" width=400 height=300 overflow-y="scroll"
        column width=400
          box hover=note("r0") width=400 height=50
          box hover=note("r1") cursor="pointer" width=400 height=50
          box hover=note("r2") width=400 height=50
          box hover=note("r3") cursor="grab" width=400 height=50
          box hover=note("r4") width=400 height=50
          box hover=note("r5") width=400 height=50
          box hover=note("r6") width=400 height=50
          box hover=note("r7") width=400 height=50
"##;

/// The list scrolled 100 points, painted, and the resting pointer followed.
fn scrolled(p: &mut Presenter<()>, hovering: &mut Hovering, scale: f32) {
    let list = view_id(p, "list");
    assert!(p.scroll_to(list, (0., 100.)).is_some());
    p.frame();
    hovering.follow(p, scale);
}

#[test]
fn a_resting_mouse_hovers_nothing_until_a_finger_a_scroll_took_lifts() {
    let scale = 2.0_f32;
    let mut p = boot_hover(ROWS, scale);
    let mut hovering = Hovering::default();
    let at = Some((200., 75.));
    let hover = hovered(&mut p, &mut hovering, (scale, false), at, 1.);
    assert_eq!(hover, Some(Some(HAND)));
    // A finger drags the list. Once the reader's scroll takes it, exact2
    // hears its cancel, but the finger is still down and scrolls on: what
    // passes under the resting mouse is not hovered.
    touch(&mut p, &mut hovering, scale, 0, (200., 225.), 1, 2.);
    touch(&mut p, &mut hovering, scale, 2, (200., 215.), 1, 3.);
    touch(&mut p, &mut hovering, scale, 3, (200., 215.), 1, 4.);
    scrolled(&mut p, &mut hovering, scale);
    assert_eq!(slot_str(&p, "log"), "r1+ r1-");
    // Once it lifts, the row now under the mouse is hovered.
    lifted(&mut p, &mut hovering, scale);
    assert_eq!(slot_str(&p, "log"), "r1+ r1- r3+");
    assert_eq!(hovering.icon(&mut p), Some(Some(GRAB)));
}

#[test]
fn a_mouse_press_the_shell_takes_hovers_nothing_until_android_hovers_it_again() {
    let scale = 2.0_f32;
    let mut p = boot_hover(ROWS, scale);
    let mut hovering = Hovering::default();
    let mouse = (scale, false);
    assert_eq!(
        hovered(&mut p, &mut hovering, mouse, Some((200., 75.)), 1.),
        Some(Some(HAND))
    );
    // The mouse presses a row and drags; the reader's scroll takes the
    // press, whose button stays down. The mouse is the scroll's: it
    // leaves the row and hovers nothing as the list moves under it.
    touch(&mut p, &mut hovering, scale, 0, (200., 75.), 3, 2.);
    touch(&mut p, &mut hovering, scale, 2, (200., 60.), 3, 3.);
    touch(&mut p, &mut hovering, scale, 3, (200., 60.), 3, 4.);
    assert_eq!(slot_str(&p, "log"), "r1+ r1-");
    scrolled(&mut p, &mut hovering, scale);
    assert_eq!(hovering.icon(&mut p), Some(None));
    lifted(&mut p, &mut hovering, scale);
    assert_eq!(slot_str(&p, "log"), "r1+ r1-");
    // After the release Android hovers it again, where the list put it.
    let at = Some((200., 60.));
    assert_eq!(
        hovered(&mut p, &mut hovering, mouse, at, 5.),
        Some(Some(GRAB))
    );
    assert_eq!(slot_str(&p, "log"), "r1+ r1- r3+");
}

#[test]
fn a_finger_a_hosted_view_takes_ends_the_resting_mouse_s_hover_until_it_lifts() {
    let scale = 2.0_f32;
    let mut p = boot_hover(ROWS, scale);
    let mut hovering = Hovering::default();
    let mouse = (scale, false);
    hovered(&mut p, &mut hovering, mouse, Some((200., 75.)), 1.);
    // A finger comes down on a view the page hosts, so exact2 hears only
    // the shell's word of it, which names a finger: the row under the
    // resting mouse is left, as under a finger on the page.
    assert!(hovering.touching(&mut p, scale, Some(pointer_kind(1)), 2.));
    assert_eq!(slot_str(&p, "log"), "r1+ r1-");
    assert_eq!(hovering.icon(&mut p), Some(None));
    lifted(&mut p, &mut hovering, scale);
    assert_eq!(slot_str(&p, "log"), "r1+ r1- r1+");
    assert_eq!(hovering.icon(&mut p), Some(Some(HAND)));
    // The mouse's own press there keeps its hover.
    assert!(!hovering.touching(&mut p, scale, Some(pointer_kind(3)), 3.));
    lifted(&mut p, &mut hovering, scale);
    assert_eq!(slot_str(&p, "log"), "r1+ r1- r1+");
    // A mouse that leaves while the finger is down hovers nothing once it lifts.
    hovering.touching(&mut p, scale, Some(pointer_kind(1)), 4.);
    assert_eq!(hovered(&mut p, &mut hovering, mouse, None, 5.), Some(None));
    lifted(&mut p, &mut hovering, scale);
    assert_eq!(slot_str(&p, "log"), "r1+ r1- r1+ r1-");
}

#[test]
fn a_resting_mouse_hovers_once_a_fingers_up_and_the_shells_lift_both_came() {
    let scale = 2.0_f32;
    let mut p = boot_hover(ROWS, scale);
    let mut hovering = Hovering::default();
    hovered(&mut p, &mut hovering, (scale, false), Some((200., 75.)), 1.);
    // The reader holds the finger's up behind its down's hit reply, but
    // says at once that the touch let go: the mouse hovers at the up.
    touch(&mut p, &mut hovering, scale, 0, (200., 225.), 1, 2.);
    lifted(&mut p, &mut hovering, scale);
    assert_eq!(slot_str(&p, "log"), "r1+ r1-");
    touch(&mut p, &mut hovering, scale, 1, (200., 225.), 1, 3.);
    assert_eq!(slot_str(&p, "log"), "r1+ r1- r1+");
    // In the usual order the lift hovers it.
    touch(&mut p, &mut hovering, scale, 0, (200., 225.), 1, 4.);
    touch(&mut p, &mut hovering, scale, 1, (200., 225.), 1, 5.);
    assert_eq!(slot_str(&p, "log"), "r1+ r1- r1+ r1-");
    lifted(&mut p, &mut hovering, scale);
    assert_eq!(slot_str(&p, "log"), "r1+ r1- r1+ r1- r1+");
}

#[test]
fn the_control_a_frame_moves_under_a_resting_mouse_shows_its_hover() {
    let source = r##"component App
  state rows = ["a", "b"]
  action fold
    rows = rows.slice(1)
  view
    main viewport-fit="cover" width="100%" height="100%"
      column width=400
        button "Fold" press=fold testId="fold"
        for r in rows key=r
          button r width=100 height=100 testId=`row-${r}`
"##;
    let scale = 2.0_f32;
    let mut p = boot_hover(source, scale);
    let mut hovering = Hovering::default();
    let a = view_id(&p, "row-a");
    let (ax, ay, ..) = p.rect_of(a).unwrap();
    let at = Some((ax + 50., ay + 50.));
    hovered(&mut p, &mut hovering, (scale, false), at, 1.);
    assert_eq!(p.brush.feedback.0, Some(a));
    // A key folds `a` away and `b` moves under the resting mouse: its
    // wash shows once the frame painted, as a move would show it.
    let fold = view_id(&p, "fold");
    assert_eq!(p.set_focus(Some(fold), 2.), None);
    p.key_down("Enter", 3.);
    p.frame();
    hovering.follow(&mut p, scale);
    assert_eq!(p.brush.feedback.0, Some(view_id(&p, "row-b")));
}

#[test]
fn what_a_frame_moves_under_a_resting_mouse_is_hovered_and_its_icon_told() {
    let source = r##"component App
  state log = ""
  state gone = false
  action fold
    gone = true
  action a(over: bool)
    log = `${log} a${over ? "+" : "-"}`
  action b(over: bool)
    log = `${log} b${over ? "+" : "-"}`
  view
    main viewport-fit="cover" width="100%" height="100%"
      column width=400
        button "Fold" press=fold testId="fold"
        box hover=a cursor="pointer" width=100 height=(gone ? 0 : 100) testId="a"
        box hover=b cursor="grab" width=100 height=100
"##;
    let scale = 2.0_f32;
    let mut p = boot_hover(source, scale);
    let mut hovering = Hovering::default();
    let (ax, ay, ..) = p.rect_of(view_id(&p, "a")).unwrap();
    let at = Some((ax + 50., ay + 50.));
    let mouse = (scale, false);
    assert_eq!(
        hovered(&mut p, &mut hovering, mouse, at, 1.),
        Some(Some(HAND))
    );
    assert_eq!(slot_str(&p, "log"), " a+");
    // A key folds `a` away under the resting mouse. Once the frame
    // painted, what is now under it is hovered and the view told its
    // icon (`CanvasHost::follow_hover`).
    let fold = view_id(&p, "fold");
    assert_eq!(p.set_focus(Some(fold), 2.), None);
    p.key_down("Enter", 3.);
    p.frame();
    hovering.follow(&mut p, scale);
    assert_eq!(slot_str(&p, "log"), " a+ a- b+");
    assert_eq!(hovering.icon(&mut p), Some(Some(GRAB)));
    assert_eq!(
        hovering.icon(&mut p),
        None,
        "asked again with nothing moved"
    );
}

#[test]
fn a_resting_mouse_hovers_what_the_page_moved_under_it_in_the_window() {
    let source = r##"component App
  state log = ""
  action a(over: bool)
    log = `${log} a${over ? "+" : "-"}`
  action b(over: bool)
    log = `${log} b${over ? "+" : "-"}`
  view
    column width=400
      box hover=a cursor="pointer" width=100 height=50
      box hover=b cursor="grab" width=100 height=50
"##;
    let scale = 2.0_f32;
    let mut p = boot_hover(source, scale);
    let window = |top: f32| crate::presenter::Window {
        size: (400., 600.),
        bars: [top, 0., 0., 0.],
        cutout: [0.; 4],
        keyboard: [0.; 4],
        gestures: [0.; 4],
    };
    // The page is placed below a 40-point bar, and the mouse rests 70
    // points down the window: 30 down the page, over `a`.
    assert_eq!(p.set_window(window(40.)), None);
    p.frame();
    let mut hovering = Hovering::default();
    let at = Some((50., 70.));
    assert_eq!(
        hovered(&mut p, &mut hovering, (scale, false), at, 1.),
        Some(Some(HAND))
    );
    assert_eq!(slot_str(&p, "log"), " a+");
    // The bar goes and the page moves up under the resting mouse, which
    // is now 70 points down the page, over `b`.
    assert_eq!(p.set_window(window(0.)), None);
    p.frame();
    hovering.follow(&mut p, scale);
    assert_eq!(slot_str(&p, "log"), " a+ a- b+");
    assert_eq!(hovering.icon(&mut p), Some(Some(GRAB)));
}

#[test]
fn over_a_hosted_view_the_view_shows_its_own_icon() {
    let source = r##"component App
  view
    main viewport-fit="cover" width="100%" height="100%"
      column width=400 cursor="pointer"
        box width=300 height=100 testId="box"
        iframe src="https://example.com/" width=300 height=200 testId="frame"
"##;
    let scale = 2.0_f32;
    let mut p = boot_hover(source, scale);
    let mut hovering = Hovering::default();
    let (bx, by, ..) = p.rect_of(view_id(&p, "box")).unwrap();
    let (fx, fy, ..) = p.rect_of(view_id(&p, "frame")).unwrap();
    let mouse = (scale, false);
    let at = Some((bx + 10., by + 10.));
    assert_eq!(
        hovered(&mut p, &mut hovering, mouse, at, 1.),
        Some(Some(HAND))
    );
    // The frame's WebView sets the cursor over its page, as an iframe's document does.
    let at = Some((fx + 10., fy + 10.));
    assert_eq!(hovered(&mut p, &mut hovering, mouse, at, 2.), Some(None));
}

#[test]
fn a_css_cursor_is_android_s_pointer_icon_or_its_nearest() {
    use exact_kernel::Cursor;
    for (cursor, icon) in [
        (Cursor::Auto, None),
        (Cursor::None, Some(0)),
        (Cursor::Default, Some(1000)),
        (Cursor::Pointer, Some(1002)),
        (Cursor::Progress, Some(1004)),
        (Cursor::Text, Some(1008)),
        (Cursor::NotAllowed, Some(1012)),
        (Cursor::Move, Some(1013)),
        (Cursor::WResize, Some(1014)),
        (Cursor::RowResize, Some(1015)),
        (Cursor::SwResize, Some(1016)),
        (Cursor::NwseResize, Some(1017)),
        (Cursor::Grabbing, Some(1021)),
    ] {
        assert_eq!(pointer_icon(cursor), icon, "{}", cursor.name());
    }
}

#[test]
fn hovering_pen_keeps_one_pointer_id_through_contact_via_hover_channel() {
    let source = r#"component App
  state log = ""
  action down(e: PointerEvent)
    log = `${log}d(${e.pointerType}#${e.pointerId});`
  action up(e: PointerEvent)
    log = `${log}u(${e.pointerType}#${e.pointerId});`
  action move(e: PointerEvent)
    log = `${log}m(${e.pointerType}#${e.pointerId});`
  view
    box width=100 height=100 pointerdown=down pointerup=up pointermove=move
"#;
    let mut p = boot(source, 1., true);
    let mut hovering = Hovering::default();
    hovering
        .hover(&mut p, 1., true, Some((20., 20.)), 1., 1_000_000)
        .unwrap();
    hovering
        .hover(&mut p, 1., true, None, 2., 2_000_000)
        .unwrap();
    super::deliver_touch(
        &mut p,
        &mut hovering,
        1.,
        0,
        (20., 20.),
        2,
        (3., 3., 2_000_000),
        None,
    )
    .1
    .unwrap();
    super::deliver_touch(
        &mut p,
        &mut hovering,
        1.,
        1,
        (20., 20.),
        2,
        (4., 4., 3_000_000),
        None,
    )
    .1
    .unwrap();
    hovering
        .hover(&mut p, 1., true, Some((24., 24.)), 5., 4_000_000)
        .unwrap();
    hovering
        .hover(&mut p, 1., true, None, 6., 5_000_000)
        .unwrap();
    hovering
        .hover(&mut p, 1., true, Some((28., 28.)), 7., 6_000_000)
        .unwrap();
    assert_eq!(
        slot_str(&p, "log"),
        "m(pen#2);d(pen#2);u(pen#2);m(pen#2);m(pen#3);"
    );
}

#[test]
fn encode_pointer_icon_keeps_zero_for_unchanged_and_encodes_hidden_cursor() {
    assert_eq!(super::encode_pointer_icon(None), 0);
    assert_eq!(super::encode_pointer_icon(None), super::ICON_UNCHANGED);
    assert_eq!(super::encode_pointer_icon(Some(None)), -1);
    assert_eq!(super::encode_pointer_icon(Some(Some(0))), super::ICON_HIDE);
    assert_eq!(super::encode_pointer_icon(Some(Some(1002))), 1002);
}

#[test]
fn hover_follows_a_grouped_scroll_of_svg_slices() {
    let source = r##"component App
  state over = "none"
  action setTop(h: bool)
    over = h ? "top" : (over == "top" ? "none" : over)
  action setBottom(h: bool)
    over = h ? "bottom" : (over == "bottom" ? "none" : over)
  view
    scroll testId="list" width=200 height=120
      svg width=200 height=180 viewBox="0 0 200 180" flex-shrink=0
        rect x=0 y=0 width=200 height=60 fill="#e00" hover=setTop cursor="pointer"
        rect x=0 y=60 width=200 height=60 fill="#0e0" hover=setBottom cursor="crosshair"
      box height=200 flex-shrink=0
"##;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (200., 120.),
        1.,
        Default::default(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let paint = |p: &mut Presenter<()>| {
        let frame = p.display_frame().unwrap();
        assert!(p.display_complete(&frame));
    };
    paint(&mut p);
    let list = view_id(&p, "list");
    let mut painted = super::super::scroll::Painted::capture(&p).unwrap();
    assert!(painted.groups.iter().any(|(id, _)| *id == list));
    p.reader_under(30., 30., 1.);

    let mut hovering = Hovering::default();
    hovering
        .hover(&mut p, 1., false, Some((30., 30.)), 1., 1_000_000)
        .unwrap();
    assert_eq!(slot_str(&p, "over"), "top");
    assert_eq!(hovering.icon(&mut p), Some(Some(1002)));

    assert_eq!(p.reader_scrolled(list, (0., 60.), 0), Some((0., 60.)));
    assert!(
        painted.shift(&mut p, None, 1., false).is_none(),
        "scroll-only shift must not bypass hover tracking while a pointer rests in the viewport"
    );
    paint(&mut p);
    hovering.follow(&mut p, 1.);
    assert_eq!(slot_str(&p, "over"), "bottom");
    assert_eq!(hovering.icon(&mut p), Some(Some(1007)));

    hovering
        .hover(&mut p, 1., false, None, 2., 2_000_000)
        .unwrap();
    assert_eq!(slot_str(&p, "over"), "none");
    paint(&mut p);
    let mut painted = super::super::scroll::Painted::capture(&p).unwrap();
    assert_eq!(p.reader_scrolled(list, (0., 20.), 0), Some((0., 20.)));
    assert!(
        painted.shift(&mut p, None, 1., false).is_some(),
        "scroll-only shift must resume after hover exit clears hover_point"
    );
}

struct TestSurfacePainter;

impl crate::presenter::top::SurfacePainter for TestSurfacePainter {
    fn record(
        &mut self,
        _size: (f32, f32),
        scale: f32,
        paint: &mut dyn FnMut(&mut dyn crate::paint::Backend),
    ) -> Vec<u32> {
        let mut r = super::super::Recorder::for_surface();
        r.scale = scale;
        paint(&mut r);
        std::mem::take(&mut r.ops)
    }
}

#[test]
fn surface_menu_and_alert_hover_updates_cursor_handlers_and_material_state_layer() {
    let source = r##"component App
  state log = ""
  action note(s: string)
    log = log == "" ? s : `${log} ${s}`
  action onMenu(h: bool)
    note(h ? "m+" : "m-")
  action onAlert(h: bool)
    note(h ? "a+" : "a-")
  action noop
    let _ = 0
  view
    column width=360 height=640
      button "Open menu" popovertarget="m" testId="open-menu" cursor="grab"
      column id="m" popover="auto" role="menu" cursor="help"
        button "Rename" testId="rename" cursor="pointer" hover=onMenu press=noop
        button "Locked" testId="locked" cursor="not-allowed" disabled=true press=noop
      button "Open alert" commandfor="dlg" command="show-modal" testId="open-alert"
      dialog id="dlg" role="alertdialog" aria-label="Confirm" closedby="any"
        text "Proceed?"
        button "OK" testId="ok" cursor="pointer" hover=onAlert press=noop commandfor="dlg" command="close"
        button "Cancel" commandfor="dlg" command="close"
"##;
    let scale = 2.0_f32;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (360., 640.),
        scale,
        Default::default(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_requests();
    p.serve_windows(Box::new(TestSurfacePainter));
    p.frame();
    p.tell_shell();
    let _ = p.take_requests();

    let mut hovering = Hovering::default();
    let open_menu = view_id(&p, "open-menu");
    p.tap(open_menu).unwrap();
    p.run_commands(|| ());
    p.frame();
    p.tell_shell();
    let _ = p.take_requests();

    let shown = p.surface().expect("menu open");
    let serial = shown.serial;
    let r0 = shown.targets[0].rect;
    let r1 = shown.targets[1].rect;
    let at_r0 = ((r0.0 + r0.2 / 2.) * scale, (r0.1 + r0.3 / 2.) * scale);
    let at_r1 = ((r1.0 + r1.2 / 2.) * scale, (r1.1 + r1.3 / 2.) * scale);
    let at_pad = (2. * scale, 2. * scale);

    // Hovering enabled menu row lights Material state layer, fires hover(+), and sets HAND cursor.
    let rev_before = p.surface().unwrap().revision;
    hovering
        .surface_hover(&mut p, scale, serial, false, Some(at_r0), 1., -1)
        .unwrap();
    assert_eq!(hovering.icon(&mut p), Some(Some(HAND)));
    assert_eq!(slot_str(&p, "log"), "m+");
    assert!(
        p.surface().unwrap().revision > rev_before,
        "hovering a menu row must bump surface revision for Material 8% state layer"
    );
    p.tell_shell();
    assert!(
        p.take_requests().is_some(),
        "hovering a menu row must queue updated surface picture"
    );

    // Out-of-order page exit after entering the popup window must not clear the menu hover.
    hovering.hover(&mut p, scale, false, None, 2., -1).unwrap();
    assert_eq!(hovering.icon(&mut p), None);
    assert_eq!(slot_str(&p, "log"), "m+");

    // Disabled row reports its authored `not-allowed` cursor (`TYPE_NO_DROP = 1012`).
    hovering
        .surface_hover(&mut p, scale, serial, false, Some(at_r1), 3., -1)
        .unwrap();
    assert_eq!(hovering.icon(&mut p), Some(Some(1012)));
    assert_eq!(slot_str(&p, "log"), "m+ m-");

    // Container padding falls back to the menu container's `help` cursor (`TYPE_HELP = 1003`).
    hovering
        .surface_hover(&mut p, scale, serial, false, Some(at_pad), 4., -1)
        .unwrap();
    assert_eq!(hovering.icon(&mut p), Some(Some(1003)));

    // Leaving the menu resets cursor to platform default (-1 / Some(None)).
    hovering
        .surface_hover(&mut p, scale, serial, false, None, 5., -1)
        .unwrap();
    assert_eq!(hovering.icon(&mut p), Some(None));

    // Re-enter and dismiss the menu: closing resets the pointer icon.
    hovering
        .surface_hover(&mut p, scale, serial, false, Some(at_r0), 6., -1)
        .unwrap();
    assert_eq!(hovering.icon(&mut p), Some(Some(HAND)));
    p.surface_tool(
        serial,
        crate::presenter::top::event::DISMISSED,
        (0., 0.),
        0,
        7.,
    );
    hovering.surface_changed(&mut p, serial, crate::presenter::top::event::DISMISSED, 0);
    assert!(p.surface().is_none());
    assert_eq!(hovering.icon(&mut p), Some(None));

    // Alert dialog in its own window hovers buttons, shows cursor, and resets on leave.
    p.frame();
    let open_alert = view_id(&p, "open-alert");
    p.tap(open_alert).unwrap();
    p.run_commands(|| ());
    p.frame();
    let dlg = p.surface().expect("alert open");
    let dlg_serial = dlg.serial;
    let ok_id = view_id(&p, "ok");
    let ok = dlg
        .targets
        .iter()
        .find(|t| t.node == ok_id)
        .expect("OK button target")
        .rect;
    let at_ok = ((ok.0 + ok.2 / 2.) * scale, (ok.1 + ok.3 / 2.) * scale);
    hovering
        .surface_hover(&mut p, scale, dlg_serial, false, Some(at_ok), 8., -1)
        .unwrap();
    assert_eq!(hovering.icon(&mut p), Some(Some(HAND)));
    assert!(slot_str(&p, "log").ends_with("a+"));
    hovering
        .surface_hover(&mut p, scale, dlg_serial, false, None, 9., -1)
        .unwrap();
    assert_eq!(hovering.icon(&mut p), Some(None));
    assert!(slot_str(&p, "log").ends_with("a+ a-"));
}

#[test]
fn bar_pane_hover_updates_cursor_handlers_and_material_state_layer() {
    let source = r##"component App
  state log = ""
  action onBar(h: bool)
    log = log == "" ? (h ? "b+" : "b-") : `${log} ${h ? "b+" : "b-"}`
  action noop
    let _ = 0
  view
    main navigationKey="home" navigationBack="" width="100%" height="100%"
      column navigationKey="home"
        header
          h1 "Inbox"
          button "Search" testId="search" cursor="pointer" hover=onBar press=noop
        text "Body"
"##;
    let scale = 2.0_f32;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (360., 640.),
        scale,
        Default::default(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    assert!(p.serve_bars(Box::new(TestSurfacePainter)).is_none());
    p.frame();
    let _ = p.reader_bars(scale);

    let btn = p.bars().0.expect("top bar").targets[0].rect;
    let at_btn = ((btn.0 + btn.2 / 2.) * scale, (btn.1 + btn.3 / 2.) * scale);

    let mut hovering = Hovering::default();
    hovering
        .bar_hover(
            &mut p,
            scale,
            crate::presenter::bars::TOP,
            false,
            Some(at_btn),
            1.,
            -1,
        )
        .unwrap();
    assert_eq!(hovering.icon(&mut p), Some(Some(HAND)));
    assert_eq!(slot_str(&p, "log"), "b+");
    assert!(
        p.reader_bars(scale).is_some(),
        "hovering a bar button must repaint the bar with its hover state layer"
    );

    hovering
        .bar_hover(
            &mut p,
            scale,
            crate::presenter::bars::TOP,
            false,
            None,
            2.,
            -1,
        )
        .unwrap();
    assert_eq!(hovering.icon(&mut p), Some(None));
    assert_eq!(slot_str(&p, "log"), "b+ b-");
    assert!(p.reader_bars(scale).is_some());

    // A finger press on the bar clears the resting hover and resets the pointer icon.
    hovering
        .bar_hover(
            &mut p,
            scale,
            crate::presenter::bars::TOP,
            false,
            Some(at_btn),
            3.,
            -1,
        )
        .unwrap();
    assert_eq!(hovering.icon(&mut p), Some(Some(HAND)));
    p.bar_tool(
        crate::presenter::bars::TOP,
        0,
        (btn.0 + btn.2 / 2., btn.1 + btn.3 / 2.),
        1,
        4.,
    );
    hovering.bar_changed(crate::presenter::bars::TOP, 0, 1);
    assert_eq!(hovering.icon(&mut p), Some(None));
}
