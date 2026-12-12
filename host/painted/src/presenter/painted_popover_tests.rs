//! Author-painted non-menu popovers on windowed shells without overlays
//! (Android; LLP 1035.001 D11, LLP 1115.001 D10, #3179).
use super::*;
use exact_runner::Value;

struct NoopPainter;

impl top::SurfacePainter for NoopPainter {
    fn record(
        &mut self,
        _size: (f32, f32),
        _scale: f32,
        _paint: &mut dyn FnMut(&mut dyn crate::paint::Backend),
    ) -> Vec<u32> {
        Vec::new()
    }
}

fn boot_plan(plan: &[u8]) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        plan,
        (),
        (360., 640.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_windows(Box::new(NoopPainter));
    p.frame();
    p
}

fn boot_windowed(source: &str) -> Presenter<()> {
    boot_plan(&crate::test_plan(source))
}

fn id(p: &Presenter<()>, test_id: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

fn named(p: &Presenter<()>, name: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_id(name)[0]).unwrap().id
}

fn text(p: &Presenter<()>, test_id: &str) -> String {
    let view = id(p, test_id);
    p.host
        .kernel()
        .node(view)
        .unwrap()
        .text_runs()
        .iter()
        .map(|r| &*r.text)
        .collect()
}

fn tap(p: &mut Presenter<()>, test_id: &str) {
    let view = id(p, test_id);
    p.tap(view).unwrap();
    p.run_commands(|| ());
    p.frame();
}

fn click(p: &mut Presenter<()>, test_id: &str, at: f64) {
    let (x, y, w, h) = p.rect_of(id(p, test_id)).expect("drawn");
    let (x, y) = (x + w / 2., y + h / 2.);
    p.pointer_down(x, y, at).unwrap();
    p.pointer_up(x, y, at + 50.).unwrap();
    p.run_commands(|| ());
    p.frame();
}

fn show_popover(p: &mut Presenter<()>, name: &str) {
    p.popover_command("showPopover", &[Value::str(name)]);
    p.run_commands(|| ());
    p.frame();
}

fn hide_popover(p: &mut Presenter<()>, name: &str) {
    p.popover_command("hidePopover", &[Value::str(name)]);
    p.run_commands(|| ());
    p.frame();
}

fn journal_lines(p: &Presenter<()>) -> Vec<String> {
    p.host.runner().journal().map(str::to_owned).collect()
}

fn count_journal(p: &Presenter<()>, needle: &str) -> usize {
    p.host
        .runner()
        .journal()
        .filter(|line| line.contains(needle))
        .count()
}

fn slot(p: &Presenter<()>, name: &str) -> Option<Value> {
    p.host.runner().slot(name).cloned()
}

/// Issue #3179 reproduction: the issue's `app.contract` on the windows
/// configuration opens its painted `popover="auto"` in the page and closes it
/// on Escape.
#[test]
fn issue_3179_painted_popover_opens_and_closes_on_escape() {
    let source = r##"component App
  state shown = "closed"
  state closes = 0
  action open
    showPopover("note")
  action toggled(event: ToggleEvent)
    shown = event.newState
    if event.newState == "closed"
      closes = closes + 1
  view
    main viewport-fit="cover" width="100%" height="100%" background-color="#ffffff"
      column padding="80px 24px" gap=20
        text "Open the note" press=open testId="open" font-size=20 color="#111827"
        text `${shown}, closed ${closes} times` testId="state" font-size=16 color="#111827"
        column id="note" popover="auto" toggle=toggled position="absolute" left=24 top=220 width=240 padding=16 border-radius=12 background-color="#1f2937" testId="note"
          text "A note of the app's own" color="#ffffff" font-size=16
"##;
    let mut p = boot_windowed(source);
    assert_eq!(text(&p, "state"), "closed, closed 0 times");

    tap(&mut p, "open");
    assert_eq!(
        text(&p, "state"),
        "open, closed 0 times",
        "journal: {:?}",
        journal_lines(&p)
    );
    assert!(p.surface().is_none(), "no native surface window");
    assert_eq!(p.alert_root(), Some(named(&p, "note")));
    assert!(
        p.rect_of(id(&p, "note")).is_some(),
        "note is painted on screen"
    );
    assert_eq!(count_journal(&p, "refused"), 0);

    let note = id(&p, "note");
    p.type_key(note, "Escape", "Escape", true, false).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert!(p.alert_root().is_none());
    assert_eq!(text(&p, "state"), "closed, closed 1 times");
}

