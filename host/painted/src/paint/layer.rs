//! Layers a reader animates (`crate::host::lower`): the node painted at its
//! underlying values into a layer the backend keeps apart, so the reader
//! moves and fades it every frame without the row being recorded again.

use super::{
    border, gradient, shape, Backend, FrameTarget, PaintedBox, Painter, Presented, Rect4, RunPaint,
    Shape,
};
use crate::host::lower::{
    LOWER_COLOR, LOWER_DASH, LOWER_DRAG_TRANSFORM, LOWER_MOVE, LOWER_OPACITY, LOWER_R,
    LOWER_TRANSFORM,
};
use crate::image::Bitmap;
use crate::text::{Paragraph, TextEngine};
use exact_kernel::motion::motion_node;
use exact_kernel::ViewId;
use std::rc::Rc;
use std::sync::Arc;
use tiny_skia::{Pixmap, Transform};

/// One enclosing reader-played `LOWER_TRANSFORM` layer for hit-time sampling.
#[derive(Debug, Clone)]
pub(super) struct PlayedLayer {
    pub(super) pre: Transform,
    pub(super) id: ViewId,
    pub(super) basis: Rect4,
    pub(super) origin: (f32, f32),
}

/// An overflow or `clip-path` clip captured inside one or more reader-played layers.
#[derive(Debug, Clone)]
pub(super) struct PlayedClip {
    pub(super) depth: usize,
    pub(super) tail: Transform,
    pub(super) path: Rc<exact_kernel::svg::Path>,
    pub(super) even_odd: bool,
}

/// Hit-time transform chain for a box inside reader-played `LOWER_TRANSFORM` layers.
#[derive(Debug, Clone)]
pub(super) struct PlayedHit {
    pub(super) layers: Vec<PlayedLayer>,
    pub(super) tail: Transform,
    pub(super) local: Rect4,
    pub(super) inner_clips: Vec<PlayedClip>,
}

impl PlayedHit {
    /// Sample enclosing reader-played transforms at hit time, compose each layer's
    /// static `transform` list in CSS order, and map any inner clips with it.
    /// Reports whether any sampled transform along the chain is singular.
    pub(super) fn resolve_with_singularity(
        &self,
        hit_presented: impl Fn(ViewId) -> Presented,
    ) -> (Transform, Rect4, Vec<shape::HitClip>, bool) {
        let mut m = Transform::identity();
        let mut prefix = Vec::with_capacity(self.layers.len());
        let mut singular = false;
        for layer in &self.layers {
            m = m.pre_concat(layer.pre);
            let mut p = hit_presented(layer.id);
            p.press_translate = [0.; 4];
            singular |= p.is_singular();
            m = m.pre_concat(p.transform(layer.basis, layer.origin));
            prefix.push(m);
        }
        let final_ts = m.pre_concat(self.tail);
        singular |= super::space::is_singular_affine(final_ts);
        let clips = if singular {
            Vec::new()
        } else {
            self.inner_clips
                .iter()
                .map(|c| {
                    let ts = prefix[c.depth - 1].pre_concat(c.tail);
                    shape::HitClip::from_affine(c.path.clone(), c.even_odd, ts)
                })
                .collect()
        };
        (final_ts, self.local, clips, singular)
    }

    /// Sample enclosing reader-played transforms at hit time, compose each layer's
    /// static `transform` list in CSS order, and map any inner clips with it.
    /// Returns `None` when any sampled transform along the chain is singular.
    pub(super) fn resolve(
        &self,
        hit_presented: impl Fn(ViewId) -> Presented,
    ) -> Option<(Transform, Rect4, Vec<shape::HitClip>)> {
        let (ts, local, clips, singular) = self.resolve_with_singularity(hit_presented);
        (!singular).then_some((ts, local, clips))
    }

    pub(super) fn translate(&mut self, dx: f32, dy: f32) {
        if let Some(first) = self.layers.first_mut() {
            first.pre = Transform::from_translate(dx, dy).pre_concat(first.pre);
        }
    }
}

