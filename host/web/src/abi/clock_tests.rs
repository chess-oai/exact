//! The page's clock owns time until the agent's takes it (the timers RFC,
//! D1): a running runner and every one booted later take the choice.
use super::super::Bridge;
use exact_plan::Value;
use exact_runner::{DataError, DataSource};
use std::cell::Cell;

struct NoData;
impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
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

thread_local! {
    // Each test's own page clock: the tests run in parallel
    static PAGE: Cell<f64> = const { Cell::new(0.) };
}

fn page() -> f64 {
    PAGE.get()
}

fn ticks(bridge: &Bridge<NoData>) -> f64 {
    let runner = bridge.host.as_ref().unwrap().runner();
    runner.slot("ticks").and_then(Value::as_number).unwrap()
}

#[test]
fn the_pages_clock_reaches_every_boot_until_the_agents_takes_time() {
    let plan = contract::compile(TICKER).unwrap().encode();
    let mut bridge = Bridge::<NoData>::new();
    PAGE.set(500.0);
    bridge.set_live_clock(Some(page));
    bridge.boot(&plan, NoData, 400., 400., "/");
    PAGE.set(3500.0);
    bridge.advance(3500., 0);
    assert_eq!(ticks(&bridge), 1.0, "three missed beats, one fire");
    // A dev restart, carrying the state and the timer, keeps the page's clock.
    let len = bridge.input_write(&plan);
    bridge.boot_plan(len, NoData, 400., 400., "/");
    PAGE.set(7500.0);
    bridge.advance(7500., 0);
    assert_eq!(ticks(&bridge), 2.0, "four missed beats, one fire");
    // The agent's clock: every beat fires again.
    bridge.set_live_clock(None);
    bridge.advance(10_500., 0);
    assert_eq!(ticks(&bridge), 5.0);
}

#[test]
fn a_fresh_boot_on_the_pages_clock_starts_where_it_reads() {
    let plan = contract::compile(TICKER).unwrap().encode();
    let mut bridge = Bridge::<NoData>::new();
    PAGE.set(60_000.0);
    bridge.set_live_clock(Some(page));
    bridge.boot(&plan, NoData, 400., 400., "/");
    let due = bridge.host.as_ref().unwrap().runner().timer_due_ms();
    assert_eq!(
        due,
        Some(61_000.0),
        "a beat after the boot, not 59 missed since 0"
    );
    bridge.advance(60_500., 0);
    assert_eq!(ticks(&bridge), 0.0);
    // A first dev generation, booted fresh through `boot_plan`, the same.
    let mut fresh = Bridge::<NoData>::new();
    fresh.set_live_clock(Some(page));
    let len = fresh.input_write(&plan);
    fresh.boot_plan(len, NoData, 400., 400., "/");
    let due = fresh.host.as_ref().unwrap().runner().timer_due_ms();
    assert_eq!(due, Some(61_000.0));
    // The agent's clock boots at zero.
    bridge.set_live_clock(None);
    bridge.boot(&plan, NoData, 400., 400., "/");
    assert_eq!(
        bridge.host.as_ref().unwrap().runner().timer_due_ms(),
        Some(1000.0)
    );
}

#[test]
fn an_input_the_pages_clock_overtook_is_presented_at_the_inputs_time() {
    crate::link::link_for_tests();
    let source = r#"component App
  state on = false
  action go
    on = true
  view
    button "Go" press=go testId="go" opacity=(on ? 0 : 1) transition="opacity 1s linear"
"#;
    let plan = contract::compile(source).unwrap().encode();
    let mut bridge = Bridge::<NoData>::new();
    PAGE.set(2600.0);
    bridge.set_live_clock(Some(page));
    bridge.boot(&plan, NoData, 400., 400., "/");
    let host = bridge.host.as_mut().unwrap();
    let k = host.runner().kernel();
    let go = k.node_by_key(k.find_by_test_id("go")[0]).unwrap().id;
    host.dispatch_at(go, exact_runner::Event::Press, 2000.);
    assert_eq!(
        host.runner().now_ms(),
        2600.0,
        "the action observed the clock"
    );
    // The fade starts at the input's time: a release at 2000 can still end
    // a hold there.
    assert_eq!(host.motion_now(), 2.0);
}

