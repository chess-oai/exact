use super::*;
use exact_runner::exact_canvas::{Context2d, Frame};
use std::{cell::Cell, rc::Rc};

#[path = "../tests/fixtures/targets.rs"]
mod fixture;

pub(super) fn paint_request() -> DrawRequest<'static> {
    DrawRequest {
        canvas: 7,
        generation: 0,
        seq: 1,
        surface: "dot",
        args: &[],
        names: &[],
        args_json: "[]",
        frame: Frame::default(),
        current_color: None,
        rtl: false,
        p3: false,
    }
}

pub(super) fn draw_now(
    data: &mut impl DataSource,
    request: &DrawRequest<'_>,
    ctx: &Context2d,
) -> DrawReply {
    let Drawn::Now(reply) = data.draw(request, ctx) else {
        panic!("the draw should complete synchronously");
    };
    reply
}

fn compare_draws(module: &mut Swappable<fixture::Targets>) {
    let mut embedded = Swappable::off(fixture::Targets::default());
    let module_ctx = Context2d::new();
    let compare = |module: &mut Swappable<_>,
                   embedded: &mut Swappable<_>,
                   request: &DrawRequest<'_>,
                   ctx: &Context2d| {
        let reply = draw_now(module, request, &module_ctx);
        assert_eq!(reply, draw_now(embedded, request, ctx));
        assert!(reply.wants_frame && reply.error.is_none());
        assert!(!reply.lists.is_empty());
        reply.lists
    };
    let embedded_ctx = Context2d::new();
    let mut request = paint_request();
    let first = compare(module, &mut embedded, &request, &embedded_ctx);
    request.seq += 1;
    let second = compare(module, &mut embedded, &request, &embedded_ctx);
    assert_ne!(second, first);
    let mut other = DrawRequest {
        canvas: 8,
        ..paint_request()
    };
    let other_ctx = Context2d::new();
    compare(module, &mut embedded, &other, &other_ctx);
    let retired = [(request.canvas, request.generation)];
    module.canvases_retired(&retired);
    embedded.canvases_retired(&retired);
    other.seq += 1;
    compare(module, &mut embedded, &other, &other_ctx);
}

