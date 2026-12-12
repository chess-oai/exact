//! Painted-host `scrollMetrics(id)` tests (@ref LLP 1051.000 D1, #2785 item 4).
use super::range_frame_tests::{boot, slot, tap, view};
use super::*;
use crate::safe_area::ScrollClaim;

fn nums(p: &Presenter<()>, name: &str) -> Vec<f64> {
    slot(p, name)
        .as_array()
        .expect("expected numeric array")
        .iter()
        .map(|v| v.as_f64().expect("expected number"))
        .collect()
}

fn bools(p: &Presenter<()>, name: &str) -> Vec<bool> {
    slot(p, name)
        .as_array()
        .expect("expected bool array")
        .iter()
        .map(|v| v.as_bool().expect("expected bool"))
        .collect()
}

fn by_id(p: &Presenter<()>, id: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_id(id)[0]).unwrap().id
}

fn mounted_rows(p: &Presenter<()>, id: &str) -> usize {
    let v = by_id(p, id);
    p.host.collection(v).map_or(0, |s| s.rows.len())
}

#[test]
fn scroll_metrics_answers_for_all_scrollports_and_rejects_non_scrollports() {
    let long_line = "M".repeat(83);
    let md_lines = "line\\n".repeat(12);
    let source = format!(
        r##"component App
  state hiddenTop = 0
  state feed: number[] = []
  state resizedFeed: number[] = []
  state list: number[] = []
  state fit: number[] = []
  state autoBox: number[] = []
  state hiddenOverflow: number[] = []
  state blockRow: number[] = []
  state blockTable: number[] = []
  state flexRow: number[] = []
  state captionBox: number[] = []
  state vlist: number[] = []
  state field: number[] = []
  state mdField: number[] = []
  state inputField: number[] = []
  state numberField: number[] = []
  state passwordField: number[] = []
  state visNested: number[] = []
  state feedEvent: number[] = []
  state feedInside: number[] = []
  state vlistEvent: number[] = []
  state vlistInside: number[] = []
  state inputEvent: number[] = []
  state dialogFeed: number[] = []
  state popFeed: number[] = []
  state nones: bool[] = []
  action onFeedResize(w: number, h: number)
    resizedFeed = match scrollMetrics("feed") {{ case some(m) => [m.scrollTop, m.scrollHeight, m.clientHeight], case none => [] }}
  action openDialog
    showModal("dlg")
  action closeDialog
    close("dlg")
  action openPop
    showPopover("pop")
  action closePop
    hidePopover("pop")
  action moveHidden
    hiddenTop = 50
  action read
    feed = match scrollMetrics("feed") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    list = match scrollMetrics("plain-list") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    fit = match scrollMetrics("fit") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    autoBox = match scrollMetrics("auto-box") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    hiddenOverflow = match scrollMetrics("hidden-overflow") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    blockRow = match scrollMetrics("block-tr") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    blockTable = match scrollMetrics("block-table") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    flexRow = match scrollMetrics("flex-tr") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    captionBox = match scrollMetrics("table-caption") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    vlist = match scrollMetrics("vlist") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    field = match scrollMetrics("editor") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    mdField = match scrollMetrics("md-editor") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    inputField = match scrollMetrics("single-input") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    numberField = match scrollMetrics("num-input") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    passwordField = match scrollMetrics("pw-input") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    visNested = match scrollMetrics("vis-nested") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    dialogFeed = match scrollMetrics("dlg-feed") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    popFeed = match scrollMetrics("pop-feed") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    nones = [
      match scrollMetrics("missing") {{ case some(m) => false, case none => true }},
      match scrollMetrics("disp-none") {{ case some(m) => false, case none => true }},
      match scrollMetrics("vis-hidden") {{ case some(m) => false, case none => true }},
      match scrollMetrics("pop-feed") {{ case some(m) => false, case none => true }},
      match scrollMetrics("plain-col") {{ case some(m) => false, case none => true }},
      match scrollMetrics("clipped") {{ case some(m) => false, case none => true }},
      match scrollMetrics("checkbox") {{ case some(m) => false, case none => true }},
      match scrollMetrics("date-input") {{ case some(m) => false, case none => true }},
      match scrollMetrics("label") {{ case some(m) => false, case none => true }},
      match scrollMetrics("inline-span") {{ case some(m) => false, case none => true }},
      match scrollMetrics("icon") {{ case some(m) => false, case none => true }},
      match scrollMetrics("tile") {{ case some(m) => false, case none => true }},
      match scrollMetrics("rule") {{ case some(m) => false, case none => true }},
      match scrollMetrics("picture-auto") {{ case some(m) => false, case none => true }},
      match scrollMetrics("picture-hidden") {{ case some(m) => false, case none => true }},
      match scrollMetrics("video-auto") {{ case some(m) => false, case none => true }},
      match scrollMetrics("audio-auto") {{ case some(m) => false, case none => true }},
      match scrollMetrics("frame-auto") {{ case some(m) => false, case none => true }},
      match scrollMetrics("progress-det") {{ case some(m) => false, case none => true }},
      match scrollMetrics("progress-indet") {{ case some(m) => false, case none => true }},
      match scrollMetrics("sel") {{ case some(m) => false, case none => true }},
      match scrollMetrics("multi-sel") {{ case some(m) => false, case none => true }},
      match scrollMetrics("multi-sel-clip") {{ case some(m) => false, case none => true }},
      match scrollMetrics("opt") {{ case some(m) => false, case none => true }},
      match scrollMetrics("canvas-auto") {{ case some(m) => false, case none => true }},
      match scrollMetrics("canvas-hud") {{ case some(m) => false, case none => true }},
      match scrollMetrics("native-btn") {{ case some(m) => false, case none => true }},
      match scrollMetrics("table-auto") {{ case some(m) => false, case none => true }},
      match scrollMetrics("hidden-table") {{ case some(m) => false, case none => true }},
      match scrollMetrics("mixed-table") {{ case some(m) => false, case none => true }},
      match scrollMetrics("table-head") {{ case some(m) => false, case none => true }},
      match scrollMetrics("table-body") {{ case some(m) => false, case none => true }},
      match scrollMetrics("table-foot") {{ case some(m) => false, case none => true }},
      match scrollMetrics("table-row") {{ case some(m) => false, case none => true }},
      match scrollMetrics("table-tr-in-table") {{ case some(m) => false, case none => true }},
      match scrollMetrics("table-cell-auto") {{ case some(m) => false, case none => true }},
      match scrollMetrics("table-cell-hidden") {{ case some(m) => false, case none => true }},
      match scrollMetrics("table-header-auto") {{ case some(m) => false, case none => true }}
    ]
  action onFeedScroll(x: number, y: number, e: ScrollEvent)
    feedEvent = [e.scrollLeft, e.scrollTop, e.scrollWidth, e.scrollHeight, e.clientWidth, e.clientHeight]
    feedInside = match scrollMetrics("feed") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
  action onVlistScroll(x: number, y: number, e: ScrollEvent)
    vlistEvent = [e.scrollLeft, e.scrollTop, e.scrollWidth, e.scrollHeight, e.clientWidth, e.clientHeight]
    vlistInside = match scrollMetrics("vlist") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
  action onInputScroll(x: number, y: number, e: ScrollEvent)
    inputEvent = [e.scrollLeft, e.scrollTop, e.scrollWidth, e.scrollHeight, e.clientWidth, e.clientHeight]
  view
    column
      button "Read" testId="read" press=read
      button "Open dialog" testId="open-dlg" press=openDialog
      button "Close dialog" testId="close-dlg" press=closeDialog
      button "Open pop" testId="open-pop" press=openPop
      button "Close pop" testId="close-pop" press=closePop
      button "Move hidden" testId="move-hidden" press=moveHidden
      scroll id="feed" testId="feed" width=200 height=100 scroll=onFeedScroll resize=onFeedResize
        box width=200 height=600
      list id="plain-list" testId="plain-list" width=200 height=80
        box width=200 height=300
      scroll id="fit" testId="fit" width=200 height=100
        box width=200 height=40
      column id="auto-box" width=200 height=60 overflow-y="auto"
        box width=200 height=200 flex-shrink=0
      list id="vlist" testId="vlist" virtualized=true width=200 height=120 estimated-item-height=40 scroll=onVlistScroll
        for n in range(4000) key=`r${{n}}`
          box height=40
            text `Row ${{n}}`
      textarea id="editor" value="{long_line}" white-space="pre" width=200 height=60 appearance="none" font-size=14 font-family="monospace"
      textarea id="md-editor" markup="markdown" value="{md_lines}" width=200 height=60
      scroll id="disp-none" display="none" width=200 height=100
        box height=300
      scroll id="vis-hidden" visibility="hidden" width=200 height=100
        scroll id="vis-nested" visibility="visible" width=100 height=50
          box width=100 height=150
      column id="pop" popover="auto" role="dialog" width=220
        button "Read pop" testId="read-pop" press=read
        scroll id="pop-feed" width=200 height=100
          box width=200 height=260
      dialog id="dlg" role="dialog" width=240
        column
          button "Read modal" testId="read-dlg" press=read
          button "Close modal" testId="close-in-dlg" press=closeDialog
          scroll id="dlg-feed" width=200 height=100
            box width=200 height=300
      column id="plain-col" width=200 height=100
        box height=300 flex-shrink=0
      column id="hidden-overflow" width=200 height=80 overflow="hidden" scrollTop=hiddenTop
        box height=300 flex-shrink=0
      column id="clipped" width=200 height=100 overflow="clip"
        box height=300
      input id="single-input" testId="single-input" value="{long_line}" width=200 height=30 overflow-x="auto" scroll=onInputScroll
      input id="num-input" type="number" value="12345678901234567890" width=80 height=30
      input id="pw-input" type="password" value="{long_line}" width=120 height=30
      input id="checkbox" type="checkbox" overflow="auto"
      input id="date-input" type="date" overflow="auto"
      text "Label" id="label"
      text
        text "Inline" id="inline-span" overflow="auto"
      svg id="icon" width=24 height=24 overflow="auto"
        rect id="tile" x=0 y=0 width=24 height=24 fill="#336699"
      hr id="rule" overflow="auto"
      image id="picture-auto" width=100 height=100 overflow="auto"
      image id="picture-hidden" width=100 height=100 overflow="hidden"
      video id="video-auto" width=100 height=60 overflow="auto"
      audio id="audio-auto" "assets/ding.wav" controls=true width=120 height=40 overflow="auto"
      iframe id="frame-auto" src="https://example.com/" width=120 height=60 overflow="auto"
      progress id="progress-det" value=0.5 max=1 width=120 height=16 overflow="auto"
      progress id="progress-indet" aria-label="Loading" width=120 height=16 overflow="auto"
      select id="sel" value="a" width=120 height=36 overflow="auto"
        option "Alpha" id="opt" value="a" display="block" overflow="auto"
        option "Beta" value="b"
      select id="multi-sel" multiple=true width=120 height=60
        for n in range(10) key=`mo${{n}}`
          option `Option ${{n}}` value=`mo${{n}}`
      select id="multi-sel-clip" multiple=true width=120 height=60 overflow="clip"
        for n in range(10) key=`mc${{n}}`
          option `Option ${{n}}` value=`mc${{n}}`
      canvas id="canvas-auto" width=100 height=50 overflow="auto"
      canvas id="canvas-hud" width=100 height=50 overflow="auto"
        box height=200
      button "Save" id="native-btn" buttonStyle="bordered"
      table id="table-auto" overflow="auto"
        caption id="table-caption" width=100 height=40 overflow="auto"
          box width=100 height=120
        thead id="table-head" overflow="auto"
          tr
            th id="table-header-auto" max-width=60 overflow="auto"
              box width=200 height=20
        tbody id="table-body" overflow="auto"
          tr id="table-row" overflow="auto"
            td id="table-cell-auto" max-width=60 overflow="auto"
              box width=200 height=20
          tr id="table-tr-in-table" display="block" width=120 height=50 overflow="auto"
            td height=120 padding=0
              text "Still table track"
        tfoot id="table-foot" overflow="auto"
          tr
            td
              text "F"
      table id="block-table" display="block" width=120 height=50 overflow="auto" border-spacing=0
        tbody display="block"
          tr id="block-tr" display="block" width=120 height=50 overflow="auto"
            td height=120 padding=0
              text "Block row"
      table display="flex" border-spacing=0
        tbody display="flex"
          tr id="flex-tr" width=120 height=50 overflow="auto"
            td height=120 padding=0
              text "Flex row"
      table id="hidden-table" position="relative" width=60 height=40 overflow="hidden"
        tbody
          tr
            td id="table-cell-hidden" max-width=60 overflow="hidden"
              box width=200 height=200
      table id="mixed-table" position="relative" width=60 height=40 overflow-x="hidden" overflow-y="auto"
        tbody
          tr
            td
              box width=200 height=200
"##
    );
    let mut p = boot(&source);
    p.serve_overlays();
    p.frame();

    let before_rows = mounted_rows(&p, "vlist");
    assert!(
        before_rows > 0 && before_rows < 200,
        "mounted={before_rows}"
    );

    // Initial read before any scroll, with dialog and popover closed.
    tap(&mut p, "read");
    assert_eq!(mounted_rows(&p, "vlist"), before_rows);
    assert_eq!(nums(&p, "resizedFeed"), vec![0., 600., 100.]);
    assert_eq!(nums(&p, "feed"), vec![0., 0., 200., 600., 200., 100.]);
    assert_eq!(nums(&p, "list"), vec![0., 0., 200., 300., 200., 80.]);
    assert_eq!(nums(&p, "fit"), vec![0., 0., 200., 100., 200., 100.]);
    assert_eq!(nums(&p, "autoBox"), vec![0., 0., 200., 200., 200., 60.]);
    assert_eq!(
        nums(&p, "hiddenOverflow"),
        vec![0., 0., 200., 300., 200., 80.]
    );
    assert_eq!(nums(&p, "blockRow"), vec![0., 0., 120., 120., 120., 50.]);
    assert_eq!(nums(&p, "blockTable"), vec![0., 0., 120., 50., 120., 50.]);
    assert_eq!(nums(&p, "flexRow"), vec![0., 0., 120., 120., 120., 50.]);
    assert_eq!(nums(&p, "captionBox"), vec![0., 0., 100., 120., 100., 40.]);
    assert_eq!(nums(&p, "visNested"), vec![0., 0., 100., 150., 100., 50.]);
    assert_eq!(nums(&p, "dialogFeed"), Vec::<f64>::new());
    assert_eq!(nums(&p, "popFeed"), Vec::<f64>::new());

    let vlist = nums(&p, "vlist");
    assert_eq!((vlist[0], vlist[1], vlist[5]), (0., 0., 120.));
    assert!((vlist[3] - 4000. * 40.).abs() < 100., "{vlist:?}");

    let field = nums(&p, "field");
    assert_eq!(field[0], 0.);
    assert!(field[2] > field[4], "{field:?}");
    let md = nums(&p, "mdField");
    assert!(md[5] > 0. && md[3] > md[5], "{md:?}");
    let input = nums(&p, "inputField");
    assert_eq!(input[0], 0.);
    assert!(input[2] > input[4], "{input:?}");
    let num_in = nums(&p, "numberField");
    assert_eq!(num_in[0], 0.);
    assert!(num_in[2] > num_in[4], "{num_in:?}");
    let pw = nums(&p, "passwordField");
    assert_eq!(pw[0], 0.);
    assert!(pw[2] > pw[4], "{pw:?}");

    let nones = bools(&p, "nones");
    assert_eq!(nones.len(), 38);
    assert!(
        nones.iter().all(|&v| v),
        "non-scrollports answered some: {nones:?}"
    );

    // Scroll `feed`, `hidden-overflow`, `block-tr`, `single-input`, and `vlist`.
    assert_eq!(p.scroll_to(by_id(&p, "feed"), (0., 140.)), Some((0., 140.)));
    tap(&mut p, "move-hidden");
    assert!(p.pump(p.host.now()).is_none());
    assert_eq!(
        p.scroll_to(by_id(&p, "block-tr"), (0., 45.)),
        Some((0., 45.))
    );
    assert_eq!(
        p.scroll_to(by_id(&p, "single-input"), (50., 0.)),
        Some((50., 0.))
    );
    tap(&mut p, "read");
    assert_eq!(
        nums(&p, "feedEvent"),
        vec![0., 140., 200., 600., 200., 100.]
    );
    assert_eq!(nums(&p, "feedInside"), nums(&p, "feedEvent"));
    assert_eq!(nums(&p, "feed"), nums(&p, "feedEvent"));
    assert_eq!(
        nums(&p, "hiddenOverflow"),
        vec![0., 50., 200., 300., 200., 80.]
    );
    assert_eq!(nums(&p, "blockRow"), vec![0., 45., 120., 120., 120., 50.]);
    assert_eq!(nums(&p, "inputField"), nums(&p, "inputEvent"));
    assert_eq!(nums(&p, "inputField")[0], 50.);

    // Scrolling virtualized `vlist`: `scrollMetrics` matches `scroll=` and mounts no rows on read.
    assert_eq!(
        p.scroll_to(by_id(&p, "vlist"), (0., 500.)),
        Some((0., 500.))
    );
    let rows_before_read = mounted_rows(&p, "vlist");
    tap(&mut p, "read");
    assert_eq!(mounted_rows(&p, "vlist"), rows_before_read);
    assert_eq!(nums(&p, "vlistEvent")[1], 500.);
    assert_eq!(nums(&p, "vlistInside"), nums(&p, "vlistEvent"));
    assert_eq!(nums(&p, "vlist"), nums(&p, "vlistEvent"));

    // Open popover: `pop-feed` answers while open and returns `none` when closed.
    tap(&mut p, "open-pop");
    p.frame();
    tap(&mut p, "read-pop");
    assert_eq!(nums(&p, "popFeed"), vec![0., 0., 200., 260., 200., 100.]);
    tap(&mut p, "close-pop");
    p.frame();
    tap(&mut p, "read");
    assert_eq!(nums(&p, "popFeed"), Vec::<f64>::new());

    // Open modal dialog: `dlg-feed` answers AND background `feed` still answers; closing returns `none`.
    tap(&mut p, "open-dlg");
    p.frame();
    tap(&mut p, "read-dlg");
    assert_eq!(nums(&p, "dialogFeed"), vec![0., 0., 200., 300., 200., 100.]);
    assert_eq!(nums(&p, "feed"), vec![0., 140., 200., 600., 200., 100.]);
    tap(&mut p, "close-in-dlg");
    p.frame();
    tap(&mut p, "read");
    assert_eq!(nums(&p, "dialogFeed"), Vec::<f64>::new());
}