#[test]
fn a_mixed_set_keeps_its_parked_request_pending_until_release_or_supersession() {
    use exact_data::Mixed;
    use exact_runner::{Answer, Dispatch, Placement, Store, Work};

    struct Numbers(Placement);
    impl DataSource for Numbers {
        fn query(&mut self, _: &str, args: &[Value]) -> Result<Value, DataError> {
            Ok(args[0].clone())
        }
        fn placement(&self) -> Placement {
            self.0
        }
        fn grants(&self) -> &str {
            "secret.keep shared"
        }
    }
    let mut data = Mixed::new(
        Numbers(Placement::Worker),
        Numbers(Placement::Main),
        &[],
        &["number"],
    )
    .unwrap();
    let mut store = Store::new(data.grants(), []);
    let args = [Value::Number(99.)];
    let Answer::Later(reserved) = data.answer(&mut store, "number", &args).unwrap() else {
        panic!("the ordered call must reserve a turn")
    };
    let Dispatch::Run(Work::Now(work)) = data.dispatch(reserved.continuation.unwrap(), &store)
    else {
        panic!("the main child's turn must run inline")
    };
    // Keep this turn's reply outside the host. The runner's resource must
    // wait behind it in Mixed, with no browser operation to wait on.
    let outcome = work();
    let plan = contract::compile(
        "component App\n  state n = 1\n  resource value = number(n) as shape number\n  action next\n    n = n + 1\n  view\n    button \"Next\" press=next testId=\"next\"\n",
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    assert_eq!(bridge.requests_pending(), 0);
    let len = bridge.boot(&plan, data, 400., 400., "/");
    let batch = String::from_utf8_lossy(bridge.output_bytes(len as usize));
    assert!(!batch.contains("\"op\":\"request\""), "{batch}");
    assert!(!batch.contains("\"op\":\"continue\""), "{batch}");
    assert_eq!(bridge.requests_pending(), 1);
    let host = bridge.host.as_mut().unwrap();
    let ticket = host.runner().in_flight()[0].1;
    assert!(host.runner().held_requests().is_empty());
    let kernel = host.runner().kernel();
    let next = kernel
        .node_by_key(kernel.find_by_test_id("next")[0])
        .unwrap()
        .id;
    bridge.dispatch(next, 0, 0, 0.);
    assert_eq!(bridge.request_active(ticket as f64), 0);
    assert_eq!(bridge.requests_pending(), 1, "the replacement still waits");
    assert_ne!(
        bridge.host.as_ref().unwrap().runner().in_flight()[0].1,
        ticket
    );
    bridge
        .host
        .as_mut()
        .unwrap()
        .runner_mut()
        .data()
        .parse(&mut store, "number", &args, outcome)
        .unwrap();
    bridge.advance(0., 0);
    assert_eq!(bridge.requests_pending(), 0);
    assert_eq!(
        bridge.host.as_ref().unwrap().runner().resource("value"),
        Some(&Value::Number(2.))
    );
}

#[test]
fn pending_requests_exclude_declared_holds_and_streams_after_their_first_message() {
    use exact_runner::{Answer, Outcome, Request, Store};

    struct Network;
    impl DataSource for Network {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(
            &mut self,
            _: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            let request = Request::get("https://example.test/events");
            Ok(match source {
                "held" => Answer::Later(request.held()),
                "stream" => Answer::stream(request),
                _ => Answer::Later(request),
            })
        }
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::Number(1.)))
        }
    }
    for source in ["held", "stream", "device"] {
        let plan = contract::compile(&format!("component App\n  resource value = {source}() as shape number\n  view\n    text \"x\"\n")).unwrap().encode();
        let mut bridge = Bridge::new();
        bridge.boot(&plan, Network, 400., 400., "/");
        assert_eq!(bridge.requests_pending(), u32::from(source != "held"));
        let host = bridge.host.as_mut().unwrap();
        let ticket = host.runner().pending()[0].1;
        if source == "stream" {
            host.runner_mut()
                .fulfill(ticket, Outcome::Message(Default::default()))
                .unwrap();
        } else if source == "device" {
            host.runner_mut()
                .hold_request(ticket, "auth", "value", "{}");
        } else {
            assert_eq!(
                host.runner().held_requests(),
                vec![("value".into(), ticket)]
            );
        }
        assert_eq!(bridge.request_active(ticket as f64), 1);
        assert_eq!(bridge.requests_pending(), 0);
    }
}

