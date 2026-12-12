//! Lock checksum scanning, conservative manifest workspace/resolver scanning,
//! and Cargo build-script watches for `dataCrate` (LLP 1030.007 D3).
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use super::{canonical, items};

pub(super) type Paths = BTreeSet<PathBuf>;

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct ClosureInputs {
    pub(crate) inputs: Paths,
    /// Absent `Cargo.toml` workspace-manifest paths whose creation can move
    /// workspace discovery; widened through `optional_tree` when safe.
    pub(crate) absent_manifests: Paths,
    /// Absent Cargo config paths (`.cargo/config{,.toml}`,
    /// `$CARGO_HOME/config{,.toml}`, optional `include` targets); never
    /// widened to parent directories.
    pub(crate) absent_configs: Paths,
    pub(crate) known: bool,
}

/// Whether the workspace uses Cargo's feature resolver v2 or newer, which keeps
/// host-only `[build-dependencies]` and proc-macro feature resolution separate
/// from target features. Under resolver v1, a host-OS-conditional build
/// dependency can alter target features on one build machine and not another,
/// so the caller falls back to `dataCrate.lockfile`.
pub(crate) fn workspace_resolver_v2(meta: &Value, workspace_root: &Path) -> bool {
    let manifest = workspace_root.join("Cargo.toml");
    let Some(scan) = scan_manifest(&manifest) else {
        return false;
    };
    if !scan.readable || scan.ws_inline {
        return false;
    }
    if let Some(resolver) = scan.ws_resolver {
        return matches!(resolver.as_deref(), Some("2" | "3"));
    }
    if scan.pkg_inline {
        return false;
    }
    if let Some(resolver) = scan.pkg_resolver {
        return matches!(resolver.as_deref(), Some("2" | "3"));
    }
    let root_manifest = canonical(&manifest);
    items(&meta["packages"])
        .find(|p| {
            p["manifest_path"]
                .as_str()
                .is_some_and(|m| canonical(Path::new(m)) == root_manifest)
        })
        .and_then(|p| p["edition"].as_str())
        .and_then(|e| e.parse::<u32>().ok())
        .is_some_and(|edition| edition >= 2021)
}

/// The checksum of each `[[package]]` in a lock by name, version and source, `None` for one
/// listed twice, read only as Cargo writes it: a `key = "value"` to a line.
pub(super) fn lock_checksums(lock: &[u8]) -> HashMap<(String, String, String), Option<String>> {
    let (mut checksums, mut package, mut fields) = (HashMap::new(), false, HashMap::new());
    let text = std::str::from_utf8(lock).unwrap_or_default();
    for line in text.lines().chain(["["]) {
        if let Some((key, value)) = line.split_once(" = ").filter(|_| package) {
            fields.extend(string(value).map(|value| (key, value.to_string())));
        } else if line.starts_with('[') {
            let mut f = |key| fields.remove(key);
            if let (Some(n), Some(v), Some(s)) = (f("name"), f("version"), f("source")) {
                let entry = checksums.entry((n, v, s));
                entry.and_modify(|c| *c = None).or_insert(f("checksum"));
            }
            package = line == "[[package]]";
            fields.clear();
        }
    }
    checksums
}

/// A TOML string on one line with no escape, less a trailing comment.
fn string(raw: &str) -> Option<&str> {
    let raw = raw.trim();
    let quote = raw.chars().next().filter(|q| matches!(q, '"' | '\''))?;
    let (value, rest) = raw[1..].split_once(quote)?;
    let rest = rest.trim_start();
    (!value.contains('\\') && (rest.is_empty() || rest.starts_with('#'))).then_some(value)
}

/// The portion of a single TOML line before an unquoted `#` comment.
fn before_comment(line: &str) -> &str {
    let mut quote = None;
    let mut escaped = false;
    for (i, ch) in line.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if ch == '\\' => escaped = true,
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if matches!(ch, '"' | '\'') => quote = Some(ch),
            None if ch == '#' => return line[..i].trim_end(),
            None => {}
        }
    }
    line.trim_end()
}

/// The header text inside a single well-formed `[...]` or `[[...]]` line: no
/// unquoted commas or nested brackets, and only whitespace or `#` after it.
fn table_header(line: &str) -> Option<&str> {
    let (inner, rest) = if let Some(after) = line.strip_prefix("[[") {
        after.split_once("]]")?
    } else {
        line.strip_prefix('[')?.split_once(']')?
    };
    let inner = inner.trim();
    let rest = rest.trim_start();
    if inner.is_empty() || (!rest.is_empty() && !rest.starts_with('#')) {
        return None;
    }
    let mut quote = None;
    for ch in inner.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if matches!(ch, '"' | '\'') => quote = Some(ch),
            None if matches!(ch, '[' | ']' | ',') => return None,
            None => {}
        }
    }
    quote.is_none().then_some(inner)
}

/// Count unquoted `[` and `]` in a single TOML code slice.
fn unquoted_brackets(code: &str) -> (usize, usize) {
    let (mut open, mut close, mut quote, mut escaped) = (0, 0, None, false);
    for ch in code.chars() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if ch == '\\' => escaped = true,
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if matches!(ch, '"' | '\'') => quote = Some(ch),
            None if ch == '[' => open += 1,
            None if ch == ']' => close += 1,
            None => {}
        }
    }
    (open, close)
}

struct ManifestScan {
    own_workspace: bool,
    named_workspace: Option<String>,
    ws_resolver: Option<Option<String>>,
    pkg_resolver: Option<Option<String>>,
    ws_inline: bool,
    pkg_inline: bool,
    readable: bool,
}

