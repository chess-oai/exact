//! The area a box observes and takes (LLP 1123 D9, D13): the space it lies in,
//! the band its holder gives that space, and what of the band and of its
//! ancestors' reservations reaches it past the scrollers above it. A scroller
//! that passes the area on an edge by D4 ignore carries what reaches its
//! scrollport there to its content's edge, where its scrollable overflow
//! reaches at offset zero (`scroll_extent::scroll_ranges`): so a box at the
//! content's end observes it, as UIKit gives the views in a scroll view's one
//! content view, and a box at the port's end with content after it does not.
//! For reach, extension, and nested scroller terms (`Pass::Drawable`), a
//! reached scroller also passes the incoming area across an axis it does not
//! scroll on up to its reached scrollport edge (D13). The readers' solve
//! (`observe.rs`), what boxes that ignore take (`ignore.rs`), native targets
//! (`targets.rs`), and scroll terms (`scroll_terms.rs`) all share this walk.
use super::block::reservation;
use super::ignore;
use super::Kernel;
use crate::arena::NodeArena;
use crate::generated::StyleProps;
use crate::{Overflow, StyleId};

/// Which area [`walk`] computes for a box: the area it observes for layout
/// (D9: a scroller passes an edge only by D4 ignore), or the area it may draw
/// into for reach, extension, and nested scroller terms (D13: a reached
/// scroller also passes a non-scrolling axis up to its reached scrollport).
#[derive(Clone, Copy)]
pub(super) enum Pass<'a> {
    Observed,
    Drawable(&'a Kernel),
}

/// The area reaching a box on each edge, top right bottom left (D9, D13, D14).
pub(super) struct Reached {
    /// Outer and inner sides of the incoming area from the space's edges.
    pub(super) sides: [[f32; 2]; 4],
    /// Whether an ancestor's reservations or bars lie in the area on each edge.
    pub(super) reserving: [bool; 4],
    /// Whether the space's band reaches the box past the scrollers above it.
    pub(super) band_reaches: [bool; 4],
    /// Whether a scroller above passed the edge by D4 ignore (carrying a depth that replaces live
    /// `band` in D14's `occupied`, an explicit 0 included).
    pub(super) carried: [bool; 4],
    /// Whether every reservation on each edge stacked non-negatively onto the incoming band without
    /// detaching, reducing it, using a `region` bar, or adding to the owner root's own controller
    /// writes, so the host can evaluate `live_band + extra` across live native bar animations.
    pub(super) band_relative: [bool; 4],
    /// Whether the queried bar slot's reservation lies in the area (D12).
    pub(super) held: bool,
    /// Whether, on each edge, an ancestor laid out since the area's inner side was set there lies
    /// across that side ([`Track::span`]): a box at that side lies below what the ancestor lays
    /// out in the area, not against the area, so it does not meet the area there (D13).
    pub(super) spanned: [bool; 4],
    /// Ancestor reach stops computed along the same walk when `Pass::Drawable`
    /// crossed at least one ancestor scroller; `None` lets reach compute stops
    /// lazily only where an edge would reach past the box.
    pub(super) stops: Option<([f32; 4], [bool; 4])>,
}

/// The depth an edge `at` in from the space's edge observes of an area
/// whose sides lie `outer` and `inner` in: at least 0, at most the area's
/// depth.
pub(super) fn depth([outer, inner]: [f32; 2], at: f32) -> f32 {
    (inner - at).clamp(0.0, (inner - outer).max(0.0))
}

/// The unsafe area `slot` observes, on each edge how far in from the
/// space's edge its outer and inner sides lie (D9, D11): the band, from the
/// space's edge, or nothing below a scroller, which takes what reaches it,
/// and below one that passes it, what reaches the scroller, lying against its
/// content's edge;
/// then, on each edge where an ancestor at or below that reserves, from its
/// padding edge to its observation there plus its reservations, and from
/// further out where that edge lies in the area; an owner's root from the
/// allocation's edge, with the band as its observation and its padding
/// stacked on the keyboard it clears. An ancestor's bars reserve past its
/// unsafe area, its observation and its own reservations, each its slot's
/// depth, and a bar observes only the bars before it (D12). A box's own
/// reservations are not among them.
pub(super) fn area(arena: &NodeArena, slot: u32, space: &Space, band: [f32; 4]) -> [[f32; 2]; 4] {
    area_reserving(arena, slot, space, band).0
}

/// [`area`], with whether an ancestor's reservations or bars lie in it on
/// each edge (D14's `reserved` term).
pub(super) fn area_reserving(
    arena: &NodeArena,
    slot: u32,
    space: &Space,
    band: [f32; 4],
) -> ([[f32; 2]; 4], [bool; 4]) {
    let r = walk(arena, slot, space, band, None, Pass::Observed);
    (r.sides, r.reserving)
}

/// A bar's slot whose reservation D12 asks after: its parent, its edge, its depth, and how far in
/// from the space's edge its inner side lies.
#[derive(Debug, Clone, Copy)]
pub(super) struct BarSlot {
    pub(super) parent: u32,
    pub(super) edge: usize,
    pub(super) depth: f32,
    pub(super) inner: f32,
}

/// Per-pass safe-area state carried down the ancestor walk: which incoming band edges remain open,
/// the unsafe-area interval on each edge, whether an ancestor reservation sits on each edge,
/// whether a D4-passing scroller above carried each edge, whether reservations on each edge
/// remain purely additive on top of the live band, and whether an ancestor lies across the
/// area's inner side on each edge.
#[derive(Clone, Copy)]
struct Track {
    open: [bool; 4],
    sides: [[f32; 2]; 4],
    reserving: [bool; 4],
    carried: [bool; 4],
    band_relative: [bool; 4],
    spanned: [bool; 4],
}

