//! The top layer's reading of authored titles and confirmation rows.
use super::*;

#[test]
fn projected_rows_omit_hidden_face_children_and_keep_referenced_text() {
    let source = r#"component App
  view
    main direction="rtl"
      button id="row" appearance="none"
        text "Debug" visibility="hidden" direction="rtl"
        image "symbol:settings" visibility="collapse"
        text "Save" direction="ltr"
      button id="nested" appearance="none"
        box visibility="hidden"
          text "Hidden"
          text "Visible" visibility="visible"
      button id="hidden-row" appearance="none" visibility="hidden"
        text "Hidden row"
      button id="stacked" appearance="none" display="flex" flex-direction="column"
        text "Title"
        text "Debug" visibility="hidden"
        text "Subtitle" direction="ltr"
      text id="ref" visibility="hidden" "Saved boards"
      box id="section" role="group" aria-labelledby="ref"
      dialog id="confirm" role="alertdialog"
        text "Hidden line" visibility="hidden"
        text "Removed line" display="none"
        text "Visible title"
        text "Visible message" direction="ltr"
        button commandfor="confirm" command="close"
          text "OK"
"#;
    let (p, error) = crate::presenter::Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (300., 600.),
        1.,
        Default::default(),
        crate::presenter::PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let kernel = p.host.kernel();
    let node = |id| kernel.node_by_key(kernel.find_by_id(id)[0]).unwrap();
    for item in [row(kernel, &node("row"), false), p.menu_row(&node("row"))] {
        assert_eq!(item.title, "Save");
        assert_eq!(item.subtitle, None);
        assert_eq!(item.symbol, None);
        assert_eq!(item.direction, Direction::Ltr);
    }
    for (id, title) in [("nested", "Visible"), ("hidden-row", "Hidden row")] {
        let node = node(id);
        assert_eq!(row(kernel, &node, false).title, title);
        assert_eq!(p.menu_row(&node).title, title);
    }
    let stacked = p.menu_row(&node("stacked"));
    assert_eq!(stacked.title, "Title");
    assert_eq!(stacked.subtitle, Some(("Subtitle".into(), Direction::Ltr)));
    let Some(Plan::Alert { title, message, .. }) =
        alert(kernel, node("confirm").id, &|_| false, true)
    else {
        panic!("expected an alert");
    };
    assert_eq!(title.as_deref(), Some("Visible title"));
    assert_eq!(message.as_deref(), Some("Visible message"));
    assert!(text_of(&node("ref"), false).is_empty());
    assert_eq!(
        section_title(kernel, &node("section")).as_deref(),
        Some("Saved boards")
    );
}

#[test]
fn projected_title_direction_follows_its_text_or_its_own_label() {
    let source = r#"component App
  state blank = ""
  view
    main direction="rtl"
      button id="child" aria-label="Accessible label"
        text "Debug" display="none" direction="rtl"
        text "Visible title" direction="ltr"
      button id="hidden" appearance="none"
        text "Debug" display="none"
      button id="empty" aria-label="Fallback label" width=100 height=40
        text blank direction="ltr"
      button id="label" aria-label="Own label" direction="ltr" width=100 height=40
"#;
    let (p, error) = crate::presenter::Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (300., 600.),
        1.,
        std::path::PathBuf::new(),
        crate::presenter::PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let kernel = p.host.kernel();
    for (id, title, direction) in [
        ("child", "Visible title", Direction::Ltr),
        ("hidden", "", Direction::Rtl),
        ("empty", "Fallback label", Direction::Rtl),
        ("label", "Own label", Direction::Ltr),
    ] {
        let node = kernel.node_by_key(kernel.find_by_id(id)[0]).unwrap();
        let row = row(kernel, &node, false);
        assert_eq!(row.title, title, "{id}");
        assert_eq!(row.direction, direction, "{id}");
    }
}

