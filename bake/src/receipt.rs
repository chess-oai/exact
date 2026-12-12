//! The binary bake's compatibility and embedded receipt (LLP 1030 D3/D3a).
//! The Cargo build script knows its actual target and data-source grants;
//! Consumers read these bytes instead of reconstructing those facts.

use crate::compat::Compat;
use contract::Manifest;
use exact_update::{document, gpu_code_digest as code_digest, Baked, Envelope};
use serde_json::{json, value::RawValue, Value};
use std::path::{Path, PathBuf};

pub(crate) mod watch;

/// A development bake's map from plan node to Contract source (LLP 1035.002
/// D6; LLP 1012.001.000 D6), `OUT_DIR/app.plan.map.json`: beside the plan,
/// never in the product, and only when the compiled plan has the baked
/// plan's own nodes. The digest inside names the plan it
/// describes, so the driver never joins it to another. A map that cannot be
/// made is absent; it never fails a build.
fn source_map(
    trust: &str,
    app: &Path,
    out: &Path,
    plan: &exact_plan::Plan,
    plan_bytes: &[u8],
    compiled: Option<(&exact_plan::Plan, &contract::SourceMap)>,
) {
    let path = out.join("app.plan.map.json");
    let _ = std::fs::remove_file(&path);
    if trust != "development" {
        return;
    }
    let owned;
    let (compiled, map) = match compiled {
        Some(mapped) => mapped,
        None => {
            let Ok(source) = app.join("app.contract").canonicalize() else {
                return;
            };
            let Ok(mapped) = contract::compile_path_mapped(&source) else {
                return;
            };
            owned = mapped;
            (&owned.0, &owned.1)
        }
    };
    if compiled.nodes == plan.nodes {
        let _ = std::fs::write(&path, map.json(plan_bytes));
    }
}

