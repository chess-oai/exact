//! Work a data source holds: parked by the bridge until the source releases
//! it, and let go with the request it was for.
use super::*;

/// The host work these tests hand out (LLP 1047.001 D12).
struct TestWork;
impl exact_runner::HostWork for TestWork {}

/// Holds every call it is asked for until `release` names one.
#[derive(Clone, Default)]
struct Holding(Arc<Mutex<(u64, Option<u64>)>>);

impl DataSource for Holding {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        let mut asked = self.0.lock().unwrap();
        asked.0 += 1;
        Ok(Answer::Later(
            exact_runner::Request::continuation::<TestWork>(asked.0),
        ))
    }
    fn dispatch(&mut self, _: u64, _: &Store) -> exact_runner::Dispatch {
        if self.0.lock().unwrap().1 == Some(0) {
            return exact_runner::Dispatch::Again;
        }
        exact_runner::Dispatch::Held
    }
    fn release(&mut self, _: &Store) -> Vec<(u64, exact_runner::Dispatch)> {
        let token = self.0.lock().unwrap().1.take_if(|t| *t != 0);
        token
            .map(|t| vec![(t, exact_runner::Dispatch::Again)])
            .unwrap_or_default()
    }
    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        _: exact_runner::Outcome,
    ) -> Result<Answer, DataError> {
        Ok(Answer::Now(Value::Number(1.0)))
    }
}

fn press(bridge: &mut Bridge<Holding>, test_id: &str) {
    let kernel = bridge.host.as_ref().unwrap().runner().kernel();
    let view = kernel
        .node_by_key(kernel.find_by_test_id(test_id)[0])
        .unwrap()
        .id;
    bridge.dispatch(view, 0, 0, 0.0);
}

/// A held request newer arguments replaced goes with them; the one still in
/// flight stays parked, and runs when its source releases it.
#[test]
fn a_held_request_the_runner_let_go_is_not_kept() {
    let plan = contract::compile("component App\n  state n = 0\n  state m = 0\n  resource item = item(n) as shape number\n  action bump\n    n = n + 1\n  action nudge\n    m = m + 1\n  view\n    column\n      button press=bump testId=\"bump\"\n        text `${n}`\n      button press=nudge testId=\"nudge\"\n        text `${m}`\n").unwrap().encode();
    let source = Holding::default();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, source.clone(), Hooks::none(), 390.0, 844.0);
    bridge.data_ready();
    assert_eq!(bridge.parked.len(), 1);
    for _ in 0..3 {
        press(&mut bridge, "bump");
    }
    assert_eq!(source.0.lock().unwrap().0, 4);
    let parked: Vec<u64> = bridge.parked.keys().copied().collect();
    assert_eq!(parked, [4], "only the request in flight is parked");
    // A commit that changes nothing it reads keeps it, until released.
    press(&mut bridge, "nudge");
    assert!(bridge.parked.contains_key(&4));
    source.0.lock().unwrap().1 = Some(4);
    press(&mut bridge, "nudge");
    assert!(bridge.parked.is_empty(), "a request released runs");
}

