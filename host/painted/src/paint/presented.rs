//! What the motion engine says to paint over a node's style rows: the four
//! compositor values, an SVG shape's geometry (LLP 1055.000 D15), paint
//! motion's colours and shadow while they move (LLP 1055.000 D6, LLP 1062),
//! and a layout transition's box (LLP 1063).

use super::shadow::ShadowPaint;
use super::{bbox, BoxPaint, PaintedBox, ProjectiveHit, Rect4};
use exact_kernel::{StyleProps, ViewId};
use exact_motion::{Property, Value};
use tiny_skia::Transform;

/// A node's presentation values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Presented {
    /// The view's resolved appearance, when supplied by the host.
    pub dark: Option<bool>,
    /// `translate`'s lengths, points.
    pub translate: (f32, f32),
    /// `translate`'s percentages of the border box (chess diary #4),
    /// resolved where the box is painted ([`Presented::translate_at`]).
    pub translate_percent: (f32, f32),
    /// Factors, x then y.
    pub scale: (f32, f32),
    /// Host feedback, multiplied into scale without entering the motion engine.
    pub press: f32,
    /// Host feedback: x px, x percent, y px, y percent.
    pub press_translate: [f32; 4],
    /// Progress toward the pressed background (LLP 1061 D7).
    pub press_background: f32,
    /// Progress toward the pressed foreground (LLP 1061 D7).
    pub press_color: f32,
    /// Degrees.
    pub rotate: f32,
    /// The presented rotation axis, including an animated axis.
    pub rotate_axis: exact_kernel::style::space::RotateAxis,
    /// The box's CSS `transform` row matrix and carried factor singularity
    /// (CSS Transforms 1 §6, 2 §6.1; LLP 1055.000 D5); `None` when unset.
    pub transform: Option<exact_kernel::svg::transform::BoxTransform>,
    /// An SVG element's presented 2D `transform` matrix while a transition or
    /// `@keyframes` move it (`[0.0; 6]` when singular); `None` paints the row.
    pub svg_transform: Option<[f32; 6]>,
    /// Zero to one.
    pub opacity: f32,
    /// Presented `visibility` while a transition or animation owns it; `None` uses the committed row.
    pub visibility: Option<exact_kernel::Visibility>,
    /// An SVG shape's presented `r`, `stroke-dashoffset`, `cx`, `cy`, `x`, `y`, `rx`, `ry`.
    pub svg: [Option<f32>; 8],
    /// Presented paint while it moves (LLP 1055.000 D6, LLP 1062): one slot
    /// per [`Property::PAINT`]; `None` paints the row.
    pub colors: PaintValues,
    /// A layout transition's offset from the laid-out origin and its
    /// surface's difference from the laid-out size, `[dx, dy, dw, dh]`
    /// (LLP 1063).
    pub layout: [f32; 4],
    /// What the reader plays instead of the engine (`crate::host::lower`'s
    /// bits): painted at the underlying values, in a layer it moves.
    pub lowered: u8,
    /// Whether its `:hover` and `:focus-visible` looks hold (LLP 1121 D8).
    pub looks: [bool; 2],
    /// How far the box reaches past its laid-out border box, top right bottom left (LLP 1123 D13,
    /// `crate::safe_area`): its surface and its hits go that far; its children stay.
    pub reach: [f32; 4],
    /// A scroller's claim (LLP 1123 D13, D14): its scrollport and hits reach, its range widens by its insets.
    pub(crate) scroll: Option<crate::safe_area::ScrollClaim>,
    /// How far its colour-only extension paints its background colour past its border box, top right bottom left
    /// (LLP 1123 D13, `Painter::extension_strip`).
    pub(crate) extension: [f32; 4],
}

impl Presented {
    /// Nothing moved.
    pub const IDENTITY: Presented = Presented {
        dark: None,
        translate: (0.0, 0.0),
        translate_percent: (0.0, 0.0),
        scale: (1.0, 1.0),
        press: 1.0,
        press_translate: [0.; 4],
        press_background: 0.0,
        press_color: 0.0,
        rotate: 0.0,
        rotate_axis: exact_kernel::style::space::RotateAxis([0.0, 0.0, 1.0]),
        transform: None,
        svg_transform: None,
        opacity: 1.0,
        visibility: None,
        svg: [None; 8],
        colors: PaintValues::NONE,
        layout: [0.0; 4],
        lowered: 0,
        looks: [false; 2],
        reach: [0.0; 4],
        scroll: None,
        extension: [0.0; 4],
    };

    /// The box's `transform` row as a matrix and carried singularity; `None` when unset or
    /// on an SVG child element, whose list is its scene's.
    pub(crate) fn box_transform(
        node_type: exact_kernel::NodeType,
        s: &StyleProps,
    ) -> Option<exact_kernel::svg::transform::BoxTransform> {
        if node_type.is_svg_element() || s.transform.0.is_empty() {
            return None;
        }
        let matrix = s.transform.matrix_f64();
        let singular =
            s.transform.is_singular() || exact_kernel::svg::transform::is_singular_matrix(matrix);
        Some(exact_kernel::svg::transform::BoxTransform { matrix, singular })
    }

    /// The committed style's values for `node` (excluding box `transform` on SVG elements).
    pub fn from_node(node: &exact_kernel::NodeRef<'_>) -> Presented {
        Self::from_style_for(node.node_type, node.style)
    }

    /// The committed style's values (what the engine starts from).
    pub fn from_style(s: &StyleProps) -> Presented {
        Self::from_style_for(exact_kernel::NodeType::View, s)
    }

