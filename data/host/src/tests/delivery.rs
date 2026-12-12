//! A kept reply's delivery through `Storage` (LLP 1146 D2).

use super::*;

/// The host work these tests hand out (LLP 1047.001 D12).
struct TestWork;
impl exact_runner::HostWork for TestWork {}

/// A child whose answers wait on its continuation 40 and whose kept reply's
/// delivery waits on its continuation 1; it records what it dispatches.
struct Delivering(std::rc::Rc<std::cell::RefCell<Vec<u64>>>);

impl DataSource for Delivering {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::Unit)
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Ok(Answer::Later(Request::continuation::<TestWork>(40)))
    }
    fn module_delivery(
        &mut self,
        _: &mut Store,
        _: u64,
        _: Outcome,
    ) -> Result<Option<Request>, DataError> {
        Ok(Some(Request::continuation::<TestWork>(1)))
    }
    fn host_continuation(&self, token: u64) -> bool {
        token == 1
    }
    fn dispatch(&mut self, token: u64, _: &Store) -> exact_runner::Dispatch {
        self.0.borrow_mut().push(token);
        exact_runner::Dispatch::Host(token)
    }
}

/// LLP 1146 D2: a kept reply's delivery continuation goes out under one of
/// `Storage`'s tokens, which names the child's on every call, and a commit
/// that lets requests go does not let it go: the runner holds it as module
/// work, not in flight.
#[test]
fn a_kept_replys_delivery_dispatches_the_childs_continuation() {
    let dispatched = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut host = Storage::new(Delivering(dispatched.clone()));
    host.activate().unwrap();
    let mut store = Store::default();
    let target = exact_runner::Target::Resource(0);
    // An answer in flight takes `Storage`'s first token for the child's 40.
    let Ok(Answer::Later(waiting)) = host.answer_for(target, &mut store, "wait", &[]) else {
        panic!("a continuation");
    };
    let waiting = waiting.continuation.expect("a continuation");
    let delivery = host
        .module_delivery(&mut store, 7, exact_runner::Dispatch::again_outcome())
        .unwrap()
        .expect("a request")
        .continuation
        .expect("a continuation");
    assert_ne!(
        delivery, waiting,
        "each continuation has a token of its own"
    );
    assert!(
        host.host_continuation(delivery),
        "the child's 1 is host work"
    );
    assert!(!host.host_continuation(waiting), "the child's 40 is not");
    host.forgotten(
        &store,
        &[exact_runner::InFlight {
            target,
            source: "wait",
            args: &[],
            fetch: None,
            continuation: Some(waiting),
            call: None,
        }],
    );
    assert!(matches!(
        host.dispatch(delivery, &store),
        exact_runner::Dispatch::Host(1)
    ));
    assert!(matches!(
        host.dispatch(waiting, &store),
        exact_runner::Dispatch::Host(40)
    ));
    assert_eq!(dispatched.borrow().as_slice(), [1, 40]);
}

/// Answers one request and settles any refusal `parse` is given as its words.
struct Ruled(Request);

impl DataSource for Ruled {
    fn app_id(&self) -> &str {
        "com.exact.storage-ruled"
    }
    fn grants(&self) -> &str {
        GRANTS
    }
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::Unit)
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Ok(Answer::Later(self.0.clone()))
    }
    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        let Outcome::Failed {
            kind: FailureKind::Refused,
            message,
        } = outcome
        else {
            panic!("expected Refused outcome in parse, got {outcome:?}");
        };
        Ok(Answer::Now(Value::str(&format!("refused:{message}"))))
    }
}

/// LLP 1016 D4: a request the deadline or keepalive rule refuses reaches admission as asked,
/// deadline first, and its refusal reaches `parse`; storage is not run or made a continuation.
#[test]
fn a_request_the_deadline_or_keepalive_rule_refuses_settles_refused_in_parse() {
    let read = || storage::request("fs.readFile", json!({"path": "app:/data/note"}));
    for (asked, why) in [
        (read().keepalive(), "keepalive: only HTTP takes keepalive"),
        (read().timeout(5_000), "only HTTP takes a timeout"),
        (
            read().timeout(5_000).keepalive(),
            "only HTTP takes a timeout",
        ),
        (
            Request::get("https://x.test/a").timeout(0).keepalive(),
            "a request timeout must be 1 to 3600000 ms",
        ),
    ] {
        let paths = Paths::new();
        let mut host = Storage::new(Ruled(asked.clone()));
        let dirs = paths.directories();
        host.configure_storage(dirs.data, dirs.cache, dirs.temporary)
            .unwrap();
        host.activate().unwrap();
        let mut store = Store::default();
        let Answer::Later(request) = host.answer(&mut store, "op", &[]).unwrap() else {
            panic!("{why}: expected the request to cross to host admission");
        };
        assert_eq!(store.reads(), 0, "{why}");
        assert_eq!(request, asked, "{why}");
        assert_eq!(
            request.timeout_refusal().or(request.keepalive_refusal()),
            Some(why)
        );
        let settled = host
            .parse(
                &mut store,
                "op",
                &[],
                Outcome::Failed {
                    kind: FailureKind::Refused,
                    message: why.into(),
                },
            )
            .unwrap();
        assert_eq!(settled, Answer::Now(Value::str(&format!("refused:{why}"))));
    }
}

