//! The path crates a data crate is built from (LLP 1030 D3a) and the packages
//! Cargo resolves beneath it (LLP 1030.007 D3), for its compatibility id.
use crate::compat::HostSpec;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[path = "path_crates_host.rs"]
pub(crate) mod host;
#[path = "path_crates_tree.rs"]
mod tree;
#[path = "path_crates_watch.rs"]
mod watch;

use host::{CfgDelta, TargetCfg};
use tree::{
    find_data_starts, host_tree, parse_tree, root_features, PkgInfo, TreeEnv, TreeFlags, TreeKey,
};

use watch::{
    cargo_links_overrides, closure_inputs, effective_lock_path, is_managed_build, lock_checksums,
    matching_effective_lock, watch_closure, workspace_resolver_v2, ClosureInputs, ClosureLocks,
    LinksOverrideKind, LinksOverrides,
};
#[cfg(test)]
use watch::{
    cargo_links_overrides_with_home, parse_config_file, parse_config_links, through_link,
    watch_closure_lines, workspace_of, ConfigInclude,
};

/// The normal and build path dependencies the data crate at `dir` can be
/// built from, less Exact's own crates, whose changes the id's other inputs
/// name. Registry and git dependencies are `closure_from_tree`'s, from the
/// same workspace resolve.
///
/// `app_dir` supplies the initial Cargo configuration context for the
/// `--no-deps` workspace probe so member-local `.cargo/config.toml` files
/// inside the data crate do not influence workspace discovery. The workspace
/// is resolved, in `workspace_root` and with `--locked` whenever its lock
/// exists, when the build reads that workspace: `lock` (what `lockfile()`
/// picks) is at its root, the workspace holds the platform's host crate beside
/// its lock (a captured `app/Cargo.lock` over `.exact/shells/`, or
/// `CARGO_RESOLVER_LOCKFILE_PATH`), or no lock is picked and the workspace has
/// none yet. When the host workspace excludes the data crate, we walk the host
/// workspace's locked resolve starting at the linked data package so `[patch]`
/// path crates still count while the excluded crate's own lock is untouched.
///
/// A declared optional dependency counts whether or not Cargo enabled it
/// here: the id is computed without the features of the build that links
/// the crate, which can enable any of them (`--features`, a host's own
/// dependency on the crate).
///
/// A path crate that `[patch]` puts in place of a registry or git dependency
/// counts only where Cargo resolved it. Beneath an optional dependency Cargo
/// left off it is missed: the declaration names no path, and the patch table
/// is in the manifest of the workspace that builds the binary, which this
/// does not read.
pub(crate) struct PathCrates {
    pub(crate) crates: Vec<(String, PathBuf)>,
    pub(crate) meta: Value,
    pub(crate) host_ws: Option<PathBuf>,
}

pub(crate) fn path_crates_in(
    dir: &Path,
    app_dir: &Path,
    platform: &str,
    host_crate: Option<&str>,
    lock: Option<&Path>,
) -> Result<PathCrates, String> {
    let exact = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()
        .map_err(|e| format!("exact2 checkout: {e}"))?;
    let own = |path: &Path| path.starts_with(&exact) && !path.starts_with(exact.join("apps"));
    let start = dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let probe_dir = if app_dir.is_dir() {
        app_dir
    } else {
        dir.parent().unwrap_or(dir)
    };
    let probe = metadata(dir, probe_dir, false, false)?;
    let workspace_root = probe.1["workspace_root"]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| {
            format!(
                "cargo metadata for {} named no workspace_root",
                dir.display()
            )
        })?;
    let locked = workspace_lock_exists(&workspace_root);
    let built_here = lock.is_some_and(|lock| resolved_against(&probe.1, lock))
        || (locked && host_package(&probe.1, app_dir, platform, host_crate).is_some())
        || (lock.is_none() && (!locked || override_lock_exists(&workspace_root)));
    let (mut packages, resolve, host_ws) = if built_here {
        let (pkgs, meta) = metadata(dir, &workspace_root, true, locked)?;
        (pkgs, meta, None)
    } else if let Some((h_pkgs, h_meta, h_ws)) = host_workspace_packages(
        &start,
        app_dir,
        platform,
        host_crate,
        lock,
        &workspace_root,
        probe_dir,
    )? {
        (h_pkgs, h_meta, Some(h_ws))
    } else {
        (probe.0, probe.1, None)
    };
    let walk_cwd = host_ws.as_deref().unwrap_or(&workspace_root);
    let mut found = std::collections::BTreeMap::new();
    let mut queue = vec![start.clone()];
    while let Some(at) = queue.pop() {
        // A resolve lists every crate Cargo enabled, so this one is optional
        // and off, or reached only through such a crate; the probe lists
        // only the workspace's members.
        if !packages.contains_key(&at) {
            // No build can enable a crate that has no manifest.
            if !at.join("Cargo.toml").is_file() {
                continue;
            }
            for (path, package) in metadata(&at, walk_cwd, false, false)?.0 {
                packages.entry(path).or_insert(package);
            }
        }
        let (name, deps) = packages.get(&at).ok_or_else(|| {
            format!(
                "cargo metadata does not list the path dependency {}",
                at.display()
            )
        })?;
        if at != start {
            found.insert(at, name.clone());
        }
        for dep in deps {
            if dep != &start && !own(dep) && !found.contains_key(dep) {
                queue.push(dep.clone());
            }
        }
    }
    let mut out: Vec<_> = found.into_iter().map(|(p, n)| (n, p)).collect();
    out.sort();
    Ok(PathCrates {
        crates: out,
        meta: resolve,
        host_ws,
    })
}

