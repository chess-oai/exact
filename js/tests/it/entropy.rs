//! LLP 1069.005 D2/D3 through the Hermes bytecode executor, runner and
//! bake: secure randomness is a counted device read, refused during module
//! initialization, and never compiled into a plan. `js/web/tests/it/browser.rs`
//! holds the browser realms to the same answers.
#![cfg(exact_js_engine)]

use exact_js::Module;
use exact_kernel::Kernel;
use exact_plan::{Plan, Value};
use exact_runner::{Answer, DataSource, Dispatch, Event, Outcome, Response, Runner, Store};

const HBC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/entropy.hbc"));
const APP: &str = "test.entropy";
/// `crypto`'s shape, the same string the browser realms answer.
const GLOBALS: &str = "object/function/function/[object Crypto]/getRandomValues,randomUUID,subtle/[object SubtleCrypto]";
const GRANTS: &str =
    "net.fetch https://fixture.exact.test\nsecret.keep session\nauth.callback test.entropy:/cb\n";

const SRC: &str = r#"
component App
  state form = "uuid"
  resource id = uuid() as shape string
  resource plain = plain() as shape string
  resource abc = abcDigest() as shape string
  mutation result as shape string
  mutation count as shape number
  action atInit
    send result = atInit(form)
  action bytes
    send result = bytes(4)
  action later
    send result = uuidLater()
  action laterBytes
    send count = bytesLater()
  action turn
    send result = entropyTurn("helper")
  action refusals
    send result = refusals()
  action describe
    send result = globals()
  action digests
    send result = digests()
  action digestRefusals
    send result = digestRefusals()
  action digestLater
    send result = digestLater()
  view
    column
      text id testId="id"
      text plain testId="plain"
      text abc testId="abc"
"#;

fn plan() -> Plan {
    contract::compile(SRC).expect("entropy fixture compiles")
}

fn module() -> Module {
    let mut module = Module::loaded(HBC.to_vec(), APP, GRANTS).expect("entropy fixture loads");
    module.set_budget_ms(f64::INFINITY);
    module.bind(&plan());
    module
}

fn text(answer: Answer) -> String {
    match answer {
        Answer::Now(value) => value.as_str().expect("a string").to_string(),
        Answer::Later(_) => panic!("expected an answer now"),
    }
}

fn is_v4(id: &str) -> bool {
    let bytes = id.as_bytes();
    id.len() == 36
        && [8, 13, 18, 23].iter().all(|&i| bytes[i] == b'-')
        && bytes[14] == b'4'
        && matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
        && id
            .chars()
            .all(|c| c == '-' || c.is_ascii_digit() || ('a'..='f').contains(&c))
}

#[test]
fn a_draw_is_a_counted_read_and_refuses_during_initialization() {
    let mut module = module();
    for form in ["uuid", "bytes", "late-uuid", "late-bytes"] {
        let message = module.query("atInit", &[Value::str(form)]).unwrap();
        // Hermes first drains a module's queued reactions after its first query has ended initialization.
        let phase = if form.starts_with("late-") {
            "outside an answer"
        } else {
            "during module initialization"
        };
        assert!(
            message
                .as_str()
                .unwrap()
                .contains(&format!("unavailable {phase}; call it inside an answer")),
            "{form}: {message:?}"
        );
    }
    let mut store = Store::new(GRANTS, vec![]);
    let first = text(module.answer(&mut store, "uuid", &[]).unwrap());
    assert!(is_v4(&first), "{first}");
    assert_eq!((store.reads(), store.entropy_draws()), (1, 1));
    let second = text(module.answer(&mut store, "uuid", &[]).unwrap());
    assert!(is_v4(&second) && second != first);
    let bytes = text(
        module
            .answer(&mut store, "bytes", &[Value::Number(4.0)])
            .unwrap(),
    );
    assert_eq!(bytes.split(',').count(), 4, "{bytes}");
    assert_eq!(store.entropy_draws(), 3);
    // An empty fill drew nothing
    module
        .answer(&mut store, "bytes", &[Value::Number(0.0)])
        .unwrap();
    assert_eq!(store.entropy_draws(), 3, "an empty fill draws nothing");

    // Refusals and shape: the same strings the browser realms answer.
    let before = store.reads();
    for (source, expected) in [
        ("plain", "no randomness"),
        ("refusals", "QuotaExceededError/TypeMismatchError/TypeError"),
        ("globals", GLOBALS),
    ] {
        assert_eq!(
            text(module.answer(&mut store, source, &[]).unwrap()),
            expected
        );
    }
    assert_eq!(store.reads(), before, "no draw, no read");

    // A draw after a fetch belongs to the answer the fetch resumes.
    assert!(matches!(
        module.answer(&mut store, "uuidLater", &[]),
        Ok(Answer::Later(_))
    ));
    let reply = Outcome::Response(Response {
        status: 200,
        headers: vec![],
        body: vec![],
    });
    let later = text(module.parse(&mut store, "uuidLater", &[], reply).unwrap());
    assert!(is_v4(&later));
    assert_eq!(store.entropy_draws(), 4);
    let answer = module.answer(&mut store, "bytesLater", &[]).unwrap();
    assert!(matches!(answer, Answer::Later(_)));
    let reply = Outcome::Response(Response {
        status: 200,
        headers: vec![],
        body: vec![],
    });
    assert!(matches!(
        module.parse(&mut store, "bytesLater", &[], reply).unwrap(),
        Answer::Now(Value::Number(4.0))
    ));
}

