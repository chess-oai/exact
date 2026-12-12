//! LLP 1021 D1/D2 (#3617): `popover` takes HTML's four values (`""`, `"auto"`,
//! `"hint"`, `"manual"`). Lowering refuses any other word in three forms of
//! the attribute's expression (a string literal, a string literal among
//! `value_leaves` or a `some(…)` leaf's payload leaves, and a member of an
//! `enum` or `option<enum>` expression type), leaves names/calls/interpolated
//! templates/unused components unchecked, and keeps `interestfor` refused.

use crate::source::{boxed, NoData};
use exact_kernel::{Kernel, PropId};
use exact_runner::Runner;
use serde_json::Value;
use std::process::Command;

fn assert_refused_value(source: &str, bad: &str) {
    let err = contract::compile(source).expect_err(&format!("expected refusal for:\n{source}"));
    assert_eq!(err.id, "lower-attr-value", "{err}\nsource:\n{source}");
    for expected in [
        bad,
        "\"\"",
        "\"auto\"",
        "\"hint\"",
        "\"manual\"",
        "tooltip",
        "independent auto popovers",
        "browser without \"hint\"",
    ] {
        assert!(
            err.message.contains(expected),
            "missing `{expected}` in: {}\nsource:\n{source}",
            err.message
        );
    }
}

fn app_with_popover(expr: &str) -> String {
    format!(
        r#"enum PopKind
  "auto"
  "tip"

enum GoodKind
  ""
  "auto"
  "hint"
  "manual"

fn badFn(): string = "bogus"
fn tail(): string = "gus"

component App
  state on = false
  state flag = false
  state raw = "bogus"
  state mixed = "Hint"
  state plain = "gus"
  state opt: option<string> = none
  state kind: enum<"auto", "tip"> = "auto"
  state optKind: option<enum<"auto", "tip">> = none
  state namedKind: PopKind = "auto"
  state optNamedKind: option<PopKind> = none
  state goodEnum: enum<"auto", "hint"> = "hint"
  state goodAll: GoodKind = "hint"
  state goodOptEnum: option<enum<"auto", "hint">> = none
  derive badDerive = (on ? "bogus" : "hint")
  view
    column
      view popover={expr}
        text "x"
"#
    )
}

