//! Where an owner's root lies in its block by its own placement with nothing cleared (LLP 1123 D3, "A
//! root its own placement sets in"), which its clearance and its subtree's reach leave alone.
use super::{is_owner, reservation, BlockAxis, Held};
use crate::arena::NodeArena;
use crate::SafeAreaIgnore;

/// How far in from each edge of its block `held`'s root lies by its own placement with nothing cleared, top
/// right bottom left (D3, "A root its own placement sets in"), at least 0: on an edge its own rows pin (an
/// absolutely positioned root's inset with its margin there, an in-flow root's margin, and the far edge of a
/// root its own size fixes, pinned at the near one), how far in; 0 on an edge nothing pins, which follows its
/// content root's edge, on an axis its block does not size (a maximum, a region, its content), and for a row
/// that reads its containing block (a percentage, a container unit). An over-constrained root's end inset is ignored as CSS ignores it (CSS 2
/// §10.3.7, §10.6.4), and centring `auto` margins pin neither edge.
pub(crate) fn own_offset(arena: &NodeArena, held: &Held) -> [f32; 4] {
    own_placement(arena, held).0
}

/// [`own_offset`], with whether each edge's offset came from a fixed size on the
/// opposite edge (`block - near - size` or `block - far - size`), so region-bar
/// slots measure the root's border from the near clearance it shifts by rather
/// than adding clearance on the far edge.
pub(crate) fn own_placement(arena: &NodeArena, held: &Held) -> ([f32; 4], [bool; 4]) {
    use crate::style::Placing;
    let sizes = |axis: BlockAxis| {
        matches!(
            axis,
            BlockAxis::Is(_) | BlockAxis::Fill(_) | BlockAxis::Stretch(_)
        )
    };
    let axes = [sizes(held.block.width), sizes(held.block.height)];
    // A root whose own rows set no inset, margin or fixed size, as most do, is placed by none;
    // one whose rows read a container unit, an observation or its own local insets, each of which
    // moves with what its host clears, places nothing by them
    use crate::generated::StyleId::{
        Bottom, Height, Left, MarginBottom, MarginLeft, MarginRight, MarginTop, Right, Top, Width,
    };
    let style = arena.effective_style(held.slot);
    let mask = &style.mask;
    let rows = [
        Top,
        Right,
        Bottom,
        Left,
        MarginTop,
        MarginRight,
        MarginBottom,
        MarginLeft,
    ];
    let has_fixed_size = (mask.has(Width)
        && !matches!(
            style.width,
            crate::Dimension::Auto | crate::Dimension::Percent(_)
        ))
        || (mask.has(Height)
            && !matches!(
                style.height,
                crate::Dimension::Auto | crate::Dimension::Percent(_)
            ));
    let readers = &arena.readers;
    if !axes.contains(&true)
        || (!rows.iter().any(|&r| mask.has(r)) && !has_fixed_size)
        || readers.container.contains(held.slot)
        || readers.observed.contains_key(&held.slot)
    {
        return ([0.0; 4], [false; 4]);
    }
    let rows = crate::style::placement_rows(arena, held.slot);
    let lengths = [held.block.width.length(), held.block.height.length()];
    let rtl = crate::kernel::owner::rtl(arena, held.slot);
    let px = |p: Placing| match p {
        Placing::Length(v) => Some(v),
        _ => None,
    };
    let mut out = [0.0f32; 4];
    let mut from_size = [false; 4];
    let blocks = [held.block.width, held.block.height];
    for axis in (0..2).filter(|&a| axes[a]) {
        let (start, end) = if axis == 0 { (3, 1) } else { (0, 2) };
        // An axis any of whose rows reads its containing block places nothing on either edge
        let rows_here = [
            rows.inset[start],
            rows.inset[end],
            rows.margin[start],
            rows.margin[end],
            rows.size[axis],
        ];
        if rows_here.contains(&Placing::Reads) {
            continue;
        }
        // A block that sizes the root itself (`Fill`, and `Stretch` for an automatic size) leaves its start pin
        // alone to place it, its own size and end inset given way (`apply`)
        let given = match blocks[axis] {
            BlockAxis::Fill(_) => true,
            BlockAxis::Stretch(_) => rows.size[axis] == Placing::Auto,
            _ => false,
        };
        let (block, size) = (lengths[axis], px(rows.size[axis]).filter(|_| !given));
        let auto = |e: usize| rows.margin[e] == Placing::Auto;
        let margin = |e: usize| {
            if auto(e) {
                Some(0.0)
            } else {
                px(rows.margin[e])
            }
        };
        let pin = |e: usize| px(rows.inset[e]).zip(margin(e)).map(|(i, m)| i + m);
        let (near, far) = match rows.out_of_flow {
            true => match (px(rows.inset[start]), px(rows.inset[end]), size) {
                (Some(_), Some(_), Some(_)) if auto(start) || auto(end) => (None, None),
                (Some(_), Some(_), Some(_)) if axis == 0 && rtl => (None, pin(end)),
                (Some(_), Some(_), Some(_)) => (pin(start), None),
                _ => (pin(start), pin(end)),
            },
            // In flow, margins place it, and an automatic width stretches between them; a fixed width sits at
            // the start edge of its direction, and `auto` margins centre it
            false => match (axis, rows.size[axis]) {
                (0, Placing::Auto) => (margin(start), margin(end)),
                (0, Placing::Length(_)) if auto(start) || auto(end) => (None, None),
                (0, Placing::Length(_)) if rtl => (None, margin(end)),
                (0, Placing::Length(_)) => (margin(start), None),
                (1, _) => (margin(start), None),
                _ => (None, None),
            },
        };
        let far = far.filter(|_| !given);
        let (near, far, near_sized, far_sized) = match (near, far, size) {
            (Some(n), None, Some(w)) => (Some(n), Some(block - n - w), false, true),
            (None, Some(f), Some(w)) => (Some(block - f - w), Some(f), true, false),
            (near, far, _) => (near, far, false, false),
        };
        out[start] = near.map_or(0.0, |v: f32| v.max(0.0));
        out[end] = far.map_or(0.0, |v: f32| v.max(0.0));
        from_size[start] = near_sized && near.is_some_and(|v| v >= 0.0);
        from_size[end] = far_sized && far.is_some_and(|v| v >= 0.0);
        // A pair of offsets that crosses the block places nothing a band could clear
        if out[start] + out[end] > block {
            (out[start], out[end]) = (0.0, 0.0);
            (from_size[start], from_size[end]) = (false, false);
        }
    }
    (out, from_size)
}

