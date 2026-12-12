use super::*;
use crate::canvas::layer::HEADER_WORDS;
use crate::paint::{NativeKind, Painter, Scene};
use crate::presenter::top::SurfacePainter;
use crate::presenter::{PainterChoice, Presenter, Window};
use std::collections::{BTreeMap, BTreeSet};

#[path = "player_ownership_tests.rs"]
mod player_ownership_tests;

const VIEWPORT: (f32, f32) = (240., 320.);

#[derive(Clone, Debug)]
pub(crate) struct NativeRecord {
    id: u32,
    kind: u32,
    held: bool,
    size: (f32, f32),
    props: serde_json::Value,
}

#[derive(Default)]
struct MediaDrawing {
    records: Vec<NativeRecord>,
    layers: BTreeSet<u32>,
}

#[derive(Default)]
pub(crate) struct MediaFrames {
    rows: BTreeMap<u32, MediaDrawing>,
    layers: BTreeMap<u32, MediaDrawing>,
    unrowed: Vec<NativeRecord>,
    freeing_rows: Vec<u32>,
    freeing_layers: Vec<u32>,
    drawn: BTreeSet<u32>,
    defined: BTreeSet<u32>,
}

impl MediaFrames {
    fn read(&mut self) -> Vec<NativeRecord> {
        let ops = FINISHED
            .with(|f| f.borrow_mut().take())
            .expect("Canvas frame");
        self.records(&ops)
    }

    fn records(&mut self, ops: &[u32]) -> Vec<NativeRecord> {
        // ExactView.ingest queues frees for the next stream. Its native
        // row references are removed only after that stream has named theirs.
        let freeing_rows = std::mem::take(&mut self.freeing_rows);
        for id in self.freeing_layers.drain(..) {
            self.layers.remove(&id);
        }
        self.drawn.clear();
        self.defined.clear();
        let mut root = self.ingest(ops);
        for id in freeing_rows {
            self.rows.remove(&id);
        }
        self.unrowed.clone_from(&root.records);
        // Report the frame's records, including reused drawings. An
        // undrawn row can still own an element, as checked by holds().
        for id in self.defined.union(&self.drawn) {
            let row = &self.rows[id];
            root.records.extend_from_slice(&row.records);
            root.layers.extend(&row.layers);
        }
        let mut seen = BTreeSet::new();
        for id in root.layers {
            self.layer_records(id, &mut seen, &mut root.records);
        }
        root.records
    }

    fn ingest(&mut self, ops: &[u32]) -> MediaDrawing {
        let mut drawing = MediaDrawing::default();
        let mut at = 0;
        while at < ops.len() {
            let next = end(ops, at).expect("valid Canvas stream");
            let id = || ops[at + 1];
            match ops[at] {
                ROW_BEGIN => {
                    assert_eq!(ops[next - 1], ROW_END);
                    let body = self.ingest(&ops[at + 6..next - 1]);
                    assert!(self.rows.insert(id(), body).is_none());
                    self.defined.insert(id());
                }
                ROW_DRAW | ROW_DRAW_THROUGH => {
                    self.drawn.insert(id());
                }
                ROW_FREE => self.freeing_rows.push(id()),
                LAYER_REF => {
                    drawing.layers.insert(id());
                }
                LAYER_SET => {
                    let body = self.ingest(&ops[at + 3 + HEADER_WORDS..next]);
                    self.layers.insert(id(), body);
                    drawing.layers.insert(id());
                }
                LAYER_FREE => self.freeing_layers.push(id()),
                shared::SET => {
                    if let Some(body) = shared::set_body(&ops[at..next]) {
                        let inner = self.ingest(body);
                        drawing.records.extend(inner.records);
                        drawing.layers.extend(inner.layers);
                    }
                }
                NATIVE
                    if [NativeKind::Video as u32, NativeKind::Module as u32]
                        .contains(&(ops[at + 2] & 255)) =>
                {
                    let bytes: Vec<_> = ops[at + 16..next]
                        .iter()
                        .flat_map(|word| word.to_le_bytes())
                        .take(ops[at + 15] as usize)
                        .collect();
                    drawing.records.push(NativeRecord {
                        id: id(),
                        kind: ops[at + 2] & 255,
                        held: ops[at + 2] & (1 << 9) != 0,
                        size: (f32::from_bits(ops[at + 5]), f32::from_bits(ops[at + 6])),
                        props: serde_json::from_slice(&bytes).unwrap(),
                    });
                }
                _ => {}
            }
            at = next;
        }
        drawing
    }

    fn layer_records(&self, id: u32, seen: &mut BTreeSet<u32>, records: &mut Vec<NativeRecord>) {
        if seen.insert(id) {
            if let Some(layer) = self.layers.get(&id) {
                records.extend_from_slice(&layer.records);
                for &child in &layer.layers {
                    self.layer_records(child, seen, records);
                }
            }
        }
    }

    fn holds(&self, id: u32) -> bool {
        self.unrowed
            .iter()
            .chain(self.rows.values().flat_map(|row| &row.records))
            .chain(self.layers.values().flat_map(|layer| &layer.records))
            .any(|record| record.id == id)
    }

    pub(crate) fn frame<D: exact_runner::DataSource>(
        &mut self,
        p: &mut Presenter<D>,
    ) -> Vec<NativeRecord> {
        p.frame();
        self.read()
    }
}

