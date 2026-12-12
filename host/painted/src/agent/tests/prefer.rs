//! Transactional `prefer` tests across every painted group and refusal site
//! (LLP 1012 §3; LLP 1069.000 D6; #2794).
use super::*;
use crate::surfaces::tier::lock_tier;
use std::sync::atomic::Ordering::Relaxed;

mod gpu;

fn dummy_frame_partitions() -> Option<bool> {
    Some(false)
}

#[derive(Debug, PartialEq)]
struct Snapshot {
    reply: serde_json::Value,
    vp_text: String,
    pg_text: String,
    preferences: exact_runner::Preferences,
    page: exact_runner::Page,
    scheme: (Option<bool>, bool),
    dark: bool,
    brush_scale: f32,
    presented: exact_runner::page::Presented,
    host_root_font_size: f64,
    root_font_size: f64,
    display_scale: f64,
    fold: exact_runner::Fold,
    segments: Vec<exact_kernel::Rect>,
    modes: Vec<(String, String)>,
    has_frame_partitions: bool,
}

fn tree_text(p: &Presenter<()>, test_id: &str) -> String {
    let k = p.host().kernel();
    let id = k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id;
    k.node(id)
        .unwrap()
        .props
        .str(exact_kernel::PropId::Text)
        .unwrap_or("")
        .to_owned()
}

