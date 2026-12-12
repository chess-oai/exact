//! The compatibility id: the cohort a bundle is safe for (LLP 1030 D3a).
//!
//! @ref LLP 1030 D3a (the id and what enters it) / D2 (policy is not
//! identity) / D4 (the two axes, `L` and `E`); LLP 1030.000 stage 3
//!
//! A bundle may depend on things an installed binary cannot replace — the
//! kernel schema, the plan format, the ABI numbers, the executors linked,
//! the native data crate, the surfaces' shaders, the icons and host
//! capabilities a plan may select, the store's shape. Two binaries that
//! agree on all of them can take the same bundle; two that differ cannot,
//! however alike their version strings. The id is the digest of exactly
//! those inputs, computed by the bake per platform and written beside the
//! plan, so an update stream is named by it and a static origin serves each
//! cohort its own manifest with no negotiation.
//!
//! What must not move it (D3a, D2): `[deploy]` — schedules, channels, the
//! release policy — and a host change a bundle cannot observe. The inputs
//! ride along as JSON so two ids that differ can be explained field by
//! field (`dev.mjs`, `exact deploy`), and a field that has no value yet is
//! `null`, so the id is stable until the thing exists.

#[cfg(test)]
use crate::path_crates::path_crates;
use crate::path_crates::{
    path_crates_in, resolve_data_crate_closure, resolve_named_data_crate, DataCrateReplay,
};
use contract::Manifest;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[path = "compat_android.rs"]
mod android;
#[path = "compat_routes.rs"]
mod routes;
#[path = "compat_runtime.rs"]
mod runtime;
#[path = "compat_widgets.rs"]
mod widgets;
pub(crate) use android::{
    android_linked, android_uses, entry_plans, is_android_widget, plan_extensions,
};
pub(crate) use runtime::TYPESCRIPT_RUNTIME;
pub use runtime::{typescript_host_work, typescript_runtime_of};

/// The C ABI's header, whose `EXACT_ABI_VERSION` is one of the numbers.
const ABI_HEADER: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../host/apple/include/exact.h"
));
/// The GPU module's C ABI (LLP 1009 D2): unnumbered in the module today.
pub const GPU_MODULE_ABI: u32 = 1;
/// The separately linked Rust data-source wire ABI, as the seam declares it:
/// admitted secret names before the store snapshot (LLP 1048.000 D9), two-way
/// sockets (LLP 1016.003), cache-mode tag 12 (LLP 1162 D4), stream
/// protocol names (LLP 1016.000), preload-name tag 13 (LLP 1162.000 D1),
/// prefetch tag 14 (D5), held-mark tag 15 (LLP 1016.000 D9), request and
/// stream idle deadline tags 19 and 20 (LLP 1016 D4, LLP 1016.000 D11), the
/// host's call id on operations 3 and 4 (LLP 1029.000 §3, #3534), keepalive
/// tags 21 and 22 (LLP 1016 D4, #3606), the app's moved web callback
/// (`Store::web_callback`), per-key secret read/write observations (#3608),
/// and device-fact observations on call replies (LLP 1029.000 §3).
pub(crate) const RUST_ABI: u32 = exact_logic_abi::ABI;
/// The domain separator over the canonical inputs.
const DOMAIN: &str = "exact2 compatibility id v1\n";

/// The id and the inputs it digests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Compat {
    /// 16 bytes of the domain-separated SHA-256 over the canonical inputs, lowercase hex.
    pub id: String,
    /// The inputs, one named field each, `null` where a thing does not exist yet.
    pub inputs: serde_json::Value,
    /// The channel this build bakes in and its origin (LLP 1030.000 D4) —
    /// beside the id, not in it: where the binary's update store checks.
    pub channel: String,
    /// The channel's origin URL, if the manifest names one.
    pub origin: Option<String>,
    /// When a staged bundle applies (`deploy.activate`): `next-launch` or
    /// `app-decides` — policy the binary's store follows (LLP 1030.000 D4).
    pub activate: String,
    /// Seconds between foreground checks (`deploy.check.interval`), when the
    /// manifest names it: what a painted host reads (LLP 1030.006 D5); the
    /// Apple hosts read it from Info.plist.
    pub check_interval: Option<serde_json::Number>,
    /// The exact target the binary-producing Cargo bake received.
    pub target: String,
    /// Embedded bundle provenance and its complete static roster, and
    /// `trust`: the build's resolved trust, which every host's production
    /// policy reads. Beside the id, not in it: an updater-free (`L = 0`)
    /// cohort has no trust epoch, so `inputs.trust` is null there and a
    /// production and a development build share the id (LLP 1030 D4).
    pub embedded: serde_json::Value,
    /// What the app can reach and each host's spelling of it (LLP 1069.008
    /// D7): beside the id, not in it; `null` when the grants are unknown.
    pub reach: serde_json::Value,
    /// The binary's painter choice, outside the compatibility hash (LLP 1030 D3a).
    pub painter: Option<&'static str>,
    /// The Windows shell extends content into its native title bar.
    pub window_controls_overlay: bool,
    /// The manifest declares the game engine; outside the compatibility hash (LLP 1149 D12).
    pub game: bool,
    /// The app's sources hand the executor work no grant names (LLP 1047.001
    /// D12); outside the hash, which the linked set it selects is in.
    pub host_work: bool,
    /// Replay metadata for `dataCrate` outside the compatibility hash (LLP
    /// 1030.007 D3): `buildHost`, `targetCfg`, and machine-local `linksOverrides`.
    pub data_crate_replay: DataCrateReplay,
}

impl Compat {
    /// Whether this binary admits the development driver, including when its store level is zero.
    pub fn admits_agent(&self) -> bool {
        self.embedded["trust"] == "development"
    }

    /// `{"id":…,"inputs":{…},"delivery":{"activate":…,"channel":…,"origin":…}}`,
    /// canonical (sorted keys within each value), the id first, one line plus
    /// a newline. The runner reads `id`, `store.L`, and `executors` from this
    /// text by hand (`exact_runner::Delivery::with_compat`); a host's update
    /// store reads the rest (`exact_update::Baked::from_compat`).
    pub fn to_json(&self) -> String {
        let mut s = String::from("{\"id\":");
        canonical(&serde_json::Value::String(self.id.clone()), &mut s);
        s.push_str(",\"inputs\":");
        canonical(&self.inputs, &mut s);
        s.push_str(",\"delivery\":");
        canonical(
            &match &self.check_interval {
                Some(interval) => serde_json::json!({
                    "activate": self.activate,
                    "channel": self.channel,
                    "checkInterval": interval,
                    "origin": self.origin.clone().map_or(serde_json::Value::Null, serde_json::Value::String),
                }),
                None => serde_json::json!({
                    "activate": self.activate,
                    "channel": self.channel,
                    "origin": self.origin.clone().map_or(serde_json::Value::Null, serde_json::Value::String),
                }),
            },
            &mut s,
        );
        s.push_str(",\"target\":");
        canonical(&serde_json::json!(self.target), &mut s);
        s.push_str(",\"embedded\":");
        canonical(&self.embedded, &mut s);
        s.push_str(",\"reach\":");
        canonical(&self.reach, &mut s);
        if let Some(painter) = self.painter {
            s.push_str(",\"painter\":");
            canonical(&serde_json::json!(painter), &mut s);
        }
        if self.window_controls_overlay {
            s.push_str(",\"windowControlsOverlay\":true");
        }
        if self.game {
            s.push_str(",\"game\":true");
        }
        self.data_crate_replay.write_json(&mut s, canonical);
        s.push_str("}\n");
        s
    }
}

