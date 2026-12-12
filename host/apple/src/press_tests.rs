//! LLP 1061 D7 "Timing" on the Apple hosts: the style carries who times each
//! press property at each edge, and a track goes in on `:active`'s list,
//! comes back on the node's, and reverses as CSS Transitions 1 §3.1 says.
use super::*;
use crate::host::Host;
use exact_kernel::MonospaceMeasurer;
use exact_plan::Value;
use exact_runner::{DataError, DataSource};

#[derive(Clone, Default)]
struct NoData;
impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

/// Each `testId`'s `press_timing` in the boot batch, `None` where absent.
fn timings(app: &str, ids: &[&str]) -> Vec<Option<serde_json::Value>> {
    let plan = contract::compile(app).unwrap().encode();
    let (host, boot) = Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        390.,
        844.,
    )
    .unwrap();
    let boot: serde_json::Value = serde_json::from_str(&boot).unwrap();
    let kernel = host.runner().kernel();
    ids.iter()
        .map(|test_id| {
            let id = kernel
                .node_by_key(kernel.find_by_test_id(test_id)[0])
                .unwrap()
                .id;
            let op = boot["ops"]
                .as_array()
                .unwrap()
                .iter()
                .find(|op| op["id"] == id && op["style"].is_object());
            op.and_then(|op| op["style"].get("press_timing").cloned())
        })
        .collect()
}

const PRESS: &str = r#"style Press
  transition = "translate 280ms cubic-bezier(0.34, 1.56, 0.64, 1)"
  :active
    translate = "0px 5px"
    transition = "translate 60ms ease-out"

style InOnly
  :active
    translate = "0px 5px"
    opacity = 0.5
    transition = "translate 60ms ease-out"

style Untimed
  :active
    translate = "0px 5px"

component Repro
  state n = 0
  view
    main
      column class=Press testId="press" press=go
        text "Press me"
      column class=InOnly testId="in" press=go
        text "In"
      column class=Untimed testId="untimed" press=go
        text "Untimed"
  action go
    n = n + 1
"#;

#[test]
fn the_style_carries_each_edges_timing_and_leaves_an_untimed_press_to_the_platform() {
    let [press, in_only, untimed] = timings(PRESS, &["press", "in", "untimed"])
        .try_into()
        .unwrap();
    // background-color, color, opacity, translate, scale; going in, then coming back.
    assert_eq!(
        press.unwrap(),
        serde_json::json!([
            [0, 0, 0, [0.06, 0, 0, 0, 0, 0.58, 1], 0],
            [0, 0, 0, [0.28, 0, 0, 0.34, 1.56, 0.64, 1], 0]
        ])
    );
    // `:active`'s list leaves the opacity out going in, which lands at once;
    // with no list of the node's, both come back on the platform's.
    assert_eq!(
        in_only.unwrap(),
        serde_json::json!([[0, 0, 0, [0.06, 0, 0, 0, 0, 0.58, 1], 0], [0, 0, 1, 1, 0]])
    );
    assert_eq!(
        untimed, None,
        "no list written: the platform's, which the key's absence says"
    );
}

#[test]
fn every_curve_survives_the_style() {
    use exact_motion::Transitions;
    exact_motion::link_transitions();
    for css in [
        "translate 60ms ease-out 10ms",
        "translate 1s steps(4, jump-both)",
        "translate 200ms linear(0, 0.8 40%, 1)",
        "translate 0s -exact-spring(300, 20, 1) 50ms",
    ] {
        let item = Transitions::parse(css).unwrap().0.remove(0);
        let mut numbers = Vec::new();
        encode(&item, &mut numbers);
        let back = decode(&numbers).unwrap();
        // A named easing comes back as the cubic it names.
        let cubic = |t: TimingFunction| match t {
            TimingFunction::Easing(e) => crate::host::svg_lower::bezier(&e)
                .map_or(TimingFunction::Easing(e), |[x1, y1, x2, y2]| {
                    TimingFunction::Easing(Easing::CubicBezier { x1, y1, x2, y2 })
                }),
            spring => spring,
        };
        assert_eq!(
            (back.duration, back.delay, back.timing),
            (item.duration, item.delay, cubic(item.timing)),
            "{css}"
        );
    }
    for refused in [
        &[0.1, 0., 9.][..],
        &[0.1, 0., 1., 0., 1.],
        &[0.1, 0., 1., 2., 7.],
        &[-1., 0., 0., 0., 0., 1., 1.],
    ] {
        assert_eq!(decode(refused), None, "{refused:?}");
    }
}