/// The reader crosses the boxes the compiler groups an alert into
/// (`alertPart`) only when each holds what its part does: a `message` box of
/// texts, an `actions` box of buttons.
#[test]
fn the_reader_crosses_an_alerts_part_boxes_only_when_they_hold_their_parts() {
    use exact_kernel::{Kernel, NodeType, Op, PropId, PropValue};
    let set = |id, prop, value: &str| Op::SetProp {
        id,
        prop,
        value: PropValue::Str(value.into()),
    };
    let create = |id, node_type| Op::CreateView { id, node_type };
    // A dialog `d` (1) with `rows`, each a (id, type, alertPart, children);
    // 9 is the cancel, a button that closes it, with its word in 10
    let read = |rows: &[(u32, NodeType, Option<&str>, Vec<u32>)]| {
        let mut ops = vec![create(1, NodeType::View)];
        ops.extend([
            set(1, PropId::SemanticTag, "dialog"),
            set(1, PropId::Id, "d"),
            set(1, PropId::AccessibilityRole, "alertdialog"),
            set(1, PropId::AccessibilityLabel, "Couldn’t Save"),
            create(9, NodeType::Pressable),
            set(9, PropId::Commandfor, "d"),
            set(9, PropId::Command, "close"),
            create(10, NodeType::Text),
            set(10, PropId::Text, "OK"),
            Op::SetChildren {
                id: 9,
                children: vec![10],
            },
        ]);
        for (id, node_type, part, _) in rows {
            ops.push(create(*id, *node_type));
            if *node_type == NodeType::Text {
                ops.push(set(*id, PropId::Text, "The disk is full."));
            }
            if let Some(part) = part {
                ops.push(set(*id, PropId::AlertPart, part));
            }
        }
        for (id, _, _, children) in rows {
            if !children.is_empty() {
                ops.push(Op::SetChildren {
                    id: *id,
                    children: children.clone(),
                });
            }
        }
        let tops: Vec<u32> = rows
            .iter()
            .map(|r| r.0)
            .filter(|id| !rows.iter().any(|r| r.3.contains(id)))
            .collect();
        ops.extend([
            Op::SetChildren {
                id: 1,
                children: tops,
            },
            Op::AttachRoot { id: 1 },
        ]);
        let mut k = Kernel::with_monospace();
        k.apply(0, 1, &ops).unwrap();
        alert(&k, 1, &|_| false, true).map(|plan| match plan {
            Plan::Alert {
                title,
                message,
                rows,
                ..
            } => (
                title,
                message,
                rows.into_iter().map(|r| r.title).collect::<Vec<_>>(),
            ),
            Plan::Menu { .. } => unreachable!("an alertdialog is no menu"),
        })
    };
    use NodeType::{Pressable, Text, View};
    let alert = Some((
        Some("Couldn’t Save".into()),
        Some("The disk is full.".into()),
        vec!["OK".to_string()],
    ));
    // The compiler's boxes
    assert_eq!(
        read(&[
            (2, View, Some("message"), vec![3]),
            (3, Text, None, vec![]),
            (4, View, Some("actions"), vec![9])
        ]),
        alert
    );
    // Flat, as an author writes it
    assert!(
        read(&[(3, Text, None, vec![]), (4, View, None, vec![9])]).is_none(),
        "an unmarked box is a row of its own"
    );
    assert_eq!(
        read(&[(3, Text, None, vec![]), (9, Pressable, None, vec![])]),
        alert
    );
    // A button marked `message` is a button, not a box of its words
    assert_eq!(
        read(&[
            (3, Text, None, vec![]),
            (9, Pressable, Some("message"), vec![])
        ]),
        alert
    );
    // A message box holding a box, or an actions box holding a text, is no part
    assert_eq!(
        read(&[
            (2, View, Some("message"), vec![3, 5]),
            (3, Text, None, vec![]),
            (5, View, None, vec![]),
            (4, View, Some("actions"), vec![9])
        ]),
        None
    );
    assert_eq!(
        read(&[
            (3, Text, None, vec![]),
            (4, View, Some("actions"), vec![9, 6]),
            (6, Text, None, vec![])
        ]),
        None
    );
}