#[path = "compat_signing.rs"]
mod signing;
pub use signing::{appdrop_origin_json, check_appdrop_signing_json};
#[path = "compat_sources.rs"]
mod sources;
pub use sources::{
    compatibility_id, compatibility_id_pinned, compatibility_id_sources,
    compatibility_id_sources_with_entries, compatibility_id_with_host, HostSpec,
};
pub(crate) use sources::{Compiled, Sources};

#[path = "compat_checks.rs"]
mod checks;
use checks::store_level;
#[cfg(test)]
pub(crate) use checks::store_level_of;
pub(crate) use checks::{check_control_size, check_listed_input, refuse_unrun_commands};

pub(crate) fn compatibility_id_inner(
    app_dir: &Path,
    (requested_platform, target): (&str, &str),
    manifest: &Manifest,
    grants: Option<&str>,
    rust_grants: Option<&str>,
    host_work: bool,
    sources: Sources<'_>,
) -> Result<Compat, String> {
    let Sources {
        entries,
        module,
        settings,
        compiled,
        host,
    } = sources;
    let platform = if target.contains("android") {
        "android"
    } else {
        requested_platform
    };
    // A receipt that does not say links the executor: it cannot be shown unneeded.
    let host_work =
        host_work || module.is_some_and(|m| m["typescriptHostWork"].as_bool() != Some(false));
    // Cargo must rebake even when only the explicit trust selection changes.
    // External apps call this same entrypoint from their own build scripts.
    if std::env::var_os("OUT_DIR").is_some() {
        crate::cargo_line!("cargo:rerun-if-env-changed=EXACT_UPDATE_TRUST");
        crate::cargo_line!("cargo:rerun-if-env-changed=EXACT_APPSTORE");
        crate::cargo_line!("cargo:rerun-if-env-changed=EXACT_VERSION");
        crate::cargo_line!("cargo:rerun-if-env-changed=EXACT_BUILD_NUMBER");
        crate::cargo_line!("cargo:rerun-if-env-changed=EXACT_TYPESCRIPT_PLACEMENT");
        crate::cargo_line!("cargo:rerun-if-env-changed=EXACT_RUST_PLACEMENT");
        crate::cargo_line!("cargo:rerun-if-env-changed=EXACT_WEB_RENDER_TOOL");
    }
    // Unset is development: such a binary checks only an origin the
    // developer names (EXACT_UPDATE_ORIGIN), never the manifest's.
    let trust =
        exact_update_trust::Trust::parse_env(std::env::var_os("EXACT_UPDATE_TRUST").as_deref())?
            .as_str();
    crate::reach::parsed(app_dir, grants, rust_grants, trust == "production")?;
    let ceiling = rust_grants.map(|rust| grant_union(grants.unwrap_or(""), rust));
    // Android uses the Linux bake; its launch parts read the build fallback (LLP 1153.002 D2).
    let preloads = crate::preload::checked(
        app_dir,
        manifest,
        ceiling.as_deref().or(grants),
        settings.unwrap_or(&serde_json::Value::Null),
        platform != "web",
    )?;
    // @ref LLP 1100 D1 — a colour this platform can't show is refused here.
    // The source plan supplies colours and declared reach; the baked plan
    // below also accounts for the shipped boot values.
    let owned;
    let plan = if let Some(source) = &compiled {
        Some(source.plan)
    } else {
        owned = crate::colors::compiled(app_dir)?;
        owned.as_ref()
    };
    if let Some(plan) = plan {
        crate::colors::check_plan(app_dir, plan, platform)?;
    }
    let mut compat = compatibility_with_trust_host(
        app_dir,
        platform,
        target,
        manifest,
        ceiling.as_deref().or(grants),
        trust,
        host,
    )?;
    compat.host_work = host_work;
    if preloads
        .as_array()
        .is_some_and(|entries| !entries.is_empty())
    {
        compat.inputs["preload"] = preloads;
        compat.id = compatibility_digest(&compat.inputs);
    }
    if let Some(rust) = rust_grants {
        source_scopes(&mut compat, grants.unwrap_or(""), rust);
    }
    if let Some(meta) = module {
        let sha = meta["module"]["sha256"]
            .as_str()
            .ok_or("missing module hash")?;
        if compat.inputs["store"]["L"] != "0" {
            compat.inputs["typescriptModule"] = serde_json::Value::String(sha.into());
        }
        if platform == "android" {
            compat.inputs["hermesBytecode"] = meta["bytecodeVersion"].clone();
        }
        compat.embedded["typescript"] = serde_json::json!(true);
        compat.id = compatibility_digest(&compat.inputs);
    }
    // The origins its declared sources carry are the binary's grants too
    // (LLP 1162.001 D3): an update that declares another is a new cohort.
    if let (Some(plan), Some(ceiling)) = (plan, compat.inputs["grantCeiling"].as_str()) {
        let ceiling = exact_runner::grants::with_declared(ceiling, plan);
        if compat.inputs["grantCeiling"] != ceiling.as_str() {
            compat.inputs["grantCeiling"] = serde_json::Value::String(ceiling);
            compat.id = compatibility_digest(&compat.inputs);
        }
    }
    let sync = manifest.watch()?.map(|w| w.sync).unwrap_or_default();
    contract::watch_sync::grants(&sync, compat.inputs["grantCeiling"].as_str().unwrap_or(""))?;
    compat.inputs["watchSync"] = contract::watch_sync::identity(&sync, plan)?;
    compat.id = compatibility_digest(&compat.inputs);
    crate::reach::derive(app_dir, platform, plan, &mut compat)?;
    localizations(platform, &mut compat);
    crate::sandbox::derive(app_dir, platform, plan, &mut compat);
    if platform == "android" {
        crate::channels::derive(app_dir, &manifest.json, &mut compat)?;
    }
    // The plans that ship, each resolved once (the receipt writes the entry
    // plans): an even-odd icon in any moves the id (stage 14 C2,
    // icon_rules.rs), one that binds `atomFaces` names its record's
    // fields (atom_faces.rs), and one that names a `dropAccept` ending
    // says so on hosts that filter endings (drop_accept_endings.rs).
    let mut owned = None;
    let entries = crate::icon_rules::entries(app_dir, entries, &mut owned)?;
    let out = std::env::var_os("OUT_DIR").map(std::path::PathBuf::from);
    let other = crate::icon_rules::shipped(app_dir, plan, out.as_deref())?;
    let ships = other.as_ref().or(plan);
    let shipped = || ships.into_iter().chain(entries.values().map(|e| &e.plan));
    // Some HTML renderers share a crate and build script with a Linux host.
    let presentation =
        if out.is_some() && std::env::var("EXACT_WEB_RENDER_TOOL").as_deref() == Ok("1") {
            "web"
        } else {
            requested_platform
        };
    let has_numbers = match (
        crate::web_only::check(app_dir, Some(presentation), target, shipped()),
        refuse_unrun_commands(shipped(), requested_platform, target),
    ) {
        (Ok(has_numbers), Ok(())) => has_numbers,
        (Err(a), Err(b)) => return Err(format!("{a}\n{b}")),
        (Err(e), Ok(())) | (Ok(_), Err(e)) => return Err(e),
    };
    check_control_size(app_dir, platform, shipped())?;
    // The main plan is `app.contract`'s; with none, it is a game's (`icon_rules::shipped`).
    let main = if plan.is_some() {
        "app.contract"
    } else {
        "app/app.contract"
    };
    let sourced = (ships.map(|p| (main, p)).into_iter())
        .chain(entries.values().map(|e| (e.declaration.source(), &e.plan)));
    if check_listed_input(requested_platform, sourced)? {
        compat.inputs["listedInput"] =
            serde_json::json!(exact_runner::runner::LISTED_INPUT_REVISION);
        compat.id = compatibility_digest(&compat.inputs);
    }
    if let Some(plan) = ships {
        if (platform == "tvos" || target.contains("-tvos"))
            && exact_runner::uses::uses_focus_prevent_scroll(plan)
        {
            return Err("`focus(id, preventScroll=…)` is not supported on tvOS: the tvOS focus engine scrolls focused items into view with no public API to suppress it".into());
        }
    }
    // From the plan that ships, which the APK's build reads: a TypeScript
    // bake's marks the resources its module answers, which link the host's
    // I/O, and the `app.contract` plan alone does not.
    if let (true, Some(ships)) = (platform == "android", ships) {
        let ceiling = compat.inputs["grantCeiling"].as_str();
        compat.inputs["androidLinked"] =
            android_linked(app_dir, ships, manifest, entries, ceiling)?;
        if std::env::var_os("OUT_DIR").is_some() {
            crate::cargo_line!("cargo:rerun-if-env-changed=EXACT_ANDROID_MANIFEST_PERMISSIONS");
        }
        if let Ok(inventory) = std::env::var("EXACT_ANDROID_MANIFEST_PERMISSIONS") {
            let names: Vec<String> = serde_json::from_str(&inventory)
                .map_err(|e| format!("merged Android manifest permissions: {e}"))?;
            if names.windows(2).any(|pair| pair[0] >= pair[1]) || names.iter().any(String::is_empty)
            {
                return Err(
                    "the merged Android permission inventory must contain sorted, unique names"
                        .into(),
                );
            }
            compat.inputs["androidLinked"]["permissions"] = serde_json::json!(names);
        }
        compat.id = compatibility_digest(&compat.inputs);
    }
    crate::icon_rules::apply(&mut compat, ships, entries)?;
    crate::atom_faces::apply(&mut compat, ships, entries);
    crate::drop_accept_endings::apply(&mut compat, platform, target, ships, entries);
    crate::font_formats::apply(&mut compat, platform, target, ships);
    if shipped().any(exact_runner::viewport::plan_reads_fullscreen) {
        compat.inputs["viewportFullscreen"] = serde_json::json!(true);
        compat.id = compatibility_digest(&compat.inputs);
    }
    if shipped().any(exact_plan::Plan::needs_extended_event_records) {
        compat.inputs["eventRecordFields"] = serde_json::json!(true);
        compat.id = compatibility_digest(&compat.inputs);
    }
    if shipped().any(crate::receipt::binds_composition) {
        compat.inputs["compositionEvents"] = serde_json::json!(true);
        compat.id = compatibility_digest(&compat.inputs);
    }
    // A cohort's receipt is frozen with the shape its binary answers push's
    // subscription in, so a binary that answers another starts its own stream.
    for plan in shipped() {
        if let Some(shape) = crate::receipt::push_subscription_shape(plan)? {
            compat.inputs["pushSubscription"] = shape;
            compat.id = compatibility_digest(&compat.inputs);
            break;
        }
    }
    let mut mark = |key: &str, used: bool| {
        if used {
            compat.inputs[key] = serde_json::json!(true);
            compat.id = compatibility_digest(&compat.inputs);
        }
    };
    // A binary from before `forget <slot>` would take the update and keep the value.
    mark(
        "forgetState",
        shipped().any(exact_runner::uses::forgets_state),
    );
    // A native binary from before field/select `-exact-control-size` refuses or
    // ignores it at boot (LLP 1069.011.001 D8).
    mark(
        "fieldControlSize",
        platform != "web" && shipped().any(exact_runner::uses::field_uses_control_size),
    );
    // Older native binaries lack ARIA positions/row numbers (LLP 1166.001 D3),
    // SVG shape focus (LLP 1055.000 D17), or modal route `cancel` refusal.
    if platform != "web" && !target.contains("watchos") {
        mark(
            "nativeAriaNumbers",
            shipped().any(|p| !exact_runner::uses::native_aria_numbers(p).is_empty()),
        );
        mark(
            "svgShapeFocus",
            shipped().any(exact_runner::uses::svg_element_uses_focus),
        );
        mark(
            "modalRouteCancel",
            shipped().any(routes::binds_modal_route_cancel),
        );
    }
    // Older Apple binaries refuse `scrollBy(x, y)` (LLP 1010 §6.5), dismiss dialogs
    // before `cancel` can `preventDefault()`, or refuse plain-field `atoms` (LLP 1045.000).
    if matches!(platform, "ios" | "macos" | "tvos" | "apple") && !target.contains("watchos") {
        mark(
            "documentScrollBy",
            shipped().any(exact_runner::uses::runs_document_scroll_by),
        );
        mark(
            "dialogCancelPreventDefault",
            shipped().any(exact_runner::uses::dialog_cancel_prevents_default),
        );
        mark(
            "plainAtoms",
            shipped().any(exact_runner::uses::uses_plain_atoms),
        );
    }
    if !target.contains("watchos") {
        crate::icon_rules::raster_inputs(app_dir, &mut compat.inputs, shipped())?;
        compat.id = compatibility_digest(&compat.inputs);
    }
    if let Some(plan) = plan {
        faces(&mut compat, plan, platform, target);
        routes::apply(&mut compat, plan);
        crate::controls::derive(&mut compat, plan, manifest, platform, target)?;
    }
    if has_numbers && requested_platform == "web" && platform != "web" {
        compat.inputs["platform"] = serde_json::Value::String("web".into());
        compat.id = compatibility_digest(&compat.inputs);
    }
    if let Some(out) = std::env::var_os("OUT_DIR") {
        // A native artifact's composition is part of its cohort (LLP
        // 1047.001 D2), named before anything binds the id.
        if platform != "web" {
            crate::link::name_into(&mut compat, app_dir, manifest, Path::new(&out), entries)?;
        }
        crate::receipt::emit(
            &mut compat,
            trust,
            app_dir,
            (platform, target),
            manifest,
            Path::new(&out),
            entries,
            compiled,
        )?;
    }
    Ok(compat)
}

