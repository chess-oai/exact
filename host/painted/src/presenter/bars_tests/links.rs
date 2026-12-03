//! Link activation and eligibility in the top app bar (LLP 1141.004 D1).
use super::*;

const LINKED: &str = r#"routes nav
  home "/"
    history "/history"
component App
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          header display="flex"
            text (e.name == "home" ? "Inbox" : "History") role="heading" flex=1
            if e.name == "home"
              link href="/history" aria-label="History" testId="history"
                image "symbol:history"
"#;

/// A link with nothing pressing it is a top app bar item that follows its
/// `href` (LLP 1141.004 D1), as a tap on it in the page does.
#[test]
fn a_link_item_follows_its_href() {
    let (mut p, _) = barred(LINKED);
    assert_eq!(top(&mut p).title, "Inbox");
    assert_eq!(top(&mut p).trailing.len(), 1, "the link, an item");
    touch(&mut p, TOP, Some("history"));
    assert_eq!(top(&mut p).title, "History");
}

#[test]
fn a_hidden_link_follows_from_its_visible_symbol_in_the_page_and_bar() {
    const HREF: &str = "https://example.com/history";
    let source = LINKED
        .replace(
            "link href=\"/history\"",
            &format!("link href=\"{HREF}\" visibility=\"hidden\""),
        )
        .replace(
            "image \"symbol:history\"",
            "image \"symbol:history\" visibility=\"visible\" testId=\"symbol\" width=24 height=24",
        );
    let page = source.replace("header display=", "header appearance=\"none\" display=");
    for in_bar in [false, true] {
        let (mut p, _) = barred(if in_bar { &source } else { &page });
        let opened = Rc::new(RefCell::new(Vec::new()));
        let seen = opened.clone();
        p.set_url_opener(move |url| {
            seen.borrow_mut().push(url.to_owned());
            Ok(())
        });
        if in_bar {
            touch(&mut p, TOP, Some("history"));
        } else {
            p.frame();
            let symbol = id(&p, "symbol");
            let (x, y) = p.box_of(symbol).unwrap().center();
            assert_eq!(p.hit(x, y), Some(symbol));
            p.press_at(x, y, 0.);
        }
        assert_eq!(opened.borrow().as_slice(), &[HREF], "in bar: {in_bar}");
    }
}

#[test]
fn a_button_with_a_link_keeps_its_dialog_and_href_activation() {
    const HREF: &str = "https://example.com/history";
    let source = LINKED
        .replace(
            "component App\n",
            "component App\n  state outsidePresses = 0\n  action outside\n    outsidePresses = outsidePresses + 1\n",
        )
        .replace("column navigationKey=", "column press=outside navigationKey=")
        .replace(
            "link href=\"/history\"",
            &format!("button id=\"invoke\" href=\"{HREF}\" commandfor=\"details\" command=\"show-modal\" width=100 height=48 -exact-press-opacity=0.5"),
        ) + r#"          box aria-label="Actions" aria-actions="invoke" testId="actions" height=24
          dialog id="details" role="alertdialog" aria-label="Details" testId="details"
            text "Details about this item."
            button commandfor="details" command="close"
              text "OK"
"#;
    let page = source.replace("header display=", "header appearance=\"none\" display=");
    for (input, invokes, follows) in [
        ("point", true, false),
        ("finger", true, true),
        ("mouse", true, false),
        ("Enter", false, true),
        ("access", true, false),
        ("custom", true, true),
        ("bar", true, false),
    ] {
        let (mut p, _) = barred(if input == "bar" { &source } else { &page });
        let button = id(&p, "history");
        let dialog = id(&p, "details");
        let opened = Rc::new(RefCell::new(Vec::new()));
        let seen = opened.clone();
        p.set_url_opener(move |url| {
            seen.borrow_mut().push(url.to_owned());
            Ok(())
        });
        p.frame();
        match input {
            "point" | "finger" | "mouse" => {
                let (x, y) = p.box_of(button).expect("the page's button").center();
                if input == "point" {
                    assert_eq!(p.press_at(x, y, 0.), Some(button));
                } else {
                    p.set_pointer_kind(if input == "finger" {
                        PointerKind::Touch
                    } else {
                        PointerKind::Mouse
                    });
                    p.pointer_down(x, y, 0.).unwrap();
                    p.pointer_up(x, y, 10.).unwrap();
                }
            }
            "Enter" => {
                p.set_focus(Some(button), 0.);
                p.key_down("Enter", 10.);
            }
            "access" | "custom" => {
                p.reader_access(1., false).unwrap();
                let view = if input == "custom" {
                    id(&p, "actions")
                } else {
                    button
                };
                let access = p
                    .access_told()
                    .iter()
                    .find(|n| n.view == view)
                    .unwrap_or_else(|| panic!("{input}: view {view} is not exposed"))
                    .id;
                assert!(if input == "custom" {
                    p.access_custom_action(access, button, 0.)
                } else {
                    p.access_act(access, super::super::access::act::CLICK, 0., 0.)
                });
            }
            "bar" => touch(&mut p, TOP, Some("history")),
            _ => unreachable!(),
        }
        p.run_commands(|| Nothing);
        let urls: &[_] = if follows { &[HREF] } else { &[] };
        assert_eq!(opened.borrow().as_slice(), urls, "{input}: href");
        assert_eq!(
            p.host.runner().slot("outsidePresses"),
            Some(&exact_plan::Value::Number(0.)),
            "{input}: ancestor press count"
        );
        assert_eq!(
            p.surface().map(|s| s.node),
            invokes.then_some(dialog),
            "{input}: dialog"
        );
        if input == "bar" {
            assert_eq!(top(&mut p).title, "Inbox");
        }
    }
}

