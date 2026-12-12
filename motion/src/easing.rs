//! CSS easing functions.
//!
//! @ref LLP 1002 §2; CSS Easing Functions Level 1 (`<easing-function>`)
//!
//! Every curve here is CSS's, with CSS's output: `linear`, the four keyword
//! cubic Béziers, `cubic-bezier()`, `steps()`, and `linear()`. The browser is
//! the oracle: `tests/easing.rs` pins outputs to the values a browser computes
//! for the same inputs. Nothing here is a Reanimated or UIKit curve.

use exact_num::Piece;

/// Where `steps()` places its jumps (CSS `<step-position>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StepPosition {
    /// `jump-start` / `start`: the first jump happens at input 0.
    JumpStart,
    /// `jump-end` / `end` (the default): the last jump happens at input 1.
    #[default]
    JumpEnd,
    /// `jump-none`: no jump at either end; `count - 1` jumps.
    JumpNone,
    /// `jump-both`: a jump at both ends; `count + 1` jumps.
    JumpBoth,
}

impl StepPosition {
    /// Every position, in wire order.
    pub const ALL: [StepPosition; 4] = [
        StepPosition::JumpStart,
        StepPosition::JumpEnd,
        StepPosition::JumpNone,
        StepPosition::JumpBoth,
    ];

    /// From the wire discriminant.
    pub fn from_wire(value: u8) -> Option<StepPosition> {
        StepPosition::ALL.get(value as usize).copied()
    }

    /// The CSS keyword.
    pub fn name(self) -> &'static str {
        match self {
            StepPosition::JumpStart => "jump-start",
            StepPosition::JumpEnd => "jump-end",
            StepPosition::JumpNone => "jump-none",
            StepPosition::JumpBoth => "jump-both",
        }
    }
}

/// One stop of a `linear()` easing: input progress → output progress.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearStop {
    /// Input progress, `[0, 1]`, nondecreasing across the list.
    pub input: f64,
    /// Output progress at that input.
    pub output: f64,
}

/// Most stops a `linear()` easing may carry on the wire.
pub const MAX_LINEAR_STOPS: usize = 64;

/// A CSS `<easing-function>`.
#[derive(Debug, Clone, PartialEq)]
pub enum Easing {
    /// `linear`.
    Linear,
    /// `ease` = `cubic-bezier(0.25, 0.1, 0.25, 1)`.
    Ease,
    /// `ease-in` = `cubic-bezier(0.42, 0, 1, 1)`.
    EaseIn,
    /// `ease-out` = `cubic-bezier(0, 0, 0.58, 1)`.
    EaseOut,
    /// `ease-in-out` = `cubic-bezier(0.42, 0, 0.58, 1)`.
    EaseInOut,
    /// `cubic-bezier(x1, y1, x2, y2)`; `x1`, `x2` in `[0, 1]`.
    CubicBezier {
        /// First control point, input axis.
        x1: f64,
        /// First control point, output axis.
        y1: f64,
        /// Second control point, input axis.
        x2: f64,
        /// Second control point, output axis.
        y2: f64,
    },
    /// `steps(count, position)`.
    Steps {
        /// Number of intervals; at least one (two for `jump-none`).
        count: u16,
        /// Where the jumps fall.
        position: StepPosition,
    },
    /// `linear(<stop>, …)`: piecewise-linear through the stops.
    PiecewiseLinear(Vec<LinearStop>),
}

/// Why an easing was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EasingError {
    /// A control point or stop was infinite or NaN.
    NonFinite,
    /// A `cubic-bezier` `x` control point lay outside `[0, 1]`.
    ControlPointOutOfRange,
    /// `steps(0, …)`.
    ZeroSteps,
    /// `steps(1, jump-none)` has no interval to jump across.
    JumpNoneNeedsTwoSteps,
    /// `linear()` needs at least two stops.
    TooFewStops,
    /// `linear()` stops must have nondecreasing inputs.
    StopsNotSorted,
    /// A `linear()` stop input lay outside `[0, 1]`.
    StopOutOfRange,
    /// More `linear()` stops than the wire carries.
    TooManyStops,
}

