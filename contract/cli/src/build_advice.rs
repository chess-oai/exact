//! Compilation and advice share a loaded program while retaining separate diagnostics.

use crate::{
    app_root, compile_loaded, compile_path_warned, read_source, snapshot, sources, surface,
    CompileCapture, CompileError, SourceGraph, SurfaceFindings, Warned, WebJsCapture,
};
use contract_lower::Profile;
use contract_syntax::File;
use std::path::Path;

/// Where a warning stands among a build's: lowering's order
/// ([`contract_lower::warning_rank::rank`]), which also chose which warnings
/// its cap kept.
pub fn warning_rank(warning: &CompileError) -> u8 {
    contract_lower::warning_rank::rank(&warning.id, &warning.message)
}

/// A warning only the web's picture shows
/// ([`contract_lower::warning_rank::web_only`]).
pub fn web_only(warning: &CompileError) -> bool {
    contract_lower::warning_rank::web_only(&warning.id, &warning.message)
}

/// A warning that is information, not a problem
/// ([`contract_lower::warning_rank::information`]).
pub fn information(warning: &CompileError) -> bool {
    contract_lower::warning_rank::information(&warning.id)
}

/// [`web_only`] for a warning as it is said (`file:line:col warning [id] message`).
pub fn web_only_said(said: &str) -> bool {
    said.split_once(" warning [")
        .and_then(|(_, rest)| rest.split_once("] "))
        .is_some_and(|(id, message)| contract_lower::warning_rank::web_only(id, message))
}

/// The one line a build's text says for its [`web_only`] warnings, the
/// first as said and their number, at the first's place: the euxy port's
/// 21 of them buried the warnings above them. `contract build --json`
/// lists each.
pub fn web_only_line(first: &str, count: usize) -> String {
    let at = first.split_once(" warning [").map_or("", |(at, _)| at);
    let one = count == 1;
    format!(
        "{at} warning [lower-symbol-platform] {count} SF Symbol use{} draw{} blank on the web, here first: an icon token or a role draws on every host (`contract build --json` says each, and how)",
        if one { "" } else { "s" },
        if one { "s" } else { "" },
    )
}

/// Result of [`compile_web_js_details`]: the compiled plan and any graph or
/// snapshot entries collected from the same source load.
pub struct WebJsDetails {
    /// Compiled plan (with source map when requested) and sorted warnings.
    pub compiled: Warned,
    /// Source graph collected from the already-loaded sources when loading succeeded.
    pub graph: Option<SourceGraph>,
    /// Pre-compiled widget, live activity, and watch entries when `entry_app` matches `path`.
    pub entries: Option<Result<std::collections::BTreeMap<String, snapshot::Entry>, String>>,
}

impl WebJsCapture {
    pub(super) fn capture_entries(&mut self, path: &Path, file: File, sources: &sources::Sources) {
        let Some(app) = self.entry_app.as_deref() else {
            return;
        };
        let (Ok(root), Ok(entry)) = (app.canonicalize(), path.canonicalize()) else {
            return;
        };
        if root.join("app.contract") != entry {
            return;
        }
        let Ok(manifest) = crate::Manifest::read(app) else {
            return;
        };
        if !snapshot::has_entries(&manifest) {
            return;
        }
        let mut paths = sources.paths().to_vec();
        if let Some(first) = paths.first_mut() {
            *first = entry;
        }
        self.entries = Some(
            snapshot::compile_entries_loaded(app, &manifest, Some((file, paths))).map_err(
                |errors| {
                    errors
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("\n")
                },
            ),
        );
    }
}

/// Compile a web JS entry, capturing its source graph and snapshot entries from
/// the same source load so `exact-web-js` avoids re-loading the source graph.
pub fn compile_web_js_details(
    path: &Path,
    app: Option<&Path>,
    frame: Option<&Path>,
    mapped: bool,
    want_graph: bool,
    entry_app: Option<&Path>,
) -> WebJsDetails {
    let app = app.filter(|_| frame.is_none());
    let mut capture = WebJsCapture {
        want_graph,
        entry_app: entry_app.map(Path::to_path_buf),
        graph: None,
        images: None,
        entries: None,
    };
    let compiled = compile_path_all_warned_with(
        path,
        app,
        mapped,
        true,
        frame,
        Profile::Web,
        Some("web"),
        Some(CompileCapture::WebJs(&mut capture)),
    );
    WebJsDetails {
        compiled,
        graph: capture.graph,
        entries: capture.entries,
    }
}

