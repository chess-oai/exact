//! Tests for `aria-checked="mixed"`, `aria-multiselectable`, `aria-readonly`,
//! and `aria-roledescription` (expo/exact#2779).

use exact_kernel::{Kernel, PropId};
use exact_runner::{DataError, DataSource, Event, Runner, Value};

struct NoData;

impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

fn boot(src: &str) -> Runner<NoData> {
    let plan = contract::compile(src).unwrap_or_else(|e| panic!("{e}\n{src}"));
    Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn view_of(r: &Runner<NoData>, test_id: &str) -> u32 {
    let key = r.kernel().find_by_test_id(test_id)[0];
    r.kernel().node_by_key(key).unwrap().id
}

#[test]
fn aria_checked_mixed_lowers_and_does_not_match_checked_state() {
    let mut r = boot(
        r##"component App
  state mode = "mixed"
  action toTrue
    mode = "true"
  action toFalse
    mode = "false"
  action clear
    mode = ""
  view
    column
      button "Select all" role="checkbox" aria-checked="mixed" background-color="#111111" testId="lit-mixed"
        :checked
          background-color = "#222222"
      button "Dynamic" role="checkbox" aria-checked=mode background-color="#111111" testId="dyn"
        :checked
          background-color = "#333333"
      button "Menu item" role="menuitemcheckbox" aria-checked="mixed" testId="menu"
      button "Bool" role="checkbox" aria-checked=true testId="bool-true"
      button "To true" press=toTrue testId="to-true"
      button "To false" press=toFalse testId="to-false"
      button "Clear" press=clear testId="clear"
"##,
    );
    let str_prop = |r: &Runner<NoData>, id: &str| {
        r.kernel()
            .node(view_of(r, id))
            .unwrap()
            .props
            .str(PropId::AccessibilityChecked)
            .map(str::to_owned)
    };
    let bg = |r: &Runner<NoData>, id: &str| {
        r.kernel()
            .node(view_of(r, id))
            .unwrap()
            .style
            .background_color
    };
    let rgb = |v: u8| Some(exact_kernel::Color::rgba(v, v, v, 255).into());

    assert_eq!(str_prop(&r, "lit-mixed").as_deref(), Some("mixed"));
    assert_eq!(bg(&r, "lit-mixed"), rgb(0x11));
    assert_eq!(str_prop(&r, "dyn").as_deref(), Some("mixed"));
    assert_eq!(bg(&r, "dyn"), rgb(0x11));
    assert_eq!(str_prop(&r, "menu").as_deref(), Some("mixed"));
    assert_eq!(str_prop(&r, "bool-true").as_deref(), Some("true"));

    let to_true = view_of(&r, "to-true");
    r.dispatch(to_true, Event::Press).unwrap();
    assert_eq!(str_prop(&r, "dyn").as_deref(), Some("true"));
    assert_eq!(bg(&r, "dyn"), rgb(0x33));

    let to_false = view_of(&r, "to-false");
    r.dispatch(to_false, Event::Press).unwrap();
    assert_eq!(str_prop(&r, "dyn").as_deref(), Some("false"));
    assert_eq!(bg(&r, "dyn"), rgb(0x11));

    let clear = view_of(&r, "clear");
    r.dispatch(clear, Event::Press).unwrap();
    assert_eq!(str_prop(&r, "dyn"), None);
}

#[test]
fn aria_checked_mixed_refused_on_radio_menuitemradio_and_switch() {
    for (snippet, role) in [
        (
            "button \"A\" role=\"radio\" aria-checked=\"mixed\"",
            "radio",
        ),
        (
            "button \"A\" role=\"menuitemradio\" aria-checked=\"mixed\"",
            "menuitemradio",
        ),
        (
            "button \"A\" role=\"switch\" aria-checked=\"mixed\"",
            "switch",
        ),
        ("input type=\"radio\" aria-checked=\"mixed\"", "radio"),
        (
            "input type=\"checkbox\" switch aria-checked=\"mixed\"",
            "switch",
        ),
        (
            "button \"A\" role=\"radio\" aria-checked=(flag ? \"true\" : \"mixed\")",
            "radio",
        ),
        (
            "button \"A\" role=(flag ? \"checkbox\" : \"switch\") aria-checked=\"mixed\"",
            "switch",
        ),
    ] {
        let src = format!("component App\n  state flag = true\n  view\n    {snippet}\n");
        let e = contract::compile(&src).unwrap_err();
        assert_eq!(e.id, "lower-attr-value", "{snippet}: {e}");
        assert!(
            e.message
                .contains(&format!("`aria-checked=\"mixed\"` is refused on `{role}`")),
            "{snippet}: {e}"
        );
    }

    let bad_word = contract::compile(
        "component App\n  view\n    button \"A\" role=\"checkbox\" aria-checked=\"yes\"\n",
    )
    .unwrap_err();
    assert_eq!(bad_word.id, "lower-attr-value", "{bad_word}");
    assert!(
        bad_word
            .message
            .contains("`aria-checked` takes a bool or \"true\", \"false\" or \"mixed\""),
        "{bad_word}"
    );
}

#[test]
fn aria_multiselectable_admits_five_roles_and_refuses_others() {
    let r = boot(
        r#"component App
  state multi = true
  view
    column
      column role="listbox" aria-multiselectable=true testId="lb"
      column role="tree" aria-multiselectable="true" testId="tr"
      column role="grid" aria-multiselectable=multi testId="gr"
      column role="treegrid" aria-multiselectable=false testId="tg"
      column role="tablist" aria-multiselectable=some(true) testId="tl"
      column role=(multi ? "listbox" : "tree") aria-multiselectable=true testId="cond"
"#,
    );
    let prop = |id: &str| {
        r.kernel()
            .node(view_of(&r, id))
            .unwrap()
            .props
            .bool(PropId::AccessibilityMultiselectable)
    };
    assert_eq!(prop("lb"), Some(true));
    assert_eq!(prop("tr"), Some(true));
    assert_eq!(prop("gr"), Some(true));
    assert_eq!(prop("tg"), Some(false));
    assert_eq!(prop("tl"), Some(true));
    assert_eq!(prop("cond"), Some(true));

    for bad in [
        "column aria-multiselectable=true",
        "column role=\"list\" aria-multiselectable=true",
        "column role=\"menu\" aria-multiselectable=true",
        "column role=\"radiogroup\" aria-multiselectable=true",
        "column role=dynRole aria-multiselectable=true",
        "column role=(flag ? \"listbox\" : \"list\") aria-multiselectable=true",
    ] {
        let src = format!(
            "component App\n  state flag = true\n  state dynRole = \"listbox\"\n  view\n    {bad}\n"
        );
        let e = contract::compile(&src).unwrap_err();
        assert_eq!(e.id, "lower-aria-role", "{bad}: {e}");
        assert!(
            e.message
                .contains("`aria-multiselectable` is admitted only"),
            "{bad}: {e}"
        );
    }
}

#[test]
fn aria_readonly_admits_aria_1_3_roles_and_refuses_input_textarea_and_other_roles() {
    let roles = [
        "checkbox",
        "columnheader",
        "combobox",
        "grid",
        "gridcell",
        "listbox",
        "radiogroup",
        "rowheader",
        "searchbox",
        "slider",
        "spinbutton",
        "switch",
        "textbox",
        "treegrid",
    ];
    let mut lines = String::from("component App\n  view\n    column\n");
    for role in roles {
        lines.push_str(&format!(
            "      box role=\"{role}\" aria-readonly=true testId=\"r-{role}\"\n"
        ));
    }
    lines.push_str(
        "      select aria-readonly=true testId=\"sel\"\n        option \"One\"\n      table\n        tr\n          th aria-readonly=\"true\" testId=\"hdr\"\n            text \"Col\"\n",
    );
    let r = boot(&lines);
    for role in roles {
        let id = format!("r-{role}");
        assert_eq!(
            r.kernel()
                .node(view_of(&r, &id))
                .unwrap()
                .props
                .bool(PropId::AccessibilityReadOnly),
            Some(true),
            "{role}"
        );
    }
    for id in ["sel", "hdr"] {
        assert_eq!(
            r.kernel()
                .node(view_of(&r, id))
                .unwrap()
                .props
                .bool(PropId::AccessibilityReadOnly),
            Some(true),
            "{id}"
        );
    }

    for (bad, expects) in [
        (
            "input value=\"x\" aria-readonly=true",
            "`aria-readonly` is refused on `input`: write HTML's `readonly` instead",
        ),
        (
            "textarea value=\"x\" aria-readonly=true",
            "`aria-readonly` is refused on `textarea`: write HTML's `readonly` instead",
        ),
        (
            "input role=\"combobox\" aria-readonly=true",
            "`aria-readonly` is refused on `input`: write HTML's `readonly` instead",
        ),
        ("box aria-readonly=true", "`aria-readonly` is admitted only"),
        (
            "button \"Save\" aria-readonly=true",
            "`aria-readonly` is admitted only",
        ),
        (
            "box role=\"tree\" aria-readonly=true",
            "`aria-readonly` is admitted only",
        ),
        (
            "select role=\"none\" aria-readonly=true\n      option \"A\"",
            "`aria-readonly` is admitted only",
        ),
    ] {
        let src = format!("component App\n  view\n    {bad}\n");
        let e = contract::compile(&src).unwrap_err();
        assert_eq!(e.id, "lower-aria-role", "{bad}: {e}");
        assert!(e.message.contains(expects), "{bad}: {e}");
    }
}

#[test]
fn aria_roledescription_requires_semantic_role_and_non_empty_value() {
    let mut r = boot(
        r#"component App
  state desc = "slide"
  action clear
    desc = "   "
  view
    column
      section aria-label="Intro" aria-roledescription=desc testId="sec"
      box role="region" aria-label="Deck" aria-roledescription=(desc == "slide" ? "deck" : "") testId="cond"
      button "Play" aria-roledescription="transport control" testId="btn"
      article aria-roledescription="card" testId="art"
      image "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg'/%3E" alt="Photo" aria-roledescription="avatar" testId="img"
      h1 "Title" aria-roledescription="banner heading" testId="h"
      button "Clear" press=clear testId="clear"
"#,
    );
    let desc = |r: &Runner<NoData>, id: &str| {
        r.kernel()
            .node(view_of(r, id))
            .unwrap()
            .props
            .str(PropId::AccessibilityRoleDescription)
            .map(str::to_owned)
    };
    assert_eq!(desc(&r, "sec").as_deref(), Some("slide"));
    assert_eq!(desc(&r, "cond").as_deref(), Some("deck"));
    assert_eq!(desc(&r, "btn").as_deref(), Some("transport control"));
    assert_eq!(desc(&r, "art").as_deref(), Some("card"));
    assert_eq!(desc(&r, "img").as_deref(), Some("avatar"));
    assert_eq!(desc(&r, "h").as_deref(), Some("banner heading"));

    let clear = view_of(&r, "clear");
    r.dispatch(clear, Event::Press).unwrap();
    assert_eq!(desc(&r, "sec"), None, "whitespace-only clears at run time");
    assert_eq!(desc(&r, "cond"), None, "empty string clears at run time");

    for (bad, id) in [
        ("box aria-roledescription=\"slide\"", "lower-aria-role"),
        (
            "text \"Hi\" aria-roledescription=\"badge\"",
            "lower-aria-role",
        ),
        (
            "section aria-roledescription=\"slide\"",
            "lower-aria-role",
        ),
        (
            "box role=\"none\" aria-roledescription=\"slide\"",
            "lower-aria-role",
        ),
        (
            "box role=\"presentation\" aria-roledescription=\"slide\"",
            "lower-aria-role",
        ),
        (
            "box role=\"generic\" aria-roledescription=\"slide\"",
            "lower-aria-role",
        ),
        (
            "button \"X\" role=\"presentation\" aria-roledescription=\"slide\"",
            "lower-aria-role",
        ),
        (
            "image \"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg'/%3E\" alt=\"\" aria-roledescription=\"avatar\"",
            "lower-aria-role",
        ),
        (
            "button \"X\" aria-roledescription=\"\"",
            "lower-attr-value",
        ),
        (
            "button \"X\" aria-roledescription=\"   \"",
            "lower-attr-value",
        ),
        (
            "button \"X\" aria-roledescription=(flag ? \"ok\" : \"   \")",
            "lower-attr-value",
        ),
    ] {
        let src = format!("component App\n  state flag = true\n  view\n    {bad}\n");
        let e = contract::compile(&src).unwrap_err();
        assert_eq!(e.id, id, "{bad}: {e}");
    }

    // Unused components also catch empty literal `aria-roledescription`.
    let unused = contract::compile(
        "component App\n  view\n    text \"Hi\"\ncomponent Unused\n  view\n    button \"X\" aria-roledescription=\"   \"\n",
    )
    .unwrap_err();
    assert_eq!(unused.id, "lower-attr-value", "{unused}");
}
