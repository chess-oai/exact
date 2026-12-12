//! LLP 1111 D2–D4a and LLP 1133.023 D7: a `tool` line, and a call of it as
//! an invocation of origin `tool` that owns the work its commit started,
//! identified by the invocation's id: the ask its mutation's refresh makes,
//! not a re-ask the device or the person makes, and not one a refused
//! commit let go of.

use crate::source::{boxed, Source};
use exact_runner::{agent, CallHow, Runner, Value, BACKGROUND};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// The host work these tests hand out (LLP 1047.001 D12).
struct TestWork;
impl exact_runner::HostWork for TestWork {}

const APP: &str = r#"shape Ack
  ok: bool

shape Count
  n: number

component App
  state size = 1
  resource count = counter() as shape Count else empty()
  mutation logged as shape Ack queue refreshes count
  mutation changed as shape Ack queue refreshes count
  derive xs = range(size)
  tool bump writes closed "Add to the count." = bump
    returns count.n
    fails when match logged { case some(a) => not a.ok, case none => false }
  tool look reads "Look." = look
  action bump(by: number)
    addCount(by)
  action addCount(amount: number)
    send logged = add(amount)
  action turn
    send changed = add(1)
  action recount
    refresh count
  action refreshThenFail(n: number)
    refresh count
    size = n
  action look
    focus("n")
  view
    column
      text testId="n" `${count.n}`
      text `${xs.length}`
"#;

/// Every source answers later: `counter` the count the test says, `add`
/// whether it took. While `background` is set, it has storage no answer
/// awaits, which the runner holds a ticket for.
struct Later(Arc<AtomicU64>);
impl exact_runner::DataSource for Later {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, exact_runner::DataError> {
        Err(exact_runner::DataError::UnknownSource(source.into()))
    }
    fn answer(
        &mut self,
        store: &mut exact_runner::Store,
        source: &str,
        _: &[Value],
    ) -> Result<exact_runner::Answer, exact_runner::DataError> {
        // The count watches the device's `tick`, which asks it again.
        if source == "counter" {
            store.observe_topic("tick");
        }
        Ok(exact_runner::Answer::Later(exact_runner::Request::native(
            b"{}".to_vec(),
        )))
    }
    fn parse(
        &mut self,
        _: &mut exact_runner::Store,
        source: &str,
        _: &[Value],
        outcome: exact_runner::Outcome,
    ) -> Result<exact_runner::Answer, exact_runner::DataError> {
        let exact_runner::Outcome::Response(response) = outcome else {
            return Err(exact_runner::DataError::Unavailable("failed".into()));
        };
        let body = String::from_utf8(response.body).unwrap();
        Ok(exact_runner::Answer::Now(match source {
            "counter" => Value::record(vec![Value::Number(body.parse().unwrap())]),
            _ => Value::record(vec![Value::Bool(body == "ok")]),
        }))
    }
    fn grants(&self) -> &str {
        ""
    }
    fn background(&mut self, _: &exact_runner::Store) -> Option<exact_runner::Request> {
        (self.0.load(Ordering::Relaxed) > 0)
            .then(|| exact_runner::Request::continuation::<TestWork>(BACKGROUND))
    }
}

