//! A drag's position while it hovers (LLP 1094.000 D18): `dragover` at the
//! painted presenter's frame.
use super::tests::{booted, frame_at, log, text};
use super::*;

/// A list that logs where a drag is over it (LLP 1094.000 D18): its
/// offsets, its point from the viewport and the answer for it, with a
/// nested node of its own that takes drops, and a node below that hears
/// `dragover` alone.
fn hover_list() -> Presenter<()> {
    booted(
        r#"component App
  state log = ""
  action listed(e: DragEvent)
    log = `${log}list ${e.offsetX},${e.offsetY},${e.clientX},${e.clientY},${e.dropEffect};`
  action plained(e: DragEvent)
    log = `${log}plain ${e.offsetY},${e.dropEffect}${e.shiftKey ? ",shift" : ""};`
  action took(e: DragEvent)
    log = `${log}drop;`
  action nested(e: DragEvent)
    log = `${log}nested;`
  view
    column width=300 height=200
      column testId="list" width=300 height=120 dragover=listed drop=took
        box testId="nested" width=100 height=40 drop=nested
      column testId="plain" width=300 height=80 dragover=plained
"#,
    )
}

#[test]
fn a_node_hears_where_a_drag_is_once_a_frame_and_only_when_it_changes() {
    let mut p = hover_list();
    let held = KeyModifiers::default();
    p.drag_over((150., 80.), held);
    assert_eq!(log(&p), "", "nothing before the frame");
    frame_at(&mut p, 16.);
    assert_eq!(log(&p), "list 150,80,150,80,copy;");
    // The same point again: nothing changed, nothing is sent
    p.drag_over((150., 80.), held);
    frame_at(&mut p, 32.);
    assert_eq!(log(&p), "list 150,80,150,80,copy;");
    // Two reports in one frame: the latest
    p.drag_over((150., 90.), held);
    p.drag_over((150., 100.), held);
    frame_at(&mut p, 48.);
    assert_eq!(
        log(&p),
        "list 150,80,150,80,copy;list 150,100,150,100,copy;"
    );
    // Over the nested node that takes drops, the list's answer is none
    p.drag_over((50., 20.), held);
    frame_at(&mut p, 64.);
    assert!(log(&p).ends_with("list 50,20,50,20,none;"), "{}", log(&p));
    // Below the list: the node that hears `dragover` alone joins the chain, at its own offsets
    p.drag_over((150., 150.), held);
    frame_at(&mut p, 80.);
    assert!(log(&p).ends_with("plain 30,none;"), "{}", log(&p));
    // A leave ends the visit: no later frame sends anything
    let before = log(&p);
    p.drag_left();
    frame_at(&mut p, 96.);
    assert_eq!(log(&p), before);
    // A modifier alone changes the record
    p.drag_over((150., 150.), held);
    frame_at(&mut p, 112.);
    let before = log(&p);
    let shift = KeyModifiers {
        shift: true,
        ..Default::default()
    };
    p.drag_over((150., 150.), shift);
    frame_at(&mut p, 128.);
    assert_eq!(&log(&p)[before.len()..], "plain 30,none,shift;");
}

#[test]
fn a_host_that_asks_again_at_the_same_point_owes_no_frame() {
    let mut p = hover_list();
    let held = KeyModifiers::default();
    p.drag_over((150., 80.), held);
    frame_at(&mut p, 16.);
    assert_eq!(log(&p), "list 150,80,150,80,copy;");
    // The handler's commit finds the drag again once, and then nothing moves
    frame_at(&mut p, 24.);
    assert!(!p.drag_needs_frame(), "a still drag asks for no frame");
    // Linux asks at each turn, Windows at each repeated `DragOver`: nothing moved, so nothing asks for a frame
    for _ in 0..3 {
        p.drag_over((150., 80.), held);
    }
    assert!(!p.drag_needs_frame(), "a still drag asks for no frame");
    // An offer that changes owes a look: a source that allows no copy answers none
    p.drag_offer(false, false);
    assert!(p.drag_needs_frame());
    frame_at(&mut p, 32.);
    assert_eq!(log(&p), "list 150,80,150,80,copy;list 150,80,150,80,none;");
}

#[test]
fn a_scroll_under_a_still_drag_finds_it_again_and_then_asks_for_nothing() {
    let mut p = booted(
        r#"component App
  state log = ""
  action moved(e: DragEvent)
    log = `${log}${e.offsetY};`
  view
    scroll testId="list" width=300 height=200 overflow-y="scroll"
      column width=300 height=600 dragover=moved
"#,
    );
    let list = {
        let kernel = p.host.kernel();
        kernel
            .node_by_key(kernel.find_by_test_id("list")[0])
            .unwrap()
            .id
    };
    p.frame();
    let held = KeyModifiers::default();
    p.drag_over((150., 100.), held);
    frame_at(&mut p, 16.);
    assert_eq!(log(&p), "100;");
    // A scroll the drag did not make (a key, the agent's `scroll`): the next frames find the drag again
    p.scroll_to(list, (0., 50.));
    for i in 2..=4 {
        frame_at(&mut p, 16. * f64::from(i));
    }
    assert_eq!(log(&p), "100;150;");
    assert!(!p.drag_needs_frame(), "nothing moves, nothing asks");
}

