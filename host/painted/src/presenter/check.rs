//! `check` on the painted host (LLP 1116.003 D8): screen observations the driver
//! judges (`scripts/agent-check.mjs`, `scripts/check-regions.mjs`) — each shown
//! node's box in page coordinates, text fit and ink, control targets, overlap,
//! covers (bars, keyboard, sheets, sibling nodes, offscreen), safe areas, folds,
//! horizontal overflow, and cards.
use super::*;
use exact_kernel::{
    BoxSizing, ColorValue, Display, NodeRef, NodeType, Overflow, PositionType, PropId, StyleId,
    ViewId,
};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

#[path = "check/cover.rs"]
mod cover;
#[path = "check/target.rs"]
mod target;
#[path = "check/text.rs"]
mod text;

#[cfg(test)]
#[path = "check/tests.rs"]
mod tests;

pub(super) type JsonObj = Map<String, Value>;

pub(super) struct CheckBar {
    pub(super) name: &'static str,
    pub(super) rect: Rect4,
    pub(super) top: bool,
}

pub(super) struct CheckOwner {
    pub(super) outer: Rect4,
    pub(super) safe: Rect4,
}

pub(super) struct CheckCtx {
    pub(super) port: Rect4,
    pub(super) win_in_page: Rect4,
    pub(super) target_min: u32,
    pub(super) keyboard: Option<f32>,
    pub(super) bars: Vec<CheckBar>,
    pub(super) owners: Vec<CheckOwner>,
    pub(super) boxes: Vec<PaintedBox>,
    pub(super) box_index: HashMap<ViewId, usize>,
    pub(super) limits: BTreeMap<ViewId, f32>,
    pub(super) page_max_scroll: (f32, f32),
    pub(super) frame_dark: bool,
    pub(super) frame_bg: [u8; 4],
    pub(super) sheet_route: Option<ViewId>,
}

pub(super) fn rect_json(r: Rect4) -> Value {
    json!({
        "x": r2(r.0),
        "y": r2(r.1),
        "w": r2(r.2),
        "h": r2(r.3),
    })
}

pub(super) fn insert_rect(obj: &mut JsonObj, r: Rect4) {
    obj.insert("x".into(), json!(r2(r.0)));
    obj.insert("y".into(), json!(r2(r.1)));
    obj.insert("w".into(), json!(r2(r.2)));
    obj.insert("h".into(), json!(r2(r.3)));
}

pub(super) fn rgba_json(c: [u8; 4], alpha_scale: f32) -> Option<Value> {
    let a = (f32::from(c[3]) / 255.0) * alpha_scale;
    if a <= 0.0 {
        return None;
    }
    Some(json!([c[0], c[1], c[2], r2(a.min(1.0))]))
}

pub(super) fn color_role_name(c: ColorValue) -> Option<&'static str> {
    match c {
        ColorValue::Role(id) => exact_kernel::generated::COLOR_ROLES
            .get(usize::from(id))
            .map(|r| r.name),
        _ => None,
    }
}

pub(super) fn intersect(a: Rect4, b: Rect4) -> Option<Rect4> {
    let x0 = a.0.max(b.0);
    let y0 = a.1.max(b.1);
    let x1 = (a.0 + a.2).min(b.0 + b.2);
    let y1 = (a.1 + a.3).min(b.1 + b.3);
    let w = x1 - x0;
    let h = y1 - y0;
    (w > 0.0 && h > 0.0).then_some((x0, y0, w, h))
}

pub(super) fn intersects(a: Rect4, b: Rect4) -> bool {
    a.0 < b.0 + b.2 && a.0 + a.2 > b.0 && a.1 < b.1 + b.3 && a.1 + a.3 > b.1
}

