//! Tests for Apple host environment, clock, session role binding, and native
//! content region edge cases.
use super::*;
use crate::content_region::ContentRegionRegistration;
use exact_kernel::{MonospaceMeasurer, Rect};
use exact_runner::{DataError, DataSource, Event, Value};
use serde_json::{json, Value as Json};
use std::rc::Rc;

struct NoData;
impl DataSource for NoData {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}

fn compile(src: &str) -> Vec<u8> {
    contract::compile(src).unwrap().encode()
}

fn boot(src: &str, w: f32, h: f32) -> (Host<NoData>, String) {
    let plan = compile(src);
    Host::boot(&plan, NoData, Box::new(MonospaceMeasurer::default()), w, h).unwrap()
}

fn boot_native(src: &str, w: f32, h: f32) -> (Host<NoData>, String) {
    let plan = compile(src);
    let reg = ContentRegionRegistration {
        activate: None,
        owner: "owner",
        content: "content",
        pending: "pending",
    };
    Host::boot_native_region(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        w,
        h,
        reg,
        Default::default(),
        exact_runner::time::Launch::NONE,
    )
    .unwrap()
}

fn settle_region(host: &mut Host<NoData>) -> String {
    let mut last = String::from(r#"{"ops":[]}"#);
    for _ in 0..16 {
        let Some((id, req)) = host.pending_region_request() else {
            break;
        };
        let metrics = req.with_request(|r| MonospaceMeasurer::default().measure(r));
        last = host.complete_region_text(id, metrics, Rc::new(()));
        assert!(!last.contains("\"error\":\""), "{last}");
    }
    last
}

fn id(host: &Host<NoData>, test_id: &str) -> ViewId {
    let k = host.runner.kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

fn ops(batch: &str) -> Vec<Json> {
    serde_json::from_str::<Json>(batch).unwrap()["ops"]
        .as_array()
        .unwrap()
        .clone()
}

fn style_of(batch: &str, view: ViewId) -> Option<Json> {
    ops(batch)
        .into_iter()
        .rev()
        .find(|o| o["id"] == view && (o["op"] == "style" || o["op"] == "create"))
        .map(|o| o["style"].clone())
}

#[test]
fn resize_resends_relative_viewport_font_size() {
    let src = r#"component App
  view
    column width="100%" height="100%"
      text "Hi" testId="label" font-size="5vh"
"#;
    let (mut host, first) = boot(src, 400., 200.);
    let label = id(&host, "label");
    assert_eq!(style_of(&first, label).unwrap()["font_size"], json!(10));
    let resized = host.resize(400., 600.);
    assert_eq!(style_of(&resized, label).unwrap()["font_size"], json!(30));
}

#[test]
fn resize_at_and_dispatch_at_reject_non_finite_clock_without_poisoning() {
    let src = r#"component App
  state count = 0
  action inc
    count = count + 1
  view
    column width="100%" height="100%"
      button "Tap" testId="btn" press=inc
"#;
    let (mut host, _) = boot(src, 400., 200.);
    let btn = id(&host, "btn");
    host.tick(100.);
    assert_eq!(host.now_ms, 100.);

    for bad in [f64::INFINITY, f64::NAN, f64::NEG_INFINITY] {
        let rb = host.resize_at(500., 600., bad);
        let rv: Json = serde_json::from_str(&rb).unwrap();
        assert_eq!(rv["error"], json!("NonFiniteClock"), "resize({bad}): {rb}");
        assert_eq!(rv["refused"], json!(true));
        assert_eq!(host.now_ms, 100.);
        assert_eq!(host.viewport, (400., 200.));

        let db = host.dispatch_at(btn, Event::Press, bad);
        let dv: Json = serde_json::from_str(&db).unwrap();
        assert_eq!(
            dv["error"],
            json!("NonFiniteClock"),
            "dispatch({bad}): {db}"
        );
        assert_eq!(dv["refused"], json!(true));
        assert_eq!(host.now_ms, 100.);
        assert_eq!(host.runner.slot("count"), Some(&Value::Number(0.0)));
    }

    let ok_tap = host.dispatch_at(btn, Event::Press, 200.);
    assert!(serde_json::from_str::<Json>(&ok_tap).unwrap()["error"].is_null());
    assert_eq!(host.now_ms, 200.);
    assert_eq!(host.runner.slot("count"), Some(&Value::Number(1.0)));

    let ok_resize = host.resize_at(500., 600., 300.);
    assert!(serde_json::from_str::<Json>(&ok_resize).unwrap()["error"].is_null());
    assert_eq!(host.now_ms, 300.);
    assert_eq!(host.viewport, (500., 600.));
}

#[test]
fn screen_only_height_change_starts_viewport_length_transition_at_sample() {
    let src = r#"component App
  state ticked = false
  state lit = false
  action mark
    ticked = true
  action resized(w: number, h: number, r: DOMRectReadOnly)
    lit = h > 200
  task t mount
    after(100, mark)
  view
    column width="100%" height="100%"
      box testId="sized" width=40 height="50vh" flex-shrink=0 resize=resized
      box testId="fade" width=40 height=40 opacity=(lit ? 0 : 1) transition="opacity 1s linear"
"#;
    let (mut host, _) = boot(src, 400., 200.);
    let fade = id(&host, "fade");
    let fade_key = host.runner.kernel().node(fade).unwrap().key;
    let _ = host.set_view_at(
        Some(Some((400., 600.))),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        &[],
        &[],
        Default::default(),
        Some(500.),
    );
    assert_eq!(host.now_ms, 500.);
    assert_eq!(host.runner.slot("ticked"), Some(&Value::Bool(true)));
    assert_eq!(host.runner.slot("lit"), Some(&Value::Bool(true)));
    let opacity = |h: &Host<NoData>| {
        h.engine
            .value(motion_node(fade_key), Property::Opacity)
            .unwrap()
            .x
    };
    // Started at 500 ms (not 0 ms): at 500 ms it is still 1.0, and halfway at 1000 ms.
    assert!((opacity(&host) - 1.0).abs() < 1e-6, "{}", opacity(&host));
    host.tick(1000.);
    assert!((opacity(&host) - 0.5).abs() < 1e-6, "{}", opacity(&host));

    // Also retargeting an active height:auto transition without timers or resize handlers.
    let auto_src = r#"component App
  state open = false
  action toggle
    open = true
  view
    column width="100%" height="100%"
      button "Open" testId="btn" press=toggle
      column testId="panel" width=100 height=(open ? "auto" : 20) box-sizing="border-box" interpolate-size="allow-keywords" transition="height 1s linear"
        box width=40 height="50vh"
"#;
    let (mut auto, _) = boot(auto_src, 400., 200.);
    let btn = id(&auto, "btn");
    let panel = id(&auto, "panel");
    let panel_key = auto.runner.kernel().node(panel).unwrap().key;
    auto.dispatch_at(btn, Event::Press, 0.);
    auto.tick(250.);
    let _ = auto.set_view_at(
        Some(Some((400., 600.))),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        &[],
        &[],
        Default::default(),
        Some(500.),
    );
    assert_eq!(auto.now_ms, 500.);
    assert!((auto.engine.now() - 0.5).abs() < 1e-9);
    // At 500 ms the original 20->100 curve was at 60 pt and retargets toward 300 pt from 500 ms.
    let at_500 = auto
        .engine
        .value(motion_node(panel_key), Property::Height)
        .unwrap()
        .x;
    assert!((at_500 - 60.0).abs() < 1e-3, "at_500={at_500}");
    auto.tick(1000.);
    let at_1000 = auto
        .engine
        .value(motion_node(panel_key), Property::Height)
        .unwrap()
        .x;
    assert!((at_1000 - 180.0).abs() < 1e-3, "at_1000={at_1000}");
}

#[test]
fn native_region_promotion_preserves_translate_percentages() {
    let src = r#"component App
  view
    column width="100%" height="100%"
      view id="owner" width="100%" height=300 flex-shrink=0 overflow="hidden"
        view id="content" width="100%" height="100%"
          text "body"
          box testId="pct" width=40 height=40 translate="calc(10px + 50%) calc(20px + 25%)"
        text "Loading" id="pending"
"#;
    let (mut host, _) = boot_native(src, 300., 600.);
    let pct = id(&host, "pct");
    let promoted = settle_region(&mut host);
    assert!(host.native_current());
    let op = ops(&promoted)
        .into_iter()
        .find(|o| o["op"] == "present" && o["id"] == pct && o["property"] == "translate")
        .unwrap_or_else(|| panic!("missing translate present op: {promoted}"));
    assert_eq!(op["x"].as_f64(), Some(10.0));
    assert_eq!(op["y"].as_f64(), Some(20.0));
    assert_eq!(op["w"].as_f64(), Some(50.0));
    assert_eq!(op["h"].as_f64(), Some(25.0));
}

#[test]
fn present_colors_skips_pending_native_content_region_view() {
    let src = r##"component App
  state lit = false
  action light
    lit = true
  view
    column width="100%" height="100%"
      view id="owner" width="100%" height=300 flex-shrink=0 overflow="hidden"
        view id="content" width="100%" height="100%"
          text "region text"
          button "In" testId="rbtn" height=24 press=light background-color=(lit ? "#ffffff" : "#000000") transition="background-color 1s linear"
        text "Loading" id="pending"
      button "Out" testId="outside" height=24 press=light background-color=(lit ? "#ffffff" : "#000000") transition="background-color 1s linear"
"##;
    let (mut host, _) = boot_native(src, 300., 600.);
    settle_region(&mut host);
    assert!(host.native_current());
    let rbtn = id(&host, "rbtn");
    let outside = id(&host, "outside");

    host.dispatch_at(outside, Event::Press, 0.);
    // Width resize makes the previously promoted native content region pending.
    let _ = host.resize_at(360., 600., 200.);
    assert!(!host.native_current());

    let pending_tick = host.tick(500.);
    assert!(
        style_of(&pending_tick, rbtn).is_none(),
        "pending native content region view must not receive style op: {pending_tick}"
    );
    assert!(
        style_of(&pending_tick, outside).is_some(),
        "outside view must still receive animated style op: {pending_tick}"
    );

    settle_region(&mut host);
    assert!(host.native_current());
    let current_tick = host.tick(750.);
    assert!(
        style_of(&current_tick, rbtn).is_some(),
        "promoted native content region view resumes painted style ops: {current_tick}"
    );
}

#[test]
fn set_environment_commit_finish_tick_and_resize_at_bind_session_roles() {
    let app_a = r##"theme
  AccentColor = "#112233"
  CanvasText = "#010203"
component App
  state lit = false
  action light
    lit = true
  task t mount
    after(100, light)
  view
    column width="100%" height="100%"
      box testId="inset" padding-top="env(safe-area-inset-top)" background-color="AccentColor" width=40 height=40
      button "Go" testId="btn" press=light background-color=(lit ? "AccentColor" : "CanvasText") transition="background-color 1s linear"
"##;
    let app_b = r##"theme
  AccentColor = "#ff0000"
  CanvasText = "#040506"
component App
  view
    text "other"
"##;
    let (mut a, _) = boot(app_a, 400., 200.);
    let _b = boot(app_b, 400., 200.);
    let btn = id(&a, "btn");
    let no_b_roles = |batch: &str, label: &str| {
        assert!(
            !batch.contains("[255,0,0,255]") && !batch.contains("[4,5,6,255]"),
            "{label} leaked session B roles: {batch}"
        );
    };

    // 1. set_environment (insets) and geometry_refused rebuild.
    let env_batch = a.set_insets(24., 0., 0., 0.);
    no_b_roles(&env_batch, "set_insets");
    let previous = a.runner.kernel().env();
    let refused_batch = a.geometry_refused(Batch::new(), "refused".into(), Some(previous));
    no_b_roles(&refused_batch, "geometry_refused");

    // 2. commit_finish via dispatch_at (starts background-color transition -> present_colors).
    let tap_batch = a.dispatch_at(btn, Event::Press, 0.);
    no_b_roles(&tap_batch, "dispatch_at");

    // 3. tick (presents mid-transition background-color).
    let tick_batch = a.tick(50.);
    no_b_roles(&tick_batch, "tick");

    // 4. resize_at with a due timer at 100 ms (settle_resize_clock presents before resize_inner).
    let resize_batch = a.resize_at(500., 600., 200.);
    no_b_roles(&resize_batch, "resize_at");
}

#[test]
fn inset_and_segment_changes_with_pending_native_region_reenter_layout() {
    let plain = r#"component App
  view
    column width="100%" height="100%"
      view id="owner" width="100%" height=300 flex-shrink=0 overflow="hidden"
        view id="content" width="100%" height="100%"
          text "plain region text" testId="body"
        text "Loading" id="pending"
"#;
    let (mut host, _) = boot_native(plain, 300., 600.);
    assert!(!host.native_current());
    let req1 = host.pending_region_request().unwrap().0;

    // Inset change through set_environment with no env() readers re-enters layout.
    let _ = host.set_insets(24., 0., 0., 0.);
    let req2 = host.pending_region_request().unwrap().0;
    assert!(
        req2 > req1,
        "expected fresh region request after set_insets"
    );
    settle_region(&mut host);
    assert!(host.native_current());

    // Resize width so region is pending again, then inset-only set_view_at.
    let _ = host.resize(340., 600.);
    assert!(!host.native_current());
    let req3 = host.pending_region_request().unwrap().0;
    let _ = host.set_view_at(
        None,
        Some([12., 0., 0., 0.]),
        None,
        None,
        None,
        None,
        None,
        None,
        &[],
        &[],
        Default::default(),
        None,
    );
    let req4 = host.pending_region_request().unwrap().0;
    assert!(
        req4 > req3,
        "expected fresh region request after set_view_at insets"
    );
    settle_region(&mut host);
    assert!(host.native_current());

    // Resize width so region is pending again, then set_segments.
    let _ = host.resize(380., 600.);
    assert!(!host.native_current());
    let req5 = host.pending_region_request().unwrap().0;
    let _ = host.set_segments(
        1,
        2,
        1,
        vec![
            Rect::new(0., 0., 180., 600.),
            Rect::new(190., 0., 180., 600.),
        ],
    );
    let req6 = host.pending_region_request().unwrap().0;
    assert!(
        req6 > req5,
        "expected fresh region request after set_segments"
    );
    settle_region(&mut host);
    assert!(host.native_current());

    // A pending native content region whose captured node reads env() refreshes its candidate.
    let env_src = r#"component App
  view
    column width="100%" height="100%"
      view id="owner" width="100%" height=300 flex-shrink=0 overflow="hidden"
        view id="content" width="100%" height="100%"
          text "padded region text" testId="padded" padding-top="env(safe-area-inset-top)"
        text "Loading" id="pending"
"#;
    let (mut env_host, _) = boot_native(env_src, 300., 600.);
    assert!(!env_host.native_current());
    let padded = id(&env_host, "padded");
    let _ = env_host.set_insets(24., 0., 0., 0.);
    settle_region(&mut env_host);
    assert!(env_host.native_current());
    let mirrored: Json = serde_json::from_str(&env_host.mirror[&padded].style).unwrap();
    assert_eq!(mirrored["padding_top"], json!(24));
}
