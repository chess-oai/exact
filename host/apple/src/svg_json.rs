//! Leaf JSON encoders for Apple SVG scene payloads (`host/apple/src/svg.rs`).

use crate::style::num;
use exact_kernel::svg::scene::{Clip, ShapePaint, TextItem};
use exact_kernel::svg::server::{Server, ServerKind, Spread};
use exact_kernel::svg::transform::Affine;
use exact_kernel::svg::{Path, Seg};
use exact_kernel::ColorValue;
use std::fmt::Write as _;

pub(super) fn affine_json(t: Affine, s: &mut String) {
    let _ = write!(
        s,
        "[{},{},{},{},{},{}]",
        num(t[0]),
        num(t[1]),
        num(t[2]),
        num(t[3]),
        num(t[4]),
        num(t[5])
    );
}

/// A gradient: `{"lg":[x1,y1,x2,y2]}` or `{"rg":[cx,cy,r,fx,fy,fr]}`, its
/// stops `"st":[[offset, colour],…]` (colours as `paint_json` writes them,
/// the paint's opacity folded in), spread `"sp"` (0 pad, 1 reflect, 2
/// repeat) and `"t"`, gradient space to the shape's user space.
fn server_json(server: &Server, opacity: f32, s: &mut String) {
    s.push('{');
    match server.kind {
        ServerKind::Linear { x1, y1, x2, y2 } => {
            let _ = write!(
                s,
                "\"lg\":[{},{},{},{}]",
                num(x1),
                num(y1),
                num(x2),
                num(y2)
            );
        }
        ServerKind::Radial {
            cx,
            cy,
            r,
            fx,
            fy,
            fr,
        } => {
            let _ = write!(
                s,
                "\"rg\":[{},{},{},{},{},{}]",
                num(cx),
                num(cy),
                num(r),
                num(fx),
                num(fy),
                num(fr)
            );
        }
    }
    s.push_str(",\"st\":[");
    for (i, stop) in server.stops.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let _ = write!(s, "[{},", num(stop.offset));
        let paint = ShapePaint {
            color: stop.color,
            opacity: stop.opacity * opacity,
            server: None,
            pattern: None,
        };
        paint_json(Some(&paint), s);
        s.push(']');
    }
    let _ = write!(
        s,
        "],\"sp\":{},\"t\":",
        match server.spread {
            Spread::Pad => 0,
            Spread::Reflect => 1,
            Spread::Repeat => 2,
        }
    );
    affine_json(server.transform, s);
    s.push('}');
}

/// SVG text (LLP 1055.000 D11): `[{"x","y","an","bl","runs":[{"t","dx",
/// "dy","fs","fw","ff","it","ls","f","s","w","cap","join","ml"},…]},…]`,
/// shaped by the presenter with its own fonts.
pub(super) fn text_json(text: &TextItem, s: &mut String) {
    s.push('[');
    for (i, chunk) in text.chunks.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let opt = |v: Option<f32>| v.map_or("null".to_string(), num);
        let _ = write!(
            s,
            "{{\"x\":{},\"y\":{},\"an\":{},\"bl\":{},\"runs\":[",
            opt(chunk.x),
            opt(chunk.y),
            chunk.anchor as u8,
            chunk.baseline as u8
        );
        for (j, run) in chunk.runs.iter().enumerate() {
            if j > 0 {
                s.push(',');
            }
            s.push_str("{\"t\":");
            let _ = write!(s, "{}", serde_json_string(&run.text));
            let _ = write!(
                s,
                ",\"dx\":{},\"dy\":{},\"fs\":{},\"fw\":{},\"ff\":{},\"it\":{},\"ls\":{},\"f\":",
                num(run.dx),
                num(run.dy),
                num(run.style.font_size),
                run.style.font_weight,
                run.style.font_family,
                (run.style.font_style != exact_kernel::FontStyle::Normal) as u8,
                num(run.style.letter_spacing)
            );
            paint_json(run.fill.as_ref(), s);
            s.push_str(",\"s\":");
            paint_json(run.stroke.as_ref(), s);
            let _ = write!(
                s,
                ",\"w\":{},\"cap\":{},\"join\":{},\"ml\":{}",
                num(run.width),
                run.cap as u8,
                run.join as u8,
                num(run.miter)
            );
            if !run.takes_hit() {
                s.push_str(",\"pn\":1");
            }
            if run.cursor != exact_kernel::Cursor::Auto {
                let _ = write!(s, ",\"cu\":\"{}\"", run.cursor.name());
            }
            s.push('}');
        }
        s.push_str("]}");
    }
    s.push(']');
}

