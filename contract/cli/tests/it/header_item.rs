//! The iOS bar's item badges, title groups and pressable text (LLP 1141.004 D1).
//! `header-item-left-out` for item badges in the Mac's toolbar.

use crate::navigation_bar::{compile_header, indent_header, warned_header};
use crate::source::{boxed, NoData};
use exact_kernel::{Kernel, NodeType};
use exact_runner::Runner;

const IOS: &str = "\"ios\": {}";
const HEADING: &str = "text \"Car\" role=\"heading\"";

/// The header's refusals and its header warnings' ids.
fn said(name: &str, parts: &str) -> (Vec<String>, Vec<String>) {
    let (errors, warnings) = compile_header(name, IOS, &indent_header(parts, 12));
    (errors, warnings.into_iter().map(|(id, _)| id).collect())
}

#[test]
fn classed_text_keeps_an_untitled_header_in_the_page() {
    let header = indent_header(
        r#"text "Loading" class=Kept|button press=go aria-label="Refresh"|  progress"#,
        12,
    );
    let (errors, warnings) = compile_header("untitled-classed-text", IOS, &header);
    assert!(errors.is_empty(), "{errors:?}");
    assert!(
        matches!(warnings.as_slice(), [(id, message)] if id == "lower-header-no-bar"
            && message.contains("holds no heading") && message.contains("this text")),
        "{warnings:?}"
    );
}

