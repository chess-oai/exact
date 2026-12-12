use super::*;

#[test]
fn a_built_worker_keeps_its_template_here_and_builds_its_instance_on_the_owner() {
    fn build(
        template: &Threaded,
        _: Arc<std::sync::atomic::AtomicBool>,
    ) -> crate::placed::Obtain<Threaded> {
        let calls = template.calls.clone();
        Box::new(move || {
            calls.lock().unwrap().push(format!(
                "built:{}",
                std::thread::current().name().unwrap_or("?")
            ));
            Ok(Threaded { calls })
        })
    }
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut placed = Placed::built(
        Threaded {
            calls: calls.clone(),
        },
        Placement::Worker,
        build,
    );
    placed.activate().unwrap();
    let mut store = Store::new("secret.keep rust\nsecret.keep shared", []);
    let t = token(placed.answer(&mut store, "now", &[]).unwrap());
    let outcome = run(placed.dispatch(t, &store));
    let v = value_of(placed.parse(&mut store, "now", &[], outcome));
    assert_eq!(v.as_str(), Some("+"));
    assert_eq!(calls.lock().unwrap()[0], "built:exact-owner");
    // The template stays: replacement and validation go through it.
    assert!(placed.query("x", &[]).is_ok());
    placed.activate_for_validation().unwrap();
    assert_eq!(placed.placement(), Placement::Main);
    assert!(matches!(
        placed.answer(&mut store, "now", &[]).unwrap(),
        Answer::Now(_)
    ));
}

struct Rust(&'static str);

impl DataSource for Rust {
    fn app_id(&self) -> &str {
        self.0
    }

    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::Number(4.0))
    }

    /// The candidate names what `receipt` says: this source's id again, the base app, or another app.
    fn replacement(&self, _: &[u8], receipt: &str, _: Vec<u8>) -> Result<Self, DataError> {
        Ok(Self(match receipt {
            "same" => self.0,
            "base" => "com.exact.test",
            _ => "com.example.other",
        }))
    }
}

#[test]
fn a_placed_source_composes_under_the_modules_resolved_id() {
    let js = Source::new("js");
    let unnamed = Placed::new(Rust(""), Placement::Main);
    assert!(Mixed::new(js.clone(), unnamed, &["js"], &["rust"]).is_err());
    let named = Placed::new(Rust(""), Placement::Main).named("com.exact.test", None);
    let mut mixed = Mixed::new(js.clone(), named, &["js"], &["rust"]).unwrap();
    assert_eq!(mixed.app_id(), "com.exact.test");
    assert_eq!(mixed.query("rust", &[]).unwrap(), Value::Number(4.0));
    let mut js = js;
    js.id = "com.exact.test.dev".into();
    let placed = |id| Placed::new(Rust(id), Placement::Main).named(&js.id, Some("com.exact.test"));
    let mixed = Mixed::new(js.clone(), placed("com.exact.test"), &["js"], &["rust"]).unwrap();
    assert_eq!(mixed.app_id(), js.id);
    // A replacement naming the base or the variant keeps the variant's id, and one naming another app its own.
    let replaced = |id, receipt| placed(id).replacement(&[], receipt, Vec::new()).unwrap();
    assert_eq!(replaced("com.exact.test", "same").app_id(), js.id);
    assert_eq!(replaced("com.exact.test.dev", "base").app_id(), js.id);
    assert_eq!(replaced("", "base").app_id(), js.id);
    assert_eq!(
        replaced("com.exact.test", "other").app_id(),
        "com.example.other"
    );
    let other = placed("com.example.other");
    assert_eq!(other.app_id(), "com.example.other");
    assert!(Mixed::new(js, other, &["js"], &["rust"]).is_err());
}

