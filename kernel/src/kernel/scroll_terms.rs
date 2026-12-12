//! A scroller's terms for its host's one writer (LLP 1123 D13, D14): on each edge, how far its
//! native view reaches past its laid-out box, and, measured from that reached edge, the depth
//! of what Exact reserves there and of the keyboard it takes, with whether it observes the
//! container region there and whether the band reaches it. The writer takes the larger of the
//! container and keyboard terms the scroller observes, the container's being `reserved` where
//! Exact reserves and elsewhere the scroller's native band where the band reaches it, and writes
//! it less the platform's adjustment, at least 0 where it observes the container region, Exact
//! reserves nothing and the band reaches it (D14). And a box's extension (D13): how far its
//! picture is mirrored past its border box, `auto` going as far as reach would.
use super::area::{self, Pass, Space};
use super::{block, ignore, keyboard};
use crate::arena::NodeArena;
use crate::generated::{SafeAreaEdges, SafeAreaExtend, SafeAreaIgnore, SafeAreaReach, StyleProps};
use crate::style::Dimension;
use crate::FixedContainingBlock;
use crate::{Kernel, NodeKey, Overflow};

/// A scroller's terms, each top right bottom left, in points in its layout's space: its owner's,
/// or the viewport outside every owner.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ScrollTerms {
    /// How far its native view reaches past its laid-out box on each edge (D13): to the outer
    /// side of the area that reaches it, where its border edge meets or lies inside that area
    /// (`area::meets`) and its reach names the edge, no further than the furthest in of the
    /// padding edges of the ancestors that stop reach there. Under `resizes-content` one that
    /// scrolls vertically reaches through the keyboard layer below the content root as it reaches
    /// through the band; one that scrolls only sideways stops at the keyboard's top.
    pub reach: [f32; 4],
    /// D14's `reserved` term where Exact reserves on that edge, its ancestors' additional insets
    /// and safe-area padding (D11), the bar slots stacked there (D12), or an owner's root's own:
    /// from the reached edge to the inner side of what is reserved, the band it lies past
    /// included. It replaces the native band there, as it holds Exact's writes and a negative
    /// inset's reduction, which UIKit's band may not; `None` where nothing is reserved.
    pub reserved: [Option<f32>; 4],
    /// D14's carried depth where an ancestor scroller passes the band via D4
    /// (`-exact-safe-area-ignore`) on edge `e`, including an explicit `Some(0.0)` when the carried
    /// depth is zero. Distinct from `reserved` so reservation and bar provenance stay separate
    /// while writers still take D14's signed branch instead of live overlap (`None` elsewhere).
    pub carried: [Option<f32>; 4],
    /// When `reserved[e]` stacks purely non-negatively on top of the live incoming band (no
    /// reduction, no detached reservation, no D4 carry, no session margin, no `region` bar, and
    /// no owner-root controller write on edge `e`), the extra depth past the live band (`>= 0`).
    /// Hosts evaluate `live_band[e] + band_extra[e]` across live native bar animations instead of
    /// holding a stale snapshot of `band` inside `reserved[e]`.
    pub band_extra: [Option<f32>; 4],
    /// D14's `keyboard` term: under `resizes-visual`, and in an owner under `resizes-content`, the
    /// docked keyboard's overlap with the reached box on the bottom edge, where the scroller takes
    /// it (D7, D13); under `overlays-content`, the depth up to a lifted keyboard toolbar's raised
    /// top, where the scroller's bottom meets it (`keyboard::under_toolbars`); 0 elsewhere.
    pub keyboard: [f32; 4],
    /// Whether the band of its space, its owner's or the session's, reaches it on each edge past
    /// every scroller between it and its layout's root, the root included (D9). A scroller above
    /// takes the band on each edge except one it ignores where its box reaches the area, as UIKit
    /// gives a scroll view's content none of an edge it adjusts. Where it is false the band is no
    /// term, and the writer cancels the platform's adjustment there. False on every edge while
    /// the band is unavailable.
    pub band_reaches: [bool; 4],
    /// Whether it observes the container region on each edge, which with `reserved` picks D14's
    /// equation there; an owner's root observes its own reservations on an edge it takes, as D4
    /// applies them after its ignore.
    pub container: [bool; 4],
    /// D14's pinned depth for a vertical scroller: how far up from its reached scrollport's
    /// bottom edge qualifying pinned overlays cover the port across its laid-out width, or `None`
    /// for a horizontal-only scroller or where geometry the kernel lacks could change which
    /// strips remain (LLP 1123 D14, "The pinned depth").
    pub pinned_depth: Option<f32>,
    /// Whether this vertical scroller clears horizontal side bands in its content's layout instead
    /// of with a horizontal `contentInset` and `contentOffset.x = -L`, so UIKit hands the side safe
    /// areas on to nested horizontal strips. Judged whether or not a side band is present, so a
    /// scroller whose reach covers the bands over it keeps the mode as a fold or a turn adds or
    /// removes them; one a band covers past its reach takes it only while no band covers it.
    pub cross_axis_x: bool,
}

