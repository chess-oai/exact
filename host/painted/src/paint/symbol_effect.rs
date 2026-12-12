//! LLP 1077 D12 on the painted hosts: a symbol's `-exact-symbol-effect`,
//! played as the web stands in for SF Symbol effects
//! (`host/web/navigation/symbol.js`). Bounce and pulse, with
//! `symbolEffectValue`, play once each time the value changes, not for the
//! value first shown; without it, they run while set. Scale has no discrete
//! form on Apple's platforms, so the symbol is held scaled up while set. As
//! on Apple, a new effect ends the old one's play and waits for a change of
//! the value. Bounce and scale move the symbol, so they stay still while the
//! person asks for less motion; a pulse still dims. The other effects stay
//! still, as on the web.
//!
//! Timed as the web's, against UIKit's on iOS 26: a pulse dims to 30 % and
//! back in 2 s (a cycle every 1.8 s while set); a bounce grows to 1.2, dips
//! to 0.9 and settles in 0.6 s, and while set repeats every 1.5 s; a scale
//! grows to 1.2 in 0.25 s and holds. Each multiplies the image's presented
//! `scale` (about its `transform-origin`) and opacity, as the web's
//! composite `add` does.
//!
//! A change of the value is seen at each commit, as the web sees it at each
//! tree update, and a symbol keeps what it last showed for as long as its
//! node lives, painted or not, so a value changed while its row was not
//! walked still plays. A row a list rebinds to another item (LLP 1078)
//! starts as a new mount. It is painted per frame from the host's clock, as
//! a ripple is (`ripple.rs`); a kept row paints again whenever its symbol
//! would paint otherwise than at the last paint.
use super::*;
use exact_kernel::{NodeKey, SymbolEffect};
use exact_motion::Easing;

/// What one play animates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    /// Once: grow to 1.2, dip to 0.9 and settle, in 0.6 s.
    Bounce,
    /// Once: dim to 30 % and back, in 2 s.
    Pulse,
    /// While set: the bounce in the first 40 % of every 1.5 s.
    Bouncing,
    /// While set: the pulse, every 1.8 s.
    Pulsing,
    /// While set: grow to 1.2 in 0.25 s, then hold.
    Scale,
}

/// A bounce's scale at progress `p`: the web's `BOUNCE` keyframes.
fn bounce(p: f64) -> f32 {
    keyframes(
        &[(0.0, 1.0), (0.35, 1.2), (0.65, 0.9), (1.0, 1.0)],
        &[Easing::EaseOut, Easing::EaseInOut, Easing::EaseInOut],
        p,
    )
}

/// A pulse's opacity at progress `p`: the web's `PULSE` keyframes.
fn pulse(p: f64) -> f32 {
    keyframes(
        &[(0.0, 1.0), (0.5, 0.3), (1.0, 1.0)],
        &[Easing::EaseInOut, Easing::EaseInOut],
        p,
    )
}

/// The value at progress `p` through `(offset, value)` keyframes, each
/// segment eased by its own easing, as a keyframe's `easing` runs to the
/// next.
fn keyframes(frames: &[(f64, f32)], easings: &[Easing], p: f64) -> f32 {
    let at = (frames.windows(2))
        .position(|pair| p <= pair[1].0)
        .unwrap_or(frames.len() - 2);
    let ((from, a), (to, b)) = (frames[at], frames[at + 1]);
    let local = ((p - from) / (to - from)).clamp(0.0, 1.0);
    a + (b - a) * easings[at].progress(local) as f32
}

impl Form {
    fn ms(self) -> f64 {
        match self {
            Form::Bounce => 600.0,
            Form::Pulse => 2000.0,
            Form::Bouncing => 1500.0,
            Form::Pulsing => 1800.0,
            Form::Scale => 250.0,
        }
    }

    fn repeats(self) -> bool {
        matches!(self, Form::Bouncing | Form::Pulsing)
    }

    /// Whether it moves the symbol, which less motion stills.
    fn moves(self) -> bool {
        !matches!(self, Form::Pulse | Form::Pulsing)
    }

    /// The scale and opacity `elapsed` ms into a play, or `None` once a
    /// play that ends has ended (a scale holds).
    fn pose(self, elapsed: f64) -> Option<(f32, f32)> {
        let ms = self.ms();
        if !self.repeats() && self != Form::Scale && elapsed >= ms {
            return None;
        }
        let p = if self.repeats() {
            elapsed.rem_euclid(ms) / ms
        } else {
            (elapsed / ms).clamp(0.0, 1.0)
        };
        Some(match self {
            Form::Bounce => (bounce(p), 1.0),
            Form::Bouncing if p < 0.4 => (bounce(p / 0.4), 1.0),
            Form::Bouncing => (1.0, 1.0),
            Form::Pulse | Form::Pulsing => (1.0, pulse(p)),
            Form::Scale => (1.0 + 0.2 * p as f32, 1.0),
        })
    }
}

