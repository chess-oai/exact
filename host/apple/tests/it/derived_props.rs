//! What layout derives on a node (`emit_layout`) is layout's to set and clear: an update of the node's authored
//! props leaves it as it is, so the host never sees it go and come back (`update_props`).

use crate::host::{view, NoData};
use exact_apple::{host::OwnerReports, Host};
use exact_kernel::{BlockAxis, HostBlock, MonospaceMeasurer, OwnerUpdate};
use exact_runner::Event;
use serde_json::Value;

/// The `props` ops on `id` in `batch`.
fn props_ops(batch: &str, id: u32) -> Vec<Value> {
    let json: Value = serde_json::from_str(batch).unwrap();
    json["ops"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|op| op["op"] == "props" && op["id"] == id)
        .cloned()
        .collect()
}

/// The `scrollTerms` ops on `id` in `batch`.
fn scroll_terms_ops(batch: &str, id: u32) -> Vec<Value> {
    let json: Value = serde_json::from_str(batch).unwrap();
    json["ops"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|op| op["op"] == "scrollTerms" && op["id"] == id)
        .cloned()
        .collect()
}

#[test]
fn an_update_of_a_pictures_props_leaves_the_extension_layout_gave_it() {
    // A picture that mirrors itself (`-exact-safe-area-extend`, a length on its top so the kernel sizes that edge
    // with no safe area), its label changed by a press
    let plan = contract::compile(
        r#"component Hero
  state dim = false
  action toggle
    dim = not dim
  view
    column width="100%" height="100%"
      image "assets/hero.jpg" testId="hero" width="100%" height=200 aria-label=(dim ? "Dimmed" : "Hero")
        -exact-safe-area-extend="top start end" -exact-safe-area-extend-bounds="20 0 0 0"
      button testId="toggle" press=toggle height=44
        text "Toggle"
"#,
    )
    .unwrap();
    let (mut host, first) = Host::boot(
        &plan.encode(),
        NoData,
        Box::new(MonospaceMeasurer::default()),
        390.0,
        600.0,
    )
    .unwrap();
    let hero = view(&host, "hero");
    let set: Vec<Value> = props_ops(&first, hero)
        .iter()
        .map(|op| op["set"].clone())
        .collect();
    assert!(
        set.iter().any(|s| s["boxExtension"] == "20 0 0 0"),
        "{set:?}"
    );

    let pressed = host.dispatch_at(view(&host, "toggle"), Event::Press, 0.0);
    let ops = props_ops(&pressed, hero);
    assert!(
        ops.iter()
            .any(|op| op["set"]["accessibilityLabel"] == "Dimmed"),
        "the label changes: {ops:?}"
    );
    for op in &ops {
        let cleared = op["clear"].as_array().unwrap();
        assert!(!cleared.iter().any(|k| k == "boxExtension"), "{op}");
        assert!(op["set"].get("boxExtension").is_none(), "{op}");
    }
}