/// The faced tools compiled into this binary's doors (LLP 1133.023 D8, LLP 1111.000 D1).
pub(crate) fn faces_of(plan: &exact_plan::Plan, platform: &str, target: &str) -> Option<Value> {
    let doors: &[&str] = match platform {
        _ if target.contains("tvos") => return None,
        "ios" => &["apple"],
        "macos" => &["apple", "mcp"],
        _ if platform == "android" || target.contains("android") => &["android"],
        _ => return None,
    };
    let faced: Vec<Value> = (0..plan.tools.len())
        .filter_map(|i| {
            let face: Value = serde_json::from_str(plan.str(plan.tools[i].face)).ok()?;
            let named = face["doors"].as_array()?;
            named.iter().any(|d| doors.iter().any(|door| d == door)).then(|| serde_json::json!({ "signature": contract::faces::tool_signature(plan, i), "face": face }))
        })
        .collect();
    (!faced.is_empty()).then(|| serde_json::json!(faced))
}

fn faces(compat: &mut Compat, plan: &exact_plan::Plan, platform: &str, target: &str) {
    if let Some(faced) = faces_of(plan, platform, target) {
        compat.inputs["faces"] = faced;
        compat.id = compatibility_digest(&compat.inputs);
    }
}

fn grant_union(javascript: &str, rust: &str) -> String {
    let union = [javascript, rust]
        .into_iter()
        .flat_map(str::lines)
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join("\n");
    // Match Mixed::grants: retain the existing receipt spelling when Rust adds
    // no capability; otherwise the combined ceiling is deterministic.
    if union
        .lines()
        .all(|line| javascript.lines().map(str::trim).any(|grant| grant == line))
    {
        javascript.into()
    } else {
        union
    }
}

