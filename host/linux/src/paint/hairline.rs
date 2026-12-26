//! Measure short edges before layout rounding can discard a fractional point.
use super::{faded, Grid, Rect};

pub(super) fn ink(rgba: u32, weight: f32) -> u32 {
    faded(rgba, (weight * 255.).round() as u32)
}

pub(super) fn rule(
    [x, y, w, h]: [f32; 4],
    grid: Grid,
    area: Rect,
    crop: Rect,
    rgba: u32,
) -> Option<impl Iterator<Item = (Rect, u32)>> {
    let (sx, sy) = grid.scale();
    let vertical = w > 0. && w < 1. && h >= 1.;
    let (a, b, start, len) = if vertical {
        (x * sx, (x + w) * sx, crop.x, crop.w)
    } else if h > 0. && h < 1. && w >= 1. {
        (y * sy, (y + h) * sy, crop.y, crop.h)
    } else {
        return None;
    };
    let range = start.max(a.floor() as i32)..start.saturating_add(len).min(b.ceil() as i32);
    Some(range.map(move |pos| {
        let strip = if vertical {
            Rect::new(pos, area.y, 1, area.h)
        } else {
            Rect::new(area.x, pos, area.w, 1)
        };
        let offset = pos as f32;
        (strip, ink(rgba, b.min(offset + 1.) - a.max(offset)))
    }))
}