fn boot(source: &str, choice: PainterChoice) -> Presenter<()> {
    let (p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        VIEWPORT,
        1.,
        std::path::PathBuf::new(),
        choice,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

fn id(p: &Presenter<()>, name: &str) -> u32 {
    let kernel = p.host().kernel();
    let key = kernel
        .find_by_test_id(name)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("missing test id {name}"));
    kernel.node_by_key(key).unwrap().id
}

fn tap(p: &mut Presenter<()>, name: &str) {
    p.tap(id(p, name)).unwrap();
    p.run_commands(|| ());
}

pub(crate) fn once(records: &[NativeRecord], id: u32) -> &NativeRecord {
    let mut matching = records.iter().filter(|r| r.id == id);
    let record = matching
        .next()
        .unwrap_or_else(|| panic!("missing record for {id}: {records:?}"));
    assert!(
        matching.next().is_none(),
        "multiple records for {id}: {records:?}"
    );
    record
}

pub(crate) fn sized(record: &NativeRecord, size: (f32, f32)) {
    assert_eq!(record.size, size, "{record:?}");
    assert!(!record.held, "{record:?}");
}

fn boxless(record: &NativeRecord, paused: bool) {
    assert_eq!(record.kind, NativeKind::Video as u32);
    assert_eq!(record.props["audio"], true);
    assert_eq!(record.size, (0., 0.));
    assert!(!record.held);
    assert_eq!(record.props["paused"], paused);
}

fn paint(p: &Presenter<()>, painter: &mut Painter, hidden: &dyn Fn(u32) -> bool) {
    let kernel = p.host().kernel();
    let scene = Scene {
        kernel,
        roots: &kernel.roots(),
        hidden,
        presented: &|id| p.host().presented(id),
        transformed_presented: &Default::default(),
        paths: &|_| None,
        filters: &|_| None,
        clips: &|_| None,
        scroll: &Default::default(),
        page: (0., 0.),
        images: &Default::default(),
        focus: None,
        selection: None,
        caret_upstream: false,
        pointer: None,
        controls: &Default::default(),
        chosen: &Default::default(),
        menu: None,
    };
    painter.paint(&scene, VIEWPORT).unwrap();
}

#[test]
fn media_frames_ingests_layers_and_holds_an_undrawn_row_until_its_free() {
    let mut recorder = Recorder::new();
    recorder.row_begin(1, (0., 0.), None);
    recorder.boxless_audio(10, "{}");
    recorder.row_end((0., 0., 40., 40.));
    recorder.layer_open(1, Transform::identity(), (0., 0.), (40., 40.), [0.; 8]);
    recorder.boxless_audio(11, "{}");
    recorder.layer_close();
    let mut frames = MediaFrames::default();
    let records = frames.records(&recorder.ops);
    once(&records, 10);
    once(&records, 11);
    assert!(frames.drawn.is_empty());
    assert!(frames.holds(10));
    assert!(frames.holds(11));

    frames.records(&[ROW_FREE, 1, LAYER_FREE, 1]);
    assert!(frames.holds(10));
    assert!(frames.holds(11));
    frames.records(&[]);
    assert!(!frames.holds(10));
    assert!(!frames.holds(11));
}

#[test]
fn boxless_audio_is_recorded_without_a_box() {
    let mut frames = MediaFrames::default();
    let mut p = boot(
        r#"component App
  view
    column width=160 height=160 overflow="hidden"
      audio "assets/radio.mp3" autoplay=true
      column display="none"
        column
          audio "assets/hidden.mp3" controls=true autoplay=true width=60 height=40
          video "assets/hidden.mp4" width=60 height=40
      column opacity=0
        column opacity=0
          audio "assets/transparent.mp3" autoplay=true
          video "assets/transparent.mp4" width=60 height=40
      column rotate="y 30deg" width=60 height=40
        audio "assets/rotated.mp3" paused=false
      column rotate="y 30deg" width=60 height=0
        audio "assets/flat.mp3" paused=false
      column filter="blur(2px)" width=60 height=40
        audio "assets/filtered.mp3" paused=false
      column clip-path="path('M 0 0')" width=60 height=40
        audio "assets/clipped.mp3" controls=true width=60 height=40 paused=false
      video "assets/visible.mp4" width=60 height=40
"#,
        PainterChoice::Canvas,
    );
    let players = frames.frame(&mut p);
    assert_eq!(players.len(), 8, "{players:?}");
    let player = |src: &str| {
        players
            .iter()
            .find(|r| r.props["src"] == src)
            .unwrap_or_else(|| panic!("missing {src}: {players:?}"))
    };
    let radio = player("assets/radio.mp3");
    assert_eq!(radio.size, (0., 0.));
    assert_eq!(radio.props["audio"], true);
    assert_eq!(radio.props["controls"], false);
    assert_eq!(radio.props["autoplay"], true);
    let hidden = player("assets/hidden.mp3");
    assert_eq!(hidden.size, (0., 0.));
    assert_eq!(hidden.props["controls"], true);
    let transparent = player("assets/transparent.mp3");
    assert_eq!(transparent.size, (0., 0.));
    assert_eq!(transparent.props["audio"], true);
    for src in [
        "assets/rotated.mp3",
        "assets/flat.mp3",
        "assets/filtered.mp3",
        "assets/clipped.mp3",
    ] {
        let audio = player(src);
        boxless(audio, false);
        assert_eq!(audio.props["session"], transparent.props["session"]);
    }
    let video = player("assets/visible.mp4");
    assert_eq!(video.size, (60., 40.));
    assert_eq!(video.props["audio"], false);
}

/// @ref LLP 1013.002 D5 — a hidden mover's video stays held at boot and when its destination goes away.
/// Its audio stays boxless. The closed popover exercises the hidden walk over the movers' authored parent.
#[test]
fn a_hidden_movers_video_is_held() {
    let mut frames = MediaFrames::default();
    let mut p = boot(
        r#"component App
  state tab = "card"
  action leave
    tab = "other"
  view
    column width=160 height=160
      button "Leave" press=leave testId="leave"
      if tab == "card"
        box id="card" width=80 height=60
      column popover="auto"
        column portal="nowhere"
          video "assets/boot.mp4" autoplay=true muted=true width=60 height=40
          audio "assets/boot.mp3" autoplay=true
        column portal="card"
          video "assets/moved.mp4" width=60 height=40
"#,
        PainterChoice::Canvas,
    );
    let mut players = |p: &mut Presenter<()>| {
        let mut named: Vec<_> = frames
            .frame(p)
            .into_iter()
            .map(|r| {
                (
                    r.props["src"].as_str().unwrap().to_owned(),
                    r.held,
                    r.size.0,
                )
            })
            .collect();
        named.sort_by(|a, b| a.0.cmp(&b.0));
        named
    };
    let named = |src: &str, held, w| (src.to_owned(), held, w);
    assert_eq!(
        players(&mut p),
        [
            named("assets/boot.mp3", false, 0.),
            named("assets/boot.mp4", true, 0.),
            named("assets/moved.mp4", false, 60.),
        ]
    );
    tap(&mut p, "leave");
    assert_eq!(
        players(&mut p),
        [
            named("assets/boot.mp3", false, 0.),
            named("assets/boot.mp4", true, 0.),
            named("assets/moved.mp4", true, 0.),
        ]
    );
}

#[test]
fn boxless_audio_plays_from_a_closed_dialog() {
    let mut frames = MediaFrames::default();
    let mut p = boot(
        r#"component App
  state paused = true
  action play
    paused = false
  view
    column
      button "Play" press=play testId="play"
      dialog id="station"
        audio "assets/radio.mp3" paused=paused testId="radio"
        button "Close" commandfor="station" command="close" testId="close"
"#,
        PainterChoice::Canvas,
    );
    let radio = id(&p, "radio");
    let close = id(&p, "close");
    for paused in [true, false] {
        if !paused {
            tap(&mut p, "play");
        }
        let players = frames.frame(&mut p);
        assert_eq!(players.len(), 1);
        let audio = once(&players, radio);
        boxless(audio, paused);
        assert_eq!(audio.props["src"], "assets/radio.mp3");
        assert!(p.tap(close).is_err(), "the dialog's controls are hidden");
    }
}

#[test]
fn boxless_audio_survives_a_composite_canvas() {
    let mut frames = MediaFrames::default();
    let p = boot(
        r#"component App
  view
    column
      canvas testId="outer" width=160 height=160
        canvas testId="inner" width=100 height=100
          audio "assets/radio.mp3" paused=false testId="radio"
          test-map width=10 height=10 testId="map"
      canvas testId="empty" width=160 height=0
        audio "assets/empty.mp3" paused=false testId="empty-audio"
"#,
        PainterChoice::Cpu,
    );
    let mut painter = Painter::new(p.text().clone(), 1., Box::new(Recorder::new()));
    painter
        .composites
        .canvases
        .extend(["outer", "inner", "empty"].map(|name| id(&p, name)));
    paint(&p, &mut painter, &|_| false);
    let records = frames.read();
    assert_eq!(records.len(), 3);
    for (name, src) in [
        ("radio", "assets/radio.mp3"),
        ("empty-audio", "assets/empty.mp3"),
    ] {
        let audio = once(&records, id(&p, name));
        boxless(audio, false);
        assert_eq!(audio.props["src"], src);
        assert_eq!(audio.props["session"], painter.native_session);
    }
    let module = once(&records, id(&p, "map"));
    assert_eq!(module.kind, NativeKind::Module as u32);
    assert!(module.held);
    assert_eq!(module.props["session"], painter.native_session);
}

#[test]
fn boxless_audio_plays_from_a_closed_popover_until_removed() {
    let mut frames = MediaFrames::default();
    let mut p = boot(
        r#"component App
  state paused = true
  state mounted = true
  action play
    paused = false
  action remove
    mounted = false
  view
    column
      button "Play" press=play testId="play"
      button "Remove" press=remove testId="remove"
      if mounted
        column popover="auto" id="station"
          audio "assets/radio.mp3" paused=paused testId="radio"
"#,
        PainterChoice::Canvas,
    );
    let radio = id(&p, "radio");
    boxless(once(&frames.frame(&mut p), radio), true);
    tap(&mut p, "play");
    boxless(once(&frames.frame(&mut p), radio), false);
    tap(&mut p, "remove");
    assert!(
        frames.frame(&mut p).is_empty(),
        "removing the subtree releases its player"
    );
}

/// Each control lies below its `overflow="hidden"` box's clip: one box is collapsed, the other 10 px tall.
#[test]
fn a_culled_audio_control_plays_boxless() {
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
      column height=(open ? 100 : 0) overflow="hidden"
        box height=20 flex-shrink=0
        audio "assets/collapsed.mp3" controls=true width=60 height=40 flex-shrink=0 paused=paused testId="collapsed"
        video "assets/collapsed.mp4" width=60 height=40 flex-shrink=0
      column height=(open ? 100 : 10) overflow="hidden"
        box height=20 flex-shrink=0
        audio "assets/below.mp3" controls=true width=60 height=40 flex-shrink=0 paused=paused testId="below"
        video "assets/below.mp4" width=60 height=40 flex-shrink=0
"#,
        PainterChoice::Canvas,
    );
    let audios = [id(&p, "collapsed"), id(&p, "below")];
    let culled = |records: &[NativeRecord], paused| {
        assert_eq!(records.len(), 2, "a culled video is released: {records:?}");
        for audio in audios {
            boxless(once(records, audio), paused);
        }
    };
    culled(&frames.frame(&mut p), true);
    tap(&mut p, "play");
    culled(&frames.frame(&mut p), false);
    tap(&mut p, "toggle");
    let shown = frames.frame(&mut p);
    assert_eq!(shown.len(), 4, "{shown:?}");
    assert!(shown.iter().all(|r| r.size == (60., 40.)), "{shown:?}");
    for audio in audios {
        assert_eq!(once(&shown, audio).props["paused"], false);
    }
    tap(&mut p, "toggle");
    culled(&frames.frame(&mut p), false);
}

