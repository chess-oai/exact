//! Literal `anchor()` insets passed through component parameters (LLP 1021 D2).

use crate::scratch::Scratch;
use exact_kernel::StyleId;
use exact_plan::BindingKind;
use std::path::Path;

fn has_style(plan: &exact_plan::Plan, row: StyleId) -> bool {
    plan.bindings
        .iter()
        .any(|b| b.kind == BindingKind::Style && b.id == row as u16)
}

fn diag(err: &contract::CompileError) -> (&str, &str, u32, u32) {
    (&err.id, &err.message, err.span.line, err.span.col)
}

fn at(err: &contract::CompileError) -> (&str, u32, u32) {
    (&err.id, err.span.line, err.span.col)
}

fn ids(list: &[contract::CompileError]) -> Vec<&str> {
    list.iter().map(|e| e.id.as_str()).collect()
}

fn term_err(src: &str) -> String {
    contract::compile_terminal(src).unwrap_err().id
}

#[test]
fn literal_anchor_prop_matches_written_bytes() {
    for (side, val) in [("top", "anchor(bottom)"), ("bottom", "anchor(top)")] {
        let attrs = format!("id=\"card\" popover=\"auto\" left=14 right=14 {side}");
        let written_card = format!(
            "component App\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column {attrs}=\"{val}\" position-try-fallbacks=\"flip-block\"\n      text \"hi\"\n"
        );
        let prop_card = format!(
            "component App\n  view\n    column\n      Card(pos=\"{val}\")\ncomponent Card\n  props\n    pos: string\n  view\n    column {attrs}=pos position-try-fallbacks=\"flip-block\"\n      text \"hi\"\n"
        );
        assert_eq!(
            contract::compile(&prop_card).unwrap().encode(),
            contract::compile(&written_card).unwrap().encode(),
            "Card {side}={val}"
        );

        let written_outer = format!(
            "component App\n  view\n    column\n      Outer()\ncomponent Outer\n  view\n    Card()\ncomponent Card\n  view\n    column {attrs}=\"{val}\" position-try-fallbacks=\"flip-block\"\n      text \"hi\"\n"
        );
        let prop_outer = format!(
            "component App\n  view\n    column\n      Outer(pos=\"{val}\")\ncomponent Outer\n  props\n    pos: string\n  view\n    Card(pos=pos)\ncomponent Card\n  props\n    pos: string\n  view\n    column {attrs}=pos position-try-fallbacks=\"flip-block\"\n      text \"hi\"\n"
        );
        assert_eq!(
            contract::compile(&prop_outer).unwrap().encode(),
            contract::compile(&written_outer).unwrap().encode(),
            "Outer->Card {side}={val}"
        );
    }
}

#[test]
fn refused_anchor_prop_matches_written_diagnostic() {
    for (label, val, attrs) in [
        (
            "calc",
            "calc(anchor(bottom) + 8px)",
            "popover=\"auto\" left=14 right=14 top=pos",
        ),
        ("left", "anchor(center)", "popover=\"auto\" top=14 left=pos"),
        (
            "absolute",
            "anchor(bottom)",
            "popover=\"auto\" position=\"absolute\" top=pos",
        ),
    ] {
        let prop_src = format!(
            "component App\n  view\n    column\n      Card(pos=\"{val}\")\ncomponent Card\n  props\n    pos: string\n  view\n    column {attrs}\n"
        );
        let written_src = prop_src
            .replace(&format!("pos=\"{val}\""), "pos=\"unused\"")
            .replace("=pos", &format!("=\"{val}\""));
        let prop_err = contract::compile(&prop_src).expect_err(label);
        let written_err = contract::compile(&written_src).expect_err(label);
        assert_eq!(prop_err.id, "lower-anchor-inset", "{label}: {prop_err}");
        assert_eq!(diag(&prop_err), diag(&written_err), "{label}");
    }
}