impl Track {
    fn new(band: [f32; 4]) -> Self {
        Self {
            open: [true; 4],
            sides: std::array::from_fn(|e| [0.0, band[e]]),
            reserving: [false; 4],
            carried: [false; 4],
            band_relative: [true; 4],
            spanned: [false; 4],
        }
    }

    fn cut(&mut self, e: usize) {
        self.open[e] = false;
        self.sides[e] = [0.0, 0.0];
        self.reserving[e] = false;
        self.carried[e] = false;
        self.band_relative[e] = false;
        self.spanned[e] = false;
    }

    fn copy_edge(&mut self, e: usize, other: &Self) {
        self.open[e] = other.open[e];
        self.sides[e] = other.sides[e];
        self.reserving[e] = other.reserving[e];
        self.carried[e] = other.carried[e];
        self.band_relative[e] = other.band_relative[e];
        self.spanned[e] = other.spanned[e];
    }

    /// Note an ancestor whose border box lies `edges` in from the edges of a space `size` wide
    /// and high, on each edge where the area has depth but those it set itself (`set`: its own
    /// reservation, carry or cut, which hold nothing it lays out). It lies across the area's inner
    /// side where its near edge is more than `tolerance` outside that side and its far edge
    /// reaches it within `tolerance`: what it lays out in the area puts a box at that side, as a
    /// page that covers a title bar holds its header in the bar and its list below it. An
    /// ancestor whose near edge is the inner side, as an owner's root the host lays out in its
    /// content root, lies against the area instead, and one that ends short of it lies inside it.
    fn span(&mut self, edges: [f32; 4], size: (f32, f32), tolerance: f32, set: [bool; 4]) {
        for e in (0..4).filter(|&e| !set[e] && self.sides[e][1] > self.sides[e][0]) {
            let extent = if e % 2 == 0 { size.1 } else { size.0 };
            let inner = self.sides[e][1] - tolerance;
            self.spanned[e] |= edges[e] < inner && extent - edges[(e + 2) % 4] >= inner;
        }
    }

    /// Apply ancestor `ctx.slot`'s reservations and bar slots to this track (D9, D11, D12),
    /// returning the edges whose area they set.
    fn apply_reservation(
        &mut self,
        ctx: &ReservationCtx<'_>,
        bar: Option<BarSlot>,
        held: &mut bool,
    ) -> [bool; 4] {
        let mut set = [false; 4];
        let is_owner = ctx.space.owner == Some(ctx.slot);
        let edges = match is_owner {
            true => [0.0; 4],
            false => ctx.space.padding_edges(ctx.arena, ctx.slot),
        };
        let observed: [f32; 4] = std::array::from_fn(|e| depth(self.sides[e], edges[e]));
        // The keyboard an owner's root clears is no part of the container
        // region, so only the padding stacked on it reaches past it (D9)
        let cover = match is_owner {
            true => super::keyboard::cover(ctx.arena, ctx.slot),
            false => [0.0; 4],
        };
        let cover = std::array::from_fn(|e| {
            if ctx.reserved.padding[e] > 0.0 {
                cover[e]
            } else {
                0.0
            }
        });
        let inside = ctx.reserved.inside_covered(observed, cover);
        // The slots begin where the engine places them, inside the box's border:
        // at an owner's root's border edge, past what its host clears and where its
        // own placement puts it (D3), and on an edge it takes past what it would
        // clear there; past another box's unsafe area there (`bar::lay_out`)
        let slots = match is_owner {
            true => {
                let (edge, border) = (
                    ctx.space.edges(ctx.arena, ctx.slot),
                    border(ctx.arena, ctx.slot),
                );
                let past = ctx.arena.blocks.bar_slots(ctx.slot);
                std::array::from_fn(|e| edge[e] + border[e].max(past[e]))
            }
            false => inside,
        };
        for e in 0..4 {
            let has_own = ctx.reserved.added[e] != 0.0 || ctx.reserved.padding[e] != 0.0;
            let has_bar = ctx.bars[e] != 0.0;
            if ctx.open[e] && (has_own || has_bar) {
                // A padding edge that meets the area joins it, and one short of it, or below
                // what an ancestor lays out in it, starts an area apart, which holds nothing of
                // what lay outside
                let joins = meets(self.sides[e], self.spanned[e], edges[e], ctx.tolerance);
                let outer = match joins {
                    true => self.sides[e][0].min(edges[e]),
                    false => edges[e],
                };
                let inner = match has_bar {
                    true => inside[e].max(slots[e] + ctx.bars[e]),
                    false => inside[e],
                };
                self.sides[e] = [outer, edges[e] + inner];
                self.reserving[e] = true;
                self.spanned[e] = false;
                set[e] = true;
                if !joins {
                    self.carried[e] = false;
                }
                if !joins
                    || ctx.reserved.added[e] < 0.0
                    || (is_owner && has_own)
                    || (has_bar
                        && super::bar::has_region_bar(ctx.arena, ctx.slot, e, Some(ctx.via)))
                {
                    self.band_relative[e] = false;
                }
                if let Some(b) = bar.filter(|b| b.edge == e) {
                    let kept = match ctx.slot == b.parent {
                        true => b.depth > 0.0,
                        false => *held && joins,
                    };
                    *held = kept && self.sides[e][1] >= b.inner - ctx.tolerance;
                }
            }
        }
        set
    }
}

/// Shared ancestor reservation inputs for [`Track::apply_reservation`].
struct ReservationCtx<'a> {
    arena: &'a NodeArena,
    slot: u32,
    via: u32,
    space: &'a Space,
    reserved: reservation::Reserved,
    bars: [f32; 4],
    open: [bool; 4],
    tolerance: f32,
}