/// When the host workspace excludes the data crate, locate the host workspace
/// that links `start` and resolve it with `--locked`: its metadata, which
/// holds the data crate with the packages and `[patch]` path crates beneath
/// it as the host builds them, and its root. The excluded crate's own lock is
/// neither read nor written.
fn host_workspace_packages(
    start: &Path,
    app_dir: &Path,
    platform: &str,
    host_crate: Option<&str>,
    lock: Option<&Path>,
    data_ws: &Path,
    probe_dir: &Path,
) -> Result<Option<(Packages, Value, PathBuf)>, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(spec) = host_crate {
        let p = Path::new(spec);
        if p.join("Cargo.toml").is_file() {
            candidates.push(p.to_path_buf());
        } else if p.is_file() && p.file_name() == Some(std::ffi::OsStr::new("Cargo.toml")) {
            if let Some(parent) = p.parent() {
                candidates.push(parent.to_path_buf());
            }
        } else {
            candidates.extend(platform_host_dirs(app_dir, platform));
            candidates.push(app_dir.to_path_buf());
            if let Some(dir) = lock.and_then(Path::parent) {
                candidates.push(dir.to_path_buf());
            }
        }
    } else if std::env::var_os("OUT_DIR").is_some() {
        if let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR") {
            candidates.push(PathBuf::from(dir));
        }
    } else {
        candidates.extend(platform_host_dirs(app_dir, platform));
    }
    let data_ws_canon = canonical(data_ws);
    let mut seen_dirs = HashSet::new();
    let mut seen_ws = HashSet::new();
    for cand in candidates {
        if !cand.join("Cargo.toml").is_file() {
            continue;
        }
        let cand_canon = canonical(&cand);
        if !seen_dirs.insert(cand_canon) {
            continue;
        }
        let h_probe = metadata(&cand, probe_dir, false, false)?;
        let Some(h_ws) = h_probe.1["workspace_root"].as_str().map(Path::new) else {
            continue;
        };
        let h_ws_canon = canonical(h_ws);
        if h_ws_canon == data_ws_canon || !seen_ws.insert(h_ws_canon) {
            continue;
        }
        let Some((_, _, host_manifest)) = host_package(&h_probe.1, app_dir, platform, host_crate)
        else {
            continue;
        };
        if !workspace_lock_exists(h_ws) {
            return Ok(None);
        }
        let Some(host_dir) = host_manifest.parent() else {
            return Ok(None);
        };
        let (h_packages, h_meta) = metadata(host_dir, h_ws, true, true)?;
        return Ok(h_packages
            .contains_key(start)
            .then(|| (h_packages, h_meta, h_ws.to_path_buf())));
    }
    Ok(None)
}

fn platform_host_dirs(app_dir: &Path, platform: &str) -> Vec<PathBuf> {
    if matches!(platform, "ios" | "macos" | "tvos" | "watchos") {
        vec![
            app_dir.join(platform),
            app_dir.join("apple"),
            app_dir.join(".exact/shells/apple"),
        ]
    } else {
        vec![
            app_dir.join(platform),
            app_dir.join(".exact/shells").join(platform),
        ]
    }
}

/// Locate the data crate `rust.data.crate` names: first directly beside
/// `app.json`, else through Cargo's metadata of the app's authored host crate
/// or enclosing workspace (for apps like `apps/unsaid` and `apps/weather-now`
/// that borrow another workspace crate via a path dependency).
pub(crate) fn resolve_named_data_crate(
    app_dir: &Path,
    name: &str,
    platform: &str,
    host_crate: Option<&str>,
) -> Option<PathBuf> {
    if let Some(beside) = crate_beside(app_dir, name) {
        return Some(beside);
    }
    let probe_dir = if app_dir.is_dir() {
        app_dir
    } else {
        app_dir.parent().unwrap_or(app_dir)
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(spec) = host_crate {
        let p = Path::new(spec);
        if p.join("Cargo.toml").is_file() {
            candidates.push(p.to_path_buf());
        } else if p.is_file() && p.file_name() == Some(std::ffi::OsStr::new("Cargo.toml")) {
            if let Some(parent) = p.parent() {
                candidates.push(parent.to_path_buf());
            }
        }
    }
    if std::env::var_os("OUT_DIR").is_some() {
        if let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR") {
            candidates.push(PathBuf::from(dir));
        }
    }
    candidates.extend(platform_host_dirs(app_dir, platform));
    candidates.push(app_dir.to_path_buf());
    for kind in [
        "apple", "ios", "macos", "tvos", "watchos", "android", "linux", "windows", "web",
    ] {
        candidates.push(app_dir.join(kind));
    }
    // Only fall back to an enclosing workspace when no local crate candidate resolved it,
    // and never cross a `target/` output directory into an unrelated enclosing checkout.
    if let Ok(mut cur) = app_dir.canonicalize() {
        while cur.pop() {
            if cur.file_name() == Some(std::ffi::OsStr::new("target")) {
                break;
            }
            if cur.join("Cargo.toml").is_file() {
                candidates.push(cur);
                break;
            }
        }
    }
    let mut seen_dirs = HashSet::new();
    let mut seen_ws = HashSet::new();
    for cand in candidates {
        if !cand.join("Cargo.toml").is_file() {
            continue;
        }
        if !seen_dirs.insert(canonical(&cand)) {
            continue;
        }
        let Ok((_, meta)) = metadata(&cand, probe_dir, false, false) else {
            continue;
        };
        if let Some(found) = named_crate_in_metadata(&meta, name, app_dir, platform, host_crate) {
            return Some(found);
        }
        let Some(ws_root) = meta["workspace_root"].as_str().map(Path::new) else {
            continue;
        };
        if !seen_ws.insert(canonical(ws_root)) || !workspace_lock_exists(ws_root) {
            continue;
        }
        if let Ok((_, resolved)) = metadata(&cand, ws_root, true, true) {
            if let Some(found) =
                named_crate_in_metadata(&resolved, name, app_dir, platform, host_crate)
            {
                return Some(found);
            }
        }
    }
    None
}

fn crate_beside(app_dir: &Path, name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(app_dir)
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs.into_iter().find(|dir| {
        std::fs::read_to_string(dir.join("Cargo.toml"))
            .is_ok_and(|text| crate::compat::package_name(&text).as_deref() == Some(name))
    })
}