/// Conservatively scan a Cargo manifest for workspace and resolver declarations.
/// Returns `None` on read error, multiline string (`"""`/`'''`), nested array,
/// escaped/quoted table header, or malformed `[`-prefixed line.
fn scan_manifest(manifest: &Path) -> Option<ManifestScan> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let (mut table, mut in_array) = (String::new(), false);
    let mut out = ManifestScan {
        own_workspace: false,
        named_workspace: None,
        ws_resolver: None,
        pkg_resolver: None,
        ws_inline: false,
        pkg_inline: false,
        readable: true,
    };
    let bare = |key: &str| key.replace(['"', '\'', ' ', '\t'], "");
    for line in text.lines().map(str::trim) {
        let code = before_comment(line);
        if code.is_empty() {
            continue;
        }
        if code.contains("\"\"\"") || code.contains("'''") {
            return None;
        }
        if in_array {
            let (open, close) = unquoted_brackets(code);
            if open > 0 {
                return None;
            }
            if close > 0 {
                in_array = false;
            }
            continue;
        }
        if code.starts_with('[') {
            let header = table_header(code)?;
            if header.contains('\\') || header.starts_with(['"', '\'']) {
                return None;
            }
            table = bare(header);
            out.own_workspace |= table == "workspace" || table.starts_with("workspace.");
            continue;
        }
        if let Some((key, value)) = code.split_once('=') {
            if key.contains('\\') {
                out.readable = false;
            }
            let val = value.trim();
            if val.starts_with('[') {
                let (open, close) = unquoted_brackets(val);
                if open > close + 1 {
                    return None;
                }
                if open > close {
                    in_array = true;
                }
            }
            let name = format!("{table}.{}", bare(key));
            let name = name.trim_start_matches('.');
            out.own_workspace |= name == "workspace" || name.starts_with("workspace.");
            // Cargo still reads the package table under its old name, `[project]`.
            match name {
                "package.workspace" | "project.workspace" => {
                    out.named_workspace = string(value).map(String::from);
                    out.readable &= out.named_workspace.is_some();
                }
                "workspace.resolver" => out.ws_resolver = Some(string(value).map(String::from)),
                "package.resolver" | "project.resolver" => {
                    out.pkg_resolver = Some(string(value).map(String::from));
                }
                "workspace" => out.ws_inline = true,
                "package" | "project" => out.pkg_inline = true,
                _ => {}
            }
        }
    }
    Some(out)
}

/// Conservatively scan a manifest for `[workspace]` and `package.workspace`.
/// Returns `(own_workspace, named_workspace, readable)`. An explicit `[workspace]`
/// root is honored even when `[package]` is written as an inline table.
pub(super) fn workspace_of(manifest: &Path) -> (bool, Option<String>, bool) {
    let Some(scan) = scan_manifest(manifest) else {
        return (false, None, false);
    };
    if scan.own_workspace {
        return (true, None, scan.readable);
    }
    (
        false,
        scan.named_workspace,
        scan.readable && !scan.pkg_inline,
    )
}

/// `path` with `.` and `..` taken away by name, as Cargo joins `package.workspace`.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => _ = out.pop(),
            part => out.push(part),
        }
    }
    out
}

/// Record absent and existing `<ancestor>/Cargo.toml` strictly between a
/// workspace member's directory and `root`, when the member lives outside
/// `exact` and declares neither `[workspace]` nor `package.workspace`.
fn watch_member_ancestors(
    member_dir: &Path,
    root: &Path,
    exact: &Path,
    inputs: &mut Paths,
    absent: &mut Paths,
) {
    let (own, named, readable) = workspace_of(&member_dir.join("Cargo.toml"));
    let open = !readable || (!own && named.is_none());
    let (dir_canon, root_canon) = (canonical(member_dir), canonical(root));
    if !open
        || dir_canon == root_canon
        || !dir_canon.starts_with(&root_canon)
        || dir_canon.starts_with(exact)
    {
        return;
    }
    let start = if member_dir.starts_with(root) {
        member_dir
    } else {
        dir_canon.as_path()
    };
    let stop = if member_dir.starts_with(root) {
        root
    } else {
        root_canon.as_path()
    };
    for ancestor in start.ancestors().skip(1) {
        if ancestor == stop {
            break;
        }
        let candidate = ancestor.join("Cargo.toml");
        if candidate.is_file() {
            inputs.insert(candidate);
        } else {
            absent.insert(candidate);
        }
    }
}

pub(super) struct ClosureLocks<'a> {
    pub(super) picked: Option<&'a Path>,
    pub(super) effective: Option<&'a Path>,
    pub(super) host_ws: Option<&'a Path>,
    pub(super) links_configs: Option<(&'a [PathBuf], &'a [PathBuf])>,
}

