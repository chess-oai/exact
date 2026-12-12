use super::*;
use crate::paint::stage::{Item, Place};
use crate::paint::Ghost;
use crate::placement::Placement;

const INK: u32 = 0xffc31752;

fn key(p: &Presenter<()>, name: &str) -> exact_kernel::NodeKey {
    p.host().kernel().node(id(p, name)).unwrap().key
}

fn ghost(p: &Presenter<()>, name: &str) -> Ghost {
    Ghost {
        wrapper: key(p, name),
        at: (20., 20.),
        scale: 1.,
        opacity: 1.,
        shadow: 0.,
    }
}

fn canvas_painter(p: &Presenter<()>) -> Painter {
    Painter::new(p.text().clone(), 1., Box::new(Recorder::new()))
}

fn solid_ink_at(ops: &[u32], x: f32, y: f32) -> bool {
    let mut pixel = Pixmap::new(1, 1).unwrap();
    let mut paint = tiny_skia::Paint::default();
    paint.set_color_rgba8(0xc3, 0x17, 0x52, 0xff);
    let mut at = 0;
    let mut matrix = Transform::identity();
    while at < ops.len() {
        let word = |n| f32::from_bits(ops[at + n]);
        if ops[at] == MATRIX {
            matrix = Transform::from_row(word(1), word(2), word(3), word(4), word(5), word(6));
        }
        if ops[at] == RRECT && ops[at + 1] == INK {
            let rect = tiny_skia::Rect::from_xywh(word(2), word(3), word(4), word(5)).unwrap();
            pixel.fill_rect(rect, &paint, matrix.post_translate(-x, -y), None);
        }
        at = end(ops, at).unwrap();
    }
    pixel.pixel(0, 0).unwrap().alpha() == 0xff
}

#[test]
fn a_hidden_sized_audio_control_plays_boxless_from_an_outside_button() {
    let mut p = boot(
        r#"component App
  state paused = true
  action play
    paused = false
  view
    column
      button "Play" press=play testId="play"
      column visibility="hidden"
        audio "assets/hidden.mp3" controls=true width=40 height=40 paused=paused testId="radio"
"#,
        PainterChoice::Canvas,
    );
    let mut frames = MediaFrames::default();
    let radio = id(&p, "radio");
    boxless(once(&frames.frame(&mut p), radio), true);
    tap(&mut p, "play");
    boxless(once(&frames.frame(&mut p), radio), false);
}

#[test]
fn undragged_rows_replay_while_the_ghost_alone_names_its_players() {
    let p = boot(
        r#"component App
  view
    list height=180
      column visibility="hidden" height=80 testId="row"
        audio "assets/dragged.mp3" controls=true width=40 height=40 paused=false testId="radio"
        audio "assets/none.mp3" display="none" paused=false testId="none"
        test-map width=30 height=30 testId="map"
      column visibility="hidden" height=40 testId="other"
        test-map width=20 height=20 testId="other-map"
"#,
        PainterChoice::Cpu,
    );
    let mut painter = canvas_painter(&p);
    let mut frames = MediaFrames::default();
    let (row, other) = (ghost(&p, "row"), ghost(&p, "other"));
    for (dragged, replayed) in [
        (None, [Some(false), Some(false)]),
        (None, [Some(true), Some(true)]),
        (Some(row), [None, Some(true)]),
        (Some(row), [None, Some(true)]),
        (Some(other), [Some(false), None]),
        (None, [Some(true), Some(false)]),
        (None, [Some(true), Some(true)]),
    ] {
        painter.lift.ghost = dragged;
        paint(&p, &mut painter, &|_| false);
        let records = frames.read();
        for (key, replayed) in [row.wrapper, other.wrapper].into_iter().zip(replayed) {
            let retained = painter.retained_row_id(key);
            if let Some(replayed) = replayed {
                let id = retained.expect("the undragged row is retained");
                assert!(frames.drawn.contains(&id), "frame draws retained row {id}");
                assert_eq!(!frames.defined.contains(&id), replayed, "row {id}");
            } else {
                assert!(retained.is_none(), "the dragged row is freed");
            }
        }

        let audio = once(&records, id(&p, "radio"));
        let module = once(&records, id(&p, "map"));
        boxless(once(&records, id(&p, "none")), false);
        if dragged == Some(row) {
            sized(audio, (40., 40.));
            sized(module, (30., 30.));
        } else {
            boxless(audio, false);
            assert!(module.held);
        }
        let module = once(&records, id(&p, "other-map"));
        if dragged == Some(other) {
            sized(module, (20., 20.));
        } else {
            assert!(module.held);
        }
    }
}