/// [`cleared_taking_at`] with both container-ignore and keyboard cover active.
pub(crate) fn cleared_at(arena: &NodeArena, held: &Held, offset: [f32; 4]) -> [f32; 4] {
    cleared_taking_at(arena, held, offset, true, true)
}

/// How far past its content root's edge `held`'s root begins its bars'
/// slots (LLP 1123 D12), given its placement `offset` and clearance `clear`:
/// on an edge it takes, past what its host would clear there had it not taken
/// it, as a bar pinned to the controller view's safe-area guide lies past the
/// band its content reaches under; 0 on every other edge, and for a root with
/// no bars.
pub(crate) fn bar_slots_at(
    arena: &NodeArena,
    held: &Held,
    offset: [f32; 4],
    clear: [f32; 4],
) -> [f32; 4] {
    if !is_owner(arena, held) || !super::super::bar::has_bars(arena, held.slot) {
        return [0.0; 4];
    }
    let untaken = cleared_taking_at(arena, held, offset, false, true);
    std::array::from_fn(|e| (untaken[e] - clear[e]).max(0.0))
}

/// Where a region bar of `held`'s root lies on each edge (LLP 1123 D12,
/// "Region"), in Taffy patch 81's terms: how far in from the root's edge its
/// slot begins, less than 0 where UIKit's bar layout region lies in the band
/// the host clears, and how far in from the two edges beside it the slot
/// runs, as its host reported the region on the owner's view less the
/// clearance `clear` there. On the bottom of a root that clears the
/// keyboard the slot rests on the deeper of the region and the keyboard's
/// top, the region's sides kept, since the owner view's region does not
/// follow the keyboard (D7). `None` on an edge with no region, and for a
/// root that is no owner or has no bars.
pub(crate) fn region_slots_at(
    arena: &NodeArena,
    held: &Held,
    offset: [f32; 4],
    from_size: [bool; 4],
    clear: [f32; 4],
) -> [Option<[f32; 3]>; 4] {
    let regions = arena.observations.bars.regions.get(&held.slot);
    let Some(regions) =
        regions.filter(|_| is_owner(arena, held) && super::super::bar::has_bars(arena, held.slot))
    else {
        return [None; 4];
    };
    let cover = super::super::keyboard::cover(arena, held.slot);
    // Each distance from the root's own border edge: an edge derived from a fixed size on the
    // opposite pin shifts with that opposite edge's clearance rather than adding its own clearance
    let edge: [f32; 4] = std::array::from_fn(|e| match from_size[e] {
        true => offset[e] - clear[e ^ 2],
        false => clear[e] + offset[e],
    });
    std::array::from_fn(|e| {
        regions[e].map(|r| {
            let (a, b) = if e % 2 == 0 { (3, 1) } else { (0, 2) };
            [
                r.distance.max(cover[e]) - edge[e],
                r.sides[0] - edge[a],
                r.sides[1] - edge[b],
            ]
        })
    })
}