/// Compile a web JS entry with warnings, using its frame or owning app when supplied.
pub fn compile_web_js(
    path: &Path,
    app: Option<&Path>,
    frame: Option<&Path>,
    mapped: bool,
) -> Warned {
    let app = app.filter(|_| frame.is_none());
    compile_path_all_warned_with(
        path,
        app,
        mapped,
        true,
        frame,
        Profile::Web,
        Some("web"),
        None,
    )
}

/// [`crate::compile_path_all_with_warnings`] for a bake targeting `target` (such as `"tvos"` or
/// `"ios"`), adding `target` to the manifest's warning target mask.
pub fn compile_path_for_target_with_warnings(path: &Path, target: &str, mapped: bool) -> Warned {
    compile_path_all_warned_with(
        path,
        None,
        mapped,
        true,
        None,
        Profile::Web,
        Some(target),
        None,
    )
}

/// [`crate::compile_path_all_with_warnings`] for an entry belonging to `app` (such as
/// a nested `--contract views/detail.contract`): the manifest is read from
/// `app`, never from an `app.json` beside the entry file.
pub fn compile_path_in_app_with_warnings(path: &Path, app: &Path, mapped: bool) -> Warned {
    compile_path_all_warned_with(
        path,
        Some(app),
        mapped,
        true,
        None,
        Profile::Web,
        None,
        None,
    )
}