#[test]
fn an_open_popover_keeps_its_players_when_its_row_is_dragged() {
    let mut p = boot(
        r#"component App
  view
    column
      button "Open" popovertarget="station" testId="open"
      list height=180
        column visibility="hidden" height=80 testId="row"
          column popover="manual" id="station" width=120 height=120 visibility="visible"
            audio "assets/radio.mp3" controls=true width=40 height=40 paused=false testId="radio"
            test-map width=30 height=30 testId="map"
        box height=40
"#,
        PainterChoice::Cpu,
    );
    p.serve_overlays();
    tap(&mut p, "open");
    assert!(p.top_open());

    let mut painter = canvas_painter(&p);
    painter.alerts.clone_from(&p.brush.alerts);
    let mut frames = MediaFrames::default();
    for dragged in [None, Some(ghost(&p, "row"))] {
        painter.lift.ghost = dragged;
        paint(&p, &mut painter, &|_| false);
        let records = frames.read();
        sized(once(&records, id(&p, "radio")), (40., 40.));
        sized(once(&records, id(&p, "map")), (30., 30.));
    }
}

#[test]
fn a_ghost_names_its_rows_audio_inside_an_open_dialog() {
    let mut p = boot(
        r#"component App
  view
    column
      button "Open" commandfor="station" command="show-modal" testId="open"
      dialog id="station" width=160 height=180
        list height=140
          column visibility="hidden" height=80 testId="row"
            audio "assets/radio.mp3" controls=true width=40 height=40 paused=false testId="radio"
          box height=40
"#,
        PainterChoice::Cpu,
    );
    p.serve_overlays();
    tap(&mut p, "open");
    assert!(p.top_open());

    let mut painter = canvas_painter(&p);
    painter.alerts.clone_from(&p.brush.alerts);
    let mut frames = MediaFrames::default();
    let radio = id(&p, "radio");
    paint(&p, &mut painter, &|_| false);
    boxless(once(&frames.read(), radio), false);

    painter.lift.ghost = Some(ghost(&p, "row"));
    paint(&p, &mut painter, &|_| false);
    sized(once(&frames.read(), radio), (40., 40.));
}

#[test]
fn the_ghost_draws_a_nested_lists_ink_and_names_its_audio() {
    let p = boot(
        r##"component App
  view
    list height=180
      column visibility="hidden" height=120 testId="row"
        list height=100
          column height=60 background-color="#c31752" testId="inner"
            audio "assets/nested.mp3" controls=true width=40 height=40 paused=false testId="radio"
          box height=60
      box height=40
"##,
        PainterChoice::Cpu,
    );
    let mut painter = canvas_painter(&p);
    let mut frames = MediaFrames::default();
    let radio = id(&p, "radio");
    paint(&p, &mut painter, &|_| false);
    boxless(once(&frames.read(), radio), false);
    let inner_key = key(&p, "inner");
    let inner = painter
        .retained_row_id(inner_key)
        .expect("inner row retained");
    assert!(frames.drawn.contains(&inner));

    painter.lift.ghost = Some(ghost(&p, "row"));
    paint(&p, &mut painter, &|_| false);
    let ops = FINISHED.with(|f| f.borrow_mut().take()).unwrap();
    let records = frames.records(&ops);
    assert!(painter.retained_row_id(inner_key).is_none());
    assert!(!frames.drawn.contains(&inner));
    assert!(frames.freeing_rows.contains(&inner));
    sized(once(&records, radio), (40., 40.));
    assert!(
        solid_ink_at(&ops, 80., 30.),
        "the inner background paints inside the ghost"
    );
    paint(&p, &mut painter, &|_| false);
    sized(once(&frames.read(), radio), (40., 40.));
    assert!(!frames.rows.contains_key(&inner));
}

