//! @ref LLP 1039 §5 — bake, first frame, resize, carry and invalid facts.
use crate::source::{boxed, Source};
use exact_kernel::{Kernel, PropId};
use exact_runner::{agent, DataError, DataSource, Runner, RunnerError, Value, Viewport};

struct NoData;

#[test]
fn window_toolbar_intention_survives_compile_bake_and_boot() {
    let plan = contract::compile(
        "component App\n  view\n    row role=\"toolbar\" toolbarPlacement=\"window\" testId=\"commands\"\n      text \"Home\" role=\"heading\" aria-level=1\n",
    )
    .unwrap();
    let runner = Runner::boot(
        contract::bake(plan, boxed(NoData)).unwrap(),
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let key = runner.kernel().find_by_test_id("commands")[0];
    let props = &runner.kernel().node_by_key(key).unwrap().props;
    assert_eq!(props.str(PropId::ToolbarPlacement), Some("window"));
    assert_eq!(props.str(PropId::AccessibilityRole), Some("toolbar"));
}

impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        panic!("host fact reached data: {source}")
    }
    fn ready(&self) -> bool {
        false
    }
}
fn plan() -> exact_plan::Plan {
    contract::bake(
        contract::compile(include_str!("../../../corpus/viewport.contract")).unwrap(),
        boxed(NoData),
    )
    .unwrap()
}
fn present(r: &Runner<Source>, id: &str) -> bool {
    !r.kernel().find_by_test_id(id).is_empty()
}
fn state(r: &Runner<Source>) -> serde_json::Value {
    serde_json::from_str(&agent::state(r)).unwrap()
}

#[test]
fn baked_phone_first_wide_batch_then_one_narrow_commit() {
    let baked = plan();
    let initial = Value::from_bytes(baked.bytes(baked.resources[0].initial)).unwrap();
    assert_eq!(
        initial,
        Value::record(vec![Value::Number(844.0), Value::Number(390.0)])
    );
    assert!(baked.resources[0].reader);
    assert!(!contract::typescript(&baked)
        .unwrap()
        .contains("exactViewport"));
    let mut r = Runner::boot(
        baked,
        boxed(NoData),
        Kernel::with_monospace(),
        Viewport::sized(1280.0, 900.0),
        "/",
    )
    .unwrap();
    assert_eq!(r.kernel().epoch(), 1);
    assert!(present(&r, "wide") && !present(&r, "narrow"));
    assert_eq!(
        state(&r)["resources"]["viewport"],
        serde_json::json!({"width":1280,"height":900})
    );
    let rail = r.kernel().find_by_test_id("rail")[0];
    assert_eq!(
        r.kernel()
            .node_by_key(rail)
            .unwrap()
            .props
            .str(PropId::AccessibilityOrientation),
        Some("vertical")
    );
    let receipt = r.set_viewport(390.0, 844.0).unwrap().unwrap();
    assert_eq!(receipt.epoch, 2);
    assert!(present(&r, "narrow") && !present(&r, "wide"));
    assert!(r.set_viewport(390.0, 844.0).unwrap().is_none());
    assert_eq!(
        state(&r)["resources"]["viewport"],
        serde_json::json!({"width":390,"height":844})
    );
    println!("bake 390x844; boot 1280x900 wide at epoch 1; resize 390x844 narrow at epoch {}; identical resize None", receipt.epoch);
    let carried = r.carry();
    let r = Runner::boot_carrying(
        plan(),
        boxed(NoData),
        Kernel::with_monospace(),
        &carried,
        Viewport::sized(1280.0, 900.0),
        "/",
    )
    .unwrap();
    assert!(present(&r, "wide"));
}

