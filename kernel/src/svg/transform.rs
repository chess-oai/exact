//! Transforms on SVG elements: the `transform` list (CSS's grammar and
//! SVG's attribute grammar), `transform-origin`, and 2-D affine arithmetic.
//!
//! @ref LLP 1055.000 D5; CSS Transforms 1 §7 (functions), §6 (the
//! transform-origin sandwich), CSS Transforms 2 §6.1 (the individual
//! properties first); SVG 2 §8.5 (the attribute grammar: unitless numbers,
//! commas, `rotate(a cx cy)`)

use crate::style::Dimension;

/// An affine `[a, b, c, d, e, f]`: x' = a·x + c·y + e, y' = b·x + d·y + f,
/// as SVG's `matrix()` and Core Graphics' `CGAffineTransform` write it.
pub type Affine = [f32; 6];

/// The identity.
pub const IDENTITY: Affine = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `a · b`: apply `b`, then `a`.
pub fn mul(a: Affine, b: Affine) -> Affine {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

/// The inverse, or `None` when singular or non-finite in `f32`.
pub fn invert(m: Affine) -> Option<Affine> {
    let m = m.map(f64::from);
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 || !det.is_finite() {
        return None;
    }
    let i = 1.0 / det;
    let inv = [
        (m[3] * i) as f32,
        (-m[1] * i) as f32,
        (-m[2] * i) as f32,
        (m[0] * i) as f32,
        ((m[2] * m[5] - m[3] * m[4]) * i) as f32,
        ((m[1] * m[4] - m[0] * m[5]) * i) as f32,
    ];
    inv.iter().all(|v| v.is_finite()).then_some(inv)
}

/// A point through `m`.
pub fn apply(m: Affine, (x, y): (f32, f32)) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// A translation.
pub fn translate(x: f32, y: f32) -> Affine {
    [1.0, 0.0, 0.0, 1.0, x, y]
}

/// A scale.
pub fn scale(x: f32, y: f32) -> Affine {
    [x, 0.0, 0.0, y, 0.0, 0.0]
}

/// `(sin(deg°), cos(deg°))` with exact values at quarter turns (`0°`, `90°`,
/// `180°`, `270°` mod 360°), avoiding `cos(90°) ≈ 6.12e-17` giving an edge-on
/// 3D rotation positive width.
fn sin_cos_deg(deg: f64) -> (f64, f64) {
    let r = deg.rem_euclid(360.0);
    if r == 0.0 {
        (0.0, 1.0)
    } else if r == 90.0 {
        (1.0, 0.0)
    } else if r == 180.0 {
        (0.0, -1.0)
    } else if r == 270.0 {
        (-1.0, 0.0)
    } else {
        deg.to_radians().sin_cos()
    }
}

/// A rotation by `deg` degrees, clockwise in SVG's y-down space.
pub fn rotate(deg: f32) -> Affine {
    let (s, c) = sin_cos_deg(f64::from(deg));
    [c as f32, s as f32, -s as f32, c as f32, 0.0, 0.0]
}

/// Whether `m` is the identity.
pub fn is_identity(m: Affine) -> bool {
    m == IDENTITY
}

/// `a · b` in `f64`: apply `b`, then `a`.
pub fn mul_f64(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ]
}

/// Whether `m` is non-invertible or non-finite (CSS Transforms 1 §6).
pub fn is_singular_matrix(m: [f64; 6]) -> bool {
    let d = m[0] * m[3] - m[1] * m[2];
    d == 0.0 || !d.is_finite() || m.iter().any(|v| !v.is_finite())
}

/// Composed 2D box transform (`T(origin) · translate · rotate · scale · transform · T(−origin)`)
/// and carried factor singularity (CSS Transforms 1 §6, 2 §6.1; LLP 1055.000 D5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxTransform {
    /// `[a, b, c, d, e, f]`: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
    pub matrix: [f64; 6],
    /// Non-invertible factor or product.
    pub singular: bool,
}

/// Composed box transform on the `z = 0` plane, preserving `z'` for parent
/// `perspective` projection (CSS Transforms 2 §3.1):
/// `x' = matrix[0]·x + matrix[2]·y + matrix[4]`,
/// `y' = matrix[1]·x + matrix[3]·y + matrix[5]`,
/// `z' = z[0]·x + z[1]·y + z[2]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ProjectedBoxTransform {
    pub(crate) matrix: [f64; 6],
    pub(crate) z: [f64; 3],
    pub(crate) singular: bool,
}

