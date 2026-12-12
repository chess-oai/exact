//! System Back, in order (LLP 1115.001 D6): the authored control, the root's
//! `navigate`, the runner's own `back`, and who takes nothing; and a
//! desktop's Back keys, whose default action it is (LLP 1115.000 D5.4).
use super::*;

/// A two-route app. `ROOT` is the navigation root's own attributes, `BACK`
/// what the pushed route holds beside its text.
const APP: &str = r#"routes nav
  home "/"
    detail "/detail"
component App
  state pressed = 0
  state followed = 0
  state kept = 0
  action open
    nav = push(nav, "/detail")
  action keep(k: string, e: KeyboardEvent)
    if k == "ArrowLeft" and e.altKey
      kept = kept + 1
      preventDefault()
  action claim
    kept = kept + 10
  action back
    pressed = pressed + 1
    nav = back(nav)
  action follow(url: string)
    followed = followed + 1
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` ROOT width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          if e.name == "home"
            button press=open testId="open"
              text "Open"
          if e.name == "detail"
            text "Detail" testId="detail"
            BACK
"#;

fn boot_source(source: &str) -> Presenter<()> {
    let (p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

fn boot(root: &str, back: &str) -> Presenter<()> {
    boot_source(&APP.replace("ROOT", root).replace("BACK", back))
}

fn id(p: &Presenter<()>, name: &str) -> Option<ViewId> {
    let kernel = p.host().kernel();
    let key = kernel.find_by_test_id(name).first().copied()?;
    Some(kernel.node_by_key(key)?.id)
}

/// Whether the pushed route is the one that shows.
fn on_detail(p: &Presenter<()>) -> bool {
    id(p, "detail").is_some_and(|id| !p.host().route_visibility(id).0)
}

/// A number slot's value, read from the runner.
fn slot(p: &Presenter<()>, name: &str) -> f64 {
    match p.host().runner().slot(name) {
        Some(exact_runner::Value::Number(n)) => *n,
        other => panic!("slot {name}: {other:?}"),
    }
}

fn open(p: &mut Presenter<()>) {
    let button = id(p, "open").unwrap();
    p.dispatch_press(button, 0., false);
    assert!(on_detail(p), "the button pushed the route");
}

const BUTTON: &str = "button id=\"back\" press=back testId=\"back\"\n              text \"Back\"";

#[test]
fn back_presses_the_roots_authored_control() {
    let mut p = boot("navigationBack=\"back\" navigate=follow", BUTTON);
    assert!(!p.back_goes(), "nowhere to go from the first screen");
    assert!(!p.system_back(1.), "and Back there is the shell's");
    open(&mut p);
    assert!(p.back_goes());
    assert!(p.system_back(2.));
    assert!(!on_detail(&p), "back on the first screen");
    // The author's control took it, not the root's `navigate`.
    assert_eq!(slot(&p, "pressed"), 1.0);
    assert_eq!(slot(&p, "followed"), 0.0);
    assert!(!p.system_back(3.), "and from there Back leaves the app");
}

/// A route with no control: Back goes to the location beneath through the root's `navigate`,
/// or, with no handler on the root, by the runner's own back (the router pops, nothing pressed).
#[test]
fn a_route_with_no_control_goes_back_by_the_roots_navigate_or_the_runners_own_back() {
    for (root, read, expected) in [("navigate=follow", "followed", 1.0), ("", "pressed", 0.0)] {
        let mut p = boot(root, "text \"no control here\"");
        assert!(!p.system_back(1.), "{root:?}");
        open(&mut p);
        assert!(p.system_back(2.), "{root:?}");
        assert!(!on_detail(&p), "{root:?}: back on the first screen");
        assert_eq!(slot(&p, read), expected, "{root:?}: {read}");
        assert!(!p.system_back(3.), "{root:?}");
    }
}

#[test]
fn a_control_that_does_not_resolve_refuses_back_and_keeps_the_app() {
    // Disabled: the author's say. Back is taken and nothing moves; it does
    // not fall through to `navigate`, and the app is not left.
    let disabled = BUTTON.replace("press=back", "press=back disabled=true");
    let mut p = boot("navigationBack=\"back\" navigate=follow", &disabled);
    open(&mut p);
    assert!(p.system_back(2.));
    assert!(on_detail(&p), "still on the pushed screen");
    assert_eq!(slot(&p, "followed"), 0.0);
    let journal = crate::agent::handle(&mut p, r#"{"op":"logs"}"#);
    assert!(journal.contains("system Back refused"), "{journal}");
}

#[test]
fn a_node_that_only_has_the_id_back_is_no_back_control() {
    // No navigation root names it: what the host pressed before LLP 1115.001 D6.
    let (mut p, error) = Presenter::boot_with(
        &contract::compile(
            "component App\n  state pressed = 0\n  action back\n    pressed = pressed + 1\n  view\n    column width=300 height=300\n      button id=\"back\" press=back testId=\"back\"\n        text \"Back\"\n",
        )
        .unwrap()
        .encode(),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    assert!(!p.back_goes() && !p.system_back(1.));
    assert_eq!(slot(&p, "pressed"), 0.0);
    // Nor is one outside the selected route, under a root that names it.
    let mut q = boot("navigationBack=\"back\"", "text \"no control here\"");
    open(&mut q);
    assert!(q.system_back(2.), "the visit beneath is still gone back to");
    assert!(!on_detail(&q));
}

/// A key at the device, down and up, inside the modifiers `held` (each its
/// code and its name), as the display loop and VNC deliver them.
fn device_key(p: &mut Presenter<()>, held: &[(&str, &str)], key: &str) {
    for (code, name) in held {
        p.hardware_key(code, name, true, false);
    }
    p.hardware_key(key, key, true, false);
    p.hardware_key(key, key, false, false);
    for (code, name) in held.iter().rev() {
        p.hardware_key(code, name, false, false);
    }
}
const ALT: &[(&str, &str)] = &[("AltLeft", "Alt")];

#[test]
fn a_desktops_back_keys_go_back_in_the_same_order() {
    // () focused, no control, no `navigate`: the runner's own back.
    let mut p = boot("", "text \"no control here\"");
    device_key(&mut p, ALT, "ArrowLeft"); // nowhere to go: the app stays as it is
    open(&mut p);
    device_key(&mut p, &[], "ArrowLeft");
    assert!(on_detail(&p), "a bare arrow is no Back");
    device_key(
        &mut p,
        &[("ShiftLeft", "Shift"), ("AltLeft", "Alt")],
        "ArrowLeft",
    );
    assert!(on_detail(&p), "nor is Alt+Left under another modifier");
    device_key(&mut p, ALT, "ArrowLeft");
    assert!(!on_detail(&p), "Alt+Left popped the route");
    // The keyboard's own Back key, here to the control the root names.
    let mut p = boot("navigationBack=\"back\" navigate=follow", BUTTON);
    open(&mut p);
    device_key(&mut p, &[], "BrowserBack");
    assert!(!on_detail(&p));
    assert_eq!(slot(&p, "pressed"), 1.0);
    assert_eq!(slot(&p, "followed"), 0.0);
    // A held key goes back once: its repeats pop nothing more.
    let again = "button press=open testId=\"again\"\n              text \"Again\"";
    let mut p = boot("navigate=follow", again);
    open(&mut p);
    let button = id(&p, "again").unwrap();
    p.dispatch_press(button, 1., false);
    p.hardware_key("AltLeft", "Alt", true, false);
    p.hardware_key("ArrowLeft", "ArrowLeft", true, false);
    p.hardware_key("ArrowLeft", "ArrowLeft", true, true);
    p.hardware_key("ArrowLeft", "ArrowLeft", false, false);
    p.hardware_key("AltLeft", "Alt", false, false);
    assert_eq!(slot(&p, "followed"), 1.0, "one visit back, of two");
}

/// LLP 1115.000 D5.5: a mouse's back and forward buttons step history at
/// their release, as Chrome's do, unless a `pointerup` prevented it; Forward
/// goes where Back left, by the root's `navigate` or the runner's own `go`,
/// and Alt+Right and the Forward key go there too.
#[test]
fn the_mouses_back_and_forward_buttons_step_history_at_their_release() {
    for root in ["navigate=follow", ""] {
        let mut p = boot(root, "text \"no control here\"");
        open(&mut p);
        p.pointer_aux(8, true, 300., 700., 1.);
        assert!(on_detail(&p), "{root:?}: not at the press");
        p.pointer_aux(8, false, 300., 700., 2.);
        assert!(!on_detail(&p), "{root:?}: back at the release");
        p.pointer_aux(16, true, 300., 700., 3.);
        p.pointer_aux(16, false, 300., 700., 4.);
        assert!(on_detail(&p), "{root:?}: forward to the detail");
        p.pointer_aux(16, true, 300., 700., 5.);
        p.pointer_aux(16, false, 300., 700., 6.);
        assert!(on_detail(&p), "{root:?}: nothing further ahead");
        device_key(&mut p, ALT, "ArrowLeft");
        assert!(!on_detail(&p), "{root:?}");
        device_key(&mut p, ALT, "ArrowRight");
        assert!(on_detail(&p), "{root:?}: Alt+Right went forward");
        device_key(&mut p, ALT, "ArrowLeft");
        device_key(&mut p, &[], "BrowserForward");
        assert!(on_detail(&p), "{root:?}: the Forward key");
        // Back went by `navigate` too: three each way.
        assert_eq!(
            slot(&p, "followed"),
            if root.is_empty() { 0. } else { 6. },
            "{root:?}"
        );
    }
    // A `pointerup` that prevents its default keeps the page, as in Chrome;
    // a `pointerdown` that does goes back all the same.
    let hold = "  action hold(e: PointerEvent)\n    kept = e.button * 10 + e.buttons\n    preventDefault()\n";
    for (handler, kept, back) in [("pointerup", 30.0, false), ("pointerdown", 38.0, true)] {
        let pad = format!("box testId=\"pad\" width=400 height=400 {handler}=hold");
        let source = (APP.replace("ROOT", "").replace("BACK", &pad))
            .replace("  action claim\n", &format!("{hold}  action claim\n"));
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(&source),
            (),
            (400., 800.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        open(&mut p);
        p.pointer_aux(8, true, 20., 20., 1.);
        p.pointer_aux(8, false, 20., 20., 2.);
        assert_eq!(on_detail(&p), !back, "{handler}");
        assert_eq!(
            slot(&p, "kept"),
            kept,
            "{handler}: button 3, buttons 8 down, 0 up"
        );
    }
}

#[test]
fn forward_to_a_location_beneath_the_top_consumes_history() {
    let app = r#"routes nav
  home "/"
    thread "/t/:thread"
component App
  action open(url: string)
    nav = push(nav, url)
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` ROOT width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          text e.url
          button press=open("/t/a") testId=`a${e.id}`
            text "Thread a"
          button press=open("/t/b") testId=`b${e.id}`
            text "Thread b"
