//! How far a scroll container scrolls, from its last layout: the range a scroll timeline runs over
//! (`timeline/place.rs`), and where the band a scroller passes lies against its content (LLP 1123
//! D9, `kernel/area.rs`).
use crate::arena::NodeArena;
use crate::generated::Overflow;
use crate::id::NodeFlags;
use crate::style::{fixed::establishes_cb, top_layer::layout_position};
use crate::{NodeType, PositionType, StyleId};

/// How far `scroller`'s scrollable overflow reaches past its scrollport on each physical edge, top
/// right bottom left, as laid out with its scroll offsets at zero, on each axis its host presents
/// as scrolling (`area::scroll_axes`): its scroll range, past the end edge or, on an axis whose
/// content the layout flowed from its end (`NodeArena::content_reversed`), past the start edge.
/// An axis that only clips shows its content at the port's extent, so nothing lies past it there.
pub(crate) fn scroll_ranges(arena: &NodeArena, scroller: u32) -> [f32; 4] {
    scroll_ranges_with(arena, scroller, |x| scroll_max(arena, scroller, x))
}

fn scroll_ranges_with(arena: &NodeArena, scroller: u32, max: impl Fn(bool) -> f64) -> [f32; 4] {
    let [x_reversed, y_reversed] = arena.content_reversed(scroller);
    let (x_scrolls, y_scrolls) = crate::kernel::area::scroll_axes(arena, scroller);
    let range = |scrolls: bool, x: bool| match scrolls {
        true => max(x).max(0.0) as f32,
        false => 0.0,
    };
    let (x, y) = (range(x_scrolls, true), range(y_scrolls, false));
    let on = |reversed: bool, range: f32| match reversed {
        true => [range, 0.0],
        false => [0.0, range],
    };
    let ([left, right], [top, bottom]) = (on(x_reversed, x), on(y_reversed, y));
    [top, right, bottom, left]
}

/// How far `scroller` scrolls on the axis: its scrollable overflow less its
/// scrollport; for a root the page scrolls, everything laid out below it
/// down to a box that clips or scrolls, less the viewport.
pub(crate) fn scroll_max(arena: &NodeArena, scroller: u32, x: bool) -> f64 {
    let frame = arena.frame(scroller);
    let axis = |w: f32, h: f32| if x { w } else { h };
    let (start, port) = scrollport(arena, scroller, x);
    let extent = if scrolls(arena, scroller) {
        // Taffy's block containers do not always count the end padding in
        // their scrollable overflow; CSS's `scrollWidth` does. Floor it with
        // each in-flow child's extent and that padding.
        let (w, h) = arena.content(scroller);
        let pad = arena.inset(scroller).map(|i| i.padding).unwrap_or_default();
        // Taffy's overflow already counts from the padding box's scroll origin, at the end of
        // an axis whose content it flowed from the end. Measure the children's border boxes
        // from that same edge.
        let reversed = arena.content_reversed(scroller)[usize::from(!x)];
        // A multi-column box's own edges are its columns' as the cutter placed them, which its
        // published content keeps only rightward and downward (LLP 1093 D10.8) and an extended
        // box's place moves; under `rtl` its children's frames give what lies leftward
        let multicol = arena
            .frag
            .multicol
            .get(&scroller)
            .and_then(|cut| cut.overflow);
        let mut extent = match multicol {
            Some(_) if x && reversed => port,
            Some(rect) => f64::from(axis(rect.right, rect.bottom)),
            None => f64::from(axis(w, h)),
        };
        let scroller_id = arena.local_id(scroller);
        for &child in arena.children(scroller) {
            if arena.blocks.holds(child) || arena.flags(child).has(NodeFlags::HIDDEN) {
                continue;
            }
            let pos = crate::style::top_layer::layout_position(arena, child);
            // Viewport-fixed boxes (and fixed boxes whose CB is outside this scroller)
            // never add to a scroller's scrollable overflow (LLP 1083.001 D2).
            if pos == crate::PositionType::Fixed
                && crate::style::fixed::containing_block(arena, child)
                    != Some(crate::FixedContainingBlock::Ancestor(scroller_id))
            {
                continue;
            }
            let c = arena.frame(child);
            let end = if pos.is_out_of_flow() {
                0.0
            } else {
                match reversed {
                    true => axis(pad[0], pad[1]),
                    false => axis(pad[2], pad[3]),
                }
            };
            let far = if reversed {
                start + port - f64::from(axis(c.x, c.y))
            } else {
                f64::from(axis(c.x + c.width, c.y + c.height)) - start
            };
            // A box that ignores keeps its place, which the end padding follows, and overflows
            // that by what it takes, as a box that overflows its place does (LLP 1123 D4)
            let [dx, dy, dw, dh] =
                (arena.observations.taken(child)).map_or([0.0; 4], |t| t.frame());
            let past = f64::from(match reversed {
                true => -axis(dx, dy),
                false => axis(dx + dw, dy + dh),
            });
            extent = extent.max(far).max(far - past + f64::from(end));
        }
        descendant_reach(arena, scroller, x, Some((start, port, reversed)), extent)
    } else {
        let base = f64::from(axis(frame.width, frame.height));
        descendant_reach(arena, scroller, x, None, base)
    };
    extent - port
}

