//! What a build script tells Cargo to watch for a Contract entry.

use crate::{source_graph, SourceGraph};
use std::path::Path;

/// [`watch_sources`], for a build script that does not need the graph.
pub fn rerun_if_changed(path: &Path) {
    watch_sources(path);
}

/// Run a native Cargo bake's compilation while scanning its sources when requested.
#[doc(hidden)]
pub fn watch_native_build<T>(
    path: &Path,
    parallel: bool,
    compile: impl FnOnce() -> T,
) -> (SourceGraph, T) {
    let watch = || watch_sources(path);
    if !parallel || crate::sources::has_source_text_overrides() {
        return (watch(), compile());
    }
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn_scoped(scope, watch);
        let Ok(worker) = worker else {
            return (watch(), compile());
        };
        let compiled = compile();
        let graph = worker
            .join()
            .unwrap_or_else(|error| std::panic::resume_unwind(error));
        (graph, compiled)
    })
}

/// For a build script: `cargo:rerun-if-changed` for every source compiling
/// `path` reads, and each package's `package.json` (LLP 1091 D10), so an
/// edit to a used file or a library rebuilds the plan, not only an edit to
/// the root. Returns the graph it watched, so a receipt lists the same sources.
pub fn watch_sources(path: &Path) -> SourceGraph {
    // The builder also detects restored bytes whose mtime predates the bake.
    println!("cargo:rerun-if-env-changed=EXACT_BAKE_INPUTS");
    println!("cargo:rerun-if-env-changed=EXACT_BAKE_PACKAGE_DIR");
    println!("cargo:rerun-if-changed={}", path.display());
    let graph = source_graph(path);
    for source in &graph.sources {
        if source.path.is_absolute() {
            println!("cargo:rerun-if-changed={}", source.path.display());
        }
    }
    // Cargo reruns a script whose path is missing on every build. The bake
    // builder tracks its selected package's optional designs by existence;
    // a linked bake records them before Cargo. Dependencies and direct Cargo
    // watch the existing parent so an unchanged package stays warm.
    let managed = std::env::var_os("EXACT_BAKE_PACKAGE_DIR")
        .zip(std::env::var_os("CARGO_MANIFEST_DIR"))
        .is_some_and(|(selected, current)| {
            std::fs::canonicalize(selected)
                .ok()
                .zip(std::fs::canonicalize(current).ok())
                .is_some_and(|(selected, current)| selected == current)
        });
    for consulted in graph.consulted.iter().filter(|path| path.exists()) {
        println!("cargo:rerun-if-changed={}", consulted.display());
    }
    // A nearer `node_modules` an install could create or fill: installing
    // edits the `package.json` and lockfile beside it, which exist.
    for consulted in graph.consulted.iter().filter(|path| !path.exists()) {
        // A package design or bundled SVG image not there yet.
        if consulted
            .extension()
            .is_some_and(|e| e == "forma" || e.eq_ignore_ascii_case("svg"))
        {
            println!(
                "cargo:metadata=exact-optional-input={}",
                consulted.display()
            );
            if !managed {
                if let Some(dir) = consulted.ancestors().skip(1).find(|dir| dir.is_dir()) {
                    println!("cargo:rerun-if-changed={}", dir.display());
                }
            }
            continue;
        }
        let Some(modules) = consulted
            .ancestors()
            .find(|a| a.file_name().is_some_and(|n| n == "node_modules"))
        else {
            continue;
        };
        for file in ["package.json", "bun.lock", "package-lock.json"] {
            let beside = modules.with_file_name(file);
            if beside.is_file() {
                println!("cargo:rerun-if-changed={}", beside.display());
            }
        }
    }
    graph
}