pub(super) fn contains_point(r: Rect4, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

pub(super) fn rect_differs(a: Rect4, b: Rect4) -> bool {
    (a.0 - b.0).abs() > 0.5
        || (a.1 - b.1).abs() > 0.5
        || (a.2 - b.2).abs() > 0.5
        || (a.3 - b.3).abs() > 0.5
}

pub(super) fn is_scroll_overflow(o: Overflow) -> bool {
    matches!(o, Overflow::Scroll | Overflow::Auto)
}

pub(super) fn clips_axis(o: Overflow) -> bool {
    o != Overflow::Visible
}

impl<D: DataSource> Presenter<D> {
    /// Observe the presented screen for `scripts/agent-check.mjs`.
    pub(crate) fn agent_check(&mut self, _req: &Value) -> String {
        let _roles = self.host.runner().bind_roles();
        self.boxes();
        let boxes = self.resolved_boxes();
        let limits = self.collection_scroll_limits();
        let (vw, vh) = self.viewport;
        let port: Rect4 = (0.0, 0.0, vw, vh);
        let (ox, oy) = self.page_origin();
        let (win_w, win_h, capture) = match self.window.window {
            Some(win) => (
                win.size.0,
                win.size.1,
                json!({
                    "x": r2(ox),
                    "y": r2(oy),
                    "w": r2(win.size.0),
                    "h": r2(win.size.1),
                }),
            ),
            None => (
                vw,
                vh,
                json!({
                    "x": 0.0,
                    "y": 0.0,
                    "w": r2(vw),
                    "h": r2(vh),
                }),
            ),
        };
        let win_in_page: Rect4 = (-ox, -oy, win_w, win_h);
        let bars = self
            .bar_frames_in_page()
            .into_iter()
            .map(|(name, rect, top)| CheckBar { name, rect, top })
            .collect();
        let sheet = self.top_sheet();
        let mut owners = Vec::new();
        let mut divisions = Vec::new();
        if let Some(win) = self.window.window {
            let overscan = self.tv_margin(win.size);
            let safe: [f32; 4] =
                std::array::from_fn(|i| win.bars[i].max(win.cutout[i]).max(overscan[i]));
            let safe_rect = (
                safe[3] - ox,
                safe[0] - oy,
                (win.size.0 - safe[3] - safe[1]).max(0.0),
                (win.size.1 - safe[0] - safe[2]).max(0.0),
            );
            owners.push(CheckOwner {
                outer: win_in_page,
                safe: safe_rect,
            });
            if let Some((_, srect)) = sheet {
                owners.push(CheckOwner {
                    outer: srect,
                    safe: (srect.0, srect.1, srect.2, (srect.3 - safe[2]).max(0.0)),
                });
            }
            if let Some(feature) = self.window.feature {
                let [start, end] = feature.bounds;
                if end - start > 0.5 {
                    let band = match feature.axis {
                        1 => Some((start - ox, -oy, end - start, win.size.1)),
                        2 => Some((-ox, start - oy, win.size.0, end - start)),
                        _ => None,
                    };
                    if let Some(r) = band {
                        divisions.push(rect_json(r));
                    }
                }
            }
        }
        let target_min: u32 = if cfg!(target_os = "android")
            || crate::paint::look::material()
            || self.device.as_ref().is_some_and(|d| d.touch)
        {
            48
        } else if self.host.runner().viewport().preferences.pointer == exact_runner::Pointer::Coarse
        {
            44
        } else {
            24
        };
        let kernel = self.host.kernel();
        let mut box_index = HashMap::with_capacity(boxes.len());
        for (idx, b) in boxes.iter().enumerate() {
            if self.display.allows(kernel, b.id) {
                box_index.entry(b.id).or_insert(idx);
            }
        }
        let page_max_scroll = self.page_scroll_bounds();
        let ctx = CheckCtx {
            port,
            win_in_page,
            target_min,
            keyboard: self.keyboard_top_in_page(),
            bars,
            owners,
            boxes,
            box_index,
            limits,
            page_max_scroll,
            frame_dark: self.dark(),
            frame_bg: self.window_background(),
            sheet_route: sheet.map(|(id, _)| id),
        };
        let mut items: Vec<JsonObj> = Vec::new();
        let mut visited: HashSet<ViewId> = HashSet::new();
        let mut target_edges: Vec<Rect4> = Vec::new();
        for root in self.check_roots(&ctx) {
            self.walk_check(
                &ctx,
                root,
                WalkState {
                    alpha: 1.0,
                    held: false,
                    out: false,
                    parent: None,
                    layer: None,
                },
                &mut visited,
                &mut target_edges,
                &mut items,
            );
        }
        target::observe_target_reach(self, &ctx, &target_edges, &mut items);
        let palette = palette_json();
        let mut reply = JsonObj::new();
        reply.insert("viewport".into(), rect_json(port));
        reply.insert("capture".into(), capture);
        reply.insert(
            "scheme".into(),
            Value::String(if ctx.frame_dark { "dark" } else { "light" }.into()),
        );
        reply.insert("target".into(), json!(ctx.target_min));
        reply.insert("palette".into(), palette);
        if let Some(kb) = ctx.keyboard {
            reply.insert("keyboard".into(), json!(r2(kb)));
        }
        if !ctx.owners.is_empty() {
            let owners_json: Vec<Value> = ctx
                .owners
                .iter()
                .map(|o| {
                    let mut m = JsonObj::new();
                    insert_rect(&mut m, o.outer);
                    m.insert("safe".into(), rect_json(o.safe));
                    Value::Object(m)
                })
                .collect();
            reply.insert("owners".into(), Value::Array(owners_json));
        }
        if !divisions.is_empty() {
            reply.insert("divisions".into(), Value::Array(divisions));
        }
        reply.insert(
            "items".into(),
            Value::Array(items.into_iter().map(Value::Object).collect()),
        );
        Value::Object(reply).to_string()
    }

    fn page_scroll_bounds(&self) -> (f32, f32) {
        let s = self.page_scroller();
        ((s.max.0 - s.min.0).max(0.0), (s.max.1 - s.min.1).max(0.0))
    }

    fn check_roots(&self, ctx: &CheckCtx) -> Vec<ViewId> {
        let mut roots = Vec::new();
        if let Some(sheet) = ctx.sheet_route {
            roots.push(sheet);
            for alert in self.alert_roots() {
                if !self.top_inert(alert) && !roots.contains(&alert) {
                    roots.push(alert);
                }
            }
            return roots;
        }
        if self.alert_inert() {
            if let Some(active) = self.alert_root() {
                roots.push(active);
            }
            for alert in self.alert_roots() {
                if !self.top_inert(alert) && !roots.contains(&alert) {
                    roots.push(alert);
                }
            }
            return roots;
        }
        roots.extend(self.host.roots());
        for alert in self.alert_roots() {
            if !self.top_inert(alert) && !roots.contains(&alert) {
                roots.push(alert);
            }
        }
        roots
    }

    fn walk_check(
        &mut self,
        ctx: &CheckCtx,
        id: ViewId,
        st: WalkState,
        visited: &mut HashSet<ViewId>,
        target_edges: &mut Vec<Rect4>,
        items: &mut Vec<JsonObj>,
    ) {
        if !visited.insert(id) {
            return;
        }
        let (display_none, children, is_native_button, is_popover, is_text_para, holds_x) = {
            let kernel = self.host.kernel();
            let Some(node) = kernel.node(id) else {
                return;
            };
            if node.style.display == Display::None {
                return;
            }
            let (route_hidden, route_inert) = self.host.route_visibility(id);
            if route_hidden || route_inert || self.placement_hidden(id) || self.top_inert(id) {
                return;
            }
            let is_native_button = node.node_type == NodeType::Control
                && node.props.str(PropId::Type) == Some("button");
            let is_popover = node.props.str(PropId::Popover).is_some();
            let is_text_para = node.node_type == NodeType::Text && !node.is_inline_run();
            let (ox, oy) = effective_overflow(&node);
            let is_scroller = matches!(node.node_type, NodeType::ScrollView | NodeType::List)
                || is_scroll_overflow(ox)
                || is_scroll_overflow(oy);
            let sideways = !is_scroller || node.style.written.has(StyleId::OverflowX);
            let holds_x = sideways && clips_axis(ox);
            (
                false,
                if is_native_button {
                    Vec::new()
                } else {
                    node.children()
                },
                is_native_button,
                is_popover,
                is_text_para,
                holds_x,
            )
        };
        if display_none {
            return;
        }
        let shown_opacity = self.host.presented(id).opacity;
        let a = st.alpha * shown_opacity;
        if a <= 0.01 {
            return;
        }
        let layer_below = st.layer.or_else(|| is_popover.then_some(id));
        let mut held_below = st.held;
        let mut out_below = st.out;
        let mut next_parent = st.parent;

        if let Some(&idx) = ctx.box_index.get(&id) {
            let pbox = &ctx.boxes[idx];
            let b = pbox.rect;
            if b.2 > 0.0 && b.3 > 0.0 && intersects(b, ctx.win_in_page) {
                target_edges.push(b);
            }
            if pbox.visible {
                next_parent = Some(id);
                let start = items.len();
                self.observe_scroll(ctx, id, b, items);
                let on_screen = b.2 > 0.0
                    && b.3 > 0.0
                    && (intersects(b, ctx.port) || intersects(b, ctx.win_in_page));
                if on_screen {
                    let mut item = JsonObj::new();
                    insert_rect(&mut item, b);
                    item.insert("id".into(), json!(id));
                    if let Some(layer) = layer_below {
                        item.insert("layer".into(), json!(layer));
                    }
                    let past = (b.0 + b.2 - (ctx.port.0 + ctx.port.2)).max(ctx.port.0 - b.0);
                    if !st.held && past > 1.0 && !self.is_pinned(id) {
                        item.insert("outX".into(), json!(r2(past)));
                        held_below = true;
                        out_below = true;
                    } else if !st.out
                        && b.0 >= ctx.port.0 - 1.0
                        && b.0 + b.2 <= ctx.port.0 + ctx.port.2 + 1.0
                    {
                        if let Some(parent) = st.parent {
                            if let Some(s) = self.spill(ctx, id, b, parent) {
                                item.insert("spill".into(), s);
                                out_below = true;
                            }
                        }
                    }
                    if let Some(parent) = st.parent {
                        if let Some(padded) = self.padded_width(id, parent) {
                            item.insert("padded".into(), padded);
                        }
                    }
                    if is_text_para {
                        text::observe_paragraph(self, ctx, id, pbox, a, &mut item);
                    }
                    self.observe_control(ctx, id, b, true, &mut item);
                    let through = self.passes_touches(id);
                    if through && self.laid_over_as_announcement(id) {
                        item.insert("overlay".into(), Value::Bool(true));
                    }
                    if !through && (item.contains_key("control") || item.contains_key("text")) {
                        let mut beneath = None;
                        let cov = self.check_cover(ctx, id, b, &mut beneath);
                        if let Some(ben) = beneath {
                            item.insert("beneath".into(), ben);
                        }
                        if let Some(c) = cov {
                            if item.contains_key("control")
                                || c.get("kind").and_then(Value::as_str) != Some("offscreen")
                            {
                                item.insert("cover".into(), c);
                            }
                        }
                    }
                    if !item.contains_key("text") && !item.contains_key("control") {
                        self.observe_fill(ctx, id, b, a, st.alpha < 0.999, &mut item);
                    }
                    if item.contains_key("text")
                        || item.contains_key("control")
                        || item.contains_key("fill")
                    {
                        self.insert_presented(ctx, id, pbox, &mut item);
                    }
                    if item.contains_key("text") || item.contains_key("control") {
                        self.insert_place(ctx, id, pbox, &mut item);
                    }
                    let keep = ["text", "control", "fill", "outX", "spill", "padded"]
                        .iter()
                        .any(|k| item.contains_key(*k));
                    if keep {
                        items.push(item);
                    }
                    if is_native_button {
                        text::observe_native_button_label(
                            self,
                            ctx,
                            id,
                            pbox,
                            a,
                            layer_below,
                            items,
                        );
                    }
                    if is_text_para {
                        text::observe_inline_pressables(self, ctx, id, pbox, a, layer_below, items);
                    }
                } else if is_text_para
                    && b.2 < 1.0
                    && b.3 > 0.0
                    && b.0 >= ctx.port.0 - 1.0
                    && b.0 <= ctx.port.0 + ctx.port.2 + 1.0
                    && b.1 + b.3 > ctx.port.1
                    && b.1 < ctx.port.1 + ctx.port.3
                {
                    let mut item = JsonObj::new();
                    insert_rect(&mut item, b);
                    item.insert("id".into(), json!(id));
                    if let Some(layer) = layer_below {
                        item.insert("layer".into(), json!(layer));
                    }
                    text::observe_paragraph(self, ctx, id, pbox, a, &mut item);
                    if item.contains_key("text") {
                        item.insert("squeezed".into(), Value::Bool(true));
                        items.push(item);
                    }
                } else if b.2 > 0.0
                    && b.3 > 0.0
                    && b.0 + b.2 > ctx.port.0
                    && b.0 < ctx.port.0 + ctx.port.2
                {
                    let mut item = JsonObj::new();
                    insert_rect(&mut item, b);
                    item.insert("id".into(), json!(id));
                    if let Some(layer) = layer_below {
                        item.insert("layer".into(), json!(layer));
                    }
                    self.observe_control(ctx, id, b, false, &mut item);
                    if item.contains_key("control") {
                        let mut ignored = None;
                        if let Some(c) = self.check_cover(ctx, id, b, &mut ignored) {
                            if c.get("kind").and_then(Value::as_str) == Some("offscreen") {
                                item.insert("cover".into(), c);
                                items.push(item);
                            }
                        }
                    }
                }
                if (b.2 <= 0.0 || b.3 <= 0.0 || !intersects(b, ctx.win_in_page))
                    && !items[start..].iter().any(|it| it.contains_key("control"))
                {
                    let tap_box = self.hit_slop_box(id, b);
                    if tap_box != b
                        && tap_box.2 > 0.0
                        && tap_box.3 > 0.0
                        && intersects(tap_box, ctx.win_in_page)
                    {
                        let mut item = JsonObj::new();
                        insert_rect(&mut item, b);
                        item.insert("id".into(), json!(id));
                        if let Some(layer) = layer_below {
                            item.insert("layer".into(), json!(layer));
                        }
                        self.observe_control(ctx, id, b, false, &mut item);
                        if item.contains_key("control") {
                            item.insert("tapAreaOnly".into(), Value::Bool(true));
                            items.push(item);
                        }
                    }
                }
            }
            if holds_x {
                held_below = true;
            }
        }
        for child in children {
            self.walk_check(
                ctx,
                child,
                WalkState {
                    alpha: a,
                    held: held_below,
                    out: out_below,
                    parent: next_parent,
                    layer: layer_below,
                },
                visited,
                target_edges,
                items,
            );
        }
    }

    fn observe_scroll(&self, ctx: &CheckCtx, id: ViewId, b: Rect4, items: &mut Vec<JsonObj>) {
        let kernel = self.host.kernel();
        let Some(node) = kernel.node(id) else { return };
        if !matches!(node.node_type, NodeType::ScrollView | NodeType::List) {
            return;
        }
        let is_list = node.node_type == NodeType::List;
        if is_list && node.children().is_empty() && self.scroll_range(id, &ctx.limits) == (0.0, 0.0)
        {
            return;
        }
        let Some(bounds) = self.scroll_bounds_of(id, &ctx.limits) else {
            return;
        };
        let (rx, ry) = self.scroll_range(id, &ctx.limits);
        let written = node.style.written;
        let x_written = is_scroll_overflow(bounds.axes.0) && written.has(StyleId::OverflowX);
        let horizontal_list = is_list
            && (is_scroll_overflow(bounds.axes.0) && !is_scroll_overflow(bounds.axes.1)
                || matches!(
                    node.style.flex_direction,
                    exact_kernel::FlexDirection::Row | exact_kernel::FlexDirection::RowReverse
                ));
        for axis in ["y", "x"] {
            let y = axis == "y";
            let allows = if is_list {
                horizontal_list == !y
            } else if y {
                is_scroll_overflow(bounds.axes.1)
            } else {
                x_written
            };
            if !allows {
                continue;
            }
            let p = if y { b.3 } else { b.2 };
            let c = p + if y { ry } else { rx };
            if p >= 44.0 || c <= p + 0.5 {
                continue;
            }
            if !is_list && y && x_written && !written.has(StyleId::OverflowY) && c - p < 44.0 {
                continue;
            }
            let Some(clip) = self.visible_rect(ctx, id, ctx.port) else {
                continue;
            };
            let w = (b.0 + b.2).min(clip.0 + clip.2) - b.0.max(clip.0);
            let h = (b.1 + b.3).min(clip.1 + clip.3) - b.1.max(clip.1);
            if !(w > 0.0 || (!y && b.2 == 0.0 && w == 0.0))
                || !(h > 0.0 || (y && b.3 == 0.0 && h == 0.0))
            {
                continue;
            }
            let first = if is_list && p == 0.0 {
                Some(44.0)
            } else {
                self.first_child_size(id, y)
            };
            let Some(first) = first else { continue };
            if p >= first.min(44.0) {
                continue;
            }
            if self.axis_explicitly_sized(&node, y) {
                continue;
            }
            let mut item = JsonObj::new();
            insert_rect(&mut item, b);
            item.insert("id".into(), json!(id));
            item.insert(
                "squeezed".into(),
                json!({ "axis": axis, "port": r2(p), "content": r2(c) }),
            );
            items.push(item);
        }
    }

    fn first_child_size(&self, id: ViewId, vertical: bool) -> Option<f32> {
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        let visible_kids = |nid: ViewId| -> Vec<ViewId> {
            kernel
                .node(nid)
                .map(|n| {
                    n.children()
                        .into_iter()
                        .filter(|&c| {
                            kernel.node(c).is_some_and(|cn| {
                                cn.style.display != Display::None && self.host.paints(c)
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut rows = visible_kids(id);
        if node.node_type == NodeType::ScrollView && rows.len() == 1 {
            let nested = visible_kids(rows[0]);
            if nested.len() > 1 {
                rows = nested;
            }
        }
        rows.into_iter().find_map(|cid| {
            let cn = kernel.node(cid)?;
            let sz = if vertical {
                cn.frame.height
            } else {
                cn.frame.width
            };
            (sz > 0.0).then_some(sz)
        })
    }

    fn axis_explicitly_sized(&self, node: &NodeRef<'_>, y: bool) -> bool {
        let s = node.style;
        let len = if y {
            node.frame.height
        } else {
            node.frame.width
        };
        let explicit = |dim: &exact_kernel::Dimension, written: bool| -> bool {
            if !written {
                return false;
            }
            match *dim {
                exact_kernel::Dimension::Auto => false,
                exact_kernel::Dimension::Points(pts) => pts <= len + 0.5,
                _ => true,
            }
        };
        let (dim, dim_id, max_dim, max_id) = if y {
            (
                &s.height,
                StyleId::Height,
                &s.max_height,
                StyleId::MaxHeight,
            )
        } else {
            (&s.width, StyleId::Width, &s.max_width, StyleId::MaxWidth)
        };
        if explicit(dim, s.written.has(dim_id)) || explicit(max_dim, s.written.has(max_id)) {
            return true;
        }
        if let Some(parent) = node.parent.and_then(|pid| self.host.kernel().node(pid)) {
            let flex_parent = parent.style.display == Display::Flex;
            let same_axis = matches!(
                parent.style.flex_direction,
                exact_kernel::FlexDirection::Column | exact_kernel::FlexDirection::ColumnReverse
            ) == y;
            if flex_parent
                && same_axis
                && s.flex_grow == 0.0
                && s.flex_shrink == 0.0
                && explicit(&s.flex_basis, s.written.has(StyleId::FlexBasis))
            {
                return true;
            }
        }
        false
    }

    fn padded_width(&self, id: ViewId, parent_id: ViewId) -> Option<Value> {
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        let parent = kernel.node(parent_id)?;
        let is_box = |t: NodeType| matches!(t, NodeType::View | NodeType::ScrollView);
        if !is_box(node.node_type) || !is_box(parent.node_type) {
            return None;
        }
        let s = node.style;
        let has_pad = s.written.has(StyleId::PaddingLeft) || s.written.has(StyleId::PaddingRight);
        if !has_pad
            || s.box_sizing == BoxSizing::BorderBox
            || matches!(
                node.layout_position(),
                PositionType::Absolute | PositionType::Fixed
            )
        {
            return None;
        }
        let (pox, _) = effective_overflow(&parent);
        if is_scroll_overflow(pox) && parent.style.written.has(StyleId::OverflowX) {
            return None;
        }
        let (nl, _, nr, _) = kernel.resolved_padding(node.key).unwrap_or_default();
        let nb = s.border_widths();
        let pad = nl + nr + nb[1] + nb[3];
        let (pl, _, pr, _) = kernel.resolved_padding(parent.key).unwrap_or_default();
        let pb = parent.style.border_widths();
        let room = (parent.frame.width - pl - pr - pb[1] - pb[3]).max(0.0);
        let past = node.frame.width - room;
        if pad <= 0.5 || past <= 1.5 || node.frame.width - pad > room + 1.5 {
            return None;
        }
        let mut out = JsonObj::new();
        out.insert("by".into(), json!(parent_id));
        out.insert("dx".into(), json!(r2(past)));
        out.insert("pad".into(), json!(r2(pad)));
        if s.written.has(StyleId::Width) {
            if let exact_kernel::Dimension::Percent(pct) = s.width {
                out.insert("width".into(), json!(format!("{}%", r2(pct))));
            }
        }
        Some(Value::Object(out))
    }

    fn spill(&self, ctx: &CheckCtx, id: ViewId, b: Rect4, parent_id: ViewId) -> Option<Value> {
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        let parent = kernel.node(parent_id)?;
        if !matches!(parent.style.display, Display::Flex | Display::Grid) {
            return None;
        }
        let (pox, _) = effective_overflow(&parent);
        if clips_axis(pox)
            || matches!(
                node.layout_position(),
                PositionType::Absolute | PositionType::Fixed
            )
            || self.host.presented(id).transform.is_some()
            || self.is_pinned(id)
        {
            return None;
        }
        let pbox = ctx.box_index.get(&parent_id).map(|&i| &ctx.boxes[i])?;
        let pb = pbox.rect;
        let borders = parent.style.border_widths();
        let left = pb.0 + borders[3];
        let right = pb.0 + pb.2 - borders[1];
        let dx = (b.0 + b.2 - right).max(left - b.0);
        if dx <= 1.5 {
            return None;
        }
        let vis = self.visible_rect(ctx, id, b)?;
        if vis.0 > b.0 + 0.5 || vis.0 + vis.2 < b.0 + b.2 - 0.5 {
            return None;
        }
        Some(json!({ "by": parent_id, "dx": r2(dx) }))
    }

    pub(super) fn observe_control(
        &mut self,
        ctx: &CheckCtx,
        id: ViewId,
        b: Rect4,
        with_backing: bool,
        item: &mut JsonObj,
    ) {
        let kernel = self.host.kernel();
        let Some(node) = kernel.node(id) else { return };
        let is_button =
            node.node_type == NodeType::Control && node.props.str(PropId::Type) == Some("button");
        let is_control_node =
            node.node_type == NodeType::Control && node.props.str(PropId::Type) != Some("progress");
        let is_field = node.node_type == NodeType::TextInput;
        let takes = self.takes_press(id) || is_button;
        if !takes && !is_control_node && !is_field {
            return;
        }
        let kind = if is_field {
            "field"
        } else if is_button {
            "button"
        } else if is_control_node {
            node.props.str(PropId::Type).unwrap_or("control")
        } else {
            "press"
        };
        item.insert("control".into(), Value::String(kind.into()));
        let platform_sized = self.is_platform_sized_control(id, b);
        item.insert(
            "sized".into(),
            Value::String(if platform_sized { "platform" } else { "author" }.into()),
        );
        if self.node_disabled(id) {
            item.insert("disabled".into(), Value::Bool(true));
        }
        if with_backing && !item.contains_key("on") {
            if let Some(under) = text::backing(self, ctx, id, b) {
                item.insert(
                    "on".into(),
                    match under.by {
                        Some(by) if by == id => Value::String("own".into()),
                        Some(by) => json!(by),
                        None => Value::String("page".into()),
                    },
                );
                if under.solid {
                    item.insert("solid".into(), Value::Bool(true));
                }
            }
        }
    }

    fn is_platform_sized_control(&mut self, id: ViewId, b: Rect4) -> bool {
        let kernel = self.host.kernel();
        let Some(node) = kernel.node(id) else {
            return false;
        };
        if node.style.appearance == exact_kernel::Appearance::None {
            return false;
        }
        match node.node_type {
            NodeType::TextInput => {
                let s = node.style;
                !s.written.has(StyleId::Width) && !s.written.has(StyleId::Height)
            }
            NodeType::Control => {
                if node.props.str(PropId::Type) != Some("button") {
                    let s = node.style;
                    return !s.written.has(StyleId::Width) && !s.written.has(StyleId::Height);
                }
                let face = kernel.press_face(id).unwrap_or_default();
                let Some(rows) = kernel.button_face_style(id) else {
                    return false;
                };
                let button_style = node.props.str(PropId::ButtonStyle).map(str::to_owned);
                let natural = crate::paint::button::measure(
                    &mut self.text.borrow_mut(),
                    &exact_kernel::ButtonMeasureRequest {
                        face,
                        style: rows,
                        button_style,
                        width: exact_kernel::AxisOffer::MaxContent,
                    },
                );
                b.2 >= natural.width - 1.0 && b.3 >= natural.height - 1.0
            }
            _ => false,
        }
    }

    fn observe_fill(
        &self,
        ctx: &CheckCtx,
        id: ViewId,
        b: Rect4,
        alpha: f32,
        faded: bool,
        item: &mut JsonObj,
    ) {
        let kernel = self.host.kernel();
        let Some(node) = kernel.node(id) else { return };
        if matches!(
            node.node_type,
            NodeType::Image | NodeType::List | NodeType::Svg | NodeType::SvgViewport
        ) || node.style.background_image != Default::default()
            || node.style.background_clip == exact_kernel::BackgroundClip::Text
            || b.2 < 16.0
            || b.3 < 16.0
        {
            return;
        }
        let dark = self.dark_at(id);
        let _accent = crate::paint::accent_scope(&node);
        let bg_val = node.style.background_color;
        let fill_rgba = self.host.presented(id).background(&node, kernel, dark);
        let Some(fill_json) = rgba_json(fill_rgba, alpha) else {
            return;
        };
        let radii = crate::paint::border::radii(&node, kernel, node.style).0;
        let radius = radii
            .iter()
            .filter_map(|d| match *d {
                exact_kernel::Dimension::Points(pts) => Some(pts),
                exact_kernel::Dimension::Percent(pct) => Some(pct / 100.0 * b.2.min(b.3)),
                _ => None,
            })
            .fold(0.0_f32, f32::max);
        let page = ctx
            .owners
            .first()
            .and_then(|o| intersect(o.safe, ctx.port))
            .unwrap_or(ctx.port);
        if radius <= 0.0 && (b.0 < page.0 + 2.0 || b.0 + b.2 > page.0 + page.2 - 2.0) {
            return;
        }
        if !self.holds_content(ctx, id) {
            return;
        }
        item.insert("fill".into(), fill_json);
        item.insert("radius".into(), json!(r2(radius)));
        if faded {
            item.insert("faded".into(), Value::Bool(true));
        }
        if let Some(role) = bg_val.and_then(color_role_name) {
            item.insert("fillRole".into(), Value::String(role.into()));
        }
        let widths = node.style.border_widths();
        let current = node.computed_row(StyleId::TextColor, |s| s.text_color);
        let colors = node.style.border_colors(current);
        let has_border = widths
            .iter()
            .zip(colors.iter())
            .any(|(&w, &c)| w > 0.0 && c.resolve(dark).a() > 0);
        if has_border || !node.style.box_shadow.0.is_empty() {
            item.insert("edge".into(), Value::Bool(true));
        }
    }

    fn holds_content(&self, ctx: &CheckCtx, id: ViewId) -> bool {
        let kernel = self.host.kernel();
        let Some(node) = kernel.node(id) else {
            return false;
        };
        for child in node.children() {
            let Some(cn) = kernel.node(child) else {
                continue;
            };
            if cn.style.display == Display::None
                || self.host.route_visibility(child).0
                || self.host.route_visibility(child).1
                || self.host.presented(child).opacity <= 0.01
            {
                continue;
            }
            if let Some(&idx) = ctx.box_index.get(&child) {
                let cb = &ctx.boxes[idx];
                if cb.visible && cb.rect.2 > 0.0 && cb.rect.3 > 0.0 {
                    let is_text = cn.node_type == NodeType::Text && !cn.is_inline_run();
                    let is_ctrl = matches!(cn.node_type, NodeType::Control | NodeType::TextInput)
                        || self.takes_press(child);
                    if is_text || is_ctrl {
                        return true;
                    }
                }
            }
            if self.holds_content(ctx, child) {
                return true;
            }
        }
        false
    }
}

#[derive(Clone, Copy)]
struct WalkState {
    alpha: f32,
    held: bool,
    out: bool,
    parent: Option<ViewId>,
    layer: Option<ViewId>,
}

fn palette_json() -> Value {
    let mut light = JsonObj::new();
    let mut dark = JsonObj::new();
    for (idx, role) in exact_kernel::generated::COLOR_ROLES.iter().enumerate() {
        let Ok(id) = u8::try_from(idx) else { break };
        let l = crate::paint::rgba(ColorValue::Role(id).resolve(false));
        let d = crate::paint::rgba(ColorValue::Role(id).resolve(true));
        light.insert(
            role.name.into(),
            json!([l[0], l[1], l[2], r2(f32::from(l[3]) / 255.0)]),
        );
        dark.insert(
            role.name.into(),
            json!([d[0], d[1], d[2], r2(f32::from(d[3]) / 255.0)]),
        );
    }
    json!({ "light": light, "dark": dark })
}
