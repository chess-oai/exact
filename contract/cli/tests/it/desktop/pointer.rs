//! End-to-end admission, lifecycle, evidence, reset, and target coverage for
//! `globalPointer` in `@exact/global-shortcuts` (LLP 1133.025 D3a, LLP 1133.002 D14, #1583).

use super::{act, boot_granted, logs, settle, state, App};
use crate::source::{boxed, Source};
use exact_runner::{agent, CallHow, CallOrigin, Dispatch, Event, Outcome, Page, Runner, Work};
use serde_json::{json, Value as Json};
use std::sync::{Arc, Mutex};

const BOTH_GRANTS: &str = "device.global-shortcuts\ndevice.global-pointer\n";

const MARKS: &str = r#"{"kind":"interface","name":"@scratch/marks","names":[
  {"send":"markShortcut","answers":"bool","origin":{"input":["shortcut"]}},
  {"send":"markPointer","answers":"bool","origin":{"input":["pointer"]}},
  {"send":"markWindow","answers":"bool","origin":{"input":["window"]}},
  {"send":"markEither","answers":"bool","origin":{"input":["window","shortcut"]}}
]}"#;

const RECORDER: &str = r#"use globalShortcut, globalshortcut, GlobalShortcut, globalPointer, globalpointerdown, globalpointerup, GlobalPointer, GlobalPointerEvent from "@exact/global-shortcuts"
use markShortcut, markPointer, markWindow, markEither from "@scratch/marks"

component App
  state recording = false
  state other = false
  state edges = 0
  state lastButton = -1
  state lastX = 0
  state lastY = 0
  state pointers = 0
  state thenPointers = 0
  state shortcuts = 0
  state windows = 0
  state either = 0
  state delayedPointers = 0
  resource snap = globalShortcut(id="snap", keys="Control+Alt+K") as shape GlobalShortcut
  resource pointer = globalPointer() when recording as shape GlobalPointer
  resource sibling = globalPointer() when other as shape GlobalPointer
  mutation viaPointer as shape bool then onPointerThen
  mutation viaPointerThen as shape bool then onThenDone
  mutation viaShortcut as shape bool then onShortcut
  mutation viaWindow as shape bool then onWindow
  mutation viaEither as shape bool then onEither
  mutation viaDelayed as shape bool then onDelayed
  tool startTool writes "Start recording." = start
  tool joinOther writes "Join sibling reader." = enableOther
  action start
    recording = true
  action stop
    recording = false
  action enableOther
    other = true
  action refreshPointer
    refresh pointer
  action delayedMark
    send viaDelayed = markPointer()
  action onEdge(e: GlobalPointerEvent)
    edges = edges + 1
    lastButton = e.button
    lastX = e.screenX
    lastY = e.screenY
    send viaPointer = markPointer()
    send viaShortcut = markShortcut()
    send viaWindow = markWindow()
    send viaEither = markEither()
  action onPointerThen
    pointers = pointers + 1
    send viaPointerThen = markPointer()
  action onThenDone
    thenPointers = thenPointers + 1
  action onShortcut
    shortcuts = shortcuts + 1
  action onWindow
    windows = windows + 1
  action onEither
    either = either + 1
  action onDelayed
    delayedPointers = delayedPointers + 1
  view
    column globalshortcut=start globalpointerdown=onEdge globalpointerup=onEdge
      button testId="start" press=start
        text "Start"
      button testId="stop" press=stop
        text "Stop"
      button testId="refresh" press=refreshPointer
        text "Refresh"
      button testId="delayed" press=delayedMark
        text "Delayed"
"#;

fn recorder_app(name: &str, contract: &str) -> App {
    let app = App::new(name);
    let dir = app.0.join("node_modules/@scratch/marks");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("package.json"),
        json!({"name": "@scratch/marks", "version": "1.0.0", "exports": {".": "./exact.json"}})
            .to_string(),
    )
    .unwrap();
    std::fs::write(dir.join("exact.json"), MARKS).unwrap();
    std::fs::write(app.0.join("app.contract"), contract).unwrap();
    std::fs::write(
        app.0.join("app.json"),
        json!({
            "app": {"id": "com.exact.recorder", "name": "Recorder"},
            "controls": [{"kind": "startTool", "title": "Record", "symbol": "record.circle", "tool": "startTool"}]
        })
        .to_string(),
    )
    .unwrap();
    app
}