/// A resource a turn over its budget refused is asked again at 250 ms
/// (exact-runner's `overrun.rs`): the agent's `settle` is that re-ask's time,
/// which the glue's `clock settle` seeks to, rather than stopping with the
/// resource pending.
#[test]
fn settle_is_a_reasks_time() {
    struct Busy(bool);
    impl DataSource for Busy {
        fn query(&mut self, _: &str, args: &[Value]) -> Result<Value, DataError> {
            if args[0] == Value::Number(2.) && std::mem::take(&mut self.0) {
                return Err(DataError::Overrun(
                    "took 180.0 ms, over the 100 ms budget for one turn".into(),
                ));
            }
            Ok(args[0].clone())
        }
    }
    let plan = contract::compile(
        "component App\n  state n = 1\n  resource value = number(n) as shape number\n  action next\n    n = n + 1\n  view\n    text value.toString()\n",
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, Busy(true), 400., 400., "/");
    let host = bridge.host.as_mut().unwrap();
    host.runner_mut().act("next", vec![]).unwrap();
    assert_eq!(host.runner().resource("value"), Some(&Value::Number(1.)));
    assert_eq!(host.agent("{\"op\":\"settle\"}"), "{\"settle\":250}");
}

#[test]
fn wait_admission_crosses_the_wasm_batch_boundary() {
    for (kind, mask) in [("frame", 2), ("update", 4), ("scrollend", 8), ("idle", 16)] {
        PAGE.set(0.0);
        let plan = contract::compile(&TICKER.replace(
            "every(1000, tick)",
            &format!("after(10, tick, wait={kind})"),
        ))
        .unwrap()
        .encode();
        let mut bridge = Bridge::<NoData>::new();
        bridge.set_live_clock(Some(page));
        bridge.boot(&plan, NoData, 400., 400., "/");
        PAGE.set(10.0);
        bridge.advance(10.0, 0);
        assert_eq!(ticks(&bridge), 0.0, "{kind}");
        bridge.advance(10.0, 16 | mask << 8);
        assert_eq!(ticks(&bridge), 1.0, "{kind}");
        bridge.advance(110.0, 0);
        assert_eq!(ticks(&bridge), 1.0);
    }
}

/// A stream's messages that arrived together are one outcome, every one
/// in order (LLP 1016.000 D4; `wasm/commit.js`'s kind 8); one alone is one.
#[test]
fn kind_eight_carries_one_message_or_those_that_arrived_together() {
    use exact_runner::{Message, Outcome};
    let one = crate::host::outcome_from(
        8,
        0,
        "event: tick\nid: 7\ncoalesced: 0\nprotocol: ",
        b"a".to_vec(),
    );
    let message = |event: &str, id: &str, data: &str| Message {
        event: event.into(),
        id: id.into(),
        data: data.into(),
        ..Message::default()
    };
    assert_eq!(one, Outcome::Message(message("tick", "7", "a")));
    let head = "event: \nid: 1\ncoalesced: 0\nprotocol: \nlength: 3\n\nevent: x\nid: 2\ncoalesced: 0\nprotocol: \nlength: 0\n\nevent: \nid: 3\ncoalesced: 0\nprotocol: \nlength: 3";
    let batch = crate::host::outcome_from(8, 0, head, "héllo".as_bytes().to_vec());
    assert_eq!(
        batch,
        Outcome::Messages(vec![
            message("", "1", "h\u{e9}"),
            message("x", "2", ""),
            message("", "3", "llo"),
        ])
    );
}

