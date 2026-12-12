//! CSS rows beside the named styles (styles.rs): `order`, the CSS-wide
//! keywords and `currentcolor`, proven on the kernel's rows after boot.
//! Split from styles.rs.

use crate::source::{boxed, NoData, Source};
use exact_kernel::{Color, Kernel};
use exact_runner::Runner;

#[test]
fn scroll_padding_and_svg_radii_refuse_negative_literals() {
    let mut admitted = Vec::new();
    for (parent, tag, row) in [
        ("column", "column", "scroll-padding-top"),
        ("column", "column", "scroll-padding-right"),
        ("column", "column", "scroll-padding-bottom"),
        ("column", "column", "scroll-padding-left"),
        ("column", "column", "scroll-padding"),
        ("svg", "circle", "r"),
        ("svg", "rect", "rx"),
        ("svg", "rect", "ry"),
    ] {
        for value in [
            "\"-10px\"",
            "\"-5%\"",
            "-10",
            "\"-1rem\"",
            "\"-1em\"",
            "\"-1vh\"",
            "\"-1cm\"",
        ] {
            let source =
                format!("component App\n  view\n    {parent}\n      {tag} {row}={value}\n");
            match contract::compile(&source) {
                Ok(_) => admitted.push(format!("{tag} {row}={value}")),
                Err(error) => {
                    let error = error.to_string();
                    assert!(error.contains("lower-attr-value"), "{source}: {error}");
                    assert!(error.contains("nonnegative"), "{source}: {error}");
                }
            }
        }
        for value in ["0", "10", "\"5%\"", "\"1rem\"", "\"calc(-10px)\""] {
            let source =
                format!("component App\n  view\n    {parent}\n      {tag} {row}={value}\n");
            contract::compile(&source).unwrap_or_else(|error| panic!("{source}: {error}"));
        }
    }
    assert!(
        admitted.is_empty(),
        "negative literals compiled: {admitted:#?}"
    );
}

