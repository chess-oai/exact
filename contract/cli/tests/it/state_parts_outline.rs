//! Issue #3615: `text-decoration` (and its longhands) in non-press states,
//! `outline` + `outline-offset` in `:focus-visible` only, and the updated
//! diagnostic on compound / negated states.

use crate::source::{boxed, NoData, Source};
use exact_kernel::style::TextDecorationThickness;
use exact_kernel::{Kernel, OutlineStyle, TextDecorationLine, TextDecorationStyle, ViewId};
use exact_runner::Runner;

fn booted(src: &str) -> Runner<Source> {
    let plan = contract::compile(src).unwrap_or_else(|e| panic!("{e:?}"));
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

fn node_id(r: &Runner<Source>, test_id: &str) -> ViewId {
    let k = r.kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

fn press(r: &mut Runner<Source>, test_id: &str) {
    let view = node_id(r, test_id);
    r.dispatch(view, exact_runner::Event::Press).unwrap();
}

fn refused(src: &str) -> String {
    contract::compile(src)
        .err()
        .map(|e| e.id.to_string())
        .unwrap_or_else(|| "compiled".into())
}

/// `text-decoration` and its longhands (`-line`, `-style`, `-color`,
/// `-thickness`) are admitted in `:checked`, `:disabled`, `:hover` and
/// `:focus-visible`, and stay refused in `:active`.
#[test]
fn text_decoration_and_longhands_work_in_non_press_states_and_refuse_active() {
    let src = r##"component App
  state checked = false
  state disabled = false
  action flip
    checked = !checked
  action disable
    disabled = !disabled
  view
    main
      button "Flip" press=flip testId="flip"
      button "Off" press=disable testId="disable"
      view press=flip aria-checked=checked disabled=disabled text-decoration="none" testId="row"
        :checked
          text-decoration="line-through wavy #ff0000 2px"
        :disabled
          text-decoration-line="underline"
          text-decoration-style="dotted"
          text-decoration-color="#888888"
          text-decoration-thickness="from-font"
        text "Item"
      link href="/docs" text-decoration="none" testId="link"
        :hover
          text-decoration="underline"
        :focus-visible
          text-decoration-line="underline"
          text-decoration-style="dashed"
          text-decoration-color="#0066cc"
          text-decoration-thickness="2px"
        text "Docs"
"##;
    let mut r = booted(src);
    let row = node_id(&r, "row");
    assert_eq!(
        r.kernel().node(row).unwrap().style.text_decoration_line,
        TextDecorationLine::None
    );
    press(&mut r, "flip");
    let st = r.kernel().node(row).unwrap().style;
    assert_eq!(st.text_decoration_line, TextDecorationLine::LineThrough);
    assert_eq!(st.rare.text_decoration_style, TextDecorationStyle::Wavy);
    assert_eq!(
        st.rare.text_decoration_thickness,
        TextDecorationThickness::Length(2.0)
    );
    press(&mut r, "disable");
    let st = r.kernel().node(row).unwrap().style;
    assert_eq!(st.text_decoration_line, TextDecorationLine::Underline);
    assert_eq!(st.rare.text_decoration_style, TextDecorationStyle::Dotted);
    assert_eq!(
        st.rare.text_decoration_thickness,
        TextDecorationThickness::FromFont
    );

    let looks = r.kernel().node(node_id(&r, "link")).unwrap().looks();
    assert_eq!(looks.len(), 2, "hover and focus-visible looks recorded");
    assert_eq!(looks[0].0, exact_kernel::LOOK_HOVER);
    assert_eq!(
        looks[0].1.text_decoration_line,
        TextDecorationLine::Underline
    );
    assert_eq!(looks[1].0, exact_kernel::LOOK_FOCUS_VISIBLE);
    assert_eq!(
        looks[1].1.text_decoration_line,
        TextDecorationLine::Underline
    );
    assert_eq!(
        looks[1].1.rare.text_decoration_style,
        TextDecorationStyle::Dashed
    );
    assert_eq!(
        looks[1].1.rare.text_decoration_thickness,
        TextDecorationThickness::Length(2.0)
    );

    // `:active` stays on its press-paint vocabulary.
    for row in [
        "text-decoration = \"underline\"",
        "text-decoration-line = \"underline\"",
        "text-decoration-style = \"dotted\"",
        "text-decoration-color = \"#0066cc\"",
        "text-decoration-thickness = \"2px\"",
    ] {
        let bad = format!(
            "component App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    view press=go\n      :active\n        {row}\n      text \"Go\"\n"
        );
        assert_eq!(refused(&bad), "lower-state-row", ":active {row}");
    }
}

/// `outline` (`<width> solid <color>` or `none`) and `outline-offset` are
/// admitted in `:focus-visible` only, refused in other states naming
/// `border-color` and `box-shadow`, and non-`solid` styles are refused clearly.
#[test]
fn outline_and_outline_offset_belong_to_focus_visible_only() {
    let ok = r##"style Ring
  :focus-visible
    outline="2px solid #0066cc"
    outline-offset="2px"

component App
  state n = 0
  action go
    n = n + 1
  view
    main
      view press=go role="button" tabindex=0 class=Ring testId="ring"
        text "Ring"
      view press=go role="button" tabindex=0 testId="accent"
        :focus-visible
          outline="3px solid AccentColor"
          outline-offset="-2px"
        text "Accent"
      view press=go role="button" tabindex=0 testId="quiet"
        :focus-visible
          outline="none"
        text "Quiet"
"##;
    let r = booted(ok);
    let ring = &r.kernel().node(node_id(&r, "ring")).unwrap().looks()[0];
    assert_eq!(ring.0, exact_kernel::LOOK_FOCUS_VISIBLE);
    assert_eq!(ring.1.outline_style.name(), "solid");
    assert_eq!(ring.1.rare.outline_width, 2.0);
    assert_eq!(ring.1.rare.outline_offset, 2.0);
    assert!(ring.1.rare.outline_color.is_some());

    let accent = &r.kernel().node(node_id(&r, "accent")).unwrap().looks()[0];
    assert_eq!(accent.1.outline_style.name(), "solid");
    assert_eq!(accent.1.rare.outline_width, 3.0);
    assert_eq!(accent.1.rare.outline_offset, -2.0);

    let quiet = &r.kernel().node(node_id(&r, "quiet")).unwrap().looks()[0];
    assert_eq!(quiet.1.outline_style, OutlineStyle::None);

    // Refused in `:hover`, `:active`, `:checked`, `:disabled` naming `border-color` and `box-shadow`.
    for state in ["hover", "active", "checked", "disabled"] {
        for row in [
            "outline = \"2px solid #0066cc\"",
            "outline-offset = \"2px\"",
        ] {
            let src = format!(
                "component App\n  state on = false\n  action go\n    on = !on\n  view\n    view press=go disabled=on aria-checked=on\n      :{state}\n        {row}\n      text \"x\"\n"
            );
            let e = contract::compile(&src).expect_err(&format!(":{state} {row}"));
            assert_eq!(e.id, "lower-state-row", ":{state} {row}: {e}");
            assert!(
                e.message.contains("border-color") && e.message.contains("box-shadow"),
                ":{state} {row}: {}",
                e.message
            );
        }
    }

    // Non-`solid` styles in `:focus-visible` are refused clearly.
    for bad in [
        "outline = \"2px dashed #0066cc\"",
        "outline = \"2px dotted #0066cc\"",
        "outline = \"2px auto #0066cc\"",
        "outline = \"2px #0066cc\"",
    ] {
        let src = format!(
            "component App\n  view\n    view tabindex=0\n      :focus-visible\n        {bad}\n      text \"x\"\n"
        );
        let e = contract::compile(&src).expect_err(bad);
        assert_eq!(e.id, "lower-css-shorthand", "{bad}: {e}");
        assert!(e.message.contains("solid"), "{bad}: {}", e.message);
    }

    // `outline-offset` outside `:focus-visible` is refused.
    let e = contract::compile(
        "component App\n  view\n    view outline-offset=\"2px\"\n      text \"x\"\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "lower-unknown-attr", "{e}");
    assert!(e.message.contains(":focus-visible"), "{}", e.message);

    // Native buttons and non-select native form controls refuse `:focus-visible outline` /
    // `outline-offset` with `lower-state-target` rather than silently downgrading to bare boxes
    // or reporting `lower-button-style-attr`.
    for button_head in [
        "button \"Go\" press=go",
        "button \"Go\" appearance=\"auto\" press=go",
        "button \"Go\" buttonStyle=\"bordered\" press=go",
        "input type=\"date\" value=\"2026-05-01\"",
        "input type=\"checkbox\" checked=false",
        "input type=\"range\" min=0 max=100 value=50",
    ] {
        for row in [
            "outline = \"2px solid AccentColor\"",
            "outline-offset = \"2px\"",
        ] {
            let src = format!(
                "component App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    main\n      {button_head}\n        :focus-visible\n          {row}\n"
            );
            let e = contract::compile(&src).expect_err(&format!("{button_head} {row}"));
            assert_eq!(e.id, "lower-state-target", "{button_head} {row}: {e}");
        }
    }
    // `select` admits `:focus-visible` (#3623) so shared field styles can carry `outline`.
    let select_src = "component App\n  view\n    main\n      select value=\"a\" aria-label=\"Kind\" testId=\"sel\"\n        :focus-visible\n          outline = \"2px solid #0066cc\"\n          outline-offset = \"2px\"\n        option value=\"a\" \"Alpha\"\n";
    let r = booted(select_src);
    let sel_look = &r.kernel().node(node_id(&r, "sel")).unwrap().looks()[0];
    assert_eq!(sel_look.1.outline_style, OutlineStyle::Solid);
    assert_eq!(sel_look.1.rare.outline_offset, 2.0);
    // A bare button (`appearance="none"`) accepts `:focus-visible outline`.
    let bare_button = "component App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    main\n      button \"Go\" appearance=\"none\" press=go testId=\"bare\"\n        :focus-visible\n          outline = \"2px solid #0066cc\"\n          outline-offset = \"2px\"\n";
    let r = booted(bare_button);
    let bare_look = &r.kernel().node(node_id(&r, "bare")).unwrap().looks()[0];
    assert_eq!(bare_look.1.outline_style, OutlineStyle::Solid);
    assert_eq!(bare_look.1.rare.outline_offset, 2.0);
}

/// Computed bare-node `outline=val` enforces the `none`-only rule at runtime
/// (never installing `OutlineStyle::Solid` on a base node) while preserving
/// valid computed `"none"` values.
#[test]
fn computed_bare_outline_refuses_solid_and_keeps_none() {
    let src = r##"component App
  state val = "solid"
  action make_none
    val = "none"
  view
    main
      view outline=val testId="box"
        text "x"
      button "Quiet" press=make_none testId="quiet"
"##;
    let mut r = booted(src);
    let box_id = node_id(&r, "box");
    let st = r.kernel().node(box_id).unwrap().style;
    assert!(
        !st.mask.has(exact_kernel::StyleId::OutlineStyle),
        "computed `solid` must not install OutlineStyle::Solid on a base node"
    );
    assert!(
        r.journal()
            .any(|l| l.contains("invalid") && l.contains("outline-style")),
        "expected invalid outline-style journal entry, got: {:?}",
        r.journal().collect::<Vec<_>>()
    );

    press(&mut r, "quiet");
    let st = r.kernel().node(box_id).unwrap().style;
    assert!(st.mask.has(exact_kernel::StyleId::OutlineStyle));
    assert_eq!(st.outline_style, OutlineStyle::None);
}

/// Bare-node `outline=""` and `outline="   "` still clear via `StyleValue::text_unsets`.
#[test]
fn bare_outline_empty_string_clears_without_error() {
    for attr in [
        r#"outline="""#,
        r#"outline="   ""#,
        r#"outline-style="""#,
        r#"outline="unset""#,
    ] {
        let src = format!(
            "component App\n  view\n    main\n      view {attr} testId=\"box\"\n        text \"x\"\n"
        );
        let r = booted(&src);
        let st = r.kernel().node(node_id(&r, "box")).unwrap().style;
        assert!(
            !st.mask.has(exact_kernel::StyleId::OutlineStyle),
            "{attr} should clear outline-style without installing a value"
        );
    }
}

/// Compound states stay out, `:hover:not(:checked)` / `:not(` point authors at
/// `if`/`else` for varying hover/focus looks (and conditional `class=` for
/// base/runner states), and the recommended `if`/`else` pattern compiles cleanly.
#[test]
fn compound_and_negated_states_refuse_and_name_working_alternative() {
    for part in [
        ":hover:not(:checked)\n        background-color = \"Highlight\"",
        ":not(:checked)\n        background-color = \"Highlight\"",
    ] {
        let src = format!(
            "component App\n  state selected = false\n  action flip\n    selected = !selected\n  view\n    main\n      view press=flip role=\"option\" aria-selected=selected\n        {part}\n        text \"Row\"\n"
        );
        let e = contract::compile(&src).expect_err(part);
        assert_eq!(e.id, "syntax-state", "{part}: {e}");
        assert!(
            e.message.contains("if") && e.message.contains("class="),
            "diagnostic should name `if`/`else` and conditional `class=`: {}",
            e.message
        );
    }

    // The recommended `if`/`else` face-child pattern for "hover unless selected" compiles and runs.
    let face_child = r##"style IdleFace
  :hover
    background-color = "#eef5ff"

style SelectedFace
  background-color = "#dbeafe"

component App
  state selected = false
  action flip
    selected = !selected
  view
    main
      view press=flip role="option" aria-selected=selected testId="row"
        if selected
          view class=SelectedFace testId="face"
            text "Row"
        else
          view class=IdleFace testId="face"
            text "Row"
"##;
    let mut r = booted(face_child);
    assert_eq!(
        r.kernel().node(node_id(&r, "face")).unwrap().looks().len(),
        1
    );
    press(&mut r, "row");
    assert_eq!(
        r.kernel().node(node_id(&r, "face")).unwrap().looks().len(),
        0
    );
}

#[test]
fn display_scale_updates_look_only_hairlines() {
    let src = r##"component App
  state n = 0
  action go
    n = n + 1
  view
    main
      view press=go role="button" tabindex=0 testId="btn"
        :hover
          text-decoration = "underline -exact-hairline"
        :focus-visible
          outline = "-exact-hairline solid AccentColor"
        text "Go"
"##;
    let mut r = booted(src);
    let btn = node_id(&r, "btn");
    let before = r.kernel().node(btn).unwrap().looks();
    assert_eq!(
        before[0].1.rare.text_decoration_thickness,
        TextDecorationThickness::Length(1.0)
    );
    assert_eq!(before[1].1.rare.outline_width, 1.0);
    assert!(
        r.set_display_scale(2.0).unwrap().is_some(),
        "look-only hairlines must trigger display-scale re-commit"
    );
    let after = r.kernel().node(btn).unwrap().looks();
    assert_eq!(
        after[0].1.rare.text_decoration_thickness,
        TextDecorationThickness::Length(0.5)
    );
    assert_eq!(after[1].1.rare.outline_width, 0.5);
}

#[test]
fn shorthand_unset_is_ascii_case_insensitive_in_state_parts() {
    use exact_kernel::{StyleId, LOOK_FOCUS_VISIBLE, LOOK_HOVER};
    // `outline = "unset"` and `text-decoration = "unset"` (CSS keywords are ASCII case-insensitive).
    for kw in ["unset", "UNSET", "Unset"] {
        let clear = format!(
            "component App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    main\n      view press=go role=\"button\" tabindex=0 outline=\"none\" testId=\"box\"\n        :hover\n          text-decoration = \"{kw}\"\n        :focus-visible\n          outline = \"{kw}\"\n        text \"Go\"\n"
        );
        let r = booted(&clear);
        let looks = r.kernel().node(node_id(&r, "box")).unwrap().looks();
        let hover = looks
            .iter()
            .find(|(s, _)| *s == LOOK_HOVER)
            .map(|(_, p)| p)
            .unwrap();
        assert!(hover.written.has(StyleId::TextDecorationLine), "{kw}");
        assert!(!hover.mask.has(StyleId::TextDecorationLine), "{kw}");
        let focus = looks
            .iter()
            .find(|(s, _)| *s == LOOK_FOCUS_VISIBLE)
            .map(|(_, p)| p)
            .unwrap();
        assert!(focus.written.has(StyleId::OutlineStyle), "{kw}");
        assert!(!focus.mask.has(StyleId::OutlineStyle), "{kw}");
    }
}

/// Component `params` are rewritten inside `:focus-visible outline-offset`
/// (both when read only there and when shared with another row).
#[test]
fn component_params_work_in_focus_visible_outline_offset() {
    let only_offset = r##"component App
  params
    offset: length = "2px"
  state n = 0
  action go
    n = n + 1
  view
    main
      view press=go role="button" tabindex=0 testId="btn"
        :focus-visible
          outline = "2px solid AccentColor"
          outline-offset = "param.offset"
        text "Go"
"##;
    let r = booted(only_offset);
    let focus = &r.kernel().node(node_id(&r, "btn")).unwrap().looks()[0];
    assert_eq!(focus.0, exact_kernel::LOOK_FOCUS_VISIBLE);
    assert_eq!(focus.1.rare.outline_offset, 2.0);

    let shared_offset = r##"component App
  params
    offset: length = "4px"
  state n = 0
  action go
    n = n + 1
  view
    main
      view press=go role="button" tabindex=0 padding="param.offset" testId="btn"
        :focus-visible
          outline = "2px solid AccentColor"
          outline-offset = "param.offset"
        text "Go"
"##;
    let r = booted(shared_offset);
    let focus = &r.kernel().node(node_id(&r, "btn")).unwrap().looks()[0];
    assert_eq!(focus.1.rare.outline_offset, 4.0);
}

#[test]
fn theme_length_tokens_work_in_text_decoration_and_outline_shorthands() {
    let src = r##"theme
  gap = "2px"

component App
  state n = 0
  action go
    n = n + 1
  view
    main
      text "Base" text-decoration="underline gap" testId="base"
      view press=go role="button" tabindex=0 testId="btn"
        :hover
          text-decoration = "underline gap"
        :focus-visible
          outline = "gap solid AccentColor"
        text "Go"
"##;
    let r = booted(src);
    assert_eq!(
        r.kernel()
            .node(node_id(&r, "base"))
            .unwrap()
            .style
            .rare
            .text_decoration_thickness,
        exact_kernel::style::TextDecorationThickness::Length(2.0),
    );
    let looks = r.kernel().node(node_id(&r, "btn")).unwrap().looks();
    let hover = looks
        .iter()
        .find(|(s, _)| *s == exact_kernel::LOOK_HOVER)
        .unwrap();
    assert_eq!(
        hover.1.rare.text_decoration_thickness,
        exact_kernel::style::TextDecorationThickness::Length(2.0),
    );
    let focus = looks
        .iter()
        .find(|(s, _)| *s == exact_kernel::LOOK_FOCUS_VISIBLE)
        .unwrap();
    assert_eq!(focus.1.rare.outline_width, 2.0);
}