/// What `closure_from_tree` reads besides the trees, the absent workspace
/// manifests and absent Cargo config files that, made, would change its answer
/// (kept separate so config paths never widen to directory watches), and
/// whether `workspace_of` read each manifest that decides it.
pub(crate) fn closure_inputs(
    meta: &Value,
    data: &Path,
    host: Option<(&str, &Path)>,
    locks: ClosureLocks<'_>,
    read: bool,
    locals: Option<&HashSet<&str>>,
) -> ClosureInputs {
    let lock = locks.picked;
    let exact = canonical(&Path::new(env!("CARGO_MANIFEST_DIR")).join(".."));
    let members = items(&meta["workspace_members"]).filter_map(Value::as_str);
    let members: HashSet<_> = members.collect();
    let root = meta["workspace_root"].as_str().map(Path::new);
    let mut inputs: BTreeSet<_> = lock.into_iter().map(Path::to_path_buf).collect();
    inputs.extend(locks.effective.map(Path::to_path_buf));
    inputs.extend(root.map(|d| d.join("Cargo.toml")));
    if meta["resolve"].is_object() {
        inputs.extend(root.map(|d| d.join("Cargo.lock")));
    }
    if let Some(ws) = locks.host_ws {
        inputs.insert(ws.join("Cargo.toml"));
        inputs.insert(ws.join("Cargo.lock"));
    }
    let (mut absent_manifests, mut known) = (BTreeSet::new(), true);
    if let Some(dir) = lock.and_then(Path::parent) {
        let beside = dir.join("Cargo.toml");
        let (own, named, readable) = workspace_of(&data.join("Cargo.toml"));
        let open = !readable || (!own && named.is_none());
        if beside.is_file() {
            inputs.insert(beside);
        } else if open && canonical(data).starts_with(canonical(dir)) {
            absent_manifests.insert(beside);
        }
    }
    if let Some(root) = root {
        let data_canon = canonical(data);
        if let Some(data_dir) = items(&meta["packages"])
            .filter(|p| p["id"].as_str().is_some_and(|id| members.contains(id)))
            .filter_map(|p| {
                p["manifest_path"]
                    .as_str()
                    .and_then(|m| Path::new(m).parent())
            })
            .find(|dir| canonical(dir) == data_canon)
        {
            watch_member_ancestors(data_dir, root, &exact, &mut inputs, &mut absent_manifests);
        }
        if let Some((host_id, host_manifest)) = host {
            if members.contains(host_id) {
                if let Some(host_dir) = host_manifest.parent() {
                    watch_member_ancestors(
                        host_dir,
                        root,
                        &exact,
                        &mut inputs,
                        &mut absent_manifests,
                    );
                }
            }
        }
    }
    for package in items(&meta["packages"]).filter(|p| read && p["source"].is_null()) {
        let id = package["id"].as_str().unwrap_or_default();
        if let Some(used) = locals {
            if !used.contains(id) {
                continue;
            }
        }
        let Some(manifest) = package["manifest_path"].as_str().map(Path::new) else {
            continue;
        };
        inputs.insert(manifest.to_path_buf());
        if members.contains(id) {
            continue;
        }
        let (own, named, readable) = workspace_of(manifest);
        known &= readable;
        // A manifest with a `[workspace]` is its own root: Cargo looks no higher.
        if own {
            continue;
        }
        let named = named.map(|named| lexical(&manifest.with_file_name(named).join("Cargo.toml")));
        let mut searching = named.is_none() && !canonical(manifest).starts_with(&exact);
        inputs.extend(named);
        let mut below = Vec::new();
        for above in manifest.ancestors().skip(2).map(|d| d.join("Cargo.toml")) {
            if !above.is_file() {
                below.extend(searching.then_some(above));
                continue;
            }
            if searching {
                let (above_own, _, above_readable) = workspace_of(&above);
                known &= above_readable;
                if above_own || !above_readable {
                    absent_manifests.extend(below.drain(..));
                    searching = false;
                }
            }
            inputs.insert(above);
        }
    }
    let mut absent_configs = BTreeSet::new();
    if let Some((configs, absent_cfg)) = locks.links_configs {
        inputs.extend(configs.iter().cloned());
        absent_configs.extend(
            absent_cfg
                .iter()
                .filter(|path| !path.is_file() && !path.is_dir())
                .cloned(),
        );
    }
    inputs.retain(|path| path.is_file());
    ClosureInputs {
        inputs,
        absent_manifests,
        absent_configs,
        known,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LinksOverrideKind {
    None,
    Project,
    Machine,
}

/// `[target.<triple>.<links>]` build-script overrides declared in Cargo's
/// configuration hierarchy for a workspace (LLP 1030.007 D3), split into
/// project-scoped overrides (from the workspace/app tree) and machine-local
/// overrides (from ancestors above the project root, `$CARGO_HOME`, or
/// replayed from a cohort receipt).
#[derive(Default)]
pub(crate) struct LinksOverrides {
    project: HashSet<(String, String)>,
    machine: HashSet<(String, String)>,
    pub(crate) config_files: Vec<PathBuf>,
    pub(crate) absent_files: Vec<PathBuf>,
}

impl LinksOverrides {
    pub(crate) fn classify(&self, triple: &str, links: &str) -> LinksOverrideKind {
        if self.project.iter().any(|(t, l)| t == triple && l == links) {
            LinksOverrideKind::Project
        } else if self.machine.iter().any(|(t, l)| t == triple && l == links) {
            LinksOverrideKind::Machine
        } else {
            LinksOverrideKind::None
        }
    }
}

const NON_LINKS_TARGET_KEYS: &[&str] = &["linker", "runner", "rustflags", "rustdocflags"];
const MAX_CONFIG_FILES: usize = 128;
const MAX_INCLUDE_DEPTH: usize = 32;

fn is_links_name(name: &str) -> bool {
    !name.is_empty() && !NON_LINKS_TARGET_KEYS.contains(&name)
}

fn is_target_triple(name: &str) -> bool {
    name.contains('-') && !name.starts_with("cfg(")
}

fn cargo_home_dir() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("CARGO_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(home));
    }
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
        .map(|home| PathBuf::from(home).join(".cargo"))
}

/// Directories whose `.cargo/config{,.toml}` belong to the project source
/// rather than the build machine: from `workspace_root` up to `app_dir` when
/// `workspace_root` sits beneath `app_dir` (e.g. `<app>/.exact/shells`), else
/// `workspace_root` alone.
fn project_config_ancestors(workspace_root: &Path, app_dir: &Path) -> (PathBuf, Vec<PathBuf>) {
    let ws_canon = canonical(workspace_root);
    let app_canon = canonical(app_dir);
    if ws_canon.starts_with(&app_canon) {
        let (start, stop) = if workspace_root.starts_with(app_dir) {
            (workspace_root, app_dir)
        } else {
            (ws_canon.as_path(), app_canon.as_path())
        };
        let mut dirs = Vec::new();
        for ancestor in start.ancestors() {
            dirs.push(ancestor.to_path_buf());
            if ancestor == stop {
                break;
            }
        }
        (app_canon, dirs)
    } else {
        (ws_canon, vec![workspace_root.to_path_buf()])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ConfigInclude {
    pub(super) path: String,
    pub(super) optional: bool,
}

fn load_config_file(
    path: &Path,
    is_project: bool,
    allow_machine: bool,
    project_root_canon: &Path,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    out: &mut LinksOverrides,
) {
    if depth > MAX_INCLUDE_DEPTH || out.config_files.len() >= MAX_CONFIG_FILES {
        return;
    }
    let canon = canonical(path);
    let file_is_project = is_project && canon.starts_with(project_root_canon);
    if !file_is_project && !allow_machine {
        return;
    }
    if !visited.insert(canon) {
        return;
    }
    out.config_files.push(path.to_path_buf());
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let mut file_overrides = HashSet::new();
    let mut includes = Vec::new();
    parse_config_file(&text, &mut file_overrides, &mut includes);
    if file_is_project {
        out.project.extend(file_overrides);
    } else {
        out.machine.extend(file_overrides);
    }
    let base = path.parent().unwrap_or_else(|| Path::new(""));
    for inc in includes {
        let inc_path = if Path::new(&inc.path).is_absolute() {
            PathBuf::from(&inc.path)
        } else {
            lexical(&base.join(&inc.path))
        };
        if inc_path.is_file() {
            load_config_file(
                &inc_path,
                file_is_project,
                allow_machine,
                project_root_canon,
                depth + 1,
                visited,
                out,
            );
        } else if inc.optional {
            out.absent_files.push(inc_path);
        }
    }
}

/// Discover `[target.<triple>.<links>]` overrides from Cargo's hierarchical
/// configuration (`workspace_root` ancestors' `.cargo/config{,.toml}`, then
/// `$CARGO_HOME/config{,.toml}`, following nested `include` directives).
/// When `replayed_machine` is `Some`, only project-scoped configs are read
/// from disk (out-of-project `include`s and symlinks are skipped) and
/// `replayed_machine` supplies the machine-local overrides so publisher replay
/// is independent of the publisher's own `$CARGO_HOME`.
pub(crate) fn cargo_links_overrides(
    workspace_root: &Path,
    app_dir: &Path,
    replayed_machine: Option<&[(String, String)]>,
) -> LinksOverrides {
    cargo_links_overrides_with_home(workspace_root, app_dir, replayed_machine, cargo_home_dir())
}

pub(super) fn cargo_links_overrides_with_home(
    workspace_root: &Path,
    app_dir: &Path,
    replayed_machine: Option<&[(String, String)]>,
    cargo_home: Option<PathBuf>,
) -> LinksOverrides {
    let (project_root_canon, project_dirs) = project_config_ancestors(workspace_root, app_dir);
    let project_dir_canons: HashSet<PathBuf> = project_dirs.iter().map(|d| canonical(d)).collect();
    let allow_machine = replayed_machine.is_none();
    let mut out = LinksOverrides::default();
    let mut seen_dirs = HashSet::new();
    let mut visited_files = HashSet::new();
    let mut check_dir = |cargo_dir: PathBuf, is_project: bool| {
        if !seen_dirs.insert(canonical(&cargo_dir)) {
            return;
        }
        // Cargo reads `config` before `config.toml` and ignores `config.toml`
        // when `config` exists in the same directory.
        let legacy = cargo_dir.join("config");
        let modern = cargo_dir.join("config.toml");
        if !cargo_dir.is_dir() {
            out.absent_files.push(legacy);
            out.absent_files.push(modern);
            return;
        }
        if legacy.is_file() {
            load_config_file(
                &legacy,
                is_project,
                allow_machine,
                &project_root_canon,
                0,
                &mut visited_files,
                &mut out,
            );
        } else if modern.is_file() {
            out.absent_files.push(legacy);
            load_config_file(
                &modern,
                is_project,
                allow_machine,
                &project_root_canon,
                0,
                &mut visited_files,
                &mut out,
            );
        } else {
            out.absent_files.push(legacy);
            out.absent_files.push(modern);
        }
    };
    if let Some(replayed) = replayed_machine {
        for dir in &project_dirs {
            check_dir(dir.join(".cargo"), true);
        }
        for (triple, links) in replayed {
            out.machine.insert((triple.clone(), links.clone()));
        }
    } else {
        for ancestor in workspace_root.ancestors() {
            let is_project = project_dir_canons.contains(&canonical(ancestor));
            check_dir(ancestor.join(".cargo"), is_project);
        }
        if let Some(home) = cargo_home {
            check_dir(home, false);
        }
    }
    let mut seen_absent = HashSet::new();
    out.absent_files
        .retain(|path| !path.is_file() && !path.is_dir() && seen_absent.insert(path.clone()));
    out
}

/// Parse a dotted TOML key path (`a.b."c.d".'e'`) into its segments.
fn parse_toml_keys(raw: &str) -> Option<Vec<String>> {
    let bytes = raw.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    loop {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let seg = match bytes[i] {
            b'"' => {
                i += 1;
                let mut s = String::new();
                let mut closed = false;
                while i < bytes.len() {
                    let b = bytes[i];
                    i += 1;
                    if b == b'"' {
                        closed = true;
                        break;
                    }
                    if b == b'\\' {
                        if i >= bytes.len() {
                            return None;
                        }
                        let esc = bytes[i];
                        i += 1;
                        match esc {
                            b'"' | b'\\' => s.push(esc as char),
                            _ => return None,
                        }
                    } else {
                        let ch = raw[i - 1..].chars().next()?;
                        s.push(ch);
                        i += ch.len_utf8() - 1;
                    }
                }
                if !closed {
                    return None;
                }
                s
            }
            b'\'' => {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != b'\'' {
                    i += 1;
                }
                if i >= bytes.len() {
                    return None;
                }
                let s = raw[start..i].to_string();
                i += 1;
                s
            }
            _ => {
                let start = i;
                while i < bytes.len()
                    && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'-'))
                {
                    i += 1;
                }
                if i == start {
                    return None;
                }
                raw[start..i].to_string()
            }
        };
        out.push(seg);
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
            i += 1;
        }
        if i >= bytes.len() {
            return Some(out);
        }
        if bytes[i] != b'.' {
            return None;
        }
        i += 1;
    }
}

