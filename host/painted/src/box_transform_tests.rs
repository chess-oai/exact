//! Box 2D `transform` rendering, hit testing, clipping, singularity, and scroller extent.
use crate::presenter::{PainterChoice, Presenter};

fn boot_raster(source: &str, size: (f32, f32)) -> Presenter<()> {
    let (p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        size,
        1.,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

fn pixel(pixmap: &tiny_skia::Pixmap, x: u32, y: u32) -> [u8; 4] {
    let p = pixmap.pixel(x, y).unwrap();
    [p.red(), p.green(), p.blue(), p.alpha()]
}

fn tap(p: &mut Presenter<()>, x: f32, y: f32, at: f64) {
    assert!(p.pointer_down(x, y, at).is_ok());
    assert!(p.pointer_up(x, y, at + 16.).is_ok());
    p.after_commit();
}

fn text_of(p: &Presenter<()>, id: &str) -> String {
    let key = p.host().kernel().find_by_test_id(id)[0];
    p.host()
        .kernel()
        .node_by_key(key)
        .unwrap()
        .props
        .str(exact_kernel::PropId::Text)
        .unwrap_or("")
        .to_owned()
}

#[test]
fn sheared_box_draws_parallelogram_and_takes_hits_where_drawn() {
    let source = r##"component App
  state hits = 0
  action hit
    hits = hits + 1
  view
    column width=300 height=200 padding=40 background-color="#ffffff"
      box testId="skew" width=120 height=60 background-color="#2563eb" transform="skewX(20deg)" transform-origin="0 0" press=hit
      text testId="hits" `hits: ${hits}`
"##;
    let mut p = boot_raster(source, (300., 200.));
    let pixmap = p.frame();

    let blue_span = |y: u32| {
        let mut lo = None;
        let mut hi = 0;
        for x in 0..pixmap.width() {
            let [r, _, b, _] = pixel(&pixmap, x, y);
            if b > 180 && r < 100 {
                lo.get_or_insert(x);
                hi = x;
            }
        }
        (lo.unwrap(), hi)
    };
    // `skewX(20deg)` about `(0, 0)` shifts row `y = 40 + dy` right by `dy * tan(20deg)`.
    assert_eq!(blue_span(45), (42, 161));
    assert_eq!(blue_span(70), (51, 170));
    assert_eq!(blue_span(95), (60, 179));

    // Near left slanted edge at y = 95 (edge at x = 60.0): outside (56) misses, inside (64) hits.
    tap(&mut p, 56., 95., 0.);
    assert_eq!(text_of(&p, "hits"), "hits: 0");
    tap(&mut p, 64., 95., 50.);
    assert_eq!(text_of(&p, "hits"), "hits: 1");

    // Near right slanted edge at y = 95 (edge at x = 180.0): inside (176, past upright 160) hits.
    tap(&mut p, 176., 95., 100.);
    assert_eq!(text_of(&p, "hits"), "hits: 2");

    // Near right slanted edge at y = 45 (edge at x = 161.8): outside (166) misses, inside (157) hits.
    tap(&mut p, 166., 45., 150.);
    assert_eq!(text_of(&p, "hits"), "hits: 2");
    tap(&mut p, 157., 45., 200.);
    assert_eq!(text_of(&p, "hits"), "hits: 3");
}

#[test]
fn singular_box_transform_paints_nothing_and_takes_no_hit() {
    let source = r##"component App
  state hits = 0
  action hit
    hits = hits + 1
  view
    column width=240 height=160 background-color="#ffffff"
      box width=80 height=50 background-color="#ff0000" transform="matrix(1, 0, 1, 0, 0, 0)" press=hit
        box width=40 height=40 background-color="#00ff00" press=hit
      box width=80 height=50 background-color="#ff0000" transform="skew(45deg, 45deg)" press=hit
        box width=40 height=40 background-color="#00ff00" press=hit
      box width=80 height=50 background-color="#ff0000" transform="rotate(17deg) matrix(1, 2, 3, 6, 0, 0)" transform-origin="0 0" press=hit
        box width=40 height=40 background-color="#00ff00" press=hit
      text testId="hits" `hits: ${hits}`
"##;
    let mut p = boot_raster(source, (240., 220.));
    let pixmap = p.frame();

    // Neither singular box nor its child paints any red or green pixel.
    let colored = pixmap.pixels().iter().any(|px| {
        let (r, g, b) = (px.red(), px.green(), px.blue());
        (r > 200 && g < 50 && b < 50) || (g > 200 && r < 50 && b < 50)
    });
    assert!(!colored, "singular box painted visible pixels");

    // Pressing anywhere over any singular box's laid-out area triggers no press.
    for (i, &(x, y)) in [
        (20., 20.),
        (60., 25.),
        (20., 70.),
        (60., 75.),
        (20., 120.),
        (60., 125.),
    ]
    .iter()
    .enumerate()
    {
        tap(&mut p, x, y, i as f64 * 50.);
    }
    assert_eq!(text_of(&p, "hits"), "hits: 0");
}

#[test]
fn clipped_sheared_box_in_scroller_reaches_far_corner_and_clips_with_its_space() {
    let source = r##"component App
  view
    scroll testId="scroller" width=100 height=120 overflow="auto" background-color="#ffffff"
      column width=100 height=120 padding-left=10 padding-top=10
        box width=100 height=100 background-color="#2563eb" overflow="hidden" border-radius=12 transform="skewX(30deg)" transform-origin="0 0"
          box width=180 height=100 background-color="#ef4444"
"##;
    let mut p = boot_raster(source, (100., 120.));
    let _ = p.frame();

    let key = p.host().kernel().find_by_test_id("scroller")[0];
    let scroller = p.host().kernel().node_by_key(key).unwrap().id;
    // Far corner of the 100×100 box at (10, 10) sheared by skewX(30deg) reaches
    // `10 + 100 + 100 * tan(30deg) ≈ 167.74`, clipped at the box's own edge (not the 180px child).
    let (max_x, _) = p.scroll_to(scroller, (500., 0.)).expect("scroller scrolls");
    let expected_max = 10. + 100. + 100. * 30.0f32.to_radians().tan() - 100.;
    assert!(
        (max_x - expected_max).abs() < 2.0,
        "expected max horizontal scroll ~{expected_max}, got {max_x}"
    );

    let scrolled = p.frame();
    // At y = 95 (dy = 85), sheared right edge in scroller space is `10 + 100 + 85 * tan(30deg) ≈ 159.07`.
    // In viewport coordinates after scrolling by `max_x ≈ 67.74`, that edge sits at `x ≈ 91.3`.
    let inside_x = (159.0 - max_x - 6.0).round() as u32;
    let outside_x = (159.0 - max_x + 4.0).round() as u32;
    let inside = pixel(&scrolled, inside_x, 95);
    let outside = pixel(&scrolled, outside_x, 95);
    assert!(
        inside[0] > 180 && inside[2] < 100,
        "clipped child draws inside sheared box at ({inside_x}, 95): {inside:?}"
    );
    assert!(
        outside[0] > 230 && outside[1] > 230 && outside[2] > 230,
        "overflowing child is clipped outside sheared right edge at ({outside_x}, 95): {outside:?}"
    );

    // Rounded corner (radius 12) at the sheared bottom-right tip stays clipped away.
    let tip_x = (10. + 100. + 99. * 30.0f32.to_radians().tan() - max_x).floor() as u32;
    let tip = pixel(&scrolled, tip_x.min(scrolled.width() - 1), 109);
    assert!(
        tip[0] > 230 && tip[1] > 230 && tip[2] > 230,
        "border-radius shears with the box at its acute corner ({tip_x}, 109): {tip:?}"
    );
}

#[test]
fn ancestor_clip_stays_in_ancestor_space_and_clip_path_shears_with_box() {
    let source = r##"component App
  view
    row width=240 height=100 background-color="#ffffff"
      box width=80 height=80 margin=10 overflow="hidden" background-color="#ffffff"
        box width=60 height=60 background-color="#16a34a" transform="skewX(30deg)" transform-origin="0 0"
      box width=100 height=60 margin-top=10 background-color="#f59e0b" clip-path="inset(0 50px 0 0)" transform="skewX(30deg)" transform-origin="0 0"
"##;
    let mut p = boot_raster(source, (240., 100.));
    let pixmap = p.frame();

    // Left box: ancestor clips at x = 90. At y = 65 (dy = 55), sheared green child reaches
    // `10 + 60 + 55 * tan(30deg) ≈ 101.75`, so x = 85 is green and x = 92 is clipped white.
    let g_in = pixel(&pixmap, 85, 65);
    let g_out = pixel(&pixmap, 92, 65);
    assert!(
        g_in[1] > 140 && g_in[0] < 80,
        "inside ancestor clip: {g_in:?}"
    );
    assert!(
        g_out[0] > 230 && g_out[1] > 230 && g_out[2] > 230,
        "ancestor clip stays axis-aligned at x = 92: {g_out:?}"
    );

    // Right box starts at x = 100, y = 10, width = 100, clip-path keeps local x ∈ [0, 50].
    // At y = 60 (dy = 50), skewX(30deg) shifts by `50 * tan(30deg) ≈ 28.87`, so amber spans x ∈ [128.9, 178.9].
    let cp_left_out = pixel(&pixmap, 120, 60);
    let cp_in = pixel(&pixmap, 170, 60);
    let cp_right_out = pixel(&pixmap, 185, 60);
    assert!(
        cp_left_out[0] > 230 && cp_left_out[1] > 230 && cp_left_out[2] > 230,
        "left of sheared clip-path: {cp_left_out:?}"
    );
    assert!(
        cp_in[0] > 200 && cp_in[1] > 130 && cp_in[2] < 50,
        "inside sheared clip-path past upright 50px edge: {cp_in:?}"
    );
    assert!(
        cp_right_out[0] > 230 && cp_right_out[1] > 230 && cp_right_out[2] > 230,
        "right of sheared clip-path: {cp_right_out:?}"
    );
}

#[test]
fn transform_box_content_box_resolves_origin_and_translate_percent() {
    let source = r##"component App
  state hits = 0
  action hit
    hits = hits + 1
  view
    box width=200 height=300 background-color="#ffffff"
      box testId="content-skew" position="absolute" left=0 top=200 width=100 height=40 padding-left=20 transform-box="content-box" transform-origin="0 0" transform="skewY(45deg)" background-color="#2563eb" press=hit
      box testId="content-pct-with-tf" position="absolute" left=0 top=0 width=100 height=40 box-sizing="border-box" padding-left=20 transform-box="content-box" translate="50% 0" transform="skewX(0deg)" background-color="#16a34a"
      box testId="content-pct-plain" position="absolute" left=0 top=60 width=100 height=40 box-sizing="border-box" padding-left=20 transform-box="content-box" translate="50% 0" background-color="#ef4444"
      text testId="hits" `hits: ${hits}`
"##;
    let mut p = boot_raster(source, (200., 300.));
    let pixmap = p.frame();

    // `padding-left=20` puts the `content-box` origin at `x=20, y=200`, so `skewY(45deg)` lifts
    // the left border edge (`x=0`) by `-20 px` to `y=180` (matching Chromium and `placement_tests`).
    let px = pixel(&pixmap, 5, 190);
    assert!(
        px[2] > 180 && px[0] < 100,
        "content-skew paints at (5, 190): {px:?}"
    );
    tap(&mut p, 5., 190., 0.);
    assert_eq!(text_of(&p, "hits"), "hits: 1");

    // With a `transform` row, `translate="50% 0"` resolves against 80 px content width -> `x = [40..140]`.
    let before = pixel(&pixmap, 35, 20);
    let inside = pixel(&pixmap, 45, 20);
    let after = pixel(&pixmap, 145, 20);
    assert!(
        before[0] > 230 && before[1] > 230 && before[2] > 230,
        "{before:?}"
    );
    assert!(inside[1] > 140 && inside[0] < 80, "{inside:?}");
    assert!(
        after[0] > 230 && after[1] > 230 && after[2] > 230,
        "{after:?}"
    );

    // Without a `transform` row, border-box reference dimensions stay byte-identical to `origin/main`
    // (`50%` of 100 px -> `x = [50..150]`).
    let plain_before = pixel(&pixmap, 45, 80);
    let plain_inside = pixel(&pixmap, 55, 80);
    let plain_end = pixel(&pixmap, 145, 80);
    assert!(
        plain_before[0] > 230 && plain_before[1] > 230 && plain_before[2] > 230,
        "plain box must not shift before x=50: {plain_before:?}"
    );
    assert!(
        plain_inside[0] > 200 && plain_inside[1] < 100,
        "{plain_inside:?}"
    );
    assert!(plain_end[0] > 200 && plain_end[1] < 100, "{plain_end:?}");
}

#[test]
fn filter_bounds_preserve_ancestor_shear_for_overflowing_grandchildren() {
    let source = r##"component App
  state hits = 0
  action hit
    hits = hits + 1
  view
    box width=200 height=140 background-color="#ffffff"
      box width=10 height=10 filter="brightness(0.9)"
        box width=10 height=10 transform="skewX(45deg)" transform-origin="0 0"
          box width=80 height=100 background-color="#ff0000" press=hit
      text testId="hits" `hits: ${hits}`
"##;
    let mut p = boot_raster(source, (200., 140.));
    let pixmap = p.frame();

    // At y = 60, `skewX(45deg)` about `(0, 0)` maps the 80×100 grandchild to `x ∈ [60..140]`.
    // Brightness 0.9 on `#ff0000` is ~230 red, 0 green, 0 blue (not clipped white).
    let px = pixel(&pixmap, 120, 60);
    assert!(
        px[0] > 200 && px[1] < 30 && px[2] < 30,
        "filtered sheared grandchild paints dark red at (120, 60): {px:?}"
    );
    tap(&mut p, 120., 60., 0.);
    assert_eq!(text_of(&p, "hits"), "hits: 1");
}

#[test]
fn tiny_invertible_scale_composes_with_large_child_scale() {
    let source = r##"component App
  state hits = 0
  action hit
    hits = hits + 1
  view
    box width=160 height=160 background-color="#ffffff"
      box width=100 height=100 scale=0.0000001 rotate="1deg" transform-origin="0 0"
        box width=100 height=100 scale=10000000 transform-origin="0 0" background-color="#ef4444" press=hit
      text testId="hits" `hits: ${hits}`
"##;
    let mut p = boot_raster(source, (160., 160.));
    let pixmap = p.frame();

    let px = pixel(&pixmap, 50, 50);
    assert!(
        px[0] > 200 && px[1] < 100 && px[2] < 100,
        "cancelling scales paint red child at (50, 50): {px:?}"
    );
    tap(&mut p, 50., 50., 0.);
    assert_eq!(text_of(&p, "hits"), "hits: 1");
}

#[test]
fn singular_child_keeps_forward_mapped_scroll_overflow_without_painting_or_hitting() {
    let source = r##"component App
  state hits = 0
  action hit
    hits = hits + 1
  view
    scroll testId="scroller" width=100 height=100 overflow="auto" background-color="#ffffff"
      box width=300 height=100 background-color="#ef4444" transform="matrix(1, 2, 2, 4, 0, 0)" transform-origin="0 0" press=hit
"##;
    let mut p = boot_raster(source, (100., 100.));
    let pixmap = p.frame();

    let colored = pixmap
        .pixels()
        .iter()
        .any(|px| px.red() > 200 && px.green() < 100 && px.blue() < 100);
    assert!(!colored, "singular child paints nothing");

    let key = p.host().kernel().find_by_test_id("scroller")[0];
    let scroller = p.host().kernel().node_by_key(key).unwrap().id;
    // Corners of 300×100 under matrix(1, 2, 2, 4, 0, 0) reach (500, 1000) -> max scroll (400, 900).
    let (max_x, max_y) = p.scroll_to(scroller, (2000., 2000.)).expect("scrolls");
    assert!(
        (max_x - 400.).abs() < 1.0,
        "expected max_x=400, got {max_x}"
    );
    assert!(
        (max_y - 900.).abs() < 1.0,
        "expected max_y=900, got {max_y}"
    );

    tap(&mut p, 50., 50., 0.);
    assert_eq!(p.hit(50., 50.), Some(scroller));
}

#[test]
fn singular_box_suppresses_scrollbars_and_reveal_walk_pictures() {
    let source = r##"component App
  view
    box width=300 height=300 background-color="#ffffff"
      scroll position="absolute" left=50 top=50 width=100 height=60 overflow-y="scroll" transform="rotate(17deg) matrix(0.1, 0.2, 0.3, 0.6, 0, 0)" transform-origin="0 0"
        box width=100 height=400
      box position="absolute" left=0 top=0 width=100 height=100 transform="skew(45deg, 45deg)"
        image "https://example.com/a.png" testId="pic" width=100 height=100
"##;
    let mut p = boot_raster(source, (300., 300.));
    p.brush.scrollbars.enabled = true;
    let _ = p.frame();
    assert!(
        p.brush.scrollbars.bars.is_empty(),
        "singular scroller must push no interactive scrollbar: {:?}",
        p.brush.scrollbars.bars.len()
    );

    let roots = p.host().roots();
    let scroll = std::collections::BTreeMap::new();
    let host = p.host();
    let hidden = |id| host.route_visibility(id).0;
    let presented = |id| host.presented(id);
    let clips = |id| host.presented_clip(id);
    let scene = crate::paint::reveal_walk::RevealScene {
        kernel: host.kernel(),
        hidden: &hidden,
        roots: &roots,
        presented: &presented,
        clips: &clips,
        scroll: &scroll,
        page: (0., 0.),
        viewport: (300., 300.),
    };
    let walked = crate::paint::reveal_walk::walk(&p.brush, &scene);
    assert!(
        walked.pictures.is_empty(),
        "singular box must hide its image from reveal_walk: {:?}",
        walked.pictures
    );
}

/// Android's Canvas reader, as it boots there: its recorder, its reader layers
/// and its shared-element flights on.
fn boot_canvas(source: &str, size: (f32, f32)) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        size,
        1.,
        std::path::PathBuf::new(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.host_mut().pin_lowering(true);
    p.host_mut().flights.enabled = true;
    let _ = p.frame();
    p
}

fn id_of(p: &Presenter<()>, test_id: &str) -> exact_kernel::ViewId {
    let kernel = p.host().kernel();
    kernel
        .node_by_key(kernel.find_by_test_id(test_id)[0])
        .unwrap()
        .id
}

#[test]
fn the_canvas_reader_draws_a_sheared_box_and_takes_hits_where_drawn() {
    let source = r##"component App
  state hits = 0
  action hit
    hits = hits + 1
  view
    column width=300 height=200 padding=40 background-color="#ffffff"
      box testId="skew" width=120 height=60 background-color="#2563eb" transform="skewX(20deg)" transform-origin="0 0" press=hit
      text testId="hits" `hits: ${hits}`
"##;
    let mut p = boot_canvas(source, (300., 200.));
    let skew = id_of(&p, "skew");
    assert!(p.host().presented(skew).transform.is_some());
    let painted = p.boxes().iter().find(|b| b.id == skew).unwrap().rect;
    // The parallelogram's bounds: `60 * tan(20deg)` wider than the upright box.
    let wide = 120. + 60. * 20f32.to_radians().tan();
    assert!(
        (painted.0 - 40.).abs() < 1e-3 && (painted.2 - wide).abs() < 1e-3,
        "{painted:?}"
    );
    // As the desktop's taps (`sheared_box_draws_parallelogram_and_takes_hits_where_drawn`).
    tap(&mut p, 56., 95., 0.);
    tap(&mut p, 166., 45., 50.);
    assert_eq!(text_of(&p, "hits"), "hits: 0");
    tap(&mut p, 64., 95., 100.);
    tap(&mut p, 176., 95., 150.);
    tap(&mut p, 157., 45., 200.);
    assert_eq!(text_of(&p, "hits"), "hits: 3");
}

/// The overflow a transform makes is measured once for every host: the Canvas
/// reader's scrollers, lists and collapsed scales reach as Chromium's do.
#[test]
fn the_canvas_reader_measures_overflow_under_transforms_as_chromium_does() {
    let cases = [
        (
            r##"component App
  view
    scroll testId="sc" width=100 height=100 overflow="auto"
      box width=100 height=60 transform="skewX(45deg)" transform-origin="0 0"
"##,
            (60., 0.),
        ),
        (
            r##"component App
  view
    list testId="sc" display="flex" flex-direction="row" width=100 height=60
      for i in range(1) key=i
        box width=100 height=60 transform="skewX(45deg)" transform-origin="0 0"
"##,
            (60., 0.),
        ),
        (
            r##"component App
  view
    scroll testId="sc" width=100 height=100 overflow="auto"
      box width=300 height=50 scale=0
"##,
            (200., 0.),
        ),
    ];
    for (source, max) in cases {
        let mut p = boot_canvas(source, (100., 100.));
        let scroller = id_of(&p, "sc");
        let shown = (p.scrollers_at(10., 10.).chain.into_iter())
            .find(|s| s.id == scroller)
            .map(|s| s.max);
        assert_eq!(shown, Some(max), "{source}");
    }
}

/// A layer whose reader plays `scale` draws the `transform` list inside it, as
/// CSS composes the list after `rotate` and `scale`, and takes hits through
/// the box's `rotate` and `scale` and then the list.
#[test]
fn a_reader_played_scale_keeps_the_list_drawn_and_hit() {
    let source = r##"keyframes hold
  from scale=1
  to scale=1
component App
  state hits = 0
  state held = false
  action hit
    hits = hits + 1
  action hold
    held = true
  view
    column width=300 height=300 padding=40 background-color="#ffffff"
      box testId="skew" width=100 height=100 background-color="#2563eb" rotate="90deg" transform="skewX(45deg)" animation=(held ? "hold 10s linear both" : "none") press=hit
      box testId="hold" width=20 height=20 press=hold
      text testId="hits" `hits: ${hits}`
"##;
    let mut p = boot_canvas(source, (300., 300.));
    let hold = id_of(&p, "hold");
    assert!(p
        .host_mut()
        .dispatch_at(hold, exact_runner::Event::Press, 0.)
        .is_none());
    p.after_commit();
    let key = p.host().kernel().find_by_test_id("skew")[0];
    assert_eq!(
        p.host().lowered_mask(key),
        crate::host::lower::LOWER_TRANSFORM,
        "the reader plays the scale"
    );
    let _ = p.frame();
    // About the centre (90, 90), a point (u, v) from it is drawn at
    // (90 - v, 90 + u + v): the shear, then the quarter turn.
    tap(&mut p, 130., 130., 0.);
    assert_eq!(text_of(&p, "hits"), "hits: 0", "under the shear alone");
    tap(&mut p, 130., 50., 50.);
    assert_eq!(text_of(&p, "hits"), "hits: 1");
}

/// A reader-played transform samples at hit time and composes the static
/// `transform` list in CSS order: resting `translate="100px 0px"` held at zero
/// by keyframes hits at `(20, 20)` and misses `(120, 20)`, a moving slide
/// composed with `skewX(45deg)` hits where it moved at 500 ms without repainting,
/// and a played `scale=0` takes no hit.
#[test]
fn a_reader_played_transform_samples_at_hit_time_and_composes_the_list() {
    let start_go = |p: &mut Presenter<()>| {
        let go = id_of(p, "go");
        assert!(p
            .host_mut()
            .dispatch_at(go, exact_runner::Event::Press, 0.)
            .is_none());
        p.after_commit();
        let _ = p.frame();
    };
    // Astra #1: resting translate="100px 0px" overridden by keyframes holding 0.
    {
        let source = r##"keyframes at_zero
  from translate="0px 0px"
  to translate="0px 0px"
component App
  state on = false
  state hits = 0
  action go
    on = true
  action hit
    hits = hits + 1
  view
    box width=200 height=80 background-color="#ffffff"
      box testId="t" position="absolute" left=0 top=0 width=40 height=40 background-color="#2563eb" translate="100px 0px" animation=(on ? "at_zero 10s linear both" : "none") press=hit
      box testId="go" position="absolute" left=160 top=50 width=20 height=20 press=go
      text testId="hits" `hits: ${hits}`
"##;
        let mut p = boot_canvas(source, (200., 80.));
        start_go(&mut p);
        let key = p.host().kernel().find_by_test_id("t")[0];
        assert_eq!(
            p.host().lowered_mask(key),
            crate::host::lower::LOWER_TRANSFORM,
        );
        tap(&mut p, 120., 20., 0.);
        assert_eq!(
            text_of(&p, "hits"),
            "hits: 0",
            "resting translate base must miss"
        );
        tap(&mut p, 20., 20., 50.);
        assert_eq!(text_of(&p, "hits"), "hits: 1", "played origin must hit");
    }

    // Moving keyframes + static skewX(45deg) sampled at 500 ms without repainting.
    {
        let source = r##"keyframes slide
  from translate="0px 0px"
  to translate="100px 0px"
component App
  state on = false
  state hits = 0
  action go
    on = true
  action hit
    hits = hits + 1
  view
    box width=220 height=80 background-color="#ffffff"
      box testId="s" position="absolute" left=0 top=0 width=40 height=40 background-color="#2563eb" transform="skewX(45deg)" transform-origin="0 0" animation=(on ? "slide 1s linear both" : "none") press=hit
      box testId="go" position="absolute" left=180 top=50 width=20 height=20 press=go
      text testId="hits" `hits: ${hits}`
"##;
        let mut p = boot_canvas(source, (220., 80.));
        start_go(&mut p);
        let key = p.host().kernel().find_by_test_id("s")[0];
        assert_eq!(
            p.host().lowered_mask(key),
            crate::host::lower::LOWER_TRANSFORM,
        );
        // At t=0: skewX(45deg) maps y=30 to x ∈ [30..70]. At t=500ms: x ∈ [80..120].
        tap(&mut p, 50., 30., 0.);
        assert_eq!(
            text_of(&p, "hits"),
            "hits: 1",
            "at t=0 hits sheared box at origin"
        );
        // No p.frame() call: hit-time sampling at 500 ms moves hit region by +50 px.
        tap(&mut p, 50., 30., 500.);
        assert_eq!(
            text_of(&p, "hits"),
            "hits: 1",
            "at t=500ms old origin misses"
        );
        tap(&mut p, 100., 30., 500.);
        assert_eq!(
            text_of(&p, "hits"),
            "hits: 2",
            "at t=500ms shifted sheared box hits"
        );
    }

    // Reader-played scale held at 0 (singular) takes no hit.
    {
        let source = r##"keyframes gone
  from scale=0
  to scale=0
component App
  state on = false
  state hits = 0
  action go
    on = true
  action hit
    hits = hits + 1
  view
    box width=100 height=100 background-color="#ffffff"
      box testId="z" position="absolute" left=0 top=0 width=40 height=40 background-color="#2563eb" animation=(on ? "gone 10s linear both" : "none") press=hit
      box testId="go" position="absolute" left=70 top=70 width=20 height=20 press=go
      text testId="hits" `hits: ${hits}`
"##;
        let mut p = boot_canvas(source, (100., 100.));
        start_go(&mut p);
        let key = p.host().kernel().find_by_test_id("z")[0];
        assert_eq!(
            p.host().lowered_mask(key),
            crate::host::lower::LOWER_TRANSFORM,
        );
        tap(&mut p, 20., 20., 0.);
        assert_eq!(
            text_of(&p, "hits"),
            "hits: 0",
            "singular played scale=0 must take no hit"
        );
    }
}

#[test]
fn retained_content_region_captures_transformed_svg_child() {
    use crate::content_region::ContentRegionRegistration;
    use std::time::{Duration, Instant};

    let _service = crate::content_region::test_service();
    crate::content_region::test_wait_idle();
    let source = r##"component App
  view
    box id="owner" width=100 height=100 overflow="hidden"
      scroll id="content" width=100 height=100
        svg width=40 height=40 viewBox="0 0 40 40"
          rect width=10 height=10 transform="translate(4 0)" fill="#ff0000"
      text "Pending" id="pending" position="absolute"
"##;
    let plan = crate::test_plan(source);
    let (mut p, error) = Presenter::boot_region_with_fixture_fonts(
        &plan,
        (),
        (100., 100.),
        1.,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
        ContentRegionRegistration {
            activate: None,
            owner: "owner",
            content: "content",
            pending: "pending",
        },
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let _ = p.frame();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !p
        .host()
        .content_region()
        .unwrap()
        .receipt()
        .unwrap()
        .current
    {
        assert!(Instant::now() < deadline, "content_region watchdog");
        assert!(p.host().content_region().unwrap().refusal().is_none());
        std::thread::sleep(Duration::from_millis(1));
        assert!(p.pump(0.0).is_none());
    }
    let pixmap = p.frame();
    let region = p.host().content_region().unwrap();
    assert!(
        region.refusal().is_none(),
        "SVG child transform must not refuse retained content capture: {:?}",
        region.refusal()
    );
    assert!(
        p.brush
            .region_scroll_bounds(region, region.binding().content)
            .is_some(),
        "retained Picture must capture with transformed SVG child"
    );
    let px = pixel(&pixmap, 8, 5);
    assert!(
        px[0] > 200 && px[1] < 40 && px[2] < 40,
        "transformed SVG rect draws inside retained content region: {px:?}"
    );
}

/// The frame `p` shows, recorded on tape and replayed into a fresh raster.
fn replayed(p: &mut Presenter<()>, size: (f32, f32)) -> tiny_skia::Pixmap {
    use crate::paint::{self, Backend};
    let recorded = {
        let host = &p.host;
        let roots = host.roots();
        let scene = paint::Scene {
            kernel: host.kernel(),
            hidden: &|_| false,
            roots: &roots,
            presented: &|id| host.presented(id),
            transformed_presented: host.transformed_presented(),
            paths: &|_| None,
            filters: &|_| None,
            clips: &|_| None,
            scroll: &Default::default(),
            page: (0., 0.),
            images: &Default::default(),
            focus: None,
            selection: None,
            caret_upstream: false,
            controls: &Default::default(),
            chosen: &Default::default(),
            menu: None,
            pointer: None,
        };
        p.brush.record_layer(|painter| {
            let _ = painter.paint(&scene, size);
        })
    };
    let mut raster = crate::raster::Raster::new();
    raster.begin(size.0, size.1, 1.);
    recorded.replay(
        &mut raster,
        &mut p.brush.text.borrow_mut(),
        tiny_skia::Transform::identity(),
    );
    raster.finish().unwrap()
}

#[test]
fn taped_non_upright_filter_preserves_nested_filtered_child() {
    // Case 1: offscreen box translated onscreen with reflection + nested filter.
    {
        let source = r##"component App
  view
    box width=200 height=100 background-color="#ffffff"
      box position="absolute" left=250 top=0 width=40 height=40 translate="-200px 0" scale="-1 1" filter="brightness(0.9)"
        box width=40 height=40 background-color="#ff0000" filter="brightness(0.8)"
"##;
        let mut p = boot_raster(source, (200., 100.));
        let live = p.frame();
        // Box at left=250, width=40 with translate="-200px 0" scale="-1 1" lands at x ∈ [50..90], y ∈ [0..40].
        let live_px = pixel(&live, 70, 20);
        assert!(
            live_px[0] > 150 && live_px[1] < 20 && live_px[2] < 20,
            "live paint draws nested filtered box onscreen: {live_px:?}"
        );

        let replayed = replayed(&mut p, (200., 100.));
        let replay_px = pixel(&replayed, 70, 20);
        assert!(
            replay_px[0] > 150 && replay_px[1] < 20 && replay_px[2] < 20,
            "taped non-upright Filter::replay must keep nested filtered child onscreen: {replay_px:?}"
        );
    }

    // Case 2: 400x100 scaled-down + sheared box with 400x100 nested filtered child must not clip right half at x=200.
    {
        let wide = r##"component App
  view
    box width=260 height=100 background-color="#ffffff"
      box position="absolute" left=0 top=0 width=400 height=100 transform="scale(0.5) skewX(45deg)" transform-origin="0 0" filter="brightness(0.9)"
        box width=400 height=100 background-color="#ff0000" filter="brightness(0.8)"
"##;
        let mut pw = boot_raster(wide, (260., 100.));
        let live_w = pw.frame();
        // At y=25 (local y=50), local x=300 maps to screen x = 0.5*(300 + 50) = 175.
        let live_w_px = pixel(&live_w, 175, 25);
        assert!(
            live_w_px[0] > 150 && live_w_px[1] < 20 && live_w_px[2] < 20,
            "live paint draws right half of scaled-down nested filter: {live_w_px:?}"
        );
        let replayed_w = replayed(&mut pw, (260., 100.));
        let replay_w_px = pixel(&replayed_w, 175, 25);
        assert!(
            replay_w_px[0] > 150 && replay_w_px[1] < 20 && replay_w_px[2] < 20,
            "taped scaled-down non-upright Filter::replay must not clip right half: {replay_w_px:?}"
        );
    }
}

/// A filter nested in a sheared, filtered box pictures what its parent's
/// picture covers, not the window: the parent's shadow falls onscreen from a
/// box that is offscreen, and keeps the filtered child it is cast from, live
/// and replayed, whether the child is sheared with it or turned upright again.
#[test]
fn a_nested_filter_keeps_the_source_its_sheared_parents_shadow_reads() {
    for child in [
        "",
        r#" transform="matrix(1,0,-0.1,1,0,0)" transform-origin="0 0""#,
    ] {
        let source = format!(
            r##"component App
  view
    box width=120 height=80 background-color="#ffffff"
      box position="absolute" left=20 top=20 width=20 height=20 transform="matrix(1,0,0.1,1,-52,0)" transform-origin="0 0" filter="drop-shadow(80px 0px 0px #000000)"
        box width=20 height=20 background-color="#ff0000" filter="brightness(0.9)"{child}
"##
        );
        let mut p = boot_raster(&source, (120., 80.));
        // The box lies left of x = 0; its shadow, 80px along its x axis, covers (57, 30).
        let live = p.frame();
        let replayed = replayed(&mut p, (120., 80.));
        for (what, frame) in [("live", &*live), ("replayed", &replayed)] {
            let px = pixel(frame, 57, 30);
            assert!(
                px[0] < 20 && px[1] < 20 && px[2] < 20,
                "{what}, child{child}: {px:?}"
            );
        }
    }
}

/// A software warp lands in its backing's own pixels. In a filter's picture
/// of a box sheared 20 to 1, a 3D child's warp allocates the 100×100 backing,
/// not the 2,100-wide bounds of the backing on the frame.
#[test]
fn a_warp_into_a_sheared_picture_allocates_no_more_than_the_picture() {
    use crate::paint::Backend;
    let shear = tiny_skia::Transform::from_row(1., 0., 20., 1., 0., 0.);
    let mut picture = crate::raster::Raster::transparent_view(
        crate::paint::space::inverse_affine(shear).unwrap(),
    );
    picture.begin(100., 100., 1.);
    let mut source = tiny_skia::Pixmap::new(100, 100).unwrap();
    source.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
    let on_frame = [1., 20., 0., 0., 1., 0., 0., 0., 1.];
    let (pixels, rect) = crate::placement::warp_soft(
        &source,
        on_frame,
        [[0., 0., 1.]; 2],
        1.,
        picture.pixel_space().unwrap(),
    )
    .unwrap();
    assert_eq!((pixels.width(), pixels.height()), (100, 100));
    assert_eq!(rect, (0., 0., 100., 100.));
    picture.backing_image(std::sync::Arc::new(pixels), rect);
    let painted = picture.finish().unwrap();
    assert_eq!(pixel(&painted, 50, 50), [255, 0, 0, 255]);
}

#[test]
fn reflected_3d_image_with_hidden_backface_stays_visible_in_reveal_walk() {
    let source = r##"component App
  view
    box width=340 height=120 background-color="#ffffff"
      box position="absolute" left=0 top=0 width=100 height=100 translate="0px 0px 1px" transform="matrix(-1, 0, 0, 1, 0, 0)" backface-visibility="hidden"
        image "https://example.com/front.png" testId="front" width=100 height=100
      box position="absolute" left=110 top=0 width=100 height=100 rotate="180deg y" backface-visibility="hidden"
        image "https://example.com/back.png" testId="back" width=100 height=100
      box position="absolute" left=220 top=0 width=100 height=100 rotate="180deg y" transform="matrix(-1, 0, 0, 1, 0, 0)" backface-visibility="hidden"
        image "https://example.com/back-reflect.png" testId="back-reflect" width=100 height=100
"##;
    let mut p = boot_raster(source, (340., 120.));
    let _ = p.frame();
    let id_of = |name: &str| {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let (front, back, back_reflect) = (id_of("front"), id_of("back"), id_of("back-reflect"));
    let roots = p.host().roots();
    let scene = crate::paint::reveal_walk::RevealScene {
        kernel: p.host().kernel(),
        hidden: &|_| false,
        roots: &roots,
        presented: &|id| p.host().presented(id),
        clips: &|_| None,
        scroll: &Default::default(),
        page: (0., 0.),
        viewport: (340., 120.),
    };
    let walked = crate::paint::reveal_walk::walk(&p.brush, &scene);
    let ids: Vec<u32> = walked.pictures.iter().map(|pic| pic.id).collect();
    assert!(
        ids.contains(&front),
        "reflected box with hidden backface must stay visible in reveal_walk: {ids:?}"
    );
    assert!(
        !ids.contains(&back),
        "rotateY(180deg) with hidden backface must be culled in reveal_walk: {ids:?}"
    );
    assert!(
        !ids.contains(&back_reflect),
        "rotateY(180deg) + 2D reflection with hidden backface must be culled in reveal_walk: {ids:?}"
    );
}

#[test]
fn animated_skew_and_scale_box_paints_and_hits_at_midpoint() {
    let source = r##"keyframes slant
  from transform="none"
  to transform="skewX(20deg) scaleY(1.2)"

component App
  state hits = 0
  action hit
    hits = hits + 1
  view
    column width=300 height=200 padding=40 background-color="#ffffff"
      box testId="skew" width=120 height=60 background-color="#2563eb" transform-origin="0 0" animation="slant 1s linear both" press=hit
      text testId="hits" `hits: ${hits}`
"##;
    let mut p = boot_raster(source, (300., 200.));
    let _ = p.frame();
    // Advance to t = 500ms: skewX(10deg) scaleY(1.1) about (0, 0).
    p.advance(500.);
    let pixmap = p.frame();

    let blue_span = |y: u32| {
        let mut lo = None;
        let mut hi = 0;
        for x in 0..pixmap.width() {
            let [r, _, b, _] = pixel(&pixmap, x, y);
            if b > 180 && r < 100 {
                lo.get_or_insert(x);
                hi = x;
            }
        }
        (lo.unwrap(), hi)
    };
    // At t = 0.5, scaleY = 1.1 makes box height 66 (y in [40, 106]), and skewX(10deg)
    // shifts row y = 40 + dy right by dy * tan(10deg) ~= dy * 0.1763.
    // At y = 100 (dy = 60): x in [40 + 10.58, 160 + 10.58] = [51, 170].
    let (lo, hi) = blue_span(100);
    assert!((50..=52).contains(&lo), "expected left edge ~51, got {lo}");
    assert!(
        (169..=171).contains(&hi),
        "expected right edge ~170, got {hi}"
    );

    // Outside left sheared edge at y = 100 (x = 46) misses; inside right overhang (x = 166) hits.
    tap(&mut p, 46., 100., 500.);
    assert_eq!(text_of(&p, "hits"), "hits: 0");
    tap(&mut p, 166., 100., 500.);
    assert_eq!(text_of(&p, "hits"), "hits: 1");

    // Advance to t = 1000ms: full skewX(20deg) scaleY(1.2), height 72 (y in [40, 112]).
    p.advance(1000.);
    let pixmap_end = p.frame();
    let [r, _, b, _] = pixel(&pixmap_end, 178, 108);
    assert!(
        b > 180 && r < 100,
        "full skewX(20deg) scaleY(1.2) reaches (178, 108)"
    );
}

#[test]
fn transition_box_transform_interpolates_and_clears_to_none() {
    let source = r##"component App
  state open = false
  action toggle
    open = !open
  view
    column width=300 height=200 padding=40 background-color="#ffffff"
      box testId="card" width=120 height=60 background-color="#2563eb" transform-origin="0 0" transform=(open ? "skewX(20deg)" : "none") transition="transform 1s linear" press=toggle
"##;
    let mut p = boot_raster(source, (300., 200.));
    let _ = p.frame();
    let card_id = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("card")[0]).unwrap().id
    };
    assert!(p.host().presented(card_id).transform.is_none());

    // Tap to start transition from `none` to `skewX(20deg)` (`pointer_up` fires at t = 16ms).
    tap(&mut p, 80., 60., 0.);
    let _ = p.frame();
    p.advance(516.);
    let _ = p.frame();
    let mid = p
        .host()
        .presented(card_id)
        .transform
        .expect("midpoint transform");
    let expected_c = (10.0_f64.to_radians()).tan();
    assert!(
        (mid.matrix[2] - expected_c).abs() < 1e-4,
        "midpoint skewX(10deg) c={}, got {}",
        expected_c,
        mid.matrix[2]
    );
    assert!(!mid.singular);

    // Finish at t = 1016ms, then toggle back to `none` (`pointer_up` at 1032ms).
    p.advance(1016.);
    let _ = p.frame();
    tap(&mut p, 100., 60., 1016.);
    let _ = p.frame();
    p.advance(2032.);
    let _ = p.frame();
    assert!(
        p.host().presented(card_id).transform.is_none(),
        "transition back to none clears presented box transform"
    );
}
