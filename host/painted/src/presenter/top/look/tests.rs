use super::*;

fn assert_text_bounds(layout: &Layout) {
    let texts = layout.texts();
    let painted = layout.items.iter().filter_map(|item| match item {
        Item::Text(p, at, _, node, _) => Some((p, at, node)),
        _ => None,
    });
    for ((node, rect), (p, at, painted_node)) in texts.iter().zip(painted) {
        assert_eq!(node, painted_node);
        let glyphs: Vec<_> = p.layout_runs().flat_map(|r| r.glyphs).collect();
        let left = glyphs
            .iter()
            .map(|g| at.0 + g.x)
            .fold(f32::INFINITY, f32::min);
        let right = glyphs
            .iter()
            .map(|g| at.0 + g.x + g.w)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (rect.0 - left).abs() < 1.,
            "text starts at {left}, accessibility at {rect:?}"
        );
        assert!(
            (rect.0 + rect.2 - right).abs() < 1.,
            "text ends at {right}, accessibility at {rect:?}"
        );
    }
}

#[test]
fn alert_message_joins_adjacent_texts_with_the_same_direction() {
    let mut engine = crate::text::fixtures::engine();
    let inputs = Inputs {
        dark: false,
        direction: Direction::Rtl,
        contrast: None,
        font_scale: 1.,
        bold_text: false,
        window: (600., 800.),
        room: 800.,
    };
    for (message, directions, expected) in [
        (
            "This cannot be undone.\nReally.",
            vec![Direction::Ltr; 2],
            vec!["This cannot be undone. Really."],
        ),
        ("نعم\nلا", vec![Direction::Rtl; 2], vec!["نعم لا"]),
        (
            "First.\nSecond.\nنعم\nلا\nLast.",
            vec![
                Direction::Ltr,
                Direction::Ltr,
                Direction::Rtl,
                Direction::Rtl,
                Direction::Ltr,
            ],
            vec!["First. Second.", "نعم لا", "Last."],
        ),
    ] {
        let layout = alert(
            &mut engine,
            (Some("Title"), Some(message)),
            (Direction::Ltr, &directions),
            None,
            &[],
            1,
            &inputs,
        );
        let messages: Vec<_> = layout
            .items
            .iter()
            .skip(1)
            .filter_map(|item| match item {
                Item::Text(p, at, ..) => Some((p, at)),
                _ => None,
            })
            .collect();
        assert_eq!(messages.len(), expected.len(), "{message}");
        for ((p, _), expected) in messages.iter().zip(expected) {
            let runs: Vec<_> = p.layout_runs().collect();
            assert_eq!(runs.len(), 1, "short joined text fits one line");
            assert_eq!(runs[0].text, expected);
        }
        assert_eq!(
            layout.size.1,
            DIALOG_PADDING * 2.
                + HEADLINE_SMALL.1
                + DIALOG_TITLE_GAP
                + BODY_MEDIUM.1 * messages.len() as f32
                + DIALOG_TEXT_GAP
        );
    }
}