/// Compile the frame's component tree with the declarations and data of the app at `path`.
pub fn compile_frame_with_warnings(path: &Path, frame: &Path, mapped: bool) -> Warned {
    compile_path_all_warned_with(
        path,
        None,
        mapped,
        true,
        Some(frame),
        Profile::Web,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn compile_path_all_warned_with(
    path: &Path,
    app: Option<&Path>,
    mapped: bool,
    surfaces: bool,
    frame: Option<&Path>,
    profile: Profile,
    target: Option<&str>,
    capture: Option<CompileCapture<'_>>,
) -> Warned {
    let mut warned = Vec::new();
    let result = read_source(path).map_err(|e| vec![e]).and_then(|src| {
        compile_path_warned(
            path,
            &src,
            mapped,
            surfaces,
            profile,
            target,
            Some(&mut warned),
            frame,
            capture,
            app,
        )
    });
    warned.sort_by_key(warning_rank);
    (result, warned)
}

type Found<T> = Result<T, Vec<CompileError>>;

/// A compilation and the CLI's independent surface and clock advice.
pub struct Advised {
    /// The plan or refusals, with lowering's warnings in rank order.
    pub compiled: Warned,
    /// Ranked warnings omitted from the text preview.
    pub omitted: usize,
    /// Surface findings, including whether their declaration is stale.
    pub surfaces: Found<SurfaceFindings>,
    /// Non-blocking resource clock warnings, absent when loading was refused.
    pub clocks: Vec<CompileError>,
}

/// Whether `a` and `b` name the same source file, handling relative paths,
/// symlinks, and unsaved `--stdin` paths whose parent directory exists.
fn same_entry_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (a.canonicalize(), b.canonicalize()) {
        return ca == cb;
    }
    let norm = |p: &Path| {
        let abs = if p.is_absolute() {
            p.to_path_buf()
        } else {
            std::env::current_dir().ok()?.join(p)
        };
        let parent = abs.parent()?.canonicalize().ok()?;
        Some(parent.join(abs.file_name()?))
    };
    norm(a).zip(norm(b)).is_some_and(|(na, nb)| na == nb)
}

/// The app's declared watch entry when `path` is that entry's source file.
fn watch_entry_for(root: &Path, path: &Path) -> Option<crate::manifest::WatchEntry> {
    let manifest = crate::Manifest::find(root).ok()??;
    let entry = manifest.watch().ok()??;
    same_entry_path(&root.join(&entry.source), path).then_some(entry)
}

/// Compile and collect CLI advice from one source load. Syntax refusals still
/// allow partial checking, but suppress advice about the incomplete program.
///
/// Under `Profile::Terminal` the plan is lowered for the terminal and says
/// `surface terminal` (LLP 1101.003 D9), and what the terminal profile
/// refuses (LLP 1101 D2) is a warning: this is `contract build --surface
/// terminal`, which measures a GUI source on the terminal host (LLP 1121
/// stage 11 C). A terminal entry compiles through
/// [`crate::compile_path_terminal`], which refuses it.
///
/// When `path` matches `app.json`'s `watch.source` (and `profile` is not
/// `Profile::Terminal`), lowering uses `Profile::Watch`, applies watch
/// admission (`watch::check` and `watch.component`) as refusals, and scopes
/// warnings to watchOS.
pub fn compile_path_advised(
    path: &Path,
    mapped: bool,
    profile: Profile,
    warning_limit: usize,
) -> Advised {
    let mut refused = sources::Refused::default();
    let loaded = read_source(path).map_err(|e| vec![e]).and_then(|src| {
        let root = app_root(path)?;
        let (file, sources) =
            sources::load_partial_with(path, &src, &root, Some(&root), &mut refused, None, None)?;
        Ok((root, file, sources))
    });
    let (root, file, sources) = match loaded {
        Ok(loaded) => loaded,
        Err(errors) => {
            let errors = refused.join::<()>(Err(errors)).unwrap_err();
            return Advised {
                surfaces: Err(errors.clone()),
                clocks: Vec::new(),
                compiled: (Err(errors), Vec::new()),
                omitted: 0,
            };
        }
    };
    let watch_entry = (profile != Profile::Terminal)
        .then(|| watch_entry_for(&root, path))
        .flatten();
    let profile = if watch_entry.is_some() {
        Profile::Watch
    } else {
        profile
    };
    let (surfaces, clocks) = if refused.errors.is_empty() {
        (
            surface_advice(&root, &file, &sources),
            clock_advice(&file, &sources),
        )
    } else {
        (Err(refused.errors.clone()), Vec::new())
    };
    let mut warnings = Vec::new();
    let mut watch_errors = Vec::new();
    if profile == Profile::Terminal {
        let unadmitted = crate::terminal::check(&file).err().unwrap_or_default();
        warnings.extend(unadmitted.into_iter().map(|e| CompileError {
            pass: "warning",
            ..sources.resolve(e)
        }));
    } else if profile == Profile::Watch && refused.errors.is_empty() {
        if let Err(unadmitted) = crate::watch::check(&file) {
            watch_errors.extend(unadmitted.into_iter().map(|e| sources.resolve(e)));
        }
        if let Some(entry) = &watch_entry {
            if let Err(err) = crate::watch::check_component(&file, path, entry) {
                watch_errors.push(err);
            }
        }
    }
    let manifest = if profile == Profile::Watch {
        crate::reach::ManifestScope::resolve(path, &root, Some(&root))
            .unwrap_or_else(|_| crate::reach::ManifestScope::main(&root))
    } else {
        crate::reach::ManifestScope::main(&root)
    };
    let selection = manifest.warning_selection(
        warning_limit,
        sources.texts.iter().map(AsRef::as_ref),
        profile,
        None,
    );
    let compiled = compile_loaded(
        path,
        &root,
        &manifest,
        &file,
        &sources,
        mapped,
        false,
        profile,
        Some((&selection, &mut warnings)),
        None,
        &mut refused,
    )
    .map(|(plan, sites)| (plan, sites.map(|s| crate::SourceMap::new(s, sources))));
    let compiled = match (watch_errors.is_empty(), compiled) {
        (true, res) => res,
        (false, Ok(_)) => Err(watch_errors),
        (false, Err(mut errs)) => {
            errs.extend(watch_errors);
            Err(CompileError::distinct(errs, usize::MAX))
        }
    };
    let mut omitted = selection.omitted();
    if !refused.errors.is_empty() {
        warnings.clear();
        omitted = 0;
    }
    let mut warnings = CompileError::distinct(warnings, usize::MAX);
    warnings.sort_by_key(warning_rank);
    Advised {
        compiled: (refused.join(compiled), warnings),
        omitted,
        surfaces,
        clocks,
    }
}

/// Surface findings for a complete program; unreadable sources or declarations refuse.
pub fn surface_findings(path: &Path) -> Found<SurfaceFindings> {
    let src = read_source(path).map_err(|e| vec![e])?;
    let root = app_root(path)?;
    let (file, sources) = sources::load(path, &src, &root)?;
    surface_advice(&root, &file, &sources)
}

fn surface_advice(root: &Path, file: &File, sources: &sources::Sources) -> Found<SurfaceFindings> {
    let findings = match surface::arguments(root).map_err(|e| vec![e])? {
        Some(declared) => contract_analyze::check_surface_arguments(file, &declared)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| sources.resolve(e.into()))
            .collect(),
        None => Vec::new(),
    };
    Ok(SurfaceFindings {
        findings,
        newer: surface::newer_rust(root),
    })
}

