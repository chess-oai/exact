//! Read-only geometry walk over settled kernel layout boxes (LLP 1145 D6).
//!
//! Finds visible pictures before the frame is painted, after route visibility
//! and scroll offsets have settled. Applies route hiding, `display: none`,
//! closed dialogs, split panes, stage routes/sheets, alerts, sticky offsets,
//! `position: fixed` containing blocks, 2D/3D transforms, `clip-path`,
//! overflow clips, scroll offsets, zoom, and scrollport bars — without shaping
//! text, touching any row cache, or mutating any presenter/painter state.

use super::stage::Item;
use super::{
    bbox, effective_overflow, field, fixed, grid, intersect, space, PaintOffset, Painter,
    Presented, Rect4, Shape,
};
use crate::image::order::score_rect;
use exact_kernel::clip::ClipPath;
use exact_kernel::{
    BackfaceVisibility, Display, Kernel, NodeKey, NodeRef, NodeType, Overflow, PositionType,
    PropId, ViewId,
};
use std::collections::BTreeMap;
use tiny_skia::Transform;

/// Read-only inputs for [`walk`], detached from `Images` so the presenter can
/// walk settled geometry and then update `Images` without borrow conflicts.
pub(crate) struct RevealScene<'a> {
    pub kernel: &'a Kernel,
    pub hidden: &'a dyn Fn(ViewId) -> bool,
    pub roots: &'a [ViewId],
    pub presented: &'a dyn Fn(ViewId) -> Presented,
    pub clips: &'a dyn Fn(ViewId) -> Option<ClipPath>,
    pub scroll: &'a BTreeMap<ViewId, (f32, f32)>,
    pub page: (f32, f32),
    pub viewport: (f32, f32),
}

/// One picture node visited by the read-only geometry walk.
#[derive(Debug, Clone, Copy)]
pub(crate) struct VisiblePicture {
    pub id: ViewId,
    pub rect: Rect4,
    pub clip: Option<Rect4>,
    pub on_screen: bool,
    pub rank: u32,
    pub zoom: f32,
    /// Axis-aligned and unscaled by the transforms above it: its box is
    /// where the picture's pixels are drawn.
    pub on_pixel_grid: bool,
}

/// Output of the read-only geometry walk.
#[derive(Debug, Default)]
pub(crate) struct RevealWalk {
    pub pictures: Vec<VisiblePicture>,
}

struct State<'a, 'b> {
    painter: &'b Painter,
    scene: &'b RevealScene<'a>,
    alerts: Vec<NodeKey>,
    dialog: Option<ViewId>,
    flatten: Option<ViewId>,
    grid_suspended: bool,
    scroll_grids: Vec<(ViewId, Option<f32>)>,
    fixed: fixed::FixedWalk,
    pictures: Vec<VisiblePicture>,
}

/// Walk the settled kernel tree read-only and return all non-symbol picture
/// nodes with their viewport geometry, clip and visibility.
pub(crate) fn walk(painter: &Painter, scene: &RevealScene<'_>) -> RevealWalk {
    if !scene.kernel.has_type(NodeType::Image) && !scene.kernel.has_type(NodeType::Video) {
        return RevealWalk::default();
    }
    let grid = painter.pixel_grid.then_some(painter.scale);
    let mut state = State {
        painter,
        scene,
        alerts: painter.alerts.iter().map(|a| a.key).collect(),
        dialog: None,
        flatten: None,
        grid_suspended: false,
        scroll_grids: grid::page_scroll_grid(grid),
        fixed: Default::default(),
        pictures: Vec::new(),
    };
    state.fixed.push_viewport();
    let page = grid::scroll_offset(scene.page, state.grid());
    let last = painter.stage_after(scene.roots);
    for &root in scene.roots {
        state.walk_node(root, Transform::identity(), page, None, 1.0);
        state.walk_stage(root, Some(root) == last, 1.0);
    }
    state.flush_fixed(1.0);
    state.walk_stage_items(&painter.stage.sheets, 1.0);
    state.walk_alerts();
    RevealWalk {
        pictures: state.pictures,
    }
}

impl State<'_, '_> {
    fn grid(&self) -> Option<f32> {
        (self.painter.pixel_grid && !self.grid_suspended).then_some(self.painter.scale)
    }