impl std::fmt::Display for EasingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EasingError::NonFinite => f.write_str("an easing's numbers are finite"),
            EasingError::ControlPointOutOfRange => {
                f.write_str("a `cubic-bezier()` control point's x is from 0 to 1")
            }
            EasingError::ZeroSteps => f.write_str("`steps()` takes at least one step"),
            EasingError::JumpNoneNeedsTwoSteps => {
                f.write_str("`steps()` with `jump-none` takes at least two steps")
            }
            EasingError::TooFewStops => f.write_str("`linear()` takes at least two stops"),
            EasingError::StopsNotSorted => {
                f.write_str("the positions of `linear()` stops do not decrease")
            }
            EasingError::StopOutOfRange => {
                f.write_str("a `linear()` stop's position is from 0% to 100%")
            }
            EasingError::TooManyStops => {
                write!(f, "`linear()` takes at most {MAX_LINEAR_STOPS} stops")
            }
        }
    }
}

/// The least stretch of progress over which a value may move its change
/// ([`crate::Animation::jumps`]), times how many durations a play's delay
/// and active duration span together, at least 1. A reader that carries a
/// play's times and keyframe offsets as `f32`s computes a progress within
/// 2⁻²¹ of the engine's for each duration so spanned, which in a stretch
/// this wide moves the value by at most 2⁻¹¹ of its change. Its easing
/// takes the other 2⁻¹¹. It solves a curve for its input as the engine
/// does, to within 10⁻⁷, from control points rounded to `f32`s: the two
/// inputs are within 2⁻²¹. A `linear()` whose stops, so rounded, would
/// stray further has no stretch ([`Easing::narrowest`]). So the reader's
/// value is within 2⁻¹⁰ of each change of the engine's: inside the 10⁻³ it
/// keeps to the engine (LLP 1057.003 D5).
pub(crate) const JUMP_WIDTH: f64 = 1.0 / 1024.0;

impl Easing {
    /// The narrowest stretch of its input over which its output would move
    /// by 1, at most 1: the reciprocal of its steepest slope. 0 for a step
    /// easing, and for a curve whose input stands still where its output
    /// moves (`cubic-bezier(1, 0, 0, 1)` at its middle). For `linear()`, the
    /// least of two stops' spacing over the change in output between them,
    /// among its stops and among them rounded to `f32`s, as a reader
    /// receives them. It is 0 where the rounded stops' output strays from
    /// theirs by more than half of [`JUMP_WIDTH`]: beyond the outer stops
    /// the line through them goes on, and a rounding that turns the line
    /// moves its output more the further it goes.
    pub fn narrowest(&self) -> f64 {
        match self {
            Easing::Steps { .. } => 0.0,
            Easing::PiecewiseLinear(stops) => {
                let wire: Vec<LinearStop> = (stops.iter())
                    .map(|s| LinearStop {
                        input: f64::from(s.input as f32),
                        output: f64::from(s.output as f32),
                    })
                    .collect();
                let narrowest = stretch(stops).min(stretch(&wire));
                // Where neither jumps (`narrowest` is not 0), both are lines
                // between and beyond their inputs: they differ most at an
                // input of either, or at 0 or 1.
                let strays = (stops.iter().chain(&wire).map(|s| s.input))
                    .chain([0.0, 1.0])
                    .any(|x| {
                        let reached = |stop| x >= stop;
                        (piecewise(stops, x, reached) - piecewise(&wire, x, reached)).abs()
                            > JUMP_WIDTH / 2.0
                    });
                if strays {
                    0.0
                } else {
                    narrowest
                }
            }
            _ => self.curve().map_or(1.0, |c| (1.0 / steepest(c)).min(1.0)),
        }
    }

    /// A cubic Bézier's control points, `[x1, y1, x2, y2]`, the keywords'
    /// as CSS Easing 1 §2.3.1 names them; `None` for any other easing.
    fn curve(&self) -> Option<[f64; 4]> {
        Some(match self {
            Easing::Ease => [0.25, 0.1, 0.25, 1.0],
            Easing::EaseIn => [0.42, 0.0, 1.0, 1.0],
            Easing::EaseOut => [0.0, 0.0, 0.58, 1.0],
            Easing::EaseInOut => [0.42, 0.0, 0.58, 1.0],
            Easing::CubicBezier { x1, y1, x2, y2 } => [*x1, *y1, *x2, *y2],
            Easing::Linear | Easing::Steps { .. } | Easing::PiecewiseLinear(_) => return None,
        })
    }

