use super::*;
use exact_runner::{DataError, Value};

#[derive(Default)]
struct NoData;
impl DataSource for NoData {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}

/// A 320 by 220 port (300 by 200 and 10 of padding) zooming a 200 by 150
/// child with a 5 margin. The `scroll` handler mirrors the zoom back into
/// what `scrollZoom` reads, as the gallery's viewer does.
const APP: &str = r#"component App
  state zoom = 1
  state high = 4
  state left = 0
  state scrolls = 0
  state ends = 0
  state presses = 0
  state last = 0
  action zoomTo(value: number)
    zoom = value
  action detail
    zoom = 2
    left = 110
  action narrow
    high = 2
  action zoomed(x: number, y: number, e: ScrollEvent)
    scrolls = scrolls + 1
    last = e.scrollZoom
    zoom = e.scrollZoom
    left = x
  action ended
    ends = ends + 1
  action pressed
    presses = presses + 1
  view
    column
      button "Two" press=zoomTo(2) testId="two"
      button "Detail" press=detail testId="detail"
      button "Narrow" press=narrow testId="narrow"
      button "Four" press=zoomTo(4) testId="four"
      scroll testId="port" width=300 height=200 padding=10 -exact-max-zoom=high scrollZoom=zoom scrollLeft=left scroll=zoomed scrollend=ended
        box testId="child" width=200 height=150 margin=5 press=pressed
"#;

fn boot() -> Presenter<NoData> {
    boot_source(APP)
}