#[test]
fn anchor_insets_refuse_none_popover_prop() {
    let written = "component App\n  view\n    column\n      Card(pop=none)\ncomponent Card\n  props\n    pop: option<string>\n  view\n    column popover=pop top=\"anchor(bottom)\"\n";
    let prop = "component App\n  view\n    column\n      Card(pos=\"anchor(bottom)\", pop=none)\ncomponent Card\n  props\n    pos: string\n    pop: option<string>\n  view\n    column popover=pop top=pos\n";
    for (label, src) in [("written", written), ("prop", prop)] {
        let err = contract::compile(src).expect_err(label);
        assert_eq!(err.id, "lower-anchor-inset", "{label}: {err}");
        assert!(
            err.message
                .contains("placement outside the popover's own box"),
            "{label}: {err}"
        );
    }
    let valid = "component App\n  view\n    column\n      Card(pos=\"anchor(bottom)\", pop=some(\"auto\"))\ncomponent Card\n  props\n    pos: string\n    pop: option<string>\n  view\n    column popover=pop top=pos\n";
    assert!(has_style(
        &contract::compile(valid).unwrap(),
        StyleId::AnchorTop
    ));
    let refused =
        "component App\n  view\n    column\n      column popover=none top=\"anchor(bottom)\"\n";
    assert_eq!(
        contract::compile(refused).unwrap_err().id,
        "lower-anchor-inset"
    );
}

#[test]
fn pruned_branches_and_discarded_slots_keep_their_behaviour() {
    let term_pruned = "component App\n  view\n    column\n      if false\n        column popover=\"auto\" left=\"1ch\" right=\"1ch\" top=`anchor(bottom)`\n";
    let err = contract::compile_terminal(term_pruned).unwrap_err();
    assert_eq!(
        (err.id.as_str(), err.span.line),
        ("terminal-anchor-inset", 5)
    );

    let prop_pruned = "component App\n  view\n    column\n      if false\n        Card(pos=\"anchor(left)\")\ncomponent Card\n  props\n    pos: string\n  view\n    column popover=\"auto\" top=pos\n";
    contract::compile(prop_pruned).expect("pruned invalid anchor prop builds");

    let tpl_prop_pruned = "component App\n  view\n    column\n      if false\n        Card(side=\"left\")\ncomponent Card\n  props\n    side: string\n  view\n    column popover=\"auto\" top=`anchor(${side})`\n";
    contract::compile(tpl_prop_pruned).expect("pruned invalid anchor template prop builds");

    let discarded = "component App\n  view\n    column\n      Discard()\n        column popover=\"auto\" left=\"1ch\" right=\"1ch\" top=\"anchor(bottom)\"\ncomponent Discard\n  slot\n  view\n    text \"hi\"\n";
    contract::compile_terminal(discarded).expect("discarded slot drops before terminal admission");
}

