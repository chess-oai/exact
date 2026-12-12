//! @ref LLP 1123 D13 — a painted box's reach: its surface and its hits past its border box, its children and what
//! reads its geometry where they were.
use super::super::*;

const APP: &str = r##"component App
  view
    box testId="root" width="100%" height="100%" background-color="#ffffff" position="relative"
      box testId="clip" position="absolute" left=15 top=35 width=300 height=300 overflow="hidden"
        box testId="card" position="absolute" left=5 top=5 width=100 height=60 background-color="#ff0000"
          box testId="child" position="absolute" left=10 top=10 width=20 height=20 background-color="#0000ff"
"##;

fn boot() -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(APP),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    p
}

fn id(p: &Presenter<()>, test_id: &str) -> ViewId {
    let kernel = p.host().kernel();
    kernel
        .node_by_key(kernel.find_by_test_id(test_id)[0])
        .unwrap()
        .id
}

fn pixel(p: &mut Presenter<()>, x: f32, y: f32) -> [u8; 3] {
    let c = p.frame().pixel(x as u32, y as u32).unwrap().demultiply();
    [c.red(), c.green(), c.blue()]
}

const WHITE: [u8; 3] = [255, 255, 255];
const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];

/// The card's border box is (20, 40, 100, 60); reaching 10, 5, 15 and 20 (top right bottom left) it paints and takes
/// hits over (0, 30, 125, 85), inside its ancestor's clip, which begins at (15, 35).
#[test]
fn a_reaching_box_paints_and_takes_hits_past_its_border_box() {
    let mut p = boot();
    let (card, child, root) = (id(&p, "card"), id(&p, "child"), id(&p, "root"));
    let still = p.still();
    let empty = p.frame().data().to_vec();
    assert_eq!(pixel(&mut p, 17., 37.), WHITE);
    assert_eq!(p.hit(17., 37.), Some(id(&p, "clip")));
    assert!(p.set_box_reach(card, Some([10., 5., 15., 20.])));
    assert!(
        !p.set_box_reach(card, Some([10., 5., 15., 20.])),
        "the same reach is no change"
    );
    assert!(
        p.still() != still,
        "a frame that only scrolls would not show it"
    );
    // Its fill on each edge of the reached frame, and nothing past it
    for (x, y) in [(17., 37.), (122., 50.), (60., 112.), (17., 112.)] {
        assert_eq!(pixel(&mut p, x, y), RED, "at ({x}, {y})");
    }
    for (x, y) in [(127., 50.), (60., 117.)] {
        assert_eq!(pixel(&mut p, x, y), WHITE, "past the reach at ({x}, {y})");
    }
    // Its ancestor's clip still holds: nothing of it left of 15 or above 35
    assert_eq!(pixel(&mut p, 10., 50.), WHITE);
    assert_eq!(pixel(&mut p, 50., 32.), WHITE);
    assert_eq!(p.hit(10., 50.), Some(root));
    // Its hits in the strip, its child where it was laid out, and its geometry its laid-out box
    assert_eq!(p.hit(17., 37.), Some(card));
    assert_eq!(p.hit(122., 50.), Some(card));
    assert_eq!(pixel(&mut p, 40., 60.), BLUE);
    assert_eq!(p.hit(40., 60.), Some(child));
    assert_eq!(p.rect_of(card), Some((20., 40., 100., 60.)));
    assert_eq!(p.rect_of(child), Some((30., 50., 20., 20.)));
    // Cleared, the frame is the one it painted before
    assert!(p.set_box_reach(card, None));
    assert_eq!(p.hit(17., 37.), Some(id(&p, "clip")));
    assert!(p.frame().data() == empty, "as before the reach");
    // A fractional reach takes its hits as far as it paints, to the pixel's edge: the card ends at 120, and reaching
    // 0.5 past it paints and takes the hits to 121
    assert!(p.set_box_reach(card, Some([0., 0.5, 0., 0.])));
    assert_eq!(pixel(&mut p, 120., 50.), [255, 0, 0]);
    assert_eq!(p.hit(120.75, 50.), Some(card));
}