/// Non-blocking advice for resource arguments fed by a live frame clock.
/// Includes imported derives and functions, with the authored resource location.
pub fn resource_clock_warnings(path: &Path) -> Found<Vec<CompileError>> {
    let src = read_source(path).map_err(|e| vec![e])?;
    let root = app_root(path)?;
    let (file, sources) = sources::load(path, &src, &root)?;
    Ok(clock_advice(&file, &sources))
}

fn clock_advice(file: &File, sources: &sources::Sources) -> Vec<CompileError> {
    contract_analyze::resource_clock_warnings(file)
        .into_iter()
        .map(|e| sources.resolve(e.into()))
        .collect()
}

#[cfg(test)]
#[allow(dead_code)]
#[path = "../tests/it/scratch.rs"]
mod scratch;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advised_returns_the_plan_and_fresh_surface_findings_separately() {
        let dir =
            super::scratch::Scratch::new(format!("contract-advice-surface-{}", std::process::id()));
        std::fs::create_dir(dir.join(".shells")).unwrap();
        std::fs::write(
            dir.join(".shells/surfaces.json"),
            r#"{"world":[{"name":"seed"}]}"#,
        )
        .unwrap();
        let path = dir.join("app.contract");
        std::fs::write(
            &path,
            "component App\n  view\n    canvas surface=world(level=2)\n",
        )
        .unwrap();

