//! A vertical scroller's pinned depth (LLP 1123 D14, "The pinned depth"): how far up from its
//! reached scrollport's bottom edge pinned overlays cover the port across its laid-out width,
//! so a focused-editor reveal (D7, LLP 1116.008 D8) keeps clear of bars pinned over the scroller
//! without making them scroll insets at rest.

mod geometry;
mod paint;

use super::area::{self, Holder, Space};
use super::scroll_terms::ScrollTerms;
use crate::arena::NodeArena;
use crate::generated::{Display, PositionType};
use crate::id::{IdMap, IdSet, NodeFlags};
use crate::paint_order::Potentials;
use crate::style::Dimension;
use crate::Kernel;
use geometry::{cb_chain, intersect, relative_transform, surface_rect_in_port, Rect};
use paint::{own_paint, PaintKind};

/// The scroll containers inside a placement scope that translate a node's rendered box.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ScrollAttachment {
    /// True when `position: fixed` escapes to the document viewport outside every owner.
    fixed_to_viewport: bool,
    /// Kernel scroll containers inside `space.root`, outermost first, whose content scroll moves
    /// this node.
    scrollers: Vec<u32>,
}

impl ScrollAttachment {
    /// Whether every scroll offset that moves `self` also moves `port` by the same amount,
    /// while `port`'s own content offset leaves `self` in place.
    fn qualifies_for(&self, port_slot: u32, port: &ScrollAttachment) -> bool {
        if self.scrollers.contains(&port_slot) {
            return false;
        }
        if !self.fixed_to_viewport && port.fixed_to_viewport {
            return false;
        }
        self.scrollers.len() <= port.scrollers.len()
            && self
                .scrollers
                .iter()
                .zip(&port.scrollers)
                .all(|(a, b)| a == b)
    }

    /// Whether `self` stays in place while `enclosing` scrolls.
    fn fixed_against(&self, enclosing: u32) -> bool {
        !self.scrollers.contains(&enclosing)
    }
}

/// One painted surface contributing to an overlay's coverage in a port's local coordinates.
#[derive(Clone, Debug)]
struct SurfaceRect {
    /// Node slot of the painted surface (for re-mapping into enclosing ports).
    slot: u32,
    /// Inset from the surface's border box to its painted rectangle (`[top, right, bottom, left]`).
    paint_inset: [f32; 4],
    /// Clipped surface rectangle in the target port's local coordinates.
    rect: Rect,
    kind: PaintKind,
    attachment: ScrollAttachment,
}

/// A full-width covered strip `[top, bottom]` in its port's local coordinates.
#[derive(Clone, Copy, Debug)]
struct Strip {
    top: f32,
    bottom: f32,
}

impl Strip {
    /// Effective cleared bottom edge in `geom`'s local coordinates: a strip anchored at the
    /// laid-out bottom clears all the way down to `geom.native_bottom` through any bottom reach.
    fn cleared_bottom(self, geom: &PortGeom, tol: f32) -> f32 {
        if (self.bottom - geom.laid_out[3]).abs() <= tol + 1e-3 {
            geom.native_bottom
        } else {
            self.bottom
        }
    }
}

#[derive(Clone, Debug)]
struct PortResult {
    strips: Vec<Strip>,
    surfaces: Vec<SurfaceRect>,
}

/// Per-pass memoization shared across scrollers in [`Kernel::all_scroll_terms`] and across nested
/// enclosing ports in one [`Kernel::scroll_terms`] call.
#[derive(Default)]
pub(super) struct PinnedCache {
    ranks: IdMap<u32, Vec<i64>>,
    potentials: IdMap<u32, Potentials>,
    strips: IdMap<u32, Option<PortResult>>,
}

