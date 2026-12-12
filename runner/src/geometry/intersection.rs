//! Geometry shared by AppKit, UIKit and Linux, using the same transformed
//! boxes and reported scroll offsets as `frame()` (LLP 1051.000).
use super::*;

type Rect = [f64; 4]; // left, top, right, bottom

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Root {
    Element(NodeKey),
    Scrollport(NodeKey),
}

pub(crate) fn intersection<'a>(
    kernel: &'a Kernel,
    scrolled: &Scrolled,
    view: ViewId,
) -> (Option<Root>, &'a str, bool, f64) {
    let arena = kernel.arena();
    let key = arena.key_of(view).expect("a mounted handler");
    let margin = arena
        .props(key.index)
        .str(PropId::IntersectMargin)
        .unwrap_or("0px");
    // The nearest scroller on the steps the target is shown through, the
    // ones the mapping below takes (`shown_in`): none above a box its host
    // lifts to the top layer, and none a placed block's root steps past
    let mut root = None;
    let mut at = key.index;
    loop {
        if scrolled.is_scrollport(kernel, at) {
            root = Some(Root::Scrollport(arena.key(at)));
            break;
        }
        let Shown::Parent(slot, _) = shown_in(kernel, scrolled, at, arena.frame(at)) else {
            break;
        };
        let s = arena.style(slot);
        let scrolls = |overflow| {
            matches!(
                overflow,
                Overflow::Auto | Overflow::Scroll | Overflow::Hidden
            )
        };
        let implicit =
            !s.mask.has(StyleId::OverflowY) && arena.node_type(slot).scrolls_by_default();
        // A bar on a scroller's scrollport, or a fixed box pinned to a host
        // block, does not scroll in `slot` (LLP 1123 D12, LLP 1083.001 D4).
        let stationary = arena.on_scrollport(at)
            || matches!(
                fixed_cb(kernel, at),
                Some(exact_kernel::FixedContainingBlock::Block(_))
            );
        if !stationary && (implicit || scrolls(s.overflow_x) || scrolls(s.overflow_y)) {
            root = Some(Root::Element(arena.key(slot)));
            break;
        }
        at = slot;
    }
    let answer = || -> Option<(bool, f64)> {
        let (frame, _) = kernel.laid_out_frame(key)?;
        let mut ancestor = Some(key.index);
        while let Some(slot) = ancestor {
            // A box its host replaces whole (a closed `dialog` or popover on
            // iOS, `closed.rs`) lays out nothing under it, as `display: none`
            // does; the box itself answers by its native frame below. A node a
            // bar shows in a view of its own is not placed in the page
            // either (LLP 1141.004 D2). A box whose room a bar keeps shows
            // the bar or its accessory, so neither it nor what it holds is
            // (LLP 1083.000 D4).
            let replaced = arena.cover(slot).is_some_and(|cover| {
                (slot != key.index && cover.hides_content())
                    || matches!(cover, exact_kernel::HostCover::Room(_))
            });
            if arena.style(slot).display == Display::None
                || arena.flags(slot).has(NodeFlags::HIDDEN)
                || replaced
            {
                return None;
            }
            ancestor = arena.parent(slot);
        }
        let target = kernel_frame(kernel, scrolled, view);
        if target.unavailable {
            return None;
        }
        let area = target.width * target.height;
        let mut clipped = [0.0, 0.0, f64::from(frame.width), f64::from(frame.height)];
        let mut slot = key.index;
        let mut transform = IDENTITY;
        let mut rooted = false;
        let mut skip_overflow = false;
        loop {
            let s = arena.style(slot);
            if s.display == Display::None || arena.flags(slot).has(NodeFlags::HIDDEN) {
                return None;
            }
            let f = arena.frame(slot);
            let element_root = root == Some(Root::Element(arena.key(slot)));
            let own = placed_transform(kernel, scrolled, slot, f).matrix;
            let root_clip = scrolled
                .placed_block(kernel, slot)
                .filter(|(entry, _)| element_root && entry.clip_only)
                .and_then(|_| block_clip(kernel, scrolled, slot, f));
            // A `scroll` or `list` that says no `overflow-y` clips as the scroller it is
            let (ox, oy) = arena.overflow(slot);
            let clips_overflow = ox != Overflow::Visible || oy != Overflow::Visible;
            if element_root || (!rooted && slot != key.index && clips_overflow && !skip_overflow) {
                let mut bounds = padding_box(kernel, slot);
                // A clipped scroll root's allocation defines its visible bounds,
                // so rejection there is a leave, even when its CSS box is wider.
                if let Some(allocation) = root_clip {
                    bounds = clip(map(own, bounds), allocation)?;
                    transform = mul(own, transform);
                }
                if !element_root {
                    if ox == Overflow::Visible {
                        bounds[0] = f64::NEG_INFINITY;
                        bounds[2] = f64::INFINITY;
                    }
                    if oy == Overflow::Visible {
                        bounds[1] = f64::NEG_INFINITY;
                        bounds[3] = f64::INFINITY;
                    }
                }
                clipped = clip(
                    map(transform, clipped),
                    if element_root {
                        expand(bounds, margin)
                    } else {
                        bounds
                    },
                )?;
                transform = IDENTITY;
                rooted |= element_root;
            }
            if !rooted && slot != key.index {
                if let Some(bounds) = path_bounds(&s.rare.clip_path.resolved(f.width, f.height)) {
                    clipped = clip(map(transform, clipped), bounds)?;
                    transform = IDENTITY;
                }
            }
            if root_clip.is_none() {
                transform = mul(own, transform);
            }
            // A route's native scrollport wraps its authored CSS scroll root, so it lies above that root
            if root_clip.is_none()
                && (!rooted || (element_root && !scrolled.is_scrollport(kernel, slot)))
            {
                if let Some(bounds) = block_clip(kernel, scrolled, slot, f) {
                    let scrollport_root = root == Some(Root::Scrollport(arena.key(slot)));
                    let Some(visible) = clip(
                        map(transform, clipped),
                        if scrollport_root {
                            expand(bounds, margin)
                        } else {
                            bounds
                        },
                    ) else {
                        return Some((rooted, 0.0));
                    };
                    clipped = visible;
                    transform = IDENTITY;
                    rooted |= scrollport_root;
                }
            }
            let block_fixed = matches!(
                fixed_cb(kernel, slot),
                Some(exact_kernel::FixedContainingBlock::Block(_))
            );
            match shown_in(kernel, scrolled, slot, f) {
                Shown::Parent(up, to) => {
                    transform = mul(to, transform);
                    slot = up;
                    skip_overflow = block_fixed;
                }
                Shown::Viewport(to) => {
                    clipped = map(mul(to, transform), clipped);
                    if !rooted || element_root {
                        let Some(visible) = top_clip(scrolled, arena.key(slot), clipped) else {
                            return Some((rooted, 0.0));
                        };
                        clipped = visible;
                    }
                    if !rooted {
                        let env = arena.env();
                        let viewport = [
                            0.0,
                            0.0,
                            f64::from(env.viewport_width),
                            f64::from(env.viewport_height),
                        ];
                        clipped = clip(clipped, expand(viewport, margin))?;
                    }
                    return Some((true, ratio(clipped, area)));
                }
            }
        }
    };
    let (inside, ratio) = answer().unwrap_or((false, 0.0));
    (root, margin, inside, ratio)
}