fn named_crate_in_metadata(
    meta: &Value,
    name: &str,
    app_dir: &Path,
    platform: &str,
    host_crate: Option<&str>,
) -> Option<PathBuf> {
    let local_pkg = |p: &Value| {
        if !p["source"].is_null() || p["name"].as_str() != Some(name) {
            return None;
        }
        let dir = Path::new(p["manifest_path"].as_str()?).parent()?;
        dir.join("Cargo.toml").is_file().then(|| dir.to_path_buf())
    };
    if let Some(dir) = items(&meta["packages"]).find_map(local_pkg) {
        return Some(dir);
    }
    // Check declared path dependencies on the host package first, then remaining local packages.
    let host_id = host_package(meta, app_dir, platform, host_crate).map(|(id, _, _)| id);
    let dep_path = |p: &Value| {
        items(&p["dependencies"])
            .filter(|d| d["kind"].as_str() != Some("dev") && d["name"].as_str() == Some(name))
            .filter_map(|d| d["path"].as_str().map(PathBuf::from))
            .find(|dir| dir.join("Cargo.toml").is_file())
    };
    if let Some(id) = host_id {
        if let Some(dir) = items(&meta["packages"])
            .find(|p| p["id"].as_str() == Some(id))
            .and_then(dep_path)
        {
            return Some(dir);
        }
    }
    items(&meta["packages"])
        .filter(|p| p["source"].is_null())
        .find_map(dep_path)
}

#[cfg(test)]
pub(crate) fn path_crates(dir: &Path) -> Result<(Vec<(String, PathBuf)>, Value), String> {
    let app = dir.parent().unwrap_or(dir);
    let found = path_crates_in(
        dir,
        app,
        "ios",
        None,
        crate::compat::lockfile(app).as_deref(),
    )?;
    Ok((found.crates, found.meta))
}

fn workspace_lock_exists(workspace_root: &Path) -> bool {
    workspace_root.join("Cargo.lock").is_file() || override_lock_exists(workspace_root)
}

fn override_lock_exists(workspace_root: &Path) -> bool {
    std::env::var_os("CARGO_RESOLVER_LOCKFILE_PATH")
        .filter(|p| !p.is_empty())
        .is_some_and(|p| {
            let p = PathBuf::from(p);
            let p = if p.is_absolute() {
                p
            } else {
                workspace_root.join(p)
            };
            p.is_file()
        })
}

type Packages = HashMap<PathBuf, (String, Vec<PathBuf>)>;

/// Cargo's path packages for the manifest in `dir`, run in `cwd` (the host
/// build's Cargo configuration context), by canonical directory: each one's
/// name and its normal and build path dependencies. With `resolved` those are
/// the ones Cargo enabled and the optional ones the package declares (passing
/// `--locked` when `locked` is true so an existing lockfile is never rewritten).
/// Without, they are all it declares: `--no-deps` resolves nothing, so a crate
/// Cargo left out of the build needs no registry and gets no lockfile.
fn metadata(
    dir: &Path,
    cwd: &Path,
    resolved: bool,
    locked: bool,
) -> Result<(Packages, Value), String> {
    let manifest = std::path::absolute(dir.join("Cargo.toml"))
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = std::process::Command::new(cargo);
    command
        .current_dir(cwd)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--offline",
            "--color",
            "never",
            "--manifest-path",
        ])
        .arg(&manifest);
    if !resolved {
        command.arg("--no-deps");
    } else if locked {
        command.arg("--locked");
    }
    let output = command
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata for {}: {}",
            dir.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let meta: Value =
        serde_json::from_slice(&output.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
    let mut ids = HashMap::new();
    let mut packages = Packages::new();
    for package in items(&meta["packages"]).filter(|p| p["source"].is_null()) {
        let (Some(id), Some(name), Some(manifest)) = (
            package["id"].as_str(),
            package["name"].as_str(),
            package["manifest_path"].as_str(),
        ) else {
            continue;
        };
        let Some(at) = Path::new(manifest).parent().map(canonical) else {
            continue;
        };
        let declared = items(&package["dependencies"])
            .filter(|d| d["kind"].as_str() != Some("dev") && (!resolved || d["optional"] == true))
            .filter_map(|d| d["path"].as_str())
            .map(|path| canonical(Path::new(path)))
            .collect();
        ids.insert(id, at.clone());
        packages.insert(at, (name.to_string(), declared));
    }
    for node in items(&meta["resolve"]["nodes"]) {
        let at = node["id"].as_str().and_then(|id| ids.get(id));
        let Some((_, deps)) = at.and_then(|at| packages.get_mut(at)) else {
            continue;
        };
        let enabled = items(&node["deps"])
            .filter(|d| is_non_dev(d))
            .filter_map(|d| d["pkg"].as_str().and_then(|id| ids.get(id)).cloned());
        deps.extend(enabled);
    }
    Ok((packages, meta))
}

/// The elements of a JSON array; none where `value` is not one.
fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// Whether a binary can link the dependency of a resolve node's `deps` entry.
fn is_non_dev(dep: &Value) -> bool {
    dep["dep_kinds"]
        .as_array()
        .is_some_and(|kinds| kinds.iter().any(|k| k["kind"].as_str() != Some("dev")))
}

/// The crates.io registry source string Cargo writes into metadata and Cargo.lock.
const CRATES_IO_SOURCE: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// `<name> <version> <s>`, `<s>` the first 16 hex digits of the SHA-256 of
/// `source`: a registry URL can hold a token, so the source is never written.
fn dependency_entry(name: &str, version: &str, source: &str) -> String {
    debug_assert!(!name.is_empty() && !version.is_empty() && !source.is_empty());
    let digest = crate::compat::hex(&Sha256::digest(source.as_bytes())[..8]);
    format!("{name} {version} {digest}")
}

/// Whether `lock` is in the directory of `meta`'s workspace, where Cargo
/// resolves the data crate unless `CARGO_RESOLVER_LOCKFILE_PATH` names another.
pub(crate) fn resolved_against(meta: &Value, lock: &Path) -> bool {
    let root = meta["workspace_root"].as_str().map(Path::new);
    root.is_some_and(|root| Some(canonical(root)) == lock.parent().map(canonical))
}

/// The id of the one package in `meta` whose manifest is in `data_dir`.
fn data_package_id<'a>(meta: &'a Value, data_dir: &Path) -> Option<&'a str> {
    let want = canonical(data_dir);
    let mut matched = items(&meta["packages"]).filter_map(|p| {
        let manifest = Path::new(p["manifest_path"].as_str()?);
        (canonical(manifest.parent()?) == want).then_some(p["id"].as_str()?)
    });
    let first = matched.next()?;
    matched.next().is_none().then_some(first)
}