const ID: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn has_transform(node_type: NodeType, s: &crate::StyleProps) -> bool {
    let m = &s.mask;
    (!node_type.is_svg_element() && m.has(StyleId::Transform) && !s.transform.0.is_empty())
        || m.has(StyleId::Translate)
        || m.has(StyleId::TranslatePercent)
        || (m.has(StyleId::TranslateZ) && s.translate_z != 0.0)
        || m.has(StyleId::Rotate)
        || m.has(StyleId::Scale)
}

/// Parent's perspective `(d, origin_x, origin_y)` in its border-box coordinates
/// when `slot` is a direct child of `to_slot` and `to_slot` sets a positive
/// finite `perspective` (clamped to CSS Transforms 2 §4.1's 1 px used minimum).
fn parent_perspective(
    arena: &NodeArena,
    slot: u32,
    to_slot: Option<u32>,
) -> Option<(f64, f64, f64)> {
    let parent = to_slot?;
    if arena.parent(slot) != Some(parent) {
        return None;
    }
    let ps = arena.style(parent);
    if !ps.mask.has(StyleId::Perspective) || ps.perspective <= 0.0 || !ps.perspective.is_finite() {
        return None;
    }
    let pf = arena.frame(parent);
    let (ox, oy) = ps
        .rare
        .perspective_origin
        .point((0.0, 0.0, pf.width, pf.height));
    let (d, ox, oy) = (
        f64::from(ps.perspective).max(1.0),
        f64::from(ox),
        f64::from(oy),
    );
    (d > 0.0 && d.is_finite() && ox.is_finite() && oy.is_finite()).then_some((d, ox, oy))
}

/// Project rectangle `b = [x0, y0, x1, y1]` through `m` and `z`, shifted by
/// `(dx, dy)` into the containing block, applying parent `perspective` when
/// present. Each corner divides by `w = 1 - z / d` (leaving `(qx - pox, qy - poy)`
/// unscaled when `w` is zero), matching Chromium's `gfx::Transform::MapPoint`.
fn project_rect(
    b: [f64; 4],
    m: [f64; 6],
    z: [f64; 3],
    dx: f64,
    dy: f64,
    perspective: Option<(f64, f64, f64)>,
) -> Vec<(f64, f64)> {
    let [x0, y0, x1, y1] = b;
    let mut out = Vec::with_capacity(4);
    for (px, py) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
        let mut qx = m[0] * px + m[2] * py + m[4] + dx;
        let mut qy = m[1] * px + m[3] * py + m[5] + dy;
        if let Some((d, pox, poy)) = perspective {
            let qz = z[0] * px + z[1] * py + z[2];
            let w = 1.0 - qz / d;
            if !w.is_finite() {
                return Vec::new();
            }
            if w.abs() > 1e-12 {
                qx = pox + (qx - pox) / w;
                qy = poy + (qy - poy) / w;
            } else {
                qx -= pox;
                qy -= poy;
            }
        }
        if !qx.is_finite() || !qy.is_finite() {
            return Vec::new();
        }
        out.push((qx, qy));
    }
    out
}