/// A box's 2D transform in border-box space against `reference` (`transform-box`, CSS Transforms 1 §5).
pub fn box_transform(style: &crate::StyleProps, reference: (f32, f32, f32, f32)) -> BoxTransform {
    box_transform_parts(style, reference, true)
}

/// Composed 2D box transform, omitting `style.transform` when `include_list` is
/// `false` (for SVG child elements, whose `transform` belongs to their SVG scene).
pub(crate) fn box_transform_parts(
    style: &crate::StyleProps,
    reference: (f32, f32, f32, f32),
    include_list: bool,
) -> BoxTransform {
    let t = compose_box_transform(style, reference, include_list, false);
    BoxTransform {
        matrix: t.matrix,
        singular: t.singular,
    }
}

/// Like [`box_transform_parts`], preserving individual 3D `rotate` and
/// `translate_z` in CSS drawing order (`translate · rotate · scale · transform`).
pub(crate) fn projected_box_transform_parts(
    style: &crate::StyleProps,
    reference: (f32, f32, f32, f32),
    include_list: bool,
) -> ProjectedBoxTransform {
    compose_box_transform(style, reference, include_list, true)
}

fn compose_box_transform(
    style: &crate::StyleProps,
    reference: (f32, f32, f32, f32),
    include_list: bool,
    project_3d: bool,
) -> ProjectedBoxTransform {
    use exact_motion::rotation;
    let ((ox, oy), (_, _, rw, rh)) = (style.transform_origin.point(reference), reference);
    let (ox, oy) = (f64::from(ox), f64::from(oy));
    let is_3d = style.rotate_axis.is_3d();
    let ([r00, r10, r01, r11], [r20, r21]) = if is_3d && project_3d {
        let [ax, ay, az] = style.rotate_axis.0.map(f64::from);
        let max = ax.abs().max(ay.abs()).max(az.abs());
        let (ux, uy, uz) = if max > 0.0 && max.is_finite() {
            let (nx, ny, nz) = (ax / max, ay / max, az / max);
            let len = (nx * nx + ny * ny + nz * nz).sqrt();
            (nx / len, ny / len, nz / len)
        } else {
            (0.0, 0.0, 1.0)
        };
        let (sin, cos) = sin_cos_deg(f64::from(style.rotate));
        let t = 1.0 - cos;
        (
            [
                t * ux * ux + cos,
                t * ux * uy + sin * uz,
                t * ux * uy - sin * uz,
                t * uy * uy + cos,
            ],
            [t * ux * uz - sin * uy, t * uy * uz + sin * ux],
        )
    } else {
        let turn = if is_3d {
            0.0
        } else {
            rotation::presented(rotation::value(
                f64::from(style.rotate),
                style.rotate_axis.0.map(f64::from),
            ))
            .x
        };
        let (sin, cos) = sin_cos_deg(turn);
        ([cos, sin, -sin, cos], [0.0, 0.0])
    };
    let s = style.scale;
    let (sx, sy) = (f64::from(s.x), f64::from(s.y));
    let (t, tp) = (style.translate, style.translate_percent);
    let tx = f64::from(t.x) + f64::from(tp.x) / 100.0 * f64::from(rw);
    let ty = f64::from(t.y) + f64::from(tp.y) / 100.0 * f64::from(rh);
    let tz = if project_3d {
        f64::from(style.translate_z)
    } else {
        0.0
    };
    let r = [r00 * sx, r10 * sx, r01 * sy, r11 * sy, tx, ty];
    let (z_sx, z_sy) = (r20 * sx, r21 * sy);
    let ([a, b, c, d, qx, qy], (zx, zy, zq), list_singular) = if include_list {
        let list_m = style.transform.matrix_f64();
        let [ma, mb, mc, md, mtx, mty] = list_m;
        (
            mul_f64(r, list_m),
            (
                z_sx * ma + z_sy * mb,
                z_sx * mc + z_sy * md,
                z_sx * mtx + z_sy * mty + tz,
            ),
            style.transform.is_singular(),
        )
    } else {
        (r, (z_sx, z_sy, tz), false)
    };
    let matrix = [
        a,
        b,
        c,
        d,
        ox + qx - a * ox - c * oy,
        oy + qy - b * ox - d * oy,
    ];
    let z = [zx, zy, zq - zx * ox - zy * oy];
    // A 3D rotation stays invertible in 3D even when its XY projection drops
    // rank (for example `rotate: 1 1 0 90deg`, whose shifted corners still form
    // a non-empty 2D bounding box); singularity there comes from scale, the 2D
    // list, or non-finite entries.
    let singular = if is_3d && project_3d {
        sx == 0.0
            || sy == 0.0
            || list_singular
            || !r.iter().all(|v| v.is_finite())
            || !matrix.iter().all(|v| v.is_finite())
            || !z.iter().all(|v| v.is_finite())
    } else {
        is_singular_matrix(r)
            || list_singular
            || is_singular_matrix(matrix)
            || !z.iter().all(|v| v.is_finite())
    };
    ProjectedBoxTransform {
        matrix,
        z,
        singular,
    }
}