impl Kernel {
    /// The terms of the scroller `key` as last laid out (D13, D14). `None` when it is not a
    /// scroller, not live or not laid out, or lies where the kernel is not told (a painted
    /// `position-area` popover). A band or a keyboard can move them with no box moving, and a
    /// layout with no commit or report can, so the writer reads them after each layout, and after
    /// each commit and each owner or session report that owes none. While the band is
    /// unavailable, out of a window, no scroller reaches or has a `reserved` term, an owner's
    /// root that scrolls included.
    pub fn scroll_terms(&self, key: NodeKey) -> Option<ScrollTerms> {
        let mut cache = super::pinned_depth::PinnedCache::default();
        self.scroll_terms_cached(key, &mut cache)
    }

    /// [`Self::scroll_terms`] for every live laid-out scroller, sharing one pinned-depth cache
    /// across all scrollers so paint-order ranks and enclosing-port strips are computed at most
    /// once per pass.
    pub fn all_scroll_terms(&self) -> Vec<(NodeKey, ScrollTerms)> {
        let mut cache = super::pinned_depth::PinnedCache::default();
        self.arena
            .reach_slots
            .0
            .iter()
            .filter_map(|slot| {
                let key = self.arena.key(slot);
                self.scroll_terms_cached(key, &mut cache).map(|t| (key, t))
            })
            .collect()
    }

    /// Safe-area terms for every live laid-out native view box (LLP 1123 D15), driving a native
    /// view's `additionalSafeAreaInsets` clearance and lent scroll views through D14's writer.
    pub fn all_native_terms(&self) -> Vec<(NodeKey, ScrollTerms)> {
        self.arena
            .reach_slots
            .3
            .iter()
            .filter_map(|slot| {
                let key = self.arena.key(slot);
                self.laid_out_frame(key)?;
                let space = area::band_at(self, slot);
                let mut t = self.scroll_terms_without_pinned(slot, &space)?;
                t.reach = [0.0; 4];
                t.cross_axis_x = false;
                Some((key, t))
            })
            .collect()
    }

    fn scroll_terms_cached(
        &self,
        key: NodeKey,
        cache: &mut super::pinned_depth::PinnedCache,
    ) -> Option<ScrollTerms> {
        let arena = &self.arena;
        let slot = arena.resolve(key)?;
        if !area::scroll_view(arena, slot) {
            return None;
        }
        self.laid_out_frame(key)?;
        let space = area::band_at(self, slot);
        let mut terms = self.scroll_terms_without_pinned(slot, &space)?;
        terms.pinned_depth =
            super::pinned_depth::pinned_depth_cached(self, slot, &space, &terms, cache);
        Some(terms)
    }

    /// [`Self::scroll_terms`] without [`ScrollTerms::pinned_depth`], shared with the pinned-depth
    /// solve when it inspects enclosing ports in the same space.
    pub(super) fn scroll_terms_without_pinned(
        &self,
        slot: u32,
        space: &Space,
    ) -> Option<ScrollTerms> {
        space.placed().then(|| terms(self, slot, space))
    }

    /// [`Self::all_scroll_terms`] paired with each scroller's painted `band` depth in one walk,
    /// avoiding a second `area::walk` per scroller on hosts without native safe areas.
    pub fn all_scroll_terms_with_band(&self) -> Vec<(NodeKey, ScrollTerms, [f32; 4])> {
        let mut cache = super::pinned_depth::PinnedCache::default();
        self.arena
            .reach_slots
            .0
            .iter()
            .filter_map(|slot| {
                let key = self.arena.key(slot);
                if !area::scroll_view(&self.arena, slot) {
                    return None;
                }
                self.laid_out_frame(key)?;
                let space = area::band_at(self, slot);
                let mut terms = self.scroll_terms_without_pinned(slot, &space)?;
                terms.pinned_depth = super::pinned_depth::pinned_depth_cached(
                    self, slot, &space, &terms, &mut cache,
                );
                let band = match space.band {
                    Some(band) => {
                        let edges = space.edges(&self.arena, slot);
                        std::array::from_fn(|e| match terms.band_reaches[e] {
                            true => area::depth([0.0, band[e]], edges[e] - terms.reach[e]),
                            false => 0.0,
                        })
                    }
                    None => [0.0; 4],
                };
                Some((key, terms, band))
            })
            .collect()
    }