#[test]
fn a_band_change_updates_and_clears_a_box_extension_without_moving_its_frame() {
    // Route 1 clears its safe area and holds a vertical scroller with an extending hero;
    // Route 2 ignores its container safe area so a band change moves no frame at all while
    // updating and clearing `boxExtension` through `emit_reach`.
    let plan = contract::compile(
        r#"component Page
  view
    column width="100%" height="100%"
      column testId="route-scroll" width="100%" height="50%"
        scroll flex=1 min-height=0
          image "assets/hero.jpg" testId="hero" width="100%" height=200 -exact-safe-area-extend="top start end"
      column testId="route-fixed" width="100%" height="50%" -exact-safe-area-ignore="container"
        image "assets/hero.jpg" testId="fixed" width=900 height=200 -exact-safe-area-extend="end"
"#,
    )
    .unwrap();
    let (mut host, _) = Host::boot(
        &plan.encode(),
        NoData,
        Box::new(MonospaceMeasurer::default()),
        951.0,
        669.0,
    )
    .unwrap();
    let route_scroll = view(&host, "route-scroll");
    let route_fixed = view(&host, "route-fixed");
    let hero = view(&host, "hero");
    let fixed = view(&host, "fixed");
    let block = HostBlock {
        tactic: Default::default(),
        width: BlockAxis::Is(951.0),
        height: BlockAxis::Is(669.0),
    };
    let set_bands = |host: &mut Host<NoData>, b_scroll: [f32; 4], b_fixed: [f32; 4]| {
        host.set_claims(
            &[],
            &[(route_scroll, Some(block)), (route_fixed, Some(block))],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            OwnerReports {
                updates: vec![
                    (
                        route_scroll,
                        OwnerUpdate {
                            band: Some(b_scroll),
                            bounds: Some((951.0, 669.0)),
                            ..OwnerUpdate::default()
                        },
                    ),
                    (
                        route_fixed,
                        OwnerUpdate {
                            band: Some(b_fixed),
                            bounds: Some((951.0, 669.0)),
                            ..OwnerUpdate::default()
                        },
                    ),
                ],
                ..Default::default()
            },
        )
    };

    let open = set_bands(&mut host, [0.0, 84.0, 34.0, 320.0], [0.0, 0.0, 0.0, 0.0]);
    assert!(
        props_ops(&open, hero)
            .iter()
            .any(|op| op["set"]["boxExtension"] == "0 84 0 320"),
        "hero extends into the vertical scroller's reached side bands: {open}"
    );
    assert!(
        props_ops(&open, fixed)
            .iter()
            .all(|op| op["set"].get("boxExtension").is_none()),
        "no extension while fixed route has zero band: {open}"
    );

    // Side band arrives on `route-fixed` (whose frame does not move) and sidebar leaves `route-scroll`.
    let shifted = set_bands(&mut host, [0.0, 84.0, 34.0, 0.0], [0.0, 84.0, 0.0, 0.0]);
    assert!(
        props_ops(&shifted, hero)
            .iter()
            .any(|op| op["set"]["boxExtension"] == "0 84 0 0"),
        "hero updates as left band goes away: {shifted}"
    );
    let fixed_frames: Vec<Value> = serde_json::from_str::<Value>(&shifted).unwrap()["ops"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|op| op["op"] == "frame" && op["id"] == fixed)
        .cloned()
        .collect();
    assert!(
        fixed_frames.is_empty(),
        "fixed box did not move frames: {fixed_frames:?}"
    );
    assert!(
        props_ops(&shifted, fixed)
            .iter()
            .any(|op| op["set"]["boxExtension"] == "0 51 0 0"),
        "boxExtension still emitted on band-only change: {shifted}"
    );

    // Side bands drop back to zero: both extensions are cleared.
    let cleared = set_bands(&mut host, [0.0, 0.0, 34.0, 0.0], [0.0, 0.0, 0.0, 0.0]);
    for id in [hero, fixed] {
        let ops = props_ops(&cleared, id);
        assert!(
            ops.iter().any(|op| {
                op["clear"]
                    .as_array()
                    .is_some_and(|c| c.iter().any(|k| k == "boxExtension"))
                    && op["set"].get("boxExtension").is_none()
            }),
            "node {id} clears boxExtension when band drops to zero: {ops:?}"
        );
    }

    // Repeating the zero band emits no redundant `boxExtension` update or clear.
    let steady = set_bands(&mut host, [0.0, 0.0, 34.0, 0.0], [0.0, 0.0, 0.0, 0.0]);
    for id in [hero, fixed] {
        for op in props_ops(&steady, id) {
            let cleared = op["clear"].as_array().unwrap();
            assert!(
                !cleared.iter().any(|k| k == "boxExtension"),
                "steady {id}: {op}"
            );
            assert!(op["set"].get("boxExtension").is_none(), "steady {id}: {op}");
        }
    }
}

