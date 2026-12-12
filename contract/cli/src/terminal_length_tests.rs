//! Regression tests for terminal length admission: Forma length tokens,
//! cell-unit `calc()`/`min()`/`max()`/`clamp()`, and `class=` / shorthand
//! expansion (#3311).
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "exact-terminal-len-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn cell_unit_calc_and_forma_tokens_compile_while_pixel_calc_and_class_margins_refuse() {
    // Direct cell-unit calc(), min(), max(), clamp(), base-scale calc, and multi-side shorthands.
    let valid_calc = r#"style Pad
  padding = "calc(1lh) calc(2ch)"
  margin = "calc(space.lg * 2) 1ch"

component A
  view
    column class=Pad width="calc(100% - 2ch)" max-width="min(50%, 20ch)" min-width="clamp(none, 4ch, 10ch)" gap="calc(1lh * 1)"
      text "hi"
"#;
    crate::compile_terminal(valid_calc).expect("cell-unit calc and shorthands compile");

    // Inline theme Forma aliases over base scale compile; pixel tokens and mixed px calc fail.
    let inline_forma_ok = r#"theme
  card-pad = "calc(space.lg * 2)"
  indent = "space.md"

component A
  view
    column padding="card-pad" margin-left="indent" width="calc(100% - card-pad)"
      text "hi"
"#;
    crate::compile_terminal(inline_forma_ok).expect("cell-unit inline theme tokens compile");

    for (label, src) in [
        (
            "pixel calc inline",
            "component A\n  view\n    column padding=\"calc(1lh + 8px)\"\n      text \"hi\"\n",
        ),
        (
            "rem calc inline",
            "component A\n  view\n    column width=\"calc(100% - 1rem)\"\n      text \"hi\"\n",
        ),
        (
            "env() in calc inline",
            "component A\n  view\n    column padding-top=\"calc(env(safe-area-inset-top) + 1lh)\"\n      text \"hi\"\n",
        ),
        (
            "pixel margin via class=",
            "style Card\n  margin = \"12px\"\n\ncomponent A\n  view\n    column class=Card\n      text \"hi\"\n",
        ),
        (
            "numeric pixel margin via class=",
            "style Card\n  margin = 12\n\ncomponent A\n  view\n    column class=Card\n      text \"hi\"\n",
        ),
        (
            "mixed cell/pixel margin shorthand via class=",
            "style Card\n  margin = \"1lh 12px\"\n\ncomponent A\n  view\n    column class=Card\n      text \"hi\"\n",
        ),
        (
            "pixel inline theme token on cell row",
            "theme\n  bad-pad = \"16px\"\n\ncomponent A\n  view\n    column padding=\"bad-pad\"\n      text \"hi\"\n",
        ),
        (
            "mixed base+px inline theme token",
            "theme\n  mixed-pad = \"calc(space.lg + 4px)\"\n\ncomponent A\n  view\n    column padding=\"mixed-pad\"\n      text \"hi\"\n",
        ),
        (
            "pixel theme token inside calc()",
            "theme\n  bad-pad = \"8px\"\n\ncomponent A\n  view\n    column width=\"calc(100% - bad-pad)\"\n      text \"hi\"\n",
        ),
    ] {
        let err = crate::compile_terminal(src).unwrap_err();
        assert_eq!(err.id, "terminal-length", "{label}: {err}");
    }
}

#[test]
fn app_forma_cell_aliases_compile_and_keep_numeric_forma_length_in_terminal_column() {
    let dir = temp_dir("forma-alias");
    std::fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"dev.exact.terminal-test","name":"TerminalTest"},"forma":"app.forma"}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("app.forma"),
        "forma term\n\naxes\n  tone = plain | wide\n\ntheme\n  box.pad: length = calc(space.lg * 2)\n  indent: length = space.md\n  mode.bad: length = space.sm\n    when tone=wide: 16px\n  bad.px: length = 12px\n",
    )
    .unwrap();

    // Cell-unit Forma aliases in both inline attributes and class= styles compile.
    let ok_entry = dir.join("ok.contract");
    std::fs::write(
        &ok_entry,
        "style Box\n  padding = \"box.pad\"\n  margin = \"calc(1lh) indent\"\n\ncomponent A\n  view\n    column class=Box width=\"calc(100% - box.pad)\"\n      text \"hi\"\n",
    )
    .unwrap();
    let plan = crate::compile_path_terminal(&ok_entry).expect("Forma cell aliases compile");
    let token = plan
        .theme
        .iter()
        .find(|t| plan.str(t.name) == "box.pad")
        .expect("box.pad token in plan");
    assert_eq!(plan.str(token.value), "calc(space.lg * 2)");

    // `kernel/src/style/theme.rs` still folds `box.pad` to numeric px in `Column::Terminal`.
    let px = exact_kernel::style::scale::evaluate(
        "calc(space.lg * 2)",
        exact_kernel::style::metrics::Column::Terminal,
    )
    .expect("numeric px in Column::Terminal");
    assert!(px > 0.0);

    // Varying token whose alternate mode resolves to px is refused with `terminal-length`.
    let bad_mode = dir.join("bad_mode.contract");
    std::fs::write(
        &bad_mode,
        "component A\n  view\n    column padding=\"mode.bad\"\n      text \"hi\"\n",
    )
    .unwrap();
    let errs = crate::compile_path_terminal(&bad_mode).unwrap_err();
    assert!(
        errs.iter().any(|e| e.id == "terminal-length"),
        "expected terminal-length for mode.bad, got: {errs:?}"
    );

    // Pixel Forma token via `class=` is refused with `terminal-length`.
    let bad_class = dir.join("bad_class.contract");
    std::fs::write(
        &bad_class,
        "style Box\n  margin = \"bad.px\"\n\ncomponent A\n  view\n    column class=Box\n      text \"hi\"\n",
    )
    .unwrap();
    let errs = crate::compile_path_terminal(&bad_class).unwrap_err();
    assert!(
        errs.iter().any(|e| e.id == "terminal-length"),
        "expected terminal-length for bad.px via class=, got: {errs:?}"
    );

    // Overriding a base scale name to pixels in Forma refuses `terminal-length`.
    let px_base_dir = temp_dir("forma-px-base");
    std::fs::write(
        px_base_dir.join("app.json"),
        r#"{"app":{"id":"dev.exact.terminal-pxbase","name":"PxBase"},"forma":"app.forma"}"#,
    )
    .unwrap();
    std::fs::write(
        px_base_dir.join("app.forma"),
        "forma pxbase\n\ntheme\n  space.lg: length = 24px\n",
    )
    .unwrap();
    let px_base_entry = px_base_dir.join("bad.contract");
    std::fs::write(
        &px_base_entry,
        "component A\n  view\n    column padding=\"space.lg\"\n      text \"hi\"\n",
    )
    .unwrap();
    let errs = crate::compile_path_terminal(&px_base_entry).unwrap_err();
    assert!(
        errs.iter().any(|e| e.id == "terminal-length"),
        "expected terminal-length for px-overridden space.lg, got: {errs:?}"
    );

    let _ = std::fs::remove_dir_all(&px_base_dir);
    let _ = std::fs::remove_dir_all(&dir);
}
