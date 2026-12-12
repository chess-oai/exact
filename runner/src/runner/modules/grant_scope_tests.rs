use super::super::provenance::{CallOrigin, Cause};
use crate::{
    Answer, DataError, DataSource, Dispatch, HoldAnswer, Outcome, Reply, Request, Runner, Store,
    Work,
};
use exact_kernel::{Kernel, NodeType};
use exact_plan::{asm::Asm, builder::PlanBuilder, TypeKind, Value};
use serde_json::{json, Value as Json};
use std::sync::{Arc, Mutex};

struct Grants(&'static str);

impl DataSource for Grants {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        unreachable!("the fixture answers nothing")
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Ok(Answer::Now(Value::str("x")))
    }
    fn grants(&self) -> &str {
        self.0
    }
}

#[test]
fn data_code_module_calls_enforce_narrowed_request_grants() {
    let app_grants = "device.camera\nfs.read app:/data/secret\nnet.fetch https://private.api\nauth.passkey example.com\ndevice.notify\n";
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let string = b.primitive(TypeKind::String);
    let specs: [(&str, Json); 5] = [
        ("snap", json!({ "nameGrants": ["device.camera"] })),
        (
            "loadFile",
            json!({ "paths": { "from": { "access": "read" } } }),
        ),
        (
            "fetchJob",
            json!({ "admits": { "requests": { "url": "net.fetch" } } }),
        ),
        (
            "passkey",
            json!({ "nameGrants": { "rp": { "line": "auth.passkey", "matches": "target", "refuse": "SecurityError" } } }),
        ),
        (
            "notify",
            json!({ "effect": true, "nameGrants": ["device.notify"] }),
        ),
    ];
    for (name, sub) in specs {
        let source = b.source(&format!("mix.{name}"), &[], string);
        b.module(
            source,
            ("mix", "@fixture/mix"),
            name,
            true,
            false,
            "never",
            "",
            &sub.to_string(),
        );
    }
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut r = Runner::boot_stored(
        b.finish().unwrap(),
        Grants(app_grants),
        Kernel::with_monospace(),
        vec![],
        Default::default(),
        "/",
    )
    .unwrap();
    let heard: Arc<Mutex<Vec<Json>>> = Default::default();
    let seen = heard.clone();
    r.native_slot()
        .host(Some(Arc::new(move |body: Vec<u8>, reply: Reply| {
            seen.lock()
                .unwrap()
                .push(serde_json::from_slice(&body).unwrap());
            reply.send(super::response(&json!("ok")));
        })));
    r.bind_extensions(&["mix"], &[]);
    let run = |r: &mut Runner<Grants>, name: &str, args: Json, grants: Option<&str>| -> Json {
        let body = json!({ "extension": "mix", "send": name, "args": args });
        let mut req = Request::native(body.to_string().into_bytes());
        req.grants = grants.map(Into::into);
        let outcome = match r.as_person(|r| r.native_work(&req)) {
            Dispatch::Run(Work::Now(work)) => work(),
            Dispatch::Run(Work::Later(work)) => {
                let slot = Arc::new(Mutex::new(None));
                let out = slot.clone();
                work(Reply::new(move |o| *out.lock().unwrap() = Some(o)));
                let settled = slot.lock().unwrap().take().expect("settled");
                settled
            }
            _ => panic!("expected module dispatch"),
        };
        let Outcome::Response(resp) = outcome else {
            panic!("expected response: {outcome:?}");
        };
        serde_json::from_slice(&resp.body).unwrap()
    };
    let cases: [(&str, Json, &str, &str); 5] = [
        ("snap", json!({}), "NotAllowedError", "device.camera"),
        (
            "loadFile",
            json!({ "from": "app:/data/secret/key.txt" }),
            "NotAllowedError",
            "fs.read app:/data/secret",
        ),
        (
            "fetchJob",
            json!({ "requests": [{ "url": "https://private.api/data" }] }),
            "NotAllowedError",
            "net.fetch https://private.api",
        ),
        (
            "passkey",
            json!({ "rp": "example.com" }),
            "SecurityError",
            "auth.passkey example.com",
        ),
        ("notify", json!({}), "NotAllowedError", "device.notify"),
    ];
    for (name, args, error, grant) in cases {
        let denied = run(&mut r, name, args.clone(), Some(""));
        assert_eq!(denied["error"], error, "{name} refused under empty scope");
        assert!(
            heard.lock().unwrap().is_empty(),
            "{name} must not reach the host"
        );
        let allowed = run(&mut r, name, args, Some(grant));
        assert_eq!(allowed, json!("ok"), "{name} allowed under matching scope");
        let forwarded = heard.lock().unwrap().pop().expect("forwarded");
        assert_eq!(
            forwarded["authority"], grant,
            "{name} forwards narrowed authority"
        );
    }
}