#[test]
fn boxless_audio_plays_from_hidden_and_sizeless_each_placements() {
    let mut frames = MediaFrames::default();
    let mut p = boot(
        r#"component App
  state paused = true
  action play
    paused = false
  view
    column
      button "Play" press=play testId="play"
      canvas testId="canvas" width=120 height=120
        audio "assets/sizeless.mp3" paused=paused testId="sizeless"
        column width=40 height=40 testId="hidden"
          audio "assets/hidden.mp3" paused=paused controls=true width=40 height=40 testId="radio"
          test-map width=30 height=30 testId="map"
"#,
        PainterChoice::Canvas,
    );
    let canvas = id(&p, "canvas");
    let probe = crate::surfaces::placement_fixture(&mut p, canvas, 1);
    let sizeless = id(&p, "sizeless");
    let radio = id(&p, "radio");
    let records = frames.frame(&mut p);
    let node = p.host().kernel().node(sizeless).unwrap();
    assert!(
        node.frame.width <= 0. || node.frame.height <= 0.,
        "the Each child has no area"
    );
    assert!(matches!(
        p.brush.placements.get(&sizeless),
        Some(crate::placement::Placement::Visible { .. })
    ));
    assert!(matches!(
        p.brush.placements.get(&id(&p, "hidden")),
        Some(crate::placement::Placement::Hidden)
    ));
    for player in [sizeless, radio] {
        boxless(once(&records, player), true);
    }
    tap(&mut p, "play");
    let records = frames.frame(&mut p);
    for player in [sizeless, radio] {
        boxless(once(&records, player), false);
    }
    let hidden = id(&p, "hidden");
    let map = id(&p, "map");
    assert!(once(&records, map).held);
    crate::surfaces::hide_placement_child(&p, 2);
    let records = frames.frame(&mut p);
    assert!(matches!(
        p.brush.placements.get(&hidden),
        Some(crate::placement::Placement::Visible { .. })
    ));
    boxless(once(&records, radio), false);
    assert!(once(&records, map).held);
    drop(p);
    drop(probe);
}

