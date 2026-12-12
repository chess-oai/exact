//! The scroll and view timelines the reader follows (LLP 1057.003 D5,
//! "Android reader lowering"), and the nodes that move between the reader and
//! the engine without their animations changing. A lowered consumer's tracks
//! take their local time from their scroller's offset in the reader (op 31's
//! mode 2), which maps it onto the animations as the engine does
//! (`motion/src/engine/timeline.rs`), so the consumer moves in the frame its
//! scroller does and a scroll records no row again. The engine still seeks
//! the consumer's plays at each offset Rust hears, without painting them.
//!
//! A consumer is lowered only where the tree shows that its scroller's rows
//! will be a group the reader moves and that nothing else moves the
//! consumer. Of the painter's rule for a group (`paint/rows.rs`,
//! `paint/lift.rs`), the tree settles this: the scroller scrolls down, is
//! not the page, is inside no other scroller, is not zoomable, holds no
//! sticky box and is unclaimed (LLP 1123 D14); rows are on; and the consumer
//! neither is the scroller nor holds it, since its layer would then hold the
//! rows. Neither the consumer nor any box between it and the scroller is
//! sticky or a scroller. A view timeline's subject is inside its scroller,
//! so a sticky subject, or a sticky box around one, is a sticky box that
//! scroller holds. The rest of the rule is settled as each paint is made (a
//! layer an ancestor opens, rows paused for a placement): a stream that does
//! not place the scroller's rows holds the consumer's plays where the engine
//! has them (mode 1), so the reader follows no scroller whose rows it does
//! not move.
//!
//! A box's `translate`, `scale` and 2D `rotate` lower onto the reader as
//! mode-2 tracks too: the painter captures enclosing reader-played layers on
//! each box (`paint/layer.rs`), and Rust samples them at the engine's held
//! scroll time for hits (`lower_hit.rs`) and geometry reads. Non-planar
//! rotations (`rotate` about another axis than z, or opposite z axes) and
//! turns or scales under an ancestor whose matrix is not a matching similarity
//! stay with the engine (`lower_playable.rs`). A scroll can leave an opacity
//! between 0 and 1 too, which the reader applies to each of the layer's draws:
//! an opacity stays with the engine unless the box draws one flat paint
//! (`Host::fades_whole`, as for a drag). So does a play whose value jumps, or
//! nearly (`Animation::jumps`), or whose numbers an `f32` does not keep
//! (`keeps_numbers`): op 31 carries its times and values as `f32`s, a whole
//! offset over a whole range can land exactly on a jump, and a rounding can
//! put the reader on its other side. Drag, inactive and missing timelines
//! leave their consumers to the engine.
//!
//! A node whose plays the reader could play but for its tree or its
//! timeline is sampled and kept (`Host::held`) until it can: each sync,
//! placement and claim change looks again ([`Host::relower`]), and so does
//! the end of a transition that kept one from a layer (`Host::awaited`).

use super::playable::{ancestors, awaited, awaited_transform};
use super::{wire_interval, Host, LOWER_OPACITY, LOWER_TRANSFORM};
use crate::paint::effective_overflow;
use exact_kernel::motion::node_key;
#[cfg(any(target_os = "android", test))]
use exact_kernel::ViewId;
use exact_kernel::{NodeRef, Overflow, PositionType};
use exact_motion::{NamedTimeline, Property};
use exact_runner::DataSource;

#[cfg(test)]
#[path = "lower_timeline_tests.rs"]
mod tests;

/// What a scroll-bound track follows, sent after its `fill`.
#[cfg(any(target_os = "android", test))]
#[derive(Debug, PartialEq)]
pub(crate) struct ScrollTrack {
    /// The scroller, as streams and statements name it.
    view: ViewId,
    /// Whether it reads the scroller's offset across (the reader's axis 1)
    /// rather than down (0).
    x: bool,
    /// The offsets, in points, where the animations start and end.
    range: [f64; 2],
    /// Where the stream these words go with places the scroller's rows on
    /// that axis, in points.
    offset: f32,
}

#[cfg(any(target_os = "android", test))]
impl ScrollTrack {
    /// `[view, axis, start, end, offset]`, the range's ends each an `f64`'s
    /// bits, low word first: an `f32` would make a range narrower than its
    /// step at a large offset one offset, a step where the engine has a slope.
    pub(super) fn words(&self, out: &mut Vec<u32>) {
        out.extend([self.view, u32::from(self.x)]);
        for end in self.range {
            let bits = end.to_bits();
            out.extend([bits as u32, (bits >> 32) as u32]);
        }
        out.push(self.offset.to_bits());
    }
}

