//! Stable-ancestor pointer drag delivery when a pressed descendant re-renders
//! or unmounts (#2778).
use super::*;
use crate::agent::handle;
use serde_json::Value;

fn boot(source: &str) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (480., 360.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    p
}

fn id(p: &Presenter<()>, name: &str) -> ViewId {
    let k = p.host().kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

fn has(p: &Presenter<()>, name: &str) -> bool {
    !p.host().kernel().find_by_test_id(name).is_empty()
}

fn center(p: &mut Presenter<()>, name: &str) -> (f32, f32) {
    let (x, y, w, h) = p.rect_of(id(p, name)).unwrap();
    (x + w / 2., y + h / 2.)
}

fn slot_str(p: &Presenter<()>, name: &str) -> String {
    p.host
        .runner()
        .slot(name)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

fn slot_num(p: &Presenter<()>, name: &str) -> i64 {
    match p.host.runner().slot(name) {
        Some(exact_runner::Value::Number(n)) => *n as i64,
        _ => 0,
    }
}

fn agent(p: &mut Presenter<()>, req: &str) -> Value {
    serde_json::from_str(&handle(p, req)).unwrap()
}

const BOARD_SOURCE: &str = r#"component App
  state todo = ["A"]
  state done = []
  state removeOnDown = false
  state dragging = false
  state downs = 0
  state moves = 0
  state ups = 0
  state cancels = 0
  state cardPresses = 0
  state donePresses = 0
  state underPresses = 0
  state peerEvents = 0
  state trace = ""
  action setRemoveOnDown
    removeOnDown = true
  action grab(e: PointerEvent)
    dragging = true
    downs = downs + 1
    trace = `${trace} down:${e.pointerType}`
    if removeOnDown and todo.length > 0
      todo = []
      done = ["A"]
  action drag(e: PointerEvent)
    if dragging
      moves = moves + 1
      trace = `${trace} move:${e.clientX}`
      if todo.length > 0
        todo = []
        done = ["A"]
  action drop(e: PointerEvent)
    if dragging
      dragging = false
      ups = ups + 1
      trace = `${trace} up:${e.clientX},${e.clientY}`
  action restore(e: PointerEvent)
    if dragging
      dragging = false
      cancels = cancels + 1
      trace = `${trace} cancel:${e.clientX},${e.clientY}`
  action cardPress
    cardPresses = cardPresses + 1
  action donePress
    donePresses = donePresses + 1
  action underPress
    underPresses = underPresses + 1
  action peerEvent(e: PointerEvent)
    peerEvents = peerEvents + 1
  view
    column width=480 height=360 gap=8
      row testId="board" width=460 height=160 gap=12 touch-action="none" pointerdown=grab pointermove=drag pointerup=drop pointercancel=restore
        column testId="todo-col" width=180 height=150
          for item in todo key=item
            button item testId="card" width=140 height=60 -exact-press-scale=0.9 press=cardPress
        column testId="done-col" width=180 height=150
          for item in done key=item
            button item testId="card-done" width=140 height=60 press=donePress
      row width=460 height=80 gap=12
        button "Under" testId="under" width=180 height=60 press=underPress
        box testId="peer" width=180 height=60 pointermove=peerEvent pointerup=peerEvent
      button "OnDown" testId="arm-down" width=100 height=32 press=setRemoveOnDown
"#;

#[test]
fn card_moved_between_lists_keeps_stable_ancestor_drag_alive_across_mouse_touch_and_agent() {
    // Mouse and Touch: card moves from `todo` to `done` on first `pointermove`.
    for (kind, label) in [(PointerKind::Mouse, "mouse"), (PointerKind::Touch, "touch")] {
        let mut p = boot(BOARD_SOURCE);
        p.set_pointer_kind(kind);
        let (cx, cy) = center(&mut p, "card");
        let (ux, uy) = center(&mut p, "under");
        let (px, py) = center(&mut p, "peer");

        p.pointer_down(cx, cy, 1.).unwrap();
        p.pointer_move(cx + 30., cy, 2.).unwrap();
        assert!(!has(&p, "card"), "{label}: card should leave todo list");
        assert!(
            has(&p, "card-done"),
            "{label}: card should mount in done list"
        );
        p.pointer_move(px, py, 3.).unwrap();
        p.pointer_move(ux, uy, 4.).unwrap();
        p.pointer_up(ux, uy, 5.).unwrap();

        assert_eq!(slot_num(&p, "downs"), 1, "{label}");
        assert_eq!(slot_num(&p, "moves"), 3, "{label}");
        assert_eq!(slot_num(&p, "ups"), 1, "{label}");
        assert_eq!(slot_num(&p, "cancels"), 0, "{label}");
        assert_eq!(slot_num(&p, "cardPresses"), 0, "{label}");
        assert_eq!(slot_num(&p, "donePresses"), 0, "{label}");
        assert_eq!(slot_num(&p, "underPresses"), 0, "{label}");
        assert_eq!(slot_num(&p, "peerEvents"), 0, "{label}");
        let trace = slot_str(&p, "trace");
        assert!(trace.starts_with(&format!(" down:{label}")), "{trace}");
        assert!(trace.ends_with(&format!(" up:{ux},{uy}")), "{trace}");

        // Fresh press on `under` after the drag works normally.
        p.pointer_down(ux, uy, 10.).unwrap();
        p.pointer_up(ux, uy, 11.).unwrap();
        assert_eq!(slot_num(&p, "underPresses"), 1, "{label}");
    }

    // Card removed synchronously during `pointerdown` still delivers moves and real `pointerup`.
    for kind in [PointerKind::Mouse, PointerKind::Touch] {
        let mut p = boot(BOARD_SOURCE);
        let arm = id(&p, "arm-down");
        p.tap(arm).unwrap();
        p.set_pointer_kind(kind);
        let (cx, cy) = center(&mut p, "card");
        let (ux, uy) = center(&mut p, "under");

        p.pointer_down(cx, cy, 1.).unwrap();
        assert!(!has(&p, "card"));
        assert!(has(&p, "card-done"));
        p.pointer_move(cx + 40., cy, 2.).unwrap();
        p.pointer_move(ux, uy, 3.).unwrap();
        p.pointer_up(ux, uy, 4.).unwrap();

        assert_eq!(slot_num(&p, "downs"), 1);
        assert_eq!(slot_num(&p, "moves"), 2);
        assert_eq!(slot_num(&p, "ups"), 1);
        assert_eq!(slot_num(&p, "cancels"), 0);
        assert_eq!(slot_num(&p, "cardPresses"), 0);
        assert_eq!(slot_num(&p, "underPresses"), 0);
    }

    // Real cancellation after child removal delivers `pointercancel` to `board` at tracked point.
    for kind in [PointerKind::Mouse, PointerKind::Touch] {
        let mut p = boot(BOARD_SOURCE);
        p.set_pointer_kind(kind);
        let (cx, cy) = center(&mut p, "card");
        p.pointer_down(cx, cy, 1.).unwrap();
        p.pointer_move(cx + 25., cy, 2.).unwrap();
        assert!(!has(&p, "card"));
        p.pointer_move(210., 95., 3.).unwrap();
        p.pointer_abandoned(4.).unwrap();
        p.pointer_up(210., 95., 5.).unwrap();

        assert_eq!(slot_num(&p, "downs"), 1);
        assert_eq!(slot_num(&p, "moves"), 2);
        assert_eq!(slot_num(&p, "ups"), 0);
        assert_eq!(slot_num(&p, "cancels"), 1);
        assert!(
            slot_str(&p, "trace").ends_with(" cancel:210,95"),
            "{}",
            slot_str(&p, "trace")
        );
    }

    // Agent phased `tap` (both default Touch and `mouse: true`).
    for (mouse, label) in [(false, "touch"), (true, "mouse")] {
        let mut p = boot(BOARD_SOURCE);
        let card = id(&p, "card");
        let (ux, uy) = center(&mut p, "under");
        let flag = if mouse { r#","mouse":true"# } else { "" };

        let down = agent(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{card}{flag}}}"#),
        );
        assert_eq!(down["contact"], true, "{down}");
        let m1 = agent(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"move","dx":30,"dy":0,"ms":16{flag}}}"#),
        );
        assert_eq!(m1["contact"], true, "{m1}");
        assert!(!has(&p, "card"));
        assert!(has(&p, "card-done"));
        let m2 = agent(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"move","x":{ux},"y":{uy},"ms":16{flag}}}"#),
        );
        assert_eq!(m2["contact"], true, "{m2}");
        let up = agent(&mut p, &format!(r#"{{"op":"tap","phase":"up"{flag}}}"#));
        assert_eq!(up["contact"], false, "{up}");

        assert_eq!(slot_num(&p, "downs"), 1, "{label}");
        assert!(slot_num(&p, "moves") >= 2, "{label}");
        assert_eq!(slot_num(&p, "ups"), 1, "{label}");
        assert_eq!(slot_num(&p, "cancels"), 0, "{label}");
        assert_eq!(slot_num(&p, "cardPresses"), 0, "{label}");
        assert_eq!(slot_num(&p, "underPresses"), 0, "{label}");
    }
}