/// Clip a convex polygon to `[lo, hi]` along `x` (`true` = x, `false` = y).
fn clip_axis(mut poly: Vec<(f64, f64)>, x: bool, lo: f64, hi: f64) -> Vec<(f64, f64)> {
    if hi <= lo {
        return Vec::new();
    }
    let c = |p: (f64, f64)| if x { p.0 } else { p.1 };
    for (s, b) in [(1.0, lo), (-1.0, hi)] {
        let Some(&mut mut p) = poly.last_mut() else {
            break;
        };
        let (mut pi, mut out) = (s * c(p) >= s * b, Vec::with_capacity(poly.len() + 1));
        for &q in &poly {
            let qi = s * c(q) >= s * b;
            if pi != qi && c(q) != c(p) {
                let t = ((b - c(p)) / (c(q) - c(p))).clamp(0.0, 1.0);
                out.push(if x {
                    (b, p.1 + t * (q.1 - p.1))
                } else {
                    (p.0 + t * (q.0 - p.0), b)
                });
            }
            if qi {
                out.push(q);
            }
            (p, pi) = (q, qi);
        }
        poly = out;
    }
    poly
}

#[derive(Default)]
struct Anc {
    slot: u32,
    origin: (f32, f32),
    to_parent: [f64; 6],
    cb_parent: usize,
    clip: Option<(bool, f64, f64)>,
    cb: (bool, bool),
    clipped_both: bool,
    has_tf: bool,
}

fn project_poly(
    mut poly: Vec<(f64, f64)>,
    mut t: [f64; 6],
    mut at: usize,
    path: &[Anc],
) -> Vec<(f64, f64)> {
    let map = |m: [f64; 6], (px, py): (f64, f64)| {
        (m[0] * px + m[2] * py + m[4], m[1] * px + m[3] * py + m[5])
    };
    let finite = |s: &[(f64, f64)]| s.iter().all(|(a, b)| a.is_finite() && b.is_finite());
    loop {
        poly.iter_mut().for_each(|pt| *pt = map(t, *pt));
        if at == 0 || poly.is_empty() || !finite(&poly) {
            break;
        }
        if let Some((ax, lo, hi)) = path[at].clip {
            poly = clip_axis(poly, ax, lo, hi);
        }
        (t, at) = (path[at].to_parent, path[at].cb_parent);
    }
    if finite(&poly) {
        poly
    } else {
        Vec::new()
    }
}

/// Local content overflow box `[min_x, min_y, max_x, max_y]` in `slot`'s
/// border-box coordinates for nodes whose overflow is not carried by child
/// frames (`Text` paragraphs, childless leaves, and multi-column containers),
/// respecting `content_reversed` and any single-axis clip on `slot`.
fn own_content_rect(arena: &NodeArena, slot: u32, f: crate::Frame, cx: bool, cy: bool) -> [f64; 4] {
    let (w, h) = (f64::from(f.width), f64::from(f.height));
    if cx && cy {
        return [0.0, 0.0, w, h];
    }
    let multicol = arena.frag.multicol.get(&slot).and_then(|m| m.overflow);
    if multicol.is_none()
        && (arena.frag.fragments.contains_key(&slot)
            || (arena.node_type(slot) != NodeType::Text && !arena.children(slot).is_empty()))
    {
        return [0.0, 0.0, w, h];
    }
    let port = arena.scrollport(slot).unwrap_or(f);
    let (bl, bt) = (f64::from(port.x - f.x), f64::from(port.y - f.y));
    let (rx0, ry0, rx1, ry1) = if let Some(o) = multicol {
        (
            0.0_f64.min(bl + f64::from(o.left)),
            0.0_f64.min(bt + f64::from(o.top)),
            w.max(bl + f64::from(o.right)),
            h.max(bt + f64::from(o.bottom)),
        )
    } else {
        let (cw, ch) = arena.content(slot);
        let [rev_x, rev_y] = arena.content_reversed(slot);
        let (rx0, rx1) = if rev_x {
            (0.0_f64.min(bl + f64::from(port.width) - f64::from(cw)), w)
        } else {
            (0.0, w.max(bl + f64::from(cw)))
        };
        let (ry0, ry1) = if rev_y {
            (0.0_f64.min(bt + f64::from(port.height) - f64::from(ch)), h)
        } else {
            (0.0, h.max(bt + f64::from(ch)))
        };
        (rx0, ry0, rx1, ry1)
    };
    let (x0, x1) = if cx { (0.0, w) } else { (rx0, rx1) };
    let (y0, y1) = if cy { (0.0, h) } else { (ry0, ry1) };
    [x0, y0, x1, y1]
}

