//! `transition`: the declaration, and CSS's rules for running one.
//!
//! @ref LLP 1002 §2; CSS Transitions Level 1 §3 ("Starting of transitions")
//!
//! A [`Transitions`] list is the value of a node's `transition` style row in
//! the kernel — the same row a web host emits as CSS. The rest of this module
//! is what a browser does with that row: start a transition when the target
//! changes, interrupt it from the current value when the target changes
//! again, and shorten it when the change reverses (§3.1's reversing-adjusted
//! start value and reversing shortening factor), so a hover-off halfway
//! through a hover-on takes half the time on every platform, not just the web.

use crate::easing::{Easing, EasingError};
use crate::property::{Property, Value};
use crate::spring::{SpringConfig, SpringError};
use crate::transform_drag::ReturnClamp;

/// Most transitions one node may declare.
pub const MAX_TRANSITIONS: usize = 8;

/// What a transition applies to (`transition-property`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionProperty {
    /// `all`.
    All,
    /// One named property; `box-shadow` names its colour half too.
    Property(Property),
    /// `border-color`, CSS's shorthand for the four sides' colours.
    BorderColor,
}

impl TransitionProperty {
    /// Whether this declaration covers `property`.
    pub fn covers(self, property: Property) -> bool {
        match self {
            TransitionProperty::All => true,
            TransitionProperty::Property(Property::BoxShadow) => {
                matches!(property, Property::BoxShadow | Property::ShadowColor)
            }
            TransitionProperty::Property(p) => p == property,
            TransitionProperty::BorderColor => matches!(
                property,
                Property::BorderTopColor
                    | Property::BorderRightColor
                    | Property::BorderBottomColor
                    | Property::BorderLeftColor
            ),
        }
    }

    /// From a `transition-property` name.
    pub fn from_name(name: &str) -> Option<TransitionProperty> {
        match name {
            "all" => Some(TransitionProperty::All),
            "border-color" => Some(TransitionProperty::BorderColor),
            name => Property::from_author_name(name)
                .filter(|p| p.transitionable())
                .map(TransitionProperty::Property),
        }
    }

    /// The name a browser knows it by ([`Property::css_name`]).
    pub fn css_name(self) -> &'static str {
        match self {
            TransitionProperty::All => "all",
            TransitionProperty::Property(p) => p.css_name(),
            TransitionProperty::BorderColor => "border-color",
        }
    }
}

/// How a transition progresses (`transition-timing-function`).
#[derive(Debug, Clone, PartialEq)]
pub enum TimingFunction {
    /// A CSS easing over the authored duration.
    Easing(Easing),
    /// A spring; the duration is derived from the spring, not authored.
    Spring(SpringConfig),
}

/// One `transition` declaration: property, duration, delay, timing function.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    /// What it applies to.
    pub property: TransitionProperty,
    /// `transition-duration`, seconds. Must be `0` for a spring.
    pub duration: f64,
    /// `transition-delay`, seconds. Negative starts partway through (easing
    /// only).
    pub delay: f64,
    /// The curve.
    pub timing: TimingFunction,
}

/// Why a transition declaration was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionError {
    /// More declarations than [`MAX_TRANSITIONS`].
    TooMany,
    /// A duration or delay was infinite or NaN: which one.
    NonFinite(&'static str),
    /// `transition-duration` was negative.
    NegativeDuration,
    /// A spring transition authored a duration; a spring's duration is derived.
    SpringDeclaresDuration,
    /// A spring transition authored a negative delay.
    SpringNegativeDelay,
    /// The easing was invalid.
    Easing(EasingError),
    /// The spring parameters were invalid.
    Spring(SpringError),
    /// A declaration reached an artifact that does not link CSS transitions
    /// ([`crate::link_transitions`]); its plan is refused at boot (LLP 1047 D6).
    Unlinked,
}

