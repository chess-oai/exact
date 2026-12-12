//! Neutral painted select menu edge cases and display-frame acknowledgment checks.
use super::*;

pub(super) fn painted_menu_edge_cases() {
    // Mouse release chooses the enabled row under the release point: Alpha->Beta and outside->Beta.
    let mut p = boot_presenter(&holder_plan(true), "neutral", (360., 400.));
    let holder = open_holder(&mut p, "neutral", true);
    let select = named(&p, "pick");
    open_list(&mut p, select, "neutral");
    let menu = p.menu_paint().unwrap();
    let (ax, ay) = (
        menu.rect.0 + menu.rect.2 / 2.,
        menu.rect.1 + crate::paint::control::MENU_PAD + 0.5 * menu.row,
    );
    let (bx, by) = painted_beta(&p);
    let now = p.host.now();
    p.pointer_down(ax, ay, now).unwrap();
    p.pointer_move(bx, by, now + 1.).unwrap();
    p.pointer_up(bx, by, now + 2.).unwrap();
    settle(&mut p);
    assert!(
        p.menu.is_none() && slot(&p, "value") == "b" && slot(&p, "events") == "input:b change:b "
    );
    assert!(p.alert_mode(holder) == Some(true) && p.focus() == Some(select));
    // Reopen and press outside the list, releasing on Beta (mouse): release point chooses Beta.
    let mut p = boot_presenter(&holder_plan(true), "neutral", (360., 400.));
    let holder = open_holder(&mut p, "neutral", true);
    let select = named(&p, "pick");
    open_list(&mut p, select, "neutral");
    let (x, y) = painted_beta(&p);
    let now = p.host.now();
    p.pointer_down(10., 340., now).unwrap();
    p.pointer_move(x, y, now + 1.).unwrap();
    p.pointer_up(x, y, now + 2.).unwrap();
    settle(&mut p);
    assert!(
        p.menu.is_none() && slot(&p, "value") == "b" && slot(&p, "events") == "input:b change:b "
    );
    assert!(p.alert_mode(holder) == Some(true) && p.focus() == Some(select));
    // Touch crossing the Alpha->Beta row boundary within slop chooses Beta; outside-down drag past slop cancels.
    let mut p = boot_presenter(&holder_plan(true), "neutral", (360., 400.));
    let holder = open_holder(&mut p, "neutral", true);
    let select = named(&p, "pick");
    open_list(&mut p, select, "neutral");
    p.set_pointer_kind(PointerKind::Touch);
    let menu = p.menu_paint().unwrap();
    let boundary = menu.rect.1 + crate::paint::control::MENU_PAD + menu.row;
    let tx = menu.rect.0 + menu.rect.2 / 2.;
    let now = p.host.now();
    p.pointer_down(10., 340., now).unwrap();
    p.pointer_move(tx, boundary + 2., now + 1.).unwrap();
    p.pointer_up(tx, boundary + 2., now + 2.).unwrap();
    settle(&mut p);
    assert!(p.menu == Some(select) && slot(&p, "value") == "a" && slot(&p, "events").is_empty());
    let now = p.host.now();
    p.pointer_down(tx, boundary - 1.5, now).unwrap();
    p.pointer_move(tx, boundary + 1.5, now + 1.).unwrap();
    p.pointer_up(tx, boundary + 1.5, now + 2.).unwrap();
    settle(&mut p);
    assert!(
        p.menu.is_none() && slot(&p, "value") == "b" && slot(&p, "events") == "input:b change:b "
    );
    assert!(p.alert_mode(holder) == Some(true) && p.focus() == Some(select));

    // Addressed `tap_at` inside an ancestor hits the painted Beta row and refuses out-of-bounds.
    let behind_src =
        holder_source(true).replace("    column width", "    column testId=\"behind\" width");
    let mut p = boot_presenter(&crate::test_plan(&behind_src), "neutral", (360., 400.));
    let holder = open_holder(&mut p, "neutral", true);
    let select = named(&p, "pick");
    open_list(&mut p, select, "neutral");
    let behind = named(&p, "behind");
    let (left, top, ..) = p.box_of(behind).unwrap().rect;
    let (x, y) = painted_beta(&p);
    p.tap_at(behind, Some((x - left, y - top))).unwrap();
    settle(&mut p);
    assert_eq!(slot(&p, "events"), "input:b change:b ");
    assert!(p.alert_mode(holder) == Some(true) && p.focus() == Some(select));
    open_list(&mut p, select, "neutral");
    assert!(p.tap_at(behind, Some((-1., 0.))).is_err() && p.menu == Some(select));

    // Mouse Back over a neutral option does not deliver `pointerup` to the dialog underneath.
    let aux_src = holder_source(true)
        .replace(
            "  view\n",
            "  action pointerUp(e: PointerEvent)\n    if e.button == 3\n      events = \"pointerup\"\n      preventDefault()\n  view\n",
        )
        .replace(
            "dialog close=closed",
            "dialog close=closed pointerup=pointerUp height=160",
        );
    let mut p = boot_presenter(&crate::test_plan(&aux_src), "neutral", (360., 400.));
    let holder = open_holder(&mut p, "neutral", true);
    let select = named(&p, "pick");
    open_list(&mut p, select, "neutral");
    let (x, y) = painted_beta(&p);
    let now = p.host.now();
    p.pointer_aux(8, true, x, y, now);
    p.pointer_aux(8, false, x, y, now + 1.);
    settle(&mut p);
    assert!(p.menu.is_none() && slot(&p, "events").is_empty());
    assert!(p.alert_mode(holder) == Some(true) && p.focus() == Some(select));

    // Unmounting a neutral dialog retires `self.menu` at commit.
    let unmount_base = holder_source(true)
        .replace("  state value", "  state mounted = true\n  state value")
        .replace("    close(\"holder\")", "    mounted = false");
    let (page, dlg) = unmount_base.split_once("      dialog").unwrap();
    let indented = dlg
        .lines()
        .skip(1)
        .map(|l| format!("  {l}\n"))
        .collect::<String>();
    let unmount_src = format!(
        "{page}      if mounted\n        dialog{}\n{indented}",
        dlg.lines().next().unwrap()
    );
    let mut p = boot_presenter(&crate::test_plan(&unmount_src), "neutral", (360., 400.));
    let holder = open_holder(&mut p, "neutral", true);
    let (pick, outside) = (named(&p, "pick"), named(&p, "outside"));
    open_list(&mut p, pick, "neutral");
    dispatch_press(&mut p, "shut");
    assert!(p.alert_mode(holder).is_none() && p.menu.is_none());
    open_list(&mut p, outside, "neutral");

    // 60-row neutral list requires reveal before tap, refuses disabled, and scrolls back.
    let mut options = String::new();
    for i in 0..60 {
        let dis = if i == 58 { " disabled=true" } else { "" };
        options.push_str(&format!(
            "          option \"Option {i}\" value=\"v{i}\"{dis}\n"
        ));
    }
    let long_src = holder_source(true)
        .replace("state value = \"a\"", "state value = \"v0\"")
        .replace(
            "          option \"Alpha\" value=\"a\"\n          option \"Beta\" value=\"b\"\n",
            &options,
        );
    let mut p = boot_presenter(&crate::test_plan(&long_src), "neutral", (360., 400.));
    let holder = open_holder(&mut p, "neutral", true);
    let select = named(&p, "pick");
    open_list(&mut p, select, "neutral");
    let choices = p.host.kernel().select_choices(select);
    let (opt0, opt58, opt59) = (choices[0].view, choices[58].view, choices[59].view);
    assert!(p.tap(opt59).is_err());
    let rev = json(p.reveal(opt59));
    assert!(rev["revealed"] == opt59 && rev["scrolled"] == true);
    assert!(p.menu_paint().unwrap().offset > 0.);
    assert_eq!(json(p.reveal(opt59))["scrolled"], false);
    assert!(p.tap(opt0).is_err() && p.tap(opt58).unwrap_err().contains("disabled"));
    p.tap(opt59).unwrap();
    settle(&mut p);
    assert!(p.menu.is_none() && p.alert_mode(holder) == Some(true) && p.focus() == Some(select));
    assert_eq!(slot(&p, "events"), "input:v59 change:v59 ");
    open_list(&mut p, select, "neutral");
    assert!(p.tap(opt0).is_err());
    assert_eq!(json(p.reveal(opt0))["scrolled"], true);
    p.tap(opt0).unwrap();
    settle(&mut p);
    assert_eq!(slot(&p, "value"), "v0");

    // Covered outside button and target covered by painted menu stay refused without closing.
    let cov_src = holder_source(true)
        .replace(
            "  action hide\n    close(\"holder\")\n",
            "  action hide\n    close(\"holder\")\n  action hitUnder\n    events = `${events}under `\n  action hitCover\n    events = `${events}cover `\n",
        )
        .replace(
            "      button \"Shut\" press=hide testId=\"shut\"",
            "      button \"Shut\" press=hide testId=\"shut\"\n      box position=\"relative\" margin-left=220 margin-top=200 width=100 height=32\n        button \"Under\" press=hitUnder testId=\"under\" position=\"absolute\" left=0 top=0 width=100 height=32\n        button \"Cover\" press=hitCover testId=\"cover\" position=\"absolute\" left=0 top=0 width=100 height=32",
        );
    for in_dialog in [false, true] {
        let mut p = boot_presenter(&crate::test_plan(&cov_src), "neutral", (360., 400.));
        let holder = in_dialog.then(|| open_holder(&mut p, "neutral", true));
        let select = named(&p, if in_dialog { "pick" } else { "outside" });
        open_list(&mut p, select, "neutral");
        let (under, cover) = (named(&p, "under"), named(&p, "cover"));
        assert!(p.tap(under).unwrap_err().contains("covered"));
        assert!(p.tap_at(under, Some((5., 5.))).is_err() && p.menu == Some(select));
        p.tap(cover).unwrap();
        settle(&mut p);
        assert!(p.menu.is_none() && slot(&p, "events").is_empty());
        if let Some(h) = holder {
            assert_eq!(p.alert_mode(h), Some(true));
        }
    }
    let menu_cov_src = r##"component App
  state value = "a"
  state events = ""
  action inputValue(v: string)
    events = `${events}input:${v} `
  action changeValue(v: string)
    value = v
    events = `${events}change:${v} `
  action hitCovered
    events = `${events}covered `
  view
    box position="relative" width="100%" height="100%"
      select value=value input=inputValue change=changeValue testId="pick" position="absolute" left=10 top=10 width=140 height=32
        option "Alpha" value="a"
        option "Beta" value="b"
      button "Covered" press=hitCovered testId="covered" position="absolute" left=20 top=70 width=60 height=20
"##;
    let mut p = boot_presenter(&crate::test_plan(menu_cov_src), "neutral", (360., 400.));
    let (select, covered) = (named(&p, "pick"), named(&p, "covered"));
    open_list(&mut p, select, "neutral");
    let (cx, cy) = p.box_of(covered).unwrap().center();
    assert_eq!(p.menu_choice_at(cx, cy).map(|c| c.value), Some("b".into()));
    assert!(p.tap(covered).unwrap_err().contains("covered"));
    assert!(p.tap_at(covered, Some((4., 4.))).is_err() && p.menu == Some(select));
    click(&mut p, cx, cy);
    settle(&mut p);
    assert!(p.menu.is_none() && slot(&p, "events") == "input:b change:b ");

    // Wide option overflowing 360px viewport taps visible intersection with display attached.
    let wide = "WideLabel ".repeat(120);
    let wide_src = format!(
        "component App\n  state value = \"a\"\n  state events = \"\"\n  action inputValue(v: string)\n    events = `${{events}}input:${{v}} `\n  action changeValue(v: string)\n    value = v\n    events = `${{events}}change:${{v}} `\n  view\n    column width=\"100%\" height=\"100%\" align-items=\"flex-start\"\n      select value=value input=inputValue change=changeValue testId=\"pick\" width=140 height=32\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n        option \"{wide}\" value=\"w\"\n"
    );
    let mut p = boot_presenter(&crate::test_plan(&wide_src), "neutral", (360., 400.));
    let first = p.display_frame().unwrap();
    assert!(p.display_complete(&first));
    let select = named(&p, "pick");
    open_list(&mut p, select, "neutral");
    if let Some(frame) = p.display_frame() {
        assert!(p.display_complete(&frame));
    }
    assert!(p.menu_paint().unwrap().rect.2 > 360.0);
    let menu = p.menu_paint().unwrap();
    let beta_y = menu.rect.1 + crate::paint::control::MENU_PAD + 1.5 * menu.row;
    // Pointer hits clip to the acknowledged viewport; releasing outside keeps Alpha and the list open.
    assert!(p.menu_choice_at(358.0, beta_y).is_some());
    assert!(p.menu_choice_at(362.0, beta_y).is_none());
    let now = p.host.now();
    p.pointer_down(358.0, beta_y, now).unwrap();
    p.pointer_up(362.0, beta_y, now + 1.).unwrap();
    p.run_commands(|| ());
    assert!(
        p.menu == Some(select) && slot(&p, "value") == "a" && slot(&p, "events").is_empty(),
        "out-of-viewport release must keep Alpha and leave the list open"
    );
    let beta = p.host.kernel().select_choices(select)[1].view;
    assert!(json(p.tap(beta))["at"][0].as_f64().unwrap() < 360.0);
    settle(&mut p);
    assert!(p.menu.is_none() && slot(&p, "events") == "input:b change:b ");

    // `serve_bars` without windows: `bar_tap` still works while painted menu is open.
    let bar_src = r##"routes nav
  home "/"
component App
  state value = "a"
  state said = ""
  action hitHeader
    said = "header"
  action choose(v: string)
    value = v
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%" display="flex" flex-direction="column"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column"
          header display="flex" padding="8px 16px"
            text "Home" role="heading" aria-level=1 flex=1
            button press=hitHeader testId="hdr-btn"
              text "Action"
          select value=value change=choose testId="pick" width=140 height=32
            option "Alpha" value="a"
            option "Beta" value="b"
"##;
    let mut p = boot_presenter(&crate::test_plan(bar_src), "neutral", (360., 400.));
    p.serve_requests();
    assert_eq!(p.serve_bars(Box::new(Paints)), None);
    assert_eq!(
        p.set_window(Window {
            size: (360., 400.),
            bars: [24., 0., 0., 0.],
            cutout: [0.; 4],
            keyboard: [0.; 4],
            gestures: [0.; 4],
        }),
        None
    );
    p.frame();
    let (select, hdr_btn) = (named(&p, "pick"), named(&p, "hdr-btn"));
    open_list(&mut p, select, "neutral");
    let out = json(p.tap(hdr_btn));
    settle(&mut p);
    assert!(out["tapped"] == hdr_btn && out["bar"] == "top" && slot(&p, "said") == "header");

    // Touch drag past slop across Beta keeps Alpha and leaves the list open;
    // a touch within slop commits Beta.
    {
        let mut p = boot_presenter(&holder_plan(true), "neutral", (360., 400.));
        let holder = open_holder(&mut p, "neutral", true);
        let select = named(&p, "pick");
        open_list(&mut p, select, "neutral");
        p.set_pointer_kind(PointerKind::Touch);
        let menu = p.menu_paint().unwrap();
        let (x0, y0) = (
            menu.rect.0 + 12.,
            menu.rect.1 + crate::paint::control::MENU_PAD + 1.5 * menu.row,
        );
        assert!(
            menu.rect.2 >= 110.
                && p.menu_choice_at(x0 + 80., y0).map(|c| c.value) == Some("b".into())
        );
        let now = p.host.now();
        p.pointer_down(x0, y0, now).unwrap();
        p.pointer_move(x0 + 80., y0, now + 1.).unwrap();
        p.pointer_up(x0 + 80., y0, now + 2.).unwrap();
        settle(&mut p);
        assert!(
            p.menu == Some(select) && slot(&p, "value") == "a" && slot(&p, "events").is_empty()
        );
        // Dragging past slop and returning to the origin still cancels the tap.
        let now = p.host.now();
        p.pointer_down(x0, y0, now).unwrap();
        p.pointer_move(x0 + 80., y0, now + 1.).unwrap();
        p.pointer_move(x0, y0, now + 2.).unwrap();
        p.pointer_up(x0, y0, now + 3.).unwrap();
        settle(&mut p);
        assert!(p.menu == Some(select) && slot(&p, "value") == "a");
        // Within touch slop on Beta commits Beta and closes only the list.
        let now = p.host.now();
        p.pointer_down(x0, y0, now).unwrap();
        p.pointer_move(x0 + 3., y0, now + 1.).unwrap();
        p.pointer_up(x0 + 3., y0, now + 2.).unwrap();
        settle(&mut p);
        assert!(
            p.menu.is_none()
                && slot(&p, "value") == "b"
                && slot(&p, "events") == "input:b change:b "
        );
        assert_eq!(p.alert_mode(holder), Some(true));
    }

    // Display-attached autofocused dialog select opened by Space before first-frame ACK
    // stays open across an unrelated `keyup` state commit, takes Escape alone, and paints after ACK.
    {
        let autofocus_src = r##"component App
  state value = "a"
  state ticks = ""
  action show
    showModal("holder")
  action choose(v: string)
    value = v
  action keyUp(k: string)
    ticks = `${ticks}${k}`
  view
    column width="100%" height="100%" align-items="flex-start"
      button "Open" press=show testId="open" width=100 height=32
      dialog id="holder" testId="holder" width=180 padding=0 background-color="#ffffff"
        select value=value change=choose keyup=keyUp autofocus=true testId="pick" width=160 height=32
          option "Alpha" value="a"
          option "Beta" value="b"
"##;
        let mut p = boot_presenter(&crate::test_plan(autofocus_src), "neutral", (360., 400.));
        let f0 = p.display_frame().unwrap();
        assert!(p.display_complete(&f0));
        let (holder, select) = (node_key(&p, "holder"), named(&p, "pick"));
        p.tap(named(&p, "open")).unwrap();
        p.run_commands(|| ());
        assert!(
            p.alert_mode(holder) == Some(true)
                && p.focus() == Some(select)
                && p.box_of(select).is_none()
        );
        p.hardware_key("Space", " ", true, false);
        assert_eq!(p.menu, Some(select));
        p.hardware_key("Space", " ", false, false);
        assert!(slot(&p, "ticks") == " " && p.menu == Some(select) && p.focus() == Some(select));
        hw_key(&mut p, "Escape", "Escape");
        assert!(p.menu.is_none() && p.alert_mode(holder) == Some(true));
        p.hardware_key("Space", " ", true, false);
        p.hardware_key("Space", " ", false, false);
        assert_eq!(p.menu, Some(select));
        // Dialog's first frame brings `select` into boxes; next frame paints its list.
        let f1 = p.display_frame().unwrap();
        assert!(p.display_complete(&f1) && p.menu == Some(select) && p.dirty());
        let f2 = p.display_frame().unwrap();
        assert!(p.display_complete(&f2) && !p.dirty());
        let beta = p.host.kernel().select_choices(select)[1].view;
        p.tap(beta).unwrap();
        p.run_commands(|| ());
        assert!(p.menu.is_none() && slot(&p, "value") == "b" && p.alert_mode(holder) == Some(true));
    }

    // Display-attached addressed option tap resolves against the acknowledged frame's
    // painted menu (refusing unacknowledged open, unacknowledged scroll, and newly disabled options).
    {
        let dis_src = holder_source(true)
            .replace(
                "state value = \"a\"",
                "state value = \"a\"\n  state betaOff = false",
            )
            .replace(
                "  action hide\n    close(\"holder\")\n",
                "  action hide\n    close(\"holder\")\n  action toggleBeta\n    betaOff = !betaOff\n",
            )
            .replace(
                "      button \"Shut\" press=hide testId=\"shut\"",
                "      button \"Shut\" press=hide testId=\"shut\"\n      button \"ToggleBeta\" press=toggleBeta testId=\"tog-beta\" width=1 height=1",
            )
            .replace(
                "option \"Beta\" value=\"b\"",
                "option \"Beta\" value=\"b\" disabled=betaOff",
            );
        let mut p = boot_presenter(&crate::test_plan(&dis_src), "neutral", (360., 400.));
        let holder = open_holder(&mut p, "neutral", true);
        let f0 = p.display_frame().unwrap();
        assert!(p.display_complete(&f0));
        let select = named(&p, "pick");
        let beta = p.host.kernel().select_choices(select)[1].view;
        let (sx, sy) = p.box_of(select).unwrap().center();
        click(&mut p, sx, sy);
        p.run_commands(|| ());
        let f1 = p.display_frame().unwrap();
        assert!(p.tap(beta).unwrap_err().contains("no view"));
        assert!(
            slot(&p, "value") == "a" && slot(&p, "events").is_empty() && p.menu == Some(select)
        );
        assert!(p.display_complete(&f1));
        let tog = named(&p, "tog-beta");
        assert!(
            p.host
                .dispatch_at(tog, Event::Press, p.host.now())
                .is_none()
                && p.after_commit().is_none()
        );
        assert!(p.tap(beta).unwrap_err().contains("disabled") && slot(&p, "value") == "a");
        assert!(
            p.host
                .dispatch_at(tog, Event::Press, p.host.now())
                .is_none()
                && p.after_commit().is_none()
        );
        p.tap(beta).unwrap();
        p.run_commands(|| ());
        assert!(
            p.menu.is_none()
                && slot(&p, "value") == "b"
                && slot(&p, "events") == "input:b change:b "
        );
        assert_eq!(p.alert_mode(holder), Some(true));
    }

    // Display-attached scrolled long list refuses tapping newly revealed row before ACK.
    {
        let mut p = boot_presenter(&crate::test_plan(&long_src), "neutral", (360., 400.));
        let holder = open_holder(&mut p, "neutral", true);
        let f0 = p.display_frame().unwrap();
        assert!(p.display_complete(&f0));
        let select = named(&p, "pick");
        let (sx, sy) = p.box_of(select).unwrap().center();
        click(&mut p, sx, sy);
        p.run_commands(|| ());
        let f1 = p.display_frame().unwrap();
        assert!(p.display_complete(&f1));
        let opt59 = p.host.kernel().select_choices(select)[59].view;
        assert_eq!(json(p.reveal(opt59))["scrolled"], true);
        let f2 = p.display_frame().unwrap();
        assert!(p.tap(opt59).is_err() && slot(&p, "value") == "v0" && p.menu == Some(select));
        assert!(p.display_complete(&f2));
        p.tap(opt59).unwrap();
        p.run_commands(|| ());
        assert!(
            p.menu.is_none() && slot(&p, "value") == "v59" && p.alert_mode(holder) == Some(true)
        );
    }

    // Display-attached unacknowledged open: tapping a dialog button or outside button dismisses
    // only the live list without delivering `pointerdown` to the button or closing the dialog.
    {
        let pd_src = holder_source(true)
            .replace(
                "  action hide\n    close(\"holder\")\n",
                "  action hide\n    close(\"holder\")\n  action btnDown(e: PointerEvent)\n    events = `${events}down `\n    close(\"holder\")\n",
            )
            .replace(
                "        select value=value",
                "        button \"CloseNow\" pointerdown=btnDown press=hide testId=\"dlg-btn\" width=120 height=32\n        select value=value",
            );
        let mut p = boot_presenter(&crate::test_plan(&pd_src), "neutral", (360., 400.));
        let holder = open_holder(&mut p, "neutral", true);
        let f0 = p.display_frame().unwrap();
        assert!(p.display_complete(&f0));
        let (select, dlg_btn, outside) = (
            named(&p, "pick"),
            named(&p, "dlg-btn"),
            named(&p, "outside"),
        );
        let (sx, sy) = p.box_of(select).unwrap().center();
        click(&mut p, sx, sy);
        p.run_commands(|| ());
        let f1 = p.display_frame().unwrap();
        assert_eq!(p.menu, Some(select));
        p.tap(dlg_btn).unwrap();
        p.run_commands(|| ());
        assert!(
            p.menu.is_none()
                && p.alert_mode(holder) == Some(true)
                && slot(&p, "events").is_empty()
                && p.focus() == Some(select),
            "unacknowledged tap on dialog button must dismiss only the list"
        );
        assert!(p.display_complete(&f1));
        // Reopen, submit without ACK, and tap an outside button behind the modal dialog.
        click(&mut p, sx, sy);
        p.run_commands(|| ());
        let f2 = p.display_frame().unwrap();
        assert_eq!(p.menu, Some(select));
        p.tap(outside).unwrap();
        p.run_commands(|| ());
        assert!(
            p.menu.is_none()
                && p.alert_mode(holder) == Some(true)
                && slot(&p, "events").is_empty()
                && p.focus() == Some(select),
            "unacknowledged tap on outside button must dismiss only the list"
        );
        assert!(p.display_complete(&f2));
    }

    disabled_select_absorbs_clicks_over_acknowledged_menu_until_closing_frame_ack();
    non_back_auxiliary_mouse_buttons_over_neutral_select_are_absorbed();
}

