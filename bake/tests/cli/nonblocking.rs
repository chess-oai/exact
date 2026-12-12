use super::App;
use std::process::Command;

#[path = "../../../contract/cli/tests/it/nonblocking_output.rs"]
mod nonblocking_output;

#[test]
fn nonblocking_stdout_pipe_delivers_all_compat_json() {
    use std::fmt::Write as _;

    let app = App::new("nonblocking-stdout");
    app.write(
        "app.json",
        r#"{"app":{"id":"com.exact.nonblocking","name":"Nonblocking"},"rust":false,"deploy":{"store":{"linux":"0"}}}"#,
    );
    app.write("app.contract", "component App\n  view\n    text \"hi\"\n");
    let pad = "a".repeat(200);
    let mut grants = String::new();
    for i in 0..200 {
        let _ = writeln!(grants, "net.fetch https://example.com/{pad}-{i:03}");
    }

    nonblocking_output::assert_nonblocking_matches_blocking(
        || {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_exact-bake"));
            cmd.arg("compat").arg(&app.0).args([
                "--platform",
                "linux",
                "--grants",
                &grants,
                "--json",
            ]);
            cmd
        },
        nonblocking_output::Stream::Stdout,
    );
}

#[test]
fn compat_json_ignores_inherited_out_dir_containing_app_plan() {
    let app = App::new("compat-out-dir");
    app.write(
        "app.json",
        r#"{"app":{"id":"com.exact.outdir","name":"OutDir"},"deploy":{"store":{"linux":"0","android":"0"}}}"#,
    );
    app.write("app.contract", "component App\n  view\n    text \"hi\"\n");
    let out = App::new("compat-out-dir-target");
    let plan = contract::compile("component App\n  view\n    text \"hi\"\n").unwrap();
    std::fs::write(out.0.join("app.plan"), plan.encode()).unwrap();

    for (platform, target) in [
        ("linux", "x86_64-unknown-linux-gnu"),
        ("android", "aarch64-linux-android"),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_exact-bake"))
            .args([
                "compat",
                ".",
                "--platform",
                platform,
                "--target",
                target,
                "--grants",
                "",
                "--json",
            ])
            .current_dir(&app.0)
            .env("EXACT_UPDATE_TRUST", "development")
            .env("OUT_DIR", &out.0)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{platform}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let stdout = String::from_utf8(result.stdout).unwrap();
        assert!(
            !stdout.contains("cargo:"),
            "{platform}: leaked Cargo directives before JSON:\n{stdout}"
        );
        let parsed: serde_json::Value = serde_json::from_str(&stdout)
            .unwrap_or_else(|e| panic!("{platform}: invalid JSON ({e}):\n{stdout}"));
        assert_eq!(parsed["inputs"]["platform"], platform);
        assert!(
            !out.0.join("receipt.json").exists(),
            "{platform}: compat --json must not write into inherited OUT_DIR"
        );
    }
}
