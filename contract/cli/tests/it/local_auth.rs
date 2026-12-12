//! `@exact/local-auth`'s `authenticate` under its declared substitute (LLP
//! 1133.010 §7, D12): Face ID's permission first while it is `prompt`, then
//! the person's check as a `presence` ticket; a denial that the passcode
//! still answers; a device with nothing to check; and presence never
//! delegated: a tool's call fails `person-required` before anything is
//! asked, in every state. The interface is the package's own `exact.json`.

use crate::source::{boxed, Read, Source};
use exact_runner::{CallOrigin, Dispatch, HoldAnswer, Outcome, Reply, Runner, Work};
use std::path::PathBuf;

const APP: &str = r#"use authenticate, localAuthStatus, LocalAuthentication, LocalAuthStatus from "@exact/local-auth"

component App
  resource status = localAuthStatus() as shape LocalAuthStatus
  mutation checked as shape LocalAuthentication
  action check
    send checked = authenticate(reason="reason.unlock")
  action checkBiometric
    send checked = authenticate(reason="reason.unlock", biometricOnly=true)
  view
    column
      text status.state
"#;

struct App(PathBuf);
impl App {
    fn with_fixture(name: &str, package: &str, interface: &str, app: &str) -> Self {
        let path = Self::scratch(name);
        let dir = path.join("node_modules").join(package);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = serde_json::json!({
            "name": package,
            "version": "1.0.0",
            "exports": { ".": "./exact.json" },
        });
        std::fs::write(dir.join("package.json"), manifest.to_string()).unwrap();
        std::fs::write(dir.join("exact.json"), interface).unwrap();
        std::fs::write(path.join("app.contract"), app).unwrap();
        Self(path.canonicalize().unwrap())
    }

    fn scratch(name: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "exact-local-auth-{name}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        path
    }

    fn new(name: &str) -> Self {
        let path = Self::scratch(name);
        let package = path.join("node_modules/@exact/local-auth");
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/local-auth");
        std::fs::create_dir_all(&package).unwrap();
        for file in ["package.json", "exact.json"] {
            std::fs::copy(source.join(file), package.join(file)).unwrap();
        }
        for platform in ["apple", "android", "web"] {
            std::fs::create_dir_all(package.join(platform)).unwrap();
            std::fs::copy(
                source.join(platform).join("exact.json"),
                package.join(platform).join("exact.json"),
            )
            .unwrap();
        }
        std::fs::write(path.join("app.contract"), APP).unwrap();
        Self(path.canonicalize().unwrap())
    }
}
impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Data {
    ready: bool,
}
impl exact_runner::DataSource for Data {
    fn ready(&self) -> bool {
        self.ready
    }
    fn query(
        &mut self,
        source: &str,
        _: &[exact_runner::Value],
    ) -> Result<exact_runner::Value, exact_runner::DataError> {
        Err(exact_runner::DataError::UnknownSource(source.into()))
    }
    fn grants(&self) -> &str {
        "device.local-auth purpose.lock\n"
    }
}

