//! What a TypeScript answer writes after an `await` stands when the answer
//! then fails, and the readers of the name are asked again, a failed one too,
//! as a browser runs that code outside every commit (LLP 1146 §2.3,
//! expo/exact#3771). What it writes before its first `await` goes with the
//! commit that asked, which the answer's failure leaves standing (LLP
//! 1027.000 D3), and asks no failed reader again. Each holds on the runner's
//! thread and on a worker.

#![cfg(exact_js_engine)]

use exact_data::placed::Placed;
use exact_js::Module;
use exact_kernel::Kernel;
use exact_plan::Value;
use exact_runner::{DataSource, Dispatch, Outcome, Placement, Reply, Response, Runner, Work};
use std::time::Duration;

const HBC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/castle.hbc"));
const APP: &str = "xyz.castle.test";
const GRANTS: &str = "net.fetch https://api.castle.xyz\nsecret.keep castle.session\n";
const SESSION: &str = "castle.session";

/// `marking`'s GET answers 403; it writes the session, then throws.
/// `remembered` reads the session.
const MARKING: &str = r#"
shape Session
  ok: bool
  username: string
  error: string

component App
  resource marking = markLater() as shape Session
  resource remembered = remember() as shape Session
  view
    text remembered.username
"#;

/// `stamped` writes the session in its first turn once `stamp` asks it again,
/// then throws.
const STAMPING: &str = r#"
shape Session
  ok: bool
  username: string
  error: string

component App
  state n = 0
  resource stamped = markNow(n) as shape Session
  action stamp
    n = 1
  view
    text stamped.username
"#;

/// `needed` fails without a session; `settled` writes one past an `await` of
/// a settled promise once `settle` asks it again, then throws.
const SETTLING: &str = r#"
shape Session
  ok: bool
  username: string
  error: string

component App
  state n = 0
  resource needed = needSession() as shape Session
  resource settled = markSettled(n) as shape Session
  action settle
    n = 1
  view
    text needed.username
"#;

/// `unknown` writes a session past an `await` of a settled promise once
/// `settle` asks it again, then throws with a kind that natively refuses the
/// commit that asked. `reader` reads the session, with `READER`: one that
/// fails without a session (`needSession`), or one that does not
/// (`remember`).
const REFUSING: &str = r#"
shape Session
  ok: bool
  username: string
  error: string

component App
  state n = 0
  resource reader = READER() as shape Session
  resource unknown = markUnknown(n) as shape Session
  action settle
    n = 1
  view
    text reader.username
"#;

/// Each counts itself in the session one past the other, then throws.
const TALLYING: &str = r#"
shape Session
  ok: bool
  username: string
  error: string

component App
  resource x = tally("x", "y") as shape Session
  resource y = tally("y", "x") as shape Session
  view
    text x.username
"#;

fn boot(src: &str, placement: Placement) -> Runner<Placed<Module>> {
    let plan = contract::compile(src).expect("the fixture's Contract compiles");
    let mut module = Module::new(HBC.to_vec(), APP, GRANTS);
    module.set_budget_ms(f64::INFINITY);
    let mut data = module.placed(placement);
    data.bind(&plan);
    data.activate().unwrap();
    let kernel = Kernel::with_monospace();
    Runner::boot(plan, data, kernel, Default::default(), "/").unwrap()
}

/// A worker's turn, run to its reply.
fn run(dispatch: Dispatch) -> Outcome {
    match dispatch {
        Dispatch::Run(Work::Now(work)) => work(),
        Dispatch::Run(Work::Later(work)) => {
            let (tx, rx) = std::sync::mpsc::channel();
            work(Reply::new(move |reply| tx.send(reply).unwrap()));
            rx.recv_timeout(Duration::from_secs(20))
                .expect("the worker's turn replied")
        }
        _ => panic!("a turn to run"),
    }
}

/// Every request answered until none is left: a worker's turn by running it,
/// the GET with 403.
fn drive(r: &mut Runner<Placed<Module>>) {
    for _ in 0..8 {
        let out = r.take_requests();
        if out.is_empty() {
            return;
        }
        for o in out {
            let outcome = match o.request.continuation {
                Some(token) => run(r.dispatch_work(token)),
                None => {
                    assert_eq!(o.request.url, "https://api.castle.xyz/ping");
                    Outcome::Response(Response {
                        status: 403,
                        headers: Vec::new(),
                        body: Vec::new(),
                    })
                }
            };
            r.fulfill(o.ticket, outcome).unwrap();
        }
    }
    panic!("the requests did not end");
}

