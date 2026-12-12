//! Inline-run viewport frames, textarea ranges and scrollport metrics from the
//! native presenter (LLP 1051.000 D1, #2785).
use exact_kernel::{Kernel, NodeRef, NodeType, Overflow, PropId, StyleId, Visibility};
use exact_runner::geometry::{GeometryAnswer, InlineAnswer};
use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;

/// The presenter's reply; an absent run has `available == 0`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct InlineFrame {
    /// Viewport left edge, in points.
    pub x: f64,
    /// Viewport top edge, in points.
    pub y: f64,
    /// Union width, in points.
    pub width: f64,
    /// Union height, in points.
    pub height: f64,
    /// One when the presenter has laid out this run.
    pub available: u32,
}

/// Synchronous, on the runtime owner; the presenter serves UI work on main.
pub type InlineFrameFn = extern "C" fn(*mut c_void, u32) -> InlineFrame;

/// A live field's source range, in UTF-16 units and viewport coordinates.
pub type RangeFrameFn = extern "C" fn(*mut c_void, u32, u32, u32) -> InlineFrame;

/// Writes a scrollport's two offsets, scroll size and client size. Returns one if available.
pub type ScrollMetricsFn = extern "C" fn(*mut c_void, u32, *mut f64) -> u32;

/// Presenter callbacks retained across boots on [`crate::abi::Bridge`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct InlineCallbacks {
    pub read: InlineFrameFn,
    pub range: Option<RangeFrameFn>,
    pub metrics: Option<ScrollMetricsFn>,
    pub ctx: *mut c_void,
}

impl InlineCallbacks {
    pub(crate) fn into_geometry(self, in_resize: Rc<Cell<bool>>) -> InlineGeometry {
        InlineGeometry {
            read: Some(self.read),
            range: self.range,
            metrics: self.metrics,
            ctx: self.ctx,
            in_resize,
        }
    }
}

#[derive(Debug)]
pub(crate) struct InlineGeometry {
    pub read: Option<InlineFrameFn>,
    pub range: Option<RangeFrameFn>,
    pub metrics: Option<ScrollMetricsFn>,
    pub ctx: *mut c_void,
    /// Set while `Host::resize_rounds` dispatches against a layout Swift has not yet applied.
    pub in_resize: Rc<Cell<bool>>,
}

impl InlineGeometry {
    /// Geometry reader for a host before presenter callbacks attach (boot `resize=` rounds
    /// and headless Rust tests).
    pub(crate) fn kernel_only(in_resize: Rc<Cell<bool>>) -> Self {
        Self {
            read: None,
            range: None,
            metrics: None,
            ctx: std::ptr::null_mut(),
            in_resize,
        }
    }
}

/// Whether `node` establishes a CSS scrollport on Apple hosts (CSS Overflow 3 §3).
/// Excludes replaced elements, SVG, inline boxes, non-scrolling controls, `hr`,
/// `option`, table-formatting boxes, and single-line text inputs (`NSTextField` /
/// `UITextField` expose no public scrollport API).
pub(crate) fn is_scrollport(kernel: &Kernel, node: &NodeRef<'_>) -> bool {
    if node.is_inline_run() {
        return false;
    }
    match node.node_type {
        NodeType::TextInput => node.props.str(PropId::SemanticTag) == Some("textarea"),
        NodeType::View
        | NodeType::ScrollView
        | NodeType::List
        | NodeType::Text
        | NodeType::Pressable => {
            let scrolls =
                |axis| matches!(axis, Overflow::Auto | Overflow::Scroll | Overflow::Hidden);
            let (x, y) = crate::style::effective_overflow(node);
            (scrolls(x) || scrolls(y))
                && !matches!(node.props.str(PropId::SemanticTag), Some("hr" | "option"))
                && !kernel.is_table_box(node.id)
        }
        NodeType::Image
        | NodeType::Video
        | NodeType::Canvas
        | NodeType::WebView
        | NodeType::NativeView
        | NodeType::Control
        | NodeType::Head
        | NodeType::Svg => false,
        other => {
            debug_assert!(other.is_svg_element(), "unclassified node type: {other:?}");
            false
        }
    }
}

