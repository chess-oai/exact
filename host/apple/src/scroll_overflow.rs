use super::*;

/// Whether `node` carries a `scale`, `translate_z` or box `transform` list
/// that changes scrollable overflow independently of layout frames.
pub(in crate::host) fn has_overflow_transform(node: &NodeRef<'_>) -> bool {
    node.style.scale.x != 1.0
        || node.style.scale.y != 1.0
        || node.style.translate_z != 0.0
        || (!node.node_type.is_svg_element() && !node.style.transform.0.is_empty())
}

impl<D: DataSource> Host<D> {
    /// Queue ancestor scrollers above `id` so their `content` extent recomputes
    /// when a descendant's transform, clipping wrapper or visibility changes
    /// without moving layout frames.
    pub(in crate::host) fn queue_ancestor_scrollers(&mut self, id: ViewId) {
        let kernel = self.runner.kernel();
        let mut at = kernel.node(id).and_then(|n| n.parent);
        while let Some(node) = at.and_then(|a| kernel.node(a)) {
            if style::effective_overflow(&node) != (Overflow::Visible, Overflow::Visible)
                || node.parent.is_none()
            {
                self.pending_layout.insert(node.key);
            }
            if kernel.host_block(node.id).is_some() {
                break;
            }
            at = node.parent;
        }
    }

    /// Queue ancestor scrollers and roots above `keys` that contain a
    /// transformed descendant, so their `content` extent recomputes when a
    /// descendant moves, resizes, or changes styles inside a transformed subtree
    /// without changing the scroller's own layout frame or Taffy content.
    pub(in crate::host) fn queue_transformed_scrollers(
        &mut self,
        keys: impl IntoIterator<Item = exact_kernel::NodeKey>,
    ) {
        let kernel = self.runner.kernel();
        if !kernel.has_overflow_transform() {
            return;
        }
        let mut seen = IdSet::default();
        for key in keys {
            let mut at = kernel.node_by_key(key).and_then(|n| n.parent);
            while let Some(node) = at.and_then(|a| kernel.node(a)) {
                if !seen.insert(node.id) {
                    break;
                }
                let is_root = node.parent.is_none();
                if (style::effective_overflow(&node) != (Overflow::Visible, Overflow::Visible)
                    || is_root)
                    && !self.pending_layout.contains(&node.key)
                    && (kernel.has_transformed_descendant(node.key)
                        || (is_root && has_overflow_transform(&node)))
                {
                    self.pending_layout.insert(node.key);
                }
                if kernel.host_block(node.id).is_some() {
                    break;
                }
                at = node.parent;
            }
        }
    }

    /// Update `id`'s overflow-transform state and queue ancestor scrollers if it
    /// has one, just cleared one, sits above a transformed descendant, or sits
    /// inside a scroller with a transformed descendant.
    pub(in crate::host) fn note_overflow_transform(&mut self, id: ViewId) {
        let Some(node) = self.runner.kernel().node(id) else {
            return;
        };
        let key = node.key;
        let is_root = node.parent.is_none();
        let now = has_overflow_transform(&node);
        let below = self.runner.kernel().has_transformed_descendant(key);
        let was = self.mirror.get_mut(&id).is_some_and(|m| {
            let prev = m.overflow_transform;
            m.overflow_transform = now;
            prev
        });
        if was || now || below {
            if is_root && (was || now) {
                self.pending_layout.insert(key);
            }
            self.queue_ancestor_scrollers(id);
        } else {
            self.queue_transformed_scrollers([key]);
        }
    }
}

/// Natural scrollable overflow origin and total extent `(min_x, min_y, width, height)`,
/// including padding and descendants. On a normal axis `min == 0` and `width`/`height`
/// is the positive overflow extent. On a reversed axis (`column-reverse`, `row-reverse`,
/// `wrap-reverse`, RTL), `min <= 0` is the negative scroll bound past the box's start
/// and `width`/`height` is the total scrollable span `frame - min`.
pub(crate) fn content_extent(node: &NodeRef<'_>, kernel: &Kernel) -> (f32, f32, f32, f32) {
    let (pl, pt, pr, pb) = kernel.layout_padding(node.key).unwrap_or_default();
    let (_, _, br, bb) = kernel.resolved_border(node.key).unwrap_or_default();
    let [rev_x, rev_y] = node.content_reversed();
    let port = kernel.laid_out_scrollport(node.key).unwrap_or(node.frame);
    let (ox, oy) = (port.x - node.frame.x, port.y - node.frame.y);
    // Below a scaled, `translate_z` or listed box, use the kernel's transformed
    // bounds directly so end padding is not re-applied after relative offsets
    // and transformed or out-of-flow children are not re-added untransformed.
    // On non-reversed axes, Apple's scroll views size to the border box while
    // children sit at border-box coordinates, so add the end border (`br`/`bb`)
    // to keep the scroll range equal to CSS `scrollWidth - clientWidth`.
    if let Some([x0, y0, x1, y1]) = kernel.transformed_overflow_bounds(node.key, true) {
        let cw = if rev_x { port.width + ox - x0 } else { x1 - ox };
        let ch = if rev_y {
            port.height + oy - y0
        } else {
            y1 - oy
        };
        let min_x = if rev_x {
            (port.width - cw).min(0.0)
        } else {
            0.0
        };
        let min_y = if rev_y {
            (port.height - ch).min(0.0)
        } else {
            0.0
        };
        return (
            min_x,
            min_y,
            if rev_x {
                node.frame.width - min_x
            } else {
                x1 + br
            },
            if rev_y {
                node.frame.height - min_y
            } else {
                y1 + bb
            },
        );
    }
    let content = node.content;
    let mut min_x = if rev_x {
        (port.width - content.0).min(0.0)
    } else {
        0.0
    };
    let mut min_y = if rev_y {
        (port.height - content.1).min(0.0)
    } else {
        0.0
    };
    let mut max_x = if rev_x {
        node.frame.width
    } else {
        ox + content.0 + br
    };
    let mut max_y = if rev_y {
        node.frame.height
    } else {
        oy + content.1 + bb
    };
    for child in node.children() {
        // Skip what the host places elsewhere and what the last layout hid, as `scroll_max` does: a hidden child's empty
        // frame at the origin would reach back across the start padding of content that flows from its end
        let own = |c: &NodeRef<'_>| {
            kernel.host_block(c.id).is_some()
                || super::layout::closed::fixed_elsewhere(c, node.id)
                || kernel
                    .arena()
                    .flags(c.key.index)
                    .has(exact_kernel::NodeFlags::HIDDEN)
        };
        if let Some(c) = kernel.node(child).filter(|c| !own(c)) {
            let (left, top, right, bottom) = if c.layout_position().is_out_of_flow() {
                (0.0, 0.0, 0.0, 0.0)
            } else {
                (pl, pt, pr, pb)
            };
            let cx = c.frame.x - node.frame.x;
            let cy = c.frame.y - node.frame.y;
            if rev_x {
                min_x = min_x.min(cx - ox - left);
            } else {
                max_x = max_x.max(cx + c.frame.width + right + br);
            }
            if rev_y {
                min_y = min_y.min(cy - oy - top);
            } else {
                max_y = max_y.max(cy + c.frame.height + bottom + bb);
            }
        }
    }
    (
        min_x,
        min_y,
        if rev_x { max_x - min_x } else { max_x },
        if rev_y { max_y - min_y } else { max_y },
    )
}

