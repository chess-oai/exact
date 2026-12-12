//! LLP 1027.000 through the actual Hermes bytecode executor and runner.
#![cfg(exact_js_engine)]

use exact_js::Module;
use exact_kernel::Kernel;
use exact_plan::{Plan, Value};
use exact_runner::{Answer, DataError, DataSource, Outcome, Response, Runner, Store};

const HBC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/inputs.hbc"));
const INIT_HBC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ambient-init.hbc"));
const APP: &str = "test.explicit-inputs";
const GRANTS: &str = "net.fetch https://fixture.exact.test\n";
const FORMS: &[(&str, &str)] = &[
    ("now", "Date.now()"),
    ("new", "new Date()"),
    ("call", "Date()"),
    ("call-with-arg", "Date()"),
    ("random", "Math.random()"),
    ("alias-now", "Date.now()"),
    ("alias-random", "Math.random()"),
    ("alias-date", "new Date()"),
    ("prototype-constructor", "new Date()"),
    ("computed-now", "Date.now()"),
    ("computed-random", "Math.random()"),
    ("bound-now", "Date.now()"),
    ("bound-new", "new Date()"),
    ("reflect", "new Date()"),
    ("intl-format", "Intl.DateTimeFormat.format()"),
    ("intl-format-undefined", "Intl.DateTimeFormat.format()"),
    ("intl-parts", "Intl.DateTimeFormat.formatToParts()"),
    (
        "intl-parts-undefined",
        "Intl.DateTimeFormat.formatToParts()",
    ),
    ("intl-format-alias", "Intl.DateTimeFormat.format()"),
    (
        "intl-format-alias-undefined",
        "Intl.DateTimeFormat.format()",
    ),
    ("intl-parts-alias", "Intl.DateTimeFormat.formatToParts()"),
    (
        "intl-parts-alias-undefined",
        "Intl.DateTimeFormat.formatToParts()",
    ),
    ("intl-format-getter", "Intl.DateTimeFormat.format()"),
    ("intl-format-computed", "Intl.DateTimeFormat.format()"),
    (
        "intl-parts-prototype",
        "Intl.DateTimeFormat.formatToParts()",
    ),
    ("interval", "setInterval()"),
    ("computed-interval", "setInterval()"),
    ("frame", "requestAnimationFrame()"),
    ("performance", "performance.now()"),
];

const SRC: &str = r#"
component App
  state elapsedMs = 0
  state seed = 7
  state form = "now"
  resource value = explicit(elapsedMs, seed) as shape string
  mutation result as shape string
  action refreshValue
    refresh value
  action tick
    elapsedMs = performanceNow()
  action reseed(v: number)
    seed = v
  action ambient
    send result = ambient(form)
  action ambientLater
    send result = ambientLater(form)
  action explicitLater
    send result = explicitLater(elapsedMs, seed)
  action atInit
    send result = atInit(form)
  action utc
    send result = utc()
  action intl
    send result = intl(elapsedMs)
  action hour12
    send result = hour12()
  action localDates
    send result = localDates(elapsedMs, "UTC")
  view
    text value testId="value"
"#;

fn plan() -> Plan {
    contract::compile(SRC).expect("input fixture compiles")
}

