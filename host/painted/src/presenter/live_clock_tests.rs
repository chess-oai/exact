//! The display's clock owns time until a driver's takes it (the timers RFC,
//! D1): a running runner and every one a reload boots take the choice.
use super::super::{PainterChoice, Presenter};
use exact_plan::Value;
use exact_runner::{DataError, DataSource};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Default)]
struct NoData;
impl DataSource for NoData {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        if source == "observe" {
            return Ok(args[0].clone());
        }
        Err(DataError::UnknownSource(source.into()))
    }
}

const TICKER: &str = r#"component App
  state ticks = 0
  action tick
    ticks = ticks + 1
  task ticker mount
    every(1000, tick)
  view
    text "x"
"#;

#[test]
fn android_and_reader_turns_wake_at_each_step_without_runner_timers() {
    let plan = crate::test_plan(
        r##"keyframes blink
  from opacity=1
  to opacity=0
component App
  view
    box testId="caret" width=1 height=20 background-color="#007aff" animation="blink 1s steps(2, jump-none) infinite"
"##,
    );
    for reader in [false, true] {
        let (mut p, error) = Presenter::boot_with(
            &plan,
            (),
            (80., 40.),
            1.,
            PathBuf::from(env!("CARGO_MANIFEST_DIR")),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none());
        p.frame();
        let mut last_tick = 0.;
        for edge in [500., 1000., 1500., 2000.] {
            assert_eq!(p.timer_due_ms(), None);
            assert_eq!(p.wake_due_ms(), Some(edge));
            assert_eq!(p.turn_due_ms(edge - 1.), Some(1.));
            assert!(!p.needs_animation_frame());
            let before = p.host().now();
            if reader {
                assert!(p.reader_clock(edge - 1., true, true).is_none());
                assert_eq!(p.host().now(), before);
                assert!(p.reader_clock(edge, true, true).is_none());
            } else {
                assert_eq!(
                    p.android_clock(edge - 1., false, &mut last_tick, 16.),
                    (false, None)
                );
                assert_eq!(p.host().now(), before);
                // Even a recent ordinary turn and a dirty waiting frame must
                // not postpone the motion clock until after the demand read.
                last_tick = edge - 1.;
                if edge % 1000. == 0. {
                    p.repaint();
                }
                assert_eq!(
                    p.android_clock(edge, true, &mut last_tick, 16.),
                    (false, None)
                );
                assert_eq!(p.host().now(), edge);
                if p.needs_animation_frame() {
                    p.tick(edge);
                }
            }
            assert_eq!(p.host().now(), edge);
            assert!(p.dirty());
            let caret = p.host().kernel().find_by_test_id("caret")[0];
            let id = p.host().kernel().node_by_key(caret).unwrap().id;
            assert_eq!(
                p.host().presented(id).opacity,
                if edge % 1000. == 0. { 1. } else { 0. }
            );
            p.frame();
            assert!(!p.needs_animation_frame());
            assert!(!p.dirty());
        }
    }
}

fn ticks(p: &Presenter<NoData>) -> f64 {
    p.host()
        .runner()
        .slot("ticks")
        .and_then(Value::as_number)
        .unwrap()
}