/// Walk `slot`'s ancestors once to compute the incoming area, `band_reaches`,
/// reservation provenance (`bar`), and, under [`Pass::Drawable`], reach stops
/// across ancestor scrollers (D9, D11, D12, D13).
pub(super) fn walk(
    arena: &NodeArena,
    slot: u32,
    space: &Space,
    band: [f32; 4],
    bar: Option<BarSlot>,
    pass: Pass<'_>,
) -> Reached {
    let may_reserve = !arena.reserving.is_empty() || !arena.observations.bars.styled.is_empty();
    let mut has_scroller = false;
    let mut has_reserving = false;
    let mut inline = [(0u32, 0u32); 16];
    let mut inline_len = 0usize;
    let mut overflow = Vec::new();
    if space.root != Some(slot) {
        let (mut at, mut via) = (arena.parent(slot), slot);
        while let Some(s) = at {
            if inline_len < inline.len() {
                inline[inline_len] = (s, via);
                inline_len += 1;
            } else {
                overflow.push((s, via));
            }
            if takes_from(arena, s, via) {
                has_scroller = true;
            }
            if may_reserve
                && (arena.reserving.contains(s)
                    || arena
                        .observations
                        .held_reservation(s)
                        .is_some_and(|r| r.is_some())
                    || (!arena.observations.bars.styled.is_empty()
                        && super::bar::has_bars(arena, s)))
            {
                has_reserving = true;
            }
            if space.root == Some(s) {
                break;
            }
            (at, via) = (arena.parent(s), s);
        }
    }
    let tolerance = tolerance(arena);
    if !has_scroller && !has_reserving {
        let mut track = Track::new(band);
        for &(s, _) in inline[..inline_len].iter().chain(&overflow) {
            track.span(space.edges(arena, s), space.size, tolerance, [false; 4]);
        }
        return Reached {
            sides: track.sides,
            reserving: [false; 4],
            band_reaches: [true; 4],
            carried: [false; 4],
            band_relative: [true; 4],
            held: false,
            spanned: track.spanned,
            stops: None,
        };
    }

    let drawable = match pass {
        Pass::Drawable(kernel) if has_scroller => Some(kernel),
        _ => None,
    };
    let track_stops = drawable.is_some();
    let mut draw = Track::new(band);
    let mut held = false;
    // Under `Pass::Drawable`, keep D9's observed incoming state separate from drawable reach so a
    // cross-axis pass from an outer scroller can never make a deeper scroller's D4 pass succeed on
    // an edge D9 closed (D9, D13).
    let mut obs = draw;
    let mut limit = if track_stops {
        space
            .owner
            .map_or([0.0; 4], |root| super::block::root_offset(arena, root))
    } else {
        [0.0; 4]
    };
    let mut stopped = [false; 4];

    let ancestors = overflow
        .into_iter()
        .rev()
        .chain(inline[..inline_len].iter().copied().rev());
    for (s, via) in ancestors {
        let r = if has_reserving {
            arena
                .observations
                .held_reservation(s)
                .unwrap_or_else(|| reservation::effective_reserved(arena, s))
        } else {
            None
        };
        let bars = if has_reserving && !arena.observations.bars.styled.is_empty() {
            super::bar::reserved(arena, s, Some(via))
        } else {
            [0.0; 4]
        };

        if takes_from(arena, s, via) {
            let barred = super::bar::edges(arena, s);
            let d4 = if track_stops {
                passed_from(arena, s, space, &obs.sides, obs.reserving)
            } else {
                passed_from(arena, s, space, &draw.sides, draw.reserving)
            };
            let padding = if track_stops {
                space.padding_edges(arena, s)
            } else {
                [0.0; 4]
            };
            let (cross, s_reach, s_past) = if let Some(kernel) = drawable {
                cross_pass(
                    kernel,
                    s,
                    space,
                    band,
                    &draw,
                    &obs.sides,
                    barred,
                    d4,
                    padding,
                    (limit, stopped),
                )
            } else {
                ([false; 4], [0.0; 4], [0.0; 4])
            };
            for e in 0..4 {
                if cross[e] {
                    limit[e] = limit[e].max((padding[e] - s_reach[e]).max(0.0));
                    if s_past[e] == 0.0 {
                        stopped[e] = true;
                    }
                } else if d4[e] {
                    if track_stops {
                        draw.copy_edge(e, &obs);
                        limit[e] = limit[e].max(padding[e]);
                        stopped[e] = true;
                    }
                    draw.carried[e] = true;
                    draw.band_relative[e] = false;
                } else {
                    draw.cut(e);
                    if bar.is_some_and(|b| b.edge == e) {
                        held = false;
                    }
                    if track_stops {
                        limit[e] = limit[e].max(padding[e]);
                        stopped[e] = true;
                    }
                }
                if track_stops {
                    if d4[e] {
                        obs.carried[e] = true;
                        obs.band_relative[e] = false;
                    } else {
                        obs.cut(e);
                    }
                }
            }
            let mut set = [false; 4];
            if r.is_some() || bars != [0.0; 4] {
                let ctx = ReservationCtx {
                    arena,
                    slot: s,
                    via,
                    space,
                    reserved: r.unwrap_or_default(),
                    bars,
                    open: barred.map(|b| !b),
                    tolerance,
                };
                set = draw.apply_reservation(&ctx, bar, &mut held);
                if track_stops {
                    let mut ignored_held = false;
                    obs.apply_reservation(&ctx, None, &mut ignored_held);
                }
            }
            let carry_drawable = std::array::from_fn(|e| d4[e] && !cross[e]);
            if carry_drawable.contains(&true) {
                carry(arena, s, space, &mut draw, carry_drawable);
            }
            if track_stops && d4.contains(&true) {
                carry(arena, s, space, &mut obs, d4);
            }
            // The area `s` passes across an axis it does not scroll is the one `s` may lie across;
            // on every other edge it cut or carried the area, and `obs` passes nothing across
            let set = std::array::from_fn(|e| set[e] || !cross[e]);
            draw.span(space.edges(arena, s), space.size, tolerance, set);
        } else {
            let (mut set, mut obs_set) = ([false; 4], [false; 4]);
            if r.is_some() || bars != [0.0; 4] {
                let ctx = ReservationCtx {
                    arena,
                    slot: s,
                    via,
                    space,
                    reserved: r.unwrap_or_default(),
                    bars,
                    open: [true; 4],
                    tolerance,
                };
                set = draw.apply_reservation(&ctx, bar, &mut held);
                if track_stops {
                    let mut ignored_held = false;
                    obs_set = obs.apply_reservation(&ctx, None, &mut ignored_held);
                }
            }
            let edges = space.edges(arena, s);
            draw.span(edges, space.size, tolerance, set);
            obs.span(edges, space.size, tolerance, obs_set);
            if track_stops {
                apply_stop(arena, s, space, &mut limit, &mut stopped);
            }
        }
    }

    Reached {
        sides: draw.sides,
        reserving: draw.reserving,
        band_reaches: draw.open,
        carried: draw.carried,
        band_relative: draw.band_relative,
        held,
        spanned: draw.spanned,
        stops: track_stops.then_some((limit, stopped)),
    }
}