#[test]
fn the_agents_held_drag_is_found_again_after_a_commit() {
    let mut p = booted(
        r#"component App
  state top = 0
  state log = ""
  action lower
    top = 20
  action moved(e: DragEvent)
    log = `${log}${e.offsetY};`
  view
    column width=300 height=200
      button testId="go" press=lower height=20
        text "go"
      column testId="list" width=300 height=150 margin-top=top dragover=moved
"#,
    );
    let (go, list) = {
        let kernel = p.host.kernel();
        let id = |name| {
            kernel
                .node_by_key(kernel.find_by_test_id(name)[0])
                .unwrap()
                .id
        };
        (id("go"), id("list"))
    };
    p.frame();
    let request = serde_json::json!({"dragenter": [], "text": "Fuji", "at": [150, 80]});
    p.agent_drag(Some(list), &request).unwrap();
    assert_eq!(log(&p), "80;");
    p.tap(go).unwrap();
    for i in 1..=4 {
        frame_at(&mut p, 1000. + 16. * f64::from(i));
    }
    assert_eq!(log(&p), "80;60;", "the list moved down under the held drag");
}

#[test]
fn a_paused_drag_looks_no_more_until_it_is_reported_again() {
    let mut p = hover_list();
    let held = KeyModifiers::default();
    p.drag_over((150., 80.), held);
    frame_at(&mut p, 16.);
    assert_eq!(log(&p), "list 150,80,150,80,copy;");
    // Android's exit, which it ends on a later turn: no frame, no look
    p.drag_paused();
    assert!(!p.drag_needs_frame());
    p.drag_offer(true, true);
    frame_at(&mut p, 32.);
    assert_eq!(log(&p), "list 150,80,150,80,copy;");
    // Reported again at the same point: the visit went on, so the same record is not heard again
    p.drag_over((150., 80.), held);
    frame_at(&mut p, 48.);
    assert_eq!(log(&p), "list 150,80,150,80,copy;");
}

#[test]
fn the_look_goes_out_at_a_display_frame_only() {
    let mut p = hover_list();
    let held = KeyModifiers::default();
    p.drag_over((150., 80.), held);
    // The Canvas reader's input turns before the display's callback send nothing, however many there are
    p.reader_clock(10., true, false);
    p.drag_over((150., 90.), held);
    p.reader_clock(12., true, false);
    assert_eq!(log(&p), "");
    p.reader_clock(16., true, true);
    assert_eq!(log(&p), "list 150,90,150,90,copy;", "once, the latest");
}

#[test]
fn every_record_is_taken_before_any_crossing_handler_runs() {
    let mut p = booted(
        r#"component App
  state pad = 0
  state log = ""
  action innerIn(e: DragEvent)
    pad = 20
    log = `${log}inner ${e.offsetY};`
  action outerIn(e: DragEvent)
    log = `${log}outer ${e.offsetY};`
  view
    column width=300 height=200 padding-top=pad dragenter=outerIn
      box width=300 height=150 dragenter=innerIn
"#,
    );
    p.frame();
    p.drag_over((150., 80.), KeyModifiers::default());
    assert_eq!(
        log(&p),
        "inner 80;outer 80;",
        "the inner enter's padding moves nothing the outer heard"
    );
}

#[test]
fn the_agents_new_payload_ends_its_held_drag_first() {
    let mut p = booted(
        r#"component App
  state log = ""
  action entered(e: DragEvent)
    log = `${log}enter;`
  action left(e: DragEvent)
    log = `${log}leave;`
  view
    column testId="zone" width=300 height=200 dragenter=entered dragleave=left
"#,
    );
    let zone = {
        let kernel = p.host.kernel();
        kernel
            .node_by_key(kernel.find_by_test_id("zone")[0])
            .unwrap()
            .id
    };
    p.frame();
    let fuji = serde_json::json!({"dragenter": [], "text": "Fuji"});
    p.agent_drag(Some(zone), &fuji).unwrap();
    p.agent_drag(Some(zone), &fuji).unwrap();
    assert_eq!(log(&p), "enter;", "the same payload moves the held drag");
    p.agent_drag(
        Some(zone),
        &serde_json::json!({"dragenter": [], "text": "Rainier"}),
    )
    .unwrap();
    assert_eq!(log(&p), "enter;leave;enter;");
}