fn drive(data: &mut impl DataSource) {
    let mut store = Store::default();
    let args = [Value::str("http://127.0.0.1/fixture")];
    assert_eq!(
        data.query("read", &args).unwrap(),
        Value::str("bake placeholder")
    );
    let targets = [
        Target::Resource(0),
        Target::Resource(u32::MAX as usize),
        Target::Mutation(0),
        Target::Mutation(17),
        Target::Sent(0, 1),
        Target::Sent(0, u64::MAX),
    ];
    for target in targets {
        assert!(matches!(
            data.answer_for(target, &mut store, "read", &args).unwrap(),
            Answer::Later(_)
        ));
    }
    for (i, target) in targets.into_iter().enumerate().rev() {
        for step in 0..2 {
            let outcome = Outcome::Response(exact_runner::Response {
                status: 200,
                headers: vec![],
                body: b"reply".to_vec(),
            });
            let answer = if step == 0 {
                data.parse_for(target, &mut store, "read", &args, outcome)
            } else {
                data.parse_fetch_for(target, None, &mut store, "read", &args, outcome)
                    .map(Option::unwrap)
            }
            .unwrap();
            if step == 0 {
                assert!(matches!(answer, Answer::Later(_)));
            } else {
                assert_eq!(
                    answer,
                    Answer::Now(Value::str(&format!("{}:{}:reply", target.text(), i + 1)))
                );
            }
        }
    }
    for (i, target) in targets.into_iter().enumerate() {
        assert!(matches!(
            data.answer_for(target, &mut store, "prefetch", &args)
                .unwrap(),
            Answer::Later(_)
        ));
        let message = "exactPrefetch requires a plain HTTP read";
        let outcome = Outcome::Failed {
            kind: exact_runner::FailureKind::Refused,
            message: message.into(),
        };
        assert_eq!(
            data.parse_for(target, &mut store, "prefetch", &args, outcome)
                .unwrap(),
            Answer::Now(Value::str(&format!(
                "{}:{}:{message}",
                target.text(),
                targets.len() + i + 1
            )))
        );
    }
    for (j, (source, expected_timeout, expected_idle, message)) in [
        (
            "timeout",
            Some(5_000),
            None,
            "the request timed out after 5000 ms",
        ),
        ("idle", None, Some(2_500), "nothing arrived for 2500 ms"),
    ]
    .into_iter()
    .enumerate()
    {
        let target = Target::Resource(j);
        let Answer::Later(req) = data.answer_for(target, &mut store, source, &args).unwrap() else {
            panic!("expected {source} request");
        };
        assert_eq!(req.timeout_ms, expected_timeout);
        assert_eq!(req.idle_timeout_ms, expected_idle);
        assert_eq!(req.stream, expected_idle.is_some());
        let outcome = Outcome::Failed {
            kind: exact_runner::FailureKind::Timeout,
            message: message.into(),
        };
        assert_eq!(
            data.parse_for(target, &mut store, source, &args, outcome)
                .unwrap(),
            Answer::Now(Value::str(&format!(
                "{}:{}:timeout:{message}",
                target.text(),
                2 * targets.len() + j + 1
            )))
        );
    }
    let ka_target = Target::Resource(2);
    let Answer::Later(ka_req) = data
        .answer_for(ka_target, &mut store, "keepalive", &args)
        .unwrap()
    else {
        panic!("expected keepalive request");
    };
    assert!(ka_req.keepalive);
    assert_eq!(ka_req.timeout_ms, Some(5_000));
    assert_eq!(ka_req.body.len(), exact_runner::MAX_KEEPALIVE_BYTES);
    assert_eq!(ka_req.keepalive_refusal(), None);
    let ka_reply = Outcome::Response(exact_runner::Response {
        status: 200,
        headers: vec![],
        body: b"saved".to_vec(),
    });
    assert_eq!(
        data.parse_for(ka_target, &mut store, "keepalive", &args, ka_reply)
            .unwrap(),
        Answer::Now(Value::str(&format!(
            "{}:{}:keepalive:saved",
            ka_target.text(),
            2 * targets.len() + 3
        )))
    );
    let over_target = Target::Resource(3);
    let Answer::Later(over_req) = data
        .answer_for(over_target, &mut store, "keepaliveOver", &args)
        .unwrap()
    else {
        panic!("expected keepaliveOver request");
    };
    assert!(over_req.keepalive);
    assert_eq!(over_req.body.len(), exact_runner::MAX_KEEPALIVE_BYTES + 1);
    let why = over_req.keepalive_refusal().unwrap();
    assert_eq!(why, "keepalive: request body exceeds 64 KiB");
    let refused = Outcome::Failed {
        kind: exact_runner::FailureKind::Refused,
        message: why.into(),
    };
    assert_eq!(
        data.parse_for(over_target, &mut store, "keepaliveOver", &args, refused)
            .unwrap(),
        Answer::Now(Value::str(&format!(
            "{}:{}:refused:{why}",
            over_target.text(),
            2 * targets.len() + 4
        )))
    );
}

struct Local {
    session: abi::Session<fixture::Targets>,
    draws: Rc<Cell<usize>>,
    fail_call: bool,
    fail_draw: Option<Vec<u8>>,
}

impl Default for Local {
    fn default() -> Self {
        Self {
            session: abi::Session::new(fixture::Targets::default()),
            draws: Rc::default(),
            fail_call: false,
            fail_draw: None,
        }
    }
}

impl Executor for Local {
    fn call(&mut self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        if self.fail_call {
            return Err("the call executor failed".into());
        }
        self.session.dispatch(bytes)?;
        Ok(self.session.output().to_vec())
    }
    fn draw_unavailable(&self) -> Option<&'static str> {
        None
    }
    fn draw(&mut self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        self.draws.set(self.draws.get() + 1);
        if self.fail_draw.as_deref() == Some(bytes) {
            return Err("the draw executor failed".into());
        }
        self.session.draw(bytes)?;
        Ok(self.session.output().to_vec())
    }
}

fn local_module(local: Local) -> Swappable<fixture::Targets> {
    let mut module = Swappable::configured(
        fixture::Targets::default(),
        "local",
        Some(|_| Ok(Box::<Local>::default())),
    );
    module.embedded = None;
    module.bytes = Some(Vec::new());
    module.executor = Some(Box::new(local));
    module
}

