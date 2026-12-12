//! Target reachability scanline (`reach`, `passing`, `scrollGain`, `tapAreaOnly`)
//! matching `AgentCheckIOS.swift`'s `observeTargetReach` and `scripts/agent-check.mjs`.
use super::*;
use crate::presenter::addressed_tap::PaintHit;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Compute exact reachable tap rectangles for each enabled control, incorporating
/// Material's 48 dp touch-box expansion, `-exact-hit-slop`, sibling occlusion,
/// bars, keyboard, and scroll-gain clearance.
pub(super) fn observe_target_reach<D: DataSource>(
    p: &Presenter<D>,
    ctx: &CheckCtx,
    edges: &[Rect4],
    items: &mut Vec<JsonObj>,
) {
    let min_side = ctx.target_min as f32;
    let controls: Vec<(ViewId, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, it)| {
            if it.get("control").is_none()
                || it.get("disabled").and_then(Value::as_bool) == Some(true)
                || it.get("inline").and_then(Value::as_bool) == Some(true)
            {
                return None;
            }
            let id = it.get("id").and_then(Value::as_u64)? as ViewId;
            Some((id, i))
        })
        .collect();
    if controls.is_empty() {
        return;
    }

    let mut all_edges: Vec<Rect4> = edges.to_vec();
    for bar in &ctx.bars {
        all_edges.push(bar.rect);
    }
    if let Some(kb) = ctx.keyboard {
        all_edges.push((
            ctx.port.0,
            kb,
            ctx.port.2,
            (ctx.port.1 + ctx.port.3 - kb).max(0.0),
        ));
    }

    // Add expanded tap boxes of live controls so neighboring targets split strips accurately.
    let mut tap_boxes: HashMap<ViewId, Rect4> = HashMap::with_capacity(controls.len());
    for &(id, _) in &controls {
        if let Some(&idx) = ctx.box_index.get(&id) {
            let b = ctx.boxes[idx].rect;
            let tap = p.hit_slop_box(id, b);
            if let Some(clip) = ctx.boxes[idx].clip {
                if let Some(clipped) = intersect(tap, clip) {
                    tap_boxes.insert(id, clipped);
                    all_edges.push(clipped);
                    continue;
                }
            }
            tap_boxes.insert(id, tap);
            all_edges.push(tap);
        }
    }

    for (id, item_idx) in controls {
        let Some(&idx) = ctx.box_index.get(&id) else {
            continue;
        };
        let pbox = &ctx.boxes[idx];
        let b = pbox.rect;
        let candidate = tap_boxes.get(&id).copied().unwrap_or(b);
        let Some(r) = intersect(candidate, ctx.port) else {
            items[item_idx].insert("reach".into(), Value::Array(Vec::new()));
            continue;
        };
        let takes = |x: f32, y: f32| -> bool { point_reaches_control(p, ctx, id, x, y) };

        // Fast path: if the control's full unclipped port-intersected candidate fits
        // a `min_side × min_side` witness square completely taken by `id`, skip full scanline.
        let witness = if r.2 >= min_side * 2.0 && r.3 >= min_side * 2.0 {
            [
                (0.5, 0.5),
                (0.25, 0.25),
                (0.75, 0.25),
                (0.25, 0.75),
                (0.75, 0.75),
            ]
            .into_iter()
            .find_map(|(fx, fy)| {
                let sq = (
                    r.0 + fx * (r.2 - min_side),
                    r.1 + fy * (r.3 - min_side),
                    min_side,
                    min_side,
                );
                let mid = (sq.0 + sq.2 / 2.0, sq.1 + sq.3 / 2.0);
                if !takes(mid.0, mid.1) {
                    return None;
                }
                let strips = hit_strips(sq, &all_edges, &takes);
                (strips.len() == 1 && !rect_differs(strips[0], sq)).then_some(sq)
            })
        } else {
            None
        };
        let reach = match witness {
            Some(sq) => vec![sq],
            None => hit_strips(r, &all_edges, &takes),
        };

        // Scroll gain & passing check along ancestor scrollers.
        let (passing, dx, dy) = scroll_gain(p, ctx, id, b, &reach);
        if passing {
            items[item_idx].insert("passing".into(), Value::Bool(true));
        }
        if dx > 0.0 || dy > 0.0 {
            items[item_idx].insert("scrollGain".into(), json!([r2(dx), r2(dy)]));
        }
        let same_as_box = reach.len() == 1 && !rect_differs(reach[0], b);
        if !same_as_box {
            let rects: Vec<Value> = reach
                .iter()
                .map(|r| json!([r2(r.0), r2(r.1), r2(r.0 + r.2), r2(r.1 + r.3)]))
                .collect();
            items[item_idx].insert("reach".into(), Value::Array(rects));
        }
    }

    items.retain(|it| {
        if it.get("tapAreaOnly").is_none() {
            return true;
        }
        it.get("reach")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty())
    });
}

