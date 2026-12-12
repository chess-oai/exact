use super::*;

/// A painted card opened from a projected bar or sheet-header button anchors to
/// that button instead of centring; tapping empty bar space, another bar button,
/// a bottom navigation tab, or a sheet-header button closes an open card, while
/// tapping the card's own bar invoker toggles it closed cleanly (#3179).
#[test]
fn bar_button_anchors_card_and_bar_or_sheet_header_taps_dismiss_open_card() {
    let source = r##"routes nav
  tab home "/"
    sheet "/sheet"
  tab other "/other"
component App
  state otherBarHits = 0
  state sheetBarHits = 0
  action pickTab(name: string)
    nav = select(nav, name)
  action openSheet
    nav = push(nav, "/sheet")
  action back
    nav = back(nav)
  action hitOther
    otherBarHits = otherBarHits + 1
  action hitSheetBar
    sheetBarHits = sheetBarHits + 1
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%" display="flex" flex-direction="column" background-color="#ffffff"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              if e.name == "home"
                column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column"
                  header display="flex" padding="8px 16px"
                    text "Home" role="heading" aria-level=1 flex=1
                    button "Card" id="bar-card" testId="bar-card" popovertarget="card"
                    button "Other" id="bar-other" testId="bar-other" press=hitOther
                  button "Open sheet" press=openSheet testId="open-sheet" width=140 height=44
              if e.name == "sheet"
                column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" position="absolute" inset=0 display="flex" flex-direction="column"
                  header display="flex" padding="8px 16px"
                    text "Sheet" role="heading" aria-level=1 flex=1
                    button "SheetCard" id="sheet-card-btn" testId="sheet-card-btn" popovertarget="sheet-card"
                    button "SheetAct" id="sheet-act-btn" testId="sheet-act-btn" press=hitSheetBar
                  text "Sheet body"
              if e.name == "other"
                column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column"
                  header display="flex" padding="8px 16px"
                    text "Other" role="heading" aria-level=1 flex=1
                  text "Other tab"
      row role="tablist"
        button "Home" role="tab" aria-selected=(nav.tab == "home") aria-controls="panel-home" press=pickTab("home") testId="tab-home"
        button "Other" role="tab" aria-selected=(nav.tab == "other") aria-controls="panel-other" press=pickTab("other") testId="tab-other"
      column id="card" testId="card" popover="auto" width=160 height=70 padding=12 background-color="#1f2937"
        text "Bar card" color="#ffffff"
      column id="sheet-card" testId="sheet-card" popover="auto" width=160 height=70 padding=12 background-color="#1f2937"
        text "Sheet card" color="#ffffff"
"##;
    let mut p = boot_windowed(source);
    assert_eq!(p.serve_bars(Box::new(NoopPainter)), None);
    p.set_window(Window {
        size: (360., 640.),
        ..Window::default()
    });
    p.frame();

    let bar_card = id(&p, "bar-card");
    let bar_other = id(&p, "bar-other");
    let tab_other = id(&p, "tab-other");
    let card = named(&p, "card");
    let anchor = p
        .bar_box(bar_card)
        .expect("bar-card is in projected top bar");

    // 1. Opening a card from a top-bar button anchors it below the button, not centred.
    tap(&mut p, "bar-card");
    assert_eq!(p.alert_root(), Some(card));
    let rect = p.rect_of(card).expect("card painted");
    let centred_y = (640. - rect.3) / 2.;
    assert!(
        (rect.1 - (anchor.1 + anchor.3)).abs() <= 8. && (rect.1 - centred_y).abs() > 100.,
        "card must anchor to bar button {anchor:?}, not centre ({centred_y}): {rect:?}"
    );

    // 2. Tapping empty space in the projected top bar closes the open card.
    p.bar_tool(bars::TOP, 0, (12., 12.), 1, 10.);
    p.bar_tool(bars::TOP, 1, (12., 12.), 1, 20.);
    p.run_commands(|| ());
    p.frame();
    assert!(p.alert_root().is_none(), "empty top-bar tap dismissed card");

    // 3. Tapping the card's own bar invoker button via bar_tool toggles it closed (not reopen).
    tap(&mut p, "bar-card");
    assert_eq!(p.alert_root(), Some(card));
    let (ax, ay) = (anchor.0 + anchor.2 / 2., anchor.1 + anchor.3 / 2.);
    p.bar_tool(bars::TOP, 0, (ax, ay), 1, 30.);
    assert_eq!(
        p.alert_root(),
        Some(card),
        "pointer down on card's own bar invoker keeps card open for toggle on up"
    );
    p.bar_tool(bars::TOP, 1, (ax, ay), 1, 40.);
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.alert_root().is_none(),
        "up on invoker toggled card closed"
    );

    // 4. Tapping another bar button closes the open card and activates that button.
    tap(&mut p, "bar-card");
    assert_eq!(p.alert_root(), Some(card));
    let other_box = p.bar_box(bar_other).unwrap();
    p.bar_tool(
        bars::TOP,
        0,
        (
            other_box.0 + other_box.2 / 2.,
            other_box.1 + other_box.3 / 2.,
        ),
        1,
        50.,
    );
    p.bar_tool(
        bars::TOP,
        1,
        (
            other_box.0 + other_box.2 / 2.,
            other_box.1 + other_box.3 / 2.,
        ),
        1,
        60.,
    );
    p.run_commands(|| ());
    p.frame();
    assert!(p.alert_root().is_none(), "other bar button closed card");
    assert_eq!(slot(&p, "otherBarHits"), Some(Value::Number(1.)));

    // 5. Agent `tap` on another bar button (`bar_tap`) and bottom tab also close the card.
    tap(&mut p, "bar-card");
    assert_eq!(p.alert_root(), Some(card));
    tap(&mut p, "bar-other");
    assert!(p.alert_root().is_none());
    assert_eq!(slot(&p, "otherBarHits"), Some(Value::Number(2.)));

    tap(&mut p, "bar-card");
    assert_eq!(p.alert_root(), Some(card));
    let tab_box = p.bar_box(tab_other).unwrap();
    let bottom_y = p.bars_json()["bottom"]["frame"]["y"].as_f64().unwrap() as f32;
    p.bar_tool(
        bars::BOTTOM,
        0,
        (
            tab_box.0 + tab_box.2 / 2.,
            tab_box.1 - bottom_y + tab_box.3 / 2.,
        ),
        1,
        70.,
    );
    p.bar_tool(
        bars::BOTTOM,
        1,
        (
            tab_box.0 + tab_box.2 / 2.,
            tab_box.1 - bottom_y + tab_box.3 / 2.,
        ),
        1,
        80.,
    );
    p.run_commands(|| ());
    p.frame();
    assert!(p.alert_root().is_none(), "bottom tab tap closed card");
    tap(&mut p, "tab-home");

    // 6. Modal sheet header: opening from sheet header button anchors to it,
    // tapping the invoker toggles it closed, and tapping another sheet header
    // button closes it and runs the action.
    tap(&mut p, "open-sheet");
    p.advance(1000.);
    p.frame();
    let sheet_card_btn = id(&p, "sheet-card-btn");
    let sheet_act_btn = id(&p, "sheet-act-btn");
    let sheet_card = named(&p, "sheet-card");
    let sheet_anchor = p.bar_box(sheet_card_btn).expect("sheet bar button");
    tap(&mut p, "sheet-card-btn");
    assert_eq!(p.alert_root(), Some(sheet_card));
    let srect = p.rect_of(sheet_card).expect("sheet card painted");
    assert!(
        (srect.1 - (sheet_anchor.1 + sheet_anchor.3)).abs() <= 8.,
        "sheet card must anchor to sheet header button {sheet_anchor:?}: {srect:?}"
    );
    // Pointer tap on sheet header's own invoker toggles the card closed cleanly.
    let (sx, sy) = (
        sheet_anchor.0 + sheet_anchor.2 / 2.,
        sheet_anchor.1 + sheet_anchor.3 / 2.,
    );
    p.pointer_down(sx, sy, 1100.).unwrap();
    assert_eq!(
        p.alert_root(),
        Some(sheet_card),
        "down on sheet invoker keeps card"
    );
    p.pointer_up(sx, sy, 1110.).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.alert_root().is_none(),
        "up on sheet invoker toggled closed"
    );

    // Pointer tap on another sheet header button closes the card and runs its action.
    tap(&mut p, "sheet-card-btn");
    assert_eq!(p.alert_root(), Some(sheet_card));
    let act_box = p.bar_box(sheet_act_btn).unwrap();
    p.pointer_down(
        act_box.0 + act_box.2 / 2.,
        act_box.1 + act_box.3 / 2.,
        1120.,
    )
    .unwrap();
    p.pointer_up(
        act_box.0 + act_box.2 / 2.,
        act_box.1 + act_box.3 / 2.,
        1130.,
    )
    .unwrap();
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.alert_root().is_none(),
        "other sheet header button closed card"
    );
    assert_eq!(slot(&p, "sheetBarHits"), Some(Value::Number(1.)));

    // Agent `tap` on another sheet header button (`bar_tap`) also closes the card.
    tap(&mut p, "sheet-card-btn");
    assert_eq!(p.alert_root(), Some(sheet_card));
    tap(&mut p, "sheet-act-btn");
    assert!(p.alert_root().is_none());
    assert_eq!(slot(&p, "sheetBarHits"), Some(Value::Number(2.)));
}