#[test]
fn rtl_surfaces_keep_each_projected_labels_direction() {
    let source = r#"component App
  state changed = false
  action change
    changed = !changed
  view
    main direction="rtl"
      dialog id="alert" role="alertdialog"
        text "An English title" direction="ltr"
        text "An English message" direction="ltr"
        text "رسالة أخرى"
        button press=change commandfor="alert" command="close"
          text "Beginning of a very long English action ending here" direction="ltr"
        button "بداية هذا النص العربي الطويل الذي يستمر حتى نهاية العبارة" press=change commandfor="alert" command="close"
        button "Cancel" commandfor="alert" command="close"
      column id="menu" popover="auto"
        column role="group" aria-label="Beginning of a very long English section ending here" direction="ltr"
          button direction="rtl" press=change
            text "Beginning of a very long English menu item ending here" direction="ltr"
        column role="group" aria-label="بداية هذا النص العربي الطويل الذي يستمر حتى نهاية العبارة"
          button "بداية هذا النص العربي الطويل الذي يستمر حتى نهاية العبارة" press=change
      select id="select"
        option "بداية هذا النص العربي الطويل الذي يستمر حتى نهاية العبارة" value="two"
        option "Beginning of a very long English option ending here" direction="ltr" value="one"
"#;
    let (p, error) = crate::presenter::Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (300., 600.),
        1.,
        std::path::PathBuf::new(),
        crate::presenter::PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let mut engine = TextEngine::from_font_files(
        &[std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/fixtures/fonts/assets"
        ))],
        "DejaVu Sans",
    );
    let inputs = Inputs {
        dark: false,
        direction: Direction::Rtl,
        contrast: None,
        font_scale: 1.,
        bold_text: false,
        window: (300., 600.),
        room: 600.,
    };
    let mut truncated = 0;
    let mut prose = 0;
    let mut rtl_truncated = 0;
    for name in ["alert", "menu", "select"] {
        let key = p.host.kernel().find_by_id(name)[0];
        let id = p.host.kernel().node_by_key(key).unwrap().id;
        let plan = if name == "select" {
            p.select_plan(id)
        } else {
            let mode = if name == "alert" {
                super::super::SurfaceOpen::Modal
            } else {
                super::super::SurfaceOpen::Popover
            };
            p.surface_plan(id, mode)
        }
        .unwrap();
        let layout = Layout::of(&mut engine, &plan, id, &inputs);
        assert_text_bounds(&layout);
        for item in &layout.items {
            let Item::Text(paragraph, _, _, _, _) = item else {
                continue;
            };
            for run in paragraph.layout_runs() {
                if run.text.starts_with("Beginning") {
                    assert!(!run.rtl, "{name}: authored LTR label");
                    assert!(
                        run.glyphs.iter().any(|g| g.start == 0 && g.end > 0),
                        "{name}: beginning kept"
                    );
                    let ellipsis = run
                        .glyphs
                        .iter()
                        .find(|g| g.start == g.end)
                        .expect("a long label is truncated");
                    assert!(
                        run.glyphs
                            .iter()
                            .filter(|g| g.start != g.end)
                            .all(|g| g.x < ellipsis.x),
                        "{name}: ellipsis at the end"
                    );
                    truncated += 1;
                } else if run.text.starts_with("بداية") {
                    assert!(run.rtl, "{name}: authored RTL label");
                    let first = run
                        .glyphs
                        .iter()
                        .find(|g| g.start == 0 && g.end > 0)
                        .expect("the first cluster survives truncation");
                    let ellipsis = run
                        .glyphs
                        .iter()
                        .find(|g| g.start == g.end)
                        .expect("a long RTL label is truncated");
                    assert!(
                        run.glyphs.iter().all(|g| g.x <= first.x),
                        "{name}: first cluster at the right"
                    );
                    assert!(
                        run.glyphs
                            .iter()
                            .filter(|g| g.start != g.end)
                            .all(|g| g.x > ellipsis.x),
                        "{name}: ellipsis at the left"
                    );
                    rtl_truncated += 1;
                } else if run.text.starts_with("An English") {
                    assert!(!run.rtl, "{name}: authored LTR prose");
                    prose += 1;
                }
            }
        }
    }
    assert_eq!(truncated, 4);
    assert_eq!(rtl_truncated, 4);
    assert_eq!(prose, 2);
}