#[test]
fn target_aware_calls_survive_the_module_adapter() {
    drive(&mut Swappable::off(fixture::Targets::default()));
    let mut module = local_module(Local::default());
    drive(&mut module);
    compare_draws(&mut module);
}

#[test]
fn a_failed_call_or_draw_loses_the_other_canvases_recorders() {
    for fail_call in [false, true] {
        let mut request = paint_request();
        let other = DrawRequest {
            canvas: 8,
            ..paint_request()
        };
        let mut module = local_module(Local {
            fail_call,
            fail_draw: Some(abi::draw::draw_request(&other).unwrap()),
            ..Local::default()
        });
        let ctx = Context2d::new();
        let first = draw_now(&mut module, &request, &ctx);
        request.seq += 1;
        let second = draw_now(&mut module, &request, &ctx);
        assert_ne!(second.lists, first.lists);
        assert!(first.error.is_none() && second.error.is_none());

        if fail_call {
            assert_eq!(
                module.query("read", &[]).unwrap_err().to_string(),
                "the call executor failed"
            );
        } else {
            let reply = draw_now(&mut module, &other, &ctx);
            assert_eq!(reply.error.as_deref(), Some("the draw executor failed"));
        }

        request.seq += 1;
        // The fixture accepts only `dot`, so reaching it here would fail the test.
        assert!(matches!(
            module.draw(
                &DrawRequest {
                    surface: "unexpected",
                    ..request
                },
                &ctx
            ),
            Drawn::Lost
        ));
        request.generation += 1;
        let mut embedded = Swappable::off(fixture::Targets::default());
        assert_eq!(
            draw_now(&mut module, &request, &ctx),
            draw_now(&mut embedded, &request, &Context2d::new())
        );
    }
}

#[test]
fn a_failed_draw_reports_loss_only_for_a_generation_that_drew() {
    for drew in [false, true] {
        let request = paint_request();
        let failed = DrawRequest { seq: 2, ..request };
        let mut module = local_module(Local {
            fail_draw: Some(abi::draw::draw_request(&failed).unwrap()),
            ..Local::default()
        });
        let ctx = Context2d::new();
        if drew {
            assert!(draw_now(&mut module, &request, &ctx).error.is_none());
        }
        let reply = draw_now(&mut module, &failed, &ctx);
        assert_eq!(reply.error.as_deref(), Some("the draw executor failed"));
        let next = DrawRequest { seq: 3, ..request };
        if drew {
            assert!(matches!(module.draw(&next, &ctx), Drawn::Lost));
        } else {
            let reply = draw_now(&mut module, &next, &ctx);
            assert!(reply.error.is_none() && !reply.lists.is_empty());
        }
    }
}

#[test]
fn a_failed_draw_reports_a_failed_reactivation() {
    let request = paint_request();
    let failed = DrawRequest { seq: 2, ..request };
    let mut module = local_module(Local {
        fail_draw: Some(abi::draw::draw_request(&failed).unwrap()),
        ..Local::default()
    });
    module.loader = Some(|_| Err("the loader failed".into()));
    let ctx = Context2d::new();
    assert!(draw_now(&mut module, &request, &ctx).error.is_none());
    let reply = draw_now(&mut module, &failed, &ctx);
    assert_eq!(
        reply.error.as_deref(),
        Some("the draw executor failed; activating the module again failed: the loader failed")
    );
    assert!(module.executor.is_none());
    let next = DrawRequest { seq: 3, ..request };
    let reply = draw_now(&mut module, &next, &ctx);
    assert_eq!(reply.error.as_deref(), Some(AWAITS_ACTIVATION));
    assert_eq!(module.lost, [(request.canvas, request.generation)]);
}

#[test]
fn only_the_drawn_generation_can_retire_a_module_recorder() {
    let local = Local::default();
    let draws = local.draws.clone();
    let mut module = local_module(local);
    let mut request = DrawRequest {
        generation: 1,
        ..paint_request()
    };
    let ctx = Context2d::new();
    let first = draw_now(&mut module, &request, &ctx);
    module.canvases_retired(&[(request.canvas, 0)]);
    assert_eq!(draws.get(), 1);
    request.seq += 1;
    let second = draw_now(&mut module, &request, &ctx);
    assert_ne!(second.lists, first.lists);
    assert!(first.error.is_none() && second.error.is_none());
    module.canvases_retired(&[(request.canvas, 1)]);
    assert_eq!(draws.get(), 3);
    module.canvases_retired(&[(request.canvas, 1)]);
    assert_eq!(draws.get(), 3);
}

