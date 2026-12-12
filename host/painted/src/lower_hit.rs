//! Hit-test sampling and resting-pointer scheduling for SVG animations and
//! transitions lowered to the Android Canvas reader (`lower.rs`, LLP 1055.000 D17).

use super::{node_u64, played_seconds, Host, LOWER_MOVE, LOWER_R, LOWER_TRANSFORM};
use crate::paint::Presented;
use exact_kernel::{Dimension, NodeKey, NodeRef, ViewId};
use exact_motion::{AnimationPlay, Property, Value};
use exact_runner::DataSource;

const LOWER_SVG_GEOMETRY: u8 = LOWER_TRANSFORM | LOWER_R | LOWER_MOVE;

fn point_dim(d: &Dimension) -> f32 {
    match d {
        Dimension::Points(v) => *v,
        _ => 0.0,
    }
}

fn sample_plays(
    plays: &[AnimationPlay],
    property: Property,
    underlying: Value,
    at_s: f64,
) -> Option<Value> {
    let mut value = None;
    for play in plays {
        let under = value.unwrap_or(underlying);
        if let Some(v) = play
            .animation
            .sample_in(play.local(at_s), property, under, play.dark)
        {
            value = Some(v);
        }
    }
    value
}

fn underlying_svg_geometry(
    host_target_rotate: Option<Value>,
    shown: &Presented,
    node: &NodeRef<'_>,
    property: Property,
) -> Option<Value> {
    Some(match property {
        Property::Translate => Value {
            x: f64::from(shown.translate.0),
            y: f64::from(shown.translate.1),
            z: f64::from(shown.translate_percent.0),
            w: f64::from(shown.translate_percent.1),
            oklab: false,
        },
        Property::Scale => Value::new(f64::from(shown.scale.0), f64::from(shown.scale.1)),
        Property::Rotate => host_target_rotate.unwrap_or(Value::ZERO),
        Property::R => Value::scalar(f64::from(point_dim(&node.style.r))),
        Property::Cx => Value::scalar(f64::from(point_dim(&node.style.cx))),
        Property::Cy => Value::scalar(f64::from(point_dim(&node.style.cy))),
        _ => return None,
    })
}

impl<D: DataSource> Host<D> {
    /// Presentation values for hit testing at `at_s` seconds: overlays any
    /// reader-lowered geometry animation (`self.lowered`) or transition
    /// (`self.played`) onto [`Self::presented`] without perturbing the painter's
    /// base layer recording.
    pub(crate) fn hit_presented(&self, id: ViewId, at_s: f64) -> Presented {
        self.svg_hit_presented(id, at_s)
    }

    /// Presentation values for SVG hit testing at `at_s` seconds: overlays any
    /// reader-lowered SVG geometry animation (`self.lowered`) or transition
    /// (`self.played`) onto [`Self::presented`] without perturbing the painter's
    /// base layer recording.
    pub(crate) fn svg_hit_presented(&self, id: ViewId, at_s: f64) -> Presented {
        let mut shown = self.presented(id);
        if shown.lowered & LOWER_SVG_GEOMETRY == 0 {
            return shown;
        }
        let Some(node) = self.runner.kernel().node(id) else {
            return shown;
        };
        let key = node_u64(node.key);
        if self.lowered.contains_key(&key) && !self.engine.node_sampled(key) {
            let plays = self.engine.animation_plays(key);
            if shown.lowered & LOWER_TRANSFORM != 0 {
                let under_t = Value {
                    x: f64::from(shown.translate.0),
                    y: f64::from(shown.translate.1),
                    z: f64::from(shown.translate_percent.0),
                    w: f64::from(shown.translate_percent.1),
                    oklab: false,
                };
                if let Some(v) = sample_plays(plays, Property::Translate, under_t, at_s) {
                    shown.translate = (v.x as f32, v.y as f32);
                    shown.translate_percent = (v.z as f32, v.w as f32);
                }
                let under_s = Value::new(f64::from(shown.scale.0), f64::from(shown.scale.1));
                if let Some(v) = sample_plays(plays, Property::Scale, under_s, at_s) {
                    shown.scale = (v.x as f32, v.y as f32);
                }
                let under_r = self
                    .engine
                    .target(key, Property::Rotate)
                    .unwrap_or_else(|| Value::scalar(f64::from(shown.rotate)));
                if let Some(v) = sample_plays(plays, Property::Rotate, under_r, at_s) {
                    shown.rotate = exact_motion::rotation::presented(v).x as f32;
                }
            }
            if shown.lowered & LOWER_R != 0 {
                let under = Value::scalar(f64::from(point_dim(&node.style.r)));
                if let Some(v) = sample_plays(plays, Property::R, under, at_s) {
                    shown.svg[0] = Some(v.x as f32);
                }
            }
            if shown.lowered & LOWER_MOVE != 0 {
                let under_cx = Value::scalar(f64::from(point_dim(&node.style.cx)));
                if let Some(v) = sample_plays(plays, Property::Cx, under_cx, at_s) {
                    shown.svg[2] = Some(v.x as f32);
                }
                let under_cy = Value::scalar(f64::from(point_dim(&node.style.cy)));
                if let Some(v) = sample_plays(plays, Property::Cy, under_cy, at_s) {
                    shown.svg[3] = Some(v.x as f32);
                }
            }
        }
        // Transitions layer above animations in CSS's cascade (`lower.rs`).
        if shown.lowered & LOWER_TRANSFORM != 0 {
            if let Some(v) = self.played_value(key, Property::Translate, at_s) {
                shown.translate = (v.x as f32, v.y as f32);
                shown.translate_percent = (v.z as f32, v.w as f32);
            }
            if let Some(v) = self.played_value(key, Property::Scale, at_s) {
                shown.scale = (v.x as f32, v.y as f32);
            }
            if let Some(v) = self.played_value(key, Property::Rotate, at_s) {
                shown.rotate = exact_motion::rotation::presented(v).x as f32;
            }
        }
        if shown.lowered & LOWER_R != 0 {
            if let Some(v) = self.played_value(key, Property::R, at_s) {
                shown.svg[0] = Some(v.x as f32);
            }
        }
        if shown.lowered & LOWER_MOVE != 0 {
            if let Some(v) = self.played_value(key, Property::Cx, at_s) {
                shown.svg[2] = Some(v.x as f32);
            }
            if let Some(v) = self.played_value(key, Property::Cy, at_s) {
                shown.svg[3] = Some(v.x as f32);
            }
        }
        shown
    }

