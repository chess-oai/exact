//! @ref LLP 1121 D3, D7 (stage 6 B) — length and number tokens: a row names
//! one as it names a colour, the kernel reads the node's slice as the row's
//! value (a length through the relative side table), a row of another kind
//! is refused, and an edit sets only the rows that read it, laying out for
//! a length and not for a number in a paint row.

use crate::scratch::Scratch;
use crate::source::{boxed, NoData, Source};
use exact_kernel::{Kernel, StyleId};
use exact_plan::Plan;
use exact_runner::Runner;

fn app(name: &str, files: &[(&str, &str)]) -> Scratch {
    let dir = Scratch::new(format!("exact2-measures-{name}-{}", std::process::id()));
    for (file, text) in files {
        let path = dir.join(file);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, text).unwrap();
    }
    dir.at("app.contract")
}

fn booted(plan: Plan) -> Runner<Source> {
    let plan = contract::bake(plan, boxed(NoData)).unwrap();
    Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

/// A row's computed value, as the kernel prints it.
fn row(r: &Runner<Source>, id: &str, style: StyleId) -> String {
    let key = r.kernel().find_by_test_id(id)[0];
    format!("{:?}", r.kernel().node_by_key(key).unwrap().computed(style))
}

const DESIGN: &str = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  space.row = 12px\n    when density=compact: 8px\n  radius.card = 6px\n  size.title = 1.25rem\n  opacity.faded: number = 0.5\n    when density=compact: 0.25\n  weight.strong = 600\n  line.tight: number = 1.2\n    when density=compact: 1.1\n  size.style = -exact-title1\n  ink = #111111\n";

#[test]
fn a_length_and_a_number_token_take_the_nodes_slice() {
    let path = app(
        "rows",
        &[
            ("app.forma", DESIGN),
            ("app.contract", "component App\n  view\n    column testId=\"card\" padding=\"space.row\" border-radius=\"radius.card\" opacity=\"opacity.faded\"\n      text \"a\" testId=\"title\" font-size=\"size.title\" font-weight=\"weight.strong\"\n      column testId=\"compact\" -exact-mode=\"density=compact\" padding=\"space.row\" opacity=\"opacity.faded\"\n        text \"b\"\n"),
        ],
    );
    let plan = contract::compile_path(&path).unwrap();
    // The table keeps each kind (LLP 1121 D7).
    let kinds: Vec<(String, u8)> = plan
        .theme
        .iter()
        .map(|t| (plan.str(t.name).to_string(), t.kind))
        .collect();
    assert!(kinds.contains(&("space.row".into(), 1)), "{kinds:?}");
    assert!(kinds.contains(&("opacity.faded".into(), 2)), "{kinds:?}");
    let mut r = booted(plan);
    assert!(
        row(&r, "card", StyleId::PaddingTop).contains("12.0"),
        "{}",
        row(&r, "card", StyleId::PaddingTop)
    );
    assert!(row(&r, "card", StyleId::BorderRadiusTopLeft).contains("6.0"));
    assert!(
        row(&r, "card", StyleId::Opacity).contains("0.5"),
        "{}",
        row(&r, "card", StyleId::Opacity)
    );
    // A `rem` token is the relative side table's entry: 1.25 × 16.
    assert!(
        row(&r, "title", StyleId::FontSize).contains("20.0"),
        "{}",
        row(&r, "title", StyleId::FontSize)
    );
    assert!(
        row(&r, "title", StyleId::FontWeight).contains("600"),
        "{}",
        row(&r, "title", StyleId::FontWeight)
    );
    // A pin's slice.
    assert!(
        row(&r, "compact", StyleId::PaddingTop).contains("8.0"),
        "{}",
        row(&r, "compact", StyleId::PaddingTop)
    );
    assert!(row(&r, "compact", StyleId::Opacity).contains("0.25"));
    // The window's mode: every row that read a token takes its slice.
    let receipt = r.set_mode("density", "compact").unwrap().unwrap();
    assert!(receipt.layout_invalidated, "a length moves geometry");
    assert!(row(&r, "card", StyleId::PaddingTop).contains("8.0"));
    assert!(row(&r, "card", StyleId::Opacity).contains("0.25"));
}

#[test]
fn a_token_in_a_row_of_another_kind_is_refused_naming_the_row() {
    let refused = |name: &str, view: &str| {
        let path = app(name, &[("app.forma", DESIGN), ("app.contract", view)]);
        contract::compile_path(&path).unwrap_err()
    };
    let e = refused(
        "number-in-length",
        "component App\n  view\n    column padding=\"opacity.faded\"\n      text \"a\"\n",
    );
    assert_eq!(e.id, "forma-kind", "{e:?}");
    assert!(e.message.contains("`padding`"), "{}", e.message);
    let e = refused(
        "length-in-number",
        "component App\n  view\n    column opacity=\"space.row\"\n      text \"a\"\n",
    );
    assert_eq!(e.id, "forma-kind", "{e:?}");
    let e = refused(
        "length-in-colour",
        "component App\n  view\n    column background-color=\"space.row\"\n      text \"a\"\n",
    );
    assert_eq!(e.id, "forma-kind", "{e:?}");
    assert!(e.message.contains("takes a colour"), "{}", e.message);
    let e = refused(
        "colour-in-length",
        "component App\n  view\n    column padding=\"ink\"\n      text \"a\"\n",
    );
    assert_eq!(e.id, "forma-kind", "{e:?}");
    // A text style is a font size only (the kernel's relative side table).
    let e = refused(
        "style-in-padding",
        "component App\n  view\n    column padding=\"size.style\"\n      text \"a\"\n",
    );
    assert_eq!(e.id, "forma-kind", "{e:?}");
    assert!(e.message.contains("-exact-title1"), "{}", e.message);
    // Only a colour is chosen again at a mode boundary (D7).
    let e = refused(
        "inherited-axis",
        "component App\n  view\n    column line-height=\"line.tight\"\n      text \"a\"\n",
    );
    assert_eq!(e.id, "forma-inherited-axis", "{e:?}");
}

/// LLP 1121 stage 6 B: a live length edit lays out and keeps state; a live
/// number edit in a paint row does not lay out. On a 1,000-row list.
#[test]
fn a_live_length_edit_lays_out_and_a_number_edit_in_a_paint_row_does_not() {
    let rows: Vec<String> = (0..1000).map(|i| i.to_string()).collect();
    let view = format!("component App\n  state count = 0\n  state rows: number[] = [{}]\n  action bump\n    count = count + 1\n  view\n    column\n      button press=bump testId=\"bump\"\n        text `${{count}}` testId=\"count\"\n      for i in rows key=i\n        row testId=`row-${{i}}` padding=\"space.row\" opacity=\"opacity.faded\"\n          text `${{i}}`\n", rows.join(", "));
    let path = app("live", &[("app.forma", DESIGN), ("app.contract", &view)]);
    let mut r = booted(contract::compile_path(&path).unwrap());
    let bump = {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id("bump")[0]).unwrap().id
    };
    r.dispatch(bump, exact_runner::Event::Press).unwrap();
    let started = std::time::Instant::now();
    let (receipt, set) = r.set_token("space.row", "20px", &["20px", "16px"]).unwrap();
    let length = started.elapsed();
    // `padding` writes four rows a node.
    assert_eq!(set, 4000, "only the rows that read `space.row`");
    assert!(receipt.layout_invalidated, "a length lays out");
    assert!(row(&r, "row-999", StyleId::PaddingLeft).contains("20.0"));
    let started = std::time::Instant::now();
    let (receipt, set) = r
        .set_token("opacity.faded", "0.75", &["0.75", "0.5"])
        .unwrap();
    let number = started.elapsed();
    assert_eq!(set, 1000);
    assert!(!receipt.layout_invalidated, "an opacity paints");
    assert!(row(&r, "row-7", StyleId::Opacity).contains("0.75"));
    // State stands: the edit rebuilt nothing.
    let count = r.kernel().find_by_test_id("count")[0];
    let text = format!("{:?}", r.kernel().node_by_key(count).unwrap());
    assert!(text.contains('1'), "{text}");
    eprintln!("length edit {length:?}, number edit {number:?} (1000 rows)");
}