/// Start a substituted effect call through `native_work` and capture its settled JSON reply.
fn start_effect(
    r: &mut Runner<Grants>,
    extension: &str,
    send: &str,
    args: Json,
) -> Arc<Mutex<Option<Json>>> {
    let body = json!({ "extension": extension, "send": send, "args": args });
    let req = Request::native(body.to_string().into_bytes());
    let out: Arc<Mutex<Option<Json>>> = Default::default();
    let capture = out.clone();
    match r.as_person(|r| r.native_work(&req)) {
        Dispatch::Run(Work::Now(work)) => {
            if let Outcome::Response(resp) = work() {
                *capture.lock().unwrap() = Some(serde_json::from_slice(&resp.body).unwrap());
            }
        }
        Dispatch::Run(Work::Later(work)) => {
            work(Reply::new(move |outcome| {
                if let Outcome::Response(resp) = outcome {
                    *capture.lock().unwrap() = Some(serde_json::from_slice(&resp.body).unwrap());
                }
            }));
        }
        _ => panic!("expected effect dispatch"),
    }
    out
}

#[test]
fn superseding_mutation_keeps_shared_permission_hold_for_waiting_effect() {
    let perm = json!({
        "name": "photos",
        "status": "status",
        "field": "state",
        "denied": "NotAllowedError",
    });
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let string = b.primitive(TypeKind::String);
    let pick = b.source("photos.pick", &[], string);
    b.module(
        pick,
        ("photos", "@fixture/photos"),
        "pick",
        true,
        false,
        "always",
        "",
        &json!({ "default": "picked", "permission": perm }).to_string(),
    );
    let save = b.source("photos.save", &[], string);
    b.module(
        save,
        ("photos", "@fixture/photos"),
        "save",
        true,
        false,
        "always",
        "",
        &json!({
            "effect": true,
            "permission": perm,
            "write": { "state": "saved", "value": "yes" }
        })
        .to_string(),
    );
    let _idle = b.source("idle", &[], string);
    let opt_string = b.option(string);
    let none = b.constant(&Value::NONE);
    let slot = b.slot("out", opt_string, none);
    let mutation = b.mutation("req", slot, string);
    let pick_name = b.str("photos.pick");
    let idle_name = b.str("idle");
    let mut body = Asm::new();
    body.send(mutation, pick_name, 0);
    let send_pick = b.code(body);
    b.action("send_pick", &[], &[slot], send_pick);
    let mut body = Asm::new();
    body.send(mutation, idle_name, 0);
    let send_idle = b.code(body);
    b.action("send_idle", &[], &[slot], send_idle);
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);

    let mut r = Runner::boot_stored(
        b.finish().unwrap(),
        Grants(""),
        Kernel::with_monospace(),
        vec![],
        Default::default(),
        "/",
    )
    .unwrap();

    // Direction 1: Contract mutation opens the permission hold, effect joins it,
    // and superseding the mutation must not retire the shared ticket.
    r.as_person(|r| r.act("send_pick", vec![]).unwrap());
    let reqs = r.take_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(r.device_holds().len(), 1);
    let ticket = r.device_holds()[0].ticket;
    assert!(matches!(
        r.dispatch_work(reqs[0].request.continuation.unwrap()),
        Dispatch::Held
    ));

    let effect_reply = start_effect(&mut r, "photos", "save", json!({}));
    assert_eq!(r.device_holds().len(), 1, "effect joins existing hold");
    assert_eq!(r.device_holds()[0].ticket, ticket);
    assert!(effect_reply.lock().unwrap().is_none());

    r.as_person(|r| r.act("send_idle", vec![]).unwrap());
    let _ = r.take_requests();
    assert_eq!(
        r.device_holds().len(),
        1,
        "shared hold stays live while effect waits"
    );
    assert_eq!(r.device_holds()[0].ticket, ticket);

    r.answer_hold(ticket, &HoldAnswer::Choice("allow".into()))
        .unwrap();
    assert_eq!(effect_reply.lock().unwrap().as_ref(), Some(&Json::Null));
    assert!(r.device_holds().is_empty());

    // Direction 2: effect opens the permission hold first, Contract mutation joins it,
    // and superseding the mutation still keeps the shared hold alive.
    r.set_permission("photos", "prompt");
    let effect_reply = start_effect(&mut r, "photos", "save", json!({}));
    assert_eq!(r.device_holds().len(), 1);
    let ticket2 = r.device_holds()[0].ticket;

    r.as_person(|r| r.act("send_pick", vec![]).unwrap());
    let reqs = r.take_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(
        r.device_holds().len(),
        1,
        "mutation joins effect's existing hold"
    );
    assert_eq!(r.device_holds()[0].ticket, ticket2);

    r.as_person(|r| r.act("send_idle", vec![]).unwrap());
    let _ = r.take_requests();
    assert_eq!(r.device_holds().len(), 1);
    assert_eq!(r.device_holds()[0].ticket, ticket2);

    // Dismissing a shared hold fails both the waiting effect and any waiting mutation.
    r.as_person(|r| r.act("send_pick", vec![]).unwrap());
    let reqs = r.take_requests();
    assert_eq!(reqs.len(), 1);
    assert!(matches!(
        r.dispatch_work(reqs[0].request.continuation.unwrap()),
        Dispatch::Held
    ));
    r.answer_hold(ticket2, &HoldAnswer::Choice("cancel".into()))
        .unwrap();
    assert_eq!(
        effect_reply.lock().unwrap().as_ref(),
        Some(&json!({ "error": "NotAllowedError" }))
    );
    assert_eq!(
        r.release_work().len(),
        1,
        "shared mutation waiter also fails on cancel"
    );
    assert!(r.device_holds().is_empty());
}