/// Tapping a hosted Android text field or hosted native module outside an open
/// `popover="auto"` card closes the card, while interacting with a hosted field
/// or module inside the card keeps it open (#3179).
#[test]
fn hosted_field_and_hosted_module_taps_dismiss_open_card_outside_only() {
    struct FixedMetrics;
    impl crate::fields::FieldMetrics for FixedMetrics {
        fn measure(
            &self,
            face: &crate::fields::FieldFace,
            text: &str,
            width: Option<f32>,
        ) -> [f32; 3] {
            [
                width.unwrap_or((text.chars().count() as f32 * face.size / 2.).max(80.)),
                face.size * 1.25,
                face.size,
            ]
        }
    }
    let metrics: &'static FixedMetrics = Box::leak(Box::new(FixedMetrics));
    let _guard = crate::fields::host_here(metrics, 1.0);

    let source = r##"component App
  state picked = ""
  action openCard
    showPopover("card")
  action choose(v: string)
    picked = v
  view
    column width=360 height=640 padding=16 gap=12 background-color="#ffffff"
      button "Open" press=openCard testId="open" width=120 height=36
      input testId="outside-field" width=200 height=36
      native-menu testId="outside-mod" change=choose width=140 height=36
      native-menu testId="quiet-mod" width=140 height=36
      column id="card" testId="card" popover="auto" position="absolute" left=24 top=260 width=240 padding=12 gap=8 background-color="#1f2937"
        input testId="inside-field" width=200 height=36
        native-menu testId="inside-mod" change=choose width=140 height=36
"##;
    let mut p = boot_windowed(source);
    let _ = p.reader_fields(1.0);
    let card = named(&p, "card");
    let out_field = id(&p, "outside-field");
    let in_field = id(&p, "inside-field");
    let out_mod = id(&p, "outside-mod");
    let quiet_mod = id(&p, "quiet-mod");
    let in_mod = id(&p, "inside-mod");
    let out_key = p.host.kernel().node(out_mod).unwrap().key;
    let quiet_key = p.host.kernel().node(quiet_mod).unwrap().key;
    let in_key = p.host.kernel().node(in_mod).unwrap().key;
    let session = p.brush.native_session;

    // 1. Hosted field inside card keeps card open; outside field closes it.
    tap(&mut p, "open");
    let _ = p.reader_fields(1.0);
    assert_eq!(p.alert_root(), Some(card));
    p.reader_field_input(in_field, 0, 1);
    p.reader_field_focused(in_field, 0, true, 10.);
    p.run_commands(|| ());
    p.frame();
    assert_eq!(
        p.alert_root(),
        Some(card),
        "field inside card keeps card open"
    );

    p.reader_field_input(out_field, 0, 1);
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.alert_root().is_none(),
        "pointer down on outside hosted field closes card"
    );

    tap(&mut p, "open");
    assert_eq!(p.alert_root(), Some(card));
    p.reader_field_focused(out_field, 0, true, 20.);
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.alert_root().is_none(),
        "focusing outside hosted field closes card"
    );

    // 2. Hosted module inside card keeps card open; outside module (handled or
    // unhandled press) closes it.
    tap(&mut p, "open");
    assert_eq!(p.alert_root(), Some(card));
    assert!(p.reader_module_event(in_mod, in_key, session, "change", "inside".into(), 30.));
    p.run_commands(|| ());
    p.frame();
    assert_eq!(
        p.alert_root(),
        Some(card),
        "module inside card keeps card open"
    );
    assert_eq!(slot(&p, "picked"), Some(Value::str("inside")));

    assert!(p.reader_module_event(out_mod, out_key, session, "change", "outside".into(), 40.));
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.alert_root().is_none(),
        "outside hosted module event closes card"
    );
    assert_eq!(slot(&p, "picked"), Some(Value::str("outside")));

    tap(&mut p, "open");
    assert_eq!(p.alert_root(), Some(card));
    assert!(p.reader_module_event(quiet_mod, quiet_key, session, "press", String::new(), 50.));
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.alert_root().is_none(),
        "unhandled press on outside hosted module still closes card"
    );
}

