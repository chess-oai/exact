//! Focus indicator painting for keyboard-focused SVG elements (LLP 1055.000 D17).
//!
//! Strokes the focused element's actual geometry (its transformed path, or a
//! container's constituent paths, or a text element's cell box) in content-box
//! CSS pixels with a contrast halo under the platform focus accent colour so
//! two shapes sharing one bounding box are visually distinct.

use super::{Ink, SvgPaint};
use crate::paint::{control, Painter, Rect4, Walk};
use exact_kernel::svg::scene::{self, Item, Kind};
use exact_kernel::svg::{transform as tf, Path, Seg};
use exact_kernel::ViewId;
use tiny_skia::Transform;

impl Painter {
    /// Focused SVG child element and its platform focus colour, when a visible
    /// focus ring should be drawn.
    pub(in crate::paint) fn svg_focus_target(
        &self,
        walk: &Walk<'_, '_>,
    ) -> Option<(ViewId, [u8; 4])> {
        let id = walk.scene.focus?;
        if self.ringless == Some(id) {
            return None;
        }
        let node = walk.scene.kernel.node(id)?;
        if !node.node_type.is_svg_element() || control::ringless(&node) {
            return None;
        }
        Some((id, control::ring(&node, self.dark)))
    }

    /// Paint the focus ring for `target` inside `scene` in `origin` (the
    /// `svg`'s content box) coordinates.
    pub(super) fn paint_svg_focus(
        &mut self,
        scene: &scene::Scene,
        (target, accent): (ViewId, [u8; 4]),
        origin: Transform,
    ) {
        let Some(item) = find_item(&scene.items, target) else {
            return;
        };
        let mut paths = Vec::new();
        self.collect_focus_paths(item, &mut paths);
        if paths.is_empty() {
            return;
        }
        let halo = if self.dark {
            [0, 0, 0, 220]
        } else {
            [255, 255, 255, 220]
        };
        for (color, width) in [(halo, 4.0), (accent, 2.0)] {
            for path in &paths {
                let paint = SvgPaint {
                    path,
                    fill: None,
                    even_odd: false,
                    stroke: Some(Ink::Solid(color)),
                    order: [0, 1, 2],
                    width,
                    cap: 1,
                    join: 1,
                    miter: 4.0,
                    dash: Vec::new(),
                    phase: 0.0,
                };
                self.backend.svg_path(&paint, origin);
            }
        }
    }

    fn collect_focus_paths(&self, item: &Item, out: &mut Vec<Path>) {
        match &item.kind {
            Kind::Shape(shape) => {
                let mapped = shape.path.transformed(item.ctm);
                if !mapped.0.is_empty() {
                    out.push(mapped);
                }
            }
            Kind::Text(text) => {
                if let Some(local) = super::svg_text_cell_bounds(&self.text, text)
                    .or_else(|| (!text.chunks.is_empty()).then(|| text.reach()))
                {
                    out.push(mapped_rect_path(item.ctm, local, 2.0));
                }
            }
            Kind::Group(children) => {
                for child in children {
                    self.collect_focus_paths(child, out);
                }
            }
            Kind::Viewport {
                rect,
                clip,
                children,
                ..
            } => {
                if item.instance || !*clip || rect.2 <= 0.0 || rect.3 <= 0.0 {
                    for child in children {
                        self.collect_focus_paths(child, out);
                    }
                } else {
                    out.push(mapped_rect_path(item.ctm, *rect, 0.0));
                }
            }
        }
    }
}

/// Find the non-instance item rendered for `target`. A `<use>` matches at its
/// own `instance` node; its shadow descendants are never standalone targets.
pub(crate) fn find_item(items: &[Item], target: ViewId) -> Option<&Item> {
    for item in items {
        if item.id == target {
            return Some(item);
        }
        if item.instance {
            continue;
        }
        let children = match &item.kind {
            Kind::Group(c) | Kind::Viewport { children: c, .. } => c.as_slice(),
            Kind::Shape(_) | Kind::Text(_) => continue,
        };
        if let Some(found) = find_item(children, target) {
            return Some(found);
        }
    }
    None
}

/// Transform `rect`'s four corners through `ctm` into a closed path in
/// content-box space, expanding the mapped quad outward by `pad` CSS pixels.
fn mapped_rect_path(ctm: tf::Affine, (x, y, w, h): Rect4, pad: f32) -> Path {
    let corners = [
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
    for (px, py) in corners {
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
    }
    if pad > 0.0 {
        let (x0, y0, x1, y1) = (min_x - pad, min_y - pad, max_x + pad, max_y + pad);
        Path(vec![
            Seg::Move(x0, y0),
            Seg::Line(x1, y0),
            Seg::Line(x1, y1),
            Seg::Line(x0, y1),
            Seg::Close,
        ])
    } else {
        Path(vec![
            Seg::Move(corners[0].0, corners[0].1),
            Seg::Line(corners[1].0, corners[1].1),
            Seg::Line(corners[2].0, corners[2].1),
            Seg::Line(corners[3].0, corners[3].1),
            Seg::Close,
        ])
    }
}