    fn without_grid(&mut self, suspend: bool, f: impl FnOnce(&mut Self)) {
        let prev = self.grid_suspended;
        self.grid_suspended |= suspend;
        f(self);
        self.grid_suspended = prev;
    }

    fn node_rect(&self, node: &NodeRef<'_>, offset: PaintOffset, shown: &Presented) -> Rect4 {
        if grid::leaves_grid(node, shown) {
            grid::paint_rect(node.frame, offset)
        } else {
            grid::rect_on_grid(node.frame, offset, self.grid())
        }
    }

    fn drawn_rect(&self, node: &NodeRef<'_>, offset: PaintOffset) -> Rect4 {
        grid::rect_on_grid(node.frame, offset, self.grid())
    }

    fn sticky(&self, id: ViewId, offset: PaintOffset) -> PaintOffset {
        let kernel = self.scene.kernel;
        let Some(node) = kernel
            .node(id)
            .filter(|n| n.layout_position() == PositionType::Sticky)
        else {
            return offset;
        };
        let Some((c, scroller)) = kernel
            .sticky_constraint(node.key)
            .and_then(|c| Some((c, kernel.node(c.scroller)?)))
        else {
            return offset;
        };
        let scroll_grid = space::scroll_grid(&scroller, &self.scroll_grids).flatten();
        let scroll = if effective_overflow(&scroller) != (Overflow::Visible, Overflow::Visible) {
            self.scene
                .scroll
                .get(&scroller.id)
                .copied()
                .unwrap_or((0.0, 0.0))
        } else if scroller.parent.is_none() {
            self.scene.page
        } else {
            (0.0, 0.0)
        };
        let (sx, sy) = grid::scroll_offset(scroll, scroll_grid);
        let grid = self
            .grid()
            .filter(|_| !grid::leaves_grid(&node, &(self.scene.presented)(node.id)));
        let (dx, dy) = grid::sticky_shift(c, &scroller, (sx as f32, sy as f32), grid);
        let (dx, dy) = match grid {
            Some(s) => (
                grid::device_pixel(dx, s) / f64::from(s),
                grid::device_pixel(dy, s) / f64::from(s),
            ),
            None => (f64::from(dx), f64::from(dy)),
        };
        (offset.0 - dx, offset.1 - dy)
    }

    fn walk_node(
        &mut self,
        id: ViewId,
        ts: Transform,
        offset: PaintOffset,
        clip: Option<Rect4>,
        zoom: f32,
    ) {
        if self.painter.has_separate_pass(id) {
            return;
        }
        if let Some(s) = self.painter.split.as_ref() {
            if s.chevrons.contains(&id) {
                return;
            }
            if id == s.root || s.routes.contains(&id) {
                if (self.scene.hidden)(id) {
                    return;
                }
                let pane = s.pane();
                let pane = (
                    (f64::from(pane.0) - offset.0) as f32,
                    (f64::from(pane.1) - offset.1) as f32,
                    pane.2,
                    pane.3,
                );
                if id == s.root {
                    let list = (
                        (f64::from(s.rect.0) - offset.0) as f32,
                        (f64::from(s.rect.1) - offset.1) as f32,
                        s.list_width,
                        s.rect.3,
                    );
                    let list_clip =
                        Some(clip.map_or(bbox(ts, list), |c| intersect(c, bbox(ts, list))));
                    let at = (-f64::from(list.0), -f64::from(list.1));
                    self.walk_node_at(id, ts, at, list_clip, zoom);
                    if let Some(placeholder) = s.placeholder {
                        let pane_clip =
                            Some(clip.map_or(bbox(ts, pane), |c| intersect(c, bbox(ts, pane))));
                        self.walk_node_at(
                            placeholder,
                            ts,
                            (-f64::from(pane.0), -f64::from(pane.1)),
                            pane_clip,
                            zoom,
                        );
                    }
                    return;
                } else {
                    let pane_clip =
                        Some(clip.map_or(bbox(ts, pane), |c| intersect(c, bbox(ts, pane))));
                    self.walk_node_at(
                        id,
                        ts,
                        (-f64::from(pane.0), -f64::from(pane.1)),
                        pane_clip,
                        zoom,
                    );
                    return;
                }
            }
        }
        self.walk_node_at(id, ts, offset, clip, zoom);
    }