fn slot_num(r: &Runner<Source>, name: &str) -> f64 {
    match r.slot(name) {
        Some(exact_runner::Value::Number(n)) => *n,
        other => panic!("{name}: {other:?}"),
    }
}

fn press_button(r: &mut Runner<Source>, test_id: &str) {
    let key = r.kernel().find_by_test_id(test_id)[0];
    let id = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(id, Event::Press).unwrap();
}

/// Pumps all pending native requests through `native_work` (mimicking a real host),
/// answering `globalShortcut` as registered, `globalPointer` via `pointer_answer`,
/// and `@scratch/marks` sends with `true`. Returns every dispatched source body.
fn pump(r: &mut Runner<Source>, pointer_answer: impl Fn(&Json) -> Json) -> Vec<Json> {
    let mut reads = Vec::new();
    for _ in 0..16 {
        settle(r);
        let out = r.take_requests();
        if out.is_empty() {
            return reads;
        }
        for out in out {
            let work = r.native_work(&out.request);
            let body: Json = serde_json::from_slice(&out.request.body).unwrap();
            let answer = match work {
                Dispatch::Run(Work::Now(run)) => match run() {
                    Outcome::Response(resp) => {
                        serde_json::from_slice(&resp.body).unwrap_or(json!(null))
                    }
                    Outcome::Failed { message, .. } => {
                        json!({"error": "OperationError", "message": message})
                    }
                    _ => json!(null),
                },
                _ => match body["source"].as_str() {
                    Some("globalShortcut") => {
                        reads.push(body.clone());
                        json!({"id": body["args"]["id"], "keys": body["args"]["keys"], "registered": true, "reason": null})
                    }
                    Some("globalPointer") => {
                        reads.push(body.clone());
                        pointer_answer(&body)
                    }
                    _ => json!(true),
                },
            };
            let resp = exact_runner::Response {
                status: 200,
                headers: Vec::new(),
                body: answer.to_string().into_bytes(),
            };
            r.fulfill(out.ticket, exact_runner::Outcome::Response(resp))
                .unwrap();
        }
    }
    panic!("requests did not settle: {}", logs(r));
}

fn deliver(r: &mut Runner<Source>) {
    pump(r, |_| json!({"listening": true}));
}

fn pointer_edge(button: i32, x: f64, y: f64, ts: f64) -> String {
    json!([{
        "screenX": x, "screenY": y, "button": button,
        "altKey": false, "ctrlKey": false, "metaKey": true, "shiftKey": false,
        "timeStamp": ts
    }])
    .to_string()
}

fn bind_with_releases(r: &mut Runner<Source>) -> Arc<Mutex<Vec<Json>>> {
    let released = Arc::new(Mutex::new(Vec::<Json>::new()));
    let log = released.clone();
    r.native_slot().host(Some(Arc::new(move |body: Vec<u8>, _| {
        if let Ok(v) = serde_json::from_slice::<Json>(&body) {
            if v["release"].is_string() {
                log.lock().unwrap().push(v);
            }
        }
    })));
    r.bind_extensions(&["marks", "global-shortcuts"], &[]);
    released
}