    /// D14's `band` term for a host with no native safe area of its own (the painted hosts): how deep the band of the
    /// scroller `key`'s space, its owner's or the session's, lies over its reached frame on each edge, top right bottom
    /// left; 0 where the band does not reach it past the scrollers above it (`ScrollTerms::band_reaches`) and while the
    /// band is unavailable. `None` where [`Self::scroll_terms`] is.
    pub fn scroll_band(&self, key: NodeKey) -> Option<[f32; 4]> {
        let slot = self.arena.resolve(key)?;
        if !area::scroll_view(&self.arena, slot) {
            return None;
        }
        self.laid_out_frame(key)?;
        let space = area::band_at(self, slot);
        let terms = self.scroll_terms_without_pinned(slot, &space)?;
        let Some(band) = space.band else {
            return Some([0.0; 4]);
        };
        let edges = space.edges(&self.arena, slot);
        Some(std::array::from_fn(|e| match terms.band_reaches[e] {
            true => area::depth([0.0, band[e]], edges[e] - terms.reach[e]),
            false => 0.0,
        }))
    }

    /// Every live scroller, whose terms a host writes after each layout (D14).
    pub fn scrollers(&self) -> Vec<NodeKey> {
        self.arena
            .reach_slots
            .0
            .iter()
            .map(|slot| self.arena.key(slot))
            .collect()
    }

    /// Every live box, no scroller, whose style can reach past its border box (D13): a host asks
    /// [`Self::box_reach`] of these after each layout, and of no other box.
    pub fn reaching_boxes(&self) -> Vec<NodeKey> {
        self.arena
            .reach_slots
            .1
            .iter()
            .map(|slot| self.arena.key(slot))
            .collect()
    }

    /// Every live box whose `-exact-safe-area-extend` names at least one edge (D13): a host asks
    /// [`Self::extension`] of these after each layout, and of no other box.
    pub fn extending_boxes(&self) -> Vec<NodeKey> {
        self.arena
            .reach_slots
            .2
            .iter()
            .map(|slot| self.arena.key(slot))
            .collect()
    }

    /// Each box, no scroller, that is the parent of a content owner's root, a bar's item aside,
    /// which lies in the bar: the boxes a host could mount an owner's native container in, of
    /// which it asks [`Self::holder_reach`].
    pub fn owner_holders(&self) -> Vec<NodeKey> {
        let arena = &self.arena;
        let mut holders = Vec::new();
        for root in arena.blocks.roots() {
            if !block::owns(arena, root) || arena.blocks.held(root).is_some_and(|b| b.bar_item) {
                continue;
            }
            if let Some(parent) = arena.parent(root).filter(|&p| !area::scroll_view(arena, p)) {
                let key = arena.key(parent);
                if !holders.contains(&key) {
                    holders.push(key);
                }
            }
        }
        holders
    }

    /// How far the box `key`, no scroller, reaches past its laid-out border box on each edge, top
    /// right bottom left, in points in its layout's space (D13): on each edge
    /// `-exact-safe-area-reach` names, or under `auto` where it paints a plain colour fill and no
    /// ancestor lies across the area's inner side, to the outer side of the area that reaches it
    /// where its border edge meets or lies inside that area, no further than reach's stops; 0
    /// elsewhere, and while the band is unavailable. Its layout, its observations and its geometry
    /// keep its laid-out box. `None` for a scroller, whose terms carry its reach, and for a box not
    /// live, not laid out or where the kernel is not told.
    pub fn box_reach(&self, key: NodeKey) -> Option<[f32; 4]> {
        self.reach_of(key, false)
    }

    /// [`Self::box_reach`] for the box `key` as the box its host mounts a content owner's native
    /// container in, as UIKit's arrangement of two panes is mounted in the box it arranges (D13,
    /// "A box that holds an owner"). Under `auto` it reaches on every edge, as a scroller does, so
    /// that the container runs to the allocation's edge and the owner inside is handed the band
    /// and clears it once (D2, "Nested owners clear once"); but on an edge where Exact reserves for
    /// it (an ancestor's safe-area padding or additional insets, a bar's slot) it reaches nothing,
    /// since the platform hands the owner inside its band and nothing of what Exact reserves, and
    /// a container run through the reservation would put that owner's content in it. `none` and
    /// named edges are its author's, as on any box. Only the host knows which of
    /// [`Self::owner_holders`] it mounts a container in, and it applies this reach there alone.
    pub fn holder_reach(&self, key: NodeKey) -> Option<[f32; 4]> {
        self.reach_of(key, true)
    }