/// A relayed drop names its files by their copies and by the paths it was written with (`heldAs`), which compare with
/// the drag a `dragenter` holds there, so its release starts no other drag (LLP 1094.000 D18)
#[test]
fn a_relayed_drop_releases_the_drag_held_by_the_paths_it_was_written_with() {
    let mut p = booted(
        r#"component App
  state log = ""
  action entered(e: DragEvent)
    log = `${log}enter;`
  action left(e: DragEvent)
    log = `${log}leave;`
  action dropped(e: DragEvent)
    log = `${log}drop;`
  view
    column testId="zone" width=300 height=200 dragenter=entered dragleave=left drop=dropped
"#,
    );
    let zone = {
        let kernel = p.host.kernel();
        kernel
            .node_by_key(kernel.find_by_test_id("zone")[0])
            .unwrap()
            .id
    };
    p.frame();
    let staged = std::env::temp_dir().join(format!("exact-relayed-{}.txt", std::process::id()));
    std::fs::write(&staged, "notes").unwrap();
    p.agent_drag(
        Some(zone),
        &serde_json::json!({"dragenter": ["/mac/notes.txt"]}),
    )
    .unwrap();
    let dropped = p.agent_drag(
        Some(zone),
        &serde_json::json!({"drop": [staged], "heldAs": ["/mac/notes.txt"]}),
    );
    std::fs::remove_file(&staged).ok();
    dropped.unwrap();
    p.frame();
    assert_eq!(
        log(&p),
        "enter;drop;",
        "the copy's release drops the drag held by the written path"
    );
}

#[test]
fn a_release_sends_no_waiting_dragover() {
    let mut p = hover_list();
    let held = KeyModifiers::default();
    p.drag_over((150., 80.), held);
    let id = p
        .drop_released((150., 80.), held)
        .expect("the list takes the drop");
    frame_at(&mut p, 16.);
    assert_eq!(log(&p), "", "the release owes no `dragover`");
    p.drop_landed(id, &text("Fuji"));
    frame_at(&mut p, 32.);
    assert_eq!(log(&p), "drop;");
}

#[test]
fn a_pending_drop_holds_a_newer_drags_dragover_until_it_lands() {
    let mut p = hover_list();
    let held = KeyModifiers::default();
    p.drag_over((150., 80.), held);
    frame_at(&mut p, 16.);
    let id = p.drop_released((150., 80.), held).unwrap();
    // A newer drag over the list while the first drop's items copy: its `dragover` waits with its enter
    p.drag_over((150., 80.), held);
    frame_at(&mut p, 32.);
    assert_eq!(log(&p), "list 150,80,150,80,copy;");
    p.drop_landed(id, &text("Fuji"));
    frame_at(&mut p, 48.);
    assert_eq!(
        log(&p),
        "list 150,80,150,80,copy;drop;list 150,80,150,80,copy;",
        "the drop, then the newer drag's point on a visit of its own"
    );
}

#[test]
fn a_newer_drag_that_leaves_while_held_sends_no_dragover() {
    let mut p = hover_list();
    let held = KeyModifiers::default();
    p.drag_over((150., 80.), held);
    let id = p.drop_released((150., 80.), held).unwrap();
    p.drag_over((150., 80.), held);
    p.drag_left();
    p.drop_landed(id, &text("Fuji"));
    frame_at(&mut p, 16.);
    assert_eq!(log(&p), "drop;");
}

#[test]
fn the_agents_dragenter_runs_one_hover_frame_of_its_own() {
    let mut p = hover_list();
    let list = {
        let kernel = p.host.kernel();
        kernel
            .node_by_key(kernel.find_by_test_id("list")[0])
            .unwrap()
            .id
    };
    let request = serde_json::json!({"dragenter": [], "text": "Fuji", "at": [150, 80]});
    p.agent_drag(Some(list), &request).unwrap();
    assert_eq!(
        log(&p),
        "list 150,80,150,80,copy;",
        "heard before the step answers"
    );
    // The same point again sends nothing; a new one sends its own
    p.agent_drag(Some(list), &request).unwrap();
    let request = serde_json::json!({"dragenter": [], "text": "Fuji", "at": [150, 100]});
    p.agent_drag(Some(list), &request).unwrap();
    assert_eq!(
        log(&p),
        "list 150,80,150,80,copy;list 150,100,150,100,copy;"
    );
}

#[test]
fn a_still_drag_over_a_scrolling_list_hears_its_new_offsets() {
    let mut p = booted(
        r#"component App
  state log = ""
  action moved(e: DragEvent)
    log = `${log}${e.offsetY};`
  view
    scroll testId="list" width=300 height=200 overflow-y="scroll"
      column width=300 height=600 dragover=moved
"#,
    );
    let held = KeyModifiers::default();
    // Held still near the scroller's bottom edge: it scrolls (LLP 1094.000 D15) and the column moves under the drag
    p.drag_over((150., 190.), held);
    for i in 1..=12 {
        frame_at(&mut p, 16. * f64::from(i));
    }
    let offsets: Vec<f64> = log(&p)
        .split(';')
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap())
        .collect();
    assert!(offsets.len() > 2, "{offsets:?}");
    assert!(offsets.windows(2).all(|w| w[1] > w[0]), "{offsets:?}");
    assert_eq!(offsets[0], 190.);
}

#[test]
fn an_inner_action_that_disables_its_ancestor_stops_the_ancestors_dragover() {
    let mut p = booted(
        r#"component App
  state off = false
  state log = ""
  action inner(e: DragEvent)
    off = true
    log = `${log}inner;`
  action outer(e: DragEvent)
    log = `${log}outer;`
  view
    column width=300 height=200 inert=off dragover=outer
      box width=300 height=150 dragover=inner
"#,
    );
    p.frame();
    p.drag_over((150., 80.), KeyModifiers::default());
    frame_at(&mut p, 16.);
    assert_eq!(
        log(&p),
        "inner;",
        "the ancestor was made inert before its own turn"
    );
}

