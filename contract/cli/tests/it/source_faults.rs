//! Source-boundary failure injection (`fail source` / `pass source`, #2294 Phase 1).

use crate::source::{boxed, Source};
use contract_syntax::Step;
use exact_kernel::Kernel;
use exact_runner::time::{launching_with, Launch};
use exact_runner::{agent, DataError, DataSource, Runner, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

struct CountingSource {
    calls: Arc<AtomicUsize>,
}

impl DataSource for CountingSource {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match source {
            "loadItems" => Ok(Value::record(vec![Value::str(&format!(
                "ok:{}",
                args.first()
                    .and_then(|v| v
                        .as_str()
                        .map(str::to_owned)
                        .or_else(|| v.as_number().map(|n| n.to_string())))
                    .unwrap_or_default()
            ))])),
            "saveItem" => Ok(Value::record(vec![Value::str("saved")])),
            other => Err(DataError::Unavailable(format!("unknown source {other}"))),
        }
    }
}

fn text(r: &Runner<Source>, id: &str) -> String {
    let key = r.kernel().find_by_test_id(id)[0];
    let node = r.kernel().node_by_key(key).unwrap();
    node.props
        .str(exact_kernel::PropId::Text)
        .unwrap_or("")
        .to_string()
}

fn press(r: &mut Runner<Source>, id: &str) {
    let key = r.kernel().find_by_test_id(id)[0];
    let vid = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(vid, exact_runner::Event::Press).unwrap();
}