#[test]
fn popover_refuses_bad_words_in_the_three_checked_forms() {
    // Issue #3617's second file builds without `interestfor` and keeps `interestfor` refused.
    let issue_without_interestfor = r#"component App
  view
    main
      button popovertarget="tip" aria-label="Save"
        text "Save"
      view id="tip" testId="tip" popover="hint" role="tooltip"
        text "Save the draft"
"#;
    let plan = contract::compile(issue_without_interestfor).unwrap_or_else(|e| panic!("{e}"));
    let r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let tip = r.kernel().find_by_test_id("tip")[0];
    assert_eq!(
        r.kernel()
            .node_by_key(tip)
            .unwrap()
            .props
            .str(PropId::Popover),
        Some("hint")
    );

    let issue_with_interestfor = r#"component App
  view
    main
      button popovertarget="tip" interestfor="tip" aria-label="Save"
        text "Save"
      view id="tip" popover="hint" role="tooltip"
        text "Save the draft"
"#;
    let err = contract::compile(issue_with_interestfor).unwrap_err();
    assert_eq!(err.id, "lower-unknown-attr", "{err}");
    assert!(err.message.contains("interestfor"), "{err}");

    // Form (1) literals & constant templates, Form (2) `value_leaves` and `some(…)`
    // payload leaves (including unreachable arms), Form (3) `enum` and `option<enum>`.
    for (expr, bad) in [
        ("\"bogus\"", "bogus"),
        ("\"Hint\"", "Hint"),
        ("\"AUTO\"", "AUTO"),
        ("\" auto\"", " auto"),
        ("`bogus`", "bogus"),
        ("`bo${\"gus\"}`", "bogus"),
        // Constant-folded template interpolation becomes a literal before `check_prop_value` runs
        // (contrast with runtime state interpolation `` `bo${plain}` `` below, which stays unchecked).
        ("`bo${tail()}`", "bogus"),
        ("(on ? \"bogus\" : \"hint\")", "bogus"),
        ("(false ? \"bogus\" : \"hint\")", "bogus"),
        ("(on ? \"auto\" : \"bogus\")", "bogus"),
        ("some(\"bogus\")", "bogus"),
        ("(on ? some(\"bogus\") : none)", "bogus"),
        ("(on ? some(flag ? \"bogus\" : \"hint\") : none)", "bogus"),
        (
            "match opt { case some(_) => \"bogus\", case none => \"hint\" }",
            "bogus",
        ),
        (
            "match opt { case some(_) => \"hint\", case none => \"bogus\" }",
            "bogus",
        ),
        (
            "match opt { case some(_) => some(\"bogus\"), case none => none }",
            "bogus",
        ),
        (
            "match some(\"bogus\") { case some(v) => v, case none => \"hint\" }",
            "bogus",
        ),
        ("kind", "tip"),
        ("(on ? some(kind) : none)", "tip"),
        ("some(kind)", "tip"),
        ("optKind", "tip"),
        ("namedKind", "tip"),
        ("(on ? some(namedKind) : none)", "tip"),
        ("optNamedKind", "tip"),
    ] {
        assert_refused_value(&app_with_popover(expr), bad);
    }

    // Components used by the root: substituted literal and enum-typed props are refused.
    let used_inline_enum_prop = r#"component App
  state kind: enum<"auto", "tip"> = "auto"
  view
    Card(kind=kind)

component Card
  props
    kind: enum<"auto", "tip">
  view
    view popover=kind
      text "x"
"#;
    assert_refused_value(used_inline_enum_prop, "tip");

    let used_named_enum_prop = r#"enum PopKind
  "auto"
  "tip"

component App
  state kind: PopKind = "auto"
  view
    Card(kind=kind)

component Card
  props
    kind: PopKind
  view
    view popover=kind
      text "x"
"#;
    assert_refused_value(used_named_enum_prop, "tip");

    let used_literal_prop = r#"component App
  view
    column
      Card(pop="bogus")
      Card(pop="bogus")

component Card
  props
    pop: string
  view
    view popover=pop
      text "x"
"#;
    let literal_errs = contract::compile_path_source_all(
        std::path::Path::new("app.contract"),
        used_literal_prop,
        false,
    )
    .map(|_| ())
    .expect_err("expected both Card(pop=\"bogus\") call sites to be refused");
    assert_eq!(
        literal_errs
            .iter()
            .map(|e| (e.id.as_str(), e.span.line))
            .collect::<Vec<_>>(),
        vec![("lower-attr-value", 4), ("lower-attr-value", 5)],
        "{literal_errs:#?}"
    );

    let used_opt_enum_prop = r#"component App
  state on = false
  state kind: enum<"auto", "tip"> = "auto"
  view
    column
      Card(pop=(on ? some(kind) : none))
      Card(pop=(on ? some(kind) : none))

component Card
  props
    pop: option<enum<"auto", "tip">>
  view
    view popover=pop
      text "x"
"#;
    let enum_errs = contract::compile_path_source_all(
        std::path::Path::new("app.contract"),
        used_opt_enum_prop,
        false,
    )
    .map(|_| ())
    .expect_err("expected both Card(pop=(on ? some(kind) : none)) call sites to be refused");
    assert_eq!(
        enum_errs
            .iter()
            .map(|e| (e.id.as_str(), e.span.line))
            .collect::<Vec<_>>(),
        vec![("lower-attr-value", 6), ("lower-attr-value", 7)],
        "{enum_errs:#?}"
    );

    // Non-string / non-option<string> expressions still fail with `lower-attr-type`.
    for expr in ["42", "true", "some(42)", "some(true)"] {
        let src = app_with_popover(expr);
        let err = contract::compile(&src).expect_err(&format!("expected type refusal for {expr}"));
        assert_eq!(err.id, "lower-attr-type", "{expr}: {err}");
    }
}