#[test]
fn scroll_metrics_tracks_document_scroller_and_zoom_parity() {
    let source = r#"component App
  state z = 1
  state got: number[] = []
  state fromEvent: number[] = []
  state insideEvent: number[] = []
  state zoomSeen = 0
  action read
    got = match scrollMetrics("doc") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  action zoomIn
    z = 2
  action onScroll(x: number, y: number, e: ScrollEvent)
    fromEvent = [e.scrollLeft, e.scrollTop, e.scrollWidth, e.scrollHeight, e.clientWidth, e.clientHeight]
    insideEvent = match scrollMetrics("doc") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    zoomSeen = e.scrollZoom
  view
    column width="100%" height="100%"
      button "Read" testId="read" press=read appearance="none" padding=0 border-width=0 height=30
      button "Zoom" testId="zoom" press=zoomIn appearance="none" padding=0 border-width=0 height=30
      scroll id="doc" testId="doc" document=true flex=1 min-height=0 -exact-max-zoom=3 scrollZoom=z scroll=onScroll
        box width=400 height=2000
"#;
    let mut p = boot(source);
    tap(&mut p, "read");
    let before = nums(&p, "got");
    assert_eq!(before, vec![0., 0., 400., 2000., 400., 540.]);

    assert_eq!(p.scroll_to(by_id(&p, "doc"), (0., 220.)), Some((0., 220.)));
    tap(&mut p, "read");
    assert_eq!(
        nums(&p, "fromEvent"),
        vec![0., 220., 400., 2000., 400., 540.]
    );
    assert_eq!(nums(&p, "insideEvent"), nums(&p, "fromEvent"));
    assert_eq!(nums(&p, "got"), nums(&p, "fromEvent"));

    tap(&mut p, "zoom");
    assert!(p.pump(p.host.now()).is_none());
    tap(&mut p, "read");
    assert_eq!(slot(&p, "zoomSeen").as_f64(), Some(2.));
    assert_eq!(nums(&p, "fromEvent")[3], 4000.);
    assert_eq!(nums(&p, "fromEvent")[5], 540.);
    assert_eq!(nums(&p, "insideEvent"), nums(&p, "fromEvent"));
    assert_eq!(nums(&p, "got"), nums(&p, "fromEvent"));
}