impl std::fmt::Display for TransitionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransitionError::TooMany => {
                write!(f, "a node takes at most {MAX_TRANSITIONS} transitions")
            }
            TransitionError::NonFinite(what) => write!(f, "a transition's {what} is finite"),
            TransitionError::NegativeDuration => f.write_str("a duration is 0 or more"),
            TransitionError::SpringDeclaresDuration => f.write_str(
                "a spring's duration follows from its stiffness, damping and mass, and the first time beside `-exact-spring()` is a duration: write no time, or `0s` and then the delay (`opacity 0s -exact-spring() 200ms`)",
            ),
            TransitionError::SpringNegativeDelay => f.write_str("a spring's delay is 0 or more"),
            TransitionError::Easing(e) => e.fmt(f),
            TransitionError::Spring(e) => e.fmt(f),
            TransitionError::Unlinked => {
                f.write_str("CSS transitions are not linked into this artifact (LLP 1047 D6)")
            }
        }
    }
}

impl Transition {
    /// CSS's initial transition: covers every property but starts nothing.
    pub const INITIAL: Self = Self {
        property: TransitionProperty::All,
        duration: 0.0,
        delay: 0.0,
        timing: TimingFunction::Easing(Easing::Ease),
    };

    /// A transition with no delay.
    pub fn new(property: TransitionProperty, duration: f64, timing: TimingFunction) -> Transition {
        Transition {
            property,
            duration,
            delay: 0.0,
            timing,
        }
    }

    /// Check every rule the evaluator relies on.
    pub fn validate(&self) -> Result<(), TransitionError> {
        if !self.duration.is_finite() {
            return Err(TransitionError::NonFinite("duration"));
        }
        if !self.delay.is_finite() {
            return Err(TransitionError::NonFinite("delay"));
        }
        if self.duration < 0.0 {
            return Err(TransitionError::NegativeDuration);
        }
        match &self.timing {
            TimingFunction::Easing(easing) => easing.validate().map_err(TransitionError::Easing),
            TimingFunction::Spring(config) => {
                if self.duration != 0.0 {
                    return Err(TransitionError::SpringDeclaresDuration);
                }
                if self.delay < 0.0 {
                    return Err(TransitionError::SpringNegativeDelay);
                }
                config.validate().map_err(TransitionError::Spring)
            }
        }
    }

    /// Whether every number in the declaration is finite.
    pub fn is_finite(&self) -> bool {
        self.duration.is_finite()
            && self.delay.is_finite()
            && match &self.timing {
                TimingFunction::Easing(e) => e.is_finite(),
                TimingFunction::Spring(s) => s.is_finite(),
            }
    }

    /// The declaration as it governs `property`. A spring on a property no
    /// spring drives as physics ([`Property::springs`]: paint, a path's
    /// stroke) is its curve from rest, a `linear()` easing over its settle
    /// time: the web's CSS plays those properties itself, and CSS interrupts
    /// an easing from where it is (LLP 1062 D3).
    pub fn governing(&self, property: Property) -> Transition {
        match &self.timing {
            TimingFunction::Spring(config) if !property.springs() => {
                let (duration, easing) = config.easing();
                Transition {
                    duration,
                    timing: TimingFunction::Easing(easing),
                    ..self.clone()
                }
            }
            _ => self.clone(),
        }
    }

    /// Whether a change under this declaration starts a transition at all.
    /// CSS: the combined duration (`max(duration, 0) + delay`) must be
    /// positive. A spring's combined duration is its settle time, never zero.
    pub fn starts(&self) -> bool {
        match &self.timing {
            TimingFunction::Easing(_) => self.duration.max(0.0) + self.delay > 0.0,
            TimingFunction::Spring(_) => true,
        }
    }
}

/// A node's `transition` row: zero to [`MAX_TRANSITIONS`] declarations.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Transitions(pub Vec<Transition>);

impl Transitions {
    /// Explicit `transition: none`: covers no property.
    pub const NONE: Transitions = Transitions(Vec::new());

    /// An unset declaration: `all 0s ease 0s` still covers running transitions.
    pub fn initial() -> Self {
        Self(vec![Transition::INITIAL])
    }

    /// The declaration governing `property`, if any. When several cover it,
    /// the last wins (CSS Transitions §2.1: "the last one is used"). A
    /// spring on paint plays as [`Transition::governing`] says.
    pub fn matching(&self, property: Property) -> Option<&Transition> {
        self.0.iter().rev().find(|t| t.property.covers(property))
    }

    /// Validate every declaration and the count.
    pub fn validate(&self) -> Result<(), TransitionError> {
        if self.0.len() > MAX_TRANSITIONS {
            return Err(TransitionError::TooMany);
        }
        self.0.iter().try_for_each(Transition::validate)
    }