#[test]
fn effect_permission_ticket_applies_declared_choices_and_asks() {
    let perm = json!({
        "name": "photos",
        "status": "status",
        "field": "state",
        "denied": "NotAllowedError",
        "grants": ["device.photos-add", "device.photos"],
        "allow": {
            "access": {
                "device.photos-add": "add-only",
                "device.photos": "full"
            }
        },
        "choices": {
            "limited": { "access": "limited" }
        }
    });
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let string = b.primitive(TypeKind::String);
    let status = b.source("photos.status", &[], string);
    b.module(
        status,
        ("photos", "@fixture/photos"),
        "status",
        false,
        false,
        "never",
        "",
        &json!({
            "default": { "state": "prompt", "access": "none" },
            "permission": perm
        })
        .to_string(),
    );
    let add = b.source("photos.add", &[], string);
    b.module(
        add,
        ("photos", "@fixture/photos"),
        "add",
        true,
        false,
        "always",
        "",
        &json!({
            "effect": true,
            "permission": perm,
            "asks": ["device.photos-add", "device.photos"],
            "write": { "state": "added", "value": true }
        })
        .to_string(),
    );
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);

    let mut r = Runner::boot_stored(
        b.finish().unwrap(),
        Grants("device.photos-add\ndevice.photos\n"),
        Kernel::with_monospace(),
        vec![],
        Default::default(),
        "/",
    )
    .unwrap();
    let status_row = r.plan.modules[0].clone();

    // Answering an effect's permission ticket with a declared choice (`limited`)
    // grants the permission, applies the choice's status fields, and settles the effect.
    let reply = start_effect(&mut r, "photos", "add", json!({}));
    assert_eq!(r.device_holds().len(), 1);
    let ticket = r.device_holds()[0].ticket;
    assert!(
        r.device_holds()[0].choices.iter().any(|c| c == "limited"),
        "effect ticket exposes declared choice `limited`"
    );
    r.answer_hold(ticket, &HoldAnswer::Choice("limited".into()))
        .unwrap();
    let status_answer = |r: &Runner<Grants>| match r.decide(&status_row, false, &json!({})) {
        super::Decision::Now(v) => v,
        _ => panic!("expected status answer"),
    };
    assert_eq!(r.permission_state("photos"), "granted");
    assert_eq!(
        status_answer(&r),
        json!({ "state": "granted", "access": "limited" })
    );
    assert_eq!(reply.lock().unwrap().as_ref(), Some(&Json::Null));

    // Answering an effect's permission ticket with `allow` applies `asks` via
    // `set_permission_asked`, granting the narrowest declared grant line.
    r.set_permission("photos", "prompt");
    let reply = start_effect(&mut r, "photos", "add", json!({}));
    let ticket = r.device_holds()[0].ticket;
    r.answer_hold(ticket, &HoldAnswer::Choice("allow".into()))
        .unwrap();
    assert_eq!(
        status_answer(&r),
        json!({ "state": "granted", "access": "add-only" })
    );
    assert_eq!(reply.lock().unwrap().as_ref(), Some(&Json::Null));
}

