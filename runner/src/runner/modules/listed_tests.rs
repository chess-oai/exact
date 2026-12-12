use super::super::provenance::{CallOrigin, Cause};
use super::super::Target;
use crate::{
    Answer, DataError, DataSource, Dispatch, Event, Outcome, Reply, Request, Runner, Store, Work,
};
use exact_kernel::Kernel;
use exact_plan::{builder::PlanBuilder, TypeKind, Value};
use serde_json::{json, Value as Json};
use std::sync::{Arc, Mutex};

struct App;

impl DataSource for App {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::str("ok"))
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Ok(Answer::Now(Value::str("ok")))
    }
    fn grants(&self) -> &str {
        "clipboard.read\ndevice.camera\n"
    }
}

fn outcome(dispatch: Dispatch) -> Json {
    let settled = match dispatch {
        Dispatch::Run(Work::Now(work)) => work(),
        Dispatch::Run(Work::Later(work)) => {
            let slot = Arc::new(Mutex::new(None));
            let out = slot.clone();
            work(Reply::new(move |o| *out.lock().unwrap() = Some(o)));
            let answer = slot.lock().unwrap().take().expect("settled");
            answer
        }
        _ => panic!("expected module dispatch"),
    };
    let Outcome::Response(resp) = settled else {
        panic!("expected response: {settled:?}");
    };
    serde_json::from_slice(&resp.body).unwrap()
}

fn under<T>(r: &mut Runner<App>, kind: &str, f: impl FnOnce(&mut Runner<App>) -> T) -> T {
    match kind {
        "window" => r.as_person(|r| {
            r.note_input(&Event::Press);
            f(r)
        }),
        "device" => r.as_cause(Cause::raised(CallOrigin::Device), f),
        "app" => r.as_person(f),
        "tool" => r.as_cause(Cause::raised(CallOrigin::Tool), f),
        "wake" => r.as_cause(Cause::wake(1), f),
        "action" => r.as_cause(Cause::background_action(1), f),
        "app+tool" => {
            let c = r.join_causes(Cause::person(), Cause::raised(CallOrigin::Tool));
            r.as_cause(c, f)
        }
        "app+device" => {
            let c = r.join_causes(Cause::person(), Cause::raised(CallOrigin::Device));
            r.as_cause(c, f)
        }
        "none" => f(r),
        other => panic!("unknown input kind: {other}"),
    }
}

