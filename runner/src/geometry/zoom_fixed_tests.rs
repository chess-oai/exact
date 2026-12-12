use super::*;
use crate::Runner;
use exact_kernel::{BlockAxis, HostBlock, Offer};

#[derive(Debug)]
struct FixedRects(Vec<(ViewId, Vec<[f64; 4]>)>);

impl InlineGeometry for FixedRects {
    fn answer(&self, _kernel: &Kernel, _owner: NodeKey, view: ViewId) -> InlineAnswer {
        self.0
            .iter()
            .find(|(id, _)| *id == view)
            .map_or(InlineAnswer::Unavailable, |(_, rects)| {
                InlineAnswer::Paragraph {
                    rects: rects.clone(),
                    provisional: false,
                }
            })
    }
}

fn boot_layout(source: &str, width: f32, height: f32) -> Runner<()> {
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
        .compute_layout(root, Offer::definite(width, height))
        .unwrap();
    r
}

fn assert_rect_close(actual: GeometryAnswer, expected: [f64; 4], label: &str) {
    assert!(!actual.unavailable, "{label}: expected available rect");
    for (got, want) in [actual.x, actual.y, actual.width, actual.height]
        .into_iter()
        .zip(expected)
    {
        assert!(
            (got - want).abs() < 1e-4,
            "{label}: got {actual:?}, want {expected:?}"
        );
    }
}

#[test]
fn scroll_zoom_maps_boxes_inline_runs_and_hits_only_when_noted() {
    let source = r#"component App
  view
    box id="root" width=300 height=200
      scroll id="port" width=300 height=200 overflow-x="auto" overflow-y="auto" -exact-min-zoom=1 -exact-max-zoom=4 padding=10
        box id="child" width=100 height=50 margin=5
          text id="para" width=80 height=20
            text id="run" "hi"
"#;
    let r = boot_layout(source, 300.0, 200.0);
    let port = view_of(r.kernel(), "port").unwrap();
    let child = view_of(r.kernel(), "child").unwrap();
    let run = view_of(r.kernel(), "run").unwrap();

    // Unnoted scroller (Apple path): keeps unzoomed layout coordinates.
    let mut scrolled = Scrolled::default();
    scrolled.inline = Some(std::rc::Rc::new(FixedRects(vec![(
        run,
        vec![[5.0, 4.0, 20.0, 12.0]],
    )])));
    assert_rect_close(
        kernel_frame(r.kernel(), &scrolled, child),
        [15.0, 15.0, 100.0, 50.0],
        "unnoted child",
    );
    assert_rect_close(
        kernel_frame(r.kernel(), &scrolled, run),
        [20.0, 19.0, 20.0, 12.0],
        "unnoted inline run",
    );

    // Noted at 1x: port border/scrollport is 320x220 (300x200 content-box + 10 padding),
    // so the 130x80 content centres with slack (95, 70).
    scrolled.note_zoom(r.kernel(), port, Some(1.0));
    assert_rect_close(
        kernel_frame(r.kernel(), &scrolled, child),
        [110.0, 85.0, 100.0, 50.0],
        "noted 1x child",
    );
    assert_rect_close(
        kernel_frame(r.kernel(), &scrolled, run),
        [115.0, 89.0, 20.0, 12.0],
        "noted 1x inline run",
    );
    assert_eq!(
        kernel_point(r.kernel(), &scrolled, 120.0, 95.0),
        Some(view_of(r.kernel(), "para").unwrap())
    );

    // Noted at 4x with scroll offset (50, 20): no slack, child scales 4x about its layout top-left.
    scrolled.note(r.kernel(), Some(port), 50.0, 20.0);
    scrolled.note_zoom(r.kernel(), port, Some(4.0));
    assert_rect_close(
        kernel_frame(r.kernel(), &scrolled, child),
        [-35.0, -5.0, 400.0, 200.0],
        "noted 4x child",
    );
    assert_rect_close(
        kernel_frame(r.kernel(), &scrolled, run),
        [-15.0, 11.0, 80.0, 48.0],
        "noted 4x inline run",
    );
    // Intersection clips the zoomed child against the 320x220 port.
    let (_, _, inside, ratio) = intersection(r.kernel(), &scrolled, child);
    assert!(inside);
    // Visible rect in 320x220 port is [0..320] x [0..195] -> area 62400 / 80000.
    assert!((ratio - 62400.0 / 80000.0).abs() < 1e-4, "ratio={ratio}");
}

