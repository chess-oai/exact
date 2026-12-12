//! A popover card's literal block `anchor()` inset on the desktop presenter
//! (LLP 1021 D2, #3150): only its `y` follows its source.
use super::*;
use crate::presenter::control::range_tests::in_neutral_child;
use exact_runner::Value;
use serde::Deserialize;
use std::collections::HashMap;

const TABLE: &str = include_str!("../../../web/tests/fixtures/popover-anchor-inset.json");

/// `[name, sourceY, cardAttrs, sourceAttrs, scrollY, viewportH, openRect, afterRect]`,
/// the rectangles Chromium gives the card.
#[derive(Deserialize)]
struct Case(String, f32, String, String, f32, f32, [f32; 4], [f32; 4]);

/// A case outside the form, which opens where `origin/main` opens it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutsideForm {
    name: String,
    reason: String,
    queue: String,
    open_rect: [f32; 4],
    after_rect: [f32; 4],
}

/// `[scrollY, viewportH, openRect, afterRect]` of a card with no anchor row,
/// as `origin/main` places it.
#[derive(Deserialize)]
struct Unanchored(f32, f32, [f32; 4], [f32; 4]);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Table {
    cases: Vec<Case>,
    outside_form: Vec<OutsideForm>,
    unanchored: Vec<Unanchored>,
}

struct BlankSurface;
impl top::SurfacePainter for BlankSurface {
    fn record(
        &mut self,
        _size: (f32, f32),
        _scale: f32,
        _paint: &mut dyn FnMut(&mut dyn crate::paint::Backend),
    ) -> Vec<u32> {
        Vec::new()
    }
}

fn boot(source: &str, size: (f32, f32), overlays: bool) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        size,
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    if overlays {
        p.serve_overlays();
    }
    p.frame();
    p
}