/// Clearance with the edges its root takes of the container region taken,
/// where `taking`, or none of them.
pub(crate) fn cleared_taking(
    arena: &NodeArena,
    held: &Held,
    taking: bool,
    with_keys: bool,
) -> [f32; 4] {
    if !is_owner(arena, held) {
        return [0.0; 4];
    }
    cleared_taking_at(arena, held, own_offset(arena, held), taking, with_keys)
}

/// Whether `owner` declares `navigationBar="transparent"`, whose clear bar leaves the top band
/// uncleared on the route's content root and un-inset on its scrollers while preserving
/// `--exact-safe-area-inset-top` observations inside them.
pub(crate) fn transparent_bar(arena: &NodeArena, owner: u32) -> bool {
    arena.props(owner).str(crate::PropId::NavigationBar) == Some("transparent")
}

pub(crate) fn cleared_taking_at(
    arena: &NodeArena,
    held: &Held,
    offset: [f32; 4],
    taking: bool,
    with_keys: bool,
) -> [f32; 4] {
    if !is_owner(arena, held) {
        return [0.0; 4];
    }
    let band = arena.observations.band(held.slot).unwrap_or([0.0; 4]);
    let mut taken = match taking {
        true => super::super::ignore::edges(arena, held.slot, SafeAreaIgnore::Container),
        false => [false; 4],
    };
    if taking && transparent_bar(arena, held.slot) {
        taken[0] = true;
    }
    let band = std::array::from_fn(|e| if taken[e] { 0.0 } else { band[e] });
    let cover = if with_keys {
        super::super::keyboard::cover(arena, held.slot)
    } else {
        [0.0; 4]
    };
    // A root its own placement sets in from an edge clears only what its box does not of the band
    // and the keyboard there, as UIKit gives a view the safe area its own frame overlaps; its
    // padding stacks after, with UIKit's child-controller floor applied through `effective_reserved`
    let r = reservation::effective_reserved(arena, held.slot).unwrap_or_default();
    let covered = r.inside_covered(band, cover);
    std::array::from_fn(|e| (covered[e] - r.padding[e] - offset[e]).max(0.0) + r.padding[e])
}

/// How far in from each edge of its block `slot`'s root lies by its own placement as of its last
/// layout (`Held.offset`, [`own_offset`]), 0 for a box that is no content owner's root.
pub(crate) fn root_offset(arena: &NodeArena, slot: u32) -> [f32; 4] {
    match arena.blocks.held(slot).filter(|b| is_owner(arena, b)) {
        Some(held) => held.offset.unwrap_or_else(|| own_offset(arena, held)),
        None => [0.0; 4],
    }
}

/// A `Content` axis's root percentages, which its answer would decide, as
/// CSS takes a cyclic percentage (CSS Sizing 3 §5.2.1): `auto` for a
/// preferred size and `none` for a maximum that holds one, and a minimum's
/// percentage terms resolved against zero. A length and a sizing keyword
/// keep theirs.
pub(super) fn cyclic(block: super::HostBlock, s: &mut taffy::style::Style) {
    use crate::style::{calc_has_percent, resolve_calc};
    use taffy::style::CompactLength;
    use taffy::util::MaybeResolve;
    let is_cyclic = |d: taffy::Dimension| {
        let raw = d.into_raw();
        raw.tag() == CompactLength::PERCENT_TAG
            || (raw.has_calc() && calc_has_percent(raw.calc_value()))
    };
    let clear =
        |size: &mut taffy::Dimension, min: &mut taffy::Dimension, max: &mut taffy::Dimension| {
            if is_cyclic(*size) {
                *size = taffy::Dimension::auto();
            }
            if is_cyclic(*min) {
                // A length, zero included: `auto` would let an aspect ratio's automatic minimum grow the box to its content
                let floor = min.maybe_resolve(Some(0.0), resolve_calc).unwrap_or(0.0);
                *min = taffy::Dimension::length(floor.max(0.0));
            }
            if is_cyclic(*max) {
                *max = taffy::Dimension::auto();
            }
        };
    if let BlockAxis::Content(_) = block.width {
        clear(
            &mut s.size.width,
            &mut s.min_size.width,
            &mut s.max_size.width,
        );
    }
    if let BlockAxis::Content(_) = block.height {
        clear(
            &mut s.size.height,
            &mut s.min_size.height,
            &mut s.max_size.height,
        );
    }
}