/// A 300-point scroller at (0, 100) over ten 100-point rows, each its own colour.
const SCROLLER: &str = r##"component App
  view
    box testId="root" width="100%" height="100%" background-color="#ffffff" position="relative"
      scroll testId="port" position="absolute" left=0 top=100 width=300 height=300
        box testId="row-0" height=100 background-color="#ff0000"
        box testId="row-1" height=100 background-color="#00ff00"
        box testId="row-2" height=100 background-color="#0000ff"
        box testId="row-3" height=100 background-color="#ffff00"
        box testId="row-4" height=100 background-color="#00ffff"
        box testId="row-5" height=100 background-color="#ff00ff"
        box testId="row-6" height=100 background-color="#800000"
        box testId="row-7" height=100 background-color="#008000"
        box testId="row-8" height=100 background-color="#000080"
        box testId="row-9" height=100 background-color="#808000"
"##;

const ROW: [[u8; 3]; 6] = [
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
    [0, 255, 255],
    [255, 0, 255],
];

/// Claimed with a reach of 40 above and 60 below and insets of as much, the scroller's range and its content's place
/// are as they were and the reached strips show the content beyond its box; an inset taken away moves the content and
/// shortens the range at the same CSS offset, and a claim that shortens the range past the offset clamps it.
#[test]
fn a_claimed_scroller_reaches_and_widens_its_range_keeping_its_offset() {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(SCROLLER),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let port = id(&p, "port");
    p.scroll.insert(port, (0., 200.));
    p.frame();
    let max = |p: &Presenter<()>| p.scroller(port, &BTreeMap::new()).unwrap().max;
    assert_eq!(max(&p), (0., 700.));
    assert_eq!(
        pixel(&mut p, 150., 110.),
        ROW[2],
        "at 200 the box shows row 2 at its top"
    );
    assert_eq!(pixel(&mut p, 150., 70.), WHITE, "nothing above the box");
    let empty = p.frame().data().to_vec();
    assert!(p.set_scroll_claim(port, Some(([40., 0., 60., 0.], [40., 0., 60., 0.]))));
    assert_eq!(
        max(&p),
        (0., 700.),
        "insets as deep as the reach: the same range"
    );
    assert_eq!(p.scroll_of(port), (0., 200.));
    assert_eq!(
        pixel(&mut p, 150., 110.),
        ROW[2],
        "the content where it was"
    );
    assert_eq!(
        pixel(&mut p, 150., 70.),
        ROW[1],
        "row 1 in the strip above the box"
    );
    assert_eq!(
        pixel(&mut p, 150., 450.),
        ROW[5],
        "row 5 in the strip below it"
    );
    assert_eq!(pixel(&mut p, 150., 465.), WHITE, "nothing past the reach");
    assert_eq!(
        p.hit(150., 70.),
        Some(id(&p, "row-1")),
        "a row in the strip takes its hits"
    );
    assert_eq!(
        p.rect_of(port),
        Some((0., 100., 300., 300.)),
        "its geometry its laid-out box"
    );
    let under = p.scrollers_at(150., 70.);
    let told = under.chain.iter().find(|s| s.id == port).unwrap();
    assert_eq!(
        (told.port, told.offset, told.max),
        ([0., 60., 300., 400.], (0., 200.), (0., 700.)),
        "the reader's"
    );
    // The top inset taken away: the range is 40 shorter and the content 40 higher, at the same CSS offset
    assert!(p.set_scroll_claim(port, Some(([40., 0., 60., 0.], [0., 0., 60., 0.]))));
    assert_eq!(max(&p), (0., 660.));
    assert_eq!(p.scroll_of(port), (0., 200.));
    assert_eq!(pixel(&mut p, 150., 70.), ROW[2], "the content at 240");
    // At its end, a claim that shortens the range clamps the CSS offset to the new end
    p.scroll.insert(port, (0., 660.));
    assert!(p.set_scroll_claim(port, Some(([40., 0., 60., 0.], [0.; 4]))));
    assert_eq!(max(&p), (0., 600.));
    assert_eq!(p.scroll_of(port), (0., 600.));
    // Released, the scroller is its layout's again
    assert!(p.set_scroll_claim(port, None));
    assert_eq!(max(&p), (0., 700.));
    p.scroll.insert(port, (0., 200.));
    assert!(p.frame().data() == empty, "as before the claim");
}