#[test]
fn agent_holds_releases_and_carries_a_source_hold_across_reload() {
    let hold = r#"{"op":"prefer","faults":{"holdSource":"feed"}}"#;
    let rel = r#"{"\u006fp":"prefer","op":"settle","faults":{"releaseSource":"feed"}}"#;
    let src = "component App\n  resource item = feed() as shape number transient\n  view\n    text `${pending(item)}:${current(item)}:${item}`\n";
    let bytes = contract::compile(src).unwrap().encode();
    let (feed, mut b) = (Holding(Arc::new(Mutex::new((0, Some(0))))), Bridge::new());
    let ask = |b: &mut Bridge<Holding>, q: &str, ext: bool| -> serde_json::Value {
        let n = b.input_write(q.as_bytes());
        let n = if ext { b.extension(n) } else { b.agent(n) } as usize;
        serde_json::from_slice(b.output_bytes(n)).unwrap()
    };
    let state = |b: &mut _| ask(b, r#"{"op":"state"}"#, false);
    let tree = |b: &mut _| ask(b, r#"{"op":"tree"}"#, false).to_string();
    b.launch_facts.faults = Some(String::new());
    b.boot(&bytes, feed.clone(), Hooks::none(), 390., 844.);
    assert!(ask(&mut b, hold, false)["faults"][0]["family"] == "holdSource");
    b.data_ready();
    for hits in [1u64, 2] {
        if hits == 2 {
            let old = b.host.as_ref().unwrap().runner();
            let (ok, retry) = (old.faults().arm("/old", Some(2)).is_ok(), old.fetch_fault());
            b.boot(&bytes, feed.clone(), Hooks::none(), 390., 844.);
            assert!(ok && retry("/old").is_some());
        }
        b.pump(0.0);
        let s = state(&mut b);
        assert!(s["pending"][0]["hold"] == "source" && s["faults"][0]["hits"] == hits);
        assert!(tree(&mut b).contains("true:false:0"));
    }
    let r = ask(&mut b, rel, false);
    assert!(r["error"] == "release source is unavailable on this host" && r["ops"].is_null());
    let r = b.host.as_ref().unwrap().runner();
    assert!(r.fetch_fault()("/old").is_some() && r.fetch_fault()("/old").is_none());
    let slow = r#"{"op":"prefer","faults":{"hold":"/slow"}}"#;
    let mix = r#"{"op":"prefer","faults":{"holdSource":"feed","drop\u0053tream":"/absent","release":"/slow"}}"#;
    assert!(ask(&mut b, slow, false)["error"].is_null());
    let combined = |r: serde_json::Value| r["error"].to_string().contains("combined");
    assert!(combined(ask(&mut b, mix, true)) && combined(ask(&mut b, mix, false)));
    let out = ask(&mut b, rel, true);
    assert!(out["error"].is_null() && out["ops"].is_array());
    let log = ask(&mut b, r#"{"op":"logs"}"#, false)["lines"].to_string();
    assert!(log.rfind("driver fault): /old").unwrap() < log.find("its kept answer").unwrap());
    let s = state(&mut b);
    assert!(tree(&mut b).contains("false:true:1") && s["pending"] == serde_json::json!([]));
    assert!(s["faults"][1]["prefix"] == "/slow" && s["faults"][1]["armed"] == true);
    assert!(ask(&mut b, rel, true)["error"] == "release source feed: no hold is armed for feed");
    let fail = r#"{"op":"prefer","faults":{"failSource":"feed","times":1,"message":"boom"}}"#;
    assert!(ask(&mut b, fail, false)["error"].is_null());
    let refused = "component App\n  resource item = feed() as shape number transient\n  state h = 0\n  view\n    column\n      text `${item}`\n      list virtualized=true height=99 estimated-item-height=h\n        for x in range(1) key=x\n          text \"x\"\n";
    let refused = contract::compile(refused).unwrap().encode();
    b.boot(&refused, feed.clone(), Hooks::none(), 390., 844.);
    assert!(state(&mut b)["faults"][2]["left"] == 1);
    b.boot(&bytes, feed.clone(), Hooks::none(), 390., 844.);
    let s = state(&mut b);
    assert!(s["failed"]["item"].to_string().contains("boom") && s["faults"][2]["hits"] == 1);
    b.boot(&bytes, feed.clone(), Hooks::none(), 390., 844.);
    b.pump(0.0);
    assert!(tree(&mut b).contains("false:true:1") && state(&mut b)["failed"].is_null());
}

#[test]
fn prepare_and_commit_plan_preserves_one_shot_faults_spent_during_candidate_boot() {
    let src = "component App\n  resource item = feed() as shape number transient\n  view\n    text `${item}`\n";
    let bytes = contract::compile(src).unwrap().encode();
    let (feed, mut b) = (Holding(Arc::new(Mutex::new((0, Some(0))))), Bridge::new());
    let ask = |b: &mut Bridge<Holding>, q: &str| -> serde_json::Value {
        let n = b.input_write(q.as_bytes());
        let n = b.agent(n) as usize;
        serde_json::from_slice(b.output_bytes(n)).unwrap()
    };
    b.launch_facts.faults = Some(String::new());
    b.boot(&bytes, feed.clone(), Hooks::none(), 390., 844.);
    b.data_ready();
    b.pump(0.0);

    let fail = r#"{"op":"prefer","faults":{"failSource":"feed","times":1,"message":"boom"}}"#;
    assert!(ask(&mut b, fail)["error"].is_null());
    let next_src = "component App\n  resource item2 = feed() as shape number transient\n  view\n    text `${item2}`\n";
    let next_bytes = contract::compile(next_src).unwrap().encode();
    let n = b.input_write(&next_bytes);
    let prep = b.prepare_plan(n, feed.clone(), Hooks::none(), 390., 844.) as usize;
    assert!(
        serde_json::from_slice::<serde_json::Value>(b.output_bytes(prep)).unwrap()["error"]
            .is_null()
    );
    let committed = b.commit_plan() as usize;
    assert!(
        serde_json::from_slice::<serde_json::Value>(b.output_bytes(committed)).unwrap()["error"]
            .is_null()
    );
    let s = ask(&mut b, r#"{"op":"state"}"#);
    assert_eq!(s["faults"][0]["hits"], 1, "{s}");
    assert_eq!(s["faults"][0]["left"], 0, "{s}");
    assert!(s["failed"]["item2"].to_string().contains("boom"), "{s}");
}

#[test]
fn prepare_and_commit_plan_does_not_charge_rearmed_identical_fault() {
    let src = "component App\n  resource item = feed() as shape number transient\n  view\n    text `${item}`\n";
    let bytes = contract::compile(src).unwrap().encode();
    let (feed, mut b) = (Holding(Arc::new(Mutex::new((0, Some(0))))), Bridge::new());
    let ask = |b: &mut Bridge<Holding>, q: &str| -> serde_json::Value {
        let n = b.input_write(q.as_bytes());
        let n = b.agent(n) as usize;
        serde_json::from_slice(b.output_bytes(n)).unwrap()
    };
    b.launch_facts.faults = Some(String::new());
    b.boot(&bytes, feed.clone(), Hooks::none(), 390., 844.);
    b.data_ready();
    b.pump(0.0);

    let fail = r#"{"op":"prefer","faults":{"failSource":"feed","times":1,"message":"boom"}}"#;
    assert!(ask(&mut b, fail)["error"].is_null());
    let next_src = "component App\n  resource item2 = feed() as shape number transient\n  view\n    text `${item2}`\n";
    let next_bytes = contract::compile(next_src).unwrap().encode();
    let n = b.input_write(&next_bytes);
    let prep = b.prepare_plan(n, feed.clone(), Hooks::none(), 390., 844.) as usize;
    assert!(
        serde_json::from_slice::<serde_json::Value>(b.output_bytes(prep)).unwrap()["error"]
            .is_null()
    );
    // Live session re-arms an identical rule before the prepared candidate commits.
    assert!(ask(&mut b, fail)["error"].is_null());
    let committed = b.commit_plan() as usize;
    assert!(
        serde_json::from_slice::<serde_json::Value>(b.output_bytes(committed)).unwrap()["error"]
            .is_null()
    );
    let s = ask(&mut b, r#"{"op":"state"}"#);
    assert_eq!(s["faults"][0]["left"], 1, "{s}");
    assert_eq!(s["faults"][0]["hits"], 0, "{s}");
    assert_eq!(s["faults"][0]["failureHits"], 1, "{s}");
    // A subsequent boot must consume the newly armed rule instead of escaping it.
    b.boot(&next_bytes, feed.clone(), Hooks::none(), 390., 844.);
    let s2 = ask(&mut b, r#"{"op":"state"}"#);
    assert_eq!(s2["faults"][0]["left"], 0, "{s2}");
    assert_eq!(s2["faults"][0]["hits"], 1, "{s2}");
    assert_eq!(s2["faults"][0]["failureHits"], 2, "{s2}");
    assert!(s2["failed"]["item2"].to_string().contains("boom"), "{s2}");
}

#[test]
fn apple_batch_carries_needs_apply_for_buffered_answer_source_with_change_task() {
    let src = "component App\n  state applied = 0\n  resource n = feed(\"n\") as shape number\n  action apply\n    applied = n\n  task react key=n\n    change(apply)\n  view\n    text `${n}:${applied}`\n";
    let bytes = contract::compile(src).unwrap().encode();
    let (feed, mut b) = (Holding(Arc::new(Mutex::new((0, Some(0))))), Bridge::new());
    b.launch_facts.faults = Some(String::new());
    b.boot(&bytes, feed.clone(), Hooks::none(), 390., 844.);
    b.data_ready();
    b.pump(0.0);
    b.advance(0.0, 2);

    let q = r#"{"op":"prefer","faults":{"answerSource":"feed","value":5}}"#;
    let n = b.input_write(q.as_bytes());
    let out = b.agent(n) as usize;
    assert!(
        serde_json::from_slice::<serde_json::Value>(b.output_bytes(out)).unwrap()["error"]
            .is_null()
    );

    // JSON wire: `land_then` yields `needsApply: true` for the source update,
    // then `change(apply)` runs and yields `needsApply: true`, then settles.
    let n1 = b.advance(0.0, 2) as usize;
    let b1: serde_json::Value = serde_json::from_slice(b.output_bytes(n1)).unwrap();
    assert_eq!(b1["needsApply"], true, "{b1}");
    assert_eq!(
        b.host.as_ref().unwrap().runner().slot("applied"),
        Some(&exact_runner::Value::Number(1.0))
    );
    let n2 = b.advance(0.0, 2) as usize;
    let b2: serde_json::Value = serde_json::from_slice(b.output_bytes(n2)).unwrap();
    assert_eq!(b2["needsApply"], true, "{b2}");
    assert_eq!(
        b.host.as_ref().unwrap().runner().slot("applied"),
        Some(&exact_runner::Value::Number(5.0))
    );
    let n3 = b.advance(0.0, 2) as usize;
    let b3: serde_json::Value = serde_json::from_slice(b.output_bytes(n3)).unwrap();
    assert!(b3["needsApply"].is_null(), "{b3}");

    // Binary wire: `FLAG_NEEDS_APPLY` (bit 22) is set on `advance` until done.
    let q2 = r#"{"op":"prefer","faults":{"answerSource":"feed","value":9}}"#;
    let n = b.input_write(q2.as_bytes());
    let _ = b.agent(n);
    let _wire = crate::batch::bind_binary_wire(true);
    let read_flags = |raw: &[u8]| {
        assert!(raw.len() >= 10 && raw[0..2] == [0xEB, 0x01]);
        u32::from_le_bytes([raw[6], raw[7], raw[8], raw[9]])
    };
    let nb1 = b.advance(100.0, 0) as usize;
    assert_ne!(read_flags(b.output_bytes(nb1)) & (1 << 22), 0);
    let nb2 = b.advance(100.0, 0) as usize;
    assert_ne!(read_flags(b.output_bytes(nb2)) & (1 << 22), 0);
    let nb3 = b.advance(100.0, 0) as usize;
    assert_eq!(read_flags(b.output_bytes(nb3)) & (1 << 22), 0);
    assert_eq!(
        b.host.as_ref().unwrap().runner().slot("applied"),
        Some(&exact_runner::Value::Number(9.0))
    );
}

#[test]
fn dialog_cancel_emits_cancelable_prop_and_filters_non_arrival_prevent_default() {
    let plan = contract::compile(
        r#"component App
  state dirty = true
  state armed = false
  state log = ""
  action arm
    armed = true
  action onArmed
    log = `${log}armed;`
    preventDefault()
  task react key=armed
    change(onArmed)
  action onCancel
    log = `${log}cancel;`
    if dirty
      preventDefault()
  action allowClose
    dirty = false
  action onPassive
    log = `${log}passive;`
  view
    column
      button testId="arm" press=arm
        text "Arm"
      button testId="allow" press=allowClose
        text "Allow"
      dialog id="blocking" testId="blocking" cancel=onCancel
        text "Blocking"
      dialog id="passive" testId="passive" cancel=onPassive
        text "Passive"
"#,
    )
    .unwrap()
    .encode();

    let (feed, mut b) = (Holding(Arc::new(Mutex::new((0, None)))), Bridge::new());
    let out = b.boot(&plan, feed, Hooks::none(), 320.0, 480.0) as usize;
    let boot: serde_json::Value = serde_json::from_slice(b.output_bytes(out)).unwrap();
    // Settle initial `change(onArmed)` at boot before dispatching cancel.
    b.advance(0.0, 2);
    let ops = boot["ops"].as_array().unwrap();
    let blocking = ops
        .iter()
        .find(|o| o["op"] == "create" && o["props"]["testId"] == "blocking")
        .unwrap();
    let passive = ops
        .iter()
        .find(|o| o["op"] == "create" && o["props"]["testId"] == "passive")
        .unwrap();
    let arm = ops
        .iter()
        .find(|o| o["op"] == "create" && o["props"]["testId"] == "arm")
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let allow = ops
        .iter()
        .find(|o| o["op"] == "create" && o["props"]["testId"] == "allow")
        .unwrap()["id"]
        .as_u64()
        .unwrap() as u32;
    let blocking_id = blocking["id"].as_u64().unwrap() as u32;

    assert_eq!(blocking["props"]["cancelableCancel"], "true");
    assert!(passive["props"].get("cancelableCancel").is_none());

    let has_prevent = |v: &serde_json::Value| {
        v["ops"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["op"] == "command" && o["name"] == "preventDefault")
    };

    // 1. Arriving cancel that calls preventDefault() emits command("preventDefault").
    let out = b.dispatch(blocking_id, 27, 0, 10.0) as usize;
    let b1: serde_json::Value = serde_json::from_slice(b.output_bytes(out)).unwrap();
    assert!(has_prevent(&b1), "{b1}");

    // 2. Arriving cancel that does not call preventDefault() omits command("preventDefault").
    b.dispatch(allow, 0, 0, 20.0);
    let out = b.dispatch(blocking_id, 27, 0, 30.0) as usize;
    let b2: serde_json::Value = serde_json::from_slice(b.output_bytes(out)).unwrap();
    assert!(!has_prevent(&b2), "{b2}");

    // 3. When a due change() task yields needsApply ahead of cancel and emits preventDefault(),
    //    the yielded batch strips preventDefault so the host does not falsely veto.
    b.dispatch(arm, 0, 0, 40.0);
    let out = b.dispatch(blocking_id, 27, 0, 40.0) as usize;
    let b3: serde_json::Value = serde_json::from_slice(b.output_bytes(out)).unwrap();
    assert_eq!(b3["needsApply"], true, "{b3}");
    assert!(
        !has_prevent(&b3),
        "due change's preventDefault must not masquerade as cancel's: {b3}"
    );
}
