//! A row list's `gap` and a list's estimate, read again as they change (LLP
//! 1070, as amended for #226): items start where CSS's flex row lays them.
use super::*;
use crate::Runner;

const STRIP: &str = r#"component App
  state w = 100
  state e = 100
  state g = 14
  action wider
    w = 150
    e = 150
  action closer
    g = 4
  action bad
    e = 0 - 1
  view
    list virtualized=true display="flex" width=320 height=(w * 1.3) overflow-x="scroll" overflow-y="hidden" estimated-item-width=e gap=g
      for x in range(1000) key=x
        view width=w height=100 flex-shrink=0
"#;

fn boot(source: &str) -> Runner<NoData> {
    let plan = contract::compile(source).unwrap();
    Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

/// A report of the port at `offset`, measuring each mounted row at `size`
/// (none for `None`).
fn report(r: &Runner<NoData>, offset: f64, size: Option<f64>) -> CollectionFeedback {
    let s = r.collections()[0].clone();
    CollectionFeedback {
        view: s.view,
        revision: s.revision,
        scroll_sequence: s.scroll_sequence + 1,
        offset,
        port_cross: 130.0,
        port_main: 320.0,
        cross: 130.0,
        padding: [0.0; 2],
        measurements: size.map_or_else(Vec::new, |size| {
            (s.rows.iter())
                .map(|row| RowMeasurement {
                    view: row.view,
                    epoch: row.epoch,
                    size,
                })
                .collect()
        }),
        focus_view: None,
        interaction_view: None,
    }
}

fn starts(r: &Runner<NoData>) -> Vec<(usize, f64, f64)> {
    (r.collections()[0].rows.iter())
        .map(|row| (row.index, row.start, row.size))
        .collect()
}

#[test]
fn malformed_geometry_names_the_mounted_list_without_changing_it() {
    let mut r = boot(STRIP);
    let valid = report(&r, 0.0, None);
    let view = valid.view;
    let site = r.plan_site_of(view).unwrap();
    let before = r.collections();
    let bad = CollectionFeedback {
        port_main: f64::NAN,
        ..valid.clone()
    };
    let err = r.collection_feedback(bad).unwrap_err();
    assert_eq!(
        format!("{err:?}"),
        format!(
            "Instance(Collection(\"invalid collection feedback\")) in view {view} (site {})",
            site.0
        )
    );
    assert_eq!(r.collections(), before);
    assert!(!r.is_poisoned());
    r.collection_feedback(valid).unwrap();
}

#[test]
fn a_row_lists_items_start_where_css_lays_them_with_its_gap() {
    let mut r = boot(STRIP);
    r.collection_feedback(report(&r, 0.0, None)).unwrap();
    r.collection_feedback(report(&r, 0.0, Some(100.0))).unwrap();
    let s = r.collections()[0].clone();
    // Each card's start is CSS's: the cards before it and a gap after each.
    for (index, start, size) in starts(&r) {
        assert_eq!((start, size), (index as f64 * 114.0, 100.0), "card {index}");
    }
    // The strip ends at its last card's end: no gap after it.
    assert_eq!(s.total_extent, 1000.0 * 114.0 - 14.0);
    // A jump to a card aligns its box, not its gap.
    r.scroll_into_view(IntoView {
        list: String::new(),
        key: Value::Number(500.0),
        block: Align::Start,
        inline: Align::End,
        row: None,
        view: Some(s.view),
        smooth: false,
        offset: None,
    })
    .unwrap();
    assert_eq!(
        r.collections()[0].correction.unwrap().offset,
        500.0 * 114.0 + 100.0 - 320.0
    );
}

#[test]
fn a_new_gap_moves_every_card_and_keeps_their_measurements() {
    let mut r = boot(STRIP);
    r.collection_feedback(report(&r, 0.0, None)).unwrap();
    r.collection_feedback(report(&r, 0.0, Some(100.0))).unwrap();
    r.act("closer", vec![]).unwrap();
    for (index, start, size) in starts(&r) {
        assert_eq!((start, size), (index as f64 * 104.0, 100.0), "card {index}");
    }
    assert_eq!(r.collections()[0].total_extent, 1000.0 * 104.0 - 4.0);
}

#[test]
fn a_new_estimate_updates_unmeasured_cards_while_keeping_measured_ones() {
    let mut r = boot(STRIP);
    r.collection_feedback(report(&r, 0.0, None)).unwrap();
    r.collection_feedback(report(&r, 0.0, Some(100.0))).unwrap();
    let first_measured: Vec<usize> = starts(&r).iter().map(|s| s.0).collect();
    // Scrolled to the tenth card, measured.
    r.collection_feedback(report(&r, 1140.0, None)).unwrap();
    r.collection_feedback(report(&r, 1140.0, Some(100.0)))
        .unwrap();
    let mounted: Vec<usize> = starts(&r).iter().map(|s| s.0).collect();
    let known = |i: usize| first_measured.contains(&i) || mounted.contains(&i);
    r.act("wider", vec![]).unwrap();
    let s = r.collections()[0].clone();
    // Mounted and previously measured cards keep their measured size (100 + 14 gap);
    // only unmeasured cards take the new estimate (150 + 14 gap).
    let extent = |i: usize| if known(i) { 114.0 } else { 164.0 };
    assert_eq!(s.total_extent, (0..1000).map(extent).sum::<f64>() - 14.0);
    // What showed stays where it was: the tenth card at the port's start.
    let tenth: f64 = (0..10).map(extent).sum();
    assert_eq!(s.correction.map_or(1140.0, |c| c.offset), tenth);
    // The mounted cards keep their sizes until the host measures them again.
    assert!(s
        .rows
        .iter()
        .all(|row| row.size == 100.0 || !mounted.contains(&row.index)));
    // An estimate that is no positive number changes nothing.
    let revision = r.collections()[0].revision;
    r.act("bad", vec![]).unwrap();
    assert_eq!(r.collections()[0].total_extent, s.total_extent);
    assert!(r.collections()[0].revision >= revision);
}

/// CSS Flexbox 1 §4: an item that is not displayed is no flex item, and no
/// gap is laid out around it. A hidden card's wrapper goes with it, and its
/// extent is nothing.
#[test]
fn a_card_that_is_not_displayed_has_no_gap_around_it() {
    let mut r = boot(
        r#"component App
  state hide = false
  action toggle
    hide = not hide
  view
    list virtualized=true display="flex" width=320 height=130 overflow-x="scroll" overflow-y="hidden" estimated-item-width=100 gap=14
      for x in range(1000) key=x
        view width=100 height=100 flex-shrink=0 display=(hide && (x == 1 || x == 3) ? "none" : "flex")
"#,
    );
    let wrapper_shown = |r: &Runner<NoData>, index: usize| {
        let row = r.collections()[0]
            .rows
            .iter()
            .find(|row| row.index == index)
            .unwrap()
            .clone();
        r.kernel().node(row.view).unwrap().style.display != exact_kernel::Display::None
    };
    r.collection_feedback(report(&r, 0.0, None)).unwrap();
    r.collection_feedback(report(&r, 0.0, Some(100.0))).unwrap();
    r.act("toggle", vec![]).unwrap();
    assert!(!wrapper_shown(&r, 1) && !wrapper_shown(&r, 3) && wrapper_shown(&r, 2));
    // The host measures the hidden cards' wrappers at nothing.
    let mut f = report(&r, 0.0, Some(100.0));
    for (m, row) in f.measurements.iter_mut().zip(&r.collections()[0].rows) {
        if row.index == 1 || row.index == 3 {
            m.size = 0.0;
        }
    }
    r.collection_feedback(f).unwrap();
    // Cards 0, 2 and 4 lie where CSS's flex row lays the shown ones: 0, 114, 228.
    let at = |r: &Runner<NoData>, i: usize| starts(r).into_iter().find(|s| s.0 == i);
    assert_eq!(
        [0, 2, 4].map(|i| at(&r, i).map(|s| s.1)),
        [Some(0.0), Some(114.0), Some(228.0)]
    );
    // A hidden card, still mounted or let go as rows of no size are, is nothing.
    for i in [1, 3] {
        assert!(at(&r, i).is_none_or(|s| s.2 == 0.0), "card {i}");
    }
    // Shown again, the cards take their gaps back.
    r.act("toggle", vec![]).unwrap();
    r.collection_feedback(report(&r, 0.0, Some(100.0))).unwrap();
    assert!(wrapper_shown(&r, 1) && wrapper_shown(&r, 3));
    assert_eq!(at(&r, 4).map(|s| s.1), Some(4.0 * 114.0));
}

/// @ref LLP 1010 §6.12 — a host measures no wrapper it does not lay out
/// (UIKit skips a hidden view), so a list settles on the rows it displays:
/// a mounted row that is not displayed takes no room and holds nothing back.
#[test]
fn a_list_settles_without_a_measurement_of_a_row_it_does_not_display() {
    let mut r = boot(
        r#"component App
  view
    list virtualized=true display="flex" width=320 height=130 overflow-x="scroll" overflow-y="hidden" estimated-item-width=100 gap=14
      for x in range(1000) key=x
        view width=100 height=100 flex-shrink=0 display=(x == 1 || x == 3 ? "none" : "flex")
"#,
    );
    r.collection_feedback(report(&r, 0.0, None)).unwrap();
    for _ in 0..8 {
        let rows = r.collections()[0].rows.clone();
        let mut f = report(&r, 0.0, Some(100.0));
        f.measurements = (f.measurements.into_iter().zip(&rows))
            .filter(|(_, row)| row.index != 1 && row.index != 3)
            .map(|(m, _)| m)
            .collect();
        r.collection_feedback(f).unwrap();
        if r.collections()[0].live {
            break;
        }
    }
    assert!(r.collections()[0].live, "settled on its displayed rows");
}

/// A short list that opens at its end opens on the report that measures its
/// rows, though they grow its extent: its port is already at the end, and a
/// host sends no other report for a port that does not move.
#[test]
fn a_short_list_opens_at_its_end_on_the_report_that_measures_it() {
    let mut r = boot(
        r#"component App
  view
    list virtualized=true scroll-start="end" width=130 height=320 overflow-y="scroll" estimated-item-height=50
      for x in range(3) key=x
        view width=130 height=60
"#,
    );
    r.collection_feedback(report(&r, 0.0, None)).unwrap();
    assert!(
        !r.collections()[0].live,
        "not live before its rows are measured"
    );
    r.collection_feedback(report(&r, 0.0, Some(60.0))).unwrap();
    assert!(
        r.collections()[0].live,
        "opened and live on the report that measured it"
    );
}

/// A list with a gap that opens at its end opens without a measurement of a
/// row it does not display, which a host reports no size for.
#[test]
fn a_list_opens_at_its_end_without_a_measurement_of_a_row_it_does_not_display() {
    let mut r = boot(
        r#"component App
  view
    list virtualized=true scroll-start="end" display="flex" width=320 height=130 overflow-x="scroll" overflow-y="hidden" estimated-item-width=100 gap=14
      for x in range(1000) key=x
        view width=100 height=100 flex-shrink=0 display=(x == 998 ? "none" : "flex")
"#,
    );
    r.collection_feedback(report(&r, 0.0, None)).unwrap();
    for _ in 0..8 {
        let rows = r.collections()[0].rows.clone();
        let end = rows
            .iter()
            .map(|row| row.start + row.size)
            .fold(0.0, f64::max);
        let mut f = report(&r, (end - 320.0).max(0.0), Some(100.0));
        f.measurements = (f.measurements.into_iter().zip(&rows))
            .filter(|(_, row)| row.index != 998)
            .map(|(m, _)| m)
            .collect();
        r.collection_feedback(f).unwrap();
        if r.collections()[0].live {
            break;
        }
    }
    assert!(rows_include(&r, 998), "the undisplayed row is mounted");
    assert!(
        r.collections()[0].live,
        "opened at its end and live on its displayed rows"
    );
}

fn rows_include(r: &Runner<NoData>, index: usize) -> bool {
    r.collections()[0].rows.iter().any(|row| row.index == index)
}

/// A new gap moves the shown cards, and a hidden card, measured at nothing,
/// takes none.
#[test]
fn a_new_gap_leaves_a_hidden_card_at_nothing() {
    let mut r = boot(
        r#"component App
  state g = 14
  action closer
    g = 4
  view
    list virtualized=true display="flex" width=320 height=130 overflow-x="scroll" overflow-y="hidden" estimated-item-width=100 gap=g
      for x in range(1000) key=x
        view width=100 height=100 flex-shrink=0 display=(x == 1 || x == 3 ? "none" : "flex")
"#,
    );
    r.collection_feedback(report(&r, 0.0, None)).unwrap();
    let measure = |r: &Runner<NoData>| {
        let mut f = report(r, 0.0, Some(100.0));
        for (m, row) in f.measurements.iter_mut().zip(&r.collections()[0].rows) {
            if row.index == 1 || row.index == 3 {
                m.size = 0.0;
            }
        }
        f
    };
    r.collection_feedback(measure(&r)).unwrap();
    let start =
        |r: &Runner<NoData>, i: usize| starts(r).into_iter().find(|s| s.0 == i).map(|s| s.1);
    assert_eq!(start(&r, 4), Some(2.0 * 114.0));
    r.act("closer", vec![]).unwrap();
    // Cards 0 and 2 and their gaps before card 4, and nothing for 1 and 3.
    assert_eq!(start(&r, 4), Some(2.0 * 104.0));
    assert_eq!(start(&r, 6), Some(4.0 * 104.0));
}

#[test]
fn a_vertical_list_lays_out_no_gap() {
    let r = boot(
        r#"component App
  view
    list virtualized=true height=300 estimated-item-height=50 gap=0
      for x in range(100) key=x
        view height=50
"#,
    );
    assert_eq!(r.collections()[0].total_extent, 5000.0);
}

/// A list whose mounted rows are all undisplayed shows no row an edit could
/// move: it is live only once a report measures a displayed row in its port.
#[test]
fn a_list_of_undisplayed_rows_is_live_only_once_a_row_shows() {
    let mut r = boot(
        r#"component App
  state shown = false
  action reveal
    shown = true
  view
    list virtualized=true display="flex" width=320 height=130 overflow-x="scroll" overflow-y="hidden" estimated-item-width=100 gap=14
      for x in range(20) key=x
        view width=100 height=100 flex-shrink=0 display=(shown ? "flex" : "none")
"#,
    );
    for _ in 0..5 {
        r.collection_feedback(report(&r, 0.0, None)).unwrap();
    }
    assert!(!r.collections()[0].live, "no row shows");
    r.act("reveal", vec![]).unwrap();
    for _ in 0..6 {
        r.collection_feedback(report(&r, 0.0, Some(100.0))).unwrap();
        if r.collections()[0].live {
            break;
        }
    }
    assert!(r.collections()[0].live, "live once a measured row shows");
}

/// A row with no extent of its own, or a port that lies in the gap between
/// rows, shows no row: the gap after a row is not the row.
#[test]
fn a_gap_alone_in_the_port_shows_no_row() {
    let mut r = boot(
        r#"component App
  view
    list virtualized=true display="flex" width=320 height=130 overflow-x="scroll" overflow-y="hidden" estimated-item-width=100 gap=14
      for x in range(20) key=x
        view width=0 height=100 flex-shrink=0
"#,
    );
    for _ in 0..6 {
        r.collection_feedback(report(&r, 0.0, Some(0.0))).unwrap();
    }
    assert!(!r.collections()[0].live, "rows of no extent show nothing");
    let mut r = boot(
        r#"component App
  view
    list virtualized=true display="flex" width=320 height=130 overflow-x="scroll" overflow-y="hidden" estimated-item-width=100 gap=400
      for x in range(20) key=x
        view width=100 height=100 flex-shrink=0
"#,
    );
    for _ in 0..6 {
        r.collection_feedback(report(&r, 110.0, Some(100.0)))
            .unwrap();
    }
    assert!(
        !r.collections()[0].live,
        "a port inside the gap after the first row shows no row"
    );
}

/// A list that opens at its end opens only on a port with a size: a report of
/// no port at the estimated end is not where its rows are.
#[test]
fn a_list_opens_at_its_end_only_on_a_port_with_a_size() {
    let mut r = boot(
        r#"component App
  view
    list virtualized=true scroll-start="end" width=130 height=320 overflow-y="scroll" estimated-item-height=50
      for x in range(3) key=x
        view width=130 height=60
"#,
    );
    for size in [None, Some(60.0)] {
        // At the estimated end, as a port of no size is there
        let end = r.collections()[0].total_extent;
        let mut f = report(&r, end, size);
        f.port_main = 0.0;
        r.collection_feedback(f).unwrap();
    }
    assert!(
        r.collections()[0].pending,
        "still opening on a port of no size"
    );
    for _ in 0..6 {
        r.collection_feedback(report(&r, 0.0, Some(60.0))).unwrap();
        if !r.collections()[0].pending {
            break;
        }
    }
    assert!(
        !r.collections()[0].pending,
        "opened once its port has a size and its rows are measured"
    );
}

const EXTENT_OVERFLOW: &str = "collection height exceeds finite geometry";

fn assert_collection_refusal(
    error: crate::RunnerError,
    reason: &str,
    site: NodesId,
    view: Option<ViewId>,
) -> ViewId {
    let crate::RunnerError::Instance(InstanceError::Collection {
        message,
        view: Some((actual_view, actual_site)),
    }) = error
    else {
        panic!("expected a located collection refusal, got {error:?}");
    };
    assert_eq!(message, reason);
    assert_eq!(actual_site, site);
    if let Some(view) = view {
        assert_eq!(actual_view, view);
    }
    actual_view
}

#[test]
fn creation_refusals_name_the_list() {
    let vertical = "estimated-item-height=estimate";
    for (estimate, count, options, reason) in [
        (
            "0",
            1,
            vertical,
            "estimated item height must be positive and finite",
        ),
        ("1e308", 3, vertical, EXTENT_OVERFLOW),
        ("1e40", 100, vertical, EXTENT_OVERFLOW),
        (
            "1e308",
            1,
            "display=\"flex\" overflow-x=\"scroll\" overflow-y=\"hidden\" estimated-item-width=estimate gap=gapSize",
            "row height must be finite and nonnegative",
        ),
    ] {
        let plan = contract::compile(&format!(
            r#"component App
  state estimate = {estimate}
  state gapSize = 1e308
  view
    list virtualized=true initial-item-count=1 height=100 {options}
      for x in range({count}) key=x
        view width=40 height=40 flex-shrink=0
"#,
        ))
        .unwrap();
        let error = Runner::boot(
            plan,
            NoData,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .err()
        .expect("list creation should fail");
        assert_collection_refusal(error, reason, NodesId(0), Some(1));
    }
}

#[test]
fn update_refusals_name_the_list() {
    // A new estimate can overflow an unmounted segment on resize. A data
    // update can overflow the index before it gets to spacer generation.
    for (estimate, rows, action) in [("40", "100", "resize"), ("1e308", "count", "grow")] {
        let mut r = boot(&format!(
            r#"component App
  state estimate = {estimate}
  state count = 1
  action resize
    estimate = 1e40
  action grow
    count = 3
  view
    list virtualized=true initial-item-count=1 estimated-item-height=estimate height=100
      for x in range({rows}) key=x
        text `${{x}}`
"#,
        ));
        let view = r.collections()[0].view;
        let error = r.act(action, vec![]).expect_err("list update should fail");
        assert_collection_refusal(
            error,
            EXTENT_OVERFLOW,
            r.plan_site_of(view).unwrap(),
            Some(view),
        );
        assert!(matches!(
            r.act(action, vec![]),
            Err(crate::RunnerError::Poisoned)
        ));
    }
}

#[test]
fn typography_invalidation_refusal_names_the_list() {
    let mut r = boot(
        r#"component App
  state estimate = 40
  state size = 16
  action resize
    estimate = 1e308
  action retype
    size = 20
  view
    list virtualized=true estimated-item-height=estimate height=200 font-size=size
      for x in range(3) key=x
        text `${x}`
"#,
    );
    let view = r.collections()[0].view;
    let site = r.plan_site_of(view).unwrap();
    for _ in 0..2 {
        let mut feedback = report(&r, 0.0, Some(0.0));
        feedback.port_main = 200.0;
        assert_eq!(feedback.measurements.len(), 3);
        feedback.measurements[2].size = 40.0;
        r.collection_feedback(feedback).unwrap();
    }
    r.act("resize", vec![]).unwrap();
    let error = r
        .act("retype", vec![])
        .expect_err("invalidated heights overflow");
    assert_collection_refusal(error, EXTENT_OVERFLOW, site, Some(view));
}

#[test]
fn nested_restoration_refusal_names_the_inner_list() {
    // A fully mounted bootstrap creates no spacer. Restoration checks the native extent.
    let mut r = boot(
        r#"component App
  state estimate = 40
  action blow
    estimate = 2e37
  view
    list virtualized=true estimated-item-height=100 height=320
      for outer in range(100) key=outer
        column height=100
          if outer == 0
            list virtualized=true initial-item-count=32 estimated-item-height=estimate height=80
              for x in range(32) key=x
                text `${x}`
"#,
    );
    let inner = r
        .collections()
        .into_iter()
        .find(|c| c.parent.is_some())
        .unwrap();
    let inner_site = r.plan_site_of(inner.view).unwrap();
    let mut feedback = report(&r, 160.0, None);
    feedback.view = inner.view;
    feedback.revision = inner.revision;
    feedback.scroll_sequence = inner.scroll_sequence + 1;
    feedback.port_main = 80.0;
    r.collection_feedback(feedback).unwrap();
    r.collection_feedback(report(&r, 3000.0, None)).unwrap();
    assert!(r.collection(inner.view).is_none());
    assert!(r.kept_positions_json().contains("\"key\":\"n:"));
    r.act("blow", vec![]).unwrap();
    let outer_view = r.collections()[0].view;
    let err = r.collection_feedback(report(&r, 0.0, None)).err().unwrap();
    let restored_view = assert_collection_refusal(err, EXTENT_OVERFLOW, inner_site, None);
    assert_ne!(restored_view, outer_view);
    assert_ne!(restored_view, inner.view);
}

#[test]
fn traversal_refusals_name_the_collection_being_operated_on() {
    use crate::instance::rare::ListState;

    // Revision overflow exercises exits that otherwise need a failed index
    // mutation. The document read has its own consistency checks.
    for operation in [
        "measure", "feedback", "wake", "reveal", "seek", "edit", "snap", "document",
    ] {
        let mut h = Harness::new(100, false, false);
        let view = h.snapshot().view;
        let Child::Node(node) = &mut h.tree.children[0] else {
            panic!("expected the list at the root");
        };
        let site = node.node;
        let collection = node.collection_mut().unwrap();
        collection.revision = u64::MAX;
        let mut u = Update::new(env_with(&h.plan, &h.slots, h.strings), &h.sites, &mut h.ids);
        let mut reason = "collection generation exhausted";
        let error = match operation {
            "measure" => {
                h.kernel
                    .compute_layout(view, exact_kernel::Offer::definite(640.0, 320.0))
                    .unwrap();
                h.tree.measure_laid_out(&mut u, &h.kernel).unwrap_err()
            }
            "feedback" => {
                let mut feedback = h.feedback(1600.0);
                feedback.revision = u64::MAX;
                h.try_send_filled(feedback, CollectionFill::default())
                    .unwrap_err()
            }
            "wake" => h.tree.wake_collection_edge(view).unwrap_err(),
            "reveal" => h
                .tree
                .reveal_collection_index(&mut u, view, 90)
                .unwrap_err(),
            "seek" => h
                .tree
                .scroll_into_view(
                    &mut u,
                    &IntoView {
                        list: String::new(),
                        view: Some(view),
                        row: None,
                        key: Value::Number(90.0),
                        block: Align::Start,
                        inline: Align::Nearest,
                        smooth: false,
                        offset: None,
                    },
                    &mut None,
                )
                .unwrap_err(),
            "edit" => h
                .tree
                .edit_collection(view, &mut u, |c, _, _| c.bump_revision())
                .unwrap_err(),
            "document" => {
                collection.children.push(0);
                reason = "a list child is neither a spacer nor a row";
                ListState::document_children(collection, &h.plan)
                    .err()
                    .unwrap()
            }
            "snap" => {
                reason = "scroll geometry must be finite and nonnegative";
                h.tree
                    .collection_snap(&mut u, &h.kernel, view, [f64::NAN, 1.0, 0.0, 1.0, 1.0])
                    .unwrap_err()
            }
            _ => unreachable!(),
        };
        assert_eq!(
            error,
            InstanceError::Collection {
                message: reason.into(),
                view: Some((view, site))
            },
            "{operation}"
        );
    }
}

/// Before the kernel has a mounted row's box, a jump reads its margins from
/// its bindings and the `@media` rows that matched: a logical pair where the
/// row's own direction places it.
#[test]
fn a_jump_reads_a_logical_margin_where_the_rows_direction_places_it() {
    let jump = |row: &str| {
        let source = format!("component App\n  view\n    list virtualized=true display=\"flex\" width=320 height=100 estimated-item-width=150\n      for n in range(40) key=n\n        view width=130 height=100 {row}\n");
        let mut h = Harness::from_parts(contract::compile(&source).unwrap(), vec![]);
        h.send(h.feedback(0.0));
        let view = h.snapshot().view;
        let mut ids = Ids::default();
        let mut u = Update::new(env_with(&h.plan, &h.slots, h.strings), &h.sites, &mut ids);
        let request = IntoView {
            list: String::new(),
            view: Some(view),
            row: None,
            key: Value::Number(1.0),
            block: Align::Start,
            inline: Align::Start,
            smooth: false,
            offset: None,
        };
        h.tree
            .scroll_into_view(&mut u, &request, &mut None)
            .unwrap();
        h.snapshot().correction.map(|c| c.offset)
    };
    let rtl = |margin: &str| jump(&format!("direction=\"rtl\" {margin}"));
    assert_eq!(rtl("margin-inline-start=20"), Some(150.0));
    assert_eq!(rtl("margin-right=20"), Some(150.0));
    assert_eq!(rtl("margin-inline-end=20"), rtl("margin-left=20"));
    let media = "\n          @media (max-width: 100000px)\n            direction=\"rtl\"";
    assert_eq!(jump(&format!("margin-inline-start=20{media}")), Some(150.0));
    assert_eq!(
        jump(&format!("margin-inline-end=20{media}")),
        rtl("margin-left=20")
    );
}

#[test]
fn detached_kernel_and_trailing_byte_feedback_refusals_keep_view_and_site() {
    let plan = contract::compile(STRIP).unwrap();
    let mut detached = Runner::boot(
        plan.clone(),
        NoData,
        Kernel::detached(),
        Default::default(),
        "/",
    )
    .unwrap();
    let valid = report(&detached, 0.0, None);
    let view = valid.view;
    let site = detached.plan_site_of(view).unwrap();
    let suffix = format!(" in view {view} (site {})", site.0);

    let nan_err = detached
        .collection_feedback(CollectionFeedback {
            port_main: f64::NAN,
            ..valid.clone()
        })
        .unwrap_err();
    assert_eq!(
        format!("{nan_err:?}"),
        format!("Instance(Collection(\"invalid collection feedback\")){suffix}")
    );

    let mut trailing = valid.encode().unwrap();
    trailing.push(0);
    let trailing_err = detached.collection_feedback_bytes(&trailing).unwrap_err();
    assert_eq!(
        format!("{trailing_err:?}"),
        format!("Instance(Collection(\"malformed collection feedback\")){suffix}")
    );

    let mut attached = boot(STRIP);
    let attached_valid = report(&attached, 0.0, None);
    let attached_view = attached_valid.view;
    let attached_site = attached.plan_site_of(attached_view).unwrap();
    let mut attached_trailing = attached_valid.encode().unwrap();
    attached_trailing.push(0);
    let err = attached
        .collection_feedback_bytes(&attached_trailing)
        .unwrap_err();
    assert_eq!(
        format!("{err:?}"),
        format!(
            "Instance(Collection(\"malformed collection feedback\")) in view {attached_view} (site {})",
            attached_site.0
        )
    );
}

#[test]
fn in_collection_row_reads_virtualized_value_not_presence() {
    let rows_for = |outer_virt: bool| {
        let outer_est = if outer_virt {
            " estimated-item-height=250"
        } else {
            ""
        };
        let source = format!(
            "component App\n  state items = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20]\n  view\n    list virtualized={outer_virt} height=600{outer_est}\n      for row in [1] key=row\n        list virtualized=true height=200 estimated-item-height=50\n          for item in items key=item\n            text \"${{item}}\"\n"
        );
        let r = boot(&source);
        let inner = r.collections().into_iter().last().unwrap();
        inner.rows.len()
    };
    // Inside a virtualized outer list, bootstrap rows cap to ceil(200/50) + 1 = 5.
    assert_eq!(rows_for(true), 5);
    // Inside a `virtualized=false` outer list, the default bootstrap extent applies
    // (ceil(512/50) = 11) rather than the nested collection-row cap.
    assert_eq!(rows_for(false), 11);
}

#[test]
fn scroll_restoration_evaluates_in_plan_binding_order_with_other_options() {
    let make_trapping = |source: &str, targets: &[(exact_plan::BindingKind, u16)]| {
        let mut plan = contract::compile(source).unwrap();
        let trap = plan
            .bindings
            .iter()
            .find(|b| {
                b.kind == exact_plan::BindingKind::Style
                    && b.id == exact_kernel::StyleId::Opacity as u16
            })
            .expect("opacity binding holding trap expression")
            .expr;
        for b in plan.bindings.to_mut().iter_mut() {
            if targets.contains(&(b.kind, b.id)) {
                b.expr = trap;
            }
        }
        plan
    };

    let plan = make_trapping(
        "component App\n  state bad = -1\n  view\n    list virtualized=true height=200 scroll-restoration=\"manual\" estimated-item-height=40 opacity=(range(bad).length)\n      for x in [1, 2] key=x\n        text `${x}`\n",
        &[
            (exact_plan::BindingKind::Prop, exact_kernel::PropId::ScrollRestoration as u16),
            (exact_plan::BindingKind::Prop, exact_kernel::PropId::EstimatedItemHeight as u16),
        ],
    );
    let err = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .err()
    .expect("expected boot error");
    let text = format!("{err:?}");
    assert!(
        text.contains("list option scrollRestoration"),
        "scroll-restoration before estimated-item-height must trap first: {text}"
    );

    let swapped = make_trapping(
        "component App\n  state bad = -1\n  view\n    list virtualized=true height=200 scroll-behavior=\"smooth\" scroll-restoration=\"manual\" opacity=(range(bad).length)\n      for x in [1, 2] key=x\n        text `${x}`\n",
        &[
            (exact_plan::BindingKind::Style, exact_kernel::StyleId::ScrollBehavior as u16),
            (exact_plan::BindingKind::Prop, exact_kernel::PropId::ScrollRestoration as u16),
        ],
    );
    let err = Runner::boot(
        swapped,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .err()
    .expect("expected boot error");
    let text = format!("{err:?}");
    assert!(
        text.contains("list option scroll-behavior"),
        "scroll-behavior before scroll-restoration must trap first: {text}"
    );
}