#[test]
fn removed_self_handler_card_hears_nothing_more_and_blocks_free_moves_until_lift() {
    const SOURCE: &str = r#"component App
  state todo = ["S"]
  state done = []
  state downs = 0
  state moves = 0
  state ups = 0
  state cancels = 0
  state doneMoves = 0
  state doneUps = 0
  state donePresses = 0
  action down(e: PointerEvent)
    downs = downs + 1
  action moved(e: PointerEvent)
    moves = moves + 1
    if todo.length > 0
      todo = []
      done = ["S"]
  action up(e: PointerEvent)
    ups = ups + 1
  action cancel(e: PointerEvent)
    cancels = cancels + 1
  action doneMove(e: PointerEvent)
    doneMoves = doneMoves + 1
  action doneUp(e: PointerEvent)
    doneUps = doneUps + 1
  action donePress
    donePresses = donePresses + 1
  view
    row width=480 height=200 gap=12
      column width=180 height=160
        for item in todo key=item
          box testId="self-card" width=140 height=60 touch-action="none" pointerdown=down pointermove=moved pointerup=up pointercancel=cancel
      column width=180 height=160
        for item in done key=item
          button item testId="self-card-done" width=140 height=60 pointermove=doneMove pointerup=doneUp press=donePress
"#;
    for kind in [PointerKind::Mouse, PointerKind::Touch] {
        let mut p = boot(SOURCE);
        p.set_pointer_kind(kind);
        let (sx, sy) = center(&mut p, "self-card");
        p.pointer_down(sx, sy, 1.).unwrap();
        p.pointer_move(sx + 20., sy, 2.).unwrap();
        assert!(!has(&p, "self-card"));
        assert!(has(&p, "self-card-done"));

        // Moving over the newly mounted card while still held must emit no free hover move.
        let (dx, dy) = center(&mut p, "self-card-done");
        p.pointer_move(dx, dy, 3.).unwrap();
        p.pointer_up(dx, dy, 4.).unwrap();

        assert_eq!(slot_num(&p, "downs"), 1);
        assert_eq!(slot_num(&p, "moves"), 1);
        assert_eq!(slot_num(&p, "ups"), 0);
        assert_eq!(slot_num(&p, "cancels"), 0);
        assert_eq!(slot_num(&p, "doneMoves"), 0);
        assert_eq!(slot_num(&p, "doneUps"), 0);
        assert_eq!(slot_num(&p, "donePresses"), 0);

        // After lifting, a fresh click on the newly mounted card works normally.
        p.pointer_down(dx, dy, 10.).unwrap();
        p.pointer_up(dx, dy, 11.).unwrap();
        assert_eq!(slot_num(&p, "doneUps"), 1);
        assert_eq!(slot_num(&p, "donePresses"), 1);
    }
}

