//! `exact-bake compat`, the compatibility id on the command line (LLP 1030 D3a).
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

struct App(PathBuf);
impl App {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("exact-bake-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, source: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, source).unwrap();
        path
    }
}
impl Drop for App {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn cargo_rebakes_the_watch_entry_and_its_import_for_generated_hosts() {
    check_watch_rebake(
        "cargo_rebakes_the_watch_entry_and_its_import_for_generated_hosts",
        true,
    );
}

#[test]
fn cargo_rebakes_the_watch_entry_and_its_import_for_handwritten_hosts() {
    check_watch_rebake(
        "cargo_rebakes_the_watch_entry_and_its_import_for_handwritten_hosts",
        false,
    );
}

fn check_watch_rebake(test: &str, generated: bool) {
    if std::env::var_os("EXACT_TEST_WATCH_BAKE").is_some() {
        println!(); // Start the first Cargo directive on its own line after libtest's output.
        if generated {
            exact_bake::host::bake(
                "ios",
                "",
                &exact_bake::host::Shape::APP,
                (),
                false,
                "()",
                "()",
                |_| Some(String::new()),
            );
        } else {
            let app = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
            let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
            let target = std::env::var("TARGET").unwrap();
            println!("cargo:rerun-if-changed=app.json");
            let source = app.join("app.contract");
            let plan = if source.exists() {
                contract::compile_path(&source).unwrap()
            } else {
                contract::compile("component App\n  view\n    text \"PREBUILT\"\n").unwrap()
            };
            let baked = contract::bake(plan, ()).unwrap();
            std::fs::write(out.join("app.plan"), baked.encode()).unwrap();
            let manifest = contract::Manifest::read(&app).unwrap();
            exact_bake::compatibility_id(&app, "ios", &target, &manifest, Some(""), false).unwrap();
        }
        return;
    }

    let mut app = App::new(test);
    app.0 = app.0.canonicalize().unwrap();
    app.write(
        "Cargo.toml",
        "[workspace]\n[package]\nname = 'watch-fixture'\nversion = '0.0.0'\nedition = '2021'\n[lib]\npath = 'lib.rs'\n",
    );
    app.write("lib.rs", "");
    // Reuse this binary as the baker so the fixture only compiles its own crate.
    app.write(
        "build.rs",
        &format!(
            r#"fn main() {{
                let status = std::process::Command::new({:?})
                    .args(["--exact", "{test}", "--nocapture"])
                    .env("EXACT_TEST_WATCH_BAKE", "1")
                    .status().unwrap();
                assert!(status.success());
            }}"#,
            std::env::current_exe().unwrap(),
        ),
    );
    let manifest = r#"{"app":{"id":"com.exact.watch-fixture","name":"Watch fixture"},"rust":false,"deploy":{"store":{"ios":"0"}}}"#;
    let mut with_watch: Value = serde_json::from_str(manifest).unwrap();
    with_watch["watch"] = serde_json::json!({"source":"wrist.contract","component":"Watch"});
    app.write("app.json", &with_watch.to_string());
    let main = app.write(
        "app.contract",
        "component App\n  view\n    text \"PHONE\"\n",
    );
    std::fs::create_dir_all(app.0.join("node_modules/@fixture/caption")).unwrap();
    let package = app.write(
        "node_modules/@fixture/caption/package.json",
        r#"{"name":"@fixture/caption","exports":"./caption.contract"}"#,
    );
    let watch_source = |text: &str| {
        format!("use Caption from \"@fixture/caption\"\ncomponent Watch\n  view\n    view\n      text \"{text}\"\n      Caption()\n")
    };
    let caption_source = |text: &str| format!("component Caption\n  view\n    text \"{text}\"\n");
    let watch = app.write("wrist.contract", &watch_source("WATCH_BEFORE"));
    let caption = "node_modules/@fixture/caption/caption.contract";
    app.write(caption, &caption_source("CAPTION_BEFORE"));

    let build = || {
        let output = Command::new(env!("CARGO"))
            .args(["build", "--offline", "-vv", "--message-format=json"])
            .current_dir(&app.0)
            .env("CARGO_TARGET_DIR", app.0.join("target"))
            .env("EXACT_ASSET_ROOTS", "")
            .env("EXACT_UPDATE_TRUST", "development")
            .env_remove("EXACT_BAKE_OUTPUT")
            .env_remove("EXACT_RUST_BUNDLE")
            .output()
            .unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{stderr}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        let out = stdout
            .lines()
            .filter(|line| line.starts_with('{'))
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|line| line["reason"] == "build-script-executed")
            .expect("Cargo must report the build script's output directory");
        let directives = stdout
            .lines()
            .filter_map(|line| line.strip_prefix("[watch-fixture 0.0.0] cargo:"))
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>();
        (PathBuf::from(out["out_dir"].as_str().unwrap()), directives)
    };
    let assert_text = |out: &Path, expected: &str| {
        let plan = exact_plan::Plan::decode(&std::fs::read(out.join("plans/watch.plan")).unwrap())
            .unwrap();
        assert!(
            plan.strings.iter().any(|text| text == expected),
            "watch plan lacks {expected}"
        );
    };
    let changed = |path: &Path| format!("rerun-if-changed={}", path.display());
    let (out, mut watch_directives) = build();
    assert_text(&out, "WATCH_BEFORE");
    assert_text(&out, "CAPTION_BEFORE");
    app.write("wrist.contract", &watch_source("WATCH_AFTER"));
    assert_text(&build().0, "WATCH_AFTER");
    app.write(caption, &caption_source("CAPTION_AFTER"));
    assert_text(&build().0, "CAPTION_AFTER");
    for _ in 0..2 {
        assert!(build().1.is_empty(), "Cargo reran the unchanged bake");
    }

    assert!(watch_directives.contains(&changed(&watch)));
    assert!(watch_directives.contains(&changed(&app.0.join(caption))));
    assert!(watch_directives.contains(&changed(&package)));
    let graph: Value =
        serde_json::from_slice(&std::fs::read(out.join("artifacts.json")).unwrap()).unwrap();
    assert_eq!(graph["contractSources"], serde_json::json!([main]));
    assert_eq!(
        graph["watchContractSources"],
        serde_json::json!([app.0.join(caption), watch])
    );
    assert!(graph["contractSourceNames"].is_null());
    assert_eq!(
        graph["watchContractSourceNames"],
        serde_json::json!({
            app.0.join(caption).to_string_lossy(): caption,
        })
    );
    app.write("app.json", manifest);
    app.write("app.contract", &watch_source("WATCH_AFTER"));
    let (_, app_directives) = build();
    assert!(app_directives.contains(&changed(&main)));
    watch_directives.remove(&changed(&watch));
    assert_eq!(watch_directives, app_directives);

    if !generated {
        std::fs::remove_file(&main).unwrap();
        assert!(
            !build().1.is_empty(),
            "removing app.contract must trigger a bake"
        );
        assert!(
            build().1.is_empty(),
            "Cargo reran the bake without app.contract"
        );
    }
}

