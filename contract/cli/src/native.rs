//! The app's native-module roster (LLP 1024 D1): the tags its module
//! artifact serves, declared in `app.json` under `modules`, and
//! the views its packages serve (`package_views`). A module tag neither
//! names is `bake-unknown-module`, so a typo
//! is a named diagnostic in the dev loop and in every build, never an empty
//! box at runtime. Beside it, the app's `data-*` words (LLP 1075.003 Q2):
//! `"data": ["word", …]`, from which the Apple build also writes the Swift
//! module's typed keys; a word the list lacks is `bake-undeclared-data`.
//! And its `hatch` words (LLP 1075.003.000 Q1): `"hatches": ["word", …]`, the
//! same way, `bake-undeclared-hatch`; or `{"word": ["ios", …]}`, each word
//! with the platforms that handle it (LLP 1075.003.000.001 §5).

use super::{CompileError, Manifest};
use crate::package_views::PackageView;
use contract_syntax::{File, Span};
use std::path::Path;

mod packages;
mod slot;
pub mod widgets;
pub(crate) use packages::implementation_imports;
pub use packages::{bound, plan_packages, rust_packages, write_desktop_packages, Bound};
pub use slot::{native_slot, NativeSelection, NativeSlot};

/// The app's native view declarations, in manifest order (the compatibility input).
pub struct ModuleRoster<'a>(Vec<(&'a str, Option<Vec<&'a str>>)>);

impl<'a> ModuleRoster<'a> {
    /// Tags whose factories this host must supply.
    pub fn tags_on(&self, platform: &str) -> Vec<&'a str> {
        self.0
            .iter()
            .filter(|(_, hosts)| hosts.as_ref().is_none_or(|h| h.contains(&platform)))
            .map(|(tag, _)| *tag)
            .collect()
    }

    fn hosts(&self, tag: &str) -> Option<&[&str]> {
        self.0.iter().find(|(t, _)| *t == tag)?.1.as_deref()
    }
}

/// Read both manifest spellings at the boundary, before checking any host.
pub fn roster(manifest: &Manifest) -> Result<ModuleRoster<'_>, String> {
    let mut rows = Vec::new();
    let Some(value) = manifest.json.get("modules") else {
        return Ok(ModuleRoster(rows));
    };
    let items = value
        .as_array()
        .ok_or("app.json `modules` is a list of custom-element tags")?;
    for (i, item) in items.iter().enumerate() {
        let error = |why: &str| format!("app.json modules[{i}] {item}: {why}");
        let tag = item
            .as_str()
            .or_else(|| item.get("tag")?.as_str())
            .filter(|tag| contract_lower::is_module_tag(tag))
            .ok_or_else(|| error("expected a lowercase custom-element name (LLP 1024 D1)"))?;
        if let Some(key) = item
            .as_object()
            .and_then(|o| o.keys().find(|k| *k != "tag" && *k != "hosts"))
        {
            return Err(error(&format!("unknown key `{key}`")));
        }
        if rows.iter().any(|(t, _)| *t == tag) {
            return Err(error(&format!("duplicate tag `{tag}`")));
        }
        let hosts = item
            .get("hosts")
            .map(|l| crate::manifest::host_list(l, &HATCH_PLATFORMS, true, false, &error("hosts")))
            .transpose()?;
        rows.push((tag, hosts));
    }
    Ok(ModuleRoster(rows))
}

use contract_lower::platform_reach::{PlatformScope, ALL_PLATFORMS, HATCH_HOSTS};