fn point_reaches_control<D: DataSource>(
    p: &Presenter<D>,
    ctx: &CheckCtx,
    id: ViewId,
    x: f32,
    y: f32,
) -> bool {
    if let Some(kb) = ctx.keyboard {
        if y >= kb {
            return false;
        }
    }
    if ctx.bars.iter().any(|bar| contains_point(bar.rect, x, y)) {
        return false;
    }
    let painted = p.painted_hit(&ctx.boxes, x, y, PaintHit::Published);
    let effective = p.touch_target(painted, x, y);
    let Some(hit) = effective else {
        return false;
    };
    let mut at = Some(hit);
    let kernel = p.host.kernel();
    while let Some(cid) = at {
        let Some(node) = kernel.node(cid) else {
            return false;
        };
        if node.props.bool(PropId::Disabled) == Some(true) {
            return false;
        }
        if p.takes_press(cid)
            || (node.node_type == NodeType::Control
                && node.props.str(PropId::Type) == Some("button"))
        {
            return cid == id;
        }
        at = node.parent;
    }
    false
}

fn hit_strips(r: Rect4, edges: &[Rect4], takes: &impl Fn(f32, f32) -> bool) -> Vec<Rect4> {
    if r.2 <= 0.0 || r.3 <= 0.0 {
        return Vec::new();
    }
    let nearby: Vec<Rect4> = edges
        .iter()
        .copied()
        .filter(|e| intersects(*e, r))
        .collect();
    let ys = axis_cuts(r.1, r.1 + r.3, nearby.iter().flat_map(|e| [e.1, e.1 + e.3]));
    let mut rects: Vec<Rect4> = Vec::new();
    let mut previous: BTreeMap<(i32, i32), usize> = BTreeMap::new();
    for pair in ys.windows(2) {
        let (top, bottom) = (pair[0], pair[1]);
        if bottom - top <= 1e-4 {
            continue;
        }
        let y = (top + bottom) / 2.0;
        let xs = axis_cuts(
            r.0,
            r.0 + r.2,
            nearby
                .iter()
                .filter(|e| e.1 < y && y < e.1 + e.3)
                .flat_map(|e| [e.0, e.0 + e.2]),
        );
        let mut row: BTreeMap<(i32, i32), usize> = BTreeMap::new();
        let mut start: Option<f32> = None;
        for i in 1..=xs.len() {
            let hit =
                i < xs.len() && xs[i] - xs[i - 1] > 1e-4 && takes((xs[i - 1] + xs[i]) / 2.0, y);
            if hit {
                if start.is_none() {
                    start = Some(xs[i - 1]);
                }
            } else if let Some(left) = start.take() {
                let end = xs[i - 1];
                let key = ((left * 100.0).round() as i32, (end * 100.0).round() as i32);
                if let Some(&idx) = previous.get(&key) {
                    rects[idx].3 = bottom - rects[idx].1;
                    row.insert(key, idx);
                } else {
                    row.insert(key, rects.len());
                    rects.push((left, top, end - left, bottom - top));
                }
            }
        }
        previous = row;
    }
    rects
}

