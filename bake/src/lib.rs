//! Delivery baking (LLP 1030 D3a, D8; 1030.000 D4, D7): the compatibility id
//! a build writes beside its plan, and the embedded receipt it checks against
//! the publisher's. Build-side only: app build scripts, `js/bake` and the dev
//! server link it. The compiler (`contract`) and the runtimes do not, so they
//! carry neither ed25519 (through `exact-update`) nor naga (through
//! `exact-gpu-reflect`).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod atom_faces;
mod channels;
pub mod colors;
pub mod compat;
mod controls;
mod drop_accept_endings;
mod font_formats;
pub mod host;
mod icon_rules;
mod link;
mod links;
mod path_crates;
mod preload;
mod reach;
mod receipt;
mod sandbox;
mod web_only;
mod widgets;
mod windows_resources;

pub use compat::{
    appdrop_origin_json, check_appdrop_signing_json, compatibility_digest, compatibility_id,
    compatibility_id_pinned, compatibility_id_sources, compatibility_id_sources_with_entries,
    compatibility_id_with_host, Compat, HostSpec,
};
/// Whether a source's type declares the host work it hands out (LLP 1047.001
/// D12), for a build script's call of [`compatibility_id`].
pub use exact_runner::hands_out_work;
pub use link::{ahead, apple_link, take_linked};
/// Cargo's rustc wrapper for build-host and target-cfg replay (`exact-bake compat`).
pub use path_crates::host::{rustc_for_compat, TargetCfg, BUILD_HOST_RUSTC, TARGET_CFG_RUSTC};
pub use path_crates::DataCrateReplay;
pub use receipt::{plan_graph, plan_graph_entry, write_development_artifacts};
pub use windows_resources::link_windows_resources;

static SUPPRESS_CARGO_DIRECTIVES: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Suppress `cargo:` stdout directives in CLI subcommands (`exact-bake compat`)
/// so an inherited `OUT_DIR` never prepends build-script lines ahead of `--json` output.
pub fn suppress_cargo_directives() {
    SUPPRESS_CARGO_DIRECTIVES.store(true, std::sync::atomic::Ordering::Relaxed);
    contract::Manifest::suppress_cargo_directives();
}

pub(crate) fn cargo_directives_enabled() -> bool {
    !SUPPRESS_CARGO_DIRECTIVES.load(std::sync::atomic::Ordering::Relaxed)
}

macro_rules! cargo_line {
    ($($arg:tt)*) => {
        if $crate::cargo_directives_enabled() {
            println!($($arg)*);
        }
    };
}
pub(crate) use cargo_line;

/// Pair a `DataSource` expression with its Rust type path, checked at compile time against the external crate root
/// (`::crate_name::…`), so [`host::app`] and `exact_js_bake::build_mixed_with` accept `pub use` re-exports and type
/// aliases in `app.json`'s `rust.data.type` while still verifying type identity.
#[macro_export]
macro_rules! named {
    ($head:ident :: $($tail:ident)::+, $value:expr) => {{
        let value: ::$head::$($tail)::+ = $value;
        $crate::host::Named::new(
            concat!(stringify!($head), $("::", stringify!($tail)),+),
            value,
        )
    }};
}

/// The Bun a bake spawns: an explicit `BUN`, the versioned home install,
/// then PATH. Refuse an older executable before it can compile the app.
pub fn bun() -> std::process::Command {
    let program = bun_program();
    let output = std::process::Command::new(&program)
        .arg("--version")
        .output();
    if let Ok(output) = output {
        let have = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        assert!(output.status.success() && bun_version(&have) >= bun_version(bun_pin()),
            "Bun {have} is older than {}; install it with `curl -fsSL https://bun.sh/install | BUN_INSTALL=~/.bun-{} bash -s bun-v{}` and set BUN=~/.bun-{}/bin/bun", bun_pin(), bun_pin(), bun_pin(), bun_pin());
    }
    let mut command = std::process::Command::new(program);
    if let Some(helper) = filesystem_helper() {
        command.env("EXACT_FILESYSTEM_HELPER", helper);
    }
    command
}

