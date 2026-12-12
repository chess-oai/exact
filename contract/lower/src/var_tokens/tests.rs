use super::*;

fn lower_with_token(source: &str, entry: &str) -> Result<exact_plan::Plan, LowerError> {
    let mut file = contract_syntax::parse(source).unwrap();
    file.design = Some(DesignSource {
        path: "app.forma".into(),
        home: "app.forma".into(),
        text: format!("forma t\n\ntheme\n  {entry}\n"),
        source_id: 1,
        bindable: false,
        package: None,
        root: None,
    });
    let checked = contract_types::check(&file, tags::style).unwrap();
    let analysis = contract_analyze::check(&checked).unwrap();
    TOKEN_BUILDS.set(0);
    crate::lower(&checked, &analysis, None)
}

#[test]
fn carried_rows_share_only_the_current_lowerings_tokens() {
    let gap = r#""var(--gap)""#;
    let row = r#""var(--space.row)""#;
    for (token, property, first, second, builds, valid) in [
        ("space.row", "gap", "8", "8", 0, true),
        ("space.row", "gap", gap, gap, 1, true),
        ("space.row", "gap", row, row, 1, true),
        ("other", "gap", gap, row, 1, false),
        ("space.row", "other", row, gap, 1, false),
        ("space.row", "gap", row, gap, 1, true),
    ] {
        let source = format!("component App\n  view\n    column --{property}=\"8px\"\n      text \"a\" width={first}\n      text \"b\" width={second}\n");
        let result = lower_with_token(&source, &format!("{token} = 10px"));
        assert_eq!(
            result.err().map(|e| e.id),
            (!valid).then_some("forma-unknown-token")
        );
        assert_eq!(TOKEN_BUILDS.get(), builds);
    }
}

#[test]
fn a_composite_argument_reads_the_design_once() {
    lower_with_token(
        "component App\n  view\n    Card(edge=\"1px solid var(--ink)\")\n\ncomponent Card\n  props\n    edge: string\n  view\n    text \"card\" border=edge\n",
        "ink = #123456",
    )
    .unwrap();
    assert_eq!(TOKEN_BUILDS.get(), 1);
}

#[test]
fn a_child_derive_keeps_var_when_text_also_reads_it() {
    for (label, keep) in [("\"card\"", false), ("shadow", true)] {
        let file = contract_syntax::parse(&format!(
            "theme\n  ink = \"#123456\"\ncomponent App\n  view\n    Card()\ncomponent Card\n  derive shadow = \"0 1px 3px var(--ink)\"\n  view\n    text {label} box-shadow=shadow\n"
        )).unwrap();
        let checked = contract_types::check(&file, tags::style).unwrap();
        let (carried, _, _) = carry(&checked, &mut FileTokens::new(&file));
        let thunks = carried.unwrap().expanded.thunks;
        let shadow = thunks.iter().find(|t| t.cached).unwrap();
        assert_eq!(mentions(&shadow.expr, &|_| true), keep);
    }
}

#[test]
fn a_carried_refusal_keeps_its_span_across_another_package_merge() {
    let package = |token: &str, source_id| File {
        package_designs: vec![DesignSource {
            path: "cards.forma".into(),
            home: "@demo/cards/cards.forma".into(),
            text: format!("forma cards\n\ntheme\n  cards.{token} = 10px\n"),
            source_id,
            bindable: false,
            package: Some("@demo/cards".into()),
            root: None,
        }],
        ..Default::default()
    };
    let outer = package("other", 5);
    let inner = package("gap", 9);
    let outer = FileTokens::new(&outer);
    let span = Span {
        source_id: 3,
        ..Span::point(7, 8)
    };
    let attr = Attr {
        name: "width".into(),
        value: Expr::Str("var(--cards.gap)".into(), span),
        span,
        written: true,
    };
    let before = carried(&attr, &outer).unwrap_err();
    assert!(carried(&attr, &FileTokens::new(&inner)).is_ok());
    let after = carried(&attr, &outer).unwrap_err();
    assert_eq!((after.id, &after.message), (before.id, &before.message));
    assert_eq!(before.span, span);
    assert_eq!(after.span, span);
}

