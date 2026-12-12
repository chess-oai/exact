//! A menu painted in the page, not opened as a surface: the kernel's keys (LLP 1166.000 D2). And
//! a menu button's arrows, which open its surface on a desktop's overlay at an end (D4).
use super::*;
use exact_runner::Value;

fn boot(source: &str) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (480., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.frame();
    p
}

fn id(p: &Presenter<()>, name: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

fn key(p: &mut Presenter<()>, key: &str, next: &str) {
    p.key_down(key, 0.);
    p.run_commands(|| ());
    assert_eq!(p.focus, Some(id(p, next)), "{key}");
}

const FORMS: &str = r#"component App
  state n = 0
  action bump()
    n = n + 1
  view
    column role="menu" width=480 height=400
      link press=bump() testId="link-nohref"
        text "No href"
      link href="/x" testId="link-href"
        text "With href"
      button "Native" press=bump() testId="button"
      button "Bare" appearance="none" press=bump() testId="button-none"
      row press=bump() testId="box-press"
        text "Box with press"
      row role="button" testId="box-role"
        text "Box with role"
      row role="menuitem" tabindex=-1 testId="box-menuitem"
        text "Box menuitem"
"#;

#[test]
fn a_button_shortcut_fires_with_every_authored_role() {
    let roles = exact_kernel::ARIA_ROLES;
    let source = format!(
        r#"component App
  state count = 0
  derive roles = {roles:?}
  derive current = match roles.at(count) {{ case some(r) => r, case none => "button" }}
  action pick
    count = count + 1
  view
    column
      button "Pen" appearance="none" role=current aria-keyshortcuts="p" press=pick testId="choice" height=24
"#
    );
    let mut p = boot(&source);
    let choice = id(&p, "choice");
    for (i, role) in roles.iter().copied().chain(["button"]).enumerate() {
        if i > 0 {
            p.key_down("p", 0.);
            p.run_commands(|| ());
        }
        let button = p.host.kernel().node(choice).unwrap();
        assert_eq!(button.props.str(PropId::AccessibilityRole), Some(role));
    }
}

#[test]
fn a_handlerless_button_keeps_its_focus_and_enter_under_an_authored_role() {
    for role in ["tab", "menuitem", "none"] {
        let mut p = boot(&format!(
            r#"component App
  state count = 0
  action bump
    count = count + 1
  view
    column width=480 height=400
      button "Bare" appearance="none" role="{role}" testId="bare"
      button "Other" aria-keyshortcuts="Enter" press=bump testId="other"
"#
        ));
        let bare = id(&p, "bare");
        key(&mut p, "Tab", "bare");
        assert!(p.type_key(bare, "Enter", "Enter", true, false).is_ok());
        assert!(p.type_key(bare, "Enter", "Enter", false, false).is_ok());
        p.run_commands(|| ());
        assert_eq!(p.focus(), Some(bare), "{role}");
        assert_eq!(p.host.runner().slot("count"), Some(&Value::Number(0.)));
        key(&mut p, "Tab", "other");
        let (x, y, w, h) = p.rect_of(bare).unwrap();
        p.pointer_down(x + w / 2., y + h / 2., 0.).unwrap();
        p.pointer_up(x + w / 2., y + h / 2., 1.).unwrap();
        assert_eq!(p.focus(), Some(bare), "{role}: a pointer focuses it too");
    }
}

#[test]
fn button_element_identity_follows_html_semantic_overrides() {
    let mut p = boot(FORMS);
    for name in ["button", "button-none"] {
        let button = id(&p, name);
        for (tag, is_button) in [("section", false), ("audio", true)] {
            p.host.apply_test_ops(&[exact_kernel::Op::SetProp {
                id: button,
                prop: PropId::SemanticTag,
                value: exact_kernel::PropValue::Str(tag.into()),
            }]);
            assert_eq!(
                p.host.kernel().node(button).unwrap().is_button_element(),
                is_button,
                "{name}: {tag}"
            );
        }
    }
    for (name, prop, value, is_button) in [
        ("button", PropId::Href, "/next", true),
        ("button-none", PropId::PanelHref, "/next", false),
        ("link-nohref", PropId::Href, "", false),
    ] {
        let button = id(&p, name);
        p.host.apply_test_ops(&[exact_kernel::Op::SetProp {
            id: button,
            prop,
            value: exact_kernel::PropValue::Str(value.into()),
        }]);
        assert_eq!(
            p.host.kernel().node(button).unwrap().is_button_element(),
            is_button,
            "{name}: {prop:?}"
        );
    }
}

/// What each element a menu could hold lowers to, and that the kernel's
/// members are the elements the web counts (`button`, `a[href]`,
/// `[role^="menuitem"]`), which the web makes of these nodes as the comments say.
#[test]
fn a_page_menu_s_members_are_the_elements_the_web_counts() {
    let mut p = boot(FORMS);
    for (name, lowered) in [
        // <button role="link">
        (
            "link-nohref",
            (NodeType::Pressable, Some("link"), None, None),
        ),
        // <a href="/x">
        (
            "link-href",
            (NodeType::Pressable, Some("link"), Some("/x"), None),
        ),
        // <button>
        (
            "button",
            (NodeType::Control, Some("button"), None, Some("button")),
        ),
        // <button>
        (
            "button-none",
            (NodeType::Pressable, Some("button"), None, None),
        ),
        // <div>
        ("box-press", (NodeType::View, None, None, None)),
        // <div role="button">
        ("box-role", (NodeType::View, Some("button"), None, None)),
        // <div role="menuitem">
        (
            "box-menuitem",
            (NodeType::View, Some("menuitem"), None, None),
        ),
    ] {
        let n = p.host.kernel().node(id(&p, name)).unwrap();
        let facts = (
            n.node_type,
            n.props.str(PropId::AccessibilityRole),
            n.props.str(PropId::Href),
            n.props.str(PropId::Type),
        );
        assert_eq!(facts, lowered, "{name}");
        assert_eq!(n.props.str(PropId::SemanticTag), None, "{name}");
    }
    assert!(p.set_focus(Some(id(&p, "link-nohref")), 0.).is_none());
    for next in [
        "link-href",
        "button",
        "button-none",
        "box-menuitem",
        "link-nohref",
    ] {
        key(&mut p, "ArrowDown", next);
    }
    assert_eq!(p.host.runner().slot("n"), Some(&Value::Number(0.)));
}

const MENU: &str = r#"component App
  state n = 0
  action bump()
    n = n + 1
  view
    column width=480 height=400
      button "Before" testId="before"
      column role="menu"
        button "One" press=bump() testId="one"
        button "Two" press=bump() testId="two"
        button "Three" press=bump() testId="three"
        row role="tablist"
          button "A" role="tab" aria-selected=true press=bump() testId="tab-a"
          button "B" role="tab" press=bump() testId="tab-b"
      button "After" testId="after"
"#;

#[test]
fn a_page_menu_moves_the_focus_by_its_axis_and_each_item_is_its_own_stop() {
    let mut p = boot(MENU);
    assert!(p.set_focus(Some(id(&p, "one")), 0.).is_none());
    for (name, next) in [
        ("ArrowDown", "two"),
        ("ArrowDown", "three"),
        ("ArrowDown", "one"),
        ("ArrowUp", "three"),
        ("Home", "one"),
        ("End", "three"),
        ("ArrowRight", "three"),
        ("ArrowLeft", "three"),
    ] {
        key(&mut p, name, next);
    }
    assert_eq!(p.host.runner().slot("n"), Some(&Value::Number(0.)));
    // A menu sets no stop: Tab reaches each item; the tablist in it has one.
    assert!(p.set_focus(Some(id(&p, "before")), 0.).is_none());
    for next in ["one", "two", "three", "tab-a", "after"] {
        key(&mut p, "Tab", next);
    }
}

#[test]
fn a_tablist_in_a_page_menu_moves_by_its_own_arrows() {
    let mut p = boot(MENU);
    assert!(p.set_focus(Some(id(&p, "tab-a")), 0.).is_none());
    for (name, next) in [
        ("ArrowRight", "tab-b"),
        ("ArrowRight", "tab-a"),
        ("ArrowLeft", "tab-b"),
        ("ArrowDown", "tab-b"),
        ("Home", "tab-a"),
    ] {
        key(&mut p, name, next);
    }
    // The menu's own arrows pass over the tablist's tabs.
    assert!(p.set_focus(Some(id(&p, "three")), 0.).is_none());
    key(&mut p, "ArrowDown", "one");
    assert_eq!(p.host.runner().slot("n"), Some(&Value::Number(0.)));
}

const INLINE: &str = r#"component App
  view
    column width=480 height=400
      button "Before" testId="before"
      column role="menu"
        button "Cut" testId="cut"
        text testId="note"
          text "Read the "
          text "docs" href="/docs" testId="docs"
        button "Paste" testId="paste"
      text testId="line"
        text "See "
        text "the guide" href="https://example.com/guide" testId="guide"
      button "After" testId="after"
"#;

/// A link in a line of text, with no `press` or `tabindex`, takes the focus
/// as the web's `a[href]` does: a menu's arrows reach it and Tab stops on
/// it, and Enter follows it.
#[test]
fn a_link_in_a_line_of_text_is_focusable_a_menu_member_and_a_tab_stop() {
    let mut p = boot(INLINE);
    assert!(p.focusable(id(&p, "docs")));
    assert!(!p.focusable(id(&p, "note")));
    assert!(p.set_focus(Some(id(&p, "cut")), 0.).is_none());
    for (name, next) in [
        ("ArrowDown", "docs"),
        ("ArrowDown", "paste"),
        ("ArrowUp", "docs"),
        ("ArrowUp", "cut"),
    ] {
        key(&mut p, name, next);
    }
    assert!(p.set_focus(Some(id(&p, "before")), 0.).is_none());
    for next in ["cut", "docs", "paste", "guide", "after"] {
        key(&mut p, "Tab", next);
    }
    assert!(p.set_focus(Some(id(&p, "guide")), 0.).is_none());
    p.key_down("Enter", 0.);
    p.run_commands(|| ());
    assert!(p
        .host
        .runner()
        .journal()
        .any(|line| line.contains("openURL https://example.com/guide")));
}

/// Enter on a focused `link href` with no `press` follows it, as on the web.
#[test]
fn enter_follows_a_focused_link() {
    let mut p = boot(
        r#"component App
  view
    column width=480 height=400
      link href="https://example.com/block" testId="block"
        text "Block"
"#,
    );
    assert!(p.set_focus(Some(id(&p, "block")), 0.).is_none());
    p.key_down("Enter", 0.);
    p.run_commands(|| ());
    let journal: Vec<_> = p.host.runner().journal().map(|l| l.to_string()).collect();
    assert!(
        journal
            .iter()
            .any(|line| line.contains("openURL https://example.com/block")),
        "{journal:?}"
    );
    // It has no `press` to refuse.
    assert!(
        !journal.iter().any(|line| line.contains("NoHandler")),
        "{journal:?}"
    );
}

const BOTS: &str = r#"component App
  state n = 0
  action bump()
    n = n + 1
  view
    column role="menu" width=480 height=400
      button "Ada" role="menuitem" press=bump() testId="Ada"
      button "Bishop" role="menuitem" press=bump() testId="Bishop"
      button "Cortana" role="menuitem" press=bump() testId="Cortana"
      button "Dax" role="menuitem" disabled=true press=bump() testId="Dax"
      button "Data" role="menuitem" press=bump() testId="Data"
      button "Dora" role="menuitem" press=bump() testId="Dora"
      button "Eve" role="menuitem" press=bump() testId="Eve"
"#;

/// #550 on the painted hosts, as `host/web/tests/role-keys.test.mjs` has the web's: a letter moves
/// the focus to the next item it starts, the same letter again to the one after, wrapping, past a
/// disabled item; more letters refine the match. A letter no item starts is left to the page, and
/// Space with no search under way presses.
#[test]
fn a_letter_in_a_page_menu_moves_the_focus_to_the_item_it_starts() {
    let mut p = boot(BOTS);
    assert!(p.set_focus(Some(id(&p, "Cortana")), 0.).is_none());
    for (name, at, next) in [
        ("d", 0., "Data"),
        ("d", 100., "Dora"),
        ("d", 200., "Data"),
        ("a", 800., "Ada"),
        ("D", 1400., "Data"),
        ("o", 1500., "Dora"),
        ("z", 2100., "Dora"),
    ] {
        p.key_down(name, at);
        p.run_commands(|| ());
        assert_eq!(p.focus, Some(id(&p, next)), "{name} at {at}");
    }
    assert_eq!(p.host.runner().slot("n"), Some(&Value::Number(0.)));
    p.key_down(" ", 2700.);
    p.key_up(" ", "", 2700.);
    p.run_commands(|| ());
    assert_eq!(
        p.host.runner().slot("n"),
        Some(&Value::Number(1.)),
        "Space presses"
    );
}

/// Buttons that open a menu whose first two rows and last row a key cannot
/// reach (`disabled`, `aria-disabled`), and buttons whose arrows open nothing.
const MENU_BUTTONS: &str = r#"component App
  state picked = ""
  state heard = ""
  action pick(v: string)
    picked = v
  action pickThenFocus(v: string)
    picked = v
    focus("outside")
  action guard(k: string)
    heard = k
    if k == "ArrowDown"
      preventDefault()
  action workaround(k: string)
    if k == "ArrowDown"
      preventDefault()
      showPopover("m", source="workaround")
      focus("two")
  action toTwo
    focus("two")
  view
    column width=480 height=400 align-items="flex-start"
      button popovertarget="m" testId="target" height=24
        text "More"
      button commandfor="m" command="show-popover" testId="show" height=24
        text "Show"
      button commandfor="m" command="toggle-popover" testId="toggle" height=24
        text "Toggle"
      button popovertarget="m" popovertargetaction="show" testId="target-show" height=24
        text "Target show"
      button commandfor="m" command="hide-popover" testId="hide" height=24
        text "Hide"
      button popovertarget="plain" testId="plain-button" height=24
        text "Plain"
      button popovertarget="m" aria-disabled="true" testId="aria-off" height=24
        text "Aria off"
      button popovertarget="m" key=guard testId="guarded" height=24
        text "Guarded"
      button id="workaround" popovertarget="m" key=workaround testId="workaround" height=24
        text "Workaround"
      button popovertarget="m" press=toTwo testId="press-focus" height=24
        text "Press focus"
      button id="outside" testId="outside" height=24
        text "Outside"
      row role="tablist"
        button role="tab" popovertarget="m" testId="tab-menu" height=24
          text "Tab menu"
      column id="m" popover="auto" role="menu" aria-label="Actions"
        button press=pick("off") disabled=true testId="off"
          text "Off"
        button press=pick("aria") aria-disabled="true" testId="aria"
          text "Aria"
        button press=pick("one") testId="one"
          text "One"
        button id="two" press=pickThenFocus("two") testId="two"
          text "Two"
        button press=pick("tail") aria-disabled="true" testId="tail"
          text "Tail"
      column id="plain" popover="auto"
        button press=pick("plain") testId="plain-row"
          text "Plain row"
"#;

/// The open menu surface's node and the row its focus is on.
fn surface_focus(p: &Presenter<()>) -> Option<(ViewId, Option<ViewId>)> {
    let (row, _) = p.desktop_surface_access()?;
    Some((p.surface()?.node, row))
}

/// `name` focused, then `key` at it, and what its actions issued run.
fn key_at(p: &mut Presenter<()>, name: &str, key: &str) {
    assert!(p.set_focus(Some(id(p, name)), 0.).is_none());
    p.key_down(key, 0.);
    p.run_commands(|| ());
}

fn menu(p: &Presenter<()>) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_id("m")[0]).unwrap().id
}