/// Every tuple's value is checked against the row, not the default's
/// alone; a computed string may name a number token in a number row, and
/// the kernel reads a token only in a row of its kind at run time.
#[test]
fn every_tuples_value_is_checked_and_a_computed_name_reads_its_kind() {
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  space.row = 12px\n    when density=compact: -exact-body\n  opacity.faded: number = 0.5\n  space.gap = 4px\n";
    let path = app(
        "tuples",
        &[
            ("app.forma", design),
            (
                "app.contract",
                "component App\n  view\n    column padding=\"space.row\"\n      text \"a\"\n",
            ),
        ],
    );
    let e = contract::compile_path(&path).unwrap_err();
    assert_eq!(e.id, "forma-kind", "{e:?}");
    assert!(e.message.contains("-exact-body"), "{}", e.message);
    // A state's string naming a number token, in a number row; and one naming
    // a number token in a length row, which the kernel does not resolve there.
    let path = app("computed", &[("app.forma", design), ("app.contract", "component App\n  state alpha = \"opacity.faded\"\n  state wide = \"opacity.faded\"\n  view\n    column testId=\"card\" opacity=alpha width=wide\n      text \"a\"\n")]);
    let r = booted(contract::compile_path(&path).unwrap());
    assert!(
        row(&r, "card", StyleId::Opacity).contains("0.5"),
        "{}",
        row(&r, "card", StyleId::Opacity)
    );
    assert!(
        !row(&r, "card", StyleId::Width).contains("0.5"),
        "{}",
        row(&r, "card", StyleId::Width)
    );
    let journal: Vec<&str> = r.journal().collect();
    assert!(journal.iter().any(|l| l.contains("width")), "{journal:?}");
}

/// A token's name passed through a component's prop, and read twice (an
/// expansion `let`), is checked against the row as a literal is.
#[test]
fn a_tokens_name_through_a_prop_is_checked_as_written() {
    let card = |row: &str| {
        format!("component App\n  view\n    Card(o=\"opacity.faded\")\n\ncomponent Card\n  props\n    o: string\n  derive twice = o\n  view\n    column testId=\"card\" {row}=twice\n      text \"a\" testId=(twice == \"x\" ? \"x\" : \"y\")\n")
    };
    let path = app(
        "prop-ok",
        &[("app.forma", DESIGN), ("app.contract", &card("opacity"))],
    );
    let r = booted(contract::compile_path(&path).unwrap());
    assert!(
        row(&r, "card", StyleId::Opacity).contains("0.5"),
        "{}",
        row(&r, "card", StyleId::Opacity)
    );
    let path = app(
        "prop-refused",
        &[("app.forma", DESIGN), ("app.contract", &card("padding"))],
    );
    let e = contract::compile_path(&path).unwrap_err();
    assert_eq!(e.id, "forma-kind", "{e:?}");
}

/// Review round 2: a tuple's value meets what the compiler adds to the
/// kernel's codec (a press scale is positive), as a literal does.
#[test]
fn a_tuples_value_meets_the_rows_own_rules() {
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  press.amount: number = 0.97\n    when density=compact: 0\n";
    let path = app("press-zero", &[("app.forma", design), ("app.contract", "component App\n  view\n    button -exact-press-scale=\"press.amount\"\n      text \"a\"\n")]);
    let e = contract::compile_path(&path).unwrap_err();
    assert_eq!(e.id, "forma-kind", "{e:?}");
    assert!(e.message.contains("positive scale"), "{}", e.message);
}

/// Review round 3: a computed string in a number row may name any number
/// token, so each must suit the row in every app mode; an inherited row
/// reads no varying token at run time, as a literal naming one is refused.
#[test]
fn a_computed_name_meets_the_rows_rules_and_inherited_rows_read_no_varying_token() {
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  press.amount: number = 0.97\n    when density=compact: 0\n  line.tight: number = 1.2\n    when density=compact: 1.1\n";
    let path = app("computed-press", &[("app.forma", design), ("app.contract", "component App\n  state s = \"press.amount\"\n  view\n    button -exact-press-scale=s\n      text \"a\"\n")]);
    let e = contract::compile_path(&path).unwrap_err();
    assert_eq!(e.id, "forma-kind", "{e:?}");
    assert!(
        e.message.contains("press.amount") && e.message.contains("positive scale"),
        "{}",
        e.message
    );
    let ok = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  line.tight: number = 1.2\n    when density=compact: 1.1\n";
    let path = app("computed-inherited", &[("app.forma", ok), ("app.contract", "component App\n  state w = \"line.tight\"\n  view\n    column testId=\"col\" line-height=w\n      text \"a\"\n")]);
    let r = booted(contract::compile_path(&path).unwrap());
    assert!(
        !row(&r, "col", StyleId::LineHeight).contains("1.2"),
        "{}",
        row(&r, "col", StyleId::LineHeight)
    );
    let journal: Vec<&str> = r.journal().collect();
    assert!(
        journal
            .iter()
            .any(|l| l.contains("line-height") || l.contains("line_height")),
        "{journal:?}"
    );
}