/// On a windowed shell without overlays: Back closes an `auto` painted popover
/// and keeps the route; a press outside closes it and reaches what is under it;
/// a `background-image` surface opens the same way; and a `popover="manual"`
/// card stays open through Back and a press outside.
#[test]
fn painted_popover_back_outside_press_and_manual_persistence() {
    let source = r##"routes nav
  home "/"
    detail "/detail"
component App
  state shown = "closed"
  state closes = 0
  state pokes = 0
  action goDetail
    nav = push(nav, "/detail")
  action openNote
    showPopover("note")
  action openGrad
    showPopover("grad")
  action openPinned
    showPopover("pinned")
  action poke
    pokes = pokes + 1
  action toggled(event: ToggleEvent)
    shown = event.newState
    if event.newState == "closed"
      closes = closes + 1
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%" background-color="#ffffff"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 padding=20 gap=12
          text e.name testId=`route-${e.name}`
          if e.name == "home"
            button press=goDetail testId="go-detail" width=120 height=36
              text "Detail"
            button press=openNote testId="open-home" width=120 height=36
              text "Open note"
            button press=openGrad testId="open-grad" width=120 height=36
              text "Open grad"
            button press=openPinned testId="open-pinned-home" width=120 height=36
              text "Open pinned"
            button press=poke testId="poke" width=120 height=36
              text "Poke"
          if e.name == "detail"
            button press=openNote testId="open-detail" width=120 height=36
              text "Open on detail"
            button press=openPinned testId="open-pinned-detail" width=120 height=36
              text "Open pinned"
            button press=poke testId="poke-detail" width=120 height=36
              text "Poke detail"
      column id="note" popover="auto" toggle=toggled position="absolute" left=24 top=320 width=200 padding=12 background-color="#1f2937" testId="note"
        text "Card" color="#ffffff"
      column id="grad" popover="auto" position="absolute" left=24 top=320 width=200 padding=12 background-image="linear-gradient(#1f2937, #111827)" testId="grad"
        text "Gradient card" color="#ffffff"
      column id="pinned" popover="manual" position="absolute" left=24 top=420 width=200 padding=12 background-color="#1f2937" testId="pinned"
        text "Pinned card" color="#ffffff"
"##;
    let mut p = boot_windowed(source);

    // Push a route, open the auto card, and verify Back closes the card without
    // popping the route.
    tap(&mut p, "go-detail");
    assert_eq!(text(&p, "route-detail"), "detail");
    tap(&mut p, "open-detail");
    assert_eq!(p.alert_root(), Some(named(&p, "note")));
    assert_eq!(slot(&p, "shown"), Some(Value::str("open")));
    assert!(p.back_goes());
    assert!(p.system_back(1.0));
    p.run_commands(|| ());
    p.frame();
    assert!(p.alert_root().is_none(), "Back closed the popover");
    assert_eq!(slot(&p, "shown"), Some(Value::str("closed")));
    assert_eq!(slot(&p, "closes"), Some(Value::Number(1.)));
    assert_eq!(
        p.host.kernel().find_by_test_id("route-detail").len(),
        1,
        "Back kept the route"
    );

    // Next Back pops the route.
    assert!(p.system_back(2.0));
    p.run_commands(|| ());
    p.frame();
    assert!(p.host.kernel().find_by_test_id("route-detail").is_empty());

    // A pointer press outside the auto card closes it AND runs the pressable
    // underneath.
    tap(&mut p, "open-home");
    assert_eq!(p.alert_root(), Some(named(&p, "note")));
    click(&mut p, "poke", 10.0);
    assert!(p.alert_root().is_none(), "outside press closed the popover");
    assert_eq!(slot(&p, "shown"), Some(Value::str("closed")));
    assert_eq!(slot(&p, "closes"), Some(Value::Number(2.)));
    assert_eq!(slot(&p, "pokes"), Some(Value::Number(1.)));

    // Addressed tap on another pressable also closes it and runs the pressable.
    tap(&mut p, "open-home");
    assert_eq!(p.alert_root(), Some(named(&p, "note")));
    tap(&mut p, "poke");
    assert!(p.alert_root().is_none());
    assert_eq!(slot(&p, "pokes"), Some(Value::Number(2.)));

    // A surface painted via `background-image` opens in the page too.
    tap(&mut p, "open-grad");
    assert_eq!(p.alert_root(), Some(named(&p, "grad")));
    assert!(p.system_back(200.0));
    p.run_commands(|| ());
    p.frame();
    assert!(p.alert_root().is_none());

    // A `popover="manual"` card stays open through Back and outside presses.
    tap(&mut p, "open-pinned-home");
    assert_eq!(p.alert_root(), Some(named(&p, "pinned")));
    assert!(!p.back_goes(), "manual popover does not take Back");
    assert!(!p.system_back(300.0));
    p.run_commands(|| ());
    p.frame();
    assert_eq!(
        p.alert_root(),
        Some(named(&p, "pinned")),
        "manual card stayed open through Back"
    );
    click(&mut p, "poke", 400.0);
    assert_eq!(slot(&p, "pokes"), Some(Value::Number(3.)));
    assert_eq!(
        p.alert_root(),
        Some(named(&p, "pinned")),
        "manual card stayed open through outside press"
    );
    hide_popover(&mut p, "pinned");
    assert!(p.alert_root().is_none());
}