/// Compute D14's pinned depth for the scroller `slot` in `space` with its already-computed `terms`,
/// sharing memoized paint ranks and port strips through `cache`. Returns `None` for a
/// horizontal-only scroller or where geometry the kernel lacks could change which strips remain.
pub(super) fn pinned_depth_cached(
    kernel: &Kernel,
    slot: u32,
    space: &Space,
    terms: &ScrollTerms,
    cache: &mut PinnedCache,
) -> Option<f32> {
    let arena = &kernel.arena;
    if !space.placed() || !area::scroll_axes(arena, slot).1 {
        return None;
    }
    if arena.pinned_slots.is_empty() {
        return Some(0.0);
    }
    let holder = area::holder(arena, slot);
    let port_geom = port_geometry(arena, slot, space, terms);
    if port_geom.laid_out[2] - port_geom.laid_out[0] <= 0.0 || port_geom.native_height <= 0.0 {
        return Some(0.0);
    }
    let port_attach = scroll_attachment(arena, slot, space.root);
    let result =
        compute_port_strips_cached(kernel, slot, holder, space, &port_geom, &port_attach, cache)?;
    if result.strips.is_empty() {
        return Some(0.0);
    }
    let tol = area::tolerance(arena);
    let mut strips = result.strips;
    let surfaces = result.surfaces;

    // Filter inner strips contained in an enclosing vertical port's strip whose covering surfaces
    // stay in place against that enclosing port as it scrolls (D14, "Measurement").
    for &enc in &port_attach.scrollers {
        if !area::scroll_axes(arena, enc).1 {
            continue;
        }
        let fixed_vis: Vec<&SurfaceRect> = surfaces
            .iter()
            .filter(|s| s.kind == PaintKind::Visible && s.attachment.fixed_against(enc))
            .collect();
        if fixed_vis.is_empty() {
            continue;
        }
        let fixed_for_strip: Vec<bool> = strips
            .iter()
            .map(|st| {
                strip_for_edge(
                    &fixed_vis,
                    port_geom.laid_out[0],
                    port_geom.laid_out[2],
                    port_geom.reached_top,
                    st.bottom,
                    tol,
                )
                .is_some_and(|fs| fs.top <= st.top + 1e-3)
            })
            .collect();
        if !fixed_for_strip.iter().any(|&covered| covered) {
            continue;
        }
        let Some(rel_tf) = relative_transform(kernel, slot, enc, space) else {
            continue;
        };
        let enc_terms = kernel.scroll_terms_without_pinned(enc, space)?;
        let enc_geom = port_geometry(arena, enc, space, &enc_terms);
        let enc_max_bottom = enc_geom.native_bottom.max(enc_geom.laid_out[3]);
        let mapped_candidates: Vec<Option<Rect>> = strips
            .iter()
            .zip(&fixed_for_strip)
            .map(|(st, &fixed_covers)| {
                if !fixed_covers {
                    return None;
                }
                let mapped = rel_tf.map_rect([
                    port_geom.laid_out[0],
                    st.top,
                    port_geom.laid_out[2],
                    st.bottom,
                ])?;
                let horiz = mapped[0] >= enc_geom.laid_out[0] - tol
                    && mapped[2] <= enc_geom.laid_out[2] + tol;
                let vert =
                    mapped[1] >= enc_geom.reached_top - tol && mapped[3] <= enc_max_bottom + tol;
                (horiz && vert).then_some(mapped)
            })
            .collect();
        if !mapped_candidates.iter().any(Option::is_some) {
            continue;
        }
        let enc_attach = scroll_attachment(arena, enc, space.root);
        let enc_result =
            compute_port_strips_cached(kernel, enc, holder, space, &enc_geom, &enc_attach, cache)?;
        if enc_result.strips.is_empty() {
            continue;
        }
        let moving_vis: Vec<&SurfaceRect> = surfaces
            .iter()
            .filter(|s| s.kind == PaintKind::Visible && !s.attachment.fixed_against(enc))
            .collect();
        let moving_all: Vec<&SurfaceRect> = surfaces
            .iter()
            .filter(|s| !s.attachment.fixed_against(enc))
            .collect();

        let mut next_strips = Vec::with_capacity(strips.len());
        for (st, mapped_opt) in strips.into_iter().zip(mapped_candidates) {
            let Some(mapped) = mapped_opt else {
                next_strips.push(st);
                continue;
            };
            let covered_by_enc = enc_result.strips.iter().any(|es| {
                es.top <= mapped[1] + tol && es.cleared_bottom(&enc_geom, tol) >= mapped[3] - tol
            });
            if !covered_by_enc {
                next_strips.push(st);
                continue;
            }
            let moving_lo = strip_for_edge(
                &moving_vis,
                port_geom.laid_out[0],
                port_geom.laid_out[2],
                port_geom.reached_top,
                st.bottom,
                tol,
            );
            let moving_hi = strip_for_edge(
                &moving_all,
                port_geom.laid_out[0],
                port_geom.laid_out[2],
                port_geom.reached_top,
                st.bottom,
                tol,
            );
            match (moving_lo, moving_hi) {
                (None, None) => {}
                (Some(lo), Some(hi))
                    if (lo.top - hi.top).abs() <= 1e-3 && (lo.bottom - hi.bottom).abs() <= 1e-3 =>
                {
                    next_strips.push(lo);
                }
                // A host-dependent surface moving with `enc` could keep or extend an inner strip.
                _ => return None,
            }
        }
        strips = next_strips;
        if strips.is_empty() {
            return Some(0.0);
        }
    }
    let highest_top = strips.iter().map(|st| st.top).fold(f32::INFINITY, f32::min);
    if !highest_top.is_finite() {
        return Some(0.0);
    }
    let depth = (port_geom.native_bottom - highest_top).clamp(0.0, port_geom.native_height);
    Some(if depth == 0.0 { 0.0 } else { depth })
}