#[test]
fn unknown_whole_value_tokens_report_at_the_value() {
    let base_src = r#"component App
  view
    column padding="space.card"
      view width="space.missing"
      view border-radius="radius.missing"
      text "a" font-size="size.missing"
      view width="_eu.nope"
      row background-color="surface.muted"
        text "b" color="_eu.ink"
"#;
    let params_only = r##"component App
  params
    tint: color = "#123456"
  view
    column padding="space.card" background-color="param.tint"
      view width="space.missing"
      view border-radius="radius.missing"
      text "a" font-size="size.missing"
      view width="_eu.nope"
      row background-color="surface.muted"
        text "b" color="_eu.ink"
      text "c" color="brnad"
"##;
    let expected: &[(&str, &str)] = &[
        ("space.card", "\"space.card\""),
        ("space.missing", "\"space.missing\""),
        ("radius.missing", "\"radius.missing\""),
        ("size.missing", "\"size.missing\""),
        ("_eu.nope", "\"_eu.nope\""),
        ("surface.muted", "\"surface.muted\""),
        ("_eu.ink", "\"_eu.ink\""),
    ];
    for &(mode, design, src, has_design) in &[
        ("with-design", Some(DESIGN), base_src, true),
        ("no-design", None, base_src, false),
        ("params-only", None, params_only, false),
    ] {
        let mut files = vec![("app.contract", src)];
        if let Some(d) = design {
            files.push(("app.forma", d));
        }
        let path = app(&format!("whole-unknown-{mode}"), &files);
        let errors = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert_eq!(
            errors.len(),
            expected.len() + usize::from(mode == "params-only"),
            "{mode}: {errors:#?}"
        );
        for &(token, needle) in expected {
            let (line, col) = src
                .lines()
                .enumerate()
                .find_map(|(i, l)| l.find(needle).map(|c| (i as u32 + 1, c as u32 + 1)))
                .unwrap();
            let err = errors
                .iter()
                .find(|e| (e.span.line, e.span.col) == (line, col))
                .unwrap_or_else(|| panic!("{mode}: missing {token} at {line}:{col}: {errors:#?}"));
            assert_eq!(err.id, "forma-unknown-token", "{mode}: {err}");
            assert!(
                err.message.contains(&format!("`{token}` is no token")),
                "{mode}: {err}"
            );
            if has_design {
                assert!(
                    err.message.contains("of this app's design")
                        && !err.message.contains("no `app.forma`"),
                    "{mode}: {err}"
                );
            } else {
                assert!(
                    err.message.contains(
                        "This app has no `app.forma`. Add the token to its `theme` block."
                    ),
                    "{mode}: {err}"
                );
            }
        }
        if mode == "params-only" {
            let brnad = errors
                .iter()
                .find(|e| e.message.contains("`brnad`"))
                .expect("params-only undotted colour");
            assert_eq!(brnad.id, "forma-unknown-token", "{brnad}");
            assert!(
                brnad.message.contains(
                    "`brnad` is no token, no role and no CSS colour. This app has no `app.forma`."
                ),
                "{brnad}"
            );
        }
    }

    // Copied component file points to the literal in the copied file.
    let card = "component Card\n  view\n    column width=\"space.missing\"\n      text \"a\"\n";
    let path = app(
        "copied-whole-token",
        &[
            ("ui/card.contract", card),
            (
                "app.contract",
                "use Card from \"./ui/card.contract\"\ncomponent App\n  view\n    Card()\n",
            ),
        ],
    );
    let err = contract::compile_path(&path).expect_err("refused");
    assert_eq!(err.id, "forma-unknown-token", "{err}");
    assert!(
        err.file
            .as_deref()
            .is_some_and(|p| p.ends_with("card.contract")),
        "{err}"
    );
    assert_eq!((err.span.line, err.span.col), (3, 18), "{err}");

    // Standalone component file beside an `app.forma` that declares `space.row`:
    // default design discovery runs for `app.contract`, so building `card.contract`
    // directly says no app design was loaded for this entry (without naming
    // `app.contract` or `app.forma`), while building `app.contract` succeeds.
    let standalone_dir = Scratch::new(format!("exact2-measures-standalone-{}", std::process::id()));
    std::fs::write(standalone_dir.join("app.forma"), DESIGN).unwrap();
    std::fs::write(
        standalone_dir.join("card.contract"),
        "component Card\n  view\n    view width=\"space.row\"\n",
    )
    .unwrap();
    std::fs::write(
        standalone_dir.join("app.contract"),
        "use Card from \"./card.contract\"\ncomponent App\n  view\n    Card()\n",
    )
    .unwrap();
    contract::compile_path(&standalone_dir.join("app.contract")).unwrap();
    let err = contract::compile_path(&standalone_dir.join("card.contract"))
        .expect_err("standalone refused");
    assert_eq!(err.id, "forma-unknown-token", "{err}");
    assert!(
        err.message
            .contains("No app design was loaded for this entry.")
            && !err.message.contains("app.contract")
            && !err.message.contains("app.forma"),
        "{err}"
    );

    // Independent non-`app.contract` entry (`terminal.contract --surface terminal`,
    // no `app.contract` or `app.json`): states that no app design was loaded for
    // this entry and stops without telling the author to build `app.contract`.
    let terminal_dir = Scratch::new(format!("exact2-measures-terminal-{}", std::process::id()));
    let terminal_path = terminal_dir.join("terminal.contract");
    std::fs::write(
        &terminal_path,
        "component App\n  view\n    view width=\"space.missing\"\n",
    )
    .unwrap();
    let errors = contract::compile_path_advised(
        &terminal_path,
        true,
        contract_lower::Profile::Terminal,
        contract_lower::MAX_WARNINGS,
    )
    .compiled
    .0
    .err()
    .expect("terminal entry refused");
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].id, "forma-unknown-token", "{}", errors[0]);
    assert!(
        errors[0]
            .message
            .contains("No app design was loaded for this entry.")
            && !errors[0].message.contains("app.contract")
            && !errors[0].message.contains("app.forma"),
        "{}",
        errors[0]
    );

    // A row whose text the loader rewrote from `var(...)` keeps token boundaries
    // (`space.row px`, never a synthesized `space.rowpx` token) and reports
    // `lower-attr-value`, while an adjacent authored `width="space.missing"`
    // still reports `forma-unknown-token`.
    let var_card = "component Card\n  view\n    view width=\"var(--space.row)px\"\n";
    let var_app = r#"use Card from "./ui/card.contract"
