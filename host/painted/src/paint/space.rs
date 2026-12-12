//! CSS's 3D transforms (LLP 1077 D8): a box turned out of the screen's plane
//! or moved along z, under its parent's `perspective`, painted flat apart and
//! warped into the frame through the plane's homography — the placement
//! route canvas children take (`placed.rs`, `placement.rs`), so paint and hit
//! testing share one map. Its own children flatten into its plane, CSS's
//! initial `transform-style: flat`.
use super::*;

/// The bounding box of a rectangle under a transform.
pub(crate) fn bbox(ts: Transform, r: Rect4) -> Rect4 {
    if ts.is_identity() {
        return r;
    }
    let corners = [
        (r.0, r.1),
        (r.0 + r.2, r.1),
        (r.0, r.1 + r.3),
        (r.0 + r.2, r.1 + r.3),
    ];
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (cx, cy) in corners {
        let mut p = Point::from_xy(cx, cy);
        ts.map_point(&mut p);
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    (x0, y0, x1 - x0, y1 - y0)
}

pub(crate) fn intersect(a: Rect4, b: Rect4) -> Rect4 {
    let x0 = a.0.max(b.0);
    let y0 = a.1.max(b.1);
    let x1 = (a.0 + a.2).min(b.0 + b.2);
    let y1 = (a.1 + a.3).min(b.1 + b.3);
    (x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

/// Exact 2D affine inverse in `f64`, matching `is_singular_affine`'s zero-determinant
/// rule without tiny-skia's `invert()` cutoff (CSS Transforms 1 §6).
pub(crate) fn inverse_affine(ts: Transform) -> Option<Transform> {
    let [a, b, c, d, e, f] = [ts.sx, ts.ky, ts.kx, ts.sy, ts.tx, ts.ty].map(f64::from);
    let det = a * d - b * c;
    if !ts.is_finite() || det == 0.0 || !det.is_finite() {
        return None;
    }
    let inv = 1.0 / det;
    let out = Transform::from_row(
        (d * inv) as f32,
        (-b * inv) as f32,
        (-c * inv) as f32,
        (a * inv) as f32,
        ((c * f - d * e) * inv) as f32,
        ((b * e - a * f) * inv) as f32,
    );
    out.is_finite().then_some(out)
}

/// Whether `ts` has a zero or non-finite determinant or entry (CSS Transforms 1 §6).
pub(crate) fn is_singular_affine(ts: Transform) -> bool {
    let det = f64::from(ts.sx) * f64::from(ts.sy) - f64::from(ts.kx) * f64::from(ts.ky);
    det == 0.0 || !det.is_finite() || !ts.is_finite()
}

/// A 4×4 matrix, row-major, acting on column vectors.
type M4 = [[f32; 4]; 4];

fn mul(a: &M4, b: &M4) -> M4 {
    let mut out = [[0.0; 4]; 4];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}
fn translate(x: f32, y: f32, z: f32) -> M4 {
    [
        [1., 0., 0., x],
        [0., 1., 0., y],
        [0., 0., 1., z],
        [0., 0., 0., 1.],
    ]
}
fn scale(x: f32, y: f32) -> M4 {
    [
        [x, 0., 0., 0.],
        [0., y, 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ]
}
/// CSS `rotate3d()` (Transforms 2 §13): a turn of `deg` about the axis.
fn rotate(axis: [f32; 3], deg: f32) -> M4 {
    let n = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    let [x, y, z] = axis.map(|v| v / n);
    let (s, c) = deg.to_radians().sin_cos();
    let t = 1.0 - c;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y, 0.],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x, 0.],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c, 0.],
        [0., 0., 0., 1.],
    ]
}

/// `a` after `b`, two 3×3 maps row-major: what a point goes through when it
/// is mapped by `b` and then by `a`.
pub(crate) fn mul3(a: &[f32; 9], b: &[f32; 9]) -> [f32; 9] {
    let mut out = [0.0; 9];
    for i in 0..3 {
        for j in 0..3 {
            out[i * 3 + j] = (0..3).map(|k| a[i * 3 + k] * b[k * 3 + j]).sum();
        }
    }
    out
}

/// How far a box's outer shadows paint past it: left, top, right, bottom.
fn shadow_reach(node: &exact_kernel::NodeRef<'_>) -> (f32, f32, f32, f32) {
    let mut out = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for s in node.style.box_shadow.shadows().iter().filter(|s| !s.inset) {
        let r = super::shadow::shadow_outset(s.blur, s.spread);
        out.0 = out.0.max(r - s.offset.x);
        out.1 = out.1.max(r - s.offset.y);
        out.2 = out.2.max(r + s.offset.x);
        out.3 = out.3.max(r + s.offset.y);
    }
    out
}

const MAX_REACH_DEPTH: u8 = 64;

/// How far past its border box `node` paints, left, top, right, bottom: its
/// outer shadows' reach whole and, unless it clips, its descendants' painted
/// boxes — each mapped through the same 2D or 3D spatial transform painting
/// uses, and grown by its own shadows — bounded by `cap`, and whether that
/// cap cut a descendant.
#[allow(clippy::too_many_arguments)]
pub(super) fn reach(
    painter: &Painter,
    walk: &Walk<'_, '_>,
    node: &exact_kernel::NodeRef<'_>,
    rect: Rect4,
    ts: Transform,
    offset: PaintOffset,
    cap: f32,
) -> (Rect4, bool) {
    reach_depth(painter, walk, node, rect, ts, offset, cap, 0)
}