    /// [`Self::box_reach`], or [`Self::holder_reach`] where `holder`.
    fn reach_of(&self, key: NodeKey, holder: bool) -> Option<[f32; 4]> {
        let arena = &self.arena;
        let slot = self.laid_out_slot(key)?;
        if area::scroll_view(arena, slot) {
            return None;
        }
        let space = area::band_at(self, slot);
        if !space.placed() {
            return None;
        }
        // Where the session's canvas paints the document's ground, the first root paints no colour
        // and takes no reach for it (D13, "The session's margins")
        let canvas = space.owner.is_none() && space.margins.iter().any(|&m| m > 0.0);
        let mut named = box_reached(arena, slot, holder);
        if !holder
            && canvas
            && arena.roots().first() == Some(&slot)
            && arena.style(slot).rare.safe_area_reach == SafeAreaReach::Auto
        {
            named = [false; 4];
        }
        let Some(band) = space.band.filter(|_| named.contains(&true)) else {
            return Some([0.0; 4]);
        };
        let pass = match arena.style(slot).rare.safe_area_reach == SafeAreaReach::Auto {
            true => Pass::Observed,
            false => Pass::Drawable(self),
        };
        let reached = area::walk(arena, slot, &space, band, None, pass);
        if arena.style(slot).rare.safe_area_reach == SafeAreaReach::Auto {
            // A holder reaches nothing Exact reserves for it; a plain fill an ancestor lays out
            // in the band, as a header's hairline in a title bar the page covers, paints where it
            // lies, over that ancestor's own picture of the band
            named = match holder {
                true => std::array::from_fn(|e| named[e] && !reached.reserving[e]),
                false => std::array::from_fn(|e| named[e] && !reached.spanned[e]),
            };
        }
        let (sides, stops) = (&reached.sides, reached.stops);
        Some(reach_on(self, slot, &space, sides, reached.spanned, named, stops).0)
    }

    /// Whether `key` is statically eligible to show a background extension strip (LLP 1123 D13):
    /// a plain view or image box with visible overflow, no clip-path/mask/filter, and no filtered
    /// ancestor whose filter the strip would escape.
    pub fn can_extend(&self, key: NodeKey) -> bool {
        let Some(slot) = self.arena.resolve(key) else {
            return false;
        };
        can_extend_slot(&self.arena, slot)
    }

    /// How far the box `key`'s picture is mirrored past its laid-out border box on each edge, top
    /// right bottom left (D13's extension), in points in its layout's space. On an edge it extends
    /// on, `auto` is the distance reach would have there were the box to reach that edge, whatever
    /// its `-exact-safe-area-reach`, and 0 while the band is unavailable; a length is taken as
    /// given and a calculation below 0 counts as 0. 0 on an edge it does not extend on. `None` when
    /// it extends on no edge or is not live or not laid out.
    pub fn extension(&self, key: NodeKey) -> Option<[f32; 4]> {
        let arena = &self.arena;
        let slot = arena.resolve(key)?;
        let named = extended(arena, slot);
        if !named.contains(&true) {
            return None;
        }
        self.laid_out_frame(key)?;
        let space = area::band_at(self, slot);
        let auto = match space.band.filter(|_| space.placed()) {
            Some(band) => {
                let reached = area::walk(arena, slot, &space, band, None, Pass::Drawable(self));
                let (sides, stops) = (&reached.sides, reached.stops);
                reach_on(self, slot, &space, sides, reached.spanned, named, stops).0
            }
            None => [0.0; 4],
        };
        let style = arena.style(slot);
        let env = super::owner::env_for(arena, slot, style);
        let rare = &style.rare;
        let bounds = [
            &rare.safe_area_extend_bounds_top,
            &rare.safe_area_extend_bounds_right,
            &rare.safe_area_extend_bounds_bottom,
            &rare.safe_area_extend_bounds_left,
        ];
        // A bound that resolves to `auto`, through a fallback too, is `auto`
        Some(std::array::from_fn(|e| {
            match (named[e], bounds[e].resolve(&env)) {
                (false, _) => 0.0,
                (true, Dimension::Auto) => auto[e],
                (true, d) => d.at_basis(&env, 0.0).max(0.0),
            }
        }))
    }
}

pub(super) fn terms(kernel: &Kernel, slot: u32, space: &Space) -> ScrollTerms {
    terms_holding(kernel, slot, space, None).0
}

/// [`terms`], with whether the reservation of the bar's slot `bar` lies in `slot`'s area
/// (`area::walk`).
pub(super) fn terms_holding(
    kernel: &Kernel,
    slot: u32,
    space: &Space,
    bar: Option<area::BarSlot>,
) -> (ScrollTerms, bool) {
    let arena = &kernel.arena;
    let Some(band) = space.band else {
        let ignored = ignore::edges(arena, slot, SafeAreaIgnore::Container);
        let transparent = space
            .owner
            .is_some_and(|o| block::transparent_bar(arena, o));
        let mut container = ignored.map(|ignores| !ignores);
        if transparent {
            container[0] = false;
        }
        let kb = keyboard::taken(arena, slot, space, 0.0)
            .max(keyboard::under_toolbars_in(arena, slot, space, 0.0));
        let mut terms = ScrollTerms {
            keyboard: [0.0, 0.0, kb, 0.0],
            container,
            ..Default::default()
        };
        let own = own_slots(arena, slot, space);
        terms.cross_axis_x =
            area::cross_axis_x_eligible(kernel, slot, space, [0.0; 4], &terms, &own);
        return (terms, false);
    };
    let area = area::walk(arena, slot, space, band, bar, Pass::Drawable(kernel));
    let (terms, _) = build_terms(
        kernel,
        slot,
        space,
        band,
        area.sides,
        area.reserving,
        area.band_reaches,
        area.carried,
        area.band_relative,
        area.spanned,
        area.stops,
    );
    (terms, area.held)
}