#[test]
fn reader_turns_leave_frozen_timers_for_an_explicit_clock_operation() {
    let plan = crate::test_plan(TICKER);
    for live in [false, true] {
        let (mut p, error) = Presenter::boot_with(
            &plan,
            NoData,
            (80., 40.),
            1.,
            PathBuf::from(env!("CARGO_MANIFEST_DIR")),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none());
        p.set_live_clock(Some(Rc::new(|| 1000.)));
        // Take over at the deadline before the display has delivered the timer.
        p.set_live_clock(None);
        p.tick(1000.);
        if live {
            p.set_live_clock(Some(Rc::new(|| 1000.)));
        }
        assert_eq!(p.host().runner().now_ms(), 1000.);
        assert_eq!(p.timer_due_ms(), Some(1000.));
        assert_eq!(ticks(&p), 0.);

        for op in ["state", "held", "state", "held"] {
            let reply = crate::agent::handle(&mut p, &format!(r#"{{"op":"{op}"}}"#));
            let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
            assert!(reply.get("error").is_none(), "{reply}");
            p.repaint();
            assert!(p.reader_clock(1000., live, true).is_none());
            assert_eq!(ticks(&p), if live { 1. } else { 0. }, "{op}");
            assert_eq!(p.host().now(), 1000.);
            assert_eq!(p.timer_due_ms(), Some(if live { 2000. } else { 1000. }));
            assert_eq!(p.frame().width(), 80);
            assert!(!p.dirty());
        }
        if !live {
            let reply = crate::agent::handle(&mut p, r#"{"op":"clock","to":1000}"#);
            let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
            assert!(reply.get("error").is_none(), "{reply}");
            assert_eq!(ticks(&p), 1.);
            assert_eq!(p.timer_due_ms(), Some(2000.));
        }
    }
}

#[test]
fn the_display_clock_reaches_every_host_until_a_driver_takes_time() {
    let plan = crate::test_plan(TICKER);
    let (mut p, _) = Presenter::boot_with(
        &plan,
        NoData,
        (400., 400.),
        1.,
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
    )
    .unwrap();
    let wall = Rc::new(Cell::new(3500.0));
    let read = wall.clone();
    p.set_live_clock(Some(Rc::new(move || read.get())));
    p.clock(3500.0);
    assert_eq!(ticks(&p), 1.0, "three missed beats, one fire");
    // A reload's runner, carrying the state and the timer, takes the
    // display's clock too.
    p.reload(&plan, NoData).unwrap();
    wall.set(7500.0);
    p.clock(7500.0);
    assert_eq!(ticks(&p), 2.0, "four missed beats, one fire");
    // A driver takes the clock: every beat fires again.
    p.set_live_clock(None);
    p.clock(10_500.0);
    assert_eq!(ticks(&p), 5.0);
}

#[test]
fn a_live_preference_starts_its_transition_at_the_request_time() {
    let plan = crate::test_plan(
        r#"shape Page
  onLine: bool
component App
  resource page = exactPage() as shape Page
  view
    box testId="pad" opacity=(page.onLine ? 1 : 0) transition="opacity 1s linear"
"#,
    );
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &plan,
        NoData,
        (80., 40.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    let k = p.host().kernel();
    let id = k.node_by_key(k.find_by_test_id("pad")[0]).unwrap().id;
    assert_eq!(p.host().presented(id).opacity, 1.);
    p.set_live_clock(Some(Rc::new(|| 5000.)));
    let reply =
        crate::agent::handle_for_window(&mut p, r#"{"op":"prefer","page":{"online":"false"}}"#);
    assert!(!reply.contains("error"), "{reply}");
    p.tick(5100.);
    let opacity = p.host().presented(id).opacity;
    assert!((opacity - 0.9).abs() < 0.001, "opacity: {opacity}");
}

#[test]
fn a_live_share_starts_its_transition_at_the_request_time() {
    let plan = crate::test_plan(
        r#"routes nav
  tab home "/"
    share "/share"
component App
  state received = false
  action follow(url: string)
    nav = go(nav, url)
    received = true
  view
    column navigationKey="share-root" navigationBack="back" navigate=follow
      box testId="pad" opacity=(received ? 0 : 1) transition="opacity 1s linear"
"#,
    );
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &plan,
        (),
        (80., 40.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    let k = p.host().kernel();
    let root = k.roots()[0];
    let pad = k.node_by_key(k.find_by_test_id("pad")[0]).unwrap().id;
    p.set_live_clock(Some(Rc::new(|| 5000.)));
    let request = serde_json::json!({
        "op": "share", "id": root,
        "target": {"action": "/share", "params": {"text": "text"}},
        "share": {"text": "test"}
    });
    let reply = crate::agent::handle_for_window(&mut p, &request.to_string());
    let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["value"], "/share?text=test", "{reply}");
    p.tick(5100.);
    let opacity = p.host().presented(pad).opacity;
    assert!((opacity - 0.9).abs() < 0.001, "opacity: {opacity}");
}

#[test]
fn live_midi_starts_its_transition_at_the_message_time() {
    #[derive(Default)]
    struct MidiInput;

    impl DataSource for MidiInput {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }

        fn grants(&self) -> &str {
            "device.midi purpose.midi"
        }
    }

    let plan = crate::test_plan(
        r#"component App
  state heard = false
  action hear(event: MIDIMessageEvent)
    heard = true
  view
    box testId="pad" midimessage=hear midiinputs=["keys"] opacity=(heard ? 0 : 1) transition="opacity 1s linear"
"#,
    );
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &plan,
        MidiInput,
        (80., 40.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    let send = |p: &mut Presenter<_>, request| {
        let reply = crate::agent::handle_for_window(p, request);
        assert!(!reply.contains("\"error\""), "{reply}");
    };
    send(
        &mut p,
        r#"{"op":"prefer","midi":{"state":"granted","inputs":["keys"]}}"#,
    );
    p.set_live_clock(Some(Rc::new(|| 5000.)));
    send(
        &mut p,
        r#"{"op":"midi","input":"keys","data":[144,60,100]}"#,
    );
    p.tick(5100.);
    let k = p.host().kernel();
    let id = k.node_by_key(k.find_by_test_id("pad")[0]).unwrap().id;
    let opacity = p.host().presented(id).opacity;
    assert!((opacity - 0.9).abs() < 0.001, "opacity: {opacity}");
}

#[test]
fn a_live_window_uses_wall_time_for_input_and_leaves_contact_holds_to_the_carrier() {
    let plan = crate::test_plan(
        r#"component App
  state ticks = 0
  state pressed = false
  action down
    pressed = true
  action tick
    ticks = ticks + 1
  task timer mount
    every(5500, tick)
  view
    box testId="pad" width=80 height=40 pointerdown=down opacity=(pressed ? 0.5 : 1)
"#,
    );
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &plan,
        (),
        (80., 40.),
        1.,
        Default::default(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none());
    p.frame();
    p.set_live_clock(Some(std::rc::Rc::new(|| 5000.)));
    let k = p.host().kernel();
    let id = k.node_by_key(k.find_by_test_id("pad")[0]).unwrap().id;
    let send = |p: &mut Presenter<()>, request: serde_json::Value| {
        let reply = crate::agent::handle_for_window(p, &request.to_string());
        let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert!(reply["error"].is_null(), "{reply}");
        reply
    };
    let down = send(
        &mut p,
        serde_json::json!({"op":"tap","phase":"down","id":id}),
    );
    assert!(p.dirty(), "the window still owes the input's paint");
    let event_time = p.contact_event_ms(None);
    assert_eq!(p.host().runner().slot("pressed"), Some(&Value::Bool(true)));
    p.tick(5000.);
    let held = send(
        &mut p,
        serde_json::json!({"op":"tap","phase":"hold","ms":1000}),
    );
    assert_eq!(held["waitMs"].as_f64(), Some(1000.));
    assert_eq!(p.contact_event_ms(None), event_time);
    for reply in [&down, &held] {
        assert_eq!(reply["mode"], "platform");
        assert_eq!(reply["carrier"], std::env::consts::OS);
        assert_eq!(reply["delivery"], "presenter");
    }
    assert_eq!(
        (
            event_time,
            held["clock"].as_f64(),
            p.host().runner().slot("ticks")
        ),
        (Some(5000.), Some(5000.), Some(&Value::Number(0.))),
    );
}

#[test]
fn a_live_pan_releases_at_the_time_of_lift() {
    let plan = crate::test_plan(
        r#"component App
  state speed = -1
  action moved(dx: number, dy: number)
    speed = dx
  action released(vx: number, vy: number)
    speed = vx
  view
    box testId="pad" width=400 height=300 pan=moved panrelease=released touch-action="none"
"#,
    );
    for (move_at, release, flings) in [
        (5000., 5000., true),
        (5000., 5150., false),
        (5000., 6080., false),
        (5500., 5500., true),
    ] {
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &plan,
            (),
            (400., 300.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let wall = Rc::new(Cell::new(5000.));
        let read = wall.clone();
        p.set_live_clock(Some(Rc::new(move || read.get())));
        let send = |p: &mut Presenter<()>, request: &str| {
            let reply = crate::agent::handle_for_window(p, request);
            assert!(!reply.contains("\"error\""), "{reply}");
        };
        let k = p.host().kernel();
        let pad = k.node_by_key(k.find_by_test_id("pad")[0]).unwrap().id;
        send(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{pad}}}"#),
        );
        wall.set(move_at);
        send(
            &mut p,
            r#"{"op":"tap","phase":"move","dx":80,"dy":0,"ms":80}"#,
        );
        wall.set(release);
        send(&mut p, r#"{"op":"tap","phase":"up"}"#);
        let speed = p
            .host()
            .runner()
            .slot("speed")
            .and_then(Value::as_number)
            .unwrap();
        if flings {
            assert!(speed > 850., "immediate release velocity: {speed}");
        } else {
            assert_eq!(speed, 0., "stationary release velocity");
        }
    }
}

#[test]
fn a_live_contact_animates_press_feedback_like_a_pointer() {
    let plan = crate::test_plan(
        r#"component App
  state active = false
  action pressed
    active = true
  view
    box testId="pad" press=pressed width=80 height=40 -exact-press-scale=0.6 transition="scale 100ms linear"
"#,
    );
    let sample = |agent| {
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &plan,
            NoData,
            (80., 40.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let k = p.host().kernel();
        let id = k.node_by_key(k.find_by_test_id("pad")[0]).unwrap().id;
        p.set_live_clock(Some(Rc::new(|| 5000.)));
        if agent {
            let reply = crate::agent::handle_for_window(
                &mut p,
                &format!(r#"{{"op":"tap","phase":"down","id":{id}}}"#),
            );
            assert!(!reply.contains("error"), "{reply}");
        } else {
            assert!(p.pointer_down(40., 20., 5000.).unwrap());
        }
        p.tick(5010.);
        p.host().presented(id).press
    };
    let pointer = sample(false);
    assert!(pointer > 0.6 && pointer < 1., "scale: {pointer}");
    assert_eq!(sample(true), pointer);
}

#[test]
fn an_input_the_live_clock_overtook_commits_without_rewinding_motion() {
    let source = r#"component App
  state on = false
  action go
    on = true
  view
    button "Go" press=go testId="go" opacity=(on ? 0 : 1) transition="opacity 1s linear"
"#;
    let (mut p, _) = Presenter::boot_with(
        &crate::test_plan(source),
        NoData,
        (400., 400.),
        1.,
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
    )
    .unwrap();
    p.set_live_clock(Some(Rc::new(|| 2600.0)));
    let k = p.host().kernel();
    let go = k.node_by_key(k.find_by_test_id("go")[0]).unwrap().id;
    // The event says 2000; the runner observes 2600. The host presents the
    // commit at the input's time, and what follows it runs from there.
    let error = p.host.dispatch_at(go, exact_runner::Event::Press, 2000.0);
    assert!(error.is_none(), "{error:?}");
    assert_eq!(p.host().now(), 2000.0);
    assert_eq!(p.host().runner().now_ms(), 2600.0);
}

#[test]
fn retained_input_clock_runs_due_timer_before_action_and_arms_from_input() {
    let source = r#"component App
  state fired = 0
  state pressed = false
  action timer
    fired = 1
  action go
    pressed = true
  action later
    fired = 2
  task first when !pressed
    after(150, timer)
  task second when pressed
    after(50, later)
  view
    button "Go" press=go testId="go"
"#;
    let (mut p, _) = Presenter::boot_with(
        &crate::test_plan(source),
        NoData,
        (400., 400.),
        1.,
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(p.host.advance(100.).is_none());
    let key = p.host.kernel().find_by_test_id("go")[0];
    let binding = p
        .host
        .runner()
        .capture_action_binding(key, exact_plan::EventKind::Press)
        .unwrap();
    assert_eq!(
        p.host
            .advance_retained_input(key, &binding, exact_plan::EventKind::Press, None, 200.),
        Some(true)
    );
    assert_eq!(
        p.host
            .dispatch_retained(key, &binding, exact_runner::Event::Press, None),
        Ok(true)
    );
    assert_eq!(p.host.runner().slot("fired"), Some(&Value::Number(1.)));
    assert_eq!(p.host.runner().timer_due_ms(), Some(250.));
    assert!(p.host.advance(250.).is_none());
    assert_eq!(p.host.runner().slot("fired"), Some(&Value::Number(2.)));
}

#[test]
fn retained_input_clock_refusals_do_not_sample_or_fire_timers() {
    let source = r#"component App
  state value = "old"
  state disabled = false
  state fired = false
  action timer
    fired = true
  action change
    value = "new"
  action disable
    disabled = true
  action go(value: string)
    fired = true
  task first mount
    after(150, timer)
  view
    button "Go" press=go(value) testId="go" disabled=disabled
"#;
    let (mut p, _) = Presenter::boot_with(
        &crate::test_plan(source),
        NoData,
        (400., 400.),
        1.,
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(p.host.advance(100.).is_none());
    let key = p.host.kernel().find_by_test_id("go")[0];
    let binding = p
        .host
        .runner()
        .capture_action_binding(key, exact_plan::EventKind::Press)
        .unwrap();
    let samples = Rc::new(Cell::new(0));
    let reads = samples.clone();
    p.set_live_clock(Some(Rc::new(move || {
        reads.set(reads.get() + 1);
        200.
    })));
    for at in [f64::NAN, f64::INFINITY, 99.] {
        assert_eq!(
            p.host
                .advance_retained_input(key, &binding, exact_plan::EventKind::Press, None, at),
            None
        );
    }
    assert_eq!(samples.get(), 0);
    p.set_live_clock(None);
    assert_eq!(samples.get(), 1, "clock takeover samples once");
    let takeover = p.host.runner().now_ms();
    p.host.runner_mut().act("change", vec![]).unwrap();
    let before = p.host.runner().kernel().epoch();
    assert_eq!(
        p.host
            .advance_retained_input(key, &binding, exact_plan::EventKind::Press, None, 200.),
        None
    );
    assert_eq!(p.host.runner().kernel().epoch(), before);
    assert_eq!(p.host.runner().now_ms(), takeover);
    assert_eq!(p.host.now(), 100.);
    assert_eq!(p.host.runner().slot("fired"), Some(&Value::Bool(false)));
    let current = p
        .host
        .runner()
        .capture_action_binding(key, exact_plan::EventKind::Press)
        .unwrap();
    p.host.runner_mut().act("disable", vec![]).unwrap();
    assert_eq!(
        p.host
            .advance_retained_input(key, &current, exact_plan::EventKind::Press, None, 200.),
        None
    );
    assert_eq!(p.host.runner().now_ms(), takeover);
    assert_eq!(p.host.runner().slot("fired"), Some(&Value::Bool(false)));
}

#[test]
fn retained_input_clock_keeps_live_release_time_and_coalesces_missed_beats() {
    let source = r#"component App
  state ticks = 0
  state pressed = false
  action timer
    ticks = ticks + 1
  action go
    pressed = true
  task ticker mount
    every(100, timer)
  view
    box swipe=go swipe-follow="right" testId="go" transition="translate -exact-spring(300, 30, 1)"
      text "Swipe"
"#;
    let (mut p, _) = Presenter::boot_with(
        &crate::test_plan(source),
        NoData,
        (400., 400.),
        1.,
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
    )
    .unwrap();
    let key = p.host.kernel().find_by_test_id("go")[0];
    let view = p.host.kernel().node_by_key(key).unwrap().id;
    let binding = p
        .host
        .runner()
        .capture_action_binding(key, exact_plan::EventKind::Swiperight)
        .unwrap();
    let held = p
        .host
        .hold_begin(view, exact_motion::Property::Translate, 0.)
        .unwrap()
        .unwrap();
    p.set_live_clock(Some(Rc::new(|| 2600.)));
    assert_eq!(
        p.host.advance_retained_input(
            key,
            &binding,
            exact_plan::EventKind::Swiperight,
            Some(held.token),
            2000.
        ),
        Some(true)
    );
    assert_eq!(
        p.host.dispatch_retained(
            key,
            &binding,
            exact_runner::Event::Swiperight,
            Some(held.token)
        ),
        Ok(true)
    );
    assert_eq!(ticks(&p), 1.);
    assert_eq!(p.host.runner().slot("pressed"), Some(&Value::Bool(true)));
    assert_eq!(p.host.now(), 2000.);
    assert_eq!(p.host.runner().now_ms(), 2600.);
    assert_eq!(
        p.host
            .hold_end(held.token, exact_motion::HoldEnd::Cancel, 2000.),
        Ok(true)
    );
    let before = p.host.runner().kernel().epoch();
    assert_eq!(
        p.host.advance_retained_input(
            key,
            &binding,
            exact_plan::EventKind::Swiperight,
            Some(held.token),
            3000.
        ),
        None
    );
    assert_eq!(p.host.runner().kernel().epoch(), before);
    assert_eq!(p.host.now(), 2000.);
}

#[test]
fn timer_waits_use_presented_frames_reports_and_the_idle_opportunity() {
    for kind in ["frame", "update", "scrollend", "idle"] {
        let source = TICKER.replace(
            "every(1000, tick)",
            &format!("after(10, tick, wait={kind})"),
        );
        let plan = crate::test_plan(&source);
        let (mut p, _) = Presenter::boot_with(
            &plan,
            NoData,
            (400., 400.),
            1.,
            PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
            PainterChoice::Cpu,
        )
        .unwrap();
        let wall = Rc::new(Cell::new(0.0));
        let read = wall.clone();
        p.set_live_clock(Some(Rc::new(move || read.get())));
        p.timer_observation(kind == "scrollend", false, kind == "idle");
        wall.set(10.0);
        p.advance(10.0);
        assert_eq!(
            ticks(&p),
            if kind == "update" { 1.0 } else { 0.0 },
            "{kind}"
        );
        match kind {
            "frame" => {
                wall.set(16.0);
                p.animation_frame(16.0);
            }
            "scrollend" => {
                p.timer_observation(false, false, false);
                p.advance(10.0);
            }
            "idle" => {
                p.admit_idle_timer(10.0);
                assert_eq!(ticks(&p), 0.0, "an unapplied publication prevents idle");
                p.timer_observation(false, true, false);
                p.admit_idle_timer(10.0);
                assert_eq!(ticks(&p), 0.0, "animation sampling prevents idle");
                p.timer_observation(false, false, false);
                p.admit_idle_timer(10.0);
            }
            _ => {}
        }
        assert_eq!(ticks(&p), 1.0, "{kind}");
        p.advance(110.0);
        assert_eq!(ticks(&p), 1.0, "the cap cannot fire a spent wait");
    }
}

#[test]
fn native_callbacks_keep_non_ui_work_off_frames_and_survive_reload_and_takeover() {
    let plan = crate::test_plan(TICKER);
    let (mut p, error) = Presenter::boot_with(
        &plan,
        NoData,
        (400., 400.),
        1.,
        PathBuf::from("."),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none());
    let wall = Rc::new(Cell::new(0.0));
    let read = wall.clone();
    p.use_native_timers(true);
    p.set_live_clock(Some(Rc::new(move || read.get())));
    let epoch = p.native_timer_generation();
    let timer = p.host().runner().native_timers()[0].clone();
    p.frame();
    assert!(!p.dirty());
    assert!(!p.wants_display_frames());
    assert_eq!(p.wake_due_ms(), None);
    wall.set(3500.0);
    assert!(p.advance(3500.0).is_none());
    assert!(p.animation_frame(3500.0).is_none());
    assert_eq!(ticks(&p), 0.0);
    assert!(p.fire_native_timer(epoch, &timer, 3500.0).is_none());
    assert_eq!(ticks(&p), 1.0);
    assert!(!p.dirty(), "A hidden state write needs no redraw");
    assert_eq!(p.host().runner().native_timers()[0].due_ms, 4000.0);
    p.reload(&plan, NoData).unwrap();
    assert_ne!(p.native_timer_generation(), epoch);
    let carried = ticks(&p);
    assert!(p.fire_native_timer(epoch, &timer, 4500.0).is_none());
    assert_eq!(
        ticks(&p),
        carried,
        "An old callback cannot fire a reloaded plan"
    );
    assert!(p.host().runner().uses_native_timers());
    assert_eq!(p.host().runner().native_timers().len(), 1);
    let reloaded = p.native_timer_generation();
    p.set_live_clock(None);
    assert_ne!(p.native_timer_generation(), reloaded);
    assert!(p.host().runner().native_timers().is_empty());
}

#[test]
fn native_actions_publish_their_visible_changes_through_the_normal_commit_path() {
    let plan = crate::test_plan(&TICKER.replace("text \"x\"", "text `${ticks}`"));
    let (mut p, _) = Presenter::boot_with(
        &plan,
        NoData,
        (400., 400.),
        1.,
        PathBuf::from("."),
        PainterChoice::Cpu,
    )
    .unwrap();
    p.use_native_timers(true);
    p.set_live_clock(Some(Rc::new(|| 1000.0)));
    let timer = p.host().runner().native_timers()[0].clone();
    p.frame();
    assert!(!p.dirty());
    assert!(p
        .fire_native_timer(p.native_timer_generation(), &timer, 1000.0)
        .is_none());
    assert_eq!(ticks(&p), 1.0);
    assert!(p.dirty());
}

#[test]
fn a_native_callback_whose_action_changes_nothing_services_no_commit() {
    // The first two firings write nothing; the third shows a new value.
    let source = TICKER
        .replace(
            "    ticks = ticks + 1",
            "    if performanceNow() >= 3000\n      ticks = ticks + 1",
        )
        .replace("text \"x\"", "text `${ticks}`");
    let (mut p, _) = Presenter::boot_with(
        &crate::test_plan(&source),
        NoData,
        (400., 400.),
        1.,
        PathBuf::from("."),
        PainterChoice::Cpu,
    )
    .unwrap();
    let wall = Rc::new(Cell::new(0.0));
    let read = wall.clone();
    p.use_native_timers(true);
    p.set_live_clock(Some(Rc::new(move || read.get())));
    p.frame();
    for at in [1000.0, 2000.0, 3000.0] {
        wall.set(at);
        let timer = p.host().runner().native_timers()[0].clone();
        let (seq, layouts) = (p.host().runner().seq(), p.host.layout_calls);
        p.hatches.stale = false;
        assert!(p
            .fire_native_timer(p.native_timer_generation(), &timer, at)
            .is_none());
        let committed = usize::from(at == 3000.0);
        assert_eq!(p.host().runner().seq() - seq, committed as u64, "{at}");
        assert_eq!(p.host.layout_calls - layouts, committed, "{at}");
        assert_eq!(p.hatches.stale, committed == 1, "the commit service: {at}");
        assert_eq!(p.dirty(), committed == 1, "{at}");
        assert!(!p.wants_display_frames() && !p.needs_animation_frame());
        assert_eq!(p.host().runner().native_timers()[0].due_ms, at + 1000.0);
    }
    assert_eq!(ticks(&p), 1.0);
}

#[test]
fn native_commands_run_without_a_presentation() {
    let source = TICKER
        .replace(
            "  action tick",
            "  resource observed = observe(ticks) as shape number\n  action tick",
        )
        .replace(
            "    ticks = ticks + 1",
            "    ticks = ticks + 1\n    startTrace_EXPERIMENTAL()",
        );
    let (mut p, _) = Presenter::boot_with(
        &crate::test_plan(&source),
        NoData,
        (400., 400.),
        1.,
        PathBuf::from("."),
        PainterChoice::Cpu,
    )
    .unwrap();
    p.use_native_timers(true);
    p.set_live_clock(Some(Rc::new(|| 1000.0)));
    let timer = p.host().runner().native_timers()[0].clone();
    p.frame();
    assert!(p
        .fire_native_timer(p.native_timer_generation(), &timer, 1000.0)
        .is_none());
    assert!(p.pump(1000.0).is_none());
    p.run_commands(NoData::default);
    let journal = crate::agent::handle(&mut p, r#"{"op":"logs"}"#);
    assert!(
        journal.contains("startTrace_EXPERIMENTAL refused: trace recording is on Apple hosts only"),
        "{journal}"
    );
    assert!(!p.dirty());
    assert!(!p.wants_display_frames());
}

#[test]
fn native_deadlines_still_block_idle_admission_inside_the_frame_horizon() {
    let source = TICKER.replace(
        "  view",
        "  task idle mount\n    after(995, tick, wait=idle)\n  view",
    );
    let (mut p, _) = Presenter::boot_with(
        &crate::test_plan(&source),
        NoData,
        (400., 400.),
        1.,
        PathBuf::from("."),
        PainterChoice::Cpu,
    )
    .unwrap();
    let time = Rc::new(Cell::new(0.0));
    let read = time.clone();
    p.use_native_timers(true);
    p.set_live_clock(Some(Rc::new(move || read.get())));
    time.set(995.0);
    p.advance(995.0);
    p.admit_idle_timer(995.0);
    assert_eq!(ticks(&p), 0.0);
    assert!(p.host().runner().waits().idle.held);
    let timer = p.host().runner().native_timers()[0].clone();
    time.set(1000.0);
    p.fire_native_timer(p.native_timer_generation(), &timer, 1000.0);
    p.admit_idle_timer(1000.0);
    assert_eq!(ticks(&p), 2.0);
    assert!(!p.host().runner().waits().idle.held);
}

#[test]
fn a_hidden_native_carrier_admits_waits_without_adding_frames() {
    let source = TICKER.replace("    every(1000, tick)", "    after(100, tick, wait=frame)");
    let (mut p, _) = Presenter::boot_with(
        &crate::test_plan(&source),
        NoData,
        (400., 400.),
        1.,
        PathBuf::from("."),
        PainterChoice::Cpu,
    )
    .unwrap();
    p.use_native_timers(true);
    p.set_live_clock(Some(Rc::new(|| 100.0)));
    p.timer_visibility(true);
    p.advance(100.0);
    assert_eq!(ticks(&p), 1.0);
    assert!(!p.host().runner().waits().frame.held);
    assert!(!p.wants_display_frames());
}

#[test]
fn a_held_frame_wait_supplies_demand_for_an_update_wait() {
    let source = TICKER.replace(
        "    every(1000, tick)",
        "    after(10, tick, wait=frame)\n  task update mount\n    after(10, tick, wait=update)",
    );
    let (mut p, _) = Presenter::boot_with(
        &crate::test_plan(&source),
        NoData,
        (400., 400.),
        1.,
        PathBuf::from("."),
        PainterChoice::Cpu,
    )
    .unwrap();
    p.set_live_clock(Some(Rc::new(|| 10.0)));
    assert!(p.advance(10.0).is_none());
    assert!(p.wants_frames());
    assert_eq!(ticks(&p), 0.0);
    assert!(p.animation_frame(10.0).is_none());
    assert_eq!(ticks(&p), 2.0);
}

/// The live clock (`Instant`: `CLOCK_MONOTONIC` on Linux and Android) stops
/// through a suspend and the date does not, and a clock can be set: each
/// leaves the date told at the clock's zero away from the machine's.
#[test]
fn the_date_follows_the_machine_after_a_sleep_or_a_clock_change() {
    let plan = crate::test_plan(
        r#"shape Time
  epochAtZero: number
  utcOffset: number
  locale: string
  formatLocale: string
  timeZone: string
  seed: number
component App
  resource time = exactTime() as shape Time
  view
    text testId="date" `${time.epochAtZero}`
"#,
    );
    let (mut p, error) = Presenter::boot_with(
        &plan,
        NoData,
        (400., 100.),
        1.,
        PathBuf::from("."),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let shown = |p: &Presenter<NoData>| {
        let k = p.host().kernel();
        let node = k.node_by_key(k.find_by_test_id("date")[0]).unwrap();
        let text = node.props.str(exact_kernel::PropId::Text).unwrap();
        text.parse::<f64>().unwrap()
    };
    p.set_live_clock(Some(Rc::new(|| 5000.375)));
    let zero = || {
        let wall = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        (wall.unwrap().as_secs_f64() * 1000.0 - 5000.375)
            .floor()
            .max(0.0)
    };
    let offset = crate::zone::local_offset_minutes();
    // Less than a second away is the same date.
    let near = zero() - 400.0;
    assert!(p.set_time(near, offset).is_none());
    assert!(p.follow_local_offset().is_none());
    assert_eq!(p.host().runner().wall_time().epoch_at_zero, near);
    // An hour's sleep, through which the live clock stood at 5000.375, and a
    // clock set back a day: each is retold at the next check as whole milliseconds.
    for told in [zero() - 3_600_000.0, zero() + 86_400_000.0] {
        assert!(p.set_time(told, offset).is_none());
        assert_eq!(shown(&p), told);
        assert!(p.follow_local_offset().is_none());
        let retold = p.host().runner().wall_time().epoch_at_zero;
        assert_eq!(
            retold.fract(),
            0.0,
            "retold epoch_at_zero must be whole ms: {retold}"
        );
        assert!((retold - zero()).abs() < 1000.0, "{retold} for {told}");
        assert_eq!(shown(&p), retold);
    }
    // Under a driver's clock the date is the drive's, never the machine's.
    let drive = zero() - 3_600_000.0;
    assert!(p.set_time(drive, offset).is_none());
    p.set_live_clock(None);
    assert!(p.follow_local_offset().is_none());
    assert_eq!(p.host().runner().wall_time().epoch_at_zero, drive);
}

#[test]
fn a_background_reader_runs_change_and_elapsed_tasks_without_frame_tasks() {
    let plan = crate::test_plan(
        r#"component App
  state seed = 0
  resource news = observe(seed) as shape number else empty()
  state seen = 0
  state ticks = 0
  state frames = 0
  action receive
    seed = seed + 1
  action alert
    seen = news
  action tick
    ticks = ticks + 1
  action frame
    frames = frames + 1
  task alert when news > 0 key=news
    change(alert)
  task tick mount
    every(30000, tick)
  task animation mount
    every(frame, frame)
  view
    text `${seen}:${ticks}:${frames}`
"#,
    );
    let (mut p, error) = Presenter::boot_with(
        &plan,
        NoData,
        (80., 40.),
        1.,
        PathBuf::from(env!("CARGO_MANIFEST_DIR")),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none());
    let now = Rc::new(Cell::new(0.));
    let sample = now.clone();
    p.set_live_clock(Some(Rc::new(move || sample.get())));
    p.frame();
    p.first_pixel();
    p.timer_visibility(true);
    for (i, at) in [30000., 60000., 90000.].into_iter().enumerate() {
        now.set(at);
        p.host_mut().runner_mut().act("receive", vec![]).unwrap();
        assert!(p.after_commit().is_none());
        for _ in 0..8 {
            assert!(p.reader_clock(at, true, false).is_none());
        }
        assert_eq!(p.background_due_ms(), Some(at + 30000.));
        assert_eq!(
            p.host().runner().slot("seen"),
            Some(&Value::Number((i + 1) as f64))
        );
        assert_eq!(ticks(&p), (i + 1) as f64);
        assert_eq!(p.host().runner().slot("frames"), Some(&Value::Number(0.)));
        assert!(p.dirty(), "the foreground still owes a paint");
    }
    p.timer_visibility(false);
    for _ in 0..2 {
        let reply = crate::agent::handle_for_window(&mut p, r#"{"op":"state"}"#);
        assert!(serde_json::from_str::<serde_json::Value>(&reply).unwrap()["error"].is_null());
        assert!(p.reader_clock(90000., true, false).is_none());
        assert_eq!(p.host().runner().slot("frames"), Some(&Value::Number(0.)));
    }
    assert!(p.reader_clock(90000., true, true).is_none());
    assert_eq!(p.host().runner().slot("frames"), Some(&Value::Number(1.)));
}

#[test]
fn a_background_readers_waits_ignore_paint_but_respect_main_work_and_clock_takeover() {
    for kind in ["frame", "update", "scrollend", "idle"] {
        let source = TICKER.replace(
            "every(1000, tick)",
            &format!("after(1000, tick, wait={kind})"),
        );
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(&source),
            NoData,
            (80., 40.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none());
        let now = Rc::new(Cell::new(0.));
        let sample = now.clone();
        p.set_live_clock(Some(Rc::new(move || sample.get())));
        p.timer_visibility(true);
        p.timer_observation(true, true, true);
        now.set(1000.);
        assert!(p.reader_clock(1000., false, true).is_none());
        assert_eq!(ticks(&p), 0., "a frozen clock stays frozen");
        assert!(p.reader_clock(1000., true, true).is_none());
        if kind == "idle" {
            assert!(p.admit_idle_timer(1000.).is_none());
            assert_eq!(ticks(&p), 0., "main-thread work has not completed");
            p.timer_observation(true, true, false);
            p.serve_requests();
            p.request(super::super::Request::Copy("pending".into(), 0));
            assert!(p.admit_idle_timer(1000.).is_none());
            assert_eq!(ticks(&p), 0., "a reader command has not been delivered");
            assert!(p.take_requests().is_some());
            assert!(p.admit_idle_timer(1000.).is_none());
        }
        assert_eq!(ticks(&p), 1., "{kind}");
        assert_eq!(p.background_due_ms(), None, "no frame wake while hidden");
    }
}

#[test]
fn a_background_timer_reads_the_date_after_sleep_and_keeps_a_frozen_date() {
    let plan = crate::test_plan(
        r#"shape Time
  epochAtZero: number
component App
  resource time = exactTime() as shape Time
  state observed = 0
  action record
    observed = time.epochAtZero + performanceNow()
  task record mount
    after(1000, record)
  view
    text `${observed}`
"#,
    );
    let unix_ms = || {
        (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs_f64()
            * 1000.)
            .floor()
    };
    for live in [false, true] {
        let (mut p, error) = Presenter::boot_with(
            &plan,
            NoData,
            (80., 40.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none());
        let stale = unix_ms() - 1000. - 3_600_000.;
        assert!(p
            .set_time(stale, crate::zone::local_offset_minutes())
            .is_none());
        p.set_live_clock(Some(Rc::new(|| 1000.)));
        p.timer_visibility(true);
        let before = unix_ms();
        assert!(p.reader_clock(1000., live, true).is_none());
        let after = unix_ms();
        let observed = p
            .host()
            .runner()
            .slot("observed")
            .and_then(Value::as_number)
            .unwrap();
        if live {
            assert_eq!(
                p.host().runner().wall_time().epoch_at_zero.fract(),
                0.0,
                "live epoch_at_zero must be whole ms"
            );
            assert!(
                (before..=after).contains(&observed),
                "observed {observed}, expected {before}..={after}"
            );
        } else {
            assert_eq!(observed, 0.);
            assert_eq!(p.host().runner().wall_time().epoch_at_zero, stale);
        }
    }
}

#[test]
fn background_admission_releases_already_held_waits_before_their_caps() {
    for kind in ["frame", "update", "scrollend", "idle"] {
        let source = TICKER.replace(
            "every(1000, tick)",
            &format!("after(1000, tick, wait={kind})"),
        );
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(&source),
            NoData,
            (80., 40.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none());
        let now = Rc::new(Cell::new(0.));
        let sample = now.clone();
        p.set_live_clock(Some(Rc::new(move || sample.get())));
        p.timer_observation(true, true, true);
        now.set(1000.);
        assert!(p.advance(1000.).is_none());
        assert_eq!(ticks(&p), 0., "{kind} is held before hiding");
        assert_eq!(p.host().runner().waits().next_check(), None);
        // A resource wake can pump the runner past the nominal deadline
        // before the stopped reader schedules its next timer.
        now.set(1001.);
        assert!(p.pump(1001.).is_none());
        p.timer_visibility(true);
        p.timer_observation(false, false, true);
        assert!(p.reader_clock(1001., true, true).is_none());
        p.run_commands(NoData::default);
        assert!(p.admit_idle_timer(1001.).is_none());
        p.run_commands(NoData::default);
        if kind == "idle" {
            assert_eq!(ticks(&p), 0., "idle still waits for application");
            assert_eq!(p.background_due_ms(), Some(2000.));
            p.timer_observation(false, false, false);
            assert!(p.admit_idle_timer(1001.).is_none());
        }
        assert_eq!(ticks(&p), 1., "{kind} runs before its cap without a frame");
        assert_eq!(p.background_due_ms(), None);
    }
}

/// `android_clock()` checks `self.wants_frames()` rather than only frame tasks,
/// so held `wait=frame` timers and hatch frame tickets advance on vsync without
/// an `every(frame)` task.
#[test]
fn android_clock_dispatches_vsync_for_held_frame_waits_and_hatch_tickets() {
    let source = TICKER.replace("every(1000, tick)", "after(50, tick, wait=frame)");
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(&source),
        NoData,
        (80., 40.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none());
    let wall = Rc::new(Cell::new(0.0));
    let read = wall.clone();
    p.set_live_clock(Some(Rc::new(move || read.get())));
    p.frame();
    let mut last_tick = 0.0;
    wall.set(50.0);
    assert_eq!(
        p.android_clock(50.0, false, &mut last_tick, 16.0),
        (false, None)
    );
    assert_eq!(ticks(&p), 0.0);
    assert!(!p.host().wants_frames());
    assert!(p.host().runner().waits().frame.held);
    assert!(p.wants_frames() && p.needs_animation_frame());
    // Vsync arrives before the 100 ms starvation cap: `android_clock` admits it.
    wall.set(56.0);
    assert_eq!(
        p.android_clock(56.0, true, &mut last_tick, 16.0),
        (false, None)
    );
    assert_eq!(last_tick, 56.0);
    assert_eq!(ticks(&p), 1.0);
    assert!(!p.host().runner().waits().frame.held);
    assert!(!p.wants_frames() && !p.needs_animation_frame());

    // Hatch frame ticket without any `every(frame)` task.
    thread_local! {
        static TICKET_RUNS: Cell<usize> = const { Cell::new(0) };
    }
    #[derive(Default)]
    struct FrameHatch {
        _ticket: Option<crate::hatches::Ticket>,
    }
    impl crate::hatches::Hatches for FrameHatch {
        fn element(
            &mut self,
            e: &crate::hatches::Element,
            context: &mut crate::hatches::Context<'_, Self>,
        ) {
            if e.is_new() {
                self._ticket = Some(context.frames(|_, _, _| {
                    TICKET_RUNS.with(|n| n.set(n.get() + 1));
                }));
            }
        }
    }
    TICKET_RUNS.with(|n| n.set(0));
    let hatch_plan =
        crate::test_plan("component App\n  view\n    box hatch=\"tick\" width=10 height=10\n");
    let (mut hp, error) = Presenter::boot_with(
        &hatch_plan,
        (),
        (80., 40.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none());
    hp.set_hatches(Some(crate::hatches::install::<FrameHatch>(&["tick"])));
    hp.frame();
    hp.first_pixel();
    assert!(!hp.host().wants_frames());
    assert!(hp.wants_frames() && hp.needs_animation_frame());
    let mut last = 0.0;
    assert_eq!(hp.android_clock(16.0, true, &mut last, 16.0), (false, None));
    assert_eq!(last, 16.0);
    assert_eq!(TICKET_RUNS.with(Cell::get), 1);
}

#[test]
fn apply_yield_limits_allow_exact_bound_and_refuse_one_over() {
    let boot = |src: &str| {
        let plan = crate::test_plan(src);
        let (p, err) = Presenter::boot_with(
            &plan,
            (),
            (80., 40.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(err.is_none(), "{err:?}");
        p
    };
    let chain = |steps: usize| {
        let mut src = String::from("component App\n  state s0 = 1\n");
        for i in 1..=steps {
            src.push_str(&format!("  state s{i} = 0\n"));
        }
        for i in 1..=steps {
            let prev = i - 1;
            src.push_str(&format!(
                "  action a{i}\n    s{i} = 1\n  task t{i} when s{prev} == 1 key=s{prev}\n    change(a{i})\n"
            ));
        }
        src.push_str(&format!("  view\n    text `${{s{steps}}}`\n"));
        src
    };

    // `land_then`: exact 64 apply yields succeed on the 65th non-yielding call; 65th yield fails.
    let mut exact_land = boot(&chain(64));
    assert_eq!(exact_land.land_then().1, None);
    assert_eq!(
        exact_land.host().runner().slot("s64"),
        Some(&exact_plan::Value::Number(1.0))
    );
    let mut over_land = boot(&chain(65));
    assert_eq!(
        over_land.land_then().1.as_deref(),
        Some("clock land exceeded 64 apply yields")
    );

    // `clock`: each `every(1)` tick yields once before `change(react)` and once for `change(react)`
    // (2048 ticks = exact 4096 yields); one extra trailing change makes the 4097th yield fail.
    let ticks = |extra: bool| {
        let tail = if extra {
            "  state done = 0\n  action finish\n    done = 1\n  task tail when seen == 2048 key=seen\n    change(finish)\n"
        } else {
            ""
        };
        format!(
            "component App\n  state tick = 0\n  state seen = 0\n  action step\n    tick = tick + 1\n  action react\n    seen = tick\n  task pulse when tick < 2048\n    every(1, step)\n  task sync when tick > 0 key=tick\n    change(react)\n{tail}  view\n    text `${{seen}}`\n"
        )
    };
    let mut exact_seek = boot(&ticks(false));
    let (landed, err) = exact_seek.clock(3000.0);
    assert_eq!(err, None);
    assert_eq!(landed, 3000.0);
    assert_eq!(
        exact_seek.host().runner().slot("seen"),
        Some(&exact_plan::Value::Number(2048.0))
    );
    let mut over_seek = boot(&ticks(true));
    assert_eq!(
        over_seek.clock(3000.0).1.as_deref(),
        Some("clock advance exceeded 4096 apply yields")
    );
}

#[test]
fn admit_idle_timer_preserves_wait_refusal_and_stops_before_idle() {
    let source = "component App\n  state count = 0\n  state bad = 0\n  action boom\n    bad = 1 / 0\n  action onIdle\n    count = count + 1\n  task first mount\n    after(10, boom, wait=scrollend, max=100)\n  task second mount\n    after(10, onIdle, wait=idle, max=100)\n  view\n    text `${count}`\n";
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        NoData,
        (400., 400.),
        1.,
        PathBuf::from("."),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none());
    let wall = Rc::new(Cell::new(0.0));
    let read = wall.clone();
    p.set_live_clock(Some(Rc::new(move || read.get())));
    // Hold both `scrollend` and `idle` while scrolling, then stop scrolling and admit idle.
    p.timer_observation(true, false, false);
    wall.set(10.0);
    assert!(p.advance(10.0).is_none());
    p.timer_observation(false, false, false);
    let err = p.admit_idle_timer(10.0);
    assert!(
        err.as_deref().is_some_and(|e| e.contains("NonFinite")),
        "{err:?}"
    );
    assert_eq!(
        p.host().runner().slot("count"),
        Some(&exact_plan::Value::Number(0.0))
    );
}