#[test]
fn value_grants_dotted_list_prefix_and_asks_with_object_value_grants() {
    let perm = json!({
        "name": "local-network",
        "status": "status",
        "field": "state",
        "denied": "NotAllowedError",
    });
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let string = b.primitive(TypeKind::String);
    let specs: [(&str, Json); 4] = [
        (
            "pay",
            json!({
                "implementation": true,
                "permission": perm,
                "nameGrants": {
                    "request.methodData[].data.merchantIdentifier": {
                        "line": "payment.apple-pay",
                        "matches": "target",
                        "refuse": "SecurityError",
                        "when": { "supportedMethods": "https://apple.com/apple-pay" }
                    }
                }
            }),
        ),
        (
            "browse",
            json!({
                "implementation": true,
                "permission": perm,
                "nameGrants": {
                    "service.type": {
                        "line": "net.dns-sd",
                        "matches": "target",
                        "refuse": "SecurityError"
                    }
                }
            }),
        ),
        (
            "passkey",
            json!({
                "implementation": true,
                "permission": perm,
                "nameGrants": {
                    "rpId": {
                        "line": "auth.passkey",
                        "matches": "target",
                        "omitted": "page",
                        "refuse": "SecurityError"
                    }
                }
            }),
        ),
        (
            "media",
            json!({
                "implementation": true,
                "permission": perm,
                "nameGrants": {
                    "audio": "device.microphone",
                    "video": "device.camera"
                }
            }),
        ),
    ];
    for (name, sub) in specs {
        let source = b.source(&format!("admit.{name}"), &[], string);
        b.module(
            source,
            ("admit", "@fixture/admit"),
            name,
            true,
            false,
            "always",
            "",
            &sub.to_string(),
        );
    }
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);

    let grants = "payment.apple-pay merchant.good\nnet.dns-sd _http._tcp\nauth.passkey example.com\ndevice.microphone\n";
    let mut r = Runner::boot_stored(
        b.finish().unwrap(),
        Grants(grants),
        Kernel::with_monospace(),
        vec![],
        Default::default(),
        "/",
    )
    .unwrap();
    r.set_module_target("web");
    r.set_page_host("example.com");
    let rows = r.plan.modules.clone();
    let app = super::Cause::person();

    // 1. Dotted prefix before `[].` is resolved via `within` (object or JSON string)
    // and enforced before any permission prompt.
    let bad_pay = json!({
        "request": {
            "methodData": [{
                "supportedMethods": "https://apple.com/apple-pay",
                "data": { "merchantIdentifier": "merchant.bad" }
            }]
        }
    });
    let good_pay = json!({
        "request": {
            "methodData": [{
                "supportedMethods": "https://apple.com/apple-pay",
                "data": "{\"merchantIdentifier\":\"merchant.good\"}"
            }]
        }
    });
    let bad_json_str = json!({
        "request": "{\"methodData\":[{\"supportedMethods\":\"https://apple.com/apple-pay\",\"data\":{\"merchantIdentifier\":\"merchant.bad\"}}]}"
    });
    let other_method = json!({
        "request": {
            "methodData": [{ "supportedMethods": "basic-card" }]
        }
    });
    assert!(matches!(
        r.admitted(&rows[0], &bad_pay, app, true, None),
        super::Decision::Now(ref v) if v["error"] == "SecurityError"
    ));
    assert!(matches!(
        r.admitted(&rows[0], &bad_json_str, app, true, None),
        super::Decision::Now(ref v) if v["error"] == "SecurityError"
    ));
    assert!(matches!(
        r.admitted(&rows[0], &good_pay, app, true, None),
        super::Decision::Hold(super::Waits::Permission)
    ));
    assert!(matches!(
        r.admitted(&rows[0], &other_method, app, true, None),
        super::Decision::Hold(super::Waits::Permission)
    ));

    // 2. Nested object value-grant path and omitted web `page` path both prompt
    // instead of turning into TypeError (Substitute) or bypassing prompts (Agent).
    let bad_browse = json!({ "service": { "type": "_bad._tcp" } });
    let good_browse = json!({ "service": { "type": "_http._tcp" } });
    assert!(matches!(
        r.admitted(&rows[1], &bad_browse, app, true, None),
        super::Decision::Now(ref v) if v["error"] == "SecurityError"
    ));
    assert!(matches!(
        r.admitted(&rows[1], &good_browse, app, true, None),
        super::Decision::Hold(super::Waits::Permission)
    ));
    assert!(matches!(
        r.admitted(&rows[2], &json!({}), app, true, None),
        super::Decision::Hold(super::Waits::Permission)
    ));
    // Per-argument string grants still suppress prompts when no argument is given.
    assert!(matches!(
        r.admitted(&rows[3], &json!({ "audio": false, "video": false }), app, true, None),
        super::Decision::Now(ref v) if v["error"] == "TypeError"
    ));

    // Same under Route::Agent: object value grants hold for permission; per-argument false forwards.
    r.extensions.agent.insert("admit".into());
    assert!(matches!(
        r.admitted(&rows[0], &good_pay, app, true, None),
        super::Decision::Hold(super::Waits::Permission)
    ));
    assert!(matches!(
        r.admitted(&rows[1], &good_browse, app, true, None),
        super::Decision::Hold(super::Waits::Permission)
    ));
    assert!(matches!(
        r.admitted(&rows[2], &json!({}), app, true, None),
        super::Decision::Hold(super::Waits::Permission)
    ));
    assert!(matches!(
        r.admitted(
            &rows[3],
            &json!({ "audio": false, "video": false }),
            app,
            true,
            None
        ),
        super::Decision::Forward
    ));
}