#[test]
fn popover_admits_the_four_values_and_unchecked_forms() {
    for expr in [
        "\"\"",
        "\"auto\"",
        "\"hint\"",
        "\"manual\"",
        "none",
        "some(\"\")",
        "some(\"auto\")",
        "some(\"hint\")",
        "some(\"manual\")",
        "(on ? \"hint\" : \"auto\")",
        "(on ? some(\"hint\") : none)",
        "goodEnum",
        "goodAll",
        "goodOptEnum",
        "raw",
        "mixed",
        "(on ? some(raw) : none)",
        "opt",
        "(on ? kind : \"hint\")",
        "(on ? namedKind : \"hint\")",
        "badDerive",
        "badFn()",
        "`bo${plain}`",
        "(on ? `bo${plain}` : \"hint\")",
        "match (on ? some(\"bogus\") : none) { case some(_) => \"auto\", case none => \"hint\" }",
        "match opt { case some(v) => v, case none => \"hint\" }",
    ] {
        let src = app_with_popover(expr);
        contract::compile(&src).unwrap_or_else(|e| panic!("{expr}: {e}"));
    }

    // `option<string>` and `string` component props (used or unused) build cleanly.
    let props_and_unused_dynamic = r#"component App
  state raw = "bogus"
  state opt: option<string> = none
  view
    column
      OptCard(pop=opt)
      OptCard(pop=none)
      StrCard(pop=raw)

component OptCard
  props
    pop: option<string>
  view
    view popover=pop
      text "x"

component StrCard
  props
    pop: string
  view
    view popover=pop
      text "x"

component UnusedDynamic
  props
    pop: string
  view
    view popover=pop
      text "never lowered"
"#;
    contract::compile(props_and_unused_dynamic).unwrap_or_else(|e| panic!("{e}"));

    // An unused component with a literal invalid `popover` word is refused at build (LLP 1156.005 D3).
    let unused_literal = format!(
        "{props_and_unused_dynamic}\ncomponent UnusedLiteral\n  view\n    view popover=\"bogus\"\n      text \"never lowered\"\n"
    );
    let err = contract::compile(&unused_literal).expect_err("unused literal popover should refuse");
    assert_eq!(err.id, "lower-attr-value", "{err}");
}

#[test]
fn vocab_popover_lists_the_four_values() {
    let text = Command::new(env!("CARGO_BIN_EXE_contract"))
        .args(["vocab", "popover"])
        .output()
        .unwrap();
    assert!(text.status.success(), "{text:?}");
    let out = String::from_utf8(text.stdout).unwrap();

    let json_out = Command::new(env!("CARGO_BIN_EXE_contract"))
        .args(["vocab", "--json", "popover"])
        .output()
        .unwrap();
    assert!(json_out.status.success(), "{json_out:?}");
    let doc: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    let accepts = doc["attribute"]["accepts"]
        .as_str()
        .expect("vocab --json popover should include accepts");

    for surface in [out.as_str(), accepts] {
        for expected in [
            "\"\"",
            "\"auto\"",
            "\"hint\"",
            "\"manual\"",
            "tooltip",
            "ancestors",
            "dismissed hint",
            "independent auto popovers",
            "leaving manual popovers open",
            "browser without \"hint\"",
        ] {
            assert!(
                surface.contains(expected),
                "missing `{expected}` in: {surface}"
            );
        }
        assert!(
            !surface.contains("hides other open popovers")
                && !surface.contains("iOS currently reads"),
            "unexpected stale claim in: {surface}"
        );
    }
}
