//! A press's authored timing on the Apple hosts (LLP 1061 D7 "Timing" item
//! 1). The node's style carries, for each edge and each property a press
//! moves, who times it (`press_timing`, from [`exact_kernel::motion::press_timing`]),
//! so the press needs no runner round trip. At each edge the presenter asks
//! [`track`] (`exact_press_track`, a pure call that needs no runtime) for the
//! property's [`Track`]: `exact_motion`'s [`TransitionProgress`], which
//! reverses an interrupted track as CSS Transitions 1 §3.1 says and carries a
//! spring's velocity, so that rule stays written once in Rust. The presenter
//! plays the track as Core Animation and keeps it for the next edge.
//!
//! A track Core Animation cannot play as one cubic Bézier goes to it as
//! keyframes joined straight ([`keyframes`]), with each jump as two
//! keyframes at one time, so a step lands at its own deadline.

use exact_kernel::motion::{press_timing, PressTiming, PRESS_PROPERTIES};
use exact_kernel::{NodeRef, StyleId};
use exact_motion::{
    Easing, LinearStop, SpringConfig, StepPosition, TimingFunction, Transition, TransitionProgress,
    TransitionProperty,
};
use std::fmt::Write as _;

/// A press property's track, which the presenter holds for the next edge.
#[derive(Debug)]
pub struct Track {
    progress: TransitionProgress,
    /// Its [`keyframes`], where it is not reported as one cubic.
    keyframes: Vec<[f64; 2]>,
}

/// Most numbers an item takes ([`encode`]): a `linear()` of the most stops
/// the wire carries, and its head.
pub const MAX_ITEM_NUMBERS: usize = 3 + 2 * exact_motion::easing::MAX_LINEAR_STOPS;

/// Most keyframes a track carries: a 240 Hz grid over ten seconds, and
/// coarser over a longer one.
const MAX_KEYFRAMES: usize = 2401;
/// The grid a curve that bends between its corners is sampled on.
const SAMPLE_RATE: f64 = exact_motion::spring::SAMPLE_RATE;

/// Append `"press_timing":[[down…],[up…]]` for a node that presses something
/// and writes a `transition`, on the node or in `:active`: for each edge,
/// going in then coming back, one entry per [`PRESS_PROPERTIES`] item. `0`
/// lands at once, `1` is the platform's, and an array is the written item
/// that times it ([`encode`]). With neither list written every press property
/// is the platform's, which the presenter takes when the key is absent.
pub(crate) fn push_timing(out: &mut String, first: &mut bool, node: &NodeRef<'_>) {
    let style = node.style;
    let written = style.mask.union(style.written);
    if !written.has(StyleId::Transition) && !written.has(StyleId::PressTransition) {
        return;
    }
    if !PRESS_PROPERTIES
        .iter()
        .any(|p| exact_kernel::motion::presses(style, *p))
    {
        return;
    }
    if !*first {
        out.push(',');
    }
    *first = false;
    out.push_str("\"press_timing\":[");
    for (e, down) in [true, false].into_iter().enumerate() {
        out.push_str(if e == 0 { "[" } else { ",[" });
        for (i, property) in PRESS_PROPERTIES.into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            match press_timing(style, property, down) {
                None => out.push('0'),
                Some(PressTiming::Platform) => out.push('1'),
                Some(PressTiming::Authored(t)) => {
                    let mut numbers = Vec::new();
                    encode(&t, &mut numbers);
                    out.push('[');
                    for (j, n) in numbers.iter().enumerate() {
                        if j > 0 {
                            out.push(',');
                        }
                        let _ = write!(out, "{n}");
                    }
                    out.push(']');
                }
            }
        }
        out.push(']');
    }
    out.push(']');
}

/// A transition item as `press_timing` carries it, its property left out:
/// its duration and delay in seconds, then its curve, `0, x1, y1, x2, y2`
/// (`cubic-bezier()`, the named easings as theirs), `1, count, position`
/// (`steps()`, the position's index in [`StepPosition::ALL`]), `2, input,
/// output, …` (`linear()`'s stops) or `3, stiffness, damping, mass`
/// (`-exact-spring()`).
fn encode(t: &Transition, out: &mut Vec<f64>) {
    out.extend([t.duration, t.delay]);
    match &t.timing {
        TimingFunction::Easing(Easing::Steps { count, position }) => {
            let index = StepPosition::ALL.iter().position(|p| p == position);
            out.extend([
                1.,
                f64::from(*count),
                index.expect("a step position") as f64,
            ]);
        }
        TimingFunction::Easing(Easing::PiecewiseLinear(stops)) => {
            out.push(2.);
            out.extend(stops.iter().flat_map(|s| [s.input, s.output]));
        }
        TimingFunction::Easing(e) => {
            out.push(0.);
            out.extend(crate::host::svg_lower::bezier(e).expect("a cubic easing"));
        }
        TimingFunction::Spring(c) => out.extend([3., c.stiffness, c.damping, c.mass]),
    }
}