fn snapshot(p: &mut Presenter<()>) -> Snapshot {
    let mut reply: serde_json::Value =
        serde_json::from_str(&handle(p, r#"{"op":"prefer","media":{}}"#)).unwrap();
    if let Some(obj) = reply.as_object_mut() {
        for tag in ["epoch", "clock", "incarnation", "generation"] {
            obj.remove(tag);
        }
    }
    let runner = p.host().runner();
    Snapshot {
        reply,
        vp_text: tree_text(p, "vp"),
        pg_text: tree_text(p, "pg"),
        preferences: runner.viewport().preferences,
        page: runner.page(),
        scheme: p.scheme,
        dark: p.dark(),
        brush_scale: p.brush.scale,
        presented: runner.presented(),
        host_root_font_size: runner.host_root_font_size(),
        root_font_size: runner.root_font_size(),
        display_scale: runner.display_scale(),
        fold: runner.viewport().fold,
        segments: p.host().kernel().env().segments.clone(),
        modes: runner.modes(),
        has_frame_partitions: p.frame_partitions.is_some(),
    }
}

fn compile_with_forma(name: &str, forma: &str, source: &str) -> Vec<u8> {
    let dir = crate::TestDir::new(name);
    std::fs::write(dir.join("app.forma"), forma).unwrap();
    std::fs::write(dir.join("app.contract"), source).unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    contract::bake(plan, ()).unwrap().encode()
}

/// Compile without baking, for tests that exercise runtime rollback against a
/// narrow fact enum that `contract::bake` refuses.
fn compile_unbaked_with_forma(name: &str, forma: &str, source: &str) -> Vec<u8> {
    let dir = crate::TestDir::new(name);
    std::fs::write(dir.join("app.forma"), forma).unwrap();
    std::fs::write(dir.join("app.contract"), source).unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    assert!(
        contract::bake(plan.clone(), ()).is_err(),
        "narrow fact enum fixture must be refused by bake"
    );
    plan.encode()
}

fn boot(bytes: &[u8]) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        bytes,
        (),
        (300.0, 300.0),
        1.0,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame_partitions = Some(dummy_frame_partitions);
    p
}

fn merge_prefer(row: &serde_json::Value, col: &serde_json::Value) -> String {
    let mut out = serde_json::Map::new();
    out.insert("op".into(), "prefer".into());
    for group in ["media", "page", "fold", "mode"] {
        let mut merged = serde_json::Map::new();
        for src in [row, col] {
            if let Some(obj) = src.get(group).and_then(|v| v.as_object()) {
                for (k, v) in obj {
                    merged.insert(k.clone(), v.clone());
                }
            }
        }
        if !merged.is_empty() {
            out.insert(group.into(), serde_json::Value::Object(merged));
        }
    }
    serde_json::Value::Object(out).to_string()
}

const FORMA_BASE: &str = r#"forma t

axes
  dark-style = black | dim | slate

theme
  page = #000000
    when dark-style=dim: #161e27
    when dark-style=slate: #222233
"#;

fn fixture_source(pointer_type: &str) -> String {
    format!(
        r#"shape ViewportFacts
  prefersReducedMotion: bool
  prefersColorScheme: string
  pointer: {pointer_type}
  hover: string
  gpuTier: string
  devicePosture: string
  horizontalViewportSegments: number
  verticalViewportSegments: number
  devicePixelRatio: option<number>

shape PageFacts
  onLine: bool
  presented: bool
  iframePartition: bool

component App
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  derive dpr = match v.devicePixelRatio {{ case some(d) => d, case none => 0 }}
  view
    column background-color="page"
      text `${{v.prefersReducedMotion}} ${{v.prefersColorScheme}} ${{v.pointer}} ${{v.hover}} ${{v.gpuTier}} ${{v.devicePosture}} ${{v.horizontalViewportSegments}}x${{v.verticalViewportSegments}} ${{dpr}}` testId="vp"
      text `${{g.onLine}} ${{g.presented}} ${{g.iframePartition}}` testId="pg"
"#
    )
}

struct Row {
    name: &'static str,
    from_launch: serde_json::Value,
    from_shifted: serde_json::Value,
}

fn all_rows(include_pointer: bool) -> Vec<Row> {
    use serde_json::json;
    let mut rows = vec![
        Row {
            name: "prefers-reduced-motion",
            from_launch: json!({"media": {"prefers-reduced-motion": "reduce"}}),
            from_shifted: json!({"media": {"prefers-reduced-motion": "no-preference"}}),
        },
        Row {
            name: "prefers-color-scheme",
            from_launch: json!({"media": {"prefers-color-scheme": "dark"}}),
            from_shifted: json!({"media": {"prefers-color-scheme": "light"}}),
        },
    ];
    if include_pointer {
        rows.push(Row {
            name: "pointer+hover",
            from_launch: json!({"media": {"pointer": "coarse", "hover": "none"}}),
            from_shifted: json!({"media": {"pointer": "fine", "hover": "hover"}}),
        });
    } else {
        rows.push(Row {
            name: "hover",
            from_launch: json!({"media": {"hover": "none"}}),
            from_shifted: json!({"media": {"hover": "hover"}}),
        });
    }
    rows.extend([
        Row {
            name: "online",
            from_launch: json!({"page": {"online": false}}),
            from_shifted: json!({"page": {"online": true}}),
        },
        Row {
            name: "root-font-size",
            from_launch: json!({"page": {"root-font-size": 20}}),
            from_shifted: json!({"page": {"root-font-size": 20}}),
        },
        Row {
            name: "presented",
            from_launch: json!({"page": {"presented": false}}),
            from_shifted: json!({"page": {"presented": true}}),
        },
        Row {
            name: "gpu-tier",
            from_launch: json!({"page": {"gpu-tier": "low"}}),
            from_shifted: json!({"page": {"gpu-tier": "low"}}),
        },
        Row {
            name: "posture",
            from_launch: json!({"fold": {"posture": "folded"}}),
            from_shifted: json!({"fold": {"posture": "continuous"}}),
        },
        Row {
            name: "segments",
            from_launch: json!({"fold": {"cols": 2, "rows": 1, "gap": 40}}),
            from_shifted: json!({"fold": {"cols": 2, "rows": 1, "gap": 40}}),
        },
        Row {
            name: "mode",
            from_launch: json!({"mode": {"dark-style": "dim"}}),
            from_shifted: json!({"mode": {"dark-style": "dim"}}),
        },
        Row {
            name: "display-scale",
            from_launch: json!({"page": {"display-scale": 2}}),
            from_shifted: json!({"page": {"display-scale": 2}}),
        },
        Row {
            name: "iframe-partition",
            from_launch: json!({"page": {"iframe-partition": true}}),
            from_shifted: json!({"page": {"iframe-partition": false}}),
        },
    ]);
    rows
}

fn shift_all(p: &mut Presenter<()>, include_pointer: bool) {
    let pointer = if include_pointer { "coarse" } else { "fine" };
    let setup = serde_json::json!({
        "op": "prefer",
        "media": {
            "prefers-reduced-motion": "reduce",
            "prefers-color-scheme": "dark",
            "pointer": pointer,
            "hover": "none"
        },
        "page": {
            "online": false,
            "root-font-size": 24,
            "presented": false,
            "gpu-tier": "mid",
            "display-scale": 3,
            "iframe-partition": true
        },
        "fold": {
            "posture": "folded",
            "cols": 1,
            "rows": 2,
            "gap": 20
        },
        "mode": {
            "dark-style": "slate"
        }
    });
    let reply = handle(p, &setup.to_string());
    assert!(!reply.contains("\"error\""), "shift setup failed: {reply}");
    assert_eq!(p.host().runner().presented().preferred, Some(false));
    assert_eq!(p.host().kernel().env().segments.len(), 2);
}

fn assert_matrix(
    bytes: &[u8],
    include_pointer: bool,
    columns: &[(&str, serde_json::Value, Option<&str>, bool)],
) {
    let _tier = lock_tier();
    let rows = all_rows(include_pointer);
    for shifted in [false, true] {
        let mut p = boot(bytes);
        if shifted {
            shift_all(&mut p, include_pointer);
        } else {
            assert_eq!(p.host().runner().presented().preferred, None);
            assert!(p.frame_partitions.is_some());
        }
        let state_name = if shifted { "shifted" } else { "launch" };
        for row in &rows {
            let row_patch = if shifted {
                &row.from_shifted
            } else {
                &row.from_launch
            };
            for &(col_name, ref col_patch, want_substr, static_check) in columns {
                let before = snapshot(&mut p);
                let before_epoch = p.host().kernel().epoch();
                let request = merge_prefer(row_patch, col_patch);
                let reply: serde_json::Value =
                    serde_json::from_str(&handle(&mut p, &request)).unwrap();
                let err = reply["error"].as_str();
                assert!(
                    err.is_some(),
                    "({state_name}, {}, {col_name}) expected error, got {reply}",
                    row.name
                );
                if let Some(sub) = want_substr {
                    assert!(
                        err.unwrap().contains(sub),
                        "({state_name}, {}, {col_name}) expected {sub:?} in {:?}",
                        row.name,
                        err
                    );
                }
                if static_check {
                    assert_eq!(
                        p.host().kernel().epoch(),
                        before_epoch,
                        "({state_name}, {}, {col_name}) static refusal committed before checking ({request})",
                        row.name
                    );
                }
                let after = snapshot(&mut p);
                assert_eq!(
                    after, before,
                    "({state_name}, {}, {col_name}) state changed after refusal ({request})",
                    row.name
                );
                assert!(
                    !err.unwrap().contains("not all put back"),
                    "({state_name}, {}, {col_name}) not all put back: {err:?}",
                    row.name
                );
            }
        }
    }
}

/// Generated cross product: every painted-supported fact row × every painted
/// refusal column from both launch and an already-preferred state.
#[test]
fn a_refused_prefer_leaves_every_fact_and_substitute_as_it_was() {
    use serde_json::json;
    let bytes = compile_with_forma(
        "exact-painted-prefer-matrix",
        FORMA_BASE,
        &fixture_source("string"),
    );
    let columns = [
        (
            "unknown-mode",
            json!({"mode": {"missing-axis": "bogus"}}),
            Some("prefer mode:"),
            true,
        ),
        (
            "fold-cols-0",
            json!({"fold": {"cols": 0, "rows": 1}}),
            None,
            true,
        ),
        (
            "unknown-media",
            json!({"media": {"unknown-feature": "yes"}}),
            None,
            true,
        ),
        (
            "bold-text",
            json!({"page": {"bold-text": true}}),
            None,
            true,
        ),
        (
            "root-font-size-1e-100",
            json!({"page": {"root-font-size": 1e-100}}),
            Some("InvalidRootFontSize"),
            true,
        ),
    ];
    assert_matrix(&bytes, true, &columns);
}

/// A plan whose `exactViewport()` shape declares `pointer: enum<"fine">`
/// refuses `pointer coarse` at commit time, after `fold` has already applied.
#[test]
fn a_refused_pointer_enum_commit_rolls_back_every_earlier_group() {
    use serde_json::json;
    let bytes = compile_unbaked_with_forma(
        "exact-painted-prefer-pointer-enum",
        FORMA_BASE,
        &fixture_source(r#"enum<"fine">"#),
    );
    let columns = [(
        "pointer-coarse-enum-refusal",
        json!({"media": {"pointer": "coarse"}}),
        None,
        false,
    )];
    assert_matrix(&bytes, false, &columns);
}

/// A `mode` pin whose `check_modes` passes but whose `set_modes` commit fails
/// (here, `density=roomy` grows `#hero` past 20 px so a keyed task evaluates a
/// non-finite `1 / 0` key during `after_commit`'s geometry delivery) rolls back
/// all nine apply steps, including `modes` and `system_scheme`.
#[test]
fn a_mode_refused_after_check_modes_rolls_back_all_groups() {
    use serde_json::json;
    let forma = r#"forma t

axes
  dark-style = black | dim | slate
  density = compact | roomy

theme
  space.hero = 10px
    when density=roomy: 40px
  page = #000000
    when dark-style=dim: #161e27
    when dark-style=slate: #222233
"#;
    let source = r#"shape ViewportFacts
  prefersReducedMotion: bool
  prefersColorScheme: string
  pointer: string
  hover: string
  gpuTier: string
  devicePosture: string
  horizontalViewportSegments: number
  verticalViewportSegments: number
  devicePixelRatio: option<number>

shape PageFacts
  onLine: bool
  presented: bool
  iframePartition: bool

shape Rect
  height: number

shape Geom
  frame: option<Rect>

component App
  state n = 0
  state zero = 0
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  resource geom = exactGeometry("hero") as shape Geom
  derive heroHeight = match geom.frame { case some(f) => f.height, case none => 0 }
  derive dpr = match v.devicePixelRatio { case some(d) => d, case none => 0 }
  action noop
    n = n + 1
  task bad when heroHeight > 20 key=(1 / zero)
    after(100, noop)
  view
    column background-color="page"
      box id="hero" width=40 height="space.hero"
      text `${v.prefersReducedMotion} ${v.prefersColorScheme} ${v.pointer} ${v.hover} ${v.gpuTier} ${v.devicePosture} ${v.horizontalViewportSegments}x${v.verticalViewportSegments} ${dpr}` testId="vp"
      text `${g.onLine} ${g.presented} ${g.iframePartition}` testId="pg"
"#;
    let bytes = compile_with_forma("exact-painted-prefer-mode-post-check", forma, source);
    let columns = [(
        "mode-set-refused",
        json!({"mode": {"density": "roomy"}}),
        Some("prefer mode:"),
        false,
    )];
    assert_matrix(&bytes, true, &columns);
}

/// One-sidedness and edge cases: accepted rows apply cleanly; single-refusal
/// replies keep exact messages and `malformed` flags; a hinged device refuses
/// `fold` before applying anything and still rolls back non-fold refusals;
/// an app's percentage `setRootFontSize` keeps `host_root_font_size()` intact.
#[test]
fn accepted_rows_single_refusals_hinge_and_app_root_font_size() {
    let _tier = lock_tier();
    let bytes = compile_with_forma(
        "exact-painted-prefer-edges",
        FORMA_BASE,
        &fixture_source("string"),
    );
    let mut p = boot(&bytes);

    // Every accepted row alone moves the reported state and fixture text.
    for row in all_rows(true) {
        let before = snapshot(&mut p);
        let req = merge_prefer(&row.from_launch, &serde_json::json!({}));
        let reply: serde_json::Value = serde_json::from_str(&handle(&mut p, &req)).unwrap();
        assert!(
            reply.get("error").is_none(),
            "accepted row {} failed: {reply}",
            row.name
        );
        let after = snapshot(&mut p);
        assert_ne!(after, before, "accepted row {} changed nothing", row.name);
    }

    // Single-refusal error messages and `malformed` flags match main.
    let cases = [
        (
            r#"{"op":"prefer","media":{"display-mode":"fullscreen"}}"#,
            false,
            "is not a preference this host sets",
        ),
        (
            r#"{"op":"prefer","media":{"color-gamut":"p3"}}"#,
            false,
            "this host draws sRGB and standard dynamic range only",
        ),
        (
            r#"{"op":"prefer","media":{"unknown":"x"}}"#,
            true,
            "is not a preference this host sets",
        ),
        (
            r#"{"op":"prefer","page":{"bold-text":true}}"#,
            false,
            "is not a page fact this host sets",
        ),
        (
            r#"{"op":"prefer","page":{"unknown":"x"}}"#,
            true,
            "is not a page fact this host sets",
        ),
        (
            r#"{"op":"prefer","fold":{"posture":"sideways"}}"#,
            true,
            "is folded or continuous",
        ),
        (
            r#"{"op":"prefer","fold":{"cols":0,"rows":1}}"#,
            false,
            "each count is at least 1",
        ),
        (
            r#"{"op":"prefer","fold":{"cols":256,"rows":1}}"#,
            false,
            "segments: 256x1 is past the kernel's grid",
        ),
        (
            r#"{"op":"prefer","fold":{"cols":100000,"rows":100000}}"#,
            false,
            "segments: 100000x100000 is past the kernel's grid",
        ),
        (
            r#"{"op":"prefer","fold":{"cols":256,"rows":1,"gap":-5}}"#,
            false,
            "gap -5 is not a non-negative length",
        ),
        (
            r#"{"op":"prefer","page":{"root-font-size":1e-100}}"#,
            false,
            "InvalidRootFontSize",
        ),
        (
            r#"{"op":"prefer","page":{"root-font-size":1e100}}"#,
            false,
            "InvalidRootFontSize",
        ),
        (
            r#"{"op":"prefer","mode":{"dark-style":"grey"}}"#,
            false,
            "prefer mode:",
        ),
    ];
    for (req, want_malformed, want_msg) in cases {
        let before_epoch = p.host().kernel().epoch();
        let reply: serde_json::Value = serde_json::from_str(&handle(&mut p, req)).unwrap();
        let err = reply["error"].as_str().unwrap_or("");
        assert!(err.contains(want_msg), "{req}: {reply}");
        assert_eq!(
            reply.get("malformed").and_then(|v| v.as_bool()) == Some(true),
            want_malformed,
            "{req}: {reply}"
        );
        assert_eq!(
            p.host().kernel().epoch(),
            before_epoch,
            "{req} committed before static check"
        );
    }

    // At width 255, `256x1 gap 1` consumes the viewport before the kernel grid limit
    // (on both flat and hinged devices), matching main's refusal message without allocating.
    for hinged_device in [false, true] {
        let (mut narrow, err) = Presenter::boot_with(
            &bytes,
            (),
            (255.0, 300.0),
            1.0,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(err.is_none());
        if hinged_device {
            narrow.folding_feature(2, 1, [120.0, 135.0]);
        }
        let reply: serde_json::Value = serde_json::from_str(&handle(
            &mut narrow,
            r#"{"op":"prefer","fold":{"cols":256,"rows":1,"gap":1}}"#,
        ))
        .unwrap();
        assert!(
            reply["error"]
                .as_str()
                .is_some_and(|e| e.contains("the gap is wider than the viewport")),
            "hinged={hinged_device}: {reply}"
        );
    }

    // Hinged device: `fold` refuses before applying media, and a non-fold refusal
    // still rolls back without calling `set_segments`.
    let mut hinged = boot(&bytes);
    hinged.folding_feature(2, 1, [140.0, 160.0]);
    let before = snapshot(&mut hinged);
    let before_epoch = hinged.host().kernel().epoch();
    let refused: serde_json::Value = serde_json::from_str(&handle(
        &mut hinged,
        r#"{"op":"prefer","fold":{"posture":"folded"},"media":{"pointer":"coarse"}}"#,
    ))
    .unwrap();
    assert_eq!(refused["error"], "the device decides (it has a fold)");
    assert_eq!(hinged.host().kernel().epoch(), before_epoch);
    assert_eq!(snapshot(&mut hinged), before);

    let refused: serde_json::Value = serde_json::from_str(&handle(
        &mut hinged,
        r#"{"op":"prefer","fold":{"cols":256,"rows":1}}"#,
    ))
    .unwrap();
    assert_eq!(refused["error"], "the device decides (it has a fold)");
    assert_eq!(snapshot(&mut hinged), before);

    let refused: serde_json::Value = serde_json::from_str(&handle(
        &mut hinged,
        r#"{"op":"prefer","media":{"pointer":"coarse","hover":"none"},"page":{"root-font-size":1e-100}}"#,
    ))
    .unwrap();
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| e.contains("InvalidRootFontSize")),
        "{refused}"
    );
    assert_eq!(snapshot(&mut hinged), before);

    // App percentage `setRootFontSize("125%")`: rollback restores `host_root_font_size()`,
    // not the scaled `root_font_size()`.
    let forma = r#"forma t

axes
  density = compact | roomy

theme
  space.hero = 10px
    when density=roomy: 40px
"#;
    let source = r#"shape Rect
  height: number
shape Geom
  frame: option<Rect>
component App
  state n = 0
  state zero = 0
  resource geom = exactGeometry("hero") as shape Geom
  derive heroHeight = match geom.frame { case some(f) => f.height, case none => 0 }
  action scaleRoot
    setRootFontSize("125%")
  action noop
    n = n + 1
  task bad when heroHeight > 20 key=(1 / zero)
    after(100, noop)
  view
    column
      box id="hero" width=40 height="space.hero"
      button press=scaleRoot testId="scale"
        text "scale"
"#;
    let pct_bytes = compile_with_forma("exact-painted-prefer-root-pct", forma, source);
    let mut pct = boot(&pct_bytes);
    let btn = {
        let k = pct.host().kernel();
        k.node_by_key(k.find_by_test_id("scale")[0]).unwrap().id
    };
    pct.tap(btn).unwrap();
    assert_eq!(pct.host().runner().host_root_font_size(), 16.0);
    assert_eq!(pct.host().runner().root_font_size(), 20.0);
    let refused: serde_json::Value = serde_json::from_str(&handle(
        &mut pct,
        r#"{"op":"prefer","page":{"root-font-size":24},"mode":{"density":"roomy"}}"#,
    ))
    .unwrap();
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| e.contains("prefer mode:")),
        "{refused}"
    );
    assert_eq!(pct.host().runner().host_root_font_size(), 16.0);
    assert_eq!(pct.host().runner().root_font_size(), 20.0);
}

