use super::{Fixture, Json, SOURCE};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};

#[test]
fn cli_refuses_bad_arguments() {
    let status = Command::new(env!("CARGO_BIN_EXE_exact-js-bake"))
        .output()
        .unwrap();
    assert_eq!(status.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&status.stderr).contains("usage:"));
}

#[test]
fn cargo_bake_watches_omission_and_bun_lists_and_the_shell_settings_it_uses() {
    if !exact_js::ENGINE_LINKED {
        return;
    }
    let f = Fixture::new();
    f.write(
        "app.json",
        r#"{"app":{"id":"test.exact.logic","name":"Logic"},"env":[{"name":"LAUNCH_TOKEN","launch":true},{"name":"FILE_TOKEN","launch":true},"BUILD_TOKEN"]}"#,
    );
    f.write(
        "logic.ts",
        "const launch = import.meta.env.LAUNCH_TOKEN ?? 'fallback';\n\
         const file = import.meta.env.FILE_TOKEN;\n\
         const build = import.meta.env.BUILD_TOKEN;\n\
         export const prefix = launch + file + build;\n",
    );
    f.write(".env", "FILE_TOKEN=from-file\n");
    let result = Command::new(env!("CARGO_BIN_EXE_exact-js-bake"))
        .arg(&f.0)
        .args(["--cargo", "macos", "aarch64-apple-darwin"])
        .arg(f.0.join("baked"))
        .env("EXACT_UPDATE_TRUST", "development")
        .env("EXACT_LAUNCH_OMIT", "LAUNCH_TOKEN")
        .env("EXACT_BUN_LOADED", "FILE_TOKEN")
        .env("LAUNCH_TOKEN", "launch-value")
        .env("FILE_TOKEN", "bun-value")
        .env("BUILD_TOKEN", "build-value")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let output = String::from_utf8(result.stdout).unwrap();
    let watches: Vec<_> = output
        .lines()
        .filter_map(|line| line.strip_prefix("cargo:rerun-if-env-changed="))
        .collect();
    for name in ["EXACT_LAUNCH_OMIT", "EXACT_BUN_LOADED", "BUILD_TOKEN"] {
        assert!(watches.contains(&name), "missing watch for {name}");
    }
    for name in ["LAUNCH_TOKEN", "FILE_TOKEN", "PORT"] {
        assert!(!watches.contains(&name), "unexpected watch for {name}");
    }
}

#[test]
fn cargo_bake_watches_port_only_for_fixture_servers_without_port_flag() {
    if !exact_js::ENGINE_LINKED {
        return;
    }
    let f = Fixture::new();
    f.write(
        "app.json",
        r#"{"app":{"id":"test.exact.logic","name":"Logic"},"env":[{"name":"PORT","launch":true}]}"#,
    );
    f.write(
        "logic.ts",
        "const port = import.meta.env.PORT ?? '8080';\nexport const prefix = port;\n",
    );
    let run = |extra_manifest: Option<&str>| {
        if let Some(manifest) = extra_manifest {
            f.write("app.json", manifest);
        }
        let result = Command::new(env!("CARGO_BIN_EXE_exact-js-bake"))
            .arg(&f.0)
            .args(["--cargo", "macos", "aarch64-apple-darwin"])
            .arg(f.0.join("baked"))
            .env("EXACT_UPDATE_TRUST", "development")
            .env("EXACT_LAUNCH_OMIT", "PORT")
            .env("PORT", "9000")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout)
            .unwrap()
            .lines()
            .filter_map(|line| line.strip_prefix("cargo:rerun-if-env-changed="))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert!(!run(None).iter().any(|w| w == "PORT"));
    assert!(
        run(Some(
            r#"{"app":{"id":"test.exact.logic","name":"Logic"},"commands":{"server":["bun","fixtures/server.mjs"]},"env":[{"name":"PORT","launch":true}]}"#
        ))
        .iter()
        .any(|w| w == "PORT")
    );
    assert!(
        !run(Some(
            r#"{"app":{"id":"test.exact.logic","name":"Logic"},"commands":{"server":["bun","fixtures/server.mjs","--port","4800"]},"env":[{"name":"PORT","launch":true}]}"#
        ))
        .iter()
        .any(|w| w == "PORT")
    );
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        self.0.wait().unwrap();
    }
}

#[test]
fn serve_replies_carry_warnings_and_a_clean_edit_clears_them_without_restarting() {
    if !exact_js::ENGINE_LINKED {
        return;
    }
    let f = Fixture::new();
    f.write(
        "app.ts",
        &format!("{SOURCE}\nexport const compile = () => new Function('return 1');\n"),
    );
    let expected = f.bake().warnings;
    assert!(expected.iter().any(|w| w.contains("[code-from-string]")));
    let mut server = Server(
        Command::new(env!("CARGO_BIN_EXE_exact-js-bake"))
            .arg(&f.0)
            .arg("--serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut replies = BufReader::new(server.0.stdout.take().unwrap());
    for id in 1..=2 {
        if id == 2 {
            f.write("app.ts", SOURCE);
        }
        let out = f.0.join(format!("generation-{id}"));
        let request = serde_json::json!({"id": id, "out": out});
        writeln!(server.0.stdin.as_mut().unwrap(), "{request}").unwrap();
        let mut line = String::new();
        replies.read_line(&mut line).unwrap();
        let reply: Json = serde_json::from_str(&line).expect("stdout stays JSON lines");
        assert_eq!(reply["id"], id);
        assert_eq!(reply["ok"], true, "{reply}");
        assert!(reply["receipt"].is_object());
        assert!(reply["design"].is_object());
        assert_eq!(
            reply["warnings"],
            if id == 1 {
                serde_json::json!(expected)
            } else {
                serde_json::json!([])
            }
        );
        assert!(server.0.try_wait().unwrap().is_none());
    }
    drop(server.0.stdin.take());
    assert!(server.0.wait().unwrap().success());
    let mut stderr = String::new();
    server
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    for warning in &expected {
        assert!(!stderr.contains(warning), "warnings belong to their reply");
    }
    let mut remaining = String::new();
    replies.read_to_string(&mut remaining).unwrap();
    assert!(remaining.is_empty(), "{remaining}");
}

#[cfg(unix)]
#[path = "../../../../contract/cli/tests/it/nonblocking_output.rs"]
mod nonblocking_output;

#[cfg(unix)]
#[test]
fn nonblocking_stderr_pipe_delivers_all_compile_refusals() {
    let f = Fixture::new();
    f.write("app.contract", &nonblocking_output::many_contract_errors());
    let out = f.0.join("out");

    nonblocking_output::assert_nonblocking_matches_blocking(
        || {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_exact-js-bake"));
            cmd.arg(&f.0).arg("--out").arg(&out);
            cmd
        },
        nonblocking_output::Stream::Stderr,
    );

    // Non-UTF-8 arguments panic during `std::env::args()` before `cli::main`;
    // `blocking_output` must run first in the executable wrapper so stderr
    // still delivers the diagnostic on a full nonblocking pipe.
    nonblocking_output::assert_nonblocking_matches_blocking_with(
        || {
            use std::ffi::OsStr;
            use std::os::unix::ffi::OsStrExt as _;
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_exact-js-bake"));
            cmd.arg(OsStr::from_bytes(b"\xff"));
            cmd.env("RUST_BACKTRACE", "0");
            cmd
        },
        nonblocking_output::Stream::Stderr,
        nonblocking_output::strip_panic_thread_id,
    );
}
