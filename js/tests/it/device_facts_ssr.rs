//! SSR regression tests for Round 9 device-fact findings (expo/exact#3597):
//! POST continuation facts, enclosing `if` conditions, synchronous `else`
//! `authCallback()` with site origin, and per-member list fact checks.
#![cfg(exact_js_engine)]

use super::device_facts::{render_ctx, settle_client, LocalServer};
use exact_js::Module;
use exact_kernel::Kernel;
use exact_plan::Value;
use exact_runner::{DataSource, Outcome, RenderHttpPolicy, Runner};
use std::sync::Arc;

fn post_policy<D: DataSource>(runner: &Runner<D>, ticket: u64) -> RenderHttpPolicy {
    runner.render_http_policy(&exact_runner::RequestOut {
        completion: None,
        ticket,
        target: String::new(),
        class: exact_runner::RequestClass::Ordered,
        request: exact_runner::Request::post_json("https://fixture.exact.test/p", "{}"),
        forced: false,
    })
}

fn boot_ssr(plan: &exact_plan::Plan, seed: Option<u64>) -> Runner<exact_render::Anonymous<Module>> {
    let mut m = Module::new(HBC.to_vec(), APP, GRANTS).with_agent_seed(seed);
    m.set_budget_ms(f64::INFINITY);
    let mut anon = exact_render::Anonymous::new(m);
    anon.bind(plan);
    anon.activate().unwrap();
    Runner::boot(
        plan.clone(),
        anon,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn boot_hydrated(
    plan: exact_plan::Plan,
    cp: &exact_runner::Checkpoint,
    seed: Option<u64>,
    native: bool,
) -> Runner<Module> {
    let mut m = Module::new(HBC.to_vec(), APP, GRANTS).with_agent_seed(seed);
    m.set_budget_ms(f64::INFINITY);
    if native {
        m.native().unwrap().host(Some(Arc::new(|_, _| {})));
    }
    m.bind(&plan);
    m.activate().unwrap();
    Runner::boot_checkpoint(
        plan,
        m,
        Kernel::with_monospace(),
        cp,
        Vec::new(),
        Default::default(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn settle_ssr<D: DataSource>(
    r: &mut Runner<D>,
    exec: &exact_render::Executor,
) -> exact_render::Settled {
    exact_render::settle(
        r,
        exec,
        std::time::Instant::now() + std::time::Duration::from_secs(5),
    )
    .unwrap()
}

const HBC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/entropy.hbc"));
const APP: &str = "test.entropy";
const GRANTS: &str =
    "net.fetch https://fixture.exact.test\nsecret.keep session\nauth.callback test.entropy:/cb\n";

#[test]
fn ssr_adopts_a_public_post_without_repeating_it() {
    let api = LocalServer::start(|method, path| (200, vec![], format!("{method} {path}")));
    let url = format!("{}/graphql", api.origin);
    let plan = contract::compile(&format!(
        "component App\n  resource order = publicPost(\"{url}\") as shape string\n  view\n    text order\n",
    ))
    .unwrap();
    let executor = exact_render::Executor::start(&format!("net.fetch {}", api.origin));
    let mut rendered = boot_ssr(&plan, None);
    assert_eq!(
        settle_ssr(&mut rendered, &executor),
        exact_render::Settled::Complete
    );
    let cp = rendered.document_checkpoint("/");
    assert_eq!(
        rendered.resource("order"),
        Some(&Value::str("POST /graphql"))
    );
    assert!(cp.pending.is_empty() && cp.open.is_empty(), "{cp:?}");
    let mut hydrated = boot_hydrated(plan, &cp, None, false);
    settle_client(&mut hydrated, &executor);
    assert_eq!(hydrated.resource("order"), rendered.resource("order"));
    assert_eq!(api.hits(), [("POST".into(), "/graphql".into())]);
}

#[test]
fn ssr_adopts_a_held_post_only_if_its_first_hop_was_admitted() {
    use exact_runner::{Answer, DataError, Request, Store};

    #[derive(Clone)]
    struct Post {
        url: String,
        grants: String,
        held: bool,
    }

    impl DataSource for Post {
        fn grants(&self) -> &str {
            &self.grants
        }

        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }

        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            let request = Request::post_json(&self.url, "{}");
            Ok(Answer::Later(if self.held {
                request.held()
            } else {
                request
            }))
        }

        fn parse(
            &mut self,
            store: &mut Store,
            _: &str,
            _: &[Value],
            outcome: Outcome,
        ) -> Result<Answer, DataError> {
            assert!(matches!(outcome, Outcome::Response(_)), "{outcome:?}");
            store.observe_fact_reads(1);
            Ok(Answer::Now(Value::str("created")))
        }
    }

    let api = LocalServer::start(|_, _| (201, vec![], "created".into()));
    let plan = contract::compile(
        "component App\n  resource order = create() as shape string\n  view\n    text order\n",
    )
    .unwrap();
    let url = format!("{}/create", api.origin);
    for admitted in [false, true] {
        let data = Post {
            url: url.clone(),
            grants: if admitted {
                format!("net.fetch {}", api.origin)
            } else {
                "net.fetch http:".into()
            },
            held: admitted,
        };
        let anonymous = exact_render::Anonymous::new(data.clone());
        let executor = exact_render::Executor::start(anonymous.grants());
        let mut rendered = Runner::boot(
            plan.clone(),
            anonymous,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        assert_eq!(
            settle_ssr(&mut rendered, &executor),
            exact_render::Settled::Complete
        );
        let cp = rendered.document_checkpoint("/");
        let mut hydrated = Runner::boot_checkpoint(
            plan.clone(),
            data,
            Kernel::with_monospace(),
            &cp,
            Vec::new(),
            Default::default(),
            Default::default(),
            "/",
        )
        .unwrap();
        if admitted {
            assert_eq!(hydrated.resource("order"), Some(&Value::str("created")));
            assert!(cp.pending.is_empty() && cp.open.is_empty(), "{cp:?}");
            assert!(hydrated.take_requests().is_empty());
        } else {
            assert_eq!(cp.pending, ["order"], "{cp:?}");
            assert_eq!(hydrated.take_requests()[0].request.url, url);
        }
    }
    assert_eq!(api.hits(), [("POST".into(), "/create".into())]);
}

#[test]
fn ssr_keeps_the_placeholder_when_an_admitted_post_then_needs_the_device() {
    let api = LocalServer::start(|_, _| (201, vec![], "created".into()));
    let url = format!("{}/create", api.origin);
    let plan = contract::compile(&format!(
        "component App\n  resource order = postThenProcess(\"{url}\") as shape string else empty()\n  view\n    text order\n",
    ))
    .unwrap();
    let executor = exact_render::Executor::start(&format!("net.fetch {}", api.origin));
    let mut rendered = boot_ssr(&plan, None);
    settle_ssr(&mut rendered, &executor);
    let cp = rendered.document_checkpoint("/");
    assert_eq!(rendered.resource("order"), Some(&Value::str("")));
    assert!(cp.pending.is_empty() && cp.open.is_empty(), "{cp:?}");
    let mut hydrated = boot_hydrated(plan, &cp, None, false);
    settle_client(&mut hydrated, &executor);
    assert_eq!(hydrated.resource("order"), rendered.resource("order"));
    assert_eq!(api.hits(), [("POST".into(), "/create".into())]);
}

/// An enclosing `if` condition that reads a device-fact
/// resource must taint a child component's declared POST so SSR defers it before
/// dispatch and a client that never mounts the child sends zero POSTs.
#[test]
fn ssr_defers_child_declared_post_under_fact_if_condition() {
    let api = LocalServer::start(|_, path| (200, vec![], format!("\"{path}\"")));
    let src = format!(
        r#"
source postOrder(tag: string) as shape string
  url "{}/child-order"
  method "POST"
  body json

source postPublic(tag: string) as shape string
  url "{}/pub-order"
  method "POST"
  body json

component App
  resource flag = factNative() as shape string
  resource pubOrder = postPublic("pub") as shape string
  view
    column
      text pubOrder
      if flag == "false:1"
        OrderChild()

component OrderChild
  resource order = postOrder("child") as shape string
  view
    text order
"#,
        api.origin, api.origin
    );
    let plan = contract::compile(&src).unwrap();
    let exec_grants = format!("net.fetch {}\n", api.origin);
    let executor = exact_render::Executor::start(&exec_grants);

    let mut rendered = boot_ssr(&plan, None);
    let child_ticket = rendered
        .pending()
        .into_iter()
        .find(|(name, _)| name.contains("order"))
        .expect("child order ticket")
        .1;
    assert_eq!(
        post_policy(&rendered, child_ticket),
        RenderHttpPolicy::Defer,
        "child resource under fact-reading `if` must defer"
    );
    settle_ssr(&mut rendered, &executor);
    assert_eq!(
        api.hits(),
        vec![("POST".to_string(), "/pub-order".to_string())],
        "SSR must defer child declared POST under fact-reading `if` while allowing public declared POST"
    );
    let cp = rendered.document_checkpoint("/");
    let mut hydrated = boot_hydrated(plan, &cp, None, true);
    assert!(
        hydrated.take_requests().is_empty(),
        "native client with native.available == true never mounts OrderChild and sends no POST"
    );
}

/// A synchronous `else` fallback that returns `"waiting"`
/// at bake and calls `authCallback()` on the web succeeds at bake and renders
/// `<origin>/.exact/auth/callback` synchronously when `Site.origin` is known.
#[test]
fn ssr_synchronous_else_auth_callback_uses_rendered_page_origin() {
    let api = LocalServer::start(|_, _| (200, vec![], "live".into()));
    let slow_url = format!("{}/slow", api.origin);
    let src = format!(
        r#"
component App
  resource data = webFetchOmit("{slow_url}") as shape string else callbackFallback()
  view
    text data
"#
    );
    let unbaked = contract::compile(&src).unwrap();
    let mut bake_mod = Module::inspect(HBC.to_vec()).unwrap();
    bake_mod.set_budget_ms(f64::INFINITY);
    let baked = contract::bake(unbaked, bake_mod).unwrap();

    let mut render_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    render_mod.set_budget_ms(f64::INFINITY);
    let mut anon = exact_render::Anonymous::new(render_mod);
    anon.render_web(Some(render_ctx("https://site.test/login")));
    anon.bind(&baked);
    anon.activate().unwrap();
    let rendered = Runner::boot(
        baked,
        anon,
        Kernel::with_monospace(),
        Default::default(),
        "/login",
    )
    .expect("render with known site origin must evaluate sync else authCallback() cleanly");
    assert_eq!(
        rendered.resource("data"),
        Some(&Value::str("https://site.test/.exact/auth/callback")),
        "expected rendered placeholder to contain site auth callback"
    );
}

/// A device-fact read by list member `"a"` must not mark
/// independent sibling member `"b"` as fact-dependent during rendering, while
/// `resources_tainted_for_bake()` still aggregates members onto the list site.
#[test]
fn list_member_fact_read_does_not_taint_independent_sibling_ticket_during_render() {
    let api = LocalServer::start(|_, path| (200, vec![], format!("ok:{path}")));
    let b_url = format!("{}/b", api.origin);
    let src = format!(
        r#"
component App
  resource items = listFactOrGet(x, "{b_url}") for x in ["a", "b"] as shape string
  view
    column
      for item in items key=item
        text item
"#
    );
    let plan = contract::compile(&src).unwrap();
    let exec_grants = format!("net.fetch {}\n", api.origin);
    let executor = exact_render::Executor::start(&exec_grants);

    let mut rendered = boot_ssr(&plan, None);
    assert_eq!(
        rendered.pending().len(),
        1,
        "only member `b` should be pending"
    );
    assert!(
        rendered.resources_tainted_for_bake()[0],
        "bake must still aggregate member `a`'s fact read onto the list resource"
    );
    settle_ssr(&mut rendered, &executor);
    assert_eq!(api.hits(), vec![("GET".to_string(), "/b".to_string())]);
    let cp = rendered.document_checkpoint("/");
    assert_eq!(
        cp.open.len(),
        1,
        "only fact-reading member `a` should be in checkpoint.open: {:?}",
        cp
    );
    assert_eq!(
        cp.answers[cp.open[0]].2,
        vec![Value::str("a"), Value::str(&b_url)]
    );
}

/// Walking `row.owner` across nested
/// regions and `else` arms catches fact conditions at any enclosing depth.
#[test]
fn ssr_defers_child_declared_post_under_nested_else_fact_condition() {
    let api = LocalServer::start(|_, path| (200, vec![], format!("\"{path}\"")));
    let src = format!(
        r#"
source postOrder(tag: string) as shape string
  url "{}/nested-order"
  method "POST"
  body json

component App
  state show = true
  resource flag = factNative() as shape string
  view
    column
      if show
        if flag == "true:1"
          text "native"
        else
          OrderChild()

component OrderChild
  resource order = postOrder("nested") as shape string
  view
    text order
"#,
        api.origin
    );
    let plan = contract::compile(&src).unwrap();
    let exec_grants = format!("net.fetch {}\n", api.origin);
    let executor = exact_render::Executor::start(&exec_grants);
    let mut rendered = boot_ssr(&plan, None);
    let pending = rendered.pending();
    assert_eq!(pending.len(), 1);
    assert_eq!(
        post_policy(&rendered, pending[0].1),
        RenderHttpPolicy::Defer,
        "child inside nested `if`/`else` over fact reader must defer"
    );
    settle_ssr(&mut rendered, &executor);
    assert!(
        api.hits().is_empty(),
        "nested `if`/`else` child declared POST must defer unsent during SSR"
    );
}

/// Defense in depth (`runner/src/runner/reply.rs:429`): if a host ever fulfills
/// an admitted POST whose continuation returns `DeferredAtBake` (`exactProcess()`
/// during render), the runner refuses to silently re-pend the resource for replay.
#[test]
fn admitted_post_returning_deferred_at_bake_does_not_repend_resource() {
    let src = r#"
component App
  resource order = postThenProcess("https://fixture.exact.test/order") as shape string
  view
    text order
"#;
    let plan = contract::compile(src).unwrap();
    let mut render_mod = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    render_mod.set_budget_ms(f64::INFINITY);
    render_mod.render_web(None);
    render_mod.bind(&plan);
    let mut r = Runner::boot(
        plan,
        render_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let reqs = r.take_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].request.method, "POST");
    let _ = r.fulfill(
        reqs[0].ticket,
        Outcome::Response(exact_runner::Response {
            status: 201,
            headers: vec![],
            body: b"created".to_vec(),
        }),
    );
    assert!(
        r.failed_resources().iter().any(|(n, _)| *n == "order"),
        "admitted POST returning DeferredAtBake must fail the resource instead of silently deferring: failed={:?}, pending={:?}",
        r.failed_resources(),
        r.pending()
    );
    assert!(
        !r.document_checkpoint("/")
            .pending
            .iter()
            .any(|n| n == "order"),
        "admitted POST must not enter checkpoint.pending for replay: {:?}",
        r.document_checkpoint("/")
    );
}

/// When one answer starts a GET and an imperative
/// POST with a known device fact (same turn or across turns), rendering must defer the whole answer
/// before dispatching siblings so the GET cannot finish the answer and drop
/// the POST; hydration then issues the POST once.
#[test]
fn ssr_defers_whole_answer_when_get_and_imperative_post_race() {
    let api = LocalServer::start(|method, path| match (method, path) {
        ("GET", "/fast") => (200, vec![], "fast-get".into()),
        ("GET", "/slow") => (200, vec![], "slow-get".into()),
        ("POST", "/order") => (201, vec![], "post-ok".into()),
        _ => (404, vec![], "missing".into()),
    });
    let get_url = format!("{}/fast", api.origin);
    let post_url = format!("{}/order", api.origin);
    let src = format!(
        r#"
component App
  resource raced = raceGetAndPost("{get_url}", "{post_url}") as shape string
  view
    text raced
"#
    );
    let plan = contract::compile(&src).unwrap();
    let exec_grants = format!("net.fetch {}\n", api.origin);
    let executor = exact_render::Executor::start(&exec_grants);

    let mut rendered = boot_ssr(&plan, None);
    settle_ssr(&mut rendered, &executor);
    assert!(
        api.hits().is_empty(),
        "SSR must defer the whole answer without dispatching sibling GET or POST, got {:?}",
        api.hits()
    );
    let cp = rendered.document_checkpoint("/");
    assert!(
        cp.pending.iter().any(|n| n == "raced") && cp.answers.is_empty(),
        "raced answer must stay pending in checkpoint: {:?}",
        cp
    );

    let mut hydrated = boot_hydrated(plan, &cp, None, false);
    settle_client(&mut hydrated, &executor);
    assert_eq!(
        api.hits()
            .into_iter()
            .filter(|(m, p)| m == "POST" && p == "/order")
            .count(),
        1,
        "hydration must issue the imperative POST once"
    );

    // Cross-turn case: turn 1 launches fast+slow GETs; turn 2 launches an imperative POST
    // while slow GET is still in flight. SSR must cancel/defer slow GET and complete cleanly.
    let gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let gate_bg = gate.clone();
    let slow_api = LocalServer::start(move |_, _| {
        let (lock, cv) = &*gate_bg;
        let mut released = lock.lock().unwrap();
        while !*released {
            released = cv.wait(released).unwrap();
        }
        (200, vec![], "slow".into())
    });
    struct Release(Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>);
    impl Drop for Release {
        fn drop(&mut self) {
            *self.0 .0.lock().unwrap() = true;
            self.0 .1.notify_all();
        }
    }
    let _release = Release(gate);
    let fast_api = LocalServer::start(|method, path| match (method, path) {
        ("GET", "/fast") => (200, vec![], "fast".into()),
        ("POST", "/order") => (201, vec![], "post-ok".into()),
        _ => (404, vec![], "missing".into()),
    });
    let src2 = format!(
        r#"
component App
  resource raced = twoGetsThenPost("{0}/fast", "{1}/slow", "{0}/order") as shape string
  view
    text raced
"#,
        fast_api.origin, slow_api.origin
    );
    let plan2 = contract::compile(&src2).unwrap();
    let exec2 = exact_render::Executor::start(&format!(
        "net.fetch {}\nnet.fetch {}\n",
        fast_api.origin, slow_api.origin
    ));
    let mut rendered2 = boot_ssr(&plan2, None);
    let settled2 = exact_render::settle(
        &mut rendered2,
        &exec2,
        std::time::Instant::now() + std::time::Duration::from_secs(5),
    )
    .unwrap();
    assert_eq!(settled2, exact_render::Settled::Complete);
    assert!(
        !fast_api.hits().iter().any(|(m, _)| m == "POST"),
        "cross-turn POST must not run during SSR: {:?}",
        fast_api.hits()
    );
    let cp2 = rendered2.document_checkpoint("/");
    assert!(
        cp2.pending.iter().any(|n| n == "raced") && cp2.answers.is_empty(),
        "cross-turn raced answer must stay pending so hydration runs POST: {:?}",
        cp2
    );
}

/// A declared POST inside a temporary branch whose
/// enclosing condition reads an unresolved resource (`if flag == ""` while
/// `flag` is an in-flight GET that later reads `native.available`) must wait
/// until `flag` settles, then drop if unmounted, defer if `flag` read a fact or
/// stayed unresolved, or dispatch if `flag` settled cleanly without facts.
#[test]
fn ssr_holds_child_declared_post_under_unresolved_condition_until_settled() {
    let api = LocalServer::start(|method, path| match (method, path) {
        ("GET", "/flag") => (200, vec![], "loaded".into()),
        ("GET", "/empty") => (200, vec![], String::new()),
        ("POST", "/order") => (200, vec![], "\"ordered\"".into()),
        _ => (404, vec![], "missing".into()),
    });
    let exec_grants = format!("net.fetch {}\n", api.origin);
    let executor = exact_render::Executor::start(&exec_grants);

    // Case 1: `if flag == ""` where `flag` reads `native.available` after a GET.
    // The empty placeholder mounts OrderChild temporarily; POST must never fire.
    let src_temp = format!(
        r#"
source postOrder(tag: string) as shape string
  url "{0}/order"
  method "POST"
  body json

component App
  resource flag = getThenFactNative("{0}/flag") as shape string
  view
    column
      text flag
      if flag == ""
        OrderChild()

component OrderChild
  resource order = postOrder("temp") as shape string
  view
    text order
"#,
        api.origin
    );
    let plan_temp = contract::compile(&src_temp).unwrap();
    let mut rendered = boot_ssr(&plan_temp, None);
    assert_eq!(
        settle_ssr(&mut rendered, &executor),
        exact_render::Settled::Complete
    );
    assert_eq!(
        api.hits(),
        vec![("GET".to_string(), "/flag".to_string())],
        "temporary branch under unresolved GET-then-fact must never dispatch POST /order"
    );

    // Case 2: `if flag == ""` where `flag` is a pure GET returning `""`.
    // POST /order waits for GET /empty, then dispatches once `flag` settles cleanly.
    let src_real = format!(
        r#"
source postOrder(tag: string) as shape string
  url "{0}/order"
  method "POST"
  body json

component App
  resource flag = webFetchOmit("{0}/empty") as shape string
  view
    column
      text flag
      if flag == ""
        OrderChild()

component OrderChild
  resource order = postOrder("real") as shape string
  view
    text order
"#,
        api.origin
    );
    let plan_real = contract::compile(&src_real).unwrap();
    let mut rendered2 = boot_ssr(&plan_real, None);
    assert_eq!(
        settle_ssr(&mut rendered2, &executor),
        exact_render::Settled::Complete
    );
    let hits = api.hits();
    assert_eq!(
        hits,
        vec![
            ("GET".to_string(), "/flag".to_string()),
            ("GET".to_string(), "/empty".to_string()),
            ("POST".to_string(), "/order".to_string()),
        ],
        "POST /order must wait for GET /empty and then dispatch once settled"
    );

    // Case 3: `if flag == ""` where `flag` stays refused/unresolved in SSR (credentialed GET).
    // Render must complete cleanly (not Deadline) with zero POSTs.
    let src_refused = format!(
        r#"
source postOrder(tag: string) as shape string
  url "{0}/order"
  method "POST"
  body json

component App
  resource flag = webMe() as shape string
  view
    column
      text flag
      if flag == ""
        OrderChild()

component OrderChild
  resource order = postOrder("refused") as shape string
  view
    text order
"#,
        api.origin
    );
    let plan_refused = contract::compile(&src_refused).unwrap();
    let mut rendered3 = boot_ssr(&plan_refused, None);
    assert_eq!(
        settle_ssr(&mut rendered3, &executor),
        exact_render::Settled::Complete
    );
    assert_eq!(
        api.hits().len(),
        hits.len(),
        "unresolved SSR-refused condition must defer POST without hanging until deadline"
    );
}

/// Synchronous `else` placeholders that defer
/// via `DeferredAtBake` (at bake for `factHost`/`factProcess`, or in SSR for
/// `callbackFallback` without `Site.origin` or `factProcess`) fall back to the
/// type's zero and ask again on the client; a real `Answer::Later` placeholder
/// remains refused.
#[test]
fn ssr_and_bake_defer_synchronous_else_device_facts_to_zero() {
    let api = LocalServer::start(|_, _| (200, vec![], "live".into()));
    let slow_url = format!("{}/slow", api.origin);

    // 1. Bake `else factHost()` and `else factProcess()`: succeed, unbaked with reader=true,
    // cold boot shows zero "", data_ready evaluates synchronously.
    for (source, expected) in [("factHost()", "native:1"), ("factProcess()", "36:1")] {
        let src = format!(
            "component App\n  resource data = fetchFirst() as shape string else {source}\n  view\n    text data\n"
        );
        let unbaked = contract::compile(&src).unwrap();
        let mut bake_mod = Module::inspect(HBC.to_vec()).unwrap();
        bake_mod.set_budget_ms(f64::INFINITY);
        let baked = contract::bake(unbaked, bake_mod)
            .unwrap_or_else(|e| panic!("bake of `else {source}` must succeed, got {e:?}"));
        let else_row = baked
            .resources
            .iter()
            .find(|r| baked.str(r.name) == "data#else")
            .unwrap();
        assert_eq!((else_row.initial.len, else_row.reader), (0, true));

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
        .unwrap();
        assert_eq!(cold.resource("data"), Some(&Value::str("")));
        cold.data().activate().unwrap();
        cold.data_ready().unwrap();
        assert_eq!(
            cold.resource("data"),
            Some(&Value::str(expected)),
            "data_ready must evaluate `else {source}` synchronously"
        );
    }

    // 2. SSR without Site.origin (`else callbackFallback()`) and SSR with any Site (`else factProcess()`).
    for (source, origin, client_expected) in [
        ("callbackFallback()", None, "waiting"),
        ("factProcess()", Some("https://site.test/login"), "36:1"),
    ] {
        let src = format!(
            "component App\n  resource data = webMe() as shape string else {source}\n  view\n    text data\n"
        );
        let unbaked = contract::compile(&src).unwrap();
        let mut bake_mod = Module::inspect(HBC.to_vec()).unwrap();
        bake_mod.set_budget_ms(f64::INFINITY);
        let baked = contract::bake(unbaked, bake_mod).unwrap();

        let mut render_mod = Module::new(HBC.to_vec(), APP, GRANTS);
        render_mod.set_budget_ms(f64::INFINITY);
        let mut anon = exact_render::Anonymous::new(render_mod);
        anon.render_web(Some(
            origin.map_or_else(|| Arc::new(Default::default()), render_ctx),
        ));
        anon.bind(&baked);
        anon.activate().unwrap();
        let mut rendered = Runner::boot(
            baked.clone(),
            anon,
            Kernel::with_monospace(),
            Default::default(),
            "/login",
        )
        .unwrap_or_else(|e| panic!("SSR of `else {source}` must not crash: {e:?}"));
        assert_eq!(rendered.resource("data"), Some(&Value::str("")));
        let exec = exact_render::Executor::start(&format!("net.fetch {}\n", api.origin));
        exact_render::settle(
            &mut rendered,
            &exec,
            std::time::Instant::now() + std::time::Duration::from_secs(5),
        )
        .unwrap();
        let cp = rendered.document_checkpoint("/login");
        assert!(
            cp.answers.is_empty(),
            "deferred else must stay unbaked: {:?}",
            cp
        );

        let mut client_mod = Module::new(HBC.to_vec(), APP, GRANTS);
        client_mod.set_budget_ms(f64::INFINITY);
        client_mod.bind(&baked);
        client_mod.activate().unwrap();
        let hydrated = Runner::boot_checkpoint(
            baked,
            client_mod,
            Kernel::with_monospace(),
            &cp,
            Vec::new(),
            Default::default(),
            Default::default(),
            "/login",
        )
        .unwrap();
        assert_eq!(
            hydrated.resource("data"),
            Some(&Value::str(client_expected)),
            "hydration must ask deferred `else {source}` synchronously"
        );
    }

    // End-to-end exact_render::render without Site.origin (`else callbackFallback()`).
    let src_e2e = "component App\n  resource data = webMe() as shape string else callbackFallback()\n  view\n    text data\n";
    let e2e_unbaked = contract::compile(src_e2e).unwrap();
    let mut e2e_bake = Module::inspect(HBC.to_vec()).unwrap();
    e2e_bake.set_budget_ms(f64::INFINITY);
    let e2e_baked = contract::bake(e2e_unbaked, e2e_bake).unwrap();
    let page = exact_render::render(
        &e2e_baked,
        || {
            let mut m = Module::new(HBC.to_vec(), APP, GRANTS);
            m.set_budget_ms(f64::INFINITY);
            m
        },
        Default::default(),
        "/login",
        &Default::default(),
        std::time::Duration::from_secs(5),
    )
    .expect("exact_render::render without Site.origin must not fail on deferred else callbackFallback()");
    assert_eq!(page.settled, exact_render::Settled::Complete);
    assert!(page.state.answers.is_empty(), "{:?}", page.state);

    // 3. A placeholder that genuinely answers `Answer::Later` stays refused.
    let bad_src = format!(
        "component App\n  resource data = webFetchOmit(\"{slow_url}\") as shape string else webFetchOmit(\"{slow_url}\")\n  view\n    text data\n"
    );
    let bad_plan = contract::compile(&bad_src).unwrap();
    let mut bad_mod = Module::new(HBC.to_vec(), APP, GRANTS);
    bad_mod.set_budget_ms(f64::INFINITY);
    bad_mod.bind(&bad_plan);
    bad_mod.activate().unwrap();
    let err = Runner::boot(
        bad_plan,
        bad_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .err()
    .expect("async else placeholder must remain refused");
    assert!(
        format!("{err:?}").contains("its placeholder answers later; a placeholder answers now"),
        "{err:?}"
    );
}

/// For `postOrder(x == "a" ? flag : x)` over
/// `["a", "b"]` where `flag` reads `native.available`, SSR defers only member
/// `"a"`'s POST while member `"b"` (which never evaluates `flag`) renders
/// independently; `resources_tainted_for_bake()` still aggregates site-wide.
#[test]
fn ssr_defers_only_list_member_whose_evaluated_args_read_fact() {
    let api = LocalServer::start(|_, path| (200, vec![], format!("\"ok:{path}\"")));
    let src = format!(
        r#"
source postOrder(tag: string) as shape string
  url "{0}/order/{{tag}}"
  method "POST"
  body json

component App
  resource flag = factNative() as shape string
  resource orders = postOrder(x == "a" ? flag : x) for x in ["a", "b"] as shape string
  view
    column
      for item in orders key=item
        text item
"#,
        api.origin
    );
    let plan = contract::compile(&src).unwrap();
    let exec = exact_render::Executor::start(&format!("net.fetch {}\n", api.origin));

    let mut rendered = boot_ssr(&plan, None);
    let pending = rendered.pending();
    assert_eq!(pending.len(), 2, "both list members should be pending");
    assert_eq!(
        post_policy(&rendered, pending[0].1),
        RenderHttpPolicy::Defer,
        "member `a` evaluated `flag` and must defer"
    );
    assert_eq!(
        post_policy(&rendered, pending[1].1),
        RenderHttpPolicy::Allow,
        "member `b` only used its literal key and must allow"
    );
    assert!(
        rendered.resources_tainted_for_bake()[1],
        "bake must still aggregate site-wide taint onto `orders`"
    );

    settle_ssr(&mut rendered, &exec);
    assert_eq!(
        api.hits(),
        vec![("POST".to_string(), "/order/b".to_string())],
        "SSR must dispatch only member `b`'s POST and defer member `a`'s"
    );

    let cp = rendered.document_checkpoint("/");
    let mut hydrated = boot_hydrated(plan, &cp, None, true);
    settle_client(&mut hydrated, &exec);
    assert_eq!(
        api.hits(),
        vec![
            ("POST".to_string(), "/order/b".to_string()),
            ("POST".to_string(), "/order/true%3A1".to_string()),
        ],
        "hydration must adopt member `b` and issue member `a`'s POST once with client fact"
    );
}

/// Regressions (Round 10 A #1 & A #2):
/// 1) `for e in stack(nav) key=flag` where `flag` reads a device fact must defer a
///    child's declared POST during SSR so hydration does not miss the checkpoint key
///    and repeat the POST.
/// 2) A route child declaring `ownFlag = factFlagArg("a")` and `posting = postOrder(ownFlag)`
///    beside an in-flight GET must drop the superseded `POST /order/` ticket instead of
///    dispatching it.
#[test]
fn ssr_defers_route_key_fact_and_drops_superseded_child_post() {
    // A #2: route child with `ownFlag` + `posting = postOrder(ownFlag)` beside an in-flight GET.
    let api2 = LocalServer::start(|_, path| (200, vec![], format!("\"ok:{path}\"")));
    let exec2 = exact_render::Executor::start(&format!("net.fetch {}\n", api2.origin));
    let sup_src = format!(
        r#"
routes nav
  home "/" render=request
source postOrder(tag: string) as shape string
  url "{0}/order/{{tag}}"
  method "POST"
  body json
component App
  resource slow = webFetchOmit("{0}/slow") as shape string
  view
    column
      text slow
      for e in stack(nav) key=e.id
        if e.name == "home"
          RouteChild()
component RouteChild
  resource ownFlag = factFlagArg("a") as shape string
  resource posting = postOrder(ownFlag) as shape string
  view
    text posting
"#,
        api2.origin
    );
    let sup_plan = contract::compile(&sup_src).unwrap();
    let mut r2 = boot_ssr(&sup_plan, None);
    settle_ssr(&mut r2, &exec2);
    assert_eq!(
        api2.hits(),
        vec![("GET".to_string(), "/slow".to_string())],
        "superseded `POST /order/` must never be dispatched during SSR"
    );

    let api = LocalServer::start(|_, path| (200, vec![], format!("\"ok:{path}\"")));
    let exec = exact_render::Executor::start(&format!("net.fetch {}\n", api.origin));

    // A #1: enclosing `for e in stack(nav) key=flag` with fact-reading `flag`.
    let key_src = format!(
        r#"
routes nav
  home "/" render=request
source postOrder(tag: string) as shape string
  url "{0}/key-order/{{tag}}"
  method "POST"
  body json
component App
  resource flag = factNative() as shape string
  view
    column
      for e in stack(nav) key=flag
        if e.name == "home"
          OrderChild()
component OrderChild
  resource order = postOrder("child") as shape string
  view
    text order
"#,
        api.origin
    );
    let key_plan = contract::compile(&key_src).unwrap();
    let mut rendered = boot_ssr(&key_plan, None);
    settle_ssr(&mut rendered, &exec);
    assert!(
        api.hits().is_empty(),
        "SSR must defer child POST inside `for e in stack(nav) key=flag`, got {:?}",
        api.hits()
    );
    let cp = rendered.document_checkpoint("/");
    let mut hydrated = boot_hydrated(key_plan, &cp, None, true);
    settle_client(&mut hydrated, &exec);
    assert_eq!(
        api.hits(),
        vec![("POST".to_string(), "/key-order/child".to_string())],
        "hydration must issue child POST once across SSR + hydration"
    );
}

/// An `else` source that reads an unrelated device fact
/// (`native.available`) and then fails with an invalid fetch option (`exactStream: true`)
/// must fail bake rather than degrading to the type's zero.
#[test]
fn bake_refuses_invalid_else_source_after_unrelated_fact_read() {
    let src = "component App\n  resource data = fetchFirst() as shape string else factThenBadFetch()\n  view\n    text data\n";
    let unbaked = contract::compile(src).unwrap();
    let mut bake_mod = Module::inspect(HBC.to_vec()).unwrap();
    bake_mod.set_budget_ms(f64::INFINITY);
    let err = contract::bake(unbaked, bake_mod).expect_err(
        "else source with invalid fetch option after unrelated fact read must fail bake",
    );
    assert!(
        format!("{err:?}").contains("its placeholder answers later; a placeholder answers now"),
        "{err:?}"
    );
}

/// An unused branch of a settled derive (`take = false`,
/// `val = take ? flag : "ok"`, `order(x == "a" ? flag : val)`) must not suppress
/// independent list member `b`'s POST during SSR, while bake keeps static taint.
#[test]
fn ssr_follows_evaluated_derive_inputs_for_list_members() {
    let api = LocalServer::start(|_, path| (200, vec![], format!("\"ok:{path}\"")));
    let src = format!(
        r#"
source postOrder(tag: string) as shape string
  url "{0}/order/{{tag}}"
  method "POST"
  body json
component App
  state take = false
  resource flag = factNative() as shape string
  derive val = take ? flag : "ok"
  resource orders = postOrder(x == "a" ? flag : val) for x in ["a", "b"] as shape string
  view
    column
      for item in orders key=item
        text item
"#,
        api.origin
    );
    let plan = contract::compile(&src).unwrap();
    let exec = exact_render::Executor::start(&format!("net.fetch {}\n", api.origin));
    let mut rendered = boot_ssr(&plan, None);
    assert!(
        rendered.resources_tainted_for_bake()[1],
        "bake must retain static taint across the derive"
    );
    settle_ssr(&mut rendered, &exec);
    assert_eq!(
        api.hits(),
        vec![("POST".to_string(), "/order/ok".to_string())],
        "SSR must dispatch member `b` (`ok`) and defer only member `a`"
    );
}

/// Aborting a deferred answer's sibling GET via a shared
/// `AbortController` must not settle the deferred answer in SSR or drop its imperative POST.
#[test]
fn ssr_abort_does_not_settle_deferred_answer_or_drop_imperative_post() {
    let api = LocalServer::start(|method, path| match (method, path) {
        ("GET", "/slow-get") => (200, vec![], "slow".into()),
        ("GET", "/fast-get") => (200, vec![], "fast".into()),
        ("GET", "/after") => (200, vec![], "after".into()),
        ("POST", "/order") => (200, vec![], "ordered".into()),
        _ => (404, vec![], "missing".into()),
    });
    let src = format!(
        r#"
component App
  resource primary = abortRaceGetAndPost("{0}/slow-get", "{0}/order") as shape string
  resource other = triggerSharedAbort("{0}/fast-get") as shape string
  resource after = webFetchOmit("{0}/after") when other == "fast" as shape string
  view
    column
      text primary
      text other
      text after
"#,
        api.origin
    );
    let plan = contract::compile(&src).unwrap();
    let exec = exact_render::Executor::start(&format!("net.fetch {}\n", api.origin));
    let mut rendered = boot_ssr(&plan, None);
    settle_ssr(&mut rendered, &exec);
    let cp = rendered.document_checkpoint("/");
    assert!(
        !api.hits().iter().any(|(m, _)| m == "POST"),
        "SSR must not dispatch imperative POST, got {:?}",
        api.hits()
    );
    assert!(
        cp.pending.iter().any(|n| n == "primary")
            && !cp.answers.iter().any(|(n, ..)| n == "primary"),
        "aborted sibling GET must not freeze deferred `primary` in checkpoint: {:?}",
        cp
    );

    let mut hydrated = boot_hydrated(plan, &cp, None, false);
    settle_client(&mut hydrated, &exec);
    assert_eq!(
        api.hits()
            .into_iter()
            .filter(|(m, p)| m == "POST" && p == "/order")
            .count(),
        1,
        "hydration must issue primary's imperative POST once"
    );
}

/// A declared POST depending on a pure in-flight GET whose
/// temporary `else` placeholder read a device fact must wait for the GET rather than
/// permanently deferring, and dispatch once the GET settles cleanly.
#[test]
fn ssr_waits_for_pure_get_over_fact_else_placeholder_before_deferring_post() {
    let api = LocalServer::start(|method, path| match (method, path) {
        ("GET", "/empty") => (200, vec![], String::new()),
        ("POST", "/order") => (200, vec![], "\"posted\"".into()),
        _ => (404, vec![], "missing".into()),
    });
    let src = format!(
        r#"
source postOrder(tag: string) as shape string
  url "{0}/order"
  method "POST"
  body json
component App
  resource flag = webFetchOmit("{0}/empty") as shape string else factProcess()
  resource order = postOrder(flag) as shape string
  view
    column
      text flag
      text order
"#,
        api.origin
    );
    let plan = contract::compile(&src).unwrap();
    let exec = exact_render::Executor::start(&format!("net.fetch {}\n", api.origin));
    let mut rendered = boot_ssr(&plan, None);
    settle_ssr(&mut rendered, &exec);
    assert_eq!(
        api.hits(),
        vec![
            ("GET".to_string(), "/empty".to_string()),
            ("POST".to_string(), "/order".to_string()),
        ],
        "POST must wait for GET /empty and dispatch once GET settles cleanly without facts"
    );
    assert_eq!(rendered.resource("order"), Some(&Value::str("posted")));
}

#[test]
fn ssr_tracks_only_the_current_regions_and_reads_of_each_instance() {
    let plan = contract::compile(
        r#"
routes nav
  tab a "/"
  tab b "/b"

source postOrder(tag: string) as shape string
  url "https://fixture.exact.test/order/{tag}"
  method "POST"
  body json

component App
  state public = true
  resource flag = factNative() as shape string
  view
    column
      for tab in nav.tabs key=(public ? tab.name : flag)
        if public ? true : flag == "visible"
          Order(id=tab.name)

component Order
  props
    id: string
  resource input = maybeFact(id) as shape string
  resource order = postOrder(input) as shape string
  view
    text order
"#,
    )
    .unwrap();
    let mut runner = boot_ssr(&plan, None);
    runner.build_every_tab().unwrap();
    let policies: Vec<_> = runner
        .take_requests()
        .iter()
        .filter(|r| runner.holds(r.ticket))
        .map(|r| runner.render_http_policy(r))
        .collect();
    assert_eq!(policies, [RenderHttpPolicy::Defer, RenderHttpPolicy::Allow]);
}

#[test]
fn ssr_checks_the_dependencies_of_values_held_after_a_get() {
    let plan = contract::compile(
        r#"
source getGate() as shape bool
  url "https://fixture.exact.test/gate"
source postOrder(tag: string) as shape string
  url "https://fixture.exact.test/order/{tag}"
  method "POST"
  body json

component App
  resource gate = getGate() as shape bool
  resource fact = factNative() as shape string
  derive pick = gate ? "safe" : fact
  resource held = echo(gate ? "safe" : fact) when not gate as shape string
  resource order = postOrder(held) as shape string
  view
    column
      text order
      Child(pick=pick)

component Child
  props
    pick: string
  state picked = pick
  resource order = postOrder(picked) as shape string
  view
    text order
"#,
    )
    .unwrap();
    let mut runner = boot_ssr(&plan, None);
    let requests = runner.take_requests();
    let gate = requests.iter().find(|r| r.request.method == "GET").unwrap();
    let orders: Vec<_> = requests
        .iter()
        .filter(|r| r.request.method == "POST" && runner.holds(r.ticket))
        .collect();
    assert_eq!(orders.len(), 2);
    for r in &orders {
        assert_eq!(runner.render_http_policy(r), RenderHttpPolicy::Wait);
    }
    runner
        .fulfill(
            gate.ticket,
            Outcome::Response(exact_runner::Response {
                status: 200,
                headers: Vec::new(),
                body: b"true".to_vec(),
            }),
        )
        .unwrap();
    let policies: Vec<_> = orders
        .iter()
        .map(|r| runner.render_http_policy(r))
        .collect();
    assert_eq!(policies, [RenderHttpPolicy::Defer, RenderHttpPolicy::Defer]);
}

#[test]
fn ssr_checks_fact_observations_from_the_latest_answer() {
    let plan = contract::compile(
        r#"
source getGate() as shape bool
  url "https://fixture.exact.test/gate"
source postOrder(tag: string) as shape string
  url "https://fixture.exact.test/order/{tag}"
  method "POST"
  body json

component App
  resource gate = getGate() as shape bool
  resource flag = maybeFact(gate ? "b" : "a") as shape string
  resource order = postOrder(flag) as shape string
  view
    text order
"#,
    )
    .unwrap();
    let mut runner = boot_ssr(&plan, None);
    let first = runner.take_requests();
    let gate = first.iter().find(|r| r.request.method == "GET").unwrap();
    let order = first.iter().find(|r| r.request.method == "POST").unwrap();
    assert_eq!(runner.render_http_policy(order), RenderHttpPolicy::Wait);
    runner
        .fulfill(
            gate.ticket,
            Outcome::Response(exact_runner::Response {
                status: 200,
                headers: vec![],
                body: b"true".to_vec(),
            }),
        )
        .unwrap();
    assert!(!runner.holds(order.ticket));
    let next = runner.take_requests();
    let clean = next
        .iter()
        .find(|r| r.request.method == "POST" && runner.holds(r.ticket))
        .unwrap();
    assert_eq!(runner.render_http_policy(clean), RenderHttpPolicy::Allow);
    let cp = runner.document_checkpoint("/");
    let flag = cp
        .answers
        .iter()
        .position(|(name, ..)| name == "flag")
        .unwrap();
    assert!(!cp.open.contains(&flag));
}

#[test]
fn ssr_keeps_fact_provenance_of_a_child_initializer_after_its_source_changes() {
    let source = r#"
source getGate() as shape bool
  url "https://fixture.exact.test/gate"
source postOrder(tag: string) as shape string
  url "https://fixture.exact.test/order/{tag}"
  method "POST"
  body json

component App
  resource gate = getGate() as shape bool
  resource flag = maybeFact(gate ? "safe" : "a") as shape string
  view
    Child(flag=flag)

component Child
  props
    flag: string
  state remembered = flag
  resource order = postOrder(remembered) as shape string
  view
    text order
"#;
    let conditional = source
        .replace("  resource gate", "  state shown = true\n  resource gate")
        .replace(
            "    Child(flag=flag)",
            "    column\n      if shown\n        Child(flag=flag)",
        );
    for (source, regions) in [(source, 0), (conditional.as_str(), 1)] {
        let plan = contract::compile(source).unwrap();
        assert_eq!(plan.regions.len(), regions);
        let mut runner = boot_ssr(&plan, None);
        let requests = runner.take_requests();
        let gate = requests.iter().find(|r| r.request.method == "GET").unwrap();
        let order = requests
            .iter()
            .find(|r| r.request.method == "POST")
            .unwrap();
        assert!(order.request.url.ends_with("/false"));
        assert_eq!(runner.render_http_policy(order), RenderHttpPolicy::Wait);
        runner
            .fulfill(
                gate.ticket,
                Outcome::Response(exact_runner::Response {
                    status: 200,
                    headers: Vec::new(),
                    body: b"true".to_vec(),
                }),
            )
            .unwrap();
        assert_eq!(runner.resource("flag"), Some(&Value::str("safe")));
        assert!(runner.holds(order.ticket));
        assert_eq!(runner.render_http_policy(order), RenderHttpPolicy::Defer);
    }
}

#[test]
fn cold_worker_boot_can_evaluate_an_unbaked_placeholder() {
    use super::device_facts::{drive_turns, run_work};
    use exact_runner::{Answer, DataError, HostWork, Placement, Request, Store};
    struct Sources;
    impl HostWork for Sources {}
    impl DataSource for Sources {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(
            &mut self,
            store: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            Ok(match source {
                "fallback" => {
                    store.observe_fact();
                    Answer::Now(Value::str("live fallback"))
                }
                "asyncFallback" | "slow" => Answer::Later(exact_runner::Request::get(
                    "https://fixture.exact.test/slow",
                )),
                "sleep" => Answer::Later(Request::continuation::<Self>(1).due(100_000)),
                _ => return Err(DataError::UnknownSource(source.into())),
            })
        }
    }
    let plan = |fallback| {
        contract::compile(&format!(
        "component App\n  resource shown = slow() as shape string else {fallback}()\n  view\n    text shown\n"
    )).unwrap()
    };
    let baked = contract::bake(plan("fallback"), Sources).unwrap();
    assert!(baked.resources.iter().all(|r| r.initial.len == 0));
    let boot = |plan| {
        let mut source = exact_data::Placed::new(Sources, Placement::Worker);
        source.activate().unwrap();
        Runner::boot(
            plan,
            source,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
    };
    let mut worker =
        boot(baked).expect("a worker handoff can show zero until the synchronous placeholder runs");
    assert_eq!(worker.resource("shown"), Some(&Value::str("")));
    drive_turns(&mut worker);
    assert_eq!(worker.resource("shown"), Some(&Value::str("live fallback")));

    for placeholder in ["asyncFallback", "sleep"] {
        let mut invalid = boot(plan(placeholder)).unwrap();
        let turn = invalid
            .take_requests()
            .into_iter()
            .find(|r| r.target.contains("#else"))
            .unwrap();
        let work = crate::runnable(invalid.dispatch_work(turn.request.continuation.unwrap()));
        let exact_runner::Dispatch::Run(work) = work else {
            panic!("expected worker handoff")
        };
        invalid.fulfill(turn.ticket, run_work(work)).unwrap();
        assert!(
            invalid
                .journal()
                .any(|line| line.contains("its placeholder answers later")),
            "{placeholder}"
        );
        assert!(invalid.take_requests().is_empty());
    }
}