#[test]
fn the_ghost_alone_names_a_fixed_audio_control_that_escapes_the_lists_clip() {
    let p = boot(
        r#"component App
  view
    list height=180
      column height=90 overflow="hidden" testId="row"
        audio "assets/fixed.mp3" position="fixed" top=100 left=20 width=40 height=40 controls=true paused=false testId="radio"
      box height=40
"#,
        PainterChoice::Cpu,
    );
    let mut painter = canvas_painter(&p);
    let mut frames = MediaFrames::default();
    let radio = id(&p, "radio");
    paint(&p, &mut painter, &|_| false);
    sized(once(&frames.read(), radio), (40., 40.));
    painter.lift.ghost = Some(ghost(&p, "row"));
    paint(&p, &mut painter, &|_| false);
    boxless(once(&frames.read(), radio), false);
}

#[test]
fn the_ghost_alone_names_players_in_a_composite_canvas() {
    let p = boot(
        r#"component App
  view
    canvas width=180 height=160 testId="canvas"
      list height=160
        column visibility="hidden" height=80 testId="row"
          audio "assets/composite.mp3" controls=true width=40 height=40 paused=false testId="radio"
          test-map width=30 height=30 testId="map"
        box height=40
"#,
        PainterChoice::Cpu,
    );
    let mut painter = canvas_painter(&p);
    let canvas = id(&p, "canvas");
    painter.composites.canvases.insert(canvas);
    painter.lift.ghost = Some(ghost(&p, "row"));
    let mut frames = MediaFrames::default();
    for hidden in [false, true] {
        paint(&p, &mut painter, &|id| hidden && id == canvas);
        let records = frames.read();
        sized(once(&records, id(&p, "radio")), (40., 40.));
        sized(once(&records, id(&p, "map")), (30., 30.));
    }
}