struct PortGeom {
    /// Laid-out scrollport in port-local (`space` pre-transform) coordinates.
    laid_out: Rect,
    /// Qualifying anchor Y edges in port-local coordinates.
    anchors: Vec<f32>,
    /// Reached scrollport top in port-local coordinates.
    reached_top: f32,
    /// Reached border-box bottom in port-local coordinates, matching `ScrollTerms::keyboard` and
    /// `ScrollTerms::reserved`.
    native_bottom: f32,
    /// Reached border-box height in port-local coordinates.
    native_height: f32,
}

impl PortGeom {
    fn reached_port_rect(&self) -> Rect {
        [
            self.laid_out[0],
            self.reached_top,
            self.laid_out[2],
            self.native_bottom,
        ]
    }
}

fn port_geometry(arena: &NodeArena, slot: u32, space: &Space, terms: &ScrollTerms) -> PortGeom {
    let (sw, sh) = space.size;
    let port_edges = space.port_edges(arena, slot);
    let box_edges = space.edges(arena, slot);
    let laid_out = [
        port_edges[3],
        port_edges[0],
        sw - port_edges[1],
        sh - port_edges[2],
    ];
    let reached_top = laid_out[1] - terms.reach[0];
    let native_top = box_edges[0] - terms.reach[0];
    let native_bottom = (sh - box_edges[2]) + terms.reach[2];
    let native_height = (native_bottom - native_top).max(0.0);
    let mut anchors = Vec::with_capacity(2);
    anchors.push(laid_out[3]);
    if terms.keyboard[2] > 0.0 {
        let key_local = native_bottom - terms.keyboard[2];
        if (key_local - laid_out[3]).abs() > 1e-3 {
            anchors.push(key_local);
        }
    }
    PortGeom {
        laid_out,
        anchors,
        reached_top,
        native_bottom,
        native_height,
    }
}

fn compute_port_strips_cached(
    kernel: &Kernel,
    port_slot: u32,
    holder: Holder,
    space: &Space,
    port: &PortGeom,
    port_attach: &ScrollAttachment,
    cache: &mut PinnedCache,
) -> Option<PortResult> {
    if let Some(cached) = cache.strips.get(&port_slot) {
        return cached.clone();
    }
    let computed = compute_port_strips(kernel, port_slot, holder, space, port, port_attach, cache);
    cache.strips.insert(port_slot, computed.clone());
    computed
}

fn compute_port_strips(
    kernel: &Kernel,
    port_slot: u32,
    holder: Holder,
    space: &Space,
    port: &PortGeom,
    port_attach: &ScrollAttachment,
    cache: &mut PinnedCache,
) -> Option<PortResult> {
    let arena = &kernel.arena;
    let mut surfaces: Vec<SurfaceRect> = Vec::new();
    let mut seen_slots: IdSet<u32> = IdSet::default();
    let mut unknown_relative_scroll = false;
    let port_chain = cb_chain(arena, port_slot, space.root);
    let port_bounds = port.reached_port_rect();

    for ov in arena.pinned_slots.iter() {
        if !qualifies_overlay(arena, ov, port_slot, holder, space, port_attach, cache) {
            continue;
        }
        let ov_attach = scroll_attachment(arena, ov, space.root);
        let relative_scrolls = ov_attach != *port_attach
            && enclosing_can_scroll(kernel, holder, &ov_attach, port_attach);
        let relative_scrolls_x = ov_attach != *port_attach
            && enclosing_can_scroll_x(kernel, holder, &ov_attach, port_attach);
        // Clip rounded-corner checks to the port's bounds (horizontally only when vertical relative
        // scroll moves `ov` in Y, or unclipped if horizontal scroll moves `ov` in X).
        let corner_bounds = if relative_scrolls_x {
            None
        } else if relative_scrolls {
            Some([port_bounds[0], -1e9, port_bounds[2], 1e9])
        } else {
            Some(port_bounds)
        };
        let before = surfaces.len();
        collect_overlay_surfaces(
            kernel,
            ov,
            port_slot,
            &port_chain,
            corner_bounds,
            holder,
            space,
            &ov_attach,
            cache,
            &mut seen_slots,
            &mut surfaces,
        );
        if surfaces.len() > before && relative_scrolls {
            unknown_relative_scroll = true;
        }
    }

    if surfaces.is_empty() {
        return Some(PortResult {
            strips: Vec::new(),
            surfaces,
        });
    }

    let tol = area::tolerance(arena);
    let visible_only: Vec<&SurfaceRect> = surfaces
        .iter()
        .filter(|s| s.kind == PaintKind::Visible)
        .collect();
    let with_host: Vec<&SurfaceRect> = surfaces.iter().collect();

    let mut out = Vec::new();
    for &anchor_y in &port.anchors {
        let edge_y = anchor_y.min(port.native_bottom);
        let lower = strip_for_edge(
            &visible_only,
            port.laid_out[0],
            port.laid_out[2],
            port.reached_top,
            edge_y,
            tol,
        );
        let upper = strip_for_edge(
            &with_host,
            port.laid_out[0],
            port.laid_out[2],
            port.reached_top,
            edge_y,
            tol,
        );
        match (lower, upper) {
            (None, None) => {}
            (Some(lo), Some(hi))
                if (lo.top - hi.top).abs() <= 1e-3 && (lo.bottom - hi.bottom).abs() <= 1e-3 =>
            {
                out.push(lo);
            }
            // A host-dependent surface could create or extend a strip: unavailable (D14).
            _ => return None,
        }
    }

    if unknown_relative_scroll
        && !relative_surfaces_contained(
            kernel,
            holder,
            space,
            port,
            port_attach,
            &surfaces,
            tol,
            cache,
        )
    {
        return None;
    }

    Some(PortResult {
        strips: out,
        surfaces,
    })
}