fn clean_zero(v: f64) -> f64 {
    if v == 0.0 {
        0.0
    } else {
        v
    }
}

fn kernel_scroll_metrics(kernel: &Kernel, node: &NodeRef<'_>, (x, y): (f64, f64)) -> [f64; 6] {
    let port = kernel.laid_out_scrollport(node.key).unwrap_or(node.frame);
    let client_w = f64::from(port.width);
    let client_h = f64::from(port.height);
    let (min_x, min_y, ext_w, ext_h) =
        crate::host::layout::scroll_overflow::content_extent(node, kernel);
    let [rev_x, rev_y] = node.content_reversed();
    let range_x = (f64::from(ext_w) - f64::from(node.frame.width)).max(0.0);
    let range_y = (f64::from(ext_h) - f64::from(node.frame.height)).max(0.0);
    let (lo_x, hi_x) = if rev_x {
        (f64::from(min_x).min(0.0), 0.0)
    } else {
        (0.0, range_x)
    };
    let (lo_y, hi_y) = if rev_y {
        (f64::from(min_y).min(0.0), 0.0)
    } else {
        (0.0, range_y)
    };
    [
        clean_zero(x.clamp(lo_x, hi_x)),
        clean_zero(y.clamp(lo_y, hi_y)),
        client_w + range_x,
        client_h + range_y,
        client_w,
        client_h,
    ]
}

/// Whether `node` is hidden by a host cover (`HostCover::Whole`, `HostCover::Room`,
/// or `HostCover::Bar` without an explicit host block on `node` or between `node`
/// and the bar; LLP 1141.004 D2).
fn hidden_by_host_cover(kernel: &Kernel, node: &NodeRef<'_>) -> bool {
    let arena = kernel.arena();
    let mut given = false;
    let mut cur = Some(node.key.index);
    while let Some(slot) = cur {
        match arena.cover(slot) {
            Some(exact_kernel::HostCover::Whole | exact_kernel::HostCover::Room(_)) => {
                return true;
            }
            Some(exact_kernel::HostCover::Bar) if !given => return true,
            _ => {}
        }
        given |= kernel.host_block(arena.local_id(slot)).is_some();
        cur = arena.parent(slot);
    }
    false
}

impl exact_runner::geometry::InlineGeometry for InlineGeometry {
    fn scroll_metrics(&self, kernel: &Kernel, view: u32, offset: (f64, f64)) -> Option<[f64; 6]> {
        let node = kernel.node(view)?;
        if node.computed_row(StyleId::Visibility, |s| s.visibility) != Visibility::Visible
            || hidden_by_host_cover(kernel, &node)
        {
            return None;
        }
        if !is_scrollport(kernel, &node) {
            return None;
        }
        if node.node_type != NodeType::TextInput && (self.in_resize.get() || self.metrics.is_none())
        {
            return Some(kernel_scroll_metrics(kernel, &node, offset));
        }
        let mut out = [0.; 6];
        (self.metrics?(self.ctx, view, out.as_mut_ptr()) != 0).then_some(out)
    }

    fn answer(&self, _: &Kernel, _: exact_kernel::NodeKey, view: u32) -> InlineAnswer {
        let Some(read) = self.read else {
            return InlineAnswer::Unavailable;
        };
        let r = read(self.ctx, view);
        if r.available == 0 {
            return InlineAnswer::Unavailable;
        }
        InlineAnswer::Viewport(GeometryAnswer {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
            provisional: false,
            unavailable: false,
        })
    }