    /// Whether every number in every declaration is finite.
    pub fn is_finite(&self) -> bool {
        self.0.iter().all(Transition::is_finite)
    }
}

/// A transition in flight for one property of one node.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Running {
    property: Property,
    /// Value at the start of the transition.
    pub from: Value,
    /// Value at the end (the current target).
    pub to: Value,
    /// Clock time the transition starts moving (change time plus delay).
    pub start: f64,
    /// The curve and its effective duration.
    pub curve: Curve,
    /// The value a reversal is measured against (CSS Transitions 1 §3.1).
    pub reversing_adjusted_start: Value,
    /// The share of the authored duration to use (CSS Transitions 1 §3.1).
    pub reversing_shortening: f64,
    /// While it waits for the first presented frame (LLP 1003.001 D1), the
    /// engine time it began: every reading is at that time, so it does not
    /// move until the frame starts it.
    pub pending: Option<f64>,
    /// Optional axis range clamp inherited from a confined 1-axis transform drag
    /// release so returning spring or easing overshoot never leaves bounds.
    pub clamp: Option<ReturnClamp>,
}

/// The shape of a running transition's progress.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Curve {
    /// Eased over `duration` seconds (after any shortening).
    Easing { easing: Easing, duration: f64 },
    /// A spring released at `from` with `velocity`, which ends `settle`
    /// seconds after it starts: an underdamped spring passes through rest
    /// before then, so a sample at rest does not end it (LLP 1003 §4, §7).
    Spring {
        config: SpringConfig,
        velocity: Value,
        settle: f64,
    },
}

/// What a running transition looks like at one instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RunningSample {
    pub value: Value,
    pub velocity: Value,
    pub done: bool,
}

const fn running_sample(value: Value, velocity: Value, done: bool) -> RunningSample {
    RunningSample {
        value,
        velocity,
        done,
    }
}

impl Running {
    /// Start a transition under `declaration` at `now`.
    pub fn start(
        declaration: &Transition,
        property: Property,
        (from, to): (Value, Value),
        velocity: Value,
        now: f64,
        reversing_adjusted_start: Value,
        reversing_shortening: f64,
        box_size: Option<(f64, f64)>,
    ) -> Running {
        Self::start_with(
            declaration,
            property,
            (from, to),
            velocity,
            now,
            (reversing_adjusted_start, reversing_shortening),
            |config, displacement, velocity| {
                if property == Property::Rotate {
                    config.settle_time(-crate::rotation::distance(from, to), velocity.x)
                } else {
                    settle_time(config, property, displacement, velocity, box_size)
                }
            },
        )
    }

    fn start_with(
        declaration: &Transition,
        property: Property,
        (from, to): (Value, Value),
        velocity: Value,
        now: f64,
        (reversing_adjusted_start, reversing_shortening): (Value, f64),
        settle: impl FnOnce(&SpringConfig, Value, Value) -> f64,
    ) -> Running {
        let (curve, delay) = match &declaration.timing {
            TimingFunction::Easing(easing) => (
                Curve::Easing {
                    easing: easing.clone(),
                    duration: declaration.duration * reversing_shortening,
                },
                // The shortening factor scales a negative delay (CSS Transitions 1 §3.1).
                if declaration.delay >= 0.0 {
                    declaration.delay
                } else {
                    declaration.delay * reversing_shortening
                },
            ),
            TimingFunction::Spring(config) => (
                Curve::Spring {
                    config: *config,
                    velocity,
                    settle: 0.0,
                },
                declaration.delay,
            ),
        };
        // A modern colour at either end moves both in Oklab (CSS Color 4 §12.1).
        let (from, to, reversing_adjusted_start, curve) = if from.oklab != to.oklab {
            let curve = match curve {
                Curve::Spring { config, .. } => Curve::Spring {
                    config,
                    velocity: Value::oklab(0.0, 0.0, 0.0, 0.0),
                    settle: 0.0,
                },
                easing => easing,
            };
            (
                from.to_oklab(),
                to.to_oklab(),
                reversing_adjusted_start.to_oklab(),
                curve,
            )
        } else {
            (from, to, reversing_adjusted_start, curve)
        };
        let curve = match curve {
            Curve::Spring {
                config, velocity, ..
            } => {
                let settle = settle(&config, from - to, velocity);
                Curve::Spring {
                    config,
                    velocity,
                    settle,
                }
            }
            easing => easing,
        };
        Running {
            property,
            from,
            to,
            start: now + delay,
            curve,
            reversing_adjusted_start,
            reversing_shortening,
            pending: None,
            clamp: None,
        }
    }