/// Whether a box whose edge lies `edge` in from the space's edge meets the area whose sides lie
/// `sides` in on that edge (D13): its edge lies inside the area, or at its inner side where no
/// ancestor lies across that side (`spanned`, [`Track::span`]), within half a device pixel.
pub(super) fn meets(sides: [f32; 2], spanned: bool, edge: f32, tolerance: f32) -> bool {
    edge <= sides[1] + tolerance && !(spanned && edge >= sides[1] - tolerance)
}

/// Apply an owner's scrolling root's own reservations to `sides` and `reserving`:
/// a controller's view lies under its own additional insets and safe-area padding,
/// so a scrolling root reaches past them. Returns which edges were marked.
pub(super) fn owner_root_reserving(
    arena: &NodeArena,
    slot: u32,
    space: &Space,
    sides: &mut [[f32; 2]; 4],
    reserving: &mut [bool; 4],
) -> [bool; 4] {
    let mut roots = [false; 4];
    if space.owner == Some(slot) && scroll_view(arena, slot) {
        let offset = super::block::root_offset(arena, slot);
        let cleared = arena.blocks.cleared(slot);
        let clear: [f32; 4] = std::array::from_fn(|e| offset[e] + cleared[e]);
        if let Some(r) = reservation::effective_reserved(arena, slot) {
            for e in (0..4).filter(|&e| r.added[e] != 0.0 || r.padding[e] != 0.0) {
                (sides[e], reserving[e], roots[e]) = ([0.0, clear[e]], true, true);
            }
        }
    }
    roots
}

/// Carry the area that reaches the scroller `slot` to its content on the edges `at` it passes
/// (D9): as deep as its scrollport's edge observes it there, from its content's edge.
fn carry(arena: &NodeArena, slot: u32, space: &Space, track: &mut Track, at: [bool; 4]) {
    let carried = carried(arena, slot, space);
    for e in (0..4).filter(|&e| at[e]) {
        let [edge, content] = carried[e];
        track.sides[e] = [content, content + depth(track.sides[e], edge)];
        track.spanned[e] = false;
    }
}

/// Where the scroller `slot` carries the area to its content on each edge, how far in from the
/// space's edge: its scrollport's edge, inside its border and any classic scrollbar, which
/// observes the area that reaches it, and its content's edge, as far out as its scrollable
/// overflow reaches past that port at offset zero, as the solve measured it after the layout
/// (`Observations::ranges`).
pub(super) fn carried(arena: &NodeArena, slot: u32, space: &Space) -> [[f32; 2]; 4] {
    let edges = space.port_edges(arena, slot);
    // The ranges the solve measured on this layout; measured now where it has not, which no read
    // within a solve or after one should need
    let observations = &arena.observations;
    let range = match observations.ranges.get(&slot) {
        Some(range) if observations.ranges_pass == arena.last_pass() => *range,
        held => {
            debug_assert!(
                held.is_none(),
                "scroller {} read its ranges from an earlier layout: a layout published without \
                 its solve's `check_scrollers` measuring them",
                arena.local_id(slot),
            );
            crate::scroll_extent::scroll_ranges(arena, slot)
        }
    };
    std::array::from_fn(|e| [edges[e], edges[e] - range[e]])
}

/// The band a box observes and where it lies.
#[derive(Clone, Copy)]
pub(super) struct Space {
    /// The owner whose band it is, `None` for the session's.
    pub(super) owner: Option<u32>,
    /// The root of the box's own layout: its owner's, or a document
    /// top-layer box's; `None` for the document.
    pub(super) root: Option<u32>,
    /// Top right bottom left; `None` while it is unavailable.
    pub(super) band: Option<[f32; 4]>,
    /// The width and height of the space the band edges.
    pub(super) size: (f32, f32),
    /// What places the box's published frames in that space: a top-layer
    /// box's translation into the viewport, or, in a block its host shows in
    /// the document's surface, minus the block's origin in its parent's
    /// space.
    pub(super) origin: (f32, f32),
    /// How far past the space's edges reach goes on into the session's margins, top right bottom
    /// left (D13, "The session's margins"); 0 in an owner's block.
    pub(super) margins: [f32; 4],
}