/// While a native modal alert or an in-page painted modal dialog is open,
/// showing a painted non-menu popover keeps the modal dialog open and stacks
/// the popover in the page's top layer; a non-modal `popover="auto"
/// role="alertdialog"` or native menu is replaced as an `auto` popover (#3179).
#[test]
fn painted_popover_stacks_with_alert_or_modal_without_closing_it() {
    let source = r##"component App
  state shown = "closed"
  state closes = 0
  state noteEvents = 0
  state manualEvents = 0
  state modalClosed = 0
  state popAlertClosed = 0
  state paintedClosed = 0
  action askConfirm
    showModal("confirm")
  action askPopAlert
    showPopover("pop-alert")
  action askPaintedModal
    showModal("painted-modal")
  action openNote
    showPopover("note")
  action openQuiet
    showPopover("quiet")
  action openManual
    showPopover("manual-note")
  action onNoteToggle(event: ToggleEvent)
    noteEvents = noteEvents + 1
    shown = event.newState
    if event.newState == "closed"
      closes = closes + 1
  action onManualToggle(event: ToggleEvent)
    manualEvents = manualEvents + 1
  action onConfirmClose
    modalClosed = modalClosed + 1
  action onPopAlertToggle(event: ToggleEvent)
    if event.newState == "closed"
      popAlertClosed = popAlertClosed + 1
  action onPaintedClose
    paintedClosed = paintedClosed + 1
  action noop
    closes = closes
  view
    column width=360 height=640 padding=16 gap=12
      button press=askConfirm testId="ask-confirm" width=140 height=36
        text "Confirm"
      button press=askPopAlert testId="ask-pop-alert" width=140 height=36
        text "Pop alert"
      button press=askPaintedModal testId="ask-painted-modal" width=140 height=36
        text "Painted modal"
      button popovertarget="menu" testId="open-menu" width=140 height=36
        text "Menu"
      dialog id="confirm" role="alertdialog" close=onConfirmClose aria-label="Delete?"
        text "This cannot be undone."
        button press=noop commandfor="confirm" command="close"
          text "Delete"
        button commandfor="confirm" command="close"
          text "Cancel"
      column id="pop-alert" popover="auto" role="alertdialog" toggle=onPopAlertToggle aria-label="Notice"
        text "Check this first."
        button popovertarget="pop-alert" popovertargetaction="hide"
          text "OK"
      dialog id="painted-modal" background-color="#fff4f4" padding=16 width=260 close=onPaintedClose
        text "Painted modal"
        button press=openNote testId="modal-open-note" width=120 height=36
          text "Open note"
        button press=openQuiet testId="modal-open-quiet" width=120 height=36
          text "Open quiet"
        button commandfor="painted-modal" command="close" testId="modal-close" width=120 height=36
          text "Close"
      column id="menu" popover="auto" role="menu"
        button press=noop
          text "Item one"
        button press=noop
          text "Item two"
      column id="note" popover="auto" toggle=onNoteToggle position="absolute" left=24 top=220 width=240 padding=16 background-color="#1f2937" testId="note"
        text "Note with toggle" color="#ffffff"
      column id="quiet" popover="auto" position="absolute" left=24 top=220 width=240 padding=16 background-color="#1f2937" testId="quiet"
        text "Note without toggle" color="#ffffff"
      column id="manual-note" popover="manual" toggle=onManualToggle position="absolute" left=24 top=300 width=240 padding=16 background-color="#1f2937" testId="manual-note"
        text "Manual note" color="#ffffff"
"##;
    let mut p = boot_windowed(source);

    // 1. Native `showModal` confirmation open in the window slot: painted
    // popovers open in the page without closing the modal confirmation.
    tap(&mut p, "ask-confirm");
    assert_eq!(
        p.surface().map(|s| (s.kind, s.node)),
        Some((top::SurfaceKind::Alert, named(&p, "confirm")))
    );
    show_popover(&mut p, "note");
    assert_eq!(
        count_journal(&p, "refused"),
        0,
        "journal: {:?}",
        journal_lines(&p)
    );
    assert_eq!(
        p.surface().map(|s| s.node),
        Some(named(&p, "confirm")),
        "confirmation stayed open"
    );
    assert_eq!(slot(&p, "modalClosed"), Some(Value::Number(0.)));
    assert_eq!(slot(&p, "noteEvents"), Some(Value::Number(1.)));
    assert_eq!(slot(&p, "shown"), Some(Value::str("open")));
    assert_eq!(slot(&p, "closes"), Some(Value::Number(0.)));
    assert_eq!(p.alert_roots(), vec![named(&p, "note")]);
    assert!(p.top_inert(named(&p, "note")));

    show_popover(&mut p, "quiet");
    assert_eq!(count_journal(&p, "refused"), 0);
    assert_eq!(p.surface().map(|s| s.node), Some(named(&p, "confirm")));
    assert_eq!(slot(&p, "modalClosed"), Some(Value::Number(0.)));
    assert_eq!(slot(&p, "shown"), Some(Value::str("closed")));
    assert_eq!(slot(&p, "closes"), Some(Value::Number(1.)));
    assert_eq!(p.alert_roots(), vec![named(&p, "quiet")]);

    // Back dismisses the newer popover first while keeping the confirmation open.
    assert!(p.system_back(0.5));
    p.run_commands(|| ());
    p.frame();
    assert!(p.alert_roots().is_empty());
    assert_eq!(p.surface().map(|s| s.node), Some(named(&p, "confirm")));
    assert_eq!(slot(&p, "modalClosed"), Some(Value::Number(0.)));

    // A `popover="manual"` opens as an in-page manual overlay without closing
    // the open confirmation, and stays inert behind it (#3617).
    show_popover(&mut p, "manual-note");
    assert_eq!(p.surface().map(|s| s.node), Some(named(&p, "confirm")));
    assert_eq!(slot(&p, "modalClosed"), Some(Value::Number(0.)));
    assert_eq!(slot(&p, "manualEvents"), Some(Value::Number(1.)));
    assert_eq!(p.alert_roots(), vec![named(&p, "manual-note")]);
    assert!(p.top_inert(named(&p, "manual-note")));
    hide_popover(&mut p, "manual-note");
    assert!(p.alert_roots().is_empty());

    assert!(p.system_back(1.0));
    p.run_commands(|| ());
    p.frame();
    assert!(p.surface().is_none());
    assert_eq!(slot(&p, "modalClosed"), Some(Value::Number(1.)));

    // 2. Native `popover="auto" role="alertdialog"` (`modal == false`) is an
    // `auto` popover, so another `popover="auto"` replaces it.
    tap(&mut p, "ask-pop-alert");
    assert_eq!(
        p.surface().map(|s| (s.kind, s.node)),
        Some((top::SurfaceKind::Alert, named(&p, "pop-alert")))
    );
    show_popover(&mut p, "note");
    assert_eq!(count_journal(&p, "refused"), 0);
    assert!(
        p.surface().is_none(),
        "auto alertdialog popover was replaced"
    );
    assert_eq!(slot(&p, "popAlertClosed"), Some(Value::Number(1.)));
    assert_eq!(p.alert_roots(), vec![named(&p, "note")]);
    hide_popover(&mut p, "note");
    assert!(p.alert_roots().is_empty());

    // 3. Painted modal dialog open in the page (`alert_inert()`): painted
    // popovers open above it without closing the modal dialog.
    tap(&mut p, "ask-painted-modal");
    assert!(p.surface().is_none());
    assert!(p.alert_inert());
    assert_eq!(p.alert_root(), Some(named(&p, "painted-modal")));

    tap(&mut p, "modal-open-note");
    assert_eq!(count_journal(&p, "refused"), 0);
    assert!(p.alert_inert());
    assert_eq!(p.alert_root(), Some(named(&p, "painted-modal")));
    assert_eq!(
        p.alert_roots(),
        vec![named(&p, "painted-modal"), named(&p, "note")]
    );
    assert!(p.top_inert(named(&p, "note")));
    assert_eq!(slot(&p, "paintedClosed"), Some(Value::Number(0.)));

    tap(&mut p, "modal-open-quiet");
    assert_eq!(count_journal(&p, "refused"), 0);
    assert!(p.alert_inert());
    assert_eq!(p.alert_root(), Some(named(&p, "painted-modal")));
    assert_eq!(
        p.alert_roots(),
        vec![named(&p, "painted-modal"), named(&p, "quiet")]
    );
    assert_eq!(slot(&p, "paintedClosed"), Some(Value::Number(0.)));

    // Back closes only the stacked popover, leaving the modal dialog open.
    assert!(p.system_back(1.5));
    p.run_commands(|| ());
    p.frame();
    assert_eq!(p.alert_roots(), vec![named(&p, "painted-modal")]);
    assert_eq!(slot(&p, "paintedClosed"), Some(Value::Number(0.)));

    show_popover(&mut p, "manual-note");
    assert!(p.alert_inert());
    assert_eq!(p.alert_root(), Some(named(&p, "painted-modal")));
    assert!(p.alert_roots().contains(&named(&p, "manual-note")));
    assert!(p.top_inert(named(&p, "manual-note")));
    assert_eq!(slot(&p, "paintedClosed"), Some(Value::Number(0.)));
    hide_popover(&mut p, "manual-note");

    tap(&mut p, "modal-close");
    assert!(!p.alert_inert());
    assert!(p.alert_root().is_none());
    assert_eq!(slot(&p, "paintedClosed"), Some(Value::Number(1.)));

    // 4. A native menu in the window slot is neither an alert nor modal, so a
    // painted popover replaces it and opens cleanly.
    tap(&mut p, "open-menu");
    assert_eq!(
        p.surface().map(|s| (s.kind, s.node)),
        Some((top::SurfaceKind::Menu, named(&p, "menu")))
    );
    show_popover(&mut p, "note");
    assert!(p.surface().is_none(), "menu was replaced");
    assert_eq!(p.alert_root(), Some(named(&p, "note")));
    assert_eq!(slot(&p, "shown"), Some(Value::str("open")));
}

