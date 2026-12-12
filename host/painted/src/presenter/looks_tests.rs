//! LLP 1121 D8 on the Linux host's CPU painter (Android's Canvas reader
//! replays what it records; its layers are not exercised here): `:active` is
//! the press paint, each property on its own timing (LLP 1061 D7 "Timing"),
//! its opacity an absolute target from what shows; a `:hover` look shows at
//! once while a mouse hovers the node (or a child of it), its opacity in
//! place of the node's, under the press's paint; a disabled node takes none.
use super::*;

#[path = "looks_hosted_tests.rs"]
mod hosted;
#[path = "looks_outline_tests.rs"]
mod outline;

const APP: &str = r##"component App
  state presses = 0
  action go
    presses = presses + 1
  view
    column width=400 height=400 background-color="#ffffff"
      box press=go background-color="#00ff00" border="8px solid #000000" width=300 height=120 testId="card" scale=(presses > 1 ? 1.01 : 1) transition="scale 200ms"
        :active
          background-color = "#0000ff"
          opacity = 0.5
        :hover
          background-color = "#ffff00"
          border-color = "#ff0000"
          opacity = 0.8
        text "c" testId="child"
      box press=go background-color="#00ff00" width=300 height=40 testId="focused"
        :focus-visible
          background-color = "#ff00ff"
      box background-color="#00ff00" width=300 height=40 testId="clears"
        :hover
          background-color = "unset"
      box press=go disabled=true background-color="#00ff00" width=300 height=60 testId="off"
        :hover
          background-color = "#ffff00"
"##;

fn boot() -> Presenter<()> {
    boot_with(APP)
}