"#;
    for root in ["navigate=follow", ""] {
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(&app.replace("ROOT", root)),
            (),
            (400., 800.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        for letter in ["a", "b", "a"] {
            let router = p.host().runner().carry().router.unwrap().1;
            let top = exact_route::top(&router).unwrap().id;
            let button = id(&p, &format!("{letter}{top}")).unwrap();
            p.dispatch_press(button, 0., false);
        }
        let router = p.host().runner().carry().router.unwrap().1;
        let original = exact_route::stack(&router).to_vec();
        assert_eq!(
            original.iter().map(|e| e.url.as_str()).collect::<Vec<_>>(),
            ["/", "/t/a", "/t/b", "/t/a"]
        );
        p.pointer_aux(8, true, 300., 700., 1.);
        p.pointer_aux(8, false, 300., 700., 2.);
        assert_eq!(p.host().runner().location_ahead().as_deref(), Some("/t/a"));
        p.pointer_aux(16, true, 300., 700., 3.);
        p.pointer_aux(16, false, 300., 700., 4.);
        let after = p.host().runner().carry().router.unwrap().1;
        assert_eq!(exact_route::stack(&after), &original[..2], "{root:?}");
        assert_eq!(p.host().runner().location_ahead(), None, "{root:?}");
        p.pointer_aux(16, true, 300., 700., 5.);
        p.pointer_aux(16, false, 300., 700., 6.);
        device_key(&mut p, ALT, "ArrowRight");
        device_key(&mut p, &[], "BrowserForward");
        assert_eq!(p.host().runner().carry().router.unwrap().1, after);
    }
}