#[test]
fn effect_person_required_resolves_permission_through_substitute_for() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let string = b.primitive(TypeKind::String);
    let by_src = b.source("eff.by", &[], string);
    b.module(
        by_src,
        ("eff", "@fixture/eff"),
        "by",
        true,
        false,
        "always",
        "",
        &json!({
            "effect": true,
            "permissionBy": {
                "mode": {
                    "name": "camera",
                    "initial": "prompt",
                    "denied": "NotAllowedError"
                }
            },
            "write": { "state": "done", "value": "yes" }
        })
        .to_string(),
    );
    let req_src = b.source("eff.req", &[], string);
    b.module(
        req_src,
        ("eff", "@fixture/eff"),
        "req",
        true,
        false,
        "always",
        "",
        &json!({
            "effect": true,
            "permission": {
                "name": "outer",
                "initial": "granted",
                "denied": "NotAllowedError",
                "requires": {
                    "macos": ["inner"]
                }
            },
            "permissionList": [{
                "name": "inner",
                "initial": "prompt",
                "denied": "NotAllowedError"
            }],
            "write": { "state": "done", "value": "yes" }
        })
        .to_string(),
    );
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);

    let mut r = Runner::boot_stored(
        b.finish().unwrap(),
        Grants(""),
        Kernel::with_monospace(),
        vec![],
        Default::default(),
        "/",
    )
    .unwrap();
    r.set_module_target("macos");

    for (send, args, key) in [
        ("by", json!({ "mode": true }), "eff.by"),
        ("req", json!({}), "eff.req"),
    ] {
        for (origin_name, cause) in [
            ("tool", Cause::raised(CallOrigin::Tool)),
            ("wake", Cause::wake(1)),
        ] {
            r.journal.clear();
            let req = Request::native(
                json!({ "extension": "eff", "send": send, "args": args })
                    .to_string()
                    .into_bytes(),
            );
            let Dispatch::Run(Work::Now(work)) = r.as_cause(cause, |r| r.native_work(&req)) else {
                panic!("{key} under {origin_name} must refuse immediately without holding");
            };
            let Outcome::Response(resp) = work() else {
                panic!("expected response");
            };
            let ans: Json = serde_json::from_slice(&resp.body).unwrap();
            assert_eq!(ans["error"], "NotAllowedError", "{key} under {origin_name}");
            assert!(
                r.device_holds().is_empty(),
                "{key} under {origin_name} must open no permission hold"
            );
            assert!(
                r.journal.iter().any(|l| {
                    l.contains(&format!(
                        "{key}: refused, person-required ({origin_name} origin)"
                    ))
                }),
                "{key} under {origin_name} journal: {:?}",
                r.journal
            );
        }
    }

    // Positive control: person/app origin opens a permission hold for the resolved permission.
    let reply = start_effect(&mut r, "eff", "by", json!({ "mode": true }));
    assert!(reply.lock().unwrap().is_none());
    assert_eq!(r.device_holds().len(), 1);
}

