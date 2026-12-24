//! Coordinates and colour for the buttons above a retained bitmap.
use std::ops::Range;

pub(super) fn buttons(right: i32, reserved: i32, clip: Range<i32>) -> Range<i32> {
    (right - reserved).max(0).max(clip.start)..right.min(clip.end)
}

pub(super) fn tint(frame: &display::Frame, width: u32, reserved: u32) -> Option<u32> {
    let beside = width.checked_sub(reserved)?.checked_sub(1)?;
    let x = u64::from(beside) * u64::from(frame.width) / u64::from(width);
    let [alpha, r, g, b] = frame.pixel(x as i32, 0)?.to_be_bytes();
    (alpha == 255).then(|| u32::from_le_bytes([r, g, b, 0]))
}

pub(super) fn dark(color: u32) -> Option<u32> {
    // DWM's default and transparent sentinels are not RGB colours.
    let [r, g, b, 0] = color.to_le_bytes() else {
        return None;
    };
    let light = 5 * u32::from(g) + 2 * u32::from(r) + u32::from(b) > 8 * 128;
    Some(u32::from(!light))
}

pub(super) fn margins((left, top): (i32, i32), buttons: i32) -> (i32, i32) {
    (left.max(0), top.max(buttons))
}
