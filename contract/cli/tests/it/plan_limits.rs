//! Plans that cross `exact_plan::bytes::MAX_COUNT` fail lowering with
//! `lower-plan-too-large`, naming the table, the limit, and how to bring the
//! plan under it.

use exact_plan::{bytes::MAX_COUNT, PlanError, MAX_SITE_DEPTH};

#[test]
fn over_limit_string_fails_lowering_with_lower_plan_too_large() {
    let mut source = String::with_capacity(MAX_COUNT + 64);
    source.push_str("component App\n  view\n    text \"");
    for _ in 0..=MAX_COUNT {
        source.push('a');
    }
    source.push_str("\"\n");

    let error = contract::compile(&source).unwrap_err();
    assert_eq!(error.id, "lower-plan-too-large", "{error}");
    assert_eq!(error.span.line, 1);
    assert!(
        error
            .message
            .contains("a string in the plan's string pool comes to 67,108,865 bytes"),
        "{error}"
    );
    assert!(
        error
            .message
            .contains("over the plan format's limit of 67,108,864 bytes (MAX_COUNT)"),
        "{error}"
    );
    assert!(
        error.message.contains("Shorten the string literal"),
        "{error}"
    );
}

#[test]
fn over_limit_qualified_member_name_identifies_generated_member_and_declaration() {
    // Qualifying a child state name appends `#<64-hex>` (+65 bytes), putting a
    // 67,108,800-byte state name one byte past MAX_COUNT with no string literals.
    let mut source = String::with_capacity(MAX_COUNT + 128);
    source.push_str("component App\n  view\n    Child()\n\ncomponent Child\n  state ");
    for _ in 0..(MAX_COUNT - 64) {
        source.push('a');
    }
    source.push_str(" = 0\n  view\n    box\n");

    let error = contract::compile(&source).unwrap_err();
    assert_eq!(error.id, "lower-plan-too-large", "{error}");
    assert_eq!(error.span.line, 1);
    assert!(
        error.message.contains(
            "a generated member name in the plan's string pool comes to 67,108,865 bytes"
        ),
        "{error}"
    );
    assert!(
        error
            .message
            .contains("over the plan format's limit of 67,108,864 bytes (MAX_COUNT)"),
        "{error}"
    );
    assert!(
        error.message.contains("shorten that declaration's name"),
        "{error}"
    );
    assert!(
        !error.message.contains("string literal"),
        "must not misattribute a member name to a string literal: {error}"
    );
}

#[test]
fn over_limit_root_declaration_name_suggests_shortening_declaration() {
    let mut source = String::with_capacity(MAX_COUNT + 64);
    source.push_str("component App\n  state ");
    for _ in 0..=MAX_COUNT {
        source.push('a');
    }
    source.push_str(" = 0\n  view\n    box\n");

    let error = contract::compile(&source).unwrap_err();
    assert_eq!(error.id, "lower-plan-too-large", "{error}");
    assert_eq!(error.span.line, 1);
    assert!(
        error
            .message
            .contains("a declaration name in the plan's string pool comes to 67,108,865 bytes"),
        "{error}"
    );
    assert!(
        error.message.contains("Shorten that declaration's name"),
        "{error}"
    );
    assert!(
        !error.message.contains("string literal"),
        "must not misattribute a declaration name to a string literal: {error}"
    );
}

#[test]
fn bake_error_display_uses_plan_error_display_for_bad_count() {
    let error = contract::BakeError::Runner(exact_runner::RunnerError::Plan(PlanError::BadCount {
        table: "data",
        count: MAX_COUNT + 1,
    }));
    assert_eq!(
        error.to_string(),
        "the plan's data pool comes to 67,108,865 bytes, over the plan format's limit of 67,108,864 bytes (MAX_COUNT)"
    );
}

#[test]
fn site_depth_errors_name_depth_and_limit_across_parse_inline_and_lower() {
    // Single-file nesting past MAX_SITE_DEPTH names both the exceeded depth and limit.
    let mut single = String::from("component App\n  view\n");
    for level in 0..=MAX_SITE_DEPTH {
        single.push_str(&" ".repeat(4 + level * 2));
        single.push_str("column\n");
    }
    let parse_err = contract::compile(&single).unwrap_err();
    assert_eq!(parse_err.id, "syntax-view-depth", "{parse_err}");
    assert!(
        parse_err
            .message
            .contains("257 sites deep, over the limit of 256"),
        "{parse_err}"
    );

    // Cross-component nesting past MAX_SITE_DEPTH names the measured expanded depth and limit.
    let mut cross = String::from("component App\n  view\n");
    for level in 0..128 {
        cross.push_str(&" ".repeat(4 + level * 2));
        cross.push_str("column\n");
    }
    cross.push_str(&" ".repeat(4 + 128 * 2));
    cross.push_str("Child()\ncomponent Child\n  view\n");
    for level in 0..129 {
        cross.push_str(&" ".repeat(4 + level * 2));
        cross.push_str("column\n");
    }
    cross.push_str(&" ".repeat(4 + 129 * 2));
    cross.push_str("text \"leaf\"\n");
    let inline_err = contract::compile(&cross).unwrap_err();
    assert_eq!(inline_err.id, "syntax-inline-depth", "{inline_err}");
    assert!(
        inline_err
            .message
            .contains("258 sites deep, over the limit of 256"),
        "{inline_err}"
    );

    // A cross-component view at AST depth MAX_SITE_DEPTH whose lowered tabpanel adds
    // a lazy `When` region reaches plan depth 257 and surfaces `lower-site-depth`
    // naming the depth and limit (never raw `lower-invalid-plan: SiteTooDeep`).
    let mut lowered_deep = String::from(
        "component App\n  state tab = 0\n  action pick(n: number)\n    tab = n\n  view\n    column navigationKey=\"root\"\n      row role=\"tablist\"\n        button role=\"tab\" aria-controls=\"panel-a\" aria-selected=(tab == 0) press=pick(0)\n          text \"A\"\n        button role=\"tab\" aria-controls=\"panel-b\" aria-selected=(tab == 1) press=pick(1)\n          text \"B\"\n      column role=\"tabpanel\" id=\"panel-a\"\n        Deep()\n      column role=\"tabpanel\" id=\"panel-b\"\n        text \"B\"\ncomponent Deep\n  view\n",
    );
    for level in 0..(MAX_SITE_DEPTH - 2) {
        lowered_deep.push_str(&" ".repeat(4 + level * 2));
        lowered_deep.push_str("column\n");
    }
    let lower_err = std::thread::Builder::new()
        .stack_size(exact_runner::OWNER_STACK_BYTES)
        .spawn(move || contract::compile(&lowered_deep).unwrap_err())
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(lower_err.id, "lower-site-depth", "{lower_err}");
    assert!(lower_err.message.contains("257 levels deep"), "{lower_err}");
    assert!(
        lower_err
            .message
            .contains("over the limit of 256 (MAX_SITE_DEPTH)"),
        "{lower_err}"
    );
    assert!(!lower_err.message.contains("SiteTooDeep"), "{lower_err}");

    let bake_err =
        contract::BakeError::Runner(exact_runner::RunnerError::Plan(PlanError::SiteTooDeep {
            table: "regions",
            row: 256,
            depth: Some(257),
        }));
    assert_eq!(
        bake_err.to_string(),
        "view sites nest 257 levels deep (at `regions` row 256), over the limit of 256 (MAX_SITE_DEPTH)"
    );
}