/// A colour-only extension paints the card's colour in a strip past its border box, once where a translucent colour
/// meets the box's own and where it meets the card's reach, takes no hits, and leaves the frame as it was once gone.
#[test]
fn a_colour_only_extension_paints_the_boxs_colour_around_it_once() {
    let source = APP.replace("#ff0000", "#ff000080");
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(&source),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let (card, clip) = (id(&p, "card"), id(&p, "clip"));
    let empty = p.frame().data().to_vec();
    let inside = pixel(&mut p, 100., 90.);
    assert_ne!(inside, WHITE);
    // 20 above and 10 to the right: the card's (20, 40, 100, 60) grows to (20, 20, 110, 80), inside the clip at 35
    assert!(p.set_box_extension(card, Some([20., 10., 0., 0.])));
    for (x, y) in [(60., 37.), (125., 70.), (125., 37.)] {
        assert_eq!(pixel(&mut p, x, y), inside, "the colour once at ({x}, {y})");
    }
    assert_eq!(
        pixel(&mut p, 135., 70.),
        WHITE,
        "nothing past the extension"
    );
    assert_eq!(pixel(&mut p, 60., 32.), WHITE, "the ancestor's clip holds");
    assert_eq!(pixel(&mut p, 40., 60.), BLUE, "the child where it was");
    assert_eq!(p.hit(125., 70.), Some(clip), "the strip takes no hits");
    assert_eq!(p.rect_of(card), Some((20., 40., 100., 60.)));
    // Reaching 40 to the right as it extends 20 up: the reach paints its own strip, the extension the rest, once
    assert!(p.set_box_reach(card, Some([0., 40., 0., 0.])));
    for (x, y) in [(60., 37.), (150., 70.), (125., 37.), (125., 70.)] {
        assert_eq!(pixel(&mut p, x, y), inside, "once at ({x}, {y})");
    }
    assert_eq!(
        pixel(&mut p, 150., 37.),
        WHITE,
        "neither reaches above the reached strip"
    );
    assert!(p.set_box_reach(card, None));
    assert!(p.set_box_extension(card, None));
    assert!(p.frame().data() == empty, "as before the extension");
}

/// A 300-point scroller at (0, 100) whose first child is a 50-point top bar on its scrollport, over its rows.
const BARRED: &str = r##"component App
  view
    box testId="root" width="100%" height="100%" background-color="#ffffff" position="relative"
      scroll testId="port" position="absolute" left=0 top=100 width=300 height=300
        box testId="bar" -exact-safe-area-bar="top" height=50 background-color="#808080"
        box testId="row-0" height=100 background-color="#ff0000"
        box testId="row-1" height=100 background-color="#00ff00"
        box testId="row-2" height=100 background-color="#0000ff"
        box testId="row-3" height=100 background-color="#ffff00"
        box testId="row-4" height=100 background-color="#00ffff"
"##;

const GREY: [u8; 3] = [128, 128, 128];

/// With the kernel laying bars on scrollports, a scroller's top bar keeps its place as the content scrolls 100 under
/// it, takes the hits there, and is painted over the content; with it off, the bar is the content's first row.
#[test]
fn a_scrollers_own_bar_stays_on_its_scrollport_over_its_content() {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(BARRED),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let (port, bar) = (id(&p, "port"), id(&p, "bar"));
    let _ = p.after_commit();
    p.frame();
    assert_eq!(p.host().kernel().scrollport_bars(port), vec![bar]);
    assert_eq!(pixel(&mut p, 150., 110.), GREY);
    let top = p.rect_of(bar).unwrap();
    p.scroll.insert(port, (0., 100.));
    assert_eq!(
        pixel(&mut p, 150., 110.),
        GREY,
        "on, the bar keeps its place"
    );
    assert_eq!(
        p.rect_of(bar),
        Some(top),
        "where it was painted before the scroll"
    );
    assert_eq!(
        p.hit(150., 110.),
        Some(bar),
        "over the content it takes the hits"
    );
    assert_ne!(
        pixel(&mut p, 150., 160.),
        GREY,
        "the content scrolls on below it"
    );
}

