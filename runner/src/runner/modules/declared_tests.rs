use super::*;
use crate::request::{Outcome, Reply, Request, Work};
use crate::DataError;
use exact_kernel::{Kernel, NodeType};
use exact_plan::{builder::PlanBuilder, TypeKind, Value};
use std::sync::atomic::{AtomicUsize, Ordering};

struct FullGrants;
impl DataSource for FullGrants {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::Unit)
    }
    fn grants(&self) -> &str {
        "device.notifications purpose.notifications\ndevice.alarms\n"
    }
}

fn dispatch_json(runner: &mut Runner<FullGrants>, body: &Json) -> Json {
    let mut req = Request::get("exact-native:");
    req.body = body.to_string().into_bytes();
    let work = match runner.native_work(&req) {
        Dispatch::Run(work) => work,
        _ => panic!("expected Dispatch::Run"),
    };
    let outcome = match work {
        Work::Now(f) => f(),
        Work::Later(f) => {
            let slot = Arc::new(Mutex::new(None));
            let s = slot.clone();
            f(Reply::new(move |o| *s.lock().unwrap() = Some(o)));
            let out = slot
                .lock()
                .unwrap()
                .take()
                .expect("completed synchronously");
            out
        }
        Work::HttpResponse(_) => panic!("unexpected HttpResponse"),
    };
    let Outcome::Response(resp) = outcome else {
        panic!("expected Outcome::Response, got {outcome:?}");
    };
    serde_json::from_slice(&resp.body).unwrap()
}

#[test]
fn declared_state_omits_set_record_on_declared_unsupported_targets() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let unit = b.primitive(TypeKind::Unit);
    let set_src = b.source("setAppBadge", &[], unit);
    let clear_src = b.source("clearAppBadge", &[], unit);
    let unsupported =
        json!(["linux", "tvos", "watchos", "visionos", "android", "windows", "terminal"]);
    b.module(
        set_src,
        ("notifications", "@exact/notifications"),
        "setAppBadge",
        true,
        false,
        "never",
        "",
        &json!({
            "effect": true,
            "unsupported": unsupported,
            "checks": [{ "min": { "contents": 0 }, "error": "TypeError" }],
            "set": { "state": "badge", "scope": "app", "from": "contents", "absent": "flag", "zero": null }
        })
        .to_string(),
    );
    b.module(
        clear_src,
        ("notifications", "@exact/notifications"),
        "clearAppBadge",
        true,
        false,
        "never",
        "",
        &json!({
            "effect": true,
            "unsupported": unsupported,
            "set": { "state": "badge", "scope": "app", "value": null }
        })
        .to_string(),
    );
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut runner = Runner::boot(
        b.finish().unwrap(),
        FullGrants,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();

    for target in ["linux", "tvos", "android", "windows", "terminal"] {
        runner.set_module_target(target);
        assert!(
            runner.declared_state().iter().all(|(k, _)| k != "badge"),
            "target={target} must omit unsupported set record: {:?}",
            runner.declared_state()
        );
    }
    for target in ["macos", "ios", "web"] {
        runner.set_module_target(target);
        assert_eq!(
            runner.declared_state(),
            vec![("badge".into(), Json::Null)],
            "target={target} must report supported set record"
        );
    }
}

