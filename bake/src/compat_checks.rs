//! Plan-level compatibility checks shared across `bake` (scroll commands, listed inputs,
//! and Mac App Store store-level selection).

use contract::Manifest;
use std::path::Path;

/// Refuses `-exact-control-size` on controls a native host does not present:
/// `input type="file"` on Apple hosts and `input type="color"` on all non-web
/// hosts (LLP 1069.011.001 D8).
pub(crate) fn check_control_size<'a>(
    app: &Path,
    platform: &str,
    plans: impl IntoIterator<Item = &'a exact_plan::Plan>,
) -> Result<(), String> {
    if platform == "web" {
        return Ok(());
    }
    let apple = matches!(platform, "ios" | "macos" | "tvos" | "watchos" | "apple");
    let (mut file, mut color) = (false, false);
    for plan in plans {
        file |= apple && exact_runner::uses::file_input_uses_control_size(plan);
        color |= exact_runner::uses::color_input_uses_control_size(plan);
    }
    let mut errs = Vec::new();
    if file {
        errs.push(format!(
            "{}: {platform} does not support `-exact-control-size` on `input type=\"file\"` (Apple hosts present no control for file inputs)",
            app.display()
        ));
    }
    if color {
        errs.push(format!(
            "{}: {platform} does not support `-exact-control-size` on `input type=\"color\"` (native hosts present no color well)",
            app.display()
        ));
    }
    errs.is_empty().then_some(()).ok_or_else(|| errs.join("\n"))
}

/// Refuses a plan that uses a command or SVG interaction this host does not
/// run (`scrollBy(x, y)` on watchOS, LLP 1010 §6.5; SVG shape `focus`,
/// `blur` and `tabindex` on watchOS, LLP 1055.000 D17).
pub(crate) fn refuse_unrun_commands<'a>(
    plans: impl IntoIterator<Item = &'a exact_plan::Plan>,
    platform: &str,
    target: &str,
) -> Result<(), String> {
    let watch = platform == "watchos" || target.contains("watchos");
    if !watch {
        return Ok(());
    }
    let (mut scroll, mut svg_focus) = (false, false);
    for plan in plans {
        scroll |= exact_runner::uses::runs_document_scroll_by(plan);
        svg_focus |= exact_runner::uses::svg_element_uses_focus(plan);
    }
    let mut errs = Vec::new();
    if scroll {
        errs.push("`scrollBy(x, y)` is unavailable on watchOS");
    }
    if svg_focus {
        errs.push("`focus`, `blur` and `tabindex` on SVG elements are unavailable on watchOS (LLP 1055.000 D17)");
    }
    errs.is_empty().then_some(()).ok_or_else(|| errs.join("\n"))
}

/// Whether a plan that ships lists the input kinds that admit a name (LLP 1133.002 D14). Each
/// plan comes with the file a refusal names. The web has no listed input, so a web build that
/// is not a snapshot bake refuses one.
pub(crate) fn check_listed_input<'a>(
    platform: &str,
    plans: impl IntoIterator<Item = (impl std::fmt::Display, &'a exact_plan::Plan)>,
) -> Result<bool, String> {
    let web = platform == "web" && std::env::var("EXACT_BAKE_SNAPSHOT").as_deref() != Ok("1");
    let mut listed = false;
    for (file, plan) in plans {
        let Some(m) =
            exact_runner::runner::scan_listed(plan).map_err(|e| format!("{file}: {e}"))?
        else {
            continue;
        };
        if web {
            return Err(format!(
                "{file}: [web-listed-input] `{m}` declares a listed `origin.input`, which is unavailable on the web"
            ));
        }
        listed = true;
    }
    Ok(listed)
}

/// `deploy.store.<platform>`, but `"0"` for a Mac App Store build (`EXACT_APPSTORE`,
/// which `host/apple/build.mjs --appstore` sets): App Review Guideline 2.4.5(vii)
/// allows updates only through the store, so it links no update store and app.json
/// keeps its value for the Developer ID build (LLP 1030.005 D3).
pub(crate) fn store_level(manifest: &Manifest, platform: &str) -> String {
    let appstore = std::env::var_os("EXACT_APPSTORE").is_some_and(|v| v == "1");
    store_level_of(manifest, platform, appstore)
}

/// [`store_level`] with the Mac App Store build's switch given.
pub(crate) fn store_level_of(manifest: &Manifest, platform: &str, appstore: bool) -> String {
    if appstore && platform == "macos" {
        return "0".into();
    }
    manifest.store(platform)
}
