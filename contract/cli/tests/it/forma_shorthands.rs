//! Missing Forma token diagnostics across shorthands, CSS math, grid tracks,
//! conditional arms, and substituted component props (LLP 1121 D3).

use crate::scratch::Scratch;

fn app(name: &str, files: &[(&str, &str)]) -> Scratch {
    let dir = Scratch::new(format!("exact2-shorthands-{name}-{}", std::process::id()));
    for (file, text) in files {
        let path = dir.join(file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, text).unwrap();
    }
    dir.at("app.contract")
}

#[test]
fn shorthands_report_missing_tokens_and_keep_malformed_refusals() {
    const DESIGN: &str = "forma t\n\ntheme\n  ink = #111111\n  space.row = 12px\n";
    // Multi-value box shorthands, flex, columns, column-rule-width,
    // vertical-align, border/column-rule and text-decoration report
    // `forma-unknown-token` quoting the authored literal.
    let box_and_layout = r#"component App
  view
    column
      view padding="0 space.missing"
      view margin="space.a space.b"
      view inset="0 space.missing"
      view gap="0 space.missing"
      view border-radius="4px space.r"
      view border-width="1px space.w"
      view border-color="red ink.missing"
      view padding-inline="0 space.missing"
      view margin-inline="0 space.missing"
      view inset-inline="0 space.missing"
      view -exact-directional-layout-margins="0 space.missing"
      view flex="1 space.basis"
      view columns="2 space.missing"
      view column-rule-width="space.rule"
      text
        image "https://example.com/x.png" alt="x" vertical-align="space.up"
"#;
    let border_and_decor = r#"component App
  view
    column
      view border="space.thin solid red"
      view border-top="1px solid ink.missing"
      view column-rule="1px solid ink.missing"
      text "b" text-decoration="underline ink.missing"
      text "c" text-decoration="underline red space.thin"
      text "d" text-decoration="underline calc(space.thin * 2)"
"#;
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![("app.contract", box_and_layout)];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("shorthand-box-missing-{mode}"), &files);
        let errors = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert_eq!(errors.len(), 16, "{mode}: {errors:#?}");
        assert!(
            errors.iter().all(|e| e.id == "forma-unknown-token"),
            "{mode}: {errors:#?}"
        );
        for snippet in [
            "padding=\"0 space.missing\"",
            "flex=\"1 space.basis\"",
            "columns=\"2 space.missing\"",
            "column-rule-width=\"space.rule\"",
            "vertical-align=\"space.up\"",
        ] {
            assert!(
                errors.iter().any(|e| e.message.contains(snippet)),
                "{mode}: missing {snippet} in {errors:#?}"
            );
        }

        let mut files2 = vec![("app.contract", border_and_decor)];
        if with_design {
            files2.push(("app.forma", DESIGN));
        }
        let path2 = app(&format!("shorthand-border-missing-{mode}"), &files2);
        let errors2 = contract::compile_path_all(&path2, false)
            .err()
            .expect("refused");
        assert_eq!(errors2.len(), 6, "{mode}: {errors2:#?}");
        assert!(
            errors2.iter().all(|e| e.id == "forma-unknown-token"),
            "{mode}: {errors2:#?}"
        );
        for snippet in [
            "border=\"space.thin solid red\"",
            "border-top=\"1px solid ink.missing\"",
            "column-rule=\"1px solid ink.missing\"",
            "text-decoration=\"underline ink.missing\"",
            "text-decoration=\"underline red space.thin\"",
            "text-decoration=\"underline calc(space.thin * 2)\"",
        ] {
            assert!(
                errors2.iter().any(|e| e.message.contains(snippet)),
                "{mode}: missing {snippet} in {errors2:#?}"
            );
        }
    }

    // Undotted colour tokens in border / border-top / column-rule /
    // text-decoration / border-color report `forma-unknown-token` only when a
    // design is bound, and stay on the baseline refusal without one.
    let undotted = r#"component App
  view
    column
      view border="1px solid brand"
      view border-top="1px solid brand"
      view column-rule="1px solid brand"
      text "a" text-decoration="underline brand"
      view border-color="red brand"