#[test]
fn scroll_metrics_hides_covered_routes_and_unselected_tabs() {
    let source = r#"routes nav
  home "/"
    detail "/detail"

component App
  state homeGot: number[] = []
  state detailGot: number[] = []
  state cellGot: number[] = []
  action follow(url: string)
    nav = go(nav, url)
  action openDetail
    nav = push(nav, path("detail"))
  action read
    homeGot = match scrollMetrics("home-feed") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    detailGot = match scrollMetrics("detail-feed") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    cellGot = match scrollMetrics("cell") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  view
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column"
          header
            button "Read" testId=`read-${e.name}` press=read
            if e.name == "home"
              button "Detail" testId="open-detail" press=openDetail
          if e.name == "home"
            scroll id="home-feed" width=200 height=100
              box width=200 height=400
            table width=200 height=80 border-spacing=0
              tbody
                tr
                  td id="cell" overflow="auto" padding=0
                    box height=200
          else
            scroll id="detail-feed" width=200 height=100
              box width=200 height=500
"#;
    let mut p = boot(source);
    tap(&mut p, "read-home");
    assert_eq!(nums(&p, "homeGot"), vec![0., 0., 200., 400., 200., 100.]);
    assert_eq!(nums(&p, "cellGot"), Vec::<f64>::new());

    tap(&mut p, "open-detail");
    p.frame();
    tap(&mut p, "read-detail");
    assert_eq!(
        nums(&p, "homeGot"),
        Vec::<f64>::new(),
        "covered route must return none"
    );
    assert_eq!(nums(&p, "detailGot"), vec![0., 0., 200., 500., 200., 100.]);
}