#[test]
fn removing_stable_ancestor_itself_mid_drag_ends_contact_cleanly() {
    const SOURCE: &str = r#"component App
  state showBoard = true
  state showCard = true
  state step = 0
  state boardMoves = 0
  state boardUps = 0
  state boardCancels = 0
  state afterMoves = 0
  state afterUps = 0
  state afterPresses = 0
  action dropBoardDirectly
    step = 1
  action boardDown(e: PointerEvent)
    boardMoves = boardMoves
  action boardMove(e: PointerEvent)
    boardMoves = boardMoves + 1
    if step == 0
      step = 1
      showCard = false
    else if step == 1
      step = 2
      showBoard = false
  action boardUp(e: PointerEvent)
    boardUps = boardUps + 1
  action boardCancel(e: PointerEvent)
    boardCancels = boardCancels + 1
  action afterMove(e: PointerEvent)
    afterMoves = afterMoves + 1
  action afterUp(e: PointerEvent)
    afterUps = afterUps + 1
  action afterPress
    afterPresses = afterPresses + 1
  view
    column width=480 height=360 gap=8
      if showBoard
        row testId="board" width=300 height=120 touch-action="none" pointerdown=boardDown pointermove=boardMove pointerup=boardUp pointercancel=boardCancel
          if showCard
            box testId="card" width=140 height=80
      button "After" testId="after" width=200 height=80 pointermove=afterMove pointerup=afterUp press=afterPress
      button "Direct" testId="direct" width=100 height=32 press=dropBoardDirectly
"#;
    // (a) Move 1 removes card (board stays alive); Move 2 removes board itself.
    // (b) Direct: Move 1 removes board itself.
    for direct in [false, true] {
        for kind in [PointerKind::Mouse, PointerKind::Touch] {
            let mut p = boot(SOURCE);
            if direct {
                let d = id(&p, "direct");
                p.tap(d).unwrap();
            }
            p.set_pointer_kind(kind);
            let (cx, cy) = center(&mut p, "card");

            p.pointer_down(cx, cy, 1.).unwrap();
            p.pointer_move(cx + 15., cy, 2.).unwrap();
            if !direct {
                assert!(!has(&p, "card"));
                assert!(has(&p, "board"));
                p.pointer_move(cx + 30., cy, 3.).unwrap();
            }
            assert!(!has(&p, "board"));

            // Re-measure `after` after `board` unmounts and shifts layout.
            let (ax, ay) = center(&mut p, "after");
            // Moving over `after` while still held emits no free moves; lifting emits no up/press.
            p.pointer_move(ax, ay, 4.).unwrap();
            p.pointer_up(ax, ay, 5.).unwrap();

            assert_eq!(slot_num(&p, "boardMoves"), if direct { 1 } else { 2 });
            assert_eq!(slot_num(&p, "boardUps"), 0);
            assert_eq!(slot_num(&p, "boardCancels"), 0);
            assert_eq!(slot_num(&p, "afterMoves"), 0);
            assert_eq!(slot_num(&p, "afterUps"), 0);
            assert_eq!(slot_num(&p, "afterPresses"), 0);

            // Fresh press on `after` succeeds cleanly.
            p.pointer_down(ax, ay, 10.).unwrap();
            p.pointer_up(ax, ay, 11.).unwrap();
            assert_eq!(slot_num(&p, "afterPresses"), 1);
        }
    }

    // With a still-mounted outer ancestor in `pointer_path`: removing `card` keeps `board` alive,
    // and then removing `board` cancels `outer` once (no events to removed `board`).
    const OUTER_SOURCE: &str = r#"component App
  state showBoard = true
  state showCard = true
  state step = 0
  state log = ""
  action note(tag: string, e: PointerEvent)
    log = `${log} ${tag}`
  action boardMove(e: PointerEvent)
    log = `${log} bm`
    if step == 0
      step = 1
      showCard = false
    else if step == 1
      step = 2
      showBoard = false
  view
    column width=480 height=360 pointerdown=note("od") pointerup=note("ou") pointercancel=note("oc")
      if showBoard
        row testId="board" width=300 height=120 touch-action="none" pointerdown=note("bd") pointermove=boardMove pointerup=note("bu") pointercancel=note("bc")
          if showCard
            box testId="card" width=140 height=80
"#;
    let mut p = boot(OUTER_SOURCE);
    let (cx, cy) = center(&mut p, "card");
    p.pointer_down(cx, cy, 1.).unwrap();
    p.pointer_move(cx + 10., cy, 2.).unwrap();
    assert_eq!(slot_str(&p, "log"), " bd od bm");
    p.pointer_move(cx + 20., cy, 3.).unwrap();
    assert_eq!(slot_str(&p, "log"), " bd od bm bm oc");
    p.pointer_up(cx + 20., cy, 4.).unwrap();
    assert_eq!(slot_str(&p, "log"), " bd od bm bm oc");
}

