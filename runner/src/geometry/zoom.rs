//! Child-zoom transform matching `host/painted/src/paint/zoom.rs` (LLP 1057.001.000 D3).
use super::{Affine, Scrolled};
use exact_kernel::{Display, Frame, Kernel, Overflow, StyleId};

/// The child-zoom affine in `parent`'s local border-box space when the host
/// published a settled zoom for `parent`. Unnoted scrollers (such as Apple's)
/// return `None` and keep their unzoomed mapping.
pub(super) fn children_map(
    kernel: &Kernel,
    scrolled: &Scrolled,
    parent: u32,
    up: Frame,
    scroll: (f64, f64),
) -> Option<Affine> {
    let arena = kernel.arena();
    let parent_key = arena.key(parent);
    let noted = scrolled.zoom(parent_key)?;
    let style = arena.style(parent);
    if !style.mask.has(StyleId::MinZoom) && !style.mask.has(StyleId::MaxZoom) {
        return None;
    }
    let scrolls = |o: Overflow| matches!(o, Overflow::Auto | Overflow::Scroll);
    let (ox, oy) = arena.overflow(parent);
    if !scrolls(ox) || !scrolls(oy) {
        return None;
    }
    let valid = |v: f32| {
        if v.is_finite() && v > 0.0 {
            f64::from(v)
        } else {
            1.0
        }
    };
    let low = valid(style.rare.min_zoom);
    let high = low.max(valid(style.rare.max_zoom));
    let z = noted.clamp(low, high);
    let child = arena.children(parent).iter().find_map(|&c| {
        let node = kernel.node_unblocked(arena.local_id(c))?;
        (!node.is_inline_run() && node.style.display != Display::None).then_some(node)
    })?;
    let (_, _, pr, pb) = kernel.layout_padding(parent_key).unwrap_or_default();
    let [_, mr, mb, _] = kernel.laid_margins(child.id).unwrap_or_default();
    let port = kernel.laid_out_scrollport(parent_key).unwrap_or(up);
    let c = child.frame;
    let lead = (
        f64::from(c.x) - f64::from(port.x),
        f64::from(c.y) - f64::from(port.y),
    );
    let trail = (f64::from(mr.max(0.0) + pr), f64::from(mb.max(0.0) + pb));
    let used = (
        lead.0 + f64::from(c.width) * z + trail.0,
        lead.1 + f64::from(c.height) * z + trail.1,
    );
    let slack = (
        (f64::from(port.width) - used.0).max(0.0) / 2.0,
        (f64::from(port.height) - used.1).max(0.0) / 2.0,
    );
    let pivot = (
        f64::from(c.x) - f64::from(up.x) - scroll.0,
        f64::from(c.y) - f64::from(up.y) - scroll.1,
    );
    Some([
        z,
        0.0,
        0.0,
        z,
        pivot.0 + slack.0 - z * pivot.0,
        pivot.1 + slack.1 - z * pivot.1,
    ])
}