/// Active reader-played transform layer stack carried on [`super::Walk`].
#[derive(Default)]
pub(super) struct PlayedWalk {
    layers: Vec<PlayedLayer>,
    pub(super) tail: Transform,
}

impl PlayedWalk {
    pub(super) fn active(&self) -> bool {
        !self.layers.is_empty()
    }

    pub(super) fn save(&self) -> (usize, Transform) {
        (self.layers.len(), self.tail)
    }

    pub(super) fn restore(&mut self, (len, tail): (usize, Transform)) {
        self.layers.truncate(len);
        self.tail = tail;
    }

    pub(super) fn push_layer(
        &mut self,
        hit_parent: Transform,
        id: ViewId,
        basis: Rect4,
        origin: (f32, f32),
    ) {
        let pre = if self.layers.is_empty() {
            hit_parent
        } else {
            self.tail
        };
        self.layers.push(PlayedLayer {
            pre,
            id,
            basis,
            origin,
        });
        self.tail = Transform::identity();
    }

    pub(super) fn concat_static(&mut self, own: Transform) {
        if !self.layers.is_empty() {
            self.tail = self.tail.pre_concat(own);
        }
    }

    pub(super) fn snapshot(&self, local: Rect4) -> Option<PlayedHit> {
        (!self.layers.is_empty()).then(|| PlayedHit {
            layers: self.layers.clone(),
            tail: self.tail,
            local,
            inner_clips: Vec::new(),
        })
    }

    pub(super) fn push_clip(
        &self,
        boxes: &mut [PaintedBox],
        path: exact_kernel::svg::Path,
        even_odd: bool,
        translate: (f32, f32),
    ) {
        if self.layers.is_empty() || boxes.is_empty() {
            return;
        }
        let path = Rc::new(path);
        let tail = self.tail.pre_translate(translate.0, translate.1);
        let depth = self.layers.len();
        for b in boxes {
            if let Some(played) = b.hit.as_deref_mut().and_then(|h| h.played.as_mut()) {
                played.inner_clips.push(PlayedClip {
                    depth,
                    tail,
                    path: Rc::clone(&path),
                    even_odd,
                });
            }
        }
    }

    pub(super) fn clip_css(
        &self,
        boxes: &mut [PaintedBox],
        css: &exact_kernel::clip::ClipPath,
        clip_ts: Transform,
        hit_ts: Transform,
        offset: (f32, f32),
    ) {
        if !self.layers.is_empty() {
            if css.has_path() {
                let eo = css.rule() == exact_kernel::FillRule::Evenodd;
                self.push_clip(boxes, css.path(), eo, offset);
            }
        } else {
            shape::clip_hits(
                boxes,
                css,
                clip_ts,
                hit_ts.pre_translate(offset.0, offset.1),
            );
        }
    }

    pub(super) fn clip_overflow(
        &self,
        boxes: &mut [PaintedBox],
        clip: &Shape,
        ts: Transform,
        hit_ts: Transform,
    ) {
        if !self.layers.is_empty() {
            self.push_clip(boxes, shape::hit_outline(clip), false, (0., 0.));
        } else {
            shape::overflow_hits(boxes, clip, ts, hit_ts);
        }
    }
}

/// Walk geometry without drawing pixels.
pub(super) struct Unpainted<const REUSE_ROWS: bool, const LAYERS: bool = false>;

impl Unpainted<false, false> {
    pub(super) fn boxed(reuse_rows: bool, layers: bool) -> Box<dyn Backend> {
        match (reuse_rows, layers) {
            (true, true) => Box::new(Unpainted::<true, true>),
            (true, false) => Box::new(Unpainted::<true, false>),
            (false, true) => Box::new(Unpainted::<false, true>),
            (false, false) => Box::new(Unpainted::<false, false>),
        }
    }
}