#[test]
fn anchor_insets_align_inline_and_named_enums() {
    let valid_accompanying = "component App\n  view\n    column\n      Card(left=\"1ch\", fallback=\"flip-block\")\ncomponent Card\n  props\n    left: enum<\"1ch\", \"2ch\">\n    fallback: enum<\"flip-block\", \"none\">\n  view\n    column popover=\"auto\" left=left top=\"anchor(bottom)\" position-try-fallbacks=fallback\n";
    let written_accompanying = "component App\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column popover=\"auto\" left=\"1ch\" top=\"anchor(bottom)\" position-try-fallbacks=\"flip-block\"\n";
    assert_eq!(
        contract::compile(valid_accompanying).unwrap().encode(),
        contract::compile(written_accompanying).unwrap().encode(),
        "valid accompanying inline enum props match written literals"
    );

    let bad_accompanying = "component App\n  view\n    column\n      Card(left=\"10%\", fallback=\"flip-inline\")\ncomponent Card\n  props\n    left: enum<\"1ch\", \"10%\">\n    fallback: enum<\"flip-block\", \"flip-inline\">\n  view\n    column popover=\"auto\" left=left top=\"anchor(bottom)\" position-try-fallbacks=fallback\n";
    let errors =
        contract::compile_path_source_all(Path::new("app.contract"), bad_accompanying, false)
            .err()
            .expect("invalid inline enum insets and fallbacks are refused");
    assert_eq!(errors.len(), 2, "{errors:?}");
    for (error, name) in errors.iter().zip(["left", "position-try-fallbacks"]) {
        assert_eq!(error.id, "lower-anchor-inset", "{error}");
        assert!(error.message.contains(name), "{error}");
    }

    let written_inset = "component App\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column popover=\"auto\" top=\"anchor(bottom)\"\n";
    let enum_inset = "component App\n  view\n    column\n      Card(pos=\"anchor(bottom)\")\ncomponent Card\n  props\n    pos: enum<\"anchor(top)\", \"anchor(bottom)\">\n  view\n    column popover=\"auto\" top=pos\n";
    let named_enum = "enum Edge\n  \"anchor(top)\"\n  \"anchor(bottom)\"\ncomponent App\n  view\n    column\n      Card(pos=\"anchor(bottom)\")\ncomponent Card\n  props\n    pos: Edge\n  view\n    column popover=\"auto\" top=pos\n";
    let written_plan = contract::compile(written_inset).expect("written anchor builds");
    let inline_plan = contract::compile(enum_inset).expect("inline enum builds anchor inset");
    let named_plan = contract::compile(named_enum).expect("named enum builds anchor inset");
    assert!(has_style(&inline_plan, StyleId::AnchorTop));
    assert!(!has_style(&inline_plan, StyleId::Top));
    assert!(has_style(&named_plan, StyleId::AnchorTop));
    assert!(!has_style(&named_plan, StyleId::Top));
    assert_eq!(inline_plan.encode(), written_plan.encode());
    assert_eq!(term_err(enum_inset), "terminal-anchor-inset");
    assert_eq!(term_err(named_enum), "terminal-anchor-inset");

    let non_popover_inline = "component App\n  view\n    column\n      Card(pos=\"anchor(bottom)\")\ncomponent Card\n  props\n    pos: enum<\"anchor(top)\", \"anchor(bottom)\">\n  view\n    column top=pos\n";
    let non_popover_named = "enum Edge\n  \"anchor(top)\"\n  \"anchor(bottom)\"\ncomponent App\n  view\n    column\n      Card(pos=\"anchor(bottom)\")\ncomponent Card\n  props\n    pos: Edge\n  view\n    column top=pos\n";
    let inline_err =
        contract::compile(non_popover_inline).expect_err("non-popover inline enum refused");
    let named_err =
        contract::compile(non_popover_named).expect_err("non-popover named enum refused");
    assert_eq!(inline_err.id, "lower-anchor-inset");
    assert_eq!(inline_err.message, named_err.message);
}

#[test]
fn anchor_insets_report_at_component_attribute() {
    let prop_src = "component App\n  view\n    column\n      Page()\ncomponent Page\n  view\n    column\n      Card(pos=\"4px\")\n      Card(\n        pos=\"anchor(bottom)\"\n      )\ncomponent Card\n  props\n    pos: string\n  view\n    column top=pos\n";
    let written_src = prop_src
        .replace("pos=\"anchor(bottom)\"", "pos=\"unused\"")
        .replace("top=pos", "top=\"anchor(bottom)\"");
    let errs = contract::compile_path_source_all(Path::new("app.contract"), prop_src, false)
        .err()
        .expect("refused");
    assert_eq!(errs.len(), 1, "{errs:?}");
    let written_err = contract::compile(&written_src).unwrap_err();
    assert_eq!(at(&errs[0]), ("lower-anchor-inset", 16, 12));
    assert_eq!(diag(&errs[0]), diag(&written_err));

    let abs_src = "component App\n  view\n    column\n      Page()\ncomponent Page\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column popover=\"auto\" position=\"absolute\" top=\"anchor(bottom)\"\n";
    let abs_err = contract::compile(abs_src).unwrap_err();
    assert_eq!(at(&abs_err), ("lower-anchor-inset", 11, 27), "{abs_err}");
}

