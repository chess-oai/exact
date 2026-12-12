//! A component nothing uses has its literal values checked (LLP 1156.005 D3):
//! lowering walks from the root, and a bad value there was refused only at
//! the component's first use.

#[test]
fn a_bad_literal_in_a_component_nothing_uses_is_refused() {
    let e = contract::compile(
        "component App\n  view\n    text \"Hi\"\n\ncomponent Badge\n  view\n    text \"New\" color=\"notacolor\"\n",
    )
    .expect_err("refused");
    assert_eq!(e.id, "lower-attr-value", "{}", e.message);
    assert_eq!(e.span.line, 7);
}

#[test]
fn what_needs_a_caller_is_left_to_the_caller() {
    // A value read from a prop is the caller's to give; an unused component
    // may also be one nothing has used yet in a chain of unused ones.
    let src = "component App\n  view\n    text \"Hi\"\n\ncomponent Badge\n  props\n    tint: string\n  view\n    Dot(tint=tint)\n\ncomponent Dot\n  props\n    tint: string\n  view\n    view width=8 height=8 background-color=tint\n";
    contract::compile(src).expect("builds");
    let chained = src.replace("background-color=tint", "background-color=\"nope\"");
    let e = contract::compile(&chained).expect_err("refused");
    assert_eq!(e.id, "lower-attr-value", "{}", e.message);
}

#[test]
fn a_used_component_is_refused_once() {
    let src = "component App\n  view\n    Badge()\n\ncomponent Badge\n  view\n    text \"New\" color=\"notacolor\"\n";
    let e = contract::compile(src).expect_err("refused");
    assert_eq!(e.id, "lower-attr-value", "{}", e.message);
}

#[test]
fn unused_component_anchor_insets_reuse_lowering_placement_checks() {
    let unused_abs = "component App\n  view\n    text \"Hi\"\n\ncomponent Card\n  view\n    box popover=\"auto\" position=\"absolute\" top=\"anchor(bottom)\"\n";
    let e = contract::compile(unused_abs).expect_err("refused");
    assert_eq!(e.id, "lower-anchor-inset", "{}", e.message);
    assert_eq!(e.span.line, 7);

    // A class supplying an illegal position on an unused anchor popover is refused too.
    let unused_class = "style Abs\n  position=\"absolute\"\n\ncomponent App\n  view\n    text \"Hi\"\n\ncomponent Card\n  view\n    box popover=\"auto\" class=Abs top=\"anchor(bottom)\"\n";
    let e = contract::compile(unused_class).expect_err("refused");
    assert_eq!(e.id, "lower-anchor-inset", "{}", e.message);

    // A valid unused anchor popover, including one whose inset or accompanying inset comes from a
    // prop or a constant template, builds cleanly.
    let unused_valid = "fn edge(): string = \"bottom\"\ncomponent App\n  view\n    text \"Hi\"\n\ncomponent Card\n  props\n    insetX: number\n  view\n    box popover=\"auto\" left=insetX right=14 top=\"anchor(bottom)\" position-try-fallbacks=\"flip-block\"\n\ncomponent PropCard\n  props\n    pos: string\n    side: string\n  view\n    column\n      column id=\"card\" popover=\"auto\" left=14 right=14 top=pos position-try-fallbacks=\"flip-block\"\n      column id=\"tpl-card\" popover=\"auto\" left=14 right=14 top=`anchor(${side})` position-try-fallbacks=\"flip-block\"\n      column id=\"const-tpl\" popover=\"auto\" left=14 right=14 top=`anchor(bottom)` position-try-fallbacks=\"flip-block\"\n      column id=\"fn-tpl\" popover=\"auto\" left=14 right=14 top=`anchor(${edge()})` position-try-fallbacks=\"flip-block\"\n";
    contract::compile(unused_valid).expect("valid unused anchor components build");

    // Constant template anchor() refusals apply in unused components too, including fn-backed and
    // dead-arm state expressions that fold in lowering's scope.
    for (label, src) in [
        (
            "unused-tpl-abs",
            "component App\n  view\n    text \"Hi\"\ncomponent Card\n  view\n    box popover=\"auto\" position=\"absolute\" top=`anchor(bottom)`\n",
        ),
        (
            "unused-tpl-fn",
            "fn edge(): string = \"bottom\"\ncomponent App\n  view\n    text \"Hi\"\ncomponent Card\n  view\n    box popover=\"auto\" position=\"absolute\" top=`anchor(${edge()})`\n",
        ),
        (
            "unused-tpl-dead-arm",
            "component App\n  view\n    text \"Hi\"\ncomponent Card\n  state fallback = \"top\"\n  view\n    box popover=\"auto\" position=\"absolute\" top=`anchor(${true ? \"bottom\" : fallback})`\n",
        ),
    ] {
        let e = contract::compile(src).expect_err(label);
        assert_eq!(e.id, "lower-anchor-inset", "{label}: {}", e.message);
    }

    // Independent errors after type checking fails still report placement refusals, including
    // fn-backed constant templates.
    let with_type_err = "fn edge(): string = \"bottom\"\ncomponent App\n  state n = 1 + \"bad\"\n  view\n    column\n      box popover=\"auto\" position=\"absolute\" top=`anchor(${edge()})`\n";
    let errs = contract::compile_path_source_all(
        std::path::Path::new("app.contract"),
        with_type_err,
        false,
    )
    .err()
    .expect("refused");
    let ids: Vec<_> = errs.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["type-operand", "lower-anchor-inset"], "{errs:?}");
}

