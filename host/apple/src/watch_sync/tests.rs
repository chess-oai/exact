//! The adapter over real stores: what the search in `import_tests` cannot see.
use super::*;
use ibex2::{host::Host, kv::MemoryStore, secrets};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};

fn plan() -> Plan {
    contract::compile("component A\n  state liked = false persist\n  view\n    text \"watch\"\n")
        .unwrap()
}
fn policy() -> Value {
    json!({"state":["liked"],"secrets":["seed"]})
}
fn request(op: &str) -> Value {
    json!({"op":op,"policy":policy(),"sender":"phone"})
}
fn apply(revision: u64, seed: Value, state: Value) -> Value {
    let mut r = request("apply");
    r["snapshot"] = json!({"sender":"phone","revision":revision,"values":{"seed":seed,"exact.state.liked":state}});
    r
}
struct Refusing {
    values: secrets::MemoryStore,
    fail: Arc<AtomicBool>,
}
impl secrets::SecretStore for Refusing {
    fn get(&self, name: &str) -> Result<Option<String>, ibex2::boundary::HostError> {
        self.values.get(name)
    }
    fn set(&self, name: &str, value: &str) -> Result<(), ibex2::boundary::HostError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(ibex2::boundary::HostError::Failed("injected".into()));
        }
        self.values.set(name, value)
    }
    fn forget(&self, name: &str) -> Result<(), ibex2::boundary::HostError> {
        self.values.forget(name)
    }
}
fn store() -> (Platform, Arc<AtomicBool>) {
    let fail = Arc::new(AtomicBool::new(false));
    let bindings = crate::store::endow_in(
        Host::new()
            .with_kv_store(Box::new(MemoryStore::new()))
            .with_secret_store(Box::new(Refusing {
                values: secrets::MemoryStore::new(),
                fail: fail.clone(),
            })),
        "secret.keep seed",
    )
    .unwrap();
    (Platform::of(&bindings), fail)
}

