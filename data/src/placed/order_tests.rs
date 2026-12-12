//! A lone worker's ordered set: how each reservation ends (tests).
use super::*;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// `bump` reads the kept `count` and keeps one more; a kept reply's landing
/// writes `landed`, or exhausts the VM when `exhaust` says so.
#[derive(Default)]
struct Counter {
    identity: exact_runner::ModuleIdentity,
    exhaust: bool,
    /// When set, a kept reply's landing waits for the test before it lands.
    hold: Option<Receiver<()>>,
}
impl DataSource for Counter {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::Number(0.0))
    }
    fn app_id(&self) -> &str {
        "com.exact.test"
    }
    fn grants(&self) -> &str {
        "secret.keep count\nsecret.keep landed"
    }
    fn module_identity(&self, _: &str) -> Option<exact_runner::ModuleIdentity> {
        Some(self.identity.clone())
    }
    fn answer(&mut self, store: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        let count: u32 = store.get("count").unwrap_or("0").parse().unwrap();
        store.set("count", &(count + 1).to_string())?;
        Ok(Answer::Now(Value::Number(f64::from(count + 1))))
    }
    fn module_landed(&mut self, store: &mut Store, _: u64, _: Outcome) -> Result<(), DataError> {
        if let Some(hold) = &self.hold {
            hold.recv().expect("the test releases the kept reply");
        }
        if self.exhaust {
            self.identity.retire("heap exhausted".into());
            return Err(DataError::Failed(
                exact_runner::failure::FailureCode::Error,
                "heap exhausted".into(),
                String::new(),
            ));
        }
        store.set("landed", "yes")?;
        Ok(())
    }
}

fn worker(source: Counter) -> (Placed<Counter>, Store) {
    let mut placed = Placed::new(source, Placement::Worker);
    placed.activate().unwrap();
    let store = Store::new("secret.keep count\nsecret.keep landed", []);
    (placed, store)
}

fn turn(placed: &mut Placed<Counter>, store: &mut Store, target: Target) -> u64 {
    let Answer::Later(request) = placed.answer_for(target, store, "bump", &[]).unwrap() else {
        panic!("an owner turn")
    };
    request.continuation.unwrap()
}

fn run(dispatch: Dispatch) -> Receiver<Outcome> {
    let Dispatch::Run(Work::Later(work)) = dispatch else {
        panic!("an owner turn")
    };
    let (tx, rx) = channel();
    work(Reply::new(move |outcome| {
        let _ = tx.send(outcome);
    }));
    rx
}

/// A kept reply sent to the owner now (nothing holds the Store): its
/// continuation, which the test makes differ from its kept token.
fn delivery(placed: &mut Placed<Counter>, store: &mut Store, kept: u64) -> u64 {
    placed.kept.insert(kept, Some(9));
    let continuation = placed
        .module_delivery(store, kept, Dispatch::again_outcome())
        .unwrap()
        .unwrap()
        .continuation
        .unwrap();
    assert_ne!(continuation, kept);
    continuation
}