    fn walk_node_at(
        &mut self,
        id: ViewId,
        ts: Transform,
        offset: PaintOffset,
        clip: Option<Rect4>,
        zoom: f32,
    ) {
        self.without_grid(grid::changes_axes(ts), |this| {
            let offset = if this.flatten == Some(id) {
                offset
            } else {
                this.sticky(id, offset)
            };
            this.walk_content(id, ts, offset, clip, zoom);
        });
    }

    fn walk_content(
        &mut self,
        id: ViewId,
        ts: Transform,
        offset: PaintOffset,
        clip_rect: Option<Rect4>,
        zoom: f32,
    ) {
        let Some(node) = self.scene.kernel.node(id) else {
            return;
        };
        if node.node_type.is_svg_element() || node.is_inline_run() {
            return;
        }
        if self.alerts.contains(&node.key) && self.dialog != Some(node.id) {
            return;
        }
        let hidden = (self.scene.hidden)(node.id)
            || node.style.display == Display::None
            || (node.props.str(PropId::SemanticTag) == Some("dialog")
                && self.dialog != Some(node.id));
        if hidden {
            return;
        }
        if node.layout_position() == PositionType::Fixed {
            if let Some(cb) = node.fixed_containing_block() {
                if self.fixed_enter(id, cb, zoom) {
                    return;
                }
            }
        }
        let p = (self.scene.presented)(id);
        // Transparent subtree paints nothing.
        if p.opacity <= 0.0 {
            return;
        }
        let flat = self.flatten == Some(id);
        // 3D spatial island: project its bounding box through the plane homography.
        if !flat && (p.rotate_axis.is_3d() || node.style.translate_z != 0.0) {
            let (x, y, w, h) = grid::paint_rect(node.frame, offset);
            if w <= 0.0 || h <= 0.0 || p.is_singular() {
                return;
            }
            let parent = self.painter.split_parent(self.scene.kernel, &node);
            let m = space::spatial_matrix(parent, &node, &p, (x, y, w, h), offset);
            if node.style.backface_visibility == BackfaceVisibility::Hidden
                && space::is_backface(ts, &m)
            {
                return;
            }
            let own = crate::placement::compose(space::plane(&m), ts, 0.0, 0.0);
            let prev = self.flatten.replace(id);
            let start = self.pictures.len();
            self.without_grid(true, |this| {
                this.walk_content(id, Transform::identity(), offset, None, zoom);
            });
            self.flatten = prev;
            for pic in &mut self.pictures[start..] {
                pic.rect = project_rect(&own, pic.rect);
                pic.clip = match (pic.clip, clip_rect) {
                    (Some(a), Some(b)) => Some(intersect(project_rect(&own, a), b)),
                    (Some(a), None) => Some(project_rect(&own, a)),
                    (None, b) => b,
                };
                let (on_screen, rank) =
                    score_rect(pic.rect, pic.clip, self.scene.viewport, (0.0, 0.0));
                pic.on_screen = on_screen;
                pic.rank = rank;
                pic.on_pixel_grid = false;
            }
            return;
        }

        let transformed = grid::leaves_grid(&node, &p);
        let rect = self.node_rect(&node, offset, &p);
        let surface = p.surface(rect);
        let ts = if p.moves() && !flat {
            ts.pre_concat(p.node_transform(&node, rect))
        } else {
            ts
        };
        if !flat && (p.is_singular() || space::is_singular_affine(ts)) {
            return;
        }

        // CSS clip-path: a clip that draws no area hides the whole box.
        let (_, _, sw, sh) = surface;
        let css = match (self.scene.clips)(node.id) {
            Some(moving) => std::borrow::Cow::Owned(moving.resolved(sw, sh).into_owned()),
            None => node.style.rare.clip_path.resolved(sw, sh),
        };
        if css.draws_nothing() {
            return;
        }

        if matches!(node.node_type, NodeType::Image | NodeType::Video)
            && super::visibility::paints_with(self.scene.kernel, self.scene.presented, id, None)
        {
            self.record_if_picture(&node, rect, ts, clip_rect, zoom);
        }

        let pushed_block =
            self.fixed
                .push_block(self.scene.kernel, &node, ts, offset, clip_rect, None, None);
        self.without_grid(transformed, |this| {
            let (ox, oy) = effective_overflow(&node);
            let widths = node.style.border_widths();
            let outer_rect =
                grid::outward(p.reached(p.surface(rect)), p.reach, ts, this.painter.scale);
            let port = Shape::rect(p.port_reached(outer_rect));
            let clip = field::overflow_clip(&port, widths, (ox, oy));
            let clips = clip.is_some();
            let child_rect = match &clip {
                Some(c) => {
                    let own = bbox(ts, c.rect);
                    Some(clip_rect.map_or(own, |prev| intersect(prev, own)))
                }
                None => clip_rect,
            };
            let scrolls = !matches!(ox, Overflow::Visible | Overflow::Clip)
                || !matches!(oy, Overflow::Visible | Overflow::Clip);
            let child_offset = if scrolls {
                let g = this.grid();
                this.scroll_grids.push((node.id, g));
                let sc = this.scene.scroll.get(&node.id).copied().unwrap_or_default();
                let (sx, sy) = grid::scroll_offset(sc, g);
                (offset.0 + sx, offset.1 + sy)
            } else {
                offset
            };
            let pushed_cb =
                this.fixed
                    .enter_children(&node, clips, ts, child_offset, child_rect, None, None);

            let native_btn = node.node_type == NodeType::Control
                && node.props.str(PropId::Type) == Some("button");
            let bars = this.scene.kernel.scrollport_bars(node.id);
            if !native_btn {
                let child_ts =
                    this.painter
                        .zoom_children(this.scene.kernel, &node, ts, child_offset);
                let child_zoom = this.painter.zoom_of(&node).map_or(zoom, |z| zoom * z);
                let children = node.children();
                let last = this.painter.stage_after(&children);
                for &child in &children {
                    if bars.contains(&child) {
                        continue;
                    }
                    this.walk_node(child, child_ts, child_offset, child_rect, child_zoom);
                    this.walk_stage(child, Some(child) == last, child_zoom);
                }
            }
            if !bars.is_empty() {
                let sc = this.scene.scroll.get(&node.id).copied().unwrap_or_default();
                let (sx, sy) = grid::scroll_offset(sc, this.grid());
                let bar_offset = (child_offset.0 - sx, child_offset.1 - sy);
                let (bx, by, bw, bh) = this.drawn_rect(&node, bar_offset);
                let (l, t, r, b) = this
                    .scene
                    .kernel
                    .resolved_border(node.key)
                    .unwrap_or_default();
                let port = (bx + l, by + t, (bw - l - r).max(0.0), (bh - t - b).max(0.0));
                let own = bbox(ts, port);
                let bar_clip = Some(child_rect.map_or(own, |c| intersect(c, own)));
                for &bar in &bars {
                    this.walk_node(bar, ts, bar_offset, bar_clip, zoom);
                }
            }
            if pushed_cb {
                this.flush_fixed(zoom);
            }
            if clips {
                this.fixed.pop_clip();
            }
            if scrolls {
                this.scroll_grids.pop();
            }
        });
        if pushed_block {
            self.flush_fixed(zoom);
        }
    }