fn boot() -> (Runner<Source>, Arc<AtomicU64>) {
    let background = Arc::new(AtomicU64::new(0));
    let plan = contract::compile(APP).unwrap_or_else(|e| panic!("{e:?}"));
    let mut r = Runner::boot(
        plan,
        boxed(Later(background.clone())),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    answer(&mut r, "count", "3");
    (r, background)
}

fn by(r: &mut Runner<Source>, ms: f64) {
    let at = r.now_ms() + ms;
    r.advance(at).unwrap();
}

fn logs(r: &Runner<Source>) -> String {
    agent::handle(r, r#"{"op":"logs"}"#)
}

fn calls(r: &Runner<Source>) -> serde_json::Value {
    let state: serde_json::Value =
        serde_json::from_str(&agent::handle(r, r#"{"op":"state"}"#)).unwrap();
    state["intents"]["calls"].clone()
}

thread_local! {
    /// The requests taken from the runner and not yet answered.
    static OUT: std::cell::RefCell<Vec<exact_runner::RequestOut>> = Default::default();
}

/// The one request in flight for `target` (a resource or mutation),
/// answered with `body`.
fn answer(r: &mut Runner<Source>, target: &str, body: &str) {
    let ticket = OUT.with_borrow_mut(|out| {
        out.extend(r.take_requests());
        let mine: Vec<usize> = (0..out.len())
            .filter(|&i| out[i].target == target)
            .collect();
        assert_eq!(mine.len(), 1, "one {target} in flight: {}", logs(r));
        out.remove(mine[0]).ticket
    });
    let ok = exact_runner::Outcome::Response(exact_runner::Response {
        status: 200,
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
    });
    r.fulfill(ticket, ok).unwrap();
    by(r, 0.0);
}

/// How the agent's door hands a call.
fn agent() -> CallHow {
    CallHow {
        door: "agent".into(),
        ..Default::default()
    }
}

fn call(r: &mut Runner<Source>, tool: &str, args: &str) {
    r.call_tool(tool, args, agent()).unwrap();
    by(r, 0.0);
}

#[test]
fn the_tool_line_is_the_plans_tools_row() {
    let plan = contract::compile(APP).unwrap();
    let rows: Vec<String> = (plan.tools.iter().enumerate())
        .map(|(i, t)| {
            format!(
                "{} {} {:?} {} {} {}",
                plan.str(t.name),
                plan.str(t.consequence),
                [
                    t.additive,
                    t.idempotent,
                    t.closed,
                    exact_runner::tools::sends(&plan, i)
                ],
                plan.str(plan.action(t.action).name),
                t.returns.is_some(),
                t.fails.is_some()
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            "bump writes [false, false, true, true] bump true true",
            "look reads [false, false, false, false] look false false",
        ]
    );
    // A `reads` tool whose reach sends, here through an action its action
    // calls, is not read-only (LLP 1111 D3).
    let peeks = APP.replacen(
        "  action bump",
        "  tool peek reads \"Peek.\" = peek\n  action peek\n    turn()\n  action bump",
        1,
    );
    let plan = contract::compile(&peeks).unwrap_or_else(|e| panic!("{e:?}"));
    let peek = plan.tools.iter().position(|t| plan.str(t.name) == "peek");
    assert!(exact_runner::tools::sends(&plan, peek.unwrap()));
    for (line, id) in [
        ("  tool x reads \"X.\" = nothing\n", "tool-action"),
        (
            "  tool x writes additive closed \"X.\" = look\n  tool x reads \"X.\" = look\n",
            "tool-duplicate",
        ),
        (
            "  tool x reads \"X.\" = look\n    available when 3\n",
            "tool-condition-type",
        ),
        (
            "  tool x writes \"X.\" = copy\n  action copy\n    copyText(\"x\")\n",
            "tool-command",
        ),
    ] {
        let text = APP.replacen("  action bump", &format!("{line}  action bump"), 1);
        let refused = format!("{:?}", contract::compile(&text).unwrap_err());
        assert!(refused.contains(id), "{id}: {refused}");
    }
}

/// D7: the call's commit, the `add` it sends and the `counter` re-ask its
/// refresh makes are its own; it ends when they have landed, with what
/// `returns` reads then.
#[test]
fn a_call_owns_its_send_and_the_refresh_it_makes() {
    let (mut r, _) = boot();
    call(&mut r, "bump", r#"{"by":2}"#);
    assert_eq!(calls(&r)[0]["state"], "running", "{}", logs(&r));
    // The door polls its call by id (ExactTools.swift).
    let id = calls(&r)[0]["id"].clone();
    let polled = |r: &mut Runner<Source>| -> serde_json::Value {
        let reply = r.call_agent("called", &format!(r#"{{"op":"called","id":{id}}}"#));
        serde_json::from_str(&reply.unwrap().unwrap()).unwrap()
    };
    assert_eq!(polled(&mut r)["state"], "running");
    answer(&mut r, "logged", "ok");
    assert_eq!(calls(&r)[0]["state"], "running", "{}", logs(&r));
    answer(&mut r, "count", "5");
    assert_eq!(polled(&mut r)["outcome"], "ok");
    let c = &calls(&r)[0];
    assert_eq!(
        (c["outcome"].as_str(), c["certainty"].as_str()),
        (Some("ok"), Some("applied")),
        "{c} {}",
        logs(&r)
    );
    assert_eq!(c["value"], 5.0);
    // A reply that says it did not take is `failed`.
    call(&mut r, "bump", r#"{"by":2}"#);
    answer(&mut r, "logged", "no");
    answer(&mut r, "count", "5");
    assert_eq!(calls(&r)[1]["outcome"], "failed", "{}", logs(&r));
}

/// D7: a re-ask the person's commit makes of a resource the call last
/// asked is not the call's; it replaces the call's ask, and the call is
/// `superseded`, its write `applied`.
#[test]
fn a_persons_refresh_supersedes_the_calls_ask() {
    let (mut r, _) = boot();
    call(&mut r, "bump", r#"{"by":2}"#);
    answer(&mut r, "logged", "ok");
    r.act("recount", Vec::new()).unwrap();
    by(&mut r, 0.0);
    let c = &calls(&r)[0];
    assert_eq!(
        (c["outcome"].as_str(), c["certainty"].as_str()),
        (Some("superseded"), Some("applied")),
        "{c} {}",
        logs(&r)
    );
}

/// D7: a commit that would let go of the call's ask and is then refused
/// lets go of nothing: the call runs on to its end.
#[test]
fn a_refused_commit_does_not_supersede() {
    let (mut r, _) = boot();
    call(&mut r, "bump", r#"{"by":2}"#);
    answer(&mut r, "logged", "ok");
    assert!(r.act("refreshThenFail", vec![Value::Number(2.5)]).is_err());
    by(&mut r, 0.0);
    assert_eq!(calls(&r)[0]["state"], "running", "{}", logs(&r));
    answer(&mut r, "count", "5");
    assert_eq!(calls(&r)[0]["outcome"], "ok", "{}", logs(&r));
}

/// D7: a re-ask the device makes of a resource a call last asked keeps the
/// call's origin and no invocation's id: a later call does not wait for
/// it. Nor for a re-ask the person made.
#[test]
fn a_device_reask_is_not_the_calls() {
    let (mut r, _) = boot();
    call(&mut r, "bump", r#"{"by":1}"#);
    answer(&mut r, "logged", "ok");
    answer(&mut r, "count", "4");
    assert_eq!(calls(&r)[0]["outcome"], "ok", "{}", logs(&r));
    r.changed("tick").unwrap();
    by(&mut r, 0.0);
    call(&mut r, "look", "{}");
    let c = &calls(&r)[1];
    assert_eq!(c["outcome"], "ok", "{c} {}", logs(&r));
    answer(&mut r, "count", "4");
    r.act("recount", Vec::new()).unwrap();
    call(&mut r, "look", "{}");
    assert_eq!(calls(&r)[2]["outcome"], "ok", "{}", logs(&r));
}

/// D4a: a command that moves the person's view is skipped, and listed.
#[test]
fn a_calls_commit_skips_a_command_that_moves_the_view() {
    let (mut r, _) = boot();
    call(&mut r, "look", "{}");
    let c = &calls(&r)[0];
    assert_eq!(c["skipped"], serde_json::json!(["focus"]), "{c}");
    assert!(
        logs(&r).contains("focus: skipped in a tool call"),
        "{}",
        logs(&r)
    );
}

/// D7: background storage still writing when the call's work has landed:
/// `failed`, `uncertain`.
#[test]
fn background_storage_at_the_end_is_uncertain() {
    let (mut r, background) = boot();
    call(&mut r, "bump", r#"{"by":1}"#);
    answer(&mut r, "logged", "ok");
    background.store(1, Ordering::Relaxed);
    answer(&mut r, "count", "4");
    let c = &calls(&r)[0];
    assert_eq!(
        (
            c["outcome"].as_str(),
            c["certainty"].as_str(),
            c["reason"].as_str()
        ),
        (Some("failed"), Some("uncertain"), Some("background")),
        "{c}"
    );
}

/// LLP 1111 D4: on the host's live clock a call's wait starts as it
/// arrives and its bound as it dispatches, each as the clock reads then. A
/// session the system suspended last read its clock before the suspension,
/// and a call stamped with that reading would count the suspension: an
/// advance would refuse it `busy` past its wait, and its own commit's
/// reading would end it `timeout` past its bound. A suspension after it
/// arrived does count against its wait, whichever step comes next, and an
/// advance reports the clock as the calls left it.
#[test]
fn a_suspension_counts_against_a_calls_wait_only_once_it_has_arrived() {
    // How long the session was suspended before the call arrived and before
    // the step that would dispatch it, whether a reply's pump or an advance
    // steps it, and how it ends.
    for (before, between, pumped, ends) in [
        (60_000.0, 0.0, false, ("ok", "applied", "")),
        (60_000.0, 0.0, true, ("ok", "applied", "")),
        (0.0, 12_000.0, false, ("refused", "none", "busy")),
        (0.0, 12_000.0, true, ("refused", "none", "busy")),
    ] {
        let (mut r, _) = boot();
        let wall = std::rc::Rc::new(std::cell::Cell::new(r.now_ms()));
        let read = wall.clone();
        r.set_live_clock(Some(Box::new(move || read.get())));
        wall.set(wall.get() + before);
        r.call_tool("look", "{}", agent()).unwrap();
        let arrived = wall.get();
        wall.set(wall.get() + between);
        // The advance's cutoff is the host's reading as the call arrived.
        let reported = match pumped {
            true => (r.apply_announced().1.map(|e| format!("{e:?}")), r.now_ms()),
            false => {
                let a = r.advance_timed(arrived);
                (a.error.map(|e| format!("{e:?}")), a.now_ms)
            }
        };
        let c = &calls(&r)[0];
        let case = format!("{before} {between} {pumped}: {c} {}", logs(&r));
        assert_eq!(reported, (None, r.now_ms()), "{case}");
        let reason = c["reason"].as_str();
        let ended = (c["outcome"].as_str(), c["certainty"].as_str(), reason);
        assert_eq!(ended, (Some(ends.0), Some(ends.1), Some(ends.2)), "{case}");
        let dispatched = logs(&r).contains("look dispatched");
        assert_eq!(dispatched, ends.0 == "ok", "{case}");
    }
}

/// With no call waiting or running, a plan's tools read no clock: an
/// advance on a live clock ahead of its cutoff stops the runner's clock at
/// the cutoff and reports it there.
#[test]
fn with_no_call_an_advance_reads_no_clock_for_the_calls() {
    let (mut r, _) = boot();
    let cutoff = r.now_ms() + 100.0;
    r.set_live_clock(Some(Box::new(move || cutoff + 50.0)));
    let a = r.advance_timed(cutoff);
    assert!(a.error.is_none(), "{:?} {}", a.error, logs(&r));
    assert_eq!((a.now_ms, r.now_ms()), (cutoff, cutoff), "{}", logs(&r));
}

/// LLP 1111 D4: arguments are the action's, exactly; a refusal is `none`.
#[test]
fn arguments_that_are_not_the_actions_are_refused() {
    let (mut r, _) = boot();
    for args in [r#"{}"#, r#"{"by":"2"}"#, r#"{"by":2,"extra":1}"#] {
        call(&mut r, "bump", args);
    }
    for c in calls(&r).as_array().unwrap() {
        assert_eq!(
            (
                c["outcome"].as_str(),
                c["reason"].as_str(),
                c["certainty"].as_str()
            ),
            (Some("refused"), Some("arguments"), Some("none")),
            "{c}"
        );
    }
    assert!(r.call_tool("nothing", "{}", CallHow::default()).is_err());
}

/// LLP 1133.023 D7: a call its caller cancels while it waits never runs and
/// ends `refused`, `none` (`cancelled`); one cancelled after dispatch runs to
/// its end, and its record says the caller left.
#[test]
fn a_cancelled_call_is_dropped_while_it_waits_and_finished_once_it_runs() {
    let (mut r, _) = boot();
    let cancel = |r: &mut Runner<Source>, id: u64| -> serde_json::Value {
        let reply = r.call_agent("cancel", &format!(r#"{{"op":"cancel","id":{id}}}"#));
        serde_json::from_str(&reply.unwrap().unwrap()).unwrap()
    };
    call(&mut r, "bump", r#"{"by":2}"#);
    let waiting = r.call_tool("look", "{}", agent()).unwrap();
    by(&mut r, 0.0);
    assert_eq!(calls(&r)[1]["state"], "waiting", "{}", logs(&r));
    assert_eq!(cancel(&mut r, waiting)["state"], "ended");
    let c = calls(&r)[0].clone();
    assert_eq!(
        (
            c["tool"].as_str(),
            c["outcome"].as_str(),
            c["certainty"].as_str(),
            c["reason"].as_str()
        ),
        (
            Some("look"),
            Some("refused"),
            Some("none"),
            Some("cancelled")
        ),
        "{c}"
    );
    assert_eq!(c["cancelled"], true);
    answer(&mut r, "logged", "ok");
    answer(&mut r, "count", "5");
    assert_eq!(calls(&r)[1]["outcome"], "ok", "{}", logs(&r));
    // `look` never ran: its commit's `focus` was never skipped.
    assert!(!logs(&r).contains("focus: skipped"), "{}", logs(&r));

    let running = r.call_tool("bump", r#"{"by":1}"#, agent()).unwrap();
    by(&mut r, 0.0);
    assert_eq!(calls(&r)[2]["state"], "running", "{}", calls(&r));
    assert_eq!(cancel(&mut r, running)["state"], "running");
    assert!(
        logs(&r).contains("bump: its caller cancelled; it runs to its end"),
        "{}",
        logs(&r)
    );
    answer(&mut r, "logged", "ok");
    answer(&mut r, "count", "6");
    let c = calls(&r)[2].clone();
    assert_eq!(
        (
            c["outcome"].as_str(),
            c["certainty"].as_str(),
            c["cancelled"].as_bool()
        ),
        (Some("ok"), Some("applied"), Some(true)),
        "{c}"
    );
    assert_eq!(cancel(&mut r, running)["state"], "ended");
    assert!(r
        .call_agent("cancel", r#"{"op":"cancel","id":99}"#)
        .unwrap()
        .is_err());
}

#[test]
fn non_app_origins_cannot_open_or_hold_auth_and_tools_end_person_required() {
    use exact_runner::auth::{self, Arm, Browser, Session};
    use exact_runner::{Answer, CallOrigin, DataError, DataSource, Outcome, Request, Store};

    struct AuthData;
    impl DataSource for AuthData {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            let body = Session {
                url: "https://idp.example/authorize?state=s1".into(),
                callback: "app.test:/cb".into(),
                state: "s1".into(),
                logout: false,
                ephemeral: false,
                prepared: None,
                message: None,
            }
            .to_json();
            Ok(Answer::Later(Request::auth(body.into_bytes())))
        }
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            outcome: Outcome,
        ) -> Result<Answer, DataError> {
            let text = match outcome {
                Outcome::Response(r) => {
                    format!("{}:{}", r.status, String::from_utf8_lossy(&r.body))
                }
                Outcome::Failed { message, .. } => message,
                _ => "other".into(),
            };
            Ok(Answer::Now(Value::str(&text)))
        }
        fn grants(&self) -> &str {
            "auth.session https://idp.example\nauth.callback app.test:/cb"
        }
    }

    let src = r#"component App
  mutation login as shape string
  tool signIn writes "Start sign-in." = signIn
  action signIn
    send login = begin()
  view
    text "ok"
"#;
    let plan = contract::compile(src).unwrap();
    let make = || {
        Runner::boot(
            plan.clone(),
            boxed(AuthData),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap()
    };

    for origin in [CallOrigin::Device, CallOrigin::Wake, CallOrigin::Action] {
        for agent_mode in [false, true] {
            let mut r = make();
            r.act_from(origin, "signIn", vec![]).unwrap();
            let out = r
                .take_requests()
                .into_iter()
                .find(|o| o.request.is_auth())
                .unwrap();
            assert_eq!(out.request.reach.origin, origin);
            assert_eq!(
                auth::arm(&mut r, &out, agent_mode, Browser::Native, None),
                Arm::Settled
            );
            assert!(r.device_holds().is_empty());
            let (ticket, outcome) = auth::take_any_settled(&mut r).unwrap();
            assert_eq!(ticket, out.ticket);
            let Outcome::Response(resp) = outcome else {
                panic!("expected 403 response");
            };
            assert_eq!(resp.status, 403);
        }
    }

    // End-to-end tool call: arm refuses 403 without opening or holding, and ends
    // the tool call refused with reason person-required and certainty uncertain.
    for agent_mode in [false, true] {
        let mut r = make();
        let id = r.call_tool("signIn", "{}", agent()).unwrap();
        by(&mut r, 0.0);
        let out = r
            .take_requests()
            .into_iter()
            .find(|o| o.request.is_auth())
            .unwrap();
        assert_eq!(out.request.reach.origin, CallOrigin::Tool);
        assert_eq!(
            auth::arm(&mut r, &out, agent_mode, Browser::Native, None),
            Arm::Settled
        );
        assert!(r.device_holds().is_empty());
        let (ticket, outcome) = auth::take_any_settled(&mut r).unwrap();
        assert_eq!(ticket, out.ticket);
        let Outcome::Response(ref resp) = outcome else {
            panic!("expected 403 response");
        };
        assert_eq!(resp.status, 403);
        r.fulfill(ticket, outcome).unwrap();
        let ended = calls(&r)
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .cloned()
            .unwrap();
        assert_eq!(
            (
                ended["outcome"].as_str(),
                ended["certainty"].as_str(),
                ended["reason"].as_str(),
            ),
            (Some("refused"), Some("uncertain"), Some("person-required")),
            "{ended}"
        );
    }

    // Person/App origin still opens or holds normally.
    let mut r = make();
    r.act("signIn", vec![]).unwrap();
    let out = r
        .take_requests()
        .into_iter()
        .find(|o| o.request.is_auth())
        .unwrap();
    assert_eq!(out.request.reach.origin, CallOrigin::App);
    assert_eq!(
        auth::arm(&mut r, &out, true, Browser::Native, None),
        Arm::Held
    );
    assert_eq!(r.device_holds().len(), 1);
}