/// Wait until `release` hands out `token`'s envelope.
fn envelope(placed: &mut Placed<Counter>, store: &Store, token: u64) -> Outcome {
    // The host dispatches the continuation first; it is held until the
    // owner's reply fills its slot.
    match placed.dispatch(token, store) {
        Dispatch::Run(Work::Now(reply)) => return reply(),
        Dispatch::Held => {}
        _ => panic!("a delivery is held or ready"),
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let mut ready = placed.release(store);
        if let Some(i) = ready.iter().position(|(t, _)| *t == token) {
            let (_, Dispatch::Run(Work::Now(reply))) = ready.remove(i) else {
                panic!("the delivery's envelope")
            };
            return reply();
        }
        assert!(Instant::now() < deadline, "{token} never came back");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Round 2's wedge: a kept reply exhausts the VM on the owner, with a turn
/// waiting behind it; the runner then drops its ticket without a second
/// `module_delivery`. The failed generation frees the Store and drops the
/// dead generation's waiters: through the host's wake (which leads to
/// `release_work`, whose `take_aborted` syncs the generation first), and on
/// the next dispatch alike.
#[test]
fn a_delivery_whose_vm_fails_does_not_hold_the_next_generation() {
    for wake in [true, false] {
        let (go, hold) = channel();
        let (mut placed, mut store) = worker(Counter {
            exhaust: true,
            hold: Some(hold),
            ..Default::default()
        });
        let (woke, heard) = channel();
        placed.abort_wake(std::sync::Arc::new(move || {
            let _ = woke.send(());
        }));
        let waiting = turn(&mut placed, &mut store, Target::Mutation(1));
        let continuation = delivery(&mut placed, &mut store, 77);
        assert!(matches!(
            placed.dispatch(continuation, &store),
            Dispatch::Held
        ));
        assert!(matches!(placed.dispatch(waiting, &store), Dispatch::Held));
        // Only now does the owner run the delivery and exhaust the VM.
        go.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while placed
            .generation
            .as_ref()
            .and_then(|g| g.failure())
            .is_none()
        {
            assert!(Instant::now() < deadline, "the delivery never ran");
            std::thread::sleep(Duration::from_millis(5));
        }
        if wake {
            heard
                .recv_timeout(Duration::from_secs(5))
                .expect("the owner's failure wakes the host");
            placed.take_aborted();
            assert!(placed.running.is_none() && placed.held.is_empty());
            assert!(placed.deliveries_of.is_empty());
            assert!(
                placed.release(&store).is_empty(),
                "the dead generation's waiter is dropped"
            );
        }
        let next = turn(&mut placed, &mut store, Target::Mutation(0));
        assert!(
            matches!(placed.dispatch(next, &store), Dispatch::Run(_)),
            "the next generation's turn runs (wake {wake})"
        );
    }
}

/// A delivery's final acknowledgement frees the Store whatever it holds (a
/// failure, `Aborted`, a refusal): the turn waiting behind it goes next.
#[test]
fn a_delivery_s_failed_acknowledgement_lets_the_next_turn_go() {
    for outcome in [
        Outcome::Failed {
            kind: exact_runner::FailureKind::Aborted,
            message: "aborted".into(),
        },
        Outcome::Failed {
            kind: exact_runner::FailureKind::Refused,
            message: "refused".into(),
        },
    ] {
        let (mut placed, mut store) = worker(Counter::default());
        let continuation = delivery(&mut placed, &mut store, 77);
        let waiting = turn(&mut placed, &mut store, Target::Mutation(1));
        assert!(matches!(placed.dispatch(waiting, &store), Dispatch::Held));
        let _ = envelope(&mut placed, &store, continuation);
        let _ = placed.module_delivery(&mut store, 77, outcome);
        let released: Vec<u64> = placed.release(&store).iter().map(|(t, _)| *t).collect();
        assert_eq!(released, [waiting]);
    }
}

/// A delivery's continuation discarded while it runs, or while it waits,
/// frees the Store; after its outcome slot was consumed too; twice is a
/// no-op.
#[test]
fn a_discarded_delivery_frees_the_store() {
    // Running, its envelope already handed out.
    let (mut placed, mut store) = worker(Counter::default());
    let continuation = delivery(&mut placed, &mut store, 77);
    let _ = envelope(&mut placed, &store, continuation);
    placed.discard(continuation);
    placed.discard(continuation);
    assert!(placed.running.is_none() && placed.deliveries_of.is_empty());
    let next = turn(&mut placed, &mut store, Target::Mutation(0));
    assert!(matches!(placed.dispatch(next, &store), Dispatch::Run(_)));

    // Waiting behind a running turn.
    let (mut placed, mut store) = worker(Counter::default());
    let a = turn(&mut placed, &mut store, Target::Mutation(0));
    let b = turn(&mut placed, &mut store, Target::Mutation(1));
    let running = run(placed.dispatch(a, &store));
    let continuation = delivery(&mut placed, &mut store, 77);
    assert!(matches!(placed.dispatch(b, &store), Dispatch::Held));
    placed.discard(continuation);
    let outcome = running.recv_timeout(Duration::from_secs(5)).unwrap();
    placed
        .parse_for(Target::Mutation(0), &mut store, "bump", &[], outcome)
        .unwrap();
    let released: Vec<u64> = placed.release(&store).iter().map(|(t, _)| *t).collect();
    assert_eq!(released, [b], "the discarded delivery never takes its turn");
}

/// A dispatched turn whose continuation is discarded leaves no stage: a
/// later call with the same key parses its own reply and frees the Store.
#[test]
fn a_discarded_dispatched_turn_leaves_no_stage_for_its_key() {
    let (mut placed, mut store) = worker(Counter::default());
    let a = turn(&mut placed, &mut store, Target::Mutation(0));
    drop(placed.dispatch(a, &store));
    placed.discard(a);
    let b = turn(&mut placed, &mut store, Target::Mutation(0));
    let outcome = run(placed.dispatch(b, &store))
        .recv_timeout(Duration::from_secs(5))
        .unwrap();
    placed
        .parse_for(Target::Mutation(0), &mut store, "bump", &[], outcome)
        .unwrap();
    assert!(placed.running.is_none(), "b's reply freed the Store");
    let c = turn(&mut placed, &mut store, Target::Mutation(1));
    assert!(matches!(placed.dispatch(c, &store), Dispatch::Run(_)));
}

/// A worker granted no Store name is one ordered set too (LLP 1027.002
/// Change 2: the worker module alone is a set).
#[test]
fn a_grantless_worker_orders_its_turns() {
    struct Bare;
    impl DataSource for Bare {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Number(0.0))
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::Unit))
        }
    }
    let mut placed = Placed::new(Bare, Placement::Worker);
    placed.activate().unwrap();
    let mut store = Store::new("", []);
    let mut started = |target| {
        let Answer::Later(r) = placed.answer_for(target, &mut store, "x", &[]).unwrap() else {
            panic!("an owner turn")
        };
        r.continuation.unwrap()
    };
    let (a, b) = (started(Target::Mutation(0)), started(Target::Mutation(1)));
    let _running = placed.dispatch(a, &store);
    assert!(matches!(placed.dispatch(b, &store), Dispatch::Held));
}