/// #3621 on the desktop overlay (Linux, Windows), as `host/web/tests/role-keys.test.mjs` has the
/// web's (LLP 1166.000 D4): ArrowDown on a focused button that shows or toggles a closed menu opens
/// it at its first eligible row and ArrowUp at its last, past `disabled` and `aria-disabled` rows;
/// Escape gives the focus back to the button.
#[test]
fn an_arrow_at_a_menu_button_opens_the_menu_at_its_first_or_last_row() {
    let mut p = boot(MENU_BUTTONS);
    let m = menu(&p);
    for button in ["target", "show", "toggle", "target-show"] {
        for (key, row) in [("ArrowDown", "one"), ("ArrowUp", "two")] {
            key_at(&mut p, button, key);
            assert_eq!(
                surface_focus(&p),
                Some((m, Some(id(&p, row)))),
                "{button} {key}"
            );
            p.key_down("Escape", 0.);
            p.run_commands(|| ());
            assert_eq!(surface_focus(&p), None);
            assert_eq!(p.focus(), Some(id(&p, button)), "{button} {key}");
        }
    }
    // Enter opens it at the same first row, and Home and End in it go to the same ends.
    key_at(&mut p, "target", "Enter");
    assert_eq!(surface_focus(&p), Some((m, Some(id(&p, "one")))));
    p.key_down("End", 0.);
    assert_eq!(surface_focus(&p), Some((m, Some(id(&p, "two")))));
    p.key_down("Home", 0.);
    assert_eq!(surface_focus(&p), Some((m, Some(id(&p, "one")))));
}