#[test]
fn keyed_reorder_inside_one_for_keeps_node_and_contact_intact() {
    const SOURCE: &str = r#"component App
  state items = ["a", "b", "c"]
  state reordered = false
  state log = ""
  action down(name: string, e: PointerEvent)
    log = `${log} d:${name}`
  action moved(name: string, e: PointerEvent)
    log = `${log} m:${name}`
    if not reordered
      reordered = true
      items = ["c", "a", "b"]
  action up(name: string, e: PointerEvent)
    log = `${log} u:${name}`
  action cancel(name: string, e: PointerEvent)
    log = `${log} c:${name}`
  view
    column width=300 height=300 gap=8 touch-action="none"
      for item in items key=item
        box testId=`row-${item}` width=200 height=50 touch-action="none" pointerdown=down(item) pointermove=moved(item) pointerup=up(item) pointercancel=cancel(item)
"#;
    for kind in [PointerKind::Mouse, PointerKind::Touch] {
        let mut p = boot(SOURCE);
        p.set_pointer_kind(kind);
        let (rx, ry) = center(&mut p, "row-c");
        p.pointer_down(rx, ry, 1.).unwrap();
        p.pointer_move(rx + 10., ry - 10., 2.).unwrap();
        p.pointer_move(rx + 15., ry - 60., 3.).unwrap();
        p.pointer_up(rx + 15., ry - 60., 4.).unwrap();
        assert_eq!(slot_str(&p, "log"), " d:c m:c m:c u:c");
    }
}