impl crate::Kernel {
    /// Each content owner's root with how far in from each edge of its block its own placement
    /// put it with nothing cleared as of its last layout, top right bottom left (D3,
    /// [`own_offset`]): where a host measures the root without the clearance, which a change of
    /// that clearance cannot move.
    pub fn root_offsets(&self) -> Vec<(crate::ViewId, [f32; 4])> {
        let arena = &self.arena;
        let owners = arena.blocks.list.iter().filter(|b| is_owner(arena, b));
        owners
            .map(|b| {
                (
                    arena.local_id(b.slot),
                    b.offset.unwrap_or_else(|| own_offset(arena, b)),
                )
            })
            .collect()
    }

    /// Each content owner's root with what the host clears from its allocation edges for its
    /// content root, top right bottom left, independent of the root's own placement offset
    /// (`cleared_taking_at` with zero offset; LLP 1123 D3, D4, D11): what a host viewport spanning
    /// the owner's full allocation (`IntoView`'s page alignment) aligns clear of.
    pub fn owner_cleared(&self) -> Vec<(crate::ViewId, [f32; 4])> {
        let arena = &self.arena;
        arena
            .blocks
            .list
            .iter()
            .filter(|b| is_owner(arena, b))
            .map(|b| {
                (
                    arena.local_id(b.slot),
                    cleared_taking_at(arena, b, [0.0; 4], true, true),
                )
            })
            .collect()
    }

    /// The allocation rectangle of `view`'s block in its layout space (`origin` and `used` size)
    /// when `view` is a content owner (LLP 1123 D2, D3). Returns `None` when `view` is not an
    /// owner (including top-layer and bar-item boxes), its block is hidden, or its block has zero
    /// size.
    pub fn owner_block(&self, view: crate::ViewId) -> Option<crate::Frame> {
        let slot = self.arena.slot_of(view)?;
        let held = self.arena.blocks.held(slot)?;
        if !is_owner(&self.arena, held)
            || held.bar_item
            || held.hidden
            || held.used.0 <= 0.0
            || held.used.1 <= 0.0
        {
            return None;
        }
        Some(crate::Frame {
            x: held.origin.0,
            y: held.origin.1,
            width: held.used.0,
            height: held.used.1,
        })
    }

    /// Where a top-layer box laid out in the viewport's block sits in a
    /// viewport `width` by `height`, as a fixed box does by its authored
    /// insets (the block unset them, so its frame is at its margins): a
    /// side's inset from that side, its margin past it; with both insets an
    /// `auto` margin takes the room left, two sharing it; no inset on an
    /// axis, at its margin. Its border box's origin; `None` when the kernel
    /// implies no block for `view`.
    pub fn top_layer_origin(
        &self,
        view: crate::ViewId,
        (width, height): (f32, f32),
    ) -> Option<(f32, f32)> {
        if !self.host_block_implied(view) {
            return None;
        }
        let height = self.arena.slot_of(view).map_or(height, |slot| {
            (height
                - super::super::keyboard::modal_dialog_occupancy(
                    &self.arena,
                    slot,
                    (width, height),
                ))
            .max(0.0)
        });
        self.viewport_origin(view, (width, height))
    }

    /// Viewport border-box origin for a top-layer box (CSS 2 §10.3.7 and
    /// §10.6.4), whether its block is implied or host-supplied (e.g.
    /// `BlockAxis::Inset`).
    pub fn viewport_origin(&self, view: crate::ViewId, viewport: (f32, f32)) -> Option<(f32, f32)> {
        let node = self.node(view)?;
        let f = node.frame;
        let used = self.host_block_size(view)?;
        // Margins as laid out: `keep_inline` leaves `f.x` at `left + margin.left`.
        let tree = self
            .layout
            .as_deref()
            .and_then(crate::layout::LayoutMirror::tree_ref);
        let laid = self.arena.taffy(node.key.index).zip(tree);
        let margin = laid.map_or(
            [f.y, used.0 - f.x - f.width, used.1 - f.y - f.height, f.x],
            |(n, t)| {
                let m = t.layout(n).margin;
                [m.top, m.right, m.bottom, m.left]
            },
        );
        self.viewport_origin_measured(view, viewport, (f.width, f.height), margin)
    }

