//! Visibility clipping, safe-area placement, cover detection, scroll reachability,
//! and hit-slop/pinning helpers for `check`.
use super::*;
use crate::presenter::addressed_tap::PaintHit;
use exact_kernel::{NodeType, PositionType, PropId, StyleId, ViewId};
use serde_json::{json, Value};

impl<D: DataSource> Presenter<D> {
    pub(super) fn visible_rect(&self, ctx: &CheckCtx, id: ViewId, b: Rect4) -> Option<Rect4> {
        let mut r = self.clipped_rect(ctx, id, b)?;
        for bar in &ctx.bars {
            let bx = bar.rect;
            if bar.top {
                let cut = bx.1 + bx.3 - r.1;
                if cut > 0.0 {
                    r.1 += cut;
                    r.3 -= cut;
                }
            } else {
                let cut = r.1 + r.3 - bx.1;
                if cut > 0.0 {
                    r.3 -= cut;
                }
            }
            if r.2 <= 0.0 || r.3 <= 0.0 {
                return None;
            }
        }
        Some(r)
    }

    pub(super) fn clipped_rect(&self, ctx: &CheckCtx, id: ViewId, b: Rect4) -> Option<Rect4> {
        let Some(&idx) = ctx.box_index.get(&id) else {
            return Some(b);
        };
        match ctx.boxes[idx].clip {
            Some(c) => intersect(b, c),
            None => Some(b),
        }
    }

    pub(super) fn insert_presented(
        &self,
        ctx: &CheckCtx,
        id: ViewId,
        pbox: &PaintedBox,
        item: &mut JsonObj,
    ) {
        let b = pbox.rect;
        let vis = self
            .visible_rect(ctx, id, b)
            .unwrap_or((b.0, b.1, 0.0, 0.0));
        if rect_differs(vis, b) {
            item.insert("vis".into(), rect_json(vis));
        }
    }

    pub(super) fn insert_place(
        &self,
        ctx: &CheckCtx,
        id: ViewId,
        pbox: &PaintedBox,
        item: &mut JsonObj,
    ) {
        if ctx.owners.is_empty() {
            return;
        }
        let owner_idx = ctx
            .sheet_route
            .filter(|&sr| id == sr || self.is_inside(id, sr))
            .and_then(|_| (ctx.owners.len() > 1).then_some(1))
            .unwrap_or(0);
        let (scrolls, room) = self.scroll_room_for(ctx, id);
        if scrolls {
            item.insert("scrolls".into(), Value::Bool(true));
        }
        if !room.is_empty() {
            item.insert("room".into(), Value::Object(room));
        }
        if let Some(clip) = pbox.clip {
            let b = pbox.rect;
            let contains_b = clip.0 <= b.0 + 0.5
                && clip.1 <= b.1 + 0.5
                && clip.0 + clip.2 >= b.0 + b.2 - 0.5
                && clip.1 + clip.3 >= b.1 + b.3 - 0.5;
            if !contains_b || item.contains_key("ink") || item.contains_key("lines") {
                item.insert("clip".into(), rect_json(clip));
            }
        }
        item.insert("owner".into(), json!(owner_idx));
    }

    fn scroll_room_for(&self, ctx: &CheckCtx, id: ViewId) -> (bool, JsonObj) {
        let kernel = self.host.kernel();
        let mut scrolls = false;
        let mut top = 0.0_f32;
        let mut bottom = 0.0_f32;
        let mut left = 0.0_f32;
        let mut right = 0.0_f32;
        let mut at = kernel.node(id).and_then(|n| n.parent);
        let mut stuck = self.is_own_pinned(id);
        while let Some(aid) = at {
            let Some(node) = kernel.node(aid) else { break };
            if !stuck {
                if let Some(bounds) = self.scroll_bounds_of(aid, &ctx.limits) {
                    let (sx, sy) = self.scroll_of(aid);
                    let (rx, ry) = self.scroll_range(aid, &ctx.limits);
                    let allows_x = is_scroll_overflow(bounds.axes.0) && rx > 0.5;
                    let allows_y = is_scroll_overflow(bounds.axes.1) && ry > 0.5;
                    if allows_x || allows_y {
                        scrolls = true;
                    }
                    if allows_y {
                        top = top.max((sy - bounds.min.1).max(0.0));
                        bottom = bottom.max((bounds.max.1 - sy).max(0.0));
                    }
                    if allows_x {
                        left = left.max((sx - bounds.min.0).max(0.0));
                        right = right.max((bounds.max.0 - sx).max(0.0));
                    }
                }
            }
            stuck |= self.is_own_pinned(aid);
            at = node.parent;
        }
        if !stuck {
            let (px, py) = self.page;
            let (pmx, pmy) = ctx.page_max_scroll;
            if pmy > 0.5 {
                top = top.max(py.max(0.0));
                bottom = bottom.max((pmy - py).max(0.0));
            }
            if pmx > 0.5 {
                left = left.max(px.max(0.0));
                right = right.max((pmx - px).max(0.0));
            }
        }
        let mut room = JsonObj::new();
        for (k, v) in [
            ("top", top),
            ("bottom", bottom),
            ("left", left),
            ("right", right),
        ] {
            if v > 0.5 {
                room.insert(k.into(), json!(r2(v)));
            }
        }
        (scrolls, room)
    }

