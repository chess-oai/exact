use super::*;

fn changeable(kind: &str) -> String {
    READER_PAGER.replace("if inserted", "if false").replace(
        "\"x mandatory\"",
        &format!("(inserted ? \"{kind}\" : \"none\")"),
    )
}

#[test]
fn unchanged_none_and_proximity_or_hidden_changes_add_no_probe_paint() {
    let p = boot(READER_PAGER);
    assert_eq!(p.snap_layout.probe_paints, 0, "boot only seeds snap kinds");
    for (kind, hidden) in [
        ("none", false),
        ("x proximity", false),
        ("x mandatory", true),
    ] {
        let mut source = changeable(kind);
        if hidden {
            source = source.replace("display=\"flex\"", "display=\"none\"");
        }
        let mut p = boot(&source);
        if !hidden {
            let pager = id(&p, "pager");
            p.scroll_to(pager, (180., 0.));
            present(&mut p);
            assert_eq!(p.scroll_of(pager).0, 180.);
        }
        let before = p.snap_layout.probe_paints;
        p.tap(id(&p, "insert")).unwrap();
        assert!(!p.snap_probe_needed(), "{kind}, hidden={hidden}");
        present(&mut p);
        assert_eq!(p.snap_layout.probe_paints, before);
        assert!(!p.snap_probe_needed());
        if !hidden {
            assert_eq!(p.scroll_of(id(&p, "pager")).0, 180.);
        }
    }
    let source =
        changeable("none").replace("press=insert", "press=insert width=(inserted ? 102 : 100)");
    let mut p = boot(&source);
    p.tap(id(&p, "insert")).unwrap();
    assert!(!p.snap_probe_needed());
    present(&mut p);
    assert_eq!(p.snap_layout.probe_paints, 0);
    assert!(!p.snap_probe_needed());
}

#[test]
fn enabling_both_axes_and_reenabling_settles_once() {
    let source = r#"component App
  state enabled = false
  action toggle
    enabled = not enabled
  view
    column
      button "Toggle" press=toggle testId="toggle"
      scroll testId="pager" width=400 height=200 overflow="scroll" scroll-snap-type=(enabled ? "both mandatory" : "none")
        box width=1200 height=600
          box width=400 height=200 scroll-snap-align="start" position="absolute" left=400 top=200
"#;
    let mut p = boot(source);
    let pager = id(&p, "pager");
    for _ in 0..2 {
        p.scroll_to(pager, (260., 130.));
        present(&mut p);
        let probes = p.snap_layout.probe_paints;
        p.tap(id(&p, "toggle")).unwrap();
        present(&mut p);
        assert_eq!(p.scroll_of(pager), (400., 200.));
        assert_eq!(p.snap_layout.probe_paints, probes + 1);
        assert!(!p.snap_probe_needed());
        p.tap(id(&p, "toggle")).unwrap();
        present(&mut p);
    }
}

#[test]
fn an_enabled_axis_waits_for_the_reader_to_lift() {
    let mut p = boot(&changeable("x mandatory"));
    let pager = reader_pager(&mut p);
    p.reader_drag_began(pager);
    assert_eq!(p.reader_scrolled(pager, (260., 0.), 0), Some((260., 0.)));
    p.tap(id(&p, "insert")).unwrap();
    present(&mut p);
    assert_eq!(p.scroll_of(pager).0, 260.);
    assert_eq!(p.snap_layout.probe_paints, 0);
    p.reader_drag_ended(pager, (0., 0.), None, false);
    present(&mut p);
    assert_eq!(p.scroll_of(pager).0, 400.);
    assert!(!p.snap_probe_needed());
}

#[test]
fn a_pending_app_scroll_snaps_before_its_picture_is_acknowledged() {
    let source = changeable("x mandatory").replace(
        "testId=\"pager\"",
        "testId=\"pager\" scrollLeft=(inserted ? 260 : 0)",
    );
    let mut p = boot(&source);
    let pager = reader_pager(&mut p);
    p.tap(id(&p, "insert")).unwrap();
    assert!(p.pending_model_scroll(pager).is_some());
    let frame = p.display_frame().unwrap();
    assert_eq!(p.pending_model_scroll(pager).unwrap().left, Some(400.));
    assert_eq!(
        p.scroll_of(pager).0,
        0.,
        "input still belongs to the old picture"
    );
    assert!(p.display_complete(&frame));
    assert_eq!(p.box_of(pager).unwrap().scroll, Some((400., 0.)));
    assert_eq!(p.scroll_of(pager).0, 400.);
    assert!(p.pending_model_scroll(pager).is_none());
    assert!(!p.snap_probe_needed());
}