    fn range_frame(&self, view: u32, start: u32, end: u32) -> GeometryAnswer {
        let Some(read) = self.range else {
            return GeometryAnswer::UNAVAILABLE;
        };
        let r = read(self.ctx, view, start, end);
        GeometryAnswer {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
            provisional: false,
            unavailable: r.available == 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Host;
    use exact_kernel::{
        BlockAxis, HostBlock, HostCover, Kernel, NodeType, Op, Overflow, PropId, StyleId,
        StyleProps, Visibility,
    };
    use exact_runner::geometry::InlineGeometry as _;
    use exact_runner::{DataError, DataSource, Event, Value};

    struct NoData;
    impl DataSource for NoData {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
    }

    thread_local! {
        static CALLS: Cell<usize> = const { Cell::new(0) };
    }

    extern "C" fn unused_inline(_: *mut c_void, _: u32) -> InlineFrame {
        InlineFrame::default()
    }

    extern "C" fn read_metrics(_: *mut c_void, _: u32, _: *mut f64) -> u32 {
        CALLS.with(|c| c.set(c.get() + 1));
        1
    }

    fn overflow_y(id: u32, value: Overflow) -> Op {
        let mut patch = Box::new(StyleProps::default());
        patch.overflow_y = value;
        patch.mask.set(StyleId::OverflowY);
        Op::SetStyle { id, patch }
    }

    fn visibility(id: u32, value: Visibility) -> Op {
        let mut patch = Box::new(StyleProps::default());
        patch.visibility = value;
        patch.mask.set(StyleId::Visibility);
        Op::SetStyle { id, patch }
    }

    fn slot_nums(host: &Host<NoData>, name: &str) -> Vec<f64> {
        let state: serde_json::Value =
            serde_json::from_str(&host.agent("{\"op\":\"state\"}")).unwrap();
        state["slots"][name]
            .as_array()
            .unwrap_or_else(|| panic!("expected numeric array for {name}: {state}"))
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect()
    }

    fn slot_bools(host: &Host<NoData>, name: &str) -> Vec<bool> {
        let state: serde_json::Value =
            serde_json::from_str(&host.agent("{\"op\":\"state\"}")).unwrap();
        state["slots"][name]
            .as_array()
            .unwrap_or_else(|| panic!("expected bool array for {name}: {state}"))
            .iter()
            .map(|v| v.as_bool().unwrap())
            .collect()
    }

    fn view_by_test_id(host: &Host<NoData>, test_id: &str) -> u32 {
        let k = host.runner().kernel();
        k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
    }

    #[test]
    fn apple_scroll_metrics_routes_scrollports_to_ffi_and_filters_non_scrollports() {
        let mut kernel = Kernel::with_monospace();
        kernel
            .apply(
                0,
                1,
                &[
                    Op::CreateView {
                        id: 1,
                        node_type: NodeType::ScrollView,
                    },
                    Op::CreateView {
                        id: 2,
                        node_type: NodeType::TextInput,
                    },
                    Op::CreateView {
                        id: 3,
                        node_type: NodeType::TextInput,
                    },
                    Op::SetProp {
                        id: 3,
                        prop: PropId::SemanticTag,
                        value: "textarea".into(),
                    },
                    Op::CreateView {
                        id: 4,
                        node_type: NodeType::Image,
                    },
                    overflow_y(4, Overflow::Auto),
                    Op::CreateView {
                        id: 5,
                        node_type: NodeType::View,
                    },
                    Op::CreateView {
                        id: 6,
                        node_type: NodeType::View,
                    },
                    overflow_y(6, Overflow::Hidden),
                    Op::CreateView {
                        id: 7,
                        node_type: NodeType::View,
                    },
                    overflow_y(7, Overflow::Clip),
                    Op::CreateView {
                        id: 8,
                        node_type: NodeType::List,
                    },
                    Op::CreateView {
                        id: 9,
                        node_type: NodeType::ScrollView,
                    },
                    visibility(9, Visibility::Hidden),
                    Op::CreateView {
                        id: 10,
                        node_type: NodeType::ScrollView,
                    },
                    visibility(10, Visibility::Visible),
                    Op::CreateView {
                        id: 11,
                        node_type: NodeType::View,
                    },
                    Op::SetProp {
                        id: 11,
                        prop: PropId::SemanticTag,
                        value: "hr".into(),
                    },
                    overflow_y(11, Overflow::Auto),
                    Op::CreateView {
                        id: 12,
                        node_type: NodeType::Svg,
                    },
                    overflow_y(12, Overflow::Auto),
                    Op::CreateView {
                        id: 13,
                        node_type: NodeType::Control,
                    },
                    overflow_y(13, Overflow::Auto),
                    Op::SetChildren {
                        id: 9,
                        children: vec![10],
                    },
                    Op::SetChildren {
                        id: 1,
                        children: vec![2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13],
                    },
                    Op::AttachRoot { id: 1 },
                ],
            )
            .unwrap();
        CALLS.with(|c| c.set(0));
        let geom = InlineGeometry {
            read: Some(unused_inline),
            range: None,
            metrics: Some(read_metrics),
            ctx: std::ptr::null_mut(),
            in_resize: Rc::new(Cell::new(false)),
        };
        // Non-scrollports, replaced elements, single-line inputs, and visibility:hidden skip FFI.
        for rejected in [2, 4, 5, 7, 9, 11, 12, 13] {
            assert_eq!(
                geom.scroll_metrics(&kernel, rejected, (0., 0.)),
                None,
                "view {rejected} must return None"
            );
        }
        assert_eq!(CALLS.with(Cell::get), 0);

        // Mounted, visible scrollports (scroll, textarea, overflow:hidden, list, nested visible) call FFI.
        for accepted in [1, 3, 6, 8, 10] {
            assert_eq!(
                geom.scroll_metrics(&kernel, accepted, (0., 0.)),
                Some([0.; 6]),
                "view {accepted} must forward to FFI"
            );
        }
        assert_eq!(CALLS.with(Cell::get), 5);
    }

    #[test]
    fn apple_scroll_metrics_answers_during_resize_virtualized_lists_and_bar_blocks() {
        let source = r#"component App
  state resizedFeed: number[] = []
  state feed: number[] = []
  state bordered: number[] = []
  state hiddenBox: number[] = []
  state vlist: number[] = []
  state visNested: number[] = []
  state barReadout: number[] = []
  state barSibling: number[] = []
  state nones: bool[] = []
  action onFeedResize(w: number, h: number)
    resizedFeed = match scrollMetrics("feed") { case some(m) => [m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  action read
    feed = match scrollMetrics("feed") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    bordered = match scrollMetrics("bordered") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    hiddenBox = match scrollMetrics("hidden-box") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    vlist = match scrollMetrics("vlist") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    visNested = match scrollMetrics("vis-nested") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    barReadout = match scrollMetrics("bar-readout") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    barSibling = match scrollMetrics("bar-sibling") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    nones = [
      match scrollMetrics("missing") { case some(m) => false, case none => true },
      match scrollMetrics("disp-none") { case some(m) => false, case none => true },
      match scrollMetrics("vis-hidden") { case some(m) => false, case none => true },
      match scrollMetrics("plain") { case some(m) => false, case none => true },
      match scrollMetrics("clipped") { case some(m) => false, case none => true },
      match scrollMetrics("pic-auto") { case some(m) => false, case none => true },
      match scrollMetrics("single") { case some(m) => false, case none => true },
      match scrollMetrics("pop-feed") { case some(m) => false, case none => true },
      match scrollMetrics("dlg-feed") { case some(m) => false, case none => true }
    ]
  view
    column width="100%"
      header testId="head"
        scroll id="bar-readout" testId="bar-readout" width=120 height=30
          box width=120 height=90
        scroll id="bar-sibling" testId="bar-sibling" width=120 height=30
          box width=120 height=90
      button "Read" testId="read" press=read
      scroll id="feed" testId="feed" width="100%" height=100 resize=onFeedResize
        box width=200 height=600
      scroll id="bordered" width=200 height=100 box-sizing="border-box" border-width=10 border-style="solid" overflow="auto"
        box width=300 height=400 flex-shrink=0
      column id="hidden-box" width=200 height=80 overflow="hidden"
        box width=200 height=300 flex-shrink=0
      list id="vlist" testId="vlist" virtualized=true width=200 height=120 estimated-item-height=40
        for n in range(4000) key=`r${n}`
          box height=40
            text `Row ${n}`
      scroll id="disp-none" display="none" width=200 height=100
        box height=300
      scroll id="vis-hidden" visibility="hidden" width=200 height=100
        scroll id="vis-nested" visibility="visible" width=100 height=50
          box width=100 height=150
      column id="plain" width=200 height=100
        box height=300
      column id="clipped" width=200 height=100 overflow="clip"
        box height=300
      image id="pic-auto" width=100 height=100 overflow="auto"
      input id="single" value="abcdef" width=120 height=30
      column id="pop" popover="auto" role="dialog" width=220
        scroll id="pop-feed" width=200 height=100
          box width=200 height=260
      dialog id="dlg" role="dialog" width=240
        scroll id="dlg-feed" width=200 height=100
          box width=200 height=300
"#;
        let plan = contract::compile(source).unwrap().encode();
        let (mut host, _) = Host::boot(
            &plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            600.,
        )
        .unwrap();

        // Boot `resize=` read the just-laid-out width (300) and overflow height (600).
        assert_eq!(
            slot_nums(&host, "resizedFeed"),
            vec![0., 300., 600., 300., 100.]
        );

        // Viewport resize updates `resize=` metrics immediately against the triggering layout.
        let _ = host.resize_at(420., 600., 10.);
        assert_eq!(
            slot_nums(&host, "resizedFeed"),
            vec![0., 420., 600., 420., 100.]
        );

        // Under `HostCover::Bar`, an explicit host block stays visible while an unblocked sibling hides.
        let head = view_by_test_id(&host, "head");
        let bar_readout = view_by_test_id(&host, "bar-readout");
        let k = host.runner_mut().kernel_mut();
        k.set_host_cover(head, Some(HostCover::Bar)).unwrap();
        k.set_host_block(
            bar_readout,
            Some(HostBlock {
                tactic: Default::default(),
                width: BlockAxis::AtMost(120.),
                height: BlockAxis::AtMost(30.),
            }),
        )
        .unwrap();
        let _ = host.resize_at(420., 600., 20.);

        let vlist_id = view_by_test_id(&host, "vlist");
        let rows_before = host
            .runner()
            .collection(vlist_id)
            .map_or(0, |s| s.rows.len());
        let read_btn = view_by_test_id(&host, "read");
        let _ = host.dispatch_at(read_btn, Event::Press, 30.);
        let rows_after = host
            .runner()
            .collection(vlist_id)
            .map_or(0, |s| s.rows.len());

        assert_eq!(
            rows_after, rows_before,
            "reading scrollMetrics mounts no extra virtual rows"
        );
        assert!(
            rows_after < 50,
            "virtualized list stays windowed: {rows_after}"
        );
        assert_eq!(
            slot_nums(&host, "feed"),
            vec![0., 0., 420., 600., 420., 100.]
        );
        assert_eq!(
            slot_nums(&host, "bordered"),
            vec![0., 0., 300., 400., 180., 80.]
        );
        assert_eq!(
            slot_nums(&host, "hiddenBox"),
            vec![0., 0., 200., 300., 200., 80.]
        );
        assert_eq!(
            slot_nums(&host, "vlist"),
            vec![0., 0., 200., 160000., 200., 120.]
        );
        assert_eq!(
            slot_nums(&host, "visNested"),
            vec![0., 0., 100., 150., 100., 50.]
        );
        assert_eq!(
            slot_nums(&host, "barReadout"),
            vec![0., 0., 120., 90., 120., 30.]
        );
        assert_eq!(slot_nums(&host, "barSibling"), Vec::<f64>::new());
        assert_eq!(slot_bools(&host, "nones"), vec![true; 9]);
    }
}