#[test]
fn invalid_sizes_refuse_without_poisoning_and_unread_sizes_do_not_commit() {
    let mut r = Runner::boot(
        plan(),
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    for (width, height) in [
        (0.0, 844.0),
        (-1.0, 844.0),
        (390.0, 0.0),
        (f64::NAN, 844.0),
        (390.0, f64::INFINITY),
    ] {
        assert!(matches!(
            r.set_viewport(width, height),
            Err(RunnerError::InvalidViewport)
        ));
        assert_eq!(r.viewport(), Viewport::default());
        assert!(present(&r, "narrow"));
    }
    assert!(agent::logs(&r, 0).contains("InvalidViewport"));
    assert_eq!(r.set_viewport(1280.0, 900.0).unwrap().unwrap().epoch, 2);
    let plan = contract::compile("component A\n  view\n    text \"empty\"\n").unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(r.set_viewport(1280.0, 900.0).unwrap().is_none());
    assert_eq!(r.viewport().width, 1280.0);
}

#[test]
fn fields_and_arguments_refuse_at_the_fact_boundary() {
    for source in ["shape V\n  width: string\ncomponent A\n  resource viewport = exactViewport() as shape V\n  view\n    text viewport.width\n", "shape V\n  width: number\ncomponent A\n  resource viewport = exactViewport(1) as shape V\n  view\n    text `${viewport.width}`\n"] {
        let p = contract::compile(source).unwrap();
        assert!(contract::bake(p,boxed(NoData)).is_err());
    }
}

#[test]
fn every_declared_viewport_is_reanswered_in_one_commit_by_field_name() {
    let src = r#"shape Width
  width: number
component App
  resource a = exactViewport() as shape Width
  resource b = exactViewport() as shape Width
  view
    column
      text `${a.width}` testId="width-a"
      text `${b.width}` testId="width-b"
"#;
    let plan = contract::bake(contract::compile(src).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let receipt = r.set_viewport(1280.0, 900.0).unwrap().unwrap();
    assert_eq!(receipt.epoch, 2);
    assert_eq!(state(&r)["resources"]["a"]["width"], 1280);
    assert_eq!(state(&r)["resources"]["b"]["width"], 1280);
    assert!(agent::logs(&r, 0).contains("viewport (2 asked again)"));
}

/// LLP 1078 D2: the fold's three fields ride `exactViewport` — the bake
/// answers `continuous`, 1, 1; a host's `set_fold` re-answers every reader
/// in one commit; an unknown or mistyped field is refused at the bake.
#[test]
fn fold_fields_are_viewport_fields_the_bake_answers_flat() {
    let src = r#"shape Fold
  devicePosture: string
  horizontalViewportSegments: number
  verticalViewportSegments: number
component App
  resource m = exactViewport() as shape Fold
  derive two = m.horizontalViewportSegments == 2
  view
    column
      text `${m.devicePosture} ${m.horizontalViewportSegments}x${m.verticalViewportSegments}` testId="fold"
      if two
        text "two panes" testId="panes"
"#;
    let plan = contract::bake(contract::compile(src).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let text = |r: &Runner<Source>, id: &str| {
        let key = r.kernel().find_by_test_id(id)[0];
        r.kernel()
            .node_by_key(key)
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text)
            .unwrap_or_default()
            .to_string()
    };
    assert_eq!(text(&r, "fold"), "continuous 1x1");
    assert!(r.kernel().find_by_test_id("panes").is_empty());
    let state: serde_json::Value = serde_json::from_str(&agent::state(&r)).unwrap();
    assert_eq!(state["device"]["devicePosture"], "continuous");
    assert_eq!(state["device"]["horizontalViewportSegments"], 1);
    let folded = exact_runner::Fold {
        posture: exact_runner::Posture::Folded,
        cols: 2,
        rows: 1,
    };
    let receipt = r.set_fold(folded).unwrap().unwrap();
    assert_eq!(receipt.epoch, 2, "one commit");
    assert_eq!(text(&r, "fold"), "folded 2x1");
    assert_eq!(r.kernel().find_by_test_id("panes").len(), 1);
    assert!(r.set_fold(folded).unwrap().is_none(), "the same fold again");
    assert!(matches!(
        r.set_fold(exact_runner::Fold { cols: 0, ..folded }),
        Err(RunnerError::InvalidViewport)
    ));
    assert_eq!(r.viewport().fold, folded, "nothing changed");
    // A resize re-answers the same resource (one source, LLP 1039 D2) and
    // keeps the fold.
    assert!(r.set_viewport(900.0, 600.0).unwrap().is_some());
    assert_eq!(r.viewport().fold, folded, "a resize keeps the fold");
    assert_eq!(text(&r, "fold"), "folded 2x1");
    let state: serde_json::Value = serde_json::from_str(&agent::state(&r)).unwrap();
    assert_eq!(state["device"]["devicePosture"], "folded");
    assert_eq!(state["device"]["horizontalViewportSegments"], 2);
    for wrong in [
        "shape F\n  devicePosture: number\ncomponent A\n  resource m = exactViewport() as shape F\n  view\n    text `${m.devicePosture}`\n",
        "shape F\n  hingeAngle: number\ncomponent A\n  resource m = exactViewport() as shape F\n  view\n    text `${m.hingeAngle}`\n",
    ] {
        assert!(contract::bake(contract::compile(wrong).unwrap(), boxed(NoData)).is_err(), "{wrong}");
    }
}

#[test]
fn a_postures_type_is_checked_when_its_value_is_unread_or_interpolated() {
    for (ty, text) in [
        ("number", "`${fold.devicePosture}`"),
        ("bool", "`${fold.devicePosture}`"),
        ("option<string>", "\"fold\""),
        ("string[]", "\"fold\""),
    ] {
        let source = format!("shape Fold\n  devicePosture: {ty}\ncomponent App\n  resource fold = exactViewport() as shape Fold\n  view\n    text {text}\n");
        let plan = contract::compile(&source).unwrap();
        let why = match contract::bake(plan, boxed(NoData)) {
            Err(contract::BakeError::Runner(RunnerError::Shape { resource, why })) => {
                assert_eq!(resource, "fold");
                why
            }
            other => panic!("devicePosture: {ty}: expected a shape refusal, got {other:?}"),
        };
        assert!(
            why.contains("Fold.devicePosture") && why.contains("continuous"),
            "{why}"
        );
        let repaired = source.replace(&format!("devicePosture: {ty}"), "devicePosture: string");
        contract::bake(contract::compile(&repaired).unwrap(), boxed(NoData)).unwrap();
    }
}

#[test]
fn fullscreen_is_a_bool_viewport_field_and_wrong_types_name_the_type() {
    let source = "shape Viewport\n  fullscreen: bool\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text (viewport.fullscreen ? \"full\" : \"window\") testId=\"fs\"\n";
    let plan = contract::bake(contract::compile(source).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert_eq!(state(&r)["resources"]["viewport"]["fullscreen"], false);
    assert_eq!(state(&r)["device"]["fullscreen"], false);
    let full = exact_runner::Preferences {
        fullscreen: true,
        ..Default::default()
    };
    assert!(r.set_preferences(full).unwrap().is_some());
    assert_eq!(state(&r)["resources"]["viewport"]["fullscreen"], true);
    assert_eq!(state(&r)["device"]["fullscreen"], true);

    let wrong = "shape Viewport\n  fullscreen: string\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text viewport.fullscreen\n";
    let wrong_plan = contract::compile(wrong).unwrap();
    for err in [
        contract::check(&wrong_plan).unwrap_err(),
        contract::bake(wrong_plan, boxed(NoData)).unwrap_err(),
    ] {
        let why = match err {
            contract::BakeError::Runner(RunnerError::Shape { resource, why }) => {
                assert_eq!(resource, "viewport");
                why
            }
            other => panic!("fullscreen: string: expected a shape refusal, got {other:?}"),
        };
        assert!(
            why.contains("Viewport.fullscreen") && why.contains("String") && why.contains("false"),
            "{why}"
        );
    }

    // `gpuTier: enum<"low", "mid", "high">` conforms to the default tier ("high")
    // across both `check` and `bake` (ungated and gated).
    for gated in ["", " when active"] {
        let state_line = if gated.is_empty() {
            ""
        } else {
            "  state active = false\n"
        };
        let tier_src = format!(
            "shape Viewport\n  gpuTier: enum<\"low\", \"mid\", \"high\">\ncomponent App\n{state_line}  resource viewport = exactViewport(){gated} as shape Viewport\n  view\n    text \"tier\"\n"
        );
        let tier_plan = contract::compile(&tier_src).unwrap();
        contract::check(&tier_plan).unwrap();
        let baked = contract::bake(tier_plan, boxed(NoData)).unwrap();
        if gated.is_empty() {
            let runner = Runner::boot(
                baked,
                boxed(NoData),
                Kernel::with_monospace(),
                Viewport::default(),
                "/",
            )
            .unwrap();
            assert_eq!(state(&runner)["resources"]["viewport"]["gpuTier"], "high");
        }
    }

    // Gated (`when active`) readers whose gate starts closed are validated before boot too.
    for (field, bad_ty, good_ty) in [
        ("fullscreen", "string", "bool"),
        ("width", "string", "number"),
    ] {
        let gated_bad = format!("shape Viewport\n  {field}: {bad_ty}\ncomponent App\n  state active = false\n  resource viewport = exactViewport() when active as shape Viewport\n  view\n    text \"wait\"\n");
        let plan = contract::compile(&gated_bad).unwrap();
        for err in [
            contract::check(&plan).unwrap_err(),
            contract::bake(plan, boxed(NoData)).unwrap_err(),
        ] {
            match err {
                contract::BakeError::Runner(RunnerError::Shape { resource, why }) => {
                    assert_eq!(resource, "viewport");
                    assert!(why.contains(&format!("Viewport.{field}")), "{why}");
                }
                other => panic!("gated {field}: {bad_ty}: expected shape refusal, got {other:?}"),
            }
        }
        let gated_ok = gated_bad.replace(
            &format!("{field}: {bad_ty}"),
            &format!("{field}: {good_ty}"),
        );
        let plan = contract::compile(&gated_ok).unwrap();
        contract::check(&plan).unwrap();
        contract::bake(plan, boxed(NoData)).unwrap();
    }
}

#[test]
fn display_ratio_is_optional_host_data_and_updates_without_display_lengths() {
    let plan = contract::bake(contract::compile(
        "shape Viewport\n  devicePixelRatio: option<number>\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text \"Display\"\n",
    ).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan.clone(),
        boxed(NoData),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert_eq!(
        r.resource("viewport"),
        Some(&Value::record(vec![Value::NONE]))
    );
    for scale in [1.0, 2.0, 1.5] {
        assert!(r.set_display_scale(scale).unwrap().is_some());
        assert_eq!(
            r.resource("viewport"),
            Some(&Value::record(vec![Value::some(Value::Number(scale))]))
        );
        assert!(r.set_display_scale(scale).unwrap().is_none());
    }
    for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(r.set_display_scale(scale).is_err());
        assert_eq!(r.viewport().device_pixel_ratio, Some(1.5));
    }
    assert!(r.take_store_writes().is_empty());
    let carried = r.carry();
    let fresh = Runner::boot_carrying(
        plan.clone(),
        boxed(NoData),
        Kernel::with_monospace(),
        &carried,
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert_eq!(
        fresh.resource("viewport"),
        Some(&Value::record(vec![Value::NONE]))
    );
    let mut kernel = Kernel::with_monospace();
    kernel.set_display_scale(1.0).unwrap();
    let primed = Runner::boot(plan, boxed(NoData), kernel, Viewport::default(), "/").unwrap();
    assert_eq!(
        primed.resource("viewport"),
        Some(&Value::record(vec![Value::some(Value::Number(1.0))]))
    );
}

#[test]
fn numeric_safe_area_and_segments_follow_document_environment() {
    let plan = contract::bake(
        contract::compile(
            r#"shape Segment
  height: number
  x: number
  width: number
  y: number
shape Viewport
  safeAreaTop: number
  safeAreaRight: number
  safeAreaBottom: number
  safeAreaLeft: number
  segments: Segment[]
component App
  resource viewport = exactViewport() as shape Viewport
  view
    text `${viewport.safeAreaTop}`
"#,
        )
        .unwrap(),
        boxed(NoData),
    )
    .unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Viewport::sized(900., 600.),
        "/",
    )
    .unwrap();
    assert_eq!(
        state(&r)["resources"]["viewport"]["segments"],
        serde_json::json!([{ "x": 0, "y": 0, "width": 900, "height": 600 }])
    );
    r.kernel_mut()
        .set_env(exact_kernel::Env::new(24., 1., 34., 2.))
        .unwrap();
    assert!(r.refresh_geometry().unwrap().is_some());
    assert!(r.refresh_geometry().unwrap().is_none());
    let v = &state(&r)["resources"]["viewport"];
    assert_eq!(
        [
            v["safeAreaTop"].as_f64(),
            v["safeAreaRight"].as_f64(),
            v["safeAreaBottom"].as_f64(),
            v["safeAreaLeft"].as_f64()
        ],
        [Some(24.), Some(1.), Some(34.), Some(2.)]
    );
    let fold = exact_runner::Fold {
        posture: exact_runner::Posture::Folded,
        cols: 2,
        rows: 1,
    };
    for gap in [20., 40.] {
        r.kernel_mut()
            .set_segments(
                2,
                1,
                vec![
                    exact_kernel::Rect::new(0., 0., 450. - gap / 2., 600.),
                    exact_kernel::Rect::new(450. + gap / 2., 0., 450. - gap / 2., 600.),
                ],
            )
            .unwrap();
        assert!(r.set_fold(fold).unwrap().is_some());
        assert_eq!(
            state(&r)["resources"]["viewport"]["segments"][1]["x"],
            450. + gap / 2.
        );
        assert!(r.set_fold(fold).unwrap().is_none());
    }
    r.kernel_mut().set_segments(1, 1, vec![]).unwrap();
    r.set_fold(exact_runner::Fold::FLAT).unwrap();
    r.set_viewport(600., 900.).unwrap();
    assert_eq!(
        state(&r)["resources"]["viewport"]["segments"],
        serde_json::json!([{ "x": 0, "y": 0, "width": 600, "height": 900 }])
    );
    assert!(r.take_store_writes().is_empty());
}

#[test]
fn refused_numeric_geometry_restores_the_previous_environment() {
    let plan = contract::compile(
        r#"shape Viewport
  safeAreaTop: number
component App
  resource viewport = exactViewport() as shape Viewport
  derive quotient = 1 / (24 - viewport.safeAreaTop)
  view
    text `${quotient}`
"#,
    )
    .unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    r.kernel_mut()
        .set_env(exact_kernel::Env::new(24., 0., 0., 0.))
        .unwrap();
    assert!(r.refresh_geometry().is_err());
    assert_eq!(r.kernel().env().top, 0.);
    assert_eq!(state(&r)["resources"]["viewport"]["safeAreaTop"], 0.);
    r.kernel_mut()
        .set_env(exact_kernel::Env::new(12., 0., 0., 0.))
        .unwrap();
    assert!(r.refresh_geometry().unwrap().is_some());
    assert_eq!(state(&r)["resources"]["viewport"]["safeAreaTop"], 12.);
}

#[test]
fn refused_first_display_scale_keeps_the_absence_of_a_report() {
    let plan = contract::compile(
        r#"shape Viewport
  devicePixelRatio: option<number>
component App
  resource viewport = exactViewport() as shape Viewport
  derive ratio = match viewport.devicePixelRatio { case some(n) => n, case none => 1 }
  derive quotient = 1 / (2 - ratio)
  view
    text `${quotient}`
"#,
    )
    .unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert!(r.set_display_scale(2.0).is_err());
    assert_eq!(r.viewport().device_pixel_ratio, None);
    assert_eq!(r.kernel().reported_display_scale(), None);
    assert!(r.set_display_scale(1.5).unwrap().is_some());
    assert_eq!(r.viewport().device_pixel_ratio, Some(1.5));
}

#[test]
fn bottom_toolbar_belongs_to_one_route_column() {
    let bar = "row role=\"toolbar\" toolbarPlacement=\"bottom\"";
    let route = |body: &str| {
        format!(
            "component App\n  state left = true\n  state right = false\n  view\n    main navigationKey=\"home\"\n      column navigationKey=\"home\"\n{body}\n"
        )
    };
    for (body, id) in [
        (
            format!("        {bar}\n        {bar}"),
            "lower-toolbar-count",
        ),
        (
            format!("        column\n          {bar}"),
            "lower-toolbar-place",
        ),
        (
            "        row toolbarPlacement=\"bottom\"".into(),
            "lower-toolbar-place",
        ),
        (
            "        row toolbarPlacement=\"\"".into(),
            "lower-attr-value",
        ),
        (
            "        row toolbarPlacement=\"botom\"".into(),
            "lower-attr-value",
        ),
    ] {
        assert_eq!(
            contract::compile(&route(&body)).unwrap_err().id,
            id,
            "{body}"
        );
    }
    for body in [
        format!(
            "        if left == right\n          {bar}\n        if left != right\n          {bar}"
        ),
        format!("        for n in [1,2] key=n\n          if n == 1\n            {bar}"),
        format!(
            "        if left == right\n          {bar}\n        if left != right\n          text \"Different\""
        ),
        format!("        {bar}\n        if left\n          {bar}"),
    ] {
        let (plan, warnings) = contract::compile_warned(&route(&body));
        plan.unwrap();
        assert!(
            !warnings.iter().any(|w| w.id == "lower-toolbar-last"),
            "{body}"
        );
    }
    for before in [
        format!("        {bar}"),
        format!("        if left\n          {bar}"),
    ] {
        let (plan, warnings) =
            contract::compile_warned(&route(&format!("{before}\n        text \"After\"")));
        plan.unwrap();
        assert_eq!(
            warnings
                .iter()
                .filter(|w| w.id == "lower-toolbar-last")
                .count(),
            1
        );
    }
    let dir = crate::scratch::Scratch::new(format!("toolbar-hosts-{}", std::process::id()));
    std::fs::write(
        dir.join("app.contract"),
        route(&format!(
            "        {bar}\n          if left\n            progress"
        )),
    )
    .unwrap();
    for target in ["web", "ios"] {
        std::fs::write(
            dir.join("app.json"),
            format!(r#"{{"app":{{"name":"Bar","id":"dev.test.bar"}},"host":{{"{target}":{{}}}}}}"#),
        )
        .unwrap();
        let (plan, _) = contract::compile_path_all_warned(&dir.join("app.contract"), false);
        if target == "web" {
            plan.unwrap();
        } else {
            assert_eq!(plan.err().unwrap()[0].id, "lower-toolbar-item");
        }
    }
}

#[test]
fn bottom_toolbar_warns_only_for_a_proven_visit_under_native_tabs() {
    let dir = crate::scratch::Scratch::new(format!("toolbar-tabs-{}", std::process::id()));
    let manifest = dir.join("app.json");
    std::fs::write(
        &manifest,
        r#"{"app":{"id":"dev.test.tabs","name":"Tabs"},"host":{"ios":{}}}"#,
    )
    .unwrap();
    let route = include_str!("../../../../host/apple/tests/fixtures/static-toolbar-tabs.contract");
    let root = include_str!("../../../../host/apple/tests/fixtures/bottom-toolbar.contract");
    let conditional =
        include_str!("../../../../host/apple/tests/fixtures/bottom-toolbar-tabs.contract");
    let list = "row role=\"tablist\"";
    let row = "row role=\"toolbar\" toolbarPlacement=\"bottom\"";
    let names = &["typography", "swift", "detail", "single"][..];
    let check = |source: &str, expected: &[&str]| {
        let file = dir.join("app.contract");
        std::fs::write(&file, source).unwrap();
        let (plan, warnings) = contract::compile_path_all_warned(&file, false);
        plan.unwrap();
        let collisions: Vec<_> = warnings
            .iter()
            .filter(|w| w.id.starts_with("lower-toolbar-tab"))
            .collect();
        if expected.is_empty() {
            assert!(collisions.is_empty(), "{source}: {collisions:?}");
            return;
        }
        let [w] = &collisions[..] else {
            panic!("{source}: {collisions:?}")
        };
        assert!(
            w.message.contains("On an iPhone, UIKit draws")
                && w.message.contains("under the app's tab bar")
        );
        if expected == ["home"] {
            assert_eq!(w.id, "lower-toolbar-tab-root");
            assert!(
                w.message.contains("`home` tab root")
                    && w.message.contains("header or push the screen")
            );
        } else {
            assert_eq!(w.id, "lower-toolbar-tabs");
            let names = expected
                .iter()
                .map(|n| format!("\"{n}\""))
                .collect::<Vec<_>>()
                .join(", ");
            let guard = if expected.len() == 1 {
                format!("top(nav).name == {names}")
            } else {
                format!("[{names}].includes(top(nav).name)")
            };
            let display = format!("display=({guard} ? \"none\" : \"flex\")");
            assert!(
                w.message
                    .contains(&format!("`{display}` on the app's tablist")),
                "{}",
                w.message
            );
            std::fs::write(&file, source.replace(list, &format!("{list} {display}"))).unwrap();
            contract::compile_path(&file).unwrap();
        }
    };
    check(route, names);
    check(&route.replace("if e.name == \"typography\" or e.name == \"swift\" or e.name == \"single\" or e.name == \"detail\"", "if e.name == \"swift\""), &["swift"]);
    check(root, &["home"]);
    check(conditional, &[]);

    let first_list = route.find("      row role=\"tablist\"").unwrap();
    let page = route.find("\ncomponent Page").unwrap();
    let root_only = format!(
        "{}      if top(nav).name == \"labs\"\n{}\n{}",
        &route[..first_list],
        route[first_list..page]
            .lines()
            .map(|l| format!("  {l}"))
            .collect::<Vec<_>>()
            .join("\n"),
        &route[page..]
    );
    let app_drawn = route
        .replace(
            "component ToolbarTabs",
            "style Painted\n  appearance=\"none\"\n\ncomponent ToolbarTabs",
        )
        .replace(list, &format!("{list} class=Painted"));
    for source in [
        root_only, app_drawn,
        route.replace("component ToolbarTabs", "shape PinnedLocation\n  id: number\nfn top(r: Router): PinnedLocation = PinnedLocation(id=0)\ncomponent ToolbarTabs"),
        route.replace("              else\n                Page", "              else if e.name == \"labs\"\n                column navigationKey=`${e.id}` role=\"tablist\"\n                  button role=\"tab\" aria-controls=\"panel-controls\"\n                    text \"Controls\"\n              else\n                Page"),
        route.replace(list, &format!("{list} display=\"none\"")),
        route.replace(list, &format!("{list} display=\"flex\"")),
        route.replace(list, &format!("{list} display=(top(nav).name == \"swift\" ? \"none\" : \"flex\")")),
        route.replace("aria-controls=`panel-", "aria-controls=`other-"),
        route.replace(row, &format!("{row} display=\"none\"")),
        route.replace("                    button testId=\"widget\"", "                    if last == \"\"\n                      button testId=\"widget\"")
            .replace("                      text \"Widget\"", "                        text \"Widget\""),
        route.replace("column navigationKey=visit", "column navigationKey=visit navigationPresentation=\"modal\""),
    ] { check(&source, &[]); }
    let start = route
        .find("                  row role=\"toolbar\"")
        .unwrap();
    let end = route
        .find("              else\n                Page")
        .unwrap();
    let indent = |text: &str| text.lines().map(|l| format!("  {l}\n")).collect::<String>();
    let toolbar = &route[start..end];
    for block in [
        format!("                  for n in [1] key=n\n{}", indent(toolbar)),
        format!("                  match some(1)\n                    case some(n)\n{}                    case none\n                      text \"None\"\n", indent(&indent(toolbar))),
        format!("                  {row}\n                    spacer\n"),
    ] {
        check(&route.replace(toolbar, &block), &[]);
    }
    check(
        &route.replace(
            toolbar,
            &format!("{toolbar}                  if last == \"\"\n                    {row}\n                      spacer\n"),
        ),
        names,
    );
    // Detail itself is pushed, but its Section parent starts a presented stack.
    let presented = route.replace("              else\n                Page", "              else if e.name == \"section\"\n                column navigationKey=`${e.id}` navigationPresentation=\"modal\"\n                  text \"Section\"\n              else\n                Page");
    check(&presented, &["typography", "swift", "single"]);
    let outside_tabs = route
        .replace(
            "    section \"/section\"\n      detail \"/section/detail\"",
            "    section \"/section\"",
        )
        .replace(
            "  tab sound \"/sound\"",
            "  tab sound \"/sound\"\n  detail \"/detail\"",
        );
    check(&outside_tabs, &["typography", "swift", "single"]);

    for host in [
        r#"{"app":{"id":"dev.test.tabs","name":"Tabs"},"host":{"ios":{"deviceFamily":["ipad"]}}}"#,
        r#"{"app":{"id":"dev.test.tabs","name":"Tabs"},"host":{"web":{}}}"#,
        r#"{"app":{"id":"dev.test.tabs","name":"Tabs"},"host":{"android":{}}}"#,
    ] {
        std::fs::write(&manifest, host).unwrap();
        check(route, &[]);
    }
}

#[test]
fn shared_placement_action_keeps_its_old_words_and_cannot_make_an_unchecked_bottom_toolbar() {
    let source = r#"component App
  state placement = "window"
  action place(value: string)
    placement = value
  view
    column
      row role="toolbar" toolbarPlacement=placement testId="tools"
        text "Actions"
      button "Keyboard" testId="keys" press=place("keyboard")
      button "Bottom" testId="bad" press=place("bottom")
"#;
    let plan = contract::bake(contract::compile(source).unwrap(), boxed(NoData)).unwrap();
    let mut runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let key = runner.kernel().find_by_test_id("tools")[0];
    for (button, expected) in [
        ("keys", Some("keyboard")),
        ("bad", None),
        ("keys", Some("keyboard")),
    ] {
        let target = runner.kernel().find_by_test_id(button)[0];
        let id = runner.kernel().node_by_key(target).unwrap().id;
        runner.dispatch(id, exact_runner::Event::Press).unwrap();
        assert_eq!(
            runner
                .kernel()
                .node_by_key(key)
                .unwrap()
                .props
                .str(PropId::ToolbarPlacement),
            expected
        );
    }
    assert!(agent::logs(&runner, 0).contains("write a literal bottom toolbar row"));
}

#[test]
fn child_gated_device_fact_and_device_fact_mutation_refresh_bind_to_child() {
    // Gated child device fact compiles with and without a same-named root state,
    // and its gate reads the child's prop rather than the root's `active`.
    let gated_without_root = r#"shape VP
  width: number
component App
  state ready = true
  view
    Child(active=ready)
component Child
  props
    active: bool
  resource vp = exactViewport() when active as shape VP
  view
    text `${vp.width}` testId="w"
"#;
    contract::compile(gated_without_root).unwrap();

    let gated_with_root = r#"shape VP
  width: number
component App
  state active = false
  state ready = true
  action toggleReady
    ready = not ready
  view
    column
      button "Toggle" testId="toggle" press=toggleReady
      Child(active=ready)
component Child
  props
    active: bool
  resource vp = exactViewport() when active as shape VP
  view
    text `${vp.width}` testId="w"
"#;
    let plan = contract::compile(gated_with_root).unwrap();
    let gate_arg = plan.resources[0].gate.iter().next().unwrap();
    let gate = plan.code(plan.arg(gate_arg).expr);
    let loaded_slots: Vec<u64> = exact_runner::vm::instructions(gate)
        .map(Result::unwrap)
        .filter(|ins| ins.op == exact_plan::Opcode::LoadSlot)
        .map(|ins| ins.args[0])
        .collect();
    let ready_slot = plan
        .slots
        .iter()
        .position(|s| plan.str(s.name) == "ready")
        .unwrap() as u64;
    assert_eq!(loaded_slots, vec![ready_slot]);

    // Child mutation refreshing a hoisted device fact compiles without a root
    // `vp`, and with a root `vp` still refreshes `vp@Child` rather than root `vp`.
    let refresh_without_root = r#"shape VP
  width: number
component App
  view
    Child()
component Child
  resource vp = exactViewport() as shape VP
  mutation save as shape number refreshes vp
  view
    text `${vp.width}`
"#;
    let plan = contract::compile(refresh_without_root).unwrap();
    let range = plan.mutations[0].refreshes;
    let refreshed: Vec<&str> = plan.mutation_refreshes
        [range.start as usize..(range.start + range.len) as usize]
        .iter()
        .map(|row| plan.str(plan.resources[row.resource.0 as usize].name))
        .collect();
    assert_eq!(refreshed, vec!["vp@Child"]);

    let refresh_with_root = r#"shape VP
  width: number
component App
  resource vp = loadRoot() as shape number
  view
    column
      text `${vp}`
      Child()
component Child
  resource vp = exactViewport() as shape VP
  mutation save as shape number refreshes vp
  view
    text `${vp.width}`
"#;
    let plan = contract::compile(refresh_with_root).unwrap();
    let range = plan.mutations[0].refreshes;
    let refreshed: Vec<(&str, &str)> = plan.mutation_refreshes
        [range.start as usize..(range.start + range.len) as usize]
        .iter()
        .map(|row| {
            let r = &plan.resources[row.resource.0 as usize];
            (plan.str(r.name), plan.str(r.source))
        })
        .collect();
    assert_eq!(refreshed, vec![("vp@Child", "exactViewport")]);

    // A package component may still declare a gated device fact.
    let dir = std::env::temp_dir().join(format!("exact-pkg-gated-vp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("node_modules/pkg/src")).unwrap();
    std::fs::write(
        dir.join("node_modules/pkg/package.json"),
        r#"{"name":"pkg","exports":{"./card":"./src/card.contract"}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("node_modules/pkg/src/card.contract"),
        "shape VP\n  width: number\ncomponent Card\n  props\n    active: bool\n  resource vp = exactViewport() when active as shape VP\n  view\n    text `${vp.width}`\n",
    )
    .unwrap();
    let root = dir.join("app.contract");
    std::fs::write(
        &root,
        "use Card from \"pkg/card\"\ncomponent App\n  state on = true\n  view\n    Card(active=on)\n",
    )
    .unwrap();
    let compiled = contract::compile_path(&root);
    let _ = std::fs::remove_dir_all(&dir);
    compiled.unwrap();
}

#[test]
fn bake_refuses_viewport_and_page_enums_narrower_than_host_answers() {
    for (label, source, expected_parts) in [
        (
            "pointer narrow",
            "shape VP\n  pointer: enum<\"fine\">\ncomponent App\n  resource vp = exactViewport() as shape VP\n  view\n    text vp.pointer\n",
            &["VP.pointer", "\"coarse\"", "\"none\""][..],
        ),
        (
            "pointer gated narrow",
            "shape VP\n  pointer: enum<\"fine\">\ncomponent App\n  state active = false\n  resource vp = exactViewport() when active as shape VP\n  view\n    text \"wait\"\n",
            &["VP.pointer", "\"coarse\"", "\"none\""][..],
        ),
        (
            "anyPointer narrow",
            "shape VP\n  anyPointer: enum<\"fine\">[]\ncomponent App\n  resource vp = exactViewport() as shape VP\n  view\n    text \"ptr\"\n",
            &["VP.anyPointer", "\"coarse\""][..],
        ),
        (
            "prefersColorScheme narrow",
            "shape VP\n  prefersColorScheme: enum<\"light\">\ncomponent App\n  resource vp = exactViewport() as shape VP\n  view\n    text vp.prefersColorScheme\n",
            &["VP.prefersColorScheme", "\"dark\""][..],
        ),
        (
            "gpuTier narrow",
            "shape VP\n  gpuTier: enum<\"high\">\ncomponent App\n  resource vp = exactViewport() as shape VP\n  view\n    text vp.gpuTier\n",
            &["VP.gpuTier", "\"mid\"", "\"low\""][..],
        ),
        (
            "page visibilityState narrow",
            "shape Pg\n  visibilityState: enum<\"visible\">\ncomponent App\n  resource pg = exactPage() as shape Pg\n  view\n    text pg.visibilityState\n",
            &["Pg.visibilityState", "\"hidden\""][..],
        ),
        (
            "transport state narrow",
            "shape Tr\n  state: enum<\"stopped\">\ncomponent App\n  resource tr = exactTransport() as shape Tr\n  view\n    text tr.state\n",
            &["Tr.state", "\"playing\""][..],
        ),
        (
            "midi state narrow",
            "shape M\n  state: enum<\"prompt\">\ncomponent App\n  resource m = exactMIDI() as shape M\n  view\n    text m.state\n",
            &["M.state", "\"granted\"", "\"denied\"", "\"unavailable\""][..],
        ),
        (
            "midi port state narrow",
            "shape Port\n  id: string\n  state: enum<\"connected\">\nshape M\n  inputs: Port[]\ncomponent App\n  resource m = exactMIDI() as shape M\n  view\n    text \"midi\"\n",
            &["Port.state", "\"disconnected\""][..],
        ),
    ] {
        let plan = contract::compile(source).unwrap();
        for err in [
            contract::check(&plan).unwrap_err(),
            contract::bake(plan, boxed(NoData)).unwrap_err(),
        ] {
            match err {
                contract::BakeError::Runner(RunnerError::Shape { why, .. }) => {
                    for part in expected_parts {
                        assert!(why.contains(part), "{label}: expected {part} in {why}");
                    }
                }
                other => panic!("{label}: expected RunnerError::Shape, got {other:?}"),
            }
        }
    }

    // Complete enums for viewport, page, transport, and MIDI pass check and bake.
    let valid = r#"shape VP
  pointer: enum<"fine", "coarse", "none">
  anyPointer: enum<"coarse", "fine">[]
  hover: enum<"hover", "none">
  prefersColorScheme: enum<"light", "dark">
shape Pg
  visibilityState: enum<"visible", "hidden">
  dir: enum<"ltr", "rtl">
shape Tr
  state: enum<"stopped", "waiting", "countin", "playing">
  clock: enum<"internal", "midi">
shape Port
  id: string
  state: enum<"connected", "disconnected">
shape M
  state: enum<"prompt", "granted", "denied", "unavailable">
  inputs: Port[]
component App
  resource vp = exactViewport() as shape VP
  resource pg = exactPage() as shape Pg
  resource tr = exactTransport() as shape Tr
  resource m = exactMIDI() as shape M
  view
    text `${vp.pointer} ${pg.visibilityState} ${tr.state} ${m.state}`
"#;
    let plan = contract::compile(valid).unwrap();
    contract::check(&plan).unwrap();
    contract::bake(plan, boxed(NoData)).unwrap();
}
