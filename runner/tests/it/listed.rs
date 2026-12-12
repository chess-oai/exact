//! Table 2: the listed-row reader across every app's module settings keys and every row fact.
use exact_kernel::Kernel;
use exact_plan::{builder::PlanBuilder, Plan, TypeKind, Value};
use exact_runner::runner::read_listed;
use exact_runner::RunnerError::InvalidModuleSettings;
use exact_runner::{Answer, DataError, DataSource, Request, Runner, RunnerError, Store};
use serde_json::{json, Value as Json};
use std::{collections::BTreeMap, path::Path};

struct Later;
impl DataSource for Later {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::str("ok"))
    }
    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Ok(Answer::Later(Request::native(b"{}".to_vec())))
    }
}

fn boot(plan: Plan) -> Result<Runner<Box<dyn DataSource>>, RunnerError> {
    let k = Kernel::with_monospace();
    Runner::boot(plan, super::boxed(Later), k, Default::default(), "/")
}

fn scan(p: &Path) -> BTreeMap<String, Json> {
    let plan = contract::compile_path(p).unwrap_or_else(|e| panic!("{p:?}: {e}"));
    let mut m = BTreeMap::new();
    for (i, row) in plan.modules.iter().enumerate() {
        assert_eq!(read_listed(&plan, i), Ok(None), "{p:?} row {i}");
        let v: Json = serde_json::from_str(plan.str(row.substitute)).unwrap();
        for (k, val) in v.as_object().unwrap() {
            m.entry(k.clone()).or_insert_with(|| val.clone());
        }
    }
    boot(plan).unwrap_or_else(|e| panic!("{p:?}: {e:?}"));
    m
}