    /// Check every rule the evaluator relies on. Validated once, at the
    /// boundary; after that `progress` may assume the shape.
    pub fn validate(&self) -> Result<(), EasingError> {
        match self {
            Easing::Linear
            | Easing::Ease
            | Easing::EaseIn
            | Easing::EaseOut
            | Easing::EaseInOut => Ok(()),
            Easing::CubicBezier { x1, y1, x2, y2 } => {
                if ![*x1, *y1, *x2, *y2].iter().all(|v| v.is_finite()) {
                    return Err(EasingError::NonFinite);
                }
                if !(0.0..=1.0).contains(x1) || !(0.0..=1.0).contains(x2) {
                    return Err(EasingError::ControlPointOutOfRange);
                }
                Ok(())
            }
            Easing::Steps { count, position } => {
                if *count == 0 {
                    return Err(EasingError::ZeroSteps);
                }
                if *count == 1 && *position == StepPosition::JumpNone {
                    return Err(EasingError::JumpNoneNeedsTwoSteps);
                }
                Ok(())
            }
            Easing::PiecewiseLinear(stops) => {
                if stops.len() < 2 {
                    return Err(EasingError::TooFewStops);
                }
                if stops.len() > MAX_LINEAR_STOPS {
                    return Err(EasingError::TooManyStops);
                }
                let mut last = 0.0;
                for stop in stops {
                    if !stop.input.is_finite() || !stop.output.is_finite() {
                        return Err(EasingError::NonFinite);
                    }
                    if !(0.0..=1.0).contains(&stop.input) {
                        return Err(EasingError::StopOutOfRange);
                    }
                    if stop.input < last {
                        return Err(EasingError::StopsNotSorted);
                    }
                    last = stop.input;
                }
                Ok(())
            }
        }
    }

    /// Whether every number in the easing is finite.
    pub fn is_finite(&self) -> bool {
        !matches!(self.validate(), Err(EasingError::NonFinite))
    }

    /// The CSS text: `ease-in`, `cubic-bezier(0.4,0,0.2,1)`, `steps(4,jump-end)`,
    /// `linear(0 0%,1 100%)`. Numbers print as the f32 the wire carries.
    pub fn css(&self) -> String {
        let mut out = String::new();
        match self {
            Easing::Linear => out.push_str("linear"),
            Easing::Ease => out.push_str("ease"),
            Easing::EaseIn => out.push_str("ease-in"),
            Easing::EaseOut => out.push_str("ease-out"),
            Easing::EaseInOut => out.push_str("ease-in-out"),
            Easing::CubicBezier { x1, y1, x2, y2 } => {
                out.push_str("cubic-bezier(");
                for (i, v) in [x1, y1, x2, y2].into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    css_number(&mut out, *v);
                }
                out.push(')');
            }
            Easing::Steps { count, position } => {
                out.push_str("steps(");
                (*count as i64).push_to(&mut out);
                out.push_str(match position {
                    StepPosition::JumpStart => ",jump-start)",
                    StepPosition::JumpEnd => ",jump-end)",
                    StepPosition::JumpNone => ",jump-none)",
                    StepPosition::JumpBoth => ",jump-both)",
                });
            }
            Easing::PiecewiseLinear(stops) => {
                out.push_str("linear(");
                for (i, s) in stops.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    css_number(&mut out, s.output);
                    out.push(' ');
                    css_number(&mut out, s.input * 100.0);
                    out.push('%');
                }
                out.push(')');
            }
        }
        out
    }

    /// Output progress at `input` (clamped to `[0, 1]`).
    pub fn progress(&self, input: f64) -> f64 {
        self.progress_from(input, false)
    }

    /// Sample during the active interval. Compare discontinuities against
    /// their deadlines because the input ratio can round across them.
    pub(crate) fn progress_before_end(&self, input: f64, reached: impl Fn(f64) -> bool) -> f64 {
        debug_assert!((0.0..=1.0).contains(&input));
        if let Self::PiecewiseLinear(stops) = self {
            return piecewise(stops, input, reached);
        }
        let Self::Steps { count, position } = *self else {
            return self.progress(input);
        };
        let count = f64::from(count);
        let candidate = (input * count).ceil();
        let step = if reached(candidate / count) {
            candidate
        } else {
            candidate - 1.0
        };
        step_output(count, position, step.min(count - 1.0))
    }

    /// [`Easing::progress`] with CSS Easing 1 §3.2's before flag: when set, a
    /// step easing at one of its jumps takes the step below it.
    pub fn progress_from(&self, input: f64, before: bool) -> f64 {
        let x = input.clamp(0.0, 1.0);
        match self {
            Easing::Linear => x,
            Easing::Steps { count, position } => steps(*count, *position, x, before),
            Easing::PiecewiseLinear(stops) => piecewise(stops, x, |stop| x >= stop),
            Easing::Ease
            | Easing::EaseIn
            | Easing::EaseOut
            | Easing::EaseInOut
            | Easing::CubicBezier { .. } => {
                let [x1, y1, x2, y2] = self.curve().expect("a cubic Bézier has control points");
                bezier(x1, y1, x2, y2, x)
            }
        }
    }
}