    fn fixed_enter(
        &mut self,
        id: ViewId,
        cb: exact_kernel::FixedContainingBlock,
        zoom: f32,
    ) -> bool {
        if self.fixed.is_painting(id) {
            return false;
        }
        match self.fixed.enter(id, cb, false, None, 0, false) {
            fixed::FixedTarget::Missing => false,
            fixed::FixedTarget::InPlace(ts, offset, clip, _, _) => {
                let prev = self.fixed.replace_painting(Some(id));
                self.walk_content(id, ts, offset, clip, zoom);
                self.fixed.replace_painting(prev);
                true
            }
            fixed::FixedTarget::Deferred => true,
        }
    }

    fn flush_fixed(&mut self, zoom: f32) {
        let Some(frame) = self.fixed.pop() else {
            return;
        };
        for item in frame.deferred {
            let prev = self.fixed.replace_painting(Some(item.id));
            self.walk_content(item.id, frame.ts, frame.offset, frame.clip, zoom);
            self.fixed.replace_painting(prev);
        }
    }

    fn walk_stage(&mut self, after: ViewId, include_items: bool, zoom: f32) {
        if let Some(at) = self
            .painter
            .stage
            .beneath
            .iter()
            .position(|(a, _)| *a == after)
        {
            self.walk_stage_items(&self.painter.stage.beneath[at].1, zoom);
        }
        if include_items && !self.painter.stage.items.is_empty() {
            self.walk_stage_items(&self.painter.stage.items, zoom);
        }
    }

