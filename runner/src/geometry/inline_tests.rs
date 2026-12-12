use super::*;
use exact_kernel::{NodeType, Offer, Op};
use std::{cell::Cell, rc::Rc};

#[test]
fn action_geometry_flags_follow_estimated_paragraphs_and_their_completion() {
    use exact_kernel::{MonospaceMeasurer, TextMeasureRequest, TextMeasurer, TextMetrics};
    struct Reader(Rc<Cell<bool>>);
    impl TextMeasurer for Reader {
        fn measure(&mut self, request: &TextMeasureRequest<'_>) -> TextMetrics {
            let mut metrics = MonospaceMeasurer::default().measure(request);
            metrics.pending =
                self.0.get() && request.runs.iter().any(|r| r.text.contains("estimated"));
            metrics
        }
    }
    let pending = Rc::new(Cell::new(true));
    let source = r#"component App
  state flags = [false]
  action read
    flags = [frame("paragraph").provisional, measure("paragraph").provisional, frame("holder").provisional, measure("holder").provisional, frame("peer").provisional, measure("peer").provisional]
  view
    box
      box id="holder"
        text "estimated paragraph" id="paragraph"
      box id="peer" position="absolute" left=0 top=0 width=20 height=20
"#;
    let mut r = crate::Runner::boot(
        contract::compile(source).unwrap(),
        (),
        Kernel::new(Box::new(Reader(pending.clone()))),
        Default::default(),
        "/",
    )
    .unwrap();
    let root = r.roots()[0];
    for (width, waiting) in [(200.0, true), (120.0, true), (200.0, false)] {
        pending.set(waiting);
        let paragraph = view_of(r.kernel(), "paragraph").unwrap();
        let stamp = r
            .kernel()
            .node(paragraph)
            .unwrap()
            .paragraph_stamp()
            .unwrap();
        r.kernel_mut()
            .invalidate_text_metrics(stamp.owner(), stamp.metric_revision());
        r.kernel_mut()
            .compute_layout(root, Offer::definite(width, 400.0))
            .unwrap();
        r.act("read", vec![]).unwrap();
        assert_eq!(
            r.slot("flags"),
            Some(&Value::list(
                [waiting, waiting, waiting, waiting, false, false]
                    .into_iter()
                    .map(Value::Bool)
                    .collect()
            ))
        );
    }
}

#[derive(Debug)]
struct Read {
    calls: Cell<usize>,
    answer: Cell<GeometryAnswer>,
}

impl InlineGeometry for Read {
    fn answer(&self, _: &Kernel, _: NodeKey, view: ViewId) -> InlineAnswer {
        assert_eq!(view, 3);
        self.calls.set(self.calls.get() + 1);
        InlineAnswer::Viewport(self.answer.get())
    }
}

#[test]
fn inline_frames_are_read_on_demand_only_for_live_laid_out_runs() {
    let mut kernel = Kernel::with_monospace();
    let mut ops: Vec<_> = (1..=3)
        .map(|id| Op::CreateView {
            id,
            node_type: NodeType::Text,
        })
        .collect();
    ops.extend([
        Op::SetProp {
            id: 3,
            prop: PropId::Text,
            value: "wrapped link".into(),
        },
        Op::SetChildren {
            id: 1,
            children: vec![2],
        },
        Op::SetChildren {
            id: 2,
            children: vec![3],
        },
        Op::AttachRoot { id: 1 },
    ]);
    kernel.apply(0, 1, &ops).unwrap();
    let answer = GeometryAnswer {
        x: 10.25,
        y: -8.5,
        width: 80.5,
        height: 36.0,
        ..Default::default()
    };
    let read = Rc::new(Read {
        calls: Cell::new(0),
        answer: Cell::new(answer),
    });
    let mut scrolled = Scrolled {
        inline: Some(read.clone()),
        ..Default::default()
    };
    assert_eq!(
        kernel_frame(&kernel, &scrolled, 3),
        GeometryAnswer::UNAVAILABLE
    );
    assert_eq!(read.calls.get(), 0);
    kernel
        .compute_layout(1, Offer::definite(200.0, 200.0))
        .unwrap();
    assert!(!kernel_frame(&kernel, &scrolled, 1).unavailable);
    assert_eq!(
        read.calls.get(),
        0,
        "ordinary boxes never call the presenter"
    );
    scrolled.note(&kernel, None, 0.0, 100.0);
    assert_eq!(
        kernel_frame(&kernel, &scrolled, 3),
        answer,
        "already in viewport space"
    );
    assert_eq!(read.calls.get(), 1);
    for bad in [
        GeometryAnswer {
            x: f64::NAN,
            ..answer
        },
        GeometryAnswer {
            width: -1.0,
            ..answer
        },
        GeometryAnswer::UNAVAILABLE,
    ] {
        read.answer.set(bad);
        assert_eq!(
            kernel_frame(&kernel, &scrolled, 3),
            GeometryAnswer::UNAVAILABLE
        );
    }
    read.answer.set(answer);
    kernel
        .apply(
            0,
            2,
            &[
                Op::SetChildren {
                    id: 2,
                    children: vec![],
                },
                Op::DestroyView { id: 3 },
            ],
        )
        .unwrap();
    let before = read.calls.get();
    assert_eq!(
        kernel_frame(&kernel, &scrolled, 3),
        GeometryAnswer::UNAVAILABLE
    );
    assert_eq!(
        read.calls.get(),
        before,
        "retired identities never reach the presenter"
    );
}

