use super::*;
use crate::Runner;
use exact_kernel::{BlockAxis, HostBlock, Offer};

fn fixture(panel: &str, route: &str) -> (Runner<()>, Scrolled) {
    scene(panel, route, "", "")
}

fn scene(panel: &str, route: &str, before: &str, after: &str) -> (Runner<()>, Scrolled) {
    let source = format!(
        r#"component App
  view
    box id="page" width=400 height=400
      box id="owner" position="absolute" left=20 top=30 width=200 height=200 overflow="clip"
{before}        box id="panel" role="tabpanel" width=200 height=100 overflow="hidden" {panel}
          box id="stack" width=200 height=80 overflow="clip"
            box id="route" width=200 height=250 {route}
              box id="target" position="absolute" left=20 top=150 width=40 height=100
            box id="ordinary" position="absolute" left=100 top=150 width=40 height=100
{after}
"#
    );
    let mut r = Runner::boot(
        contract::compile(&source).unwrap(),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let owner = view_of(r.kernel(), "owner").unwrap();
    let mut scrolled = Scrolled::default();
    for (id, height) in [("panel", 100.0), ("route", 250.0)] {
        let view = view_of(r.kernel(), id).unwrap();
        r.kernel_mut()
            .set_host_block(
                view,
                Some(HostBlock {
                    tactic: Default::default(),
                    width: BlockAxis::Is(200.0),
                    height: BlockAxis::Is(height),
                }),
            )
            .unwrap();
        scrolled.place(
            r.kernel(),
            view,
            Some(([0.0, 0.0, 200.0, f64::from(height)], owner, None)),
        );
    }
    let root = r.roots()[0];
    r.kernel_mut()
        .compute_layout(root, Offer::definite(400.0, 400.0))
        .unwrap();
    (r, scrolled)
}

fn read(r: &Runner<()>, scrolled: &Scrolled, x: f64, y: f64, expected: &[&str]) {
    let env = GeometryEnv::new(r.kernel(), scrolled, &KERNEL, &[]);
    let args = [Value::Number(x), Value::Number(y)];
    assert_eq!(
        env.read(r.plan(), Stdlib::ElementFromPoint, &args),
        Some(
            expected
                .first()
                .map_or(Value::NONE, |id| Value::some(Value::str(id)))
        ),
        "elementFromPoint at ({x}, {y})"
    );
    assert_eq!(
        env.read(r.plan(), Stdlib::ElementsFromPoint, &args),
        Some(Value::list(
            expected.iter().map(|id| Value::str(id)).collect()
        )),
        "elementsFromPoint at ({x}, {y})"
    );
}

#[test]
fn a_placed_route_escapes_intervening_clips_but_keeps_its_holders_clip() {
    for panel in ["", "translate=\"500px 0\" rotate=90 scale=0"] {
        let (r, scrolled) = fixture(panel, "");
        let target = view_of(r.kernel(), "target").unwrap();
        let ordinary = view_of(r.kernel(), "ordinary").unwrap();
        let frame = kernel_frame(r.kernel(), &scrolled, target);
        assert_eq!(
            (frame.x, frame.y, frame.width, frame.height),
            (40.0, 180.0, 40.0, 100.0)
        );
        let (_, _, visible, ratio) = intersection(r.kernel(), &scrolled, target);
        assert!(visible);
        assert_eq!(ratio, 0.5);
        assert_eq!(intersection(r.kernel(), &scrolled, ordinary).3, 0.0);
        read(
            &r,
            &scrolled,
            50.0,
            190.0,
            &["target", "route", "owner", "page"],
        );
        read(&r, &scrolled, 130.0, 190.0, &["route", "owner", "page"]);
        read(&r, &scrolled, 50.0, 240.0, &["page"]);
    }
}

#[test]
fn a_placed_route_keeps_logical_inheritance_and_subtree_suppression() {
    for (panel, route, shown) in [
        ("pointer-events=\"none\"", "", false),
        ("visibility=\"hidden\"", "", false),
        ("pointer-events=\"none\"", "pointer-events=\"auto\"", true),
        ("visibility=\"hidden\"", "visibility=\"visible\"", true),
        (
            "inert=true",
            "pointer-events=\"auto\" visibility=\"visible\"",
            false,
        ),
        ("display=\"none\"", "", false),
    ] {
        let (r, scrolled) = fixture(panel, route);
        if panel == "display=\"none\"" {
            let target = r.kernel().find_by_id("target")[0];
            assert!(r
                .kernel()
                .arena()
                .flags(target.index)
                .has(NodeFlags::HIDDEN));
        }
        read(
            &r,
            &scrolled,
            50.0,
            190.0,
            if shown {
                &["target", "route", "owner", "page"]
            } else {
                &["owner", "page"]
            },
        );
    }
}

#[test]
fn a_placed_route_keeps_its_logical_paint_order() {
    let before = "        box id=\"back\" position=\"absolute\" left=20 top=150 width=40 height=100 z-index=-1\n";
    let after = "        box id=\"toast\" position=\"absolute\" left=20 top=150 width=40 height=100 z-index=1\n";
    for (panel, expected) in [
        (
            "z-index=0",
            vec!["toast", "target", "route", "back", "owner", "page"],
        ),
        (
            "z-index=2",
            vec!["target", "route", "toast", "back", "owner", "page"],
        ),
    ] {
        let (r, scrolled) = scene(panel, "", before, after);
        read(&r, &scrolled, 50.0, 190.0, &expected);
    }
}

#[test]
fn a_top_layer_route_replaces_its_ordinary_placement() {
    let (r, mut scrolled) = fixture("", "");
    let route = view_of(r.kernel(), "route").unwrap();
    let target = view_of(r.kernel(), "target").unwrap();
    let rect = [100.0, 100.0, 200.0, 250.0];
    scrolled.top_layer_frames(r.kernel(), &[(route, rect, None)], None);
    let frame = kernel_frame(r.kernel(), &scrolled, target);
    assert_eq!((frame.x, frame.y), (120.0, 250.0));
    assert_eq!(intersection(r.kernel(), &scrolled, target).3, 1.0);
    read(&r, &scrolled, 130.0, 270.0, &["target", "route", "page"]);
    scrolled.top_layer_frames(r.kernel(), &[(route, rect, None)], Some(0));
    read(&r, &scrolled, 130.0, 270.0, &["target", "route"]);
}

#[test]
fn an_allocation_without_a_block_clips_without_moving_or_resizing_its_subtree() {
    let (r, mut scrolled) = fixture("", "");
    let owner = view_of(r.kernel(), "owner").unwrap();
    let page = view_of(r.kernel(), "page").unwrap();
    let target = view_of(r.kernel(), "target").unwrap();
    for (sx, sy) in [(0., 0.), (10., 15.)] {
        scrolled.note(r.kernel(), Some(page), sx, sy);
        scrolled.place(
            r.kernel(),
            owner,
            Some(([20. - sx, 30. - sy, 40., 200.], page, None)),
        );
        let frame = kernel_frame(r.kernel(), &scrolled, target);
        assert_eq!(
            (frame.x, frame.y, frame.width, frame.height),
            (40. - sx, 180. - sy, 40., 100.)
        );
        assert_eq!(intersection(r.kernel(), &scrolled, target).3, 0.25);
        read(
            &r,
            &scrolled,
            50. - sx,
            190. - sy,
            &["target", "route", "owner", "page"],
        );
        read(&r, &scrolled, 70. - sx, 190. - sy, &["page"]);
        scrolled.place(r.kernel(), owner, None);
        assert_eq!(intersection(r.kernel(), &scrolled, target).3, 0.5);
        read(
            &r,
            &scrolled,
            70. - sx,
            190. - sy,
            &["target", "route", "owner", "page"],
        );
    }
}

#[test]
fn a_released_block_does_not_leave_a_clip_on_its_ordinary_subtree() {
    let (mut r, mut scrolled) = fixture("", "");
    let route = view_of(r.kernel(), "route").unwrap();
    let stack = view_of(r.kernel(), "stack").unwrap();
    scrolled.place(r.kernel(), route, Some(([0., 0., 40., 80.], stack, None)));
    let slot = r.kernel().arena().slot_of(route).unwrap();
    assert!(scrolled.placed_block(r.kernel(), slot).is_some());
    assert!(block_clip(
        r.kernel(),
        &scrolled,
        slot,
        r.kernel().node(route).unwrap().frame
    )
    .is_some());
    r.kernel_mut().set_host_block(route, None).unwrap();
    assert!(scrolled.placed_block(r.kernel(), slot).is_none());
    assert!(block_clip(
        r.kernel(),
        &scrolled,
        slot,
        r.kernel().node(route).unwrap().frame
    )
    .is_none());
}

#[test]
fn an_allocation_without_a_block_keeps_agent_absolute_in_layout_space() {
    let source = r#"component App
  view
    box id="page" width=600 height=400
      box id="list" width=600 height=400 overflow-y="auto" translate="-100px 0"
        box id="row" position="absolute" left=400 top=180 width=100 height=100 translate="0 20px"
"#;
    let mut r = Runner::boot(
        contract::compile(source).unwrap(),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let root = r.roots()[0];
    r.kernel_mut()
        .compute_layout(root, Offer::definite(600., 400.))
        .unwrap();
    let page = view_of(r.kernel(), "page").unwrap();
    let list = view_of(r.kernel(), "list").unwrap();
    let row = view_of(r.kernel(), "row").unwrap();
    let mut scrolled = Scrolled::default();
    scrolled.note(r.kernel(), Some(list), 0., 100.);
    for placement in [None, Some(([0., 0., 320., 400.], page, None)), None] {
        scrolled.place(r.kernel(), list, placement);
        let frame = r.kernel().node(row).unwrap().frame;
        let shown = kernel_frame(r.kernel(), &scrolled, row);
        let absolute = scrolled.agent_frame(r.kernel(), row, frame);
        assert_eq!((shown.x, shown.y), (300., 100.));
        assert_eq!((absolute.x, absolute.y), (400., 180.));
        let (_, _, inside, ratio) = intersection(r.kernel(), &scrolled, row);
        assert!(inside);
        assert_eq!(ratio, if placement.is_some() { 0.2 } else { 1. });
    }
}

#[test]
fn negative_z_bounds_and_hits_follow_the_presented_turn() {
    for rotate in ["0 0 -1 90deg", "-90deg"] {
        let source = format!(
            r#"component App
  view
    box id="target" width=100 height=100 rotate="{rotate}" transform-origin="0 0"
"#
        );
        let mut r = Runner::boot(
            contract::compile(&source).unwrap(),
            (),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let root = r.roots()[0];
        r.kernel_mut()
            .compute_layout(root, Offer::definite(400., 400.))
            .unwrap();
        let scrolled = Scrolled::default();
        let target = view_of(r.kernel(), "target").unwrap();
        let rect = kernel_frame(r.kernel(), &scrolled, target);
        for (actual, expected) in [rect.x, rect.y, rect.width, rect.height]
            .into_iter()
            .zip([0., -100., 100., 100.])
        {
            assert!((actual - expected).abs() < 1e-5, "{rotate}: {rect:?}");
        }
        read(&r, &scrolled, 50., -50., &["target"]);
        read(&r, &scrolled, -50., 50., &[]);
    }
}

#[test]
fn box_transform_frame_and_hits_follow_the_composed_parallelogram() {
    let source = r#"component App
  view
    box id="root" width=400 height=400
      box id="awning" position="absolute" left=20 top=30 width=100 height=40 transform="skewX(-3deg) scaleY(1.06)" transform-origin="50% 0"
      box id="composed" position="absolute" left=60 top=100 width=100 height=40 translate="12px -8px" rotate="15deg" scale="1.2 0.8" transform="skewX(-3deg) scaleY(1.06) translate(5px, -4px)" transform-origin="25% 10px"
      box id="shear" position="absolute" left=100 top=220 width=100 height=80 transform="skewX(-30deg)" transform-origin="50% 0"
      box id="singular" position="absolute" left=260 top=220 width=60 height=40 transform="matrix(1, 2, 2, 4, 0, 0)"
        box id="singular-child" width=60 height=40
      box id="rot-singular" position="absolute" left=100 top=100 width=100 height=100 transform-origin="0 0" transform="rotate(17deg) matrix(1, 2, 3, 6, 0, 0)"
        box id="rot-singular-child" width=100 height=100
      box id="flat-skew" position="absolute" left=260 top=280 width=60 height=40 transform="skew(45deg, 45deg)"
      box id="content-skew" position="absolute" left=0 top=200 width=100 height=40 padding-left=20 transform-box="content-box" transform-origin="0 0" transform="skewY(45deg)"
      box id="content-pct" position="absolute" left=0 top=0 width=100 height=40 box-sizing="border-box" padding-left=20 transform-box="content-box" translate="50% 0"
      box id="tiny-parent" position="absolute" left=280 top=0 width=100 height=100 scale=0.0000001 transform-origin="0 0"
        box id="tiny-child" width=100 height=100 scale=10000000 transform-origin="0 0"
      box id="tiny-clipped" position="absolute" left=280 top=110 width=100 height=100 overflow="hidden" scale=0.0000001 transform-origin="0 0"
        box id="tiny-clipped-child" width=100 height=100 scale=10000000 transform-origin="0 0"
      box id="skew90" position="absolute" left=20 top=320 width=60 height=40 transform="skewX(90deg) skewX(-90deg)"
      svg id="moved-svg" position="absolute" left=0 top=340 width=50 height=50 transform="translate(120,0)"
        rect width=50 height=50 transform="translate(300,0)"
"#;
    let mut r = Runner::boot(
        contract::compile(source).unwrap(),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let root = r.roots()[0];
    r.kernel_mut()
        .compute_layout(root, Offer::definite(400., 400.))
        .unwrap();
    let scrolled = Scrolled::default();

    // Awning frame equals the four corners of T(origin) · skewX(-3deg) · scaleY(1.06) · T(-origin).
    let awning = view_of(r.kernel(), "awning").unwrap();
    let awning_rect = kernel_frame(r.kernel(), &scrolled, awning);
    let dx = 40.0 * 1.06 * (-3.0_f64).to_radians().tan();
    for (actual, expected) in [
        awning_rect.x,
        awning_rect.y,
        awning_rect.width,
        awning_rect.height,
    ]
    .into_iter()
    .zip([20.0 + dx, 30.0, 100.0 - dx, 42.4])
    {
        assert!((actual - expected).abs() < 1e-4, "awning: {awning_rect:?}");
    }

    // All four rows composed: verify frame() equals box_transform mapped corners.
    let composed = view_of(r.kernel(), "composed").unwrap();
    let composed_rect = kernel_frame(r.kernel(), &scrolled, composed);
    let slot = r.kernel().arena().slot_of(composed).unwrap();
    let m = r
        .kernel()
        .arena()
        .box_transform(slot, r.kernel().arena().style(slot), 100.0, 40.0)
        .matrix;
    let [x0, y0, x1, y1] = mapped_rect(mul(shift(60.0, 100.0), m), [0., 0., 100., 40.]);
    let expected = [x0, y0, x1 - x0, y1 - y0];
    for (actual, expected_v) in [
        composed_rect.x,
        composed_rect.y,
        composed_rect.width,
        composed_rect.height,
    ]
    .into_iter()
    .zip(expected)
    {
        assert!(
            (actual - expected_v).abs() < 1e-5,
            "composed: {composed_rect:?} vs {expected:?}"
        );
    }

    // `transform-box="content-box"` resolves `transform-origin` against the content box
    // (including its padding offset from the border edge) and `translate` percentages against
    // the content box size (CSS Transforms 1 §5).
    let content_skew = view_of(r.kernel(), "content-skew").unwrap();
    let content_rect = kernel_frame(r.kernel(), &scrolled, content_skew);
    assert!(
        (content_rect.y - 180.0).abs() < 1e-5,
        "content-box skewY(45deg) y: {content_rect:?}"
    );
    read(&r, &scrolled, 5., 190., &["content-skew", "root"]);
    let content_pct = view_of(r.kernel(), "content-pct").unwrap();
    let content_pct_rect = kernel_frame(r.kernel(), &scrolled, content_pct);
    assert!(
        (content_pct_rect.x - 40.0).abs() < 1e-5,
        "content-box translate 50% of 80px content width: {content_pct_rect:?}"
    );
    // An outer `svg` applies its own `transform` once to its viewport, leaving inner shape
    // transforms to the SVG scene.
    let moved_svg = view_of(r.kernel(), "moved-svg").unwrap();
    let svg_rect = kernel_frame(r.kernel(), &scrolled, moved_svg);
    assert!(
        (svg_rect.x - 120.0).abs() < 1e-5 && (svg_rect.width - 50.0).abs() < 1e-5,
        "outer svg translate(120,0) frame: {svg_rect:?}"
    );

    // Sheared parallelogram hits: inside sheared corner hits; outside sheared edge inside bbox misses.
    read(&r, &scrolled, 68., 290., &["shear", "root"]);
    read(&r, &scrolled, 88., 230., &["root"]);
    read(&r, &scrolled, 175., 290., &["root"]);
    read(&r, &scrolled, 185., 230., &["shear", "root"]);

    // Singular matrices (including `rotate(17deg) matrix(1,2,3,6,0,0)` whose rounded product
    // has a tiny nonzero determinant) give no hit on the box or its children, passing through
    // to whatever lies behind (`composed` at (100, 100), `root` elsewhere).
    read(&r, &scrolled, 100., 100., &["composed", "root"]);
    for (x, y) in [(260., 220.), (290., 240.), (280., 300.)] {
        read(&r, &scrolled, x, y, &["root"]);
    }

    // Invertible tiny scale (det = 1e-14 < 1e-12) descends to its unscaled child unless clipped.
    let tiny_child = view_of(r.kernel(), "tiny-child").unwrap();
    let tiny_rect = kernel_frame(r.kernel(), &scrolled, tiny_child);
    assert!((tiny_rect.width - 100.0).abs() < 0.01, "{tiny_rect:?}");
    read(&r, &scrolled, 330., 50., &["tiny-child", "root"]);
    read(&r, &scrolled, 330., 160., &["root"]);
    // `skewX(90deg) skewX(-90deg)` composes to identity and hits the box (matching Chromium).
    read(&r, &scrolled, 50., 340., &["skew90", "root"]);
}

/// LLP 1127 D8: a split's list column, which its host shows beside the
/// stack's top, takes a point in its column though the detail's block spans
/// it (the detail's view on iOS 26, its content padded clear of the list),
/// and the detail takes a point past the column.
#[test]
fn a_route_shown_beside_the_top_takes_the_point_in_its_column() {
    let source = r#"component App
  view
    box id="root" navigationKey="detail" navigationBack="back" width=1000 height=400
      box navigationKey="list" id="list" position="absolute" left=0 top=0 right=0 bottom=0
        box id="row" width=300 height=40
      box navigationKey="detail" id="detail" position="absolute" left=0 top=0 right=0 bottom=0 padding-left=320
        box id="body" width=200 height=40
      box id="toast" position="absolute" left=0 top=60 width=150 height=40
      box id="tip" position="absolute" left=0 top=0 width=40 height=40
"#;
    let mut r = Runner::boot(
        contract::compile(source).unwrap(),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let root = view_of(r.kernel(), "root").unwrap();
    let mut scrolled = Scrolled::default();
    // The tip is a block its host places that is no route, as a popover is
    for (id, width) in [("list", 320.0), ("detail", 1000.0), ("tip", 40.0)] {
        let view = view_of(r.kernel(), id).unwrap();
        r.kernel_mut()
            .set_host_block(
                view,
                Some(HostBlock {
                    tactic: Default::default(),
                    width: BlockAxis::Is(width),
                    height: BlockAxis::Is(400.0),
                }),
            )
            .unwrap();
        scrolled.place(
            r.kernel(),
            view,
            Some(([0.0, 0.0, f64::from(width), 400.0], root, None)),
        );
    }
    let top = r.roots()[0];
    r.kernel_mut()
        .compute_layout(top, Offer::definite(1000.0, 400.0))
        .unwrap();
    let list = view_of(r.kernel(), "list").unwrap();
    assert!(
        r.kernel_mut()
            .set_host_block_shown(list, exact_kernel::BlockShown::Beside),
        "the list's block is shown beside the detail"
    );
    let env = GeometryEnv::new(r.kernel(), &scrolled, &KERNEL, &[]);
    let at = |x: f64, y: f64| {
        env.read(
            r.plan(),
            Stdlib::ElementFromPoint,
            &[Value::Number(x), Value::Number(y)],
        )
    };
    assert_eq!(
        at(100.0, 20.0),
        Some(Value::some(Value::str("row"))),
        "in the list's column"
    );
    assert_eq!(
        at(400.0, 20.0),
        Some(Value::some(Value::str("body"))),
        "past it, the detail"
    );
    assert_eq!(
        at(100.0, 80.0),
        Some(Value::some(Value::str("toast"))),
        "an overlay after the routes stays in front of the list, a placed block after it or not"
    );
}