impl<D: DataSource> Host<D> {
    /// After a sync, a placement, a claim change and the end of a transition
    /// that kept a node from a layer: each node the reader could play goes to
    /// it where it can play the node now, and to the engine where it cannot,
    /// with its play kept and its row recorded again (a kept row holds the
    /// layer, or the value, it was recorded with). `placed`: the nodes whose
    /// binding the placement changed, whose tracks change with it.
    pub(crate) fn relower(&mut self, placed: impl IntoIterator<Item = u64>) {
        if !self.lowering {
            return;
        }
        let mut changed: Vec<u64> = (placed.into_iter())
            .filter(|node| self.lowered.contains_key(node))
            .collect();
        let reclaim: Vec<(u64, u8)> = (self.lowered.iter())
            .filter(|(node, mask)| !self.lowerable(**node, **mask))
            .map(|(node, mask)| (*node, *mask))
            .collect();
        let lower: Vec<(u64, u8)> = (self.held.iter())
            .filter(|(node, mask)| self.lowerable(**node, **mask))
            .map(|(node, mask)| (*node, *mask))
            .collect();
        for &(node, mask) in &reclaim {
            self.engine.set_node_sampled(node, true);
            self.lowered.remove(&node);
            self.held.insert(node, mask);
        }
        for &(node, mask) in &lower {
            debug_assert_ne!(mask, 0, "a held node is one the reader could play");
            self.held.remove(&node);
            self.engine.set_node_sampled(node, false);
            self.lowered.insert(node, mask);
        }
        for &(node, _) in reclaim.iter().chain(&lower) {
            self.row_dirty.node(node_key(node));
            changed.push(node);
        }
        let kernel = self.runner.kernel();
        self.awaited.clear();
        for (node, mask) in &self.held {
            if let Some(n) = kernel.node_by_key(node_key(*node)) {
                self.awaited.extend(awaited(kernel, &self.engine, &n));
                if mask & LOWER_TRANSFORM != 0 {
                    self.awaited
                        .extend(awaited_transform(kernel, &self.engine, &n));
                }
            }
        }
        changed.sort_unstable();
        changed.dedup();
        for node in changed {
            self.lowered_epoch += 1;
            self.lowered_changed.insert(node, self.lowered_epoch);
        }
    }

    /// Whether the reader can play `mask` of `node`'s plays now.
    pub(super) fn lowerable(&self, node: u64, mask: u8) -> bool {
        self.still_playable(node) && self.timeline_lowerable(node, mask)
    }

    /// Whether the reader can follow `node`'s timeline, playing `mask` of
    /// it: the clock's (none bound), or a scroll or view timeline as the
    /// module says.
    pub(super) fn timeline_lowerable(&self, node: u64, mask: u8) -> bool {
        match self.engine.timeline_binding(node) {
            None => true,
            Some((NamedTimeline::Scroll { scroller, .. }, range)) => {
                (mask & LOWER_OPACITY == 0
                    || (self.runner.kernel().node_by_key(node_key(node)))
                        .is_some_and(|n| self.fades_whole(&n)))
                    && range[0].is_finite()
                    && range[1].is_finite()
                    && range[0] <= range[1]
                    && (self.engine.animation_plays(node).iter()).all(|p| {
                        !p.animation.jumps()
                            && keeps_numbers(&p.animation, |prop| self.engine.target(node, prop))
                    })
                    && self.groups_rows(node, scroller)
            }
            Some(_) => false,
        }
    }

    /// Whether, as far as the tree says, `scroller`'s rows are a group the
    /// reader moves and only it moves consumer `node` with it.
    fn groups_rows(&self, node: u64, scroller: u64) -> bool {
        let kernel = self.runner.kernel();
        let (Some(s), Some(consumer)) = (
            kernel.node_by_key(node_key(scroller)),
            kernel.node_by_key(node_key(node)),
        ) else {
            return false;
        };
        if self.rows_off
            || s.key == consumer.key
            || !scrolls(effective_overflow(&s).1)
            || crate::paint::zoom::range(&s).is_some()
            || self.safe_area.scroll_claim(s.key).is_some()
            || ancestors(kernel, &s).any(|a| a.key == consumer.key || scroller_node(&a))
            || crate::paint::rows::sticky_scrollers(kernel).contains(&s.id)
            || consumer.layout_position() == PositionType::Sticky
        {
            return false;
        }
        // Up to the scroller, or the root when the consumer is outside it.
        let mut between = ancestors(kernel, &consumer).take_while(|a| a.id != s.id);
        !between.any(|a| a.layout_position() == PositionType::Sticky || scroller_node(&a))
    }

