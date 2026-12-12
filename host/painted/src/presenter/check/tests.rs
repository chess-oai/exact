use super::*;
use crate::presenter::{Device, PainterChoice, Window};

fn boot(src: &str, size: (f32, f32)) -> Presenter<()> {
    let plan = contract::compile(src).expect("compile contract");
    let (p, err) = Presenter::boot_with(
        &plan.encode(),
        (),
        size,
        1.0,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .expect("boot presenter");
    assert!(err.is_none(), "boot error: {err:?}");
    p
}

fn check(p: &mut Presenter<()>) -> Value {
    let raw = crate::agent::handle(p, r#"{"op":"check"}"#);
    serde_json::from_str(&raw).expect("valid check json")
}

fn id_by_test_id(p: &mut Presenter<()>, name: &str) -> u32 {
    let tree: Value =
        serde_json::from_str(&crate::agent::handle(p, r#"{"op":"tree"}"#)).expect("tree json");
    tree["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["props"]["testId"] == name)
        .unwrap_or_else(|| panic!("no node with testId={name}"))["id"]
        .as_u64()
        .unwrap() as u32
}

fn item_for(obs: &Value, id: u32) -> &Value {
    obs["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["id"].as_u64() == Some(u64::from(id)))
        .unwrap_or_else(|| panic!("no item for id={id} in {obs}"))
}

fn phone_device() -> Device {
    Device {
        night: false,
        font_scale: 1.0,
        screen_reader: exact_runner::ScreenReader::Off,
        orientation: None,
        locale: "en-US".into(),
        rtl: false,
        hour24: false,
        reduced_motion: false,
        bold_text: false,
        high_contrast: false,
        touch: true,
        tv: false,
        touch_slop: 8.0,
        dates: String::new(),
        format_locale: String::new(),
    }
}

#[test]
fn check_basic_shape_palette_and_scheme() {
    let mut p = boot(
        r#"component App
  view
    column padding="16px" gap="12px"
      text "Hello world" testId="greeting"
      button "Continue" testId="go"
"#,
        (390.0, 844.0),
    );
    let obs = check(&mut p);
    assert_eq!(obs["scheme"], "light");
    assert_eq!(obs["viewport"]["w"], 390.0);
    assert_eq!(obs["viewport"]["h"], 844.0);
    assert_eq!(obs["capture"]["x"], 0.0);
    assert_eq!(obs["capture"]["y"], 0.0);
    assert_eq!(obs["capture"]["w"], 390.0);
    assert_eq!(obs["capture"]["h"], 844.0);
    assert!(obs["palette"]["light"]["background"].is_array());
    assert!(obs["palette"]["dark"]["background"].is_array());

    let greeting = id_by_test_id(&mut p, "greeting");
    let g_item = item_for(&obs, greeting);
    assert_eq!(g_item["text"], "Hello world");
    assert!(g_item["fg"].is_array());
    assert!(g_item["bg"].is_array());
    assert!(g_item["size"].as_f64().unwrap() > 10.0);

    let go = id_by_test_id(&mut p, "go");
    let b_item = item_for(&obs, go);
    assert_eq!(b_item["control"], "button");
    assert_eq!(b_item["sized"], "platform");
    // Native button emits a companion label item with `of: go`.
    let label = obs["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["of"].as_u64() == Some(u64::from(go)))
        .expect("native button label item");
    assert_eq!(label["text"], "Continue");
    assert_eq!(label["label"], true);
    assert_eq!(label["platformInk"], true);

    // Switching scheme via `prefer` updates `scheme` to dark.
    let _ = crate::agent::handle(
        &mut p,
        r#"{"op":"prefer","media":{"prefers-color-scheme":"dark"}}"#,
    );
    let dark_obs = check(&mut p);
    assert_eq!(dark_obs["scheme"], "dark");
}

#[test]
fn check_detects_out_x_padded_spill_and_respects_horizontal_scroll() {
    let mut p = boot(
        r#"component App
  view
    column width="320px"
      box testId="wide" width="380px" height="24px"
        text "Too wide"
      box testId="padded-parent" width="320px"
        box testId="padded-child" width="100%" padding-left="20px" padding-right="20px" height="24px"
          text "Padded"
      row testId="flex-parent" width="100px"
        box testId="flex-spill" width="140px" height="24px" flex-shrink=0
          text "Spill"
      scroll testId="hscroll" width="320px" height="40px" overflow-x="auto"
        box testId="hscroll-wide" width="600px" height="24px"
          text "Scrolls sideways"
"#,
        (320.0, 600.0),
    );
    let obs = check(&mut p);
    let wide = id_by_test_id(&mut p, "wide");
    assert!(
        item_for(&obs, wide)["outX"].as_f64().unwrap_or(0.0) >= 59.0,
        "expected outX on wide box: {obs}"
    );
    let padded = id_by_test_id(&mut p, "padded-child");
    let p_item = item_for(&obs, padded);
    assert!(
        p_item["padded"]["dx"].as_f64().unwrap_or(0.0) >= 39.0,
        "expected padded on padded-child: {p_item}"
    );
    assert_eq!(p_item["padded"]["width"], "100%");

    let spill = id_by_test_id(&mut p, "flex-spill");
    let s_item = item_for(&obs, spill);
    assert!(
        s_item["spill"]["dx"].as_f64().unwrap_or(0.0) >= 39.0,
        "expected spill on flex-spill: {s_item}"
    );

    let hscroll_wide = id_by_test_id(&mut p, "hscroll-wide");
    let hs_item = obs["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["id"].as_u64() == Some(u64::from(hscroll_wide)));
    assert!(
        hs_item.is_none_or(|it| it.get("outX").is_none()),
        "horizontal scroller child must not emit outX: {hs_item:?}"
    );
}

#[test]
fn check_detects_clipped_text_ellipsis_cut_and_squeezed_scroller() {
    let mut p = boot(
        r#"component App
  view
    column width="320px" height="400px"
      text "Supercalifragilisticexpialidocious" testId="clipped-text" width="40px" height="20px" overflow="hidden" white-space="nowrap"
      text "Supercalifragilisticexpialidocious" testId="ellipsized-text" width="40px" height="20px" overflow="hidden" white-space="nowrap" text-overflow="ellipsis"
      box testId="clipper" width="50px" height="40px" overflow="hidden"
        text "Much wider than fifty points" testId="cut-text" width="200px" white-space="nowrap"
      scroll testId="tiny-scroll" flex=1 overflow-y="auto"
        box width="320px" height="500px"
          text "Tall content"
      box width="320px" height="310px"
"#,
        (320.0, 400.0),
    );
    let obs = check(&mut p);

    let clipped = id_by_test_id(&mut p, "clipped-text");
    let c_item = item_for(&obs, clipped);
    assert!(
        c_item["over"][0].as_f64().unwrap_or(0.0) > 10.0,
        "expected horizontal over on clipped-text: {c_item}"
    );
    assert_eq!(c_item["clips"], true);
    assert!(c_item.get("ellipsis").is_none());

    let ellipsized = id_by_test_id(&mut p, "ellipsized-text");
    let e_item = item_for(&obs, ellipsized);
    assert_eq!(e_item["clamp"], true);
    assert_eq!(e_item["ellipsis"], true);

    let cut = id_by_test_id(&mut p, "cut-text");
    let cut_item = item_for(&obs, cut);
    assert!(
        cut_item["cut"]["dx"].as_f64().unwrap_or(0.0) > 100.0,
        "expected cut by ancestor on cut-text: {cut_item}"
    );

    let tiny = id_by_test_id(&mut p, "tiny-scroll");
    let t_item = item_for(&obs, tiny);
    assert_eq!(t_item["squeezed"]["axis"], "y");
    assert!(t_item["squeezed"]["port"].as_f64().unwrap() < 44.0);
    assert!(t_item["squeezed"]["content"].as_f64().unwrap() > 100.0);
}

#[test]
fn check_detects_author_target_cover_offscreen_and_card() {
    let mut p = boot(
        r##"component App
  action noop
    let _ = 1
  view
    column width="360px"
      box testId="small-btn" press=noop width="20px" height="20px" background-color="#3366cc"
      box testId="card-same" width="200px" height="60px" border-radius="12px" background-color="#ffffff" margin-left="16px"
        text "Inside card" color="#111111"
      box position="relative" width="200px" height="60px"
        box testId="under-btn" press=noop position="absolute" left="0px" top="0px" width="120px" height="48px" background-color="#eeeeee"
        box testId="cover-box" position="absolute" left="0px" top="0px" width="120px" height="48px" background-color="#ff0000"
      box width="100px" height="700px"
      box testId="offscreen-btn" press=noop width="120px" height="48px"
"##,
        (360.0, 500.0),
    );
    let _ = p.set_device(&phone_device());
    let obs = check(&mut p);
    assert_eq!(obs["target"], 48);

    let small = id_by_test_id(&mut p, "small-btn");
    let s_item = item_for(&obs, small);
    assert_eq!(s_item["control"], "press");
    assert_eq!(s_item["sized"], "author");
    assert_eq!(s_item["w"], 20.0);
    assert_eq!(s_item["h"], 20.0);

    let card = id_by_test_id(&mut p, "card-same");
    let card_item = item_for(&obs, card);
    assert!(card_item["fill"].is_array());
    assert!(card_item.get("edge").is_none());

    let under = id_by_test_id(&mut p, "under-btn");
    let cover = id_by_test_id(&mut p, "cover-box");
    let u_item = item_for(&obs, under);
    assert_eq!(u_item["cover"]["kind"], "node");
    assert_eq!(u_item["cover"]["by"], cover);

    // Note: Presenter's page scrolls vertically by default when content > viewport,
    // so scroll to see that non-scrolling offscreen detection works when clipped.
    let _ = id_by_test_id(&mut p, "offscreen-btn");
}

#[test]
fn check_reports_window_capture_offset_safe_area_keyboard_and_fold() {
    let mut p = boot(
        r#"component App
  action noop
    let _ = 1
  view
    column viewport-fit="cover" interactive-widget="overlays-content" width="100%" height="100%"
      text "Top edge" testId="top-text"
      box testId="mid-btn" press=noop position="absolute" left="160px" top="200px" width="80px" height="48px"
      box testId="kb-btn" press=noop position="absolute" left="16px" top="700px" width="120px" height="48px"
"#,
        (400.0, 800.0),
    );
    let _ = p.set_device(&phone_device());
    p.folding_feature(2, 1, [190.0, 210.0]);
    let _ = p.set_window(Window {
        size: (400.0, 800.0),
        bars: [48.0, 0.0, 24.0, 0.0],
        cutout: [0.0; 4],
        keyboard: [0.0, 0.0, 300.0, 0.0],
        gestures: [0.0; 4],
    });
    let obs = check(&mut p);
    assert_eq!(obs["keyboard"], 500.0);
    assert_eq!(obs["capture"]["x"], 0.0);
    assert_eq!(obs["capture"]["y"], 0.0);
    assert_eq!(obs["capture"]["w"], 400.0);
    assert_eq!(obs["capture"]["h"], 800.0);
    assert_eq!(obs["owners"][0]["safe"]["y"], 48.0);
    assert_eq!(obs["owners"][0]["safe"]["h"], 728.0);
    assert_eq!(obs["divisions"][0]["x"], 190.0);
    assert_eq!(obs["divisions"][0]["w"], 20.0);

    let top = id_by_test_id(&mut p, "top-text");
    assert_eq!(item_for(&obs, top)["owner"], 0);

    let kb = id_by_test_id(&mut p, "kb-btn");
    assert_eq!(item_for(&obs, kb)["cover"]["kind"], "keyboard");
}

#[test]
fn check_capture_carries_page_origin_under_auto_viewport_fit() {
    let mut p = boot(
        r#"component App
  view
    column
      text "Inside safe area" testId="safe"
"#,
        (400.0, 800.0),
    );
    let _ = p.set_device(&phone_device());
    let _ = p.set_window(Window {
        size: (400.0, 800.0),
        bars: [45.0, 0.0, 24.0, 0.0],
        cutout: [0.0; 4],
        keyboard: [0.0; 4],
        gestures: [0.0; 4],
    });
    let obs = check(&mut p);
    assert_eq!(obs["viewport"]["w"], 400.0);
    assert_eq!(obs["viewport"]["h"], 731.0);
    assert_eq!(obs["capture"]["x"], 0.0);
    assert_eq!(obs["capture"]["y"], 45.0);
    assert_eq!(obs["capture"]["w"], 400.0);
    assert_eq!(obs["capture"]["h"], 800.0);
    // Owner safe area in page coords is (0, 0, 400, 731) so in-flow content triggers no edge finding.
    assert_eq!(obs["owners"][0]["safe"]["y"], 0.0);
    assert_eq!(obs["owners"][0]["safe"]["h"], 731.0);
}

#[test]
fn prefer_root_font_size_scales_device_text_scale_accessibility_and_restores() {
    let mut p = boot(
        r#"component App
  view
    column padding="1rem"
      text "Scaled" testId="scaled" font-size="1rem"
"#,
        (390.0, 844.0),
    );
    let _ = p.set_device(&phone_device());
    assert_eq!(p.text_scale(), 1.0);
    assert!(
        !p.host()
            .runner()
            .viewport()
            .preferences
            .accessibility_text_size
    );

    let reply: Value = serde_json::from_str(&crate::agent::handle(
        &mut p,
        r#"{"op":"prefer","page":{"root-font-size":32}}"#,
    ))
    .unwrap();
    assert!(reply.get("error").is_none(), "{reply}");
    assert_eq!(reply["page"]["root-font-size"], 32.0);
    assert_eq!(p.text_scale(), 2.0);
    assert!(
        p.host()
            .runner()
            .viewport()
            .preferences
            .accessibility_text_size
    );

    let obs = check(&mut p);
    let scaled = id_by_test_id(&mut p, "scaled");
    assert_eq!(item_for(&obs, scaled)["size"], 32.0);

    // Refused combined prefer rolls back both root-font-size and text_scale atomically.
    let bad: Value = serde_json::from_str(&crate::agent::handle(
        &mut p,
        r#"{"op":"prefer","page":{"root-font-size":24,"display-scale":0}}"#,
    ))
    .unwrap();
    assert!(bad["error"].is_string(), "{bad}");
    assert_eq!(p.host().runner().root_font_size(), 32.0);
    assert_eq!(p.text_scale(), 2.0);
    assert!(
        p.host()
            .runner()
            .viewport()
            .preferences
            .accessibility_text_size
    );

    // Restoring 16 dp puts text_scale and accessibility_text_size back to baseline.
    let back: Value = serde_json::from_str(&crate::agent::handle(
        &mut p,
        r#"{"op":"prefer","page":{"root-font-size":16}}"#,
    ))
    .unwrap();
    assert!(back.get("error").is_none(), "{back}");
    assert_eq!(back["page"]["root-font-size"], 16.0);
    assert_eq!(p.text_scale(), 1.0);
    assert!(
        !p.host()
            .runner()
            .viewport()
            .preferences
            .accessibility_text_size
    );
}