/// Builds D14 `ScrollTerms` and session-margin reach (`past`) for scroller `slot` from the
/// drawable incoming area (`sides`, `reserving`, `band_reaches`, `carried`, `band_relative`,
/// `spanned`, `stops`). Shared by [`terms_holding`] and `area::cross_pass` so cross-axis
/// settled-inset checks use the exact terms published to hosts.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_terms(
    kernel: &Kernel,
    slot: u32,
    space: &Space,
    band: [f32; 4],
    mut sides: [[f32; 2]; 4],
    mut reserving: [bool; 4],
    band_reaches: [bool; 4],
    carried: [bool; 4],
    band_relative: [bool; 4],
    spanned: [bool; 4],
    stops: Option<([f32; 4], [bool; 4])>,
) -> (ScrollTerms, [f32; 4]) {
    let arena = &kernel.arena;
    let ignored = ignore::edges(arena, slot, SafeAreaIgnore::Container);
    let transparent = space
        .owner
        .is_some_and(|o| block::transparent_bar(arena, o));
    let mut container = ignored.map(|ignores| !ignores);
    let roots = area::owner_root_reserving(arena, slot, space, &mut sides, &mut reserving);
    // A transparent navigation bar leaves only the owner's unreserved top band un-inset; an
    // ancestor bar or safe-area reservation on the top edge still insets the scroller (LLP 1123).
    if transparent && !reserving[0] {
        container[0] = false;
    }
    for e in (0..4).filter(|&e| roots[e]) {
        container[e] = true;
    }
    let named = reached(arena, slot);
    let (reach, past) = reach_on(kernel, slot, space, &sides, spanned, named, stops);
    let edges = space.edges(arena, slot);
    // Its own bars, in slots on its scrollport, are its inset to the innermost slot's inner side,
    // past what is reserved outside it where that lies further out (D12); they move no reach
    let own = own_slots(arena, slot, space);
    for e in (0..4).filter(|&e| own[e].is_some()) {
        container[e] = true;
    }
    let tolerance = area::tolerance(arena);
    let reserved = std::array::from_fn(|e| {
        let at = edges[e] - reach[e];
        // A reach that goes on into the session's margin carries the margin as its depth, measured
        // at the page's offset zero, to the page's area's edge, unless it ignores the region there
        let margin = past[e] > 0.0 && container[e];
        let from_outer = match (reserving[e], margin) {
            (true, true) if sides[e][0] <= tolerance && sides[e][1] >= -tolerance => {
                Some(area::depth([-space.margins[e], sides[e][1].max(0.0)], at))
            }
            (true, true) => {
                Some(area::depth(sides[e], at).max(area::depth([-space.margins[e], 0.0], at)))
            }
            (true, false) => Some(area::depth(sides[e], at)),
            (false, true) => Some(area::depth([-space.margins[e], 0.0], at)),
            (false, false) => None,
        };
        let from_own = own[e].map(|o| (o - at).max(0.0));
        match (from_outer, from_own) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    });
    let carried_depth = std::array::from_fn(|e| {
        let at = edges[e] - reach[e];
        carried[e].then(|| area::depth(sides[e], at))
    });
    let band_extra = std::array::from_fn(|e| {
        if !reserving[e]
            || !band_relative[e]
            || !band_reaches[e]
            || carried[e]
            || past[e] > 0.0
            || roots[e]
            || own[e].is_some()
        {
            return None;
        }
        let at = edges[e] - reach[e];
        if at > tolerance {
            return None;
        }
        let res = reserved[e]?;
        let base = area::depth([0.0, band[e]], at);
        (res >= base - tolerance).then_some((res - base).max(0.0))
    });
    // A keyboard toolbar it meets raises its bottom term (D7, `overlays-content`)
    let kb = keyboard::taken(arena, slot, space, reach[2])
        .max(keyboard::under_toolbars_in(arena, slot, space, reach[2]));
    let mut terms = ScrollTerms {
        reach,
        reserved,
        carried: carried_depth,
        band_extra,
        keyboard: [0.0, 0.0, kb, 0.0],
        band_reaches,
        container,
        pinned_depth: None,
        cross_axis_x: false,
    };
    terms.cross_axis_x = area::cross_axis_x_eligible(kernel, slot, space, band, &terms, &own);
    (terms, past)
}

/// How far in from the space's edges the inner side of the innermost of the scroller `slot`'s own
/// bars' slots lies on each edge, where it has a bar there (D12).
fn own_slots(arena: &NodeArena, slot: u32, space: &Space) -> [Option<f32>; 4] {
    let mut inner = [None; 4];
    if !super::bar::has_bars(arena, slot) {
        return inner;
    }
    let border = area::border(arena, slot);
    for &child in arena.children(slot) {
        let (Some(e), Some(s)) = (
            super::bar::edge(arena, child),
            arena.observations.bars.slots.get(&child),
        ) else {
            continue;
        };
        // A slot with no depth still lies past what the scroller reserves, which its inset clears;
        // the content starts inside the border, so the inset clears to the slot less the border
        let side = space.slot_inner(s.rect, e) - border[e];
        inner[e] = Some(inner[e].map_or(side, |i: f32| i.max(side)));
    }
    inner
}