/// [`encode`]'s numbers back, or `None` for any that do not make a valid item.
fn decode(numbers: &[f64]) -> Option<Transition> {
    let (&[duration, delay, kind], rest) = numbers.split_first_chunk::<3>()?;
    // A whole number from 0 to `max`.
    let whole = |n: f64, max: f64| (n.fract() == 0. && (0. ..=max).contains(&n)).then_some(n);
    let timing = match (whole(kind, 3.)? as u8, rest) {
        (0, &[x1, y1, x2, y2]) => TimingFunction::Easing(Easing::CubicBezier { x1, y1, x2, y2 }),
        (1, &[count, position]) => TimingFunction::Easing(Easing::Steps {
            count: whole(count, f64::from(u16::MAX))? as u16,
            position: StepPosition::from_wire(whole(position, 3.)? as u8)?,
        }),
        (2, stops) => {
            let (pairs, []) = stops.as_chunks::<2>() else {
                return None;
            };
            TimingFunction::Easing(Easing::PiecewiseLinear(
                pairs
                    .iter()
                    .map(|&[input, output]| LinearStop { input, output })
                    .collect(),
            ))
        }
        (3, &[stiffness, damping, mass]) => TimingFunction::Spring(SpringConfig {
            stiffness,
            damping,
            mass,
        }),
        _ => return None,
    };
    let t = Transition {
        property: TransitionProperty::All,
        duration,
        delay,
        timing,
    };
    t.validate().is_ok().then_some(t)
}

/// How a track moves, as `exact_press_track` reports it (`ExactPressTrack`
/// in exact.h). Progress is 0 at rest and 1 pressed.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct TrackOut {
    /// Seconds from the edge until it starts moving (negative: partway at
    /// the edge).
    pub delay: f64,
    /// Seconds from there to its end.
    pub duration: f64,
    /// Its progress where its cubic begins, which shows through a delay; for
    /// keyframes, the first's.
    pub from: f64,
    /// Its progress at its end.
    pub to: f64,
    /// Its curve from `from` to `to` when `keyframes` is 0.
    pub bezier: [f64; 4],
    /// Else how many keyframes [`keyframes_of`] gives.
    pub keyframes: u32,
}

/// The track of a press edge for `PRESS_PROPERTIES[property]` under
/// `transition` ([`encode`]'s numbers), toward progress `to` (1 pressed, 0 at
/// rest) at `now` seconds on the host's clock: from where `previous`, the
/// track it interrupts, is then, else from `shown`. `distance` is how far one
/// unit of progress moves the property in its own units, which a spring
/// settles against. `None` when nothing moves: it lands at once.
///
/// A cubic Bézier that takes time is reported as itself, from the value it
/// starts at, which is also what shows through a positive delay. Any other
/// curve goes as [`keyframes`].
pub fn track(
    property: u32,
    transition: &[f64],
    previous: Option<&Track>,
    (shown, to): (f64, f64),
    now: f64,
    distance: f64,
) -> Option<(Track, TrackOut)> {
    debug_assert!(to == 0. || to == 1., "a press edge goes to rest or pressed");
    if !(shown.is_finite() && now.is_finite() && (to == 0. || to == 1.)) {
        return None;
    }
    let property = *PRESS_PROPERTIES.get(property as usize)?;
    let declaration = decode(transition)?.governing(property);
    let units = if distance.is_finite() && distance > 0. {
        distance
    } else {
        1.
    };
    let now_ms = now * 1000.;
    // Where the track begins: what the one it interrupts shows now, as
    // `TransitionProgress::retarget` takes it.
    let current = previous.map_or(shown, |p| p.progress.value(now_ms));
    let progress = TransitionProgress::retarget(
        &declaration,
        (shown, to),
        now_ms,
        previous.map(|p| &p.progress),
        |config, displacement, speed| config.settle_time(displacement * units, speed * units),
    )?;
    let (start, end) = (progress.start_ms(), progress.end_ms());
    debug_assert!(end > now_ms && end >= start);
    let (delay, duration) = ((start - now_ms) / 1000., (end - start) / 1000.);
    let cubic = match &declaration.timing {
        TimingFunction::Easing(e) if end > start => crate::host::svg_lower::bezier(e),
        _ => None,
    };
    let (keyframes, out) = match cubic {
        Some(bezier) => (
            Vec::new(),
            TrackOut {
                delay,
                duration,
                from: progress.value(start),
                to,
                bezier,
                keyframes: 0,
            },
        ),
        None => {
            let keyframes = keyframes(&declaration, &progress, (current, to), now_ms);
            debug_assert!((2..=MAX_KEYFRAMES).contains(&keyframes.len()));
            debug_assert!(keyframes[0][0] == 0. && keyframes.is_sorted_by(|a, b| a[0] <= b[0]));
            let out = TrackOut {
                delay,
                duration,
                from: keyframes[0][1],
                to,
                bezier: [0.; 4],
                keyframes: keyframes.len() as u32,
            };
            (keyframes, out)
        }
    };
    Some((
        Track {
            progress,
            keyframes,
        },
        out,
    ))
}