#[test]
fn schedule_alarm_refuses_non_finite_at_beside_duration_and_non_finite_checks() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let unit = b.primitive(TypeKind::Unit);
    let str_ty = b.primitive(TypeKind::String);
    let num_ty = b.primitive(TypeKind::Number);
    let opt_num = b.option(num_ty);
    let opts_ty = b.record(
        "ScheduleAlarmOptions",
        &[
            ("tag", str_ty),
            ("title", str_ty),
            ("at", opt_num),
            ("duration", opt_num),
            ("snooze", opt_num),
        ],
    );
    let src = b.source("scheduleAlarm", &[opts_ty], unit);
    b.module(
        src,
        ("alarms", "@exact/alarms"),
        "scheduleAlarm",
        true,
        false,
        "always",
        "",
        &json!({
            "effect": true,
            "permission": { "name": "alarms", "denied": "NotAllowedError" },
            "checks": [
                { "one": ["at", "duration"], "error": "TypeError" },
                { "after": "at", "error": "TypeError" },
                { "min": { "duration": 1000, "snooze": 1000 }, "error": "TypeError" },
                { "nonEmpty": ["title"], "error": "TypeError" }
            ],
            "list": {
                "state": "alarms",
                "key": "tag",
                "scope": "app",
                "due": {
                    "at": "at",
                    "after": "duration",
                    "into": "at",
                    "as": { "at": { "state": "scheduled" }, "after": { "state": "countdown" } },
                    "fires": { "state": "alerting" }
                }
            }
        })
        .to_string(),
    );
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut runner = Runner::boot(
        b.finish().unwrap(),
        FullGrants,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    runner.set_module_target("ios");
    runner
        .extension_agent(r#"{"op":"prefer","permission":{"alarms":"granted"}}"#)
        .unwrap()
        .1
        .unwrap();
    let row = runner.plan.modules[0].clone();

    // Contract call: non-finite `at` beside `duration` preserves sibling options and refuses `TypeError`.
    let both = Value::record(vec![
        Value::str("two"),
        Value::str("Both"),
        Value::some(Value::Number(f64::INFINITY)),
        Value::some(Value::Number(1000.0)),
        Value::NONE,
    ]);
    let (encoded, non_finite) = runner.args_json_checked(&row, &[both.clone()]);
    assert_eq!(encoded["tag"], json!("two"));
    assert_eq!(encoded["title"], json!("Both"));
    assert_eq!(encoded["duration"], json!(1000.0));
    assert_eq!(non_finite, vec!["at".to_owned()]);
    runner.run_module_effect(&row, &[both], Cause::none());
    assert_eq!(runner.declared_state(), vec![("alarms".into(), json!([]))]);
    assert!(runner
        .journal()
        .any(|l| l.contains("scheduleAlarm: refused: TypeError")));

    // Single non-finite `at`, `duration`, or `snooze` also refuses `TypeError`.
    for (at, duration, snooze) in [
        (
            Value::some(Value::Number(f64::INFINITY)),
            Value::NONE,
            Value::NONE,
        ),
        (
            Value::some(Value::Number(f64::NAN)),
            Value::NONE,
            Value::NONE,
        ),
        (
            Value::NONE,
            Value::some(Value::Number(f64::INFINITY)),
            Value::NONE,
        ),
        (
            Value::NONE,
            Value::some(Value::Number(f64::NAN)),
            Value::NONE,
        ),
        (
            Value::NONE,
            Value::some(Value::Number(1000.0)),
            Value::some(Value::Number(f64::INFINITY)),
        ),
    ] {
        let rec = Value::record(vec![
            Value::str("bad"),
            Value::str("Bad"),
            at,
            duration,
            snooze,
        ]);
        let (json, nf) = runner.args_json_checked(&row, &[rec]);
        assert_eq!(
            runner.effect_refusal(&row, &json, &nf),
            Some(json!({ "error": "TypeError" }))
        );
    }

    // Native data-code call carrying `"exact:nonFinite": ["at"]` refuses `TypeError` on both routes.
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    runner.native_slot().set(Some(Arc::new(move |_, reply| {
        seen.fetch_add(1, Ordering::SeqCst);
        reply.send(Outcome::Response(crate::request::Response {
            status: 200,
            headers: Vec::new(),
            body: b"{}".to_vec(),
        }));
    })));
    let body = json!({
        "extension": "alarms",
        "send": "scheduleAlarm",
        "args": { "tag": "two", "title": "Both", "duration": 1000, "at": null },
        "exact:nonFinite": ["at"]
    });
    assert_eq!(
        dispatch_json(&mut runner, &body),
        json!({ "error": "TypeError" })
    );
    assert_eq!(runner.declared_state(), vec![("alarms".into(), json!([]))]);

    runner.bind_extensions(&["alarms"], &[]);
    assert_eq!(
        dispatch_json(&mut runner, &body),
        json!({ "error": "TypeError" })
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // Valid finite countdown still schedules normally on the substitute.
    runner.bind_extensions(&[], &[]);
    let valid = Value::record(vec![
        Value::str("ok"),
        Value::str("Valid"),
        Value::NONE,
        Value::some(Value::Number(1000.0)),
        Value::NONE,
    ]);
    runner.run_module_effect(&row, &[valid], Cause::none());
    let alarms = runner.declared_state();
    assert_eq!(alarms[0].1.as_array().unwrap().len(), 1);
    assert_eq!(alarms[0].1[0]["state"], json!("countdown"));
}

#[test]
fn show_notification_refuses_non_finite_show_trigger_before_route_and_keeps_options() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let unit = b.primitive(TypeKind::Unit);
    let str_ty = b.primitive(TypeKind::String);
    let opt_str = b.option(str_ty);
    let num_ty = b.primitive(TypeKind::Number);
    let opt_num = b.option(num_ty);
    let opts_ty = b.record(
        "ShowNotificationOptions",
        &[
            ("title", str_ty),
            ("tag", opt_str),
            ("showTrigger", opt_num),
        ],
    );
    let src = b.source("showNotification", &[opts_ty], unit);
    b.module(
        src,
        ("notifications", "@exact/notifications"),
        "showNotification",
        true,
        false,
        "always",
        "",
        &json!({
            "effect": true,
            "unsupported": ["linux"],
            "permission": { "name": "notifications", "denied": "NotAllowedError" },
            "list": {
                "state": "notifications",
                "key": "tag",
                "at": "showTrigger",
                "launch": "notification"
            }
        })
        .to_string(),
    );
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut runner = Runner::boot(
        b.finish().unwrap(),
        FullGrants,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    runner.set_module_target("ios");
    runner
        .extension_agent(r#"{"op":"prefer","permission":{"notifications":"granted"}}"#)
        .unwrap()
        .1
        .unwrap();
    let row = runner.plan.modules[0].clone();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    runner.native_slot().set(Some(Arc::new(move |_, reply| {
        seen.fetch_add(1, Ordering::SeqCst);
        reply.send(Outcome::Response(crate::request::Response {
            status: 200,
            headers: Vec::new(),
            body: b"{}".to_vec(),
        }));
    })));

    for bad in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        let rec = Value::record(vec![
            Value::str("Later"),
            Value::some(Value::str("later")),
            Value::some(Value::Number(bad)),
        ]);
        let (encoded, nf) = runner.args_json_checked(&row, &[rec.clone()]);
        assert_eq!(encoded["title"], json!("Later"));
        assert_eq!(encoded["tag"], json!("later"));
        assert_eq!(nf, vec!["showTrigger".to_owned()]);

        // Substituted route refuses TypeError without listing a notification.
        runner.bind_extensions(&[], &[]);
        runner.run_module_effect(&row, &[rec.clone()], Cause::none());
        assert_eq!(
            runner.declared_state(),
            vec![("notifications".into(), json!([]))]
        );

        // Bound route refuses TypeError before invoking the native handler.
        runner.bind_extensions(&["notifications"], &[]);
        runner.run_module_effect(&row, &[rec], Cause::none());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    // Native data-code call with `"exact:nonFinite": ["showTrigger"]` refuses TypeError on both routes.
    let body = json!({
        "extension": "notifications",
        "send": "showNotification",
        "args": { "title": "Later", "showTrigger": null },
        "exact:nonFinite": ["showTrigger"]
    });
    runner.bind_extensions(&[], &[]);
    assert_eq!(
        dispatch_json(&mut runner, &body),
        json!({ "error": "TypeError" })
    );
    runner.bind_extensions(&["notifications"], &[]);
    assert_eq!(
        dispatch_json(&mut runner, &body),
        json!({ "error": "TypeError" })
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // Unsupported target still returns NotSupportedError before argument checks.
    runner.set_module_target("linux");
    assert_eq!(
        dispatch_json(&mut runner, &body),
        json!({ "error": "NotSupportedError" })
    );

    // Finite showTrigger still posts on substitute and forwards on bound route.
    runner.set_module_target("ios");
    runner.bind_extensions(&[], &[]);
    let ok = Value::record(vec![
        Value::str("Later"),
        Value::some(Value::str("later")),
        Value::some(Value::Number(5000.0)),
    ]);
    runner.run_module_effect(&row, &[ok], Cause::none());
    let listed = runner.declared_state();
    assert_eq!(listed[0].1.as_array().unwrap().len(), 1);
    assert_eq!(listed[0].1[0]["title"], json!("Later"));
}