    /// The reversing-adjusted start and shortening factor of a transition
    /// to `target` that interrupts this one at `current` (CSS Transitions 1
    /// §3.1). A return to this one's reversing-adjusted start is measured
    /// from its end and shortened using the sampled `progress`.
    /// Any other interruption is measured from `current` at full duration.
    pub(crate) fn reversal(
        &self,
        current: Value,
        target: Value,
        progress: impl FnOnce() -> f64,
    ) -> (Value, f64) {
        if target.same(self.reversing_adjusted_start) {
            (
                self.to,
                reversing_factor(progress(), self.reversing_shortening),
            )
        } else {
            (current, 1.0)
        }
    }

    /// The shortening factor for a reversal at `now` (CSS Transitions 1
    /// §3.1). It accounts for this transition's progress and its own
    /// shortening factor.
    pub(crate) fn reversing_factor(&self, now: f64) -> f64 {
        reversing_factor(self.easing_progress(now), self.reversing_shortening)
    }

    /// The easing's output progress at `now` (CSS Transitions 1 §3.1). A
    /// spring reports `1`.
    pub fn easing_progress(&self, now: f64) -> f64 {
        let now = self.pending.unwrap_or(now);
        match &self.curve {
            Curve::Easing { easing, duration } => {
                if now < self.start {
                    easing.progress_from(0.0, true)
                } else if *duration <= 0.0 {
                    1.0
                } else {
                    easing.progress((now - self.start) / duration)
                }
            }
            Curve::Spring { .. } => 1.0,
        }
    }

    /// Sample at `now`. Before `start` (in the delay) the value is `from`;
    /// while pending, at the time it began.
    pub fn sample(&self, now: f64) -> RunningSample {
        let now = self.pending.unwrap_or(now);
        let mut out = match &self.curve {
            Curve::Easing { easing, duration } => {
                if now < self.start {
                    running_sample(self.from, Value::ZERO, false)
                } else if now >= self.end_time() {
                    running_sample(self.to, Value::ZERO, true)
                } else {
                    let elapsed = now - self.start;
                    let progress = easing.progress(elapsed / duration);
                    self.sample_active_easing(easing, progress, elapsed, *duration, 1.0)
                }
            }
            Curve::Spring {
                config, velocity, ..
            } => {
                if now < self.start {
                    running_sample(self.from, *velocity, false)
                } else if now >= self.end_time() {
                    running_sample(self.to, Value::ZERO, true)
                } else {
                    let elapsed = now - self.start;
                    let (value, speed) = self.spring_sample(config, *velocity, elapsed);
                    running_sample(value, speed, false)
                }
            }
        };
        if let Some(clamp) = self.clamp {
            let (value, velocity) = clamp.clamp_sample(out.value, out.velocity);
            out.value = value;
            out.velocity = velocity;
        }
        out
    }

    fn sample_active_easing(
        &self,
        easing: &Easing,
        progress: f64,
        elapsed: f64,
        duration: f64,
        units_per_second: f64,
    ) -> RunningSample {
        // Velocity by a central difference over one sample step; only
        // a spring started from this value reads it.
        let step = 1.0 / crate::spring::SAMPLE_RATE;
        let scaled = step * units_per_second;
        let before = easing.progress((elapsed - scaled).max(0.0) / duration);
        let after = easing.progress((elapsed + scaled).min(duration) / duration);
        let slope = (after - before) / (2.0 * step);
        let distance = match self.property {
            Property::Rotate => Value::scalar(crate::rotation::distance(self.from, self.to)),
            _ => self.to - self.from,
        };
        let velocity = distance.map(|d| d * slope);
        running_sample(self.interpolate(progress), velocity, false)
    }

    fn interpolate(&self, progress: f64) -> Value {
        match self.property {
            Property::Rotate => crate::rotation::interpolate_axis(self.from, self.to, progress),
            Property::Visibility => {
                crate::property::interpolate_visibility(self.from, self.to, progress)
            }
            _ => self.from.lerp(self.to, progress),
        }
    }