#[test]
fn back_is_its_keys_default_action_after_the_authors() {
    // In a text field Alt+Left goes back; the caret's keys are the bare arrows.
    let mut p = boot("navigate=follow", "input value=\"abc\" testId=\"field\"");
    open(&mut p);
    let field = id(&p, "field").unwrap();
    assert_eq!(p.set_focus(Some(field), 1.), None);
    device_key(&mut p, &[], "ArrowLeft");
    assert!(on_detail(&p));
    device_key(&mut p, ALT, "ArrowLeft");
    assert!(!on_detail(&p));
    assert_eq!(slot(&p, "followed"), 1.0);
    // A `key` handler at the focus that prevents the default keeps the key.
    let editor = "box key=keep tabindex=0 testId=\"editor\" width=100 height=40";
    let mut p = boot("navigate=follow", editor);
    open(&mut p);
    let editor = id(&p, "editor").unwrap();
    assert_eq!(p.set_focus(Some(editor), 1.), None);
    device_key(&mut p, ALT, "ArrowLeft");
    assert!(on_detail(&p), "the editor's own Alt+Left");
    assert_eq!(slot(&p, "kept"), 1.0);
    assert_eq!(slot(&p, "followed"), 0.0);
    // A button that declares the chord takes it before Back, focus or none.
    let claimed = "button aria-keyshortcuts=\"Alt+ArrowLeft\" press=claim testId=\"claim\"\n              text \"Older\"";
    let mut p = boot("navigate=follow", claimed);
    open(&mut p);
    device_key(&mut p, ALT, "ArrowLeft");
    assert!(on_detail(&p), "the page's shortcut, not Back");
    assert_eq!(slot(&p, "kept"), 10.0);
    // The agent's key is the same key: a drive asks for Back as a person does.
    let mut p = boot("", "text \"no control here\"");
    open(&mut p);
    let detail = id(&p, "detail").unwrap();
    let reply = crate::agent::handle(
        &mut p,
        &format!(r#"{{"op":"type","id":{detail},"key":"Alt+ArrowLeft"}}"#),
    );
    assert!(reply.contains("\"typed\""), "{reply}");
    assert!(!on_detail(&p), "the drive's Alt+Left popped the route");
}

/// LLP 1116.006 D4: a test's `back` is system Back, the wire's `tap` with
/// `back`; with nowhere to go back to it is an error that says so, and a
/// control that refuses it is the reply's `refused`.
#[test]
fn the_agents_back_is_system_back() {
    let back = r#"{"op":"tap","back":true}"#;
    let mut p = boot("navigationBack=\"back\" navigate=follow", BUTTON);
    let reply = crate::agent::handle(&mut p, back);
    assert!(reply.contains("nothing to go back from"), "{reply}");
    open(&mut p);
    let reply = crate::agent::handle(&mut p, back);
    assert!(
        reply.contains(r#""back":"route""#) && !reply.contains("refused"),
        "{reply}"
    );
    assert!(!on_detail(&p), "the drive's back popped the route");
    assert_eq!(slot(&p, "pressed"), 1.0, "by the author's control");
    let disabled = BUTTON.replace("press=back", "press=back disabled=true");
    let mut p = boot("navigationBack=\"back\" navigate=follow", &disabled);
    open(&mut p);
    let reply = crate::agent::handle(&mut p, back);
    assert!(reply.contains(r#""refused""#), "{reply}");
    assert!(on_detail(&p), "a disabled control keeps the route");
    let reply = crate::agent::handle(&mut p, r#"{"op":"tap","back":true,"id":3}"#);
    assert!(reply.contains("takes no other input fields"), "{reply}");
}

/// Diary 1ef6ac05: scrolling a plain `<scroll>` inside a pushed route must keep
/// `Request::Back(true)` enabled and let system Back pop back to the root.
#[test]
fn back_works_after_scrolling_a_pushed_route() {
    let source = r#"routes nav
  home "/"
    detail "/detail"
component App
  state pressed = 0
  action open
    nav = push(nav, "/detail")
  action back
    pressed = pressed + 1
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          if e.name == "home"
            button press=open testId="open"
              text "Open"
          if e.name == "detail"
            scroll testId="reader" width="100%" height="100%"
              column
                header
                  button id="back" press=back testId="back"
                    text "Back"
                box height=2400
                  text "Detail" testId="detail"
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let back_request = |words: Option<Vec<i32>>| -> Option<bool> {
        let words = words?;
        let mut at = 0;
        let mut last = None;
        while at + 3 <= words.len() {
            let (kind, len) = (words[at], words[at + 2] as usize);
            if kind == 5 && len == 1 {
                last = Some(words[at + 3] != 0);
            }
            at += 3 + len;
        }
        last
    };
    p.serve_requests();
    // First visit: open then back.
    open(&mut p);
    p.tell_shell();
    assert_eq!(back_request(p.take_requests()), Some(true));
    assert!(p.system_back(1.));
    assert!(!on_detail(&p));
    p.tell_shell();
    assert_eq!(back_request(p.take_requests()), Some(false));
    // Second visit: touch-scroll the plain `<scroll>` via `reader_under` + `reader_scrolled`, then system Back.
    open(&mut p);
    p.frame();
    p.tell_shell();
    assert_eq!(back_request(p.take_requests()), Some(true));
    let scroller = id(&p, "reader").unwrap();
    let under = p.reader_under(200., 400., 1.);
    assert_eq!(under[3], scroller as i32);
    assert_eq!(
        p.reader_scrolled(scroller, (0., 120.), under[5] as u32),
        Some((0., 120.))
    );
    p.tell_shell();
    assert_eq!(
        back_request(p.take_requests()),
        None,
        "Back stays enabled after scrolling"
    );
    assert!(p.back_goes());
    assert!(p.system_back(2.));
    assert!(
        !on_detail(&p),
        "Back must still pop after scrolling the route"
    );
    assert_eq!(slot(&p, "pressed"), 2.0);
    p.tell_shell();
    assert_eq!(back_request(p.take_requests()), Some(false));
}

/// Issue #3187 reporter's exact app fixture.
const REPORTER_TABS: &str = r#"routes nav
  tab today "/"
  tab history "/history"

component App
  action pick(name: string)
    nav = select(nav, name)
  action follow(url: string)
    nav = go(nav, url)
  view
    main viewport-fit="cover" navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%" position="relative"
      column position="absolute" inset=0
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0 padding="80px 24px"
                text (e.name == "today" ? "Today" : "History") role="heading" aria-level=1 font-size=28 testId="title"
      row role="tablist" appearance="none" position="absolute" left=0 right=0 bottom=0 height="calc(56px + env(safe-area-inset-bottom))" padding-bottom="env(safe-area-inset-bottom)" box-sizing="border-box"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name) testId=`tab-${t.name}` flex=1 appearance="none"
            text (t.name == "today" ? "Today" : "History") font-weight=(nav.tab == t.name ? 700 : 400)
"#;

#[test]
fn android_tab_root_back_matches_issue_3187_reporter_fixture() {
    let back_request = |words: Option<Vec<i32>>| -> Option<bool> {
        let words = words?;
        let mut at = 0;
        let mut last = None;
        while at + 3 <= words.len() {
            let (kind, len) = (words[at], words[at + 2] as usize);
            if kind == 5 && len == 1 {
                last = Some(words[at + 3] != 0);
            }
            at += 3 + len;
        }
        last
    };
    let boot_reporter = |android: bool| {
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(REPORTER_TABS),
            (),
            (400., 800.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.serve_requests();
        p.serve_android_back(android);
        p
    };

    // Android: system Back and shell requests.
    let mut p = boot_reporter(true);
    assert!(!p.back_goes());
    assert!(!p.back_layers().route);
    assert!(!p.system_back(1.));
    p.tell_shell();
    assert_eq!(back_request(p.take_requests()), Some(false));

    let history = id(&p, "tab-history").unwrap();
    p.dispatch_press(history, 2., false);
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("history"));
    assert!(p.back_goes());
    assert!(p.back_layers().route);
    assert!(
        !p.back_previewable(),
        "cross-tab Back switches on release, not via single-stack pop preview"
    );
    p.tell_shell();
    assert_eq!(back_request(p.take_requests()), Some(true));
    assert!(!p.back_progress(0, 0.4, 0, 3.));
    assert!(!p.back_progress(2, 0.0, 0, 4.));
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("history"));
    assert!(p.system_back(5.));
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("today"));
    assert!(!p.back_goes());
    assert!(!p.back_layers().route);
    p.tell_shell();
    assert_eq!(back_request(p.take_requests()), Some(false));
    assert!(!p.system_back(6.));

    // Android: authored-test `back` follows the device.
    let mut p = boot_reporter(true);
    let history = id(&p, "tab-history").unwrap();
    p.dispatch_press(history, 1., false);
    let reply = crate::agent::handle(&mut p, r#"{"op":"tap","back":true}"#);
    assert!(
        reply.contains(r#""back":"route""#) && !reply.contains("refused"),
        "{reply}"
    );
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("today"));
    let second = crate::agent::handle(&mut p, r#"{"op":"tap","back":true}"#);
    assert!(second.contains("nothing to go back from"), "{second}");

    // Non-Android desktop hosts stay unchanged (explicitly verify disabling overrides true).
    let mut p = boot_reporter(true);
    p.serve_android_back(false);
    let history = id(&p, "tab-history").unwrap();
    p.dispatch_press(history, 1., false);
    assert!(!p.back_goes());
    assert!(!p.system_back(2.));
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("history"));
    let desktop = crate::agent::handle(&mut p, r#"{"op":"tap","back":true}"#);
    assert!(desktop.contains("nothing to go back from"), "{desktop}");
    let mut p = boot_reporter(false);
    let history = id(&p, "tab-history").unwrap();
    p.dispatch_press(history, 1., false);
    assert!(!p.back_goes());
    assert!(!p.system_back(2.));
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("history"));
}

struct DummySurfacePainter;
impl super::top::SurfacePainter for DummySurfacePainter {
    fn record(
        &mut self,
        size: (f32, f32),
        scale: f32,
        paint: &mut dyn FnMut(&mut dyn Backend),
    ) -> Vec<u32> {
        let mut raster = crate::raster::Raster::transparent();
        raster.begin(size.0, size.1, scale);
        paint(&mut raster);
        let pixels = raster.finish().unwrap();
        vec![pixels.width(), pixels.height()]
    }
}

#[test]
fn android_three_tabs_retained_stack_dialog_and_back_control_order() {
    let source = r#"routes nav
  tab today "/"
    detail "/detail"
  tab history "/history"
  tab settings "/settings"

component App
  state pressed = 0
  state locked = false
  state allowBack = false
  action pick(name: string)
    nav = select(nav, name)
  action follow(url: string)
    nav = go(nav, url)
  action openDetail
    nav = push(nav, "/detail")
  action customBack
    pressed = pressed + 1
  action toggleLock
    locked = not locked
  action toggleAllow
    allowBack = not allowBack
  action openDialog
    showModal("confirm")
  view
    main viewport-fit="cover" navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%" position="relative"
      column position="absolute" inset=0
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0
                text e.url testId=`url-${e.id}`
                if e.name == "today"
                  button press=openDetail testId="open-detail"
                    text "Detail"
                if e.name == "detail"
                  if locked
                    button id="back" disabled=true press=customBack testId="detail-locked-back"
                      text "Back"
                if e.name == "settings"
                  button press=openDialog testId="open-dialog"
                    text "Dialog"
                  button press=toggleLock testId="toggle-lock"
                    text "Lock"
                  button press=toggleAllow testId="toggle-allow"
                    text "Allow"
                  if allowBack
                    button id="back" press=customBack testId="settings-back"
                      text "Custom Back"
                  if locked
                    button id="back" disabled=true press=customBack testId="settings-locked-back"
                      text "Locked Back"
      row role="tablist" appearance="none" position="absolute" left=0 right=0 bottom=0 height=56
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name) testId=`tab-${t.name}` flex=1 appearance="none"
            text t.name
      dialog id="confirm" role="alertdialog" aria-label="Confirm"
        text "Are you sure?"
        button commandfor="confirm" command="close" testId="close-dialog"
          text "Cancel"
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_requests();
    p.serve_windows(Box::new(DummySurfacePainter));
    p.serve_android_back(true);
    let tap = |p: &mut Presenter<()>, name: &str, t: f64| {
        let view = id(p, name).unwrap();
        p.dispatch_press(view, t, false);
        p.run_commands(|| ());
    };

    // Push /detail on today, then switch to the 3rd tab (settings).
    tap(&mut p, "open-detail", 1.);
    tap(&mut p, "tab-settings", 2.);
    assert_eq!(
        p.host().runner().selected_tab().as_deref(),
        Some("settings")
    );

    // 1. A dismissible dialog takes Back before switching tabs.
    tap(&mut p, "open-dialog", 3.);
    assert!(p.surface_takes_back());
    assert!(p.system_back(4.));
    assert!(!p.surface_takes_back());
    assert_eq!(
        p.host().runner().selected_tab().as_deref(),
        Some("settings"),
        "dialog dismissal keeps settings selected"
    );

    // 2. An enabled authored navigationBack control takes Back before switching tabs.
    tap(&mut p, "toggle-allow", 5.);
    assert!(p.system_back(6.));
    assert_eq!(slot(&p, "pressed"), 1.0);
    assert_eq!(
        p.host().runner().selected_tab().as_deref(),
        Some("settings")
    );
    tap(&mut p, "toggle-allow", 7.);

    // 3. A disabled navigationBack control at a tab's root yields to selecting the first tab.
    tap(&mut p, "toggle-lock", 8.);
    assert!(p.back_goes());
    assert!(p.system_back(9.));
    assert_eq!(
        p.host().runner().selected_tab().as_deref(),
        Some("today"),
        "disabled Back control at settings root yields to returning to today"
    );
    let router = p.host().runner().carry().router.unwrap().1;
    assert_eq!(
        exact_route::stack(&router)
            .iter()
            .map(|e| e.url.as_str())
            .collect::<Vec<_>>(),
        ["/", "/detail"],
        "today returns with its pushed detail route intact"
    );

    // 4. On a pushed route (/detail), a disabled navigationBack control still refuses Back.
    assert!(p.system_back(10.));
    let router = p.host().runner().carry().router.unwrap().1;
    assert_eq!(exact_route::depth(&router), 2, "refused pop keeps /detail");

    // Clear lock via settings, return to today's /detail, pop it, then leave the app.
    tap(&mut p, "tab-settings", 11.);
    tap(&mut p, "toggle-lock", 12.);
    assert!(p.system_back(13.));
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("today"));
    assert_eq!(
        exact_route::depth(&p.host().runner().carry().router.unwrap().1),
        2
    );
    assert!(p.system_back(14.));
    assert_eq!(
        exact_route::depth(&p.host().runner().carry().router.unwrap().1),
        1,
        "second Back pops /detail"
    );
    assert!(!p.back_goes());
    assert!(!p.system_back(15.), "third Back at today root leaves app");
}

#[test]
fn android_tab_root_back_across_page_shapes_and_duplicate_urls() {
    // 1. Single-stack layout (`for e in stack(nav)`, LLP 1039 §4), no tabpanels, no navigate handler.
    let single_stack = r#"routes nav
  tab today "/"
    detail "/detail"
  tab history "/history"
component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          text e.name
      row
        button press=pick("history") testId="tab-history"
          text "History"
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(single_stack),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_requests();
    p.serve_windows(Box::new(DummySurfacePainter));
    p.serve_android_back(true);
    let history = id(&p, "tab-history").unwrap();
    p.dispatch_press(history, 1., false);
    assert!(p.back_goes());
    // Also exercise hosted-back dispatch (kind 1, id 1).
    let layers = p.back_layers();
    assert!(layers.route && layers.takes(1, 1));
    assert_eq!(p.dispatched_back(1, 1, 2.), 1);
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("today"));
    assert!(!p.back_layers().route);

    // 2. Link tabs (`href="/history"`, selected `href="#"`).
    let link_tabs = r##"routes nav
  tab today "/"
  tab history "/history"
component App
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          text e.name
      row role="tablist" position="absolute" left=0 right=0 bottom=0 height=56
        link role="tab" href=(nav.tab == "today" ? "#" : "/") testId="tab-today" flex=1 height=56
          text "Today"
        link role="tab" href=(nav.tab == "history" ? "#" : "/history") testId="tab-history" flex=1 height=56
          text "History"
"##;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(link_tabs),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_android_back(true);
    p.frame();
    let history = id(&p, "tab-history").unwrap();
    p.tap(history).unwrap();
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("history"));
    assert!(p.back_goes());
    assert!(p.system_back(2.));
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("today"));

    // 2b. Visible `main` carries `navigationKey` and `navigate` and renders `top(nav).url`
    // directly with no keyed descendant route (Finding 1).
    let direct_root = r#"routes nav
  tab today "/"
    detail "/detail"
  tab history "/history"