/// Reverse unwinding visits only the intermediate states that succeeded forward:
/// here `(continuous, coarse)` traps, while `(folded, fine)` and `(folded, coarse)`
/// succeed before `online: false` refuses at step 3, so unwinding must revert
/// `pointer` before `posture`.
#[test]
fn a_refused_prefer_unwinds_in_reverse_past_cross_group_invariants() {
    let source = r#"shape ViewportFacts
  pointer: string
  devicePosture: string

shape PageFacts
  onLine: bool

component App
  state n = 0
  state zero = 0
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  action noop
    n = n + 1
  task bad when v.devicePosture == "continuous" and v.pointer == "coarse" key=(1 / zero)
    after(100, noop)
  task refuseOnline when g.onLine == false key=(1 / zero)
    after(100, noop)
  view
    column
      text `${v.devicePosture} ${v.pointer}` testId="vp"
      text `${g.onLine}` testId="pg"
"#;
    let bytes = compile_with_forma("exact-painted-prefer-reverse-unwind", FORMA_BASE, source);
    let mut p = boot(&bytes);
    let before = snapshot(&mut p);
    let before_epoch = p.host().kernel().epoch();
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","fold":{"posture":"folded"},"media":{"pointer":"coarse"},"page":{"online":false}}"#,
    ))
    .unwrap();
    assert!(reply.get("error").is_some(), "expected refusal: {reply}");
    assert!(
        p.host().kernel().epoch() > before_epoch,
        "forward steps 0 and 1 must have run before step 3 refused"
    );
    assert!(
        !reply["error"].to_string().contains("not all put back"),
        "{reply}"
    );
    assert_eq!(snapshot(&mut p), before);
}