/// The arrows open nothing at a button that hides the menu, opens a popover that is no menu, is
/// `aria-disabled` or is a tablist's, with a modifier held, as an auto-repeat, or once the menu is
/// open; the page keeps the key.
#[test]
fn an_arrow_opens_no_menu_where_the_button_does_not_show_a_closed_one() {
    let mut p = boot(MENU_BUTTONS);
    for button in ["hide", "plain-button", "aria-off", "tab-menu"] {
        for key in ["ArrowDown", "ArrowUp"] {
            key_at(&mut p, button, key);
            assert_eq!(surface_focus(&p), None, "{button} {key}");
            assert_eq!(p.focus(), Some(id(&p, button)), "{button} {key}");
        }
    }
    for code in ["ShiftLeft", "ControlLeft", "AltLeft", "MetaLeft"] {
        p.hold_modifier(code, true);
        key_at(&mut p, "target", "ArrowDown");
        p.hold_modifier(code, false);
        assert_eq!(surface_focus(&p), None, "{code}");
    }
    assert!(p.set_focus(Some(id(&p, "target")), 0.).is_none());
    p.key_down_with("ArrowDown", "ArrowDown", true, 0.);
    assert_eq!(surface_focus(&p), None, "an auto-repeat");
    let m = menu(&p);
    let key = p.host.kernel().node(m).unwrap().key;
    assert!(p.present(
        Some(key),
        "m",
        None,
        None,
        super::top::SurfaceOpen::Popover,
        0.
    ));
    assert!(
        !p.menu_button_key(id(&p, "show"), "ArrowDown", false, 0.),
        "it is open"
    );
}