fn padding_box(kernel: &Kernel, slot: u32) -> Rect {
    let arena = kernel.arena();
    let s = arena.style(slot);
    let f = arena.frame(slot);
    let border = |width, style| match style {
        exact_kernel::BorderStyle::None | exact_kernel::BorderStyle::Hidden => 0.0,
        _ => f64::from(width),
    };
    [
        border(s.border_width_left, s.border_style_left),
        border(s.border_width_top, s.border_style_top),
        f64::from(f.width) - border(s.border_width_right, s.border_style_right),
        f64::from(f.height) - border(s.border_width_bottom, s.border_style_bottom),
    ]
}

fn top_clip(scrolled: &Scrolled, key: NodeKey, rect: Rect) -> Option<Rect> {
    match scrolled.top_clip(key) {
        Some([x, y, w, h]) => clip(rect, [x, y, x + w, y + h]),
        None => Some(rect),
    }
}

pub(super) fn placed_transform(
    kernel: &Kernel,
    scrolled: &Scrolled,
    slot: u32,
    frame: Frame,
) -> exact_kernel::svg::transform::BoxTransform {
    let arena = kernel.arena();
    let own = arena.box_transform(slot, arena.style(slot), frame.width, frame.height);
    let Some(constraint) = kernel.sticky_constraint(arena.key(slot)) else {
        return own;
    };
    let Some(root) = arena.key_of(constraint.scroller) else {
        return own;
    };
    let s = arena.style(root.index);
    let implicit =
        !s.mask.has(StyleId::OverflowY) && arena.node_type(root.index).scrolls_by_default();
    let scroll =
        if implicit || s.overflow_x != Overflow::Visible || s.overflow_y != Overflow::Visible {
            scrolled.offset(root)
        } else if let Some((block, _)) = scrolled.placed_block(kernel, root.index) {
            let offset = block.offset.unwrap_or([0.0; 2]);
            let frame = arena.frame(root.index);
            (
                (offset[0] - f64::from(frame.x)).max(0.0),
                (offset[1] - f64::from(frame.y)).max(0.0),
            )
        } else if arena.is_root(root.index) {
            let frame = arena.frame(root.index);
            (
                scrolled.page.0 - f64::from(frame.x),
                scrolled.page.1 - f64::from(frame.y),
            )
        } else {
            (0.0, 0.0)
        };
    // Sticky placement is outside the box's own transform, as in the presenters.
    let (x, y) = constraint.offset((scroll.0 as f32, scroll.1 as f32));
    exact_kernel::svg::transform::BoxTransform {
        matrix: mul(shift(f64::from(x), f64::from(y)), own.matrix),
        singular: own.singular || !x.is_finite() || !y.is_finite(),
    }
}