/// Synchronous actions (`blur`, `resize`) that run on an earlier applied step
/// before a later refusal and mutate app state (`setMode`, `setRootFontSize`)
/// must not trip the rollback postcondition assertion in debug builds.
#[test]
fn actions_mutating_modes_or_app_root_font_during_refused_prefer_do_not_panic() {
    // 1. `blur` calls `setMode` during a refused `prefer` that also names `mode`.
    let blur_src = r#"shape ViewportFacts
  pointer: string
shape PageFacts
  onLine: bool
component App
  state n = 0
  state zero = 0
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  action noop
    n = n + 1
  action onBlur
    setMode("dark-style", "dim")
  task refuseOnline when g.onLine == false key=(1 / zero)
    after(100, noop)
  view
    column background-color="page"
      input value="" autofocus disabled=(v.pointer == "coarse") blur=onBlur testId="inp"
      text `${v.pointer}` testId="vp"
      text `${g.onLine}` testId="pg"
"#;
    let blur_bytes = compile_with_forma("exact-painted-prefer-blur-mode", FORMA_BASE, blur_src);
    let mut p = boot(&blur_bytes);
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"},"page":{"online":false},"mode":{"dark-style":"slate"}}"#,
    ))
    .unwrap();
    assert!(reply.get("error").is_some(), "{reply}");
    assert_eq!(
        p.host().runner().viewport().preferences.pointer,
        exact_runner::Pointer::Fine
    );
    assert_eq!(
        p.host().runner().modes(),
        vec![("dark-style".into(), "dim".into())]
    );

    // 2. `resize` calls `setMode` during a refused `prefer` that also names `mode`.
    let resize_src = r#"shape ViewportFacts
  pointer: string