#[test]
fn mixed_ambient_taint_aggregates_both_children_and_counts_dropped_inline_ordered_turns() {
    struct Tainted(&'static str, bool, bool);
    impl DataSource for Tainted {
        fn app_id(&self) -> &str {
            "com.exact.test"
        }
        fn grants(&self) -> &str {
            "secret.keep shared\n"
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
        fn answer(&mut self, store: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            store.observe_entropy();
            store.observe_clock();
            Ok(Answer::Now(Value::str(self.0)))
        }
        fn ambient_taint(&self, _: &str) -> (bool, bool) {
            (self.1, self.2)
        }
    }

    // Empty source name aggregates both children for render-wide taint checks.
    let mixed = Mixed::new(
        Tainted("js", true, false),
        Tainted("rust", false, true),
        &["js"],
        &["rust"],
    )
    .unwrap();
    assert_eq!(mixed.ambient_taint(""), (true, true));
    assert_eq!(mixed.ambient_taint("js"), (true, false));
    assert_eq!(mixed.ambient_taint("rust"), (false, true));

    // Inline child in an ordered set with a worker child: a let-go turn still counts its draws.
    let mut worker = Placed::new(Tainted("rust", false, false), Placement::Worker);
    worker.activate().unwrap();
    let mut mixed = Mixed::new(Tainted("js", false, false), worker, &["js"], &["rust"]).unwrap();
    let mut store = Store::new("secret.keep shared\n", []);
    let Answer::Later(req) = mixed
        .answer_for(exact_runner::Target::Resource(0), &mut store, "js", &[])
        .unwrap()
    else {
        panic!("ordered turn");
    };
    let outcome = run(mixed.dispatch(req.continuation.unwrap(), &store));
    // Let go before parsing the inline ordered turn's envelope.
    mixed.forgotten(&store, &[]);
    assert_eq!((store.entropy_draws(), store.clock_reads()), (1, 1));
    assert_eq!(mixed.ambient_taint(""), (true, true));
    assert_eq!(mixed.ambient_taint("js"), (true, true));
    assert_eq!(mixed.ambient_taint("rust"), (false, false));
    // A subsequent dropped_reply does not double-count.
    mixed.dropped_reply(&mut store, &outcome);
    assert_eq!((store.entropy_draws(), store.clock_reads()), (1, 1));
}

#[test]
fn a_private_app_keeps_no_worker_or_mixed_answer_that_called_native_code() {
    use exact_plan::{builder::PlanBuilder, TypeKind};
    use exact_runner::Runner;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct NativeProbe {
        ready: Arc<AtomicBool>,
        calls_native: bool,
    }
    impl DataSource for NativeProbe {
        fn app_id(&self) -> &str {
            "com.exact.test"
        }
        fn grants(&self) -> &str {
            "secret.keep shared\ndevice.health-read purpose.health\n"
        }
        fn ready(&self) -> bool {
            self.ready.load(Ordering::Acquire)
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!("the fixture implements answer")
        }
        fn answer(&mut self, store: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            let _ = store.get("shared");
            if self.calls_native {
                store.observe_native_call();
            }
            Ok(Answer::Now(Value::str(if self.calls_native {
                "private-native"
            } else {
                "safe-store"
            })))
        }
    }

    struct Idle;
    impl DataSource for Idle {
        fn app_id(&self) -> &str {
            "com.exact.test"
        }
        fn grants(&self) -> &str {
            "secret.keep shared\n"
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
    }

    enum PlacedOrMixed {
        Worker(Placed<NativeProbe>),
        Mixed(Mixed<NativeProbe, Placed<Idle>>),
    }
    impl DataSource for PlacedOrMixed {
        fn app_id(&self) -> &str {
            match self {
                Self::Worker(d) => d.app_id(),
                Self::Mixed(d) => d.app_id(),
            }
        }
        fn grants(&self) -> &str {
            match self {
                Self::Worker(d) => d.grants(),
                Self::Mixed(d) => d.grants(),
            }
        }
        fn activate(&mut self) -> Result<(), DataError> {
            match self {
                Self::Worker(d) => d.activate(),
                Self::Mixed(d) => d.activate(),
            }
        }
        fn ready(&self) -> bool {
            match self {
                Self::Worker(d) => d.ready(),
                Self::Mixed(d) => d.ready(),
            }
        }
        fn placement(&self) -> Placement {
            match self {
                Self::Worker(d) => d.placement(),
                Self::Mixed(d) => d.placement(),
            }
        }
        fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
            match self {
                Self::Worker(d) => d.query(source, args),
                Self::Mixed(d) => d.query(source, args),
            }
        }
        fn answer_for(
            &mut self,
            target: exact_runner::Target,
            store: &mut Store,
            source: &str,
            args: &[Value],
        ) -> Result<Answer, DataError> {
            match self {
                Self::Worker(d) => d.answer_for(target, store, source, args),
                Self::Mixed(d) => d.answer_for(target, store, source, args),
            }
        }
        fn parse_fetch_for(
            &mut self,
            target: exact_runner::Target,
            fetch: Option<u64>,
            store: &mut Store,
            source: &str,
            args: &[Value],
            outcome: Outcome,
        ) -> Result<Option<Answer>, DataError> {
            match self {
                Self::Worker(d) => d.parse_fetch_for(target, fetch, store, source, args, outcome),
                Self::Mixed(d) => d.parse_fetch_for(target, fetch, store, source, args, outcome),
            }
        }
        fn dispatch(&mut self, token: u64, store: &Store) -> Dispatch {
            match self {
                Self::Worker(d) => d.dispatch(token, store),
                Self::Mixed(d) => d.dispatch(token, store),
            }
        }
        fn release(&mut self, store: &Store) -> Vec<(u64, Dispatch)> {
            match self {
                Self::Worker(d) => d.release(store),
                Self::Mixed(d) => d.release(store),
            }
        }
    }

    let make_plan = || {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let text = b.primitive(TypeKind::String);
        let r = b.resource("answer", "probe", &[], text, Some(&Value::str("loading")));
        b.set_resource_initial_args(r, &[]);
        b.node(
            exact_kernel::NodeType::View as u8,
            None,
            None,
            0,
            &[],
            &[],
            None,
        );
        let mut plan = b.finish().unwrap();
        plan.resources[0].reader = true;
        plan.resources[0].keep = true;
        plan
    };

    for is_mixed in [false, true] {
        for calls_native in [true, false] {
            let ready = Arc::new(AtomicBool::new(false));
            let probe = NativeProbe {
                ready: ready.clone(),
                calls_native,
            };
            let data = if is_mixed {
                let rust = Placed::new(Idle, Placement::Worker);
                PlacedOrMixed::Mixed(Mixed::new(probe, rust, &["probe"], &["idle"]).unwrap())
            } else {
                PlacedOrMixed::Worker(Placed::new(probe, Placement::Worker))
            };
            let mut r = Runner::boot_stored(
                make_plan(),
                data,
                exact_kernel::Kernel::with_monospace(),
                Vec::new(),
                Default::default(),
                "/",
            )
            .unwrap();
            r.data().activate().unwrap();
            ready.store(true, Ordering::Release);
            r.data_ready().unwrap();
            let requests = r.take_requests();
            assert_eq!(requests.len(), 1, "is_mixed={is_mixed}");
            let outcome = run(r.dispatch_work(turn_token(&requests[0])));
            r.fulfill(requests[0].ticket, outcome).unwrap();

            let kept = r
                .store()
                .snapshot()
                .into_iter()
                .any(|(name, _)| name == format!("{}answer", Store::KEPT));
            let not_kept_logs = r
                .journal()
                .filter(|line| line.contains("not kept: resource `answer`"))
                .count();
            if calls_native {
                assert_eq!(resource(&r, "answer"), "private-native");
                assert!(
                    !kept,
                    "native call must not persist kept answer (is_mixed={is_mixed})"
                );
                assert_eq!(not_kept_logs, 1, "is_mixed={is_mixed}");
            } else {
                assert_eq!(resource(&r, "answer"), "safe-store");
                assert!(
                    kept,
                    "marked non-native answer should persist (is_mixed={is_mixed})"
                );
                assert_eq!(not_kept_logs, 0, "is_mixed={is_mixed}");
            }
        }
    }
}

/// A worker child that logs the call id each ask, dispatch and parse sees
/// (and `shared` at dispatch, reading the clock there): its first turn waits
/// on a timer, whose turn answers.
#[derive(Default)]
struct Timed(Rc<RefCell<Vec<String>>>);

impl DataSource for Timed {
    fn placement(&self) -> Placement {
        Placement::Worker
    }
    fn app_id(&self) -> &str {
        "com.exact.test"
    }
    fn grants(&self) -> &str {
        "secret.keep shared"
    }
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::Unit)
    }
    fn answer(&mut self, store: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        self.0.borrow_mut().push(format!("ask:{:?}", store.call()));
        Ok(Answer::Later(Request::continuation::<TestWork>(1)))
    }
    fn parse(
        &mut self,
        store: &mut Store,
        _: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        self.0
            .borrow_mut()
            .push(format!("parse:{:?}", store.call()));
        envelope::apply(outcome, store, &mut Vec::new())
    }
    fn dispatch(&mut self, token: u64, store: &Store) -> Dispatch {
        store.observe_clock();
        let shared = store.get("shared").unwrap_or("-");
        self.0
            .borrow_mut()
            .push(format!("dispatch:{:?}:{shared}", store.call()));
        let answer = match token {
            1 => Answer::Later(Request::continuation::<TestWork>(2).due(10)),
            _ => Answer::Now(Value::Unit),
        };
        let outcome = envelope::encode(Ok(answer), &mut Store::new(self.grants(), []), vec![]);
        Dispatch::Run(Work::Now(Box::new(move || outcome)))
    }
}