/// On the wasm target, `contextmenu` goes through the ordinary `exact_dispatch` path: the batch
/// carries `"prevented"` only when the arriving `contextmenu` ran synchronously, `true` when it
/// called `preventDefault()`, and none when it was queued behind a `change()` task or failed at
/// NaN; due timers and earlier held inputs calling `preventDefault()` never answer for it, and the
/// answer is consumed once (LLP 1021 §5.1).
#[test]
fn contextmenu_batch_reports_only_the_arriving_actions_prevent_default() {
    let src = r#"component App
  state log = ""
  state armed = 0
  state timerArmed = 0
  state primed = 0
  action listen
    log = `${log}listen;`
  action claim
    log = `${log}claim;`
    preventDefault()
  action arm(e: PointerEvent)
    armed = armed + 1
  action changed
    log = `${log}changed;`
  task watch when armed > 0 key=armed
    change(changed)
  action armTimer(e: PointerEvent)
    timerArmed = timerArmed + 1
  action timerPrevent
    log = `${log}timer;`
    preventDefault()
  task t when timerArmed > 0 key=timerArmed
    after(1, timerPrevent)
  action prime(over: bool)
    if over
      primed = primed + 1
  action primedAct
    log = `${log}primed;`
  task primes when primed > 0 key=primed
    change(primedAct)
  action grab(e: PointerEvent)
    log = `${log}grab;`
    preventDefault()
  action wheelAct(e: WheelEvent)
    log = `${log}wheel;`
  view
    column
      box testId="listens" contextmenu=listen wheel=wheelAct
      box testId="claims" contextmenu=claim
      box testId="chained" pointerdown=arm contextmenu=claim
      box testId="afterTimer" pointerdown=armTimer contextmenu=listen
      box testId="inherits" hover=prime pointerdown=grab contextmenu=listen
"#;
    let plan = contract::compile(src).unwrap().encode();
    let mut bridge = Bridge::<NoData>::new();
    bridge.boot(&plan, NoData, 400., 400., "/");

    let view_of = |b: &Bridge<NoData>, tid: &str| -> u32 {
        let k = b.host.as_ref().unwrap().runner().kernel();
        let key = k.find_by_test_id(tid).into_iter().next().expect(tid);
        k.node_by_key(key).expect(tid).id
    };
    let send = |b: &mut Bridge<NoData>,
                view: u32,
                kind: u32,
                payload: &str,
                at: f64|
     -> serde_json::Value {
        let len = b.input_write(payload.as_bytes());
        let out_len = b.dispatch(view, kind, len, at) as usize;
        serde_json::from_slice(&b.output[..out_len]).expect("json batch")
    };
    let advance = |b: &mut Bridge<NoData>, at: f64| -> serde_json::Value {
        let out_len = b.advance(at, 0) as usize;
        serde_json::from_slice(&b.output[..out_len]).expect("json batch")
    };
    let log = |b: &Bridge<NoData>| -> String {
        b.host
            .as_ref()
            .unwrap()
            .runner()
            .slot("log")
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap()
    };

    let listens = view_of(&bridge, "listens");
    let claims = view_of(&bridge, "claims");
    let chained = view_of(&bridge, "chained");
    let after_timer = view_of(&bridge, "afterTimer");
    let inherits = view_of(&bridge, "inherits");

    // 1. Listening action answers synchronously -> not prevented.
    let b1 = send(&mut bridge, listens, 10, "4,4,2,2,0.5,mouse,1,4,4", 10.0);
    assert_eq!(b1["prevented"], false);

    // 2. Non-contextmenu event after listening menu never inherits `"prevented"`.
    let bw = send(&mut bridge, listens, 37, "4,4,0,10,0,", 10.0);
    assert!(bw.get("prevented").is_none());

    // 3. Claiming action answers synchronously with preventDefault -> prevented.
    let b2 = send(&mut bridge, claims, 10, "4,4,2,2,0.5,mouse,1,4,4", 20.0);
    assert_eq!(b2["prevented"], true);

    // 4. Due `after(1)` timer calling preventDefault before listening contextmenu -> not prevented.
    let _ = send(
        &mut bridge,
        after_timer,
        29,
        "4,4,2,2,0.5,mouse,1,4,4",
        30.0,
    );
    let b3 = send(
        &mut bridge,
        after_timer,
        10,
        "4,4,2,2,0.5,mouse,1,4,4",
        31.0,
    );
    assert_eq!(b3["prevented"], false);
    assert!(log(&bridge).ends_with("timer;listen;"));

    // 5. Held pointerdown calling preventDefault on the same node (`inherits`) before listening
    //    contextmenu -> not prevented, because only the arriving contextmenu's commands count.
    let _ = send(&mut bridge, inherits, 2, "", 40.0);
    let _ = send(&mut bridge, inherits, 29, "4,4,2,2,0.5,mouse,1,4,4", 40.0);
    let b4 = send(&mut bridge, inherits, 10, "4,4,2,2,0.5,mouse,1,4,4", 40.0);
    assert_eq!(b4["prevented"], false);
    assert!(
        log(&bridge).ends_with("primed;grab;listen;"),
        "log={}",
        log(&bridge)
    );

    // 6. Queued behind a due `change()` task (`chained`) -> no answer (the listener prevents);
    //    the later `advance` running the queued contextmenu answers nothing either.
    let _ = send(&mut bridge, chained, 29, "4,4,2,2,0.5,mouse,1,4,4", 50.0);
    let b5 = send(&mut bridge, chained, 10, "4,4,2,2,0.5,mouse,1,4,4", 50.0);
    assert!(b5.get("prevented").is_none());
    let b5_adv = advance(&mut bridge, 50.0);
    assert!(b5_adv.get("prevented").is_none());
    assert!(log(&bridge).ends_with("changed;claim;"));

    // 7. Refused at NaN inside Runner -> `take_arrival_prevented()` is `None`.
    let runner = bridge.host.as_mut().unwrap().runner_mut();
    let refused = runner.dispatch_at(listens, exact_runner::Event::Contextmenu, f64::NAN);
    assert!(refused.error.is_some());
    assert_eq!(runner.take_arrival_prevented(), None);
}