shape PageFacts
  onLine: bool
component App
  state n = 0
  state zero = 0
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  action noop
    n = n + 1
  action resized(width: number, height: number)
    setMode("dark-style", "dim")
  task refuseOnline when g.onLine == false key=(1 / zero)
    after(100, noop)
  view
    column background-color="page"
      box width=40 height=(v.pointer == "coarse" ? 40 : 10) resize=resized
      text `${v.pointer}` testId="vp"
      text `${g.onLine}` testId="pg"
"#;
    let resize_bytes =
        compile_with_forma("exact-painted-prefer-resize-mode", FORMA_BASE, resize_src);
    let mut p = boot(&resize_bytes);
    assert!(
        !handle(&mut p, r#"{"op":"prefer","mode":{"dark-style":"black"}}"#).contains("\"error\"")
    );
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"},"page":{"online":false},"mode":{"dark-style":"slate"}}"#,
    ))
    .unwrap();
    assert!(reply.get("error").is_some(), "{reply}");
    assert_eq!(
        p.host().runner().viewport().preferences.pointer,
        exact_runner::Pointer::Fine
    );
    assert_eq!(
        p.host().runner().modes(),
        vec![("dark-style".into(), "dim".into())]
    );

    // 3. `blur` calls `setRootFontSize("medium")` over a non-f32-exact host size (16.3).
    let rfs_src = r#"shape ViewportFacts
  pointer: string
shape PageFacts
  onLine: bool
component App
  state n = 0
  state zero = 0
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  action noop
    n = n + 1
  action setPx
    setRootFontSize(20)
  action onBlur
    setRootFontSize("medium")
  task refuseOnline when g.onLine == false key=(1 / zero)
    after(100, noop)
  view
    column
      button press=setPx testId="set"
        text "set"
      input value="" disabled=(v.pointer == "coarse") blur=onBlur testId="inp"
      text `${v.pointer}` testId="vp"
      text `${g.onLine}` testId="pg"