#[test]
#[ignore = "async lane: builds Rust logic modules"]
fn target_aware_calls_survive_wasm_and_native_modules() {
    use std::{fs, process::Command};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let dir = root.join("target/logic-target-fixture");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        format!(
            r#"[workspace]
[package]
name = "logic-target-fixture"
version = "0.1.0"
edition = "2021"
[lib]
path = "{}/logic/tests/fixtures/targets.rs"
crate-type = ["cdylib"]
[dependencies]
exact-runner = {{ path = "{}/runner" }}
exact-logic-abi = {{ path = "{}/logic/abi" }}
"#,
            root.display(),
            root.display(),
            root.display()
        ),
    )
    .unwrap();
    let manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let patches = manifest
        .split("[patch.crates-io]")
        .nth(1)
        .unwrap()
        .lines()
        .take_while(|line| !line.starts_with('['))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("path = \"", &format!("path = \"{}/", root.display()));
    use std::io::Write;
    writeln!(
        fs::OpenOptions::new()
            .append(true)
            .open(dir.join("Cargo.toml"))
            .unwrap(),
        "[patch.crates-io]{patches}"
    )
    .unwrap();
    fs::copy(root.join("Cargo.lock"), dir.join("Cargo.lock")).unwrap();
    let target_dir = dir.join("target");
    let plan = exact_plan::builder::PlanBuilder::new(0, 0)
        .finish()
        .unwrap();
    fs::write(dir.join("app.bind.plan"), plan.encode()).unwrap();
    for target in ["wasm32-unknown-unknown", TARGET] {
        let built = Command::new("cargo")
            .args(["build", "--offline", "--manifest-path"])
            .arg(dir.join("Cargo.toml"))
            .args(["--target-dir"])
            .arg(&target_dir)
            .args(["--target", target])
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let filename = if target == "wasm32-unknown-unknown" {
            "logic_target_fixture.wasm"
        } else if cfg!(target_os = "macos") {
            "liblogic_target_fixture.dylib"
        } else if cfg!(target_os = "windows") {
            "logic_target_fixture.dll"
        } else {
            "liblogic_target_fixture.so"
        };
        let bytes = fs::read(target_dir.join(target).join("debug").join(filename)).unwrap();
        let mut module = if target == "wasm32-unknown-unknown" {
            Swappable::wasm(fixture::Targets::default())
        } else {
            Swappable::native(fixture::Targets::default())
        };
        module.embedded = None;
        module.bytes = Some(bytes);
        module.preloader = None;
        module.activate_module().unwrap();
        if target == "wasm32-unknown-unknown" {
            let reply = draw_now(&mut module, &paint_request(), &Context2d::new());
            assert_eq!(
                reply.error.as_deref(),
                Some("a replaced Rust module run as wasm, alone or tiered, does not draw Canvas 2D yet")
            );
        } else {
            compare_draws(&mut module);
        }
        drive(&mut module);
    }
}

#[path = "../tests/fixtures/call_ids.rs"]
mod call_ids_fixture;
use call_ids_fixture::CallIds;

