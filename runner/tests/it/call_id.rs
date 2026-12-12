use exact_kernel::Kernel;
use exact_runner::{DataSource, Dispatch, Message, Outcome, Response, Runner, Work};

#[path = "../../../logic/tests/fixtures/call_ids.rs"]
mod call_ids;

const APP: &str = "component App
  state tag = \"first\"
  state ktag = \"k1\"
  state div = 1
  resource item = chain(\"http://127.0.0.1/reply\", tag) as shape string
  resource kept = keep(\"http://127.0.0.1/keep\", ktag) as shape string
  resource f = feed(ktag) as shape string
  resource c = cont() as shape string
  resource g = guard(1 / div) as shape string
  mutation kick as shape string
  mutation par as shape string parallel
  action rr
    refresh item
    div = 0
  action ks
    ktag = \"k2\"
  action kr
    ktag = \"k3\"
    div = 0
  action rep
    send kick = replace()
  action fr
    tag = \"after\"
    refresh item
  action ps
    send par = cont()
  view
    text `${item} ${kept} ${f} ${c} ${g}`
";

fn next<D: DataSource>(r: &mut Runner<D>, ticket: u64, out: Outcome) -> exact_runner::RequestOut {
    r.fulfill(ticket, out).unwrap();
    r.take_requests().remove(0)
}

fn run_cont<D: DataSource>(r: &mut Runner<D>, q: &exact_runner::RequestOut) {
    let Dispatch::Run(Work::Now(w)) = r.dispatch_work(q.request.continuation.unwrap()) else {
        panic!("expected continuation");
    };
    r.fulfill(q.ticket, w()).unwrap();
}

#[test]
fn runner_call_ids_survive_refused_refresh_kept_request_replacement_and_stream_turns() {
    let mut src = call_ids::CallIds::default();
    src.reset_on_replace = true;
    let log = src.log.clone();
    let forgotten_log = src.forgotten_log.clone();
    let plan = contract::compile(APP).unwrap();
    let (h, k) = (crate::boxed(src), Kernel::with_monospace());
    let mut r = Runner::boot(plan, h, k, Default::default(), "/").unwrap();
    let state = |r: &Runner<_>| {
        serde_json::from_str::<serde_json::Value>(&exact_runner::agent::state(r)).unwrap()
    };
    let io = |b: &str| Outcome::Storage(b.into());
    let ok = |b: &str| {
        let body = b.into();
        Outcome::Response(Response {
            status: 200,
            headers: vec![],
            body,
        })
    };
    let msg = |d: &str| {
        Outcome::Message(Message {
            data: d.into(),
            ..Default::default()
        })
    };
    let [read, kept, stream, cont]: [_; 4] = r.take_requests().try_into().unwrap();
    // Boot asked item=1, kept=2, f=3, c=4, g=5. `dispatch` receives each
    // continuation's own call id (4 for c, 6 for the parallel send); c's reply
    // still carries call 4.
    let Dispatch::Run(Work::Now(first)) = r.dispatch_work(1) else {
        panic!("expected continuation");
    };
    r.act("ps", vec![]).unwrap();
    let send = r.take_requests().remove(0);
    run_cont(&mut r, &send);
    r.fulfill(cont.ticket, first()).unwrap();
    assert_eq!(state(&r)["resources"]["c"], "Some(4)");
    // (a) storage read -> fetch -> refused refresh (asks item=7 before g traps) -> reply meets call 1.
    let fetch = next(&mut r, read.ticket, io("{}"));
    assert!(r.act("rr", vec![]).is_err());
    assert_eq!(forgotten_log.lock().unwrap().last(), Some(&vec![1, 2, 3]));
    let write = next(&mut r, fetch.ticket, ok("a"));
    r.fulfill(write.ticket, io("null")).unwrap();
    assert_eq!(state(&r)["resources"]["item"], "Resource(0):1:first:a");
    // f's mapper yields a turn under call 3; ks keeps kept (8) and f (9); kr's keep (10, 11) is refused.
    // The turn's dispatch and reply stay call 3's; f's next frame is call 9's.
    let turn = next(&mut r, stream.ticket, msg("yield"));
    r.act("ks", vec![]).unwrap();
    assert_eq!(forgotten_log.lock().unwrap().last(), Some(&vec![3, 8, 9]));
    assert!(r.take_requests().is_empty() && r.act("kr", vec![]).is_err());
    assert_eq!(forgotten_log.lock().unwrap().last(), Some(&vec![3, 8, 9]));
    run_cont(&mut r, &turn);
    r.fulfill(stream.ticket, msg("next")).unwrap();
    let want = "ask:Some(3),dispatch:Some(4),dispatch:Some(6),frame1:Some(3),ask:Some(9),ask:Some(11),dispatch:Some(3),turn:Some(3),frame2:Some(9)";
    assert_eq!(log.lock().unwrap().join(","), want);
    // (b) kept's reply meets the call that kept it (8), restored after refused call 10.
    let write = next(&mut r, kept.ticket, ok("b"));
    r.fulfill(write.ticket, io("null")).unwrap();
    assert_eq!(state(&r)["resources"]["kept"], "Resource(1):8:k2:b");
    // (c) An instance replaced between ask (12) and reply fails call 12; the next id is higher.
    let ask = |r: &mut Runner<_>| {
        r.act("fr", vec![]).unwrap();
        let read = r.take_requests().remove(0).ticket;
        next(r, read, io("{}"))
    };
    let stale = ask(&mut r);
    assert!(r.act("rep", vec![]).is_err());
    r.fulfill(stale.ticket, ok("stale")).unwrap();
    assert_eq!(r.failed_resources()[0].1, "unknown call 12");
    let fetch = ask(&mut r);
    let write = next(&mut r, fetch.ticket, ok("new"));
    r.fulfill(write.ticket, io("null")).unwrap();
    let item = state(&r)["resources"]["item"].as_str().unwrap().to_owned();
    let call: u64 = item.split(':').nth(1).unwrap().parse().unwrap();
    assert!(call > 12 && item.ends_with(":after:new"), "{item}");
}

#[test]
fn runner_forgotten_carries_call_ids_for_unmount_and_equal_arg_refresh() {
    const RETIRE_APP: &str = "component App
  state show = true
  state tag = \"keep\"
  resource root = chain(\"http://127.0.0.1/reply\", tag) as shape string
  mutation snap as shape string
  action hide
    show = false
  action bounce
    refresh root
  action inspect
    send snap = parked()
  view
    column
      text `${root} ${match snap { case some(v) => v, case none => \"\" }}`
      if show
        Child(tag=\"gone\")
component Child
  props
    tag: string
  resource leaf = chain(\"http://127.0.0.1/reply\", tag) as shape string
  view
    text leaf
";
    let src = call_ids::CallIds::default();
    let forgotten_log = src.forgotten_log.clone();
    let plan = contract::compile(RETIRE_APP).unwrap();
    let mut r = Runner::boot(
        plan,
        crate::boxed(src),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let state = |r: &Runner<_>| {
        serde_json::from_str::<serde_json::Value>(&exact_runner::agent::state(r)).unwrap()
    };
    assert_eq!(r.take_requests().len(), 2);
    // Boot asked root=1 and Child's leaf=2.
    r.act("inspect", vec![]).unwrap();
    assert_eq!(state(&r)["slots"]["snap"], "[1, 2]");
    // Unmounting Child drops leaf (call 2) and keeps root (call 1).
    r.act("hide", vec![]).unwrap();
    assert_eq!(forgotten_log.lock().unwrap().last(), Some(&vec![1]));
    r.act("inspect", vec![]).unwrap();
    assert_eq!(state(&r)["slots"]["snap"], "[1]");
    // Equal-argument refresh replaces root (call 1) with a newer call id.
    r.act("bounce", vec![]).unwrap();
    assert_eq!(r.take_requests().len(), 1);
    let live = forgotten_log.lock().unwrap().last().cloned().unwrap();
    assert_eq!(live.len(), 1);
    assert!(live[0] > 2, "expected newer call id, got {live:?}");
    r.act("inspect", vec![]).unwrap();
    assert_eq!(state(&r)["slots"]["snap"], format!("[{}]", live[0]));
}

#[test]
fn panic_in_data_source_call_restores_store_call_id() {
    use exact_runner::{Answer, DataError, HostWork, Request, Store, Target, Value};
    use std::cell::Cell;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    struct LocalWork;
    impl HostWork for LocalWork {}

    struct Boom {
        panic_ask: Cell<bool>,
        panic_dispatch: Cell<bool>,
    }
    impl DataSource for Boom {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
        fn answer_for(
            &mut self,
            _: Target,
            store: &mut Store,
            _: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            assert!(store.call().is_some());
            if self.panic_ask.replace(false) {
                panic!("ask boom");
            }
            Ok(Answer::Later(Request::continuation::<LocalWork>(9)))
        }
        fn dispatch(&mut self, _: u64, store: &Store) -> Dispatch {
            assert!(store.call().is_some());
            if self.panic_dispatch.replace(false) {
                panic!("dispatch boom");
            }
            Dispatch::Run(Work::Now(Box::new(|| Outcome::Storage(Vec::new()))))
        }
        fn parse_for(
            &mut self,
            _: Target,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::str("ok")))
        }
    }

    let plan = contract::compile(
        "component App
  state n = 0
  resource x = boom(n) as shape string
  action bump
    n = n + 1
  view
    text `${x}`
",
    )
    .unwrap();
    let src = Boom {
        panic_ask: Cell::new(false),
        panic_dispatch: Cell::new(true),
    };
    let mut r = Runner::boot(plan, src, Kernel::with_monospace(), Default::default(), "/").unwrap();
    let req = r.take_requests().remove(0);
    // Panic during `dispatch` unwinds cleanly and clears `store.call()`.
    assert!(catch_unwind(AssertUnwindSafe(|| {
        let _ = r.dispatch_work(req.request.continuation.unwrap());
    }))
    .is_err());
    assert_eq!(r.store().call(), None);
    // A subsequent dispatch succeeds without tripping the `store.call() == None` assertion.
    assert!(matches!(
        r.dispatch_work(req.request.continuation.unwrap()),
        Dispatch::Run(_)
    ));

    // Panic during `answer_for` also clears `store.call()`.
    r.data().panic_ask.set(true);
    assert!(catch_unwind(AssertUnwindSafe(|| {
        let _ = r.act("bump", vec![]);
    }))
    .is_err());
    assert_eq!(r.store().call(), None);
}