pub(crate) fn push_content_op(
    out: &mut String,
    id: u32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fit_height: Option<f32>,
) {
    out.push_str("{\"op\":\"content\",\"id\":");
    crate::style::push_int(out, i64::from(id));
    if x != 0.0 {
        out.push_str(",\"x\":");
        crate::style::push_num(out, x);
    }
    if y != 0.0 {
        out.push_str(",\"y\":");
        crate::style::push_num(out, y);
    }
    out.push_str(",\"w\":");
    crate::style::push_num(out, w);
    out.push_str(",\"h\":");
    crate::style::push_num(out, h);
    if let Some(fh) = fit_height {
        out.push_str(",\"fitHeight\":");
        crate::style::push_num(out, fh);
    }
    out.push('}');
}

/// Whether a root with `overflow` exposes overflow to the document viewport:
/// both axes visible, or one axis `clip` with the other `visible` (neither
/// scrolling nor clipping both axes).
pub(super) fn emits_document_extent(overflow: (Overflow, Overflow)) -> bool {
    matches!(
        overflow,
        (Overflow::Visible, Overflow::Visible | Overflow::Clip)
            | (Overflow::Clip, Overflow::Visible)
    )
}

/// What a non-scrolling root adds to the document: its border box and every
/// laid-out box below it on each visible axis, down to a box that clips or
/// scrolls (whose own box counts, not what it holds), as a browser's viewport
/// scrolls the root element's overflow (CSS Overflow 3 §2.2). On a clipped axis
/// (one-axis `clip`) the extent stays at `[0, width]` or `[0, height]`. The
/// root's end padding is not added: the viewport is the scroll container, not
/// the root. A box in another containing block, the top layer, an `svg`'s
/// inside and the head are elsewhere. Below a scaled or listed box (or on a
/// transformed root) it is the overflow layout would give with the transforms.
/// `[x0, y0, x1, y1]` in the root's border-box coordinates: the presenter
/// projects the root's own transform, which can bring overflow before the
/// root's origin into the document.
pub(in crate::host) fn document_extent(root: &NodeRef<'_>, kernel: &Kernel) -> [f32; 4] {
    let (ox, oy) = style::effective_overflow(root);
    let (w, h) = (root.frame.width, root.frame.height);
    let clip_axes = |[x0, y0, x1, y1]: [f32; 4]| {
        let (x0, x1) = if ox == Overflow::Visible {
            (x0.min(0.0), w.max(x1))
        } else {
            (0.0, w)
        };
        let (y0, y1) = if oy == Overflow::Visible {
            (y0.min(0.0), h.max(y1))
        } else {
            (0.0, h)
        };
        [x0, y0, x1, y1]
    };
    if let Some(bounds) = kernel.transformed_overflow_bounds(root.key, false) {
        return clip_axes(bounds);
    }
    let (x0, y0) = (root.frame.x, root.frame.y);
    let [mut left, mut top] = [0.0_f32; 2];
    let (mut right, mut bottom) = (w, h);
    let mut below = root.children();
    while let Some(id) = below.pop() {
        let Some(c) = kernel.node(id) else { continue };
        let elsewhere = kernel.host_block(id).is_some()
            || c.fixed_containing_block() == Some(exact_kernel::FixedContainingBlock::Viewport)
            || c.node_type.is_svg_element()
            || c.node_type.is_metadata()
            || c.props.str(PropId::SemanticTag) == Some("dialog")
            || c.props.str(PropId::Popover).is_some();
        if elsewhere {
            continue;
        }
        // An empty box adds nothing, as Chromium's rectangle union skips one; what it holds may.
        if c.frame.width > 0.0 && c.frame.height > 0.0 {
            (left, top) = (left.min(c.frame.x - x0), top.min(c.frame.y - y0));
            right = right.max(c.frame.x - x0 + c.frame.width);
            bottom = bottom.max(c.frame.y - y0 + c.frame.height);
        }
        if style::effective_overflow(&c) == (Overflow::Visible, Overflow::Visible) {
            below.extend(c.children());
        }
    }
    clip_axes([left, top, right, bottom])
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_runner::{DataError, Value};

    struct NoData;
    impl DataSource for NoData {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
    }

    /// The last `content` op the scroller `port` is sent, `[x, y, w, h]`, with
    /// a host gutter `gutter` wide at its end when one is given, and the size
    /// of its scrollport.
    fn port_content(source: &str, gutter: Option<f32>) -> ([f64; 4], (f64, f64)) {
        let plan = contract::compile(source).unwrap().encode();
        let (mut host, boot) = Host::boot(
            &plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let key = k.find_by_test_id("port")[0];
        let id = k.node_by_key(key).unwrap().id;
        let mut batches = vec![boot];
        if let Some(g) = gutter {
            batches.push(host.set_covers(&[(id, Some(exact_kernel::HostCover::Gutter([g, 0.0])))]));
        }
        let op = batches
            .iter()
            .rev()
            .find_map(|batch| {
                let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
                ops["ops"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .rev()
                    .find(|op| op["op"] == "content" && op["id"] == id)
                    .cloned()
            })
            .expect("the scroller's content op");
        let port = host.runner.kernel().laid_out_scrollport(key).unwrap();
        (
            ["x", "y", "w", "h"].map(|f| op[f].as_f64().unwrap_or(0.0)),
            (f64::from(port.width), f64::from(port.height)),
        )
    }

    #[test]
    fn column_reverse_emits_negative_content_origin_and_total_height() {
        let plan = contract::compile(
            r#"component App
  view
    box testId="feed" display="flex" flex-direction="column-reverse" overflow-y="auto" width=240 height=120
      box height=60 flex-shrink=0
      box height=60 flex-shrink=0
      box height=60 flex-shrink=0
      box height=60 flex-shrink=0
"#,
        )
        .unwrap()
        .encode();
        let (host, batch) = Host::boot(
            &plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let feed = k.node_by_key(k.find_by_test_id("feed")[0]).unwrap();
        assert_eq!(content_extent(&feed, k), (0.0, -120.0, 240.0, 240.0));
        let ops: serde_json::Value = serde_json::from_str(&batch).unwrap();
        let content = ops["ops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|op| op["op"] == "content" && op["id"] == feed.id)
            .expect("content op for column-reverse feed");
        assert_eq!(content["y"].as_f64(), Some(-120.0));
        assert_eq!(content["h"].as_f64(), Some(240.0));
        assert!(content.get("x").is_none());
    }

    /// A sheared root publishes the overflow it holds before its origin, which
    /// its own transform, the presenter's to apply, brings into the document:
    /// mapped whole, `[0, -300, 310, 100]` reaches x = 610, as in Chromium.
    #[test]
    fn a_transformed_root_publishes_its_overflow_before_its_origin() {
        let plan = contract::compile(
            r#"component App
  view
    box position="relative" width=100 height=100 transform-origin="0 0" transform="skewX(-45deg)"
      box position="absolute" left=300 top=0 width=10 height=10
      box position="absolute" left=0 top=-300 width=10 height=10
"#,
        )
        .unwrap()
        .encode();
        let (host, batch) = Host::boot(
            &plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let root = k.node(k.roots()[0]).unwrap();
        assert_eq!(
            crate::host::layout::document_extent(&root, k),
            [0.0, -300.0, 310.0, 100.0]
        );
        let ops: serde_json::Value = serde_json::from_str(&batch).unwrap();
        let content = ops["ops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|op| op["op"] == "content" && op["id"] == root.id)
            .expect("the root's content op");
        assert_eq!(
            ["x", "y", "w", "h"].map(|f| content[f].as_f64().unwrap_or(0.0)),
            [0.0, -300.0, 310.0, 400.0]
        );
    }

    /// When only the root carries a `transform` list, `document_extent` uses
    /// the kernel's local overflow calculation so an absolute child translated
    /// back inside the root adds no blank scroll space.
    #[test]
    fn a_sheared_root_uses_local_overflow_for_translated_children() {
        let plan = contract::compile(
            r#"component App
  view
    box position="relative" width=100 height=100 transform-origin="0 0" transform="skewX(45deg)"
      box position="absolute" left=500 top=0 width=10 height=10 translate="-500px 0"
"#,
        )
        .unwrap()
        .encode();
        let (host, _) = Host::boot(
            &plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            300.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let root = k.node(k.roots()[0]).unwrap();
        assert_eq!(
            crate::host::layout::document_extent(&root, k),
            [0.0, 0.0, 100.0, 100.0]
        );
    }

    /// A root that clips only one axis publishes its visible-axis overflow and
    /// clamps the clipped axis to its border box (matching Chromium).
    #[test]
    fn a_one_axis_clip_root_emits_its_visible_axis_extent() {
        for (source, want) in [
            (
                r#"component App
  view
    box width=100 height=100 overflow-x="clip" overflow-y="visible" transform-origin="0 0" transform="translateX(500px) skewX(45deg)"
      box width=50 height=500
"#,
                [0.0, 0.0, 100.0, 500.0],
            ),
            (
                r#"component App
  view
    box width=100 height=100 overflow-x="visible" overflow-y="clip" transform-origin="0 0" transform="skewX(45deg)"
      box width=250 height=200
"#,
                [0.0, 0.0, 250.0, 100.0],
            ),
            (
                r#"component App
  view
    box width=100 height=100 overflow-x="clip" overflow-y="visible"
      box width=50 height=500
"#,
                [0.0, 0.0, 100.0, 500.0],
            ),
        ] {
            let plan = contract::compile(source).unwrap().encode();
            let (host, batch) = Host::boot(
                &plan,
                NoData,
                Box::new(exact_kernel::MonospaceMeasurer::default()),
                300.,
                300.,
            )
            .unwrap();
            let k = host.runner.kernel();
            let root = k.node(k.roots()[0]).unwrap();
            assert_eq!(crate::host::layout::document_extent(&root, k), want);
            let ops: serde_json::Value = serde_json::from_str(&batch).unwrap();
            let content = ops["ops"]
                .as_array()
                .unwrap()
                .iter()
                .find(|op| op["op"] == "content" && op["id"] == root.id)
                .expect("one-axis clip root emits a content op");
            assert_eq!(
                ["x", "y", "w", "h"].map(|f| content[f].as_f64().unwrap_or(0.0) as f32),
                want
            );
        }
    }

    /// Adding a shear to a sibling preserves an in-flow relatively positioned
    /// box's pre-offset horizontal scroll range even when shifted above the port.
    #[test]
    fn a_sheared_sibling_keeps_a_relative_childs_horizontal_scroll_range() {
        let source = r#"component App
  view
    box testId="port" display="block" overflow="auto" width=100 height=100
      box width=1 height=1 transform-origin="0 0" transform="skewX(2deg)"
      box position="relative" top=-50 width=400 height=40
"#;
        assert_eq!(port_content(source, None).0, [0.0, 0.0, 400.0, 100.0]);
    }

    /// A scroller whose only overflow is a sheared child scrolls to the
    /// child's far corner, as Chrome's scrollable overflow takes it.
    #[test]
    fn a_sheared_childs_far_corner_is_scrollable_overflow() {
        let source = |transform: &str| {
            format!(
                "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=120 height=100\n      box width=120 height=100 transform-origin=\"0 0\" transform=\"{transform}\"\n"
            )
        };
        for (transform, width) in [
            ("skewX(45deg)", 220.0),
            ("skewX(45deg) scale(0)", 120.0),
            ("none", 120.0),
        ] {
            let [_, _, w, h] = port_content(&source(transform), None).0;
            assert_eq!((w, h), (width, 100.0), "{transform}");
        }
    }

    /// A sheared box's overflow maps as one rectangle, as Chrome maps it: two
    /// children at its far right and its far bottom reach the corner neither has.
    #[test]
    fn a_sheared_boxs_overflow_maps_as_one_rectangle() {
        let source = "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=100 height=100\n      box width=100 height=100 transform-origin=\"0 0\" transform=\"skewX(45deg)\"\n        box position=\"absolute\" left=1000 top=0 width=10 height=10\n        box position=\"absolute\" left=0 top=1000 width=10 height=10\n";
        assert_eq!(port_content(source, None).0, [0.0, 0.0, 2020.0, 1010.0]);
    }

    /// Overflow uses the kernel's `transform-box` reference box, per-axis clipping
    /// and containing-block traversal, and skips layout-hidden subtrees.
    #[test]
    fn scroll_overflow_follows_content_box_single_axis_clip_fixed_cb_and_display_none() {
        let cases: &[(&str, &str, f64, f64)] = &[
            (
                "content-box origin",
                "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=100 height=100\n      box width=100 height=40 box-sizing=\"border-box\" padding-left=20 transform-box=\"content-box\" transform-origin=\"0 0\" transform=\"skewY(45deg)\"\n",
                100.0,
                120.0,
            ),
            (
                "single-axis overflow-y clip keeps horizontal shear",
                "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=100 height=100\n      box width=100 height=100 overflow-x=\"visible\" overflow-y=\"clip\"\n        box width=100 height=100 transform-origin=\"0 0\" transform=\"skewX(45deg)\"\n",
                200.0,
                100.0,
            ),
            (
                "fixed child escapes overflow hidden wrapper to transformed scroller",
                "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=100 height=100 transform=\"translate(0px)\"\n      box width=100 height=100 overflow=\"hidden\"\n        box position=\"fixed\" width=100 height=100 transform-origin=\"0 0\" transform=\"skewX(45deg)\"\n",
                200.0,
                100.0,
            ),
            (
                "display none child adds no overflow",
                "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=100 height=100\n      box display=\"none\" width=100 height=100 transform=\"translateX(300px) skewX(15deg)\"\n",
                100.0,
                100.0,
            ),
        ];
        for &(label, source, want_w, want_h) in cases {
            let [_, _, w, h] = port_content(source, None).0;
            assert_eq!((w, h), (want_w, want_h), "{label}");
        }
    }

    /// Toggling a child's `transform` between `none` and `skewX(45deg)` re-queues
    /// its ancestor scroller and emits a `content` update even when frames stay fixed.
    #[test]
    fn toggling_a_childs_transform_updates_its_ancestor_scrollers_content() {
        let source = r#"component App
  state skewed = false
  action toggle
    skewed = !skewed
  view
    box
      button "Toggle" testId="toggle" press=toggle
      box testId="port" overflow="auto" width=100 height=100
        box width=100 height=100 transform-origin="0 0" transform=(skewed ? "skewX(45deg)" : "none")
"#;
        let plan = contract::compile(source).unwrap().encode();
        let (mut host, _) = Host::boot(
            &plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let toggle = k.node_by_key(k.find_by_test_id("toggle")[0]).unwrap().id;
        let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap().id;
        let read_w = |batch: &str| {
            let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
            ops["ops"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|op| op["op"] == "content" && op["id"] == port)
                .and_then(|op| op["w"].as_f64())
        };
        let on = host.dispatch(toggle, exact_runner::Event::Press);
        assert_eq!(read_w(&on), Some(200.0), "shearing emits w=200: {on}");
        let off = host.dispatch(toggle, exact_runner::Event::Press);
        assert_eq!(read_w(&off), Some(100.0), "clearing emits w=100: {off}");
    }

    /// A sheared box a `portal` moves from one scroller to another leaves
    /// the first scroller's overflow as it reaches the second's, also when
    /// the move clears its transform.
    #[test]
    fn a_sheared_box_a_portal_moves_leaves_its_old_scrollers_overflow() {
        for (moved_transform, moved_width) in [("skewX(45deg)", 200.0), ("none", 100.0)] {
            let source = format!(
                r#"component App
  state moved = false
  action toggle
    moved = !moved
  view
    column
      button "Move" testId="toggle" press=toggle
      box testId="a" overflow="auto" width=100 height=100
        box id="a" width=100 height=100
      box testId="b" overflow="auto" width=100 height=100
        box id="b" width=100 height=100
      box
        box portal=(moved ? "b" : "a") width=100 height=100 transform-origin="0 0" transform=(moved ? "{moved_transform}" : "skewX(45deg)")
"#
            );
            let plan = contract::compile(&source).unwrap().encode();
            let (mut host, boot) = Host::boot(
                &plan,
                NoData,
                Box::new(exact_kernel::MonospaceMeasurer::default()),
                300.,
                400.,
            )
            .unwrap();
            let k = host.runner.kernel();
            let view = |name: &str| k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id;
            let (toggle, a, b) = (view("toggle"), view("a"), view("b"));
            let width = |batch: &str, port: ViewId| {
                let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
                ops["ops"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .rev()
                    .find(|op| op["op"] == "content" && op["id"] == port)
                    .and_then(|op| op["w"].as_f64())
            };
            // A scroller is sent its content when it changes.
            assert_eq!(width(&boot, a), Some(200.0), "{boot}");
            assert_eq!(width(&boot, b), Some(100.0), "{boot}");
            let moved = host.dispatch(toggle, exact_runner::Event::Press);
            let shown = (
                width(&moved, a).unwrap_or(200.0),
                width(&moved, b).unwrap_or(100.0),
            );
            assert_eq!(shown, (100.0, moved_width), "{moved_transform}: {moved}");
            let back = host.dispatch(toggle, exact_runner::Event::Press);
            let shown = (
                width(&back, a).unwrap_or(100.0),
                width(&back, b).unwrap_or(moved_width),
            );
            assert_eq!(shown, (200.0, 100.0), "{moved_transform}: {back}");
        }
    }

    /// A sheared or scaled sibling leaves what a scroller scrolls as layout
    /// takes it: each in-flow child's margin box before its relative offset,
    /// padded at the end of each axis, a reversed one included, collapsed end
    /// margins, an empty box's overflow, text past its box, a border and a host
    /// gutter, and nothing of a subtree lying wholly before the scroll origin
    /// (CSS Overflow 3 §2.2).
    #[test]
    fn a_sheared_sibling_leaves_the_scrollable_overflow_layout_takes() {
        let row = r#"flex-direction="column" align-items="flex-start""#;
        let block = r#"display="block""#;
        let wide = "box width=300 height=20 flex-shrink=0";
        let words = "one two three four five six seven eight nine ten eleven twelve";
        let nowrap = r#"width=100 height=20 white-space="nowrap""#;
        for (scroller, child, gutter) in [
            (row, format!("{wide} margin-right=15"), None),
            (&format!(r#"{row} direction="rtl""#), format!("{wide} margin-left=15"), None),
            (
                r#"display="flex" flex-direction="column-reverse""#,
                "box width=100 height=300 flex-shrink=0 margin-top=15".into(),
                None,
            ),
            (
                row,
                format!(r#"{wide} margin-right=15 position="relative" left=-60"#),
                None,
            ),
            (
                block,
                "box position=\"absolute\" left=-200 top=0 width=10 height=10\n        box width=10 height=600".into(),
                None,
            ),
            (
                block,
                "box position=\"relative\"\n        box position=\"absolute\" left=400 top=20 width=0 height=10".into(),
                None,
            ),
            (
                r#"display="grid" grid-template-columns="100px 100px""#,
                r#"box width=200 height=20 position="relative" left="-50%""#.into(),
                None,
            ),
            (block, "box\n        box height=140 margin-bottom=80".into(), None),
            (
                block,
                "box width=300 height=0 margin-right=40\n        box width=1 height=1".into(),
                None,
            ),
            (block, "box height=20".into(), Some(15.0)),
            (
                r#"border-width=10 border-style="solid" direction="rtl""#,
                "box width=300 height=150".into(),
                None,
            ),
            (
                r#"border-left-width=7 border-left-style="solid" display="block""#,
                "box\n        box width=300 height=50 margin-right=30".into(),
                None,
            ),
            (
                block,
                r#"text "hello" display="grid" grid-template-rows="200px" align-items="end" height=100"#.into(),
                None,
            ),
            (block, format!(r#"text "{words}" {nowrap}"#), None),
            (block, format!("text {nowrap}\n        text \"{words}\""), None),
            (block, format!(r#"text "{words}" {nowrap} overflow="hidden""#), None),
            (
                block,
                format!(r#"text "{words}" {nowrap} overflow-x="visible" overflow-y="clip""#),
                None,
            ),
        ] {
            let content = |sibling: &str| {
                let source = format!(
                    "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=200 height=100 padding=10 position=\"relative\" {scroller}\n      box width=1 height=1 {sibling}\n      {child}\n"
                );
                // What scrolls: content within the scrollport scrolls nowhere.
                let ([x, y, w, h], (pw, ph)) = port_content(&source, gutter);
                [x, y, w.max(pw), h.max(ph)]
            };
            let laid_out = content("");
            for sibling in [r#"transform="skewX(1deg)""#, r#"scale="0.5""#] {
                assert_eq!(content(sibling), laid_out, "{sibling}: {child}");
            }
        }
    }

    /// A child the last layout hid adds nothing to a scroller's overflow, as
    /// `scroll_max` takes nothing from it: on an axis whose content flows from
    /// its end, its empty frame does not reach back across the start padding.
    #[test]
    fn a_hidden_child_gives_a_reversed_scroller_no_range() {
        let source = "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=400 height=100 padding-left=20 direction=\"rtl\"\n      box width=100 height=20 display=\"none\"\n      box width=100 height=20\n";
        let ([x, _, w, _], (pw, _)) = port_content(source, None);
        assert_eq!(
            (x, w),
            (0.0, pw),
            "a fitting scroller's content ends at its scrollport"
        );
    }

    /// A child hidden after boot leaves its scroller as a child hidden from the start does: the content op sent again
    /// has no range from the start padding before the hidden child's empty frame.
    #[test]
    fn a_child_hidden_after_boot_gives_a_reversed_scroller_no_range() {
        let plan = contract::compile(
            r#"component App
  state shown = true
  action toggle
    shown = !shown
  view
    box
      button "Toggle" testId="toggle" press=toggle
      box testId="port" overflow="auto" width=400 height=100 padding-left=20 direction="rtl"
        box width=440 height=20 display=(shown ? "block" : "none")
        box width=100 height=20
"#,
        )
        .unwrap()
        .encode();
        let (mut host, boot) = Host::boot(
            &plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let toggle = k.node_by_key(k.find_by_test_id("toggle")[0]).unwrap().id;
        let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap();
        let (id, width) = (port.id, f64::from(port.frame.width));
        let extent = |batch: &str| {
            let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
            ops["ops"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|op| op["op"] == "content" && op["id"] == id)
                .map(|op| (op["x"].as_f64().unwrap_or(0.0), op["w"].as_f64().unwrap()))
        };
        let hidden = host.dispatch(toggle, exact_runner::Event::Press);
        assert_eq!(extent(&boot), Some((-40.0, width + 40.0)));
        assert_eq!(extent(&hidden), Some((0.0, width)), "{hidden}");
    }

    /// A list that carries a child past `f32`'s range leaves the scroller's
    /// content finite, on a reversed axis too, so the batch stays JSON.
    #[test]
    fn a_list_past_f32s_range_keeps_the_scrollers_content_finite() {
        for (direction, a) in [("ltr", "1e37"), ("rtl", "-1e37"), ("rtl", "1e37")] {
            let source = format!(
                "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=200 height=100 direction=\"{direction}\"\n      box width=120 height=20 transform-origin=\"50% 50%\" transform=\"matrix({a}, 0, 0, 1, 0, 0)\"\n"
            );
            let plan = contract::compile(&source).unwrap().encode();
            let (host, batch) = Host::boot(
                &plan,
                NoData,
                Box::new(exact_kernel::MonospaceMeasurer::default()),
                300.,
                400.,
            )
            .unwrap();
            let k = host.runner.kernel();
            let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap();
            let (x, y, w, h) = content_extent(&port, k);
            assert!(
                [x, y, w, h].iter().all(|v| v.is_finite()),
                "{direction} {a}"
            );
            serde_json::from_str::<serde_json::Value>(&batch).expect("the batch is JSON");
        }
    }

    /// Moving a child with `translate` or growing a child inside a sheared
    /// ancestor invalidates the ancestor scroller even when its layout frame
    /// and untransformed Taffy content stay fixed.
    #[test]
    fn moving_or_resizing_a_descendant_inside_a_sheared_box_updates_scroller_content() {
        let read_w = |batch: &str, port: ViewId| {
            let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
            ops["ops"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|op| op["op"] == "content" && op["id"] == port)
                .and_then(|op| op["w"].as_f64())
        };

        // 1. Changing `translate` on a child inside a `skewX(45deg)` wrapper leaves frames unchanged.
        let move_plan = contract::compile(
            r#"component App
  state moved = false
  action toggle
    moved = !moved
  view
    box
      button "Toggle" testId="toggle" press=toggle
      box testId="port" overflow="auto" width=100 height=100
        box width=100 height=100 transform-origin="0 0" transform="skewX(45deg)"
          box width=100 height=100 translate=(moved ? "100px 0" : "0")
"#,
        )
        .unwrap()
        .encode();
        let (mut host, boot) = Host::boot(
            &move_plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let toggle = k.node_by_key(k.find_by_test_id("toggle")[0]).unwrap().id;
        let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap().id;
        assert_eq!(read_w(&boot, port), Some(200.0));
        let moved = host.dispatch(toggle, exact_runner::Event::Press);
        assert_eq!(
            read_w(&moved, port),
            Some(300.0),
            "translate emits w=300: {moved}"
        );
        let back = host.dispatch(toggle, exact_runner::Event::Press);
        assert_eq!(
            read_w(&back, port),
            Some(200.0),
            "clearing emits w=200: {back}"
        );

        // 2. Growing a child inside a `skewX(45deg)` box while a full-size sibling keeps Taffy content fixed.
        let grow_plan = contract::compile(
            r#"component App
  state tall = false
  action toggle
    tall = !tall
  view
    box
      button "Toggle" testId="toggle" press=toggle
      box testId="port" overflow="auto" width=120 height=100 position="relative"
        box width=120 height=100
        box position="absolute" left=0 top=0 width=50 transform-origin="0 0" transform="skewX(45deg)"
          box width=50 height=(tall ? 100 : 20)
"#,
        )
        .unwrap()
        .encode();
        let (mut host, boot) = Host::boot(
            &grow_plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let toggle = k.node_by_key(k.find_by_test_id("toggle")[0]).unwrap().id;
        let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap().id;
        assert_eq!(read_w(&boot, port), Some(120.0));
        let grown = host.dispatch(toggle, exact_runner::Event::Press);
        assert_eq!(
            read_w(&grown, port),
            Some(150.0),
            "growth emits w=150: {grown}"
        );
        let shrunk = host.dispatch(toggle, exact_runner::Event::Press);
        assert_eq!(
            read_w(&shrunk, port),
            Some(120.0),
            "shrink emits w=120: {shrunk}"
        );
    }

    /// Multi-column containers keep their column layout's own bounds while
    /// including transformed descendants at their fragment positions.
    #[test]
    fn multicol_containers_include_transformed_descendants_at_fragment_positions() {
        // 100 px scroller, column-count=1 wrapper around a 40×40 child with
        // translateX(200px) skewX(45deg) about 0 0 -> 280 px.
        let one_col = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box display="block" column-count=1 width=100
        box width=40 height=40 transform-origin="0 0" transform="translateX(200px) skewX(45deg)"
"#;
        assert_eq!(port_content(one_col, None).0, [0.0, 0.0, 280.0, 100.0]);

        // Two-column layout: second child lands in column 2 (x = 55) and shears 45deg -> 55 + 40 + 40 = 135.
        let two_col = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box display="block" column-count=2 column-gap=10 width=100 height=40
        box width=40 height=40
        box width=40 height=40 transform-origin="0 0" transform="skewX(45deg)"
"#;
        assert_eq!(port_content(two_col, None).0, [0.0, 0.0, 135.0, 100.0]);

        // Overflow column past the declared two columns (x = 110..155) is preserved when a child shrinks.
        let overflow_col = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box display="block" column-width=45 column-gap=10 width=100 height=40 column-fill="auto"
        box width=45 height=40 scale="0.5"
        box width=45 height=40
        box width=45 height=40
"#;
        assert_eq!(port_content(overflow_col, None).0, [0.0, 0.0, 155.0, 100.0]);
    }

    /// Scroll-timeline placement uses the same transformed overflow bounds as
    /// the native scroller's content extent.
    #[test]
    fn scroll_timeline_uses_the_scrollers_transformed_overflow_range() {
        let source = r#"keyframes fade
  from opacity=0
  to opacity=1

component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box width=100 height=100 transform-origin="0 0" transform="skewX(45deg)"
        box position="absolute" left=1000 top=0 width=10 height=10
        box position="absolute" left=0 top=1000 width=10 height=10
      box testId="target" width=1020 height=10 animation="fade 1s linear both" animation-timeline="scroll(x)"
"#;
        let plan = contract::compile(source).unwrap().encode();
        let (mut host, _) = Host::boot(
            &plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap();
        let port_id = port.id;
        let target_id = k.node_by_key(k.find_by_test_id("target")[0]).unwrap().id;
        assert_eq!(content_extent(&port, k), (0.0, 0.0, 2020.0, 1010.0));
        let read_opacity = |batch: &str| {
            let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
            ops["ops"].as_array().unwrap().iter().rev().find_map(|op| {
                (op["op"] == "present" && op["id"] == target_id && op["property"] == "opacity")
                    .then(|| op["x"].as_f64())
                    .flatten()
            })
        };
        let mid = host.timeline_scrolled(Some(port_id), 920.0, 0.0);
        let op_mid = read_opacity(&mid).expect("opacity emitted at offset 920");
        assert!(
            (op_mid - 920.0 / 1920.0).abs() < 1e-4,
            "expected ~0.479 at 920/1920, got {op_mid}: {mid}"
        );
        let end = host.timeline_scrolled(Some(port_id), 1920.0, 0.0);
        let op_end = read_opacity(&end).expect("opacity emitted at offset 1920");
        assert!(
            (op_end - 1.0).abs() < 1e-4,
            "expected 1.0 at 1920/1920, got {op_end}: {end}"
        );
    }

    /// An outer `svg` applies its own `transform` once to its viewport, while an
    /// inner shape's `transform` stays inside the SVG scene.
    #[test]
    fn svg_viewport_applies_own_transform_and_ignores_inner_shape_transform() {
        let moved_outer = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      svg width=50 height=50 transform-origin="0 0" transform="translate(120,0)"
        rect width=50 height=50 transform="translate(300,0)"
"#;
        assert_eq!(port_content(moved_outer, None).0, [0.0, 0.0, 170.0, 100.0]);

        let scaled_fit = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      svg width=50 height=50 scale="2 1" transform-origin="0 0"
        rect width=50 height=50 transform="translate(300,0)"
"#;
        assert_eq!(port_content(scaled_fit, None).0, [0.0, 0.0, 100.0, 100.0]);

        let scaled_past = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      svg width=50 height=50 scale="3 1" transform-origin="0 0"
        rect width=50 height=50 transform="translate(300,0)"
"#;
        assert_eq!(port_content(scaled_past, None).0, [0.0, 0.0, 150.0, 100.0]);
    }

    /// Zero-width wrappers with children to their left, transformed document
    /// roots with `scroll(root x)`, multi-column containers without baked-in
    /// child overflow, fragmented text inside multi-column containers, and
    /// direct kernel extent for relative offsets / translated out-of-flow
    /// children all agree with Chromium and scroll timelines.
    #[test]
    fn transformed_root_zero_width_multicol_and_relative_overflow_match_timelines() {
        // 1. Zero-width wrapper with a child to its left keeps its positive span.
        let zero_width = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box position="relative" width=0 height=20 transform-origin="0 0" transform="translateX(200px) scaleX(-1) skewX(1deg)"
        box position="absolute" left=-100 top=0 width=40 height=20
"#;
        assert_eq!(port_content(zero_width, None).0, [0.0, 0.0, 300.0, 100.0]);

        // 2. Document root with skewX(45deg) activates `scroll(root x)`.
        let root_skew = r#"keyframes fade
  from opacity=0
  to opacity=1

component App
  view
    box width=300 height=100 transform-origin="0 0" transform="skewX(45deg)"
      box testId="target" width=40 height=20 animation="fade 1s linear both" animation-timeline="scroll(root x)"
"#;
        let plan = contract::compile(root_skew).unwrap().encode();
        let (mut host, _) = Host::boot(
            &plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let target_id = {
            let k = host.runner.kernel();
            k.node_by_key(k.find_by_test_id("target")[0]).unwrap().id
        };
        let read_opacity = |batch: &str| {
            let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
            ops["ops"].as_array().unwrap().iter().rev().find_map(|op| {
                (op["op"] == "present" && op["id"] == target_id && op["property"] == "opacity")
                    .then(|| op["x"].as_f64())
                    .flatten()
            })
        };
        let mid = host.timeline_scrolled(None, 50.0, 0.0);
        let op_mid = read_opacity(&mid).expect("opacity emitted at root scroll offset 50");
        assert!(
            (op_mid - 0.5).abs() < 1e-4,
            "expected 0.5 at offset 50 of 100, got {op_mid}: {mid}"
        );

        // 3. Multi-column containers seed from columns, not untransformed child overflow.
        let multicol_abs = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box position="relative" display="block" column-count=1 width=100
        box position="absolute" left=400 top=0 width=40 height=40 transform-origin="0 0" transform="translateX(-400px) skewX(15deg)"
"#;
        assert_eq!(port_content(multicol_abs, None).0, [0.0, 0.0, 100.0, 100.0]);

        for (on_scroller, transform, want_w) in [
            (false, "scale(0)", 100.0),
            (false, "scale(0.5)", 200.0),
            (false, "translateX(-500px) skewX(45deg)", 100.0),
            (true, "scale(0)", 100.0),
            (true, "scale(0.5)", 200.0),
            (true, "translateX(-500px) skewX(45deg)", 100.0),
        ] {
            let source = if on_scroller {
                format!(
                    "component App\n  view\n    box testId=\"port\" overflow=\"auto\" display=\"block\" column-count=1 width=100 height=100\n      box width=400 height=40 transform-origin=\"0 0\" transform=\"{transform}\"\n"
                )
            } else {
                format!(
                    "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=100 height=100\n      box display=\"block\" column-count=1 width=100\n        box width=400 height=40 transform-origin=\"0 0\" transform=\"{transform}\"\n"
                )
            };
            assert_eq!(
                port_content(&source, None).0,
                [0.0, 0.0, want_w, 100.0],
                "multicol on_scroller={on_scroller} {transform}"
            );
        }

        // 4. Multi-column scroll container with padding-right keeps end padding on overflow columns, not past transformed children.
        let multicol_pad_cols = r#"component App
  view
    box testId="port" overflow="auto" display="block" box-sizing="border-box" width=100 height=100 padding-right=20 column-width=45 column-gap=10 column-fill="auto"
      box width=45 height=100 scale="0.5"
      box width=45 height=100
      box width=45 height=100
"#;
        assert_eq!(
            port_content(multicol_pad_cols, None).0,
            [0.0, 0.0, 280.0, 100.0]
        );

        // 5. Fragmented text inside a multi-column box does not inflate vertical scroll.
        let words = "word ".repeat(30);
        let frag_text = format!(
            "component App\n  view\n    box testId=\"port\" overflow=\"auto\" width=200 height=100\n      box width=1 height=1 transform=\"skewX(1deg)\"\n      box display=\"block\" column-count=2 width=200 height=40\n        text \"{words}\"\n"
        );
        let [_, _, _, h] = port_content(&frag_text, None).0;
        assert_eq!(
            h, 100.0,
            "fragmented text must not leak single-column height"
        );

        // 6. Relative offset + padding-right + sheared sibling uses kernel extent directly.
        let rel_pad = r#"keyframes fade
  from opacity=0
  to opacity=1

component App
  view
    box testId="port" overflow="auto" width=100 height=100 padding-right=20
      box width=1 height=1 transform="skewX(1deg)"
      box position="relative" left=200 width=40 height=20
      box testId="target" width=10 height=10 animation="fade 1s linear both" animation-timeline="scroll(x)"
"#;
        let plan = contract::compile(rel_pad).unwrap().encode();
        let (mut host, _) = Host::boot(
            &plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let (port_id, target_id, extent) = {
            let k = host.runner.kernel();
            let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap();
            let target = k.node_by_key(k.find_by_test_id("target")[0]).unwrap().id;
            (port.id, target, content_extent(&port, k))
        };
        assert_eq!(extent, (0.0, 0.0, 240.0, 100.0));
        let read_rel_opacity = |batch: &str| {
            let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
            ops["ops"].as_array().unwrap().iter().rev().find_map(|op| {
                (op["op"] == "present" && op["id"] == target_id && op["property"] == "opacity")
                    .then(|| op["x"].as_f64())
                    .flatten()
            })
        };
        let half = host.timeline_scrolled(Some(port_id), 60.0, 0.0);
        let op_half = read_rel_opacity(&half).expect("opacity at 60/120");
        assert!((op_half - 0.5).abs() < 1e-4, "expected 0.5, got {op_half}");
        let end = host.timeline_scrolled(Some(port_id), 120.0, 0.0);
        let op_end = read_rel_opacity(&end).expect("opacity at 120/120");
        assert!((op_end - 1.0).abs() < 1e-4, "expected 1.0, got {op_end}");

        // 7. Out-of-flow child translated wholly before scroll origin does not inflate content_extent.
        let neg_translate = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100 position="relative"
      box width=1 height=1 transform="skewX(1deg)"
      box position="absolute" left=200 top=0 width=50 height=50 translate="-500px 0"
"#;
        assert_eq!(
            port_content(neg_translate, None).0,
            [0.0, 0.0, 100.0, 100.0]
        );
    }

    /// A child with only `translate-z` under a `perspective` scroller uses
    /// `transformed_overflow_bounds` for `content_extent` (direct child and
    /// grandchild wrapper) and re-measures when `translate-z` toggles dynamically.
    #[test]
    fn translate_z_under_perspective_updates_content_extent() {
        let direct = r#"component App
  view
    box testId="port" overflow="scroll" width=100 height=100 perspective="200px" perspective-origin="0 0"
      box width=80 height=50 translate="0 0 100px" transform-origin="0 0"
"#;
        assert_eq!(port_content(direct, None).0, [0.0, 0.0, 160.0, 100.0]);

        let grandchild = r#"component App
  view
    box testId="port" overflow="scroll" width=100 height=100 perspective="200px" perspective-origin="0 0"
      box width=50 height=50 translate="0 0 100px" transform-origin="0 0"
        box width=80 height=50
"#;
        assert_eq!(port_content(grandchild, None).0, [0.0, 0.0, 160.0, 100.0]);

        let dynamic = r#"component App
  state lifted = false
  action toggle
    lifted = !lifted
  view
    box
      button "Toggle" testId="toggle" press=toggle
      box testId="port" overflow="scroll" width=100 height=100 perspective="200px" perspective-origin="0 0"
        box width=80 height=50 translate=(lifted ? "0 0 100px" : "0 0 0px") transform-origin="0 0"
"#;
        let plan = contract::compile(dynamic).unwrap().encode();
        let (mut host, _) = Host::boot(
            &plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            300.,
            400.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let toggle = k.node_by_key(k.find_by_test_id("toggle")[0]).unwrap().id;
        let port = k.node_by_key(k.find_by_test_id("port")[0]).unwrap().id;
        let read_w = |batch: &str| {
            let ops: serde_json::Value = serde_json::from_str(batch).unwrap();
            ops["ops"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .find(|op| op["op"] == "content" && op["id"] == port)
                .and_then(|op| op["w"].as_f64())
        };
        let on = host.dispatch(toggle, exact_runner::Event::Press);
        assert_eq!(read_w(&on), Some(160.0), "lifting emits w=160: {on}");
        let off = host.dispatch(toggle, exact_runner::Event::Press);
        assert_eq!(read_w(&off), Some(80.0), "lowering emits w=80: {off}");
    }

    /// Bordered scrollers emit border-box extents (adding end border on
    /// non-reversed axes and keeping reversed `frame - min`) so the native
    /// scroll view's range matches CSS `scrollWidth - clientWidth` on both
    /// untransformed and transformed paths.
    #[test]
    fn bordered_scroller_content_extent_preserves_full_scroll_range() {
        for (label, tf) in [
            ("untransformed", ""),
            ("transformed", " transform=\"translate(0px, 0px)\""),
        ] {
            let left_border = format!(
                r#"component App
  view
    box testId="port" overflow="scroll" box-sizing="border-box" width=100 height=100 border-left-width=20 border-left-style="solid"
      box width=90 height=50{tf}
"#
            );
            let lb = port_content(&left_border, None).0;
            assert_eq!(
                (lb[0], lb[1], lb[2], lb[3].max(100.0)),
                (0.0, 0.0, 110.0, 100.0),
                "{label} border-left=20, 90x50 child -> w=110 (maxScrollX=10): {lb:?}"
            );

            let top_border = format!(
                r#"component App
  view
    box testId="port" overflow="scroll" box-sizing="border-box" width=100 height=100 border-top-width=20 border-top-style="solid"
      box width=50 height=90{tf}
"#
            );
            let tb = port_content(&top_border, None).0;
            assert_eq!(
                (tb[0], tb[1], tb[2].max(100.0), tb[3]),
                (0.0, 0.0, 100.0, 110.0),
                "{label} border-top=20, 50x90 child -> h=110 (maxScrollY=10): {tb:?}"
            );

            let all_borders = format!(
                r#"component App
  view
    box testId="port" overflow="scroll" box-sizing="border-box" width=100 height=100 border-width=10 border-style="solid"
      box width=150 height=50{tf}
"#
            );
            let ab = port_content(&all_borders, None).0;
            assert_eq!(
                (ab[0], ab[1], ab[2], ab[3].max(100.0)),
                (0.0, 0.0, 170.0, 100.0),
                "{label} border=10 all sides, 150x50 child -> w=170 (maxScrollX=70): {ab:?}"
            );

            let reversed_borders = format!(
                r#"component App
  view
    box testId="port" overflow="scroll" display="flex" flex-direction="row-reverse" box-sizing="border-box" width=100 height=100 border-width=10 border-style="solid"
      box width=150 height=50 flex-shrink=0{tf}
"#
            );
            let rb = port_content(&reversed_borders, None).0;
            assert_eq!(
                (rb[0], rb[1], rb[2], rb[3].max(100.0)),
                (-70.0, 0.0, 170.0, 100.0),
                "{label} reversed border=10 all sides, 150x50 child -> min_x=-70, w=170: {rb:?}"
            );
        }
    }

    /// A negative end margin on a relatively shifted in-flow child records its
    /// signed pre-offset margin box so a skewed sibling does not add blank
    /// scroll space (Chromium: 200), and crossing the perspective eye plane
    /// projects corners directly (Chromium: 100×533) for nested and document
    /// scrolling alike.
    #[test]
    fn negative_end_margin_and_perspective_eye_crossing_match_chromium() {
        for (label, sibling) in [
            ("untransformed", ""),
            (
                "skewed-sibling",
                "      box width=1 height=1 transform=\"skewX(1deg)\"\n",
            ),
        ] {
            let src = format!(
                r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box width=300 height=20 margin-right=-100 position="relative" left=-400
      box width=200 height=20
{sibling}"#
            );
            assert_eq!(
                port_content(&src, None).0[2],
                200.0,
                "{label}: negative end margin stays at 200"
            );
        }

        let persp_scroller = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100
      box width=100 height=100 perspective="100px" perspective-origin="0 0"
        box width=100 height=100 transform-origin="0 0" translate="0 0 80px" rotate="y -45deg" transform="skewX(1deg)"
"#;
        let sc = port_content(persp_scroller, None).0;
        assert!(
            (sc[2] - 100.0).abs() < 0.05 && (sc[3] - 532.89).abs() < 0.1,
            "nested perspective eye crossing: {sc:?}"
        );

        let persp_doc = r#"component App
  view
    box width=100 height=100 perspective="100px" perspective-origin="0 0"
      box width=100 height=100 transform-origin="0 0" translate="0 0 80px" rotate="y -45deg" transform="skewX(1deg)"
"#;
        let plan = contract::compile(persp_doc).unwrap().encode();
        let (host, _) = Host::boot(
            &plan,
            NoData,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            100.,
            100.,
        )
        .unwrap();
        let k = host.runner.kernel();
        let root = k.node(k.roots()[0]).unwrap();
        let doc = document_extent(&root, k);
        assert!(
            (doc[2] - 100.0).abs() < 0.05 && (doc[3] - 532.89).abs() < 0.1,
            "document perspective eye crossing: {doc:?}"
        );

        // Subpixel perspective (< 1 px) clamps to 1 px (CSS Transforms 2 §4.1 -> 400×200).
        let subpixel_persp = r#"component App
  view
    box testId="port" overflow="auto" width=100 height=100 perspective="0.5px" perspective-origin="0 0"
      box width=100 height=100 transform-origin="0 0" translate="0 0 0.5px" transform="skewX(45deg)"
"#;
        let sp = port_content(subpixel_persp, None).0;
        assert!(
            (sp[2] - 400.0).abs() < 0.05 && (sp[3] - 200.0).abs() < 0.05,
            "subpixel perspective 0.5px clamps to 1px: {sp:?}"
        );
    }
}