/// Both of a native bake's compiles, the plain one and the one that also
/// projects Forma's Swift names, print the compiler's warnings.
#[test]
fn cargo_bake_prints_the_compilers_warnings() {
    const TEST: &str = "cargo_bake_prints_the_compilers_warnings";
    if std::env::var_os("EXACT_TEST_WARNING_BAKE").is_some() {
        println!(); // Start the first Cargo directive on its own line after libtest's output.
        exact_bake::host::bake(
            "ios",
            "",
            &exact_bake::host::Shape::APP,
            (),
            false,
            "()",
            "()",
            |_| Some(String::new()),
        );
        return;
    }

    let mut app = App::new(TEST);
    app.0 = app.0.canonicalize().unwrap();
    app.write(
        "Cargo.toml",
        "[workspace]\n[package]\nname = 'warning-fixture'\nversion = '0.0.0'\nedition = '2021'\n[lib]\npath = 'lib.rs'\n",
    );
    app.write("lib.rs", "");
    app.write(
        "build.rs",
        &format!(
            r#"fn main() {{
                let status = std::process::Command::new({:?})
                    .args(["--exact", "{TEST}", "--nocapture"])
                    .env("EXACT_TEST_WARNING_BAKE", "1")
                    .status().unwrap();
                assert!(status.success());
            }}"#,
            std::env::current_exe().unwrap(),
        ),
    );
    app.write(
        "app.json",
        r#"{"app":{"id":"com.exact.warning-fixture","name":"Warning fixture"},"rust":false,"host":{"ios":{},"linux":{}}}"#,
    );
    app.write(
        "app.contract",
        "component App\n  view\n    column\n      image \"symbol:sf/flag.2.crossed\"\n",
    );
    for swift in ["0", "1"] {
        let output = Command::new(env!("CARGO"))
            .args(["build", "--offline", "-vv"])
            .current_dir(&app.0)
            .env("CARGO_TARGET_DIR", app.0.join("target"))
            .env("EXACT_ASSET_ROOTS", "")
            .env("EXACT_UPDATE_TRUST", "development")
            .env("EXACT_FORMA_SWIFT", swift)
            .env_remove("EXACT_BAKE_OUTPUT")
            .env_remove("EXACT_RUST_BUNDLE")
            .output()
            .unwrap();
        let said =
            String::from_utf8(output.stdout).unwrap() + &String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{said}");
        let warned: Vec<&str> = said
            .lines()
            .filter_map(|line| line.strip_prefix("[warning-fixture 0.0.0] cargo:warning="))
            .filter(|line| line.contains(" warning [lower-symbol-platform] "))
            .collect();
        assert_eq!(warned.len(), 1, "EXACT_FORMA_SWIFT={swift}: {said}");
        let (location, detail) = warned[0]
            .split_once(" warning [lower-symbol-platform] ")
            .unwrap_or_else(|| panic!("missing warning header: {}", warned[0]));
        assert!(
            location.starts_with(&format!("{}:4:", app.0.join("app.contract").display())),
            "{}",
            warned[0]
        );
        assert!(detail.contains("ships linux ("), "{}", warned[0]);
    }
}

#[test]
fn help_succeeds_without_reading_or_changing_files() {
    let app = App::new("help");
    for command in [None, Some("compat")] {
        for flag in ["--help", "-h"] {
            let mut process = Command::new(env!("CARGO_BIN_EXE_exact-bake"));
            process
                .args(command)
                .arg(flag)
                .current_dir(Path::new(&app.0));
            let output = process.output().unwrap();
            assert!(output.status.success(), "{command:?} {flag}: {output:?}");
            let text = String::from_utf8(output.stdout).unwrap();
            assert!(text.starts_with("usage:"), "{text}");
            assert!(text.contains("exact-bake compat"), "{text}");
        }
    }
    assert_eq!(std::fs::read_dir(&app.0).unwrap().count(), 0);
}

#[test]
fn compat_cli_validates_all_options_before_reading_the_manifest() {
    let app = App::new("compat-args");
    let manifest = r#"{"app":{"id":"com.exact.cli-args","name":"CLI args"},"deploy":{"store":{"ios":"0","macos":"0","linux":"0","web":"0"}}}"#;
    app.write("app.json", manifest);
    std::fs::create_dir_all(app.0.join("gpu/shaders")).unwrap();
    app.write(
        "gpu/shaders/fixture.wgsl",
        "@compute @workgroup_size(1) fn main() {}",
    );
    // The filesystem helper this process checked, named to each child as the bake names it to
    // its own Bun calls: the children are about their options, not about checking the helper
    let helper = exact_bake::bun()
        .get_envs()
        .find(|(name, _)| *name == "EXACT_FILESYSTEM_HELPER")
        .and_then(|(_, value)| value.map(std::ffi::OsStr::to_owned));
    let run = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_exact-bake"));
        if let Some(helper) = &helper {
            command.env("EXACT_FILESYSTEM_HELPER", helper);
        }
        command
            .arg("compat")
            .args(args)
            .current_dir(&app.0)
            .env("EXACT_UPDATE_TRUST", "development")
            .env_remove("OUT_DIR")
            .output()
            .unwrap()
    };
    for (platform, target) in [
        ("web", "wasm32-unknown-unknown"),
        ("macos", "aarch64-apple-darwin"),
        ("ios", "aarch64-apple-ios"),
        ("linux", "x86_64-unknown-linux-gnu"),
    ] {
        let result = run(&[".", "--json", "--target", target, "--platform", platform]);
        assert!(result.status.success(), "{result:?}");
        assert!(result.stderr.is_empty());
        let json: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(json["inputs"]["platform"], platform);
        assert_eq!(json["target"], target);
        assert_eq!(json["inputs"]["gpuSurfaces"][0]["name"], "fixture");
        assert!(json["inputs"]["gpuSurfaces"][0]["interface"].is_string());
        let plain = run(&[".", "--platform", platform, "--target", target]);
        assert!(plain.status.success(), "{plain:?}");
        assert_eq!(
            String::from_utf8(plain.stdout).unwrap().trim(),
            json["id"].as_str().unwrap()
        );
    }
    let default = run(&[".", "--platform", "web", "--json"]);
    assert!(default.status.success(), "{default:?}");
    let json: Value = serde_json::from_slice(&default.stdout).unwrap();
    assert_eq!(
        json["target"],
        format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS)
    );
    assert_eq!(
        std::fs::read_to_string(app.0.join("app.json")).unwrap(),
        manifest
    );
    for (javascript, rust) in [
        ("", ""),
        ("net.fetch https://api.example", "fs.read app:/data"),
    ] {
        let result = run(&[
            ".",
            "--platform",
            "ios",
            "--grants",
            javascript,
            "--rust-grants",
            rust,
            "--json",
        ]);
        assert!(result.status.success(), "{result:?}");
        let json: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(json["inputs"]["javascriptGrants"], javascript);
        assert_eq!(json["inputs"]["rustGrants"], rust);
        for grant in [javascript, rust] {
            assert!(json["inputs"]["grantCeiling"]
                .as_str()
                .unwrap()
                .contains(grant));
        }
    }

    app.write("app.json", "invalid JSON");
    for args in [
        vec![],
        vec![""],
        vec!["."],
        vec![".", "--platform"],
        vec![".", "--platform", "unknown"],
        vec![".", "--platform", "web", "--unknown"],
        vec![".", "--platform", "web", "extra"],
        vec![".", "--platform", "web", "--platform", "ios"],
        vec![".", "--platform", "web", "--target"],
        vec![".", "--platform", "web", "--target", "--json"],
        vec![".", "--platform", "web", "--target", ""],
        vec![".", "--platform", "web", "--target", "a", "--target", "b"],
        vec![".", "--platform", "web", "--host"],
        vec![".", "--platform", "web", "--host", "--json"],
        vec![".", "--platform", "web", "--host", ""],
        vec![".", "--platform", "web", "--host", "a", "--host", "b"],
        vec![".", "--platform", "web", "--host-features"],
        vec![".", "--platform", "web", "--host-features", "--json"],
        vec![
            ".",
            "--platform",
            "web",
            "--host-features",
            "a",
            "--host-features",
            "b",
        ],
        vec![".", "--platform", "web", "--build-host"],
        vec![".", "--platform", "web", "--build-host", "--json"],
        vec![".", "--platform", "web", "--build-host", ""],
        vec![".", "--platform", "web", "--target-cfg"],
        vec![".", "--platform", "web", "--target-cfg", "--json"],
        vec![".", "--platform", "web", "--target-cfg", ""],
        vec![".", "--platform", "web", "--links-overrides"],
        vec![".", "--platform", "web", "--links-overrides", "--json"],
        vec![".", "--platform", "web", "--links-overrides", ""],
        vec![
            ".",
            "--platform",
            "web",
            "--build-host",
            "a",
            "--build-host",
            "b",
        ],
        vec![".", "--platform", "web", "--whole-lock", "--whole-lock"],
        vec![".", "--platform", "web", "--json", "--json"],
        vec![".", "--platform", "web", "--grants"],
        vec![".", "--platform", "web", "--grants", "--json"],
        vec![".", "--platform", "web", "--grants", "", "--grants", ""],
        vec![".", "--platform", "web", "--rust-grants", ""],
        vec![".", "--platform", "web", "--grants", "", "--rust-grants"],
        vec![
            ".",
            "--platform",
            "web",
            "--grants",
            "",
            "--rust-grants",
            "--json",
        ],
    ] {
        let result = run(&args);
        assert_eq!(result.status.code(), Some(2), "{args:?}: {result:?}");
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).starts_with("usage: exact-bake compat "));
    }
    assert_eq!(
        std::fs::read_to_string(app.0.join("app.json")).unwrap(),
        "invalid JSON"
    );
    assert_eq!(std::fs::read_dir(&app.0).unwrap().count(), 2);
}