#[test]
fn a_bar_item_inside_an_invoking_title_presses_its_own_handler() {
    let source = r#"routes nav
  home "/"
component App
  state saved = 0
  state opened = 0
  action save
    saved = saved + 1
  action open
    opened = opened + 1
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          header
            button press=open commandfor="details" command="show-modal" testId="title"
              text "Inbox" role="heading"
              row press=save testId="save"
                text "Save"
          text `${saved}` testId="saved"
          text `${opened}` testId="opened"
          dialog id="details" role="alertdialog" aria-label="Details" testId="details"
            text "Details about this item."
            button commandfor="details" command="close"
              text "OK"
"#;
    let (mut bar, _) = barred(source);
    touch(&mut bar, TOP, Some("save"));
    assert_eq!(text(&bar, "saved"), "1");
    assert_eq!(text(&bar, "opened"), "0");
    assert!(bar.surface().is_none());

    let (mut page, _) = barred(&source.replace("header\n", "header appearance=\"none\"\n"));
    tap(&mut page, "title").unwrap();
    assert_eq!(text(&page, "saved"), "0");
    assert_eq!(text(&page, "opened"), "1");
    assert_eq!(page.surface().unwrap().node, id(&page, "details"));
}

/// A handlerless link takes the press and follows its destination.
#[test]
fn a_link_item_takes_the_press_without_notifying_its_header() {
    let source = LINKED
        .replace(
            "component App\n",
            "component App\n  state noted = 0\n  action note\n    noted = noted + 1\n",
        )
        .replace(
            "header display=\"flex\"",
            "header display=\"flex\" press=note",
        )
        + "          text `${noted}` testId=\"noted\"\n";
    let (mut p, _) = barred(&source);
    touch(&mut p, TOP, Some("history"));
    assert_eq!(top(&mut p).title, "History");
    assert_eq!(text(&p, "noted"), "0", "the header's press count");
}

/// An inert link is no enabled item and follows nothing.
#[test]
fn an_inert_link_item_is_dimmed_and_follows_nothing() {
    let source = LINKED.replace("testId=\"history\"", "testId=\"history\" inert=true");
    let (mut p, _) = barred(&source);
    assert!(!top(&mut p).trailing[0].enabled, "inert: no enabled item");
    touch(&mut p, TOP, Some("history"));
    assert_eq!(top(&mut p).title, "Inbox");
}

/// A link under a disabled header is no enabled item and follows nothing,
/// as a press on it in the page reaches nothing: `disabled` holds for what
/// is inside the element that carries it.
#[test]
fn a_link_item_under_a_disabled_header_is_dimmed_and_follows_nothing() {
    let source = LINKED.replace(
        "header display=\"flex\"",
        "header display=\"flex\" disabled=true",
    );
    let (mut p, _) = barred(&source);
    assert_eq!(top(&mut p).trailing.len(), 1, "the link, an item");
    assert!(
        !top(&mut p).trailing[0].enabled,
        "disabled above: no enabled item"
    );
    touch(&mut p, TOP, Some("history"));
    assert_eq!(top(&mut p).title, "Inbox");
    let refused = tap(&mut p, "history").unwrap_err();
    assert!(refused.contains("is disabled in the top bar"), "{refused}");
    assert_eq!(top(&mut p).title, "Inbox");
}