/// The host crate in `meta`'s workspace that links the data crate for `platform`:
/// `(id, name, manifest)` for an explicit `--host` name or path, else the build
/// script's `CARGO_MANIFEST_DIR` when `OUT_DIR` is set (returning `None` if that
/// crate is outside the workspace rather than falling through to another crate),
/// else the standard `<app>/<kind>` or `.exact/shells/<kind>` crate. `None` keeps
/// `dataCrate.lockfile`.
pub(crate) fn host_package<'a>(
    meta: &'a Value,
    app_dir: &Path,
    platform: &str,
    host: Option<&str>,
) -> Option<(&'a str, &'a str, &'a Path)> {
    let members: HashSet<&str> = items(&meta["workspace_members"])
        .filter_map(Value::as_str)
        .collect();
    let member_pkgs: Vec<(&str, &str, &Path, PathBuf)> = items(&meta["packages"])
        .filter_map(|p| {
            let id = p["id"].as_str()?;
            if !members.contains(id) {
                return None;
            }
            let name = p["name"].as_str()?;
            let manifest = Path::new(p["manifest_path"].as_str()?);
            let dir = canonical(manifest.parent()?);
            Some((id, name, manifest, dir))
        })
        .collect();
    if let Some(spec) = host {
        let spec_canon = canonical(Path::new(spec));
        return member_pkgs
            .iter()
            .find(|(_, name, manifest, dir)| {
                *name == spec || canonical(manifest) == spec_canon || *dir == spec_canon
            })
            .map(|(id, name, manifest, _)| (*id, *name, *manifest));
    }
    if std::env::var_os("OUT_DIR").is_some() {
        if let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR") {
            let dir = canonical(Path::new(&dir));
            return member_pkgs
                .iter()
                .find(|(_, _, _, d)| *d == dir)
                .map(|(id, name, manifest, _)| (*id, *name, *manifest));
        }
    }
    for candidate in platform_host_dirs(app_dir, platform) {
        if !candidate.join("Cargo.toml").is_file() {
            continue;
        }
        let dir = canonical(&candidate);
        if let Some((id, name, manifest, _)) = member_pkgs.iter().find(|(_, _, _, d)| *d == dir) {
            return Some((*id, *name, *manifest));
        }
    }
    None
}

/// Package ID spec passed to `cargo tree -p` so `[workspace] default-members`
/// cannot redirect away from the selected host crate.
fn host_pkg_spec<'a>(id: &'a str, name: &'a str) -> &'a str {
    if id.contains(' ') {
        name
    } else {
        id
    }
}

/// The host crate's features for `cargo tree`. `Default` is Cargo's default
/// selection, which `dataCrate` leaves unsaid; `Explicit` is a closed set
/// (`--no-default-features --features …`), recorded as `hostFeatures` so the
/// publisher replays it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum HostFeatures {
    Default,
    Explicit(Vec<String>),
}

/// How the build selected the host crate's features.
#[derive(Clone)]
enum Selection {
    /// Neither named nor seen: Cargo's defaults.
    Default,
    /// The `CARGO_FEATURE_*` the host's own build script sees, one per active
    /// feature, which Cargo has already closed.
    Seen(Vec<String>),
    /// `--host-features`: a cohort's recorded `hostFeatures`.
    Named(Vec<String>),
}

/// The host crate's feature selection: `--host-features`, else inside its own
/// build script the features Cargo set active, else its defaults. `None` when
/// a named feature is undeclared, or when two declared features share a
/// `CARGO_FEATURE_*` variable: the build cannot read its selection then, so a
/// build and the publisher keep the lock's digest alike.
fn host_selection(
    meta: &Value,
    host_id: &str,
    host_manifest: &Path,
    named: Option<&str>,
) -> Option<Selection> {
    let host_pkg = items(&meta["packages"]).find(|p| p["id"].as_str() == Some(host_id))?;
    let declared = host_pkg["features"].as_object()?;
    let variable = |name: &str| {
        let name = name.to_ascii_uppercase().replace('-', "_");
        format!("CARGO_FEATURE_{name}")
    };
    let by_variable: HashMap<String, &str> = declared
        .keys()
        .map(|name| (variable(name), name.as_str()))
        .collect();
    if by_variable.len() != declared.len() {
        return None;
    }
    if let Some(csv) = named {
        let names: BTreeSet<&str> = csv.split(',').filter(|n| !n.is_empty()).collect();
        if !names.iter().all(|name| declared.contains_key(*name)) {
            return None;
        }
        return Some(Selection::Named(
            names.into_iter().map(str::to_owned).collect(),
        ));
    }
    let own_script = std::env::var_os("OUT_DIR").is_some()
        && std::env::var_os("CARGO_MANIFEST_DIR").is_some_and(|dir| {
            host_manifest
                .parent()
                .is_some_and(|h| canonical(Path::new(&dir)) == canonical(h))
        });
    if !own_script {
        return Some(Selection::Default);
    }
    let mut seen: Vec<String> = by_variable
        .iter()
        .filter(|(variable, _)| std::env::var_os(variable).is_some())
        .map(|(_, name)| (*name).to_owned())
        .collect();
    seen.sort_unstable();
    Some(Selection::Seen(seen))
}