fn check_platforms(
    file: &File,
    roster: &ModuleRoster,
    targets: u16,
    errors: &mut Vec<CompileError>,
) {
    use contract_syntax::Node;
    for c in &file.components {
        let scope = PlatformScope::new(&c.resources, &c.derives);
        let nodes = Node::walk_with(&c.view, (targets, scope), |node, (reach, scope)| {
            let (yes, no) = match node {
                Node::When { cond, .. } => scope.test_hosts(cond, true),
                _ => (ALL_PLATFORMS, ALL_PLATFORMS),
            };
            let children = node.scoped_child_lists();
            std::array::from_fn(|arm| {
                let (children, binds) = children[arm];
                let mask = reach & [yes, no][arm];
                (!children.is_empty() && mask != 0).then(|| (mask, scope.shadow(binds)))
            })
        });
        for (node, (reach, scope)) in nodes {
            let Node::Element { tag, span, .. } = node else {
                continue;
            };
            let Some(hosts) = roster.hosts(tag) else {
                continue;
            };
            let allowed = hosts
                .iter()
                .fold(0, |mask, h| mask | exact_plan::Plan::hatch_platform_bit(h));
            if reach & !allowed != 0 {
                let page = scope.first_page().unwrap_or("hostPage");
                let guard = hosts
                    .iter()
                    .map(|h| format!(r#"{page}.platform == "{h}""#))
                    .collect::<Vec<_>>()
                    .join(" || ");
                let message = format!("`{tag}` is served on {}. Put `if {guard}` at this use with {page} bound to exactPage().", hosts.join(", "));
                errors.push(CompileError {
                    pass: "bake",
                    id: "bake-module-host".into(),
                    message,
                    span: *span,
                    file: None,
                    related: Box::new([]),
                });
            }
        }
    }
}

/// The `data-*` words in `manifest`, each checked against HTML's spelling
/// and the words a host already writes.
pub fn data_words(manifest: &Manifest) -> Result<Vec<String>, String> {
    words(manifest, &Words::DATA)
}

/// The `hatch` words in `manifest` (LLP 1075.003.000 Q1): the nodes the
/// app's native code receives, each a word as `data-*`'s are. Either form
/// of the declaration, every platform's words.
pub fn hatch_words(manifest: &Manifest) -> Result<Vec<String>, String> {
    Ok(hatch_table(manifest)?.into_iter().map(|(w, _)| w).collect())
}

/// The platforms a hatch word may name (LLP 1075.003.000.001 §5).
pub use contract_syntax::MODULE_PLATFORMS as HATCH_PLATFORMS;

/// The words `platform`'s module handles (LLP 1075.003.000.001 §4.3, §5),
/// sorted: every word of a plain list, and of the object form the words
/// that name the platform. The bake reads this for the plan's requirement
/// and the cohort's capability; nothing is scanned or run.
pub fn hatches_on(manifest: &Manifest, platform: &str) -> Result<Vec<String>, String> {
    let mut words: Vec<String> = hatch_table(manifest)?
        .into_iter()
        .filter(|(_, on)| {
            on.as_ref()
                .is_none_or(|on| on.iter().any(|p| p == platform))
        })
        .map(|(w, _)| w)
        .collect();
    words.sort();
    Ok(words)
}

/// The plan's `hatches` rows (LLP 1075.003.000.001 §4.3): each declared
/// word with the mask of the platforms that handle it.
pub fn hatch_rows(manifest: &Manifest) -> Result<Vec<(String, u16)>, String> {
    let mut rows: Vec<(String, u16)> = hatch_table(manifest)?
        .into_iter()
        .map(|(word, on)| {
            let mask = match on {
                None => HATCH_PLATFORMS
                    .iter()
                    .fold(0, |m, p| m | exact_plan::Plan::hatch_platform_bit(p)),
                Some(on) => on
                    .iter()
                    .fold(0, |m, p| m | exact_plan::Plan::hatch_platform_bit(p)),
            };
            (word, mask)
        })
        .collect();
    rows.sort();
    Ok(rows)
}

/// What an app's Linux crate adds to its generated entry for its hatches,
/// and the host call its `main` makes (LLP 1075.003.000.001 §5): the text of
/// [`rust_hatches`] and `run_with_hatches`, or nothing and plain `run` when
/// the app has no hatch files, each with the baked `Services` selected by
/// `inputs`. The platform is the build target's own, so an Android or Windows
/// build of the crate handles that platform's words.
pub fn rust_hatch_entry(
    app_root: &Path,
    manifest: &Manifest,
    target: &str,
    host: &str,
    inputs: &serde_json::Value,
) -> Result<(String, String), String> {
    let hatches = watched_rust_hatches(app_root, manifest, hatch_platform(target))?;
    let svc = format!("{host}::Services::default(){}", crate::fold_service(inputs));
    Ok(match hatches {
        Some(text) => (
            text,
            format!(
                "run_with_hatches::<AppData, hatches::ExactHatches>(PLAN, COMPAT, HatchKey::WORDS, {svc})"
            ),
        ),
        None => (String::new(), format!("run::<AppData>(PLAN, COMPAT, {svc})")),
    })
}

/// What the Linux and Windows crates `exact new` generates include beside
/// their plan (`scripts/app-shells.mjs`): `hatches.rs`, which defines
/// `exact_hatches()`, the app's Rust hatches for the host's `Composed`, as
/// [`rust_hatch_entry`] gives an authored crate's; `None` when the app has
/// no hatch files.
pub fn write_desktop_hatches(
    platform: &str,
    app_root: &Path,
    target: &str,
    out: &Path,
) -> Result<(), String> {
    if !matches!(platform, "linux" | "windows") || android_payload() {
        return Ok(());
    }
    // Absolute, since `include!` resolves a relative path against OUT_DIR.
    let app_root =
        std::fs::canonicalize(app_root).map_err(|e| format!("{}: {e}", app_root.display()))?;
    let manifest = Manifest::read(&app_root)?;
    let install = "Option<::exact_painted::hatches::Install>";
    let text = match watched_rust_hatches(&app_root, &manifest, hatch_platform(target))? {
        Some(rust) => format!(
            "{rust}fn exact_hatches() -> {install} {{\n    Some(::exact_painted::hatches::install::<hatches::ExactHatches>(HatchKey::WORDS))\n}}\n"
        ),
        None => format!("fn exact_hatches() -> {install} {{\n    None\n}}\n"),
    };
    let path = out.join("hatches.rs");
    if std::fs::read(&path).ok().as_deref() == Some(text.as_bytes()) {
        return Ok(());
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The platform whose hatch words a painting host's build for `target`
/// handles.
fn hatch_platform(target: &str) -> &'static str {
    if target.contains("android") {
        "android"
    } else if target.contains("windows") {
        "windows"
    } else {
        "linux"
    }
}

/// [`rust_hatches`], and when the app has none, a watch on `modules`, so
/// that a first hatch file builds again.
fn watched_rust_hatches(
    app_root: &Path,
    manifest: &Manifest,
    platform: &str,
) -> Result<Option<String>, String> {
    let text = rust_hatches(app_root, manifest, platform)?;
    let modules = app_root.join("modules");
    if text.is_none() && modules.is_dir() {
        println!("cargo:rerun-if-changed={}", modules.display());
    }
    Ok(text)
}

/// Whether this Android bake writes data for the APK's separate image.
pub fn android_payload() -> bool {
    std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android")
        && std::env::var_os("EXACT_BAKED").is_some()
        && std::env::var_os("EXACT_RUST_BAKE").is_some()
}

// The separately run bake must leave Cargo's source inputs alone when only the data changed.
fn android_source(path: &Path, text: &str) -> Result<(), String> {
    if std::fs::read(path).ok().as_deref() != Some(text.as_bytes()) {
        std::fs::write(path, text).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// What an app's Android crate (the Canvas host's library) writes beside
/// its plan (LLP 1115.001.000 D2, D4): `hatches.rs`, which defines
/// `exact_hatches()`, the install `canvas_jni!` hands the host (the app's
/// Rust hatches, `modules/android/*.rs` or `modules/linux/*.rs`, with the
/// reader's Kotlin ones told beside them; the reader's alone when the app
/// has no Rust ones; none when it gives `android` no word); and what
/// [`android_reach`] writes, the widgets' `widgets.rs` ([`widgets`]), and
/// `launch.rs`, the launch modules called once before boot, and `baked.rs`,
/// the Canvas host's plan and compatibility accessors.
pub fn android_entry(
    app_root: &Path,
    manifest: &Manifest,
    plan: &exact_plan::Plan,
    out_dir: &Path,
) -> Result<(), String> {
    let install = "Option<::exact_painted::hatches::Install>";
    android_source(
        &out_dir.join("launch.rs"),
        &crate::logic::painted_launch_parts(app_root, manifest, "android")?,
    )?;
    let (plan_bytes, compat_text) = if android_payload() {
        (
            r#"::exact_painted::android_baked!("exact_app_plan")"#,
            r#"std::str::from_utf8(::exact_painted::android_baked!("exact_compat_json")).expect("baked compat.json is UTF-8")"#,
        )
    } else {
        (
            r#"include_bytes!(concat!(env!("OUT_DIR"), "/app.plan"))"#,
            r#"include_str!(concat!(env!("OUT_DIR"), "/compat.json"))"#,
        )
    };
    let compat = read_optional_compat(out_dir)?;
    let admit_agent = compat
        .as_ref()
        .is_some_and(|c| c["embedded"]["trust"].as_str() == Some("development"));
    let fold = exact_runner::Capability::FoldAccents;
    let known = match compat.as_ref().map(|c| &c["inputs"]) {
        Some(i) => Some(crate::logic::inputs_link_fold_accents(i)),
        None => (exact_runner::uses(plan).has(fold)
            || manifest.json["link"]
                .as_array()
                .is_some_and(|a| a.iter().any(|n| n == "fold_accents")))
        .then_some(true),
    };
    let fold_accents = if widgets::write(app_root, manifest, out_dir, known)? {
        "Some(::exact_painted::fold_accents_bounded)"
    } else {
        "None"
    };
    android_source(
        &out_dir.join("baked.rs"),
        &format!(
            "fn exact_plan() -> &'static [u8] {{ {plan_bytes} }}\nfn exact_compat() -> &'static str {{ {compat_text} }}\nconst ADMIT_AGENT: bool = {admit_agent};\nconst FOLD_ACCENTS: Option<::exact_painted::AccentFold> = {fold_accents};\n"
        ),
    )?;
    let text = match watched_rust_hatches(app_root, manifest, "android")? {
        Some(rust) => format!(
            "{rust}fn exact_hatches() -> {install} {{\n    Some(::exact_painted::hatches::install_with_reader::<hatches::ExactHatches>(HatchKey::WORDS))\n}}\n"
        ),
        None => {
            let words = hatches_on(manifest, "android")?;
            if words.is_empty() {
                format!("fn exact_hatches() -> {install} {{\n    None\n}}\n")
            } else {
                format!(
                    "fn exact_hatches() -> {install} {{\n    Some(::exact_painted::hatches::install_with_reader::<()>(&{words:?}))\n}}\n"
                )
            }
        }
    };
    android_source(&out_dir.join("hatches.rs"), &text)?;
    android_reach_with_compat(app_root, plan, out_dir, compat.as_ref())
}

fn read_optional_compat(out_dir: &Path) -> Result<Option<serde_json::Value>, String> {
    let path = out_dir.join("compat.json");
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    Manifest::read_json(&bytes)
        .map(Some)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// What the APK's build reads beside an Android plan, from an app's
/// Android crate or a game's bake: `uses.txt`, [`android_uses`] one a line,
/// `permissions.txt`, the Android permissions its grant lines and module
/// names derive, and `transfers.rs`, the imported transfer package's JNI entry.
pub fn android_reach(
    app_root: &Path,
    plan: &exact_plan::Plan,
    out_dir: &Path,
) -> Result<(), String> {
    let compat = read_optional_compat(out_dir)?;
    android_reach_with_compat(app_root, plan, out_dir, compat.as_ref())
}

fn android_reach_with_compat(
    app_root: &Path,
    plan: &exact_plan::Plan,
    out_dir: &Path,
    compat: Option<&serde_json::Value>,
) -> Result<(), String> {
    let transfer = if plan.package_extensions().get("background-transfer")
        == Some(&"@exact/background-transfer")
    {
        "exact_painted::android_transfer_jni!(exact_compat());\n"
    } else {
        ""
    };
    android_source(&out_dir.join("transfers.rs"), transfer)?;
    let uses = android_uses(plan);
    std::fs::write(out_dir.join("uses.txt"), uses.join("\n")).map_err(|e| e.to_string())?;
    // The grant ceiling of the compatibility id the build script wrote
    // beside it, when it wrote one.
    let ceiling = compat.and_then(|c| c["inputs"]["grantCeiling"].as_str());
    let permissions = android_permissions(plan, ceiling, &app_text(app_root));
    std::fs::write(out_dir.join("permissions.txt"), permissions.join("\n"))
        .map_err(|e| e.to_string())
}

/// What an APK links for `plan`, by name: the plan's capabilities (a date or
/// time control links Compose Material 3), and `video` where the plan makes a
/// `video` or `audio`, which links Media3's player (LLP 1042.001 D2). Only
/// Android links anything for a media node, so it is not a capability.
pub fn android_uses(plan: &exact_plan::Plan) -> Vec<&'static str> {
    let mut uses: Vec<&'static str> = exact_runner::uses(plan).iter().map(|c| c.name()).collect();
    if plan.nodes.iter().any(|node| {
        exact_kernel::NodeType::from_wire(node.node_type) == Some(exact_kernel::NodeType::Video)
    }) {
        uses.push("video");
        if exact_runner::uses::uses_picture_in_picture(plan) {
            uses.push("videoPictureInPicture");
        }
    }
    if plan
        .module_events
        .iter()
        .any(|e| plan.str(e.package) == "@exact/calls" && plan.str(e.declared) == "callincoming")
    {
        uses.push("callsPush");
    }
    uses
}

/// The Android permissions the module names `text` (the app's source) uses
/// derive beside the grant lines' own, each where `ceiling` (the app's
/// grant lines, when known) grants the line it is under: a writing name's
/// ([`android_write_permissions`]) and a name's `derives` ([`derived`]).
pub fn android_permissions(
    plan: &exact_plan::Plan,
    ceiling: Option<&str>,
    text: &str,
) -> Vec<String> {
    let used = |name: &str| names(text, name);
    let mut permissions: Vec<String> = android_write_permissions(plan, ceiling, used)
        .into_iter()
        .map(str::to_owned)
        .collect();
    for (line, permission) in derived(plan, text, "android") {
        let granted = |g: &str| {
            (line.strip_prefix("device.")).is_none_or(|n| exact_runner::device::granted(g, n))
        };
        if ceiling.is_none_or(granted) && !permissions.contains(&permission) {
            permissions.push(permission);
        }
    }
    permissions.sort_unstable();
    permissions
}

/// All Android permissions required by `plan` beyond `grantCeiling`:
/// module-name-derived permissions (`android_permissions`) together with
/// install-time permissions declared in bound Android packages'
/// `manifest.permissions` and `app.json` `host.android.permissions`, plus the
/// bound implementation `exact.json` paths read.
pub fn android_required_permissions(
    app_root: &Path,
    plan: &exact_plan::Plan,
    ceiling: Option<&str>,
) -> Result<(Vec<String>, Vec<std::path::PathBuf>), String> {
    let mut permissions: std::collections::BTreeSet<String> =
        android_permissions(plan, ceiling, &app_text(app_root))
            .into_iter()
            .collect();
    let manifest = packages::android_manifest_permissions(app_root, plan)?;
    permissions.extend(manifest.permissions);
    Ok((permissions.into_iter().collect(), manifest.files))
}

/// What the app's use of its module names declares to `target`'s platform
/// beside its grant lines (`derives`, LLP 1133.026 D19 item 4: `ios` usage
/// keys, `android` permissions), each with the grant line whose purpose a
/// usage key takes: a name's own list where the app's source names it; per
/// option, the permission of each value the source writes as a string
/// literal, or of a flag it names; per grant line (a `device.` key), its
/// permission under that line wherever the name is used. A computed value of
/// an option is refused at bake (`contract-module-literal`), so a Contract
/// caller's values are in its text; data code's are its own literals.
pub fn derived(plan: &exact_plan::Plan, text: &str, target: &str) -> Vec<(String, String)> {
    use serde_json::Value;
    // A package's specifier (`"@exact/pedometer"`) names no module name.
    let mut code = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['"', '\'']) {
        let quote = &rest[at..at + 1];
        let close = rest[at + 1..].find(quote).map(|c| at + 1 + c);
        let spec = rest[at + 1..].starts_with('@');
        code.push_str(&rest[..at]);
        match (close, spec) {
            (Some(close), true) => rest = &rest[close + 1..],
            _ => {
                code.push_str(quote);
                rest = &rest[at + 1..];
            }
        }
    }
    code.push_str(rest);
    let text = code.as_str();
    let quoted = |v: &str| text.contains(&format!("\"{v}\"")) || text.contains(&format!("'{v}'"));
    let mut out: Vec<(String, String)> = Vec::new();
    for row in plan.modules.iter() {
        let sub: Value = serde_json::from_str(plan.str(row.substitute)).unwrap_or_default();
        let declares = &sub["derives"][target];
        if declares.is_null() || !names(text, plan.str(row.declared)) {
            continue;
        }
        let lines = match &sub["nameGrants"] {
            Value::Array(own) => own.clone(),
            _ => sub["grants"].as_array().cloned().unwrap_or_default(),
        };
        let first = (lines.first().and_then(Value::as_str))
            .unwrap_or_default()
            .to_owned();
        let mut keys: Vec<(String, &str)> = Vec::new();
        match declares {
            Value::Array(list) => keys.extend(
                list.iter()
                    .filter_map(Value::as_str)
                    .map(|k| (first.clone(), k)),
            ),
            Value::Object(by) => {
                for (option, d) in by {
                    let flag = option.rsplit('.').next().unwrap_or(option);
                    match d {
                        // A grant line in place of an option: any use of the
                        // name, under that line, since data code may compute
                        // the options (`getUserMedia(JSON.parse(saved))`), and
                        // the line is what admits the capability at all.
                        Value::String(k) if option.starts_with("device.") => {
                            keys.push((option.clone(), k))
                        }
                        Value::String(k) if names(text, flag) => keys.push((first.clone(), k)),
                        Value::Object(values) => keys.extend(
                            (values.iter())
                                .filter(|(v, _)| quoted(v))
                                .filter_map(|(_, k)| Some((first.clone(), k.as_str()?))),
                        ),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        for (line, key) in keys {
            let pair = (line, key.to_owned());
            if !out.contains(&pair) {
                out.push(pair);
            }
        }
    }
    out
}

/// The Android permissions the plan's module names derive beside what
/// their grant lines do (LLP 1133.018 D11): a name that writes the person's
/// store (`"writes": true`) and that the app `uses` derives each of its
/// lines' `android_writes` where `grants` grants that line (every line, with
/// no `grants`). So an app that only reads its calendar declares no
/// `WRITE_CALENDAR`. The plan holds every name of a module the app uses, so
/// which the app calls is read from its source, as the Apple build finds the
/// strings keys an option names (LLP 1133.002 D10).
pub fn android_write_permissions(
    plan: &exact_plan::Plan,
    grants: Option<&str>,
    uses: impl Fn(&str) -> bool,
) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for row in plan.modules.iter() {
        let sub: serde_json::Value =
            serde_json::from_str(plan.str(row.substitute)).unwrap_or_default();
        if sub["writes"] != true || !uses(plan.str(row.declared)) {
            continue;
        }
        let lines = match &sub["nameGrants"] {
            serde_json::Value::Array(own) => own.clone(),
            _ => sub["grants"].as_array().cloned().unwrap_or_default(),
        };
        for name in lines
            .iter()
            .filter_map(|l| l.as_str()?.strip_prefix("device."))
        {
            if grants.is_some_and(|g| !exact_runner::device::granted(g, name)) {
                continue;
            }
            let row = exact_runner::device::DEVICES
                .iter()
                .find(|d| d.name == name);
            out.extend(row.map_or(&[][..], |d| d.android_writes));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The app's source that can call a module name: every `.contract` file in
/// its tree, its Rust, where the generated binding names it in snake case,
/// and the scripts its data module imports. A script nothing imports, such
/// as a stale `dist/*.js`, is not read, so it declares nothing.
pub fn app_text(app_root: &Path) -> String {
    fn walk(dir: &Path, out: &mut String) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if ft.is_dir() {
                if !(name.starts_with('.') || name == "node_modules" || name == "target") {
                    walk(&path, out);
                }
            } else if ft.is_file() && (name.ends_with(".contract") || name.ends_with(".rs")) {
                out.push_str(&std::fs::read_to_string(&path).unwrap_or_default());
                out.push('\n');
            }
        }
    }
    let mut out = String::new();
    walk(app_root, &mut out);
    out.push_str(&crate::sources::data::script_text(app_root));
    out
}

/// Whether `text` names module name `name` as a word, as written or as the
/// binding's snake-case function.
fn names(text: &str, name: &str) -> bool {
    let snake: String = name
        .chars()
        .flat_map(|c| match c.is_ascii_uppercase() {
            true => vec!['_', c.to_ascii_lowercase()],
            false => vec![c],
        })
        .collect();
    let word = |w: &str| {
        text.match_indices(w).any(|(at, _)| {
            let ident = |c: char| c.is_alphanumeric() || c == '_';
            !text[..at].ends_with(ident) && !text[at + w.len()..].starts_with(ident)
        })
    };
    word(name) || word(&snake)
}

/// A painting host's hatches for an app's own crate (LLP 1075.003.000.001
/// §5): Rust for its generated entry, or `None` when the app has no
/// `modules/linux/*.rs`. The text is the typed `HatchKey`, with only the
/// words `platform` (`linux`, `windows` or `android`) handles, so module code that
/// names another platform's word does not compile; then a module `hatches`
/// that includes each file, in name order. The files name their one type
/// once (`pub type ExactHatches = App;`), and the entry hands the host
/// `hatches::ExactHatches` and `HatchKey::WORDS`. Nothing here constructs it.
pub fn rust_hatches(
    app_root: &Path,
    manifest: &Manifest,
    platform: &str,
) -> Result<Option<String>, String> {
    // A painting host's own Rust when the app has some (`modules/android`,
    // `modules/windows`), else the presenter's, `modules/linux`. Android's
    // directory may hold only the reader's Kotlin (LLP 1115.001.000 D4).
    let rust = |directory: &Path| {
        std::fs::read_dir(directory)
            .into_iter()
            .flatten()
            .flatten()
            .any(|entry| entry.path().extension().is_some_and(|e| e == "rs"))
    };
    let own = app_root.join("modules").join(platform);
    let directory = if rust(&own) {
        own
    } else {
        // Watched, so that the platform's first Rust file replaces Linux's.
        let parent = app_root.join("modules");
        let watch = [&own, &parent].into_iter().find(|d| d.is_dir());
        if let Some(watch) = watch.filter(|_| platform != "linux") {
            println!("cargo:rerun-if-changed={}", watch.display());
        }
        app_root.join("modules/linux")
    };
    let mut files: Vec<_> = std::fs::read_dir(&directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "rs"))
        .collect();
    if files.is_empty() {
        return Ok(None);
    }
    files.sort();
    let words = hatches_on(manifest, platform)?;
    let variant = |word: &str| {
        let name: String = word
            .split('-')
            .enumerate()
            .map(|(i, part)| match part.as_bytes().first() {
                None => "_".to_owned(),
                Some(c) if i > 0 && c.is_ascii_digit() => format!("_{part}"),
                _ => part[..1].to_ascii_uppercase() + &part[1..],
            })
            .collect();
        match name.as_str() {
            "Self" => "_Self".to_owned(),
            _ => name,
        }
    };
    let list = |each: &dyn Fn(&String) -> String| words.iter().map(each).collect::<String>();
    let mut text = String::from(
        "/// One of the app's `hatch` words this platform handles (app.json `hatches`).\n#[allow(dead_code, non_camel_case_types)]\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub enum HatchKey {\n",
    );
    text += &list(&|w| format!("    /// `hatch=\"{w}\"`.\n    {},\n", variant(w)));
    text += "}\n#[allow(dead_code)]\nimpl HatchKey {\n    /// The words this platform's hatches were built to handle.\n    pub const WORDS: &'static [&'static str] = &[";
    text += &list(&|w| format!("{w:?}, "));
    text += "];\n    /// The key of a node's word (`HatchKey::of(element.hatch())`).\n    pub fn of(word: &str) -> Option<HatchKey> {\n        match word {\n";
    text += &list(&|w| format!("            {w:?} => Some(HatchKey::{}),\n", variant(w)));
    text += "            _ => None,\n        }\n    }\n    /// The word as the Contract writes it.\n    pub fn word(self) -> &'static str {\n        match self {\n";
    text += &list(&|w| format!("            HatchKey::{} => {w:?},\n", variant(w)));
    text += "        }\n    }\n}\n/// The app's hatches: `modules/linux/*.rs`.\n#[allow(dead_code, missing_docs)]\nmod hatches {\n    #[allow(unused_imports)]\n    use super::HatchKey;\n";
    for file in &files {
        println!("cargo:rerun-if-changed={}", file.display());
        text += &format!("    include!({:?});\n", file.display().to_string());
    }
    println!("cargo:rerun-if-changed={}", directory.display());
    text += "}\n";
    Ok(Some(text))
}

/// A hatch word and the platforms that handle it; `None` is every platform.
type HatchRow = (String, Option<Vec<String>>);

/// `app.json` `hatches`: `["word", …]`, every platform the app builds, or
/// `{"word": ["ios", "web"], …}`, each word with the platforms that handle it.
fn hatch_table(manifest: &Manifest) -> Result<Vec<HatchRow>, String> {
    let Some(table) = manifest.json.get("hatches").and_then(|v| v.as_object()) else {
        return Ok(words(manifest, &Words::HATCHES)?
            .into_iter()
            .map(|w| (w, None))
            .collect());
    };
    table
        .iter()
        .map(|(word, on)| {
            if !contract_lower::dataset::is_word(word) {
                return Err(format!(
                    "app.json `hatches`: \"{word}\" is not a word: a lowercase letter followed by lowercase letters, digits or `-` (LLP 1075.003 Q2)"
                ));
            }
            let label = format!("app.json `hatches`: `{word}`");
            let platforms = crate::manifest::host_list(on, &HATCH_PLATFORMS, false, true, &label)?
                .into_iter()
                .map(str::to_owned)
                .collect();
            Ok((word.clone(), Some(platforms)))
        })
        .collect()
}

/// A list of words an app declares in `app.json`, and how the bake names
/// one it lacks.
struct Words {
    key: &'static str,
    noun: &'static str,
    /// How a use is written in Contract, around the word.
    written: (&'static str, &'static str),
    refusal: &'static str,
    /// Whether a host already writes the word itself (`data-*` only).
    reserved: fn(&str) -> bool,
}

impl Words {
    const DATA: Words = Words {
        key: "data",
        noun: "data-*",
        written: ("data-", ""),
        refusal: "bake-undeclared-data",
        reserved: contract_lower::dataset::reserved,
    };
    const HATCHES: Words = Words {
        key: "hatches",
        noun: "hatch",
        written: ("hatch=\"", "\""),
        refusal: "bake-undeclared-hatch",
        reserved: |_| false,
    };
    fn written(&self, word: &str) -> String {
        format!("`{}{word}{}`", self.written.0, self.written.1)
    }
}

fn words(manifest: &Manifest, kind: &Words) -> Result<Vec<String>, String> {
    let key = kind.key;
    let Some(value) = manifest.json.get(key) else {
        return Ok(Vec::new());
    };
    let words = value
        .as_array()
        .ok_or_else(|| format!("app.json `{key}` is a list of words"))?;
    let mut seen = std::collections::BTreeSet::new();
    words
        .iter()
        .map(|word| match word.as_str() {
            // Each word is one member of the Swift module's typed keys.
            Some(w) if !seen.insert(w) => Err(format!("app.json `{key}`: `{w}` is listed twice")),
            Some(w) if contract_lower::dataset::is_word(w) && !(kind.reserved)(w) => {
                Ok(w.to_owned())
            }
            Some(w) if contract_lower::dataset::is_word(w) => Err(format!(
                "app.json `{key}`: `{w}` is written by the web host on its own elements (LLP 1075.003 §3.3)"
            )),
            _ => Err(format!(
                "app.json `{key}`: {word} is not a word: a lowercase letter followed by lowercase letters, digits or `-` (LLP 1075.003 Q2)"
            )),
        })
        .collect()
}

/// Check `data-*` words across parsed files before scoping or lowering runs,
/// so loader-phase refusals do not hide `bake-undeclared-data` (#3272).
pub(crate) fn check_undeclared_data<'a>(
    files: impl IntoIterator<Item = &'a File>,
    app_root: &Path,
    sources: &crate::sources::Sources,
    undeclared: &mut Vec<CompileError>,
) {
    let used: Vec<(String, Span)> = files
        .into_iter()
        .flat_map(contract_lower::data_words)
        .collect();
    for error in check_words(used, app_root, &Words::DATA) {
        if error.id == Words::DATA.refusal {
            undeclared.push(sources.resolve(error));
        }
    }
}

/// Every module tag, `data-` word and `hatch` word in `file` against what the
/// app at `app_root` declares; the package views the file places, for the
/// plan's `views` table. Lowering uses the authored data names directly, so
/// undeclared words do not block access to the package view declarations.
pub(super) fn check(
    file: &File,
    app_root: &Path,
    profile: contract_lower::Profile,
    sources: &crate::sources::Sources,
    undeclared: &mut Vec<CompileError>,
) -> Result<Vec<PackageView>, Vec<CompileError>> {
    let (views, mut errors) = match check_modules(file, app_root, profile) {
        Ok(views) => (views, Vec::new()),
        Err(errors) => (Vec::new(), errors),
    };
    for error in check_words(contract_lower::data_words(file), app_root, &Words::DATA) {
        if error.id == Words::DATA.refusal {
            undeclared.push(sources.resolve(error));
        } else {
            errors.push(error);
        }
    }
    errors.extend(check_words(
        contract_lower::hatch_words(file),
        app_root,
        &Words::HATCHES,
    ));
    if errors.is_empty() {
        Ok(views)
    } else {
        Err(errors
            .into_iter()
            .map(|error| sources.resolve(error))
            .collect())
    }
}

fn stale_manifest_hint(app_root: &Path) -> &'static str {
    if Manifest::generated_stale(app_root) {
        "; .shells/app.json is stale, generated from an earlier app.json: \
         `bun exact.mjs shells` regenerates it, as the web and test builds do"
    } else {
        ""
    }
}

fn check_words(used: Vec<(String, Span)>, app_root: &Path, kind: &Words) -> Vec<CompileError> {
    if used.is_empty() {
        return Vec::new();
    }
    let refusal = |id: &str, message: String, span: Span| CompileError {
        pass: "bake",
        id: id.into(),
        message,
        span,
        file: None,
        related: Box::new([]),
    };
    // `hatches` has two forms (a list, or each word with its platforms).
    let read = |m: Manifest| match kind.key {
        "hatches" => hatch_words(&m),
        _ => words(&m, kind),
    };
    let declared = match Manifest::read(app_root).and_then(read) {
        Ok(declared) => declared,
        Err(message) => return vec![refusal("app-manifest", message, Span::default())],
    };
    let mut seen = std::collections::BTreeSet::new();
    used.into_iter()
        .filter(|(word, _)| {
            contract_lower::dataset::is_word(word)
                && !(kind.reserved)(word)
                && !declared.contains(word)
                && seen.insert(word.clone())
        })
        .map(|(word, span)| {
            let hint = contract_syntax::suggestion(&word, declared.iter().map(String::as_str))
                .map(|n| format!("; did you mean {}?", kind.written(n)))
                .unwrap_or_default();
            let listed = if declared.is_empty() {
                format!(
                    "the app declares no {} words (app.json `{}`)",
                    kind.noun, kind.key
                )
            } else {
                format!("the app's words are {}", declared.join(", "))
            };
            let stale = stale_manifest_hint(app_root);
            refusal(
                kind.refusal,
                format!(
                    "{} is not declared: {listed}{hint}{stale}",
                    kind.written(&word)
                ),
                span,
            )
        })
        .collect()
}

/// Each module tag `file` places against the app's roster and the views its
/// packages serve (`crate::package_views`); the package views it places.
fn check_modules(
    file: &File,
    app_root: &Path,
    profile: contract_lower::Profile,
) -> Result<Vec<PackageView>, Vec<CompileError>> {
    let used = contract_lower::module_tags(file);
    let refusal = |id: &str, message: String, span: Span| CompileError {
        pass: "bake",
        id: id.into(),
        message,
        span,
        file: None,
        related: Box::new([]),
    };
    let manifest =
        Manifest::read(app_root).map_err(|m| vec![refusal("app-manifest", m, Span::default())])?;
    let roster =
        roster(&manifest).map_err(|m| vec![refusal("app-manifest", m, Span::default())])?;
    if used.is_empty() {
        return Ok(Vec::new());
    }
    let packages = crate::package_views::declared(app_root)
        .map_err(|e| vec![refusal(e.id, e.message, Span::default())])?;
    if let Some(view) = packages
        .values()
        .find(|v| roster.0.iter().any(|(tag, _)| *tag == v.tag))
    {
        return Err(vec![refusal(
            "bake-view-twice",
            format!(
                "`{}` is declared by app.json `modules` and by {}: a tag is one per document, so take it out of `modules` or depend on another package",
                view.tag, view.package
            ),
            used.iter().find(|(t, _)| *t == view.tag).map_or_else(Span::default, |u| u.1),
        )]);
    }
    let known: Vec<&str> = (roster.0.iter().map(|(tag, _)| *tag))
        .chain(packages.keys().map(String::as_str))
        .collect();
    let mut placed = Vec::new();
    let mut errors: Vec<CompileError> = used
        .into_iter()
        .filter(|(tag, _)| {
            if let Some(view) = packages.get(tag) {
                if !placed.contains(view) {
                    placed.push(view.clone());
                }
            }
            !known.contains(&tag.as_str())
        })
        .map(|(tag, span)| {
            let hint = contract_syntax::suggestion(&tag, known.iter().copied())
                .map(|n| format!("; did you mean `{n}`?"))
                .unwrap_or_default();
            let listed = if known.is_empty() {
                "the app declares no native modules (app.json `modules`) and depends on no package that serves a view".to_owned()
            } else {
                format!("the app's modules and its packages' views are {}", known.join(", "))
            };
            let add = crate::package_views::standard_with(&tag)
                .map(|m| format!("; exact2's `{m}` module serves it: `bun exact.mjs add {m}` adds it to the app's package.json"))
                .unwrap_or_default();
            let stale = stale_manifest_hint(app_root);
            refusal(
                "bake-unknown-module",
                format!("`{tag}` is not a native module of this app: {listed}{hint}{add}{stale}"),
                span,
            )
        })
        .collect();
    if roster.0.iter().any(|(_, hosts)| hosts.is_some()) {
        let other = contract_lower::platform_reach::has_other_platform(
            app_root,
            profile,
            manifest.json.get("watch").is_some(),
        );
        check_platforms(
            file,
            &roster,
            if other { ALL_PLATFORMS } else { HATCH_HOSTS },
            &mut errors,
        );
    }
    if errors.is_empty() {
        Ok(placed)
    } else {
        Err(errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_entry_reads_literal_raw_value_keys_and_fails_closed_on_trust() {
        let dir = std::env::temp_dir().join(format!(
            "exact-native-admit-agent-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let manifest = Manifest {
            json: serde_json::json!({}),
            id: "test.android".into(),
            name: "Android".into(),
            declared: true,
        };
        let plan = crate::compile("component App\n  view\n    text \"Hi\"\n").unwrap();
        let raw_id = "$serde_json::private::RawValue";
        let composite = format!("MLDSA65-Ed25519-SHA512:{}", "A".repeat(2644));
        let run = |compat: Option<&str>| -> Result<String, String> {
            let path = out.join("compat.json");
            match compat {
                Some(text) => std::fs::write(&path, text).unwrap(),
                None => {
                    let _ = std::fs::remove_file(&path);
                }
            }
            android_entry(&dir, &manifest, &plan, &out)?;
            std::fs::read_to_string(out.join("baked.rs")).map_err(|e| e.to_string())
        };

        let prod_compat = serde_json::json!({
            "inputs": { "keys": { raw_id: &composite }, "grantCeiling": "net.fetch https://a.example" },
            "embedded": { "trust": "production" },
        })
        .to_string();
        assert!(
            run(Some(&prod_compat))
                .unwrap()
                .contains("const ADMIT_AGENT: bool = false;"),
            "production build with literal RawValue key ID must not admit agent"
        );

        let dev_compat = serde_json::json!({
            "inputs": { "keys": { raw_id: &composite } },
            "embedded": { "trust": "development" },
        })
        .to_string();
        assert!(
            run(Some(&dev_compat))
                .unwrap()
                .contains("const ADMIT_AGENT: bool = true;"),
            "explicit development build with literal RawValue key ID admits agent"
        );

        assert!(
            run(None)
                .unwrap()
                .contains("const ADMIT_AGENT: bool = false;"),
            "missing compat.json must fail closed"
        );
        assert!(
            run(Some(r#"{"embedded":{}}"#))
                .unwrap()
                .contains("const ADMIT_AGENT: bool = false;"),
            "missing embedded.trust must fail closed"
        );
        assert!(
            run(Some("{not json")).is_err(),
            "malformed compat.json must be refused"
        );
        assert!(
            run(Some(
                r#"{"embedded":{"trust":"production","trust":"development"}}"#
            ))
            .is_err(),
            "repeated keys in compat.json must be refused"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn android_entry_links_fold_accents_only_from_baked_capabilities() {
        let dir = std::env::temp_dir().join(format!(
            "exact-native-fold-link-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let manifest = Manifest {
            json: serde_json::json!({}),
            id: "test.android.fold".into(),
            name: "Fold".into(),
            declared: true,
        };
        let plain = crate::compile("component App\n  view\n    text \"Hi\"\n").unwrap();
        let fold = crate::compile("component App\n  view\n    text foldAccents(\"é\")\n").unwrap();
        let run = |plan: &exact_plan::Plan, compat: Option<&str>| -> String {
            let path = out.join("compat.json");
            match compat {
                Some(text) => std::fs::write(&path, text).unwrap(),
                None => {
                    let _ = std::fs::remove_file(&path);
                }
            }
            android_entry(&dir, &manifest, plan, &out).unwrap();
            std::fs::read_to_string(out.join("baked.rs")).unwrap()
        };

        const BOUNDED: &str =
            "const FOLD_ACCENTS: Option<::exact_painted::AccentFold> = Some(::exact_painted::fold_accents_bounded);";
        const UNLINKED: &str = "const FOLD_ACCENTS: Option<::exact_painted::AccentFold> = None;";
        assert!(run(&plain, None).contains(UNLINKED));
        assert!(run(&fold, None).contains(BOUNDED));
        assert!(run(
            &fold,
            Some(r#"{"inputs":{"androidLinked":{"uses":["format"]}}}"#)
        )
        .contains(UNLINKED));
        assert!(run(
            &plain,
            Some(r#"{"inputs":{"androidLinked":{"uses":["format","fold_accents"]}}}"#)
        )
        .contains(BOUNDED));

        // Ahead-of-use `link` without compat.json also links fold_accents.
        let ahead_manifest = Manifest {
            json: serde_json::json!({ "link": ["fold_accents"] }),
            id: "test.android.fold".into(),
            name: "Fold".into(),
            declared: true,
        };
        let _ = std::fs::remove_file(out.join("compat.json"));
        android_entry(&dir, &ahead_manifest, &plain, &out).unwrap();
        assert!(std::fs::read_to_string(out.join("baked.rs"))
            .unwrap()
            .contains(BOUNDED));

        // Android widgets pass fold_accents into widgets_jni! and link it when
        // only a widget calls foldAccents (unpaired and paired module plans).
        let widget_manifest = Manifest {
            json: serde_json::json!({
                "widgets": [{
                    "kind": "summary",
                    "component": "SummaryWidget",
                    "props": "WidgetProps",
                    "refresh": "widgetSummary",
                    "families": ["systemSmall"],
                    "title": "Summary",
                    "description": "Summary",
                    "preview": { "label": "Café" }
                }]
            }),
            id: "test.android.fold".into(),
            name: "Fold".into(),
            declared: true,
        };
        std::fs::write(
            dir.join("app.contract"),
            "shape WidgetProps\n  label: string\n\ncomponent SummaryWidget\n  props\n    label: string\n  view\n    text foldAccents(label)\n\ncomponent App\n  view\n    text \"Hi\"\n",
        )
        .unwrap();
        android_entry(&dir, &widget_manifest, &plain, &out).unwrap();
        let baked = std::fs::read_to_string(out.join("baked.rs")).unwrap();
        let widgets = std::fs::read_to_string(out.join("widgets.rs")).unwrap();
        assert!(baked.contains(BOUNDED), "{baked}");
        assert!(widgets.contains("fold_accents = true"), "{widgets}");

        // Paired TypeScript module reads the pre-written plans/<kind>.plan.
        std::fs::write(
            out.join("app.module.json"),
            r#"{"plans":{"summary":{"sha256":"0"}}}"#,
        )
        .unwrap();
        android_entry(&dir, &widget_manifest, &plain, &out).unwrap();
        let widgets = std::fs::read_to_string(out.join("widgets.rs")).unwrap();
        assert!(widgets.contains("module = true"), "{widgets}");
        assert!(widgets.contains("fold_accents = true"), "{widgets}");
        let _ = std::fs::remove_file(out.join("app.module.json"));

        // Plain widget with plain app links neither.
        std::fs::write(
            dir.join("app.contract"),
            "shape WidgetProps\n  label: string\n\ncomponent SummaryWidget\n  props\n    label: string\n  view\n    text label\n\ncomponent App\n  view\n    text \"Hi\"\n",
        )
        .unwrap();
        android_entry(&dir, &widget_manifest, &plain, &out).unwrap();
        let baked = std::fs::read_to_string(out.join("baked.rs")).unwrap();
        let widgets = std::fs::read_to_string(out.join("widgets.rs")).unwrap();
        assert!(baked.contains(UNLINKED), "{baked}");
        assert!(widgets.contains("fold_accents = false"), "{widgets}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rust_hatch_entry_emits_baked_services_for_run_and_run_with_hatches() {
        let dir =
            std::env::temp_dir().join(format!("exact-rust-hatch-entry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = Manifest {
            json: serde_json::json!({}),
            id: "test.linux.hatch".into(),
            name: "Hatch".into(),
            declared: true,
        };
        let without = serde_json::json!({ "linked": ["format"] });
        let with = serde_json::json!({ "linked": ["format", "fold_accents"] });
        let (hatches, run) = rust_hatch_entry(
            &dir,
            &manifest,
            "x86_64-unknown-linux-gnu",
            "exact_linux",
            &without,
        )
        .unwrap();
        assert!(hatches.is_empty());
        assert_eq!(
            run,
            "run::<AppData>(PLAN, COMPAT, exact_linux::Services::default())"
        );
        let (_, run) = rust_hatch_entry(
            &dir,
            &manifest,
            "x86_64-unknown-linux-gnu",
            "exact_linux_update",
            &with,
        )
        .unwrap();
        assert_eq!(
            run,
            "run::<AppData>(PLAN, COMPAT, exact_linux_update::Services::default().with_fold_accents())"
        );
        // Headless Android builds follow `androidLinked.uses` even when `linked` disagrees.
        let android_dev_without = serde_json::json!({
            "platform": "android",
            "linked": ["format", "fold_accents"],
            "androidLinked": { "uses": ["format"], "permissions": [], "extensions": [] },
        });
        let android_with = serde_json::json!({
            "platform": "android",
            "linked": ["format"],
            "androidLinked": { "uses": ["format", "fold_accents"], "permissions": [], "extensions": [] },
        });
        let (_, run) = rust_hatch_entry(
            &dir,
            &manifest,
            "aarch64-linux-android",
            "exact_linux",
            &android_dev_without,
        )
        .unwrap();
        assert_eq!(
            run,
            "run::<AppData>(PLAN, COMPAT, exact_linux::Services::default())"
        );
        let (_, run) = rust_hatch_entry(
            &dir,
            &manifest,
            "aarch64-linux-android",
            "exact_linux",
            &android_with,
        )
        .unwrap();
        assert_eq!(
            run,
            "run::<AppData>(PLAN, COMPAT, exact_linux::Services::default().with_fold_accents())"
        );

        std::fs::create_dir_all(dir.join("modules/linux")).unwrap();
        std::fs::write(
            dir.join("modules/linux/hatches.rs"),
            "pub struct ExactHatches;\n",
        )
        .unwrap();
        let (hatches, run) = rust_hatch_entry(
            &dir,
            &manifest,
            "x86_64-unknown-linux-gnu",
            "exact_linux",
            &without,
        )
        .unwrap();
        assert!(!hatches.is_empty());
        assert_eq!(
            run,
            "run_with_hatches::<AppData, hatches::ExactHatches>(PLAN, COMPAT, HatchKey::WORDS, exact_linux::Services::default())"
        );
        let (_, run) = rust_hatch_entry(
            &dir,
            &manifest,
            "x86_64-unknown-linux-gnu",
            "exact_linux_update",
            &with,
        )
        .unwrap();
        assert_eq!(
            run,
            "run_with_hatches::<AppData, hatches::ExactHatches>(PLAN, COMPAT, HatchKey::WORDS, exact_linux_update::Services::default().with_fold_accents())"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
