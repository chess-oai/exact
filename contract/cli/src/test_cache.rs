//! Content-addressed cache for `contract test` (@ref #3705).
//!
//! Two layers live under `<app>/.exact/test-cache/` (next to the nearest
//! ancestor `app.json`, or beside the app entry when there is none):
//! 1. **Whole-file and per-test cache (`file-<key>.json`)**: reuses exact
//!    stdout JSON when the test file, compiler, environment and recorded app
//!    inputs are unchanged, and reuses per-test validated JSON when an edit
//!    touches only a subset of tests.
//! 2. **App analysis cache (`app-<key>.json` + `plan-<key>.bin`)**: keeps the
//!    compiled `Plan`, resolved package `agent_shapes`, window-persisted state
//!    names and root/record type tables across edits to test files and across
//!    multiple `*.test.contract` files in the same app.
//!
//! All cache reads and writes are best-effort: missing, unreadable, corrupt or
//! stale entries fall back cleanly to fresh compilation, and failing runs are
//! never written to the file cache.

use crate::properties::{
    check_and_resolve_single_test_substitutes, check_launch_substitutes, extract_persisted_window,
    extract_state_facts, file_needs_plan, plan_arrivals, resolve_single_test_states,
    tests_need_state_checks, StateTypes,
};
use crate::{CompileError, SourceGraph};
use contract_types::{EnumTy, Ty};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