/// When a due timer pushes host commands before an arriving `contextmenu` poisons the runner
/// during render (clearing `Runner::commands`), `dispatch_at` must return an error batch rather
/// than panicking on `start <= self.commands.len()`.
#[test]
fn contextmenu_render_error_after_due_timer_command_does_not_panic() {
    let src = r#"component App
  state armed = 0
  state n = 1
  action arm(e: PointerEvent)
    armed = armed + 1
  action timerCmd
    focus("target")
    preventDefault()
  task t when armed > 0 key=armed
    after(1, timerCmd)
  action failMenu
    n = -1
  view
    column
      box id="target" testId="target" pointerdown=arm contextmenu=failMenu
      for i in range(n) key=i
        text `${i}`
"#;
    let plan = contract::compile(src).unwrap().encode();
    let mut bridge = Bridge::<NoData>::new();
    bridge.boot(&plan, NoData, 400., 400., "/");

    let target = {
        let k = bridge.host.as_ref().unwrap().runner().kernel();
        let key = k.find_by_test_id("target").into_iter().next().unwrap();
        k.node_by_key(key).unwrap().id
    };
    let send = |b: &mut Bridge<NoData>, kind: u32, payload: &str, at: f64| -> serde_json::Value {
        let len = b.input_write(payload.as_bytes());
        let out_len = b.dispatch(target, kind, len, at) as usize;
        serde_json::from_slice(&b.output[..out_len]).expect("json batch")
    };

    let _ = send(&mut bridge, 29, "4,4,2,2,0.5,mouse,1,4,4", 10.0);
    let batch = send(&mut bridge, 10, "4,4,2,2,0.5,mouse,1,4,4", 11.0);
    assert!(
        batch.get("error").and_then(|v| v.as_str()).is_some(),
        "expected render error batch, got {batch}"
    );
    assert_eq!(batch["prevented"], false);
}

