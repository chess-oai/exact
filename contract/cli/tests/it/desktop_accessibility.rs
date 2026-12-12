//! `@exact/desktop-accessibility` (LLP 1133.025 D1a): grant enforcement,
//! listed input-origin admission (`window`, `shortcut`, `pointer`), macOS
//! trust status & prompt/denied refusal without tickets, Windows granted
//! behavior, bound/unbound `prefer extension` semantics, native binding
//! selection, and web refusal (`web-listed-input`).

use crate::scratch::copy_tree;
use crate::source::{boxed, Source};
use exact_kernel::ViewId;
use exact_runner::{
    agent, CallOrigin, Dispatch, Event, Outcome, Page, Reply, Response, Runner, Work,
};
use serde_json::{json, Value as Json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const APP: &str = r#"use elementAtPoint, accessibilityStatus, requestAccessibility, AccessibleElement, AccessibilityStatus from "@exact/desktop-accessibility"
use globalShortcut, globalshortcut, globalshortcutup, GlobalShortcut from "@exact/global-shortcuts"

component App
  resource ax = accessibilityStatus() as shape AccessibilityStatus
  resource snap = globalShortcut(id="snap", keys="Control+Alt+K") as shape GlobalShortcut
  mutation hit as shape AccessibleElement
  mutation requested as shape AccessibilityStatus
  action lookup
    send hit = elementAtPoint(x=12, y=34)
  action lift(id: string)
    send hit = elementAtPoint(x=12, y=34)
  action setup
    send requested = requestAccessibility()
  tool runTool writes "Try lookup from a tool." = lookup
  view
    column globalshortcut=lookup globalshortcutup=lift
      button testId="lookup" press=lookup
        text "Lookup"
      button testId="setup" press=setup
        text "Setup"
"#;

struct App(PathBuf);

impl App {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "exact-desktop-accessibility-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        let packages = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages");
        for pkg in ["desktop-accessibility", "global-shortcuts"] {
            copy_tree(
                &packages.join(pkg),
                &path.join("node_modules/@exact").join(pkg),
            );
        }
        std::fs::write(path.join("app.contract"), APP).unwrap();
        Self(path.canonicalize().unwrap())
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Grants(&'static str);
impl exact_runner::DataSource for Grants {
    fn query(
        &mut self,
        source: &str,
        _: &[exact_runner::Value],
    ) -> Result<exact_runner::Value, exact_runner::DataError> {
        Err(exact_runner::DataError::UnknownSource(source.into()))
    }
    fn grants(&self) -> &str {
        self.0
    }
}

fn boot(app: &App, target: &str, grants: &'static str) -> Runner<Source> {
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let mut r = Runner::boot(
        plan,
        boxed(Grants(grants)),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.set_module_target(target);
    settle(&mut r);
    r
}

fn settle<D: exact_runner::DataSource>(r: &mut Runner<D>) {
    for _ in 0..8 {
        let at = r.now_ms();
        r.advance(at).unwrap();
        if r.apply_announced().0.is_empty() {
            break;
        }
    }
}

fn op(r: &mut Runner<Source>, body: Json) -> Result<String, String> {
    let raw = body.to_string();
    if let Some((_, res)) = r.extension_agent(&raw) {
        settle(r);
        return res;
    }
    let reply = agent::answer(r, &raw).expect("agent op").0;
    settle(r);
    let parsed: Json = serde_json::from_str(&reply).unwrap_or_default();
    match parsed["error"].as_str() {
        Some(error) => Err(error.to_owned()),
        None => Ok(reply),
    }
}

fn tap(r: &mut Runner<Source>, test_id: &str) {
    let tree: Json = serde_json::from_str(&agent::handle(r, r#"{"op":"tree"}"#)).unwrap();
    let id = tree["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["props"]["testId"] == test_id)
        .and_then(|n| n["id"].as_u64())
        .unwrap_or_else(|| panic!("no {test_id} in tree"));
    r.dispatch(id as ViewId, Event::Press).unwrap();
    settle(r);
}

fn state(r: &Runner<Source>) -> Json {
    serde_json::from_str(&agent::handle(r, r#"{"op":"state"}"#)).unwrap()
}

fn logs(r: &Runner<Source>) -> String {
    agent::handle(r, r#"{"op":"logs"}"#)
}

fn hit_json(name: &str) -> Json {
    json!({
        "role": "button",
        "name": name,
        "frame": { "x": 10, "y": 20, "width": 80, "height": 28 },
        "app": { "name": "Preview", "bundleId": "com.apple.Preview", "pid": 42 }
    })
}

fn ok_response(body: Json) -> Outcome {
    Outcome::Response(Response {
        status: 200,
        headers: Vec::new(),
        body: body.to_string().into_bytes(),
    })
}

fn pump(r: &mut Runner<Source>) -> Vec<Json> {
    let mut sent = Vec::new();
    for _ in 0..8 {
        settle(r);
        let out = r.take_requests();
        if out.is_empty() {
            break;
        }
        for req in out {
            let body: Json = serde_json::from_slice(&req.request.body).unwrap();
            sent.push(body);
            let outcome = match r.native_work(&req.request) {
                Dispatch::Run(Work::Now(work)) => work(),
                Dispatch::Run(Work::Later(work)) => {
                    let slot = Arc::new(Mutex::new(None));
                    let out = slot.clone();
                    work(Reply::new(move |o| *out.lock().unwrap() = Some(o)));
                    let answer = slot.lock().unwrap().take().expect("settled");
                    answer
                }
                _ => panic!("unexpected module dispatch"),
            };
            r.fulfill(req.ticket, outcome).unwrap();
        }
    }
    sent
}

#[test]
fn desktop_builds_bind_windows_implementation_declare_apple_and_mark_listed() {
    let app = App::new("bindings");
    let win = contract::native::bound(&app.0, &["desktop-accessibility"], "windows").unwrap();
    assert_eq!(win.len(), 1);
    assert_eq!(win[0].class, "DesktopAccessibility");
    assert!(
        win[0]
            .root
            .ends_with("desktop-accessibility/windows/lib.rs"),
        "{}",
        win[0].root.display()
    );

    for other in ["linux", "ios", "android", "tvos"] {
        let none = contract::native::bound(&app.0, &["desktop-accessibility"], other).unwrap();
        assert!(none.is_empty(), "{other}: {none:?}");
    }

    // Plan carries listed elementAtPoint at revision 2 (refused on web by web-listed-input)
    // and declares macos + windows as its implementation targets.
    let plan = contract::compile_path(&app.0.join("app.contract")).unwrap();
    let listed = exact_runner::runner::scan_listed(&plan).unwrap();
    assert_eq!(
        listed.as_deref(),
        Some("@exact/desktop-accessibility.elementAtPoint")
    );
    assert!(exact_runner::runner::LISTED_INPUT_REVISION >= 2);
    let hit_row = plan
        .modules
        .iter()
        .find(|m| plan.str(m.declared) == "elementAtPoint")
        .expect("elementAtPoint row");
    let sub: Json = serde_json::from_str(plan.str(hit_row.substitute)).unwrap();
    assert_eq!(
        sub["origin"],
        json!({ "input": ["window", "shortcut", "pointer"] })
    );
    assert_eq!(sub["permission"]["name"], "accessibility");
    assert!(
        sub.get("default").is_none(),
        "elementAtPoint must declare no fixture default"
    );
}

#[test]
fn macos_trust_permissions_and_scripted_vs_unbound_hits() {
    let app = App::new("macos-drive");
    let grants = "device.accessibility\ndevice.global-shortcuts\n";
    let mut r = boot(&app, "macos", grants);

    // Starts granted on macOS fixture; without prefer extension, unbound drive fails NotSupportedError.
    assert!(
        format!("{:?}", r.resource("ax")).contains("granted")
            && format!("{:?}", r.resource("ax")).contains("Bool(true)")
    );
    assert_eq!(
        state(&r)["extensions"]["desktop-accessibility"]["permission"],
        "granted"
    );

    tap(&mut r, "lookup");
    assert!(
        !format!("{:?}", r.slot("hit")).contains("Record"),
        "unbound drive must not fabricate a fixture hit: {:?}",
        r.slot("hit")
    );
    assert!(
        logs(&r).contains("NotSupportedError") && logs(&r).contains("no implementation bound"),
        "{}",
        logs(&r)
    );

    // Scripting a hit via prefer extension returns it from a showing window press.
    op(
        &mut r,
        json!({ "op": "prefer", "extension": { "desktop-accessibility.elementAtPoint": hit_json("Share") } }),
    )
    .unwrap();
    tap(&mut r, "lookup");
    let shown = format!("{:?}", r.slot("hit"));
    assert!(
        shown.contains("Share") && shown.contains("Preview"),
        "{shown}"
    );

    // Hidden window press is refused person-required even with preferred value set.
    op(
        &mut r,
        json!({ "op": "prefer", "extension": { "desktop-accessibility.elementAtPoint": hit_json("ShouldNotLand") } }),
    )
    .unwrap();
    r.set_page(Page {
        hidden: true,
        ..r.page()
    })
    .unwrap();
    tap(&mut r, "lookup");
    assert!(logs(&r).contains("person-required"), "{}", logs(&r));
    assert!(!format!("{:?}", r.slot("hit")).contains("ShouldNotLand"));
    r.set_page(Page {
        hidden: false,
        ..r.page()
    })
    .unwrap();

    // Non-input callers (direct action without press) are refused person-required.
    let _ = r.act("lookup", Vec::new());
    settle(&mut r);
    assert!(!format!("{:?}", r.slot("hit")).contains("ShouldNotLand"));

    // Permission prompt refuses elementAtPoint with whilePrompt without opening a ticket,
    // while requestAccessibility opens a permission ticket and updates live status.
    op(
        &mut r,
        json!({ "op": "prefer", "permission": { "accessibility": "prompt" } }),
    )
    .unwrap();
    assert_eq!(
        state(&r)["extensions"]["desktop-accessibility"]["permission"],
        "prompt"
    );
    assert!(format!("{:?}", r.resource("ax")).contains("prompt"));

    tap(&mut r, "lookup");
    assert!(
        r.device_holds().is_empty(),
        "listed elementAtPoint must never open a ticket"
    );
    assert!(
        logs(&r).contains("requestAccessibility first"),
        "{}",
        logs(&r)
    );
    assert!(!format!("{:?}", r.slot("hit")).contains("ShouldNotLand"));

    tap(&mut r, "setup");
    let pending_req = r.take_requests();
    assert_eq!(pending_req.len(), 1);
    let slot = Arc::new(Mutex::new(None));
    let out = slot.clone();
    match r.native_work(&pending_req[0].request) {
        Dispatch::Run(Work::Later(work)) => {
            work(Reply::new(move |o| *out.lock().unwrap() = Some(o)));
        }
        _ => panic!("expected held Work::Later for requestAccessibility"),
    }
    let holds = r.device_holds();
    assert_eq!(
        holds.len(),
        1,
        "requestAccessibility should open one permission ticket"
    );
    let ticket = holds[0].ticket;
    op(
        &mut r,
        json!({ "op": "tap", "ticket": ticket, "choice": "deny" }),
    )
    .unwrap();
    let outcome = slot.lock().unwrap().take().expect("ticket answered");
    r.fulfill(pending_req[0].ticket, outcome).unwrap();
    settle(&mut r);
    assert!(format!("{:?}", r.resource("ax")).contains("denied"));
    assert!(format!("{:?}", r.slot("requested")).contains("denied"));

    // Denied refuses elementAtPoint without opening a ticket.
    tap(&mut r, "lookup");
    assert!(r.device_holds().is_empty());
    assert!(!format!("{:?}", r.slot("hit")).contains("ShouldNotLand"));

    // Granting restores scripted hits.
    op(
        &mut r,
        json!({ "op": "prefer", "permission": { "accessibility": "granted" } }),
    )
    .unwrap();
    tap(&mut r, "lookup");
    assert!(format!("{:?}", r.slot("hit")).contains("ShouldNotLand"));
}

#[test]
fn global_shortcut_admits_element_at_point_even_while_hidden_and_bound_prefer_never_queries_host() {
    let app = App::new("shortcut-and-bound");
    let grants = "device.accessibility\ndevice.global-shortcuts\n";
    let mut r = boot(&app, "macos", grants);
    let host_calls = Arc::new(Mutex::new(0usize));
    let seen = host_calls.clone();
    r.native_slot()
        .host(Some(Arc::new(move |req, reply: Reply| {
            let body: Json = serde_json::from_slice(&req).unwrap();
            if body["extension"] == "desktop-accessibility" && body["send"] == "elementAtPoint" {
                *seen.lock().unwrap() += 1;
                reply.send(ok_response(hit_json("LiveHost")));
                return;
            }
            if body["extension"] == "global-shortcuts" && body["source"] == "globalShortcut" {
                reply.send(ok_response(json!({
                    "id": body["args"]["id"],
                    "keys": body["args"]["keys"],
                    "registered": true,
                    "reason": null
                })));
                return;
            }
            reply.send(ok_response(json!({"available": true, "state": "granted"})));
        })));
    r.bind_extensions(&["desktop-accessibility", "global-shortcuts"], &[]);
    let reads = pump(&mut r);
    let reg = reads
        .iter()
        .find(|b| b["extension"] == "global-shortcuts" && b["source"] == "globalShortcut")
        .and_then(|b| b["registration"].as_u64())
        .expect("globalShortcut registration number");

    // Hide the recorder window (as when clicking in another app) and fire the global shortcut.
    r.set_page(Page {
        hidden: true,
        ..r.page()
    })
    .unwrap();

    // While prefer extension is set, bound Route::Real MUST answer the preferred value and NEVER query host.
    op(
        &mut r,
        json!({ "op": "prefer", "extension": { "desktop-accessibility.elementAtPoint": hit_json("ScriptedOverBound") } }),
    )
    .unwrap();
    r.raise_registered_event(
        reg,
        "global-shortcuts",
        "globalshortcut",
        r#"["snap"]"#,
        CallOrigin::App,
    )
    .unwrap();
    pump(&mut r);
    assert_eq!(
        *host_calls.lock().unwrap(),
        0,
        "prefer extension must never call the host"
    );
    assert!(format!("{:?}", r.slot("hit")).contains("ScriptedOverBound"));

    // Clearing prefer extension forwards to the bound host implementation.
    op(
        &mut r,
        json!({ "op": "prefer", "extension": { "desktop-accessibility.elementAtPoint": "clear" } }),
    )
    .unwrap();
    r.raise_registered_event(
        reg,
        "global-shortcuts",
        "globalshortcut",
        r#"["snap"]"#,
        CallOrigin::App,
    )
    .unwrap();
    pump(&mut r);
    assert_eq!(*host_calls.lock().unwrap(), 1);
    assert!(format!("{:?}", r.slot("hit")).contains("LiveHost"));

    // Release event (globalshortcutup) carries no input evidence and never calls the host.
    r.raise_registered_event(
        reg,
        "global-shortcuts",
        "globalshortcutup",
        r#"["snap"]"#,
        CallOrigin::App,
    )
    .unwrap();
    pump(&mut r);
    assert_eq!(
        *host_calls.lock().unwrap(),
        1,
        "shortcut release must not admit elementAtPoint"
    );
}

#[test]
fn windows_grants_without_prompt_missing_grant_refuses_and_unsupported_targets_fail() {
    let app = App::new("targets");

    // Missing device.accessibility refuses elementAtPoint and requestAccessibility.
    let mut ungranted = boot(&app, "macos", "device.global-shortcuts\n");
    tap(&mut ungranted, "lookup");
    assert!(
        logs(&ungranted).contains("grant-missing"),
        "{}",
        logs(&ungranted)
    );

    // Windows: accessibilityStatus and requestAccessibility answer granted with no ticket;
    // macOS-only permission preference does not apply.
    let mut win = boot(&app, "windows", "device.accessibility\n");
    assert!(format!("{:?}", win.resource("ax")).contains("granted"));
    tap(&mut win, "setup");
    assert!(win.device_holds().is_empty());
    assert!(format!("{:?}", win.slot("requested")).contains("granted"));
    assert!(op(
        &mut win,
        json!({ "op": "prefer", "permission": { "accessibility": "denied" } })
    )
    .is_err());

    // Unsupported targets report available: false and refuse elementAtPoint with NotSupportedError.
    for target in ["linux", "ios", "android", "tvos"] {
        let mut r = boot(&app, target, "device.accessibility\n");
        let status = format!("{:?}", r.resource("ax"));
        assert!(
            status.contains("Bool(false)") && status.contains("denied"),
            "{target}: {status}"
        );
        tap(&mut r, "lookup");
        assert!(
            logs(&r).contains("NotSupportedError"),
            "{target}: {}",
            logs(&r)
        );
    }
}