    pub(super) fn check_cover(
        &mut self,
        ctx: &CheckCtx,
        id: ViewId,
        b: Rect4,
        beneath: &mut Option<Value>,
    ) -> Option<Value> {
        let (_seen, seen_y) = self.shown_port(ctx, id);
        let mx = b.0 + b.2 / 2.0;
        let my = b.1 + b.3 / 2.0;
        let px = mx.clamp(
            ctx.port.0 + 1.0,
            (ctx.port.0 + ctx.port.2 - 1.0).max(ctx.port.0),
        );
        let py = my.clamp(
            ctx.port.1 + 1.0,
            (ctx.port.1 + ctx.port.3 - 1.0).max(ctx.port.1),
        );
        if seen_y.is_none_or(|(lo, hi)| my >= hi || my < lo) {
            let up = seen_y.map_or(my < ctx.port.1 + ctx.port.3 / 2.0, |(lo, _)| my < lo);
            let screen = seen_y.is_none() || my >= ctx.port.1 + ctx.port.3 || my < ctx.port.1;
            if self.reachable_by_scroll(ctx, id, None, up, 0.0, false) {
                return None;
            }
            return Some(json!({
                "kind": "offscreen",
                "name": format!(
                    "the {} of {}",
                    if up { "top" } else { "bottom" },
                    if screen { "the screen" } else { "its scroller" }
                ),
            }));
        }
        if let Some(kb) = ctx.keyboard {
            if py >= kb {
                if self.reachable_by_scroll(ctx, id, None, false, py - kb, false) {
                    return None;
                }
                return Some(json!({ "kind": "keyboard", "name": "the software keyboard" }));
            }
        }
        for bar in &ctx.bars {
            if contains_point(bar.rect, px, py) {
                let by = if bar.top {
                    bar.rect.1 + bar.rect.3 - py
                } else {
                    py - bar.rect.1
                };
                if self.reachable_by_scroll(ctx, id, None, bar.top, by, false) {
                    return None;
                }
                return Some(json!({ "kind": "bar", "name": bar.name }));
            }
        }
        let hit = self.painted_hit(&ctx.boxes, px, py, PaintHit::Published)?;
        if hit == id || self.is_inside(hit, id) || self.is_inside(id, hit) {
            return None;
        }
        // Highest ancestor of `hit` that is not an ancestor of `id` (the sibling surface).
        let kernel = self.host.kernel();
        let mut top_node = hit;
        let mut cur = kernel.node(hit).and_then(|n| n.parent);
        while let Some(pid) = cur {
            if pid == id || self.is_inside(id, pid) {
                break;
            }
            top_node = pid;
            cur = kernel.node(pid).and_then(|n| n.parent);
        }
        if let Some(&tidx) = ctx.box_index.get(&top_node) {
            let mut m = JsonObj::new();
            insert_rect(&mut m, ctx.boxes[tidx].rect);
            m.insert("by".into(), json!(top_node));
            *beneath = Some(Value::Object(m));
        }
        let cb = ctx
            .box_index
            .get(&hit)
            .map(|&i| ctx.boxes[i].rect)
            .unwrap_or((px, py, 1.0, 1.0));
        let mid_y = seen_y.map_or(ctx.port.1 + ctx.port.3 / 2.0, |(lo, hi)| (lo + hi) / 2.0);
        let above = (cb.1 + cb.3 / 2.0) < mid_y;
        let by = if above {
            (cb.1 + cb.3 - py).max(0.0)
        } else {
            (py - cb.1).max(0.0)
        };
        if self.reachable_by_scroll(ctx, id, Some(hit), above, by, false) {
            return None;
        }
        if self.slides_horizontally(ctx, id, mx) {
            return None;
        }
        Some(json!({ "kind": "node", "name": "view", "by": hit }))
    }

