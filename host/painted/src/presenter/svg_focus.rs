//! Focus, geometry, and visibility helpers for rendered SVG child elements
//! (LLP 1055.000 D17).

use super::*;
use crate::paint::find_svg_item as find_item;
use exact_kernel::svg::scene::{Item, Kind};
use exact_kernel::svg::transform as tf;
use std::collections::BTreeSet;

impl<D: DataSource> Presenter<D> {
    /// Owning root `svg` for a rendered SVG element; `None` for non-SVG nodes,
    /// non-rendering SVG tags (`defs`, `symbol`, `tspan`, `foreignObject`,
    /// filter primitives, …), or elements nested under a definition container.
    pub(super) fn svg_owner(&self, id: ViewId) -> Option<ViewId> {
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        if !node.node_type.is_svg_element() || !node.node_type.renders() {
            return None;
        }
        let mut at = node.parent;
        while let Some(pid) = at {
            let parent = kernel.node(pid)?;
            if parent.node_type == NodeType::Svg {
                return Some(pid);
            }
            if !parent.node_type.is_svg_element() || !parent.node_type.renders() {
                return None;
            }
            at = parent.parent;
        }
        None
    }

    /// Whether an SVG element cannot take focus because it is not rendered in
    /// its owning `svg`'s resolved scene.
    pub(super) fn svg_focus_refusal(&self, id: ViewId) -> Option<&'static str> {
        let Some(svg_id) = self.svg_owner(id) else {
            return Some("not rendered");
        };
        let kernel = self.host.kernel();
        let Some(svg) = kernel.node(svg_id) else {
            return Some("not rendered");
        };
        let content = exact_kernel::svg::scene::content_box(kernel, &svg);
        if content.2 <= 0.0 || content.3 <= 0.0 {
            return Some("not rendered");
        }
        let scene = self.hit_scene(&svg, content);
        if scene.view.is_none() || scene.over.is_some() || find_item(&scene.items, id).is_none() {
            return Some("not rendered");
        }
        None
    }

    /// Whether any descendant of `svg_id` can take focus or accessibility
    /// actions, used to skip scene resolution for purely decorative SVGs.
    pub(super) fn svg_has_interactive_descendant(&self, svg_id: ViewId) -> bool {
        let kernel = self.host.kernel();
        let Some(root) = kernel.node(svg_id) else {
            return false;
        };
        let mut stack: Vec<ViewId> = root.children().to_vec();
        while let Some(id) = stack.pop() {
            let Some(node) = kernel.node(id) else {
                continue;
            };
            if !node.node_type.is_svg_element() || !node.node_type.renders() {
                continue;
            }
            if self.svg_element_interactive(&node) {
                return true;
            }
            stack.extend(node.children());
        }
        false
    }

    /// Whether an SVG child element has an authored focus/press/tabindex hook.
    pub(super) fn svg_element_interactive(&self, node: &exact_kernel::NodeRef<'_>) -> bool {
        node.props.get(PropId::TabIndex).is_some()
            || self
                .host
                .runner()
                .handlers_of(node.id)
                .iter()
                .any(|k| matches!(k, EventKind::Press | EventKind::Focus | EventKind::Blur))
    }

    /// Add every rendered non-instance SVG element belonging to a shown `svg`
    /// box with interactive descendants into `shown`.
    pub(super) fn collect_shown_svg_elements(&self, shown: &mut BTreeSet<ViewId>) {
        let kernel = self.host.kernel();
        let svgs: Vec<ViewId> = shown
            .iter()
            .copied()
            .filter(|&id| {
                kernel
                    .node(id)
                    .is_some_and(|n| n.node_type == NodeType::Svg)
                    && self.svg_has_interactive_descendant(id)
            })
            .collect();
        for svg_id in svgs {
            let Some(svg) = kernel.node(svg_id) else {
                continue;
            };
            let content = exact_kernel::svg::scene::content_box(kernel, &svg);
            if content.2 <= 0.0 || content.3 <= 0.0 {
                continue;
            }
            let scene = self.hit_scene(&svg, content);
            if scene.view.is_some() && scene.over.is_none() {
                collect_rendered_ids(&scene.items, shown);
            }
        }
    }

    /// Bounding rectangle of a rendered SVG item in its `svg` content-box CSS
    /// pixel coordinates.
    pub(super) fn svg_item_bounds(&self, item: &Item) -> Option<Rect4> {
        match &item.kind {
            Kind::Shape(shape) => {
                let mut rect = shape.path.transformed(item.ctm).bounds()?;
                if shape.stroke.is_some() && shape.width > 0.0 {
                    let (hx, hy) = if shape.non_scaling {
                        let half = shape.width * 0.5;
                        (half, half)
                    } else {
                        let sx = item.ctm[0].hypot(item.ctm[1]);
                        let sy = item.ctm[2].hypot(item.ctm[3]);
                        (shape.width * 0.5 * sx, shape.width * 0.5 * sy)
                    };
                    rect = (
                        rect.0 - hx,
                        rect.1 - hy,
                        rect.2 + 2.0 * hx,
                        rect.3 + 2.0 * hy,
                    );
                }
                if rect.2 == 0.0 && rect.3 > 0.0 {
                    rect = (rect.0 - 0.5, rect.1, 1.0, rect.3);
                } else if rect.3 == 0.0 && rect.2 > 0.0 {
                    rect = (rect.0, rect.1 - 0.5, rect.2, 1.0);
                }
                Some(rect)
            }
            Kind::Text(text) => {
                let local = crate::paint::svg_text_cell_bounds(&self.text, text)
                    .or_else(|| (!text.chunks.is_empty()).then(|| text.reach()))?;
                Some(map_rect(item.ctm, local))
            }
            Kind::Group(children) => {
                let mut acc: Option<Rect4> = None;
                for child in children {
                    if let Some(r) = self.svg_item_bounds(child) {
                        acc = Some(match acc {
                            None => r,
                            Some(a) => union_rect(a, r),
                        });
                    }
                }
                acc
            }
            Kind::Viewport {
                rect,
                clip,
                children,
                ..
            } => {
                if *clip && rect.2 > 0.0 && rect.3 > 0.0 {
                    Some(map_rect(item.ctm, *rect))
                } else {
                    let mut acc: Option<Rect4> =
                        (rect.2 > 0.0 && rect.3 > 0.0).then(|| map_rect(item.ctm, *rect));
                    for child in children {
                        if let Some(r) = self.svg_item_bounds(child) {
                            acc = Some(match acc {
                                None => r,
                                Some(a) => union_rect(a, r),
                            });
                        }
                    }
                    acc
                }
            }
        }
    }

    /// Viewport-space `PaintedBox` for a resolved SVG item inside `svg_box`.
    pub(super) fn svg_box_from_item(
        &self,
        item: &Item,
        svg_box: &PaintedBox,
        content: Rect4,
    ) -> Option<PaintedBox> {
        let r = self.svg_item_bounds(item)?;
        let base = svg_box.scroll_rect();
        let local = (base.0 + content.0 + r.0, base.1 + content.1 + r.1, r.2, r.3);
        let mut painted = svg_box.clone();
        painted.id = item.id;
        painted.with_scroll_rect(local)
    }

    /// Viewport-space `PaintedBox` for rendered SVG child element `id`.
    pub(super) fn svg_box(&self, id: ViewId) -> Option<PaintedBox> {
        self.svg_box_in(id, false)
    }

    /// Viewport-space `PaintedBox` for rendered SVG child element `id`,
    /// optionally reading boxes from an unacknowledged probe frame.
    pub(super) fn svg_box_in(&self, id: ViewId, allow_unacknowledged: bool) -> Option<PaintedBox> {
        let svg_id = self.svg_owner(id)?;
        let kernel = self.host.kernel();
        let svg = kernel.node(svg_id)?;
        let svg_box = self.boxes.iter().find(|b| {
            b.id == svg_id && (allow_unacknowledged || self.display.allows(kernel, svg_id))
        })?;
        let content = exact_kernel::svg::scene::content_box(kernel, &svg);
        if content.2 <= 0.0 || content.3 <= 0.0 {
            return None;
        }
        let scene = self.hit_scene(&svg, content);
        if scene.view.is_none() || scene.over.is_some() {
            return None;
        }
        let item = find_item(&scene.items, id)?;
        self.svg_box_from_item(item, svg_box, content)
    }
}