/// Scrollable reach of descendants inside `scroller` along `x`, following each
/// box's containing-block chain so `fixed`/`absolute` boxes escape clips above
/// their containing block and single-axis clips apply in local space before
/// ancestor transforms (CSS Overflow 3 §2.2, §3.1; CSS Transforms 1 §2).
fn descendant_reach(
    arena: &NodeArena,
    scroller: u32,
    x: bool,
    scrolling: Option<(f64, f64, bool)>,
    mut extent: f64,
) -> f64 {
    let frame = arena.frame(scroller);
    let (origin, port, reversed) =
        scrolling.unwrap_or((f64::from(if x { frame.x } else { frame.y }), 0.0, false));
    let sign = if reversed { -1.0 } else { 1.0 };
    let from = if reversed { origin + port } else { -origin };
    let mut reach = |poly: Vec<(f64, f64)>| {
        let bounds = poly
            .iter()
            .fold(EMPTY, |r, &(qx, qy)| union(r, [qx, qy, qx, qy]));
        if bounds[2] <= bounds[0] || bounds[3] <= bounds[1] {
            return;
        }
        for (qx, qy) in poly {
            extent = extent.max(from + sign * if x { qx } else { qy });
        }
    };
    let fcb = establishes_cb(arena, scroller) || arena.blocks.holds(scroller);
    let acb =
        fcb || layout_position(arena, scroller) != PositionType::Static || arena.is_root(scroller);
    let mut path = vec![Anc {
        slot: scroller,
        to_parent: ID,
        cb: (fcb, acb),
        ..Default::default()
    }];
    let mut stack: Vec<Option<u32>> = arena.children(scroller).iter().map(|&c| Some(c)).collect();
    while let Some(step) = stack.pop() {
        let Some(slot) = step else {
            path.pop();
            continue;
        };
        if elsewhere(arena, slot) {
            continue;
        }
        let pos = layout_position(arena, slot);
        let Some(cb_idx) = containing_part(&path, pos, |a| a.cb) else {
            continue;
        };
        let p = &path[cb_idx];
        let (f, style) = (arena.frame(slot), arena.style(slot));
        let own_tf = has_transform(arena.node_type(slot), style);
        let has_tf = own_tf || p.has_tf;
        let (dx, dy) = (f64::from(f.x - p.origin.0), f64::from(f.y - p.origin.1));
        let offset = [1.0, 0.0, 0.0, 1.0, dx, dy];
        let (to_parent, z_row, singular) = if !p.clipped_both && own_tf {
            let bt = arena.projected_box_transform(slot, style, f.width, f.height);
            let [a, b, c, d, tx, ty] = bt.matrix;
            ([a, b, c, d, tx + dx, ty + dy], bt.z, bt.singular)
        } else {
            (offset, [0.0; 3], false)
        };
        let persp = if !p.clipped_both {
            parent_perspective(arena, slot, Some(p.slot)).map(|(d, ox, oy)| {
                let pf = arena.frame(p.slot);
                (
                    d,
                    ox + f64::from(pf.x - p.origin.0),
                    oy + f64::from(pf.y - p.origin.1),
                )
            })
        } else {
            None
        };
        let (ox, oy) = crate::kernel::area::overflow(arena, slot);
        let (cx, cy) = (ox != Overflow::Visible, oy != Overflow::Visible);
        let [rx0, ry0, rx1, ry1] = own_content_rect(arena, slot, f, cx, cy);
        if !p.clipped_both && (scrolling.is_some() || (rx1 > rx0 && ry1 > ry0)) {
            if scrolling.is_none() && singular {
                let (w, h) = (f64::from(f.width), f64::from(f.height));
                let border = vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)];
                reach(project_poly(border, offset, cb_idx, &path));
            }
            if !singular
                && (scrolling.is_none() || has_tf || persp.is_some() || cb_idx + 1 != path.len())
            {
                let poly = if let Some(persp) = persp {
                    project_rect(
                        [rx0, ry0, rx1, ry1],
                        to_parent,
                        z_row,
                        0.0,
                        0.0,
                        Some(persp),
                    )
                } else {
                    vec![(rx0, ry0), (rx1, ry0), (rx1, ry1), (rx0, ry1)]
                };
                let step_t = if persp.is_some() { ID } else { to_parent };
                reach(project_poly(poly, step_t, cb_idx, &path));
            }
        }
        // A singular transform establishes a fixed/absolute CB and draws nothing
        // (CSS Transforms 1 §6), so neither it nor its subtree adds visual overflow.
        if singular || arena.node_type(slot) == NodeType::Svg || arena.children(slot).is_empty() {
            continue;
        }
        let clipped_both = p.clipped_both || (cx && cy);
        let fixed_cb = establishes_cb(arena, slot);
        let abs_cb = fixed_cb || pos != PositionType::Static;
        let esc = |own: bool, sel: fn(&Anc) -> bool| {
            !own && path
                .iter()
                .rev()
                .find(|a| sel(a))
                .is_some_and(|a| !a.clipped_both)
        };
        if clipped_both && !esc(fixed_cb, |a| a.cb.0) && !esc(abs_cb, |a| a.cb.1) {
            continue;
        }
        let clip = (!clipped_both && (cx || cy)).then(|| {
            let [bl, bt, br, bb] = arena.inset(slot).map(|i| i.border).unwrap_or_else(|| {
                let [t, r, b, l] = style.border_widths_in(&arena.env_of(slot));
                [l, t, r, b]
            });
            let (lo, hi) = if cx {
                (bl, f.width - br)
            } else {
                (bt, f.height - bb)
            };
            (cx, f64::from(lo), f64::from(hi))
        });
        path.push(Anc {
            slot,
            origin: (f.x, f.y),
            to_parent,
            cb_parent: cb_idx,
            clip,
            cb: (fixed_cb, abs_cb),
            clipped_both,
            has_tf,
        });
        stack.push(None);
        stack.extend(arena.children(slot).iter().map(|&c| Some(c)));
    }
    debug_assert_eq!(path.len(), 1);
    extent
}

