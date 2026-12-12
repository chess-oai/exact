//! Region sizing and placement for painted invoker popovers (LLP 1021 D2).
use super::BlockTactic;
use crate::{
    BlockAxis, BlockMeasure, Dimension, Direction, Env, HostBlock, PositionArea, StyleId,
    StyleProps,
};

impl PositionArea {
    /// Accept CSS case and whitespace in the admitted keyword order.
    pub fn from_css(text: &str) -> Option<Self> {
        Self::from_name(text).or_else(|| {
            let mut words = text.split_ascii_whitespace();
            match (words.next()?, words.next(), words.next()) {
                (word, None, _) => Self::from_name(&word.to_ascii_lowercase()),
                (first, Some(second), None) => Self::from_name(&format!(
                    "{} {}",
                    first.to_ascii_lowercase(),
                    second.to_ascii_lowercase()
                )),
                _ => None,
            }
        })
    }
}

/// Resolve a logical `position-area` to its physical twin in the containing
/// block's writing direction (CSS Anchor Positioning 1 §3.1; LLP 1021 D2).
/// Physical values, `none` and `center` return unchanged.
pub const fn resolve(area: PositionArea, containing_block: Direction) -> PositionArea {
    use PositionArea::*;
    let (ltr, rtl) = match area {
        BlockEndSpanInlineEnd => (BottomSpanRight, BottomSpanLeft),
        BlockEnd => (Bottom, Bottom),
        BlockEndSpanAll => (BottomSpanAll, BottomSpanAll),
        BlockStartSpanInlineEnd => (TopSpanRight, TopSpanLeft),
        BlockStart => (Top, Top),
        BlockStartSpanAll => (TopSpanAll, TopSpanAll),
        InlineEndSpanBlockEnd => (RightSpanBottom, LeftSpanBottom),
        BlockEndSpanInlineStart => (BottomSpanLeft, BottomSpanRight),
        BlockStartSpanInlineStart => (TopSpanLeft, TopSpanRight),
        InlineStart => (Left, Right),
        InlineEnd => (Right, Left),
        InlineStartSpanBlockStart => (LeftSpanTop, RightSpanTop),
        InlineStartSpanBlockEnd => (LeftSpanBottom, RightSpanBottom),
        InlineStartSpanAll => (LeftSpanAll, RightSpanAll),
        InlineEndSpanBlockStart => (RightSpanTop, LeftSpanTop),
        InlineEndSpanAll => (RightSpanAll, LeftSpanAll),
        BlockStartInlineStart => (TopLeft, TopRight),
        BlockStartInlineEnd => (TopRight, TopLeft),
        BlockEndInlineStart => (BottomLeft, BottomRight),
        BlockEndInlineEnd => (BottomRight, BottomLeft),
        None | BottomSpanRight | Bottom | BottomSpanAll | TopSpanRight | Top | TopSpanAll
        | Center | RightSpanBottom | BottomSpanLeft | TopSpanLeft | Left | Right | LeftSpanTop
        | LeftSpanBottom | LeftSpanAll | RightSpanTop | RightSpanAll | TopLeft | TopRight
        | BottomLeft | BottomRight => (area, area),
    };
    match containing_block {
        Direction::Ltr => ltr,
        Direction::Rtl => rtl,
    }
}

type Rect = (f32, f32, f32, f32);
const DEFAULT_FALLBACKS: &str = "flip-block, flip-inline, flip-block flip-inline";

/// The selected option belongs to one opening and survives anchor movement and resize.
#[derive(Clone, Default)]
pub struct History {
    choice: usize,
    inputs: Option<Options>,
    scroll: Option<(f32, f32)>,
}
#[derive(Clone)]
struct Options {
    authored: PositionArea,
    resolved: PositionArea,
    fallbacks: String,
    margins: [Dimension; 4],
    sizing: [Dimension; 6],
    size: (f32, f32),
}
impl Options {
    fn preserves_choice(&self, other: &Self) -> bool {
        (self.authored == other.authored || self.resolved == other.resolved)
            && self.fallbacks == other.fallbacks
            && self.margins == other.margins
            && self.sizing == other.sizing
            && self.size == other.size
    }
}