fn staged_sheet(placed: Option<&str>) {
    let p = boot(
        r##"component App
  view
    canvas width=160 height=160 testId="canvas"
      column width=140 height=140 testId="child"
        column width=120 height=120 background-color="#c31752" testId="sheet"
          audio "assets/radio.mp3" controls=true width=40 height=40 paused=false testId="radio"
          test-map width=30 height=30 testId="map"
"##,
        PainterChoice::Cpu,
    );
    let mut painter = canvas_painter(&p);
    let mut frames = MediaFrames::default();
    let (canvas, sheet) = (id(&p, "canvas"), id(&p, "sheet"));
    if let Some(placed) = placed {
        painter.placements.insert(
            id(&p, placed),
            Placement::Visible {
                h: [1., 0., 0., 0., 1., 0., 0., 0., 1.],
                canvas,
                depth: 0.,
                opacity: 1.,
                clip_depth: [[0., 0., 1.]; 2],
            },
        );
    } else {
        painter.composites.canvases.insert(canvas);
    }
    painter.stage.skip.push(sheet);
    painter.stage.sheets.push(Item::Route {
        id: sheet,
        place: Place::Border(Transform::from_translate(40., 40.)),
        tape: false,
    });
    paint(&p, &mut painter, &|_| false);
    let ops = FINISHED.with(|f| f.borrow_mut().take()).unwrap();
    if placed.is_none() {
        assert!(
            solid_ink_at(&ops, 140., 140.),
            "the stage paints the sheet's ink where it places the sheet"
        );
        let (_, picture) = painter
            .composites
            .pictures
            .iter()
            .find(|(id, _)| *id == canvas)
            .expect("composite canvas picture");
        assert!(
            picture.pixels().iter().all(|p| p.alpha() == 0),
            "a staged sheet must not also draw its ink into the composite canvas's picture"
        );
    } else if placed == Some("child") {
        assert!(
            solid_ink_at(&ops, 140., 140.),
            "the stage paints the sheet's ink where it places the sheet"
        );
        let mut at = 0;
        let mut picture_has_ink = false;
        while at < ops.len() {
            if matches!(ops[at], IMAGE | IMAGE_RRECT) {
                picture_has_ink |= with_pending(|pictures| {
                    let Some(Picture::Canvas(picture)) = pictures.get(&ops[at + 1]) else {
                        return false;
                    };
                    picture.pixels().iter().any(|pixel| {
                        [pixel.alpha(), pixel.red(), pixel.green(), pixel.blue()]
                            == INK.to_be_bytes()
                    })
                });
            }
            at = end(&ops, at).unwrap();
        }
        assert!(
            !picture_has_ink,
            "a staged sheet under a placed child must not draw its ink into the child's picture"
        );
    }
    let records = frames.records(&ops);
    let (radio, map) = (id(&p, "radio"), id(&p, "map"));
    if placed == Some("sheet") {
        boxless(once(&records, radio), false);
        assert!(once(&records, map).held);
        let mut at = 0;
        let mut draws_ink = false;
        while at < ops.len() {
            if matches!(ops[at], IMAGE | IMAGE_RRECT) {
                draws_ink |= with_pending(|pictures| {
                    let Some(Picture::Canvas(picture)) = pictures.get(&ops[at + 1]) else {
                        return false;
                    };
                    picture.pixel(10, 10).is_some_and(|pixel| {
                        [pixel.alpha(), pixel.red(), pixel.green(), pixel.blue()]
                            == INK.to_be_bytes()
                    })
                });
            }
            at = end(&ops, at).unwrap();
        }
        assert!(draws_ink, "the stage draws the placed sheet's picture");
        painter.lift.ghost = Some(ghost(&p, "sheet"));
        paint(&p, &mut painter, &|_| false);
        let records = frames.read();
        boxless(once(&records, radio), false);
        assert!(once(&records, map).held);
        return;
    }
    sized(once(&records, radio), (40., 40.));
    sized(once(&records, map), (30., 30.));

    for wrapper in ["child", "sheet"] {
        painter.lift.ghost = Some(ghost(&p, wrapper));
        paint(&p, &mut painter, &|_| false);
        let records = frames.read();
        sized(once(&records, radio), (40., 40.));
        sized(once(&records, map), (30., 30.));
    }

    painter.stage.sheets.clear();
    for dragged in [None, Some(ghost(&p, "child"))] {
        painter.lift.ghost = dragged;
        paint(&p, &mut painter, &|_| false);
        let records = frames.read();
        boxless(once(&records, radio), false);
        let module = once(&records, map);
        assert!(module.held);
        assert_eq!(module.size, (0., 0.));
    }
}

#[test]
fn a_staged_sheet_under_a_composite_canvas_draws_ink_and_players_on_the_stage() {
    staged_sheet(None);
}

#[test]
fn a_staged_sheet_under_a_placed_child_names_its_players_on_the_stage() {
    staged_sheet(Some("child"));
}

#[test]
fn a_staged_sheet_that_is_a_placed_child_draws_its_picture_and_names_its_players() {
    staged_sheet(Some("sheet"));
}

#[test]
fn a_ghost_alone_names_fixed_audio_deferred_from_a_lifted_navigation_source() {
    let mut p = phone(
        r#"routes nav
  home "/"
    detail "/detail"
component App
  state rows = ["dragged"]
  action push
    nav = push(nav, "/detail")
  action drop(item: string, before: option<string>)
    rows = rows
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            button "Open" press=push testId="push"
            column id="card" width=160 height=90 overflow="hidden" testId="card"
              list id="cards" height=90 appearance="none" virtualized=true reorderGroup="cards" reorderdrop=drop
                for item in rows key=item
                  column height=120 reorderFor="cards" testId="row"
                    audio "assets/fixed.mp3" position="fixed" top=200 left=20 width=40 height=40 controls=true paused=false testId="radio"
        if e.name == "detail"
          column navigationKey=`${e.id}` navigationSource="card" position="absolute" inset=0
            text "Detail"
"#,
    );
    let mut frames = MediaFrames::default();
    let initial = frames.frame(&mut p);
    let radio = id(&p, "radio");
    sized(once(&initial, radio), (40., 40.));
    tap(&mut p, "push");
    p.tick(p.host().now() + 16.);
    sized(once(&frames.frame(&mut p), radio), (40., 40.));
    let card = key(&p, "card");
    assert!(p
        .brush
        .stage
        .crossing
        .iter()
        .any(|c| c.lift.is_some_and(|(source, ..)| source == card)));

    let mut painter = canvas_painter(&p);
    std::mem::swap(&mut painter, &mut p.brush);
    painter.lift.ghost = Some(ghost(&p, "row"));
    paint(&p, &mut painter, &|_| false);
    once(&frames.read(), radio);
}

