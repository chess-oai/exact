//! The bake of a host crate over a linked Rust data source (LLP 1153.003 D2): what a generated host crate's build
//! script calls in one line, for an app (`scripts/app-shells.mjs`) and a game (`game/app`, `exact-game-app`) alike.
//! It compiles the app's Contract, bakes the first frame through the source, and writes the plan, the compatibility
//! id and the entry (`entry.rs`) the crate includes.
use contract::DataSource;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

/// What differs between the two generators' host crates.
pub struct Shape {
    /// Whether the entry takes the manifest's Rust replacement mode (an app). A game's generated hosts require it off.
    pub replacement: bool,
    /// Whether the desktop hosts compose the app's packages from `packages.rs` (as a TypeScript app's generated
    /// crates do) and Android's links the update store. Otherwise the desktop entry composes packages from the plan
    /// (`plan_packages`), as a game's does; both compose Rust hatches from `hatches.rs`.
    pub composed: bool,
}

impl Shape {
    /// An app's host crate (LLP 1153.003 D2).
    pub const APP: Shape = Shape {
        replacement: true,
        composed: true,
    };
}

/// Take the generated Rust for an APK whose bake runs before Cargo.
/// `files` names extra Rust sources the app's entry includes.
pub fn take_android_linked(files: &[&str]) -> Result<bool, String> {
    let mut sources = vec![
        "baked.rs",
        "hatches.rs",
        "launch.rs",
        "transfers.rs",
        "widgets.rs",
    ];
    sources.extend_from_slice(files);
    crate::take_linked(&sources)
}

/// The entry and its pieces, before `entry.rs` is written: what a game's shared Apple shell compares.
pub struct Entry<'a> {
    /// The platform baked: `apple` resolved to `macos` or `ios`.
    pub platform: &'a str,
    /// The constructor the entry names.
    pub constructor: &'a str,
    /// The compatibility inputs.
    pub inputs: &'a serde_json::Value,
}

impl Entry<'_> {
    /// Whether `inputs["linked"]` matches `exact-game-apple`'s full capability set
    /// (`Uses::ALL`, allowing macOS to omit `Uses::MAC_CORE`).
    pub fn links_all_apple(&self) -> bool {
        let linked = contract::linked_uses(self.inputs);
        linked == exact_runner::Uses::ALL
            || (self.platform == "macos"
                && linked == exact_runner::Uses::ALL.beyond(exact_runner::Uses::MAC_CORE))
    }
}

#[derive(Default)]
pub(crate) struct ContractSources {
    pub app: BTreeSet<PathBuf>,
    pub app_names: BTreeMap<PathBuf, String>,
    pub watch: BTreeSet<PathBuf>,
    pub watch_names: BTreeMap<PathBuf, String>,
}

fn portable_rel(rel: &Path) -> String {
    let out = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    if out.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && out.as_bytes().get(1) == Some(&b':')
        && matches!(out.as_bytes().get(2), Some(b'/' | b'\\'))
    {
        format!("./{out}")
    } else {
        out
    }
}

fn app_roots(app: &Path, entry: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let entry_dir = entry
        .and_then(|p| p.canonicalize().ok())
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let app_entry_dir = app
        .join("app.contract")
        .canonicalize()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    for candidate in [
        entry_dir,
        app_entry_dir,
        app.canonicalize().ok(),
        Some(app.to_path_buf()),
    ]
    .into_iter()
    .flatten()
    {
        if !roots.contains(&candidate) {
            roots.push(candidate);
        }
    }
    roots
}

fn rel_has_node_modules(rel: &Path) -> bool {
    let mut has_node_modules = false;
    for component in rel.components() {
        match component {
            std::path::Component::Normal(seg) => {
                if seg == "node_modules" {
                    has_node_modules = true;
                }
            }
            _ => return false,
        }
    }
    has_node_modules
}

fn node_modules_rel(roots: &[PathBuf], path: &Path) -> Option<String> {
    roots
        .iter()
        .filter_map(|base| {
            let rel = path.strip_prefix(base).ok()?;
            rel_has_node_modules(rel).then(|| portable_rel(rel))
        })
        .min_by_key(|rel| rel.len())
}