fn boot_with(src: &str) -> Presenter<()> {
    let (p, error) = Presenter::boot_with(
        &contract::compile(src)
            .unwrap_or_else(|e| panic!("{e}"))
            .encode(),
        (),
        (400., 400.),
        1.,
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

fn id_of(p: &Presenter<()>, test_id: &str) -> exact_kernel::ViewId {
    let k = p.host().kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

fn rect(p: &mut Presenter<()>, test_id: &str) -> (f32, f32, f32, f32) {
    let id = id_of(p, test_id);
    p.rect_of(id).unwrap()
}

fn pixel(p: &mut Presenter<()>, x: f32, y: f32) -> [u8; 3] {
    let c = p.frame().pixel(x as u32, y as u32).unwrap().demultiply();
    [c.red(), c.green(), c.blue()]
}

/// The pixel on `test_id`'s top edge, at its middle.
fn edge(p: &mut Presenter<()>, test_id: &str) -> [u8; 3] {
    let r = rect(p, test_id);
    pixel(p, r.0 + r.2 / 2., r.1)
}

/// The pixel just above `test_id`'s top edge, at its middle.
fn outside(p: &mut Presenter<()>, test_id: &str) -> [u8; 3] {
    let r = rect(p, test_id);
    pixel(p, r.0 + r.2 / 2., r.1 - 1.)
}

fn near(got: [u8; 3], want: [u8; 3]) -> bool {
    got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2)
}

#[test]
fn the_active_look_is_the_press_and_the_hover_look_shows_beneath_it() {
    let mut p = boot();
    let b = rect(&mut p, "card");
    let ground = (b.0 + b.2 - 20., b.1 + 30.);
    let border = (b.0 + b.2 / 2., b.1 + 3.);
    assert_eq!(pixel(&mut p, ground.0, ground.1), [0, 255, 0]);
    assert_eq!(pixel(&mut p, border.0, border.1), [0, 0, 0]);
    // A mouse over it: the hover look at once, yellow at 0.8 over the white page.
    p.pointer_move(ground.0, ground.1, 0.).unwrap();
    assert!(
        near(pixel(&mut p, ground.0, ground.1), [255, 255, 51]),
        "{:?}",
        pixel(&mut p, ground.0, ground.1)
    );
    assert!(
        near(pixel(&mut p, border.0, border.1), [255, 51, 51]),
        "{:?}",
        pixel(&mut p, border.0, border.1)
    );
    // Pressed: eased in, then blue at 0.5 (not 0.5 of 0.8), the hover's border beneath.
    assert!(p.pointer_down(ground.0, ground.1, 0.).unwrap());
    p.clock(30.);
    let part = pixel(&mut p, ground.0, ground.1);
    assert!(part[0] < 250 && part[0] > 127, "eased in: {part:?}");
    p.clock(120.);
    assert!(
        near(pixel(&mut p, ground.0, ground.1), [127, 127, 255]),
        "{:?}",
        pixel(&mut p, ground.0, ground.1)
    );
    assert!(
        near(pixel(&mut p, border.0, border.1), [255, 127, 127]),
        "{:?}",
        pixel(&mut p, border.0, border.1)
    );
    // Lifted: the hover again, eased back.
    p.pointer_up(ground.0, ground.1, 120.).unwrap();
    p.clock(240.);
    assert!(
        near(pixel(&mut p, ground.0, ground.1), [255, 255, 51]),
        "{:?}",
        pixel(&mut p, ground.0, ground.1)
    );
    // Over its child still hovers it; away, its own again.
    let c = rect(&mut p, "child");
    p.pointer_move(c.0 + 1., c.1 + 1., 250.).unwrap();
    assert!(near(pixel(&mut p, ground.0, ground.1), [255, 255, 51]));
    p.pointer_move(390., 390., 260.).unwrap();
    assert_eq!(pixel(&mut p, ground.0, ground.1), [0, 255, 0]);
    assert_eq!(pixel(&mut p, border.0, border.1), [0, 0, 0]);
    assert!(!p.host.motion());
}

#[test]
fn a_disabled_node_takes_no_look_and_a_finger_hovers_none() {
    let mut p = boot();
    let off = rect(&mut p, "off");
    let at = (off.0 + 20., off.1 + 20.);
    p.pointer_move(at.0, at.1, 0.).unwrap();
    assert_eq!(pixel(&mut p, at.0, at.1), [0, 255, 0]);
    let b = rect(&mut p, "card");
    p.pointer_move(390., 390., 1.).unwrap();
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(b.0 + 20., b.1 + 30., 2.).unwrap();
    p.pointer_up(b.0 + 20., b.1 + 30., 3.).unwrap();
    p.frame();
    p.clock(200.);
    assert_eq!(
        pixel(&mut p, b.0 + b.2 - 20., b.1 + 30.),
        [0, 255, 0],
        "no hover left behind"
    );
}

/// A look's opacity is the host's, read at every frame, never kept: a
/// transition that starts while a look holds leaves the node's own opacity
/// when the look goes. The agent's hover shows the look too.
#[test]
fn a_looks_opacity_is_never_kept() {
    let mut p = boot();
    let b = rect(&mut p, "card");
    let ground = (b.0 + b.2 - 20., b.1 + 30.);
    let k = p.host().kernel();
    let card = k.node_by_key(k.find_by_test_id("card")[0]).unwrap().id;
    p.hover(card).unwrap();
    assert!(
        near(pixel(&mut p, ground.0, ground.1), [255, 255, 51]),
        "{:?}",
        pixel(&mut p, ground.0, ground.1)
    );
    // Two taps start a scale transition under the hover (the engine's cache takes the node then).
    for t in [0., 200.] {
        p.pointer_down(ground.0, ground.1, t).unwrap();
        p.pointer_up(ground.0, ground.1, t + 10.).unwrap();
        p.frame();
        p.clock(t + 150.);
    }
    p.pointer_move(390., 390., 400.).unwrap();
    p.clock(700.);
    assert_eq!(
        pixel(&mut p, ground.0, ground.1),
        [0, 255, 0],
        "its own opacity, 1, again"
    );
}

#[test]
fn a_step_equal_to_hover_is_kept_when_the_pointer_leaves_between_steps() {
    let plan = crate::test_plan(
        r##"keyframes blink
  from opacity=1
  to opacity=0
component App
  view
    box width=80 height=40 background-color="#ffffff"
      box testId="caret" width=20 height=20 background-color="#000000" animation="blink 1s steps(2) infinite"
        :hover
          opacity = 0.5
"##,
    );
    let (mut p, error) = Presenter::boot_with(
        &plan,
        (),
        (80., 40.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none());
    assert_eq!(pixel(&mut p, 10., 10.), [0, 0, 0]);
    p.pointer_move(10., 10., 0.).unwrap();
    assert!(near(pixel(&mut p, 10., 10.), [128, 128, 128]));
    p.tick(500.);
    p.frame();
    p.pointer_move(60., 30., 750.).unwrap();
    // No animation tick on pointer leave: the held step must already be kept.
    assert!(near(pixel(&mut p, 10., 10.), [128, 128, 128]));
}

/// A row a look clears (`unset`) is CSS's initial value: a transparent
/// background shows the page.
#[test]
fn a_looks_clear_is_the_initial_value() {
    let mut p = boot();
    let c = rect(&mut p, "clears");
    let at = (c.0 + 20., c.1 + 20.);
    assert_eq!(pixel(&mut p, at.0, at.1), [0, 255, 0]);
    p.pointer_move(at.0, at.1, 0.).unwrap();
    assert_eq!(pixel(&mut p, at.0, at.1), [255, 255, 255]);
}

/// A `:focus-visible` look shows where the focus's ring would: not after a
/// press, and once a key is pressed.
#[test]
fn a_focus_look_shows_with_the_ring() {
    let mut p = boot();
    let f = rect(&mut p, "focused");
    let at = (f.0 + 20., f.1 + 20.);
    p.pointer_down(at.0, at.1, 0.).unwrap();
    p.pointer_up(at.0, at.1, 10.).unwrap();
    p.pointer_move(390., 390., 20.).unwrap();
    p.clock(200.);
    let pressed = pixel(&mut p, at.0, at.1);
    assert_ne!(pressed, [255, 0, 255], "a press's focus shows neither");
    p.key_down("ArrowDown", 210.);
    p.clock(400.);
    assert_eq!(
        pixel(&mut p, at.0, at.1),
        [255, 0, 255],
        "a key shows the ring, and the look"
    );
}

#[test]
fn a_target_appearing_during_a_stationary_press_is_painted() {
    let src = APP
        .replace(
            "background-color = \"#0000ff\"",
            "background-color = (presses > 0 ? \"#0000ff\" : none)",
        )
        .replace("opacity = 0.5", "opacity = (presses > 0 ? 0.5 : none)");
    let mut p = boot_with(&src);
    let b = rect(&mut p, "card");
    let (x, y) = (b.0 + b.2 - 20., b.1 + 30.);
    p.pointer_move(x, y, 0.).unwrap();
    assert!(p.pointer_down(x, y, 0.).unwrap());
    p.clock(120.);
    let k = p.host.kernel();
    let id = k.node_by_key(k.find_by_test_id("card")[0]).unwrap().id;
    assert_eq!(p.host.dispatch_at(id, Event::Press, 120.), None);
    assert_eq!(p.after_commit(), None);
    p.clock(240.);
    assert!(
        near(pixel(&mut p, x, y), [127, 127, 255]),
        "{:?}",
        pixel(&mut p, x, y)
    );
    p.pointer_up(x, y, 240.).unwrap();
    p.clock(360.);
    assert!(
        near(pixel(&mut p, x, y), [255, 255, 51]),
        "{:?}",
        pixel(&mut p, x, y)
    );
}

#[test]
fn hover_scale_moves_paint_and_hits_without_moving_layout() {
    let source = r##"component App
  state presses = 0
  action go
    presses = presses + 1
  view
    column padding=50 width=400 height=400
      box testId="card" press=go width=100 height=100 background-color="#ff0000" transition="scale 150ms linear"
        :hover
          scale=1.2
"##;
    let mut p = boot_with(source);
    let k = p.host().kernel();
    let card = k.node_by_key(k.find_by_test_id("card")[0]).unwrap().id;
    let frame = p.host.kernel().node(card).unwrap().frame;
    p.pointer_move(100., 100., 0.).unwrap();
    p.clock(75.);
    assert!((p.host.presented(card).scale.0 - 1.1).abs() < 1e-5);
    assert_eq!(p.host.kernel().node(card).unwrap().frame, frame);
    p.clock(150.);
    assert_eq!(
        p.hit(45., 100.),
        Some(card),
        "the grown paint is the hit target"
    );
    assert_eq!(pixel(&mut p, 45., 100.), [255, 0, 0]);
    p.pointer_move(390., 390., 150.).unwrap();
    p.clock(300.);
    assert!((p.host.presented(card).scale.0 - 1.).abs() < 1e-5);
    assert_ne!(p.hit(45., 100.), Some(card));
}

/// A `:hover` look's `scale` (issue #151's icon button): it stands in for
/// the node's own while the pointer is over it, moved there and back by the
/// node's own `transition` for `scale`, with no layout; a press multiplies
/// onto it. With no transition it snaps.
#[test]
fn a_hover_scale_moves_on_the_nodes_transition_and_lays_nothing_out() {
    let src = r##"component App
  state n = 0
  action go
    n = n + 1
  view
    column width=400 height=400
      box press=go width=100 height=40 scale=1 transition="scale 150ms linear" -exact-press-scale=0.5 testId="eased"
        :hover
          scale = 1.2
      box width=100 height=40 testId="snaps"
        :hover
          scale = 2
"##;
    let mut p = boot_with(src);
    let shown = |p: &Presenter<()>, test_id: &str| {
        let k = p.host.kernel();
        let id = k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id;
        p.host.presented(id)
    };
    let (b, below) = (rect(&mut p, "eased"), rect(&mut p, "snaps"));
    let (x, y) = (b.0 + b.2 / 2., b.1 + b.3 / 2.);
    p.pointer_move(x, y, 0.).unwrap();
    assert_eq!(shown(&p, "eased").scale.0, 1.);
    p.clock(75.);
    assert!((shown(&p, "eased").scale.0 - 1.1).abs() < 1e-4, "halfway");
    assert_eq!(
        rect(&mut p, "snaps"),
        below,
        "the box below stays: no layout"
    );
    p.clock(150.);
    assert!((shown(&p, "eased").scale.0 - 1.2).abs() < 1e-6);
    assert!(!p.host.motion(), "settled");
    // Pressed: the press's factor over the look's scale.
    assert!(p.pointer_down(x, y, 150.).unwrap());
    p.clock(300.);
    let pressed = shown(&p, "eased");
    assert!(
        (pressed.scale.0 * pressed.press - 0.6).abs() < 1e-4,
        "{pressed:?}"
    );
    p.pointer_up(x, y, 300.).unwrap();
    p.clock(450.);
    // Away midway back: from what shows, not from the target.
    p.pointer_move(390., 390., 450.).unwrap();
    p.clock(525.);
    assert!((shown(&p, "eased").scale.0 - 1.1).abs() < 1e-4);
    p.clock(600.);
    assert_eq!(shown(&p, "eased").scale.0, 1.);
    // No transition: at once.
    let s = rect(&mut p, "snaps");
    p.pointer_move(s.0 + 5., s.1 + 5., 600.).unwrap();
    assert_eq!(shown(&p, "snaps").scale.0, 2.);
}

/// Reversing shortening (CSS Transitions 1 §3.1) on a look's scale: leaving
/// 75 ms into a 150 ms hover returns in 75 ms, not 150.
#[test]
fn leaving_a_hover_scale_midway_returns_in_the_time_it_took() {
    let src = r##"component App
  view
    column width=400 height=400
      box width=100 height=40 scale=1 transition="scale 150ms linear" testId="eased"
        :hover
          scale = 1.2
"##;
    let mut p = boot_with(src);
    let k = p.host.kernel();
    let id = k.node_by_key(k.find_by_test_id("eased")[0]).unwrap().id;
    let b = rect(&mut p, "eased");
    p.pointer_move(b.0 + 50., b.1 + 20., 0.).unwrap();
    p.clock(75.);
    assert!((p.host.presented(id).scale.0 - 1.1).abs() < 1e-4);
    p.pointer_move(390., 390., 75.).unwrap();
    p.clock(75. + 37.5);
    let half = p.host.presented(id).scale.0;
    assert!(
        (half - 1.05).abs() < 1e-4,
        "half the way back at half the shortened time: {half}"
    );
    p.clock(150.);
    assert!(
        (p.host.presented(id).scale.0 - 1.).abs() < 1e-5,
        "back by 150 ms, not 225"
    );
}

/// A look's scale may be 0: it animates there and back like any other value.
#[test]
fn a_zero_scale_look_animates() {
    let src = r##"component App
  view
    column width=400 height=400
      box width=100 height=40 scale=1 transition="scale 100ms linear" testId="eased"
        :hover
          scale = 0
"##;
    let mut p = boot_with(src);
    let k = p.host.kernel();
    let id = k.node_by_key(k.find_by_test_id("eased")[0]).unwrap().id;
    let b = rect(&mut p, "eased");
    p.pointer_move(b.0 + 50., b.1 + 20., 0.).unwrap();
    p.clock(50.);
    assert!((p.host.presented(id).scale.0 - 0.5).abs() < 1e-4);
    p.clock(100.);
    assert!(p.host.presented(id).scale.0.abs() < 1e-5);
    p.pointer_move(390., 390., 100.).unwrap();
    p.clock(150.);
    assert!(
        (p.host.presented(id).scale.0 - 0.5).abs() < 1e-4,
        "and back from 0"
    );
}

/// Issue #3623 (LLP 1121 D8, LLP 1115): under the neutral look, a `select`
/// sharing a field style with `input` paints `:hover` and `:focus-visible`
/// border and background looks cleanly on its box.
#[test]
fn neutral_select_paints_hover_and_focus_visible_field_looks() {
    if !crate::presenter::control::range_tests::in_neutral_child() {
        return;
    }
    let src = r##"style Field
  border="1px solid #888888"
  border-radius=8
  :hover
    border-color="#ff0000"
  :focus-visible
    border-color="#00aa00"

component App
  state kind = "a"
  action pick(x: string)
    kind = x
  view
    column width=400 height=400 padding=12 gap=12 background-color="#ffffff"
      input class=Field width=200 height=36 aria-label="Name" testId="name"
      select class=Field width=200 height=36 value=kind change=pick aria-label="Kind" testId="kind"
        option value="a"
          text "A"
        option value="b"
          text "B"
      select width=200 height=36 border-radius=8 value=kind change=pick aria-label="Native" testId="native"
        :hover
          border-color="#ff0000"
          background-color="#ffff00"
        :focus-visible
          border-color="#00aa00"
        option value="a"
          text "A"
      select appearance="none" class=Field width=200 height=36 value=kind change=pick aria-label="Bare" testId="bare"
        option value="a"
          text "A"
      select class=Field outline="none" width=200 height=36 value=kind change=pick aria-label="Unringed" testId="unringed"
        option value="a"
          text "A"
"##;
    let mut p = boot_with(src);
    let rest_select = edge(&mut p, "kind");
    let rest_input = edge(&mut p, "name");
    assert_eq!(rest_select, rest_input);
    assert!(near(rest_select, [136, 136, 136]), "{rest_select:?}");

    // Hover turns both `input` and `select` borders red and restores on leave.
    for id in ["name", "kind"] {
        let r = rect(&mut p, id);
        p.pointer_move(r.0 + r.2 / 2., r.1 + r.3 / 2., 0.).unwrap();
        let hovered = edge(&mut p, id);
        assert!(near(hovered, [255, 0, 0]), "{id} hover border: {hovered:?}");
        p.pointer_move(390., 390., 10.).unwrap();
        assert_eq!(edge(&mut p, id), rest_select);
    }

    // Tab onto the `select` paints its `:focus-visible` green border, and the
    // focus ring outside it; `outline="none"` keeps the border without the ring.
    p.key_down("Tab", 20.);
    p.key_down("Tab", 30.);
    let focused = edge(&mut p, "kind");
    assert!(
        near(focused, [0, 170, 0]),
        "select focus-visible border: {focused:?}"
    );
    assert_ne!(
        outside(&mut p, "kind"),
        [255, 255, 255],
        "focus ring draws outside the authored :focus-visible border"
    );

    // Native neutral `select` (no authored `border`, like #3623's `style Field`):
    // `:hover` overrides neutral border and ground; `:focus-visible` overrides neutral border.
    let n = rect(&mut p, "native");
    let interior = (n.0 + n.2 / 2., n.1 + n.3 / 2.);
    let rest_native_edge = edge(&mut p, "native");
    let rest_native_bg = pixel(&mut p, interior.0, interior.1);
    assert!(!near(rest_native_edge, [255, 0, 0]) && !near(rest_native_bg, [255, 255, 0]));
    p.pointer_move(interior.0, interior.1, 40.).unwrap();
    assert!(
        near(pixel(&mut p, interior.0, interior.1), [255, 255, 0]),
        "hover bg: {:?}",
        pixel(&mut p, interior.0, interior.1)
    );
    assert!(
        near(edge(&mut p, "native"), [255, 0, 0]),
        "hover border: {:?}",
        edge(&mut p, "native")
    );
    p.pointer_move(390., 390., 50.).unwrap();
    assert_eq!(edge(&mut p, "native"), rest_native_edge);
    p.key_down("Tab", 60.);
    assert!(
        near(edge(&mut p, "native"), [0, 170, 0]),
        "native select focus-visible border: {:?}",
        edge(&mut p, "native")
    );
    p.key_down("Tab", 70.);
    assert!(
        near(edge(&mut p, "bare"), [0, 170, 0]),
        "bare select focus-visible border: {:?}",
        edge(&mut p, "bare")
    );
    p.key_down("Tab", 80.);
    assert!(
        near(edge(&mut p, "unringed"), [0, 170, 0]),
        "outline=none select keeps :focus-visible border: {:?}",
        edge(&mut p, "unringed")
    );
    assert_eq!(
        outside(&mut p, "unringed"),
        [255, 255, 255],
        "outline=none suppresses exterior focus ring"
    );
}

/// Under the neutral look a `:focus-visible` look that colours a border
/// keeps the focus ring, drawn just outside the box, also where no side
/// paints that border (#3623's own `style Field` on an `input`);
/// `outline="none"` still takes it off.
#[test]
fn a_focus_look_border_keeps_the_neutral_ring_outside_the_box() {
    if !crate::presenter::control::range_tests::in_neutral_child() {
        return;
    }
    let mut p = boot_with(
        r##"style Field
  border-radius=8
  :focus-visible
    border-color="#00aa00"

component App
  state kind = "a"
  action pick(x: string)
    kind = x
  view
    column width=400 height=400 padding=12 gap=12 background-color="#ffffff"
      input class=Field width=200 height=36 aria-label="Name" testId="input"
      select appearance="none" class=Field width=200 height=36 value=kind change=pick aria-label="Bare" testId="bare"
        option value="a"
          text "A"
      select appearance="none" outline="none" class=Field width=200 height=36 value=kind change=pick aria-label="Unringed" testId="unringed"
        option value="a"
          text "A"
      select appearance="none" border-bottom="1px solid #888888" width=200 height=36 value=kind change=pick aria-label="Top" testId="top"
        :focus-visible
          border-top-color="#ff0000"
        option value="a"
          text "A"
"##,
    );
    for (at, id, ringed) in [
        (10., "input", true),
        (20., "bare", true),
        (30., "unringed", false),
        (40., "top", true),
    ] {
        p.key_down("Tab", at);
        assert_eq!(p.focus(), Some(id_of(&p, id)));
        let ring = outside(&mut p, id);
        assert_eq!(ring != [255, 255, 255], ringed, "{id} ring: {ring:?}");
    }
}

/// A neutral select's ground is under its box's paint: a `:hover` inset
/// shadow shows over it, as over the web's select background.
#[test]
fn a_neutral_selects_inset_hover_shadow_paints_over_its_ground() {
    if !crate::presenter::control::range_tests::in_neutral_child() {
        return;
    }
    let mut p = boot_with(
        r##"component App
  state kind = "a"
  action pick(x: string)
    kind = x
  view
    column width=400 height=400 padding=12 background-color="#ffffff"
      select width=200 height=36 value=kind change=pick aria-label="Kind" testId="kind"
        :hover
          box-shadow="inset 0 0 0 7px #ff0000"
        option value="a"
          text "A"
"##,
    );
    let s = rect(&mut p, "kind");
    let band = (s.0 + s.2 / 2., s.1 + 4.);
    let rest = pixel(&mut p, band.0, band.1);
    assert!(!near(rest, [255, 0, 0]), "{rest:?}");
    p.pointer_move(s.0 + s.2 / 2., s.1 + s.3 / 2., 10.).unwrap();
    let hovered = pixel(&mut p, band.0, band.1);
    assert!(near(hovered, [255, 0, 0]), "inset shadow: {hovered:?}");
    p.pointer_move(390., 390., 20.).unwrap();
    assert_eq!(pixel(&mut p, band.0, band.1), rest);
}

/// An authored border side replaces a neutral select's line on that side
/// only: the other three keep the line, and a `:hover` `border-color`
/// recolours all four.
#[test]
fn a_neutral_selects_line_yields_only_the_sides_the_author_borders() {
    if !crate::presenter::control::range_tests::in_neutral_child() {
        return;
    }
    let mut p = boot_with(
        r##"component App
  state kind = "a"
  action pick(x: string)
    kind = x
  view
    column width=400 height=400 padding=12 background-color="#ffffff"
      select width=200 height=36 border-bottom="3px solid #ff0000" value=kind change=pick aria-label="Kind" testId="kind"
        :hover
          border-color="#0000ff"
        option value="a"
          text "A"
"##,
    );
    let b = rect(&mut p, "kind");
    let ground = pixel(&mut p, b.0 + b.2 / 2., b.1 + b.3 / 2.);
    let sides = [
        ("top", (b.0 + b.2 / 2., b.1)),
        ("left", (b.0, b.1 + b.3 / 2.)),
        ("right", (b.0 + b.2 - 1., b.1 + b.3 / 2.)),
        ("bottom", (b.0 + b.2 / 2., b.1 + b.3 - 1.)),
    ];
    for (name, (x, y)) in &sides[..3] {
        let px = pixel(&mut p, *x, *y);
        assert!(px != [255, 255, 255] && px != ground, "{name} line: {px:?}");
    }
    let (x, y) = sides[3].1;
    assert!(near(pixel(&mut p, x, y), [255, 0, 0]));
    p.pointer_move(b.0 + b.2 / 2., b.1 + b.3 / 2., 10.).unwrap();
    for (name, (x, y)) in sides {
        let px = pixel(&mut p, x, y);
        assert!(near(px, [0, 0, 255]), "hovered {name}: {px:?}");
    }
}

/// A neutral select's line is on its border box whatever its padding, as
/// the web's sheet's `border: 1px solid` is, and each longhand the author
/// writes replaces the sheet's: a width keeps the line's style and colour, a
/// colour its width, and `none` or `0` leave no line for a `:hover`
/// `border-color` to colour.
#[test]
fn a_neutral_selects_line_is_on_its_border_box_unless_the_author_writes_one() {
    if !crate::presenter::control::range_tests::in_neutral_child() {
        return;
    }
    let mut p = boot_with(
        r##"component App
  state kind = "a"
  action pick(x: string)
    kind = x
  view
    column width=400 height=400 padding=12 gap=12 background-color="#ffffff"
      select width=200 height=48 padding=12 value=kind change=pick aria-label="Padded" testId="padded"
        :hover
          border-color="#ff0000"
        option value="a"
          text "A"
      select width=200 height=36 border="none" value=kind change=pick aria-label="None" testId="none"
        :hover
          border-color="#ff0000"
        option value="a"
          text "A"
      select width=200 height=36 border-width=0 value=kind change=pick aria-label="Zero" testId="zero"
        :hover
          border-color="#ff0000"
        option value="a"
          text "A"
      select width=200 height=36 border-width=4 value=kind change=pick aria-label="Wide" testId="wide"
        :hover
          border-color="#ff0000"
        option value="a"
          text "A"
      select width=200 height=36 border-color="#ff00ff" value=kind change=pick aria-label="Magenta" testId="magenta"
        option value="a"
          text "A"
"##,
    );
    let padded = edge(&mut p, "padded");
    assert_ne!(padded, [255, 255, 255], "the line on the border box");
    let magenta = edge(&mut p, "magenta");
    assert!(
        near(magenta, [255, 0, 255]),
        "the author's colour: {magenta:?}"
    );
    let w = rect(&mut p, "wide");
    let inner = (w.0 + w.2 / 2., w.1 + 3.);
    let rest = pixel(&mut p, inner.0, inner.1);
    let ground = pixel(&mut p, w.0 + w.2 / 2., w.1 + w.3 / 2.);
    assert_eq!(rest, edge(&mut p, "wide"), "four points of the line");
    assert_ne!(rest, ground, "the line, not the ground");
    for (at, id, lined) in [
        (10., "padded", true),
        (20., "none", false),
        (30., "zero", false),
        (40., "wide", true),
    ] {
        let r = rect(&mut p, id);
        let rest = edge(&mut p, id);
        p.pointer_move(r.0 + r.2 / 2., r.1 + r.3 / 2., at).unwrap();
        let hovered = edge(&mut p, id);
        assert_eq!(near(hovered, [255, 0, 0]), lined, "{id}: {hovered:?}");
        assert!(lined || hovered == rest, "{id}: {rest:?} to {hovered:?}");
    }
    let hovered = pixel(&mut p, inner.0, inner.1);
    assert!(
        near(hovered, [255, 0, 0]),
        "the wide line hovered: {hovered:?}"
    );
}

/// A look's background follows a neutral field's corners, the look's
/// control radius or the author's, as the line and the ground do.
#[test]
fn a_neutral_selects_look_background_keeps_its_corners() {
    if !crate::presenter::control::range_tests::in_neutral_child() {
        return;
    }
    let mut p = boot_with(
        r##"style Field
  :hover
    background-color="#123456"

component App
  state kind = "a"
  action pick(x: string)
    kind = x
  view
    column width=400 height=400 padding=12 gap=12 background-color="#ffffff"
      select class=Field width=200 height=36 value=kind change=pick aria-label="Kind" testId="kind"
        option value="a"
          text "A"
      select class=Field width=200 height=50 border-radius=25 value=kind change=pick aria-label="Round" testId="round"
        option value="a"
          text "A"
"##,
    );
    for (at, id, inset) in [(10., "kind", 1.), (20., "round", 5.)] {
        let r = rect(&mut p, id);
        let corner = (r.0 + inset, r.1 + inset);
        assert_eq!(pixel(&mut p, corner.0, corner.1), [255, 255, 255], "{id}");
        p.pointer_move(r.0 + r.2 / 2., r.1 + r.3 / 2., at).unwrap();
        let middle = pixel(&mut p, r.0 + r.2 / 2., r.1 + r.3 / 2.);
        assert!(near(middle, [0x12, 0x34, 0x56]), "{id} hovered: {middle:?}");
        let hovered = pixel(&mut p, corner.0, corner.1);
        assert_eq!(hovered, [255, 255, 255], "{id}'s corner hovered");
    }
}

/// A focused field one of whose looks colours a border, the `:hover` one
/// too, has its ring just outside its box, so that colour shows, and the
/// ring stays there as the look comes and goes.
#[test]
fn a_hover_look_border_shows_beside_the_focus_ring() {
    if !crate::presenter::control::range_tests::in_neutral_child() {
        return;
    }
    let mut p = boot_with(
        r##"component App
  state kind = "a"
  action pick(x: string)
    kind = x
  view
    column width=400 height=400 padding=12 background-color="#ffffff"
      select width=200 height=36 value=kind change=pick aria-label="Kind" testId="kind"
        :hover
          border-color="#ff0000"
        :focus-visible
          background-color="#ffee99"
        option value="a"
          text "A"
"##,
    );
    let r = rect(&mut p, "kind");
    p.pointer_move(r.0 + r.2 / 2., r.1 + r.3 / 2., 0.).unwrap();
    p.key_down("Tab", 10.);
    assert_eq!(p.focus(), Some(id_of(&p, "kind")));
    let border = edge(&mut p, "kind");
    assert!(near(border, [255, 0, 0]), "hover border: {border:?}");
    let ring = outside(&mut p, "kind");
    assert_ne!(ring, [255, 255, 255], "the ring");
    p.pointer_move(390., 390., 20.).unwrap();
    assert_eq!(outside(&mut p, "kind"), ring, "the ring where it was");
    let line = edge(&mut p, "kind");
    assert!(
        line != ring && !near(line, [255, 0, 0]),
        "the line: {line:?}"
    );
}

/// Issue #3623 (LLP 1121 D8, LLP 1115): under Material, a native `select`
/// keeps its platform filled field untouched, drops authored `:hover` /
/// `:focus-visible` looks and scale motion, and journals that once per node;
/// `appearance="none"` paints the authored looks with no journal drop.
#[test]
fn material_select_keeps_platform_look_journals_once_and_bare_paints_looks() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let src = r##"component App
  state kind = "a"
  action pick(x: string)
    kind = x
  view
    column width=400 height=400 padding=12 gap=12 background-color="#ffffff"
      select width=200 height=56 value=kind change=pick aria-label="Plain" testId="plain"
        option value="a"
          text "A"
      select width=200 height=56 value=kind change=pick aria-label="Native" testId="native"
        :hover
          background-color="#ffff00"
          border-color="#ff0000"
          scale=1.2
        :focus-visible
          background-color="#00ffff"
          border-color="#00aa00"
        option value="a"
          text "A"
      select width=200 height=40 appearance="none" border="4px solid #000000" background-color="#eeeeee" value=kind change=pick aria-label="Bare" testId="bare"
        :hover
          background-color="#ffff00"
          border-color="#ff0000"
        :focus-visible
          background-color="#00ffff"
          border-color="#00aa00"
        option value="a"
          text "A"
"##;
    let mut p = boot_with(src);
    p.frame();
    let (plain_id, native_id, bare_id) =
        (id_of(&p, "plain"), id_of(&p, "native"), id_of(&p, "bare"));
    let sample = |p: &mut Presenter<()>, name: &str| {
        let r = rect(p, name);
        (
            pixel(p, r.0 + r.2 / 2., r.1 + 12.),
            pixel(p, r.0 + r.2 / 2., r.1),
        )
    };

    // Hovering native Material select matches a plain Material select (no yellow/red look, no scale).
    let pl = rect(&mut p, "plain");
    p.pointer_move(pl.0 + pl.2 / 2., pl.1 + pl.3 / 2., 0.)
        .unwrap();
    let plain_hover = sample(&mut p, "plain");
    let n = rect(&mut p, "native");
    p.pointer_move(n.0 + n.2 / 2., n.1 + n.3 / 2., 10.).unwrap();
    let native_hover = sample(&mut p, "native");
    assert_eq!(native_hover, plain_hover);
    assert!(!near(native_hover.0, [255, 255, 0]));
    assert!(!near(native_hover.1, [255, 0, 0]));
    assert_eq!(p.host.presented(native_id).scale.0, 1.0);
    p.pointer_move(390., 390., 20.).unwrap();

    // Keyboard focus on native Material select matches a plain Material select (no cyan/green look).
    p.key_down("Tab", 30.);
    assert_eq!(p.focus(), Some(plain_id));
    let plain_focus = sample(&mut p, "plain");
    p.key_down("Tab", 40.);
    assert_eq!(p.focus(), Some(native_id));
    let native_focus = sample(&mut p, "native");
    assert_eq!(native_focus, plain_focus);
    assert!(!near(native_focus.0, [0, 255, 255]));
    assert!(!near(native_focus.1, [0, 170, 0]));

    // Journal mentions the dropped look for native once and never for plain or bare.
    let logs: Vec<String> = p.host().runner().journal().map(str::to_owned).collect();
    let native_notes: Vec<_> = logs
        .iter()
        .filter(|l| l.contains(&format!("node #{native_id}:")) && l.contains("Material select"))
        .collect();
    assert_eq!(native_notes.len(), 1, "expected 1 journal note: {logs:?}");
    assert!(
        native_notes[0].contains(":hover, :focus-visible"),
        "{}",
        native_notes[0]
    );
    for other in [plain_id, bare_id] {
        assert!(
            !logs.iter().any(|l| l.contains(&format!("node #{other}:"))),
            "node #{other} must not drop looks: {logs:?}"
        );
    }

    // `appearance="none"` select paints hover and focus-visible looks cleanly.
    let b = rect(&mut p, "bare");
    let b_fill = (b.0 + b.2 / 2., b.1 + b.3 / 2.);
    let b_edge = (b.0 + b.2 / 2., b.1 + 1.);
    p.pointer_move(b_fill.0, b_fill.1, 50.).unwrap();
    assert!(near(pixel(&mut p, b_fill.0, b_fill.1), [255, 255, 0]));
    assert!(near(pixel(&mut p, b_edge.0, b_edge.1), [255, 0, 0]));
    p.pointer_move(390., 390., 60.).unwrap();
    p.key_down("Tab", 70.);
    assert_eq!(p.focus(), Some(bare_id));
    assert!(near(pixel(&mut p, b_fill.0, b_fill.1), [0, 255, 255]));
    assert!(near(pixel(&mut p, b_edge.0, b_edge.1), [0, 170, 0]));
}

/// A commit that switches a Material select between `appearance="none"`
/// and its platform control (a width breakpoint) under a held hover or
/// focus takes its look's scale off, and puts it back, at once.
#[test]
fn a_material_selects_look_scale_follows_its_appearance_breakpoint() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let mut p = boot_with(
        r##"component App
  state kind = "a"
  action pick(x: string)
    kind = x
  view
    column width=400 height=400 padding=12 background-color="#ffffff"
      select width=180 height=48 value=kind change=pick aria-label="Kind" testId="kind"
        @media (min-width: 300px)
          appearance="none"
        :hover
          scale=1.5
        :focus-visible
          scale=1.4
        option value="a"
          text "A"
"##,
    );
    let id = id_of(&p, "kind");
    let r = rect(&mut p, "kind");
    p.pointer_move(r.0 + r.2 / 2., r.1 + r.3 / 2., 0.).unwrap();
    assert_eq!(p.host.presented(id).scale.0, 1.5);
    assert!(p.resize(200., 400.).is_none());
    assert_eq!(p.host.presented(id).scale.0, 1.0, "native: no hover scale");
    assert!(p.resize(400., 400.).is_none());
    assert_eq!(p.host.presented(id).scale.0, 1.5, "bare again: hover scale");
    p.pointer_move(390., 390., 10.).unwrap();
    assert_eq!(p.host.presented(id).scale.0, 1.0);
    p.key_down("Tab", 20.);
    assert_eq!(p.focus(), Some(id));
    assert_eq!(p.host.presented(id).scale.0, 1.4);
    assert!(p.resize(200., 400.).is_none());
    assert_eq!(p.host.presented(id).scale.0, 1.0, "native: no focus scale");
}

/// Each new mount of a Material select journals its dropped looks once,
/// however many selects came and went before it.
#[test]
fn each_mount_of_a_material_select_journals_its_dropped_looks() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let mut p = boot_with(
        r##"component App
  state shown = true
  state kind = "a"
  action flip
    shown = !shown
  action pick(x: string)
    kind = x
  view
    column width=400 height=200 padding=12 background-color="#ffffff"
      button "Flip" press=flip testId="flip"
      if shown
        select width=200 height=56 value=kind change=pick aria-label="Kind" testId="kind"
          :hover
            border-color="#ff0000"
          option value="a"
            text "A"
"##,
    );
    let flip = id_of(&p, "flip");
    let notes = |p: &Presenter<()>| {
        let journal = p.host().runner().journal();
        journal.filter(|l| l.contains("Material select")).count()
    };
    p.frame();
    assert_eq!(notes(&p), 1);
    p.frame();
    assert_eq!(notes(&p), 1, "one note a mount, not a paint");
    // No number of earlier mounts silences a new one.
    for mount in 2..=260 {
        p.tap(flip).unwrap();
        p.frame();
        p.tap(flip).unwrap();
        p.frame();
        assert_eq!(notes(&p), mount, "mount {mount}");
    }
}