#[test]
fn unused_component_set_numbers_refuse_non_numeric_literal_leaves() {
    for (label, src, expect_ty, expect_line) in [
        (
            "string-posinset",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    text \"Apple\" role=\"option\" aria-posinset=\"5\"\n",
            "`string`",
            6,
        ),
        (
            "string-setsize",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    text \"Apple\" role=\"option\" aria-setsize=\"10\"\n",
            "`string`",
            6,
        ),
        (
            "bool-posinset",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    text \"Apple\" role=\"option\" aria-posinset=true\n",
            "`bool`",
            6,
        ),
        (
            "template-posinset",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    text \"Apple\" role=\"option\" aria-posinset=`5`\n",
            "`string`",
            6,
        ),
        (
            "option-none",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    text \"Apple\" role=\"option\" aria-posinset=none\n",
            "`option`",
            6,
        ),
        (
            "option-some",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    text \"Apple\" role=\"option\" aria-posinset=some(5)\n",
            "`option`",
            6,
        ),
        (
            "list-posinset",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    text \"Apple\" role=\"option\" aria-posinset=[5]\n",
            "`list`",
            6,
        ),
        (
            "ternary-string",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  state ok = true\n  view\n    text \"Apple\" role=\"option\" aria-posinset=(ok ? \"5\" : \"6\")\n",
            "`string`",
            7,
        ),
        (
            "match-string",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  props\n    maybe: option<string>\n  view\n    text \"Apple\" role=\"option\" aria-setsize=(match maybe { case some(v) => v, case none => \"10\" })\n",
            "`string`",
            8,
        ),
        (
            "svg-foreign-object-string",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    svg width=100 height=100\n      foreignObject width=100 height=100\n        text \"Apple\" role=\"option\" aria-posinset=\"5\"\n",
            "`string`",
            8,
        ),
        (
            "theme-color-mix-posinset",
            "theme\n  brand = \"#112233\"\ncomponent App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    text \"Apple\" role=\"option\" aria-posinset=\"color-mix(in srgb, brand 50%, black)\"\n",
            "`string`",
            8,
        ),
        (
            "theme-ternary-string-arms",
            "theme\n  ink = \"#000\"\ncomponent App\n  view\n    text \"Hi\"\ncomponent Unused\n  state ok = true\n  view\n    text \"A\" role=\"option\" aria-posinset=(ok ? \"rgb(ink)\" : \"5\")\n",
            "`string`",
            9,
        ),
        (
            "theme-ternary-setsize",
            "theme\n  ink = \"#000\"\ncomponent App\n  view\n    text \"Hi\"\ncomponent Unused\n  state ok = true\n  view\n    text \"A\" role=\"option\" aria-setsize=(ok ? \"rgb(ink)\" : \"10\")\n",
            "`string`",
            9,
        ),
        (
            "folded-template-concat-arm-posinset",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  state ok = true\n  view\n    text \"A\" role=\"option\" aria-posinset=(ok ? (`x` + \"y\") : \"5\")\n",
            "`string`",
            7,
        ),
        (
            "folded-template-concat-arm-setsize",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  state ok = true\n  view\n    text \"A\" role=\"option\" aria-setsize=(ok ? (`x` + \"y\") : \"10\")\n",
            "`string`",
            7,
        ),
        (
            "folded-template-concat-both-arms-posinset",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  state ok = true\n  view\n    text \"A\" role=\"option\" aria-posinset=(ok ? (`x` + \"y\") : (`a` + \"b\"))\n",
            "`string`",
            7,
        ),
        (
            "folded-template-concat-both-arms-setsize",
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  state ok = true\n  view\n    text \"A\" role=\"option\" aria-setsize=(ok ? (`x` + \"y\") : (`a` + \"b\"))\n",
            "`string`",
            7,
        ),
    ] {
        let e = contract::compile(src).expect_err(label);
        assert_eq!(e.id, "lower-attr-type", "{label}: {e}");
        assert!(
            e.message.contains("takes a whole number") && e.message.contains(expect_ty),
            "{label}: {e}"
        );
        assert_eq!(e.span.line, expect_line, "{label}: {e}");
    }
    // Using the theme-named string component produces the same `lower-attr-type` refusal.
    let used = contract::compile(
        "theme\n  brand = \"#112233\"\ncomponent App\n  view\n    Unused()\ncomponent Unused\n  view\n    text \"Apple\" role=\"option\" aria-posinset=\"color-mix(in srgb, brand 50%, black)\"\n",
    )
    .expect_err("used theme-named string");
    assert_eq!(used.id, "lower-attr-type", "{used}");
    // Beside an earlier type error, `lint` still reports an out-of-range numeric arm next to a theme-named string leaf.
    let errs = contract::compile_path_source_all(
        std::path::Path::new("app.contract"),
        "theme\n  ink = \"#000\"\ncomponent App\n  state ok = true\n  view\n    text \"A\" role=\"option\" aria-posinset=(ok ? 0 : \"rgb(ink)\")\n",
        false,
    )
    .err()
    .expect("type error + range error");
    let ids: Vec<_> = errs.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["type-branches", "lower-attr-value"], "{errs:?}");
    // Unused and used components report the exact same folded span when template concats appear in one or both arms.
    for expr in [
        "(ok ? (`x` + \"y\") : \"5\")",
        "(ok ? (`x` + \"y\") : (`a` + \"b\"))",
    ] {
        let unused_concat = contract::compile(&format!(
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  state ok = true\n  view\n    text \"A\" role=\"option\" aria-posinset={expr}\n"
        ))
        .expect_err(expr);
        let used_concat = contract::compile(&format!(
            "component App\n  view\n    Unused()\ncomponent Unused\n  state ok = true\n  view\n    text \"A\" role=\"option\" aria-posinset={expr}\n"
        ))
        .expect_err(expr);
        assert_eq!(
            unused_concat.id, "lower-attr-type",
            "{expr}: {unused_concat}"
        );
        assert_eq!(
            (
                unused_concat.id,
                unused_concat.span.line,
                unused_concat.span.col
            ),
            (used_concat.id, used_concat.span.line, used_concat.span.col),
            "{expr}"
        );
    }
    // Filtered-out diagnostics in an unused component never crowd out a set-position diagnostic behind MAX_REFUSALS.
    let noise: String = (0..25).map(|i| format!("      box bogus{i}=1\n")).collect();
    let crowded = contract::compile(&format!(
        "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    column\n{noise}      text \"A\" role=\"option\" aria-posinset=0\n"
    ))
    .expect_err("crowded unused component");
    assert_eq!(crowded.id, "lower-attr-value", "{crowded}");
    // Valid CSS theme expressions and unrelated `lower-attr-type` style diagnostics in unused components stay as on main.
    contract::compile(
        "theme\n  brand = \"#112233\"\ncomponent App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    box box-shadow=5 background-color=\"color-mix(in srgb, brand 50%, black)\"\n",
    )
    .expect("one-sidedness for unused CSS theme expressions and unrelated lower-attr-type");
}