/// Under a claim whose top inset, 100, is deeper than its reach, 40, what a scroller reveals is centred in its clear
/// region, the reached port less its insets, at the CSS offset that puts it there; and the runner's geometry reads the
/// content where it is painted, its displacement, while the CSS offset stays the presenter's.
#[test]
fn a_claimed_scroller_reveals_in_its_clear_region_and_tells_the_runner_its_displacement() {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(SCROLLER),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let port = id(&p, "port");
    p.frame();
    assert!(p.set_scroll_claim(port, Some(([40., 0., 60., 0.], [100., 0., 60., 0.]))));
    p.scroll.insert(port, (0., 400.));
    p.frame();
    p.reveal(id(&p, "row-0")).unwrap();
    assert_eq!(
        p.scroll_of(port),
        (0., 0.),
        "row 0 at the clear region's top: CSS offset 0"
    );
    p.scroll.insert(port, (0., 700.));
    p.frame();
    p.reveal(id(&p, "row-3")).unwrap();
    // Centred in the clear region, 60 to 300 below the box's top, it is painted at 180: CSS offset 230
    assert_eq!(p.scroll_of(port), (0., 230.));
    p.scroll.insert(port, (0., 200.));
    p.publish_scroll();
    assert_eq!(
        p.host.runner().scroll_offset(Some(port)),
        (0., 140.),
        "200 + 40 - 100"
    );
    assert_eq!(p.scroll_of(port), (0., 200.));
}

/// A zoomable scroller's range under a claim is its zoomed content's past its reached port: 1000 over 300 at a zoom of
/// 1, reaching 40 above and 60 below with no insets, is 600.
#[test]
fn a_claimed_zoomable_scroller_takes_the_claims_range() {
    let source = r##"component App
  view
    box width="100%" height="100%" position="relative"
      scroll testId="port" position="absolute" left=0 top=100 width=300 height=300 -exact-max-zoom=4
        box width=300 height=1000 background-color="#ff0000"
"##;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    let port = id(&p, "port");
    let max = |p: &Presenter<()>| p.scroller(port, &BTreeMap::new()).unwrap().max;
    assert_eq!(max(&p).1, 700.);
    assert!(p.set_scroll_claim(port, Some(([40., 0., 60., 0.], [0.; 4]))));
    assert_eq!(max(&p).1, 600.);
}

/// A claimed zoomable scroller pinches within the claim's range and about the content it shows under the fingers: 1000
/// over 300 with a bottom inset of 100 rests at 800 through a pinch that scales by 1, and with a top reach of 40 and
/// inset of 100, its content shown 60 short of its offset, a pinch to 2 about 150 down keeps content point 290 there.
#[test]
fn a_claimed_zoomable_scroller_pinches_in_the_claims_range_about_what_it_shows() {
    let source = r##"component App
  view
    box width="100%" height="100%" position="relative"
      scroll testId="port" position="absolute" left=0 top=100 width=300 height=300 -exact-max-zoom=4
        box width=300 height=1000 background-color="#ff0000"
"##;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    let port = id(&p, "port");
    assert!(p.set_scroll_claim(port, Some(([0.; 4], [0., 0., 100., 0.]))));
    p.scroll_to(port, (0., 800.));
    assert_eq!(p.scroll_of(port), (0., 800.));
    p.zoom_pinch_began(port);
    p.zoom_pinched(port, 1., (150., 250.), (150., 250.));
    assert_eq!(
        p.scroll_of(port),
        (0., 800.),
        "the pinch keeps the claim's range"
    );
    p.zoom_pinch_ended(port);
    assert!(p.set_scroll_claim(port, Some(([40., 0., 0., 0.], [100., 0., 0., 0.]))));
    p.scroll_to(port, (0., 200.));
    p.zoom_pinch_began(port);
    p.zoom_pinched(port, 2., (150., 250.), (150., 250.));
    // Shown from 140, so 290 under the fingers; at 2, 580 shown there from 430, the offset 490, and across, 150 at 2
    assert_eq!(p.scroll_of(port), (150., 490.));
}