"#;
    let with_design = app(
        "shorthand-undotted-with-design",
        &[("app.forma", DESIGN), ("app.contract", undotted)],
    );
    let errs = contract::compile_path_all(&with_design, false)
        .err()
        .expect("refused");
    assert_eq!(errs.len(), 5, "{errs:#?}");
    assert!(
        errs.iter().all(|e| e.id == "forma-unknown-token"),
        "{errs:#?}"
    );
    assert!(
        errs[0].message.contains("border=\"1px solid brand\""),
        "{}",
        errs[0]
    );
    assert!(
        errs[4].message.contains("border-color=\"red brand\""),
        "{}",
        errs[4]
    );

    let no_design = app(
        "shorthand-undotted-no-design",
        &[("app.contract", undotted)],
    );
    let errs = contract::compile_path_all(&no_design, false)
        .err()
        .expect("refused");
    assert_eq!(errs.len(), 5, "{errs:#?}");
    assert!(
        errs.iter().all(|e| e.id != "forma-unknown-token"),
        "{errs:#?}"
    );

    // Malformed sides, slot overflows, unsupported styles and non-name words
    // keep their baseline refusals even when a design is bound.
    let malformed = r#"component App
  view
    column
      view padding="wat space.missing"
      view padding="space.missing wat"
      view flex="1 2 3 4"
      view flex="space.a space.b"
      view columns="0 space.missing"
      view columns="2 10%"
      view columns="space.a space.b"
      view column-rule-width="wat"
      text
        image "https://example.com/x.png" alt="x" vertical-align="sub"
      text
        image "https://example.com/x.png" alt="x" vertical-align="50%"
      text
        image "https://example.com/x.png" alt="x" vertical-align="wat"
      view border="1px solid red brand"
      view border="1px solid brand red"
      view border="1px double brand"
      view border="wat solid brand"
      view border="1px solid #12"
      view border="1px solid -1px"
      text "hover"
        :hover
          text-decoration="underline ink.missing"
      text "d" text-decoration="underline red brand"
      text "e" text-decoration="none underline brand"
"#;
    let path = app(
        "shorthand-malformed-refusals",
        &[("app.forma", DESIGN), ("app.contract", malformed)],
    );
    let errs = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    assert_eq!(errs.len(), 20, "{errs:#?}");
    assert!(
        errs.iter().all(|e| e.id != "forma-unknown-token"),
        "{errs:#?}"
    );
}

#[test]
fn css_math_and_grid_tracks_report_missing_tokens() {
    const DESIGN: &str = "forma t\n\ntheme\n  ink = #111111\n  space.row = 12px\n";
    let src = r#"component App
  view
    column --gutter="8px"
      view width="calc(space.missing + 4px)"
      text "a" font-size="calc(size.missing * 2)"
      view width="min(space.a, 50%)"
      view width="max(10px, space.b)"
      view width="clamp(space.min, 5vw, space.max)"
      view width="calc(space.row + space.missing)"
      view width="calc(var(--gutter) + space.missing)"
      view display="grid" grid-template-columns="repeat(2, space.missing)"
      view display="grid" grid-template-columns="minmax(space.min, 1fr)"
      view display="grid" grid-template-columns="space.a space.b"
      view display="grid" grid-template-columns="space.row space.missing"
      view width="calc(/* team.note */ space.missing + 4px)"
      view width="calc(space.gap-4px-wide + 4px)"
      view width="calc(space.step-1 + 4px)"
"#;
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![("app.contract", src)];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("math-grid-missing-{mode}"), &files);
        let errs = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert!(errs.len() >= 14, "{mode}: {errs:#?}");
        assert!(
            errs.iter().all(|e| e.id == "forma-unknown-token"),
            "{mode}: {errs:#?}"
        );
        // Commented text `team.note` is never reported as a missing token.
        assert!(
            errs.iter().all(|e| !e.message.contains("`team.note`")),
            "{mode}: {errs:#?}"
        );
        // Grid track with declared sibling quotes the authored literal, not `12px space.missing`.
        assert!(
            errs.iter().any(|e| {
                e.message
                    .contains("grid-template-columns=\"space.row space.missing\"")
            }),
            "{mode}: {errs:#?}"
        );
        assert!(
            errs.iter()
                .any(|e| e.message.contains("`space.gap-4px-wide`")),
            "{mode}: {errs:#?}"
        );
        assert!(
            errs.iter().any(|e| e.message.contains("`space.step-1`")),
            "{mode}: {errs:#?}"
        );
    }

    // Glued dimensions, trailing comments on malformed lengths, and broken
    // math syntax stay on `lower-attr-value`.
    let baseline = r#"component App
  view
    column
      view width="calc(space.md-4px)"
      view width="calc(space.md-50%)"
      view width="12pzz /* team.note */"
      view width="calc(space.missing + )"
      text "a" font-size="calc(size.missing + 50%)"