#[test]
fn scroll_metrics_keeps_negative_rtl_scroll_left_for_containers_and_single_line_inputs() {
    let rtl_text = "אבגדהוזחטי ".repeat(12);
    let source = format!(
        r#"component App
  state boxRead: number[] = []
  state boxEvent: number[] = []
  state boxInside: number[] = []
  state inRead: number[] = []
  state inEvent: number[] = []
  state inInside: number[] = []
  action read
    boxRead = match scrollMetrics("rtl-box") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    inRead = match scrollMetrics("rtl-in") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
  action onBox(x: number, y: number, e: ScrollEvent)
    boxEvent = [e.scrollLeft, e.scrollTop, e.scrollWidth, e.scrollHeight, e.clientWidth, e.clientHeight]
    boxInside = match scrollMetrics("rtl-box") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
  action onIn(x: number, y: number, e: ScrollEvent)
    inEvent = [e.scrollLeft, e.scrollTop, e.scrollWidth, e.scrollHeight, e.clientWidth, e.clientHeight]
    inInside = match scrollMetrics("rtl-in") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
  view
    column
      button "Read" testId="read" press=read
      scroll id="rtl-box" direction="rtl" width=200 height=80 overflow-x="auto" overflow-y="hidden" scroll=onBox
        box width=600 height=40
      input id="rtl-in" testId="rtl-in" direction="rtl" value="{rtl_text}" width=160 height=30 overflow-x="auto" appearance="none" padding=0 border-width=0 font-size=16 scroll=onIn
"#
    );
    let mut p = boot(&source);
    tap(&mut p, "read");
    assert_eq!(nums(&p, "boxRead"), vec![0., 0., 600., 80., 200., 80.]);
    let in_before = nums(&p, "inRead");
    assert_eq!(in_before[0], 0.);
    assert!(in_before[2] > in_before[4], "{in_before:?}");

    assert_eq!(
        p.scroll_to(by_id(&p, "rtl-box"), (-120., 0.)),
        Some((-120., 0.))
    );
    p.wheel(by_id(&p, "rtl-in"), -45., 0.).unwrap();
    tap(&mut p, "read");

    assert_eq!(nums(&p, "boxEvent"), vec![-120., 0., 600., 80., 200., 80.]);
    assert_eq!(nums(&p, "boxInside"), nums(&p, "boxEvent"));
    assert_eq!(nums(&p, "boxRead"), nums(&p, "boxEvent"));

    let in_event = nums(&p, "inEvent");
    assert_eq!(
        in_event[0], -45.,
        "RTL single-line input uses negative scrollLeft"
    );
    assert_eq!(nums(&p, "inInside"), in_event);
    assert_eq!(nums(&p, "inRead"), in_event);
}

#[test]
fn scroll_metrics_measures_uncontrolled_single_line_input_and_ime_across_resize() {
    let source = r#"component App
  state resized: number[] = []
  state current: number[] = []
  action onResize(w: number, h: number)
    resized = match scrollMetrics("draft") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  action read
    current = match scrollMetrics("draft") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  view
    column width="100%"
      button "Read" testId="read" press=read
      input id="draft" testId="draft" value="hi" width="100%" height=30 appearance="none" padding=0 border-width=0 font-size=16 resize=onResize
"#;
    let mut p = boot(source);
    let draft = view(&p, "draft");
    p.set_focus(Some(draft), 0.);
    // Uncontrolled edits update the active draft without changing the bound `value` prop.
    for i in 0..50 {
        p.field_key(draft, "W", f64::from(i + 1));
    }
    assert!(p.field_text(draft).len() >= 52);
    // Resize before repainting: `onResize` must measure the active draft, not `"hi"`.
    assert_eq!(p.resize(160., 600.), None);
    let resized = nums(&p, "resized");
    assert_eq!(resized[4], 160.);
    assert!(
        resized[2] > 400.,
        "expected active 52-char draft width > 400, got {resized:?}"
    );
    p.frame();

    // IME preedit before repainting must also update scrollMetrics immediately.
    let target = p.ime_target().expect("editable target");
    assert!(p.ime_begin(target));
    p.ime_preedit(&"M".repeat(40), None);
    tap(&mut p, "read");
    let composed = nums(&p, "current");
    assert!(
        composed[2] > resized[2] + 200.,
        "expected IME composition to grow scrollWidth: before={resized:?}, after={composed:?}"
    );
    p.ime_end();
}

