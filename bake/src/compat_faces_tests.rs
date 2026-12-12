use super::{compatibility_with_trust, Manifest};

fn app(name: &str) -> crate::TempDir {
    let dir =
        std::env::temp_dir().join(format!("exact-compat-faces-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("data/src")).unwrap();
    std::fs::write(dir.join("data/src/lib.rs"), "pub struct App;\n").unwrap();
    std::fs::write(
        dir.join("data/Cargo.toml"),
        "[package]\nname = \"app-data\"\n\n[workspace]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.json"),
        r#"{"name":"App","icons":[{"src":"assets/a.png"}],"app":{"id":"com.example.app","name":"App"},"host":{"ios":{"minimumOS":"17.0","backgroundModes":["fetch"]}},"deploy":{"origin":"continuous","bundles":"continuous"}}"#,
    )
    .unwrap();
    crate::TempDir(dir)
}

/// A tool `add`: `description`, a parameter with `cases`, and a send when
/// `sends`.
struct Tool<'a> {
    description: &'a str,
    cases: &'a str,
    sends: bool,
}

const ADD: Tool = Tool {
    description: "Add.",
    cases: r#""a", "b""#,
    sends: false,
};

/// Platform, target: iOS, macOS, Android, the web, tvOS.
const TARGETS: [(&str, &str); 5] = [
    ("ios", "aarch64-apple-ios"),
    ("macos", "aarch64-apple-darwin"),
    ("android", "aarch64-linux-android"),
    ("web", "wasm32-unknown-unknown"),
    ("ios", "aarch64-apple-tvos"),
];

#[test]
fn unsupported_bakes_refuse_composition_handlers_and_supported_ones_admit_them() {
    let dir = app("composition");
    let plain_src = "component App\n  view\n    input value=\"\"\n";
    let src = "component App\n  action a(v: string)\n    let x = v\n  view\n    input value=\"\" compositionstart=a compositionend=a\n";
    let source = dir.join("app.contract");
    let mut manifest = Manifest::read(&dir).unwrap();
    manifest.json["deploy"]["store"] = serde_json::json!({ "windows": "0" });
    let id = |p, t| super::compatibility_id(&dir, p, t, &manifest, Some(""), false);

    // Without composition handlers, `compositionEvents` is absent from compat inputs and requires.
    std::fs::write(&source, plain_src).unwrap();
    let plain_bytes = contract::compile_path(&source).unwrap().encode();
    let installed_linux = id("linux", "x86_64-unknown-linux-gnu").unwrap();
    assert!(installed_linux.inputs.get("compositionEvents").is_none());
    let plain_graph = crate::receipt::plan_graph(
        &plain_bytes,
        &installed_linux.inputs,
        "x86_64-unknown-linux-gnu",
        &dir,
    )
    .unwrap();
    assert!(plain_graph["artifacts"][0]["requires"]["compositionEvents"].is_null());

    std::fs::write(&source, src).unwrap();
    let msg = "does not support compositionend, compositionstart";
    for (p, t) in TARGETS.into_iter().chain([
        ("linux", "x86_64-unknown-linux-gnu"),
        ("linux", "aarch64-linux-android"),
        ("windows", "x86_64-pc-windows-gnu"),
        ("ios", "aarch64-apple-tvos"),
        ("ios", "aarch64-apple-watchos"),
    ]) {
        let supported = !t.contains("watchos")
            && matches!(
                p,
                "web" | "linux" | "windows" | "android" | "macos" | "ios" | "tvos"
            );
        match id(p, t) {
            Ok(compat) => {
                assert!(supported, "{p}/{t} should have refused");
                assert_eq!(compat.inputs["compositionEvents"], serde_json::json!(true));
            }
            Err(e) => {
                assert!(!supported && e.contains(msg), "{p}/{t}: {e}");
            }
        }
    }
    let expanded_linux = id("linux", "x86_64-unknown-linux-gnu").unwrap();
    assert_ne!(expanded_linux.id, installed_linux.id);
    assert!(id("web", "aarch64-linux-android").is_ok());

    let bytes = contract::compile_path(&source).unwrap().encode();
    let linux_graph = crate::receipt::plan_graph(
        &bytes,
        &installed_linux.inputs,
        "x86_64-unknown-linux-gnu",
        &dir,
    )
    .unwrap();
    assert_eq!(
        linux_graph["artifacts"][0]["requires"]["compositionEvents"],
        serde_json::json!(true)
    );
    let android_graph = crate::receipt::plan_graph(
        &bytes,
        &serde_json::json!({"platform": "android"}),
        "aarch64-linux-android",
        &dir,
    )
    .unwrap();
    assert_eq!(
        android_graph["artifacts"][0]["requires"]["compositionEvents"],
        serde_json::json!(true)
    );

    // Pre-existing Apple cohorts without `compositionEvents` get a distinct cohort id and
    // artifact `requires.compositionEvents: true`, while watchOS still refuses at build time.
    for (p, t) in [
        ("macos", "aarch64-apple-darwin"),
        ("ios", "aarch64-apple-ios"),
        ("ios", "aarch64-apple-tvos"),
    ] {
        std::fs::write(&source, plain_src).unwrap();
        let installed_apple = id(p, t).unwrap();
        assert!(installed_apple.inputs.get("compositionEvents").is_none());
        let plain_apple_graph =
            crate::receipt::plan_graph(&plain_bytes, &installed_apple.inputs, t, &dir).unwrap();
        assert!(plain_apple_graph["artifacts"][0]["requires"]["compositionEvents"].is_null());

        std::fs::write(&source, src).unwrap();
        let expanded_apple = id(p, t).unwrap();
        assert_eq!(
            expanded_apple.inputs["compositionEvents"],
            serde_json::json!(true)
        );
        assert_ne!(expanded_apple.id, installed_apple.id, "{p}/{t}");
        let apple_graph =
            crate::receipt::plan_graph(&bytes, &installed_apple.inputs, t, &dir).unwrap();
        assert_eq!(
            apple_graph["artifacts"][0]["requires"]["compositionEvents"],
            serde_json::json!(true),
            "{p}/{t}"
        );
    }

    std::fs::create_dir(dir.join("app")).unwrap();
    std::fs::rename(&source, dir.join("app/app.contract")).unwrap();
    assert!(id("ios", "aarch64-apple-watchos")
        .unwrap_err()
        .contains("watchos does not support compositionend, compositionstart"));
    let watch_err = crate::receipt::plan_graph(
        &bytes,
        &serde_json::json!({"platform": "ios"}),
        "aarch64-apple-watchos",
        &dir,
    )
    .unwrap_err();
    assert!(
        watch_err.contains("watchos does not support compositionend, compositionstart"),
        "{watch_err}"
    );
}