#[test]
fn versions_default_only_when_unset_and_do_not_change_the_cohort() {
    let app = App::new("version");
    app.write(
        "app.json",
        r#"{"app":{"id":"com.exact.version","name":"Version"}}"#,
    );
    let run = |version: Option<&str>, build: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_exact-bake"));
        command
            .args(["compat", ".", "--platform", "web", "--json"])
            .current_dir(&app.0)
            .env("EXACT_UPDATE_TRUST", "development")
            .env_remove("OUT_DIR")
            .env_remove("EXACT_VERSION")
            .env_remove("EXACT_BUILD_NUMBER");
        if let Some(v) = version {
            command.env("EXACT_VERSION", v);
        }
        if let Some(v) = build {
            command.env("EXACT_BUILD_NUMBER", v);
        }
        let result = command.output().unwrap();
        assert!(result.status.success(), "{result:?}");
        serde_json::from_slice::<Value>(&result.stdout).unwrap()
    };
    let default = run(None, None);
    assert_eq!(default["embedded"]["version"], "0.1.0");
    assert_eq!(default["embedded"]["buildNumber"], "1");
    for (version, build) in [("2.3.4", "56"), ("", "")] {
        let changed = run(Some(version), Some(build));
        assert_eq!(changed["embedded"]["version"], version);
        assert_eq!(changed["embedded"]["buildNumber"], build);
        assert_eq!(changed["id"], default["id"]);
        assert_eq!(changed["inputs"], default["inputs"]);
    }
}