style BadVar
  width="var(--space.row)px"
component App
  view
    column
      view width="var(--space.row)px"
      view class=BadVar
      Card()
      view width="space.missing"
"#;
    let var_path = app(
        "var-rewritten-ineligible",
        &[
            ("app.forma", DESIGN),
            ("ui/card.contract", var_card),
            ("app.contract", var_app),
        ],
    );
    let errors = contract::compile_path_all(&var_path, false)
        .err()
        .expect("refused");
    let var_errors: Vec<_> = errors
        .iter()
        .filter(|e| e.message.contains("space.row px"))
        .collect();
    assert_eq!(var_errors.len(), 3, "{errors:#?}");
    for e in var_errors {
        assert_eq!(e.id, "lower-attr-value", "{e}");
        assert!(!e.message.contains("space.rowpx"), "{e}");
    }
    let missing = errors
        .iter()
        .find(|e| e.message.contains("`space.missing`"))
        .expect("direct missing token");
    assert_eq!(missing.id, "forma-unknown-token", "{missing}");

    // Inline `theme` counts as a design (does not say the app has no `app.forma`).
    let inline =
        "theme\n  brand = \"#0a7aff\"\n\ncomponent App\n  view\n    view width=\"space.missing\"\n";
    let err = contract::compile(inline).expect_err("refused");
    assert_eq!(err.id, "forma-unknown-token", "{err}");
    assert!(
        err.message.contains("of this app's design") && !err.message.contains("no `app.forma`"),
        "{err}"
    );
}

#[test]
fn malformed_declared_and_non_whole_forms_keep_baseline_diagnostics() {
    let malformed = r#"component App
  view
    column
      view width="12pzz"
      view width="wat"
      view width="12.5pzz"
      view width="12pzz /* team.note */"
      view padding="not a length"
      view padding="1px solid"
      view display="foo.bar"
      view background-image="hero.png"
      view box-shadow="red"
      view box-shadow="shadow.missing"
      text "s" -webkit-text-stroke="tok.missing"
      text "c" color="notacolor"
"#;
    let path = app("malformed-no-design", &[("app.contract", malformed)]);
    let errors = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    assert_eq!(errors.len(), 12, "{errors:#?}");
    for e in &errors {
        assert_eq!(e.id, "lower-attr-value", "{e}");
    }

    // Declared tokens of other kinds or in a design whose fold failed never
    // report missing, nor does an unparsed `app.forma`.
    let icon_and_broken = "forma t\n\ntheme\n  ink.brand = #123456\n  space.card = 12px\n  space.bad: length = nonsense\n\nicons\n  icon.sun = icon(sf \"sun.max\")\n";
    let path = app(
        "declared-not-missing",
        &[
            ("app.forma", icon_and_broken),
            (
                "app.contract",
                "component App\n  view\n    column padding=\"icon.sun\"\n      view width=\"space.card\"\n      text \"a\" color=\"ink.brand\"\n",
            ),
        ],
    );
    let errors = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    assert!(
        errors
            .iter()
            .filter(|e| e
                .file
                .as_deref()
                .is_some_and(|p| p.ends_with("app.contract")))
            .all(|e| e.id != "forma-unknown-token"),
        "{errors:#?}"
    );

    let path = app(
        "unparsed-design",
        &[
            ("app.forma", "forma t\n\ntheme\n  === bad syntax\n"),
            (
                "app.contract",
                "component App\n  view\n    view width=\"space.missing\"\n",
            ),
        ],
    );
    let errors = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    assert!(
        errors
            .iter()
            .filter(|e| e
                .file
                .as_deref()
                .is_some_and(|p| p.ends_with("app.contract")))
            .all(|e| e.id != "forma-unknown-token"),
        "{errors:#?}"
    );

    // Shorthands, CSS math, grid track functions, conditional arms, state parts,
    // custom properties and colour lists all report `forma-unknown-token`.
    let other_forms = r#"component App
  state on = true
  view
    column
      view padding="0 space.missing"
      view flex="1 space.basis"
      view width="calc(space.missing + 4px)"
      view display="grid" grid-template-columns="repeat(2, space.missing)"
      view width=(on ? "space.a" : "space.b")
      button "go"
        :active
          translate="space.missing"
      view --gutter="space.missing"
      view filter="url(#f/*) drop-shadow(0 1px 2px ink.shadow)"
      view background-image="url(assets/*), linear-gradient(ink.shadow, red)"
      view border-color="red brand"
"#;
    let path = app(
        "other-forms-baseline",
        &[("app.forma", DESIGN), ("app.contract", other_forms)],
    );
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
            "forma-unknown-token",
            "forma-unknown-token",
            "forma-unknown-token",
            "forma-unknown-token",
            "forma-unknown-token",
            "forma-unknown-token",
            "forma-unknown-token",
        ],
        "{errors:#?}"
    );
    assert!(
        errors[10].message.contains("border-color=\"red brand\""),
        "{}",
        errors[10]
    );

    // Specific non-grammar refusals (`--exact-*`, hanging `text-indent`,
    // `param.*` prefix) survive unchanged, both with and without a design.
    let specific = r#"component App
  view
    column
      view width="space.own--exact-gap"
      text "a" text-indent="indent.lead hanging"
      view width="param.a.b"