/// A number as CSS text at the wire's f32 precision: `24`, not `24.0`; `0.5`.
pub(crate) fn css_number(out: &mut String, n: f64) {
    let n = n as f32;
    if n.fract() == 0.0 && n.abs() < 1e9 {
        (n as i64).push_to(out);
    } else {
        exact_num::Shortest32(n).push_to(out);
    }
}

/// A cubic Bézier from (0,0) through the two control points to (1,1),
/// evaluated as a function of the input axis (CSS Easing §2.3.1).
fn bezier(x1: f64, y1: f64, x2: f64, y2: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let t = solve_bezier_t(x1, x2, x);
    bezier_axis(y1, y2, t)
}

/// The steepest slope of a cubic Bézier easing, the greatest |dy/dx| along
/// it; infinite where its input stands still while its output moves. Over
/// the curve's parameter both derivatives are quadratics, so the slope is a
/// ratio of two. A root they share at an end cancels, and the ratio's
/// extremes are at the ends or where its own derivative is 0, whose
/// numerator is a quadratic too.
fn steepest([x1, y1, x2, y2]: [f64; 4]) -> f64 {
    debug_assert!((0.0..=1.0).contains(&x1) && (0.0..=1.0).contains(&x2));
    // With x1 and x2 in [0, 1] the input never falls. Between the ends it
    // stands still only where (x2 - x1)² = x1·(1 - x2): x1 = 1 and x2 = 0,
    // at the middle.
    if x1 == 1.0 && x2 == 0.0 {
        return f64::INFINITY;
    }
    // A third of each derivative, as Bernstein coefficients of degree `n`.
    let (mut dx, mut dy, mut n) = ([x1, x2 - x1, 1.0 - x2], [y1, y2 - y1, 1.0 - y2], 2);
    // An end where the input stands still: the output must too, and their
    // root there cancels. Each pass lowers the degree.
    while n > 0 && (dx[0] == 0.0 || dx[n] == 0.0) {
        let start = dx[0] == 0.0;
        if dy[if start { 0 } else { n }] != 0.0 {
            return f64::INFINITY;
        }
        let k = n as f64;
        for c in [&mut dx, &mut dy] {
            for i in 0..n {
                // Divided by t, or by 1 - t: degree n - 1's coefficients.
                c[i] = match start {
                    true => c[i + 1] * k / (i + 1) as f64,
                    false => c[i] * k / (n - i) as f64,
                };
            }
            c[n] = 0.0;
        }
        n -= 1;
    }
    debug_assert!(dx[0] > 0.0 && dx[n] > 0.0, "the input climbs at both ends");
    // In Bernstein form, which is exact at the ends, where the power form's
    // sums can cancel to the wrong sign.
    let bernstein = |b: [f64; 3], t: f64| {
        let s = 1.0 - t;
        match n {
            2 => s * s * b[0] + 2.0 * s * t * b[1] + t * t * b[2],
            1 => s * b[0] + t * b[1],
            _ => b[0],
        }
    };
    let slope = |t: f64| {
        let input = bernstein(dx, t);
        // An input that climbs too slowly for an `f64` to show it.
        if input <= 0.0 {
            return f64::INFINITY;
        }
        bernstein(dy, t).abs() / input
    };
    let power = |b: [f64; 3]| match n {
        2 => [b[2] - 2.0 * b[1] + b[0], 2.0 * (b[1] - b[0]), b[0]],
        1 => [0.0, b[1] - b[0], b[0]],
        _ => [0.0, 0.0, b[0]],
    };
    let ([a, b, c], [d, e, f]) = (power(dy), power(dx));
    // Where the slope turns: its derivative's numerator, Y'·X - Y·X' for
    // the output's quadratic Y and the input's X, whose cubic terms cancel.
    let (q2, q1, q0) = (a * e - b * d, 2.0 * (a * f - c * d), b * f - c * e);
    let turns = if q2 == 0.0 {
        [(q1 != 0.0).then(|| -q0 / q1), None]
    } else {
        let discriminant = q1 * q1 - 4.0 * q2 * q0;
        if discriminant < 0.0 {
            [None, None]
        } else {
            // Both roots without cancellation: q adds the root's term of
            // -q1's sign to -q1, and the roots are q / q2 and q0 / q.
            let q = -0.5 * (q1 + q1.signum() * discriminant.sqrt());
            [Some(q / q2), (q != 0.0).then(|| q0 / q)]
        }
    };
    (turns.into_iter().flatten())
        .filter(|t| (0.0..=1.0).contains(t))
        .map(slope)
        .fold(slope(0.0).max(slope(1.0)), f64::max)
}