/// One transform function.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransformFn {
    /// `matrix(a, b, c, d, e, f)`.
    Matrix(Affine),
    /// `translate(x, y)`, `translateX`, `translateY`.
    Translate(f32, f32),
    /// `scale(x, y)`, `scaleX`, `scaleY`.
    Scale(f32, f32),
    /// `rotate(a)` in degrees, or SVG's `rotate(a cx cy)`.
    Rotate(f32, f32, f32),
    /// `skewX(a)`, in degrees.
    SkewX(f32),
    /// `skewY(a)`, in degrees.
    SkewY(f32),
    /// `skew(ax, ay)`, in degrees.
    Skew(f32, f32),
}

impl TransformFn {
    /// The function's matrix.
    pub fn matrix(&self) -> Affine {
        match *self {
            TransformFn::Rotate(a, cx, cy) if cx != 0.0 || cy != 0.0 => {
                mul(translate(cx, cy), mul(rotate(a), translate(-cx, -cy)))
            }
            _ => self.matrix_f64().map(|v| v as f32),
        }
    }
    /// The function's matrix in `f64`, avoiding intermediate `f32` rounding.
    pub fn matrix_f64(&self) -> [f64; 6] {
        let t = |d: f32| f64::from(d).to_radians().tan();
        match *self {
            TransformFn::Matrix(m) => m.map(f64::from),
            TransformFn::Translate(x, y) => [1.0, 0.0, 0.0, 1.0, x.into(), y.into()],
            TransformFn::Scale(x, y) => [x.into(), 0.0, 0.0, y.into(), 0.0, 0.0],
            TransformFn::Rotate(a, cx, cy) => {
                let ((s, c), cx, cy) = (sin_cos_deg(f64::from(a)), f64::from(cx), f64::from(cy));
                [c, s, -s, c, cx - c * cx + s * cy, cy - s * cx - c * cy]
            }
            TransformFn::SkewX(ax) => [1.0, 0.0, t(ax), 1.0, 0.0, 0.0],
            TransformFn::SkewY(ay) => [1.0, t(ay), 0.0, 1.0, 0.0, 0.0],
            TransformFn::Skew(ax, ay) => [1.0, t(ay), t(ax), 1.0, 0.0, 0.0],
        }
    }

    /// Whether this function is non-invertible (CSS Transforms 1 §6).
    pub fn is_singular(&self) -> bool {
        if let TransformFn::Skew(ax, ay) = *self {
            let (ax, ay) = (f64::from(ax), f64::from(ay));
            // det = 1 - tan(ax)·tan(ay) = cos(ax + ay) / (cos(ax)·cos(ay)) holds only when
            // neither cosine is zero; a finite single-axis shear has determinant 1.
            if ax.rem_euclid(180.0) != 90.0
                && ay.rem_euclid(180.0) != 90.0
                && (ax + ay).rem_euclid(180.0) == 90.0
            {
                return true;
            }
        }
        is_singular_matrix(self.matrix_f64())
    }
}

/// CSS 2D `transform` list (`none` is empty).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TransformList(pub Vec<TransformFn>);

impl TransformList {
    /// Most functions a list may carry.
    pub const MAX: usize = 32;