#[test]
fn pending_answer_continuations_may_draw_entropy() {
    let mut module = module();
    // Drain the load-time reaction before starting the pending call under test.
    module.query("plain", &[]).unwrap();
    let mut store = Store::new(GRANTS, vec![]);
    for form in [
        "helper",
        "json",
        "yield",
        "microtask",
        "cached",
        "cached",
        "response",
        "responseJson",
    ] {
        let args = [Value::str(form)];
        let mut answer = module.answer(&mut store, "entropyTurn", &args).unwrap();
        if let Answer::Later(request) = answer {
            let outcome = if form == "yield" {
                let token = request.continuation.unwrap();
                assert!(matches!(module.dispatch(token, &store), Dispatch::Again));
                Dispatch::again_outcome()
            } else {
                assert_eq!(form, "json");
                Outcome::Response(Response {
                    status: 200,
                    headers: vec![],
                    body: b"{}".to_vec(),
                })
            };
            answer = module
                .parse(&mut store, "entropyTurn", &args, outcome)
                .unwrap();
        }
        let value = text(answer);
        let (uuid, count) = value.split_once('\n').unwrap();
        assert!(is_v4(uuid), "{form}: {value}");
        assert_eq!(count, "4", "{form}");
    }
    assert_eq!(store.entropy_draws(), 16);
}