#[test]
fn a_hidden_changed_pager_snaps_when_shown_without_repeated_probes() {
    let source = changeable("x mandatory")
        .replace(
            "  state inserted = false",
            "  state inserted = false\n  state shown = true\n  action show\n    shown = true",
        )
        .replace("display=\"flex\"", "display=(shown ? \"flex\" : \"none\")")
        .replace(
            "      button testId=\"insert\"",
            "      button \"Show\" press=show testId=\"show\"\n      button testId=\"insert\"",
        );
    let source = source.replace(
        "    inserted = true",
        "    inserted = true\n    shown = false",
    );
    // Hiding can clamp to zero; the first valid snap must still be distinguishable.
    let source = source.replace(
        "        for i in [1, 2, 3] key=i",
        "        box width=\"100%\" height=200 flex-shrink=0\n        for i in [1, 2] key=i",
    );
    let mut p = boot(&source);
    let pager = id(&p, "pager");
    p.scroll_to(pager, (260., 0.));
    present(&mut p);
    assert_eq!(p.scroll_of(pager).0, 260.);
    p.tap(id(&p, "insert")).unwrap();
    present(&mut p);
    assert!(!p.snap_probe_needed());
    assert_eq!(p.snap_layout.probe_paints, 0);
    p.tap(id(&p, "show")).unwrap();
    // The shown range's staged clamp owns its first picture. Its ACK releases the snap.
    assert!(p.pending_model_scroll(pager).is_some());
    assert!(!p.snap_probe_needed());
    present(&mut p);
    assert!(p.snap_probe_needed());
    assert!(p.dirty());
    present(&mut p);
    assert_eq!(p.scroll_of(pager).0, 400.);
    assert_eq!(p.snap_layout.probe_paints, 1);
    assert!(!p.snap_probe_needed());
}

#[test]
fn a_viewport_bound_snap_kind_is_observed_in_its_receipt() {
    let source = changeable("x mandatory")
        .replace("component App", "shape Viewport\n  width: number\n  height: number\ncomponent App\n  resource viewport = exactViewport() as shape Viewport")
        .replace("(inserted ? \"x mandatory\" : \"none\")", "(viewport.width >= 800 ? \"x mandatory\" : \"none\")");
    let mut p = boot(&source);
    let pager = reader_pager(&mut p);
    p.scroll_to(pager, (260., 0.));
    present(&mut p);
    assert_eq!(p.scroll_of(pager).0, 260.);
    p.resize(800., 600.);
    present(&mut p);
    assert_eq!(p.scroll_of(pager).0, 0.);
    assert!(!p.snap_probe_needed());
}

#[test]
fn separating_end_clamped_snap_areas_prefer_the_focused_area() {
    let source = r#"component App
  state tail = false
  action grow
    tail = true
  view
    column width=400 height=400
      button "Grow" press=grow testId="grow" height=40
      scroll testId="list" width=400 height=200 overflow-y="scroll" scroll-snap-type="y mandatory"
        column
          button "Zero" testId="a0" width=400 height=200 flex-shrink=0 scroll-snap-align="start"
          button "One" testId="a1" width=400 height=100 flex-shrink=0 scroll-snap-align="start"
          button "Two" testId="a2" width=400 height=100 flex-shrink=0 scroll-snap-align="start"
          if tail
            box height=300 flex-shrink=0
"#;
    let mut p = boot(source);
    let list = id(&p, "list");
    let a2 = id(&p, "a2");
    // Before tail space is added, max scroll is 200: both a1 (y=200) and a2 (y=300) clamp to 200.
    p.scroll_to(list, (0., 200.));
    present(&mut p);
    assert_eq!(p.scroll_of(list).1, 200.);
    // Focus the second end-clamped snap area (`a2`), then add tail space while `a2` stays focused.
    assert!(p.set_focus(Some(a2), 10.).is_none());
    assert_eq!(p.focus(), Some(a2));
    let receipt = p.host_mut().runner_mut().act("grow", vec![]).unwrap();
    let timed = exact_runner::Timed {
        at_ms: p.host().now(),
        receipt,
    };
    assert_eq!(p.host_mut().commit(&[timed], None), None);
    assert_eq!(p.after_commit(), None);
    assert_eq!(p.focus(), Some(a2));
    present(&mut p);
    assert_eq!(
        p.scroll_of(list).1,
        300.,
        "when end-clamped areas separate, re-snap must follow the focused area"
    );
}

/// A pager in a column, below a box that `insert` mounts.
const PAGER_IN_A_COLUMN: &str = r#"component App
  state inserted = false
  action insert
    inserted = true
  view
    column width=400
      if inserted
        box height=ABOVE
          text "Above"
      box id="row" SCALE
        scroll testId="pager" overflow-x="scroll" overflow-y="hidden" scroll-snap-type="x mandatory" display="flex" width=WIDTH height=200
          for i in [1, 2, 3] key=i
            box width="100%" height=200 flex-shrink=0 scroll-snap-align="start"
              text "Page"
      button testId="insert" press=insert
        text "Insert"