impl<const REUSE_ROWS: bool, const LAYERS: bool> Backend for Unpainted<REUSE_ROWS, LAYERS> {
    crate::paints_nothing!();
    fn name(&self) -> &'static str {
        "none"
    }
    fn geometry_rows(&self) -> bool {
        REUSE_ROWS
    }
    fn independent_section_rows(&self) -> bool {
        REUSE_ROWS
    }
    fn supports_layers(&self) -> bool {
        LAYERS
    }
    fn layer_begin(
        &mut self,
        _: u64,
        _: Transform,
        _: (f32, f32),
        _: (f32, f32),
        _: [f32; 8],
    ) -> bool {
        LAYERS
    }
    fn begin(&mut self, _: f32, _: f32, _: f32) {}
    fn fill(&mut self, _: &Shape, _: [u8; 4], _: Transform) {}
    fn fill_gradient(&mut self, _: &Shape, _: &gradient::GradientPaint, _: Transform) {}
    fn fill_border(&mut self, _: &border::BorderFill, _: Transform) {}
    fn image(
        &mut self,
        _: &Arc<Bitmap>,
        _: Rect4,
        _: &[Shape],
        _: Transform,
        _: Option<[u8; 4]>,
        _: exact_kernel::ImageRendering,
    ) {
    }
    fn text(
        &mut self,
        _: &mut TextEngine,
        _: &Paragraph,
        _: &[RunPaint],
        _: (f32, f32),
        _: Transform,
    ) {
    }
    fn push_clip(&mut self, _: &Shape, _: Transform) {}
    fn pop_clip(&mut self) {}
    fn push_opacity(&mut self, _: f32) {}
    fn pop_opacity(&mut self) {}
    fn pointer(&mut self, _: f32, _: f32) {}
    fn finish(&mut self) -> Result<Pixmap, String> {
        Err("an unpainted walk has no pixels".into())
    }
    fn finish_for(&mut self, target: FrameTarget) -> Result<Option<Pixmap>, String> {
        if target == FrameTarget::Geometry {
            Ok(None)
        } else {
            self.finish().map(Some)
        }
    }
}

/// A layer the painter opened: what the node draws without.
#[derive(Clone, Copy)]
pub(super) struct Opened {
    /// The lowered bits the backend took (zero: drawn where it is).
    pub(super) lowered: u8,
}

impl Opened {
    /// Whether the node's own transform is the layer's.
    pub(super) fn transform(self) -> bool {
        self.lowered & (LOWER_TRANSFORM | LOWER_DRAG_TRANSFORM) != 0
    }
    /// Whether the transform layer is a live drag hold (not a reader animation).
    pub(super) fn drag_transform(self) -> bool {
        self.lowered & LOWER_DRAG_TRANSFORM != 0 && self.lowered & LOWER_TRANSFORM == 0
    }
    /// Whether the node's own opacity is the layer's.
    pub(super) fn opacity(self) -> bool {
        self.lowered & LOWER_OPACITY != 0
    }
}

/// Whether `ts`'s linear part is a positive uniform scale (no rotation,
/// reflection, skew, or nonuniform scale), so the reader's post-multiplied
/// layer rotation and scale match `ts * own` identically.
fn is_positive_uniform_scale(ts: Transform) -> bool {
    let scale = ts.sx.abs().max(ts.sy.abs());
    ts.sx > 0.0
        && ts.sy > 0.0
        && ts.kx.abs() <= 1e-4 * scale
        && ts.ky.abs() <= 1e-4 * scale
        && (ts.sx - ts.sy).abs() <= 1e-4 * scale
}

impl Painter {
    /// Keep rows containing live drag-transform layers out of the cached-row path.
    pub(crate) fn set_drag_row_ancestors(&mut self, ancestors: Vec<exact_kernel::ViewId>) {
        self.rows.uncached_drag.clear();
        self.rows.uncached_drag.extend(ancestors);
    }

