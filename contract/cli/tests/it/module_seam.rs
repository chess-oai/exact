//! The module seam's general pieces, through an interface no module ships:
//! `@fixture/sensor`, written beside the app as an installed package, whose
//! implementation the test plays as the host's native slot (LLP 1133.002
//! D14; LLP 1133.008 D8; LLP 1133.009 D10).

use crate::source::{boxed, Read, Source};
use exact_runner::{
    Answer, CallOrigin, DataError, DataSource, Dispatch, Event, Outcome, Reply, Request, Response,
    Runner, Store, Value, Work,
};
use serde_json::{json, Value as Json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const INTERFACE: &str = r#"{
  "kind": "interface",
  "name": "@fixture/sensor",
  "version": "1.0.0",
  "grants": ["device.microphone", "device.camera"],
  "substitute": "implementation",
  "permission": { "name": "microphone", "status": "sensorStatus", "field": "state", "denied": "NotAllowedError" },
  "shapes": {
    "SensorStatus": { "available": "bool", "state": "enum<unknown|granted|prompt|denied>" },
    "Reading": { "id": "string", "level": "number", "muted": "bool", "at": "option<number>" }
  },
  "names": [
    { "source": "sensorStatus", "live": true, "answers": "SensorStatus",
      "substitute": { "default": { "available": true } } },
    { "send": "open", "request": true, "origin": "app", "foreground": true,
      "grants": { "audio": "device.microphone", "video": "device.camera" },
      "options": { "audio": "option<bool>", "video": "option<bool>" },
      "answers": "Reading", "handles": { "id": "track" } },
    { "send": "stop", "options": { "track": "handle<track>" }, "answers": "Reading" },
    { "send": "save", "options": { "track": "handle<track>",
        "path": { "type": "path", "access": "write", "for": "recorder" } }, "answers": "Reading" },
    { "source": "level", "live": true, "poll": "interval",
      "options": { "track": "handle<track>", "interval": "option<number>" }, "answers": "Reading" }
  ]
}"#;

const APP: &str = r#"use open, stop, save, sensorStatus, level, SensorStatus, Reading from "@fixture/sensor"

component App
  state track = "a"
  state shown = true
  resource status = sensorStatus() as shape SensorStatus
  resource meter = level(track=track, interval=50) as shape Reading
  mutation opened as shape Reading
  action start
    send opened = open(audio=true)
  action startVideo
    send opened = open(video=true)
  action move(to: string)
    track = to
  action keep(to: string)
    send opened = save(track=track, path=to)
  view
    column
      text status.state
      text meter.id
"#;

/// `@fixture/listener`, a recognizer's shape (LLP 1133.012 D12): two
/// permissions, the second the microphone's, asked only by the calls that
/// name a line they cover; a `"*"` line every call needs; an app origin only
/// for a call on a track; and a word the agent prefers for the
/// implementation's agent path.
const LISTENER: &str = r#"{
  "kind": "interface",
  "name": "@fixture/listener",
  "version": "1.0.0",
  "grants": ["device.speech-recognition"],
  "substitute": "implementation",
  "permission": [
    { "name": "speech", "status": "listenerStatus", "field": "state", "denied": "NotAllowedError",
      "grants": ["device.speech-recognition"] },
    { "name": "microphone", "status": "microphoneStatus", "field": "state", "denied": "NotAllowedError",
      "grants": ["device.microphone"] }
  ],
  "agent": { "heard": "string" },
  "shapes": {
    "ListenerStatus": { "available": "bool", "state": "enum<unknown|granted|prompt|denied>" },
    "Heard": { "id": "string" }
  },
  "names": [
    { "source": "listenerStatus", "live": true, "answers": "ListenerStatus",
      "substitute": { "default": { "available": true } } },
    { "send": "listen", "request": true, "foreground": true,
      "grants": { "*": "device.speech-recognition", "track": "device.microphone" },
      "origin": { "whenAny": ["track"], "is": "app" },
      "options": { "track": "option<string>", "file": "option<string>" },
      "answers": "Heard" },
    { "source": "peek", "live": true, "answers": "Heard" }
  ]
}"#;

const LISTENING: &str = r#"use listen, listenerStatus, peek, ListenerStatus, Heard from "@fixture/listener"

component App
  resource status = listenerStatus() as shape ListenerStatus
  resource seen = peek() as shape Heard
  mutation heard as shape Heard
  action live
    send heard = listen(track="t")
  action file
    send heard = listen(file="f")
  view
    column
      text status.state
      text seen.id
"#;

/// An installed interface, the app that uses it, and the app's grant lines.
struct Fixture {
    package: &'static str,
    interface: &'static str,
    app: &'static str,
    grants: &'static str,
}

const SENSOR: Fixture = Fixture {
    package: "@fixture/sensor",
    interface: INTERFACE,
    app: APP,
    grants: "device.microphone purpose.microphone\nfs.write app:/data/takes\n",
};

const LISTENER_APP: Fixture = Fixture {
    package: "@fixture/listener",
    interface: LISTENER,
    app: LISTENING,
    grants: "device.microphone purpose.microphone\ndevice.speech-recognition purpose.transcribe\n",
};

const SHOP: Fixture = Fixture {
    package: "@fixture/browser",
    grants: "net.fetch https:",
    interface: r#"{
      "kind": "interface",
      "name": "@fixture/browser",
      "version": "1.0.0",
      "substitute": "implementation",
      "shapes": { "BrowserResult": { "action": "enum<dismissed|opened>" } },
      "names": [
        { "send": "openBrowser", "request": true, "origin": "app", "foreground": true,
          "options": { "url": "string" }, "answers": "BrowserResult" }
      ]
    }"#,
    app: r#"use openBrowser, BrowserResult from "@fixture/browser"

shape Endpoint
  url: string

shape Home
  loaded: bool

component App
  mutation configured as shape Endpoint
  derive api = match configured { case some(e) => e.url, case none => "" }
  resource home = loadHome(api) as shape Home else empty(loaded=false)
  mutation browsed as shape BrowserResult
  task configure mount
    after(1, configure)
  action configure
    send configured = shopEndpoint()
  action checkout
    send browsed = openBrowser(url=api)
  view
    column
      text `${home.loaded}`
      button "Check out" press=checkout testId="checkout"
"#,
};

const SHOP_ENDPOINT: &str = "https://shop.example.test";

#[derive(Default)]
struct ShopSource {
    ready: bool,
    asks: Vec<String>,
}