/// Split a single TOML line at its first unquoted `=`.
fn split_unquoted_eq(code: &str) -> Option<(&str, &str)> {
    let mut quote = None;
    let mut escaped = false;
    for (i, ch) in code.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if ch == '\\' => escaped = true,
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if matches!(ch, '"' | '\'') => quote = Some(ch),
            None if ch == '=' => return Some((&code[..i], &code[i + 1..])),
            None => {}
        }
    }
    None
}

/// Update multiline bracket/brace nesting depth from an unquoted TOML slice.
fn update_nesting(code: &str, array_depth: &mut usize, brace_depth: &mut usize) {
    let mut quote = None;
    let mut escaped = false;
    for ch in code.chars() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if ch == '\\' => escaped = true,
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if matches!(ch, '"' | '\'') => quote = Some(ch),
            None if ch == '[' => *array_depth += 1,
            None if ch == ']' => *array_depth = array_depth.saturating_sub(1),
            None if ch == '{' => *brace_depth += 1,
            None if ch == '}' => *brace_depth = brace_depth.saturating_sub(1),
            None => {}
        }
    }
}

/// Scan `target.<triple> = { ... }` for inline links override tables.
fn scan_inline_target_table(val: &str, triple: &str, overrides: &mut HashSet<(String, String)>) {
    let Some(inner) = val.strip_prefix('{') else {
        return;
    };
    let Some((entries, _)) = split_inline_table_entries(inner) else {
        return;
    };
    for entry in entries {
        let Some((lhs, rhs)) = split_unquoted_eq(entry.trim()) else {
            continue;
        };
        let Some(keys) = parse_toml_keys(lhs.trim()) else {
            continue;
        };
        let rhs = rhs.trim();
        if (keys.len() == 1 && is_links_name(&keys[0]) && rhs.starts_with('{'))
            || (keys.len() >= 2 && is_links_name(&keys[0]))
        {
            overrides.insert((triple.to_string(), keys[0].clone()));
        }
    }
}