/// A border box's origin, and the region and tactic to retain for its final layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The border box's viewport origin.
    pub origin: (f32, f32),
    /// The selected region, or `None` to retain the implied viewport block.
    pub block: Option<HostBlock>,
}
#[derive(Clone, Copy)]
struct Attempt {
    placement: Placement,
    outer: Rect,
    sides: (i8, i8),
    region: Rect,
}

/// Measure each option in its inset-modified containing block and keep the first
/// whose margin box fits. The current fitting option survives movement; if none
/// fits, its overflow alignment wins. `measure` is `Kernel::measure_block` on the
/// popover after the page's layout. The caller retains the returned block and lays
/// out again before using the origin, so descendants and percentages agree.
/// `scroll` sums the offsets between the invoker and its viewport; the selected
/// option keeps its sizing basis while that scroll moves it.
/// `containing_block` is the writing direction of the popover's containing
/// block (for a top-layer popover, the document's `direction`). It resolves
/// logical areas, the unauthored default, fallbacks and overflow start edges.
#[allow(clippy::too_many_arguments)]
pub fn place<E>(
    style: &StyleProps,
    env: &Env,
    containing_block: Direction,
    anchor: Rect,
    viewport: (f32, f32),
    scroll: (f32, f32),
    history: &mut History,
    mut measure: impl FnMut(HostBlock) -> Result<BlockMeasure, E>,
) -> Result<Placement, E> {
    let rtl = containing_block == Direction::Rtl;
    let said = style.mask.union(style.written);
    let authored = said.has(StyleId::PositionArea);
    let effective = if authored {
        style.position_area
    } else {
        PositionArea::BlockEndSpanInlineEnd
    };
    let resolved = resolve(effective, containing_block);
    debug_assert!(
        resolve(resolved, Direction::Ltr) == resolved
            && resolve(resolved, Direction::Rtl) == resolved
    );
    let area = resolved.name();
    let fallbacks = if said.has(StyleId::PositionTryFallbacks) {
        style.position_try_fallbacks.css()
    } else if authored {
        "none".into()
    } else {
        DEFAULT_FALLBACKS.into()
    };
    let block = |width, height, tactic| HostBlock {
        width: BlockAxis::Region(width),
        height: BlockAxis::Region(height),
        tactic,
    };
    // Use the whole block's size for invalidation, independent of the chosen
    // region and tactic (which may have exchanged width and height).
    let whole = if area == "none" {
        HostBlock {
            width: BlockAxis::Fit(viewport.0),
            height: BlockAxis::Fit(viewport.1),
            tactic: BlockTactic::default(),
        }
    } else {
        block(viewport.0, viewport.1, BlockTactic::default())
    };
    let measured = measure(whole)?;
    if area == "none" {
        *history = History::default();
        let m = measured.margin;
        let outer = (
            measured.border.0 + m[1] + m[3],
            measured.border.1 + m[0] + m[2],
        );
        return Ok(Placement {
            origin: (
                anchor.0.min(viewport.0 - outer.0).max(0.) + m[3],
                (anchor.1 + anchor.3).min(viewport.1 - outer.1).max(0.) + m[0],
            ),
            block: None,
        });
    }
    let size = measured.border;
    let options = Options {
        authored: effective,
        resolved,
        fallbacks,
        margins: [
            style.margin_top.clone(),
            style.margin_right.clone(),
            style.margin_bottom.clone(),
            style.margin_left.clone(),
        ]
        .map(|d| d.resolve(env)),
        sizing: [
            style.width.clone(),
            style.height.clone(),
            style.min_width.clone(),
            style.min_height.clone(),
            style.max_width.clone(),
            style.max_height.clone(),
        ]
        .map(|d| d.resolve(env)),
        size,
    };
    let tries: Vec<_> = std::iter::once("none")
        .chain(
            options
                .fallbacks
                .split(',')
                .map(str::trim)
                .filter(|s| *s != "none"),
        )
        .collect();
    let base = axes(area);
    // Changing only the containing block's direction, or making the effective
    // area explicit in its physical twin, keeps the selected fallback and
    // remeasures it before trying the base again (CSS Anchor Positioning 1 §6.5).
    if !history
        .inputs
        .as_ref()
        .is_some_and(|prev| prev.preserves_choice(&options))
    {
        history.choice = 0;
        history.scroll = None;
    }
    debug_assert!(history.choice < tries.len());
    let mut attempt = |index: usize, anchor: Rect| -> Result<Attempt, E> {
        let (x, y, sides) = flipped(tries[index], base, [0, 1, 2, 3], rtl);
        let r = region((x, y), anchor, viewport);
        let block = block(
            r.2,
            r.3,
            BlockTactic::from_sides(sides).expect("ordered flips"),
        );
        let measured = measure(block)?;
        let (size, m) = (measured.border, measured.margin);
        let outer = (size.0 + m[1] + m[3], size.1 + m[0] + m[2]);
        let corner = (
            at(x, anchor.0, anchor.0 + anchor.2, outer.0, viewport.0),
            at(y, anchor.1, anchor.1 + anchor.3, outer.1, viewport.1),
        );
        Ok(Attempt {
            placement: Placement {
                origin: (corner.0 + m[3], corner.1 + m[0]),
                block: Some(block),
            },
            outer: (corner.0, corner.1, outer.0, outer.1),
            sides: (x, y),
            region: r,
        })
    };
    // CSS remembers the scroll at selection (§5.2). Scrolling translates that
    // option's box; it does not change its percentage or fit-content basis.
    let remembered = *history.scroll.get_or_insert(scroll);
    let shift = (scroll.0 - remembered.0, scroll.1 - remembered.1);
    let then = (anchor.0 + shift.0, anchor.1 + shift.1, anchor.2, anchor.3);
    let current = attempt(history.choice, then)?;
    let mut moved = current;
    moved.placement.origin.0 -= shift.0;
    moved.placement.origin.1 -= shift.1;
    moved.outer.0 -= shift.0;
    moved.outer.1 -= shift.1;
    moved.region = region(moved.sides, anchor, viewport);
    let placement = if fits(&moved, viewport) {
        moved.placement
    } else {
        let mut selected = None;
        for index in (0..tries.len()).filter(|i| *i != history.choice) {
            let candidate = attempt(index, anchor)?;
            if fits(&candidate, viewport) {
                selected = Some((index, candidate.placement));
                break;
            }
        }
        if let Some((index, placement)) = selected {
            history.choice = index;
            history.scroll = Some(scroll);
            placement
        } else {
            let origin = overflowed(current, then, rtl, viewport);
            Placement {
                origin: (origin.0 - shift.0, origin.1 - shift.1),
                ..current.placement
            }
        }
    };
    history.inputs = Some(options);
    Ok(placement)
}