const TRANSLATE: u32 = 3;
const SCALE: u32 = 4;

fn item(css: &str) -> Vec<f64> {
    exact_motion::link_transitions();
    let mut numbers = Vec::new();
    encode(
        &exact_motion::Transitions::parse(css).unwrap().0[0],
        &mut numbers,
    );
    numbers
}

#[test]
fn a_press_goes_in_on_one_timing_and_comes_back_on_another() {
    let (down_item, up_item) = (
        item("translate 60ms ease-out"),
        item("translate 280ms cubic-bezier(0.34, 1.56, 0.64, 1)"),
    );
    let (down, how) = track(TRANSLATE, &down_item, None, (0., 1.), 10., 5.).unwrap();
    assert_eq!(
        how,
        TrackOut {
            delay: 0.,
            duration: 0.06,
            from: 0.,
            to: 1.,
            bezier: [0., 0., 0.58, 1.],
            keyframes: 0
        }
    );
    // Released once it has gone all the way in: the release's whole curve.
    let (_, how) = track(TRANSLATE, &up_item, Some(&down), (1., 0.), 10.5, 5.).unwrap();
    assert_eq!(
        how,
        TrackOut {
            delay: 0.,
            duration: 0.28,
            from: 1.,
            to: 0.,
            bezier: [0.34, 1.56, 0.64, 1.],
            keyframes: 0
        }
    );
}

#[test]
fn a_release_partway_in_reverses_shortened_from_what_shows() {
    let (down_item, up_item) = (item("translate 60ms linear"), item("translate 280ms ease"));
    let (down, _) = track(TRANSLATE, &down_item, None, (0., 1.), 10., 5.).unwrap();
    // Halfway in on a linear curve: the release takes half its duration (§3.1).
    let (up, how) = track(TRANSLATE, &up_item, Some(&down), (0., 0.), 10.03, 5.).unwrap();
    assert!((how.from - 0.5).abs() < 1e-6, "{how:?}");
    assert!((how.duration - 0.14).abs() < 1e-6, "{how:?}");
    assert_eq!((how.to, how.bezier), (0., [0.25, 0.1, 0.25, 1.]));
    // Pressed again a quarter of the way back on its eased curve: shortened by its own factor again.
    let back = up.progress.value(10.03 * 1000. + 35.);
    let (_, again) = track(TRANSLATE, &down_item, Some(&up), (0., 1.), 10.065, 5.).unwrap();
    assert!((again.from - back).abs() < 1e-6, "{again:?} from {back}");
    assert!(again.duration < 0.06 && again.duration > 0., "{again:?}");
}

/// `track`'s keyframes, `[seconds from the edge, progress]`.
fn keys(track: &Track, how: &TrackOut) -> Vec<[f64; 2]> {
    let n = how.keyframes as usize;
    let (mut times, mut values) = (vec![0.; n], vec![0.; n]);
    keyframes_of(track, &mut times, &mut values);
    times.into_iter().zip(values).map(|(t, v)| [t, v]).collect()
}

/// Whether `got` is `want` within a nanosecond and a billionth of progress.
fn same(got: &[[f64; 2]], want: &[[f64; 2]]) -> bool {
    got.len() == want.len()
        && got
            .iter()
            .zip(want)
            .all(|(g, w)| (g[0] - w[0]).abs() < 1e-9 && (g[1] - w[1]).abs() < 1e-9)
}

#[test]
fn a_spring_is_sampled_and_ends_at_its_target() {
    let spring = item("scale 0s -exact-spring(400, 10, 1)");
    let (track_in, how) = track(SCALE, &spring, None, (0., 1.), 0., 0.03).unwrap();
    assert!(how.keyframes > 2 && how.duration > 0.1, "{how:?}");
    let keys = keys(&track_in, &how);
    assert_eq!(keys[0], [0., 0.]);
    assert_eq!(*keys.last().unwrap(), [how.duration, 1.]);
    assert!(
        keys.iter().any(|k| k[1] > 1.),
        "an underdamped spring overshoots"
    );
    assert!(keys
        .windows(2)
        .all(|w| w[1][0] - w[0][0] <= 1. / 240. + 1e-12));
}