#[test]
fn scroll_metrics_returns_none_for_hosted_single_line_input_while_hosted_textarea_answers() {
    struct MockMetrics;
    impl crate::fields::FieldMetrics for MockMetrics {
        fn measure(
            &self,
            _face: &crate::fields::FieldFace,
            text: &str,
            width: Option<f32>,
        ) -> [f32; 3] {
            let lines = text.lines().count().max(1) as f32;
            let w = width.unwrap_or(text.len() as f32 * 10.);
            [w.max(300.), lines * 24., 18.]
        }
    }
    static MOCK: MockMetrics = MockMetrics;

    let _guard = crate::fields::host_here(&MOCK, 1.);
    let source = format!(
        r#"component App
  state width = 160
  state single: number[] = []
  state multi: number[] = []
  state md: number[] = []
  action shrink
    width = 100
  action read
    single = match scrollMetrics("single") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    multi = match scrollMetrics("multi") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    md = match scrollMetrics("md") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
  view
    column
      button "Read" testId="read" press=read
      button "Shrink" testId="shrink" press=shrink
      input id="single" value="{}" width=width height=30
      textarea id="multi" value="{}" width=width height=60
      textarea id="md" markup="markdown" value="{}" width=160 height=60
"#,
        "M".repeat(60),
        "line\\n".repeat(10),
        "line\\n".repeat(10)
    );
    let mut p = boot(&source);
    tap(&mut p, "read");
    assert_eq!(
        nums(&p, "single"),
        Vec::<f64>::new(),
        "Android-hosted single-line input returns none"
    );
    let multi = nums(&p, "multi");
    assert_eq!(multi.len(), 6);
    assert!(
        multi[3] > multi[5],
        "hosted textarea still answers: {multi:?}"
    );
    let md = nums(&p, "md");
    assert_eq!(md.len(), 6);
    assert!(md[3] > md[5], "Markdown editor still answers: {md:?}");

    let first = p.display_frame().unwrap();
    assert!(p.display_complete(&first));
    tap(&mut p, "shrink");
    let next = p.display_frame().unwrap();
    tap(&mut p, "read");
    assert_eq!(nums(&p, "multi"), multi);
    assert!(nums(&p, "single").is_empty());
    assert_eq!(nums(&p, "md"), md);
    assert!(p.display_complete(&next));
    tap(&mut p, "read");
    assert_eq!(nums(&p, "multi")[4], multi[4] - 60.);
}

#[test]
fn scroll_metrics_tracks_handlerless_scroll_by_clamp_scroll_ack_and_reset_event_width() {
    let source = r#"component App
  state childHeight = 600
  state scrollable = true
  state topBind = 0
  state plain: number[] = []
  state tracked: number[] = []
  state lastEvent: number[] = []
  action scrollPlain
    scrollBy("plain", 0, 140)
  action shrink
    childHeight = 250
  action resetOverflow
    scrollable = false
  action jumpTracked
    topBind = 180
  action onTracked(x: number, y: number, e: ScrollEvent)
    lastEvent = [e.scrollLeft, e.scrollTop, e.scrollWidth, e.scrollHeight, e.clientWidth, e.clientHeight]
  action read
    plain = match scrollMetrics("plain") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    tracked = match scrollMetrics("tracked") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  view
    column
      button "Read" testId="read" press=read
      button "Scroll plain" testId="scroll-plain" press=scrollPlain
      button "Shrink" testId="shrink" press=shrink
      button "Reset overflow" testId="reset-over" press=resetOverflow
      button "Jump tracked" testId="jump-tracked" press=jumpTracked
      scroll id="plain" width=200 height=100
        box width=200 height=childHeight
      column id="tracked" width=200 height=100 overflow=(scrollable ? "auto" : "visible") scrollTop=topBind scroll=onTracked
        box width=200 height=600 flex-shrink=0
"#;
    let mut p = boot(source);

    // 1. Handlerless `scrollBy` publishes offset immediately with no `scroll=` listener or repaint.
    tap(&mut p, "scroll-plain");
    tap(&mut p, "read");
    assert_eq!(nums(&p, "plain"), vec![0., 140., 200., 600., 200., 100.]);

    // 2. `clamp_scroll` after shrinking content publishes the clamped offset.
    assert_eq!(
        p.scroll_to(by_id(&p, "plain"), (0., 400.)),
        Some((0., 400.))
    );
    tap(&mut p, "shrink");
    tap(&mut p, "read");
    assert_eq!(nums(&p, "plain"), vec![0., 150., 200., 250., 200., 100.]);

    // 3. `acknowledge_collection_scroll` (display frame lifecycle) publishes the acknowledged offset.
    let first = p.display_frame().unwrap();
    assert!(p.display_complete(&first));
    tap(&mut p, "jump-tracked");
    let next = p.display_frame().unwrap();
    assert!(p.display_complete(&next));
    tap(&mut p, "read");
    assert_eq!(nums(&p, "tracked"), vec![0., 180., 200., 600., 200., 100.]);
    assert!(p.pump(p.host.now()).is_none());
    assert_eq!(
        nums(&p, "lastEvent"),
        vec![0., 180., 200., 600., 200., 100.]
    );

    // 4. Resetting `overflow` to `visible` preserves box width in `scroll_event` and returns `none` for `scrollMetrics`.
    tap(&mut p, "reset-over");
    let reset_frame = p.display_frame().unwrap();
    assert!(p.display_complete(&reset_frame));
    let ev = p.scroll_event_for_test(by_id(&p, "tracked"));
    assert_eq!(ev, [0., 0., 200., 100., 200., 100.]);
    tap(&mut p, "read");
    assert_eq!(nums(&p, "tracked"), Vec::<f64>::new());
}

#[test]
fn scroll_metrics_uses_the_padding_box_and_translated_extent() {
    let source = r#"component App
  state bordered: number[] = []
  state translated: number[] = []
  action read
    bordered = match scrollMetrics("bordered") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    translated = match scrollMetrics("translated") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  view
    column
      button "Read" testId="read" press=read
      scroll id="bordered" width=200 height=100 box-sizing="border-box" border-width=10 border-style="solid"
        box width=180 height=600
      scroll id="translated" width=200 height=100 padding-bottom=10
        box width=200 height=80 translate="0px 300px"
"#;
    let mut p = boot(source);
    tap(&mut p, "read");
    let bordered = vec![0., 0., 180., 600., 180., 80.];
    let translated = vec![0., 0., 200., 380., 200., 110.];
    assert_eq!(
        (nums(&p, "bordered"), nums(&p, "translated")),
        (bordered.clone(), translated.clone())
    );
    assert_eq!(
        p.scroll_event_for_test(by_id(&p, "bordered")),
        bordered.as_slice()
    );
    assert_eq!(
        p.scroll_event_for_test(by_id(&p, "translated")),
        translated.as_slice()
    );
    assert_eq!(
        p.scroll_to(by_id(&p, "bordered"), (0., 900.)),
        Some((0., 520.))
    );
    assert_eq!(
        p.scroll_to(by_id(&p, "translated"), (0., 900.)),
        Some((0., 270.))
    );
}