    fn shown_port(&self, ctx: &CheckCtx, id: ViewId) -> (Option<Rect4>, Option<(f32, f32)>) {
        let mut r = Some(ctx.port);
        let mut lo_y = ctx.port.1;
        let mut hi_y = ctx.port.1 + ctx.port.3;
        let kernel = self.host.kernel();
        let mut at = kernel.node(id).and_then(|n| n.parent);
        while let Some(aid) = at {
            let Some(node) = kernel.node(aid) else { break };
            let (ox, oy) = effective_overflow(&node);
            if matches!(node.node_type, NodeType::ScrollView | NodeType::List)
                || is_scroll_overflow(ox)
                || is_scroll_overflow(oy)
            {
                if let Some(&idx) = ctx.box_index.get(&aid) {
                    let box_r = ctx.boxes[idx].rect;
                    r = r.and_then(|cur| intersect(cur, box_r));
                    lo_y = lo_y.max(box_r.1);
                    hi_y = hi_y.min(box_r.1 + box_r.3);
                }
            }
            at = node.parent;
        }
        (r, (lo_y < hi_y).then_some((lo_y, hi_y)))
    }

    pub(super) fn reachable_by_scroll(
        &self,
        ctx: &CheckCtx,
        id: ViewId,
        hit: Option<ViewId>,
        above: bool,
        by: f32,
        across: bool,
    ) -> bool {
        let kernel = self.host.kernel();
        let room = by.max(0.5);
        let mut at = kernel.node(id).and_then(|n| n.parent);
        let mut stuck = self.is_own_pinned(id);
        while let Some(aid) = at {
            let Some(node) = kernel.node(aid) else { break };
            if !stuck {
                let hit_moves =
                    hit.is_some_and(|h| self.is_inside(h, aid) && !self.is_pinned_under(h, aid));
                if !hit_moves {
                    if let Some(bounds) = self.scroll_bounds_of(aid, &ctx.limits) {
                        let (sx, sy) = self.scroll_of(aid);
                        let (allows, now, min_v, max_v) = if across {
                            (
                                is_scroll_overflow(bounds.axes.0),
                                sx,
                                bounds.min.0,
                                bounds.max.0,
                            )
                        } else {
                            (
                                is_scroll_overflow(bounds.axes.1),
                                sy,
                                bounds.min.1,
                                bounds.max.1,
                            )
                        };
                        if allows
                            && (if above {
                                now > min_v + room
                            } else {
                                now < max_v - room
                            })
                        {
                            return true;
                        }
                    }
                }
            }
            stuck |= self.is_own_pinned(aid);
            at = node.parent;
        }
        if !stuck && !across && hit.is_none() {
            let py = self.page.1;
            let pmy = ctx.page_max_scroll.1;
            if above && py > room || !above && py < pmy - room {
                return true;
            }
        }
        false
    }

    fn slides_horizontally(&self, ctx: &CheckCtx, id: ViewId, mx: f32) -> bool {
        let kernel = self.host.kernel();
        let mut lo = mx;
        let mut hi = mx;
        let mut clipped = false;
        let mut at = kernel.node(id).and_then(|n| n.parent);
        while let Some(aid) = at {
            let Some(node) = kernel.node(aid) else { break };
            let (ox, _) = effective_overflow(&node);
            if let Some(&idx) = ctx.box_index.get(&aid) {
                let box_r = ctx.boxes[idx].rect;
                if is_scroll_overflow(ox) && !self.is_pinned_under(id, aid) {
                    if let Some(bounds) = self.scroll_bounds_of(aid, &ctx.limits) {
                        let sx = self.scroll_of(aid).0;
                        let right_room = (bounds.max.0 - sx).max(0.0);
                        let left_room = (sx - bounds.min.0).max(0.0);
                        if left_room + right_room > 1.0 {
                            lo -= right_room;
                            hi += left_room;
                        }
                    }
                }
                if clips_axis(ox) {
                    if box_r.2 <= 1.0 {
                        return false;
                    }
                    if mx >= box_r.0 + box_r.2 {
                        clipped = true;
                        if lo >= box_r.0 + box_r.2 - 0.5 {
                            return false;
                        }
                    } else if mx < box_r.0 {
                        clipped = true;
                        if hi <= box_r.0 + 0.5 {
                            return false;
                        }
                    }
                    lo = lo.max(box_r.0);
                    hi = hi.min(box_r.0 + box_r.2);
                    if clipped && lo >= hi - 0.5 || !clipped && lo > hi {
                        return false;
                    }
                }
            }
            at = node.parent;
        }
        clipped
    }