    /// CSS's grammar (`rotate(45deg) translate(10px, 5px)`) or SVG's
    /// attribute grammar (`rotate(45 10 10), translate(10 5)`): numbers
    /// with or without units, separated by commas and/or whitespace;
    /// functions separated by whitespace and/or commas. Translations take
    /// user units or `px`; angles `deg` (or unitless), `rad`, `grad`,
    /// `turn`. Percentages in `translate` are refused.
    pub fn parse(css: &str) -> Option<TransformList> {
        let t = css.trim();
        if t.eq_ignore_ascii_case("none") || t.is_empty() {
            return Some(TransformList::default());
        }
        let mut out = Vec::new();
        let mut rest = t;
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
            if rest.is_empty() {
                break;
            }
            let open = rest.find('(')?;
            let name = rest[..open].trim();
            let close = rest[open..].find(')')? + open;
            let args: Vec<&str> = rest[open + 1..close]
                .split(|c: char| c == ',' || c.is_ascii_whitespace())
                .filter(|a| !a.is_empty())
                .collect();
            out.push(function(name, &args)?);
            rest = &rest[close + 1..];
            if out.len() > Self::MAX {
                return None;
            }
        }
        Some(TransformList(out))
    }

    /// The list in CSS's grammar, which the web host emits as the CSS
    /// property (SVG's `rotate(a cx cy)` becomes its three CSS functions).
    pub fn css(&self) -> String {
        if self.0.is_empty() {
            return "none".into();
        }
        let n = |v: f32| exact_num::Shortest(v as f64).to_string();
        let parts: Vec<String> = self
            .0
            .iter()
            .map(|f| match *f {
                TransformFn::Matrix(m) => format!(
                    "matrix({}, {}, {}, {}, {}, {})",
                    n(m[0]),
                    n(m[1]),
                    n(m[2]),
                    n(m[3]),
                    n(m[4]),
                    n(m[5])
                ),
                TransformFn::Translate(x, y) => format!("translate({}px, {}px)", n(x), n(y)),
                TransformFn::Scale(x, y) => format!("scale({}, {})", n(x), n(y)),
                TransformFn::Rotate(a, 0.0, 0.0) => format!("rotate({}deg)", n(a)),
                TransformFn::Rotate(a, cx, cy) => format!(
                    "translate({}px, {}px) rotate({}deg) translate({}px, {}px)",
                    n(cx),
                    n(cy),
                    n(a),
                    n(-cx),
                    n(-cy)
                ),
                TransformFn::SkewX(ax) => format!("skewX({}deg)", n(ax)),
                TransformFn::SkewY(ay) => format!("skewY({}deg)", n(ay)),
                TransformFn::Skew(ax, ay) => format!("skew({}deg, {}deg)", n(ax), n(ay)),
            })
            .collect();
        parts.join(" ")
    }

    /// The list's matrix: the functions multiplied left to right.
    pub fn matrix(&self) -> Affine {
        self.0.iter().fold(IDENTITY, |m, f| mul(m, f.matrix()))
    }

    /// The list's matrix in `f64`, avoiding intermediate `f32` rounding.
    pub fn matrix_f64(&self) -> [f64; 6] {
        self.0.iter().fold([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], |a, f| {
            mul_f64(a, f.matrix_f64())
        })
    }

    /// Whether any factor or the composed matrix is non-invertible (CSS Transforms 1 §6).
    pub fn is_singular(&self) -> bool {
        self.0.iter().any(TransformFn::is_singular) || is_singular_matrix(self.matrix_f64())
    }

    /// Whether every number is finite.
    pub fn is_finite(&self) -> bool {
        self.matrix().iter().all(|v| v.is_finite())
    }

    /// As an `exact-motion` [`exact_motion::TransformValue`], preserving CSS
    /// Transforms 1 §10.1 primitive distinctions (`skewX`, `skewY`, `skew`).
    /// SVG's 3-argument `rotate(a cx cy)` expands to its three CSS functions,
    /// matching [`TransformList::css`].
    pub fn to_motion(&self) -> exact_motion::TransformValue {
        use exact_motion::TransformFn as M;
        let mut out = Vec::with_capacity(self.0.len());
        for f in &self.0 {
            match *f {
                TransformFn::Matrix(m) => out.push(M::Matrix(m.map(f64::from))),
                TransformFn::Translate(x, y) => out.push(M::Translate(f64::from(x), f64::from(y))),
                TransformFn::Scale(x, y) => out.push(M::Scale(f64::from(x), f64::from(y))),
                TransformFn::Rotate(a, 0.0, 0.0) => out.push(M::Rotate(f64::from(a))),
                TransformFn::Rotate(a, cx, cy) => {
                    let (cx, cy) = (f64::from(cx), f64::from(cy));
                    out.push(M::Translate(cx, cy));
                    out.push(M::Rotate(f64::from(a)));
                    out.push(M::Translate(-cx, -cy));
                }
                TransformFn::SkewX(ax) => out.push(M::SkewX(f64::from(ax))),
                TransformFn::SkewY(ay) => out.push(M::SkewY(f64::from(ay))),
                TransformFn::Skew(ax, ay) => out.push(M::Skew(f64::from(ax), f64::from(ay))),
            }
        }
        exact_motion::TransformValue(out)
    }
}