component App
  action pick(name: string)
    nav = select(nav, name)
  action openDetail
    nav = push(nav, "/detail")
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%"
      text top(nav).url testId="url"
      button press=openDetail testId="push-detail"
        text "Detail"
      button press=pick("history") testId="tab-history"
        text "History"
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(direct_root),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_android_back(true);
    let history = id(&p, "tab-history").unwrap();
    p.dispatch_press(history, 1., false);
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("history"));
    assert!(p.back_goes(), "direct navigation root must take tab Back");
    assert!(p.system_back(2.), "direct navigation root must switch tabs");
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("today"));
    assert!(!p.back_goes());
    assert!(!p.system_back(3.));
    // Depth > 1 on a direct root with no keyed child still leaves Back to main's rule.
    let detail = id(&p, "push-detail").unwrap();
    p.dispatch_press(detail, 4., false);
    assert!(!p.back_goes());
    assert!(!p.system_back(5.));
    // Desktop host with direct root stays unchanged.
    p.serve_android_back(false);
    let history = id(&p, "tab-history").unwrap();
    p.dispatch_press(history, 6., false);
    assert!(!p.back_goes());
    assert!(!p.system_back(7.));

    // 3. Duplicate URL (`/history` pushed onto today, history at `/history` root) across handler forms.
    let dup_template = r#"routes nav
  tab today "/"
  tab history "/history"