/// An unpainted non-menu popover is refused with the amended message; a painted
/// `role="menu"` popover of button rows stays a native menu; an unavailable
/// painted popover reports a popover refusal rather than a `showModal` refusal.
#[test]
fn unpainted_popover_refused_and_painted_menu_stays_native() {
    let source = r##"component App
  state picked = ""
  action pick(name: string)
    picked = name
  action openBare
    showPopover("bare")
  action openInert
    showPopover("inert-note")
  view
    column width=360 height=640 padding=16 gap=12
      button press=openBare testId="open-bare" width=140 height=36
        text "Bare"
      button popovertarget="painted-menu" testId="open-painted-menu" width=140 height=36
        text "Painted menu"
      button press=openInert testId="open-inert" width=140 height=36
        text "Inert"
      column id="bare" popover="auto" position="absolute" left=24 top=220 width=200 padding=12
        text "No background written"
      column id="painted-menu" popover="auto" role="menu" background-color="#1f2937"
        button press=pick("a") popovertarget="painted-menu" popovertargetaction="hide"
          text "Alpha"
        button press=pick("b") popovertarget="painted-menu" popovertargetaction="hide"
          text "Beta"
      column id="inert-note" popover="auto" inert=true background-color="#1f2937" padding=12
        text "Unavailable"
"##;
    let mut p = boot_windowed(source);

    tap(&mut p, "open-bare");
    assert!(p.surface().is_none());
    assert!(p.alert_root().is_none());
    assert_eq!(
        count_journal(
            &p,
            "popover \"bare\" refused: this host presents an alert-shaped alertdialog (text, one cancel, at most three buttons), an authored dialog and a menu popover (button rows); this host presents an authored popover only when its author painted its surface (a background colour or image, LLP 1035.001 D11); a chooser and an unpainted popover that is no menu are not built (LLP 1115.001 D10)"
        ),
        1,
        "journal: {:?}",
        journal_lines(&p)
    );

    tap(&mut p, "open-painted-menu");
    assert_eq!(
        p.surface().map(|s| (s.kind, s.node)),
        Some((top::SurfaceKind::Menu, named(&p, "painted-menu")))
    );
    assert!(p.alert_root().is_none());

    assert!(p.system_back(1.0));
    p.run_commands(|| ());
    p.frame();
    assert!(p.surface().is_none());

    tap(&mut p, "open-inert");
    assert!(p.surface().is_none());
    assert!(p.alert_root().is_none());
    assert_eq!(
        count_journal(
            &p,
            "popover \"inert-note\" refused: no available popover has that id"
        ),
        1,
        "journal: {:?}",
        journal_lines(&p)
    );
    assert_eq!(count_journal(&p, "showModal"), 0);
}

/// When an alert or modal dialog is open and an initially unpainted popover
/// activates a background class in its eager `toggle` handler, `present` opens
/// it in the page while keeping the alert or modal dialog open (#3179).
#[test]
fn toggle_painted_popover_opens_while_alert_or_modal_is_open() {
    let source = r##"style Painted
  background-color="#1f2937"

component App
  state autoState = "closed"
  state autoCloses = 0
  state autoPainted = false
  state manualState = "closed"
  state manualCloses = 0
  state manualPainted = false
  action askConfirm
    showModal("confirm")
  action askPaintedModal
    showModal("painted-modal")
  action onAutoToggle(event: ToggleEvent)
    autoState = event.newState
    autoPainted = event.newState == "open"
    if event.newState == "closed"
      autoCloses = autoCloses + 1
  action onManualToggle(event: ToggleEvent)
    manualState = event.newState
    manualPainted = event.newState == "open"
    if event.newState == "closed"
      manualCloses = manualCloses + 1
  action noop
    autoCloses = autoCloses
  view
    column width=360 height=640 padding=16 gap=12
      button press=askConfirm testId="ask-confirm" width=140 height=36
        text "Confirm"
      button press=askPaintedModal testId="ask-painted-modal" width=140 height=36
        text "Painted modal"
      dialog id="confirm" role="alertdialog" aria-label="Delete?"
        text "This cannot be undone."
        button press=noop commandfor="confirm" command="close"
          text "Delete"
        button commandfor="confirm" command="close"
          text "Cancel"
      dialog id="painted-modal" background-color="#fff4f4" padding=16 width=260
        text "Painted modal"
        button commandfor="painted-modal" command="close" testId="modal-close" width=120 height=36
          text "Close"
      column id="lazy-auto" popover="auto" toggle=onAutoToggle class=(autoPainted ? Painted : none) position="absolute" left=24 top=220 width=240 padding=16 testId="lazy-auto"
        text "Painted on toggle" color="#ffffff"
      column id="lazy-manual" popover="manual" toggle=onManualToggle class=(manualPainted ? Painted : none) position="absolute" left=24 top=300 width=240 padding=16 testId="lazy-manual"
        text "Manual painted on toggle" color="#ffffff"
"##;
    let plan = crate::test_plan(source);

    // 1. Native confirmation open, then `auto` popover paints itself in `toggle`.
    let mut p = boot_plan(&plan);
    tap(&mut p, "ask-confirm");
    assert_eq!(
        p.surface().map(|s| (s.kind, s.node)),
        Some((top::SurfaceKind::Alert, named(&p, "confirm")))
    );
    show_popover(&mut p, "lazy-auto");
    assert_eq!(
        count_journal(&p, "refused"),
        0,
        "journal: {:?}",
        journal_lines(&p)
    );
    assert_eq!(
        p.surface().map(|s| s.node),
        Some(named(&p, "confirm")),
        "confirmation stayed open"
    );
    assert_eq!(p.alert_roots(), vec![named(&p, "lazy-auto")]);
    assert!(p.top_inert(named(&p, "lazy-auto")));
    assert_eq!(slot(&p, "autoState"), Some(Value::str("open")));
    assert_eq!(slot(&p, "autoCloses"), Some(Value::Number(0.)));

    // 2. Native confirmation open, then `manual` popover opens in the page
    // without closing the confirmation and stays inert behind it (#3617).
    let mut p = boot_plan(&plan);
    tap(&mut p, "ask-confirm");
    assert_eq!(
        p.surface().map(|s| (s.kind, s.node)),
        Some((top::SurfaceKind::Alert, named(&p, "confirm")))
    );
    show_popover(&mut p, "lazy-manual");
    assert_eq!(
        count_journal(&p, "refused"),
        0,
        "journal: {:?}",
        journal_lines(&p)
    );
    assert_eq!(
        p.surface().map(|s| s.node),
        Some(named(&p, "confirm")),
        "confirmation stayed open for manual popover"
    );
    assert_eq!(p.alert_roots(), vec![named(&p, "lazy-manual")]);
    assert!(p.top_inert(named(&p, "lazy-manual")));
    assert_eq!(slot(&p, "manualState"), Some(Value::str("open")));
    assert_eq!(slot(&p, "manualCloses"), Some(Value::Number(0.)));

    // 3. In-page painted modal dialog open, then `auto` popover paints itself in `toggle`.
    let mut p = boot_plan(&plan);
    tap(&mut p, "ask-painted-modal");
    assert!(p.alert_inert());
    assert_eq!(p.alert_root(), Some(named(&p, "painted-modal")));
    show_popover(&mut p, "lazy-auto");
    assert_eq!(
        count_journal(&p, "refused"),
        0,
        "journal: {:?}",
        journal_lines(&p)
    );
    assert_eq!(
        p.alert_roots(),
        vec![named(&p, "painted-modal"), named(&p, "lazy-auto")]
    );
    assert!(p.top_inert(named(&p, "lazy-auto")));
    assert_eq!(slot(&p, "autoState"), Some(Value::str("open")));
    assert_eq!(slot(&p, "autoCloses"), Some(Value::Number(0.)));

    // 4. With no alert or modal open (fresh presenter), the toggle-painted popover opens cleanly.
    let mut p = boot_plan(&plan);
    show_popover(&mut p, "lazy-auto");
    assert_eq!(p.alert_root(), Some(named(&p, "lazy-auto")));
    assert_eq!(slot(&p, "autoState"), Some(Value::str("open")));
    assert_eq!(slot(&p, "autoCloses"), Some(Value::Number(0.)));
}