/// The issue's case through `d`, the host's part played here: a call parked
/// under `store.call()` across a storage read, a fetch and a storage write
/// meets its own state after (a) a refused refresh asked in between and (b) a
/// kept request took the newer call's id; for a module (`replaceable`), (c) an
/// instance replaced between ask and reply fails the old call by name.
fn drive_call_ids<D: DataSource>(d: &mut D, replaceable: bool) {
    let (mut s, r0, r1) = (Store::default(), Target::Resource(0), Target::Resource(1));
    let now = |v| Answer::Now(Value::str(v));
    let st = |b: &str| Some(Outcome::Storage(b.into()));
    let ok = |b: &str| {
        let body = b.into();
        Some(Outcome::Response(exact_runner::Response {
            status: 200,
            headers: vec![],
            body,
        }))
    };
    let later = |r: Result<Answer, DataError>| assert!(matches!(r, Ok(Answer::Later(_))));
    // Call `id`'s ask (no outcome) or one of its replies.
    let go = |d: &mut D, s: &mut Store, t, id, src, tag, out| {
        s.set_call(Some(id));
        let a = [Value::str("http://127.0.0.1/reply"), Value::str(tag)];
        match out {
            None => d.answer_for(t, s, src, &a),
            Some(o @ Outcome::Response(_)) => d
                .parse_fetch_for(t, None, s, src, &a, o)
                .map(Option::unwrap),
            Some(o) => d.parse_for(t, s, src, &a, o),
        }
    };
    let parked = |d: &mut D, s: &mut Store| {
        s.set_call(None);
        match d.answer_for(r0, s, "parked", &[]).unwrap() {
            Answer::Now(v) => v.as_str().unwrap().to_string(),
            other => panic!("expected parked string, got {other:?}"),
        }
    };
    for (id, o) in [(1, None), (1, st("{}")), (2, None)] {
        later(go(d, &mut s, r0, id, "chain", "first", o));
    }
    assert_eq!(parked(d, &mut s), "[1, 2]");
    // Refused refresh drops call 2 while call 1 survives.
    let args1 = [Value::str("http://127.0.0.1/reply"), Value::str("first")];
    s.set_call(None);
    d.forgotten(
        &s,
        &[exact_runner::InFlight {
            target: r0,
            source: "chain",
            args: &args1,
            fetch: None,
            continuation: None,
            call: Some(1),
        }],
    );
    assert_eq!(parked(d, &mut s), "[1]");
    assert_eq!(
        go(d, &mut s, r0, 2, "chain", "first", st("{}")),
        Err(DataError::Unavailable("unknown call 2".into()))
    );
    later(go(d, &mut s, r0, 1, "chain", "first", ok("a")));
    let v = go(d, &mut s, r0, 1, "chain", "first", st("null"));
    assert_eq!(v, Ok(now("Resource(0):1:first:a")));
    assert_eq!(parked(d, &mut s), "[]");
    // Equal requests: the runner keeps call 3's and gives it call 4's id; `forgotten` evicts call 3.
    assert_eq!(
        go(d, &mut s, r1, 3, "keep", "k1", None),
        go(d, &mut s, r1, 4, "keep", "k2", None)
    );
    assert_eq!(parked(d, &mut s), "[3, 4]");
    let args4 = [Value::str("http://127.0.0.1/reply"), Value::str("k2")];
    s.set_call(None);
    d.forgotten(
        &s,
        &[exact_runner::InFlight {
            target: r1,
            source: "keep",
            args: &args4,
            fetch: None,
            continuation: None,
            call: Some(4),
        }],
    );
    assert_eq!(parked(d, &mut s), "[4]");
    assert_eq!(
        go(d, &mut s, r1, 3, "keep", "k1", ok("stale")),
        Err(DataError::Unavailable("unknown call 3".into()))
    );
    later(go(d, &mut s, r1, 4, "keep", "k2", ok("b")));
    let v = go(d, &mut s, r1, 4, "keep", "k2", st("null"));
    assert_eq!(v, Ok(now("Resource(1):4:k2:b")));
    assert_eq!(parked(d, &mut s), "[]");
    if !replaceable {
        return;
    }
    for o in [None, st("{}")] {
        later(go(d, &mut s, r0, 5, "chain", "pre", o));
    }
    // An answer over the message limit discards the instance.
    assert!(matches!(
        go(d, &mut s, r0, 6, "replace", "", None),
        Err(DataError::Interface(_))
    ));
    let stale = go(d, &mut s, r0, 5, "chain", "pre", ok("stale"));
    assert_eq!(stale, Err(DataError::Unavailable("unknown call 5".into())));
    for o in [None, st("{}"), ok("fresh")] {
        later(go(d, &mut s, r0, 7, "chain", "post", o));
    }
    let v = go(d, &mut s, r0, 7, "chain", "post", st("null"));
    assert_eq!(v, Ok(now("Resource(0):7:post:fresh")));
    // Empty `forgotten` evicts any still-parked call across the seam.
    later(go(d, &mut s, r0, 8, "chain", "evict", None));
    assert_eq!(parked(d, &mut s), "[8]");
    s.set_call(None);
    d.forgotten(&s, &[]);
    assert_eq!(parked(d, &mut s), "[]");
    assert_eq!(
        go(d, &mut s, r0, 8, "chain", "evict", st("{}")),
        Err(DataError::Unavailable("unknown call 8".into()))
    );
}

