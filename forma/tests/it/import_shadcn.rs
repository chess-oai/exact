//! Regression tests for `forma import shadcn` (and shared CSS cascade rules):
//! `@theme` handling, selector specificity, `AccentColor` label contrast, and
//! clearing `scheme=fixed` on existing role overrides.

use crate::common::vocab;
use exact_forma::import::{shadcn, tailwind, Import};
use exact_forma::{apply_all, check, parse, undo, Op};

const EMPTY: &str = "forma app\n";

fn accepted(design: &str, import: &Import) -> String {
    let mut ops = import.ops.clone();
    ops.extend(import.offers.iter().flat_map(|o| o.ops.clone()));
    let text = apply_all(design, &ops, &vocab()).unwrap().text;
    check(&text, &vocab()).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
    text
}

fn token_value<'a>(text: &'a str, name: &str) -> &'a str {
    text.lines()
        .find_map(|l| l.trim_start().strip_prefix(&format!("{name} = ")))
        .unwrap_or_else(|| panic!("no {name} in\n{text}"))
}

#[test]
fn shadcn_reads_plain_at_theme_as_light_root_and_counts_other_at_theme_forms() {
    // Plain `@theme` contributes light `:root` values alongside `.dark`.
    let css = "@theme { --color-surface: white; } .dark { --color-surface: black; }";
    let import = shadcn::import(css, "shadcn", &parse(EMPTY).unwrap(), &vocab()).unwrap();
    assert_eq!(
        (
            import.counted.source,
            import.counted.mapped,
            import.counted.reported
        ),
        (2, 2, 0)
    );
    let text = accepted(EMPTY, &import);
    assert_eq!(
        token_value(&text, "shadcn.color-surface"),
        "light-dark(white, black)"
    );

    // `@theme default` yields to `:root` regardless of declaration order.
    for css in [
        "@theme default { --color-surface: white; } :root { --color-surface: gray; }",
        ":root { --color-surface: gray; } @theme default { --color-surface: white; }",
    ] {
        let import = shadcn::import(css, "shadcn", &parse(EMPTY).unwrap(), &vocab()).unwrap();
        assert_eq!(
            (
                import.counted.source,
                import.counted.mapped,
                import.counted.reported
            ),
            (2, 1, 1),
            "{css}"
        );
        let text = accepted(EMPTY, &import);
        assert_eq!(token_value(&text, "shadcn.color-surface"), "gray", "{css}");
    }

    // `@theme inline`, `@theme reference`, and nested rules inside `@theme`
    // are counted and reported rather than skipped uncounted.
    let css = r#"
@theme inline { --color-bg: var(--background); }
@theme reference { --color-ref: white; }
@theme { .nested { --color-bad: red; } }
:root { --background: white; }
"#;
    let import = shadcn::import(css, "shadcn", &parse(EMPTY).unwrap(), &vocab()).unwrap();
    assert_eq!(
        (
            import.counted.source,
            import.counted.mapped,
            import.counted.reported
        ),
        (4, 1, 3)
    );
    assert!(
        import
            .unmapped
            .iter()
            .any(|u| u.name == "--color-bg" && u.why.contains("@theme inline")),
        "{:?}",
        import.unmapped
    );
    assert!(
        import
            .unmapped
            .iter()
            .any(|u| u.name == "--color-ref" && u.why.contains("@theme reference")),
        "{:?}",
        import.unmapped
    );
    assert!(
        import
            .unmapped
            .iter()
            .any(|u| u.name == "--color-bad" && u.why.contains("@theme")),
        "{:?}",
        import.unmapped
    );
}

