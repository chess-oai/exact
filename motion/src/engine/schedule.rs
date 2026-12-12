//! The sampled executor's next wake, in the engine's seconds.
use super::{base, Curve, Engine};
use crate::animation::composite;
use crate::Easing;

impl Engine {
    /// Next time a sampled value can change. The current sample time means
    /// continuous motion; a future time lets the host stop its display pump.
    /// Lowered, paused and finished animations do not request display frames.
    pub fn next_change(&self) -> Option<f64> {
        (self.links.next_change)(self)
    }

    /// [`Engine::next_change`] with held curves left out: a host that waits
    /// for the present of a picture carrying them needs no frame for them;
    /// it wakes for them at [`Engine::held_deadline`] (LLP 1003.001 D9).
    pub fn next_change_unheld(&self) -> Option<f64> {
        self.next_change()?;
        self.next_change_where(false)
    }

    pub(super) fn next_change_full(&self) -> Option<f64> {
        self.next_change_where(true)
    }

    fn next_change_where(&self, held: bool) -> Option<f64> {
        let now = self.sample_time();
        if held && self.clock_pending() {
            return Some(now);
        }
        let transitions = self.running.iter().filter_map(|key| {
            let run = self.slots.get(key)?.running()?;
            if run.pending.is_some() {
                return held.then_some(now);
            }
            if now < run.start {
                return Some(run.start);
            }
            match &run.curve {
                Curve::Easing {
                    easing: Easing::Steps { count, .. },
                    duration,
                } if *duration > 0.0 => {
                    let step = ((now - run.start) / duration * *count as f64).floor() + 1.0;
                    Some((run.start + step / *count as f64 * duration).min(run.end_at(now)))
                }
                _ => Some(now),
            }
        });
        // A play's missing ends are what the plays before it make now, which
        // holds until their own next change (`composite`).
        let animations = self.animating.iter().flat_map(|node| {
            let plays = &self.animations[node];
            plays.iter().enumerate().flat_map(move |(i, play)| {
                let below = &plays[..i];
                play.animation
                    .keyframes
                    .properties()
                    .into_iter()
                    .filter_map(move |property| {
                        if self.lowered_for(*node, property) || play.hold.is_some() {
                            return None;
                        }
                        if play.pending.is_some() {
                            return held.then_some(now);
                        }
                        let local = if property == crate::Property::ClipPath {
                            let row = self
                                .clips
                                .get(node)
                                .map(|t| t.target.as_ref())
                                .unwrap_or(&crate::clip::ClipValue::None);
                            let under = composite(below, row, |p, u| {
                                p.animation.sample_clip(p.local(now), u)
                            });
                            play.animation
                                .next_change_clip(play.local(now), under.as_ref().unwrap_or(row))
                        } else if property == crate::Property::Transform {
                            static NONE: crate::TransformValue = crate::TransformValue(Vec::new());
                            let row = self
                                .transforms
                                .get(node)
                                .map(|t| t.target.as_ref())
                                .unwrap_or(&NONE);
                            let under = composite(below, row, |p, u| {
                                p.animation.sample_transform(p.local(now), u)
                            });
                            play.animation.next_change_transform(
                                play.local(now),
                                under.as_ref().unwrap_or(row),
                            )
                        } else {
                            let row = self.target(*node, property).or_else(|| base(property))?;
                            let under = composite(below, &row, |p, u| {
                                (p.animation).sample_over(p.local(now), property, *u, row, p.dark)
                            });
                            play.animation.next_change_over(
                                play.local(now),
                                property,
                                under.unwrap_or(row),
                                row,
                                play.dark,
                            )
                        };
                        local.map(|local| (play.start + local).max(now))
                    })
            })
        });
        transitions.chain(animations).reduce(f64::min)
    }
}