/// A JSON string literal.
pub(super) fn serde_json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Concatenated text content of an SVG item (`text` or a container holding
/// `text` children) for its per-shape accessibility label (LLP 1055.000 D17).
pub(super) fn item_text(item: &exact_kernel::svg::scene::Item) -> String {
    fn walk(item: &exact_kernel::svg::scene::Item, out: &mut String) {
        use exact_kernel::svg::scene::Kind;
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
                    walk(child, out);
                }
            }
            Kind::Shape(_) => {}
        }
    }
    let mut out = String::new();
    walk(item, &mut out);
    out.trim().to_string()
}

/// A clip: `{"s":[[path, evenodd],…],"n":clip|null}`, its shapes' union
/// intersected with `n` (LLP 1055.000 D10).
pub(super) fn clip_json(clip: &Clip, s: &mut String) {
    s.push_str("{\"s\":[");
    for (i, shape) in clip.shapes.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push('[');
        path_json(Some(&shape.path), s);
        let _ = write!(s, ",{}]", shape.even_odd as u8);
    }
    s.push_str("],\"n\":");
    match &clip.then {
        Some(t) => clip_json(t, s),
        None => s.push_str("null"),
    }
    s.push('}');
}

pub(crate) fn path_json(path: Option<&Path>, s: &mut String) {
    s.push('[');
    let mut first = true;
    let mut push = |s: &mut String, vals: &[f32]| {
        for v in vals {
            if !first {
                s.push(',');
            }
            first = false;
            s.push_str(&num(*v));
        }
    };
    for seg in path
        .filter(|p| p.is_finite())
        .map_or(&[][..], |p| p.0.as_slice())
    {
        match *seg {
            Seg::Move(x, y) => push(s, &[0.0, x, y]),
            Seg::Line(x, y) => push(s, &[1.0, x, y]),
            Seg::Cubic(a, b, c, d, x, y) => push(s, &[2.0, a, b, c, d, x, y]),
            Seg::Close => push(s, &[3.0]),
        }
    }
    s.push(']');
}