#[test]
fn effect_admission_enforces_member_of_person_origin_and_members_refused() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let string = b.primitive(TypeKind::String);
    let member_src = b.source("eff.sub", &[], string);
    b.module(
        member_src,
        ("eff", "@fixture/eff"),
        "sub",
        true,
        false,
        "never",
        "",
        &json!({ "effect": true, "memberOf": "owner.call" }).to_string(),
    );
    let person_src = b.source("eff.presence", &[], string);
    b.module(
        person_src,
        ("eff", "@fixture/eff"),
        "presence",
        true,
        false,
        "never",
        "",
        &json!({
            "effect": true,
            "origin": "person",
            "write": { "state": "ok", "value": "yes" }
        })
        .to_string(),
    );
    let owner_src = b.source("eff.owner", &[], string);
    b.module(
        owner_src,
        ("eff", "@fixture/eff"),
        "owner",
        true,
        false,
        "never",
        "",
        &json!({
            "effect": true,
            "takes": ["title"],
            "write": { "state": "ok", "value": "yes" }
        })
        .to_string(),
    );
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);

    let mut r = Runner::boot_stored(
        b.finish().unwrap(),
        Grants(""),
        Kernel::with_monospace(),
        vec![],
        Default::default(),
        "/",
    )
    .unwrap();

    // 1. `memberOf` refuses direct calls with NotSupportedError naming the owner.
    let member_ans = start_effect(&mut r, "eff", "sub", json!({}))
        .lock()
        .unwrap()
        .take()
        .unwrap();
    assert_eq!(member_ans["error"], "NotSupportedError");
    assert!(member_ans["message"]
        .as_str()
        .unwrap_or("")
        .contains("owner.call"));

    // 2. `"origin": "person"` refuses tool/wake origins with PERMISSION_DENIED and admits app.
    for cause in [Cause::raised(CallOrigin::Tool), Cause::wake(1)] {
        let req = Request::native(
            json!({ "extension": "eff", "send": "presence", "args": {} })
                .to_string()
                .into_bytes(),
        );
        let Dispatch::Run(Work::Now(work)) = r.as_cause(cause, |r| r.native_work(&req)) else {
            panic!("person effect must refuse immediately");
        };
        let Outcome::Response(resp) = work() else {
            panic!("expected response");
        };
        let ans: Json = serde_json::from_slice(&resp.body).unwrap();
        assert_eq!(ans["error"], "PERMISSION_DENIED");
        assert_eq!(ans["message"], "person-required");
    }
    let person_ok = start_effect(&mut r, "eff", "presence", json!({}))
        .lock()
        .unwrap()
        .take()
        .unwrap();
    assert!(person_ok.get("error").is_none());

    // 3. `members_refused` rejects unknown options and `mediation: "silent"`, while admitting valid args.
    let bad_opt = start_effect(&mut r, "eff", "owner", json!({ "title": "hi", "bogus": 1 }))
        .lock()
        .unwrap()
        .take()
        .unwrap();
    assert_eq!(bad_opt["error"], "NotSupportedError");
    assert!(bad_opt["message"]
        .as_str()
        .unwrap_or("")
        .contains("`bogus`"));
    let silent = start_effect(&mut r, "eff", "owner", json!({ "mediation": "silent" }))
        .lock()
        .unwrap()
        .take()
        .unwrap();
    assert_eq!(silent["error"], "NotSupportedError");
    let owner_ok = start_effect(&mut r, "eff", "owner", json!({ "title": "hi" }))
        .lock()
        .unwrap()
        .take()
        .unwrap();
    assert!(owner_ok.get("error").is_none());
}