    fn walk_stage_items(&mut self, items: &[Item], zoom: f32) {
        let mut clips: Vec<Option<Rect4>> = vec![None];
        let mut hidden_depth = 0usize;
        for item in items {
            match item {
                Item::Clip(shape, ts) => {
                    let own = bbox(*ts, shape.rect);
                    let top = clips.last().copied().flatten();
                    clips.push(Some(top.map_or(own, |c| intersect(c, own))));
                }
                Item::PopClip => {
                    if clips.len() > 1 {
                        clips.pop();
                    }
                }
                Item::Opacity(a) => {
                    if *a <= 0.0 || hidden_depth > 0 {
                        hidden_depth += 1;
                    }
                }
                Item::PopOpacity => {
                    hidden_depth = hidden_depth.saturating_sub(1);
                }
                Item::Route { id, place, .. } if hidden_depth == 0 => {
                    let Some(node) = self.scene.kernel.node(*id) else {
                        continue;
                    };
                    let f = node.frame;
                    let ts = place.at((f.x, f.y));
                    let offset = (f64::from(f.x), f64::from(f.y));
                    let clip = clips.last().copied().flatten();
                    self.walk_node_at(*id, ts, offset, clip, zoom);
                }
                _ => {}
            }
        }
    }

    fn walk_alerts(&mut self) {
        let vp = (0.0, 0.0, self.scene.viewport.0, self.scene.viewport.1);
        for alert in &self.painter.alerts {
            let Some(node) = self.scene.kernel.node_by_key(alert.key) else {
                continue;
            };
            self.dialog = Some(node.id);
            self.walk_node(
                node.id,
                Transform::identity(),
                (f64::from(alert.offset.0), f64::from(alert.offset.1)),
                Some(vp),
                1.0,
            );
            self.dialog = None;
        }
    }

    fn record_if_picture(
        &mut self,
        node: &NodeRef<'_>,
        rect: Rect4,
        ts: Transform,
        clip: Option<Rect4>,
        zoom: f32,
    ) {
        let is_picture = match node.node_type {
            NodeType::Image => !node
                .props
                .str(PropId::ImageSource)
                .is_some_and(crate::image::is_symbol),
            NodeType::Video => {
                node.props.str(PropId::Poster).is_some() && !self.painter.poster_hidden(node)
            }
            _ => false,
        };
        if !is_picture {
            return;
        }
        let world_rect = bbox(ts, rect);
        let (on_screen, rank) = score_rect(world_rect, clip, self.scene.viewport, (0.0, 0.0));
        self.pictures.push(VisiblePicture {
            id: node.id,
            rect: world_rect,
            clip,
            on_screen,
            rank,
            zoom,
            on_pixel_grid: !grid::changes_axes(ts),
        });
    }
}

fn project_rect(m: &[f32; 9], (x, y, w, h): Rect4) -> Rect4 {
    let corners = [(x, y), (x + w, y), (x, y + h), (x + w, y + h)];
    let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
    let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (cx, cy) in corners {
        let pw = m[6] * cx + m[7] * cy + m[8];
        if pw.abs() < 1e-6 {
            continue;
        }
        let px = (m[0] * cx + m[1] * cy + m[2]) / pw;
        let py = (m[3] * cx + m[4] * cy + m[5]) / pw;
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
    }
    if !min_x.is_finite() || !min_y.is_finite() {
        return (0.0, 0.0, 0.0, 0.0);
    }
    (
        min_x,
        min_y,
        (max_x - min_x).max(0.0),
        (max_y - min_y).max(0.0),
    )
}