fn axis_cuts(lo: f32, hi: f32, values: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut pts = vec![lo, hi];
    for v in values {
        if v > lo + 0.01 && v < hi - 0.01 {
            pts.push(v);
        }
    }
    pts.sort_by(|a, b| a.total_cmp(b));
    pts.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    pts
}

fn scroll_gain<D: DataSource>(
    p: &Presenter<D>,
    ctx: &CheckCtx,
    id: ViewId,
    b: Rect4,
    reach: &[Rect4],
) -> (bool, f32, f32) {
    let kernel = p.host.kernel();
    let mut dx = 0.0_f32;
    let mut dy = 0.0_f32;
    let mut cut = false;
    let mut whole = true;
    let mut revealable = Some(b);
    let mut stuck = p.is_own_pinned(id);
    let seen = (reach.len() == 1).then(|| reach[0]);

    let gain = |l: f32,
                r: f32,
                lo: f32,
                hi: f32,
                back: f32,
                end: f32,
                cut: &mut bool,
                whole: &mut bool,
                stuck: bool|
     -> f32 {
        let most = (r - l).min(hi - lo).min(r + back - lo).min(hi - (l - end));
        if !stuck && (l < lo - 0.01 || r > hi + 0.01) {
            *cut = true;
            *whole = *whole && most > r - l - 0.01;
        }
        (most - (r.min(hi) - l.max(lo)).max(0.0)).max(0.0)
    };

    let mut at = kernel.node(id).and_then(|n| n.parent);
    while let Some(aid) = at {
        let Some(node) = kernel.node(aid) else { break };
        let Some(rev) = revealable else { break };
        let (ox, oy) = effective_overflow(&node);
        let is_scroller = matches!(node.node_type, NodeType::ScrollView | NodeType::List)
            || is_scroll_overflow(ox)
            || is_scroll_overflow(oy);
        if let Some(&aidx) = ctx.box_index.get(&aid) {
            let clip = ctx.boxes[aidx].rect;
            if is_scroller {
                if let Some(bounds) = p.scroll_bounds_of(aid, &ctx.limits) {
                    let (sx, sy) = p.scroll_of(aid);
                    if is_scroll_overflow(bounds.axes.0) {
                        let more = gain(
                            rev.0,
                            rev.0 + rev.2,
                            clip.0,
                            clip.0 + clip.2,
                            (sx - bounds.min.0).max(0.0),
                            (bounds.max.0 - sx).max(0.0),
                            &mut cut,
                            &mut whole,
                            stuck,
                        );
                        if seen.is_some_and(|s| {
                            (s.0 - clip.0).abs() < 0.5
                                || (s.0 + s.2 - (clip.0 + clip.2)).abs() < 0.5
                        }) {
                            dx = dx.max(more);
                        }
                    }
                    if is_scroll_overflow(bounds.axes.1) {
                        let more = gain(
                            rev.1,
                            rev.1 + rev.3,
                            clip.1,
                            clip.1 + clip.3,
                            (sy - bounds.min.1).max(0.0),
                            (bounds.max.1 - sy).max(0.0),
                            &mut cut,
                            &mut whole,
                            stuck,
                        );
                        if seen.is_some_and(|s| {
                            (s.1 - clip.1).abs() < 0.5
                                || (s.1 + s.3 - (clip.1 + clip.3)).abs() < 0.5
                        }) {
                            dy = dy.max(more);
                        }
                    }
                }
            } else if clips_axis(ox) || clips_axis(oy) {
                revealable = intersect(rev, clip);
            }
        }
        stuck |= p.is_own_pinned(aid);
        at = node.parent;
    }
    (cut && whole && revealable.is_some(), dx, dy)
}