    fn from_style_for(node_type: exact_kernel::NodeType, s: &StyleProps) -> Presented {
        let (rotate, rotate_axis) = if s.rotate.to_bits() == 0
            && s.rotate_axis.0[0].to_bits() == 0
            && s.rotate_axis.0[1].to_bits() == 0
            && s.rotate_axis.0[2] == 1.0
        {
            (0.0, s.rotate_axis)
        } else {
            let rotation = exact_motion::rotation::presented(exact_motion::rotation::value(
                s.rotate as f64,
                s.rotate_axis.0.map(f64::from),
            ));
            (
                rotation.x as f32,
                exact_kernel::style::space::RotateAxis(
                    exact_motion::rotation::axis(rotation).map(|v| v as f32),
                ),
            )
        };
        Presented {
            dark: None,
            translate: (s.translate.x, s.translate.y),
            translate_percent: (s.translate_percent.x, s.translate_percent.y),
            scale: (s.scale.x, s.scale.y),
            press: 1.0,
            press_translate: [0.; 4],
            press_background: 0.0,
            press_color: 0.0,
            rotate,
            rotate_axis,
            transform: Self::box_transform(node_type, s),
            svg_transform: None,
            opacity: s.opacity,
            visibility: None,
            svg: [None; 8],
            colors: PaintValues::NONE,
            layout: Presented::IDENTITY.layout,
            lowered: 0,
            looks: [false; 2],
            reach: [0.0; 4],
            scroll: None,
            extension: [0.0; 4],
        }
    }

    pub(crate) fn background(
        &self,
        node: &exact_kernel::NodeRef<'_>,
        kernel: &exact_kernel::Kernel,
        dark: bool,
    ) -> [u8; 4] {
        BoxPaint::capture(node, kernel, dark)
            .presented(&self.colors)
            .states(kernel, node, self, None, dark)
            .background
    }

    /// The used translation of a `w` × `h` border box: its lengths plus
    /// its percentages of the box, as CSS resolves `translate`.
    pub fn translate_at(&self, w: f32, h: f32) -> (f32, f32) {
        let (px, py) = self.translate_percent;
        (
            self.translate.0 + self.press_translate[0] + (px + self.press_translate[1]) / 100.0 * w,
            self.translate.1 + self.press_translate[2] + (py + self.press_translate[3]) / 100.0 * h,
        )
    }

    /// Whether this box's own transform factors are non-invertible (CSS Transforms 1 §6).
    pub(crate) fn is_singular(&self) -> bool {
        let (sx, sy) = (self.scale.0 * self.press, self.scale.1 * self.press);
        sx == 0.
            || sy == 0.
            || !sx.is_finite()
            || !sy.is_finite()
            || self.transform.is_some_and(|m| m.singular)
    }

    pub(super) fn changes_axes(&self) -> bool {
        self.scale.0 * self.press != 1.0
            || self.scale.1 * self.press != 1.0
            || self.rotate != 0.0
            || self
                .transform
                .is_some_and(|m| m.singular || m.matrix[..4] != [1., 0., 0., 1.])
    }

    pub(crate) fn moves(&self) -> bool {
        self.translate != (0.0, 0.0)
            || self.translate_percent != (0.0, 0.0)
            || self.scale != (1.0, 1.0)
            || self.press != 1.0
            || self.press_translate != [0.; 4]
            || self.rotate != 0.0
            || self
                .transform
                .is_some_and(|m| m.singular || m.matrix != [1., 0., 0., 1., 0., 0.])
            || self.layout != Presented::IDENTITY.layout
    }

    /// Reference box `(x, y, rw, rh)` and origin: honours `transform-box` when a box `transform`
    /// list is set and preserves border-box dimensions otherwise.
    pub(crate) fn reference_box(
        &self,
        node: &exact_kernel::NodeRef<'_>,
        (x, y, w, h): Rect4,
    ) -> (Rect4, (f32, f32)) {
        if self.transform.is_some() {
            let r = node.transform_reference_box(w, h);
            ((x, y, r.2, r.3), node.style.transform_origin.point(r))
        } else {
            ((x, y, w, h), node.style.transform_origin.resolve(w, h))
        }
    }

    /// The box's 2D transform against its reference box.
    pub(crate) fn node_transform(
        &self,
        node: &exact_kernel::NodeRef<'_>,
        rect: Rect4,
    ) -> Transform {
        let (basis, origin) = self.reference_box(node, rect);
        self.transform(basis, origin)
    }

    /// The box `(x, y, w, h)` painted through its presentation: CSS's individual transforms and
    /// `transform` list (`T(origin) · translate · rotate · scale · transform · T(−origin)`), then
    /// outermost the layout transition's offset (LLP 1063); its size is [`Presented::surface`]'s.
    pub(crate) fn transform(&self, (x, y, w, h): Rect4, (ox, oy): (f32, f32)) -> Transform {
        let (cx, cy) = (x + ox, y + oy);
        let [dx, dy, ..] = self.layout;
        let (tx, ty) = self.translate_at(w, h);
        let Some(m) = self.transform else {
            return Transform::from_translate(cx + dx + tx, cy + dy + ty)
                .pre_rotate(self.rotate)
                .pre_scale(self.scale.0 * self.press, self.scale.1 * self.press)
                .pre_translate(-cx, -cy);
        };
        let (sin, cos) = f64::from(self.rotate).to_radians().sin_cos();
        let (sx, sy) = (
            f64::from(self.scale.0 * self.press),
            f64::from(self.scale.1 * self.press),
        );
        let r = [
            cos * sx,
            sin * sx,
            -sin * sy,
            cos * sy,
            f64::from(dx) + f64::from(tx),
            f64::from(dy) + f64::from(ty),
        ];
        let [a, b, c, d, qx, qy] = exact_kernel::svg::transform::mul_f64(r, m.matrix);
        let (cx, cy) = (f64::from(cx), f64::from(cy));
        Transform::from_row(
            a as f32,
            b as f32,
            c as f32,
            d as f32,
            (cx + qx - a * cx - c * cy) as f32,
            (cy + qy - b * cx - d * cy) as f32,
        )
    }