/// A painted `role="menu"` or `role="listbox"` popover whose button rows mount
/// in its opening `toggle` handler (#1877) still opens as a native menu from
/// inside an open painted modal, matching base behavior. If it mounts no rows,
/// it is still refused instead of opening in the page. An unroled lazy painted
/// card is still refused early without closing an open confirmation.
#[test]
fn painted_lazy_menu_from_modal_preserves_native_menu_path() {
    let source = r##"component App
  state picked = ""
  state menuOpen = false
  state listOpen = false
  state manualMenuOpen = false
  state emptyOpen = false
  state emptyManualOpen = false
  state lazyCardEvents = 0
  state confirmClosed = 0
  action pick(v: string)
    picked = v
  action askConfirm
    showModal("confirm")
  action askPaintedModal
    showModal("painted-modal")
  action onConfirmClose
    confirmClosed = confirmClosed + 1
  action onMenuToggle(e: ToggleEvent)
    menuOpen = e.newState == "open"
  action onListToggle(e: ToggleEvent)
    listOpen = e.newState == "open"
  action onManualMenuToggle(e: ToggleEvent)
    manualMenuOpen = e.newState == "open"
  action onEmptyToggle(e: ToggleEvent)
    emptyOpen = e.newState == "open"
  action onEmptyManualToggle(e: ToggleEvent)
    emptyManualOpen = e.newState == "open"
  action onLazyCardToggle(e: ToggleEvent)
    lazyCardEvents = lazyCardEvents + 1
  action noop
    confirmClosed = confirmClosed
  view
    column width=360 height=640 padding=16 gap=8
      button press=askConfirm testId="ask-confirm" width=140 height=36
        text "Confirm"
      button press=askPaintedModal testId="ask-painted-modal" width=140 height=36
        text "Painted modal"
      dialog id="confirm" role="alertdialog" close=onConfirmClose aria-label="Delete?"
        text "This cannot be undone."
        button press=noop commandfor="confirm" command="close"
          text "Delete"
        button commandfor="confirm" command="close"
          text "Cancel"
      dialog id="painted-modal" background-color="#fff4f4" padding=16 width=260
        text "Painted modal"
        button popovertarget="lazy-menu" testId="open-lazy-menu" width=140 height=32
          text "Lazy menu"
        button popovertarget="lazy-list" testId="open-lazy-list" width=140 height=32
          text "Lazy list"
        button popovertarget="lazy-manual-menu" testId="open-lazy-manual-menu" width=140 height=32
          text "Lazy manual menu"
        button popovertarget="empty-menu" testId="open-empty-menu" width=140 height=32
          text "Empty menu"
        button popovertarget="empty-manual-menu" testId="open-empty-manual-menu" width=140 height=32
          text "Empty manual menu"
      column id="lazy-menu" popover="auto" role="menu" toggle=onMenuToggle background-color="#1f2937"
        if menuOpen
          button press=pick("MenuRow") popovertarget="lazy-menu" popovertargetaction="hide" testId="menu-row"
            text "MenuRow"
      column id="lazy-list" popover="auto" role="listbox" toggle=onListToggle background-color="#1f2937" aria-label="Fruit"
        if listOpen
          button press=pick("Apple") popovertarget="lazy-list" popovertargetaction="hide" role="option" testId="apple"
            text "Apple"
          button press=pick("Pear") popovertarget="lazy-list" popovertargetaction="hide" role="option" testId="pear"
            text "Pear"
      column id="lazy-manual-menu" popover="manual" role="menu" toggle=onManualMenuToggle background-color="#1f2937"
        if manualMenuOpen
          button press=pick("ManualRow") popovertarget="lazy-manual-menu" popovertargetaction="hide" testId="manual-row"
            text "ManualRow"
      column id="empty-menu" popover="auto" role="menu" toggle=onEmptyToggle background-color="#1f2937"
        if emptyOpen
          text "Not a menu"
      column id="empty-manual-menu" popover="manual" role="menu" toggle=onEmptyManualToggle background-color="#1f2937"
        if emptyManualOpen
          text "Not a manual menu"
      column id="quiet-empty-menu" popover="auto" role="menu" background-color="#1f2937"
        text "No toggle"
      column id="lazy-card" popover="auto" toggle=onLazyCardToggle background-color="#1f2937"
        if lazyCardEvents > 0
          text "Lazy card"
"##;
    let plan = crate::test_plan(source);

    // 1. Painted `role="menu"` mounting a button row on `toggle` from inside a painted modal.
    let mut p = boot_plan(&plan);
    tap(&mut p, "ask-painted-modal");
    assert!(p.alert_inert());
    tap(&mut p, "open-lazy-menu");
    let shown = p
        .surface()
        .expect("painted lazy role=\"menu\" must open as a native menu");
    assert_eq!(shown.kind, top::SurfaceKind::Menu);
    assert_eq!(shown.node, named(&p, "lazy-menu"));
    let titles: Vec<&str> = shown.plan.rows().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, vec!["MenuRow"]);
    assert_eq!(slot(&p, "menuOpen"), Some(Value::Bool(true)));
    assert_eq!(count_journal(&p, "refused"), 0);
    tap(&mut p, "menu-row");
    assert!(p.surface().is_none());
    assert_eq!(slot(&p, "picked"), Some(Value::str("MenuRow")));
    assert_eq!(slot(&p, "menuOpen"), Some(Value::Bool(false)));

    // 2. Painted `role="listbox"` mounting option button rows on `toggle` from inside a painted modal.
    let mut p = boot_plan(&plan);
    tap(&mut p, "ask-painted-modal");
    tap(&mut p, "open-lazy-list");
    let shown = p
        .surface()
        .expect("painted lazy role=\"listbox\" must open as a native menu");
    assert_eq!(shown.kind, top::SurfaceKind::Menu);
    let titles: Vec<&str> = shown.plan.rows().map(|r| r.title.as_str()).collect();
    assert_eq!(titles, vec!["Apple", "Pear"]);
    assert_eq!(count_journal(&p, "refused"), 0);

    // 3. Painted `popover="manual" role="menu"` never opens as a dismissible shell menu (#3617):
    // it opens as an in-page manual overlay while keeping the painted modal open and inert.
    let mut p = boot_plan(&plan);
    tap(&mut p, "ask-painted-modal");
    tap(&mut p, "open-lazy-manual-menu");
    assert!(p.surface().is_none());
    assert!(p.alert_inert());
    assert_eq!(p.alert_root(), Some(named(&p, "painted-modal")));
    assert!(p.alert_roots().contains(&named(&p, "lazy-manual-menu")));
    assert!(p.top_inert(named(&p, "lazy-manual-menu")));
    assert_eq!(count_journal(&p, "refused"), 0);

    // 4. Painted `role="menu"` that mounts no rows opens as a painted popover
    // above the painted modal while keeping the modal open (#3179).
    let mut p = boot_plan(&plan);
    tap(&mut p, "ask-painted-modal");
    tap(&mut p, "open-empty-menu");
    assert!(p.surface().is_none());
    assert_eq!(
        p.alert_roots(),
        vec![named(&p, "painted-modal"), named(&p, "empty-menu")]
    );
    assert_eq!(slot(&p, "emptyOpen"), Some(Value::Bool(true)));
    assert_eq!(
        count_journal(&p, "refused"),
        0,
        "journal: {:?}",
        journal_lines(&p)
    );

    // 5. Painted `popover="manual" role="menu"` that mounts no rows opens as a manual overlay
    // while keeping the painted modal open and inert (#3617).
    let mut p = boot_plan(&plan);
    tap(&mut p, "ask-painted-modal");
    tap(&mut p, "open-empty-manual-menu");
    assert!(p.surface().is_none());
    assert!(p.alert_inert());
    assert_eq!(p.alert_root(), Some(named(&p, "painted-modal")));
    assert!(p.alert_roots().contains(&named(&p, "empty-manual-menu")));
    assert!(p.top_inert(named(&p, "empty-manual-menu")));
    assert_eq!(slot(&p, "emptyManualOpen"), Some(Value::Bool(true)));
    assert_eq!(count_journal(&p, "refused"), 0);

    // 6. Painted `role="menu"` with no `toggle` listener and no rows opens in
    // the page while keeping an open confirmation intact.
    let mut p = boot_plan(&plan);
    tap(&mut p, "ask-confirm");
    show_popover(&mut p, "quiet-empty-menu");
    assert_eq!(p.surface().map(|s| s.node), Some(named(&p, "confirm")));
    assert_eq!(slot(&p, "confirmClosed"), Some(Value::Number(0.)));
    assert_eq!(p.alert_roots(), vec![named(&p, "quiet-empty-menu")]);
    assert_eq!(count_journal(&p, "refused"), 0);

    // 7. An unroled lazy painted card opens in the page while keeping an open confirmation intact.
    let mut p = boot_plan(&plan);
    tap(&mut p, "ask-confirm");
    show_popover(&mut p, "lazy-card");
    assert_eq!(p.surface().map(|s| s.node), Some(named(&p, "confirm")));
    assert_eq!(slot(&p, "confirmClosed"), Some(Value::Number(0.)));
    assert_eq!(slot(&p, "lazyCardEvents"), Some(Value::Number(1.)));
    assert_eq!(p.alert_roots(), vec![named(&p, "lazy-card")]);
    assert_eq!(count_journal(&p, "refused"), 0);
}