#[test]
fn truncated_rtl_surface_labels_fit_their_content_boxes() {
    let mut engine = TextEngine::from_font_files(
        &[std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/fixtures/fonts/assets"
        ))],
        "DejaVu Sans",
    );
    let row = Row {
        node: 2,
        title: "بداية هذا النص العربي الطويل الذي يستمر حتى نهاية العبارة".into(),
        menu_label: None,
        subtitle: None,
        direction: Direction::Rtl,
        symbol: Some("checkmark".into()),
        symbol_direction: Direction::Rtl,
        destructive: false,
        enabled: true,
        cancel: true,
        checked: false,
        checkable: false,
        opens: None,
    };
    for font_scale in [1., 2.] {
        let inputs = Inputs {
            dark: false,
            direction: Direction::Rtl,
            contrast: None,
            font_scale,
            bold_text: false,
            window: (300., 600.),
            room: 600.,
        };
        let entries = [
            Entry::Header(row.title.clone(), 1, Direction::Rtl),
            Entry::Item(row.clone()),
        ];
        let menu = menu(&mut engine, &entries, None, &inputs, false);
        let alert = alert(
            &mut engine,
            (None, None),
            (Direction::Rtl, &[]),
            None,
            std::slice::from_ref(&row),
            0,
            &inputs,
        );
        for (layout, is_alert) in [(&menu, false), (&alert, true)] {
            for item in &layout.items {
                let Item::Text(p, at, _, node, _) = item else {
                    continue;
                };
                assert!(p
                    .layout_runs()
                    .flat_map(|r| r.glyphs)
                    .any(|g| g.start == g.end));
                let (left, _, width, _) = text_rect(p, *at);
                let (start, end) = if is_alert {
                    let (x, _, w, _) = layout.targets[0].rect;
                    assert!(
                            (left + width / 2. - (x + w / 2.)).abs() < 0.01,
                            "alert label must be centered at scale {font_scale}: {left}, {width}, {x}, {w}"
                        );
                    (x + BUTTON_PADDING, x + w - BUTTON_PADDING)
                } else {
                    let indent = if *node == 2 {
                        MENU_SYMBOL + MENU_INSET
                    } else {
                        0.
                    };
                    (MENU_INSET, layout.size.0 - MENU_INSET - indent)
                };
                assert!(left >= start - 0.01, "label starts inside its content box");
                assert!(
                    left + width <= end + 0.01,
                    "label ends inside its content box at scale {font_scale}: {} > {end}",
                    left + width
                );
            }
        }
    }
}

#[test]
fn rtl_select_menu_keeps_labels_and_symbols_at_its_widened_start() {
    let mut engine = crate::text::fixtures::engine();
    let entries = vec![
        Entry::Header("Pick".into(), 1, Direction::Rtl),
        Entry::Item(Row {
            node: 2,
            title: "One".into(),
            menu_label: None,
            subtitle: None,
            direction: exact_kernel::Direction::Ltr,
            symbol: None,
            symbol_direction: exact_kernel::Direction::Ltr,
            destructive: false,
            enabled: true,
            cancel: false,
            checked: true,
            checkable: true,
            opens: None,
        }),
        Entry::Separator,
    ];
    let inputs = Inputs {
        dark: false,
        direction: Direction::Rtl,
        contrast: None,
        font_scale: 1.,
        bold_text: false,
        window: (400., 800.),
        room: 800.,
    };
    let mut layout = menu(&mut engine, &entries, None, &inputs, false);
    assert!(layout.size.0 < 300.);
    layout.widen(300., true);
    for item in &layout.items {
        match item {
            Item::Symbol(_, rect, _, _) => assert_eq!(rect.0 + rect.2, 288.),
            Item::Text(p, at, _, node, _) => {
                let bounds = text_rect(p, *at);
                let end = if *node == 1 { 288. } else { 252. };
                assert!((bounds.0 + bounds.2 - end).abs() < 0.01);
            }
            Item::Rule(rect, _) => assert_eq!(rect.2, 300.),
        }
    }
    assert_eq!(layout.targets[0].rect.2, 300.);
    assert_text_bounds(&layout);
}