impl DataSource for ShopSource {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        let arg = args.first().map(|arg| arg.as_str().unwrap()).unwrap_or("");
        self.asks.push(format!("{source}({arg})"));
        match source {
            "shopEndpoint" => Ok(Answer::Now(Value::record(vec![Value::str(SHOP_ENDPOINT)]))),
            "loadHome" => Ok(Answer::Later(Request::get(arg))),
            _ => self.query(source, args).map(Answer::Now),
        }
    }

    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        args: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        Ok(Answer::Now(Value::record(vec![Value::Bool(
            !args[0].as_str().unwrap().is_empty(),
        )])))
    }

    fn grants(&self) -> &str {
        SHOP.grants
    }

    fn ready(&self) -> bool {
        self.ready
    }
}

#[test]
fn a_held_source_sends_and_loads_home_once_at_activation() {
    let app = App::new("shop", &SHOP);
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(ShopSource::default()),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let calls: Calls = Arc::default();
    let seen = calls.clone();
    r.native_slot().host(Some(Arc::new(move |body, reply| {
        seen.lock()
            .unwrap()
            .push(serde_json::from_slice(&body).unwrap());
        reply.send(Outcome::Response(Response {
            status: 200,
            headers: Vec::new(),
            body: br#"{"action":"opened"}"#.to_vec(),
        }));
    })));

    r.hold_source();
    r.source::<ShopSource>().ready = true;
    r.advance(2.0).unwrap();
    let asks = &r.source_ref::<ShopSource>().asks;
    assert!(asks.is_empty(), "asks before activation: {asks:?}");
    assert!(r.take_requests().is_empty());

    r.data_ready().unwrap();
    assert_eq!(
        r.source_ref::<ShopSource>().asks,
        ["shopEndpoint()", &format!("loadHome({SHOP_ENDPOINT})")],
    );
    let requests = r.take_requests();
    let [home] = requests.as_slice() else {
        panic!("expected one request for home, journal: {}", logs(&r));
    };
    assert_eq!(home.target, "home");
    assert_eq!(home.request.url, SHOP_ENDPOINT);
    r.fulfill(
        home.ticket,
        Outcome::Response(Response {
            status: 200,
            headers: Vec::new(),
            body: Vec::new(),
        }),
    )
    .unwrap();
    assert_eq!(
        r.resource("home"),
        Some(&Value::record(vec![Value::Bool(true)]))
    );

    r.bind_extensions(&["browser"], &[]);
    let k = r.kernel();
    let view = k.node_by_key(k.find_by_test_id("checkout")[0]).unwrap().id;
    r.dispatch(view, Event::Press).unwrap();
    pump(&mut r, &mut Vec::new());
    assert_eq!(sent(&calls, "openBrowser"), 1, "{}", logs(&r));
}

const REVIEW: Fixture = Fixture {
    package: "@fixture/review",
    grants: "",
    interface: r#"{
      "kind": "interface",
      "name": "@fixture/review",
      "version": "1.0.0",
      "names": [
        { "send": "requestReview", "request": true, "origin": "app", "foreground": true,
          "answers": null, "substitute": { "implementationTargets": ["ios"],
          "played": { "state": "reviews" } } },
        { "send": "saveReview", "origin": "app", "answers": "bool",
          "substitute": { "default": false } }
      ]
    }"#,
    app: r#"use requestReview, saveReview from "@fixture/review"

component App
  mutation saved as shape bool
  mutation queued as shape bool queue
  action ask
    requestReview()
  action save
    send saved = saveReview()
  action queueSave
    send queued = saveReview()
  view
    column
      button "Ask" press=ask testId="ask"
      button "Save" press=save testId="save"
      button "Queue" press=queueSave testId="queue"
      if pending(saved) or pending(queued)
        text "Saving" testId="saving"
"#,
};

fn press(r: &mut Runner<Source>, id: &str) {
    let k = r.kernel();
    let view = k.node_by_key(k.find_by_test_id(id)[0]).unwrap().id;
    r.dispatch(view, Event::Press).unwrap();
}

fn reviews(r: &Runner<Source>) -> Json {
    let state: Json = serde_json::from_str(&r.extensions_json().unwrap()).unwrap();
    state["review"]["reviews"].clone()
}

#[test]
fn a_statement_waits_and_reaches_the_bound_module_once() {
    let (_app, mut r, calls) = boot_with("held-statement", &REVIEW, REVIEW.grants);
    r.set_module_target("ios");
    r.hold_modules();
    press(&mut r, "ask");
    pump(&mut r, &mut Vec::new());
    assert_eq!(sent(&calls, "requestReview"), 0);
    assert_eq!(reviews(&r), Json::Null);
    assert!(r.holds_replacement());
    assert!(!r.has_pending());
    let waiting = "send requestReview: waits until its module is bound";
    assert_eq!(logs(&r).matches(waiting).count(), 1);

    r.bind_extensions(&["review"], &[]);
    pump(&mut r, &mut Vec::new());
    assert_eq!(sent(&calls, "requestReview"), 1, "{}", logs(&r));
    assert!(!r.holds_replacement());
    r.data_ready().unwrap();
    pump(&mut r, &mut Vec::new());
    assert_eq!(sent(&calls, "requestReview"), 1);
    assert_eq!(reviews(&r), Json::Null);
}

#[test]
fn releasing_an_unbound_module_plays_its_statement_once() {
    let (_app, mut r, calls) = boot_with("unbound-statement", &REVIEW, REVIEW.grants);
    r.set_module_target("ios");
    r.hold_modules();
    press(&mut r, "ask");
    assert!(r.holds_replacement());
    assert_eq!(reviews(&r), Json::Null);
    press(&mut r, "save");
    assert_eq!(r.mutation_requests(), 0);

    r.data_ready().unwrap();
    pump(&mut r, &mut Vec::new());
    assert_eq!(reviews(&r), json!([{ "origin": "app" }]));
    assert_eq!(r.slot("saved"), Some(&Value::some(Value::Bool(false))));
    assert!(!r.holds_replacement());

    r.release_modules();
    assert_eq!(reviews(&r), json!([{ "origin": "app" }]));
    assert_eq!(r.mutation_requests(), 1);
    assert_eq!(sent(&calls, "requestReview"), 0);
}