/// Whether `rel` surfaces (which move relative to `port`) could ever create or complete a
/// full-width covered horizontal slice on `port` when combined with any slice of `fixed` surfaces
/// that does not already span `port`'s width. Narrow overlays such as FABs fail this check and
/// cannot make `port`'s pinned depth unavailable.
fn can_affect_full_width(
    rel: &[&SurfaceRect],
    fixed: &[&SurfaceRect],
    port: &PortGeom,
    tol: f32,
    scrolls_x: bool,
) -> bool {
    if rel.is_empty() {
        return false;
    }
    let port_left = port.laid_out[0];
    let port_right = port.laid_out[2];
    let need_width = (port_right - port_left - 2.0 * tol).max(0.0);
    let rel_width_sum: f32 = rel.iter().map(|s| (s.rect[2] - s.rect[0]).max(0.0)).sum();
    let test_combo = |base: &[&SurfaceRect]| -> bool {
        let mut base_iv: Vec<(f32, f32)> = base.iter().map(|s| (s.rect[0], s.rect[2])).collect();
        if covers_span(&mut base_iv, port_left, port_right, tol) {
            return false;
        }
        if scrolls_x {
            let base_sum: f32 = base.iter().map(|s| (s.rect[2] - s.rect[0]).max(0.0)).sum();
            return if need_width > 0.0 {
                let seams = (base.len() + rel.len()).saturating_sub(1) as f32 * tol;
                base_sum + rel_width_sum + seams >= need_width
            } else {
                rel_width_sum > 0.0
            };
        }
        for s in rel {
            base_iv.push((s.rect[0], s.rect[2]));
        }
        covers_span(&mut base_iv, port_left, port_right, tol)
    };
    if test_combo(&[]) {
        return true;
    }
    if fixed.is_empty() {
        return false;
    }
    let mut ys = Vec::with_capacity(fixed.len() * 2);
    for s in fixed {
        ys.push(s.rect[1]);
        ys.push(s.rect[3]);
    }
    ys.sort_by(|a, b| a.total_cmp(b));
    ys.dedup_by(|a, b| (*a - *b).abs() <= 1e-4);
    let mut active = Vec::new();
    for pair in ys.windows(2) {
        if pair[1] - pair[0] <= 1e-4 {
            continue;
        }
        let y_mid = 0.5 * (pair[0] + pair[1]);
        active.clear();
        for &s in fixed {
            if s.rect[1] <= y_mid && s.rect[3] >= y_mid {
                active.push(s);
            }
        }
        if !active.is_empty() && test_combo(&active) {
            return true;
        }
    }
    false
}