fn source_scopes(compat: &mut Compat, javascript: &str, rust: &str) {
    compat.inputs["grantCeiling"] = serde_json::Value::String(grant_union(javascript, rust));
    compat.inputs["javascriptGrants"] = serde_json::Value::String(javascript.into());
    compat.inputs["rustGrants"] = serde_json::Value::String(rust.into());
    compat.id = compatibility_digest(&compat.inputs);
}

/// The Apple bundle lists the strings tables as its localizations
/// (`localizationKeys` in `host/apple/build.mjs`), and the system and
/// `SessionFacts.viewerLocale` choose the app's table from that list, so the
/// tables' names are in the id there (LLP 1030 D3a); their text is not. An
/// app with one table records nothing, so its id did not move when this was
/// added.
fn localizations(platform: &str, compat: &mut Compat) {
    let tables = compat.reach["locales"].as_array().map_or(0, Vec::len);
    if tables > 1 && matches!(platform, "ios" | "macos") {
        compat.inputs["localizations"] =
            serde_json::json!({"base": compat.reach["base"], "locales": compat.reach["locales"]});
        compat.id = compatibility_digest(&compat.inputs);
    }
}

/// The compatibility id of an inputs object: 16 bytes of domain-separated
/// SHA-256 over its canonical JSON, lowercase hex (LLP 1030 D3a).
pub fn compatibility_digest(inputs: &serde_json::Value) -> String {
    let mut canon = String::new();
    canonical(inputs, &mut canon);
    let mut h = Sha256::new();
    h.update(DOMAIN.as_bytes());
    h.update(canon.as_bytes());
    let digest = h.finalize();
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn commands_digest() -> String {
    let mut h = Sha256::new();
    for name in contract_syntax::HOST_COMMANDS {
        let shape = match *name {
            "share" => "3",
            "showFile" => "2",
            "stopSounds" => "1",
            "setSounds" => "5",
            "playSounds" => "1:4|5|6",
            "playSound" => "6",
            "sendMIDI" => "3",
            "scrollBy" => "2|3",
            "focus" => "0|1|2",
            "scrollIntoView" => "4|7",
            "saveFile" => "3|4",
            _ => "positional",
        };
        h.update(format!("{name}:{shape}\n"));
    }
    h.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
pub(crate) fn compatibility_with_trust(
    app_dir: &Path,
    platform: &str,
    target: &str,
    manifest: &Manifest,
    grants: Option<&str>,
    trust: &str,
) -> Result<Compat, String> {
    compatibility_with_trust_host(
        app_dir,
        platform,
        target,
        manifest,
        grants,
        trust,
        HostSpec::default(),
    )
}

fn compatibility_with_trust_host(
    app_dir: &Path,
    platform: &str,
    target: &str,
    manifest: &Manifest,
    grants: Option<&str>,
    trust: &str,
    host_spec: HostSpec<'_>,
) -> Result<Compat, String> {
    use serde_json::json;
    exact_update_trust::Trust::parse_str(trust)?;
    if platform == "web"
        && manifest
            .json
            .pointer("/deploy/store/web")
            .is_some_and(|value| value.as_str() != Some("0"))
    {
        return Err("the web host links no updater; deploy.store.web must be \"0\"".into());
    }
    // An Android library bakes through the Linux host's code generation (it
    // is that host's presenter under the reader's Canvas), so its callers
    // name `linux`; its record names `android`, whose host settings, hatch
    // words and store level are its own (LLP 1030.006 D2). An absent
    // `deploy.store.android` is "0", not the native default of "A": Android
    // apps shipped binary-only, and "A" asks a production build for keys and
    // a stream.
    let android = platform == "android" || target.contains("android");
    let platform = if android { "android" } else { platform };
    let store = if android {
        match manifest.json.pointer("/deploy/store/android") {
            None => "0".to_string(),
            Some(value) => value.as_str().unwrap_or("").to_string(),
        }
    } else if platform == "windows" {
        match manifest.json.pointer("/deploy/store/windows") {
            None => "A".to_string(),
            Some(value) => value.as_str().unwrap_or("").to_string(),
        }
    } else {
        store_level(manifest, platform)
    };
    if !matches!(store.as_str(), "0" | "A") {
        return Err(format!("deploy.store.{platform} must be \"0\" or \"A\""));
    }
    let binary_only = store == "0";
    if platform == "linux" && target.contains("-windows") && !binary_only {
        return Err("the headless Linux host on Windows has no update store; set deploy.store.linux to \"0\"".into());
    }
    if platform == "windows" && !binary_only {
        return Err(
            "the Windows host has no update store; set deploy.store.windows to \"0\"".into(),
        );
    }
    // Validate any declared key table and reject composite roots with any
    // declared AppDrop origin before deciding whether this platform embeds
    // keys or which channel it selects; resolve `"appdrop"`'s key id only when
    // this build actually selects `"appdrop"` (LLP 1026 D11).
    let declared_keys = manifest.keys()?;
    let declared_root = match declared_keys {
        Some(map) => exact_update::TrustRoot::parse_json_object("deploy.signing.keys", map)?,
        None => exact_update::TrustRoot::empty(),
    };
    if signing::declares_appdrop(manifest) {
        signing::refuse_composite_appdrop(&declared_root)?;
    }
    let (keys, trust_root) = match declared_keys {
        Some(map) if !binary_only => (Value::Object(map.clone()), declared_root),
        _ => (Value::Null, exact_update::TrustRoot::empty()),
    };
    let (channel, origin) = if binary_only {
        (String::new(), None)
    } else {
        let (channel, raw_origin) = manifest.channel();
        let origin = match raw_origin.as_deref() {
            Some("appdrop") => Some(signing::appdrop_origin(manifest, &trust_root)?),
            _ => raw_origin,
        };
        (channel, origin)
    };
    if trust == "production"
        && (store != "0" || origin.is_some())
        && !binary_only
        && trust_root.is_empty()
    {
        return Err("production updater requires deploy.signing.keys with at least one verification key; use EXACT_UPDATE_TRUST=development only for a development artifact".into());
    }
    let host = manifest.host(platform);
    let rust_module = manifest
        .json
        .pointer("/rust/module/package")
        .and_then(Value::as_str);
    // An executor runs a replacement of the module the manifest names; an
    // app that names none has nothing to replace, so it links none
    // (LLP 1047.001 D7, as `web_rust_mode` already does on the web). The
    // policy is still validated.
    // The APK links no Rust executor (`rules/DEFERRED.md` keeps Android below
    // the replaceable Rust module), so its record admits no Rust pair whatever
    // the manifest's policy (LLP 1030.006 D1).
    let rust_mode = match manifest.rust_mode(platform, trust == "development")? {
        _ if rust_module.is_none() || android => "off",
        mode => mode,
    };
    let mut executors = executors(app_dir, platform);
    let rust_target = match rust_mode {
        "tiered" => {
            executors.push("native-dylib".into());
            executors.push("wasmi".into());
            Some(target)
        }
        "native" => {
            executors.push("native-dylib".into());
            Some(target)
        }
        "wasm" => {
            executors.push("wasmi".into());
            Some("wasm32-unknown-unknown")
        }
        "browser" => {
            executors.push("browser-wasm".into());
            Some("wasm32-unknown-unknown")
        }
        _ => None,
    };
    executors.sort();
    executors.dedup();
    let hermes = executors.iter().any(|e| e == "hermes");
    let wasmi = executors.iter().any(|e| e == "wasmi");
    let mut kinds = vec!["plan", "assets"];
    if hermes {
        kinds.push("bytecode");
    }
    if wasmi {
        kinds.push("wasm");
    }
    let list = |key: &str| -> Value {
        match host.get(key).and_then(|v| v.as_array()) {
            Some(items) => {
                let mut v: Vec<String> = items
                    .iter()
                    .filter_map(|i| i.as_str().map(str::to_string))
                    .collect();
                v.sort();
                json!(v)
            }
            None => Value::Null,
        }
    };
    let mut icons: Vec<String> = manifest
        .json
        .get("icons")
        .and_then(|i| i.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|i| i.get("src").and_then(|s| s.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    icons.sort();
    // The TV and the watch bake as "ios"; a package's `targets` names them apart.
    let module_platform = ["tvos", "watchos"]
        .into_iter()
        .find(|p| target.contains(&format!("-{p}")))
        .unwrap_or(platform);
    let (data_crate_value, data_crate_replay) = if rust_mode == "off" {
        let named = manifest.rust_data()?.map(|data| data.krate);
        data_crate(app_dir, named.as_deref(), platform, target, host_spec)?
    } else {
        (Value::Null, DataCrateReplay::default())
    };
    let mut inputs = json!({
        "kernelSchema": format!("{:016x}", exact_kernel::SCHEMA_DIGEST),
        "formatVersion": exact_plan::FORMAT_VERSION,
        "formatDigest": format!("{:016x}", exact_plan::FORMAT_DIGEST),
        // @ref LLP 1114.001 D1 — an OTA plan with a changed fixed command
        // shape must not run in a binary that reads its old arguments.
        "commands": commands_digest(),
        "unbakedSourceFallbacks": true,
        "abi": { "c": abi_version()?, "gpuModule": GPU_MODULE_ABI, "storeCodec": if binary_only { Value::Null } else { json!(exact_update::STORE_CODEC) } },
        "executors": executors,
        "rustMode": rust_mode,
        "rustAbi": if rust_mode == "off" { Value::Null } else { json!(RUST_ABI) },
        "rustTarget": rust_target,
        "rustModule": rust_module,
        // Where each language's module runs (LLP 1027.002 §6): a host
        // without the executor refuses the build; a change is a new cohort.
        "typescriptPlacement": manifest.placement("typescript", platform)?,
        "rustPlacement": manifest.placement("rust", platform)?,
        // A binary that replaces its Rust module binds the module's ABI,
        // target and grants above, never the source it was first built
        // from: an edit there is an update, not a new cohort (LLP 1029.000 §7).
        "dataCrate": data_crate_value,
        // Each shader's reflected interface digest (LLP 1030 D8) — entry
        // points, bindings, layouts, inputs, outputs, overrides, never the
        // text — so a colour edit does not move the id and a binding edit
        // does. Shaders are assets (1030.000 stage 1); the surface's Rust
        // binds this interface.
        "gpuSurfaces": gpu_surfaces(app_dir, manifest)?,
        // @ref LLP 1024 D3/D4 — the roster and the table's ABI: a new tag
        // is a binary change, never a bundle (LLP 1047 D8).
        "nativeModules": match contract::native::roster(manifest)?.tags_on(module_platform) {
            tags if tags.is_empty() => Value::Null,
            tags => json!({ "appleAbi": 3, "webAbi": 1, "tags": tags }),
        },
        // The service extension is app-authored native code in the installed
        // cohort, not a replaceable module. Its complete tree therefore moves
        // compatibility when an ordinary build replaces its executable.
        "notificationService": notification_service(app_dir, platform, target)?,
        // @ref LLP 1075.003.000.001 §4.3 — the hatch words this platform's
        // module is built to handle, from app.json: the cohort's capability.
        "hatches": match contract::native::hatches_on(manifest, platform)? {
            words if words.is_empty() => Value::Null,
            words => json!(words),
        },
        "icons": icons,
        "capabilities": {
            "backgroundModes": list("backgroundModes"),
            "urlSchemes": list("urlSchemes"),
            "associatedDomains": host.get("associatedDomains").filter(|v| v.is_array()).cloned().unwrap_or(Value::Null),
            // @ref LLP 1096 D8 — the Apple audio session, baked into the binary.
            "audioSession": manifest.json.get("audio_session").cloned().unwrap_or(Value::Null),
        },
        // The verification keys the binary carries (LLP 1026 D11), by id: a
        // rotation is a new cohort (1030 D3a).
        "keys": keys,
        "trust": if binary_only { Value::Null } else { json!(trust) },
        "grantCeiling": grants.map_or(Value::Null, |g| Value::String(g.to_string())),
        "javascriptGrants": Value::Null,
        "rustGrants": grants.map_or(Value::Null, |g| Value::String(g.to_string())),
        "platform": platform,
        "arch": target.split('-').next().unwrap_or(target),
        "minimumOS": host.get("minimumOS").and_then(|v| v.as_str()).map_or(Value::Null, |s| Value::String(s.to_string())),
        "store": { "L": store, "acceptedKinds": if binary_only { vec![] } else { kinds } },
        "app": manifest.id,
    });
    if matches!(module_platform, "ios" | "android") {
        if let Some(cover) = manifest.json.pointer("/media_session/default_artwork") {
            inputs["capabilities"]["defaultMediaArtwork"] = cover.clone();
        }
    }
    // @ref LLP 1133.004 §9 P5 — foreground push suppression is baked into
    // Info.plist and AndroidManifest.xml; absent otherwise so no other app's id moves.
    if matches!(module_platform, "ios" | "macos" | "android")
        && manifest
            .json
            .get("quiet_push_when_shown")
            .and_then(Value::as_bool)
            == Some(true)
    {
        inputs["quietPushWhenShown"] = Value::Bool(true);
    }
    let share_target = manifest.share_target_on(module_platform)?;
    let raw_share_target = manifest.json.get("share_target").filter(|t| !t.is_null());
    if platform == "android" {
        if let Some(schemes) = manifest.json.pointer("/open_url/schemes") {
            inputs["capabilities"]["openUrlSchemes"] = schemes.clone();
        }
        // @ref LLP 1163 D6 — an explicit adaptive launcher icon plate colour is
        // baked into the APK's resources; absent otherwise so no other app's id moves.
        if let Some(colour) = host.get("iconBackgroundColor").and_then(Value::as_str) {
            inputs["iconBackgroundColor"] = Value::String(colour.to_ascii_uppercase());
        }
        // Resource locale filters are compiled into the APK/AAB; absent otherwise so no other app's id moves.
        if let Some(locales) = host.get("locales") {
            inputs["androidLocales"] = locales.clone();
        }
        if raw_share_target.is_some() && share_target.is_none() {
            inputs["shareTarget"] = Value::Bool(false);
        }
    }
    // A variant's base identity, which a Rust source naming its own id names
    // (LLP 1030.008 D2); absent otherwise, so no other app's id moves.
    if let Some(variant) = manifest.json.get("variant") {
        inputs["variant"] = variant.clone();
    }
    if matches!(platform, "macos" | "ios") {
        // Absent `shareTarget` keeps origin/main's meaning on every target (none on Apple,
        // default registration on Android): `hosts` changes compatibility only when it excludes
        // `ios`/`macos` (dropping `shareTarget`) or `android` (recording `shareTarget: false`),
        // and leaves `tvos`/`watchos` on their base encoding (LLP 1133.024 D1).
        let effective = if matches!(module_platform, "ios" | "macos") {
            share_target
        } else {
            raw_share_target
        };
        if let Some(target) = effective {
            inputs["shareTarget"] = Value::Bool(true);
            if target.get("claim").and_then(Value::as_str) == Some("acknowledged") {
                inputs["shareTargetClaim"] = Value::String("acknowledged".into());
            }
        }
        if let Some(handlers) = manifest.json.get("protocol_handlers") {
            if !handlers.as_array().is_some_and(Vec::is_empty) {
                inputs["protocolHandlers"] = handlers.clone();
            }
        }
    }
    // @ref LLP 1163.000 D2 — the alternate icons' names, in their order, are
    // the iOS binary's: a plan never reaches a binary with another roster.
    // Their art is the binary's alone, so it is not an input here.
    // tvOS and watchOS bake as iOS but build no alternate (§7).
    if platform == "ios" && !target.contains("-tvos") && !target.contains("-watchos") {
        let names: Vec<&str> = (manifest.json.get("alternate_icons"))
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(|i| i["name"].as_str()).collect())
            .unwrap_or_default();
        if !names.is_empty() {
            inputs["alternateIcons"] = json!(names);
        }
    }
    if platform != "web" {
        let base = manifest
            .json
            .pointer("/host/web/base")
            .and_then(Value::as_str)
            .unwrap_or("/");
        let origin = manifest.json.pointer("/app/origin").and_then(Value::as_str);
        if let (true, Some(origin)) = (base != "/", origin) {
            inputs["webMount"] = serde_json::json!({"origin": origin, "base": base});
        }
        // The web popup's moved return, which the runner keeps from every native carrier (`Delivery::web_callback`).
        let page = manifest
            .json
            .pointer("/host/web/authCallback")
            .and_then(Value::as_str);
        if let (Some(origin), Some(page)) = (origin, page) {
            inputs["webAuthCallback"] =
                Value::String(format!("{}{page}", origin.trim_end_matches('/')));
        }
    }
    if let Some(links) = crate::links::claims(&manifest.json, platform) {
        inputs["links"] = links;
    }
    // Linux and Windows have no bundle beside the executable. Their pickers
    // read the declared file types from the compatibility metadata the binary
    // already carries (LLP 1030 D2; LLP 1069.010 D2; LLP 1173 D1).
    if matches!(platform, "linux" | "windows") && !target.contains("android") {
        if let Some(handlers) = manifest.json.get("file_handlers") {
            if !handlers.as_array().is_some_and(Vec::is_empty) {
                inputs["fileHandlers"] = handlers.clone();
            }
        }
    }
    // The icon's menu each native binary carries (LLP 1133.023 D3): iOS's
    // Info.plist, Android's `shortcuts.xml`, the Mac's Dock menu, Windows'
    // jump list and Linux's desktop entry read it from the build.
    if platform != "web" {
        if let Some(shortcuts) =
            (manifest.json.get("shortcuts")).filter(|s| s.as_array().is_some_and(|s| !s.is_empty()))
        {
            inputs["shortcuts"] = shortcuts.clone();
        }
    }
    widgets::apply(&mut inputs, manifest, module_platform)?;
    let activities = manifest.live_activities()?;
    if !activities.is_empty() {
        inputs["liveActivities"] = json!(activities.iter().map(|a| json!({
            "kind":a.kind, "title":a.title, "description":a.description, "push":a.push, "frequent":a.frequent
        })).collect::<Vec<_>>());
    }
    // Which GPU artifact owns which surface (LLP 1009 D6): the manifest's
    // modules, bound into the cohort — a routing change is a new binary. An
    // app with one artifact carries no key, so its id and bytes are as before.
    let modules = contract::package_gpu::modules(app_dir, &manifest.json, module_platform)?;
    if modules.as_object().is_some_and(|m| !m.is_empty()) {
        inputs["gpuModules"] = modules;
    }
    // A native TypeScript module runs on the binary's prelude: what it may
    // ask of it is identity. Only apps with one carry the key, so no other
    // app's id moves.
    if hermes {
        inputs["typescriptRuntime"] = json!(TYPESCRIPT_RUNTIME);
    }
    // The data crate the manifest names (LLP 1153.003 D2), which an entry's
    // source must be (`contract::rust_entry`). Only apps that name one carry
    // the key, so no other app's id moves.
    if let Some(data) = manifest.rust_data()? {
        inputs["rustData"] = json!({ "crate": data.krate, "type": data.ty, "source": data.source });
    }
    let id = compatibility_digest(&inputs);
    let version = |name: &str, default: &str| match std::env::var(name) {
        Ok(value) => Ok(value),
        Err(std::env::VarError::NotPresent) => Ok(default.to_string()),
        Err(_) => Err(format!("{name} is not UTF-8")),
    };
    Ok(Compat {
        id,
        inputs,
        channel,
        origin,
        activate: manifest.activate(),
        check_interval: manifest
            .json
            .pointer("/deploy/check/interval")
            .and_then(Value::as_number)
            .filter(|interval| interval.as_f64().is_some_and(|i| i.is_finite() && i > 0.0))
            .cloned(),
        target: target.into(),
        embedded: json!({ "trust": trust,
            "version": version("EXACT_VERSION", "0.1.0")?,
            "buildNumber": version("EXACT_BUILD_NUMBER", "1")? }),
        reach: serde_json::Value::Null,
        painter: manifest.painter(platform)?,
        window_controls_overlay: platform == "windows"
            && manifest
                .json
                .get("display_override")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .find(|mode| {
                    matches!(
                        *mode,
                        "window-controls-overlay" | "standalone" | "minimal-ui" | "browser"
                    )
                })
                == Some("window-controls-overlay"),
        game: manifest
            .json
            .get("game")
            .is_some_and(serde_json::Value::is_object),
        host_work: false,
        data_crate_replay,
    })
}

/// `EXACT_ABI_VERSION` from the C header.
fn abi_version() -> Result<u32, String> {
    ABI_HEADER
        .lines()
        .find_map(|l| l.trim().strip_prefix("#define EXACT_ABI_VERSION"))
        .and_then(|rest| rest.trim().parse().ok())
        .ok_or_else(|| "exact.h declares no EXACT_ABI_VERSION".to_string())
}

/// The executors the app's composition links (LLP 1029 D2): the native
/// crate always; an `app.ts` uses the browser on web, Hermes on native;
/// wasmi iff the native host crate names `Swappable`.
fn executors(app_dir: &Path, platform: &str) -> Vec<String> {
    let mut out = vec!["native".to_string()];
    if app_dir.join("app.ts").exists() {
        out.push(
            if platform == "web" {
                "browser"
            } else {
                "hermes"
            }
            .into(),
        );
    }
    let platform_host = app_dir.join(platform).join("src/lib.rs");
    let host = if platform_host.is_file() {
        platform_host
    } else {
        app_dir.join("apple/src/lib.rs")
    };
    if platform != "web" && std::fs::read_to_string(host).is_ok_and(|s| s.contains("Swappable")) {
        out.push("wasmi".into());
    }
    out.sort();
    out
}

/// The convention-defined iOS notification service target and its complete
/// source identity. Other Apple hosts neither advertise nor package it.
fn notification_service(
    app_dir: &Path,
    platform: &str,
    target: &str,
) -> Result<serde_json::Value, String> {
    let selected = std::env::var("EXACT_APPLE_EXTENSIONS").ok();
    if std::env::var_os("OUT_DIR").is_some() {
        crate::cargo_line!("cargo:rerun-if-env-changed=EXACT_APPLE_EXTENSIONS");
    }
    if platform != "ios" || target.contains("-tvos") || target.contains("-watchos") {
        return Ok(serde_json::Value::Null);
    }
    if selected
        .as_deref()
        .is_some_and(|kinds| !kinds.split(',').any(|kind| kind == "notifications"))
    {
        return Ok(serde_json::Value::Null);
    }
    let dir = app_dir.join("modules/apple/notification-service");
    let directory_exists = match std::fs::metadata(&dir) {
        Ok(metadata) => metadata.is_dir(),
        Err(error) if notification_service_is_absent(&error) => false,
        Err(error) => return Err(format!("modules/apple/notification-service: {error}")),
    };
    if let Some(out) = std::env::var_os("OUT_DIR") {
        if let Some(path) = crate::receipt::watch::notification_service_tree(
            &dir,
            &[PathBuf::from(out)],
            selected.as_deref(),
            platform,
            target,
        ) {
            crate::cargo_line!("cargo:rerun-if-changed={}", path.display());
        }
    }
    if !directory_exists {
        return Ok(serde_json::Value::Null);
    }
    for name in [
        "modules",
        "modules/apple",
        "modules/apple/notification-service",
    ] {
        match std::fs::symlink_metadata(app_dir.join(name)) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(format!(
                    "{name}: is a symbolic link; notification service sources cannot be symbolic links"
                ));
            }
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Ok(serde_json::Value::Null),
            Err(error) => return Err(format!("{name}: {error}")),
        }
    }
    let (tree, files) = notification_service_identity(&dir)?;
    Ok(serde_json::json!({
        "bundleSuffix": "notifications",
        "bundleName": "ExactNotificationService",
        "principalClass": "ExactNotificationService.NotificationService",
        "tree": tree,
        "files": files,
    }))
}

fn notification_service_is_absent(error: &std::io::Error) -> bool {
    if matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    ) {
        return true;
    }
    #[cfg(target_vendor = "apple")]
    if error.raw_os_error() == Some(62) {
        return true;
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    if error.raw_os_error() == Some(40) {
        return true;
    }
    false
}

/// Swift sources anywhere below the convention root and its one top-level
/// privacy manifest, ordered by the UTF-8 bytes of their `/`-joined names.
/// Links are refused instead of acquiring source bytes from outside the app.
fn notification_service_identity(dir: &Path) -> Result<(String, Vec<serde_json::Value>), String> {
    let mut paths = Vec::new();
    walk_notification_service(dir, dir, &mut paths)?;
    paths.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut tree = Sha256::new();
    let mut files = Vec::with_capacity(paths.len());
    for (name, path) in paths {
        let bytes = std::fs::read(&path).map_err(|e| format!("{name}: {e}"))?;
        tree.update(name.as_bytes());
        tree.update([0]);
        tree.update((bytes.len() as u64).to_le_bytes());
        tree.update(&bytes);
        files.push(serde_json::json!({
            "path": name,
            "sha256": hex(&Sha256::digest(&bytes)),
        }));
    }
    Ok((hex(&tree.finalize()), files))
}

/// A path relative to `root`, joined with `/` regardless of host separator.
fn canonical_relative(root: &Path, path: &Path) -> Result<String, String> {
    path.strip_prefix(root)
        .expect("a read_dir child stays below its root")
        .components()
        .map(|part| part.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| format!("{} contains a non-UTF-8 source name", path.display()))
        .map(|parts| parts.join("/"))
}

fn walk_notification_service(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = entry.path();
        let name = entry.file_name().into_string().map_err(|name| {
            format!(
                "{} contains a non-UTF-8 source name",
                name.to_string_lossy()
            )
        })?;
        if name.starts_with('.') || name == "target" {
            continue;
        }
        let relative = canonical_relative(root, &path)?;
        let kind = entry.file_type().map_err(|e| format!("{relative}: {e}"))?;
        if kind.is_symlink() {
            return Err(format!(
                "{relative} is a symbolic link; notification service sources cannot be symbolic links"
            ));
        }
        if kind.is_dir() {
            walk_notification_service(root, &path, out)?;
        } else if kind.is_file() {
            if !relative.ends_with(".swift") && relative != "PrivacyInfo.xcprivacy" {
                return Err(format!(
                    "{relative} is an unsupported notification service resource; use Swift sources and a top-level PrivacyInfo.xcprivacy"
                ));
            }
            out.push((relative, path));
        } else {
            return Err(format!(
                "{relative} is not a regular notification service source file"
            ));
        }
    }
    Ok(())
}

