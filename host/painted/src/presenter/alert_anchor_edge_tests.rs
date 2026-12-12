//! Edge-case presenter tests for block-`anchor()` popovers (LLP 1021 D2):
//! scrolling paragraphs, projected Android bars, detached portals, dual-inset
//! aspect ratios, document RTL switches, and hidden 3D back faces.
use super::*;

/// Scrolling a `text` container with `overflow-y="auto"` moves its inline runs
/// and any `anchor()` card attached to a word inside it by the scroll offset.
#[test]
fn scrolling_paragraph_moves_anchored_card_with_inline_word() {
    let source = r##"
component App
  action open
    showPopover("card", source="word")
  view
    main width="100%" height="100%"
      text id="para" testId="para" position="absolute" left=20 top=150 width=80 height=40 overflow-y="auto" font-size=20 line-height=1.4
        text "alpha "
        text "beta "
        text "gamma" id="word" testId="word"
        text " delta epsilon zeta eta theta"
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=60 background-color="#ccddee"
        text "Card"
"##;
    let mut p = boot(source, (400., 600.), true);
    let para = id(&p, "para");
    act(&mut p, "open", vec![]);
    let before = p
        .rect_of(id(&p, "card"))
        .expect("card painted before scroll");
    assert!(
        before.1 > 150.,
        "card opens below word inside paragraph: {before:?}"
    );
    let scrolled = p.scroll_to(para, (0., 12.)).expect("paragraph scrolls");
    assert_eq!(scrolled.1, 12., "paragraph scrolled 12 px");
    p.frame();
    let after = p
        .rect_of(id(&p, "card"))
        .expect("card painted after scroll");
    assert!(
        (after.1 - (before.1 - 12.)).abs() < 0.01,
        "card must move up 12 px with scrolled paragraph: before={before:?}, after={after:?}"
    );
}

/// On Android, a projected sheet-header button (and top-bar button) resolves
/// through `bar_box` in page coordinates at opening and on sheet relayout.
#[test]
fn android_projected_bar_buttons_anchor_card_at_open_and_relayout() {
    use crate::presenter::stage::tests::{after, phone_source};
    let source = r##"
routes nav
  home "/"
    sheet "/sheet"

component App
  action follow(url: string)
    nav = go(nav, url)
  action back
    nav = back(nav)
  action openCard(src: string)
    showPopover("card", source=src)
  action noop
    nav = nav
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            header
              h1 "Home"
              button "TopAct" id="top-act" testId="top-act" press=noop
            text "Home body"
        if e.name == "sheet"
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium large" position="absolute" inset=0 padding=16
            header
              h1 "Sheet"
              button "Act" id="sheet-act" testId="sheet-act" press=noop
            text "Sheet body"
      column id="card" testId="card" popover="auto" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=60 background-color="#ccddee"
        text "Card"
"##;
    let mut p = phone_source(source);
    let page_origin = p.page_origin();

    // 1. Projected top-bar button on the home route.
    let top_bar = p.bar_box(id(&p, "top-act")).expect("top-bar button boxed");
    act(&mut p, "openCard", vec![Value::str("top-act")]);
    after(&mut p, 0.);
    let top_card = p.rect_of(id(&p, "card")).expect("top card painted");
    let want_top_y = top_bar.1 + top_bar.3 - page_origin.1;
    assert!(
        (top_card.1 - want_top_y).abs() < 0.01,
        "top-bar button card y: got {}, want {want_top_y} (bar={top_bar:?}, page={page_origin:?})",
        top_card.1
    );

    // 2. Projected medium-sheet header button at opening and after sheet move.
    act(&mut p, "follow", vec![Value::str("/sheet")]);
    after(&mut p, 1000.);
    let sheet_act = id(&p, "sheet-act");
    let bar_med = p.bar_box(sheet_act).expect("sheet-bar button boxed");
    act(&mut p, "openCard", vec![Value::str("sheet-act")]);
    after(&mut p, 0.);
    let med_card = p
        .rect_of(id(&p, "card"))
        .expect("medium sheet card painted");
    let want_med_y = bar_med.1 + bar_med.3 - page_origin.1;
    assert!(
        want_med_y > 100.,
        "sheet bar button lies well below viewport top: {bar_med:?}"
    );
    assert!(
        (med_card.1 - want_med_y).abs() < 0.01,
        "sheet-bar card y must match bar bottom ({want_med_y}), not 0: {med_card:?}"
    );

    // Resizing the window moves the medium sheet and its projected header bar;
    // relayout must move the open card with the bar button.
    let mut taller = crate::presenter::stage::tests::WINDOW;
    taller.size.1 = 1040.0;
    assert_eq!(p.set_window(taller), None);
    after(&mut p, 0.);
    let page_after = p.page_origin();
    let bar_after = p.bar_box(sheet_act).expect("sheet-bar button after resize");
    let card_after = p.rect_of(id(&p, "card")).expect("card after resize");
    let want_after_y = bar_after.1 + bar_after.3 - page_after.1;
    assert!(
        (bar_after.1 - bar_med.1).abs() > 20.,
        "resize must move medium sheet bar: before={bar_med:?} after={bar_after:?}"
    );
    assert!(
        (card_after.1 - want_after_y).abs() < 0.01,
        "relayout card y must follow moved sheet bar: got {}, want {want_after_y}",
        card_after.1
    );
}