#[allow(clippy::too_many_arguments)]
fn reach_depth(
    painter: &Painter,
    walk: &Walk<'_, '_>,
    node: &exact_kernel::NodeRef<'_>,
    (x, y, w, h): Rect4,
    ts: Transform,
    offset: PaintOffset,
    cap: f32,
    depth: u8,
) -> (Rect4, bool) {
    let mut out = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let (ox, oy) = effective_overflow(node);
    if ox == Overflow::Visible && oy == Overflow::Visible {
        let mut stack: Vec<(ViewId, Transform)> = node
            .children()
            .into_iter()
            .map(|id| (id, Transform::identity()))
            .collect();
        while let Some((id, parent_acc)) = stack.pop() {
            let Some(child) = walk.scene.kernel.node(id) else {
                continue;
            };
            if child.node_type.is_svg_element() {
                continue;
            }
            let q = (walk.scene.presented)(id);
            if q.is_singular() {
                continue;
            }
            let (cx, cy, cw, ch) = paint_rect(child.frame, offset);
            let (_, _, sw, sh_h) = q.surface((cx, cy, cw, ch));
            if q.rotate_axis.is_3d() || child.style.translate_z != 0.0 {
                let child_cap =
                    (2.0 * cw.max(ch).max(64.0)).max(painter.viewport.0.max(painter.viewport.1));
                let ((cl, ct, cr, cb), _) = if depth < MAX_REACH_DEPTH {
                    reach_depth(
                        painter,
                        walk,
                        &child,
                        (cx, cy, cw, ch),
                        ts.pre_concat(parent_acc),
                        offset,
                        child_cap,
                        depth + 1,
                    )
                } else {
                    (shadow_reach(&child), false)
                };
                let island = (
                    cx - cl,
                    cy - ct,
                    cw.max(sw) + cl + cr,
                    ch.max(sh_h) + ct + cb,
                );
                let parent = painter.split_parent(walk.scene.kernel, &child);
                let hom = crate::placement::compose(
                    plane(&spatial_matrix(
                        parent,
                        &child,
                        &q,
                        (cx, cy, cw, ch),
                        offset,
                    )),
                    parent_acc,
                    0.0,
                    0.0,
                );
                if let Some((bx, by, bw, bh)) = mapped_bounds(&hom, island).or_else(|| {
                    let b = crate::placement::clipped_bounds(&hom, [[0., 0., 1.]; 2], island);
                    (b.2 > 0.0 || b.3 > 0.0).then_some(b)
                }) {
                    if [bx, by, bw, bh].into_iter().all(f32::is_finite) {
                        out.0 = out.0.max(x - bx);
                        out.1 = out.1.max(y - by);
                        out.2 = out.2.max(bx + bw - (x + w));
                        out.3 = out.3.max(by + bh - (y + h));
                    }
                }
                continue;
            }
            let sh = shadow_reach(&child);
            let child_acc = if q.moves() {
                parent_acc.pre_concat(q.node_transform(&child, (cx, cy, cw, ch)))
            } else {
                parent_acc
            };
            let (bx, by, bw, bh) = bbox(
                child_acc,
                (
                    cx - sh.0,
                    cy - sh.1,
                    cw.max(sw) + sh.0 + sh.2,
                    ch.max(sh_h) + sh.1 + sh.3,
                ),
            );
            if [bx, by, bw, bh].into_iter().all(f32::is_finite) {
                out.0 = out.0.max(x - bx);
                out.1 = out.1.max(y - by);
                out.2 = out.2.max(bx + bw - (x + w));
                out.3 = out.3.max(by + bh - (y + h));
            }
            let (cox, coy) = effective_overflow(&child);
            if child.node_type != NodeType::Svg
                && cox == Overflow::Visible
                && coy == Overflow::Visible
            {
                stack.extend(child.children().into_iter().map(|cid| (cid, child_acc)));
            }
        }
        if let Some((rx, ry, rw, rh)) = painter.kept_bounds(walk, node, ts, offset) {
            out.0 = out.0.max(x - rx);
            out.1 = out.1.max(y - ry);
            out.2 = out.2.max(rx + rw - (x + w));
            out.3 = out.3.max(ry + rh - (y + h));
        }
    }
    // Bounded: a runaway descendant must not ask for an unbounded island;
    // the box's own shadow is never cut.
    let own = shadow_reach(node);
    (
        (
            out.0.min(cap).max(own.0),
            out.1.min(cap).max(own.1),
            out.2.min(cap).max(own.2),
            out.3.min(cap).max(own.3),
        ),
        out.0 > cap || out.1 > cap || out.2 > cap || out.3 > cap,
    )
}

/// The bounds of `r`'s corners mapped through `h`; `None` when a corner is
/// behind the viewer.
pub(crate) fn mapped_bounds(h: &[f32; 9], r: Rect4) -> Option<Rect4> {
    let mut b = (
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    );
    for (px, py) in [
        (r.0, r.1),
        (r.0 + r.2, r.1),
        (r.0, r.1 + r.3),
        (r.0 + r.2, r.1 + r.3),
    ] {
        if h[6] * px + h[7] * py + h[8] <= 0.0 {
            return None;
        }
        let (mx, my) = crate::placement::map(h, px, py);
        b = (b.0.min(mx), b.1.min(my), b.2.max(mx), b.3.max(my));
    }
    Some((b.0, b.1, b.2 - b.0, b.3 - b.1))
}