#[test]
fn a_synchronous_release_over_another_node_enters_and_drops_before_the_crossed_leave() {
    let mut p = booted(
        r#"component App
  state log = ""
  state off = false
  action overA(e: DragEvent)
    log = `${log}over A;`
  action leftA(e: DragEvent)
    log = `${log}leave A;`
    off = true
  action enteredB(e: DragEvent)
    log = `${log}enter B ${e.offsetY};`
  action tookB(e: DragEvent)
    log = `${log}drop B ${e.offsetY};`
  view
    column width=300 height=200
      box width=300 height=100 dragover=overA dragleave=leftA
      box width=300 height=100 disabled=off dragenter=enteredB drop=tookB
"#,
    );
    p.frame();
    let held = KeyModifiers::default();
    p.drag_over((150., 50.), held);
    frame_at(&mut p, 16.);
    assert_eq!(log(&p), "over A;");
    // A's leave disables B after the drop already in hand reached it.
    p.dropped((150., 160.), held, &text("Fuji"))
        .expect("B takes the drop");
    assert_eq!(log(&p), "over A;enter B 60;drop B 60;leave A;");
}

#[test]
fn nested_zones_leave_from_inside_out_before_the_only_drop() {
    let mut p = booted(
        r#"component App
  state log = ""
  action enter(zone: string)
    log = `${log}in ${zone};`
  action leave(zone: string, e: DragEvent)
    log = `${log}out ${zone} ${e.offsetY} ${e.clientY} ${e.shiftKey} ${e.dropEffect} ${e.files.length} ${e.text} ${e.url} ${e.items.length};`
  action took(zone: string, e: DragEvent)
    log = `${log}drop ${zone} ${e.text};`
  view
    column width=300 height=200 padding-top=10 dragenter=enter("outer") dragleave=leave("outer") drop=took("outer")
      column width=200 height=100 padding-top=20 dragenter=enter("middle") dragleave=leave("middle") drop=took("middle")
        box width=100 height=40 dragenter=enter("inner") dragleave=leave("inner") drop=took("inner")
"#,
    );
    p.frame();
    let held = KeyModifiers::held("Shift").unwrap();
    let point = (50., 50.);
    assert!(p.drag_over(point, held).is_some());
    let drop = p.drop_released(point, held).unwrap();
    let released = "in inner;in middle;in outer;out middle 20 50 true none 0   0;out outer 40 50 true none 0   0;";
    assert_eq!(log(&p), released);
    assert!(p.drop_landed(drop, &text("Fuji")).is_some());
    p.drag_left();
    assert_eq!(log(&p), format!("{released}drop inner Fuji;"));

    // The middle zone takes a drop over its own box.
    let point = (150., 50.);
    assert!(p.dropped(point, held, &text("Pear")).is_some());
    assert_eq!(
        log(&p),
        format!("{released}drop inner Fuji;in middle;in outer;drop middle Pear;out outer 40 50 true none 0   0;")
    );
}

#[test]
fn a_pending_nested_drop_holds_only_the_takers_visit() {
    let mut p = booted(
        r#"component App
  state log = ""
  action enter(zone: string)
    log = `${log}in ${zone};`
  action leave(zone: string)
    log = `${log}out ${zone};`
  action took
    log = `${log}drop;`
  view
    column width=300 height=200 dragenter=enter("outer") dragleave=leave("outer")
      box width=200 height=100 dragenter=enter("inner") dragleave=leave("inner") drop=took
"#,
    );
    p.frame();
    let point = (50., 50.);
    let held = KeyModifiers::default();
    let drop = p.drop_released(point, held).unwrap();
    assert_eq!(log(&p), "in inner;in outer;out outer;");
    p.drag_over(point, held);
    assert_eq!(log(&p), "in inner;in outer;out outer;in outer;");
    assert_eq!(p.drop_landed(drop, &Dropped::default()), None);
    assert_eq!(
        log(&p),
        "in inner;in outer;out outer;in outer;out inner;in inner;"
    );
    let first = p.drop_released(point, held).unwrap();
    assert!(p.dropped(point, held, &text("Pear")).is_some());
    assert!(
        log(&p).ends_with("out outer;in outer;in inner;drop;out outer;"),
        "the in-hand drop closes its outer visit while the earlier drop waits"
    );
    assert!(p.drop_landed(first, &text("Fuji")).is_some());
}