#[test]
fn rtl_alert_text_aligns_each_line_at_the_inline_start() {
    let mut engine = TextEngine::from_font_files(
        &[std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/fixtures/fonts/assets"
        ))],
        "DejaVu Sans",
    );
    let inputs = Inputs {
        dark: false,
        direction: Direction::Rtl,
        contrast: None,
        font_scale: 1.,
        bold_text: false,
        window: (400., 800.),
        room: 800.,
    };
    let layout = alert(
        &mut engine,
        (Some("عنوان"), Some("نعم\nلا")),
        (Direction::Rtl, &[Direction::Rtl, Direction::Rtl]),
        None,
        &[],
        1,
        &inputs,
    );
    assert_text_bounds(&layout);
    let end = layout.size.0 - DIALOG_PADDING;
    for item in &layout.items {
        if let Item::Text(p, at, ..) = item {
            for run in p.layout_runs() {
                let right = run.glyphs.iter().map(|g| g.x + g.w).fold(0., f32::max);
                assert!(
                    (at.0 + right - end).abs() < 1.,
                    "text ends at {}, expected {end}",
                    at.0 + right
                );
            }
        }
    }
}

#[test]
fn material_surface_paragraphs_measure_with_one_bold_text_step() {
    let row = Row {
        node: 2,
        title: "Action label".into(),
        menu_label: None,
        subtitle: None,
        direction: exact_kernel::Direction::Ltr,
        symbol: Some("calendar".into()),
        symbol_direction: exact_kernel::Direction::Ltr,
        destructive: false,
        enabled: true,
        cancel: true,
        checked: false,
        checkable: false,
        opens: None,
    };
    let alert = Plan::Alert {
        font_family: None,
        title: Some("Headline".into()),
        title_node: None,
        title_direction: Direction::Ltr,
        message: Some("Supporting text".into()),
        message_nodes: Vec::new(),
        message_directions: vec![Direction::Ltr],
        rows: vec![row.clone()],
        cancellable: true,
        outside: false,
    };
    let menu = Plan::Menu {
        entries: vec![
            Entry::Header("Section".into(), 1, Direction::Ltr),
            Entry::Item(row),
        ],
        surface: None,
    };
    let mut engine = crate::text::fixtures::engine();
    for bold_text in [false, true, false] {
        let inputs = Inputs {
            direction: Direction::Ltr,
            dark: false,
            contrast: None,
            font_scale: 1.,
            bold_text,
            window: (400., 800.),
            room: 704.,
        };
        for (plan, weights) in [
            (
                &alert,
                if bold_text {
                    vec![600, 600, 700]
                } else {
                    vec![400, 400, 500]
                },
            ),
            (
                &menu,
                if bold_text {
                    vec![700, 700]
                } else {
                    vec![500, 500]
                },
            ),
        ] {
            let layout = Layout::of(&mut engine, plan, 0, &inputs);
            let measured: Vec<_> = layout
                .items
                .iter()
                .filter_map(|item| {
                    let Item::Text(p, _, _, _, _) = item else {
                        return None;
                    };
                    Some(p.runs()[0].weight)
                })
                .collect();
            assert_eq!(measured, weights);
            if matches!(plan, Plan::Menu { .. }) {
                assert_eq!(layout.symbol_weight, if bold_text { 600 } else { 400 });
            }
        }
    }
}

#[test]
fn desktop_flyout_preserves_authored_symbol_direction() {
    let mut engine = crate::text::fixtures::engine();
    let make = |node, symbol: Option<&str>, symbol_direction, checked| Row {
        node,
        title: "Action".into(),
        menu_label: None,
        subtitle: None,
        direction: Direction::Rtl,
        symbol: symbol.map(String::from),
        symbol_direction,
        destructive: false,
        enabled: true,
        cancel: false,
        checked,
        checkable: checked,
        opens: None,
    };
    let entries = [
        Entry::Item(make(1, Some("back"), Direction::Rtl, false)),
        Entry::Item(make(2, Some("back"), Direction::Ltr, false)),
        Entry::Item(make(3, None, Direction::Rtl, true)),
    ];
    let inputs = Inputs {
        dark: false,
        direction: Direction::Rtl,
        contrast: None,
        font_scale: 1.,
        bold_text: false,
        window: (400., 600.),
        room: 600.,
    };
    let layout = menu(&mut engine, &entries, None, &inputs, true);
    let symbols: Vec<_> = layout
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Symbol(role, _, _, dir) => Some((role.as_str(), *dir)),
            _ => None,
        })
        .collect();
    assert_eq!(
        symbols,
        vec![
            ("back", Direction::Rtl),
            ("back", Direction::Ltr),
            ("checkmark", Direction::Ltr),
        ]
    );
}