/// Cargo's tree for the host crate with the selected features, those features
/// as recorded, and the metadata that lists every package in the tree when it
/// is not `meta` (the defaults'). Features the build script saw that equal the
/// defaults are the defaults. `Ok(None)` when Cargo resolves none of it, or
/// the features it activates are not the ones the build script saw.
fn selected_tree(
    selection: Selection,
    workspace_root: &Path,
    host_manifest: &Path,
    host_pkg: &str,
    target: &str,
    tree_env: TreeEnv<'_>,
) -> Result<Option<(HostFeatures, Option<Value>, String)>, String> {
    let tree = |features: &HostFeatures| {
        host_tree(
            host_manifest,
            host_pkg,
            workspace_root,
            Some(target),
            features,
            tree_env,
            TreeFlags::None,
        )
    };
    let (features, closed) = match selection {
        Selection::Default => {
            let defaults = tree(&HostFeatures::Default)?;
            return Ok(defaults.map(|t| (HostFeatures::Default, None, t)));
        }
        Selection::Seen(seen) => {
            let Some(defaults) = tree(&HostFeatures::Default)? else {
                return Ok(None);
            };
            if root_features(&defaults).is_some_and(|d| d.into_iter().eq(seen.iter())) {
                return Ok(Some((HostFeatures::Default, None, defaults)));
            }
            (seen, true)
        }
        Selection::Named(named) => (named, false),
    };
    let Some(meta) = host_metadata(host_manifest, workspace_root, &features)? else {
        return Ok(None);
    };
    let Some(selected) = tree(&HostFeatures::Explicit(features.clone()))? else {
        return Ok(None);
    };
    let Some(active) = root_features(&selected) else {
        return Ok(None);
    };
    if closed
        && !active
            .iter()
            .copied()
            .eq(features.iter().map(String::as_str))
    {
        return Ok(None);
    }
    let active = active.into_iter().map(str::to_owned).collect();
    Ok(Some((HostFeatures::Explicit(active), Some(meta), selected)))
}

fn host_metadata(
    host_manifest: &Path,
    workspace_root: &Path,
    features: &[String],
) -> Result<Option<Value>, String> {
    let manifest = std::path::absolute(host_manifest)
        .map_err(|e| format!("{}: {e}", host_manifest.display()))?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = std::process::Command::new(cargo);
    command
        .current_dir(workspace_root)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--offline",
            "--locked",
            "--color",
            "never",
            "--manifest-path",
        ])
        .arg(&manifest)
        .arg("--no-default-features");
    if !features.is_empty() {
        command.args(["--features", &features.join(",")]);
    }
    let output = command
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !output.status.success() {
        return Ok(None);
    }
    serde_json::from_slice(&output.stdout)
        .map(Some)
        .map_err(|e| format!("cargo metadata: {e}"))
}

/// Whether `flagged` (`CARGO_ENCODED_RUSTFLAGS` or replayed `TargetCfg`) alters
/// Cargo's resolved tree for `host_manifest` relative to the unflagged tree.
/// Compares `--target <target>`, and when `target == build_host`, also compares
/// `cargo tree` without `--target` so builds invoked without `--target` catch
/// `[target.'cfg(…)'.build-dependencies]`. A failed flagged `cargo tree` counts
/// as a change.
#[allow(clippy::too_many_arguments)]
fn flags_change_tree(
    host_manifest: &Path,
    host_pkg: &str,
    workspace_root: &Path,
    target: &str,
    build_host: Option<&str>,
    features: &HostFeatures,
    tree_env: TreeEnv<'_>,
    unflagged_target_tree: &str,
    flagged: TreeFlags<'_>,
) -> Result<bool, String> {
    let Some(flagged_target) = host_tree(
        host_manifest,
        host_pkg,
        workspace_root,
        Some(target),
        features,
        tree_env,
        flagged,
    )?
    else {
        return Ok(true);
    };
    if flagged_target != unflagged_target_tree {
        return Ok(true);
    }
    if build_host == Some(target) {
        let plain_host = host_tree(
            host_manifest,
            host_pkg,
            workspace_root,
            None,
            features,
            tree_env,
            TreeFlags::None,
        )?;
        let flagged_host = host_tree(
            host_manifest,
            host_pkg,
            workspace_root,
            None,
            features,
            tree_env,
            flagged,
        )?;
        return Ok(!matches!((plain_host, flagged_host), (Some(a), Some(b)) if a == b));
    }
    Ok(false)
}