#[test]
fn a_step_lands_at_its_deadline() {
    // No duration after a delay: at rest until the delay ends, then pressed,
    // with no keyframe between to start it early.
    let step = item("translate 0s linear 2s");
    let (landing, how) = track(TRANSLATE, &step, None, (0., 1.), 10., 5.).unwrap();
    assert_eq!(
        (how.delay, how.duration, how.from, how.to),
        (2., 0., 0., 1.)
    );
    assert!(
        same(&keys(&landing, &how), &[[0., 0.], [2., 0.], [2., 1.]]),
        "{:?}",
        keys(&landing, &how)
    );
    // Each riser is two keyframes at its own time.
    let steps = item("translate 200ms steps(4)");
    let (stepping, how) = track(TRANSLATE, &steps, None, (0., 1.), 10., 5.).unwrap();
    let risers = [0.05, 0.1, 0.15, 0.2]
        .iter()
        .enumerate()
        .flat_map(|(k, t)| [[*t, k as f64 / 4.], [*t, (k + 1) as f64 / 4.]]);
    let want: Vec<_> = [[0., 0.]].into_iter().chain(risers).collect();
    assert!(
        same(&keys(&stepping, &how), &want),
        "{:?}",
        keys(&stepping, &how)
    );
    // Released at 120 ms, where it shows a half: back in half the time
    // (§3.1), still stepping from what shows.
    let (back, how) = track(TRANSLATE, &steps, Some(&stepping), (0., 0.), 10.12, 5.).unwrap();
    let want = [
        [0., 0.5],
        [0.025, 0.5],
        [0.025, 0.375],
        [0.05, 0.375],
        [0.05, 0.25],
    ];
    assert!(
        same(&keys(&back, &how)[..5], &want),
        "{:?}",
        keys(&back, &how)
    );
    assert!((how.duration - 0.1).abs() < 1e-9, "{how:?}");
}

#[test]
fn what_shows_through_a_delay_is_where_the_curve_starts() {
    // A cubic that takes time holds where it starts through its delay.
    let late = item("translate 100ms ease-in 50ms");
    let (_, how) = track(TRANSLATE, &late, None, (0., 1.), 10., 5.).unwrap();
    assert_eq!(
        (how.from, how.to, how.bezier, how.keyframes),
        (0., 1., [0.42, 0., 1., 1.], 0)
    );
    assert!(
        (how.delay - 0.05).abs() < 1e-9 && (how.duration - 0.1).abs() < 1e-9,
        "{how:?}"
    );
    // `jump-start` jumps as it starts moving, not through the delay
    // (CSS Easing 1's before flag).
    let steps = item("translate 300ms steps(3, jump-start) 100ms");
    let (moving, how) = track(TRANSLATE, &steps, None, (0., 1.), 10., 5.).unwrap();
    assert!((how.delay - 0.1).abs() < 1e-9 && (how.duration - 0.3).abs() < 1e-9);
    let third = 1. / 3.;
    let want = [
        [0., 0.],
        [0.1, 0.],
        [0.1, third],
        [0.2, third],
        [0.2, 2. * third],
        [0.3, 2. * third],
        [0.3, 1.],
        [0.4, 1.],
    ];
    assert!(
        same(&keys(&moving, &how), &want),
        "{:?}",
        keys(&moving, &how)
    );
    // A spring through its delay holds where it starts, then moves.
    let spring = item("translate 0s -exact-spring(400, 30, 1) 100ms");
    let (springing, how) = track(TRANSLATE, &spring, None, (0., 1.), 10., 5.).unwrap();
    let keys = keys(&springing, &how);
    assert_eq!(&keys[..2], &[[0., 0.], [0.1, 0.]]);
    assert!(
        keys[2][1] > 0. && (how.delay - 0.1).abs() < 1e-9,
        "{keys:?}"
    );
}