"#;
    let rfs_bytes = compile_with_forma("exact-painted-prefer-blur-rfs", FORMA_BASE, rfs_src);
    let mut p = boot(&rfs_bytes);
    let id_of = |p: &Presenter<()>, tid: &str| {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id(tid)[0]).unwrap().id
    };
    let (btn, inp) = (id_of(&p, "set"), id_of(&p, "inp"));
    p.tap(btn).unwrap();
    p.tap(inp).unwrap();
    assert_eq!(p.focus(), Some(inp));
    assert_eq!(p.host().runner().root_font_size(), 20.0);
    assert!(
        !handle(&mut p, r#"{"op":"prefer","page":{"root-font-size":16.3}}"#).contains("\"error\"")
    );
    assert_eq!(p.host().runner().host_root_font_size(), 16.3);
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"},"page":{"online":false,"root-font-size":24}}"#,
    ))
    .unwrap();
    assert!(reply.get("error").is_some(), "{reply}");
    assert_eq!(
        p.host().runner().viewport().preferences.pointer,
        exact_runner::Pointer::Fine
    );
    assert_eq!(p.host().runner().root_font_size(), f64::from(16.3_f32));
}

/// Rolling back a refused `mode` step must restore only the axes named by the
/// command, preserving unrelated axes mutated by an earlier step's app action.
#[test]
fn refused_mode_step_restores_only_named_axes_preserving_app_actions() {
    let forma = r#"forma t

axes
  dark-style = black | dim | slate
  density = compact | roomy

theme
  page = #000000
    when dark-style=dim: #161e27
    when dark-style=slate: #222233
  space.box = 10px
    when density=roomy: 40px
"#;
    let source = r#"shape Size
  width: number
  height: number
shape Geom
  size: option<Size>
shape ViewportFacts
  pointer: string
component App
  state n = 0
  state zero = 0
  resource v = exactViewport() as shape ViewportFacts
  resource geom = exactGeometry("box") as shape Geom
  derive h = match geom.size { case some(s) => s.height, case none => 0 }
  action noop
    n = n + 1
  action onBlur
    setMode("dark-style", "dim")
  task refuseTall when h > 20 key=(1 / zero)
    after(100, noop)
  view
    column background-color="page"
      input value="" autofocus disabled=(v.pointer == "coarse") blur=onBlur testId="inp"
      box id="box" width=40 height="space.box"
      text `${v.pointer}` testId="vp"
      text `${n}` testId="pg"
"#;
    let bytes = compile_with_forma("exact-painted-prefer-mode-axis", forma, source);
    let mut p = boot(&bytes);
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"},"mode":{"density":"roomy"}}"#,
    ))
    .unwrap();
    assert!(
        reply.get("error").is_some(),
        "expected geometry refusal: {reply}"
    );
    assert_eq!(
        p.host().runner().viewport().preferences.pointer,
        exact_runner::Pointer::Fine
    );
    assert_eq!(
        p.host().runner().modes(),
        vec![
            ("dark-style".into(), "dim".into()),
            ("density".into(), "compact".into()),
        ]
    );
}

/// An invariant over a box a fact sizes holds as that fact is put back: the commit reads the
/// geometry that stood with it, not the 400 a later layout made, a row asleep then included.
/// The `resize` and `intersect` handlers that heard the step's layout hear the return.
#[test]
fn a_rollback_reads_the_geometry_that_stood_with_each_fact() {
    let source = r#"shape ViewportFacts
  pointer: string
shape PageFacts
  onLine: bool
shape Rect
  height: number
shape Geom
  frame: option<Rect>
component App
  state zero = 0
  state resizes = 0
  state crossings = 0
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  resource geom = exactGeometry("box") as shape Geom
  resource slept = exactGeometry("box") when v.pointer == "coarse" as shape Geom
  derive h = match geom.frame { case some(f) => f.height, case none => 0 }
  derive kept = match slept.frame { case some(f) => f.height, case none => 0 }
  action noop
    zero = 0
  action fit(w: number, hh: number, r: DOMRectReadOnly)
    resizes = resizes + 1
  action seen(e: IntersectionObserverEntry)
    crossings = crossings + 1
  task bad when v.pointer == "fine" and h > 20 key=(1 / zero)
    after(100, noop)
  task badKept when v.pointer == "fine" and kept > 20 key=(1 / zero)
    after(100, noop)
  task refuseOnline when g.onLine == false key=(1 / zero)
    after(100, noop)
  view
    column
      box id="box" width=40 height=(v.pointer == "coarse" ? 400 : 10) flex-shrink=0 resize=fit
      box width=40 height=10 flex-shrink=0 intersect=seen
      text `${v.pointer} ${h} ${kept}` testId="vp"
      text `${g.onLine}` testId="pg"
      text `${resizes} ${crossings}` testId="events"
"#;
    let bytes = compile_with_forma("exact-painted-prefer-geometry", FORMA_BASE, source);
    let mut p = boot(&bytes);
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(
        tree_text(&p, "events"),
        "1 1",
        "each observed from its first layout"
    );
    let before = snapshot(&mut p);
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"},"page":{"online":false}}"#,
    ))
    .unwrap();
    let refused = reply["error"].as_str().expect("the page step is refused");
    assert!(refused.starts_with("page:"), "{reply}");
    assert!(!refused.contains("not all put back"), "{reply}");
    assert_eq!(snapshot(&mut p), before);
    assert_eq!(tree_text(&p, "vp"), "fine 10 0");
    assert_eq!(
        tree_text(&p, "events"),
        "3 3",
        "a resize and a crossing forward, and one each for the return"
    );
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(tree_text(&p, "events"), "3 3");
}