#[test]
fn scroll_zoom_maps_scrollport_bar_matching_painter() {
    use exact_kernel::{NodeType, Op, StyleProps, StyleValue};
    let mut k = Kernel::with_monospace();
    let style = |id, pairs: &[(StyleId, StyleValue)]| {
        let mut patch = StyleProps::default();
        for (sid, val) in pairs {
            patch.set_dynamic(*sid, val).unwrap();
        }
        Op::SetStyle {
            id,
            patch: Box::new(patch),
        }
    };
    k.apply(
        0,
        1,
        &[
            Op::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            Op::CreateView {
                id: 2,
                node_type: NodeType::View,
            },
            Op::CreateView {
                id: 3,
                node_type: NodeType::View,
            },
            Op::AttachRoot { id: 1 },
            Op::SetChildren {
                id: 1,
                children: vec![2, 3],
            },
            style(
                1,
                &[
                    (StyleId::Width, StyleValue::Number(300.0)),
                    (StyleId::Height, StyleValue::Number(200.0)),
                    (StyleId::OverflowX, StyleValue::Text("auto".into())),
                    (StyleId::OverflowY, StyleValue::Text("auto".into())),
                    (StyleId::MinZoom, StyleValue::Number(1.0)),
                    (StyleId::MaxZoom, StyleValue::Number(4.0)),
                ],
            ),
            style(
                2,
                &[
                    (StyleId::Width, StyleValue::Number(200.0)),
                    (StyleId::Height, StyleValue::Number(150.0)),
                ],
            ),
            style(
                3,
                &[
                    (StyleId::SafeAreaBar, StyleValue::Text("top".into())),
                    (StyleId::Width, StyleValue::Number(300.0)),
                    (StyleId::Height, StyleValue::Number(20.0)),
                ],
            ),
        ],
    )
    .unwrap();
    k.compute_layout(1, Offer::definite(300.0, 200.0)).unwrap();
    assert!(k.arena().on_scrollport(k.arena().slot_of(3).unwrap()));

    let mut scrolled = Scrolled::default();
    scrolled.note(&k, Some(1), 50.0, 20.0);
    scrolled.note_zoom(&k, 1, Some(2.0));
    let bar_frame = k.node(3).unwrap().frame;
    let c_frame = k.node(2).unwrap().frame;
    let expected = [
        f64::from(c_frame.x) - 50.0 + 2.0 * (f64::from(bar_frame.x) - f64::from(c_frame.x) + 50.0),
        f64::from(c_frame.y) - 20.0 + 2.0 * (f64::from(bar_frame.y) - f64::from(c_frame.y) + 20.0),
        f64::from(bar_frame.width) * 2.0,
        f64::from(bar_frame.height) * 2.0,
    ];
    assert_rect_close(
        kernel_frame(&k, &scrolled, 3),
        expected,
        "noted 2x scrollport bar",
    );
}