/// A claimed scroller's thumb lies at its CSS offset, not its content's displacement: at the end of its range the
/// thumb ends where its track does.
#[test]
fn a_claimed_scrollers_thumb_is_at_its_css_offset() {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(SCROLLER),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.brush.scrollbars.enabled = true;
    let port = id(&p, "port");
    assert!(p.set_scroll_claim(port, Some(([40., 0., 60., 0.], [100., 0., 60., 0.]))));
    p.scroll.insert(port, (0., 760.));
    p.frame();
    let bar = *p
        .brush
        .scrollbars
        .bars
        .iter()
        .find(|b| b.id == port && b.vertical)
        .unwrap();
    assert_eq!(bar.offset, 760., "the CSS offset");
    assert_eq!(
        bar.thumb.1 + bar.thumb.3,
        bar.track.1 + bar.track.3,
        "at the end of its range, the end of its track"
    );
}

/// The reach and the extension meet the box's own paint on whole device pixels: a half-transparent card reaching half
/// a point to the right and extending ten past it shows one fill across the join, and a box that clips its overflow
/// takes no extension.
#[test]
fn an_extension_meets_the_box_on_the_pixel_grid_and_skips_a_clipping_box() {
    let source = APP.replace("#ff0000", "#ff000080");
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(&source),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let (card, clip) = (id(&p, "card"), id(&p, "clip"));
    let inside = pixel(&mut p, 100., 90.);
    assert!(p.set_box_reach(card, Some([0., 0.5, 0., 0.])));
    assert!(p.set_box_extension(card, Some([0., 10., 0., 0.])));
    for x in [119., 120., 121., 125.] {
        assert_eq!(pixel(&mut p, x, 90.), inside, "one fill at x {x}");
    }
    assert!(p.set_box_reach(card, None));
    assert!(p.set_box_extension(card, None));
    let before = p.frame().data().to_vec();
    assert!(p.set_box_extension(clip, Some([20., 20., 20., 20.])));
    assert!(
        p.frame().data() == before,
        "the clipping box paints no strip"
    );
}

/// The runner's geometry follows a claim at once and goes back to the CSS offset when it is released, for a scroller
/// that has never scrolled too, and when a claim with a negative reach releases it.
#[test]
fn releasing_a_claim_gives_the_runner_back_the_css_offset() {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(SCROLLER),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    let port = id(&p, "port");
    assert!(p.set_scroll_claim(port, Some(([40., 0., 60., 0.], [100., 0., 60., 0.]))));
    assert_eq!(p.host.runner().scroll_offset(Some(port)), (0., -60.));
    assert!(p.set_scroll_claim(port, None));
    assert_eq!(p.host.runner().scroll_offset(Some(port)), (0., 0.));
    assert!(p.set_scroll_claim(port, Some(([40., 0., 60., 0.], [100., 0., 60., 0.]))));
    assert!(p.set_scroll_claim(port, Some(([-1., 0., 0., 0.], [0.; 4]))));
    assert_eq!(p.host.runner().scroll_offset(Some(port)), (0., 0.));
}