#[test]
fn multi_touch_stable_ancestor_drags_stay_independent() {
    const SOURCE: &str = r#"component App
  state show1 = true
  state show2 = true
  state showBoard2 = true
  state log = ""
  action down(tag: string, e: PointerEvent)
    log = `${log} ${tag}-d#${e.pointerId}=${e.isPrimary}`
  action move1(e: PointerEvent)
    log = `${log} b1-m#${e.pointerId}=${e.isPrimary}`
    show1 = false
  action move2(e: PointerEvent)
    log = `${log} b2-m#${e.pointerId}=${e.isPrimary}`
    show2 = false
  action up(tag: string, e: PointerEvent)
    log = `${log} ${tag}-u#${e.pointerId}=${e.isPrimary}`
  action cancel(tag: string, e: PointerEvent)
    log = `${log} ${tag}-c#${e.pointerId}=${e.isPrimary}`
  action dropBoard2
    showBoard2 = false
  view
    column width=480 height=300 gap=8
      row width=460 height=140 gap=12
        row testId="board1" width=200 height=120 touch-action="none" pointerdown=down("b1") pointermove=move1 pointerup=up("b1") pointercancel=cancel("b1")
          if show1
            box testId="card1" width=120 height=80
        if showBoard2
          row testId="board2" width=200 height=120 touch-action="none" pointerdown=down("b2") pointermove=move2 pointerup=up("b2") pointercancel=cancel("b2")
            if show2
              box testId="card2" width=120 height=80
      button "DropB2" testId="drop-b2" width=100 height=32 press=dropBoard2
"#;
    // Subcase A: removing both pressed children keeps both mounted ancestor drags independent.
    let mut p = boot(SOURCE);
    p.set_pointer_kind(PointerKind::Touch);
    let (c1x, c1y) = center(&mut p, "card1");
    let (c2x, c2y) = center(&mut p, "card2");

    p.pointer_down(c1x, c1y, 1.).unwrap();
    assert!(super::finger(
        &mut p,
        1,
        0,
        c2x,
        c2y,
        PointerKind::Touch,
        2.
    ));
    p.pointer_move(c1x + 20., c1y, 3.).unwrap();
    assert!(!has(&p, "card1"));
    assert!(super::finger(
        &mut p,
        1,
        2,
        c2x + 20.,
        c2y,
        PointerKind::Touch,
        4.
    ));
    assert!(!has(&p, "card2"));
    p.pointer_move(c1x + 40., c1y, 5.).unwrap();
    assert!(super::finger(
        &mut p,
        1,
        1,
        c2x + 20.,
        c2y,
        PointerKind::Touch,
        6.
    ));
    p.pointer_up(c1x + 40., c1y, 7.).unwrap();

    assert_eq!(
        slot_str(&p, "log"),
        " b1-d#2=true b2-d#3=false b1-m#2=true b2-m#3=false b1-m#2=true b2-u#3=false b1-u#2=true"
    );

    // Subcase B: removing secondary ancestor `board2` retires only Finger 1 (keeping its
    // physical touch in `other_fingers` for `isPrimary`), leaving primary `board1` uninterrupted.
    let mut p = boot(SOURCE);
    p.set_pointer_kind(PointerKind::Touch);
    let (c1x, c1y) = center(&mut p, "card1");
    let (c2x, c2y) = center(&mut p, "card2");
    p.pointer_down(c1x, c1y, 1.).unwrap();
    assert!(super::finger(
        &mut p,
        1,
        0,
        c2x,
        c2y,
        PointerKind::Touch,
        2.
    ));
    p.pointer_move(c1x + 15., c1y, 3.).unwrap();
    assert!(!has(&p, "card1"));

    let drop_b2 = id(&p, "drop-b2");
    p.dispatch_press(drop_b2, 4., false);
    assert!(!has(&p, "board2"));

    // Finger 1 is retired; a new Finger 2 while Finger 0 & Finger 1 are physically down is secondary.
    p.pointer_move(c1x + 35., c1y, 5.).unwrap();
    p.pointer_up(c1x + 35., c1y, 6.).unwrap();
    assert!(super::finger(
        &mut p,
        2,
        0,
        c1x,
        c1y,
        PointerKind::Touch,
        7.
    ));
    assert!(!super::finger(
        &mut p,
        1,
        1,
        c2x,
        c2y,
        PointerKind::Touch,
        8.
    ));
    assert!(super::finger(
        &mut p,
        2,
        1,
        c1x,
        c1y,
        PointerKind::Touch,
        9.
    ));

    assert_eq!(
        slot_str(&p, "log"),
        " b1-d#2=true b2-d#3=false b1-m#2=true b1-m#2=true b1-u#2=true b1-d#4=false b1-u#4=false"
    );
}