struct LocalCallIds {
    session: abi::Session<CallIds>,
    fail_forgotten: bool,
}

impl Default for LocalCallIds {
    fn default() -> Self {
        Self {
            session: abi::Session::new(CallIds::default()),
            fail_forgotten: false,
        }
    }
}

impl Executor for LocalCallIds {
    fn call(&mut self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        if self.fail_forgotten && bytes.get(4) == Some(&6) {
            return Err("forgotten trapped".into());
        }
        self.session.dispatch(bytes)?;
        Ok(self.session.output().to_vec())
    }
}

#[test]
fn call_ids_survive_the_module_adapter() {
    drive_call_ids(&mut Swappable::off(CallIds::default()), false);
    // Each activation gets a fresh instance, as a loader's does.
    let mut module = Swappable::configured(
        CallIds::default(),
        "local",
        Some(|_| Ok(Box::<LocalCallIds>::default())),
    );
    module.embedded = None;
    module.bytes = Some(Vec::new());
    module.executor = Some(Box::<LocalCallIds>::default());
    drive_call_ids(&mut module, true);
    // A fault during `forgotten` discards and reactivates the module cleanly.
    let mut failing = LocalCallIds::default();
    failing.fail_forgotten = true;
    module.executor = Some(Box::new(failing));
    let mut store = Store::default();
    store.set_call(Some(99));
    let args = [Value::str("http://127.0.0.1/reply"), Value::str("t")];
    assert!(matches!(
        module.answer_for(Target::Resource(0), &mut store, "chain", &args),
        Ok(Answer::Later(_))
    ));
    store.set_call(None);
    module.forgotten(&store, &[]);
    assert_eq!(
        module.answer_for(Target::Resource(0), &mut store, "parked", &[]),
        Ok(Answer::Now(Value::str("[]")))
    );
}

#[test]
#[ignore = "async lane: builds Rust logic modules"]
fn call_ids_survive_wasm_and_native_modules() {
    use std::{env::consts, fs, process::Command};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    // TOML reads `\` as an escape: a Windows checkout's path is written with `/`.
    let r = root.to_string_lossy().replace('\\', "/");
    let dir = root.join("target/logic-call-id-fixture");
    fs::create_dir_all(&dir).unwrap();
    let manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let patches = (manifest.split("[patch.crates-io]").nth(1).unwrap().lines())
        .take_while(|l| !l.starts_with('['))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("path = \"", &format!("path = \"{r}/"));
    // Without debug info the wasm is small enough for Chromium to compile
    // synchronously when rust-targets.test.mjs replaces its instance.
    let toml = format!(
        r#"[workspace]
[package]
name = "logic-call-id-fixture"
version = "0.1.0"
edition = "2021"
[lib]
path = "{r}/logic/tests/fixtures/call_ids.rs"
crate-type = ["cdylib"]
[profile.dev]
strip = "debuginfo"
[dependencies]
exact-runner = {{ path = "{r}/runner" }}
exact-logic-abi = {{ path = "{r}/logic/abi" }}
[patch.crates-io]{patches}
"#
    );
    fs::write(dir.join("Cargo.toml"), toml).unwrap();
    fs::copy(root.join("Cargo.lock"), dir.join("Cargo.lock")).unwrap();
    // The target fixture's build directory: the two share every dependency.
    let target_dir = root.join("target/logic-target-fixture/target");
    for target in ["wasm32-unknown-unknown", TARGET] {
        let out = Command::new("cargo")
            .args(["build", "--offline", "--manifest-path"])
            .arg(dir.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(&target_dir)
            .args(["--target", target])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{stderr}");
        let wasm = target == "wasm32-unknown-unknown";
        let file = match wasm {
            true => "logic_call_id_fixture.wasm".to_string(),
            false => format!(
                "{}logic_call_id_fixture{}",
                consts::DLL_PREFIX,
                consts::DLL_SUFFIX
            ),
        };
        let bytes = fs::read(target_dir.join(target).join("debug").join(file)).unwrap();
        let data = CallIds::default();
        let mut module = if wasm {
            Swappable::wasm(data)
        } else {
            Swappable::native(data)
        };
        (module.embedded, module.bytes, module.preloader) = (None, Some(bytes), None);
        module.activate_module().unwrap();
        drive_call_ids(&mut module, true);
    }
}