fn id(p: &Presenter<()>, name: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

fn act(p: &mut Presenter<()>, action: &str, args: Vec<Value>) {
    let receipt = p.host.runner_mut().act(action, args).unwrap();
    let at_ms = p.host.now();
    let timed = exact_runner::Timed { at_ms, receipt };
    assert_eq!(p.host.commit(&[timed], None), None);
    assert_eq!(p.after_commit(), None);
    p.run_commands(|| ());
    p.frame();
}

fn close(actual: Option<Rect4>, expected: [f32; 4], tolerance: f32) -> bool {
    actual.is_some_and(|r| {
        [r.0, r.1, r.2, r.3]
            .iter()
            .zip(expected)
            .all(|(a, e)| (a - e).abs() <= tolerance)
    })
}

/// The rectangles of `card-{n}` on opening by `action` in a 400 × 600
/// viewport at the top of the page, and after scrolling to `scroll_y` and
/// resizing to `viewport_h`.
fn open_rects(
    p: &mut Presenter<()>,
    action: &str,
    n: &str,
    (scroll_y, viewport_h): (f32, f32),
) -> [Option<Rect4>; 2] {
    let page = id(p, "page");
    assert_eq!(p.resize(400., 600.), None);
    p.scroll_to(page, (0., 0.));
    p.frame();
    act(p, action, vec![Value::str(n)]);
    let card = id(p, &format!("card-{n}"));
    let open = p.rect_of(card);
    if scroll_y != 0. {
        assert_eq!(p.scroll_to(page, (0., scroll_y)), Some((0., scroll_y)));
    }
    assert_eq!(p.resize(400., viewport_h), None);
    p.frame();
    let after = p.rect_of(card);
    act(p, "close", vec![Value::str(n)]);
    [open, after]
}

/// A case in the form matches Chromium on all four rectangle components
/// (within 0.5 px), with the inline `x` and stretched width preserved between
/// `left` and `right`. Cases with declared painted differences (`outsideForm`)
/// and a card with no anchor row match their recorded painted rectangles.
#[test]
fn placement_table_matches_chromium() {
    if !in_neutral_child() {
        return;
    }
    let table: Table = serde_json::from_str(TABLE).unwrap();
    let outside: HashMap<&str, &OutsideForm> = table
        .outside_form
        .iter()
        .map(|o| (o.name.as_str(), o))
        .collect();
    assert_eq!(
        outside.len(),
        table.outside_form.len(),
        "a case is outside twice"
    );
    for o in &table.outside_form {
        assert!(!o.reason.is_empty() && !o.queue.is_empty(), "{}", o.name);
        assert!(table.cases.iter().any(|c| c.0 == o.name), "{}", o.name);
    }
    let mut page = String::from(
        "component App
  action open(n: string)
    showPopover(`card-${n}`, source=`source-${n}`)
  action openBare(n: string)
    showPopover(`card-${n}`)
  action close(n: string)
    hidePopover(`card-${n}`)
  view
    main height=\"100%\"
      scroll testId=\"page\" position=\"absolute\" inset=0
        box height=1200
        column id=\"card-plain\" testId=\"card-plain\" popover=\"manual\" padding=0 border-width=0 left=14 right=14 height=80
",
    );
    for (n, Case(_, y, card, source, ..)) in table.cases.iter().enumerate() {
        page.push_str(&format!(
            "        box position=\"absolute\" left=100 top={y} width=40 height=20 {source}
          box id=\"source-{n}\" testId=\"source-{n}\" width=40 height=20
        column id=\"card-{n}\" testId=\"card-{n}\" popover=\"manual\" padding=0 border-width=0 {card}
"
        ));
    }
    let mut p = boot(&page, (400., 600.), true);
    let mut failures = Vec::new();
    for (n, Case(name, _, _, _, scroll_y, viewport_h, open, after)) in
        table.cases.iter().enumerate()
    {
        let (n, states) = (n.to_string(), (*scroll_y, *viewport_h));
        let got = open_rects(&mut p, "open", &n, states);
        let ok = match outside.get(name.as_str()) {
            Some(o) => close(got[0], o.open_rect, 0.01) && close(got[1], o.after_rect, 0.01),
            None => close(got[0], *open, 0.5) && close(got[1], *after, 0.5),
        };
        if !ok {
            failures.push(format!("{name}: got {got:?}, Chromium {open:?} {after:?}"));
        }
    }
    for Unanchored(scroll_y, viewport_h, open, after) in &table.unanchored {
        let got = open_rects(&mut p, "openBare", "plain", (*scroll_y, *viewport_h));
        if !(close(got[0], *open, 0.01) && close(got[1], *after, 0.01)) {
            failures.push(format!("unanchored {scroll_y} {viewport_h}: got {got:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    inset_point_recomputes_after_pointer_cancel();
    source_without_a_box_leaves_the_inset_auto();
}

const SOURCES: &str = r#"
      box id="s-top" testId="s-top" position="absolute" left=100 top=40 width=40 height=20
      box id="s-mid" testId="s-mid" position="absolute" left=100 top=340 width=40 height=20
      box id="s-bot" testId="s-bot" position="absolute" left=100 top=540 width=40 height=20
"#;

/// On the desktop presenter with overlays served, as Linux and Windows open
/// it, a card sits below its source, above it where only that side fits, and
/// on the side it last fit on after a resize; `frame()` reads it there.
#[test]
fn card_takes_the_side_of_its_source_that_fits() {
    let source = format!(
        r#"
component App
  state rect = []
  action open(src: string)
    showPopover("card", source=src)
  action measure
    rect = [frame("card").x, frame("card").y, frame("card").width, frame("card").height]
  action close
    hidePopover("card")
  action openTenth
    showPopover("tenth", source="s-mid")
  action openRem
    showPopover("rem-card", source="s-rem")
  view
    main height="100%"{SOURCES}      box id="s-rem" position="absolute" left=100 top=260 width=40 height=20
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=14 right=14 width=372 top="anchor(bottom)" height=80 position-try-fallbacks="flip-block"
        text "Card"
      column id="tenth" testId="tenth" popover="manual" padding=0 border-width=0 left=14 width=372 top="anchor(bottom)" height="10vh"
        text "Card"
      column id="rem-card" testId="rem-card" popover="manual" padding=0 border-width=0 left=14 width=372 top="anchor(bottom)" height="2.1rem"
        text "Card"
"#
    );
    let mut p = boot(&source, (400., 600.), true);
    let card = id(&p, "card");
    act(&mut p, "open", vec![Value::str("s-top")]);
    assert!(close(p.rect_of(card), [14., 60., 372., 80.], 0.01));
    act(&mut p, "measure", vec![]);
    let read = [14., 60., 372., 80.].map(Value::Number).to_vec();
    assert_eq!(p.host.runner().slot("rect"), Some(&Value::list(read)));
    act(&mut p, "close", vec![]);
    act(&mut p, "open", vec![Value::str("s-bot")]);
    assert!(close(p.rect_of(card), [14., 460., 372., 80.], 0.01));
    act(&mut p, "close", vec![]);
    act(&mut p, "open", vec![Value::str("s-mid")]);
    for (height, y) in [(600., 360.), (400., 260.), (600., 260.)] {
        assert_eq!(p.resize(400., height), None);
        p.frame();
        let got = p.rect_of(card);
        assert!(close(got, [14., y, 372., 80.], 0.01), "{height}: {got:?}");
    }
    act(&mut p, "close", vec![]);
    // The form is decided at open: a height that turns fractional stays anchored.
    act(&mut p, "openTenth", vec![]);
    let tenth = id(&p, "tenth");
    for (height, want) in [(600., 60.), (605., 60.5)] {
        assert_eq!(p.resize(400., height), None);
        p.frame();
        let got = p.rect_of(tenth);
        assert!(
            close(got, [14., 360., 372., want], 0.01),
            "{height}: {got:?}"
        );
    }
    // `height="2.1rem"` resolves to 33.6 px at 16 px root font, not a fractional px literal.
    assert_eq!(p.resize(400., 600.), None);
    p.frame();
    act(&mut p, "openRem", vec![]);
    let rem_got = p.rect_of(id(&p, "rem-card"));
    assert!(close(rem_got, [14., 280., 372., 33.6], 0.05), "{rem_got:?}");
}

/// Outside the form a card opens as before: at a pointer point, as a menu when
/// `position-area` governs it, and on a presenter with neither overlays nor
/// windows; an inline-run source is in the form and anchors to its fragment bounds.
#[test]
fn outside_the_form_a_card_opens_as_before() {
    let source = format!(
        r#"
component App
  action open(src: string)
    showPopover("card", source=src)
  action close
    hidePopover("card")
  action openMenu
    showPopover("menu", source="s-top")
  action closeMenu
    hidePopover("menu")
  view
    main height="100%"{SOURCES}      text position="absolute" left=24 top=140 font-size=20
        text "Slowing" id="s-inline" testId="s-inline"
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=14 right=14 width=372 top="anchor(bottom)" height=80 position-try-fallbacks="flip-block"
        text "Card"
      column id="menu" testId="menu" popover="auto" position-area="bottom span-right"
        button "Copy" press=closeMenu
"#
    );
    let mut p = boot(&source, (400., 600.), true);
    let card = id(&p, "card");
    let key = p.host.kernel().node(card).unwrap().key;
    act(&mut p, "openMenu", vec![]);
    assert!(p.alerts.is_empty() && p.surface_open());
    act(&mut p, "closeMenu", vec![]);
    // An inline-run source opens and anchors below its fragment bounds.
    let inline_rect = p.inline_box(id(&p, "s-inline")).unwrap().rect;
    act(&mut p, "open", vec![Value::str("s-inline")]);
    assert_eq!(p.alerts.len(), 1);
    assert_eq!(p.alerts[0].anchor_flip, Some(false));
    assert!(close(
        p.rect_of(card),
        [14., inline_rect.1 + inline_rect.3, 372., 80.],
        0.5
    ));
    act(&mut p, "close", vec![]);
    let top = id(&p, "s-top");
    assert!(p.present(
        Some(key),
        "card",
        Some(top),
        Some((20., 150.)),
        super::top::SurfaceOpen::Popover,
        0.,
    ));
    p.frame();
    assert_eq!(p.alerts[0].anchor_flip, None);
    assert!(close(p.rect_of(card), [20., 150., 372., 80.], 0.01));
    act(&mut p, "close", vec![]);
    let mut android = boot(&source, (400., 600.), false);
    act(&mut android, "open", vec![Value::str("s-top")]);
    assert!(android.alerts.is_empty() && !android.surface_open());
}

/// The source's box for an ordinary popover is read before a synchronous
/// `pointercancel` handler runs, while authored `left`/`top` insets recompute
/// from computed style while open (matching CSS and Chromium). An anchored card
/// reads its source again at each layout, so a source that handler shows
/// anchors it, on an attached display too. An open card lays out nothing on a
/// frame where nothing changed.
#[test]
fn pointer_cancel_runs_before_an_anchored_card_reads_its_source() {
    inset_point_recomputes_after_pointer_cancel();
    let source = |shown: bool, card: &str| {
        format!(
            r#"
component App
  state shown = {shown}
  action open
    showPopover("card", source="src")
  action toggle
    shown = !shown
  view
    main height="100%"
      box testId="trigger" position="absolute" left=100 top=40 width=60 height=30 pointerdown=open pointercancel=toggle
      box id="src" position="absolute" left=100 top=260 width=40 height=20 display=(shown ? "block" : "none")
      column id="card" testId="card" popover="manual" padding=0 border-width=0 {card}
        text "Card"
"#
        )
    };
    let anchored = "left=14 right=14 width=372 top=\"anchor(bottom)\" height=80";
    let area = "position-area=\"bottom span-right\" width=80 height=80";
    for (shown, card, want, attached) in [
        (false, anchored, [14., 280., 372., 80.], false),
        (false, anchored, [14., 280., 372., 80.], true),
        (true, area, [100., 280., 80., 80.], false),
    ] {
        let mut p = boot(&source(shown, card), (400., 600.), true);
        let paint = |p: &mut Presenter<()>| {
            if attached {
                let frame = p.display_frame().unwrap();
                assert!(p.display_complete(&frame));
            } else {
                p.frame();
            }
        };
        paint(&mut p);
        p.pointer_down(120., 50., 1.).unwrap();
        p.run_commands(|| ());
        let mut frames = 0;
        while p.dirty() {
            paint(&mut p);
            frames += 1;
            assert!(frames <= 2, "{card} {attached}: stuck dirty");
        }
        assert_eq!(frames, 1, "{card} {attached}");
        assert!(!p.dirty(), "{card} {attached}");
        let got = p.rect_of(id(&p, "card"));
        assert!(close(got, want, 0.01), "{card} {attached}: {got:?}");
        let stamp = p.host.kernel().layout_stamp();
        paint(&mut p);
        paint(&mut p);
        assert_eq!(p.host.kernel().layout_stamp(), stamp, "{card} {attached}");
    }
}

fn inset_point_recomputes_after_pointer_cancel() {
    let source = r#"
component App
  state x = 14
  action open
    showPopover("card", source="trigger")
  action move
    x = 90
  view
    main height="100%"
      box id="trigger" position="absolute" left=100 top=40 width=60 height=30 pointerdown=open pointercancel=move
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=x width=80 height=40
        text "Plain"
"#;
    let mut p = boot(source, (400., 600.), true);
    p.pointer_down(120., 50., 1.).unwrap();
    p.run_commands(|| ());
    p.frame();
    let got = p.rect_of(id(&p, "card"));
    assert!(got.is_some_and(|r| r.0 == 90.), "{got:?}");
}

/// Under `flip-block` a card flips only where its margin box fits between
/// its inline insets (CSS Anchor Positioning §5): an `auto` margin between
/// two insets takes the difference, and f32 rounding is no overflow.
#[test]
fn a_card_flips_only_within_its_inline_insets() {
    let cards = [
        ("left=380 width=80", "s-bot", 560.),
        ("width=80", "s-mid", 360.),
        ("right=14 width=80", "s-bot", 460.),
        ("left=14 right=14 width=380", "s-bot", 560.),
        ("left=14 right=14 min-width=380", "s-bot", 560.),
        ("left=14 right=50 width=360", "s-bot", 560.),
        ("left=-10 right=14", "s-bot", 460.),
        (
            "left=14 right=14 margin=\"0 0.2rem\" width=365.6",
            "s-bot",
            460.,
        ),
        (
            "left=14 right=14 width=380 margin-left=\"auto\" margin-right=\"auto\"",
            "s-bot",
            460.,
        ),
        (
            "left=14 right=14 width=380 margin-left=\"auto\"",
            "s-bot",
            460.,
        ),
        (
            "left=14 right=14 width=380 margin-right=\"auto\"",
            "s-bot",
            460.,
        ),
        (
            "left=300 right=200 width=100 margin-left=\"auto\" margin-right=\"auto\"",
            "s-bot",
            560.,
        ),
    ];
    let mut source = format!(
        r#"
component App
  action open(n: string, src: string)
    showPopover(`card-${{n}}`, source=src)
  action close(n: string)
    hidePopover(`card-${{n}}`)
  view
    main height="100%"{SOURCES}"#
    );
    for (n, (attrs, ..)) in cards.iter().enumerate() {
        source.push_str(&format!(
            "      column id=\"card-{n}\" testId=\"card-{n}\" popover=\"manual\" padding=0 border-width=0 {attrs} top=\"anchor(bottom)\" height=80 position-try-fallbacks=\"flip-block\"\n        text \"Card\"\n"
        ));
    }
    let mut p = boot(&source, (400., 600.), true);
    for (n, (attrs, src, y)) in cards.iter().enumerate() {
        let n = n.to_string();
        act(&mut p, "open", vec![Value::str(&n), Value::str(src)]);
        let got = p.rect_of(id(&p, &format!("card-{n}")));
        assert!(got.is_some_and(|r| r.1 == *y), "{attrs}: {got:?}");
        // `x` follows CSS 2.1 §10.3.7 viewport insets without clamping into the viewport.
        assert!(n != "0" || got.is_some_and(|r| r.0 == 380.), "{got:?}");
        assert!(n != "1" || got.is_some_and(|r| r.0 == 0.), "{got:?}");
        assert!(n != "2" || got.is_some_and(|r| r.0 == 306.), "{got:?}");
        act(&mut p, "close", vec![Value::str(&n)]);
    }
    source_without_a_box_leaves_the_inset_auto();
}

/// While a source that has had a box has none, a card's inset is `auto`, as
/// CSS takes an invalid `anchor()`: it sits at the viewport's top, past the
/// margin of the side it last took, keeps the `x` the source's last box gave
/// it, and follows the source again when it returns.
fn source_without_a_box_leaves_the_inset_auto() {
    let source = r#"
component App
  state shown = true
  state at = 270
  action open
    showPopover("card", source="src")
  action close
    hidePopover("card")
  action openNarrow
    showPopover("narrow", source="src")
  action hide
    shown = false
  action show(y: number)
    at = y
    shown = true
  view
    main height="100%"
      box id="src" position="absolute" left=100 top=at width=40 height=20 display=(shown ? "block" : "none")
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=14 width=372 top="anchor(bottom)" margin-top=10 height=80 position-try-fallbacks="flip-block"
        text "Card"
      column id="narrow" testId="narrow" popover="manual" padding=0 border-width=0 width=80 top="anchor(bottom)" height=40
        text "Card"
"#;
    let mut p = boot(source, (400., 600.), true);
    let card = id(&p, "card");
    let y = |p: &mut Presenter<()>| p.rect_of(card).map(|r| r.1);
    act(&mut p, "open", vec![]);
    assert_eq!(y(&mut p), Some(300.));
    act(&mut p, "hide", vec![]);
    assert_eq!(y(&mut p), Some(10.));
    act(&mut p, "show", vec![Value::Number(270.)]);
    assert_eq!(y(&mut p), Some(300.));
    act(&mut p, "close", vec![]);
    // Flipped above a source near the bottom, the margin is below the card.
    act(&mut p, "show", vec![Value::Number(515.)]);
    act(&mut p, "open", vec![]);
    assert_eq!(y(&mut p), Some(425.));
    act(&mut p, "hide", vec![]);
    assert_eq!(y(&mut p), Some(0.));
    act(&mut p, "show", vec![Value::Number(340.)]);
    assert_eq!(y(&mut p), Some(250.));
    act(&mut p, "close", vec![]);
    // A card that writes neither `left` nor `right` sits at `x=0` (margin-left=0).
    act(&mut p, "show", vec![Value::Number(270.)]);
    act(&mut p, "openNarrow", vec![]);
    let narrow = id(&p, "narrow");
    let opened = p.rect_of(narrow);
    assert!(
        opened.is_some_and(|r| r.0 == 0. && r.1 == 290.),
        "{opened:?}"
    );
    act(&mut p, "hide", vec![]);
    let hidden = p.rect_of(narrow);
    assert!(hidden.is_some_and(|r| r.0 == 0. && r.1 == 0.), "{hidden:?}");
}

/// On an attached display each card that follows its source reads it in a
/// geometry frame of the submission; the other cards wait for the pass that
/// asked for it, so a submission paints once more per such card, not once
/// per ordering of them.
#[test]
fn cards_read_their_sources_once_per_submission() {
    let mut source = String::from(
        "
component App
  action open(n: string)
    showPopover(`card-${n}`, source=`src-${n}`)
  view
    main height=\"100%\"
",
    );
    let cards = 6;
    for n in 0..cards {
        let place = ["position-area=\"bottom\"", "left=14 top=\"anchor(bottom)\""][n % 2];
        source.push_str(&format!(
            "      box id=\"src-{n}\" position=\"absolute\" left={} top=100 width=40 height=20
      column id=\"card-{n}\" testId=\"card-{n}\" popover=\"manual\" {place} width=80 height=40
        text \"Card\"
",
            20 + n * 50
        ));
    }
    let mut p = boot(&source, (400., 600.), true);
    let paints = |p: &mut Presenter<()>| {
        let serial = p.boxes_serial;
        let frame = p.display_frame().unwrap();
        assert!(p.display_complete(&frame));
        p.boxes_serial - serial
    };
    paints(&mut p);
    let unchanged = paints(&mut p);
    for n in 0..cards {
        act(&mut p, "open", vec![Value::str(&n.to_string())]);
        paints(&mut p);
    }
    assert_eq!(paints(&mut p), unchanged + cards as u64);
    for n in 0..cards {
        let got = p.rect_of(id(&p, &format!("card-{n}")));
        assert!(got.is_some_and(|r| r.1 == 120.), "card-{n}: {got:?}");
    }
}

/// Tapping an inline word opens the reader card at full viewport width minus
/// its inline insets (`left=14 right=14` -> `372` px in a `400` px viewport)
/// and anchors its top to the word's fragment bounds, on headless and attached
/// displays alike; wrapping prose inside the card measures height at 372 px
/// before choosing `flip-block`.
#[test]
fn reader_card_anchors_to_tapped_inline_word_at_full_inset_width() {
    let source = r##"
component App
  state picked = ""
  state wordRect = []
  action define(word: string)
    picked = word
    let f = frame(`w-${word}`)
    wordRect = [f.x, f.y, f.width, f.height]
    showPopover("card", source=`w-${word}`)
  action close
    hidePopover("card")
  action openHidden
    showPopover("card", source="w-hidden")
  action openNone
    showPopover("card", source="w-none")
  action openWrap
    showPopover("wrap-card", source="w-bottom")
  view
    main viewport-fit="cover" width="100%" height="100%"
      column padding="80px 24px" gap=20
        text width=300 font-size=20 line-height=2
          for w, n in ["Slowing", "down", "can"] key=w
            if n > 0
              text " "
            text w id=`w-${w}` testId=`w-${w}` press=define(w)
        text width=300 font-size=20 line-height=2
          text "Hidden" id="w-hidden" visibility="hidden"
          text "Gone" id="w-none" display="none"
        text position="absolute" left=24 top=500 width=300 font-size=20 line-height=1.5
          text "Bottom" id="w-bottom"
        column id="card" testId="card" popover="auto" left=14 right=14 top="anchor(bottom)" position-try-fallbacks="flip-block" padding=16 background-color="#ccddee"
          text picked
        column id="wrap-card" testId="wrap-card" popover="manual" left=14 right=14 top="anchor(bottom)" position-try-fallbacks="flip-block" padding=16 background-color="#ccddee"
          text "A long definition sentence that stays two lines at 372px width rather than collapsing into a narrow tall column." font-size=16 line-height=1.25
"##;
    for attached in [false, true] {
        let mut p = boot(source, (400., 600.), true);
        let paint = |p: &mut Presenter<()>| {
            if attached {
                let frame = p.display_frame().unwrap();
                assert!(p.display_complete(&frame));
            } else {
                p.frame();
            }
        };
        paint(&mut p);

        // Tap "Slowing" through its inline fragment bounds.
        let word = id(&p, "w-Slowing");
        let wbox = p.inline_box(word).expect("inline word box");
        let (cx, cy) = wbox.center();
        p.pointer_down(cx, cy, 1.).unwrap();
        p.pointer_up(cx, cy, 2.).unwrap();
        p.run_commands(|| ());
        paint(&mut p);

        assert_eq!(
            p.host.runner().slot("picked"),
            Some(&Value::str("Slowing")),
            "tap ran define ({attached})"
        );
        let card = id(&p, "card");
        assert!(
            !p.alerts.is_empty(),
            "card must open from inline run ({attached})"
        );
        let got = p.rect_of(card).expect("card painted");
        assert!(
            (got.0 - 14.).abs() <= 0.01 && (got.2 - 372.).abs() <= 0.5,
            "reader card width must stretch to 372px ({attached}): {got:?}"
        );
        let word_bottom = wbox.rect.1 + wbox.rect.3;
        assert!(
            (got.1 - word_bottom).abs() <= 0.5,
            "reader card y must sit at Slowing's fragment bottom {word_bottom} ({attached}): {got:?}"
        );

        // Close and check visibility="hidden" inline run still anchors while display="none" does not.
        act(&mut p, "close", vec![]);
        paint(&mut p);
        act(&mut p, "openHidden", vec![]);
        paint(&mut p);
        let hidden_got = p.rect_of(card).expect("hidden inline card");
        assert!(
            hidden_got.1 > 100. && (hidden_got.2 - 372.).abs() <= 0.5,
            "visibility=hidden inline run must still anchor ({attached}): {hidden_got:?}"
        );
        act(&mut p, "close", vec![]);
        paint(&mut p);
        act(&mut p, "openNone", vec![]);
        paint(&mut p);
        let none_got = p.rect_of(card).expect("display=none inline card");
        assert!(
            none_got.1.abs() <= 0.01,
            "display=none inline run must stay unanchored ({attached}): {none_got:?}"
        );
        act(&mut p, "close", vec![]);
        paint(&mut p);

        // Auto-width wrapping card at 372px flips cleanly above w-bottom (top=500).
        act(&mut p, "openWrap", vec![]);
        paint(&mut p);
        let wrap_got = p.rect_of(id(&p, "wrap-card")).expect("wrap card");
        assert!(
            (wrap_got.0 - 14.).abs() <= 0.01 && (wrap_got.2 - 372.).abs() <= 0.5,
            "wrap card width ({attached}): {wrap_got:?}"
        );
        assert!(
            wrap_got.1 + wrap_got.3 <= 505. && wrap_got.1 > 350.,
            "wrap card should flip above w-bottom ({attached}): {wrap_got:?}"
        );
    }
}

/// A card with a fractional pixel `height` (`height=60.5`) anchors and flips
/// using its measured height rather than falling back to `y=0`.
#[test]
fn fractional_height_card_anchors_and_flips_using_measured_height() {
    let source = r#"
component App
  action openMid
    showPopover("mid", source="s-mid")
  action openBot
    showPopover("bot", source="s-bot")
  view
    main height="100%"
      box id="s-mid" position="absolute" left=100 top=220 width=40 height=20
      box id="s-bot" position="absolute" left=100 top=530 width=40 height=20
      column id="mid" testId="mid" popover="manual" padding=0 border-width=0 margin=0 left=14 right=14 top="anchor(bottom)" height=60.5
        text "Half"
      column id="bot" testId="bot" popover="manual" padding=0 border-width=0 margin=0 left=14 right=14 top="anchor(bottom)" height=60.5 position-try-fallbacks="flip-block"
        text "HalfFlip"
"#;
    let mut p = boot(source, (400., 600.), true);
    act(&mut p, "openMid", vec![]);
    let mid = p.rect_of(id(&p, "mid"));
    assert!(
        close(mid, [14., 240., 372., 60.5], 0.01),
        "fractional height mid: {mid:?}"
    );
    act(&mut p, "openBot", vec![]);
    let bot = p.rect_of(id(&p, "bot"));
    assert!(
        close(bot, [14., 469.5, 372., 60.5], 0.01),
        "fractional height flip: {bot:?}"
    );
}

/// A card with a plain opposite block inset (`top="anchor(bottom)" bottom=14`)
/// stretches between the resolved anchor edge and the plain inset, updates its
/// height on scroll, reflects `align-self` on `flip-block`, resolves percentage
/// sizes against the viewport height, and lets `align-self="stretch"` beat
/// `aspect-ratio`.
#[test]
fn both_block_insets_stretch_reflect_align_and_beat_aspect_ratio() {
    let source = r#"
component App
  action open(name: string, src: string)
    showPopover(name, source=src)
  action close(name: string)
    hidePopover(name)
  view
    main height="100%"
      scroll testId="page" position="absolute" inset=0
        box height=1200
        box id="s-mid" position="absolute" left=100 top=270 width=40 height=20
        box id="s-low" position="absolute" left=100 top=550 width=40 height=20
        box id="s-hi" position="absolute" left=100 top=100 width=40 height=20
        box id="s-half" position="absolute" left=100 top=420 width=40 height=20
        column id="stretch" testId="stretch" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" bottom=14
          box height=10
        column id="align-flip" testId="align-flip" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" bottom=14 height=80 align-self="start" position-try-fallbacks="flip-block"
          text "Card"
        column id="ratio-stretch" testId="ratio-stretch" popover="manual" padding=0 border-width=0 left=14 top="anchor(bottom)" bottom=14 width=100 aspect-ratio="2" align-self="stretch"
          box
        column id="max-half" testId="max-half" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" bottom=14 max-height="50%"
          box
        column id="pct-flip" testId="pct-flip" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" bottom=14 height="50%" position-try-fallbacks="flip-block"
          box
"#;
    let mut p = boot(source, (400., 600.), true);
    let page = id(&p, "page");

    act(
        &mut p,
        "open",
        vec![Value::str("stretch"), Value::str("s-mid")],
    );
    let stretch = id(&p, "stretch");
    assert!(
        close(p.rect_of(stretch), [14., 290., 372., 296.], 0.01),
        "stretch open: {:?}",
        p.rect_of(stretch)
    );
    assert_eq!(p.scroll_to(page, (0., 100.)), Some((0., 100.)));
    p.frame();
    assert!(
        close(p.rect_of(stretch), [14., 190., 372., 396.], 0.01),
        "stretch scrolled: {:?}",
        p.rect_of(stretch)
    );
    p.scroll_to(page, (0., 0.));
    p.frame();
    act(&mut p, "close", vec![Value::str("stretch")]);

    act(
        &mut p,
        "open",
        vec![Value::str("align-flip"), Value::str("s-low")],
    );
    assert!(
        close(
            p.rect_of(id(&p, "align-flip")),
            [14., 470., 372., 80.],
            0.01
        ),
        "align-self start flips to end: {:?}",
        p.rect_of(id(&p, "align-flip"))
    );
    act(&mut p, "close", vec![Value::str("align-flip")]);

    act(
        &mut p,
        "open",
        vec![Value::str("ratio-stretch"), Value::str("s-mid")],
    );
    assert!(
        close(
            p.rect_of(id(&p, "ratio-stretch")),
            [14., 290., 100., 296.],
            0.01
        ),
        "align-self stretch beats aspect-ratio: {:?}",
        p.rect_of(id(&p, "ratio-stretch"))
    );
    act(&mut p, "close", vec![Value::str("ratio-stretch")]);

    act(
        &mut p,
        "open",
        vec![Value::str("max-half"), Value::str("s-hi")],
    );
    assert!(
        close(p.rect_of(id(&p, "max-half")), [14., 120., 372., 300.], 0.01),
        "max-height 50% uses viewport basis 600: {:?}",
        p.rect_of(id(&p, "max-half"))
    );
    act(&mut p, "close", vec![Value::str("max-half")]);

    act(
        &mut p,
        "open",
        vec![Value::str("pct-flip"), Value::str("s-half")],
    );
    assert!(
        close(p.rect_of(id(&p, "pct-flip")), [14., 14., 372., 300.], 0.01),
        "height 50% uses viewport basis 600 and flips: {:?}",
        p.rect_of(id(&p, "pct-flip"))
    );
    act(&mut p, "close", vec![Value::str("pct-flip")]);
}

/// Cards that omit `left` (`right`-only or neither inline inset) stay in the
/// viewport containing block (never installing a `position-area` `Region`),
/// resolve `x` through CSS 2.1 §10.3.7 viewport insets and margins, and resolve
/// percentage heights against the viewport.
#[test]
fn right_only_and_omitted_left_cards_keep_viewport_block_and_horizontal_origin() {
    let source = r#"
component App
  action open(name: string, src: string)
    showPopover(name, source=src)
  action close(name: string)
    hidePopover(name)
  view
    main height="100%"
      box id="s-a" position="absolute" left=100 top=420 width=40 height=20
      box id="s-b" position="absolute" left=340 top=480 width=40 height=20
      box id="s-c" position="absolute" left=100 top=260 width=40 height=20
      column id="right-half" testId="right-half" popover="manual" padding=0 border-width=0 right=14 width=80 top="anchor(bottom)" height="50%" position-try-fallbacks="flip-block"
        text "Half"
      column id="right-auto" testId="right-auto" popover="manual" padding=0 border-width=0 right=14 top="anchor(bottom)" position-try-fallbacks="flip-block"
        text "A single line of prose about 240 pixels wide" font-size=14
      column id="bare-auto" testId="bare-auto" popover="manual" padding=0 border-width=0 top="anchor(bottom)" position-try-fallbacks="flip-block"
        text "A single line of prose about 240 pixels wide" font-size=14
      column id="right-fixed" testId="right-fixed" popover="manual" padding=0 border-width=0 right=14 width=80 top="anchor(bottom)" height=80
        text "Fixed"
"#;
    let mut p = boot(source, (400., 600.), true);

    act(
        &mut p,
        "open",
        vec![Value::str("right-half"), Value::str("s-a")],
    );
    assert!(
        close(
            p.rect_of(id(&p, "right-half")),
            [306., 120., 80., 300.],
            0.01
        ),
        "right=14 height=50% flips in viewport block: {:?}",
        p.rect_of(id(&p, "right-half"))
    );
    act(&mut p, "close", vec![Value::str("right-half")]);

    act(
        &mut p,
        "open",
        vec![Value::str("right-auto"), Value::str("s-b")],
    );
    let right_auto = p.rect_of(id(&p, "right-auto")).expect("right-auto");
    assert!(
        right_auto.2 > 150.
            && (right_auto.0 + right_auto.2 - 386.).abs() <= 0.5
            && (right_auto.1 - 500.).abs() <= 0.5,
        "auto-width right=14 near right edge must stay below and uncrushed: {right_auto:?}"
    );
    act(&mut p, "close", vec![Value::str("right-auto")]);

    act(
        &mut p,
        "open",
        vec![Value::str("bare-auto"), Value::str("s-b")],
    );
    let bare_auto = p.rect_of(id(&p, "bare-auto")).expect("bare-auto");
    assert!(
        bare_auto.2 > 150. && bare_auto.0.abs() <= 0.5 && (bare_auto.1 - 500.).abs() <= 0.5,
        "auto-width with neither inline inset stays at x=0 below source: {bare_auto:?}"
    );
    act(&mut p, "close", vec![Value::str("bare-auto")]);

    act(
        &mut p,
        "open",
        vec![Value::str("right-fixed"), Value::str("s-c")],
    );
    assert!(
        close(
            p.rect_of(id(&p, "right-fixed")),
            [306., 280., 80., 80.],
            0.01
        ),
        "right=14 width=80 anchors at x=306: {:?}",
        p.rect_of(id(&p, "right-fixed"))
    );
}

/// Opening an anchored card while its source has `display="none"` keeps
/// tracking that source so revealing it later moves the card under it, on
/// headless and attached displays alike.
#[test]
fn display_none_source_at_open_tracks_once_revealed() {
    let source = r#"
component App
  state shown = false
  action open
    showPopover("card", source="src")
  action reveal
    shown = true
  view
    main height="100%"
      box id="src" position="absolute" left=100 top=260 width=40 height=20 display=(shown ? "block" : "none")
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=80
        text "Card"
"#;
    for attached in [false, true] {
        let mut p = boot(source, (400., 600.), true);
        let paint = |p: &mut Presenter<()>| {
            if attached {
                let frame = p.display_frame().unwrap();
                assert!(p.display_complete(&frame));
            } else {
                p.frame();
            }
        };
        paint(&mut p);
        act(&mut p, "open", vec![]);
        paint(&mut p);
        let card = id(&p, "card");
        assert!(
            close(p.rect_of(card), [14., 0., 372., 80.], 0.01),
            "display=none at open ({attached}): {:?}",
            p.rect_of(card)
        );
        act(&mut p, "reveal", vec![]);
        paint(&mut p);
        assert!(
            close(p.rect_of(card), [14., 280., 372., 80.], 0.01),
            "revealed source must anchor card ({attached}): {:?}",
            p.rect_of(card)
        );
    }
}

/// Removing an anchored card's source element or leaving its route closes the
/// card and fires `toggle`, while authored `inert`, `visibility: hidden`, and
/// `display: none` keep it open (LLP 1021 D2).
#[test]
fn removing_source_or_leaving_its_route_dismisses_anchored_card() {
    let source = r#"
routes nav
  home "/"
    next "/next"

component App
  state hasSource = true
  state sourceInert = false
  state sourceVis = "visible"
  state sourceDisp = "block"
  state toggles = ""
  action openAuto
    showPopover("auto-card", source="live-src")
  action removeSource
    hasSource = false
  action openRouted
    showPopover("routed-card", source="route-src")
  action makeInert
    sourceInert = true
  action makeHidden
    sourceVis = "hidden"
  action makeNone
    sourceDisp = "none"
  action goNext
    nav = go(nav, "/next")
  action onToggle(e: ToggleEvent)
    toggles = `${e.oldState}>${e.newState}`
  view
    main height="100%" navigationKey=`${top(nav).id}` navigationBack="back"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}`
          if e.name == "home"
            box inert=sourceInert visibility=sourceVis
              box id="route-src" position="absolute" left=100 top=260 width=40 height=20 display=sourceDisp
            if hasSource
              box id="live-src" position="absolute" left=100 top=260 width=40 height=20
          if e.name == "next"
            text "Next"
      column id="auto-card" testId="auto-card" popover="auto" toggle=onToggle padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=80
        text "Card"
        row
          button "Remove" testId="remove-btn" press=removeSource
      column id="routed-card" testId="routed-card" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=80
        text "Routed"
"#;
    let mut p = boot(source, (400., 600.), true);
    act(&mut p, "openAuto", vec![]);
    let card = id(&p, "auto-card");
    assert!(
        close(p.rect_of(card), [14., 280., 372., 80.], 0.01),
        "auto-card open: {:?}",
        p.rect_of(card)
    );
    // Tapping the button inside the popover removes its source: card dismisses.
    let btn = id(&p, "remove-btn");
    p.tap(btn).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.alerts.is_empty(),
        "removing source must dismiss auto card"
    );
    assert!(p.rect_of(card).is_none());
    assert_eq!(
        p.host.runner().slot("toggles"),
        Some(&Value::str("open>closed"))
    );

    // Authored inert, visibility: hidden, and display: none keep routed card open.
    act(&mut p, "openRouted", vec![]);
    let routed = id(&p, "routed-card");
    assert!(close(p.rect_of(routed), [14., 280., 372., 80.], 0.01));
    act(&mut p, "makeInert", vec![]);
    assert_eq!(p.alerts.len(), 1, "authored inert keeps anchored card open");
    act(&mut p, "makeHidden", vec![]);
    assert_eq!(
        p.alerts.len(),
        1,
        "visibility:hidden keeps anchored card open"
    );
    act(&mut p, "makeNone", vec![]);
    assert_eq!(p.alerts.len(), 1, "display:none keeps anchored card open");
    // Leaving the source's route dismisses the anchored card.
    act(&mut p, "goNext", vec![]);
    assert!(
        p.alerts.is_empty(),
        "inactive source route must dismiss anchored card"
    );
}

/// Both headless Linux without `serve_overlays()` (`show_neutral_look()`, as
/// built on macOS) and an Android-shaped windowed presenter (`serve_windows()`
/// entering `alert_present`) anchor the reader card to a tapped inline word.
#[test]
fn headless_neutral_without_overlays_and_windowed_presenter_anchor_reader_card() {
    let source = r##"
component App
  state picked = ""
  action define(word: string)
    picked = word
    showPopover("card", source=`w-${word}`)
  view
    main width="100%" height="100%"
      column padding="80px 24px" gap=20
        text width=300 font-size=20 line-height=2
          for w, n in ["Slowing", "down", "can"] key=w
            if n > 0
              text " "
            text w id=`w-${w}` testId=`w-${w}` press=define(w)
        column id="card" testId="card" popover="auto" left=14 right=14 top="anchor(bottom)" position-try-fallbacks="flip-block" padding=16 background-color="#ccddee"
          text picked
"##;
    // Part A: neutral look without `serve_overlays()` (headless Linux built on macOS).
    if in_neutral_child() {
        let mut p = boot(source, (400., 600.), false);
        assert!(!p.desktop_overlays() && p.neutral_alerts());
        let word = id(&p, "w-Slowing");
        let wbox = p.inline_box(word).expect("inline word box");
        let (cx, cy) = wbox.center();
        p.pointer_down(cx, cy, 1.).unwrap();
        p.pointer_up(cx, cy, 2.).unwrap();
        p.run_commands(|| ());
        p.frame();
        let got = p
            .rect_of(id(&p, "card"))
            .expect("card painted in neutral headless");
        let word_bottom = wbox.rect.1 + wbox.rect.3;
        assert!(
            (got.0 - 14.).abs() <= 0.01
                && (got.2 - 372.).abs() <= 0.5
                && (got.1 - word_bottom).abs() <= 0.5,
            "neutral headless without serve_overlays must anchor card to inline word ({word_bottom}): {got:?}"
        );
        return;
    }

    // Part B: Android-shaped windowed shell (`serve_windows()`, no `serve_overlays()`)
    // driven through the tapped word's press action (`showPopover` -> `present` ->
    // `present_overlay` -> `alert_present`, LLP 1035.001 D11).
    let windowed_source = r##"
component App
  state picked = ""
  state pageClicks = 0
  action define(word: string)
    picked = word
    showPopover("card", source=`w-${word}`)
  action pageTap
    pageClicks = pageClicks + 1
  action openModal
    showModal("dlg")
  view
    main width="100%" height="100%"
      column padding="80px 24px" gap=20
        text width=300 font-size=20 line-height=2
          for w, n in ["Slowing", "down", "can"] key=w
            if n > 0
              text " "
            text w id=`w-${w}` testId=`w-${w}` press=define(w)
        column id="card" testId="card" popover="auto" left=14 right=14 top="anchor(bottom)" position-try-fallbacks="flip-block" padding=16 background-color="#ccddee"
          text picked
        dialog id="dlg" testId="dlg" background-color="#ffffff" padding=16 width=200
          text "Modal"
          button "Close" commandfor="dlg" command="close"
      button "Page" testId="page-btn" press=pageTap position="absolute" left=24 top=400 width=80 height=32
      button "Modal" testId="modal-btn" press=openModal position="absolute" left=140 top=400 width=80 height=32
"##;
    let mut p = boot(windowed_source, (400., 600.), false);
    p.serve_windows(Box::new(BlankSurface));
    p.frame();
    assert!(!p.desktop_overlays() && !p.neutral_alerts() && p.has_windows());
    let word = id(&p, "w-Slowing");
    let wbox = p.inline_box(word).expect("inline word box");
    let (cx, cy) = wbox.center();
    p.pointer_down(cx, cy, 1.).unwrap();
    p.pointer_up(cx, cy, 2.).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert_eq!(
        p.host.runner().slot("picked"),
        Some(&Value::str("Slowing")),
        "tapping the inline word sets picked"
    );
    let card = id(&p, "card");
    let got = p
        .rect_of(card)
        .expect("author-painted card opens on windowed presenter via press action");
    let word_bottom = wbox.rect.1 + wbox.rect.3;
    assert!(
        (got.0 - 14.).abs() <= 0.01
            && (got.2 - 372.).abs() <= 0.5
            && (got.1 - word_bottom).abs() <= 0.5,
        "windowed presenter press action must anchor card to inline word ({word_bottom}): {got:?}"
    );
    // Page stays live beneath a painted popover, and outside tap light-dismisses it.
    let pbox = p.rect_of(id(&p, "page-btn")).unwrap();
    p.pointer_down(pbox.0 + 10., pbox.1 + 10., 10.).unwrap();
    p.pointer_up(pbox.0 + 10., pbox.1 + 10., 11.).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert!(
        p.rect_of(card).is_none(),
        "outside tap light-dismisses card"
    );
    assert_eq!(p.host.runner().slot("pageClicks"), Some(&Value::Number(1.)));

    // Opening a painted popover while a modal dialog is open keeps the modal
    // dialog open and stacks the popover in the page top layer (#3179).
    let mbox = p.rect_of(id(&p, "modal-btn")).unwrap();
    p.pointer_down(mbox.0 + 10., mbox.1 + 10., 20.).unwrap();
    p.pointer_up(mbox.0 + 10., mbox.1 + 10., 21.).unwrap();
    p.run_commands(|| ());
    p.frame();
    let dlg = id(&p, "dlg");
    assert_eq!(p.alert_root(), Some(dlg));
    act(&mut p, "define", vec![Value::str("Slowing")]);
    assert_eq!(p.alert_root(), Some(dlg), "modal stays open");
    assert_eq!(p.alert_roots(), vec![dlg, card]);
    assert!(
        p.rect_of(card).is_some(),
        "painted popover opens above modal"
    );
    assert!(
        p.top_inert(card),
        "sibling popover outside modal stays inert under HTML modal inertness"
    );
    assert!(
        !p.host
            .runner()
            .journal()
            .any(|line| line.contains("popover \"card\" refused")),
        "no refusal logged"
    );
    p.key_down("Escape", 30.);
    p.run_commands(|| ());
    p.frame();
    assert_eq!(
        p.alert_roots(),
        vec![dlg],
        "Escape closes the popover before the modal dialog"
    );
}

/// A single inline inset (`left=100` or `right=100`) on an auto-width anchored
/// card constrains shrink-to-fit width to the remaining viewport space so
/// wrapping text measures 300 px and flips above the bottom word (matching Chromium);
/// unbreakable 350 px content overflows horizontally and stays below.
#[test]
fn single_inline_inset_wraps_in_remaining_room_and_flips_block() {
    let source = r#"
component App
  action open(which: string)
    showPopover(which, source="word")
  view
    main height="100%"
      box id="word" position="absolute" left=100 top=540 width=40 height=20
      column id="left-wrap" testId="left-wrap" popover="manual" padding=0 border-width=0 left=100 top="anchor(bottom)" height=80 position-try-fallbacks="flip-block"
        text "word word word word word word word word word word word word word word word word word word word word"
      column id="right-wrap" testId="right-wrap" popover="manual" padding=0 border-width=0 right=100 top="anchor(bottom)" height=80 position-try-fallbacks="flip-block"
        text "word word word word word word word word word word word word word word word word word word word word"
      column id="wide" testId="wide" popover="manual" padding=0 border-width=0 left=100 top="anchor(bottom)" height=80 position-try-fallbacks="flip-block"
        box width=350 height=10
"#;
    let mut p = boot(source, (400., 600.), true);
    for (name, want) in [
        ("left-wrap", [100., 460., 300., 80.]),
        ("right-wrap", [0., 460., 300., 80.]),
        ("wide", [100., 560., 350., 80.]),
    ] {
        act(&mut p, "open", vec![Value::str(name)]);
        let got = p.rect_of(id(&p, name));
        assert!(close(got, want, 0.5), "{name}: got {got:?}, want {want:?}");
    }
}

/// Reopening an anchored card from a `pointercancel` handler while closing it,
/// with `source` naming one of its own descendants (whose `AlertPicture` is
/// still in `brush.alerts` during cancel), must not anchor the card to itself
/// (`v >= u`, CSS Anchor Positioning §3.3).
#[test]
fn reopening_card_during_pointercancel_against_own_descendant_stays_unanchored() {
    let source = r#"
component App
  state reopened = false
  action openCard
    showPopover("card", source="page-src")
  action closeCard
    hidePopover("card")
  action onCancel
    if not reopened
      reopened = true
      showPopover("card", source="own-child")
  action noop
    let _ = 1
  view
    main height="100%"
      box id="page-src" position="absolute" left=100 top=200 width=40 height=20
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=80
        box id="own-child" testId="own-child" margin-top=20 width=60 height=30 pointerdown=noop pointercancel=onCancel
"#;
    let mut p = boot(source, (400., 600.), true);
    act(&mut p, "openCard", vec![]);
    assert!(close(
        p.rect_of(id(&p, "card")),
        [14., 220., 372., 80.],
        0.01
    ));
    // 1. Hold the pointer on `own-child` so closing fires `pointercancel`, then
    // drain the queued reopen in the same turn.
    let child = p.rect_of(id(&p, "own-child")).unwrap();
    p.pointer_down(child.0 + 10., child.1 + 10., 1.).unwrap();
    let receipt = p.host.runner_mut().act("closeCard", vec![]).unwrap();
    let at_ms = p.host.now();
    assert_eq!(
        p.host
            .commit(&[exact_runner::Timed { at_ms, receipt }], None),
        None
    );
    assert_eq!(p.after_commit(), None);
    p.run_commands_now();
    p.frame();
    assert_eq!(p.host.runner().slot("reopened"), Some(&Value::Bool(true)));
    let got = p.rect_of(id(&p, "card"));
    assert!(
        close(got, [14., 0., 372., 80.], 0.01),
        "reopened card must stay unanchored against its own descendant (got {got:?})"
    );

    // 2. Exact mid-pointercancel state (`alert_close_key:449-462`): `alerts`
    // dropped `card` while `brush.alerts` still retains `card`'s `AlertPicture`
    // (on both direct and attached displays). `alert_present` must still refuse
    // to anchor `card` to `own-child` (`v >= u`, CSS Anchor Positioning §3.3).
    for attached in [false, true] {
        let mut p = boot(source, (400., 600.), true);
        if attached {
            let init = p.display_frame().unwrap();
            assert!(p.display_complete(&init));
        }
        let receipt = p.host.runner_mut().act("openCard", vec![]).unwrap();
        let at_ms = p.host.now();
        assert_eq!(
            p.host
                .commit(&[exact_runner::Timed { at_ms, receipt }], None),
            None
        );
        assert_eq!(p.after_commit(), None);
        p.run_commands_now();
        if attached {
            let frame = p.display_frame().unwrap();
            assert!(p.display_complete(&frame));
        } else {
            p.frame();
        }
        let card_id = id(&p, "card");
        let card_key = p.host.kernel().node(card_id).unwrap().key;
        let child_key = p.host.kernel().node(id(&p, "own-child")).unwrap().key;
        // Drop from `alerts` while keeping `brush.alerts` (and acknowledged boxes).
        p.alerts.clear();
        assert!(p.brush.alerts.iter().any(|pic| pic.key == card_key));
        assert!(p.alert_present(Some(card_key), "card", Some(child_key), None, false, 2.));
        if attached {
            let frame = p.display_frame().unwrap();
            assert!(p.display_complete(&frame));
        } else {
            p.frame();
        }
        let got = p.rect_of(card_id);
        assert!(
            close(got, [14., 0., 372., 80.], 0.01),
            "mid-cancel self-anchor ({attached}): got {got:?}, want y=0"
        );
    }
}

/// One block inset leaves an automatic height its content's, past the
/// viewport, with percentages of the viewport's height (Chromium 159: 1,000
/// and 300 px under a word ending at 100). With neither inline inset the
/// card's static inline position follows the document direction (`<html dir>`),
/// not an authored `direction="rtl"` on `main` (Chromium: `x=0` when `main` is
/// RTL in an LTR document, `x=280` when the document itself is RTL).
#[test]
fn a_card_with_one_block_inset_sizes_to_its_content_and_starts_at_its_inline_start() {
    let source = r#"
component App
  action open(which: string)
    showPopover(which, source="word")
  view
    main height="100%" direction="rtl"
      box id="word" position="absolute" left=100 top=80 width=40 height=20
      column id="tall" testId="tall" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)"
        box height=1000 flex-shrink=0
      column id="half" testId="half" popover="manual" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" max-height="50%"
        box height=1000 flex-shrink=0
      column id="narrow" testId="narrow" popover="manual" padding=0 border-width=0 top="anchor(bottom)" width=120 height=40
"#;
    let mut p = boot(source, (400., 600.), true);
    for (name, want) in [
        ("tall", [14., 100., 372., 1000.]),
        ("half", [14., 100., 372., 300.]),
        ("narrow", [0., 100., 120., 40.]),
    ] {
        act(&mut p, "open", vec![Value::str(name)]);
        let got = p.rect_of(id(&p, name));
        assert!(
            close(got, want, 0.01),
            "ltr-doc rtl-main {name}: got {got:?}, want {want:?}"
        );
    }
}

/// On Android's windowed shell a card's `toggle` handler runs before the card
/// opens (it may mount a menu's rows). A handler that removes the card's
/// source leaves it closed, its toggle reverted, as when the source leaves
/// later: it never shows unanchored.
#[test]
fn a_toggle_handler_that_removes_the_source_leaves_the_card_closed() {
    let source = r##"
component App
  state hasSource = true
  state toggles = ""
  action open
    showPopover("card", source="word")
  action onToggle(e: ToggleEvent)
    toggles = `${toggles} ${e.oldState}>${e.newState}`
    hasSource = false
  view
    main width="100%" height="100%"
      if hasSource
        box id="word" position="absolute" left=100 top=200 width=40 height=20
      column id="card" testId="card" popover="auto" toggle=onToggle left=14 right=14 top="anchor(bottom)" height=60 background-color="#ccddee"
        text "Card"
"##;
    let mut p = crate::presenter::stage::tests::phone_source(source);
    assert!(!p.neutral_alerts() && p.has_windows());
    act(&mut p, "open", vec![]);
    assert!(
        p.alerts.is_empty(),
        "the card must not open without its source"
    );
    assert!(p.rect_of(id(&p, "card")).is_none());
    assert_eq!(
        p.host.runner().slot("toggles"),
        Some(&Value::str(" closed>open open>closed"))
    );
}

/// On Android a painted popover that cannot open, here an `inert` one, is
/// refused by name as a popover, not as a `showModal`.
#[test]
fn a_painted_popover_that_cannot_open_is_refused_as_a_popover() {
    let source = r##"
component App
  action open
    showPopover("card")
  view
    main width="100%" height="100%"
      column id="card" popover="auto" inert=true background-color="#ccddee"
        text "Card"
"##;
    let mut p = crate::presenter::stage::tests::phone_source(source);
    act(&mut p, "open", vec![]);
    assert!(p.alerts.is_empty());
    let says = "popover \"card\" refused: no available popover has that id";
    assert!((p.host.runner().journal()).any(|l| l.contains(says)));
}

#[path = "alert_anchor_display_tests.rs"]
mod display;

#[path = "alert_anchor_edge_tests.rs"]
mod edge;
