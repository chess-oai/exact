//! Shared-`id` tree-order resolution and journaling in the top layer (#3364).
use super::*;

/// Two dialogs and two menus that end up with one computed `id` each: the
/// pair mounted later, first in the tree, and the pair mounted at boot.
const SHARED_ID: &str = r#"component App
  state name = "edit"
  state menu = "more"
  state early = false
  action reveal
    early = true
  view
    column
      button press=reveal testId="reveal" height=30
        text "Reveal"
      button commandfor=name command="show-modal" testId="ask" height=30
        text "Ask"
      if early
        dialog id=name role="alertdialog" aria-label="Early" testId="early"
          text "Early."
          button commandfor=name command="close"
            text "Cancel"
        column id=menu popover="auto" role="menu" testId="early-menu"
          button press=reveal popovertarget=menu popovertargetaction="hide"
            text "Early"
      dialog id=name role="alertdialog" aria-label="Late" testId="late"
        text "Late."
        button commandfor=name command="close"
          text "Cancel"
      column id=menu popover="auto" role="menu" testId="late-menu"
        button press=reveal popovertarget=menu popovertargetaction="hide"
          text "Late"
"#;

/// An `id` two mounted elements share names the first in tree order, as
/// `document.getElementById` takes it, whichever mounted first: for an
/// action's `showModal`, `close` and popover commands, which say so in the
/// journal, and for a button's `commandfor`.
#[test]
fn a_shared_id_names_the_first_in_tree_order_and_the_journal_says_so() {
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(SHARED_ID),
        (),
        (400., 800.),
        1.,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_windows(Box::new(Nothing));
    p.frame();
    p.tap(id(&p, "reveal")).unwrap();
    p.run_commands(|| ());
    p.frame();
    let (early, late) = (id(&p, "early"), id(&p, "late"));
    assert!(early > late, "the early dialog mounted after the late one");
    let shown = |p: &Presenter<()>| p.surface().map(|s| s.node);
    // The journal's line for `command` naming `name`, whatever its time.
    let said = |p: &Presenter<()>, command: &str, name: &str| {
        let line = format!(
            "{command} \"{name}\": 2 elements have that id; it names the first in tree order"
        );
        p.host().runner().journal().any(|l| l.ends_with(&line))
    };

    p.show_modal(&[Value::str("edit")], None);
    assert_eq!(shown(&p), Some(early));
    assert!(said(&p, "showModal", "edit"));
    p.close_modal(&[Value::str("edit")]);
    assert_eq!(shown(&p), None);
    assert!(said(&p, "close", "edit"));

    invoke(&mut p, "ask");
    assert_eq!(shown(&p), Some(early), "a button's commandfor too");
    p.close_modal(&[Value::str("edit")]);

    p.popover_command("showPopover", &[Value::str("more")]);
    p.run_commands(|| ());
    assert_eq!(shown(&p), Some(id(&p, "early-menu")));
    assert!(said(&p, "showPopover", "more"));
}

/// A painted popover that mounts later, first in the tree, and a dialog that
/// share one computed `id`.
const POPOVER_FIRST: &str = r#"component App
  state name = "edit"
  state early = false
  action reveal
    early = true
  view
    column
      button press=reveal testId="reveal" height=30
        text "Reveal"
      if early
        column id=name popover="manual" background-color="white" testId="early"
          text "Early."
      dialog id=name role="alertdialog" aria-label="Late" testId="late"
        text "Late."
        button commandfor=name command="close"
          text "Cancel"
"#;

/// `showModal` names the first in tree order and then asks whether it is a
/// dialog, as the web's `getElementById` and `showModal` do: a popover
/// first is refused, though a dialog later in the tree has the `id`.
#[test]
fn show_modal_refuses_a_popover_first_in_tree_order() {
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(POPOVER_FIRST),
        (),
        (400., 800.),
        1.,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_windows(Box::new(Nothing));
    p.frame();
    p.tap(id(&p, "reveal")).unwrap();
    p.run_commands(|| ());
    p.frame();
    p.show_modal(&[Value::str("edit")], None);
    assert_eq!(p.surface().map(|s| s.node), None);
    let refused = "showModal \"edit\" refused: no dialog or alertdialog popover has that id";
    let lines: Vec<_> = p.host().runner().journal().collect();
    assert!(lines.iter().any(|l| l.ends_with(refused)), "{lines:#?}");
}