    /// Whether a reader-lowered SVG geometry animation or transition may be
    /// playing: the cheap test before [`Self::lowered_svg_hit_due_ms`]'s caller
    /// resolves scenes to name the `watched` nodes.
    pub(crate) fn lowers_svg_geometry(&self) -> bool {
        self.lowering
            && (!self.played.is_empty()
                || self
                    .lowered
                    .values()
                    .any(|&mask| mask & LOWER_SVG_GEOMETRY != 0))
    }

    /// Next instant (in host milliseconds) at which a reader-lowered geometry
    /// animation or transition of a `watched` SVG element can change hit
    /// geometry for a resting pointer: `now_ms` when it changes continuously
    /// or changed since `last_checked_s` (a step edge, its delay's end or its
    /// end), a future instant when it sleeps through a delay or a step, and
    /// `None` when nothing watched plays.
    pub(crate) fn lowered_svg_hit_due_ms(
        &self,
        now_ms: f64,
        last_checked_s: Option<f64>,
        watched: impl Fn(NodeKey) -> bool,
    ) -> Option<f64> {
        if !self.lowers_svg_geometry() {
            return None;
        }
        let kernel = self.runner.kernel();
        let now_s = (now_ms / 1000.0).max(self.engine.sample_time());
        let mut due: Option<f64> = None;
        let mut note = |t_ms: f64| {
            due = Some(due.map_or(t_ms, |d| d.min(t_ms)));
        };

        for (&node, &mask) in &self.lowered {
            let key = exact_kernel::motion::node_key(node);
            if mask & LOWER_SVG_GEOMETRY == 0 || self.engine.node_sampled(node) || !watched(key) {
                continue;
            }
            let Some(n) = kernel.node_by_key(key) else {
                continue;
            };
            let shown = self.presented(n.id);
            let target_rotate = self.engine.target(node, Property::Rotate);
            for play in self.engine.animation_plays(node) {
                if play.hold.is_some() || play.pending.is_some() {
                    continue;
                }
                let local = play.local(now_s);
                let last_local = last_checked_s.map(|prev| play.local(prev));
                for prop in play.animation.keyframes.properties() {
                    let Some(under) = underlying_svg_geometry(target_rotate, &shown, &n, prop)
                    else {
                        continue;
                    };
                    // A wake lands on the edge it slept for, where the next
                    // change is already later: the edge that passed since the
                    // last check (a step, the delay's end, the end) is owed now.
                    let passed = last_local.is_some_and(|last| {
                        last < local
                            && play
                                .animation
                                .next_change(last, prop, under, play.dark)
                                .is_some_and(|edge| edge <= local)
                    });
                    if passed {
                        note(now_ms);
                    } else if let Some(next_local) =
                        play.animation.next_change(local, prop, under, play.dark)
                    {
                        let next_s = play.start + next_local;
                        note(if next_s <= now_s {
                            now_ms
                        } else {
                            next_s * 1000.0
                        });
                    }
                }
            }
        }

        for (&node, list) in &self.played {
            if !watched(exact_kernel::motion::node_key(node)) {
                continue;
            }
            for (prop, t) in list {
                if !matches!(
                    prop,
                    Property::Translate
                        | Property::Scale
                        | Property::Rotate
                        | Property::R
                        | Property::Cx
                        | Property::Cy
                ) || !self.engine.is_played(node, *prop)
                {
                    continue;
                }
                let end = t.start + played_seconds(t);
                if now_s < t.start {
                    note(t.start * 1000.0);
                } else if now_s < end || last_checked_s.is_some_and(|prev| prev < end) {
                    note(now_ms);
                }
            }
        }
        due
    }
}