impl Space {
    /// Whether the kernel knows where this space lies: an owner's block, or
    /// the viewport; not a top-layer box whose host places it (a painted
    /// `position-area` popover), whose band is unavailable too ([`band_at`]).
    pub(super) fn placed(&self) -> bool {
        self.owner.is_some() || self.band.is_some()
    }

    /// How far in from this space's edges each of `slot`'s edges lies, top
    /// right bottom left.
    pub(super) fn edges(&self, arena: &NodeArena, slot: u32) -> [f32; 4] {
        let ((width, height), f) = (self.size, arena.frame(slot));
        let (x, y) = (f.x + self.origin.0, f.y + self.origin.1);
        [y, width - x - f.width, height - y - f.height, x]
    }

    /// [`Self::edges`] where `slot`'s parent placed it, subtracting any D4 ignore outset already
    /// applied to its frame (`ignore::Taken::frame`).
    pub(super) fn placed_edges(&self, arena: &NodeArena, slot: u32) -> [f32; 4] {
        let [top, right, bottom, left] = self.edges(arena, slot);
        let [x, y, width, height] = arena
            .observations
            .taken(slot)
            .map_or([0.0; 4], |t| t.frame());
        [top - y, right + x + width, bottom + y + height, left - x]
    }

    /// How far in from this space's edge `e` the inner side of a bar's slot lies, its rectangle
    /// `rect` x, y, width and height in the layout's space (`bar::Slot`).
    pub(super) fn slot_inner(&self, rect: [f32; 4], e: usize) -> f32 {
        let ((width, height), (ox, oy)) = (self.size, self.origin);
        let [x, y, w, h] = [rect[0] + ox, rect[1] + oy, rect[2], rect[3]];
        match e {
            0 => y + h,
            1 => width - x,
            2 => height - y,
            _ => x + w,
        }
    }

    /// [`Self::edges`] for `slot`'s padding edges, inside its border.
    pub(super) fn padding_edges(&self, arena: &NodeArena, slot: u32) -> [f32; 4] {
        let (edges, border) = (self.edges(arena, slot), border(arena, slot));
        std::array::from_fn(|e| edges[e] + border[e])
    }

    /// [`Self::edges`] for the scroller `slot`'s scrollport, inside its border and any classic
    /// scrollbar (`NodeArena::scrollport`); its padding edges where it has none.
    pub(super) fn port_edges(&self, arena: &NodeArena, slot: u32) -> [f32; 4] {
        let Some(port) = arena.scrollport(slot) else {
            return self.padding_edges(arena, slot);
        };
        // The scrollport is in the same space as the frame, inside it
        let f = arena.frame(slot);
        debug_assert!(
            port.x >= f.x - 0.5
                && port.y >= f.y - 0.5
                && port.x + port.width <= f.x + f.width + 0.5
                && port.y + port.height <= f.y + f.height + 0.5,
            "scroller {}'s scrollport {port:?} lies outside its frame {f:?}",
            arena.local_id(slot),
        );
        let ((width, height), (x, y)) =
            (self.size, (port.x + self.origin.0, port.y + self.origin.1));
        [y, width - x - port.width, height - y - port.height, x]
    }
}

/// `slot`'s border widths as last published, top right bottom left.
pub(super) fn border(arena: &NodeArena, slot: u32) -> [f32; 4] {
    // A published inset's sides are left, top, right, bottom
    let [left, top, right, bottom] = arena.inset(slot).unwrap_or_default().border;
    [top, right, bottom, left]
}

/// The band `slot` observes: an owner's, in its block's space; or, for a
/// box outside every owner, the session's on the viewport, which a
/// document top-layer box is (D2). A top-layer box whose block its host
/// gave (a painted `position-area` popover) is where the host shows it,
/// which the kernel is not told, so its band is unavailable.
pub(super) fn band_at(kernel: &Kernel, slot: u32) -> Space {
    let arena = &kernel.arena;
    let env = arena.env();
    let viewport = (env.viewport_width, env.viewport_height);
    let session = |root, origin| Space {
        owner: None,
        root,
        band: Some(arena.observations.session()),
        size: viewport,
        origin,
        margins: arena.observations.session_margins,
    };
    match holder(arena, slot) {
        Holder::TopLayer(s) => {
            let origin = kernel.top_layer_origin(arena.local_id(s), viewport);
            let Some((x, y)) = origin else {
                return Space {
                    band: None,
                    ..session(Some(s), (0.0, 0.0))
                };
            };
            let f = arena.frame(s);
            session(Some(s), (x - f.x, y - f.y))
        }
        Holder::Owner(s) => {
            let (x, y) = arena.blocks.origin(s);
            Space {
                owner: Some(s),
                root: Some(s),
                band: arena.observations.band(s),
                size: kernel.used_size(s),
                origin: (0.0 - x, 0.0 - y),
                margins: [0.0; 4],
            }
        }
        Holder::Session => session(None, (0.0, 0.0)),
    }
}

/// What holds a box for its safe area (D2): the owner whose block it is in,
/// a document top-layer box, or the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Holder {
    Owner(u32),
    TopLayer(u32),
    Session,
}

/// What holds `slot`: its nearest ancestor that holds its own ([`holds`]),
/// or the session.
pub(crate) fn holder(arena: &NodeArena, slot: u32) -> Holder {
    let mut at = Some(slot);
    while let Some(s) = at {
        if let Some(h) = holds(arena, s) {
            return h;
        }
        at = arena.parent(s);
    }
    Holder::Session
}