#[test]
fn nested_release_leaves_keep_the_scope_of_an_exiting_subtree() {
    let mut p = booted(
        r#"keyframes exit
  to opacity=0

component App
  state shown = true
  state log = ""
  action enter(zone: string)
    log = `${log}in ${zone};`
  action remove
    log = `${log}out inner;`
    shown = false
  action leave(zone: string, e: DragEvent)
    log = `${log}out ${zone} ${e.clientY} ${e.shiftKey};`
  action took
    log = `${log}drop;`
  view
    column width=300 height=200 drop=took
      if shown
        column -exact-exit-animation="exit 1s linear both"
          for zone in ["outer"] key=zone
            column dragenter=enter(zone) dragleave=leave(zone)
              box width=100 height=60 dragenter=enter("inner") dragleave=remove
"#,
    );
    p.frame();
    let point = (50., 40.);
    let held = KeyModifiers::held("Shift").unwrap();
    p.drag_over(point, held);
    let drop = p.drop_released(point, held).unwrap();
    assert_eq!(log(&p), "in inner;in outer;out inner;out outer 40 true;");
    assert!(p.drop_landed(drop, &text("Fuji")).is_some());
    p.drag_left();
    assert_eq!(
        log(&p),
        "in inner;in outer;out inner;out outer 40 true;drop;"
    );
}

#[test]
fn a_zone_that_exits_in_its_enter_hears_its_leave_once() {
    let mut p = booted(
        r#"keyframes exit
  to opacity=0

component App
  state shown = true
  state log = ""
  action enter
    log = "enter;"
    shown = false
  action leave(e: DragEvent)
    log = `${log}out ${e.clientY};`
  view
    column width=300 height=200
      if shown
        box width=100 height=60 dragenter=enter dragleave=leave -exact-exit-animation="exit 1s linear both"
"#,
    );
    p.frame();
    p.drag_over((50., 40.), KeyModifiers::default());
    p.drag_left();
    assert_eq!(log(&p), "enter;out 40;");
}

#[test]
fn an_entered_ancestor_that_exits_in_its_childs_enter_hears_its_leave() {
    let mut p = booted(
        r#"keyframes exit
  to opacity=0

component App
  state shown = true
  state log = ""
  action enterOuter
    log = "outer in;"
  action enterInner
    log = `${log}inner in;`
    shown = false
  action leaveOuter(zone: string, e: DragEvent)
    log = `${log}${zone} out ${e.clientY} ${e.shiftKey};`
  action took
    log = `${log}drop;`
  view
    column width=300 height=200 drop=took
      if shown
        for zone in ["outer"] key=zone
          column width=200 height=100 dragenter=enterOuter dragleave=leaveOuter(zone) -exact-exit-animation="exit 1s linear both"
            box width=100 height=60 dragenter=enterInner
"#,
    );
    p.frame();
    let held = KeyModifiers::held("Shift").unwrap();
    p.drag_over((150., 50.), held);
    p.drag_over((50., 40.), held);
    assert_eq!(log(&p), "outer in;inner in;outer out 40 true;");
    assert!(p.dropped((50., 40.), held, &text("Fuji")).is_some());
    p.drag_left();
    assert_eq!(log(&p), "outer in;inner in;outer out 40 true;drop;");
}

#[test]
fn a_second_pending_release_closes_its_entered_parent_before_the_first_lands() {
    let mut p = booted(
        r#"component App
  state shown = true
  state log = ""
  action tookA
    log = `${log}A drop;`
    shown = false
  action entered(zone: string)
    log = `${log}${zone} in;`
  action left
    log = `${log}B outer out;`
  action tookB
    log = `${log}B drop;`
  view
    column width=300 height=200
      box width=300 height=50 drop=tookA
      if shown
        column width=300 height=150 dragenter=entered("B outer") dragleave=left
          box width=100 height=100 drop=tookB dragenter=entered("B inner")
"#,
    );
    p.frame();
    let held = KeyModifiers::default();
    let first = p.drop_released((150., 25.), held).unwrap();
    p.drag_over((150., 80.), held);
    let second = p.claim_drop_behind((50., 80.), held, None).unwrap();
    assert_eq!(
        log(&p),
        "B outer in;",
        "the adapter can queue the read before any release handler"
    );
    p.finish_drop_release();
    assert_eq!(log(&p), "B outer in;B outer out;");
    assert!(p.drop_landed(first, &text("A")).is_some());
    assert!(p.drop_landed(second, &text("B")).is_none());
    assert_eq!(log(&p), "B outer in;B outer out;A drop;");
}

#[test]
fn a_modal_opened_by_an_ancestor_leave_refuses_the_pending_drop() {
    let mut p = booted(
        r#"component App
  state log = ""
  action cover
    log = `${log}outer leave;`
    showModal("confirm")
  action leave
    log = `${log}inner leave;`
  action took
    log = `${log}drop;`
  view
    column width=300 height=200
      column height=100 dragleave=cover
        box width=100 height=60 dragleave=leave drop=took
      dialog id="confirm" role="alertdialog" aria-label="Confirm"
        text "Are you sure?"
        button "Cancel" commandfor="confirm" command="close"
"#,
    );
    p.serve_overlays();
    p.frame();
    let drop = p
        .drop_released((50., 40.), KeyModifiers::default())
        .unwrap();
    p.run_commands(|| ());
    assert_eq!(log(&p), "outer leave;");
    assert!(p.alert_or_modal_open());
    assert_eq!(p.drop_landed(drop, &text("Fuji")), None);
    assert_eq!(log(&p), "outer leave;inner leave;");
}

