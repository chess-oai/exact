//! Compact binary encoder for simple static shape-only SVG scenes (`OP_SVG_SIMPLE = 0x16`).
//!
//! Covers the common UI icon/tick/waveform case (flat shape list, solid sRGB or
//! `light-dark()` fills/strokes, no groups/text/filters/clips/masks/transforms/
//! animations/dashes/markers/paint-servers) so Swift decodes typed shapes
//! directly without `JSONSerialization`, `[String: Any]` dictionaries, or
//! recursive animation/blend/digest walks on the main thread. Any scene outside
//! this subset returns `None` and falls back to the full JSON encoder.

use exact_kernel::id::{IdSet, ViewId};
use exact_kernel::motion::motion_node;
use exact_kernel::svg::scene::{Kind, Scene, ShapePaint};
use exact_kernel::svg::Seg;
use exact_kernel::{ColorValue, Cursor, Kernel, PointerEvents, PropId};
use exact_motion::Engine;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

#[inline]
fn fnv_bytes(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(FNV_PRIME);
    }
}

#[inline]
fn norm_f32(v: f32) -> f32 {
    if v.is_finite() && v != 0.0 {
        v
    } else {
        0.0
    }
}

#[inline]
fn push_var_u32(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

#[inline]
fn push_var_u64(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

#[inline]
fn push_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&norm_f32(v).to_le_bytes());
}

enum SimplePaint {
    None,
    Fixed([u8; 4]),
    LightDark([u8; 4], [u8; 4]),
}

fn simple_paint(paint: Option<&ShapePaint>) -> Option<SimplePaint> {
    let Some(paint) = paint else {
        return Some(SimplePaint::None);
    };
    if paint.server.is_some() || paint.pattern.is_some() {
        return None;
    }
    match paint.color {
        ColorValue::Profiled(_) | ColorValue::Wide(_) => return None,
        ColorValue::Role(id)
            if exact_kernel::style::roles::follows_accent(id, cfg!(target_os = "macos")) =>
        {
            return None;
        }
        _ => {}
    }
    let fold = |alpha: u8| ((alpha as f32) * paint.opacity).round() as u8;
    let color = match paint.color {
        c @ (ColorValue::Role(_) | ColorValue::Platform(_) | ColorValue::Moving(..)) => {
            ColorValue::LightDark(c.resolve(false), c.resolve(true))
        }
        c => c,
    };
    match color {
        ColorValue::Fixed(c) => Some(SimplePaint::Fixed([c.r(), c.g(), c.b(), fold(c.a())])),
        ColorValue::LightDark(l, d) => Some(SimplePaint::LightDark(
            [l.r(), l.g(), l.b(), fold(l.a())],
            [d.r(), d.g(), d.b(), fold(d.a())],
        )),
        _ => None,
    }
}

fn push_paint(out: &mut Vec<u8>, paint: &SimplePaint, digest: &mut u64) {
    match *paint {
        SimplePaint::None => {
            out.push(0);
            fnv_bytes(digest, &[0]);
        }
        SimplePaint::Fixed(rgba) => {
            out.push(1);
            out.extend_from_slice(&rgba);
            fnv_bytes(digest, &[1, rgba[0], rgba[1], rgba[2], rgba[3]]);
        }
        SimplePaint::LightDark(l, d) => {
            out.push(2);
            out.extend_from_slice(&l);
            out.extend_from_slice(&d);
            fnv_bytes(digest, &[2]);
            fnv_bytes(digest, &l);
            fnv_bytes(digest, &d);
        }
    }
}