/// A child's instance that a fact's return mounts again reads the geometry that stood with
/// that fact: here `Probe` is mounted only for a fine pointer, and asked anew its row would
/// read the 400 the coarse layout left, which its `bad` refuses.
#[test]
fn a_rollback_reads_the_geometry_a_remounted_instance_held() {
    let source = r#"shape ViewportFacts
  pointer: string
shape PageFacts
  onLine: bool
shape Rect
  height: number
shape Geom
  frame: option<Rect>
component App
  state zero = 0
  state open = false
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  action show
    open = true
  action noop
    zero = 0
  task refuseOnline when g.onLine == false key=(1 / zero)
    after(100, noop)
  view
    column
      box id="box" width=40 height=(v.pointer == "coarse" ? 400 : 10) flex-shrink=0
      if open and v.pointer == "fine"
        Probe()
      button press=show testId="show"
        text "show"
      text `${v.pointer}` testId="vp"
      text `${g.onLine}` testId="pg"
component Probe
  state zero = 0
  resource geom = exactGeometry("box") as shape Geom
  derive h = match geom.frame { case some(f) => f.height, case none => 0 }
  action noop
    zero = 0
  task bad when h > 20 key=(1 / zero)
    after(100, noop)
  view
    text `${h}` testId="h"
"#;
    let bytes = compile_with_forma("exact-painted-prefer-remount", FORMA_BASE, source);
    let mut p = boot(&bytes);
    let button = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("show")[0]).unwrap().id
    };
    p.tap(button).unwrap();
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(tree_text(&p, "h"), "10");
    let before = snapshot(&mut p);
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"},"page":{"online":false}}"#,
    ))
    .unwrap();
    let refused = reply["error"].as_str().expect("the page step is refused");
    assert!(refused.starts_with("page:"), "{reply}");
    assert!(!refused.contains("not all put back"), "{reply}");
    assert_eq!(snapshot(&mut p), before);
    assert_eq!(tree_text(&p, "h"), "10");
}

/// A child's instance whose query a fact moves settles from the arguments it held with that
/// fact: `Child` reads `a` for the fine pointer its parent passes and `b` for a coarse one, and
/// asked again by either it would read the 400 the coarse layout left, which its `bad` refuses.
#[test]
fn a_rollback_reads_the_geometry_a_moved_child_query_held() {
    let source = r#"shape ViewportFacts
  pointer: string
shape PageFacts
  onLine: bool
shape Rect
  height: number
shape Geom
  frame: option<Rect>
component App
  state open = true
  state zero = 0
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  action noop
    zero = 0
  task refuseOnline when g.onLine == false key=(1 / zero)
    after(100, noop)
  view
    column
      box id="a" width=40 height=(v.pointer == "coarse" ? 400 : 10) flex-shrink=0
      box id="b" width=40 height=400 flex-shrink=0
      if open
        Child(pointer=v.pointer)
      text `${v.pointer}` testId="vp"
      text `${g.onLine}` testId="pg"
component Child
  props
    pointer: string
  state zero = 0
  resource geom = exactGeometry(pointer == "fine" ? "a" : "b") as shape Geom
  derive h = match geom.frame { case some(f) => f.height, case none => 0 }
  action noop
    zero = 0
  task bad when pointer == "fine" and h > 20 key=(1 / zero)
    after(100, noop)
  view
    text `${pointer} ${h}` testId="h"
"#;
    let bytes = compile_with_forma("exact-painted-prefer-child-query", FORMA_BASE, source);
    let mut p = boot(&bytes);
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(tree_text(&p, "h"), "fine 10");
    let before = snapshot(&mut p);
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"},"page":{"online":false}}"#,
    ))
    .unwrap();
    let refused = reply["error"].as_str().expect("the page step is refused");
    assert!(refused.starts_with("page:"), "{reply}");
    assert!(!refused.contains("not all put back"), "{reply}");
    assert_eq!(snapshot(&mut p), before);
    assert_eq!(tree_text(&p, "h"), "fine 10");
}

/// A fold that no `exactViewport()` reader reads still commits when it is put back, to settle
/// the geometry rows as they stood: the box's width and its layout's generation read as before,
/// and its return delivers nothing.
#[test]
fn a_fold_no_reader_reads_settles_the_geometry_it_moved_when_put_back() {
    let source = r#"shape PageFacts
  onLine: bool
shape Rect
  width: number
shape Geom
  generation: number
  frame: option<Rect>
component App
  state zero = 0
  resource g = exactPage() as shape PageFacts
  resource geom = exactGeometry("box") as shape Geom
  derive w = match geom.frame { case some(f) => f.width, case none => 0 }
  action noop
    zero = 0
  task refuseOnline when g.onLine == false key=(1 / zero)
    after(100, noop)
  view
    column
      box id="box" width="env(viewport-segment-width 0 0, 40px)" height=10 flex-shrink=0
      text `${geom.generation} ${w}` testId="vp"
      text `${g.onLine}` testId="pg"
"#;
    let bytes = compile_with_forma("exact-painted-prefer-fold-geometry", FORMA_BASE, source);
    let mut p = boot(&bytes);
    handle(&mut p, r#"{"op":"tree"}"#);
    let (before, shown) = (snapshot(&mut p), tree_text(&p, "vp"));
    assert!(shown.ends_with(" 40"), "{shown}");
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","fold":{"cols":2,"rows":1},"page":{"online":false}}"#,
    ))
    .unwrap();
    let refused = reply["error"].as_str().expect("the page step is refused");
    assert!(!refused.contains("not all put back"), "{reply}");
    assert_eq!(snapshot(&mut p), before);
    assert_eq!(tree_text(&p, "vp"), shown);
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(tree_text(&p, "vp"), shown);
}