thread_local! {
    pub(super) static FLOOR_ROOT: std::cell::RefCell<Option<std::path::PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

struct SealFixture(crate::TempDir);

impl SealFixture {
    fn new(case: &str) -> Self {
        use ibex2::secrets::SecretStore;
        let secrets = Arc::new(secrets::MemoryStore::new());
        secrets.set("seed", "synthetic-private-seed").unwrap();
        let root = std::env::temp_dir().join(format!("exact-watch-{case}-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        crate::store::PLATFORM.with(|p| assert!(p.replace(Some(secrets)).is_none()));
        FLOOR_ROOT.with(|p| assert!(p.replace(Some(root.clone())).is_none()));
        Self(crate::TempDir(root))
    }
}

impl Drop for SealFixture {
    fn drop(&mut self) {
        crate::store::PLATFORM.with(|p| assert!(p.take().is_some()));
        FLOOR_ROOT.with(|p| assert_eq!(p.take().as_deref(), Some(self.0.as_ref())));
    }
}

#[test]
fn the_phone_floor_is_durable_and_independent_of_widgets() {
    const CHILD: &str = "EXACT_WATCH_FLOOR_TEST";
    const APP: &str = "test.exact.watch-floor";
    if std::env::var_os(CHILD).is_none() {
        let home = crate::TempDir(
            std::env::temp_dir().join(format!("exact-watch-floor-{}", std::process::id())),
        );
        std::fs::create_dir(&*home).unwrap();
        for stage in [
            "record",
            "add-widgets",
            "named-record",
            "named-add-widgets",
            "named-fresh",
            "memory",
        ] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "watch_sync::tests::the_phone_floor_is_durable_and_independent_of_widgets",
                ])
                .env(CHILD, stage)
                .env("HOME", &*home)
                .env("XDG_DATA_HOME", home.join("data"))
                .env_remove("EXACT_AGENT")
                .env_remove("EXACT_AGENT_STORAGE")
                .env_remove("EXACT_AGENT_STORAGE_FRESH")
                .env_remove("EXACT_STORE")
                .env_remove("EXACT_APP_GROUP_APP")
                .env_remove("EXACT_APP_GROUP_ROOT");
            if stage.starts_with("named-") {
                child
                    .env("EXACT_AGENT", "1")
                    .env("EXACT_AGENT_STORAGE", "floor-test");
            }
            if stage == "named-fresh" {
                child.env("EXACT_AGENT_STORAGE_FRESH", "1");
            }
            if matches!(stage, "add-widgets" | "named-add-widgets" | "named-fresh") {
                child
                    .env("EXACT_APP_GROUP_APP", APP)
                    .env("EXACT_APP_GROUP_ROOT", home.join("widgets"));
            } else if stage == "memory" {
                child.env("EXACT_STORE", "memory");
            }
            let output = child.output().unwrap();
            assert!(
                output.status.success(),
                "{stage}: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return;
    }

    extern "C" fn reply(bytes: *const u8, len: usize, context: usize) {
        // SAFETY: call lends the bytes until it returns, as the test does the reply slot.
        unsafe {
            *(context as *mut Value) =
                serde_json::from_slice(std::slice::from_raw_parts(bytes, len)).unwrap();
        }
    }
    extern "C" fn seal(_: *const u8, _: usize, _: Reply, _: usize) {
        SEALED.with(|sealed| sealed.set(true));
    }
    thread_local! { static SEALED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

    let mut plan = plan();
    plan.app_id = APP.into();
    let plan = plan.encode();
    let send = |request: Value| {
        let input = serde_json::to_vec(&request).unwrap();
        let mut result = Value::Null;
        // SAFETY: both inputs and the reply slot remain live during this synchronous call.
        unsafe {
            call(
                plan.as_ptr(),
                plan.len(),
                input.as_ptr(),
                input.len(),
                Some(seal),
                reply,
                &mut result as *mut _ as usize,
            );
        }
        result
    };
    let mut observe = json!({"op":"observe","app":APP,"recipient":"watch"});
    let mut snapshot = request("snapshot");
    snapshot["app"] = json!(APP);
    snapshot["grants"] = json!("");
    snapshot["policy"] = json!({"state":[],"secrets":[]});
    snapshot["recipient"] = json!("watch");
    snapshot["publicKey"] = json!("classic");
    snapshot["suite"] = json!(true);
    match std::env::var(CHILD).unwrap().as_str() {
        "record" | "named-record" => assert_eq!(send(observe)["recorded"], true),
        "add-widgets" | "named-add-widgets" => {
            let response = send(snapshot);
            assert_eq!(response["floored"], true, "{response}");
        }
        "named-fresh" => {
            crate::picker::empty_fresh_tree(APP, "").unwrap();
            let response = send(snapshot);
            assert_ne!(response["floored"], true, "{response}");
            assert!(SEALED.with(std::cell::Cell::get));
            return;
        }
        "memory" => {
            observe["recipient"] = json!("unrecorded-watch");
            snapshot["recipient"] = observe["recipient"].clone();
            let response = send(observe);
            assert_eq!(response["floorUnavailable"], true, "{response}");
            snapshot["publicKey2"] = json!("hybrid");
            let response = send(snapshot.clone());
            assert_eq!(response["floorUnavailable"], true, "{response}");
            snapshot.as_object_mut().unwrap().remove("publicKey2");
            let response = send(snapshot);
            assert_eq!(response["floorUnavailable"], true, "{response}");
        }
        stage => panic!("unexpected floor test stage: {stage}"),
    }
    assert!(!SEALED.with(std::cell::Cell::get));
}
#[test]
fn transport_reply_never_returns_a_plaintext_snapshot() {
    let _fixture = SealFixture::new("sealed-reply");
    let plan = plan().encode();
    let mut request = request("snapshot");
    request["app"] = json!("");
    request["grants"] = json!("secret.keep seed");
    request["recipient"] = json!("watch");
    request["publicKey"] = json!("classic-fixture");
    let input = serde_json::to_vec(&request).unwrap();
    extern "C" fn reply(bytes: *const u8, len: usize, context: usize) {
        // SAFETY: call owns its bytes, and this test owns the reply until it returns.
        unsafe {
            *(context as *mut Vec<u8>) = std::slice::from_raw_parts(bytes, len).to_vec();
        }
    }
    extern "C" fn seal(bytes: *const u8, len: usize, reply: Reply, context: usize) {
        // SAFETY: call lends this input for the synchronous callback.
        let input: Value =
            serde_json::from_slice(unsafe { std::slice::from_raw_parts(bytes, len) }).unwrap();
        assert_eq!(
            input["snapshot"]["values"]["seed"],
            "synthetic-private-seed"
        );
        assert_eq!(input["format"], 1);
        assert_eq!(input["publicKey"], "classic-fixture");
        let envelope = json!({"format":1,"recipient":"watch","sender":"phone","revision":1,
            "state":{},"names":["seed"],"encapsulated":"fixture","ciphertext":"sealed-fixture"});
        let output = serde_json::to_vec(&envelope).unwrap();
        reply(output.as_ptr(), output.len(), context);
    }
    let mut output = Vec::<u8>::new();
    // SAFETY: the buffers and callback live through this synchronous call.
    unsafe {
        call(
            plan.as_ptr(),
            plan.len(),
            input.as_ptr(),
            input.len(),
            Some(seal),
            reply,
            &mut output as *mut _ as usize,
        );
    }
    assert!(!String::from_utf8_lossy(&output).contains("synthetic-private-seed"));
    let response: Value = serde_json::from_slice(&output).unwrap();
    assert!(response.get("values").is_none());
    assert_eq!(
        response,
        json!({"format":1,"recipient":"watch","sender":"phone","revision":1,
        "state":{},"names":["seed"],"encapsulated":"fixture","ciphertext":"sealed-fixture"})
    );
}

#[test]
fn format2_key_material_is_budgeted_separately_from_grants() {
    let _fixture = SealFixture::new("key2-budget");
    let plan = plan().encode();
    let send = |request: &Value| {
        let input = serde_json::to_vec(request).unwrap();
        let mut output = Vec::<u8>::new();
        extern "C" fn reply(bytes: *const u8, len: usize, context: usize) {
            // SAFETY: call owns its bytes, and this test owns the reply until it returns.
            unsafe {
                *(context as *mut Vec<u8>) = std::slice::from_raw_parts(bytes, len).to_vec();
            }
        }
        extern "C" fn seal(bytes: *const u8, len: usize, reply: Reply, context: usize) {
            // SAFETY: call lends this input for the synchronous callback.
            let input: Value =
                serde_json::from_slice(unsafe { std::slice::from_raw_parts(bytes, len) }).unwrap();
            let envelope = json!({
                "format": input["format"], "recipient": input["recipient"],
                "sender": input["snapshot"]["sender"], "revision": input["snapshot"]["revision"],
                "state": {}, "names": ["seed"], "encapsulated": "fixture", "ciphertext": "fixture"
            });
            let output = serde_json::to_vec(&envelope).unwrap();
            reply(output.as_ptr(), output.len(), context);
        }
        // SAFETY: the buffers and callback live through this synchronous call.
        unsafe {
            call(
                plan.as_ptr(),
                plan.len(),
                input.as_ptr(),
                input.len(),
                Some(seal),
                reply,
                &mut output as *mut _ as usize,
            );
        }
        serde_json::from_slice::<Value>(&output).unwrap()
    };

    let key2 = "A".repeat(PUBLIC_KEY2_B64_LIMIT);
    let mut request = request("snapshot");
    request["app"] = json!("");
    request["grants"] = json!(format!(
        "secret.keep seed\nenv.read {}",
        "a".repeat(239_000)
    ));
    request["recipient"] = json!("watch");
    request["publicKey"] = json!("classic-fixture");
    request["publicKey2"] = json!(key2);
    request["suite"] = json!(true);
    request["unrecorded"] = json!(false);
    assert_eq!(send(&request)["format"], 2);

    // An oversized publicKey2 is refused even when the total request is small.
    let mut bad_key = request.clone();
    bad_key["grants"] = json!("secret.keep seed");
    bad_key["publicKey2"] = json!("A".repeat(PUBLIC_KEY2_B64_LIMIT + 1));
    assert_eq!(send(&bad_key)["refused"], true);

    // Grants that exceed INPUT_LIMIT on their own are still refused.
    let mut huge_grants = request.clone();
    huge_grants["grants"] = json!(format!(
        "secret.keep seed\nenv.read {}",
        "a".repeat(241_000)
    ));
    assert_eq!(send(&huge_grants)["refused"], true);

    // Non-snapshot operations do not receive the format-2 key budget.
    let mut large_apply = apply(1, json!("seed"), json!("true"));
    large_apply["app"] = json!("");
    large_apply["grants"] = json!(format!(
        "secret.keep seed\nenv.read {}",
        "a".repeat(240_500)
    ));
    assert_eq!(send(&large_apply)["refused"], true);
}

#[test]
fn the_seal_callback_follows_the_durable_selection() {
    use ibex2::{boundary::HostError, kv::KvStore};
    use std::{cell::RefCell, sync::Mutex};

    #[derive(Default)]
    struct Faults {
        fail_read: bool,
        fail_put: bool,
    }
    struct FloorKv {
        data: MemoryStore,
        faults: Arc<Mutex<Faults>>,
    }
    thread_local! {
        static EVENTS: RefCell<Vec<(u8, String)>> = const { RefCell::new(Vec::new()) };
    }
    impl KvStore for FloorKv {
        fn get(&self, scope: &str, key: &str) -> Result<Option<Vec<u8>>, HostError> {
            if key == "floor" && self.faults.lock().unwrap().fail_read {
                return Err(HostError::Failed("refused floor read".into()));
            }
            self.data.get(scope, key)
        }
        fn set(&self, scope: &str, key: &str, value: &[u8]) -> Result<(), HostError> {
            if key == "floor" {
                if self.faults.lock().unwrap().fail_put {
                    return Err(HostError::Failed("refused floor put".into()));
                }
                self.data.set(scope, key, value)?;
                EVENTS.with_borrow_mut(|events| {
                    events.push((0, String::from_utf8_lossy(value).into()))
                });
                return Ok(());
            }
            self.data.set(scope, key, value)
        }
        fn delete(&self, scope: &str, key: &str) -> Result<(), HostError> {
            self.data.delete(scope, key)
        }
        fn keys(&self, scope: &str) -> Result<Vec<String>, HostError> {
            self.data.keys(scope)
        }
    }
    extern "C" fn seal(bytes: *const u8, len: usize, reply: Reply, context: usize) {
        // SAFETY: the synchronous caller owns the slice through this callback.
        let input: Value =
            serde_json::from_slice(unsafe { std::slice::from_raw_parts(bytes, len) }).unwrap();
        let format = input["format"].as_u64().unwrap() as u8;
        let key = input["publicKey"].as_str().unwrap();
        EVENTS.with_borrow_mut(|events| events.push((format, key.to_owned())));
        if key == "oversized" {
            reply(std::ptr::null(), LIMIT + 1, context);
            return;
        }
        let output = serde_json::to_vec(&json!({
            "format": if key == "wrong-format" { 1 } else { format },
            "recipient":input["recipient"], "sender":input["snapshot"]["sender"],
            "revision":input["snapshot"]["revision"], "state":{}, "names":[],
            "encapsulated":"fixture", "ciphertext":"fixture"
        }))
        .unwrap();
        reply(output.as_ptr(), output.len(), context);
    }

    let plan = plan();
    let faults = Arc::new(Mutex::new(Faults::default()));
    let floors = FloorKv {
        data: MemoryStore::new(),
        faults: faults.clone(),
    };
    let (store, _) = store();
    let mut request = request("snapshot");
    request["recipient"] = json!("watch");
    request["publicKey"] = json!("classic");
    request["suite"] = json!(true);
    let send =
        |request: &Value| snapshot(&store, &floors, &plan, "secret.keep seed", request, seal);
    let events = || EVENTS.with_borrow_mut(std::mem::take);

    faults.lock().unwrap().fail_put = true;
    assert_eq!(send(&request).unwrap()["format"], 1);
    assert_eq!(events(), [(1, "classic".into())]);
    request["publicKey2"] = json!("hybrid");
    assert!(matches!(send(&request), Err(Refusal::FloorUnavailable)));
    assert!(events().is_empty());
    assert!(floors.get(WATCH_SCOPE, "floor").unwrap().is_none());

    faults.lock().unwrap().fail_put = false;
    assert_eq!(send(&request).unwrap()["format"], 2);
    assert_eq!(events(), [(0, "[\"watch\"]".into()), (2, "hybrid".into())]);
    request["publicKey2"] = json!("wrong-format");
    assert!(matches!(send(&request), Err(Refusal::Invalid)));
    assert_eq!(events(), [(2, "wrong-format".into())]);
    request.as_object_mut().unwrap().remove("publicKey2");
    assert!(matches!(
        send(&request),
        Err(Refusal::NoKey { floored: true })
    ));
    assert!(events().is_empty());
    assert!(store.watch_meta("sender").unwrap().is_none());

    request["recipient"] = json!("large-watch");
    request["publicKey2"] = json!("oversized");
    assert!(matches!(send(&request), Err(Refusal::Oversized)));
    assert_eq!(
        events(),
        [
            (0, "[\"watch\",\"large-watch\"]".into()),
            (2, "oversized".into())
        ]
    );
    request.as_object_mut().unwrap().remove("publicKey2");
    assert!(matches!(
        send(&request),
        Err(Refusal::NoKey { floored: true })
    ));
    assert!(events().is_empty());
    assert!(store.watch_meta("sender").unwrap().is_none());

    faults.lock().unwrap().fail_read = true;
    assert!(matches!(send(&request), Err(Refusal::FloorUnavailable)));
    faults.lock().unwrap().fail_read = false;
    for corrupt in ["null", "{}", "[null]", "\"All\"", "[", "42"] {
        floors
            .set(WATCH_SCOPE, "floor", corrupt.as_bytes())
            .unwrap();
        events();
        assert!(matches!(send(&request), Err(Refusal::FloorUnavailable)));
        assert!(events().is_empty());
        assert_eq!(
            floors.get(WATCH_SCOPE, "floor").unwrap().as_deref(),
            Some(corrupt.as_bytes())
        );
    }
}

#[test]
fn retained_context_ignores_removed_names_before_retiring_replicas() {
    let plan = plan();
    let (watch, _) = store();
    transact(
        &watch,
        &plan,
        "secret.keep seed",
        &apply(1, json!("old"), json!("true")),
    )
    .unwrap();
    let mut incoming = apply(1, json!("old"), json!("invalid"));
    incoming["policy"]["secrets"] = json!([]);
    assert!(transact(&watch, &plan, "", &incoming).is_err());
    assert_eq!(watch.watch_read("seed").unwrap().as_deref(), Some("old"));
    incoming["snapshot"]["values"]["exact.state.liked"] = json!("false");
    assert_eq!(
        transact(&watch, &plan, "", &incoming).unwrap()["applied"],
        true
    );
    assert_eq!(watch.watch_read("seed").unwrap(), None);
    assert_eq!(
        watch.watch_read("exact.state.liked").unwrap().as_deref(),
        Some("false")
    );
}

#[test]
fn sender_replacement_keeps_a_bounded_recent_history() {
    let plan = plan();
    let (watch, _) = store();
    for n in 0..40 {
        let mut incoming = apply(1, json!("new"), json!("true"));
        incoming["snapshot"]["sender"] = json!(format!("phone-{n}"));
        assert_eq!(
            transact(&watch, &plan, "secret.keep seed", &incoming).unwrap()["applied"],
            true
        );
    }
    let meta: Value =
        serde_json::from_slice(&watch.watch_meta("received").unwrap().unwrap()).unwrap();
    assert_eq!(meta["retired"].as_array().unwrap().len(), 32);
    assert_eq!(meta["retired"][0], "phone-7");
    let mut stale = apply(2, json!("stale"), json!("false"));
    stale["snapshot"]["sender"] = json!("phone-38");
    assert_eq!(
        transact(&watch, &plan, "secret.keep seed", &stale).unwrap()["applied"],
        false
    );
}

#[test]
fn initial_snapshot_change_deletion_and_revision_order() {
    let plan = plan();
    let (phone, _) = store();
    let (watch, _) = store();
    let initial = transact(&phone, &plan, "secret.keep seed", &request("snapshot")).unwrap();
    assert!(initial["values"]["seed"].is_null());
    assert_eq!(initial["revision"], 1);
    phone
        .watch_write(&StoreWrite {
            durable: false,
            name: "seed".into(),
            value: Some(b"fixture".to_vec()),
        })
        .unwrap();
    let changed = transact(&phone, &plan, "secret.keep seed", &request("snapshot")).unwrap();
    assert_eq!(changed["values"]["seed"], "fixture");
    assert_eq!(
        changed["revision"], 1,
        "a snapshot that was never handed over spends no revision"
    );
    // A repeated or older revision changes nothing, whatever it carries.
    for (revision, seed, applied) in [
        (2, "fixture", true),
        (2, "repeated", false),
        (1, "older", false),
    ] {
        let reply = transact(
            &watch,
            &plan,
            "secret.keep seed",
            &apply(revision, json!(seed), json!("true")),
        )
        .unwrap();
        assert_eq!(
            reply["applied"], applied,
            "revision {revision} carrying {seed}"
        );
        assert_eq!(
            watch.watch_read("seed").unwrap().as_deref(),
            Some("fixture")
        );
    }
    transact(
        &watch,
        &plan,
        "secret.keep seed",
        &apply(3, Value::Null, json!("false")),
    )
    .unwrap();
    assert_eq!(watch.watch_read("seed").unwrap(), None);
    let mut replaced = apply(1, json!("new"), json!("true"));
    replaced["snapshot"]["sender"] = json!("new-phone");
    transact(&watch, &plan, "secret.keep seed", &replaced).unwrap();
    transact(
        &watch,
        &plan,
        "secret.keep seed",
        &apply(100, json!("old"), json!("false")),
    )
    .unwrap();
    assert_eq!(watch.watch_read("seed").unwrap().as_deref(), Some("new"));
}
#[test]
fn whole_validation_precedes_writes_and_policy_removal_deletes_only_imports() {
    let plan = plan();
    let (watch, _) = store();
    let mut bad = apply(1, json!("new"), json!("wrong type"));
    assert!(transact(&watch, &plan, "secret.keep seed", &bad).is_err());
    assert_eq!(watch.watch_read("seed").unwrap(), None);
    bad = apply(1, json!("new"), json!("true"));
    bad["snapshot"]["values"]["unknown"] = json!("x");
    assert_eq!(
        transact(&watch, &plan, "secret.keep seed", &bad).unwrap()["applied"],
        true
    );
    for grants in ["", "secret.keep seed user-presence optional"] {
        assert!(transact(
            &watch,
            &plan,
            grants,
            &apply(1, json!("new"), json!("true"))
        )
        .is_err());
    }
    transact(
        &watch,
        &plan,
        "secret.keep seed",
        &apply(1, json!("new"), json!("true")),
    )
    .unwrap();
    let mut removed = request("cleanup");
    removed["policy"]["secrets"] = json!([]);
    transact(&watch, &plan, "secret.keep seed", &removed).unwrap();
    assert_eq!(watch.watch_read("seed").unwrap(), None);
    assert_eq!(
        watch.watch_read("exact.state.liked").unwrap().as_deref(),
        Some("true")
    );
}
#[test]
fn interrupted_import_is_not_completed_or_exposed_and_retries_idempotently() {
    use crate::store::KeptStore;
    let plan = plan();
    let (watch, fail) = store();
    fail.store(true, Ordering::SeqCst);
    let incoming = apply(4, json!("new"), json!("true"));
    assert!(transact(&watch, &plan, "secret.keep seed", &incoming).is_err());
    assert!(watch.watch_meta("received").unwrap().is_none());
    assert!(transact(&watch, &plan, "secret.keep seed", &request("ready")).is_err());
    let read = watch.snapshot(Vec::new());
    assert!(!read.complete);
    assert!(read.values.is_empty());
    fail.store(false, Ordering::SeqCst);
    transact(
        &watch,
        &plan,
        "secret.keep seed",
        &apply(3, json!("old"), json!("false")),
    )
    .unwrap_err();
    assert_eq!(watch.watch_read("seed").unwrap(), None);
    transact(&watch, &plan, "secret.keep seed", &incoming).unwrap();
    let read = watch.snapshot(Vec::new());
    assert!(read.complete);
    assert_eq!(read.values.len(), 2);
    assert_eq!(watch.watch_read("seed").unwrap().as_deref(), Some("new"));
    assert_eq!(
        transact(&watch, &plan, "secret.keep seed", &request("ready")).unwrap()["ready"],
        true
    );
}

#[test]
fn a_revision_is_spent_at_reserve_and_given_back_when_the_transport_refuses() {
    let plan = plan();
    let (phone, _) = store();
    let grants = "secret.keep seed";
    let revision = |phone: &Platform| {
        transact(phone, &plan, grants, &request("snapshot")).unwrap()["revision"]
            .as_u64()
            .unwrap()
    };
    let reserve = |phone: &Platform, revision: u64| {
        let mut r = request("reserve");
        r["revision"] = json!(revision);
        transact(phone, &plan, grants, &r)
    };
    let release = |phone: &Platform, revision: u64| {
        let mut r = request("release");
        r["revision"] = json!(revision);
        transact(phone, &plan, grants, &r).unwrap();
    };
    assert_eq!(revision(&phone), 1);
    assert!(
        reserve(&phone, 2).is_err(),
        "only the candidate can be spent"
    );
    reserve(&phone, 1).unwrap();
    assert_eq!(revision(&phone), 2);
    assert!(reserve(&phone, 1).is_err(), "a revision is spent once");
    // WatchConnectivity refused revision 2: no watch saw it.
    reserve(&phone, 2).unwrap();
    release(&phone, 2);
    assert_eq!(revision(&phone), 2);
    // Only the last revision spent can come back.
    reserve(&phone, 2).unwrap();
    release(&phone, 1);
    assert_eq!(revision(&phone), 3);
    // Another process's sender name does not replace the stored identity.
    let mut other = request("snapshot");
    other["sender"] = json!("another-process");
    assert_eq!(
        transact(&phone, &plan, grants, &other).unwrap()["sender"],
        "phone"
    );
}

#[test]
fn replies_tell_a_payload_this_binary_refuses_from_a_store_that_may_recover() {
    let plan = plan();
    let (watch, fail) = store();
    let reply = |result: Result<Value, Refusal>| result.unwrap_err().reply();
    let invalid = reply(transact(
        &watch,
        &plan,
        "secret.keep seed",
        &apply(1, json!("new"), json!("wrong type")),
    ));
    assert_eq!(invalid["refused"], true);
    fail.store(true, Ordering::SeqCst);
    let failed = reply(transact(
        &watch,
        &plan,
        "secret.keep seed",
        &apply(1, json!("new"), json!("true")),
    ));
    assert!(failed["refused"].is_null() && failed["oversized"].is_null());
    let waiting = reply(transact(
        &watch,
        &plan,
        "secret.keep seed",
        &request("ready"),
    ));
    assert!(waiting["refused"].is_null());
    for refusal in [invalid, failed, waiting] {
        assert!(!refusal.to_string().contains("new"), "{refusal}");
    }
}

#[test]
fn a_sealed_snapshot_over_the_transport_limit_is_refused_as_oversized() {
    let _fixture = SealFixture::new("oversized");
    let plan = plan().encode();
    let mut request = request("snapshot");
    request["app"] = json!("");
    request["grants"] = json!("secret.keep seed");
    request["recipient"] = json!("watch");
    request["publicKey"] = json!("classic-fixture");
    let input = serde_json::to_vec(&request).unwrap();
    extern "C" fn reply(bytes: *const u8, len: usize, context: usize) {
        // SAFETY: call owns its bytes, and this test owns the reply until it returns.
        unsafe {
            *(context as *mut Vec<u8>) = std::slice::from_raw_parts(bytes, len).to_vec();
        }
    }
    extern "C" fn seal(_: *const u8, _: usize, reply: Reply, context: usize) {
        let output = vec![b'x'; LIMIT + 1];
        reply(output.as_ptr(), output.len(), context);
    }
    let mut output = Vec::<u8>::new();
    // SAFETY: the buffers and callback live through this synchronous call.
    unsafe {
        call(
            plan.as_ptr(),
            plan.len(),
            input.as_ptr(),
            input.len(),
            Some(seal),
            reply,
            &mut output as *mut _ as usize,
        );
    }
    let response: Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(response["oversized"], true, "{response}");
}

#[test]
fn downgrading_last_presence_policy_to_plain_unblocks_watch_sync() {
    let plan = plan();
    let bindings = crate::store::endow_in(
        Host::new()
            .with_kv_store(Box::new(MemoryStore::new()))
            .with_secret_store(Box::new(secrets::MemoryStore::new())),
        "secret.keep seed",
    )
    .unwrap();
    let phone = Platform::of(&bindings);
    bindings
        .kv
        .set(
            crate::presence_secrets::RECORDS,
            "seed",
            b"locked biometry-any",
        )
        .unwrap();
    bindings
        .kv
        .set(crate::presence_secrets::INDEX, "seed#1", &[])
        .unwrap();
    // Stale presence record blocks watch sync for the downgraded plain secret.
    assert!(matches!(
        transact(&phone, &plan, "secret.keep seed", &request("snapshot")),
        Err(Refusal::Invalid)
    ));
    // Reconciling a stripped release build clears the stale Keychain item, index, and record.
    fn always_delete(_: &str, _: &str) -> bool {
        true
    }
    crate::store::DELETE_LOCKED_ITEM.with(|h| *h.borrow_mut() = Some(always_delete));
    let installed = crate::store::reconcile_presence::<false>(
        Some(&bindings),
        "secret.keep seed",
        "com.example.watch.downgrade",
    );
    crate::store::DELETE_LOCKED_ITEM.with(|h| *h.borrow_mut() = None);
    assert!(installed.is_none());
    assert_eq!(
        bindings
            .kv
            .get(crate::presence_secrets::RECORDS, "seed")
            .unwrap(),
        None
    );
    assert!(bindings
        .kv
        .keys(crate::presence_secrets::INDEX)
        .unwrap()
        .is_empty());
    let snap = transact(&phone, &plan, "secret.keep seed", &request("snapshot")).unwrap();
    assert_eq!(snap["revision"], 1);
    assert_eq!(
        transact(
            &phone,
            &plan,
            "secret.keep seed",
            &apply(1, json!("plain-now"), json!("true"))
        )
        .unwrap()["applied"],
        true
    );
}

#[test]
fn snapshot_skips_sealing_and_revision_when_accepted_digest_matches() {
    let _fixture = SealFixture::new("digest-skip");
    let plan = plan().encode();
    let bindings = crate::store::endow("secret.keep seed").unwrap();
    bindings.secrets.set("seed", "alpha").unwrap();

    static SEAL_CALLS: AtomicUsize = AtomicUsize::new(0);
    SEAL_CALLS.store(0, Ordering::SeqCst);

    extern "C" fn reply(bytes: *const u8, len: usize, context: usize) {
        // SAFETY: call owns its bytes, and this test owns the reply until it returns.
        unsafe {
            *(context as *mut Vec<u8>) = std::slice::from_raw_parts(bytes, len).to_vec();
        }
    }
    extern "C" fn seal(bytes: *const u8, len: usize, reply: Reply, context: usize) {
        SEAL_CALLS.fetch_add(1, Ordering::SeqCst);
        let input: Value =
            serde_json::from_slice(unsafe { std::slice::from_raw_parts(bytes, len) }).unwrap();
        let envelope = json!({
            "format": input["format"],
            "recipient": input["recipient"],
            "sender": input["snapshot"]["sender"],
            "revision": input["snapshot"]["revision"],
            "state": {},
            "names": ["seed"],
            "encapsulated": "fixture",
            "ciphertext": "sealed-fixture",
        });
        let output = serde_json::to_vec(&envelope).unwrap();
        reply(output.as_ptr(), output.len(), context);
    }
    let run = |req: &Value| -> Value {
        let input = serde_json::to_vec(req).unwrap();
        let mut output = Vec::<u8>::new();
        unsafe {
            call(
                plan.as_ptr(),
                plan.len(),
                input.as_ptr(),
                input.len(),
                Some(seal),
                reply,
                &mut output as *mut _ as usize,
            );
        }
        serde_json::from_slice(&output).unwrap()
    };

    let mut req = request("snapshot");
    req["app"] = json!("");
    req["grants"] = json!("secret.keep seed");
    req["recipient"] = json!("watch-a");
    req["publicKey"] = json!("key-a");
    req["acceptedDigest"] = json!("");
    let first = run(&req);
    let digest = first["digest"]
        .as_str()
        .expect("snapshot digest")
        .to_string();
    assert_eq!(first["revision"], 1);
    assert_eq!(SEAL_CALLS.load(Ordering::SeqCst), 1);

    // Passing the same acceptedDigest with unchanged selected values returns unchanged without sealing.
    req["acceptedDigest"] = json!(digest);
    let unchanged = run(&req);
    assert_eq!(unchanged["unchanged"], true);
    assert_eq!(
        SEAL_CALLS.load(Ordering::SeqCst),
        1,
        "unchanged snapshot must not seal"
    );

    // Changing the recipient key invalidates the digest even with unchanged values.
    req["publicKey"] = json!("key-b");
    let rotated = run(&req);
    assert_ne!(rotated["unchanged"], true);
    let rotated_digest = rotated["digest"]
        .as_str()
        .expect("rotated digest")
        .to_string();
    assert_ne!(rotated_digest, digest);
    assert_eq!(SEAL_CALLS.load(Ordering::SeqCst), 2);

    // Changing a selected value invalidates the digest.
    req["acceptedDigest"] = json!(rotated_digest);
    bindings.secrets.set("seed", "beta").unwrap();
    let changed = run(&req);
    assert_ne!(changed["unchanged"], true);
    assert_ne!(changed["digest"].as_str(), Some(rotated_digest.as_str()));
    assert_eq!(SEAL_CALLS.load(Ordering::SeqCst), 3);
}