#[test]
fn removing_the_taker_during_a_leave_closes_the_release_without_retargeting() {
    let mut p = booted(
        r#"component App
  state shown = true
  state log = ""
  action remove
    log = `${log}out middle;`
    shown = false
  action leave(zone: string)
    log = `${log}out ${zone};`
  action took(zone: string)
    log = `${log}drop ${zone};`
  view
    column width=300 height=200 dragleave=leave("outer") drop=took("outer")
      if shown
        column width=200 height=100 dragleave=remove
          box width=100 height=60 dragleave=leave("inner") drop=took("inner")
"#,
    );
    p.frame();
    let point = (50., 50.);
    let held = KeyModifiers::default();
    assert!(p.drag_over(point, held).is_some());
    let drop = p.drop_released(point, held).unwrap();
    assert_eq!(p.drop_landed(drop, &text("Fuji")), None);
    p.drag_left();
    assert_eq!(log(&p), "out middle;out outer;");
    p.frame();
    assert!(p.dropped(point, held, &text("Pear")).is_some());
    assert_eq!(log(&p), "out middle;out outer;drop outer;");
}

#[test]
fn a_synchronous_drop_runs_before_the_ancestor_leave_that_disables_the_taker() {
    let mut p = booted(
        r#"component App
  state disabled = false
  state log = ""
  action leave
    disabled = true
    log = `${log}outer leave;`
  action took(e: DragEvent)
    log = `${log}drop ${e.text};`
  view
    column width=300 height=200 dragleave=leave
      button "Drop" width=100 height=60 disabled=disabled drop=took
"#,
    );
    p.frame();
    assert!(p
        .dropped((50., 40.), KeyModifiers::default(), &text("Fuji"))
        .is_some());
    assert_eq!(log(&p), "drop Fuji;outer leave;");
}

#[test]
fn a_nested_drop_a_commit_mounts_under_a_still_drag_changes_the_answer() {
    let mut p = booted(
        r#"component App
  state shown = false
  state log = ""
  action show
    shown = true
  action moved(e: DragEvent)
    log = `${log}${e.dropEffect};`
  action took(e: DragEvent)
    log = `${log}drop;`
  view
    column width=300 height=200 dragover=moved drop=took
      button testId="go" press=show height=20
        text "go"
      if shown
        box width=300 height=100 drop=took
"#,
    );
    let go = {
        let kernel = p.host.kernel();
        kernel
            .node_by_key(kernel.find_by_test_id("go")[0])
            .unwrap()
            .id
    };
    p.frame();
    p.drag_over((150., 60.), KeyModifiers::default());
    frame_at(&mut p, 16.);
    assert_eq!(log(&p), "copy;");
    p.tap(go).unwrap();
    for i in 1..=4 {
        frame_at(&mut p, 1000. + 16. * f64::from(i));
    }
    assert_eq!(
        log(&p),
        "copy;none;",
        "the nested drop now takes a drop there"
    );
}

#[test]
fn client_x_and_client_y_are_frames_space() {
    let mut p = booted(
        r#"component App
  state log = ""
  action moved(e: DragEvent)
    log = `${e.clientX - frame("list").x == e.offsetX} ${e.clientY - frame("list").y == e.offsetY} ${e.clientY}`
  view
    column width=300 height=200 padding-left=30
      box height=50
      column id="list" width=200 height=120 dragover=moved
"#,
    );
    p.frame();
    p.drag_over((100., 90.), KeyModifiers::default());
    frame_at(&mut p, 16.);
    assert_eq!(log(&p), "true true 90");
}

#[test]
fn two_pending_drops_landing_in_reverse_order_hold_a_third_drags_dragover_until_both_land() {
    let mut p = hover_list();
    let held = KeyModifiers::default();
    p.drag_over((150., 80.), held);
    frame_at(&mut p, 16.);
    let first = p.drop_released((150., 80.), held).unwrap();
    p.drag_over((150., 80.), held);
    let second = p.drop_released((150., 80.), held).unwrap();
    // A third drag over the list while both drops' items copy: its point waits for both
    p.drag_over((150., 90.), held);
    frame_at(&mut p, 32.);
    assert_eq!(log(&p), "list 150,80,150,80,copy;");
    p.drop_landed(second, &text("B"));
    frame_at(&mut p, 48.);
    assert_eq!(
        log(&p),
        "list 150,80,150,80,copy;drop;",
        "the first drop still holds it"
    );
    p.drop_landed(first, &text("A"));
    frame_at(&mut p, 64.);
    assert_eq!(
        log(&p),
        "list 150,80,150,80,copy;drop;drop;list 150,90,150,90,copy;"
    );
}

#[test]
fn a_frames_dragover_records_are_taken_before_its_enters_run() {
    let mut p = booted(
        r#"component App
  state shown = false
  state pad = 0
  state log = ""
  action show
    shown = true
  action entered(e: DragEvent)
    pad = 20
    log = `${log}enter ${e.offsetY};`
  action moved(e: DragEvent)
    log = `${log}over ${e.offsetY};`
  view
    column width=300 height=200
      button testId="go" press=show height=20
        text "go"
      if shown
        column width=300 height=150 padding-top=pad dragenter=entered dragover=moved
"#,
    );
    let go = {
        let kernel = p.host.kernel();
        kernel
            .node_by_key(kernel.find_by_test_id("go")[0])
            .unwrap()
            .id
    };
    p.frame();
    p.drag_over((150., 80.), KeyModifiers::default());
    p.tap(go).unwrap();
    for i in 0..=4 {
        frame_at(&mut p, 1000. + 16. * f64::from(i));
    }
    // The column comes under the still drag: its enter and its first `dragover` carry the frame's records, and the
    // enter's padding is the next frame's
    assert_eq!(log(&p), "enter 60;over 60;over 40;");
}