/// Disabling `<select>` while its painted list is open retires `self.menu`,
/// yet clicks and taps inside the last acknowledged frame's painted menu
/// rectangle must be absorbed (choosing no option and pressing nothing beneath)
/// until a frame without the menu is acknowledged.
fn disabled_select_absorbs_clicks_over_acknowledged_menu_until_closing_frame_ack() {
    let source = r##"component App
  state value = "a"
  state off = false
  state events = ""
  action choose(v: string)
    value = v
    events = `${events}choose:${v} `
  action disableSelect
    off = true
  action hitCovered
    events = `${events}covered `
  action hitOutside
    events = `${events}outside `
  view
    box testId="page" position="relative" width="100%" height="100%"
      select value=value disabled=off change=choose testId="pick" position="absolute" left=10 top=10 width=140 height=32
        option "Alpha" value="a"
        option "Beta" value="b"
      button "Covered" press=hitCovered testId="covered" position="absolute" left=20 top=70 width=60 height=20
      button "Disable" press=disableSelect testId="disable" position="absolute" left=220 top=10 width=80 height=32
      button "Outside" press=hitOutside testId="outside" position="absolute" left=220 top=160 width=80 height=32
"##;
    let mut p = boot_presenter(&crate::test_plan(source), "neutral", (360., 400.));
    let f0 = p.display_frame().unwrap();
    assert!(p.display_complete(&f0));
    let (page, select, covered, disable, outside) = (
        named(&p, "page"),
        named(&p, "pick"),
        named(&p, "covered"),
        named(&p, "disable"),
        named(&p, "outside"),
    );
    let (sx, sy) = p.box_of(select).unwrap().center();
    click(&mut p, sx, sy);
    p.run_commands(|| ());
    let f1 = p.display_frame().unwrap();
    assert!(p.display_complete(&f1));
    let (cx, cy) = p.box_of(covered).unwrap().center();
    assert_eq!(p.menu_choice_at(cx, cy).map(|c| c.value), Some("b".into()));

    // Disable `<select>` without presenting/acknowledging the closing frame.
    assert!(
        p.host
            .dispatch_at(disable, Event::Press, p.host.now())
            .is_none()
            && p.after_commit().is_none()
    );
    assert!(p.menu.is_none());

    // Pointer click inside the still-acknowledged menu rect must neither pick Beta nor hit Covered.
    click(&mut p, cx, cy);
    p.run_commands(|| ());
    assert!(
        slot(&p, "value") == "a" && slot(&p, "events").is_empty(),
        "click over stale acknowledged menu must be absorbed, got {:?}",
        slot(&p, "events")
    );
    // Addressed plain tap on Covered and explicit tap inside page over Covered must not hit Covered.
    assert!(p.tap(covered).unwrap_err().contains("covered"));
    assert!(p.tap_at(covered, Some((4., 4.))).is_err());
    let (pl, pt, ..) = p.box_of(page).unwrap().rect;
    p.tap_at(page, Some((cx - pl, cy - pt))).unwrap();
    p.run_commands(|| ());
    assert!(
        slot(&p, "value") == "a" && slot(&p, "events").is_empty(),
        "tap_at over stale acknowledged menu must not reach covered button"
    );
    // Right-click inside the stale acknowledged menu rect is also absorbed.
    let now = p.host.now();
    assert!(!p.pointer_aux(2, true, cx, cy, now));
    assert!(!p.pointer_aux(2, false, cx, cy, now + 1.));
    // Unobstructed button outside the menu rect remains clickable.
    p.tap(outside).unwrap();
    p.run_commands(|| ());
    assert_eq!(slot(&p, "events"), "outside ");

    // Once the closing frame (without the menu) is acknowledged, Covered becomes reachable again.
    let f2 = p.display_frame().unwrap();
    assert!(p.display_complete(&f2));
    click(&mut p, cx, cy);
    p.run_commands(|| ());
    assert_eq!(slot(&p, "events"), "outside covered ");
    p.tap(covered).unwrap();
    p.run_commands(|| ());
    assert_eq!(slot(&p, "events"), "outside covered covered ");
}