/// Whether `slot`'s box lies outside its parent's scrollable overflow: a host
/// block's, one layout hides, an SVG element (its `svg` box's scene), the
/// head, and the top layer.
fn elsewhere(arena: &NodeArena, slot: u32) -> bool {
    arena.blocks.holds(slot)
        || arena.flags(slot).has(NodeFlags::HIDDEN)
        || arena.node_type(slot).is_svg_element()
        || arena.node_type(slot).is_metadata()
        || arena.props(slot).str(crate::PropId::SemanticTag) == Some("dialog")
        || arena.props(slot).str(crate::PropId::Popover).is_some()
}

/// The innermost of `path` that contains a box positioned `pos`, by whether
/// each contains `fixed` and `absolute` boxes (`cb`); `None` for the viewport.
fn containing_part<T>(
    path: &[T],
    pos: PositionType,
    cb: impl Fn(&T) -> (bool, bool),
) -> Option<usize> {
    match pos {
        PositionType::Fixed => path.iter().rposition(|a| cb(a).0),
        PositionType::Absolute => path.iter().rposition(|a| cb(a).1),
        _ => Some(path.len() - 1),
    }
}

/// A box whose scrollable overflow `Kernel::transformed_overflow_bounds`
/// gathers from what it contains (`cb`: whether it contains `fixed` and
/// `absolute` boxes).
struct Part {
    slot: u32,
    /// The index in the path of the box it contributes to.
    into: usize,
    /// Its scrollable overflow so far, in its border-box coordinates.
    rect: [f64; 4],
    cb: (bool, bool),
}

impl crate::Kernel {
    /// How far `scroller` scrolls on `x` (`true` = x, `false` = y), using
    /// [`Self::transformed_overflow_bounds`] when a descendant carries a
    /// `scale`, `translate_z` or box `transform` list (and projecting a
    /// non-scrolling root's own transform) so scroll timelines, safe-area
    /// ranges and native scroll containers agree.
    pub(crate) fn scroll_max(&self, scroller: u32, x: bool) -> f64 {
        let arena = self.arena();
        let scrolls_here = scrolls(arena, scroller);
        if scrolls_here {
            if let Some([x0, y0, x1, y1]) =
                self.transformed_overflow_bounds(arena.key(scroller), true)
            {
                let frame = arena.frame(scroller);
                let axis = |w: f32, h: f32| if x { w } else { h };
                let (start, port) = scrollport(arena, scroller, x);
                let reversed = arena.content_reversed(scroller)[usize::from(!x)];
                let offset = start - f64::from(axis(frame.x, frame.y));
                let mut extent = if reversed {
                    offset + port - f64::from(axis(x0, y0))
                } else {
                    f64::from(axis(x1, y1)) - offset
                };
                let pad = arena.inset(scroller).map(|i| i.padding).unwrap_or_default();
                for &child in arena.children(scroller) {
                    let Some(taken) = arena.observations.taken(child) else {
                        continue;
                    };
                    if arena.blocks.holds(child)
                        || arena.flags(child).has(NodeFlags::HIDDEN)
                        || layout_position(arena, child).is_out_of_flow()
                    {
                        continue;
                    }
                    let c = arena.frame(child);
                    let end = if reversed {
                        axis(pad[0], pad[1])
                    } else {
                        axis(pad[2], pad[3])
                    };
                    let far = if reversed {
                        start + port - f64::from(axis(c.x, c.y))
                    } else {
                        f64::from(axis(c.x + c.width, c.y + c.height)) - start
                    };
                    let [dx, dy, dw, dh] = taken.frame();
                    let past = f64::from(if reversed {
                        -axis(dx, dy)
                    } else {
                        axis(dx + dw, dy + dh)
                    });
                    extent = extent.max(far).max(far - past + f64::from(end));
                }
                return extent - port;
            }
        } else if self.has_transformed_descendant(arena.key(scroller))
            || has_transform(arena.node_type(scroller), arena.style(scroller))
        {
            let (_, port) = scrollport(arena, scroller, x);
            let local = self.overflow_bounds(scroller, false);
            let mapped = contribution(arena, scroller, local, None);
            let bound = f64::from(f32::MAX) / 2.0;
            let edge = if x { mapped[2] } else { mapped[3] };
            let extent = if edge.is_finite() {
                edge.clamp(-bound, bound)
            } else {
                0.0
            };
            return extent - port;
        }
        scroll_max(arena, scroller, x)
    }