#[test]
fn surface_json_lists_every_open_painted_popover_and_narrows_to_active_modal() {
    let mut p = boot_windowed(
        r##"component App
  view
    column
      button popovertarget="man" testId="open-man"
        text "Manual"
      button popovertarget="auto" testId="open-auto"
        text "Auto"
      button commandfor="dlg" command="show-modal" testId="open-dlg"
        text "Dialog"
      column id="man" popover="manual" background-color="#f0f0f0"
        button testId="man-btn"
          text "Manual action"
      column id="auto" popover="auto" background-color="#ffffff"
        button testId="auto-btn"
          text "Auto action"
      dialog id="dlg" background-color="#ffffff"
        button commandfor="dlg" command="close" testId="dlg-close"
          text "Close"
"##,
    );
    let open_nodes = |v: &serde_json::Value| -> Vec<ViewId> {
        v["open"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["node"].as_u64().unwrap() as ViewId)
            .collect()
    };
    tap(&mut p, "open-man");
    tap(&mut p, "open-auto");
    let (man, auto) = (named(&p, "man"), named(&p, "auto"));
    let both = p.surface_json();
    assert_eq!(both["node"], auto);
    assert_eq!(both["modal"], false);
    assert_eq!(open_nodes(&both), vec![man, auto]);

    // A modal dialog is all `access_tree` walks, so `open` narrows to it.
    tap(&mut p, "open-dlg");
    let dlg = named(&p, "dlg");
    let modal = p.surface_json();
    assert_eq!(modal["node"], dlg);
    assert_eq!(modal["modal"], true);
    assert_eq!(open_nodes(&modal), vec![dlg]);
}