    /// Open a box's layer and compute its recording (`ts`), hit (`hit_ts`) and singularity.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn enter_box_layer(
        &mut self,
        walk: &mut super::Walk<'_, '_>,
        id: ViewId,
        key: exact_kernel::NodeKey,
        p: &Presented,
        hit_p: &Presented,
        basis: Rect4,
        origin: (f32, f32),
        ts: Transform,
        hit_parent: Transform,
        flat: bool,
    ) -> (Opened, Transform, Transform, bool, bool) {
        let layer = match flat {
            true => Opened { lowered: 0 },
            false => self.box_layer(key, p, basis, origin, ts),
        };
        self.damage.unsupported |= layer.lowered != 0;
        let prev_drag = walk.in_drag_transform;
        if layer.drag_transform() {
            walk.in_drag_transform = true;
        }
        let ts = if layer.transform() {
            // The layer turns it; the rest of its transform is drawn.
            ts.pre_concat(p.unplayed(basis, origin))
        } else if p.moves() && !flat {
            // About `transform-origin`, the centre unless authored (LLP 1061 D6).
            ts.pre_concat(p.transform(basis, origin))
        } else {
            ts
        };
        // Reader-played `LOWER_TRANSFORM` layers sample their played properties at
        // hit time and compose the static `transform` list in CSS order (`PlayedHit`).
        let hit_ts = if flat {
            hit_parent
        } else if layer.transform() && !layer.drag_transform() {
            walk.played.push_layer(hit_parent, id, basis, origin);
            if hit_p.moves() {
                hit_parent.pre_concat(hit_p.transform(basis, origin))
            } else {
                hit_parent
            }
        } else if !hit_p.moves() {
            hit_parent
        } else {
            let own = hit_p.transform(basis, origin);
            walk.played.concat_static(own);
            hit_parent.pre_concat(own)
        };
        // A singular transform draws nothing and takes no hit (CSS Transforms 1 §6).
        let singular = !flat
            && match layer.transform() {
                true => p.transform.is_some_and(|m| m.singular),
                false => p.is_singular() || super::space::is_singular_affine(ts),
            };
        (layer, ts, hit_ts, prev_drag, singular)
    }

    pub(super) fn finish_box_draw(
        &mut self,
        walk: &mut super::Walk<'_, '_>,
        drawn: Option<super::native::PictureBackend>,
        opacity: f32,
        singular: bool,
        hit_start: usize,
        bars_start: usize,
    ) {
        match drawn {
            Some(picture) => {
                // Nothing of a transparent or singular subtree shows; a singular one takes no hit.
                walk.boxes[hit_start..].iter_mut().for_each(|b| {
                    b.visible = false;
                    if singular {
                        b.pointer_hit = false;
                        b.editing = None;
                    }
                });
                if singular {
                    self.scrollbars.bars.truncate(bars_start);
                }
                drop(self.restore_picture_backend(walk.scene.kernel, picture));
            }
            None if opacity < 1.0 => self.backend.pop_opacity(),
            None => {}
        }
    }

    /// Open a box's layer when its reader animates it: about its
    /// `transform-origin` (`origin`, in its box) after a layout transition's
    /// offset, in `ts` (its parent's space).
    pub(super) fn box_layer(
        &mut self,
        key: exact_kernel::NodeKey,
        p: &Presented,
        (x, y, w, h): Rect4,
        origin: (f32, f32),
        ts: Transform,
    ) -> Opened {
        let mut lowered = p.lowered;
        // The reader applies layer rotation/scale after `ts`, which matches
        // `ts * own` only when `ts` is a positive uniform scale (no rotation,
        // reflection, skew, or nonuniform scale). Otherwise keep drag
        // transforms inline so pixels and hit-testing agree.
        if lowered & LOWER_DRAG_TRANSFORM != 0 && !is_positive_uniform_scale(ts) {
            lowered &= !LOWER_DRAG_TRANSFORM;
        }
        if lowered == 0 || lowered & (LOWER_R | LOWER_DASH | LOWER_MOVE) != 0 {
            return Opened { lowered: 0 };
        }
        let [dx, dy, ..] = p.layout;
        // Transform base slots only where the reader plays the transform: else
        // the painter already baked `p.transform(...)` into the layer's ops.
        let (tx, ty, sx, rot, sy) = if lowered & (LOWER_TRANSFORM | LOWER_DRAG_TRANSFORM) != 0 {
            let (tx, ty) = p.translate_at(w, h);
            (tx, ty, p.scale.0 * p.press, p.rotate, p.scale.1 * p.press)
        } else {
            (0.0, 0.0, 1.0, 0.0, 1.0)
        };
        let base = [
            tx,
            ty,
            sx,
            rot,
            // The layer's alpha only where its reader plays the opacity: else
            // the painter draws it into the layer's content (`Painter::node`).
            if lowered & LOWER_OPACITY != 0 {
                p.opacity
            } else {
                1.0
            },
            0.0,
            0.0,
            sy,
        ];
        let pivot = (x + origin.0 + dx, y + origin.1 + dy);
        let taken = self
            .backend
            .layer_begin(motion_node(key), ts, pivot, (w, h), base);
        if taken && lowered & LOWER_COLOR != 0 {
            self.backend.layer_recolored();
        }
        Opened {
            lowered: if taken { lowered } else { 0 },
        }
    }

    /// Open an SVG element's layer when its reader animates it: its opacity;
    /// its `translate`/`rotate`/`scale` about the scene's origin, in `ts` (its
    /// parent's user space; drawn with only its `transform` list); a filled
    /// circle's radius or centre about its centre, in `own` (its own space).
    /// Also the space its drawing is in.
    pub(super) fn svg_layer(
        &mut self,
        item: &exact_kernel::svg::scene::Item,
        ts: Transform,
        own: Transform,
    ) -> (Opened, Transform) {
        let closed = (Opened { lowered: 0 }, own);
        let Some(p) = self
            .svg_layers
            .iter()
            .find(|(id, _)| *id == item.id)
            .map(|e| e.1)
        else {
            return closed;
        };
        let shape = match &item.kind {
            exact_kernel::svg::scene::Kind::Shape(s) => Some(s),
            _ => None,
        };
        let circle = shape.and_then(|s| s.circle);
        if (p.lowered & (LOWER_R | LOWER_MOVE) != 0 && circle.is_none())
            || (p.lowered & LOWER_DASH != 0 && shape.is_none())
            || (p.lowered & LOWER_TRANSFORM != 0 && item.transform.is_none())
        {
            return closed;
        }
        let (cx, cy, r) = circle.unwrap_or((0.0, 0.0, 0.0));
        let dash = shape.map_or(0.0, |s| s.dash_scale);
        // As `box_layer`'s: the drawing carries the opacity the reader does not play.
        let opacity = if p.lowered & LOWER_OPACITY != 0 {
            item.opacity
        } else {
            1.0
        };
        let (space, pivot, reference, drawn, base) = match item.transform {
            Some(t) if p.lowered & LOWER_TRANSFORM != 0 => {
                // The individual properties are the layer's; the list stays drawn.
                let (ox, oy) = t.origin;
                let list = Transform::from_translate(ox, oy)
                    .pre_concat(super::svg::affine(t.matrix))
                    .pre_translate(-ox, -oy);
                let base = [
                    t.translate.0,
                    t.translate.1,
                    t.scale.0,
                    t.rotate,
                    opacity,
                    r,
                    dash,
                    t.scale.1,
                ];
                (ts, t.origin, t.reference, ts.pre_concat(list), base)
            }
            _ => (
                own,
                (cx, cy),
                (0., 0.),
                own,
                [0.0, 0.0, 1.0, 0.0, opacity, r, dash, 1.0],
            ),
        };
        let taken = self
            .backend
            .layer_begin(motion_node(item.key), space, pivot, reference, base);
        if !taken {
            return closed;
        }
        (Opened { lowered: p.lowered }, drawn)
    }

    /// Close a layer [`Painter::box_layer`] or [`Painter::svg_layer`] opened.
    pub(super) fn layer_close(&mut self, opened: Opened) {
        if opened.lowered != 0 {
            self.backend.layer_end();
        }
    }
}