#[test]
fn terminal_profile_keeps_refusals_and_preview_warnings() {
    let prop_card = "component App\n  view\n    column\n      Card(pos=\"anchor(bottom)\")\ncomponent Card\n  props\n    pos: string\n  view\n    column popover=\"auto\" left=\"1ch\" right=\"1ch\" top=pos\n";
    let written_card = "component App\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column popover=\"auto\" left=\"1ch\" right=\"1ch\" top=\"anchor(bottom)\"\n";
    let dir = Scratch::new(format!("exact2-anchor-prop-term-{}", std::process::id()));
    std::fs::write(
        dir.join("app.json"),
        r#"{"app": {"id": "dev.test.anchor", "name": "Anchor"}, "host": {"web": {}}}"#,
    )
    .unwrap();
    let path = dir.at("app.contract");
    let run = |src: &str| {
        std::fs::write(&path, src).unwrap();
        contract::compile_path_advised(
            &path,
            false,
            contract_lower::Profile::Terminal,
            contract_lower::MAX_WARNINGS,
        )
        .compiled
    };

    let (res, warns) = run(prop_card);
    res.expect("prop anchor builds in terminal preview");
    assert_eq!(ids(&warns), ["terminal-anchor-inset"]);

    let (res, warns) = run(written_card);
    res.expect("written builds in terminal preview");
    assert_eq!(ids(&warns), ["terminal-anchor-inset"]);

    let arity = |src: &str| {
        format!(
            "fn f(x: number): number = x\n{}",
            src.replacen("  view\n", "  state bad = f()\n  view\n", 1)
        )
    };
    let (res, warns) = run(&arity(written_card));
    assert_eq!(ids(&res.err().unwrap()), ["type-arity"]);
    assert_eq!(ids(&warns), ["terminal-anchor-inset"]);

    let (res, warns) = run(&arity(prop_card));
    assert_eq!(ids(&res.err().unwrap()), ["type-arity"]);
    assert_eq!(ids(&warns), ["terminal-anchor-inset"]);

    assert_eq!(term_err(prop_card), "terminal-anchor-inset");
    assert_eq!(term_err(written_card), "terminal-anchor-inset");

    // Parameter-supplied pixel lengths are caught by terminal admission after component expansion.
    let prop_len = "component App\n  view\n    column\n      Card(h=30)\ncomponent Card\n  props\n    h: number\n  view\n    column height=h\n      text \"hi\"\n";
    assert_eq!(term_err(prop_len), "terminal-length");

    // A prop-guarded pixel branch whose condition expands to false is admitted.
    let prop_dead_len = "component App\n  view\n    column\n      Card(dense=false)\ncomponent Card\n  props\n    dense: bool\n  view\n    column height=(dense ? 30 : \"1lh\")\n      text \"hi\"\n";
    contract::compile_terminal(prop_dead_len).expect("dead pixel arm after prop expansion builds");

    // Constant templates (direct, fn-backed, and prop-supplied) agree with written literals on
    // terminal admission and preview.
    let direct_tpl = "component App\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column popover=\"auto\" left=\"1ch\" right=\"1ch\" top=`anchor(bottom)`\n";
    let fn_tpl = "fn edge(): string = \"bottom\"\ncomponent App\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column popover=\"auto\" left=\"1ch\" right=\"1ch\" top=`anchor(${edge()})`\n";
    let prop_tpl = "component App\n  view\n    column\n      Card(side=\"bottom\")\ncomponent Card\n  props\n    side: string\n  view\n    column popover=\"auto\" left=\"1ch\" right=\"1ch\" top=`anchor(${side})`\n";

    for (label, src) in [
        ("direct-tpl", direct_tpl),
        ("fn-tpl", fn_tpl),
        ("prop-tpl", prop_tpl),
    ] {
        assert_eq!(term_err(src), "terminal-anchor-inset", "{label}");
        let (res, warns) = run(src);
        res.unwrap_or_else(|e| panic!("{label}: {e:?}"));
        assert_eq!(ids(&warns), ["terminal-anchor-inset"], "{label}");
        let (res, warns) = run(&arity(src));
        assert_eq!(ids(&res.err().unwrap()), ["type-arity"], "{label}");
        assert_eq!(ids(&warns), ["terminal-anchor-inset"], "{label}");
    }

    let overridden_tpl = "component App\n  view\n    column\n      column popover=\"auto\" left=\"1ch\" right=\"1ch\" top=`anchor(bottom)` inset=\"1lh\"\n";
    contract::compile_terminal(overridden_tpl).expect("overridden template anchor builds");
}