    /// What a box whose reader plays its `translate`, `rotate` and `scale` in a layer
    /// (`paint/layer.rs`) is drawn under in that layer: the layout transition's offset,
    /// then the `transform` list about `origin`, which CSS composes after the three.
    pub(crate) fn unplayed(&self, basis: Rect4, origin: (f32, f32)) -> Transform {
        let moved = Transform::from_translate(self.layout[0], self.layout[1]);
        match self.transform {
            Some(list) => moved.pre_concat(
                Presented {
                    transform: Some(list),
                    ..Presented::IDENTITY
                }
                .transform(basis, origin),
            ),
            None => moved,
        }
    }

    /// The box's surface — its background, border, shadow and the clip it
    /// puts on its children — at the size a layout transition shows, from
    /// its top-left corner. Its content and children keep the laid-out
    /// geometry: a growing card reveals its title, never squashes it.
    pub(super) fn surface(&self, (x, y, w, h): (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
        let [.., dw, dh] = self.layout;
        (x, y, (w + dw).max(0.0), (h + dh).max(0.0))
    }

    /// `rect` outset by the box's reach (LLP 1123 D13).
    pub(super) fn reached(&self, rect: Rect4) -> Rect4 {
        outset(rect, self.reach)
    }

    /// `rect` outset by a scroller's reach, its scrollport's and its hits' (LLP 1123 D13); `rect` for any other box.
    pub(super) fn port_reached(&self, rect: Rect4) -> Rect4 {
        self.scroll.map_or(rect, |c| outset(rect, c.reach))
    }

    /// Whether its surface, its scrollport or its range is not what its layout gives (LLP 1123 D13, D14).
    pub(super) fn claimed(&self) -> bool {
        self.reach != [0.0; 4] || self.scroll.is_some() || self.extension != [0.0; 4]
    }
}

/// `(x, y, w, h)` outset by `[top, right, bottom, left]`.
pub(super) fn outset((x, y, w, h): Rect4, [top, right, bottom, left]: [f32; 4]) -> Rect4 {
    (x - left, y - top, w + left + right, h + top + bottom)
}

/// Hit geometry follows the same walk with press translation excluded.
#[derive(Debug, Clone)]
pub(super) struct HitGeometry {
    pub(super) shape_clips: Vec<super::shape::HitClip>,
    pub(super) rect: Rect4,
    pub(super) clip: Option<Rect4>,
    pub(super) affine: Option<(Transform, Rect4)>,
    pub(super) projective: Option<Box<ProjectiveHit>>,
    pub(super) played: Option<super::layer::PlayedHit>,
}

impl PaintedBox {
    pub(crate) fn has_played_hit(&self) -> bool {
        self.hit.as_deref().is_some_and(|h| h.played.is_some())
    }

    pub(crate) fn resolve_played_hit(
        &self,
        hit_presented: impl Fn(exact_kernel::ViewId) -> Presented,
    ) -> Option<Self> {
        let played = self.hit.as_deref()?.played.as_ref()?;
        let (ts, local, extra_clips) = played.resolve(hit_presented)?;
        let mut out = self.clone();
        if let Some(hit) = out.hit.as_deref_mut() {
            hit.rect = super::bbox(ts, local);
            hit.affine = Some((ts, local));
            hit.shape_clips.extend(extra_clips);
            hit.played = None;
        }
        Some(out)
    }

    /// Resolve enclosing reader-played `LOWER_TRANSFORM` layers onto both
    /// visual (`rect`, `affine`, `shape_clips`) and hit geometry, matching
    /// sampled presentation including singular (`scale=0`) collapse.
    pub(crate) fn resolve_played_box(
        &self,
        hit_presented: impl Fn(exact_kernel::ViewId) -> Presented,
    ) -> Self {
        let Some(played) = self.hit.as_deref().and_then(|h| h.played.as_ref()) else {
            return self.clone();
        };
        let (ts, local, extra_clips, singular) = played.resolve_with_singularity(hit_presented);
        let mut out = self.clone();
        let visual_local = self.affine.map_or(local, |(_, r)| r);
        out.rect = super::bbox(ts, visual_local);
        out.affine = Some((ts, visual_local));
        if singular {
            out.visible = false;
            out.pointer_hit = false;
            out.editing = None;
        } else {
            out.shape_clips.extend(extra_clips.iter().cloned());
        }
        if let Some(hit) = out.hit.as_deref_mut() {
            hit.rect = super::bbox(ts, local);
            hit.affine = Some((ts, local));
            if singular {
                hit.clip = Some((0., 0., 0., 0.));
            } else {
                hit.shape_clips.extend(extra_clips);
            }
            hit.played = None;
        }
        out
    }

    pub(crate) fn for_hit(&self) -> Self {
        let mut result = self.clone();
        result.use_hit();
        result
    }