#[test]
fn boxless_audio_survives_a_singular_or_orphaned_placement() {
    let mut frames = MediaFrames::default();
    let p = boot(
        r#"component App
  view
    canvas width=120 height=120 testId="canvas"
      audio "assets/singular.mp3" controls=true width=40 height=40 paused=false testId="singular"
      audio "assets/orphaned.mp3" controls=true width=40 height=40 paused=false testId="orphaned"
"#,
        PainterChoice::Cpu,
    );
    let mut painter = Painter::new(p.text().clone(), 1., Box::new(Recorder::new()));
    let singular = id(&p, "singular");
    let orphaned = id(&p, "orphaned");
    for (child, h, canvas) in [
        (singular, [0.; 9], id(&p, "canvas")),
        (orphaned, [1., 0., 0., 0., 1., 0., 0., 0., 1.], u32::MAX),
    ] {
        painter.placements.insert(
            child,
            crate::placement::Placement::Visible {
                h,
                canvas,
                depth: 0.,
                opacity: 1.,
                clip_depth: [[0., 0., 1.]; 2],
            },
        );
    }
    paint(&p, &mut painter, &|_| false);
    let records = frames.read();
    boxless(once(&records, singular), false);
    boxless(once(&records, orphaned), false);
}

struct Surface;
impl SurfacePainter for Surface {
    fn record(
        &mut self,
        size: (f32, f32),
        scale: f32,
        paint: &mut dyn FnMut(&mut dyn crate::paint::Backend),
    ) -> Vec<u32> {
        let mut raster = crate::raster::Raster::transparent();
        crate::paint::Backend::begin(&mut raster, size.0, size.1, scale);
        paint(&mut raster);
        Vec::new()
    }
}

fn phone(source: &str) -> Presenter<()> {
    let mut p = boot(source, PainterChoice::Canvas);
    p.serve_windows(Box::new(Surface));
    assert_eq!(
        p.set_window(Window {
            size: VIEWPORT,
            bars: [24., 0., 16., 0.],
            ..Window::default()
        }),
        None
    );
    assert_eq!(p.serve_bars(Box::new(Surface)), None);
    p
}

