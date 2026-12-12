//! `visiblerangechange` on `list virtualized=true` (expo/exact#3127):
//! compile-time typing, placement refusals, half-open `[start, end)` geometry,
//! zero-commit sub-row travel, empty lists, resize, measurements, fixed content,
//! gaps, keep-mounted/overscan exclusion, covered routes, and quiet-travel bounds.
use crate::source::{boxed, Source};
use exact_kernel::Kernel;
use exact_plan::{EventKind, Value};
use exact_runner::{CollectionFeedback, RowMeasurement, Runner};
use std::process::Command;

#[test]
fn visiblerangechange_requires_a_virtualized_list_and_two_numeric_params() {
    for node in [
        "list",
        "list virtualized=false",
        "list virtualized=enabled",
        "view",
        "scroll",
        "column",
        "view virtualized=true",
    ] {
        let source = format!(
            "component App\n  state enabled = true\n  action shown(s: number, e: number)\n    let n = s + e\n  view\n    {node} visiblerangechange=shown height=320\n      for x in [1, 2] key=x\n        text `${{x}}`\n"
        );
        let error = contract::compile(&source).expect_err(&source);
        assert_eq!(error.id, "lower-list-virtualized", "{error}");
        assert!(
            error.message.contains("list virtualized=true"),
            "missing placement hint: {error}"
        );
    }

    // Wrong arity (0, 1, or 3 params without captured args) is refused with payload names.
    for action in [
        "action shown\n    let n = 0",
        "action shown(s: number)\n    let n = s",
        "action shown(a: number, b: number, c: number)\n    let n = a + b + c",
    ] {
        let source = format!(
            "component App\n  {action}\n  view\n    list virtualized=true height=320 visiblerangechange=shown\n      for x in [1, 2] key=x\n        text `${{x}}`\n"
        );
        let error = contract::compile(&source).expect_err(&source);
        assert_eq!(error.id, "analyze-handler-arity", "{error}");
        assert!(
            error.message.contains("`start` (number), `end` (number)"),
            "{error}"
        );
    }

    // Non-numeric payload parameter is refused.
    let bad_type = r#"component App
  action shown(s: string, e: number)
    let n = e
  view
    list virtualized=true height=320 visiblerangechange=shown
      for x in [1, 2] key=x
        text `${x}`
"#;
    let error = contract::compile(bad_type).expect_err("string param refused");
    assert_eq!(error.id, "type-handler-payload", "{error}");

    // Untyped params infer as (number, number); captured leading args work on vertical and horizontal lists.
    for list in [
        r#"list virtualized=true height=320 visiblerangechange=shown"#,
        r#"list virtualized=true display="flex" height=120 overflow-x="scroll" overflow-y="hidden" visiblerangechange=shown"#,
    ] {
        let inferred = format!(
            "component App\n  state total = 0\n  action shown(s, e)\n    total = s + e\n  view\n    {list}\n      for x in [1, 2] key=x\n        text `${{x}}`\n"
        );
        let plan = contract::compile(&inferred).unwrap();
        assert!(
            plan.handlers
                .iter()
                .any(|h| h.event == EventKind::Visiblerangechange),
            "plan must emit EventKind::Visiblerangechange"
        );
    }

    let captured = r#"component App
  state tag = ""
  state span = 0
  action shown(id: string, s: number, e: number)
    tag = id
    span = e - s
  view
    list virtualized=true height=320 visiblerangechange=shown("grid")
      for x in [1, 2] key=x
        text `${x}`
"#;
    contract::compile(captured).unwrap();

    // `contract vocab visiblerangechange` documents the placement and signature.
    let bin = env!("CARGO_BIN_EXE_contract");
    let text = Command::new(bin)
        .args(["vocab", "visiblerangechange"])
        .output()
        .unwrap();
    assert!(text.status.success());
    let stdout = String::from_utf8(text.stdout).unwrap();
    assert!(stdout.contains("list virtualized=true"), "{stdout}");
    assert!(stdout.contains("start: number, end: number"), "{stdout}");
    let json_out = Command::new(bin)
        .args(["vocab", "--json", "visiblerangechange"])
        .output()
        .unwrap();
    assert!(json_out.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(doc["attribute"]["event"], "visiblerangechange");
    assert_eq!(doc["attribute"]["params"][0]["name"], "start");
    assert_eq!(doc["attribute"]["params"][1]["name"], "end");
}

fn boot(source: &str) -> Runner<Source> {
    Runner::boot(
        contract::compile(source).unwrap(),
        boxed(()),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn slot(r: &Runner<Source>, name: &str) -> Value {
    r.slot(name)
        .unwrap_or_else(|| panic!("missing slot {name}"))
        .clone()
}

fn num(r: &Runner<Source>, name: &str) -> f64 {
    slot(r, name).as_number().unwrap()
}

fn send_report(
    r: &mut Runner<Source>,
    seq: u64,
    offset: f64,
    port_main: f64,
    row_size: impl Fn(usize) -> f64,
) -> exact_runner::Advanced {
    let snap = r.collections().remove(0);
    let measurements = snap
        .rows
        .iter()
        .map(|row| RowMeasurement {
            view: row.view,
            epoch: row.epoch,
            size: row_size(row.index),
        })
        .collect();
    r.collection_feedback(CollectionFeedback {
        view: snap.view,
        revision: snap.revision,
        scroll_sequence: seq,
        offset,
        port_main,
        port_cross: 400.0,
        cross: 400.0,
        padding: [0.0; 2],
        measurements,
        focus_view: None,
        interaction_view: None,
    })
    .unwrap()
}

const GRID_4000: &str = r#"component App
  state start = -1
  state end = -1
  state calls = 0
  state tag = ""
  state count = 4000
  action shown(label: string, s: number, e: number)
    tag = label
    start = s
    end = e
    calls = calls + 1
  action setCount(n: number)
    count = n
  view
    column
      button press=setCount(0) testId="clear"
        text "clear"
      button press=setCount(2) testId="two"
        text "two"
      button press=setCount(10) testId="ten"
        text "ten"
      list id="grid" virtualized=true height=850 estimated-item-height=170 keep-mounted=[0, 3999] visiblerangechange=shown("grid")
        for r in range(count) key=r
          row height=170
            text `${r}`
"#;

#[test]
fn grid_4000_sub_row_scroll_does_zero_work_and_cross_row_reports_exact_half_open_range() {
    let mut r = boot(GRID_4000);
    // Before first port: never fired.
    assert_eq!(num(&r, "calls"), 0.0);

    // First port (850 = 5 * 170): fires once with (0, 5), excluding overscan and keep-mounted row 3999.
    let first = send_report(&mut r, 1, 0.0, 850.0, |_| 170.0);
    assert!(first.error.is_none());
    assert_eq!(slot(&r, "tag"), Value::str("grid"));
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "calls")),
        (0.0, 5.0, 1.0)
    );
    // Measure the overscan rows mounted by report #1 at the same height: list becomes live,
    // no extra visiblerangechange fires, and quiet-travel bounds appear on CollectionWindow.
    let settle = send_report(&mut r, 2, 0.0, 850.0, |_| 170.0);
    assert!(settle.error.is_none());
    assert_eq!(num(&r, "calls"), 1.0);
    let snap = r.collections().remove(0);
    assert!(
        snap.rows.iter().any(|row| row.index == 3999),
        "keep-mounted row 3999 is mounted but excluded from visible range"
    );
    assert!(
        snap.rows.len() > 5,
        "overscan rows are mounted but excluded from visible range"
    );
    // Verify quiet-travel bounds on CollectionWindow at offset 0: (-170, 0].
    let win = snap.window.expect("live measured window");
    assert_eq!(win.visible_range, Some([-170.0, 0.0]));
    assert_eq!(win.visible_range_mask, 1);

    // Repeat identical report: no change, 0 commits, 0 calls.
    let dup = send_report(&mut r, 3, 0.0, 850.0, |_| 170.0);
    assert!(dup.receipts.is_empty());
    assert_eq!(num(&r, "calls"), 1.0);

    // Scroll 1 px: row 5 enters -> (0, 6); row 10 enters overscan.
    let entered = send_report(&mut r, 4, 1.0, 850.0, |_| 170.0);
    assert!(entered.error.is_none());
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "calls")),
        (0.0, 6.0, 2.0)
    );
    // Measure newly mounted overscan row 10 at its estimate (no extra visiblerangechange),
    // establishing the quiet-travel window (0, 170) with mask 3.
    let measured_overscan = send_report(&mut r, 5, 1.0, 850.0, |_| 170.0);
    assert!(measured_overscan.error.is_none());
    assert_eq!(num(&r, "calls"), 2.0);
    let win = r.collections().remove(0).window.expect("quiet window");
    assert_eq!(win.visible_range, Some([0.0, 170.0]));
    assert_eq!(win.visible_range_mask, 3);

    // 50 sub-row scroll steps inside (0, 170): ZERO action calls and ZERO runner commits!
    for step in 0..50 {
        let offset = 2.0 + step as f64 * 3.3;
        let adv = send_report(&mut r, 6 + step as u64, offset, 850.0, |_| 170.0);
        assert!(
            adv.receipts.is_empty(),
            "sub-row scroll at offset {offset} must produce 0 runner commits"
        );
    }
    assert_eq!(num(&r, "calls"), 2.0);

    // Cross row 0's end at offset 170: row 0 leaves -> (1, 6).
    let left = send_report(&mut r, 60, 170.0, 850.0, |_| 170.0);
    assert!(left.error.is_none());
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "calls")),
        (1.0, 6.0, 3.0)
    );

    // Jump deep into the 4,000-row grid: offset = 2000 * 170 = 340,000 -> (2000, 2005).
    let deep = send_report(&mut r, 61, 340_000.0, 850.0, |_| 170.0);
    assert!(deep.error.is_none());
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "calls")),
        (2000.0, 2005.0, 4.0)
    );

    // Resize port at same offset: 850 -> 510 (3 rows) -> (2000, 2003).
    let shrunk = send_report(&mut r, 62, 340_000.0, 510.0, |_| 170.0);
    assert!(shrunk.error.is_none());
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "calls")),
        (2000.0, 2003.0, 5.0)
    );

    // Row measurement change: rows shrink from 170 to 85 -> 6 rows fit in 510 px!
    // Reset to offset 0 first so anchor stays at 0.
    let _ = send_report(&mut r, 63, 0.0, 510.0, |_| 170.0);
    assert_eq!((num(&r, "start"), num(&r, "end")), (0.0, 3.0));
    let measured = send_report(&mut r, 64, 0.0, 510.0, |_| 85.0);
    assert!(measured.error.is_none());
    assert_eq!((num(&r, "start"), num(&r, "end")), (0.0, 6.0));
}