/// How far `slot` reaches past its border box on each edge `named` names (D13): total reach and
/// the portion extending past the page's area into the session's margins ([`session_margins`]).
/// Reaches to the outer side of the area that reaches it, `sides`, where that area has depth and
/// its border edge meets or lies inside it within half a device pixel, no further than the
/// ancestors' stops; 0 elsewhere. At the area's inner side it meets the area only where no
/// ancestor lies across that side (`spanned`, `area::meets`): a list below a header that fills a
/// title bar the page covers is no scroller at the window's top. Under `resizes-content` a
/// vertical scroller reaches through the keyboard layer as through the band, touching it at the
/// keyboard's top, as SwiftUI's `List` reaches under the keys, and any other box stops at the
/// keyboard's top, where the content root ends, as SwiftUI's
/// `background(_:ignoresSafeAreaEdges:)` does. Outside every owner, a reach
/// that arrives at the page's area's edge goes on through the session's margin there.
pub(super) fn reach_on(
    kernel: &Kernel,
    slot: u32,
    space: &Space,
    sides: &[[f32; 2]; 4],
    spanned: [bool; 4],
    named: [bool; 4],
    known_stops: Option<([f32; 4], [bool; 4])>,
) -> ([f32; 4], [f32; 4]) {
    let arena = &kernel.arena;
    let tolerance = area::tolerance(arena);
    let edges = space.edges(arena, slot);
    let keys = space
        .owner
        .map_or([0.0; 4], |owner| keyboard::cover(arena, owner));
    let vertical = area::scroll_view(arena, slot) && area::scroll_axes(arena, slot).1;
    // The keyboard's top, where the content root ends, is an inner side no ancestor lies across
    let keyed: [bool; 4] =
        std::array::from_fn(|e| vertical && sides[e][0] < keys[e] && sides[e][1] < keys[e]);
    let sides: [[f32; 2]; 4] = std::array::from_fn(|e| match vertical && sides[e][0] < keys[e] {
        true => [sides[e][0], sides[e][1].max(keys[e])],
        false => sides[e],
    });
    let cover = if vertical { [0.0; 4] } else { keys };
    let touches: [bool; 4] = std::array::from_fn(|e| {
        let spanned = spanned[e] && !keyed[e];
        named[e] && sides[e][1] > sides[e][0] && area::meets(sides[e], spanned, edges[e], tolerance)
    });
    let margin = |e: usize| named[e] && space.margins[e] > 0.0;
    // Walk the ancestors only where an edge would reach past the box
    let (stops, stopped) = match known_stops {
        Some(known) => known,
        None if (0..4).any(|e| touches[e] && edges[e] > sides[e][0] || margin(e)) => {
            stops(arena, slot, space)
        }
        None => ([0.0; 4], [false; 4]),
    };
    let reach: [f32; 4] = std::array::from_fn(|e| match touches[e] {
        true => (edges[e] - sides[e][0].max(cover[e]).max(stops[e])).max(0.0),
        false => 0.0,
    });
    let past = session_margins(kernel, slot, space, &edges, &reach, named, stopped);
    (std::array::from_fn(|e| reach[e] + past[e]), past)
}

/// How far past the page's area the reach of `slot`, a box outside every owner, goes on into the
/// session's margins on each edge (D13, "The session's margins"): the margin where it names the
/// edge, its reach `reach` arrives at the page's area's edge, from its border edge `edges`, within
/// half a device pixel, and no ancestor stops reach there (`stopped`); and, for a box the page
/// scrolls, where the document's scrollable overflow does not extend past the page's area on that
/// edge, its frames lying where they lie at the page's offset zero. 0 elsewhere and in every owner.
fn session_margins(
    kernel: &Kernel,
    slot: u32,
    space: &Space,
    edges: &[f32; 4],
    reach: &[f32; 4],
    named: [bool; 4],
    stopped: [bool; 4],
) -> [f32; 4] {
    if space.owner.is_some() || !space.margins.iter().any(|&m| m > 0.0) {
        return [0.0; 4];
    }
    let arena = &kernel.arena;
    let tolerance = area::tolerance(arena);
    let active: [bool; 4] = std::array::from_fn(|e| {
        space.margins[e] > 0.0
            && named[e]
            && !stopped[e]
            && (edges[e] - reach[e]).abs() <= tolerance
    });
    let overflows = if active[1] || active[2] {
        page_overflow(kernel, slot, space, active[1], active[2])
    } else {
        [false; 4]
    };
    std::array::from_fn(|e| match active[e] && !overflows[e] {
        true => space.margins[e],
        false => 0.0,
    })
}