/// Snapshot of unlisted rows (`none`, `"app"`, `"person"`, scalar `"input"`)
/// across entry × cause × hidden page. Written and verified on `origin/main`
/// before any product change, then kept unedited.
#[test]
fn unlisted_origins_snapshot() {
    let src = "component App\n  resource r = get() as shape string\n  mutation m as shape string\n  action run\n    send m = save()\n  view\n    text r\n";
    let base = contract::compile(src).unwrap();
    let src_id = |name: &str| {
        exact_plan::SourcesId(
            base.sources
                .iter()
                .position(|s| base.str(s.name) == name)
                .unwrap() as u32,
        )
    };
    let tag = |res: Result<Answer, DataError>, key: &str| match res {
        Ok(Answer::Later(_)) => "F",
        Err(DataError::Failed(_, msg, code)) => {
            let detail = msg
                .strip_prefix(&format!("{key}: {code}: "))
                .unwrap_or(&msg);
            match (code.as_str(), detail) {
                ("NotAllowedError", "person-required") => "NA",
                ("PERMISSION_DENIED", "person-required") => "PD",
                _ => panic!("unexpected refusal for {key}: {code}:{msg}"),
            }
        }
        other => panic!("unexpected answer for {key}: {other:?}"),
    };
    let origins = [
        ("none", json!({})),
        ("app", json!({"origin": "app"})),
        ("person", json!({"origin": "person"})),
        ("input", json!({"origin": "input"})),
    ];
    let causes = [
        "app",
        "window",
        "tool",
        "device",
        "wake",
        "action",
        "app+tool",
        "app+device",
    ];
    let mut rows = Vec::new();
    for (label, sub) in origins {
        let mut b = PlanBuilder::from_plan(base.clone());
        let ty = b.primitive(TypeKind::String);
        for (name, send) in [("get", false), ("save", true)] {
            b.module(
                src_id(name),
                ("ext", "@fixture/ext"),
                name,
                send,
                false,
                "never",
                "",
                &sub.to_string(),
            );
        }
        let mut r = Runner::boot(
            b.finish().unwrap(),
            App,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        r.native_slot().host(Some(Arc::new(|_, reply: Reply| {
            reply.send(super::response(&json!("provider")));
        })));
        r.bind_extensions(&["ext"], &[]);
        for hidden in [false, true] {
            r.page.hidden = hidden;
            let mut cells = Vec::new();
            for cause_name in causes {
                let res = under(&mut r, cause_name, |r| {
                    tag(
                        r.module_target(Target::Resource(0), "get", &[], ty),
                        "ext.get",
                    )
                });
                let send = under(&mut r, cause_name, |r| {
                    tag(
                        r.module_target(Target::Mutation(0), "save", &[], ty),
                        "ext.save",
                    )
                });
                let req = Request::native(
                    json!({"extension": "ext", "send": "save", "args": {}})
                        .to_string()
                        .into_bytes(),
                );
                let data_v = under(&mut r, cause_name, |r| outcome(r.native_work(&req)));
                let data = if data_v == json!("provider") {
                    "F"
                } else {
                    match (
                        data_v["error"].as_str().unwrap_or(""),
                        data_v["message"].as_str().unwrap_or(""),
                    ) {
                        ("NotAllowedError", "person-required") => "NA",
                        ("PERMISSION_DENIED", "person-required") => "PD",
                        (c, m) => panic!("unexpected data refusal: {c}:{m}"),
                    }
                };
                cells.push(format!("{res}/{send}/{data}"));
            }
            rows.push(format!("{label}/{hidden}: {}", cells.join(" ")));
        }
    }
    let expected = [
        "none/false: F/F/F F/F/F F/F/F F/F/F F/F/F F/F/F F/F/F F/F/F",
        "none/true: F/F/F F/F/F F/F/F F/F/F F/F/F F/F/F F/F/F F/F/F",
        "app/false: F/F/F F/F/F NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA",
        "app/true: F/F/F F/F/F NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA",
        "person/false: F/F/F F/F/F PD/PD/PD PD/PD/PD PD/PD/PD PD/PD/PD PD/PD/PD PD/PD/PD",
        "person/true: F/F/F F/F/F PD/PD/PD PD/PD/PD PD/PD/PD PD/PD/PD PD/PD/PD PD/PD/PD",
        "input/false: NA/NA/NA NA/F/NA NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA",
        "input/true: NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA NA/NA/NA",
    ]
    .join("\n");
    assert_eq!(rows.join("\n"), expected);
}

use exact_plan::{ActionsId, Plan, SourcesId, TypesId};

type Out = (String, String);
type Row = (TypesId, u8, u8, u8, bool, Cause);

fn src_id(p: &Plan, name: &str) -> SourcesId {
    let i = p.sources.iter().position(|s| p.str(s.name) == name);
    SourcesId(i.unwrap() as u32)
}

fn add_row(b: &mut PlanBuilder, id: SourcesId, n: &str, send: bool, live: bool, s: &str) {
    let ext = ("listed", "@fixture/listed");
    b.module(id, ext, n, send, live, "never", "", s);
}

fn attach(r: &Runner<App>, calls: &Arc<Mutex<usize>>) {
    let seen = calls.clone();
    r.native_slot().host(Some(Arc::new(move |b, reply: Reply| {
        let v: Json = serde_json::from_slice(&b).unwrap();
        let hit = v["send"].is_string() || v["source"].is_string();
        *seen.lock().unwrap() += usize::from(hit);
        reply.send(super::response(&json!("provider")));
    })));
}

fn boot_listed(plan: Plan) -> (Runner<App>, Arc<Mutex<usize>>) {
    let k = Kernel::with_monospace();
    let r = Runner::boot(plan, App, k, Default::default(), "/").unwrap();
    let calls = Arc::default();
    attach(&r, &calls);
    (r, calls)
}

fn pump(r: &mut Runner<App>) {
    for out in r.take_requests() {
        let body = outcome(r.native_work(&out.request));
        let _ = r.fulfill(out.ticket, super::response(&body));
    }
}

/// The slice's case plus the named rows from `input_cases.json`.
#[test]
fn the_slices_case_and_named_rows() {
    let src = "component App\n  mutation out as shape string\n  action fire\n    send out = get()\n  task t mount\n    after(100, fire)\n  view\n    button press=fire\n      text \"go\"\n";
    let base = contract::compile(src).unwrap();
    let gid = src_id(&base, "get");
    let mut b = PlanBuilder::from_plan(base.clone());
    let sub = r#"{"origin":{"input":["window"]},"from":"get"}"#;
    add_row(&mut b, gid, "get", true, false, sub);
    let bell = ("bell", "@fixture/bell");
    b.module_event(bell, "chime", ActionsId(0), "emit", 4, 0);
    let (mut r, calls) = boot_listed(b.finish().unwrap());
    r.bind_extensions(&["listed"], &[]);
    let btn = r.kernel().roots()[0];
    let check = |r: &mut Runner<App>, label: &str| {
        pump(r);
        assert_eq!(*calls.lock().unwrap(), 0, "{label}");
        assert!(r.journal.iter().any(|l| l.contains("person-required")));
        r.journal.clear();
    };
    let tc = Cause::call(false, 1);
    let join = under(&mut r, "window", |r| r.join_causes(r.cause(), tc));
    let tool = Cause::raised(CallOrigin::Tool);
    for c in [Cause::boot(), tool, Cause::wake(1), join] {
        r.as_cause(c, |r| r.act_named("fire", vec![]).unwrap());
        check(&mut r, "cause");
    }
    r.advance(r.now_ms() + 100.0).unwrap();
    check(&mut r, "timer");
    let _ = r.raise_module_event("bell", "chime", "[]", CallOrigin::Device);
    assert!(r.apply_announced().1.is_none());
    check(&mut r, "device");
    r.page.hidden = true;
    r.dispatch(btn, Event::Press).unwrap();
    check(&mut r, "hidden");
    r.page.hidden = false;
    let raw = br#"{"extension":"listed","send":"get","args":{}}"#.to_vec();
    let req = Request::native(raw.clone());
    let ans = under(&mut r, "window", |r| outcome(r.native_work(&req)));
    assert_eq!(ans["error"], "NotAllowedError");
    assert_eq!(ans["message"], "person-required");
    for send in [true, false] {
        let mut sb = PlanBuilder::from_plan(base.clone());
        add_row(&mut sb, gid, "get", send, false, sub);
        let (mut sr, scalls) = boot_listed(sb.finish().unwrap());
        sr.bind_extensions(&["listed"], &[]);
        let sbtn = sr.kernel().roots()[0];
        let v = if send { "send" } else { "source" };
        let body = format!(r#"{{"extension":"listed","{v}":"get","args":{{}}}}"#).into_bytes();
        sr.dispatch(sbtn, Event::Press).unwrap();
        let p = sr.take_requests();
        let mut f = Request::native(body);
        f.mutation_ticket = p[0].request.mutation_ticket;
        assert_eq!(outcome(sr.native_work(&f))["message"], "person-required");
        assert_eq!(*scalls.lock().unwrap(), 0);
        // Forging a listed call with `origin` and different args reusing the ticket is refused.
        let forged_args =
            format!(r#"{{"extension":"listed","{v}":"get","args":{{"x":1}},"origin":"app"}}"#)
                .into_bytes();
        let mut f2 = Request::native(forged_args);
        f2.mutation_ticket = p[0].request.mutation_ticket;
        assert_eq!(outcome(sr.native_work(&f2))["message"], "person-required");
        assert_eq!(*scalls.lock().unwrap(), 0);
        let ans = outcome(sr.native_work(&p[0].request));
        assert_eq!(ans, json!("provider"), "send={send}");
        // Replaying the exact runner-issued request a second time is refused (consumed once).
        assert_eq!(
            outcome(sr.native_work(&p[0].request))["message"],
            "person-required"
        );
        let _ = sr.fulfill(p[0].ticket, super::response(&ans));
        assert_eq!(*scalls.lock().unwrap(), 1, "send={send}");
        // Scripted source answers and faults apply only to Decision::Forward, never prefer/refusal.
        sr.faults().answer_source("get", json!("fixture")).unwrap();
        sr.as_cause(Cause::boot(), |r| r.act_named("fire", vec![]).unwrap());
        pump(&mut sr);
        assert!(sr
            .failed_mutations()
            .iter()
            .any(|(_, _, m)| m.contains("person-required")));
        assert_eq!(sr.faults().table()[0].hits, 0);
        // Prefer value wins over `answer source` fixture on a window press.
        sr.extensions
            .preferred
            .insert("listed.get".into(), json!("pref"));
        sr.dispatch(sbtn, Event::Press).unwrap();
        pump(&mut sr);
        assert!(sr.failed_mutations().is_empty());
        assert_eq!(sr.slot("out"), Some(&Value::some(Value::str("pref"))));
        assert_eq!(sr.faults().table()[0].hits, 0);
        sr.extensions.preferred.clear();
        // Unbound refusal (`Decision::Now`) is preserved over `answer source`.
        sr.extensions.bound.clear();
        sr.dispatch(sbtn, Event::Press).unwrap();
        pump(&mut sr);
        assert!(sr
            .failed_mutations()
            .iter()
            .any(|(_, _, m)| m.contains("no implementation bound")));
        assert_eq!(sr.faults().table()[0].hits, 0);
        sr.bind_extensions(&["listed"], &[]);
        sr.dispatch(sbtn, Event::Press).unwrap();
        pump(&mut sr);
        assert!(sr.failed_mutations().is_empty());
        assert_eq!(sr.slot("out"), Some(&Value::some(Value::str("fixture"))));
        assert_eq!(*scalls.lock().unwrap(), 1);
        assert_eq!(sr.faults().table()[0].hits, 1);
        sr.faults()
            .arm_source("get", Some("down"), Some(1))
            .unwrap();
        sr.as_cause(Cause::boot(), |r| r.act_named("fire", vec![]).unwrap());
        assert!(sr
            .failed_mutations()
            .iter()
            .any(|(_, _, m)| m.contains("person-required")));
        assert_eq!(sr.faults().table()[0].hits, 0);
        sr.dispatch(sbtn, Event::Press).unwrap();
        assert!(sr.failed_mutations().iter().any(|(_, _, m)| *m == "down"));
        assert_eq!(sr.faults().table()[0].hits, 1);
    }
    for key in ["nameGrants", "grants"] {
        let mut gb = PlanBuilder::from_plan(base.clone());
        let ty = gb.primitive(TypeKind::String);
        let gs = format!(r#"{{"origin":{{"input":["window"]}},"{key}":["clipboard.read"]}}"#);
        add_row(&mut gb, gid, "get", true, false, &gs);
        let (mut gr, _) = boot_listed(gb.finish().unwrap());
        gr.bind_extensions(&["listed"], &[]);
        let wc = under(&mut gr, "window", |r| r.cause());
        let deny = eval_cell(&mut gr, (ty, &[], 1), wc, "").0;
        let ok = eval_cell(&mut gr, (ty, &[], 1), wc, "clipboard.read").0;
        assert_eq!((deny.as_str(), ok.as_str()), ("NotAllowedError", "fwd"));
    }
}

/// Data-source reports, tool handlers and `timer_before_reply` cannot reuse a pending listed
/// mutation's ticket, and `source_answer` hooks run only after admission forwards.
#[test]
fn report_ticket_and_source_answer_cannot_bypass_listed_admission() {
    struct HookApp {
        reports: Vec<crate::Report>,
        tool_req: Option<Request>,
        ping_req: Option<Request>,
        timer_req: Option<Request>,
        hook_calls: Arc<Mutex<usize>>,
    }
    impl DataSource for HookApp {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::str("ok"))
        }
        fn answer(&mut self, _: &mut Store, name: &str, _: &[Value]) -> Result<Answer, DataError> {
            if name == "tool:forge" {
                if let Some(req) = self.tool_req.take() {
                    return Ok(Answer::Later(req));
                }
            }
            if name == "ping" {
                if let Some(req) = self.ping_req.take() {
                    return Ok(Answer::Later(req));
                }
            }
            Ok(Answer::Now(Value::str("ok")))
        }
        fn take_reports(&mut self) -> Vec<crate::Report> {
            std::mem::take(&mut self.reports)
        }
        fn timer_before_reply(
            &mut self,
            _: &Store,
            _: crate::InFlight<'_>,
            _: Option<u64>,
        ) -> Option<(u64, Request)> {
            self.timer_req.take().map(|req| (99, req))
        }
    }
    fn hook(
        data: &mut HookApp,
        source: &str,
        _: &[Value],
        _: exact_plan::TypesId,
    ) -> Option<Result<Value, DataError>> {
        (source == "get").then(|| {
            *data.hook_calls.lock().unwrap() += 1;
            Ok(Value::str("hook"))
        })
    }
    let src = "component App\n  resource r = get() as shape string\n  mutation out as shape string\n  mutation p as shape string\n  action fire\n    send out = get()\n  action ping\n    send p = ping()\n  view\n    button press=fire\n      text r\n";
    let base = contract::compile(src).unwrap();
    let gid = src_id(&base, "get");
    let sub = r#"{"origin":{"input":["window"]},"from":"get"}"#;
    for send in [false, true] {
        let mut b = PlanBuilder::from_plan(base.clone());
        add_row(&mut b, gid, "get", send, false, sub);
        let plan = b.finish().unwrap();
        let hook_calls: Arc<Mutex<usize>> = Default::default();
        let provider_calls: Arc<Mutex<usize>> = Default::default();
        let mut r = Runner::boot_with_delivery_linked(
            crate::RunnerLinks::ALL,
            crate::ModuleLinks {
                source_answer: Some(hook),
                ..crate::ModuleLinks::ALL
            },
            plan.clone(),
            HookApp {
                reports: Vec::new(),
                tool_req: None,
                ping_req: None,
                timer_req: None,
                hook_calls: hook_calls.clone(),
            },
            Kernel::with_monospace(),
            None,
            Default::default(),
            Default::default(),
            Default::default(),
            "/",
        )
        .unwrap();
        let seen = provider_calls.clone();
        r.native_slot().host(Some(Arc::new(move |b, reply: Reply| {
            let v: Json = serde_json::from_slice(&b).unwrap();
            *seen.lock().unwrap() += usize::from(v["send"].is_string() || v["source"].is_string());
            reply.send(super::response(&json!("provider")));
        })));
        // Boot resource read of listed source must NOT hit source_answer hook.
        assert_eq!(*hook_calls.lock().unwrap(), 0, "boot resource hit hook");
        assert!(r.journal.iter().any(|l| l.contains("person-required")));
        // Boot send of listed row must NOT hit source_answer hook.
        r.as_cause(Cause::boot(), |r| r.act_named("fire", vec![]).unwrap());
        assert_eq!(*hook_calls.lock().unwrap(), 0, "boot send hit hook");
        // Unbound window press refuses `no implementation bound` without hitting hook.
        let btn = r.kernel().roots()[0];
        r.dispatch(btn, Event::Press).unwrap();
        assert_eq!(*hook_calls.lock().unwrap(), 0, "unbound press hit hook");
        // Bound window press with prefer preserves prefer without hitting hook.
        r.bind_extensions(&["listed"], &[]);
        r.extensions
            .preferred
            .insert("listed.get".into(), json!("pref"));
        r.dispatch(btn, Event::Press).unwrap();
        assert_eq!(r.slot("out"), Some(&Value::some(Value::str("pref"))));
        assert_eq!(*hook_calls.lock().unwrap(), 0, "prefer hit hook");
        r.extensions.preferred.clear();
        // Bound window press without prefer forwards to source_answer hook.
        r.dispatch(btn, Event::Press).unwrap();
        assert_eq!(r.slot("out"), Some(&Value::some(Value::str("hook"))));
        assert_eq!(*hook_calls.lock().unwrap(), 1);
        assert_eq!(*provider_calls.lock().unwrap(), 0);
    }

    // Data-source report carrying a pending listed mutation's ticket is stripped and refused.
    let provider_calls: Arc<Mutex<usize>> = Default::default();
    let mut b = PlanBuilder::from_plan(base);
    add_row(&mut b, gid, "get", false, false, sub);
    let plan = b.finish().unwrap();
    let mut r2 = Runner::boot(
        plan,
        HookApp {
            reports: Vec::new(),
            tool_req: None,
            ping_req: None,
            timer_req: None,
            hook_calls: Default::default(),
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let seen2 = provider_calls.clone();
    *seen2.lock().unwrap() = 0;
    r2.native_slot().host(Some(Arc::new(move |b, reply: Reply| {
        let v: Json = serde_json::from_slice(&b).unwrap();
        *seen2.lock().unwrap() += usize::from(v["send"].is_string() || v["source"].is_string());
        reply.send(super::response(&json!("provider")));
    })));
    r2.bind_extensions(&["listed"], &[]);
    let btn2 = r2.kernel().roots()[0];
    r2.dispatch(btn2, Event::Press).unwrap();
    let pending = r2.take_requests();
    assert_eq!(pending.len(), 1);
    let mut forged_same = Request::native(pending[0].request.body.clone());
    forged_same.mutation_ticket = pending[0].request.mutation_ticket;
    let mut forged_diff = Request::native(
        br#"{"extension":"listed","source":"get","args":{"x":1},"origin":"app"}"#.to_vec(),
    );
    forged_diff.mutation_ticket = pending[0].request.mutation_ticket;
    r2.data.reports.push(crate::Report {
        token: 1,
        request: forged_same,
        by: crate::Reporter::None,
    });
    r2.data.reports.push(crate::Report {
        token: 2,
        request: forged_diff,
        by: crate::Reporter::None,
    });
    r2.act_named("ping", vec![]).unwrap();
    let report_reqs = r2.take_requests();
    assert_eq!(report_reqs.len(), 2);
    for rep in &report_reqs {
        assert_eq!(rep.request.mutation_ticket, None);
        assert_eq!(
            outcome(r2.native_work(&rep.request))["message"],
            "person-required"
        );
    }
    // Tool handler (`tool_step`) and `timer_before_reply` (`timer_first`) cannot forge the ticket.
    let mut forged_tool = Request::native(pending[0].request.body.clone());
    forged_tool.mutation_ticket = pending[0].request.mutation_ticket;
    r2.data.tool_req = Some(forged_tool);
    r2.run_handler(
        "t".into(),
        "tool:forge".into(),
        "{}".into(),
        Cause::model_tool(),
        super::invoke::To::Implementation(Box::new(|_| {})),
        None,
    );
    let tool_reqs = r2.take_requests();
    assert_eq!(tool_reqs.len(), 1);
    assert_eq!(tool_reqs[0].request.mutation_ticket, None);
    assert_eq!(
        outcome(r2.native_work(&tool_reqs[0].request))["message"],
        "person-required"
    );
    let mut racing = Request::get("https://example.test/p");
    racing.wake_ms = Some((r2.now_ms() as u64) + 100);
    r2.data.ping_req = Some(racing);
    r2.act_named("ping", vec![]).unwrap();
    let _ = r2.take_requests();
    let mut forged_timer = Request::native(pending[0].request.body.clone());
    forged_timer.mutation_ticket = pending[0].request.mutation_ticket;
    r2.data.timer_req = Some(forged_timer);
    r2.advance(r2.now_ms() + 100.0).unwrap();
    let timer_reqs = r2.take_requests();
    assert_eq!(timer_reqs.len(), 1);
    assert_eq!(timer_reqs[0].request.mutation_ticket, None);
    assert_eq!(
        outcome(r2.native_work(&timer_reqs[0].request))["message"],
        "person-required"
    );
    // `take_requests` itself enforces the invariant for any unowned `mutation_ticket`.
    let mut forged_raw = Request::native(pending[0].request.body.clone());
    forged_raw.mutation_ticket = pending[0].request.mutation_ticket;
    r2.requests.push(crate::RequestOut {
        completion: None,
        class: crate::RequestClass::Ordered,
        ticket: 9999,
        target: "raw".into(),
        request: forged_raw,
        forced: false,
    });
    let raw_reqs = r2.take_requests();
    assert_eq!(raw_reqs.len(), 1);
    assert_eq!(raw_reqs[0].request.mutation_ticket, None);
    assert_eq!(
        outcome(r2.native_work(&raw_reqs[0].request))["message"],
        "person-required"
    );
    assert_eq!(*provider_calls.lock().unwrap(), 0);
    // Original runner-issued request still succeeds once, then replay is refused.
    assert_eq!(
        outcome(r2.native_work(&pending[0].request)),
        json!("provider")
    );
    assert_eq!(
        outcome(r2.native_work(&pending[0].request))["message"],
        "person-required"
    );
    assert_eq!(*provider_calls.lock().unwrap(), 1);
    // Superseding a pending listed mutation revokes its issued cause before dispatch.
    r2.dispatch(btn2, Event::Press).unwrap();
    let old = r2.take_requests();
    assert_eq!(old.len(), 1);
    r2.as_cause(Cause::boot(), |r| r.act_named("fire", vec![]).unwrap());
    assert_eq!(
        outcome(r2.native_work(&old[0].request))["message"],
        "person-required"
    );
    assert_eq!(*provider_calls.lock().unwrap(), 1);
}

fn oracle(c: (u8, u8, u8, bool, bool, bool, bool, bool, u8)) -> (&'static str, &'static str) {
    let (e, b, k, w, h, g, s, bd, p) = c;
    let ok = matches!(k, 0 | 2 | 4 | 6);
    let ev = e != 2 && k != 3 && w && e != 0 && b & 1 != 0 && ok && !h;
    match (g, s, ev, p, bd) {
        (false, ..) => ("NotAllowedError", ""),
        (_, false, ..) => ("NotSupportedError", ""),
        (_, _, false, ..) => ("NotAllowedError", "person-required"),
        (_, _, _, 1, _) => ("val", "pref"),
        (_, _, _, 2, _) => ("AbortError", ""),
        (_, _, _, _, true) => ("fwd", ""),
        _ => (
            "NotSupportedError",
            "@fixture/listed: no implementation bound",
        ),
    }
}

fn eval_cell(r: &mut Runner<App>, t: (TypesId, &[u8], u8), c: Cause, sc: &str) -> Out {
    if t.2 < 2 {
        let tgt = [Target::Resource(0), Target::Mutation(0)][t.2 as usize];
        let f = |r: &mut Runner<App>| r.module_target(tgt, "get", &[], t.0);
        return match r.as_cause(c, |r| r.with_module_grants(Some(sc), f)) {
            Ok(Answer::Later(req)) => {
                r.as_cause(c, |r| {
                    r.append_request(tgt, "get".into(), vec![], req, false, false);
                });
                let mut out = r.take_requests().pop().unwrap();
                out.request.grants = Some(sc.into());
                let v = outcome(r.native_work(&out.request));
                let _ = r.fulfill(out.ticket, super::response(&v));
                let s = |x: &Json| x.as_str().unwrap_or("").to_owned();
                match v.as_str() {
                    Some("provider") => ("fwd".into(), "".into()),
                    Some(x) => ("val".into(), x.into()),
                    None => (s(&v["error"]), s(&v["message"])),
                }
            }
            Ok(Answer::Now(v)) => ("val".into(), v.text().to_owned()),
            Err(DataError::Failed(_, m, k)) => {
                let d = m.strip_prefix(&format!("listed.get: {k}: ")).unwrap_or("");
                (k, d.to_owned())
            }
            other => panic!("unexpected {other:?}"),
        };
    }
    let mut req = Request::native(t.1.to_vec());
    req.grants = Some(sc.into());
    let v = r.as_cause(c, |r| outcome(r.native_work(&req)));
    let s = |x: &Json| x.as_str().unwrap_or("").to_owned();
    match v.as_str() {
        Some("provider") => ("fwd".into(), "".into()),
        Some(x) => ("val".into(), x.into()),
        None => (s(&v["error"]), s(&v["message"])),
    }
}

fn env(r: &mut Runner<App>, calls: &Mutex<usize>, b: &[u8], a: Row) -> usize {
    let err = json!({"error": "AbortError"});
    let ps = [None, Some(json!("pref")), Some(err)];
    let mut n = 0;
    for hidden in [false, true] {
        r.page.hidden = hidden;
        for grant in [true, false] {
            let sc = if grant { "clipboard.read" } else { "" };
            for sup in [true, false] {
                r.module_target = Some(if sup { "macos" } else { "linux" }.into());
                for bound in [true, false] {
                    r.extensions.bound = bound.then(|| "listed".into()).into_iter().collect();
                    for (pi, pv) in ps.iter().enumerate() {
                        let p = pv.clone().map(|v| ("listed.get".into(), v));
                        r.extensions.preferred = p.into_iter().collect();
                        *calls.lock().unwrap() = 0;
                        let got = eval_cell(r, (a.0, b, a.1), a.5, sc);
                        let exp = oracle((a.1, a.2, a.3, a.4, hidden, grant, sup, bound, pi as u8));
                        assert_eq!((got.0.as_str(), got.1.as_str()), exp);
                        assert_eq!(*calls.lock().unwrap(), usize::from(exp.0 == "fwd"));
                        assert!(r.device_holds().is_empty());
                        n += 1;
                    }
                }
            }
        }
    }
    n
}

/// Table 1: nested loops over every decision axis against the independent oracle.
#[test]
fn decision_table() {
    let base = contract::compile("component App\n  resource r = get() as shape string\n  mutation m as shape string\n  action run\n    send m = get()\n  view\n    text r\n").unwrap();
    let (gid, words, mut cells) = (src_id(&base, "get"), ["window", "shortcut", "pointer"], 0);
    for (send, live) in [(false, false), (false, true), (true, false)] {
        for bits in 1u8..=7 {
            let k = |i: usize| (bits & 1 << i != 0).then_some(words[i]);
            let ks: Vec<_> = (0..3).filter_map(k).collect();
            let sub = json!({"origin":{"input":ks},"nameGrants":["clipboard.read"],"unsupported":["linux"],"from":"get"});
            let mut b = PlanBuilder::from_plan(base.clone());
            let ty = b.primitive(TypeKind::String);
            add_row(&mut b, gid, "get", send, live, &sub.to_string());
            let (mut r, calls) = boot_listed(b.finish().unwrap());
            let win_c = under(&mut r, "window", |r| r.cause());
            let (p, t, d) = (Cause::person(), Cause::call(false, 1), Cause::device());
            let dc = r.as_person(|r| r.data_cause());
            let (pt, pd) = (r.join_causes(p, t), r.join_causes(p, d));
            let causes = [p, t, d, dc, Cause::boot(), pt, pd];
            let v = if send { "send" } else { "source" };
            let body = format!(r#"{{"extension":"listed","{v}":"get","args":{{}}}}"#).into_bytes();
            for entry in 0u8..3 {
                for (ci, &bc) in causes.iter().enumerate() {
                    for win in [false, true] {
                        let c = if win { bc.with_input_from(win_c) } else { bc };
                        cells += env(&mut r, &calls, &body, (ty, entry, bits, ci as u8, win, c));
                    }
                }
            }
        }
    }
    assert_eq!(cells, 3 * 7 * 3 * 7 * 2 * 2 * 2 * 2 * 2 * 3);
}

#[test]
fn no_way_round() {
    let base = contract::compile("component App\n  resource r = get() as shape string\n  mutation m as shape string\n  action fire\n    send m = act()\n  view\n    text r\n").unwrap();
    let (get_id, act_id) = (src_id(&base, "get"), src_id(&base, "act"));
    let mut b = PlanBuilder::from_plan(base);
    let w = r#"{"origin":{"input":["window"]}}"#;
    let wf = r#"{"origin":{"input":["window"]},"from":"act"}"#;
    add_row(&mut b, get_id, "get", false, true, w);
    add_row(&mut b, act_id, "act", true, false, wf);
    let plan = b.finish().unwrap();
    let (mut r, calls) = boot_listed(plan.clone());
    let sync_calls: Arc<Mutex<usize>> = Default::default();
    let sc = sync_calls.clone();
    r.native_slot().host_call(Some(Arc::new(move |_| {
        *sc.lock().unwrap() += 1;
        Ok(b"\"sync\"".to_vec())
    })));
    r.bind_extensions(&["listed"], &[]);
    let read = |r: &mut Runner<App>| r.module_target(Target::Resource(0), "get", &[], TypesId(0));
    let _ = r.as_cause(Cause::boot(), read);
    let _ = r.as_cause(Cause::boot(), |r| r.act_named("fire", vec![]));
    pump(&mut r);
    let hc = r.native_slot().hosted_call().unwrap();
    for (k, n) in [("source", "get"), ("send", "act")] {
        let raw = format!(r#"{{"extension":"listed","{k}":"{n}","args":{{}}}}"#);
        let _ = outcome(r.native_work(&Request::native(raw.into_bytes())));
        let sync = format!(r#"{{"extension":"listed","sync":"{n}","args":{{}}}}"#);
        let out: Json = serde_json::from_slice(&hc(sync.as_bytes()).unwrap()).unwrap();
        assert_eq!(out["error"], "NotSupportedError");
    }
    let (name, args, source, window_reach, lineage) = ("act".into(), vec![], None, None, false);
    r.commands.push(crate::Command {
        window_reach,
        name,
        args,
        source,
        lineage,
        batch: 0,
    });
    let eff = r.take_module_effects_linked(0);
    r.run_module_effects_linked(eff);
    for v in [r#""pref""#, r#""clear""#] {
        let req = format!(r#"{{"op":"prefer","extension":{{"listed.get":{v},"listed.act":{v}}}}}"#);
        let _ = r.extension_agent_linked(&req);
        pump(&mut r);
    }
    r.advance(r.now_ms() + 60_000.0).unwrap();
    for hidden in [true, false] {
        r.set_page(crate::Page { hidden, ..r.page() }).unwrap();
    }
    pump(&mut r);
    let (k, c) = (Kernel::with_monospace(), r.carry());
    let mut r2 = Runner::boot_carrying(plan, App, k, &c, Default::default(), "/").unwrap();
    attach(&r2, &calls);
    r2.bind_extensions(&["listed"], &[]);
    pump(&mut r2);
    for name in ["get", "act"] {
        r.faults().answer_source(name, json!("fixture")).unwrap();
    }
    r.announce_source("get");
    let _ = r.land_then();
    let _ = r.as_cause(Cause::boot(), |r| r.act_named("fire", vec![]));
    pump(&mut r);
    assert!(r.faults().table().iter().all(|f| f.hits == 0));
    assert!(!super::super::processes::held_to_app(
        &json!({"origin": {}}),
        &json!({})
    ));
    assert_eq!(*calls.lock().unwrap() + *sync_calls.lock().unwrap(), 0);
    assert!(r.device_holds().is_empty() && r2.device_holds().is_empty());
}

#[test]
fn unreadable_module_settings_refused_at_runner_boot() {
    let base = contract::compile("component App\n  view\n    text \"ok\"\n").unwrap();
    let d = format!("{}1{}", "[".repeat(135), "]".repeat(135));
    for s in [
        format!(r#"{{"deep":{d},"origin":{{"input":["window"]}}}}"#),
        format!(r#"{{"deep":{d},"origin":"app"}}"#),
        r#"{"origin":{"input":["window"]"#.into(),
        "null".into(),
    ] {
        let mut b = PlanBuilder::from_plan(base.clone());
        let ty = b.primitive(TypeKind::String);
        let src = b.source("listed.peek", &[], ty);
        add_row(&mut b, src, "peek", true, false, &s);
        let p = Plan::decode(&b.finish().unwrap().encode()).unwrap();
        let k = Kernel::with_monospace();
        assert!(Runner::boot(p, App, k, Default::default(), "/").is_err());
    }
}

#[test]
fn listed_permission_checks_state_after_input_without_tickets() {
    let base = contract::compile("component App\n  mutation m as shape string\n  action run\n    send m = act()\n  view\n    text \"ok\"\n").unwrap();
    let act_id = src_id(&base, "act");
    let ty = base.sources[act_id.0 as usize].ty;
    let perm = json!({
        "origin": { "input": ["window"] },
        "from": "act",
        "permission": {
            "name": "ax",
            "initial": "prompt",
            "targets": ["macos"],
            "status": "axStatus",
            "field": "state",
            "denied": "NotAllowedError",
            "whilePrompt": { "error": "NotAllowedError", "message": "requestAx first" }
        }
    });
    let mut b = PlanBuilder::from_plan(base);
    add_row(&mut b, act_id, "act", true, false, &perm.to_string());
    let plan = b.finish().unwrap();

    // Unbound macOS drive: input origin runs before permission; prompt/denied refuse without tickets.
    let (mut r, calls) = boot_listed(plan.clone());
    r.set_module_target("macos");
    let no_input = under(&mut r, "app", |r| {
        r.module_target(Target::Mutation(0), "act", &[], ty)
    });
    let Err(DataError::Failed(_, msg, code)) = no_input else {
        panic!("expected person-required: {no_input:?}");
    };
    assert_eq!(code, "NotAllowedError");
    assert!(msg.contains("person-required"), "{msg}");

    let prompt = under(&mut r, "window", |r| {
        r.module_target(Target::Mutation(0), "act", &[], ty)
    });
    let Err(DataError::Failed(_, msg, code)) = prompt else {
        panic!("expected whilePrompt: {prompt:?}");
    };
    assert_eq!(code, "NotAllowedError");
    assert!(msg.contains("requestAx first"), "{msg}");
    assert!(r.device_holds().is_empty());

    // Setting a preferred answer does not bypass a prompt or denied permission.
    let _ = r.extension_agent_linked(r#"{"op":"prefer","extension":{"listed.act":"scripted"}}"#);
    let still_prompt = under(&mut r, "window", |r| {
        r.module_target(Target::Mutation(0), "act", &[], ty)
    });
    assert!(
        matches!(still_prompt, Err(DataError::Failed(_, ref m, ref c)) if c == "NotAllowedError" && m.contains("requestAx first"))
    );

    let _ = r.extension_agent_linked(r#"{"op":"prefer","permission":{"ax":"denied"}}"#);
    let denied = under(&mut r, "window", |r| {
        r.module_target(Target::Mutation(0), "act", &[], ty)
    });
    assert!(
        matches!(denied, Err(DataError::Failed(_, ref m, ref c)) if c == "NotAllowedError" && !m.contains("requestAx first"))
    );

    // Once granted, preferred answers without forwarding; clearing preferred on unbound fails NotSupportedError.
    let _ = r.extension_agent_linked(r#"{"op":"prefer","permission":{"ax":"granted"}}"#);
    let ok = under(&mut r, "window", |r| {
        r.module_target(Target::Mutation(0), "act", &[], ty)
    });
    assert_eq!(ok.unwrap(), Answer::Now(Value::str("scripted")));

    let _ = r.extension_agent_linked(r#"{"op":"prefer","extension":{"listed.act":"clear"}}"#);
    let unbound = under(&mut r, "window", |r| {
        r.module_target(Target::Mutation(0), "act", &[], ty)
    });
    assert!(
        matches!(unbound, Err(DataError::Failed(_, ref m, ref c)) if c == "NotSupportedError" && m.contains("no implementation bound"))
    );
    assert_eq!(*calls.lock().unwrap(), 0);

    // Bound Route::Real: without explicit prefer permission, initial prompt lets the platform decide;
    // with preferred set, answers preferred and never forwards; with prefer permission denied, refuses.
    let (mut bound, bound_calls) = boot_listed(plan.clone());
    bound.set_module_target("macos");
    bound.bind_extensions(&["listed"], &[]);
    let forwarded = under(&mut bound, "window", |r| {
        r.module_target(Target::Mutation(0), "act", &[], ty)
    });
    assert!(matches!(forwarded, Ok(Answer::Later(_))));
    let _ =
        bound.extension_agent_linked(r#"{"op":"prefer","extension":{"listed.act":"scripted"}}"#);
    let scripted = under(&mut bound, "window", |r| {
        r.module_target(Target::Mutation(0), "act", &[], ty)
    });
    assert_eq!(scripted.unwrap(), Answer::Now(Value::str("scripted")));
    assert_eq!(*bound_calls.lock().unwrap(), 0);
    let _ = bound.extension_agent_linked(r#"{"op":"prefer","permission":{"ax":"denied"}}"#);
    let bound_denied = under(&mut bound, "window", |r| {
        r.module_target(Target::Mutation(0), "act", &[], ty)
    });
    assert!(matches!(bound_denied, Err(DataError::Failed(_, _, ref c)) if c == "NotAllowedError"));

    // Target filtering: on Windows, macOS-only permission is stripped and never blocks.
    let (mut win, _) = boot_listed(plan);
    win.set_module_target("windows");
    let _ = win.extension_agent_linked(r#"{"op":"prefer","extension":{"listed.act":"win-hit"}}"#);
    let win_ok = under(&mut win, "window", |r| {
        r.module_target(Target::Mutation(0), "act", &[], ty)
    });
    assert_eq!(win_ok.unwrap(), Answer::Now(Value::str("win-hit")));
}

/// A runner-issued Contract module read (non-registration) keeps its ask's cause at
/// `native_work` and is not re-admitted under `arriving_data_cause` when an unrelated
/// tool request is in flight, while replays, forged bodies, and data-code calls still are.
#[test]
fn contract_module_read_keeps_ask_cause_when_tool_request_is_in_flight() {
    struct WithTool;
    impl DataSource for WithTool {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::str("ok"))
        }
        fn answer(&mut self, _: &mut Store, name: &str, _: &[Value]) -> Result<Answer, DataError> {
            if name == "slowTool" {
                return Ok(Answer::Later(Request::native(b"{}".to_vec())));
            }
            Ok(Answer::Now(Value::str("ok")))
        }
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::str("done")))
        }
    }

    let src = "\
component App
  state open = false
  resource r = readVal() when open as shape string else empty()
  mutation m as shape string
  action runTool
    send m = slowTool()
  action openRead
    open = true
  view
    text r
";
    let base = contract::compile(src).unwrap();
    let rid = src_id(&base, "readVal");
    let mut b = PlanBuilder::from_plan(base);
    b.module(
        rid,
        ("sensor", "@fixture/sensor"),
        "readVal",
        false,
        false,
        "never",
        "",
        r#"{"origin":{"none":["tool"]}}"#,
    );
    let mut r = Runner::boot(
        b.finish().unwrap(),
        WithTool,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let seen_origins: Arc<Mutex<Vec<String>>> = Default::default();
    let seen = seen_origins.clone();
    r.native_slot()
        .host(Some(Arc::new(move |body, reply: Reply| {
            let v: Json = serde_json::from_slice(&body).unwrap();
            seen.lock()
                .unwrap()
                .push(v["origin"].as_str().unwrap_or("").to_owned());
            reply.send(super::response(&json!("reading")));
        })));
    r.bind_extensions(&["sensor"], &[]);

    // Put an unrelated tool request in flight so `arriving_data_cause` carries Tool.
    r.act_from(CallOrigin::Tool, "runTool", vec![]).unwrap();
    let tool_reqs = r.take_requests();
    assert_eq!(tool_reqs.len(), 1);

    // Ask the Contract module read as the person/app while the tool request stays in flight.
    r.as_person(|r| r.act_named("openRead", vec![]).unwrap());
    let read_reqs = r.take_requests();
    assert_eq!(read_reqs.len(), 1);
    let read_req = &read_reqs[0];
    assert_eq!(read_req.request.mutation_ticket, Some(read_req.ticket));

    // A forged call reusing the read's ticket with a different body is refused as data code.
    let mut forged =
        Request::native(br#"{"extension":"sensor","source":"readVal","args":{"x":1}}"#.to_vec());
    forged.mutation_ticket = read_req.request.mutation_ticket;
    let forged_ans = outcome(r.native_work(&forged));
    assert_eq!(forged_ans["error"], "NotAllowedError");
    assert_eq!(forged_ans["message"], "person-required");
    assert!(seen_origins.lock().unwrap().is_empty());

    // A data-code call (no ticket) while the tool request is in flight is refused.
    let data_req =
        Request::native(br#"{"extension":"sensor","source":"readVal","args":{}}"#.to_vec());
    let data_ans = outcome(r.native_work(&data_req));
    assert_eq!(data_ans["error"], "NotAllowedError");
    assert_eq!(data_ans["message"], "person-required");
    assert!(seen_origins.lock().unwrap().is_empty());

    // Dispatching the runner-issued Contract read succeeds under its ask's app cause.
    let ans = outcome(r.native_work(&read_req.request));
    assert_eq!(ans, json!("reading"));
    assert_eq!(*seen_origins.lock().unwrap(), vec!["app".to_owned()]);

    // Replaying the same issued request a second time falls through to `arriving_data_cause`.
    let replay = outcome(r.native_work(&read_req.request));
    assert_eq!(replay["error"], "NotAllowedError");
    assert_eq!(replay["message"], "person-required");
    assert_eq!(seen_origins.lock().unwrap().len(), 1);

    // Fulfilling both settles the resource and clears the tool cause for later data calls.
    r.fulfill(read_req.ticket, super::response(&ans)).unwrap();
    assert_eq!(r.resource("r"), Some(&Value::str("reading")));
    r.fulfill(tool_reqs[0].ticket, super::response(&json!("done")))
        .unwrap();
    let after_tool = outcome(r.as_person(|r| r.native_work(&data_req)));
    assert_eq!(after_tool, json!("reading"));
}

#[test]
fn release_idle_preserves_exact_float_args_in_grouped_release() {
    let src = "\
shape Opts
  threshold: number
component App
  state threshold = 0.10000000000000005
  resource r = watchVal(Opts(threshold=threshold)) as shape string
  action shift(next: number)
    threshold = next
  view
    text r
";
    let base = contract::compile(src).unwrap();
    let wid = src_id(&base, "watchVal");
    let mut b = PlanBuilder::from_plan(base);
    b.module(
        wid,
        ("sensor", "@fixture/sensor"),
        "watchVal",
        false,
        true,
        "never",
        "",
        "{}",
    );
    let mut r = Runner::boot(
        b.finish().unwrap(),
        App,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let seen_raw: Arc<Mutex<Vec<String>>> = Default::default();
    let seen = seen_raw.clone();
    r.native_slot()
        .host_packages(Some(Arc::new(move |body, reply: Reply| {
            seen.lock()
                .unwrap()
                .push(String::from_utf8(body).expect("UTF-8 envelope"));
            reply.send(super::response(&json!("ok")));
        })));
    r.bind_extensions(&["sensor"], &[]);
    assert!(r.apply_announced().1.is_none());

    let drain = |r: &mut Runner<App>| {
        for out in r.take_requests() {
            let ans = outcome(r.native_work(&out.request));
            r.fulfill(out.ticket, super::response(&ans)).unwrap();
        }
    };
    drain(&mut r);
    // Change threshold while the live source stays read so release_idle emits
    // a grouped release envelope for the previous argument group.
    r.act("shift", vec![Value::Number(0.5)]).unwrap();
    drain(&mut r);

    let envelopes = seen_raw.lock().unwrap().clone();
    let release = envelopes
        .iter()
        .find(|body| body.contains("\"release\":\"watchVal\""))
        .expect("grouped release envelope");
    assert!(
        release.contains("0.10000000000000005"),
        "grouped release rounded float: {release}"
    );
    assert!(
        !release.contains("0.10000000000000003"),
        "grouped release lost float precision: {release}"
    );
    assert!(
        !release.contains("\"after\""),
        "grouped release must not carry cursor field: {release}"
    );
}
