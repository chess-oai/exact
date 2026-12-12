//! What a build script tells Cargo to watch for a Contract entry.

use crate::SourceGraph;
use contract_syntax::File;
use std::path::Path;
use std::sync::mpsc;

pub(super) type WatchOutput = mpsc::Sender<(File, Vec<String>)>;

/// A native build's optional link back to its Cargo input scan.
#[doc(hidden)]
pub struct NativeWatch<'a> {
    path: &'a Path,
    output: Option<WatchOutput>,
}

impl NativeWatch<'_> {
    /// Compile the watched entry as [`crate::compile_path_all_with_warnings`]
    /// does, reporting its image paths before pruning.
    pub fn compile(self, path: &Path, mapped: bool) -> crate::Warned {
        self.compile_for_target(path, None, mapped)
    }

    /// [`Self::compile`] with the bake's actual host `target` added to the
    /// warning target mask when known.
    pub fn compile_for_target(
        self,
        path: &Path,
        target: Option<&str>,
        mapped: bool,
    ) -> crate::Warned {
        let capture = (self.output)
            .filter(|_| same_entry(path, self.path))
            .map(crate::CompileCapture::Watch);
        crate::compile_path_all_warned_with(
            path,
            None,
            mapped,
            true,
            None,
            contract_lower::Profile::Web,
            target,
            capture,
        )
    }
}

// A development compile can name the canonical path to the watched entry.
fn same_entry(path: &Path, watch_path: &Path) -> bool {
    watch_path.symlink_metadata().is_ok_and(|m| m.is_file())
        && (path == watch_path || watch_path.canonicalize().is_ok_and(|entry| entry == path))
}

/// For a build script: a file read for its existence that is not there yet.
/// Cargo reruns a script whose path is missing on every build. The bake
/// builder tracks the selected package's optional inputs by existence; a
/// linked bake records them before Cargo. Dependencies and direct Cargo
/// watch the existing parent so an unchanged package stays warm.
pub fn rerun_if_appears(path: &Path) {
    let managed = std::env::var_os("EXACT_BAKE_PACKAGE_DIR")
        .zip(std::env::var_os("CARGO_MANIFEST_DIR"))
        .is_some_and(|(selected, current)| {
            std::fs::canonicalize(selected)
                .ok()
                .zip(std::fs::canonicalize(current).ok())
                .is_some_and(|(selected, current)| selected == current)
        });
    let mut stdout = std::io::stdout().lock();
    let _ = write_rerun_if_appears(path, managed, &mut stdout);
}

fn write_rerun_if_appears(
    path: &Path,
    managed: bool,
    out: &mut impl std::io::Write,
) -> std::io::Result<()> {
    writeln!(out, "cargo:rerun-if-env-changed=EXACT_BAKE_INPUTS")?;
    writeln!(out, "cargo:rerun-if-env-changed=EXACT_BAKE_PACKAGE_DIR")?;
    writeln!(
        out,
        "cargo:metadata=exact-optional-input={}",
        path.display()
    )?;
    if !managed {
        if let Some(dir) = path.ancestors().skip(1).find(|dir| dir.is_dir()) {
            writeln!(out, "cargo:rerun-if-changed={}", dir.display())?;
        }
    }
    Ok(())
}

/// [`watch_sources`], for a build script that does not need the graph.
pub fn rerun_if_changed(path: &Path) {
    watch_sources(path);
}

/// Run a native Cargo bake's compilation while scanning its sources when requested.
#[doc(hidden)]
pub fn watch_native_build<T>(
    path: &Path,
    parallel: bool,
    compile: impl for<'a> FnOnce(NativeWatch<'a>) -> T,
) -> (SourceGraph, T) {
    let ordinary = || watch_sources(path);
    let without_output = || NativeWatch { path, output: None };
    if !parallel || crate::sources::has_source_text_overrides() {
        return (ordinary(), compile(without_output()));
    }
    let (output, input) = mpsc::channel::<(File, Vec<String>)>();
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn_scoped(scope, move || {
                watch_graph(path, |raw| {
                    // The sender drops if checking fails or the caller compiles another entry.
                    if let Ok((file, paths)) = input.recv() {
                        if contract_syntax::inline::same_image_inputs(
                            raw,
                            &file,
                            contract_lower::tags::style,
                        ) {
                            return paths;
                        }
                    }
                    contract_lower::image_svg_paths(raw)
                })
            });
        let Ok(worker) = worker else {
            return (ordinary(), compile(without_output()));
        };
        let compiled = compile(NativeWatch {
            path,
            output: Some(output),
        });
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
    watch_graph(path, contract_lower::image_svg_paths)
}

fn watch_graph(path: &Path, images: impl FnOnce(&File) -> Vec<String>) -> SourceGraph {
    if !crate::manifest::cargo_directives_enabled() {
        return crate::graph_base_for(path, None, images)
            .map_or_else(|refused| *refused, |base| base.tail());
    }
    // The builder also detects restored bytes whose mtime predates the bake.
    println!("cargo:rerun-if-env-changed=EXACT_BAKE_INPUTS");
    println!("cargo:rerun-if-env-changed=EXACT_BAKE_PACKAGE_DIR");
    println!("cargo:rerun-if-changed={}", path.display());
    let graph = crate::graph_base_for(path, None, images)
        .map_or_else(|refused| *refused, |base| base.tail());
    for source in &graph.sources {
        if source.path.is_absolute() {
            println!("cargo:rerun-if-changed={}", source.path.display());
        }
    }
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
            rerun_if_appears(consulted);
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

#[cfg(test)]
mod tests {
    use super::write_rerun_if_appears;

    #[test]
    fn rerun_if_appears_watches_bake_env_and_omits_parent_when_managed() {
        let dir = std::env::temp_dir().canonicalize().unwrap();
        let missing = dir.join("exact-missing-optional-file.json");
        let mut managed = Vec::new();
        write_rerun_if_appears(&missing, true, &mut managed).unwrap();
        let managed = String::from_utf8(managed).unwrap();
        assert!(managed.contains("cargo:rerun-if-env-changed=EXACT_BAKE_INPUTS\n"));
        assert!(managed.contains("cargo:rerun-if-env-changed=EXACT_BAKE_PACKAGE_DIR\n"));
        assert!(managed.contains(&format!(
            "cargo:metadata=exact-optional-input={}\n",
            missing.display()
        )));
        assert!(!managed.contains("cargo:rerun-if-changed="));

        let mut unmanaged = Vec::new();
        write_rerun_if_appears(&missing, false, &mut unmanaged).unwrap();
        let unmanaged = String::from_utf8(unmanaged).unwrap();
        assert!(unmanaged.contains("cargo:rerun-if-env-changed=EXACT_BAKE_INPUTS\n"));
        assert!(unmanaged.contains("cargo:rerun-if-env-changed=EXACT_BAKE_PACKAGE_DIR\n"));
        assert!(unmanaged.contains(&format!("cargo:rerun-if-changed={}\n", dir.display())));
    }
}
