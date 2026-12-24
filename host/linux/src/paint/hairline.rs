//! Measure short edges before layout rounding can discard a fractional point.
use super::{faded, inner, Clip, Frame, Grid, Radii, Rect, SQUARE};

fn ink(rgba: u32, weight: f32) -> u32 {
    faded(rgba, (weight * 255.).round() as u32)
}

pub(super) fn rule(
    [x, y, w, h]: [f32; 4],
    grid: Grid,
    area: Rect,
    clip: Clip,
) -> Option<impl Iterator<Item = (Rect, f32)>> {
    let (sx, sy) = grid.scale();
    let (a, b, vertical) = if w > 0. && w < 1. && h >= 1. {
        (x * sx, (x + w) * sx, true)
    } else if h > 0. && h < 1. && w >= 1. {
        (y * sy, (y + h) * sy, false)
    } else {
        return None;
    };
    let crop = clip.rect;
    let (start, len) = if vertical {
        (crop.x, crop.w)
    } else {
        (crop.y, crop.h)
    };
    let range = start.max(a.floor() as i32)..start.saturating_add(len).min(b.ceil() as i32);
    Some(range.map(move |pos| {
        let slice = if vertical {
            Rect {
                x: pos,
                w: 1,
                ..area
            }
        } else {
            Rect {
                y: pos,
                h: 1,
                ..area
            }
        };
        let offset = pos as f32;
        (slice, b.min(offset + 1.) - a.max(offset))
    }))
}

pub(super) fn fill(
    frame: &mut Frame,
    strips: impl Iterator<Item = (Rect, f32)>,
    rgba: u32,
    clip: Clip,
) {
    for (slice, weight) in strips {
        frame.fill(slice, SQUARE, clip, ink(rgba, weight));
    }
}

pub(super) fn border(
    frame: &mut Frame,
    shape: (Rect, Radii),
    clip: Clip,
    mut widths: [i32; 4],
    points: [f32; 4],
    colors: [u32; 4],
    scale: (f32, f32),
) {
    let (area, radii) = shape;
    let mut edge = [0; 4];
    let mut partial = [0; 4];
    for (i, width) in points.into_iter().enumerate() {
        if width <= 0. || width >= 1. {
            continue;
        }
        let px = width * if i % 2 == 0 { scale.1 } else { scale.0 };
        widths[i] = px as i32;
        if px.fract() > 0. {
            edge[i] = 1;
            partial[i] = ink(colors[i], px.fract());
        }
    }
    if widths != [0; 4] {
        frame.border(area, radii, widths, colors, clip);
    }
    if edge != [0; 4] {
        let (inside, corners) = inner(area, radii, widths);
        frame.border(inside, corners, edge, partial, clip);
    }
}

#[test]
fn half_point_divider_and_border_have_the_same_coverage() {
    use super::{boxed, Native, Paint};
    struct Scale(Grid);
    impl Native for Scale {
        fn grid(&self) -> Grid {
            self.0
        }
    }
    for (pixels, expected) in [(4, 128), (6, 191), (8, 255), (12, 383)] {
        let mut native = Scale(Grid::new((4, 4), (pixels, pixels)));
        let clip = Clip::to(Rect::new(0, 0, 4, 4));
        for border in [true, false] {
            let mut frame = Frame::new(pixels, pixels, 0xffff_ffff);
            let mut paint = Paint::default();
            let (x, w) = if border {
                paint.right = 0.5;
                paint.right_light = 0xff;
                (0., 4.)
            } else {
                paint.background_light = 0xff;
                (3.5, 0.5)
            };
            boxed::<false>(
                &mut frame,
                &paint,
                (Rect::snap(x, 0., w, 4.), SQUARE, [x, 0., w, 4.]),
                clip,
                255,
                &mut None,
                &mut native,
            );
            let total = (0..pixels as i32)
                .map(|x| 255 - (frame.pixel(x, 1).unwrap() & 255))
                .sum::<u32>();
            assert_eq!(total, expected);
        }
    }
}