#[derive(Debug)]
struct RangeRead {
    calls: Cell<usize>,
    answer: Cell<GeometryAnswer>,
}
impl InlineGeometry for RangeRead {
    fn answer(&self, _: &Kernel, _: NodeKey, _: ViewId) -> InlineAnswer {
        panic!("a field range is not an inline run frame")
    }
    fn range_frame(&self, view: ViewId, start: u32, end: u32) -> GeometryAnswer {
        assert_eq!((view, start, end), (2, 2, 5));
        self.calls.set(self.calls.get() + 1);
        self.answer.get()
    }
}

#[test]
fn field_ranges_read_the_presented_viewport_only_while_the_field_is_live() {
    let mut kernel = Kernel::with_monospace();
    kernel
        .apply(
            0,
            1,
            &[
                Op::CreateView {
                    id: 1,
                    node_type: NodeType::View,
                },
                Op::CreateView {
                    id: 2,
                    node_type: NodeType::TextInput,
                },
                Op::SetChildren {
                    id: 1,
                    children: vec![2],
                },
                Op::AttachRoot { id: 1 },
            ],
        )
        .unwrap();
    let answer = GeometryAnswer {
        x: 32.,
        y: -14.,
        width: 50.,
        height: 40.,
        ..Default::default()
    };
    let reader = Rc::new(RangeRead {
        calls: Cell::new(0),
        answer: Cell::new(answer),
    });
    let mut scrolled = Scrolled {
        inline: Some(reader.clone()),
        ..Default::default()
    };
    assert_eq!(
        field_range_frame(&kernel, &scrolled, kernel_range_frame, 2, 2., 5.),
        GeometryAnswer::UNAVAILABLE
    );
    assert_eq!(reader.calls.get(), 0);
    kernel
        .compute_layout(1, Offer::definite(200., 200.))
        .unwrap();
    scrolled.note(&kernel, None, 0., 100.);
    assert_eq!(
        field_range_frame(&kernel, &scrolled, kernel_range_frame, 2, 2.8, 5.9),
        answer
    );
    assert_eq!(reader.calls.get(), 1);
    // Offsets truncate toward zero; a non-finite or negative offset, or a
    // start past the end, is refused before the host is asked, as is a view
    // that is no text field.
    assert_eq!(
        field_range_frame(&kernel, &scrolled, kernel_range_frame, 2, 2.9, 5.2),
        answer
    );
    assert_eq!(reader.calls.get(), 2);
    // Plain text input types reach the host; masked, numeric and non-text inputs are refused.
    for (input_type, allowed) in [
        ("text", true),
        ("search", true),
        ("email", true),
        ("url", true),
        ("tel", true),
        ("password", false),
        ("number", false),
        ("color", false),
    ] {
        kernel
            .apply(
                0,
                2,
                &[Op::SetProp {
                    id: 2,
                    prop: PropId::Type,
                    value: exact_kernel::PropValue::Str(input_type.into()),
                }],
            )
            .unwrap();
        let got = field_range_frame(&kernel, &scrolled, kernel_range_frame, 2, 2., 5.);
        assert_eq!(
            got,
            if allowed {
                answer
            } else {
                GeometryAnswer::UNAVAILABLE
            },
            "type={input_type}"
        );
    }
    kernel
        .apply(
            0,
            2,
            &[Op::SetProp {
                id: 2,
                prop: PropId::Type,
                value: exact_kernel::PropValue::Str("text".into()),
            }],
        )
        .unwrap();
    for (view, start, end) in [
        (1, 2., 5.),
        (99, 2., 5.),
        (2, f64::NAN, 5.),
        (2, 2., f64::INFINITY),
        (2, -1., 5.),
        (2, 5., 2.),
        (2, 5.9, 4.2),
    ] {
        assert_eq!(
            field_range_frame(&kernel, &scrolled, kernel_range_frame, view, start, end),
            GeometryAnswer::UNAVAILABLE
        );
    }
    assert_eq!(
        reader.calls.get(),
        7,
        "refused reads do not reach the presenter"
    );
    reader.answer.set(GeometryAnswer {
        width: -1.,
        ..answer
    });
    assert_eq!(
        field_range_frame(&kernel, &scrolled, kernel_range_frame, 2, 2., 5.),
        GeometryAnswer::UNAVAILABLE
    );
    kernel
        .apply(
            0,
            2,
            &[
                Op::SetChildren {
                    id: 1,
                    children: vec![],
                },
                Op::DestroyView { id: 2 },
            ],
        )
        .unwrap();
    assert_eq!(
        field_range_frame(&kernel, &scrolled, kernel_range_frame, 2, 2., 5.),
        GeometryAnswer::UNAVAILABLE
    );
    assert_eq!(reader.calls.get(), 8);
}