#[test]
fn empty_list_reports_zero_zero_once_and_data_changes_request_and_fire_updates() {
    let source = GRID_4000.replace("state count = 4000", "state count = 0");
    let mut r = boot(&source);
    assert_eq!(num(&r, "calls"), 0.0);

    // First port on empty list fires (0, 0) once.
    send_report(&mut r, 1, 0.0, 850.0, |_| 170.0);
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "calls")),
        (0.0, 0.0, 1.0)
    );

    // Another report on empty list fires nothing.
    let repeat = send_report(&mut r, 2, 0.0, 850.0, |_| 170.0);
    assert!(repeat.receipts.is_empty());
    assert_eq!(num(&r, "calls"), 1.0);

    let press = |r: &mut Runner<Source>, id: &str| {
        let view = r
            .kernel()
            .node_by_key(r.kernel().find_by_test_id(id)[0])
            .unwrap()
            .id;
        r.dispatch(view, exact_runner::Event::Press).unwrap();
    };

    // Data grows 0 -> 10: snapshot.pending asks for report, next report fires (0, 5).
    press(&mut r, "ten");
    assert!(
        r.collections()[0].pending,
        "data change that moves range owes a report"
    );
    assert!(r.collections()[0].window.is_none());
    send_report(&mut r, 3, 0.0, 850.0, |_| 170.0);
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "calls")),
        (0.0, 5.0, 2.0)
    );
    assert!(!r.collections()[0].pending);

    // Data shrinks 10 -> 2: snapshot.pending asks for report, next report fires (0, 2).
    press(&mut r, "two");
    assert!(r.collections()[0].pending);
    send_report(&mut r, 4, 0.0, 850.0, |_| 170.0);
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "calls")),
        (0.0, 2.0, 3.0)
    );

    // Data clears 2 -> 0: snapshot.pending asks for report, next report fires (0, 0).
    press(&mut r, "clear");
    assert!(r.collections()[0].pending);
    send_report(&mut r, 5, 0.0, 850.0, |_| 170.0);
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "calls")),
        (0.0, 0.0, 4.0)
    );
}