#[test]
fn a_statement_with_no_implementation_here_does_nothing_and_notes_once() {
    let (_app, mut r, calls) = boot_with("unsupported-statement", &REVIEW, REVIEW.grants);
    r.set_module_target("web");
    r.hold_modules();
    press(&mut r, "ask");
    press(&mut r, "ask");
    let note = "requestReview: not supported on web, where each call does nothing";
    assert_eq!(logs(&r).matches(note).count(), 1, "{}", logs(&r));
    assert!(!logs(&r).contains("refused"), "{}", logs(&r));
    assert!(!logs(&r).contains("waits until its module is bound"));
    assert!(!r.holds_replacement());
    assert_eq!(reviews(&r), Json::Null);

    r.bind_extensions(&["review"], &[]);
    press(&mut r, "ask");
    assert_eq!(sent(&calls, "requestReview"), 0);
    assert_eq!(logs(&r).matches(note).count(), 1, "{}", logs(&r));
    assert!(!logs(&r).contains("refused"), "{}", logs(&r));
}

const UNSUPPORTED_EFFECT: Fixture = Fixture {
    package: "@fixture/hint",
    grants: "device.hint",
    interface: r#"{
      "kind": "interface",
      "name": "@fixture/hint",
      "version": "1.0.0",
      "grants": ["device.hint"],
      "substitute": "implementation",
      "names": [
        { "send": "hint", "origin": "app",
          "grants": ["device.hint"],
          "options": { "label": "option<string>" },
          "answers": null,
          "substitute": {
            "unsupported": ["web", "linux"],
            "checks": [{ "nonEmpty": ["label"], "error": "TypeError" }],
            "played": { "state": "hints" }
          } },
        { "send": "askHint", "origin": "app",
          "answers": "bool",
          "substitute": { "unsupported": ["web"], "default": false } }
      ]
    }"#,
    app: r#"use hint, askHint from "@fixture/hint"

component App
  mutation asked as shape bool
  action notify
    hint(label="ok")
  action query
    send asked = askHint()
  view
    column
      button "Notify" press=notify testId="notify"
      button "Query" press=query testId="query"
"#,
};

/// LLP 1133.004 D5 (amended 2026-12-04): an unsupported statement does nothing
/// on every route without waiting for binding, notes once per name and target,
/// still rejects `NotSupportedError` from data code, and admits grants first;
/// a send that answers a value keeps its existing behaviour on every route.
#[test]
fn an_unsupported_statement_is_noted_once_on_every_route_after_admission() {
    let (_app, mut r, calls) = boot_with("unsupported-bound", &UNSUPPORTED_EFFECT, "device.hint");
    r.set_module_target("web");
    r.hold_modules();
    press(&mut r, "notify");
    press(&mut r, "notify");
    let web_note = "hint: not supported on web, where each call does nothing";
    assert!(!r.holds_replacement());
    assert!(!logs(&r).contains("waits until its module is bound"));
    assert_eq!(logs(&r).matches(web_note).count(), 1, "{}", logs(&r));
    assert!(!logs(&r).contains("refused"), "{}", logs(&r));
    let state: Json = serde_json::from_str(&r.extensions_json().unwrap()).unwrap();
    assert_eq!(state["hint"]["hints"], Json::Null);

    // Neither Route::Agent nor Route::Real forwards an unsupported statement.
    r.bind_extensions(&[], &["hint"]);
    press(&mut r, "notify");
    r.bind_extensions(&["hint"], &[]);
    press(&mut r, "notify");
    assert_eq!(sent(&calls, "hint"), 0);
    assert_eq!(logs(&r).matches(web_note).count(), 1, "{}", logs(&r));
    assert!(!logs(&r).contains("refused"), "{}", logs(&r));

    // Data code still receives NotSupportedError without repeating the note.
    let answer = data_call(
        &mut r,
        json!({ "extension": "hint", "send": "hint", "args": { "label": "" } }),
    );
    assert_eq!(answer, json!({ "error": "NotSupportedError" }));
    assert_eq!(sent(&calls, "hint"), 0);
    assert_eq!(logs(&r).matches(web_note).count(), 1, "{}", logs(&r));

    // A target change mid-session notes once for the new target too.
    r.set_module_target("linux");
    press(&mut r, "notify");
    press(&mut r, "notify");
    let linux_note = "hint: not supported on linux, where each call does nothing";
    assert_eq!(logs(&r).matches(linux_note).count(), 1, "{}", logs(&r));
    assert_eq!(sent(&calls, "hint"), 0);

    // Admission runs before the unsupported predicate: missing grant is refused.
    let (_app, mut denied, denied_calls) = boot_with("unsupported-denied", &UNSUPPORTED_EFFECT, "");
    denied.set_module_target("web");
    press(&mut denied, "notify");
    assert!(
        logs(&denied).contains("hint.hint: refused, grant-missing (device.hint)"),
        "{}",
        logs(&denied)
    );
    assert!(
        !logs(&denied).contains("not supported on web"),
        "{}",
        logs(&denied)
    );
    let answer = data_call(
        &mut denied,
        json!({ "extension": "hint", "send": "hint", "args": {} }),
    );
    assert_eq!(answer["error"], "NotAllowedError");
    assert_eq!(sent(&denied_calls, "hint"), 0);

    // A send that answers a value stays NotSupportedError unbound and still
    // forwards when bound.
    let (_app, mut q, q_calls) = boot_with("unsupported-value", &UNSUPPORTED_EFFECT, "device.hint");
    q.set_module_target("web");
    press(&mut q, "query");
    pump(&mut q, &mut Vec::new());
    assert!(logs(&q).contains("NotSupportedError"), "{}", logs(&q));
    assert!(!logs(&q).contains("not supported on web"), "{}", logs(&q));
    assert_eq!(sent(&q_calls, "askHint"), 0);

    q.bind_extensions(&["hint"], &[]);
    press(&mut q, "query");
    pump(&mut q, &mut Vec::new());
    assert_eq!(sent(&q_calls, "askHint"), 1, "{}", logs(&q));
    assert_eq!(q.slot("asked"), Some(&Value::some(Value::Bool(true))));
}