#[test]
fn a_failed_drops_leave_carries_its_release_record() {
    let mut p = booted(
        r#"component App
  state top = 0
  state log = ""
  action lower
    top = 30
  action left(e: DragEvent)
    log = `${log}leave ${e.offsetY};`
  view
    column width=300 height=200
      button testId="go" press=lower height=20
        text "go"
      column width=300 height=150 margin-top=top dragleave=left drop=left
"#,
    );
    let go = {
        let kernel = p.host.kernel();
        kernel
            .node_by_key(kernel.find_by_test_id("go")[0])
            .unwrap()
            .id
    };
    p.frame();
    let id = p
        .drop_released((150., 80.), KeyModifiers::default())
        .unwrap();
    // The zone moves while the drop's items copy; nothing arrives, so the drop fails as a leave
    p.tap(go).unwrap();
    p.drop_landed(id, &Dropped::default());
    assert_eq!(
        log(&p),
        "leave 60;",
        "where the drag was over it when it dropped"
    );
}

#[test]
fn on_an_attached_display_a_scroll_is_found_once_the_display_shows_it() {
    let mut p = booted(
        r#"component App
  state log = ""
  action moved(e: DragEvent)
    log = `${log}${e.offsetY};`
  view
    scroll testId="list" width=300 height=200 overflow-y="scroll"
      column width=300 height=600 dragover=moved
"#,
    );
    let list = {
        let kernel = p.host.kernel();
        kernel
            .node_by_key(kernel.find_by_test_id("list")[0])
            .unwrap()
            .id
    };
    let frame = p.display_frame().unwrap();
    assert!(p.display_complete(&frame));
    let tick = |p: &mut Presenter<()>, at: f64| {
        p.clock(at);
        p.tick(at);
    };
    p.drag_over((150., 100.), KeyModifiers::default());
    tick(&mut p, 16.);
    assert_eq!(log(&p), "100;");
    p.scroll_to(list, (0., 50.));
    tick(&mut p, 32.);
    assert_eq!(log(&p), "100;", "the display shows the old offsets yet");
    let submitted = p.display_frame().unwrap();
    tick(&mut p, 48.);
    assert_eq!(
        log(&p),
        "100;",
        "a frame only submitted shows the old boxes"
    );
    assert!(
        p.needs_animation_frame(),
        "so the request to look again stays"
    );
    assert!(p.display_complete(&submitted));
    tick(&mut p, 64.);
    assert_eq!(
        log(&p),
        "100;150;",
        "found once the display acknowledged it"
    );
}

#[test]
fn a_drop_released_behind_another_carries_the_records_of_its_release() {
    let mut p = booted(
        r#"component App
  state top = 0
  state log = ""
  action entered(e: DragEvent)
    log = `${log}enter ${e.offsetY};`
  action took(e: DragEvent)
    top = 30
    log = `${log}drop ${e.text};`
  view
    column width=300 height=200
      column width=300 height=150 margin-top=top dragenter=entered drop=took
"#,
    );
    p.frame();
    let held = KeyModifiers::default();
    let first = p.drop_released((150., 80.), held).unwrap();
    // A second drop, released while the first waits (Linux's), holds its enter until the first lands, which moves the
    // zone: the enter carries where the drag was over it when it dropped
    let second = p.claim_drop_behind((150., 80.), held, None).unwrap();
    p.finish_drop_release();
    p.drop_landed(first, &text("A"));
    p.drop_landed(second, &text("B"));
    assert_eq!(log(&p), "enter 80;drop A;enter 80;drop B;");
}

#[test]
fn a_release_behind_another_measures_its_leaves_at_the_release() {
    let mut p = booted(
        r#"component App
  state top = 0
  state log = ""
  action entered(e: DragEvent)
    log = `${log}enter A ${e.offsetY};`
  action left(e: DragEvent)
    log = `${log}leave A ${e.offsetY};`
  action tookB(e: DragEvent)
    log = `${log}drop B;`
  action tookC(e: DragEvent)
    top = 30
    log = `${log}drop C;`
  view
    column width=300 height=200
      column width=300 height=60 margin-top=top dragenter=entered dragleave=left
      column width=300 height=60 drop=tookB
      column width=300 height=60 drop=tookC
"#,
    );
    p.frame();
    let held = KeyModifiers::default();
    let first = p.drop_released((150., 150.), held).unwrap();
    p.drag_over((150., 30.), held);
    // A had already entered, so its release leave can go out before C moves it.
    let second = p.claim_drop_behind((150., 90.), held, None).unwrap();
    assert_eq!(log(&p), "enter A 30;");
    p.finish_drop_release();
    assert_eq!(log(&p), "enter A 30;leave A 90;");
    p.drop_landed(first, &text("C"));
    p.drop_landed(second, &text("B"));
    assert_eq!(log(&p), "enter A 30;leave A 90;drop C;drop B;");
}