#[test]
fn an_alert_reads_an_image_in_its_message_or_a_buttons_title_as_its_label() {
    use exact_kernel::Op;
    use NodeType::{Image, Pressable, Text, View};

    let set = |id, prop, value: &str| Op::SetProp {
        id,
        prop,
        value: value.into(),
    };
    let create = |id, node_type| Op::CreateView { id, node_type };
    let children = |id, children: &[u32]| Op::SetChildren {
        id,
        children: children.to_vec(),
    };
    let mut ops = vec![
        create(1, View),
        set(1, PropId::SemanticTag, "dialog"),
        set(1, PropId::Id, "dialog"),
        set(1, PropId::AccessibilityRole, "alertdialog"),
        set(1, PropId::AccessibilityLabel, "Confirm"),
        create(3, Pressable),
        set(3, PropId::Commandfor, "dialog"),
        set(3, PropId::Command, "close"),
    ];
    for (paragraph, before, image, after) in [(2, 5, 6, 7), (4, 8, 9, 10)] {
        ops.extend([
            create(paragraph, Text),
            create(before, Text),
            set(before, PropId::Text, "One "),
            create(image, Image),
            create(after, Text),
            set(after, PropId::Text, " two"),
            children(paragraph, &[before, image, after]),
        ]);
    }
    ops.extend([
        children(3, &[4]),
        children(1, &[2, 3]),
        Op::AttachRoot { id: 1 },
    ]);
    let mut k = Kernel::with_monospace();
    k.apply(0, 1, &ops).unwrap();
    // The message, then each row's title.
    let read = |k: &Kernel| {
        let Some(Plan::Alert { message, rows, .. }) = alert(k, 1, &|_| false, true) else {
            panic!("expected an alert");
        };
        let titles: Vec<String> = rows.into_iter().map(|r| r.title).collect();
        (message.unwrap(), titles)
    };
    let words = |message: &str, title: &str| (message.to_owned(), vec![title.to_owned()]);
    assert_eq!(read(&k), words("One two", "One two"), "no label");
    let labels = [
        set(6, PropId::AccessibilityLabel, "star"),
        set(9, PropId::AccessibilityLabel, "moon"),
    ];
    k.apply(0, 2, &labels).unwrap();
    assert_eq!(read(&k), words("One star two", "One moon two"));
    let hidden = [6, 9].map(|id| Op::SetProp {
        id,
        prop: PropId::AccessibilityElementsHidden,
        value: true.into(),
    });
    k.apply(0, 3, &hidden).unwrap();
    assert_eq!(read(&k), words("One two", "One two"), "aria-hidden");
}