/// The data crate's source-input digest (LLP 1030 D3a): its tree, the trees
/// of the path crates it is built from, the lockfile or what of it the crate
/// links (LLP 1030.007 D3; no tree counts the lock again), the toolchain —
/// never its compiled output, which a `wasm32` build can keep while the
/// native build moved. It reads every arm of a `cfg(target_*)` branch, so the
/// bake need not refuse one (LLP 1030 D3a, amended 2026-11-12). The crate is
/// the one beside app.json that `rust.data` names, else `data/` (LLP 1030.007
/// D3). A `data/` without a `Cargo.toml` is no crate: TypeScript modules there
/// are the bundle's, and an edit to them is an update, not a new cohort.
fn data_crate(
    app_dir: &Path,
    named: Option<&str>,
    platform: &str,
    target: &str,
    host_spec: HostSpec<'_>,
) -> Result<(serde_json::Value, DataCrateReplay), String> {
    let dir = named
        .and_then(|name| resolve_named_data_crate(app_dir, name, platform, host_spec.crate_name))
        .unwrap_or_else(|| app_dir.join("data"));
    if !dir.join("Cargo.toml").is_file() {
        return Ok((serde_json::Value::Null, DataCrateReplay::default()));
    }
    // Resolving a workspace that has no lock yet writes one, which
    // `lockfile()` may then pick.
    let picked = lockfile(app_dir);
    let found = path_crates_in(
        &dir,
        app_dir,
        platform,
        host_spec.crate_name,
        picked.as_deref(),
    )?;
    let (dependencies, resolved, host_ws) = (found.crates, found.meta, found.host_ws);
    let lock = picked.or_else(|| lockfile(app_dir));
    let lock = lock.as_deref();
    let (tree, files) = tree_digest(&dir, lock)?;
    let watch = std::env::var_os("OUT_DIR").is_some();
    if watch {
        crate::cargo_line!("cargo:rerun-if-changed={}", dir.display());
    }
    let mut trees = std::collections::BTreeMap::<String, Vec<String>>::new();
    for (name, path) in dependencies {
        if watch {
            crate::cargo_line!("cargo:rerun-if-changed={}", path.display());
        }
        trees
            .entry(name)
            .or_default()
            .push(tree_digest(&path, lock)?.0);
    }
    // Two path crates can share a package name (two versions; one Cargo
    // left out of the resolve). Each tree counts, in digest order, so the id
    // does not depend on where the crates are.
    let crates: serde_json::Map<_, _> = trees
        .into_iter()
        .map(|(name, mut trees)| {
            trees.sort();
            let value = match trees.as_slice() {
                [tree] => serde_json::Value::from(tree.as_str()),
                _ => serde_json::Value::from(trees),
            };
            (name, value)
        })
        .collect();
    let load = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    let bytes = lock.map(load).transpose()?;
    let resolution = resolve_data_crate_closure(
        &resolved,
        app_dir,
        &dir,
        (platform, target),
        host_spec,
        lock,
        bytes.as_deref(),
        host_ws.as_deref(),
    )?;
    let toolchain = toolchain().map_or(serde_json::Value::Null, serde_json::Value::String);
    let mut identity = serde_json::json!({ "tree": tree, "files": files, "toolchain": toolchain });
    let replay = resolution.apply(&mut identity, bytes.as_deref());
    // Only a crate with path dependencies carries the key, so the ids of the
    // others are as they were.
    if !crates.is_empty() {
        identity["crates"] = serde_json::Value::Object(crates);
    }
    Ok((identity, replay))
}