fn boot(name: &str) -> (App, Runner<Source>) {
    let app = App::new(name);
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let r = Runner::boot(
        plan,
        boxed(Data { ready: true }),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    (app, r)
}

/// The host's part: each request dispatched (a held one parked), released
/// work run, each outcome fulfilled, until nothing is left to do.
fn pump(r: &mut Runner<Source>, parked: &mut Vec<(u64, u64)>) {
    for _ in 0..8 {
        let outs = r.take_requests();
        let released = r.release_work();
        if outs.is_empty() && released.is_empty() && r.apply_announced().0.is_empty() {
            return;
        }
        for out in outs {
            let dispatch = match out.request.continuation {
                Some(token) => {
                    parked.push((token, out.ticket));
                    r.dispatch_work(token)
                }
                None => r.native_work(&out.request),
            };
            run(r, out.ticket, dispatch);
        }
        for (token, dispatch) in released {
            let ticket = parked.iter().find(|(t, _)| *t == token).expect("parked").1;
            run(r, ticket, dispatch);
        }
    }
}

fn run(r: &mut Runner<Source>, ticket: u64, dispatch: Dispatch) {
    let outcome: Outcome = match dispatch {
        Dispatch::Run(Work::Now(work)) => work(),
        Dispatch::Run(Work::Later(work)) => {
            let (tx, rx) = std::sync::mpsc::channel();
            work(Reply::new(move |o| tx.send(o).unwrap()));
            rx.recv().unwrap()
        }
        _ => return,
    };
    let _ = r.fulfill(ticket, outcome);
}

fn prefer(r: &mut Runner<Source>, request: &str) {
    let (_, reply) = r.extension_agent(request).expect("a prefer");
    reply.unwrap();
}

/// The one hold of `capability`, its ticket.
fn held(r: &Runner<Source>, capability: &str) -> u64 {
    let holds: Vec<_> = r
        .device_holds()
        .iter()
        .filter(|h| h.capability == capability)
        .collect();
    assert_eq!(holds.len(), 1, "{:?}", r.device_holds());
    holds[0].ticket
}

fn tap(r: &mut Runner<Source>, parked: &mut Vec<(u64, u64)>, capability: &str, choice: &str) {
    let ticket = held(r, capability);
    r.answer_hold(ticket, &HoldAnswer::Choice(choice.into()))
        .unwrap();
    pump(r, parked);
}

#[test]
fn a_check_asks_face_id_s_permission_then_the_person() {
    let (_app, mut r) = boot("asks");
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    r.act("check", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    tap(&mut r, &mut parked, "permission", "allow");
    tap(&mut r, &mut parked, "presence", "allow");
    let checked = format!("{:?}", r.slot("checked"));
    assert!(checked.contains("Some"), "{checked}");
    // Granted, a check is the person's alone; each failure is its code.
    for (choice, code) in [
        ("fail", "AUTHENTICATION_FAILED"),
        ("lockout", "LOCKOUT"),
        ("cancel", "USER_CANCEL"),
    ] {
        r.act("check", Vec::new()).unwrap();
        pump(&mut r, &mut parked);
        tap(&mut r, &mut parked, "presence", choice);
        let logs = exact_runner::agent::handle(&r, r#"{"op":"logs"}"#);
        assert!(
            logs.contains(&format!("local-auth.authenticate: {code}")),
            "{choice}: {logs}"
        );
    }
}

#[test]
fn a_denial_leaves_the_passcode_and_fails_a_biometric_check_alone() {
    let (_app, mut r) = boot("denied");
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    r.act("check", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    tap(&mut r, &mut parked, "permission", "deny");
    // Face ID refused, the passcode still answers.
    held(&r, "presence");
    tap(&mut r, &mut parked, "presence", "allow");
    assert!(format!("{:?}", r.slot("checked")).contains("Some"));
    r.act("checkBiometric", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert!(r.device_holds().is_empty(), "{:?}", r.device_holds());
    let logs = exact_runner::agent::handle(&r, r#"{"op":"logs"}"#);
    assert!(
        logs.contains("local-auth.authenticate: PERMISSION_DENIED"),
        "{logs}"
    );
    // A device with nothing to check: no ticket.
    prefer(
        &mut r,
        r#"{"op":"prefer","extension":{"local-auth.localAuthStatus":{"available":false,"biometry":"none","deviceCredential":false,"presenceSecrets":false}}}"#,
    );
    r.act("check", Vec::new()).unwrap();
    pump(&mut r, &mut parked);
    assert!(r.device_holds().is_empty());
    let logs = exact_runner::agent::handle(&r, r#"{"op":"logs"}"#);
    assert!(
        logs.contains("local-auth.authenticate: NOT_AVAILABLE"),
        "{logs}"
    );
}

#[test]
fn presence_is_never_delegated_to_a_tool() {
    for state in ["prompt", "granted", "denied"] {
        let (_app, mut r) = boot(&format!("tool-{state}"));
        let mut parked = Vec::new();
        pump(&mut r, &mut parked);
        prefer(
            &mut r,
            &format!(r#"{{"op":"prefer","permission":{{"local-auth":"{state}"}}}}"#),
        );
        r.act_from(CallOrigin::Tool, "check", Vec::new()).unwrap();
        pump(&mut r, &mut parked);
        assert!(
            r.device_holds().is_empty(),
            "{state}: {:?}",
            r.device_holds()
        );
        let logs = exact_runner::agent::handle(&r, r#"{"op":"logs"}"#);
        assert!(
            logs.contains("local-auth.authenticate: refused, person-required (tool origin)"),
            "{state}: {logs}"
        );
        assert!(
            logs.contains("PERMISSION_DENIED: person-required"),
            "{state}: {logs}"
        );
    }
}

#[test]
fn unanswered_local_auth_status_reads_unknown_and_none() {
    let app = App::new("pending-zero");
    std::fs::write(
        app.0.join("app.contract"),
        r#"use localAuthStatus, LocalAuthStatus from "@exact/local-auth"

component App
  resource bare = localAuthStatus() as shape LocalAuthStatus
  resource empty = localAuthStatus() as shape LocalAuthStatus else empty()
  view
    column
      text `${bare.state}:${bare.biometry}` testId="bare"
      text `${empty.state}:${empty.biometry}` testId="empty"
"#,
    )
    .unwrap();
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let mut r = Runner::boot(
        plan,
        boxed(Data { ready: false }),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let tree = exact_runner::agent::handle(&r, r#"{"op":"tree"}"#);
    assert_eq!(
        tree.matches("unknown:none").count(),
        2,
        "both bare and else empty() pending zeros should be unknown:none, got: {tree}"
    );
    assert!(
        !tree.contains("granted") && !tree.contains("faceID"),
        "pending zero must not claim granted or faceID: {tree}"
    );
    // Once ready, the substitute still answers what it answers today.
    r.source::<Data>().ready = true;
    r.data_ready().unwrap();
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);
    let settled = exact_runner::agent::handle(&r, r#"{"op":"tree"}"#);
    assert_eq!(
        settled.matches("prompt:faceID").count(),
        2,
        "substitute answer changed: {settled}"
    );
}

#[test]
fn a_source_checks_enum_fields_in_an_implementation_shape() {
    let app = App::new("implementation-enum");
    let package = app.0.join("node_modules/@exact/local-auth");
    for (file, shape, field, ty) in [
        (
            "exact.json",
            "LocalAuthStatus",
            "apple",
            "AppleLocalAuthStatus",
        ),
        (
            "apple/exact.json",
            "AppleLocalAuthStatus",
            "state",
            "enum<granted|unknown>",
        ),
    ] {
        let path = package.join(file);
        let mut declaration: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        declaration["shapes"][shape][field] = ty.into();
        std::fs::write(path, declaration.to_string()).unwrap();
    }
    let Err(errors) = contract::compile_path_all(&app.0.join("app.contract"), false) else {
        panic!("the interface source reaches the implementation's enum field");
    };
    assert!(
        errors.iter().any(|e| {
            e.id == "contract-use-declaration"
                && e.message.contains("@exact/local-auth")
                && e.message.contains("AppleLocalAuthStatus.state")
                && e.message.contains("Move `unknown` first")
        }),
        "{errors:?}"
    );
}

#[test]
fn direct_enum_answer_admits_reordered_shape_and_uses_package_order_for_pending_zero() {
    let app = App::new("direct-enum-order");
    let pkg = app.0.join("node_modules/@fixture/gate");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.json"),
        r#"{"name":"@fixture/gate","version":"1.0.0","exports":{".":"./exact.json"}}"#,
    )
    .unwrap();
    std::fs::write(
        pkg.join("exact.json"),
        r#"{"kind":"interface","name":"@fixture/gate","version":"1.0.0","names":[{"source":"status","answers":"enum<unknown|granted>","live":true,"substitute":{"default":"granted"}},{"source":"maybe","answers":"option<enum<unknown|granted>>","live":true,"substitute":{"default":null}}]}"#,
    )
    .unwrap();
    let entry = app.0.join("app.contract");
    std::fs::write(
        &entry,
        r#"use status, maybe from "@fixture/gate"

component App
  resource result = status() as shape enum<"granted", "unknown">
  resource optional = maybe() as shape option<enum<"granted", "unknown">>
  view
    column
      text result testId="result"
      match optional
        case some(v)
          text v
        case none
          text "none"
"#,
    )
    .unwrap();
    let (plan, _) = contract::compile_path_all(&entry, false).unwrap_or_else(|e| panic!("{e:?}"));
    let r = Runner::boot(
        plan,
        boxed(Data { ready: false }),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let tree = exact_runner::agent::handle(&r, r#"{"op":"tree"}"#);
    assert!(
        tree.contains("\"unknown\""),
        "pending zero must use package's declared order: {tree}"
    );
    assert!(
        !tree.contains("\"granted\""),
        "pending zero must not use caller's reordered first member: {tree}"
    );

    // A different member set is still refused with contract-module-answers.
    std::fs::write(
        &entry,
        r#"use status from "@fixture/gate"

component App
  resource result = status() as shape enum<"granted", "denied">
  view
    text result
"#,
    )
    .unwrap();
    let Err(errors) = contract::compile_path_all(&entry, false) else {
        panic!("expected contract-module-answers refusal");
    };
    assert!(
        errors.iter().any(|e| e.id == "contract-module-answers"),
        "{errors:?}"
    );
}

#[test]
fn android_boot_roster_reads_real_local_auth_status_and_declines_baked_value() {
    use serde_json::{json, Value as Json};
    use std::sync::{Arc, Mutex};

    let app = App::new("boot-roster-read");
    std::fs::write(
        app.0.join("app.contract"),
        r#"use localAuthStatus, LocalAuthStatus from "@exact/local-auth"

component App
  resource status = localAuthStatus() as shape LocalAuthStatus
  view
    column
      text status.state testId="state"
      match status.android
        case some(_)
          text "android:some" testId="android"
        case none
          text "android:none" testId="android"
"#,
    )
    .unwrap();
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let baked = contract::bake(plan, boxed(Data { ready: true })).unwrap();
    assert_eq!(
        baked.resources[0].initial.len, 0,
        "bake must not compile a module source's substitute as row.initial"
    );

    let launch = exact_runner::time::Launch {
        module_target: Some("android"),
        bound_extensions: vec!["local-auth".into()],
        ..exact_runner::time::Launch::NONE
    };
    let mut r = exact_runner::time::launching_with(launch, || {
        Runner::boot(
            baked,
            boxed(Data { ready: true }),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap()
    });

    // First frame shows pending placeholder, never the compiled substitute value.
    let state: Json =
        serde_json::from_str(&exact_runner::agent::handle(&r, r#"{"op":"state"}"#)).unwrap();
    assert_eq!(state["resources"]["status"]["state"], "unknown", "{state}");
    assert_eq!(state["resources"]["status"]["biometry"], "none", "{state}");
    assert_eq!(
        state["resources"]["status"]["android"],
        Json::Null,
        "{state}"
    );
    assert!(
        r.has_pending(),
        "status must be pending until Android answers"
    );

    let calls: Arc<Mutex<Vec<Json>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    r.native_slot()
        .host_packages(Some(Arc::new(move |body, reply| {
            let req: Json = serde_json::from_slice(&body).unwrap();
            seen.lock().unwrap().push(req);
            reply.send(exact_runner::Outcome::Response(exact_runner::Response {
                status: 200,
                headers: Vec::new(),
                body: json!({
                    "available": true,
                    "biometry": "other",
                    "deviceCredential": true,
                    "state": "granted",
                    "presenceSecrets": true,
                    "android": {
                        "canAuthenticate": {
                            "biometricStrong": 0,
                            "biometricWeak": 0,
                            "deviceCredential": 0
                        },
                        "label": "Fingerprint"
                    }
                })
                .to_string()
                .into_bytes(),
            }));
        })));

    let mut parked = Vec::new();
    pump(&mut r, &mut parked);

    // Post-boot bind with the same roster runs its other effects without a second read.
    r.bind_extensions(&["local-auth"], &[]);
    pump(&mut r, &mut parked);

    let recorded = calls.lock().unwrap();
    let reads: Vec<&Json> = recorded
        .iter()
        .filter(|c| c.get("source").and_then(Json::as_str) == Some("localAuthStatus"))
        .collect();
    assert_eq!(
        reads.len(),
        1,
        "expected one read between boot and bind: {recorded:?}"
    );

    let after: Json =
        serde_json::from_str(&exact_runner::agent::handle(&r, r#"{"op":"state"}"#)).unwrap();
    assert_eq!(after["resources"]["status"]["state"], "granted", "{after}");
    assert!(
        after["resources"]["status"]["android"].is_object(),
        "first settled status must carry android field: {after}"
    );
    let tree = exact_runner::agent::handle(&r, r#"{"op":"tree"}"#);
    assert!(tree.contains("android:some"), "{tree}");
}

#[test]
fn android_boot_roster_resolves_first_turn_authenticate_send_once() {
    use serde_json::{json, Value as Json};
    use std::sync::{Arc, Mutex};

    let app = App::new("boot-roster-send");
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let baked = contract::bake(plan, boxed(Data { ready: true })).unwrap();

    let launch = exact_runner::time::Launch {
        module_target: Some("android"),
        bound_extensions: vec!["local-auth".into()],
        ..exact_runner::time::Launch::NONE
    };
    let mut r = exact_runner::time::launching_with(launch, || {
        Runner::boot(
            baked,
            boxed(Data { ready: true }),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap()
    });

    let calls: Arc<Mutex<Vec<Json>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    r.native_slot()
        .host_packages(Some(Arc::new(move |body, reply| {
            let req: Json = serde_json::from_slice(&body).unwrap();
            let response = if req.get("send").and_then(Json::as_str) == Some("authenticate") {
                json!({
                    "timestamp": 1234,
                    "android": { "authenticationType": "biometric" }
                })
            } else {
                json!({
                    "available": true,
                    "biometry": "other",
                    "deviceCredential": true,
                    "state": "granted",
                    "presenceSecrets": true,
                    "android": {
                        "canAuthenticate": {
                            "biometricStrong": 0,
                            "biometricWeak": 0,
                            "deviceCredential": 0
                        },
                        "label": "Fingerprint"
                    }
                })
            };
            seen.lock().unwrap().push(req);
            reply.send(exact_runner::Outcome::Response(exact_runner::Response {
                status: 200,
                headers: Vec::new(),
                body: response.to_string().into_bytes(),
            }));
        })));

    // Send authenticate in the first turn, before post-boot bind_extensions.
    r.act("check", Vec::new()).unwrap();
    assert!(
        r.device_holds().is_empty(),
        "send must route to the bound implementation, never park a substitute hold: {:?}",
        r.device_holds()
    );
    let mut parked = Vec::new();
    pump(&mut r, &mut parked);

    // Post-boot bind must not replay the send or issue a second status read.
    r.bind_extensions(&["local-auth"], &[]);
    pump(&mut r, &mut parked);

    let recorded = calls.lock().unwrap();
    let sends: Vec<&Json> = recorded
        .iter()
        .filter(|c| c.get("send").and_then(Json::as_str) == Some("authenticate"))
        .collect();
    assert_eq!(sends.len(), 1, "expected authenticate once: {recorded:?}");
    assert!(!r.has_pending(), "authenticate send must settle");
    let state: Json =
        serde_json::from_str(&exact_runner::agent::handle(&r, r#"{"op":"state"}"#)).unwrap();
    assert_eq!(state["slots"]["checked"]["timestamp"], 1234, "{state}");
    assert_eq!(
        state["slots"]["checked"]["android"]["authenticationType"], "biometric",
        "{state}"
    );
}

#[test]
fn bake_omits_initial_for_module_sources_and_all_dependents_preserving_unrelated_bytes() {
    use exact_runner::{DataError, DataSource, Value};

    struct BakeData;
    impl DataSource for BakeData {
        fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
            match source {
                "fetchIds" => Ok(Value::list(vec![Value::str("a"), Value::str("b")])),
                "fetchUnrelated" => Ok(Value::str("unrelated-value")),
                "fetchSlot" | "fetchLabel" | "fetchViaDerive" | "fetchGated" | "fetchOne"
                | "fetchChild" | "fetchGuarded" | "saveReply" => {
                    let arg = args.first().and_then(Value::as_str).unwrap_or("none");
                    Ok(Value::str(&format!("{source}:{arg}")))
                }
                other => Err(DataError::UnknownSource(other.into())),
            }
        }
        fn grants(&self) -> &str {
            "device.local-auth purpose.lock\n"
        }
    }

    let app = App::new("bake-module-taint");
    std::fs::write(
        app.0.join("app.contract"),
        r#"use localAuthStatus, LocalAuthStatus from "@exact/local-auth"

component App
  state gatedSlot = "init"
  state keyedSlot = "init"
  state taintedLocalSlot = "init"
  state cleanLocalSlot = "init"
  state ternarySlot = "init"
  state ternaryCleanCondSlot = "init"
  state choice = false
  state concatMapSlot = ["init"]
  state joinMapSlot = "init"
  state nestedMapSlot = "init"
  state heldParam = "init"
  state heldCleanParam = "init"
  state fromThenSlot = "init"
  state fromArgThenSlot = "init"
  state plainThenSlot = "init"
  state armLabel = "closed"

  resource status = localAuthStatus() as shape LocalAuthStatus
  derive label = status.state

  mutation gatedReply as shape string then onGatedReply
  mutation argReply as shape string then onArgReply
  mutation plainReply as shape string then onPlainReply

  resource viaArg = fetchLabel(status.state) as shape string
  resource viaDerive = fetchViaDerive(label) as shape string
  resource gated = fetchGated() when status.available as shape string
  resource ids = fetchIds(status.state) as shape string[]
  resource perItem = fetchOne(it) for it in ids key=it as shape string
  resource fromEach = fetchSlot(perItem.join(",")) as shape string
  resource fromTaskGate = fetchSlot(gatedSlot) as shape string
  resource fromTaskKey = fetchSlot(keyedSlot) as shape string
  resource fromTaintedLocal = fetchSlot(taintedLocalSlot) as shape string
  resource fromTernary = fetchSlot(ternarySlot) as shape string
  resource fromTernaryCleanCond = fetchSlot(ternaryCleanCondSlot) as shape string
  resource fromConcatMap = fetchSlot(concatMapSlot.join(",")) as shape string
  resource fromJoinMap = fetchSlot(joinMapSlot) as shape string
  resource fromNestedMap = fetchSlot(nestedMapSlot) as shape string
  resource fromHandlerParam = fetchSlot(heldParam) as shape string
  resource fromCleanHandlerParam = fetchSlot(heldCleanParam) as shape string
  resource fromMutationThen = fetchSlot(fromThenSlot) as shape string
  resource fromMutationPending = fetchSlot(pending(gatedReply) ? "p" : "n") as shape string
  resource fromArgMutationThen = fetchSlot(fromArgThenSlot) as shape string
  resource fromArgMutationPending = fetchSlot(pending(argReply) ? "p" : "n") as shape string
  resource fromPlainThen = fetchSlot(plainThenSlot) as shape string
  resource fromCleanLocal = fetchSlot(cleanLocalSlot) as shape string
  resource fromArmHandler = fetchSlot(armLabel) as shape string
  resource unrelated = fetchUnrelated() as shape string

  action markGate
    gatedSlot = "armed"
  action markKey
    keyedSlot = "rekeyed"
  action sendGated
    send gatedReply = saveReply("const")
  action onGatedReply
    fromThenSlot = "done"
  action sendArg
    send argReply = saveReply(status.state)
  action onArgReply(r: string)
    fromArgThenSlot = r
  action sendPlain
    send plainReply = saveReply("plain")
  action onPlainReply
    plainThenSlot = "ok"
  action openArm
    armLabel = "open"
  action remember(s: string)
    heldParam = s
  action rememberClean(s: string)
    heldCleanParam = s
  action touch
    let dirty = status.state
    let clean = "steady"
    taintedLocalSlot = dirty
    cleanLocalSlot = clean
    ternarySlot = status.available ? "yes" : "no"
    ternaryCleanCondSlot = choice ? status.state : "clean"
    concatMapSlot = ["prefix"].concat(choice ? ["clean"] : ["it"].map(x => status.state.toString()))
    joinMapSlot = "p:" + (choice ? ["a"] : ["it"].map(x => status.state)).join(",")
    nestedMapSlot = ["x"].map(x => choice ? "clean" : ["y"].map(y => status.state).join(",")).join(",")

  task gateTask when status.available
    after(1000, markGate)
  task keyTask key=status.state
    after(1000, markKey)
  task sendTask when status.available
    after(1000, sendGated)

  view
    column
      text status.state
      text viaArg
      text viaDerive
      text gated
      text fromEach
      text fromTaskGate
      text fromTaskKey
      text fromTaintedLocal
      text fromTernary
      text fromTernaryCleanCond
      text fromConcatMap
      text fromJoinMap
      text fromNestedMap
      text fromHandlerParam
      text fromCleanHandlerParam
      text fromMutationThen
      text fromMutationPending
      text fromArgMutationThen
      text fromArgMutationPending
      text fromPlainThen
      text fromCleanLocal
      text fromArmHandler
      text unrelated
      button "touch" press=touch
      button "remember" press=remember(status.state)
      button "remember-clean" press=rememberClean("steady")
      button "send-arg" press=sendArg
      button "send-plain" press=sendPlain
      for it in perItem key=it
        text it
      Child(tag=status.state)
      if status.available
        Guarded()
        button "open" press=openArm

component Child
  props
    tag: string
  resource childData = fetchChild(tag) as shape string
  view
    text childData

component Guarded
  resource guardedData = fetchGuarded() as shape string
  view
    text guardedData
"#,
    )
    .unwrap();
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let baked = contract::bake(plan, boxed(BakeData)).unwrap();

    let by_source = |source: &str| {
        let rows: Vec<_> = baked
            .resources
            .iter()
            .filter(|r| baked.str(r.source) == source)
            .collect();
        assert!(!rows.is_empty(), "missing resource for source `{source}`");
        rows
    };
    let by_name = |name: &str| {
        baked
            .resources
            .iter()
            .find(|r| baked.str(r.name) == name)
            .unwrap_or_else(|| panic!("missing resource `{name}`"))
    };

    for name in [
        "status",
        "viaArg",
        "viaDerive",
        "gated",
        "ids",
        "perItem",
        "fromEach",
        "fromTaskGate",
        "fromTaskKey",
        "fromTaintedLocal",
        "fromTernary",
        "fromTernaryCleanCond",
        "fromConcatMap",
        "fromJoinMap",
        "fromNestedMap",
        "fromHandlerParam",
        "fromMutationThen",
        "fromMutationPending",
        "fromArgMutationThen",
        "fromArgMutationPending",
        "fromArmHandler",
    ] {
        assert_eq!(
            by_name(name).initial.len,
            0,
            "module-tainted resource `{name}` must not keep compiled row.initial"
        );
    }
    for source in ["fetchChild", "fetchGuarded"] {
        for row in by_source(source) {
            assert_eq!(
                row.initial.len,
                0,
                "owned module-tainted resource `{}` ({source}) must not keep compiled row.initial",
                baked.str(row.name)
            );
        }
    }

    // Per-local, per-handler-param, and clean-mutation taint do not smear across clean state.
    for clean in ["fromCleanLocal", "fromCleanHandlerParam", "fromPlainThen"] {
        assert!(
            by_name(clean).initial.len > 0,
            "untainted resource `{clean}` must keep its baked value"
        );
    }

    // Unrelated resources keep compiled bytes identical to a module-free control bake.
    let control_plan = contract::compile(
        r#"component App
  resource unrelated = fetchUnrelated() as shape string
  view
    text unrelated
"#,
    )
    .unwrap();
    let control = contract::bake(control_plan, boxed(BakeData)).unwrap();
    let baked_bytes = baked.bytes(by_name("unrelated").initial);
    let control_bytes = control.bytes(control.resources[0].initial);
    assert!(
        !baked_bytes.is_empty(),
        "unrelated resource must compile row.initial"
    );
    assert_eq!(
        baked_bytes, control_bytes,
        "unrelated resource compiled initial bytes must match byte-for-byte"
    );
}

#[test]
fn rebake_clears_prebaked_substitute_initial_on_tainted_module_row() {
    use exact_kernel::NodeType;
    use exact_plan::{builder::PlanBuilder, TypeKind, Value};
    use exact_runner::{DataError, DataSource};
    use serde_json::json;

    struct RebakeData;
    impl DataSource for RebakeData {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            match source {
                "plain" => Ok(Value::str("fresh")),
                other => Err(DataError::UnknownSource(other.into())),
            }
        }
        fn grants(&self) -> &str {
            "device.local-auth purpose.lock\n"
        }
    }

    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let boolean = b.primitive(TypeKind::Bool);
    let string = b.primitive(TypeKind::String);
    let status_ty = b.record(
        "LocalAuthStatus",
        &[("available", boolean), ("state", string)],
    );
    let status_src = b.source("localAuthStatus", &[], status_ty);
    b.module(
        status_src,
        ("local-auth", "@exact/local-auth"),
        "localAuthStatus",
        false,
        true,
        "never",
        "",
        &json!({ "default": { "available": true, "state": "prompt" } }).to_string(),
    );
    let stale = Value::record(vec![Value::Bool(true), Value::str("prompt")]);
    let status_res = b.resource("status", "localAuthStatus", &[], status_ty, Some(&stale));
    let plain_res = b.resource("plain", "plain", &[], string, Some(&Value::str("stale")));
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let prebaked = b.finish().unwrap();
    assert!(
        prebaked.resources[status_res.0 as usize].initial.len > 0
            && prebaked.resources[status_res.0 as usize].initial_args.len > 0,
        "fixture must start with pre-baked substitute bytes"
    );

    let rebaked = contract::bake(prebaked, boxed(RebakeData)).unwrap();
    let status_row = &rebaked.resources[status_res.0 as usize];
    assert_eq!(
        status_row.initial.len, 0,
        "rebaking a plan with a pre-baked substitute must clear initial"
    );
    assert_eq!(
        status_row.initial_args.len, 0,
        "rebaking a plan with a pre-baked substitute must clear initial_args"
    );
    let plain_row = &rebaked.resources[plain_res.0 as usize];
    assert_eq!(
        Value::from_bytes(rebaked.bytes(plain_row.initial)).unwrap(),
        Value::str("fresh"),
        "untainted resource must rebake fresh data"
    );
}

#[test]
fn unused_package_source_named_exact_time_does_not_panic_at_bake() {
    use exact_runner::{DataError, DataSource, Value};

    struct ClockPkgData;
    impl DataSource for ClockPkgData {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            match source {
                "plain" => Ok(Value::str("ok")),
                other => Err(DataError::UnknownSource(other.into())),
            }
        }
    }

    let app = App::new("unused-exact-time-pkg");
    let pkg = app.0.join("node_modules/@test/clock");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.json"),
        r#"{"name":"@test/clock","version":"1.0.0","exports":{".":"./exact.json"}}"#,
    )
    .unwrap();
    std::fs::write(
        pkg.join("exact.json"),
        r#"{
  "kind": "interface",
  "name": "@test/clock",
  "version": "1.0.0",
  "names": [
    { "source": "exactTime", "answers": "string", "substitute": { "default": "unused" } },
    { "source": "deviceBanner", "answers": "string", "substitute": { "default": "sub" } }
  ]
}"#,
    )
    .unwrap();
    std::fs::write(
        app.0.join("app.contract"),
        r#"use deviceBanner from "@test/clock"

component App
  resource banner = deviceBanner() as shape string
  resource plain = plain() as shape string
  view
    column
      text banner
      text plain
"#,
    )
    .unwrap();
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let baked = contract::bake(plan, boxed(ClockPkgData)).unwrap();
    let banner = baked
        .resources
        .iter()
        .find(|r| baked.str(r.name) == "banner")
        .unwrap();
    let plain = baked
        .resources
        .iter()
        .find(|r| baked.str(r.name) == "plain")
        .unwrap();
    assert_eq!(banner.initial.len, 0);
    assert!(plain.initial.len > 0);
}

#[test]
fn a_person_origin_statement_is_refused_to_a_tool_on_every_target() {
    let package = r#"{
      "kind": "interface",
      "name": "@fixture/presence",
      "version": "1.0.0",
      "names": [
        {
          "send": "seal",
          "origin": "person",
          "answers": null,
          "substitute": {
            "unsupported": ["linux"],
            "set": { "state": "sealed", "value": true }
          }
        }
      ]
    }"#;
    let contract = r#"use seal from "@fixture/presence"

component App
  action go
    seal()
  view
    text "ok"
"#;
    let app = App::with_fixture("person-statement", "@fixture/presence", package, contract);
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));

    for (target, supported) in [("ios", true), ("linux", false)] {
        let mut r = Runner::boot(
            plan.clone(),
            boxed(Data { ready: true }),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = asked.clone();
        r.native_slot()
            .host(Some(std::sync::Arc::new(move |_, reply| {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                reply.send(Outcome::Response(exact_runner::Response {
                    status: 200,
                    headers: Vec::new(),
                    body: b"null".to_vec(),
                }));
            })));
        r.set_module_target(target);

        r.act_from(CallOrigin::Tool, "go", Vec::new()).unwrap();
        r.bind_extensions(&["presence"], &[]);
        r.act_from(CallOrigin::Tool, "go", Vec::new()).unwrap();

        assert_eq!(
            asked.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "{target}"
        );
        assert_eq!(
            r.declared_state(),
            vec![("sealed".into(), serde_json::Value::Null)],
            "{target}"
        );
        let logs = exact_runner::agent::handle(&r, r#"{"op":"logs"}"#);
        let refused = "presence.seal: refused, person-required (tool origin)";
        assert_eq!(logs.matches(refused).count(), 2, "{target}: {logs}");
        assert!(!logs.contains("not supported on"), "{target}: {logs}");

        let request = exact_runner::Request::native(
            br#"{"extension":"presence","send":"seal","args":{}}"#.to_vec(),
        );
        let Dispatch::Run(Work::Now(work)) = r.native_work(&request) else {
            panic!("{target}: refused data call settles immediately");
        };
        let Outcome::Response(resp) = work() else {
            panic!("{target}: expected response");
        };
        let body: serde_json::Value = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(
            body,
            serde_json::json!({ "error": "PERMISSION_DENIED", "message": "person-required" }),
            "{target}: {body}"
        );
        assert_eq!(
            asked.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "{target}"
        );
        let logs = exact_runner::agent::handle(&r, r#"{"op":"logs"}"#);
        assert!(!logs.contains("not supported on"), "{target}: {logs}");

        r.act("go", Vec::new()).unwrap();
        if supported {
            assert_eq!(
                asked.load(std::sync::atomic::Ordering::SeqCst),
                1,
                "{target}"
            );
        } else {
            let logs = exact_runner::agent::handle(&r, r#"{"op":"logs"}"#);
            assert!(
                logs.contains("seal: not supported on linux, where each call does nothing"),
                "{logs}"
            );
        }
    }
}