#[test]
fn inline_paragraph_fragments_compose_through_paragraphs_client_map() {
    #[derive(Debug)]
    struct Local {
        rects: std::cell::RefCell<Vec<[f64; 4]>>,
        provisional: Cell<bool>,
        available: Cell<bool>,
    }
    impl InlineGeometry for Local {
        fn answer(&self, _: &Kernel, _: NodeKey, _: ViewId) -> InlineAnswer {
            if !self.available.get() {
                return InlineAnswer::Unavailable;
            }
            InlineAnswer::Paragraph {
                rects: self.rects.borrow().clone(),
                provisional: self.provisional.get(),
            }
        }
    }

    let source = r#"component App
  state tx = 0
  state rot = "0deg"
  state sx = 1
  state persp = 400
  action set_3d
    rot = "x 30deg"
  action set_rot90
    rot = "90deg"
    sx = 1
  action set_collapse
    rot = "0deg"
    sx = 0
  view
    scroll id="port" width=300 height=200
      column padding=20 perspective=persp
        text id="para" width=200 height=80 translate=`${tx}px 0px` rotate=rot scale=`${sx} 1` transform-origin="0 0"
          text "run" id="run"
        box height=600
"#;
    let mut r = crate::Runner::boot(
        contract::compile(source).unwrap(),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let root = r.roots()[0];
    let local = Rc::new(Local {
        rects: std::cell::RefCell::new(vec![[10.0, 4.0, 50.0, 20.0], [0.0, 24.0, 30.0, 20.0]]),
        provisional: Cell::new(false),
        available: Cell::new(true),
    });
    r.set_inline_geometry(Some(local.clone()));
    r.kernel_mut()
        .compute_layout(root, Offer::definite(300.0, 200.0))
        .unwrap();

    let port = view_of(r.kernel(), "port").unwrap();
    let para = view_of(r.kernel(), "para").unwrap();
    let run = view_of(r.kernel(), "run").unwrap();
    let mut scrolled = Scrolled {
        inline: Some(local.clone()),
        ..Default::default()
    };

    // Initial position and scroll update without re-capturing fragments.
    let base_para = kernel_frame(r.kernel(), &scrolled, para);
    let base_run = kernel_frame(r.kernel(), &scrolled, run);
    assert!(!base_run.unavailable && !base_run.provisional);
    assert_eq!(
        (base_run.x, base_run.y, base_run.width, base_run.height),
        (base_para.x, base_para.y + 4.0, 60.0, 40.0)
    );

    scrolled.note(r.kernel(), Some(port), 0.0, 35.0);
    scrolled.note(r.kernel(), None, 5.0, 10.0);
    let moved_para = kernel_frame(r.kernel(), &scrolled, para);
    let moved_run = kernel_frame(r.kernel(), &scrolled, run);
    assert_eq!(moved_run.x - moved_para.x, base_run.x - base_para.x);
    assert_eq!(moved_run.y - moved_para.y, base_run.y - base_para.y);
    assert_eq!((moved_run.width, moved_run.height), (60.0, 40.0));

    // Committed 3D rotation + perspective follows the paragraph's 2D mapping (unrotated).
    let para_slot = r.kernel().arena().slot_of(para).unwrap();
    let para_frame = r.kernel().arena().frame(para_slot);
    r.act("set_3d", vec![]).unwrap();
    let rot3d = kernel_frame(r.kernel(), &scrolled, run);
    assert_eq!(rot3d, moved_run);

    // 2D rotation transforms each line fragment before bounding.
    r.act("set_rot90", vec![]).unwrap();
    let rot90 = kernel_frame(r.kernel(), &scrolled, run);
    let m = client_map(r.kernel(), &scrolled, para_slot, para_frame);
    let expected = inline_frame::bound_rects(m, local.rects.borrow().clone(), false);
    assert_eq!(rot90, expected);
    assert!((rot90.width - 40.0).abs() < 1e-6);
    assert!((rot90.height - 60.0).abs() < 1e-6);

    // Collapsed scale="0 1" multiline run unions all finite mapped fragments (width 0, height 40).
    r.act("set_collapse", vec![]).unwrap();
    let collapsed = kernel_frame(r.kernel(), &scrolled, run);
    assert!(!collapsed.unavailable);
    assert_eq!(collapsed.width, 0.0);
    assert_eq!(collapsed.height, 40.0);

    // Under a collapsing `scale="0 1"`, no fragment has positive mapped area,
    // so the fallback unions only intrinsically nonempty fragments and still
    // excludes a zero-width ligature tail. Under `IDENTITY`, the tail has zero
    // mapped area and is excluded directly.
    *local.rects.borrow_mut() = vec![
        [10.0, 0.0, 0.0, 20.0],
        [0.0, 20.0, 40.0, 20.0],
        [0.0, 40.0, 30.0, 20.0],
    ];
    let collapsed_ligature = kernel_frame(r.kernel(), &scrolled, run);
    assert!(!collapsed_ligature.unavailable);
    assert_eq!(collapsed_ligature.y, moved_para.y + 20.0);
    assert_eq!(
        (collapsed_ligature.width, collapsed_ligature.height),
        (0.0, 40.0)
    );
    let uncollapsed_ligature = inline_frame::bound_rects(
        IDENTITY,
        [[10.0, 0.0, 0.0, 20.0], [0.0, 20.0, 40.0, 20.0]],
        false,
    );
    assert_eq!(
        (
            uncollapsed_ligature.x,
            uncollapsed_ligature.y,
            uncollapsed_ligature.width,
            uncollapsed_ligature.height,
        ),
        (0.0, 20.0, 40.0, 20.0)
    );

    // Under a 45° rotation, a zero-width fragment with positive height has
    // positive mapped area and contributes to the viewport union; a zero-area
    // point still does not.
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let rot45 = [s, s, -s, s, 0.0, 0.0];
    let rotated_ligature = inline_frame::bound_rects(
        rot45,
        [[10.0, 0.0, 0.0, 20.0], [0.0, 20.0, 40.0, 20.0]],
        false,
    );
    for (got, expected) in [
        (rotated_ligature.x, -40.0 * s),
        (rotated_ligature.y, 10.0 * s),
        (rotated_ligature.width, 60.0 * s),
        (rotated_ligature.height, 70.0 * s),
    ] {
        assert!((got - expected).abs() < 1e-9, "{got} vs {expected}");
    }
    let rotated_point = inline_frame::bound_rects(
        rot45,
        [[10.0, 0.0, 0.0, 0.0], [0.0, 20.0, 40.0, 20.0]],
        false,
    );
    for (got, expected) in [
        (rotated_point.x, -40.0 * s),
        (rotated_point.y, 20.0 * s),
        (rotated_point.width, 60.0 * s),
        (rotated_point.height, 60.0 * s),
    ] {
        assert!((got - expected).abs() < 1e-9, "{got} vs {expected}");
    }

    // Under a 90° rotation, a zero-width ligature tail has zero height under
    // the exact quarter-turn matrix and stays excluded at every scroll offset;
    // even with a floating-point `cos(90°)` residual, classifying by the linear
    // part keeps width invariant across translations/scroll.
    r.act("set_rot90", vec![]).unwrap();
    *local.rects.borrow_mut() = vec![[10.0, 0.0, 0.0, 20.0], [0.0, 20.0, 40.0, 20.0]];
    for scroll in [(0.0, 0.0), (0.0, 10.0), (0.0, 100.0), (35.0, -40.0)] {
        scrolled.page = scroll;
        let rot90_ligature = kernel_frame(r.kernel(), &scrolled, run);
        assert!(!rot90_ligature.unavailable);
        assert!((rot90_ligature.width - 20.0).abs() < 1e-9);
        assert!((rot90_ligature.height - 40.0).abs() < 1e-9);
    }
    scrolled.page = (0.0, 0.0);
    let (s90, c90) = 90.0_f64.to_radians().sin_cos();
    let near90_at = |tx, ty| {
        inline_frame::bound_rects(
            [c90, s90, -s90, c90, tx, ty],
            [[10.0, 0.0, 0.0, 20.0], [0.0, 20.0, 40.0, 20.0]],
            false,
        )
    };
    let near90_a = near90_at(0.0, 100.0);
    let near90_b = near90_at(0.0, -10.0);
    assert!((near90_a.width - near90_b.width).abs() < 1e-9);
    assert!((near90_a.height - near90_b.height).abs() < 1e-9);
    r.act("set_collapse", vec![]).unwrap();

    // Single zero-width empty run still answers its insertion height; all-empty keeps the first.
    *local.rects.borrow_mut() = vec![[16.0, 0.0, 0.0, 19.0]];
    let empty = kernel_frame(r.kernel(), &scrolled, run);
    assert!(!empty.unavailable);
    assert_eq!((empty.width, empty.height), (0.0, 19.0));
    let all_empty = inline_frame::bound_rects(
        IDENTITY,
        [[16.0, 0.0, 0.0, 19.0], [0.0, 20.0, 0.0, 19.0]],
        false,
    );
    assert_eq!(
        (all_empty.x, all_empty.y, all_empty.width, all_empty.height),
        (16.0, 0.0, 0.0, 19.0)
    );

    // Provisional flag propagates; unavailable and invalid rects return UNAVAILABLE.
    local.provisional.set(true);
    assert!(kernel_frame(r.kernel(), &scrolled, run).provisional);
    local.available.set(false);
    assert_eq!(
        kernel_frame(r.kernel(), &scrolled, run),
        GeometryAnswer::UNAVAILABLE
    );
    local.available.set(true);
    for bad in [
        vec![],
        vec![[0.0, 0.0, -1.0, 10.0]],
        vec![[f64::NAN, 0.0, 10.0, 10.0]],
    ] {
        *local.rects.borrow_mut() = bad;
        assert_eq!(
            kernel_frame(r.kernel(), &scrolled, run),
            GeometryAnswer::UNAVAILABLE
        );
    }
}

#[test]
fn scroll_metrics_links_forward_mounted_visible_views_and_filter_hidden_or_invalid() {
    use crate::{Delivery, ModuleLinks, Runner, RunnerLinks};
    use exact_plan::Value;

    #[derive(Debug)]
    struct MetricsRead;
    impl InlineGeometry for MetricsRead {
        fn answer(&self, _: &Kernel, _: NodeKey, _: ViewId) -> InlineAnswer {
            InlineAnswer::Unavailable
        }
        fn scroll_metrics(
            &self,
            kernel: &Kernel,
            view: ViewId,
            (x, y): (f64, f64),
        ) -> Option<[f64; 6]> {
            match kernel
                .node(view)
                .and_then(|n| n.props.str(exact_kernel::PropId::Id))
            {
                Some("feed" | "editor" | "pop-feed" | "dlg-feed") => {
                    Some([x, y, 200.0, 600.0, 200.0, 100.0])
                }
                Some("bad") => Some([0.0, 0.0, -1.0, 600.0, 200.0, 100.0]),
                _ => None,
            }
        }
    }

    let source = r#"component App
  state feed: number[] = []
  state field: number[] = []
  state bad: number[] = []
  state pop: number[] = []
  state dlg: number[] = []
  action read
    feed = match scrollMetrics("feed") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    field = match scrollMetrics("editor") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    bad = match scrollMetrics("bad") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    pop = match scrollMetrics("pop-feed") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    dlg = match scrollMetrics("dlg-feed") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  view
    column
      scroll id="feed" width=200 height=100
        box height=600
      textarea id="editor" width=200 height=60
      scroll id="bad" width=200 height=100
        box height=600
      column id="pop" popover="auto"
        scroll id="pop-feed" width=200 height=100
          box height=600
      dialog id="dlg"
        scroll id="dlg-feed" width=200 height=100
          box height=600
"#;
    let plan = contract::compile(source).unwrap();

    // Native KERNEL link forwards any mounted, visible view to `InlineGeometry`,
    // hides closed popovers/dialogs until reported open, and filters invalid metrics.
    let mut native = Runner::boot(
        plan.clone(),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let root = native.roots()[0];
    native
        .kernel_mut()
        .compute_layout(root, Offer::definite(400.0, 400.0))
        .unwrap();
    // Without an `InlineGeometry` reader (terminal host), every target answers `none`.
    native.act("read", vec![]).unwrap();
    assert_eq!(native.slot("feed"), Some(&Value::list(vec![])));
    assert_eq!(native.slot("field"), Some(&Value::list(vec![])));

    native.set_inline_geometry(Some(Rc::new(MetricsRead)));
    let feed_id = view_of(native.kernel(), "feed").unwrap();
    native.scrolled(Some(feed_id), 0.0, 10.0);
    native.act("read", vec![]).unwrap();
    let expected_feed = Value::list(
        [0.0, 10.0, 200.0, 600.0, 200.0, 100.0]
            .into_iter()
            .map(Value::Number)
            .collect(),
    );
    let expected_zero = Value::list(
        [0.0, 0.0, 200.0, 600.0, 200.0, 100.0]
            .into_iter()
            .map(Value::Number)
            .collect(),
    );
    assert_eq!(native.slot("feed"), Some(&expected_feed));
    assert_eq!(native.slot("field"), Some(&expected_zero));
    assert_eq!(native.slot("bad"), Some(&Value::list(vec![])));
    assert_eq!(native.slot("pop"), Some(&Value::list(vec![])));
    assert_eq!(native.slot("dlg"), Some(&Value::list(vec![])));

    // Reporting the dialog open lets scrollers inside it answer, while keeping the
    // scroller behind it readable too.
    let dlg_id = view_of(native.kernel(), "dlg").unwrap();
    native.kernel_mut().measure_dialog(dlg_id, true);
    native
        .kernel_mut()
        .compute_layout(root, Offer::definite(400.0, 400.0))
        .unwrap();
    native.top_layer_frames(&[(dlg_id, [10.0, 10.0, 220.0, 120.0], None)], Some(0));
    native.act("read", vec![]).unwrap();
    assert_eq!(native.slot("dlg"), Some(&expected_zero));
    assert_eq!(native.slot("feed"), Some(&expected_feed));
    assert_eq!(native.slot("pop"), Some(&Value::list(vec![])));

    // Page link (used by web-geometry) forwards non-textarea views and filters invalid metrics.
    fn page_read(kernel: &Kernel, _: &Scrolled, view: ViewId) -> Option<[f64; 6]> {
        match kernel
            .node(view)
            .and_then(|n| n.props.str(exact_kernel::PropId::Id))
        {
            Some("feed") => Some([0.0, 20.0, 200.0, 600.0, 200.0, 100.0]),
            Some("editor") => Some([5.0, 0.0, 700.0, 60.0, 200.0, 60.0]),
            Some("bad") => Some([0.0, 0.0, -1.0, 600.0, 200.0, 100.0]),
            _ => None,
        }
    }
    static PAGE: GeometryLinks = KERNEL.with_scroll_metrics(page_read);
    let mut page = Runner::boot_with_delivery_linked(
        RunnerLinks {
            geometry: Some(&PAGE),
            ..RunnerLinks::ALL
        },
        ModuleLinks::ALL,
        plan,
        (),
        Kernel::with_monospace(),
        None,
        Vec::new(),
        Delivery::default(),
        Default::default(),
        "/",
    )
    .unwrap();
    page.act("read", vec![]).unwrap();
    assert_eq!(
        page.slot("feed"),
        Some(&Value::list(
            [0.0, 20.0, 200.0, 600.0, 200.0, 100.0]
                .into_iter()
                .map(Value::Number)
                .collect()
        ))
    );
    assert_eq!(
        page.slot("field"),
        Some(&Value::list(
            [5.0, 0.0, 700.0, 60.0, 200.0, 60.0]
                .into_iter()
                .map(Value::Number)
                .collect()
        ))
    );
    assert_eq!(page.slot("bad"), Some(&Value::list(vec![])));
}