/// What `slot` holds its own subtree as, if it does: a document top-layer
/// box laid out on its own, or a box its host gave a block.
pub(crate) fn holds(arena: &NodeArena, slot: u32) -> Option<Holder> {
    if super::block::owns(arena, slot) {
        return Some(Holder::Owner(slot));
    }
    arena.blocks.holds(slot).then_some(Holder::TopLayer(slot))
}

/// Whether `slot` is a scroller that takes the area from its child `via`: `via` is in its
/// scrolling content, not one of its bars, which lie on its scrollport (D12).
pub(super) fn takes_from(arena: &NodeArena, slot: u32, via: u32) -> bool {
    scroll_view(arena, slot) && super::bar::edge(arena, via).is_none()
}

/// The D4 edges on which the scroller `slot` passes the incoming observed area (`sides`,
/// `reserving`) to its content: edges it ignores (or a transparent navigation bar's own unreserved
/// top band), with no own bar on that edge, where its border edge meets or lies inside the
/// incoming area within half a device pixel (D4, D9, D12).
fn passed_from(
    arena: &NodeArena,
    slot: u32,
    space: &Space,
    sides: &[[f32; 2]; 4],
    reserving: [bool; 4],
) -> [bool; 4] {
    let mut ignored = ignore::edges(arena, slot, crate::generated::SafeAreaIgnore::Container);
    let transparent = space
        .owner
        .is_some_and(|o| super::block::transparent_bar(arena, o));
    // Only pass the transparent bar's own unreserved top band through to scrolling content, never
    // an ancestor bar or safe-area reservation that the scroller must clear itself.
    if transparent && !reserving[0] {
        ignored[0] = true;
    }
    if !ignored.contains(&true) {
        return [false; 4];
    }
    let (edges, tolerance, barred) = (
        space.edges(arena, slot),
        tolerance(arena),
        super::bar::edges(arena, slot),
    );
    std::array::from_fn(|e| ignored[e] && !barred[e] && edges[e] <= sides[e][1] + tolerance)
}

/// The edges on which the scroller `slot` passes its observed incoming area to its content by D4
/// ignore (D9, `observe::check_scrollers`).
pub(super) fn passed(arena: &NodeArena, slot: u32, space: &Space, band: [f32; 4]) -> [bool; 4] {
    let ignored = ignore::edges(arena, slot, crate::generated::SafeAreaIgnore::Container);
    let transparent = space
        .owner
        .is_some_and(|o| super::block::transparent_bar(arena, o));
    if !ignored.contains(&true) && !transparent {
        return [false; 4];
    }
    let r = walk(arena, slot, space, band, None, Pass::Observed);
    passed_from(arena, slot, space, &r.sides, r.reserving)
}

/// The D13 cross-axis edges on which reached scroller `slot` passes the incoming area unchanged
/// up to its reached scrollport (`padding - reach`), together with `slot`'s own reach and session
/// margin reach. An edge passes when not already passed by a non-empty D4 carry (an empty D4
/// interval coexists with a session-margin reach), `slot` has no own bar, border, or classic
/// scrollbar gutter there, is not drawn through a transform/filter/clip-path/mask, reaches into
/// the area there, and its settled D14 insets along that axis keep resting content aligned with
/// layout without introducing travel (or authored `-exact-scroll-content-inset`). Ineligible edges
/// reject before measuring overflow.
#[allow(clippy::too_many_arguments)]
fn cross_pass(
    kernel: &Kernel,
    slot: u32,
    space: &Space,
    band: [f32; 4],
    draw: &Track,
    obs_sides: &[[f32; 2]; 4],
    barred: [bool; 4],
    d4: [bool; 4],
    padding: [f32; 4],
    stops: ([f32; 4], [bool; 4]),
) -> ([bool; 4], [f32; 4], [f32; 4]) {
    let arena = &kernel.arena;
    let (terms, s_past) = super::scroll_terms::build_terms(
        kernel,
        slot,
        space,
        band,
        draw.sides,
        draw.reserving,
        draw.open,
        draw.carried,
        draw.band_relative,
        draw.spanned,
        Some(stops),
    );
    let s_reach = terms.reach;
    if drawn_through(arena.style(slot)) {
        return ([false; 4], s_reach, s_past);
    }
    let border = border(arena, slot);
    let port = space.port_edges(arena, slot);
    let tolerance = tolerance(arena);
    let [v_gutter, h_gutter] = arena.inset(slot).map_or([0.0; 2], |i| i.scrollbar);
    // Stop on any edge a classic scrollbar gutter can occupy: the scrollport's own gutter edge
    // (right in LTR, left in RTL, bottom for horizontal), plus right whenever a vertical gutter
    // exists because AppKit keeps its vertical scroller on the right even in RTL.
    let eligible: [bool; 4] = std::array::from_fn(|e| {
        let d4_blocks = d4[e] && obs_sides[e][1] > obs_sides[e][0];
        let gutter = port[e] > padding[e] + tolerance
            || match e {
                1 => v_gutter > tolerance,
                2 => h_gutter > tolerance,
                _ => false,
            };
        !d4_blocks && !barred[e] && border[e] == 0.0 && !gutter && s_reach[e] > 0.0
    });
    if !eligible.contains(&true) {
        return ([false; 4], s_reach, s_past);
    }
    let authored = authored_scroll_insets(arena, slot);
    let pass_x = (eligible[1] || eligible[3])
        && axis_allows_cross_pass(
            kernel, slot, space, band, true, &terms, &authored, tolerance,
        );
    let pass_y = (eligible[0] || eligible[2])
        && axis_allows_cross_pass(
            kernel, slot, space, band, false, &terms, &authored, tolerance,
        );
    let cross = std::array::from_fn(|e| eligible[e] && if e % 2 == 1 { pass_x } else { pass_y });
    (cross, s_reach, s_past)
}