/// Compare unflagged vs flagged `cargo tree` when `selected_tree` returned
/// `None` (for example, a cfg flag disabled a `cfg(not(…))`-gated host
/// optional dependency under `default`, making Cargo's seen features fail the
/// unflagged closed check). Returns `true` whenever unflagged and flagged
/// outputs differ, and `false` when both match or fail identically under a
/// benign flag.
#[allow(clippy::too_many_arguments)]
fn flags_change_tree_when_unselected(
    host_manifest: &Path,
    host_pkg: &str,
    workspace_root: &Path,
    target: &str,
    build_host: Option<&str>,
    selection: &Selection,
    tree_env: TreeEnv<'_>,
    flagged: TreeFlags<'_>,
) -> Result<bool, String> {
    let mut candidates = vec![HostFeatures::Default];
    match selection {
        Selection::Seen(feats) | Selection::Named(feats) => {
            candidates.push(HostFeatures::Explicit(feats.clone()));
        }
        Selection::Default => {}
    }
    for features in &candidates {
        let plain_target = host_tree(
            host_manifest,
            host_pkg,
            workspace_root,
            Some(target),
            features,
            tree_env,
            TreeFlags::None,
        )?;
        let flagged_target = host_tree(
            host_manifest,
            host_pkg,
            workspace_root,
            Some(target),
            features,
            tree_env,
            flagged,
        )?;
        if plain_target != flagged_target {
            return Ok(true);
        }
        if build_host == Some(target) {
            let plain_host = host_tree(
                host_manifest,
                host_pkg,
                workspace_root,
                None,
                features,
                tree_env,
                TreeFlags::None,
            )?;
            let flagged_host = host_tree(
                host_manifest,
                host_pkg,
                workspace_root,
                None,
                features,
                tree_env,
                flagged,
            )?;
            if plain_host != flagged_host {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub(crate) struct ClosureSummary {
    pub(crate) dependencies: Vec<String>,
    pub(crate) resolve: String,
    pub(crate) has_host_units: bool,
    pub(crate) machine_links_overrides: Vec<String>,
}

pub(crate) struct TreeClosure<'a> {
    pub(crate) summary: Option<ClosureSummary>,
    pub(crate) locals: Option<HashSet<&'a str>>,
    pub(crate) has_links_script: bool,
}

#[derive(Clone, Eq, Hash, PartialEq)]
enum WalkNode<'a> {
    Target(TreeKey<'a>),
    Host(TreeKey<'a>),
}

/// The packages compiled into the data crate at `data_dir` when Cargo builds
/// `host_id` as `tree` shows it (LLP 1030.007 D3): target-side (`!for_host`)
/// edges and features, proc-macros, and the build-dependencies of each crate
/// whose build script Cargo schedules (respecting `target.<triple>.<links>`
/// overrides), with the features the build machine compiles them with. Also
/// returns whether any host unit runs in the closure, every local package in
/// the tree, and whether any crate in the closure has a `links` build script.
pub(crate) fn closure_from_tree<'a>(
    meta: &'a Value,
    lock: &[u8],
    host_id: &str,
    data_dir: &Path,
    tree: &str,
    triples: (&str, Option<&str>),
    links_overrides: &LinksOverrides,
) -> Result<TreeClosure<'a>, String> {
    let mut packages: HashMap<&'a str, PkgInfo<'a>> = HashMap::new();
    for package in items(&meta["packages"]) {
        let field = |key: &str| package[key].as_str();
        let (Some(id), Some(name), Some(version)) = (field("id"), field("name"), field("version"))
        else {
            return Err("cargo metadata lists a package without an id, name or version".into());
        };
        let source = field("source");
        let label = source.map_or_else(
            || format!("{name} {version}"),
            |source| dependency_entry(name, version, source),
        );
        let dir = source.is_none().then(|| {
            field("manifest_path")
                .and_then(|p| Path::new(p).parent())
                .map(canonical)
        });
        let has_kind = |want: &str| {
            items(&package["targets"]).any(|t| items(&t["kind"]).any(|k| k.as_str() == Some(want)))
        };
        packages.insert(
            id,
            PkgInfo {
                id,
                name,
                version,
                source,
                label,
                dir: dir.flatten(),
                is_proc_macro: has_kind("proc-macro"),
                has_build_script: has_kind("custom-build"),
                links: field("links"),
            },
        );
    }
    let mut by_nv: HashMap<(&str, &str), Vec<&PkgInfo<'a>>> = HashMap::new();
    for pkg in packages.values() {
        by_nv.entry((pkg.name, pkg.version)).or_default().push(pkg);
    }
    let Some(tree) = parse_tree(tree, host_id, &packages, &by_nv) else {
        return Ok(TreeClosure {
            summary: None,
            locals: None,
            has_links_script: false,
        });
    };
    let locals = tree.locals.clone();
    let Some(data_id) = data_package_id(meta, data_dir) else {
        return Ok(TreeClosure {
            summary: None,
            locals: Some(locals),
            has_links_script: false,
        });
    };
    let starts = find_data_starts(&tree, data_id, &packages);
    if starts.is_empty() {
        return Ok(TreeClosure {
            summary: None,
            locals: Some(locals),
            has_links_script: false,
        });
    }
    // Under feature resolver v2 a package compiles for the build machine
    // once, with one feature set, however many host units reach it.
    let mut host_features: HashMap<&'a str, &str> = HashMap::new();
    for node in tree.nodes.iter().filter(|n| n.for_host) {
        if let Some(prev) = host_features.insert(node.id, &node.features) {
            if prev != node.features {
                return Ok(TreeClosure {
                    summary: None,
                    locals: Some(locals),
                    has_links_script: false,
                });
            }
        }
    }
    let (target_triple, host_triple) = triples;
    let checksums = lock_checksums(lock);
    let (mut dependencies, mut lines, mut machine_links) =
        (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut reached: HashSet<WalkNode<'a>> = HashSet::new();
    let mut pending: Vec<WalkNode<'a>> = starts.into_iter().map(WalkNode::Target).collect();
    let (mut has_host_units, mut has_links_script) = (false, false);
    while let Some(node) = pending.pop() {
        if !reached.insert(node.clone()) {
            continue;
        }
        debug_assert!(reached.len() <= tree.nodes.len());
        let (key, side, side_triple) = match &node {
            WalkNode::Target(key) => (key, "target", Some(target_triple)),
            WalkNode::Host(key) => {
                has_host_units = true;
                (key, "host", host_triple)
            }
        };
        let pkg = &packages[key.id];
        if !record_pkg(pkg, &checksums, &mut dependencies, &mut lines) {
            return Ok(TreeClosure {
                summary: None,
                locals: Some(locals),
                has_links_script,
            });
        }
        lines.insert(format!(
            "{}\tfeatures\t{side}\t{}\n",
            pkg.label, key.features
        ));
        for child in tree.normal_edges.get(key).into_iter().flatten() {
            let child_label = &packages[child.id].label;
            if child.for_host {
                lines.insert(format!("{}\t{side}\t{child_label}\thost\n", pkg.label));
                pending.push(WalkNode::Host(child.clone()));
            } else {
                debug_assert!(
                    side == "target",
                    "a host unit's dependencies are host units"
                );
                lines.insert(format!("{}\t{side}\t{child_label}\ttarget\n", pkg.label));
                pending.push(WalkNode::Target(child.clone()));
            }
        }
        if pkg.has_build_script {
            if pkg.links.is_some() {
                has_links_script = true;
            }
            let override_kind = pkg.links.map_or(LinksOverrideKind::None, |links| {
                side_triple.map_or(LinksOverrideKind::None, |triple| {
                    links_overrides.classify(triple, links)
                })
            });
            if override_kind != LinksOverrideKind::None {
                let links = pkg.links.expect("override requires links");
                lines.insert(format!("{}\tlinks-override\t{side}\t{links}\n", pkg.label));
                if override_kind == LinksOverrideKind::Machine {
                    let triple = side_triple.expect("override requires triple");
                    machine_links.insert(format!("{triple}:{links}"));
                }
            } else {
                has_host_units = true;
                for child in tree.build_edges.get(key).into_iter().flatten() {
                    debug_assert!(child.for_host);
                    let child_label = &packages[child.id].label;
                    lines.insert(format!("{}\t{side}\t{child_label}\thost\n", pkg.label));
                    pending.push(WalkNode::Host(child.clone()));
                }
            }
        }
    }
    let mut digest = Sha256::new();
    digest.update(format!("{}\n", packages[data_id].label));
    lines.iter().for_each(|line| digest.update(line));
    let resolve = crate::compat::hex(&digest.finalize());
    Ok(TreeClosure {
        summary: Some(ClosureSummary {
            dependencies: dependencies.into_iter().collect(),
            resolve,
            has_host_units,
            machine_links_overrides: machine_links.into_iter().collect(),
        }),
        locals: Some(locals),
        has_links_script,
    })
}

fn record_pkg(
    pkg: &PkgInfo<'_>,
    checksums: &HashMap<(String, String, String), Option<String>>,
    dependencies: &mut BTreeSet<String>,
    lines: &mut BTreeSet<String>,
) -> bool {
    let Some(source) = pkg.source else {
        return true;
    };
    dependencies.insert(pkg.label.clone());
    // A git source names its commit; any other source's content is known
    // only by the lock's checksum.
    if source.starts_with("git+") {
        return true;
    }
    let ckey = (
        pkg.name.to_string(),
        pkg.version.to_string(),
        source.to_string(),
    );
    let Some(Some(checksum)) = checksums.get(&ckey) else {
        return false;
    };
    lines.insert(format!("{}\tchecksum\t{checksum}\n", pkg.label));
    true
}

/// Replay metadata for `dataCrate` stored outside `compat.inputs` so
/// `scripts/publisher.mjs` reproduces the binary's dependency selection on
/// another machine (LLP 1030.007 D3).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DataCrateReplay {
    /// Build machine triple that resolved the closure (`compat.buildHost`).
    pub build_host: Option<String>,
    /// Effective target cfg delta from `CARGO_ENCODED_RUSTFLAGS` when the
    /// flags left the build's tree unchanged (`compat.targetCfg`).
    pub target_cfg: Option<TargetCfg>,
    /// Active machine-local `[target.<triple>.<links>]` overrides formatted
    /// as `"<triple>:<links>"` (`compat.linksOverrides`).
    pub links_overrides: Vec<String>,
}

impl DataCrateReplay {
    pub(crate) fn write_json(&self, out: &mut String, emit: fn(&Value, &mut String)) {
        if let Some(build_host) = &self.build_host {
            out.push_str(",\"buildHost\":");
            emit(&serde_json::json!(build_host), out);
        }
        if let Some(target_cfg) = &self.target_cfg {
            if !target_cfg.is_empty() {
                out.push_str(",\"targetCfg\":");
                emit(&serde_json::json!(target_cfg), out);
            }
        }
        if !self.links_overrides.is_empty() {
            out.push_str(",\"linksOverrides\":");
            emit(&serde_json::json!(&self.links_overrides), out);
        }
    }
}

/// The data crate's closure for `data_crate` in `compat.rs`, with the build's
/// choices the publisher replays: non-default `host_features`, `buildHost`
/// hashed into `inputs.dataCrate` only when host units run (or when falling
/// back after reading Cargo's tree) and kept on `Compat` as replay metadata
/// alongside `targetCfg` and machine-local `linksOverrides`, plus `whole_lock`.
pub(crate) struct DataCrateResolution {
    pub(crate) closure: Option<(Vec<String>, String)>,
    pub(crate) host_features: Option<Vec<String>>,
    pub(crate) hashed_build_host: Option<String>,
    pub(crate) replay: DataCrateReplay,
    pub(crate) whole_lock: bool,
}

impl DataCrateResolution {
    pub(crate) fn apply(self, identity: &mut Value, lock_bytes: Option<&[u8]>) -> DataCrateReplay {
        match self.closure {
            Some((dependencies, resolve)) => {
                identity["dependencies"] = dependencies.into();
                identity["resolve"] = resolve.into();
            }
            None => {
                identity["lockfile"] = lock_bytes
                    .map(|b| crate::compat::hex(&Sha256::digest(b)))
                    .into();
            }
        }
        if let Some(build_host) = self.hashed_build_host {
            identity["buildHost"] = build_host.into();
        }
        if self.whole_lock {
            identity["wholeLock"] = true.into();
        }
        if let Some(features) = self.host_features {
            identity["hostFeatures"] = features.into();
        }
        self.replay
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_data_crate_closure(
    meta: &Value,
    app_dir: &Path,
    data_dir: &Path,
    (platform, target): (&str, &str),
    host_spec: HostSpec<'_>,
    lock: Option<&Path>,
    lock_bytes: Option<&[u8]>,
    host_ws: Option<&Path>,
) -> Result<DataCrateResolution, String> {
    let in_cargo_build = std::env::var_os("OUT_DIR").is_some();
    let env_whole_lock =
        std::env::var_os("EXACT_BAKE_WHOLE_LOCK").is_some_and(|v| !v.is_empty() && v != "0");
    // Cargo does not tell a build script about `--features dep/feat` or
    // `--workspace` feature unification, and does not notice an ordinary
    // directory replaced by a symlink to an older manifest. A Cargo build
    // Exact's builders did not start, a unit that reads the lock
    // (`EXACT_BAKE_WHOLE_LOCK=1`), and target rustflags that change Cargo's
    // resolved tree keep the lock's digest and record `wholeLock: true`, which
    // the publisher replays with `--whole-lock`.
    let forced_whole_lock =
        host_spec.whole_lock || env_whole_lock || (in_cargo_build && !is_managed_build());
    let cfg_delta = if forced_whole_lock {
        CfgDelta::Unchanged
    } else if in_cargo_build {
        host::target_cfg_delta(target)
    } else if let Some(cfg) = host_spec.target_cfg.filter(|c| !c.is_empty()) {
        CfgDelta::Changed(cfg.clone())
    } else {
        CfgDelta::Unchanged
    };
    let workspace_root = meta["workspace_root"].as_str().map(Path::new);
    let this_host = host::current_host();
    let build_host = host_spec
        .build_host
        .map(str::to_owned)
        .or_else(|| in_cargo_build.then(|| std::env::var("HOST").ok()).flatten())
        .or_else(|| this_host.clone())
        .filter(|h| h.contains('-'));
    // Cargo resolves another machine's host units only with this executable
    // answering as rustc for it.
    let (can_resolve_host, foreign_host) = match (build_host.as_deref(), this_host.as_deref()) {
        (Some(build), Some(this)) if build == this => (true, None),
        (Some(build), _) => (host_spec.rustc_wrapper.is_some(), Some(build)),
        (None, _) => (false, None),
    };
    let tree_env = TreeEnv {
        foreign_host,
        wrapper: host_spec.rustc_wrapper,
    };
    let host = host_package(meta, app_dir, platform, host_spec.crate_name);
    let effective_lock = workspace_root.and_then(effective_lock_path);
    let read = !forced_whole_lock && matching_effective_lock(meta, lock, lock_bytes).is_some();
    let resolver_v2 = read && workspace_root.is_some_and(|root| workspace_resolver_v2(meta, root));
    let selection = host.and_then(|(host_id, _, manifest)| {
        host_selection(meta, host_id, manifest, host_spec.features)
    });
    let can_select = resolver_v2 && target.contains('-') && can_resolve_host;
    let mut selected = match (can_select, workspace_root, host, selection.as_ref()) {
        (true, Some(root), Some((host_id, host_name, manifest)), Some(sel)) => selected_tree(
            sel.clone(),
            root,
            manifest,
            host_pkg_spec(host_id, host_name),
            target,
            tree_env,
        )?,
        _ => None,
    };
    let mut flags_affect_graph = false;
    let mut replay_target_cfg: Option<TargetCfg> = None;
    match cfg_delta {
        CfgDelta::Unchanged => {}
        CfgDelta::Unknown => {
            flags_affect_graph = true;
            selected = None;
        }
        CfgDelta::Changed(delta) => {
            let raw_flags = in_cargo_build
                .then(|| std::env::var_os("CARGO_ENCODED_RUSTFLAGS"))
                .flatten();
            let tree_flags = match raw_flags.as_deref() {
                Some(raw) => TreeFlags::Encoded(raw),
                None => TreeFlags::TargetCfg(&delta),
            };
            let changed = if let (
                Some((features, _, unflagged)),
                Some(root),
                Some((host_id, host_name, manifest)),
            ) = (&selected, workspace_root, host)
            {
                flags_change_tree(
                    manifest,
                    host_pkg_spec(host_id, host_name),
                    root,
                    target,
                    build_host.as_deref(),
                    features,
                    tree_env,
                    unflagged,
                    tree_flags,
                )?
            } else if let (true, Some(root), Some((host_id, host_name, manifest)), Some(sel)) =
                (can_select, workspace_root, host, selection.as_ref())
            {
                flags_change_tree_when_unselected(
                    manifest,
                    host_pkg_spec(host_id, host_name),
                    root,
                    target,
                    build_host.as_deref(),
                    sel,
                    tree_env,
                    tree_flags,
                )?
            } else {
                false
            };
            if changed {
                flags_affect_graph = true;
                selected = None;
            } else if selected.is_some() {
                replay_target_cfg = Some(delta);
            }
        }
    }
    let whole_lock = forced_whole_lock || flags_affect_graph;
    let managed = !whole_lock;
    let tree_meta = selected
        .as_ref()
        .and_then(|(_, explicit, _)| explicit.as_ref())
        .unwrap_or(meta);
    let links_overrides = match (&selected, workspace_root) {
        (Some(_), Some(root)) => cargo_links_overrides(root, app_dir, host_spec.links_overrides),
        _ => LinksOverrides::default(),
    };
    let tree_closure = match (&selected, host, lock_bytes) {
        (Some((_, _, tree)), Some((host_id, _, _)), Some(bytes)) => closure_from_tree(
            tree_meta,
            bytes,
            host_id,
            data_dir,
            tree,
            (target, build_host.as_deref()),
            &links_overrides,
        )?,
        _ => TreeClosure {
            summary: None,
            locals: None,
            has_links_script: false,
        },
    };
    let watch = if managed {
        closure_inputs(
            tree_meta,
            data_dir,
            host.map(|(id, _, manifest)| (id, manifest)),
            ClosureLocks {
                picked: lock,
                effective: effective_lock.as_deref(),
                host_ws,
                links_configs: tree_closure.has_links_script.then_some((
                    links_overrides.config_files.as_slice(),
                    links_overrides.absent_files.as_slice(),
                )),
            },
            resolver_v2,
            tree_closure.locals.as_ref(),
        )
    } else {
        let mut lock_inputs: BTreeSet<PathBuf> = lock
            .into_iter()
            .chain(effective_lock.as_deref())
            .filter(|p| p.is_file())
            .map(Path::to_path_buf)
            .collect();
        for ws in workspace_root
            .filter(|_| meta["resolve"].is_object())
            .into_iter()
            .chain(host_ws)
        {
            for name in ["Cargo.toml", "Cargo.lock"] {
                let file = ws.join(name);
                if file.is_file() {
                    lock_inputs.insert(file);
                }
            }
        }
        ClosureInputs {
            inputs: lock_inputs,
            absent_manifests: BTreeSet::new(),
            absent_configs: BTreeSet::new(),
            known: false,
        }
    };
    watch_closure(app_dir, lock, &watch);
    let summary = tree_closure.summary.filter(|_| watch.known);
    let (host_features, hashed_build_host, replay) = match (&selected, &summary) {
        (Some((features, _, _)), Some(summary)) => (
            features.clone(),
            summary.has_host_units.then(|| build_host.clone()).flatten(),
            DataCrateReplay {
                build_host,
                target_cfg: replay_target_cfg,
                links_overrides: summary.machine_links_overrides.clone(),
            },
        ),
        (Some((features, _, _)), None) => (
            features.clone(),
            build_host.clone(),
            DataCrateReplay {
                build_host,
                target_cfg: replay_target_cfg,
                links_overrides: Vec::new(),
            },
        ),
        (None, _) => (HostFeatures::Default, None, DataCrateReplay::default()),
    };
    Ok(DataCrateResolution {
        closure: summary.map(|s| (s.dependencies, s.resolve)),
        host_features: match host_features {
            HostFeatures::Explicit(features) => Some(features),
            HostFeatures::Default => None,
        },
        hashed_build_host,
        replay,
        whole_lock,
    })
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
#[path = "path_crates_tests.rs"]
mod tests;