#[test]
fn constant_template_anchor_insets_match_written_literals() {
    for (side, edge) in [("top", "bottom"), ("bottom", "top"), ("top", "center")] {
        let attrs = format!("id=\"card\" popover=\"auto\" left=14 right=14 {side}");
        let written = format!(
            "component App\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column {attrs}=\"anchor({edge})\" position-try-fallbacks=\"flip-block\"\n      text \"hi\"\n"
        );
        let direct_tpl = format!(
            "component App\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column {attrs}=`anchor({edge})` position-try-fallbacks=\"flip-block\"\n      text \"hi\"\n"
        );
        let prop_tpl = format!(
            "component App\n  view\n    column\n      Card(side=\"{edge}\")\ncomponent Card\n  props\n    side: string\n  view\n    column {attrs}=`anchor(${{side}})` position-try-fallbacks=\"flip-block\"\n      text \"hi\"\n"
        );
        let inline_enum_tpl = format!(
            "component App\n  view\n    column\n      Card(side=\"{edge}\")\ncomponent Card\n  props\n    side: enum<\"top\", \"bottom\", \"center\">\n  view\n    column {attrs}=`anchor(${{side}})` position-try-fallbacks=\"flip-block\"\n      text \"hi\"\n"
        );
        let fn_tpl = format!(
            "fn chosen(): string = \"{edge}\"\ncomponent App\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column {attrs}=`anchor(${{chosen()}})` position-try-fallbacks=\"flip-block\"\n      text \"hi\"\n"
        );
        let enum_fn_tpl = format!(
            "enum Edge\n  \"top\"\n  \"bottom\"\n  \"center\"\nfn chosen(): Edge = \"{edge}\"\ncomponent App\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column {attrs}=`anchor(${{chosen()}})` position-try-fallbacks=\"flip-block\"\n      text \"hi\"\n"
        );
        let enum_fn_written = format!(
            "enum Edge\n  \"top\"\n  \"bottom\"\n  \"center\"\nfn chosen(): Edge = \"{edge}\"\ncomponent App\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column {attrs}=\"anchor({edge})\" position-try-fallbacks=\"flip-block\"\n      text \"hi\"\n"
        );
        let expected = contract::compile(&written).unwrap().encode();
        for (label, src) in [
            ("direct", direct_tpl),
            ("prop", prop_tpl),
            ("inline-enum", inline_enum_tpl),
            ("fn", fn_tpl),
        ] {
            let plan = contract::compile(&src).unwrap_or_else(|e| panic!("{label} {side}: {e}"));
            let row = if side == "top" {
                StyleId::AnchorTop
            } else {
                StyleId::AnchorBottom
            };
            assert!(has_style(&plan, row), "{label} {side}");
            assert_eq!(plan.encode(), expected, "{label} {side}={edge}");
        }
        assert_eq!(
            contract::compile(&enum_fn_tpl).unwrap().encode(),
            contract::compile(&enum_fn_written).unwrap().encode(),
            "enum-fn {side}={edge}"
        );
    }

    // Constant template accompanying inset matches a written length alongside a template anchor().
    let written_accompanying = "component App\n  view\n    column\n      Card()\ncomponent Card\n  view\n    column popover=\"auto\" left=\"14px\" right=14 top=\"anchor(bottom)\"\n      text \"hi\"\n";
    let tpl_accompanying = "component App\n  view\n    column\n      Card(x=14, side=\"bottom\")\ncomponent Card\n  props\n    x: number\n    side: string\n  view\n    column popover=\"auto\" left=`${x}px` right=14 top=`anchor(${side})`\n      text \"hi\"\n";
    assert_eq!(
        contract::compile(tpl_accompanying).unwrap().encode(),
        contract::compile(written_accompanying).unwrap().encode()
    );

    // Invalid constant templates produce the exact same diagnostics as written string literals.
    for (label, tpl_val, written_val, attrs) in [
        (
            "calc",
            "`calc(anchor(${side}) + 8px)`",
            "\"calc(anchor(bottom) + 8px)\"",
            "popover=\"auto\" left=14 right=14 top=VAL",
        ),
        (
            "left",
            "`anchor(${side})`",
            "\"anchor(bottom)\"",
            "popover=\"auto\" top=14 left=VAL",
        ),
        (
            "non-popover",
            "`anchor(${side})`",
            "\"anchor(bottom)\"",
            "left=14 right=14 top=VAL",
        ),
        (
            "absolute",
            "`anchor(${side})`",
            "\"anchor(bottom)\"",
            "popover=\"auto\" position=\"absolute\" top=VAL",
        ),
    ] {
        let tpl_src = format!(
            "component App\n  view\n    column\n      Card(side=\"bottom\")\ncomponent Card\n  props\n    side: string\n  view\n    column {}\n",
            attrs.replace("VAL", tpl_val)
        );
        let written_src = format!(
            "component App\n  view\n    column\n      Card(side=\"bottom\")\ncomponent Card\n  props\n    side: string\n  view\n    column {}\n",
            attrs.replace("VAL", written_val)
        );
        let tpl_err = contract::compile(&tpl_src).expect_err(label);
        let written_err = contract::compile(&written_src).expect_err(label);
        assert_eq!(tpl_err.id, "lower-anchor-inset", "{label}: {tpl_err}");
        assert_eq!(diag(&tpl_err), diag(&written_err), "{label}");
    }
}