/// Detaching a source via `portal` to a missing destination closes an open
/// manual `anchor()` card instead of jumping it to `y = 0`.
#[test]
fn detached_portal_source_closes_manual_anchor_card() {
    let source = r##"
component App
  state dest = "slot"
  action open
    showPopover("card", source="word")
  action detach
    dest = "missing"
  view
    main width="100%" height="100%"
      box id="slot" position="absolute" left=100 top=180 width=60 height=40
      box id="word" portal=dest width=40 height=20
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=60 background-color="#ccddee"
        text "Card"
"##;
    let mut p = boot(source, (400., 600.), true);
    act(&mut p, "open", vec![]);
    let card = p.rect_of(id(&p, "card")).expect("card open at portal");
    assert!(
        close(Some(card), [14., 200., 372., 60.], 0.01),
        "card opens under portalled source: {card:?}"
    );

    act(&mut p, "detach", vec![]);
    assert!(
        p.alerts.is_empty(),
        "detaching portal source must close the manual card"
    );
    assert!(
        p.rect_of(id(&p, "card")).is_none(),
        "closed card must not paint at y=0"
    );
}

/// A 3D-turned source whose `backface-visibility="hidden"` suppresses paint
/// still supplies its transformed border box to `anchor()` while staying
/// hidden from normal drawing and hit testing (Chromium: `y = 290`).
#[test]
fn backface_hidden_source_retains_anchor_geometry_while_culled_from_hits() {
    let source = r##"
component App
  action open(which: string)
    showPopover(which, source=`src-${which}`)
  view
    main width="100%" height="100%"
      box id="src-self" testId="src-self" position="absolute" left=100 top=270 width=40 height=20 rotate="y 180deg" backface-visibility="hidden" background-color="#ff0000"
      box position="absolute" left=100 top=270 width=40 height=20 rotate="y 180deg" backface-visibility="hidden"
        box id="src-child" testId="src-child" margin-top=5 width=20 height=10
      column id="self" testId="self" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=60 background-color="#ccddee"
      column id="child" testId="child" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=60 background-color="#ccddee"
"##;
    let mut p = boot(source, (400., 600.), true);
    // Normal paint and hit testing keep the hidden back face culled.
    assert!(
        p.rect_of(id(&p, "src-self")).is_none(),
        "turned backface-visibility=hidden box stays culled from live boxes"
    );
    assert_ne!(
        p.hit(120., 280.),
        Some(id(&p, "src-self")),
        "turned backface-visibility=hidden box stays un-hittable"
    );

    act(&mut p, "open", vec![Value::str("self")]);
    let self_card = p.rect_of(id(&p, "self"));
    assert!(
        close(self_card, [14., 290., 372., 60.], 0.01),
        "backface-hidden source card must anchor at y=290: {self_card:?}"
    );

    act(&mut p, "open", vec![Value::str("child")]);
    let child_card = p.rect_of(id(&p, "child"));
    assert!(
        close(child_card, [14., 285., 372., 60.], 0.01),
        "child inside backface-hidden parent must anchor at y=285: {child_card:?}"
    );
}

