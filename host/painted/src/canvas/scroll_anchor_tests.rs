use super::tests::{boot, named, paint};
use super::Painted;
use crate::presenter::{PainterChoice, Presenter};
use exact_kernel::ViewId;

#[test]
fn open_anchor_card_bypasses_grouped_scroll_shift_and_tracks_or_flips() {
    let source = r##"component App
  action open
    showPopover("card", source="word")
  view
    main width="100%" height="100%"
      scroll testId="list" width=200 height=200 scrollTop=60
        box height=140 flex-shrink=0
        box id="word" testId="word" width=60 height=20 flex-shrink=0
        box height=400 flex-shrink=0
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=10 right=10 top="anchor(bottom)" height=60 position-try-fallbacks="flip-block" background-color="#ccddee"
        text "Card"
"##;
    let mut p = boot(&crate::test_plan(source));
    p.serve_overlays();
    paint(&mut p);
    let list = p
        .host()
        .kernel()
        .node_by_key(p.host().kernel().find_by_test_id("list")[0])
        .unwrap()
        .id;
    let card = named(&p, "card");
    let mut before_open = Painted::capture(&p).unwrap();
    assert!(before_open.groups.iter().any(|(id, _)| *id == list));

    let receipt = p.host_mut().runner_mut().act("open", vec![]).unwrap();
    let timed = exact_runner::Timed {
        at_ms: p.host().now(),
        receipt,
    };
    assert_eq!(p.host_mut().commit(&[timed], None), None);
    assert_eq!(p.after_commit(), None);
    p.run_commands(|| ());
    paint(&mut p);
    assert_eq!(p.rect_of(card).map(|r| r.1), Some(100.));
    assert!(
        Painted::capture(&p).is_none(),
        "open painted popover must disable move-only scroll capture"
    );

    let hit = p.reader_under(30., 50., 1.);
    let rev = hit[5] as u32;
    assert_eq!(p.reader_scrolled(list, (0., 30.), rev), Some((0., 30.)));
    assert!(
        before_open.shift(&mut p, None, 1., false).is_none(),
        "shift must refuse move-only scroll while an anchor card is open"
    );
    paint(&mut p);
    assert_eq!(
        p.rect_of(card).map(|r| r.1),
        Some(70.),
        "card must follow the scrolled word up by 30 px"
    );

    // Scrolling back up moves the word to y=130..150, where a 60 px card
    // overflows the 200 px viewport and must flip above to y=70.
    assert_eq!(p.reader_scrolled(list, (0., -80.), rev), Some((0., -80.)));
    paint(&mut p);
    assert_eq!(
        p.rect_of(card).map(|r| r.1),
        Some(70.),
        "card must flip above the word near the bottom edge"
    );
    assert_eq!(p.rect_of(named(&p, "word")).map(|r| r.1), Some(130.));
}

#[test]
fn scrolling_paragraph_is_not_grouped_and_repaints_anchored_card_on_canvas() {
    let source = r##"component App
  action open
    showPopover("card", source="word")
  view
    main width="100%" height="100%"
      text id="para" testId="para" position="absolute" left=10 top=20 width=90 height=44 overflow-y="auto" font-size=16 line-height=1.4
        text "alpha "
        text "beta "
        text "gamma" id="word" testId="word"
        text " delta epsilon zeta eta theta"
      column id="card" testId="card" popover="manual" padding=0 border-width=0 left=10 right=10 top="anchor(bottom)" height=40 background-color="#ccddee"
        text "Card"
"##;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (200., 200.),
        1.,
        Default::default(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    paint(&mut p);
    let para = named(&p, "para");
    let card = named(&p, "card");
    let mut painted = Painted::capture(&p).unwrap();
    assert!(
        !painted.groups.iter().any(|(id, _)| *id == para),
        "scrolling paragraph must not open an empty row group"
    );
    let hit = p.reader_under(20., 30., 1.);
    assert_eq!(hit[3] as ViewId, para);
    assert_eq!(
        hit[4] & 4,
        0,
        "scrolling paragraph must not set NODE flag in reader_under"
    );
    let words = p.reader_scrollers(&painted.groups, 1.).unwrap();
    assert_eq!(
        words[1] & 4,
        0,
        "scrolling paragraph must not set NODE flag in statement"
    );

    let rev = hit[5] as u32;
    assert_eq!(p.reader_scrolled(para, (0., 12.), rev), Some((0., 12.)));
    assert!(
        painted.shift(&mut p, None, 1., false).is_none(),
        "scrolling a paragraph must repaint rather than shifting an empty group"
    );
    let ops = paint(&mut p);
    assert_ne!(ops.first(), Some(&super::super::SHIFT));

    let receipt = p.host_mut().runner_mut().act("open", vec![]).unwrap();
    let timed = exact_runner::Timed {
        at_ms: p.host().now(),
        receipt,
    };
    assert_eq!(p.host_mut().commit(&[timed], None), None);
    assert_eq!(p.after_commit(), None);
    p.run_commands(|| ());
    paint(&mut p);
    let at_12 = p
        .rect_of(card)
        .expect("card painted after paragraph scroll");

    assert_eq!(p.reader_scrolled(para, (0., -12.), rev), Some((0., -12.)));
    paint(&mut p);
    let at_0 = p.rect_of(card).expect("card painted after scrolling back");
    assert!(
        ((at_0.1 - at_12.1) - 12.).abs() < 0.01,
        "card must track scrolling paragraph on Canvas: at_12={at_12:?}, at_0={at_0:?}"
    );
}

#[derive(Default)]
struct FirstPixelLabel {
    ready: bool,
}
impl exact_runner::DataSource for FirstPixelLabel {
    fn ready(&self) -> bool {
        self.ready
    }
    fn activate(&mut self) -> Result<(), exact_runner::DataError> {
        self.ready = true;
        Ok(())
    }
    fn query(
        &mut self,
        _: &str,
        _: &[exact_runner::Value],
    ) -> Result<exact_runner::Value, exact_runner::DataError> {
        Ok(exact_runner::Value::str("Loaded"))
    }
}

#[test]
fn commit_inside_display_complete_prevents_shifting_pre_commit_picture() {
    let source = r##"component App
  resource label = label() as shape string
  view
    main width="100%" height="100%"
      scroll testId="list" width=200 height=200
        text label testId="label" height=40 flex-shrink=0
        box height=500 flex-shrink=0
"##;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        FirstPixelLabel::default(),
        (200., 200.),
        1.,
        Default::default(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let list = p
        .host()
        .kernel()
        .node_by_key(p.host().kernel().find_by_test_id("list")[0])
        .unwrap()
        .id;
    let painted_epoch = p.host().kernel().epoch();
    let frame = p.display_frame().unwrap();
    // First-pixel activation inside `display_complete` commits the resource answer.
    assert!(p.display_complete(&frame));
    super::super::FINISHED.with(|f| f.borrow_mut().take());
    assert_ne!(
        p.host().kernel().epoch(),
        painted_epoch,
        "display_complete must commit newly available data"
    );
    let mut painted = Painted::capture(&p).unwrap();
    let hit = p.reader_under(30., 30., 1.);
    let rev = hit[5] as u32;
    assert_eq!(p.reader_scrolled(list, (0., 40.), rev), Some((0., 40.)));
    assert!(
        painted.shift(&mut p, None, 1., false).is_none(),
        "shift must refuse to move a picture painted before display_complete's commit"
    );
}