/// Whether `mov` surfaces (moving with an enclosing scroller `enc`) contain any horizontal slice
/// above `port`'s reached top and below `max_anchor` that is not already covered by `port`'s own
/// `mov` visible-only strips yet spans `port`'s full width (so `enc`'s outer strip could bridge
/// onto it as `enc` scrolls).
fn has_stackable_moving_surface(mov: &[&SurfaceRect], port: &PortGeom, tol: f32) -> bool {
    if mov.is_empty() {
        return false;
    }
    let mov_vis: Vec<&SurfaceRect> = mov
        .iter()
        .copied()
        .filter(|s| s.kind == PaintKind::Visible)
        .collect();
    let mov_strips: Vec<Strip> = port
        .anchors
        .iter()
        .filter_map(|&anchor_y| {
            strip_for_edge(
                &mov_vis,
                port.laid_out[0],
                port.laid_out[2],
                port.reached_top,
                anchor_y.min(port.native_bottom),
                tol,
            )
        })
        .collect();
    let max_anchor = port
        .anchors
        .iter()
        .map(|&a| a.min(port.native_bottom))
        .fold(f32::NEG_INFINITY, f32::max);
    let port_left = port.laid_out[0];
    let port_right = port.laid_out[2];
    let mut ys = Vec::with_capacity(mov.len() * 2);
    for s in mov {
        if s.rect[3] <= port.reached_top || s.rect[1] >= max_anchor {
            continue;
        }
        ys.push(s.rect[1].clamp(port.reached_top, max_anchor));
        ys.push(s.rect[3].clamp(port.reached_top, max_anchor));
    }
    ys.sort_by(|a, b| a.total_cmp(b));
    ys.dedup_by(|a, b| (*a - *b).abs() <= 1e-4);
    let mut intervals = Vec::new();
    for pair in ys.windows(2) {
        if pair[1] - pair[0] <= 1e-4 {
            continue;
        }
        let y_mid = 0.5 * (pair[0] + pair[1]);
        if mov_strips
            .iter()
            .any(|st| st.top <= y_mid + 1e-3 && st.bottom >= y_mid - 1e-3)
        {
            continue;
        }
        intervals.clear();
        for s in mov {
            if s.rect[1] <= y_mid && s.rect[3] >= y_mid {
                intervals.push((s.rect[0], s.rect[2]));
            }
        }
        if covers_span(&mut intervals, port_left, port_right, tol) {
            return true;
        }
    }
    false
}

/// Whether every feasible surface whose attachment differs from `port_attach` is wholly contained
/// in a strip of an enclosing kernel port against which it stays fixed, and no inner moving
/// surface can stack onto that enclosing strip as the enclosing port scrolls.
#[allow(clippy::too_many_arguments)]
fn relative_surfaces_contained(
    kernel: &Kernel,
    holder: Holder,
    space: &Space,
    port: &PortGeom,
    port_attach: &ScrollAttachment,
    surfaces: &[SurfaceRect],
    tol: f32,
    cache: &mut PinnedCache,
) -> bool {
    let arena = &kernel.arena;
    // Outside every owner, a fixed-to-viewport overlay moves relative to a scrolling document
    // whose host viewport strip the kernel cannot observe.
    if holder == Holder::Session && !port_attach.fixed_to_viewport && document_scrolls(kernel) {
        let rel_doc: Vec<&SurfaceRect> = surfaces
            .iter()
            .filter(|s| s.attachment.fixed_to_viewport)
            .collect();
        let non_doc: Vec<&SurfaceRect> = surfaces
            .iter()
            .filter(|s| !s.attachment.fixed_to_viewport)
            .collect();
        if can_affect_full_width(&rel_doc, &non_doc, port, tol, document_scrolls_x(kernel)) {
            return false;
        }
    }

    for &enc in &port_attach.scrollers {
        if !scroller_can_scroll(kernel, enc) {
            continue;
        }
        let rel_enc: Vec<&SurfaceRect> = surfaces
            .iter()
            .filter(|s| s.attachment.fixed_against(enc))
            .collect();
        if rel_enc.is_empty() {
            continue;
        }
        let mov_enc: Vec<&SurfaceRect> = surfaces
            .iter()
            .filter(|s| !s.attachment.fixed_against(enc))
            .collect();
        let scrolls_x = scroller_scrolls_x(kernel, enc);
        if !can_affect_full_width(&rel_enc, &mov_enc, port, tol, scrolls_x) {
            continue;
        }
        if !area::scroll_axes(arena, enc).1 {
            return false;
        }
        let Some(enc_terms) = kernel.scroll_terms_without_pinned(enc, space) else {
            return false;
        };
        let enc_geom = port_geometry(arena, enc, space, &enc_terms);
        let enc_attach = scroll_attachment(arena, enc, space.root);
        let Some(enc_result) =
            compute_port_strips_cached(kernel, enc, holder, space, &enc_geom, &enc_attach, cache)
        else {
            return false;
        };
        let enc_chain = cb_chain(arena, enc, space.root);
        let enc_port_rect = enc_geom.reached_port_rect();
        for s in &rel_enc {
            let shared_with_enc: Vec<u32> = s
                .attachment
                .scrollers
                .iter()
                .copied()
                .filter(|sc| enc_attach.scrollers.contains(sc))
                .collect();
            let Some(rect_in_enc) = surface_rect_in_port(
                kernel,
                s.slot,
                &enc_chain,
                &shared_with_enc,
                Some(enc_port_rect),
                space,
                s.paint_inset,
            ) else {
                return false;
            };
            let Some(clipped) = intersect(rect_in_enc, enc_port_rect) else {
                // Outside `enc`'s reached scrollport: cannot cover any descendant inside `enc`.
                continue;
            };
            let covered = enc_result.strips.iter().any(|es| {
                es.top <= clipped[1] + tol && es.cleared_bottom(&enc_geom, tol) >= clipped[3] - tol
            });
            if !covered {
                return false;
            }
        }
        if has_stackable_moving_surface(&mov_enc, port, tol) {
            return false;
        }
    }
    true
}

