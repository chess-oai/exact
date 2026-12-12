//! exact2's menu rule's build note (LLP 1021; theme2 2026-10-21 19:47,
//! 22:05): a row of a menu whose `popovertarget` names a popover that is no
//! menu is noted, saying where it opens (`commandfor` too); a submenu, a
//! hide (any case), a confirmation, a role the source doesn't settle and a
//! button outside a menu are not.

const APP: &str = r#"component App
  view
    column
      button popovertarget="message-menu" testId="opener"
        text "Message"
      column id="message-menu" popover="auto" role="menu"
        button popovertarget="picker"
          text "Add Reaction"
        button popovertarget="more"
          text "More"
        button popovertarget="message-menu" popovertargetaction="hide"
          text "Close"
        button commandfor="picker" command="show-popover"
          text "Pick (command)"
        button popovertarget="picker" popovertargetaction="HIDE"
          text "Hide the picker"
        button popovertarget="confirm"
          text "Delete…"
        button popovertarget="unsure"
          text "Unsure"
        button commandfor="" popovertarget="picker"
          text "Pick (no command target)"
      column id="more" popover="auto" role="menu"
        button
          text "Deep"
      column id="confirm" popover="auto" role="alertdialog" aria-label="Delete?"
        text "Delete?"
        button popovertarget="confirm" popovertargetaction="hide"
          text "Cancel"
      column id="unsure" popover="auto" role=(1 > 0 ? "menu" : "list")
        button
          text "x"
      column id="picker" popover="auto"
        button popovertarget="picker" popovertargetaction="hide"
          text "Done"
      button popovertarget="picker"
        text "Pick"
"#;

#[test]
fn a_menu_rows_popover_that_is_no_menu_is_noted_where_it_opens() {
    let (result, warnings) = contract::compile_warned(APP);
    result.unwrap_or_else(|e| panic!("{e}"));
    let notes: Vec<(String, u32)> = warnings
        .iter()
        .map(|w| (w.id.clone(), w.span.line))
        .collect();
    assert_eq!(
        notes,
        vec![
            ("lower-menu-row-popover".to_string(), 7),
            ("lower-menu-row-popover".to_string(), 13),
            ("lower-menu-row-popover".to_string(), 21)
        ],
        "the picker's three rows, by popovertarget, by commandfor, and by popovertarget past an empty commandfor: {warnings:?}"
    );
    let message = &warnings[0].message;
    assert!(
        message.starts_with("note: ") && message.contains("menu's own invoker"),
        "{message}"
    );
}

/// A target two arms declare differently (a menu in one, no menu in the
/// other) is unsettled: no note.
#[test]
fn a_target_two_arms_declare_differently_earns_no_note() {
    let (result, warnings) = contract::compile_warned(
        "component App\n  state a = true\n  view\n    column\n      column id=\"menu\" popover=\"auto\" role=\"menu\"\n        button popovertarget=\"next\"\n          text \"Next\"\n      if a\n        column id=\"next\" popover=\"auto\" role=\"menu\"\n          button\n            text \"x\"\n      else\n        column id=\"next\" popover=\"auto\"\n          text \"y\"\n",
    );
    result.unwrap_or_else(|e| panic!("{e}"));
    assert!(
        warnings.iter().all(|w| w.id != "lower-menu-row-popover"),
        "{warnings:?}"
    );
}