"#;
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![("app.contract", specific)];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("specific-refusals-{mode}"), &files);
        let errors = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert_eq!(errors.len(), 3, "{mode}: {errors:#?}");
        assert!(
            errors.iter().all(|e| e.id == "lower-attr-value"),
            "{mode}: {errors:#?}"
        );
        assert!(
            errors[0].message.contains("`--exact-*`"),
            "{mode}: {}",
            errors[0]
        );
        assert!(
            errors[1].message.contains("`hanging`"),
            "{mode}: {}",
            errors[1]
        );
    }

    // Params-only apps never suggest declaring invalid, reserved or role names
    // in `app.forma`.
    let params_bad = r##"component App
  params
    tint: color = "#123456"
  view
    column background-color="param.tint"
      text "a" color="brand..muted"
      text "b" color="-exact-tint"
      text "c" color="solid"
      text "d" color="label"
"##;
    let path = app("params-only-undeclarable", &[("app.contract", params_bad)]);
    let errors = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    assert_eq!(errors.len(), 4, "{errors:#?}");
    assert!(
        errors.iter().all(|e| !e.message.contains("Add the token")),
        "{errors:#?}"
    );

    // A package-declared icon with no `app.forma` never suggests redeclaring
    // that name in `app.forma`, while an unknown app length token still does.
    let pkg_icon_path = app(
        "pkg-icon-no-design",
        &[
            ("package.json", r#"{"name":"app"}"#),
            (
                "node_modules/@acme/reading/package.json",
                r#"{"name":"@acme/reading","main":"index.contract"}"#,
            ),
            (
                "node_modules/@acme/reading/index.contract",
                "component Reader\n  view\n    view width=\"reading.pad\"\n",
            ),
            (
                "node_modules/@acme/reading/reading.forma",
                "forma reading\n\ntheme\n  reading.pad = 12px\n\nicons\n  reading.sun = icon(sf \"sun.max\")\n",
            ),
            (
                "app.contract",
                "use Reader from \"@acme/reading\"\ncomponent App\n  view\n    column\n      Reader()\n      text \"a\" color=\"reading.sun\"\n      view background-color=\"reading.sun\"\n      view width=\"space.missing\"\n",
            ),
        ],
    );
    let errors = contract::compile_path_all(&pkg_icon_path, false)
        .err()
        .expect("refused");
    assert_eq!(errors.len(), 3, "{errors:#?}");
    assert!(
        errors[0].id == "forma-unknown-token" && !errors[0].message.contains("Add the token"),
        "{}",
        errors[0]
    );
    assert!(
        errors[1].id == "forma-unknown-token" && !errors[1].message.contains("Add the token"),
        "{}",
        errors[1]
    );
    assert!(
        errors[2].id == "forma-unknown-token"
            && errors[2].message.contains("This app has no `app.forma`"),
        "{}",
        errors[2]
    );

    // A private library package owns its namespace: unknown names under it
    // keep `forma-package-unknown` without suggesting an app declaration.
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![
            ("package.json", r#"{"name":"app"}"#),
            (
                "node_modules/@acme/reading/package.json",
                r#"{"name":"@acme/reading","private":true,"main":"index.contract"}"#,
            ),
            (
                "node_modules/@acme/reading/index.contract",
                "component Reader\n  view\n    view width=\"reading.pad\"\n",
            ),
            (
                "node_modules/@acme/reading/reading.forma",
                "forma reading\n\ntheme\n  reading.pad = 12px\n",
            ),
            (
                "app.contract",
                "use Reader from \"@acme/reading\"\ncomponent App\n  view\n    column\n      Reader()\n      view width=\"reading.gap\"\n      text \"a\" color=\"reading.gap\"\n",
            ),
        ];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("lib-ns-{mode}"), &files);
        let errors = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert!(
            errors.iter().any(|e| e.id == "forma-package-unknown"),
            "{mode}: {errors:#?}"
        );
        assert!(
            errors.iter().all(|e| !e.message.contains("Add the token")),
            "{mode}: {errors:#?}"
        );
        assert!(
            errors
                .iter()
                .any(|e| e.id == "lower-attr-value" && e.message.contains("reading.gap")),
            "{mode}: {errors:#?}"
        );
    }

    // A public package design rejected during merge (e.g. forbidden `exports`)
    // still records its pre-merge declarations so its tokens never suggest
    // adding to `app.forma`, while an unknown app token still gets
    // `forma-unknown-token`.
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![
            ("package.json", r#"{"name":"app"}"#),
            (
                "node_modules/@acme/reading/package.json",
                r#"{"name":"@acme/reading","main":"index.contract"}"#,
            ),
            (
                "node_modules/@acme/reading/index.contract",
                "component Reader\n  view\n    view width=\"reading.pad\"\n",
            ),
            (
                "node_modules/@acme/reading/reading.forma",
                "forma reading\n\ntheme\n  reading.pad = 12px\n\nexports\n  reading.pad\n",
            ),
            (
                "app.contract",
                "use Reader from \"@acme/reading\"\ncomponent App\n  view\n    column\n      Reader()\n      view width=\"reading.pad\"\n      view width=\"space.missing\"\n",
            ),
        ];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("pkg-exports-dropped-{mode}"), &files);
        let errors = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert!(
            errors.iter().any(|e| e.id == "forma-package-block"),
            "{mode}: {errors:#?}"
        );
        let pad_errs: Vec<_> = errors
            .iter()
            .filter(|e| e.message.contains("reading.pad") && e.id != "forma-package-block")
            .collect();
        assert_eq!(pad_errs.len(), 2, "{mode}: {errors:#?}");
        assert!(
            pad_errs.iter().all(|e| e.id == "lower-attr-value"),
            "{mode}: {pad_errs:#?}"
        );
        let missing = errors
            .iter()
            .find(|e| e.message.contains("space.missing"))
            .expect("missing app token");
        assert_eq!(missing.id, "forma-unknown-token", "{mode}: {missing}");
    }

    // A syntax error in `reading.forma` suppresses missing-token rewording
    // only for `reading.*`, never for unrelated app rows (`space.missing`).
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![
            ("package.json", r#"{"name":"app"}"#),
            (
                "node_modules/@acme/reading/package.json",
                r#"{"name":"@acme/reading","main":"index.contract"}"#,
            ),
            (
                "node_modules/@acme/reading/index.contract",
                "component Reader\n  view\n    view width=\"reading.pad\"\n",
            ),
            (
                "node_modules/@acme/reading/reading.forma",
                "forma reading\n\ntheme\n  === bad syntax\n",
            ),
            (
                "app.contract",
                "use Reader from \"@acme/reading\"\ncomponent App\n  view\n    column\n      Reader()\n      view width=\"reading.pad\"\n      view width=\"space.missing\"\n",
            ),
        ];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("pkg-unparsed-ns-{mode}"), &files);
        let errors = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert!(
            errors.iter().any(|e| e.id == "forma-syntax"),
            "{mode}: {errors:#?}"
        );
        let pad_errs: Vec<_> = errors
            .iter()
            .filter(|e| e.message.contains("reading.pad"))
            .collect();
        assert_eq!(pad_errs.len(), 2, "{mode}: {errors:#?}");
        assert!(
            pad_errs.iter().all(|e| e.id == "lower-attr-value"),
            "{mode}: {pad_errs:#?}"
        );
        let missing = errors
            .iter()
            .find(|e| e.message.contains("space.missing"))
            .expect("missing app token");
        assert_eq!(missing.id, "forma-unknown-token", "{mode}: {missing}");
    }

    // State-part rows (`:hover`, `:focus-visible`, `:active`, `:disabled`,
    // `:checked`) report `forma-unknown-token` at the value literal both with
    // and without `app.forma`.
    let state_src = r#"component App
  state off = true
  state on = true
  view
    column
      view
        :hover
          background-color="surface.missing"
      view
        :focus-visible
          background-color="surface.missing"
      view
        :active
          background-color="surface.missing"
      button "go" appearance="none" disabled=off
        :disabled
          background-color="surface.missing"
      button "pick" appearance="none" aria-checked=on
        :checked
          background-color="surface.missing"