#[test]
fn a_held_worker_turn_asks_and_dispatches_under_its_call() {
    use exact_runner::Target;
    let timed = Timed::default();
    let seen = timed.0.clone();
    let mut mixed = Mixed::new(timed, Source::new("rust"), &["timed"], &["rustsecret"]).unwrap();
    let mut store = Store::new("secret.keep rust\nsecret.keep shared", []);
    let (worker, main) = (Target::Resource(0), Target::Resource(1));
    // The worker's turn `held`, of call 1, waits behind a main child's turn
    // and is released, as the runner releases it, with no outer call set.
    let behind_main = |mixed: &mut Mixed<Timed, Source>, store: &mut Store, held, shared| {
        store.set_call(Some(2));
        let first = token(mixed.answer_for(main, store, "rustsecret", &[]).unwrap());
        store.set_call(None);
        let first = mixed.dispatch(first, store);
        assert!(matches!(mixed.dispatch(held, store), Dispatch::Held));
        store.set_call(Some(2));
        value_of(mixed.parse_for(main, store, "rustsecret", &[], run(first)));
        store.set("shared", shared).unwrap();
        store.set_call(None);
        let (released, dispatch) = mixed.release(store).pop().expect("the held turn");
        assert_eq!(released, held);
        store.set_call(Some(1));
        mixed.parse_for(worker, store, "timed", &[], run(dispatch))
    };
    store.set_call(Some(1));
    let asked = token(mixed.answer_for(worker, &mut store, "timed", &[]).unwrap());
    let timer = token(behind_main(&mut mixed, &mut store, asked, "v1").unwrap());
    let answer = behind_main(&mut mixed, &mut store, timer, "v2");
    assert_eq!(value_of(answer), Value::Unit);
    assert_eq!(
        *seen.borrow(),
        [
            "ask:Some(1)",
            "dispatch:Some(1):v1",
            "parse:Some(1)",
            "dispatch:Some(1):v2",
            "parse:Some(1)",
        ]
    );
    // Each dispatch read the clock of the store it was handed, the committed one.
    assert_eq!(store.clock_reads(), 2);
}