#[test]
fn scalar_input_origin_checks_grants_before_input_evidence() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let string = b.primitive(TypeKind::String);
    let src = b.source("clip.read", &[], string);
    b.module(
        src,
        ("clip", "@fixture/clip"),
        "read",
        true,
        false,
        "never",
        "",
        &json!({
            "origin": "input",
            "nameGrants": ["clipboard.read"]
        })
        .to_string(),
    );
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let plan = b.finish().unwrap();

    // Without the grant and without input evidence, grants are checked first (LLP 1133.002 D14).
    let mut r = Runner::boot_stored(
        plan.clone(),
        Grants(""),
        Kernel::with_monospace(),
        vec![],
        Default::default(),
        "/",
    )
    .unwrap();
    let row = r.plan.modules[0].clone();
    let err = r.admit(&row, &json!({}), Cause::boot()).unwrap_err();
    assert!(
        err.starts_with("grant-missing"),
        "expected grant-missing before person-required, got: {err}"
    );
    let decision = r.admitted(&row, &json!({}), Cause::boot(), true, None);
    assert!(
        matches!(decision, super::Decision::Now(ref v) if v["error"] == "NotAllowedError" && v.get("message").is_none()),
        "expected plain NotAllowedError on missing grant"
    );

    // With the grant and without input evidence, the origin check refuses as person-required.
    let mut granted = Runner::boot_stored(
        plan,
        Grants("clipboard.read\n"),
        Kernel::with_monospace(),
        vec![],
        Default::default(),
        "/",
    )
    .unwrap();
    let row = granted.plan.modules[0].clone();
    let err = granted.admit(&row, &json!({}), Cause::boot()).unwrap_err();
    assert!(
        err.starts_with("person-required"),
        "expected person-required once granted, got: {err}"
    );

    // With the grant and window input evidence, admission succeeds.
    let win = granted.as_person(|r| {
        r.note_input(&crate::Event::Press);
        r.cause()
    });
    assert!(granted.admit(&row, &json!({}), win).is_ok());
}

#[test]
fn unlisted_row_malformed_or_non_object_settings_refused_at_boot() {
    for bad in ["{not-json", "[]", "null", "42", ""] {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let string = b.primitive(TypeKind::String);
        let src = b.source("ext.read", &[], string);
        b.module(
            src,
            ("ext", "@fixture/ext"),
            "read",
            false,
            false,
            "never",
            "",
            bad,
        );
        b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
        let res = Runner::boot_stored(
            b.finish().unwrap(),
            Grants(""),
            Kernel::with_monospace(),
            vec![],
            Default::default(),
            "/",
        );
        assert!(
            matches!(res, Err(crate::RunnerError::InvalidModuleSettings { .. })),
            "expected InvalidModuleSettings for {bad:?}"
        );
    }
}