#[test]
fn a_landing_while_the_drags_exit_is_reported_waits_for_its_next_report() {
    let mut p = booted(
        r#"component App
  state log = ""
  action entered(e: DragEvent)
    log = `${log}enter;`
  action left(e: DragEvent)
    log = `${log}leave;`
  action took(e: DragEvent)
    log = `${log}drop;`
  view
    column width=300 height=200 dragenter=entered dragleave=left drop=took
"#,
    );
    p.frame();
    let held = KeyModifiers::default();
    p.drag_over((150., 80.), held);
    let first = p.drop_released((150., 80.), held).unwrap();
    // A newer drag, its enter held by the drop, whose exit Android reported before the drop landed
    p.drag_over((150., 80.), held);
    p.drag_paused();
    p.drop_landed(first, &text("Fuji"));
    assert_eq!(log(&p), "enter;drop;", "no enter while the exit is pending");
    p.drag_over((150., 80.), held);
    assert_eq!(log(&p), "enter;drop;enter;", "the next report sends it");
}

/// A drop whose target stops taking drops in its own `dragenter` is the target's refusal, which the agent marks, whatever
/// the leave it is owed does after: its one leave is sent and no drop is delivered (LLP 1094.002 D6)
#[test]
fn a_drop_whose_target_stops_taking_drops_in_its_dragenter_is_a_marked_refusal() {
    for after_leave in ["", "\n    off = false"] {
        let mut p = booted(&format!(
            r#"component App
  state log = ""
  state off = false
  action entered(e: DragEvent)
    log = `${{log}}enter;`
    off = true
  action left(e: DragEvent)
    log = `${{log}}leave;`{after_leave}
  action dropped(e: DragEvent)
    log = `${{log}}drop;`
  view
    column testId="zone" width=300 height=200 disabled=off dragenter=entered dragleave=left drop=dropped
"#
        ));
        let zone = test_id(&p, "zone");
        p.frame();
        let reply = p
            .agent_drag(Some(zone), &serde_json::json!({"drop": [], "text": "Fuji"}))
            .unwrap();
        p.frame();
        let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(reply["refused"], true, "{after_leave:?}: {reply}");
        assert_eq!(log(&p), "enter;leave;");
    }
}

/// A file that never arrives leaves a target that takes drops with nothing, which is no refusal though its leave then
/// stops it taking drops (LLP 1094.002 D6)
#[test]
fn a_drop_whose_file_never_arrives_is_no_refusal_whatever_its_leave_does() {
    let mut p = booted(
        r#"component App
  state log = ""
  state off = false
  action entered(e: DragEvent)
    log = `${log}enter;`
  action left(e: DragEvent)
    log = `${log}leave;`
    off = true
  action dropped(e: DragEvent)
    log = `${log}drop;`
  view
    column testId="zone" width=300 height=200 disabled=off dragenter=entered dragleave=left drop=dropped
"#,
    );
    let zone = test_id(&p, "zone");
    p.frame();
    let missing =
        std::env::temp_dir().join(format!("exact-never-there-{}.txt", std::process::id()));
    let reply = p.agent_drag(Some(zone), &serde_json::json!({"drop": [missing]}));
    p.frame();
    assert!(reply.is_err(), "{reply:?}");
    assert_eq!(log(&p), "enter;leave;");
}

/// A drop of another offer than the held one aims again once the held drag's leave ran: a cover that leave mounts over
/// the target takes nothing, and the drop is refused as covered, which is no refusal (LLP 1094.002 D6)
#[test]
fn a_drop_aims_again_after_the_held_drags_leave_covers_its_target() {
    let mut p = booted(
        r#"component App
  state log = ""
  state covered = false
  action entered(e: DragEvent)
    log = `${log}enter;`
  action left(e: DragEvent)
    log = `${log}leave;`
    covered = true
  action dropped(e: DragEvent)
    log = `${log}drop;`
  action coverDropped(e: DragEvent)
    log = `${log}cover;`
  view
    column width=300 height=200
      column testId="zone" width=300 height=200 dragenter=entered dragleave=left drop=dropped
      if covered
        column position="absolute" inset=0 drop=coverDropped
"#,
    );
    let zone = test_id(&p, "zone");
    p.frame();
    p.agent_drag(
        Some(zone),
        &serde_json::json!({"dragenter": [], "text": "old"}),
    )
    .unwrap();
    p.frame();
    let reply = p.agent_drag(Some(zone), &serde_json::json!({"drop": [], "text": "new"}));
    p.frame();
    assert!(
        reply.as_ref().is_err_and(|e| e.contains("covered")),
        "{reply:?}"
    );
    assert_eq!(log(&p), "enter;leave;");
}

fn test_id(p: &Presenter<()>, id: &str) -> ViewId {
    let kernel = p.host.kernel();
    kernel
        .node_by_key(kernel.find_by_test_id(id)[0])
        .unwrap()
        .id
}