fn boot_source(source: &str) -> Presenter<NoData> {
    let (p, error) = Presenter::boot_with(
        &contract::compile(source).unwrap().encode(),
        NoData,
        (400., 500.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert_eq!(error, None);
    p
}

fn named(p: &Presenter<NoData>, name: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

fn number(p: &Presenter<NoData>, name: &str) -> f64 {
    match p.host.runner().slot(name).unwrap() {
        Value::Number(n) => *n,
        value => panic!("{name}: {value:?}"),
    }
}

fn press(p: &mut Presenter<NoData>, name: &str) {
    let id = named(p, name);
    assert_eq!(p.host.dispatch_at(id, Event::Press, p.host.now()), None);
    assert_eq!(p.after_commit(), None);
    settle(p);
}

/// Frames presented and what they owe delivered: a write's `scroll`
/// reports once its offset is shown.
fn settle(p: &mut Presenter<NoData>) {
    for _ in 0..8 {
        assert_eq!(p.pump(p.host.now()), None);
        if p.dirty() {
            let _ = p.frame();
        }
    }
}

fn zoom(p: &Presenter<NoData>) -> f64 {
    p.reported_zoom(named(p, "port"))
}

/// The child's drawn box.
fn child(p: &mut Presenter<NoData>) -> Rect4 {
    let id = named(p, "child");
    p.rect_of(id).unwrap()
}

fn port(p: &mut Presenter<NoData>) -> Rect4 {
    let id = named(p, "port");
    p.rect_of(id).unwrap()
}

fn close(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
}

#[test]
fn the_child_is_centred_by_half_the_slack_and_scaled_with_its_extent() {
    let mut p = boot();
    let (port, c) = (port(&mut p), child(&mut p));
    // At 1 the content is 230 by 180 of a 320 by 220 port: centred.
    assert!(close((c.0 - port.0, c.1 - port.1), (15. + 45., 15. + 20.)));
    assert!(close((c.2, c.3), (200., 150.)));
    press(&mut p, "two");
    let c = child(&mut p);
    assert_eq!(zoom(&p), 2.);
    assert!(close((c.2, c.3), (400., 300.)));
    // The extent is the padding and the margins around the scaled child,
    // unscaled: 430 by 330.
    let id = named(&p, "port");
    let travel = p.scroll_range(id, &BTreeMap::new());
    assert!(close(travel, (110., 110.)));
}

#[test]
fn a_write_zooms_about_the_ports_centre() {
    let mut p = boot();
    let id = named(&p, "port");
    let port = port(&mut p);
    let centre = (port.0 + 160., port.1 + 110.);
    // The child's centre is under the port's centre at 1, and stays there.
    let c = child(&mut p);
    assert!(close((c.0 + c.2 / 2., c.1 + c.3 / 2.), centre));
    press(&mut p, "two");
    assert!(close(p.scroll_of(id), (55., 55.)));
    let c = child(&mut p);
    assert!(close((c.0 + c.2 / 2., c.1 + c.3 / 2.), centre));
    assert_eq!(number(&p, "last"), 2.);
}

#[test]
fn control_wheel_zooms_about_the_pointer_and_the_mirror_moves_nothing() {
    let mut p = boot();
    let id = named(&p, "port");
    let c = child(&mut p);
    // A point a quarter of the way into the child.
    let at = (c.0 + 50., c.1 + 37.5);
    p.hold_modifier("ControlLeft", true);
    p.wheel_at(at.0, at.1, 0., -100. * 2f32.ln());
    p.hold_modifier("ControlLeft", false);
    settle(&mut p);
    assert!((zoom(&p) - 2.).abs() < 1e-4);
    let c = child(&mut p);
    assert!(close((c.0 + 100., c.1 + 75.), at));
    // The handler wrote the zoom back: an echo, which moves nothing.
    assert!((number(&p, "zoom") - zoom(&p)).abs() < 1e-6);
    let offset = p.scroll_of(id);
    settle(&mut p);
    assert_eq!(p.scroll_of(id), offset);
    // Without `ctrl` the wheel scrolls, as before.
    p.wheel_at(at.0, at.1, 0., 20.);
    assert!(close(p.scroll_of(id), (offset.0, offset.1 + 20.)));
    assert!((zoom(&p) - 2.).abs() < 1e-4);
}

#[test]
fn a_pinch_holds_a_write_and_ends_in_one_scrollend() {
    let mut p = boot();
    let id = named(&p, "port");
    let port = port(&mut p);
    let centre = (port.0 + 160., port.1 + 110.);
    assert_eq!(p.clock(10.), (10., None));
    p.zoom_pinch_began(id);
    p.zoom_pinched(id, 1.25, centre, centre);
    p.zoom_pinched(id, 1.2, centre, (centre.0, centre.1 - 10.));
    settle(&mut p);
    assert!((zoom(&p) - 1.5).abs() < 1e-4);
    assert!(number(&p, "scrolls") >= 2.);
    // The pinch moved the content with the fingers: 10 up.
    let c = child(&mut p);
    assert!(close((c.0 + c.2 / 2., c.1 + c.3 / 2. + 10.), centre));
    // A write during the pinch waits for its end.
    press(&mut p, "two");
    assert!((zoom(&p) - 1.5).abs() < 1e-4);
    assert_eq!(p.clock(500.), (500., None));
    assert_eq!(number(&p, "ends"), 0.);
    p.zoom_pinch_ended(id);
    assert_eq!(p.after_commit(), None);
    assert_eq!(zoom(&p), 2.);
    assert_eq!(p.clock(1000.), (1000., None));
    assert_eq!(number(&p, "ends"), 1.);
}

#[test]
fn a_write_after_the_gesture_rests_is_not_an_echo() {
    let mut p = boot();
    let id = named(&p, "port");
    let port = port(&mut p);
    let centre = (port.0 + 160., port.1 + 110.);
    p.zoom_pinch_began(id);
    p.zoom_pinched(id, 2., centre, centre);
    p.zoom_pinched(id, 0.75, centre, centre);
    p.zoom_pinch_ended(id);
    settle(&mut p);
    assert!((zoom(&p) - 1.5).abs() < 1e-4);
    assert!((number(&p, "zoom") - 1.5).abs() < 1e-4);
    // 2 was reported during the pinch, but the pinch has rested.
    press(&mut p, "two");
    assert_eq!(zoom(&p), 2.);
}

#[test]
fn zoom_and_offset_written_together_are_one_move() {
    let mut p = boot();
    let id = named(&p, "port");
    press(&mut p, "detail");
    assert_eq!(zoom(&p), 2.);
    // The offset lands in the new zoom's coordinates: the far left edge.
    assert_eq!(p.scroll_of(id).0, 110.);
}

#[test]
fn a_narrowed_range_clamps_the_zoom() {
    let mut p = boot();
    press(&mut p, "four");
    assert_eq!(zoom(&p), 4.);
    press(&mut p, "narrow");
    assert_eq!(zoom(&p), 2.);
    assert_eq!(number(&p, "zoom"), 2.);
}

#[test]
fn a_touch_double_tap_zooms_and_a_single_tap_presses_late() {
    let mut p = boot();
    p.set_pointer_kind(PointerKind::Touch);
    let c = child(&mut p);
    let at = (c.0 + 120., c.1 + 90.);
    let tap = |p: &mut Presenter<NoData>, t: f64| {
        assert_eq!(p.clock(t), (t, None));
        p.pointer_down(at.0, at.1, t).unwrap();
        p.pointer_up(at.0, at.1, t + 50.).unwrap();
        settle(p);
    };
    // One tap presses once no second can come.
    tap(&mut p, 100.);
    assert_eq!(number(&p, "presses"), 0.);
    assert_eq!(p.clock(500.), (500., None));
    assert_eq!(number(&p, "presses"), 1.);
    // Two zoom about the tap, and press nothing.
    tap(&mut p, 1000.);
    tap(&mut p, 1200.);
    assert_eq!(zoom(&p), 2.);
    let zoomed = child(&mut p);
    assert!(close((zoomed.0 + 240., zoomed.1 + 180.), at));
    assert_eq!(p.clock(2000.), (2000., None));
    assert_eq!(number(&p, "presses"), 1.);
    // Two more return to the minimum.
    tap(&mut p, 3000.);
    tap(&mut p, 3200.);
    assert_eq!(zoom(&p), 1.);
    assert_eq!(p.clock(4000.), (4000., None));
    assert_eq!(number(&p, "presses"), 1.);
}

#[test]
fn a_mouse_press_never_waits() {
    let mut p = boot();
    let c = child(&mut p);
    assert_eq!(p.clock(100.), (100., None));
    p.pointer_down(c.0 + 20., c.1 + 20., 100.).unwrap();
    p.pointer_up(c.0 + 20., c.1 + 20., 150.).unwrap();
    assert_eq!(number(&p, "presses"), 1.);
}

#[test]
fn the_zoomed_child_is_hit_where_it_is_drawn() {
    let mut p = boot();
    let child_id = named(&p, "child");
    let port_id = named(&p, "port");
    let c = child(&mut p);
    // Left of the child at 1: the port.
    let beside = (c.0 - 20., c.1 + 20.);
    assert_eq!(p.hit(beside.0, beside.1), Some(port_id));
    press(&mut p, "two");
    assert_eq!(p.hit(beside.0, beside.1), Some(child_id));
}

#[test]
fn a_smooth_write_animates_on_the_displays_clock_and_ends_once() {
    let source = APP.replace(
        "scrollend=ended",
        "scrollend=ended scroll-behavior=\"smooth\"",
    );
    let (mut p, error) = Presenter::boot_with(
        &contract::compile(&source).unwrap().encode(),
        NoData,
        (400., 500.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert_eq!(error, None);
    let wall = std::rc::Rc::new(std::cell::Cell::new(0.0));
    let read = wall.clone();
    p.set_live_clock(Some(std::rc::Rc::new(move || read.get())));
    let frame = |p: &mut Presenter<NoData>, at: f64| {
        wall.set(at);
        p.tick(at);
        assert_eq!(p.advance(at), None);
        if p.dirty() {
            let _ = p.frame();
        }
    };
    frame(&mut p, 0.);
    let id = named(&p, "two");
    assert_eq!(p.host.dispatch_at(id, Event::Press, 0.), None);
    assert_eq!(p.after_commit(), None);
    assert_eq!(zoom(&p), 1.);
    assert!(p.needs_animation_frame());
    frame(&mut p, 150.);
    let middle = zoom(&p);
    assert!(middle > 1. && middle < 2., "{middle}");
    assert_eq!(number(&p, "ends"), 0.);
    frame(&mut p, 300.);
    assert_eq!(zoom(&p), 2.);
    frame(&mut p, 316.);
    frame(&mut p, 500.);
    assert_eq!(number(&p, "ends"), 1.);
    assert!(!p.needs_animation_frame());
    // The mirrored zooms the animation reported moved nothing back.
    assert_eq!(number(&p, "zoom"), 2.);
}

#[test]
fn a_touch_on_a_zoomable_scroller_with_no_travel_names_it_to_the_reader() {
    let mut p = boot();
    let id = named(&p, "port");
    let c = child(&mut p);
    let words = p.reader_under(c.0 + 20., c.1 + 20., 1.);
    // One scroller under the touch: the port, on neither axis, zooming and
    // zoomed by a double tap there.
    assert_eq!(words[1], 1);
    assert_eq!(words[3], id as i32);
    assert_eq!(words[4] & (1 | 2 | 256 | 512), 256 | 512);
}

const PHOTO: &str = r#"component App
  state zoom = 1
  state releases = 0
  state velocity = 0
  action geometry(w: number, h: number, pw: number, ph: number)
    zoom = zoom
  action release(x: number, y: number, s: number, vx: number, vy: number, vs: number)
    zoom = s
    velocity = vs
    releases = releases + 1
  view
    box width=300 height=300 overflow="hidden" box-sizing="border-box"
      box id="image" width="100%" height="100%" box-sizing="border-box" translate="0px 0px" scale=1
        box transformDragFor="image" transformgeometry=geometry transformrelease=release touch-action="none" width=300 height=300 testId="photo"
"#;

fn paired_photo() -> Presenter<NoData> {
    let mut p = boot_source(PHOTO);
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(100., 100., 0.).unwrap();
    assert!(p
        .begin_transform_pinch((1, (100., 100.)), 2, (200., 100.), 0.)
        .unwrap());
    p
}

#[test]
fn stationary_fingers_release_nothing_in_either_order() {
    for up in [[1, 2], [2, 1]] {
        let mut p = paired_photo();
        for id in up {
            p.transform_finger((id, (id as f32 * 100., 100.)), None, 1, 0., 20.)
                .unwrap();
        }
        assert_eq!(number(&p, "releases"), 0.);
    }
}

/// [`PHOTO`] at `pan-y` in a list 150 high.
fn listed_photo() -> String {
    PHOTO
        .replace("touch-action=\"none\"", "touch-action=\"pan-y\"")
        .replace(
            "  view\n",
            "  view\n    scroll width=300 height=150 testId=\"port\"\n",
        )
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("box ") {
                format!("  {line}")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_two_finger_pan_y_leaves_the_vertical_scroller_its_axis() {
    let src = listed_photo();
    // Windows reports one pointer at a time. A planted finger and a moving
    // finger change the span even when the moving finger travels along the scroll axis.
    let mut p = boot_source(&src);
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(100., 60., 0.).unwrap();
    assert!(p
        .begin_transform_pinch((1, (100., 60.)), 2, (100., 100.), 0.)
        .unwrap());
    for y in [115., 140.] {
        p.transform_finger((2, (100., y)), None, 2, y as f64, y as f64)
            .unwrap();
    }
    p.transform_finger((2, (100., 140.)), None, 1, 150., 150.)
        .unwrap();
    p.transform_finger((1, (100., 60.)), None, 1, 155., 155.)
        .unwrap();
    assert_eq!(number(&p, "releases"), 1.);
    assert_eq!(number(&p, "zoom"), 2.);

    for ids in [[1, 2], [2, 1]] {
        let mut p = boot_source(&src);
        p.set_pointer_kind(PointerKind::Touch);
        let under = p.scrollers_at(100., 100.);
        assert!(under.chain.iter().any(|s| s.axes.1));
        assert!(!under.claims.intersects(PanSet::Y));
        p.pointer_down(100., 100., 0.).unwrap();
        assert!(p
            .begin_transform_pinch((1, (100., 100.)), 2, (200., 100.), 0.)
            .unwrap());
        p.transform_finger((2, (200., 80.)), Some((1, (100., 80.))), 2, 20., 20.)
            .unwrap();
        for id in ids {
            p.transform_finger((id, (id as f32 * 100., 80.)), None, 1, 30., 30.)
                .unwrap();
        }
        assert_eq!(number(&p, "releases"), 0.);
        assert!(p.scroll_of(named(&p, "port")).1 > 0.);
    }

    // Directional `pan-down`: upward two-finger drag (dy < 0, physical DOWN) scrolls the list,
    // while downward two-finger drag (dy > 0, physical UP) stays with the transform hold.
    let pan_down = listed_photo().replace("touch-action=\"pan-y\"", "touch-action=\"pan-down\"");
    let mut p = boot_source(&pan_down);
    p.set_pointer_kind(PointerKind::Touch);
    assert_eq!(
        p.scrollers_at(100., 100.).claims,
        PanSet::X.union(PanSet::UP)
    );
    p.pointer_down(100., 100., 0.).unwrap();
    assert!(p
        .begin_transform_pinch((1, (100., 100.)), 2, (200., 100.), 0.)
        .unwrap());
    p.transform_finger((2, (200., 80.)), Some((1, (100., 80.))), 2, 20., 20.)
        .unwrap();
    p.transform_finger((2, (200., 80.)), None, 1, 30., 30.)
        .unwrap();
    p.transform_finger((1, (100., 80.)), None, 1, 30., 30.)
        .unwrap();
    assert_eq!(number(&p, "releases"), 0.);
    assert!(p.scroll_of(named(&p, "port")).1 > 0.);

    let mut p = boot_source(&pan_down);
    p.set_pointer_kind(PointerKind::Touch);
    p.scroll_to(named(&p, "port"), (0., 40.)).unwrap();
    p.pointer_down(100., 60., 0.).unwrap();
    assert!(p
        .begin_transform_pinch((1, (100., 60.)), 2, (200., 60.), 0.)
        .unwrap());
    p.transform_finger((2, (200., 90.)), Some((1, (100., 90.))), 2, 20., 20.)
        .unwrap();
    p.transform_finger((2, (200., 90.)), None, 1, 30., 30.)
        .unwrap();
    p.transform_finger((1, (100., 90.)), None, 1, 30., 30.)
        .unwrap();
    assert_eq!(number(&p, "releases"), 1.);
    assert_eq!(p.scroll_of(named(&p, "port")).1, 40.);
}

/// The reader's own finger, as `CanvasHost` names it.
const OWN: u64 = u64::MAX;

/// What `note_pair` kept for the reader after a sample, at `scale`.
fn noted(p: &mut Presenter<NoData>, scale: f32) -> Option<Vec<i32>> {
    p.note_pair(scale);
    p.take_pair()
}

/// The pair of fingers down on [`listed_photo`] at (100, 60) and (200, 60),
/// the second the reader's 4.
fn listed_pair() -> Presenter<NoData> {
    let mut p = boot_source(&listed_photo());
    p.set_shell_taps();
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(100., 60., 0.).unwrap();
    assert!(p
        .begin_transform_pinch((OWN, (100., 60.)), 4, (200., 60.), 0.)
        .unwrap());
    assert_eq!(noted(&mut p, 1.), None);
    p
}

#[test]
fn the_reader_hears_the_sample_where_a_pair_became_a_scroll_and_its_travel() {
    // Three pixels a point, as the reader's 3x screen sends them: 110 px to 86 px is 8.000002 points in f32, past
    // a slop of 8 points that 24 px exactly would not pass.
    let at = |px: f32| px / 3.;
    let mut p = boot_source(&listed_photo());
    p.set_shell_taps();
    p.set_pointer_kind(PointerKind::Touch);
    p.slop = 8.;
    p.pointer_down(at(150.), at(110.), 0.).unwrap();
    assert!(p
        .begin_transform_pinch((OWN, (at(150.), at(110.))), 4, (at(450.), at(110.)), 0.)
        .unwrap());
    assert_eq!(noted(&mut p, 3.), None);
    for (y, ms) in [(98., 20), (86., 30)] {
        p.transform_finger(
            (4, (at(450.), at(y))),
            Some((OWN, (at(150.), at(y)))),
            2,
            0.,
            ms as f64,
        )
        .unwrap();
        if y == 98. {
            assert_eq!(noted(&mut p, 3.), None);
        }
    }
    let w = noted(&mut p, 3.).unwrap();
    assert_eq!(&w[..2], &[2, 1]);
    assert!((f32::from_bits(w[2] as u32) + 24.).abs() < 0.001);
    assert_eq!(&w[3..5], &[-1, 4]);
    // The list's own words follow, so a reader that never heard it can drag it.
    assert_eq!(w.len(), 5 + 11);
    assert_eq!(w[5], named(&p, "port") as i32);
    assert!(p.contact_position().is_none());
    // Told once.
    assert_eq!(p.take_pair(), None);
}

#[test]
fn the_reader_hears_a_pair_become_the_transform_or_exact2_let_go() {
    // A spread is the transform's.
    let mut p = listed_pair();
    p.transform_finger((4, (240., 60.)), None, 2, 0., 20.)
        .unwrap();
    assert_eq!(noted(&mut p, 1.).unwrap(), [1]);

    // A finger joining a drag the transform already holds makes it the transform's at once.
    let mut p = boot_source(PHOTO);
    p.set_shell_taps();
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(100., 100., 0.).unwrap();
    p.pointer_move(130., 100., 10.).unwrap();
    p.pointer_move(100., 100., 20.).unwrap();
    assert!(p
        .begin_transform_pinch((OWN, (100., 100.)), 4, (200., 100.), 30.)
        .unwrap());
    assert_eq!(noted(&mut p, 1.).unwrap(), [1]);

    // Both fingers lift before the pair moved: exact2 lets go, and the reader decides alone.
    let mut p = listed_pair();
    p.transform_finger((4, (200., 60.)), None, 1, 0., 20.)
        .unwrap();
    assert_eq!(noted(&mut p, 1.), None);
    p.transform_finger((OWN, (100., 60.)), None, 1, 0., 30.)
        .unwrap();
    assert_eq!(noted(&mut p, 1.).unwrap(), [0]);
    assert!(!p.waits_on_pair());

    // A finger exact2 pairs nothing with, where it keeps the touch.
    let mut p = boot_source(PHOTO);
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(100., 100., 0.).unwrap();
    assert_eq!(noted(&mut p, 1.).unwrap(), [3]);
}

#[test]
fn a_transform_its_last_lift_begins_and_ends_is_the_transforms() {
    // The pair turns about its midpoint, which stays: within the slop, no
    // travel, and the span grows less than it.
    let mut p = listed_pair();
    p.transform_finger((OWN, (100., 50.)), None, 2, 0., 10.)
        .unwrap();
    p.transform_finger((4, (200., 70.)), Some((OWN, (100., 50.))), 2, 0., 10.)
        .unwrap();
    p.transform_finger((4, (200., 70.)), None, 1, 0., 20.)
        .unwrap();
    assert_eq!(noted(&mut p, 1.), None);
    // The finger left goes sideways with its lift, which the photo claims.
    p.transform_finger((OWN, (140., 50.)), None, 1, 0., 30.)
        .unwrap();
    assert!(p.contact_position().is_none());
    assert_eq!(noted(&mut p, 1.).unwrap(), [1]);
}

#[test]
fn a_pair_whose_contact_a_commit_retires_is_told_at_its_next_sample() {
    // The handle goes while the pair is undecided, and the list stays.
    let src = listed_photo()
        .replace(
            "  state zoom = 1\n",
            "  state zoom = 1\n  state on = true\n  action off\n    on = false\n",
        )
        .replace(
            "          box transformDragFor",
            "          if on\n            box transformDragFor",
        )
        + "\n      button \"Off\" press=off testId=\"off\"";
    let mut p = boot_source(&src);
    p.set_shell_taps();
    p.set_pointer_kind(PointerKind::Touch);
    let photo = p.rect_of(named(&p, "photo")).unwrap();
    let (x, y) = (photo.0 + 10., photo.1 + 10.);
    p.pointer_down(x, y, 0.).unwrap();
    assert!(p
        .begin_transform_pinch((OWN, (x, y)), 4, (x + 100., y), 0.)
        .unwrap());
    assert_eq!(noted(&mut p, 1.), None);
    press(&mut p, "off");
    assert!(p.contact_position().is_none());
    // The reader still waits, and its next sample, whatever it is, hears that exact2 let go.
    assert!(p.waits_on_pair());
    assert_eq!(noted(&mut p, 1.).unwrap(), [0]);
}

#[test]
fn a_second_finger_on_a_pressable_child_of_the_photo_is_no_pair() {
    let src = PHOTO.replace(
        "testId=\"photo\"",
        "testId=\"photo\"\n          box press=release(0, 0, 1, 0, 0, 0) width=60 height=60",
    );
    let mut p = boot_source(&src);
    p.set_shell_taps();
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(200., 200., 0.).unwrap();
    // The finger lands on the button: exact2 pairs nothing, and the reader's host cancels the touch.
    assert!(!p
        .begin_transform_pinch((OWN, (200., 200.)), 4, (20., 20.), 10.)
        .unwrap());
    p.pointer_cancel(10.).unwrap();
    assert_eq!(noted(&mut p, 1.).unwrap(), [0]);
}

#[test]
fn spread_delivered_on_pointer_up_counts_as_motion() {
    let mut p = paired_photo();
    p.transform_finger((2, (260., 100.)), None, 1, 30., 30.)
        .unwrap();
    p.transform_finger((1, (100., 100.)), None, 1, 35., 35.)
        .unwrap();
    assert_eq!(number(&p, "releases"), 1.);
    assert!((number(&p, "zoom") - 1.6).abs() < 0.0001);
}

#[test]
fn a_moving_pinch_keeps_its_scale_velocity_across_either_fingers_lift() {
    for up in [[1, 2], [2, 1]] {
        let mut p = paired_photo();
        for i in 1..=10 {
            p.transform_finger(
                (2, (200. + i as f32 * 10., 100.)),
                None,
                2,
                0.,
                i as f64 * 10.,
            )
            .unwrap();
        }
        for (i, id) in up.into_iter().enumerate() {
            let x = if id == 1 { 100. } else { 300. };
            p.transform_finger((id, (x, 100.)), None, 1, 0., 106. + i as f64 * 6.)
                .unwrap();
        }
        assert_eq!(number(&p, "releases"), 1.);
        assert_eq!(number(&p, "zoom"), 2.);
        assert!((number(&p, "velocity") - 10.).abs() < 0.001);
    }
}

#[test]
fn cancelling_a_recognized_photo_pinch_drops_both_holds_without_releasing() {
    let mut p = paired_photo();
    p.transform_finger((2, (230., 100.)), None, 2, 0., 30.)
        .unwrap();
    assert!(p.contact_has_gesture());
    p.transform_finger((1, (100., 100.)), None, 3, 0., 40.)
        .unwrap();
    p.transform_finger((2, (230., 100.)), None, 3, 0., 40.)
        .unwrap();
    assert_eq!(number(&p, "releases"), 0.);
    assert!(p.contact_position().is_none());
    let id = named(&p, "photo");
    p.zoom_tap(&serde_json::json!({"id":id, "pinch":2}))
        .unwrap();
    assert_eq!(number(&p, "releases"), 1.);
}

#[test]
fn driven_touch_pinch_releases_the_photo_at_the_requested_scale() {
    let mut p = boot_source(PHOTO);
    let target = named(&p, "photo");
    let reply = p
        .zoom_tap(&serde_json::json!({"id":target, "pinch":2}))
        .unwrap();
    assert_eq!(number(&p, "zoom"), 2., "{reply}");
    // UIKit's recognized carrier spreads over eight 60 Hz samples.
    let velocity = number(&p, "velocity");
    assert!((velocity - 7.5).abs() < 0.001, "vscale {velocity}");
}

#[test]
fn a_touch_double_tap_presses_twice_then_calls_the_handler() {
    let src = APP
        .replace(
            "presses = presses + 1",
            "presses = presses + 1\n  action doubled\n    presses = presses * 10",
        )
        .replace(
            "margin=5 press=pressed",
            "margin=5 press=pressed dblclick=doubled",
        );
    let mut p = boot_source(&src);
    let target = named(&p, "child");
    let reply = p
        .zoom_tap(&serde_json::json!({"id":target, "touch":true, "dblclick":true}))
        .unwrap();
    assert_eq!(number(&p, "presses"), 20., "{reply}");
    assert_eq!(zoom(&p), 1.);
}

#[test]
fn holding_the_second_tap_past_the_timeout_delivers_no_double_click() {
    let src = PHOTO
        .replace(
            "width=300 height=300 testId",
            "dblclick=doubled width=300 height=300 testId",
        )
        .replace(
            "  view",
            "  action doubled\n    releases = releases + 1\n  view",
        );
    let mut p = boot_source(&src);
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(100., 100., 0.).unwrap();
    p.pointer_up(100., 100., 15.).unwrap();
    p.pointer_down(100., 100., 130.).unwrap();
    p.pointer_up(100., 100., 2150.).unwrap();
    assert_eq!(number(&p, "releases"), 0.);
}

/// `source` booted on a display clock the test keeps: `step(p, at)` moves it
/// to `at` and presents what changed.
fn on_clock(source: &str) -> (Presenter<NoData>, impl Fn(&mut Presenter<NoData>, f64)) {
    let mut p = boot_source(source);
    let wall = std::rc::Rc::new(std::cell::Cell::new(0.0));
    let read = wall.clone();
    p.set_live_clock(Some(std::rc::Rc::new(move || read.get())));
    let step = move |p: &mut Presenter<NoData>, at: f64| {
        wall.set(at);
        p.tick(at);
        assert_eq!(p.advance(at), None);
        if p.dirty() {
            let _ = p.frame();
        }
    };
    step(&mut p, 0.);
    (p, step)
}

/// The reader's finger drags the port 25 across.
fn pan(p: &mut Presenter<NoData>, id: ViewId) {
    p.reader_under(150., 150., 1.);
    assert_eq!(p.reader_drag_began(id), None);
    assert_eq!(p.reader_scrolled(id, (25., 0.), 0), Some((25., 0.)));
}

/// What a `scrollend` adds to `ends` where the host dispatches it.
const ONE_END: f64 = if cfg!(windows) { 0. } else { 1. };

#[test]
fn pan_to_pinch_holds_scrollend_and_pending_zoom_writes_until_pinch_ends() {
    for smooth in [false, true] {
        let mut src = APP
            .replace("state ends = 0", "state ends = 0\n  state dragEnds = 0")
            .replace("scrollend=ended", "scrollend=ended scrolldragend=dragEnded")
            .replace(
                "  action ended\n    ends = ends + 1",
                "  action ended\n    ends = ends + 1\n  action dragEnded(e: ScrollDragEvent)\n    dragEnds = dragEnds + 1",
            );
        if smooth {
            src = src.replace(
                "scroll testId=\"port\"",
                "scroll testId=\"port\" scroll-behavior=\"smooth\"",
            );
        }
        let (mut p, step) = on_clock(&src);
        press(&mut p, "two");
        step(&mut p, 500.);
        step(&mut p, 700.);
        assert_eq!(zoom(&p), 2.);
        let ends_before = number(&p, "ends");
        let id = named(&p, "port");
        pan(&mut p, id);
        p.scroll_end_reader_sampled(id, 750.);
        // A write during the pan is held through the pinch the pan becomes.
        press(&mut p, "four");
        assert_eq!(zoom(&p), 2., "zoom write stays held during pan");

        // Android's handoff: the pinch begins, then the pan ends.
        p.zoom_pinch_began(id);
        assert_eq!(
            p.reader_drag_ended(id, (0., 0.), Some((25., 0.)), false),
            None
        );
        assert_eq!(number(&p, "dragEnds"), 1.);
        step(&mut p, 1200.);
        assert_eq!(
            number(&p, "ends"),
            ends_before,
            "no scrollend on pan->pinch (smooth={smooth})"
        );
        assert_eq!(zoom(&p), 2., "the write stays held (smooth={smooth})");

        p.zoom_pinch_ended(id);
        assert_eq!(p.after_commit(), None);
        step(&mut p, 1300.);
        if smooth {
            // The held write animates: the scroll is not over until it lands.
            assert!(zoom(&p) > 2. && zoom(&p) < 4.);
            assert_eq!(number(&p, "ends"), ends_before);
        }
        step(&mut p, 1600.);
        step(&mut p, 2200.);
        assert_eq!(
            zoom(&p),
            4.,
            "held write applies at the pinch's end (smooth={smooth})"
        );
        assert_eq!(
            number(&p, "ends"),
            ends_before + ONE_END,
            "one scrollend once everything has settled (smooth={smooth})"
        );
    }
}

#[test]
fn a_pans_held_echo_does_not_undo_the_pinch_it_becomes() {
    // The app mirrors nothing the scroll reports, but writes 2 during the pan:
    // the zoom the double tap reported, so the app's echo.
    let (mut p, step) = on_clock(&APP.replace("    zoom = e.scrollZoom\n", ""));
    let id = named(&p, "port");
    let port = port(&mut p);
    assert!(p.zoom_double_tap((port.0 + 5., port.1 + 5.)));
    step(&mut p, 500.);
    step(&mut p, 1000.);
    assert_eq!(zoom(&p), 2.);
    pan(&mut p, id);
    press(&mut p, "two");
    let centre = (port.0 + 160., port.1 + 110.);
    p.zoom_pinch_began(id);
    assert_eq!(p.reader_drag_ended(id, (0., 0.), None, false), None);
    p.zoom_pinched(id, 1.25, centre, centre);
    p.zoom_pinched(id, 1.2, centre, centre);
    p.zoom_pinch_ended(id);
    assert_eq!(p.after_commit(), None);
    step(&mut p, 1500.);
    step(&mut p, 2000.);
    assert!((zoom(&p) - 3.).abs() < 1e-4, "{}", zoom(&p));
}

#[test]
fn a_pinch_whose_scroller_stops_zooming_still_ends_its_scroll() {
    // The pan's `scrolldragend` takes the zoom away and leaves the scroller.
    let src = APP
        .replace("state ends = 0", "state ends = 0\n  state zooms = true")
        .replace(
            "  action ended\n",
            "  action stop(e: ScrollDragEvent)\n    zooms = false\n  action ended\n",
        )
        .replace("-exact-max-zoom=high ", "class=(zooms ? Zooms : none) ")
        .replace("scrollend=ended", "scrollend=ended scrolldragend=stop")
        .replace(
            "component App",
            "style Zooms\n  -exact-max-zoom=4\n\ncomponent App",
        );
    let (mut p, step) = on_clock(&src);
    press(&mut p, "two");
    step(&mut p, 500.);
    assert_eq!(zoom(&p), 2.);
    let ends_before = number(&p, "ends");
    let id = named(&p, "port");
    pan(&mut p, id);
    p.zoom_pinch_began(id);
    assert_eq!(p.reader_drag_ended(id, (0., 0.), None, false), None);
    assert_eq!(zoom(&p), 1., "the scroller no longer zooms");
    p.zoom_pinch_ended(id);
    assert_eq!(p.after_commit(), None);
    step(&mut p, 1000.);
    step(&mut p, 1500.);
    assert_eq!(number(&p, "ends"), ends_before + ONE_END);
}

#[test]
fn frame_tracks_scroll_zoom_for_boxes_and_inline_runs_including_in_scroll_callback() {
    let source = r#"component App
  state zoom = 1
  state cbBox = ""
  state boxFrame = ""
  state runFrame = ""
  action onScroll(x: number, y: number, e: ScrollEvent)
    zoom = e.scrollZoom
    let f = frame("card")
    cbBox = f.unavailable ? "unavailable" : `${f.x} ${f.y} ${f.width} ${f.height}`
  action readFrames
    let fb = frame("card")
    let fr = frame("word")
    boxFrame = fb.unavailable ? "unavailable" : `${fb.x} ${fb.y} ${fb.width} ${fb.height}`
    runFrame = fr.unavailable ? "unavailable" : `${fr.x} ${fr.y} ${fr.width} ${fr.height}`
  action two
    zoom = 2
  view
    column
      button "Read" press=readFrames testId="read"
      button "Two" press=two testId="two"
      scroll testId="port" width=300 height=200 padding=10 -exact-max-zoom=4 scrollZoom=zoom scroll=onScroll
        box id="card" testId="card" width=200 height=150 margin=5
          text width=120 height=20 font-size=16 line-height="20px"
            text "hello" id="word"
"#;
    let parse = |p: &Presenter<NoData>, name: &str| -> [f64; 4] {
        let s = p.host.runner().slot(name).unwrap().as_str().unwrap();
        let v: Vec<f64> = s.split(' ').map(|t| t.parse().unwrap()).collect();
        [v[0], v[1], v[2], v[3]]
    };
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &contract::compile(source).unwrap().encode(),
        NoData,
        (400., 500.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert_eq!(error, None);
    settle(&mut p);

    // At 1x rest, `frame("card")` matches the centred painted box, and `frame("word")` is inside it.
    press(&mut p, "read");
    let painted_card = p.rect_of(named(&p, "card")).unwrap();
    let f1 = parse(&p, "boxFrame");
    let r1 = parse(&p, "runFrame");
    assert!(
        close(
            (f1[0] as f32, f1[1] as f32),
            (painted_card.0, painted_card.1)
        ) && close(
            (f1[2] as f32, f1[3] as f32),
            (painted_card.2, painted_card.3)
        ),
        "1x frame={f1:?} painted={painted_card:?}"
    );
    assert!(
        (r1[0] - f1[0]).abs() < 1.0 && r1[2] > 10.0,
        "1x run={r1:?} card={f1:?}"
    );

    // Pinch to 2x: the `scroll=` callback itself must see updated scroll & zoom in `frame("card")`.
    let id = named(&p, "port");
    let port_rect = p.rect_of(id).unwrap();
    let centre = (port_rect.0 + 160., port_rect.1 + 110.);
    p.zoom_pinch_began(id);
    p.zoom_pinched(id, 2.0, centre, centre);
    let cb = parse(&p, "cbBox");
    assert!(
        (cb[2] - 400.0).abs() < 1.0 && (cb[3] - 300.0).abs() < 1.0,
        "callback frame during pinch must reflect 2x zoom: {cb:?}"
    );
    p.zoom_pinch_ended(id);
    assert_eq!(p.after_commit(), None);
    settle(&mut p);

    press(&mut p, "read");
    let painted_card2 = p.rect_of(named(&p, "card")).unwrap();
    let f2 = parse(&p, "boxFrame");
    let r2 = parse(&p, "runFrame");
    assert!(
        close(
            (f2[0] as f32, f2[1] as f32),
            (painted_card2.0, painted_card2.1)
        ) && close(
            (f2[2] as f32, f2[3] as f32),
            (painted_card2.2, painted_card2.3)
        ),
        "2x frame={f2:?} painted={painted_card2:?}"
    );
    assert!(
        (r2[2] - r1[2] * 2.0).abs() < 0.5 && (r2[3] - r1[3] * 2.0).abs() < 0.5,
        "2x run={r2:?} vs 1x={r1:?}"
    );
}

#[test]
fn frame_of_position_fixed_box_and_inline_run_ignores_intermediate_scroll() {
    let source = r#"component App
  state boxFrame = ""
  state runFrame = ""
  action readFrames
    let fb = frame("pinned")
    let fr = frame("pinned-run")
    boxFrame = fb.unavailable ? "unavailable" : `${fb.x} ${fb.y} ${fb.width} ${fb.height}`
    runFrame = fr.unavailable ? "unavailable" : `${fr.x} ${fr.y} ${fr.width} ${fr.height}`
  view
    column width=400 height=400
      button "Read" press=readFrames testId="read"
      scroll testId="mid" width=300 height=120 overflow-y="auto"
        box width=300 height=600
          box id="pinned" position="fixed" left=20 top=220 width=100 height=40
            text width=100 height=20 font-size=16 line-height="20px"
              text "fixed" id="pinned-run"
"#;
    let parse = |p: &Presenter<NoData>, name: &str| -> [f64; 4] {
        let s = p.host.runner().slot(name).unwrap().as_str().unwrap();
        let v: Vec<f64> = s.split(' ').map(|t| t.parse().unwrap()).collect();
        [v[0], v[1], v[2], v[3]]
    };
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &contract::compile(source).unwrap().encode(),
        NoData,
        (400., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert_eq!(error, None);
    settle(&mut p);

    press(&mut p, "read");
    let before_box = parse(&p, "boxFrame");
    let before_run = parse(&p, "runFrame");
    assert!(
        close((before_box[0] as f32, before_box[1] as f32), (20.0, 220.0)),
        "{before_box:?}"
    );

    let mid = named(&p, "mid");
    p.scroll_to(mid, (0., 180.));
    settle(&mut p);

    press(&mut p, "read");
    let after_box = parse(&p, "boxFrame");
    let after_run = parse(&p, "runFrame");
    assert_eq!(after_box, before_box);
    assert_eq!(after_run, before_run);
}