/// A dialog's `cancel` (kind 27) answers whether its own action called `preventDefault()`, which
/// its DOM listener reads to keep the dialog open (LLP 1021 §4). Held behind a due `change()` task,
/// it answers nothing, then or when it runs; so the listener first advances to its arrival,
/// applying each batch the runner yields, and the action it then dispatches still answers.
#[test]
fn a_dialog_cancel_batch_reports_its_own_prevent_default() {
    let src = r#"component App
  state refuse = true
  state armed = 0
  action asked
    if refuse
      preventDefault()
  action allow(e: PointerEvent)
    refuse = false
  action arm(e: PointerEvent)
    armed = armed + 1
  action changed
    refuse = true
  task watch when armed > 0 key=armed
    change(changed)
  view
    column
      box testId="allow" pointerdown=allow
      box testId="arm" pointerdown=arm
      dialog testId="d" cancel=asked
        text "Draft"
"#;
    let plan = contract::compile(src).unwrap().encode();
    let mut bridge = Bridge::<NoData>::new();
    bridge.boot(&plan, NoData, 400., 400., "/");
    let mut send = |test_id: &str, kind: u32, at: f64| -> serde_json::Value {
        let view = {
            let k = bridge.host.as_ref().unwrap().runner().kernel();
            k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
        };
        let len = bridge.input_write(b"4,4,2,2,0.5,mouse,1,4,4");
        let out_len = match kind {
            0 => bridge.advance(at, 0),
            _ => bridge.dispatch(view, kind, len, at),
        } as usize;
        serde_json::from_slice(&bridge.output[..out_len]).expect("json batch")
    };
    assert_eq!(send("d", 27, 10.)["prevented"], true);
    send("allow", 29, 20.);
    assert_eq!(send("d", 27, 20.)["prevented"], false);
    send("arm", 29, 30.);
    assert!(send("d", 27, 30.).get("prevented").is_none(), "held");
    assert!(send("d", 0, 30.).get("prevented").is_none(), "run late");
    send("allow", 29, 40.);
    send("arm", 29, 40.);
    // As the listener does: `changed` runs first, and refuses again.
    for yields in 0.. {
        assert!(yields < 8, "the change task yields once");
        if send("d", 0, 40.).get("needsApply").is_none() {
            break;
        }
    }
    assert_eq!(send("d", 27, 40.)["prevented"], true);
}

