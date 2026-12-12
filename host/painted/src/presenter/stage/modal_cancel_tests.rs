//! Issue #3769: a refused modal route dismissal on Painted hosts (scrim tap or
//! downward drag past the lowest detent under `closedby="none"`, or system Back
//! refused by a disabled `navigationBack` control) keeps the sheet open and
//! dispatches `cancel` on the modal route so the app can present a confirmation
//! alert over it.
use super::tests::{after, id, phone_source, tap};
use crate::agent;
use crate::presenter::Presenter;

fn has(p: &Presenter<()>, name: &str) -> bool {
    !p.host().kernel().find_by_test_id(name).is_empty()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.5
}

const APP: &str = r##"routes nav
  home "/"
    edit "/edit"
    multi "/multi"

component App
  state dirty = true
  state backDisabled = false
  state cancels = 0
  state closed = 0

  action open(url: string)
    nav = push(nav, url)
  action makeClean
    dirty = false
  action makeDirty
    dirty = true
  action toggleBack
    backDisabled = not backDisabled
  action closeSheet
    closed = closed + 1
    nav = back(nav)
  action askToSave
    cancels = cancels + 1
    showModal("discard")
  action discardChanges
    dirty = false
    closed = closed + 1
    nav = back(nav)

  view
    main navigationKey=`${top(nav).id}` navigationBack="back" viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` testId="route-home" position="absolute" inset=0 background-color="#ffffff" padding=16 gap=8
            text `cancels=${cancels} closed=${closed}` testId="status"
            button press=open("/edit") testId="open-edit" height=40
              text "Edit"
            button press=open("/multi") testId="open-multi" height=40
              text "Multi"
            button press=makeClean testId="make-clean" height=40
              text "Clean"
            button press=toggleBack testId="toggle-back" height=40
              text "Toggle Back"
        if e.name == "edit"
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" closedby=(dirty ? "none" : "any") cancel=askToSave testId="route-edit" position="absolute" inset=0 padding=16 gap=8
            button id="back" press=closeSheet disabled=backDisabled testId="edit-back" height=40
              text "Cancel"
            text "Editing" testId="edit-body"
        if e.name == "multi"
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium large" navigationInitialDetent="large" closedby="none" cancel=askToSave testId="route-multi" position="absolute" inset=0 padding=16 gap=8
            button id="back" press=closeSheet testId="multi-back" height=40
              text "Cancel"
            text "Multi" testId="multi-body"
      dialog id="discard" role="alertdialog" aria-label="Discard changes?" testId="discard-alert"
        text "Unsaved changes will be lost."
        button press=discardChanges destructive=true commandfor="discard" command="close" testId="confirm-discard"
          text "Discard"
        button commandfor="discard" command="close" testId="confirm-keep"
          text "Keep editing"
"##;

fn slot_num(p: &mut Presenter<()>, name: &str) -> f64 {
    let json = serde_json::from_str::<serde_json::Value>(&agent::handle(p, r#"{"op":"state"}"#))
        .expect("state json");
    json["slots"][name].as_f64().unwrap_or(-1.0)
}

#[test]
fn closedby_none_scrim_tap_and_dismiss_drag_fire_cancel_and_open_alert() {
    let mut p = phone_source(APP);
    tap(&mut p, "open-edit");
    after(&mut p, 1000.0);
    assert!(has(&p, "route-edit"));

    // 1. Scrim tap on closedby="none" sheet stays open, logs refusal, and runs cancel=askToSave.
    let t = p.host().now();
    p.pointer_down(200., 100., t).unwrap();
    p.pointer_up(200., 100., t + 50.).unwrap();
    p.run_commands(|| ());
    assert!(
        has(&p, "route-edit"),
        "sheet stays open under closedby=none"
    );
    assert_eq!(slot_num(&mut p, "cancels"), 1.0);
    assert_eq!(slot_num(&mut p, "closed"), 0.0);
    assert!(
        p.surface_open(),
        "cancel handler opened the discard alert over the sheet"
    );
    assert!(p.system_back(p.host().now()), "Back dismisses the alert");
    p.run_commands(|| ());
    assert!(!p.surface_open());
    assert!(has(&p, "route-edit"));

    // 2. Downward drag past lowest detent under closedby="none" springs back and fires cancel.
    let (_, frame) = p.top_sheet().unwrap();
    let t = p.host().now();
    let y = frame.1 + 10.0;
    p.pointer_down(200., y, t).unwrap();
    p.pointer_move(200., y + 320., t + 40.).unwrap();
    p.pointer_up(200., y + 320., t + 80.).unwrap();
    p.run_commands(|| ());
    after(&mut p, 1000.0);
    assert!(has(&p, "route-edit"), "sheet stays open after refused drag");
    assert_eq!(slot_num(&mut p, "cancels"), 2.0);
    assert!(p.surface_open(), "refused drag opened the discard alert");
    let (_, rest) = p.top_sheet().unwrap();
    assert!(near(rest.1, frame.1), "sheet sprang back to medium detent");

    // 3. Cancelled touch (pointer_cancel) during a drag never fires cancel.
    assert!(p.system_back(p.host().now()));
    p.run_commands(|| ());
    let t = p.host().now();
    p.pointer_down(200., y, t).unwrap();
    p.pointer_move(200., y + 320., t + 40.).unwrap();
    p.pointer_cancel(t + 60.).unwrap();
    p.run_commands(|| ());
    after(&mut p, 1000.0);
    assert_eq!(
        slot_num(&mut p, "cancels"),
        2.0,
        "interrupted touch does not fire cancel"
    );
}

#[test]
fn multi_detent_drag_between_detents_does_not_fire_cancel() {
    let mut p = phone_source(APP);
    tap(&mut p, "open-multi");
    after(&mut p, 1000.0);
    let (_, large_frame) = p.top_sheet().unwrap();

    // Dragging down from large to medium settles on medium without firing cancel.
    let t = p.host().now();
    let y = large_frame.1 + 10.0;
    p.pointer_down(200., y, t).unwrap();
    p.pointer_move(200., y + 20., t + 16.).unwrap();
    p.pointer_move(200., y + 350., t + 80.).unwrap();
    p.pointer_up(200., y + 350., t + 200.).unwrap();
    p.run_commands(|| ());
    after(&mut p, 1000.0);
    assert!(has(&p, "route-multi"));
    assert_eq!(
        slot_num(&mut p, "cancels"),
        0.0,
        "settling on medium detent is not a refused dismissal"
    );
    let (_, medium_frame) = p.top_sheet().unwrap();
    assert!(
        medium_frame.1 > large_frame.1 + 100.0,
        "settled at medium detent"
    );

    // Dragging further down past medium (the lowest detent) attempts dismissal and fires cancel.
    let t = p.host().now();
    let my = medium_frame.1 + 10.0;
    p.pointer_down(200., my, t).unwrap();
    p.pointer_move(200., my + 20., t + 16.).unwrap();
    p.pointer_move(200., my + 340., t + 48.).unwrap();
    p.pointer_up(200., my + 340., t + 80.).unwrap();
    p.run_commands(|| ());
    after(&mut p, 1000.0);
    assert_eq!(slot_num(&mut p, "cancels"), 1.0);
    assert!(p.surface_open());
}

#[test]
fn disabled_back_refusal_fires_cancel_and_clean_dismissal_does_not() {
    // 1. Clean sheet (closedby="any") with disabled navigationBack: Back and scrim tap fire cancel.
    let mut p = phone_source(APP);
    tap(&mut p, "make-clean");
    tap(&mut p, "toggle-back");
    tap(&mut p, "open-edit");
    after(&mut p, 1000.0);
    assert!(has(&p, "route-edit"));

    assert!(p.system_back(p.host().now()));
    p.run_commands(|| ());
    assert!(has(&p, "route-edit"));
    assert_eq!(slot_num(&mut p, "cancels"), 1.0);
    assert!(p.surface_open(), "refused Back opened the discard alert");
    assert!(p.system_back(p.host().now()));
    p.run_commands(|| ());
    assert!(!p.surface_open());

    // Scrim tap under closedby="any" hits dismiss_sheet -> refused Back -> fires cancel once.
    let t = p.host().now();
    p.pointer_down(200., 100., t).unwrap();
    p.pointer_up(200., 100., t + 50.).unwrap();
    p.run_commands(|| ());
    assert!(has(&p, "route-edit"));
    assert_eq!(slot_num(&mut p, "cancels"), 2.0);
    assert!(p.surface_open());

    // 2. Clean sheet with enabled navigationBack: scrim tap closes cleanly without firing cancel.
    let mut p = phone_source(APP);
    tap(&mut p, "make-clean");
    tap(&mut p, "open-edit");
    after(&mut p, 1000.0);
    let _ = id(&p, "route-edit");
    let t = p.host().now();
    p.pointer_down(200., 100., t).unwrap();
    p.pointer_up(200., 100., t + 50.).unwrap();
    p.run_commands(|| ());
    assert!(!has(&p, "route-edit"), "clean scrim tap dismissed sheet");
    assert_eq!(
        slot_num(&mut p, "cancels"),
        0.0,
        "clean dismissal fires no cancel"
    );
    assert_eq!(slot_num(&mut p, "closed"), 1.0);
}

#[test]
fn non_finite_sheet_drag_coordinates_are_rejected_without_corrupting_gesture() {
    let mut p = phone_source(APP);
    tap(&mut p, "open-multi");
    after(&mut p, 1000.0);
    let (_, large_frame) = p.top_sheet().unwrap();

    // `pointer_down(NaN, y)` must fail without leaving a pending `Gesture::Drag`.
    let t = p.host().now();
    let y = large_frame.1 + 10.0;
    assert!(p.pointer_down(f32::NAN, y, t).is_err());
    assert!(!p.stage_drag_pending());
    assert!(p.stage_contact().is_none());

    // Start a real sheet drag past slop, then feed non-finite move/up samples:
    // they must return Err rather than pushing NaN into velocity/position or
    // falling through as Ok(false) into hover handling.
    p.pointer_down(200., y, t + 10.).unwrap();
    assert!(p.pointer_move(200., y + 20., t + 26.).unwrap());
    assert!(p.pointer_move(200., y + 60., t + 42.).unwrap());
    let (_, before_nan) = p.top_sheet().unwrap();
    assert!(before_nan.1.is_finite());

    assert!(p.pointer_move(200., f32::NAN, t + 58.).is_err());
    let (_, after_nan) = p.top_sheet().unwrap();
    assert_eq!(after_nan.1, before_nan.1);
    assert!(p.pointer_up(200., f32::NAN, t + 74.).is_err());

    // A valid move and release still finish the drag cleanly with finite geometry.
    assert!(p.pointer_move(200., y + 320., t + 90.).unwrap());
    assert!(p.pointer_up(200., y + 320., t + 180.).unwrap());
    after(&mut p, 1000.0);
    let (_, settled) = p.top_sheet().unwrap();
    assert!(settled.1.is_finite() && settled.1 > large_frame.1 + 100.0);
}