#[test]
fn disabled_inert_pointer_events_none_and_display_none_ancestor_edge_cases() {
    // 1) `disabled=true` or `inert=true` on `board` BEFORE down blocks starting the drag.
    for attr in ["disabled=true", "inert=true"] {
        let source = format!(
            r#"component App
  state log = ""
  action note(tag: string, e: PointerEvent)
    log = `${{log}} ${{tag}}`
  view
    row testId="board" width=300 height=120 {attr} pointerdown=note("d") pointermove=note("m") pointerup=note("u")
      box testId="card" width=120 height=80
"#
        );
        let mut p = boot(&source);
        let (cx, cy) = center(&mut p, "card");
        p.pointer_down(cx, cy, 1.).unwrap();
        p.pointer_move(cx + 20., cy, 2.).unwrap();
        p.pointer_up(cx + 20., cy, 3.).unwrap();
        assert_eq!(slot_str(&p, "log"), "", "{attr}");
    }

    // 2) `disabled=true` or `inert=true` on `card` MID-DRAG drops `card`'s press while keeping `board`.
    for attr in ["disabled", "inert"] {
        let source = format!(
            r#"component App
  state lockCard = false
  state cardPresses = 0
  state log = ""
  action down(e: PointerEvent)
    log = `${{log}} d`
  action moved(e: PointerEvent)
    log = `${{log}} m`
    lockCard = true
  action up(e: PointerEvent)
    log = `${{log}} u`
  action cancel(e: PointerEvent)
    log = `${{log}} c`
  action cardPress
    cardPresses = cardPresses + 1
  view
    row testId="board" width=300 height=120 touch-action="none" pointerdown=down pointermove=moved pointerup=up pointercancel=cancel
      button "Card" testId="card" width=120 height=80 {attr}=lockCard press=cardPress
"#
        );
        let mut p = boot(&source);
        let (cx, cy) = center(&mut p, "card");
        p.pointer_down(cx, cy, 1.).unwrap();
        p.pointer_move(cx + 5., cy, 2.).unwrap();
        p.pointer_move(cx + 10., cy, 3.).unwrap();
        p.pointer_up(cx + 10., cy, 4.).unwrap();
        assert_eq!(slot_str(&p, "log"), " d m m u", "{attr}");
        assert_eq!(slot_num(&p, "cardPresses"), 0, "{attr}");
    }

    // 3) `inert=true` on `board` MID-DRAG (after `card` already removed) cancels `board` immediately.
    const INERT_BOARD: &str = r#"component App
  state showCard = true
  state lockBoard = false
  state step = 0
  state log = ""
  action down(e: PointerEvent)
    log = `${log} d`
  action moved(e: PointerEvent)
    log = `${log} m`
    if step == 0
      step = 1
      showCard = false
    else if step == 1
      step = 2
      lockBoard = true
  action up(e: PointerEvent)
    log = `${log} u`
  action cancel(e: PointerEvent)
    log = `${log} c`
  view
    row testId="board" width=300 height=120 inert=lockBoard touch-action="none" pointerdown=down pointermove=moved pointerup=up pointercancel=cancel
      if showCard
        box testId="card" width=120 height=80
"#;
    let mut p = boot(INERT_BOARD);
    let (cx, cy) = center(&mut p, "card");
    p.pointer_down(cx, cy, 1.).unwrap();
    p.pointer_move(cx + 10., cy, 2.).unwrap();
    assert_eq!(slot_str(&p, "log"), " d m");
    p.pointer_move(cx + 20., cy, 3.).unwrap();
    assert_eq!(slot_str(&p, "log"), " d m m c");
    p.pointer_move(cx + 30., cy, 4.).unwrap();
    p.pointer_up(cx + 30., cy, 5.).unwrap();
    assert_eq!(slot_str(&p, "log"), " d m m c");

    // 4) `pointer-events="none"` on `board` with `pointer-events="auto"` on `card` starts on
    // `card` and continues delivering `pointermove` and `pointerup` to `board` after `card` leaves.
    const PE_NONE: &str = r#"component App
  state showCard = true
  state log = ""
  action down(e: PointerEvent)
    log = `${log} d`
  action moved(e: PointerEvent)
    log = `${log} m`
    showCard = false
  action up(e: PointerEvent)
    log = `${log} u`
  action cancel(e: PointerEvent)
    log = `${log} c`
  view
    row testId="board" width=300 height=120 pointer-events="none" touch-action="none" pointerdown=down pointermove=moved pointerup=up pointercancel=cancel
      if showCard
        box testId="card" width=120 height=80 pointer-events="auto"
"#;
    let mut p = boot(PE_NONE);
    let (cx, cy) = center(&mut p, "card");
    p.pointer_down(cx, cy, 1.).unwrap();
    p.pointer_move(cx + 15., cy, 2.).unwrap();
    assert!(!has(&p, "card"));
    p.pointer_move(cx + 30., cy, 3.).unwrap();
    p.pointer_up(cx + 30., cy, 4.).unwrap();
    assert_eq!(slot_str(&p, "log"), " d m m u");

    // 5) `display="none"` on `board` mid-drag keeps the drag live for an outer visible holder.
    const DISPLAY_NONE: &str = r#"component App
  state hideBoard = false
  state log = ""
  action note(tag: string, e: PointerEvent)
    log = `${log} ${tag}`
  action boardMove(e: PointerEvent)
    log = `${log} bm`
    hideBoard = true
  view
    column width=400 height=300 pointerdown=note("od") pointerup=note("ou") pointercancel=note("oc")
      row testId="board" width=300 height=120 display=(hideBoard ? "none" : "flex") touch-action="none" pointerdown=note("bd") pointermove=boardMove pointerup=note("bu") pointercancel=note("bc")
        box testId="card" width=120 height=80
"#;
    let mut p = boot(DISPLAY_NONE);
    let (cx, cy) = center(&mut p, "card");
    p.pointer_down(cx, cy, 1.).unwrap();
    p.pointer_move(cx + 10., cy, 2.).unwrap();
    p.pointer_move(cx + 25., cy, 3.).unwrap();
    p.pointer_up(cx + 25., cy, 4.).unwrap();
    assert_eq!(slot_str(&p, "log"), " bd od bm ou");
}