#[test]
fn an_overridden_implementation_statement_stays_refused() {
    let app = App::new(
        "overridden-statement",
        &Fixture {
            package: "@fixture/hint",
            grants: "",
            interface: r#"{"kind":"interface","name":"@fixture/hint","version":"1.0.0","names":[]}"#,
            app: r#"use nudge from "@fixture/hint-b"

component App
  action go
    nudge(label="")
  view
    button "Go" press=go testId="go"
"#,
        },
    );
    for (name, names) in [
        ("@fixture/hint-a", "[]"),
        (
            "@fixture/hint-b",
            r#"[{"send":"nudge","answers":null,"options":{"label":"option<string>"},"substitute":{"checks":[{"nonEmpty":["label"],"error":"TypeError"}],"set":{"state":"nudged","value":true}}}]"#,
        ),
    ] {
        let dir = app.0.join("node_modules").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let pkg = json!({ "name": name, "version": "1.0.0", "exports": { ".": "./exact.json" } });
        std::fs::write(dir.join("package.json"), pkg.to_string()).unwrap();
        let exact = format!(
            r#"{{"kind":"implementation","implements":"@fixture/hint@^1.0","targets":["ios"],"names":{names}}}"#
        );
        std::fs::write(dir.join("exact.json"), exact).unwrap();
    }
    std::fs::write(
        app.0.join("app.json"),
        r#"{"app":{"id":"test.override","name":"Override"},"implementations":{"@fixture/hint":{"ios":"@fixture/hint-a"}}}"#,
    )
    .unwrap();
    let (_app, mut r, calls) = boot_app(app, "");

    r.set_module_target("ios");
    r.hold_modules();
    press(&mut r, "go");
    assert!(!r.holds_replacement());
    assert!(!logs(&r).contains("waits until its module is bound"));

    r.bind_extensions(&["hint"], &[]);
    press(&mut r, "go");
    let answer = data_call(
        &mut r,
        json!({ "extension": "hint", "owner": "@fixture/hint-b", "send": "nudge", "args": { "label": "" } }),
    );
    assert_eq!(answer, json!({ "error": "NotSupportedError" }));
    assert_eq!(sent(&calls, "nudge"), 0);
    assert_eq!(r.declared_state(), vec![("nudged".into(), Json::Null)]);
    let journal = logs(&r);
    assert_eq!(
        journal.matches("nudge: refused: NotSupportedError").count(),
        3,
        "{journal}"
    );
    assert!(!journal.contains("not supported on"), "{journal}");
}

#[test]
fn sends_wait_for_their_module_or_data_source_until_activation() {
    for (button, slot) in [("save", "saved"), ("queue", "queued")] {
        for module in [true, false] {
            let (_app, mut r, calls) = boot_with(button, &REVIEW, REVIEW.grants);
            let until = if module {
                r.hold_modules();
                "its module is bound"
            } else {
                r.bind_extensions(&["review"], &[]);
                r.hold_source();
                "the data source is ready"
            };
            press(&mut r, button);
            r.advance(1.).unwrap();
            assert!(r.take_requests().is_empty());
            assert_eq!(sent(&calls, "saveReview"), 0);
            assert_eq!(r.kernel().find_by_test_id("saving").len(), 1);
            assert!(r.holds_replacement());
            assert!(!r.has_pending());
            // A queued send waiting for the data source has no journal line.
            if module || button == "save" {
                assert!(logs(&r).contains(&format!("send {slot}: waits until {until}")));
            }

            if module {
                r.bind_extensions(&["review"], &[]);
                assert!(r.take_requests().is_empty());
            }
            r.data_ready().unwrap();
            if button == "queue" {
                assert!(r.holds_replacement());
                assert!(!r.has_pending());
            }
            r.advance(2.).unwrap();
            pump(&mut r, &mut Vec::new());
            assert_eq!(sent(&calls, "saveReview"), 1, "{}", logs(&r));
            assert_eq!(r.slot(slot), Some(&Value::some(Value::Bool(true))));
            assert!(r.kernel().find_by_test_id("saving").is_empty());
            assert!(!r.holds_replacement());
            assert!(!r.has_pending());
        }
    }
}

struct App(PathBuf);
impl App {
    fn new(name: &str, fixture: &Fixture) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("exact-seam-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let package = path.join("node_modules").join(fixture.package);
        std::fs::create_dir_all(&package).unwrap();
        let manifest = json!({ "name": fixture.package, "version": "1.0.0", "exports": { ".": "./exact.json" } });
        std::fs::write(package.join("package.json"), manifest.to_string()).unwrap();
        std::fs::write(package.join("exact.json"), fixture.interface).unwrap();
        std::fs::write(path.join("app.contract"), fixture.app).unwrap();
        Self(path.canonicalize().unwrap())
    }
}
impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The app's grant lines: the sensor's grant the microphone, not the camera.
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

struct Wrapped;
impl exact_runner::DataSource for Wrapped {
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
        if source != "wrapped" {
            return self.query(source, args).map(exact_runner::Answer::Now);
        }
        let track = args[0].as_str().expect("a track");
        Ok(exact_runner::Answer::Later(exact_runner::Request::native(
            json!({ "extension": "sensor", "owner": "@fixture/sensor/own", "source": "reading", "args": { "track": track } }).to_string().into_bytes(),
        )))
    }
    fn parse(
        &mut self,
        _: &mut exact_runner::Store,
        _: &str,
        _: &[exact_runner::Value],
        outcome: Outcome,
    ) -> Result<exact_runner::Answer, exact_runner::DataError> {
        let Outcome::Response(response) = outcome else {
            panic!("a response")
        };
        let value: f64 = serde_json::from_slice(&response.body).unwrap();
        Ok(exact_runner::Answer::Now(exact_runner::Value::Number(
            value,
        )))
    }
}