/// `progress`, a track from `current` toward `to` that began at `now_ms`
/// (its edge), as keyframes `[seconds from the edge, progress]` that,
/// joined straight, play it: two keyframes at one time are a jump, the
/// later one what shows from then on. The first is at the edge and the last
/// at the end, which is `to`.
///
/// An easing's are its corners, exactly: where its delay ends, each
/// `steps()` riser and each `linear()` stop, between which it is straight
/// or flat; a step of no duration is one jump as its delay ends. A spring,
/// and an easing with more corners than [`MAX_KEYFRAMES`] holds, are
/// sampled on the [`SAMPLE_RATE`] grid.
fn keyframes(
    declaration: &Transition,
    progress: &TransitionProgress,
    (current, to): (f64, f64),
    now_ms: f64,
) -> Vec<[f64; 2]> {
    let (start, end) = (progress.start_ms(), progress.end_ms());
    let mut out: Vec<[f64; 2]> = Vec::new();
    let mut push = |ms: f64, value: f64| {
        let key = [(ms - now_ms) / 1000., value];
        if out.last() != Some(&key) {
            out.push(key);
        }
    };
    let span = end - start;
    let easing = match &declaration.timing {
        TimingFunction::Easing(easing) => Some(easing),
        TimingFunction::Spring(_) => None,
    };
    if span == 0. {
        // A step of no duration: one jump as its delay ends.
        let held = progress.value(now_ms);
        push(now_ms, held);
        push(end, held);
        push(end, to);
    } else if let Some((easing, corners)) = easing.and_then(|e| Some((e, corners(e)?))) {
        // Its value at input `x`, with CSS Easing 1's before flag.
        let at = |x: f64, before: bool| current + (to - current) * easing.progress_from(x, before);
        push(
            now_ms,
            if now_ms < start {
                at(0., true)
            } else {
                at((now_ms - start) / span, false)
            },
        );
        for (i, &x) in corners.iter().enumerate() {
            let ms = start + x * span;
            if ms <= now_ms {
                continue;
            }
            // The value it reaches here from the corner before: a step's
            // below its riser, else the end of the straight line between.
            let before = match (easing, i.checked_sub(1).map(|p| corners[p])) {
                (Easing::PiecewiseLinear(_), Some(p)) => {
                    2. * at((p + x) / 2., false) - at(p, false)
                }
                _ => at(x, true),
            };
            push(ms, before);
            push(ms, if x == 1. { to } else { at(x, false) });
        }
    } else {
        // What shows through a delay, then the curve from where it starts.
        let moving = start.max(now_ms);
        push(now_ms, progress.value(now_ms));
        push(moving, progress.value(now_ms));
        let steps = ((end - moving) / 1000. * SAMPLE_RATE)
            .ceil()
            .clamp(1., (MAX_KEYFRAMES - 3) as f64);
        for i in 0..steps as usize {
            let ms = moving + (end - moving) * i as f64 / steps;
            push(ms, progress.value(ms));
        }
        push(end, to);
    }
    out
}

