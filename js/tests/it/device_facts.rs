//! Regression tests for device-fact reads across reload validation, cold boot,
//! worker/mixed turns, and `render_web()` credentialed fetches (expo/exact#3597).
#![cfg(exact_js_engine)]

use exact_js::Module;
use exact_kernel::Kernel;
use exact_plan::Value;
use exact_runner::{Answer, DataError, DataSource, Outcome, Placement, Response, Runner, Store};
use std::sync::Arc;

const HBC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/entropy.hbc"));
const APP: &str = "test.entropy";
const GRANTS: &str =
    "net.fetch https://fixture.exact.test\nsecret.keep session\nauth.callback test.entropy:/cb\n";

fn ok(body: &str) -> Outcome {
    Outcome::Response(Response {
        status: 200,
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
    })
}

pub(super) fn render_ctx(url: &str) -> Arc<exact_runner::RenderWeb> {
    let origin = url.find("://").map(|i| {
        let rest = &url[i + 3..];
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        url[..i + 3 + end].to_string()
    });
    Arc::new(exact_runner::RenderWeb {
        url: Some(url.into()),
        origin,
        ..Default::default()
    })
}

pub(super) fn run_work(work: exact_runner::Work) -> Outcome {
    match work {
        exact_runner::Work::Now(run) => run(),
        exact_runner::Work::HttpResponse(run) => run(),
        exact_runner::Work::Later(start) => {
            let (tx, rx) = std::sync::mpsc::channel();
            start(exact_runner::Reply::new(move |o| tx.send(o).unwrap()));
            rx.recv().unwrap()
        }
    }
}