fn function(name: &str, args: &[&str]) -> Option<TransformFn> {
    let len = |a: &str| length(a);
    let num = |a: &str| number(a);
    let ang = |a: &str| angle(a);
    Some(match (name.to_ascii_lowercase().as_str(), args.len()) {
        ("matrix", 6) => {
            let mut m = [0.0; 6];
            for (i, a) in args.iter().enumerate() {
                m[i] = num(a)?;
            }
            TransformFn::Matrix(m)
        }
        ("translate", 1) => TransformFn::Translate(len(args[0])?, 0.0),
        ("translate", 2) => TransformFn::Translate(len(args[0])?, len(args[1])?),
        ("translatex", 1) => TransformFn::Translate(len(args[0])?, 0.0),
        ("translatey", 1) => TransformFn::Translate(0.0, len(args[0])?),
        ("scale", 1) => {
            let s = num(args[0])?;
            TransformFn::Scale(s, s)
        }
        ("scale", 2) => TransformFn::Scale(num(args[0])?, num(args[1])?),
        ("scalex", 1) => TransformFn::Scale(num(args[0])?, 1.0),
        ("scaley", 1) => TransformFn::Scale(1.0, num(args[0])?),
        ("rotate", 1) => TransformFn::Rotate(ang(args[0])?, 0.0, 0.0),
        ("rotate", 3) => TransformFn::Rotate(ang(args[0])?, num(args[1])?, num(args[2])?),
        ("skewx", 1) => TransformFn::SkewX(ang(args[0])?),
        ("skewy", 1) => TransformFn::SkewY(ang(args[0])?),
        ("skew", 1) => TransformFn::Skew(ang(args[0])?, 0.0),
        ("skew", 2) => TransformFn::Skew(ang(args[0])?, ang(args[1])?),
        _ => return None,
    })
}

fn number(text: &str) -> Option<f32> {
    let v = exact_num::parse_f64(text.trim()).ok()? as f32;
    v.is_finite().then_some(v)
}

/// `text` without the unit `unit`, which CSS matches in any ASCII case.
pub fn strip_unit<'a>(text: &'a str, unit: &str) -> Option<&'a str> {
    let at = text.len().checked_sub(unit.len())?;
    text.get(at..)?
        .eq_ignore_ascii_case(unit)
        .then(|| &text[..at])
}

fn length(text: &str) -> Option<f32> {
    number(strip_unit(text, "px").unwrap_or(text))
}

fn angle(text: &str) -> Option<f32> {
    let (n, scale) = if let Some(n) = strip_unit(text, "deg") {
        (n, 1.0)
    } else if let Some(n) = strip_unit(text, "grad") {
        (n, 0.9)
    } else if let Some(n) = strip_unit(text, "rad") {
        (n, 180.0 / std::f32::consts::PI)
    } else if let Some(n) = strip_unit(text, "turn") {
        (n, 360.0)
    } else {
        (text, 1.0)
    };
    number(n).map(|v| v * scale)
}

/// CSS `transform-origin`: two positions (a third, `z`, must be zero).
/// Its CSS initial value is `50% 50%`; an SVG element without the row
/// takes the UA stylesheet's `0 0` ([`TransformOrigin::SVG`]).
#[derive(Debug, Clone, PartialEq)]
pub struct TransformOrigin {
    /// Horizontal: user units, or a percentage of the reference box.
    pub x: Dimension,
    /// Vertical.
    pub y: Dimension,
}