fn owned_runner(wrapper: bool) -> (App, Runner<Source>, Calls) {
    let app = App::new(
        "owned",
        &Fixture {
            package: "@fixture/sensor",
            grants: "",
            interface: r#"{"kind":"interface","name":"@fixture/sensor","names":[
          {"source":"reading","live":true,"options":{"track":"string"},"answers":"number","substitute":{"default":0}}]}"#,
            app: r#"use reading as common from "@fixture/sensor"
use reading as own from "@fixture/sensor/own"
component App
  state ownOn = true
  state commonOn = true
  state track = "a"
  resource shared = common(track="a") when commonOn as shape number else empty()
  resource owned = own(track=track) when ownOn as shape number else empty()
  action move
    track = "b"
  action closeOwn
    ownOn = false
  action closeCommon
    commonOn = false
  view
    text `${owned} ${shared}`
"#,
        },
    );
    let package = app.0.join("node_modules/@fixture/sensor");
    std::fs::write(package.join("package.json"), r#"{"name":"@fixture/sensor","version":"1.0.0","exports":{".":"./exact.json","./own":"./own/exact.json"}}"#).unwrap();
    std::fs::create_dir(package.join("own")).unwrap();
    std::fs::write(package.join("own/exact.json"), r#"{"kind":"implementation","implements":"@fixture/sensor@^1.0","targets":["linux"],"names":[
      {"source":"reading","live":true,"options":{"track":"string"},"answers":"number","substitute":{"default":0}}]}"#).unwrap();
    if wrapper {
        let path = app.0.join("app.contract");
        let source = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, source.replace("own(track=track)", "wrapped(track)")).unwrap();
        std::fs::write(
            app.0.join("app.ts"),
            "import { reading } from '@fixture/sensor/own';",
        )
        .unwrap();
    }
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(Wrapped),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.set_module_target("linux");
    let calls: Calls = Arc::default();
    let seen = calls.clone();
    r.native_slot().host(Some(Arc::new(move |body, reply| {
        let body: Json = serde_json::from_slice(&body).unwrap();
        let mut calls = seen.lock().unwrap();
        calls.push(body.clone());
        let count = calls
            .iter()
            .filter(|c| c["source"] == "reading" && c["owner"] == body["owner"])
            .count();
        reply.send(Outcome::Response(Response {
            status: 200,
            headers: Vec::new(),
            body: count.to_string().into_bytes(),
        }));
    })));
    r.listen(Arc::new(|| {}));
    r.bind_extensions(&["sensor"], &[]);
    pump(&mut r, &mut Vec::new());
    (app, r, calls)
}

#[test]
fn implementation_sources_refresh_directly_and_through_data_code() {
    for wrapper in [false, true] {
        let (_app, mut r, _) = owned_runner(wrapper);
        let before = r.resource("owned").unwrap().clone();
        let exact_runner::Value::Number(before) = before else {
            panic!("a reading")
        };
        r.native_slot().changed("sensor.reading");
        pump(&mut r, &mut Vec::new());
        assert_eq!(
            r.resource("owned"),
            Some(&exact_runner::Value::Number(before + 1.0)),
            "wrapper={wrapper}"
        );
    }
}

#[test]
fn declarations_share_live_source_and_argument_group_lifetimes() {
    let (_app, mut r, calls) = owned_runner(false);
    r.act("move", Vec::new()).unwrap();
    pump(&mut r, &mut Vec::new());
    assert!(
        !calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c["release"] == "reading"),
        "the interface still reads a: {:?}",
        calls.lock().unwrap()
    );
    r.act("closeOwn", Vec::new()).unwrap();
    pump(&mut r, &mut Vec::new());
    let released: Vec<_> = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c["release"] == "reading")
        .cloned()
        .collect();
    assert_eq!(released.len(), 1, "{released:?}");
    assert_eq!(released[0]["args"], json!({"track":"b"}));
    r.act("closeCommon", Vec::new()).unwrap();
    pump(&mut r, &mut Vec::new());
    assert_eq!(
        calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c["release"] == "reading" && c.get("args").is_none())
            .count(),
        1
    );
}

#[test]
fn an_owned_request_keeps_its_argument_group_until_its_reply_lands() {
    let (_app, mut r, calls) = owned_runner(false);
    r.act("move", Vec::new()).unwrap();
    let pending = r.take_requests();
    assert_eq!(pending.len(), 1);
    r.act("closeCommon", Vec::new()).unwrap();
    assert!(
        !calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c["release"] == "reading"),
        "the owned request is still in flight"
    );
    for out in pending {
        let dispatch = match out.request.continuation {
            Some(token) => r.dispatch_work(token),
            None => r.native_work(&out.request),
        };
        run(&mut r, out.ticket, dispatch);
    }
    pump(&mut r, &mut Vec::new());
    assert!(calls
        .lock()
        .unwrap()
        .iter()
        .any(|c| c["release"] == "reading" && c["args"]["track"] == "a"));
}

fn boot(name: &str) -> (App, Runner<Source>, Calls) {
    boot_with(name, &SENSOR, SENSOR.grants)
}

/// A runner over the fixture, its native slot answered as an implementation
/// would: `open` a reading of a fresh track, `level` its track's reading,
/// `listen` and `peek` a recognition's id.
fn boot_with(name: &str, fixture: &Fixture, grants: &'static str) -> (App, Runner<Source>, Calls) {
    boot_app(App::new(name, fixture), grants)
}