component App
  state chosen = ""
  state asked = false
  derive beforeGo = go(nav, top(nav).url).tab
  derive peek = asked ? go(nav, "/history").tab : ""
  action pushDup
    nav = push(nav, "/history")
  action pickHistory
    nav = select(nav, "history")
  HANDLER
  view
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          text e.url
      button press=pushDup testId="push-dup"
        text "Dup"
      button press=pickHistory testId="pick-history"
        text "Hist"
"#;
    let cases = [
        (
            "go(nav, url)",
            "action follow(url: string)\n    nav = go(nav, url)",
            "today",
            "",
            "",
        ),
        (
            "go(nav, url + \"\")",
            "action follow(url: string)\n    nav = go(nav, url + \"\")",
            "today",
            "",
            "",
        ),
        (
            "go(back(nav), url)",
            "action follow(url: string)\n    nav = go(back(nav), url)",
            "today",
            "",
            "",
        ),
        (
            "let dest = go(nav, url)",
            "action follow(url: string)\n    let dest = go(nav, url)\n    chosen = dest.tab\n    nav = dest",
            "today",
            "history",
            "",
        ),
        (
            "guard reads pure go(nav, top(nav).url) then accepts",
            "action follow(url: string)\n    let tab = go(nav, top(nav).url).tab\n    chosen = tab\n    if tab == \"history\"\n      nav = go(nav, url)",
            "today",
            "history",
            "",
        ),
        (
            "guard reads pure go(nav, top(nav).url) and declines with nav = nav",
            "action follow(url: string)\n    let tab = go(nav, top(nav).url).tab\n    chosen = tab\n    if tab == \"history\"\n      nav = nav\n    else\n      nav = go(nav, url)",
            "history",
            "history",
            "",
        ),
        (
            "guard reads pure go(nav, top(nav).url) and skips assignment",
            "action follow(url: string)\n    let tab = go(nav, top(nav).url).tab\n    chosen = tab\n    if tab != \"history\"\n      nav = go(nav, url)",
            "history",
            "history",
            "",
        ),
        (
            "declining handler does not leak into derive",
            "action follow(url: string)\n    asked = url == \"/history\"",
            "history",
            "",
            "history",
        ),
        (
            "0-arg handler ignores delivered url",
            "action follow\n    nav = go(nav, \"/history\")",
            "history",
            "",
            "",
        ),
    ];
    for (label, handler, want_tab, want_chosen, want_peek) in cases {
        let src = dup_template.replace("HANDLER", handler);
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(&src),
            (),
            (400., 800.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{label}: {error:?}");
        p.serve_android_back(true);
        let dup = id(&p, "push-dup").unwrap();
        p.dispatch_press(dup, 1., false);
        let hist = id(&p, "pick-history").unwrap();
        p.dispatch_press(hist, 2., false);
        assert_eq!(
            p.host()
                .runner()
                .derive("beforeGo")
                .and_then(|v| v.as_str()),
            Some("history"),
            "{label}: pure derive before Back"
        );
        assert!(p.system_back(3.), "{label}");
        assert_eq!(
            p.host().runner().selected_tab().as_deref(),
            Some(want_tab),
            "{label}"
        );
        assert_eq!(
            p.host().runner().slot("chosen").and_then(|v| v.as_str()),
            Some(want_chosen),
            "{label}: chosen"
        );
        assert_eq!(
            p.host().runner().derive("peek").and_then(|v| v.as_str()),
            Some(want_peek),
            "{label}: peek derive"
        );
    }
}