/// Whether vertical scroller `slot` clears horizontal side bands in its content's layout
/// (`ScrollTerms::cross_axis_x`) instead of via horizontal `contentInset` and
/// `contentOffset.x = -L`, so hosts let UIKit propagate side safe areas straight through to
/// nested horizontal strips. Judged whether or not a side band is present (`s_reach[e] > 0`), so a
/// scroller whose reach covers the bands over it keeps the mode as a fold or a turn adds or
/// removes them; one a band covers past its reach takes it only while no band covers it. Content
/// that flows from the right keeps the insets: an iOS strip in it would take the left band as its
/// safe area and read its place from it, so a fold that takes the band away before the host lays
/// the strip out would move the strip off its start (`QUEUE.md`).
pub(super) fn cross_axis_x_eligible(
    kernel: &Kernel,
    slot: u32,
    space: &Space,
    band: [f32; 4],
    terms: &super::scroll_terms::ScrollTerms,
    own: &[Option<f32>; 4],
) -> bool {
    let arena = &kernel.arena;
    let s = arena.style(slot);
    if drawn_through(s)
        || !scroll_axes(arena, slot).1
        || arena.content_reversed(slot)[0]
        || s.rare.scroll_inset_adjustment == crate::generated::ScrollInsetAdjustment::Always
        || s.mask.has(StyleId::MinZoom)
        || s.mask.has(StyleId::MaxZoom)
        || arena.observations.scroll_max(kernel, slot, true) > 0.5
    {
        return false;
    }
    let border = border(arena, slot);
    if border[1] != 0.0 || border[3] != 0.0 {
        return false;
    }
    let barred = super::bar::edges(arena, slot);
    if barred[1] || barred[3] || own[1].is_some() || own[3].is_some() {
        return false;
    }
    let port = space.port_edges(arena, slot);
    let padding = space.padding_edges(arena, slot);
    let tolerance = tolerance(arena);
    let [v_gutter, _] = arena.inset(slot).map_or([0.0; 2], |i| i.scrollbar);
    if port[1] > padding[1] + tolerance || port[3] > padding[3] + tolerance || v_gutter > tolerance
    {
        return false;
    }
    let authored = authored_scroll_insets(arena, slot);
    if !axis_allows_cross_pass(kernel, slot, space, band, true, terms, &authored, tolerance) {
        return false;
    }
    // Reject if the trailing side's settled inset exceeds its reach (`e = 3` is already checked by
    // `diff_lead` in `axis_allows_cross_pass`), which would clip content laid out wider than the port.
    let edges = space.edges(arena, slot);
    settled_container_inset(terms, band, edges, 1).max(terms.keyboard[1])
        <= terms.reach[1] + tolerance
}

/// Settled container inset on edge `e` (top/right/bottom/left): explicit reservation or carried
/// band, else the live band clipped past `edges[e] - terms.reach[e]`.
fn settled_container_inset(
    terms: &super::scroll_terms::ScrollTerms,
    band: [f32; 4],
    edges: [f32; 4],
    e: usize,
) -> f32 {
    if !terms.container[e] {
        return 0.0;
    }
    let live = if terms.band_reaches[e] {
        depth([0.0, band[e]], edges[e] - terms.reach[e])
    } else {
        0.0
    };
    terms.reserved[e]
        .or(terms.carried[e])
        .unwrap_or(live)
        .max(0.0)
}

/// Update reach stop limits for non-scrolling ancestor `slot`: clips on an edge's axis, has a
/// border on that edge, or is drawn through a transform, filter, clip path, or mask (D13).
pub(super) fn apply_stop(
    arena: &NodeArena,
    slot: u32,
    space: &Space,
    limit: &mut [f32; 4],
    stopped: &mut [bool; 4],
) {
    let whole = drawn_through(arena.style(slot));
    let (x, y) = overflow(arena, slot);
    let (clips_x, clips_y) = (x != Overflow::Visible, y != Overflow::Visible);
    let border = border(arena, slot);
    let stop: [bool; 4] = std::array::from_fn(|e| {
        whole || border[e] > 0.0 || if e % 2 == 0 { clips_y } else { clips_x }
    });
    if stop.contains(&true) {
        let padding = space.padding_edges(arena, slot);
        for e in (0..4).filter(|&e| stop[e]) {
            limit[e] = limit[e].max(padding[e]);
            stopped[e] = true;
        }
    }
}

/// Whether `style` draws its box through a transform, a translation, a scale, a rotation, a press
/// scale or translation, a perspective, a filter, a backdrop filter, a clip path or a mask (D13).
pub(super) fn drawn_through(style: &StyleProps) -> bool {
    let m = &style.mask;
    (m.has(StyleId::Transform) && !style.transform.0.is_empty())
        || m.has(StyleId::Translate)
        || m.has(StyleId::Scale)
        || m.has(StyleId::Rotate)
        || (m.has(StyleId::PressScale) && style.press_scale != 1.0)
        || m.has(StyleId::PressTranslate)
        || (m.has(StyleId::Perspective) && style.perspective > 0.0)
        || (m.has(StyleId::Filter) && !style.filter.is_none())
        || (m.has(StyleId::BackdropFilter) && !style.backdrop_filter.is_none())
        || (m.has(StyleId::ClipPath) && style.rare.clip_path != crate::clip::ClipPath::default())
        || (m.has(StyleId::MaskImage)
            && style.rare.mask_image != crate::gradient::BackgroundImage::default())
}