#[test]
fn css_selector_specificity_beats_source_order_in_shadcn_and_tailwind() {
    // `:root.dark` (2, 0) and `html.dark` (1, 1) both outrank a later `.dark` (1, 0).
    for (selector, want_dark) in [(":root.dark", "red"), ("html.dark", "blue")] {
        let css =
            format!(":root {{ --ink: white; }} {selector} {{ --ink: {want_dark}; }} .dark {{ --ink: black; }}");
        let import = shadcn::import(&css, "shadcn", &parse(EMPTY).unwrap(), &vocab()).unwrap();
        assert_eq!(
            (
                import.counted.source,
                import.counted.mapped,
                import.counted.reported
            ),
            (3, 2, 1),
            "{css}"
        );
        assert_eq!(import.unmapped.len(), 1);
        assert_eq!(
            import.unmapped[0].why,
            "overridden by a more specific selector for the same theme block"
        );
        let text = accepted(EMPTY, &import);
        assert_eq!(
            token_value(&text, "shadcn.ink"),
            format!("light-dark(white, {want_dark})")
        );
    }

    // `:root` (1, 0) outranks a later `html` (0, 1).
    let css = ":root { --ink: red; } html { --ink: blue; }";
    let import = shadcn::import(css, "shadcn", &parse(EMPTY).unwrap(), &vocab()).unwrap();
    let text = accepted(EMPTY, &import);
    assert_eq!(token_value(&text, "shadcn.ink"), "red");

    // Non-colour tokens obey specificity too: `:root.dark` beats later `.dark`,
    // keeping `--radius` uniform at `4px` across both schemes.
    let css = ":root { --radius: 4px; } :root.dark { --radius: 4px; } .dark { --radius: 8px; }";
    let import = shadcn::import(css, "shadcn", &parse(EMPTY).unwrap(), &vocab()).unwrap();
    let text = accepted(EMPTY, &import);
    assert!(text.contains("shadcn.radius: length = 4px\n"), "{text}");

    // Tailwind shares `engine::assemble` and follows specificity identically.
    let tw = tailwind::import(
        "@theme { --color-ink: white; } :root.dark { --color-ink: red; } .dark { --color-ink: black; }",
        "tw",
        &parse(EMPTY).unwrap(),
    )
    .unwrap();
    assert_eq!(
        (tw.counted.source, tw.counted.mapped, tw.counted.reported),
        (3, 2, 1)
    );
    assert_eq!(
        tw.unmapped[0].why,
        "overridden by a more specific selector for the same block"
    );
    let text = accepted(EMPTY, &tw);
    assert_eq!(token_value(&text, "tw.ink"), "light-dark(white, red)");
}

#[test]
fn shadcn_declines_low_contrast_accent_color_in_either_scheme() {
    // Light side too bright under white text.
    let css = ":root { --primary: #eeeeee; } .dark { --primary: #111111; }";
    let import = shadcn::import(css, "shadcn", &parse(EMPTY).unwrap(), &vocab()).unwrap();
    let accent = import
        .offers
        .iter()
        .find(|o| o.role == "AccentColor")
        .expect("AccentColor offer entry");
    assert!(accent.ops.is_empty(), "{accent:?}");
    let note = accent.note.as_deref().expect("decline note");
    assert!(
        note.contains("light") && note.contains("forma-contrast"),
        "{note}"
    );
    let text = accepted(EMPTY, &import);
    assert!(!text.contains("AccentColor = "), "{text}");
}

#[test]
fn shadcn_role_offer_clears_scheme_fixed_preserving_other_meta_and_position() {
    let before = "\
forma app

theme
  background = white  scheme=fixed  label=\"Page Bg\"
  surface = #f0f0f0
";
    let css = ":root { --background: oklch(1 0 0); } .dark { --background: oklch(0.145 0 0); }";
    let import = shadcn::import(css, "shadcn", &parse(before).unwrap(), &vocab()).unwrap();
    let bg_offer = import
        .offers
        .iter()
        .find(|o| o.role == "-exact-background")
        .expect("-exact-background offer");
    assert!(
        matches!(
            bg_offer.ops.as_slice(),
            [Op::RemoveToken { .. }, Op::AddToken { .. }]
        ),
        "{:?}",
        bg_offer.ops
    );
    let mut ops = import.ops.clone();
    ops.extend(bg_offer.ops.clone());
    let applied = apply_all(before, &ops, &vocab()).unwrap();
    check(&applied.text, &vocab()).unwrap_or_else(|e| panic!("{e:?}\n{}", applied.text));
    assert!(
        applied
            .text
            .contains("  background = shadcn.background  label=\"Page Bg\"\n"),
        "{}",
        applied.text
    );
    assert!(!applied.text.contains("scheme=fixed"), "{}", applied.text);
    // Position before `surface` is preserved.
    let bg_pos = applied.text.find("  background = ").unwrap();
    let surf_pos = applied.text.find("  surface = ").unwrap();
    assert!(bg_pos < surf_pos, "{}", applied.text);

    // Undo restores the original `scheme=fixed` declaration verbatim.
    let undone = undo(&applied.text, &applied.inverse, &vocab()).unwrap();
    assert_eq!(undone.text, before);

    // Base transaction alone holds cleanly too.
    let base_only = apply_all(before, &import.ops, &vocab()).unwrap();
    check(&base_only.text, &vocab()).unwrap_or_else(|e| panic!("{e:?}\n{}", base_only.text));

    // Re-importing the same CSS proposes nothing.
    let again = shadcn::import(css, "shadcn", &parse(&applied.text).unwrap(), &vocab()).unwrap();
    assert_eq!(again.ops, []);
    assert_eq!(again.offers, []);
}