#[test]
fn global_pointer_opens_from_window_or_shortcut_and_refuses_other_origins() {
    let app = recorder_app("pointer-origins", RECORDER);
    let mut r = boot_granted(&app, "macos", BOTH_GRANTS);
    let released = bind_with_releases(&mut r);
    let boot_reads = pump(&mut r, |_| json!({"listening": true}));
    let shortcut_reg = boot_reads
        .iter()
        .find(|b| b["source"] == "globalShortcut")
        .and_then(|b| b["registration"].as_u64())
        .expect("shortcut registration");

    // 1. Tool call cannot open globalPointer.
    let tool = agent::handle(&r, r#"{"op":"state"}"#);
    assert!(tool.contains("startTool"));
    let _ = r.call_tool(
        "startTool",
        "{}",
        CallHow {
            door: "agent".into(),
            ..Default::default()
        },
    );
    let reads = pump(&mut r, |_| json!({"listening": true}));
    assert!(
        !reads.iter().any(|b| b["source"] == "globalPointer"),
        "{reads:?}"
    );
    assert!(
        logs(&r).contains("global-shortcuts.globalPointer: refused, person-required"),
        "{}",
        logs(&r)
    );
    act(&mut r, "stop");
    deliver(&mut r);

    // 2. Control press (foreground and background) cannot open globalPointer.
    let digest = state(&r)["controls"][0]["digest"]
        .as_str()
        .unwrap()
        .to_owned();
    for foreground in [true, false] {
        r.set_page(Page {
            hidden: !foreground,
            ..r.page()
        })
        .unwrap();
        r.press_control(
            "startTool",
            &digest,
            exact_runner::CallHow {
                foreground,
                ..Default::default()
            },
        )
        .unwrap();
        let reads = pump(&mut r, |_| json!({"listening": true}));
        assert!(
            !reads.iter().any(|b| b["source"] == "globalPointer"),
            "fg={foreground}"
        );
        act(&mut r, "stop");
        deliver(&mut r);
    }

    // 3. Hidden window press cannot open globalPointer.
    r.set_page(Page {
        hidden: true,
        ..r.page()
    })
    .unwrap();
    press_button(&mut r, "start");
    let reads = pump(&mut r, |_| json!({"listening": true}));
    assert!(
        !reads.iter().any(|b| b["source"] == "globalPointer"),
        "hidden window press"
    );
    act(&mut r, "stop");
    deliver(&mut r);

    // 4. Shown window press opens globalPointer; Stop releases by number before whole-name release.
    r.set_page(Page {
        hidden: false,
        ..r.page()
    })
    .unwrap();
    press_button(&mut r, "start");
    let reads = pump(&mut r, |_| json!({"listening": true}));
    let ptr_reg1 = reads
        .iter()
        .find(|b| b["source"] == "globalPointer")
        .and_then(|b| b["registration"].as_u64())
        .expect("window press opens globalPointer");
    assert!(ptr_reg1 > shortcut_reg);

    released.lock().unwrap().clear();
    press_button(&mut r, "stop");
    deliver(&mut r);
    let rels = released.lock().unwrap().clone();
    let numbered = json!({"extension": "global-shortcuts", "release": "globalPointer", "args": {}, "registration": ptr_reg1});
    let whole = json!({"extension": "global-shortcuts", "release": "globalPointer"});
    let n_pos = rels
        .iter()
        .position(|v| v == &numbered)
        .expect(&format!("numbered release: {rels:?}"));
    let w_pos = rels
        .iter()
        .position(|v| v == &whole)
        .expect(&format!("whole release: {rels:?}"));
    assert!(
        n_pos < w_pos,
        "numbered release precedes whole-name release: {rels:?}"
    );

    // 5. Registered globalShortcut press (macOS Device origin AND Windows App origin) opens
    //    globalPointer even while the window is hidden.
    for origin in [CallOrigin::Device, CallOrigin::App] {
        r.set_page(Page {
            hidden: true,
            ..r.page()
        })
        .unwrap();
        let snap = r#"["snap", {"id": "snap", "keys": "Control+Alt+K"}]"#;
        r.raise_registered_event(
            shortcut_reg,
            "global-shortcuts",
            "globalshortcut",
            snap,
            origin,
        )
        .unwrap();
        let reads = pump(&mut r, |_| json!({"listening": true}));
        let ptr_reg = reads
            .iter()
            .find(|b| b["source"] == "globalPointer")
            .and_then(|b| b["registration"].as_u64())
            .expect(&format!(
                "shortcut ({origin:?}) opens globalPointer while hidden: {}",
                logs(&r)
            ));
        assert!(ptr_reg > ptr_reg1);
        act(&mut r, "stop");
        deliver(&mut r);
    }

    // 6. Data code calling globalPointer directly (no runner ticket) is always refused person-required.
    let raw = exact_runner::Request::native(
        json!({"extension": "global-shortcuts", "source": "globalPointer", "args": {}})
            .to_string()
            .into_bytes(),
    );
    match r.native_work(&raw) {
        Dispatch::Run(Work::Now(run)) => match run() {
            Outcome::Response(resp) => {
                let v: Json = serde_json::from_slice(&resp.body).unwrap();
                assert_eq!(v["error"], "NotAllowedError", "{v}");
                assert_eq!(v["message"], "person-required", "{v}");
            }
            Outcome::Failed { message, .. } => panic!("unexpected failure: {message}"),
            _ => panic!("unexpected outcome"),
        },
        _ => panic!("expected immediate refusal for data code"),
    }

    // 7. Launch-time active globalPointer is refused person-required.
    let at_launch = RECORDER.replace("state recording = false", "state recording = true");
    let launch_app = recorder_app("pointer-launch", &at_launch);
    let mut r_launch = boot_granted(&launch_app, "macos", BOTH_GRANTS);
    bind_with_releases(&mut r_launch);
    let reads = pump(&mut r_launch, |_| json!({"listening": true}));
    assert!(!reads.iter().any(|b| b["source"] == "globalPointer"));
    assert!(logs(&r_launch).contains("global-shortcuts.globalPointer: refused, person-required"));
}

#[test]
fn global_pointer_edges_carry_pointer_evidence_refresh_and_drop_when_closed() {
    let app = recorder_app("pointer-edges", RECORDER);
    let mut r = boot_granted(&app, "macos", BOTH_GRANTS);
    bind_with_releases(&mut r);
    let boot_reads = pump(&mut r, |_| json!({"listening": true}));
    let shortcut_reg = boot_reads
        .iter()
        .find(|b| b["source"] == "globalShortcut")
        .and_then(|b| b["registration"].as_u64())
        .unwrap();

    // Open via macOS-style Device-origin globalShortcut while window is hidden.
    r.set_page(Page {
        hidden: true,
        ..r.page()
    })
    .unwrap();
    let snap = r#"["snap", {"id": "snap", "keys": "Control+Alt+K"}]"#;
    r.raise_registered_event(
        shortcut_reg,
        "global-shortcuts",
        "globalshortcut",
        snap,
        CallOrigin::Device,
    )
    .unwrap();
    let reads = pump(&mut r, |_| json!({"listening": true}));
    let ptr_reg = reads
        .iter()
        .find(|b| b["source"] == "globalPointer")
        .and_then(|b| b["registration"].as_u64())
        .expect("pointer registration");

    // 1. Both globalpointerdown and globalpointerup carry `pointer` evidence (including while
    //    hidden, and into mutation `then` sends), and never `shortcut` or `window`.
    let down = pointer_edge(1, -120.5, 40.0, 483.2);
    r.raise_registered_event(
        ptr_reg,
        "global-shortcuts",
        "globalpointerdown",
        &down,
        CallOrigin::Device,
    )
    .unwrap();
    deliver(&mut r);
    assert_eq!(slot_num(&r, "edges"), 1.0);
    assert_eq!(slot_num(&r, "lastButton"), 1.0);
    assert_eq!(slot_num(&r, "lastX"), -120.5);
    assert_eq!(slot_num(&r, "lastY"), 40.0);
    assert_eq!(
        slot_num(&r, "pointers"),
        1.0,
        "down carries pointer: {}",
        logs(&r)
    );
    assert_eq!(
        slot_num(&r, "thenPointers"),
        1.0,
        "then keeps pointer: {}",
        logs(&r)
    );
    assert_eq!(
        slot_num(&r, "shortcuts"),
        0.0,
        "pointer never satisfies shortcut"
    );
    assert_eq!(
        slot_num(&r, "windows"),
        0.0,
        "pointer never satisfies window"
    );
    assert_eq!(
        slot_num(&r, "either"),
        0.0,
        "pointer never satisfies window|shortcut"
    );

    // Release edge also carries `pointer` evidence.
    let up = pointer_edge(1, -110.0, 55.0, 520.0);
    r.raise_registered_event(
        ptr_reg,
        "global-shortcuts",
        "globalpointerup",
        &up,
        CallOrigin::Device,
    )
    .unwrap();
    deliver(&mut r);
    assert_eq!(slot_num(&r, "edges"), 2.0);
    assert_eq!(slot_num(&r, "pointers"), 2.0, "up also carries pointer");
    assert_eq!(slot_num(&r, "thenPointers"), 2.0);

    // 2. Evidence stands at 4,999 ms and expires at 5,000 ms on the session clock.
    let at = r.now_ms();
    r.raise_registered_event(
        ptr_reg,
        "global-shortcuts",
        "globalpointerdown",
        &down,
        CallOrigin::Device,
    )
    .unwrap();
    r.advance(at + 4_999.0).unwrap();
    deliver(&mut r);
    assert_eq!(slot_num(&r, "pointers"), 3.0, "admitted at 4,999 ms");
    assert_eq!(
        slot_num(&r, "thenPointers"),
        3.0,
        "then admitted at 4,999 ms"
    );

    let at = r.now_ms();
    r.raise_registered_event(
        ptr_reg,
        "global-shortcuts",
        "globalpointerdown",
        &down,
        CallOrigin::Device,
    )
    .unwrap();
    r.advance(at + 5_000.0).unwrap();
    deliver(&mut r);
    assert_eq!(slot_num(&r, "pointers"), 3.0, "refused at 5,000 ms expiry");
    assert_eq!(slot_num(&r, "thenPointers"), 3.0);

    // 3. Refresh of an already-joined reader after 10s is NOT re-judged.
    let at = r.now_ms();
    r.advance(at + 10_000.0).unwrap();
    act(&mut r, "refreshPointer");
    let refreshed = pump(&mut r, |_| json!({"listening": true}));
    assert!(
        refreshed
            .iter()
            .any(|b| b["source"] == "globalPointer" && b["registration"] == ptr_reg),
        "already-joined reader refreshes under same registration: {refreshed:?}\n{}",
        logs(&r)
    );

    // 4. A second reader joining from a tool is refused without disturbing the first reader.
    let _ = r.call_tool(
        "joinOther",
        "{}",
        CallHow {
            door: "agent".into(),
            ..Default::default()
        },
    );
    let tool_reads = pump(&mut r, |_| json!({"listening": true}));
    assert!(!tool_reads.iter().any(|b| b["source"] == "globalPointer"));
    r.raise_registered_event(
        ptr_reg,
        "global-shortcuts",
        "globalpointerdown",
        &down,
        CallOrigin::Device,
    )
    .unwrap();
    deliver(&mut r);
    assert_eq!(
        slot_num(&r, "pointers"),
        4.0,
        "first reader still carries pointer"
    );

    // 5. Unnumbered and wrong-registration edges are dropped.
    let edges_before = slot_num(&r, "edges");
    let _ = r.raise_module_event(
        "global-shortcuts",
        "globalpointerdown",
        &down,
        CallOrigin::Device,
    );
    let _ = r.raise_registered_event(
        999,
        "global-shortcuts",
        "globalpointerdown",
        &down,
        CallOrigin::Device,
    );
    deliver(&mut r);
    assert_eq!(
        slot_num(&r, "edges"),
        edges_before,
        "unnumbered/bogus edges dropped"
    );

    // 6. Unheard edge queued right before Stop is dropped when the last reader leaves.
    r.raise_registered_event(
        ptr_reg,
        "global-shortcuts",
        "globalpointerdown",
        &down,
        CallOrigin::Device,
    )
    .unwrap();
    act(&mut r, "stop");
    deliver(&mut r);
    assert_eq!(
        slot_num(&r, "edges"),
        edges_before,
        "unheard edge dropped on close"
    );

    // 7. A registration whose host answered `listening: false` drops its edges.
    r.set_page(Page {
        hidden: false,
        ..r.page()
    })
    .unwrap();
    press_button(&mut r, "start");
    let reads = pump(&mut r, |_| json!({"listening": false}));
    let failed_reg = reads
        .iter()
        .find(|b| b["source"] == "globalPointer")
        .and_then(|b| b["registration"].as_u64())
        .unwrap();
    let _ = r.raise_registered_event(
        failed_reg,
        "global-shortcuts",
        "globalpointerdown",
        &down,
        CallOrigin::Device,
    );
    deliver(&mut r);
    assert_eq!(
        slot_num(&r, "edges"),
        edges_before,
        "listening:false drops edges"
    );
}

#[test]
fn global_pointer_releases_on_runtime_reset_and_drops_pre_reload_edges() {
    let app = recorder_app("pointer-reset", RECORDER);
    let plan = contract::compile_path(&app.0.join("app.contract")).unwrap();
    let mut first = boot_granted(&app, "macos", BOTH_GRANTS);
    let released = bind_with_releases(&mut first);
    pump(&mut first, |_| json!({"listening": true}));
    press_button(&mut first, "start");
    let reads = pump(&mut first, |_| json!({"listening": true}));
    let ptr_reg = reads
        .iter()
        .find(|b| b["source"] == "globalPointer")
        .and_then(|b| b["registration"].as_u64())
        .expect("pointer registration");

    // Carry across reload: globalPointer's registration is NOT carried as live.
    let carried = first.carry();
    assert!(
        !carried.live_registrations.contains(&ptr_reg),
        "globalPointer must not survive reset: {:?}",
        carried.live_registrations
    );
    released.lock().unwrap().clear();
    drop(first);

    let rels = released.lock().unwrap().clone();
    let numbered = json!({"extension": "global-shortcuts", "release": "globalPointer", "args": {}, "registration": ptr_reg});
    let whole = json!({"extension": "global-shortcuts", "release": "globalPointer"});
    assert!(
        rels.contains(&numbered),
        "drop sends numbered release: {rels:?}"
    );
    assert!(rels.contains(&whole), "drop sends whole release: {rels:?}");

    // Replacement runner drops any late edge naming the pre-reload registration.
    let mut next = Runner::boot_carrying(
        plan,
        boxed(super::Grants(BOTH_GRANTS)),
        exact_kernel::Kernel::with_monospace(),
        &carried,
        Default::default(),
        "/",
    )
    .unwrap();
    next.set_module_target("macos");
    bind_with_releases(&mut next);
    let down = pointer_edge(0, 10.0, 20.0, 100.0);
    let _ = next.raise_registered_event(
        ptr_reg,
        "global-shortcuts",
        "globalpointerdown",
        &down,
        CallOrigin::Device,
    );
    deliver(&mut next);
    assert_eq!(slot_num(&next, "edges"), 0.0, "pre-reload edge dropped");
}

#[test]
fn global_pointer_target_support_grant_isolation_and_web_separation() {
    // 1. An app using only globalShortcut has NO listed rows (does not taint web builds or cohorts).
    let shortcut_only = App::new("shortcut-only-web");
    std::fs::write(
        shortcut_only.0.join("app.contract"),
        r#"use globalShortcut, GlobalShortcut from "@exact/global-shortcuts"
component App
  resource sc = globalShortcut(id="snap", keys="Control+Alt+K") as shape GlobalShortcut
  view
    text sc.keys
"#,
    )
    .unwrap();
    let sc_plan = contract::compile_path(&shortcut_only.0.join("app.contract")).unwrap();
    assert_eq!(
        exact_runner::runner::scan_listed(&sc_plan).unwrap(),
        None,
        "unused globalPointer must not enter plan.modules"
    );

    // 2. An app using globalPointer has a listed row (refused by web builds via scan_listed).
    let app = recorder_app("pointer-targets", RECORDER);
    let ptr_plan = contract::compile_path(&app.0.join("app.contract")).unwrap();
    assert_eq!(
        exact_runner::runner::scan_listed(&ptr_plan)
            .unwrap()
            .as_deref(),
        Some("@exact/global-shortcuts.globalPointer")
    );

    // 3. Unsupported targets refuse globalPointer with NotSupportedError even from a shown press.
    for target in ["linux", "ios", "android", "tvos", "terminal"] {
        let mut r = boot_granted(&app, target, BOTH_GRANTS);
        bind_with_releases(&mut r);
        deliver(&mut r);
        press_button(&mut r, "start");
        let reads = pump(&mut r, |_| json!({"listening": true}));
        assert!(
            !reads.iter().any(|b| b["source"] == "globalPointer"),
            "{target} must not dispatch globalPointer"
        );
    }

    // 4. Windows supports globalPointer when bound.
    let mut win = boot_granted(&app, "windows", BOTH_GRANTS);
    bind_with_releases(&mut win);
    deliver(&mut win);
    press_button(&mut win, "start");
    let win_reads = pump(&mut win, |_| json!({"listening": true}));
    assert!(
        win_reads.iter().any(|b| b["source"] == "globalPointer"),
        "windows dispatches globalPointer: {}",
        logs(&win)
    );

    // 5. Grant isolation: device.global-shortcuts alone does NOT admit globalPointer.
    let mut no_ptr_grant = boot_granted(&app, "macos", "device.global-shortcuts\n");
    bind_with_releases(&mut no_ptr_grant);
    deliver(&mut no_ptr_grant);
    press_button(&mut no_ptr_grant, "start");
    let reads = pump(&mut no_ptr_grant, |_| json!({"listening": true}));
    assert!(!reads.iter().any(|b| b["source"] == "globalPointer"));
    assert!(
        logs(&no_ptr_grant).contains("grant-missing"),
        "expected grant-missing: {}",
        logs(&no_ptr_grant)
    );
}
