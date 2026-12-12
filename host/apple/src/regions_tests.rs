//! The layout regions as the Apple host sets them (LLP 1123 D10): a node
//! that reads one is re-sent and laid out again when the host reports them.

use super::Host;
use crate::host::OwnerReports;
use exact_kernel::MonospaceMeasurer;
use exact_runner::{DataError, DataSource};

struct NoData;
impl DataSource for NoData {
    fn query(
        &mut self,
        name: &str,
        _: &[exact_runner::Value],
    ) -> Result<exact_runner::Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}

/// The x of the child inside `test_id`: its parent's left padding.
fn padding_left(h: &Host<NoData>, test_id: &str) -> f32 {
    let kernel = h.runner().kernel();
    let child = kernel
        .node_by_key(kernel.find_by_test_id(&format!("{test_id}-child"))[0])
        .unwrap();
    child.frame.x
}

#[test]
fn the_host_sets_the_regions_and_the_readers_lay_out_again() {
    let source = r#"component App
  view
    column width="100%" height="100%"
      column testId="route" width="100%" height="100%" -exact-safe-area-ignore="container"
        column testId="margins" width="100%" padding-left="var(--exact-layout-margins-inset-left, 0px)"
          column testId="margins-child" height=10
        column testId="plain" width="100%" padding-left=4
          column testId="plain-child" height=10
"#;
    let plan = contract::compile(source).unwrap().encode();
    let (mut h, _) = Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        400.,
        800.,
    )
    .unwrap();
    // `set_regions` keeps the wire slot on `Env` for agent facts and validates length 20.
    let mut flat = [0f32; 20];
    flat[4 + 3] = 20.;
    let regions = Host::<NoData>::regions_from(&flat);
    assert_eq!(regions.map(|r| r[1][3]), Some(20.));
    let _ = h.set_regions(regions);
    assert_eq!(h.runner().kernel().env().regions, regions);
    let _ = h.set_regions(None);
    assert_eq!(h.runner().kernel().env().regions, None);
    assert_eq!(
        Host::<NoData>::regions_from(&flat[..19]),
        None,
        "only twenty is a report"
    );
    // Live layout margins come through `OwnerUpdate.margins` (LLP 1123 D2, D8, D10):
    // a box reading `var(--exact-layout-margins-inset-left)` lays out again when they change.
    let route = {
        let k = h.runner().kernel();
        k.node_by_key(k.find_by_test_id("route")[0]).unwrap().id
    };
    let block = exact_kernel::HostBlock {
        tactic: Default::default(),
        width: exact_kernel::BlockAxis::Is(400.0),
        height: exact_kernel::BlockAxis::Is(800.0),
    };
    let update = exact_kernel::OwnerUpdate {
        band: Some([0., 0., 34., 6.]),
        margins: Some(exact_kernel::OwnerMargins {
            root: [0., 0., 34., 20.],
            plain: [0., 0., 0., 16.],
            minimum: Some([0., 0., 0., 20.]),
            readable_width: None,
            corners: None,
        }),
        ..Default::default()
    };
    let batch = h.set_claims(
        &[],
        &[(route, Some(block))],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        OwnerReports {
            updates: vec![(route, update)],
            ..Default::default()
        },
    );
    assert!(!batch.contains("\"error\":\""), "{batch}");
    // Child box margins: `plain` (16) + inherited safe area (6) = 22.
    assert_eq!(padding_left(&h, "margins"), 22.);
    assert_eq!(padding_left(&h, "plain"), 4.);
    let cleared = exact_kernel::OwnerUpdate {
        band: Some([0., 0., 34., 6.]),
        ..Default::default()
    };
    let batch = h.set_claims(
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        OwnerReports {
            updates: vec![(route, cleared)],
            ..Default::default()
        },
    );
    assert!(!batch.contains("\"error\":\""), "{batch}");
    // With no margins reported, the region is the box's safe-area observation (LLP 1123 D10, "Other hosts")
    assert_eq!(padding_left(&h, "margins"), 6.);
}