/// Opening a painted `popover="auto"` from inside a painted modal dialog keeps
/// the modal dialog open on both windowed (Android) and desktop overlay hosts,
/// leaves the descendant popover interactive, light-dismisses only the popover,
/// and restores focus into the modal on close (#3179).
#[test]
fn popover_opened_from_inside_painted_modal_stays_interactive_above_modal() {
    let source = r##"component App
  state cardHits = 0
  state modalHits = 0
  state pageHits = 0
  action askModal
    showModal("dlg")
  action hitCard
    cardHits = cardHits + 1
  action hitModal
    modalHits = modalHits + 1
  action hitPage
    pageHits = pageHits + 1
  view
    column width=360 height=640 padding=16 gap=12 background-color="#ffffff"
      button "Open modal" press=askModal testId="ask" width=140 height=36
      button "Page" press=hitPage testId="page-btn" width=140 height=36
      dialog id="dlg" testId="dlg" background-color="#fff4f4" padding=16 width=280 gap=10
        button "Open card" id="open-card" testId="open-card" popovertarget="in-card" width=160 height=36
        button "Open card 2" id="open-card2" testId="open-card2" popovertarget="in-card2" width=160 height=36
        button "Modal act" testId="modal-act" press=hitModal width=160 height=36
        column id="in-card" testId="in-card" popover="auto" position="absolute" left=30 top=360 width=220 padding=12 background-color="#1f2937"
          row
            button "Card act" testId="card-act" autofocus=true press=hitCard width=140 height=36
        column id="in-card2" testId="in-card2" popover="auto" position="absolute" left=30 top=440 width=220 padding=12 background-color="#374151"
          row
            button "Card 2 act" testId="card2-act" autofocus=true press=hitCard width=140 height=36
"##;
    let plan = crate::test_plan(source);
    for overlays in [false, true] {
        let (mut p, error) = Presenter::boot_with(
            &plan,
            (),
            (360., 640.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        if overlays {
            p.serve_overlays();
        } else {
            p.serve_windows(Box::new(NoopPainter));
        }
        p.frame();

        let dlg = named(&p, "dlg");
        let in_card = named(&p, "in-card");
        let in_card2 = named(&p, "in-card2");
        let open_card = id(&p, "open-card");
        let card_act = id(&p, "card-act");
        let card2_act = id(&p, "card2-act");

        tap(&mut p, "ask");
        assert_eq!(p.alert_roots(), vec![dlg]);
        assert!(p.alert_inert());

        // Open descendant card from inside painted modal: modal stays open and
        // descendant card is live and takes autofocus.
        tap(&mut p, "open-card");
        assert_eq!(p.alert_roots(), vec![dlg, in_card], "overlays={overlays}");
        assert_eq!(p.alert_root(), Some(dlg));
        assert!(
            !p.top_inert(card_act),
            "descendant card inside modal is live"
        );
        assert_eq!(p.focus(), Some(card_act));

        // Clicking inside descendant card activates its button and keeps both open.
        click(&mut p, "card-act", 10.);
        assert_eq!(slot(&p, "cardHits"), Some(Value::Number(1.)));
        assert_eq!(p.alert_roots(), vec![dlg, in_card]);

        // Programmatically opening a second card inside the modal replaces the
        // first card without light-dismissing first, keeps the modal open, and
        // carries the first card's focus return target (`open_card`).
        show_popover(&mut p, "in-card2");
        assert_eq!(p.alert_roots(), vec![dlg, in_card2]);
        assert_eq!(p.focus(), Some(card2_act));

        // Escape closes only the card and restores focus into the modal dialog.
        p.key_down("Escape", 200.);
        p.run_commands(|| ());
        p.frame();
        assert_eq!(p.alert_roots(), vec![dlg]);
        assert_eq!(p.focus(), Some(open_card));

        // Clicking another button inside the modal dismisses the card, keeps
        // the modal open, and runs that modal button's press.
        tap(&mut p, "open-card");
        assert_eq!(p.alert_roots(), vec![dlg, in_card]);
        click(&mut p, "modal-act", 300.);
        assert_eq!(p.alert_roots(), vec![dlg]);
        assert_eq!(slot(&p, "modalHits"), Some(Value::Number(1.)));

        // Clicking the backdrop outside the modal dismisses the card, keeps the
        // modal open, and blocks the page button underneath.
        tap(&mut p, "open-card");
        assert_eq!(p.alert_roots(), vec![dlg, in_card]);
        p.pointer_down(10., 10., 400.).unwrap();
        p.pointer_up(10., 10., 410.).unwrap();
        p.run_commands(|| ());
        p.frame();
        assert_eq!(p.alert_roots(), vec![dlg]);
        assert_eq!(slot(&p, "pageHits"), Some(Value::Number(0.)));
    }
}

/// Authored CSS insets on an in-page popover flip to the start/upper side of
/// the point when overflowing (not clamping `left=300 width=100` to 260 in a
/// 360 px window), clamp only when neither side fits, and honour CSS
/// `viewport_origin` for `position-try-fallbacks="none"`, `right`, `bottom`,
/// and RTL logical inline insets (#3179).
#[test]
fn authored_insets_flip_or_place_at_css_origin_on_in_page_popover() {
    let source = r##"component App
  action open(which: string)
    showPopover(which)
  view
    main width="100%" height="100%" background-color="#ffffff"
      column id="flip-x" testId="flip-x" popover="auto" margin=0 left=300 top=40 width=100 height=60 background-color="#1f2937"
        text "Flip X" color="#ffffff"
      column id="flip-both" testId="flip-both" popover="auto" margin=0 left=300 top=600 width=100 height=60 background-color="#1f2937"
        text "Flip both" color="#ffffff"
      column id="clamp-x" testId="clamp-x" popover="auto" margin=0 left=150 top=40 width=250 height=60 background-color="#1f2937"
        text "Clamp X" color="#ffffff"
      column id="no-flip" testId="no-flip" popover="auto" margin=0 left=300 top=40 width=100 height=60 position-try-fallbacks="none" background-color="#1f2937"
        text "Unclamped" color="#ffffff"
      column id="corner" testId="corner" popover="auto" margin=0 right=24 bottom=18 width=100 height=60 background-color="#1f2937"
        text "Corner" color="#ffffff"
      column id="rtl-inset" testId="rtl-inset" popover="auto" direction="rtl" margin=0 inset-inline-start=40 top=40 width=100 height=60 background-color="#1f2937"
        text "RTL" color="#ffffff"
"##;
    let mut p = boot_windowed(source);
    let check = |p: &mut Presenter<()>, name: &str, want: (f32, f32)| {
        show_popover(p, name);
        let r = p.rect_of(id(p, name)).expect("popover painted");
        assert!(
            (r.0 - want.0).abs() <= 0.01 && (r.1 - want.1).abs() <= 0.01,
            "{name}: got {r:?}, want origin {want:?}"
        );
        hide_popover(p, name);
    };

    check(&mut p, "flip-x", (200., 40.));
    check(&mut p, "flip-both", (200., 540.));
    check(&mut p, "clamp-x", (110., 40.));
    check(&mut p, "no-flip", (300., 40.));
    check(&mut p, "corner", (236., 562.));
    check(&mut p, "rtl-inset", (220., 40.));
}