pub(super) fn spatial_matrix(
    parent: Option<(NodeRef<'_>, exact_kernel::Frame)>,
    node: &exact_kernel::NodeRef<'_>,
    p: &Presented,
    (x, y, w, h): Rect4,
    offset: PaintOffset,
) -> M4 {
    let s = node.style;
    let axis = p.rotate_axis.0;
    // The box's own transform about `transform-origin`, as CSS orders
    // the individual properties: translate, rotate, scale.
    let (basis, (ox, oy)) = p.reference_box(node, (x, y, w, h));
    let (cx, cy) = (x + ox, y + oy);
    let [dx, dy, ..] = p.layout;
    let (tx, ty) = p.translate_at(basis.2, basis.3);
    let mut m = translate(cx + dx + tx, cy + dy + ty, s.translate_z);
    m = mul(&m, &rotate(axis, p.rotate));
    m = mul(&m, &scale(p.scale.0 * p.press, p.scale.1 * p.press));
    if let Some(t) = p.transform {
        let [a, b, c, d, e, f] = t.matrix.map(|v| v as f32);
        m = mul(
            &m,
            &[
                [a, c, 0., e],
                [b, d, 0., f],
                [0., 0., 1., 0.],
                [0., 0., 0., 1.],
            ],
        );
    }
    m = mul(&m, &translate(-cx, -cy, 0.0));
    // Its parent's `perspective`, about the parent's `perspective-origin`.
    if let Some((parent, frame)) = parent {
        let d = parent.style.perspective;
        if d > 0.0 {
            let (px, py, pw, ph) = paint_rect(frame, offset);
            let (pox, poy) = parent.style.rare.perspective_origin.resolve(pw, ph);
            let (ax, ay) = (px + pox, py + poy);
            let mut persp = translate(ax, ay, 0.0);
            persp = mul(
                &persp,
                &[
                    [1., 0., 0., 0.],
                    [0., 1., 0., 0.],
                    [0., 0., 1., 0.],
                    [0., 0., -1.0 / d, 1.],
                ],
            );
            persp = mul(&persp, &translate(-ax, -ay, 0.0));
            m = mul(&persp, &m);
        }
    }
    m
}

pub(crate) fn mapping(
    kernel: &Kernel,
    node: &exact_kernel::NodeRef<'_>,
    p: &Presented,
) -> [f32; 9] {
    let f = node.frame;
    let rect = (f.x, f.y, f.width, f.height);
    let parent = node.parent.and_then(|id| kernel.node(id)).map(|parent| {
        let frame = parent.frame;
        (parent, frame)
    });
    mapping_at(parent, node, p, rect, (0., 0.))
}

pub(super) fn mapping_at(
    parent: Option<(NodeRef<'_>, exact_kernel::Frame)>,
    node: &NodeRef<'_>,
    p: &Presented,
    rect: Rect4,
    offset: PaintOffset,
) -> [f32; 9] {
    if p.rotate_axis.is_3d() || node.style.translate_z != 0. {
        plane(&spatial_matrix(parent, node, p, rect, offset))
    } else {
        let transform = p.node_transform(node, rect);
        crate::placement::compose([1., 0., 0., 0., 1., 0., 0., 0., 1.], transform, 0., 0.)
    }
}

pub(super) fn plane(m: &M4) -> [f32; 9] {
    [
        m[0][0], m[0][1], m[0][3], m[1][0], m[1][1], m[1][3], m[3][0], m[3][1], m[3][3],
    ]
}

/// CSS Transforms 2 §11.1 (`backface-visibility: hidden`): a plane is
/// back-facing when the `(2, 2)` entry of the inverse accumulated 4×4 matrix
/// is negative (`cofactor(2, 2) / det < 0`), so 2D reflections stay visible.
pub(super) fn is_backface(ts: Transform, m: &M4) -> bool {
    let affine = [
        [f64::from(ts.sx), f64::from(ts.kx), 0., f64::from(ts.tx)],
        [f64::from(ts.ky), f64::from(ts.sy), 0., f64::from(ts.ty)],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    let mut acc = [[0.0f64; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            acc[r][c] = (0..4).map(|k| affine[r][k] * f64::from(m[k][c])).sum();
        }
    }
    let det3 = |r: [usize; 3], c: [usize; 3]| -> f64 {
        acc[r[0]][c[0]] * (acc[r[1]][c[1]] * acc[r[2]][c[2]] - acc[r[1]][c[2]] * acc[r[2]][c[1]])
            - acc[r[0]][c[1]]
                * (acc[r[1]][c[0]] * acc[r[2]][c[2]] - acc[r[1]][c[2]] * acc[r[2]][c[0]])
            + acc[r[0]][c[2]]
                * (acc[r[1]][c[0]] * acc[r[2]][c[1]] - acc[r[1]][c[1]] * acc[r[2]][c[0]])
    };
    let c22 = det3([0, 1, 3], [0, 1, 3]);
    let det = acc[0][2] * det3([1, 2, 3], [0, 1, 3]) - acc[1][2] * det3([0, 2, 3], [0, 1, 3])
        + acc[2][2] * c22
        - acc[3][2] * det3([0, 1, 2], [0, 1, 3]);
    if !det.is_finite() || det == 0.0 {
        return true;
    }
    (c22 / det) < 0.0
}

impl Painter {
    /// Admit only draws the recorder reproduces in a projective plane. CPU
    /// effects need the software island's viewport, SVG has unsupported inks
    /// and blends, and a nested plane may itself need a software fallback.
    fn native_plane(
        &self,
        walk: &Walk<'_, '_>,
        root: ViewId,
        matrix: [f32; 9],
        rect: Rect4,
        clamped: bool,
    ) -> Option<[f32; 9]> {
        if clamped || !matrix.iter().all(|v| v.is_finite()) {
            return None;
        }
        mapped_bounds(&matrix, rect)?;
        let inverse = crate::placement::inverse(matrix)?;
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let node = walk.scene.kernel.node(id)?;
            let s = node.style;
            // Start with boxes and ordinary text. Other content keeps its
            // existing software rendering until all of its draws are supported.
            if !matches!(
                node.node_type,
                NodeType::View | NodeType::Text | NodeType::ScrollView
            ) || !s.filter.is_none()
                || !s.backdrop_filter.is_none()
                || node.props.str(PropId::BackgroundMaterial).is_some()
                || s.rare.mask_image.gradient().is_some()
                || !s.rare.corner_shape.is_round()
                || s.background_clip == exact_kernel::BackgroundClip::Text
                || node.computed_row(StyleId::TextShadow, |s| s.text_shadow.shadow().is_some())
                || node.computed_row(StyleId::TextStrokeWidth, |s| s.text_stroke_width) > 0.0
                || s.content_transition != exact_kernel::ContentTransition::None
                || self.placements.contains_key(&id)
                || (id != root
                    && ((walk.scene.presented)(id).rotate_axis.is_3d() || s.translate_z != 0.0))
            {
                return None;
            }
            stack.extend(node.children());
        }
        Some(inverse)
    }

    /// Paint `node` through its plane's homography when it is turned or
    /// moved in space; `false` when it is not, and the caller paints it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spatial(
        &mut self,
        walk: &mut Walk<'_, '_>,
        node: &exact_kernel::NodeRef<'_>,
        p: &Presented,
        ts: Transform,
        offset: PaintOffset,
        clip: Option<Rect4>,
    ) -> bool {
        let s = node.style;
        if self.flatten == Some(node.id) || !(p.rotate_axis.is_3d() || s.translate_z != 0.0) {
            return false;
        }
        let (x, y, w, h) = paint_rect(node.frame, offset);
        if w <= 0.0 || h <= 0.0 || p.is_singular() {
            self.unpainted(walk, node);
            return true;
        }
        let parent = self.split_parent(walk.scene.kernel, node);
        let m = spatial_matrix(parent, node, p, (x, y, w, h), offset);
        // Anchor geometry probes still walk hidden backfaces to recover the transformed box.
        if !self.unculled_geometry
            && s.backface_visibility == exact_kernel::BackfaceVisibility::Hidden
            && is_backface(ts, &m)
        {
            self.unpainted(walk, node);
            return true;
        }
        let own = crate::placement::compose(plane(&m), ts, 0.0, 0.0);
        let (hit_ts, hit_clip) = walk.hit_space.unwrap_or((ts, clip));
        let mut hit_p = *p;
        hit_p.press_translate = [0.; 4];
        let hit_m = spatial_matrix(
            self.split_parent(walk.scene.kernel, node),
            node,
            &hit_p,
            (x, y, w, h),
            offset,
        );
        let hit_own = crate::placement::compose(plane(&hit_m), hit_ts, 0., 0.);
        // The island covers what the box paints past itself: its outer
        // shadows and any overflowing descendant (nothing past a clip).
        let cap = (2.0 * w.max(h).max(64.0)).max(self.viewport.0.max(self.viewport.1));
        let ((left, top, right, bottom), clamped) =
            reach(self, walk, node, (x, y, w, h), ts, offset, cap);
        let island = (x - left, y - top, w + left + right, h + top + bottom);
        let (ix, iy, iw, ih) = island;
        // Both planes map from the origin of the painted island.
        let island_origin = translate(ix, iy, 0.);
        let m = mul(&m, &island_origin);
        let plane = plane(&m);
        if let Some(inv) = self.native_plane(walk, node.id, own, island, clamped) {
            if self.backend.plane_begin(own) {
                // The software pixmap clips even glyph overhang and affine
                // descendants whose combined transforms escape `reach`.
                self.backend
                    .push_clip(&Shape::rect(island), Transform::identity());
                let flatten = self.flatten.replace(node.id);
                let mut child_walk = walk.apart();
                self.without_grid(true, |painter| {
                    painter.node_at(
                        &mut child_walk,
                        node.id,
                        Transform::identity(),
                        offset,
                        None,
                    );
                });
                self.flatten = flatten;
                self.backend.pop_clip();
                self.backend.plane_end();
                let hit_inv = crate::placement::inverse(hit_own).unwrap_or(inv);
                project(walk, child_walk, inv, clip, hit_inv, hit_clip);
                return true;
            }
        }
        let device = crate::placement::compose(plane, ts, 0.0, 0.0);
        let Some(inv) = crate::placement::inverse(device) else {
            self.unpainted(walk, node);
            return true;
        };
        let offscreen: Box<dyn Backend> = if self.unculled_geometry {
            Box::new(super::layer::Unpainted::<false>)
        } else {
            Box::new(crate::raster::Raster::transparent())
        };
        let mut painter = Painter::new(self.text.clone(), self.scale, offscreen);
        painter.dark = self.dark;
        painter.unculled_geometry = self.unculled_geometry;
        painter.symbols = self.symbols;
        painter.split = self.split.clone();
        painter.placements = self.placements.clone();
        painter.canvases = self.canvases.clone();
        painter.pixel_grid = self.pixel_grid;
        painter.grid_suspended = true;
        painter.flatten = Some(node.id);
        painter.boxless_native = self.boxless_capture(walk.scene.kernel);
        painter.lift.ghost = self.lift.ghost;
        painter.apart_pass_roots.clone_from(&self.apart_pass_roots);
        // An offscreen subtree includes the same outgoing drawings as the
        // live walk, under this plane's current placement and compositing.
        painter.stage = std::mem::take(&mut self.stage);
        painter.kept = std::mem::take(&mut self.kept);
        // Nested warps can fill the last backing pixel even when the CSS clip
        // through that pixel is fractional.
        let backing = |size: f32| {
            let scale = f64::from(self.scale);
            ((f64::from(size) * scale).ceil() / scale) as f32
        };
        painter.viewport = (backing(iw), backing(ih));
        painter
            .backend
            .begin(painter.viewport.0, painter.viewport.1, self.scale);
        let mut child_walk = walk.apart();
        painter.node_at(
            &mut child_walk,
            node.id,
            Transform::identity(),
            (offset.0 + f64::from(ix), offset.1 + f64::from(iy)),
            None,
        );
        self.stage = std::mem::take(&mut painter.stage);
        self.kept = std::mem::take(&mut painter.kept);
        self.emit_boxless_native(walk.scene.kernel, painter.boxless_native.take());
        let planes = [[0., 0., 1.]; 2];
        if let Ok(source) = painter.backend.finish() {
            if let Some((pixels, rect)) =
                crate::placement::warp_soft(&source, device, planes, self.scale, self.pixel_space())
            {
                self.backend.backing_image(Arc::new(pixels), rect);
            }
        }
        let hit_plane = self::plane(&mul(&hit_m, &island_origin));
        let hit_device = crate::placement::compose(hit_plane, hit_ts, 0., 0.);
        let hit_inv = crate::placement::inverse(hit_device).unwrap_or(inv);
        project(walk, child_walk, inv, clip, hit_inv, hit_clip);
        true
    }
}

/// Move the plane's painted boxes and hit maps into its parent's coordinates.
fn project(
    walk: &mut Walk<'_, '_>,
    child_walk: Walk<'_, '_>,
    inv: [f32; 9],
    clip: Option<Rect4>,
    hit_inv: [f32; 9],
    hit_clip: Option<Rect4>,
) {
    for b in walk.gather(child_walk) {
        let hit = project_box(b.for_hit(), hit_inv, hit_clip);
        let mut b = project_box(b, inv, clip);
        b.hit = Some(Box::new(hit.geometry()));
        walk.boxes.push(b);
    }
}

fn project_box(mut b: PaintedBox, inv: [f32; 9], clip: Option<Rect4>) -> PaintedBox {
    b.map_clips(inv);
    let planes = [[0., 0., 1.]; 2];
    // Compose nested planes and keep clips in the plane that owns them.
    let (local, local_clip, inv, planes) = match b.projective.as_deref().copied() {
        Some((inner, r, c, p)) => {
            let mid = b.clip.and_then(|m| mapped_bounds(&inner, m));
            let c = match (c, mid) {
                (Some(c), Some(m)) => Some(intersect(c, m)),
                (c, m) => c.or(m),
            };
            (r, c, mul3(&inner, &inv), p)
        }
        None => (b.rect, b.clip, inv, planes),
    };
    if let Some(map) = crate::placement::inverse(inv) {
        b.rect = crate::placement::clipped_bounds(&map, planes, local);
    }
    b.projective = Some(Box::new((inv, local, local_clip, planes)));
    b.clip = clip;
    b
}

// A painted box in a scroll container's coordinates (`presenter/reveal.rs`, `presenter/links.rs`).
impl PaintedBox {
    /// The complete mapping from this box's scroll coordinates to the viewport.
    pub(crate) fn scroll_mapping(&self) -> Option<[f32; 9]> {
        let ts = self.affine.map_or(Transform::identity(), |(ts, _)| ts);
        let affine = [ts.sx, ts.kx, ts.tx, ts.ky, ts.sy, ts.ty, 0., 0., 1.];
        match self.projective.as_deref().copied() {
            Some((inv, ..)) => Some(space::mul3(&crate::placement::inverse(inv)?, &affine)),
            None => Some(affine),
        }
    }

    pub(crate) fn scroll_rect(&self) -> Rect4 {
        self.affine.map_or_else(
            || {
                self.projective
                    .as_deref()
                    .map_or(self.rect, |&(_, rect, ..)| rect)
            },
            |(_, rect)| rect,
        )
    }

    /// Whether this box stayed axis-aligned and unscaled on the display's pixel grid.
    pub(crate) fn on_pixel_grid(&self) -> bool {
        self.projective.is_none()
            && self
                .affine
                .is_none_or(|(ts, _)| !super::grid::changes_axes(ts))
    }

    /// Bounds in a scroll container's plane, retaining the painter's depth clipping.
    pub(crate) fn scroll_bounds(&self, mapping: &[f32; 9]) -> Option<Rect4> {
        self.scroll_bounds_of(mapping, self.scroll_rect())
    }

    /// Bounds of local rectangle `rect` in a scroll container's plane.
    pub(crate) fn scroll_bounds_of(&self, mapping: &[f32; 9], rect: Rect4) -> Option<Rect4> {
        let Some(&(_, _, _, planes)) = self.projective.as_deref() else {
            return space::mapped_bounds(mapping, rect);
        };
        // Depth planes are in the projective island, after the affine transform.
        let planes = planes.map(|[x, y, z]| {
            self.affine.map_or([x, y, z], |(ts, _)| {
                [
                    x * ts.sx + y * ts.ky,
                    x * ts.kx + y * ts.sy,
                    x * ts.tx + y * ts.ty + z,
                ]
            })
        });
        let bounds = crate::placement::clipped_bounds(mapping, planes, rect);
        (bounds != (0., 0., 0., 0.)
            && [bounds.0, bounds.1, bounds.2, bounds.3]
                .iter()
                .all(|n| n.is_finite()))
        .then_some(bounds)
    }

    /// An inline run replaces the paragraph's local box while keeping its transforms.
    pub(crate) fn with_scroll_rect(mut self, rect: Rect4) -> Option<Self> {
        let hit = self.hit.take().and_then(|hit| {
            let mut b = self.clone();
            b.hit = Some(hit);
            b.for_hit()
                .with_scroll_rect(rect)
                .map(|b| Box::new(b.geometry()))
        });
        let local = if let Some((ts, local)) = self.affine.as_mut() {
            *local = rect;
            bbox(*ts, rect)
        } else {
            rect
        };
        if let Some((_, bounds, _, _)) = self.projective.as_deref_mut() {
            *bounds = local;
        }
        self.rect = rect;
        self.rect = self.scroll_bounds(&self.scroll_mapping()?)?;
        self.hit = hit;
        Some(self)
    }
}

/// @ref LLP 1083 D4 — a sticky box moves by its constraint's offset at its
/// scroller's scroll: the scroller's own, the page's for a root that does
/// not scroll itself, none for a box that only clips. Painted there, it is
/// hit there too.
pub(super) fn sticky(
    scene: &Scene<'_>,
    id: ViewId,
    offset: PaintOffset,
    grid: Option<f32>,
    scroll_grids: &[(ViewId, Option<f32>)],
) -> PaintOffset {
    let kernel = scene.kernel;
    let Some(node) = kernel
        .node(id)
        .filter(|n| n.layout_position() == exact_kernel::PositionType::Sticky)
    else {
        return offset;
    };
    let scroll_grid = sticky_owner_grid(scene, &node, scroll_grids).flatten();
    let (dx, dy) = sticky_displacement(scene, &node, grid, scroll_grid);
    (offset.0 - dx, offset.1 - dy)
}

pub(super) fn sticky_displacement(
    scene: &Scene<'_>,
    node: &NodeRef<'_>,
    grid: Option<f32>,
    scroll_grid: Option<f32>,
) -> PaintOffset {
    let kernel = scene.kernel;
    let Some((c, scroller)) = kernel
        .sticky_constraint(node.key)
        .and_then(|c| Some((c, kernel.node(c.scroller)?)))
    else {
        return (0., 0.);
    };
    let scroll = sticky_scroll(scene, &scroller, scroll_grid);
    let grid = grid.filter(|_| !grid::leaves_grid(node, &(scene.presented)(node.id)));
    let (dx, dy) = grid::sticky_shift(c, &scroller, scroll, grid);
    match grid {
        Some(s) => (
            grid::device_pixel(dx, s) / f64::from(s),
            grid::device_pixel(dy, s) / f64::from(s),
        ),
        None => (dx.into(), dy.into()),
    }
}

pub(super) fn sticky_owner_grid(
    scene: &Scene<'_>,
    node: &NodeRef<'_>,
    scroll_grids: &[(ViewId, Option<f32>)],
) -> Option<Option<f32>> {
    let scroller = scene
        .kernel
        .node(scene.kernel.sticky_constraint(node.key)?.scroller)?;
    scroll_grid(&scroller, scroll_grids)
}

pub(super) fn scroll_grid(
    scroller: &NodeRef<'_>,
    scroll_grids: &[(ViewId, Option<f32>)],
) -> Option<Option<f32>> {
    let id = if effective_overflow(scroller) == (Overflow::Visible, Overflow::Visible)
        && scroller.parent.is_none()
    {
        crate::presenter::PAGE
    } else {
        scroller.id
    };
    scroll_grids
        .iter()
        .rfind(|(owner, _)| *owner == id)
        .map(|(_, grid)| *grid)
}

pub(super) fn sticky_scroll(
    scene: &Scene<'_>,
    scroller: &NodeRef<'_>,
    grid: Option<f32>,
) -> (f32, f32) {
    let scroll = if effective_overflow(scroller) != (Overflow::Visible, Overflow::Visible) {
        scene
            .scroll
            .get(&scroller.id)
            .copied()
            .unwrap_or((0.0, 0.0))
    } else if scroller.parent.is_none() {
        scene.page
    } else {
        (0.0, 0.0)
    };
    let (x, y) = grid::scroll_offset(scroll, grid);
    (x as f32, y as f32)
}

pub(crate) fn content_size_for(node: &NodeRef<'_>, kernel: &Kernel) -> (f32, f32) {
    let (_, _, w, h) = content_extent_with(
        node,
        kernel,
        &|id| {
            kernel
                .node(id)
                .map_or(Presented::IDENTITY, |n| Presented::from_node(&n))
        },
        &Default::default(),
    );
    (w, h)
}

#[cfg(test)]
pub(crate) fn content_size_with(
    node: &NodeRef<'_>,
    kernel: &Kernel,
    presented: &dyn Fn(ViewId) -> Presented,
    transformed_presented: &std::collections::BTreeSet<ViewId>,
) -> (f32, f32) {
    let (_, _, w, h) = content_extent_with(node, kernel, presented, transformed_presented);
    (w, h)
}

fn overflow_child(kernel: &Kernel, parent: ViewId, id: ViewId) -> Option<NodeRef<'_>> {
    let child = kernel.node_unblocked(id)?;
    (child.style.display != exact_kernel::Display::None
        && (child.layout_position() != exact_kernel::PositionType::Fixed
            || child.fixed_containing_block()
                == Some(exact_kernel::FixedContainingBlock::Ancestor(parent))))
    .then_some(child)
}