/// The window, the insets, the regions and the viewport told at once leave
/// the page as the four calls one by one do, in one batch.
#[test]
fn the_view_told_at_once_is_laid_out_as_told_one_by_one() {
    let source = r#"component App
  view
    column width="100%" height="100%"
      column testId="margins" width="50vw" padding-left="env(safe-area-inset-left)" padding-top="env(safe-area-inset-top)"
        column testId="margins-child" height=10
      column testId="rest" flex=1
"#;
    let plan = contract::compile(source).unwrap().encode();
    let boot = || {
        let measurer = Box::new(MonospaceMeasurer::default());
        Host::boot(&plan, NoData, measurer, 400., 700.).unwrap().0
    };
    let mut flat = [0f32; 20];
    flat[4 + 3] = 20.;
    let regions = Host::<NoData>::regions_from(&flat);
    let frames = |h: &Host<NoData>| {
        let kernel = h.runner().kernel();
        ["margins", "margins-child", "rest"].map(|t| {
            let f = kernel
                .node_by_key(kernel.find_by_test_id(t)[0])
                .unwrap()
                .frame;
            (f.x, f.y, f.width, f.height)
        })
    };
    let mut apart = boot();
    apart.set_screen(Some((402., 874.)));
    apart.set_insets(62., 0., 34., 20.);
    apart.set_regions(regions);
    apart.resize(402., 874.);
    let mut together = boot();
    let batch = together.set_view(
        Some(Some((402., 874.))),
        Some([62., 0., 34., 20.]),
        Some(regions),
        Some((402., 874.)),
        None,
        None,
        &[],
        &[],
    );
    assert!(!batch.contains("\"error\":\""), "{batch}");
    assert_eq!(frames(&together), frames(&apart));
    assert_eq!(
        together.runner().kernel().env(),
        apart.runner().kernel().env()
    );
    assert_eq!(padding_left(&together, "margins"), 20.);
    // Only what is given changes: the insets alone.
    together.set_view(
        None,
        Some([0., 0., 0., 0.]),
        None,
        None,
        None,
        None,
        &[],
        &[],
    );
    apart.set_insets(0., 0., 0., 0.);
    assert_eq!(frames(&together), frames(&apart));
    // A keyboard folded like a laptop: the viewport and the lower segment's
    // extent in one batch, as the two calls leave them; a rect off the
    // kernel's grid is refused and changes nothing.
    let stacked = |h: f32| {
        vec![
            exact_kernel::Rect::new(0., 0., 402., 400.),
            exact_kernel::Rect::new(0., 440., 402., h),
        ]
    };
    apart.set_segments(1, 1, 2, stacked(434.));
    together.set_segments(1, 1, 2, stacked(434.));
    apart.resize(402., 455.);
    apart.set_segments(1, 1, 2, stacked(15.));
    let batch = together.set_view(
        None,
        None,
        None,
        Some((402., 455.)),
        Some(stacked(15.)),
        None,
        &[],
        &[],
    );
    assert!(!batch.contains("\"error\":\""), "{batch}");
    assert_eq!(frames(&together), frames(&apart));
    assert_eq!(
        together.runner().kernel().env(),
        apart.runner().kernel().env()
    );
    let refused = together.set_view(
        None,
        None,
        None,
        None,
        Some(stacked(15.)[..1].to_vec()),
        None,
        &[],
        &[],
    );
    assert!(refused.contains("segments off the grid"), "{refused}");
    assert_eq!(
        together.runner().kernel().env(),
        apart.runner().kernel().env()
    );
}

#[test]
fn numeric_safe_area_and_css_environment_move_together_and_rollback() {
    let source = r#"shape Viewport
  safeAreaLeft: number
component App
  resource viewport = exactViewport() as shape Viewport
  derive quotient = 1 / (24 - viewport.safeAreaLeft)
  view
    column
      column testId="margins" width="100%" padding-left="env(safe-area-inset-left)"
        column testId="margins-child" height=10
      column testId="numeric" width=viewport.safeAreaLeft height=10
      text `${quotient}`
"#;
    let plan = contract::compile(source).unwrap().encode();
    let (mut h, _) = Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        400.,
        800.,
    )
    .unwrap();
    let width = |h: &Host<NoData>| {
        let k = h.runner().kernel();
        k.node_by_key(k.find_by_test_id("numeric")[0])
            .unwrap()
            .frame
            .width
    };
    h.set_insets(0., 0., 0., 12.);
    assert_eq!(padding_left(&h, "margins"), 12.);
    assert_eq!(width(&h), 12.);
    let refused = h.set_insets(0., 0., 0., 24.);
    assert!(refused.contains("viewport geometry"), "{refused}");
    assert_eq!(padding_left(&h, "margins"), 12.);
    assert_eq!(width(&h), 12.);
    let refused = h.set_view(
        None,
        Some([0., 0., 0., 24.]),
        None,
        Some((500., 900.)),
        None,
        None,
        &[],
        &[],
    );
    assert!(refused.contains("viewport:"), "{refused}");
    assert_eq!(padding_left(&h, "margins"), 12.);
    assert_eq!(width(&h), 12.);
    let before = h.runner().kernel().env();
    let viewport = h.runner().viewport();
    for (insets, size) in [
        (Some([0., 0., 0., 18.]), Some((f32::NAN, 900.))),
        (Some([f32::NAN, 0., 0., 18.]), Some((500., 900.))),
    ] {
        let refused = h.set_view(None, insets, None, size, None, None, &[], &[]);
        assert!(refused.contains("error"), "{refused}");
        assert_eq!(h.runner().kernel().env(), before);
        assert_eq!(h.runner().viewport(), viewport);
    }
    h.set_view(
        None,
        Some([0., 0., 0., 16.]),
        None,
        None,
        None,
        None,
        &[],
        &[],
    );
    assert_eq!(padding_left(&h, "margins"), 16.);
    assert_eq!(width(&h), 16.);
}