/// On Android (and desktop overlays), an author-painted popover without
/// `role="menu"` / `role="listbox"` opens as the author's card in the page even
/// when all of its children are buttons, and a popover with text beside a
/// button never drops the text to become a button-only native menu
/// (expo/exact#3179). Unpainted button-only popovers and painted `role="menu"`
/// popovers with menu rows remain native menus.
#[test]
fn painted_card_of_buttons_and_text_beside_button_open_in_page() {
    let source = r##"component App
  state picked = ""
  action pick(name: string)
    picked = name
  view
    column width=360 height=640 padding=16 gap=10
      button popovertarget="button-card" testId="open-button-card" width=180 height=36
        text "Button card"
      button popovertarget="text-and-button" testId="open-text-and-button" width=180 height=36
        text "Text and button"
      button popovertarget="bare-text-and-button" testId="open-bare-mixed" width=180 height=36
        text "Bare mixed"
      button popovertarget="bare-menu" testId="open-bare-menu" width=180 height=36
        text "Bare menu"
      button popovertarget="extra-text-menu" testId="open-extra-text-menu" width=180 height=36
        text "Extra text menu"
      box contextPopover="context-card" testId="sentence" width=180 height=36
        text "Long-press sentence"
      column id="button-card" popover="auto" position="absolute" left=24 top=340 background-color="#1f2937" padding=12 gap=8 width=220 testId="button-card"
        button press=pick("highlight") popovertarget="button-card" popovertargetaction="hide" testId="card-highlight" height=36
          text "Highlight"
        button press=pick("copy") popovertarget="button-card" popovertargetaction="hide" testId="card-copy" height=36
          text "Copy"
      column id="text-and-button" popover="auto" background-color="#1f2937" padding=12 gap=8 width=220 testId="text-and-button"
        text "A word's definition" testId="card-note" color="#ffffff"
        button press=pick("listen") testId="card-listen" height=36
          text "Listen"
      column id="bare-text-and-button" popover="auto"
        text "Unpainted note" testId="bare-note"
        button press=pick("bare-ok") popovertarget="bare-text-and-button" popovertargetaction="hide" testId="bare-ok"
          text "OK"
      column id="bare-menu" popover="auto"
        button press=pick("cut") popovertarget="bare-menu" popovertargetaction="hide"
          text "Cut"
        hr
        button press=pick("paste") popovertarget="bare-menu" popovertargetaction="hide"
          text "Paste"
      column id="extra-text-menu" popover="auto" role="menu" background-color="#1f2937" padding=12 gap=8 width=220
        text "Heading" testId="menu-heading" color="#ffffff"
        text "Second line breaks menu shape" testId="menu-extra" color="#ffffff"
        button press=pick("extra") testId="menu-extra-btn" height=36
          text "Act"
      row id="context-card" popover="auto" background-color="#111827" padding=8 gap=8 width=200 testId="context-card"
        button press=pick("ctx-a") popovertarget="context-card" popovertargetaction="hide" testId="ctx-a" height=32
          text "Mark"
        button press=pick("ctx-b") popovertarget="context-card" popovertargetaction="hide" testId="ctx-b" height=32
          text "Share"
"##;
    let plan = crate::test_plan(source);

    // 1. Windowed (Android): painted card of buttons opens in-page, not native menu.
    let mut p = boot_plan(&plan);
    tap(&mut p, "open-button-card");
    assert!(
        p.surface().is_none(),
        "painted card must not open as native menu"
    );
    assert_eq!(p.alert_root(), Some(named(&p, "button-card")));
    assert!(p.rect_of(id(&p, "card-highlight")).is_some());
    assert!(p.rect_of(id(&p, "card-copy")).is_some());
    tap(&mut p, "card-copy");
    assert_eq!(slot(&p, "picked"), Some(Value::str("copy")));
    assert!(p.alert_root().is_none());

    // 2. Painted contextPopover of buttons opens in-page at the long-press point.
    let (sx, sy, sw, sh) = p.rect_of(id(&p, "sentence")).unwrap();
    assert!(p.long_press(sx + sw / 2., sy + sh / 2., 10.));
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.surface().is_none(),
        "painted context card must stay in-page"
    );
    assert_eq!(p.alert_root(), Some(named(&p, "context-card")));
    tap(&mut p, "ctx-a");
    assert_eq!(slot(&p, "picked"), Some(Value::str("ctx-a")));

    // 3. Painted card with text beside a button shows BOTH text and button in-page.
    tap(&mut p, "open-text-and-button");
    assert!(
        p.surface().is_none(),
        "text beside button is not a native menu"
    );
    assert_eq!(p.alert_root(), Some(named(&p, "text-and-button")));
    assert!(
        p.rect_of(id(&p, "card-note"))
            .is_some_and(|r| r.2 > 0. && r.3 > 0.),
        "text beside button must be laid out and painted"
    );
    assert!(
        p.rect_of(id(&p, "card-listen"))
            .is_some_and(|r| r.2 > 0. && r.3 > 0.),
        "button beside text must be laid out and painted"
    );
    let names: Vec<String> = p.access_tree().0.into_iter().map(|n| n.name).collect();
    assert!(
        names.iter().any(|n| n.contains("A word's definition"))
            && names.iter().any(|n| n == "Listen"),
        "both text and button must appear in access tree: {names:?}"
    );
    tap(&mut p, "card-listen");
    assert_eq!(slot(&p, "picked"), Some(Value::str("listen")));
    assert!(p.system_back(20.));
    p.run_commands(|| ());
    p.frame();

    // 4. Unpainted popover with text beside a button is NOT coerced to a button-only menu.
    tap(&mut p, "open-bare-mixed");
    assert!(p.surface().is_none());
    assert!(p.alert_root().is_none());
    assert_eq!(
        count_journal(&p, "popover \"bare-text-and-button\" refused"),
        1
    );

    // 5. Unpainted button-only popover (with hr) still opens as a native menu.
    tap(&mut p, "open-bare-menu");
    assert_eq!(
        p.surface().map(|s| (s.kind, s.node)),
        Some((top::SurfaceKind::Menu, named(&p, "bare-menu")))
    );
    assert!(p.system_back(30.));
    p.run_commands(|| ());
    p.frame();

    // 6. Painted `role="menu"` with a second text row falls back in-page instead of dropping it.
    tap(&mut p, "open-extra-text-menu");
    assert!(p.surface().is_none());
    assert_eq!(p.alert_root(), Some(named(&p, "extra-text-menu")));
    assert!(p.rect_of(id(&p, "menu-heading")).is_some());
    assert!(p.rect_of(id(&p, "menu-extra")).is_some());
    assert!(p.rect_of(id(&p, "menu-extra-btn")).is_some());

    // 7. Desktop overlays also keep painted cards in-page and show both text and button for mixed popovers.
    let mut p = boot_plan(&plan);
    p.serve_overlays();
    p.frame();
    tap(&mut p, "open-button-card");
    assert!(p.surface().is_none());
    assert_eq!(p.alert_root(), Some(named(&p, "button-card")));
    tap(&mut p, "open-bare-mixed");
    assert!(p.surface().is_none());
    assert_eq!(p.alert_root(), Some(named(&p, "bare-text-and-button")));
    assert!(p.rect_of(id(&p, "bare-note")).is_some());
    assert!(p.rect_of(id(&p, "bare-ok")).is_some());
}