/// A `key` handler hears the arrow first, and one that prevents it opens nothing; the workaround
/// that opens the menu itself and focuses a row still does.
#[test]
fn a_prevented_arrow_opens_no_menu_and_the_workaround_still_works() {
    let mut p = boot(MENU_BUTTONS);
    let guarded = id(&p, "guarded");
    key_at(&mut p, "guarded", "ArrowDown");
    assert_eq!(
        p.host.runner().slot("heard"),
        Some(&Value::str("ArrowDown"))
    );
    assert_eq!(surface_focus(&p), None);
    assert_eq!(p.focus(), Some(guarded));
    key_at(&mut p, "guarded", "ArrowUp");
    assert_eq!(p.host.runner().slot("heard"), Some(&Value::str("ArrowUp")));
    assert_eq!(surface_focus(&p), Some((menu(&p), Some(id(&p, "two")))));
    p.key_down("Escape", 0.);
    key_at(&mut p, "workaround", "ArrowDown");
    assert_eq!(surface_focus(&p), Some((menu(&p), Some(id(&p, "two")))));
    // A focus the button's own `press` moves wins over the entry row, as on the web.
    p.key_down("Escape", 0.);
    key_at(&mut p, "press-focus", "ArrowDown");
    assert_eq!(surface_focus(&p), Some((menu(&p), Some(id(&p, "two")))));
}