/// Scrollable overflow `(min_x, min_y, w, h)` of a scroller with a transformed
/// descendant, as [`content_extent_with`] gives it (CSS Overflow 3 §2.2,
/// Transforms 1 §2–3). A box's border box and what it holds reach its
/// containing block through the box's own transform. As in Chromium, mapped
/// bounds with no area add nothing, nor do a scroller child's that lie wholly
/// before the scroll origin; an in-flow child also adds its margin box as laid
/// out, signed margins included, and the end padding.
fn transformed_overflow(
    root: &NodeRef<'_>,
    kernel: &Kernel,
    presented: &dyn Fn(ViewId) -> Presented,
) -> (f32, f32, f32, f32) {
    let edges = |f: exact_kernel::Frame| [f.x, f.y, f.x + f.width, f.y + f.height];
    // `bounds` holds the box's border box and its descendants' mapped bounds;
    // with nothing scaled below, the kernel's `content` stands for the latter.
    let map_box = |n: &NodeRef<'_>, p: &Presented, bounds: &mut [f32; 4], scaled_below: bool| {
        let (ox, oy) = effective_overflow(n);
        if !scaled_below {
            if ox == Overflow::Visible {
                bounds[2] = bounds[2].max(n.frame.x + n.content.0);
            }
            if oy == Overflow::Visible {
                bounds[3] = bounds[3].max(n.frame.y + n.content.1);
            }
        }
        let (bw, bh) = (bounds[2] - bounds[0], bounds[3] - bounds[1]);
        let after = space::mapped_bounds(
            &space::mapping(kernel, n, p),
            (bounds[0], bounds[1], bw, bh),
        )
        .filter(|&(x, y, w, h)| [x, y, w, h].into_iter().all(f32::is_finite) && w > 0.0 && h > 0.0)
        .map(|(x, y, w, h)| [x, y, x + w, y + h]);
        (after, scaled_below || p.moves())
    };
    let f = root.frame;
    // `(id, cb_index, accumulated_bounds, scaled_below)` in parent-before-child order.
    let mut nodes = vec![(root.id, 0usize, edges(f), false)];
    if root.node_type != NodeType::Svg {
        let rfcb = root.is_fixed_containing_block() || kernel.host_block(root.id).is_some();
        let racb = rfcb
            || root.layout_position() != exact_kernel::PositionType::Static
            || root.parent.is_none();
        // `(nodes_idx, fixed_cb, abs_cb, clipped_both)` along the active DOM path.
        let mut path = vec![(0usize, rfcb, racb, false)];
        let mut stack: Vec<Option<ViewId>> = root.children().into_iter().rev().map(Some).collect();
        while let Some(step) = stack.pop() {
            let Some(id) = step else {
                path.pop();
                continue;
            };
            let Some(c) = kernel.node_unblocked(id) else {
                continue;
            };
            if c.node_type.is_svg_element()
                || c.style.display == exact_kernel::Display::None
                || kernel
                    .arena()
                    .resolve(c.key)
                    .is_some_and(|s| kernel.arena().flags(s).has(exact_kernel::NodeFlags::HIDDEN))
            {
                continue;
            }
            let pos = c.layout_position();
            let Some(cb_anc) = (match pos {
                exact_kernel::PositionType::Fixed => path.iter().rposition(|a| a.1),
                exact_kernel::PositionType::Absolute => path.iter().rposition(|a| a.2),
                _ => Some(path.len() - 1),
            }) else {
                continue;
            };
            let (cb_idx, cb_clipped) = (path[cb_anc].0, path[cb_anc].3);
            let (ox, oy) = effective_overflow(&c);
            let clipped = cb_clipped || (ox != Overflow::Visible && oy != Overflow::Visible);
            let idx = if cb_clipped {
                usize::MAX
            } else {
                debug_assert!(cb_idx < nodes.len());
                nodes.push((id, cb_idx, edges(c.frame), false));
                nodes.len() - 1
            };
            let children = if c.node_type == NodeType::Svg {
                Vec::new()
            } else {
                c.children()
            };
            if children.is_empty() {
                continue;
            }
            let fcb = c.is_fixed_containing_block();
            let acb = fcb || pos != exact_kernel::PositionType::Static;
            let esc = |own: bool, sel: fn(&(usize, bool, bool, bool)) -> bool| {
                !own && path.iter().rev().find(|a| sel(a)).is_some_and(|a| !a.3)
            };
            if clipped && !esc(fcb, |a| a.1) && !esc(acb, |a| a.2) {
                continue;
            }
            path.push((idx, fcb, acb, clipped));
            stack.push(None);
            stack.extend(children.into_iter().rev().map(Some));
        }
        debug_assert_eq!(path.len(), 1);
    }
    let (pl, pt, pr, pb) = kernel.layout_padding(root.key).unwrap_or_default();
    let [rev_x, rev_y] = root.content_reversed();
    let port = kernel.laid_out_scrollport(root.key).unwrap_or(f);
    // Wholly before the scroll origin on either axis: no scroll position shows it.
    let unreachable = |r: &[f32; 4]| {
        (if rev_x {
            r[0] >= port.x + port.width
        } else {
            r[2] <= port.x
        }) || (if rev_y {
            r[1] >= port.y + port.height
        } else {
            r[3] <= port.y
        })
    };
    // On an axis that flows from its end, how far before the port's start the
    // content reaches (`min_x`, `min_y`); on the other axes, measure from the
    // padding box's start.
    let (mut min_x, mut min_y, mut size) = (0.0f32, 0.0f32, (port.width, port.height));
    let mut reach = |r: [f32; 4]| {
        if rev_x {
            min_x = min_x.min(r[0] - port.x);
        } else {
            size.0 = size.0.max(r[2] - port.x);
        }
        if rev_y {
            min_y = min_y.min(r[1] - port.y);
        } else {
            size.1 = size.1.max(r[3] - port.y);
        }
    };
    for i in (1..nodes.len()).rev() {
        let (id, cb, mut bounds, scaled_below) = nodes[i];
        let c = kernel.node(id).expect("visited node stays live");
        let mut p = presented(id);
        p.press = 1.;
        p.press_translate = [0.; 4];
        // An Arrange preview moves the wrapper's pixels only (LLP 1041 §8.25).
        if c.props.get(PropId::ListItemKey).is_some() {
            p.translate = (0., 0.);
            p.translate_percent = (0., 0.);
        }
        let (after, scaled) = map_box(&c, &p, &mut bounds, scaled_below);
        if cb == 0 {
            if !c.layout_position().is_out_of_flow() {
                let [mt, mr, mb, ml] = kernel.resolved_margins(c.key).unwrap_or([0.; 4]);
                let b = edges(c.frame);
                reach([
                    b[0] - ml - pl,
                    b[1] - mt - pt,
                    b[2] + mr + pr,
                    b[3] + mb + pb,
                ]);
            }
            if let Some(r) = after.filter(|r| !unreachable(r)) {
                reach(r);
            }
            continue;
        }
        nodes[cb].3 |= scaled;
        // Only mapped bounds pass through an ancestor's transform; a
        // wrapper never shears a descendant's layout box.
        let Some(r) = after else {
            continue;
        };
        let cn = kernel.node(nodes[cb].0).expect("cb node stays live");
        let ((cx, cy), cb_b) = (effective_overflow(&cn), edges(cn.frame));
        if (cx != Overflow::Visible && (r[2] <= cb_b[0] || r[0] >= cb_b[2]))
            || (cy != Overflow::Visible && (r[3] <= cb_b[1] || r[1] >= cb_b[3]))
        {
            continue;
        }
        if cx == Overflow::Visible {
            nodes[cb].2[0] = nodes[cb].2[0].min(r[0]);
            nodes[cb].2[2] = nodes[cb].2[2].max(r[2]);
        }
        if cy == Overflow::Visible {
            nodes[cb].2[1] = nodes[cb].2[1].min(r[1]);
            nodes[cb].2[3] = nodes[cb].2[3].max(r[3]);
        }
    }
    (min_x, min_y, size.0, size.1)
}