#[test]
fn bordered_scroll_bounds_reach_full_trailing_extent_on_both_axes() {
    let source = r#"component App
  state asym: number[] = []
  state contentBox: number[] = []
  state rtl: number[] = []
  action read
    asym = match scrollMetrics("asym") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    contentBox = match scrollMetrics("content-box") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    rtl = match scrollMetrics("rtl") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  view
    column
      button "Read" testId="read" press=read
      scroll id="asym" width=200 height=100 box-sizing="border-box" border-left-width=4 border-right-width=12 border-top-width=6 border-bottom-width=14 border-style="solid" overflow="auto"
        box width=500 height=600
      scroll id="content-box" width=200 height=100 border-left-width=5 border-right-width=15 border-top-width=8 border-bottom-width=12 border-style="solid" overflow="auto"
        box width=500 height=600
      scroll id="rtl" direction="rtl" width=200 height=100 box-sizing="border-box" border-left-width=4 border-right-width=12 border-top-width=0 border-bottom-width=0 border-style="solid" overflow-x="auto"
        box width=500 height=80
"#;
    let mut p = boot(source);
    tap(&mut p, "read");
    assert_eq!(nums(&p, "asym"), vec![0., 0., 500., 600., 184., 80.]);
    assert_eq!(nums(&p, "contentBox"), vec![0., 0., 500., 600., 200., 100.]);
    assert_eq!(nums(&p, "rtl"), vec![0., 0., 500., 100., 184., 100.]);
    assert_eq!(
        p.scroll_to(by_id(&p, "asym"), (900., 900.)),
        Some((316., 520.))
    );
    assert_eq!(
        p.scroll_to(by_id(&p, "content-box"), (900., 900.)),
        Some((300., 500.))
    );
    assert_eq!(
        p.scroll_to(by_id(&p, "rtl"), (-900., 0.)),
        Some((-316., 0.))
    );
}

#[test]
fn scroll_metrics_unites_layout_and_transformed_overflow() {
    let source = r#"component App
  view
    column
      scroll id="margin" width=100 height=100
        box width=100 height=20 margin-bottom=200 translate="1px 0px"
      scroll id="sibling-margin" width=100 height=100
        box width=100 height=20 scale=0.5
        box width=100 height=20 margin-bottom=200
      scroll id="hidden" width=100 height=100
        column display="none" translate="0px 900px"
          box height=800
      scroll id="fixed" width=100 height=100
        column
          box position="fixed" top=700 width=10 height=20
        box width=10 height=20 translate="1px 0px"
      scroll id="rotated" width=100 height=100
        box width=200 height=20 rotate="90deg" transform-origin="50px 50px"
      scroll id="fixed-in-port" width=100 height=100 translate="1px 0px"
        column overflow="hidden"
          box position="fixed" top=30 width=10 height=10 translate="0px 300px"
      scroll id="rotated-twice" width=100 height=100
        box width=20 height=20 rotate="45deg" transform-origin="0px 0px"
          box width=200 height=20 rotate="-45deg" transform-origin="0px 0px"
      scroll id="fractional" width=100 height=100
        box width=100 height=100.25
"#;
    let mut p = boot(source);
    let mut actual = Vec::new();
    for (id, width, height, bottom) in [
        ("margin", 101., 220., 120.),
        ("sibling-margin", 100., 240., 140.),
        ("hidden", 100., 100., 0.),
        ("fixed", 100., 100., 0.),
        ("rotated", 200., 200., 100.),
        ("fixed-in-port", 100., 340., 240.),
        ("rotated-twice", 210., 124., 24.142_1),
        ("fractional", 100., 100., 0.25),
    ] {
        let view = by_id(&p, id);
        let at_start = p.scroll_event_for_test(view);
        p.scroll_to(view, (0., 400.));
        let at_end = p.scroll_event_for_test(view);
        actual.push((
            id,
            (at_start[2], at_start[3], at_end[1]),
            (width, height, bottom),
        ));
    }
    assert!(
        actual.iter().all(|(_, got, want)| got.0 == want.0
            && got.1 == want.1
            && (got.2 - want.2).abs() < 0.001),
        "{actual:?}"
    );
}

#[test]
fn scroll_metrics_virtual_rows_use_presented_overflow() {
    let source = r#"component App
  state moved = false
  state got: number[] = []
  action move
    moved = true
  action read
    got = match scrollMetrics("port") { case some(m) => [m.scrollHeight, m.clientHeight], case none => [] }
  view
    column
      button "Move" testId="move" press=move
      button "Read" testId="read" press=read
      list id="port" width=100 height=100 virtualized=true estimated-item-height=20
        for r in [1] key=r
          box width=20 height=20 translate=(moved ? "0px 300px" : "0px 0px") transition="translate 200ms linear"
"#;
    let mut p = boot(source);
    tap(&mut p, "move");
    let mut heights = Vec::new();
    for time in [0., 100., 200.] {
        assert!(p.clock(time).1.is_none());
        tap(&mut p, "read");
        let event = p.scroll_event_for_test(by_id(&p, "port"));
        assert_eq!(nums(&p, "got"), [event[3], event[5]]);
        heights.push(event[3]);
    }
    assert_eq!(heights, [100., 170., 320.]);
}

#[test]
fn scroll_metrics_uses_the_acknowledged_scrollport_eligibility() {
    let source = r#"component App
  state enabled = false
  state got: number[] = []
  action toggle
    enabled = !enabled
  action read
    got = match scrollMetrics("port") { case some(m) => [m.scrollHeight, m.clientHeight], case none => [] }
  view
    column
      button "Toggle" testId="toggle" press=toggle
      button "Read" testId="read" press=read
      box id="port" width=100 height=100 overflow=(enabled ? "auto" : "visible")
        box height=300
"#;
    let mut p = boot(source);
    let initial = p.display_frame().unwrap();
    assert!(p.display_complete(&initial));
    let mut reads = Vec::new();
    for enabled in [true, false] {
        tap(&mut p, "toggle");
        let pending = p.display_frame().unwrap();
        tap(&mut p, "read");
        reads.push(nums(&p, "got"));
        assert!(p.display_complete(&pending), "overflow auto={enabled}");
        tap(&mut p, "read");
        reads.push(nums(&p, "got"));
    }
    assert_eq!(reads, [vec![], vec![300., 100.], vec![300., 100.], vec![]]);
}