    fn use_hit(&mut self) {
        if let Some(hit) = self.hit.take() {
            let hit = *hit;
            self.rect = hit.rect;
            self.clip = hit.clip;
            self.affine = hit.affine;
            self.projective = hit.projective;
            self.shape_clips = hit.shape_clips;
        }
    }

    pub(super) fn geometry(&self) -> HitGeometry {
        HitGeometry {
            shape_clips: self.shape_clips.clone(),
            rect: self.rect,
            clip: self.clip,
            affine: self.affine,
            projective: self.projective.clone(),
            played: None,
        }
    }

    /// Placed by a perspective (`space.rs`), so no rectangle bounds it.
    pub(crate) fn projected(&self) -> bool {
        self.projective.is_some()
    }

    /// The surface's box through the same transform the painter used.
    /// Projective canvas placements have no affine surface observation.
    pub fn surface(&self, shown: Presented) -> Option<Rect4> {
        if self.projective.is_some() {
            return None;
        }
        self.affine.map(|(ts, rect)| bbox(ts, shown.surface(rect)))
    }

    /// Project the local center, which need not be the projected AABB center.
    pub fn center(&self) -> (f32, f32) {
        if let Some((inv, rect, _, _)) = self.projective.as_deref().copied() {
            if let Some(h) = crate::placement::inverse(inv) {
                return crate::placement::map(&h, rect.0 + rect.2 / 2., rect.1 + rect.3 / 2.);
            }
        }
        (
            self.rect.0 + self.rect.2 / 2.,
            self.rect.1 + self.rect.3 / 2.,
        )
    }
}

impl super::PaintedBox {
    /// Undo only this node's feedback in its own reference box. The painted
    /// matrix keeps the authored scale, rotation, origin and all ancestors.
    pub(crate) fn unpressed(mut self, clips_self: bool) -> Self {
        let Some(&unpress) = self.unpress.as_deref() else {
            return self;
        };
        if unpress == Transform::identity() {
            return self;
        }
        if let Some((ts, rect)) = self.affine {
            let ts = ts.pre_concat(unpress);
            self.affine = Some((ts, rect));
            self.rect = super::bbox(ts, rect);
            if let Some((inv, bounds, _, planes)) = self.projective.as_deref_mut() {
                *bounds = self.rect;
                if let Some(map) = crate::placement::inverse(*inv) {
                    self.rect = crate::placement::clipped_bounds(&map, *planes, *bounds);
                }
            }
            // The walk adds this node's clip first, then its ancestors' clips.
            // Recompute only the former in the unscaled tracking geometry.
            if clips_self {
                if let Some(clip) = self.shape_clips.first_mut() {
                    clip.inverse = super::space::inverse_affine(ts.pre_translate(rect.0, rect.1))
                        .map(|t| {
                            let inverse = [t.sx, t.kx, t.tx, t.ky, t.sy, t.ty, 0., 0., 1.];
                            self.projective.as_deref().map_or(inverse, |&(outer, ..)| {
                                super::space::mul3(&inverse, &outer)
                            })
                        });
                }
            }
            self.unpress = None;
        }
        self
    }
}

/// Paint motion's presented values, one slot per [`Property::PAINT`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PaintValues([Option<Value>; Property::PAINT.len()]);

impl PaintValues {
    /// None: every paint property shows its row.
    pub const NONE: PaintValues = PaintValues([None; Property::PAINT.len()]);

    fn slot(property: Property) -> usize {
        Property::PAINT
            .iter()
            .position(|p| *p == property)
            .expect("a paint property")
    }

    /// Paint `value` over the property's row, or the row again.
    pub fn set(&mut self, property: Property, value: Option<Value>) {
        self.0[Self::slot(property)] = value;
    }

    /// Whether anything is presented over the rows.
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    /// A presented value, if one is.
    pub fn value(&self, property: Property) -> Option<Value> {
        self.0[Self::slot(property)]
    }

    /// A presented colour, straight 8-bit channels.
    pub fn color(&self, property: Property) -> Option<[u8; 4]> {
        self.0[Self::slot(property)].map(Value::to_rgba8)
    }
}

impl BoxPaint {
    /// A grouped section's card takes the section's shadow; the section
    /// itself draws none.
    pub(super) fn grouped(
        mut self,
        walk: &super::Walk<'_, '_>,
        id: exact_kernel::ViewId,
        dark: bool,
    ) -> Self {
        let kernel = walk.scene.kernel;
        if let Some(section) = kernel.grouped_card_section(id) {
            if let Some(owner) = kernel.node(section) {
                return self.section_shadow(
                    kernel,
                    &owner,
                    &(walk.scene.presented)(section),
                    Some(walk.scene.presented),
                    dark,
                );
            }
        } else if kernel.grouped_section_card(id).is_some() {
            self.shadows.clear();
        }
        self
    }

    /// Only the shadow projects from a grouped section onto its card.
    fn section_shadow(
        mut self,
        kernel: &exact_kernel::Kernel,
        section: &exact_kernel::NodeRef<'_>,
        shown: &Presented,
        presented: Option<&dyn Fn(ViewId) -> Presented>,
        dark: bool,
    ) -> Self {
        let mut current = shown_text_color(kernel, section, shown, presented, dark);
        for (state, on) in [
            (exact_kernel::LOOK_HOVER, shown.looks[0]),
            (exact_kernel::LOOK_FOCUS_VISIBLE, shown.looks[1]),
        ] {
            if let Some((_, look)) = section.looks().iter().find(|(s, _)| *s == state && on) {
                if step_look_text_color(kernel, section, look, presented, dark, &mut current) {
                    for s in &mut self.shadows {
                        s.recolor_current(current);
                    }
                }
                self.look_shadow(look, current, dark);
            }
        }
        self
    }