#[test]
fn dialog_cancel_prevent_default_separates_apple_cohorts() {
    let dir = app("dialog_cancel_prevent_default");
    let source = dir.join("app.contract");
    let passive_src = r#"component App
  state count = 0
  action onCancel
    count = count + 1
  view
    dialog id="d" cancel=onCancel
      text "a"
"#;
    let blocking_src = r#"component App
  state dirty = true
  action onCancel
    if dirty
      preventDefault()
  view
    dialog id="d" cancel=onCancel
      text "a"
"#;
    std::fs::write(&source, passive_src).unwrap();
    let passive_bytes = contract::compile_path(&source).unwrap().encode();
    std::fs::write(&source, blocking_src).unwrap();
    let blocking_bytes = contract::compile_path(&source).unwrap().encode();

    let mut manifest = Manifest::read(&dir).unwrap();
    manifest.json["deploy"]["store"] = serde_json::json!({ "windows": "0" });
    let id = |p, t| super::compatibility_id(&dir, p, t, &manifest, Some(""), false);

    for (p, t) in [
        ("macos", "aarch64-apple-darwin"),
        ("ios", "aarch64-apple-ios"),
        ("ios", "aarch64-apple-tvos"),
    ] {
        std::fs::write(&source, passive_src).unwrap();
        let installed = id(p, t).unwrap();
        assert!(installed.inputs.get("dialogCancelPreventDefault").is_none());
        let passive_graph =
            crate::receipt::plan_graph(&passive_bytes, &installed.inputs, t, &dir).unwrap();
        assert!(passive_graph["artifacts"][0]["requires"]["dialogCancelPreventDefault"].is_null());

        std::fs::write(&source, blocking_src).unwrap();
        let expanded = id(p, t).unwrap();
        assert_eq!(
            expanded.inputs["dialogCancelPreventDefault"],
            serde_json::json!(true)
        );
        assert_ne!(expanded.id, installed.id, "{p}/{t}");
        let blocking_graph =
            crate::receipt::plan_graph(&blocking_bytes, &installed.inputs, t, &dir).unwrap();
        assert_eq!(
            blocking_graph["artifacts"][0]["requires"]["dialogCancelPreventDefault"],
            serde_json::json!(true),
            "{p}/{t}"
        );
    }

    // Non-Apple cohorts stay unchanged.
    std::fs::write(&source, blocking_src).unwrap();
    let linux = id("linux", "x86_64-unknown-linux-gnu").unwrap();
    assert!(linux.inputs.get("dialogCancelPreventDefault").is_none());
}

/// Real tables and set positions are admitted on graphical native hosts (and
/// stamped into the native cohort), refused on watchOS, while a grid built
/// from boxes stays refused by name on every non-web build.
#[test]
fn native_bakes_refuse_row_numbers_with_the_reason_for_their_element() {
    let dir = app("row-numbers");
    let src = "component Repro\n  view\n    column\n      table aria-rowcount=100\n        tr aria-rowindex=40\n          td\n            text \"A\"\n      column role=\"grid\" aria-rowcount=250\n        row role=\"row\" aria-rowindex=12\n          text \"B\" role=\"gridcell\"\n      row role=\"tablist\"\n        button \"Slide 2\" role=\"tab\" aria-posinset=2 aria-setsize=6\n";
    std::fs::write(dir.join("app.contract"), src).unwrap();
    let mut manifest = Manifest::read(&dir).unwrap();
    manifest.json["deploy"]["store"] = serde_json::json!({ "windows": "0" });
    let id = |p, t| super::compatibility_id(&dir, p, t, &manifest, Some(""), false);
    for (p, t) in TARGETS {
        let named = if t.contains("tvos") { "tvos" } else { p };
        match id(p, t) {
            Ok(compat) => assert_eq!((p, &compat.inputs["platform"]), ("web", &"web".into())),
            Err(e) => assert!(
                p != "web"
                    && e.contains(&format!("{named} does not support aria-rowcount, aria-rowindex: a native host presents only a real `table` as a table, so a grid built from boxes has no row numbers there (LLP 1166.001 D3); remove it and put the row's place, or the row count, in the label text"))
                    && !e.contains("aria-posinset"),
                "{p}/{t}: {e}"
            ),
        }
    }
    let watch_err = id("ios", "aarch64-apple-watchos").unwrap_err();
    assert!(
        watch_err.contains("watchos does not support aria-rowcount, aria-rowindex: a native host presents only a real `table`")
            && watch_err.contains("watchos does not support aria-posinset, aria-rowcount, aria-rowindex, aria-setsize: the watch driver does not report written ARIA positions or row counts"),
        "{watch_err}"
    );
}