/// Collect every non-instance item's `ViewId` rendered in `items`.
fn collect_rendered_ids(items: &[Item], out: &mut BTreeSet<ViewId>) {
    for item in items {
        out.insert(item.id);
        if item.instance {
            continue;
        }
        match &item.kind {
            Kind::Group(children) | Kind::Viewport { children, .. } => {
                collect_rendered_ids(children, out);
            }
            Kind::Shape(_) | Kind::Text(_) => {}
        }
    }
}

/// Extract concatenated text content from an SVG item (`text` or a container
/// holding `text` elements) for its accessible label.
pub(super) fn svg_item_text(item: &Item) -> String {
    let mut out = String::new();
    collect_item_text(item, &mut out);
    out.trim().to_string()
}

fn collect_item_text(item: &Item, out: &mut String) {
    match &item.kind {
        Kind::Text(text) => {
            for chunk in &text.chunks {
                for run in &chunk.runs {
                    if !run.text.is_empty() {
                        if !out.is_empty()
                            && !out.ends_with(char::is_whitespace)
                            && !run.text.starts_with(char::is_whitespace)
                        {
                            out.push(' ');
                        }
                        out.push_str(&run.text);
                    }
                }
            }
        }
        Kind::Group(children) | Kind::Viewport { children, .. } => {
            for child in children {
                collect_item_text(child, out);
            }
        }
        Kind::Shape(_) => {}
    }
}

fn map_rect(ctm: tf::Affine, (x, y, w, h): Rect4) -> Rect4 {
    let pts = [
        tf::apply(ctm, (x, y)),
        tf::apply(ctm, (x + w, y)),
        tf::apply(ctm, (x + w, y + h)),
        tf::apply(ctm, (x, y + h)),
    ];
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    );
    for (px, py) in pts {
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
    }
    (
        min_x,
        min_y,
        (max_x - min_x).max(0.0),
        (max_y - min_y).max(0.0),
    )
}

fn union_rect(a: Rect4, b: Rect4) -> Rect4 {
    let x = a.0.min(b.0);
    let y = a.1.min(b.1);
    let r = (a.0 + a.2).max(b.0 + b.2);
    let bot = (a.1 + a.3).max(b.1 + b.3);
    (x, y, (r - x).max(0.0), (bot - y).max(0.0))
}