#[test]
fn fixed_lead_and_trail_and_horizontal_gap_are_excluded_from_visible_range() {
    let fixed_src = r#"component App
  state start = -1
  state end = -1
  state calls = 0
  action shown(s: number, e: number)
    start = s
    end = e
    calls = calls + 1
  view
    list virtualized=true appearance="none" height=400 estimated-item-height=100 visiblerangechange=shown
      box height=500
        text "Lead"
      for i in range(5) key=i
        box height=100
          text `${i}`
      box height=500
        text "Trail"
"#;
    let mut r = boot(fixed_src);
    let report_fixed = |r: &mut Runner<Source>, seq: u64, offset: f64| {
        let snap = r.collections().remove(0);
        let mut measurements: Vec<RowMeasurement> = snap
            .rows
            .iter()
            .map(|row| RowMeasurement {
                view: row.view,
                epoch: row.epoch,
                size: 100.0,
            })
            .collect();
        for fixed in &snap.fixed {
            measurements.push(RowMeasurement {
                view: fixed.view,
                epoch: 1,
                size: 500.0,
            });
        }
        r.collection_feedback(CollectionFeedback {
            view: snap.view,
            revision: snap.revision,
            scroll_sequence: seq,
            offset,
            port_main: 400.0,
            port_cross: 300.0,
            cross: 300.0,
            padding: [0.0; 2],
            measurements,
            focus_view: None,
            interaction_view: None,
        })
        .unwrap()
    };

    // Port [0, 400) is wholly inside the 500 px lead -> (0, 0).
    report_fixed(&mut r, 1, 0.0);
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "calls")),
        (0.0, 0.0, 1.0)
    );
    // Port [200, 600) overlaps 100 px of row 0 [500, 600) -> (0, 1).
    report_fixed(&mut r, 2, 200.0);
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "calls")),
        (0.0, 1.0, 2.0)
    );
    // Port [1000, 1400) is wholly inside the 500 px trail [1000, 1500) -> (0, 0).
    report_fixed(&mut r, 3, 1000.0);
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "calls")),
        (0.0, 0.0, 3.0)
    );

    // Horizontal list with column-gap=20 and 100 px cards (stride 120):
    let horiz_src = r#"component App
  state start = -1
  state end = -1
  state calls = 0
  action shown(s: number, e: number)
    start = s
    end = e
    calls = calls + 1
  view
    list virtualized=true display="flex" height=100 width=110 column-gap=20 estimated-item-width=100 overflow-x="scroll" overflow-y="hidden" visiblerangechange=shown
      for i in range(5) key=i
        box width=100 height=100
          text `${i}`