#[test]
fn native_bakes_admit_set_positions_and_tables_and_refuse_box_grids_by_name() {
    let dir = app("set-position");
    let native_src = "component Repro\n  view\n    column\n      table aria-rowcount=100\n        tr aria-rowindex=40\n          td\n            text \"Row 40\"\n      column role=\"listbox\" aria-label=\"Fruits\"\n        text \"Apple\" role=\"option\" aria-selected=false aria-posinset=5 aria-setsize=100\n        text \"Pear\" role=\"option\" aria-setsize=-1\n";
    let source = dir.join("app.contract");
    std::fs::write(&source, native_src).unwrap();
    let mut manifest = Manifest::read(&dir).unwrap();
    manifest.json["deploy"]["store"] = serde_json::json!({ "windows": "0" });
    let id = |p, t| super::compatibility_id(&dir, p, t, &manifest, Some(""), false);
    for (p, t) in TARGETS {
        let compat = id(p, t).unwrap_or_else(|e| panic!("native aria numbers {p}/{t}: {e}"));
        let expect_guard = p != "web";
        assert_eq!(
            compat.inputs.get("nativeAriaNumbers"),
            expect_guard.then_some(&serde_json::json!(true)),
            "{p}/{t}"
        );
    }
    let watch_native_err = id("ios", "aarch64-apple-watchos").unwrap_err();
    assert!(
        watch_native_err.contains(
            "watchos does not support aria-posinset, aria-rowcount, aria-rowindex, aria-setsize"
        ) && watch_native_err.contains("watch driver"),
        "{watch_native_err}"
    );

    // Box-built grids stay web-only and are refused by name on every other target.
    let grid_src = "component Repro\n  view\n    column role=\"grid\" aria-rowcount=100\n      row role=\"row\" aria-rowindex=5\n        text \"Apple\" role=\"gridcell\"\n";
    std::fs::write(&source, grid_src).unwrap();
    let check_err = |p: &str, e: &str| {
        e.contains(&format!(
            "{p} does not support aria-rowcount, aria-rowindex"
        )) && e.contains("real `table`")
            && e.contains("label text")
    };
    for (p, t, named) in TARGETS
        .into_iter()
        .map(|(p, t)| (p, t, if t.contains("tvos") { "tvos" } else { p }))
        .chain([
            ("ios", "aarch64-apple-tvos-sim", "tvos"),
            ("ios", "aarch64-apple-watchos", "watchos"),
            ("ios", "aarch64-apple-darwin", "macos"),
            ("ios", "x86_64-unknown-linux-gnu", "linux"),
            ("macos", "aarch64-apple-ios", "ios"),
            ("ios", "x86_64-pc-windows-msvc", "windows"),
            ("ios", "x86_64-linux", "ios"),
            ("ios", "wasm32-unknown-unknown", "ios"),
            ("linux", "x86_64-unknown-linux-gnu", "linux"),
            ("linux", "aarch64-linux-android", "android"),
            ("windows", "x86_64-pc-windows-gnu", "windows"),
            ("web", "aarch64-linux-android", "web"),
            ("web", "aarch64-apple-darwin", "web"),
            ("web", "aarch64-apple-tvos", "web"),
        ])
    {
        assert!(
            id(p, t).map_or_else(|e| p != "web" && check_err(named, &e), |_| p == "web"),
            "{p}/{t}"
        );
    }
    let bytes = contract::compile_path(&source).unwrap().encode();
    std::fs::create_dir(dir.join("app")).unwrap();
    std::fs::rename(&source, dir.join("app/app.contract")).unwrap();
    let err = id("macos", "aarch64-apple-darwin").unwrap_err();
    assert!(check_err("macos", &err), "{err}");
    for (platform, target, named) in [
        (Some("linux"), "x86_64-unknown-linux-gnu", "linux"),
        (Some("ios"), "aarch64-apple-tvos", "tvos"),
        (Some("ios"), "aarch64-apple-darwin", "macos"),
        (Some("ios"), "x86_64-linux", "ios"),
        (Some(""), "x86_64-unknown-linux-gnu", "linux"),
        (None, "x86_64-unknown-linux-gnu", "linux"),
        (None, "aarch64-apple-darwin", "macos"),
        (None, "aarch64-apple-ios", "ios"),
        (None, "aarch64-apple-tvos", "tvos"),
        (None, "aarch64-apple-watchos", "watchos"),
        (None, "aarch64-linux-android", "android"),
        (None, "x86_64-pc-windows-msvc", "windows"),
        (None, "wasm32-unknown-unknown", "wasm32-unknown-unknown"),
        (None, "", "non-web target"),
    ] {
        let inputs = platform.map_or_else(
            || serde_json::json!({}),
            |p| serde_json::json!({"platform": p}),
        );
        let err = crate::receipt::plan_graph(&bytes, &inputs, target, &dir).unwrap_err();
        assert!(check_err(named, &err), "{platform:?}/{target}: {err}");
    }
    let mut web_android_receipt = None;
    for target in [
        "wasm32-unknown-unknown",
        "aarch64-linux-android",
        "aarch64-apple-tvos",
    ] {
        let compat = id("web", target).unwrap_or_else(|e| panic!("web/{target}: {e}"));
        assert_eq!(compat.inputs["platform"], "web", "web/{target}");
        let receipt: serde_json::Value = serde_json::from_str(&compat.to_json()).unwrap();
        assert_eq!(receipt["inputs"]["platform"], "web", "receipt {target}");
        let graph = crate::receipt::plan_graph(&bytes, &receipt["inputs"], target, &dir)
            .unwrap_or_else(|e| panic!("web graph {target}: {e}"));
        assert!(graph["artifacts"][0]["requires"]["faces"].is_null());
        if target == "aarch64-linux-android" {
            web_android_receipt = Some(receipt);
        }
    }
    let web_android_receipt = web_android_receipt.unwrap();
    // Combining composition handlers, box-built grid row numbers, and `scrollBy(x, y)` reports all refusals in one run.
    let combined_src = "component Both\n  action a(v: string)\n    let x = v\n  action down\n    scrollBy(0, 200)\n  view\n    column\n      input value=\"\" compositionstart=a\n      button \"Down\" press=down\n      column role=\"grid\" aria-rowcount=100\n        row role=\"row\" aria-rowindex=5\n          text \"Apple\" role=\"gridcell\"\n";
    let combined_path = dir.join("app/app.contract");
    std::fs::write(&combined_path, combined_src).unwrap();
    let combined_bytes = contract::compile_path(&combined_path).unwrap().encode();
    let web_android_both = id("web", "aarch64-linux-android").unwrap();
    assert_eq!(web_android_both.inputs["platform"], "web");
    assert_eq!(
        web_android_both.inputs["compositionEvents"],
        serde_json::json!(true)
    );
    assert!(crate::receipt::plan_graph(
        &combined_bytes,
        &web_android_receipt["inputs"],
        "aarch64-linux-android",
        &dir,
    )
    .is_ok());
    let web_wasm_both = id("web", "wasm32-unknown-unknown").unwrap();
    assert_eq!(web_wasm_both.inputs["platform"], "web");
    assert!(crate::receipt::plan_graph(
        &combined_bytes,
        &web_wasm_both.inputs,
        "wasm32-unknown-unknown",
        &dir
    )
    .is_ok());
    for (p, t, comp_who, grid_who, watch_scroll) in [
        ("linux", "x86_64-unknown-linux-gnu", None, "linux", false),
        ("ios", "aarch64-apple-ios", None, "ios", false),
        ("macos", "aarch64-apple-darwin", None, "macos", false),
        ("ios", "aarch64-apple-tvos", None, "tvos", false),
        (
            "ios",
            "aarch64-apple-watchos",
            Some("watchos"),
            "watchos",
            true,
        ),
        ("windows", "x86_64-pc-windows-gnu", None, "windows", false),
        ("ios", "aarch64-linux-android", None, "android", false),
    ] {
        let err = id(p, t).unwrap_err();
        let comp_ok = match comp_who {
            Some(who) => err.contains(&format!("{who} does not support compositionstart")),
            None => !err.contains("compositionstart"),
        };
        assert!(
            comp_ok
                && check_err(grid_who, &err)
                && (err.contains("scrollBy(x, y)") == watch_scroll),
            "compat {p}/{t}: {err}"
        );
        let inputs = serde_json::json!({"platform": p});
        let graph_err = crate::receipt::plan_graph(&combined_bytes, &inputs, t, &dir).unwrap_err();
        let graph_comp_ok = match comp_who {
            Some(who) => graph_err.contains(&format!("{who} does not support compositionstart")),
            None => !graph_err.contains("compositionstart"),
        };
        assert!(
            (watch_scroll && graph_err.contains("scrollBy(x, y)"))
                || (graph_comp_ok && check_err(grid_who, &graph_err)),
            "graph {p}/{t}: {graph_err}"
        );
    }
    // Set positions + `scrollBy(x, y)` is admitted on iOS and reports both refusals on watchOS.
    std::fs::write(
        &combined_path,
        "component Pair\n  action down\n    scrollBy(0, 200)\n  view\n    column role=\"listbox\" aria-label=\"Fruits\"\n      text \"Apple\" role=\"option\" aria-posinset=5\n      button \"Down\" press=down\n",
    )
    .unwrap();
    let ios_pair = id("ios", "aarch64-apple-ios").unwrap();
    assert_eq!(
        ios_pair.inputs.get("nativeAriaNumbers"),
        Some(&serde_json::json!(true))
    );
    let watch_pair_err = id("ios", "aarch64-apple-watchos").unwrap_err();
    assert!(
        watch_pair_err.contains("watchos does not support aria-posinset")
            && watch_pair_err.contains("scrollBy(x, y)")
            && watch_pair_err.contains("watchOS"),
        "{watch_pair_err}"
    );
    // Box-built grid + `scrollBy(x, y)` reports only the grid refusal on iOS.
    std::fs::write(
        &combined_path,
        "component Pair\n  action down\n    scrollBy(0, 200)\n  view\n    column role=\"grid\" aria-rowcount=50\n      button \"Down\" press=down\n",
    )
    .unwrap();
    let pair_err = id("ios", "aarch64-apple-ios").unwrap_err();
    assert!(
        pair_err.contains("ios does not support aria-rowcount")
            && !pair_err.contains("scrollBy(x, y)"),
        "{pair_err}"
    );
    let pair_web_android = id("web", "aarch64-linux-android").unwrap();
    assert_eq!(pair_web_android.inputs["platform"], "web");
    let pair_bytes = contract::compile_path(&combined_path).unwrap().encode();
    assert!(crate::receipt::plan_graph(
        &pair_bytes,
        &pair_web_android.inputs,
        "aarch64-linux-android",
        &dir
    )
    .is_ok());
    assert!(id("web", "wasm32-unknown-unknown").is_ok());
    // Target-derived Android checks (sRGB colours and plain cohorts) stay unchanged under `--platform web --target aarch64-linux-android` across both `compat` and `plan_graph`.
    let _ = std::fs::remove_file(&combined_path);
    for (label, src) in [
        (
            "plain-p3",
            "component P3\n  view\n    text \"Hi\" color=\"color(display-p3 1 0 0)\"\n",
        ),
        (
            "grid-p3",
            "component P3\n  view\n    column role=\"grid\" aria-rowcount=50 color=\"color(display-p3 1 0 0)\"\n      row role=\"row\" aria-rowindex=5\n        text \"Apple\" role=\"gridcell\"\n",
        ),
    ] {
        std::fs::write(&source, src).unwrap();
        let p3_bytes = contract::compile_path(&source).unwrap().encode();
        let err = id("web", "aarch64-linux-android").unwrap_err();
        assert!(err.contains("outside sRGB"), "{label} compat: {err}");
        let graph_err = crate::receipt::plan_graph(
            &p3_bytes,
            &web_android_receipt["inputs"],
            "aarch64-linux-android",
            &dir,
        )
        .unwrap_err();
        assert!(
            graph_err.contains("outside sRGB"),
            "{label} graph: {graph_err}"
        );
        assert!(id("web", "wasm32-unknown-unknown").is_ok(), "{label}");
        assert!(
            crate::receipt::plan_graph(
                &p3_bytes,
                &serde_json::json!({"platform": "web"}),
                "wasm32-unknown-unknown",
                &dir,
            )
            .is_ok(),
            "{label} web graph"
        );
    }
    std::fs::write(
        &source,
        "component Hdr\n  view\n    column role=\"grid\" aria-rowcount=50 color=\"color(rec2100-linear 2 2 2)\"\n",
    )
    .unwrap();
    let hdr_bytes = contract::compile_path(&source).unwrap().encode();
    assert!(id("web", "wasm32-unknown-unknown")
        .unwrap_err()
        .contains("CSS Color HDR"));
    assert!(crate::receipt::plan_graph(
        &hdr_bytes,
        &serde_json::json!({"platform": "web"}),
        "wasm32-unknown-unknown",
        &dir,
    )
    .unwrap_err()
    .contains("CSS Color HDR"));
    std::fs::write(&source, "component Plain\n  view\n    text \"Hi\"\n").unwrap();
    let plain_web_android = id("web", "aarch64-linux-android").unwrap();
    let plain_android = id("android", "aarch64-linux-android").unwrap();
    assert_eq!(plain_web_android.inputs["platform"], "android");
    assert_eq!(plain_web_android.inputs.get("nativeAriaNumbers"), None);
    assert_eq!(plain_web_android.to_json(), plain_android.to_json());
}