        let advised =
            compile_path_advised(&path, false, Profile::Web, contract_lower::MAX_WARNINGS);
        assert!(advised.compiled.0.is_ok());
        let surfaces = advised.surfaces.unwrap();
        assert_eq!(surfaces.newer, None);
        assert_eq!(surfaces.findings.len(), 1);
        assert_eq!(surfaces.findings[0].id, "analyze-surface-arguments");
    }

    #[test]
    fn shared_loading_keeps_the_independent_passes_results() {
        let dir = super::scratch::Scratch::new(format!("contract-advice-{}", std::process::id()));
        let path = dir.join("app.contract");
        let diagnostics =
            |errors: &[CompileError]| errors.iter().map(CompileError::to_json).collect::<Vec<_>>();
        for source in [
            "component App\n  view\n    text \"ok\"\n",
            "shape Answer\n  n: number\ncomponent App\n  derive clock = performanceNow()\n  resource answer = query(clock) as shape Answer\n  view\n    text \"clock\"\n",
            "component App\n  state n = missing\n  view\n    text \"bad type\"\n",
            "component App\n  state n =\n  state m = missing\n  view\n    text \"partial\"\n",
            "use Missing from \"./absent.contract\"\ncomponent App\n  view\n    text \"missing file\"\n",
        ] {
            std::fs::write(&path, source).unwrap();
            sources::LOADS.with(|loads| loads.set(0));
            let advised = compile_path_advised(&path, true, Profile::Web, contract_lower::MAX_WARNINGS);
            assert_eq!(sources::LOADS.with(|loads| loads.get()), 1);
            let (compiled, warnings) = crate::compile_path_all_warned(&path, true);
            assert_eq!(diagnostics(&warnings), diagnostics(&advised.compiled.1));
            match (compiled, advised.compiled.0) {
                (Ok((plan, map)), Ok((shared, shared_map))) => {
                    let bytes = plan.encode();
                    assert_eq!(bytes, shared.encode());
                    assert_eq!(map.unwrap().json(&bytes), shared_map.unwrap().json(&bytes));
                }
                (Err(a), Err(b)) => assert_eq!(diagnostics(&a), diagnostics(&b)),
                _ => panic!("shared loading changed admission"),
            }
            match (surface_findings(&path), advised.surfaces) {
                (Ok(a), Ok(b)) => {
                    assert_eq!(a.newer, b.newer);
                    assert_eq!(diagnostics(&a.findings), diagnostics(&b.findings));
                }
                (Err(a), Err(b)) => assert_eq!(diagnostics(&a), diagnostics(&b)),
                _ => panic!("shared loading changed surface advice"),
            }
            assert_eq!(diagnostics(&resource_clock_warnings(&path).unwrap_or_default()), diagnostics(&advised.clocks));
        }
    }

    #[test]
    fn compile_web_js_details_loads_source_graph_once_with_exact_parity() {
        let dir =
            super::scratch::Scratch::new(format!("contract-webjs-details-{}", std::process::id()));
        std::fs::write(
            dir.join("app.json"),
            r#"{"name":"details","app":{"id":"dev.exact.details","name":"Details"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("leaf.contract"),
            "component Leaf\n  props\n    icon: string\n  view\n    image icon\n",
        )
        .unwrap();
        let path = dir.join("app.contract");
        std::fs::write(
            &path,
            "use Leaf from \"./leaf.contract\"\ncomponent App\n  view\n    column\n      Leaf(icon=\"assets/badge.svg\")\n      if false\n        Leaf(icon=\"assets/later.svg\")\n",
        )
        .unwrap();

        sources::LOADS.with(|loads| loads.set(0));
        std::fs::create_dir(dir.join("assets")).unwrap();
        std::fs::write(
            dir.join("assets/badge.svg"),
            r#"<svg viewBox="0 0 10 10"/>"#,
        )
        .unwrap();
        sources::IMAGE_SCANS.with(|count| count.set(0));
        let details = compile_web_js_details(&path, Some(&*dir), None, true, true, Some(&*dir));
        assert_eq!(sources::LOADS.with(|loads| loads.get()), 1);
        assert!(details.compiled.0.is_ok());
        let captured = details.graph.expect("source graph captured");
        let standalone = crate::source_graph(&path);
        assert_eq!(captured.sources, standalone.sources);
        assert_eq!(captured.packages, standalone.packages);
        assert_eq!(captured.consulted, standalone.consulted);
        assert_eq!(captured.looked_for, standalone.looked_for);
        assert_eq!(captured.listed, standalone.listed);
        assert!(captured
            .sources
            .iter()
            .any(|s| s.path.ends_with("assets/badge.svg")));
        assert!(captured
            .consulted
            .iter()
            .any(|p| p.ends_with("assets/later.svg")));
        assert_eq!(sources::IMAGE_SCANS.with(|count| count.get()), 0);

        // A refused edit must keep watching the same assets for the next save.
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("if false", "if 42");
        std::fs::write(&path, text).unwrap();
        let refused = compile_web_js_details(&path, Some(&*dir), None, true, true, None);
        assert!(refused.compiled.0.is_err());
        let graph = refused.graph.unwrap();
        assert_eq!(graph.sources, captured.sources);
        assert_eq!(graph.consulted, captured.consulted);
        assert_eq!(sources::IMAGE_SCANS.with(|count| count.get()), 1);
    }
}