#[test]
fn panic_in_mixed_worker_dispatch_restores_outer_call_id() {
    use exact_runner::Target;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    struct BoomWorker;
    impl DataSource for BoomWorker {
        fn placement(&self) -> Placement {
            Placement::Worker
        }
        fn app_id(&self) -> &str {
            "com.exact.test"
        }
        fn grants(&self) -> &str {
            "secret.keep shared"
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            Ok(Answer::Later(Request::continuation::<TestWork>(1)))
        }
        fn dispatch(&mut self, _: u64, store: &Store) -> Dispatch {
            assert_eq!(store.call(), Some(1));
            panic!("worker dispatch boom");
        }
    }

    let mut mixed =
        Mixed::new(BoomWorker, Source::new("rust"), &["boom"], &["rustsecret"]).unwrap();
    let mut store = Store::new("secret.keep rust\nsecret.keep shared", []);
    store.set_call(Some(1));
    let tok = token(
        mixed
            .answer_for(Target::Resource(0), &mut store, "boom", &[])
            .unwrap(),
    );
    store.set_call(Some(99));
    assert!(catch_unwind(AssertUnwindSafe(|| {
        let _ = mixed.dispatch(tok, &store);
    }))
    .is_err());
    assert_eq!(store.call(), Some(99));
}