#[test]
fn held_stops_effect_settles_after_held_calls_on_permission_grant() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let string = b.primitive(TypeKind::String);
    let opt_string = b.option(string);
    let record_ty = b.record("NfcResult", &[("error", opt_string)]);
    let write_src = b.source("nfc.write", &[], record_ty);
    let abort_src = b.source("nfc.abortWrite", &[], string);
    let arrival = json!({
        "field": "tag",
        "from": "tags",
        "scan": "scan",
        "write": "write",
        "lock": "lock",
        "reading": "reading",
        "readingerror": "readingerror"
    });
    let perm = json!({ "name": "nfc", "denied": "NotAllowedError", "asks": true });
    let write_sub = json!({
        "permission": perm,
        "arrival": arrival,
        "stopped": { "error": "AbortError" }
    });
    let abort_sub = json!({
        "effect": true,
        "permission": { "name": "nfc", "denied": "NotAllowedError", "asks": true },
        "stops": ["write"]
    });
    b.module(
        write_src,
        ("nfc", "@fixture/nfc"),
        "write",
        true,
        false,
        "always",
        "",
        &write_sub.to_string(),
    );
    b.module(
        abort_src,
        ("nfc", "@fixture/nfc"),
        "abortWrite",
        true,
        false,
        "always",
        "",
        &abort_sub.to_string(),
    );
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);

    let mut r = Runner::boot_stored(
        b.finish().unwrap(),
        Grants(""),
        Kernel::with_monospace(),
        vec![],
        Default::default(),
        "/",
    )
    .unwrap();
    // Hold a write and an abortWrite effect on the same `nfc` permission.
    let write_req = Request::native(
        json!({
            "extension": "nfc",
            "send": "write",
            "args": { "message": { "records": [{ "recordType": "text", "data": "hi" }] } }
        })
        .to_string()
        .into_bytes(),
    );
    let abort_req = Request::native(
        json!({
            "extension": "nfc",
            "send": "abortWrite",
            "args": {}
        })
        .to_string()
        .into_bytes(),
    );
    let write_reply: Arc<Mutex<Option<Outcome>>> = Default::default();
    let abort_reply: Arc<Mutex<Option<Outcome>>> = Default::default();
    r.as_person(|r| {
        r.note_input(&crate::Event::Press);
        let Some(Dispatch::Run(Work::Later(work))) = r.module_call(&write_req) else {
            panic!("expected nfc.write to be held on permission");
        };
        let slot = write_reply.clone();
        work(Reply::new(move |o| *slot.lock().unwrap() = Some(o)));
        let Some(Dispatch::Run(Work::Later(work))) = r.module_call(&abort_req) else {
            panic!("expected nfc.abortWrite to be held on permission");
        };
        let slot = abort_reply.clone();
        work(Reply::new(move |o| *slot.lock().unwrap() = Some(o)));
    });
    assert_eq!(r.extensions.held.len(), 1);
    assert!(write_reply.lock().unwrap().is_none());
    assert!(abort_reply.lock().unwrap().is_none());

    r.set_permission_as("nfc", "granted", "allow");
    // Held calls settle before held effects: `nfc.write` claims its arrival hold
    // and the held `abortWrite` immediately stops it with `AbortError`.
    assert!(
        r.extensions.held.is_empty(),
        "held write must be aborted by held stops effect on permission grant"
    );
    let outcome = write_reply
        .lock()
        .unwrap()
        .take()
        .expect("nfc.write must have received its AbortError reply");
    let Outcome::Response(resp) = outcome else {
        panic!("expected Response outcome, got {outcome:?}");
    };
    let parsed: Json = serde_json::from_slice(&resp.body).unwrap();
    assert_eq!(parsed, json!({ "error": "AbortError" }));
    assert!(abort_reply.lock().unwrap().is_some());
    let log: Vec<&str> = r.journal().collect();
    assert!(
        log.iter()
            .any(|l| l.contains("nfc.write: stopped by abortWrite")),
        "expected abort log, got: {log:?}"
    );
}