pub(crate) fn content_extent_with(
    node: &NodeRef<'_>,
    kernel: &Kernel,
    presented: &dyn Fn(ViewId) -> Presented,
    transformed_presented: &std::collections::BTreeSet<ViewId>,
) -> (f32, f32, f32, f32) {
    // An unrelated swipe indicator does not make every scroller search its subtree.
    let transformed = kernel.has_scroll_transform_descendant(node.key)
        || transformed_presented.iter().any(|&id| {
            std::iter::successors(kernel.node(id).and_then(|n| n.parent), |&p| {
                kernel.node(p)?.parent
            })
            .any(|p| kernel.node(p).is_some_and(|a| a.key == node.key))
        });
    let (pl, pt, pr, pb) = kernel.layout_padding(node.key).unwrap_or_default();
    let [rev_x, rev_y] = node.content_reversed();
    let port = kernel.laid_out_scrollport(node.key).unwrap_or(node.frame);
    let [client_width, client_height] = [port.width, port.height];
    let layout_edges = |client: f32, content: f32, reversed| {
        if reversed {
            ((client - content).min(0.), client)
        } else {
            (0., client.max(content))
        }
    };
    let (layout_x, layout_w) = layout_edges(client_width, node.content.0, rev_x);
    let (layout_y, layout_h) = layout_edges(client_height, node.content.1, rev_y);
    if !transformed {
        let (mut min_x, mut min_y) = (layout_x, layout_y);
        let mut size = (layout_w, layout_h);
        for id in node.children() {
            if let Some(c) = overflow_child(kernel, node.id, id) {
                let out_of_flow = c.layout_position().is_out_of_flow();
                let (l, t, r, b) = if out_of_flow {
                    (0.0, 0.0, 0.0, 0.0)
                } else {
                    (pl, pt, pr, pb)
                };
                let cx = c.frame.x - port.x;
                let cy = c.frame.y - port.y;
                let [c_rev_x, c_rev_y] = c.content_reversed();
                let (c_ox, c_oy) = effective_overflow(&c);
                if rev_x {
                    min_x = min_x.min(cx - l);
                    if c_ox == Overflow::Visible && c.content.0 > c.frame.width {
                        if c_rev_x {
                            min_x = min_x.min(cx + c.frame.width - c.content.0 - l);
                        } else {
                            size.0 = size.0.max(cx + c.content.0 + r);
                        }
                    }
                } else {
                    size.0 = size.0.max(cx + c.frame.width + r);
                }
                if rev_y {
                    min_y = min_y.min(cy - t);
                    if c_oy == Overflow::Visible && c.content.1 > c.frame.height {
                        if c_rev_y {
                            min_y = min_y.min(cy + c.frame.height - c.content.1 - t);
                        } else {
                            size.1 = size.1.max(cy + c.content.1 + b);
                        }
                    }
                } else {
                    size.1 = size.1.max(cy + c.frame.height + b);
                }
            }
        }
        return (min_x, min_y, size.0, size.1);
    }
    transformed_overflow(node, kernel, presented)
}