    /// Like [`scroll_ranges`], using [`Self::scroll_max`].
    pub(crate) fn scroll_ranges(&self, scroller: u32) -> [f32; 4] {
        scroll_ranges_with(self.arena(), scroller, |x| self.scroll_max(scroller, x))
    }

    /// Scrollable overflow bounds `[min_x, min_y, max_x, max_y]` in `key`'s
    /// border-box coordinates when a box below it has a `scale`, `translate_z`
    /// or box `transform` list: its scrollport and what layout computes, with those
    /// transforms. Each box's contribution (`contribution`) goes to its parent
    /// or, out of flow, the box that contains it; a leaf, a text and an `svg`
    /// keep layout's own overflow (fragmented boxes use their published
    /// fragment frame), and a multi-column box seeds from its held column
    /// rectangles while folding descendants at their fragment positions. A
    /// scroll container leaves out what lies wholly before its scroll origin
    /// and adds its in-flow bounds as its layout padded them (Taffy patch 101).
    pub fn transformed_overflow_bounds(
        &self,
        key: crate::NodeKey,
        scroll_container: bool,
    ) -> Option<[f32; 4]> {
        let top = self.arena().resolve(key)?;
        if !self.has_transformed_descendant(key)
            && (scroll_container
                || !has_transform(self.arena().node_type(top), self.arena().style(top)))
        {
            return None;
        }
        // A large but invertible list can carry an edge past `f32`. Half its
        // range keeps the span between any two edges finite as well, as a
        // reversed axis takes it.
        let bound = f64::from(f32::MAX) / 2.0;
        let rect = self
            .overflow_bounds(top, scroll_container)
            .map(|v| v.clamp(-bound, bound) as f32);
        debug_assert!(
            rect.iter().all(|v| v.is_finite()) && rect[0] <= rect[2] && rect[1] <= rect[3]
        );
        Some(rect)
    }