/// The tooling filesystem helper (`scripts/filesystem.mjs`), checked current once per
/// process and named to every Bun this process spawns, each of which would otherwise run
/// Cargo to check it again; a process that was named one passes it on. `None` when it
/// cannot be resolved: each Bun then checks it for itself, and reports any failure.
fn filesystem_helper() -> Option<&'static std::ffi::OsString> {
    static HELPER: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
    HELPER
        .get_or_init(|| {
            if let Some(inherited) = std::env::var_os("EXACT_FILESYSTEM_HELPER") {
                return Some(inherited);
            }
            let script =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/filesystem.mjs");
            let output = std::process::Command::new(bun_program())
                .arg(script)
                .arg("--helper")
                .output()
                .ok()?;
            (output.status.success() && !output.stdout.is_empty())
                .then(|| String::from_utf8(output.stdout).ok().map(Into::into))
                .flatten()
        })
        .as_ref()
}

fn bun_pin() -> &'static str {
    include_str!("../../package.json")
        .split("bun@")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
}

fn bun_version(version: &str) -> Option<[u32; 3]> {
    let parts: Vec<_> = version.split('.').map(str::parse::<u32>).collect();
    match parts.as_slice() {
        [Ok(a), Ok(b), Ok(c)] => Some([*a, *b, *c]),
        _ => None,
    }
}

fn bun_program() -> std::ffi::OsString {
    if let Some(program) = std::env::var_os("BUN") {
        return program;
    }
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        let path = std::path::PathBuf::from(home).join(format!(
            ".bun-{}/bin/{}",
            bun_pin(),
            if cfg!(windows) { "bun.exe" } else { "bun" }
        ));
        if path.is_file() {
            return path.into_os_string();
        }
    }
    "bun".into()
}

/// Why a `bun()` spawn failed, naming the program and the fix: the OS's own
/// error is a bare "No such file or directory", which reads as a missing
/// source file.
pub fn bun_error(e: std::io::Error) -> String {
    let bun = bun_program();
    let bun = bun.to_string_lossy();
    if e.kind() == std::io::ErrorKind::NotFound {
        format!("{bun}: not found; the bake runs Bun (install it, put ~/.bun/bin on PATH, or name it with BUN)")
    } else {
        format!("{bun}: {e}")
    }
}

/// Run a `bun()` command with `input` piped on stdin, writing in a scoped
/// thread so large inputs never deadlock against stdout or stderr.
pub(crate) fn bun_output_with_stdin(
    command: &mut std::process::Command,
    input: &[u8],
) -> std::io::Result<std::process::Output> {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().expect("piped stdin");
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || {
            let result = stdin.write_all(input);
            drop(stdin);
            result
        });
        let output = child.wait_with_output();
        let write_result = writer.join().expect("stdin writer panicked");
        let output = output?;
        if output.status.success() {
            write_result?;
        }
        Ok(output)
    })
}

/// The manifest subset `shaderRoots`, `shaderPreludeFiles` and `shaderFiles`
/// read (`game` and `gpu`), passed on stdin rather than argv so a large key
/// table or manifest never hits Linux's `MAX_ARG_STRLEN` (`E2BIG`).
pub(crate) fn shader_manifest_json(manifest: &contract::Manifest) -> String {
    let subset: serde_json::Map<_, _> = ["game", "gpu"]
        .into_iter()
        .filter_map(|k| manifest.json.get(k).map(|v| (k.into(), v.clone())))
        .collect();
    serde_json::Value::Object(subset).to_string()
}

/// A test's directory, removed when dropped, so a test that fails or panics
/// leaves nothing in the system temp directory.
#[cfg(test)]
pub(crate) struct TempDir(pub(crate) std::path::PathBuf);

#[cfg(test)]
impl std::ops::Deref for TempDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

#[cfg(test)]
impl AsRef<std::path::Path> for TempDir {
    fn as_ref(&self) -> &std::path::Path {
        &self.0
    }
}

#[cfg(test)]
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn bun_versions_compare_numerically_and_reject_unknown_versions() {
        assert!(super::bun_version("1.3.99") < super::bun_version("1.4.2"));
        assert!(super::bun_version("1.10.0") > super::bun_version("1.4.2"));
        assert!(super::bun_version("unknown") < super::bun_version("1.4.2"));
    }

    /// A missing Bun is named with its fix, not reported as the OS's bare error.
    #[test]
    fn a_missing_bun_is_named() {
        let missing = super::bun_error(std::io::Error::from(std::io::ErrorKind::NotFound));
        assert!(
            missing.contains("not found; the bake runs Bun"),
            "{missing}"
        );
        let other = super::bun_error(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert!(!other.contains("not found"), "{other}");
    }
}