#[test]
fn covered_route_keeps_boxless_audio_and_a_module_through_push_and_back() {
    let mut frames = MediaFrames::default();
    let mut p = phone(
        r#"routes nav
  home "/"
    detail "/detail"
component App
  action push
    nav = push(nav, "/detail")
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` testId="home" position="absolute" inset=0
            button "Open" press=push testId="push"
            audio "assets/radio.mp3" paused=false testId="radio"
            test-map width=30 height=30 testId="map"
        if e.name == "detail"
          column navigationKey=`${e.id}` position="absolute" inset=0
            text "Detail"
            audio "assets/detail.mp3" paused=false testId="detail-audio"
"#,
    );
    let route = id(&p, "home");
    let radio = id(&p, "radio");
    let map = id(&p, "map");
    let check = |records: &[NativeRecord]| {
        boxless(once(records, radio), false);
        let module = once(records, map);
        assert_eq!(module.kind, NativeKind::Module as u32);
        (module.held, module.size)
    };
    assert_eq!(check(&frames.frame(&mut p)), (false, (30., 30.)));
    tap(&mut p, "push");
    assert!(p.stage_moving(), "push starts a crossing");
    assert!(
        p.host().route_visibility(route).0,
        "navigation covers the route"
    );
    let step = |frames: &mut MediaFrames, p: &mut Presenter<()>, detail| {
        let end = p.stage_settles_at().expect("transition end");
        loop {
            let records = frames.frame(p);
            check(&records);
            if let Some(detail) = detail {
                assert!(
                    records.iter().all(|r| r.id != detail),
                    "removed detail has no player"
                );
            }
            if p.host().now() == end {
                return records;
            }
            p.tick((p.host().now() + 16.).min(end));
        }
    };
    let covered = step(&mut frames, &mut p, None);
    assert!(!p.stage_moving(), "push settled");
    assert_eq!(check(&covered), (true, (0., 0.)));
    let detail = id(&p, "detail-audio");
    boxless(once(&covered, detail), false);
    assert_eq!(check(&frames.frame(&mut p)), (true, (0., 0.)));
    assert!(p.system_back(p.host().now()));
    p.run_commands(|| ());
    assert!(p.stage_moving(), "Back starts a crossing");
    assert!(p.host().kernel().node(detail).is_none());
    let back = step(&mut frames, &mut p, Some(detail));
    assert!(!p.stage_moving(), "Back settled");
    assert_eq!(check(&back), (false, (30., 30.)));
}

#[test]
fn boxless_audio_has_one_owner_in_a_staged_sheet_under_a_hidden_branch() {
    let mut frames = MediaFrames::default();
    use crate::paint::stage::{Item, Place};
    let p = boot(
        r#"component App
  view
    column role="tabpanel" testId="panel"
      column testId="sheet" width=120 height=120
        audio "assets/radio.mp3" paused=false testId="radio"
        test-map width=30 height=30 testId="map"
"#,
        PainterChoice::Cpu,
    );
    let mut painter = Painter::new(p.text().clone(), 1., Box::new(Recorder::new()));
    let sheet = id(&p, "sheet");
    painter.stage.skip.push(sheet);
    painter.stage.sheets.push(Item::Route {
        id: sheet,
        place: Place::Border(Transform::identity()),
        tape: false,
    });
    let panel = id(&p, "panel");
    for sheet_hidden in [false, true] {
        paint(&p, &mut painter, &|id| {
            id == panel || (sheet_hidden && id == sheet)
        });
        let records = frames.read();
        boxless(once(&records, id(&p, "radio")), false);
        let module = once(&records, id(&p, "map"));
        assert_eq!(module.held, sheet_hidden);
    }
}

#[test]
fn boxless_records_are_named_once_when_a_warped_route_is_kept() {
    let mut frames = MediaFrames::default();
    let p = boot(
        r#"component App
  view
    column rotate="y 30deg" width=120 height=120
      column testId="route" width=100 height=100
        column display="none"
          audio "assets/radio.mp3" paused=false testId="radio"
          test-map width=10 height=10 testId="map"
"#,
        PainterChoice::Cpu,
    );
    let mut painter = Painter::new(p.text().clone(), 1., Box::new(Recorder::new()));
    painter.stage.tape.push(id(&p, "route"));
    paint(&p, &mut painter, &|_| false);
    assert_eq!(painter.kept_recorded(), 1);
    let records = frames.read();
    boxless(once(&records, id(&p, "radio")), false);
    assert!(once(&records, id(&p, "map")).held);
}

#[test]
fn boxless_audio_is_named_once_when_top_layer_contents_are_covered() {
    for (open, surface) in [
        (
            r#"popovertarget="station""#,
            r#"column popover="manual" role="dialog""#,
        ),
        (r#"commandfor="station" command="show-modal""#, "dialog"),
    ] {
        let source = format!(
            r##"component App
  state selected = "home"
  action push
    selected = "detail"
  view
    main navigationKey=selected navigationBack="back"
      column navigationKey="home" testId="home"
        button "Open" testId="open" {open}
        {surface} id="station" background-color="#ffffff" width=120 height=120
          button "Push" testId="push" press=push
          column position="fixed" top=70 left=10 width=80 height=40
            audio "assets/radio.mp3" paused=false testId="radio"
      column navigationKey="detail"
        text "Detail"
"##
        );
        let mut p = boot(&source, PainterChoice::Canvas);
        let mut frames = MediaFrames::default();
        p.serve_overlays();
        let radio = id(&p, "radio");
        boxless(once(&frames.frame(&mut p), radio), false);
        tap(&mut p, "open");
        assert!(p.top_open(), "{surface} opened");
        boxless(once(&frames.frame(&mut p), radio), false);
        tap(&mut p, "push");
        assert!(p.host().route_visibility(id(&p, "home")).0);
        assert!(!p.top_open(), "covering the route closes {surface}");
        boxless(once(&frames.frame(&mut p), radio), false);
    }
}

#[test]
fn boxless_audio_survives_a_mounted_sheets_closing_tape() {
    mounted_sheet_closing_tape(1);
}

#[test]
fn boxless_audio_leaves_players_to_the_closing_tape_under_a_transparent_parent() {
    mounted_sheet_closing_tape(0);
}

fn mounted_sheet_closing_tape(closing_opacity: u8) {
    let mut frames = MediaFrames::default();
    use crate::paint::stage::Item;
    let mut p = phone(&format!(
        r#"component App
  state selected = "home"
  state parentOpacity = 1
  action open
    selected = "sheet"
  action back
    selected = "home"
    parentOpacity = {closing_opacity}
  view
    main navigationKey=selected navigationBack="back" width="100%" height="100%" opacity=parentOpacity testId="parent"
      column navigationKey="home" position="absolute" inset=0
        button "Open" press=open testId="open"
      column navigationKey="sheet" navigationPresentation="modal" position="absolute" inset=0 testId="sheet"
        button "Close" press=back testId="close"
        audio "assets/sheet.mp3" paused=false testId="radio"
        list height=140
          column height=80 testId="row"
            audio "assets/row.mp3" controls=true width=40 height=40 paused=false testId="row-radio"
            test-map width=30 height=30 testId="map"
          text "Another row" height=40
"#
    ));
    let sheet = id(&p, "sheet");
    let key = p.host().kernel().node(sheet).unwrap().key;
    let radio = id(&p, "radio");
    let (row_radio, map) = (id(&p, "row-radio"), id(&p, "map"));
    let row = p.host().kernel().node(id(&p, "row")).unwrap().key;
    let check = |records: &[NativeRecord], shown| {
        boxless(once(records, radio), false);
        let audio = once(records, row_radio);
        let module = once(records, map);
        if shown {
            assert_eq!(audio.size, (40., 40.));
            assert_eq!(module.size, (30., 30.));
            assert!(!module.held);
        } else {
            boxless(audio, false);
            assert!(module.held);
        }
    };
    check(&frames.frame(&mut p), false);
    tap(&mut p, "open");
    let opened = p.stage_settles_at().unwrap();
    p.tick(opened);
    check(&frames.frame(&mut p), true);
    let row = p
        .brush
        .retained_row_id(row)
        .expect("the open sheet keeps its row");
    assert!(p
        .brush
        .stage
        .sheets
        .iter()
        .any(|item| matches!(item, Item::Route { id, .. } if *id == sheet)));
    tap(&mut p, "close");
    let parent = id(&p, "parent");
    let start = p.host().now();
    let settled = p.stage_settles_at().unwrap();
    let mut at = start;
    while at < settled {
        p.tick(at);
        let closing = frames.frame(&mut p);
        assert_eq!(
            p.host().presented(parent).opacity,
            f32::from(closing_opacity)
        );
        assert!(p
            .brush
            .stage
            .sheets
            .iter()
            .any(|item| matches!(item, Item::Taped(taped, _) if *taped == key)));
        assert!(p.host().route_visibility(sheet).0);
        assert!(frames.drawn.contains(&row));
        check(&closing, true);
        at += 16.;
    }
    p.tick(settled);
    check(&frames.frame(&mut p), false);
    assert!(frames.freeing_rows.contains(&row));
    check(&frames.frame(&mut p), false);
    assert!(!frames.rows.contains_key(&row));
}

#[test]
fn a_removed_routes_player_in_a_retained_row_frees_immediately_on_back() {
    let mut frames = MediaFrames::default();
    let mut p = phone(
        r#"routes nav
  home "/"
    detail "/detail"
component App
  action open
    nav = push(nav, "/detail")
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            button "Open" press=open testId="open"
        if e.name == "detail"
          column navigationKey=`${e.id}` position="absolute" inset=0 testId="detail"
            button "Back" press=back testId="back"
            list height=140
              column height=80 testId="row"
                audio "assets/row.mp3" controls=true width=40 height=40 paused=false testId="row-radio"
                test-map width=30 height=30 testId="map"
              text "Another row" height=40
"#,
    );
    frames.frame(&mut p);
    tap(&mut p, "open");
    let opened = p.stage_settles_at().unwrap();
    p.tick(opened);
    let (row_radio, map) = (id(&p, "row-radio"), id(&p, "map"));
    let row_key = p.host().kernel().node(id(&p, "row")).unwrap().key;
    let shown = frames.frame(&mut p);
    assert_eq!(once(&shown, row_radio).size, (40., 40.));
    assert_eq!(once(&shown, map).size, (30., 30.));
    let row = p
        .brush
        .retained_row_id(row_key)
        .expect("detail keeps its list row");

    // Back removes `detail` from the tree while its outgoing tape crosses out.
    tap(&mut p, "back");
    assert!(p.host().kernel().node(row_radio).is_none());
    let settled = p.stage_settles_at().expect("back crossing in flight");
    let now = p.host().now();
    assert!(now < settled);

    // First crossing frame immediately emits ROW_FREE and stops drawing the kept row.
    let first = frames.frame(&mut p);
    assert!(
        !frames.drawn.contains(&row),
        "removed row must not ROW_DRAW"
    );
    assert!(
        frames.freeing_rows.contains(&row),
        "ROW_FREE must not wait for the crossing tape to settle"
    );
    assert!(first.iter().all(|r| r.id != row_radio && r.id != map));

    // Next frame during the same crossing drops the freed row and its players.
    p.tick(now + 16.);
    assert!(p.host().now() < settled);
    let mid = frames.frame(&mut p);
    assert!(mid.iter().all(|r| r.id != row_radio && r.id != map));
    assert!(!frames.holds(row_radio));
    assert!(!frames.holds(map));
}

#[test]
fn a_lifted_navigation_source_keeps_its_audio_and_module_through_push_and_back() {
    let mut frames = MediaFrames::default();
    let mut p = phone(
        r#"routes nav
  home "/"
    detail "/detail"
component App
  action push
    nav = push(nav, "/detail")
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            button "Open" press=push testId="push"
            column id="card" width=160 height=90
              audio "assets/lifted.mp3" controls=true width=40 height=40 paused=false testId="radio"
              test-map width=30 height=30 testId="map"
        if e.name == "detail"
          column navigationKey=`${e.id}` navigationSource="card" position="absolute" inset=0
            text "Detail"
"#,
    );
    let (radio, map) = (id(&p, "radio"), id(&p, "map"));
    let initial = frames.frame(&mut p);
    assert_eq!(once(&initial, radio).size, (40., 40.));
    assert_eq!(once(&initial, map).size, (30., 30.));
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
                boxless(audio, false);
                assert!(module.held);
            }
            if p.host().now() == end {
                assert_eq!(module.held, pushing);
                assert_eq!(audio.size, if pushing { (0., 0.) } else { (40., 40.) });
                break;
            }
            p.tick((p.host().now() + 16.).min(end));
        }
        assert!(lifted, "a navigation source was lifted");
    }
}

#[test]
fn sized_audio_and_modules_survive_transparent_and_software_picture_painters() {
    for effect in [
        "opacity=0",
        r#"rotate="y 30deg""#,
        // Too faint a blur for HWUI: the CPU chain's picture.
        r#"filter="blur(0.25px)" rotate="5deg""#,
    ] {
        let mut frames = MediaFrames::default();
        let mut p = boot(
            &format!(
                r#"component App
  view
    column width=100 height=100 {effect}
      audio "assets/radio.mp3" controls=true width=40 height=40 paused=false testId="radio"
      test-map width=30 height=30 testId="map"
"#
            ),
            PainterChoice::Canvas,
        );
        let records = frames.frame(&mut p);
        boxless(once(&records, id(&p, "radio")), false);
        assert!(once(&records, id(&p, "map")).held, "{effect}");
    }
}

#[test]
fn a_grouped_reorder_ghost_alone_names_its_sized_audio() {
    let mut frames = MediaFrames::default();
    let p = boot(
        r#"component App
  view
    list height=180
      column visibility="hidden" height=80 testId="row"
        audio "assets/dragged.mp3" controls=true width=40 height=40 paused=false testId="radio"
      text "Another row" height=40
"#,
        PainterChoice::Cpu,
    );
    let mut painter = Painter::new(p.text().clone(), 1., Box::new(Recorder::new()));
    let row = p.host().kernel().node(id(&p, "row")).unwrap().key;
    painter.lift.ghost = Some(crate::paint::Ghost {
        wrapper: row,
        at: (20., 20.),
        scale: 1.,
        opacity: 1.,
        shadow: 0.,
    });
    paint(&p, &mut painter, &|_| false);
    let records = frames.read();
    assert_eq!(once(&records, id(&p, "radio")).size, (40., 40.));
}

#[test]
fn split_placeholder_has_one_owner_when_shown_or_covered() {
    let mut frames = MediaFrames::default();
    let mut p = boot(
        r#"routes nav
  home "/"
    detail "/detail"
component App
  action open
    nav = push(nav, "/detail")
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` navigationSplit="split" position="absolute" inset=0 clip-path=(top(nav).name == "home" ? "path('M 0 0')" : "none")
            list
              link href="/detail" height=48
                text "Detail"
            box navigationSplit="placeholder" testId="placeholder"
              audio "assets/placeholder.mp3" controls=true width=40 height=40 paused=false testId="radio"
        if e.name == "detail"
          column navigationKey=`${e.id}` position="absolute" inset=0
            text "Detail"
      button "Open" press=open testId="open"
"#,
        PainterChoice::Canvas,
    );
    assert_eq!(p.resize(1100., 700.), None);
    let (placeholder, radio) = (id(&p, "placeholder"), id(&p, "radio"));
    let records = frames.frame(&mut p);
    assert_eq!(
        p.brush.split.as_ref().unwrap().placeholder,
        Some(placeholder)
    );
    assert_eq!(once(&records, radio).size, (40., 40.));
    tap(&mut p, "open");
    let records = frames.frame(&mut p);
    let split = p.brush.split.as_ref().unwrap();
    assert!(split.detail.is_some());
    assert_eq!(split.placeholder, None);
    boxless(once(&records, radio), false);
}

