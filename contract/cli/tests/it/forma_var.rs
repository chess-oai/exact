//! @ref LLP 1153 D6 — `var(--name)` is the token `name`: it compiles to the
//! plan the name compiles to, for a colour, a length, a number, a type, a
//! family, a box and a text shadow, a duration and an easing; a name the
//! design lacks is refused naming the tokens the row could take, fallback or
//! not, in a row or where a component's argument carries it to one (a
//! `fn`'s result and a `derive`'s value name a token as an argument does);
//! one among other words of an argument is its token where a style row reads
//! the argument, and as written where a text does; a `var()` whose name data
//! completes is the name it makes; a fallback is warned once; a token of
//! another kind is refused as its name is.

use crate::scratch::Scratch;

fn app(name: &str, files: &[(&str, &str)]) -> Scratch {
    let dir = Scratch::new(format!("exact2-var-{name}-{}", std::process::id()));
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    dir.at("app.contract")
}

const DESIGN: &str = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  ink = light-dark(#111111, #eeeeee)\n    when density=compact: light-dark(#222222, #dddddd)\n  paper = #ffffff  scheme=fixed\n  space.row = 12px\n    when density=compact: 8px\n  card.min = 9.5rem\n  faded: number = 0.5\n  type.body = -exact-body/1.35 \"InterVariable\"\n  face = \"InterVariable\", system-ui\n  shadow.card: box-shadow = 0 1px 3px ink\n  glow: text-shadow = 0 0 2px #ff0000\n  duration.fast = 150ms\n  easing.standard = cubic-bezier(0.2, 0, 0, 1)\n";

/// One view, its tokens spelled by `t`: as the token's name, or as `var()`.
fn view(t: &dyn Fn(&str) -> String) -> String {
    format!(
        "keyframes appear\n  from opacity=0\n  to opacity=1\n\nstyle Card\n  background-color=\"{paper}\"\n\nfn tint(on: bool): string = on ? \"{ink}\" : \"{paper}\"\n\ncomponent App\n  state on = true\n  derive shade = on ? \"{paper}\" : \"{ink}\"\n  view\n    column class=Card padding=\"{row}\" color=\"{ink}\" box-shadow=\"{shadow}\" transition=\"opacity {fast} {ease}\"\n      text \"a\" font=\"{body}\" opacity=\"{faded}\" border=\"1px solid {ink}\" text-shadow=\"{glow}\"\n      text \"b\" font-family=\"{face}\" animation=\"appear {fast}\"\n      Badge(tint=\"{ink}\")\n      text \"d\" color=tint(on) background-color=shade\n\ncomponent Badge\n  props\n    tint: string\n  view\n    text \"c\" color=tint\n",
        paper = t("paper"),
        row = t("space.row"),
        ink = t("ink"),
        shadow = t("shadow.card"),
        fast = t("duration.fast"),
        ease = t("easing.standard"),
        glow = t("glow"),
        body = t("type.body"),
        faded = t("faded"),
        face = t("face"),
    )
}

#[test]
fn a_var_compiles_to_the_plan_its_name_does() {
    let named = app(
        "named",
        &[
            ("app.forma", DESIGN),
            ("app.contract", &view(&|n| n.to_string())),
        ],
    );
    let var = app(
        "var",
        &[
            ("app.forma", DESIGN),
            ("app.contract", &view(&|n| format!("var(--{n})"))),
        ],
    );
    let named = contract::compile_path(&named).unwrap_or_else(|e| panic!("{e}"));
    let var = contract::compile_path(&var).unwrap_or_else(|e| panic!("{e}"));
    // The varying colour and length are kept as tokens, read by the rows.
    let kept: Vec<&str> = var.theme.iter().map(|t| var.str(t.name)).collect();
    assert!(
        kept.contains(&"ink") && kept.contains(&"space.row"),
        "{kept:?}"
    );
    assert!(named.encode() == var.encode(), "the plans differ");
    // An inline `theme`, the design a source text has, is named the same way.
    let inline = |ink: &str| {
        let src = format!("theme\n  brand = \"#c8102e\"\n\ncomponent App\n  view\n    text \"a\" color=\"{ink}\"\n");
        contract::compile(&src)
            .unwrap_or_else(|e| panic!("{e}"))
            .encode()
    };
    assert!(
        inline("brand") == inline("VAR( --brand )"),
        "the inline plans differ"
    );
}

/// A `var()` among other words of an argument is written where a style row
/// reads the argument, given whole or forwarded through a second component.
#[test]
fn composite_arguments_compile_to_the_plan_their_token_names_do() {
    let plan = |label, token: &dyn Fn(&str) -> String| {
        let view = format!(
            r#"component App
  view
    column --gap="8px"
      Card(edge="1px solid {ink}")
      Outer(edge="1px solid {ink}")
      Styles(pad="0 {row}", margin="calc({row} * 2)", move="opacity {fast} {ease}", shadow="0 1px 3px {ink}", mixed="var(--gap) {min}")

component Card
  props
    edge: string
  view
    text "card" border=edge

component Outer
  props
    edge: string
  view
    Card(edge=edge)

component Styles
  props
    pad: string
    margin: string
    move: string
    shadow: string
    mixed: string
  view
    column padding=pad margin-top=margin transition=move box-shadow=shadow
      text "mixed" padding=mixed
"#,
            ink = token("ink"),
            row = token("space.row"),
            fast = token("duration.fast"),
            ease = token("easing.standard"),
            min = token("card.min"),
        );
        let path = app(label, &[("app.forma", DESIGN), ("app.contract", &view)]);
        contract::compile_path(&path)
            .unwrap_or_else(|e| panic!("{label}: {e}"))
            .encode()
    };
    assert!(
        plan("composite-var", &|n| format!("var(--{n})"))
            == plan("composite-named", &str::to_owned),
        "the plans differ"
    );
}

/// An argument that is a choice or a template lowers as the same value
/// written in the component's own row does.
#[test]
fn a_computed_composite_argument_compiles_to_the_plan_its_row_does() {
    const CHOICE: &str = r#"on ? "0 1px 3px var(--ink)" : "none""#;
    const SIZED: &str = "`${w}px var(--space.row)`";
    const BLUR: &str = "`0 ${w}px 3px var(--ink)`";
    let plan = |label, args: &str, props: &str, rows: [&str; 3]| {
        let [choice, sized, blur] = rows;
        let view = format!("component App\n  state on = true\n  state w = 12\n  view\n    Styles({args})\n\ncomponent Styles\n  props\n{props}  view\n    column\n      text \"choice\" box-shadow={choice}\n      text \"sized\" padding={sized}\n      text \"blur\" box-shadow={blur}\n");
        let path = app(label, &[("app.forma", DESIGN), ("app.contract", &view)]);
        contract::compile_path(&path)
            .unwrap_or_else(|e| panic!("{label}: {e}"))
            .encode()
    };
    let carried = plan(
        "computed-argument",
        &format!("choice={CHOICE}, sized={SIZED}, blur={BLUR}"),
        "    choice: string\n    sized: string\n    blur: string\n",
        ["choice", "sized", "blur"],
    );
    let written = plan(
        "computed-row",
        "on=on, w=w",
        "    on: bool\n    w: number\n",
        [CHOICE, SIZED, BLUR],
    );
    assert!(carried == written, "the plans differ");
}

/// A child's `derive` read twice is bound once, and a comparison may read
/// it: its `var()` stays as written, so the comparison holds.
#[test]
fn a_shared_derive_keeps_its_text_in_a_style_condition() {
    let view = r#"component App
  view
    Badge()

component Badge
  derive word = "x var(--ink)"
  derive tint = (word + word == "x var(--ink)x var(--ink)") ? "paper" : "ink"
  view
    text "badge" color=tint testId="badge"
"#;
    let path = app(
        "derive-var",
        &[("app.forma", DESIGN), ("app.contract", view)],
    );
    let plan = contract::compile_path(&path).unwrap_or_else(|e| panic!("{e}"));
    let runner = super::forma::booted(plan);
    assert_eq!(
        super::forma::row(&runner, "badge", exact_kernel::StyleId::TextColor),
        super::forma::parsed("#ffffff")
    );
}

/// CSS reads no `var()` inside a string, which a template's text, or an
/// argument in an earlier hole, may open around a hole.
#[test]
fn a_quoted_font_family_hole_keeps_its_text() {
    for (i, family) in ["`'${name}', serif`", "`${q}${name}', serif`"]
        .into_iter()
        .enumerate()
    {
        let view = format!("component App\n  view\n    Face(q=\"'\", name=\"UI var(--ink)\")\n\ncomponent Face\n  props\n    q: string\n    name: string\n  view\n    text q font-family={family}\n");
        let path = app(
            &format!("quoted-hole-{i}"),
            &[("app.forma", DESIGN), ("app.contract", &view)],
        );
        let plan = contract::compile_path(&path).unwrap_or_else(|e| panic!("{family}: {e}"));
        let names: Vec<_> = plan.families.iter().map(|f| plan.str(f.name)).collect();
        assert!(names.contains(&"UI var(--ink)"), "{family}: {names:?}");
    }
}

/// An enum's member may spell a `var()` among other words: the type admits
/// the argument as written, and the row reads the token, as it reads a
/// string prop's argument that names it.
#[test]
fn a_composite_enum_argument_compiles_to_the_plan_its_token_name_does() {
    let plan = |label, shadow: &str, ty: &str| {
        let view = format!("component App\n  view\n    Card(sh=\"{shadow}\")\n\ncomponent Card\n  props\n    sh: {ty}\n  view\n    text \"card\" box-shadow=sh\n");
        let path = app(label, &[("app.forma", DESIGN), ("app.contract", &view)]);
        contract::compile_path(&path)
            .unwrap_or_else(|e| panic!("{label}: {e}"))
            .encode()
    };
    let var = "0 1px 3px var(--ink)";
    assert!(
        plan("enum-var", var, &format!("enum<\"{var}\", \"none\">"))
            == plan("enum-name", "0 1px 3px ink", "string"),
        "the plans differ"
    );
}

/// A declaration an argument gives keeps its token's call, which lowering
/// writes as the token's value, as it does for one written in the row.
#[test]
fn a_custom_property_argument_lowers_the_token_to_its_value() {
    let view = r#"component App
  view
    Card(gap="calc(var(--card.min, 4px) * 2)")

component Card
  props
    gap: string
  view
    text "card" --gap=gap
"#;
    let path = app("declared", &[("app.forma", DESIGN), ("app.contract", view)]);
    let (result, warnings) = contract::compile_path_all_warned(&path, false);
    let (plan, _) = result.unwrap_or_else(|e| panic!("{e:#?}"));
    assert!(
        plan.strings
            .iter()
            .any(|s| s == "--gap: calc(9.5rem * 2); "),
        "{:?}",
        plan.strings
    );
    let said: Vec<_> = warnings
        .iter()
        .filter(|w| w.id == "forma-var-fallback")
        .collect();
    assert_eq!(said.len(), 1, "{warnings:#?}");
    assert!(
        said[0].message.starts_with("`var(--card.min, 4px)`: "),
        "{said:#?}"
    );
}

/// An argument a style row and a text both read: the row reads the token,
/// as the same value written in the row does, and the text shows the
/// argument as written, as an argument no style row reads is shown.
#[test]
fn a_row_reads_the_token_and_a_text_shows_the_argument_as_written() {
    let plan = |label, border: &str| {
        let view = format!("component App\n  state w = 12\n  view\n    column\n      Card(edge=\"1px solid var(--ink)\")\n      Shadow(sh=`0 ${{w}}px 3px var(--ink)`)\n      Label(words=\"see var(--ink)\", tip=\"tip var(--ink)\")\n\ncomponent Card\n  props\n    edge: string\n  view\n    text edge border={border}\n\ncomponent Shadow\n  props\n    sh: string\n  view\n    text sh box-shadow=sh\n\ncomponent Label\n  props\n    words: string\n    tip: string\n  view\n    text words title=tip\n");
        let path = app(label, &[("app.forma", DESIGN), ("app.contract", &view)]);
        contract::compile_path(&path).unwrap_or_else(|e| panic!("{label}: {e}"))
    };
    let carried = plan("row-and-text", "edge");
    let written = plan("row-and-text-written", r#""1px solid var(--ink)""#);
    assert!(carried.encode() == written.encode(), "the plans differ");
    // The template's text as the text shows it, and as the row reads it.
    for text in [
        "1px solid var(--ink)",
        "px 3px var(--ink)",
        "px 3px ink",
        "see var(--ink)",
        "tip var(--ink)",
    ] {
        assert!(carried.strings.iter().any(|s| s == text), "{text}");
    }
}

/// An argument that is one `var()` is its token before the types and the
/// expansion read it: where a state carries it to the row, and where the
/// prop's type lists the token's name.
#[test]
fn a_whole_var_names_its_token_in_a_state_and_in_an_enum_prop() {
    let plan = |label, tint| {
        let view = format!(
            r#"enum Tint
  "ink"
  "paper"

component App
  view
    column
      Stateful(tint="{tint}")
      Typed(tint="{tint}")

component Stateful
  props
    tint: string
  state selected = tint
  view
    text "state" color=selected

component Typed
  props
    tint: Tint
  view
    text "enum" color=tint
"#
        );
        let path = app(label, &[("app.forma", DESIGN), ("app.contract", &view)]);
        contract::compile_path(&path)
            .unwrap_or_else(|e| panic!("{label}: {e}"))
            .encode()
    };
    assert!(
        plan("whole-var", "var(--ink)") == plan("whole-named", "ink"),
        "the plans differ"
    );
}

/// A `var()` whose name data completes, the whole of a template, is the name
/// that template makes, which the runtime reads against the design: in a
/// row, a `fn`'s result and a `derive`, as `type-${t}` is.
#[test]
fn a_var_whose_name_data_completes_is_that_name() {
    const TYPES: &str = "forma t\n\ntheme\n  type-fire = #c2410c  scheme=fixed\n  type-water = #2a5fc4  scheme=fixed\n";
    let plan = |label: &str, tint: &str| {
        let view = format!("fn tint(t: string): string = `{tint}`\n\ncomponent App\n  state t = \"fire\"\n  derive shade = `{tint}`\n  view\n    column\n      text \"a\" color=tint(t) background-color=shade\n      text \"b\" border-color=`{tint}`\n");
        let dir = app(label, &[("app.forma", TYPES), ("app.contract", &view)]);
        contract::compile_path(&dir)
            .unwrap_or_else(|e| panic!("{e}"))
            .encode()
    };
    assert!(
        plan("completed-name", "type-${t}") == plan("completed-var", "var(--type-${t})"),
        "the plans differ"
    );
}

#[test]
fn a_name_the_design_lacks_is_refused_naming_the_tokens_of_its_kind() {
    let path = app(
        "unknown",
        &[
            ("app.forma", DESIGN),
            ("app.contract", "component App\n  view\n    column color=\"var(--inc)\" padding=\"var(--space.rows, 4px)\"\n      text \"a\" background-color=\"var(--surface-card)\"\n      text \"b\" border=\"1px solid var(--line)\" color=\"var(--exact-label)\"\n"),
        ],
    );
    let Err(all) = contract::compile_path_all(&path, false) else {
        panic!("compiled");
    };
    let at = |what: &str| {
        all.iter()
            .find(|e| e.message.contains(what))
            .unwrap_or_else(|| panic!("no refusal names {what}: {all:#?}"))
    };
    let colour = at("`--inc`");
    assert_eq!(colour.id, "forma-unknown-token");
    assert!(
        colour
            .message
            .contains("its colour tokens are `ink`, `paper`")
            && !colour.message.contains("space.row")
            && !colour.message.contains("fallback"),
        "{}",
        colour.message
    );
    // A fallback does not save a misspelt name; a length row lists lengths.
    let length = at("`--space.rows`");
    assert_eq!(length.id, "forma-unknown-token");
    assert!(
        length.message.contains("its length tokens are `space.row`")
            && length.message.contains("the fallback is not used"),
        "{}",
        length.message
    );
    // A shorthand lists every kind it takes; a role is named bare.
    assert!(at("`--line`").message.contains("colour or length tokens"));
    assert!(
        at("`--exact-label`")
            .message
            .contains("`-exact-label` is a role"),
        "{all:#?}"
    );
    // Each refusal is said once, and nothing else of its row.
    assert_eq!(all.len(), 5, "{all:#?}");
    // A source text with no design says where tokens come from.
    let e = contract::compile("component App\n  view\n    text \"a\" color=\"var(--ink, #111)\"\n")
        .unwrap_err();
    assert_eq!(e.id, "forma-unknown-token");
    assert!(
        e.message.contains("this app has no design") && e.message.contains("forma import css"),
        "{}",
        e.message
    );
}

#[test]
fn a_name_the_design_lacks_is_refused_where_an_argument_carries_it_to_a_row() {
    for (row, value, name, kinds) in [
        ("color", "var(--missing, #000)", "missing", "colour"),
        ("color", "var(--missing)", "missing", "colour"),
        (
            "border",
            "1px solid var(--line)",
            "line",
            "colour or length",
        ),
    ] {
        let view = format!("component App\n  view\n    Badge(value=\"{value}\")\n\ncomponent Badge\n  props\n    value: string\n  view\n    text \"c\" {row}=value\n");
        let path = app("carried", &[("app.forma", DESIGN), ("app.contract", &view)]);
        let e = contract::compile_path(&path).unwrap_err();
        assert_eq!(e.id, "forma-unknown-token", "{value}: {e}");
        assert!(
            e.message.starts_with(&format!(
                "`{row}=\"{value}\"`: `--{name}` is no token of this app's design; its {kinds} tokens are `ink`, `paper`"
            )),
            "{}",
            e.message
        );
    }
    // An argument no style row reads is text, left as written.
    let view = "component App\n  view\n    column\n      Label(words=\"var(--missing)\")\n\ncomponent Label\n  props\n    words: string\n  view\n    text words\n";
    let path = app("text", &[("app.forma", DESIGN), ("app.contract", view)]);
    contract::compile_path(&path).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_composite_arguments_fallback_is_ignored_and_warned_once() {
    let view = |ink| {
        format!("component App\n  view\n    Card(edge=\"1px solid {ink}\")\n\ncomponent Card\n  props\n    edge: string\n  view\n    column border=edge\n      text \"card\" border=edge\n")
    };
    let path = app(
        "argument-fallback",
        &[
            ("app.forma", DESIGN),
            ("app.contract", &view("var(--ink, #000)")),
        ],
    );
    let named = app(
        "argument-fallback-named",
        &[("app.forma", DESIGN), ("app.contract", &view("ink"))],
    );
    let (result, warnings) = contract::compile_path_all_warned(&path, false);
    let (plan, _) = result.unwrap_or_else(|e| panic!("{e:#?}"));
    let named = contract::compile_path(&named).unwrap_or_else(|e| panic!("{e}"));
    assert!(plan.encode() == named.encode(), "the plans differ");
    let said: Vec<_> = warnings
        .iter()
        .filter(|w| w.id == "forma-var-fallback")
        .collect();
    assert_eq!(said.len(), 1, "{warnings:#?}");
    assert!(
        said[0].message.starts_with("`var(--ink, #000)`: ")
            && !said[0].message.contains("other `var()"),
        "{said:#?}"
    );
    // Two calls of one argument are two, though two rows read them.
    let twice = "component App\n  view\n    Card(pad=\"var(--space.row, 4px) var(--space.row, 4px)\")\n\ncomponent Card\n  props\n    pad: string\n  view\n    column padding=pad\n      text \"card\" padding=pad\n";
    let path = app(
        "argument-fallbacks",
        &[("app.forma", DESIGN), ("app.contract", twice)],
    );
    let (result, warnings) = contract::compile_path_all_warned(&path, false);
    result.unwrap_or_else(|e| panic!("{e:#?}"));
    let said = warnings.iter().find(|w| w.id == "forma-var-fallback");
    assert!(
        said.is_some_and(|w| w.message.contains("; one other `var()` in this app")),
        "{warnings:#?}"
    );
}

#[test]
fn an_imported_arguments_refusal_reads_the_current_design_text() {
    let path = app("carried-edit", &[
        ("app.forma", "forma t\n\ntheme\n  ink = #123456\n"),
        ("badge.contract", "component Badge\n  props\n    tint: string\n  view\n    text \"c\" color=tint\n"),
        ("app.contract", "use Badge from \"./badge.contract\"\ncomponent App\n  view\n    Badge(tint=\"var(--missing)\")\n"),
    ]);
    let check = |name| {
        let e = contract::compile_path(&path).unwrap_err();
        assert_eq!(e.id, "forma-unknown-token");
        assert_eq!(e.message, format!("`color=\"var(--missing)\"`: `--missing` is no token of this app's design; its colour tokens are `{name}`"));
    };
    check("ink");
    contract::with_design_text(
        &path.with_file_name("app.forma"),
        "forma t\n\ntheme\n  paper = #abcdef\n".into(),
        || check("paper"),
    );
    check("ink");
}

#[test]
fn a_malformed_var_names_the_required_spelling() {
    for (width, words) in [
        (r#""var(bad)""#, "as a custom property, `var(--name)`"),
        ("`var(${name})`", "a `var()` names its token whole"),
    ] {
        let source = format!(
            "component App\n  state name = \"--gap\"\n  view\n    text \"x\" width={width}\n"
        );
        let e = contract::compile(&source).unwrap_err();
        assert_eq!(e.id, "lower-attr-value");
        assert!(e.message.contains(words), "{e}");
    }
}

#[test]
fn a_fallback_is_ignored_and_warned_once() {
    let path = app(
        "fallback",
        &[
            ("app.forma", DESIGN),
            ("app.contract", "component App\n  view\n    column color=\"var(--ink, #000)\" padding=\"var(--space.row, 4px)\"\n      text \"a\" border=\"1px solid var(--ink, rgb(0 0 0))\"\n"),
        ],
    );
    let (result, warnings) = contract::compile_path_all_warned(&path, false);
    result.unwrap_or_else(|e| panic!("{e:#?}"));
    let said: Vec<_> = warnings
        .iter()
        .filter(|w| w.id == "forma-var-fallback")
        .collect();
    assert_eq!(said.len(), 1, "{warnings:#?}");
    assert!(
        said[0]
            .message
            .starts_with("`var(--ink, #000)`: `ink` is a token of the design")
            && said[0].message.contains("2 other `var()`s"),
        "{}",
        said[0].message
    );
    // A design that does not parse fails the build; no fallback is said to
    // name one of its tokens.
    let path = app(
        "unparsed",
        &[
            ("app.forma", "forma t\n\ntheme\n  ink #111111\n"),
            (
                "app.contract",
                "component App\n  view\n    text \"a\" color=\"var(--typo, red)\"\n",
            ),
        ],
    );
    let (result, warnings) = contract::compile_path_all_warned(&path, false);
    let Err(all) = result else {
        panic!("compiled");
    };
    assert!(all.iter().any(|e| e.id.starts_with("forma-")), "{all:#?}");
    assert!(
        !warnings.iter().any(|w| w.id == "forma-var-fallback"),
        "{warnings:#?}"
    );
}

#[test]
fn a_token_of_another_kind_is_refused_as_its_name_is() {
    let refused = |name: &str, view: &str| {
        let path = app(name, &[("app.forma", DESIGN), ("app.contract", view)]);
        contract::compile_path(&path).unwrap_err()
    };
    let e = refused(
        "length-in-colour",
        "component App\n  view\n    column color=\"var(--space.row)\"\n      text \"a\"\n",
    );
    assert_eq!(e.id, "forma-kind", "{e:?}");
    assert!(e.message.contains("takes a colour"), "{}", e.message);
    let e = refused(
        "colour-in-length",
        "component App\n  view\n    column padding=\"var(--ink)\"\n      text \"a\"\n",
    );
    assert_eq!(e.id, "forma-kind", "{e:?}");
}

/// A length token in a grid track list is its value, as a browser writes in
/// a `var()` before it parses the tracks; a token that varies by app mode is
/// no track.
#[test]
fn a_length_token_in_grid_tracks_is_its_value() {
    let grid = |tracks: &str| {
        let path = app(
            "grid",
            &[
                ("app.forma", DESIGN),
                ("app.contract", &format!("component App\n  view\n    view display=\"grid\" grid-template-columns=\"{tracks}\"\n      text \"a\"\n")),
            ],
        );
        contract::compile_path(&path)
            .map(|p| p.encode())
            .map_err(|e| e.to_string())
    };
    let written = b"repeat(auto-fill, minmax(min(100%, 9.5rem), 1fr))";
    for tracks in [
        "repeat(auto-fill, minmax(min(100%, var(--card.min)), 1fr))",
        "repeat(auto-fill, minmax(min(100%, card.min), 1fr))",
    ] {
        let plan = grid(tracks).unwrap_or_else(|e| panic!("{tracks}: {e}"));
        assert!(
            plan.windows(written.len()).any(|w| w == written),
            "{tracks}"
        );
    }
    // A comment separates a number from the token after it, as white space does
    let plan = grid("0/**/var(--card.min)").unwrap_or_else(|e| panic!("{e}"));
    assert!(plan.windows(b"9.5rem".len()).any(|w| w == b"9.5rem"));
    let varies = grid("repeat(2, var(--space.row))").unwrap_err();
    assert!(
        varies.contains("with one value in every app mode"),
        "{varies}"
    );
}

/// A length token inside `calc()`, `min()`, `max()` or `clamp()` is read
/// where the row is drawn, as a `var()` there is: a `rem` token, and one
/// that varies by app mode, compile.
#[test]
fn a_length_token_in_a_math_function_compiles() {
    for (i, margin) in [
        "calc(var(--space.row) * -1)",
        "calc(space.row * -1)",
        "max(var(--card.min), 50%)",
        "clamp(4px, calc(100% - 2 * var(--card.min)), 40rem)",
    ]
    .into_iter()
    .enumerate()
    {
        let path = app(
            &format!("math-{i}"),
            &[
                ("app.forma", DESIGN),
                ("app.contract", &format!("component App\n  view\n    column margin-top=\"{margin}\"\n      text \"a\"\n")),
            ],
        );
        if let Err(e) = contract::compile_path(&path) {
            panic!("{margin}: {e}");
        }
    }
}

/// An argument's `var()` naming no token is refused even inside a constant-false
/// branch that pruning drops before `Lowerer::attr` reaches the row.
#[test]
fn an_unknown_carried_var_under_a_dead_branch_is_refused() {
    let path = app(
        "dead-carried-var",
        &[
            ("app.forma", DESIGN),
            (
                "app.contract",
                "component App\n  view\n    column\n      if false\n        Card(edge=\"1px solid var(--missing)\")\n      text \"ok\"\n\ncomponent Card\n  props\n    edge: string\n  view\n    box border=edge\n      text \"a\"\n",
            ),
        ],
    );
    let e = contract::compile_path(&path).unwrap_err();
    assert_eq!(e.id, "forma-unknown-token", "{e:?}");
    assert!(e.message.contains("missing"), "{}", e.message);
}

/// A `var()` among other words flowing into a style row at runtime through a
/// `state`, a top-level `fn`, a root `derive`, or a `let`-bound child `derive`
/// compiles identically to writing the token's name directly.
#[test]
fn runtime_composite_var_in_state_fn_derive_and_let_compiles_to_token_name() {
    let plan = |label: &str, token: &dyn Fn(&str) -> String| {
        let view = format!(
            r#"fn makeShadow(on: bool): string = on ? "0 1px 3px {ink}" : "none"

component App
  state on = true
  state rootShadow = "0 1px 3px {ink}"
  derive directShadow = "0 1px 3px {ink}"
  derive transitiveShadow = on ? directShadow : "none"
  action swap
    rootShadow = "0 2px 6px {paper}"
  view
    column
      Card(sh="0 1px 3px {ink}")
      SharedDerive(on=on)
      button press=swap box-shadow=rootShadow
        text "root state"
      text "fn" box-shadow=makeShadow(on)
      text "derive" box-shadow=directShadow
      text "transitive" box-shadow=transitiveShadow

component Card
  props
    sh: string
  state s = sh
  view
    text "card" box-shadow=s

component SharedDerive
  props
    on: bool
  derive sh = "0 1px 3px {ink}"
  derive both = on ? sh : `${{sh}}, 0 0 0 1px {paper}`
  view
    text "let" box-shadow=both
"#,
            ink = token("ink"),
            paper = token("paper"),
        );
        let path = app(label, &[("app.forma", DESIGN), ("app.contract", &view)]);
        contract::compile_path(&path).unwrap_or_else(|e| panic!("{label}: {e}"))
    };
    let var = plan("runtime-var", &|n| format!("var(--{n})"));
    let named = plan("runtime-named", &str::to_owned);
    assert_eq!(var.strings, named.strings, "plan strings differ");
    assert_eq!(var.theme, named.theme, "plan theme differs");
    assert_eq!(
        var.encode(),
        named.encode(),
        "runtime composite var() plans differ from bare token plans"
    );
}

/// A root `derive` or `fn` read by both text and a style row keeps its authored
/// `var(--ink)` in text while rewriting the token for the style row; a `let`
/// binding read in both a comparison and the style value likewise preserves
/// the comparison and rewrites the style value.
#[test]
fn dual_use_derive_fn_and_let_keep_text_and_rewrite_style_row() {
    let view = r#"fn shadow(): string = "0 1px 3px var(--ink)"

component App
  derive d = "0 1px 3px var(--ink)"
  view
    column
      text d box-shadow=d testId="derive-both"
      text shadow() box-shadow=shadow() testId="fn-both"
      Compare()

component Compare
  derive sh = "0 1px 3px var(--ink)"
  derive out = (sh == "0 1px 3px var(--ink)") ? sh : "none"
  view
    text "cmp" box-shadow=out testId="let-both"
"#;
    let path = app(
        "runtime-dual-use",
        &[("app.forma", DESIGN), ("app.contract", view)],
    );
    let plan = contract::compile_path(&path).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        plan.strings.iter().any(|s| s == "0 1px 3px var(--ink)"),
        "text/comparison must keep authored spelling: {:?}",
        plan.strings
    );
    assert!(
        plan.strings.iter().any(|s| s == "0 1px 3px ink"),
        "style row must receive rewritten token name: {:?}",
        plan.strings
    );
    let runner = super::forma::booted(plan);
    for (id, expected_text) in [
        ("derive-both", "0 1px 3px var(--ink)"),
        ("fn-both", "0 1px 3px var(--ink)"),
        ("let-both", "cmp"),
    ] {
        let key = runner.kernel().find_by_test_id(id)[0];
        let node = runner.kernel().node_by_key(key).expect(id);
        assert_eq!(
            node.props.get(exact_kernel::PropId::Text),
            Some(&exact_kernel::PropValue::Str(expected_text.into())),
            "{id} text changed unexpectedly"
        );
        let exact_kernel::RowValue::BoxShadow(shadows) =
            node.computed(exact_kernel::StyleId::BoxShadow)
        else {
            panic!("{id}: expected resolved BoxShadow");
        };
        assert_eq!(shadows.0.len(), 1, "{id}: {shadows:?}");
        assert!(
            matches!(
                shadows.0[0].color,
                Some(exact_kernel::ColorValue::LightDark(light, _))
                    if exact_kernel::ColorValue::Fixed(light) == super::forma::parsed("#111111")
            ),
            "{id}: expected ink LightDark shadow color, got {:?}",
            shadows.0[0]
        );
    }
}

/// An unknown `var()` or fallback flowing through a `state`, `fn`, root
/// `derive`, or `let` into a style row is refused or warned as written.
#[test]
fn runtime_composite_var_refuses_unknown_and_warns_fallback() {
    for (label, view) in [
        (
            "state-missing",
            "component App\n  view\n    Card(sh=\"0 1px 3px var(--missing)\")\ncomponent Card\n  props\n    sh: string\n  state s = sh\n  view\n    text \"a\" box-shadow=s\n",
        ),
        (
            "fn-missing",
            "fn sh(): string = \"0 1px 3px var(--missing)\"\ncomponent App\n  view\n    text \"a\" box-shadow=sh()\n",
        ),
        (
            "derive-missing",
            "component App\n  derive sh = \"0 1px 3px var(--missing)\"\n  view\n    text \"a\" box-shadow=sh\n",
        ),
        (
            "let-missing",
            "component App\n  state on = true\n  view\n    Card(on=on)\ncomponent Card\n  props\n    on: bool\n  derive sh = \"0 1px 3px var(--missing)\"\n  view\n    text \"a\" box-shadow=(on ? sh : sh)\n",
        ),
    ] {
        let path = app(label, &[("app.forma", DESIGN), ("app.contract", view)]);
        let e = contract::compile_path(&path).unwrap_err();
        assert_eq!(e.id, "forma-unknown-token", "{label}: {e}");
        assert!(e.message.contains("missing"), "{label}: {}", e.message);
    }

    let fallback_view = "fn sh(): string = \"0 1px 3px var(--ink, #000)\"\ncomponent App\n  view\n    text \"a\" box-shadow=sh()\n";
    let path = app(
        "fn-fallback",
        &[("app.forma", DESIGN), ("app.contract", fallback_view)],
    );
    let (result, warnings) = contract::compile_path_all_warned(&path, false);
    result.unwrap_or_else(|e| panic!("{e:#?}"));
    assert!(
        warnings.iter().any(|w| w.id == "forma-var-fallback"),
        "{warnings:#?}"
    );
}