const CACHE_VERSION: u32 = 1;
const MAX_CACHE_FILES: usize = 64;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct FileDigest {
    path: String,
    sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct ListedDir {
    path: String,
    /// Sorted `.json` filenames in `path`, or `None` when the directory did not exist.
    entries: Option<Vec<String>>,
}

/// Complete, verifiable input snapshot for one app compilation.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
struct InputManifest {
    files: Vec<FileDigest>,
    missing: Vec<String>,
    listed_dirs: Vec<ListedDir>,
}

impl InputManifest {
    fn from_app(app: &Path, extra_paths: &[PathBuf]) -> Option<Self> {
        let graph = crate::source_graph(app);
        if !graph.errors.is_empty() {
            return None;
        }
        let app_root = app
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut all_paths: BTreeSet<PathBuf> = BTreeSet::new();
        let mut insert_abs = |p: PathBuf| {
            all_paths.insert(abs_path(&p));
        };
        for s in &graph.sources {
            insert_abs(s.path.clone());
        }
        for p in &graph.consulted {
            insert_abs(p.clone());
        }
        for p in &graph.looked_for {
            insert_abs(p.clone());
        }
        for pkg in graph.packages.iter().chain(graph.owners.iter()) {
            insert_abs(pkg.manifest.clone());
        }
        insert_abs(app_root.join("package.json"));
        for p in extra_paths {
            insert_abs(p.clone());
        }

        let mut listed_dirs = Vec::new();
        let mut listed_paths: BTreeSet<PathBuf> =
            graph.listed.into_iter().map(|p| abs_path(&p)).collect();
        listed_paths.insert(abs_path(&app_root.join("strings")));
        for dir in listed_paths {
            let entries = match SourceGraph::tables_in(&dir) {
                Ok(tables) => {
                    let mut names = Vec::with_capacity(tables.len());
                    for table in tables {
                        let name = table.file_name()?.to_string_lossy().into_owned();
                        names.push(name);
                        all_paths.insert(abs_path(&table));
                    }
                    names.sort();
                    Some(names)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(_) => return None,
            };
            listed_dirs.push(ListedDir {
                path: path_string(&dir)?,
                entries,
            });
        }
        listed_dirs.sort_by(|a, b| a.path.cmp(&b.path));

        let mut manifest = Self {
            files: Vec::new(),
            missing: Vec::new(),
            listed_dirs,
        };
        let extra: Vec<PathBuf> = all_paths.into_iter().collect();
        if !manifest.record_paths(&extra) {
            return None;
        }
        Some(manifest)
    }

    fn record_paths(&mut self, paths: &[PathBuf]) -> bool {
        let mut files: BTreeMap<String, String> =
            self.files.drain(..).map(|f| (f.path, f.sha256)).collect();
        let mut missing: BTreeSet<String> = self.missing.drain(..).collect();

        for path in paths {
            let path = abs_path(path);
            let Some(key) = path_string(&path) else {
                return false;
            };
            if files.contains_key(&key) || missing.contains(&key) {
                continue;
            }
            match std::fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => {
                    let Ok(bytes) = std::fs::read(&path) else {
                        // A symlink pointing at a directory or unreadable target.
                        if std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
                            continue;
                        }
                        return false;
                    };
                    files.insert(key, sha256_hex(&bytes));
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    missing.insert(key);
                }
                Err(_) => return false,
            }
        }

        self.files = files
            .into_iter()
            .map(|(path, sha256)| FileDigest { path, sha256 })
            .collect();
        self.missing = missing.into_iter().collect();
        true
    }

    fn is_fresh(&self) -> bool {
        for missing in &self.missing {
            match std::fs::symlink_metadata(missing) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                _ => return false,
            }
        }
        for dir in &self.listed_dirs {
            let current = match SourceGraph::tables_in(Path::new(&dir.path)) {
                Ok(tables) => {
                    let mut names: Vec<String> = Vec::with_capacity(tables.len());
                    for table in tables {
                        let Some(name) = table.file_name() else {
                            return false;
                        };
                        names.push(name.to_string_lossy().into_owned());
                    }
                    names.sort();
                    Some(names)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(_) => return false,
            };
            if current != dir.entries {
                return false;
            }
        }
        for file in &self.files {
            let Ok(bytes) = std::fs::read(&file.path) else {
                return false;
            };
            if sha256_hex(&bytes) != file.sha256 {
                return false;
            }
        }
        true
    }

    fn digest(&self) -> String {
        let mut h = Sha256::new();
        for f in &self.files {
            h.update(b"F");
            h.update(f.path.as_bytes());
            h.update(b"\0");
            h.update(f.sha256.as_bytes());
            h.update(b"\n");
        }
        for m in &self.missing {
            h.update(b"M");
            h.update(m.as_bytes());
            h.update(b"\n");
        }
        for d in &self.listed_dirs {
            h.update(b"D");
            h.update(d.path.as_bytes());
            h.update(b"\0");
            match &d.entries {
                None => h.update(b"-"),
                Some(entries) => {
                    for e in entries {
                        h.update(e.as_bytes());
                        h.update(b"\0");
                    }
                }
            }
            h.update(b"\n");
        }
        hex_of(&h.finalize())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum CachedTy {
    Enum {
        name: Option<String>,
        values: Vec<String>,
    },
    Number,
    String,
    Bool,
    Unit,
    Option(Box<CachedTy>),
    List(Box<CachedTy>),
    Record(String),
    Action(Vec<CachedTy>),
    Unknown,
}

impl CachedTy {
    fn encode(ty: &Ty) -> Self {
        match ty {
            Ty::Enum(e) => Self::Enum {
                name: e.name.clone(),
                values: e.values.clone(),
            },
            Ty::Number => Self::Number,
            Ty::String => Self::String,
            Ty::Bool => Self::Bool,
            Ty::Unit => Self::Unit,
            Ty::Option(t) => Self::Option(Box::new(Self::encode(t.as_ref()))),
            Ty::List(t) => Self::List(Box::new(Self::encode(t.as_ref()))),
            Ty::Record(n) => Self::Record(n.clone()),
            Ty::Action(ps) => Self::Action(ps.iter().map(Self::encode).collect()),
            Ty::Unknown => Self::Unknown,
        }
    }

    fn decode(&self) -> Ty {
        match self {
            CachedTy::Enum { name, values } => Ty::Enum(EnumTy {
                name: name.clone(),
                values: values.clone(),
            }),
            CachedTy::Number => Ty::Number,
            CachedTy::String => Ty::String,
            CachedTy::Bool => Ty::Bool,
            CachedTy::Unit => Ty::Unit,
            CachedTy::Option(t) => Ty::Option(Box::new(t.decode())),
            CachedTy::List(t) => Ty::List(Box::new(t.decode())),
            CachedTy::Record(n) => Ty::Record(n.clone()),
            CachedTy::Action(ps) => Ty::Action(ps.iter().map(CachedTy::decode).collect()),
            CachedTy::Unknown => Ty::Unknown,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedStateTypes {
    root_types: BTreeMap<String, CachedTy>,
    record_fields: BTreeMap<String, BTreeMap<String, CachedTy>>,
}

impl CachedStateTypes {
    fn encode(facts: &StateTypes) -> Self {
        Self {
            root_types: facts
                .root_types
                .iter()
                .map(|(k, v)| (k.clone(), CachedTy::encode(v)))
                .collect(),
            record_fields: facts
                .record_fields
                .iter()
                .map(|(shape, fields)| {
                    (
                        shape.clone(),
                        fields
                            .iter()
                            .map(|(k, v)| (k.clone(), CachedTy::encode(v)))
                            .collect(),
                    )
                })
                .collect(),
        }
    }

    fn to_state_types(&self) -> StateTypes {
        StateTypes {
            root_types: self
                .root_types
                .iter()
                .map(|(k, v)| (k.clone(), v.decode()))
                .collect(),
            record_fields: self
                .record_fields
                .iter()
                .map(|(shape, fields)| {
                    (
                        shape.clone(),
                        fields
                            .iter()
                            .map(|(k, v)| (k.clone(), v.decode()))
                            .collect(),
                    )
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AppCacheEntry {
    version: u32,
    compiler: String,
    env: String,
    app: String,
    app_digest: String,
    manifest: InputManifest,
    plan_sha256: Option<String>,
    agent_shapes: BTreeMap<String, serde_json::Value>,
    persisted_window: Option<BTreeSet<String>>,
    state_types: Option<CachedStateTypes>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FileCacheEntry {
    version: u32,
    compiler: String,
    env: String,
    test_sha256: String,
    app: String,
    uses_app: bool,
    app_digest: Option<String>,
    manifest: InputManifest,
    launch_hash: String,
    per_test: BTreeMap<String, String>,
    output: String,
}

struct LiveAppCache {
    dir: PathBuf,
    app_key: String,
    entry: Option<AppCacheEntry>,
    plan: Option<exact_plan::Plan>,
    plan_bytes: Option<Vec<u8>>,
    state_types: Option<StateTypes>,
    dirty: bool,
}

impl LiveAppCache {
    fn load(dir: &Path, canonical_app: &str, compiler: &str, env: &str) -> Self {
        let app_key = short_key(&[canonical_app, compiler, env]);
        let path = dir.join(format!("app-{app_key}.json"));
        let entry = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<AppCacheEntry>(&bytes).ok())
            .filter(|e| {
                e.version == CACHE_VERSION
                    && e.compiler == compiler
                    && e.env == env
                    && e.app == canonical_app
                    && e.manifest.is_fresh()
            });
        let state_types = entry
            .as_ref()
            .and_then(|e| e.state_types.as_ref())
            .map(CachedStateTypes::to_state_types);
        let plan = entry.as_ref().and_then(|e| {
            let want = e.plan_sha256.as_deref()?;
            let bytes = std::fs::read(dir.join(format!("plan-{app_key}.bin"))).ok()?;
            if sha256_hex(&bytes) != want {
                return None;
            }
            exact_plan::Plan::decode(&bytes).ok()
        });
        let entry = entry.or_else(|| {
            let manifest = InputManifest::from_app(Path::new(canonical_app), &[])?;
            let app_digest = manifest_app_digest(&manifest, compiler, env);
            Some(AppCacheEntry {
                version: CACHE_VERSION,
                compiler: compiler.to_owned(),
                env: env.to_owned(),
                app: canonical_app.to_owned(),
                app_digest,
                manifest,
                plan_sha256: None,
                agent_shapes: BTreeMap::new(),
                persisted_window: None,
                state_types: None,
            })
        });
        Self {
            dir: dir.to_path_buf(),
            app_key,
            entry,
            plan,
            plan_bytes: None,
            state_types,
            dirty: false,
        }
    }

    fn ensure_plan(&mut self, app: &Path) -> Result<&exact_plan::Plan, Vec<CompileError>> {
        if self.plan.is_none() {
            let plan = crate::compile_web_js(app, None, None, false).0?.0;
            if let Some(entry) = self.entry.as_mut() {
                let bytes = plan.encode();
                entry.plan_sha256 = Some(sha256_hex(&bytes));
                self.plan_bytes = Some(bytes);
                self.dirty = true;
            }
            self.plan = Some(plan);
        }
        Ok(self.plan.as_ref().unwrap())
    }

    fn ensure_persisted_window(
        &mut self,
        app: &Path,
    ) -> Result<BTreeSet<String>, Vec<CompileError>> {
        if let Some(window) = self
            .entry
            .as_ref()
            .and_then(|e| e.persisted_window.as_ref())
        {
            return Ok(window.clone());
        }
        let window = extract_persisted_window(app)?;
        if let Some(entry) = self.entry.as_mut() {
            entry.persisted_window = Some(window.clone());
            self.dirty = true;
        }
        Ok(window)
    }

    fn ensure_state_facts(
        &mut self,
        app: &Path,
    ) -> Result<(BTreeSet<String>, &StateTypes), Vec<CompileError>> {
        if self.state_types.is_none() {
            let (window, facts) = extract_state_facts(app)?;
            if let Some(entry) = self.entry.as_mut() {
                entry.persisted_window = Some(window.clone());
                entry.state_types = Some(CachedStateTypes::encode(&facts));
                self.dirty = true;
            }
            self.state_types = Some(facts);
            return Ok((window, self.state_types.as_ref().unwrap()));
        }
        let window = self
            .entry
            .as_ref()
            .and_then(|e| e.persisted_window.clone())
            .unwrap_or_default();
        Ok((window, self.state_types.as_ref().unwrap()))
    }

    fn app_digest(&self) -> Option<&str> {
        self.entry.as_ref().map(|e| e.app_digest.as_str())
    }

    fn save(&mut self) {
        if !self.dirty {
            return;
        }
        let Some(entry) = self.entry.as_ref() else {
            return;
        };
        // Avoid caching a snapshot whose files changed mid-compilation.
        if !entry.manifest.is_fresh() {
            return;
        }
        let mut keep = Vec::new();
        let plan_name = format!("plan-{}.bin", self.app_key);
        if let Some(bytes) = self.plan_bytes.as_deref() {
            if !write_atomic(&self.dir, &plan_name, bytes) {
                return;
            }
            keep.push(plan_name);
        } else if entry.plan_sha256.is_some() {
            keep.push(plan_name);
        }
        let app_name = format!("app-{}.json", self.app_key);
        if let Ok(json) = serde_json::to_vec(entry) {
            if write_atomic(&self.dir, &app_name, &json) {
                keep.push(app_name);
                prune_cache_dir(&self.dir, &keep);
                self.dirty = false;
            }
        }
    }
}

/// Compile `input` (with raw text `src`) against `app`, reusing cached output
/// and per-test / app-level compilation artifacts when all inputs match.
pub fn compile_test_file(
    input: &Path,
    src: &str,
    app: &Path,
    explicit_app: bool,
) -> Result<String, Vec<CompileError>> {
    let caching = !cache_disabled();
    let compiler = caching.then(compiler_identity).flatten();
    let canonical_app = canonical_string(app);
    let canonical_input = canonical_string(input);
    let env = env_fingerprint();
    let test_sha256 = sha256_hex(src.as_bytes());

    let (cache_dir, file_name, prev_file) = match (&compiler, &canonical_app, &canonical_input) {
        (Some(compiler), Some(c_app), Some(c_input)) => {
            let dir = cache_dir_for(app);
            let file_key = short_key(&[c_input, c_app, if explicit_app { "1" } else { "0" }]);
            let name = format!("file-{file_key}.json");
            let prev = std::fs::read(dir.join(&name))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<FileCacheEntry>(&bytes).ok())
                .filter(|e| {
                    e.version == CACHE_VERSION
                        && e.compiler == *compiler
                        && e.env == env
                        && e.app == *c_app
                });
            if let Some(entry) = prev.as_ref() {
                if entry.test_sha256 == test_sha256
                    && (!entry.uses_app || entry.manifest.is_fresh())
                {
                    return Ok(entry.output.clone());
                }
            }
            (Some(dir), Some(name), prev)
        }
        _ => (None, None, None),
    };

    let file = contract_syntax::parse(src).map_err(|e| vec![CompileError::from(e)])?;
    let mut resolved_tests = crate::tests_with_defaults(file.tests.clone(), &file.launch);
    let needs_plan = file_needs_plan(&file);
    let needs_properties = !file.properties.is_empty();
    let (needs_stored, needs_state_types) = tests_need_state_checks(&resolved_tests);
    let uses_app = needs_plan || needs_properties || needs_stored || needs_state_types;
    let launch_hash = hash_debug(&file.launch);

    if !uses_app {
        let reuse = prev_file
            .as_ref()
            .filter(|e| !e.uses_app && e.launch_hash == launch_hash);
        let mut per_test = BTreeMap::new();
        let mut rendered = Vec::with_capacity(resolved_tests.len());
        for (raw, resolved) in file.tests.iter().zip(&resolved_tests) {
            let key = hash_debug(raw);
            let json = match reuse.and_then(|e| e.per_test.get(&key)) {
                Some(cached) => cached.clone(),
                None => crate::test_json(resolved),
            };
            per_test.insert(key, json.clone());
            rendered.push(json);
        }
        let output = format!("{{\"tests\":[{}],\"properties\":[]}}", rendered.join(","));
        if let (Some(dir), Some(name), Some(compiler), Some(c_app)) =
            (cache_dir, file_name, compiler, canonical_app)
        {
            let entry = FileCacheEntry {
                version: CACHE_VERSION,
                compiler,
                env,
                test_sha256,
                app: c_app,
                uses_app: false,
                app_digest: None,
                manifest: InputManifest::default(),
                launch_hash,
                per_test,
                output: output.clone(),
            };
            if let Ok(bytes) = serde_json::to_vec(&entry) {
                if write_atomic(&dir, &name, &bytes) {
                    prune_cache_dir(&dir, &[name]);
                }
            }
        }
        return Ok(output);
    }

    let mut app_cache = match (&cache_dir, &compiler, &canonical_app) {
        (Some(dir), Some(compiler), Some(c_app)) => {
            Some(LiveAppCache::load(dir, c_app, compiler, &env))
        }
        _ => None,
    };

    let mut extra_inputs = Vec::new();
    let mut sub_errors = Vec::new();
    let mut state_errors = Vec::new();
    let mut prop_errors = Vec::new();

    // Populate app-level artifacts mutably first, then borrow immutably for checking.
    let mut uncached_plan = None;
    let mut uncached_state_types = None;
    let mut persisted_window = None;
    if needs_plan {
        match app_cache.as_mut() {
            Some(cache) => {
                if let Err(errs) = cache.ensure_plan(app) {
                    sub_errors.extend(errs);
                }
            }
            None => match crate::compile_web_js(app, None, None, false).0 {
                Ok((p, _)) => uncached_plan = Some(p),
                Err(errs) => sub_errors.extend(errs),
            },
        }
    }
    if needs_state_types {
        match app_cache.as_mut() {
            Some(cache) => match cache.ensure_state_facts(app) {
                Ok((window, _)) => persisted_window = Some(window),
                Err(errs) => state_errors.extend(errs),
            },
            None => match extract_state_facts(app) {
                Ok((window, facts)) => {
                    persisted_window = Some(window);
                    uncached_state_types = Some(facts);
                }
                Err(errs) => state_errors.extend(errs),
            },
        }
    } else if needs_stored {
        match app_cache.as_mut() {
            Some(cache) => match cache.ensure_persisted_window(app) {
                Ok(window) => persisted_window = Some(window),
                Err(errs) => state_errors.extend(errs),
            },
            None => match extract_persisted_window(app) {
                Ok(window) => persisted_window = Some(window),
                Err(errs) => state_errors.extend(errs),
            },
        }
    }

    let plan = app_cache
        .as_ref()
        .and_then(|c| c.plan.as_ref())
        .or(uncached_plan.as_ref());
    let state_types = app_cache
        .as_ref()
        .and_then(|c| c.state_types.as_ref())
        .or(uncached_state_types.as_ref());

    let mut declarations: BTreeMap<String, serde_json::Value> = app_cache
        .as_ref()
        .and_then(|c| c.entry.as_ref())
        .map(|e| e.agent_shapes.clone())
        .unwrap_or_default();
    let initial_shapes = declarations.len();
    let app_root = app.parent().unwrap_or_else(|| Path::new("."));

    // Top-level launch steps always validate (their host scope depends on all tests).
    if let Some(plan) = plan {
        if let Err(errs) =
            check_launch_substitutes(plan, app_root, &file, &mut declarations, &mut extra_inputs)
        {
            sub_errors.extend(errs);
        }
    }

    // Per-test reuse applies when the app manifest digest and file launch match.
    let current_app_digest = app_cache.as_ref().and_then(LiveAppCache::app_digest);
    let reuse = prev_file.as_ref().filter(|e| {
        e.uses_app
            && e.launch_hash == launch_hash
            && current_app_digest.is_some()
            && e.app_digest.as_deref() == current_app_digest
    });

    let arrivals = plan.map(plan_arrivals);
    let mut per_test = BTreeMap::new();
    let mut rendered = Vec::with_capacity(resolved_tests.len());
    for (raw, resolved) in file.tests.iter().zip(&mut resolved_tests) {
        let key = hash_debug(raw);
        if let Some(cached) = reuse.and_then(|e| e.per_test.get(&key)) {
            per_test.insert(key, cached.clone());
            rendered.push(cached.clone());
            continue;
        }
        let mut ok = true;
        if let (Some(plan), Some(arrivals)) = (plan, arrivals.as_ref()) {
            if let Err(errs) = check_and_resolve_single_test_substitutes(
                plan,
                arrivals,
                app_root,
                &file.launch,
                raw,
                resolved,
                &mut declarations,
                &mut extra_inputs,
            ) {
                sub_errors.extend(errs);
                ok = false;
            }
        }
        if (needs_stored || needs_state_types)
            && (!needs_state_types || state_types.is_some())
            && (!needs_stored || persisted_window.is_some())
        {
            if let Err(errs) =
                resolve_single_test_states(resolved, persisted_window.as_ref(), state_types)
            {
                state_errors.extend(errs);
                ok = false;
            }
        }
        if ok {
            let json = crate::test_json(resolved);
            per_test.insert(key, json.clone());
            rendered.push(json);
        }
    }

    let mut props = file.properties;
    if needs_properties {
        if let Err(errs) = crate::resolve_properties_path(app, &mut props) {
            prop_errors.extend(errs);
        }
    }

    // Record any newly resolved package shape files into the Tier 2 app cache.
    if let Some(cache) = app_cache.as_mut() {
        let compiler_ref = compiler.as_deref().unwrap_or("");
        if let Some(entry) = cache.entry.as_mut() {
            if declarations.len() > initial_shapes {
                entry.agent_shapes = declarations;
                cache.dirty = true;
            }
            if !extra_inputs.is_empty() {
                if entry.manifest.record_paths(&extra_inputs) {
                    entry.app_digest = manifest_app_digest(&entry.manifest, compiler_ref, &env);
                    cache.dirty = true;
                } else {
                    cache.entry = None;
                    cache.dirty = false;
                }
            }
        }
        cache.save();
    }

    let errors: Vec<CompileError> = prop_errors
        .into_iter()
        .chain(state_errors)
        .chain(sub_errors)
        .collect();
    if !errors.is_empty() {
        return Err(errors);
    }

    let output = format!(
        "{{\"tests\":[{}],\"properties\":{}}}",
        rendered.join(","),
        crate::properties_json(&props)
    );

    if let (Some(dir), Some(name), Some(compiler), Some(c_app), Some(app_entry)) = (
        cache_dir,
        file_name,
        compiler,
        canonical_app,
        app_cache.as_ref().and_then(|c| c.entry.as_ref()),
    ) {
        if app_entry.manifest.is_fresh() {
            let entry = FileCacheEntry {
                version: CACHE_VERSION,
                compiler,
                env,
                test_sha256,
                app: c_app,
                uses_app: true,
                app_digest: Some(app_entry.app_digest.clone()),
                manifest: app_entry.manifest.clone(),
                launch_hash,
                per_test,
                output: output.clone(),
            };
            if let Ok(bytes) = serde_json::to_vec(&entry) {
                if write_atomic(&dir, &name, &bytes) {
                    let mut keep = vec![name];
                    if let Some(cache) = app_cache.as_ref() {
                        keep.push(format!("app-{}.json", cache.app_key));
                        keep.push(format!("plan-{}.bin", cache.app_key));
                    }
                    prune_cache_dir(&dir, &keep);
                }
            }
        }
    }

    Ok(output)
}

fn cache_disabled() -> bool {
    if crate::sources::has_source_text_overrides() {
        return true;
    }
    std::env::var("EXACT_NO_CACHE")
        .ok()
        .is_some_and(|v| !v.is_empty() && v != "0")
}

/// Compiler binary identity: version + canonical path + size + nanosecond mtime
/// (+ Unix device/inode), so any rebuild invalidates cached outputs in O(1).
fn compiler_identity() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let canon = std::fs::canonicalize(&exe).unwrap_or(exe);
    let meta = std::fs::metadata(&canon).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let mut id = format!(
        "v{}:{}:{}:{}:{}.{}",
        CACHE_VERSION,
        env!("CARGO_PKG_VERSION"),
        canon.to_string_lossy(),
        meta.len(),
        mtime.as_secs(),
        mtime.subsec_nanos(),
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = write!(id, ":{}:{}", meta.dev(), meta.ino());
    }
    Some(id)
}

fn env_fingerprint() -> String {
    let mut h = Sha256::new();
    let root = crate::root::sdk_root();
    h.update(b"root=");
    h.update(root.to_string_lossy().as_bytes());
    for var in [
        "EXACT_VARIANT",
        "EXACT_VARIANT_APP",
        "EXACT_WEB_LINK",
        "EXACT_TYPESCRIPT_PLACEMENT",
        "EXACT_RUST_PLACEMENT",
    ] {
        h.update(b"\n");
        h.update(var.as_bytes());
        h.update(b"=");
        match std::env::var_os(var) {
            Some(v) => {
                h.update(b"1:");
                h.update(v.to_string_lossy().as_bytes());
            }
            None => h.update(b"0"),
        }
    }
    hex_of(&h.finalize())
}

/// Cache directory: `.exact/test-cache` in the nearest ancestor holding
/// `app.json` (so nested fixtures share the app's ignored `.exact/`), else
/// beside `app`.
fn cache_dir_for(app: &Path) -> PathBuf {
    let dir = app
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let canonical = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    for ancestor in canonical.ancestors() {
        if ancestor.join("app.json").is_file() {
            return ancestor.join(".exact").join("test-cache");
        }
    }
    canonical.join(".exact").join("test-cache")
}

fn abs_path(path: &Path) -> PathBuf {
    std::fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

fn canonical_string(path: &Path) -> Option<String> {
    let canon = std::fs::canonicalize(path).ok()?;
    path_string(&canon)
}

fn path_string(path: &Path) -> Option<String> {
    path.to_str().map(str::to_owned)
}

fn manifest_app_digest(manifest: &InputManifest, compiler: &str, env: &str) -> String {
    let mut h = Sha256::new();
    h.update(compiler.as_bytes());
    h.update(b"\0");
    h.update(env.as_bytes());
    h.update(b"\0");
    h.update(manifest.digest().as_bytes());
    hex_of(&h.finalize())
}

fn short_key(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for part in parts {
        h.update(part.as_bytes());
        h.update(b"\0");
    }
    hex_of(&h.finalize())[..16].to_owned()
}

fn hash_debug<T: std::fmt::Debug>(value: &T) -> String {
    struct HashWriter(Sha256);
    impl std::fmt::Write for HashWriter {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.update(s.as_bytes());
            Ok(())
        }
    }
    let mut w = HashWriter(Sha256::new());
    let _ = write!(w, "{value:?}");
    hex_of(&w.0.finalize())
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex_of(&Sha256::digest(bytes))
}

fn hex_of(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let pid = std::process::id();
    let mut created = None;
    for _ in 0..8 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!(".tmp.{pid}.{seq}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(file) => {
                created = Some((tmp, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return false,
        }
    }
    let Some((tmp, mut file)) = created else {
        return false;
    };
    if file.write_all(bytes).is_err() {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    drop(file);
    let dest = dir.join(name);
    if std::fs::rename(&tmp, &dest).is_ok() {
        return true;
    }
    #[cfg(windows)]
    {
        let _ = std::fs::remove_file(&dest);
        if std::fs::rename(&tmp, &dest).is_ok() {
            return true;
        }
    }
    let _ = std::fs::remove_file(&tmp);
    false
}

/// Keep disk usage bounded by pruning the oldest cache artifacts past
/// [`MAX_CACHE_FILES`], skipping temp files owned by concurrent writers.
fn prune_cache_dir(dir: &Path, keep: &[String]) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let name = name.to_str()?;
            if name.starts_with(".tmp.") || keep.iter().any(|k| k == name) {
                return None;
            }
            if !(name.ends_with(".json") || name.ends_with(".bin")) {
                return None;
            }
            let modified = e.metadata().ok()?.modified().unwrap_or(UNIX_EPOCH);
            Some((modified, e.path()))
        })
        .collect();
    let budget = MAX_CACHE_FILES.saturating_sub(keep.len());
    if files.len() <= budget {
        return;
    }
    files.sort_by_key(|(time, _)| *time);
    let remove = files.len() - budget;
    for (_, path) in files.into_iter().take(remove) {
        let _ = std::fs::remove_file(path);
    }
}