#[test]
fn locally_staged_routes_under_an_unpainted_branch_keep_their_records() {
    use crate::paint::stage::{Item, Place};
    let p = boot(
        r#"component App
  view
    column
      column testId="branch"
        column testId="route" width=120 height=120
          audio "assets/radio.mp3" controls=true width=40 height=40 paused=false testId="radio"
          test-map width=30 height=30 testId="map"
        column testId="inside-anchor"
      column testId="outside-anchor"
"#,
        PainterChoice::Cpu,
    );
    let (branch, route) = (id(&p, "branch"), id(&p, "route"));
    let (radio, map) = (id(&p, "radio"), id(&p, "map"));
    for (beneath, anchor_inside) in [(false, true), (true, true), (false, false), (true, false)] {
        let anchor = id(
            &p,
            if anchor_inside {
                "inside-anchor"
            } else {
                "outside-anchor"
            },
        );
        let mut frames = MediaFrames::default();
        let mut painter = Painter::new(p.text().clone(), 1., Box::new(Recorder::new()));
        let action = Item::Route {
            id: route,
            place: Place::Border(Transform::identity()),
            tape: false,
        };
        painter.stage.skip.push(route);
        if beneath {
            painter.stage.beneath.push((anchor, vec![action]));
        } else {
            painter.stage.after.push(anchor);
            painter.stage.items.push(action);
        }
        paint(&p, &mut painter, &|_| false);
        let records = frames.read();
        assert_eq!(once(&records, radio).size, (40., 40.));
        assert_eq!(once(&records, map).size, (30., 30.));
        paint(&p, &mut painter, &|id| id == branch);
        let records = frames.read();
        let audio = once(&records, radio);
        let module = once(&records, map);
        if anchor_inside {
            boxless(audio, false);
            assert!(module.held);
        } else {
            assert_eq!(audio.size, (40., 40.));
            assert_eq!(module.size, (30., 30.));
            assert!(!module.held);
        }
    }
}