pub(super) fn drive_turns<D: DataSource>(r: &mut Runner<D>) {
    let mut parked: std::collections::HashMap<u64, u64> = std::collections::HashMap::new();
    for _ in 0..64 {
        let mut progressed = false;
        for req in r.take_requests() {
            if let Some(token) = req.request.continuation {
                match crate::runnable(r.dispatch_work(token)) {
                    exact_runner::Dispatch::Run(work) => {
                        let outcome = run_work(work);
                        r.fulfill(req.ticket, outcome).unwrap();
                        progressed = true;
                    }
                    exact_runner::Dispatch::Held => {
                        parked.insert(token, req.ticket);
                    }
                    _ => panic!("unexpected dispatch"),
                }
            }
        }
        for (token, dispatch) in r.release_work() {
            if let exact_runner::Dispatch::Run(work) = crate::runnable(dispatch) {
                let ticket = parked.remove(&token).expect("parked ticket");
                let outcome = run_work(work);
                r.fulfill(ticket, outcome).unwrap();
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }
}

/// Same-logic reload validation with a carried `fact_reader` answer (one that
/// called `exactHost()` and sent a POST) must not re-ask or repeat the POST at
/// live activation, because validation reused the carried answer rather than
/// evaluating a device-fact stand-in.
#[test]
fn same_logic_validation_does_not_repeat_carried_fact_post() {
    let src = r#"
component App
  resource posted = factHostPost() as shape string
  view
    text posted
"#;
    let plan = contract::compile(src).unwrap();
    let mut live_mod = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    live_mod.set_budget_ms(f64::INFINITY);
    live_mod.bind(&plan);
    let mut live = Runner::boot(
        plan.clone(),
        live_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let reqs = live.take_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].request.method, "POST");
    live.fulfill(reqs[0].ticket, ok("posted-1")).unwrap();
    assert_eq!(live.resource("posted"), Some(&Value::str("posted-1")));

    let carried = live.carry();
    let mut validation = Module::new(HBC.to_vec(), APP, GRANTS);
    validation.set_budget_ms(f64::INFINITY);
    validation.bind(&plan);
    validation.activate_for_validation().unwrap();
    let mut validated_runner = Runner::boot_carrying(
        plan.clone(),
        validation,
        Kernel::with_monospace(),
        &carried,
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(
        validated_runner.take_requests().is_empty(),
        "validation must reuse carried answer without issuing POST"
    );
    let merged = carried.with_validated_answers(validated_runner.carry());

    let mut next_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    next_mod.set_budget_ms(f64::INFINITY);
    next_mod.bind(&plan);
    let mut next = Runner::boot_carrying(
        plan,
        next_mod,
        Kernel::with_monospace(),
        &merged,
        Default::default(),
        "/",
    )
    .unwrap();
    next.data().activate().unwrap();
    next.data_ready().unwrap();
    assert!(
        next.take_requests().is_empty(),
        "live activation must not repeat a carried POST whose answer validation never evaluated"
    );
    assert_eq!(next.resource("posted"), Some(&Value::str("posted-1")));
}

/// Cold native boot (`ready() == false`) of a baked plan whose `else` fallback
/// reads `native.available` (or draws entropy) must succeed before first paint
/// and evaluate the live fallback at `data_ready()`.
#[test]
fn cold_native_boot_of_baked_else_fact_and_entropy_succeeds_before_data_ready() {
    let src = r#"
component App
  resource fallback = fetchFirst() as shape string else factNative()
  resource randFallback = fetchFirst() as shape string else uuid()
  view
    column
      text fallback
      text randFallback
"#;
    let unbaked = contract::compile(src).unwrap();
    let mut bake_mod = Module::inspect(HBC.to_vec()).unwrap();
    bake_mod.set_budget_ms(f64::INFINITY);
    let baked = contract::bake(unbaked, bake_mod).unwrap();

    for name in ["fallback#else", "randFallback#else"] {
        let row = baked
            .resources
            .iter()
            .find(|r| baked.str(r.name) == name)
            .unwrap();
        assert_eq!(row.initial.len, 0, "{name} must not bake build-host values");
    }

    let mut cold_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    cold_mod.set_budget_ms(f64::INFINITY);
    cold_mod.bind(&baked);
    let mut cold = Runner::boot(
        baked,
        cold_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .expect("cold native boot with unloaded JS engine must succeed");
    assert!(cold.take_requests().is_empty());
    assert_eq!(cold.resource("fallback"), Some(&Value::str("")));

    cold.data()
        .native()
        .unwrap()
        .host(Some(Arc::new(|_, _| {})));
    cold.data().activate().unwrap();
    cold.data_ready().unwrap();
    assert_eq!(
        cold.resource("fallback"),
        Some(&Value::str("true:1")),
        "data_ready must evaluate else factNative() with live native.available == true"
    );
    assert_eq!(
        cold.resource("randFallback")
            .and_then(Value::as_str)
            .map(str::len),
        Some(36),
        "data_ready must evaluate else uuid() live"
    );
    assert_eq!(cold.take_requests().len(), 2);
}

/// `Mixed` and `Placed(..., Placement::Worker)` turns preserve device-fact
/// observations across `data/src/envelope.rs` without subscribing to secret
/// writes, so worker and `Mixed` checkpoints list them in `checkpoint.open`
/// and hydration re-asks them (including caught credentialed GETs).
#[test]
fn worker_and_mixed_turns_preserve_fact_reader_and_reask_at_hydration() {
    #[derive(Clone, Default)]
    struct RustPid {
        id: &'static str,
    }
    impl DataSource for RustPid {
        fn app_id(&self) -> &str {
            APP
        }
        fn grants(&self) -> &str {
            "secret.keep session\n"
        }
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(
            &mut self,
            store: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            match source {
                "rustPid" => {
                    let _ = exact_data::crypto::process_identity(store);
                    Ok(Answer::Now(Value::str(self.id)))
                }
                other => Err(DataError::UnknownSource(other.into())),
            }
        }
    }

    let mixed_src = r#"
component App
  resource nat = factNative() as shape string
  resource caught = webMeCaught() as shape string
  resource rpid = rustPid() as shape string
  view
    column
      text nat
      text caught
      text rpid
"#;
    let mixed_plan = contract::compile(mixed_src).unwrap();
    let mut js_mod = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    js_mod.set_budget_ms(f64::INFINITY);
    js_mod.render_web(None);
    js_mod.bind(&mixed_plan);
    let mut rust_worker = exact_data::Placed::new(RustPid { id: "render-pid" }, Placement::Worker);
    rust_worker.activate().unwrap();
    let mixed = exact_data::Mixed::new(
        js_mod,
        rust_worker,
        &["factNative", "webMeCaught"],
        &["rustPid"],
    )
    .unwrap();
    let mut rendered = Runner::boot(
        mixed_plan.clone(),
        mixed,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    drive_turns(&mut rendered);
    assert_eq!(rendered.resource("nat"), Some(&Value::str("false:1")));
    assert_eq!(rendered.resource("caught"), Some(&Value::str("guest")));
    assert_eq!(rendered.resource("rpid"), Some(&Value::str("render-pid")));
    for name in ["nat", "caught", "rpid"] {
        assert!(
            rendered.resource_reads_store(name),
            "{name} counts as external read"
        );
        assert!(
            rendered.resource_reads_fact(name),
            "{name} must preserve fact_reader across worker/Mixed envelope"
        );
    }
    let cp = rendered.document_checkpoint("/");
    assert!(
        cp.readers.is_empty(),
        "fact readers must not enter checkpoint.readers: {:?}",
        cp.readers
    );
    assert_eq!(
        cp.open.len(),
        3,
        "all three Mixed fact readers must enter checkpoint.open: {:?}",
        cp
    );
    // Hydrate from Mixed checkpoint: caught credentialed GET must issue authenticated request,
    // native.available and rustPid must recompute on the client.
    let mut client_js = Module::new(HBC.to_vec(), APP, GRANTS);
    client_js.set_budget_ms(f64::INFINITY);
    client_js.native().unwrap().host(Some(Arc::new(|_, _| {})));
    client_js.bind(&mixed_plan);
    client_js.activate().unwrap();
    let mut client_rust = exact_data::Placed::new(RustPid { id: "client-pid" }, Placement::Worker);
    client_rust.activate().unwrap();
    let client_mixed = exact_data::Mixed::new(
        client_js,
        client_rust,
        &["factNative", "webMeCaught"],
        &["rustPid"],
    )
    .unwrap();
    let mut hydrated = Runner::boot_checkpoint(
        mixed_plan,
        client_mixed,
        Kernel::with_monospace(),
        &cp,
        Vec::new(),
        Default::default(),
        Default::default(),
        "/",
    )
    .unwrap();
    let drive_with_http = |r: &mut Runner<_>, body: &str| -> bool {
        let mut parked: std::collections::HashMap<u64, u64> = std::collections::HashMap::new();
        let mut fetched_me = false;
        for _ in 0..64 {
            let mut progressed = false;
            for req in r.take_requests() {
                if let Some(token) = req.request.continuation {
                    match crate::runnable(r.dispatch_work(token)) {
                        exact_runner::Dispatch::Run(work) => {
                            r.fulfill(req.ticket, run_work(work)).unwrap();
                            progressed = true;
                        }
                        exact_runner::Dispatch::Held => {
                            parked.insert(token, req.ticket);
                        }
                        _ => panic!("unexpected dispatch"),
                    }
                } else {
                    assert!(
                        req.request.url.ends_with("/me-caught"),
                        "{}",
                        req.request.url
                    );
                    fetched_me = true;
                    r.fulfill(req.ticket, ok(body)).unwrap();
                    progressed = true;
                }
            }
            for (token, dispatch) in r.release_work() {
                if let exact_runner::Dispatch::Run(work) = crate::runnable(dispatch) {
                    let ticket = parked.remove(&token).expect("parked ticket");
                    r.fulfill(ticket, run_work(work)).unwrap();
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }
        fetched_me
    };
    assert!(
        drive_with_http(&mut hydrated, "alice"),
        "hydration must re-issue caught credentialed GET"
    );
    assert_eq!(hydrated.resource("nat"), Some(&Value::str("true:1")));
    assert_eq!(hydrated.resource("caught"), Some(&Value::str("alice")));
    assert_eq!(hydrated.resource("rpid"), Some(&Value::str("client-pid")));

    // Pure worker-placed TypeScript module rendering `native.available` and caught credentialed GET.
    let worker_src = r#"
component App
  resource nat = factNative() as shape string
  resource caught = webMeCaught() as shape string
  view
    column
      text nat
      text caught
"#;
    let worker_plan = contract::compile(worker_src).unwrap();
    let mut inner = Module::new(HBC.to_vec(), APP, GRANTS);
    inner.set_budget_ms(f64::INFINITY);
    inner.render_web(None);
    inner.bind(&worker_plan);
    let mut worker = inner.placed(Placement::Worker);
    worker.activate().unwrap();
    let mut w_rendered = Runner::boot(
        worker_plan.clone(),
        worker,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    drive_turns(&mut w_rendered);
    assert_eq!(w_rendered.resource("nat"), Some(&Value::str("false:1")));
    assert_eq!(w_rendered.resource("caught"), Some(&Value::str("guest")));
    assert!(w_rendered.resource_reads_store("nat"));
    assert!(w_rendered.resource_reads_fact("nat"));
    assert!(w_rendered.resource_reads_fact("caught"));
    let w_cp = w_rendered.document_checkpoint("/");
    assert!(w_cp.readers.is_empty());
    assert_eq!(
        w_cp.open.len(),
        2,
        "worker checkpoint must list both in open: {:?}",
        w_cp
    );

    let mut w_client_inner = Module::new(HBC.to_vec(), APP, GRANTS);
    w_client_inner.set_budget_ms(f64::INFINITY);
    w_client_inner.bind(&worker_plan);
    let mut w_client = w_client_inner.placed(Placement::Worker);
    w_client.activate().unwrap();
    let mut w_hydrated = Runner::boot_checkpoint(
        worker_plan.clone(),
        w_client,
        Kernel::with_monospace(),
        &w_cp,
        Vec::new(),
        Default::default(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut w_parked: std::collections::HashMap<u64, u64> = std::collections::HashMap::new();
    let mut w_fetched_me = false;
    for _ in 0..64 {
        let mut progressed = false;
        for req in w_hydrated.take_requests() {
            if let Some(token) = req.request.continuation {
                match crate::runnable(w_hydrated.dispatch_work(token)) {
                    exact_runner::Dispatch::Run(work) => {
                        w_hydrated.fulfill(req.ticket, run_work(work)).unwrap();
                        progressed = true;
                    }
                    exact_runner::Dispatch::Held => {
                        w_parked.insert(token, req.ticket);
                    }
                    _ => panic!("unexpected dispatch"),
                }
            } else {
                assert!(
                    req.request.url.ends_with("/me-caught"),
                    "{}",
                    req.request.url
                );
                w_fetched_me = true;
                w_hydrated.fulfill(req.ticket, ok("bob")).unwrap();
                progressed = true;
            }
        }
        for (token, dispatch) in w_hydrated.release_work() {
            if let exact_runner::Dispatch::Run(work) = crate::runnable(dispatch) {
                let ticket = w_parked.remove(&token).expect("parked ticket");
                w_hydrated.fulfill(ticket, run_work(work)).unwrap();
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }
    assert!(
        w_fetched_me,
        "worker hydration must re-issue caught credentialed GET"
    );
    assert_eq!(w_hydrated.resource("caught"), Some(&Value::str("bob")));

    // Direct (main-thread) module preserves `fact_reader` in `checkpoint.open`.
    let mut direct_mod = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    direct_mod.set_budget_ms(f64::INFINITY);
    direct_mod.render_web(None);
    direct_mod.bind(&worker_plan);
    let d_rendered = Runner::boot(
        worker_plan.clone(),
        direct_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(d_rendered.resource_reads_fact("nat"));
    assert!(d_rendered.resource_reads_fact("caught"));
    let d_cp = d_rendered.document_checkpoint("/");
    assert!(d_cp.readers.is_empty());
    assert_eq!(d_cp.open, vec![0, 1]);

    let mut client_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    client_mod.set_budget_ms(f64::INFINITY);
    client_mod.bind(&worker_plan);
    client_mod.native().unwrap().host(Some(Arc::new(|_, _| {})));
    client_mod.activate().unwrap();
    let client = Runner::boot_checkpoint(
        worker_plan,
        client_mod,
        Kernel::with_monospace(),
        &d_cp,
        Vec::new(),
        Default::default(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(client.resource("nat"), Some(&Value::str("true:1")));
}

/// A `credentials` getter returning `"include"` once then `"omit"` must be read
/// once and defer during `render_web()`.
#[test]
fn render_web_reads_credentials_getter_once() {
    let src = r#"
component App
  resource getter = webGetterCreds() as shape string
  view
    text getter
"#;
    let plan = contract::compile(src).unwrap();
    let mut render_mod = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    render_mod.set_budget_ms(f64::INFINITY);
    render_mod.render_web(None);
    render_mod.bind(&plan);
    let mut rendered = Runner::boot(
        plan,
        render_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(
        rendered.take_requests().is_empty(),
        "getter returning 'include' on first read must defer rather than re-reading 'omit'"
    );
    assert!(rendered
        .document_checkpoint("/")
        .pending
        .iter()
        .any(|n| n == "getter"));
}

/// During `render_web()` with a page URL, direct same-origin fetches with
/// default `credentials: "same-origin"` (including relative URLs) defer before
/// hitting the network, while cross-origin fetches keep `Redirect::Follow` and
/// register their fetch tickets in `RenderWeb::same_origin_fetches` for the
/// transport hop gate.
#[test]
fn render_web_defers_same_origin_default_credentials_and_marks_cross_origin_fetches() {
    let src = r#"
component App
  resource same = webSameOrigin() as shape string
  resource sameCaught = webSameOriginCaught() as shape string
  resource rel = webRelative() as shape string
  resource relOmit = webRelativeOmit() as shape string
  resource cross = webCrossOrigin() as shape string
  resource toPage = webRedirectToPage() as shape string
  resource omitRedir = webRedirectOmit() as shape string
  resource manualRedir = webRedirectManual() as shape string
  view
    column
      text same
      text sameCaught
      text rel
      text relOmit
      text cross
      text toPage
      text omitRedir
      text manualRedir
"#;
    let plan = contract::compile(src).unwrap();
    let ctx = render_ctx("https://fixture.exact.test/");
    let mut render_mod = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    render_mod.set_budget_ms(f64::INFINITY);
    render_mod.render_web(Some(ctx.clone()));
    render_mod.bind(&plan);
    let mut rendered = Runner::boot(
        plan.clone(),
        render_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();

    let first_wave = rendered.take_requests();
    let mut first_urls: Vec<String> = first_wave.iter().map(|r| r.request.url.clone()).collect();
    first_urls.sort();
    assert_eq!(
        first_urls,
        vec![
            "https://cdn.exact.test/bounce-manual",
            "https://cdn.exact.test/bounce-omit",
            "https://cdn.exact.test/bounce-to-page",
            "https://cdn.exact.test/public",
            "https://fixture.exact.test/relative-pub",
        ],
        "same-origin default fetches (absolute and relative) must defer before network"
    );

    let tracked = ctx.same_origin_fetches.lock().unwrap().clone();
    for req in first_wave {
        let fetch_id = req.request.fetch.expect("fetch id");
        match req.request.url.as_str() {
            "https://fixture.exact.test/relative-pub" => {
                assert!(!tracked.contains(&fetch_id));
                rendered.fulfill(req.ticket, ok("rel-public")).unwrap();
            }
            "https://cdn.exact.test/public" => {
                assert!(tracked.contains(&fetch_id));
                assert_eq!(req.request.redirect, exact_runner::Redirect::Follow);
                rendered.fulfill(req.ticket, ok("cdn-public")).unwrap();
            }
            "https://cdn.exact.test/bounce-to-page" => {
                assert!(tracked.contains(&fetch_id));
                assert_eq!(req.request.redirect, exact_runner::Redirect::Follow);
                rendered
                    .fulfill(
                        req.ticket,
                        Outcome::Failed {
                            kind: exact_runner::FailureKind::Refused,
                            message: exact_runner::RENDER_CREDENTIALS_REFUSAL.into(),
                        },
                    )
                    .unwrap();
            }
            "https://cdn.exact.test/bounce-omit" => {
                assert!(!tracked.contains(&fetch_id));
                assert_eq!(req.request.redirect, exact_runner::Redirect::Follow);
                rendered.fulfill(req.ticket, ok("omit-followed")).unwrap();
            }
            "https://cdn.exact.test/bounce-manual" => {
                assert!(tracked.contains(&fetch_id));
                assert_eq!(req.request.redirect, exact_runner::Redirect::Manual);
                rendered
                    .fulfill(
                        req.ticket,
                        Outcome::Response(Response {
                            status: 302,
                            headers: vec![(
                                "location".into(),
                                "https://fixture.exact.test/x".into(),
                            )],
                            body: Vec::new(),
                        }),
                    )
                    .unwrap();
            }
            other => panic!("unexpected first-wave url: {other}"),
        }
    }

    assert!(rendered.take_requests().is_empty());
    let cp = rendered.document_checkpoint("/");
    for name in ["same", "rel", "toPage"] {
        assert!(cp.pending.iter().any(|n| n == name), "{name} pending");
        assert!(!cp.answers.iter().any(|(n, ..)| n == name));
    }
    assert_eq!(
        cp.answers
            .iter()
            .find(|(n, ..)| n == "sameCaught")
            .map(|(_, _, _, v)| v.as_str()),
        Some(Some("guest"))
    );
    assert!(cp.open.iter().any(|&idx| cp.answers[idx].0 == "sameCaught"));
    for (name, expected) in [
        ("relOmit", "rel-public"),
        ("cross", "cdn-public"),
        ("omitRedir", "omit-followed"),
        ("manualRedir", "302"),
    ] {
        assert_eq!(rendered.resource(name), Some(&Value::str(expected)));
        assert!(!cp.open.iter().any(|&idx| cp.answers[idx].0 == name));
    }
}

/// `exact_render::Anonymous` forwards `render_web(Some(RenderWeb))` into Hermes
/// `Module`, so same-origin default fetches defer instead of freezing `"guest"`
/// into the checkpoint with empty `open`/`pending`.
#[cfg(unix)]
#[test]
fn anonymous_forwards_render_web_url_for_same_origin_credential_deferral() {
    let src = r#"
component App
  resource same = webSameOrigin() as shape string
  resource sameCaught = webSameOriginCaught() as shape string
  view
    column
      text same
      text sameCaught
"#;
    let plan = contract::compile(src).unwrap();
    let mut inner = Module::new(HBC.to_vec(), APP, GRANTS);
    inner.set_budget_ms(f64::INFINITY);
    let mut anon = exact_render::Anonymous::new(inner);
    anon.render_web(Some(render_ctx("https://fixture.exact.test/")));
    anon.bind(&plan);
    anon.activate().unwrap();
    let mut rendered = Runner::boot(
        plan,
        anon,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(
        rendered.take_requests().is_empty(),
        "same-origin default fetches must defer before hitting the network"
    );
    let cp = rendered.document_checkpoint("/");
    assert!(
        cp.pending.iter().any(|n| n == "same"),
        "same-origin fetch must stay pending in rendered checkpoint: {:?}",
        cp.pending
    );
    assert!(
        cp.open.iter().any(|&idx| cp.answers[idx].0 == "sameCaught"),
        "caught same-origin fetch must be listed in checkpoint.open: {:?}",
        cp.open
    );
}

pub(super) struct LocalServer {
    addr: std::net::SocketAddr,
    pub(super) origin: String,
    seen: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl LocalServer {
    pub(super) fn start(
        respond: impl Fn(&str, &str) -> (u16, Vec<(String, String)>, String) + Send + 'static,
    ) -> Self {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::atomic::{AtomicBool, Ordering};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (seen_bg, stop_bg) = (seen.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stop_bg.load(Ordering::Acquire) {
                    break;
                }
                let Ok(mut stream) = stream else { break };
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 || stop_bg.load(Ordering::Acquire) {
                    continue;
                }
                let head = String::from_utf8_lossy(&buf[..n]);
                let mut parts = head.lines().next().unwrap_or("").split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                seen_bg.lock().unwrap().push((method.clone(), path.clone()));
                let (status, headers, body) = respond(&method, &path);
                let mut reply = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                for (k, v) in headers {
                    reply.push_str(&format!("{k}: {v}\r\n"));
                }
                reply.push_str("\r\n");
                reply.push_str(&body);
                let _ = stream.write_all(reply.as_bytes());
                let _ = stream.flush();
            }
        });
        Self {
            addr,
            origin: format!("http://127.0.0.1:{}", addr.port()),
            seen,
            stop,
            thread: Some(thread),
        }
    }

    pub(super) fn hits(&self) -> Vec<(String, String)> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for LocalServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

pub(super) fn settle_client<D: DataSource>(
    runner: &mut Runner<D>,
    executor: &exact_render::Executor,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        executor.forget(|ticket| runner.holds(ticket));
        for r in runner.take_requests() {
            let work = match r.request.continuation {
                Some(token) => match runner.dispatch_work(token) {
                    exact_runner::Dispatch::Run(w) => Some(w),
                    _ => None,
                },
                None => None,
            };
            executor.run(r, work).unwrap();
        }
        if runner.pending().is_empty() {
            return;
        }
        let mut drained = false;
        for (ticket, outcome, timing) in executor.drain() {
            drained = true;
            runner.fulfill_measured(ticket, outcome, timing).unwrap();
        }
        if !drained {
            assert!(
                std::time::Instant::now() < deadline,
                "client settle timed out with pending: {:?}",
                runner.pending()
            );
            executor.wait(deadline);
        }
    }
}

/// During SSR, an imperative POST defers unsent to the
/// client so hydration issues it once with live device facts, while an
/// independent declared POST (`plan.fetches`) still settles once in SSR and adopts.
#[test]
fn ssr_defers_effectful_post_after_device_fact_so_hydration_never_repeats_it() {
    let api = LocalServer::start(|method, path| (200, vec![], format!("\"{method}:{path}\"")));
    let fact_url = format!("{}/fact-post", api.origin);
    let pub_url = format!("{}/pub-post", api.origin);
    let src = format!(
        r#"
source pubPostSrc(tag: string) as shape string
  url "{pub_url}"
  method "POST"
  body json

component App
  resource factPost = factNativePost("{fact_url}") as shape string
  resource pubPost = pubPostSrc("public") as shape string
  view
    column
      text factPost
      text pubPost
"#
    );
    let plan = contract::compile(&src).unwrap();
    let exec_grants = format!("net.fetch {}\n", api.origin);
    let mut render_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    render_mod.set_budget_ms(f64::INFINITY);
    let mut anon = exact_render::Anonymous::new(render_mod);
    anon.bind(&plan);
    anon.activate().unwrap();
    let mut rendered = Runner::boot(
        plan.clone(),
        anon,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let executor = exact_render::Executor::start(&exec_grants);
    exact_render::settle(
        &mut rendered,
        &executor,
        std::time::Instant::now() + std::time::Duration::from_secs(5),
    )
    .unwrap();
    let cp = rendered.document_checkpoint("/");

    assert_eq!(
        api.hits(),
        vec![("POST".to_string(), "/pub-post".to_string())],
        "SSR must not send the fact-dependent POST, while allowing the public POST"
    );
    assert!(
        cp.pending.iter().any(|n| n == "factPost"),
        "factPost must stay pending in checkpoint: {:?}",
        cp
    );
    assert!(
        !cp.answers.iter().any(|(n, ..)| n == "factPost"),
        "factPost must not freeze into checkpoint.answers"
    );

    let mut client_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    client_mod.set_budget_ms(f64::INFINITY);
    client_mod.bind(&plan);
    client_mod.native().unwrap().host(Some(Arc::new(|_, _| {})));
    client_mod.activate().unwrap();
    let mut hydrated = Runner::boot_checkpoint(
        plan,
        client_mod,
        Kernel::with_monospace(),
        &cp,
        Vec::new(),
        Default::default(),
        Default::default(),
        "/",
    )
    .unwrap();
    let reqs = hydrated.take_requests();
    assert_eq!(
        reqs.iter()
            .map(|r| r.request.url.as_str())
            .collect::<Vec<_>>(),
        vec![fact_url.as_str()],
        "hydration must issue only factPost once and adopt pubPost without repeating it"
    );
    assert_eq!(reqs[0].request.body, b"true");
}

/// Rendering `/guides/one` passes the full document URL
/// to `fetchURL`, so `fetch("data.json", {credentials: "omit"})` requests
/// `/guides/data.json` rather than `/data.json`.
#[test]
fn ssr_resolves_relative_fetch_against_rendered_document_url() {
    let page = LocalServer::start(|_, path| (200, vec![], format!("at:{path}")));
    let src = r#"
component App
  resource data = webFetchOmit("data.json") as shape string
  view
    text data
"#;
    let plan = contract::compile(src).unwrap();
    let exec_grants = format!("net.fetch {}\n", page.origin);
    let doc_url = format!("{}/guides/one", page.origin);
    let ctx = render_ctx(&doc_url);
    let mut render_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    render_mod.set_budget_ms(f64::INFINITY);
    let mut anon = exact_render::Anonymous::new(render_mod);
    anon.render_web(Some(ctx.clone()));
    anon.bind(&plan);
    anon.activate().unwrap();
    let mut rendered = Runner::boot(
        plan,
        anon,
        Kernel::with_monospace(),
        Default::default(),
        "/guides/one",
    )
    .unwrap();
    let executor = exact_render::Executor::start(&exec_grants);
    executor.set_render(Some(ctx));
    exact_render::settle(
        &mut rendered,
        &executor,
        std::time::Instant::now() + std::time::Duration::from_secs(5),
    )
    .unwrap();

    assert_eq!(
        page.hits(),
        vec![("GET".to_string(), "/guides/data.json".to_string())],
        "relative fetch on /guides/one must resolve to /guides/data.json"
    );
    assert_eq!(
        rendered.resource("data"),
        Some(&Value::str("at:/guides/data.json"))
    );
}

/// `render_web()` hands cross-origin
/// redirects and their single `exactTimeout` directly to the transport (no
/// duplicate JS redirect loop; deadline expiry across hops is tested
/// deterministically in `exact-executor::reach::executor_tests`) while checking
/// `same-origin` redirect hops against the page origin before contact.
#[test]
fn ssr_redirect_shares_one_exact_timeout_and_checks_page_origin_in_transport() {
    let page = LocalServer::start(|_, path| (200, vec![], format!("page:{path}")));
    let dest = LocalServer::start(|_, path| (200, vec![], format!("dest:{path}")));
    let dest_origin = dest.origin.clone();
    let page_origin = page.origin.clone();
    let cdn = LocalServer::start(move |_, path| match path {
        "/to-page" => (
            302,
            vec![("Location".into(), format!("{page_origin}/secret"))],
            String::new(),
        ),
        "/to-page-caught" => (
            302,
            vec![("Location".into(), format!("{page_origin}/secret-caught"))],
            String::new(),
        ),
        "/to-page-omit" => (
            302,
            vec![("Location".into(), format!("{page_origin}/public"))],
            String::new(),
        ),
        "/to-dest" => (
            302,
            vec![("Location".into(), format!("{dest_origin}/ok"))],
            String::new(),
        ),
        _ => (200, vec![], "cdn".into()),
    });

    // Confirm `render_web()` emits one `Redirect::Follow` request carrying the
    // single `exactTimeout` deadline rather than looping manually in JS.
    let timed_plan = contract::compile(&format!(
        "component App\n  resource timed = webFetchTimed(\"{}/to-dest\", 1234) as shape string\n  view\n    text timed\n",
        cdn.origin
    ))
    .unwrap();
    let mut inspect_mod = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    inspect_mod.set_budget_ms(f64::INFINITY);
    inspect_mod.render_web(Some(render_ctx(&format!("{}/", page.origin))));
    inspect_mod.bind(&timed_plan);
    let mut probe = Runner::boot(
        timed_plan,
        inspect_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let probed = probe.take_requests();
    assert_eq!(probed.len(), 1);
    assert_eq!(probed[0].request.redirect, exact_runner::Redirect::Follow);
    assert_eq!(probed[0].request.timeout_ms, Some(1234));

    let src = format!(
        r#"
component App
  resource timed = webFetchTimed("{}/to-dest", 5000) as shape string
  resource toPage = webFetchDefault("{}/to-page") as shape string
  resource toPageCaught = webFetchDefaultCaught("{}/to-page-caught") as shape string
  resource toDest = webFetchDefault("{}/to-dest") as shape string
  resource omitRedir = webFetchOmit("{}/to-page-omit") as shape string
  resource manualRedir = webFetchManual("{}/to-page") as shape string
  view
    column
      text timed
      text toPage
      text toPageCaught
      text toDest
      text omitRedir
      text manualRedir
"#,
        cdn.origin, cdn.origin, cdn.origin, cdn.origin, cdn.origin, cdn.origin
    );
    let plan = contract::compile(&src).unwrap();
    let exec_grants = format!(
        "net.fetch {}\nnet.fetch {}\nnet.fetch {}\n",
        page.origin, cdn.origin, dest.origin
    );
    let ctx = render_ctx(&format!("{}/", page.origin));
    let mut render_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    render_mod.set_budget_ms(f64::INFINITY);
    let mut anon = exact_render::Anonymous::new(render_mod);
    anon.render_web(Some(ctx.clone()));
    anon.bind(&plan);
    anon.activate().unwrap();
    let mut rendered = Runner::boot(
        plan,
        anon,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let executor = exact_render::Executor::start(&exec_grants);
    executor.set_render(Some(ctx));
    exact_render::settle(
        &mut rendered,
        &executor,
        std::time::Instant::now() + std::time::Duration::from_secs(5),
    )
    .unwrap();
    let cp = rendered.document_checkpoint("/");

    assert_eq!(
        page.hits(),
        vec![("GET".to_string(), "/public".to_string())],
        "page origin must only receive the credentials:omit redirect, never same-origin redirects"
    );
    let ans = |name: &str| {
        cp.answers
            .iter()
            .find(|(n, ..)| n == name)
            .and_then(|(_, _, _, v)| v.as_str())
    };
    assert_eq!(ans("timed"), Some("ok:200"));
    assert!(cp.pending.iter().any(|n| n == "toPage"));
    assert_eq!(ans("toPageCaught"), Some("guest"));
    assert!(cp
        .open
        .iter()
        .any(|&idx| cp.answers[idx].0 == "toPageCaught"));
    assert_eq!(ans("toDest"), Some("dest:/ok"));
    assert_eq!(ans("omitRedir"), Some("page:/public"));
    assert_eq!(ans("manualRedir"), Some("302"));
}

/// `report()` fetches from error event listeners are
/// refused quietly during `render_web()` (matching bake), never sending
/// credentialed requests or underflowing `reporting`.
#[test]
fn render_web_refuses_error_listener_report_fetches() {
    let src = r#"
component App
  resource rep = webTriggerReport("https://cdn.exact.test/report") as shape string
  view
    text rep
"#;
    let plan = contract::compile(src).unwrap();
    let mut render_mod = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    render_mod.set_budget_ms(f64::INFINITY);
    render_mod.render_web(Some(render_ctx("https://fixture.exact.test/")));
    render_mod.bind(&plan);
    let mut rendered = Runner::boot(
        plan,
        render_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(
        rendered.take_requests().is_empty(),
        "error-listener report() during render_web() must send no request"
    );
    let out = rendered
        .resource("rep")
        .and_then(Value::as_str)
        .unwrap_or("");
    assert!(
        out.starts_with("render:"),
        "error-listener report() during render_web() must reject with render refusal, got: {out}"
    );
}

// A fact observed after the POST was sent cannot cause adoption to repeat it.
#[test]
fn ssr_post_that_reads_device_fact_in_parse_is_not_replayed_at_hydration() {
    let api = LocalServer::start(|method, path| match (method, path) {
        ("POST", "/create-ts") => (201, vec![], "ts-created".into()),
        ("GET", "/read-ts") => (200, vec![], "ts-read".into()),
        _ => (404, vec![], "missing".into()),
    });
    let ts_post = format!("{}/create-ts", api.origin);
    let ts_get = format!("{}/read-ts", api.origin);
    let src = format!(
        r#"
component App
  resource created = postThenFactNative("{ts_post}") as shape string
  resource fetched = getThenFactNative("{ts_get}") as shape string
  view
    column
      text created
      text fetched
"#
    );
    let plan = contract::compile(&src).unwrap();
    let exec_grants = format!("net.fetch {}\n", api.origin);
    let mut render_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    render_mod.set_budget_ms(f64::INFINITY);
    let mut anon = exact_render::Anonymous::new(render_mod);
    anon.bind(&plan);
    anon.activate().unwrap();
    let mut rendered = Runner::boot(
        plan.clone(),
        anon,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let executor = exact_render::Executor::start(&exec_grants);
    exact_render::settle(
        &mut rendered,
        &executor,
        std::time::Instant::now() + std::time::Duration::from_secs(5),
    )
    .unwrap();
    let cp = rendered.document_checkpoint("/");
    let mut hits = api.hits();
    hits.sort();
    assert_eq!(
        hits,
        [
            ("GET".into(), "/read-ts".into()),
            ("POST".into(), "/create-ts".into())
        ]
    );
    assert!(cp.pending.is_empty(), "{cp:?}");
    assert!(
        !cp.open.iter().any(|&i| cp.answers[i].0 == "created"),
        "{cp:?}"
    );
    assert!(
        cp.open.iter().any(|&i| cp.answers[i].0 == "fetched"),
        "completed GET that read a fact in parse must still enter checkpoint.open: {:?}",
        cp
    );

    let mut client_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    client_mod.set_budget_ms(f64::INFINITY);
    client_mod.bind(&plan);
    client_mod.native().unwrap().host(Some(Arc::new(|_, _| {})));
    client_mod.activate().unwrap();
    let mut hydrated = Runner::boot_checkpoint(
        plan,
        client_mod,
        Kernel::with_monospace(),
        &cp,
        Vec::new(),
        Default::default(),
        Default::default(),
        "/",
    )
    .unwrap();
    settle_client(&mut hydrated, &executor);
    assert_eq!(
        api.hits()
            .into_iter()
            .filter(|(m, p)| m == "POST" && p == "/create-ts")
            .count(),
        1,
        "TS POST must execute once across render and adoption"
    );
    assert_eq!(
        hydrated.resource("created"),
        Some(&Value::str("false:ts-created")),
        "hydration keeps the result of the POST"
    );
    assert_eq!(
        hydrated.resource("fetched"),
        Some(&Value::str("true:ts-read"))
    );
}

/// Declared POSTs whose resource depends on a
/// device-fact-reading resource through arguments, a derive, or a `when`
/// gate must defer unsent during SSR so hydration issues them once with the
/// client's device fact, while an independent declared POST runs once in SSR.
#[test]
fn ssr_defers_effectful_post_depending_on_fact_reading_resource() {
    let api = LocalServer::start(|method, path| (200, vec![], format!("\"{method}:{path}\"")));
    let direct_url = format!("{}/order-direct", api.origin);
    let derived_url = format!("{}/order-derived", api.origin);
    let gated_url = format!("{}/order-gated", api.origin);
    let pub_url = format!("{}/pub-post", api.origin);
    let src = format!(
        r#"
source orderDirectSrc(val: string) as shape string
  url "{direct_url}"
  method "POST"
  body json

source orderDerivedSrc(val: string) as shape string
  url "{derived_url}"
  method "POST"
  body json

source orderGatedSrc(val: string) as shape string
  url "{gated_url}"
  method "POST"
  body json

source pubPostSrc(val: string) as shape string
  url "{pub_url}"
  method "POST"
  body json

component App
  resource hasNative = factNative() as shape string
  derive label = `d:${{hasNative}}`
  resource orderDirect = orderDirectSrc(hasNative) as shape string
  resource orderDerived = orderDerivedSrc(label) as shape string
  resource orderGated = orderGatedSrc("ok") when hasNative == "false:1" as shape string
  resource pubPost = pubPostSrc("public") as shape string
  view
    column
      text orderDirect
      text orderDerived
      text orderGated
      text pubPost
"#
    );
    let plan = contract::compile(&src).unwrap();
    let exec_grants = format!("net.fetch {}\n", api.origin);
    let mut render_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    render_mod.set_budget_ms(f64::INFINITY);
    let mut anon = exact_render::Anonymous::new(render_mod);
    anon.bind(&plan);
    anon.activate().unwrap();
    let mut rendered = Runner::boot(
        plan.clone(),
        anon,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let executor = exact_render::Executor::start(&exec_grants);
    exact_render::settle(
        &mut rendered,
        &executor,
        std::time::Instant::now() + std::time::Duration::from_secs(5),
    )
    .unwrap();
    let cp = rendered.document_checkpoint("/");
    assert_eq!(
        api.hits(),
        vec![("POST".to_string(), "/pub-post".to_string())],
        "SSR must defer every fact-dependent declared POST before dispatch"
    );
    for name in ["orderDirect", "orderDerived", "orderGated"] {
        assert!(
            cp.pending.iter().any(|n| n == name),
            "{name} must stay pending in checkpoint: {:?}",
            cp
        );
    }

    let mut client_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    client_mod.set_budget_ms(f64::INFINITY);
    client_mod.bind(&plan);
    client_mod.native().unwrap().host(Some(Arc::new(|_, _| {})));
    client_mod.activate().unwrap();
    let mut hydrated = Runner::boot_checkpoint(
        plan,
        client_mod,
        Kernel::with_monospace(),
        &cp,
        Vec::new(),
        Default::default(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut reqs: Vec<(String, String)> = hydrated
        .take_requests()
        .into_iter()
        .map(|r| {
            (
                r.request.url,
                String::from_utf8_lossy(&r.request.body).into_owned(),
            )
        })
        .collect();
    reqs.sort();
    assert_eq!(
        reqs,
        vec![
            (derived_url, r#"{"val":"d:true:1"}"#.to_string()),
            (direct_url, r#"{"val":"true:1"}"#.to_string()),
        ],
        "hydration must issue direct and derived POSTs once with the client's value, skip the closed gate, and never repeat pubPost"
    );
}

/// A linked Rust source that reads a device fact and
/// returns `Request::post_json("HTTP://…", …)` (uppercase scheme) must still
/// defer unsent during SSR.
#[test]
fn ssr_defers_uppercase_http_scheme_post_after_device_fact() {
    let api = LocalServer::start(|method, path| (200, vec![], format!("{method}:{path}")));
    let upper_url = format!(
        " HTTP://{}/upper ",
        api.origin.strip_prefix("http://").unwrap()
    );
    struct UpperPost {
        url: String,
    }
    impl DataSource for UpperPost {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(&mut self, store: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            let pid = exact_data::crypto::process_identity(store);
            Ok(Answer::Later(exact_runner::Request::post_json(
                &self.url,
                &format!("\"{pid}\""),
            )))
        }
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            outcome: Outcome,
        ) -> Result<Answer, DataError> {
            let text = match outcome {
                Outcome::Response(r) => String::from_utf8_lossy(&r.body).into_owned(),
                _ => "err".into(),
            };
            Ok(Answer::Now(Value::str(&text)))
        }
    }
    let plan = contract::compile(
        "component App\n  resource posted = upper() as shape string\n  view\n    text posted\n",
    )
    .unwrap();
    let exec_grants = format!("net.fetch {}\n", api.origin);
    let mut rendered = Runner::boot(
        plan,
        exact_render::Anonymous::new(UpperPost { url: upper_url }),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let executor = exact_render::Executor::start(&exec_grants);
    exact_render::settle(
        &mut rendered,
        &executor,
        std::time::Instant::now() + std::time::Duration::from_secs(5),
    )
    .unwrap();
    let cp = rendered.document_checkpoint("/");
    assert!(
        api.hits().is_empty(),
        "uppercase HTTP:// POST after a device-fact read must defer unsent during SSR, got {:?}",
        api.hits()
    );
    assert!(cp.pending.iter().any(|n| n == "posted"), "{:?}", cp);
}