#[test]
fn timer_admission_and_cancellation_refresh_real_bytecode_resources() {
    use exact_runner::WaitKinds;
    use std::{cell::Cell, rc::Rc};
    for (option, kind) in [
        ("", WaitKinds::NONE),
        (", tolerance=4", WaitKinds::NONE),
        (", wait=frame", WaitKinds::FRAME),
        (", wait=update", WaitKinds::UPDATE),
        (", wait=scrollend", WaitKinds::SCROLLEND),
        (", wait=idle", WaitKinds::IDLE),
    ] {
        let plan = contract::compile(&format!(
            "component App\n  state elapsedMs = 0\n  state enabled = true\n  resource value = explicit(elapsedMs, 7) as shape string\n  action tick\n    elapsedMs = performanceNow()\n  action cancel\n    enabled = false\n  action restart\n    enabled = true\n  task timer when enabled\n    every(10, tick{option})\n  view\n    text value\n"
        )).unwrap();
        let make = || {
            let mut m = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
            m.set_budget_ms(f64::INFINITY);
            m.bind(&plan);
            m
        };
        let baked = contract::bake(plan.clone(), make()).unwrap();
        let mut r = Runner::boot(
            baked,
            make(),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let now = Rc::new(Cell::new(0.0));
        let sample = now.clone();
        r.set_live_clock(Some(Box::new(move || sample.get())));
        r.hold_waits(WaitKinds::ALL);
        let initial = r.resource("value").cloned().unwrap();
        r.data().take_logs();
        now.set(10.0);
        r.advance(10.0).unwrap();
        if kind != WaitKinds::NONE {
            assert_eq!(r.resource("value"), Some(&initial), "{option}: held");
            r.act("cancel", vec![]).unwrap();
            r.release_waits(kind, 10.0);
            assert_eq!(r.resource("value"), Some(&initial), "{option}: cancelled");
            assert!(r.data().take_logs().is_empty());
            r.act("restart", vec![]).unwrap();
            now.set(20.0);
            r.release_waits(kind, 20.0);
        }
        let actual = r.resource("value").and_then(Value::as_str).unwrap();
        assert!(
            actual.starts_with(if kind == WaitKinds::NONE {
                "1970-01-01T00:00:00.010Z/"
            } else {
                "1970-01-01T00:00:00.020Z/"
            }),
            "{option}: {actual}"
        );
        let log = if kind == WaitKinds::NONE {
            "explicit 10 7"
        } else {
            "explicit 20 7"
        };
        assert!(
            r.journal().any(|line| line.ends_with(log)),
            "{option}: Hermes executed the refresh"
        );
    }
}

fn module() -> Module {
    let mut module = Module::loaded(HBC.to_vec(), APP, GRANTS).expect("input fixture loads");
    // Functional fixtures carry no wall-clock budget; it is not a stable
    // gate on a shared test machine. Budget tests set their own.
    module.set_budget_ms(f64::INFINITY);
    module.bind(&plan());
    module
}

fn response() -> Outcome {
    Outcome::Response(Response {
        status: 200,
        headers: vec![],
        body: vec![],
    })
}

fn refused(result: Result<Value, DataError>, api: &str) {
    match result {
        Err(DataError::Unavailable(message)) => diagnostic(&message, api),
        other => panic!("{api} must refuse, got {other:?}"),
    }
}

fn diagnostic(message: &str, api: &str) {
    assert!(message.contains(api), "{api}: {message}");
    assert!(message.contains("as an argument"), "{message}");
}

#[test]
fn session_transport_reads_the_runtime_host_and_is_not_baked() {
    let plan = contract::compile("component App\n  resource value = host() as shape string\n  resource later = hostLater() as shape string\n  resource init = atInit(\"host\") as shape string\n  view\n    text value\n").unwrap();
    let mut module = Module::loaded(HBC.to_vec(), APP, GRANTS).unwrap();
    module.bind(&plan);
    assert_eq!(
        module
            .query("atInit", &[Value::str("host")])
            .unwrap()
            .as_str(),
        Some("exactHost() is unavailable during module initialization; call it inside an answer"),
    );
    assert!(
        module.query("host", &[]).is_err(),
        "a query has no runtime host"
    );
    let mut store = Store::new(GRANTS, vec![]);
    for source in ["host", "hostLater"] {
        let Ok(Answer::Now(value)) = module.answer(&mut store, source, &[]) else {
            panic!("{source} must answer the host, including after await");
        };
        assert_eq!(value.as_str(), Some("native"));
    }
    let baked = contract::bake(plan, Module::inspect(HBC.to_vec()).unwrap()).unwrap();
    assert!(baked.resources[0].reader && baked.resources[0].initial.len == 0);
    assert!(baked.resources[1].reader && baked.resources[1].initial.len == 0);
}

#[test]
fn exact_process_is_stable_across_reloads_seeded_under_agent_and_not_baked() {
    let plan = contract::compile("component App\n  resource pid = process() as shape string\n  resource later = processLater() as shape string\n  resource frozen = processFrozen() as shape string\n  resource init = atInit(\"process\") as shape string\n  view\n    text pid\n").unwrap();
    let mut first = Module::loaded(HBC.to_vec(), APP, GRANTS)
        .unwrap()
        .with_agent_seed(None);
    first.bind(&plan);
    assert_eq!(
        first
            .query("atInit", &[Value::str("process")])
            .unwrap()
            .as_str(),
        Some(
            "exactProcess() is unavailable during module initialization; call it inside an answer"
        ),
    );
    assert!(
        first.query("process", &[]).is_err(),
        "a query has no runtime process identity"
    );
    let mut store = Store::new(GRANTS, vec![]);
    let Ok(Answer::Now(id1)) = first.answer(&mut store, "process", &[]) else {
        panic!("process must answer");
    };
    let Ok(Answer::Now(id1_later)) = first.answer(&mut store, "processLater", &[]) else {
        panic!("processLater must answer after await");
    };
    let Ok(Answer::Now(frozen)) = first.answer(&mut store, "processFrozen", &[]) else {
        panic!("processFrozen must answer");
    };
    assert_eq!(frozen.as_str(), Some("true:string"));
    assert_eq!(id1, id1_later);
    assert_eq!(id1.as_str().unwrap().len(), 36);

    // A fresh runtime replacement in the same OS process keeps the same id.
    let mut replaced = Module::loaded(HBC.to_vec(), APP, GRANTS)
        .unwrap()
        .with_agent_seed(None);
    replaced.bind(&plan);
    let Ok(Answer::Now(id2)) = replaced.answer(&mut store, "process", &[]) else {
        panic!("replaced module must answer");
    };
    assert_eq!(id1, id2);

    // Under the agent driver, the id is deterministic per seed and changes with --seed.
    let mut seeded_a1 = Module::loaded(HBC.to_vec(), APP, GRANTS)
        .unwrap()
        .with_agent_seed(Some(7));
    seeded_a1.bind(&plan);
    let mut seeded_a2 = Module::loaded(HBC.to_vec(), APP, GRANTS)
        .unwrap()
        .with_agent_seed(Some(7));
    seeded_a2.bind(&plan);
    let mut seeded_b = Module::loaded(HBC.to_vec(), APP, GRANTS)
        .unwrap()
        .with_agent_seed(Some(8));
    seeded_b.bind(&plan);
    let Answer::Now(sa1) = seeded_a1.answer(&mut store, "process", &[]).unwrap() else {
        panic!("seeded_a1");
    };
    let Answer::Now(sa2) = seeded_a2.answer(&mut store, "process", &[]).unwrap() else {
        panic!("seeded_a2");
    };
    let Answer::Now(sb) = seeded_b.answer(&mut store, "process", &[]).unwrap() else {
        panic!("seeded_b");
    };
    assert_eq!(sa1, sa2);
    assert_ne!(sa1, sb);

    let baked = contract::bake(plan, Module::inspect(HBC.to_vec()).unwrap()).unwrap();
    assert!(baked.resources[0].reader && baked.resources[0].initial.len == 0);
    assert!(baked.resources[1].reader && baked.resources[1].initial.len == 0);
}

#[test]
fn initialization_and_captured_aliases_cannot_obtain_ambient_inputs() {
    let mut module = module();
    let timer_forms = ["interval", "computed-interval", "frame"];
    for &(form, api) in FORMS {
        let message = module.query("atInit", &[Value::str(form)]).unwrap();
        let text = message.as_str().unwrap();
        if timer_forms.contains(&form) {
            diagnostic(text, api);
            refused(module.query("ambient", &[Value::str(form)]), api);
        } else {
            // Virtualized clock & Math.random() succeed at init and in answers (LLP 1195.000 D2).
            assert!(
                text.starts_with("UNGUARDED: "),
                "{form} at init should run virtualized, got: {text}"
            );
            assert!(
                module.query("ambient", &[Value::str(form)]).is_ok(),
                "{form} should succeed virtualized"
            );
        }
    }
    // Module-level Date.now() + imported inputs.ts Math.random() load cleanly and
    // latch module-sticky clock & entropy taint (LLP 1195.000 D2.5).
    let init_mod = Module::loaded(INIT_HBC.to_vec(), APP, GRANTS).unwrap();
    assert_eq!(init_mod.ambient_taint(""), (true, true));
}

#[test]
fn ambient_reads_still_refuse_after_the_host_fulfills_a_fetch() {
    let mut module = module();
    let mut store = Store::new(GRANTS, vec![]);
    let timer_forms = ["interval", "computed-interval", "frame"];
    for &(form, api) in FORMS {
        let args = [Value::str(form)];
        assert!(matches!(
            module.answer(&mut store, "ambientLater", &args),
            Ok(Answer::Later(_))
        ));
        let result = module
            .parse(&mut store, "ambientLater", &args, response())
            .map(|answer| match answer {
                Answer::Now(value) => value,
                Answer::Later(_) => panic!("second request"),
            });
        if timer_forms.contains(&form) {
            refused(result, api);
        } else {
            assert!(
                result.is_ok(),
                "{form} after fetch should succeed virtualized: {result:?}"
            );
        }
    }
    assert_eq!(module.in_flight(), 0);
}

#[test]
fn explicit_dates_and_seeds_repeat_across_calls_modules_and_async_interleaving() {
    let mut module = module();
    let args = [Value::Number(0.0), Value::Number(7.0)];
    let expected = Value::str("1970-01-01T00:00:00.000Z/1025555898");
    for _ in 0..3 {
        assert_eq!(module.query("explicit", &args).unwrap(), expected);
    }
    assert_eq!(
        module.query("utc", &[]).unwrap(),
        Value::str("2024-02-29T12:34:56.789Z/12/1709210096789/true")
    );
    for (epoch_ms, year) in [(0.0, "1970"), (1709210096789.0, "2024"), (-1.0, "1969")] {
        assert_eq!(
            module.query("intl", &[Value::Number(epoch_ms)]).unwrap(),
            Value::str(&[year; 4].join("/"))
        );
    }
    // en-US defaults to h12, and hour12: false resolves to h23 (ECMA-402 2024's
    // [[hourCycle24]], as Chrome and Safari), while explicit h24 options keep h24.
    assert_eq!(
        module.query("hour12", &[]).unwrap(),
        Value::str("00:05/h23/00:05:00/h23/h24/h24")
    );
    module.unload();
    module.load().unwrap();
    assert_eq!(module.query("explicit", &args).unwrap(), expected);

    let mut store = Store::new(GRANTS, vec![]);
    let newer = [Value::Number(1000.0), Value::Number(8.0)];
    for input in [&args, &newer] {
        assert!(matches!(
            module.answer(&mut store, "explicitLater", input),
            Ok(Answer::Later(_))
        ));
    }
    // Settle in reverse order: the continuation keeps its own invocation
    // inputs instead of reading the most recent call's mutable context.
    for input in [&newer, &args] {
        let expected = module.query("explicit", input).unwrap();
        let Answer::Now(actual) = module
            .parse(&mut store, "explicitLater", input, response())
            .unwrap()
        else {
            panic!("expected settled explicit answer")
        };
        assert_eq!(actual, expected);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn new_date_formatters_follow_the_system_time_zone() {
    // TZ and Foundation's zone cache belong to the process, not a test thread.
    const CHILD: &str = "EXACT_TEST_DATE_ZONE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "inputs::new_date_formatters_follow_the_system_time_zone",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("TZ", "America/Los_Angeles")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    unsafe extern "C" {
        fn tzset();
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFTimeZoneResetSystem();
    }
    let mut module = module();
    let mut first: Option<serde_json::Value> = None;
    for zone in ["America/Los_Angeles", "Asia/Tokyo", "America/Los_Angeles"] {
        std::env::set_var("TZ", zone);
        // No other test runs in this child; both native zone caches must reread TZ.
        unsafe {
            tzset();
            CFTimeZoneResetSystem();
        }
        let answer = module
            .query(
                "localDates",
                &[Value::Number(1_794_340_800_000.0), Value::str(zone)],
            )
            .unwrap();
        let read: serde_json::Value = serde_json::from_str(answer.as_str().unwrap()).unwrap();
        assert_eq!(read["engineZone"], zone, "the engine sees the new zone");
        assert_eq!(read["current"], read["expected"], "{zone}");
        if let Some(first) = &first {
            assert_eq!(
                read["held"], first["held"],
                "existing formatters keep their zone"
            );
            assert_eq!(read["pinned"], first["pinned"], "explicit UTC stays fixed");
        } else {
            assert_eq!(read["held"][0], zone);
            first = Some(read);
        }
    }
}

#[test]
fn agent_session_pins_omitted_intl_and_to_locale_time_zone() {
    const CHILD: &str = "EXACT_TEST_AGENT_ZONE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        for (override_zone, expected) in [
            (None, "UTC"),
            (Some("America/Los_Angeles"), "America/Los_Angeles"),
        ] {
            let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
            cmd.args([
                "--exact",
                "inputs::agent_session_pins_omitted_intl_and_to_locale_time_zone",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(CHILD, expected)
            .env("TZ", "Asia/Taipei")
            .env("EXACT_AGENT", "1");
            if let Some(zone) = override_zone {
                cmd.env("EXACT_AGENT_TIME_ZONE", zone);
            } else {
                cmd.env_remove("EXACT_AGENT_TIME_ZONE");
            }
            let output = cmd.output().unwrap();
            assert!(
                output.status.success(),
                "expected {expected}:\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
        return;
    }

    let expected = std::env::var(CHILD).unwrap();
    let plan = contract::compile(SRC).expect("fixture plan compiles");
    let mut m = Module::new(HBC.to_vec(), APP, GRANTS).with_agent_seed(Some(1));
    m.set_budget_ms(f64::INFINITY);
    m.load().expect("agent inputs fixture loads");
    m.bind(&plan);
    let answer = m
        .query(
            "localDates",
            &[Value::Number(1_754_762_011_000.0), Value::str(&expected)],
        )
        .unwrap();
    let read: serde_json::Value = serde_json::from_str(answer.as_str().unwrap()).unwrap();
    assert_eq!(read["engineZone"], expected);
    assert_eq!(read["current"], read["expected"]);
    assert_eq!(read["held"][0], expected);
}

#[test]
fn bake_refuses_ambient_reads_and_keeps_explicit_inputs_as_compiled_data() {
    let timer_forms = ["interval", "computed-interval", "frame"];
    for &(form, api) in FORMS {
        let source = SRC.replace("explicit(elapsedMs, seed)", &format!("ambient(\"{form}\")"));
        let mut baking = Module::inspect(HBC.to_vec()).unwrap();
        baking.set_budget_ms(f64::INFINITY);
        if timer_forms.contains(&form) {
            let error = contract::bake(contract::compile(&source).unwrap(), baking).unwrap_err();
            diagnostic(&error.to_string(), api);
        } else {
            // Virtualized clock & Math.random() bake cleanly while excluding tainted answers (LLP 1195.000 D2).
            let baked = contract::bake(contract::compile(&source).unwrap(), baking).unwrap();
            let row = &baked.resources[0];
            assert_eq!(
                row.initial.len, 0,
                "{form}: tainted answer must not be baked"
            );
            if form.contains("random") {
                assert!(row.reader, "{form}: entropy draw marks reader");
            }
        }
    }
    // `inputs.ts` runs Date.now() and Math.random() at module initialization (`atInit`),
    // so module-sticky taint excludes its answers from bake (LLP 1195.000 D2.5).
    let a = contract::bake(plan(), module()).unwrap();
    let b = contract::bake(plan(), module()).unwrap();
    assert_eq!(a.encode(), b.encode());
    assert_eq!(
        a.resources[0].initial.len, 0,
        "module-sticky init taint excludes answers from bake"
    );
}

#[test]
fn runner_cache_refresh_clock_and_reload_observe_only_the_declared_inputs() {
    let baked = contract::bake(plan(), module()).unwrap();
    let mut runner = Runner::boot(
        baked.clone(),
        module(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let initial = runner.resource("value").cloned().unwrap();
    assert!(
        crate::authored_logs(runner.data().take_logs()).is_empty(),
        "boot uses compiled data"
    );

    runner.advance(1000.0).unwrap();
    assert_eq!(runner.resource("value"), Some(&initial));
    assert!(
        crate::authored_logs(runner.data().take_logs()).is_empty(),
        "clock alone isn't a subscription"
    );
    runner.act("refreshValue", vec![]).unwrap();
    assert_eq!(runner.resource("value"), Some(&initial));
    assert!(runner.journal().any(|line| line.ends_with("explicit 0 7")));
    assert!(
        crate::authored_logs(runner.data().take_logs()).is_empty(),
        "the runner drained the module"
    );

    runner.act("tick", vec![]).unwrap();
    let at_1000 = Value::str("1970-01-01T00:00:01.000Z/1025555898");
    assert_eq!(runner.resource("value"), Some(&at_1000));
    assert!(runner
        .journal()
        .any(|line| line.ends_with("explicit 1000 7")));
    assert!(
        crate::authored_logs(runner.data().take_logs()).is_empty(),
        "the runner drained the module"
    );
    runner.act("tick", vec![]).unwrap();
    assert!(
        crate::authored_logs(runner.data().take_logs()).is_empty(),
        "unchanged arguments reuse the answer"
    );

    let carried = runner.carry();
    let mut runner = Runner::boot_carrying(
        baked,
        module(),
        Kernel::with_monospace(),
        &carried,
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(runner.now_ms(), 1000.0);
    assert_eq!(runner.resource("value"), Some(&at_1000));
    assert!(
        crate::authored_logs(runner.data().take_logs()).is_empty(),
        "matching resources carry without a call"
    );
    runner.act("reseed", vec![Value::Number(8.0)]).unwrap();
    assert_eq!(
        runner.resource("value"),
        Some(&Value::str("1970-01-01T00:00:01.000Z/1027220423"))
    );
    assert!(runner
        .journal()
        .any(|line| line.ends_with("explicit 1000 8")));
    assert!(
        crate::authored_logs(runner.data().take_logs()).is_empty(),
        "the runner drained the module"
    );
}

#[test]
fn newer_explicit_arguments_and_reload_do_not_accept_stale_async_results() {
    let baked = contract::bake(plan(), module()).unwrap();
    let mut runner = Runner::boot(
        baked.clone(),
        module(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    runner.act("explicitLater", vec![]).unwrap();
    let old = runner.take_requests()[0].ticket;
    runner.advance(1000.0).unwrap();
    runner.act("tick", vec![]).unwrap();
    runner.act("explicitLater", vec![]).unwrap();
    let current = runner.take_requests()[0].ticket;
    assert!(runner.fulfill(old, response()).unwrap().is_none());
    assert_eq!(runner.slot("result"), Some(&Value::NONE));
    runner.fulfill(current, response()).unwrap();
    assert!(runner
        .journal()
        .any(|line| line.ends_with("explicitLater 1000 7")));
    assert!(crate::authored_logs(runner.data().take_logs()).is_empty());
    let expected = Value::some(Value::str("1970-01-01T00:00:01.000Z/1025555898"));
    assert_eq!(runner.slot("result"), Some(&expected));

    runner.act("explicitLater", vec![]).unwrap();
    let before_reload = runner.take_requests()[0].ticket;
    let carried = runner.carry();
    let mut reloaded = Runner::boot_carrying(
        baked,
        module(),
        Kernel::with_monospace(),
        &carried,
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(!reloaded.has_pending());
    assert!(reloaded
        .fulfill(before_reload, response())
        .unwrap()
        .is_none());
    assert_eq!(reloaded.slot("result"), Some(&expected));
}

#[test]
fn pending_resources_are_reasked_when_the_same_module_restarts() {
    struct Deferred {
        baking: bool,
    }
    impl DataSource for Deferred {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::str("boot"))
        }
        fn revision(&self) -> Option<&str> {
            Some("unchanged")
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            if self.baking {
                Ok(Answer::Now(Value::str("boot")))
            } else {
                Ok(Answer::Later(exact_runner::Request::get(
                    "https://fixture.exact.test/value",
                )))
            }
        }
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::str("settled")))
        }
    }
    let plan = contract::bake(
        contract::compile(
            r#"
component App
  resource result = value(0) as shape string
  action run
    refresh result
  view
    text result
"#,
        )
        .unwrap(),
        Deferred { baking: true },
    )
    .unwrap();
    let mut old = Runner::boot(
        plan.clone(),
        Deferred { baking: false },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    old.act("run", vec![]).unwrap();
    assert_eq!(old.take_requests().len(), 1);
    assert!(
        old.carry().resources.is_empty(),
        "an in-flight placeholder is not a settled answer"
    );
    // @ref LLP 1038 D5 — a pending reload may use the compiled placeholder
    // only for its baked arguments; the source is still asked under a fresh ticket.
    let mut next = Runner::boot_carrying(
        plan,
        Deferred { baking: false },
        Kernel::with_monospace(),
        &old.carry(),
        Default::default(),
        "/",
    )
    .unwrap();
    let fresh = next.take_requests()[0].ticket;
    // Tickets are scoped to the host incarnation; old completions are
    // discarded there, not handed to the replacement runner.
    next.fulfill(fresh, response()).unwrap();
    assert_eq!(next.resource("result"), Some(&Value::str("settled")));
    assert!(!next.has_pending());
}

fn refusal_runner(queue: bool) -> Runner<Module> {
    let source = r#"
component App
  state query = "idle"
  state edits = 0
  state landed = 0
  resource resolved = ambient(query) as shape string else empty()
  mutation result as shape string QUEUE then didLand
  action edit(v: string)
    query = v
  action send(v: string)
    edits = edits + 1
    send result = ambient(v)
  action later
    send result = ambientLater("idle")
  action didLand
    landed = landed + 1
  view
    column
      input value=query input=edit testId="query"
      text resolved
      text (match failure(resolved) { case some(f) => f.code, case none => "ok" }) testId="status"
"#
    .replace("QUEUE", if queue { "queue" } else { "" });
    let plan = contract::compile(&source).unwrap();
    Runner::boot(
        plan,
        module(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

#[test]
fn refused_answer_keeps_typed_input_and_fails_the_resource() {
    let mut r = refusal_runner(false);
    let key = r.kernel().find_by_test_id("query")[0];
    let view = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(view, exact_runner::Event::Input("computed-interval".into()))
        .unwrap();
    assert_eq!(r.slot("query"), Some(&Value::str("computed-interval")));
    assert_eq!(r.resource("resolved"), Some(&Value::str("idle")));
    assert!(r.failed_resources()[0].1.contains("setInterval()"));
    let status = r.kernel().find_by_test_id("status")[0];
    assert_eq!(
        r.kernel()
            .node_by_key(status)
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text),
        Some("error")
    );
    assert!(!r.has_pending());
    r.act("edit", vec![Value::str("idle")]).unwrap();
    assert!(r.failed_resources().is_empty());
}

#[test]
fn refused_send_keeps_state_and_ends_unsent() {
    let mut r = refusal_runner(false);
    r.act("later", vec![]).unwrap();
    let older = r.take_requests()[0].ticket;
    r.act("send", vec![Value::str("computed-interval")])
        .unwrap();
    assert_eq!(r.slot("edits"), Some(&Value::Number(1.)));
    assert_eq!(r.slot("result"), Some(&Value::NONE));
    assert_eq!(r.slot("landed"), Some(&Value::Number(0.)));
    assert!(!r.has_pending());
    assert!(r.fulfill(older, response()).unwrap().is_none());
    assert!(r
        .journal()
        .any(|line| line.contains("send result failed:") && line.ends_with("it ends unsent")));
}

#[test]
fn refused_queued_send_ends_and_the_next_send_runs() {
    let mut r = refusal_runner(true);
    r.act("later", vec![]).unwrap();
    let first = r.take_requests()[0].ticket;
    for form in ["computed-interval", "idle"] {
        r.act("send", vec![Value::str(form)]).unwrap();
    }
    assert_eq!(r.queued(), vec![("result".into(), 2)]);
    r.fulfill(first, response()).unwrap();
    r.advance(1.).unwrap();
    assert_eq!(r.slot("edits"), Some(&Value::Number(2.)));
    assert_eq!(r.slot("result"), Some(&Value::some(Value::str("idle"))));
    assert_eq!(r.slot("landed"), Some(&Value::Number(2.)));
    assert!(!r.has_pending());
    assert!(r.queued().is_empty());
    assert!(r
        .journal()
        .any(|line| line.contains("send result failed:") && line.ends_with("it ends unsent")));
}

#[test]
fn runtime_failure_uses_placeholder_but_bake_and_validation_refuse() {
    let plan = contract::compile(
        r#"component App
  resource result = ambient("computed-interval") as shape string else empty()
  view
    text result
"#,
    )
    .unwrap();
    let r = Runner::boot(
        plan.clone(),
        module(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(r.resource("result"), Some(&Value::str("")));
    assert_eq!(r.failed_resources().len(), 1);
    assert!(!r.has_pending());
    let mut baking = Module::inspect(HBC.to_vec()).unwrap();
    baking.set_budget_ms(f64::INFINITY);
    assert!(contract::bake(plan.clone(), baking).is_err());
    let mut validating = module();
    validating.activate_for_validation().unwrap();
    assert!(Runner::boot(
        plan,
        validating,
        Kernel::with_monospace(),
        Default::default(),
        "/"
    )
    .is_err());
}