/// The row a pointer rests on is the row the keys move from and Enter chooses: one focus. A row
/// chosen in a menu a key or a pointer opened runs its `press`, whose `focus(…)` reaches the page.
#[test]
fn a_hovered_row_is_the_focused_row_and_a_chosen_rows_focus_reaches_the_page() {
    let mut p = boot(MENU_BUTTONS);
    let m = menu(&p);
    let middle = |p: &Presenter<()>, name: &str| {
        let (_, (left, top)) = p.desktop_surface_access().unwrap();
        let row = id(p, name);
        let targets = p.surface().unwrap().targets;
        let (x, y, w, h) = targets.iter().find(|t| t.node == row).unwrap().rect;
        (left + x + w / 2., top + y + h / 2.)
    };
    key_at(&mut p, "target", "ArrowDown");
    let (x, y) = middle(&p, "two");
    p.pointer_move(x, y, 1.).unwrap();
    assert_eq!(surface_focus(&p), Some((m, Some(id(&p, "two")))));
    p.key_down("ArrowUp", 2.);
    assert_eq!(surface_focus(&p), Some((m, Some(id(&p, "one")))));
    let (x, y) = middle(&p, "two");
    p.pointer_move(x, y, 3.).unwrap();
    p.key_down("Enter", 4.);
    p.run_commands(|| ());
    assert_eq!(surface_focus(&p), None);
    assert_eq!(p.host.runner().slot("picked"), Some(&Value::str("two")));
    assert_eq!(p.focus(), Some(id(&p, "outside")));
    // Opened by a pointer, the same row's `focus(…)` reaches the page too.
    let (x, y, w, h) = p.rect_of(id(&p, "target")).unwrap();
    p.pointer_down(x + w / 2., y + h / 2., 5.).unwrap();
    p.pointer_up(x + w / 2., y + h / 2., 6.).unwrap();
    p.run_commands(|| ());
    assert_eq!(surface_focus(&p), Some((m, None)));
    let (x, y) = middle(&p, "two");
    p.pointer_down(x, y, 8.).unwrap();
    p.pointer_up(x, y, 9.).unwrap();
    p.run_commands(|| ());
    assert_eq!(surface_focus(&p), None);
    assert_eq!(p.focus(), Some(id(&p, "outside")));
    let logs = crate::agent::handle(&mut p, r#"{"op":"logs"}"#);
    assert!(!logs.contains("inert"), "{logs}");
}

/// Menu buttons whose arrows the web decides by more than the button's own attributes: a `key`
/// handler that moves the focus, `aria-disabled` set on an ancestor (and a nearer `false`), a
/// `button` with an `href`, which the web makes a link, a press that retargets the button, and
/// an `autofocus` row.
const MORE_MENU_BUTTONS: &str = r#"component App
  state picked = ""
  state target = "m"
  action pick(v: string)
    picked = v
  action away(k: string)
    focus("outside")
  action retarget
    target = "plain"
  view
    column width=480 height=400 align-items="flex-start"
      button popovertarget="m" key=away testId="away" height=24
        text "Away"
      column aria-disabled="true"
        button popovertarget="m" testId="in-off" height=24
          text "In off"
        button popovertarget="m" aria-disabled="false" testId="in-on" height=24
          text "In on"
      button appearance="none" href="/somewhere" popovertarget="m" testId="link" height=24
        text "Link"
      button popovertarget=target press=retarget testId="retarget" height=24
        text "Retarget"
      button popovertarget="auto" testId="to-auto" height=24
        text "Autofocus"
      button id="outside" testId="outside" height=24
        text "Outside"
      column id="m" popover="auto" role="menu" aria-label="Actions"
        column role="group" aria-label="Off" aria-disabled="true"
          button press=pick("lead") testId="lead"
            text "Lead"
          button press=pick("kept") aria-disabled="false" testId="kept"
            text "Kept"
        button press=pick("mid") testId="mid"
          text "Mid"
        column role="group" aria-label="Also off" aria-disabled="true"
          button press=pick("end") testId="end"
            text "End"
      column id="plain" popover="auto"
        button press=pick("p1") testId="p1"
          text "P1"
        button press=pick("p2") testId="p2"
          text "P2"
      column id="auto" popover="auto" role="menu" aria-label="Auto"
        button press=pick("a1") testId="a1"
          text "A1"
        button press=pick("a2") autofocus=true testId="a2"
          text "A2"
        button press=pick("a3") testId="a3"
          text "A3"
"#;

/// The node a popover's `id` names.
fn popover(p: &Presenter<()>, name: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_id(name)[0]).unwrap().id
}