/// The edges, top right bottom left, past which the document's scrollable overflow extends, for
/// `slot` a box the page scrolls: the bottom and the right, which the page scrolls toward, where
/// what is laid out below its root passes the viewport (`Observations::scroll_max` over
/// `Kernel::scroll_max`). None for a box the page does not scroll: a document top-layer box, one
/// in a `fixed` box the viewport contains, and one in a root that scrolls itself.
fn page_overflow(
    kernel: &Kernel,
    slot: u32,
    space: &Space,
    check_right: bool,
    check_bottom: bool,
) -> [bool; 4] {
    if space.root.is_some() {
        return [false; 4];
    }
    let arena = &kernel.arena;
    let (mut at, mut root) = (Some(slot), slot);
    while let Some(s) = at {
        if crate::style::fixed::containing_block(arena, s) == Some(FixedContainingBlock::Viewport) {
            return [false; 4];
        }
        root = s;
        at = arena.parent(s);
    }
    if crate::scroll_extent::scrolls(arena, root) {
        return [false; 4];
    }
    let past = |x: bool| arena.observations.scroll_max(kernel, root, x) > 0.5;
    [
        false,
        check_right && past(true),
        check_bottom && past(false),
        false,
    ]
}

/// The edges `slot`'s `-exact-safe-area-extend` extends on, top right bottom left, `start` and
/// `end` resolved against its `direction` (D13).
fn extended(arena: &NodeArena, slot: u32) -> [bool; 4] {
    let bits = arena.style(slot).rare.safe_area_extend;
    let has = |v: SafeAreaExtend| bits & v.keyword_bits() != 0;
    let (right, left) = match super::owner::rtl(arena, slot) {
        false => (SafeAreaExtend::End, SafeAreaExtend::Start),
        true => (SafeAreaExtend::Start, SafeAreaExtend::End),
    };
    [
        has(SafeAreaExtend::Top),
        has(SafeAreaExtend::Right) || has(right),
        has(SafeAreaExtend::Bottom),
        has(SafeAreaExtend::Left) || has(left),
    ]
}

/// The edges `slot`'s `-exact-safe-area-reach` reaches on, top right bottom left: every edge
/// under `auto`, a scroller's default, else the edges it names, `start` and `end` resolved
/// against its `direction` (D13).
pub(super) fn reached(arena: &NodeArena, slot: u32) -> [bool; 4] {
    let style = arena.style(slot);
    if style.rare.safe_area_reach == SafeAreaReach::Auto {
        return [true; 4];
    }
    let bits = style.rare.safe_area_reach_edges;
    let has = |v: SafeAreaEdges| bits & v.keyword_bits() != 0;
    let (right, left) = match super::owner::rtl(arena, slot) {
        false => (SafeAreaEdges::End, SafeAreaEdges::Start),
        true => (SafeAreaEdges::Start, SafeAreaEdges::End),
    };
    [
        has(SafeAreaEdges::Top),
        has(SafeAreaEdges::Right) || has(right),
        has(SafeAreaEdges::Bottom),
        has(SafeAreaEdges::Left) || has(left),
    ]
}

/// How far in from the space's edges reach may go at most, top right bottom left: the furthest
/// in of the padding edges of the ancestors between `slot` and its layout's root, the root
/// included, that clip on that edge's axis, have a border on that edge, or are drawn through a
/// transform, a press scale or translation, a perspective, a filter, a clip path or a mask (D13);
/// and where an owner's root's own placement sets it in from its block's edge (D3). With it,
/// whether any such ancestor stops reach on each edge, which keeps it out of the session's margins.
fn stops(arena: &NodeArena, slot: u32, space: &Space) -> ([f32; 4], [bool; 4]) {
    let (mut limit, mut stopped) = ([0.0f32; 4], [false; 4]);
    let mut above = (space.root != Some(slot))
        .then(|| arena.parent(slot))
        .flatten();
    while let Some(s) = above {
        area::apply_stop(arena, s, space, &mut limit, &mut stopped);
        above = (space.root != Some(s)).then(|| arena.parent(s)).flatten();
    }
    // An owner's root its own placement sets in past the band keeps its subtree out of the band there, as
    // nothing of a box set off past a column beside it paints under that column on the web (D3)
    if let Some(root) = space.owner {
        let offset = block::root_offset(arena, root);
        for e in 0..4 {
            limit[e] = limit[e].max(offset[e]);
        }
    }
    (limit, stopped)
}

