use super::*;
use exact_kernel::MonospaceMeasurer;
use exact_runner::{DataError, Event};

#[derive(Clone, Default)]
struct NoData;
impl exact_runner::DataSource for NoData {
    fn query(
        &mut self,
        source: &str,
        _: &[exact_plan::Value],
    ) -> Result<exact_plan::Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

fn id(host: &crate::Host<NoData>, test_id: &str) -> u32 {
    let k = host.runner.kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

fn motion_key(host: &crate::Host<NoData>, test_id: &str) -> u64 {
    exact_kernel::motion::motion_node(host.runner.kernel().find_by_test_id(test_id)[0])
}

fn anim_specs(batch: &str, view: u32) -> Option<Vec<serde_json::Value>> {
    let v: serde_json::Value = serde_json::from_str(batch).unwrap();
    v["ops"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|op| op["op"] == "animations" && op["id"] == view)
        .map(|op| op["specs"].as_array().cloned().unwrap_or_default())
}

fn presented_opacity(batch: &str, view: u32) -> Option<f64> {
    let v: serde_json::Value = serde_json::from_str(batch).unwrap();
    v["ops"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|op| op["op"] == "present" && op["id"] == view && op["property"] == "opacity")
        .and_then(|op| op["x"].as_f64())
}

#[test]
fn the_largest_steps_curve_keeps_every_jump() {
    let easing = Easing::Steps {
        count: 65535,
        position: exact_motion::StepPosition::JumpEnd,
    };
    let mut track = Track {
        times: vec![0.0],
        values: vec![Value::ZERO],
        curves: Vec::new(),
    };
    let started = std::time::Instant::now();
    stepped_keys(&mut track, 0.0, 1.0, &easing, false, Value::scalar);
    let elapsed = started.elapsed();
    assert!(
        elapsed < std::time::Duration::from_secs(3),
        "the largest steps curve exceeded its 3 s construction budget: {elapsed:?}"
    );
    assert_eq!(track.times.len(), 131071);
    assert_eq!(track.values.last(), Some(&Value::scalar(1.0)));
    assert!(track.times.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn detached_paused_play_reattached_to_auto_never_serializes_nan() {
    exact_motion::link_animations();
    let mut engine = Engine::new();
    let kf = exact_motion::Keyframes::parse("from{opacity:0}to{opacity:1}").unwrap();
    let row = |text: &str| {
        let mut a = exact_motion::Animations::parse(text).unwrap();
        a.resolve(|_| Some(&kf));
        a
    };
    engine
        .set_animations(1, &row("fade 1s linear both"))
        .unwrap();
    engine.frame();
    engine.advance(0.4).unwrap();
    engine.set_animation_timeline(
        1,
        Some((exact_motion::NamedTimeline::Missing, [0.0, 100.0])),
    );
    engine
        .set_animations(1, &row("fade 1s linear both paused"))
        .unwrap();
    engine.set_animation_timeline(1, None);
    let json = specs(&engine, 1, &[Property::Opacity], &|_| {
        (Value::scalar(1.0), 1.0)
    });
    assert!(!json.contains("NaN"), "invalid JSON: {json}");
    let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed.as_array().unwrap().len(), 1);
    assert_eq!(parsed[0]["h"].as_f64(), Some(0.0));

    // An inactive timeline paused and reattached still holds NaN and must
    // skip emitting a spec rather than serializing `"h":NaN`.
    let mut inactive = Engine::new();
    inactive
        .set_animations(1, &row("fade 1s linear both"))
        .unwrap();
    inactive.set_animation_timeline(
        1,
        Some((exact_motion::NamedTimeline::Inactive, [0.0, 100.0])),
    );
    inactive
        .set_animations(1, &row("fade 1s linear both paused"))
        .unwrap();
    inactive.set_animation_timeline(1, None);
    let inactive_json = specs(&inactive, 1, &[Property::Opacity], &|_| {
        (Value::scalar(1.0), 1.0)
    });
    assert!(
        !inactive_json.contains("NaN"),
        "invalid JSON: {inactive_json}"
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&inactive_json).unwrap(),
        serde_json::json!([])
    );

    // End-to-end Apple host handoff: `animation-timeline: none` stays sampled
    // via `eligibility` (no Core Animation spec while bound), then hands off to
    // Core Animation with a finite hold when paused and reattached to `auto`.
    let app = r#"keyframes fade
  from opacity=0
  to opacity=1
component App
  state mode = 0
  action step
    mode = mode + 1
  view
    column
      button "Step" press=step testId="step"
      box testId="box" width=40 height=40 opacity=0.9 animation=(mode >= 2 ? "fade 1s linear both paused" : "fade 1s linear both") animation-timeline=(mode == 1 || mode == 2 ? "none" : "auto")
"#;
    let plan = contract::compile(app).unwrap().encode();
    let (mut host, _) = crate::Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        390.0,
        844.0,
    )
    .unwrap();
    let step = id(&host, "step");
    let node = motion_key(&host, "box");
    // Mode 0 (`auto`, running): lowered to Core Animation (not sampled).
    assert!(!host.engine.timeline_bound(node));
    assert!(!host.engine.node_sampled(node));
    // Mode 1 (`none`, detached from clock): bound & sampled by Rust engine.
    host.dispatch_at(step, Event::Press, 400.0);
    assert!(host.engine.timeline_bound(node));
    assert!(host.engine.node_sampled(node));
    // Mode 2 (`none`, paused): hold resolves to 0.0, still sampled.
    host.dispatch_at(step, Event::Press, 500.0);
    assert!(host.engine.timeline_bound(node));
    assert!(host.engine.node_sampled(node));
    // Mode 3 (`auto`, paused): unbound & handed back to Core Animation with finite hold 0.0.
    host.dispatch_at(step, Event::Press, 600.0);
    assert!(!host.engine.timeline_bound(node));
    assert!(!host.engine.node_sampled(node));
    let handoff = specs(&host.engine, node, &[Property::Opacity], &|_| {
        (Value::scalar(0.9), 1.0)
    });
    assert!(!handoff.contains("NaN"), "invalid JSON: {handoff}");
    let handoff_parsed: serde_json::Value = serde_json::from_str(&handoff).unwrap();
    assert_eq!(handoff_parsed.as_array().unwrap().len(), 1);
    assert_eq!(handoff_parsed[0]["h"].as_f64(), Some(0.0));
}

#[test]
fn standalone_glass_opacity_transitions_stay_sampled_while_non_glass_hands_off() {
    let app = r#"component App
  state shown = true
  action toggle
    shown = not shown
  view
    column width=390 height=844
      button "Toggle" press=toggle testId="toggle"
      button press=toggle aria-label="Glass" buttonStyle="glass" testId="glass-btn" opacity=(shown ? 1 : 0) pointer-events=(shown ? "auto" : "none") transition="opacity 200ms linear"
        image "symbol:list"
      button press=toggle aria-label="Prominent" buttonStyle="prominent-glass" testId="prominent-glass-btn" opacity=(shown ? 1 : 0) transition="opacity 200ms linear"
        image "symbol:list"
      button press=toggle aria-label="Clear" buttonStyle="clear-glass" testId="clear-glass-btn" opacity=(shown ? 1 : 0) transition="opacity 200ms linear"
        image "symbol:list"
      button press=toggle aria-label="Prominent Clear" buttonStyle="prominent-clear-glass" testId="prominent-clear-glass-btn" opacity=(shown ? 1 : 0) transition="opacity 200ms linear"
        image "symbol:list"
      box width=48 height=48 backgroundMaterial="glass" testId="glass-box" opacity=(shown ? 1 : 0) transition="opacity 200ms linear"
      box width=48 height=48 backgroundMaterial="glass-clear" testId="glass-clear-box" opacity=(shown ? 1 : 0) transition="opacity 200ms linear"
      row testId="ancestor-glass" opacity=(shown ? 1 : 0) transition="opacity 200ms linear"
        button press=toggle aria-label="Nested" buttonStyle="glass"
          image "symbol:list"
      row testId="glass-group-self" glassGroup=12 opacity=(shown ? 1 : 0) transition="opacity 200ms linear"
        box width=48 height=48 backgroundMaterial="glass"
      box width=48 height=48 backgroundMaterial="ultra-thin" testId="blur-box" opacity=(shown ? 1 : 0) transition="opacity 200ms linear"
      button "Bordered" press=toggle buttonStyle="bordered" testId="bordered-btn" opacity=(shown ? 1 : 0) transition="opacity 200ms linear"
      button "Plain" press=toggle testId="plain-btn" opacity=(shown ? 1 : 0) transition="opacity 200ms linear"
      box width=48 height=48 testId="plain-box" opacity=(shown ? 1 : 0) transition="opacity 200ms linear"
"#;
    let plan = contract::compile(app).unwrap().encode();
    let (mut host, _) = crate::Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        390.0,
        844.0,
    )
    .unwrap();
    host.svg.box_motion = true;
    host.svg.play_transitions = true;
    host.engine
        .set_lowered_properties(&crate::host::svg::lowered(true));
    host.start_on_frame(true, 0.0);