fn enclosing_can_scroll(
    kernel: &Kernel,
    holder: Holder,
    ov: &ScrollAttachment,
    port: &ScrollAttachment,
) -> bool {
    if holder == Holder::Session
        && ov.fixed_to_viewport
        && !port.fixed_to_viewport
        && document_scrolls(kernel)
    {
        return true;
    }
    port.scrollers
        .iter()
        .any(|&enc| ov.fixed_against(enc) && scroller_can_scroll(kernel, enc))
}

fn enclosing_can_scroll_x(
    kernel: &Kernel,
    holder: Holder,
    ov: &ScrollAttachment,
    port: &ScrollAttachment,
) -> bool {
    if holder == Holder::Session
        && ov.fixed_to_viewport
        && !port.fixed_to_viewport
        && document_scrolls_x(kernel)
    {
        return true;
    }
    port.scrollers
        .iter()
        .any(|&enc| ov.fixed_against(enc) && scroller_scrolls_x(kernel, enc))
}

fn scroller_can_scroll(kernel: &Kernel, scroller: u32) -> bool {
    let range = kernel.scroll_ranges(scroller);
    range.iter().any(|&r| r > 0.5)
}

fn scroller_scrolls_x(kernel: &Kernel, scroller: u32) -> bool {
    let range = kernel.scroll_ranges(scroller);
    range[1] > 0.5 || range[3] > 0.5
}

fn document_scrolls(kernel: &Kernel) -> bool {
    let arena = &kernel.arena;
    let Some(&root) = arena.roots().first() else {
        return false;
    };
    if crate::scroll_extent::scrolls(arena, root) {
        return false;
    }
    kernel.scroll_max(root, false) > 0.5 || kernel.scroll_max(root, true) > 0.5
}

fn document_scrolls_x(kernel: &Kernel) -> bool {
    let arena = &kernel.arena;
    let Some(&root) = arena.roots().first() else {
        return false;
    };
    if crate::scroll_extent::scrolls(arena, root) {
        return false;
    }
    kernel.scroll_max(root, true) > 0.5
}

/// Whether `slot` or any DOM ancestor inside `root` is hidden, has `opacity: 0`, or is a D12 bar.
fn excluded_by_ancestor(arena: &NodeArena, slot: u32, root: Option<u32>) -> bool {
    let check_bars = !arena.observations.bars.styled.is_empty();
    let mut cur = Some(slot);
    while let Some(a) = cur {
        if arena.flags(a).has(NodeFlags::HIDDEN) {
            return true;
        }
        if check_bars && super::bar::edge(arena, a).is_some() {
            return true;
        }
        let s = arena.effective_style(a);
        if s.display == Display::None || s.opacity <= 0.0 {
            return true;
        }
        drop(s);
        if root == Some(a) || arena.blocks.holds(a) || arena.is_root(a) {
            break;
        }
        cur = arena.parent(a);
    }
    false
}

/// Whether `ov` qualifies as a pinned overlay for `port_slot` (D14, "Qualification").
fn qualifies_overlay(
    arena: &NodeArena,
    ov: u32,
    port_slot: u32,
    holder: Holder,
    space: &Space,
    port_attach: &ScrollAttachment,
    cache: &mut PinnedCache,
) -> bool {
    if ov == port_slot || excluded_by_ancestor(arena, ov, space.root) {
        return false;
    }
    if area::holder(arena, ov) != holder {
        return false;
    }
    let pos = crate::style::top_layer::layout_position(arena, ov);
    if !matches!(pos, PositionType::Absolute | PositionType::Fixed) {
        return false;
    }
    let eff = arena.effective_style(ov);
    let s = &*eff;
    let env = super::owner::env_for(arena, ov, s);
    let bottom_set = s.bottom.resolve(&env) != Dimension::Auto;
    let top_auto = s.top.resolve(&env) == Dimension::Auto;
    drop(eff);
    if !bottom_set || !top_auto {
        return false;
    }
    let ov_attach = scroll_attachment(arena, ov, space.root);
    if !ov_attach.qualifies_for(port_slot, port_attach) {
        return false;
    }
    paints_above(arena, ov, port_slot, cache)
}