    fn look_shadow(&mut self, look: &StyleProps, current: [u8; 4], dark: bool) {
        use exact_kernel::StyleId::BoxShadow;
        if look.mask.union(look.written).has(BoxShadow) {
            self.shadows = if look.mask.has(BoxShadow) {
                ShadowPaint::capture(look, current, dark)
            } else {
                Vec::new()
            };
        }
    }

    /// The captured box with paint motion's values over its rows.
    pub(super) fn presented(mut self, paint: &PaintValues) -> BoxPaint {
        if paint.is_empty() {
            return self;
        }
        if let Some(c) = paint.color(Property::Color) {
            for s in &mut self.shadows {
                s.recolor_current(c);
            }
        }
        if let Some(c) = paint.color(Property::BackgroundColor) {
            self.background = c;
        }
        let sides = [
            Property::BorderTopColor,
            Property::BorderRightColor,
            Property::BorderBottomColor,
            Property::BorderLeftColor,
        ];
        for (color, side) in self.colors.iter_mut().zip(sides) {
            if let Some(c) = paint.color(side) {
                *color = c;
            }
        }
        let geometry = paint.0[PaintValues::slot(Property::BoxShadow)];
        let color = paint.color(Property::ShadowColor);
        if geometry.is_some() || color.is_some() {
            self.shadows = ShadowPaint::over(std::mem::take(&mut self.shadows), geometry, color);
        }
        self
    }

    /// The box with its pressed background (LLP 1061 D7) `progress` of the
    /// way over its own.
    pub(super) fn pressed(
        mut self,
        style: &StyleProps,
        current: [u8; 4],
        bg_progress: f32,
        color_progress: f32,
        dark: bool,
    ) -> BoxPaint {
        if bg_progress != 0.0 && style.mask.has(exact_kernel::StyleId::PressBackgroundColor) {
            let pressed = super::rgba(style.press_background_color.resolve(dark));
            self.background = press_mix(self.background, pressed, bg_progress);
        }
        if color_progress != 0.0 && style.mask.has(exact_kernel::StyleId::PressColor) {
            let pressed = super::rgba(style.press_color.resolve(dark));
            let mixed = press_mix(current, pressed, color_progress);
            for s in &mut self.shadows {
                s.recolor_current(mixed);
            }
        }
        self
    }
}

impl BoxPaint {
    /// [`Self::states`] inside a paint walk, supplying `walk.scene.presented`.
    pub(super) fn states_in(
        self,
        walk: &super::Walk<'_, '_>,
        node: &exact_kernel::NodeRef<'_>,
        shown: &Presented,
        dark: bool,
    ) -> BoxPaint {
        self.states(
            walk.scene.kernel,
            node,
            shown,
            Some(walk.scene.presented),
            dark,
        )
    }

    /// The box in its states (LLP 1121 D8): its `:hover` then its
    /// `:focus-visible` look while they hold (`shown.looks`), at once, then
    /// the press's paint at its progress (LLP 1061 D7, which `:active`
    /// lowers to).
    pub(super) fn states(
        self,
        kernel: &exact_kernel::Kernel,
        node: &exact_kernel::NodeRef<'_>,
        shown: &Presented,
        presented: Option<&dyn Fn(ViewId) -> Presented>,
        dark: bool,
    ) -> BoxPaint {
        // No look holds and no press is under way: nothing changes.
        if shown.looks == [false; 2] && shown.press_background == 0.0 && shown.press_color == 0.0 {
            return self;
        }
        let look = |state| {
            node.looks()
                .iter()
                .find(|(s, _)| *s == state)
                .map(|(_, l)| l)
        };
        // `currentcolor` in a look is the node's colour as shown (including an
        // inherited colour transition or look), as in its rows.
        let mut current = shown_text_color(kernel, node, shown, presented, dark);
        let mut paint = self;
        for (state, on) in [
            (exact_kernel::LOOK_HOVER, shown.looks[0]),
            (exact_kernel::LOOK_FOCUS_VISIBLE, shown.looks[1]),
        ] {
            if let Some(l) = look(state).filter(|_| on) {
                if step_look_text_color(kernel, node, l, presented, dark, &mut current) {
                    for s in &mut paint.shadows {
                        s.recolor_current(current);
                    }
                }
                paint = paint.looked(l, current, dark);
            }
        }
        if node.node_type == exact_kernel::NodeType::Control
            && node.props.str(exact_kernel::PropId::Type) == Some("button")
        {
            paint
        } else {
            paint.pressed(
                node.style,
                current,
                shown.press_background,
                shown.press_color,
                dark,
            )
        }
    }