fn configure_device(p: &mut Presenter<()>, tv: bool) {
    let device = Device {
        night: false,
        font_scale: 1.0,
        orientation: None,
        screen_reader: exact_runner::ScreenReader::Unknown,
        locale: "en-US".into(),
        rtl: false,
        hour24: false,
        reduced_motion: false,
        bold_text: false,
        high_contrast: false,
        touch: !tv,
        tv,
        touch_slop: 8.0,
        dates: String::new(),
        format_locale: String::new(),
    };
    assert!(p.set_device(&device).is_none());
    p.advance(16.);
}

#[test]
fn android_tv_escape_takes_back_before_tab_return() {
    let source = r#"routes nav
  tab today "/"
  tab history "/history"
component App
  state searching = false
  action pick(name: string)
    nav = select(nav, name)
  action follow(url: string)
    nav = go(nav, url)
  action openSearch
    searching = true
  action closeSearch
    searching = false
  view
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          text e.name
          if e.name == "history"
            button press=openSearch testId="open-search" width=120 height=40
              text "Search"
            if searching
              button aria-keyshortcuts="Escape" press=closeSearch testId="close-search" width=120 height=40
                text "Close search"
      row
        button press=pick("history") testId="tab-history" width=120 height=40
          text "History"
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (600., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    configure_device(&mut p, true);
    p.serve_android_back(true);
    let hist = id(&p, "tab-history").unwrap();
    p.dispatch_press(hist, 1., false);
    let open = id(&p, "open-search").unwrap();
    p.dispatch_press(open, 2., false);
    p.frame();
    assert_eq!(
        p.host().runner().slot("searching"),
        Some(&exact_runner::Value::Bool(true))
    );
    assert!(p.back_goes());
    // First Back closes search (TV Escape target) and keeps History selected.
    assert!(p.system_back(3.));
    assert_eq!(
        p.host().runner().slot("searching"),
        Some(&exact_runner::Value::Bool(false)),
        "TV Escape shortcut must run before tab return"
    );
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("history"));
    p.frame();
    // Second Back returns to Today.
    assert!(p.back_goes());
    assert!(p.system_back(4.));
    assert_eq!(p.host().runner().selected_tab().as_deref(), Some("today"));
    // Third Back leaves the app.
    assert!(!p.back_goes());
    assert!(!p.system_back(5.));
}