/// The forms `node`'s effect plays: once on a change of the value, and while
/// set; `None` for a node that is no symbol (drawn from a path or from the
/// app's file) or whose effect stays still.
fn forms(node: &NodeRef<'_>) -> Option<(Option<Form>, Form)> {
    let source = node.props.str(PropId::ImageSource)?;
    if node.node_type != NodeType::Image || !source.starts_with("symbol:") {
        return None;
    }
    match node.style.symbol_effect {
        SymbolEffect::Bounce => Some((Some(Form::Bounce), Form::Bouncing)),
        SymbolEffect::Pulse => Some((Some(Form::Pulse), Form::Pulsing)),
        SymbolEffect::Scale => Some((None, Form::Scale)),
        _ => None,
    }
}

/// Whether `node`'s effect multiplies its presented `property` where the
/// painter draws it: a pulse its opacity, a bounce and a scale its scale. A
/// reader that played the property would show it without the effect.
pub(crate) fn composes(node: &NodeRef<'_>, property: exact_motion::Property) -> bool {
    forms(node).is_some_and(|(_, running)| match property {
        exact_motion::Property::Opacity => running == Form::Pulsing,
        exact_motion::Property::Scale => running != Form::Pulsing,
        _ => false,
    })
}

/// What a symbol last showed.
struct Shown {
    key: NodeKey,
    effect: SymbolEffect,
    /// The form it runs while set, if it runs one.
    running: Option<Form>,
    /// The `symbolEffectValue` last seen.
    value: Option<String>,
    /// The play under way, and when it began.
    playing: Option<(Form, f64)>,
}

impl Shown {
    /// Its scale and opacity at `now` (`still`: less motion asked for).
    fn pose(&self, now: f64, still: bool) -> (f32, f32) {
        (self.playing)
            .filter(|(form, _)| !(still && form.moves()))
            .and_then(|(form, start)| form.pose((now - start).max(0.0)))
            .unwrap_or((1.0, 1.0))
    }

    /// Whether its play moves at `now`: one that repeats, one that ends and
    /// has not, a scale still growing.
    fn in_motion(&self, now: f64, still: bool) -> bool {
        self.playing.is_some_and(|(form, start)| {
            !(still && form.moves()) && (form.repeats() || now < start + form.ms())
        })
    }
}

/// Each symbol's effect, by view.
#[derive(Default)]
pub(crate) struct SymbolEffects {
    shown: BTreeMap<ViewId, Shown>,
    /// The clock and the Reduce Motion of the last paint.
    painted: (f64, bool),
}

impl SymbolEffects {
    /// What `node` shows at `now`, played on from what it showed before:
    /// a change of its value plays the effect's once form from `now`.
    fn see(&mut self, node: &NodeRef<'_>, now: f64) {
        let Some((once, run)) = forms(node) else {
            self.shown.remove(&node.id);
            return;
        };
        let effect = node.style.symbol_effect;
        let value = node.props.str(PropId::SymbolEffectValue);
        let running = match (value, once) {
            (Some(_), Some(_)) => None,
            _ => Some(run),
        };
        let prior = (self.shown.remove(&node.id)).filter(|s| s.key == node.key);
        let mut shown = match prior {
            Some(s) if s.effect == effect && s.running == running => s,
            // A new effect or form starts from the value it is first shown with.
            _ => Shown {
                key: node.key,
                effect,
                running,
                value: value.map(str::to_owned),
                playing: running.map(|form| (form, now)),
            },
        };
        if let Some(once) = once.filter(|_| running.is_none()) {
            if value != shown.value.as_deref() {
                shown.playing = Some((once, now));
            }
        }
        shown.value = value.map(str::to_owned);
        self.shown.insert(node.id, shown);
    }

    /// After commits at `at`: each node they renewed (LLP 1078) shows its
    /// effect as a new mount does, and each they touched or made is seen, so
    /// a value changed and changed back between two paints still plays, and
    /// the agent's settle knows a play before it is painted.
    pub(super) fn committed(
        &mut self,
        kernel: &Kernel,
        renewed: &[NodeKey],
        touched: &[NodeKey],
        at: Option<f64>,
    ) {
        let at = at.unwrap_or(self.painted.0);
        for key in renewed {
            if let Some(node) = kernel.node_by_key(*key) {
                self.shown.remove(&node.id);
            }
        }
        for node in renewed
            .iter()
            .chain(touched)
            .filter_map(|k| kernel.node_by_key(*k))
        {
            self.see(&node, at);
        }
    }