    /// The box with a look's rows in place of its own: its background, its
    /// border sides' colours and its shadow.
    fn looked(mut self, look: &StyleProps, current: [u8; 4], dark: bool) -> BoxPaint {
        use exact_kernel::StyleId::*;
        // A row it clears (`unset`) is written with no value: CSS's initial
        // one (a transparent background, a `currentcolor` side, no shadow).
        let names = |id| look.mask.union(look.written).has(id);
        let rgba = |c: Option<exact_kernel::ColorValue>| {
            c.map_or(current, |c| super::rgba(c.resolve(dark)))
        };
        if names(BackgroundColor) {
            self.background = match look.mask.has(BackgroundColor) {
                true => rgba(look.background_color),
                false => [0; 4],
            };
        }
        let sides = [
            (BorderColorTop, look.border_color_top),
            (BorderColorRight, look.border_color_right),
            (BorderColorBottom, look.border_color_bottom),
            (BorderColorLeft, look.border_color_left),
        ];
        for (color, (id, side)) in self.colors.iter_mut().zip(sides) {
            if names(id) {
                *color = rgba(side.filter(|_| look.mask.has(id)));
            }
        }
        self.look_shadow(look, current, dark);
        self
    }
}

/// `to` mixed `t` of the way over `from`, straight 8-bit channels, as CSS
/// interpolates colours: premultiplied, so a transparent end fades rather
/// than darkens.
pub(super) fn press_mix(from: [u8; 4], to: [u8; 4], t: f32) -> [u8; 4] {
    let [a, b] = [from, to].map(|c| Value::rgba8(c[0], c[1], c[2], c[3]));
    a.lerp(b, f64::from(t)).to_rgba8()
}

/// The `color` `node`'s active `:hover` then `:focus-visible` looks give it:
/// `Some(Some(_))` where the later one to name it sets it, `Some(None)` where
/// it clears it (`unset`, on an inherited row `inherit`), `None` where none
/// names it. A disabled node takes none.
fn look_text_color(
    node: &exact_kernel::NodeRef<'_>,
    shown: &Presented,
    dark: bool,
) -> Option<Option<[u8; 4]>> {
    use exact_kernel::{PropId, StyleId::TextColor, LOOK_FOCUS_VISIBLE, LOOK_HOVER};
    if shown.looks == [false; 2] || node.props.bool(PropId::Disabled) == Some(true) {
        return None;
    }
    let mut color = None;
    for (state, on) in [
        (LOOK_HOVER, shown.looks[0]),
        (LOOK_FOCUS_VISIBLE, shown.looks[1]),
    ] {
        if let Some((_, look)) = node.looks().iter().find(|(s, _)| *s == state && on) {
            if look.mask.union(look.written).has(TextColor) {
                color = Some(
                    look.mask
                        .has(TextColor)
                        .then(|| super::rgba(look.text_color.resolve(dark))),
                );
            }
        }
    }
    color
}

/// Whether `node` takes its parent's `color`: it sets none, and no platform
/// control's start stops it there (LLP 1104 D4).
fn inherits_text_color(node: &exact_kernel::NodeRef<'_>) -> bool {
    use exact_kernel::StyleId::TextColor;
    node.parent.is_some() && !node.style.mask.has(TextColor) && !node.starts(TextColor)
}

/// Inherited `color` for `node`: its parent's as shown, which is that
/// parent's active `:active` press colour mixed over its active look's
/// `color`, else its colour motion, else, where it takes its own parent's,
/// that one's as shown, else its computed colour; CSS's initial `CanvasText`
/// above the root. A look that clears `color` (`unset`, on an inherited
/// property `inherit`) takes the parent's.
pub(super) fn inherited_text_color(
    kernel: &exact_kernel::Kernel,
    node: &exact_kernel::NodeRef<'_>,
    presented: Option<&dyn Fn(ViewId) -> Presented>,
    dark: bool,
) -> [u8; 4] {
    inherited_color(kernel, node, presented, dark).0
}

/// [`inherited_text_color`], and whether an ancestor's active look set or
/// cleared `color` on the way to it.
fn inherited_color(
    kernel: &exact_kernel::Kernel,
    node: &exact_kernel::NodeRef<'_>,
    presented: Option<&dyn Fn(ViewId) -> Presented>,
    dark: bool,
) -> ([u8; 4], bool) {
    use exact_kernel::StyleId::PressColor;
    let mut looked = false;
    let mut presses: Vec<([u8; 4], f32)> = Vec::new();
    let mut at = node.parent;
    let mut base = super::rgba(StyleProps::default().text_color.resolve(dark));
    // Bounded by the node's depth: each step goes one ancestor up.
    while let Some(parent) = at.and_then(|id| kernel.node(id)) {
        at = parent.parent;
        let Some(get) = presented else {
            base = super::rgba(parent.text_color().resolve(dark));
            break;
        };
        let parent_shown = get(parent.id);
        if parent_shown.press_color != 0.0 && parent.style.mask.has(PressColor) {
            let pressed = super::rgba(parent.style.press_color.resolve(dark));
            if parent_shown.press_color >= 1.0 {
                base = pressed;
                break;
            }
            presses.push((pressed, parent_shown.press_color));
        }
        match look_text_color(&parent, &parent_shown, dark) {
            Some(Some(c)) => {
                base = c;
                looked = true;
                break;
            }
            Some(None) => {
                looked = true;
                continue;
            }
            None => {}
        }
        if let Some(c) = parent_shown.colors.color(Property::Color) {
            base = c;
            break;
        }
        if !inherits_text_color(&parent) {
            base = super::rgba(parent.text_color().resolve(dark));
            break;
        }
    }
    for (ink, progress) in presses.into_iter().rev() {
        base = press_mix(base, ink, progress);
    }
    (base, looked)
}

/// Whether `node`'s colour as shown ([`shown_text_color`]) is one an
/// ancestor's active look gives it: it takes its parent's, with no colour
/// motion of its own, and a look above it sets or clears `color`. The
/// painter's run inks leave such a colour out (LLP 1121 D8, "Linux's looks
/// still paint the box alone"), so what reads `currentcolor` takes it here.
pub(crate) fn inherits_look_color(
    kernel: &exact_kernel::Kernel,
    node: &exact_kernel::NodeRef<'_>,
    shown: &Presented,
    presented: Option<&dyn Fn(ViewId) -> Presented>,
    dark: bool,
) -> bool {
    shown.colors.color(Property::Color).is_none()
        && inherits_text_color(node)
        && inherited_color(kernel, node, presented, dark).1
}

/// `node`'s colour as shown before its own looks and press: its colour
/// motion, else, where it takes its parent's, that one's as shown
/// ([`inherited_text_color`], an ancestor's look and motion included), else
/// its computed colour. What its looks' and outline's `currentcolor` read.
pub(crate) fn shown_text_color(
    kernel: &exact_kernel::Kernel,
    node: &exact_kernel::NodeRef<'_>,
    shown: &Presented,
    presented: Option<&dyn Fn(ViewId) -> Presented>,
    dark: bool,
) -> [u8; 4] {
    if let Some(c) = shown.colors.color(Property::Color) {
        return c;
    }
    match presented.is_some() && inherits_text_color(node) {
        true => inherited_text_color(kernel, node, presented, dark),
        false => super::rgba(node.text_color().resolve(dark)),
    }
}

/// Apply one active state look's `color` row (set or cleared with `unset`)
/// onto `current`, returning `true` when that look named `TextColor`.
pub(super) fn step_look_text_color(
    kernel: &exact_kernel::Kernel,
    node: &exact_kernel::NodeRef<'_>,
    look: &StyleProps,
    presented: Option<&dyn Fn(ViewId) -> Presented>,
    dark: bool,
    current: &mut [u8; 4],
) -> bool {
    use exact_kernel::StyleId::TextColor;
    if !look.mask.union(look.written).has(TextColor) {
        return false;
    }
    *current = if look.mask.has(TextColor) {
        super::rgba(look.text_color.resolve(dark))
    } else {
        inherited_text_color(kernel, node, presented, dark)
    };
    true
}

/// Overlay `node`'s active `:hover` then `:focus-visible` `color` looks onto
/// `current`, returning `true` when any active look set or cleared `TextColor`.
pub(crate) fn apply_look_text_color(
    kernel: &exact_kernel::Kernel,
    node: &exact_kernel::NodeRef<'_>,
    shown: &Presented,
    presented: Option<&dyn Fn(ViewId) -> Presented>,
    dark: bool,
    current: &mut [u8; 4],
) -> bool {
    let Some(color) = look_text_color(node, shown, dark) else {
        return false;
    };
    *current = color.unwrap_or_else(|| inherited_text_color(kernel, node, presented, dark));
    true
}

/// `node`'s presented foreground `color`: its motion or inherited presented
/// colour ([`shown_text_color`]), overlaid by its own active `:hover` and
/// `:focus-visible` look `color` (including `unset`), then mixed toward its
/// own active `:active` press colour.
pub(crate) fn presented_text_color(
    kernel: &exact_kernel::Kernel,
    node: &exact_kernel::NodeRef<'_>,
    shown: &Presented,
    presented: Option<&dyn Fn(ViewId) -> Presented>,
    dark: bool,
) -> [u8; 4] {
    let base = shown_text_color(kernel, node, shown, presented, dark);
    overlay_own_text_color(kernel, node, shown, presented, dark, base)
}

/// Overlay `node`'s own active `:hover`/`:focus-visible` look `color` (including
/// `unset`) and `:active` press colour onto `current`.
pub(crate) fn overlay_own_text_color(
    kernel: &exact_kernel::Kernel,
    node: &exact_kernel::NodeRef<'_>,
    shown: &Presented,
    presented: Option<&dyn Fn(ViewId) -> Presented>,
    dark: bool,
    mut current: [u8; 4],
) -> [u8; 4] {
    apply_look_text_color(kernel, node, shown, presented, dark, &mut current);
    if shown.press_color != 0.0 && node.style.mask.has(exact_kernel::StyleId::PressColor) {
        let pressed = super::rgba(node.style.press_color.resolve(dark));
        current = press_mix(current, pressed, shown.press_color);
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::Point;

    #[test]
    fn per_axis_scale_composes_press_and_rejects_collapsed_hits() {
        let shown = Presented {
            scale: (-2.0, 0.5),
            press: 0.5,
            ..Presented::IDENTITY
        };
        let ts = shown.transform((0., 0., 100., 100.), (50., 50.));
        assert_eq!(bbox(ts, (0., 0., 100., 100.)), (0., 37.5, 100., 25.));
        assert!(shown.changes_axes());
        let collapsed = Presented {
            scale: (1., 0.),
            ..Presented::IDENTITY
        };
        let ts = collapsed.transform((0., 0., 100., 100.), (50., 50.));
        assert!(super::super::space::inverse_affine(ts).is_none());
        assert_eq!(bbox(ts, (0., 0., 100., 100.)), (0., 50., 100., 0.));
        assert!(Presented {
            scale: (1., 0.5),
            ..Presented::IDENTITY
        }
        .moves());
    }

    #[test]
    fn a_layout_springs_size_overshoot_is_clamped_to_zero() {
        let shown = Presented {
            layout: [5.0, -8.0, -150.0, -120.0],
            ..Presented::IDENTITY
        };
        assert_eq!(
            shown.surface((10.0, 20.0, 100.0, 40.0)),
            (10.0, 20.0, 0.0, 0.0)
        );
    }

    #[test]
    fn a_layout_transition_moves_the_box_and_sizes_only_its_surface() {
        let map = |p: &Presented, x: f32, y: f32| {
            let mut point = [Point::from_xy(x, y)];
            p.transform((10.0, 20.0, 100.0, 40.0), (50.0, 20.0))
                .map_points(&mut point);
            (point[0].x, point[0].y)
        };
        let grow = Presented {
            layout: [5.0, -8.0, 0.0, -30.0],
            ..Presented::IDENTITY
        };
        // Moved by the offset, never scaled: its content keeps its size.
        assert_eq!(map(&grow, 10.0, 20.0), (15.0, 12.0));
        assert_eq!(map(&grow, 110.0, 60.0), (115.0, 52.0));
        assert_eq!(
            grow.surface((10.0, 20.0, 100.0, 40.0)),
            (10.0, 20.0, 100.0, 10.0)
        );
        // An authored scale stays about the center.
        let both = Presented {
            scale: (0.5, 0.5),
            ..grow
        };
        assert_eq!(map(&both, 10.0, 20.0), (40.0, 22.0));
    }

    #[test]
    fn transform_matches_kernel_box_transform_and_preserves_none_path() {
        use exact_kernel::svg::transform::{box_transform, TransformList, TransformOrigin};
        use exact_kernel::StyleProps;

        let mut style = StyleProps::default();
        style.translate.x = 11.0;
        style.translate.y = -7.0;
        style.translate_percent.x = 10.0;
        style.translate_percent.y = -5.0;
        style.rotate = 17.5;
        style.scale.x = 1.4;
        style.scale.y = 0.75;
        style.transform =
            TransformList::parse("skewX(-18deg) scaleY(1.25) translate(6px, -4px) rotate(9deg)")
                .unwrap();
        style.transform_origin = TransformOrigin::parse("25% 10px").unwrap();

        let (w, h) = (100.0, 60.0);
        let origin = style.transform_origin.resolve(w, h);
        let expected = box_transform(&style, (0.0, 0.0, w, h));
        assert!(!expected.singular);

        let shown = Presented::from_style(&style);
        assert!(shown.transform.is_some());
        assert!(!shown.is_singular());
        assert!(shown.changes_axes());
        assert!(shown.moves());

        let got = shown.transform((0.0, 0.0, w, h), origin);
        let got_row = [got.sx, got.ky, got.kx, got.sy, got.tx, got.ty];
        for (i, (a, b)) in got_row.into_iter().zip(expected.matrix).enumerate() {
            assert!(
                (f64::from(a) - b).abs() < 1e-4,
                "entry {i}: got {a}, expected {b}"
            );
        }

        // At non-zero layout offset `(x, y)`, parent-space mapping shifts by `(x, y)` on both ends.
        let (x, y) = (40.0, 30.0);
        let shifted = shown.transform((x, y, w, h), origin);
        let [a, b, c, d, e, f] = expected.matrix;
        for (lx, ly) in [(0.0f32, 0.0f32), (w, 0.0), (0.0, h), (w, h)] {
            let mut pt = [Point::from_xy(x + lx, y + ly)];
            shifted.map_points(&mut pt);
            let ex = f64::from(x) + a * f64::from(lx) + c * f64::from(ly) + e;
            let ey = f64::from(y) + b * f64::from(lx) + d * f64::from(ly) + f;
            assert!((f64::from(pt[0].x) - ex).abs() < 1e-3);
            assert!((f64::from(pt[0].y) - ey).abs() < 1e-3);
        }

        // Non-border `transform-box: content-box` reference box matches `box_transform`.
        let ref_box = (20.0, 0.0, 80.0, 40.0);
        let content_origin = style.transform_origin.point(ref_box);
        let content_expected = box_transform(&style, ref_box);
        let content_got = shown.transform((0.0, 0.0, ref_box.2, ref_box.3), content_origin);
        let content_row = [
            content_got.sx,
            content_got.ky,
            content_got.kx,
            content_got.sy,
            content_got.tx,
            content_got.ty,
        ];
        for (i, (a, b)) in content_row
            .into_iter()
            .zip(content_expected.matrix)
            .enumerate()
        {
            assert!(
                (f64::from(a) - b).abs() < 1e-4,
                "content-box entry {i}: got {a}, expected {b}"
            );
        }

        // Without a `transform` row, `Presented::transform` produces bit-identical results to the
        // pre-existing translate/rotate/scale composition.
        style.transform = TransformList::default();
        let plain = Presented::from_style(&style);
        assert!(plain.transform.is_none());
        let plain_got = plain.transform((x, y, w, h), origin);
        let (cx, cy) = (x + origin.0, y + origin.1);
        let (tx, ty) = plain.translate_at(w, h);
        let plain_expected = Transform::from_translate(cx + tx, cy + ty)
            .pre_rotate(plain.rotate)
            .pre_scale(plain.scale.0, plain.scale.1)
            .pre_translate(-cx, -cy);
        assert_eq!(plain_got, plain_expected);

        // Singular `transform` rows report singularity, axis change, and motion.
        let mut singular_style = StyleProps::default();
        for css in ["matrix(1, 0, 1, 0, 0, 0)", "skew(45deg, 45deg)"] {
            singular_style.transform = TransformList::parse(css).unwrap();
            let s = Presented::from_style(&singular_style);
            assert!(s.is_singular(), "{css}");
            assert!(s.changes_axes(), "{css}");
            assert!(s.moves(), "{css}");
        }
    }
}