/// A `key` handler's `focus(…)` lands before the arrow's default, as on the web, so the button no
/// longer has the focus and opens nothing; the page under no surface takes that focus.
#[test]
fn a_key_handler_that_moves_the_focus_keeps_the_menu_closed() {
    let mut p = boot(MORE_MENU_BUTTONS);
    for key in ["ArrowDown", "ArrowUp"] {
        key_at(&mut p, "away", key);
        assert_eq!(surface_focus(&p), None, "{key}");
        assert_eq!(p.focus(), Some(id(&p, "outside")), "{key}");
    }
    let logs = crate::agent::handle(&mut p, r#"{"op":"logs"}"#);
    assert!(!logs.contains("inert"), "{logs}");
}

/// `aria-disabled` holds from the nearest ancestor that sets it, as ARIA and the web's menu code
/// read it: a button under `aria-disabled="true"` opens nothing unless it says `false` itself,
/// and a menu's rows in an `aria-disabled` section are passed over at either end and by Home and
/// End. A `button` with an `href`, the web's link, opens nothing.
#[test]
fn an_inherited_aria_disabled_and_a_link_are_passed_over() {
    let mut p = boot(MORE_MENU_BUTTONS);
    let m = popover(&p, "m");
    for button in ["in-off", "link"] {
        key_at(&mut p, button, "ArrowDown");
        assert_eq!(surface_focus(&p), None, "{button}");
        assert_eq!(p.focus(), Some(id(&p, button)), "{button}");
    }
    for (key, row) in [("ArrowDown", "kept"), ("ArrowUp", "mid")] {
        key_at(&mut p, "in-on", key);
        assert_eq!(surface_focus(&p), Some((m, Some(id(&p, row)))), "{key}");
        p.key_down("Home", 0.);
        assert_eq!(surface_focus(&p), Some((m, Some(id(&p, "kept")))));
        p.key_down("End", 0.);
        assert_eq!(surface_focus(&p), Some((m, Some(id(&p, "mid")))));
        p.key_down("Escape", 0.);
        p.run_commands(|| ());
    }
}

/// ArrowUp enters at the last row only a menu it opened at no row an author chose: an `autofocus`
/// row keeps the focus, which Enter then chooses, and a popover that is no menu, which the
/// button's `press` opened in its menu's place, is entered as Enter enters it.
#[test]
fn arrow_up_leaves_an_autofocus_row_and_a_popover_that_is_no_menu_as_enter_would() {
    let mut p = boot(MORE_MENU_BUTTONS);
    let auto = popover(&p, "auto");
    for key in ["Enter", "ArrowDown", "ArrowUp"] {
        key_at(&mut p, "to-auto", key);
        assert_eq!(surface_focus(&p), Some((auto, Some(id(&p, "a2")))), "{key}");
        p.key_down("Escape", 0.);
        p.run_commands(|| ());
    }
    key_at(&mut p, "to-auto", "ArrowUp");
    p.key_down("Enter", 0.);
    p.run_commands(|| ());
    assert_eq!(p.host.runner().slot("picked"), Some(&Value::str("a2")));
    key_at(&mut p, "retarget", "ArrowUp");
    let plain = popover(&p, "plain");
    assert_eq!(surface_focus(&p), Some((plain, Some(id(&p, "p1")))));
}

/// A select's list that a key opens is entered at its first enabled option, whose node the page
/// lays out nowhere (`display: none`), and a key reaches an `aria-disabled` option there, as a
/// native select's keys do: menu rows' eligibility (D4) is no select's.
#[test]
fn a_select_list_a_key_opens_is_entered_at_its_first_enabled_option() {
    let mut p = boot(
        r#"component App
  state picked = "b"
  action choose(v: string)
    picked = v
  view
    column width=480 height=400 align-items="flex-start"
      button popovertarget="s" testId="open" height=24
        text "Open"
      select id="s" popover="manual" value=picked change=choose
        option "Alpha" value="a" aria-disabled="true"
        option "Beta" value="b"
"#,
    );
    key_at(&mut p, "open", "Enter");
    let alpha = p.surface().unwrap().targets[0].node;
    assert_eq!(surface_focus(&p), Some((popover(&p, "s"), Some(alpha))));
    p.key_down("Enter", 0.);
    p.run_commands(|| ());
    assert_eq!(surface_focus(&p), None);
    assert_eq!(p.host.runner().slot("picked"), Some(&Value::str("a")));
}

#[test]
fn open_menu_recomputes_authored_insets_switches_to_position_area_and_hands_off_submenus() {
    let mut p = boot(
        r#"component App
  state mode = "inset"
  action toArea
    mode = "area"
  action noop
    let _ = mode
  view
    column width=480 height=360 padding-top=160 padding-left=220 align-items="flex-start"
      button "Open" popovertarget="menu" testId="open" width=80 height=30
      button "Area" press=toArea testId="area" width=80 height=24
      column id="menu" popover="auto" role="menu" left=(mode == "inset" ? 18 : "auto") top=(mode == "inset" ? 22 : "auto") position-area=(mode == "area" ? "top" : "none")
        button "More" popovertarget="sub" testId="more"
      column id="sub" popover="auto" role="menu"
        button "Leaf" press=noop testId="leaf"
"#,
    );
    let _ = p.frame();
    let open = id(&p, "open");
    let trigger = p.rect_of(open).unwrap();
    p.pointer_down(trigger.0 + 10., trigger.1 + 10., 1.)
        .unwrap();
    p.pointer_up(trigger.0 + 10., trigger.1 + 10., 2.).unwrap();
    p.run_commands(|| ());
    let inset_origin = p.surface_client((0., 0.)).unwrap();
    assert_eq!(inset_origin, (18., 22.));

    // Choosing a submenu row while open at an inset hands off the inset anchor to the submenu.
    p.choose(0, 3., None);
    p.run_commands(|| ());
    let sub_origin = p.surface_client((0., 0.)).unwrap();
    assert_eq!(sub_origin, (18., 22.));
    p.dismiss_surface(4.);

    // Reopen at inset, then clear insets and switch to position-area while open:
    // the menu leaves its old inset point and anchors to its invoker box.
    p.pointer_down(trigger.0 + 10., trigger.1 + 10., 5.)
        .unwrap();
    p.pointer_up(trigger.0 + 10., trigger.1 + 10., 6.).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.surface_client((0., 0.)).unwrap(), (18., 22.));
    let area_btn = id(&p, "area");
    assert_eq!(p.host.dispatch_at(area_btn, Event::Press, 7.), None);
    assert_eq!(p.after_commit(), None);
    p.sync_surface();
    let anchored = p.surface_client((0., 0.)).unwrap();
    assert_ne!(
        anchored,
        (18., 22.),
        "menu must leave its opening inset point after switching to position-area"
    );
    assert!(
        (anchored.0 - trigger.0).abs() <= 40.,
        "expected menu anchored near trigger {trigger:?}, got {anchored:?}"
    );
}