    /// Viewport border-box origin for a top-layer box given its measured
    /// border-box `size` and resolved `[top, right, bottom, left]` `margin`
    /// (CSS 2 §10.3.7 and §10.6.4), without requiring the trial block to be
    /// committed onto the kernel first.
    pub fn viewport_origin_measured(
        &self,
        view: crate::ViewId,
        (width, height): (f32, f32),
        size: (f32, f32),
        margin: [f32; 4],
    ) -> Option<(f32, f32)> {
        let node = self.node(view)?;
        let env = self.arena.env_of(node.key.index);
        let (s, env) = (node.style, &*env);
        let (starts, ends) = ((margin[3], margin[0]), (margin[1], margin[2]));
        let length = |d: crate::Dimension, basis: f32| {
            (d.resolve(env) != crate::Dimension::Auto).then(|| d.at_basis(env, basis))
        };
        let auto = |m: crate::Dimension| m.resolve(env) == crate::Dimension::Auto;
        // The initial containing block's direction, the document's (CSS 2
        // §10.3.7; `<html dir>` on the web, not the app's root `main`): which
        // inset wins when both are written and neither margin is `auto`, which
        // margin is zero when two `auto` ones would be negative, and which
        // edge is the static inline start when neither inset is written.
        let rtl = self.arena.document_style.direction == crate::generated::Direction::Rtl;
        let modal_dialog = node.props.str(crate::PropId::SemanticTag) == Some("dialog")
            && node.props.str(crate::PropId::Popover).is_none();
        // CSS 2 §10.3.7 and §10.6.4: with both insets, an `auto` margin
        // takes the room left and two share it; across, a negative share
        // leaves the start margin zero (the end one in RTL), down it stays.
        // Center modal dialogs without explicit insets like HTML `inset: 0; margin: auto`.
        let axis = |inset: [crate::Dimension; 2],
                    margin: [crate::Dimension; 2],
                    at: f32,
                    size: f32,
                    end_margin: f32,
                    room: f32,
                    across: bool| {
            let from_end = |end: f32| room - end - end_margin - size;
            match (
                length(inset[0].clone(), room),
                length(inset[1].clone(), room),
            ) {
                (Some(start), Some(end)) => {
                    // CSS Position 3 §4.1: floor a negative IMCB to 0 at its
                    // start edge (the right edge in RTL across).
                    let (imcb_start, imcb_end) = if across && rtl {
                        let imcb_end = room - end;
                        (start.min(imcb_end), imcb_end)
                    } else {
                        (start, (room - end).max(start))
                    };
                    let from_imcb_end = imcb_end - end_margin - size;
                    match (auto(margin[0].clone()), auto(margin[1].clone())) {
                        (true, true) => {
                            let share = (imcb_end - imcb_start - size) / 2.0;
                            match (across && share < 0.0, rtl) {
                                (true, false) => imcb_start,
                                (true, true) => imcb_end - size,
                                (false, _) => imcb_start + share,
                            }
                        }
                        (true, false) => from_imcb_end,
                        (false, true) => imcb_start + at,
                        (false, false) if across && rtl => from_imcb_end,
                        (false, false) => imcb_start + at,
                    }
                }
                (Some(start), None) => start + at,
                (None, Some(end)) => from_end(end),
                (None, None) if modal_dialog => ((room - size) / 2.0).max(0.0),
                // CSS 2 §10.3.7: with neither inset the box sits at its
                // static position, the viewport's inline start, which is its
                // right edge in right-to-left text.
                (None, None) if across && rtl => from_end(0.0),
                (None, None) => at,
            }
        };
        let x = axis(
            node.physical_sides(crate::style::sides::Pair::Inset),
            node.physical_sides(crate::style::sides::Pair::Margin),
            starts.0,
            size.0,
            ends.0,
            width,
            true,
        );
        let y = axis(
            [s.top.clone(), s.bottom.clone()],
            [s.margin_top.clone(), s.margin_bottom.clone()],
            starts.1,
            size.1,
            ends.1,
            height,
            false,
        );
        Some((x, y))
    }
}