/// Switching the document locale between LTR (`en`) and RTL (`ar`) moves an
/// uninset `anchor()` card to the viewport's inline start even when `main`
/// explicitly authors the opposite `direction`.
#[test]
fn document_locale_direction_places_uninset_card_ignoring_main_direction() {
    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir = TempDir(
        std::env::temp_dir().join(format!("exact-anchor-rtl-locale-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(dir.0.join("strings")).unwrap();
    std::fs::write(dir.0.join("strings/en.json"), r#"{"ok":"ok"}"#).unwrap();
    std::fs::write(dir.0.join("strings/ar.json"), r#"{"ok":"حسنا"}"#).unwrap();
    std::fs::write(
        dir.0.join("app.json"),
        r#"{"name":"AnchorRtl","lang":"en","strings":{"base":"en"},"app":{"id":"test.anchor.rtl","name":"AnchorRtl"}}"#,
    )
    .unwrap();
    let source = r##"
component App
  action open
    showPopover("card", source="word")
  action rtl
    setLocale("ar")
  action ltr
    setLocale("en")
  view
    main width="100%" height="100%" direction="ltr"
      box id="word" position="absolute" left=100 top=80 width=40 height=20
      column id="card" testId="card" popover="manual" padding=0 border-width=0 top="anchor(bottom)" width=120 height=40 background-color="#ccddee"
"##;
    let entry = dir.0.join("app.contract");
    std::fs::write(&entry, source).unwrap();
    let plan = contract::compile_path_source(&entry, source)
        .unwrap()
        .encode();
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &plan,
        (),
        (400., 600.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.frame();

    act(&mut p, "open", vec![]);
    assert!(
        close(p.rect_of(id(&p, "card")), [0., 100., 120., 40.], 0.01),
        "LTR document places card at x=0: {:?}",
        p.rect_of(id(&p, "card"))
    );
    act(&mut p, "rtl", vec![]);
    assert!(
        close(p.rect_of(id(&p, "card")), [280., 100., 120., 40.], 0.01),
        "RTL document places card at x=280 even with direction=ltr on main: {:?}",
        p.rect_of(id(&p, "card"))
    );
    act(&mut p, "ltr", vec![]);
    assert!(
        close(p.rect_of(id(&p, "card")), [0., 100., 120., 40.], 0.01),
        "switching back to LTR document returns card to x=0: {:?}",
        p.rect_of(id(&p, "card"))
    );
}

/// On Android over a medium sheet, `reader_under` reports a scroller inside an
/// open painted `anchor()` card (both above `sheet.top` over the scrim and
/// overlapping the sheet body) without classifying the touch as a scrim or
/// sheet drag, while a touch on the scrim outside the card still reports none.
#[test]
fn android_sheet_reader_under_returns_scroller_inside_open_card() {
    use crate::presenter::stage::tests::{after, phone_source};
    let source = r##"
routes nav
  home "/"
    sheet "/sheet"

component App
  action follow(url: string)
    nav = go(nav, url)
  action back
    nav = back(nav)
  action openCard
    showPopover("card", source="word")
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            box height=2000 flex-shrink=0
        if e.name == "sheet"
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium large" position="absolute" inset=0 padding=16
            header
              h1 "Sheet"
            scroll testId="sheet-list" flex-grow=1
              box id="word" testId="word" width=80 height=20
              box height=1000 flex-shrink=0
      column id="card" testId="card" popover="auto" padding=0 border-width=0 left=14 right=14 bottom="anchor(top)" height=220 background-color="#ccddee"
        scroll testId="def-top" height=100 flex-shrink=0
          box height=300 flex-shrink=0
        scroll testId="def-low" height=120 flex-shrink=0
          box height=300 flex-shrink=0
"##;
    let mut p = phone_source(source);
    let scale = p.brush.scale;
    act(&mut p, "follow", vec![Value::str("/sheet")]);
    after(&mut p, 1000.);
    let sheet_top = p.top_sheet().expect("medium sheet open").1 .1;

    act(&mut p, "openCard", vec![]);
    after(&mut p, 0.);
    let def_top = id(&p, "def-top");
    let def_low = id(&p, "def-low");
    let top_rect = p.rect_of(def_top).expect("upper scroller painted");
    let low_rect = p.rect_of(def_low).expect("lower scroller painted");

    // Touch inside card scroller above `sheet.top` (in the scrim band).
    let (tx, ty) = (top_rect.0 + 40., top_rect.1 + 20.);
    assert!(
        ty < sheet_top,
        "upper card scroller must lie above sheet.top ({sheet_top}): {top_rect:?}"
    );
    let words = p.reader_under(tx * scale, ty * scale, scale);
    assert_eq!(
        words[0], 0,
        "card scroller above sheet must have no scrim/sheet claims: {words:?}"
    );
    assert_eq!(
        words[1], 1,
        "only the card scroller must be in the chain: {words:?}"
    );
    assert_eq!(
        words[3] as ViewId, def_top,
        "reader must return def-top id: {words:?}"
    );
    assert_eq!(
        p.reader_scrolled(def_top, (0., 24.), words[5] as u32),
        Some((0., 24.)),
        "reader must scroll the card definition"
    );

    // Touch inside card scroller overlapping the sheet below `sheet.top`.
    let (lx, ly) = (
        low_rect.0 + 40.,
        (sheet_top + 16.).min(low_rect.1 + low_rect.3 - 8.),
    );
    assert!(
        ly >= sheet_top && ly < low_rect.1 + low_rect.3,
        "lower card scroller must overlap sheet ({sheet_top}): {low_rect:?}"
    );
    let lower = p.reader_under(lx * scale, ly * scale, scale);
    assert_eq!(
        lower[0], 0,
        "overlapping card scroller must not claim sheet drag: {lower:?}"
    );
    assert_eq!(
        lower[1], 1,
        "overlapping card must not chain to sheet list or page: {lower:?}"
    );
    assert_eq!(
        lower[3] as ViewId, def_low,
        "reader must return def-low id: {lower:?}"
    );

    // Touch on the scrim outside the open card still reports scrim claims and zero scrollers.
    let card = p.rect_of(id(&p, "card")).expect("card painted");
    let scrim_y = (card.1 / 2.).max(10.);
    assert!(scrim_y < card.1 && scrim_y < sheet_top);
    let scrim = p.reader_under(200. * scale, scrim_y * scale, scale);
    assert_eq!(
        scrim[1], 0,
        "scrim outside card reports zero scrollers: {scrim:?}"
    );
    assert_eq!(
        scrim[0] & 3,
        3,
        "scrim outside card keeps full claims: {scrim:?}"
    );
}

/// Scrolling a multi-column `text` container horizontally translates each
/// column's fragment clip with the glyphs while keeping the paragraph's outer
/// overflow clip fixed, so scrolled-in columns stay visible and nothing leaks
/// outside the paragraph box.
#[test]
fn scrolling_multicolumn_paragraph_keeps_column_text_visible_and_anchors_card() {
    let source = r##"
component App
  action open
    showPopover("card", source="third")
  view
    main width="100%" height="100%" background-color="#ffffff"
      text id="para" testId="para" position="absolute" left=40 top=40 width=100 height=20 column-count=2 column-gap=0 column-fill="auto" overflow-x="auto" white-space="pre" font-size=16 line-height="20px" color="#ff0000"
        text "AAA\n"
        text "BBB\n"
        text "CCC" id="third" testId="third" press=open
        text "\nDDD"
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=40 background-color="#ccddee"
"##;
    let mut p = boot(source, (300., 200.), true);
    let para = id(&p, "para");
    let count_red = |pixmap: &tiny_skia::Pixmap, x0: u32, y0: u32, x1: u32, y1: u32| -> usize {
        (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| pixmap.pixel(x, y).unwrap()))
            .filter(|px| px.red() > 200 && px.green() < 80 && px.blue() < 80)
            .count()
    };
    let before = p.frame();
    let ink_before = count_red(&before, 40, 40, 140, 60);
    assert!(ink_before > 30, "unscrolled columns draw ink: {ink_before}");

    let scrolled = p
        .scroll_to(para, (50., 0.))
        .expect("multicolumn text scrolls horizontally");
    assert_eq!(scrolled.0, 50., "scrolled by one 50 px column");
    let after = p.frame();
    let ink_after = count_red(&after, 40, 40, 140, 60);
    let left_col = count_red(&after, 40, 40, 90, 60);
    let right_col = count_red(&after, 90, 40, 140, 60);
    let leaked_left = count_red(&after, 0, 40, 40, 60);
    let leaked_right = count_red(&after, 140, 40, 240, 60);
    assert!(
        ink_after > 30 && left_col > 10 && right_col > 10,
        "scrolled multicolumn text must keep visible ink in both visible columns: total={ink_after}, left={left_col}, right={right_col}"
    );
    assert_eq!(
        (leaked_left, leaked_right),
        (0, 0),
        "outer overflow clip must remain fixed at the paragraph box"
    );

    // `CCC` now draws in the right-hand column, 90..140: a tap there is its press.
    assert_eq!(
        p.hit(100., 50.),
        Some(id(&p, "third")),
        "the scrolled word takes the hit"
    );
    p.pointer_down(100., 50., 1.).unwrap();
    p.pointer_up(100., 50., 2.).unwrap();
    p.run_commands(|| ());
    p.frame();
    let card = p
        .rect_of(id(&p, "card"))
        .expect("tapping the word opens the card");
    assert!(
        (card.1 - 60.).abs() < 1.,
        "card anchors under scrolled third column word: {card:?}"
    );
}

/// A scrolled multi-column paragraph takes hits in its columns where they are
/// drawn, never in a gap between them (LLP 1077 D8), and the addressed `tap`
/// aims at a column its scroll leaves in its box.
#[test]
fn scrolled_multicolumn_paragraph_hits_its_columns_where_drawn() {
    let source = r##"
component App
  action open
    showPopover("card", source="third")
  view
    main width="100%" height="100%"
      text id="para" testId="para" position="absolute" left=40 top=40 width=100 height=20 column-count=2 column-gap=20 column-fill="auto" overflow-x="auto" white-space="pre" font-size=16 line-height="20px"
        text "AAA\nBBB\n"
        text "CCC" id="third" testId="third" press=open
        text "\nDDD"
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=40 background-color="#ccddee"
"##;
    let mut p = boot(source, (300., 200.), true);
    let para = id(&p, "para");
    // 40 px columns at 0, 60, 120 and 180 in the paragraph; scrolled by 30 they
    // draw at 10..50, 70..110 and 130..170, with gaps at 50..70 and 110..130.
    p.scroll_to(para, (30., 0.))
        .expect("multicolumn text scrolls horizontally");
    p.frame();
    assert_eq!(p.hit(75., 50.), Some(para), "the second column, scrolled");
    assert_ne!(p.hit(60., 50.), Some(para), "a scrolled gap is no column");
    assert_ne!(p.hit(115., 50.), Some(para), "a scrolled gap is no column");
    assert_eq!(
        p.hit(135., 50.),
        Some(id(&p, "third")),
        "the third column's word, scrolled in"
    );
    // The first column's centre is scrolled out of the box, past the gap.
    p.tap(para)
        .expect("the paragraph's tap lands in a column it draws");
    assert!(p.alerts.is_empty(), "a tap on `BBB` presses nothing");
    p.tap(id(&p, "third")).unwrap();
    p.run_commands(|| ());
    p.frame();
    let card = p
        .rect_of(id(&p, "card"))
        .expect("tapping the word opens the card");
    assert!(
        (card.1 - 60.).abs() < 1.,
        "card anchors under the scrolled third column's word: {card:?}"
    );
}

/// An inline run over two lines of a rotated paragraph anchors by the union of
/// its line boxes in the paragraph's own space, transformed once (Chromium 159:
/// the rotated union reaches below either rotated line's bounds).
#[test]
fn rotated_multiline_run_anchors_by_its_union_transformed_once() {
    let source = r##"
component App
  action open
    showPopover("card", source="word")
  view
    main width="100%" height="100%"
      text id="para" testId="para" position="absolute" left=100 top=270 rotate="45deg" transform-origin="0 0" font-family="monospace" font-size=16 line-height="20px" white-space="pre"
        text "MMMMMMMM\nA" id="word" testId="word"
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=40 background-color="#ccddee"
"##;
    let mut p = boot(source, (400., 600.), true);
    let (para, word) = (id(&p, "para"), id(&p, "word"));
    let lines = p.brush.inline_text[&para].local_fragments(word);
    assert_eq!(lines.len(), 2, "the run takes two lines: {lines:?}");
    // Rotated 45° about the paragraph's top-left, (100, 270), a local point
    // (x, y) lands at y' = 270 + (x - 100 + y - 270) · sin 45°.
    let lowest =
        |r: Rect4| 270. + (r.0 + r.2 - 100. + r.1 + r.3 - 270.) * std::f32::consts::FRAC_1_SQRT_2;
    let (a, b) = (lines[0].0, lines[1].0);
    let (x, y) = (a.0.min(b.0), a.1.min(b.1));
    let union = (
        x,
        y,
        (a.0 + a.2).max(b.0 + b.2) - x,
        (a.1 + a.3).max(b.1 + b.3) - y,
    );
    let each = lowest(a).max(lowest(b));
    assert!(
        lowest(union) > each + 5.,
        "the case tells the two unions apart"
    );
    act(&mut p, "open", vec![]);
    let card = p.rect_of(id(&p, "card")).expect("card painted");
    assert!(
        (card.1 - lowest(union)).abs() < 0.5,
        "card at the rotated union's bottom {}, not each line's {each}: {card:?}",
        lowest(union)
    );
}

/// A scrolled multi-column paragraph whose scroll leaves only slices of its
/// columns, none holding a column's centre, still takes the addressed `tap`
/// in the first slice it draws.
#[test]
fn scrolled_multicolumn_tap_aims_at_a_column_slice_it_draws() {
    let source = r##"
component App
  view
    main width="100%" height="100%"
      text id="para" testId="para" position="absolute" left=40 top=40 width=100 height=20 column-width=100 column-gap=20 column-fill="auto" overflow-x="auto" white-space="pre" font-size=16 line-height="20px"
        text "AAA\nBBB\nCCC"
"##;
    let mut p = boot(source, (300., 200.), true);
    let para = id(&p, "para");
    // 100 px columns at 0 and 120 in the paragraph; scrolled by 60 they draw
    // at -20..80 and 100..200, so the box shows 40..80 and 100..140 and
    // neither column's centre (30, 150).
    p.scroll_to(para, (60., 0.))
        .expect("multicolumn text scrolls horizontally");
    p.frame();
    assert_eq!(p.hit(60., 50.), Some(para), "the first column's slice");
    p.tap(para)
        .expect("the paragraph's tap lands in a column slice it draws");
}

/// A run of preserved line breaks has an empty fragment on each line it ends
/// and anchors by the last; empty fragments beside a non-empty one do not
/// count (Chromium 159 for these paragraphs: `anchor(top)` 226 and
/// `anchor(bottom)` 245 under the breaks, `anchor(bottom)` 421 under `abc`).
#[test]
fn preserved_line_breaks_anchor_by_the_last_line_they_end() {
    let source = r##"
component App
  action open(card: string, source: string)
    showPopover(card, source=source)
  view
    main width="100%" height="100%"
      text id="para" testId="para" position="absolute" left=0 top=200 white-space="pre" font-family="monospace" font-size=16 line-height="24px"
        text "\n\n" id="breaks" testId="breaks"
        text "after"
      text id="other" testId="other" position="absolute" left=0 top=400 white-space="pre" font-family="monospace" font-size=16 line-height="24px"
        text "abc\n\n" id="word" testId="word"
        text "after"
      column id="below" testId="below" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=40 background-color="#ccddee"
      column id="level" testId="level" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(top)" height=40 background-color="#ccddee"
      column id="under" testId="under" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=40 background-color="#ccddee"
"##;
    let mut p = boot(source, (400., 600.), true);
    let open = |p: &mut Presenter<()>, card: &str, source: &str| {
        act(p, "open", vec![Value::str(card), Value::str(source)]);
        p.rect_of(id(p, card)).expect("card painted").1
    };
    let (para, breaks) = (id(&p, "para"), id(&p, "breaks"));
    let lines: Vec<Rect4> = (p.brush.inline_text[&para].local_fragments(breaks))
        .into_iter()
        .map(|(r, _)| r)
        .collect();
    assert_eq!(lines.len(), 2, "one fragment per line it ends: {lines:?}");
    assert!(lines.iter().all(|r| r.0 == 0. && r.2 == 0.), "{lines:?}");
    assert!(
        lines[1].1 > 224.,
        "the second on the second line: {lines:?}"
    );
    assert_eq!(
        open(&mut p, "level", "breaks"),
        lines[1].1,
        "the last, not the first or the union"
    );
    assert_eq!(open(&mut p, "below", "breaks"), lines[1].1 + lines[1].3);

    let (other, word) = (id(&p, "other"), id(&p, "word"));
    let lines = p.brush.inline_text[&other].local_fragments(word);
    assert_eq!(lines.len(), 2, "`abc`, then the second break: {lines:?}");
    let first = lines[0].0;
    assert!(
        first.2 > 0. && first.1 + first.3 < 424.,
        "`abc` on the first line: {lines:?}"
    );
    assert_eq!(
        open(&mut p, "under", "word"),
        first.1 + first.3,
        "only `abc` counts"
    );
}

/// A line break that ends a paragraph has its fragment after the last line's
/// text, and an empty line's fragment sits where alignment puts the line, as
/// an empty run's does (Chromium 159: `word` then a final `\n` anchors at the
/// first line's bottom; in a centred 200 px paragraph the breaks' fragments
/// are at x 100, so rotated 30° about its top-left their bottom lands 50 px
/// lower than at x 0).
#[test]
fn a_final_line_break_and_empty_aligned_lines_anchor_where_drawn() {
    let source = r##"
component App
  action open(card: string, source: string)
    showPopover(card, source=source)
  view
    main width="100%" height="100%"
      text id="last" testId="last" position="absolute" left=0 top=100 white-space="pre" font-family="monospace" font-size=16 line-height="24px"
        text "word"
        text "\n" id="final" testId="final"
      text id="turned" testId="turned" position="absolute" left=0 top=200 width=200 text-align="center" rotate="30deg" transform-origin="0 0" white-space="pre" font-family="monospace" font-size=16 line-height="24px"
        text "\n\n" id="breaks" testId="breaks"
        text "after"
      text id="middle" testId="middle" position="absolute" left=0 top=400 width=200 text-align="center" white-space="pre" font-family="monospace" font-size=16 line-height="24px"
        text "a\n"
        text "" id="empty" testId="empty"
        text "\nb"
      column id="below" testId="below" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=40 background-color="#ccddee"
      column id="under" testId="under" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=40 background-color="#ccddee"
"##;
    let mut p = boot(source, (400., 600.), true);
    let open = |p: &mut Presenter<()>, card: &str, source: &str| {
        act(p, "open", vec![Value::str(card), Value::str(source)]);
        p.rect_of(id(p, card)).expect("card painted").1
    };
    let fragments = |p: &Presenter<()>, para: &str, run: &str| -> Vec<Rect4> {
        (p.brush.inline_text[&id(p, para)].local_fragments(id(p, run)))
            .into_iter()
            .map(|(r, _)| r)
            .collect()
    };

    let last = fragments(&p, "last", "final");
    assert_eq!(last.len(), 1, "one fragment, on the first line: {last:?}");
    assert!(
        last[0].0 > 0. && last[0].2 == 0. && last[0].1 < 124.,
        "{last:?}"
    );
    assert_eq!(open(&mut p, "below", "final"), last[0].1 + last[0].3);

    let lines = fragments(&p, "turned", "breaks");
    assert_eq!(lines.len(), 2, "one fragment per line it ends: {lines:?}");
    assert!(lines.iter().all(|r| r.0 == 100. && r.2 == 0.), "{lines:?}");
    // Rotated 30° about (0, 200), a local point (x, y) lands at
    // y' = 200 + x · sin 30° + (y − 200) · cos 30°.
    let bottom = lines[1].1 + lines[1].3;
    let want = 200. + 100. * 0.5 + (bottom - 200.) * 3f32.sqrt() / 2.;
    let card = open(&mut p, "under", "breaks");
    assert!((card - want).abs() < 0.5, "card at {want}: {card}");

    let empty = fragments(&p, "middle", "empty");
    assert_eq!(empty.len(), 1, "{empty:?}");
    assert!(
        empty[0].0 == 100. && empty[0].1 > 418.,
        "the empty line's middle: {empty:?}"
    );
}

/// A menu-shaped popover (bare button rows or `role="menu"`) with a literal
/// `anchor()` inset opens through `alert_present` on desktop overlays and
/// Android's windowed presenter, honoring `anchor()` placement and button
/// presses (#3150).
#[test]
fn menu_shaped_popover_honors_literal_anchor_inset() {
    let source = r#"
component App
  state picked = 0
  action openBare
    showPopover("bare-menu", source="anchor-btn")
  action openRole
    showPopover("role-menu", source="anchor-btn")
  action choose
    picked = picked + 1
    hidePopover("role-menu")
  action closeBare
    hidePopover("bare-menu")
  view
    main height="100%"
      button "Trigger" id="anchor-btn" testId="anchor-btn" position="absolute" left=24 top=40 width=120 height=20
      column id="bare-menu" testId="bare-menu" popover="auto" left=14 top="anchor(bottom)" padding=0 border-width=0
        button "Rename" press=closeBare
      column id="role-menu" testId="role-menu" role="menu" popover="auto" left=14 top="anchor(bottom)" padding=0 border-width=0
        button "Copy" testId="menu-copy" press=choose
"#;
    // Desktop overlays (`serve_overlays`): both bare button-row and `role="menu"` popovers anchor at y=60.
    let mut desktop = boot(source, (400., 600.), true);
    for (open, name) in [("openBare", "bare-menu"), ("openRole", "role-menu")] {
        act(&mut desktop, open, vec![]);
        assert_eq!(desktop.alerts.len(), 1, "{name} opens in alert_present");
        assert!(
            !desktop.surface_open(),
            "{name} does not open as shell menu"
        );
        assert_eq!(desktop.alerts[0].anchor_flip, Some(false));
        let rect = desktop.rect_of(id(&desktop, name)).expect("menu rect");
        assert!(
            (rect.0 - 14.).abs() <= 0.01 && (rect.1 - 60.).abs() <= 0.5,
            "{name}: {rect:?}"
        );
    }
    let btn = desktop.rect_of(id(&desktop, "menu-copy")).unwrap();
    desktop.pointer_down(btn.0 + 4., btn.1 + 4., 1.).unwrap();
    desktop.pointer_up(btn.0 + 4., btn.1 + 4., 2.).unwrap();
    desktop.run_commands(|| ());
    desktop.frame();
    assert_eq!(
        desktop.host.runner().slot("picked"),
        Some(&Value::Number(1.))
    );
    assert!(desktop.alerts.is_empty());

    // Android windowed presenter (`serve_windows`, no `serve_overlays`).
    let mut windowed = boot(source, (400., 600.), false);
    windowed.serve_windows(Box::new(BlankSurface));
    windowed.frame();
    act(&mut windowed, "openRole", vec![]);
    assert_eq!(windowed.alerts.len(), 1);
    assert!(!windowed.surface_open());
    let rect = windowed
        .rect_of(id(&windowed, "role-menu"))
        .expect("windowed anchored menu");
    assert!(
        (rect.0 - 14.).abs() <= 0.01 && (rect.1 - 60.).abs() <= 0.5,
        "{rect:?}"
    );
}