    let toggle = id(&host, "toggle");
    host.dispatch_at(toggle, Event::Press, 100.0);
    let started = host.tick_at(112.0, 116.0);

    let sampled_names = [
        "glass-btn",
        "prominent-glass-btn",
        "clear-glass-btn",
        "prominent-clear-glass-btn",
        "glass-box",
        "glass-clear-box",
        "ancestor-glass",
        "glass-group-self",
    ];
    for name in sampled_names {
        let view = id(&host, name);
        let key = motion_key(&host, name);
        assert!(
            !host.engine.is_played(key, Property::Opacity),
            "{name} must not hand opacity transition off to Core Animation"
        );
        assert!(
            anim_specs(&started, view).is_none_or(|s| s.is_empty()),
            "{name} emitted unexpected CA animation spec: {started}"
        );
        assert_eq!(
            host.engine.value(key, Property::Opacity).unwrap().x,
            1.0,
            "{name} must stay at opacity 1.0 on frame 0 instead of snapping to target 0"
        );
    }

    for name in ["blur-box", "bordered-btn", "plain-btn", "plain-box"] {
        let view = id(&host, name);
        let key = motion_key(&host, name);
        assert!(
            host.engine.is_played(key, Property::Opacity),
            "{name} should still hand opacity transition off to Core Animation"
        );
        let specs = anim_specs(&started, view).unwrap_or_default();
        assert!(
            specs.iter().any(|s| s["k"] == "opacity"),
            "{name} missing CA opacity spec: {started}"
        );
    }