#[test]
fn a_retained_row_leaves_staged_routes_to_their_pass_every_frame() {
    use crate::paint::stage::{Item, Place};
    let p = boot(
        r#"component App
  view
    list height=180
      column height=80 testId="row"
        text "Station"
        column testId="branch"
          column testId="route" width=120 height=120
            audio "assets/radio.mp3" controls=true width=40 height=40 paused=false testId="radio"
            test-map width=30 height=30 testId="map"
          column testId="anchor-branch"
            column testId="anchor"
      text "Another row" height=40
"#,
        PainterChoice::Cpu,
    );
    let (branch, route, anchor) = (id(&p, "branch"), id(&p, "route"), id(&p, "anchor"));
    let anchor_branch = id(&p, "anchor-branch");
    let (radio, map) = (id(&p, "radio"), id(&p, "map"));
    for hidden in [true, false] {
        let mut frames = MediaFrames::default();
        let mut painter = Painter::new(p.text().clone(), 1., Box::new(Recorder::new()));
        painter.stage.skip.push(route);
        painter.stage.after.push(anchor);
        painter.stage.items.push(Item::Route {
            id: route,
            place: Place::Border(Transform::identity()),
            tape: false,
        });
        for _ in 0..2 {
            paint(&p, &mut painter, &|id| {
                id == if hidden { branch } else { anchor_branch }
            });
            let records = frames.read();
            assert!(!frames.drawn.is_empty());
            boxless(once(&records, radio), false);
            assert!(once(&records, map).held);
        }
    }
}