"#;
    let mut h = boot(horiz_src);
    // [0, 110) shows row 0 [0, 100) + 10 px of gap -> (0, 1).
    send_report(&mut h, 1, 0.0, 110.0, |_| 100.0);
    assert_eq!((num(&h, "start"), num(&h, "end")), (0.0, 1.0));
    // [105, 115) in a 10 px port sits wholly inside the gap [100, 120) -> (0, 0).
    send_report(&mut h, 2, 105.0, 10.0, |_| 100.0);
    assert_eq!((num(&h, "start"), num(&h, "end")), (0.0, 0.0));
    // [105, 130) skips row 0 (ends at 100) and intersects row 1 [120, 220) -> (1, 2).
    send_report(&mut h, 3, 105.0, 25.0, |_| 100.0);
    assert_eq!((num(&h, "start"), num(&h, "end")), (1.0, 2.0));
}

#[test]
fn covered_route_holds_visiblerangechange_and_edges_coexist() {
    let source = r#"routes nav
  home "/"
    detail "/detail"
component App
  state start = -1
  state end = -1
  state ranges = 0
  state starts = 0
  state ends = 0
  action shown(s: number, e: number)
    start = s
    end = e
    ranges = ranges + 1
  action onStart
    starts = starts + 1
  action onEnd
    ends = ends + 1
  action goDetail
    nav = push(nav, "/detail")
  action goBack
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}`
          if e.name == "home"
            button press=goDetail testId="open"
              text "open"
            list virtualized=true height=320 estimated-item-height=100 visiblerangechange=shown reachstart=onStart reachend=onEnd
              for i in range(4) key=i
                text `${i}` height=100
          if e.name == "detail"
            button id="back" press=goBack testId="back"
              text "back"
"#;
    let mut r = boot(source);
    let press = |r: &mut Runner<Source>, id: &str| {
        let view = r
            .kernel()
            .node_by_key(r.kernel().find_by_test_id(id)[0])
            .unwrap()
            .id;
        r.dispatch(view, exact_runner::Event::Press).unwrap();
    };

    // Push detail route BEFORE the home list gets its first port.
    press(&mut r, "open");
    send_report(&mut r, 1, 0.0, 320.0, |_| 100.0);
    assert_eq!(
        num(&r, "ranges"),
        0.0,
        "covered route holds visiblerangechange"
    );
    assert_eq!(num(&r, "starts"), 0.0, "covered route holds reachstart");

    // Pop back to home: wake bumps revision, next report fires visiblerangechange AND reachstart
    // (stateful reachstart defers reachend to the following settled report).
    press(&mut r, "back");
    assert!(r.collections()[0].pending);
    send_report(&mut r, 2, 0.0, 320.0, |_| 100.0);
    assert_eq!(
        (num(&r, "start"), num(&r, "end"), num(&r, "ranges")),
        (0.0, 4.0, 1.0)
    );
    assert_eq!(num(&r, "starts"), 1.0);
    assert_eq!(num(&r, "ends"), 0.0);
    send_report(&mut r, 3, 0.0, 320.0, |_| 100.0);
    assert_eq!(
        (num(&r, "ranges"), num(&r, "starts"), num(&r, "ends")),
        (1.0, 1.0, 1.0)
    );
}