/// Complete the compatibility document from the plan already baked by the
/// app's build script. Production sequence provenance is a signed publisher
/// receipt; an unreceipted stream requires an explicit genesis bake.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit(
    compat: &mut Compat,
    trust: &str,
    app: &Path,
    destination: (&str, &str),
    manifest: &Manifest,
    out: &Path,
    entries: &std::collections::BTreeMap<String, contract::snapshot::Entry>,
    compiled: Option<crate::compat::Compiled<'_>>,
) -> Result<(), String> {
    let (platform, target) = destination;
    crate::widgets::check_watch_sources(app, out, target, entries)?;
    for name in [
        "EXACT_UPDATE_RECEIPT",
        "EXACT_UPDATE_GENESIS",
        "EXACT_BAKE_OUTPUT",
        "EXACT_BAKE_INPUTS",
        "EXACT_BAKE_ANALYSIS",
        "EXACT_BAKE_SNAPSHOT",
        "EXACT_RUST_BUNDLE",
        "EXACT_GPU_PRODUCT",
        "EXACT_GPU_MODULES",
        "EXACT_GPU_DEVELOPMENT",
        "EXACT_GPU_WEB_PRODUCTS",
    ] {
        crate::cargo_line!("cargo:rerun-if-env-changed={name}");
    }
    let mut plan_bytes = std::fs::read(out.join("app.plan")).map_err(|e| {
        format!("the app bake must write OUT_DIR/app.plan before compatibility_id: {e}")
    })?;
    let mut plan = exact_plan::Plan::decode(&plan_bytes)
        .map_err(|e| format!("the baked plan is invalid: {e}"))?;
    if plan.app_id.is_empty() {
        plan.app_id.clone_from(&manifest.id);
        plan_bytes = plan.encode();
        std::fs::write(out.join("app.plan"), &plan_bytes).map_err(|e| e.to_string())?;
    } else if plan.app_id != manifest.id {
        return Err(format!(
            "the baked plan names app {}, but app.json names {}",
            plan.app_id, manifest.id
        ));
    }
    let mapped = compiled
        .as_ref()
        .and_then(|s| s.map.map(|map| (s.plan, map)));
    source_map(trust, app, out, &plan, &plan_bytes, mapped);
    let plan_card = json!({"sha256": hash(&plan_bytes), "bytes": plan_bytes.len()});
    let (mut assets, thinned) = asset_cards(app, out, manifest, platform)?;
    // A binary whose roster holds one texture family has a renderer that
    // chooses among what its bundle holds; an older one falls back to files
    // a thinned update leaves out. So thinning is a new cohort, and an update
    // is thinned only for a cohort that says it was (`scripts/push.mjs`).
    if let Some(family) = thinned {
        compat.inputs["textureFamily"] = Value::String(family);
        compat.id = crate::compat::compatibility_digest(&compat.inputs);
    }
    let pictures = asset_islands(app, &assets);
    let typescript = compat.embedded["typescript"] == true;
    let (widget_assets, plans) = crate::widgets::emit(
        out,
        matches!(platform, "ios" | "macos" | "android" | "linux") && typescript,
        entries,
    )?;
    assets.extend(widget_assets);
    let rust_assets = if let Some(directory) = std::env::var_os("EXACT_RUST_BUNDLE") {
        stage_rust_bundle(
            Path::new(&directory),
            out,
            &plan_bytes,
            &compat.inputs,
            target,
        )?
    } else {
        // OUT_DIR survives incremental builds; a prior supplied pair must not
        // become part of a later build that deliberately supplies none.
        let stale = out.join("rust");
        if stale.exists() {
            std::fs::remove_dir_all(stale).map_err(|e| e.to_string())?;
        }
        Vec::new()
    };
    assets.extend(rust_assets);
    assets.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let mut graph = artifact_graph(&plan, &compat.inputs, &assets, pictures, target)?;
    let required = crate::link::apple_requirement(
        app,
        &plan,
        entries.values().map(|entry| &entry.plan),
        &compat.inputs,
        manifest,
        compat.host_work,
    )?;
    if let Some(required) = required {
        graph["artifacts"][0]["requires"]["appleUses"] = required;
    }
    apply_android_permissions(&mut graph, app, &plan, &compat.inputs, true)?;
    // What the binary links for its plan and, on Apple, its entries' plans,
    // as `link::name_into` decides it.
    let entry_plans = crate::compat::entry_plans(platform, entries);
    let uses =
        crate::link::production_uses(app, &plan, entry_plans, &compat.inputs, compat.host_work);
    graph["uses"] = json!(uses.iter().map(|c| c.name()).collect::<Vec<_>>());
    if matches!(platform, "ios" | "macos") {
        let mut icons = apple_icons(&plan)?;
        for entry in entries.values() {
            icons.extend(apple_icons(&entry.plan)?);
        }
        icons.sort_by_key(|i| i["svg"].as_str().unwrap_or("").to_owned());
        icons.dedup();
        graph["appleIcons"] = json!(icons);
    }
    for (kind, entry) in entries {
        let entry_graph = artifact_graph(&entry.plan, &compat.inputs, &[], false, target)?;
        let Some(card) = graph["artifacts"].as_array_mut().and_then(|cards| {
            cards
                .iter_mut()
                .find(|card| card["name"] == format!("plans/{kind}.plan"))
        }) else {
            continue;
        };
        for key in [
            "appleRasterIcons",
            "iconFillRules",
            "atomFace",
            "viewportFullscreen",
            "eventRecordFields",
            "compositionEvents",
            "dropAcceptEndings",
            "unbakedSourceFallbacks",
            "listedInput",
            "forgetState",
            "fieldControlSize",
            "documentScrollBy",
            "svgShapeFocus",
            "dialogCancelPreventDefault",
            "plainAtoms",
        ] {
            let value = &entry_graph["artifacts"][0]["requires"][key];
            if !value.is_null() {
                card["requires"][key] = value.clone();
            }
        }
        if platform == "android"
            && crate::compat::is_android_widget(entry)
            && entry_graph["artifacts"][0]["requires"]["androidUses"]
                .as_array()
                .is_some_and(|uses| uses.iter().any(|u| u == "fold_accents"))
        {
            card["requires"]["androidUses"] = json!(["fold_accents"]);
        }
    }
    // Handwritten Rust and TypeScript builds reach the receipt without the generated host's scan.
    let contract_sources = match compiled {
        Some(compiled) => compiled.contract_sources,
        None => {
            // A handwritten build can supply app.plan without an app.contract.
            let main = app.join("app.contract");
            let present = main
                .try_exists()
                .map_err(|e| format!("{}: {e}", main.display()))?;
            crate::host::watch_app(
                app,
                manifest,
                present.then_some(main.as_path()),
                false,
                |_| (),
            )?
            .0
        }
    };
    graph["contractSources"] = json!(contract_sources.app);
    if !contract_sources.app_names.is_empty() {
        graph["contractSourceNames"] = json!(contract_sources.app_names);
    }
    if !contract_sources.watch.is_empty() {
        graph["watchContractSources"] = json!(contract_sources.watch);
    }
    if !contract_sources.watch_names.is_empty() {
        graph["watchContractSourceNames"] = json!(contract_sources.watch_names);
    }
    std::fs::write(out.join("artifacts.json"), graph.to_string()).map_err(|e| e.to_string())?;
    compat.target = target.into();
    compat.embedded = json!({"seq":0,"plan":plan_card,"assets":assets,"entryDigest":null,
        "genesis":true,"trust":trust,
        "version":compat.embedded["version"],"buildNumber":compat.embedded["buildNumber"]});
    if typescript {
        compat.embedded["typescript"] = json!(true);
    }
    if platform == "linux" {
        compat.embedded["displayName"] = json!(manifest.name);
        if let Some(window) = manifest.json.pointer("/host/linux/window") {
            compat.embedded["window"] = window.clone();
        }
    }
    if plans.as_object().is_some_and(|p| !p.is_empty()) {
        compat.embedded["plans"] = plans;
    }
    // The GPU product is built (and on Apple, signed) before the host. Its
    // exact bytes belong to this app/cohort; a sibling filename is not identity.
    if platform != "web" {
        let mut declared = Declared::new();
        let product = std::env::var_os("EXACT_GPU_PRODUCT")
            .map(|path| gpu_product(Path::new(&path), &mut declared))
            .transpose()?;
        let development = std::env::var("EXACT_GPU_DEVELOPMENT").ok();
        if let Some(card) = gpu_card(&manifest.id, &compat.id, trust, development, product) {
            compat.embedded["gpu"] = card;
        }
        // One card per module (LLP 1009 D6), the same shape as the primary's
        // product card: a module always binds its signed digest.
        if let Ok(modules) = std::env::var("EXACT_GPU_MODULES") {
            let products: serde_json::Map<String, Value> =
                serde_json::from_str(&modules).map_err(|e| format!("EXACT_GPU_MODULES: {e}"))?;
            let mut cards = serde_json::Map::new();
            for (name, path) in products {
                let path = path.as_str().ok_or("EXACT_GPU_MODULES: a product path")?;
                let product = Some(gpu_product(Path::new(path), &mut declared)?);
                if let Some(card) = gpu_card(&manifest.id, &compat.id, trust, None, product) {
                    cards.insert(name, card);
                }
            }
            compat.embedded["gpuModules"] = Value::Object(cards);
        }
        surface_arguments(&plan, &declared)?;
    } else if let Ok(products) = std::env::var("EXACT_GPU_WEB_PRODUCTS") {
        // The web binds no GPU digest (its wasm and its files are one build),
        // but its GPU products compile before this bake too.
        let paths: Vec<PathBuf> =
            serde_json::from_str(&products).map_err(|e| format!("EXACT_GPU_WEB_PRODUCTS: {e}"))?;
        let mut declared = Declared::new();
        for path in paths {
            crate::cargo_line!("cargo:rerun-if-changed={}", path.display());
            let bytes =
                std::fs::read(&path).map_err(|e| format!("GPU product {}: {e}", path.display()))?;
            declare(&path, &bytes, &mut declared)?;
        }
        surface_arguments(&plan, &declared)?;
    }
    // A binary without an updater has no stream or rollback floor.
    // Native L=A artifacts still require authenticated sequence provenance.
    if compat.inputs["store"]["L"] != "0" {
        let trust = compat.inputs["trust"].as_str().unwrap_or(trust);
        match exact_update_trust::check_production_inputs(
            Some(std::ffi::OsStr::new(trust)),
            std::env::var_os("EXACT_BAKE_ANALYSIS").as_deref(),
            std::env::var_os("EXACT_UPDATE_RECEIPT").as_deref(),
            std::env::var_os("EXACT_UPDATE_GENESIS").as_deref(),
        )? {
            exact_update_trust::ProductionInput::Development
            | exact_update_trust::ProductionInput::Genesis => {}
            exact_update_trust::ProductionInput::Analysis => {
                // Classification compiles the real target before publication has a
                // sequence. This artifact cannot launch: Baked requires a u64 seq.
                // Only a later authenticated receipt bake may produce a release.
                compat.embedded["analysis"] = json!(true);
                compat.embedded["seq"] = Value::Null;
                compat.embedded["genesis"] = json!(false);
            }
            exact_update_trust::ProductionInput::Receipt(path) => {
                crate::cargo_line!("cargo:rerun-if-changed={}", path.display());
                let raw = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                apply_release(compat, &raw, &plan_bytes)?;
            }
        }
    }
    if let Some(destination) = std::env::var_os("EXACT_BAKE_OUTPUT") {
        let destination = PathBuf::from(destination);
        std::fs::create_dir_all(&destination)
            .map_err(|e| format!("{}: {e}", destination.display()))?;
        let stem = format!("{platform}-{target}");
        crate::widgets::copy(out, &destination.join(format!("{stem}.entries")), &assets)?;
        // Never watched: the builder rewrites these from OUT_DIR after every
        // Cargo run, so a watch here would rerun this bake on every next build.
        std::fs::write(destination.join(format!("{stem}.json")), compat.to_json())
            .map_err(|e| e.to_string())?;
        std::fs::write(destination.join(format!("{stem}.plan")), &plan_bytes)
            .map_err(|e| e.to_string())?;
        std::fs::write(
            destination.join(format!("{stem}.artifacts.json")),
            graph.to_string(),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The GPU module's baked identity. `trust` is the build's resolved trust
/// (unset is development, as `embedded.trust` records it), never the cohort
/// input: a no-delivery (store L=0) cohort omits trust.
/// gpu-dev authenticates the independently completed module receipt at load;
/// production always embeds the exact GPU digest.
fn gpu_card(
    app: &str,
    cohort: &str,
    trust: &str,
    development: Option<String>,
    product: Option<(String, String)>,
) -> Option<Value> {
    match (development.filter(|_| trust == "development"), product) {
        (Some(name), _) => Some(json!({"app":app,"cohort":cohort,
            "name":name,"trust":"development","receipt":true})),
        (None, Some((name, sha256))) => Some(json!({"name":name,"sha256":sha256,
            "app":app,"cohort":cohort,"trust":trust})),
        (None, None) => None,
    }
}

// The same directory-owned gate used by copying, including direct Cargo
// bakes. This tooling process does not link Unix filesystem code into a wasm
// consumer of `contract`; its Cargo cache is distinct from the calling build.
// A native platform's roster leaves out the texture families its devices do
// not read (`scripts/texture-families.mjs`), and its bundle holds the roster;
// the family it kept, when it left any file out.
pub(crate) fn asset_cards(
    app: &Path,
    out: &Path,
    manifest: &Manifest,
    platform: &str,
) -> Result<(Vec<Value>, Option<String>), String> {
    let gate = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/filesystem.mjs");
    crate::cargo_line!("cargo:rerun-if-changed={}", gate.display());
    crate::cargo_line!(
        "cargo:rerun-if-changed={}",
        gate.with_file_name("texture-families.mjs").display()
    );
    let code = r#"
        import {readFileSync} from 'node:fs';
        import {pathToFileURL} from 'node:url';
        import {resolve} from 'node:path';
        import {createHash} from 'node:crypto';
        const {filesystem} = await import(pathToFileURL(process.argv[1]));
        const {shaderFiles,shaderRoots,shaderPreludeFiles} = await import(pathToFileURL(resolve(process.argv[1],'../app.mjs')));
        const {bundledFamily,unbundledTextures} = await import(pathToFileURL(resolve(process.argv[1],'../texture-families.mjs')));
        const app={dir:process.argv[2],manifest:JSON.parse(readFileSync(0,'utf8'))};
        let cards=[];
        for (const [source,prefix] of [['assets','assets'],['deck','deck']]) {
            const tree=filesystem({op:'inventory',root:resolve(process.argv[2],source),optionalRoot:true});
            for (const [name,card] of Object.entries(tree??{})) cards.push({name:`${prefix}/${name}`,...card});
        }
        const held=bundledFamily(process.argv[3]), unbundled=unbundledTextures(cards.map(c=>c.name),held);
        cards=cards.filter(c=>!unbundled.has(c.name));
        for (const [name,bytes] of shaderFiles(app)) cards.push({name:`shaders/${name}`,sha256:createHash('sha256').update(bytes).digest('hex'),bytes:bytes.length});
        process.stdout.write(JSON.stringify({cards:cards.sort((a,b)=>a.name<b.name?-1:a.name>b.name?1:0),roots:[...shaderRoots(app),...shaderPreludeFiles(app)],
            family:unbundled.size?held:null}));
    "#;
    let manifest_json = crate::shader_manifest_json(manifest);
    let mut command = crate::bun();
    command
        .args(["--input-type=module", "-e", code])
        .arg(gate)
        .arg(app)
        .arg(platform);
    let output = crate::bun_output_with_stdin(&mut command, manifest_json.as_bytes())
        .map_err(|e| format!("bake asset gate: {}", crate::bun_error(e)))?;
    if !output.status.success() {
        return Err(format!(
            "bake asset gate: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let inventory: Value =
        serde_json::from_slice(&output.stdout).map_err(|e| format!("bake asset inventory: {e}"))?;
    let cards = inventory["cards"]
        .as_array()
        .ok_or("missing bake cards")?
        .clone();
    // Every client must stage these as distinct files, APFS included; the
    // publisher and every client parse refuse the same names.
    exact_update::check_asset_names(cards.iter().filter_map(|c| c["name"].as_str()))
        .map_err(|e| format!("bake asset gate: {e}"))?;
    let outputs = watch::bake_outputs(out);
    crate::cargo_line!("cargo:rerun-if-env-changed=EXACT_ASSET_ROOTS");
    let declared = std::env::var("EXACT_ASSET_ROOTS").ok();
    let roots = ["assets", "deck"]
        .into_iter()
        .filter_map(|root| watch::asset_tree(app, root, &outputs, declared.as_deref()))
        .chain(
            inventory["roots"]
                .as_array()
                .ok_or("missing shader roots")?
                .iter()
                .filter_map(|v| {
                    watch::shader_tree(
                        Path::new(v.as_str().unwrap()),
                        &outputs,
                        declared.as_deref(),
                    )
                }),
        );
    let paths = roots.collect::<std::collections::BTreeSet<_>>();
    for path in paths {
        crate::cargo_line!("cargo:rerun-if-changed={}", path.display());
    }
    let family = inventory["family"].as_str().map(str::to_owned);
    Ok((cards, family))
}

/// Whether an asset of `cards` is an SVG whose picture can show an island
/// (`exact_svg_file::Loaded::islands`): the host draws an SVG image's masks
/// and filters through the island module, as it draws an `svg`'s. Each file
/// is sniffed as the host's loader sniffs it, so the name decides nothing.
fn asset_islands(app: &Path, cards: &[Value]) -> bool {
    use std::io::Read;
    cards
        .iter()
        .filter_map(|card| card["name"].as_str())
        .any(|name| {
            let path = app.join(name);
            let mut prefix = Vec::new();
            std::fs::File::open(&path)
                .and_then(|file| file.take(4096).read_to_end(&mut prefix))
                .is_ok_and(|_| exact_svg_file::sniff(&prefix))
                && std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| exact_svg_file::load(&text).ok())
                    .is_some_and(|picture| picture.islands())
        })
}

// Supply bytes, never just signed names. A binary's entry-zero asset roster is
// used by the updater to decide Current, so claiming absent Rust files would
// prevent their download and leave the embedded implementation answering them.
fn stage_rust_bundle(
    directory: &Path,
    out: &Path,
    plan: &[u8],
    inputs: &Value,
    target: &str,
) -> Result<Vec<Value>, String> {
    let mode = inputs["rustMode"]
        .as_str()
        .ok_or("Rust bundle requires a baked executor policy")?;
    let (executor, module_target, filename) = match mode {
        "wasm" | "browser" => ("wasm", "wasm32-unknown-unknown", "app.module.wasm"),
        "tiered" if !target.contains("-apple-ios") && !target.starts_with("wasm") => {
            ("tiered", target, "app.module.bin")
        }
        "native" if !target.contains("-apple-ios") && !target.starts_with("wasm") => {
            let name = if target.contains("-apple-darwin") {
                "app.module.dylib"
            } else if target.contains("-windows-") {
                "app.module.dll"
            } else {
                "app.module.so"
            };
            ("native", target, name)
        }
        _ => return Err("supplied Rust bundle is disabled by this host's executor policy".into()),
    };
    if !std::fs::symlink_metadata(directory)
        .map_err(|e| e.to_string())?
        .file_type()
        .is_dir()
    {
        return Err("Rust bundle must be an ordinary directory, not a symlink".into());
    }
    let receipt_path = directory.join("app.module.json");
    let module_path = directory.join(filename);
    for path in [&receipt_path, &module_path] {
        crate::cargo_line!("cargo:rerun-if-changed={}", path.display());
    }
    let receipt = read_rust_artifact(&receipt_path, 1 << 20)?;
    let module = read_rust_artifact(&module_path, 32 << 20)?;
    let meta: Value =
        serde_json::from_slice(&receipt).map_err(|e| format!("Rust bundle receipt: {e}"))?;
    if meta["version"].as_u64() != Some(1)
        || meta["kind"] != "rust"
        || meta["abi"].as_u64() != Some(crate::compat::RUST_ABI.into())
    {
        return Err("Rust bundle has an unsupported receipt or ABI".into());
    }
    let expected_app = inputs["app"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Rust bundle needs an admitted app identity")?;
    let expected_grants = inputs["rustGrants"]
        .as_str()
        .ok_or("Rust bundle needs its baked source grants")?;
    let ceiling = inputs["grantCeiling"]
        .as_str()
        .ok_or("Rust bundle needs the baked grant ceiling")?;
    let admitted: Vec<_> = ceiling
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if expected_grants
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .any(|line| !admitted.contains(&line))
    {
        return Err("Rust source grants exceed the app ceiling".into());
    }
    if meta["appId"].as_str() != Some(expected_app)
        || meta["grants"].as_str().map(str::trim) != Some(expected_grants.trim())
        || meta["executor"].as_str() != Some(executor)
        || meta["target"].as_str() != Some(module_target)
    {
        return Err("Rust bundle changes the baked app, grants, executor or target".into());
    }
    for (field, name, bytes) in [
        ("plan", "app.plan", plan),
        ("module", filename, module.as_slice()),
    ] {
        let card = &meta[field];
        if card["file"].as_str() != Some(name)
            || card["bytes"].as_u64() != Some(bytes.len() as u64)
            || card["sha256"].as_str() != Some(hash(bytes).as_str())
        {
            return Err(format!(
                "Rust bundle {field} does not match its exact baked bytes"
            ));
        }
    }
    if executor == "wasm" && !module.starts_with(b"\0asm\x01\0\0\0") {
        return Err("Rust bundle module is not wasm version 1".into());
    }
    let destination = out.join("rust");
    if destination.exists() {
        std::fs::remove_dir_all(&destination).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(&destination).map_err(|e| e.to_string())?;
    let mut cards = Vec::new();
    for (name, bytes) in [
        ("app.module.json", receipt.as_slice()),
        (filename, module.as_slice()),
    ] {
        std::fs::write(destination.join(name), bytes).map_err(|e| e.to_string())?;
        cards.push(json!({"name":format!("rust/{name}"),"sha256":hash(bytes),"bytes":bytes.len()}));
    }
    Ok(cards)
}

fn read_rust_artifact(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let metadata =
        std::fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !metadata.file_type().is_file() || metadata.len() > limit as u64 {
        return Err(format!(
            "{} must be an ordinary bounded Rust artifact",
            path.display()
        ));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("Rust bundle artifact exceeds its byte limit".into());
    }
    Ok(bytes)
}

const MAX_SHAPE_DEPTH: usize = 128;

// Shapes use semantic names and field order, never plan-local row numbers.
// The same source signature survives unrelated declarations being inserted.
fn shape(plan: &exact_plan::Plan, ty: exact_plan::TypesId, depth: usize) -> Result<Value, String> {
    use exact_plan::TypeKind;
    if depth > MAX_SHAPE_DEPTH {
        return Err("artifact source shape exceeds 128 levels".into());
    }
    let row = plan.type_(ty);
    Ok(match row.kind {
        TypeKind::Option | TypeKind::List => {
            json!({"kind":format!("{:?}", row.kind),"item":shape(plan, row.elem.ok_or("container type has no item")?, depth + 1)?})
        }
        TypeKind::Record => {
            let fields = row.fields.iter().map(|id| {
                let field = plan.field(id);
                Ok(json!({"name":plan.str(field.name),"type":shape(plan, field.ty, depth + 1)?}))
            }).collect::<Result<Vec<Value>, String>>()?;
            json!({"kind":"Record","fields":fields})
        }
        // An enum is a string row whose field names are its members. An
        // installed source may answer only those, so a changed vocabulary is
        // a different shape; the members are sorted, as their order means
        // nothing. A receipt from before this recorded a bare "String" for
        // an enum, which differs from this, so it is refused, not trusted.
        TypeKind::String if !row.fields.is_empty() => {
            let mut members: Vec<&str> = row
                .fields
                .iter()
                .map(|id| plan.str(plan.field(id).name))
                .collect();
            members.sort_unstable();
            json!({"kind":"String","members":members})
        }
        _ => json!(format!("{:?}", row.kind)),
    })
}

/// The answer of `@exact/push`'s declared `pushSubscription`, when the plan
/// uses the package: the shape the binary answers it in (LLP 1133.004 §9 P3).
pub(crate) fn push_subscription_shape(plan: &exact_plan::Plan) -> Result<Option<Value>, String> {
    let declared = (plan.modules.iter()).find(|row| {
        plan.str(row.package) == "@exact/push" && plan.str(row.declared) == "pushSubscription"
    });
    declared
        .map(|row| shape(plan, plan.source(row.source).ty, 0))
        .transpose()
}

/// Files that need raster renditions in an Apple asset catalog. Template
/// paths and SF Symbols keep their vector presentation.
pub(crate) fn apple_icons(plan: &exact_plan::Plan) -> Result<Vec<Value>, String> {
    let mut icons = std::collections::BTreeMap::new();
    crate::icon_rules::visit(plan, |icon| {
        if let Some(svg) = icon.apple_asset() {
            icons.insert(svg.to_owned(), json!({"svg":svg,"viewBox":icon.view_box}));
        }
    })?;
    Ok(icons.into_values().collect())
}

/// Decode a plan for `exact-bake graph`: the main app plan, the live watch
/// plan, or a widget/Live Activity snapshot entry declared in `manifest`.
fn decode_graph_plan(
    plan_bytes: &[u8],
    manifest: &contract::Manifest,
    entry: Option<&str>,
) -> Result<exact_plan::Plan, String> {
    if let Some(name) = entry {
        if name.is_empty() {
            return exact_plan::Plan::decode(plan_bytes).map_err(|e| format!("the plan: {e}"));
        }
        if name == "watch" && manifest.watch()?.is_some() {
            return exact_plan::Plan::decode(plan_bytes).map_err(|e| format!("the plan: {e}"));
        }
        let declared = manifest.widgets()?.iter().any(|w| w.kind == name)
            || manifest.live_activities()?.iter().any(|a| a.kind == name);
        if !declared {
            return Err(format!("unknown entry `{name}` in app.json"));
        }
        return exact_plan::Plan::decode_snapshot(plan_bytes, name)
            .map_err(|e| format!("the plan: {e}"));
    }
    match exact_plan::Plan::decode(plan_bytes) {
        Ok(plan) => Ok(plan),
        Err(exact_plan::PlanError::WrongEntry) => {
            for kind in manifest
                .widgets()?
                .into_iter()
                .map(|w| w.kind)
                .chain(manifest.live_activities()?.into_iter().map(|a| a.kind))
            {
                if let Ok(plan) = exact_plan::Plan::decode_snapshot(plan_bytes, &kind) {
                    return Ok(plan);
                }
            }
            Err(format!("the plan: {:?}", exact_plan::PlanError::WrongEntry))
        }
        Err(e) => Err(format!("the plan: {e}")),
    }
}

/// The plan's requirement graph against a cohort's compatibility inputs
/// (`exact-bake graph`): what a publisher that starts from a signed stream
/// head, not a native bake, checks a new plan against.
pub fn plan_graph(
    plan_bytes: &[u8],
    inputs: &Value,
    target: &str,
    app: &Path,
) -> Result<Value, String> {
    plan_graph_entry(plan_bytes, inputs, target, app, None)
}

/// Like [`plan_graph`], validating that `plan_bytes` belongs to `entry` when
/// named (a declared widget, Live Activity, or watch entry; `""` for the main
/// app plan).
pub fn plan_graph_entry(
    plan_bytes: &[u8],
    inputs: &Value,
    target: &str,
    app: &Path,
    entry: Option<&str>,
) -> Result<Value, String> {
    let manifest = contract::Manifest::read(app)?;
    let plan = decode_graph_plan(plan_bytes, &manifest, entry)?;
    let p = inputs["platform"].as_str();
    let check_platform = if target.contains("android") {
        Some("android")
    } else {
        p.filter(|s| !s.is_empty()).or_else(|| {
            if target.contains("darwin") || target.contains("macos") {
                Some("macos")
            } else if target.contains("tvos") {
                Some("tvos")
            } else if target.contains("watchos") {
                Some("watchos")
            } else if target.contains("ios") {
                Some("ios")
            } else if target.contains("windows") {
                Some("windows")
            } else if target.contains("linux") {
                Some("linux")
            } else {
                None
            }
        })
    };
    if let Some(c) = [p, Some("android")][usize::from(target.contains("android"))] {
        crate::colors::check_plan(app, &plan, c)?;
    }
    if let Some(c) = check_platform {
        crate::compat::check_control_size(app, c, [&plan])?;
        crate::compat::refuse_unrun_commands([&plan], c, target)?;
    }
    crate::web_only::check(app, p, target, [&plan])?;
    let mut inputs = inputs.clone();
    if !target.contains("watchos") {
        crate::icon_rules::raster_inputs(app, &mut inputs, [&plan])?;
    }
    let mut graph = artifact_graph(&plan, &inputs, &[], false, target)?;
    if !plan.snapshot_entry.is_empty() {
        graph["entry"] = json!(plan.snapshot_entry);
    }
    let node = &mut graph["artifacts"][0];
    node["sha256"] = json!(hash(plan_bytes));
    node["bytes"] = json!(plan_bytes.len());
    // The plan's own format and kernel schema, not the cohort's: this tool
    // decoded it, so it carries this format, and a cohort built for another
    // is then refused by the comparison of requirements, not given a plan
    // its binary cannot read.
    let requires = &mut node["requires"];
    requires["formatVersion"] = json!(exact_plan::FORMAT_VERSION);
    requires["formatDigest"] = json!(format!("{:016x}", exact_plan::FORMAT_DIGEST));
    requires["kernelSchema"] = json!(format!("{:016x}", plan.kernel_schema_digest));
    requires["commands"] = json!(crate::compat::commands_digest());
    if let Some(platform) = inputs["platform"].as_str() {
        requires["faces"] = crate::compat::faces_of(&plan, platform, target).unwrap_or(Value::Null);
    }
    // What it needs the cohort to link, from the manifest and the grants
    // `inputs` name as a bake composes it. A plan pushed alone brings no Rust
    // source (that is native code, a binary change), so no declared host work.
    if let Some(required) =
        crate::link::apple_requirement(app, &plan, std::iter::empty(), &inputs, &manifest, false)?
    {
        requires["appleUses"] = required;
    }
    apply_android_permissions(&mut graph, app, &plan, &inputs, false)?;
    Ok(graph)
}

/// Record the Android permissions `plan` requires beyond `grantCeiling` —
/// module-name-derived permissions, bound Android packages' `manifest.permissions`
/// and `app.json` `host.android.permissions` — on `app.plan` so publication
/// checks them against `androidLinked.permissions` even without a module receipt
/// (LLP 1030.006 D4a, LLP 1133.030 D9).
fn apply_android_permissions(
    graph: &mut Value,
    app: &Path,
    plan: &exact_plan::Plan,
    inputs: &Value,
    watch: bool,
) -> Result<(), String> {
    if !inputs.get("androidLinked").is_some_and(|v| !v.is_null()) {
        return Ok(());
    }
    let (permissions, files) =
        contract::native::android_required_permissions(app, plan, inputs["grantCeiling"].as_str())?;
    if watch {
        for path in [app.join("package.json")]
            .into_iter()
            .filter(|p| p.exists())
            .chain(files)
        {
            crate::cargo_line!("cargo:rerun-if-changed={}", path.display());
        }
    }
    graph["artifacts"][0]["requires"]["androidPermissions"] = json!(permissions);
    Ok(())
}

/// Sources answered by the runner rather than an app data module: their fields
/// are bound to the installed binary.
fn is_reserved_source(name: &str) -> bool {
    exact_plan::runner_owned_source(name) || exact_runner::native_geometry::is_geometry(name)
}

/// Sources answered by native code in the installed binary (runner-owned
/// reserved sources and native package extensions), which a paired TypeScript
/// or Rust logic module cannot replace.
fn is_binary_source(plan: &exact_plan::Plan, name: &str) -> bool {
    is_reserved_source(name) || plan.module_named(name).is_some()
}

fn compatible_container(a: &Value, b: &Value) -> bool {
    match (
        a.get("kind").and_then(Value::as_str),
        b.get("kind").and_then(Value::as_str),
    ) {
        (Some("Record"), Some("Record")) => true,
        (Some(k1 @ ("Option" | "List")), Some(k2)) if k1 == k2 => matches!(
            (a.get("item"), b.get("item")),
            (Some(ai), Some(bi)) if ai == bi || compatible_container(ai, bi)
        ),
        _ => false,
    }
}

/// Union `extra` into `base` for reserved sources that allow multiple readers
/// with distinct shapes. Identical fields deduplicate, compatible nested
/// containers merge recursively, and conflicting types for the same field name
/// are both kept so the classifier refuses a binary that satisfies only one.
fn merge_reserved_shape(base: &mut Value, extra: &Value, depth: usize) -> Result<(), String> {
    if depth > MAX_SHAPE_DEPTH {
        return Err("artifact source shape exceeds 128 levels".into());
    }
    if base == extra {
        return Ok(());
    }
    match (
        base.get("kind").and_then(Value::as_str),
        extra.get("kind").and_then(Value::as_str),
    ) {
        (Some("Record"), Some("Record")) => {
            let Some(base_fields) = base.get_mut("fields").and_then(Value::as_array_mut) else {
                return Ok(());
            };
            let Some(extra_fields) = extra.get("fields").and_then(Value::as_array) else {
                return Ok(());
            };
            for field in extra_fields {
                let Some(name) = field.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let extra_ty = &field["type"];
                if base_fields.iter().any(|f| {
                    f.get("name").and_then(Value::as_str) == Some(name) && &f["type"] == extra_ty
                }) {
                    continue;
                }
                if let Some(existing) = base_fields.iter_mut().find(|f| {
                    f.get("name").and_then(Value::as_str) == Some(name)
                        && compatible_container(&f["type"], extra_ty)
                }) {
                    merge_reserved_shape(&mut existing["type"], extra_ty, depth + 1)?;
                } else {
                    base_fields.push(field.clone());
                }
            }
            Ok(())
        }
        (Some(a @ ("Option" | "List")), Some(b)) if a == b => {
            if let (Some(base_item), Some(extra_item)) = (base.get_mut("item"), extra.get("item")) {
                merge_reserved_shape(base_item, extra_item, depth + 1)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// The name `plan` ships under, for a refusal with no source file to name: `app.plan`, or an
/// entry's `plans/<kind>.plan` (`contract::snapshot::entry_files`).
fn artifact_name(plan: &exact_plan::Plan) -> String {
    match plan.snapshot_entry.as_str() {
        "" => "app.plan".into(),
        kind => format!("plans/{kind}.plan"),
    }
}

/// `pictures`: whether an SVG image the app bundles can show an island
/// (`asset_islands`).
fn artifact_graph(
    plan: &exact_plan::Plan,
    inputs: &Value,
    assets: &[Value],
    pictures: bool,
    target: &str,
) -> Result<Value, String> {
    let mut sources = serde_json::Map::new();
    for row in &plan.sources {
        let params = row
            .params
            .iter()
            .map(|id| shape(plan, plan.source_param(id).ty, 0))
            .collect::<Result<Vec<_>, _>>()?;
        sources.insert(
            plan.str(row.name).into(),
            json!({"params":params,"result":shape(plan, row.ty, 0)?}),
        );
    }
    // `plan.sources` keeps only the first reader's shape for runner-owned
    // sources. Merge every reserved resource reader so requirements cover all
    // fields the plan can ask the installed binary to fill.
    for row in &plan.resources {
        let name = plan.str(row.source);
        if !is_reserved_source(name) {
            continue;
        }
        let result_ty = if row.each.len != 0 {
            plan.type_(row.ty)
                .elem
                .ok_or("list resource type has no element")?
        } else {
            row.ty
        };
        let extra = shape(plan, result_ty, 0)?;
        if let Some(entry) = sources.get_mut(name) {
            merge_reserved_shape(&mut entry["result"], &extra, 0)?;
        }
    }
    let replaceable_sources: Vec<&str> = sources
        .keys()
        .map(String::as_str)
        .filter(|name| !is_binary_source(plan, name))
        .collect();
    // Every surface row includes deferred templates and branches. This is
    // prior plan demand, not a claim to enumerate the native module's exports.
    let mut calls = serde_json::Map::new();
    for row in &plan.surfaces {
        let name = plan.str(row.name);
        let arities = calls.entry(name).or_insert_with(|| json!([]));
        let arity = json!(row.args.len);
        let values = arities
            .as_array_mut()
            .ok_or("surface arities are not an array")?;
        if !values.contains(&arity) {
            values.push(arity);
            values.sort_by_key(|v| v.as_u64());
        }
    }
    let mut requires = serde_json::Map::new();
    let apple =
        matches!(inputs["platform"].as_str(), Some("ios" | "macos")) && !target.contains("watchos");
    let icons = if apple {
        apple_icons(plan)?
    } else {
        Vec::new()
    };
    if !icons.is_empty() {
        let roster = icons
            .iter()
            .map(|icon| {
                let svg = icon["svg"].as_str().expect("icon source");
                (svg.to_owned(), inputs["appleRasterIcons"][svg].clone())
            })
            .collect::<serde_json::Map<_, _>>();
        requires.insert("appleRasterIcons".into(), json!(roster));
    }

    requires.insert("surfaceCalls".into(), Value::Object(calls.clone()));
    for key in ["app", "kernelSchema", "formatVersion", "formatDigest"] {
        requires.insert(key.into(), inputs[key].clone());
    }
    requires.insert(
        "commands".into(),
        inputs
            .get("commands")
            .cloned()
            .unwrap_or_else(|| json!(crate::compat::commands_digest())),
    );
    if crate::icon_rules::even_odd(plan)? {
        requires.insert("iconFillRules".into(), json!(["evenodd"]));
    }
    if crate::atom_faces::binds(plan) {
        requires.insert(
            "atomFace".into(),
            json!(exact_runner::decorations::ATOM_FACE_FIELDS),
        );
    }
    if exact_runner::viewport::plan_reads_fullscreen(plan) {
        requires.insert("viewportFullscreen".into(), json!(true));
    }
    if plan.needs_extended_event_records() {
        requires.insert("eventRecordFields".into(), json!(true));
    }
    if binds_composition(plan) {
        requires.insert("compositionEvents".into(), json!(true));
    }
    if exact_runner::uses::forgets_state(plan) {
        requires.insert("forgetState".into(), json!(true));
    }
    let platform = inputs["platform"].as_str().unwrap_or("");
    if (platform != "web" || target.contains("android"))
        && exact_runner::uses::field_uses_control_size(plan)
    {
        requires.insert("fieldControlSize".into(), json!(true));
    }
    if matches!(platform, "ios" | "macos" | "tvos" | "apple")
        && !target.contains("android")
        && !target.contains("watchos")
        && exact_runner::uses::runs_document_scroll_by(plan)
    {
        requires.insert("documentScrollBy".into(), json!(true));
    }
    if (platform != "web" || target.contains("android"))
        && !target.contains("watchos")
        && exact_runner::uses::svg_element_uses_focus(plan)
    {
        requires.insert("svgShapeFocus".into(), json!(true));
    }
    if matches!(platform, "ios" | "macos" | "tvos" | "apple")
        && !target.contains("android")
        && !target.contains("watchos")
        && exact_runner::uses::dialog_cancel_prevents_default(plan)
    {
        requires.insert("dialogCancelPreventDefault".into(), json!(true));
    }
    if matches!(platform, "ios" | "macos" | "tvos" | "apple")
        && !target.contains("android")
        && !target.contains("watchos")
        && exact_runner::uses::uses_plain_atoms(plan)
    {
        requires.insert("plainAtoms".into(), json!(true));
    }
    if crate::drop_accept_endings::required(plan, platform, target) {
        requires.insert("dropAcceptEndings".into(), json!(true));
    }
    if let Some(formats) = crate::font_formats::required(plan, platform, target) {
        requires.insert("fontFormats".into(), formats);
    }
    // @ref LLP 1048.003 D6 — an older runner cannot boot an empty source fallback.
    if plan.resources.iter().any(|r| {
        r.placeholder
            .is_some_and(|id| plan.resources[id.0 as usize].initial.len == 0)
    }) {
        requires.insert("unbakedSourceFallbacks".into(), json!(true));
    }
    if crate::compat::check_listed_input(platform, [(artifact_name(plan), plan)])? {
        requires.insert(
            "listedInput".into(),
            json!(exact_runner::runner::LISTED_INPUT_REVISION),
        );
    }
    // The plan's source table covers resource calls and sends, including
    // branches not mounted during bake. Installed cohorts retain their own
    // implementations of matching names/shapes (1030 D3's stated caveat).
    requires.insert("sources".into(), Value::Object(sources.clone()));
    if sources.keys().any(|name| {
        name != exact_runner::delivery::SOURCE
            && name != exact_runner::viewport::SOURCE
            && name != exact_runner::page::SOURCE
    }) {
        requires.insert("executors".into(), inputs["executors"].clone());
        requires.insert("grantCeiling".into(), inputs["grantCeiling"].clone());
    }
    // @ref LLP 1075.003.000.001 §4.3 — the hatch words the plan marks that
    // this platform's module handles: the installed module must handle each.
    // A word this platform does not handle is no requirement here: its nodes
    // are shown and never called.
    let handled = inputs["hatches"].as_array().cloned().unwrap_or_default();
    let mut marked: Vec<&str> = plan
        .bindings
        .iter()
        .filter(|b| {
            b.kind == exact_plan::BindingKind::Prop
                && exact_kernel::PropId::from_wire(b.id) == Some(exact_kernel::PropId::Hatch)
        })
        .filter_map(|b| crate::colors::literal(plan, &b))
        .filter(|word| handled.iter().any(|h| h == word))
        .collect();
    marked.sort_unstable();
    marked.dedup();
    if !marked.is_empty() {
        requires.insert("hatches".into(), json!(marked));
    }
    // What the APK was composed from (LLP 1030.006 D4a): a plan that uses a
    // capability or a package extension the installed APK did not link is a
    // new APK. The classifier compares these as subsets of `androidLinked`.
    if inputs.get("androidLinked").is_some_and(|v| !v.is_null()) {
        requires.insert(
            "androidUses".into(),
            json!(crate::compat::android_uses(plan)),
        );
        requires.insert(
            "androidExtensions".into(),
            json!(crate::compat::plan_extensions(plan)),
        );
    } else if matches!(inputs["platform"].as_str(), Some("linux" | "windows"))
        && exact_runner::uses(plan).has(exact_runner::Capability::FoldAccents)
    {
        requires.insert("linkedUses".into(), json!(["fold_accents"]));
    }
    // What a TypeScript module may ask of the binary's prelude (compat.rs
    // `TYPESCRIPT_RUNTIME`): an older cohort's prelude would ignore it
    // silently (`exactBodyFrom` sent as an empty body), so it takes no bundle.
    if inputs.get("typescriptRuntime").is_some() {
        requires.insert(
            "typescriptRuntime".into(),
            inputs["typescriptRuntime"].clone(),
        );
    }
    // A purpose's text and the bundle's languages are in the installed
    // binary's Info.plist: a bundle whose purposes or tables differ is a
    // binary release (LLP 1069.008 D5).
    for key in ["grantPurposes", "localizations", "watchSync"] {
        if inputs.get(key).is_some() {
            requires.insert(key.into(), inputs[key].clone());
        }
    }
    // Binary-bound alternate icon rosters, compiled faced-tool doors and
    // controls: null when absent so removing the last one also rejects older
    // cohorts (LLP 1163.000 D2, LLP 1133.023 D8, LLP 1126.004 D3/D5).
    for key in ["alternateIcons", "faces", "controls"] {
        requires.insert(key.into(), inputs.get(key).cloned().unwrap_or(Value::Null));
    }
    let rust = assets
        .iter()
        .any(|asset| asset["name"] == "rust/app.module.json");
    let rust_requirements = if rust {
        let mode = inputs["rustMode"]
            .as_str()
            .ok_or("Rust artifact lacks executor policy")?;
        let target = if mode == "wasm" || mode == "browser" {
            "wasm32-unknown-unknown".to_string()
        } else {
            target.to_string()
        };
        json!({"rustMode":mode,"rustAbi":crate::compat::RUST_ABI,"rustTarget":target,"grantCeiling":inputs["grantCeiling"],"rustGrants":inputs["rustGrants"]})
    } else {
        json!({})
    };
    if rust {
        let retained: serde_json::Map<String, Value> = sources
            .iter()
            .filter(|(name, _)| is_binary_source(plan, name))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if retained.is_empty() {
            requires.remove("sources");
        } else {
            requires.insert("sources".into(), Value::Object(retained));
        }
        requires.extend(rust_requirements.as_object().unwrap().clone());
    }
    let plan_bytes = plan.encode();
    let mut artifacts = vec![
        json!({"name":"app.plan","kind":"bundle","sha256":hash(&plan_bytes),"bytes":plan_bytes.len(),"requires":requires}),
    ];
    for asset in assets {
        let mut requires = serde_json::Map::new();
        if asset["name"]
            .as_str()
            .is_some_and(|name| name.starts_with("rust/"))
        {
            requires.extend(rust_requirements.as_object().unwrap().clone());
        }
        // The module pair runs only on a binary whose TypeScript source holds
        // exactly its grants (js/src/paired.rs refuses any other) and has its
        // prelude's runtime.
        if asset["name"]
            .as_str()
            .is_some_and(|name| name.starts_with("typescript/"))
        {
            requires.insert(
                "javascriptGrants".into(),
                inputs["javascriptGrants"].clone(),
            );
            if inputs.get("typescriptRuntime").is_some() {
                requires.insert(
                    "typescriptRuntime".into(),
                    inputs["typescriptRuntime"].clone(),
                );
            }
        }
        if let Some(stem) = asset["name"]
            .as_str()
            .and_then(|n| n.strip_prefix("shaders/"))
            .and_then(|n| n.strip_suffix(".wgsl"))
        {
            let interface = inputs["gpuSurfaces"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["name"] == stem))
                .ok_or_else(|| format!("shader {stem} has no baked surface interface"))?;
            requires.insert("gpuSurfaces".into(), json!([interface]));
        }
        artifacts.push(json!({"name":asset["name"],"kind":"bundle","sha256":asset["sha256"],"bytes":asset["bytes"],"requires":requires}));
    }
    // The host's loaded modules the plan can reach (LLP 1047 D1's loaded
    // tier), deferred templates and branches included, each by the rule its
    // host loads it by: the Canvas 2D GPU module for a `Canvas`, the SVG
    // island module where `svg_islands` holds or a bundled SVG image can
    // show an island, the video arm for a `Video` or an image's picture in
    // picture (LLP 1042 §9), the web arm for a
    // `WebView`, and the sound arm for a declared sound (LLP 1096 D8: a
    // `sound` declaration is not a node). A build whose plan is fixed
    // leaves out the rest.
    let makes = |wanted: exact_kernel::NodeType| {
        plan.nodes
            .iter()
            .any(|node| exact_kernel::NodeType::from_wire(node.node_type) == Some(wanted))
    };
    let loads: Vec<&str> = [
        ("canvas", makes(exact_kernel::NodeType::Canvas)),
        ("svg", pictures || exact_runner::svg_islands(plan)),
        (
            "video",
            makes(exact_kernel::NodeType::Video)
                || exact_runner::uses::uses_picture_in_picture(plan),
        ),
        ("web", makes(exact_kernel::NodeType::WebView)),
        ("sound", !plan.sounds.is_empty()),
        // LLP 1125 D6: the MIDI arm for a plan that asks for ports or hears an input.
        ("midi", exact_runner::uses::uses_midi(plan)),
        // LLP 1133.005 D13: the listener for an app whose grants can listen.
        ("listen", listens(inputs)),
    ]
    .into_iter()
    .filter_map(|(module, reached)| reached.then_some(module))
    .collect();
    // LLP 1098 D8: a node that binds `mediaTitle` (`metadata=`) claims the
    // media session, which iOS shows only for a playback session.
    let media_session = plan.nodes.iter().any(|node| {
        node.bindings.iter().any(|b| {
            let b = plan.binding(b);
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_kernel::PropId::MediaTitle as u16
        })
    });
    // The linked tier the plan uses (LLP 1047 D2), by name: a native build
    // whose plan is fixed links these and no other (LLP 1047.001 D2).
    let uses: Vec<&str> = crate::link::plan_uses(plan, inputs)
        .with_grants(inputs["grantCeiling"].as_str().unwrap_or(""))
        .iter()
        .map(|c| c.name())
        .collect();
    let mut extensions = std::collections::BTreeMap::new();
    for (extension, package) in plan
        .modules
        .iter()
        .map(|m| (m.extension, m.package))
        .chain(plan.views.iter().map(|v| (v.extension, v.package)))
        .chain(plan.module_events.iter().map(|e| (e.extension, e.package)))
    {
        let (extension, package) = (plan.str(extension), plan.str(package));
        if let Some(previous) = extensions
            .insert(extension, package)
            .filter(|previous| *previous != package)
        {
            return Err(format!(
                "bake-extension-ambiguous: extension '{extension}' names both '{previous}' and '{package}'; host rosters require one package per extension"
            ));
        }
    }
    Ok(
        json!({"version":1,"appleIcons":icons,"sources":sources,"replaceableSources":replaceable_sources,"extensions":extensions,"surfaceCalls":calls,"loads":loads,"uses":uses,"mediaSession":media_session,"backgroundVideo":exact_runner::uses::uses_background_video(plan),"launchBackground":launch::launch_background(plan),"launchGround":launch::launch_ground(plan),"artifacts":artifacts}),
    )
}

/// Whether the app's grant ceiling has a `net.listen` line or a loopback
/// `auth.callback` (D9's receiver is the listener's): without either,
/// everything the listener would do is refused, so the build carries none.
fn listens(inputs: &Value) -> bool {
    (inputs["grantCeiling"].as_str().unwrap_or("").lines()).any(|line| {
        let line = line.trim();
        exact_runner::listen::grant_prefix(line).is_some()
            || line
                .strip_prefix("auth.callback ")
                .is_some_and(|url| exact_runner::auth::loopback_callback(url).is_some())
            || [
                "auth.callback http://127.0.0.1/",
                "auth.callback http://[::1]/",
            ]
            .iter()
            .any(|p| line.starts_with(p))
    })
}

/// The literal a node's binding of `kind` and `id` holds: none where the
/// node has no such binding, `Some(None)` where its value is computed.
fn literal<'p>(
    plan: &'p exact_plan::Plan,
    node: &exact_plan::NodesRow,
    kind: exact_plan::BindingKind,
    id: u16,
) -> Option<Option<&'p str>> {
    node.bindings.iter().find_map(|b| {
        let b = plan.binding(b);
        (b.kind == kind && b.id == id).then(|| crate::colors::literal(plan, &b))
    })
}

/// Refresh the resident compiler's candidate graph beside its plan. The
/// actual binary's compatibility, provided sources and input receipt stay
/// frozen until the binary-producing build runs again.
pub fn write_development_artifacts(plan: &exact_plan::Plan) -> Result<(), String> {
    let Some(path) = std::env::var_os("EXACT_DEV_BAKE") else {
        crate::compat::check_listed_input("web", [(artifact_name(plan), plan)])?;
        return Ok(());
    };
    let path = PathBuf::from(path);
    let mut receipt = document::read(&std::fs::read(&path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if receipt["trust"] != "development"
        || receipt["compat"]["inputs"]["app"] != plan.app_id
        || receipt["compat"]["inputs"]["platform"] != "web"
    {
        return Err("resident compiler needs its app's actual development web bake receipt".into());
    }
    let graph = artifact_graph(
        plan,
        &receipt["compat"]["inputs"],
        &[],
        false,
        "wasm32-unknown-unknown",
    )?;
    let rows = receipt["graph"]["artifacts"]
        .as_array_mut()
        .ok_or("bake receipt has no artifacts")?;
    let node = rows
        .iter_mut()
        .find(|row| row["name"] == "app.plan")
        .ok_or("bake receipt has no plan node")?;
    *node = graph["artifacts"][0].clone();
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&temporary, receipt.to_string())
        .and_then(|_| std::fs::rename(&temporary, &path))
        .map_err(|e| e.to_string())
}

fn apply_release(compat: &mut Compat, bytes: &[u8], plan: &[u8]) -> Result<(), String> {
    let not_json = |e: serde_json::Error| format!("publisher receipt is not JSON: {e}");
    let receipt = match document::read(bytes).map_err(not_json)? {
        Value::Object(_) => document::members(bytes).map_err(not_json)?,
        _ => document::Members::default(),
    };
    // The verifier reads each member as the receipt wrote it; an absent one is `null`.
    let member = |name| receipt.get(name).map_or("null", RawValue::get);
    let baked = Baked::from_compat(&compat.to_json(), plan)?;
    let keys = &baked.embedded.verification_keys;
    let mut envelope = Envelope::parse_carried(member("envelope").as_bytes(), keys)?;
    if envelope.index.is_some() {
        // The record carries the asset index as JSON; its blob is that
        // value's canonical bytes, which the signed head names by digest.
        let index = exact_update::canonical_bytes(member("assets"))
            .map_err(|e| format!("publisher receipt's asset index: {e}"))?;
        envelope.read_index(&index)?;
    }
    envelope.verify(keys)?;
    if envelope.app_id != baked.embedded.app_id
        || envelope.stream.channel != baked.embedded.channel
        || envelope.stream.compatibility_id != compat.id
        || envelope.stream.seq == 0
    {
        return Err(format!(
            "publisher receipt names {} {} {} seq {}; this binary is {} {} {}",
            envelope.app_id,
            envelope.stream.channel,
            envelope.stream.compatibility_id,
            envelope.stream.seq,
            baked.embedded.app_id,
            baked.embedded.channel,
            compat.id
        ));
    }
    if envelope.plan.sha256 != compat.embedded["plan"]["sha256"]
        || envelope.plan.bytes != plan.len() as u64
    {
        return Err("publisher receipt does not name the exact embedded plan bytes".into());
    }
    let mut named = envelope
        .assets()?
        .iter()
        .map(|a| json!({"name":a.name,"sha256":a.sha256,"bytes":a.bytes}))
        .collect::<Vec<_>>();
    named.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    if Value::Array(named) != compat.embedded["assets"] {
        return Err("publisher receipt does not name the complete embedded asset roster".into());
    }
    compat.embedded["seq"] = json!(envelope.stream.seq);
    compat.embedded["entryDigest"] = json!(envelope.digest);
    compat.embedded["genesis"] = Value::Bool(false);
    Ok(())
}

/// Each surface a GPU product declares the named arguments of, with them and
/// the product's file name.
type Declared = std::collections::BTreeMap<String, (Vec<String>, String)>;

/// A signed GPU product's file name and digest, watched by the bake: its code
/// belongs to this app and cohort, which the loader checks before opening it.
/// The surfaces it declares the arguments of go into `declared`.
fn gpu_product(path: &Path, declared: &mut Declared) -> Result<(String, String), String> {
    crate::cargo_line!("cargo:rerun-if-changed={}", path.display());
    let bytes = std::fs::read(path).map_err(|e| format!("GPU product {}: {e}", path.display()))?;
    let name = declare(path, &bytes, declared)?;
    Ok((name, code_digest(&bytes)))
}

/// The product's file name, after adding the surfaces whose arguments its
/// `bytes` declare to `declared`.
fn declare(path: &Path, bytes: &[u8], declared: &mut Declared) -> Result<String, String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("GPU product filename is not UTF-8")?
        .to_string();
    let surfaces = exact_plan::surface_arguments::declared(bytes)
        .map_err(|e| format!("GPU product {}: {e}", path.display()))?;
    for (surface, arguments) in surfaces {
        declared.insert(surface, (arguments, name.clone()));
    }
    Ok(name)
}

/// Refuse a plan whose canvas passes a named argument that its surface's GPU
/// product, bound beside the plan, does not declare, or more values by position
/// than it has arguments (expo/exact#176). The product
/// compiles before this bake reads the Contract, so the two disagree only
/// when a source changed in between; at run time the canvas would fail to
/// bind.
pub(crate) use launch::{binds_composition, surface_arguments};

fn hash(bytes: &[u8]) -> String {
    exact_update::sha256_hex(bytes)
}

#[cfg(test)]
mod drop_accept_tests;
mod launch;
#[cfg(test)]
mod launch_tests;
#[cfg(all(test, unix))]
mod plist_tests;
#[cfg(test)]
mod release_tests;
#[cfg(test)]
mod sources_tests;
#[cfg(test)]
mod tests;