fn tokens(names: &[&str]) -> Tokens {
    Tokens {
        names: names.iter().map(|n| (n.to_string(), None)).collect(),
        designed: true,
        parsed: true,
        runtime: Default::default(),
    }
}

fn written(s: &str) -> Result<Option<String>, Why> {
    text(
        s,
        &tokens(&["ink", "space.row"]),
        false,
        &mut None,
        false,
        false,
    )
    .map(|o| o.map(|(s, ..)| s))
}

#[test]
fn a_declared_var_is_its_name_wherever_it_stands() {
    assert_eq!(written("var(--ink)").unwrap().as_deref(), Some("ink"));
    assert_eq!(written("VAR( --ink )").unwrap().as_deref(), Some("ink"));
    assert_eq!(
        written("1px solid var(--ink, #000)").unwrap().as_deref(),
        Some("1px solid ink")
    );
    assert_eq!(
        written("color-mix(in srgb, var(--ink) 50%, var(--ink, rgb(0 0 0)))")
            .unwrap()
            .as_deref(),
        Some("color-mix(in srgb, ink 50%, ink)")
    );
    assert_eq!(
        written("var(--space.row)").unwrap().as_deref(),
        Some("space.row")
    );
    // Quoted text, and a word ending in `var(`, are not calls.
    assert_eq!(written("'var(--x)', serif").unwrap(), None);
    assert_eq!(written("somevar(--x)").unwrap(), None);
}

#[test]
fn any_other_var_is_refused() {
    assert_eq!(
        written("var(--inc)"),
        Err(Why::Unknown("inc".into(), false))
    );
    assert_eq!(
        written("var(--inc, red)"),
        Err(Why::Unknown("inc".into(), true))
    );
    assert_eq!(written("var(ink)"), Err(Why::Unnamed));
    assert_eq!(written("var(--ink"), Err(Why::Unnamed));
    // A name a template's hole completes.
    let t = tokens(&["ink"]);
    assert_eq!(
        text("var(--", &t, true, &mut None, false, false),
        Err(Why::Computed)
    );
}

#[test]
fn the_hosts_safe_area_is_left_for_the_kernel() {
    let row = "calc(-1 * var(--exact-safe-area-inset-top)) var(--ink)";
    assert_eq!(
        written(row).unwrap().as_deref(),
        Some("calc(-1 * var(--exact-safe-area-inset-top)) ink")
    );
    assert_eq!(
        written("var(--exact-safe-area-inset-middle)"),
        Err(Why::Host("exact-safe-area-inset-middle".into()))
    );
}

#[test]
fn a_fallback_is_kept_for_the_warning() {
    let t = tokens(&["ink"]);
    let (_, fallbacks, _) = text("var(--ink, #111)", &t, false, &mut None, false, false)
        .unwrap()
        .unwrap();
    assert_eq!(fallbacks, ["var(--ink, #111)"]);
    assert_eq!(call_name("var(--ink, #111)"), "ink");
    assert_eq!(whole_var(" var(--ink) "), Some(("ink".into(), false)));
    assert_eq!(
        whole_var("var(--ink, rgb(0 0 0))"),
        Some(("ink".into(), true))
    );
    assert_eq!(whole_var("color: var(--ink);"), None);
    assert_eq!(whole_var("var(--ink, #000) var(--paper)"), None);
}

#[test]
fn plain_rows_keep_their_shared_operands_and_check_declarations() {
    use contract_syntax::BinOp;
    use std::sync::Arc;
    let span = Span::default();
    let part = Arc::new(Expr::Number(8.0, span));
    let attr = |name: &str| Attr {
        name: name.into(),
        value: Expr::Binary(BinOp::Add, part.clone(), part.clone(), span),
        span,
        written: true,
    };
    let mut list = vec![attr("width"), attr("--gap")];
    let mut out = Rewritten::default();
    let mut written = Default::default();
    let design = tokens(&["gap"]);
    rows(&mut list, &design, &mut out, &mut written, None, true);
    assert_eq!(out.refused.len(), 1);
    assert_eq!(list[0].name, "width");
    assert_eq!(Arc::strong_count(&part), 3);
}
