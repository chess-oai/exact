//! LLP 1069.005 D2: an answer that drew secure randomness is a device read
//! whose value bake leaves out of the plan — unlike a store read, whose
//! empty-store answer is compiled as the fresh install's placeholder — so
//! no random value is shared by every install, and the device asks it.

use crate::source::{boxed, Read, Source};
use exact_kernel::Kernel;
use exact_plan::PersistScope;
use exact_runner::{Answer, DataError, DataSource, Runner, Store, Value};

const SRC: &str = r#"
component App
  resource id = token() as shape string
  resource session = session() as shape string
  resource uuid = uuid() as shape string
  resource digest = digest() as shape number
  view
    column
      text id testId="id"
      text session testId="session"
      text uuid testId="uuid"
      text "{digest}" testId="digest"
"#;

/// `token` draws (as `crypto.randomUUID` does on every executor);
/// `session` reads the device's store.
#[derive(Default)]
struct Device {
    draws: u32,
}

impl DataSource for Device {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
    ) -> Result<Answer, DataError> {
        match source {
            "token" => {
                self.draws += 1;
                store.observe_entropy();
                Ok(Answer::Now(Value::str(&format!("draw {}", self.draws))))
            }
            "session" => {
                store.observe_external_read();
                Ok(Answer::Now(Value::str("signed out")))
            }
            // D5: a Rust source's own helpers, marked as TypeScript's are.
            "uuid" => exact_data::crypto::random_uuid(store).map(|id| Answer::Now(Value::str(&id))),
            "digest" => {
                let bytes = exact_data::crypto::digest(exact_data::crypto::Sha::Sha256, b"abc");
                Ok(Answer::Now(Value::Number(bytes[0] as f64)))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

#[test]
fn bake_compiles_no_value_that_drew_randomness() {
    let plan = contract::bake(contract::compile(SRC).unwrap(), boxed(Device::default())).unwrap();
    let row = |name: &str| {
        plan.resources
            .iter()
            .find(|r| plan.str(r.name) == name)
            .unwrap()
            .clone()
    };
    assert!(row("id").reader && row("id").initial.len == 0);
    assert!(row("session").reader && row("session").initial.len > 0);
    // D5: `exact_data::crypto` marks a Rust source's draw the same way; a
    // digest is pure and compiled.
    assert!(row("uuid").reader && row("uuid").initial.len == 0);
    assert!(!row("digest").reader && row("digest").initial.len > 0);

    // The device answers it, with its own draw.
    let runner = Runner::boot(
        plan,
        boxed(Device { draws: 41 }),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(runner.resource("id"), Some(&Value::str("draw 42")));
    assert!(runner.resource_draws_entropy("id") && runner.resource_reads_store("id"));
    assert!(!runner.resource_draws_entropy("session"));
}

const WRITES: &str = r#"
shape Flag
  ok: bool

component App
  resource id = token() as shape string
  resource session = session() as shape string
  resource both = both() as shape string
  resource live = connect(id) as shape string
  resource watched = watch(session) as shape string
  resource fact = fact() as shape string
  resource factSession = factSession() as shape string
  resource pid = pid() as shape string
  resource wrapped = wrap(pid) as shape string
  mutation signedIn as shape Flag

  action signIn
    send signedIn = signIn()

  view
    column
      text id testId="id"
      text session testId="session"
      text both testId="both"
      text live testId="live"
      text watched testId="watched"
      text fact testId="fact"
      text factSession testId="fact-session"
      text pid testId="pid"
      text wrapped testId="wrapped"
"#;

/// Counts each source's asks; `signIn` keeps a secret.
#[derive(Default)]
struct Writer {
    asks: std::collections::HashMap<String, u32>,
}

impl DataSource for Writer {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        *self.asks.entry(source.into()).or_default() += 1;
        match source {
            "token" => store.observe_entropy(),
            // Draws; once `enabled`, reads the secret too, and answers the same.
            "maybe" => {
                store.observe_entropy();
                if args[0] == Value::Bool(true) {
                    store.get("session");
                }
                return Ok(Answer::Now(Value::str("token")));
            }
            "session" => {
                store.get("session");
            }
            "both" => {
                store.observe_entropy();
                store.get("session");
            }
            "fact" => store.observe_fact(),
            "factSession" => {
                store.observe_fact();
                store.get("session");
            }
            "pid" => {
                return Ok(Answer::Now(Value::str(
                    &exact_data::crypto::process_identity(store),
                )));
            }
            "wrap" => {
                return Ok(Answer::Now(Value::str(&format!(
                    "wrapped:{}",
                    args[0].as_str().unwrap_or("")
                ))));
            }
            "connect" | "watch" | "follow" | "trail" => {}
            "signIn" => {
                // A new value each time, so each write changes the store.
                store.set("session", &format!("ada {}", self.asks["signIn"]))?;
                return Ok(Answer::Now(Value::record(vec![Value::Bool(true)])));
            }
            other => return Err(DataError::UnknownSource(other.into())),
        }
        Ok(Answer::Now(Value::str(source)))
    }

    fn grants(&self) -> &str {
        "secret.keep session\n"
    }
}

/// Each source's asks, in `WRITES`' order.
fn asks(r: &mut Runner<Source>) -> [u32; 8] {
    [
        "token",
        "session",
        "both",
        "connect",
        "watch",
        "fact",
        "factSession",
        "pid",
    ]
    .map(|s| r.source::<Writer>().asks.get(s).copied().unwrap_or(0))
}

/// After `signIn` keeps a secret: who was asked again.
fn sign_in(r: &mut Runner<Source>) -> [u32; 8] {
    let before = asks(r);
    r.act("signIn", vec![]).unwrap();
    let after = asks(r);
    std::array::from_fn(|i| after[i] - before[i])
}

/// D2, "Asking again": a draw or a device fact does not make a resource ask
/// again, so a write to the store asks again the resources whose own ask read
/// it, and not one that only drew randomness (expo/exact#54: Convex's socket,
/// which draws its session id, was opened again by every sign-in) or read a
/// device fact (expo/exact#3597). A resource whose arguments read a reader is
/// asked when they change: `watch(session)` keeps its arguments, as `session`
/// answers the same.
#[test]
fn a_store_write_asks_again_what_read_the_store_not_what_only_drew() {
    let plan =
        contract::bake(contract::compile(WRITES).unwrap(), boxed(Writer::default())).unwrap();
    let row = |name: &str| {
        plan.resources
            .iter()
            .find(|r| plan.str(r.name) == name)
            .unwrap()
    };
    for name in ["fact", "factSession", "pid"] {
        assert!(
            row(name).reader && row(name).initial.len == 0,
            "{name} must be marked reader with empty initial at bake, got initial.len={}",
            row(name).initial.len
        );
    }
    assert_eq!(
        (row("wrapped").initial.len, row("wrapped").initial_args.len),
        (0, 0),
        "downstream resource depending on a device fact must omit both initial and initial_args at bake"
    );
    let mut r = Runner::boot(
        plan,
        boxed(Writer::default()),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(
        asks(&mut r),
        [1; 8],
        "the device asks every reader at boot rather than adopting bake's fallback"
    );
    // token (drew), session (read), both (drew and read), connect(id), watch(session),
    // fact (device fact), factSession (device fact and secret), pid (process_identity).
    assert_eq!(sign_in(&mut r), [0, 1, 1, 0, 0, 0, 1, 0]);
    // Still the device's: bake marks each as a device reader and omits initial.
    assert!(r.resource_draws_entropy("id") && r.resource_reads_store("id"));
    assert!(r.resource_reads_store("live"));
    assert!(r.resource_reads_store("fact") && !r.resource_draws_entropy("fact"));
    assert!(r.resource_reads_store("factSession") && !r.resource_draws_entropy("factSession"));
    assert!(r.resource_reads_store("pid") && !r.resource_draws_entropy("pid"));
}

/// Checkpoint adoption asks a Rust `process_identity()` reader once at hydration
/// independently of secret-store invalidation so the client never retains the
/// renderer's process UUID (expo/exact#3597).
#[test]
fn checkpoint_adoption_reasks_rust_process_identity_without_secret_invalidation() {
    let src = r#"
component App
  resource pid = pid() as shape string
  view
    text pid
"#;
    #[derive(Default)]
    struct PidSource {
        id: &'static str,
        asks: usize,
    }
    impl DataSource for PidSource {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(
            &mut self,
            store: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            match source {
                "pid" => {
                    self.asks += 1;
                    let _ = exact_data::crypto::process_identity(store);
                    Ok(Answer::Now(Value::str(&format!(
                        "{}:{}",
                        self.id, self.asks
                    ))))
                }
                _ => Err(DataError::UnknownSource(source.into())),
            }
        }
        fn grants(&self) -> &str {
            "secret.keep session\n"
        }
    }
    let plan = contract::compile(src).unwrap();
    let rendered = Runner::boot(
        plan.clone(),
        PidSource {
            id: "renderer-pid",
            asks: 0,
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let checkpoint = rendered.document_checkpoint("/");
    assert!(checkpoint.readers.is_empty());
    assert_eq!(checkpoint.open, vec![0]);

    for secrets in [vec![], vec![("session".into(), b"ada".to_vec())]] {
        let mut client = Runner::boot_checkpoint(
            plan.clone(),
            PidSource {
                id: "client-pid",
                asks: 0,
            },
            Kernel::with_monospace(),
            &checkpoint,
            secrets,
            Default::default(),
            Default::default(),
            "/",
        )
        .unwrap();
        assert_eq!(
            client.resource("pid"),
            Some(&Value::str("client-pid:1")),
            "client must replace renderer's process identity at hydration"
        );
        client
            .store_changed(
                vec![("session".into(), b"next".to_vec())],
                PersistScope::App,
                None,
            )
            .unwrap();
        assert_eq!(
            client.resource("pid"),
            Some(&Value::str("client-pid:1")),
            "secret store write must not re-ask process_identity() after hydration"
        );
    }
}

/// The same after a reload: what each reader's last ask read is carried.
#[test]
fn a_reload_carries_which_readers_only_drew() {
    let plan =
        contract::bake(contract::compile(WRITES).unwrap(), boxed(Writer::default())).unwrap();
    let r = Runner::boot(
        plan.clone(),
        boxed(Writer::default()),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut reloaded = Runner::boot_carrying(
        plan,
        boxed(Writer::default()),
        Kernel::with_monospace(),
        &r.carry(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(asks(&mut reloaded), [0; 8], "every answer was carried");
    assert_eq!(sign_in(&mut reloaded), [0, 1, 1, 0, 0, 0, 1, 0]);
}

const LATER: &str = r#"
shape Flag
  ok: bool

component App
  state enabled = false
  resource id = maybe(enabled) as shape string
  resource live = follow(id) as shape string
  derive key = `${id}!`
  resource trailed = trail(key) as shape string
  mutation signedIn as shape Flag

  action enable
    enabled = true
  action signIn
    send signedIn = signIn()

  view
    column
      text live testId="live"
      text trailed testId="trailed"
"#;

/// An upstream answer that starts reading the store is asked again by a store
/// write from then on, and while it gives the same value its dependents keep
/// their arguments and ask nothing, whether they read it directly or through
/// a derive.
#[test]
fn a_store_write_asks_no_dependent_whose_arguments_stay() {
    let plan = contract::bake(contract::compile(LATER).unwrap(), boxed(Writer::default())).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(Writer::default()),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    // `follow` takes `id` directly, `trail` through a derive.
    let asks = |r: &mut Runner<Source>| {
        ["maybe", "follow", "trail"].map(|s| r.source::<Writer>().asks.get(s).copied().unwrap_or(0))
    };
    let before = asks(&mut r);
    r.act("signIn", vec![]).unwrap();
    assert_eq!(asks(&mut r), before, "each only drew");
    r.act("enable", vec![]).unwrap();
    let enabled = asks(&mut r);
    assert_eq!(
        enabled,
        [before[0] + 1, before[1], before[2]],
        "the same answer: both keep their arguments"
    );
    r.act("signIn", vec![]).unwrap();
    assert_eq!(asks(&mut r), [enabled[0] + 1, enabled[1], enabled[2]]);
}

/// `token()` asks with a GET; its reply's turn draws randomness and answers
/// outside its shape, so the reply's commit is refused and a later one fails
/// the resource.
#[derive(Default)]
struct Drawn {
    asks: u32,
}

impl DataSource for Drawn {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        self.asks += 1;
        Ok(Answer::Later(exact_runner::Request::get(
            "https://example.test/token",
        )))
    }
    fn parse(
        &mut self,
        store: &mut Store,
        _: &str,
        _: &[Value],
        _: exact_runner::Outcome,
    ) -> Result<Answer, DataError> {
        store.observe_entropy();
        Ok(Answer::Now(Value::Number(7.0)))
    }
    fn grants(&self) -> &str {
        "secret.keep session\n"
    }
}

/// A refused reply keeps what its turn read, and a turn that only drew
/// randomness read nothing the store holds: no store write asks it again.
#[test]
fn a_refused_reply_that_only_drew_is_asked_again_by_no_store_write() {
    let src = "component App
  resource id = token() as shape string else empty()
  view
    text id
";
    let mut r = Runner::boot(
        contract::compile(src).unwrap(),
        boxed(Drawn::default()),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let ticket = r.take_requests()[0].ticket;
    let reply = exact_runner::Outcome::Response(exact_runner::Response {
        status: 200,
        headers: Vec::new(),
        body: Vec::new(),
    });
    r.fulfill(ticket, reply).unwrap();
    r.store_changed(
        vec![("session".into(), b"ada".to_vec())],
        PersistScope::App,
        None,
    )
    .unwrap();
    assert_eq!(r.source::<Drawn>().asks, 1);
}

#[derive(Default)]
struct FactReply {
    asks: u32,
}

impl DataSource for FactReply {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        self.asks += 1;
        Ok(Answer::Later(exact_runner::Request::get(
            "https://example.test/fact",
        )))
    }
    fn parse(
        &mut self,
        store: &mut Store,
        _: &str,
        _: &[Value],
        _: exact_runner::Outcome,
    ) -> Result<Answer, DataError> {
        store.observe_fact();
        Ok(Answer::Now(Value::Number(7.0)))
    }
    fn grants(&self) -> &str {
        "secret.keep session\n"
    }
}

/// A refused reply whose turn read only a device fact is asked again by no store write.
#[test]
fn a_refused_reply_that_only_read_a_fact_is_asked_again_by_no_store_write() {
    let src = "component App
  resource id = fact() as shape string else empty()
  view
    text id
";
    let mut r = Runner::boot(
        contract::compile(src).unwrap(),
        boxed(FactReply::default()),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let ticket = r.take_requests()[0].ticket;
    let reply = exact_runner::Outcome::Response(exact_runner::Response {
        status: 200,
        headers: Vec::new(),
        body: Vec::new(),
    });
    r.fulfill(ticket, reply).unwrap();
    r.store_changed(
        vec![("session".into(), b"ada".to_vec())],
        PersistScope::App,
        None,
    )
    .unwrap();
    assert_eq!(r.source::<FactReply>().asks, 1);
}

/// Booting a baked store-reading resource with a declared
/// placeholder cold with secrets (`secrets_unseen`) must keep showing its
/// placeholder across `data_ready()` while `Answer::Later` is in flight, rather
/// than resurrecting the baked logged-out `row.initial`.
#[test]
fn cold_boot_with_secrets_keeps_placeholder_across_data_ready_when_source_answers_later() {
    struct SignedOutThenLater {
        ready: bool,
    }
    impl DataSource for SignedOutThenLater {
        fn ready(&self) -> bool {
            self.ready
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
            _: &[Value],
        ) -> Result<Answer, DataError> {
            assert_eq!(source, "me");
            if let Some(tok) = store.get("session") {
                return Ok(Answer::Later(exact_runner::Request::get(&format!(
                    "https://example.test/me?t={tok}"
                ))));
            }
            Ok(Answer::Now(Value::record(vec![Value::str("signed-out")])))
        }
    }
    let src = r#"
shape User
  name: string
component App
  resource me = me() as shape User else empty(name="loading")
  view
    text me.name
"#;
    let baked = contract::bake(
        contract::compile(src).unwrap(),
        boxed(SignedOutThenLater { ready: true }),
    )
    .unwrap();
    let me_row = baked
        .resources
        .iter()
        .find(|r| baked.str(r.name) == "me")
        .unwrap();
    assert!(me_row.reader && me_row.initial.len > 0);

    let mut runner = Runner::boot_stored(
        baked,
        boxed(SignedOutThenLater { ready: false }),
        Kernel::with_monospace(),
        vec![("session".into(), b"ada".to_vec())],
        Default::default(),
        "/",
    )
    .unwrap();
    let loading = Value::record(vec![Value::str("loading")]);
    assert_eq!(runner.resource("me"), Some(&loading));
    assert!(runner.resource_is_placeholder("me"));

    runner.source::<SignedOutThenLater>().ready = true;
    runner.data_ready().unwrap();
    assert_eq!(runner.take_requests().len(), 1);
    assert_eq!(
        runner.resource("me"),
        Some(&loading),
        "data_ready returning Answer::Later must keep placeholder instead of resurrecting baked signed-out"
    );
    assert!(runner.resource_is_placeholder("me"));
}

/// A build-host fact read inside a list member or an
/// `else` placeholder must taint the declaring list / resource showing the
/// placeholder so downstream resources omit both `initial` and `initial_args`.
#[test]
fn bake_omits_initial_for_downstream_of_list_member_and_else_placeholder_facts() {
    #[derive(Default)]
    struct MemberAndElseFacts;
    impl DataSource for MemberAndElseFacts {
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
                "factItem" => {
                    store.observe_fact();
                    Ok(Answer::Now(Value::str(&format!(
                        "build-host:{}",
                        args[0].as_str().unwrap_or("")
                    ))))
                }
                "wrapList" => {
                    let joined = match args.first() {
                        Some(Value::List(items)) => items
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(","),
                        _ => String::new(),
                    };
                    Ok(Answer::Now(Value::str(&format!("list:{joined}"))))
                }
                "slow" => Ok(Answer::Later(exact_runner::Request::get(
                    "https://example.test/slow",
                ))),
                "factFallback" => {
                    store.observe_fact();
                    Ok(Answer::Now(Value::str("build-host-fallback")))
                }
                "wrap" => Ok(Answer::Now(Value::str(&format!(
                    "wrap:{}",
                    args[0].as_str().unwrap_or("")
                )))),
                other => Err(DataError::UnknownSource(other.into())),
            }
        }
    }
    let src = r#"
component App
  resource items = factItem(x) for x in ["a"] as shape string
  resource wrappedList = wrapList(items) as shape string
  resource primary = slow() as shape string else factFallback()
  resource wrappedElse = wrap(primary) as shape string
  view
    column
      text wrappedList
      text wrappedElse
"#;
    let baked = contract::bake(contract::compile(src).unwrap(), boxed(MemberAndElseFacts)).unwrap();
    for name in ["wrappedList", "wrappedElse", "primary#else"] {
        let row = baked
            .resources
            .iter()
            .find(|r| baked.str(r.name) == name)
            .unwrap();
        assert_eq!(
            (row.initial.len, row.initial_args.len),
            (0, 0),
            "{name} must not bake build-host fact into initial/initial_args"
        );
    }
}

/// Bake taint must follow `row.gate` (`when`) so a
/// resource gated by a device fact and any downstream copy omit both `initial`
/// and `initial_args`, never showing the build host's value on a cold boot.
#[test]
fn bake_omits_initial_for_fact_gated_resource_and_downstream_copy() {
    struct FactGate {
        ready: bool,
        enabled: bool,
    }
    impl DataSource for FactGate {
        fn ready(&self) -> bool {
            self.ready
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
                "factFlag" => {
                    store.observe_fact();
                    Ok(Answer::Now(Value::Bool(self.enabled)))
                }
                "featureText" => Ok(Answer::Now(Value::str("feature-is-present"))),
                "copyText" => Ok(Answer::Now(args[0].clone())),
                other => Err(DataError::UnknownSource(other.into())),
            }
        }
    }
    let src = r#"
component App
  resource enabled = factFlag() as shape bool
  resource picked = featureText() when enabled as shape string
  resource display = copyText(picked) as shape string
  view
    column
      text picked
      text display
"#;
    let baked = contract::bake(
        contract::compile(src).unwrap(),
        boxed(FactGate {
            ready: true,
            enabled: true,
        }),
    )
    .unwrap();
    for name in ["enabled", "picked", "display"] {
        let row = baked
            .resources
            .iter()
            .find(|r| baked.str(r.name) == name)
            .unwrap();
        assert_eq!(
            (row.initial.len, row.initial_args.len),
            (0, 0),
            "{name} must not bake build-host fact-gated value into initial/initial_args"
        );
    }
    let cold = Runner::boot(
        baked,
        boxed(FactGate {
            ready: false,
            enabled: false,
        }),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(cold.resource("enabled"), Some(&Value::Bool(false)));
    assert_eq!(cold.resource("picked"), Some(&Value::str("")));
    assert_eq!(cold.resource("display"), Some(&Value::str("")));
}