    /// The scroller a lowered `node`'s plays follow; `None` on the clock.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn timeline_scroller(&self, node: u64) -> Option<ViewId> {
        self.followed(node).map(|(view, ..)| view)
    }

    /// What a lowered `node`'s plays follow in a stream that places `groups`
    /// (each scroller's rows and where the stream has them): `None` on the
    /// clock, or where the stream does not place the scroller.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn scroll_track(
        &self,
        node: u64,
        groups: &[(ViewId, (f32, f32))],
    ) -> Option<ScrollTrack> {
        let (view, x, range) = self.followed(node)?;
        let &(_, (across, down)) = groups.iter().find(|(id, _)| *id == view)?;
        let offset = if x { across } else { down };
        debug_assert!(offset.is_finite(), "scroller {view} at {offset}");
        Some(ScrollTrack {
            view,
            x,
            range,
            offset,
        })
    }

    /// A lowered `node`'s scroller, whether it reads it across, and the
    /// range its plays run over.
    #[cfg(any(target_os = "android", test))]
    fn followed(&self, node: u64) -> Option<(ViewId, bool, [f64; 2])> {
        let mask = *self.lowered.get(&node)?;
        let (NamedTimeline::Scroll { scroller, x }, range) = self.engine.timeline_binding(node)?
        else {
            return None;
        };
        debug_assert!(
            self.timeline_lowerable(node, mask),
            "lowered along a timeline the reader cannot follow"
        );
        let view = self.runner.kernel().node_by_key(node_key(scroller))?.id;
        Some((view, x, range))
    }
}

/// Whether an overflow scrolls: `scroll`, or `auto`.
fn scrolls(o: Overflow) -> bool {
    matches!(o, Overflow::Scroll | Overflow::Auto)
}

/// Whether `n` scrolls on either axis.
fn scroller_node(n: &NodeRef<'_>) -> bool {
    let (x, y) = effective_overflow(n);
    scrolls(x) || scrolls(y)
}

/// Whether the `f32`s op 31 carries keep `a`'s numbers as the engine has
/// them. Its delay, duration, iteration count and end are each 0, endless
/// or a normal `f32`, which a rounding moves by at most 2⁻²⁴ of itself:
/// past `f32::MAX` one would be endless, and below `f32::MIN_POSITIVE` lose
/// its precision. Its keyframes' values fit `f32` without overflowing
/// `values[end] - values[start]` in `Layers.kt` or losing sub-thousandth
/// precision (and an opacity's stay in `[0, 1]`, a non-zero scale stays
/// normal so it cannot round to a singular `0`). Rounded, a negative delay
/// and an active duration that nearly cancel can empty its active interval,
/// or open one the engine does not have: the reader would then show a fill,
/// or nothing, at every offset where the engine shows the play, or the
/// reverse.
fn keeps_numbers(
    a: &exact_motion::Animation,
    underlying: impl Fn(Property) -> Option<exact_motion::Value>,
) -> bool {
    const MAX_VALUE: f64 = 1e15;
    let normal = f64::from(f32::MIN_POSITIVE)..=f64::from(f32::MAX);
    let time = |v: f64| v == 0.0 || v.is_infinite() || normal.contains(&v.abs());
    let scalar =
        |n: f64| n.is_finite() && n.abs() <= MAX_VALUE && (f64::from(n as f32) - n).abs() <= 1e-3;
    let value = |p: Property, v: &exact_motion::Value| match p {
        Property::Opacity => (0.0..=1.0).contains(&v.x),
        Property::Scale => [v.x, v.y]
            .into_iter()
            .all(|n| scalar(n) && (n == 0.0 || n.abs() >= f64::from(f32::MIN_POSITIVE))),
        Property::Rotate => scalar(exact_motion::rotation::presented(*v).x),
        _ => [v.x, v.y, v.z, v.w].into_iter().all(scalar),
    };
    let [before, after] = exact_motion::Animation::interval(a.delay, a.active_duration());
    let [wire_before, wire_after] = wire_interval(a);
    [a.delay, a.duration, a.iterations, a.end_time()]
        .into_iter()
        .all(time)
        && (a.keyframes.0.iter().flat_map(|k| &k.values)).all(|(p, v)| value(*p, v))
        && (a.keyframes.properties().into_iter())
            .all(|p| underlying(p).is_none_or(|v| value(p, &v)))
        && (before < after) == (wire_before < wire_after)
}