    /// Unclamped scrollable overflow bounds `[min_x, min_y, max_x, max_y]` in
    /// `top`'s border-box coordinates before `top`'s own transform.
    fn overflow_bounds(&self, top: u32, scroll_container: bool) -> [f64; 4] {
        let arena = self.arena();
        let frame = arena.frame(top);
        let port = arena.scrollport(top).unwrap_or(frame);
        let (px, py) = (f64::from(port.x - frame.x), f64::from(port.y - frame.y));
        let (pw, ph) = (f64::from(port.width), f64::from(port.height));
        let [rev_x, rev_y] = arena.content_reversed(top);
        let before = |lo: f64, hi: f64, start: f64, len: f64, reversed: bool| match reversed {
            true => lo >= start + len,
            false => hi <= start,
        };
        let laid = |slot: u32| self.laid_overflow(slot).map_or(EMPTY, |r| r.map(f64::from));
        let fcb = establishes_cb(arena, top) || arena.blocks.holds(top);
        let acb = fcb || layout_position(arena, top) != PositionType::Static || arena.is_root(top);
        let top_multicol = arena.frag.multicol.contains_key(&top);
        // The scrollable overflow area includes the scrollport (CSS Overflow 3 §2.2)
        let top_rect = if scroll_container {
            [px, py, px + pw, py + ph]
        } else {
            [0.0, 0.0, f64::from(frame.width), f64::from(frame.height)]
        };
        let initial = if top_multicol {
            union(
                top_rect,
                multicol_columns_rect(arena, top, scroll_container),
            )
        } else if matches!(arena.node_type(top), NodeType::Text | NodeType::Svg)
            || arena.children(top).is_empty()
        {
            union(top_rect, laid(top))
        } else {
            top_rect
        };
        let mut path = vec![Part {
            slot: top,
            into: 0,
            rect: initial,
            cb: (fcb, acb),
        }];
        let mut stack: Vec<Option<u32>> = arena.children(top).iter().map(|&c| Some(c)).collect();
        while let Some(step) = stack.pop() {
            let (slot, into, rect) = match step {
                None => {
                    let part = path.pop().expect("a part for each marker");
                    (part.slot, part.into, part.rect)
                }
                Some(slot) if !elsewhere(arena, slot) => {
                    let pos = layout_position(arena, slot);
                    let Some(into) = containing_part(&path, pos, |a| a.cb) else {
                        continue;
                    };
                    let fixed_cb = establishes_cb(arena, slot);
                    let abs_cb = fixed_cb || pos != PositionType::Static;
                    let (ox, oy) = crate::kernel::area::overflow(arena, slot);
                    // Its border box alone, when it clips and contains all below it
                    let closed =
                        fixed_cb && abs_cb && ox != Overflow::Visible && oy != Overflow::Visible;
                    let is_multicol = arena.frag.multicol.contains_key(&slot);
                    if closed
                        || matches!(arena.node_type(slot), NodeType::Text | NodeType::Svg)
                        || arena.children(slot).is_empty()
                    {
                        // Taffy's overflow for a multi-column or fragmented box holds its
                        // single-column flow thread: a multi-column text holds its columns
                        // instead, and a fragment adds only its published frame.
                        let r = if is_multicol {
                            multicol_columns_rect(arena, slot, false)
                        } else if arena.frag.fragments.contains_key(&slot) {
                            EMPTY
                        } else {
                            laid(slot)
                        };
                        (slot, into, r)
                    } else {
                        let seed = if is_multicol {
                            multicol_columns_rect(arena, slot, false)
                        } else {
                            EMPTY
                        };
                        path.push(Part {
                            slot,
                            into,
                            rect: seed,
                            cb: (fixed_cb, abs_cb),
                        });
                        stack.push(None);
                        stack.extend(arena.children(slot).iter().map(|&c| Some(c)));
                        continue;
                    }
                }
                Some(_) => continue,
            };
            let r = contribution(arena, slot, rect, Some(path[into].slot));
            if into == 0
                && scroll_container
                && (before(r[0], r[2], px, pw, rev_x) || before(r[1], r[3], py, ph, rev_y))
            {
                continue;
            }
            path[into].rect = union(path[into].rect, r);
        }
        debug_assert_eq!(path.len(), 1);
        let mut rect = path[0].rect;
        if scroll_container {
            // A multi-column container's `inflow_bounds` holds its single-column
            // flow thread; `multicol_columns_rect` already holds its columns and end padding.
            if !top_multicol {
                if let Some([l, t, r, b]) = self.inflow_bounds(top).map(|b| b.map(f64::from)) {
                    rect = union(rect, [l + px, t + py, r + px, b + py]);
                }
            }
            // What lies before the scroll origin is unreachable; on a reversed
            // axis, what lies past the scrollport's end.
            rect[0] = if rev_x { rect[0] } else { px };
            rect[1] = if rev_y { rect[1] } else { py };
            rect[2] = rect[2].min(if rev_x { px + pw } else { INF });
            rect[3] = rect[3].min(if rev_y { py + ph } else { INF });
        }
        rect
    }
}