fn boot_app(app: App, grants: &'static str) -> (App, Runner<Source>, Calls) {
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let r = Runner::boot(
        plan,
        boxed(Granted(grants)),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let calls: Calls = Arc::default();
    let seen = calls.clone();
    r.native_slot()
        .host(Some(Arc::new(move |body: Vec<u8>, reply: Reply| {
            let v: Json = serde_json::from_slice(&body).unwrap();
            seen.lock().unwrap().push(v.clone());
            let answer = match (v["source"].as_str(), v["send"].as_str()) {
                (Some("sensorStatus" | "listenerStatus"), _) => {
                    json!({ "available": true, "state": "granted" })
                }
                (Some("peek"), _) | (_, Some("listen")) => json!({ "id": "l1" }),
                (Some("level"), _) if v["args"]["track"] == "gone" => {
                    json!({ "error": "NotFoundError" })
                }
                (Some("level"), _) => {
                    json!({ "id": v["args"]["track"], "level": 0.5, "muted": false })
                }
                (_, Some("saveReview" | "askHint")) => json!(true),
                (_, Some(_)) => json!({ "id": "t1", "level": 0, "muted": false }),
                _ => json!({}),
            };
            reply.send(Outcome::Response(Response {
                status: 200,
                headers: Vec::new(),
                body: answer.to_string().into_bytes(),
            }));
        })));
    (app, r, calls)
}

/// The host's part: each request dispatched (a held one parked), released
/// work run, each outcome fulfilled, until nothing is left to do.
pub(crate) fn pump<D: exact_runner::DataSource>(r: &mut Runner<D>, parked: &mut Vec<(u64, u64)>) {
    for _ in 0..8 {
        let outs = r.take_requests();
        let released = r.release_work();
        if outs.is_empty() && released.is_empty() && r.apply_announced().0.is_empty() {
            return;
        }
        for out in outs {
            let dispatch = match out.request.continuation {
                Some(token) => {
                    parked.push((token, out.ticket));
                    r.dispatch_work(token)
                }
                None => r.native_work(&out.request),
            };
            run(r, out.ticket, dispatch);
        }
        for (token, dispatch) in released {
            let ticket = parked.iter().find(|(t, _)| *t == token).expect("parked").1;
            run(r, ticket, dispatch);
        }
    }
}

fn run<D: exact_runner::DataSource>(r: &mut Runner<D>, ticket: u64, dispatch: Dispatch) {
    let outcome = match dispatch {
        Dispatch::Run(Work::Now(work)) => work(),
        Dispatch::Run(Work::Later(work)) => {
            let (tx, rx) = std::sync::mpsc::channel();
            work(Reply::new(move |o| tx.send(o).unwrap()));
            rx.recv().unwrap()
        }
        _ => return,
    };
    let _ = r.fulfill(ticket, outcome);
}

fn sent(calls: &Calls, name: &str) -> usize {
    (calls.lock().unwrap().iter())
        .filter(|c| c["send"] == name)
        .count()
}

fn logs(r: &Runner<Source>) -> String {
    exact_runner::agent::handle(r, r#"{"op":"logs"}"#)
}

fn show(r: &Runner<Source>, name: &str) -> String {
    format!("{:?}", r.resource(name).or(r.slot(name)))
}

/// A data-code call of `body`, its answer.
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
    serde_json::from_slice(&body).unwrap()
}

/// LLP 1133.002 D14, LLP 1133.009 D10 items 3, 8, 9: a bound implementation
/// answers only what admission lets through, from Contract and from data
/// code alike: an argument whose grant line the app lacks, a capture start
/// while the app is in the background, and one a tool invocation makes are
/// each refused before the implementation hears of it.
#[test]
fn a_bound_call_is_admitted_before_its_implementation_answers() {
    let (_app, mut r, calls) = boot("admitted");
    r.bind_extensions(&["sensor"], &[]);
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    r.act("start", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(sent(&calls, "open"), 1, "{}", logs(&r));
    assert!(show(&r, "opened").contains("t1"), "{}", show(&r, "opened"));

    r.act("startVideo", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(sent(&calls, "open"), 1, "the camera's line is missing");
    assert!(
        logs(&r).contains("sensor.open: refused, grant-missing (video= needs device.camera)"),
        "{}",
        logs(&r)
    );
    let refused = data_call(
        &mut r,
        json!({ "extension": "sensor", "send": "open", "args": { "video": true } }),
    );
    assert_eq!(refused, json!({ "error": "NotAllowedError" }));

    r.act_from(CallOrigin::Tool, "start", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(sent(&calls, "open"), 1, "a tool starts no capture");
    assert!(
        logs(&r).contains("sensor.open: refused, person-required (tool origin)"),
        "{}",
        logs(&r)
    );

    let page = r.page();
    r.set_page(exact_runner::Page {
        hidden: true,
        ..page
    })
    .unwrap();
    r.act("start", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(sent(&calls, "open"), 1, "nothing starts in the background");
    let told = |shown: bool| {
        (calls.lock().unwrap().iter())
            .any(|c| *c == json!({ "extension": "sensor", "foreground": shown }))
    };
    assert!(
        told(false),
        "the implementation is told it left the foreground"
    );
    assert!(
        logs(&r).contains("refused, not in the foreground"),
        "{}",
        logs(&r)
    );
    let refused = data_call(
        &mut r,
        json!({ "extension": "sensor", "send": "open", "args": { "audio": true } }),
    );
    assert_eq!(refused, json!({ "error": "NotAllowedError" }));
    r.set_page(page).unwrap();
    assert!(told(true));
    let answered = data_call(
        &mut r,
        json!({ "extension": "sensor", "send": "open", "args": { "audio": true } }),
    );
    assert_eq!(answered["id"], "t1", "{answered}");
    assert_eq!(sent(&calls, "open"), 2);
}

/// LLP 1133.009 D10 item 4: a path option is admitted against the app's
/// `fs.write` lines before the implementation hears of the call; a path
/// outside them, or one that is not a plain `app:/` file, is refused.
#[test]
fn a_path_to_write_is_admitted_against_the_app_s_fs_write_lines() {
    let (_app, mut r, calls) = boot("paths");
    r.bind_extensions(&["sensor"], &[]);
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    let keep = |r: &mut Runner<Source>, parked: &mut Vec<(u64, u64)>, to: &str| {
        r.act("keep", vec![exact_runner::Value::str(to)]).unwrap();
        pump(r, parked);
    };
    keep(&mut r, &mut parked, "app:/data/takes/take-1");
    assert_eq!(sent(&calls, "save"), 1, "{}", logs(&r));
    let saved = (calls.lock().unwrap().iter())
        .rev()
        .find(|c| c["send"] == "save")
        .cloned();
    assert_eq!(saved.unwrap()["args"]["path"], "app:/data/takes/take-1");
    for outside in ["app:/data/other/take", "app:/data/takes/../x", "/tmp/take"] {
        keep(&mut r, &mut parked, outside);
        let refused =
            format!("sensor.save: refused, grant-missing (path={outside} needs fs.write)");
        assert!(logs(&r).contains(&refused), "{outside}: {}", logs(&r));
    }
    assert_eq!(sent(&calls, "save"), 1, "no refused path reaches it");
}

/// LLP 1133.008 D8 item 9, LLP 1133.009 D10 item 11: under the agent an
/// interface that is its own substitute is answered by its implementation,
/// told so, behind the runner's permission: a request while `prompt` waits
/// on a ticket the agent answers before the call reaches the
/// implementation; a tool's call raises no ticket; the agent's preferred
/// value reaches the implementation and is laid over its answer, checked
/// field by field.
#[test]
fn an_implementation_that_is_its_own_substitute_answers_behind_the_agent_s_ticket() {
    let (_app, mut r, calls) = boot("agent");
    r.bind_extensions(&[], &["sensor"]);
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    // The permission is the runner's: its status source is not asked of the implementation.
    assert!(
        show(&r, "status").contains("\"prompt\""),
        "{}",
        show(&r, "status")
    );
    assert!(!calls
        .lock()
        .unwrap()
        .iter()
        .any(|c| c["source"] == "sensorStatus"));
    let state = r.extensions_json().unwrap();
    assert!(state.contains(r#""agent":true"#), "{state}");

    r.act_from(CallOrigin::Tool, "start", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert!(r.device_holds().is_empty(), "a tool raises no ticket");
    assert!(
        logs(&r).contains("person-required (tool origin)"),
        "{}",
        logs(&r)
    );

    r.act("start", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(sent(&calls, "open"), 0, "held under the ticket");
    let hold = r.device_holds()[0].ticket;
    assert!(r.device_holds()[0].args.contains(r#""origin":"app""#));
    let tap = format!(r#"{{"op":"tap","ticket":{hold},"choice":"allow"}}"#);
    exact_runner::agent::answer(&mut r, &tap).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(sent(&calls, "open"), 1, "{}", logs(&r));
    assert!(show(&r, "opened").contains("t1"), "{}", show(&r, "opened"));
    assert!(show(&r, "status").contains("\"granted\""));

    let wrong = r#"{"op":"prefer","extension":{"sensor.level":{"loud":true}}}"#;
    let reply = r.extension_agent(wrong).unwrap().1.unwrap_err();
    assert!(
        reply.contains("field `loud` is not in the shape"),
        "{reply}"
    );
    let muted = r#"{"op":"prefer","extension":{"sensor.level":{"muted":true}}}"#;
    r.extension_agent(muted).unwrap().1.unwrap();
    pump(&mut r, &mut parked);
    let told = calls
        .lock()
        .unwrap()
        .iter()
        .any(|c| c["preferred"]["level"]["muted"] == true);
    assert!(
        told,
        "the implementation is told: {:?}",
        calls.lock().unwrap()
    );
    let meter = show(&r, "meter");
    assert!(
        meter.contains("Bool(true)") && meter.contains("0.5"),
        "{meter}"
    );
}

/// LLP 1133.009 D10 item 12: a reader asked again with new arguments hands
/// its implementation the new group before the old one is released, and
/// only the old group is released; the whole name is released when its last
/// reader goes.
#[test]
fn an_argument_group_with_no_reader_is_released_after_its_successor_is_asked() {
    let (_app, mut r, calls) = boot("groups");
    r.bind_extensions(&["sensor"], &[]);
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    assert!(show(&r, "meter").contains("\"a\""), "{}", show(&r, "meter"));
    r.act("move", vec![exact_runner::Value::str("b")]).unwrap();
    pump(&mut r, &mut parked);
    assert!(show(&r, "meter").contains("\"b\""), "{}", show(&r, "meter"));
    let calls = calls.lock().unwrap().clone();
    let at = |want: &Json| calls.iter().position(|c| c == want);
    let asked_b = at(
        &json!({ "extension": "sensor", "source": "level", "origin": "app", "args": { "track": "b", "interval": 50.0 } }),
    );
    let released_a = at(
        &json!({ "extension": "sensor", "release": "level", "args": { "track": "a", "interval": 50.0 } }),
    );
    assert!(asked_b.is_some() && released_a.is_some(), "{calls:?}");
    assert!(asked_b < released_a, "the new group first: {calls:?}");
    assert!(
        !calls
            .iter()
            .any(|c| c["release"] == "level" && c["args"]["track"] == "b"),
        "{calls:?}"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c == &json!({ "extension": "sensor", "release": "level" })),
        "a reader is left: {calls:?}"
    );
}

/// LLP 1133.009 D6, D10 item 10: a reply carrying handles is provisional
/// until delivered; the reply to a send superseded before it landed is
/// dropped, and its implementation told to dispose of its handles, while
/// the delivered one's stay the session's.
#[test]
fn a_dropped_reply_s_handles_are_disposed_of() {
    let (_app, mut r, calls) = boot("handles");
    r.bind_extensions(&["sensor"], &[]);
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    r.act("start", Vec::new()).unwrap();
    r.act("start", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(sent(&calls, "open"), 2);
    let disposed: Vec<Json> = (calls.lock().unwrap().iter())
        .filter(|c| c.get("dispose").is_some())
        .cloned()
        .collect();
    assert_eq!(
        disposed,
        [json!({ "extension": "sensor", "dispose": ["t1"] })],
        "{}",
        logs(&r)
    );
    assert!(logs(&r).contains("dispose sensor t1: its reply was dropped"));
    assert!(
        show(&r, "opened").contains("t1"),
        "the second reply is delivered"
    );
}

/// LLP 1133.009 D10 item 7: a polled source is asked again once after an
/// advance that crossed its period, however many periods it crossed; never
/// before its period, never while its last ask is in flight, and its poll
/// is no timer that would stop the agent's jump. The agent's `polls` says
/// when its ask is in flight.
#[test]
fn a_polled_source_is_asked_once_after_an_advance_that_crossed_its_period() {
    let (_app, mut r, calls) = boot("poll");
    r.bind_extensions(&["sensor"], &[]);
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    let levels = |calls: &Calls| {
        (calls.lock().unwrap().iter())
            .filter(|c| c["source"] == "level")
            .count()
    };
    assert_eq!(levels(&calls), 1);
    assert_eq!(
        r.timer_due_ms(),
        None,
        "a poll is no timer under the agent's clock"
    );
    r.advance(30.0).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(levels(&calls), 1, "its period is 50 ms");
    r.advance(3000.0).unwrap();
    assert!(r.polls_asking());
    assert_eq!(
        exact_runner::agent::handle(&r, r#"{"op":"polls"}"#),
        r#"{"asking":true,"generation":1,"epoch":3,"incarnation":1,"clock":3000}"#
    );
    // A second advance while the ask is in flight asks nothing more.
    r.advance(3100.0).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(levels(&calls), 2, "{}", logs(&r));
    assert!(!r.polls_asking());
    assert_eq!(
        logs(&r).matches("poll sensor.level").count(),
        1,
        "{}",
        logs(&r)
    );

    // A reader whose answer is an error (a track the session does not hold)
    // is not polled; asking anew with a held one polls again.
    r.act("move", vec![exact_runner::Value::str("gone")])
        .unwrap();
    pump(&mut r, &mut parked);
    let asked = levels(&calls);
    r.advance(6000.0).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(levels(&calls), asked, "an error is not polled");
    r.act("move", vec![exact_runner::Value::str("b")]).unwrap();
    pump(&mut r, &mut parked);
    r.advance(6100.0).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(levels(&calls), asked + 2, "{}", logs(&r));

    // A reader that names no handle (`track=""`) is asked once and not polled.
    r.act("move", vec![exact_runner::Value::str("")]).unwrap();
    pump(&mut r, &mut parked);
    r.advance(9000.0).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(levels(&calls), asked + 3, "{}", logs(&r));
}

fn prefer(r: &mut Runner<Source>, request: &str) -> Result<String, String> {
    r.extension_agent(request).expect("a prefer").1
}

/// LLP 1133.012 D12 item 5, §10 drive 4: under the agent, a tool may start a
/// recognition of a file while its permission is granted, never one on the
/// microphone; while `prompt` a tool raises no ticket, and the app's call on
/// a track waits on the speech permission's.
#[test]
fn a_tool_may_recognise_a_file_but_never_the_microphone() {
    let (_app, mut r, calls) = boot_with("tools", &LISTENER_APP, LISTENER_APP.grants);
    r.bind_extensions(&[], &["listener"]);
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    let both = r#"{"op":"prefer","permission":{"speech":"granted","microphone":"granted"}}"#;
    prefer(&mut r, both).unwrap();
    r.act_from(CallOrigin::Tool, "file", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(sent(&calls, "listen"), 1, "{}", logs(&r));
    r.act_from(CallOrigin::Tool, "live", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(sent(&calls, "listen"), 1);
    assert!(
        logs(&r).contains("listener.listen: refused, person-required (tool origin)"),
        "{}",
        logs(&r)
    );

    prefer(
        &mut r,
        r#"{"op":"prefer","permission":{"speech":"prompt"}}"#,
    )
    .unwrap();
    r.act_from(CallOrigin::Tool, "file", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert!(r.device_holds().is_empty(), "a tool raises no ticket");
    assert_eq!(sent(&calls, "listen"), 1);
    r.act("live", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(r.device_holds().len(), 1, "{}", logs(&r));
    assert_eq!(sent(&calls, "listen"), 1, "held under the ticket");
}

/// LLP 1133.012 D12 item 3: a `"*"` grant line holds every call of the name,
/// whatever its arguments.
#[test]
fn a_star_grant_line_holds_every_call() {
    let (_app, mut r, calls) = boot_with("star", &LISTENER_APP, "device.microphone purpose.m\n");
    r.bind_extensions(&["listener"], &[]);
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    r.act("file", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(sent(&calls, "listen"), 0);
    assert!(
        logs(&r).contains("grant-missing (*= needs device.speech-recognition)"),
        "{}",
        logs(&r)
    );
}

/// LLP 1133.012 §9: a word the interface declares for its implementation's
/// agent path is preferred by its type and told to the implementation; a
/// name neither a source nor a word is refused. The permission is asked only
/// by the names whose lines it covers: while it is denied, a source with no
/// line still answers and the status reads `denied`.
#[test]
fn an_agent_word_is_preferred_by_its_type() {
    let (_app, mut r, calls) = boot_with("words", &LISTENER_APP, LISTENER_APP.grants);
    r.bind_extensions(&[], &["listener"]);
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    let wrong = prefer(
        &mut r,
        r#"{"op":"prefer","extension":{"listener.heard":5}}"#,
    );
    assert!(wrong.unwrap_err().contains("`listener.heard` is a string"));
    let unknown = prefer(
        &mut r,
        r#"{"op":"prefer","extension":{"listener.said":"x"}}"#,
    );
    assert!(unknown.unwrap_err().contains("no source `listener.said`"));
    prefer(
        &mut r,
        r#"{"op":"prefer","extension":{"listener.heard":"pick up milk"}}"#,
    )
    .unwrap();
    let granted = r#"{"op":"prefer","permission":{"speech":"granted","microphone":"granted"}}"#;
    prefer(&mut r, granted).unwrap();
    r.act("file", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    let told = (calls.lock().unwrap().iter()).any(|c| c["preferred"]["heard"] == "pick up milk");
    assert!(told, "{:?}", calls.lock().unwrap());
    assert_eq!(sent(&calls, "listen"), 1, "{}", logs(&r));

    prefer(
        &mut r,
        r#"{"op":"prefer","permission":{"speech":"denied"}}"#,
    )
    .unwrap();
    pump(&mut r, &mut parked);
    assert!(
        show(&r, "status").contains("\"denied\""),
        "{}",
        show(&r, "status")
    );
    assert!(show(&r, "seen").contains("l1"), "{}", show(&r, "seen"));
    r.act("file", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(sent(&calls, "listen"), 1, "refused while denied");
}

const GATED: Fixture = Fixture {
    app: r#"use level, Reading from "@fixture/sensor"

component App
  state a = true
  state b = true
  resource first = level(track="a", interval=50) when a as shape Reading else empty()
  resource second = level(track="b", interval=50) when b as shape Reading else empty()
  action showA(on: bool)
    a = on
  action showB(on: bool)
    b = on
  view
    column
      text first.id
      text second.id
"#,
    ..SENSOR
};

/// LLP 1161.002 D2, LLP 1133.009 D10 item 12: a reader whose gate closed is
/// idle and reads nothing. Its argument group is released while another
/// reader stays, the whole name with the last one, and opening the gate
/// asks again.
#[test]
fn a_reader_whose_gate_closed_releases_its_live_source() {
    let (_app, mut r, calls) = boot_with("gated", &GATED, GATED.grants);
    r.bind_extensions(&["sensor"], &[]);
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    let group = |track: &str| json!({ "track": track, "interval": 50.0 });
    let asked = |track: &str| json!({ "extension": "sensor", "source": "level", "origin": "app", "args": group(track) });
    let released =
        |track: &str| json!({ "extension": "sensor", "release": "level", "args": group(track) });
    let whole = json!({ "extension": "sensor", "release": "level" });
    let count = |want: &Json| calls.lock().unwrap().iter().filter(|c| *c == want).count();
    assert_eq!((count(&asked("a")), count(&asked("b"))), (1, 1));

    let (on, off) = (
        exact_runner::Value::Bool(true),
        exact_runner::Value::Bool(false),
    );
    r.act("showA", vec![off.clone()]).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(count(&released("a")), 1, "{:?}", calls.lock().unwrap());
    assert_eq!((count(&released("b")), count(&whole)), (0, 0));

    r.act("showA", vec![on]).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(count(&asked("a")), 2, "opening the gate asks again");

    r.act("showA", vec![off.clone()]).unwrap();
    r.act("showB", vec![off]).unwrap();
    pump(&mut r, &mut parked);
    assert_eq!(count(&whole), 1, "{:?}", calls.lock().unwrap());
}