#[test]
fn reader_over_every_app_key_and_row_fact() {
    let apps = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps");
    let mut paths: Vec<_> = std::fs::read_dir(&apps)
        .unwrap()
        .filter_map(|e| Some(e.ok()?.path().join("app.contract")).filter(|p| p.exists()))
        .collect();
    paths.sort();
    assert!(paths.len() > 10);
    let mut keys = BTreeMap::new();
    std::thread::scope(|s| {
        let runs: Vec<_> = paths.iter().map(|p| s.spawn(move || scan(p))).collect();
        for r in runs {
            keys.extend(r.join().unwrap());
        }
    });
    let ok = "origin nameGrants grants unsupported implementationTargets implementationOverrides owner from";
    let base = contract::compile("component App\n  view\n    text \"x\"\n").unwrap();
    let make = |req: &str, sync: &str, sub: &str, ex: Option<(&str, &str, &str)>| {
        let mut b = PlanBuilder::from_plan(base.clone());
        let s = b.primitive(TypeKind::String);
        let id = b.source("listed.get", &[], s);
        let ext = ("listed", "@fixture/listed");
        b.module(id, ext, "get", true, false, req, sync, sub);
        if let Some((e, p, es)) = ex {
            let id2 = b.source("other.row", &[], s);
            b.module(id2, (e, p), "other", false, false, "never", "", es);
        }
        b.finish().unwrap()
    };
    let refuse = |l: &str, plan: Plan, n: &str| {
        let msg = read_listed(&plan, 0).expect_err(l);
        assert!(msg.contains(n), "{l}: `{msg}` lacks `{n}`");
        assert!(matches!(boot(plan), Err(InvalidModuleSettings { .. })));
    };
    let mut tried = 0;
    for (k, v) in &keys {
        if !ok.split(' ').any(|a| a == k) {
            let sub = json!({"origin": {"input": ["window"]}, k: v}).to_string();
            refuse(k, make("never", "", &sub, None), k);
            tried += 1;
        }
    }
    eprintln!("listed reader keys tried: {tried}");
    assert!(tried > 40);
    let win = r#"{"origin":{"input":["window"]}}"#;
    refuse("sync", make("never", "getSync", win, None), "sync");
    refuse("req always", make("always", "", win, None), "request");
    refuse("req prompt", make("when-prompt", "", win, None), "request");
    let (e1, p1) = ("listed", "@fixture/listed");
    for (e, p, s) in [
        (e1, p1, r#"{"from":"get"}"#),
        (e1, p1, r#"{"a":{"b":["get"]}}"#),
        ("other", "@fixture/other", r#"{"from":"listed.get"}"#),
    ] {
        refuse(s, make("never", "", win, Some((e, p, s))), "get");
    }
    let ng = r#"{"origin":{"input":["window"]},"nameGrants":{}}"#;
    refuse("nameGrants", make("never", "", ng, None), "nameGrants");
    for (sub, n) in [
        (r#"{"origin":{"input":["window"]},"effect":true}"#, "effect"),
        (r#"{"origin":{"input":["window"],"is":"app"}}"#, "is"),
        (r#"{"origin":{"input":[]}}"#, "empty"),
        (r#"{"origin":{"input":["window","window"]}}"#, "window"),
        (r#"{"origin":{"input":["mouse"]}}"#, "mouse"),
        (r#"{"origin":{"input":["window"]},"from":"other"}"#, "from"),
        (r#"{"origin":{"input":["window"]"#, "JSON"),
        (r#"["window"]"#, "object"),
    ] {
        refuse(n, make("never", "", sub, None), n);
    }
    let full = r#"{"origin":{"input":["window","shortcut","pointer"]},"nameGrants":["clipboard.read"],"grants":["clipboard.read"],"unsupported":["web"],"implementationTargets":["macos"],"implementationOverrides":["linux"],"owner":"@fixture/listed/mac","from":"get"}"#;
    let plain = make("never", "", full, None);
    assert_eq!(read_listed(&plain, 0).unwrap().map(|k| k.bits()), Some(7));
    assert!(boot(plain).is_ok());

    // Live sources admit valid `"raises"` registration metadata; non-live/send or malformed `"raises"` is refused.
    let make_live = |send: bool, live: bool, sub: &str| {
        let mut b = PlanBuilder::from_plan(base.clone());
        let s = b.primitive(TypeKind::String);
        let id = b.source("listed.watch", &[], s);
        b.module(id, (e1, p1), "watch", send, live, "never", "", sub);
        b.finish().unwrap()
    };
    let good_raises = r#"{"origin":{"input":["window","shortcut"]},"nameGrants":["device.global-pointer"],"raises":{"events":["globalpointerdown","globalpointerup"],"installed":"listening"}}"#;
    let live_plan = make_live(false, true, good_raises);
    assert_eq!(
        read_listed(&live_plan, 0).unwrap().map(|k| k.bits()),
        Some(3)
    );
    assert!(boot(live_plan).is_ok());
    refuse(
        "raises on non-live source",
        make_live(false, false, good_raises),
        "raises",
    );
    refuse(
        "raises on send",
        make_live(true, true, good_raises),
        "raises",
    );
    for (label, bad) in [
        (
            "empty events",
            r#"{"origin":{"input":["window"]},"raises":{"events":[],"installed":"listening"}}"#,
        ),
        (
            "duplicate events",
            r#"{"origin":{"input":["window"]},"raises":{"events":["a","a"],"installed":"listening"}}"#,
        ),
        (
            "empty installed",
            r#"{"origin":{"input":["window"]},"raises":{"events":["a"],"installed":""}}"#,
        ),
        (
            "extra key",
            r#"{"origin":{"input":["window"]},"raises":{"events":["a"],"installed":"listening","extra":true}}"#,
        ),
    ] {
        refuse(label, make_live(false, true, bad), "raises");
    }

    // A sibling sync alias or duplicate physical extension.declared name is refused.
    let mut b = PlanBuilder::from_plan(base.clone());
    let s = b.primitive(TypeKind::String);
    let (id1, id2) = (b.source("listed.get", &[], s), b.source("listed.s", &[], s));
    b.module(id1, (e1, p1), "get", false, false, "never", "", win);
    b.module(id2, (e1, p1), "other", false, false, "never", "get", "{}");
    refuse("sibling sync", b.finish().unwrap(), "sync");
    let mut b = PlanBuilder::from_plan(base.clone());
    let s = b.primitive(TypeKind::String);
    let (id1, id2) = (b.source("listed.a", &[], s), b.source("listed.b", &[], s));
    b.module(id1, (e1, p1), "get", false, false, "never", "", win);
    let own = r#"{"owner":"other"}"#;
    b.module(id2, (e1, p1), "get", false, false, "never", "", own);
    refuse("same physical key", b.finish().unwrap(), "key");

    // A built-in source name or duplicate source name across distinct SourcesIds is refused.
    for builtin in ["exactViewport", "exactGeometry", "startActivity"] {
        let mut b = PlanBuilder::from_plan(base.clone());
        let s = b.primitive(TypeKind::String);
        let id = b.source(builtin, &[], s);
        b.module(id, (e1, p1), "get", false, false, "never", "", win);
        refuse(builtin, b.finish().unwrap(), builtin);
    }
    let mut b = PlanBuilder::from_plan(base.clone());
    let s = b.primitive(TypeKind::String);
    let (id1, id2) = (b.source("shared", &[], s), b.source("shared", &[], s));
    b.module(
        id1,
        ("a", "@fixture/a"),
        "first",
        false,
        false,
        "never",
        "",
        "{}",
    );
    b.module(id2, (e1, p1), "get", false, false, "never", "", win);
    let dup = b.finish().unwrap();
    assert!(read_listed(&dup, 1).unwrap_err().contains("shared"));
    assert!(matches!(boot(dup), Err(InvalidModuleSettings { .. })));

    // A malformed sibling after a valid listed row is blamed under its own module name.
    let mut b = PlanBuilder::from_plan(base.clone());
    let s = b.primitive(TypeKind::String);
    let (id1, id2) = (
        b.source("listed.get", &[], s),
        b.source("other.bad", &[], s),
    );
    b.module(id1, (e1, p1), "get", false, false, "never", "", win);
    b.module(
        id2,
        ("other", "@fixture/other"),
        "bad",
        false,
        false,
        "never",
        "",
        "[]",
    );
    match boot(b.finish().unwrap()) {
        Err(InvalidModuleSettings { module, reason }) => {
            assert_eq!(
                module, "@fixture/other.bad",
                "wrong module blamed: {reason}"
            );
        }
        Err(e) => panic!("expected InvalidModuleSettings, got {e:?}"),
        Ok(_) => panic!("expected InvalidModuleSettings, got Ok"),
    }

    // Declared names colliding with runner protocol or reserved key delimiters are refused.
    for reserved in ["exact:listed", "exact:other", "bad#owner", ""] {
        let mut b = PlanBuilder::from_plan(base.clone());
        let s = b.primitive(TypeKind::String);
        let id = b.source("listed.proto", &[], s);
        b.module(id, (e1, p1), reserved, true, false, "never", "", win);
        if reserved == "exact:listed" {
            let id2 = b.source("listed.items", &[], s);
            let runner_list = r#"{"runner":true,"list":{"state":"items","key":"id"}}"#;
            b.module(
                id2,
                (e1, p1),
                "items",
                true,
                false,
                "never",
                "",
                runner_list,
            );
        }
        refuse(reserved, b.finish().unwrap(), "reserved");
    }

    // Runner-constructed implicit sibling names and agent-broadcast siblings are refused.
    for (decl, sibling) in [
        ("icons", r#"{"appIcon":"status"}"#),
        ("icons", r#"{"appIcon":"set"}"#),
        ("pinSupported", r#"{"shortcuts":"pin"}"#),
        ("devices", r#"{"devices":{"record":["id"]}}"#),
        ("devices", r#"{"device":{"role":"remembered"}}"#),
        (
            "tags",
            r#"{"arrival":{"field":"f","scan":"s","write":"w","lock":"l"}}"#,
        ),
        ("get", r#"{"agent":{"get":"string"}}"#),
        ("get", r#"{"implementation":true}"#),
    ] {
        let mut b = PlanBuilder::from_plan(base.clone());
        let s = b.primitive(TypeKind::String);
        let (id1, id2) = (b.source("listed.a", &[], s), b.source("listed.b", &[], s));
        b.module(id1, (e1, p1), decl, false, false, "never", "", win);
        b.module(id2, (e1, p1), "other", false, false, "never", "", sibling);
        refuse(sibling, b.finish().unwrap(), decl);
    }

    // A listed row sharing an extension with a module view is refused.
    let mut b = PlanBuilder::from_plan(base.clone());
    let s = b.primitive(TypeKind::String);
    let id = b.source("listed.v", &[], s);
    b.module(id, (e1, p1), "get", false, false, "never", "", win);
    let mut with_view = b.finish().unwrap();
    with_view.add_view("listed-box", (e1, p1), false, &[], "{}");
    refuse("module view", with_view, "view");
}

#[test]
fn compiler_refuses_listed_origin_smuggled_in_substitute() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "exact-listed-smuggle-{}-{nanos}",
        std::process::id()
    ));
    let pkg = root.join("node_modules/@scratch/listed");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.json"),
        r#"{"name":"@scratch/listed","version":"1.0.0","exports":{".":"./exact.json"}}"#,
    )
    .unwrap();
    let app = root.join("app.contract");
    std::fs::write(
        &app,
        "use peek from \"@scratch/listed\"\ncomponent App\n  resource r = peek() as shape string\n  view\n    text r\n",
    )
    .unwrap();
    let name_errs: Vec<_> = [
        r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","substitute":{"origin":{"input":["window"]}}}]}"#,
        r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"is":"app","whenAny":[],"input":["window"]}}]}"#,
        r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","options":{"flag":"option<bool>"},"origin":{"is":"app","whenAny":["flag"],"input":["window"]}}]}"#,
        r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","substitute":{"origin":{"is":"app","whenAny":[],"input":["window"]}}}]}"#,
    ]
    .into_iter()
    .map(|manifest| {
        std::fs::write(pkg.join("exact.json"), manifest).unwrap();
        contract::compile_path(&app)
    })
    .collect();
    // Valid 2-key `whenAny` still compiles and boots.
    std::fs::write(
        pkg.join("exact.json"),
        r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","options":{"flag":"option<bool>"},"origin":{"is":"app","whenAny":["flag"]}}]}"#,
    )
    .unwrap();
    let valid_when = contract::compile_path(&app);
    // Also verify a member declaration cannot smuggle `origin.input` via `origin` or `substitute`.
    let owner = root.join("node_modules/@scratch/owner");
    std::fs::create_dir_all(&owner).unwrap();
    std::fs::write(
        owner.join("package.json"),
        r#"{"name":"@scratch/owner","version":"1.0.0","exports":{".":"./exact.json"}}"#,
    )
    .unwrap();
    std::fs::write(
        owner.join("exact.json"),
        r#"{"kind":"interface","name":"@scratch/owner","shapes":{"R":{"ok":"bool"}},"names":[{"send":"get","answers":"R"}]}"#,
    )
    .unwrap();
    let member_errs: Vec<_> = [
        r#"{"kind":"interface","name":"@scratch/listed","uses":"@scratch/owner@1.0.0","shapes":{"M":{"a":"string"}},"members":{"@scratch/owner#get":{"m":{"type":"M","answers":"M","origin":{"input":["window"]}}}}}"#,
        r#"{"kind":"interface","name":"@scratch/listed","uses":"@scratch/owner@1.0.0","shapes":{"M":{"a":"string"}},"members":{"@scratch/owner#get":{"m":{"type":"M","answers":"M","substitute":{"origin":{"input":["window"]}}}}}}"#,
        r#"{"kind":"interface","name":"@scratch/listed","uses":"@scratch/owner@1.0.0","shapes":{"M":{"a":"string"}},"members":{"@scratch/owner#get":{"m":{"type":"M","answers":"M","origin":{"is":"app","whenAny":[],"input":["window"]}}}}}"#,
        r#"{"kind":"interface","name":"@scratch/listed","uses":"@scratch/owner@1.0.0","shapes":{"M":{"a":"string"}},"members":{"@scratch/owner#get":{"m":{"type":"M","answers":"M","substitute":{"origin":{"is":"app","whenAny":[],"input":["window"]}}}}}}"#,
    ]
    .into_iter()
    .map(|manifest| {
        std::fs::write(pkg.join("exact.json"), manifest).unwrap();
        let app2 = root.join("member.contract");
        std::fs::write(
            &app2,
            "use M from \"@scratch/listed\"\ncomponent App\n  view\n    text \"x\"\n",
        )
        .unwrap();
        contract::compile_path(&app2)
    })
    .collect();
    let _ = std::fs::remove_dir_all(&root);
    let plan = valid_when.expect("2-key whenAny must compile");
    assert!(boot(plan).is_ok());
    for res in name_errs {
        let msg = res.expect_err("origin.input smuggling must be refused by compiler");
        assert!(msg.message.contains("origin"), "unexpected error: {msg}");
    }
    for res in member_errs {
        let m = res.expect_err("member origin.input must be refused by compiler");
        assert!(m.message.contains("origin"), "unexpected member error: {m}");
    }
}

#[test]
fn scan_listed_validates_every_row_without_short_circuiting() {
    use exact_runner::runner::scan_listed;
    let base = contract::compile("component App\n  view\n    text \"x\"\n").unwrap();
    assert_eq!(scan_listed(&base), Ok(None));

    // Valid listed row 0 followed by malformed listed row 1 must return row 1's error.
    let mut b = PlanBuilder::from_plan(base.clone());
    let s = b.primitive(TypeKind::String);
    let id1 = b.source("listed.a", &[], s);
    let id2 = b.source("other.b", &[], s);
    b.module(
        id1,
        ("listed", "@fixture/listed"),
        "a",
        false,
        false,
        "never",
        "",
        r#"{"origin":{"input":["window"]}}"#,
    );
    b.module(
        id2,
        ("other", "@fixture/other"),
        "b",
        false,
        false,
        "never",
        "",
        r#"{"origin":{"input":["bogus"]}}"#,
    );
    let bad = b.finish().unwrap();
    let err = scan_listed(&bad).expect_err("malformed second row must not be masked");
    assert!(
        err.contains("@fixture/other.b") && err.contains("bogus"),
        "{err}"
    );

    // Valid listed row returns its `package.declared` name.
    let mut b = PlanBuilder::from_plan(base);
    let s = b.primitive(TypeKind::String);
    let id = b.source("listed.a", &[], s);
    b.module(
        id,
        ("listed", "@fixture/listed"),
        "a",
        false,
        false,
        "never",
        "",
        r#"{"origin":{"input":["window","shortcut"]}}"#,
    );
    let ok = b.finish().unwrap();
    assert_eq!(scan_listed(&ok), Ok(Some("@fixture/listed.a".into())));
    // The scan is target-neutral: a web boot on this thread does not change its answer.
    let on_web = exact_runner::page::Platform::Web.boot(|| scan_listed(&ok));
    assert_eq!(on_web, Ok(Some("@fixture/listed.a".into())));
}