#[test]
fn a_linear_curve_is_its_stops() {
    // `linear(1, 0, 1)` starts and ends pressed going in, and passes rest.
    let bounce = item("translate 200ms linear(1, 0, 1)");
    let (moving, how) = track(TRANSLATE, &bounce, None, (0., 1.), 10., 5.).unwrap();
    assert_eq!((how.from, how.to), (1., 1.));
    assert!(same(
        &keys(&moving, &how),
        &[[0., 1.], [0.1, 0.], [0.2, 1.]]
    ));
    // Two stops at one input are a jump there; a last output short of 1
    // jumps to the end as the track ends.
    let jump = item("translate 200ms linear(0, 0.2 50%, 0.8 50%, 0.9)");
    let (moving, how) = track(TRANSLATE, &jump, None, (0., 1.), 10., 5.).unwrap();
    let want = [[0., 0.], [0.1, 0.2], [0.1, 0.8], [0.2, 0.9], [0.2, 1.]];
    assert!(
        same(&keys(&moving, &how), &want),
        "{:?}",
        keys(&moving, &how)
    );
}

#[test]
fn steps_finer_than_the_keyframes_hold_are_sampled() {
    let fine = item("translate 1s steps(5000)");
    let (moving, how) = track(TRANSLATE, &fine, None, (0., 1.), 10., 5.).unwrap();
    // The edge and 240 Hz over the second.
    assert_eq!(how.keyframes, 241, "{how:?}");
    let keys = keys(&moving, &how);
    assert_eq!((keys[0], *keys.last().unwrap()), ([0., 0.], [1., 1.]));
}

#[test]
fn a_curve_that_ends_before_the_edge_lands_at_once() {
    assert!(track(
        TRANSLATE,
        &item("translate 60ms ease -100ms"),
        None,
        (0., 1.),
        1.,
        5.
    )
    .is_none());
    assert!(track(TRANSLATE, &item("translate 0s"), None, (0., 1.), 1., 5.).is_none());
    assert!(
        track(TRANSLATE, &[0.1, 0.], None, (0., 1.), 1., 5.).is_none(),
        "an item that does not decode"
    );
}

#[allow(unsafe_code)]
mod ffi {
    use super::TrackOut;
    extern "C" {
        fn exact_press_track(
            property: u32,
            transition: *const f64,
            count: usize,
            previous: *const std::ffi::c_void,
            shown: f64,
            to: f64,
            now: f64,
            distance: f64,
            out: *mut TrackOut,
        ) -> *mut std::ffi::c_void;
        fn exact_press_track_keyframes(
            track: *const std::ffi::c_void,
            times: *mut f64,
            values: *mut f64,
            count: usize,
        );
        fn exact_press_track_free(track: *mut std::ffi::c_void);
    }

    #[test]
    fn the_native_entry_points_own_each_track_until_it_is_freed() {
        let numbers = super::item("translate 0s -exact-spring(400, 10, 1)");
        let mut how = TrackOut::default();
        // SAFETY: the item is readable for the call; `how` is valid for one write; each track is freed once.
        unsafe {
            let first = exact_press_track(
                3,
                numbers.as_ptr(),
                numbers.len(),
                std::ptr::null(),
                0.,
                1.,
                0.,
                5.,
                &mut how,
            );
            assert!(!first.is_null() && how.keyframes > 2);
            let mut times = vec![0.; how.keyframes as usize];
            let mut values = vec![0.; how.keyframes as usize];
            exact_press_track_keyframes(
                first,
                times.as_mut_ptr(),
                values.as_mut_ptr(),
                values.len(),
            );
            assert_eq!(
                (*times.last().unwrap(), *values.last().unwrap()),
                (how.duration, 1.)
            );
            let second = exact_press_track(
                3,
                numbers.as_ptr(),
                numbers.len(),
                first,
                0.,
                0.,
                0.05,
                5.,
                &mut how,
            );
            assert!(!second.is_null() && how.from > 0., "{how:?}");
            exact_press_track_free(first);
            exact_press_track_free(second);
            exact_press_track_free(std::ptr::null_mut());
            let refused = exact_press_track(
                9,
                numbers.as_ptr(),
                numbers.len(),
                std::ptr::null(),
                0.,
                1.,
                0.,
                5.,
                &mut how,
            );
            assert!(refused.is_null(), "no such property");
        }
    }
}