/// Advance past a multiline string delimiter on `line`, returning the suffix
/// after the closing delimiter when closed on this line.
fn close_multiline<'a>(line: &'a str, delim: &str) -> Option<&'a str> {
    let basic = delim == "\"\"\"";
    let needle = delim.as_bytes();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if basic && bytes[i] == b'\\' {
            i += 1;
            if i < bytes.len() {
                i += line[i..].chars().next().map_or(1, char::len_utf8);
            }
            continue;
        }
        if bytes[i..].starts_with(needle) {
            return Some(&line[i + 3..]);
        }
        i += 1;
    }
    None
}

/// Strip comments and track multiline strings (`"""` / `'''`) on a single line.
/// Returns the unquoted code prefix before any `#` comment or unclosed
/// multiline string.
fn strip_config_line<'a>(line: &'a str, in_ml: &mut Option<&'static str>) -> &'a str {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(b'"') if escaped => {
                escaped = false;
                i += 1;
            }
            Some(b'"') if b == b'\\' => {
                escaped = true;
                i += 1;
            }
            Some(q) if b == q => {
                quote = None;
                i += 1;
            }
            Some(_) => i += 1,
            None if bytes[i..].starts_with(b"\"\"\"") => {
                if let Some(rest) = close_multiline(&line[i + 3..], "\"\"\"") {
                    i = line.len() - rest.len();
                } else {
                    *in_ml = Some("\"\"\"");
                    return line[..i].trim();
                }
            }
            None if bytes[i..].starts_with(b"'''") => {
                if let Some(rest) = close_multiline(&line[i + 3..], "'''") {
                    i = line.len() - rest.len();
                } else {
                    *in_ml = Some("'''");
                    return line[..i].trim();
                }
            }
            None if b == b'"' || b == b'\'' => {
                quote = Some(b);
                i += 1;
            }
            None if b == b'#' => return line[..i].trim(),
            None => i += 1,
        }
    }
    line.trim()
}