#[test]
fn compat_uses_recorded_settings_instead_of_its_own_environment() {
    let app = App::new("preload-settings");
    app.write("app.json", r#"{"app":{"id":"test.preload-settings","name":"Settings"},"deploy":{"store":{"ios":"0","linux":"0","web":"0"}},"env":[{"name":"EONE_API","launch":true},"EONE_NOTE"],"preload":{"feed":{"url":"{env:EONE_API}/feed","headers":{"X-Note":"{env:EONE_NOTE}"}}}}"#);
    let settings = serde_json::json!({
        "EONE_API":{"value":"https://built.example","source":"default","launch":true},
        "EONE_NOTE":{"value":"built","source":"environment"}
    })
    .to_string();
    for platform in ["ios", "linux", "web"] {
        let output = Command::new(env!("CARGO_BIN_EXE_exact-bake"))
            .args([
                "compat",
                ".",
                "--platform",
                platform,
                "--grants",
                "net.fetch https:",
                "--settings",
                &settings,
                "--json",
            ])
            .current_dir(&app.0)
            .env("EXACT_UPDATE_TRUST", "development")
            .env("EONE_API", "https://unrelated.example")
            .env_remove("OUT_DIR")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let compat: Value = serde_json::from_slice(&output.stdout).unwrap();
        let preload = &compat["inputs"]["preload"][0];
        assert_eq!(
            preload["headers"][0][1],
            serde_json::json!([["literal", "built"]])
        );
        assert_eq!(
            preload["url"],
            if platform == "web" {
                serde_json::json!([["literal", "https://built.example/feed"]])
            } else {
                serde_json::json!([
                    ["env", "EONE_API", "https://built.example"],
                    ["literal", "/feed"]
                ])
            }
        );
    }
}

#[test]
fn android_compat_uses_the_merged_permissions_after_package_resolution() {
    let app = App::new("merged-permissions");
    let network = "android.permission.ACCESS_NETWORK_STATE";
    let capture = "android.permission.DETECT_SCREEN_CAPTURE";
    let installed = [network, capture];
    let device = app.0.join("node_modules/@exact/device");
    std::fs::create_dir_all(&device).unwrap();
    std::fs::write(device.join("exact.json"), r#"{"kind":"interface","name":"@exact/device","version":"1.0.0","grants":[],"shapes":{"BatteryManager":{"level":"number"}},"names":[{"source":"getBattery","live":true,"answers":"BatteryManager","substitute":{"default":{"level":1}}}],"views":[],"hatches":[]}"#).unwrap();
    std::fs::write(device.join("package.json"), r#"{"name":"@exact/device","exports":{"contract":"./exact.json","default":"./exact.json"}}"#).unwrap();
    let provider = app.0.join("node_modules/@fixture/provider/android");
    std::fs::create_dir_all(&provider).unwrap();
    std::fs::write(
        provider.join("../package.json"),
        r#"{"name":"@fixture/provider","exports":{"./android":"./android/exact.json"}}"#,
    )
    .unwrap();
    std::fs::write(provider.join("exact.json"), serde_json::json!({"kind":"implementation","implements":"@exact/device@^1.0","platform":"android","targets":["android"],"sources":{"kotlin":["."]},"class":"capture.Module","manifest":{"permissions":installed}}).to_string()).unwrap();
    app.write(
        "package.json",
        r#"{"dependencies":{"@exact/device":"1.0.0"}}"#,
    );
    let bake = |imports: bool, declared: &[&str], merged: &[&str]| {
        app.write("app.json", &serde_json::json!({"app":{"id":"com.example.capture","name":"Capture"},"implementations":{"@exact/device":{"android":"@fixture/provider/android"}},"host":{"android":{"permissions":declared}}}).to_string());
        let view = if imports {
            "use getBattery, BatteryManager from \"@exact/device\"\ncomponent App\n  resource battery = getBattery() as shape BatteryManager else empty(level=-1)\n  view\n    text \"battery\"\n"
        } else {
            "component App\n  view\n    text \"battery\"\n"
        };
        app.write("app.contract", view);
        let result = Command::new(env!("CARGO_BIN_EXE_exact-bake"))
            .arg("compat")
            .arg(&app.0)
            .args([
                "--target",
                "aarch64-linux-android",
                "--platform",
                "android",
                "--json",
            ])
            .env(
                "EXACT_ANDROID_MANIFEST_PERMISSIONS",
                serde_json::to_string(merged).unwrap(),
            )
            .env_remove("OUT_DIR")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<Value>(&result.stdout).unwrap()
    };
    let implicit = bake(true, &[], &installed);
    let repeated = bake(true, &installed, &installed);
    std::fs::write(
        device.join("package.json"),
        r#"{"name":"@exact/device","exports":{".":"./exact.json"}}"#,
    )
    .unwrap();
    let bound = bake(true, &installed, &installed);
    let dropped = bake(false, &installed, &installed);
    assert_eq!(
        bound["inputs"]["capabilities"],
        dropped["inputs"]["capabilities"]
    );
    let removed = bake(false, &[network], &[network]);
    assert_ne!(removed["id"], dropped["id"]);
    assert_eq!(
        removed["inputs"]["androidLinked"]["permissions"],
        serde_json::json!([network])
    );
    assert_eq!(implicit["id"], repeated["id"]);
    for compat in [&implicit, &repeated, &dropped] {
        assert_eq!(
            compat["inputs"]["androidLinked"]["permissions"],
            serde_json::json!(installed)
        );
        assert_eq!(
            compat["inputs"]["capabilities"],
            implicit["inputs"]["capabilities"]
        );
    }
}

#[test]
fn android_bake_output_uses_android_stem_for_linux_and_android_platform_flags() {
    let app = App::new("android-stem");
    app.write(
        "app.json",
        r#"{"app":{"id":"com.example.stem","name":"Stem"}}"#,
    );
    app.write("app.contract", "component App\n  view\n    text \"ok\"\n");
    let plan = contract::compile_path(&app.0.join("app.contract"))
        .unwrap()
        .encode();
    let target = "aarch64-linux-android";
    let mut outputs = Vec::new();
    for platform in ["linux", "android"] {
        let out = app.0.join(format!("out-{platform}"));
        let bake_out = app.0.join(format!("bake-{platform}"));
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("app.plan"), &plan).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_exact-bake"))
            .arg("compat")
            .arg(&app.0)
            .args(["--platform", platform, "--target", target, "--json"])
            .env("OUT_DIR", &out)
            .env("EXACT_BAKE_OUTPUT", &bake_out)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{platform}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        for suffix in [".json", ".plan", ".artifacts.json"] {
            assert!(
                bake_out.join(format!("android-{target}{suffix}")).is_file(),
                "{platform}: missing android-{target}{suffix}"
            );
            assert!(
                !bake_out.join(format!("linux-{target}{suffix}")).exists(),
                "{platform}: unexpected linux-{target}{suffix}"
            );
        }
        let stdout: Value = serde_json::from_slice(&result.stdout).expect("pure JSON stdout");
        let written: Value = serde_json::from_slice(
            &std::fs::read(bake_out.join(format!("android-{target}.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(stdout, written);
        assert!(written["embedded"].get("displayName").is_none());
        outputs.push(written);
    }
    assert_eq!(outputs[0], outputs[1]);
}

#[test]
fn android_plan_graph_requires_bound_package_manifest_and_app_permissions() {
    let app = App::new("android-graph-permissions");
    let network = "android.permission.ACCESS_NETWORK_STATE";
    let capture = "android.permission.DETECT_SCREEN_CAPTURE";
    let device = app.0.join("node_modules/@exact/device");
    std::fs::create_dir_all(&device).unwrap();
    std::fs::write(
        device.join("exact.json"),
        r#"{"kind":"interface","name":"@exact/device","version":"1.0.0","grants":[],"shapes":{"BatteryManager":{"level":"number"}},"names":[{"source":"getBattery","live":true,"answers":"BatteryManager","substitute":{"default":{"level":1}}}],"views":[],"hatches":[]}"#,
    )
    .unwrap();
    std::fs::write(
        device.join("package.json"),
        r#"{"name":"@exact/device","exports":{"contract":"./exact.json","default":"./exact.json"}}"#,
    )
    .unwrap();
    let provider = app.0.join("node_modules/@fixture/provider/android");
    std::fs::create_dir_all(&provider).unwrap();
    std::fs::write(
        provider.join("../package.json"),
        r#"{"name":"@fixture/provider","exports":{"./android":"./android/exact.json"}}"#,
    )
    .unwrap();
    app.write(
        "package.json",
        r#"{"dependencies":{"@exact/device":"1.0.0"}}"#,
    );
    let target = "aarch64-linux-android";
    let run_graph = |imports: bool,
                     provider_manifest: Value,
                     app_permissions: &[&str],
                     override_impl: bool| {
        std::fs::write(
            provider.join("exact.json"),
            serde_json::json!({
                "kind": "implementation",
                "implements": "@exact/device@^1.0",
                "platform": "android",
                "targets": ["android"],
                "sources": { "kotlin": ["."] },
                "class": "capture.Module",
                "manifest": provider_manifest,
            })
            .to_string(),
        )
        .unwrap();
        let mut manifest = serde_json::json!({
            "app": { "id": "com.example.perms", "name": "Perms" },
            "host": { "android": { "permissions": app_permissions } },
        });
        if override_impl {
            manifest["implementations"] = serde_json::json!({
                "@exact/device": { "android": "@fixture/provider/android" }
            });
        }
        app.write("app.json", &manifest.to_string());
        let contract = if imports {
            "use getBattery, BatteryManager from \"@exact/device\"\ncomponent App\n  resource battery = getBattery() as shape BatteryManager else empty(level=-1)\n  view\n    text \"battery\"\n"
        } else {
            "component App\n  view\n    text \"battery\"\n"
        };
        app.write("app.contract", contract);
        let plan = contract::compile_path(&app.0.join("app.contract"))
            .unwrap()
            .encode();
        let plan_path = app.0.join("out.plan");
        let compat_path = app.0.join("compat.json");
        std::fs::write(&plan_path, &plan).unwrap();
        std::fs::write(
            &compat_path,
            serde_json::json!({
                "inputs": {
                    "app": "com.example.perms",
                    "platform": "android",
                    "grantCeiling": "",
                    "androidLinked": { "uses": [], "extensions": ["device"], "permissions": [] }
                }
            })
            .to_string(),
        )
        .unwrap();
        Command::new(env!("CARGO_BIN_EXE_exact-bake"))
            .arg("graph")
            .arg(&plan_path)
            .arg(&compat_path)
            .arg(target)
            .arg(&app.0)
            .env_remove("OUT_DIR")
            .output()
            .unwrap()
    };

    // Initially no manifest permissions on the bound package or app.
    let initial = run_graph(true, serde_json::json!({}), &[], true);
    assert!(
        initial.status.success(),
        "{}",
        String::from_utf8_lossy(&initial.stderr)
    );
    let initial_graph: Value = serde_json::from_slice(&initial.stdout).unwrap();
    assert_eq!(
        initial_graph["artifacts"][0]["requires"]["androidPermissions"],
        serde_json::json!([])
    );

    // Adding ACCESS_NETWORK_STATE only to the bound package's Android exact.json requires it on app.plan.
    let added = run_graph(
        true,
        serde_json::json!({ "permissions": [network] }),
        &[],
        true,
    );
    assert!(
        added.status.success(),
        "{}",
        String::from_utf8_lossy(&added.stderr)
    );
    let added_graph: Value = serde_json::from_slice(&added.stdout).unwrap();
    assert_eq!(
        added_graph["artifacts"][0]["requires"]["androidPermissions"],
        serde_json::json!([network])
    );

    // App-declared host.android.permissions merges and deduplicates with the bound package's permissions.
    let both = run_graph(
        true,
        serde_json::json!({ "permissions": [network] }),
        &[capture, network],
        true,
    );
    assert!(
        both.status.success(),
        "{}",
        String::from_utf8_lossy(&both.stderr)
    );
    let both_graph: Value = serde_json::from_slice(&both.stdout).unwrap();
    assert_eq!(
        both_graph["artifacts"][0]["requires"]["androidPermissions"],
        serde_json::json!([network, capture])
    );

    // Dropping the package import drops the bound package's permission while keeping host.android.permissions.
    let unbound = run_graph(
        false,
        serde_json::json!({ "permissions": [network] }),
        &[capture],
        true,
    );
    assert!(
        unbound.status.success(),
        "{}",
        String::from_utf8_lossy(&unbound.stderr)
    );
    let unbound_graph: Value = serde_json::from_slice(&unbound.stdout).unwrap();
    assert_eq!(
        unbound_graph["artifacts"][0]["requires"]["androidPermissions"],
        serde_json::json!([capture])
    );

    // Tier-3 carried Android implementation inside the interface package itself is also resolved.
    std::fs::create_dir_all(device.join("android")).unwrap();
    std::fs::write(
        device.join("package.json"),
        r#"{"name":"@exact/device","exports":{".":"./exact.json","./android":"./android/exact.json"}}"#,
    )
    .unwrap();
    std::fs::write(
        device.join("android/exact.json"),
        serde_json::json!({
            "kind": "implementation",
            "implements": "@exact/device",
            "platform": "android",
            "targets": ["android"],
            "sources": { "kotlin": ["."] },
            "class": "exact.device.DeviceModule",
            "manifest": { "permissions": [network] }
        })
        .to_string(),
    )
    .unwrap();
    let carried = run_graph(true, serde_json::json!({}), &[], false);
    assert!(
        carried.status.success(),
        "{}",
        String::from_utf8_lossy(&carried.stderr)
    );
    let carried_graph: Value = serde_json::from_slice(&carried.stdout).unwrap();
    assert_eq!(
        carried_graph["artifacts"][0]["requires"]["androidPermissions"],
        serde_json::json!([network])
    );

    // Malformed manifest.permissions refuses loudly instead of silently dropping permissions.
    let bad = run_graph(
        true,
        serde_json::json!({ "permissions": "android.permission.ACCESS_NETWORK_STATE" }),
        &[],
        true,
    );
    assert!(
        !bad.status.success(),
        "expected non-array permissions to fail"
    );
}

#[test]
fn graph_validates_named_live_activity_entries_and_rejects_mismatched_entries() {
    let dir = App::new("activity-graph");
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/activity-fixture");
    let manifest = contract::Manifest::read(&app).unwrap();
    let entries = contract::snapshot::compile_entries(&app, &manifest).unwrap();
    let departure_path = dir.0.join("departure.plan");
    std::fs::write(&departure_path, entries["departure"].plan.encode()).unwrap();

    let compat_out = Command::new(env!("CARGO_BIN_EXE_exact-bake"))
        .args([
            "compat",
            app.to_str().unwrap(),
            "--platform",
            "ios",
            "--target",
            "aarch64-apple-ios",
            "--json",
        ])
        .env_remove("OUT_DIR")
        .output()
        .unwrap();
    assert!(
        compat_out.status.success(),
        "{}",
        String::from_utf8_lossy(&compat_out.stderr)
    );
    let compat_path = dir.0.join("compat.json");
    std::fs::write(&compat_path, &compat_out.stdout).unwrap();

    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_exact-bake"))
            .arg("graph")
            .arg(&departure_path)
            .arg(&compat_path)
            .arg("aarch64-apple-ios")
            .arg(&app)
            .args(extra)
            .env_remove("OUT_DIR")
            .output()
            .unwrap()
    };

    for extra in [&[][..], &["--entry", "departure"][..]] {
        let out = run(extra);
        assert!(
            out.status.success(),
            "extra={extra:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let graph: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(graph["entry"], "departure");
        assert_eq!(
            graph["artifacts"][0]["requires"]["app"],
            "com.exact.activityfixture"
        );
    }

    // Main-app check and mismatched/undeclared entries must still refuse.
    for (extra, needle) in [
        (&["--entry", ""][..], "WrongEntry"),
        (&["--entry", "alert"][..], "WrongEntry"),
        (&["--entry", "unknown"][..], "unknown entry"),
    ] {
        let out = run(extra);
        assert!(!out.status.success(), "expected failure for {extra:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(needle), "extra={extra:?}: {stderr}");
    }
}

#[path = "../../update/tests/it/repeated.rs"]
mod repeated;

/// `exact-bake verify-head` with framed `request` and `frames`: its replies, or its stderr when it fails.
fn verify_head(request: &str, frames: &[&[u8]]) -> Result<Vec<Value>, String> {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_exact-bake"))
        .arg("verify-head")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        stdin
            .write_all(&(request.len() as u32).to_be_bytes())
            .unwrap();
        stdin.write_all(request.as_bytes()).unwrap();
        for frame in frames {
            stdin
                .write_all(&(frame.len() as u32).to_be_bytes())
                .unwrap();
            stdin.write_all(frame).unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    if !out.status.success() {
        return Err(String::from_utf8(out.stderr).unwrap());
    }
    Ok(String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect())
}

#[test]
fn verify_head_accepts_composite_and_refuses_mixed_wrapped_or_mismatched() {
    let fixture: Value = serde_json::from_slice(include_bytes!(
        "../../update/tests/it/fixtures/trust/bun-composite-head.json"
    ))
    .unwrap();
    let key_id = fixture["keyId"].as_str().unwrap();
    let pub_key = fixture["publicKey"].as_str().unwrap();
    let head_str = fixture["head"].as_str().unwrap();
    let head_json: Value = serde_json::from_str(head_str).unwrap();
    let wrapped = serde_json::json!({ "$serde_json::private::RawValue": head_str }).to_string();
    let ed_head = include_bytes!("../../update/tests/it/fixtures/publisher/exact.json");

    let run_raw = |app: &str,
                   channel: &str,
                   cohort: &str,
                   trust: &str,
                   keys: &str,
                   frames: &[&[u8]]|
     -> Vec<Value> {
        let req = format!(
            r#"{{"app":{},"channel":{},"compatibilityId":{},"keys":{keys},"trust":{}}}"#,
            serde_json::json!(app),
            serde_json::json!(channel),
            serde_json::json!(cohort),
            serde_json::json!(trust),
        );
        verify_head(&req, frames).unwrap()
    };
    let run_with_trust =
        |app: &str, channel: &str, cohort: &str, trust: &str, keys: Value, frames: &[&[u8]]| {
            run_raw(app, channel, cohort, trust, &keys.to_string(), frames)
        };
    let run = |keys: Value, frames: &[&[u8]]| -> Vec<Value> {
        run_with_trust(
            head_json["app"]["id"].as_str().unwrap(),
            head_json["stream"]["channel"].as_str().unwrap(),
            head_json["stream"]["compatibilityId"].as_str().unwrap(),
            "production",
            keys,
            frames,
        )
    };

    // Valid composite head accepts; a member named like serde_json's raw-value token is an
    // ordinary member, so the wrapped head names no `exact` major; a foreign Ed25519 head is
    // refused as foreignApp.
    let replies = run(
        serde_json::json!({ key_id: pub_key }),
        &[head_str.as_bytes(), wrapped.as_bytes(), ed_head],
    );
    assert_eq!(replies[0]["authenticated"], true, "{:?}", replies[0]);
    assert_eq!(
        replies[1]["problem"], "the envelope declares no `exact` major",
        "{:?}",
        replies[1]
    );
    assert_eq!(replies[2]["foreignApp"], true, "{:?}", replies[2]);

    // Development trust with a composite root refuses an unsigned head; Ed25519 still admits it.
    let mut unsigned_json = head_json.clone();
    unsigned_json.as_object_mut().unwrap().remove("signature");
    let unsigned_str = unsigned_json.to_string();
    let dev_comp_replies = run_with_trust(
        head_json["app"]["id"].as_str().unwrap(),
        head_json["stream"]["channel"].as_str().unwrap(),
        head_json["stream"]["compatibilityId"].as_str().unwrap(),
        "development",
        serde_json::json!({ key_id: pub_key }),
        &[unsigned_str.as_bytes(), head_str.as_bytes()],
    );
    assert_eq!(
        dev_comp_replies[0]["problem"],
        "the head is unsigned and this binary carries keys"
    );
    assert_eq!(dev_comp_replies[1]["authenticated"], true);

    let dev_ed_replies = run_with_trust(
        head_json["app"]["id"].as_str().unwrap(),
        head_json["stream"]["channel"].as_str().unwrap(),
        head_json["stream"]["compatibilityId"].as_str().unwrap(),
        "development",
        serde_json::json!({ key_id: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=" }),
        &[unsigned_str.as_bytes()],
    );
    assert_eq!(dev_ed_replies[0]["authenticated"], false);

    // Composite head under Ed25519 root is refused at parse time (even on wrong channel/cohort).
    let ed_replies = run_with_trust(
        head_json["app"]["id"].as_str().unwrap(),
        "other-channel",
        "0".repeat(32).as_str(),
        "production",
        serde_json::json!({ key_id: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=" }),
        &[head_str.as_bytes()],
    );
    assert_eq!(
        ed_replies[0]["problem"],
        "the signature carries no ed25519 member"
    );

    // Bare Ed25519 key with non-canonical padding bits keeps origin/main acceptance in verify-head.
    let caltrain_json: Value = serde_json::from_slice(ed_head).unwrap();
    let caltrain_pub =
        include_str!("../../update/tests/it/fixtures/publisher/caltrain-2026.pub").trim();
    let non_canon_pub = format!("{}mKR=", &caltrain_pub[..caltrain_pub.len() - 4]);
    let caltrain_replies = run_with_trust(
        caltrain_json["app"]["id"].as_str().unwrap(),
        caltrain_json["stream"]["channel"].as_str().unwrap(),
        caltrain_json["stream"]["compatibilityId"].as_str().unwrap(),
        "production",
        serde_json::json!({ "caltrain-2026": non_canon_pub }),
        &[ed_head],
    );
    assert_eq!(
        caltrain_replies[0]["authenticated"], true,
        "{:?}",
        caltrain_replies[0]
    );

    // Mixed keys root is refused naming both ids and kinds.
    let mixed_replies = run(
        serde_json::json!({
            "a": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
            key_id: pub_key
        }),
        &[head_str.as_bytes()],
    );
    let problem = mixed_replies[0]["problem"].as_str().unwrap();
    assert!(problem.contains("holds keys of two kinds"), "{problem}");
    assert!(problem.contains("\"a\" is Ed25519"), "{problem}");
    assert!(
        problem.contains(&format!("\"{key_id}\" is MLDSA65-Ed25519-SHA512")),
        "{problem}"
    );

    let request = |app: &str, channel: &str, cohort: &str, keys: &str| {
        format!(
            r#"{{"app":{},"channel":{},"compatibilityId":{},"keys":{keys},"trust":"production"}}"#,
            serde_json::json!(app),
            serde_json::json!(channel),
            serde_json::json!(cohort),
        )
    };
    let refused_request = |request: &str| verify_head(request, &[]).unwrap_err();
    let head_app = head_json["app"]["id"].as_str().unwrap();
    let head_channel = head_json["stream"]["channel"].as_str().unwrap();
    let head_cohort = head_json["stream"]["compatibilityId"].as_str().unwrap();
    let caltrain_app = caltrain_json["app"]["id"].as_str().unwrap();
    let caltrain_channel = caltrain_json["stream"]["channel"].as_str().unwrap();
    let caltrain_cohort = caltrain_json["stream"]["compatibilityId"].as_str().unwrap();

    // A request whose key table repeats an id fails whatever the kinds or spellings, and so
    // does one whose key table is not an object of strings.
    let ed_zero = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    for keys_json in [
        format!(r#"{{"release":"{pub_key}","release":"{ed_zero}"}}"#),
        format!(r#"{{"release":"{ed_zero}","release":"{pub_key}"}}"#),
        format!(r#"{{"release":"{pub_key}","\u0072elease":"{ed_zero}"}}"#),
        format!(r#"{{"release":"{pub_key}","release":"{pub_key}"}}"#),
        format!(r#"{{"release":"{ed_zero}","release":"{caltrain_pub}"}}"#),
    ] {
        let stderr = refused_request(&request(head_app, head_channel, head_cohort, &keys_json));
        assert!(
            stderr.contains("invalid request: the member name \"release\" repeats"),
            "{keys_json}: {stderr}"
        );
    }
    let stderr = refused_request(&request(head_app, head_channel, head_cohort, r#"{"a":0}"#));
    assert!(stderr.contains("invalid request"), "{stderr}");

    // Every member name is literal: one spelled like serde_json's raw-value token is an
    // ordinary key id, never a wrapper around another table.
    let raw_value = "$serde_json::private::RawValue";
    let wrapped_table = |key: &str| {
        let inner = serde_json::json!({ key_id: key, "caltrain-2026": key }).to_string();
        serde_json::json!({ raw_value: inner }).to_string()
    };
    for (key, app, channel, cohort, frame) in [
        (
            pub_key,
            head_app,
            head_channel,
            head_cohort,
            head_str.as_bytes(),
        ),
        (
            caltrain_pub,
            caltrain_app,
            caltrain_channel,
            caltrain_cohort,
            &ed_head[..],
        ),
    ] {
        let replies = run_raw(
            app,
            channel,
            cohort,
            "production",
            &wrapped_table(key),
            &[frame],
        );
        let problem = replies[0]["problem"].as_str().unwrap();
        assert!(
            problem.starts_with(&format!("the verification key {raw_value} is not base64")),
            "{problem}"
        );
    }
    // Installed binaries read compat.json with the same reader.
    let ed_envelope = exact_update::Envelope::parse(ed_head).unwrap();
    for keys in [
        wrapped_table(caltrain_pub),
        serde_json::json!({
            "caltrain-2026": { raw_value: serde_json::json!(caltrain_pub).to_string() }
        })
        .to_string(),
    ] {
        // Written out, not built as a `Value`: serde_json's own reader would unwrap it.
        let compat = format!(
            r#"{{"id":{},"inputs":{{"app":{},"trust":"development","keys":{keys}}},"delivery":{{"channel":{}}}}}"#,
            serde_json::json!(caltrain_cohort),
            serde_json::json!(caltrain_app),
            serde_json::json!(caltrain_channel),
        );
        let refused = exact_update::Baked::from_compat(&compat, &[])
            .and_then(|baked| baked.embedded.verify(&ed_envelope));
        assert!(refused.is_err(), "{compat}");
    }
}

#[test]
fn verify_head_refuses_a_repeated_member_name_anywhere() {
    let fixture: Value = serde_json::from_slice(include_bytes!(
        "../../update/tests/it/fixtures/trust/bun-composite-head.json"
    ))
    .unwrap();
    let comp_head = fixture["head"].as_str().unwrap().as_bytes();
    let comp_keys = serde_json::json!({ fixture["keyId"].as_str().unwrap(): fixture["publicKey"] });
    let ed_head = include_bytes!("../../update/tests/it/fixtures/publisher/exact.json");
    let ed_key = include_str!("../../update/tests/it/fixtures/publisher/caltrain-2026.pub").trim();
    let ed_keys = serde_json::json!({ "caltrain-2026": ed_key });
    for (head, keys) in [(comp_head, comp_keys), (&ed_head[..], ed_keys)] {
        let head: Value = serde_json::from_slice(head).unwrap();
        let request = serde_json::json!({
            "app": head["app"]["id"], "channel": head["stream"]["channel"],
            "compatibilityId": head["stream"]["compatibilityId"], "keys": keys, "trust": "production",
        });
        let replies = verify_head(&request.to_string(), &[head.to_string().as_bytes()]).unwrap();
        assert_eq!(replies[0]["authenticated"], true, "{:?}", replies[0]);

        // The head: every spelling is a refusal, never a foreign app's head.
        let spellings = repeated::repeated_member_spellings(&head);
        for batch in spellings.chunks(64) {
            let frames: Vec<&[u8]> = batch.iter().map(|spelling| spelling.as_bytes()).collect();
            let replies = verify_head(&request.to_string(), &frames).unwrap();
            assert_eq!(replies.len(), batch.len());
            for (spelling, reply) in batch.iter().zip(&replies) {
                let problem = reply["problem"].as_str().unwrap_or_default();
                assert!(problem.contains("repeats"), "{spelling}: {reply}");
                assert!(reply.get("foreignApp").is_none(), "{spelling}: {reply}");
            }
        }

        // The request, which carries the key table.
        for spelling in repeated::repeated_member_spellings(&request) {
            let stderr = verify_head(&spelling, &[]).unwrap_err();
            assert!(
                stderr.contains("invalid request: the member name"),
                "{spelling}: {stderr}"
            );
        }
    }
}

#[test]
fn verify_head_answers_alike_for_every_order_of_one_key_table() {
    let fixture: Value = serde_json::from_slice(include_bytes!(
        "../../update/tests/it/fixtures/trust/bun-composite-head.json"
    ))
    .unwrap();
    let head = fixture["head"].as_str().unwrap();
    let head_json: Value = serde_json::from_str(head).unwrap();
    // The fixture's own id, one that sorts first, and one spelled like serde_json's raw-value
    // token: each an ordinary name for the same key.
    let ids = [
        "!a",
        "$serde_json::private::RawValue",
        fixture["keyId"].as_str().unwrap(),
    ];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let table = order
            .map(|i| format!("{}:{}", serde_json::json!(ids[i]), fixture["publicKey"]))
            .join(",");
        let request = format!(
            r#"{{"app":{},"channel":{},"compatibilityId":{},"keys":{{{table}}},"trust":"production"}}"#,
            head_json["app"]["id"],
            head_json["stream"]["channel"],
            head_json["stream"]["compatibilityId"],
        );
        let replies = verify_head(&request, &[head.as_bytes()]).unwrap();
        assert_eq!(
            replies[0]["authenticated"],
            true,
            "{:?}: {:?}",
            order.map(|i| ids[i]),
            replies[0]
        );
    }
}

#[test]
fn verify_head_accepts_large_composite_key_table_over_stdin() {
    let fixture: Value = serde_json::from_slice(include_bytes!(
        "../../update/tests/it/fixtures/trust/bun-composite-head.json"
    ))
    .unwrap();
    let head = fixture["head"].as_str().unwrap();
    let head_json: Value = serde_json::from_str(head).unwrap();
    let pub_key = fixture["publicKey"].as_str().unwrap();
    let mut keys = serde_json::Map::new();
    keys.insert(
        fixture["keyId"].as_str().unwrap().into(),
        serde_json::json!(pub_key),
    );
    for i in 0..50 {
        keys.insert(format!("extra-{i:02}"), serde_json::json!(pub_key));
    }
    let request = serde_json::json!({
        "app": head_json["app"]["id"],
        "channel": head_json["stream"]["channel"],
        "compatibilityId": head_json["stream"]["compatibilityId"],
        "keys": keys,
        "trust": "production",
    })
    .to_string();
    // 51 composite keys exceed Linux's 128 KiB MAX_ARG_STRLEN per-argument limit.
    assert!(request.len() > 131_072, "request len {}", request.len());
    let replies = verify_head(&request, &[head.as_bytes()]).unwrap();
    assert_eq!(replies[0]["authenticated"], true, "{:?}", replies[0]);
}

#[test]
fn verify_head_checks_cohort_inputs_digest_and_keys() {
    let fixture: Value = serde_json::from_slice(include_bytes!(
        "../../update/tests/it/fixtures/trust/bun-composite-head.json"
    ))
    .unwrap();
    let head_str = fixture["head"].as_str().unwrap();
    let head_json: Value = serde_json::from_str(head_str).unwrap();
    let app = head_json["app"]["id"].as_str().unwrap();
    let channel = head_json["stream"]["channel"].as_str().unwrap();
    let key_id = fixture["keyId"].as_str().unwrap();
    let pub_key = fixture["publicKey"].as_str().unwrap();
    let ed_zero = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

    // Real Ed25519 cohort inputs hashing to a real Ed25519 compatibility id.
    let ed_inputs = serde_json::json!({
        "app": app, "platform": "linux", "store": { "L": "A" }, "trust": "production",
        "keys": { "ed": ed_zero },
    });
    let ed_id = exact_bake::compatibility_digest(&ed_inputs);

    // Mismatched: Ed25519 compatibility id paired with composite keys in inputs -> refused by digest.
    let mismatched_inputs = serde_json::json!({
        "app": app, "platform": "linux", "store": { "L": "A" }, "trust": "production",
        "keys": { key_id: pub_key },
    });
    let mismatch_req = serde_json::json!({
        "app": app, "channel": channel, "compatibilityId": ed_id,
        "trust": "production", "inputs": mismatched_inputs,
    })
    .to_string();
    let replies = verify_head(&mismatch_req, &[head_str.as_bytes()]).unwrap();
    assert!(
        replies[0]["problem"]
            .as_str()
            .unwrap_or_default()
            .contains("compat.inputs hashes to"),
        "{:?}",
        replies[0]
    );

    // Matching Ed25519 fixture with matching inputs -> authenticated; wrong keys/app/trust/store -> refused.
    let ed_head = include_bytes!("../../update/tests/it/fixtures/publisher/exact.json");
    let ed_head_json: Value = serde_json::from_slice(ed_head).unwrap();
    let caltrain_pub =
        include_str!("../../update/tests/it/fixtures/publisher/caltrain-2026.pub").trim();
    let caltrain_app = ed_head_json["app"]["id"].as_str().unwrap();
    let caltrain_channel = ed_head_json["stream"]["channel"].as_str().unwrap();
    let caltrain_cohort = ed_head_json["stream"]["compatibilityId"].as_str().unwrap();
    let bad_store_inputs = serde_json::json!({
        "app": caltrain_app, "store": { "L": "0" }, "trust": "production",
        "keys": { "caltrain-2026": caltrain_pub },
    });
    let bad_store_id = exact_bake::compatibility_digest(&bad_store_inputs);
    let bad_store_req = serde_json::json!({
        "app": caltrain_app, "channel": caltrain_channel, "compatibilityId": bad_store_id,
        "trust": "production", "inputs": bad_store_inputs,
    })
    .to_string();
    let store_replies = verify_head(&bad_store_req, &[&ed_head[..]]).unwrap();
    assert!(
        store_replies[0]["problem"]
            .as_str()
            .unwrap_or_default()
            .contains("links no update store"),
        "{:?}",
        store_replies[0]
    );

    // The inputs' keys are the trust roots: a request names them there or in `keys`, never in both or neither.
    let caltrain_inputs = serde_json::json!({
        "app": caltrain_app, "store": { "L": "A" }, "trust": "production",
        "keys": { "caltrain-2026": caltrain_pub },
    });
    let caltrain_inputs_id = exact_bake::compatibility_digest(&caltrain_inputs);
    let mut both = serde_json::json!({
        "app": caltrain_app, "channel": caltrain_channel, "compatibilityId": caltrain_inputs_id,
        "keys": { "caltrain-2026": caltrain_pub }, "trust": "production", "inputs": caltrain_inputs,
    });
    let stderr = verify_head(&both.to_string(), &[&ed_head[..]]).unwrap_err();
    assert!(stderr.contains("name the trust roots once"), "{stderr}");
    let neither = serde_json::json!({
        "app": caltrain_app, "channel": caltrain_channel, "compatibilityId": caltrain_cohort,
        "trust": "production",
    });
    let stderr = verify_head(&neither.to_string(), &[&ed_head[..]]).unwrap_err();
    assert!(stderr.contains("name the trust roots once"), "{stderr}");
    // `keys` is named by being present, so a null one beside `inputs` is refused, and alone it names no table.
    both["keys"] = Value::Null;
    let stderr = verify_head(&both.to_string(), &[&ed_head[..]]).unwrap_err();
    assert!(stderr.contains("keys must be a JSON object"), "{stderr}");
    let mut null_keys = neither.clone();
    null_keys["keys"] = Value::Null;
    let stderr = verify_head(&null_keys.to_string(), &[&ed_head[..]]).unwrap_err();
    assert!(stderr.contains("keys must be a JSON object"), "{stderr}");
    both.as_object_mut().unwrap().remove("keys");
    let replies = verify_head(&both.to_string(), &[]).unwrap();
    assert!(replies.is_empty(), "{replies:?}");

    // Explicit `"inputs": null` is rejected as an invalid request instead of skipping the check.
    let null_req = serde_json::json!({
        "app": caltrain_app, "channel": caltrain_channel, "compatibilityId": caltrain_cohort,
        "keys": { "caltrain-2026": caltrain_pub }, "trust": "production", "inputs": Value::Null,
    })
    .to_string();
    let stderr = verify_head(&null_req, &[]).unwrap_err();
    assert!(
        stderr.contains("compat.inputs must be a JSON object"),
        "{stderr}"
    );

    // Secondary key named `$serde_json::private::RawValue` inside `inputs.keys` stays literal,
    // and 0-envelope requests validate `inputs` directly (preserving float literals like `1.0`).
    let raw_key_inputs = serde_json::json!({
        "app": app, "platform": "linux", "store": { "L": "A" }, "trust": "production",
        "shortcuts": [{ "name": "Open", "url": "/open", "android": { "rank": 1.0 } }],
        "keys": { "$serde_json::private::RawValue": pub_key, key_id: pub_key },
    });
    let raw_key_id = exact_bake::compatibility_digest(&raw_key_inputs);
    let raw_key_req = serde_json::json!({
        "app": app, "channel": channel, "compatibilityId": raw_key_id,
        "trust": "production", "inputs": raw_key_inputs,
    })
    .to_string();
    assert!(raw_key_req.contains("\"rank\":1.0"), "{raw_key_req}");
    assert!(verify_head(&raw_key_req, &[]).unwrap().is_empty());
    let drifted = raw_key_req.replace("\"rank\":1.0", "\"rank\":1");
    assert!(verify_head(&drifted, &[])
        .unwrap_err()
        .contains("compat.inputs hashes to"));
}

#[path = "cli/signing.rs"]
mod signing;

#[path = "cli/retired.rs"]
mod retired;

#[cfg(unix)]
#[path = "cli/nonblocking.rs"]
mod nonblocking;
