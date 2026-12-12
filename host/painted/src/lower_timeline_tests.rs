use super::super::{
    Host, LOWER_OPACITY, LOWER_TRANSFORM, MODE_HELD, MODE_SCROLL, OPACITY, ROTATE, SCALE, SCALE_Y,
    TX, TY,
};
use exact_kernel::motion::motion_node;
use exact_kernel::{MonospaceMeasurer, NodeKey, ViewId};
use exact_motion::{NamedTimeline, Phase, Property, Value};
use exact_runner::Event;

/// A bar the scroller `list` drives, mounted by `show` after boot so the
/// lowering host decides it; `later` moves where its range starts.
const HEAD: &str = r##"keyframes progress
  from opacity=0.2
  to opacity=1

keyframes slide
  from translate="0px"
  to translate="100px"

component App
  state shown = false
  state start = 100
  action show
    shown = true
  action later
    start = 160
  view
    box timeline-scope="--read" width=200 height=200
      button testId="show" press=show
        text "Show"
      button testId="later" press=later
        text "Later"
"##;

/// [`HEAD`] with more attributes on the bar and the list, and each, unless
/// its `around` is empty, inside a box with those attributes.
fn source(bar: &str, list: &str, around_bar: &str, around_list: &str) -> String {
    let bar = format!(
        r#"box testId="bar" width=200 height=10 animation="progress 1s ease-in-out 0.5s both" animation-timeline="--read" animation-range=`${{start}}px 300px` {bar}"#
    );
    let list =
        format!(r#"scroll testId="list" scroll-timeline="--read y" width=200 height=95 {list}"#);
    let mut out = HEAD.to_string();
    for (around, lines) in [
        (around_bar, ["if shown".to_string(), format!("  {bar}")]),
        (
            around_list,
            [list, "  box height=600 flex-shrink=0".to_string()],
        ),
    ] {
        let mut indent = "      ".to_string();
        if !around.is_empty() {
            out += &format!("{indent}{around}\n");
            indent += "  ";
        }
        for line in lines {
            out += &format!("{indent}{line}\n");
        }
    }
    out
}

fn shown(source: &str) -> (Host<()>, NodeKey) {
    let (mut h, error) = Host::boot(
        &crate::test_plan(source),
        (),
        Box::new(MonospaceMeasurer::default()),
        400.,
        500.,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    h.pin_lowering(true);
    tap(&mut h, "show");
    let bar = h.kernel().find_by_test_id("bar")[0];
    (h, bar)
}

fn tap(h: &mut Host<()>, name: &str) {
    let id = view(h, name);
    assert!(h.dispatch_at(id, Event::Press, 0.).is_none());
}

fn view(h: &Host<()>, name: &str) -> ViewId {
    let k = h.kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

/// One scroll-bound track as `Layers.kt` parses it (op 31, mode 2).
#[derive(Debug, PartialEq)]
struct Track {
    prop: u32,
    delay: f64,
    duration: f64,
    iterations: f64,
    fill: u32,
    view: ViewId,
    axis: u32,
    range: [f64; 2],
    offset: f32,
}

fn tracks(words: &[u32]) -> Vec<Track> {
    let f = |i: usize| f64::from(f32::from_bits(words[i]));
    let d = |i: usize| f64::from_bits(u64::from(words[i]) | u64::from(words[i + 1]) << 32);
    let easing = |i: &mut usize| {
        *i += match words[*i] {
            0 => 1,
            1 => 5,
            2 => 3,
            3 => 2 + 2 * words[*i + 1] as usize,
            kind => panic!("easing kind {kind}"),
        }
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        assert_eq!(
            (words[i + 1], words[i + 2], words[i + 3]),
            (0, MODE_SCROLL, 0)
        );
        out.push(Track {
            prop: words[i],
            delay: f(i + 4),
            duration: f(i + 5),
            iterations: f(i + 6),
            fill: words[i + 8],
            view: words[i + 9],
            axis: words[i + 10],
            range: [d(i + 11), d(i + 13)],
            offset: f32::from_bits(words[i + 15]),
        });
        i += 16;
        easing(&mut i);
        let frames = words[i] as usize;
        i += 1;
        for _ in 0..frames {
            i += 2;
            easing(&mut i);
        }
    }
    out
}

/// `Track.scrollLocal` in `Layers.kt`: the local time at scroll offset `at`.
fn scroll_local(t: &Track, at: f64) -> f64 {
    let active = if t.duration == 0.0 || t.iterations == 0.0 {
        0.0
    } else {
        t.duration * t.iterations
    };
    let end = (t.delay + active).max(0.0);
    if !end.is_finite() {
        return t.delay.max(0.0);
    }
    let [a, b] = t.range;
    let p = if a != b {
        (at - a) / (b - a)
    } else if at < a {
        -1.0
    } else {
        1.0
    };
    p * end
}

/// Offsets of `list` down, in points, and the bar's opacity the engine gives
/// there: what `LayersTest.rustScrollBoundTracksSampleAsTheEngine` checks
/// `Layers.kt` shows, from the words in `scroll-bound-tracks.ops`.
const SAMPLES: [(f32, f32); 6] = [
    (0.0, 0.2),
    (150.0, 0.2),
    (200.0, 0.30333),
    (250.0, 0.76578),
    (300.0, 1.0),
    (420.0, 1.0),
];

#[test]
fn the_reader_plays_a_scroll_timelines_consumer_along_its_scroller() {
    let (mut h, bar) = shown(&source("", "", "", ""));
    let node = motion_node(bar);
    let list = view(&h, "list");
    let list_node = motion_node(h.kernel().node(list).unwrap().key);
    assert_eq!(h.lowered_mask(bar), LOWER_OPACITY);
    assert!(!h.engine.node_sampled(node));
    let (timeline, range) = h.engine.timeline_binding(node).unwrap();
    assert_eq!(
        (timeline, range),
        (
            NamedTimeline::Scroll {
                scroller: list_node,
                x: false
            },
            [100.0, 300.0]
        )
    );

    let words = h.layer_tracks(
        bar,
        &crate::paint::Presented::IDENTITY,
        (200., 10.),
        &[(list, (0.0, 150.0))],
    );
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    assert_eq!(
        bytes,
        include_bytes!("../../android/canvas/src/test/resources/scroll-bound-tracks.ops")
    );
    let [t] = &tracks(&words)[..] else {
        panic!("one track: {words:?}")
    };
    assert_eq!(
        (t.prop, t.fill, t.view, t.axis, t.range, t.offset),
        (OPACITY, 3, list, 0, range, 150.0)
    );
    for (at, opacity) in SAMPLES {
        h.scroll_timelines(&[(list_node, 0.0, f64::from(at))]);
        let play = &h.engine.animation_plays(node)[0];
        let held = play.hold.unwrap();
        assert!(
            (scroll_local(t, f64::from(at)) - held).abs() < 1e-6,
            "at {at}: the reader's local time {} and the engine's {held}",
            scroll_local(t, f64::from(at))
        );
        let shown = h
            .engine
            .animated(node, Property::Opacity, Value::scalar(1.0));
        assert!(
            (shown.unwrap().x as f32 - opacity).abs() < 1e-4,
            "at {at}: {shown:?}"
        );
        // The engine seeks the play for Rust's reads and paints none of it.
        assert_eq!(h.presented(view(&h, "bar")).opacity, 1.0);
    }
}

/// `HEAD` with `body` under its timeline scope, the bar `if shown`.
fn with_bar(body: &str) -> String {
    format!("{HEAD}      if shown\n{body}")
}

#[test]
fn consumers_the_reader_cannot_follow_stay_with_the_engine() {
    let plain = source("", "", "", "");
    let rows = "        box height=600 flex-shrink=0\n";
    let sticky = r#"        box position="sticky" top=0 height=10 flex-shrink=0"#;
    let cases = [
        ("sticky", source(r#"position="sticky" top=0"#, "", "", "")),
        (
            "inside another scroller",
            source("", "", r#"scroll testId="other" width=200 height=40"#, ""),
        ),
        (
            "a nested scroller",
            source("", "", "", r#"scroll testId="outer" width=200 height=150"#),
        ),
        // The recorder opens no layer in a projected plane (`paint/space.rs`).
        (
            "inside a turned box",
            source("", "", r#"box rotate="y 30deg""#, ""),
        ),
        // A paragraph draws its runs (`paint/inline_opacity.rs`).
        (
            "an inline run",
            with_bar(
                r#"        text
          text "HHHH" testId="bar" animation="progress 1s linear both" animation-timeline="--read"
      scroll scroll-timeline="--read y" width=200 height=95
        box height=600 flex-shrink=0
"#,
            ),
        ),
        // A filter may run on the CPU, into a picture (`paint/box_filter.rs`).
        (
            "inside a filtered box",
            source("", "", r#"box filter="blur(2px)""#, ""),
        ),
        // A layer's backdrop is what the layer drew before it (op 42).
        (
            "it reads its backdrop",
            source(r#"backdrop-filter="saturate(0)""#, "", "", ""),
        ),
        // The layer's alpha fades each draw (`Host::fades_whole`).
        (
            "it has a border",
            source(r#"border-width=1 border-style="solid""#, "", "", ""),
        ),
        (
            "it holds a box",
            with_bar(
                r#"        box testId="bar" width=200 height=10 animation="progress 1s linear both" animation-timeline="--read"
          box width=20 height=10
      scroll scroll-timeline="--read y" width=200 height=95
        box height=600 flex-shrink=0
"#,
            ),
        ),
        (
            "a box in it reads its backdrop",
            with_bar(
                r#"        box testId="bar" width=200 height=10 animation="progress 1s linear both" animation-timeline="--read"
          box width=20 height=10 backdrop-filter="blur(2px)"
      scroll scroll-timeline="--read y" width=200 height=95
        box height=600 flex-shrink=0
"#,
            ),
        ),
        (
            "a zoomable scroller",
            source("", "-exact-max-zoom=3", "", ""),
        ),
        (
            "an inactive timeline",
            source("", r#"overflow-y="visible""#, "", ""),
        ),
        (
            "a horizontal scroller",
            source("", r#"overflow-x="auto" overflow-y="hidden""#, "", ""),
        ),
        // Non-planar rotations (off-z axis or opposite z axes) stay sampled.
        (
            "a 3D x-axis rotate keyframe",
            plain.replace(
                "  from opacity=0.2\n  to opacity=1\n",
                "  from rotate=\"0deg\"\n  to rotate=\"x 45deg\"\n",
            ),
        ),
        (
            "opposite z-axis rotate keyframes",
            plain.replace(
                "  from opacity=0.2\n  to opacity=1\n",
                "  from rotate=\"0 0 -1 10deg\"\n  to rotate=\"z 350deg\"\n",
            ),
        ),
        // An ancestor shear or rotation keeps non-commuting turns/scales sampled.
        (
            "scroll-bound rotate under shear",
            source("", "", r#"box transform="skewX(20deg)""#, "").replace(
                "  from opacity=0.2\n  to opacity=1\n",
                "  from rotate=\"0deg\"\n  to rotate=\"45deg\"\n",
            ),
        ),
        (
            "scroll-bound scale under rotation",
            source("", "", r#"box transform="rotate(30deg)""#, "").replace(
                "  from opacity=0.2\n  to opacity=1\n",
                "  from scale=0.5\n  to scale=1\n",
            ),
        ),
        // A canvas's surface may place its children, or composite them into
        // its texture (LLP 1014 D2, D5).
        (
            "inside a canvas",
            source("", "", "canvas width=200 height=40", ""),
        ),
        // The painter gives the list no group (`Painter::group_can_move`).
        (
            "a sticky box in the scroller",
            plain.replace(rows, &format!("{sticky}\n{rows}")),
        ),
        (
            "a sticky subject",
            plain
                .replace(r#"scroll-timeline="--read y" "#, "")
                .replace(rows, &format!("{sticky} view-timeline=\"--read\"\n{rows}")),
        ),
        // Its layer holds the scroller's rows: no group (`can_group`).
        (
            "the consumer is its scroller",
            with_bar(
                r#"        scroll testId="bar" width=200 height=95 animation="progress 1s linear both" animation-timeline="scroll(self)"
          box height=600 flex-shrink=0
"#,
            ),
        ),
        (
            "the consumer holds its scroller",
            with_bar(
                r#"        box testId="bar" width=200 animation="progress 1s linear both" animation-timeline="--read"
          scroll scroll-timeline="--read y" width=200 height=95
            box height=600 flex-shrink=0
"#,
            ),
        ),
    ];
    for (case, source) in cases {
        let (h, key) = shown(&source);
        let node = motion_node(key);
        assert!(h.engine.timeline_bound(node), "{case}");
        assert_eq!(h.lowered_mask(key), 0, "{case}");
        assert!(h.engine.node_sampled(node), "{case}");
    }
}

/// A filter transition to `none` keeps its box's picture until it ends (LLP
/// 1003.002 D8), and a box turning back from another axis than z is drawn as
/// a plane until it ends (`paint/space.rs`): what is inside the box, or the
/// box that turns, stays with the engine meanwhile, and goes to the reader
/// at the end.
#[test]
fn a_consumer_under_a_box_clearing_its_filter_or_turn_waits_for_the_end() {
    for (property, from, to, own) in [
        ("filter", "blur(4px)", "none", false),
        ("rotate", "y 30deg", "0deg", false),
        ("rotate", "y 30deg", "0deg", true),
    ] {
        let look = format!(r#"{property}=look transition="{property} 10s linear""#);
        let (bar, around, case) = match own {
            true => (look, String::new(), format!("its {property}")),
            false => (
                String::new(),
                format!("box {look}"),
                format!("{property} around"),
            ),
        };
        let source = source(&bar, "", &around, "")
            .replace(
                "  state start = 100\n",
                &format!("  state start = 100\n  state look = \"{from}\"\n"),
            )
            .replace(
                "    start = 160\n",
                &format!("    start = 160\n    look = \"{to}\"\n"),
            );
        let (mut h, bar) = shown(&source);
        assert_eq!(h.lowered_mask(bar), 0, "{case}: {from}");
        tap(&mut h, "later");
        h.tick(5_000.);
        assert_eq!(h.lowered_mask(bar), 0, "{case}: on its way to {to}");
        h.take_row_dirty();
        h.tick(20_000.);
        assert_eq!(h.lowered_mask(bar), LOWER_OPACITY, "{case}: {to}");
        assert!(dirty(&mut h).contains(&bar), "{case}: a layer to play it");
    }
}

/// `Track.sample`'s phase in `Layers.kt` for a held track's words: the
/// engine's rule, over the times as the `f32`s op 31 carries.
fn reader_phase(words: &[u32]) -> Phase {
    let f = |i: usize| f64::from(f32::from_bits(words[i]));
    let (hold, delay, duration, iterations) = (f(3), f(4), f(5), f(6));
    let active = if duration == 0.0 || iterations == 0.0 {
        0.0
    } else {
        duration * iterations
    };
    let end = (delay + active).max(0.0);
    if hold < delay.min(end).max(0.0) {
        Phase::Before
    } else if hold >= (delay + active).min(end).max(0.0) {
        Phase::After
    } else {
        Phase::Active
    }
}

/// A held track's time as an `f32` can land on the other side of its active
/// interval's end from the engine's, where a play with no forwards fill
/// shows its base instead of its last value. Each is sent in the phase the
/// engine has it in.
#[test]
fn a_held_track_is_sent_in_the_phase_the_engine_has_it_in() {
    // 0.6 + 0.1 as `f32`s ends after 0.7 (at 0.700000025); 0.7 + 0.7 before 1.4.
    for timing in [
        "progress 0.1s linear 0.6s backwards",
        "progress 0.7s linear 0.7s backwards",
    ] {
        let source = source("", "", "", "").replace("progress 1s ease-in-out 0.5s both", timing);
        let (mut h, bar) = shown(&source);
        assert_eq!(h.lowered_mask(bar), LOWER_OPACITY, "{timing}");
        let node = motion_node(bar);
        let list = motion_node(h.kernel().node(view(&h, "list")).unwrap().key);
        for at in [99.0, 100.0, 200.0, 299.999_999, 300.0, 301.0] {
            h.scroll_timelines(&[(list, 0.0, at)]);
            let play = &h.engine.animation_plays(node)[0];
            let engine = play.animation.phase(play.hold.unwrap());
            let words = h.layer_tracks(bar, &crate::paint::Presented::IDENTITY, (200., 10.), &[]);
            assert_eq!(words[2], MODE_HELD);
            assert_eq!(reader_phase(&words), engine, "{timing} at {at}");
        }
    }
}

/// A running transition is above the animations (`Engine::frame`): while it
/// runs, an agent reads a lowered consumer's opacity from it, as the reader
/// shows it and as a host that lowers nothing reports it. Here the bar is
/// short of its range, where its keyframes fill backwards with 0.2.
#[test]
fn an_agent_reads_a_running_transition_over_a_lowered_consumer() {
    let source = source(r#"opacity=dim transition="opacity 2s linear""#, "", "", "")
        .replace(
            "  state start = 100\n",
            "  state start = 100\n  state dim = 1\n",
        )
        .replace("    start = 160\n", "    start = 160\n    dim = 0.5\n");
    let mut read = Vec::new();
    for lowering in [true, false] {
        let (mut h, bar) = shown(&source);
        h.pin_lowering(lowering);
        tap(&mut h, "later");
        h.tick(1_000.);
        let node = motion_node(bar);
        assert_eq!(h.engine.is_played(node, Property::Opacity), lowering);
        assert_eq!(h.lowered.contains_key(&node), lowering, "its keyframes");
        read.push(h.shown(view(&h, "bar")).opacity);
    }
    assert!((read[0] - 0.75).abs() < 1e-3, "{read:?}");
    assert_eq!(read[0], read[1]);
}

/// The reader's times are `f32`s, a whole offset over a whole range can land
/// on a jump in a play's value, and a rounding can put the reader on its
/// other side. A play that jumps stays with the engine; one that turns back
/// at each iteration, or fills its delay, does not jump.
#[test]
fn a_consumer_whose_value_jumps_stays_with_the_engine() {
    let plain = source("", "", "", "");
    let timing = "progress 1s ease-in-out 0.5s both";
    let doubled = "  from opacity=0.2\n  50% opacity=0.4\n  50% animation-timing-function=\"linear\" opacity=0.8\n";
    let cases = [
        (
            "a step easing",
            plain.replace(timing, "progress 1s steps(10) 0.5s both"),
        ),
        (
            "a linear() easing that jumps",
            plain.replace(
                timing,
                "progress 1s linear(0, 0.2 50%, 0.8 50%, 1) 0.5s both",
            ),
        ),
        (
            "two keyframes at one offset",
            plain.replacen("  from opacity=0.2\n", doubled, 1),
        ),
        (
            "an iteration that starts over",
            plain.replace(timing, "progress 1s ease-in-out 0.5s 2 both"),
        ),
        (
            "a delay with no backwards fill",
            plain.replace(timing, "progress 1s ease-in-out 0.5s forwards"),
        ),
        // A rounding of a time of 10 s moves it by a tenth of the duration.
        (
            "a duration short beside its delay",
            plain.replace(timing, "progress 0.001ms linear 10s both"),
        ),
        // As `f32`s, -1 s and 1.00000001 s leave no active interval, and the
        // reader shows the base where the engine shows the last value.
        (
            "an active interval an f32 empties",
            plain.replace(timing, "progress 1.00000001s linear -1s"),
        ),
        // An endless duration to the reader, which holds the play at its
        // start.
        (
            "a duration past an f32",
            plain.replace(timing, "progress 1e40s linear both"),
        ),
        (
            "a value past an f32",
            plain.replace("  to opacity=1\n", "  to opacity=1e40\n"),
        ),
        // Within `f32::MAX`, yet `Float` subtraction in the reader overflows
        // to `±∞`/`NaN` (and clamping happens after interpolation).
        (
            "an opacity outside [0, 1]",
            plain
                .replace("  from opacity=0.2\n", "  from opacity=-3e38\n")
                .replace("  to opacity=1\n", "  to opacity=3e38\n"),
        ),
        (
            "a translate that overflows f32 subtraction",
            plain
                .replace("  from opacity=0.2\n", "  from translate=\"-3e38px\"\n")
                .replace("  to opacity=1\n", "  to translate=\"3e38px\"\n"),
        ),
        (
            "a translate that loses sub-thousandth precision in f32",
            plain
                .replace("  from opacity=0.2\n", "  from translate=\"0px\"\n")
                .replace("  to opacity=1\n", "  to translate=\"100000.3px\"\n"),
        ),
        (
            "a subnormal scale that rounds to singular zero in f32",
            plain
                .replace("  from opacity=0.2\n", "  from scale=1e-40\n")
                .replace("  to opacity=1\n", "  to scale=1\n"),
        ),
        // With backwards fill, a scroll offset before the range multiplies
        // the `f32` rounding error in `end_time` by `|delay| / end_time`.
        (
            "a negative delay long beside its end",
            plain.replace(timing, "progress 1s linear -0.9999s both"),
        ),
        // Its input climbs 1.1e-16 at its end, where its output climbs 0.5.
        (
            "a curve that stands up at its end",
            plain.replace(
                timing,
                "progress 1s cubic-bezier(0.0006, 0, 0.9999999999999999, 0.5) both",
            ),
        ),
        // Two stops to the engine, one to the reader.
        (
            "linear() stops an f32 makes one",
            plain.replace(
                timing,
                "progress 1s linear(0 50%, 0.00000002 50.000001%) both",
            ),
        ),
    ];
    for (case, source) in cases {
        let (h, key) = shown(&source);
        assert!(h.engine.timeline_bound(motion_node(key)), "{case}");
        assert_eq!(h.lowered_mask(key), 0, "{case}");
    }
    for (case, other) in [
        (
            "turning back",
            "progress 1s ease-in-out 0.5s 2 alternate both",
        ),
        ("no delay", "progress 1s ease-in-out forwards"),
        (
            "moderate negative delay",
            "progress 1s ease-in-out -0.5s both",
        ),
    ] {
        let (h, key) = shown(&plain.replace(timing, other));
        assert_eq!(h.lowered_mask(key), LOWER_OPACITY, "{case}");
    }
}

#[test]
fn a_timeline_the_reader_cannot_follow_is_sampled_until_it_can() {
    let (mut h, bar) = shown(&source("", "", "", ""));
    let node = motion_node(bar);
    let list = h.kernel().node(view(&h, "list")).unwrap().key;
    let epoch = h.lowered_epoch;
    let claim = crate::safe_area::ScrollClaim {
        reach: [20., 0., 30., 0.],
        insets: [50., 0., 30., 0.],
        pinned_depth: 0.0,
    };
    let mut area = std::mem::take(&mut h.safe_area);
    assert!(area.set_scroll_claim(h.kernel(), list, Some(claim)));
    h.safe_area = area;
    h.take_row_dirty();
    h.relower(std::iter::empty());
    assert_eq!(h.lowered_mask(bar), 0, "claimed");
    assert!(h.engine.node_sampled(node));
    assert!(h.lowered_changed[&node] > epoch);
    // Its kept row holds the layer, which no longer plays: drawn again.
    assert!(dirty(&mut h).contains(&bar));

    let epoch = h.lowered_epoch;
    let mut area = std::mem::take(&mut h.safe_area);
    assert!(area.set_scroll_claim(h.kernel(), list, None));
    h.safe_area = area;
    h.relower(std::iter::empty());
    assert_eq!(h.lowered_mask(bar), LOWER_OPACITY, "released");
    assert!(!h.engine.node_sampled(node));
    assert!(h.lowered_changed[&node] > epoch);
    assert!(dirty(&mut h).contains(&bar), "a layer to play it");

    h.rows_off = true;
    h.relower(std::iter::empty());
    assert_eq!(h.lowered_mask(bar), 0, "no rows");
}

/// A filter on a box around a consumer keeps the reader from playing it;
/// once the filter is gone, the reader plays it, though its animations did
/// not change, as it does a timeline it can follow again.
#[test]
fn a_consumer_its_tree_held_back_is_lowered_once_the_tree_allows() {
    let (mut h, bar) = shown(
        &source("", "", "box filter=look", "")
            .replace(
                "  state start = 100\n",
                "  state start = 100\n  state look = \"blur(2px)\"\n",
            )
            .replace(
                "    start = 160\n",
                "    start = 160\n    look = \"none\"\n",
            ),
    );
    let node = motion_node(bar);
    assert_eq!(h.lowered_mask(bar), 0, "filtered around");
    assert!(h.engine.node_sampled(node));
    h.take_row_dirty();
    let epoch = h.lowered_epoch;
    tap(&mut h, "later");
    assert_eq!(h.lowered_mask(bar), LOWER_OPACITY);
    assert!(!h.engine.node_sampled(node));
    assert!(h.lowered_changed[&node] > epoch);
    assert!(dirty(&mut h).contains(&bar), "a layer to play it");
}

/// The nodes whose kept rows are owed a recording, taken.
fn dirty(h: &mut Host<()>) -> Vec<NodeKey> {
    let dirty = h.take_row_dirty();
    dirty.known_nodes().map_or_else(Vec::new, Iterator::collect)
}

/// A stream that places the scroller's rows says where it drew them, which a
/// scroll after the paint (a keyboard's reveal) does not move. One that does
/// not place them holds the plays at the engine's time, which is where Rust
/// paints the scroller: the reader follows no scroller whose rows it does
/// not move.
#[test]
fn a_track_follows_its_scroller_only_in_a_stream_that_places_it() {
    let (mut h, bar) = shown(&source("", "", "", ""));
    let node = motion_node(bar);
    let list = view(&h, "list");
    let list_node = motion_node(h.kernel().node(list).unwrap().key);
    let placed = [(list, (0.0, 120.0))];
    assert_eq!(h.scroll_track(node, &placed).map(|t| t.offset), Some(120.0));
    assert_eq!(h.scroll_track(node, &[(list + 1, (0.0, 120.0))]), None);

    h.scroll_timelines(&[(list_node, 0.0, 250.0)]);
    let hold = h.engine.animation_plays(node)[0].hold.unwrap() as f32;
    let words = |h: &Host<()>, groups: &[(ViewId, (f32, f32))]| {
        h.layer_tracks(bar, &crate::paint::Presented::IDENTITY, (200., 10.), groups)
    };
    let held = words(&h, &[]);
    assert_eq!((held[2], f32::from_bits(held[3])), (MODE_HELD, hold));
    assert_eq!(held[9], 1, "no scroller after `fill`: the track's easing");
    assert_eq!(words(&h, &placed)[2], MODE_SCROLL);
}

#[test]
fn a_placement_that_moves_the_range_sends_the_tracks_again() {
    let (mut h, bar) = shown(&source("", "", "", ""));
    let node = motion_node(bar);
    let range = |h: &Host<()>| h.engine.timeline_binding(node).unwrap().1;
    assert_eq!(range(&h), [100.0, 300.0]);
    let epoch = h.lowered_epoch;
    tap(&mut h, "later");
    assert_eq!(range(&h), [160.0, 300.0]);
    assert_eq!(h.lowered_mask(bar), LOWER_OPACITY);
    assert!(h.lowered_changed[&node] > epoch);
    let words = h.layer_tracks(
        bar,
        &crate::paint::Presented::IDENTITY,
        (200., 10.),
        &[(view(&h, "list"), (0.0, 0.0))],
    );
    assert_eq!(tracks(&words)[0].range, [160.0, 300.0]);
}

#[test]
fn a_paused_play_holds_where_it_paused_and_follows_no_scroller() {
    let (h, bar) = shown(&source("", "", "", "").replace(" both\"", " both paused\""));
    let node = motion_node(bar);
    assert_eq!(h.lowered_mask(bar), LOWER_OPACITY);
    let play = &h.engine.animation_plays(node)[0];
    assert!(!play.follows_timeline());
    let words = h.layer_tracks(
        bar,
        &crate::paint::Presented::IDENTITY,
        (200., 10.),
        &[(view(&h, "list"), (0.0, 150.0))],
    );
    let hold = play.hold.unwrap() as f32;
    assert_eq!((words[2], f32::from_bits(words[3])), (MODE_HELD, hold));
    assert_eq!(words[9], 1, "the track's own easing follows `fill`");
}

#[test]
fn the_reader_plays_scroll_and_view_timeline_transforms() {
    let cases = [
        (
            "scroll-timeline translate under shear",
            source("", "", r#"box transform="skewX(20deg)""#, "")
                .replace("\"progress 1s", "\"slide 1s"),
            LOWER_TRANSFORM,
            vec![TX, TY],
        ),
        (
            "scroll-timeline progress scale",
            source("", "", "", "").replace(
                "  from opacity=0.2\n  to opacity=1\n",
                "  from scale=\"0 1\"\n  to scale=\"1 1\"\n",
            ),
            LOWER_TRANSFORM,
            vec![SCALE, SCALE_Y],
        ),
        (
            "scroll-timeline 2D rotate under rotation",
            source("", "", r#"box transform="rotate(30deg)""#, "").replace(
                "  from opacity=0.2\n  to opacity=1\n",
                "  from rotate=\"0deg\"\n  to rotate=\"90deg\"\n",
            ),
            LOWER_TRANSFORM,
            vec![ROTATE],
        ),
        (
            "flat view() entry opacity and translate",
            r##"keyframes reveal
  from opacity=0 translate="0px 40px"
  to opacity=1 translate="0px 0px"

component App
  state shown = false
  action show
    shown = true
  view
    box width=200 height=200
      button testId="show" press=show
        text "Show"
      scroll testId="list" width=200 height=160
        box height=180 flex-shrink=0
        if shown
          box testId="bar" width=200 height=80 background-color="#2563eb" animation="reveal 1s linear both" animation-timeline="view()" animation-range="entry 0% entry 100%" flex-shrink=0
        box height=400 flex-shrink=0
"##
            .to_owned(),
            LOWER_OPACITY | LOWER_TRANSFORM,
            vec![OPACITY, TX, TY],
        ),
        (
            "card with child text lowers view() translate",
            r##"keyframes rise
  from translate="0px 40px"
  to translate="0px 0px"

component App
  state shown = false
  action show
    shown = true
  view
    box width=200 height=200
      button testId="show" press=show
        text "Show"
      scroll testId="list" width=200 height=160
        box height=180 flex-shrink=0
        if shown
          box testId="bar" width=200 height=80 background-color="#2563eb" animation="rise 1s linear both" animation-timeline="view()" animation-range="entry 0% entry 100%" flex-shrink=0
            text "Entry card"
        box height=400 flex-shrink=0
"##
            .to_owned(),
            LOWER_TRANSFORM,
            vec![TX, TY],
        ),
    ];
    for (case, src, expected_mask, expected_props) in cases {
        let (h, bar) = shown(&src);
        let node = motion_node(bar);
        let list = view(&h, "list");
        assert_eq!(h.lowered_mask(bar), expected_mask, "{case}");
        assert!(!h.engine.node_sampled(node), "{case}");
        let words = h.layer_tracks(
            bar,
            &crate::paint::Presented::IDENTITY,
            (200., 80.),
            &[(list, (0.0, 50.0))],
        );
        let encoded = tracks(&words);
        let mut props: Vec<u32> = encoded.iter().map(|t| t.prop).collect();
        props.sort_unstable();
        let mut want = expected_props;
        want.sort_unstable();
        assert_eq!(props, want, "{case}");
        for t in &encoded {
            assert_eq!((t.view, t.axis, t.offset), (list, 0, 50.0), "{case}");
        }
    }
}