    let mid = host.tick_at(212.0, 216.0);
    let mid_json: serde_json::Value = serde_json::from_str(&mid).unwrap();
    assert_eq!(mid_json["motion"], true, "sampled glass fades keep ticking");
    for name in sampled_names {
        let view = id(&host, name);
        let x = presented_opacity(&mid, view)
            .unwrap_or_else(|| panic!("{name} missing sampled opacity op at midpoint: {mid}"));
        assert!(
            (x - 0.5).abs() < 0.05,
            "{name} expected ~0.5 opacity at midpoint, got {x}"
        );
    }

    let end = host.tick_at(320.0, 324.0);
    for name in sampled_names {
        let view = id(&host, name);
        let x = presented_opacity(&end, view)
            .unwrap_or_else(|| panic!("{name} missing settled opacity op: {end}"));
        assert!(x.abs() < 1e-6, "{name} expected settled opacity 0, got {x}");
    }
}

#[test]
fn glass_mid_fade_reclaims_opacity_and_zero_base_keyframes_stay_sampled() {
    let app = r#"keyframes fadeIn
  from opacity=0
  to opacity=1
keyframes pulse
  from opacity=1
  to opacity=0.2
component App
  state shown = true
  state glass = false
  state play = false
  action fade
    shown = false
  action makeGlass
    glass = true
  action animate
    play = true
  view
    column width=390 height=844
      button "Fade" press=fade testId="fade"
      button "MakeGlass" press=makeGlass testId="make-glass"
      button "Animate" press=animate testId="animate"
      button press=fade aria-label="Dynamic" buttonStyle=(glass ? "glass" : "bordered") testId="dynamic-btn" opacity=(shown ? 1 : 0) transition="opacity 1s linear"
        image "symbol:list"
      button press=fade aria-label="KFZero" buttonStyle="glass" testId="kf-zero" opacity=0 animation=(play ? "fadeIn 400ms linear both" : "none")
        image "symbol:list"
      box width=48 height=48 backgroundMaterial="glass" testId="kf-one" opacity=1 animation=(play ? "pulse 1s linear infinite" : "none")
"#;
    let plan = contract::compile(app).unwrap().encode();
    let (mut host, _) = crate::Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        390.0,
        844.0,
    )
    .unwrap();
    host.svg.box_motion = true;
    host.svg.play_transitions = true;
    host.engine
        .set_lowered_properties(&crate::host::svg::lowered(true));
    host.start_on_frame(true, 0.0);

    // Starts as bordered -> hands off opacity transition to CA.
    host.dispatch_at(id(&host, "fade"), Event::Press, 100.0);
    host.tick_at(112.0, 116.0);
    let dyn_view = id(&host, "dynamic-btn");
    let dyn_key = motion_key(&host, "dynamic-btn");
    assert!(host.engine.is_played(dyn_key, Property::Opacity));

    // Switching to buttonStyle="glass" mid-fade reclaims from CA at current curve value.
    let reclaimed = host.dispatch_at(id(&host, "make-glass"), Event::Press, 316.0);
    assert!(!host.engine.is_played(dyn_key, Property::Opacity));
    assert_eq!(anim_specs(&reclaimed, dyn_view), Some(Vec::new()));
    let shown = host.engine.value(dyn_key, Property::Opacity).unwrap().x;
    assert!(
        (shown - 0.8).abs() < 0.02,
        "reclaimed at curve value ~0.8, got {shown}"
    );

    // Keyframes over base opacity=0 stay sampled; infinite keyframes over base opacity=1 stay lowered.
    host.dispatch_at(id(&host, "animate"), Event::Press, 400.0);
    assert!(
        host.engine.node_sampled(motion_key(&host, "kf-zero")),
        "glass button with opacity=0 keyframes must stay sampled"
    );
    assert!(
        !host.engine.node_sampled(motion_key(&host, "kf-one")),
        "standalone glass box pulsing over opacity=1 stays lowered to CA"
    );
}