"#;
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![("app.contract", state_src)];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("state-looks-{mode}"), &files);
        let errors = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert_eq!(errors.len(), 5, "{mode}: {errors:#?}");
        assert!(
            errors
                .iter()
                .all(|e| e.id == "forma-unknown-token" && e.span.col == 28),
            "{mode}: {errors:#?}"
        );
    }

    // Synthesized attributes — `class=(on ? A : B)` shorthand expansion,
    // `transform="translate(...)"`, and template-folded strings — never trigger
    // whole-token rewording and keep their own refusal at their original span.
    let synth_src = r#"style A
  padding="0 space.missing"

style B
  padding="0 space.missing"
  padding-top="12px"

component App
  state on = true
  view
    column
      view class=(on ? A : B)
      view transform="translate(space.missing)"
      view width=`space.${"missing"}`
"#;
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![("app.contract", synth_src)];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("synthesized-attrs-{mode}"), &files);
        let errors = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert_eq!(errors.len(), 4, "{mode}: {errors:#?}");
        // The box `transform` refuses its own value (`lower-attr-tag`).
        assert_eq!(
            errors.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            [
                "lower-attr-value",
                "lower-attr-value",
                "lower-attr-tag",
                "lower-attr-value"
            ],
            "{mode}: {errors:#?}"
        );
        assert_eq!(
            (errors[0].span.line, errors[0].span.col),
            (2, 3),
            "{mode}: {}",
            errors[0]
        );
        assert_eq!(
            (errors[1].span.line, errors[1].span.col),
            (2, 3),
            "{mode}: {}",
            errors[1]
        );
    }

    // Undotted colour rewording depends on a non-empty bound theme table:
    // a duration-only param binds none (`color="brnad"` stays `lower-attr-value`),
    // while a linked package design binds one (`color="brnad"` reports
    // `forma-unknown-token` naming the missing `app.forma`).
    let duration_src = r#"component App
  params
    fade: duration = "200ms"
  view
    column transition="opacity param.fade"
      text "a" color="brnad"
      text "b" color="ink.missing"
"#;
    let path = app("duration-param-undotted", &[("app.contract", duration_src)]);
    let errors = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    assert_eq!(errors.len(), 2, "{errors:#?}");
    assert_eq!(errors[0].id, "lower-attr-value", "{}", errors[0]);
    assert_eq!(errors[1].id, "forma-unknown-token", "{}", errors[1]);
    assert!(
        errors[1].message.contains("This app has no `app.forma`"),
        "{}",
        errors[1]
    );

    let pkg_brnad_path = app(
        "pkg-bound-undotted",
        &[
            ("package.json", r#"{"name":"app"}"#),
            (
                "node_modules/@acme/reading/package.json",
                r#"{"name":"@acme/reading","main":"index.contract"}"#,
            ),
            (
                "node_modules/@acme/reading/index.contract",
                "component Reader\n  view\n    view width=\"reading.pad\"\n",
            ),
            (
                "node_modules/@acme/reading/reading.forma",
                "forma reading\n\ntheme\n  reading.pad = 12px\n",
            ),
            (
                "app.contract",
                "use Reader from \"@acme/reading\"\ncomponent App\n  view\n    column\n      Reader()\n      text \"a\" color=\"brnad\"\n",
            ),
        ],
    );
    let errors = contract::compile_path_all(&pkg_brnad_path, false)
        .err()
        .expect("refused");
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].id, "forma-unknown-token", "{}", errors[0]);
    assert!(
        errors[0].message.contains(
            "`brnad` is no token, no role and no CSS colour. This app has no `app.forma`."
        ),
        "{}",
        errors[0]
    );

    // Substituted component arguments report `forma-unknown-token` at the
    // caller's literal in both `no-design` and `with-design` modes, alongside
    // literals authored inside the component or its slot fill.
    let prop_src = r#"component App
  view
    Holder(size="space.missing", tint="ink.missing")
      view width="space.slot"

component Holder
  props
    size: string
    tint: string
  slot
  view
    column width=size color=tint height="space.own"
      children