fn node_modules_pkg_name(dir: &Path) -> Option<String> {
    let name = dir.file_name()?.to_str()?;
    let parent = dir.parent()?;
    if parent.file_name().is_some_and(|n| n == "node_modules") {
        return Some(name.to_owned());
    }
    let scope = parent.file_name()?.to_str()?;
    if scope.starts_with('@')
        && parent
            .parent()
            .and_then(|gp| gp.file_name())
            .is_some_and(|n| n == "node_modules")
    {
        return Some(format!("{scope}/{name}"));
    }
    None
}

fn record_shorter<K: Ord>(map: &mut BTreeMap<K, String>, key: K, candidate: String) -> bool {
    match map.get(&key) {
        Some(existing)
            if existing.len() < candidate.len()
                || (existing.len() == candidate.len() && existing <= &candidate) =>
        {
            false
        }
        _ => {
            map.insert(key, candidate);
            true
        }
    }
}

struct LogicalPackageDirs {
    by_name: BTreeMap<(PathBuf, String), String>,
    by_root: BTreeMap<PathBuf, String>,
}

/// Map each canonical package root (and `(root, name)` pair for aliased links) to its app-relative
/// `.../node_modules/...` installation path, carrying a parent package's logical installation path
/// through nested resolution.
fn logical_package_dirs(
    roots: &[PathBuf],
    sources: &[contract::Source],
    consulted: &[PathBuf],
) -> LogicalPackageDirs {
    struct Entry {
        pkg_dir: PathBuf,
        pkg_name: String,
        canonical_root: PathBuf,
    }
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    let mut known_roots = BTreeSet::new();
    for source in sources {
        if let contract::Origin::Package { root, .. } = &source.origin {
            known_roots.insert(root.clone());
        }
    }
    let mut prev_symlink_manifest: Option<PathBuf> = None;
    for candidate in consulted {
        if candidate.file_name().is_none_or(|f| f != "package.json") {
            prev_symlink_manifest = None;
            continue;
        }
        // `resolve::package` pushes `found/package.json` followed immediately by its canonicalized
        // target; skip the canonical target echo so a builder path cannot outcompete the symlink.
        if prev_symlink_manifest.take().as_deref() == Some(candidate.as_path()) {
            continue;
        }
        let Some(pkg_dir) = candidate.parent() else {
            continue;
        };
        let Some(pkg_name) = node_modules_pkg_name(pkg_dir) else {
            continue;
        };
        let Ok(canonical_manifest) = candidate.canonicalize() else {
            continue;
        };
        if canonical_manifest != *candidate {
            prev_symlink_manifest = Some(canonical_manifest.clone());
        }
        let Some(canonical_root) = canonical_manifest.parent().map(Path::to_path_buf) else {
            continue;
        };
        if !seen.insert((pkg_dir.to_path_buf(), canonical_root.clone())) {
            continue;
        }
        known_roots.insert(canonical_root.clone());
        entries.push(Entry {
            pkg_dir: pkg_dir.to_path_buf(),
            pkg_name,
            canonical_root,
        });
    }

    let parent_links: Vec<Option<(PathBuf, String)>> = entries
        .iter()
        .map(|entry| {
            known_roots
                .iter()
                .filter_map(|parent_root| {
                    if entry.pkg_dir == *parent_root {
                        return None;
                    }
                    let rel = entry.pkg_dir.strip_prefix(parent_root).ok()?;
                    rel_has_node_modules(rel).then(|| (parent_root.clone(), portable_rel(rel)))
                })
                .max_by_key(|(parent_root, _)| parent_root.as_os_str().len())
        })
        .collect();

    let mut dirs = LogicalPackageDirs {
        by_name: BTreeMap::new(),
        by_root: BTreeMap::new(),
    };
    let record = |dirs: &mut LogicalPackageDirs, entry: &Entry, logical: String| -> bool {
        let a = record_shorter(
            &mut dirs.by_name,
            (entry.canonical_root.clone(), entry.pkg_name.clone()),
            logical.clone(),
        );
        let b = record_shorter(&mut dirs.by_root, entry.canonical_root.clone(), logical);
        a || b
    };
    // Packages installed directly under an app root (not nested inside another package).
    for (entry, parent) in entries.iter().zip(&parent_links) {
        if parent.is_none() {
            if let Some(logical) = node_modules_rel(roots, &entry.pkg_dir) {
                record(&mut dirs, entry, logical);
            }
        }
    }
    let propagate = |dirs: &mut LogicalPackageDirs| {
        for _ in 0..=entries.len() {
            let mut changed = false;
            for (entry, parent) in entries.iter().zip(&parent_links) {
                if let Some((parent_root, rel)) = parent {
                    if let Some(parent_logical) = dirs.by_root.get(parent_root).cloned() {
                        let logical = format!("{parent_logical}/{rel}");
                        if record(dirs, entry, logical) {
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
    };
    propagate(&mut dirs);

    // Top-level packages hoisted outside app roots (e.g. monorepo node_modules) still propagate
    // their logical name to nested dependencies instead of exposing builder directories.
    let mut seeded = false;
    for (entry, parent) in entries.iter().zip(&parent_links) {
        if parent.is_none()
            && !dirs
                .by_name
                .contains_key(&(entry.canonical_root.clone(), entry.pkg_name.clone()))
        {
            record(&mut dirs, entry, format!("node_modules/{}", entry.pkg_name));
            seeded = true;
        }
    }
    if seeded {
        propagate(&mut dirs);
    }

    dirs
}

/// App-relative `.../node_modules/...` path for a package-origin Contract source so installed,
/// subdirectory-installed, and symlinked packages stay distinct from in-app files and each other.
fn package_source_name(
    roots: &[PathBuf],
    pkg_dirs: &LogicalPackageDirs,
    path: &Path,
    name: &str,
    root: &Path,
) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let rel_str = portable_rel(rel);
    if let Some(logical_dir) = pkg_dirs
        .by_name
        .get(&(root.to_path_buf(), name.to_owned()))
        .or_else(|| pkg_dirs.by_root.get(root))
    {
        return Some(format!("{logical_dir}/{rel_str}"));
    }
    if let Some(in_app) = node_modules_rel(roots, path) {
        return Some(in_app);
    }
    Some(format!("node_modules/{name}/{rel_str}"))
}

/// Watch the app's Contract entries for Cargo and keep each entry's source paths.
pub(crate) fn watch_app<T>(
    app: &Path,
    manifest: &contract::Manifest,
    main: Option<&Path>,
    parallel: bool,
    compile_main: impl FnOnce(contract::NativeWatch<'_>) -> T,
) -> Result<(ContractSources, Option<T>), String> {
    let watch = manifest.watch()?.map(|entry| app.join(entry.source));
    let mut sources = ContractSources::default();
    // Widgets and live activities select components from app.contract.
    let entries = [
        (
            main,
            &mut sources.app,
            &mut sources.app_names,
            Some(compile_main),
        ),
        (
            watch.as_deref(),
            &mut sources.watch,
            &mut sources.watch_names,
            None,
        ),
    ];
    let mut compiled_main = None;
    for (path, sources, names, compile) in entries {
        let Some(path) = path else { continue };
        let roots = app_roots(app, Some(path));
        let (graph, compiled) =
            contract::watch_native_build(path, parallel && compile.is_some(), |watch| {
                compile.map(|compile| compile(watch))
            });
        let pkg_dirs = logical_package_dirs(&roots, &graph.sources, &graph.consulted);
        for source in graph.sources {
            if !source.path.is_absolute()
                || !source.path.extension().is_some_and(|e| e == "contract")
            {
                continue;
            }
            if let contract::Origin::Package { name, root, .. } = &source.origin {
                if let Some(logical) =
                    package_source_name(&roots, &pkg_dirs, &source.path, name, root)
                {
                    names.entry(source.path.clone()).or_insert(logical);
                }
            }
            sources.insert(source.path);
        }
        if let Some(compiled) = compiled {
            debug_assert!(compiled_main.is_none());
            compiled_main = Some(compiled);
        }
    }
    Ok((sources, compiled_main))
}

/// Bake the app at `app_dir` (relative to the crate) for `platform` (`web`, `apple`, `linux`, `android`, `windows`)
/// through `data`, the source the entry constructs as `constructor` (a Rust expression of type `data_type`).
/// `replace` may return an entry that takes the generated one's place (a game's shared Apple shell). `host_work`:
/// whether `data`'s type hands out host work ([`crate::hands_out_work!`], LLP 1047.001 D12). Panics with the
/// bake's error, as a build script reports it.
#[allow(clippy::too_many_arguments)]
pub fn bake<D: DataSource>(
    platform: &str,
    app_dir: &str,
    shape: &Shape,
    data: D,
    host_work: bool,
    data_type: &str,
    constructor: &str,
    replace: impl FnOnce(&Entry) -> Option<String>,
) {
    if platform == "windows" {
        crate::link_windows_resources();
    }
    let platform = if platform == "apple" {
        if matches!(
            env::var("CARGO_CFG_TARGET_OS").as_deref(),
            Ok("ios" | "tvos" | "watchos")
        ) {
            "ios"
        } else {
            "macos"
        }
    } else {
        platform
    };
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // The Android shell is a cdylib only on Android (`exact_painted::canvas_jni!`); off it the library is empty.
    if platform == "android" && env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        fs::write(out.join("entry.rs"), "").unwrap();
        return;
    }
    if platform == "android"
        && take_android_linked(&["entry.rs"]).unwrap_or_else(|e| panic!("Android bake: {e}"))
    {
        return;
    }
    // An Apple build that links the plan (`host/apple/build.mjs`) bakes before Cargo with this script, as Caltrain's.
    if matches!(platform, "macos" | "ios")
        && crate::take_linked(&["entry.rs"]).unwrap_or_else(|e| panic!("linked bake: {e}"))
    {
        return;
    }
    let app = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join(app_dir);
    println!("cargo:rerun-if-env-changed=EXACT_ASSET_ROOTS");
    // The manifest is a game's resolved `.shells/app.json` where it has one (`Manifest::read`).
    for path in [
        "app.json",
        ".shells/app.json",
        "assets",
        "deck",
        "gpu/shaders",
    ]
    .iter()
    .map(|path| app.join(path))
    {
        // A nonexistent watch path makes Cargo rebuild every invocation.
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    let source = app.join("app.contract");
    let manifest = contract::Manifest::read(&app).unwrap_or_else(|e| panic!("app.json: {e}"));
    let parallel = cfg!(windows)
        && platform == "windows"
        && env::var_os("CARGO").is_some()
        && env::var("NUM_JOBS").as_deref() != Ok("1");
    let (sources, compiled) = watch_app(&app, &manifest, Some(&source), parallel, |watch| {
        let development = matches!(
            env::var("EXACT_UPDATE_TRUST").as_deref(),
            Ok("development") | Err(env::VarError::NotPresent)
        );
        // Use the map's canonical filename only if it still names the same entry
        // in the same app. A symlinked entry can point into another app.
        let canonical = if development {
            source.canonicalize().ok().filter(|path| {
                path.file_name() == source.file_name()
                    && app.canonicalize().ok().as_deref() == path.parent()
            })
        } else {
            None
        };
        let path = canonical.as_deref().unwrap_or(&source);
        let mapped = canonical.is_some();
        let bake_target = contract::bake_target(
            platform,
            env::var("CARGO_CFG_TARGET_OS").ok().as_deref(),
            env::var("TARGET").ok().as_deref(),
        );
        let project_swift = matches!(platform, "ios" | "macos") && {
            println!("cargo:rerun-if-env-changed=EXACT_FORMA_SWIFT");
            env::var("EXACT_FORMA_SWIFT").as_deref() == Ok("1")
        };
        if project_swift {
            contract::forma_gen::compile_path_swift_for_target(path, Some(bake_target), mapped)
        } else {
            let (compiled, warned) = watch.compile_for_target(path, Some(bake_target), mapped);
            (compiled.map(|(plan, map)| (plan, map, None)), warned)
        }
    })
    .unwrap_or_else(|e| panic!("app.json: {e}"));
    let (compiled, warned) = compiled.expect("the main entry was supplied");
    // A build prints the compiler's warnings, not only `contract build` (LLP 1116.004 D7).
    for warning in &warned {
        println!("cargo:warning={}", warning.to_string().replace('\n', " "));
    }
    let (plan, map, swift) =
        compiled.unwrap_or_else(|errors| panic!("app.contract: {}", errors[0]));
    crate::compat::check_listed_input(platform, [("app.contract", &plan)])
        .unwrap_or_else(|e| panic!("{e}"));
    // Compatibility reads the source declarations before the bake adds boot answers.
    let mut boot_plan = plan.clone();
    if boot_plan.app_id.is_empty() {
        boot_plan.app_id = manifest.id.clone();
    }
    let grants = data.grants().to_string();
    let baked = contract::bake(boot_plan, data).unwrap_or_else(|e| panic!("bake: {e}"));
    let bytes = baked.encode();
    if let Some(names) = swift {
        let file = out.join("forma.swift");
        if fs::read(&file).ok().as_deref() != Some(names.as_bytes()) {
            fs::write(file, &names).unwrap();
        }
        // Cargo preserves stdout for the selected run even when OUT_DIR has
        // files from earlier runs. Bind the projection to both exact byte sets.
        println!(
            "cargo:metadata=exact-forma-swift={}:{}",
            contract::plan_digest(&bytes),
            contract::plan_digest(names.as_bytes())
        );
    }
    fs::write(out.join("app.plan"), bytes).unwrap();
    let target = env::var("TARGET").unwrap();
    // Android's Canvas host is the Linux host's presenter under Android's own Canvas, so its
    // cohort is Linux's for this target (as apps/caltrain/android/build.rs computes it).
    let cohort = if platform == "android" {
        "linux"
    } else {
        platform
    };
    let compat = crate::compat::compatibility_id_inner(
        &app,
        (cohort, &target),
        &manifest,
        Some(&grants),
        None,
        host_work,
        crate::compat::Sources::compiled(&plan, map.as_ref(), sources),
    )
    .unwrap_or_else(|e| panic!("compatibility id: {e}"));
    drop((plan, map));
    let mode = compat.inputs["rustMode"].as_str().unwrap_or("off");
    assert!(
        shape.replacement || mode == "off",
        "generated game hosts require app.json rust: false"
    );
    fs::write(out.join("compat.json"), compat.to_json()).unwrap();
    // What the APK's build reads beside the plan: its capabilities and derived permissions, and the hatches' install
    // (`hatches.rs`), as a TypeScript app's Android crate writes it.
    if platform == "android" {
        contract::native::android_entry(&app, &manifest, &baked, &out)
            .unwrap_or_else(|e| panic!("android: {e}"));
    }
    let entry = Entry {
        platform,
        constructor,
        inputs: &compat.inputs,
    };
    if let Some(replaced) = replace(&entry) {
        fs::write(out.join("entry.rs"), replaced).unwrap();
        return;
    }
    let mode = match platform {
        // The web links no Rust executor without a module to swap in (LLP 1047 D3).
        "web" => contract::web_rust_mode(&compat.inputs),
        _ => mode,
    };
    let split = contract::native::android_payload() && compat.embedded["trust"] == "production";
    let source = runtime_entry_named(
        data_type,
        constructor,
        mode,
        &compat.inputs,
        split.then_some(ANDROID_MANIFEST_APP),
    )
    .unwrap();
    let linked = if platform == "web" {
        contract::web_linked(&baked, &compat.inputs)
    } else {
        String::new()
    };
    let host = host(
        platform, shape, &app, &baked, &target, &compat, &manifest, &out,
    );
    let embedded = if platform == "android" || linked_apple(platform) {
        ""
    } else {
        r#"const PLAN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/app.plan"));
const COMPAT: &str = include_str!(concat!(env!("OUT_DIR"), "/compat.json"));"#
    };
    let entry_path = out.join("entry.rs");
    let entry = format!("\n{embedded}\n{source}\n{linked}\n{host}\n");
    if fs::read(&entry_path).ok().as_deref() != Some(entry.as_bytes()) {
        fs::write(entry_path, entry).unwrap();
    }
}

/// A `DataSource` value paired with the Rust type path that resolved to it (constructed by [`crate::named!`]), so
/// `app.json`'s `rust.data.type` may name a `pub use` re-export or type alias rather than only the defining path.
pub struct Named<D> {
    path: &'static str,
    data: D,
}

impl<D> Named<D> {
    /// Pair `data` with its compile-time checked type path. Construct through [`crate::named!`].
    #[doc(hidden)]
    pub fn new(path: &'static str, data: D) -> Self {
        Self { path, data }
    }
}

impl<D: exact_runner::host_work::HostWork> exact_runner::host_work::HostWork for Named<D> {
    const LOCAL: bool = D::LOCAL;
}

/// A `DataSource` passed to [`app`]: either a bare source (checked against `std::any::type_name`) or a [`Named`]
/// source from [`crate::named!`] (checked against the compile-time verified authored path).
pub trait SourceSpec {
    /// The underlying `DataSource` type.
    type Data: DataSource;
    /// Unwrap the source and its type path.
    fn into_source(self) -> (Self::Data, &'static str);
}

impl<D: DataSource> SourceSpec for D {
    type Data = D;
    fn into_source(self) -> (D, &'static str) {
        (self, std::any::type_name::<D>())
    }
}

impl<D: DataSource> SourceSpec for Named<D> {
    type Data = D;
    fn into_source(self) -> (D, &'static str) {
        (self.data, self.path)
    }
}

/// Borrowed form of [`SourceSpec`], for mixed bakes (`exact_js_bake::build_mixed_with`, `build_beside`).
pub trait SourceRef {
    /// Borrow the underlying `DataSource` and its type path.
    fn as_source(&self) -> (&dyn DataSource, &'static str);
}

impl<D: DataSource> SourceRef for D {
    fn as_source(&self) -> (&dyn DataSource, &'static str) {
        (self, std::any::type_name::<D>())
    }
}

impl<D: DataSource> SourceRef for Named<D> {
    fn as_source(&self) -> (&dyn DataSource, &'static str) {
        (&self.data, self.path)
    }
}

/// A generated host crate's bake (LLP 1153.003 D2), its build script's one line: the app one level up from
/// `.exact/shells/<kind>` at `app_dir`, baked for `platform` through `data`, the source app.json's `rust.data` names,
/// which the entry holds in host storage, and whether its type hands out host work ([`crate::hands_out_work!`]).
pub fn app<S: SourceSpec>(platform: &str, app_dir: &str, data: S, host_work: bool) {
    let app = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join(app_dir);
    let declared = contract::Manifest::read(&app)
        .and_then(|manifest| manifest.rust_data())
        .unwrap_or_else(|e| panic!("app.json: {e}"))
        .unwrap_or_else(|| panic!("app.json names no rust.data"));
    let (data, passed) = data.into_source();
    assert_eq!(
        passed, declared.ty,
        "the source is the one app.json's rust.data names (wrap a re-exported or aliased type with `exact_bake::named!({}, …)`)",
        declared.ty
    );
    let data_type = format!("exact_data_host::Storage<{}>", declared.ty);
    let constructor = format!("exact_data_host::Storage::new({})", declared.source);
    bake(
        platform,
        app_dir,
        &Shape::APP,
        data,
        host_work,
        &data_type,
        &constructor,
        |_| None,
    );
}

/// Whether this is an Apple bake run before Cargo (`take_linked`), whose entry reads the plan the link carries.
fn linked_apple(platform: &str) -> bool {
    matches!(platform, "macos" | "ios") && env::var_os("EXACT_BAKED").is_some()
}

/// The entry's host: its exports over `AppData`, and the desktop hosts' `main` with the packages they compose.
#[allow(clippy::too_many_arguments)]
fn host(
    platform: &str,
    shape: &Shape,
    app: &Path,
    baked: &exact_plan::Plan,
    target: &str,
    compat: &crate::Compat,
    manifest: &contract::Manifest,
    out: &Path,
) -> String {
    if matches!(platform, "linux" | "windows") {
        // Both apps and games compose Rust hatches from `modules/<platform>` into `hatches.rs` (expo/exact#1468).
        if shape.composed {
            contract::native::write_desktop_packages(platform, app, &baked.encode(), target, out)
                .and_then(|()| contract::native::write_desktop_hatches(platform, app, target, out))
                .unwrap_or_else(|e| panic!("packages: {e}"));
        } else {
            contract::native::write_desktop_hatches(platform, app, target, out)
                .unwrap_or_else(|e| panic!("hatches: {e}"));
        }
    }
    let composed =
        "exact_painted::Composed { packages: exact_packages(), hatches: exact_hatches() }";
    let packages = if !matches!(platform, "linux" | "windows") {
        String::new()
    } else if shape.composed {
        r#"include!(concat!(env!("OUT_DIR"), "/packages.rs"));
include!(concat!(env!("OUT_DIR"), "/hatches.rs"));"#
            .to_string()
    } else {
        // The packages' Linux or Windows implementations (LLP 1133.022 D10 item 5),
        // alongside the app's Rust hatches (`hatches.rs`, expo/exact#1468).
        format!(
            "{}\ninclude!(concat!(env!(\"OUT_DIR\"), \"/hatches.rs\"));",
            contract::native::plan_packages(app, baked, target)
                .unwrap_or_else(|e| panic!("packages: {e}"))
        )
    };
    let main = match platform {
        "linux" => compat.linux_main(composed),
        "windows" => format!(
            "{}fn main() {{ std::process::exit(exact_windows::run_baked::<AppData, ADMIT_AGENT>({:?}, window(), PLAN, COMPAT, {composed}, SERVICES)); }}",
            compat
                .windows_shell(baked, manifest)
                .unwrap_or_else(|e| panic!("app.json: {e}")),
            manifest.name,
        ),
        "web" => "exact_web::host!(AppData, PLAN, COMPAT, app_data);".into(),
        "macos" | "ios" => {
            let host = if compat.inputs["store"]["L"] == "0" {
                "exact_apple"
            } else {
                "exact_apple_update"
            };
            let (plan, compat_json) = if linked_apple(platform) {
                fs::write(out.join("app.hbc"), []).unwrap(); // the link's module section: no bytecode
                ("exact_apple::baked::plan()", "exact_apple::baked::compat()")
            } else {
                ("PLAN", "COMPAT")
            };
            // What the archive links, as its compatibility inputs name it (LLP 1047.001 D2).
            format!(
                "{}{host}::host!(AppData, {plan}, {compat_json}; linked = EXACT_LINKED);",
                crate::apple_link(compat, host)
            )
        }
        "android" => android_host(shape.composed && compat.inputs["store"]["L"] != "0"),
        _ => panic!("unsupported host platform: {platform}"),
    };
    format!("{packages}\n{main}")
}

/// The Canvas host's exports over `AppData`, with the hatches `android_entry` wrote, an app's and a game's alike (LLP
/// 1115.001.000 D4, D5); `updates`, the update store's opener, which an app's crate links at deploy.store.android "A"
/// (LLP 1030.006 D3).
fn android_host(updates: bool) -> String {
    let updates = if updates {
        ", updates = exact_painted_update::open"
    } else {
        ""
    };
    format!("include!(concat!(env!(\"OUT_DIR\"), \"/hatches.rs\"));\nexact_painted::canvas_jni!(crate::AppData, hatches = crate::exact_hatches(){updates});")
}

/// The Apple host's exports over `AppData`, with the plan and compat.json named by the Rust expressions `plan` and
/// `compat`, linking every capability into the host without an update store.
pub fn apple_host(plan: &str, compat: &str) -> String {
    format!("exact_apple::host!(AppData, {plan}, {compat}, None, std::ptr::null(), app_data);")
}

/// The entry over `data_type`, constructed as `constructor`; a source of `()` is the empty one, named by the app's id.
pub fn runtime_entry(
    data_type: &str,
    constructor: &str,
    mode: &str,
    inputs: &serde_json::Value,
) -> Result<String, String> {
    runtime_entry_named(data_type, constructor, mode, inputs, None)
}

/// The Rust expression that names a data source from the separate Android image.
pub const ANDROID_MANIFEST_APP: &str =
    r#"::exact_painted::android::baked_app(::exact_painted::android_baked!("exact_compat_json"))"#;

fn runtime_entry_named(
    data_type: &str,
    constructor: &str,
    mode: &str,
    inputs: &serde_json::Value,
    app: Option<&str>,
) -> Result<String, String> {
    let manifest = inputs["app"].as_str().map(|app| format!("{app:?}"));
    let app = app.or(manifest.as_deref());
    if data_type != "()" {
        return contract::rust_entry_naming(data_type, constructor, mode, inputs, app);
    }
    // Native storage asks the source's identity before the runner binds the plan.
    empty_entry(
        constructor,
        inputs,
        app.ok_or("game runtime needs an app id")?,
    )
}

/// The entry over an empty data source, which names the app by `app`, a Rust expression of type `&str`.
pub fn empty_entry(
    constructor: &str,
    inputs: &serde_json::Value,
    app: &str,
) -> Result<String, String> {
    // An empty source has nothing to place: the shared Apple game shell's entry is the same for every placement.
    let entry =
        contract::rust_entry_composed("ExactEmptyData", constructor, "off", inputs, Some(app))?;
    Ok(format!(
        r#"#[derive(Default)]
struct ExactEmptyData;
impl exact_runner::DataSource for ExactEmptyData {{
    fn app_id(&self) -> &str {{ {app} }}
    fn query(&mut self, source: &str, args: &[exact_runner::Value])
        -> Result<exact_runner::Value, exact_runner::DataError>
    {{
        exact_runner::DataSource::query(&mut (), source, args)
    }}
}}
{entry}"#
    ))
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