#[test]
fn repeated_100_percent_keyframes_merge_equal_easings_and_hold_the_last_block() {
    exact_motion::link_animations();
    // One 100% block omits timing-function (inheriting `linear`), the later one
    // names `linear`: `Keyframes::track` merges them so the single interval ends at 0.9.
    let merged_kf = exact_motion::Keyframes::parse(
        "0%{opacity:0}100%{opacity:0.2}100%{opacity:0.9;animation-timing-function:linear}",
    )
    .unwrap();
    let merged = forward(
        &merged_kf,
        &Easing::Linear,
        Property::Opacity,
        Value::scalar(1.0),
    );
    assert_eq!(merged.times, vec![0.0, 1.0]);
    assert_eq!(merged.values, vec![Value::scalar(0.0), Value::scalar(0.9)]);

    // Two 100% blocks with differing timing functions stay separate in `Keyframes::track`:
    // the interval approaches 0.2 and offset 1 holds 0.9, matching `Animation::value_at`.
    let distinct_kf = exact_motion::Keyframes::parse(
        "0%{opacity:0}100%{opacity:0.2;animation-timing-function:ease-in}100%{opacity:0.9;animation-timing-function:ease-out}",
    )
    .unwrap();
    let distinct = forward(
        &distinct_kf,
        &Easing::Linear,
        Property::Opacity,
        Value::scalar(1.0),
    );
    assert_eq!(distinct.times.len(), 3);
    assert_eq!(distinct.times[0], 0.0);
    assert!(distinct.times[1] > 0.99 && distinct.times[1] < 1.0);
    assert_eq!(distinct.times[2], 1.0);
    assert!((distinct.values[1].x - 0.2).abs() < 1e-3);
    assert_eq!(distinct.values[2], Value::scalar(0.9));

    // A single 100% block with a `linear()` easing that ends past 1 keeps its
    // extrapolated end value rather than clamping to the 100% keyframe's value.
    let extrap_kf = exact_motion::Keyframes::parse(
        "0%{opacity:0;animation-timing-function:linear(0, 1.2)}100%{opacity:1}",
    )
    .unwrap();
    let extrap = forward(
        &extrap_kf,
        &Easing::Linear,
        Property::Opacity,
        Value::scalar(1.0),
    );
    assert_eq!(extrap.times.last(), Some(&1.0));
    assert!((extrap.values.last().unwrap().x - 1.2).abs() < 1e-6);
}