/// A claimed scroller that follows its end keeps it as the claim comes and goes, as UIKit's writer keeps a follower's
/// (LLP 1123 D14): 500 over 100 at its end, 400, a claim with a bottom inset of 60 gives it 460 and it follows there;
/// released, it is at 400 again. One short of its end keeps its offset.
#[test]
fn a_claimed_scroller_that_follows_its_end_keeps_it() {
    let source = r#"component App
  view
    scroll testId="port" scrollFollowEnd=true width=200 height=100
      box width=200 height=500
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    let port = id(&p, "port");
    p.scroll_to(port, (0., 400.));
    p.frame();
    assert_eq!(p.scroll_of(port), (0., 400.));
    assert!(p.set_scroll_claim(port, Some(([0.; 4], [0., 0., 60., 0.]))));
    p.frame();
    assert_eq!(p.scroll_of(port), (0., 460.), "followed to the claim's end");
    assert!(p.set_scroll_claim(port, None));
    p.frame();
    assert_eq!(p.scroll_of(port), (0., 400.), "clamped back to its end");
    p.scroll_to(port, (0., 300.));
    p.frame();
    assert!(p.set_scroll_claim(port, Some(([0.; 4], [0., 0., 60., 0.]))));
    p.frame();
    assert_eq!(
        p.scroll_of(port),
        (0., 300.),
        "short of its end, where it was"
    );
}

/// A scroller that reaches nowhere and clears nothing, as on a desktop shell with no band,
/// keeps no claim: a claim marks its paint as moved, which would repaint each frame whole.
#[test]
fn a_scroller_with_nothing_to_clear_keeps_no_claim() {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(SCROLLER),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(p.after_commit(), None);
    p.frame();
    let key = p.host().kernel().node(id(&p, "port")).unwrap().key;
    assert!(
        p.host().kernel().scroll_terms(key).is_some(),
        "the kernel gives it terms"
    );
    assert!(p.host.safe_area.scroll_claim(key).is_none());
}