#[test]
fn unused_component_and_companion_lint_report_missing_length_tokens() {
    let dir = std::env::temp_dir().join(format!(
        "exact2-unused-missing-tokens-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let design = "forma t\n\ntheme\n  brand = #112233\n  space.row: length = 12px\n";
    let write_app = |sub: &str, with_design: bool, contract_src: &str| {
        let root = dir.join(sub);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        if with_design {
            std::fs::write(root.join("app.forma"), design).unwrap();
        }
        let path = root.join("app.contract");
        std::fs::write(&path, contract_src).unwrap();
        path
    };

    // Valid math over a declared length token and colour synthetic expressions in an unused component still build.
    let valid_unused = r#"component App
  view
    text "Hi"

component Unused
  view
    column
      view width="calc(space.row + 4px)"
      view columns="space.row"
      view background-color="color-mix(in srgb, brand 50%, black)"
"#;
    let valid_path = write_app("valid-unused", true, valid_unused);
    contract::compile_path(&valid_path).expect("valid unused token math compiles");

    // Unused component: missing whole length, columns, custom prop, and calc with a missing token are all refused.
    let bad_unused = r#"component App
  view
    text "Hi"

component Unused
  view
    column
      view width="space.missing"
      view columns="space.missing"
      view width="calc(space.row + space.missing)"
      view --gutter="space.missing"
"#;
    for &(mode, with_design) in &[("with-design", true), ("no-design", false)] {
        let path = write_app(&format!("bad-unused-{mode}"), with_design, bad_unused);
        let errors = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        let ids: Vec<&str> = errors.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "forma-unknown-token",
                "forma-unknown-token",
                "forma-unknown-token",
                "forma-unknown-token",
            ],
            "{mode}: {errors:#?}"
        );
        assert_eq!(
            (errors[0].span.line, errors[0].span.col),
            (8, 18),
            "{mode}: {errors:#?}"
        );
        assert_eq!(
            (errors[1].span.line, errors[1].span.col),
            (9, 20),
            "{mode}: {errors:#?}"
        );
        assert_eq!(
            (errors[2].span.line, errors[2].span.col),
            (10, 18),
            "{mode}: {errors:#?}"
        );
        assert_eq!(
            (errors[3].span.line, errors[3].span.col),
            (11, 21),
            "{mode}: {errors:#?}"
        );
    }

    // Companion lint (beside an independent type error) reports the same missing tokens.
    let with_type_err = r#"component App
  state bad = 1 + "x"
  view
    column
      view width="space.missing"
      view columns="space.missing"
      view width="calc(space.row + space.missing)"
      view --gutter="space.missing"
"#;
    let path = write_app("companion-lint", true, with_type_err);
    let errors = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    let ids: Vec<&str> = errors.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "type-operand",
            "forma-unknown-token",
            "forma-unknown-token",
            "forma-unknown-token",
            "forma-unknown-token",
        ],
        "{errors:#?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unused_component_literal_prop_words_are_refused() {
    for (label, element, expect_id) in [
        ("wakelock", "box wakelock=\"bogus\"", "lower-attr-value"),
        (
            "wakelock-template",
            "box wakelock=`bogus`",
            "lower-attr-value",
        ),
        (
            "decoding",
            "image \"/a.png\" decoding=\"bogus\"",
            "lower-attr-value",
        ),
        ("popover", "box popover=\"bogus\"", "lower-attr-value"),
        (
            "popover-template",
            "box popover=`bogus`",
            "lower-attr-value",
        ),
        (
            "popover-ternary",
            "box popover=(ok ? \"bogus\" : \"auto\")",
            "lower-attr-value",
        ),
        (
            "popover-some",
            "box popover=some(\"bogus\")",
            "lower-attr-value",
        ),
        (
            "orientationlock",
            "box orientationlock=\"bogus\"",
            "lower-attr-value",
        ),
        ("menuOrder", "box menuOrder=\"bogus\"", "lower-attr-value"),
        (
            "navigationBar",
            "box navigationBar=\"bogus\"",
            "lower-attr-value",
        ),
        (
            "navigationDetent",
            "box navigationDetent=\"bogus\"",
            "lower-attr-value",
        ),
        (
            "navigationSplit",
            "box navigationSplit=\"bogus\"",
            "lower-attr-value",
        ),
        (
            "target",
            "link href=\"/x\" target=\"_bogus\"",
            "lower-attr-value",
        ),
        (
            "preload",
            "video \"/a.mp4\" preload=\"bogus\"",
            "lower-attr-value",
        ),
        ("aria-live", "box aria-live=\"bogus\"", "lower-attr-value"),
        (
            "backgroundMaterial",
            "box backgroundMaterial=\"bogus\"",
            "lower-attr-value",
        ),
        ("glassGroup", "box glassGroup=\"bogus\"", "lower-attr-value"),
        ("role", "box role=\"bogus\"", "lower-unknown-role"),
    ] {
        let unused_src = format!(
            "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  state ok = true\n  view\n    {element}\n"
        );
        let e = contract::compile(&unused_src).expect_err(label);
        assert_eq!(e.id, expect_id, "{label}: {e}");
        assert_eq!(e.span.line, 7, "{label}: {e}");
    }

    // Valid literal words, dynamic prop expressions, and ARIA bool words still build cleanly.
    contract::compile(
        "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  props\n    w: string\n    d: string\n    p: string\n    ok: bool\n  view\n    column\n      box wakelock=\"screen\" popover=\"hint\" aria-live=\"polite\" aria-checked=true glassGroup=\"auto\"\n      image \"/a.png\" decoding=\"sync\"\n      box wakelock=w popover=(ok ? p : \"auto\")\n      image \"/b.png\" decoding=d\n",
    )
    .expect("valid unused prop values build");

    // Filtered-out diagnostics never crowd out an unused component's prop word refusal behind MAX_REFUSALS.
    let noise: String = (0..25).map(|i| format!("      box bogus{i}=1\n")).collect();
    let crowded = contract::compile(&format!(
        "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    column\n{noise}      box wakelock=\"bogus\"\n"
    ))
    .expect_err("crowded unused component");
    assert_eq!(crowded.id, "lower-attr-value", "{crowded}");
}