#[test]
fn narrow_desktop_menu_clips_ellipsis_off_the_submenu_chevron() {
    let mut engine = crate::text::fixtures::engine();
    let row = Row {
        node: 1,
        title: "Long submenu item label".into(),
        menu_label: None,
        subtitle: None,
        direction: Direction::Ltr,
        symbol: Some("settings".into()),
        symbol_direction: Direction::Ltr,
        destructive: false,
        enabled: true,
        cancel: false,
        checked: false,
        checkable: false,
        opens: Some(super::super::shape::Opens {
            target: exact_kernel::NodeKey {
                index: 2,
                generation: 1,
            },
            menu: true,
        }),
    };
    let entries = [Entry::Item(row)];
    for window_w in [80., 106.] {
        let inputs = Inputs {
            dark: false,
            direction: Direction::Ltr,
            contrast: None,
            font_scale: 1.5,
            bold_text: false,
            window: (window_w, 300.),
            room: 300.,
        };
        let layout = menu(&mut engine, &entries, None, &inputs, true);
        let chevron_rect = layout
            .items
            .iter()
            .find_map(|item| match item {
                Item::Symbol(role, rect, _, _) if role == "forward-chevron" => Some(*rect),
                _ => None,
            })
            .expect("submenu chevron");
        let text_item = layout
            .items
            .iter()
            .find_map(|item| match item {
                Item::Text(_, _, _, 1, clip) => Some(*clip),
                _ => None,
            })
            .expect("label item");
        let clip = text_item.expect("narrow label must carry a clip rect");
        assert!(
            clip.2 == 0. || clip.0 + clip.2 <= chevron_rect.0 - 24. + 0.01,
            "window={window_w}: label clip {clip:?} must stay clear of chevron {chevron_rect:?}"
        );
        let texts = layout.texts();
        let rect = texts[0].1;
        assert!(
            rect.2 <= 0. || rect.0 + rect.2 <= chevron_rect.0 - 24. + 0.01,
            "window={window_w}: text rect {rect:?} must not cross chevron {chevron_rect:?}"
        );
        // Painting with a long label must match painting with an empty label on the chevron region.
        let paint = |layout: &Layout, engine: &mut TextEngine| {
            let mut raster = crate::raster::Raster::transparent();
            raster.begin(layout.size.0, layout.size.1, 1.);
            layout.paint(&mut raster, engine, Feedback::default());
            raster.finish().unwrap()
        };
        let mut blank_row = entries[0].clone();
        if let Entry::Item(r) = &mut blank_row {
            r.title.clear();
        }
        let blank = menu(&mut engine, &[blank_row], None, &inputs, true);
        let pixels = paint(&layout, &mut engine);
        let expected = paint(&blank, &mut engine);
        let x0 = (chevron_rect.0.floor() as u32).min(pixels.width());
        let x1 = ((chevron_rect.0 + chevron_rect.2).ceil() as u32).min(pixels.width());
        for y in (chevron_rect.1.floor() as u32)..((chevron_rect.1 + chevron_rect.3).ceil() as u32)
        {
            for x in x0..x1 {
                assert_eq!(
                    pixels.pixel(x, y).unwrap(),
                    expected.pixel(x, y).unwrap(),
                    "window={window_w}: ellipsis overlapped chevron at ({x},{y})"
                );
            }
        }
    }
}
