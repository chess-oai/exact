use super::super::faults::Faults;
use super::super::*;
use crate::failure::FailureCode;
use crate::{
    Answer, Completion, DataError, FailureKind, Message, Outcome, Request, ResourceChange,
    Response, Store,
};
use exact_kernel::{Kernel, NodeType};
use exact_plan::{
    asm::Asm, builder::PlanBuilder, BindingKind, BindingsRow, Opcode, RegionKind, TypeKind, Value,
};
use std::sync::{Arc, Mutex};

#[path = "kept_diff_tests.rs"]
mod diff;
#[path = "kept_now_tests.rs"]
mod now_tests;

/// Each source answers later with a GET of `/<source>/<args>` and parses a body
/// as a string, or as an option (`NONE`, `SOME:<s>`), `BAD_SHAPE` as a number,
/// or `OVERRUN` as a turn over its budget; `feed` answers at once while `now` or
/// `fail_now` is set and watches `watch_topic` when set. `post_get` POSTs then
/// GETs on `NEXT:<id>`, and takes its first failed turn while `recover` is set
/// as `NEXT:retry`; `stream` and `upload` stream. `observe` answers at once
/// and records its joined arguments in `observed`. `cache` and `peek` read
/// `token` when asked, and `cache` writes it when answered, as does a body
/// ending in `!`. `open` answers at once whether `token` is unwritten; once it
/// is written, it refuses its commit while `refuse` is set. `in_flight` counts
/// what it last heard is in flight.
#[derive(Default, Clone)]
struct Fixture {
    now: bool,
    fail_now: bool,
    refuse: bool,
    wake_ms: Option<u64>,
    in_flight: Option<usize>,
    watch_topic: Option<&'static str>,
    catch_timeout: bool,
    recover: bool,
    held_source: Option<&'static str>,
    overlay_writes: bool,
    timer_fired: usize,
    observed: Vec<String>,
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
            "observe" => {
                let snap = args
                    .iter()
                    .map(|v| v.as_str().unwrap_or(""))
                    .collect::<Vec<_>>()
                    .join("|");
                self.observed.push(snap.clone());
                return Ok(Answer::Now(Value::str(&snap)));
            }
            "feed" if self.now => return Ok(Answer::Now(Value::str("now"))),
            "feed" if self.fail_now => return Err(failed(FailureCode::Error, "down".into())),
            "feed" => {
                if let Some(topic) = self.watch_topic {
                    store.observe_topic(topic);
                }
            }
            _ => {}
        }
        let arg = match args {
            [] => String::new(),
            [one] => one.as_str().unwrap_or("").to_owned(),
            many => many
                .iter()
                .map(|v| v.as_str().unwrap_or(""))
                .collect::<Vec<_>>()
                .join("/"),
        };
        let mut request = match source {
            "post_get" => Request::post_json(&format!("https://example.test/post_get/{arg}"), "{}"),
            "stream" => {
                return Ok(Answer::stream(Request::get(&format!(
                    "https://example.test/stream/{arg}"
                ))))
            }
            "upload" => {
                return Ok(Answer::stream(
                    Request::post_json(&format!("https://example.test/upload/{arg}"), "{}")
                        .upload_progress(),
                ))
            }
            _ => Request::get(&format!("https://example.test/{source}/{arg}")),
        };
        if self.held_source == Some(source) {
            request.held = true;
        } else {
            request.wake_ms = self.wake_ms;
        }
        Ok(Answer::Later(request))
    }

    fn grants(&self) -> &str {
        "secret.keep token\n"
    }

    fn parse(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
        o: Outcome,
    ) -> Result<Answer, DataError> {
        let body = match o {
            Outcome::Message(m) => return Ok(Answer::Now(Value::str(&m.data))),
            Outcome::Failed {
                kind: FailureKind::Timeout,
                ..
            } if self.catch_timeout => return Ok(Answer::Now(Value::str("caught-timeout"))),
            Outcome::Failed { .. } if source == "post_get" && std::mem::take(&mut self.recover) => {
                "NEXT:retry".to_owned()
            }
            Outcome::Response(r) if r.body == b"OVERRUN" => {
                return Err(DataError::Overrun("over its budget".into()))
            }
            Outcome::Response(r) => String::from_utf8(r.body).unwrap(),
            Outcome::Failed { kind, message } => {
                return Err(failed(FailureCode::of_kind(kind), message))
            }
            other => panic!("unexpected outcome {other:?}"),
        };
        if let ("post_get", Some(next)) = (source, body.strip_prefix("NEXT:")) {
            return Ok(Answer::Later(Request::get(&format!(
                "https://example.test/post_get/get/{next}"
            ))));
        }
        if body == "BAD_SHAPE" {
            return Ok(Answer::Now(Value::Number(42.0)));
        }
        if source == "cache" || body.ends_with('!') {
            store.set("token", "written")?;
        }
        Ok(Answer::Now(
            match (body.as_str(), body.strip_prefix("SOME:")) {
                ("NONE", _) => Value::NONE,
                (_, Some(s)) => Value::some(Value::str(s)),
                _ => Value::str(&body),
            },
        ))
    }

    fn overlay(
        &mut self,
        source: &str,
        _: &[Value],
        answer: &Value,
        writes: &[crate::Write<'_>],
    ) -> Result<Option<crate::Overlaid>, DataError> {
        if !self.overlay_writes || source != "feed" {
            return Ok(None);
        }
        let mut shown = answer.as_str().unwrap_or("").to_owned();
        for w in writes.iter().filter(|w| !w.answered) {
            let label = w
                .reply
                .and_then(Value::as_str)
                .or_else(|| w.args.first().and_then(Value::as_str))
                .unwrap_or("w");
            shown.push('+');
            shown.push_str(label);
        }
        Ok(Some(crate::Overlaid {
            value: Value::str(&shown),
            keep: Vec::new(),
        }))
    }

    fn timer_before_reply(
        &mut self,
        _: &Store,
        _: crate::InFlight<'_>,
        _: Option<u64>,
    ) -> Option<(u64, Request)> {
        self.timer_fired += 1;
        Some((99, Request::get("https://example.test/raced")))
    }

    fn forgotten(&mut self, _: &Store, in_flight: &[crate::InFlight<'_>]) {
        self.in_flight = Some(in_flight.len());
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
    Runner::boot(
        plan,
        fixture,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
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

#[test]
fn a_reply_brings_a_kept_result_on_either_entry_and_no_clock_waits_on_it() {
    let mut r = boot(
        compiled("  resource a = feed(\"a\") as shape string\n  resource b = feed(\"b\") as shape string\n  resource o = other(\"o\") as shape string\n"),
        Fixture::default(),
    );
    let sent = r.take_requests();
    r.faults().hold_source("feed").unwrap();
    // Requests still in transport are waited on, held or not.
    assert_eq!(r.in_flight().len(), 3);
    r.fulfill(ticket(&sent, "a"), reply("A")).unwrap();
    let b = sent.iter().find(|q| q.target == "b").unwrap();
    let completion = Completion::Reply {
        outcome: reply("B"),
        timing: None,
    };
    r.deliver(b.completion.as_ref().unwrap().take().unwrap(), completion)
        .unwrap();
    // Another source's reply commits around the kept results and asks nothing again.
    r.fulfill(ticket(&sent, "o"), reply("O")).unwrap();
    assert!(r.take_requests().is_empty());
    assert_eq!(r.resource("o"), Some(&Value::str("O")));
    for (i, name) in ["a", "b"].into_iter().enumerate() {
        assert_eq!(r.resource(name), Some(&Value::str("")));
        assert!(r.resources[i].pending && !r.resources[i].current);
    }
    assert!(!r.has_pending() && r.in_flight().is_empty() && r.held_requests().is_empty());
    let kept = r.kept_requests();
    let state = crate::agent::handle(&r, r#"{"op":"state"}"#);
    for (name, ticket) in &kept {
        assert!(state.contains(&format!(
            r#"{{"name":"{name}","ticket":{ticket},"hold":"source"}}"#
        )));
    }
    assert!(!state.contains(r#""held":true"#), "{state}");
    // Neither the sent ticket nor the kept one takes a reply.
    assert!(r
        .fulfill(ticket(&sent, "a"), reply("late"))
        .unwrap()
        .is_none());
    assert!(r.fulfill(kept[0].1, reply("forged")).unwrap().is_none());
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 2);
    assert_eq!(
        (r.resource("a"), r.resource("b")),
        (Some(&Value::str("A")), Some(&Value::str("B")))
    );
    assert!(!r.resources[0].pending && r.resources[0].current && r.kept_requests().is_empty());
    let again = r.release_source("feed").unwrap_err();
    assert_eq!(again, "release source feed: no hold is armed for feed");

    // A failure is kept the same way, and fails its resource at release.
    r.faults().hold_source("feed").unwrap();
    r.act("redo", vec![]).unwrap();
    let failed = Outcome::Failed {
        kind: FailureKind::Network,
        message: "offline".into(),
    };
    let asked = r.take_requests()[0].ticket;
    r.fulfill(asked, failed.clone()).unwrap();
    assert!(r.resources[0].pending && r.failed_resources().is_empty());
    // The source hears that the request has ended.
    assert_eq!(r.data().in_flight, Some(0));
    assert!(r.release_source("feed").unwrap().error.is_none());
    assert!(!r.resources[0].pending && r.failed_resources() == [("a", "offline")]);

    // So is the failure that ends an overrun's re-ask wait, and no re-ask is due.
    r.faults().hold_source("feed").unwrap();
    r.act("redo", vec![]).unwrap();
    let asked = r.take_requests()[0].ticket;
    r.fulfill(asked, reply("OVERRUN")).unwrap();
    assert!(r.reask_due_ms().is_some());
    r.fulfill(r.pending()[0].1, failed).unwrap();
    assert!(r.reask_due_ms().is_none() && r.kept_requests().len() == 1);
    assert!(r.release_source("feed").unwrap().error.is_none());
    assert!(!r.resources[0].pending && r.failed_resources() == [("a", "offline")]);

    // A kept result is no longer work of the invocation that asked it, as a
    // wake's or a tool call's: its request has ended.
    r.faults().hold_source("feed").unwrap();
    r.as_cause(provenance::Cause::call(false, 7), |r| {
        r.act_named("redo", vec![])
    })
    .unwrap();
    let asked = r.take_requests()[0].ticket;
    assert!(r.invocation_owns(7));
    r.fulfill(asked, reply("A")).unwrap();
    assert!(!r.invocation_owns(7) && r.kept_requests().len() == 1);
    r.release_source("feed").unwrap();

    // A failure given at once is kept pending until release, like a failed reply.
    r.faults().hold_source("feed").unwrap();
    r.data().fail_now = true;
    r.act("redo", vec![]).unwrap();
    assert!(
        r.resources[0].pending && r.failed_resources().is_empty() && r.kept_requests().len() == 1
    );
    assert!(r.release_source("feed").unwrap().error.is_none());
    assert!(!r.resources[0].pending && r.failed_resources() == [("a", "down")]);
}

#[test]
fn release_publishes_in_the_order_results_became_ready_and_one_source_at_a_time() {
    // `second` reads `a`, so publishing `a` first would retire `second` unpublished.
    let mut r = boot(
        compiled("  resource a = feed(\"1\") as shape string\n  resource second = feed(a) as shape string\n  resource o = other(\"o\") as shape string\n"),
        Fixture { wake_ms: Some(500), ..Default::default() },
    );
    let sent = r.take_requests();
    r.faults().hold_source("feed").unwrap();
    r.faults().hold_source("other").unwrap();
    assert_eq!(r.data_timer_due_ms(), Some(500.0));
    for (target, body) in [("o", "O"), ("second", "S"), ("a", "F")] {
        r.fulfill(ticket(&sent, target), reply(body)).unwrap();
    }
    // A kept result's request has ended, and its race timer with it.
    assert_eq!(r.data_timer_due_ms(), None);
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 2);
    assert_eq!(
        (r.resource("a"), r.resource("second")),
        (Some(&Value::str("F")), Some(&Value::str("S")))
    );
    // `a`'s value changed `second`'s arguments: it is asked again, unheld.
    let asked = r.take_requests();
    assert!(asked.len() == 1 && asked[0].request.url.ends_with("/feed/F"));
    assert_eq!(r.resource("o"), Some(&Value::str("")));
    assert!(r.release_source("other").unwrap().receipts.len() == 1);
    assert_eq!(r.resource("o"), Some(&Value::str("O")));
}

#[test]
fn a_kept_results_turn_settles_what_it_wrote_and_the_result_stands_until_release() {
    let mut r = boot(
        compiled("  resource a = cache(\"a\") as shape string\n  resource p = peek(\"p\") as shape string\n  resource o = other(\"o\") as shape string\n"),
        Fixture::default(),
    );
    let sent = r.take_requests();
    r.fulfill(ticket(&sent, "p"), reply("P")).unwrap();
    r.faults().hold_source("cache").unwrap();
    // `a`'s turn wrote the store it and `p` read: `p` is asked again in that commit.
    r.fulfill(ticket(&sent, "a"), reply("A")).unwrap();
    let asked = r.take_requests();
    assert!(asked.len() == 1 && asked[0].target == "p");
    // `o`'s commit settles `a` against what its own turn wrote.
    r.fulfill(ticket(&sent, "o"), reply("O")).unwrap();
    assert!(r.take_requests().is_empty() && r.kept_requests().len() == 1);
    assert_eq!(r.release_source("cache").unwrap().receipts.len(), 1);
    assert_eq!(r.resource("a"), Some(&Value::str("A")));
    assert!(r.take_requests().is_empty());
}

/// Resources `a` and `b` of `feed`, `some("init")` until answered, and an
/// action `go` that refreshes both; `a` while `open`. `unwrap(a)` is read by a
/// derive, whose trap refuses a commit, or by a `when` region, whose trap
/// poisons the runner; with the region, `b` is asked only while `a != none`.
/// A module row links the modules, so a reply's handles are watched.
fn trapping(poisons: bool) -> Plan {
    trapping_plan(poisons, false)
}

fn trapping_plan(poisons: bool, gate_refusal: bool) -> Plan {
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
    if gate_refusal {
        let ok = b.str("ok");
        let gate_init = b.constant(&Value::some(Value::str("ok")));
        let gate_ok = b.slot("gate_ok", option, gate_init);
        let mut gate_code = Asm::new();
        gate_code
            .load_slot(gate_ok)
            .simple(Opcode::Unwrap)
            .str(ok)
            .simple(Opcode::Eq);
        let gate_code = b.code(gate_code);
        let noop = b.constant(&Value::Unit);
        let noop_act = b.action("noop", &[], &[], noop);
        let timer = b.timer(1000, noop_act, true);
        b.set_timer_name(timer, "gate_check");
        b.set_timer_gate(timer, Some(gate_code), None);
        let mut fail = Asm::new();
        fail.refresh(first)
            .refresh(second)
            .simple(Opcode::None)
            .store_slot(gate_ok);
        let fail = b.code(fail);
        b.action("go_refuse_gate", &[], &[gate_ok], fail);
    }
    b.finish().unwrap()
}

/// The handle ids the implementation is told to dispose of.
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

/// `go`, then the replies to `a` and `b`, each carrying handle `<target><n>`.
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
fn a_kept_replys_handles_are_disposed_of_when_it_is_let_go_and_delivered_when_published() {
    let mut r = boot(trapping(false), Fixture::default());
    let disposed = disposals(&r);
    r.faults().hold_source("feed").unwrap();
    answer_both(&mut r, ("SOME:a", "SOME:b"), 0);
    assert!(disposed.lock().unwrap().is_empty());
    // Refreshed, the kept results are let go unpublished, and their handles
    // with them once that commit stands.
    r.act("go", vec![]).unwrap();
    assert_eq!(*disposed.lock().unwrap(), ["a0", "b0"]);
    assert_eq!(r.take_requests().len(), 2);
    answer_both(&mut r, ("SOME:a", "SOME:b"), 1);
    assert_eq!(r.release_source("feed").unwrap().receipts.len(), 2);
    assert_eq!(*disposed.lock().unwrap(), ["a0", "b0"]);
    assert_eq!(r.resource("a"), Some(&Value::some(Value::str("a"))));
    // A turn that closes its own resource's gate lets its result go in the
    // commit that keeps it, and the reply's handles with it.
    r.faults().hold_source("feed").unwrap();
    answer_both(&mut r, ("SOME:a!", "SOME:b"), 2);
    assert_eq!(*disposed.lock().unwrap(), ["a0", "b0", "a2"]);
    assert_eq!(r.kept_requests().len(), 1);
}

#[test]
fn a_turn_whose_write_refuses_its_commit_is_kept_and_counted_once_as_a_failure() {
    let fixture = Fixture {
        refuse: true,
        ..Default::default()
    };
    let mut r = boot(trapping(false), fixture);
    let disposed = disposals(&r);
    r.faults().hold_source("feed").unwrap();
    answer_both(&mut r, ("SOME:a!", "SOME:b"), 0);
    assert_eq!(*disposed.lock().unwrap(), ["a0"]);
    let faults = r.faults().json();
    assert!(faults.contains(r#""hits":2"#), "{faults}");
    assert!(r.release_source("feed").unwrap().error.is_none());
    assert!(r.failed_resources().len() == 1 && r.failed_resources()[0].0 == "a");
    assert_eq!(r.resource("b"), Some(&Value::some(Value::str("b"))));
}

#[test]
fn a_refused_first_publication_fails_its_resource_and_a_poisoning_one_ends_the_release() {
    for poisons in [false, true] {
        let mut r = boot(trapping(poisons), Fixture::default());
        let disposed = disposals(&r);
        r.faults().hold_source("feed").unwrap();
        answer_both(&mut r, ("NONE", "SOME:ok"), 0);
        let released = r.release_source("feed").unwrap();
        assert!(r.pending().is_empty() && r.kept_requests().is_empty());
        if poisons {
            // Poison disposes of the handles kept with `b`, which the
            // poisoning commit let go first, then the refused publication's.
            assert_eq!(*disposed.lock().unwrap(), ["b0", "a0"]);
            assert!(r.is_poisoned() && released.error.is_some());
            assert_eq!(r.resource("b"), Some(&Value::some(Value::str("init"))));
        } else {
            // The refused publication's handles.
            assert_eq!(*disposed.lock().unwrap(), ["a0"]);
            assert!(!r.is_poisoned() && released.error.is_none() && released.receipts.len() == 2);
            assert_eq!(
                r.failed_resources().iter().map(|f| f.0).collect::<Vec<_>>(),
                ["a"]
            );
            assert_eq!(r.resource("b"), Some(&Value::some(Value::str("ok"))));
        }
    }
}

#[test]
fn a_replaced_runner_disposes_of_its_kept_handles_and_its_replacement_holds() {
    let mut r = boot(trapping(false), Fixture::default());
    let disposed = disposals(&r);
    r.faults().hold_source("feed").unwrap();
    answer_both(&mut r, ("SOME:a", "SOME:b"), 0);
    let carried = r.carry();
    let next = Runner::boot_carrying(
        trapping(false),
        Fixture::default(),
        Kernel::with_monospace(),
        &carried,
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(disposed.lock().unwrap().is_empty() && next.faults().source_held("feed"));
    drop(r);
    assert_eq!(*disposed.lock().unwrap(), ["a0", "b0"]);
}

#[test]
fn a_kept_result_is_no_invocations_work_and_publishes_unowned_under_its_origin() {
    let source = "component App\n  resource a = feed(\"a\") as shape string\n  resource o = other(\"o\") as shape string\n  resource s = other(a) as shape string\n  tool both writes \"Refresh a and o.\" = both\n  tool one writes \"Refresh a.\" = redo\n  action both\n    refresh a\n    refresh o\n  action redo\n    refresh a\n  view\n    text \"held\"\n";
    let mut r = boot(contract::compile(source).unwrap(), Fixture::default());
    for _ in 0..2 {
        for q in r.take_requests() {
            r.fulfill(q.ticket, reply(&q.target)).unwrap();
        }
    }
    assert!(r.take_requests().is_empty());
    r.faults().hold_source("feed").unwrap();
    let call = |r: &mut Runner<Fixture>, tool| {
        let how = crate::CallHow {
            door: "agent".into(),
            ..Default::default()
        };
        let id = r.call_tool(tool, "{}", how).unwrap();
        r.advance(r.now_ms()).unwrap();
        (id, r.take_requests())
    };
    // The app's refresh lets `a`'s kept result go while the call still waits
    // on `o`: the call is not superseded, and ends when `o` lands.
    let (both, sent) = call(&mut r, "both");
    r.fulfill(ticket(&sent, "a"), reply("A")).unwrap();
    assert!(r.invocation_owns(both));
    r.act("redo", vec![]).unwrap();
    let redone = r.take_requests();
    r.fulfill(ticket(&sent, "o"), reply("O")).unwrap();
    r.advance(r.now_ms()).unwrap();
    assert!(!r.journal().any(|l| l.contains("superseded")));
    assert!(r.journal().any(|l| l.contains("tool both ok applied")));
    // A call whose only request is kept ends; at release, what its result's
    // publication asks keeps the call's origin and is no invocation's.
    r.fulfill(ticket(&redone, "a"), reply("A")).unwrap();
    let (one, sent) = call(&mut r, "one");
    r.fulfill(ticket(&sent, "a"), reply("B")).unwrap();
    assert!(!r.invocation_owns(one) && r.kept_requests().len() == 1);
    r.advance(r.now_ms()).unwrap();
    assert!(r.journal().any(|l| l.contains("tool one ok applied")));
    r.release_source("feed").unwrap();
    let asked = r.take_requests();
    assert!(asked.len() == 1 && asked[0].request.url.ends_with("/other/B"));
    assert_eq!(asked[0].request.reach.origin, crate::CallOrigin::Tool);
    assert!(!r.invocation_owns(one));
}

fn tree_nodes(r: &Runner<Fixture>) -> serde_json::Value {
    let json: serde_json::Value =
        serde_json::from_str(&crate::agent::handle(r, r#"{"op":"tree"}"#)).unwrap();
    json["nodes"].clone()
}

fn tree_texts(r: &Runner<Fixture>) -> Vec<String> {
    tree_nodes(r)
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["type"] == "Text")
        .map(|n| n["props"]["text"].as_str().unwrap_or("").to_owned())
        .collect()
}

fn network_fail(message: &str) -> Outcome {
    Outcome::Failed {
        kind: FailureKind::Network,
        message: message.into(),
    }
}

fn hold_hits(r: &Runner<Fixture>, source: &str) -> u64 {
    let entries: serde_json::Value = serde_json::from_str(&r.faults().json()).unwrap();
    entries
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["family"] == "holdSource" && e["prefix"] == source)
        .unwrap()["hits"]
        .as_u64()
        .unwrap()
}

#[test]
fn source_and_topic_changes_while_kept_reask_at_release() {
    let source = r#"component App
  resource a = feed("a") as shape string
  action redo
    refresh a
  view
    column
      text a
      text (pending(a) ? "pending" : "ready")
      text (current(a) ? "current" : "stale")
      text (failed(a) ? "failed" : "ok")
"#;
    let mut r = boot(
        contract::compile(source).unwrap(),
        Fixture {
            watch_topic: Some("news"),
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    r.faults().hold_source("feed").unwrap();
    assert!(r
        .fulfill(ticket(&sent, "a"), reply("v1"))
        .unwrap()
        .is_some());
    assert_eq!(tree_texts(&r), ["", "pending", "stale", "ok"]);
    // Source change while kept marks the kept ask without sending a request.
    assert!(r.changed(ResourceChange::Source("feed")).unwrap().is_none());
    assert!(r.take_requests().is_empty());
    // Release publishes `v1` and asks again (answered later): `v1` is current
    // for the same argument while the re-ask is pending.
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 1);
    assert_eq!(tree_texts(&r), ["v1", "pending", "current", "ok"]);
    let reasked = r.take_requests();
    assert!(reasked.len() == 1 && reasked[0].target == "a" && reasked[0].forced);
    assert!(r.fulfill(reasked[0].ticket, reply("v2")).unwrap().is_some());
    assert!(r.take_requests().is_empty());
    assert_eq!(tree_texts(&r), ["v2", "ready", "current", "ok"]);

    // Hold armed after an answer changes nothing until the next ask, which keeps
    // the standing value pending; a watched-topic change re-asks at release, and
    // when that unheld re-ask answers at once only the new value shows.
    r.faults().hold_source("feed").unwrap();
    assert!(r.take_requests().is_empty() && r.kept_requests().is_empty());
    r.act("redo", vec![]).unwrap();
    let sent = r.take_requests();
    r.fulfill(ticket(&sent, "a"), reply("v3")).unwrap();
    assert_eq!(tree_texts(&r), ["v2", "pending", "current", "ok"]);
    assert!(r.changed(ResourceChange::Topic("news")).unwrap().is_none());
    assert!(r.take_requests().is_empty());
    r.data().now = true;
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 1);
    assert!(r.take_requests().is_empty());
    assert_eq!(tree_texts(&r), ["now", "ready", "current", "ok"]);

    // A kept failure without a source change fails `a` on release and emits no request.
    r.data().now = false;
    r.faults().hold_source("feed").unwrap();
    r.act("redo", vec![]).unwrap();
    let sent = r.take_requests();
    r.fulfill(ticket(&sent, "a"), network_fail("offline"))
        .unwrap();
    assert!(r.failed_resources().is_empty());
    assert_eq!(tree_texts(&r), ["now", "pending", "current", "ok"]);
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 1);
    assert!(r.take_requests().is_empty());
    assert_eq!(r.failed_resources(), [("a", "offline")]);
    assert_eq!(tree_texts(&r), ["now", "ready", "current", "failed"]);

    // A source change while a failure is kept logs the failure at release and
    // immediately issues a forced re-ask (clearing `failed(a)` while pending).
    r.faults().hold_source("feed").unwrap();
    r.act("redo", vec![]).unwrap();
    let sent = r.take_requests();
    let j0 = r.journal().count();
    r.fulfill(ticket(&sent, "a"), network_fail("offline-reask"))
        .unwrap();
    assert!(!r
        .journal()
        .skip(j0)
        .any(|l| l.contains("failed and is no longer pending")));
    assert_eq!(tree_texts(&r), ["now", "pending", "current", "ok"]);
    assert!(r.changed(ResourceChange::Source("feed")).unwrap().is_none());
    assert!(r.take_requests().is_empty());
    let j1 = r.journal().count();
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 1);
    assert!(r
        .journal()
        .skip(j1)
        .any(|l| l.contains("failed and is no longer pending") && l.contains("offline-reask")));
    assert!(r.failed_resources().is_empty());
    assert_eq!(tree_texts(&r), ["now", "pending", "current", "ok"]);
    let reasked = r.take_requests();
    assert!(reasked.len() == 1 && reasked[0].target == "a" && reasked[0].forced);
    r.fulfill(reasked[0].ticket, reply("recovered")).unwrap();
    assert!(r.take_requests().is_empty());
    assert_eq!(tree_texts(&r), ["recovered", "ready", "current", "ok"]);

    // Releasing before the reply arrives removes the hold so the reply lands directly.
    r.faults().hold_source("feed").unwrap();
    r.act("redo", vec![]).unwrap();
    let sent = r.take_requests();
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.is_empty());
    assert!(r
        .fulfill(sent[0].ticket, reply("direct"))
        .unwrap()
        .is_some());
    assert!(r.take_requests().is_empty());
    assert_eq!(tree_texts(&r), ["direct", "ready", "current", "ok"]);
}

#[test]
fn a_family_members_arg_change_retires_only_its_own_kept_ask() {
    let source = r#"component App
  state keys = ["a", "b"]
  state rev_a = "1"
  state rev_b = "1"
  resource items = feed(k, k == "a" ? rev_a : rev_b) for k in keys key=k as shape string
  action set_a(v: string)
    rev_a = v
  action show(xs: string[])
    keys = xs
  view
    column
      text items.join(",")
      text (pending(items) ? "pending" : "ready")
      text (current(items) ? "current" : "stale")
"#;
    let mut r = boot(contract::compile(source).unwrap(), Fixture::default());
    let sent = r.take_requests();
    assert_eq!(sent.len(), 2);
    let by_url = |qs: &[crate::RequestOut], suffix: &str| {
        qs.iter()
            .find(|q| q.request.url.ends_with(suffix))
            .unwrap()
            .ticket
    };
    r.faults().hold_source("feed").unwrap();
    r.fulfill(by_url(&sent, "/feed/a/1"), reply("A1")).unwrap();
    r.fulfill(by_url(&sent, "/feed/b/1"), reply("B1")).unwrap();
    assert_eq!(r.kept_requests().len(), 2);
    assert_eq!(tree_texts(&r), [",", "pending", "stale"]);

    // Changing only member `a`'s argument retires `a`'s kept ask and keeps `b`'s.
    r.act("set_a", vec![Value::str("2")]).unwrap();
    let asked = r.take_requests();
    assert!(asked.len() == 1 && asked[0].request.url.ends_with("/feed/a/2"));
    assert_eq!(r.kept_requests().len(), 1);
    r.fulfill(asked[0].ticket, reply("A2")).unwrap();
    assert_eq!(r.kept_requests().len(), 2);

    // A source change on the family marks both kept members without re-sending either.
    r.changed(ResourceChange::Source("feed")).unwrap();
    assert!(r.take_requests().is_empty());

    // Member `b` leaves the list (its kept ask is retired); member `c` joins in transport.
    r.act(
        "show",
        vec![Value::list(vec![Value::str("a"), Value::str("c")])],
    )
    .unwrap();
    let joined = r.take_requests();
    assert!(joined.len() == 1 && joined[0].request.url.ends_with("/feed/c/1"));
    assert_eq!(r.kept_requests().len(), 1);

    // Release publishes only `a`'s kept `A2` (and re-asks `a` from the source change);
    // `c`, still in transport, lands directly when its reply arrives.
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 1);
    let reasked = r.take_requests();
    assert!(reasked.len() == 1 && reasked[0].request.url.ends_with("/feed/a/2"));
    assert_eq!(tree_texts(&r), ["A2,", "pending", "stale"]);
    r.fulfill(joined[0].ticket, reply("C1")).unwrap();
    r.fulfill(reasked[0].ticket, reply("A3")).unwrap();
    assert!(r.take_requests().is_empty());
    assert_eq!(tree_texts(&r), ["A3,C1", "ready", "current"]);
}

#[test]
fn a_mutations_declared_refresh_retires_kept_asks_and_the_mutation_passes() {
    let source = r#"component App
  state done = 0
  resource a = feed("a") as shape string
  mutation save as shape string refreshes a then after_save
  action send_save(v: string)
    send save = feed(v)
  action after_save
    done = done + 1
  action redo
    refresh a
  view
    column
      text a
      text (pending(a) ? "pending" : "ready")
      text `${done}`
"#;
    let mut r = boot(
        contract::compile(source).unwrap(),
        Fixture {
            overlay_writes: true,
            ..Default::default()
        },
    );
    let boot_sent = r.take_requests();
    r.fulfill(ticket(&boot_sent, "a"), reply("v0")).unwrap();
    assert_eq!(tree_texts(&r), ["v0", "ready", "0"]);

    r.faults().hold_source("feed").unwrap();
    r.act("redo", vec![]).unwrap();
    let first = r.take_requests();
    r.fulfill(ticket(&first, "a"), reply("stale")).unwrap();
    assert_eq!(r.kept_requests().len(), 1);
    assert_eq!(tree_texts(&r), ["v0", "pending", "0"]);

    // The mutation calls the same held source name: its own reply, write and `then`
    // are not held, and its declared `refreshes a` retires `stale` unpublished.
    r.act("send_save", vec![Value::str("edit")]).unwrap();
    let sent = r.take_requests();
    assert!(sent.len() == 1 && sent[0].target == "save");
    assert_eq!(tree_texts(&r), ["v0+edit", "pending", "0"]);
    assert!(r.fulfill(sent[0].ticket, reply("saved")).unwrap().is_some());
    assert!(r.kept_requests().is_empty());
    let refreshed = r.take_requests();
    assert!(refreshed.len() == 1 && refreshed[0].target == "a" && refreshed[0].forced);
    let adv = r.advance(r.now_ms()).unwrap();
    assert_eq!(adv.len(), 1);
    assert_eq!(tree_texts(&r), ["v0+saved", "pending", "1"]);

    // The refreshed ask's reply is kept while the landed overlay still shows;
    // releasing publishes `v1` (asked after the landing) and retires the overlay.
    r.fulfill(refreshed[0].ticket, reply("v1")).unwrap();
    assert_eq!(r.kept_requests().len(), 1);
    assert_eq!(tree_texts(&r), ["v0+saved", "pending", "1"]);
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 1);
    assert!(r.take_requests().is_empty());
    assert_eq!(tree_texts(&r), ["v1", "ready", "1"]);
}

#[test]
fn post_then_get_caught_timeouts_shape_failures_and_streams_under_a_hold() {
    let source = r#"component App
  resource pg = post_get("item") as shape string
  resource st = stream("s") as shape string
  resource up = upload("u") as shape string
  action redo
    refresh pg
  view
    column
      text pg
      text st
      text up
      text (pending(pg) ? "pending" : "ready")
"#;
    let mut r = boot(
        contract::compile(source).unwrap(),
        Fixture {
            catch_timeout: true,
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    for src in ["post_get", "stream", "upload"] {
        r.faults().hold_source(src).unwrap();
    }
    // Streams and upload streams are not held: messages and endings publish at once.
    let msg = Outcome::Message(Message {
        data: "m1".into(),
        id: "m1".into(),
        ..Message::default()
    });
    assert!(r.fulfill(ticket(&sent, "st"), msg).unwrap().is_some());
    assert_eq!(tree_texts(&r), ["", "m1", "", "pending"]);
    assert!(r
        .fulfill(ticket(&sent, "st"), reply("end"))
        .unwrap()
        .is_some());
    assert!(r
        .fulfill(ticket(&sent, "up"), reply("200"))
        .unwrap()
        .is_some());
    assert!(r.kept_requests().is_empty());
    assert_eq!((hold_hits(&r, "stream"), hold_hits(&r, "upload")), (0, 0));
    assert_eq!(tree_texts(&r), ["", "end", "200", "pending"]);

    // POST then GET: the POST turn asks for the GET and is not kept; only the
    // terminal GET is kept, and release sends neither again.
    let post = sent.iter().find(|q| q.target == "pg").unwrap();
    assert_eq!(post.request.method, "POST");
    assert!(r
        .fulfill(post.ticket, reply("NEXT:item"))
        .unwrap()
        .is_some());
    assert!(r.kept_requests().is_empty() && hold_hits(&r, "post_get") == 0);
    let get = r.take_requests();
    assert!(get.len() == 1 && get[0].request.method == "GET");
    assert!(r.fulfill(get[0].ticket, reply("final")).unwrap().is_some());
    assert!(r.kept_requests().len() == 1 && hold_hits(&r, "post_get") == 1);
    assert_eq!(tree_texts(&r), ["", "end", "200", "pending"]);
    let released = r.release_source("post_get").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 1);
    assert!(r.take_requests().is_empty());
    assert_eq!(tree_texts(&r), ["final", "end", "200", "ready"]);

    // A timeout caught by `parse` keeps what the source made of it as a value.
    r.faults().hold_source("post_get").unwrap();
    r.act("redo", vec![]).unwrap();
    let post = r.take_requests();
    r.fulfill(post[0].ticket, reply("NEXT:t")).unwrap();
    let get = r.take_requests();
    let timeout = Outcome::Failed {
        kind: FailureKind::Timeout,
        message: "500 ms".into(),
    };
    r.fulfill(get[0].ticket, timeout).unwrap();
    assert!(r.failed_resources().is_empty() && r.kept_requests().len() == 1);
    let released = r.release_source("post_get").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 1);
    assert!(r.failed_resources().is_empty());
    assert_eq!(tree_texts(&r), ["caught-timeout", "end", "200", "ready"]);

    // A shape mismatch on a held later reply is kept as a failure and fails at release.
    r.faults().hold_source("post_get").unwrap();
    r.act("redo", vec![]).unwrap();
    let post = r.take_requests();
    r.fulfill(post[0].ticket, reply("NEXT:bad")).unwrap();
    let get = r.take_requests();
    r.fulfill(get[0].ticket, reply("BAD_SHAPE")).unwrap();
    assert!(r.failed_resources().is_empty() && r.kept_requests().len() == 1);
    let released = r.release_source("post_get").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 1);
    assert!(r.failed_resources().len() == 1 && r.failed_resources()[0].0 == "pg");
    assert_eq!(tree_texts(&r), ["caught-timeout", "end", "200", "ready"]);
}

#[test]
fn rollback_while_kept_and_earlier_publication_retiring_a_dependent_reader() {
    // 1. A commit whose settlement refreshes `a` and `b` (retiring both kept
    //    asks) and then refuses in the subsequent gate step rolls back cleanly:
    //    both retired kept asks and their handle mappings survive rollback,
    //    deliver on release, and dispose once each if retired afterwards.
    let mut r = boot(trapping_plan(false, true), Fixture::default());
    let disposed = disposals(&r);
    let assert_refused_gate_rollback =
        |r: &mut Runner<Fixture>, before_kept: &[(String, u64)], handles: (&str, &str)| {
            let expected_handles = vec![
                (
                    before_kept[0].1,
                    ("tracks".to_owned(), vec![handles.0.to_owned()]),
                ),
                (
                    before_kept[1].1,
                    ("tracks".to_owned(), vec![handles.1.to_owned()]),
                ),
            ];
            assert_eq!(r.kept_handles, expected_handles);
            let j0 = r.journal().count();
            let err = r.act("go_refuse_gate", vec![]).unwrap_err();
            assert!(
                matches!(
                    err,
                    RunnerError::Evaluation { ref evaluation, .. }
                        if evaluation == r#"task "gate_check" gate"#
                ),
                "{err:?}"
            );
            // Settlement replaced both kept tickets before the gate step refused.
            for (name, ticket) in before_kept {
                let needle = format!("forget request {ticket} ({name})");
                assert!(
                    r.journal().skip(j0).any(|l| l.contains(&needle)),
                    "expected `{needle}` in rollback journal"
                );
            }
            assert_eq!(r.kept_requests(), before_kept);
            assert_eq!(r.kept_handles, expected_handles);
            assert!(r.take_requests().is_empty());
        };
    r.faults().hold_source("feed").unwrap();
    answer_both(&mut r, ("SOME:a", "SOME:b"), 0);
    let before_kept = r.kept_requests();
    assert_eq!(before_kept.len(), 2);
    assert_refused_gate_rollback(&mut r, &before_kept, ("a0", "b0"));
    assert!(disposed.lock().unwrap().is_empty());
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 2);
    assert!(r.kept_handles.is_empty());
    assert!(disposed.lock().unwrap().is_empty());
    assert!(r.take_requests().is_empty());
    assert_eq!(
        (r.resource("a"), r.resource("b")),
        (
            Some(&Value::some(Value::str("a"))),
            Some(&Value::some(Value::str("b")))
        )
    );
    // Retiring restored asks after rollback disposes each original handle once,
    // without touching the previously delivered `a0`/`b0` handles.
    r.faults().hold_source("feed").unwrap();
    answer_both(&mut r, ("SOME:a", "SOME:b"), 1);
    let before_kept = r.kept_requests();
    assert_eq!(before_kept.len(), 2);
    assert_refused_gate_rollback(&mut r, &before_kept, ("a1", "b1"));
    assert!(disposed.lock().unwrap().is_empty());
    r.act("go", vec![]).unwrap();
    assert!(r.kept_requests().is_empty() && r.kept_handles.is_empty());
    assert_eq!(*disposed.lock().unwrap(), ["a1", "b1"]);
    drop(r);
    assert_eq!(*disposed.lock().unwrap(), ["a1", "b1"]);

    // 2. When `a` becomes ready before dependent `second = feed(a)`, releasing
    //    publishes `a` first, retiring `second`'s kept ask unpublished in 1 commit.
    let source = r#"component App
  resource a = feed("1") as shape string
  resource second = feed(a) as shape string
  view
    column
      text a
      text second
      text (pending(second) ? "pending" : "ready")
"#;
    let mut r = boot(contract::compile(source).unwrap(), Fixture::default());
    let sent = r.take_requests();
    r.faults().hold_source("feed").unwrap();
    r.fulfill(ticket(&sent, "a"), reply("F")).unwrap();
    r.fulfill(ticket(&sent, "second"), reply("S")).unwrap();
    assert_eq!(r.kept_requests().len(), 2);
    assert_eq!(tree_texts(&r), ["", "", "pending"]);
    let released = r.release_source("feed").unwrap();
    assert!(released.error.is_none() && released.receipts.len() == 1);
    assert!(r.kept_requests().is_empty());
    assert_eq!(tree_texts(&r), ["F", "", "pending"]);
    let asked = r.take_requests();
    assert!(asked.len() == 1 && asked[0].request.url.ends_with("/feed/F"));
    r.fulfill(asked[0].ticket, reply("SF")).unwrap();
    assert_eq!(tree_texts(&r), ["F", "SF", "ready"]);
}

#[test]
fn clocks_race_timers_baked_standins_and_reload_without_the_source() {
    let source = r#"component App
  state ticked = 0
  resource a = feed("a") as shape string
  resource srv = server("s") as shape string
  task t mount
    after(100, tick)
  action tick
    ticked = ticked + 1
  view
    column
      text a
      text srv
      text `${ticked}`
"#;
    let mut r = boot(
        contract::compile(source).unwrap(),
        Fixture {
            wake_ms: Some(50),
            held_source: Some("server"),
            ..Default::default()
        },
    );
    let sent = r.take_requests();
    r.faults().hold_source("feed").unwrap();
    r.faults().hold_source("server").unwrap();
    // Waiting for transport: `a` is in flight with its race timer, `srv` is server-held.
    assert!(r.has_pending() && r.in_flight().len() == 1 && r.held_requests().len() == 1);
    assert_eq!(r.data_timer_due_ms(), Some(50.0));
    r.fulfill(ticket(&sent, "a"), reply("A")).unwrap();
    // Once kept, no clock waits on `a`, its race timer is gone, and `op:held` skips it.
    assert!(!r.has_pending() && r.in_flight().is_empty() && r.data_timer_due_ms().is_none());
    let held_json = crate::agent::handle(&r, r#"{"op":"held"}"#);
    assert!(held_json.contains(r#""name":"srv""#) && !held_json.contains(r#""name":"a""#));
    let adv = r.advance_until_request(200.0);
    assert!(adv.error.is_none() && !adv.stopped_on_request && adv.receipts.len() == 1);
    assert_eq!(r.data().timer_fired, 0);
    assert_eq!(tree_texts(&r), ["", "", "1"]);
    // A server-held request whose reply is kept counts its reply once at arrival,
    // leaves `held_requests`, and is not counted again at release.
    r.fulfill(ticket(&sent, "srv"), reply("S")).unwrap();
    assert!(r.held_requests().is_empty() && r.held_replies() == [("srv".into(), 1)]);
    let held_json = crate::agent::handle(&r, r#"{"op":"held"}"#);
    assert!(held_json.contains(r#""held":[]"#), "{held_json}");
    assert_eq!(r.release_source("server").unwrap().receipts.len(), 1);
    assert_eq!(r.held_replies(), [("srv".into(), 1)]);
    assert_eq!(r.release_source("feed").unwrap().receipts.len(), 1);
    assert_eq!(tree_texts(&r), ["A", "S", "1"]);

    // Reload carrying a hold into a plan lacking that source: inert and still releasable.
    r.faults().hold_source("feed").unwrap();
    let carried = r.carry();
    let other_plan = contract::compile("component App\n  view\n    text \"plain\"\n").unwrap();
    let mut next = Runner::boot_carrying(
        other_plan,
        Fixture::default(),
        Kernel::with_monospace(),
        &carried,
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(next.faults().source_held("feed"));
    assert!(next.release_source("feed").unwrap().receipts.is_empty());
    assert!(!next.faults().source_held("feed"));

    // Stand-in row held at launch: baked stand-in is not asked and shows while
    // `feed` is held; an unbaked stand-in answering later refuses boot naming `s`.
    let standin_plan = |baked_fb: bool, baked_main: bool| {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let string = b.primitive(TypeKind::String);
        let fb = b.resource("fb", "fallback", &[], string, None);
        if baked_fb {
            b.set_resource_initial(fb, &Value::str("baked-standin"));
            b.set_resource_initial_args(fb, &[]);
        }
        let arg = b.constant(&Value::str("x"));
        let s = b.resource("s", "feed", &[arg], string, None);
        b.set_resource_placeholder(s, fb);
        if baked_main {
            b.set_resource_initial(s, &Value::str("baked-main"));
            b.set_resource_initial_args(s, &[Value::str("x")]);
        }
        let mut read = Asm::new();
        read.load_resource(s);
        let text = b.code(read);
        let text_prop = BindingsRow {
            kind: BindingKind::Prop,
            id: exact_kernel::PropId::Text as u16,
            expr: text,
            written: true,
        };
        b.node(NodeType::Text as u8, None, None, 0, &[text_prop], &[], None);
        b.finish().unwrap()
    };
    let launch_faults = Faults::default();
    launch_faults.hold_source("fallback").unwrap();
    launch_faults.hold_source("feed").unwrap();
    let launch_boot = |plan: Plan| {
        crate::time::launching_with(
            crate::time::Launch {
                faults: Some(launch_faults.spec()),
                ..crate::time::Launch::NONE
            },
            || {
                Runner::boot(
                    plan,
                    Fixture::default(),
                    Kernel::with_monospace(),
                    Default::default(),
                    "/",
                )
            },
        )
    };
    let mut baked = launch_boot(standin_plan(true, false)).unwrap();
    let sent = baked.take_requests();
    assert!(sent.len() == 1 && sent[0].target == "s");
    assert_eq!(tree_texts(&baked), ["baked-standin"]);
    baked.fulfill(sent[0].ticket, reply("live")).unwrap();
    assert_eq!(tree_texts(&baked), ["baked-standin"]);
    assert_eq!(hold_hits(&baked, "fallback"), 0);
    assert_eq!(baked.release_source("feed").unwrap().receipts.len(), 1);
    assert_eq!(tree_texts(&baked), ["live"]);
    assert!(baked
        .release_source("fallback")
        .unwrap()
        .receipts
        .is_empty());

    // A baked main resource is not asked at launch either, even while held.
    let mut baked_main = launch_boot(standin_plan(true, true)).unwrap();
    assert!(baked_main.take_requests().is_empty() && !baked_main.resources[1].pending);
    assert_eq!(tree_texts(&baked_main), ["baked-main"]);
    assert!(baked_main
        .release_source("feed")
        .unwrap()
        .receipts
        .is_empty());

    match launch_boot(standin_plan(false, false)) {
        Err(RunnerError::Data {
            resource,
            error: DataError::Unavailable(why),
        }) => {
            assert_eq!(resource, "s");
            assert_eq!(
                why,
                "its placeholder answers later; a placeholder answers now"
            );
        }
        Err(other) => panic!("expected Data::Unavailable naming `s`, got {other:?}"),
        Ok(_) => panic!("expected boot refusal for later-answering placeholder"),
    }
}

/// A refused second step must never erase an earlier
/// committed POST's `replay_unsafe` flag across subsequent overrun checks,
/// checkpoint emission, or `hold source` / `release source` publication.
#[test]
fn refused_second_step_preserves_prior_committed_post_replay_unsafe() {
    #[derive(Clone, Copy)]
    enum Mode {
        OverrunStep3,
        LandWithFact,
        KeptWithFact,
    }
    struct MultiStep {
        mode: Mode,
        step: u8,
        creates: usize,
    }
    impl DataSource for MultiStep {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            self.step = 1;
            self.creates += 1;
            Ok(Answer::Later(Request::post_json(
                "https://example.test/create",
                "{}",
            )))
        }
        fn parse(
            &mut self,
            store: &mut Store,
            _: &str,
            _: &[Value],
            outcome: Outcome,
        ) -> Result<Answer, DataError> {
            match (self.step, self.mode) {
                (1, _) => {
                    self.step = 2;
                    Ok(Answer::Later(Request::post_json(
                        "https://example.test/notify",
                        "{}",
                    )))
                }
                (2, Mode::OverrunStep3) => {
                    assert!(matches!(
                        outcome,
                        Outcome::Failed {
                            kind: FailureKind::Refused,
                            ..
                        }
                    ));
                    self.step = 3;
                    Ok(Answer::Later(Request::get("https://example.test/status")))
                }
                (2, Mode::LandWithFact | Mode::KeptWithFact) => {
                    assert!(matches!(
                        outcome,
                        Outcome::Failed {
                            kind: FailureKind::Refused,
                            ..
                        }
                    ));
                    store.observe_fact();
                    Ok(Answer::Now(Value::str("created-without-notify")))
                }
                (3, Mode::OverrunStep3) => Err(DataError::Overrun("budget exceeded".into())),
                _ => unreachable!(),
            }
        }
    }

    let plan = || {
        contract::compile(
            "component App\n  resource order = order() as shape string\n  view\n    text order\n",
        )
        .unwrap()
    };

    // Case 1: step 1 POST commits, step 2 POST is refused at admission, step 3 GET overruns.
    // Must NOT schedule an overrun re-ask that replays step 1's POST.
    let mut r = Runner::boot(
        plan(),
        MultiStep {
            mode: Mode::OverrunStep3,
            step: 0,
            creates: 0,
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let step1 = r.take_requests();
    assert_eq!(step1.len(), 1);
    r.fulfill(step1[0].ticket, reply("created")).unwrap();
    let step2 = r.take_requests();
    assert_eq!(step2.len(), 1);
    r.refuse_request(step2[0].ticket, "busy", true);
    let (t2, o2) = r.take_request_refusal(true).expect("ordered refusal");
    assert_eq!(t2, step2[0].ticket);
    r.fulfill(t2, o2).unwrap();
    let step3 = r.take_requests();
    assert_eq!(step3.len(), 1);
    assert_eq!(step3[0].request.method, "GET");
    let _ = r.fulfill(step3[0].ticket, reply("status"));
    assert!(
        r.pending().is_empty(),
        "step 3 overrun after step 1 POST must fail without scheduling a re-ask wait: {:?}",
        r.pending()
    );
    assert_eq!(r.data_ref().creates, 1);

    // Case 2: step 1 POST commits, step 2 POST is refused at admission, catch reads a device fact
    // and answers Now. Checkpoint must NOT put it in `open` (would replay step 1's POST).
    let mut r = Runner::boot(
        plan(),
        MultiStep {
            mode: Mode::LandWithFact,
            step: 0,
            creates: 0,
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let step1 = r.take_requests();
    r.fulfill(step1[0].ticket, reply("created")).unwrap();
    let step2 = r.take_requests();
    r.refuse_request(step2[0].ticket, "busy", true);
    let (t2, o2) = r.take_request_refusal(true).expect("ordered refusal");
    r.fulfill(t2, o2).unwrap();
    let cp = r.document_checkpoint("/");
    assert!(
        cp.open.is_empty(),
        "landed answer after step 1 POST + refused step 2 + fact read must not enter checkpoint.open: {:?}",
        cp
    );

    // Case 3: same as Case 2, but held under `hold source` and published by `release_source`.
    let faults = Faults::default();
    faults.hold_source("order").unwrap();
    let mut r = crate::time::launching_with(
        crate::time::Launch {
            faults: Some(faults.spec()),
            ..crate::time::Launch::NONE
        },
        || {
            Runner::boot(
                plan(),
                MultiStep {
                    mode: Mode::KeptWithFact,
                    step: 0,
                    creates: 0,
                },
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
        },
    )
    .unwrap();
    let step1 = r.take_requests();
    r.fulfill(step1[0].ticket, reply("created")).unwrap();
    let step2 = r.take_requests();
    r.refuse_request(step2[0].ticket, "busy", true);
    let (t2, o2) = r.take_request_refusal(true).expect("ordered refusal");
    r.fulfill(t2, o2).unwrap();
    assert_eq!(r.release_source("order").unwrap().receipts.len(), 1);
    let cp = r.document_checkpoint("/");
    assert!(
        cp.open.is_empty(),
        "released kept answer after step 1 POST must keep replay_unsafe and stay out of checkpoint.open: {:?}",
        cp
    );
}

#[test]
fn an_uploads_ended_answer_is_not_held() {
    let source = r#"component App
  state id = "a"
  resource up = upload(id) as shape string
  action pick(next: string)
    id = next
  view
    column
      text up
      text (pending(up) ? "pending" : "ready")
"#;
    let mut r = boot(contract::compile(source).unwrap(), Fixture::default());
    r.faults().hold_source("upload").unwrap();
    for (id, body) in [("a", "A"), ("b", "B")] {
        if id != "a" {
            r.act("pick", vec![Value::str(id)]).unwrap();
        }
        let sent = r.take_requests();
        assert!(r
            .fulfill(ticket(&sent, "up"), reply(body))
            .unwrap()
            .is_some());
    }
    assert_eq!(tree_texts(&r), ["B", "ready"]);
    // `a` answers from the uploads' ledger, asking no source: shown at once.
    r.act("pick", vec![Value::str("a")]).unwrap();
    assert!(r.take_requests().is_empty() && r.kept_requests().is_empty());
    assert_eq!(tree_texts(&r), ["A", "ready"]);
    assert_eq!(hold_hits(&r, "upload"), 0);
    // An upload's ended failure replayed from its ledger is also published, not held.
    r.act("pick", vec![Value::str("c")]).unwrap();
    let sent = r.take_requests();
    let t = ticket(&sent, "up");
    r.fulfill(t, Outcome::Message(crate::Message::upload_start()))
        .unwrap();
    r.fulfill(
        t,
        Outcome::Failed {
            kind: FailureKind::Network,
            message: "down".into(),
        },
    )
    .unwrap();
    assert!(r.failed_resources().len() == 1 && !r.resources[0].pending);
    r.act("pick", vec![Value::str("a")]).unwrap();
    assert!(r.failed_resources().is_empty());
    r.act("pick", vec![Value::str("c")]).unwrap();
    assert!(r.take_requests().is_empty() && r.kept_requests().is_empty());
    assert!(r.failed_resources().len() == 1 && !r.resources[0].pending);
    assert_eq!(hold_hits(&r, "upload"), 0);
}
