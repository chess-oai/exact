use super::super::*;
use crate::failure::FailureCode;
use crate::{Answer, DataError, Outcome, Request, Response, Store};
use exact_kernel::{Kernel, NodeType};
use exact_plan::{asm::Asm, builder::PlanBuilder, Opcode, RegionKind, TypeKind, Value};
use std::sync::{Arc, Mutex};

/// Each source answers later with a GET of `/<source>/<first argument>` and
/// parses a body as a string, or as an option (`NONE`, `SOME:<s>`), or
/// `OVERRUN` as a turn over its budget; `feed` answers at once while `now` or
/// `fail_now` is set. `cache` and `peek` read `token` when asked, and `cache`
/// writes it when answered, as does a body ending in `!`. `open` answers at
/// once whether `token` is unwritten; once it is written, it refuses its
/// commit while `refuse` is set. `in_flight` counts what it last heard is in flight.
#[derive(Default)]
struct Fixture {
    now: bool,
    fail_now: bool,
    refuse: bool,
    watch: Option<&'static str>,
    wake_ms: Option<u64>,
    race_resume: bool,
    stream: bool,
    post: bool,
    keeps_post: bool,
    auth: bool,
    next_fetch: u64,
    aborted: Vec<u64>,
    module_deliveries: usize,
    in_flight: Option<usize>,
}

fn failed(code: FailureCode, message: String) -> DataError {
    DataError::Failed(code, message, String::new())
}

impl DataSource for Fixture {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        unreachable!("the fixture implements answer")
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        match source {
            "cache" | "peek" => _ = store.get("token"),
            "open" if self.refuse && store.get("token").is_some() => {
                return Err(DataError::BadArguments("written".into()))
            }
            "open" => return Ok(Answer::Now(Value::Bool(store.get("token").is_none()))),
            "feed" if self.now => return Ok(Answer::Now(Value::str("now"))),
            "feed" if self.fail_now => return Err(failed(FailureCode::Error, "down".into())),
            _ => {}
        }
        if let Some(topic) = self.watch.filter(|_| source == "feed") {
            store.observe_topic(topic);
        }
        let path: Vec<&str> = args.iter().filter_map(Value::as_str).collect();
        let mut request = if source == "feed" && self.auth {
            let mut r = Request::post_json(
                crate::auth::AUTH_URL,
                r#"{"url":"https://auth.example/authorize?state=s1","callback":"https://app.example/cb","state":"s1"}"#,
            );
            r.method = "GET".into();
            r
        } else if source == "feed" && self.post {
            let mut r = Request::post_json("https://example.test/feed", "{}");
            self.next_fetch += 1;
            r.fetch = Some(self.next_fetch);
            r
        } else if source == "feed" && self.stream {
            Request::get("https://example.test/events")
        } else {
            Request::get(&format!("https://example.test/{source}/{}", path.join("/")))
        };
        request.wake_ms = self.wake_ms;
        if source == "feed" && self.stream {
            return Ok(Answer::stream(request));
        }
        Ok(Answer::Later(request))
    }

    fn grants(&self) -> &str {
        "secret.keep token\nauth.session https://auth.example\nauth.callback https://app.example/cb\n"
    }

    fn parse(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
        o: Outcome,
    ) -> Result<Answer, DataError> {
        let body = match o {
            Outcome::Response(r) if r.body == b"OVERRUN" => {
                return Err(DataError::Overrun("over its budget".into()))
            }
            Outcome::Response(r) => String::from_utf8(r.body).unwrap(),
            Outcome::Message(m) => m.data,
            Outcome::Failed { kind, message } => {
                return Err(failed(FailureCode::of_kind(kind), message))
            }
            other => panic!("unexpected outcome {other:?}"),
        };
        if source == "cache" || body.ends_with('!') {
            store.set("token", "written")?;
        }
        Ok(Answer::Now(
            match (
                body.as_str(),
                body.strip_prefix("SOME:"),
                body.strip_prefix("NUM:"),
            ) {
                ("NONE", _, _) => Value::NONE,
                (_, Some(s), _) => Value::some(Value::str(s)),
                (_, _, Some(n)) => Value::Number(n.parse().unwrap()),
                _ => Value::str(&body),
            },
        ))
    }

    fn forgotten(&mut self, _: &Store, in_flight: &[crate::InFlight<'_>]) {
        self.in_flight = Some(in_flight.len());
    }

    fn timer_before_reply(
        &mut self,
        _: &Store,
        _: crate::InFlight<'_>,
        _: Option<u64>,
    ) -> Option<(u64, Request)> {
        self.race_resume
            .then(|| (7, Request::continuation::<crate::host_work::TestWork>(8)))
    }

    fn keep_sent(
        &mut self,
        _: &Store,
        let_go: &[crate::InFlight<'_>],
        _: bool,
    ) -> Vec<Option<u64>> {
        let_go
            .iter()
            .map(|_| self.keeps_post.then_some(77))
            .collect()
    }

    fn take_aborted(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.aborted)
    }

    fn module_landed(&mut self, _: &mut Store, _: u64, _: Outcome) -> Result<(), DataError> {
        self.module_deliveries += 1;
        Ok(())
    }
}

fn reply(body: &str) -> Outcome {
    Outcome::Response(Response {
        status: 200,
        headers: vec![],
        body: body.into(),
    })
}