#[test]
fn mixed_inline_main_child_preserves_fetch_body_pull_in_ordered_set() {
    use exact_runner::response_body::{BodyDelivery, BodyPull, BodyReader, PullMode};

    struct PullWork;
    impl exact_runner::HostWork for PullWork {}

    struct StubReader;
    impl BodyReader for StubReader {
        fn read(&self, _: PullMode) -> Outcome {
            Outcome::FetchBody(BodyDelivery::Chunk(Vec::new()))
        }
        fn pull(&self, _: PullMode, reply: exact_runner::Reply) {
            reply.send(Outcome::FetchBody(BodyDelivery::Chunk(Vec::new())));
        }
        fn cancel(&self) {}
    }

    struct BodyPullSource;
    impl DataSource for BodyPullSource {
        fn app_id(&self) -> &str {
            "com.exact.test"
        }
        fn grants(&self) -> &str {
            "secret.keep shared\n"
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            let mut request = Request::continuation::<PullWork>(7).independent(64 * 1024);
            request.fetch = Some(7);
            request.fetch_body_pull = Some(BodyPull {
                body: Arc::new(StubReader),
                mode: PullMode::Collect,
            });
            Ok(Answer::Later(request))
        }
    }

    struct WorkerRust;
    impl DataSource for WorkerRust {
        fn app_id(&self) -> &str {
            "com.exact.test"
        }
        fn grants(&self) -> &str {
            "secret.keep shared\n"
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
    }

    let mut worker = Placed::new(WorkerRust, Placement::Worker);
    worker.activate().unwrap();
    let mut mixed = Mixed::new(BodyPullSource, worker, &["js"], &["rust"]).unwrap();
    let mut store = Store::new("secret.keep shared\n", []);
    let target = exact_runner::Target::Resource(0);
    let Answer::Later(turn) = mixed.answer_for(target, &mut store, "js", &[]).unwrap() else {
        panic!("expected ordered turn for Main child sharing secret.keep with Worker child");
    };
    let outcome = run(mixed.dispatch(turn.continuation.unwrap(), &store));
    let Answer::Later(pull) = mixed
        .parse_fetch_for(target, turn.fetch, &mut store, "js", &[], outcome)
        .unwrap()
        .unwrap()
    else {
        panic!("expected body pull after ordered turn");
    };
    assert!(
        pull.fetch_body_pull.is_some(),
        "Mixed must preserve fetch_body_pull across an inline Main child's ordered turn envelope"
    );
}

/// A worker child whose own work asks for keepalive.
struct KeptAlive(Request);

impl DataSource for KeptAlive {
    fn placement(&self) -> Placement {
        Placement::Worker
    }
    fn app_id(&self) -> &str {
        "com.exact.test"
    }
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::Unit)
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Ok(Answer::Later(self.0.clone()))
    }
}

#[test]
fn keepalive_on_a_worker_child_s_work_reaches_parse_refused_on_its_own_lane() {
    let work = || Request::continuation::<TestWork>(1);
    for (asked, why) in [
        (
            work().independent(4096).keepalive(),
            "keepalive: only HTTP takes keepalive",
        ),
        (
            work().timeout(5_000).keepalive(),
            "only HTTP takes a timeout",
        ),
    ] {
        let ordered = asked.is_ordered();
        let mut mixed =
            Mixed::new(KeptAlive(asked), Source::new("rust"), &["kept"], &["rust"]).unwrap();
        let mut store = Store::new("secret.keep rust", []);
        let target = exact_runner::Target::Resource(0);
        let turn = token(mixed.answer_for(target, &mut store, "kept", &[]).unwrap());
        let outcome = run(mixed.dispatch(turn, &store));
        let Answer::Later(crossed) = envelope::apply(outcome, &mut store, &mut Vec::new()).unwrap()
        else {
            panic!("a request for the host to refuse");
        };
        let refusal = crossed.timeout_refusal().or(crossed.keepalive_refusal());
        assert_eq!(refusal, Some(why));
        assert_eq!(crossed.is_ordered(), ordered, "{why}");
    }
}

