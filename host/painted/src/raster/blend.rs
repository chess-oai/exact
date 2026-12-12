//! Island compositing and CSS `mix-blend-mode` for the CPU painter.
//!
//! tiny-skia's `BlendMode::Luminosity` omits `ClipColor`, leaving channels
//! unclipped before clamping to `[0, 1]` (`#2563eb` over `#f59e0b` yields
//! `(172, 85, 0)` instead of `(142, 89, 0)`). Mode 15 therefore blends with
//! W3C Compositing and Blending Level 1 §10.2 `SetLum` and `ClipColor`,
//! matching Vello and Ink.
use tiny_skia::{
    BlendMode, FilterQuality, Mask, Pixmap, PixmapPaint, Point, PremultipliedColorU8, Transform,
};

/// Composite an island pixmap onto `dst` under CSS `mix-blend-mode` `mode` (LLP 1055.000 D19).
pub(super) fn island(
    dst: &mut Pixmap,
    image: &Pixmap,
    dev: Transform,
    mask: Option<&Mask>,
    mode: u8,
) {
    let mode = mode.min(15);
    if mode == 15 {
        luminosity(dst, image, dev, mask);
        return;
    }
    let blend_mode = [
        BlendMode::SourceOver,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
    ][mode as usize];
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        blend_mode,
        ..PixmapPaint::default()
    };
    dst.draw_pixmap(0, 0, image.as_ref(), &paint, dev, mask);
}

fn lum(r: f32, g: f32, b: f32) -> f32 {
    0.3 * r + 0.59 * g + 0.11 * b
}

/// W3C Compositing and Blending Level 1 §10.2 `SetLum(C, l)` with `ClipColor`.
fn set_lum(b: [f32; 3], l: f32) -> [f32; 3] {
    let l = l.clamp(0.0, 1.0);
    let d = l - lum(b[0], b[1], b[2]);
    let (mut r, mut g, mut bl) = (b[0] + d, b[1] + d, b[2] + d);
    let low = r.min(g).min(bl);
    if low < 0.0 {
        let scale = l / (l - low);
        r = l + (r - l) * scale;
        g = l + (g - l) * scale;
        bl = l + (bl - l) * scale;
    }
    let high = r.max(g).max(bl);
    if high > 1.0 {
        let scale = (1.0 - l) / (high - l);
        r = l + (r - l) * scale;
        g = l + (g - l) * scale;
        bl = l + (bl - l) * scale;
    }
    [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), bl.clamp(0.0, 1.0)]
}

fn blend_luminosity_pixel(
    dst: PremultipliedColorU8,
    src: PremultipliedColorU8,
    coverage: u8,
) -> PremultipliedColorU8 {
    if src.alpha() == 0 || coverage == 0 {
        return dst;
    }
    let m = f32::from(coverage) / 255.0;
    let sa = f32::from(src.alpha()) / 255.0 * m;
    let sr = f32::from(src.red()) / 255.0 * m;
    let sg = f32::from(src.green()) / 255.0 * m;
    let sb = f32::from(src.blue()) / 255.0 * m;
    let da = f32::from(dst.alpha()) / 255.0;
    let (out_r, out_g, out_b, out_a) = if da == 0.0 {
        (sr, sg, sb, sa)
    } else {
        let dr = f32::from(dst.red()) / 255.0;
        let dg = f32::from(dst.green()) / 255.0;
        let db = f32::from(dst.blue()) / 255.0;
        let s_lum = lum(
            (sr / sa).clamp(0.0, 1.0),
            (sg / sa).clamp(0.0, 1.0),
            (sb / sa).clamp(0.0, 1.0),
        );
        let [mr, mg, mb] = set_lum(
            [
                (dr / da).clamp(0.0, 1.0),
                (dg / da).clamp(0.0, 1.0),
                (db / da).clamp(0.0, 1.0),
            ],
            s_lum,
        );
        let inv_s = 1.0 - sa;
        let inv_d = 1.0 - da;
        let both = da * sa;
        (
            inv_s * dr + inv_d * sr + both * mr,
            inv_s * dg + inv_d * sg + both * mg,
            inv_s * db + inv_d * sb + both * mb,
            sa + da * inv_s,
        )
    };
    let a = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
    let ch = |v: f32| ((v.clamp(0.0, 1.0) * 255.0).round() as u8).min(a);
    PremultipliedColorU8::from_rgba(ch(out_r), ch(out_g), ch(out_b), a)
        .expect("premultiplied channels are bounded by alpha")
}