"#;

fn pager_in_a_column(above: &str, scale: &str, width: &str) -> String {
    PAGER_IN_A_COLUMN
        .replace("ABOVE", above)
        .replace("SCALE", scale)
        .replace("WIDTH", width)
}

#[test]
fn a_commit_that_only_moves_a_pager_adds_no_probe_paint() {
    for above in ["0", "33.3", "60"] {
        let mut p = boot(&pager_in_a_column(above, "", "400"));
        let pager = id(&p, "pager");
        p.scroll_to(pager, (400., 0.));
        present(&mut p);
        present(&mut p);
        assert_eq!(p.scroll_of(pager).0, 400.);
        let probes = p.snap_layout.probe_paints;
        p.tap(id(&p, "insert")).unwrap();
        present(&mut p);
        assert_eq!(p.snap_layout.probe_paints, probes, "above={above}");
        assert_eq!(p.scroll_of(pager).0, 400.);
        assert!(!p.snap_probe_needed());
    }
}

#[test]
fn a_commit_that_moves_and_resizes_or_scales_a_pager_reads_its_areas_again() {
    for (scale, width, rests) in [
        ("", "(inserted ? 300 : 400)", Some(300.)),
        ("scale=(inserted ? 0.5 : 1)", "400", None),
    ] {
        let mut p = boot(&pager_in_a_column("60", scale, width));
        let pager = id(&p, "pager");
        p.scroll_to(pager, (400., 0.));
        present(&mut p);
        present(&mut p);
        let probes = p.snap_layout.probe_paints;
        p.tap(id(&p, "insert")).unwrap();
        present(&mut p);
        assert_eq!(p.snap_layout.probe_paints, probes + 1, "{scale} {width}");
        if let Some(to) = rests {
            assert_eq!(p.scroll_of(pager).0, to);
        }
    }
}

/// A pager of three pages, the first as `page` says and around it `wrap`, whose
/// `row` holds them. `insert` changes what `inserted` sets,
/// and mounts a box above what `list` shows, so scroll anchoring moves it by 40.
/// The column's padding changes too: a commit that leaves every box around the pager
/// alone keeps its areas without this layout check (`advance_snap_layout`).
fn changing_pager(pager: &str, row: &str, wrap: &str, page: &str) -> String {
    format!(
        r##"keyframes slide
  from translate="0px"
  to translate="100px"

component App
  state inserted = false
  action insert
    inserted = true
  view
    column width=400 padding-bottom=(inserted ? 8 : 0) timeline-scope="--read"
      scroll testId="pager" position="relative" overflow-x="scroll" overflow-y="hidden" scroll-snap-type="x mandatory" width=400 height=200 {pager}
        row width=1200 height=200 position="relative" {row}
          box {wrap}
            box testId="page" {page} scroll-snap-align="start"
          box position="absolute" left=400 width=400 height=200 scroll-snap-align="start"
          box position="absolute" left=800 width=400 height=200 scroll-snap-align="start"
      scroll testId="list" scroll-timeline="--read y" width=200 height=95
        if inserted
          box height=40 flex-shrink=0
        box height=600 flex-shrink=0
      button testId="insert" press=insert
        text "Insert"
"##
    )
}