/// A scroller that extends past a zero-band viewport keeps no phantom bottom
/// band claim and aligns `reveal` against its full port height.
#[test]
fn an_overflowing_scroller_takes_no_phantom_band_claim() {
    let rows: String = (0..40)
        .map(|i| format!("        box height=50 testId=\"row-{i}\" flex-shrink=0\n"))
        .collect();
    let source = format!(
        r##"component App
  view
    column width=400
      box height=230 flex-shrink=0
      scroll testId="port" height=100 flex-shrink=0
{rows}      box height=400 flex-shrink=0
"##
    );
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(&source),
        (),
        (400., 300.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(p.after_commit(), None);
    p.frame();
    let port = id(&p, "port");
    let key = p.host().kernel().node(port).unwrap().key;
    assert_eq!(p.rect_of(port), Some((0., 230., 400., 100.)));
    assert!(p.host().kernel().scroll_terms(key).is_some());
    assert!(p.host.safe_area.scroll_claim(key).is_none());
    let row = id(&p, "row-30");
    let _ = p.reveal(row).unwrap();
    assert_eq!(p.scroll_of(port).1, 1475.);
}

/// Claims set together settle a pending anchor correction against every scroller's new range: a scroller at 95 of
/// 100 whose anchored row moves 20 down lands at 115 once its new claim's bottom inset raises its range to 120,
/// whichever claim is set first.
#[test]
fn claims_set_together_settle_a_pending_anchor_correction_against_their_new_ranges() {
    const TWO: &str = r##"component App
  view
    column width=400 height=800
      scroll testId="a" width=400 height=100 flex-shrink=0
        box height=300 width=400 flex-shrink=0
      scroll testId="b" width=400 height=100 flex-shrink=0
        box testId="above" height=40 width=400 flex-shrink=0
        box testId="row" height=60 width=400 flex-shrink=0 background-color="#ff0000"
        box testId="trailing" height=100 width=400 flex-shrink=0
"##;
    for a_first in [true, false] {
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(TWO),
            (),
            (400., 800.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let (a, b) = (id(&p, "a"), id(&p, "b"));
        p.scroll_to(b, (0., 95.)).unwrap();
        p.publish_scroll();
        // The box above the row visible at 95 grows by 20 and the trailing one shrinks by 20: the range stays 100, and
        // a correction of 20 for the row waits
        let height = |p: &mut Presenter<()>, test_id: &str, points: f32| {
            let mut patch = exact_kernel::StyleProps::default().with_rows(|rows| {
                rows.height = exact_kernel::Dimension::Points(points);
            });
            patch.mask.set(exact_kernel::StyleId::Height);
            let view = id(p, test_id);
            p.host.apply_test_ops(&[exact_kernel::Op::SetStyle {
                id: view,
                patch: Box::new(patch),
            }]);
        };
        height(&mut p, "above", 60.);
        height(&mut p, "trailing", 80.);
        p.host.layout().unwrap();
        let claim_a = (
            a,
            Some(crate::safe_area::ScrollClaim {
                reach: [0.; 4],
                insets: [10., 0., 0., 0.],
                pinned_depth: 0.,
            }),
        );
        let claim_b = (
            b,
            Some(crate::safe_area::ScrollClaim {
                reach: [0.; 4],
                insets: [0., 0., 20., 0.],
                pinned_depth: 0.,
            }),
        );
        let claims = match a_first {
            true => vec![claim_a, claim_b],
            false => vec![claim_b, claim_a],
        };
        assert!(p.set_scroll_claims(claims));
        assert_eq!(p.scroll_of(b), (0., 115.), "a first: {a_first}");
    }
}

/// `sync_reach` wires `Kernel::extension` into `SafeArea::set_extension`,
/// painting the colour-only strip without taking hits, and clears the extension once
/// `-exact-safe-area-extend` is removed (LLP 1123 D13).
#[test]
fn sync_reach_applies_and_clears_box_extension() {
    let source = r##"component App
  state extending = true
  action toggle
    extending = !extending
  view
    box testId="root" width="100%" height="100%" background-color="#ffffff" position="relative"
      box testId="card" position="absolute" left=40 top=40 width=100 height=60 background-color="#ff0000" -exact-safe-area-reach="none" -exact-safe-area-extend=(extending ? "top" : "none") -exact-safe-area-extend-bounds="20 0 0 0"
      button testId="toggle" press=toggle position="absolute" left=0 top=200 width=60 height=30
        text "Toggle"
"##;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(p.after_commit(), None);
    p.frame();
    let (root, card) = (id(&p, "root"), id(&p, "card"));
    let key = p.host().kernel().node(card).unwrap().key;
    assert_eq!(p.host.safe_area.of(key).2, [20., 0., 0., 0.]);
    assert_eq!(pixel(&mut p, 80., 28.), RED, "extension strip paints red");
    assert_eq!(p.hit(80., 28.), Some(root), "extension strip takes no hits");
    let toggle = id(&p, "toggle");
    p.tap(toggle).unwrap();
    p.frame();
    assert_eq!(p.host.safe_area.of(key).2, [0.; 4], "extension cleared");
    assert_eq!(pixel(&mut p, 80., 28.), WHITE, "strip gone after clear");
}

/// `sync_reach` withdraws a box's reach when it leaves `reaching_boxes()`
/// and releases a scroller's claim when its overflow turns visible and it leaves `scrollers()`.
#[test]
fn sync_reach_clears_box_reach_and_scroll_claim_when_nodes_leave_sets() {
    let source = r##"component App
  state active = true
  action deactivate
    active = false
  view
    box testId="root" width="100%" height=750 margin-top=50 background-color="#ffffff" -exact-safe-area-reach="none"
      box testId="banner" width="100%" height=60 background-color="#ff0000" -exact-safe-area-reach=(active ? "top" : "none")
      scroll testId="port" width=300 height=200 overflow=(active ? "scroll" : "visible") -exact-scroll-content-inset="0 0 40 0"
        box width=300 height=500 background-color="#00ff00"
      button testId="off" press=deactivate width=60 height=30
        text "Off"
"##;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let session = exact_kernel::SessionUpdate {
        band: [50., 0., 0., 0.],
        ..Default::default()
    };
    p.host
        .runner_mut()
        .kernel_mut()
        .update_session(session)
        .unwrap();
    p.host.layout().unwrap();
    p.sync_reach();
    let (banner, port) = (id(&p, "banner"), id(&p, "port"));
    let (banner_key, port_key) = (
        p.host().kernel().node(banner).unwrap().key,
        p.host().kernel().node(port).unwrap().key,
    );
    assert_eq!(
        p.host.safe_area.reach(banner_key),
        [50., 0., 0., 0.],
        "banner reaches into the 50pt session band"
    );
    assert!(
        p.host.safe_area.scroll_claim(port_key).is_some(),
        "scroller claimed while overflow=scroll"
    );
    p.tap(id(&p, "off")).unwrap();
    p.frame();
    assert_eq!(
        p.host.safe_area.reach(banner_key),
        [0.; 4],
        "reach withdrawn after leaving reaching_boxes"
    );
    assert!(
        p.host.safe_area.scroll_claim(port_key).is_none(),
        "scroll claim withdrawn after leaving scrollers"
    );
}

/// Destroying a reaching node bumps `SafeArea::generation` and reports `sync_reach() == true`
/// both when another live reaching box remains unchanged and when the last reaching box dies.
#[test]
fn sync_reach_prunes_dead_nodes_and_bumps_generation_with_surviving_boxes() {
    let source = r##"component App
  view
    box testId="root" width="100%" height=750 margin-top=50 background-color="#ffffff" -exact-safe-area-reach="none"
      row width="100%" height=60
        box testId="keep" width=100 height=60 background-color="#ff0000" -exact-safe-area-reach="top"
        box testId="gone" width=100 height=60 background-color="#0000ff" -exact-safe-area-reach="top"
"##;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let session = exact_kernel::SessionUpdate {
        band: [50., 0., 0., 0.],
        ..Default::default()
    };
    p.host
        .runner_mut()
        .kernel_mut()
        .update_session(session)
        .unwrap();
    p.host.layout().unwrap();
    assert!(p.sync_reach());
    assert_eq!(p.host.safe_area.reach_keys().count(), 2);

    // Destroy `gone` while `keep` survives unchanged: sync_reach must detect dead eviction & bump generation.
    let gen_before = p.host.safe_area.generation();
    let gone = id(&p, "gone");
    p.host
        .apply_test_ops(&[exact_kernel::Op::DestroyView { id: gone }]);
    p.host.layout().unwrap();
    assert!(
        p.sync_reach(),
        "dead box pruned while surviving box stayed unchanged"
    );
    assert!(p.host.safe_area.generation() > gen_before);
    assert_eq!(p.host.safe_area.reach_keys().count(), 1);

    // Destroy the last remaining reaching box: sync_reach still prunes and bumps generation.
    let gen_before_last = p.host.safe_area.generation();
    let keep = id(&p, "keep");
    p.host
        .apply_test_ops(&[exact_kernel::Op::DestroyView { id: keep }]);
    p.host.layout().unwrap();
    assert!(p.sync_reach(), "last dead box pruned");
    assert!(p.host.safe_area.generation() > gen_before_last);
    assert_eq!(p.host.safe_area.reach_keys().count(), 0);
}