/// The digest of every file under `dir` but `lock` and how many there are.
fn tree_digest(dir: &Path, lock: Option<&Path>) -> Result<(String, usize), String> {
    let (tree, files) = tree_identity(dir, lock)?;
    Ok((tree, files.len()))
}

/// Every file under `dir` but `lock`, ordered by the UTF-8 bytes of its
/// `/`-joined relative path so the digest does not vary by host path separator.
fn tree_identity(
    dir: &Path,
    lock: Option<&Path>,
) -> Result<(String, Vec<(String, PathBuf)>), String> {
    let lock = lock.and_then(|lock| lock.canonicalize().ok());
    let mut files = Vec::new();
    walk(dir, dir, lock.as_deref(), &mut files)?;
    files.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut h = Sha256::new();
    for (name, path) in &files {
        let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
        h.update(name.as_bytes());
        h.update([0]);
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(&bytes);
    }
    Ok((hex(&h.finalize()), files))
}

/// The toolchain's version line (`$RUSTC --version`), asked once per process and per
/// `RUSTC`: a process computes many ids, and a compiler does not change under it.
fn toolchain() -> Option<String> {
    static ASKED: std::sync::Mutex<Vec<(String, Option<String>)>> =
        std::sync::Mutex::new(Vec::new());
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, version)) = asked.iter().find(|(name, _)| *name == rustc) {
        return version.clone();
    }
    let version = std::process::Command::new(&rustc)
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    asked.push((rustc, version.clone()));
    version
}