/// LLP 1039 D9: the keyboard's overlap rides the view's change: with the
/// viewport it shrinks in one commit, or alone; every reader sees it, and
/// a negative one is refused, changing nothing.
#[test]
fn the_keyboard_rides_the_view() {
    let source = "shape V\n  height: number\n  keyboardHeight: number\ncomponent App\n  resource v = exactViewport() as shape V\n  view\n    column width=\"100%\" height=100\n";
    let plan = contract::compile(source).unwrap().encode();
    let measurer = Box::new(MonospaceMeasurer::default());
    let (mut h, _) = Host::boot(&plan, NoData, measurer, 402., 874.).unwrap();
    let read = |h: &Host<NoData>| {
        let state: serde_json::Value =
            serde_json::from_str(&exact_runner::agent::state(h.runner())).unwrap();
        state["resources"]["v"].clone()
    };
    let batch = h.set_view(
        None,
        None,
        None,
        Some((402., 538.)),
        None,
        Some(336.),
        &[],
        &[],
    );
    assert!(!batch.contains("\"error\":\""), "{batch}");
    assert_eq!(
        read(&h),
        serde_json::json!({"height": 538, "keyboardHeight": 336})
    );
    let logs = exact_runner::agent::logs(h.runner(), 0);
    assert_eq!(
        logs.matches("viewport (1 asked again)").count(),
        1,
        "{logs}"
    );
    h.set_view(None, None, None, None, None, Some(0.), &[], &[]);
    assert_eq!(read(&h)["keyboardHeight"], 0);
    let refused = h.set_view(None, None, None, None, None, Some(-1.), &[], &[]);
    assert!(refused.contains("viewport:"), "{refused}");
    assert_eq!(read(&h)["keyboardHeight"], 0);
}

#[test]
fn resize_at_refuses_invalid_size_before_settling_timers() {
    let source = r#"component App
  state switched = false
  task tick mount
    after(100, fire)
  action fire
    switched = true
    focus("after")
  view
    column width="100%" height="100%"
      if !switched
        column testId="before" height=10
      if switched
        input id="after" testId="after" aria-label="after" height=10
"#;
    let plan = contract::compile(source).unwrap().encode();
    let (mut h, _) = Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        400.,
        800.,
    )
    .unwrap();
    for (w, ht) in [(0., 0.), (-1., 800.), (f32::NAN, 800.)] {
        let refused: serde_json::Value = serde_json::from_str(&h.resize_at(w, ht, 200.)).unwrap();
        assert!(
            refused["error"]
                .as_str()
                .is_some_and(|e| e.contains("viewport:")),
            "{refused}"
        );
        assert_eq!(refused["refused"], true, "{refused}");
        assert_eq!(
            h.runner().slot("switched"),
            Some(&exact_plan::Value::Bool(false)),
            "invalid size ({w}, {ht}) must refuse before settling due timers"
        );
        assert_eq!(h.runner().viewport().width, 400.);
    }
    // The timer still fires normally once time advances.
    let fired: serde_json::Value = serde_json::from_str(&h.advance(200.)).unwrap();
    assert!(fired["error"].is_null(), "{fired}");
    assert_eq!(
        h.runner().slot("switched"),
        Some(&exact_plan::Value::Bool(true))
    );
}