#[test]
fn a_kept_search_field_or_tablist_takes_no_place_in_a_bar_with_no_title() {
    let search = r#"input type="search" aria-label="Search""#;
    let tabs = r#"row role="tablist""#;
    let tab = r#"button "All" role="tab" press=go"#;
    let mut cases = Vec::new();
    for (name, prefix) in [
        ("untitled", ""),
        ("optional-heading", "if on|  text \"Car\" role=\"heading\"|"),
    ] {
        cases.extend([
            (
                format!("{name}-kept-search"),
                format!(r#"{prefix}{search} appearance="none"|{search}"#),
            ),
            (
                format!("{name}-boxed-search"),
                format!(r#"{prefix}row appearance="none"|  {search}|{search}"#),
            ),
            (
                format!("{name}-kept-tabs"),
                format!(r#"{prefix}{tabs} appearance="none"|  {tab}|{tabs}|  {tab}"#),
            ),
        ]);
    }
    cases.push(("kept-only".into(), format!(r#"{search} appearance="none""#)));
    // A class's rows are read as written on the element. A field its class
    // keeps takes no place, first or second, and a box or tablist a class's
    // choice may keep leaves neither called hidden, under a heading either.
    cases.extend([
        (
            "classed-second-search".into(),
            format!("{search}|{search} class=Kept"),
        ),
        // A button in a box a class may keep is not read as a bar item.
        (
            "classed-box-of-a-search-and-a-button".into(),
            format!("{search}|row class=(on ? Kept : AvatarBox)|  {search}|  button press=go|    progress"),
        ),
        (
            "titled-classed-second-tabs".into(),
            format!("{HEADING}|{tabs}|  {tab}|{tabs} class=(on ? Kept : AvatarBox)|  {tab}"),
        ),
        (
            "classed-search".into(),
            format!("{search} class=Kept|{search}"),
        ),
        (
            "titled-classed-search".into(),
            format!("{HEADING}|{search} class=Kept|{search}"),
        ),
        (
            "titled-classed-tabs".into(),
            format!("{HEADING}|{tabs} class=(on ? Kept : AvatarBox)|  {tab}|{tabs}|  {tab}"),
        ),
    ]);
    for (name, parts) in cases {
        assert_eq!(said(&name, &parts), (vec![], vec![]), "{name}");
    }
}

/// A component's header is read at each use: what fills its slot differs.
#[test]
fn each_use_of_a_component_with_a_header_is_read() {
    let chrome = "Chrome()|    progress";
    let hidden = "Chrome()|    progress display=\"none\"";
    for (name, first, second, refusals) in [
        ("hidden-first", hidden, chrome, 1),
        ("hidden-second", chrome, hidden, 1),
        ("both-hidden", hidden, hidden, 0),
        ("both-shown", chrome, chrome, 2),
        ("same-twice", "Fixed()", "Fixed()", 1),
    ] {
        let dir = crate::scratch::Scratch::new(format!(
            "exact2-header-uses-{name}-{}",
            std::process::id()
        ));
        std::fs::write(
            dir.join("app.json"),
            r#"{"app":{"id":"dev.test.bar","name":"Bar"},"host":{"ios":{}}}"#,
        )
        .unwrap();
        let route = indent_header(&format!("if on|  {first}|else|  {second}"), 10);
        std::fs::write(
            dir.join("app.contract"),
            format!("routes nav\n  home \"/\"\ncomponent App\n  state on = true\n  view\n    main navigationKey=`${{top(nav).id}}`\n      for e in stack(nav) key=e.id\n        column navigationKey=`${{e.id}}`\n{route}          text \"Body\"\ncomponent Chrome\n  slot\n  view\n    header\n      {HEADING}\n      children\ncomponent Fixed\n  view\n    header\n      {HEADING}\n      progress\n"),
        )
        .unwrap();
        let errors = contract::compile_path_all_warned(&dir.at("app.contract"), false)
            .0
            .err()
            .unwrap_or_default();
        assert!(
            errors
                .iter()
                .all(|e| e.id == "lower-header-item" && e.message.starts_with("this `progress`")),
            "{name}: {errors:?}"
        );
        assert_eq!(errors.len(), refusals, "{name}: {errors:?}");
    }
}

#[test]
fn the_mac_notice_names_a_kept_search_field_or_tablist() {
    let search = r#"input type="search" aria-label="Search""#;
    let tabs = r#"row role="tablist""#;
    let tab = r#"button "All" role="tab" press=go"#;
    for (name, parts, reason) in [
        (
            "search",
            format!(r#"{search} appearance="none""#),
            r#"a search field the app draws (`appearance="none"`)"#,
        ),
        (
            "boxed-search",
            format!(r#"row appearance="none"|  {search}"#),
            r#"a search field in a box that writes `appearance="none"`"#,
        ),
        (
            "tabs",
            format!(r#"{tabs} appearance="none"|  {tab}"#),
            r#"a tablist that writes `appearance="none"`"#,
        ),
        (
            "boxed-tabs",
            format!(r#"row appearance="none"|  {tabs}|    {tab}"#),
            r#"a tablist in a box that writes `appearance="none"`"#,
        ),
    ] {
        let header = indent_header(&format!("{HEADING}|{parts}"), 12);
        let (errors, warnings) =
            compile_header(&format!("mac-kept-{name}"), "\"macos\": {}", &header);
        assert!(errors.is_empty(), "{name}: {errors:?}");
        assert!(
            matches!(warnings.as_slice(), [(id, message)] if id == "header-item-left-out"
                && message.contains(reason) && message.contains("the whole header is drawn in the page")),
            "{name}: {warnings:?}"
        );
    }
}

/// `HeaderShape.Item` draws one filled box that is a button's direct child,
/// empty or holding one text, as `UIBarButtonItem.badge` on the button's
/// symbol (`BarItemBadge`). Before iOS 26 the badge is drawn onto the symbol's
/// image, so a button with no symbol shows none.
#[test]
fn a_badge_beside_a_buttons_symbol_is_the_items_badge() {
    let symbol = "image \"symbol:add\"";
    let count = "column background-color=\"red\" border-radius=8 min-width=16|  text \"3\" color=\"white\" font-size=11";
    let box_ink = "column background-color=\"red\" color=\"white\"|  text \"3\"";
    let dot = "column width=8 height=8 border-radius=4 background-color=\"red\"";
    let corner = format!("{dot} position=\"absolute\" top=-2 right=-2");
    let chosen_count = "column background-color=\"red\"|  if on|    text \"3\"";
    let box_rows = "holds a badge whose box writes more than its fill, colour, corners, size, position and layout";
    let text_rows = "holds a badge whose text is not plain words, or writes more than its colour, size and weight";
    let no_symbol = "holds a badge and no symbol (before iOS 26 the bar draws a badge only onto the item's symbol)";
    for (name, face, refusal) in [
        ("count", format!("{symbol}|{count}"), ""),
        ("dot", format!("{symbol}|{dot}"), ""),
        ("titled", format!("{symbol}|text \"Alerts\"|{count}"), ""),
        ("ink-on-box", format!("{symbol}|{box_ink}"), ""),
        ("at-a-corner", format!("{symbol}|{corner}"), ""),
        ("custom-count", format!("{symbol}|{box_ink}"), ""),
        ("custom-dot", format!("{symbol}|{corner}"), ""),
        ("badge-in-buttons-choice-gets-benefit", format!("{symbol}|if on|  {dot}"), ""),
        ("choice-inside-badge", format!("{symbol}|{chosen_count}"), ""),
        (
            "two-symbols",
            format!("{symbol}|image \"symbol:stop\"|{count}"),
            "holds more than one symbol and one text",
        ),
        (
            "two-badges",
            format!("{symbol}|{count}|{dot}"),
            "holds more than one badge",
        ),
        (
            "two-badges-with-choice",
            format!("{symbol}|{chosen_count}|{dot}"),
            "holds more than one badge",
        ),
        (
            "no-symbol",
            format!("text \"Alerts\"|{dot}"),
            no_symbol,
        ),
        (
            "no-symbol-with-choice",
            format!("text \"Alerts\"|{chosen_count}"),
            no_symbol,
        ),
        (
            "bordered",
            format!(
                "{symbol}|column background-color=\"red\" border=\"1px solid #000\"|  text \"3\""
            ),
            box_rows,
        ),
        (
            "bordered-with-choice",
            format!("{symbol}|{}", chosen_count.replacen("column", "column border=\"1px solid #000\"", 1)),
            box_rows,
        ),
        (
            "faded-count",
            format!("{symbol}|column background-color=\"red\"|  text \"3\" opacity=0.5"),
            text_rows,
        ),
        (
            "strong-count",
            format!("{symbol}|column background-color=\"red\"|  if on|    strong \"3\""),
            text_rows,
        ),
        (
            "blank-count",
            format!("{symbol}|column background-color=\"red\"|  text \" \""),
            "holds more than one symbol and one text",
        ),
        (
            "hidden-extra-child",
            format!(
                r#"{symbol}|column background-color="red"|  text "3"|  text "9" display="none""#
            ),
            "holds more than one symbol and one text",
        ),
        (
            "extra-child-with-computed-display",
            format!(
                r#"{symbol}|column background-color="red"|  text "3"|  text "9" display=(on ? "block" : "none")"#
            ),
            "holds more than one symbol and one text",
        ),
        (
            "custom-loop",
            format!(r#"{symbol}|column background-color="red"|  for n in ["3", "4"] key=n|    text n"#),
            "holds more than one symbol and one text",
        ),
        (
            "symbol-in-box",
            format!("{symbol}|column background-color=\"red\"|  image \"symbol:stop\""),
            "holds more than one symbol and one text",
        ),
        (
            "choice-of-symbols-in-box",
            format!("{symbol}|column background-color=\"red\"|  if on|    image \"symbol:stop\"|  else|    image \"symbol:info\""),
            "holds more than one symbol and one text",
        ),
        (
            "boxed",
            format!("row|  {symbol}|  {dot}"),
            "holds more than one symbol and one text",
        ),
    ] {
        let control = if name.starts_with("custom-") {
            "link href=\"/alerts\""
        } else {
            "button press=go"
        };
        let name = format!("item-badge-{name}");
        let header = format!(
            "{HEADING}|{control} aria-label=\"Alerts\"|{}",
            face.split('|')
                .map(|line| format!("  {line}"))
                .collect::<Vec<_>>()
                .join("|")
        );
        let (errors, warnings) = said(&name, &header);
        assert!(warnings.is_empty(), "{name}: {warnings:?}");
        assert_eq!(
            errors.len(),
            usize::from(!refusal.is_empty()),
            "{name}: {errors:?}"
        );
        assert!(
            errors
                .iter()
                .all(|e| e.starts_with(&format!("this button, whose face {refusal}"))),
            "{name}: {errors:?}"
        );
    }
}

/// The node types of the booted plan's nodes with `testId="item"`, and the
/// plan's `header-item-left-out` messages.
fn items_and_left_out((plan, warnings): contract::Warned) -> (Vec<NodeType>, Vec<String>) {
    let (plan, _) = plan.unwrap_or_else(|errors| panic!("{errors:?}"));
    let runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let items = kernel.find_by_test_id("item").into_iter();
    let kinds = items.map(|key| kernel.node_by_key(key).unwrap().node_type);
    let left_out = warnings
        .into_iter()
        .filter(|w| w.id == "header-item-left-out");
    (kinds.collect(), left_out.map(|w| w.message).collect())
}

const NO_FACE: &str = "a button without a supported toolbar face";

/// `HeaderMac.showable` shows every native button, and `ToolbarMac` draws a
/// native button's badge onto its symbol. A custom button with the same
/// children has a toolbar face only where `MacBarFace` draws one, as it does
/// a count whose text writes a font.
#[test]
fn the_mac_shows_a_native_buttons_badge_and_names_a_custom_button_it_cannot_show() {
    let symbol = "  image \"symbol:add\"";
    let dot = "  column background-color=\"red\"";
    let count = format!("{dot}|    text \"3\"");
    let button = "button press=go testId=\"item\"";
    let labelled = format!("{button} aria-label=\"Alerts\"");
    for (name, item, native, shown) in [
        ("count", format!("{labelled}|{symbol}|{count}"), true, true),
        ("dot", format!("{labelled}|{symbol}|{dot}"), true, true),
        (
            "titled-count",
            format!("{button}|  text \"Alerts\"|{symbol}|{count}"),
            true,
            true,
        ),
        (
            "filled-button",
            format!("{labelled} background-color=\"blue\"|{symbol}|{count}"),
            false,
            false,
        ),
        (
            "filled-button-with-a-font",
            format!("{labelled} background-color=\"blue\"|{symbol}|{count} font-size=11"),
            false,
            true,
        ),
        (
            "two-badges",
            format!("{labelled}|{symbol}|{count}|{dot}"),
            false,
            false,
        ),
        (
            "link",
            format!("link href=\"/alerts\" testId=\"item\" aria-label=\"Alerts\"|{symbol}|{count}"),
            false,
            false,
        ),
    ] {
        let header = indent_header(&format!("{HEADING}|{item}"), 12);
        let compiled = warned_header(
            &format!("mac-badge-{name}"),
            "\"macos\": {}",
            "",
            "",
            &header,
        );
        let (kinds, left_out) = items_and_left_out(compiled);
        assert_eq!(kinds == [NodeType::Control], native, "{name}: {kinds:?}");
        if shown {
            assert!(left_out.is_empty(), "{name}: {left_out:?}");
        } else {
            assert!(
                matches!(left_out.as_slice(), [message] if message.contains(NO_FACE)),
                "{name}: {left_out:?}"
            );
        }
    }
}

/// A slot's fill placed twice is one source site. Where lowering made one
/// placement native and the other custom (a button inside a `role="menu"`
/// box holds no badge), the Mac lint reads the button by its children, as it
/// does a custom one.
#[test]
fn the_mac_reads_a_slot_fill_lowered_two_ways_as_a_custom_button() {
    let dir =
        crate::scratch::Scratch::new(format!("exact2-header-mac-slot-{}", std::process::id()));
    let manifest = r#"{"app": {"id": "dev.test.bar", "name": "Bar"}, "host": {"macos": {}}}"#;
    std::fs::write(dir.join("app.json"), manifest).unwrap();
    let source = r#"routes nav
  home "/"
component App
  state more = false
  action go
    more = !more
  view
    main navigationKey=`${top(nav).id}`
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}`
          header
            text "Car" role="heading"
            Twice()
              button press=go aria-label="Alerts" testId="item"
                image "symbol:add"
                column background-color="red"
                  text "3"
          text "Body"
component Twice
  slot
  view
    children
    column role="menu"
      children
"#;
    std::fs::write(dir.join("app.contract"), source).unwrap();
    let compiled = contract::compile_path_all_warned(&dir.at("app.contract"), false);
    let (kinds, left_out) = items_and_left_out(compiled);
    assert_eq!(kinds, [NodeType::Control, NodeType::Pressable]);
    assert!(
        matches!(left_out.as_slice(), [message] if message.contains(NO_FACE)),
        "{left_out:?}"
    );
}

/// `HeaderTitle` and `Kernel::header_subtitle` read the subtitle in the
/// title's group alone: the pressable around the heading, else the outermost
/// box around it that holds no button, readout, search field or tablist, else
/// the header. A text after the heading outside that group is shown nowhere.
#[test]
fn a_text_outside_the_titles_group_is_no_subtitle() {
    let edit = "button press=go|    text \"Edit\"";
    let subtitle = "text \"On time\" testId=\"subtitle\"";
    for (name, parts, errors, warnings) in [
        (
            "after-the-box",
            format!("column|  {HEADING}|{subtitle}"),
            1,
            0,
        ),
        (
            "in-the-box",
            format!("column|  {HEADING}|  {subtitle}"),
            0,
            0,
        ),
        (
            "a-box-of-items-is-no-group",
            format!("row|  {HEADING}|  {edit}|text \"On time\""),
            0,
            0,
        ),
        (
            "item-inside-blockquote",
            format!("column|  {HEADING}|  blockquote|    button press=go|      text \"Edit\"|text \"On time\""),
            0,
            1,
        ),
        (
            "after-the-pressed-title",
            format!("row press=go|  {HEADING}|text \"On time\""),
            1,
            0,
        ),
        (
            "a-line-after-the-box",
            format!("column|  {HEADING}|row|  image \"symbol:add\"|  text \"Muted\""),
            2,
            0,
        ),
        (
            "a-line-kept-by-class-after-the-box",
            format!(r#"column|  {HEADING}|row class=Kept|  image "symbol:add"|  text "Add""#),
            0,
            0,
        ),
        (
            "computed-appearance-in-arm-after-the-box",
            format!(r#"column|  {HEADING}|if on|  text "Details" appearance=(on ? "none" : "auto")"#),
            0,
            0,
        ),
        (
            "hidden-run-after-the-box",
            format!(r#"column|  {HEADING}|text|  text "Details" display="none""#),
            0,
            0,
        ),
        (
            "kept-text-in-a-box-after-the-group",
            format!(r#"column|  {HEADING}|view|  text "Details" appearance="none""#),
            0,
            0,
        ),
        (
            "text-in-a-box-after-the-group",
            format!("column|  {HEADING}|view|  {subtitle}"),
            1,
            0,
        ),
        // Inside a box that holds the heading the bar hides it: a warning.
        // A kept search field takes no place, so the box's own field is the
        // bar's and the title's group is the box inside.
        (
            "beside-the-box-and-the-field-after-a-kept-one",
            format!(r#"input type="search" aria-label="Kept" appearance="none"|row|  column|    {HEADING}|  input type="search" aria-label="Search"|  text "On time""#),
            0,
            1,
        ),
        (
            "beside-the-box",
            format!("row|  column|    {HEADING}|  {edit}|  text \"On time\""),
            0,
            1,
        ),
        (
            "beside-the-box-with-tabs",
            format!(r#"row|  column|    {HEADING}|  row role="tablist"|    for label in ["All"] key=label|      button role="tab" press=go|        text label|      if on|        button role="tab" press=go|          text "Missed"|  {subtitle}"#),
            0,
            1,
        ),
        (
            "beside-the-box-with-class",
            format!(r#"row|  column|    {HEADING}|  button press=go class=Gone|    text "Edit"|  {subtitle}"#),
            0,
            0,
        ),
        (
            "class-without-display-or-appearance",
            format!("column|  {HEADING}|  text \"Tag\" class=AvatarBox|text \"On time\""),
            1,
            0,
        ),
        (
            "class-that-keeps-a-box",
            format!("column|  {HEADING}|  view class=Kept|text \"On time\""),
            0,
            0,
        ),
        (
            "class-that-hides-text-after-the-group",
            format!("column|  {HEADING}|text \"On time\" class=Gone"),
            0,
            0,
        ),
        (
            "class-that-hides-a-box-after-the-group",
            format!("column|  {HEADING}|view class=Gone|  text \"On time\""),
            0,
            0,
        ),
        (
            "class-that-hides-a-subtree",
            format!("row|  column|    {HEADING}|  column class=Gone|    button press=go|      text \"Edit\"|  text \"On time\""),
            0,
            0,
        ),
        (
            "after-a-box-with-a-chosen-subtitle",
            format!("column|  {HEADING}|  if on|    text \"Live\"|text \"On time\""),
            1,
            0,
        ),
        // An item that only some arm shows leaves the group unknown: the benefit.
        (
            "beside-the-box-and-a-chosen-item",
            format!("row|  column|    {HEADING}|  if on|    button press=go|      text \"Edit\"|  {subtitle}"),
            0,
            0,
        ),
        (
            "beside-the-box-an-item-and-a-chosen-item",
            format!("row|  column|    {HEADING}|  {edit}|  if on|    button press=go|      text \"More\"|  {subtitle}"),
            0,
            1,
        ),
        (
            "chosen-heading",
            format!("column|  if on|    {HEADING}|  else|    text \"Van\" role=\"heading\"|text \"On time\""),
            1,
            0,
        ),
        (
            "heading-inside-an-item",
            format!("button popovertarget=\"m\"|  if on|    text \"Menu\" role=\"heading\"|column|  {HEADING}|text \"On time\""),
            0,
            0,
        ),
        (
            "heading-in-a-component",
            "column|  CarHeading()|text \"On time\"".to_string(),
            1,
            0,
        ),
        (
            "avatar-outside-the-group",
            format!("row|  column width=32 height=32 background-color=\"red\"|    text \"AL\"|  column|    {HEADING}|  {edit}"),
            0,
            1,
        ),
        (
            "after-the-box-with-a-subtitle",
            format!("column|  {HEADING}|  text \"On time\"|text \"Platform 2\""),
            1,
            0,
        ),
        (
            "outermost-box",
            format!("row|  column|    {HEADING}|  {subtitle}"),
            0,
            0,
        ),
        (
            "computed-item",
            format!("row|  column|    {HEADING}|  button disabled=on|    text \"Edit\"|  {subtitle}"),
            0,
            0,
        ),
        (
            "hidden-item",
            format!("column|  {HEADING}|  row display=\"none\"|    button press=go|      text \"Edit\"|{subtitle}"),
            1,
            0,
        ),
        (
            "subtitle-in-arm-outside-box",
            format!("column|  {HEADING}|if on|  {subtitle}"),
            1,
            0,
        ),
    ] {
        let in_box = match name {
            "in-the-box" => Some(true),
            "after-the-box" => Some(false),
            _ => None,
        };
        let fixture = format!("title-group-{name}");
        let header = indent_header(&parts, 12);
        let (refused, warned) = compile_header(&fixture, IOS, &header);
        assert_eq!(refused.len(), errors, "{name}: {refused:?}");
        assert!(
            refused.iter().all(|e| e.starts_with("this ")
                && e.contains("has no place in the iOS navigation bar")),
            "{name}: {refused:?}"
        );
        assert_eq!(warned.len(), warnings, "{name}: {warned:?}");
        assert!(
            warned.iter().all(|(id, _)| id == "lower-header-unplaced"),
            "{name}: {warned:?}"
        );
        if errors == 1 {
            assert!(refused[0].starts_with("this text after the heading's box"), "{name}: {refused:?}");
        }
        if name == "a-line-after-the-box" {
            assert!(refused[0].starts_with("this `image`"), "{refused:?}");
            assert!(refused[1].starts_with("this text after the heading's box"), "{refused:?}");
        }
        if name == "item-inside-blockquote" {
            assert!(warned[0].1.starts_with("this `blockquote`"), "{warned:?}");
        }
        if name == "avatar-outside-the-group" {
            assert!(warned[0].1.starts_with("this box"), "{warned:?}");
        }
        if let Some(in_box) = in_box {
            let (result, _) = warned_header(
                &fixture,
                "\"web\": {}",
                "",
                " testId=\"header\"",
                &header,
            );
            let (plan, _) = result.unwrap_or_else(|errors| panic!("{name}: {errors:?}"));
            let runner = Runner::boot(
                plan,
                boxed(NoData),
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            let kernel = runner.kernel();
            let find = |id| kernel.node_by_key(kernel.find_by_test_id(id)[0]).unwrap();
            let route = find("header").parent.unwrap();
            let shape = kernel.header_shape(route, None, false, &|_| false).unwrap();
            assert_eq!(
                kernel.header_subtitle(&shape),
                if in_box { Some(find("subtitle").id) } else { None },
                "{name}"
            );
        }
    }
}

#[test]
fn a_nested_header_readout_is_apart_from_the_title() {
    let header = indent_header(
        &format!(
            r#"column|  {HEADING}|  header role="status" aria-label="Online" width=8 height=8 background-color="green"|text "On time""#
        ),
        12,
    );
    let (result, _) = warned_header("title-group-nested-header-readout", IOS, "", "", &header);
    let errors = result.err().unwrap_or_default();
    assert!(
        errors
            .iter()
            .all(|e| e.id != "lower-header-item" || !e.message.starts_with("this text")),
        "{errors:?}"
    );
}

/// UIKit's subtitle is a string and a readout holds nothing that presses, so a
/// text that follows a link or presses, itself or in a run, is neither's.
#[test]
fn a_text_that_presses_or_follows_a_link_is_no_subtitle_and_in_no_readout() {
    let readout = "row role=\"status\" aria-label=\"Offline\"";
    let hidden_link = "text \"Details\" href=\"/details\" display=\"none\"";
    let invisible_link = "text \"Details\" href=\"/details\" visibility=\"hidden\"";
    for (name, parts, refusal) in [
        (
            "subtitle-run-link",
            format!("{HEADING}|p|  text \"Details\" href=\"/details\""),
            "this text, which presses or follows a link,",
        ),
        (
            "subtitle-run-press",
            format!("{HEADING}|p|  text \"Details\" press=go"),
            "this text, which presses or follows a link,",
        ),
        (
            "subtitle-link",
            format!("{HEADING}|text \"Details\" href=\"/details\""),
            "this text, which presses or follows a link,",
        ),
        (
            "subtitle-markdown-link",
            format!(r#"{HEADING}|text "[Details](/details)" markup="markdown""#),
            "this text, which presses or follows a link,",
        ),
        (
            "subtitle-markdown-template-link",
            format!("{HEADING}|text `[Details](/details/${{on}})` markup=\"markdown\""),
            "this text, which presses or follows a link,",
        ),
        (
            "subtitle-markdown-plain",
            format!(r#"{HEADING}|text "**Bold** status" markup="markdown""#),
            "",
        ),
        (
            "subtitle-markdown-code-link",
            format!(r#"{HEADING}|text "`[Details](/details)`" markup="markdown""#),
            "",
        ),
        (
            "subtitle-plain-brackets",
            format!(r#"{HEADING}|text "[Details](/details)""#),
            "",
        ),
        (
            "subtitle-runs",
            format!("{HEADING}|p|  em \"On\"|  text \" time\""),
            "",
        ),
        (
            "subtitle-in-arm",
            format!("{HEADING}|if on|  p|    text \"Details\" href=\"/details\""),
            "this text, which presses or follows a link,",
        ),
        (
            "subtitle-empty-link",
            format!("{HEADING}|p|  text \"On time\" href=\"\""),
            "",
        ),
        (
            "subtitle-empty-computed-link",
            format!(r#"{HEADING}|p|  text "On time" href=(on ? "" : "")"#),
            "",
        ),
        (
            "subtitle-hidden-run-link",
            format!("{HEADING}|p|  text \"On time\"|  {hidden_link}"),
            "",
        ),
        (
            "subtitle-invisible-run-link",
            format!("{HEADING}|p|  text \"On time\"|  {invisible_link}"),
            "",
        ),
        (
            "subtitle-link-hidden-by-class",
            format!(r#"{HEADING}|text "Details" href="/details" class=Gone"#),
            "",
        ),
        (
            "subtitle-glyph-line-link",
            format!("{HEADING}|row|  image \"symbol:add\"|  text \"Muted\" href=\"/muted\""),
            "this text, which presses or follows a link,",
        ),
        (
            "subtitle-glyph-line-kept-link",
            format!(
                r#"{HEADING}|row|  image "symbol:add"|  text "Muted"|  text "Details" href="/details" appearance="none""#
            ),
            "",
        ),
        (
            "readout-run-link",
            format!("{HEADING}|{readout}|  p|    text \"Retry\" href=\"/retry\""),
            "a text that presses or follows a link in a readout",
        ),
        (
            "readout-run-press",
            format!("{HEADING}|{readout}|  p|    text \"Retry\" press=go"),
            "a text that presses or follows a link in a readout",
        ),
        (
            "readout-link",
            format!("{HEADING}|{readout}|  text \"Retry\" href=\"/retry\""),
            "a text that presses or follows a link in a readout",
        ),
        (
            "readout-kept-by-class",
            format!(r#"{HEADING}|row role="status" class=Kept|  text "Retry" href="/retry""#),
            "",
        ),
        (
            "readout-link-in-invisible-box",
            format!(
                r#"{HEADING}|row role="status"|  text "Offline"|  view visibility="hidden"|    text "Retry" href="/retry""#
            ),
            "",
        ),
        (
            "readout-itself-links",
            format!("{HEADING}|text \"Retry\" role=\"status\" href=\"/retry\""),
            "a text that presses or follows a link in a readout",
        ),
        (
            "readout-markdown-link",
            format!(r#"{HEADING}|{readout}|  text "[Retry](/retry)" markup="markdown""#),
            "a text that presses or follows a link in a readout",
        ),
        (
            "readout-itself-markdown-link",
            format!(r#"{HEADING}|text "[Retry](/retry)" role="status" markup="markdown""#),
            "a text that presses or follows a link in a readout",
        ),
        (
            "readout-hidden-run-link",
            format!("{HEADING}|{readout}|  p|    text \"Offline\"|    {hidden_link}"),
            "",
        ),
        (
            "readout-invisible-run-link",
            format!("{HEADING}|{readout}|  p|    text \"Offline\"|    {invisible_link}"),
            "",
        ),
        (
            "readout-runs",
            format!("{HEADING}|{readout}|  p|    em \"Off\"|    text \"line\""),
            "",
        ),
    ] {
        let name = format!("pressing-text-{name}");
        let (errors, warnings) = said(&name, &parts);
        assert!(warnings.is_empty(), "{name}: {warnings:?}");
        assert_eq!(
            errors.len(),
            usize::from(!refusal.is_empty()),
            "{name}: {errors:?}"
        );
        assert!(
            errors.iter().all(|e| e.starts_with(refusal)),
            "{name}: {errors:?}"
        );
    }
}

/// A glass row around the heading is still the title's box: the bar draws its
/// surface, the sized image before the heading and the heading. The compiler
/// admits it, and the iOS bridge projects the whole pill as the title view.
#[test]
fn a_glass_row_around_the_heading_is_the_bar() {
    let parts = r#"row press=go backgroundMaterial="glass" border-radius=22 height=44 padding="0 14px 0 6px" display="flex" flex-direction="row" align-items="center" gap=8|  image "symbol:sf/checkmark.seal.fill" width=32 height=32|  text "Studio" role="heading" aria-level=2"#;
    assert_eq!(said("glass-title-row", parts), (vec![], vec![]));
}

#[test]
fn mac_native_tab_with_badge_is_a_title_tab_and_non_button_disabled_role_is_not_an_item() {
    let mac = "\"macos\": {}";
    let native_badged = format!(
        "{HEADING}|row role=\"tablist\"|  button role=\"tab\" press=go testId=\"item\"|    text \"One\"|    column background-color=\"red\"|      text \"3\"|  button role=\"tab\" press=go|    text \"Two\""
    );
    let (kinds, left_out) = items_and_left_out(warned_header(
        "mac-native-badged-tab",
        mac,
        "",
        "",
        &indent_header(&native_badged, 12),
    ));
    assert_eq!(kinds, vec![NodeType::Control]);
    assert!(left_out.is_empty(), "{left_out:?}");

    let custom_badged = format!(
        "{HEADING}|row role=\"tablist\"|  button role=\"tab\" appearance=\"none\" press=go testId=\"item\"|    text \"One\"|    column background-color=\"red\"|      text \"3\"|  button role=\"tab\" press=go|    text \"Two\""
    );
    let (kinds, left_out) = items_and_left_out(warned_header(
        "mac-custom-badged-tab",
        mac,
        "",
        "",
        &indent_header(&custom_badged, 12),
    ));
    assert_eq!(kinds, vec![NodeType::Pressable]);
    assert!(
        left_out.iter().any(
            |m| m.contains("a tablist that is not two or more tabs each showing a title alone")
        ),
        "{left_out:?}"
    );

    let symbol_tab = format!(
        "{HEADING}|row role=\"tablist\"|  button role=\"tab\" press=go testId=\"item\"|    image \"symbol:add\"|    text \"One\"|  button role=\"tab\" press=go|    text \"Two\""
    );
    let (_, left_out) = items_and_left_out(warned_header(
        "mac-symbol-tab",
        mac,
        "",
        "",
        &indent_header(&symbol_tab, 12),
    ));
    assert!(
        left_out.iter().any(
            |m| m.contains("a tablist that is not two or more tabs each showing a title alone")
        ),
        "{left_out:?}"
    );

    let radio = format!(r#"{HEADING}|button role="radio" disabled=true|  text "Option""#);
    let (_, mac_warnings) = compile_header("mac-disabled-radio", mac, &indent_header(&radio, 12));
    assert!(
        mac_warnings
            .iter()
            .any(|(id, _)| id == "header-item-left-out"),
        "{mac_warnings:?}"
    );
    let (ios_errors, ios_warnings) =
        compile_header("ios-disabled-radio", IOS, &indent_header(&radio, 12));
    assert!(ios_errors.is_empty(), "{ios_errors:?}");
    assert!(
        ios_warnings
            .iter()
            .any(|(id, _)| id == "lower-header-unplaced"),
        "{ios_warnings:?}"
    );

    for (name, role) in [
        ("disabled-default-button", ""),
        ("disabled-explicit-button", " role=\"button\""),
    ] {
        let btn = format!("{HEADING}|button{role} disabled=true|  text \"Saved\"");
        let (errors, warnings) = compile_header(name, mac, &indent_header(&btn, 12));
        assert!(
            errors.is_empty() && warnings.is_empty(),
            "{name}: {errors:?} {warnings:?}"
        );
    }
}

#[test]
fn readout_choices_are_checked_as_if_each_arm_were_taken() {
    let compile_readout = |name: &str, body: &str| {
        let dir = crate::scratch::Scratch::new(format!(
            "exact-readout-choice-{name}-{}",
            std::process::id()
        ));
        std::fs::write(
            dir.join("app.json"),
            format!(
                r#"{{"app":{{"id":"test.readout.{name}","name":"Readout"}},"host":{{{IOS}}}}}"#
            ),
        )
        .unwrap();
        let src = format!(
            "routes nav
  home \"/\"
component App
  state on = true
  state opt: option<string> = some(\"x\")
  action go
    on = !on
  view
    main navigationKey=`${{top(nav).id}}`
      for e in stack(nav) key=e.id
        column navigationKey=`${{e.id}}`
          header
            text \"Home\" role=\"heading\"
            row role=\"status\"
{body}
          text \"Body\"
"
        );
        std::fs::write(dir.join("app.contract"), src).unwrap();
        contract::compile_path_all_warned(&dir.at("app.contract"), false)
            .0
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| (e.id, e.message))
            .collect::<Vec<_>>()
    };

    // Button, picture, link, and second progress inside `if` / `match` arms refuse with `lower-header-item`.
    for (name, body, needle) in [
        (
            "readout-if-button",
            "              if on\n                button press=go\n                  text \"Go\"",
            "a button",
        ),
        (
            "readout-match-button",
            "              match opt\n                case some(v)\n                  text v\n                case none\n                  button press=go\n                    text \"Retry\"",
            "a button",
        ),
        (
            "readout-if-picture",
            "              if on\n                image \"photo.png\"",
            "this `image`",
        ),
        (
            "readout-if-link-text",
            "              if on\n                text \"Open\" href=\"/next\"",
            "a text that presses or follows a link",
        ),
        (
            "readout-two-progress-with-if",
            "              progress\n              if on\n                progress",
            "a second `progress`",
        ),
        (
            "readout-two-progress-in-arm",
            "              if on\n                progress\n                progress",
            "a second `progress`",
        ),
    ] {
        let errors = compile_readout(name, body);
        assert!(
            errors
                .iter()
                .any(|(id, m)| id == "lower-header-item" && m.contains(needle)),
            "{name}: expected lower-header-item ({needle}), got {errors:?}"
        );
    }

    // One `progress` in each exclusive arm of `if`/`else` or `match` is allowed.
    for (name, body) in [
        (
            "readout-exclusive-progress",
            "              if on\n                progress\n              else\n                progress",
        ),
        (
            "readout-match-progress",
            "              match opt\n                case some(v)\n                  progress\n                  text v\n                case none\n                  progress",
        ),
        (
            "readout-if-symbol",
            "              if on\n                image \"symbol:star\"",
        ),
    ] {
        let errors = compile_readout(name, body);
        assert!(errors.is_empty(), "{name}: {errors:?}");
    }
}