#[test]
fn menu_shape_allows_leading_text_and_warns_on_non_menu_rows() {
    let valid = r#"component App
  state email = "alice@example.com"
  state signedIn = true
  action pick
    signedIn = true
  view
    column
      column id="account" popover="auto" role="menu"
        text email
        button press=pick popovertarget="account" popovertargetaction="hide"
          text "Settings"
        hr
        column role="group" aria-labelledby="danger-hdr"
          text "Danger" id="danger-hdr"
          button press=pick popovertarget="account" popovertargetaction="hide"
            text "Sign Out"
      column id="cond" popover="auto" role="menu"
        if signedIn
          text email
        else
          text "Guest"
        button press=pick popovertarget="cond" popovertargetaction="hide"
          text "Settings"
      column id="labelled" popover="auto" role="menu" aria-labelledby="lbl-hdr"
        text "Account" id="lbl-hdr"
        button press=pick popovertarget="labelled" popovertargetaction="hide"
          text "Settings"
      column id="peek" popover="auto" role="menu"
        button contextPreview=true press=pick popovertarget="peek" popovertargetaction="hide"
          text "Preview"
        text "Heading"
        button press=pick popovertarget="peek" popovertargetaction="hide"
          text "Open"
      column id="manual" popover="manual" role="menu"
        text "One"
        text "Two"
        box
          text "Custom"
      column id="hint" popover="hint" role="menu"
        text "One"
        text "Two"
"#;
    let (result, warnings) = contract::compile_warned(valid);
    result.unwrap_or_else(|e| panic!("{e}"));
    let shape: Vec<_> = warnings
        .iter()
        .filter(|w| w.id == "lower-menu-shape")
        .collect();
    assert!(
        shape.is_empty(),
        "valid menu shapes must not warn: {shape:?}"
    );

    let invalid = r#"component App
  state items = ["a", "b"]
  action pick
    items = ["a"]
  view
    column
      column id="two-texts" popover="auto" role="menu"
        text "Alice"
        text "alice@example.com"
        button press=pick popovertarget="two-texts" popovertargetaction="hide"
          text "Sign Out"
      column id="trailing-text" popover="auto" role="menu"
        button press=pick popovertarget="trailing-text" popovertargetaction="hide"
          text "Settings"
        text "v1.0"
      column id="for-text" popover="auto" role="menu"
        for x in items key=x
          text x
        button press=pick popovertarget="for-text" popovertargetaction="hide"
          text "Done"
      column id="interactive-text" popover="auto" role="menu"
        text "Clickable" press=pick
        button press=pick popovertarget="interactive-text" popovertargetaction="hide"
          text "Done"
      column id="box-row" popover="auto" role="menu"
        box
          text "Wrapped"
        button press=pick popovertarget="box-row" popovertargetaction="hide"
          text "Done"
      column id="bad-group" popover="auto" role="menu"
        column role="group" aria-label="Section"
          hr
          button press=pick popovertarget="bad-group" popovertargetaction="hide"
            text "Done"
      column id="accepted" popover="auto" role="menu"
        button press=pick popovertarget="accepted" popovertargetaction="hide"
          text "Done"
        // exact-accept lower-menu-shape
        text "Silenced"
"#;
    let (result, warnings) = contract::compile_warned(invalid);
    result.unwrap_or_else(|e| panic!("{e}"));
    let shape: Vec<(u32, &str)> = warnings
        .iter()
        .filter(|w| w.id == "lower-menu-shape")
        .map(|w| (w.span.line, w.message.as_str()))
        .collect();
    assert_eq!(
        shape.len(),
        6,
        "expected 6 lower-menu-shape warnings: {shape:?}"
    );
    assert!(
        shape[0].1.contains("Only a single leading plain `text`"),
        "{:?}",
        shape[0]
    );
    assert!(
        shape[1].1.contains("Only a single leading plain `text`"),
        "{:?}",
        shape[1]
    );
    assert!(shape[2].1.contains("inside `for`"), "{:?}", shape[2]);
    assert!(shape[3].1.contains("interactive `text`"), "{:?}", shape[3]);
    assert!(shape[4].1.contains("`box` row"), "{:?}", shape[4]);
    assert!(
        shape[5].1.contains("`hr` inside a `role=\"group\"`"),
        "{:?}",
        shape[5]
    );

    // Pure web-only targets do not emit native menu-shape warnings.
    let parsed = contract_syntax::parse(invalid).unwrap();
    let checked = contract_types::check(&parsed, contract_lower::tags::style).unwrap();
    let web_bit = exact_plan::Plan::hatch_platform_bit("web");
    let selection = contract_lower::WarningSelection::new(contract_lower::MAX_WARNINGS, [invalid])
        .with_targets(web_bit);
    let web_warnings = contract_lower::warnings(&checked, &selection);
    assert!(
        web_warnings.iter().all(|w| w.id != "lower-menu-shape"),
        "web-only build should not emit lower-menu-shape: {web_warnings:?}"
    );
}