#[test]
fn refused_viewport_after_due_timer_preserves_committed_timer_ops_and_errors() {
    let source = r#"shape Viewport
  width: number
  safeAreaLeft: number
component App
  resource viewport = exactViewport() as shape Viewport
  derive badWidth = 1 / (500 - viewport.width)
  derive badInset = 1 / (24 - viewport.safeAreaLeft)
  state switched = false
  task tick mount
    after(100, fire)
  action fire
    switched = true
    focus("after")
  view
    column width="100%" padding-left="env(safe-area-inset-left)"
      if !switched
        column testId="before" height=10
      if switched
        input id="after" testId="after" aria-label="after" height=10
      text `${badWidth}-${badInset}`
"#;
    let plan = contract::compile(source).unwrap().encode();
    let boot = || {
        Host::boot(
            &plan,
            NoData,
            Box::new(MonospaceMeasurer::default()),
            400.,
            800.,
        )
        .unwrap()
        .0
    };

    // Path 1: resize_at settles a due timer, then set_view fails in an exactViewport derivation.
    let mut h = boot();
    let before_id = h
        .runner()
        .kernel()
        .node_by_key(h.runner().kernel().find_by_test_id("before")[0])
        .unwrap()
        .id;
    let reply: serde_json::Value = serde_json::from_str(&h.resize_at(500., 900., 200.)).unwrap();
    assert!(
        reply["error"]
            .as_str()
            .is_some_and(|e| e.contains("viewport:")),
        "{reply}"
    );
    let after_id = h
        .runner()
        .kernel()
        .node_by_key(h.runner().kernel().find_by_test_id("after")[0])
        .unwrap()
        .id;
    let ops = reply["ops"].as_array().unwrap();
    assert!(
        ops.iter()
            .any(|op| op["op"] == "create" && op["id"] == after_id),
        "committed timer create op lost: {reply}"
    );
    assert!(
        ops.iter()
            .any(|op| op["op"] == "destroy" && op["id"] == before_id),
        "committed timer destroy op lost: {reply}"
    );
    assert!(
        ops.iter().any(|op| op["op"] == "children"),
        "committed timer children op lost: {reply}"
    );
    assert!(
        ops.iter()
            .any(|op| op["op"] == "command" && op["name"] == "focus"),
        "committed timer command op lost: {reply}"
    );
    assert_eq!(h.runner().viewport().width, 400.);

    // Path 2: set_view_at with size settles a due timer, then fails in set_view.
    let mut h = boot();
    h.set_insets(0., 0., 0., 12.);
    let before_id = h
        .runner()
        .kernel()
        .node_by_key(h.runner().kernel().find_by_test_id("before")[0])
        .unwrap()
        .id;
    let reply: serde_json::Value = serde_json::from_str(&h.set_view_at(
        None,
        Some([0., 0., 0., 24.]),
        None,
        Some((450., 900.)),
        None,
        None,
        None,
        None,
        &[],
        &[],
        Default::default(),
        Some(200.),
    ))
    .unwrap();
    assert!(
        reply["error"]
            .as_str()
            .is_some_and(|e| e.contains("viewport:")),
        "{reply}"
    );
    let after_id = h
        .runner()
        .kernel()
        .node_by_key(h.runner().kernel().find_by_test_id("after")[0])
        .unwrap()
        .id;
    let ops = reply["ops"].as_array().unwrap();
    assert!(
        ops.iter()
            .any(|op| op["op"] == "create" && op["id"] == after_id),
        "committed timer create op lost: {reply}"
    );
    assert!(
        ops.iter()
            .any(|op| op["op"] == "destroy" && op["id"] == before_id),
        "committed timer destroy op lost: {reply}"
    );
    assert!(
        ops.iter()
            .any(|op| op["op"] == "command" && op["name"] == "focus"),
        "committed timer command op lost: {reply}"
    );
    assert_eq!(h.runner().kernel().env().left, 12.);
    assert_eq!(h.runner().viewport().width, 400.);

    // Path 3: when both the timer and viewport fail, both errors are reported.
    let both_error = r#"shape Viewport
  width: number
component App
  resource viewport = exactViewport() as shape Viewport
  derive badWidth = 1 / (500 - viewport.width)
  state n = 0
  task bad mount
    after(100, fail)
  action fail
    n = 1 / 0
  view
    column
      text `${n}-${badWidth}`
"#;
    let plan = contract::compile(both_error).unwrap().encode();
    let (mut h, _) = Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        400.,
        800.,
    )
    .unwrap();
    let reply: serde_json::Value = serde_json::from_str(&h.resize_at(500., 900., 200.)).unwrap();
    let err = reply["error"].as_str().unwrap_or("");
    assert!(
        err.contains("viewport:") && err.contains("; "),
        "both timer error and viewport refusal should be kept: {reply}"
    );
}