/// Walk `ov`'s rendering subtree and append every visible or host-dependent surface that shares
/// `ov`'s scroll attachment, stays in `holder`, and paints above `port_slot`.
#[allow(clippy::too_many_arguments)]
fn collect_overlay_surfaces(
    kernel: &Kernel,
    slot: u32,
    port_slot: u32,
    port_chain: &[u32],
    corner_bounds: Option<Rect>,
    holder: Holder,
    space: &Space,
    ov_attach: &ScrollAttachment,
    cache: &mut PinnedCache,
    seen_slots: &mut IdSet<u32>,
    out: &mut Vec<SurfaceRect>,
) {
    let arena = &kernel.arena;
    if arena.is_inline_run(slot)
        || arena.flags(slot).has(NodeFlags::HIDDEN)
        || super::bar::edge(arena, slot).is_some()
    {
        return;
    }
    let eff = arena.effective_style(slot);
    if eff.display == Display::None || eff.opacity <= 0.0 {
        return;
    }
    drop(eff);
    if area::holder(arena, slot) != holder {
        return;
    }
    // A `position: sticky` descendant inside an overlay sticks against an enclosing scrollable
    // port instead of moving 1:1 with `ov`, so neither it nor its subtree shares `ov_attach`.
    if crate::style::top_layer::layout_position(arena, slot) == PositionType::Sticky
        && (ov_attach
            .scrollers
            .iter()
            .any(|&s| scroller_can_scroll(kernel, s))
            || (holder == Holder::Session
                && !ov_attach.fixed_to_viewport
                && document_scrolls(kernel)))
    {
        return;
    }
    let attach = scroll_attachment(arena, slot, space.root);
    if attach == *ov_attach
        && seen_slots.insert(slot)
        && paints_above(arena, slot, port_slot, cache)
    {
        let paint = own_paint(arena, slot, space);
        if let Some(paint_inset) = paint.visible {
            if let Some(rect) = surface_rect_in_port(
                kernel,
                slot,
                port_chain,
                &ov_attach.scrollers,
                corner_bounds,
                space,
                paint_inset,
            ) {
                out.push(SurfaceRect {
                    slot,
                    paint_inset,
                    rect,
                    kind: PaintKind::Visible,
                    attachment: attach.clone(),
                });
            }
        }
        if let Some(paint_inset) = paint.host_dependent {
            if let Some(rect) = surface_rect_in_port(
                kernel,
                slot,
                port_chain,
                &ov_attach.scrollers,
                corner_bounds,
                space,
                paint_inset,
            ) {
                out.push(SurfaceRect {
                    slot,
                    paint_inset,
                    rect,
                    kind: PaintKind::HostDependent,
                    attachment: attach,
                });
            }
        }
    }
    for &child in arena.children(slot) {
        collect_overlay_surfaces(
            kernel,
            child,
            port_slot,
            port_chain,
            corner_bounds,
            holder,
            space,
            ov_attach,
            cache,
            seen_slots,
            out,
        );
    }
}

/// Scroll containers inside `root` whose content scroll offset translates `slot`.
fn scroll_attachment(arena: &NodeArena, slot: u32, root: Option<u32>) -> ScrollAttachment {
    let mut scrollers = Vec::new();
    let mut fixed_to_viewport = false;
    let mut cur = slot;
    loop {
        if root == Some(cur) || arena.is_root(cur) {
            break;
        }
        let pos = crate::style::top_layer::layout_position(arena, cur);
        match pos {
            PositionType::Fixed => {
                let mut anc = arena.parent(cur);
                let mut via = cur;
                let mut found = None;
                while let Some(a) = anc {
                    if crate::style::fixed::establishes_cb(arena, a) {
                        // A fixed box inside a fixed-CB scroller mounts in that scroller's
                        // content on every Exact host and scrolls with it.
                        if area::takes_from(arena, a, via) {
                            scrollers.push(a);
                        }
                        found = Some(a);
                        break;
                    }
                    if root == Some(a) || arena.blocks.holds(a) {
                        found = Some(a);
                        break;
                    }
                    via = a;
                    anc = arena.parent(a);
                }
                match found {
                    Some(a) => cur = a,
                    None => {
                        fixed_to_viewport = true;
                        break;
                    }
                }
            }
            PositionType::Absolute => {
                let mut anc = arena.parent(cur);
                let mut via = cur;
                let mut found = None;
                while let Some(a) = anc {
                    if area::takes_from(arena, a, via) {
                        scrollers.push(a);
                    }
                    if crate::style::top_layer::layout_position(arena, a) != PositionType::Static
                        || crate::style::fixed::establishes_cb(arena, a)
                        || root == Some(a)
                        || arena.blocks.holds(a)
                        || arena.is_root(a)
                    {
                        found = Some(a);
                        break;
                    }
                    via = a;
                    anc = arena.parent(a);
                }
                match found {
                    Some(a) => cur = a,
                    None => break,
                }
            }
            _ => {
                let Some(p) = arena.parent(cur) else { break };
                if area::takes_from(arena, p, cur) {
                    scrollers.push(p);
                }
                cur = p;
            }
        }
    }
    scrollers.reverse();
    ScrollAttachment {
        fixed_to_viewport,
        scrollers,
    }
}