/// Draining due `change()` tasks via `advance(at, 0)` before dispatching a cancelable input
/// (`keydown`, `wheel`, `beforeinput`, `pointerdown`, `contextmenu`) lets the input answer
/// synchronously inside its DOM listener while keeping any `change()` task's own `preventDefault()`
/// isolated to the advance batch (#2778).
#[test]
fn cancelable_inputs_answer_synchronously_after_draining_due_change_tasks() {
    let src = r#"component App
  state armed = 0
  state log = ""
  action arm
    armed = armed + 1
  action sneak
    log = `${log}sneak;`
    preventDefault()
  task watch when armed > 0 key=armed
    change(sneak)
  action onKey(k: string)
    log = `${log}key;`
    preventDefault()
    stopPropagation()
  action onWheel(e: WheelEvent)
    log = `${log}wheel;`
    preventDefault()
    stopPropagation()
  action onBefore(e: InputEvent)
    log = `${log}before;`
    preventDefault()
  action onDown(e: PointerEvent)
    log = `${log}down;`
    preventDefault()
    stopPropagation()
  action onMenu(e: PointerEvent)
    log = `${log}menu;`
  view
    column
      button "Arm" testId="arm" press=arm
      box testId="pad" key=onKey wheel=onWheel pointerdown=onDown contextmenu=onMenu
      input value="abc" aria-label="Field" testId="field" beforeinput=onBefore
"#;
    let plan = contract::compile(src).unwrap().encode();
    let mut bridge = Bridge::<NoData>::new();
    let boot_len = bridge.boot(&plan, NoData, 400., 400., "/") as usize;
    assert!(
        bridge.host.is_some(),
        "boot failed: {}",
        String::from_utf8_lossy(&bridge.output[..boot_len])
    );
    let view = |b: &Bridge<NoData>, test_id: &str| {
        let k = b.host.as_ref().unwrap().runner().kernel();
        k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
    };
    let (arm_id, pad_id, field_id) = (
        view(&bridge, "arm"),
        view(&bridge, "pad"),
        view(&bridge, "field"),
    );
    let send = |b: &mut Bridge<NoData>,
                target: u32,
                kind: u32,
                payload: &str,
                at: f64|
     -> serde_json::Value {
        let len = b.input_write(payload.as_bytes());
        let out_len = b.dispatch(target, kind, len, at) as usize;
        serde_json::from_slice(&b.output[..out_len]).expect("json batch")
    };
    let drain = |b: &mut Bridge<NoData>, at: f64| {
        let mut saw_yield = false;
        for _ in 0..8 {
            let out_len = b.advance(at, 0) as usize;
            let batch: serde_json::Value = serde_json::from_slice(&b.output[..out_len]).unwrap();
            if batch.get("needsApply").and_then(|v| v.as_bool()) == Some(true) {
                saw_yield = true;
            } else {
                break;
            }
        }
        assert!(saw_yield, "expected due change() task to yield needsApply");
    };
    let commands = |batch: &serde_json::Value| -> Vec<String> {
        batch["ops"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|op| op["op"] == "command")
            .filter_map(|op| op["name"].as_str().map(str::to_owned))
            .collect()
    };

    let cases: &[(u32, u32, &str, &[&str], Option<bool>, f64)] = &[
        (
            pad_id,
            6,
            "a\nKeyA\nfalse\nfalse",
            &["preventDefault", "stopPropagation"],
            None,
            10.,
        ),
        (
            pad_id,
            37,
            "4,4,0,10,0,",
            &["preventDefault", "stopPropagation"],
            None,
            20.,
        ),
        (
            field_id,
            53,
            "insertText,1,0,1,x0,0,forward,abc",
            &["preventDefault"],
            None,
            30.,
        ),
        (
            pad_id,
            29,
            "4,4,2,2,0.5,mouse,1,4,4",
            &["preventDefault", "stopPropagation"],
            None,
            40.,
        ),
        (pad_id, 10, "4,4,2,2,0.5,mouse,1,4,4", &[], Some(false), 50.),
    ];
    for &(target, kind, payload, want_cmds, want_prevented, at) in cases {
        let _ = send(&mut bridge, arm_id, 0, "", at);
        drain(&mut bridge, at);
        let batch = send(&mut bridge, target, kind, payload, at);
        assert!(
            batch.get("needsApply").is_none(),
            "kind {kind} must run synchronously after drain: {batch}"
        );
        let cmds = commands(&batch);
        for &cmd in want_cmds {
            assert!(
                cmds.iter().any(|c| c == cmd),
                "kind {kind} missing {cmd} in {cmds:?}"
            );
        }
        if let Some(prev) = want_prevented {
            assert_eq!(batch["prevented"], prev, "kind {kind} prevented mismatch");
        }
    }
    let log = bridge
        .host
        .as_ref()
        .unwrap()
        .runner()
        .slot("log")
        .and_then(|v| v.as_str())
        .unwrap();
    assert_eq!(
        log,
        "sneak;key;sneak;wheel;sneak;before;sneak;down;sneak;menu;"
    );
}