#[test]
fn the_aspect_fit_guide_rides_the_view() {
    // LLP 1123 D16: the view's transaction gives the first root the window's aspect-fit guide, a rectangle
    // with no size takes it back, and a malformed one is refused before anything changes
    let source = "shape V\n  width: number\ncomponent App\n  resource v = exactViewport() as shape V\n  view\n    column viewport-fit=\"cover\" -exact-safe-area-aspect-fit=\"16 / 9\" width=\"100%\" height=\"100%\" testId=\"root\"\n      column width=\"50%\" height=10 testId=\"half\"\n";
    let plan = contract::compile(source).unwrap().encode();
    let measurer = Box::new(MonospaceMeasurer::default());
    let (mut h, _) = Host::boot(&plan, NoData, measurer, 402., 874.).unwrap();
    let frame = |h: &Host<NoData>, id: &str| {
        let kernel = h.runner().kernel();
        let f = kernel
            .node_by_key(kernel.find_by_test_id(id)[0])
            .unwrap()
            .frame;
        [f.x, f.y, f.width, f.height]
    };
    let width = |h: &Host<NoData>| {
        let state: serde_json::Value =
            serde_json::from_str(&exact_runner::agent::state(h.runner())).unwrap();
        state["resources"]["v"]["width"].clone()
    };
    let fit = |h: &mut Host<NoData>, fit: Option<[f32; 4]>| {
        h.set_view_at(
            None,
            None,
            None,
            None,
            None,
            None,
            Some(fit),
            None,
            &[],
            &[],
            Default::default(),
            None,
        )
    };
    let batch = fit(&mut h, Some([0.0, 324.0, 402.0, 226.125]));
    assert!(!batch.contains("\"error\":\""), "{batch}");
    assert_eq!(frame(&h, "root"), [0.0, 324.0, 402.0, 226.125]);
    assert_eq!(frame(&h, "half")[2], 201.0);
    assert_eq!(width(&h), 402, "the viewport stays the window's");
    let refused = fit(&mut h, Some([0.0, 0.0, f32::NAN, 10.0]));
    assert!(
        refused.contains("the aspect-fit guide is refused"),
        "{refused}"
    );
    assert_eq!(frame(&h, "root"), [0.0, 324.0, 402.0, 226.125], "unchanged");
    fit(&mut h, None);
    assert_eq!(frame(&h, "root"), [0.0, 0.0, 402.0, 874.0]);
}

#[test]
fn an_owner_band_change_resends_only_the_restyled_readers_style() {
    let source = r##"component App
  view
    column width="100%" height="100%"
      column testId="route" width="100%" height="100%" -exact-safe-area-ignore="container"
        box testId="plain" width=200 height=750 background-color="#0000ff" border-radius=4
        box testId="reader" width=200 height=50 background-color="#ff0000" border-radius="var(--exact-safe-area-inset-bottom)"
"##;
    let plan = contract::compile(source).unwrap().encode();
    let (mut h, _) = Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        400.,
        800.,
    )
    .unwrap();
    let id = |h: &Host<NoData>, name: &str| {
        let k = h.runner().kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let (route, plain, reader) = (id(&h, "route"), id(&h, "plain"), id(&h, "reader"));
    let block = exact_kernel::HostBlock {
        tactic: Default::default(),
        width: exact_kernel::BlockAxis::Is(400.0),
        height: exact_kernel::BlockAxis::Is(800.0),
    };
    let _ = h.set_claims(
        &[],
        &[(route, Some(block))],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        OwnerReports {
            updates: vec![(
                route,
                exact_kernel::OwnerUpdate {
                    band: Some([0., 0., 0., 0.]),
                    ..Default::default()
                },
            )],
            ..Default::default()
        },
    );
    let before_frame = h.runner().kernel().node(reader).unwrap().frame;
    let batch = h.set_claims(
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        OwnerReports {
            updates: vec![(
                route,
                exact_kernel::OwnerUpdate {
                    band: Some([0., 0., 24., 0.]),
                    ..Default::default()
                },
            )],
            ..Default::default()
        },
    );
    assert_eq!(
        h.runner().kernel().node(reader).unwrap().frame,
        before_frame,
        "reader geometry stays unchanged"
    );
    let parsed: serde_json::Value = serde_json::from_str(&batch).unwrap();
    let ops = parsed["ops"].as_array().unwrap();
    let style_ops: Vec<_> = ops
        .iter()
        .filter(|op| op["op"].as_str() == Some("style"))
        .collect();
    let reader_style = style_ops
        .iter()
        .find(|op| op["id"].as_u64() == Some(u64::from(reader)))
        .unwrap_or_else(|| panic!("expected style op for reader {reader} in {batch}"));
    let radius_key = exact_kernel::StyleId::BorderRadiusTopLeft.name();
    assert_eq!(reader_style["style"][radius_key], 24);
    assert!(
        style_ops
            .iter()
            .all(|op| op["id"].as_u64() != Some(u64::from(plain))),
        "sibling plain view must not be resent: {batch}"
    );
}