/// Whether `a` paints above `b` in LLP 1083.000's paint order, compared where their paths part.
fn paints_above(arena: &NodeArena, a: u32, b: u32, cache: &mut PinnedCache) -> bool {
    if a == b {
        return false;
    }
    let pa = ancestors_from_root(arena, a);
    let pb = ancestors_from_root(arena, b);
    let mut i = 0;
    while i < pa.len() && i < pb.len() && pa[i] == pb[i] {
        i += 1;
    }
    // `a` is an ancestor of `b`: a parent's own surface paints behind its descendants.
    if i == pa.len() {
        return false;
    }
    // `b` is an ancestor of `a`: `a` paints above `b`'s content unless its branch under `b` has
    // negative z-index (which paints behind `b`'s in-flow content).
    if i == pb.len() {
        return crate::paint_order::child_rank_non_negative(arena, b, pa[i]);
    }
    // Diverged at top-level roots.
    if i == 0 {
        let roots = arena.roots();
        let ia = roots.iter().position(|&r| r == pa[0]);
        let ib = roots.iter().position(|&r| r == pb[0]);
        return ia > ib;
    }
    let lca = pa[i - 1];
    let (ca, cb) = (pa[i], pb[i]);
    let children = arena.children(lca);
    let (Some(ia), Some(ib)) = (
        children.iter().position(|&c| c == ca),
        children.iter().position(|&c| c == cb),
    ) else {
        return false;
    };
    crate::paint_order::sibling_paints_above(
        arena,
        lca,
        ca,
        ia,
        cb,
        ib,
        &mut cache.ranks,
        &mut cache.potentials,
    )
}

fn ancestors_from_root(arena: &NodeArena, slot: u32) -> Vec<u32> {
    let mut path = Vec::new();
    let mut cur = Some(slot);
    while let Some(s) = cur {
        path.push(s);
        cur = arena.parent(s);
    }
    path.reverse();
    path
}

/// Tallest strip of positive height ending at `edge_y` whose every horizontal slice is covered
/// across `[port_left, port_right]` within D9's `tol` at the side edges and internal seams (or
/// covers the midpoint when narrower than `2 * tol`) by the union of `surfaces`.
fn strip_for_edge(
    surfaces: &[&SurfaceRect],
    port_left: f32,
    port_right: f32,
    port_top: f32,
    edge_y: f32,
    tol: f32,
) -> Option<Strip> {
    if port_right <= port_left || edge_y <= port_top {
        return None;
    }
    let mut ys = Vec::with_capacity(surfaces.len() * 2 + 1);
    ys.push(edge_y);
    for s in surfaces {
        if s.rect[3] <= port_top || s.rect[1] >= edge_y {
            continue;
        }
        if s.rect[2] <= port_left || s.rect[0] >= port_right {
            continue;
        }
        ys.push(s.rect[1].clamp(port_top, edge_y));
        ys.push(s.rect[3].clamp(port_top, edge_y));
    }
    ys.sort_by(|a, b| a.total_cmp(b));
    ys.dedup_by(|a, b| (*a - *b).abs() <= 1e-4);

    let mut strip_top = edge_y;
    let mut pending_gap = 0.0f32;
    let mut intervals: Vec<(f32, f32)> = Vec::new();
    for pair in ys.windows(2).rev() {
        let (y_lo, y_hi) = (pair[0], pair[1]);
        let dy = y_hi - y_lo;
        if dy <= 1e-4 {
            continue;
        }
        let y_mid = 0.5 * (y_lo + y_hi);
        intervals.clear();
        for s in surfaces {
            if s.rect[1] <= y_mid
                && s.rect[3] >= y_mid
                && s.rect[2] > port_left
                && s.rect[0] < port_right
            {
                intervals.push((s.rect[0], s.rect[2]));
            }
        }
        if !covers_span(&mut intervals, port_left, port_right, tol) {
            pending_gap += dy;
            if pending_gap > tol + 1e-4 {
                break;
            }
            continue;
        }
        pending_gap = 0.0;
        strip_top = y_lo;
    }
    (strip_top < edge_y - 1e-4).then_some(Strip {
        top: strip_top,
        bottom: edge_y,
    })
}

fn covers_span(intervals: &mut [(f32, f32)], port_left: f32, port_right: f32, tol: f32) -> bool {
    if intervals.is_empty() {
        return false;
    }
    if port_right - port_left <= 2.0 * tol {
        let mid = 0.5 * (port_left + port_right);
        return intervals.iter().any(|&(x0, x1)| x0 <= mid && x1 >= mid);
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut covered_to = port_left;
    for &(x0, x1) in intervals.iter() {
        if x1 <= covered_to {
            continue;
        }
        if x0 > covered_to + tol {
            return false;
        }
        covered_to = covered_to.max(x1);
        if covered_to >= port_right - tol {
            return true;
        }
    }
    covered_to >= port_right - tol
}