/// Bounds of a multi-column container's held column boxes in its border-box
/// coordinates (`cut.rs`), plus its end padding on each axis when it is the
/// scroll container being measured.
fn multicol_columns_rect(arena: &NodeArena, slot: u32, end_padding: bool) -> [f64; 4] {
    let Some(m) = arena.frag.multicol.get(&slot) else {
        return EMPTY;
    };
    let mut rect = m
        .columns
        .columns
        .iter()
        .filter(|c| c.holds)
        .fold(EMPTY, |r, c| {
            union(
                r,
                [
                    f64::from(c.x),
                    f64::from(c.y),
                    f64::from(c.x + c.width),
                    f64::from(c.y + c.height),
                ],
            )
        });
    if end_padding && rect[0] <= rect[2] && rect[1] <= rect[3] {
        let [pl, pt, pr, pb] = arena.inset(slot).map(|i| i.padding).unwrap_or_default();
        let [rev_x, rev_y] = arena.content_reversed(slot);
        if rev_x {
            rect[0] -= f64::from(pl);
        } else {
            rect[2] += f64::from(pr);
        }
        if rev_y {
            rect[1] -= f64::from(pt);
        } else {
            rect[3] += f64::from(pb);
        }
    }
    rect
}

/// What `slot`, holding scrollable overflow `r` in its border-box coordinates,
/// adds to `to_slot` (or the viewport when `None`), as Taffy's
/// `compute_scrollable_overflow_contribution` takes it: its border box and, on
/// an axis whose overflow is visible and that does not scroll, what it holds;
/// mapped through its transform (and its direct parent's `perspective`, when
/// set) as one rectangle, as Chromium maps it (CSS Overflow 3 §2.2, CSS
/// Transforms 2 §3.1). `EMPTY` for an empty box or a singular transform (CSS
/// Transforms 1 §6).
fn contribution(arena: &NodeArena, slot: u32, r: [f64; 4], to_slot: Option<u32>) -> [f64; 4] {
    let (f, style) = (arena.frame(slot), arena.style(slot));
    let to = to_slot.map_or(crate::Frame::default(), |s| arena.frame(s));
    let (ox, oy) = crate::kernel::area::overflow(arena, slot);
    let scrolls = |o| !matches!(o, Overflow::Visible | Overflow::Clip);
    let grows = |o| !scrolls(ox) && !scrolls(oy) && o == Overflow::Visible;
    let mut b = [0.0, 0.0, f64::from(f.width), f64::from(f.height)];
    if grows(ox) {
        (b[0], b[2]) = (r[0].min(0.0), r[2].max(b[2]));
    }
    if grows(oy) {
        (b[1], b[3]) = (r[1].min(0.0), r[3].max(b[3]));
    }
    let t = has_transform(arena.node_type(slot), style)
        .then(|| arena.projected_box_transform(slot, style, f.width, f.height));
    if t.as_ref().is_some_and(|t| t.singular) {
        return EMPTY;
    }
    let (m, z) = t.map_or((ID, [0.0; 3]), |t| (t.matrix, t.z));
    let persp = parent_perspective(arena, slot, to_slot);
    let poly = project_rect(b, m, z, f64::from(f.x - to.x), f64::from(f.y - to.y), persp);
    let out = poly
        .into_iter()
        .fold(EMPTY, |acc, (qx, qy)| union(acc, [qx, qy, qx, qy]));
    if out[2] <= out[0] || out[3] <= out[1] {
        return EMPTY;
    }
    out
}

const INF: f64 = f64::INFINITY;
const EMPTY: [f64; 4] = [INF, INF, -INF, -INF];

fn union(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|i| {
        if i < 2 {
            a[i].min(b[i])
        } else {
            a[i].max(b[i])
        }
    })
}

/// The scrollport's start on the axis, in the layout's space at offset
/// zero, and its length: a box's padding box, or the viewport for a root
/// the page scrolls.
pub(crate) fn scrollport(arena: &NodeArena, scroller: u32, x: bool) -> (f64, f64) {
    let frame = arena.frame(scroller);
    if !scrolls(arena, scroller) {
        let env = arena.env();
        let (origin, length) = if x {
            (frame.x, env.viewport_width)
        } else {
            (frame.y, env.viewport_height)
        };
        return (origin as f64, length as f64);
    }
    let port = arena.scrollport(scroller).unwrap_or(frame);
    if x {
        (f64::from(port.x), f64::from(port.width))
    } else {
        (f64::from(port.y), f64::from(port.height))
    }
}

/// Whether `slot` is a scroll container: `overflow` other than `visible`
/// or `clip` on either axis, as `position: sticky` finds its scroller.
pub(crate) fn scrolls(arena: &NodeArena, slot: u32) -> bool {
    let s = arena.style(slot);
    !matches!(s.overflow_x, Overflow::Visible | Overflow::Clip)
        || !matches!(s.overflow_y, Overflow::Visible | Overflow::Clip)
        || (!s.mask.has(crate::StyleId::OverflowY) && arena.node_type(slot).scrolls_by_default())
}