/// Non-back auxiliary mouse buttons (right, middle, forward) over a neutral
/// painted select list must be absorbed rather than firing `pointerdown` /
/// `pointerup` on the underlying dialog.
fn non_back_auxiliary_mouse_buttons_over_neutral_select_are_absorbed() {
    let aux_src = holder_source(true)
        .replace(
            "  view\n",
            "  action pointerDown(e: PointerEvent)\n    events = `${events}down:${e.button} `\n  action pointerUp(e: PointerEvent)\n    events = `${events}up:${e.button} `\n  view\n",
        )
        .replace(
            "dialog close=closed",
            "dialog close=closed pointerdown=pointerDown pointerup=pointerUp height=160",
        );
    let mut p = boot_presenter(&crate::test_plan(&aux_src), "neutral", (360., 400.));
    let holder = open_holder(&mut p, "neutral", true);
    let select = named(&p, "pick");
    open_list(&mut p, select, "neutral");
    let before = slot(&p, "events");
    let (x, y) = painted_beta(&p);
    let mut now = p.host.now();
    for bit in [2u32, 4, 16] {
        assert!(
            !p.pointer_aux(bit, true, x, y, now),
            "aux down bit {bit} over painted menu"
        );
        assert!(
            !p.pointer_aux(bit, false, x, y, now + 1.),
            "aux up bit {bit} over painted menu must not report page release"
        );
        now += 2.;
    }
    settle(&mut p);
    assert!(
        p.menu == Some(select)
            && p.alert_mode(holder) == Some(true)
            && slot(&p, "events") == before,
        "underlying dialog must hear no pointerdown/pointerup: {:?}",
        slot(&p, "events")
    );
    // Mouse Back still closes the painted list without reaching the dialog.
    assert!(!p.pointer_aux(8, true, x, y, now));
    assert!(p.pointer_aux(8, false, x, y, now + 1.));
    settle(&mut p);
    assert!(p.menu.is_none() && p.alert_mode(holder) == Some(true) && slot(&p, "events") == before);
    // Once the list is closed, right-click at the same point reaches the dialog.
    assert!(!p.pointer_aux(2, true, x, y, now + 2.));
    assert!(p.pointer_aux(2, false, x, y, now + 3.));
    settle(&mut p);
    assert_eq!(slot(&p, "events"), format!("{before}down:2 up:2 "));
}