fn check_top_layer_row(open: &str, close: Option<&str>, surface: &str) {
    let close_button = close.map_or_else(String::new, |props| {
        format!(r#"button "Close" testId="close" {props}"#)
    });
    let mut frames = MediaFrames::default();
    let mut p = boot(
        &format!(
            r##"component App
  view
    column
      button "Open" testId="open" {open}
      list height=180
        column height=48 testId="row"
          text "Station"
          {surface} id="station" background-color="#ffffff" width=160 height=160
            audio "assets/station.mp3" controls=true width=40 height=40 paused=false testId="radio"
            test-map width=30 height=30 testId="map"
            {close_button}
        text "Another row" height=48
"##
        ),
        PainterChoice::Canvas,
    );
    p.serve_overlays();
    let row_id = id(&p, "row");
    let row_key = p.host().kernel().node(row_id).unwrap().key;
    let (radio, map) = (id(&p, "radio"), id(&p, "map"));
    let check = |records: &[NativeRecord], open| {
        let audio = once(records, radio);
        let module = once(records, map);
        if open {
            assert_eq!(audio.size, (40., 40.));
            assert_eq!(module.size, (30., 30.));
            assert!(!module.held);
        } else {
            boxless(audio, false);
            assert!(module.held);
        }
    };
    for (step, open) in [false, true, false].into_iter().enumerate() {
        match step {
            1 => tap(&mut p, "open"),
            2 if close.is_some() => tap(&mut p, "close"),
            2 => {
                assert!(p.system_back(p.host().now()));
                p.run_commands(|| ());
            }
            _ => {}
        }
        assert_eq!(p.top_open(), open);
        check(&frames.frame(&mut p), open);
        let row = p
            .brush
            .retained_row_id(row_key)
            .expect("row remains retained");
        assert!(frames.drawn.contains(&row), "the frame draws the row");
        assert_eq!(
            frames.rows[&row].records.iter().any(|r| r.id == radio),
            !open
        );
        check(&frames.frame(&mut p), open);
        assert_eq!(p.brush.retained_row_id(row_key), Some(row));
        assert!(
            frames.drawn.contains(&row),
            "the next frame replays the row"
        );
    }
}

#[test]
fn a_retained_row_updates_when_its_popover_opens_and_closes() {
    check_top_layer_row(
        r#"popovertarget="station""#,
        Some(r#"popovertarget="station" popovertargetaction="hide""#),
        r#"column popover="manual" role="dialog""#,
    );
}

#[test]
fn a_retained_row_updates_when_its_dialog_opens_and_closes() {
    check_top_layer_row(
        r#"commandfor="station" command="show-modal""#,
        None,
        "dialog",
    );
}