    fn spring_sample(&self, config: &SpringConfig, velocity: Value, t: f64) -> (Value, Value) {
        if self.property == Property::Rotate {
            let distance = crate::rotation::distance(self.from, self.to);
            let sample = config.sample(-distance, velocity.x, t);
            if distance == 0.0 {
                let v = Value {
                    x: self.to.x + sample.displacement,
                    ..self.to
                };
                return (v, Value::scalar(sample.velocity));
            }
            (
                self.interpolate(1.0 + sample.displacement / distance),
                Value::scalar(sample.velocity),
            )
        } else {
            let (moved, speed) = spring(config, self.from - self.to, velocity, t);
            (self.to + moved, speed)
        }
    }

    /// A running spring, lowered: its values on the [`SAMPLE_RATE`] grid from
    /// release to rest, evenly spaced, the last exactly `to`. `None` for an
    /// easing (CSS plays those itself). Each value is the same bits
    /// [`Running::sample`] would return at that grid time, so a host that
    /// plays these with linear interpolation shows the native curve.
    ///
    /// [`SAMPLE_RATE`]: crate::spring::SAMPLE_RATE
    pub fn spring_frames(&self) -> Option<(f64, Vec<Value>)> {
        let Curve::Spring {
            config, velocity, ..
        } = &self.curve
        else {
            return None;
        };
        let clamp = |v: Value| self.clamp.map_or(v, |c| c.clamp_value(v));
        let duration = self.end_time() - self.start;
        if duration <= 0.0 {
            return Some((0.0, vec![clamp(self.from), clamp(self.to)]));
        }
        let count = (duration * crate::spring::SAMPLE_RATE).round() as usize;
        let mut values = Vec::with_capacity(count + 1);
        for n in 0..count {
            let t = n as f64 / crate::spring::SAMPLE_RATE;
            values.push(clamp(self.spring_sample(config, *velocity, t).0));
        }
        values.push(clamp(self.to));
        Some((duration, values))
    }

    /// When the transition ends if the frame at `now` starts it: its own end,
    /// or a pending one's moved by the wait (LLP 1003.001 D1).
    pub fn end_at(&self, now: f64) -> f64 {
        self.end_time() + self.wait(now)
    }

    /// When it starts moving if the frame at `now` starts it.
    pub fn start_at(&self, now: f64) -> f64 {
        self.start + self.wait(now)
    }

    fn wait(&self, now: f64) -> f64 {
        self.pending.map_or(0.0, |begin| (now - begin).max(0.0))
    }

    /// When the transition ends, on the clock. A spring's end is its settle
    /// time on the sample grid.
    pub fn end_time(&self) -> f64 {
        match &self.curve {
            Curve::Easing { duration, .. } => self.start + duration.max(0.0),
            Curve::Spring { settle, .. } => self.start + settle,
        }
    }
}

/// A host-owned blend between live style values, sampled in milliseconds. The
/// endpoints are progress values so style commits can change the values being
/// blended without restarting the transition.
#[derive(Debug)]
pub struct TransitionProgress {
    running: Running,
    easing_clock: Option<EasingClock>,
    origin_ms: f64,
    start_ms: f64,
    end_ms: f64,
}