    /// The scale and opacity `node` paints at `now` (`still`: less motion
    /// asked for), or `None` when it paints as it is.
    fn pose(&mut self, node: &NodeRef<'_>, now: f64, still: bool) -> Option<(f32, f32)> {
        self.see(node, now);
        let pose = self.shown.get(&node.id)?.pose(now, still);
        (pose != (1.0, 1.0)).then_some(pose)
    }

    /// The symbols a frame at `now` paints otherwise than the last paint
    /// did: one whose play moves, or ended or was stilled since.
    fn owed(&self, now: f64, still: bool) -> impl Iterator<Item = &Shown> + '_ {
        let (then, was) = self.painted;
        (self.shown.values())
            .filter(move |s| s.in_motion(now, still) || s.pose(now, still) != s.pose(then, was))
    }

    /// Whether a frame is owed.
    pub(super) fn moving(&self, now: f64, still: bool) -> bool {
        self.owed(now, still).next().is_some()
    }

    /// The nodes whose rows paint again.
    pub(crate) fn keys(&self, now: f64, still: bool) -> impl Iterator<Item = NodeKey> + '_ {
        self.owed(now, still).map(|s| s.key)
    }

    /// When the last play that ends comes to rest, ms; one that repeats
    /// never does.
    pub(super) fn settles_at(&self, now: f64, still: bool) -> Option<f64> {
        (self.shown.values())
            .filter_map(|s| s.playing)
            .filter(|(form, _)| !form.repeats() && !(still && form.moves()))
            .map(|(form, start)| start + form.ms())
            .filter(|end| *end > now)
            .reduce(f64::max)
    }

    /// After a paint at `now`: the symbols whose node left the tree, or
    /// shows no effect, are forgotten.
    pub(super) fn painted(&mut self, kernel: &Kernel, now: f64, still: bool) {
        self.painted = (now, still);
        (self.shown).retain(|id, s| {
            kernel
                .node(*id)
                .is_some_and(|n| n.key == s.key && forms(&n).is_some())
        });
    }

    /// A new tree: none of the old one's symbols plays.
    pub(crate) fn clear(&mut self) {
        self.shown.clear();
    }
}

impl Painter {
    /// `node`'s symbol effect over its presented scale and opacity, about
    /// its `transform-origin` as the web's composite `add` plays it.
    pub(super) fn symbol_effect(&mut self, node: &NodeRef<'_>, p: &mut Presented) {
        let (now, still) = (self.numerals.now, self.numerals.still);
        if let Some((scale, opacity)) = self.symbol_effects.pose(node, now, still) {
            p.scale = (p.scale.0 * scale, p.scale.1 * scale);
            p.opacity *= opacity;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether a pose is `(scale, opacity)` to within rounding.
    fn near(pose: Option<(f32, f32)>, (scale, opacity): (f32, f32)) -> bool {
        pose.is_some_and(|(s, o)| (s - scale).abs() < 1e-4 && (o - opacity).abs() < 1e-4)
    }

    #[test]
    fn the_forms_follow_the_webs_keyframes() {
        // A bounce peaks at 1.2 at 35 % and dips to 0.9 at 65 %.
        assert!(near(Form::Bounce.pose(0.0), (1.0, 1.0)));
        assert!(near(Form::Bounce.pose(210.0), (1.2, 1.0)));
        assert!(near(Form::Bounce.pose(390.0), (0.9, 1.0)));
        assert_eq!(Form::Bounce.pose(600.0), None);
        // A pulse dims to 30 % at half time and is over at 2 s.
        assert!(near(Form::Pulse.pose(1000.0), (1.0, 0.3)));
        assert_eq!(Form::Pulse.pose(2000.0), None);
        // While set: the bounce in the first 40 %, every 1.5 s.
        assert!(near(Form::Bouncing.pose(1500.0 + 0.35 * 600.0), (1.2, 1.0)));
        assert!(near(Form::Bouncing.pose(1000.0), (1.0, 1.0)));
        assert!(near(Form::Pulsing.pose(1800.0 + 900.0), (1.0, 0.3)));
        // A scale grows linearly to 1.2 and holds.
        assert!(near(Form::Scale.pose(125.0), (1.1, 1.0)));
        assert!(near(Form::Scale.pose(10_000.0), (1.2, 1.0)));
    }
}