#[test]
fn menu_items_read_native_faces_and_stacked_custom_texts() {
    let source = r#"component App
  state picked = false
  action pick
    picked = true
  view
    main
      button id="dice" role="menuitemradio" aria-checked=true
        image "symbol:settings"
        text "Dice"
        text "Any dice, any rule"
      button id="stack" appearance="none" display="flex" flex-direction="column"
        text "First"
        text "Second" direction="rtl"
        text "Debug" display="none"
      button id="hidden-detail" appearance="none" display="flex" flex-direction="column"
        text "Dice"
        text "Debug" display="none"
      button id="decorative-label" appearance="none" aria-label="Choose Dice"
        text "Dice" aria-hidden=true
      button id="directed" appearance="none"
        text "ABC 123 (אב)" direction="rtl"
        text "Debug" display="none"
      button id="all-hidden" appearance="none" aria-label="Choose board" press=pick
        text "Dice" aria-hidden=true
        text "Current board" display="flex" aria-hidden=true
      button id="unlabelled" appearance="none" press=pick
        text "Dice" aria-hidden=true
        text "Current board" aria-hidden=true
      button id="rtl-inline" appearance="none" display="flex" flex-direction="row" direction="ltr" press=pick
        text "ABC 123 (אב)" direction="rtl"
        text "דה!" direction="rtl"
      button id="hidden-from-reader" appearance="none" press=pick
        text "Dice"
        text "Current board" aria-hidden=true
      button id="inline" appearance="none" display="flex" flex-direction="row"
        text "First"
        text "Second"
      button id="decorated" appearance="none" aria-label="Manage boards"
        column
          text "Boards"
        image "symbol:settings" aria-hidden=true
      button id="badge" appearance="none"
        text "First"
        text "Second" position="absolute"
"#;
    let (p, error) = crate::presenter::Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (300., 600.),
        1.,
        Default::default(),
        crate::presenter::PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let kernel = p.host.kernel();
    let dice = kernel.node_by_key(kernel.find_by_id("dice")[0]).unwrap();
    let dice = p.menu_row(&dice);
    assert_eq!(dice.title, "Dice");
    assert_eq!(dice.subtitle.as_ref().unwrap().0, "Any dice, any rule");
    assert_eq!(dice.menu_name(), "Dice, Any dice, any rule");
    assert_eq!(dice.symbol.as_deref(), Some("settings"));
    assert!(dice.checked);
    let read = |id| p.menu_row(&kernel.node_by_key(kernel.find_by_id(id)[0]).unwrap());
    let labelled = read("all-hidden");
    assert_eq!(labelled.title, "Dice");
    assert_eq!(labelled.subtitle.as_ref().unwrap().0, "Current board");
    assert_eq!(labelled.menu_name(), "Choose board");
    assert_eq!(read("unlabelled").menu_name(), "Dice, Current board");
    let rtl = read("rtl-inline");
    assert_eq!(rtl.title, "ABC 123 (אב) דה!");
    assert_eq!(rtl.direction, Direction::Rtl);
    let decorated = read("hidden-from-reader");
    assert_eq!(decorated.subtitle.as_ref().unwrap().0, "Current board");
    assert_eq!(decorated.menu_name(), "Dice");
    for (id, title, subtitle) in [
        (
            "stack",
            "First",
            Some(("Second".to_owned(), Direction::Rtl)),
        ),
        ("decorative-label", "Dice", None),
        ("directed", "ABC 123 (אב)", None),
        ("hidden-detail", "Dice", None),
        ("inline", "First Second", None),
        ("badge", "First Second", None),
        ("decorated", "Manage boards", None),
    ] {
        let node = kernel.node_by_key(kernel.find_by_id(id)[0]).unwrap();
        let row = p.menu_row(&node);
        if id == "directed" {
            assert_eq!(row.direction, Direction::Rtl);
        }
        assert_eq!(
            (row.title.as_str(), row.subtitle),
            (title, subtitle),
            "{id}"
        );
    }
}

#[test]
fn menu_rows_strip_markdown_syntax_whether_face_fits_or_not() {
    let source = r##"component App
  state n = 0
  action go
    n = n + 1
  view
    column width=300 height=200
      column id="menu" popover="auto" role="menu"
        button id="direct" appearance="none" press=go
          text "**Save**" markup="markdown"
        button id="wrapped" appearance="none" press=go
          row
            text "**Save**" markup="markdown"
"##;
    let (p, error) = crate::Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (300., 200.),
        1.,
        std::path::PathBuf::new(),
        crate::presenter::PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let kernel = p.host().kernel();
    for id in ["direct", "wrapped"] {
        let node = kernel.node_by_key(kernel.find_by_id(id)[0]).unwrap();
        assert_eq!(p.menu_row(&node).title, "Save", "{id}");
    }
}

#[test]
fn custom_menu_button_keeps_nested_column_text_before_direct_text() {
    let source = r#"component App
  state n = 0
  action go
    n = n + 1
  view
    column width=300 height=200
      column id="menu" popover="auto" role="menu"
        button id="mixed" appearance="none" press=go
          column
            text "First"
          text "Second"
        button id="reversed" appearance="none" press=go
          text "First"
          column
            text "Second"
"#;
    let (p, error) = crate::Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (300., 200.),
        1.,
        std::path::PathBuf::new(),
        crate::presenter::PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let kernel = p.host().kernel();
    for id in ["mixed", "reversed"] {
        let node = kernel.node_by_key(kernel.find_by_id(id)[0]).unwrap();
        let item = p.menu_row(&node);
        assert_eq!(item.title, "First Second", "{id}");
        assert_eq!(item.menu_name(), "First Second", "{id}");
    }
}