#[test]
fn scroll_metrics_uses_the_replacement_text_engine() {
    let mut p = boot("component App\n  view\n    text \"Old\"\n");
    let source = r#"component App
  state got: number[] = []
  action resized(w: number, h: number)
    got = match scrollMetrics("field") { case some(m) => [m.scrollHeight, m.clientHeight], case none => [] }
  view
    textarea id="field" width=100 height=50 appearance="none" padding=0 border-width=0 value="short" resize=resized
"#;
    p.reload(&crate::test_plan(source), ()).unwrap();
    assert_eq!(nums(&p, "got"), [50., 50.]);
}

#[test]
fn scroll_metrics_uses_presented_rotation_when_the_authored_rotation_is_zero() {
    let source = r#"component App
  state reset = false
  action end
    reset = true
  view
    column
      button "Reset" testId="reset" press=end
      scroll id="port" width=100 height=100
        box width=200 height=20 rotate=(reset ? "0deg" : "90deg") transform-origin="50px 50px" transition="rotate 200ms linear"
"#;
    let mut p = boot(source);
    tap(&mut p, "reset");
    let _ = p.clock(100.);
    let [_, _, _, height, _, _] = p.scroll_event_for_test(by_id(&p, "port"));
    assert!((120. ..150.).contains(&height), "scrollHeight={height}");
    let _ = p.clock(201.);
    assert_eq!(p.scroll_event_for_test(by_id(&p, "port"))[3], 100.);
}

#[test]
fn scroll_metrics_keeps_fields_in_the_acknowledged_picture() {
    let source = r#"component App
  state narrow = false
  state resized: number[] = []
  state field: number[] = []
  state port: number[] = []
  state newField: number[] = []
  action shrink
    narrow = true
  action read
    field = match scrollMetrics("field") { case some(m) => [m.scrollWidth, m.clientWidth], case none => [] }
    port = match scrollMetrics("port") { case some(m) => [m.scrollWidth, m.clientWidth], case none => [] }
    newField = match scrollMetrics("new-field") { case some(m) => [m.scrollWidth, m.clientWidth], case none => [] }
  action onResize(w: number, h: number)
    resized = match scrollMetrics("field") { case some(m) => [m.scrollWidth, m.clientWidth], case none => [] }
  view
    column
      button "Read" testId="read" press=read
      button "Shrink" testId="shrink" press=shrink
      input id="field" width=(narrow ? 100 : 200) padding=0 border-width=0 appearance="none" value=(narrow ? "short" : "mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmm") resize=onResize
      scroll id="port" width=(narrow ? 100 : 200) height=100
        box width=300 height=20
      if narrow
        input id="new-field" width=100 padding=0 border-width=0 appearance="none" value="new"
"#;
    let mut p = boot(source);
    let first = p.display_frame().unwrap();
    assert!(p.display_complete(&first));
    tap(&mut p, "read");
    let original_field = nums(&p, "field");
    assert_eq!(original_field[1], 200.);
    assert!(original_field[0] > 200.);
    tap(&mut p, "shrink");
    assert_eq!(nums(&p, "resized"), [100., 100.]);
    let next = p.display_frame().unwrap();
    tap(&mut p, "read");
    assert_eq!(
        (nums(&p, "field"), nums(&p, "port"), nums(&p, "newField")),
        (original_field, vec![300., 200.], vec![])
    );
    assert!(p.display_complete(&next));
    tap(&mut p, "read");
    assert_eq!(nums(&p, "field"), [100., 100.]);
    assert_eq!(nums(&p, "port"), [300., 100.]);
    assert_eq!(nums(&p, "newField"), [100., 100.]);
}

#[test]
fn scroll_metrics_keeps_input_and_event_in_the_acknowledged_range() {
    let source = r#"component App
  state height = 600
  state portHeight = 100
  state duringResize: number[] = []
  state got: number[] = []
  state event: number[] = []
  state inside: number[] = []
  action shrink
    height = 150
    portHeight = 110
  action read
    got = match scrollMetrics("port") { case some(m) => [m.scrollTop, m.scrollHeight, m.clientHeight], case none => [] }
  action resized(w: number, h: number)
    duringResize = match scrollMetrics("port") { case some(m) => [m.scrollHeight, m.clientHeight], case none => [] }
  action scrolled(x: number, y: number, e: ScrollEvent)
    event = [e.scrollTop, e.scrollHeight, e.clientHeight]
    inside = match scrollMetrics("port") { case some(m) => [m.scrollTop, m.scrollHeight, m.clientHeight], case none => [] }
  view
    column
      button "Read" testId="read" press=read
      button "Shrink" testId="shrink" press=shrink
      scroll id="port" width=200 height=portHeight resize=resized scroll=scrolled
        box width=200 height=height
"#;
    let mut p = boot(source);
    let first = p.display_frame().unwrap();
    assert!(p.display_complete(&first));
    tap(&mut p, "shrink");
    assert_eq!(nums(&p, "duringResize"), [150., 110.]);
    let next = p.display_frame().unwrap();
    assert_eq!(p.scroll_to(by_id(&p, "port"), (0., 400.)), Some((0., 400.)));
    tap(&mut p, "read");
    assert_eq!(nums(&p, "got"), [400., 600., 100.]);
    assert_eq!(nums(&p, "event"), nums(&p, "got"));
    assert_eq!(nums(&p, "inside"), nums(&p, "event"));

    assert!(p.display_complete(&next));
    assert!(p.pump(p.host.now()).is_none());
    tap(&mut p, "read");
    assert_eq!(nums(&p, "got"), [40., 150., 110.]);
    assert_eq!(nums(&p, "event"), nums(&p, "got"));
    assert_eq!(nums(&p, "inside"), nums(&p, "event"));
}