    pub(super) fn hit_slop_box(&self, id: ViewId, b: Rect4) -> Rect4 {
        let kernel = self.host.kernel();
        let Some(node) = kernel.node(id) else {
            return b;
        };
        let mut r = b;
        if node.style.may_have_hit_slop() {
            let [t, right, bottom, l] = node.style.hit_slop(&kernel.env_of(id));
            r = (r.0 - l, r.1 - t, r.2 + l + right, r.3 + t + bottom);
        }
        if crate::paint::look::material() && crate::paint::material::answers_touch(&node) {
            let tb = crate::paint::material::touch_box(b);
            let x0 = r.0.min(tb.0);
            let y0 = r.1.min(tb.1);
            let x1 = (r.0 + r.2).max(tb.0 + tb.2);
            let y1 = (r.1 + r.3).max(tb.1 + tb.3);
            r = (x0, y0, x1 - x0, y1 - y0);
        }
        r
    }

    pub(super) fn node_disabled(&self, id: ViewId) -> bool {
        let kernel = self.host.kernel();
        let mut at = Some(id);
        while let Some(cid) = at {
            let Some(node) = kernel.node(cid) else { break };
            if node.props.bool(PropId::Disabled) == Some(true) {
                return true;
            }
            at = node.parent;
        }
        false
    }

    pub(super) fn passes_touches(&self, id: ViewId) -> bool {
        let Some(node) = self.host.kernel().node(id) else {
            return false;
        };
        node.computed_row(StyleId::PointerEvents, |s| s.pointer_events)
            == exact_kernel::PointerEvents::None
    }

    pub(super) fn laid_over_as_announcement(&self, id: ViewId) -> bool {
        let kernel = self.host.kernel();
        let mut at = Some(id);
        let mut out = false;
        while let Some(cid) = at {
            let Some(node) = kernel.node(cid) else { break };
            out |= matches!(
                node.layout_position(),
                PositionType::Absolute | PositionType::Fixed
            );
            let live = matches!(
                node.props.str(PropId::AccessibilityLive),
                Some("polite" | "assertive")
            ) || matches!(
                node.props.str(PropId::AccessibilityRole),
                Some("status" | "alert")
            );
            if live {
                return out;
            }
            at = node.parent;
        }
        false
    }

    pub(super) fn is_own_pinned(&self, id: ViewId) -> bool {
        self.host.kernel().node(id).is_some_and(|n| {
            matches!(
                n.layout_position(),
                PositionType::Sticky | PositionType::Fixed
            )
        })
    }

    pub(super) fn is_pinned(&self, id: ViewId) -> bool {
        let kernel = self.host.kernel();
        let mut at = Some(id);
        while let Some(cid) = at {
            let Some(node) = kernel.node(cid) else { break };
            if matches!(
                node.layout_position(),
                PositionType::Sticky | PositionType::Fixed
            ) {
                return true;
            }
            at = node.parent;
        }
        false
    }

    pub(super) fn is_pinned_under(&self, id: ViewId, ancestor: ViewId) -> bool {
        let kernel = self.host.kernel();
        let mut at = Some(id);
        while let Some(cid) = at {
            if cid == ancestor {
                return false;
            }
            let Some(node) = kernel.node(cid) else { break };
            if matches!(
                node.layout_position(),
                PositionType::Sticky | PositionType::Fixed
            ) {
                return true;
            }
            at = node.parent;
        }
        false
    }
}