#[test]
fn graphical_bakes_admit_select_and_input_control_size() {
    let dir = app("control-size");
    let src = "\
component App
  state picked = \"a\"
  action pick(v: string)
    picked = v
  view
    column
      SelectRow(value=picked, change=pick)
      input value=\"\" aria-label=\"Query\"
        @media (min-width: 600px)
          -exact-control-size = \"large\"

component SelectRow
  props
    value: string
    change: action
  parts
    control: control
  view
    select part=\"control\" value=value change=change aria-label=\"Choice\" -exact-control-size=\"small\"
      option \"One\" value=\"a\"
";
    let source = dir.join("app.contract");
    std::fs::write(&source, src).unwrap();
    let mut manifest = Manifest::read(&dir).unwrap();
    manifest.json["deploy"]["store"] = serde_json::json!({ "windows": "0" });
    let id = |p, t| super::compatibility_id(&dir, p, t, &manifest, Some(""), false);
    for (p, t) in TARGETS.into_iter().chain([
        ("linux", "x86_64-unknown-linux-gnu"),
        ("windows", "x86_64-pc-windows-gnu"),
    ]) {
        let got = id(p, t).unwrap_or_else(|e| panic!("{p}/{t}: {e}"));
        if p == "web" {
            assert!(
                got.inputs.get("fieldControlSize").is_none(),
                "{p}/{t}: web must not add fieldControlSize"
            );
        } else {
            assert_eq!(
                got.inputs["fieldControlSize"],
                serde_json::json!(true),
                "{p}/{t}: native cohort records fieldControlSize"
            );
        }
    }
    let bytes = contract::compile_path(&source).unwrap().encode();
    for (platform, target) in [
        ("macos", "aarch64-apple-darwin"),
        ("ios", "aarch64-apple-ios"),
        ("linux", "x86_64-unknown-linux-gnu"),
        ("windows", "x86_64-pc-windows-gnu"),
        ("android", "aarch64-linux-android"),
        ("web", "wasm32-unknown-unknown"),
    ] {
        // Simulate a receipt from before this change (no `fieldControlSize` in inputs).
        let old_inputs = serde_json::json!({"platform": platform});
        let graph = crate::receipt::plan_graph(&bytes, &old_inputs, target, &dir)
            .unwrap_or_else(|e| panic!("{platform}/{target}: {e}"));
        let req = &graph["artifacts"][0]["requires"]["fieldControlSize"];
        if platform == "web" {
            assert!(req.is_null(), "{platform}/{target}: {req}");
        } else {
            assert_eq!(
                req,
                &serde_json::json!(true),
                "{platform}/{target}: update requires fieldControlSize so pre-change binaries refuse it"
            );
        }
    }

    // Adding `-exact-control-size="small"` to an existing select moves a native
    // cohort's compatibility id by `fieldControlSize` alone, and a pre-change
    // receipt's plan graph demands `fieldControlSize: true` for the update.
    let unsized_src = "component App\n  view\n    select aria-label=\"Choice\"\n      option \"One\" value=\"a\"\n";
    let sized_src = "component App\n  view\n    select aria-label=\"Choice\" -exact-control-size=\"small\"\n      option \"One\" value=\"a\"\n";
    std::fs::write(&source, unsized_src).unwrap();
    let old_compat = id("macos", "aarch64-apple-darwin").unwrap();
    let old_plan = contract::compile_path(&source).unwrap().encode();
    assert!(old_compat.inputs.get("fieldControlSize").is_none());
    assert!(crate::receipt::plan_graph(
        &old_plan,
        &old_compat.inputs,
        "aarch64-apple-darwin",
        &dir
    )
    .unwrap()["artifacts"][0]["requires"]["fieldControlSize"]
        .is_null());
    std::fs::write(&source, sized_src).unwrap();
    let new_compat = id("macos", "aarch64-apple-darwin").unwrap();
    let new_plan = contract::compile_path(&source).unwrap().encode();
    assert_ne!(new_compat.id, old_compat.id);
    let mut stripped = new_compat.inputs.clone();
    assert_eq!(
        stripped.as_object_mut().unwrap().remove("fieldControlSize"),
        Some(serde_json::json!(true))
    );
    assert_eq!(stripped, old_compat.inputs);
    let update_graph =
        crate::receipt::plan_graph(&new_plan, &old_compat.inputs, "aarch64-apple-darwin", &dir)
            .unwrap();
    assert_eq!(
        update_graph["artifacts"][0]["requires"]["fieldControlSize"],
        serde_json::json!(true)
    );

    // Apple bakes refuse `-exact-control-size` on `input type="file"` (no
    // Apple control presentation for `type:file`), while web and painted
    // platforms admit it.
    let file_src = "\
component App
  view
    input type=\"file\" id=\"f\" -exact-control-size=\"large\"
";
    std::fs::write(&source, file_src).unwrap();
    for (p, t) in TARGETS.into_iter().chain([
        ("linux", "x86_64-unknown-linux-gnu"),
        ("windows", "x86_64-pc-windows-gnu"),
    ]) {
        let apple = matches!(p, "ios" | "macos" | "tvos" | "watchos" | "apple");
        let got = id(p, t);
        if apple {
            let err = got.expect_err(&format!("{p}/{t} must refuse file control-size"));
            assert!(
                err.contains("-exact-control-size") && err.contains("input type=\"file\""),
                "{p}/{t}: {err}"
            );
        } else {
            assert!(got.is_ok(), "{p}/{t}: {got:?}");
        }
    }
    let file_bytes = contract::compile_path(&source).unwrap().encode();
    for (platform, target, apple) in [
        ("macos", "aarch64-apple-darwin", true),
        ("ios", "aarch64-apple-ios", true),
        ("linux", "x86_64-unknown-linux-gnu", false),
        ("android", "aarch64-linux-android", false),
    ] {
        let inputs = serde_json::json!({"platform": platform});
        let graph = crate::receipt::plan_graph(&file_bytes, &inputs, target, &dir);
        if apple {
            let err = graph.expect_err(&format!(
                "{platform}/{target} must refuse file control-size"
            ));
            assert!(
                err.contains("-exact-control-size") && err.contains("input type=\"file\""),
                "{platform}/{target}: {err}"
            );
        } else {
            assert!(graph.is_ok(), "{platform}/{target}: {graph:?}");
        }
    }

    // All non-web bakes refuse `-exact-control-size` on `input type="color"`
    // (native hosts present no color well), while web admits it; Android target
    // overrides report `android`.
    let color_src = "\
component App
  view
    input type=\"color\" value=\"#000000\" -exact-control-size=\"small\"
";
    std::fs::write(&source, color_src).unwrap();
    for (p, t) in TARGETS.into_iter().chain([
        ("linux", "x86_64-unknown-linux-gnu"),
        ("windows", "x86_64-pc-windows-gnu"),
    ]) {
        let got = id(p, t);
        if p == "web" {
            assert!(got.is_ok(), "{p}/{t}: {got:?}");
        } else {
            let err = got.expect_err(&format!("{p}/{t} must refuse color control-size"));
            assert!(
                err.contains(&format!("{p} does not support `-exact-control-size`"))
                    && err.contains("input type=\"color\""),
                "{p}/{t}: {err}"
            );
        }
    }
    let android_via_linux = id("linux", "aarch64-linux-android")
        .expect_err("linux/android target must refuse color control-size");
    assert!(
        android_via_linux.contains("android does not support `-exact-control-size`")
            && android_via_linux.contains("input type=\"color\""),
        "{android_via_linux}"
    );
    let color_bytes = contract::compile_path(&source).unwrap().encode();
    for (platform, target, expected) in [
        ("macos", "aarch64-apple-darwin", Some("macos")),
        ("ios", "aarch64-apple-ios", Some("ios")),
        ("linux", "x86_64-unknown-linux-gnu", Some("linux")),
        ("windows", "x86_64-pc-windows-gnu", Some("windows")),
        ("android", "aarch64-linux-android", Some("android")),
        ("web", "wasm32-unknown-unknown", None),
    ] {
        let inputs = serde_json::json!({"platform": platform});
        let graph = crate::receipt::plan_graph(&color_bytes, &inputs, target, &dir);
        if let Some(who) = expected {
            let err = graph.expect_err(&format!("{platform}/{target} must refuse color"));
            assert!(
                err.contains(&format!("{who} does not support `-exact-control-size`"))
                    && err.contains("input type=\"color\""),
                "{platform}/{target}: {err}"
            );
        } else {
            assert!(graph.is_ok(), "{platform}/{target}: {graph:?}");
        }
    }

    // Constant-folded unreachable `"color"` branches and standalone `"unset"` clears
    // are accepted across all targets without introducing a `fieldControlSize` cohort bit.
    let folded_and_unset = "\
component App
  view
    column
      input type=(true ? \"text\" : \"color\") value=\"\" -exact-control-size=\"small\"
      input type=\"file\" id=\"f\" -exact-control-size=\"unset\"
";
    std::fs::write(&source, folded_and_unset).unwrap();
    for (p, t) in TARGETS.into_iter().chain([
        ("linux", "x86_64-unknown-linux-gnu"),
        ("windows", "x86_64-pc-windows-gnu"),
    ]) {
        assert!(
            id(p, t).is_ok(),
            "{p}/{t} must accept folded text + unset file"
        );
    }

    // A plan containing only statically inactive `-exact-control-size` clears on `input`
    // keeps the pre-change native cohort (no `fieldControlSize` requirement).
    let unset_only = "\
component App
  state flag = false
  view
    column
      input value=\"\" -exact-control-size=\"unset\"
      input type=\"file\" id=\"f\" -exact-control-size=\"unset\"
      input type=\"file\" id=\"f_media\"
        @media (min-width: 800px)
          -exact-control-size = \"large\"
        @media (min-width: 600px)
          -exact-control-size = \"unset\"
      input type=\"file\" id=\"f_match\" -exact-control-size=(match some(\"unset\") { case some(x) => x, case none => \"unset\" })
      input type=\"file\" id=\"f_branch_match\" -exact-control-size=(match (flag ? some(\"unset\") : none) { case some(x) => x, case none => \"unset\" })
      input type=\"file\" id=\"f_concat\" -exact-control-size=(\"un\" + \"set\")
";
    std::fs::write(&source, unset_only).unwrap();
    let unset_compat =
        id("macos", "aarch64-apple-darwin").expect("unset-only compat accepted on macOS");
    assert!(
        unset_compat.inputs.get("fieldControlSize").is_none(),
        "no-op clear must not add fieldControlSize to native cohort inputs: {}",
        unset_compat.inputs
    );
    let unset_bytes = contract::compile_path(&source).unwrap().encode();
    let mac_inputs = serde_json::json!({"platform": "macos"});
    let unset_graph =
        crate::receipt::plan_graph(&unset_bytes, &mac_inputs, "aarch64-apple-darwin", &dir)
            .expect("unset-only plan accepted on macOS");
    let unset_req = &unset_graph["artifacts"][0]["requires"];
    assert!(
        unset_req.is_object() && unset_req.get("fieldControlSize").is_none(),
        "no-op clear must not require fieldControlSize: {unset_graph}"
    );

    // Clear-only `-exact-control-size` expressions kept in bytecode so a runtime trap
    // (`range(n)`) can still fire must neither require `fieldControlSize` nor trigger
    // native `color` or Apple `file` refusals.
    let trapping_clear = "\
component App
  state n = 1
  view
    column
      select -exact-control-size=(range(n).length > 0 ? \"unset\" : \"unset\")
        option \"One\"
      input type=\"color\" value=\"#000000\" -exact-control-size=(range(n).length > 0 ? \"unset\" : \"unset\")
      input type=\"file\" id=\"f\" -exact-control-size=(range(n).length > 0 ? \"unset\" : \"unset\")
";
    std::fs::write(&source, trapping_clear).unwrap();
    for (p, t) in TARGETS.into_iter().chain([
        ("linux", "x86_64-unknown-linux-gnu"),
        ("windows", "x86_64-pc-windows-gnu"),
    ]) {
        let got = id(p, t).unwrap_or_else(|e| panic!("{p}/{t} must accept trapping clear: {e}"));
        assert!(
            got.inputs.get("fieldControlSize").is_none(),
            "{p}/{t} must not add fieldControlSize for trapping clear: {}",
            got.inputs
        );
    }
    let trapping_bytes = contract::compile_path(&source).unwrap().encode();
    let trapping_graph =
        crate::receipt::plan_graph(&trapping_bytes, &mac_inputs, "aarch64-apple-darwin", &dir)
            .expect("trapping clear-only plan accepted on macOS");
    let trapping_req = &trapping_graph["artifacts"][0]["requires"];
    assert!(
        trapping_req.is_object() && trapping_req.get("fieldControlSize").is_none(),
        "trapping clear must not require fieldControlSize: {trapping_graph}"
    );
}

/// A faced tool's signature is compiled into the binaries with its door
/// (LLP 1133.023 D8): Apple's and Android's, and the Mac's for the mcp door,
/// whose helper carries the catalogue (LLP 1111.000 D1). A change to it
/// moves those ids, never the web's or tvOS's, and an unfaced tool moves
/// none.
#[test]
fn a_faced_tools_signature_moves_the_binaries_with_its_door() {
    let dir = app("identity");
    let manifest = std::fs::read_to_string(dir.join("app.json")).unwrap();
    let ids = |tool: &Tool, doors: Option<&str>| {
        let send = if tool.sends {
            "\n    send logged = add(by)"
        } else {
            ""
        };
        let source = format!(
            "shape Ack\n  ok: bool\n\ncomponent A\n  state n = 0\n  mutation logged as shape Ack\n  tool add writes \"{}\" = add\n  action add(by: number, kind: enum<{}>)\n    n = n + by{send}\n  view\n    text `${{n}}`\n",
            tool.description, tool.cases
        );
        std::fs::write(dir.join("app.contract"), source).unwrap();
        let face = match doors {
            None => "{".into(),
            Some(doors) => {
                format!(r#"{{"intents":{{"tools":{{"add":{{"title":"Add"{doors}}}}}}},"#)
            }
        };
        std::fs::write(dir.join("app.json"), manifest.replacen('{', &face, 1)).unwrap();
        let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
        TARGETS.map(|(platform, target)| {
            let m = Manifest::read(&dir).unwrap();
            let mut c =
                compatibility_with_trust(&dir, platform, target, &m, Some(""), "development")
                    .unwrap();
            super::faces(&mut c, &plan, platform, target);
            c.id
        })
    };
    let [ios, macos, android, web, tvos] = [0, 1, 2, 3, 4];
    let more = Tool {
        description: "Add more.",
        ..ADD
    };
    let bare = ids(&ADD, None);
    assert_eq!(bare, ids(&more, None), "an unfaced tool is plan data");
    let faced = ids(&ADD, Some(""));
    let moved = ids(&more, Some(""));
    assert_ne!(
        bare[ios], faced[ios],
        "a face is compiled into the Apple binary"
    );
    assert_ne!(faced[ios], moved[ios], "so is the tool's description");
    assert_ne!(faced[macos], moved[macos], "on the Mac too");
    assert_ne!(faced[android], moved[android], "and into Android's");
    assert_eq!(faced[web], moved[web], "the web registers it at run time");
    assert_eq!(faced[tvos], moved[tvos], "tvOS compiles no faces");

    let mcp = Some(r#","doors":["mcp"]"#);
    let local = ids(&ADD, mcp);
    assert_ne!(
        bare[macos], local[macos],
        "the Mac's helper carries an mcp face"
    );
    for platform in [ios, android, web, tvos] {
        assert_eq!(
            bare[platform], local[platform],
            "only the Mac has the mcp door"
        );
    }
    let cased = ids(
        &Tool {
            cases: r#""a", "b", "c""#,
            ..ADD
        },
        mcp,
    );
    assert_ne!(
        local[macos], cased[macos],
        "an enum's cases are in the signature"
    );
    let sending = ids(&Tool { sends: true, ..ADD }, mcp);
    assert_ne!(
        local[macos], sending[macos],
        "so is whether the reach sends"
    );
    assert_eq!(local[ios], sending[ios]);
}

/// Enum members in a faced tool's signature are sorted so reordering them
/// keeps the tool signature, face digest and compatibility id on every host,
/// including an iOS face returning `localAuthStatus().state`.
#[test]
fn reordering_an_enums_members_keeps_face_signatures_and_compat_ids() {
    let dir = app("enum-order");
    let manifest = std::fs::read_to_string(dir.join("app.json")).unwrap();
    std::fs::create_dir_all(dir.join("strings")).unwrap();
    std::fs::write(dir.join("strings/en.json"), r#"{"lock":"Unlock."}"#).unwrap();
    let src_pkg = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../packages/local-auth");
    let dst_pkg = dir.join("node_modules/@exact/local-auth");
    std::fs::create_dir_all(&dst_pkg).unwrap();
    for file in ["package.json", "exact.json"] {
        std::fs::copy(src_pkg.join(file), dst_pkg.join(file)).unwrap();
    }
    for platform in ["apple", "android", "web"] {
        std::fs::create_dir_all(dst_pkg.join(platform)).unwrap();
        std::fs::copy(
            src_pkg.join(platform).join("exact.json"),
            dst_pkg.join(platform).join("exact.json"),
        )
        .unwrap();
    }
    let with_face = manifest.replacen(
        '{',
        r#"{"intents":{"tools":{"check":{"title":"Check"}}},"#,
        1,
    );
    std::fs::write(dir.join("app.json"), &with_face).unwrap();

    let eval = |source: &str, grants: &str| {
        std::fs::write(dir.join("app.contract"), source).unwrap();
        let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
        let signature = contract::faces::tool_signature(&plan, 0);
        let face: serde_json::Value = serde_json::from_str(plan.str(plan.tools[0].face)).unwrap();
        let m = Manifest::read(&dir).unwrap();
        let targets: Vec<(serde_json::Value, String)> = TARGETS
            .iter()
            .map(|&(platform, target)| {
                let mut c = compatibility_with_trust(
                    &dir,
                    platform,
                    target,
                    &m,
                    Some(grants),
                    "development",
                )
                .unwrap();
                super::faces(&mut c, &plan, platform, target);
                (c.inputs["faces"].clone(), c.id)
            })
            .collect();
        (signature, face["digest"].clone(), targets)
    };

    let local_auth_source = |kind_cases: &str| {
        format!(
            "use localAuthStatus, LocalAuthStatus from \"@exact/local-auth\"\n\ncomponent A\n  resource auth = localAuthStatus() as shape LocalAuthStatus\n  derive current = auth.state\n  tool check reads \"Check auth state.\" = check\n    returns current\n  action check(kind: enum<{kind_cases}>)\n    let _ = kind\n  view\n    text current\n"
        )
    };
    let (sig_a, digest_a, targets_a) =
        eval(&local_auth_source(r#""b", "a""#), "device.local-auth lock");
    assert_eq!(
        sig_a["parameters"],
        serde_json::json!([["kind", r#"enum<"a","b">"#]])
    );
    assert_eq!(
        sig_a["returns"],
        serde_json::json!(r#"enum<"denied","granted","prompt","unknown">"#)
    );

    // Reorder both the package enum's trailing members and the parameter enum.
    let pkg_json = dst_pkg.join("exact.json");
    let mut decl: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&pkg_json).unwrap()).unwrap();
    decl["shapes"]["LocalAuthStatus"]["state"] = "enum<unknown|denied|prompt|granted>".into();
    std::fs::write(&pkg_json, decl.to_string()).unwrap();

    let (sig_b, digest_b, targets_b) =
        eval(&local_auth_source(r#""a", "b""#), "device.local-auth lock");
    assert_eq!(sig_a, sig_b);
    assert_eq!(digest_a, digest_b);
    assert_eq!(targets_a, targets_b);

    // Adding a member still moves the signature, digest and native compatibility ids.
    let (sig_c, digest_c, targets_c) = eval(
        &local_auth_source(r#""a", "b", "c""#),
        "device.local-auth lock",
    );
    assert_ne!(sig_a, sig_c);
    assert_ne!(digest_a, digest_c);
    for i in [0, 1, 2] {
        assert_ne!(targets_a[i], targets_c[i], "target {i} compiles faces");
    }
    for i in [3, 4] {
        assert_eq!(targets_a[i], targets_c[i], "target {i} compiles no faces");
    }

    // Moving the first member also preserves the signature, digest and compatibility id.
    let app_source = |cases: &str| {
        format!(
            "component A\n  state current: enum<{cases}> = \"unknown\"\n  tool check reads \"Check state.\" = check\n    returns current\n  action check\n    current = \"unknown\"\n  view\n    text current\n"
        )
    };
    let (old_sig, old_digest, old_targets) = eval(
        &app_source(r#""granted", "prompt", "denied", "unknown""#),
        "",
    );
    let (new_sig, new_digest, new_targets) = eval(
        &app_source(r#""unknown", "granted", "prompt", "denied""#),
        "",
    );
    assert_eq!(
        old_sig["returns"],
        serde_json::json!(r#"enum<"denied","granted","prompt","unknown">"#)
    );
    assert_eq!(old_sig, new_sig);
    assert_eq!(old_digest, new_digest);
    assert_eq!(old_targets, new_targets);
}

/// Android build scripts pass `platform = "linux"` with an `*-linux-android`
/// triple while `exact-bake compat` passes `platform = "android"`. Both must
/// produce identical compatibility JSON, faced tools, Android reach, sign-in
/// audiences, privacy-policy and color refusals, and `android-<target>.*`
/// bake output stems (without Linux's `displayName`).
#[test]
fn android_linux_and_android_platform_spellings_agree() {
    let dir = app("android-parity");
    std::fs::create_dir_all(dir.join("strings")).unwrap();
    std::fs::write(
        dir.join("strings/en.json"),
        r#"{"mic":"Records.","bg":"Recording","health":"Reads steps.","lan":"Finds peers."}"#,
    )
    .unwrap();
    let manifest = r#"{"name":"App","icons":[{"src":"assets/a.png"}],"app":{"id":"com.example.app","name":"App"},"privacy_policy":"https://example.com/privacy","intents":{"tools":{"add":{"title":"Add"}}},"deploy":{"origin":"continuous","bundles":"continuous"}}"#;
    std::fs::write(dir.join("app.json"), manifest).unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "component A\n  state n = 0\n  tool add writes \"Add.\" = add\n  action add(by: number)\n    n = n + by\n  view\n    text `${n}` color=\"#112233\"\n",
    )
    .unwrap();
    let grants = "device.microphone mic\ndevice.microphone-background bg\ndevice.health-read health\ndevice.local-network lan\nnet.dns-sd _demo._tcp\nauth.google client.apps.googleusercontent.com";
    let target = "aarch64-linux-android";
    let m = Manifest::read(&dir).unwrap();
    let from_linux =
        super::compatibility_id(&dir, "linux", target, &m, Some(grants), false).unwrap();
    let from_android =
        super::compatibility_id(&dir, "android", target, &m, Some(grants), false).unwrap();
    assert_eq!(from_linux.to_json(), from_android.to_json());
    assert_eq!(from_linux.inputs["platform"], "android");
    assert!(from_linux.inputs["faces"].is_array());
    assert_eq!(
        from_linux.reach["auth"]["signIn"]["audiences"],
        serde_json::json!({"google": ["client.apps.googleusercontent.com"]})
    );
    let perms = from_linux.reach["android"].as_array().unwrap();
    assert!(perms
        .iter()
        .any(|p| p == "android.permission.FOREGROUND_SERVICE_MICROPHONE"));
    assert!(perms
        .iter()
        .any(|p| p == "android.permission.CHANGE_WIFI_MULTICAST_STATE"));
    assert!(from_linux.reach["androidServices"]["capture"].is_object());

    // Without privacy_policy, both spellings refuse Health Connect.
    std::fs::write(
        dir.join("app.json"),
        manifest.replace(r#""privacy_policy":"https://example.com/privacy","#, ""),
    )
    .unwrap();
    let m_no_policy = Manifest::read(&dir).unwrap();
    for platform in ["linux", "android"] {
        let err =
            super::compatibility_id(&dir, platform, target, &m_no_policy, Some(grants), false)
                .unwrap_err();
        assert!(
            err.starts_with("grant-privacy-policy:"),
            "{platform}: {err}"
        );
    }

    // Color and 8-bit canvas refusals apply equally under both spellings.
    std::fs::write(
        dir.join("app.json"),
        r#"{"name":"App","icons":[{"src":"assets/a.png"}],"app":{"id":"com.example.app","name":"App"}}"#,
    )
    .unwrap();
    let m = Manifest::read(&dir).unwrap();
    for (contract, expect) in [
        (
            "component A\n  view\n    box width=4 height=4 background-color=\"color(display-p3 1 0 0)\"\n",
            "outside sRGB",
        ),
        (
            "component A\n  view\n    box width=4 height=4 background-color=\"color(--dci-p3 1 0 0)\"\n",
            "color profile",
        ),
        (
            "component A\n  view\n    canvas surface=dot() width=4 height=4 color-space=\"display-p3\"\n",
            "8-bit sRGB",
        ),
    ] {
        std::fs::write(dir.join("app.contract"), contract).unwrap();
        for platform in ["linux", "android"] {
            let err =
                super::compatibility_id(&dir, platform, target, &m, Some(""), false).unwrap_err();
            assert!(err.contains(expect), "{platform}: {err}");
        }
    }

    // Receipt emission under ("android", target) uses the `android-<target>` stem and omits Linux's displayName.
    std::fs::write(
        dir.join("app.contract"),
        "component A\n  view\n    text \"ok\"\n",
    )
    .unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("app.plan"), plan.encode()).unwrap();
    let mut compat = super::compatibility_id(&dir, "linux", target, &m, Some(""), false).unwrap();
    crate::receipt::emit(
        &mut compat,
        "development",
        &dir,
        ("android", target),
        &m,
        &out,
        &Default::default(),
        None,
    )
    .unwrap();
    assert!(compat.embedded.get("displayName").is_none());
}

#[test]
fn linux_receipt_embeds_host_linux_window() {
    let dir = std::env::temp_dir().join(format!("exact-linux-win-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "component A\n  view\n    text \"ok\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.json"),
        r#"{"name":"Regina","app":{"id":"dev.exact.regina","name":"Regina"},"host":{"linux":{"window":{"width":1100,"height":720,"minWidth":600,"minHeight":400,"keepRunning":true}}}}"#,
    )
    .unwrap();
    let manifest = Manifest::read(&dir).unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    std::fs::write(out.join("app.plan"), plan.encode()).unwrap();
    let target = "x86_64-unknown-linux-gnu";
    let mut compat =
        super::compatibility_id(&dir, "linux", target, &manifest, Some(""), false).unwrap();
    crate::receipt::emit(
        &mut compat,
        "development",
        &dir,
        ("linux", target),
        &manifest,
        &out,
        &Default::default(),
        None,
    )
    .unwrap();
    assert_eq!(compat.embedded["displayName"], "Regina");
    assert_eq!(compat.embedded["window"]["width"], 1100);
    assert_eq!(compat.embedded["window"]["height"], 720);
    assert_eq!(compat.embedded["window"]["minWidth"], 600);
    assert_eq!(compat.embedded["window"]["minHeight"], 400);
    assert_eq!(compat.embedded["window"]["keepRunning"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plain_atoms_admitted_on_web_and_apple_and_guarded_by_cohort() {
    let dir = app("plain-atoms");
    let source = dir.join("app.contract");
    let plain =
        "atom mention prefix=\"@\"\ncomponent App\n  view\n    text \"@ada \" atoms=\"mention\"\n";
    let markdown = plain.replace("atoms=", "markup=\"markdown\" atoms=");
    let manifest = Manifest::read(&dir).unwrap();
    let id = |platform, target| {
        super::compatibility_id(&dir, platform, target, &manifest, Some(""), false)
    };
    std::fs::write(&source, &markdown).unwrap();
    let installed_apple = id("macos", "aarch64-apple-darwin").unwrap();
    assert!(installed_apple.inputs.get("plainAtoms").is_none());
    let web = id("web", "wasm32-unknown-unknown").unwrap();
    assert!(web.inputs.get("plainAtoms").is_none());
    let markdown_bytes = contract::compile_path(&source).unwrap().encode();
    let markdown_graph = crate::receipt::plan_graph(
        &markdown_bytes,
        &installed_apple.inputs,
        "aarch64-apple-darwin",
        &dir,
    )
    .unwrap();
    assert!(markdown_graph["artifacts"][0]["requires"]["plainAtoms"].is_null());

    std::fs::write(&source, plain).unwrap();
    let plan = contract::compile_path(&source).unwrap();
    let bytes = plan.encode();
    // Apple GUI platforms (macOS, iOS, tvOS) admit plain atoms and stamp `plainAtoms: true`
    // on their cohort and update requirements so older Apple binaries cannot take the update.
    crate::web_only::check(&dir, Some("tvos"), "aarch64-apple-tvos", [&plan]).unwrap();
    for (platform, target) in [
        ("macos", "aarch64-apple-darwin"),
        ("ios", "aarch64-apple-ios"),
        ("ios", "aarch64-apple-tvos"),
    ] {
        crate::web_only::check(&dir, Some(platform), target, [&plan]).unwrap();
        let compat = id(platform, target).unwrap();
        assert_eq!(compat.inputs["plainAtoms"], serde_json::json!(true));
        let graph = crate::receipt::plan_graph(&bytes, &compat.inputs, target, &dir).unwrap();
        assert_eq!(
            graph["artifacts"][0]["requires"]["plainAtoms"],
            serde_json::json!(true)
        );
    }
    // An update to a plain-atoms plan against an installed Apple cohort without `plainAtoms`
    // carries `requires.plainAtoms: true`, which the publisher refuses for that cohort.
    let update_graph = crate::receipt::plan_graph(
        &bytes,
        &installed_apple.inputs,
        "aarch64-apple-darwin",
        &dir,
    )
    .unwrap();
    assert_eq!(
        update_graph["artifacts"][0]["requires"]["plainAtoms"],
        serde_json::json!(true)
    );
    // watchOS, Linux, Windows, and Android still refuse plain atoms at bake.
    for (platform, target) in [
        ("watchos", "aarch64-apple-watchos"),
        ("linux", "x86_64-unknown-linux-gnu"),
        ("windows", "x86_64-pc-windows-msvc"),
        ("android", "aarch64-linux-android"),
    ] {
        let error = crate::web_only::check(&dir, Some(platform), target, [&plan]).unwrap_err();
        assert!(
            error.contains("`atoms`") && error.contains(platform),
            "{error}"
        );
    }
    // Web targets admit plain atoms without adding the Apple cohort bit.
    for target in [
        "wasm32-unknown-unknown",
        "x86_64-unknown-linux-gnu",
        "aarch64-apple-darwin",
    ] {
        let compat = id("web", target).unwrap();
        assert!(compat.inputs.get("plainAtoms").is_none());
        let graph = crate::receipt::plan_graph(&bytes, &web.inputs, target, &dir).unwrap();
        assert!(graph["artifacts"][0]["requires"]["plainAtoms"].is_null());
    }
    let _ = std::fs::remove_dir_all(&dir);
}