/// Whether scroller `slot` may cross-pass along axis `x` (`true` = horizontal, `false` =
/// vertical): its authored overflow on that axis is neither `scroll` nor `auto` (counting a
/// default-scrolling box's unset block axis as authored `auto`), neither edge on that axis has a
/// non-zero authored `-exact-scroll-content-inset`, its settled D14 inset on the resting origin
/// edge equals its reach (keeping resting content aligned with layout on both `hidden` and paired
/// `auto` axes), and if CSS Overflow 3 §3.1 pairs the axis to effective `auto`, total settled
/// travel (`scroll_max` plus any net inset excess over reach) stays at zero.
#[allow(clippy::too_many_arguments)]
fn axis_allows_cross_pass(
    kernel: &Kernel,
    slot: u32,
    space: &Space,
    band: [f32; 4],
    x: bool,
    terms: &super::scroll_terms::ScrollTerms,
    authored: &[f32; 4],
    tolerance: f32,
) -> bool {
    let arena = &kernel.arena;
    let s = arena.style(slot);
    let authored_scrolls = if x {
        s.mask.has(StyleId::OverflowX) && matches!(s.overflow_x, Overflow::Auto | Overflow::Scroll)
    } else {
        (s.mask.has(StyleId::OverflowY)
            && matches!(s.overflow_y, Overflow::Auto | Overflow::Scroll))
            || (!s.mask.has(StyleId::OverflowY) && arena.node_type(slot).scrolls_by_default())
    };
    if authored_scrolls {
        return false;
    }
    let (lead, trail) = if x { (3, 1) } else { (0, 2) };
    if authored[lead] != 0.0 || authored[trail] != 0.0 {
        return false;
    }
    let edges = space.edges(arena, slot);
    let settled_inset = |e: usize| -> f32 {
        authored[e] + settled_container_inset(terms, band, edges, e).max(terms.keyboard[e])
    };
    let diff_lead = settled_inset(lead) - terms.reach[lead];
    let diff_trail = settled_inset(trail) - terms.reach[trail];
    if diff_lead.abs() > tolerance {
        return false;
    }
    if arena.content_reversed(slot)[usize::from(!x)] && diff_trail.abs() > tolerance {
        return false;
    }
    let (sx, sy) = scroll_axes(arena, slot);
    if if x { sx } else { sy } {
        let overflow = arena.observations.scroll_max(kernel, slot, x);
        if overflow > 0.5 || overflow + f64::from(diff_lead) + f64::from(diff_trail) > 0.5 {
            return false;
        }
    }
    true
}

/// `slot`'s authored `-exact-scroll-content-inset` lengths, top right bottom left (0 where unset).
fn authored_scroll_insets(arena: &NodeArena, slot: u32) -> [f32; 4] {
    let s = arena.style(slot);
    let rows = [
        (
            StyleId::ScrollContentInsetTop,
            &s.rare.scroll_content_inset_top,
        ),
        (
            StyleId::ScrollContentInsetRight,
            &s.rare.scroll_content_inset_right,
        ),
        (
            StyleId::ScrollContentInsetBottom,
            &s.rare.scroll_content_inset_bottom,
        ),
        (
            StyleId::ScrollContentInsetLeft,
            &s.rare.scroll_content_inset_left,
        ),
    ];
    if !rows.iter().any(|(id, _)| s.mask.has(*id)) {
        return [0.0; 4];
    }
    let env = super::owner::env_for(arena, slot, s);
    rows.map(|(id, dim)| {
        if s.mask.has(id) {
            dim.at_basis(&env, 0.0)
        } else {
            0.0
        }
    })
}

/// D9's tolerance: half a device pixel at the display scale, within which an edge meets the area,
/// whether or not an observation solve has run (the solve settles readers within the same).
pub(crate) fn tolerance(arena: &NodeArena) -> f32 {
    0.5 / arena.display_scale.unwrap_or(1.0)
}

/// Whether the host presents `slot` as a scroll view: an axis whose
/// effective overflow is `auto` or `scroll` (CSS Overflow 3 §3.1), with
/// `auto` on the block axis of a node that scrolls by default and says no
/// `overflow-y`. A `hidden` box only clips, and UIKit passes the safe area
/// through a clipping view to its subviews.
pub(crate) fn scroll_view(arena: &NodeArena, slot: u32) -> bool {
    let (x, y) = scroll_axes(arena, slot);
    x || y
}

/// Whether `slot` scrolls sideways and vertically, each axis as
/// [`scroll_view`] reads it.
pub(crate) fn scroll_axes(arena: &NodeArena, slot: u32) -> (bool, bool) {
    let (x, y) = overflow(arena, slot);
    let scrolls = |o| matches!(o, Overflow::Auto | Overflow::Scroll);
    (scrolls(x), scrolls(y))
}

impl NodeArena {
    /// [`overflow`], for a host or runner that clips as the kernel does.
    pub fn overflow(&self, slot: u32) -> (Overflow, Overflow) {
        overflow(self, slot)
    }
}

/// `slot`'s effective overflow, x then y: `auto` on the block axis of a node
/// that scrolls by default and says no `overflow-y`, each axis computed
/// beside the other (CSS Overflow 3 §3.1).
pub(crate) fn overflow(arena: &NodeArena, slot: u32) -> (Overflow, Overflow) {
    let s = arena.style(slot);
    let default = !s.mask.has(StyleId::OverflowY) && arena.node_type(slot).scrolls_by_default();
    let y = if default {
        Overflow::Auto
    } else {
        s.overflow_y
    };
    (s.overflow_x.computed(y), y.computed(s.overflow_x))
}