/// On an owner, a token nothing here recorded (unknown, or ended) is never
/// forwarded to the child, whose own tokens it would collide with: a built
/// source keeps its template as the child it would have reached.
#[test]
fn an_unknown_token_is_not_the_child_s() {
    #[derive(Clone)]
    struct Hears(std::sync::Arc<std::sync::Mutex<Vec<u64>>>);
    impl DataSource for Hears {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Number(0.0))
        }
        fn discard(&mut self, token: u64) {
            self.0.lock().unwrap().push(token);
        }
    }
    fn build(template: &Hears, _: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Obtain<Hears> {
        let copy = template.clone();
        Box::new(move || Ok(copy))
    }
    let heard = std::sync::Arc::default();
    let mut placed = Placed::built(
        Hears(std::sync::Arc::clone(&heard)),
        Placement::Worker,
        build,
    );
    placed.activate().unwrap();
    assert!(placed.inner.is_some(), "the template stays here");
    placed.discard(4242);
    assert!(heard.lock().unwrap().is_empty());
}

#[test]
fn an_abandoned_worker_turn_reports_in_flight_until_done_then_counts_draws_and_clocks() {
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::Duration;

    struct BlockingDraw {
        started: Option<Sender<()>>,
        release: Option<Receiver<()>>,
    }
    impl DataSource for BlockingDraw {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
        fn answer(
            &mut self,
            store: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            if source == "slow" {
                if let Some(tx) = self.started.take() {
                    let _ = tx.send(());
                }
                if let Some(rx) = self.release.take() {
                    let _ = rx.recv_timeout(Duration::from_secs(5));
                }
                store.observe_entropy();
                store.observe_entropy();
                store.observe_clock();
                return Ok(Answer::Now(Value::str("slow")));
            }
            store.observe_entropy();
            Ok(Answer::Now(Value::str("normal")))
        }
    }

    let (started_tx, started_rx) = channel();
    let (release_tx, release_rx) = channel();
    let mut placed = Placed::new(
        BlockingDraw {
            started: Some(started_tx),
            release: Some(release_rx),
        },
        Placement::Worker,
    );
    placed.activate().unwrap();
    let mut store = Store::new("", []);

    // Normal live turn: counts on the store via envelope, does not set abandoned ambient taint.
    let Answer::Later(req) = placed
        .answer_for(Target::Resource(0), &mut store, "normal", &[])
        .unwrap()
    else {
        panic!("worker turn");
    };
    let Dispatch::Run(Work::Later(work)) = placed.dispatch(req.continuation.unwrap(), &store)
    else {
        panic!("worker work");
    };
    let (tx, rx) = channel();
    work(Reply::new(move |o| {
        let _ = tx.send(o);
    }));
    let outcome = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    placed
        .parse_for(Target::Resource(0), &mut store, "normal", &[], outcome)
        .unwrap();
    assert_eq!(store.entropy_draws(), 1);
    assert_eq!(placed.ambient_taint(""), (false, false));
    assert!(!placed.abandoned_work_in_flight());

    // Abandoned turn while running: reports in flight until done, then flushes counts once.
    let Answer::Later(req) = placed
        .answer_for(Target::Resource(1), &mut store, "slow", &[])
        .unwrap()
    else {
        panic!("worker turn");
    };
    let Dispatch::Run(Work::Later(work)) = placed.dispatch(req.continuation.unwrap(), &store)
    else {
        panic!("worker work");
    };
    let (tx, rx) = channel();
    work(Reply::new(move |o| {
        let _ = tx.send(o);
    }));
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    placed.forgotten(&store, &[]);
    assert!(
        placed.abandoned_work_in_flight(),
        "still running on owner thread"
    );
    assert_eq!(placed.ambient_taint(""), (false, false));

    release_tx.send(()).unwrap();
    let outcome = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!placed.abandoned_work_in_flight());
    assert_eq!(placed.ambient_taint(""), (true, true));
    placed.dropped_reply(&mut store, &outcome);
    assert_eq!((store.entropy_draws(), store.clock_reads()), (3, 1));
    // A second dropped_reply call must not double-count the same turn.
    placed.dropped_reply(&mut store, &outcome);
    assert_eq!((store.entropy_draws(), store.clock_reads()), (3, 1));
}