/// A tool continuation under `Storage` survives `forgotten`, translates its
/// token back to the child on `parse_tool` and `discard`, refuses double
/// dispatch, and wraps the next step `parse_tool` returns (including storage).
#[test]
fn tool_continuations_survive_forgotten_and_translate_through_parse_tool_and_discard() {
    #[derive(Default)]
    struct ToolChild {
        seen_parse: Vec<(Option<u64>, Option<u64>)>,
        dispatched: Vec<u64>,
        discarded: Vec<u64>,
        step: usize,
    }
    impl DataSource for ToolChild {
        fn grants(&self) -> &str {
            "fs.read app:/data\n"
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            Ok(Answer::Later(Request::continuation::<TestWork>(100)))
        }
        fn dispatch(&mut self, token: u64, _: &Store) -> exact_runner::Dispatch {
            self.dispatched.push(token);
            exact_runner::Dispatch::Host(token)
        }
        fn discard(&mut self, token: u64) {
            self.discarded.push(token);
        }
        fn parse_tool(
            &mut self,
            fetch: Option<u64>,
            continuation: Option<u64>,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            self.seen_parse.push((fetch, continuation));
            self.step += 1;
            match self.step {
                1 => Ok(Answer::Later(Request::continuation::<TestWork>(200))),
                2 => Ok(Answer::Later(Request::storage(
                    br#"{"op":"readdir","path":"app:/data"}"#.to_vec(),
                ))),
                _ => Ok(Answer::Now(Value::str("done"))),
            }
        }
    }

    let tmp = std::env::temp_dir().join(format!("exact-storage-tool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let mut host = Storage::new(ToolChild::default());
    host.configure_storage(tmp.join("data"), tmp.join("cache"), tmp.join("tmp"))
        .unwrap();
    host.activate().unwrap();
    let mut store = Store::new("fs.read app:/data\n", []);

    // Step 1: initial child continuation 100 survives `forgotten`, dispatches once,
    // translates back to 100 on `parse_tool`, and wraps child continuation 200.
    let Answer::Later(first) = host.answer(&mut store, "tool:t", &[]).unwrap() else {
        panic!("expected tool continuation");
    };
    let outer1 = first.continuation.unwrap();
    assert_ne!(outer1, 100);
    host.forgotten(&store, &[]);
    assert!(matches!(
        host.dispatch(outer1, &store),
        exact_runner::Dispatch::Host(100)
    ));
    assert!(matches!(
        host.dispatch(outer1, &store),
        exact_runner::Dispatch::Missing
    ));
    host.forgotten(&store, &[]);

    let Answer::Later(second) = host
        .parse_tool(
            Some(7),
            Some(outer1),
            &mut store,
            "tool:t",
            &[],
            exact_runner::Dispatch::again_outcome(),
        )
        .unwrap()
    else {
        panic!("expected second tool continuation");
    };
    let outer2 = second.continuation.unwrap();
    assert_ne!(outer2, 200);
    host.forgotten(&store, &[]);
    assert!(matches!(
        host.dispatch(outer2, &store),
        exact_runner::Dispatch::Host(200)
    ));

    // Step 2: `parse_tool` returns a storage request wrapped under a Storage token;
    // dispatching and resuming passes `continuation: None` to the child.
    let Answer::Later(third) = host
        .parse_tool(
            Some(8),
            Some(outer2),
            &mut store,
            "tool:t",
            &[],
            exact_runner::Dispatch::again_outcome(),
        )
        .unwrap()
    else {
        panic!("expected storage tool continuation");
    };
    let outer3 = third.continuation.unwrap();
    host.forgotten(&store, &[]);
    let exact_runner::Dispatch::Run(exact_runner::Work::Now(work)) = host.dispatch(outer3, &store)
    else {
        panic!("expected storage work");
    };
    let outcome = work();
    host.forgotten(&store, &[]);
    let final_answer = host
        .parse_tool(None, Some(outer3), &mut store, "tool:t", &[], outcome)
        .unwrap();
    assert_eq!(final_answer, Answer::Now(Value::str("done")));

    // Step 3: discarding a dispatched tool continuation forwards the child token.
    let Answer::Later(cancelled) = host.answer(&mut store, "tool:t", &[]).unwrap() else {
        panic!("expected tool continuation");
    };
    let outer4 = cancelled.continuation.unwrap();
    assert!(matches!(
        host.dispatch(outer4, &store),
        exact_runner::Dispatch::Host(100)
    ));
    host.discard(outer4);
    assert!(host
        .parse_tool(
            None,
            Some(outer4),
            &mut store,
            "tool:t",
            &[],
            exact_runner::Dispatch::again_outcome()
        )
        .is_err());
    assert_eq!(host.source.dispatched, [100, 200, 100]);
    assert_eq!(
        host.source.seen_parse,
        [(Some(7), Some(100)), (Some(8), Some(200)), (None, None)]
    );
    assert_eq!(host.source.discarded, [100]);
    let _ = std::fs::remove_dir_all(&tmp);
}