/// The narrowest spacing of two `linear()` stops divided by the change in
/// output between them, at most 1; 0 where two at one input differ.
fn stretch(stops: &[LinearStop]) -> f64 {
    (stops.windows(2))
        .filter(|w| w[0].output != w[1].output)
        .map(|w| (w[1].input - w[0].input) / (w[1].output - w[0].output).abs())
        .fold(1.0, f64::min)
}

fn bezier_axis(c1: f64, c2: f64, t: f64) -> f64 {
    let inverse = 1.0 - t;
    3.0 * inverse * inverse * t * c1 + 3.0 * inverse * t * t * c2 + t * t * t
}

fn bezier_axis_derivative(c1: f64, c2: f64, t: f64) -> f64 {
    let inverse = 1.0 - t;
    3.0 * inverse * inverse * c1 + 6.0 * inverse * t * (c2 - c1) + 3.0 * t * t * (1.0 - c2)
}

/// Newton's method with a bisection fallback, the way browsers solve it. With
/// `x1`, `x2` in `[0, 1]` the input axis is monotonic, so the root is unique.
fn solve_bezier_t(x1: f64, x2: f64, x: f64) -> f64 {
    const EPSILON: f64 = 1e-7;
    let mut t = x;
    for _ in 0..8 {
        let error = bezier_axis(x1, x2, t) - x;
        if error.abs() < EPSILON {
            return t;
        }
        let slope = bezier_axis_derivative(x1, x2, t);
        if slope.abs() < 1e-6 {
            break;
        }
        t -= error / slope;
    }
    let (mut low, mut high) = (0.0, 1.0);
    t = x;
    for _ in 0..64 {
        if high - low <= EPSILON {
            break;
        }
        if bezier_axis(x1, x2, t) < x {
            low = t;
        } else {
            high = t;
        }
        t = (low + high) * 0.5;
    }
    t
}

/// CSS Easing §2.3.2, the step-easing output procedure.
fn steps(count: u16, position: StepPosition, x: f64, before: bool) -> f64 {
    let count = f64::from(count);
    let input = x * count;
    let mut current = input.floor();
    if before && input.fract() == 0.0 {
        current -= 1.0;
    }
    step_output(count, position, current)
}

fn step_output(count: f64, position: StepPosition, mut current: f64) -> f64 {
    if matches!(position, StepPosition::JumpStart | StepPosition::JumpBoth) {
        current += 1.0;
    }
    let jumps = match position {
        StepPosition::JumpStart | StepPosition::JumpEnd => count,
        StepPosition::JumpNone => count - 1.0,
        StepPosition::JumpBoth => count + 1.0,
    };
    current.clamp(0.0, jumps) / jumps
}

/// CSS Easing 2 §2.1.2's `linear()` output (Editor's Draft, 2026-02-23): at
/// a stop's input, the last stop there; before the first stop or past the
/// last, the line through the two outermost stops, extrapolated; between,
/// the last stop below `x` to the first above it.
///
/// One case follows Chrome (155) instead of the draft, because the web host
/// plays the browser's: before the first stop, when the first two share an
/// input, Chrome holds the second's output where the draft says the first's.
fn piecewise(stops: &[LinearStop], x: f64, reached: impl Fn(f64) -> bool) -> f64 {
    let Some(first) = stops.first() else {
        return x;
    };
    if stops.len() == 1 {
        return first.output;
    }
    let next = stops.partition_point(|stop| reached(stop.input));
    let (a, b, x) = match next {
        0 => (stops[0], stops[1], x.min(first.input)),
        n if n == stops.len() => (stops[n - 2], stops[n - 1], x.max(stops[n - 1].input)),
        n => {
            let (a, b) = (stops[n - 1], stops[n]);
            (a, b, x.clamp(a.input, b.input))
        }
    };
    if a.input == b.input || x == b.input {
        return b.output;
    }
    if x == a.input {
        return a.output;
    }
    a.output + (b.output - a.output) * (x - a.input) / (b.input - a.input)
}