fn username(r: &Runner<Placed<Module>>, resource: &str) -> String {
    match r.resource(resource) {
        Some(Value::Record(fields)) => fields[1].as_str().unwrap().to_string(),
        other => panic!("not a session: {other:?}"),
    }
}

#[test]
fn a_write_after_the_await_stands_when_the_answer_then_throws() {
    for placement in [Placement::Main, Placement::Worker] {
        let mut r = boot(MARKING, placement);
        drive(&mut r);
        let failed = r.failed_resources();
        assert!(
            matches!(failed[..], [("marking", why)] if why.contains("refused: HTTP 403")),
            "{placement:?}: {failed:?}"
        );
        let written: Vec<_> = (r.take_store_writes().into_iter())
            .map(|w| w.name)
            .collect();
        assert_eq!(written, [SESSION], "{placement:?}");
        assert_eq!(username(&r, "remembered"), "marked 403", "{placement:?}");
    }
}

/// On a worker the first turn lands in the commit of its reply, which the
/// failure refuses; its write stands as it does on the runner's thread.
#[test]
fn a_first_turn_s_write_stands_when_the_answer_fails() {
    for placement in [Placement::Main, Placement::Worker] {
        let mut r = boot(STAMPING, placement);
        drive(&mut r);
        r.act("stamp", vec![]).unwrap();
        drive(&mut r);
        let failed = r.failed_resources();
        assert!(
            matches!(failed[..], [("stamped", "refused now")]),
            "{placement:?}: {failed:?}"
        );
        let written: Vec<_> = (r.take_store_writes().into_iter())
            .map(|w| w.name)
            .collect();
        assert_eq!(written, [SESSION], "{placement:?}");
    }
}

/// Past an `await` of a settled promise the answer still runs in its first
/// turn, in the commit that asked on the runner's thread: what it writes
/// there asks a failed reader of the name again, as on a worker.
#[test]
fn a_write_past_an_await_of_a_settled_promise_asks_a_failed_reader_again() {
    for placement in [Placement::Main, Placement::Worker] {
        let mut r = boot(SETTLING, placement);
        drive(&mut r);
        let failed = r.failed_resources();
        assert!(
            matches!(failed[..], [("needed", "not signed in")]),
            "{placement:?}: {failed:?}"
        );
        r.act("settle", vec![]).unwrap();
        drive(&mut r);
        let failed = r.failed_resources();
        assert!(
            matches!(failed[..], [("settled", "refused settled")]),
            "{placement:?}: {failed:?}"
        );
        assert_eq!(username(&r, "needed"), "marked settled", "{placement:?}");
    }
}

/// What an answer writes past an `await` stands when its rejection refuses
/// the commit it lands in, as a browser writes it outside every commit: the
/// commit that asked, on the runner's thread, or its reply's, on a worker.
/// The write asks the readers of the name again, a failed one too: in a
/// commit due at once after the refused action, or in the one that follows a
/// refused reply.
#[test]
fn a_write_past_an_await_stands_when_the_answer_s_rejection_refuses_its_commit() {
    for (reader, fails) in [("needSession", true), ("remember", false)] {
        for placement in [Placement::Main, Placement::Worker] {
            let case = format!("{reader}, {placement:?}");
            let mut r = boot(&REFUSING.replace("READER", reader), placement);
            drive(&mut r);
            let failed = r.failed_resources();
            assert_eq!(failed.len(), usize::from(fails), "{case}: {failed:?}");
            let settled = r.act("settle", vec![]);
            assert_eq!(settled.is_err(), placement == Placement::Main, "{case}");
            drive(&mut r);
            let due = r.timer_due_ms();
            assert_eq!(due.is_some(), placement == Placement::Main, "{case}");
            if let Some(due) = due {
                r.advance(due).unwrap();
            }
            assert_eq!(r.timer_due_ms(), None, "{case}");
            assert_eq!(username(&r, "reader"), "marked unknown", "{case}");
        }
    }
}

/// Two answers that each write, before any `await`, what the other read,
/// then throw: their writes are the commits' that asked, which ask no failed
/// reader again, so the two settle after one write each.
#[test]
fn writes_before_the_first_await_ask_no_failed_reader_again() {
    for placement in [Placement::Main, Placement::Worker] {
        let mut r = boot(TALLYING, placement);
        drive(&mut r);
        let failed = r.failed_resources();
        assert!(
            matches!(failed[..], [("x", "tallied x"), ("y", "tallied y")]),
            "{placement:?}: {failed:?}"
        );
        assert_eq!(r.take_store_writes().len(), 2, "{placement:?}");
        let tally = r.store().get(SESSION).map(str::to_string);
        assert_eq!(tally.as_deref(), Some(r#"{"x":1,"y":2}"#), "{placement:?}");
    }
}