/// Every file under `root` as `(relative, path)` pairs with `/`-joined
/// relative names, skipping a `target` directory (a crate built in place), dot
/// files, nested packages (`Cargo.toml`, matching `cargo package`), and `lock`.
fn walk(
    root: &Path,
    dir: &Path,
    lock: Option<&Path>,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "target" {
            continue;
        }
        let skipped = name == "Cargo.lock"
            && lock.is_some_and(|lock| path.canonicalize().is_ok_and(|at| at == lock));
        if path.is_dir() {
            if !path.join("Cargo.toml").is_file() {
                walk(root, &path, lock, out)?;
            }
        } else if !skipped {
            out.push((canonical_relative(root, &path)?, path));
        }
    }
    Ok(())
}

/// `[package] name` of a Cargo manifest, read without a TOML parser, a
/// comment after the header or the name left out as Cargo leaves it.
pub(crate) fn package_name(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines().map(str::trim) {
        // A package name holds no `#` or quote, so a comment ends at either.
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.starts_with('[') {
            in_package = line.split_whitespace().collect::<String>() == "[package]";
        } else if in_package {
            let value = line
                .strip_prefix("name")
                .and_then(|rest| rest.trim_start().strip_prefix('='));
            if let Some(value) = value {
                let value = value.trim().trim_start_matches(['"', '\'']);
                return Some(
                    value
                        .split(['"', '\''])
                        .next()
                        .unwrap_or_default()
                        .to_string(),
                );
            }
        }
    }
    None
}