impl PaintedBox {
    pub(super) fn clip_within(&mut self, clip: Option<Rect4>, field_clip: super::grid::FieldClip) {
        self.clip = super::rows::within(self.clip, clip);
        if let Some(hit) = self.hit.as_mut() {
            hit.clip = super::rows::within(hit.clip, clip);
        }
        if let Some(fit) = self.editing_fit.as_deref_mut() {
            fit.clip_within(field_clip);
        }
    }

    pub(super) fn place_row(&mut self, dx: f32, dy: f32, fit_dx: f64) {
        let translate = |(x, y, w, h): Rect4| (x + dx, y + dy, w, h);
        let mapping = |(ts, rect): (Transform, Rect4)| (ts.post_translate(dx, dy), rect);
        let unplace = [1., 0., -dx, 0., 1., -dy, 0., 0., 1.];
        self.translate_clips(dx, dy);
        self.rect = translate(self.rect);
        self.clip = self.clip.map(translate);
        if let Some(fit) = self.editing_fit.as_deref_mut() {
            fit.translate(fit_dx);
        }
        if let Some((inv, ..)) = self.projective.as_deref_mut() {
            *inv = mul3(inv, &unplace);
        } else {
            self.affine = self.affine.map(mapping);
        }
        if let Some(hit) = &mut self.hit {
            for clip in &mut hit.shape_clips {
                clip.translate(dx, dy);
            }
            hit.rect = translate(hit.rect);
            hit.clip = hit.clip.map(translate);
            if let Some((inv, ..)) = hit.projective.as_deref_mut() {
                *inv = mul3(inv, &unplace);
            } else {
                hit.affine = hit.affine.map(mapping);
            }
            if let Some(played) = &mut hit.played {
                played.translate(dx, dy);
            }
        }
    }
}