fn check_cleared_flex(attrs: &str, conditional: bool) {
    use exact_kernel::{Dimension, Offer};
    let src = format!(
        r#"style Grow
  flex="2 3 40px"
style Plain
  color="red"
component App
  state on = false
  action flip
    on = not on
  view
    row width=300
      box testId="item" {attrs}
        text "aaa bbb ccc ddd"
"#
    );
    let plan = contract::bake(contract::compile(&src).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    for on in [false, true, false] {
        let root = r.kernel().roots()[0];
        r.kernel_mut()
            .compute_layout(root, Offer::definite(300.0, 200.0))
            .unwrap();
        let k = r.kernel();
        let item = k.node_by_key(k.find_by_test_id("item")[0]).unwrap();
        let s = &item.style;
        let (longhands, width) = if conditional && on {
            ((2.0, 3.0, Dimension::Points(40.0)), 300.0)
        } else {
            ((0.0, 1.0, Dimension::Auto), 144.0)
        };
        assert_eq!(
            (s.flex_grow, s.flex_shrink, s.flex_basis.clone()),
            longhands,
            "{attrs}, on={on}, width={}",
            item.frame.width
        );
        assert!(
            (item.frame.width - width).abs() < 0.01,
            "{attrs}, on={on}: expected {width}, got {}",
            item.frame.width
        );
        r.act("flip", vec![]).unwrap();
    }
}

#[test]
fn absent_flex_restores_initial_longhands_and_intrinsic_width() {
    for (attrs, conditional) in [
        ("class=Plain", false),
        ("class=(on ? Grow : Plain)", true),
        ("flex=(on ? \"2 3 40px\" : none)", true),
    ] {
        check_cleared_flex(attrs, conditional);
    }
}

#[test]
fn unset_flex_restores_initial_longhands_and_intrinsic_width() {
    for (attrs, conditional) in [
        ("flex=\"initial\"", false),
        ("flex=\"unset\"", false),
        ("flex=\" UnSeT \"", false),
        ("flex=(on ? \"2 3 40px\" : \"unset\")", true),
    ] {
        check_cleared_flex(attrs, conditional);
    }
}

#[test]
fn explicit_clear_intent_differs_from_a_missing_class_row() {
    use exact_kernel::StyleId::TextColor;
    for parent in ["", "color=\"#123456\""] {
        for keyword in ["inherit", "unset", "currentcolor"] {
            let src = format!(
                r##"style Colored
  color="#123456"
style Plain
  opacity=1
component App
  state on = false
  state parentInk = "#123456"
  action flip
    on = not on
  action retint
    parentInk = "#654321"
  view
    column {parent}
      view color=parentInk
        text "changing parent" color="{keyword}" testId="retint"
      text "plain" testId="plain"
      text "static" color="{keyword}" testId="static"
      text "dynamic" color=(on ? "#123456" : "{keyword}") testId="dynamic"
      text "class" class=(on ? Colored : Plain) testId="class"
      text "same" color="#123456" testId="same"
"##
            );
            let plan = contract::bake(contract::compile(&src).unwrap(), boxed(NoData)).unwrap();
            let mut r = Runner::boot(
                plan,
                boxed(NoData),
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            let style = |r: &Runner<Source>, id: &str| {
                let k = r.kernel();
                let n = k.node_by_key(k.find_by_test_id(id)[0]).unwrap();
                (
                    n.style.mask.has(TextColor),
                    n.style.written.has(TextColor),
                    n.text_color(),
                )
            };
            for on in [false, true, false] {
                let inherited = style(&r, "plain").2;
                assert_eq!(
                    style(&r, "static"),
                    (false, true, inherited),
                    "static {keyword}, {parent}"
                );
                let dynamic = style(&r, "dynamic");
                assert_eq!(
                    (dynamic.0, dynamic.1),
                    (on, true),
                    "dynamic {keyword}, {parent}"
                );
                let class = style(&r, "class");
                assert_eq!((class.0, class.1), (on, on), "class {keyword}, {parent}");
                if !on {
                    assert_eq!(dynamic.2, inherited);
                    assert_eq!(class.2, inherited);
                }
                let same = style(&r, "same");
                assert_eq!((same.0, same.1), (true, true));
                r.act("flip", vec![]).unwrap();
            }
            r.act("retint", vec![]).unwrap();
            let inherited = style(&r, "retint");
            assert_eq!((inherited.0, inherited.1), (false, true));
            assert_eq!(inherited.2, Color::parse_hex("#654321").unwrap().into());
            assert!(r.journal().all(|line| !line.contains("invalid")));
        }
    }
}

/// CSS `order` is a box's style row, bound or literal: a flex item moves in
/// its row, as on the web (feed F19: it compiled as an SVG filter
/// primitive's attribute and moved nothing).
#[test]
fn order_moves_a_flex_item_and_a_bound_order_moves_it_again() {
    let src = "component A\n  state rail = true\n  action flip\n    rail = not rail\n  view\n    row testId=\"row\" width=300\n      view testId=\"main\" width=200 height=10\n      view testId=\"rail\" width=100 height=10 order=(rail ? -1 : 0)\n      view testId=\"last\" width=0 height=10 order=1\n";
    let plan = contract::bake(contract::compile(src).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let x = |r: &mut Runner<Source>, id: &str| {
        let root = r.roots()[0];
        r.kernel_mut()
            .compute_layout(root, exact_kernel::Offer::definite(400.0, 400.0))
            .unwrap();
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id(id)[0]).unwrap().frame.x
    };
    assert_eq!((x(&mut r, "rail"), x(&mut r, "main")), (0.0, 100.0));
    r.act("flip", vec![]).unwrap();
    assert_eq!((x(&mut r, "main"), x(&mut r, "rail")), (0.0, 200.0));
    assert_eq!(x(&mut r, "last"), 300.0);
}

/// CSS-wide keywords and `currentcolor` (feed F1): `inherit` on an
/// inherited row and `unset` leave the row unset, so the parent's colour
/// shows, bound or literal, over a class's row; `currentcolor` on a
/// background or a tint is the keyword, which each host paints in `color`.
#[test]
fn inherit_unset_and_currentcolor_are_csss() {
    let src = "style Loud\n  color=\"#ff0000\"\ncomponent A\n  state on = false\n  action flip\n    on = not on\n  view\n    column color=\"#0000ff\"\n      text \"a\" testId=\"inherit\" class=Loud color=\"inherit\"\n      text \"b\" testId=\"bound\" color=(on ? \"unset\" : \"#00ff00\")\n      view testId=\"swatch\" background-color=\"currentcolor\"\n      image \"symbol:add\" testId=\"icon\" -exact-tint-color=\"currentColor\" alt=\"Add\"\n      input testId=\"field\" value=\"\" enterkeyhint=\"send\"\n";
    let plan = contract::bake(contract::compile(src).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let node = |r: &Runner<Source>, id: &str| {
        let k = r.kernel();
        let key = k.find_by_test_id(id)[0];
        let n = k.node_by_key(key).unwrap();
        (n.style.clone(), n.text_color())
    };
    let blue: exact_kernel::ColorValue = Color::parse_hex("#0000ff").unwrap().into();
    let (inherit, color) = node(&r, "inherit");
    assert!(!inherit.mask.has(exact_kernel::StyleId::TextColor));
    assert_eq!(color, blue, "the class's red is not the node's");
    assert_eq!(
        node(&r, "bound").1,
        Color::parse_hex("#00ff00").unwrap().into()
    );
    r.act("flip", vec![]).unwrap();
    assert_eq!(node(&r, "bound").1, blue);
    assert!(
        r.journal().all(|l| !l.contains("invalid")),
        "{:?}",
        r.journal().collect::<Vec<_>>()
    );
    let (swatch, _) = node(&r, "swatch");
    assert!(swatch.mask.has(exact_kernel::StyleId::BackgroundColor));
    assert_eq!(swatch.background_color, None);
    let (icon, _) = node(&r, "icon");
    assert_eq!(icon.tint_color, None);
    let k = r.kernel();
    let icon = k.node_by_key(k.find_by_test_id("icon")[0]).unwrap();
    assert_eq!(
        icon.props.str(exact_kernel::PropId::AccessibilityLabel),
        Some("Add")
    );
    let field = k.node_by_key(k.find_by_test_id("field")[0]).unwrap();
    assert_eq!(
        field.props.str(exact_kernel::PropId::EnterKeyHint),
        Some("send")
    );
}

/// LLP 1115.000 D2: "written" is a fact each row carries, from where the
/// compiler emits it to the node the kernel keeps. An attribute and a
/// class's row are the author's; a tag's fixed row, a heading's style, a
/// link run's colour, `hr`'s rows and a sheet's are not, and where two set
/// one property the node has the winner's.
#[test]
fn a_node_knows_which_of_its_rows_its_author_wrote() {
    use exact_kernel::StyleId::{
        Appearance, BackgroundColor, BorderWidthTop, Display, FontSize, FontWeight, MarginBottom,
        MarginTop, MinHeight, PaddingTop, TextColor, TintColor, Width,
    };
    let src = r##"style Loud
  color="#ff0000"
  padding=4
style Quiet
  color="#888888"
component A
  state on = false
  action flip
    on = not on
  view
    column testId="page" color="#111111"
      text "own" testId="own" color="-exact-system-red"
      text "same" testId="same" color="#111111"
      text "inherits" testId="inherits"
      text "class" testId="class" class=Loud
      text "both" testId="both" class=Loud color="#00ff00"
      text "choice" testId="choice" class=(on ? Loud : Quiet)
      text "Heading" testId="heading" role="heading" aria-level=1
      text "Sized" testId="sized" role="heading" font-size=20
      text testId="para"
        text "See "
        text "the docs" testId="link" href="https://example.com"
        text "in red" testId="link-red" href="https://example.com" color="#ff0000"
      hr testId="rule"
      hr testId="rule-red" color="#ff0000"
      textarea testId="editor" value="hi" markup="markdown"
      textarea testId="editor-none" value="hi" markup="markdown" appearance="none"
      row testId="row"
      view testId="bound" width=(on ? 10 : 20)
      list appearance="auto" testId="list"
        section testId="section" margin-bottom=30
          header testId="header"
            text "Head"
          button press=flip testId="said" color="-exact-label"
            text "Says the sheet's own colour"
          button press=flip testId="unsaid"
            text "Says nothing"
          button press=flip disabled=true testId="off"
            image "symbol:sf/star" testId="icon"
            text "Off"
            image "symbol:checkmark" testId="check"
          row
            image "symbol:sf/star" -exact-tint-color="AccentColor" testId="tinted"
            text "Tinted"
"##;
    let plan = contract::bake(contract::compile(src).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    // (set, written) for a row of the node `id`.
    let row = |r: &Runner<Source>, id: &str, row: exact_kernel::StyleId| {
        let k = r.kernel();
        let style = k.node_by_key(k.find_by_test_id(id)[0]).unwrap().style;
        (style.mask.has(row), style.written.has(row))
    };
    let (written, implied, unset) = ((true, true), (true, false), (false, false));
    for (id, style, expected, why) in [
        ("page", TextColor, written, "an attribute"),
        ("own", TextColor, written, "a platform colour is a colour"),
        ("same", TextColor, written, "equal to its parent's"),
        ("inherits", TextColor, unset, "inherited: no row, no bit"),
        ("class", TextColor, written, "a class's row"),
        ("class", PaddingTop, written, "a class's shorthand"),
        ("both", TextColor, written, "its own over its class's"),
        ("choice", TextColor, written, "a row both chosen styles set"),
        ("choice", PaddingTop, unset, "the chosen style sets none"),
        ("heading", FontSize, implied, "a heading's size"),
        ("heading", FontWeight, implied, "and its weight"),
        ("sized", FontSize, written, "the author's size wins"),
        ("sized", FontWeight, implied, "beside the heading's weight"),
        ("link", TextColor, implied, "a link run's colour"),
        ("link-red", TextColor, written, "its author's colour"),
        ("rule", TextColor, implied, "`hr`'s separator colour"),
        ("rule", BorderWidthTop, implied, "and its hairline edge"),
        ("rule", MarginTop, unset, "no margin of its own"),
        ("rule-red", TextColor, written, "the author's on an `hr`"),
        (
            "rule-red",
            BorderWidthTop,
            implied,
            "keeps the tag's other rows",
        ),
        ("row", Display, implied, "a tag's fixed row"),
        ("editor", Appearance, implied, "a field never native"),
        ("editor-none", Appearance, written, "the same, written"),
        ("bound", Width, written, "a computed attribute"),
        ("list", BackgroundColor, implied, "the grouped sheet's"),
        ("section", MarginBottom, written, "over the sheet's"),
        ("section", MarginTop, implied, "the sheet's"),
        ("header", TextColor, implied, "the sheet's label colour"),
        ("said", TextColor, written, "the sheet's value, written"),
        ("said", MinHeight, implied, "beside the sheet's metrics"),
        ("unsaid", TextColor, implied, "the sheet's"),
        ("off", TextColor, implied, "the sheet's disabled grey"),
        ("icon", TintColor, implied, "the sheet's accent on a symbol"),
        ("check", TextColor, implied, "its ink on a checkmark"),
        ("tinted", TintColor, written, "the same accent, written"),
    ] {
        assert_eq!(row(&r, id, style), expected, "{id} {style:?}: {why}");
    }
    // The other choice sets the row: its bit comes with it.
    r.act("flip", vec![]).unwrap();
    assert_eq!(row(&r, "choice", PaddingTop), written);
    assert_eq!(row(&r, "bound", Width), written);
}

/// CSS `user-select` (LLP 1115.000 D11.6): `text` and `all` are honoured
/// where a host has text selection (the web, macOS, iOS) and are on the
/// node that says them, not inherited on the wire, since each host resolves
/// `auto` from what is above. `contain`, which no native presenter has, is
/// refused by name.
#[test]
fn user_select_text_and_all_compile_and_contain_is_refused_by_name() {
    let source = "component App\n  view\n    column\n      column user-select=\"text\" testId=\"prose\"\n        text \"x\" testId=\"said\"\n      text \"y\" testId=\"unsaid\"\n      text testId=\"para\"\n        text \"Folder: \"\n        text \"/tmp\" user-select=\"all\" testId=\"whole\"\n";
    let plan = contract::bake(contract::compile(source).unwrap(), boxed(NoData)).unwrap();
    let runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let select = |id: &str| {
        let key = runner.kernel().find_by_test_id(id)[0];
        runner.kernel().node_by_key(key).unwrap().style.user_select
    };
    assert_eq!(select("prose"), exact_kernel::UserSelect::Text);
    assert_eq!(select("said"), exact_kernel::UserSelect::Auto);
    assert_eq!(select("unsaid"), exact_kernel::UserSelect::Auto);
    assert_eq!(select("whole"), exact_kernel::UserSelect::All);
    assert_eq!(select("para"), exact_kernel::UserSelect::Auto);
    let source = "component App\n  view\n    text \"x\" user-select=\"contain\"\n";
    let error = contract::compile(source).unwrap_err().to_string();
    assert!(error.contains("`user-select=\"contain\"`"), "{error}");
    assert!(
        error.contains("Write one of auto, none, text, all"),
        "{error}"
    );
    assert!(!error.contains("unknown attribute"), "{error}");
}

#[test]
fn normalized_css_literals_keep_keyword_and_codec_validation() {
    for (value, id) in [
        ("contain", "lower-css-user-select"),
        ("invalid", "lower-attr-value"),
    ] {
        let source = format!(
            "component App\n  view\n    Child(mode=\"{value}\")\ncomponent Child\n  props\n    mode: enum<\"{value}\", \"none\">\n  view\n    text \"hi\" user-select=mode\n"
        );
        let error = contract::compile(&source).expect_err(&source);
        assert_eq!(error.id, id, "{error}");
        assert!(error.message.contains(value), "{error}");
    }
}

#[test]
fn shared_css_literals_keep_keyword_and_codec_validation() {
    for (name, value, id) in [
        ("user-select", "contain", "lower-css-user-select"),
        ("resize", "invalid", "lower-attr-value"),
    ] {
        for choice in [
            "(on ? mode : mode)",
            "match picked { case some(p) => mode, case none => mode }",
        ] {
            let source = format!(
                "component App\n  view\n    Child()\ncomponent Child\n  state on = false\n  state picked = some(0)\n  derive mode = \"{value}\"\n  derive choice = {choice}\n  view\n    text \"hi\" {name}=(on ? choice : choice)\n"
            );
            let error = contract::compile(&source).expect_err(&source);
            assert_eq!(error.id, id, "{error}");
            assert!(error.message.contains(value), "{error}");
        }
    }
}

/// @ref LLP 1053.000 D4 — every platform material by name, and `none`; others refused.
#[test]
fn a_material_is_a_name_in_the_table_or_none() {
    for name in [
        "ultra-thin",
        "chrome-dark",
        "prominent",
        "sidebar",
        "hud-window",
        "glass-clear",
    ] {
        contract::compile(&format!(
            "component App\n  view\n    box backgroundMaterial=\"{name}\"\n"
        ))
        .unwrap();
    }
    let error =
        contract::compile("component App\n  view\n    box backgroundMaterial=\"frosted\"\n")
            .unwrap_err();
    assert!(
        error
            .message
            .contains("`backgroundMaterial=\"frosted\"` is not a material; materials: ultra-thin,"),
        "{error}"
    );
    // `none` is no material, said or chosen (euxy's capsule); each string a
    // computed value can take is checked, the arm's span named.
    for value in [
        "\"none\"",
        "(on ? \"none\" : \"glass\")",
        "(on ? \"thin\" : (on ? \"none\" : \"glass-clear\"))",
    ] {
        contract::compile(&format!(
            "component App\n  state on = false\n  view\n    box backgroundMaterial={value}\n"
        ))
        .unwrap();
    }
    let error = contract::compile(
        "component App\n  state on = false\n  view\n    box backgroundMaterial=(on ? \"glass\" : \"off\")\n",
    )
    .unwrap_err();
    assert!(
        error
            .message
            .contains("`backgroundMaterial=\"off\"` is not a material")
            && error.message.ends_with("or `none` for no material")
            && error.span.col == 44,
        "{error:?}"
    );
}

#[test]
fn calculated_grid_tracks_lower_in_attributes_and_styles() {
    let value = "repeat(auto-fill, minmax(min(100%, 200px), 1fr))";
    let src = format!(
        "component App\n  view\n    view display=\"grid\" grid-template-columns=\"{value}\"\n"
    );
    contract::compile(&src).unwrap();
    let src = format!("style Cards\n  grid-template-columns=\"{value}\"\ncomponent App\n  view\n    view class=Cards\n");
    contract::compile(&src).unwrap();
    let errors =
        contract::compile("component App\n  view\n    view grid-template-columns=\"10em 1fr\"\n")
            .unwrap_err();
    let message = format!("{errors:?}");
    assert!(
        message.contains("calc()") && message.contains("min()"),
        "{message}"
    );
}

/// `class=(on ? A : B)` is `class=A` while `on` and `class=B` otherwise:
/// the side that does not write a row leaves it as the node has it
/// without the class (the tag's fixed `flex-direction`, `display`, an
/// `hr`'s border), and a
/// row the chosen style writes under another name (a shorthand beside a
/// longhand) keeps its value. Compared on the rows set, who wrote them,
/// and the layout.
#[test]
fn a_class_choice_is_the_class_it_chooses() {
    use exact_kernel::Offer;
    for (tag, a, b) in [
        ("column", "flex-direction=\"row\"", "gap=0"),
        ("row", "display=\"none\"", "opacity=1"),
        ("view", "padding=10", "padding-top=4"),
        ("view", "margin=10", "margin-top=4"),
        (
            "view",
            "position=\"relative\"\n  inset=10",
            "position=\"relative\"\n  top=4",
        ),
        ("column", "gap=10", "row-gap=4"),
        ("view", "border=\"2px solid red\"", "border-color=\"blue\""),
        ("view", "border-radius=10", "border-top-left-radius=4"),
        ("view", "overflow=\"hidden\"", "overflow-y=\"scroll\""),
        ("view", "flex=\"2 3 40px\"", "flex-grow=5"),
        // An `hr` fixes its top border and colour, a metric among them.
        ("hr", "border-width=2\n  color=\"red\"", "opacity=1"),
    ] {
        let node = |id: &str, class: &str| {
            match tag {
            "hr" => format!("      hr testId=\"{id}\" class={class}\n"),
            _ => format!("      {tag} testId=\"{id}\" class={class}\n        view width=50 height=20\n        view width=50 height=20\n"),
        }
        };
        let src = format!(
            "style A\n  {a}\nstyle B\n  {b}\ncomponent App\n  state on = true\n  action flip\n    on = not on\n  view\n    row width=400 height=800 testId=\"root\"\n{}{}{}{}",
            node("a", "A"),
            node("b", "B"),
            node("ab", "(on ? A : B)"),
            node("ba", "(on ? B : A)"),
        );
        let plan = contract::bake(contract::compile(&src).unwrap(), boxed(NoData)).unwrap();
        let mut r = Runner::boot(
            plan,
            boxed(NoData),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        for on in [true, false] {
            let k = r.kernel_mut();
            let root = k.node_by_key(k.find_by_test_id("root")[0]).unwrap().id;
            k.compute_layout(root, Offer::definite(400.0, 800.0))
                .unwrap();
            let k = r.kernel();
            let seen = |id: &str| {
                let n = k.node_by_key(k.find_by_test_id(id)[0]).unwrap();
                let style = n.style.clone();
                let at = |c: exact_kernel::NodeRef| (c.frame.x - n.frame.x, c.frame.y - n.frame.y);
                let children: Vec<_> = n.child_nodes().map(at).collect();
                (style, (n.frame.width, n.frame.height), children)
            };
            let (yes, no) = if on { ("a", "b") } else { ("b", "a") };
            assert_eq!(
                seen("ab"),
                seen(yes),
                "{tag} A: {a}; B: {b}; on={on}: (on ? A : B)"
            );
            assert_eq!(
                seen("ba"),
                seen(no),
                "{tag} A: {a}; B: {b}; on={on}: (on ? B : A)"
            );
            r.act("flip", vec![]).unwrap();
        }
    }
}

#[test]
fn image_rendering_is_inherited_and_changes_with_dynamic_styles() {
    use exact_kernel::{ImageRendering, StyleId};
    for mode in ["auto", "crisp-edges", "pixelated"] {
        contract::compile(&format!(
            "component App\n  view\n    image \"sprite.png\" width=96 height=96 image-rendering=\"{mode}\"\n"
        )).unwrap();
    }
    let plan = contract::compile(
        r#"style Smooth
  image-rendering="auto"
style Follow
  opacity=1
component App
  state mode = "pixelated"
  state own = true
  action crisp
    mode = "crisp-edges"
  action smooth
    mode = "auto"
  action release
    own = false
  view
    column image-rendering=mode
      image "sprite.png" testId="inherited"
      image "sprite.png" image-rendering="auto" testId="own"
      image "sprite.png" class=(own ? Smooth : Follow) testId="class"
      button aria-label="Sprite" testId="face"
        image "sprite.png"
"#,
    )
    .unwrap();
    let plan = contract::bake(plan, boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mode = |r: &Runner<Source>, id| {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .computed_row(StyleId::ImageRendering, |s| s.image_rendering)
    };
    let fits = |r: &Runner<Source>| {
        let k = r.kernel();
        let id = k.node_by_key(k.find_by_test_id("face")[0]).unwrap().id;
        k.press_face(id).unwrap().fits
    };
    assert!(
        !fits(&r),
        "the authored image keeps its sampler instead of becoming a native face"
    );
    assert_eq!(mode(&r, "inherited"), ImageRendering::Pixelated);
    assert_eq!(mode(&r, "own"), ImageRendering::Auto);
    assert_eq!(mode(&r, "class"), ImageRendering::Auto);
    r.act("crisp", vec![]).unwrap();
    assert_eq!(mode(&r, "inherited"), ImageRendering::CrispEdges);
    assert_eq!(mode(&r, "class"), ImageRendering::Auto);
    r.act("release", vec![]).unwrap();
    assert_eq!(mode(&r, "class"), ImageRendering::CrispEdges);
    r.act("smooth", vec![]).unwrap();
    assert_eq!(mode(&r, "inherited"), ImageRendering::Auto);
    assert!(fits(&r));
    for value in ["smooth", "nearest", "low-quality"] {
        let error = contract::compile(&format!(
            "component App\n  view\n    image \"sprite.png\" image-rendering=\"{value}\"\n"
        ))
        .unwrap_err();
        assert_eq!(error.id, "lower-attr-value");
    }
}

#[test]
fn conditional_classes_preserve_per_arm_written_provenance() {
    use exact_kernel::style::roles::role;
    use exact_kernel::{ColorValue, StyleId, StyleMask};
    let src = r##"style Thick
  border-top-width=4
style Thin
  opacity=0.5
style Muted
  color="#888888"
style Plain
  opacity=0.8
component App
  state thick = false
  state muted = false
  state to = "/next"
  action flip_thick
    thick = not thick
  action flip_muted
    muted = not muted
  action flip_to
    to = (to == "" ? "/next" : "")
  view
    column color="#336699"
      hr testId="rule" class=(thick ? Thick : Thin)
      link href="/next" testId="static-link" class=(muted ? Muted : Plain)
        image "symbol:star" testId="static-sym"
        text "Next"
      link href=to testId="dyn-link" class=(muted ? Muted : Plain)
        image "symbol:star" testId="dyn-sym"
        text "Dynamic"
"##;
    let plan = contract::bake(contract::compile(src).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let link_color = ColorValue::Role(role("LinkText").unwrap());
    let muted_color = ColorValue::Fixed(Color::rgba(0x88, 0x88, 0x88, 255));
    let page_color = ColorValue::Fixed(Color::rgba(0x33, 0x66, 0x99, 255));

    // `<hr>`: hairline fallback is unwritten; authored `4` is written.
    for thick in [false, true, false] {
        let k = r.kernel();
        let rule = k.node_by_key(k.find_by_test_id("rule")[0]).unwrap();
        assert!(rule.style.mask.has(StyleId::BorderWidthTop));
        assert_eq!(rule.style.written.has(StyleId::BorderWidthTop), thick);
        assert_eq!(rule.style.written.has(StyleId::Opacity), !thick);
        if thick {
            assert_eq!(rule.style.border_width_top, 4.0);
        } else {
            assert!(rule.style.border_width_top > 0.0 && rule.style.border_width_top < 4.0);
        }
        r.act("flip_thick", vec![]).unwrap();
    }

    // Static `<link>`: `LinkText` fallback is unwritten; `Muted` color is written.
    for muted in [false, true, false] {
        let k = r.kernel();
        let link = k.node_by_key(k.find_by_test_id("static-link")[0]).unwrap();
        let sym = k.node_by_key(k.find_by_test_id("static-sym")[0]).unwrap();
        assert_eq!(
            link.computed_style(StyleMask::of(StyleId::TextColor))
                .text_color,
            if muted { muted_color } else { link_color }
        );
        assert_eq!(link.style.written.has(StyleId::TextColor), muted);
        assert_eq!(sym.symbol_color_said(), muted);
        r.act("flip_muted", vec![]).unwrap();
    }
    // Bring `muted` back to false (loop ran 3 flips, so it is now true).
    r.act("flip_muted", vec![]).unwrap();

    // Dynamic `href=to` `<link>` layered under `class=(muted ? Muted : Plain)`:
    // exercise every transition and verify `document_tree()` agrees.
    let check_dyn =
        |r: &mut Runner<Source>, want: ColorValue, written: bool, sym_said: bool, label: &str| {
            let k = r.kernel();
            let link = k.node_by_key(k.find_by_test_id("dyn-link")[0]).unwrap();
            let sym = k.node_by_key(k.find_by_test_id("dyn-sym")[0]).unwrap();
            let view_id = link.id;
            assert_eq!(
                link.computed_style(StyleMask::of(StyleId::TextColor))
                    .text_color,
                want,
                "{label}"
            );
            assert_eq!(
                link.style.written.has(StyleId::TextColor),
                written,
                "{label}"
            );
            assert_eq!(sym.symbol_color_said(), sym_said, "{label}");
            let doc = r.document_tree().unwrap();
            let doc_node = doc.node(view_id).unwrap();
            assert_eq!(
                doc_node.style.written.has(StyleId::TextColor),
                written,
                "doc {label}"
            );
        };
    check_dyn(&mut r, link_color, false, false, "to=/next muted=false");
    r.act("flip_to", vec![]).unwrap();
    // With `href=""`, `dyn-link` has no `TextColor` of its own, so `dyn-sym`
    // inherits the authored `color="#336699"` on the enclosing `column`.
    check_dyn(&mut r, page_color, false, true, "to=empty muted=false");
    r.act("flip_muted", vec![]).unwrap();
    check_dyn(&mut r, muted_color, true, true, "to=empty muted=true");
    r.act("flip_to", vec![]).unwrap();
    check_dyn(&mut r, muted_color, true, true, "to=/next muted=true");
    r.act("flip_muted", vec![]).unwrap();
    check_dyn(
        &mut r,
        link_color,
        false,
        false,
        "to=/next muted=false again",
    );
}

#[test]
fn popover_anchor_insets_admit_literal_block_queries_and_refuse_unbuilt_forms() {
    use exact_kernel::{position_try::anchor::AnchorInset, StyleId};

    let reader_card = r##"component App
  state picked = ""
  action define(word: string)
    picked = word
    showPopover("card", source=`w-${word}`)
  view
    main viewport-fit="cover" width="100%" height="100%"
      column padding="80px 24px" gap=20
        text width=300 font-size=20 line-height=2
          for w, n in ["Slowing", "down", "can"] key=w
            if n > 0
              text " "
            text w id=`w-${w}` press=define(w)
        column id="card" testId="card" popover="auto" left=14 right=14 top="anchor(bottom)" position-try-fallbacks="flip-block" margin-top=8 padding=16 background-color="#ccddee"
          text picked
"##;
    let plan = contract::bake(contract::compile(reader_card).unwrap(), boxed(NoData)).unwrap();
    let runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let k = runner.kernel();
    let node = k.node_by_key(k.find_by_test_id("card")[0]).unwrap();
    assert!(node.style.mask.has(StyleId::AnchorTop));
    assert!(!node.style.mask.has(StyleId::Top));
    assert_eq!(node.style.anchor_top, AnchorInset::Bottom);
    assert_eq!(node.style.position_try_fallbacks.css(), "flip-block");

    // Admitted forms: all 3 block queries, case/whitespace normalization,
    // accompanying plain lengths/unset/auto, bound popover, class override,
    // inset cascade in both orders, comments inside calc(), non-anchor ternary.
    let admitted = r#"style Base
  position="absolute"
  left="10%"
component App
  state on = false
  state word = "other"
  view
    column
      column testId="top-center" popover="auto" top="ANCHOR( center )" left="1in" right="0" bottom="unset" position-try-fallbacks="none"
      column testId="bottom-top" popover="manual" bottom="anchor(top)" left="auto" position="fixed" position-try-fallbacks="flip-block"
      column testId="bound-pop" popover=(on ? some("auto") : none) left=14 right=14 top="anchor(bottom)"
      column testId="override-class" class=Base popover="auto" position="fixed" left=14 top="anchor(bottom)"
      column testId="anchor-wins" popover="auto" inset=14 top="anchor(bottom)"
      column testId="inset-wins" popover="auto" top="anchor(bottom)" inset=14
      column testId="base-scale" popover="auto" left="space.md" right="space.md" top="anchor(bottom)"
      column testId="base-scale-inset" popover="auto" inset="0 space.md" top="anchor(bottom)"
      box testId="comment-calc" position="fixed" top="calc(1px /* anchor(top) */ + 2px)"
      box testId="ternary-non-anchor" position="fixed" top=(word == "anchor(bottom)" ? 10 : 20)
"#;
    let plan = contract::bake(contract::compile(admitted).unwrap(), boxed(NoData)).unwrap();
    let runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let style_of = |id: &str| {
        let k = runner.kernel();
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .style
            .clone()
    };
    let tc = style_of("top-center");
    assert_eq!(tc.anchor_top, AnchorInset::Center);
    assert!(tc.mask.has(StyleId::AnchorTop));
    let bt = style_of("bottom-top");
    assert_eq!(bt.anchor_bottom, AnchorInset::Top);
    assert!(bt.mask.has(StyleId::AnchorBottom));
    let aw = style_of("anchor-wins");
    assert!(aw.mask.has(StyleId::AnchorTop));
    assert!(!aw.mask.has(StyleId::Top));
    assert!(aw.mask.has(StyleId::Left) && aw.mask.has(StyleId::Bottom));
    let iw = style_of("inset-wins");
    assert!(!iw.mask.has(StyleId::AnchorTop));
    assert!(iw.mask.has(StyleId::Top));
    let bs = style_of("base-scale");
    assert!(
        bs.mask.has(StyleId::AnchorTop)
            && bs.mask.has(StyleId::Left)
            && bs.mask.has(StyleId::Right)
    );
    let bsi = style_of("base-scale-inset");
    assert!(
        bsi.mask.has(StyleId::AnchorTop)
            && bsi.mask.has(StyleId::Left)
            && bsi.mask.has(StyleId::Right)
    );
    // Lint admits valid literal anchor() popovers without false errors.
    let parsed = contract_syntax::parse(reader_card).unwrap();
    assert!(
        contract_lower::lint(&parsed).is_empty(),
        "{:?}",
        contract_lower::lint(&parsed)
    );

    // Every unbuilt form is refused with `lower-anchor-inset`.
    let refused_cases: &[(&str, &str)] = &[
        (
            "inline left (issue tip)",
            r#"component App
  view
    column
      column popover="auto" left="anchor(center)"
"#,
        ),
        (
            "inline right",
            r#"component App
  view
    column
      column popover="auto" right="anchor(left)"
"#,
        ),
        (
            "inset shorthand",
            r#"component App
  view
    column
      column popover="auto" inset="anchor(bottom)"
"#,
        ),
        (
            "calc around anchor",
            r#"component App
  view
    column
      column popover="auto" top="calc(anchor(bottom) + 12px)"
"#,
        ),
        (
            "fallback argument",
            r#"component App
  view
    column
      column popover="auto" top="anchor(bottom, 12px)"
"#,
        ),
        (
            "percentage side",
            r#"component App
  view
    column
      column popover="auto" top="anchor(50%)"
"#,
        ),
        (
            "logical side",
            r#"component App
  view
    column
      column popover="auto" top="anchor(end)"
"#,
        ),
        (
            "unclosed delimiter",
            r#"component App
  view
    column
      column popover="auto" top="anchor(bottom"
"#,
        ),
        (
            "named anchor",
            r#"component App
  view
    column
      column popover="auto" top="anchor(--a bottom)"
"#,
        ),
        (
            "missing popover",
            r#"component App
  view
    column
      box top="anchor(bottom)"
"#,
        ),
        (
            "literal popover=none",
            r#"component App
  view
    column
      column popover=none top="anchor(bottom)"
"#,
        ),
        (
            "descendant inside popover",
            r#"component App
  view
    column
      column popover="auto"
        box position="absolute" top="anchor(bottom)"
"#,
        ),
        (
            "app root",
            r#"component App
  view
    column popover="auto" top="anchor(bottom)"
"#,
        ),
        (
            "position absolute",
            r#"component App
  view
    column
      column popover="auto" position="absolute" top="anchor(bottom)"
"#,
        ),
        (
            "position sticky",
            r#"component App
  view
    column
      column popover="auto" position="sticky" top="anchor(bottom)"
"#,
        ),
        (
            "position-area combined",
            r#"component App
  view
    column
      column popover="auto" position-area="bottom" top="anchor(bottom)"
"#,
        ),
        (
            "unsupported fallback",
            r#"component App
  view
    column
      column popover="auto" top="anchor(bottom)" position-try-fallbacks="flip-inline"
"#,
        ),
        (
            "bound fallback",
            r#"component App
  state f = "flip-block"
  view
    column
      column popover="auto" top="anchor(bottom)" position-try-fallbacks=f
"#,
        ),
        (
            "accompanying percent inset",
            r#"component App
  view
    column
      column popover="auto" left="10%" top="anchor(bottom)"
"#,
        ),
        (
            "accompanying percent via inset shorthand",
            r#"component App
  view
    column
      column popover="auto" inset="10%" top="anchor(bottom)"
"#,
        ),
        (
            "accompanying bound inset",
            r#"component App
  state x = 14
  view
    column
      column popover="auto" left=x top="anchor(bottom)"
"#,
        ),
        (
            "state look anchor",
            r#"component App
  view
    column
      column popover="auto"
        :hover
          top="anchor(bottom)"
"#,
        ),
        (
            "media rule anchor",
            r#"component App
  view
    column
      column popover="auto"
        @media (min-width: 600px)
          top="anchor(bottom)"
"#,
        ),
        (
            "class-supplied anchor",
            r#"style Card
  top="anchor(bottom)"
component App
  view
    column
      column popover="auto" class=Card
"#,
        ),
        (
            "inline run under p",
            "component App\n  view\n    column\n      p\n        text \"Card\" popover=\"auto\" top=\"anchor(bottom)\"\n",
        ),
        (
            "inline run under strong",
            "component App\n  view\n    column\n      strong\n        text \"Card\" popover=\"auto\" top=\"anchor(bottom)\"\n",
        ),
        (
            "inline run under em",
            "component App\n  view\n    column\n      em\n        text \"Card\" popover=\"auto\" top=\"anchor(bottom)\"\n",
        ),
        (
            "inline run under time",
            "component App\n  view\n    column\n      time datetime=0\n        text \"Card\" popover=\"auto\" top=\"anchor(bottom)\"\n",
        ),
        (
            "inline run under option",
            "component App\n  view\n    column\n      select\n        option \"x\"\n          text \"Card\" popover=\"auto\" top=\"anchor(bottom)\"\n",
        ),
        (
            "match branch anchor",
            "component App\n  state p: option<string> = none\n  view\n    column\n      column popover=\"auto\" top=match p { case some(_) => \"anchor(bottom)\", case none => \"4px\" }\n",
        ),
        (
            "conditional inset shorthand anchor",
            "component App\n  state on = false\n  view\n    column\n      column popover=\"auto\" inset=(on ? \"anchor(bottom) 14px\" : \"4px\")\n",
        ),
    ];
    for (label, src) in refused_cases {
        let err = contract::compile(src).expect_err(label);
        assert_eq!(
            err.id, "lower-anchor-inset",
            "{label}: expected lower-anchor-inset, got {err}"
        );
    }
    // Conditional branch reports `lower-anchor-inset` at the literal branch, not `lower-attr-value`.
    let cond = "component App\n  state on = false\n  view\n    column\n      column popover=\"auto\" top=(on ? \"anchor(bottom)\" : \"4px\")\n";
    let err = contract::compile(cond).unwrap_err();
    assert_eq!(err.id, "lower-anchor-inset", "{err}");
    assert_eq!((err.span.line, err.span.col), (5, 39), "{err:?}");
    assert!(
        err.message.contains("directly") && !err.message.contains("expected anchor("),
        "{err}"
    );
    let cond_else = "component App\n  state on = false\n  view\n    column\n      column popover=\"auto\" bottom=(on ? \"4px\" : \"anchor(top)\")\n";
    let err = contract::compile(cond_else).unwrap_err();
    assert_eq!(err.id, "lower-anchor-inset", "{err}");
    assert_eq!((err.span.line, err.span.col), (5, 50), "{err:?}");

    // Refused anchor declarations accumulate without hiding sibling attributes or children.
    let multi = "component App\n  view\n    column\n      column popover=\"auto\" left=14 right=14 top=\"calc(anchor(bottom) + 8px)\" height=\"bogus\"\n        box position=\"absolute\" top=-6 left=\"anchor(center)\" width=12 height=12\n";
    let errs =
        contract::compile_path_source_all(std::path::Path::new("app.contract"), multi, false)
            .err()
            .expect("refused");
    let got: Vec<_> = errs.iter().map(|e| (e.id.as_str(), e.span.line)).collect();
    assert_eq!(
        got,
        [
            ("lower-anchor-inset", 4),
            ("lower-attr-value", 4),
            ("lower-anchor-inset", 5),
        ],
        "{errs:?}"
    );
    let multi_pos = "component App\n  view\n    column\n      column popover=\"auto\" position=\"absolute\" top=\"anchor(bottom)\" height=\"bogus\"\n        box position=\"absolute\" left=\"anchor(center)\"\n";
    let errs =
        contract::compile_path_source_all(std::path::Path::new("app.contract"), multi_pos, false)
            .err()
            .expect("refused");
    let got: Vec<_> = errs.iter().map(|e| (e.id.as_str(), e.span.line)).collect();
    assert_eq!(
        got,
        [
            ("lower-anchor-inset", 4),
            ("lower-attr-value", 4),
            ("lower-anchor-inset", 5),
        ],
        "{errs:?}"
    );
}

#[test]
fn popover_anchor_insets_refuse_bound_runtime_values_and_warn_unbuilt_hosts() {
    use exact_kernel::StyleId;

    // Runtime refusal backstop on the kernel/runner for bound expressions.
    let src = r#"fn edge(): string = "ANCHOR(bottom)"
component App
  state dynTop = "10px"
  action poison
    dynTop = "\\61 nchor(top)"
  view
    column
      box testId="from-fn" position="fixed" top=edge()
      for v in ["8px", "anchor(bottom)"] key=v
        box testId=v position="fixed" top=v
      box testId="from-state" position="fixed" top=dynTop
"#;
    let plan = contract::bake(contract::compile(src).unwrap(), boxed(NoData)).unwrap();
    let mut runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let has_top = |runner: &Runner<Source>, id: &str| {
        let k = runner.kernel();
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .style
            .mask
            .has(StyleId::Top)
    };
    assert!(!has_top(&runner, "from-fn"));
    assert!(!has_top(&runner, "anchor(bottom)"));
    assert!(has_top(&runner, "8px"));
    let count_notes = |runner: &Runner<Source>| {
        runner
            .journal()
            .filter(|n| n.contains(exact_kernel::position_try::anchor::BOUND_ANCHOR))
            .count()
    };
    assert_eq!(count_notes(&runner), 2);
    runner.act("poison", vec![]).unwrap();
    assert!(!has_top(&runner, "from-state"));
    assert_eq!(count_notes(&runner), 3);

    // Terminal refusal (`terminal-anchor-inset`) and non-web host warning (`popover-anchor-inset`).
    let dir = std::env::temp_dir().join(format!("exact-anchor-hosts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let app = dir.join("app.contract");
    std::fs::write(
        &app,
        "component App\n  view\n    column\n      column popover=\"auto\" height=30 left=14 right=14 top=\"anchor(bottom)\"\n",
    )
    .unwrap();
    let term_err = contract::compile_path_terminal(&app).unwrap_err();
    let term_ids: Vec<_> = term_err.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        term_ids,
        [
            "terminal-length",
            "terminal-length",
            "terminal-length",
            "terminal-anchor-inset"
        ],
        "{term_err:?}"
    );
    // Design length tokens resolve across all modes: plain lengths and base aliases pass;
    // a mode whose resolved value is not a valid inset length is refused.
    std::fs::write(
        dir.join("app.forma"),
        "forma t\n\naxes\n  size = compact | wide\n\ntheme\n  card.inset: length = 14px\n    when size=wide: 24px\n  card.alias: length = space.md\n  bad.inset: length = 14px\n    when size=wide: -exact-body\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"com.example.anchor","name":"T"},"host":{"web":{}}}"#,
    )
    .unwrap();
    std::fs::write(
        &app,
        "component App\n  view\n    column\n      column popover=\"auto\" left=\"card.inset\" right=\"card.alias\" top=\"anchor(bottom)\"\n",
    )
    .unwrap();
    let (res, _) = contract::compile_path_all_warned(&app, false);
    assert!(res.is_ok(), "{:?}", res.err());
    std::fs::write(
        &app,
        "component App\n  view\n    column\n      column popover=\"auto\" left=\"bad.inset\" right=\"card.inset\" top=\"anchor(bottom)\"\n",
    )
    .unwrap();
    let bad_err = contract::compile_path_all_warned(&app, false)
        .0
        .err()
        .expect("mode-varying invalid length token refused");
    assert_eq!(bad_err[0].id, "lower-anchor-inset", "{bad_err:?}");
    let _ = std::fs::remove_file(dir.join("app.forma"));
    std::fs::write(
        &app,
        "component App\n  view\n    column\n      column popover=\"auto\" left=14 right=14 top=\"anchor(bottom)\"\n",
    )
    .unwrap();
    // All graphical targets (web, Apple, and painted) place literal block anchor() insets: no style-undrawn warning.
    for manifest in [
        r#"{"app":{"id":"com.example.anchor","name":"T"},"host":{"web":{}}}"#,
        r#"{"app":{"id":"com.example.anchor","name":"T"},"host":{"ios":{},"tvos":{},"macos":{},"linux":{},"windows":{},"android":{},"web":{}}}"#,
    ] {
        std::fs::write(dir.join("app.json"), manifest).unwrap();
        let (res, warnings) = contract::compile_path_all_warned(&app, false);
        assert!(res.is_ok(), "{:?}", res.err());
        assert!(
            !warnings.iter().any(|w| w.id == "style-undrawn"),
            "{manifest}: {warnings:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