impl TransitionProgress {
    /// Start a blend from `from` to `to` at `now_ms` under `declaration`, or interrupt
    /// `previous` with CSS Transitions 1 §3.1 shortening (LLP 1061 D7).
    /// `settle` maps spring `(displacement, speed)` in progress units to settle seconds.
    /// Returns `None` if the blend has nothing to play or ends by `now_ms`.
    pub fn retarget(
        declaration: &Transition,
        (from, to): (f64, f64),
        now_ms: f64,
        previous: Option<&Self>,
        settle: impl FnOnce(&SpringConfig, f64, f64) -> f64,
    ) -> Option<Self> {
        if !declaration.starts() {
            return None;
        }
        let (from, to) = (Value::scalar(from), Value::scalar(to));
        let (current, velocity, reversal) = match previous {
            Some(prev) => {
                let (sample, progress) = prev.sample_progress(now_ms);
                let reversal = if sample.done {
                    (sample.value, 1.0)
                } else {
                    prev.running.reversal(sample.value, to, || progress)
                };
                (sample.value, sample.velocity, reversal)
            }
            None => (from, Value::ZERO, (from, 1.0)),
        };
        if current == to
            && (velocity == Value::ZERO || !matches!(declaration.timing, TimingFunction::Spring(_)))
        {
            return None;
        }
        // A progress interpolates as opacity does. Springs run in local seconds;
        // retain the host's clock for the boundaries it schedules.
        let running = Running::start_with(
            declaration,
            Property::Opacity,
            (current, to),
            velocity,
            0.0,
            reversal,
            |config, displacement, velocity| settle(config, displacement.x, velocity.x),
        );
        let easing_clock = matches!(running.curve, Curve::Easing { .. })
            .then(|| EasingClock::new(declaration, reversal.1));
        let (start_offset_ms, end_offset_ms) = easing_clock.map_or_else(
            || {
                (
                    running.start * MS_PER_SECOND,
                    running.end_time() * MS_PER_SECOND,
                )
            },
            |clock| (clock.offset_ms(0.0), clock.offset_ms(clock.duration)),
        );
        let end_ms = now_ms + end_offset_ms;
        (end_ms > now_ms).then_some(Self {
            easing_clock,
            origin_ms: now_ms,
            start_ms: now_ms + start_offset_ms,
            end_ms,
            running,
        })
    }

    fn sample_progress(&self, now_ms: f64) -> (RunningSample, f64) {
        debug_assert!(self.running.pending.is_none() && self.running.clamp.is_none());
        if now_ms >= self.end_ms {
            return (running_sample(self.running.to, Value::ZERO, true), 1.0);
        }
        let elapsed_ms = now_ms - self.origin_ms;
        match &self.running.curve {
            Curve::Easing { easing, .. } => {
                let clock = self.easing_clock.expect("an eased blend has a clock");
                let elapsed = clock.elapsed(elapsed_ms);
                let duration = clock.duration * clock.shortening;
                if duration == 0.0 || now_ms < self.start_ms {
                    let p = easing.progress_from(0.0, true);
                    return (
                        running_sample(self.running.interpolate(p), Value::ZERO, false),
                        p,
                    );
                }
                let active_elapsed = (elapsed - clock.start()).clamp(0.0, duration);
                let progress = easing.progress_before_end(active_elapsed / duration, |fraction| {
                    fraction == 0.0 || clock.reached(elapsed, fraction)
                });
                let sample = self.running.sample_active_easing(
                    easing,
                    progress,
                    active_elapsed,
                    duration,
                    clock.units_per_second,
                );
                (sample, progress)
            }
            Curve::Spring {
                config, velocity, ..
            } => {
                if now_ms <= self.start_ms {
                    return (running_sample(self.running.from, *velocity, false), 0.0);
                }
                let elapsed_s = (elapsed_ms / MS_PER_SECOND - self.running.start).max(0.0);
                let (value, speed) = self.running.spring_sample(config, *velocity, elapsed_s);
                let progress = scalar_progress(self.running.from.x, self.running.to.x, value.x);
                (running_sample(value, speed, false), progress)
            }
        }
    }

    /// The blend's progress now.
    pub fn value(&self, now_ms: f64) -> f64 {
        self.sample_progress(now_ms).0.value.x
    }

    /// When the blend starts moving, in milliseconds on the host's clock.
    pub fn start_ms(&self) -> f64 {
        self.start_ms
    }

    /// When the blend lands, in milliseconds on the host's clock.
    pub fn end_ms(&self) -> f64 {
        self.end_ms
    }
}

const CLOCK_HZ: f64 = 1_000_000.0;
const MS_PER_SECOND: f64 = 1_000.0;

/// Paint samples use Blink's microsecond grid relative to the input event.
/// The authored offsets are converted before shortening so the grid does
/// not round a fractional delay or step deadline.
#[derive(Debug, Clone, Copy)]
struct EasingClock {
    units_per_second: f64,
    duration: f64,
    delay: f64,
    shortening: f64,
}