/// Outside light-dismiss on an in-page popover waits for a completed tap on
/// `pointer_up` (matching Chromium / HTML) rather than closing on finger-down,
/// so starting a scroll or drag leaves the popover open (expo/exact#3179).
#[test]
fn outside_press_closes_in_page_popover_only_on_completed_tap() {
    let source = r##"component App
  state word = ""
  state closes = 0
  state pokes = 0
  action define(w: string)
    word = w
    showPopover("card")
  action poke
    pokes = pokes + 1
  action toggled(event: ToggleEvent)
    if event.newState == "closed"
      closes = closes + 1
  view
    column width=360 height=640 padding=16 gap=12
      button popovertarget="card" testId="invoker" width=140 height=36
        text "Toggle card"
      button press=define("alpha") testId="word-a" width=140 height=36
        text "Alpha"
      button press=define("beta") testId="word-b" width=140 height=36
        text "Beta"
      button press=poke testId="poke" width=140 height=36
        text "Poke"
      column id="card" popover="auto" toggle=toggled position="absolute" left=24 top=320 width=220 height=80 padding=12 background-color="#1f2937" testId="card"
        text `Card: ${word}` color="#ffffff" testId="card-text"
"##;
    let mut p = boot_windowed(source);
    p.set_pointer_kind(PointerKind::Touch);

    let center = |p: &mut Presenter<()>, tid: &str| {
        let view = id(p, tid);
        let (x, y, w, h) = p.rect_of(view).expect("drawn");
        (x + w / 2., y + h / 2.)
    };
    let card = named(&p, "card");

    // 1. Finger-down outside does NOT close the popover; `pointer_cancel`
    //    (as Android sends when scrolling takes the touch) keeps it open.
    tap(&mut p, "word-a");
    assert_eq!(p.alert_root(), Some(card));
    let (px, py) = center(&mut p, "poke");
    p.pointer_down(px, py, 10.).unwrap();
    p.run_commands(|| ());
    assert_eq!(
        p.alert_root(),
        Some(card),
        "finger-down outside must not close popover"
    );
    assert_eq!(slot(&p, "closes"), Some(Value::Number(0.)));
    p.pointer_cancel(20.).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert_eq!(
        p.alert_root(),
        Some(card),
        "cancelled scroll start must keep popover open"
    );
    assert_eq!(slot(&p, "pokes"), Some(Value::Number(0.)));

    // 2. Touch drag past slop outside (even returning to origin before lift)
    //    keeps the popover open.
    p.pointer_down(px, py, 30.).unwrap();
    p.pointer_move(px, py + 40., 40.).unwrap();
    p.pointer_move(px, py, 50.).unwrap();
    p.pointer_up(px, py, 60.).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert_eq!(
        p.alert_root(),
        Some(card),
        "drag past slop must keep popover open"
    );
    assert_eq!(slot(&p, "pokes"), Some(Value::Number(0.)));

    // 3. Android reader touch with non-zero crossing keeps the popover open.
    p.reader_touch_with_crossing(0, (px, py), "touch", (70., 70.), None)
        .unwrap();
    p.reader_touch_with_crossing(2, (px, py + 24.), "touch", (80., 80.), Some(4))
        .unwrap();
    p.reader_touch_with_crossing(1, (px, py + 24.), "touch", (90., 90.), Some(4))
        .unwrap();
    p.run_commands(|| ());
    p.frame();
    assert_eq!(
        p.alert_root(),
        Some(card),
        "reader scroll crossing must keep popover open"
    );

    // 4. Completed touch tap outside (within slop) closes the popover on up AND
    //    activates the button underneath.
    p.pointer_down(px, py, 100.).unwrap();
    assert_eq!(p.alert_root(), Some(card), "still open on finger-down");
    p.pointer_up(px + 1., py + 1., 120.).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.alert_root().is_none(),
        "completed tap outside closes popover"
    );
    assert_eq!(slot(&p, "closes"), Some(Value::Number(1.)));
    assert_eq!(slot(&p, "pokes"), Some(Value::Number(1.)));

    // 5. Completed tap on a second word closes the old opening and re-opens on
    //    the second word in one tap.
    tap(&mut p, "word-a");
    assert_eq!(slot(&p, "word"), Some(Value::str("alpha")));
    let (bx, by) = center(&mut p, "word-b");
    p.pointer_down(bx, by, 140.).unwrap();
    assert_eq!(p.alert_root(), Some(card));
    p.pointer_up(bx, by, 160.).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert_eq!(p.alert_root(), Some(card), "word-b reopened the card");
    assert_eq!(slot(&p, "word"), Some(Value::str("beta")));
    // Closing and reopening the same popover in one turn coalesces its queued
    // toggle task (HTML's popover toggle event coalescing), so closes stays 1.
    assert_eq!(slot(&p, "closes"), Some(Value::Number(1.)));

    // 6. Completed tap on empty viewport space (`contact == None`) closes on up.
    p.pointer_down(340., 600., 180.).unwrap();
    assert_eq!(
        p.alert_root(),
        Some(card),
        "empty-space down must not close yet"
    );
    p.pointer_up(340., 600., 200.).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.alert_root().is_none(),
        "empty-space completed tap closes popover"
    );

    // 6b. Reader lift-only crossings (`contact == None`) keep the popover open,
    //     while a sub-slop reader lift (`Some(0)`) still dismisses even past local slop.
    p.set_pointer_kind(PointerKind::Touch);
    tap(&mut p, "word-a");
    assert_eq!(p.alert_root(), Some(card));
    for (i, crossing) in [4, 32, 64].into_iter().enumerate() {
        let t = 201. + i as f64 * 4.;
        p.reader_touch_with_crossing(0, (340., 600.), "touch", (t, t), None)
            .unwrap();
        p.reader_touch_with_crossing(1, (340., 624.), "touch", (t + 2., t + 2.), Some(crossing))
            .unwrap();
        p.run_commands(|| ());
        p.frame();
        assert_eq!(
            p.alert_root(),
            Some(card),
            "reader lift crossing {crossing} must keep popover open"
        );
    }
    p.reader_touch_with_crossing(0, (340., 600.), "touch", (214., 214.), None)
        .unwrap();
    p.reader_touch_with_crossing(1, (340., 612.), "touch", (216., 216.), Some(0))
        .unwrap();
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.alert_root().is_none(),
        "sub-slop reader lift (crossing=0) still dismisses popover"
    );

    // 7. Mouse drag starting inside popover and releasing outside (and vice
    //    versa) keeps the popover open (HTML `sameTarget`); invoker click
    //    toggles closed once without double-firing.
    p.set_pointer_kind(PointerKind::Mouse);
    tap(&mut p, "word-a");
    assert_eq!(p.alert_root(), Some(card));
    let (cx, cy) = center(&mut p, "card");
    p.pointer_down(cx, cy, 220.).unwrap();
    p.pointer_move(px, py, 230.).unwrap();
    p.pointer_up(px, py, 240.).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert_eq!(
        p.alert_root(),
        Some(card),
        "drag from inside to outside keeps popover open"
    );

    p.pointer_down(px, py, 250.).unwrap();
    p.pointer_move(cx, cy, 260.).unwrap();
    p.pointer_up(cx, cy, 270.).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert_eq!(
        p.alert_root(),
        Some(card),
        "drag from outside to inside keeps popover open"
    );

    let (ix, iy) = center(&mut p, "invoker");
    p.pointer_down(ix, iy, 280.).unwrap();
    assert_eq!(
        p.alert_root(),
        Some(card),
        "invoker down keeps popover open"
    );
    p.pointer_up(ix, iy, 300.).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.alert_root().is_none(),
        "invoker click toggles popover closed once"
    );
}

#[path = "painted_popover_stack_tests.rs"]
mod stack_tests;