/// CSS object-fit and object-position in the content box (LLP 1011 §4).
pub fn object_fit(
    natural: (u32, u32),
    fit: exact_kernel::ObjectFit,
    position: &exact_kernel::object::Position,
    content: crate::paint::Rect4,
    env: &exact_kernel::Env,
) -> Option<crate::paint::Rect4> {
    exact_kernel::object::placed(
        (natural.0 as f32, natural.1 as f32),
        fit,
        position,
        content,
        env,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{presenter::PainterChoice, Presenter};
    use std::{cell::Cell, path::PathBuf, time::Instant};

    #[test]
    fn unrelated_swipe_scales_do_not_walk_scroll_content() {
        let source = r#"component App
  state n = 0
  action noop
    n = n + 1
  view
    column
      list testId="port" width=120 height=120
        for row in range(1000) key=row
          view width=160 height=20
            view width=100 height=20
      list testId="other" width=120 height=120
        for row in range(1000) key=row
          view width=100 height=20 swipe=noop swipe-follow="right"
            view swipeIndicator=true width=10 height=10 scale=0.5
"#;
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(source),
            (),
            (400., 500.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let kernel = p.host().kernel();
        let node = kernel
            .node_by_key(kernel.find_by_test_id("port")[0])
            .unwrap();
        assert!(kernel.has_scale());
        assert!(!kernel.has_scroll_transform_descendant(node.key));
        let expected = (160., 20_000.);
        let reads = Cell::new(0);
        let presented = |id| {
            reads.set(reads.get() + 1);
            p.host().presented(id)
        };
        let start = Instant::now();
        for _ in 0..1000 {
            assert_eq!(
                content_size_with(&node, kernel, &presented, p.host().transformed_presented()),
                expected
            );
        }
        eprintln!("1000-row content_size, 1000 reads: {:?}", start.elapsed());
        assert_eq!(
            reads.get(),
            0,
            "the transform path must not read presentation"
        );

        // Held scales use a separate sparse set and obey the same boundary.
        let other = kernel
            .node_by_key(kernel.find_by_test_id("other")[0])
            .unwrap()
            .id;
        let port = node.id;
        for id in [other, port] {
            let held = p
                .host_mut()
                .hold_begin(id, exact_motion::Property::Scale, 0.)
                .unwrap()
                .unwrap();
            p.host_mut()
                .hold_update(held.token, exact_motion::Value::new(2., 0.5), 0.)
                .unwrap();
            // The hold must reach the presented-scale set, or this section tests nothing.
            assert!(p.host().transformed_presented().contains(&id));
            let kernel = p.host().kernel();
            let node = kernel.node(port).unwrap();
            assert_eq!(
                content_size_with(
                    &node,
                    kernel,
                    &|_| panic!("an unrelated or own scale must not enter the transform path"),
                    p.host().transformed_presented(),
                ),
                expected
            );
            p.host_mut()
                .hold_end(held.token, exact_motion::HoldEnd::Cancel, 0.)
                .unwrap();
        }
    }
}