#[test]
fn a_commit_that_paint_moves_an_area_by_reads_the_areas_again() {
    let mut missed = Vec::new();
    let size = "width=400 height=200";
    let sticky = format!(r#"{size} position=(inserted ? "sticky" : "relative") left=0"#);
    let inset = format!(r#"{size} position="sticky" left=(inserted ? 0 : -1000)"#);
    let fixed = format!(r#"{size} position=(inserted ? "fixed" : "absolute") left=0 top=0"#);
    // Scaled by a quarter, it stays inside the pager's range.
    let deep = r#"width=400 height=100 top=50 position="relative" translate=(inserted ? "0px 0px 100px" : "0px 0px 0px")"#;
    let timeline = format!(
        r#"{size} animation="slide 1s linear both" animation-timeline="--read" animation-range="60px 100px""#
    );
    let wrap = "width=1200 height=200";
    let hidden = r#"position="absolute" display=(inserted ? "none" : "block")"#;
    for (what, pager, row, wrap, page) in [
        ("nothing", "", "", wrap, size),
        ("a sticky area", "", "", wrap, sticky.as_str()),
        ("a sticky inset", "", "", wrap, &inset),
        ("a sticky wrapper", "", "", &sticky, size),
        ("a fixed area", "", "", wrap, &fixed),
        ("a fixed wrapper", "", "", &fixed, size),
        (
            "translate-z",
            "",
            "",
            "width=400 height=200 perspective=500",
            deep,
        ),
        (
            "translate-z around",
            "",
            "perspective=500",
            deep,
            "width=400 height=100",
        ),
        ("a scroll timeline", "", "", wrap, &timeline),
        ("a scroll timeline around", "", "", &timeline, size),
        ("a hidden wrapper", "", "", hidden, "width=0 height=0"),
        (
            "scroll-padding",
            "scroll-padding-left=(inserted ? 0.015 : 0)",
            "",
            wrap,
            size,
        ),
    ] {
        let mut p = boot(&changing_pager(pager, row, wrap, page));
        let pager = id(&p, "pager");
        p.scroll_to(id(&p, "list"), (0., 60.));
        p.scroll_to(pager, (400., 0.));
        // With no display to wait for, scroll anchoring moves the list at once.
        p.frame();
        p.frame();
        assert_eq!(p.scroll_of(pager).0, 400., "{what}");
        let probes = p.snap_layout.probe_paints;
        p.tap(id(&p, "insert")).unwrap();
        p.frame();
        let read = p.snap_layout.probe_paints - probes;
        if read != usize::from(what != "nothing") {
            missed.push((what, read));
        }
    }
    assert!(missed.is_empty(), "areas read: {missed:?}");
}

#[test]
fn a_hidden_box_declares_no_snap_area() {
    let hidden = r#"position="absolute" display=(inserted ? "none" : "block")"#;
    let mut p = boot(&changing_pager("", "", hidden, "width=0 height=0"));
    let pager = id(&p, "pager");
    let areas = |p: &mut Presenter<()>| p.snap(pager, false).unwrap().areas.len();
    assert_eq!(areas(&mut p), 3);
    p.tap(id(&p, "insert")).unwrap();
    present(&mut p);
    assert_eq!(areas(&mut p), 2);
}

/// Two tabs, the second over the first. `grow` changes both tabs' layouts, and the pager's
/// width with them, so its saved areas cannot be carried over (`carry_snap_layouts`).
const PAGER_IN_A_TAB: &str = r#"component App
  state at = "pages"
  state grown = 0
  action pages
    at = "pages"
  action other
    at = "other"
  action grow
    grown = grown + 1
  view
    main navigationKey=at width=400 height=400
      column role="tabpanel" id="panel-pages"
        column navigationKey="pages"
          scroll testId="pager" overflow-x="scroll" overflow-y="hidden" scroll-snap-type="x mandatory" display="flex" width=(400 - grown * 20) height=200
            for i in [1, 2, 3] key=i
              box width="100%" height=200 flex-shrink=0 scroll-snap-align="start"
      column role="tabpanel" id="panel-other"
        column navigationKey="other"
          box height=(40 + grown * 20)
      row role="tablist"
        button "Pages" role="tab" aria-controls="panel-pages" aria-selected=(at == "pages") press=pages testId="pages"
        button "Other" role="tab" aria-controls="panel-other" aria-selected=(at == "other") press=other testId="other"
        button "Grow" press=grow testId="grow"
"#;

/// The pager in its tab, at its second page, with the other tab shown.
fn hidden_pager(source: &str) -> Presenter<()> {
    let mut p = boot(source);
    let pager = id(&p, "pager");
    p.scroll_to(pager, (400., 0.));
    present(&mut p);
    present(&mut p);
    assert_eq!(p.scroll_of(pager).0, 400.);
    p.tap(id(&p, "other")).unwrap();
    present(&mut p);
    assert!(p.box_of(pager).is_none(), "hidden");
    p
}

#[test]
fn layouts_while_a_pager_is_hidden_add_no_probe_paint() {
    // Hidden with its tab, or by `display: none` alone.
    let displayed = PAGER_IN_A_TAB
        .replace(
            "role=\"tabpanel\" id=\"panel-pages\"",
            "display=(at == \"pages\" ? \"block\" : \"none\")",
        )
        .replace("role=\"tabpanel\"", "")
        .replace("navigationKey=at ", "")
        .replace("navigationKey=\"pages\"", "")
        .replace("navigationKey=\"other\"", "");
    for source in [PAGER_IN_A_TAB, &displayed] {
        let mut p = hidden_pager(source);
        let probes = p.snap_layout.probe_paints;
        for _ in 0..3 {
            p.tap(id(&p, "grow")).unwrap();
            present(&mut p);
        }
        assert_eq!(p.snap_layout.probe_paints, probes);
    }
}

#[test]
fn a_pager_resized_while_hidden_rests_on_its_page_when_shown() {
    let mut p = hidden_pager(PAGER_IN_A_TAB);
    let pager = id(&p, "pager");
    for _ in 0..3 {
        p.tap(id(&p, "grow")).unwrap();
        present(&mut p);
    }
    p.tap(id(&p, "pages")).unwrap();
    present(&mut p);
    assert_eq!(p.scroll_of(pager).0, 340.);
}
