//! A bake run outside Cargo is told its target by `TARGET` alone
//! (`exact-js-bake --cargo`), and a module binding answers `supports` for
//! that target's OS: false on tvOS, which none of `@exact/clipboard`'s
//! implementations names, the declared types on iOS (LLP 1133.006 D7). The
//! binding goes through `tsc` and Rolldown as an app's does.
use exact_js_bake::{bake, Tools};
use std::path::{Path, PathBuf};

const CONTRACT: &str = r#"use ClipboardItem from "@exact/clipboard"

component App
  resource message = message() as shape string
  view
    text message testId="message"
"#;
const SOURCE: &str = r#"
import type { Sources, Answer } from './app.contract.d.ts';
import { ClipboardItem } from '@exact/clipboard';
export const appId = 'test.exact.binding';
export const grants = '';
const sources: Sources = { message: () => `png ${ClipboardItem.supports('image/png')}` };
export const answer: Answer = (source, args, store, storage) => sources[source](args, store, storage);
"#;

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
#[test]
fn a_bake_told_only_its_target_answers_supports_for_it() {
    let f =
        Fixture(std::env::temp_dir().join(format!("exact-binding-target-{}", std::process::id())));
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/clipboard");
    std::fs::create_dir_all(f.0.join("node_modules/@exact")).unwrap();
    std::os::unix::fs::symlink(
        package.canonicalize().unwrap(),
        f.0.join("node_modules/@exact/clipboard"),
    )
    .unwrap();
    std::fs::write(f.0.join("app.contract"), CONTRACT).unwrap();
    std::fs::write(f.0.join("app.ts"), SOURCE).unwrap();
    assert!(std::env::var_os("CARGO_CFG_TARGET_OS").is_none());
    let script = |target: &str| {
        std::env::set_var("TARGET", target);
        let baked = bake(&f.0, &Tools::default());
        std::env::remove_var("TARGET");
        String::from_utf8(baked.unwrap().script).unwrap()
    };
    let declared = |s: &str| {
        s.split_whitespace()
            .collect::<String>()
            .contains(r#"["text/plain","text/html","image/png"].includes(type)"#)
    };
    let tvos = script("aarch64-apple-tvos");
    assert!(
        tvos.contains("[].includes(type)") && !declared(&tvos),
        "tvOS:\n{tvos}"
    );
    let ios = script("aarch64-apple-ios-sim");
    assert!(declared(&ios), "iOS:\n{ios}");
}

/// A publisher baking without a target used to emit extra notification helpers.
/// Both files named in the release roster must match the native build exactly.
#[cfg(unix)]
#[test]
fn published_notifications_match_the_ios_bake() {
    let f = Fixture(
        std::env::temp_dir().join(format!("exact-notification-bake-{}", std::process::id())),
    );
    let app = f.0.join("app");
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/notifications");
    std::fs::create_dir_all(app.join("node_modules/@exact")).unwrap();
    std::os::unix::fs::symlink(
        package.canonicalize().unwrap(),
        app.join("node_modules/@exact/notifications"),
    )
    .unwrap();
    std::fs::create_dir(app.join("strings")).unwrap();
    std::fs::copy(
        package.join("test/fixture/strings/en.json"),
        app.join("strings/en.json"),
    )
    .unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"fixture","app":{"id":"test.exact.notifications","name":"Fixture"}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        CONTRACT
            .replace("ClipboardItem", "showNotification")
            .replace("@exact/clipboard", "@exact/notifications"),
    )
    .unwrap();
    std::fs::write(app.join("app.ts"), r#"
import type { Sources, Answer } from './app.contract.d.ts';
import { showNotification } from '@exact/notifications';
export const appId = 'test.exact.notifications';
export const grants = 'device.notifications purpose.notifications';
const sources: Sources = { message: async () => { await showNotification({ title: 'Hello' }); return 'sent'; } };
export const answer: Answer = (source, args, store, storage) => sources[source](args, store, storage);
"#).unwrap();

    let published = f.0.join("published");
    let native = f.0.join("native");
    let target = "aarch64-apple-ios";
    for publish in [true, false] {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_exact-js-bake"));
        cmd.arg(&app)
            .env_remove("CARGO_CFG_TARGET_OS")
            .env_remove("TARGET");
        if publish {
            cmd.arg("--out")
                .arg(&published)
                .args(["--platform", "ios", "--target", target])
                .env("CARGO_CFG_TARGET_OS", "linux")
                .env("TARGET", "x86_64-unknown-linux-gnu");
        } else {
            cmd.args(["--cargo", "ios", target]).arg(&native);
        }
        let result = cmd.output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    for file in ["app.plan", "app.js", "app.hbc", "app.module.json"] {
        assert!(
            std::fs::read(published.join(file)).unwrap()
                == std::fs::read(native.join(file)).unwrap(),
            "{file} differs from the iOS build"
        );
    }
}