/// A main member of an ordered set runs its first turn at dispatch, so the
/// turn lands in the commit of its reply, which its failure refuses. On the
/// runner's thread the commit that asked would stand (LLP 1027.000 D3), so
/// what the turn wrote stands here too.
#[test]
fn an_ordered_first_turn_that_fails_leaves_its_writes_standing() {
    let (js, rust) = (Source::new("js"), Source::new("rust"));
    let mut mixed = Mixed::new(Proxy::new(js), rust, &["js"], &["failing"]).unwrap();
    let grants = "secret.keep js\nsecret.keep rust\nsecret.keep shared";
    let mut store = Store::new(grants, []);
    let t = token(mixed.answer(&mut store, "failing", &[]).unwrap());
    let outcome = run(mixed.dispatch(t, &store));
    assert!(mixed.parse(&mut store, "failing", &[], outcome).is_err());
    assert_eq!(store.get("rust"), Some("written"));
    assert!(store.take_stand_writes());
}

#[test]
fn mixed_ordered_set_preserves_continuation_for_more_requests_without_leaking() {
    use exact_runner::response_body::{BodyDelivery, BodyPull, BodyReader, PullMode};

    struct PullWork;
    impl exact_runner::HostWork for PullWork {}

    struct StubReader;
    impl BodyReader for StubReader {
        fn read(&self, _: PullMode) -> Outcome {
            Outcome::FetchBody(BodyDelivery::Chunk(Vec::new()))
        }
        fn pull(&self, _: PullMode, reply: exact_runner::Reply) {
            reply.send(Outcome::FetchBody(BodyDelivery::Chunk(Vec::new())));
        }
        fn cancel(&self) {}
    }

    struct TwoPulls {
        more: Option<Request>,
        seen_fetches: Vec<Option<u64>>,
    }
    impl DataSource for TwoPulls {
        fn app_id(&self) -> &str {
            "com.exact.test"
        }
        fn grants(&self) -> &str {
            "secret.keep shared\n"
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
        fn answer_for(
            &mut self,
            _: exact_runner::Target,
            _: &mut Store,
            _: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            let pull = |id| {
                let mut r = Request::continuation::<PullWork>(id).independent(64 * 1024);
                r.fetch = Some(id);
                r.fetch_body_pull = Some(BodyPull {
                    body: Arc::new(StubReader),
                    mode: PullMode::Collect,
                });
                r
            };
            self.more = Some(pull(12));
            Ok(Answer::Later(pull(11)))
        }
        fn more_for(&mut self, _: exact_runner::Target) -> Vec<Request> {
            self.more.take().into_iter().collect()
        }
        fn dispatch(&mut self, _: u64, _: &Store) -> Dispatch {
            Dispatch::Run(Work::Now(Box::new(|| {
                Outcome::FetchBody(BodyDelivery::Chunk(Vec::new()))
            })))
        }
        fn parse_fetch_for(
            &mut self,
            _: exact_runner::Target,
            fetch: Option<u64>,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Option<Answer>, DataError> {
            self.seen_fetches.push(fetch);
            if self.seen_fetches.len() < 2 {
                Ok(None)
            } else {
                Ok(Some(Answer::Now(Value::str("both"))))
            }
        }
    }

    struct WorkerRust;
    impl DataSource for WorkerRust {
        fn app_id(&self) -> &str {
            "com.exact.test"
        }
        fn grants(&self) -> &str {
            "secret.keep shared\n"
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
    }

    let mut worker = Placed::new(WorkerRust, Placement::Worker);
    worker.activate().unwrap();
    let mut mixed = Mixed::new(
        TwoPulls {
            more: None,
            seen_fetches: Vec::new(),
        },
        worker,
        &["js"],
        &["rust"],
    )
    .unwrap();
    let mut store = Store::new("secret.keep shared\n", []);
    let target = exact_runner::Target::Resource(0);
    let Answer::Later(turn) = mixed.answer_for(target, &mut store, "js", &[]).unwrap() else {
        panic!("expected ordered turn");
    };
    let outcome = run(mixed.dispatch(turn.continuation.unwrap(), &store));
    let Answer::Later(first) = mixed
        .parse_fetch_for(target, turn.fetch, &mut store, "js", &[], outcome)
        .unwrap()
        .unwrap()
    else {
        panic!("expected first pull");
    };
    let more = mixed.more_for(target);
    assert_eq!(more.len(), 1);
    let second = &more[0];
    assert!(first.fetch_body_pull.is_some());
    assert!(second.fetch_body_pull.is_some());
    assert!(second.continuation.is_some());

    // Deliver the `more` pull directly without dispatching its continuation first so
    // `continuations` still holds its entry; `Stage::Yielded(Some(outer))` must
    // consume that entry rather than leaking it.
    let resume1 = mixed
        .parse_fetch_for(
            target,
            second.fetch,
            &mut store,
            "js",
            &[],
            Outcome::FetchBody(BodyDelivery::Chunk(Vec::new())),
        )
        .unwrap()
        .unwrap();
    let Answer::Later(resume1) = resume1 else {
        panic!("expected resume turn for second pull");
    };
    let out1 = run(mixed.dispatch(resume1.continuation.unwrap(), &store));
    assert!(mixed
        .parse_fetch_for(target, resume1.fetch, &mut store, "js", &[], out1)
        .unwrap()
        .is_none());

    let resume2 = mixed
        .parse_fetch_for(
            target,
            first.fetch,
            &mut store,
            "js",
            &[],
            Outcome::FetchBody(BodyDelivery::Chunk(Vec::new())),
        )
        .unwrap()
        .unwrap();
    let Answer::Later(resume2) = resume2 else {
        panic!("expected resume turn for first pull");
    };
    let out2 = run(mixed.dispatch(resume2.continuation.unwrap(), &store));
    let final_answer = mixed
        .parse_fetch_for(target, resume2.fetch, &mut store, "js", &[], out2)
        .unwrap()
        .unwrap();
    assert_eq!(final_answer, Answer::Now(Value::str("both")));
    assert!(
        matches!(
            mixed.dispatch(second.continuation.unwrap(), &store),
            Dispatch::Missing
        ),
        "more_for continuation must be removed on resume, not leaked"
    );
    assert!(matches!(
        mixed.dispatch(first.continuation.unwrap(), &store),
        Dispatch::Missing
    ));
}

#[test]
fn mixed_forwards_in_flight_call_ids_to_each_owner() {
    type Recorded = Vec<Vec<(exact_runner::Target, Option<u64>)>>;
    struct RecordCalls(std::rc::Rc<std::cell::RefCell<Recorded>>);
    impl DataSource for RecordCalls {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
        fn forgotten(&mut self, _: &Store, in_flight: &[exact_runner::InFlight<'_>]) {
            self.0
                .borrow_mut()
                .push(in_flight.iter().map(|f| (f.target, f.call)).collect());
        }
    }
    let js_calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let rust_calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut mixed = Mixed::new(
        RecordCalls(js_calls.clone()),
        RecordCalls(rust_calls.clone()),
        &["js_src"],
        &["rust_src"],
    )
    .unwrap();
    let store = Store::new("", []);
    let (r0, m1) = (
        exact_runner::Target::Resource(0),
        exact_runner::Target::Mutation(1),
    );
    mixed.forgotten(
        &store,
        &[
            exact_runner::InFlight {
                target: r0,
                source: "js_src",
                args: &[],
                fetch: None,
                continuation: None,
                call: Some(101),
            },
            exact_runner::InFlight {
                target: m1,
                source: "rust_src",
                args: &[],
                fetch: None,
                continuation: None,
                call: Some(202),
            },
        ],
    );
    assert_eq!(*js_calls.borrow(), [vec![(r0, Some(101))]]);
    assert_eq!(*rust_calls.borrow(), [vec![(m1, Some(202))]]);
}