/// Paint as the presenter's colour: `null` for none; the paint's opacity
/// folded into alpha. A `light-dark()` pair stays a pair, resolved by the
/// presenter.
pub(super) fn paint_json(paint: Option<&ShapePaint>, s: &mut String) {
    let Some(paint) = paint else {
        return s.push_str("null");
    };
    if let Some(server) = &paint.server {
        return server_json(server, paint.opacity, s);
    }
    let a = |alpha: u8| ((alpha as f32) * paint.opacity).round() as u8;
    if let ColorValue::Profiled(id) = paint.color {
        if let Some(p) = exact_kernel::style::profiled::profiled(id) {
            return crate::style::push_profiled(s, &p, paint.opacity);
        }
    }
    // LLP 1100 D2: a colour in its own space paints in that space.
    if let ColorValue::Wide(id) = paint.color {
        if let Some(w) = exact_kernel::style::wide::wide(id) {
            s.push_str("{\"cs\":[");
            let faded = |mut h: exact_color::Wide| {
                h.alpha *= f64::from(paint.opacity);
                h
            };
            crate::style::push_wide(s, faded(w.light));
            if let Some(d) = w.dark {
                s.push(',');
                crate::style::push_wide(s, faded(d));
            }
            s.push_str("]}");
            return;
        }
    }
    // LLP 1116.001 D2: the tint crosses as a reference, so the presenter
    // resolves it by the svg view's own tint (the nearest `accent-color`),
    // the reported pair its fallback: UIKit's inherited tint, and on the Mac
    // the nearest authored accent up the view chain (LLP 1115.000 D3.4).
    if let ColorValue::Role(id) = paint.color {
        if paint.pattern.is_none()
            && exact_kernel::style::roles::follows_accent(id, cfg!(target_os = "macos"))
        {
            s.push_str("{\"sys\":\"@tint");
            if paint.opacity < 1.0 {
                let _ = write!(s, "/{}", paint.opacity.max(0.0));
            }
            s.push_str("\",\"c\":");
            let pair = ColorValue::LightDark(paint.color.resolve(false), paint.color.resolve(true));
            paint_json(
                Some(&ShapePaint {
                    color: pair,
                    ..paint.clone()
                }),
                s,
            );
            s.push('}');
            return;
        }
    }
    // LLP 1095 D1: a reference paints what the presenter reported; a new
    // report rebuilds the scene.
    let color = match paint.color {
        c @ (ColorValue::Role(_)
        | ColorValue::Platform(_)
        | ColorValue::Wide(_)
        | ColorValue::Moving(..)
        | ColorValue::Profiled(_)) => ColorValue::LightDark(c.resolve(false), c.resolve(true)),
        c => c,
    };
    match color {
        ColorValue::Fixed(c) => {
            let _ = write!(s, "[{},{},{},{}]", c.r(), c.g(), c.b(), a(c.a()));
        }
        ColorValue::LightDark(l, d) => {
            let _ = write!(
                s,
                "[[{},{},{},{}],[{},{},{},{}]]",
                l.r(),
                l.g(),
                l.b(),
                a(l.a()),
                d.r(),
                d.g(),
                d.b(),
                a(d.a())
            );
        }
        ColorValue::Role(_)
        | ColorValue::Platform(_)
        | ColorValue::Wide(_)
        | ColorValue::Moving(..)
        | ColorValue::Profiled(_) => s.push_str("null"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Host;
    use exact_kernel::MonospaceMeasurer;
    use exact_plan::Value;
    use exact_runner::{DataError, DataSource};

    #[derive(Clone, Default)]
    struct NoData;
    impl DataSource for NoData {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
    }

    #[test]
    fn path_json_rejects_non_finite_coordinates() {
        for bad in [
            Path(vec![Seg::Move(0.0, 0.0), Seg::Line(f32::INFINITY, 0.0)]),
            Path(vec![Seg::Move(0.0, 0.0), Seg::Line(f32::NEG_INFINITY, 0.0)]),
            Path(vec![Seg::Move(0.0, f32::NAN)]),
            Path(vec![Seg::Cubic(0.0, 0.0, 1.0, 1.0, f32::INFINITY, 2.0)]),
        ] {
            let mut out = String::new();
            path_json(Some(&bad), &mut out);
            assert_eq!(out, "[]");
            let parsed: serde_json::Value = serde_json::from_str(&out).unwrap();
            assert_eq!(parsed, serde_json::json!([]));
        }
    }

    #[test]
    fn extreme_svg_paths_emit_valid_json_without_infinities() {
        let src = r##"component App
  view
    svg width=100 height=100 viewBox="0 0 100 100"
      defs
        clipPath id="overflowClip"
          path d="M0 0 L3e38 0" transform="scale(2)"
      path d="M0 0 L3e38 0" transform="scale(2)" vector-effect="non-scaling-stroke" stroke="#000" stroke-width=2
      path d="M-3e38 0 L3e38 0" vector-effect="non-scaling-stroke" pointer-events="bounding-box" stroke="#000" stroke-width=2
      rect x=0 y=0 width=20 height=20 fill="#16a34a" clip-path="url(#overflowClip)"
"##;
        let (_, reply) = Host::boot(
            &contract::compile(src).unwrap().encode(),
            NoData,
            Box::new(MonospaceMeasurer::default()),
            100.,
            100.,
        )
        .unwrap();
        // Every number emitted across the whole batch must be valid JSON (no `inf` or `NaN`).
        let batch: serde_json::Value = serde_json::from_str(&reply).expect("valid batch JSON");
        let svg_op = batch["ops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|op| op["op"] == "svg")
            .expect("an svg op");
        let els = svg_op["scene"]["els"].as_array().unwrap();
        assert_eq!(els.len(), 3, "{svg_op}");
        // Non-scaling stroke path overflowing f32 under scale(2) becomes empty `[]`.
        assert_eq!(els[0]["p"], serde_json::json!([]), "{svg_op}");
        // Span overflowing f32 in bounds() drops to empty `"bb":[]`.
        assert_eq!(els[1]["bb"], serde_json::json!([]), "{svg_op}");
        // Clip path overflowing f32 under scale(2) becomes empty `[]`.
        assert_eq!(els[2]["cl"]["s"][0][0], serde_json::json!([]), "{svg_op}");
    }
}