#[test]
fn differential_against_main_over_untabbed_and_tabbed_states() {
    let pair = |source: &str, tv: bool| -> (Presenter<()>, Presenter<()>) {
        let plan = crate::test_plan(source);
        let mk = |android: bool| {
            let (mut p, error) = Presenter::boot_with(
                &plan,
                (),
                (400., 800.),
                1.,
                PathBuf::new(),
                PainterChoice::Cpu,
            )
            .unwrap();
            assert!(error.is_none(), "{error:?}");
            p.serve_windows(Box::new(DummySurfacePainter));
            if tv {
                configure_device(&mut p, true);
            }
            p.serve_android_back(android);
            p.frame();
            p
        };
        (mk(false), mk(true))
    };

    // Part A: Untabbed app with hidden pushed stack and no keyed navigation root (Astra R5.2).
    let hidden_untabbed = r#"routes nav
  home "/"
    detail "/detail"
component App
  state viewTab = "home"
  action openDetail
    nav = push(nav, "/detail")
  action openSettings
    viewTab = "settings"
  view
    column width="100%" height="100%"
      text top(nav).url
      text viewTab
      button press=openDetail testId="open-detail"
        text "Detail"
      button press=openSettings testId="open-settings"
        text "Settings"
"#;
    for tv in [false, true] {
        let (mut main_p, mut and_p) = pair(hidden_untabbed, tv);
        for (step, target) in [
            ("initial", None),
            ("push detail", Some("open-detail")),
            ("local settings", Some("open-settings")),
        ] {
            if let Some(t) = target {
                let m = id(&main_p, t).unwrap();
                let a = id(&and_p, t).unwrap();
                main_p.dispatch_press(m, 1., false);
                and_p.dispatch_press(a, 1., false);
            }
            assert_eq!(
                main_p.back_goes(),
                and_p.back_goes(),
                "untabbed {step} tv={tv}"
            );
            assert_eq!(
                main_p.back_layers(),
                and_p.back_layers(),
                "untabbed {step} tv={tv}"
            );
            assert_eq!(
                main_p.system_back(2.),
                and_p.system_back(2.),
                "untabbed {step} tv={tv}"
            );
            assert_eq!(
                main_p.host().runner().carry().router,
                and_p.host().runner().carry().router,
                "untabbed {step} tv={tv}"
            );
        }
    }

    // Part B: Tabbed differential matrix — wherever main does not leave, Android matches main;
    // wherever main leaves, Android switches to first tab iff at a non-first tab root on a
    // visible non-WebView navigation root presenting that visit.
    let matrix = r#"routes nav
  tab today "/"
    detail "/detail"
  tab history "/history"
    sub "/history/sub"
component App
  state busy = false
  state searching = false
  state modal = false
  state lockBack = false
  state customBack = false
  state customCount = 0
  action pick(name: string)
    nav = select(nav, name)
  action pushTo(url: string)
    nav = push(nav, url)
  action follow(url: string)
    nav = go(nav, url)
  action toggleBusy
    busy = not busy
  action toggleSearch
    searching = not searching
  action closeSearch
    searching = false
  action toggleModal
    modal = not modal
  action toggleLock
    lockBack = not lockBack
  action toggleCustom
    customBack = not customBack
  action runCustom
    customCount = customCount + 1
  action openDialog
    showModal("dlg")
  view
    main inert=busy navigationKey=(modal ? "accounts" : `${top(nav).id}`) navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          text e.url
          if searching
            button aria-keyshortcuts="Escape" press=closeSearch testId="close-search" width=100 height=40
              text "Close search"
          if customBack
            button id="back" press=runCustom testId="custom-back" width=100 height=40
              text "Custom"
          if lockBack
            button id="back" disabled=true press=runCustom testId="locked-back" width=100 height=40
              text "Locked"
      if modal
        column navigationKey="accounts" position="absolute" inset=0
          text "Accounts"
      row
        button press=pick("history") testId="go-history"
          text "H"
        button press=pushTo("/detail") testId="push-detail"
          text "D"
        button press=pushTo("/history/sub") testId="push-sub"
          text "S"
        button press=toggleBusy testId="toggle-busy"
          text "B"
        button press=toggleSearch testId="toggle-search"
          text "F"
        button press=toggleModal testId="toggle-modal"
          text "M"
        button press=toggleLock testId="toggle-lock"
          text "L"
        button press=toggleCustom testId="toggle-custom"
          text "C"
        button press=openDialog testId="open-dialog"
          text "Dlg"
      dialog id="dlg" role="alertdialog" aria-label="Alert"
        text "Alert"
        button commandfor="dlg" command="close"
          text "Close"
"#;
    let scenarios: &[(&str, bool, &[&str], bool)] = &[
        ("today root phone", false, &[], false),
        ("today pushed phone", false, &["push-detail"], false),
        ("history root phone", false, &["go-history"], true),
        (
            "history pushed phone",
            false,
            &["go-history", "push-sub"],
            false,
        ),
        (
            "history root + dialog",
            false,
            &["go-history", "open-dialog"],
            false,
        ),
        (
            "history root + enabled back",
            false,
            &["go-history", "toggle-custom"],
            false,
        ),
        (
            "history root + disabled back",
            false,
            &["go-history", "toggle-lock"],
            true,
        ),
        (
            "history pushed + disabled back",
            false,
            &["go-history", "push-sub", "toggle-lock"],
            false,
        ),
        (
            "history root + non-router modal",
            false,
            &["go-history", "toggle-modal"],
            false,
        ),
        (
            "history root + inert main",
            false,
            &["go-history", "toggle-busy"],
            true,
        ),
        ("history root TV no search", true, &["go-history"], true),
        (
            "history root TV search open",
            true,
            &["go-history", "toggle-search"],
            false,
        ),
        ("today root TV search open", true, &["toggle-search"], false),
    ];
    for &(name, tv, ops, expect_tab_return) in scenarios {
        let (mut main_p, mut and_p) = pair(matrix, tv);
        for (i, op) in ops.iter().enumerate() {
            let t = (i + 1) as f64;
            let m = id(&main_p, op).unwrap();
            let a = id(&and_p, op).unwrap();
            main_p.dispatch_press(m, t, false);
            main_p.run_commands(|| ());
            main_p.frame();
            and_p.dispatch_press(a, t, false);
            and_p.run_commands(|| ());
            and_p.frame();
        }
        let main_goes = main_p.back_goes();
        let and_goes = and_p.back_goes();
        let main_taken = main_p.system_back(50.);
        let and_taken = and_p.system_back(50.);
        if expect_tab_return {
            assert!(!main_goes && !main_taken, "{name}: main must leave");
            assert!(and_goes && and_taken, "{name}: android must take Back");
            assert_eq!(
                and_p.host().runner().selected_tab().as_deref(),
                Some("today"),
                "{name}: android must return to first tab"
            );
        } else {
            assert_eq!(main_goes, and_goes, "{name}: back_goes must match main");
            assert_eq!(main_taken, and_taken, "{name}: system_back must match main");
            assert_eq!(
                main_p.host().runner().carry().router,
                and_p.host().runner().carry().router,
                "{name}: router state must match main"
            );
            assert_eq!(
                main_p.host().runner().slot("searching"),
                and_p.host().runner().slot("searching"),
                "{name}: searching state must match main"
            );
            assert_eq!(
                main_p.host().runner().slot("customCount"),
                and_p.host().runner().slot("customCount"),
                "{name}: customCount must match main"
            );
        }
    }

    // Part C: Keyed iframe as root (Astra R8.1) and unkeyed routes (Astra R4.2 / R9) match main
    // and never raise ArgumentType on the guest iframe's navigate handler.
    let iframe_root = r#"routes nav
  tab today "/"
  tab history "/history"
component App
  state guestCount = 0
  action guestNav(e: FrameNavigation)
    guestCount = guestCount + 1
  action pickHistory
    nav = select(nav, "history")
  view
    iframe "https://example.com/" navigationKey=`${top(nav).id}` navigate=guestNav width="100%" height="100%"
"#;
    let (mut main_p, mut and_p) = pair(iframe_root, false);
    for p in [&mut main_p, &mut and_p] {
        let receipt = p.host.runner_mut().act("pickHistory", vec![]).unwrap();
        let at_ms = p.host.now();
        assert_eq!(
            p.host
                .commit(&[exact_runner::Timed { at_ms, receipt }], None),
            None
        );
        assert_eq!(p.after_commit(), None);
    }
    assert_eq!(main_p.back_goes(), and_p.back_goes());
    assert_eq!(main_p.system_back(2.), and_p.system_back(2.));
    assert!(!crate::agent::handle(&mut and_p, r#"{"op":"logs"}"#).contains("ArgumentType"));

    let unkeyed_tabs = r#"routes nav
  tab today "/"
    detail "/detail"
  tab history "/history"
component App
  action openDetail
    nav = push(nav, "/detail")
  action pickHistory
    nav = select(nav, "history")
  view
    column width="100%" height="100%"
      text top(nav).url
      button press=openDetail testId="push-detail"
        text "D"
      button press=pickHistory testId="go-history"
        text "H"
"#;
    let (mut main_p, mut and_p) = pair(unkeyed_tabs, false);
    for op in ["push-detail", "go-history"] {
        let m = id(&main_p, op).unwrap();
        let a = id(&and_p, op).unwrap();
        main_p.dispatch_press(m, 1., false);
        and_p.dispatch_press(a, 1., false);
        assert_eq!(main_p.back_goes(), and_p.back_goes(), "unkeyed {op}");
        assert_eq!(
            main_p.system_back(2.),
            and_p.system_back(2.),
            "unkeyed {op}"
        );
    }
}

/// Issue #3610: an element whose `id` computes to "" names no control; system Back on an
/// unnamed root returns to the previous route without pressing it, while a named root still does.
#[test]
fn empty_id_on_pushed_route_is_not_pressed_by_system_back() {
    let page = |root_back: &str, named: bool| {
        format!(
            r#"routes nav
  home "/"
  next "/next"
component EmptyBack
  state named = {named}
  state zooms = 0
  action zoom
    zooms = zooms + 1
  action open
    nav = push(nav, "/next")
  view
    main testId="root" navigationKey=`${{top(nav).id}}`{root_back} width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${{e.id}}` position="absolute" inset=0
          text `route ${{e.name}}, zooms ${{zooms}}` testId="route"
          if e.name == "home"
            button "Open" press=open testId="card"
          else
            button "Photo" press=zoom id=(named ? "photo" : "") testId="photo"
"#
        )
    };
    for (root_back, named, pops, zooms) in [
        ("", false, true, 0.0),
        ("", true, true, 0.0),
        (" navigationBack=\"photo\"", true, false, 1.0),
    ] {
        let mut p = boot_source(&page(root_back, named));
        p.dispatch_press(id(&p, "card").unwrap(), 1., false);
        assert!(p.system_back(2.), "{root_back:?} named={named}");
        let router = p.host().runner().carry().router.unwrap().1;
        let top = &exact_route::top(&router).unwrap().name;
        assert_eq!(top == "home", pops, "{root_back:?} named={named}: {top}");
        assert_eq!(slot(&p, "zooms"), zooms, "{root_back:?} named={named}");
    }
}