/// The lock the data crate is built against: the app's own workspace's,
/// else the generated workspace's (`.exact/shells/Cargo.lock`, which an app
/// outside exact2 builds against), else the nearest one above the app.
pub(crate) fn lockfile(app_dir: &Path) -> Option<PathBuf> {
    let generated = app_dir.join(".exact/shells/Cargo.lock");
    if !app_dir.join("Cargo.lock").is_file() && generated.is_file() {
        return Some(generated);
    }
    let mut dir = app_dir.canonicalize().ok()?;
    loop {
        let candidate = dir.join("Cargo.lock");
        if candidate.is_file() {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

#[path = "compat_util.rs"]
mod util;
use util::gpu_surfaces;
pub(crate) use util::{canonical, hex};

#[cfg(test)]
#[path = "compat_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "compat_faces_tests.rs"]
mod faces_tests;

#[cfg(test)]
#[path = "compat_notification_service_tests.rs"]
mod notification_service_tests;

#[cfg(test)]
#[path = "compat_alternate_icons_tests.rs"]
mod alternate_icons_tests;
#[cfg(test)]
#[path = "compat_file_handlers_tests.rs"]
mod file_handlers_tests;
#[cfg(test)]
#[path = "compat_listed_tests.rs"]
mod listed_tests;
#[cfg(test)]
#[path = "compat_share_target_tests.rs"]
mod share_target_tests;
#[cfg(test)]
#[path = "compat_viewport_tests.rs"]
mod viewport_tests;
#[cfg(test)]
#[path = "compat_watch_sync_tests.rs"]
mod watch_sync_tests;
#[cfg(test)]
#[path = "compat_windows_tests.rs"]
mod windows_tests;

#[cfg(test)]
#[path = "compat_signing_tests.rs"]
mod signing_tests;

#[cfg(test)]
#[path = "compat_push_tests.rs"]
mod push_tests;