fn luminosity(dst: &mut Pixmap, image: &Pixmap, dev: Transform, mask: Option<&Mask>) {
    let (nw, nh) = (image.width() as f32, image.height() as f32);
    let mut corners = [
        Point::from_xy(0.0, 0.0),
        Point::from_xy(nw, 0.0),
        Point::from_xy(0.0, nh),
        Point::from_xy(nw, nh),
    ];
    dev.map_points(&mut corners);
    if corners.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
        return;
    }
    let min_x = corners.iter().map(|p| p.x).fold(f32::INFINITY, f32::min);
    let min_y = corners.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
    let max_x = corners
        .iter()
        .map(|p| p.x)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y = corners
        .iter()
        .map(|p| p.y)
        .fold(f32::NEG_INFINITY, f32::max);
    let (dw, dh) = (dst.width(), dst.height());
    let x0 = (min_x.floor() - 1.0).clamp(0.0, dw as f32) as u32;
    let y0 = (min_y.floor() - 1.0).clamp(0.0, dh as f32) as u32;
    let x1 = (max_x.ceil() + 1.0).clamp(0.0, dw as f32) as u32;
    let y1 = (max_y.ceil() + 1.0).clamp(0.0, dh as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (bw, bh) = (x1 - x0, y1 - y0);
    let Some(mut src) = Pixmap::new(bw, bh) else {
        return;
    };
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        blend_mode: BlendMode::SourceOver,
        ..PixmapPaint::default()
    };
    src.draw_pixmap(
        0,
        0,
        image.as_ref(),
        &paint,
        dev.post_translate(-(x0 as f32), -(y0 as f32)),
        None,
    );
    let mask_dims = mask.map(|m| (m.data(), m.width() as usize, m.height() as usize));
    let dst_w = dw as usize;
    let src_w = bw as usize;
    let src_pixels = src.pixels();
    let dst_pixels = dst.pixels_mut();
    for y in 0..bh as usize {
        let dy = y0 as usize + y;
        let src_row = &src_pixels[y * src_w..(y + 1) * src_w];
        let dst_row = &mut dst_pixels[dy * dst_w + x0 as usize..dy * dst_w + x1 as usize];
        if let Some((mdata, mw, mh)) = mask_dims {
            if dy >= mh {
                continue;
            }
            let mrow = &mdata[dy * mw..];
            for (x, (dp, &sp)) in dst_row.iter_mut().zip(src_row).enumerate() {
                let dx = x0 as usize + x;
                let cov = mrow.get(dx).copied().unwrap_or(0);
                *dp = blend_luminosity_pixel(*dp, sp, cov);
            }
        } else {
            for (dp, &sp) in dst_row.iter_mut().zip(src_row) {
                *dp = blend_luminosity_pixel(*dp, sp, 255);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::{Backend, Shape};
    use crate::raster::Raster;
    use std::sync::Arc;
    use tiny_skia::Color;

    fn solid_pixmap(w: u32, h: u32, r: u8, g: u8, b: u8, a: u8) -> Pixmap {
        let mut p = Pixmap::new(w, h).unwrap();
        p.fill(Color::from_rgba8(r, g, b, a));
        p
    }

    #[test]
    fn luminosity_clips_low_channel_matching_w3c_vello_and_ink() {
        // #2563eb over #f59e0b: unclipped sum gives (172, 85, 0); W3C ClipColor gives (142, 89, 0).
        let mut dst = solid_pixmap(8, 8, 0xf5, 0x9e, 0x0b, 0xff);
        let src = solid_pixmap(4, 4, 0x25, 0x63, 0xeb, 0xff);
        island(
            &mut dst,
            &src,
            Transform::from_translate(2.0, 2.0),
            None,
            15,
        );
        let px = dst.pixel(3, 3).unwrap();
        assert_eq!(
            (px.red(), px.green(), px.blue(), px.alpha()),
            (142, 89, 0, 255)
        );
        // Outside the island stays untouched backdrop.
        let out = dst.pixel(0, 0).unwrap();
        assert_eq!(
            (out.red(), out.green(), out.blue(), out.alpha()),
            (0xf5, 0x9e, 0x0b, 0xff)
        );
    }

    #[test]
    fn luminosity_clips_high_channel_and_preserves_luminance() {
        // Bright source (#f0f0f0, lum ~0.941) over saturated blue (#0020ff, lum ~0.184):
        // b + d pushes blue well above 1.0, so ClipColor must pull all channels toward l.
        let mut dst = solid_pixmap(4, 4, 0x00, 0x20, 0xff, 0xff);
        let src = solid_pixmap(4, 4, 0xf0, 0xf0, 0xf0, 0xff);
        island(&mut dst, &src, Transform::identity(), None, 15);
        let px = dst.pixel(1, 1).unwrap();
        let expected = set_lum([0.0, 32.0 / 255.0, 1.0], 240.0 / 255.0);
        let want = (
            (expected[0] * 255.0).round() as u8,
            (expected[1] * 255.0).round() as u8,
            (expected[2] * 255.0).round() as u8,
        );
        assert_eq!((px.red(), px.green(), px.blue()), want);
        // Without ClipColor, r and g would be ~193 and ~225 instead of ~238 and ~240.
        assert!(
            px.red() > 230 && px.green() > 235 && px.blue() == 255,
            "got {px:?}"
        );
    }

    #[test]
    fn raster_island_image_respects_clip_and_partial_alpha_for_luminosity() {
        let mut r = Raster::new();
        r.begin(20.0, 20.0, 1.0);
        r.fill(
            &Shape::rect((0.0, 0.0, 20.0, 20.0)),
            [0xf5, 0x9e, 0x0b, 0xff],
            Transform::identity(),
        );
        r.push_clip(&Shape::rect((4.0, 4.0, 8.0, 8.0)), Transform::identity());
        let src = Arc::new(solid_pixmap(16, 16, 0x25, 0x63, 0xeb, 0xff));
        r.island_image(src, (2.0, 2.0, 16.0, 16.0), Transform::identity(), 15);
        r.pop_clip();
        let out = r.finish().unwrap();
        let inside = out.pixel(6, 6).unwrap();
        assert_eq!(
            (inside.red(), inside.green(), inside.blue(), inside.alpha()),
            (142, 89, 0, 255)
        );
        // Inside island rect (2..18) but outside clip rect (4..12): untouched backdrop.
        let clipped = out.pixel(3, 3).unwrap();
        assert_eq!(
            (
                clipped.red(),
                clipped.green(),
                clipped.blue(),
                clipped.alpha()
            ),
            (0xf5, 0x9e, 0x0b, 0xff)
        );

        // Partial alpha blends straight colours then source-over.
        let semi = blend_luminosity_pixel(
            PremultipliedColorU8::from_rgba(0xf5, 0x9e, 0x0b, 0xff).unwrap(),
            Color::from_rgba8(0x25, 0x63, 0xeb, 0x80)
                .premultiply()
                .to_color_u8(),
            255,
        );
        let sa = 128.0_f32 / 255.0;
        let er = ((1.0 - sa) * 245.0 + sa * 142.19).round() as u8;
        let eg = ((1.0 - sa) * 158.0 + sa * 89.33).round() as u8;
        let eb = ((1.0 - sa) * 11.0).round() as u8;
        assert!(
            (semi.red() as i16 - er as i16).abs() <= 1,
            "semi={semi:?} want=({er},{eg},{eb})"
        );
        assert!(
            (semi.green() as i16 - eg as i16).abs() <= 1,
            "semi={semi:?} want=({er},{eg},{eb})"
        );
        assert!(
            (semi.blue() as i16 - eb as i16).abs() <= 1,
            "semi={semi:?} want=({er},{eg},{eb})"
        );
    }
}