#[test]
fn a_fixed_audio_control_has_one_owner_through_a_navigation_sources_push_and_back() {
    for overflow in ["", r#"overflow="hidden""#] {
        let source = format!(
            r#"routes nav
  home "/"
    detail "/detail"
component App
  action push
    nav = push(nav, "/detail")
  action back
    nav = back(nav)
  view
    main navigationKey=`${{top(nav).id}}` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${{e.id}}` position="absolute" inset=0
            button "Open" press=push testId="push"
            column id="card" width=160 height=90 {overflow}
              row position="fixed" top=200 left=10 width=80 height=40
                audio "assets/lifted.mp3" controls=true width=40 height=40 paused=false testId="radio"
                test-map width=30 height=30 testId="map"
        if e.name == "detail"
          column navigationKey=`${{e.id}}` navigationSource="card" position="absolute" inset=0
            text "Detail"
"#
        );
        let mut p = phone(&source);
        let mut frames = MediaFrames::default();
        let (radio, map) = (id(&p, "radio"), id(&p, "map"));
        let initial = frames.frame(&mut p);
        sized(once(&initial, radio), (40., 40.));
        sized(once(&initial, map), (30., 30.));
        for pushing in [true, false] {
            if pushing {
                tap(&mut p, "push");
            } else {
                assert!(p.system_back(p.host().now()));
                p.run_commands(|| ());
            }
            let end = p.stage_settles_at().expect("transition end");
            let mut lifted = false;
            loop {
                let records = frames.frame(&mut p);
                let audio = once(&records, radio);
                let module = once(&records, map);
                if p.brush.stage.crossing.iter().any(|c| c.lift.is_some()) {
                    lifted = true;
                    if overflow.is_empty() {
                        boxless(audio, false);
                        assert!(module.held);
                    } else {
                        sized(audio, (40., 40.));
                        sized(module, (30., 30.));
                    }
                }
                if p.host().now() == end {
                    if pushing {
                        boxless(audio, false);
                        assert!(module.held);
                    } else {
                        sized(audio, (40., 40.));
                        sized(module, (30., 30.));
                    }
                    break;
                }
                p.tick((p.host().now() + 16.).min(end));
            }
            assert!(lifted);
        }
    }
}

#[test]
fn a_pinned_row_sees_players_inside_its_shared_element() {
    use crate::paint::stage::Item;
    let mut frames = MediaFrames::default();
    let mut p = phone(
        r#"component App
  state selected = "home"
  action open
    selected = "sheet"
  action back
    selected = "home"
  view
    main navigationKey=selected navigationBack="back" width="100%" height="100%"
      column navigationKey="home" position="absolute" inset=0
        button "Open" press=open testId="open"
      column navigationKey="sheet" navigationPresentation="modal" position="absolute" inset=0 testId="sheet"
        button "Close" press=back testId="close"
        list height=140
          column height=100 testId="row"
            column sharedElement="card" width=80 height=80
              audio "assets/row.mp3" controls=true width=40 height=40 paused=false testId="row-radio"
              test-map width=30 height=30 testId="map"
          text "Another row" height=40
"#,
    );
    let sheet = id(&p, "sheet");
    let key = p.host().kernel().node(sheet).unwrap().key;
    let (row_radio, map) = (id(&p, "row-radio"), id(&p, "map"));
    let row_key = p.host().kernel().node(id(&p, "row")).unwrap().key;
    frames.frame(&mut p);
    tap(&mut p, "open");
    let opened = p.stage_settles_at().unwrap();
    p.tick(opened);
    let shown = frames.frame(&mut p);
    sized(once(&shown, row_radio), (40., 40.));
    sized(once(&shown, map), (30., 30.));
    let row = p
        .brush
        .retained_row_id(row_key)
        .expect("open sheet keeps its row");
    // Also verify Recorder::row_names_native directly traverses shared::SET.
    let mut rec = Recorder::new();
    rec.begin(200., 200., 1.);
    rec.row_begin(1, (0., 0.), None);
    let shared = crate::paint::SharedElement {
        key: 7,
        rect: (0., 0., 80., 60.),
        radius: 0.,
        opacity: 1.,
        transform: Transform::identity(),
        crop: None,
        image: None,
        fit: 0,
        content: (0., 0., 80., 60.),
    };
    assert!(rec.shared_begin(&shared));
    rec.native(
        row_radio,
        NativeKind::Video,
        &Shape::rect((0., 0., 40., 40.)),
        Transform::identity(),
        "{}",
        false,
    );
    rec.shared_end();
    assert_eq!(rec.row_end((0., 0., 80., 60.)), 1);
    assert!(rec.row_names_native(1, row_radio));
    assert!(!rec.row_names_native(1, map));

    tap(&mut p, "close");
    let settled = p.stage_settles_at().unwrap();
    let mut at = p.host().now();
    while at < settled {
        p.tick(at);
        let closing = frames.frame(&mut p);
        assert!(p
            .brush
            .stage
            .sheets
            .iter()
            .any(|item| matches!(item, Item::Taped(taped, _) if *taped == key)));
        assert!(frames.drawn.contains(&row));
        sized(once(&closing, row_radio), (40., 40.));
        sized(once(&closing, map), (30., 30.));
        at += 16.;
    }
    p.tick(settled);
    let done = frames.frame(&mut p);
    boxless(once(&done, row_radio), false);
    assert!(once(&done, map).held);
}

#[test]
fn retained_row_and_collapsed_list_cull_media_by_their_own_clips() {
    let mut frames = MediaFrames::default();
    let mut p = boot(
        r#"component App
  state paused = true
  state open = false
  action play
    paused = false
  action toggle
    open = !open
  view
    column
      button "Play" press=play testId="play"
      button "Toggle" press=toggle testId="toggle"
      list height=160
        column height=300 testId="in-row"
          column height=(open ? 100 : 0) flex-shrink=0 overflow="hidden"
            box height=20 flex-shrink=0
            audio "assets/row-collapsed.mp3" controls=true width=60 height=40 flex-shrink=0 paused=paused testId="row-collapsed"
            video "assets/row-collapsed.mp4" width=60 height=40 flex-shrink=0 testId="row-collapsed-video"
          column height=(open ? 100 : 10) flex-shrink=0 overflow="hidden"
            box height=20 flex-shrink=0
            audio "assets/row-below.mp3" controls=true width=60 height=40 flex-shrink=0 paused=paused testId="row-below"
            video "assets/row-below.mp4" width=60 height=40 flex-shrink=0 testId="row-below-video"
          column sharedElement="card" width=80 height=90 flex-shrink=0
            column height=(open ? 90 : 0) flex-shrink=0 overflow="hidden"
              audio "assets/shared-collapsed.mp3" controls=true width=60 height=40 flex-shrink=0 paused=paused testId="shared-collapsed"
              video "assets/shared-collapsed.mp4" width=60 height=40 flex-shrink=0 testId="shared-collapsed-video"
      column height=(open ? 120 : 0) flex-shrink=0 overflow="hidden"
        list height=120
          column height=90 testId="collapsed-list-row"
            audio "assets/list-collapsed.mp3" controls=true width=60 height=40 flex-shrink=0 paused=paused testId="list-collapsed"
            video "assets/list-collapsed.mp4" width=60 height=40 flex-shrink=0 testId="list-collapsed-video"
"#,
        PainterChoice::Canvas,
    );
    let audios = [
        id(&p, "row-collapsed"),
        id(&p, "row-below"),
        id(&p, "shared-collapsed"),
        id(&p, "list-collapsed"),
    ];
    let videos = [
        id(&p, "row-collapsed-video"),
        id(&p, "row-below-video"),
        id(&p, "shared-collapsed-video"),
        id(&p, "list-collapsed-video"),
    ];
    let check_culled = |records: &[NativeRecord], paused| {
        for v in videos {
            assert!(
                !records.iter().any(|r| r.id == v),
                "culled video {v} must be released: {records:?}"
            );
        }
        for a in audios {
            boxless(once(records, a), paused);
        }
    };
    check_culled(&frames.frame(&mut p), true);
    tap(&mut p, "play");
    check_culled(&frames.frame(&mut p), false);
    tap(&mut p, "toggle");
    let shown = frames.frame(&mut p);
    for id in audios.into_iter().chain(videos) {
        sized(once(&shown, id), (60., 40.));
    }
    tap(&mut p, "toggle");
    check_culled(&frames.frame(&mut p), false);
}

#[test]
fn a_pinned_rows_player_hears_paused_change_during_closing_tape() {
    use crate::paint::stage::Item;
    let mut frames = MediaFrames::default();
    let mut p = phone(
        r#"component App
  state selected = "home"
  state paused = false
  action open
    selected = "sheet"
    paused = false
  action back
    selected = "home"
    paused = true
  view
    main navigationKey=selected navigationBack="back" width="100%" height="100%"
      column navigationKey="home" position="absolute" inset=0
        button "Open" press=open testId="open"
      column navigationKey="sheet" navigationPresentation="modal" position="absolute" inset=0 testId="sheet"
        button "Close" press=back testId="close"
        audio "assets/sheet.mp3" paused=paused testId="radio"
        list height=140
          column height=80 testId="row"
            audio "assets/row.mp3" controls=true width=40 height=40 paused=paused testId="row-radio"
            test-map width=30 height=30 testId="map"
          text "Another row" height=40
"#,
    );
    let sheet = id(&p, "sheet");
    let key = p.host().kernel().node(sheet).unwrap().key;
    let (radio, row_radio, map) = (id(&p, "radio"), id(&p, "row-radio"), id(&p, "map"));
    let row_key = p.host().kernel().node(id(&p, "row")).unwrap().key;
    frames.frame(&mut p);
    tap(&mut p, "open");
    let opened = p.stage_settles_at().unwrap();
    p.tick(opened);
    let shown = frames.frame(&mut p);
    boxless(once(&shown, radio), false);
    let row_audio = once(&shown, row_radio);
    sized(row_audio, (40., 40.));
    assert_eq!(row_audio.props["paused"], false);
    sized(once(&shown, map), (30., 30.));
    let row = p
        .brush
        .retained_row_id(row_key)
        .expect("open sheet keeps its row");

    // Closing the sheet also pauses audio: the pinned row releases at once so
    // the row's player hears paused=true on the first closing frame.
    tap(&mut p, "close");
    let settled = p.stage_settles_at().unwrap();
    let now = p.host().now();
    assert!(now < settled);
    let closing = frames.frame(&mut p);
    assert!(p
        .brush
        .stage
        .sheets
        .iter()
        .any(|item| matches!(item, Item::Taped(taped, _) if *taped == key)));
    assert!(
        !frames.drawn.contains(&row),
        "stale pinned row must not ROW_DRAW"
    );
    assert!(
        frames.freeing_rows.contains(&row),
        "stale pinned row must ROW_FREE on the first closing frame"
    );
    boxless(once(&closing, radio), true);
    boxless(once(&closing, row_radio), true);
    assert!(once(&closing, map).held);

    p.tick(settled);
    let after = frames.frame(&mut p);
    boxless(once(&after, radio), true);
    boxless(once(&after, row_radio), true);
    assert!(once(&after, map).held);
}
