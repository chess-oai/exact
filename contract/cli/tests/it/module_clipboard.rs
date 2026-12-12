//! LLP 1133.006 stage 1, through the repository's `@exact/clipboard`
//! installed beside an app, its implementation played as the host's native
//! slot: a keyed shape (`ClipboardItem`) in a declaration, a send that
//! answers nothing reaching an implementation that is its own substitute
//! under the agent, and each item's `app:/` path admitted against the
//! app's `fs.read` lines.

use crate::source::{boxed, Source};
use exact_runner::{Dispatch, Outcome, Reply, Response, Runner, Work};
use serde_json::{json, Value as Json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const APP: &str = r#"use ClipboardItem from "@exact/clipboard"

component App
  view
    text "copy"
"#;

struct App(PathBuf);
impl App {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("exact-clipboard-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let package = path.join("node_modules/@exact/clipboard");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/clipboard");
        for file in [
            "package.json",
            "exact.json",
            "android/exact.json",
            "apple/exact.json",
            "web/exact.json",
            "windows/exact.json",
        ] {
            std::fs::create_dir_all(package.join(file).parent().unwrap()).unwrap();
            std::fs::copy(source.join(file), package.join(file)).unwrap();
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

struct Granted(&'static str);
impl exact_runner::DataSource for Granted {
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

type Calls = Arc<Mutex<Vec<Json>>>;

/// A runner whose native slot records every call to the implementation.
fn boot(name: &str, grants: &'static str) -> (App, Runner<Source>, Calls) {
    let app = App::new(name);
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let mut r = Runner::boot(
        plan,
        boxed(Granted(grants)),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.set_module_target("macos");
    let calls: Calls = Arc::default();
    let seen = calls.clone();
    r.native_slot()
        .host(Some(Arc::new(move |body: Vec<u8>, reply: Reply| {
            let v: Json = serde_json::from_slice(&body).unwrap();
            // The agent's preferred values and permissions, told at the binding, answer nothing.
            if v["send"].is_null() {
                return reply.send(Outcome::Response(Response {
                    status: 200,
                    headers: Vec::new(),
                    body: b"{}".to_vec(),
                }));
            }
            seen.lock().unwrap().push(v.clone());
            reply.send(Outcome::Response(Response {
                status: 200,
                headers: Vec::new(),
                body: b"{}".to_vec(),
            }));
        })));
    r.bind_extensions(&[], &["clipboard"]);
    (app, r, calls)
}

/// A data-code call with the app's authority and no mutation ticket carrying input.
fn data_call(r: &mut Runner<Source>, body: Json) -> Json {
    let request = exact_runner::Request::native(body.to_string().into_bytes());
    let Dispatch::Run(work) = r.as_person(|r| r.native_work(&request)) else {
        panic!("a module call is work");
    };
    let outcome = match work {
        Work::HttpResponse(_) => panic!("HTTP fixtures require the HTTP executor"),
        Work::Now(work) => work(),
        Work::Later(work) => {
            let (tx, rx) = std::sync::mpsc::channel();
            work(Reply::new(move |o| tx.send(o).unwrap()));
            rx.recv().unwrap()
        }
    };
    let Outcome::Response(Response { body, .. }) = outcome else {
        panic!("an answer");
    };
    serde_json::from_slice(&body).unwrap_or(Json::Null)
}

fn write(items: Json) -> Json {
    json!({ "extension": "clipboard", "send": "write", "args": { "data": items } })
}

/// D8 items 1 and 4: a keyed shape compiles as Contract's optional fields,
/// and under the agent the implementation takes the write: it is its own
/// substitute.
#[test]
fn a_write_reaches_the_implementation_under_the_agent() {
    let (_app, mut r, calls) = boot("agent", "fs.read app:/tmp/copy");
    let _ = data_call(&mut r, write(json!([{ "text/plain": "hello" }])));
    let sent = calls.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["args"]["data"][0]["text/plain"], "hello");
    let _ = data_call(
        &mut r,
        json!({ "extension": "clipboard", "send": "writeText", "args": { "data": "again" } }),
    );
    assert_eq!(calls.lock().unwrap().len(), 2);
}

/// D8 item 3: each item's `app:/` path at a key the shape declares a path
/// is admitted against the calling source's `fs.read` lines before the
/// implementation hears of it; text is not a path.
#[test]
fn an_item_s_path_is_admitted_against_the_app_s_fs_read_lines() {
    let (_app, mut r, calls) = boot("paths", "fs.read app:/tmp/copy");
    let ok = data_call(
        &mut r,
        write(json!([{ "image/png": "app:/tmp/copy/a.png", "text/plain": "app:/elsewhere" }])),
    );
    assert!(ok["error"].is_null(), "{ok}");
    assert_eq!(calls.lock().unwrap().len(), 1);
    for outside in ["app:/data/a.png", "app:/tmp/copy/../a.png", "/tmp/a.png"] {
        let refused = data_call(&mut r, write(json!([{ "image/png": outside }])));
        assert_eq!(refused["error"], "NotAllowedError", "{outside}: {refused}");
    }
    assert_eq!(calls.lock().unwrap().len(), 1, "no refused path reaches it");
}

#[test]
fn probes_use_their_own_foreground_grant_without_input() {
    let (_app, mut r, calls) = boot("probe", "clipboard.probe");
    let has = json!({ "extension": "clipboard", "send": "has", "args": { "type": "image/png" } });
    let count = json!({ "extension": "clipboard", "send": "changeCount", "args": {} });
    let read = json!({ "extension": "clipboard", "send": "read", "args": {} });
    for target in ["macos", "ios", "web", "android", "windows", "linux", "tvos"] {
        r.set_module_target(target);
        for probe in [&has, &count] {
            let answer = data_call(&mut r, probe.clone());
            if matches!(target, "macos" | "ios" | "android" | "windows") {
                assert!(answer["error"].is_null(), "{target}: {answer}");
            } else {
                assert_eq!(answer["error"], "NotSupportedError", "{target}: {answer}");
            }
        }
    }
    r.set_page(exact_runner::Page {
        hidden: true,
        ..Default::default()
    })
    .unwrap();
    for target in ["macos", "android", "windows"] {
        r.set_module_target(target);
        assert_eq!(
            data_call(&mut r, has.clone())["error"],
            "NotAllowedError",
            "{target}"
        );
    }
    assert_eq!(
        calls.lock().unwrap().len(),
        8,
        "only the supported, foreground probes reach the host"
    );

    let (_app, mut r, calls) = boot("read", "clipboard.read");
    assert_eq!(
        data_call(&mut r, read.clone())["message"],
        "person-required"
    );
    let read_png = json!({
        "extension": "clipboard",
        "send": "read",
        "args": { "types": ["image/png"] }
    });
    assert_eq!(data_call(&mut r, read_png)["message"], "person-required");
    assert_eq!(data_call(&mut r, has)["error"], "NotAllowedError");
    assert!(calls.lock().unwrap().is_empty());
}

struct ReadOnPress;
impl exact_runner::DataSource for ReadOnPress {
    fn query(
        &mut self,
        source: &str,
        _: &[exact_runner::Value],
    ) -> Result<exact_runner::Value, exact_runner::DataError> {
        Err(exact_runner::DataError::UnknownSource(source.into()))
    }
    fn answer(
        &mut self,
        _: &mut exact_runner::Store,
        source: &str,
        _: &[exact_runner::Value],
    ) -> Result<exact_runner::Answer, exact_runner::DataError> {
        if source != "readImage" {
            return Err(exact_runner::DataError::UnknownSource(source.into()));
        }
        let body = json!({
            "extension": "clipboard",
            "send": "read",
            "args": { "types": ["image/png"] }
        })
        .to_string()
        .into_bytes();
        Ok(exact_runner::Answer::Later(exact_runner::Request::native(
            body,
        )))
    }
    fn grants(&self) -> &str {
        "clipboard.read"
    }
}

#[test]
fn read_types_forwards_option_after_input_and_refuses_unsupported_targets() {
    let app = App::new("read-types");
    std::fs::write(
        app.0.join("app.contract"),
        r#"use ClipboardItem from "@exact/clipboard"

component App
  mutation got as shape string
  action pasteImage
    send got = readImage()
  view
    button press=pasteImage testId="paste-image"
      text "Paste image"
"#,
    )
    .unwrap();
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let mut r = Runner::boot(
        plan,
        boxed(ReadOnPress),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let seen: Calls = Arc::default();
    let log = seen.clone();
    r.native_slot()
        .host(Some(Arc::new(move |body: Vec<u8>, reply: Reply| {
            let v: Json = serde_json::from_slice(&body).unwrap();
            if v["send"].is_string() {
                log.lock().unwrap().push(v);
            }
            reply.send(Outcome::Response(Response {
                status: 200,
                headers: Vec::new(),
                body: b"[]".to_vec(),
            }));
        })));
    r.bind_extensions(&[], &["clipboard"]);
    let button = r
        .kernel()
        .node_by_key(r.kernel().find_by_test_id("paste-image")[0])
        .unwrap()
        .id;

    for target in ["windows", "linux", "tvos", "macos", "ios", "android", "web"] {
        r.set_module_target(target);
        r.dispatch(button, exact_runner::Event::Press).unwrap();
        let pending = r.take_requests();
        assert_eq!(pending.len(), 1, "{target}: press should queue mutation");
        let Dispatch::Run(work) = r.native_work(&pending[0].request) else {
            panic!("{target}: module call must dispatch");
        };
        let outcome = match work {
            Work::HttpResponse(_) => panic!("unexpected HTTP work"),
            Work::Now(work) => work(),
            Work::Later(work) => {
                let (tx, rx) = std::sync::mpsc::channel();
                work(Reply::new(move |o| tx.send(o).unwrap()));
                rx.recv().unwrap()
            }
        };
        let Outcome::Response(Response { body, .. }) = outcome else {
            panic!("{target}: expected response");
        };
        let answer: Json = serde_json::from_slice(&body).unwrap();
        if matches!(target, "macos" | "ios" | "android" | "web") {
            assert_eq!(answer, json!([]), "{target}");
        } else {
            assert_eq!(answer["error"], "NotSupportedError", "{target}: {answer}");
        }
    }

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 4);
    for entry in seen.iter() {
        assert_eq!(entry["send"], "read");
        assert_eq!(entry["args"], json!({ "types": ["image/png"] }));
    }
}

struct OnVisible;
impl exact_runner::DataSource for OnVisible {
    fn query(
        &mut self,
        source: &str,
        _: &[exact_runner::Value],
    ) -> Result<exact_runner::Value, exact_runner::DataError> {
        Err(exact_runner::DataError::UnknownSource(source.into()))
    }
    fn answer(
        &mut self,
        _: &mut exact_runner::Store,
        source: &str,
        args: &[exact_runner::Value],
    ) -> Result<exact_runner::Answer, exact_runner::DataError> {
        if source != "probeOnVisible" {
            return Err(exact_runner::DataError::UnknownSource(source.into()));
        }
        if args.first().and_then(|v| v.as_str()) == Some("visible") {
            let body = json!({
                "extension": "clipboard",
                "send": "has",
                "args": { "type": "image/png" }
            })
            .to_string()
            .into_bytes();
            return Ok(exact_runner::Answer::Later(exact_runner::Request::native(
                body,
            )));
        }
        Ok(exact_runner::Answer::Now(exact_runner::Value::Bool(false)))
    }
    fn grants(&self) -> &str {
        "clipboard.probe"
    }
}

fn boot_visibility_app(name: &str, source: &str) -> (App, Runner<Source>, Calls) {
    let app = App::new(name);
    std::fs::write(app.0.join("app.contract"), source).unwrap();
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let mut r = Runner::boot(
        plan,
        boxed(OnVisible),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.set_module_target("android");
    let seen: Calls = Arc::default();
    let log = seen.clone();
    r.native_slot()
        .host(Some(Arc::new(move |body: Vec<u8>, reply: Reply| {
            let v: Json = serde_json::from_slice(&body).unwrap();
            log.lock().unwrap().push(v);
            reply.send(Outcome::Response(Response {
                status: 200,
                headers: Vec::new(),
                body: b"{\"exact:answer\":true}".to_vec(),
            }));
        })));
    r.bind_extensions(&[], &["clipboard"]);
    (app, r, seen)
}

#[test]
fn a_probe_queued_on_returning_to_the_foreground_runs_after_extensions_hear_it() {
    let (_app, mut r, seen) = boot_visibility_app(
        "fg-order",
        r#"use ClipboardItem from "@exact/clipboard"

shape Page
  visibilityState: string

component App
  resource page = exactPage() as shape Page
  resource seen = probeOnVisible(page.visibilityState) as shape bool
  view
    text seen ? "yes" : "no"
"#,
    );
    let _ = r.take_requests();

    // Leave foreground, clear log, then return to foreground.
    r.set_page(exact_runner::Page {
        hidden: true,
        ..r.page()
    })
    .unwrap();
    let _ = r.take_requests();
    seen.lock().unwrap().clear();

    r.set_page(exact_runner::Page {
        hidden: false,
        ..r.page()
    })
    .unwrap();
    // The host dispatches what the commit queued after `set_page` returns, so after
    // the runner told the extension the app is in the foreground.
    let pending = r.take_requests();
    assert_eq!(pending.len(), 1, "recommit must queue the visibility probe");
    for out in pending {
        let Dispatch::Run(work) = r.native_work(&out.request) else {
            panic!("queued clipboard probe must dispatch");
        };
        let outcome = match work {
            Work::HttpResponse(_) => panic!("unexpected HTTP work"),
            Work::Now(work) => work(),
            Work::Later(work) => {
                let (tx, rx) = std::sync::mpsc::channel();
                work(Reply::new(move |o| tx.send(o).unwrap()));
                rx.recv().unwrap()
            }
        };
        let Outcome::Response(Response { body, .. }) = outcome else {
            panic!("expected module response");
        };
        let answer: Json = serde_json::from_slice(&body).unwrap();
        assert_eq!(answer["exact:answer"], true, "{answer}");
    }
    let events = seen.lock().unwrap().clone();
    let fg_pos = events
        .iter()
        .position(|v| v["extension"] == "clipboard" && v["foreground"] == true)
        .unwrap_or_else(|| panic!("expected foreground:true event in {events:?}"));
    let has_pos = events
        .iter()
        .position(|v| v["extension"] == "clipboard" && v["send"] == "has")
        .unwrap_or_else(|| panic!("expected has probe in {events:?}"));
    assert!(
        fg_pos < has_pos,
        "foreground:true must precede the probe: {events:?}"
    );
}

#[test]
fn rejected_foreground_transition_delivers_no_extension_lifecycle_callbacks() {
    let (_app, mut r, seen) = boot_visibility_app(
        "fg-rejected",
        r#"use ClipboardItem from "@exact/clipboard"

shape Page
  visibilityState: string

component App
  state armed = false
  resource page = exactPage() as shape Page
  resource seen = probeOnVisible(page.visibilityState) as shape bool
  action arm
    armed = true
  action noop
    armed = armed
  task broken when armed and page.visibilityState == "visible" key=0 / 0
    after(1000, noop)
  view
    column
      button "Arm" press=arm testId="arm"
      text seen ? "yes" : "no"
"#,
    );
    let _ = r.take_requests();

    // Hide first, then arm the invalid visibility-dependent task while hidden so the
    // return-to-foreground commit is rejected during update().
    r.set_page(exact_runner::Page {
        hidden: true,
        ..r.page()
    })
    .unwrap();
    let key = r.kernel().find_by_test_id("arm")[0];
    let id = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(id, exact_runner::Event::Press).unwrap();
    let _ = r.take_requests();
    seen.lock().unwrap().clear();

    r.set_page(exact_runner::Page {
        hidden: false,
        ..r.page()
    })
    .expect_err("invalid visibility-dependent task key must reject the foreground transition");
    assert!(
        r.page().hidden,
        "rejected transition must leave page hidden"
    );
    assert!(
        r.take_requests().is_empty(),
        "rejected transition must roll back queued probe requests"
    );
    let events = seen.lock().unwrap().clone();
    assert!(
        events.is_empty(),
        "rejected foreground transition must deliver no extension lifecycle callbacks: {events:?}"
    );
}

/// A runner for the app on `target` with clipboard bound as `real` and `agent` say, and `host_call` as the host's
/// synchronous call (`None`: a host that installs none, as the painted desktops).
fn sync_runner(
    name: &str,
    target: &str,
    real: bool,
    agent: bool,
    host_call: Option<exact_runner::NativeCall>,
) -> (App, Runner<Source>) {
    let app = App::new(name);
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let mut r = Runner::boot(
        plan,
        boxed(Granted("")),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.set_module_target(target);
    r.native_slot().host_call(host_call);
    let ext: &[&str] = &["clipboard"];
    r.bind_extensions(if real { ext } else { &[] }, if agent { ext } else { &[] });
    (app, r)
}

const WRITE_SUPPORT: &str = r#"{"extension":"clipboard","sync":"writeSupportSync","args":{}}"#;

fn native_answer() -> exact_runner::NativeCall {
    Arc::new(|_: &[u8]| Ok(br#"{"native":true}"#.to_vec()))
}

fn asked(r: &Runner<Source>) -> Json {
    let call = r.native_slot().hosted_call().expect("a host call");
    serde_json::from_slice(&call(WRITE_SUPPORT.as_bytes()).unwrap()).unwrap()
}

/// expo/exact#1588: `writeSupportSync` is answered natively only on a bound real Android host;
/// `writeOrder` is routed natively on Android whenever `clipboard.write` is answered by the Android
/// implementation (both bound real and unbound agent drives), and refused `NotSupportedError` elsewhere.
#[test]
fn write_support_is_asked_natively_only_on_a_bound_android_host() {
    let android = json!({ "types": ["text/plain", "text/html", "image/png"], "promised": true });
    let everything = json!({ "types": ["text/plain", "text/html", "image/png"], "promised": true });
    let order_req =
        br#"{"extension":"clipboard","sync":"writeOrder","args":{"waiting":false,"paths":[]}}"#;
    let ask_order = |r: &Runner<Source>| -> Json {
        let call = r.native_slot().hosted_call().expect("a host call");
        serde_json::from_slice(&call(order_req).unwrap()).unwrap()
    };
    let (_a, r) = sync_runner("ws-unbound", "android", false, false, Some(native_answer()));
    assert_eq!(asked(&r), android);
    assert_eq!(ask_order(&r), json!({ "error": "NotSupportedError" }));
    let (_b, r) = sync_runner("ws-agent", "android", false, true, Some(native_answer()));
    assert_eq!(asked(&r), android);
    assert_eq!(ask_order(&r), json!({ "native": true }));
    let (_c, r) = sync_runner("ws-real", "android", true, false, Some(native_answer()));
    assert_eq!(asked(&r), json!({ "native": true }));
    assert_eq!(ask_order(&r), json!({ "native": true }));
    let (_d, r) = sync_runner("ws-ios", "ios", true, false, Some(native_answer()));
    assert_eq!(asked(&r), everything);
    assert_eq!(ask_order(&r), json!({ "error": "NotSupportedError" }));
    let (_e, r) = sync_runner("ws-windows", "windows", true, false, Some(native_answer()));
    assert_eq!(
        asked(&r),
        json!({ "types": ["text/plain", "image/png"], "promised": true })
    );
    assert_eq!(ask_order(&r), json!({ "error": "NotSupportedError" }));
}

/// A host that installs no synchronous call (Windows and Linux today) has none to ask, whatever the table holds: the
/// prelude's call then fails with the door's "no app native module is installed for native.call", which the
/// development bake reads as a host that is not Android (lead's ruling on the #1588 part 1 plan).
#[test]
fn a_host_without_a_synchronous_call_has_none_to_ask() {
    let (_app, r) = sync_runner("ws-none", "windows", true, false, None);
    assert!(r.native_slot().synced());
    assert!(r.native_slot().hosted_call().is_none());
}

/// An explicit `null` for `implementationTargets` reads as an absent list, in Contract as in the binding generator,
/// the runner and the web host.
#[test]
fn a_null_implementation_target_list_reads_as_absent() {
    let app = App::new("precondition-null");
    let path = app.0.join("node_modules/@exact/clipboard/exact.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let from = r#""implementationTargets": ["android"],"#;
    assert!(
        text.contains(from),
        "the declaration no longer holds {from}"
    );
    std::fs::write(
        &path,
        text.replacen(from, r#""implementationTargets": null,"#, 1),
    )
    .unwrap();
    if let Err(refused) = contract::compile_path_all(&app.0.join("app.contract"), false) {
        panic!("a null implementationTargets was refused: {refused:?}");
    }
}

/// A `precondition` is checked, not skipped: a name the binding cannot ask when a call is made refuses the
/// declaration, so a misspelt one never silently refuses nothing.
#[test]
fn a_precondition_names_an_askable_source_on_a_sequence_send() {
    let edits: [(&str, &str, &str); 9] = [
        (
            "not a sequence send",
            r#""send": "has","#,
            r#""send": "has", "precondition": "writeSupport","#,
        ),
        (
            "a send",
            r#""precondition": "writeSupport""#,
            r#""precondition": "has""#,
        ),
        (
            "no synchronous form",
            r#""sync": { "name": "writeSupportSync", "from": "read" },"#,
            "",
        ),
        (
            "an option",
            r#""source": "writeSupport",
      "contract": false,
      "params": [],
      "options": {},"#,
            r#""source": "writeSupport",
      "contract": false,
      "params": ["x"],
      "options": { "x": "string" },"#,
        ),
        (
            "an empty synchronous name",
            r#""sync": { "name": "writeSupportSync", "from": "read" },"#,
            r#""sync": { "name": "", "from": "read" },"#,
        ),
        (
            "no implementation targets",
            r#""implementationTargets": ["android"],"#,
            r#""implementationTargets": [],"#,
        ),
        (
            "an empty sequence",
            r#""sequence": "write",
      "precondition""#,
            r#""sequence": "",
      "precondition""#,
        ),
        (
            "two keyed options",
            r#""params": ["data"],
      "options": {
        "data": "ClipboardItem[]"
      },"#,
            r#""params": ["data", "more"],
      "options": {
        "data": "ClipboardItem[]",
        "more": "ClipboardItem"
      },"#,
        ),
        (
            "another answer",
            r#""promised": "bool""#,
            r#""promised": "string""#,
        ),
    ];
    for (why, from, to) in edits {
        let app = App::new("precondition");
        let path = app.0.join("node_modules/@exact/clipboard/exact.json");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(from),
            "{why}: the declaration no longer holds {from}"
        );
        std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
        let Err(refused) = contract::compile_path_all(&app.0.join("app.contract"), false) else {
            panic!("{why}: the declaration compiled");
        };
        assert!(
            refused.iter().any(|e| e.id == "contract-use-declaration" && e.message.contains("`precondition`")),
            "{why}: {refused:?}"
        );
    }
}