/// Encode `resolved` as a binary `OP_SVG_SIMPLE` payload, or return `None` if
/// any element requires the full JSON scene encoder.
pub(crate) fn try_encode_simple(
    kernel: &Kernel,
    resolved: &Scene,
    engine: &Engine,
    press: &IdSet<ViewId>,
    hover: &IdSet<ViewId>,
    focus: &IdSet<ViewId>,
    blur: &IdSet<ViewId>,
    bx: (f32, f32, f32, f32),
) -> Option<Vec<u8>> {
    // Reject anything non-flat or with effects/transforms/animations/custom cursors
    // or per-shape focus/a11y metadata up front before allocating a payload buffer.
    for item in &resolved.items {
        if item.filter.is_some()
            || item.transform.is_some()
            || item.clip.is_some()
            || item.mask.is_some()
            || item.blend != 0
            || item.isolate
            || item.instance
            || focus.contains(&item.id)
            || blur.contains(&item.id)
        {
            return None;
        }
        if let Some(node) = kernel.node(item.id) {
            if node.props.get(PropId::TabIndex).is_some()
                || (press.contains(&item.id)
                    && (node.props.str(PropId::Id).is_some()
                        || node.props.str(PropId::TestId).is_some()))
            {
                return None;
            }
        }
        let Kind::Shape(shape) = &item.kind else {
            return None;
        };
        if !shape.markers.is_empty()
            || shape.non_scaling
            || shape.order != [0, 1, 2]
            || !shape.dash.is_empty()
            || shape.cursor != Cursor::Auto
        {
            return None;
        }
        let key = motion_node(item.key);
        if !engine.animation_plays(key).is_empty() || engine.played_path(key).is_some() {
            return None;
        }
        simple_paint(shape.fill.as_ref())?;
        simple_paint(shape.stroke.as_ref())?;
    }

    let mut out = Vec::with_capacity(64 + resolved.items.len() * 48);
    let mut flags = 0u8;
    if resolved.clip {
        flags |= 1 << 0;
    }
    if resolved.view.is_some() {
        flags |= 1 << 1;
    }
    out.push(flags);
    push_f32(&mut out, bx.0);
    push_f32(&mut out, bx.1);
    push_f32(&mut out, bx.2);
    push_f32(&mut out, bx.3);
    if let Some(t) = resolved.view {
        for v in t {
            push_f32(&mut out, v);
        }
    }
    push_var_u32(&mut out, resolved.items.len() as u32);

    for item in &resolved.items {
        let Kind::Shape(shape) = &item.kind else {
            unreachable!();
        };
        let fill = simple_paint(shape.fill.as_ref())?;
        let stroke = simple_paint(shape.stroke.as_ref())?;
        let hit_paints = shape.hit_paints();
        let hit_bounds = hit_paints.is_none();
        let (hit_fill, hit_stroke) = hit_paints.unwrap_or((false, false));
        let centered = shape.circle;
        let circle_path = match centered {
            Some((_, _, r)) => exact_kernel::svg::circle(0.0, 0.0, r),
            None => None,
        };
        let segs: &[Seg] = match (&centered, &circle_path) {
            (Some(_), Some(p)) => &p.0,
            (Some(_), None) => &[],
            (None, _) => &shape.path.0,
        };

        let passes = shape.pointer_events == PointerEvents::None;
        debug_assert!(!(passes && (hit_fill || hit_stroke || hit_bounds)));
        let mut sflags = 0u8;
        if centered.is_some() {
            sflags |= 1 << 0;
        }
        if shape.fill_rule as u8 == 1 {
            sflags |= 1 << 1;
        }
        // Bit 2 alone is `pointer-events: none`; bits 2|3|4 together encode `bounding-box`.
        if passes || hit_bounds {
            sflags |= 1 << 2;
        }
        if hit_fill || hit_bounds {
            sflags |= 1 << 3;
        }
        if hit_stroke || hit_bounds {
            sflags |= 1 << 4;
        }
        let has_stroke = !matches!(stroke, SimplePaint::None);
        if has_stroke {
            sflags |= 1 << 5;
        }
        if press.contains(&item.id) {
            sflags |= 1 << 6;
        }
        if hover.contains(&item.id) {
            sflags |= 1 << 7;
        }

        push_var_u64(&mut out, item.uid);
        out.extend_from_slice(&item.id.to_le_bytes());
        let digest_pos = out.len();
        out.extend_from_slice(&0u64.to_le_bytes());
        out.push(sflags);

        let mut digest = FNV_OFFSET;
        fnv_bytes(&mut digest, &[sflags & 0b0011_0011]);
        let opacity = norm_f32(item.opacity);
        out.extend_from_slice(&opacity.to_le_bytes());
        if let Some((cx, cy, _)) = centered {
            let cx = norm_f32(cx);
            let cy = norm_f32(cy);
            out.extend_from_slice(&cx.to_le_bytes());
            out.extend_from_slice(&cy.to_le_bytes());
            fnv_bytes(&mut digest, &cx.to_le_bytes());
            fnv_bytes(&mut digest, &cy.to_le_bytes());
        }
        push_paint(&mut out, &fill, &mut digest);
        if has_stroke {
            push_paint(&mut out, &stroke, &mut digest);
        }
        if has_stroke || hit_stroke {
            let cap = (shape.cap as u8).min(2);
            let join = (shape.join as u8).min(2);
            let stroke_style = cap | (join << 2);
            let line_width = norm_f32(shape.width);
            let miter = norm_f32(shape.miter);
            out.push(stroke_style);
            out.extend_from_slice(&line_width.to_le_bytes());
            out.extend_from_slice(&miter.to_le_bytes());
            fnv_bytes(&mut digest, &[stroke_style]);
            fnv_bytes(&mut digest, &line_width.to_le_bytes());
            fnv_bytes(&mut digest, &miter.to_le_bytes());
        }

        push_var_u32(&mut out, segs.len() as u32);
        let seg_start = out.len();
        for seg in segs {
            match *seg {
                Seg::Move(x, y) => {
                    out.push(0);
                    push_f32(&mut out, x);
                    push_f32(&mut out, y);
                }
                Seg::Line(x, y) => {
                    out.push(1);
                    push_f32(&mut out, x);
                    push_f32(&mut out, y);
                }
                Seg::Cubic(a, b, c, d, x, y) => {
                    out.push(2);
                    push_f32(&mut out, a);
                    push_f32(&mut out, b);
                    push_f32(&mut out, c);
                    push_f32(&mut out, d);
                    push_f32(&mut out, x);
                    push_f32(&mut out, y);
                }
                Seg::Close => out.push(3),
            }
        }
        fnv_bytes(&mut digest, &out[seg_start..]);
        out[digest_pos..digest_pos + 8].copy_from_slice(&digest.to_le_bytes());
    }
    Some(out)
}
