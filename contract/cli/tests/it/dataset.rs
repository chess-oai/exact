//! `data-*` (LLP 1075.003 §3.3, Q2): the app's own words on any element,
//! one `dataset` row of sorted strings; a module tag's words are its
//! dataset, not module props; a word a host writes, or one HTML does not
//! spell, is refused; and a word `app.json` does not declare fails the bake.

use crate::source::{boxed, NoData, Source};
use exact_kernel::{Kernel, NodeType, PropId};
use exact_runner::{Event, Runner};
use std::path::PathBuf;

fn boot(src: &str) -> Runner<Source> {
    let plan = contract::compile(src).unwrap_or_else(|e| panic!("{e}"));
    Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn dataset(r: &Runner<Source>, test_id: &str) -> Option<String> {
    let key = r.kernel().find_by_test_id(test_id)[0];
    let node = r.kernel().node_by_key(key).unwrap();
    node.props.str(PropId::Dataset).map(str::to_owned)
}

#[test]
fn words_lower_to_one_sorted_row_that_follows_state() {
    let src = r#"component A
  state count = 1
  state wide = false
  action bump
    count = count + 1
    wide = true
  view
    column testId="route" data-trailing="compose" data-count=count data-wide=wide data-mode=(wide ? some("wide") : none)
      button testId="bump" press=bump
        text "bump"
      text "plain" testId="plain"
"#;
    let mut r = boot(src);
    assert_eq!(
        dataset(&r, "route").as_deref(),
        Some(r#"{"count":"1","trailing":"compose","wide":"false"}"#),
        "an absent option drops its word"
    );
    assert_eq!(dataset(&r, "plain"), None, "no words, no row");
    let key = r.kernel().find_by_test_id("bump")[0];
    let id = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(id, Event::Press).unwrap();
    assert_eq!(
        dataset(&r, "route").as_deref(),
        Some(r#"{"count":"2","mode":"wide","trailing":"compose","wide":"true"}"#)
    );
}

#[test]
fn a_module_tags_words_are_its_dataset_not_its_props() {
    let r = boot("component A\n  view\n    ghostty-terminal testId=\"term\" cwd=\"/tmp\" data-title=\"Shell\"\n");
    let key = r.kernel().find_by_test_id("term")[0];
    let node = r.kernel().node_by_key(key).unwrap();
    assert_eq!(node.node_type, NodeType::NativeView);
    assert_eq!(
        node.props.str(PropId::NativeViewProps),
        Some(r#"{"cwd":"/tmp"}"#)
    );
    assert_eq!(
        node.props.str(PropId::Dataset),
        Some(r#"{"title":"Shell"}"#)
    );
}

#[test]
fn a_word_a_host_writes_or_html_cannot_spell_is_refused() {
    for (attr, id, says) in [
        (
            "data-testid=\"x\"",
            "lower-data-word",
            "written by the web host",
        ),
        (
            "data-scrollstart=\"x\"",
            "lower-data-word",
            "written by the web host",
        ),
        (
            "data-defaultsurface=\"x\"",
            "lower-data-word",
            "written by the web host",
        ),
        // A drag's carrier, which `drag.js` admits before the page drags it (LLP 1094.000 D1).
        (
            "data-datatransferurl=\"x\"",
            "lower-data-word",
            "written by the web host",
        ),
        (
            "data-time-shown=\"x\"",
            "lower-data-word",
            "written by the web host",
        ),
        (
            "data-app-poster=\"x\"",
            "lower-data-word",
            "written by the web host",
        ),
        (
            "data-liststyle=\"x\"",
            "lower-data-word",
            "written by the web host",
        ),
        (
            "data-exact-id=\"x\"",
            "lower-data-word",
            "written by the web host",
        ),
        (
            "data-Title=\"x\"",
            "lower-data-word",
            "not a data attribute name",
        ),
        ("data-list=[]", "lower-data-value", "string, number or bool"),
    ] {
        let src = format!("component A\n  view\n    column {attr}\n");
        let e = contract::compile(&src).unwrap_err();
        assert_eq!(e.id, id, "{attr}: {e}");
        assert!(e.message.contains(says), "{attr}: {e}");
    }
    let e = contract::compile("component A\n  view\n    head data-title=\"x\"\n").unwrap_err();
    assert_eq!(e.id, "lower-attr-tag", "{e}");
}

struct App(PathBuf);
impl App {
    fn new(name: &str, data: &str, view: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("exact-dataset-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(
            path.join("app.json"),
            format!(r#"{{"name":"D","app":{{"id":"com.example.d","name":"D"}}{data}}}"#),
        )
        .unwrap();
        std::fs::write(
            path.join("app.contract"),
            format!("component App\n  view\n    {view}\n"),
        )
        .unwrap();
        Self(path)
    }
    fn compile(&self) -> Result<(), Vec<contract::CompileError>> {
        contract::compile_path_all(&self.0.join("app.contract"), false).map(|_| ())
    }
    fn manifest(&self) -> contract::Manifest {
        contract::Manifest::read(&self.0).unwrap()
    }
}
impl Drop for App {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn a_word_the_manifest_does_not_declare_fails_the_bake_by_name() {
    let ok = App::new(
        "ok",
        r#","data":["title","trailing"]"#,
        r#"column data-title="Inbox" data-trailing="compose""#,
    );
    ok.compile().unwrap_or_else(|e| panic!("{e:?}"));
    let typo = App::new(
        "typo",
        r#","data":["title","trailing"]"#,
        r#"column data-trailng="compose""#,
    );
    let errors = typo.compile().unwrap_err();
    assert_eq!(errors[0].id, "bake-undeclared-data", "{errors:?}");
    assert!(
        errors[0].message.contains("`data-trailng` is not declared"),
        "{}",
        errors[0].message
    );
    assert!(
        errors[0].message.contains("did you mean `data-trailing`?"),
        "{}",
        errors[0].message
    );
    let none = App::new("none", "", r#"column data-title="Inbox""#);
    let errors = none.compile().unwrap_err();
    assert_eq!(errors[0].id, "bake-undeclared-data");
    assert!(
        errors[0].message.contains("declares no data-* words"),
        "{}",
        errors[0].message
    );
    let bad = App::new(
        "bad",
        r#","data":["testid"]"#,
        r#"column data-title="Inbox""#,
    );
    let errors = bad.compile().unwrap_err();
    assert_eq!(errors[0].id, "app-manifest", "{errors:?}");
    // Each word is one Swift key: a word listed twice would be two.
    let twice = App::new(
        "twice",
        r#","data":["title","title"]"#,
        r#"column data-title="Inbox""#,
    );
    let errors = twice.compile().unwrap_err();
    assert!(errors[0].message.contains("listed twice"), "{errors:?}");
}

fn assert_data_report(
    app: &crate::diagnostics::App,
    words: &[&str],
    declared_cli_exit: i32,
    declared_library_errors: &[&str],
) -> (String, Vec<serde_json::Value>) {
    use serde_json::Value;

    let path = app.0.join("app.contract");
    let input = path.to_str().unwrap();
    let mut manifest: Value =
        serde_json::from_slice(&std::fs::read(app.0.join("app.json")).unwrap()).unwrap();
    let undeclared = contract::compile_path_all(&path, false)
        .err()
        .expect("undeclared words must refuse the plan");
    let word_errors: Vec<_> = undeclared
        .iter()
        .filter(|error| error.id == "bake-undeclared-data")
        .cloned()
        .collect();
    assert_eq!(word_errors.len(), words.len(), "{undeclared:?}");
    for (error, word) in word_errors.iter().zip(words) {
        assert!(
            error
                .message
                .starts_with(&format!("`data-{word}` is not declared:")),
            "{error}"
        );
    }
    let human = app.run(&[input, "-o", "out.plan"]);
    assert_eq!(human.status.code(), Some(1), "{human:?}");
    assert!(human.stdout.is_empty(), "{human:?}");
    let json = app.run(&[input, "--json", "-o", "out.plan"]);
    crate::diagnostics::diagnostics(&json, 1);
    assert!(!app.0.join("out.plan").exists());

    manifest["data"] = serde_json::json!(words);
    app.write("app.json", &manifest.to_string());
    let declared_library = contract::compile_path_all(&path, false)
        .err()
        .unwrap_or_default();
    assert_eq!(
        declared_library
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        declared_library_errors,
    );
    let declared_human = app.run(&[input]);
    assert_eq!(
        declared_human.status.code(),
        Some(declared_cli_exit),
        "{declared_human:?}"
    );
    let declared_json = app.run(&[input, "--json"]);
    let declared_json = crate::diagnostics::diagnostics(&declared_json, declared_cli_exit);

    let mut expected_json: Vec<Value> = word_errors
        .iter()
        .map(|error| serde_json::from_str(&error.to_json()).unwrap())
        .collect();
    expected_json.extend(declared_json);
    assert_eq!(
        String::from_utf8(json.stdout).unwrap(),
        format!("{}\n", serde_json::to_string(&expected_json).unwrap())
    );

    let mut expected_human = String::new();
    for error in &word_errors {
        use std::fmt::Write as _;
        writeln!(expected_human, "{error}{}", contract::excerpt(error)).unwrap();
    }
    let mut expected_human = expected_human.into_bytes();
    expected_human.extend(declared_human.stderr);
    let human_stderr = String::from_utf8(human.stderr).unwrap();
    assert_eq!(human_stderr, String::from_utf8(expected_human).unwrap());

    let mut expected_library = word_errors;
    expected_library.extend(declared_library);
    assert_eq!(undeclared, expected_library);
    (human_stderr, expected_json)
}

const APP_MANIFEST: &str = r#"{"app":{"id":"com.example.d","name":"D"}}"#;

#[test]
fn cli_data_report_includes_a_copied_components_missing_provider() {
    let app = crate::diagnostics::App::new("data-and-provide");
    app.write("app.json", APP_MANIFEST);
    app.write(
        "app.contract",
        "use ToggleGroup from \"./ui/toggle.contract\"\ncomponent App\n  view\n    ToggleGroup()\n",
    );
    app.write(
        "ui/toggle.contract",
        r#"component ToggleGroup
  view
    column
      ToggleItem()

component ToggleItem
  inject
    current: string
  view
    text current data-state="on"
"#,
    );
    assert_data_report(&app, &["state"], 1, &["syntax-missing-provide"]);

    // Issue #3272's compound component: one build reports the undeclared data
    // word alongside both missing providers and the unresolved colour tokens.
    let compound = crate::diagnostics::App::new("data-and-compound");
    compound.write("app.json", APP_MANIFEST);
    compound.write(
        "app.contract",
        r#"component App
  view
    ToggleGroup(label="Formatting")
      ToggleItem(value="bold", label="Bold")
      ToggleItem(value="italic", label="Italic")

component ToggleGroup
  props
    label: string
  state current = "bold"
  action select(v: string)
    current = v
  provide
    groupValue = current
    groupSelect = select
  slot
  view
    row role="group" aria-label=label gap=4 background-color="surface.muted" padding=4 border-radius=8
      children

component ToggleItem
  props
    value: string
    label: string
  inject
    groupValue: string
    groupSelect: action
  derive on = groupValue == value
  view
    button label aria-pressed=on data-state=(on ? "on" : "off")
      background-color=(on ? "surface.primary" : "transparent")
      color=(on ? "ink.on-primary" : "ink.muted")
      press=groupSelect(value)
"#,
    );
    assert_data_report(
        &compound,
        &["state"],
        1,
        &[
            "syntax-missing-provide",
            "syntax-missing-provide",
            "forma-unknown-token",
            "forma-unknown-token",
            "forma-unknown-token",
        ],
    );
}

#[test]
fn cli_data_report_includes_a_missing_quick_actions_root() {
    let app = crate::diagnostics::App::new("data-and-shortcuts");
    app.write(
        "app.json",
        r#"{"app":{"id":"com.example.d","name":"D"},"shortcuts":[{"name":"Home","url":"/"}]}"#,
    );
    app.write(
        "app.contract",
        "component App\n  view\n    column data-state=\"on\"\n",
    );
    assert_data_report(&app, &["state"], 1, &["quick-actions-root"]);
}

#[test]
fn cli_data_report_keeps_every_word_and_preserves_lowering_advice() {
    let app = crate::diagnostics::App::new("data-word-count");
    let words: Vec<_> = (0..21).map(|i| format!("flag{i}")).collect();
    let flags: Vec<_> = words.iter().map(String::as_str).collect();
    let attrs = |flags: &[&str]| {
        flags
            .iter()
            .map(|word| format!(" data-{word}=\"on\""))
            .collect::<String>()
    };
    let mutation = r#"shape Ack
  ok: bool
component App
  mutation wrote as shape Ack
  action save
    send wrote = keep(performanceNow())
  view
"#;
    for (flags, source, errors, has_warning) in [
        (
            flags.as_slice(),
            format!(
                "component App\n  view\n    column{}\n      text \"repeat\" data-flag0=\"on\"\n",
                attrs(&flags)
            ),
            &[][..],
            false,
        ),
        (
            &flags[..20],
            format!(
                "{mutation}    button widht=3{} \"save\" press=save\n",
                attrs(&flags[..20])
            ),
            &["lower-unknown-attr"][..],
            true,
        ),
        (
            &flags[..1],
            format!(
                "{mutation}    button{} \"save\" press=save\n",
                attrs(&flags[..1])
            ),
            &[][..],
            true,
        ),
    ] {
        app.write("app.json", APP_MANIFEST);
        app.write("app.contract", &source);
        let (_, diagnostics) =
            assert_data_report(&app, flags, i32::from(!errors.is_empty()), errors);
        assert_eq!(
            diagnostics
                .iter()
                .any(|d| d["id"] == "type-performance-now-persisted"),
            has_warning,
            "{diagnostics:?}"
        );
    }

    // Over 20 warnings: text keeps the preview omission line and `--json` keeps
    // every warning, both after the leading `bake-undeclared-data`.
    let buttons = "      button press=tap\n        image \"symbol:star\"\n".repeat(22);
    app.write("app.json", APP_MANIFEST);
    app.write(
        "app.contract",
        &format!(
            "component App\n  state count = 0\n  action tap\n    count = count + 1\n  view\n    main data-state=\"on\"\n{buttons}"
        ),
    );
    let (stderr, diagnostics) = assert_data_report(&app, &["state"], 0, &[]);
    assert!(stderr.contains("… and 2 more"), "{stderr}");
    assert_eq!(diagnostics.len(), 23);
}

#[test]
fn cli_data_report_preserves_syntax_recovery_and_retired_spellings() {
    let app = crate::diagnostics::App::new("data-and-recovery");
    let states = |count| {
        (0..count)
            .map(|i| format!("  state s{i} =\n"))
            .collect::<String>()
    };
    for broken in [19, 25] {
        app.write("app.json", APP_MANIFEST);
        let mut source = String::new();
        if broken > 19 {
            // Keep each file below the parser's refusal limit while exercising
            // more than 20 recoverable errors in one build.
            app.write(
                "extra.contract",
                &format!(
                    "component Extra\n{}  view\n    text \"extra\"\n",
                    states(broken - 19)
                ),
            );
            source.push_str("use Extra from \"./extra.contract\"\n");
        }
        source.push_str(&format!(
            "component App\n  derive old = trim(\"a\")\n{}  view\n    column data-state=\"on\"\n      text missingA\n      text missingB\n      text missingC\n",
            states(19),
        ));
        app.write("app.contract", &source);
        let mut errors = vec!["syntax-method-form"];
        errors.extend(["syntax-expected-expression"].repeat(broken));
        errors.extend(["type-unknown-name"; 3]);
        assert_data_report(&app, &["state"], 1, &errors);
    }
    app.write("app.json", APP_MANIFEST);
    app.write(
        "app.contract",
        &format!(
            "component App\n{}  view\n    column data-state=\"on\"\n      text missingA\n      text missingB\n      text missingC\n",
            states(19),
        ),
    );
    let mut errors = vec!["syntax-expected-expression"; 19];
    errors.extend(["type-unknown-name"; 3]);
    assert_data_report(&app, &["state"], 1, &errors);

    // All 25 incomplete states in one component cross the parser's 20-refusal
    // threshold (`contract_syntax::parser::MAX_REFUSALS`), so the parser returns
    // all 25 recovered errors with no partial tree (`refused.whole = true`) and
    // skips the word check: `compile_path_all` reports 25 syntax errors and the
    // CLI truncates to 20, identically whether `data-state` is declared or not.
    let whole = crate::diagnostics::App::new("data-whole-refusal");
    whole.write("app.json", APP_MANIFEST);
    whole.write(
        "app.contract",
        &format!(
            "component App\n  derive old = trim(\"a\")\n{}  view\n    column data-state=\"on\"\n      text missingA\n      text missingB\n      text missingC\n",
            states(25),
        ),
    );
    let whole_path = whole.0.join("app.contract");
    let whole_input = whole_path.to_str().unwrap();
    let undeclared_lib = contract::compile_path_all(&whole_path, false)
        .err()
        .expect("whole-file refusal must fail");
    let undeclared_human = whole.run(&[whole_input]);
    let undeclared_json = whole.run(&[whole_input, "--json"]);
    assert_eq!(undeclared_lib.len(), 25);
    assert!(undeclared_lib
        .iter()
        .all(|e| e.id == "syntax-expected-expression"));
    assert_eq!(undeclared_human.status.code(), Some(1));
    assert!(undeclared_human.stdout.is_empty());
    let undeclared_parsed = crate::diagnostics::diagnostics(&undeclared_json, 1);
    assert_eq!(undeclared_parsed.len(), contract::MAX_DIAGNOSTICS);

    whole.write(
        "app.json",
        r#"{"app":{"id":"com.example.d","name":"D"},"data":["state"]}"#,
    );
    let declared_lib = contract::compile_path_all(&whole_path, false)
        .err()
        .expect("whole-file refusal must fail");
    let declared_human = whole.run(&[whole_input]);
    let declared_json = whole.run(&[whole_input, "--json"]);
    assert_eq!(undeclared_lib, declared_lib);
    assert_eq!(undeclared_human.status.code(), declared_human.status.code());
    assert_eq!(undeclared_human.stderr, declared_human.stderr);
    assert_eq!(undeclared_json.stdout, declared_json.stdout);
}

#[test]
fn cli_data_report_preserves_surface_findings_and_preflight_advice() {
    let app = crate::diagnostics::App::new("data-and-surface");
    app.write("app.json", APP_MANIFEST);
    app.write(".shells/surfaces.json", r#"{"world":[{"name":"seed"}]}"#);
    app.write(
        "app.contract",
        "shape Answer\n  n: number\ncomponent App\n  derive clock = performanceNow()\n  resource answer = query(clock) as shape Answer\n  view\n    canvas data-state=\"on\" surface=world(level=2)\n",
    );
    assert_data_report(&app, &["state"], 1, &["analyze-surface-arguments"]);
}

#[test]
fn cli_data_report_preserves_an_independent_hatch_refusal() {
    let app = crate::diagnostics::App::new("data-and-hatch");
    app.write("app.json", APP_MANIFEST);
    app.write(
        "app.contract",
        "component App\n  view\n    column data-state=\"on\" hatch=\"missing\"\n",
    );
    assert_data_report(&app, &["state"], 1, &["bake-undeclared-hatch"]);
}

#[test]
fn cli_data_refusals_keep_the_standalone_diagnostic() {
    use crate::diagnostics::{diagnostics, App};
    let app = App::new("data-only");
    app.write("app.json", r#"{"app":{"id":"com.example.d","name":"D"}}"#);
    app.write(
        "app.contract",
        "component App\n  view\n    column data-state=\"on\"\n",
    );
    let json = app.run(&["app.contract", "--json"]);
    diagnostics(&json, 1);
    assert_eq!(
        String::from_utf8(json.stdout).unwrap(),
        concat!(
            r#"[{"col":12,"end_col":22,"file":"app.contract","id":"bake-undeclared-data","line":3,"#,
            r#""message":"`data-state` is not declared: the app declares no data-* words (app.json `data`)","#,
            "\"related\":[],\"severity\":\"error\"}]\n",
        ),
    );
    let human = app.run(&["app.contract"]);
    assert_eq!(human.status.code(), Some(1));
    assert!(human.stdout.is_empty());
    assert_eq!(
        String::from_utf8(human.stderr).unwrap(),
        concat!(
            "app.contract:3:12 [bake-undeclared-data] `data-state` is not declared: ",
            "the app declares no data-* words (app.json `data`)\n",
            " 3 |     column data-state=\"on\"\n",
            "   |            ^^^^^^^^^^\n",
        ),
    );
}

/// LLP 1075.003.000 §3.1: `hatch` is one literal word on a node that is not a
/// module view, lowered to its own row.
#[test]
fn a_hatch_is_one_literal_word_on_a_node_lowered_to_its_row() {
    let r = boot("component A\n  view\n    column\n      column testId=\"a\" hatch=\"avatar\" data-size=\"small\"\n      text \"x\" testId=\"t\"\n");
    let row = |id: &str| {
        let key = r.kernel().find_by_test_id(id)[0];
        let node = r.kernel().node_by_key(key).unwrap();
        node.props.str(PropId::Hatch).map(str::to_owned)
    };
    assert_eq!(row("a").as_deref(), Some("avatar"));
    assert_eq!(row("t"), None);
    assert_eq!(dataset(&r, "a").as_deref(), Some(r#"{"size":"small"}"#));
    for (tag, attr, id) in [
        ("column", "hatch=name", "lower-hatch-value"),
        ("column", "hatch=\"Avatar\"", "lower-hatch-word"),
        ("ghostty-terminal", "hatch=\"term\"", "lower-hatch-module"),
    ] {
        let src = format!("component A\n  state name = \"a\"\n  view\n    {tag} {attr}\n");
        let e = contract::compile(&src).unwrap_err();
        assert_eq!(e.id, id, "{tag} {attr}: {e}");
    }
}

#[test]
fn a_hatch_word_the_manifest_does_not_declare_fails_the_bake_by_name() {
    let ok = App::new(
        "hatched",
        r#","hatches":["avatar"]"#,
        r#"column hatch="avatar""#,
    );
    ok.compile().unwrap_or_else(|e| panic!("{e:?}"));
    let typo = App::new(
        "hatchtypo",
        r#","hatches":["avatar"]"#,
        r#"column hatch="avatr""#,
    );
    let errors = typo.compile().unwrap_err();
    assert_eq!(errors[0].id, "bake-undeclared-hatch", "{errors:?}");
    assert!(
        errors[0]
            .message
            .contains("did you mean `hatch=\"avatar\"`?"),
        "{}",
        errors[0].message
    );
    let none = App::new("hatchnone", "", r#"column hatch="avatar""#);
    let errors = none.compile().unwrap_err();
    assert!(
        errors[0].message.contains("declares no hatch words"),
        "{errors:?}"
    );
}

/// LLP 1075.003.000.001 §5: `hatches` may give each word the platforms whose
/// module handles it. Every word is declared for the Contract; each platform
/// is told only its own.
#[test]
fn a_hatch_word_may_name_the_platforms_that_handle_it() {
    let app = App::new(
        "hatchplatforms",
        r#","hatches":{"dot":["web","ios"],"avatar":["ios","macos"],"nowhere":[]}"#,
        r#"column hatch="dot""#,
    );
    app.compile().unwrap_or_else(|e| panic!("{e:?}"));
    let manifest = app.manifest();
    let on = |platform: &str| contract::native::hatches_on(&manifest, platform).unwrap();
    assert_eq!(on("ios"), ["avatar", "dot"]);
    assert_eq!(on("macos"), ["avatar"]);
    assert_eq!(on("web"), ["dot"]);
    assert!(on("linux").is_empty());
    assert_eq!(
        contract::native::hatch_words(&manifest).unwrap().len(),
        3,
        "a word no platform handles is still a word the Contract may mark"
    );
    // The plan carries the same rows, under its signature (§4.3).
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false).unwrap();
    let plan = exact_plan::Plan::decode(&plan.encode()).unwrap();
    assert!(plan.handles_hatch("dot", "ios") && plan.handles_hatch("dot", "web"));
    assert!(!plan.handles_hatch("dot", "macos") && !plan.handles_hatch("nowhere", "ios"));
    assert!(plan.handles_hatch("avatar", "macos") && !plan.handles_hatch("avatar", "web"));
    // A plain list is every platform's.
    let plain = App::new(
        "hatchplain",
        r#","hatches":["dot"]"#,
        r#"column hatch="dot""#,
    );
    assert_eq!(
        contract::native::hatches_on(&plain.manifest(), "linux").unwrap(),
        ["dot"]
    );
    let (plan, _) = contract::compile_path_all(&plain.0.join("app.contract"), false).unwrap();
    assert!(plan.handles_hatch("dot", "linux") && plan.handles_hatch("dot", "android"));
    for (bad, said) in [
        (r#","hatches":{"dot":["visionos"]}"#, "is not a platform"),
        (
            r#","hatches":{"dot":"ios"}"#,
            "names its platforms as a list",
        ),
        (r#","hatches":{"dot":["ios","ios"]}"#, "lists `ios` twice"),
        (r#","hatches":{"Dot":["ios"]}"#, "is not a word"),
    ] {
        let app = App::new("hatchbad", bad, r#"column hatch="dot""#);
        let error = contract::native::hatch_words(&app.manifest()).unwrap_err();
        assert!(error.contains(said), "{bad}: {error}");
    }
}

/// LLP 1075.003.000.001 §5: a painting host's hatches are the app's own
/// `modules/linux/*.rs`, included by its generated entry beside a typed key
/// of only the words the platform handles.
#[test]
fn a_painting_hosts_entry_includes_the_apps_hatches_with_its_platforms_typed_key() {
    let app = App::new(
        "rusthatches",
        r#","hatches":{"detail-list":["ios","linux"],"dot":["linux","web"],"avatar":["ios"],"self":["windows"]}"#,
        r#"column hatch="dot""#,
    );
    let manifest = app.manifest();
    // An app with no `modules/linux` has no hatches here: its entry is as it was.
    let none = contract::native::rust_hatches(&app.0, &manifest, "linux").unwrap();
    assert_eq!(none, None);
    let modules = app.0.join("modules/linux");
    std::fs::create_dir_all(&modules).unwrap();
    std::fs::write(modules.join("b.rs"), "pub type ExactHatches = App;\n").unwrap();
    std::fs::write(modules.join("a.rs"), "pub struct App;\n").unwrap();
    std::fs::write(modules.join("notes.md"), "not Rust\n").unwrap();
    let text = contract::native::rust_hatches(&app.0, &manifest, "linux")
        .unwrap()
        .unwrap();
    // Only this platform's words are keys: naming another's does not compile.
    let keys = "pub enum HatchKey {\n    /// `hatch=\"detail-list\"`.\n    DetailList,\n    /// `hatch=\"dot\"`.\n    Dot,\n}";
    assert!(text.contains(keys) && !text.contains("Avatar"), "{text}");
    let words = r#"pub const WORDS: &'static [&'static str] = &["detail-list", "dot", ];"#;
    assert!(text.contains(words), "{text}");
    assert!(
        text.contains(r#""detail-list" => Some(HatchKey::DetailList),"#),
        "{text}"
    );
    assert!(text.contains(r#"HatchKey::Dot => "dot","#), "{text}");
    // Each Rust file, in name order, in one module; nothing else.
    let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part}: {text}"));
    assert!(at("mod hatches {") < at("a.rs\");") && at("a.rs\");") < at("b.rs\");"));
    assert_eq!(text.matches("include!(").count(), 2, "{text}");
    // Another platform of the same presenter has its own words.
    let windows = contract::native::rust_hatches(&app.0, &manifest, "windows")
        .unwrap()
        .unwrap();
    assert!(
        windows.contains("    _Self,\n") && windows.contains(r#""self" => Some(HatchKey::_Self),"#),
        "{windows}"
    );
    assert!(!windows.contains("Dot"), "{windows}");
}

/// The Linux and Windows crates `exact new` generates run the app's hatches
/// as an authored crate does: the bake writes `exact_hatches()` beside the
/// plan, naming each file by its absolute path, since the entry is read from
/// OUT_DIR.
#[test]
fn a_generated_painting_hosts_bake_writes_the_apps_hatches_install() {
    let app = App::new(
        "bakedhatches",
        r#","hatches":["dot"]"#,
        r#"column hatch="dot""#,
    );
    let out = app.0.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let write = |platform: &str| {
        contract::native::write_desktop_hatches(platform, &app.0, "x86_64-unknown-linux-gnu", &out)
            .unwrap();
        std::fs::read_to_string(out.join("hatches.rs")).unwrap_or_default()
    };
    let none = "fn exact_hatches() -> Option<::exact_painted::hatches::Install> {\n    None\n}\n";
    assert_eq!(write("linux"), none);
    let modules = app.0.join("modules/linux");
    std::fs::create_dir_all(&modules).unwrap();
    std::fs::write(modules.join("hatches.rs"), "pub type ExactHatches = ();\n").unwrap();
    let text = write("windows");
    assert!(
        text.contains(
            "Some(::exact_painted::hatches::install::<hatches::ExactHatches>(HatchKey::WORDS))"
        ),
        "{text}"
    );
    let file = std::fs::canonicalize(modules.join("hatches.rs")).unwrap();
    assert!(
        text.contains(&format!("include!({:?});", file.display().to_string())),
        "{text}"
    );
    // A platform the shells compose no packages for is not written.
    std::fs::remove_file(out.join("hatches.rs")).unwrap();
    assert_eq!(write("macos"), "");
}

/// A game's compiler reads `.shells/app.json`, which the bake resolves from its
/// `app.json`; edited since, the refusal says the copy is stale and how to
/// regenerate it (LLP 1139.004 D2). The record is the authored file's content.
#[test]
fn a_word_added_to_a_game_app_json_after_its_shells_names_the_stale_copy() {
    use sha2::{Digest, Sha256};
    let app = App::new(
        "stale",
        "",
        r#"column data-pointer-lock="on" hatch="avatar"
      my-view"#,
    );
    let generated = app.0.join(".shells");
    std::fs::create_dir_all(&generated).unwrap();
    std::fs::copy(app.0.join("app.json"), generated.join("app.json")).unwrap();
    let record = |app: &App| {
        let digest = Sha256::digest(std::fs::read(app.0.join("app.json")).unwrap());
        std::fs::write(generated.join("app-source.sha256"), format!("{digest:x}\n")).unwrap();
    };
    record(&app);
    let current = app.compile().unwrap_err();
    assert_eq!(current.len(), 3, "{current:?}");
    assert!(
        current
            .iter()
            .any(|e| e.message.contains("declares no data-* words"))
            && current.iter().all(|e| !e.message.contains("stale")),
        "{current:?}"
    );
    let authored = std::fs::read_to_string(app.0.join("app.json")).unwrap();
    std::fs::write(
        app.0.join("app.json"),
        authored.replacen(
            '{',
            r#"{"data":["pointer-lock"],"hatches":["avatar"],"modules":["my-view"],"#,
            1,
        ),
    )
    .unwrap();
    let stale = app.compile().unwrap_err();
    assert_eq!(stale.len(), 3, "{stale:?}");
    for id in [
        "bake-undeclared-data",
        "bake-undeclared-hatch",
        "bake-unknown-module",
    ] {
        let error = stale.iter().find(|e| e.id == id).unwrap();
        assert!(
            error.message.contains(".shells/app.json is stale")
                && error
                    .message
                    .contains("`bun exact.mjs shells` regenerates it"),
            "{error}"
        );
    }
    // Regenerated (the bake copies the resolved file and records its source), it builds.
    std::fs::copy(app.0.join("app.json"), generated.join("app.json")).unwrap();
    record(&app);
    app.compile().unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn data_names_with_hyphens_and_digits_compile_and_match_their_dataset() {
    for word in ["v-2", "v--2", "v-", "v--"] {
        let src = format!(
            r#"component A
  state hits = []
  action probe
    hits = querySelectorAll("[data-{word}~=\"accent\"]")
  view
    text "word" id="word" testId="word" data-{word}="accent"
"#
        );
        let mut r = boot(&src);
        assert_eq!(
            dataset(&r, "word"),
            Some(format!(r#"{{"{word}":"accent"}}"#))
        );
        r.act("probe", vec![]).unwrap();
        assert_eq!(
            r.slot("hits"),
            Some(&exact_plan::Value::list(vec![exact_plan::Value::str(
                "word"
            )]))
        );
        let app = App::new(
            "hyphen-digits",
            &format!(r#", "data":["{word}"], "hatches":{{"{word}":["ios","android"]}}"#),
            &format!(r#"text "word" data-{word}="accent" hatch="{word}""#),
        );
        app.compile().unwrap_or_else(|e| panic!("{word}: {e:?}"));
    }
}

#[test]
fn typed_rust_hatch_keys_keep_every_admitted_word_distinct() {
    let app = App::new(
        "rust-word-keys",
        r#", "hatches":["v2", "v-2", "v--2", "v-", "v--", "self", "self-"]"#,
        r#"text "word""#,
    );
    let modules = app.0.join("modules/linux");
    std::fs::create_dir_all(&modules).unwrap();
    std::fs::write(modules.join("hatches.rs"), "pub type ExactHatches = ();\n").unwrap();
    let text = contract::native::rust_hatches(&app.0, &app.manifest(), "android")
        .unwrap()
        .unwrap();
    for (word, key) in [
        ("v2", "V2"),
        ("v-2", "V_2"),
        ("v--2", "V__2"),
        ("v-", "V_"),
        ("v--", "V__"),
        ("self", "_Self"),
        ("self-", "Self_"),
    ] {
        assert!(
            text.contains(&format!("{word:?} => Some(HatchKey::{key}),")),
            "{text}"
        );
    }
    let file = app.0.join("keys.rs");
    std::fs::write(&file, text).unwrap();
    let output = std::process::Command::new("rustc")
        .arg("-Dwarnings")
        .arg("--crate-type=lib")
        .arg("--out-dir")
        .arg(&app.0)
        .arg(file)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_data_attribute_name_cannot_shadow_subtraction_in_a_template() {
    let ambiguous =
        "component App\n  state data-v = 4\n  state data-v-2 = 9\n  view\n    text `${data-v-2}`\n";
    let error = contract::compile(ambiguous).unwrap_err();
    assert!(error.id.starts_with("syntax-expected"), "{error}");
    let r = boot("component App\n  state data-v = 4\n  view\n    text `${data-v-2}` testId=\"result\" data-v-2=\"word\"\n");
    let key = r.kernel().find_by_test_id("result")[0];
    assert_eq!(
        r.kernel().node_by_key(key).unwrap().props.str(PropId::Text),
        Some("2")
    );
}

#[test]
fn loader_refusals_still_report_undeclared_data_words() {
    // Unknown `param.*` in `params::rewrite`.
    let unknown_param = App::new(
        "loader-data-param",
        "",
        "column data-state=\"on\" padding=\"param.unknown\"",
    );
    let errors = unknown_param.compile().unwrap_err();
    let ids: Vec<&str> = errors.iter().map(|e| e.id.as_str()).collect();
    assert!(ids.contains(&"bake-undeclared-data"), "{ids:?}");
    assert!(ids.contains(&"forma-param-unknown"), "{ids:?}");

    // Missing `use` file in `load_entries`.
    let missing_use = App::new("loader-data-use", "", "column data-state=\"on\"");
    std::fs::write(
        missing_use.0.join("app.contract"),
        "use Missing from \"./missing.contract\"\ncomponent App\n  view\n    column data-state=\"on\"\n      Missing()\n",
    )
    .unwrap();
    let errors = missing_use.compile().unwrap_err();
    let ids: Vec<&str> = errors.iter().map(|e| e.id.as_str()).collect();
    assert!(ids.contains(&"bake-undeclared-data"), "{ids:?}");
    assert!(
        ids.iter().any(|id| id.starts_with("contract-use-")),
        "{ids:?}"
    );

    // Bad design file (e.g., retired `.tamber` filename causes a loader refusal).
    let bad_design = App::new("loader-data-design", "", "column data-state=\"on\"");
    std::fs::write(bad_design.0.join("app.tamber"), "forma t\n").unwrap();
    let errors = bad_design.compile().unwrap_err();
    let ids: Vec<&str> = errors.iter().map(|e| e.id.as_str()).collect();
    assert!(ids.contains(&"bake-undeclared-data"), "{ids:?}");
    assert!(ids.contains(&"forma-name"), "{ids:?}");
}