"#;
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![("app.contract", prop_src)];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("component-prop-subst-{mode}"), &files);
        let errors = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert_eq!(errors.len(), 4, "{mode}: {errors:#?}");
        // Both `width=size` and `color=tint` report `forma-unknown-token` at caller line 3.
        assert_eq!(errors[0].id, "forma-unknown-token", "{mode}: {}", errors[0]);
        assert_eq!(errors[0].span.line, 3, "{mode}: {}", errors[0]);
        assert_eq!(errors[1].id, "forma-unknown-token", "{mode}: {}", errors[1]);
        assert_eq!(errors[1].span.line, 3, "{mode}: {}", errors[1]);
        // Own literal inside `Holder` (`height="space.own"`) and slot fill (`width="space.slot"`).
        assert_eq!(errors[2].id, "forma-unknown-token", "{mode}: {}", errors[2]);
        assert_eq!(errors[2].span.line, 12, "{mode}: {}", errors[2]);
        assert_eq!(errors[3].id, "forma-unknown-token", "{mode}: {}", errors[3]);
        assert_eq!(errors[3].span.line, 4, "{mode}: {}", errors[3]);
    }

    // A declared colour token on a length row keeps `forma-kind`.
    let path = app(
        "wrong-kind-length",
        &[
            ("app.forma", "forma t\n\ntheme\n  ink = #111111\n"),
            (
                "app.contract",
                "component App\n  view\n    view width=\"ink\"\n",
            ),
        ],
    );
    let err = contract::compile_path(&path).expect_err("refused");
    assert_eq!(err.id, "forma-kind", "{err}");
}

#[test]
fn token_diagnostic_edges_text_indent_light_dark_and_var_suffix() {
    // 1. `text-indent="indent.hanging"` / `indent.each-line` with length tokens
    //    must not trip the keyword substring check, while literal keywords stay refused.
    let indent_design =
        "forma t\n\ntheme\n  indent.hanging: length = 12px\n  indent.each-line: length = 16px\n";
    let indent_ok = app(
        "indent-token-names",
        &[
            ("app.forma", indent_design),
            (
                "app.contract",
                "component App\n  view\n    column\n      text \"a\" text-indent=\"indent.hanging\"\n      text \"b\" text-indent=\"indent.each-line\"\n",
            ),
        ],
    );
    assert!(
        contract::compile_path(&indent_ok).is_ok(),
        "length tokens containing hanging/each-line must compile"
    );
    for bad in ["12px hanging", "12px each-line", "hanging", "50%"] {
        let src = format!("component App\n  view\n    text \"a\" text-indent=\"{bad}\"\n");
        let err = contract::compile(&src).expect_err(bad);
        assert_eq!(err.id, "lower-attr-value", "{bad}: {err}");
    }

    // 2. `color="light-dark(ink.other, ink.missing)"` with `ink.other` declared
    //    reports `ink.missing` once at that span, not twice.
    let ld_design = "forma t\n\ntheme\n  ink.other = #112233\n";
    let ld_path = app(
        "light-dark-dedup",
        &[
            ("app.forma", ld_design),
            (
                "app.contract",
                "component App\n  view\n    text \"a\" color=\"light-dark(ink.other, ink.missing)\"\n",
            ),
        ],
    );
    let ld_errors = contract::compile_path_all(&ld_path, false)
        .err()
        .expect("refused");
    let at_line3: Vec<_> = ld_errors.iter().filter(|e| e.span.line == 3).collect();
    assert_eq!(
        at_line3.len(),
        1,
        "ink.missing must be reported once: {ld_errors:#?}"
    );
    assert_eq!(at_line3[0].id, "forma-unknown-token");
    assert!(at_line3[0].message.contains("`ink.missing`"));

    // 3. `color="var(--pane.primary).stripe"` must never join into a declared
    //    `pane.primary.stripe` token (and prefix `foo.var(--pane.primary)` must
    //    never join into `foo.pane.primary`).
    let var_design =
        "forma t\n\ntheme\n  pane.primary = #112233\n  pane.primary.stripe = #445566\n  foo.pane.primary = #778899\n";
    for bad in ["var(--pane.primary).stripe", "foo.var(--pane.primary)"] {
        let p = app(
            "var-no-suffix-join",
            &[
                ("app.forma", var_design),
                (
                    "app.contract",
                    &format!("component App\n  view\n    text \"a\" color=\"{bad}\"\n"),
                ),
            ],
        );
        let err = contract::compile_path(&p).expect_err(bad);
        assert_eq!(err.id, "lower-attr-value", "{bad}: {err}");
    }
}

#[test]
fn state_parts_custom_props_numbers_urls_and_atoms_report_missing_tokens() {
    // 1. State-part rows: `:active translate`, `:active opacity`, `:hover border-color`,
    //    `:disabled opacity`, and style-supplied `:active translate`.
    let state_src = r#"style Pressed
  :active
    translate="space.from_class"

component App
  state off = true
  view
    column
      button "a"
        :active
          translate="space.missing"
      button "b"
        :active
          opacity="opacity.missing"
      view
        :hover
          border-color="surface.missing"
      button "c" appearance="none" disabled=off
        :disabled
          opacity="opacity.missing"
      button "d" class=Pressed
"#;
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![("app.contract", state_src)];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("state-parts-missing-{mode}"), &files);
        let errors = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert_eq!(errors.len(), 5, "{mode}: {errors:#?}");
        for e in &errors {
            assert_eq!(e.id, "forma-unknown-token", "{mode}: {e}");
            // Points at the quoted literal, not the attribute name.
            assert!(e.span.col > 12, "{mode}: {e}");
        }
        let expected_tail = if with_design {
            "of this app's design"
        } else {
            "This app has no `app.forma`"
        };
        assert!(
            errors.iter().all(|e| e.message.contains(expected_tail)),
            "{mode}: {errors:#?}"
        );
    }

    // Conditional state rows report each missing arm; non-dotted state rows keep `lower-attr-value`.
    let state_non_whole = r#"component App
  state off = true
  state on = true
  view
    column
      button "a" appearance="none" disabled=off
        :disabled
          background-color=(on ? "surface.a" : "surface.b")
      button "b" appearance="none" disabled=off
        :disabled
          background-color="notacolor"