/// Place a box that has no host block from the size its ordinary layout gave it.
pub fn origin(
    style: &StyleProps,
    env: &Env,
    containing_block: Direction,
    anchor: Rect,
    size: (f32, f32),
    viewport: (f32, f32),
    history: &mut History,
) -> (f32, f32) {
    // Without a host block, percentage and auto margins are not resolved against a region.
    let margins = [
        style.margin_top.clone(),
        style.margin_right.clone(),
        style.margin_bottom.clone(),
        style.margin_left.clone(),
    ]
    .map(|d| match d.resolve(env) {
        Dimension::Points(n) => n,
        _ => 0.,
    });
    place(
        style,
        env,
        containing_block,
        anchor,
        viewport,
        (0., 0.),
        history,
        |block| {
            Ok::<_, std::convert::Infallible>(BlockMeasure {
                border: size,
                used: size,
                margin: block.tactic.0.map(|i| margins[usize::from(i)]),
                ..Default::default()
            })
        },
    )
    .unwrap()
    .origin
}

fn band(side: i8, low: f32, high: f32, end: f32) -> (f32, f32) {
    let (min, max) = (0f32.min(low), end.max(high));
    match side {
        -2 => (min, low),
        -1 => (min, high),
        1 => (low, max),
        2 => (high, max),
        -3 | 3 => (low, high),
        _ => (min, max),
    }
}
fn region(sides: (i8, i8), anchor: Rect, viewport: (f32, f32)) -> Rect {
    let x = band(sides.0, anchor.0, anchor.0 + anchor.2, viewport.0);
    let y = band(sides.1, anchor.1, anchor.1 + anchor.3, viewport.1);
    (x.0, y.0, (x.1 - x.0).max(0.), (y.1 - y.0).max(0.))
}
fn fits(a: &Attempt, viewport: (f32, f32)) -> bool {
    let axis = |side: i8, low: f32, length: f32, start: f32, room: f32, end: f32| {
        // anchor-center may overflow the anchor's cell inside the viewport.
        let (start, end) = if side.abs() == 3 {
            (0., end)
        } else {
            (start, start + room)
        };
        low >= start - 0.01 && low + length <= end + 0.01
    };
    axis(
        a.sides.0, a.outer.0, a.outer.2, a.region.0, a.region.2, viewport.0,
    ) && axis(
        a.sides.1, a.outer.1, a.outer.3, a.region.1, a.region.3, viewport.1,
    )
}