/// Parse a single-line TOML basic or literal string at the start of `raw`,
/// returning `(decoded, remainder)`.
fn parse_toml_string_value(raw: &str) -> Option<(String, &str)> {
    let bytes = raw.as_bytes();
    let quote = *bytes.first()?;
    if quote == b'\'' {
        let end = raw[1..].find('\'')?;
        return Some((raw[1..1 + end].to_string(), &raw[2 + end..]));
    }
    if quote != b'"' {
        return None;
    }
    let mut out = String::new();
    let mut i = 1;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        if b == b'"' {
            return Some((out, &raw[i..]));
        }
        if b == b'\\' {
            if i >= bytes.len() {
                return None;
            }
            let esc = bytes[i];
            i += 1;
            match esc {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                _ => return None,
            }
        } else {
            let ch = raw[i - 1..].chars().next()?;
            out.push(ch);
            i += ch.len_utf8() - 1;
        }
    }
    None
}

/// Split an inline TOML table `{ ... }` (after the leading `{`) into top-level
/// comma-separated entries, returning `(entries, remainder_after_close_brace)`.
fn split_inline_table_entries(inner: &str) -> Option<(Vec<&str>, &str)> {
    let (mut depth_brace, mut depth_bracket) = (1usize, 0usize);
    let (mut quote, mut escaped) = (None, false);
    let mut start = 0usize;
    let mut entries = Vec::new();
    for (i, ch) in inner.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if ch == '\\' => escaped = true,
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if matches!(ch, '"' | '\'') => quote = Some(ch),
            None if ch == '{' => depth_brace += 1,
            None if ch == '}' => {
                depth_brace -= 1;
                if depth_brace == 0 {
                    entries.push(&inner[start..i]);
                    return Some((entries, &inner[i + 1..]));
                }
            }
            None if ch == '[' => depth_bracket += 1,
            None if ch == ']' => depth_bracket = depth_bracket.saturating_sub(1),
            None if ch == ',' && depth_brace == 1 && depth_bracket == 0 => {
                entries.push(&inner[start..i]);
                start = i + 1;
            }
            None => {}
        }
    }
    None
}