#[test]
fn scroll_metrics_tracks_presented_translation_and_safe_area_claims() {
    let source = r#"component App
  state shifted = false
  state motion: number[] = []
  action shift
    shifted = true
  action read
    motion = match scrollMetrics("motion-port") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  view
    column
      button "Read" testId="read" press=read
      button "Shift" testId="shift" press=shift
      scroll id="motion-port" width=200 height=100
        column
          box width=100 height=40
          box width=100 height=80 translate=(shifted ? "0px 200px" : "0px 0px") transition="translate 200ms linear"
"#;
    let mut p = boot(source);

    // Sample translation between its authored endpoints.
    tap(&mut p, "shift");
    let _ = p.clock(100.);
    assert!(!p.host.transformed_presented().is_empty());
    tap(&mut p, "read");
    let got = nums(&p, "motion");
    let expected = p.scroll_event_for_test(by_id(&p, "motion-port"));
    assert_eq!(got, expected.to_vec());
    assert!(
        got[3] > 200.,
        "mid-transition translate must grow scrollHeight: {got:?}"
    );

    // 2. Safe-area scroll claim: `Scrolled` is displaced, while `scrollMetrics` and `scroll=` report CSS offset.
    let claim_source = r#"component App
  state claimed: number[] = []
  state claimedEvent: number[] = []
  state claimedInside: number[] = []
  action onClaimed(x: number, y: number, e: ScrollEvent)
    claimedEvent = [e.scrollLeft, e.scrollTop, e.scrollWidth, e.scrollHeight, e.clientWidth, e.clientHeight]
    claimedInside = match scrollMetrics("claimed") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  action read
    claimed = match scrollMetrics("claimed") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  view
    box width="100%" margin-top=20
      scroll id="claimed" width=200 height=100 -exact-safe-area-reach="top" -exact-scroll-content-inset="40 0 0 0" scroll=onClaimed
        box width=200 height=500
      button "Read" testId="read" press=read
"#;
    let mut cp = boot(claim_source);
    let session = exact_kernel::SessionUpdate {
        band: [20., 0., 0., 0.],
        ..Default::default()
    };
    cp.host
        .runner_mut()
        .kernel_mut()
        .update_session(session)
        .unwrap();
    cp.host.layout().unwrap();
    assert!(cp.sync_reach());
    let claimed_id = by_id(&cp, "claimed");
    let key = cp.host.kernel().node(claimed_id).unwrap().key;
    assert_eq!(
        cp.host.safe_area.scroll_claim(key),
        Some(ScrollClaim {
            reach: [20., 0., 0., 0.],
            insets: [60., 0., 0., 0.],
            pinned_depth: 0.,
        })
    );
    assert_eq!(cp.host.runner().scroll_offset(Some(claimed_id)), (0., -40.));
    tap(&mut cp, "read");
    assert_eq!(
        nums(&cp, "claimed"),
        vec![0., 0., 200., 540., 200., 100.],
        "at rest CSS offset is 0 even when Scrolled is displaced by -40"
    );
    assert_eq!(cp.scroll_to(claimed_id, (0., 100.)), Some((0., 100.)));
    tap(&mut cp, "read");
    assert_eq!(
        nums(&cp, "claimedEvent"),
        vec![0., 100., 200., 540., 200., 100.]
    );
    assert_eq!(nums(&cp, "claimedInside"), nums(&cp, "claimedEvent"));
    assert_eq!(nums(&cp, "claimed"), nums(&cp, "claimedEvent"));
}

#[test]
fn scroll_metrics_route_filling_textarea_and_unmounted_element() {
    let lines = "line\\n".repeat(40);
    let source = format!(
        r#"routes nav
  home "/"

component App
  state showBox = true
  state editorGot: number[] = []
  state boxGot: number[] = []
  action follow(url: string)
    nav = go(nav, url)
  action hide
    showBox = false
  action read
    editorGot = match scrollMetrics("editor") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
    boxGot = match scrollMetrics("leaving") {{ case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }}
  view
    main navigationKey=`${{top(nav).id}}` navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${{e.id}}` position="absolute" inset=0 display="flex" flex-direction="column"
          header
            button "Read" testId="read" press=read
            button "Hide" testId="hide" press=hide
          if showBox
            scroll id="leaving" width=200 height=80
              box width=200 height=300
          textarea id="editor" value="{lines}" flex=1 min-height=0 width="100%" box-sizing="border-box"
"#
    );
    let mut p = boot(&source);
    tap(&mut p, "read");
    let ed = nums(&p, "editorGot");
    assert_eq!(ed.len(), 6);
    assert!(
        ed[5] > 0. && ed[3] > ed[5],
        "route-filling textarea: {ed:?}"
    );
    assert_eq!(nums(&p, "boxGot"), vec![0., 0., 200., 300., 200., 80.]);

    tap(&mut p, "hide");
    p.frame();
    tap(&mut p, "read");
    assert_eq!(
        nums(&p, "boxGot"),
        Vec::<f64>::new(),
        "unmounted scroller returns none"
    );
}

#[test]
fn scroll_metrics_follows_the_content_region_picture() {
    let _service = crate::content_region::test_service();
    let completion = crate::content_region::test_hooks::Completion::new();
    let first_text = crate::content_region::test_hooks::next_text();
    let source = r#"component App
  state height = 600
  state pendingGot: number[] = []
  state contentGot: number[] = []
  action shrink
    height = 260
  action read
    pendingGot = match scrollMetrics("pending") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
    contentGot = match scrollMetrics("content") { case some(m) => [m.scrollLeft, m.scrollTop, m.scrollWidth, m.scrollHeight, m.clientWidth, m.clientHeight], case none => [] }
  view
    column width=400 height=500
      button "Read" testId="read" press=read height=30
      button "Shrink" testId="shrink" press=shrink height=30
      view id="owner" width=400 height=200 overflow="hidden"
        scroll id="content" testId="content" width=400 height=200
          view height=height
            text "Retained"
        scroll id="pending" position="absolute" width=200 height=80
          box width=200 height=240
"#;
    let (mut p, error) = Presenter::boot_region_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (400., 500.),
        1.,
        std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
        crate::content_region::ContentRegionRegistration {
            activate: None,
            owner: "owner",
            content: "content",
            pending: "pending",
        },
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    tap(&mut p, "read");
    assert_eq!(nums(&p, "pendingGot"), [0., 0., 200., 240., 200., 80.]);
    assert!(nums(&p, "contentGot").is_empty());
    drop(first_text);
    completion.until(&mut p, "region watchdog", |p| {
        assert!(p.poll_content_region().is_none());
        p.host.content_region().unwrap().receipt().unwrap().current
    });
    p.frame();

    tap(&mut p, "read");
    assert!(nums(&p, "pendingGot").is_empty());
    assert_eq!(nums(&p, "contentGot"), vec![0., 0., 400., 600., 400., 200.]);

    // Scroll `content`, shrink it, and verify the painted region clamp publishes its new offset.
    assert_eq!(
        p.scroll_to(by_id(&p, "content"), (0., 350.)),
        Some((0., 350.))
    );
    tap(&mut p, "read");
    assert_eq!(
        nums(&p, "contentGot"),
        vec![0., 350., 400., 600., 400., 200.]
    );
    tap(&mut p, "shrink");
    completion.until(&mut p, "region watchdog", |p| {
        assert!(p.poll_content_region().is_none());
        p.host.content_region().unwrap().receipt().unwrap().current
    });
    p.frame();
    tap(&mut p, "read");
    assert_eq!(
        nums(&p, "contentGot"),
        vec![0., 60., 400., 260., 400., 200.]
    );
}

impl<D: DataSource> Presenter<D> {
    fn scroll_event_for_test(&self, view: ViewId) -> [f64; 6] {
        match self.scroll_event(view) {
            Event::Scroll(e) => [
                e.left,
                e.top,
                e.width,
                e.height,
                e.client_width,
                e.client_height,
            ],
            other => panic!("expected scroll event, got {other:?}"),
        }
    }
}