#[test]
fn fail_and_pass_source_parse_serialize_merge_and_validate() {
    let tests_src = "\
fail source loadItems \"file default\"

test \"inherits file default\"
  pass source loadItems

test \"overrides file default and accepts mid-test\"
  fail source loadItems \"override\" times 2
  tap \"retry\"
  fail source \"saveItem\" times 1
  pass source \"saveItem\"
";
    let parsed = contract::tests(tests_src).unwrap();
    assert!(matches!(
        &parsed[0].steps[0],
        Step::FailSource { source, message, times: None, .. }
            if source == "loadItems" && message.as_deref() == Some("file default")
    ));
    assert!(matches!(
        &parsed[0].steps[1],
        Step::PassSource { source, .. } if source == "loadItems"
    ));
    assert!(matches!(
        &parsed[1].steps[0],
        Step::FailSource { source, message, times: Some(2), .. }
            if source == "loadItems" && message.as_deref() == Some("override")
    ));
    assert!(matches!(
        &parsed[1].steps[2],
        Step::FailSource { source, message: None, times: Some(1), .. }
            if source == "saveItem"
    ));

    let json = contract::tests_json(&parsed);
    assert!(
        json.contains(
            "{\"op\":\"fail-source\",\"source\":\"loadItems\",\"message\":\"override\",\"times\":2,\"line\":7}"
        ),
        "{json}"
    );
    assert!(
        json.contains("{\"op\":\"pass-source\",\"source\":\"saveItem\",\"line\":10}"),
        "{json}"
    );

    // Duplicate launch `fail source` for the same source is refused.
    let dup = contract::tests(
        "test \"dup\"\n  fail source loadItems\n  fail source loadItems \"again\"\n",
    )
    .unwrap_err();
    assert_eq!(dup.span.line, 3);

    // `times 0` is refused.
    let zero = contract::tests("test \"zero\"\n  fail source loadItems times 0\n").unwrap_err();
    assert_eq!(zero.span.line, 2);

    // Compile-time validation against an app plan refuses unknown and runner-owned sources.
    let app = "\
shape Line
  text: string

component App
  state rev = \"a\"
  resource items = loadItems(rev) as shape Line else empty(text=\"fallback\")
  mutation save as shape Line
  action run
    send save = saveItem(\"x\")
  view
    column
      text items.text testId=\"items\"
      button \"Save\" press=run testId=\"save\"
";
    let dir = crate::scratch::Scratch::new("exact-source-faults-test");
    let app_path = dir.join("app.contract");
    std::fs::write(&app_path, app).unwrap();
    let plan = contract::compile_path(&app_path).unwrap();

    // Known resource source and mutation source pass validation.
    let ok_file = contract_syntax::parse(
        "test \"ok\"\n  fail source loadItems \"boom\" times 1\n  fail source saveItem\n  pass source saveItem\n",
    )
    .unwrap();
    contract::check_test_substitutes(&app_path, &ok_file, Some(&plan)).unwrap();

    // Unknown source fails naming declared sources.
    let unknown_file =
        contract_syntax::parse("test \"bad\"\n  fail source missingSource\n").unwrap();
    let errs = contract::check_test_substitutes(&app_path, &unknown_file, Some(&plan)).unwrap_err();
    assert!(
        errs[0].message.contains("unknown source `missingSource`")
            && errs[0].message.contains("loadItems")
            && errs[0].message.contains("saveItem"),
        "{errs:?}"
    );

    // Runner-owned source is refused.
    let owned_file = contract_syntax::parse("test \"owned\"\n  fail source exactPage\n").unwrap();
    let errs = contract::check_test_substitutes(&app_path, &owned_file, Some(&plan)).unwrap_err();
    assert!(errs[0].message.contains("runner-owned source"), "{errs:?}");

    // Refuse geometry fact sources too (LLP 1123 D6)
    for geom in [
        "exactGeometry",
        "exactNativeChain",
        "exactSafeAreaUnsettled",
    ] {
        let geom_file =
            contract_syntax::parse(&format!("test \"geom\"\n  fail source {geom}\n")).unwrap();
        let errs =
            contract::check_test_substitutes(&app_path, &geom_file, Some(&plan)).unwrap_err();
        assert!(
            errs[0].message.contains("geometry fact") && errs[0].message.contains(geom),
            "{geom}: {errs:?}"
        );
    }
}

/// `hold source` / `release source` (LLP 1103 D5a, #3073): a leading hold is a
/// launch line the file's may supply, a later one a step; each emits its own
/// driver op, and only a source some resource reads may be held.
#[test]
fn hold_and_release_source_parse_serialize_inherit_and_validate() {
    let parsed = contract::tests(
        "\
hold source feedWindow
hold source liveRow

test \"inherits one hold, overrides the other\"
  hold source \"liveRow\"
  expect text \"live\" == \"true\"
  release source feedWindow
  hold source feedWindow
  release source \"feedWindow\"
",
    )
    .unwrap();
    let held = |step: &Step| match step {
        Step::HoldSource { source, span } => Some(("hold", source.clone(), span.line)),
        Step::ReleaseSource { source, span } => Some(("release", source.clone(), span.line)),
        _ => None,
    };
    let steps: Vec<_> = parsed[0].steps.iter().filter_map(held).collect();
    let step = |verb, source: &str, line| (verb, source.to_string(), line);
    assert_eq!(
        steps,
        [
            step("hold", "feedWindow", 1),
            step("hold", "liveRow", 5),
            step("release", "feedWindow", 7),
            step("hold", "feedWindow", 8),
            step("release", "feedWindow", 9),
        ]
    );
    let json = contract::tests_json(&parsed);
    for op in [
        "{\"op\":\"hold-source\",\"source\":\"feedWindow\",\"line\":1}",
        "{\"op\":\"hold-source\",\"source\":\"liveRow\",\"line\":5}",
        "{\"op\":\"release-source\",\"source\":\"feedWindow\",\"line\":7}",
    ] {
        assert!(json.contains(op), "{op} in {json}");
    }

    for (bad, line, why) in [
        (
            "test \"t\"\n  hold source a\n  hold source a\n",
            3,
            "declared twice",
        ),
        (
            "hold source a\nhold source a\ntest \"t\"\n  clock data\n",
            2,
            "declared twice",
        ),
        (
            "test \"t\"\n  clock data\n  release source\n",
            3,
            "`release source` takes a source name",
        ),
        (
            "test \"t\"\n  hold \"/api\"\n",
            2,
            "`hold` takes `fetch` or `source`",
        ),
        (
            "test \"t\"\n  release items\n",
            2,
            "`release` takes `fetch` or `source`",
        ),
        (
            "test \"t\"\n  hold source a extra\n",
            2,
            "expected end of line",
        ),
        (
            "release source a\ntest \"t\"\n  clock data\n",
            1,
            "expected",
        ),
    ] {
        let e = contract::tests(bad).unwrap_err();
        assert!(
            e.span.line == line && e.message.contains(why),
            "{bad}: {e:?}"
        );
    }

    let dir = crate::scratch::Scratch::new("exact-hold-source-test");
    let app_path = dir.join("app.contract");
    std::fs::write(
        &app_path,
        "\
shape Line
  text: string

component App
  resource items = loadItems() as shape Line else empty()
  mutation save as shape Line
  action run
    send save = saveItem(\"x\")
  view
    column
      text items.text testId=\"items\"
      button \"Save\" press=run testId=\"save\"
",
    )
    .unwrap();
    let plan = contract::compile_path(&app_path).unwrap();
    let check = |steps: &str| {
        let file = contract_syntax::parse(&format!("test \"t\"\n{steps}")).unwrap();
        contract::check_test_substitutes(&app_path, &file, Some(&plan))
            .map_err(|errs| errs.into_iter().map(|e| e.message).collect::<Vec<_>>())
    };
    check("  hold source loadItems\n  release source loadItems\n").unwrap();
    for (steps, why) in [
        (
            "  hold source saveItem\n",
            "`hold source saveItem`: no resource reads `saveItem`, and a hold keeps only a resource's result (a mutation's reply is not held); its resources read loadItems",
        ),
        (
            "  clock data\n  release source missing\n",
            "`release source missing`: unknown source `missing`; declared sources: loadItems, saveItem",
        ),
        (
            "  hold source exactPage\n",
            "`hold source exactPage`: `exactPage` is a runner-owned source and cannot be held",
        ),
        (
            "  hold source exactGeometry\n",
            "`hold source exactGeometry`: `exactGeometry` is a geometry fact and cannot be held",
        ),
    ] {
        let errs = check(steps).unwrap_err();
        assert!(errs.len() == 1 && errs[0].starts_with(why), "{steps}: {errs:?}");
    }
}

#[test]
fn source_fault_fails_resource_and_mutation_with_placeholder_times_pass_and_reload() {
    let app = "\
shape Line
  text: string

component App
  state rev = 1
  resource items = loadItems(rev) as shape Line else empty(text=\"placeholder\")
  mutation save as shape Line
  action next
    rev = rev + 1
  action doSave
    send save = saveItem(rev)
  view
    column
      text items.text testId=\"items\"
      text match failure(items) { case some(f) => f.code + \":\" + f.message, case none => \"ok\" } testId=\"err\"
      text match failure(save) { case some(f) => f.code + \":\" + f.message, case none => \"save-ok\" } testId=\"mut-err\"
      button \"Next\" press=next testId=\"next\"
      button \"Save\" press=doSave testId=\"save\"
";
    let plan = contract::compile(app).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));

    // Launch-time `fail source loadItems "disk full" times 1` fails first read without calling DataSource.
    let launch_spec = "loadItems\t1\t1\t0\t1\t{\"source\":true,\"message\":\"disk full\"}";
    let mut r = launching_with(
        Launch {
            faults: Some(launch_spec.to_string()),
            ..Launch::NONE
        },
        || {
            Runner::boot(
                plan.clone(),
                boxed(CountingSource {
                    calls: calls.clone(),
                }),
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
        },
    )
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(text(&r, "items"), "placeholder");
    assert_eq!(text(&r, "err"), "error:disk full");
    let st = agent::handle(&r, r#"{"op":"state"}"#);
    assert!(st.contains("\"failed\":{\"items\":\"disk full\"}"), "{st}");
    assert!(
        st.contains("\"prefix\":\"loadItems\",\"family\":\"source\",\"message\":\"disk full\",\"times\":1,\"left\":0,\"hits\":1,\"armed\":true,\"failureHits\":1"),
        "{st}"
    );

    // `times 1` is now spent: changing arguments calls DataSource and recovers.
    press(&mut r, "next");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(text(&r, "items"), "ok:2");
    assert_eq!(text(&r, "err"), "ok");

    // Mid-test `fail source` retains prior settled value and exposes error state.
    let arm_res = agent::handle(
        &r,
        r#"{"op":"prefer","faults":{"failSource":"loadItems","message":"offline db"}}"#,
    );
    assert!(!arm_res.contains("\"error\""), "{arm_res}");
    press(&mut r, "next");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "DataSource was bypassed");
    assert_eq!(text(&r, "items"), "ok:2", "prior settled value retained");
    assert_eq!(text(&r, "err"), "error:offline db");

    // `pass source` disarms while keeping hits.
    let pass_res = agent::handle(&r, r#"{"op":"prefer","faults":{"passSource":"loadItems"}}"#);
    assert!(pass_res.contains("\"armed\":false"), "{pass_res}");
    assert!(pass_res.contains("\"hits\":1"), "{pass_res}");
    press(&mut r, "next");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(text(&r, "items"), "ok:4");
    assert_eq!(text(&r, "err"), "ok");

    // Mid-test `fail source` on mutation records failure without poisoning or calling DataSource.
    let arm_mut = agent::handle(
        &r,
        r#"{"op":"prefer","faults":{"failSource":"saveItem","message":"read-only","times":1}}"#,
    );
    assert!(!arm_mut.contains("\"error\""), "{arm_mut}");
    press(&mut r, "save");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(text(&r, "mut-err"), "error:read-only");
    let st = agent::handle(&r, r#"{"op":"state"}"#);
    assert!(
        st.contains(
            "\"mutationFailures\":{\"save\":{\"code\":\"error\",\"message\":\"read-only\"}}"
        ),
        "{st}"
    );

    // Next save passes (`times: 1` spent) and clears failure.
    press(&mut r, "save");
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(text(&r, "mut-err"), "save-ok");

    // Re-arming and carrying across reload (`Runner::boot_carrying`) keeps the armed source fault active.
    agent::handle(
        &r,
        r#"{"op":"prefer","faults":{"failSource":"loadItems","message":"after reload"}}"#,
    );
    let carried = r.carry();
    let calls_before = calls.load(Ordering::SeqCst);
    let mut reloaded = Runner::boot_carrying(
        plan,
        boxed(CountingSource {
            calls: calls.clone(),
        }),
        Kernel::with_monospace(),
        &carried,
        Default::default(),
        "/",
    )
    .unwrap();
    press(&mut reloaded, "next");
    assert_eq!(calls.load(Ordering::SeqCst), calls_before);
    assert_eq!(text(&reloaded, "err"), "error:after reload");
}

#[test]
fn source_fault_without_placeholder_uses_zero_retains_prior_and_refuses_failed_fallback_source() {
    let app = "\
shape Line
  text: string

component App
  state rev = \"v1\"
  resource items = loadItems(rev) as shape Line
  action next
    rev = \"v2\"
  view
    column
      text items.text testId=\"items\"
      text match failure(items) { case some(f) => f.message, case none => \"ok\" } testId=\"err\"
      button \"Next\" press=next testId=\"next\"
";
    let plan = contract::compile(app).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));

    // At launch with no `else`, falls back to the shape's zero (`""`) and records failure.
    let launch_spec = "loadItems\t-\t-\t0\t1\t{\"source\":true,\"message\":\"no fallback\"}";
    let zero_boot = launching_with(
        Launch {
            faults: Some(launch_spec.to_string()),
            ..Launch::NONE
        },
        || {
            Runner::boot(
                plan.clone(),
                boxed(CountingSource {
                    calls: calls.clone(),
                }),
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
        },
    )
    .unwrap();
    assert_eq!(text(&zero_boot, "items"), "");
    assert_eq!(text(&zero_boot, "err"), "no fallback");
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // Without launch fault, boots with `ok:v1`; mid-test `fail source` retains `ok:v1` and sets `failed(items)`.
    let mut r = Runner::boot(
        plan,
        boxed(CountingSource {
            calls: calls.clone(),
        }),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text(&r, "items"), "ok:v1");
    agent::handle(
        &r,
        r#"{"op":"prefer","faults":{"failSource":"loadItems","message":"later boom"}}"#,
    );
    press(&mut r, "next");
    assert_eq!(text(&r, "items"), "ok:v1");
    assert_eq!(text(&r, "err"), "later boom");

    // When a declared `else fallback()` placeholder source itself is faulted, boot commit is refused.
    let fallback_app = "\
shape Line
  text: string

component App
  resource items = loadItems(\"v1\") as shape Line else saveItem()
  view
    text items.text testId=\"items\"
";
    let fb_plan = contract::compile(fallback_app).unwrap();
    let fb_spec = "saveItem\t-\t-\t0\t1\t{\"source\":true,\"message\":\"fallback broken\"}";
    let err = launching_with(
        Launch {
            faults: Some(fb_spec.to_string()),
            ..Launch::NONE
        },
        || {
            Runner::boot(
                fb_plan,
                boxed(CountingSource {
                    calls: calls.clone(),
                }),
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
        },
    )
    .err()
    .expect("faulted placeholder source must refuse boot");
    assert!(format!("{err:?}").contains("fallback broken"), "{err:?}");
}

#[test]
fn answer_source_answers_boot_and_mid_test_without_failure_hits() {
    let app = "\
shape Pairing
  phase: string
  code: option<string>

component App
  resource pairing = readPairing() as shape Pairing
  view
    column
      text pairing.phase testId=\"phase\"
      text (match pairing.code { case some(v) => v, case none => \"none\" }) testId=\"code\"
";
    let plan = contract::compile(app).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let launch_spec = "readPairing\t-\t-\t0\t1\t{\"source\":true,\"answer\":{\"phase\":\"idle\"}}";
    let mut r = launching_with(
        Launch {
            faults: Some(launch_spec.to_string()),
            ..Launch::NONE
        },
        || {
            Runner::boot(
                plan,
                boxed(CountingSource {
                    calls: calls.clone(),
                }),
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
        },
    )
    .unwrap();
    assert_eq!(text(&r, "phase"), "idle");
    assert_eq!(text(&r, "code"), "none");
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    // Unknown source or bad shape is refused before mutating the table.
    let bad = agent::handle(
        &r,
        r#"{"op":"prefer","faults":{"answerSource":"nope","value":{"phase":"x"}}}"#,
    );
    assert!(bad.contains("no source `nope`"), "{bad}");
    let bad_shape = agent::handle(
        &r,
        r#"{"op":"prefer","faults":{"answerSource":"readPairing","value":{"extra":1}}}"#,
    );
    assert!(bad_shape.contains("not in the shape"), "{bad_shape}");

    // Mid-test `answer source` updates live resources via `land_then` with 0 failureHits.
    let ok = agent::handle(
        &r,
        r#"{"op":"prefer","faults":{"answerSource":"readPairing","value":{"phase":"code","code":"123456"}}}"#,
    );
    assert!(!ok.contains("\"error\""), "{ok}");
    let advanced = r.land_then();
    assert!(advanced.error.is_none(), "{:?}", advanced.error);
    assert_eq!(text(&r, "phase"), "code");
    assert_eq!(text(&r, "code"), "123456");
    assert_eq!(calls.load(Ordering::SeqCst), 0);

    let state: serde_json::Value =
        serde_json::from_str(&agent::handle(&r, r#"{"op":"state"}"#)).unwrap();
    assert_eq!(state["faults"][0]["failureHits"], 0);
    assert_eq!(state["faults"][0]["hasAnswer"], true);
}

#[test]
fn answer_source_intercepts_reserved_exact_time_at_boot_and_mid_test() {
    let app = "\
shape Now
  epochAtZero: number
  utcOffset: number
  seed: number

component App
  resource now = exactTime() as shape Now
  view
    text `${now.epochAtZero}:${now.utcOffset}:${now.seed}` testId=\"at\"
";
    let plan = contract::compile(app).unwrap();
    let launch_spec =
        "exactTime\t-\t-\t0\t1\t{\"source\":true,\"answer\":{\"epochAtZero\":1000,\"utcOffset\":0,\"seed\":0}}";
    let mut r = launching_with(
        Launch {
            faults: Some(launch_spec.to_string()),
            ..Launch::NONE
        },
        || {
            Runner::boot(
                plan,
                boxed(CountingSource {
                    calls: Arc::new(AtomicUsize::new(0)),
                }),
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
        },
    )
    .unwrap();
    assert_eq!(text(&r, "at"), "1000:0:0");

    let ok = agent::handle(
        &r,
        r#"{"op":"prefer","faults":{"answerSource":"exactTime","value":{"epochAtZero":2500,"utcOffset":-480,"seed":7}}}"#,
    );
    assert!(!ok.contains("\"error\""), "{ok}");
    let advanced = r.land_then();
    assert!(advanced.error.is_none(), "{:?}", advanced.error);
    assert_eq!(text(&r, "at"), "2500:-480:7");

    let state: serde_json::Value =
        serde_json::from_str(&agent::handle(&r, r#"{"op":"state"}"#)).unwrap();
    assert_eq!(state["faults"][0]["failureHits"], 0);
    assert_eq!(state["faults"][0]["hasAnswer"], true);
}

#[test]
fn expect_sent_parses_validates_and_records_last_args_and_times_across_faults() {
    // Parse + JSON serialization for scalar, path, nested field, times, quoted, qualified, and state RHS.
    let tests_src = "\
test \"sent\"
  expect sent saveItem times == 0
  expect sent saveItem == [\"screenshots:/a.png\"]
  expect sent saveItem.0 == \"screenshots:/a.png\"
  expect sent saveDraft.0.path == \"screenshots:/b.png\"
  expect sent \"photos.addToPhotoLibrary\".0 == \"app:/pic.png\"
  expect sent photos.addToPhotoLibrary times >= 1
  expect sent saveItem.0 == state expected
  expect sent saveItem times == state count
";
    let parsed = contract::tests(tests_src).unwrap();
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&parsed)).unwrap();
    let steps = json[0]["steps"].as_array().unwrap();
    assert_eq!(
        steps[0],
        serde_json::json!({"op":"expect-sent","source":"saveItem","times":true,"comparison":"equal","value":0,"line":2})
    );
    assert_eq!(
        steps[1],
        serde_json::json!({"op":"expect-sent","source":"saveItem","comparison":"equal","value":["screenshots:/a.png"],"line":3})
    );
    assert_eq!(
        steps[2],
        serde_json::json!({"op":"expect-sent","source":"saveItem","path":"0","comparison":"equal","value":"screenshots:/a.png","line":4})
    );
    assert_eq!(
        steps[3],
        serde_json::json!({"op":"expect-sent","source":"saveDraft","path":"0.path","comparison":"equal","value":"screenshots:/b.png","line":5})
    );
    assert_eq!(
        steps[4],
        serde_json::json!({"op":"expect-sent","source":"photos.addToPhotoLibrary","path":"0","comparison":"equal","value":"app:/pic.png","line":6})
    );
    assert_eq!(
        steps[5],
        serde_json::json!({"op":"expect-sent","source":"photos.addToPhotoLibrary","times":true,"comparison":"at-least","value":1,"line":7})
    );
    assert_eq!(
        steps[6],
        serde_json::json!({"op":"expect-sent","source":"saveItem","path":"0","comparison":"equal","state":"expected","line":8})
    );
    assert_eq!(
        steps[7],
        serde_json::json!({"op":"expect-sent","source":"saveItem","times":true,"comparison":"equal","state":"count","line":9})
    );

    // Path + `times` together is refused at parse time.
    assert!(contract::tests("test \"bad\"\n  expect sent save.0 times == 1\n").is_err());

    // Compile-time validation against an app plan: accepts declared sources,
    // refuses unknown sources, hints on mutation local name and missing `.0` index.
    let app = "\
shape Draft
  path: string
  quality: number

shape Saved
  ok: bool

component App
  state expected = \"screenshots:/shot.png\"
  mutation save as shape Saved
  mutation store as shape Saved
  action sendOne
    send save = saveItem(expected)
  action sendDraft
    send store = saveDraft(Draft(path=expected, quality=90))
  view
    column
      button \"Save\" testId=\"save\" press=sendOne
      button \"Draft\" testId=\"draft\" press=sendDraft
";
    let dir = std::env::temp_dir().join(format!("exact-sent-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let app_path = dir.join("app.contract");
    std::fs::write(&app_path, app).unwrap();
    let plan = contract::compile(app).unwrap();

    let ok_file = contract_syntax::parse(
        "test \"ok\"\n  expect sent saveItem.0 == state expected\n  expect sent saveDraft.0.path == \"x\"\n  expect sent saveItem times == 1\n",
    )
    .unwrap();
    assert!(
        contract::check_test_substitutes(&app_path, &ok_file, Some(&plan)).is_ok(),
        "declared sources must validate"
    );

    let bad_file = contract_syntax::parse(
        "test \"bad\"\n  expect sent save == [\"x\"]\n  expect sent saveDraft.path == \"x\"\n  expect sent bogus times == 1\n",
    )
    .unwrap();
    let errs = contract::check_test_substitutes(&app_path, &bad_file, Some(&plan)).unwrap_err();
    assert_eq!(errs.len(), 3, "{errs:?}");
    assert!(
        errs[0].message.contains("mutation name"),
        "{}",
        errs[0].message
    );
    assert!(
        errs[1].message.contains("expect sent saveDraft.0.path"),
        "{}",
        errs[1].message
    );
    assert!(
        errs[2].message.contains("unknown source `bogus`"),
        "{}",
        errs[2].message
    );
    let _ = std::fs::remove_dir_all(&dir);

    // Runtime Runner recording: before send (no sent key), after failed send (`fail source`),
    // after retry (`times == 2` with same `last`), and typed Record fields in `last`.
    struct SaveSource;
    impl DataSource for SaveSource {
        fn query(&mut self, source: &str, _args: &[Value]) -> Result<Value, DataError> {
            match source {
                "saveItem" | "saveDraft" => Ok(Value::record(vec![Value::Bool(true)])),
                other => Err(DataError::Unavailable(format!("unknown source {other}"))),
            }
        }
    }
    let mut r = Runner::boot(
        plan,
        boxed(SaveSource),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let initial: serde_json::Value =
        serde_json::from_str(&agent::handle(&r, r#"{"op":"state"}"#)).unwrap();
    assert!(initial.get("sent").is_none(), "{initial}");

    // Arm `fail source saveItem times 1`, press once (fails, still recorded as times: 1),
    // then press again (succeeds, recorded as times: 2 with same last args).
    let armed = agent::handle(
        &r,
        r#"{"op":"prefer","faults":{"failSource":"saveItem","message":"disk full","times":1}}"#,
    );
    assert!(!armed.contains("\"error\""), "{armed}");
    press(&mut r, "save");
    let after_fail: serde_json::Value =
        serde_json::from_str(&agent::handle(&r, r#"{"op":"state"}"#)).unwrap();
    assert_eq!(
        after_fail["sent"]["saveItem"],
        serde_json::json!({"times": 1, "last": ["screenshots:/shot.png"]})
    );

    press(&mut r, "save");
    press(&mut r, "draft");
    let after_retry: serde_json::Value =
        serde_json::from_str(&agent::handle(&r, r#"{"op":"state"}"#)).unwrap();
    assert_eq!(
        after_retry["sent"]["saveItem"],
        serde_json::json!({"times": 2, "last": ["screenshots:/shot.png"]})
    );
    assert_eq!(
        after_retry["sent"]["saveDraft"],
        serde_json::json!({"times": 1, "last": [{"path": "screenshots:/shot.png", "quality": 90}]})
    );
}

#[test]
fn expect_fetch_parses_emits_json_and_refuses_undeclared_non_answer_and_credential_values() {
    let valid = "\
answer fetch \"https://api.example.test/v1/launch\" with 200 \"ok\"

test \"inspect answer fetch\"
  answer fetch \"https://api.example.test/v1/items\" method POST with 204
  expect fetch \"https://api.example.test/v1/items\" method POST times == 1
  expect fetch \"https://api.example.test/v1/items\" method POST times in 1 2
  expect fetch \"https://api.example.test/v1/items\" method POST body == {\"confirm\":\"DELETE\"}
  expect fetch \"https://api.example.test/v1/items\" method POST body.items.0.id >= 2
  expect fetch \"https://api.example.test/v1/items\" method POST body == \"raw=ok\"
  expect fetch \"https://api.example.test/v1/items\" method POST has header \"Authorization\"
  expect fetch \"https://api.example.test/v1/items\" method POST missing header \"Cookie\"
  expect fetch \"https://api.example.test/v1/items\" method POST header \"content-type\" == \"application/json\"
  expect fetch \"https://api.example.test/v1/items\" method POST header \"x-mode\" in \"a\" \"b\"
  expect fetch \"https://api.example.test/v1/launch\" times >= 0
  expect fetch \"https://api.example.test/v1/launch\" method == \"post\"
  expect fetch \"https://api.example.test/v1/launch\" method in \"PUT\" \"patch\"
  expect fetch \"https://api.example.test/v1/items\" method POST method != \"GET\"
  expect fetch \"https://api.example.test/v1/items\" method POST body in \"raw\" null
";
    let tests = contract::tests(valid).expect("valid expect fetch test should parse");
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    let steps = json[0]["steps"].as_array().unwrap();
    assert_eq!(steps[2]["op"], "expect-fetch");
    assert_eq!(steps[2]["prefix"], "https://api.example.test/v1/items");
    assert_eq!(steps[2]["method"], "POST");
    assert_eq!(steps[2]["kind"], "times");
    assert_eq!(steps[2]["comparison"], "equal");
    assert_eq!(steps[2]["value"], 1);
    assert_eq!(steps[4]["kind"], "body");
    assert_eq!(steps[4]["value"], serde_json::json!({"confirm": "DELETE"}));
    assert!(steps[4].get("raw").is_none());
    assert_eq!(steps[5]["path"], "items.0.id");
    assert_eq!(steps[5]["comparison"], "at-least");
    assert!(steps[6].get("raw").is_none());
    assert_eq!(steps[6]["value"], "raw=ok");
    assert_eq!(steps[7]["kind"], "header-presence");
    assert_eq!(steps[7]["header"], "authorization");
    assert_eq!(steps[7]["present"], true);
    assert_eq!(steps[8]["header"], "cookie");
    assert_eq!(steps[8]["present"], false);
    assert_eq!(steps[9]["kind"], "header");
    assert_eq!(steps[9]["header"], "content-type");
    assert_eq!(steps[9]["value"], "application/json");
    assert_eq!(steps[10]["comparison"], "in");
    assert_eq!(steps[10]["value"], serde_json::json!(["a", "b"]));
    // `method` followed by a comparison reads the last request's method; followed by a token it keys the fixture.
    assert!(steps[12].get("method").is_none());
    assert_eq!(steps[12]["kind"], "method");
    assert_eq!(steps[12]["value"], "POST");
    assert_eq!(steps[13]["comparison"], "in");
    assert_eq!(steps[13]["value"], serde_json::json!(["PUT", "PATCH"]));
    assert_eq!(steps[14]["method"], "POST");
    assert_eq!(steps[14]["kind"], "method");
    assert_eq!(steps[14]["comparison"], "not-equal");
    assert_eq!(steps[15]["value"], serde_json::json!(["raw", null]));

    // File-level fail fetch overridden by test-local answer fetch (or launch fail re-armed later) passes.
    for ok_src in [
        "fail fetch \"https://api.example.test/v1/items\"\n\ntest \"override fail with answer\"\n  answer fetch \"https://api.example.test/v1/items\" with 204\n  expect fetch \"https://api.example.test/v1/items\" times == 0\n",
        "answer fetch \"https://api.example.test/v1/items\" with 204\n\ntest \"override launch then arm answer later\"\n  fail fetch \"https://api.example.test/v1/items\"\n  tap \"go\"\n  answer fetch \"https://api.example.test/v1/items\" with 204\n  expect fetch \"https://api.example.test/v1/items\" times == 0\n",
    ] {
        contract::tests(ok_src).expect(ok_src);
    }

    // Refusals: undeclared prefix, mismatched method, hold/fail-only prefixes, overridden file defaults, and credential values.
    let refused = [
        (
            "test \"no fixture\"\n  expect fetch \"https://api.example.test/x\" times == 0\n",
            "no `answer fetch` fixture at this prefix",
        ),
        (
            "test \"method mismatch\"\n  answer fetch \"https://api.example.test/x\" method POST with 204\n  expect fetch \"https://api.example.test/x\" times == 1\n",
            "declared `answer fetch` fixtures: \"https://api.example.test/x\" method POST",
        ),
        (
            "test \"fail only\"\n  fail fetch \"https://api.example.test/down\"\n  expect fetch \"https://api.example.test/down\" times == 1\n",
            "only `fail fetch` is declared",
        ),
        (
            "answer fetch \"https://api.example.test/v1/items\" with 204\n\ntest \"override file answer with local fail\"\n  fail fetch \"https://api.example.test/v1/items\"\n  expect fetch \"https://api.example.test/v1/items\" times == 0\n",
            "only `fail fetch` is declared",
        ),
        (
            "test \"hold only\"\n  hold fetch \"https://api.example.test/held\" method POST\n  expect fetch \"https://api.example.test/held\" method POST times == 1\n",
            "only `hold fetch` is declared",
        ),
        (
            "test \"auth value\"\n  answer fetch \"https://api.example.test/x\" with 204\n  expect fetch \"https://api.example.test/x\" header \"Authorization\" == \"Bearer x\"\n",
            "credential headers",
        ),
        (
            "test \"proxy auth value\"\n  answer fetch \"https://api.example.test/x\" with 204\n  expect fetch \"https://api.example.test/x\" header \"Proxy-Authorization\" != \"x\"\n",
            "credential headers",
        ),
        (
            "test \"cookie value\"\n  answer fetch \"https://api.example.test/x\" with 204\n  expect fetch \"https://api.example.test/x\" header \"COOKIE\" in \"a\" \"b\"\n",
            "credential headers",
        ),
        (
            "test \"header bound\"\n  answer fetch \"https://api.example.test/x\" with 204\n  expect fetch \"https://api.example.test/x\" header \"x-n\" >= \"1\"\n",
            "takes `==`, `!=`, or `in`",
        ),
        (
            "test \"method bound\"\n  answer fetch \"https://api.example.test/x\" with 204\n  expect fetch \"https://api.example.test/x\" method <= \"GET\"\n",
            "takes `==`, `!=`, or `in`",
        ),
        (
            "test \"method token\"\n  answer fetch \"https://api.example.test/x\" with 204\n  expect fetch \"https://api.example.test/x\" method == \"GET POST\"\n",
            "is not an HTTP token",
        ),
    ];
    for (src, needle) in refused {
        let err = contract::tests(src).expect_err(src);
        assert!(
            err.message.contains(needle),
            "expected `{needle}` in {err:?} for:\n{src}"
        );
    }
}