#[test]
fn position_fixed_resolves_viewport_ancestor_and_block_containing_blocks() {
    let source = r#"component App
  view
    box id="root" width=400 height=400
      scroll id="mid" width=300 height=120 overflow-y="auto"
        box id="tall" width=300 height=600
          box id="vp-fixed" position="fixed" left=20 top=250 width=80 height=40
            text id="vp-para" width=80 height=20
              text id="vp-run" "fixed"
      box id="cb" position="absolute" left=40 top=30 width=200 height=150 translate="10px 20px" overflow="hidden"
        scroll id="inner" width=200 height=100 overflow-y="auto"
          box id="inner-tall" width=200 height=400
            box id="cb-fixed" position="fixed" left=15 top=110 width=60 height=30
              text id="cb-para" width=60 height=20
                text id="cb-run" "cb"
            box id="cb-clipped" position="fixed" left=15 top=180 width=60 height=30
"#;
    let r = boot_layout(source, 400.0, 400.0);
    let mid = view_of(r.kernel(), "mid").unwrap();
    let vp_fixed = view_of(r.kernel(), "vp-fixed").unwrap();
    let vp_run = view_of(r.kernel(), "vp-run").unwrap();
    let inner = view_of(r.kernel(), "inner").unwrap();
    let cb_fixed = view_of(r.kernel(), "cb-fixed").unwrap();
    let cb_run = view_of(r.kernel(), "cb-run").unwrap();
    let cb_clipped = view_of(r.kernel(), "cb-clipped").unwrap();

    let mut scrolled = Scrolled::default();
    scrolled.inline = Some(std::rc::Rc::new(FixedRects(vec![
        (vp_run, vec![[4.0, 2.0, 30.0, 14.0]]),
        (cb_run, vec![[3.0, 5.0, 20.0, 10.0]]),
    ])));
    // Scroll the page and both intermediate scrollers.
    scrolled.note(r.kernel(), None, 0.0, 80.0);
    scrolled.note(r.kernel(), Some(mid), 0.0, 150.0);
    scrolled.note(r.kernel(), Some(inner), 0.0, 90.0);

    // Viewport-fixed box and its inline run stay pinned to the viewport and escape `mid`'s clip.
    assert_rect_close(
        kernel_frame(r.kernel(), &scrolled, vp_fixed),
        [20.0, 250.0, 80.0, 40.0],
        "viewport fixed box",
    );
    assert_rect_close(
        kernel_frame(r.kernel(), &scrolled, vp_run),
        [24.0, 252.0, 30.0, 14.0],
        "viewport fixed inline run",
    );
    let (vp_root, _, vp_inside, vp_ratio) = intersection(r.kernel(), &scrolled, vp_fixed);
    assert_eq!(vp_root, None);
    assert!(vp_inside && (vp_ratio - 1.0).abs() < 1e-4);
    assert_eq!(
        kernel_point(r.kernel(), &scrolled, 50.0, 275.0),
        Some(vp_fixed)
    );

    // Transformed-ancestor CB box escapes `inner`'s scroll & clip, translates with `cb` (40+10, 30+20) - page(0,80).
    assert_rect_close(
        kernel_frame(r.kernel(), &scrolled, cb_fixed),
        [65.0, 80.0, 60.0, 30.0],
        "cb fixed box",
    );
    assert_rect_close(
        kernel_frame(r.kernel(), &scrolled, cb_run),
        [68.0, 85.0, 20.0, 10.0],
        "cb fixed inline run",
    );
    let (cb_root, _, cb_inside, cb_ratio) = intersection(r.kernel(), &scrolled, cb_fixed);
    assert_eq!(
        cb_root,
        Some(IntersectionRoot::Element(
            r.kernel()
                .node(view_of(r.kernel(), "cb").unwrap())
                .unwrap()
                .key
        ))
    );
    assert!(cb_inside && (cb_ratio - 1.0).abs() < 1e-4);
    assert_eq!(
        kernel_point(r.kernel(), &scrolled, 80.0, 105.0),
        Some(cb_fixed)
    );
    // Clipped by `cb`'s own overflow="hidden" (height 150, top 180).
    assert_eq!(intersection(r.kernel(), &scrolled, cb_clipped).3, 0.0);
    assert_ne!(
        kernel_point(r.kernel(), &scrolled, 80.0, 160.0),
        Some(cb_clipped)
    );
}

#[test]
fn position_fixed_in_host_block_scrollport_stays_pinned() {
    let source = r#"component App
  view
    box id="root" width=400 height=400
      box id="route" width=200 height=500
        scroll id="inner" width=200 height=120 overflow-y="auto"
          box id="tall" width=200 height=400
            box id="pinned" position="fixed" left=10 top=140 width=50 height=30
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
    let route = view_of(r.kernel(), "route").unwrap();
    let inner = view_of(r.kernel(), "inner").unwrap();
    let pinned = view_of(r.kernel(), "pinned").unwrap();
    r.kernel_mut()
        .set_host_block(
            route,
            Some(HostBlock {
                tactic: Default::default(),
                width: BlockAxis::Is(200.0),
                height: BlockAxis::Is(200.0),
            }),
        )
        .unwrap();
    let top = r.roots()[0];
    r.kernel_mut()
        .compute_layout(top, Offer::definite(400.0, 400.0))
        .unwrap();

    let mut scrolled = Scrolled::default();
    scrolled.place(
        r.kernel(),
        route,
        Some(([30.0, 40.0, 200.0, 200.0], root, Some([0.0, 120.0]))),
    );
    scrolled.note(r.kernel(), Some(inner), 0.0, 80.0);

    // Pinned inside `route`'s 200x200 allocation at (30, 40), unmoved by both scrollport offset (120) and `inner` (80).
    assert_rect_close(
        kernel_frame(r.kernel(), &scrolled, pinned),
        [40.0, 180.0, 50.0, 30.0],
        "host block fixed box",
    );
    let (root_kind, _, inside, ratio) = intersection(r.kernel(), &scrolled, pinned);
    assert_eq!(
        root_kind,
        Some(IntersectionRoot::Scrollport(
            r.kernel().node(route).unwrap().key
        ))
    );
    assert!(inside && (ratio - 1.0).abs() < 1e-4);
    assert_eq!(
        kernel_point(r.kernel(), &scrolled, 50.0, 190.0),
        Some(pinned)
    );
}