/// Parse Cargo's top-level `include = [...]` array of string paths and/or
/// `{ path = "...", optional = true|false }` inline tables.
fn parse_include_array(raw: &str, out: &mut Vec<ConfigInclude>) {
    let Some(mut rest) = raw.trim().strip_prefix('[') else {
        return;
    };
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() || rest.starts_with(']') {
            break;
        }
        if rest.starts_with(['"', '\'']) {
            let Some((path, after)) = parse_toml_string_value(rest) else {
                break;
            };
            if !path.is_empty() {
                out.push(ConfigInclude {
                    path,
                    optional: false,
                });
            }
            rest = after;
        } else if let Some(inner) = rest.strip_prefix('{') {
            let Some((entries, after)) = split_inline_table_entries(inner) else {
                break;
            };
            let (mut path, mut optional) = (None, false);
            for entry in entries {
                let entry = entry.trim();
                if entry.is_empty() {
                    continue;
                }
                let Some((lhs, rhs)) = split_unquoted_eq(entry) else {
                    continue;
                };
                let Some(keys) = parse_toml_keys(lhs.trim()) else {
                    continue;
                };
                let rhs = rhs.trim();
                match keys.as_slice() {
                    [k] if k == "path" => {
                        if let Some((s, tail)) = parse_toml_string_value(rhs) {
                            if tail.trim().is_empty() && !s.is_empty() {
                                path = Some(s);
                            }
                        }
                    }
                    [k] if k == "optional" => {
                        if rhs == "true" {
                            optional = true;
                        } else if rhs == "false" {
                            optional = false;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(path) = path {
                out.push(ConfigInclude { path, optional });
            }
            rest = after;
        } else {
            break;
        }
    }
}

/// Conservatively scan a Cargo config file for `[target.<triple>.<links>]`
/// build-script overrides and `include` directives. Unrecognized syntax yields
/// no override (safe: keeps the build script's dependencies rather than
/// dropping them).
pub(super) fn parse_config_file(
    text: &str,
    overrides: &mut HashSet<(String, String)>,
    includes: &mut Vec<ConfigInclude>,
) {
    let mut table: Vec<String> = Vec::new();
    let mut valid_table = true;
    let mut in_include_aot = false;
    let (mut aot_path, mut aot_optional): (Option<String>, bool) = (None, false);
    let mut in_ml: Option<&'static str> = None;
    let mut array_depth = 0usize;
    let mut brace_depth = 0usize;
    let mut collecting_include: Option<String> = None;
    let flush_aot = |in_aot: &mut bool,
                     path: &mut Option<String>,
                     optional: &mut bool,
                     includes: &mut Vec<ConfigInclude>| {
        if *in_aot {
            if let Some(p) = path.take().filter(|s| !s.is_empty()) {
                includes.push(ConfigInclude {
                    path: p,
                    optional: *optional,
                });
            }
            *in_aot = false;
            *optional = false;
        }
    };
    for raw_line in text.lines() {
        let line = if let Some(delim) = in_ml {
            let Some(rest) = close_multiline(raw_line, delim) else {
                continue;
            };
            in_ml = None;
            let code = strip_config_line(rest, &mut in_ml);
            update_nesting(code, &mut array_depth, &mut brace_depth);
            if array_depth == 0 && brace_depth == 0 {
                collecting_include = None;
            }
            continue;
        } else {
            raw_line
        };
        let code = strip_config_line(line, &mut in_ml);
        if let Some(buf) = collecting_include.as_mut() {
            if !code.is_empty() {
                buf.push(' ');
                buf.push_str(code);
                update_nesting(code, &mut array_depth, &mut brace_depth);
            }
            if array_depth == 0 && brace_depth == 0 {
                if let Some(done) = collecting_include.take() {
                    parse_include_array(&done, includes);
                }
            }
            continue;
        }
        if array_depth > 0 || brace_depth > 0 {
            update_nesting(code, &mut array_depth, &mut brace_depth);
            continue;
        }
        if code.is_empty() {
            continue;
        }
        if code.starts_with('[') {
            flush_aot(
                &mut in_include_aot,
                &mut aot_path,
                &mut aot_optional,
                includes,
            );
            if code.starts_with("[[") {
                valid_table = false;
                if table_header(code)
                    .and_then(parse_toml_keys)
                    .is_some_and(|segs| segs.as_slice() == ["include"])
                {
                    in_include_aot = true;
                    table.clear();
                }
                continue;
            }
            if let Some(segs) = table_header(code).and_then(parse_toml_keys) {
                if segs.len() == 3
                    && segs[0] == "target"
                    && is_target_triple(&segs[1])
                    && is_links_name(&segs[2])
                {
                    overrides.insert((segs[1].clone(), segs[2].clone()));
                }
                table = segs;
                valid_table = true;
            } else {
                valid_table = false;
            }
            continue;
        }
        let Some((lhs, rhs)) = split_unquoted_eq(code) else {
            continue;
        };
        let rhs = rhs.trim();
        if in_include_aot {
            if let Some(key_segs) = parse_toml_keys(lhs.trim()) {
                match key_segs.as_slice() {
                    [k] if k == "path" => {
                        if let Some((s, tail)) = parse_toml_string_value(rhs) {
                            if tail.trim().is_empty() && !s.is_empty() {
                                aot_path = Some(s);
                            }
                        }
                    }
                    [k] if k == "optional" => {
                        if rhs == "true" {
                            aot_optional = true;
                        } else if rhs == "false" {
                            aot_optional = false;
                        }
                    }
                    _ => {}
                }
            }
            update_nesting(rhs, &mut array_depth, &mut brace_depth);
            continue;
        }
        if valid_table {
            if let Some(key_segs) = parse_toml_keys(lhs.trim()) {
                if table.is_empty() && key_segs.as_slice() == ["include"] && rhs.starts_with('[') {
                    update_nesting(rhs, &mut array_depth, &mut brace_depth);
                    if array_depth == 0 && brace_depth == 0 {
                        parse_include_array(rhs, includes);
                    } else {
                        collecting_include = Some(rhs.to_string());
                    }
                    continue;
                }
                let mut full = Vec::with_capacity(table.len() + key_segs.len());
                full.extend(table.iter().cloned());
                full.extend(key_segs);
                if full.first().map(String::as_str) == Some("target")
                    && full.get(1).is_some_and(|t| is_target_triple(t))
                {
                    match full.len() {
                        2 if rhs.starts_with('{') => {
                            scan_inline_target_table(rhs, &full[1], overrides);
                        }
                        3 if is_links_name(&full[2]) && rhs.starts_with('{') => {
                            overrides.insert((full[1].clone(), full[2].clone()));
                        }
                        n if n >= 4 && is_links_name(&full[2]) => {
                            overrides.insert((full[1].clone(), full[2].clone()));
                        }
                        _ => {}
                    }
                }
            }
        }
        update_nesting(rhs, &mut array_depth, &mut brace_depth);
    }
    flush_aot(
        &mut in_include_aot,
        &mut aot_path,
        &mut aot_optional,
        includes,
    );
}

#[cfg(test)]
pub(super) fn parse_config_links(text: &str, overrides: &mut HashSet<(String, String)>) {
    parse_config_file(text, overrides, &mut Vec::new());
}

/// The lockfile path Cargo resolves against for `workspace_root`:
/// `CARGO_RESOLVER_LOCKFILE_PATH` when set (empty rejected as Cargo does),
/// else `<workspace_root>/Cargo.lock`.
pub(super) fn effective_lock_path(workspace_root: &Path) -> Option<PathBuf> {
    match std::env::var_os("CARGO_RESOLVER_LOCKFILE_PATH") {
        Some(raw) if raw.is_empty() => None,
        Some(raw) => {
            let path = PathBuf::from(raw);
            Some(if path.is_absolute() {
                path
            } else {
                workspace_root.join(path)
            })
        }
        None => Some(workspace_root.join("Cargo.lock")),
    }
}

/// Verify that `lock` (what `lockfile()` picked) matches Cargo's effective
/// lock for `meta`'s workspace — either the same canonical file or a
/// byte-identical copy (such as a captured `app/Cargo.lock` copied into
/// `.exact/shells/Cargo.lock`, or `CARGO_RESOLVER_LOCKFILE_PATH` pointing at
/// that lock).
pub(super) fn matching_effective_lock(
    meta: &Value,
    lock: Option<&Path>,
    lock_bytes: Option<&[u8]>,
) -> Option<PathBuf> {
    let (lock, lock_bytes) = (lock?, lock_bytes?);
    let root = meta["workspace_root"].as_str().map(Path::new)?;
    let effective = effective_lock_path(root)?;
    if !effective.is_file() {
        return None;
    }
    if canonical(&effective) == canonical(lock) {
        return Some(effective);
    }
    let effective_bytes = std::fs::read(&effective).ok()?;
    (effective_bytes.as_slice() == lock_bytes).then_some(effective)
}

/// Whether this build script is running under Exact's managed builder
/// (`buildBake` / `cargoBakeInputs`), which proves single-package feature
/// selection (no unobservable `--features dep/feat` or `--workspace`) and
/// tracks bytes plus link traces (`watchLinkTrace`) for every watched input.
pub(super) fn is_managed_build() -> bool {
    let at = |name| std::env::var_os(name).and_then(|dir| std::fs::canonicalize(dir).ok());
    at("EXACT_BAKE_PACKAGE_DIR").is_some_and(|d| Some(d) == at("CARGO_MANIFEST_DIR"))
}

pub(super) fn watch_closure_lines(
    app_dir: &Path,
    lock: Option<&Path>,
    watch: &ClosureInputs,
    out: &Path,
    managed: bool,
    named_lock: Option<&std::ffi::OsStr>,
) -> Vec<String> {
    let mut lines = vec![
        "cargo:rerun-if-env-changed=CARGO_HOME".into(),
        "cargo:rerun-if-env-changed=CARGO_RESOLVER_LOCKFILE_PATH".into(),
        "cargo:rerun-if-env-changed=EXACT_APP_LOCK".into(),
        "cargo:rerun-if-env-changed=EXACT_BAKE_PACKAGE_DIR".into(),
        "cargo:rerun-if-env-changed=EXACT_BAKE_INPUTS".into(),
        "cargo:rerun-if-env-changed=EXACT_BAKE_WHOLE_LOCK".into(),
    ];
    // A builder names the lock it saw picked (`bakeWatchEnv`, scripts/app.mjs).
    // Unnamed or stale, each lock `lockfile()` would pick first stays a missing
    // input, which bakes on every build (as in js/bake/src/lib.rs).
    let named = named_lock.map(|named| (!named.is_empty()).then(|| canonical(Path::new(named))));
    let app = canonical(app_dir);
    let mut order: Vec<_> = app.ancestors().map(|d| d.join("Cargo.lock")).collect();
    order.insert(1, app.join(".exact/shells/Cargo.lock"));
    for earlier in order.iter().take_while(|lock| !lock.is_file()) {
        lines.push(format!(
            "cargo:metadata=exact-compat-input={}",
            earlier.display()
        ));
        if named != Some(lock.map(canonical)) {
            lines.push(format!("cargo:rerun-if-changed={}", earlier.display()));
        }
    }
    // As an absent package design (contract/cli/src/rerun.rs): the builder
    // tracks its creation; a direct build watches its nearest ancestor unless
    // that directory holds build outputs or the app itself.
    let mut outputs = crate::receipt::watch::bake_outputs(out);
    outputs.push(app_dir.to_path_buf());
    for path in &watch.absent_manifests {
        lines.push(format!(
            "cargo:metadata=exact-compat-input={}",
            path.display()
        ));
        let watched = crate::receipt::watch::optional_tree(path, &outputs);
        if !managed || watched.is_dir() {
            lines.push(format!("cargo:rerun-if-changed={}", watched.display()));
        }
    }
    // Absent Cargo config paths must never pass through `optional_tree`
    // directory widening (which would watch `$CARGO_HOME`, `<app>/.exact`,
    // ancestor directories, or an optional include's parent). On managed
    // builds `cargoBakeInputs` (`watchedDigest`) and `completeBuild`
    // (`binary.missing`) track their absence by exact path.
    for path in &watch.absent_configs {
        debug_assert!(
            !path.is_dir(),
            "absent Cargo config path must not be a directory: {}",
            path.display()
        );
        lines.push(format!(
            "cargo:metadata=exact-compat-input={}",
            path.display()
        ));
        if !managed {
            lines.push(format!("cargo:rerun-if-changed={}", path.display()));
        }
    }
    // Cargo's stat follows symlinks and checks only mtime, so a direct Cargo
    // build misses a retargeted symlink to an older file. Managed builders
    // digest bytes and link traces (`watchLinkTrace`, scripts/cargo-dep-info.mjs),
    // covering both retargeted links and ordinary-directory-to-symlink swaps;
    // unmanaged direct builds fall back to `dataCrate.lockfile` and only force
    // a rebake when a watched input already traverses a symlink.
    let roots = [app_dir, &Path::new(env!("CARGO_MANIFEST_DIR")).join("..")];
    if !managed && watch.inputs.iter().any(|path| through_link(path, &roots)) {
        let link = out.join("exact-unwatched-link");
        lines.push(format!("cargo:rerun-if-changed={}", link.display()));
    }
    for path in &watch.inputs {
        lines.push(format!("cargo:rerun-if-changed={}", path.display()));
        lines.push(format!(
            "cargo:metadata=exact-compat-input={}",
            path.display()
        ));
    }
    lines
}

/// Under Cargo, runs the build script again when `dataCrate`'s part from the lock can
/// change: an input or a variable it reads, the lock `lockfile()` picks, a nearer
/// workspace, or a link on the way to an input. A builder records each input and absent
/// file by bytes or absence (`exact-compat-input`, `completeBuild` in scripts/app.mjs).
pub(crate) fn watch_closure(app_dir: &Path, lock: Option<&Path>, watch: &ClosureInputs) {
    let Some(out) = std::env::var_os("OUT_DIR").map(PathBuf::from) else {
        return;
    };
    let managed = is_managed_build();
    let named = std::env::var_os("EXACT_APP_LOCK");
    for line in watch_closure_lines(app_dir, lock, watch, &out, managed, named.as_deref()) {
        crate::cargo_line!("{line}");
    }
}

/// Whether reaching `path` crosses a link none of `roots` crosses as the build
/// spells it: retargeting that one moves the build's sources with the input.
pub(super) fn through_link(path: &Path, roots: &[&Path]) -> bool {
    let crosses = |root: &&Path, at| std::path::absolute(root).is_ok_and(|r| r.starts_with(at));
    let Ok(path) = std::path::absolute(path) else {
        return true;
    };
    path.ancestors()
        .any(|at| at.is_symlink() && !roots.iter().any(|root| crosses(root, at)))
}