impl EasingClock {
    fn new(declaration: &Transition, shortening: f64) -> Self {
        let duration_us = declaration.duration * CLOCK_HZ;
        let delay_us = declaration.delay * CLOCK_HZ;
        let units_per_second = if (duration_us + delay_us.abs()).is_finite()
            && (duration_us == 0.0 || duration_us * shortening >= 0.5)
        {
            CLOCK_HZ
        } else {
            1.0
        };
        Self {
            units_per_second,
            duration: declaration.duration * units_per_second,
            delay: declaration.delay * units_per_second,
            shortening,
        }
    }

    fn elapsed(self, elapsed_ms: f64) -> f64 {
        if self.units_per_second == CLOCK_HZ {
            (elapsed_ms * (CLOCK_HZ / MS_PER_SECOND)).round()
        } else {
            elapsed_ms / MS_PER_SECOND
        }
    }

    fn start(self) -> f64 {
        self.deadline(0.0)
    }

    fn offset_ms(self, offset: f64) -> f64 {
        self.deadline(offset) / (self.units_per_second / MS_PER_SECOND)
    }

    fn deadline(self, offset: f64) -> f64 {
        if self.delay < 0.0 {
            (self.delay + offset) * self.shortening
        } else {
            self.delay + offset * self.shortening
        }
    }

    fn reached(self, elapsed: f64, fraction: f64) -> bool {
        let offset = self.duration * fraction;
        // Bound rounding in the fraction, conversion to clock units, scaling
        // and addition. Use both terms before they can cancel.
        let epsilon = 4.0 * f64::EPSILON;
        let error = self.start().abs() * epsilon + offset * (self.shortening * epsilon);
        self.deadline(offset) - elapsed <= error
    }
}

fn reversing_factor(progress: f64, shortening: f64) -> f64 {
    debug_assert!(shortening.is_finite() && (0.0..=1.0).contains(&shortening));
    let f = (progress * shortening + (1.0 - shortening))
        .abs()
        .clamp(0.0, 1.0);
    debug_assert!(f.is_finite());
    f
}

/// Sampled scalar progress, scaled against overflow; `1.0` on a zero span or nonfinite input.
fn scalar_progress(from: f64, to: f64, current: f64) -> f64 {
    let s = from.abs().max(to.abs());
    let p = (current / s - from / s) / (to / s - from / s);
    if p.is_finite() {
        p
    } else {
        1.0
    }
}

/// Seconds until a spring released at `displacement` with `velocity`
/// settles: the latest of its components' settle times on the sample grid.
/// For a `translate` whose box size is known, percentage components resolve
/// against the box so the rest test runs in points rather than percent.
fn settle_time(
    config: &SpringConfig,
    property: Property,
    displacement: Value,
    velocity: Value,
    box_size: Option<(f64, f64)>,
) -> f64 {
    if property == Property::Translate {
        if let Some((width, height)) = box_size {
            let axes = [
                (
                    displacement.x + displacement.z * (width / 100.0),
                    velocity.x + velocity.z * (width / 100.0),
                ),
                (
                    displacement.y + displacement.w * (height / 100.0),
                    velocity.y + velocity.w * (height / 100.0),
                ),
            ];
            return axes
                .into_iter()
                .filter(|&(d, v)| d != 0.0 || v != 0.0)
                .map(|(d, v)| config.settle_time(d, v))
                .fold(0.0, f64::max);
        }
    }
    let (d, v) = (displacement.components(), velocity.components());
    (0..4)
        .filter(|&i| d[i] != 0.0 || v[i] != 0.0)
        .map(|i| config.settle_time(d[i], v[i]))
        .fold(0.0, f64::max)
}

/// A spring's displacement and velocity per component at `t`. A component
/// neither displaced nor moving stays exactly zero, and costs nothing.
fn spring(config: &SpringConfig, displacement: Value, velocity: Value, t: f64) -> (Value, Value) {
    let (d, v) = (displacement.components(), velocity.components());
    let (mut moved, mut speed) = ([0.0; 4], [0.0; 4]);
    for i in 0..4 {
        if d[i] == 0.0 && v[i] == 0.0 {
            continue;
        }
        let s = config.sample(d[i], v[i], t);
        (moved[i], speed[i]) = (s.displacement, s.velocity);
    }
    let value = |c: [f64; 4]| Value::four(c[0], c[1], c[2], c[3]);
    (value(moved), value(speed))
}

#[cfg(test)]
mod tests;