/// The root font size `prefer` names is checked as the runner checks it before any fact is
/// set: under the app's `setRootFontSize("25%")`, a size whose quarter does not fit is refused
/// before the pointer moves and its layout's `resize` runs.
#[test]
fn a_root_font_size_whose_share_does_not_fit_is_refused_before_any_step() {
    let source = r#"shape ViewportFacts
  pointer: string
component App
  state resizes = 0
  resource v = exactViewport() as shape ViewportFacts
  action quarter
    setRootFontSize("25%")
  action fit(w: number, h: number, r: DOMRectReadOnly)
    resizes = resizes + 1
  view
    column
      box width=40 height=(v.pointer == "coarse" ? 40 : 10) flex-shrink=0 resize=fit
      button press=quarter testId="quarter"
        text "quarter"
      text `${v.pointer} ${resizes}` testId="vp"
"#;
    let bytes = compile_with_forma("exact-painted-prefer-root-share", FORMA_BASE, source);
    let mut p = boot(&bytes);
    let button = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("quarter")[0]).unwrap().id
    };
    p.tap(button).unwrap();
    handle(&mut p, r#"{"op":"tree"}"#);
    let (shown, epoch) = (tree_text(&p, "vp"), p.host().kernel().epoch());
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"},"page":{"root-font-size":1e-45}}"#,
    ))
    .unwrap();
    let refused = reply["error"].as_str().expect("refused");
    assert!(refused.contains("InvalidRootFontSize"), "{reply}");
    assert_eq!(p.host().kernel().epoch(), epoch, "no step applied");
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(tree_text(&p, "vp"), shown);
}

/// `prefer any-pointer` and `prefer any-hover` substitute secondary input facts,
/// refuse combinations that exclude the primary input, follow primary changes when
/// omitted, and roll back cleanly on refusal (LLP 1069.000 D6).
#[test]
fn prefer_any_pointer_and_any_hover_substitute_validate_and_roll_back() {
    let source = r#"shape ViewportFacts
  pointer: string
  hover: string
  anyPointer: string[]
  anyHover: string
shape PageFacts
  visibilityState: enum<"visible">
component App
  resource v = exactViewport() as shape ViewportFacts
  resource pg = exactPage() as shape PageFacts
  view
    text `${v.pointer}|${v.hover}|${v.anyPointer.join(",")}|${v.anyHover}` testId="vp"
"#;
    let bytes = compile_unbaked_with_forma("exact-painted-prefer-any-input", FORMA_BASE, source);
    let mut p = boot(&bytes);
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(tree_text(&p, "vp"), "fine|hover|fine|hover");

    // Add coarse beside fine (including reversed token order normalized to "coarse fine").
    let r: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"any-pointer":"fine coarse"}}"#,
    ))
    .unwrap();
    assert_eq!(r["media"]["any-pointer"], "coarse fine");
    assert_eq!(r["media"]["any-hover"], "hover");
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(tree_text(&p, "vp"), "fine|hover|coarse,fine|hover");

    // Changing primary pointer without naming any-pointer moves anyPointer with it.
    let r: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse","hover":"none"}}"#,
    ))
    .unwrap();
    assert_eq!(r["media"]["any-pointer"], "coarse");
    assert_eq!(r["media"]["any-hover"], "none");
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(tree_text(&p, "vp"), "coarse|none|coarse|none");

    // Add fine + hover beside coarse primary.
    let r: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"any-pointer":"coarse fine","any-hover":"hover"}}"#,
    ))
    .unwrap();
    assert_eq!(r["media"]["any-pointer"], "coarse fine");
    assert_eq!(r["media"]["any-hover"], "hover");
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(tree_text(&p, "vp"), "coarse|none|coarse,fine|hover");

    // Primary none admits any-pointer none or coarse/fine, and any-hover hover/none.
    let r: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"none","hover":"none","any-pointer":"coarse","any-hover":"none"}}"#,
    ))
    .unwrap();
    assert_eq!(r["media"]["any-pointer"], "coarse");
    assert_eq!(r["media"]["any-hover"], "none");
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(tree_text(&p, "vp"), "none|none|coarse|none");

    let r: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"any-pointer":"none"}}"#,
    ))
    .unwrap();
    assert_eq!(r["media"]["any-pointer"], "none");
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(tree_text(&p, "vp"), "none|none||none");

    // Reset to fine + hover; inconsistent any-pointer / any-hover are refused with zero commits.
    let _: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"fine","hover":"hover"}}"#,
    ))
    .unwrap();
    let epoch = p.host().kernel().epoch();
    let bad_ptr: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"any-pointer":"coarse"}}"#,
    ))
    .unwrap();
    assert!(bad_ptr["error"]
        .as_str()
        .unwrap()
        .contains("primary pointer"));
    assert_ne!(bad_ptr["malformed"], true);
    let bad_hov: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"any-hover":"none"}}"#,
    ))
    .unwrap();
    assert!(bad_hov["error"]
        .as_str()
        .unwrap()
        .contains("primary input hovers"));
    let malformed: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"any-pointer":"both"}}"#,
    ))
    .unwrap();
    assert_eq!(malformed["malformed"], true);
    assert_eq!(p.host().kernel().epoch(), epoch);

    // Both a static refusal and a post-commit page refusal roll back any-pointer / any-hover.
    let before_prefs = p.host().runner().viewport().preferences;
    let refused: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"any-pointer":"coarse fine"},"mode":{"missing":"x"}}"#,
    ))
    .unwrap();
    assert!(refused["error"].as_str().unwrap().contains("prefer mode:"));
    assert_eq!(p.host().runner().viewport().preferences, before_prefs);

    let post_commit: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse","hover":"none","any-pointer":"coarse fine","any-hover":"hover"},"page":{"visibility-state":"hidden"}}"#,
    ))
    .unwrap();
    assert!(post_commit["error"].is_string(), "{post_commit}");
    assert!(
        !post_commit["error"]
            .as_str()
            .unwrap()
            .contains("not all put back"),
        "{post_commit}"
    );
    assert_eq!(p.host().runner().viewport().preferences, before_prefs);
    handle(&mut p, r#"{"op":"tree"}"#);
    assert_eq!(tree_text(&p, "vp"), "fine|hover|fine|hover");
}