#[test]
fn mouse_drag_over_canvas_after_child_removal_emits_no_free_hover_and_press_and_pan_stay_intact() {
    // 1) Dragging over a sibling `<canvas>` while `board` holds the drag after `card` leaves
    // must not send free hover moves (`buttons=0`) to the canvas.
    const WITH_CANVAS: &str = r#"component App
  state showCard = true
  state boardLog = ""
  state canvasMoves = 0
  action down(e: PointerEvent)
    boardLog = `${boardLog} d`
  action moved(e: PointerEvent)
    boardLog = `${boardLog} m`
    showCard = false
  action up(e: PointerEvent)
    boardLog = `${boardLog} u`
  action canvasMove(e: PointerEvent)
    canvasMoves = canvasMoves + 1
  view
    row width=480 height=200 gap=12
      row testId="board" width=200 height=120 touch-action="none" pointerdown=down pointermove=moved pointerup=up
        if showCard
          box testId="card" width=120 height=80
      canvas testId="pad" width=200 height=120 pointermove=canvasMove
"#;
    let mut p = boot(WITH_CANVAS);
    let (cx, cy) = center(&mut p, "card");
    let (px, py) = center(&mut p, "pad");
    p.pointer_down(cx, cy, 1.).unwrap();
    p.pointer_move(cx + 15., cy, 2.).unwrap();
    assert!(!has(&p, "card"));
    p.pointer_move(px, py, 3.).unwrap();
    p.pointer_up(px, py, 4.).unwrap();
    assert_eq!(slot_str(&p, "boardLog"), " d m m u");
    assert_eq!(slot_num(&p, "canvasMoves"), 0);

    // 2) Ordinary press on a non-removed card inside `board` still fires both `pointer*` and `press`.
    let mut p = boot(BOARD_SOURCE);
    let (cx, cy) = center(&mut p, "card");
    p.pointer_down(cx, cy, 1.).unwrap();
    p.pointer_up(cx, cy, 2.).unwrap();
    assert_eq!(slot_num(&p, "downs"), 1);
    assert_eq!(slot_num(&p, "ups"), 1);
    assert_eq!(slot_num(&p, "cardPresses"), 1);

    // 3) `pan` on a parent that removes its child on pan still fires `pointercancel` then `panrelease(0, 0)`.
    const PAN_PARENT: &str = r#"component App
  state show = true
  state log = ""
  action down(e: PointerEvent)
    log = `${log} d`
  action panned(dx: number, dy: number)
    log = `${log} pan`
    show = false
  action released(vx: number, vy: number)
    log = `${log} rel(${vx},${vy})`
  action cancel(e: PointerEvent)
    log = `${log} c`
  action up(e: PointerEvent)
    log = `${log} u`
  view
    column testId="parent" width=300 height=200 touch-action="none" pan=panned panrelease=released pointerdown=down pointercancel=cancel pointerup=up
      if show
        box testId="child" width=140 height=80
"#;
    let mut p = boot(PAN_PARENT);
    let (cx, cy) = center(&mut p, "child");
    p.pointer_down(cx, cy, 1.).unwrap();
    p.pointer_move(cx + 40., cy, 2.).unwrap();
    p.pointer_up(cx + 40., cy, 3.).unwrap();
    assert_eq!(slot_str(&p, "log"), " d pan c rel(0,0)");
}