/// The edges a non-scrolling box reaches on (D13): those `-exact-safe-area-reach` names, or under
/// `auto` every edge where it paints a plain fill, or holds an owner (`holder`). None for a box
/// whose edge is its host's drawing (a text, a replaced box, a control), one that clips its
/// overflow or one drawn through what stops reach, which show no strip of an extension either.
fn box_reached(arena: &NodeArena, slot: u32, holder: bool) -> [bool; 4] {
    let (x, y) = area::overflow(arena, slot);
    let style = arena.style(slot);
    if arena.node_type(slot) != crate::NodeType::View
        || x != Overflow::Visible
        || y != Overflow::Visible
        || area::drawn_through(style)
    {
        return [false; 4];
    }
    // An edge it extends on has its strip drawn by the extension's mirror (D13)
    let extended = extended(arena, slot);
    let named = match style.rare.safe_area_reach == SafeAreaReach::Auto {
        true => [holder || plain_fill(arena, slot); 4],
        false => reached(arena, slot),
    };
    std::array::from_fn(|e| named[e] && !extended[e])
}

/// Whether `slot` paints a plain colour fill (D13): a background colour that paints in either
/// appearance and fills a rectangle undecorated by a background image, a border, a radius, a
/// shadow or a material, as a SwiftUI colour's background ignores the safe area and a UIKit view's
/// background colour fills its bounds.
fn plain_fill(arena: &NodeArena, slot: u32) -> bool {
    let material = arena
        .props(slot)
        .str(crate::PropId::BackgroundMaterial)
        .is_some();
    !material && plain_style(arena.style(slot))
}

/// Whether `slot` is statically eligible to extend its picture past its border box (LLP 1123 D13):
/// a plain view or image box with visible overflow, no clip-path/mask/filter, and no filtered
/// ancestor whose filter the strip would escape.
fn can_extend_slot(arena: &NodeArena, slot: u32) -> bool {
    if !matches!(
        arena.node_type(slot),
        crate::NodeType::View | crate::NodeType::Image
    ) {
        return false;
    }
    if area::overflow(arena, slot) != (Overflow::Visible, Overflow::Visible) {
        return false;
    }
    let style = arena.style(slot);
    if style.rare.clip_path.has_path()
        || style.rare.mask_image.gradient().is_some()
        || !style.filter.is_none()
    {
        return false;
    }
    let mut at = arena.parent(slot);
    while let Some(a) = at {
        if !arena.style(a).filter.is_none() {
            return false;
        }
        at = arena.parent(a);
    }
    true
}

/// Whether `c` paints visibly in either appearance (LLP 1123 D13).
fn color_paints(c: crate::style::ColorValue) -> bool {
    use crate::style::ColorValue;
    match c {
        ColorValue::Fixed(c) => c.a() > 0,
        ColorValue::LightDark(a, b) => a.a() > 0 && b.a() > 0,
        ColorValue::Wide(id) => crate::style::wide::wide(id)
            .is_some_and(|w| w.half(false).alpha > 0.0 && w.half(true).alpha > 0.0),
        ColorValue::Moving(_, a) => a > 0,
        ColorValue::Profiled(id) => {
            crate::style::profiled::profiled(id).is_some_and(|p| p.alpha > 0.0)
        }
        ColorValue::Role(_) | ColorValue::Platform(_) => true,
    }
}

/// Whether the style `s` paints a plain colour fill, its material aside ([`plain_fill`]).
fn plain_style(s: &StyleProps) -> bool {
    // A colour paints in either appearance, which the host picks: `currentColor` resolves through
    // `text_color`, and a role or platform colour paints unless known transparent
    let coloured = match s.background_color {
        Some(c) => color_paints(c),
        None => color_paints(s.text_color),
    };
    // It fills the border box, which has no border here, unless clipped to the content or text
    let fills = matches!(
        s.background_clip,
        crate::BackgroundClip::BorderBox | crate::BackgroundClip::PaddingBox
    );
    let radius = [
        &s.border_radius_top_left,
        &s.border_radius_top_right,
        &s.border_radius_bottom_right,
        &s.border_radius_bottom_left,
    ];
    coloured
        && fills
        && s.border_widths().iter().all(|&w| w == 0.0)
        && radius
            .iter()
            .all(|r| matches!(r, Dimension::Points(p) if *p == 0.0))
        && s.background_image == Default::default()
        && s.box_shadow.0.is_empty()
}

/// Whether `slot` is a scroller, whether its type and style let it reach past its border box, and
/// whether `-exact-safe-area-extend` names any edge (D13), for the arena's sets, which follow its
/// own style alone: a box that can reach is one [`box_reached`] could find reaching on an edge
/// whatever its direction (inherited), the edges it extends on and its material (a prop), which
/// [`Kernel::box_reach`] then reads.
pub(crate) fn reach_sets(arena: &NodeArena, slot: u32) -> (bool, bool, bool) {
    let style = arena.style(slot);
    let extends = style.rare.safe_area_extend != 0;
    if area::scroll_view(arena, slot) {
        return (true, false, extends);
    }
    let reaches = arena.node_type(slot) == crate::NodeType::View
        && area::overflow(arena, slot) == (Overflow::Visible, Overflow::Visible)
        && !area::drawn_through(style)
        && match style.rare.safe_area_reach == SafeAreaReach::Auto {
            true => plain_style(style),
            false => style.rare.safe_area_reach_edges != 0,
        };
    (false, reaches, extends)
}