#[test]
fn a_worker_s_independent_continuation_dispatches_with_its_call_id() {
    struct IndWork;
    impl exact_runner::HostWork for IndWork {}

    type Seen = Arc<Mutex<Vec<(&'static str, Option<u64>)>>>;
    struct Independent(Seen);
    impl DataSource for Independent {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
        fn answer(&mut self, store: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            self.0.lock().unwrap().push(("ask", store.call()));
            Ok(Answer::Later(
                Request::continuation::<IndWork>(7).independent(64 * 1024),
            ))
        }
        fn parse(
            &mut self,
            store: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            self.0.lock().unwrap().push(("parse", store.call()));
            Ok(Answer::Now(Value::str("done")))
        }
        fn host_continuation(&self, token: u64) -> bool {
            token == 7
        }
        fn dispatch(&mut self, _: u64, store: &Store) -> Dispatch {
            self.0.lock().unwrap().push(("dispatch", store.call()));
            Dispatch::Run(Work::Now(Box::new(|| Outcome::Storage(Vec::new()))))
        }
    }

    let send_turn = |dispatch: Dispatch| {
        let Dispatch::Run(Work::Later(work)) = dispatch else {
            panic!("expected worker turn");
        };
        let (tx, rx) = channel();
        work(Reply::new(move |o| {
            let _ = tx.send(o);
        }));
        rx.recv_timeout(Duration::from_secs(5)).unwrap()
    };

    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut placed = Placed::new(Independent(seen.clone()), Placement::Worker);
    placed.activate().unwrap();
    let mut store = Store::new("", []);
    let target = Target::Resource(0);
    store.set_call(Some(42));
    let Answer::Later(turn) = placed.answer_for(target, &mut store, "ind", &[]).unwrap() else {
        panic!("expected worker turn");
    };
    store.set_call(None);
    let env = send_turn(placed.dispatch(turn.continuation.unwrap(), &store));
    store.set_call(Some(42));
    let Answer::Later(handoff) = placed
        .parse_for(target, &mut store, "ind", &[], env)
        .unwrap()
    else {
        panic!("expected independent continuation");
    };
    store.set_call(None);
    let Dispatch::Run(Work::Now(work)) = placed.dispatch(handoff.continuation.unwrap(), &store)
    else {
        panic!("expected handed-off host work");
    };
    let reply = work();
    store.set_call(Some(42));
    let Answer::Later(resume) = placed
        .parse_for(target, &mut store, "ind", &[], reply)
        .unwrap()
    else {
        panic!("expected resume turn");
    };
    store.set_call(None);
    let done = send_turn(placed.dispatch(resume.continuation.unwrap(), &store));
    store.set_call(Some(42));
    assert_eq!(
        placed
            .parse_for(target, &mut store, "ind", &[], done)
            .unwrap(),
        Answer::Now(Value::str("done"))
    );
    assert_eq!(
        *seen.lock().unwrap(),
        [
            ("ask", Some(42)),
            ("dispatch", Some(42)),
            ("parse", Some(42))
        ]
    );
}

#[test]
fn worker_tool_independent_continuation_survives_forgotten_and_discards_cleanly() {
    struct ToolWork;
    impl exact_runner::HostWork for ToolWork {}

    struct ToolChild;
    impl DataSource for ToolChild {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            let mut request = Request::continuation::<ToolWork>(55).independent(64 * 1024);
            request.fetch = Some(55);
            Ok(Answer::Later(request))
        }
        fn host_continuation(&self, token: u64) -> bool {
            token == 55
        }
        fn dispatch(&mut self, token: u64, _: &Store) -> Dispatch {
            assert_eq!(token, 55);
            Dispatch::Run(Work::Now(Box::new(Dispatch::again_outcome)))
        }
        fn parse_tool(
            &mut self,
            _: Option<u64>,
            _: Option<u64>,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::str("ok")))
        }
    }

    let send_turn = |dispatch: Dispatch| {
        let Dispatch::Run(Work::Later(work)) = dispatch else {
            panic!("expected worker turn");
        };
        let (tx, rx) = channel();
        work(Reply::new(move |o| {
            let _ = tx.send(o);
        }));
        rx.recv_timeout(Duration::from_secs(5)).unwrap()
    };

    let mut placed = Placed::new(ToolChild, Placement::Worker);
    placed.activate().unwrap();
    let mut store = Store::default();

    // Turn 1 yields an independent host continuation for an untargeted tool.
    let Answer::Later(turn) = placed.answer(&mut store, "tool:t", &[]).unwrap() else {
        panic!("expected worker turn");
    };
    let out = send_turn(placed.dispatch(turn.continuation.unwrap(), &store));
    let Answer::Later(handoff) = placed
        .parse_tool(None, turn.continuation, &mut store, "tool:t", &[], out)
        .unwrap()
    else {
        panic!("expected handed-off tool continuation");
    };
    let token = handoff.continuation.unwrap();
    // An unrelated resource commit calling `forgotten(&store, &[])` must not drop it.
    placed.forgotten(&store, &[]);
    let Dispatch::Run(Work::Now(work)) = placed.dispatch(token, &store) else {
        panic!("worker tool continuation dropped by forgotten");
    };
    let reply = work();
    let Answer::Later(resume) = placed
        .parse_tool(handoff.fetch, Some(token), &mut store, "tool:t", &[], reply)
        .unwrap()
    else {
        panic!("expected resume turn");
    };
    let done = send_turn(placed.dispatch(resume.continuation.unwrap(), &store));
    assert_eq!(
        placed
            .parse_tool(
                resume.fetch,
                resume.continuation,
                &mut store,
                "tool:t",
                &[],
                done
            )
            .unwrap(),
        Answer::Now(Value::str("ok"))
    );

    // Discarding an untargeted tool's handed-off continuation clears both `worker_work` and `stages`.
    let Answer::Later(turn2) = placed.answer(&mut store, "tool:t", &[]).unwrap() else {
        panic!("expected worker turn");
    };
    let out2 = send_turn(placed.dispatch(turn2.continuation.unwrap(), &store));
    let Answer::Later(handoff2) = placed
        .parse_tool(None, turn2.continuation, &mut store, "tool:t", &[], out2)
        .unwrap()
    else {
        panic!("expected handed-off tool continuation");
    };
    let token2 = handoff2.continuation.unwrap();
    placed.discard(token2);
    assert!(matches!(placed.dispatch(token2, &store), Dispatch::Missing));
    assert!(placed.stages.is_empty());
}