#[test]
fn cross_axis_scroll_terms_and_box_extension_emit_and_clear_on_ordinary_batches() {
    // End-to-end wire check: a vertical `<scroll>` holding an extending hero and a nested
    // horizontal scroller emits both the nested scroller's `scrollTerms` and the hero's
    // `boxExtension` through ordinary batches when side bands arrive and clears both when they go.
    let plan = contract::compile(
        r#"component Page
  view
    column width="100%" height="100%"
      column testId="route" width="100%" height="100%"
        scroll testId="outer" flex=1 min-height=0
          image "assets/hero.jpg" testId="hero" width="100%" height=200 -exact-safe-area-extend="top start end"
          row testId="strip" overflow-x="scroll" overflow-y="hidden" height=140
            column width=800 height=120
"#,
    )
    .unwrap();
    let (mut host, _) = Host::boot(
        &plan.encode(),
        NoData,
        Box::new(MonospaceMeasurer::default()),
        951.0,
        669.0,
    )
    .unwrap();
    let route = view(&host, "route");
    let hero = view(&host, "hero");
    let strip = view(&host, "strip");
    let block = HostBlock {
        tactic: Default::default(),
        width: BlockAxis::Is(951.0),
        height: BlockAxis::Is(669.0),
    };
    let set_band = |host: &mut Host<NoData>, band: [f32; 4]| {
        host.set_claims(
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
                    OwnerUpdate {
                        band: Some(band),
                        bounds: Some((951.0, 669.0)),
                        ..OwnerUpdate::default()
                    },
                )],
                ..Default::default()
            },
        )
    };

    let open = set_band(&mut host, [0.0, 84.0, 34.0, 320.0]);
    assert!(
        props_ops(&open, hero)
            .iter()
            .any(|op| op["set"]["boxExtension"] == "0 84 0 320"),
        "hero extends into both side bands on ordinary batch: {open}"
    );
    let open_terms = scroll_terms_ops(&open, strip);
    let last_open = open_terms
        .last()
        .expect("nested horizontal scroller emits scrollTerms");
    assert_eq!(
        last_open["scrollTerms"]["reach"],
        serde_json::json!([0, 84, 0, 320]),
        "{last_open}"
    );
    assert_eq!(
        last_open["scrollTerms"]["bandReaches"],
        serde_json::json!([false, true, false, true]),
        "{last_open}"
    );
    assert_eq!(
        last_open["scrollTerms"]["reserved"],
        serde_json::json!([null, null, null, null]),
        "{last_open}"
    );

    let cleared = set_band(&mut host, [0.0, 0.0, 34.0, 0.0]);
    assert!(
        props_ops(&cleared, hero).iter().any(|op| {
            op["clear"]
                .as_array()
                .is_some_and(|c| c.iter().any(|k| k == "boxExtension"))
                && op["set"].get("boxExtension").is_none()
        }),
        "hero clears boxExtension when side bands drop: {cleared}"
    );
    let cleared_terms = scroll_terms_ops(&cleared, strip);
    let last_cleared = cleared_terms
        .last()
        .expect("nested horizontal scroller updates scrollTerms when side bands drop");
    assert_eq!(
        last_cleared["scrollTerms"]["reach"],
        serde_json::json!([0, 0, 0, 0]),
        "{last_cleared}"
    );
    assert_eq!(
        last_cleared["scrollTerms"]["bandReaches"],
        serde_json::json!([false, false, false, false]),
        "{last_cleared}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn in_place_replacement_clears_removed_box_extension_keeps_unchanged_and_skips_viewless_nodes() {
    let plan1 = contract::compile(
        r#"component Page
  view
    column width="100%" height="100%"
      image "assets/hero.jpg" testId="kept" width="100%" height=120
        -exact-safe-area-extend="top" -exact-safe-area-extend-bounds="20 0 0 0"
      image "assets/hero.jpg" testId="dropped" width="100%" height=120
        -exact-safe-area-extend="top" -exact-safe-area-extend-bounds="20 0 0 0"
      select value="a"
        option value="a" -exact-safe-area-extend="top" -exact-safe-area-extend-bounds="10 0 0 0"
          text "A"
"#,
    )
    .unwrap()
    .encode();
    let plan2 = contract::compile(
        r#"component Page
  view
    column width="100%" height="100%"
      image "assets/hero.jpg" testId="kept" width="100%" height=120
        -exact-safe-area-extend="top" -exact-safe-area-extend-bounds="20 0 0 0"
      image "assets/hero.jpg" testId="dropped" width="100%" height=120
      select value="a"
        option value="a" -exact-safe-area-extend="top" -exact-safe-area-extend-bounds="10 0 0 0"
          text "A"
"#,
    )
    .unwrap()
    .encode();

    let hooks = exact_apple::abi::Hooks::none();
    let mut bridge: exact_apple::abi::Bridge<NoData> = exact_apple::abi::Bridge::new();
    let n = bridge.boot(&plan1, NoData, hooks, 390.0, 844.0);
    let boot = String::from_utf8_lossy(bridge.output_bytes(n as usize)).into_owned();
    let boot_json: Value = serde_json::from_str(&boot).unwrap();
    let boot_ops = boot_json["ops"].as_array().unwrap();
    let find_id = |test_id: &str| -> u32 {
        boot_ops
            .iter()
            .find(|op| op["op"] == "create" && op["props"]["testId"] == test_id)
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32
    };
    let kept = find_id("kept");
    let dropped = find_id("dropped");
    let created_ids: std::collections::HashSet<u32> = boot_ops
        .iter()
        .filter(|op| op["op"] == "create")
        .map(|op| op["id"].as_u64().unwrap() as u32)
        .collect();

    // Only mounted views (`kept` and `dropped`) receive `boxExtension`; viewless `<option>`
    // descendants never emit a `props` op or invent a nonexistent view ID.
    let boot_ext_ids: Vec<u32> = boot_ops
        .iter()
        .filter(|op| op["op"] == "props" && op["set"].get("boxExtension").is_some())
        .map(|op| op["id"].as_u64().unwrap() as u32)
        .collect();
    assert!(boot_ext_ids.contains(&kept), "{boot}");
    assert!(boot_ext_ids.contains(&dropped), "{boot}");
    assert_eq!(boot_ext_ids.len(), 2, "no viewless props op: {boot}");
    assert!(boot_ext_ids.iter().all(|id| created_ids.contains(id)));

    bridge.input_write(&plan2);
    let prep_n = bridge.prepare_plan(plan2.len(), NoData, hooks, 390.0, 844.0);
    let prep = String::from_utf8_lossy(bridge.output_bytes(prep_n as usize)).into_owned();
    assert!(prep.contains("\"error\":null"), "{prep}");
    let commit_n = bridge.commit_plan();
    let commit = String::from_utf8_lossy(bridge.output_bytes(commit_n as usize)).into_owned();
    let commit_json: Value = serde_json::from_str(&commit).unwrap();
    assert_eq!(commit_json["replacesTree"], true, "{commit}");

    // Unchanged `kept` emits no `boxExtension` update or clear.
    for op in props_ops(&commit, kept) {
        let cleared = op["clear"].as_array().unwrap();
        assert!(!cleared.iter().any(|k| k == "boxExtension"), "kept: {op}");
        assert!(op["set"].get("boxExtension").is_none(), "kept: {op}");
    }
    // `dropped` clears its retained `boxExtension` on the kept view.
    let dropped_ops = props_ops(&commit, dropped);
    assert!(
        dropped_ops.iter().any(|op| {
            op["clear"]
                .as_array()
                .is_some_and(|c| c.iter().any(|k| k == "boxExtension"))
                && op["set"].get("boxExtension").is_none()
        }),
        "dropped view clears boxExtension on in-place replacement: {commit}"
    );
    // No `props` op is emitted for any viewless child during replacement either.
    for op in commit_json["ops"].as_array().unwrap() {
        if op["op"] == "props" {
            let id = op["id"].as_u64().unwrap() as u32;
            assert!(created_ids.contains(&id), "phantom viewless props op: {op}");
        }
    }
}