/// Where `easing` jumps or bends, ascending in its input from 0 to 1, both
/// ends included: `steps()`'s risers and `linear()`'s stops. `None` for a
/// curve that bends between them (a cubic), or more than [`MAX_KEYFRAMES`]
/// holds.
fn corners(easing: &Easing) -> Option<Vec<f64>> {
    let inner: Vec<f64> = match easing {
        Easing::Steps { count, .. } => {
            // Two keyframes a riser, and the edge's.
            if 2 * (usize::from(*count) + 1) + 1 > MAX_KEYFRAMES {
                return None;
            }
            (1..*count)
                .map(|k| f64::from(k) / f64::from(*count))
                .collect()
        }
        Easing::PiecewiseLinear(stops) => {
            let mut inputs: Vec<f64> = stops
                .iter()
                .map(|s| s.input)
                .filter(|x| *x > 0. && *x < 1.)
                .collect();
            inputs.dedup();
            inputs
        }
        _ => return None,
    };
    Some([0.].into_iter().chain(inner).chain([1.]).collect())
}

/// `track`'s keyframes into `times` (seconds from its edge) and `values`
/// (progress), as many as both hold.
pub fn keyframes_of(track: &Track, times: &mut [f64], values: &mut [f64]) {
    for (key, (t, v)) in track.keyframes.iter().zip(times.iter_mut().zip(values)) {
        (*t, *v) = (key[0], key[1]);
    }
}

/// Export the press's tracks from the application's static archive: pure
/// calls, made on the main thread at a touch, which never wait on the
/// runtime's owner (LLP 1061 D2: nothing waits on the runner).
#[macro_export]
macro_rules! press_exports {
    () => {
        /// A press edge's track for one property. See `exact_press_track` in exact.h.
        /// # Safety
        /// `transition` holds `count` aligned doubles; `previous` is null or a
        /// live track; `out` is valid for one write.
        #[no_mangle]
        pub unsafe extern "C" fn exact_press_track(
            property: u32,
            transition: *const f64,
            count: usize,
            previous: *const ::std::ffi::c_void,
            shown: f64,
            to: f64,
            now: f64,
            distance: f64,
            out: *mut $crate::press::TrackOut,
        ) -> *mut ::std::ffi::c_void {
            if transition.is_null() || out.is_null() || count > $crate::press::MAX_ITEM_NUMBERS {
                return ::std::ptr::null_mut();
            }
            // SAFETY: the caller supplies `count` readable, aligned doubles.
            let transition = unsafe { ::std::slice::from_raw_parts(transition, count) };
            // SAFETY: a non-null track is live and borrowed for this call.
            let previous = unsafe { previous.cast::<$crate::press::Track>().as_ref() };
            match $crate::press::track(property, transition, previous, (shown, to), now, distance) {
                Some((track, how)) => {
                    // SAFETY: the caller supplies `out`, valid for one write.
                    unsafe { out.write(how) };
                    Box::into_raw(Box::new(track)).cast()
                }
                None => ::std::ptr::null_mut(),
            }
        }
        /// A track's keyframes. See `exact_press_track_keyframes` in exact.h.
        /// # Safety
        /// `track` is a live track; `times` and `values` are each valid for
        /// `count` writes.
        #[no_mangle]
        pub unsafe extern "C" fn exact_press_track_keyframes(
            track: *const ::std::ffi::c_void,
            times: *mut f64,
            values: *mut f64,
            count: usize,
        ) {
            if times.is_null() || values.is_null() || count == 0 {
                return;
            }
            // SAFETY: a non-null track is live and borrowed for this call.
            let Some(track) = (unsafe { track.cast::<$crate::press::Track>().as_ref() }) else {
                return;
            };
            // SAFETY: the caller supplies `count` writable, aligned doubles in each.
            let (times, values) = unsafe {
                (
                    ::std::slice::from_raw_parts_mut(times, count),
                    ::std::slice::from_raw_parts_mut(values, count),
                )
            };
            $crate::press::keyframes_of(track, times, values);
        }
        /// Release a track.
        /// # Safety
        /// `track` is null or a live pointer from exact_press_track, consumed once.
        #[no_mangle]
        pub unsafe extern "C" fn exact_press_track_free(track: *mut ::std::ffi::c_void) {
            if !track.is_null() {
                // SAFETY: exact_press_track allocated this Box and the caller transfers ownership.
                drop(unsafe { Box::from_raw(track.cast::<$crate::press::Track>()) });
            }
        }
    };
}

#[cfg(test)]
#[path = "press_tests.rs"]
mod tests;