fn map(m: Affine, r: Rect) -> Rect {
    [(r[0], r[1]), (r[2], r[1]), (r[0], r[3]), (r[2], r[3])]
        .into_iter()
        .map(|(x, y)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]))
        .fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |r, (x, y)| [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)],
        )
}
fn clip(a: Rect, b: Rect) -> Option<Rect> {
    let r = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (r.iter().all(|x| x.is_finite()) && r[0] <= r[2] && r[1] <= r[3]).then_some(r)
}
fn ratio(r: Rect, area: f64) -> f64 {
    if area == 0.0 {
        1.0
    } else {
        (((r[2] - r[0]) * (r[3] - r[1])) / area).clamp(0.0, 1.0)
    }
}
fn expand(r: Rect, text: &str) -> Rect {
    if text == "0px" {
        return r;
    }
    let mut lengths = [(0.0, false); 4];
    let mut count = 0;
    for word in text.split_whitespace() {
        if count == lengths.len() {
            return r;
        }
        let percentage = word.ends_with('%');
        let number = word
            .strip_suffix('%')
            .or_else(|| word.strip_suffix("px"))
            .unwrap_or(word);
        lengths[count] = (exact_num::parse_f64(number).unwrap_or(0.0), percentage);
        count += 1;
    }
    let sides = match &lengths[..count] {
        [a] => [*a; 4],
        [a, b] => [*a, *b, *a, *b],
        [a, b, c] => [*a, *b, *c, *b],
        [a, b, c, d] => [*a, *b, *c, *d],
        _ => return r,
    };
    // Chrome's rootMargin resolves vertical percentages against height,
    // horizontal ones against width (LLP 1001's recorded spec deviation).
    let basis = [r[3] - r[1], r[2] - r[0], r[3] - r[1], r[2] - r[0]];
    let sides = std::array::from_fn::<_, 4, _>(|i| {
        let (value, percentage) = sides[i];
        if percentage {
            value * basis[i] / 100.0
        } else {
            value
        }
    });
    [
        r[0] - sides[3],
        r[1] - sides[0],
        r[2] + sides[1],
        r[3] + sides[2],
    ]
}

fn path_bounds(path: &exact_kernel::clip::ClipPath) -> Option<Rect> {
    use exact_kernel::svg::{Path, Seg};
    let segments = path
        .commands()
        .iter()
        .filter_map(|(op, v)| match (*op, v.as_slice()) {
            ('M', [x, y]) => Some(Seg::Move(*x, *y)),
            ('L', [x, y]) => Some(Seg::Line(*x, *y)),
            ('C', [a, b, c, d, x, y]) => Some(Seg::Cubic(*a, *b, *c, *d, *x, *y)),
            ('Z', []) => Some(Seg::Close),
            _ => None,
        })
        .collect();
    Path(segments).bounds().map(|(x, y, w, h)| {
        [
            f64::from(x),
            f64::from(y),
            f64::from(x + w),
            f64::from(y + h),
        ]
    })
}

/// The native allocation's clip in its block root's border-box coordinates.
/// A placement without a block clips the ordinary frame in its parent's space.
/// Scrolling moves content inside this fixed allocation. None for implied
/// popover blocks, which supply layout space and allow visible overflow.
pub(crate) fn block_clip(
    kernel: &Kernel,
    scrolled: &Scrolled,
    slot: u32,
    frame: Frame,
) -> Option<[f64; 4]> {
    let view = kernel.arena().local_id(slot);
    if kernel.host_block_implied(view) {
        return None;
    }
    let placed = scrolled.placed_block(kernel, slot);
    if let Some((entry, parent)) = placed.filter(|(entry, _)| entry.clip_only) {
        let arena = kernel.arena();
        let up = arena.frame(parent);
        let (sx, sy) = scrolled.offset(arena.key(parent));
        let x = entry.rect[0] + f64::from(up.x) + sx - f64::from(frame.x);
        let y = entry.rect[1] + f64::from(up.y) + sy - f64::from(frame.y);
        return Some([x, y, x + entry.rect[2], y + entry.rect[3]]);
    }
    let (w, h) = kernel.host_block_size(view)?;
    let offset = placed
        .and_then(|(entry, _)| entry.offset)
        .unwrap_or([0.0; 2]);
    let (x, y) = (
        offset[0] - f64::from(frame.x),
        offset[1] - f64::from(frame.y),
    );
    Some([x, y, x + f64::from(w), y + f64::from(h)])
}