#[test]
fn set_scroll_claims_does_not_snap_held_follower_to_end() {
    let source = r##"component App
  view
    box width="100%" height="100%"
      scroll testId="feed" width=300 height=200 scrollFollowEnd=true
        box width=300 height=400
"##;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (300., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let feed = id(&p, "feed");
    p.scroll_to(feed, (0., 200.));
    assert_eq!(p.scroll_of(feed), (0., 200.));

    // While the reader holds the scroller during drag or fling, a claim change must not snap to the new end
    p.scroll_end_hold(feed);
    let claim = crate::safe_area::ScrollClaim {
        reach: [0.; 4],
        insets: [0., 0., 40., 0.],
        pinned_depth: 0.,
    };
    assert!(p.set_scroll_claims(vec![(feed, Some(claim))]));
    assert_eq!(
        p.scroll_of(feed),
        (0., 200.),
        "held follower keeps reader offset"
    );

    // Once released and resting at end, a further claim change follows to the new end
    p.scroll_end_release(feed);
    p.scroll_to(feed, (0., 240.));
    let deeper = crate::safe_area::ScrollClaim {
        reach: [0.; 4],
        insets: [0., 0., 80., 0.],
        pinned_depth: 0.,
    };
    assert!(p.set_scroll_claims(vec![(feed, Some(deeper))]));
    assert_eq!(p.scroll_of(feed), (0., 280.), "unheld follower tracks end");
}