#[test]
fn a_let_go_fetch_restores_only_its_async_continuation() {
    for asynchronous in [false, true] {
        let mut module = module();
        module.query("plain", &[]).unwrap();
        let src = format!(
            "component App\n  state active = true\n  resource value = entropyKept(active, {asynchronous}) as shape string\n  resource observed = entropyObserved() as shape string\n  action stop\n    active = false\n  view\n    button press=stop testId=\"stop\"\n      text value\n"
        );
        let plan = contract::compile(&src).unwrap();
        module.bind(&plan);
        let mut runner = Runner::boot(
            plan,
            module,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let request = runner.take_requests().pop().unwrap();
        let stop = runner.kernel().find_by_test_id("stop")[0];
        let stop = runner.kernel().node_by_key(stop).unwrap().id;
        runner.dispatch(stop, Event::Press).unwrap();
        runner
            .fulfill(
                request.ticket,
                Outcome::Response(Response {
                    status: 200,
                    headers: vec![],
                    body: vec![],
                }),
            )
            .unwrap();
        let value = runner.data().query("entropyObserved", &[]).unwrap();
        let (uuid, count) = value.as_str().unwrap().split_once('\n').unwrap();
        if asynchronous {
            assert!(is_v4(uuid), "{uuid}");
            assert_eq!(count, "4");
        } else {
            assert_eq!(
                uuid,
                "crypto.randomUUID() is unavailable outside an answer; call it inside an answer"
            );
            assert_eq!(count, "crypto.getRandomValues() is unavailable outside an answer; call it inside an answer");
        }
        assert_eq!(
            runner.store().entropy_draws(),
            if asynchronous { 2 } else { 0 }
        );
    }
}

#[test]
fn a_let_go_get_refuses_entropy_draws_with_no_store() {
    let mut module = module();
    module.query("plain", &[]).unwrap();
    let src = "component App\n  state active = true\n  resource value = entropyLetGoGet(active) as shape string\n  resource observed = entropyObserved() as shape string\n  action stop\n    active = false\n  view\n    button press=stop testId=\"stop\"\n      text value\n";
    let plan = contract::compile(src).unwrap();
    module.bind(&plan);
    let mut runner = Runner::boot(
        plan,
        module,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let _request = runner.take_requests().pop().unwrap();
    let stop = runner.kernel().find_by_test_id("stop")[0];
    let stop = runner.kernel().node_by_key(stop).unwrap().id;
    runner.dispatch(stop, Event::Press).unwrap();
    let value = runner.data().query("entropyObserved", &[]).unwrap();
    let lines: Vec<&str> = value.as_str().unwrap().lines().collect();
    assert_eq!(
        lines,
        [
            "crypto.randomUUID() is unavailable outside an answer; call it inside an answer",
            "crypto.getRandomValues() is unavailable outside an answer; call it inside an answer",
            "crypto.subtle.generateKey() is unavailable outside an answer; call it inside an answer",
        ]
    );
    assert_eq!(runner.store().entropy_draws(), 0);
}

#[test]
fn a_worker_placed_let_go_turn_counts_its_dropped_entropy_draws() {
    use exact_runner::{Placement, Reply, Work};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    // 1. Worker-placed TypeScript module: let go while its turn runs, then
    //    its reply arrives at `Runner::fulfill` after its ticket was dropped.
    let src = "component App\n  state active = true\n  resource value = entropyWorker(active) as shape string\n  action stop\n    active = false\n  view\n    button press=stop testId=\"stop\"\n      text value\n";
    let plan = contract::compile(src).unwrap();
    let mut placed = module().placed(Placement::Worker);
    placed.bind(&plan);
    placed.activate().unwrap();
    let mut runner = Runner::boot(
        plan,
        placed,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let request = runner.take_requests().pop().unwrap();
    let token = request.request.continuation.unwrap();
    let Dispatch::Run(Work::Later(work)) = runner.dispatch_work(token) else {
        panic!("expected a worker turn");
    };
    let (tx, rx) = channel();
    work(Reply::new(move |outcome| {
        let _ = tx.send(outcome);
    }));
    let outcome = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    // Let go before delivering the worker turn's reply to `Runner::fulfill`.
    let stop = runner.kernel().find_by_test_id("stop")[0];
    let stop = runner.kernel().node_by_key(stop).unwrap().id;
    runner.dispatch(stop, Event::Press).unwrap();
    assert!(!runner.holds(request.ticket));
    runner.fulfill(request.ticket, outcome).unwrap();
    assert!(
        runner.store().entropy_draws() >= 2,
        "dropped worker turn draws must be counted on the store, got {}",
        runner.store().entropy_draws()
    );
    assert!(
        runner.data().ambient_taint("").1,
        "dropped worker turn draws must also taint the worker realm"
    );

    // 2. Worker-placed Rust source: let go WHILE the turn is still blocked on
    //    its owner thread, and verify both `Runner::fulfill` and reply-dropped-
    //    before-fulfill (as `Executor::forget` does) count the draw.
    struct SlowDraw {
        started: std::sync::mpsc::Sender<()>,
        release: std::sync::mpsc::Receiver<()>,
    }
    impl DataSource for SlowDraw {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, exact_runner::DataError> {
            Ok(Value::str("idle"))
        }
        fn answer(
            &mut self,
            store: &mut Store,
            _: &str,
            args: &[Value],
        ) -> Result<Answer, exact_runner::DataError> {
            if args.first() == Some(&Value::Bool(true)) {
                let _ = self.started.send(());
                let _ = self.release.recv();
                store.observe_entropy();
                return Ok(Answer::Now(Value::str("drew")));
            }
            Ok(Answer::Now(Value::str("idle")))
        }
    }
    for deliver_to_runner in [true, false] {
        let (started_tx, started_rx) = channel();
        let (release_tx, release_rx) = channel();
        let mut worker = exact_data::Placed::new(
            SlowDraw {
                started: started_tx,
                release: release_rx,
            },
            Placement::Worker,
        );
        let plan = contract::compile(src).unwrap();
        worker.bind(&plan);
        worker.activate().unwrap();
        let mut runner = Runner::boot(
            plan,
            worker,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let request = runner.take_requests().pop().unwrap();
        let token = request.request.continuation.unwrap();
        let Dispatch::Run(Work::Later(work)) = runner.dispatch_work(token) else {
            panic!("expected a worker turn");
        };
        let (tx, rx) = channel();
        work(Reply::new(move |outcome| {
            let _ = tx.send(outcome);
        }));
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        // Let go while the turn is actively running on the worker thread.
        let stop = runner.kernel().find_by_test_id("stop")[0];
        let stop = runner.kernel().node_by_key(stop).unwrap().id;
        runner.dispatch(stop, Event::Press).unwrap();
        assert!(!runner.holds(request.ticket));
        // Now release the worker turn so it draws entropy and completes.
        release_tx.send(()).unwrap();
        let outcome = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        if deliver_to_runner {
            runner.fulfill(request.ticket, outcome).unwrap();
            assert_eq!(
                runner.store().entropy_draws(),
                1,
                "dropped Rust worker turn reply must count its draw on the store"
            );
        } else {
            drop(outcome);
        }
        assert!(
            runner.data().ambient_taint("").1,
            "deliver={deliver_to_runner}: dropped Rust worker turn draw must taint the realm"
        );
    }
}

#[test]
fn synchronous_and_asynchronous_mappers_may_draw_entropy() {
    for asynchronous in [false, true] {
        let src = format!(
            "component App\n  resource id = entropyStream({asynchronous}) as shape string\n  view\n    text id\n"
        );
        let mut module = module();
        let plan = contract::compile(&src).unwrap();
        module.bind(&plan);
        let mut runner = Runner::boot(
            plan,
            module,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let request = runner.take_requests().pop().unwrap();
        runner
            .fulfill(
                request.ticket,
                Outcome::Message(exact_runner::Message::default()),
            )
            .unwrap();
        let answer = runner.resource("id").unwrap().as_str().unwrap();
        let (uuid, bytes) = answer.split_once('/').unwrap();
        assert!(is_v4(uuid), "{answer}");
        assert_eq!(bytes, "4");
    }
}

#[test]
fn bake_compiles_no_random_value_and_the_device_asks() {
    let a = contract::bake(plan(), module()).unwrap();
    let b = contract::bake(plan(), module()).unwrap();
    assert_eq!(a.encode(), b.encode(), "no draw reaches the plan's bytes");
    let row = |name: &str| {
        a.resources
            .iter()
            .find(|r| a.str(r.name) == name)
            .unwrap()
            .clone()
    };
    assert_eq!(row("id").initial.len, 0, "a draw is not compiled");
    assert!(row("id").reader, "and it is the device's to answer");
    assert!(row("plain").initial.len > 0 && !row("plain").reader);
    // D1: a digest is pure, so bake compiles its value like any other.
    assert!(row("abc").initial.len > 0 && !row("abc").reader);

    let runner = Runner::boot(
        a,
        module(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let id = runner.resource("id").unwrap().as_str().unwrap().to_string();
    assert!(is_v4(&id), "{id}");
    assert!(runner.resource_reads_store("id"));
    assert!(runner.resource_draws_entropy("id") && !runner.resource_draws_entropy("plain"));
}

/// What the fixture's `digests` answers: each SHA-2 size over the empty
/// string, `abc` and 1 MiB of `i % 251`, then SHA-256 of `abc` twice more
/// (an algorithm object with a lowercase name over a view, and a buffer).
fn expected_digests() -> String {
    use sha2::Digest;
    let large: Vec<u8> = (0..1usize << 20).map(|i| (i % 251) as u8).collect();
    let inputs: [&[u8]; 3] = [b"", b"abc", &large];
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut lines = Vec::new();
    for input in inputs {
        lines.push(hex(&sha2::Sha256::digest(input)));
    }
    for input in inputs {
        lines.push(hex(&sha2::Sha384::digest(input)));
    }
    for input in inputs {
        lines.push(hex(&sha2::Sha512::digest(input)));
    }
    lines.push(hex(&sha2::Sha256::digest(b"abc")));
    lines.push(hex(&sha2::Sha256::digest(b"abc")));
    lines.join("\n")
}

#[test]
fn a_digest_is_pure_on_every_input_and_refuses_the_rest_by_name() {
    let mut module = module();
    assert_eq!(
        module.query("atInit", &[Value::str("digest")]).unwrap(),
        Value::str("ran: function"),
        "a digest is allowed during module initialization"
    );
    let mut store = Store::new(GRANTS, vec![]);
    let mut answer = |source: &str| text(module.answer(&mut store, source, &[]).unwrap());
    assert_eq!(answer("digests"), expected_digests());
    assert_eq!(
        answer("digestRefusals"),
        "NotSupportedError/NotSupportedError/TypeError/TypeError/NotSupportedError/NotSupportedError"
    );
    assert_eq!(
        (store.reads(), store.entropy_draws()),
        (0, 0),
        "a digest is no read"
    );
    // After a fetch, in the answer the fetch resumes.
    assert!(matches!(
        module.answer(&mut store, "digestLater", &[]),
        Ok(Answer::Later(_))
    ));
    let reply = Outcome::Response(Response {
        status: 200,
        headers: vec![],
        body: vec![],
    });
    assert_eq!(
        text(module.parse(&mut store, "digestLater", &[], reply).unwrap()),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

/// The first UUID of the agent's stream for seed 1 on a TypeScript
/// executor (`exact_data::crypto`'s pinned vector; the browser realms'
/// too).
const SEED_1_UUID: &str = "deb201fb-035c-4c32-bbbf-3da08991a485";

#[test]
fn under_the_agent_two_runs_draw_the_same_stream_and_outside_it_the_os() {
    let run = |seed: Option<u64>| {
        // Seeded before it loads, as a host makes it: the prelude's own probe at load draws nothing.
        let mut module = Module::new(HBC.to_vec(), APP, GRANTS).with_agent_seed(seed);
        module.set_budget_ms(f64::INFINITY);
        module.load().expect("the fixture loads");
        module.bind(&plan());
        let said = |module: &mut Module| {
            (DataSource::take_logs(module).iter())
                .filter(|line| {
                    line.starts_with("crypto: the driver seeds this launch's randomness")
                })
                .count()
        };
        let mut store = Store::new(GRANTS, vec![]);
        text(module.answer(&mut store, "plain", &[]).unwrap());
        assert_eq!(said(&mut module), 0, "nothing is said before a draw");
        let first = text(module.answer(&mut store, "uuid", &[]).unwrap());
        let bytes = text(
            module
                .answer(&mut store, "bytes", &[Value::Number(20.0)])
                .unwrap(),
        );
        let second = text(module.answer(&mut store, "uuid", &[]).unwrap());
        // Still a device read: bake behaves the same under the agent.
        assert_eq!(store.entropy_draws(), 3);
        // The journal says once that the draws are seeded, and only when they are.
        assert_eq!(said(&mut module), usize::from(seed.is_some()));
        (first, bytes, second)
    };
    let a = run(Some(1));
    assert_eq!(a, run(Some(1)), "two agent runs mint the same values");
    assert_eq!(a.0, SEED_1_UUID);
    assert!(is_v4(&a.2) && a.2 != a.0);
    // The bytes are the stream's next, as the Rust stream draws them.
    let mut stream = exact_data::crypto::AgentStream::new(1, "typescript");
    let mut expected = [0u8; 36];
    stream.fill(&mut expected);
    let expected: Vec<String> = expected[16..].iter().map(u8::to_string).collect();
    assert_eq!(a.1, expected.join(","));
    assert_ne!(run(Some(2)).0, a.0, "another seed, another stream");
    // Outside the agent every draw is the OS's.
    let (os_a, os_b) = (run(None), run(None));
    assert!(os_a.0 != os_b.0 && os_a.0 != SEED_1_UUID && is_v4(&os_a.0));
    // The bake's module never draws the stream, whatever the environment.
    let mut baked = Module::inspect(HBC.to_vec()).unwrap();
    baked.bind(&plan());
    let mut store = Store::new(GRANTS, vec![]);
    assert_ne!(
        text(baked.answer(&mut store, "uuid", &[]).unwrap()),
        SEED_1_UUID
    );
}

/// LLP 1069.005 D2 (expo/exact#3597): a device fact (`exactHost()`,
/// `exactProcess()`, `native.available`, `authCallback()`) is no read of what
/// the store holds, so another answer's reply writing the store asks none of
/// those readers again and lets no in-flight GET go; a reader that also read a
/// secret is still asked again.
#[test]
fn a_reply_writing_the_store_asks_no_device_fact_reader_again() {
    let src = r#"
component App
  resource host = factHost() as shape string
  resource proc = factProcess() as shape string
  resource nat = factNative() as shape string
  resource cb = factCallback() as shape string
  resource both = factAndSecret() as shape string
  resource inflight = factHostInFlight() as shape string
  resource writer = writeOnReply("ada") as shape string
  view
    column
      text host
      text proc
      text nat
      text cb
      text both
      text inflight
      text writer
"#;
    let plan = contract::compile(src).expect("fact fixture compiles");
    let mut module = Module::loaded(HBC.to_vec(), APP, GRANTS).expect("entropy fixture loads");
    module.set_budget_ms(f64::INFINITY);
    module.bind(&plan);
    let mut r = Runner::boot(
        plan,
        module,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(r.resource("host"), Some(&Value::str("native:1")));
    assert_eq!(r.resource("proc"), Some(&Value::str("36:1")));
    assert_eq!(r.resource("nat"), Some(&Value::str("false:1")));
    assert_eq!(r.resource("cb"), Some(&Value::str("test.entropy:/cb:1")));
    assert_eq!(r.resource("both"), Some(&Value::str("native:none:1")));

    let requests = r.take_requests();
    let inflight_ticket = requests
        .iter()
        .find(|o| o.target == "inflight")
        .expect("inflight GET")
        .ticket;
    let writer_ticket = requests
        .iter()
        .find(|o| o.target == "writer")
        .expect("writer GET")
        .ticket;
    let ok = || {
        Outcome::Response(Response {
            status: 200,
            headers: vec![],
            body: vec![],
        })
    };

    r.fulfill(writer_ticket, ok()).unwrap();
    assert_eq!(r.resource("writer"), Some(&Value::str("wrote")));
    assert_eq!(r.store().get("session"), Some("ada"));

    assert_eq!(r.resource("host"), Some(&Value::str("native:1")));
    assert_eq!(r.resource("proc"), Some(&Value::str("36:1")));
    assert_eq!(r.resource("nat"), Some(&Value::str("false:1")));
    assert_eq!(r.resource("cb"), Some(&Value::str("test.entropy:/cb:1")));
    assert_eq!(r.resource("both"), Some(&Value::str("native:ada:2")));
    assert!(
        r.holds(inflight_ticket),
        "a store write must not let go an in-flight GET that only read exactHost()"
    );
    assert!(
        r.take_requests().is_empty(),
        "no replacement GET should be issued for inflight"
    );

    r.fulfill(inflight_ticket, ok()).unwrap();
    assert_eq!(r.resource("inflight"), Some(&Value::str("native:1")));
    for name in ["host", "proc", "nat", "cb", "inflight", "both"] {
        assert!(
            r.resource_reads_store(name),
            "{name} stays a device reader for bake"
        );
    }
}

/// A rendered page defers `exactProcess().id` (whether called directly or after
/// an `await`) so the checkpoint never carries the renderer's process id and a
/// client booted from it supplies its own id once at launch (expo/exact#3597).
#[test]
fn exact_process_is_deferred_during_render_so_the_client_supplies_its_own_id() {
    let src = r#"
component App
  resource pid = processId() as shape string
  resource after = processIdAfterFetch() as shape string
  view
    column
      text pid
      text after
"#;
    let plan = contract::compile(src).unwrap();
    let ok = || {
        Outcome::Response(Response {
            status: 200,
            headers: vec![],
            body: vec![],
        })
    };

    let mut render_mod = Module::loaded(HBC.to_vec(), APP, GRANTS)
        .unwrap()
        .with_agent_seed(Some(1));
    render_mod.set_budget_ms(f64::INFINITY);
    render_mod.bind(&plan);
    render_mod.render_web(None);
    let mut rendered = Runner::boot(
        plan.clone(),
        render_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let reqs = rendered.take_requests();
    assert_eq!(reqs.len(), 1, "processIdAfterFetch issues its fetch");
    rendered.fulfill(reqs[0].ticket, ok()).unwrap();

    let checkpoint = rendered.document_checkpoint("/");
    assert!(
        checkpoint.answers.is_empty(),
        "render must not place the renderer's process id in checkpoint answers: {:?}",
        checkpoint.answers
    );
    assert!(checkpoint.pending.iter().any(|n| n == "pid"));
    assert!(checkpoint.pending.iter().any(|n| n == "after"));

    let mut expected_mod = Module::loaded(HBC.to_vec(), APP, GRANTS)
        .unwrap()
        .with_agent_seed(Some(2));
    expected_mod.set_budget_ms(f64::INFINITY);
    expected_mod.bind(&plan);
    let mut probe_store = Store::new(GRANTS, vec![]);
    let Answer::Now(client_id) = expected_mod
        .answer(&mut probe_store, "processId", &[])
        .unwrap()
    else {
        panic!("probe client process id");
    };

    for snapshot in [vec![("session".to_string(), b"ada".to_vec())], vec![]] {
        let mut client_mod = Module::loaded(HBC.to_vec(), APP, GRANTS)
            .unwrap()
            .with_agent_seed(Some(2));
        client_mod.set_budget_ms(f64::INFINITY);
        client_mod.bind(&plan);
        let mut client = Runner::boot_checkpoint(
            plan.clone(),
            client_mod,
            Kernel::with_monospace(),
            &checkpoint,
            snapshot,
            Default::default(),
            Default::default(),
            "/",
        )
        .unwrap();
        let reqs = client.take_requests();
        assert_eq!(reqs.len(), 1);
        client.fulfill(reqs[0].ticket, ok()).unwrap();
        assert_eq!(client.resource("pid"), Some(&client_id));
        assert_eq!(client.resource("after"), Some(&client_id));

        // Once supplied on the client, a store change does not ask either again.
        client
            .store_changed(
                vec![("session".into(), b"next".to_vec())],
                exact_plan::PersistScope::App,
                None,
            )
            .unwrap();
        assert!(
            client.take_requests().is_empty(),
            "store change must not re-ask process-identity readers"
        );
    }
}

/// A main-thread TypeScript module sharing `secret.keep` with a worker-placed
/// Rust source keeps the device-fact exemption across ordered turns (LLP
/// 1069.005 D2, expo/exact#3597).
#[test]
fn mixed_main_thread_fact_reader_is_not_reasked_when_sharing_secret_with_rust_worker() {
    use exact_data::{Mixed, Placed};
    use exact_runner::{DataError, Placement};

    #[derive(Clone, Default)]
    struct RustWorker;
    impl DataSource for RustWorker {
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
            args: &[Value],
        ) -> Result<Answer, DataError> {
            match source {
                "rustWrite" => {
                    store
                        .set("session", args[0].as_str().unwrap_or("x"))
                        .map_err(|e| DataError::Unavailable(format!("{e:?}")))?;
                    Ok(Answer::Now(Value::str("written")))
                }
                _ => Err(DataError::UnknownSource(source.into())),
            }
        }
    }

    let src = r#"
component App
  resource host = factHost() as shape string
  resource both = factAndSecret() as shape string
  mutation wrote as shape string
  action write
    send wrote = rustWrite("ada")
  view
    column
      text host
      text both
"#;
    let plan = contract::compile(src).unwrap();
    let mut js_mod = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    js_mod.set_budget_ms(f64::INFINITY);
    let rust_worker = Placed::new(RustWorker, Placement::Worker);
    let mut mixed = Mixed::new(
        js_mod,
        rust_worker,
        &["factHost", "factAndSecret"],
        &["rustWrite"],
    )
    .unwrap();
    mixed.bind(&plan);
    mixed.activate().unwrap();

    let mut r = Runner::boot(
        plan,
        mixed,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let run_work = |work: exact_runner::Work| match work {
        exact_runner::Work::Now(run) => run(),
        exact_runner::Work::HttpResponse(run) => run(),
        exact_runner::Work::Later(start) => {
            let (tx, rx) = std::sync::mpsc::channel();
            start(exact_runner::Reply::new(move |o| tx.send(o).unwrap()));
            rx.recv().unwrap()
        }
    };
    let drain = |r: &mut Runner<Mixed<Module, Placed<RustWorker>>>| {
        let mut parked = std::collections::BTreeMap::new();
        for _ in 0..32 {
            let mut progressed = false;
            for req in r.take_requests() {
                if let Some(token) = req.request.continuation {
                    match r.dispatch_work(token) {
                        Dispatch::Run(work) => {
                            let outcome = run_work(work);
                            r.fulfill(req.ticket, outcome).unwrap();
                            progressed = true;
                        }
                        Dispatch::Again => {
                            r.fulfill(req.ticket, Dispatch::again_outcome()).unwrap();
                            progressed = true;
                        }
                        Dispatch::Held => {
                            parked.insert(token, req.ticket);
                        }
                        Dispatch::Missing | Dispatch::Host(_) => {}
                    }
                }
            }
            for (token, dispatch) in r.release_work() {
                if let Some(ticket) = parked.remove(&token) {
                    match dispatch {
                        Dispatch::Run(work) => {
                            let outcome = run_work(work);
                            r.fulfill(ticket, outcome).unwrap();
                            progressed = true;
                        }
                        Dispatch::Again => {
                            r.fulfill(ticket, Dispatch::again_outcome()).unwrap();
                            progressed = true;
                        }
                        Dispatch::Held => {
                            parked.insert(token, ticket);
                        }
                        Dispatch::Missing | Dispatch::Host(_) => {}
                    }
                }
            }
            if !progressed && !r.has_pending() {
                break;
            }
        }
        assert!(!r.has_pending(), "mixed turns must settle");
    };
    drain(&mut r);
    assert_eq!(r.resource("host"), Some(&Value::str("native:1")));
    assert_eq!(r.resource("both"), Some(&Value::str("native:none:1")));

    r.act("write", vec![]).unwrap();
    drain(&mut r);
    assert_eq!(
        r.resource("host"),
        Some(&Value::str("native:1")),
        "main-thread exactHost() in an ordered set must not be re-asked on store write"
    );
    assert_eq!(
        r.resource("both"),
        Some(&Value::str("native:ada:2")),
        "secret+fact reader in the same ordered set must still be re-asked"
    );
}

/// Async `DeferredAtBake` after an argument change replaces `state` with a
/// placeholder at `p.args` instead of re-fetching in a loop (LLP 1048.000 D6,
/// expo/exact#3597).
#[test]
fn async_deferred_at_bake_after_arg_change_does_not_loop_fetching() {
    let src = r#"
component App
  resource first = fetchFirst() as shape string
  resource afterArg = processIdFor(first) as shape string
  view
    column
      text first
      text afterArg
"#;
    let plan = contract::compile(src).unwrap();
    let reply = |body: &str| {
        Outcome::Response(Response {
            status: 200,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        })
    };
    let mut render_mod = Module::loaded(HBC.to_vec(), APP, GRANTS)
        .unwrap()
        .with_agent_seed(Some(1));
    render_mod.set_budget_ms(f64::INFINITY);
    render_mod.bind(&plan);
    render_mod.render_web(None);
    let mut rendered = Runner::boot(
        plan,
        render_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let reqs = rendered.take_requests();
    let first_ticket = reqs
        .iter()
        .find(|r| r.target == "first")
        .expect("first fetch")
        .ticket;
    rendered.fulfill(first_ticket, reply("ready")).unwrap();
    let after_reqs = rendered.take_requests();
    assert_eq!(after_reqs.len(), 1);
    rendered.fulfill(after_reqs[0].ticket, reply("")).unwrap();
    assert!(
        rendered.take_requests().is_empty(),
        "async DeferredAtBake after an argument change must not re-fetch"
    );
    assert_eq!(rendered.resource("afterArg"), Some(&Value::str("")));
    let checkpoint = rendered.document_checkpoint("/");
    assert_eq!(checkpoint.answers.len(), 1);
    assert_eq!(checkpoint.answers[0].0, "first");
    assert!(checkpoint.pending.iter().any(|n| n == "afterArg"));
}

/// During `render_web()`, `exactHost()` answers `"web"`, `authCallback()`
/// defers (sync and async), and async `DeferredAtBake` after an argument change
/// replaces `state` with a placeholder without re-fetching (expo/exact#3597).
#[test]
fn render_web_handles_exact_host_auth_callback_and_async_process_deferral_without_looping() {
    let src = r#"
component App
  resource host = factHost() as shape string
  resource cb = factCallback() as shape string
  resource first = fetchFirst() as shape string
  resource afterArg = processIdFor(first) as shape string
  resource cbAfter = callbackAfterFetch(first) as shape string
  view
    column
      text host
      text cb
      text first
      text afterArg
      text cbAfter
"#;
    let plan = contract::compile(src).unwrap();
    let reply = |body: &str| {
        Outcome::Response(Response {
            status: 200,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        })
    };

    let mut render_mod = Module::loaded(HBC.to_vec(), APP, GRANTS)
        .unwrap()
        .with_agent_seed(Some(1));
    render_mod.set_budget_ms(f64::INFINITY);
    render_mod.bind(&plan);
    render_mod.render_web(None);
    let mut rendered = Runner::boot(
        plan.clone(),
        render_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(
        rendered.resource("host"),
        Some(&Value::str("web:1")),
        "render_web() must answer web for exactHost()"
    );
    assert_eq!(
        rendered.resource("cb"),
        Some(&Value::str("")),
        "render_web() must defer authCallback()"
    );

    // Fulfill `first` so `afterArg` and `cbAfter` are re-asked at args = ["ready"]
    // while their existing state still carries args = [""].
    let initial_reqs = rendered.take_requests();
    let first_ticket = initial_reqs
        .iter()
        .find(|r| r.target == "first")
        .expect("first fetch")
        .ticket;
    rendered.fulfill(first_ticket, reply("ready")).unwrap();
    let after_first_reqs = rendered.take_requests();
    assert_eq!(
        after_first_reqs.len(),
        2,
        "afterArg and cbAfter re-ask at [\"ready\"]"
    );
    for req in after_first_reqs {
        rendered.fulfill(req.ticket, reply("")).unwrap();
    }
    assert!(
        rendered.take_requests().is_empty(),
        "async DeferredAtBake after an argument change must not loop re-fetching"
    );
    assert_eq!(rendered.resource("afterArg"), Some(&Value::str("")));
    assert_eq!(rendered.resource("cbAfter"), Some(&Value::str("")));

    let checkpoint = rendered.document_checkpoint("/");
    assert_eq!(
        checkpoint
            .answers
            .iter()
            .map(|(n, _, _, v)| (n.as_str(), v.as_str()))
            .collect::<Vec<_>>(),
        vec![("host", Some("web:1")), ("first", Some("ready"))],
        "checkpoint keeps web host and first, omitting deferred authCallback/exactProcess rows"
    );
    for deferred in ["cb", "afterArg", "cbAfter"] {
        assert!(
            checkpoint.pending.iter().any(|n| n == deferred),
            "{deferred} must be pending in checkpoint"
        );
    }

    // A client with existing secrets adopts `host` as "web:1" without overwriting
    // it with native, and asks deferred `cb`/`afterArg`/`cbAfter` once.
    let mut client_mod = Module::loaded(HBC.to_vec(), APP, GRANTS)
        .unwrap()
        .with_agent_seed(Some(2));
    client_mod.set_budget_ms(f64::INFINITY);
    client_mod.bind(&plan);
    let mut client = Runner::boot_checkpoint(
        plan,
        client_mod,
        Kernel::with_monospace(),
        &checkpoint,
        vec![("session".into(), b"ada".to_vec())],
        Default::default(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(client.resource("host"), Some(&Value::str("web:1")));
    assert_eq!(
        client.resource("cb"),
        Some(&Value::str("test.entropy:/cb:1"))
    );
    let client_reqs = client.take_requests();
    assert_eq!(client_reqs.len(), 2);
    for req in client_reqs {
        client.fulfill(req.ticket, reply("")).unwrap();
    }
    assert_eq!(
        client.resource("cbAfter"),
        Some(&Value::str("test.entropy:/cb"))
    );
    assert_eq!(
        client
            .resource("afterArg")
            .and_then(Value::as_str)
            .map(str::len),
        Some(36)
    );
    client
        .store_changed(
            vec![("session".into(), b"next".to_vec())],
            exact_plan::PersistScope::App,
            None,
        )
        .unwrap();
    assert!(
        client.take_requests().is_empty(),
        "store change must not re-ask fact readers adopted or answered on client"
    );
    assert_eq!(
        client.resource("cb"),
        Some(&Value::str("test.entropy:/cb:1"))
    );
}

/// Candidate validation runs without a live native module, so synchronous `else`
/// fallbacks reading `native.available` still succeed and live activation
/// recomputes their answers once on both baked and unbaked plans (expo/exact#3597).
#[test]
fn candidate_validation_defers_native_available_so_live_activation_answers_once() {
    use std::sync::Arc;

    let src = r#"
component App
  resource nat = factNative() as shape string
  resource fallback = fetchFirst() as shape string else factNative()
  view
    column
      text nat
      text fallback
"#;
    let unbaked = contract::compile(src).unwrap();
    let mut bake_mod = Module::inspect(HBC.to_vec()).unwrap();
    bake_mod.set_budget_ms(f64::INFINITY);
    let baked = contract::bake(unbaked.clone(), bake_mod).unwrap();

    for (label, plan) in [("unbaked", unbaked), ("baked", baked)] {
        let mut validation = Module::new(HBC.to_vec(), APP, GRANTS);
        validation.set_budget_ms(f64::INFINITY);
        validation.bind(&plan);
        validation.activate_for_validation().unwrap();
        let validated_runner = Runner::boot(
            plan.clone(),
            validation,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap_or_else(|e| panic!("{label}: validation must accept else factNative(): {e:?}"));
        assert_eq!(
            validated_runner.resource("nat"),
            Some(&Value::str("false:1"))
        );
        assert_eq!(
            validated_runner.resource("fallback"),
            Some(&Value::str("false:2"))
        );
        let carried =
            exact_runner::Carried::default().with_validated_answers(validated_runner.carry());

        // Ready live activation recomputes both `nat` and `else factNative()` immediately.
        let mut live_mod = Module::new(HBC.to_vec(), APP, GRANTS);
        live_mod.set_budget_ms(f64::INFINITY);
        live_mod.bind(&plan);
        live_mod.native().unwrap().host(Some(Arc::new(|_, _| {})));
        live_mod.activate().unwrap();
        let mut live = Runner::boot_carrying(
            plan.clone(),
            live_mod,
            Kernel::with_monospace(),
            &carried,
            Default::default(),
            "/",
        )
        .unwrap();
        assert_eq!(
            live.resource("nat"),
            Some(&Value::str("true:1")),
            "{label}: live activation must recompute native.available"
        );
        assert_eq!(
            live.resource("fallback"),
            Some(&Value::str("true:2")),
            "{label}: live activation must recompute else factNative() placeholder"
        );
        let reply = |body: &str| {
            Outcome::Response(Response {
                status: 200,
                headers: Vec::new(),
                body: body.as_bytes().to_vec(),
            })
        };
        let reqs = live.take_requests();
        assert_eq!(reqs.len(), 1);
        live.fulfill(reqs[0].ticket, reply("live-fetch")).unwrap();
        assert_eq!(live.resource("fallback"), Some(&Value::str("live-fetch")));
        live.store_changed(
            vec![("session".into(), b"ada".to_vec())],
            exact_plan::PersistScope::App,
            None,
        )
        .unwrap();
        assert_eq!(
            live.resource("nat"),
            Some(&Value::str("true:1")),
            "{label}: store write must not re-ask native.available after live activation"
        );

        // Deferred live activation (`data.ready() == false` at boot, then `data_ready()`).
        let mut deferred_mod = Module::new(HBC.to_vec(), APP, GRANTS);
        deferred_mod.set_budget_ms(f64::INFINITY);
        deferred_mod.bind(&plan);
        deferred_mod
            .native()
            .unwrap()
            .host(Some(Arc::new(|_, _| {})));
        let mut deferred = Runner::boot_carrying(
            plan,
            deferred_mod,
            Kernel::with_monospace(),
            &carried,
            Default::default(),
            "/",
        )
        .unwrap();
        deferred.data().activate().unwrap();
        deferred.data_ready().unwrap();
        assert_eq!(
            deferred.resource("nat"),
            Some(&Value::str("true:1")),
            "{label}: deferred live activation must recompute native.available"
        );
    }
}

/// During `render_web()`, `fetch(..., { credentials: "include" })` (and `Request`
/// with `credentials: "include"`) defers to the browser instead of freezing an
/// anonymous reply into the checkpoint (expo/exact#3597).
#[test]
fn render_web_defers_credentialed_fetches_so_guest_replies_are_never_frozen() {
    let src = r#"
component App
  resource me = webMe() as shape string
  resource meReq = webMeReq() as shape string
  resource caught = webMeCaught() as shape string
  resource pubRes = webPublic() as shape string
  view
    column
      text me
      text meReq
      text caught
      text pubRes
"#;
    let plan = contract::compile(src).unwrap();
    let mut render_mod = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    render_mod.set_budget_ms(f64::INFINITY);
    render_mod.render_web(None);
    render_mod.bind(&plan);
    let mut rendered = Runner::boot(
        plan.clone(),
        render_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let reqs = rendered.take_requests();
    assert_eq!(
        reqs.iter()
            .map(|r| r.request.url.as_str())
            .collect::<Vec<_>>(),
        vec!["https://fixture.exact.test/pub"],
        "only credentials:omit fetch may run during render_web(); credentialed fetches must defer"
    );
    let reply = |body: &str| {
        Outcome::Response(Response {
            status: 200,
            headers: Vec::new(),
            body: body.as_bytes().to_vec(),
        })
    };
    rendered.fulfill(reqs[0].ticket, reply("public")).unwrap();
    let checkpoint = rendered.document_checkpoint("/");
    assert_eq!(
        checkpoint
            .answers
            .iter()
            .map(|(n, _, _, v)| (n.as_str(), v.as_str()))
            .collect::<Vec<_>>(),
        vec![("caught", Some("guest")), ("pubRes", Some("public"))],
        "credentialed uncaught fetches must stay out of checkpoint.answers"
    );
    for deferred in ["me", "meReq"] {
        assert!(
            checkpoint.pending.iter().any(|n| n == deferred),
            "{deferred} must be pending in checkpoint"
        );
    }
    assert!(
        checkpoint
            .open
            .iter()
            .any(|&idx| checkpoint.answers[idx].0 == "caught"),
        "caught credentialed fetch must still be in checkpoint.open for hydration"
    );
    assert!(
        !checkpoint
            .open
            .iter()
            .any(|&idx| checkpoint.answers[idx].0 == "pubRes"),
        "anonymous public fetch must stay adopted without hydration re-fetch"
    );

    let mut client_mod = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    client_mod.set_budget_ms(f64::INFINITY);
    client_mod.bind(&plan);
    let mut client = Runner::boot_checkpoint(
        plan,
        client_mod,
        Kernel::with_monospace(),
        &checkpoint,
        vec![("session".into(), b"ada".to_vec())],
        Default::default(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut urls: Vec<String> = client
        .take_requests()
        .into_iter()
        .map(|r| r.request.url)
        .collect();
    urls.sort();
    assert_eq!(
        urls,
        vec![
            "https://fixture.exact.test/me",
            "https://fixture.exact.test/me-caught",
            "https://fixture.exact.test/me-req",
        ],
        "client must fetch deferred and caught credentialed endpoints at hydration, never pubRes"
    );
}

/// Checkpoint adoption asks `native.available` readers once at hydration even
/// with empty `readers` and with or without secrets (expo/exact#3597).
#[test]
fn checkpoint_adoption_reasks_native_available_without_secret_invalidation() {
    use std::sync::Arc;

    let src = r#"
component App
  resource nat = factNative() as shape string
  view
    text nat
"#;
    let plan = contract::compile(src).unwrap();
    let mut render_mod = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    render_mod.set_budget_ms(f64::INFINITY);
    render_mod.render_web(None);
    render_mod.bind(&plan);
    let rendered = Runner::boot(
        plan.clone(),
        render_mod,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(rendered.resource("nat"), Some(&Value::str("false:1")));
    let checkpoint = rendered.document_checkpoint("/");
    assert!(checkpoint.readers.is_empty());
    assert_eq!(checkpoint.open, vec![0]);

    for secrets in [vec![], vec![("session".into(), b"ada".to_vec())]] {
        let mut client_mod = Module::new(HBC.to_vec(), APP, GRANTS);
        client_mod.set_budget_ms(f64::INFINITY);
        client_mod.bind(&plan);
        client_mod.native().unwrap().host(Some(Arc::new(|_, _| {})));
        client_mod.activate().unwrap();
        let mut client = Runner::boot_checkpoint(
            plan.clone(),
            client_mod,
            Kernel::with_monospace(),
            &checkpoint,
            secrets,
            Default::default(),
            Default::default(),
            "/",
        )
        .unwrap();
        assert_eq!(
            client.resource("nat"),
            Some(&Value::str("true:1")),
            "client with native module must replace rendered native.available == false at hydration"
        );
        client
            .store_changed(
                vec![("session".into(), b"next".to_vec())],
                exact_plan::PersistScope::App,
                None,
            )
            .unwrap();
        assert_eq!(
            client.resource("nat"),
            Some(&Value::str("true:1")),
            "secret store write must not re-ask native.available after hydration"
        );
    }
}