impl Default for TransformOrigin {
    fn default() -> Self {
        TransformOrigin {
            x: Dimension::Percent(50.0),
            y: Dimension::Percent(50.0),
        }
    }
}

impl TransformOrigin {
    /// The UA's origin for SVG elements.
    pub const SVG: TransformOrigin = TransformOrigin {
        x: Dimension::Points(0.0),
        y: Dimension::Points(0.0),
    };

    /// `left`/`center`/`right`, `top`/`center`/`bottom`, lengths and
    /// percentages; one value sets x (or y for `top`/`bottom`), the other
    /// centres. Keywords may come in either order.
    pub fn parse(css: &str) -> Option<TransformOrigin> {
        let words: Vec<&str> = css.split_whitespace().collect();
        let part = |w: &str| -> Option<(Dimension, Option<bool>)> {
            // (value, Some(true) = horizontal keyword, Some(false) = vertical)
            Some(match w.to_ascii_lowercase().as_str() {
                "left" => (Dimension::Percent(0.0), Some(true)),
                "right" => (Dimension::Percent(100.0), Some(true)),
                "top" => (Dimension::Percent(0.0), Some(false)),
                "bottom" => (Dimension::Percent(100.0), Some(false)),
                "center" => (Dimension::Percent(50.0), None),
                _ => (super::length::Length::parse(w)?.dimension(), None),
            })
        };
        let center = Dimension::Percent(50.0);
        match words.as_slice() {
            [a] => {
                let (v, axis) = part(a)?;
                Some(if axis == Some(false) {
                    TransformOrigin { x: center, y: v }
                } else {
                    TransformOrigin { x: v, y: center }
                })
            }
            [a, b] | [a, b, _] => {
                if let [_, _, z] = words.as_slice() {
                    if length(z)? != 0.0 {
                        return None;
                    }
                }
                let (va, aa) = part(a)?;
                let (vb, ab) = part(b)?;
                // Keywords may come in either order; a length is always x
                // then y (CSS Transforms 1 §6: `10px left` is no origin).
                let lengths = (aa.is_none() && !a.eq_ignore_ascii_case("center"))
                    || (ab.is_none() && !b.eq_ignore_ascii_case("center"));
                if lengths && (aa == Some(false) || ab == Some(true)) {
                    return None;
                }
                if aa == Some(false) || ab == Some(true) {
                    // `top left`: swapped keywords.
                    (aa != Some(true) && ab != Some(false))
                        .then_some(TransformOrigin { x: vb, y: va })
                } else {
                    Some(TransformOrigin { x: va, y: vb })
                }
            }
            _ => None,
        }
    }

    /// The value as CSS reads it.
    pub fn css(&self) -> String {
        let d = |d: Dimension| match d {
            Dimension::Percent(p) => format!("{}%", exact_num::Shortest(p as f64)),
            Dimension::Points(v) => format!("{}px", exact_num::Shortest(v as f64)),
            _ => "0px".into(),
        };
        format!("{} {}", d(self.x.clone()), d(self.y.clone()))
    }

    /// Whether both numbers are finite.
    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    /// The point in a `width` × `height` border box, from its top-left
    /// (a box's origin, LLP 1061 D6).
    pub fn resolve(&self, width: f32, height: f32) -> (f32, f32) {
        (
            resolve_length(self.x.clone(), width),
            resolve_length(self.y.clone(), height),
        )
    }

    /// Whether it is the centre, CSS's initial value for a box.
    pub fn centred(&self) -> bool {
        *self == Self::default()
    }

    /// The origin in user units, against a reference box `(x, y, w, h)`.
    pub fn point(&self, reference: (f32, f32, f32, f32)) -> (f32, f32) {
        (
            reference.0 + resolve_length(self.x.clone(), reference.2),
            reference.1 + resolve_length(self.y.clone(), reference.3),
        )
    }
}

fn resolve_length(d: Dimension, basis: f32) -> f32 {
    match d {
        Dimension::Points(v) => v,
        Dimension::Percent(p) => basis * p / 100.0,
        Dimension::Calc(p, v) => basis * p / 100.0 + v,
        _ => 0.0,
    }
}