"#;
    let path = app("state-non-whole", &[("app.contract", state_non_whole)]);
    let errors = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    assert_eq!(
        errors.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        [
            "forma-unknown-token",
            "forma-unknown-token",
            "lower-attr-value"
        ],
        "{errors:#?}"
    );

    // 2. Custom property declarations naming missing dotted length tokens.
    let custom_src = "component App\n  view\n    view --gutter=\"space.missing\"\n";
    for &(mode, with_design, tail) in &[
        ("no-design", false, "This app has no `app.forma`"),
        ("with-design", true, "of this app's design"),
    ] {
        let mut files = vec![("app.contract", custom_src)];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("custom-prop-{mode}"), &files);
        let err = contract::compile_path(&path).expect_err(mode);
        assert_eq!(err.id, "forma-unknown-token", "{mode}: {err}");
        assert_eq!((err.span.line, err.span.col), (3, 19), "{mode}: {err}");
        assert!(
            err.message.contains("`--gutter=\"space.missing\"`"),
            "{mode}: {err}"
        );
        assert!(err.message.contains(tail), "{mode}: {err}");
    }
    let standalone = contract::compile(custom_src).expect_err("standalone custom prop");
    assert_eq!(standalone.id, "forma-unknown-token", "{standalone}");
    assert!(
        standalone.message.contains("No app design was loaded"),
        "{standalone}"
    );
    // Declared colour token, literal colour, non-dotted, and conditional custom props stay `lower-attr-value`;
    // a substituted prop literal reports `forma-unknown-token` at the caller's literal.
    let custom_keep = r##"component App
  state on = true
  view
    column
      view --a="#ff0000"
      view --b="ink.primary"
      view --c="10cqw"
      view --d=(on ? "space.a" : "space.b")
      Card(g="space.missing")

component Card
  props
    g: string
  view
    view --gutter=g
"##;
    let custom_design = "forma t\n\ntheme\n  ink.primary = #112233\n  space.card: length = 12px\n";
    let path = app(
        "custom-prop-keep",
        &[("app.forma", custom_design), ("app.contract", custom_keep)],
    );
    let errors = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    assert_eq!(
        errors.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        [
            "lower-attr-value",
            "lower-attr-value",
            "lower-attr-value",
            "lower-attr-value",
            "forma-unknown-token",
        ],
        "{errors:#?}"
    );
    assert_eq!(errors[4].span.line, 9, "{errors:#?}");

    // 3. Number rows naming missing dotted tokens (`opacity="opacity.missing"`, etc.).
    let numbers_src = r#"component App
  view
    column
      view opacity="opacity.missing"
      text "a" line-height="line.missing"
      view flex-grow="grow.missing"
      text "b" font-weight="weight.missing"
      button "c" -exact-press-scale="scale.missing"
      button "d" -exact-press-opacity="opacity.missing"
"#;
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![("app.contract", numbers_src)];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("number-rows-{mode}"), &files);
        let errors = contract::compile_path_all(&path, false)
            .err()
            .expect("refused");
        assert_eq!(errors.len(), 6, "{mode}: {errors:#?}");
        assert!(
            errors
                .iter()
                .all(|e| e.id == "forma-unknown-token" && e.span.col > 15),
            "{mode}: {errors:#?}"
        );
    }

    // 4. `filter="url(#palette/ink.filter) drop-shadow(0 1px 2px ink.shadow)"` names
    //    `ink.shadow` (not `ink.filter`), keeps `url(assets/*)` working, and leaves
    //    `url(ink.shadow)` as its kernel refusal.
    let url_src = r#"component App
  view
    column
      view filter="url(#palette/ink.filter) drop-shadow(0 1px 2px ink.shadow)"
      view background-image="url(assets/*), linear-gradient(ink.shadow, red)"
      view background-image="url(ink.shadow)"
      view filter="url(ink.shadow)"
"#;
    let path = app(
        "url-filter-args",
        &[("app.forma", DESIGN), ("app.contract", url_src)],
    );
    let errors = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    assert_eq!(errors.len(), 4, "{errors:#?}");
    assert_eq!(errors[0].id, "forma-unknown-token", "{errors:#?}");
    assert!(errors[0].message.contains("`ink.shadow`"), "{errors:#?}");
    assert!(!errors[0].message.contains("`ink.filter`"), "{errors:#?}");
    assert_eq!(errors[1].id, "forma-unknown-token", "{errors:#?}");
    assert!(errors[1].message.contains("`ink.shadow`"), "{errors:#?}");
    assert_eq!(errors[2].id, "lower-attr-value", "{errors:#?}");
    assert_eq!(errors[3].id, "lower-attr-value", "{errors:#?}");

    // 5. Inline `atom` colour rows point at the value literal both with and without `app.forma`.
    let atom_src = "atom a link=\"x:\" color=\"ink.missing\"\ncomponent App\n  view\n    text \"Hi\" atoms=\"a\"\n";
    for &(mode, with_design) in &[("no-design", false), ("with-design", true)] {
        let mut files = vec![("app.contract", atom_src)];
        if with_design {
            files.push(("app.forma", DESIGN));
        }
        let path = app(&format!("atom-colour-span-{mode}"), &files);
        let err = contract::compile_path(&path).expect_err(mode);
        assert_eq!(err.id, "forma-unknown-token", "{mode}: {err}");
        // `atom a link="x:" color="ink.missing"` -> `"ink.missing"` starts at col 24 (`color` at 18).
        assert_eq!((err.span.line, err.span.col), (1, 24), "{mode}: {err}");
    }

    // 6. Single-value `columns="space.missing"` and multi-value `columns="2 space.missing"`
    //    both report `forma-unknown-token` quoting the authored literal.
    let cols_src = "component App\n  view\n    column\n      view columns=\"space.missing\"\n      view columns=\"2 space.missing\"\n";
    let path = app(
        "columns-missing",
        &[("app.forma", DESIGN), ("app.contract", cols_src)],
    );
    let errors = contract::compile_path_all(&path, false)
        .err()
        .expect("refused");
    assert_eq!(errors.len(), 2, "{errors:#?}");
    assert_eq!(errors[0].id, "forma-unknown-token", "{errors:#?}");
    assert_eq!(
        (errors[0].span.line, errors[0].span.col),
        (4, 20),
        "{errors:#?}"
    );
    assert_eq!(errors[1].id, "forma-unknown-token", "{errors:#?}");
    assert!(
        errors[1].message.contains("columns=\"2 space.missing\""),
        "{errors:#?}"
    );
}