#[test]
fn placed_worker_forwards_in_flight_call_ids_in_turn_order() {
    type Recorded = Vec<Vec<(Target, Option<u64>)>>;
    struct Track(Arc<Mutex<Recorded>>);
    impl DataSource for Track {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
        fn answer_for(
            &mut self,
            _: Target,
            _: &mut Store,
            _: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::Unit))
        }
        fn forgotten(&mut self, _: &Store, in_flight: &[exact_runner::InFlight<'_>]) {
            self.0
                .lock()
                .unwrap()
                .push(in_flight.iter().map(|f| (f.target, f.call)).collect());
        }
    }

    let heard = Arc::new(Mutex::new(Vec::new()));
    let mut placed = Placed::new(Track(heard.clone()), Placement::Worker);
    placed.activate().unwrap();
    let store = Store::new("", []);
    let (r0, s1) = (Target::Resource(0), Target::Sent(2, 7));
    placed.forgotten(
        &store,
        &[
            exact_runner::InFlight {
                target: r0,
                source: "a",
                args: &[],
                fetch: None,
                continuation: None,
                call: Some(11),
            },
            exact_runner::InFlight {
                target: s1,
                source: "b",
                args: &[],
                fetch: None,
                continuation: None,
                call: Some(22),
            },
        ],
    );
    // Flush the worker queue with a synchronous turn.
    let mut mut_store = Store::new("", []);
    let Answer::Later(turn) = placed.answer_for(r0, &mut mut_store, "a", &[]).unwrap() else {
        panic!("expected worker turn");
    };
    let Dispatch::Run(Work::Later(work)) = placed.dispatch(turn.continuation.unwrap(), &mut_store)
    else {
        panic!("expected worker work");
    };
    let (tx, rx) = channel();
    work(Reply::new(move |o| {
        let _ = tx.send(o);
    }));
    let _ = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(
        *heard.lock().unwrap(),
        [vec![(r0, Some(11)), (s1, Some(22))]]
    );
}