fn axes(area: &str) -> (i8, i8) {
    if area == "none" {
        return (1, 2);
    }
    if area == "center" {
        return (3, 3);
    }
    let (mut x, mut y) = (0, 0);
    for word in area.split_ascii_whitespace() {
        match word {
            "left" => x = -2,
            "right" => x = 2,
            "top" => y = -2,
            "bottom" => y = 2,
            "span-left" => x = -1,
            "span-right" => x = 1,
            "span-top" => y = -1,
            "span-bottom" => y = 1,
            _ => {}
        }
    }
    (x, y)
}

fn flipped<T: Copy>(
    option: &str,
    (mut x, mut y): (i8, i8),
    mut m: [T; 4],
    rtl: bool,
) -> (i8, i8, [T; 4]) {
    for word in option.split_ascii_whitespace() {
        match word {
            "flip-block" => {
                y = -y;
                m.swap(0, 2);
            }
            "flip-inline" => {
                x = -x;
                m.swap(1, 3);
            }
            "flip-start" if rtl => {
                (x, y) = (-y, -x);
                m = [m[1], m[0], m[3], m[2]];
            }
            "flip-start" => {
                std::mem::swap(&mut x, &mut y);
                m = [m[3], m[2], m[1], m[0]];
            }
            _ => {}
        }
    }
    (x, y, m)
}

fn at(side: i8, low: f32, high: f32, length: f32, end: f32) -> f32 {
    match side {
        -2 => low - length,
        -1 => high - length,
        1 => low,
        2 => high,
        _ => ((low + high - length) / 2.).min(end - length).max(0.),
    }
}

fn overflowed(a: Attempt, anchor: Rect, rtl: bool, viewport: (f32, f32)) -> (f32, f32) {
    fn limit(side: i8, low: f32, high: f32, end: f32) -> (f32, f32) {
        // The overflow limit rect is the viewport together with the position
        // area (CSS Box Alignment §4.4.1.2; LLP 1021 D2).
        let (start, stop) = band(side, low, high, end);
        (0f32.min(start), end.max(stop))
    }
    fn shifted(at: f32, length: f32, range: (f32, f32), start_high: bool) -> f32 {
        if start_high {
            at.max(range.0).min(range.1 - length)
        } else {
            at.min(range.1 - length).max(range.0)
        }
    }
    let rect = a.outer;
    let point = a.placement.origin;
    let x = shifted(
        rect.0,
        rect.2,
        limit(a.sides.0, anchor.0, anchor.0 + anchor.2, viewport.0),
        rtl,
    );
    let y = shifted(
        rect.1,
        rect.3,
        limit(a.sides.1, anchor.1, anchor.1 + anchor.3, viewport.1),
        false,
    );
    (point.0 + x - rect.0, point.1 + y - rect.1)
}

#[cfg(test)]
#[path = "area_tests.rs"]
mod tests;