#[test]
fn non_literal_prop_forms_stay_unchanged() {
    let cond_tpl = "component App\n  state on = false\n  view\n    column\n      column popover=\"auto\" left=14 right=14 top=(on ? `anchor(bottom)` : \"4px\")\n";
    let err = contract::compile(cond_tpl).unwrap_err();
    assert_eq!(at(&err), ("lower-anchor-inset", 5, 56), "{err:?}");
    assert!(err.message.contains("conditional or bound"), "{err}");

    let cond = "component App\n  state on = false\n  view\n    column\n      Card(pos=(on ? \"anchor(bottom)\" : \"4px\"))\ncomponent Card\n  props\n    pos: string\n  view\n    column popover=\"auto\" left=14 right=14 top=pos\n";
    let err = contract::compile(cond).unwrap_err();
    assert_eq!(at(&err), ("lower-anchor-inset", 5, 22), "{err:?}");

    let state = "component App\n  state chosen = \"anchor(bottom)\"\n  view\n    column\n      Card(pos=chosen)\ncomponent Card\n  props\n    pos: string\n  view\n    column popover=\"auto\" left=14 right=14 top=pos\n";
    let plan = contract::compile(state).expect("state-bound prop compiles");
    assert!(has_style(&plan, StyleId::Top));
    assert!(!has_style(&plan, StyleId::AnchorTop));

    let state_tpl = "component App\n  state side = \"bottom\"\n  view\n    column\n      column popover=\"auto\" left=14 right=14 top=`anchor(${side})`\n";
    let plan = contract::compile(state_tpl).expect("state-bound template compiles");
    assert!(has_style(&plan, StyleId::Top));
    assert!(!has_style(&plan, StyleId::AnchorTop));
}