fn boot(plan: Plan, fixture: Fixture) -> Runner<Fixture> {
    let mut launch = crate::time::Launch::NONE;
    launch.faults = Some(String::new());
    crate::time::launching_with(launch, || {
        Runner::boot(
            plan,
            fixture,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
    })
    .unwrap()
}

fn compiled(resources: &str) -> Plan {
    let source = format!(
        "component App\n{resources}  action redo\n    refresh a\n  view\n    text \"held\"\n"
    );
    contract::compile(&source).unwrap()
}

fn ticket(sent: &[crate::RequestOut], target: &str) -> u64 {
    sent.iter().find(|q| q.target == target).unwrap().ticket
}

fn trapping(poisons: bool) -> Plan {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let string = b.primitive(TypeKind::String);
    let boolean = b.primitive(TypeKind::Bool);
    let open = b.resource("open", "open", &[], boolean, None);
    let tracks = b.source("tracks", &[], string);
    b.module(
        tracks,
        ("tracks", "tracks"),
        "tracks",
        false,
        false,
        "never",
        "",
        "{}",
    );
    let option = b.option(string);
    b.source("feed", &[], option);
    let init = Value::some(Value::str("init"));
    let first = b.resource("a", "feed", &[], option, Some(&init));
    let second = b.resource("b", "feed", &[], option, Some(&init));
    let mut gate = Asm::new();
    gate.load_resource(open);
    let gate = b.code(gate);
    b.set_resource_gate(first, gate);
    let mut read = Asm::new();
    read.load_resource(first).simple(Opcode::Unwrap);
    let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    if poisons {
        let ok = b.str("ok");
        read.str(ok).simple(Opcode::Eq);
        let (cond, unit) = (b.code(read), b.constant(&Value::Unit));
        b.region(RegionKind::When, Some(root), None, 0, cond, unit, 2);
        let mut some = Asm::new();
        some.load_resource(first)
            .simple(Opcode::None)
            .simple(Opcode::Ne);
        let some = b.code(some);
        b.set_resource_gate(second, some);
    } else {
        let read = b.code(read);
        b.derive("shown", string, read);
    }
    let mut go = Asm::new();
    go.refresh(first).refresh(second);
    let go = b.code(go);
    b.action("go", &[], &[], go);
    b.finish().unwrap()
}

fn disposals(r: &Runner<Fixture>) -> Arc<Mutex<Vec<String>>> {
    let disposed: Arc<Mutex<Vec<String>>> = Default::default();
    let seen = disposed.clone();
    r.native_slot().host(Some(Arc::new(move |body: Vec<u8>, _| {
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let ids = body["dispose"].as_array().unwrap().iter();
        seen.lock()
            .unwrap()
            .extend(ids.map(|id| id.as_str().unwrap().to_owned()));
    })));
    disposed
}

fn answer_both(r: &mut Runner<Fixture>, (a, b): (&str, &str), n: usize) {
    r.act("go", vec![]).unwrap();
    let sent = r.take_requests();
    for (target, body) in [("a", a), ("b", b)] {
        let asked = ticket(&sent, target);
        r.arrive(asked, "tracks".into(), vec![format!("{target}{n}")]);
        r.fulfill(asked, reply(body)).unwrap();
    }
}

#[test]
fn answer_source_clears_a_hold_and_applies_without_publishing_the_kept_reply() {
    let plan = compiled(
        "  resource a = feed(\"a\") as shape string\n  resource b = feed(\"b\") as shape string\n  resource o = other(\"o\") as shape string\n",
    );
    let mut r = boot(plan, Fixture::default());
    let sent = r.take_requests();
    let hold_feed = r#"{"op":"prefer","faults":{"holdSource":"feed"}}"#;
    let hold_other = r#"{"op":"prefer","faults":{"holdSource":"other"}}"#;
    assert!(crate::agent::handle(&r, hold_feed).contains("holdSource"));
    assert!(crate::agent::handle(&r, hold_other).contains("holdSource"));
    // `a` and `o` reply while held; `b` stays in flight.
    r.fulfill(ticket(&sent, "a"), reply("superseded")).unwrap();
    r.fulfill(ticket(&sent, "o"), reply("O")).unwrap();
    assert!(crate::agent::handle(&r, r#"{"op":"state"}"#).contains(r#""hold":"source""#));
    // A bad answer keeps the hold and kept result intact.
    let bad = r#"{"op":"prefer","faults":{"answerSource":"feed","value":123}}"#;
    assert!(crate::agent::handle(&r, bad).contains("error"));
    assert!(r.faults().source_held("feed") && r.kept_requests().len() == 2);
    // A valid answer clears `feed`'s hold, applies to kept `a` and in-flight `b`,
    // drops `b`'s late reply, and leaves `other` held.
    let answer = r#"{"op":"prefer","faults":{"answerSource":"feed","value":"42"}}"#;
    let replied = crate::agent::handle(&r, answer);
    assert!(
        !replied.contains("error") && !r.faults().source_held("feed"),
        "{replied}"
    );
    assert!(r.land_then().error.is_none());
    assert_eq!(
        (r.resource("a"), r.resource("b"), r.resource("o")),
        (
            Some(&Value::str("42")),
            Some(&Value::str("42")),
            Some(&Value::str(""))
        )
    );
    assert!(!r.resources[0].pending && r.resources[0].current);
    assert!(!r.resources[1].pending && r.resources[1].current);
    let state = crate::agent::handle(&r, r#"{"op":"state"}"#);
    assert!(
        !state.contains(r#""name":"a""#) && !state.contains(r#""name":"b""#),
        "{state}"
    );
    assert!(
        state.contains(r#""name":"o""#) && state.contains(r#""hold":"source""#),
        "{state}"
    );
    assert!(r
        .fulfill(ticket(&sent, "b"), reply("late"))
        .unwrap()
        .is_none());
    assert!(r.release_source("feed").is_err());
    assert!(r.release_source("other").unwrap().error.is_none());
    assert_eq!(r.resource("o"), Some(&Value::str("O")));
    // Also clears a kept reply whose publication would trap, and disposes its handles,
    // including when settled via `advance` (Apple `clock settle`).
    let mut t = boot(trapping(true), Fixture::default());
    let disposed = disposals(&t);
    assert!(crate::agent::handle(&t, hold_feed).contains("holdSource"));
    answer_both(&mut t, ("NONE", "SOME:bad"), 0);
    assert!(disposed.lock().unwrap().is_empty());
    let ok = r#"{"op":"prefer","faults":{"answerSource":"feed","value":"ok"}}"#;
    assert!(!crate::agent::handle(&t, ok).contains("error"));
    t.advance(t.now_ms()).unwrap();
    assert!(!t.is_poisoned() && t.kept_requests().is_empty());
    assert_eq!(t.resource("a"), Some(&Value::some(Value::str("ok"))));
    assert_eq!(*disposed.lock().unwrap(), ["a0", "b0"]);
    assert!(!crate::agent::handle(&t, r#"{"op":"state"}"#).contains(r#""hold":"source""#));
}

#[test]
fn fail_source_preserves_an_armed_hold_and_its_kept_results() {
    let plan = compiled(
        "  resource a = feed(\"a\") as shape string\n  resource b = feed(\"b\") as shape string\n",
    );
    let mut r = boot(plan, Fixture::default());
    let sent = r.take_requests();
    let hold_feed = r#"{"op":"prefer","faults":{"holdSource":"feed"}}"#;
    let fail_feed = r#"{"op":"prefer","faults":{"failSource":"feed"}}"#;
    assert!(crate::agent::handle(&r, hold_feed).contains("holdSource"));
    r.fulfill(ticket(&sent, "a"), reply("A")).unwrap();
    assert_eq!(r.kept_requests().len(), 1);
    let armed = crate::agent::handle(&r, fail_feed);
    assert!(
        !armed.contains("error")
            && armed.contains(r#""family":"source""#)
            && armed.contains(r#""family":"holdSource""#)
            && r.faults().source_held("feed"),
        "{armed}"
    );
    // `b` was still in flight when `failSource` landed; its reply is still kept.
    r.fulfill(ticket(&sent, "b"), reply("B")).unwrap();
    assert_eq!(r.kept_requests().len(), 2);
    assert_eq!(r.resource("b"), Some(&Value::str("")));
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 2);
    assert_eq!(
        (r.resource("a"), r.resource("b")),
        (Some(&Value::str("A")), Some(&Value::str("B")))
    );
    assert!(r.kept_requests().is_empty());
}

#[test]
fn answer_source_supersedes_in_flight_tickets_before_settlement() {
    let plan = compiled("  resource a = feed(\"a\") as shape string\n");
    let mut r = boot(plan, Fixture::default());
    let first = ticket(&r.take_requests(), "a");
    let hold_feed = r#"{"op":"prefer","faults":{"holdSource":"feed"}}"#;
    let answer_new = r#"{"op":"prefer","faults":{"answerSource":"feed","value":"new"}}"#;
    assert!(crate::agent::handle(&r, hold_feed).contains("holdSource"));
    assert!(!crate::agent::handle(&r, answer_new).contains("error"));
    assert!(!r.holds(first) && !r.has_pending());
    // An intervening reply for the original ticket must drop without publishing `"old"`.
    assert!(r.fulfill(first, reply("old")).unwrap().is_none());
    assert_eq!(r.resource("a"), Some(&Value::str("")));
    assert!(r.land_then().error.is_none());
    assert_eq!(r.resource("a"), Some(&Value::str("new")));
    assert!(!r.resources[0].pending && r.resources[0].current);

    // Same for a reply carrying native handles whose publication would poison.
    let mut t = boot(trapping(true), Fixture::default());
    let disposed = disposals(&t);
    assert!(crate::agent::handle(&t, hold_feed).contains("holdSource"));
    t.act("go", vec![]).unwrap();
    let sent = t.take_requests();
    let a = ticket(&sent, "a");
    let b = ticket(&sent, "b");
    t.arrive(a, "tracks".into(), vec!["a0".into()]);
    let ok = r#"{"op":"prefer","faults":{"answerSource":"feed","value":"ok"}}"#;
    assert!(!crate::agent::handle(&t, ok).contains("error"));
    assert!(t.fulfill(a, reply("NONE")).unwrap().is_none());
    assert!(!t.is_poisoned() && *disposed.lock().unwrap() == ["a0"]);
    // Re-holding and releasing before settlement must not publish a superseded kept reply either.
    assert!(t.fulfill(b, reply("SOME:bad")).unwrap().is_none());
    assert!(t.advance(t.now_ms()).is_ok());
    assert!(!t.is_poisoned() && t.resource("a") == Some(&Value::some(Value::str("ok"))));

    let mut k = boot(
        compiled("  resource a = feed(\"a\") as shape string\n"),
        Fixture::default(),
    );
    let sent_k = ticket(&k.take_requests(), "a");
    assert!(crate::agent::handle(&k, hold_feed).contains("holdSource"));
    k.fulfill(sent_k, reply("kept-old")).unwrap();
    assert!(!crate::agent::handle(&k, answer_new).contains("error"));
    assert!(k.kept_requests().is_empty());
    assert!(crate::agent::handle(&k, hold_feed).contains("holdSource"));
    assert!(k.release_source("feed").unwrap().receipts.is_empty());
    assert_eq!(k.resource("a"), Some(&Value::str("")));
    assert!(k.land_then().error.is_none());
    assert_eq!(k.resource("a"), Some(&Value::str("new")));
}

#[test]
fn watched_topic_marks_a_kept_result_for_reask_after_release() {
    let plan = compiled("  resource a = feed(\"a\") as shape string\n");
    let mut r = boot(
        plan,
        Fixture {
            watch: Some("news"),
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    r.faults().hold_source("feed").unwrap();
    r.fulfill(ticket(&sent, "a"), reply("first")).unwrap();
    assert_eq!(r.kept_requests().len(), 1);
    assert!(r.changed("news").unwrap().is_none());
    assert!(r.take_requests().is_empty());
    assert_eq!(r.kept_requests().len(), 1);
    assert_eq!(r.resource("a"), Some(&Value::str("")));
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 1);
    assert_eq!(r.resource("a"), Some(&Value::str("first")));
    let reask = r.take_requests();
    assert_eq!(reask.len(), 1);
    r.fulfill(reask[0].ticket, reply("second")).unwrap();
    assert_eq!(r.resource("a"), Some(&Value::str("second")));
}

#[test]
fn advance_until_request_stops_after_each_source_answer_that_issues_a_request() {
    let plan = compiled(
        "  resource a = first(\"a\") as shape string\n  resource b = second(\"b\") as shape string\n  resource c = post(a, b) as shape string\n",
    );
    let mut r = boot(plan, Fixture::default());
    let sent = r.take_requests();
    r.fulfill(ticket(&sent, "a"), reply("a0")).unwrap();
    r.fulfill(ticket(&sent, "b"), reply("b0")).unwrap();
    for q in r.take_requests() {
        r.fulfill(q.ticket, reply("c0")).unwrap();
    }
    assert!(r.take_requests().is_empty());
    let ans_a = r#"{"op":"prefer","faults":{"answerSource":"first","value":"A1"}}"#;
    let ans_b = r#"{"op":"prefer","faults":{"answerSource":"second","value":"B1"}}"#;
    assert!(!crate::agent::handle(&r, ans_a).contains("error"));
    assert!(!crate::agent::handle(&r, ans_b).contains("error"));

    let step1 = r.advance_until_request(r.now_ms());
    assert!(step1.error.is_none() && step1.stopped_on_request);
    assert_eq!(
        (r.resource("a"), r.resource("b")),
        (Some(&Value::str("A1")), Some(&Value::str("b0")))
    );
    assert!(r.has_announced());
    let req1 = r.take_requests();
    assert_eq!(req1.len(), 1);
    assert!(
        req1[0].request.url.ends_with("/post/A1/b0"),
        "{}",
        req1[0].request.url
    );
    r.fulfill(req1[0].ticket, reply("P1")).unwrap();
    assert_eq!(r.resource("c"), Some(&Value::str("P1")));

    let step2 = r.advance_until_request(r.now_ms());
    assert!(step2.error.is_none() && step2.stopped_on_request);
    assert_eq!(r.resource("b"), Some(&Value::str("B1")));
    assert!(!r.has_announced());
    let req2 = r.take_requests();
    assert_eq!(req2.len(), 1);
    assert!(
        req2[0].request.url.ends_with("/post/A1/B1"),
        "{}",
        req2[0].request.url
    );
    r.fulfill(req2[0].ticket, reply("P2")).unwrap();
    assert_eq!(r.resource("c"), Some(&Value::str("P2")));
}

#[test]
fn answer_source_clears_race_timer_and_does_not_resurrect_superseded_request() {
    let source = "component App\n  state ticked = false\n  resource a = feed(\"a\") as shape string\n  action tick\n    ticked = true\n  task later mount\n    after(100, tick)\n  view\n    text a\n";
    let mut r = boot(
        contract::compile(source).unwrap(),
        Fixture {
            wake_ms: Some(500),
            race_resume: true,
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    let asked = ticket(&sent, "a");
    assert_eq!(r.data_timer_due_ms(), Some(500.0));
    let answer = r#"{"op":"prefer","faults":{"answerSource":"feed","value":"ok"}}"#;
    assert!(!crate::agent::handle(&r, answer).contains("error"));
    assert_eq!(r.data_timer_due_ms(), None);
    // The race's deadline passing before settlement does not resume it.
    assert!(!r.release_data_timers(500.0));
    assert!(r.take_requests().is_empty() && !r.is_module_work(asked));
    assert!(r.land_then().error.is_none());
    assert_eq!(r.resource("a"), Some(&Value::str("ok")));
    assert_eq!(r.slot("ticked"), Some(&Value::Bool(false)));
    assert_eq!(r.now_ms(), 0.0);
}

#[test]
fn answer_source_hides_superseded_streams_from_drop_and_queries() {
    let plan = compiled("  resource a = feed(\"a\") as shape string\n");
    let mut r = boot(
        plan,
        Fixture {
            stream: true,
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    let stream_ticket = ticket(&sent, "a");
    r.fulfill(
        stream_ticket,
        Outcome::Message(crate::Message {
            data: "v1".into(),
            id: "1".into(),
            ..Default::default()
        }),
    )
    .unwrap();
    assert!(r.is_open_stream(stream_ticket));
    assert_eq!(r.streams().len(), 1);
    assert_eq!(r.pending().len(), 1);

    let answer = r#"{"op":"prefer","faults":{"answerSource":"feed","value":"ok"}}"#;
    assert!(!crate::agent::handle(&r, answer).contains("error"));
    assert!(!r.is_open_stream(stream_ticket));
    assert!(r.streams().is_empty());
    assert!(r.pending().is_empty());
    let drop_req = r#"{"op":"prefer","faults":{"dropStream":"https://example.test/events"}}"#;
    let dropped = crate::agent::drop_stream(&mut r, drop_req)
        .expect("dropStream routed")
        .unwrap_err();
    assert!(dropped.contains("matched no open stream"), "{dropped}");

    assert!(r.land_then().error.is_none());
    assert_eq!(r.resource("a"), Some(&Value::str("ok")));
    assert!(r.streams().is_empty() && r.pending().is_empty());
}

#[test]
fn completed_post_between_answer_source_and_settlement_delivers_once() {
    let plan = compiled("  resource a = feed(\"a\") as shape string\n");
    let mut r = boot(
        plan,
        Fixture {
            post: true,
            keeps_post: true,
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    let post_ticket = ticket(&sent, "a");
    let answer = r#"{"op":"prefer","faults":{"answerSource":"feed","value":"scripted"}}"#;
    assert!(!crate::agent::handle(&r, answer).contains("error"));

    // The POST's reply lands before settlement: its source's continuation
    // has it once, and the resource does not publish it.
    r.fulfill(post_ticket, reply("from-post")).unwrap();
    assert_eq!(r.data().module_deliveries, 1);
    assert_eq!(r.resource("a"), Some(&Value::str("")));
    assert!(!r.has_pending() && r.pending().is_empty());

    assert!(r.land_then().error.is_none());
    assert_eq!(r.resource("a"), Some(&Value::str("scripted")));
    assert_eq!(r.data().module_deliveries, 1);
    assert!(!r.has_pending() && r.pending().is_empty());
}

#[test]
fn refused_scripted_answer_source_retires_superseded_ask_and_fails_resource() {
    let source = "component App\n  resource n = feed(\"n\") as shape number\n  derive ratio = 1 / (1 - n)\n  view\n    text `${ratio}`\n";
    let mut r = boot(
        contract::compile(source).unwrap(),
        Fixture {
            wake_ms: Some(500),
            race_resume: true,
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    let asked = ticket(&sent, "n");
    assert!(r.resources[0].pending);

    let bad = r#"{"op":"prefer","faults":{"answerSource":"feed","value":1}}"#;
    assert!(!crate::agent::handle(&r, bad).contains("error"));
    assert_eq!(r.data_timer_due_ms(), None);

    let settled = r.advance_until_request(r.now_ms());
    assert!(!r.is_poisoned());
    assert!(settled.error.is_none() && !settled.receipts.is_empty());
    assert!(!r.resources[0].pending);
    assert!(r.pending().is_empty() && r.in_flight().is_empty());
    assert_eq!(
        r.failed_resources().iter().map(|f| f.0).collect::<Vec<_>>(),
        ["n"]
    );
    // The retired request's race deadline resumes nothing.
    let later = r.advance_until_request(500.0);
    assert!(later.error.is_none());
    assert!(r.take_requests().is_empty() && r.pending().is_empty());
    // A late reply to the retired ticket is dropped.
    assert!(r.fulfill(asked, reply("0")).unwrap().is_none());
    assert!(!r.resources[0].pending);
    // A scripted answer its derive accepts recovers the resource.
    let good = r#"{"op":"prefer","faults":{"answerSource":"feed","value":2}}"#;
    assert!(!crate::agent::handle(&r, good).contains("error"));
    let recovered = r.advance_until_request(r.now_ms());
    assert!(recovered.error.is_none());
    assert_eq!(r.resource("n"), Some(&Value::Number(2.0)));
    assert!(r.failed_resources().is_empty() && !r.resources[0].pending && r.resources[0].current);
}

#[test]
fn scripted_source_answer_yields_needs_apply_before_due_change_action() {
    let source = "component App\n  state applied = 0\n  resource n = feed(\"n\") as shape number\n  action apply\n    applied = n\n  task react key=n\n    change(apply)\n  view\n    text `${n} ${applied}`\n";
    let mut r = boot(contract::compile(source).unwrap(), Fixture::default());
    let _ = r.take_requests();
    // The boot's change action.
    while r.advance_until_request(0.0).needs_apply {}
    assert_eq!(r.slot("applied"), Some(&Value::Number(0.0)));

    let answer = r#"{"op":"prefer","faults":{"answerSource":"feed","value":5}}"#;
    assert!(!crate::agent::handle(&r, answer).contains("error"));

    let first = r.advance_until_request(0.0);
    assert!(first.error.is_none());
    assert_eq!(first.receipts.len(), 1);
    assert!(first.needs_apply);
    assert_eq!(r.resource("n"), Some(&Value::Number(5.0)));
    assert_eq!(r.slot("applied"), Some(&Value::Number(0.0)));

    let second = r.advance_until_request(0.0);
    assert!(second.error.is_none());
    assert_eq!(second.receipts.len(), 1);
    assert_eq!(r.slot("applied"), Some(&Value::Number(5.0)));
}

#[test]
fn buffered_answer_source_sets_timer_due_to_now() {
    let source = "component App\n  state applied = 0\n  resource n = feed(\"n\") as shape number\n  action apply\n    applied = n\n  task react key=n\n    change(apply)\n  view\n    text `${n} ${applied}`\n";
    let mut r = boot(contract::compile(source).unwrap(), Fixture::default());
    let _ = r.take_requests();
    while r.advance_until_request(0.0).needs_apply {}
    assert_eq!(r.timer_due_ms(), None);

    let answer = r#"{"op":"prefer","faults":{"answerSource":"feed","value":5}}"#;
    assert!(!crate::agent::handle(&r, answer).contains("error"));
    assert_eq!(r.timer_due_ms(), Some(0.0));
}

#[test]
fn refused_scripted_answer_source_with_changed_args_fails_without_reasking() {
    let source = "component App\n  state id = \"1\"\n  state open = false\n  resource n = feed(id) as shape number\n  resource gated = feed(\"g\") when open as shape number\n  derive ratio = 1 / (1 - n)\n  derive gatedRatio = open ? 1 / (1 - gated) : 1\n  action next\n    id = \"2\"\n  action openGate\n    open = true\n  action noop\n    id = id\n  view\n    text `${ratio}:${gatedRatio}`\n";
    let mut r = boot(contract::compile(source).unwrap(), Fixture::default());
    let sent = r.take_requests();
    r.fulfill(ticket(&sent, "n"), reply("NUM:2")).unwrap();
    assert_eq!(r.resource("n"), Some(&Value::Number(2.0)));

    // Move `id` so `n`'s in-flight args (`["2"]`) differ from its standing `state.args` (`["1"]`),
    // and open the gated resource (whose standing `state.args` was empty `[]`).
    r.act("next", vec![]).unwrap();
    r.act("openGate", vec![]).unwrap();
    let _ = r.take_requests();

    let bad = r#"{"op":"prefer","faults":{"answerSource":"feed","value":1}}"#;
    assert!(!crate::agent::handle(&r, bad).contains("error"));
    let settled = r.advance_until_request(0.0);
    assert!(settled.error.is_none(), "{:?}", settled.error);
    assert!(!settled.receipts.is_empty());
    assert!(!r.resources[0].pending && !r.resources[1].pending);
    assert_eq!(r.failed_resources().len(), 2);
    // A subsequent commit must not re-ask either failed resource and trap.
    assert!(r.act("noop", vec![]).is_ok());
}

#[test]
fn scripted_answer_source_for_family_does_not_leak_reconciling_rows() {
    let source = "component App\n  state keys = [\"a\", \"b\"]\n  state boom = false\n  resource items = feed(x) for x in keys as shape number\n  resource watched = other(\"w\") as shape number\n  derive guard = boom ? 1 / (1 - watched) : 0\n  action dropB\n    keys = [\"a\"]\n  action armBoom\n    boom = true\n  view\n    text `${items.length}:${guard}`\n";
    let mut r = boot(
        contract::compile(source).unwrap(),
        Fixture {
            watch: Some("t"),
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    for q in sent {
        r.fulfill(q.ticket, reply("NUM:2")).unwrap();
    }
    // Leave a `gone` member row in `r.resources` before arming `answerSource`.
    r.act("dropB", vec![]).unwrap();
    assert!(r
        .resources
        .iter()
        .any(|row| row.member.as_ref().is_some_and(|m| m.gone)));

    let ok = r#"{"op":"prefer","faults":{"answerSource":"feed","value":3}}"#;
    assert!(!crate::agent::handle(&r, ok).contains("error"));
    assert!(r.land_then().error.is_none());
    assert!(
        r.reconciling.is_empty(),
        "reconciling leaked: {:?}",
        r.reconciling
    );

    // An unrelated refresh whose derive traps must return the refusal rather than failing `items`.
    r.act("armBoom", vec![]).unwrap();
    let watched_i = (0..r.resources.len())
        .find(|&i| r.plan.str(r.resource_row(i).name) == "watched")
        .unwrap();
    r.resources[watched_i].watching = vec!["unrelated".into()];
    r.faults()
        .answer_source("other", serde_json::json!(1))
        .unwrap();
    assert!(r.changed("unrelated").is_err());
    assert!(r.failed_resources().is_empty());
}

#[test]
fn reused_resource_clears_reconciling_after_scripted_answer_source() {
    let source = "component App\n  state boom = false\n  resource a = feed(\"a\") as shape number\n  resource watched = other(\"w\") as shape number\n  derive guard = boom ? 1 / (1 - watched) : 0\n  action armBoom\n    boom = true\n  view\n    text `${a}:${guard}`\n";
    let mut r = boot(contract::compile(source).unwrap(), Fixture::default());
    let sent = r.take_requests();
    for q in sent {
        r.fulfill(q.ticket, reply("NUM:2")).unwrap();
    }
    // Refused process arguments force `keeps_resource` to reuse `a` without asking.
    r.set_refused(vec![(Target::Resource(0), vec![Value::str("a")])]);
    let ok = r#"{"op":"prefer","faults":{"answerSource":"feed","value":3}}"#;
    assert!(!crate::agent::handle(&r, ok).contains("error"));
    assert!(r.land_then().error.is_none());
    assert!(
        r.reconciling.is_empty(),
        "reconciling leaked: {:?}",
        r.reconciling
    );

    r.act("armBoom", vec![]).unwrap();
    r.resources[1].watching = vec!["unrelated".into()];
    r.faults()
        .answer_source("other", serde_json::json!(1))
        .unwrap();
    assert!(r.changed("unrelated").is_err());
    assert!(r.failed_resources().is_empty());
}

#[test]
fn superseded_post_preserves_buffered_fixture_and_abort_ownership() {
    // 1. Two POSTs: one fixture buffered until 50 ms, the other delivered before settlement.
    let plan = compiled(
        "  resource a = feed(\"a\") as shape string\n  resource b = feed(\"b\") as shape string\n",
    );
    let mut r = boot(
        plan,
        Fixture {
            post: true,
            keeps_post: true,
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    let t_a = ticket(&sent, "a");
    let t_b = ticket(&sent, "b");
    r.delay_fetch_fixture(t_a, 0.0, 50, None);
    assert!(r.fulfill(t_a, reply("from-a")).unwrap().is_none());

    let answer = r#"{"op":"prefer","faults":{"answerSource":"feed","value":"scripted"}}"#;
    assert!(!crate::agent::handle(&r, answer).contains("error"));
    // Deliver `b` before settlement: `a`'s buffered fixture must survive.
    r.fulfill(t_b, reply("from-b")).unwrap();
    assert_eq!(r.data().module_deliveries, 1);

    assert!(r.land_then().error.is_none());
    assert_eq!(r.resource("a"), Some(&Value::str("scripted")));
    assert_eq!(r.resource("b"), Some(&Value::str("scripted")));
    assert_eq!(r.data_timer_due_ms(), Some(50.0));
    assert!(
        !r.has_pending() && r.in_flight().is_empty(),
        "buffered module-work fixture must wait on virtual time, not I/O: {:?}",
        r.in_flight()
    );
    assert!(
        r.data_timer_waits()
            .iter()
            .any(|(name, t, due)| name == crate::runner::module_work::NAME
                && *t == t_a
                && *due == 50.0),
        "buffered module-work fixture must appear in data_timer_waits: {:?}",
        r.data_timer_waits()
    );
    let pending_state: serde_json::Value =
        serde_json::from_str(&crate::agent::handle(&r, r#"{"op":"state"}"#)).unwrap();
    assert_eq!(pending_state["pending"][0]["ticket"], t_a);
    assert_eq!(pending_state["pending"][0]["timer"], 50);

    let later = r.advance_timed(50.0);
    assert!(later.error.is_none());
    assert_eq!(r.data().module_deliveries, 2);
    assert!(!r.has_pending() && r.pending().is_empty() && r.data_timer_waits().is_empty());

    // 2. Superseded POST aborted before settlement delivers the abort once without stranding.
    let mut r = boot(
        compiled("  resource a = feed(\"a\") as shape string\n"),
        Fixture {
            post: true,
            keeps_post: true,
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    let t = ticket(&sent, "a");
    let fetch = sent[0].request.fetch.unwrap();
    assert!(!crate::agent::handle(&r, answer).contains("error"));
    r.data().aborted.push(fetch);
    r.collect_aborts();
    let (aborted_ticket, outcome) = r
        .take_aborted_answer()
        .expect("superseded POST abort must still be answered");
    assert_eq!(aborted_ticket, t);
    r.fulfill(aborted_ticket, outcome).unwrap();
    assert_eq!(r.data().module_deliveries, 1);
    assert!(r.land_then().error.is_none());
    assert_eq!(r.resource("a"), Some(&Value::str("scripted")));
    assert_eq!(r.data().module_deliveries, 1);
    assert!(!r.has_pending() && r.pending().is_empty());
}

#[test]
fn early_superseded_post_delivery_keeps_target_stable_until_settlement() {
    // 1. Changed arguments: early POST delivery must not re-ask before settlement (valid and trapping).
    let source = "component App\n  state id = \"1\"\n  resource n = feed(id) as shape number\n  derive ratio = 1 / (1 - n)\n  action next\n    id = \"2\"\n  action noop\n    id = id\n  view\n    text `${ratio}`\n";
    for (scripted, traps) in [(5, false), (1, true)] {
        let mut r = boot(
            contract::compile(source).unwrap(),
            Fixture {
                post: true,
                keeps_post: true,
                ..Default::default()
            },
        );
        let sent = r.take_requests();
        r.fulfill(ticket(&sent, "n"), reply("NUM:2")).unwrap();
        r.act("next", vec![]).unwrap();
        let sent2 = r.take_requests();
        let post_ticket = ticket(&sent2, "n");
        let answer =
            format!(r#"{{"op":"prefer","faults":{{"answerSource":"feed","value":{scripted}}}}}"#);
        assert!(!crate::agent::handle(&r, &answer).contains("error"));

        // Early delivery must succeed without prematurely publishing or trapping on the scripted answer.
        r.fulfill(post_ticket, reply("NUM:9")).unwrap();
        assert_eq!(r.data().module_deliveries, 1);
        assert_eq!(r.resource("n"), Some(&Value::Number(2.0)));
        assert!(r.resources[0].pending);

        let settled = r.land_then();
        assert!(settled.error.is_none(), "{:?}", settled.error);
        if traps {
            assert_eq!(r.failed_resources().len(), 1);
        } else {
            assert_eq!(r.resource("n"), Some(&Value::Number(5.0)));
        }
        assert!(!r.resources[0].pending && !r.has_pending());
    }

    // 2. Placeholder resource: an intervening commit before `land_then` must not prematurely re-ask.
    let source = "component App\n  state count = 0\n  resource a = feed(\"a\") as shape string\n  action bump\n    count = count + 1\n  view\n    text `${a}:${count}`\n";
    let mut r = boot(
        contract::compile(source).unwrap(),
        Fixture {
            post: true,
            keeps_post: true,
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    let post_ticket = ticket(&sent, "a");
    let answer = r#"{"op":"prefer","faults":{"answerSource":"feed","value":"scripted"}}"#;
    assert!(!crate::agent::handle(&r, answer).contains("error"));
    r.fulfill(post_ticket, reply("from-post")).unwrap();
    assert!(r.resources[0].pending);
    r.act("bump", vec![]).unwrap();
    assert_eq!(r.resource("a"), Some(&Value::str("")));
    assert!(r.resources[0].pending);
    assert!(r.land_then().error.is_none());
    assert_eq!(r.resource("a"), Some(&Value::str("scripted")));
    assert!(!r.resources[0].pending);
}

#[test]
fn answer_source_retires_request_backed_device_holds() {
    let plan = compiled("  resource a = feed(\"a\") as shape string\n");
    let mut r = boot(
        plan,
        Fixture {
            auth: true,
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    assert_eq!(sent.len(), 1);
    let auth_ticket = sent[0].ticket;
    assert!(matches!(
        crate::auth::arm_with_fixture(
            &mut r,
            &sent[0],
            true,
            crate::auth::Browser::Native,
            None,
            None
        ),
        crate::auth::Arm::Held
    ));
    let before: serde_json::Value =
        serde_json::from_str(&crate::agent::handle(&r, r#"{"op":"state"}"#)).unwrap();
    assert_eq!(before["pending"][0]["device"]["capability"], "auth");

    let answer = r#"{"op":"prefer","faults":{"answerSource":"feed","value":"signed-in"}}"#;
    assert!(!crate::agent::handle(&r, answer).contains("error"));

    let state: serde_json::Value =
        serde_json::from_str(&crate::agent::handle(&r, r#"{"op":"state"}"#)).unwrap();
    assert_eq!(state["pending"], serde_json::json!([]));
    let holds: serde_json::Value =
        serde_json::from_str(&crate::agent::handle(&r, r#"{"op":"holds"}"#)).unwrap();
    assert_eq!(holds["holds"], serde_json::json!([]));
    assert_eq!(holds["tickets"], serde_json::json!([]));

    let cancel = format!(r#"{{"op":"tap","ticket":{auth_ticket},"choice":"cancel"}}"#);
    let (reply_json, consumed) = crate::agent::answer(&mut r, &cancel).unwrap();
    assert!(consumed.is_none(), "{reply_json}");
    assert!(reply_json.contains("not pending"), "{reply_json}");

    assert!(r.land_then().error.is_none());
    assert_eq!(r.resource("a"), Some(&Value::str("signed-in")));
    assert!(r.device_holds().is_empty());
}

#[test]
fn scripted_answer_source_child_component_and_sleeping_resource() {
    // 1. Child component template row (and destroyed owned instance) must not leak `reconciling`.
    let source = "component App\n  state show = true\n  state boom = false\n  resource watched = other(\"w\") as shape number\n  derive guard = boom ? 1 / (1 - watched) : 0\n  action hide\n    show = false\n  action armBoom\n    boom = true\n  view\n    column\n      if show\n        Child()\n      text `${guard}`\n\ncomponent Child\n  resource item = feed(\"c\") as shape number\n  view\n    text `${item}`\n";
    let mut r = boot(contract::compile(source).unwrap(), Fixture::default());
    for q in r.take_requests() {
        r.fulfill(q.ticket, reply("NUM:2")).unwrap();
    }
    let ok = r#"{"op":"prefer","faults":{"answerSource":"feed","value":3}}"#;
    assert!(!crate::agent::handle(&r, ok).contains("error"));
    assert!(r.land_then().error.is_none());
    assert!(
        r.reconciling.is_empty(),
        "mounted child leaked reconciling: {:?}",
        r.reconciling
    );

    r.act("armBoom", vec![]).unwrap();
    let watched_i = (0..r.resources.len())
        .find(|&i| r.plan.str(r.resource_row(i).name) == "watched")
        .unwrap();
    r.resources[watched_i].watching = vec!["unrelated".into()];
    r.faults()
        .answer_source("other", serde_json::json!(1))
        .unwrap();
    assert!(r.changed("unrelated").is_err());
    assert!(r.failed_resources().is_empty());

    // Destroy the child instance so an `owned.gone` row exists too.
    r.act("hide", vec![]).unwrap();
    let ok2 = r#"{"op":"prefer","faults":{"answerSource":"feed","value":4}}"#;
    assert!(!crate::agent::handle(&r, ok2).contains("error"));
    assert!(r.land_then().error.is_none());
    assert!(
        r.reconciling.is_empty(),
        "unmounted child leaked reconciling: {:?}",
        r.reconciling
    );
    assert!(r.changed("unrelated").is_err());
    assert!(r.failed_resources().is_empty());

    // 2. A sleeping resource (`when` gate closed) must not be marked failed when an open reader traps.
    let gated = "component App\n  state open = false\n  resource a = feed(\"a\") as shape number\n  resource sleepy = feed(\"s\") when open as shape number else empty()\n  derive ratio = 1 / (1 - a)\n  view\n    text `${ratio}:${sleepy}`\n";
    let mut r = boot(contract::compile(gated).unwrap(), Fixture::default());
    let sent = r.take_requests();
    assert_eq!(sent.len(), 1);
    r.fulfill(ticket(&sent, "a"), reply("NUM:2")).unwrap();
    assert!(r.resources[1].state.as_ref().is_some_and(|s| s.asleep));

    let trap = r#"{"op":"prefer","faults":{"answerSource":"feed","value":1}}"#;
    assert!(!crate::agent::handle(&r, trap).contains("error"));
    let settled = r.land_then();
    assert!(settled.error.is_none(), "{:?}", settled.error);
    let failed: Vec<&str> = r.failed_resources().iter().map(|(n, _)| *n).collect();
    assert_eq!(failed, vec!["a"]);
}

#[test]
fn scripted_answer_source_keeps_retained_resource_ticket_live() {
    // 1. `args_refused` already present before `answerSource`: `supersede_source` skips it.
    let plan = compiled("  resource a = feed(\"a\") as shape string\n");
    let mut r = boot(plan.clone(), Fixture::default());
    let sent = r.take_requests();
    let t = ticket(&sent, "a");
    r.set_refused(vec![(Target::Resource(0), vec![Value::str("a")])]);

    let answer = r#"{"op":"prefer","faults":{"answerSource":"feed","value":"scripted"}}"#;
    assert!(!crate::agent::handle(&r, answer).contains("error"));
    assert!(r.holds(t) && r.has_pending());
    assert!(r.land_then().error.is_none());
    assert!(r.holds(t) && r.has_pending());
    assert!(r.pending().iter().any(|(_, id)| *id == t));
    assert!(r.fulfill(t, reply("from-net")).unwrap().is_some());
    assert_eq!(r.resource("a"), Some(&Value::str("from-net")));
    assert!(!r.resources[0].pending);

    // 2. `args_refused` recorded after `answerSource` but before settlement: settlement reuses
    // `states[0]` and retains `t`, which must be unsuperseded once the refresh settles.
    let mut r = boot(plan, Fixture::default());
    let sent = r.take_requests();
    let t = ticket(&sent, "a");
    assert!(!crate::agent::handle(&r, answer).contains("error"));
    r.set_refused(vec![(Target::Resource(0), vec![Value::str("a")])]);
    assert!(r.land_then().error.is_none());
    assert!(r.holds(t) && r.has_pending());
    assert!(r.pending().iter().any(|(_, id)| *id == t));
    assert!(r.fulfill(t, reply("late-net")).unwrap().is_some());
    assert_eq!(r.resource("a"), Some(&Value::str("late-net")));
    assert!(!r.resources[0].pending);

    // 3. Running child stream whose re-ask origin is non-App (`CallOrigin::Tool`):
    // `keeps_resource` keeps the child running across `answerSource` + `land_then`,
    // and its stream ticket remains live and receives messages.
    let child_plan = contract::compile(
        "component App\n  resource a = feed(\"a\") as shape string\n  action flip\n    refresh a\n  view\n    text `${a}`\n",
    )
    .unwrap();
    let mut r = boot(
        child_plan,
        Fixture {
            stream: true,
            ..Default::default()
        },
    );
    let _ = r.take_requests();
    r.act_from(crate::CallOrigin::Tool, "flip", vec![]).unwrap();
    let sent = r.take_requests();
    let t = ticket(&sent, "a");
    let mut child_req = Request::post_json(crate::PROCESS_URL, r#"{"op":"spawn","program":"cat"}"#);
    child_req.stream = true;
    r.note_child(t, Target::Resource(0), &child_req);
    assert!(!crate::agent::handle(&r, answer).contains("error"));
    assert!(r.holds(t) && r.streams().iter().any(|(_, id, _)| *id == t));
    assert!(r.land_then().error.is_none());
    assert!(r.holds(t) && r.streams().iter().any(|(_, id, _)| *id == t));
    let msg = Outcome::Message(crate::Message {
        data: "child-out".into(),
        id: "1".into(),
        ..Default::default()
    });
    assert!(r.fulfill(t, msg).unwrap().is_some());
    assert_eq!(r.resource("a"), Some(&Value::str("child-out")));
    assert!(!r.resources[0].pending);
}

#[test]
fn superseded_post_holds_replacement_until_settlement_decides() {
    let plan = compiled("  resource a = feed(\"a\") as shape string\n");
    let answer = r#"{"op":"prefer","faults":{"answerSource":"feed","value":"scripted"}}"#;
    // A superseded GET has no effects and does not hold replacement.
    let mut r = boot(plan.clone(), Fixture::default());
    let _ = r.take_requests();
    assert!(!crate::agent::handle(&r, answer).contains("error"));
    assert!(!r.has_pending() && !r.has_replacement_pending() && !r.holds_replacement());

    // A superseded POST with effects holds replacement while settlement decides
    // whether its source retains it as module work, while clocks stay unblocked.
    for keeps_post in [false, true] {
        let mut r = boot(
            plan.clone(),
            Fixture {
                post: true,
                keeps_post,
                ..Default::default()
            },
        );
        let t = ticket(&r.take_requests(), "a");
        assert!(r.has_pending() && r.has_replacement_pending() && r.holds_replacement());

        assert!(!crate::agent::handle(&r, answer).contains("error"));
        assert!(r.holds(t));
        assert!(!r.has_pending(), "keeps_post={keeps_post}");
        assert!(
            r.has_replacement_pending() && r.holds_replacement(),
            "keeps_post={keeps_post}"
        );

        assert!(r.land_then().error.is_none());
        assert_eq!(r.resource("a"), Some(&Value::str("scripted")));
        if keeps_post {
            assert!(r.holds(t) && r.has_pending() && r.has_replacement_pending());
            assert!(r.holds_replacement());
            r.fulfill(t, reply("done")).unwrap();
            assert!(!r.holds(t) && !r.has_pending() && !r.has_replacement_pending());
            assert!(!r.holds_replacement());
        } else {
            assert!(!r.holds(t) && !r.has_pending() && !r.has_replacement_pending());
            assert!(!r.holds_replacement());
        }
    }
}
