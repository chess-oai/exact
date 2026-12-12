//! Plan features only some targets honour, refused by name on the rest.
use exact_plan::EventKind::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const WATCH_ARIA_NUMBERS_REFUSAL: &str =
    "the watch driver does not report written ARIA positions or row counts; put it in the label text";

/// Refuses by name, on a target that cannot honour them, composition
/// handlers (refused on watchOS and non-GUI targets), box-built grid row
/// numbers (non-web), written ARIA positions or table row counts on watchOS
/// (LLP 1166.001 D3), and atoms in literal text (LLP 1045.000); returns
/// whether the plans bind a web-only grid row number.
pub(crate) fn check<'a>(
    app: &Path,
    platform: Option<&str>,
    target: &str,
    plans: impl IntoIterator<Item = &'a exact_plan::Plan>,
) -> Result<bool, String> {
    let comp_p = if target.contains("watchos") && platform != Some("web") {
        Some("watchos")
    } else if target.contains("android") && platform != Some("web") {
        Some("android")
    } else {
        platform
    };
    let non_web = platform != Some("web");
    let watch = non_web && (platform == Some("watchos") || target.contains("watchos"));
    let do_comp = comp_p.is_some_and(|p| {
        !matches!(
            p,
            "web" | "linux" | "windows" | "android" | "macos" | "ios" | "tvos" | "apple"
        )
    });
    let (mut comp, mut numbers, mut watch_numbers) = (
        BTreeSet::new(),
        BTreeMap::<_, BTreeSet<_>>::new(),
        BTreeSet::new(),
    );
    // Web and Apple (macOS, iOS, tvOS) support inline atoms on literal text;
    // watchOS, Linux, Windows, Android and other targets still refuse them.
    let plain_atoms_supported = if platform == Some("web") {
        true
    } else if platform == Some("watchos") || target.contains("watchos") {
        false
    } else if let Some(p) = platform.filter(|p| !p.is_empty()) {
        matches!(p, "macos" | "ios" | "tvos" | "apple")
    } else {
        target.starts_with("wasm32-")
            || target.contains("darwin")
            || target.contains("macos")
            || target.contains("ios")
            || target.contains("tvos")
    };
    let mut plain_atoms = false;
    for p in plans {
        plain_atoms |= !plain_atoms_supported && exact_runner::uses::uses_plain_atoms(p);
        let hs = p.handlers.iter().filter(|_| do_comp);
        let c = hs.filter(|h| matches!(h.event, Compositionend | Compositionstart));
        comp.extend(c.map(|h| h.event.name()));
        for (why, names) in exact_runner::uses::aria_numbers(p) {
            numbers.entry(why).or_default().extend(names);
        }
        if watch {
            watch_numbers.extend(exact_runner::uses::native_aria_numbers(p));
        }
    }
    let has_web_only = !numbers.is_empty();
    let join = |s: &BTreeSet<&str>| s.iter().copied().collect::<Vec<_>>().join(", ");
    let (app, mut errs) = (app.display(), Vec::new());
    if let (false, Some(p)) = (comp.is_empty(), comp_p) {
        errs.push(format!("{app}: {p} does not support {}", join(&comp)));
    }
    if (non_web && (has_web_only || !watch_numbers.is_empty())) || plain_atoms {
        let hosts = [
            "tvos", "watchos", "android", "ios", "macos", "darwin", "windows", "linux",
        ];
        let known = || hosts.into_iter().find(|p| target.contains(p));
        let who = (target.matches('-').count() >= 2)
            .then(known)
            .flatten()
            .or(platform.filter(|p| !p.is_empty()))
            .or_else(known)
            .map(|p| if p == "darwin" { "macos" } else { p })
            .or_else(|| (!target.is_empty()).then_some(target))
            .unwrap_or("non-web target");
        if plain_atoms {
            errs.push(format!(
                "{app}: {who} does not support `atoms` without `markup=\"markdown\"`"
            ));
        }
        for (why, names) in numbers.iter().filter(|_| non_web) {
            errs.push(format!(
                "{app}: {who} does not support {}: {why}",
                join(names)
            ));
        }
        if !watch_numbers.is_empty() {
            errs.push(format!(
                "{app}: {who} does not support {}: {WATCH_ARIA_NUMBERS_REFUSAL}",
                join(&watch_numbers)
            ));
        }
    }
    errs.is_empty()
        .then_some(has_web_only)
        .ok_or_else(|| errs.join("\n"))
}