"#;
    let path = app(
        "math-grid-baseline-refusals",
        &[("app.forma", DESIGN), ("app.contract", baseline)],
    );
    let errs = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    assert_eq!(errs.len(), 5, "{errs:#?}");
    assert!(errs.iter().all(|e| e.id == "lower-attr-value"), "{errs:#?}");
}

#[test]
fn branch_arms_and_component_props_report_all_missing_tokens() {
    const DESIGN: &str = "forma t\n\ntheme\n  ink = #111111\n  space.row = 12px\n";
    let src = r#"component App
  state on = true
  derive flag = on
  view
    column
      view width=(on ? "space.a" : "space.b")
      text "a" color=(on ? "ink.a" : "ink.b")
      view width=(flag ? "space.let_a" : "space.let_b")
      view width=(match some("space.one") { case some(v) => v, case none => "4px" })
      view width=(match some("space.m1") { case some(v) => v, case none => "space.m2" })
      Card(size="space.prop_str", kind="space.prop_enum")

component Card
  props
    size: string
    kind: enum<"4px", "space.prop_enum">
  view
    column width=size height=kind
"#;
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![("app.contract", src)];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("branch-and-props-{mode}"), &files);
        let errs = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert_eq!(errs.len(), 11, "{mode}: {errs:#?}");
        assert!(
            errs.iter().all(|e| e.id == "forma-unknown-token"),
            "{mode}: {errs:#?}"
        );
        for tok in [
            "`space.a`",
            "`space.b`",
            "`ink.a`",
            "`ink.b`",
            "`space.let_a`",
            "`space.let_b`",
            "`space.one`",
            "`space.m1`",
            "`space.m2`",
            "`space.prop_str`",
            "`space.prop_enum`",
        ] {
            assert!(
                errs.iter().any(|e| e.message.contains(tok)),
                "{mode}: missing {tok} in {errs:#?}"
            );
        }
        // Component prop errors point at the caller line 11.
        assert_eq!(errs[9].span.line, 11, "{mode}: {}", errs[9]);
        assert_eq!(errs[10].span.line, 11, "{mode}: {}", errs[10]);
    }

    // Deep nested ternary chains walk every leaf in O(N) without cloning the
    // outer expression.
    let mut chain = String::from("\"space.last\"");
    for _ in 0..30 {
        chain = format!("(on ? \"4px\" : {chain})");
    }
    chain = format!("(on ? \"space.first\" : {chain})");
    let deep = format!("component App\n  state on = true\n  view\n    view width={chain}\n");
    let path = app(
        "branch-deep-chain",
        &[("app.forma", DESIGN), ("app.contract", &deep)],
    );
    let errs = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    assert_eq!(errs.len(), 2, "{errs:#?}");
    assert!(errs[0].message.contains("`space.first`"), "{}", errs[0]);
    assert!(errs[1].message.contains("`space.last`"), "{}", errs[1]);
}
