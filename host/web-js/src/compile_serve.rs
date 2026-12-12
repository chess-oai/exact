//! Shared `js` / `declarations` execution and resident `compile-serve` worker
//! for `exact-web-js`. Keeps the process, linked web capabilities, and
//! `contract` per-file AST parse cache warm across incremental web builds.

use crate::{
    at_source, drag_roles, dump_plan, emit, load_entries, modes, prepare_entries,
    refuse_web_listed, symbols, web_warnings, write_declarations, Entries, USAGE,
};
use std::{
    fmt::Write as _,
    io::{BufRead, Write},
    path::Path,
    process::ExitCode,
};

struct Output {
    stdout: String,
    stderr: String,
}

impl Output {
    fn new() -> Self {
        Self {
            stdout: String::new(),
            stderr: String::new(),
        }
    }

    fn fail(&mut self, msg: impl AsRef<str>) -> u8 {
        let _ = writeln!(self.stderr, "{}", msg.as_ref());
        1
    }
}

fn write_dev_sources(
    out: &str,
    path: &Path,
    app: Option<&Path>,
    frame: Option<&Path>,
    loaded_graph: Option<contract::SourceGraph>,
) {
    let mut graph = loaded_graph.unwrap_or_else(|| match frame {
        Some(frame) => contract::frame_source_graph(path, frame),
        None => contract::source_graph(path),
    });
    if let Some((dir, m)) = app.and_then(|d| Some((d, contract::Manifest::read(d).ok()?))) {
        let root = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        let main = root.join("app.contract");
        let need = (!m.widgets().unwrap_or_default().is_empty()
            || !m.live_activities().unwrap_or_default().is_empty())
            && (frame.is_some() || path.canonicalize().ok() != Some(main.clone()));
        let watch = m.watch().ok().flatten().map(|w| root.join(w.source));
        for p in watch.into_iter().chain(need.then_some(main)) {
            let g = contract::source_graph(&p);
            graph.consulted.push(p);
            graph.consulted.extend(g.consulted);
            graph.packages.extend(g.packages);
            graph.sources.extend(g.sources);
        }
    }
    let mut roots: Vec<String> = graph
        .packages
        .iter()
        .map(|package| package.root.display().to_string())
        // The nearest directory that exists, for a file looked for and
        // not found — but only inside a package or a `node_modules`: never
        // the app (already watched) or a directory above it.
        .chain(graph.consulted.iter().filter_map(|consulted| {
            let dir = consulted.ancestors().skip(1).find(|dir| dir.is_dir())?;
            let manifest = consulted.ends_with("package.json") && consulted.parent() == Some(dir);
            let inside = manifest
                || graph.packages.iter().any(|p| dir.starts_with(&p.root))
                || dir.components().any(|c| c.as_os_str() == "node_modules");
            inside.then(|| dir.display().to_string())
        }))
        .collect();
    roots.sort();
    roots.dedup();
    let mut shallow: Vec<(String, String)> = Vec::new();
    for consulted in &graph.consulted {
        if let Some(modules) = consulted
            .ancestors()
            .find(|a| a.file_name().is_some_and(|n| n == "node_modules"))
        {
            if let Some(parent) = modules.parent().filter(|p| !modules.exists() && p.is_dir()) {
                shallow.push((parent.display().to_string(), "node_modules".into()));
            }
        }
        for dir in consulted.ancestors().skip(1) {
            let link = std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink());
            if let (true, Some(parent), Some(name)) = (link, dir.parent(), dir.file_name()) {
                shallow.push((
                    parent.display().to_string(),
                    name.to_string_lossy().into_owned(),
                ));
            }
        }
    }
    shallow.sort();
    shallow.dedup();
    let sources: Vec<String> = graph
        .sources
        .iter()
        .filter(|s| s.path.is_absolute())
        .map(|s| s.path.display().to_string())
        .chain(graph.consulted.iter().map(|c| c.display().to_string()))
        .collect();
    let json = format!(
        "{}\n",
        serde_json::json!({"packages": roots, "shallow": shallow, "sources": sources})
    );
    let _ = std::fs::create_dir_all(out);
    let _ = std::fs::write(Path::new(out).join("dev-sources.json"), json);
}

fn run_compile(all: Vec<String>, warnings_whole: bool) -> (u8, Output) {
    let mut out_io = Output::new();
    let has = |f: &str| all.iter().any(|a| a == f);
    let opt = |f: &str| {
        all.iter()
            .position(|a| a == f)
            .and_then(|i| all.get(i + 1).cloned())
    };
    let (sites, app_types, web) = (has("--sites"), has("--app-types"), has("--web"));
    let (sizes, dev_reload) = (has("--sizes"), has("--dev-reload"));
    let app = opt("--app");
    let path_opt = |flag: &str, err: &mut String| -> Result<Option<std::path::PathBuf>, u8> {
        let Some(i) = all.iter().position(|a| a == flag) else {
            return Ok(None);
        };
        let Some(name) = all.get(i + 1).filter(|s| !s.starts_with("--")) else {
            let _ = writeln!(err, "{USAGE}");
            return Err(2);
        };
        if all[i + 2..].iter().any(|a| a == flag) {
            let _ = writeln!(err, "{USAGE}");
            return Err(2);
        }
        Ok(Some(std::path::PathBuf::from(name)))
    };
    let frame = match path_opt("--frame", &mut out_io.stderr) {
        Ok(v) => v,
        Err(code) => return (code, out_io),
    };
    let entries_root = match path_opt("--entries", &mut out_io.stderr) {
        Ok(v) => v,
        Err(code) => return (code, out_io),
    };
    let answers_path = match path_opt("--answers", &mut out_io.stderr) {
        Ok(v) => v,
        Err(code) => return (code, out_io),
    };
    let rust_sources = opt("--rust-sources")
        .map(|s| {
            serde_json::from_str::<Vec<String>>(&s).map_err(|e| format!("--rust-sources: {e}"))
        })
        .transpose();
    let mut skip = false;
    let args: Vec<String> = all
        .into_iter()
        .filter(|a| {
            let option = matches!(
                a.as_str(),
                "--app" | "--frame" | "--entries" | "--answers" | "--rust-sources"
            );
            let dropped = skip || option;
            skip = option;
            !dropped
                && !matches!(
                    a.as_str(),
                    "--sites" | "--dev-reload" | "--sizes" | "--app-types" | "--web"
                )
        })
        .collect();
    let (is_js, input, out, dump) = match args.as_slice() {
        [c, i, o, d] if (c == "js" || c == "declarations") && o == "-o" => (c == "js", i, d, false),
        [c, i, o, d, f] if c == "js" && o == "-o" && f == "--dump" => (true, i, d, true),
        _ => {
            let _ = writeln!(out_io.stderr, "{USAGE}");
            return (2, out_io);
        }
    };
    let path = Path::new(input);
    if frame.is_some() && path.file_name().is_none_or(|name| name != "app.contract") {
        let _ = writeln!(
            out_io.stderr,
            "--frame requires the owning app.contract as input"
        );
        return (2, out_io);
    }
    if entries_root.is_some() && !input.ends_with(".plan") {
        let _ = writeln!(out_io.stderr, "--entries requires a .plan input");
        return (2, out_io);
    }
    let a = app.as_deref().map(Path::new);
    let entry_app = a.or_else(|| {
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
        (path.file_name()? == "app.contract").then(|| dir.unwrap_or(Path::new(".")))
    });
    let mut map = None;
    let mut warned = Vec::new();
    let mut precompiled_entries = None;
    let want_dev_sources = is_js && dev_reload && !input.ends_with(".plan");
    let plan = if input.ends_with(".plan") {
        let meta = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(e) => return (out_io.fail(format!("{input}: {e}")), out_io),
        };
        if !meta.is_file() {
            return (
                out_io.fail(format!("{input}: expected a regular file")),
                out_io,
            );
        }
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => return (out_io.fail(format!("{input}: {e}")), out_io),
        };
        match exact_plan::Plan::decode(&bytes) {
            Ok(p) => p,
            Err(e) => {
                let stale = matches!(
                    e,
                    exact_plan::PlanError::FormatDigestMismatch { .. }
                        | exact_plan::PlanError::UnsupportedVersion(_)
                );
                let hint = if stale {
                    " (the plan was written by a compiler built from another plan format, often a stale target/debug/contract: `cargo build -p contract`, then write the plan again)"
                } else {
                    ""
                };
                return (out_io.fail(format!("{input}: {e}{hint}")), out_io);
            }
        }
    } else {
        let (compiled, warnings, loaded_graph) = if is_js {
            let details = contract::compile_web_js_details(
                path,
                a,
                frame.as_deref(),
                true,
                want_dev_sources,
                entry_app,
            );
            precompiled_entries = details.entries;
            (details.compiled.0, details.compiled.1, details.graph)
        } else {
            let (res, w) = match (frame.as_deref(), a) {
                (Some(f), _) => contract::compile_frame_with_warnings(path, f, true),
                (None, Some(a)) => contract::compile_path_in_app_with_warnings(path, a, true),
                (None, None) => contract::compile_path_all_with_warnings(path, true),
            };
            (res, w, None)
        };
        if want_dev_sources {
            write_dev_sources(out, path, a, frame.as_deref(), loaded_graph);
        }
        warned = warnings;
        match compiled {
            Ok((p, m)) => {
                if let Err(e) = contract::check(&p) {
                    return (
                        out_io.fail(m.map_or_else(
                            || format!("{input}: {e}"),
                            |m| m.bake_error(&e).to_string(),
                        )),
                        out_io,
                    );
                }
                map = m;
                p
            }
            Err(errors) => {
                for e in errors {
                    let _ = writeln!(out_io.stderr, "{e}{}", contract::excerpt(&e));
                }
                return (1, out_io);
            }
        }
    };
    let (from_plan, dir) = (input.ends_with(".plan"), Path::new(out));
    if !is_js {
        let loaded = web
            .then(|| refuse_web_listed(input, &plan))
            .transpose()
            .and_then(|_| {
                (web || a.is_some())
                    .then(|| load_entries(path, entries_root.as_deref(), entry_app, from_plan, web))
                    .transpose()
            });
        let entries = match loaded {
            Ok(entries) => entries,
            Err(m) => return (out_io.fail(m), out_io),
        };
        let res = rust_sources.and_then(|src| match (a.zip(entries), src) {
            (Some((a, entries)), s) => {
                let pending = (!from_plan)
                    .then(|| prepare_entries(dir, &entries))
                    .transpose()?;
                let rs = s.as_deref().unwrap_or(&[]);
                write_declarations(dir, input, Some(a), &plan, app_types, rs, &entries)?;
                if let Some(pending) = pending {
                    std::fs::write(dir.join("app.plan"), plan.encode())
                        .map_err(|e| e.to_string())?;
                    pending.write(dir)?;
                }
                Ok(())
            }
            (None, Some(_)) => Err("declarations requires --app <dir>".into()),
            (None, None) => Ok(()),
        });
        return match res {
            Ok(()) => (0, out_io),
            Err(e) => (out_io.fail(format!("app.contract.d.ts: {e}")), out_io),
        };
    }
    let (entries, pending) = match refuse_web_listed(input, &plan).and_then(|()| {
        let entries = match (from_plan, precompiled_entries, entry_app) {
            (false, Some(compiled), Some(app_dir)) => {
                let compiled = compiled?;
                for e in compiled.values() {
                    let source = app_dir.join(e.declaration.source());
                    refuse_web_listed(&source.display().to_string(), &e.plan)?;
                }
                Entries::Compiled(compiled)
            }
            _ => load_entries(path, entries_root.as_deref(), entry_app, from_plan, true)?,
        };
        let pending = (!from_plan)
            .then(|| prepare_entries(dir, &entries))
            .transpose()?;
        Ok((entries, pending))
    }) {
        Ok(v) => v,
        Err(m) => return (out_io.fail(m), out_io),
    };
    if dump {
        dump_plan(&plan);
    }
    let baked_answers = match answers_path.as_deref() {
        Some(path) => match std::fs::read(path)
            .map_err(|e| format!("{}: {e}", path.display()))
            .and_then(|bytes| contract::web_bake::BakedAnswers::decode(&bytes, &plan))
        {
            Ok(answers) => Some(answers),
            Err(e) => {
                let _ = writeln!(out_io.stderr, "{e}");
                return (1, out_io);
            }
        },
        None => None,
    };
    let _base_scale = crate::base_scale::keep(&plan);
    match emit::emit_with_answers(&plan, sites, dev_reload, baked_answers.as_ref()) {
        Ok(out_files) => {
            let put =
                |n: &str, b: &[u8]| std::fs::write(dir.join(n), b).map_err(|e| format!("{n}: {e}"));
            let wrote: Result<(), String> = (|| {
                write_declarations(dir, input, a, &plan, app_types, &[], &entries)
                    .map_err(|e| format!("app.contract.d.ts: {e}"))?;
                for (n, t) in [
                    ("app.js", &out_files.js),
                    ("paint.js", &out_files.paint),
                    ("app.css", &out_files.css),
                    ("names.js", &out_files.names),
                    ("pages.json", &out_files.pages),
                    ("nodes.json", &out_files.nodes),
                ] {
                    put(n, t.as_bytes())?;
                }
                if dev_reload {
                    let _every = modes::every(true);
                    put(
                        "dev-design.json",
                        modes::design(&plan).to_string().as_bytes(),
                    )?;
                }
                put("app.bind.plan", &plan.for_data_bind().encode())?;
                if let Some(pending) = pending {
                    let bytes = plan.encode();
                    put("app.plan", &bytes)?;
                    pending
                        .write(dir)
                        .map_err(|e| format!("entry plans: {e}"))?;
                    let map_path = dir.join("app.plan.map.json");
                    let _ = std::fs::remove_file(&map_path);
                    let _ = std::fs::remove_file(dir.join("plan-sources.json"));
                    if let Some(map) = &map {
                        let lookups = dir.join("contract-lookups.json");
                        let paths: Vec<_> = map
                            .resolution_paths()
                            .iter()
                            .map(|p| p.display().to_string())
                            .collect();
                        std::fs::write(&lookups, serde_json::json!(paths).to_string())
                            .map_err(|e| format!("{}: {e}", lookups.display()))?;
                        put("app.plan.map.json", map.json(&bytes).as_bytes())?;
                        let sources: Vec<_> = map
                            .source_digests()
                            .into_iter()
                            .map(|(p, d)| (p.to_string_lossy().into_owned(), d))
                            .collect();
                        put(
                            "plan-sources.json",
                            serde_json::json!(sources).to_string().as_bytes(),
                        )?;
                    }
                }
                put("symbol-roles.js", symbols::every().as_bytes())?;
                Ok(())
            })();
            if let Err(e) = wrote {
                return (out_io.fail(e), out_io);
            }
            use exact_runner::uses::{uses, Capability as C};
            let u = uses(&plan);
            let has_files =
                u.has(C::Picker) || u.has(C::Documents) || u.has(C::Share) || u.has(C::DragIn);
            for (n, on) in [
                ("files.flag", has_files),
                ("markdown.flag", out_files.markdown),
                ("motion.flag", out_files.motion),
                ("editor.flag", out_files.editor),
                ("flow.flag", out_files.flow),
            ] {
                if on {
                    let _ = std::fs::write(dir.join(n), "");
                }
            }
            for (n, on) in [
                ("wakelock.flag", exact_runner::wakelock::bound(&plan)),
                (
                    "orientationlock.flag",
                    exact_runner::wakelock::bound_prop(
                        &plan,
                        exact_kernel::PropId::Orientationlock,
                    ),
                ),
                ("sends.flag", !plan.mutations.is_empty()),
                ("dialogs.flag", out_files.dialogs),
            ] {
                let _ = std::fs::remove_file(dir.join(n));
                if on {
                    let _ = std::fs::write(dir.join(n), "");
                }
            }
            let _ = std::fs::remove_file(dir.join("sounds.flag"));
            if exact_runner::uses::runs_sounds(&plan) {
                let t: Vec<_> = plan
                    .sounds
                    .iter()
                    .map(|r| serde_json::json!([plan.str(r.src), r.frames, r.rate]))
                    .collect();
                let _ = std::fs::write(dir.join("sounds.flag"), serde_json::json!(t).to_string());
            }
            let _ = std::fs::remove_file(dir.join("modules.flag"));
            if !plan.package_extensions().is_empty() {
                let sources: Vec<&str> = plan
                    .modules
                    .iter()
                    .map(|m| plan.str(plan.sources[m.source.0 as usize].name))
                    .collect();
                let _ = std::fs::write(
                    dir.join("modules.flag"),
                    serde_json::json!({ "extensions": plan.package_extensions(), "sources": sources })
                        .to_string(),
                );
            }
            let _ = std::fs::remove_file(dir.join("drag.flag"));
            if u.has(C::DragOut) {
                let _ = std::fs::write(
                    dir.join("drag.flag"),
                    serde_json::json!({ "roles": drag_roles(&plan) }).to_string(),
                );
            }
            if !out_files.canvas2d.is_empty() {
                let names: Vec<_> = out_files.canvas2d.iter().map(String::as_str).collect();
                let _ = std::fs::write(dir.join("canvas2d.flag"), names.join("\n"));
            }
            let _ = std::fs::write(dir.join("navigation.flag"), out_files.navigation.join("\n"));
            let _ = std::fs::write(dir.join("input.flag"), out_files.input.join("\n"));
            if !out_files.preloads.is_empty() {
                let _ = std::fs::write(dir.join("preloads.html"), &out_files.preloads);
            }
            if let Some(meta) = &out_files.viewport {
                let _ = std::fs::write(dir.join("viewport.txt"), meta);
            }
            let _ = std::fs::write(dir.join("lang.txt"), plan.manifest_lang());
            let warned = web_warnings(std::mem::take(&mut warned));
            let (web, rest): (Vec<_>, Vec<_>) = warned
                .iter()
                .partition(|w| !warnings_whole && contract::web_only(w));
            for w in rest {
                let _ = writeln!(out_io.stderr, "{w}");
            }
            if let Some(first) = web.first() {
                let _ = writeln!(
                    out_io.stderr,
                    "{}",
                    contract::web_only_line(&first.to_string(), web.len())
                );
            }
            for w in &out_files.warnings {
                let _ = writeln!(out_io.stderr, "warning: {w}");
            }
            let notes = warned.iter().filter(|w| contract::information(w)).count();
            let count = warned.len() - notes + out_files.warnings.len();
            let notes = match notes {
                0 => String::new(),
                1 => ", 1 note".into(),
                n => format!(", {n} notes"),
            };
            let _ = writeln!(
                out_io.stdout,
                "{out}: app.js {} B, app.css {} B, {count} warning{}{notes}",
                out_files.js.len(),
                out_files.css.len(),
                if count == 1 { "" } else { "s" }
            );
            if let Some(map) = &map {
                let costs = map.component_code_costs(&plan);
                if sizes {
                    let total: usize = costs.iter().map(|(_, _, bytes)| bytes).sum();
                    let _ = writeln!(
                        out_io.stdout,
                        "Contract VM bytecode by component (shared bodies counted per use), {total} B across {} {}",
                        costs.len(),
                        if costs.len() == 1 { "component" } else { "components" }
                    );
                    for (name, instances, bytes) in costs {
                        let unit = if instances == 1 {
                            "instance"
                        } else {
                            "instances"
                        };
                        let _ = writeln!(out_io.stdout, "  {bytes} B  {name} ({instances} {unit})");
                    }
                } else {
                    let top: Vec<_> = costs
                        .iter()
                        .take(5)
                        .map(|(name, instances, bytes)| {
                            format!(
                                "{name}: {bytes} B ({instances} instance{})",
                                if *instances == 1 { "" } else { "s" }
                            )
                        })
                        .collect();
                    let _ = writeln!(
                        out_io.stdout,
                        "  own plan code by component (shared bodies counted per use): {}",
                        top.join(", ")
                    );
                }
            } else if sizes {
                let _ = writeln!(
                    out_io.stdout,
                    "Build from Contract source to include bytecode by component."
                );
            }
            (0, out_io)
        }
        Err(e) => {
            if map.is_none() && !input.ends_with(".plan") {
                map = contract::compile_web_js(path, a, frame.as_deref(), true)
                    .0
                    .ok()
                    .and_then(|(_, m)| m);
            }
            match map.as_ref().and_then(|m| at_source(&e, m)) {
                Some(located) => (
                    out_io.fail(format!("{located}{}", contract::excerpt(&located))),
                    out_io,
                ),
                None => (out_io.fail(format!("{input}: {e}")), out_io),
            }
        }
    }
}

/// One-shot `js` or `declarations` CLI invocation.
pub(crate) fn run_cli(all: Vec<String>) -> ExitCode {
    exact_web::link(exact_web_capabilities::ALL);
    exact_kernel::style::roles::set_column(exact_kernel::style::roles::Column::Neutral);
    let warnings_whole = std::env::var_os("EXACT_WARNINGS_WHOLE").is_some();
    let (status, out_io) = run_compile(all, warnings_whole);
    if !out_io.stdout.is_empty() {
        let _ = std::io::stdout().write_all(out_io.stdout.as_bytes());
    }
    if !out_io.stderr.is_empty() {
        let _ = std::io::stderr().write_all(out_io.stderr.as_bytes());
    }
    ExitCode::from(status)
}

fn handle_request(req: &serde_json::Value) -> serde_json::Value {
    let id = req["id"].clone();
    match req["op"].as_str() {
        Some("normalize-grants") => {
            let spec = req["spec"].as_str().unwrap_or_default();
            let body = match exact_runner::auth::session_grant_refusal(spec) {
                Some(refusal) => serde_json::json!({ "error": refusal }),
                None => serde_json::from_str(&exact_runner::grants::normalized_json(spec))
                    .unwrap_or_else(|_| serde_json::json!({ "error": "invalid grant json" })),
            };
            serde_json::json!({ "id": id, "status": 0, "result": body })
        }
        Some("compile") => {
            let args: Vec<String> = req["args"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let gpu = req["gpuSurfaces"].as_str().unwrap_or_default().to_owned();
            let unregistered = req["unregisteredSurfaces"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let warnings_whole = req["warningsWhole"]
                .as_bool()
                .unwrap_or_else(|| std::env::var_os("EXACT_WARNINGS_WHOLE").is_some());
            let (status, io) = emit::commands::with_surfaces(gpu, unregistered, || {
                run_compile(args, warnings_whole)
            });
            serde_json::json!({
                "id": id,
                "status": status,
                "stdout": io.stdout,
                "stderr": io.stderr,
            })
        }
        other => serde_json::json!({
            "id": id,
            "status": 2,
            "stderr": format!("unknown op: {:?}", other),
        }),
    }
}

/// `exact-web-js compile-serve`: line-delimited JSON stdin/stdout worker that
/// keeps linked capabilities and the per-file Contract AST cache warm across
/// repeated web builds.
pub(crate) fn serve() -> ExitCode {
    exact_web::link(exact_web_capabilities::ALL);
    exact_kernel::style::roles::set_column(exact_kernel::style::roles::Column::Neutral);
    let holder = exact_kernel::style::wide::Holder::new();
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        if line.trim().is_empty() {
            continue;
        }
        let req: serde_json::Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(out, "{}", serde_json::json!({"error": e.to_string()}));
                let _ = out.flush();
                continue;
            }
        };
        let reply = handle_request(&req);
        let _ = writeln!(out, "{reply}");
        let _ = out.flush();
        holder.publish(exact_kernel::style::wide::WideMark::default());
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compile_serve_handles_edits_and_normalize_grants() {
        exact_web::link(exact_web_capabilities::ALL);
        exact_kernel::style::roles::set_column(exact_kernel::style::roles::Column::Neutral);

        let grants = handle_request(&serde_json::json!({
            "id": 1,
            "op": "normalize-grants",
            "spec": "net.fetch https://example.com"
        }));
        assert_eq!(grants["id"], 1);
        assert_eq!(grants["status"], 0);
        assert!(grants["result"].is_object());
        assert!(
            grants["result"]["error"].is_null(),
            "unexpected grant error: {}",
            grants["result"]
        );

        let bad_grants = handle_request(&serde_json::json!({
            "id": 99,
            "op": "normalize-grants",
            "spec": "not-a-valid-grant ???"
        }));
        assert_eq!(bad_grants["id"], 99);
        assert!(bad_grants["result"]["error"].is_string());

        let tmp =
            std::env::temp_dir().join(format!("exact-compile-serve-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let app = tmp.join("app");
        let out1 = tmp.join("out1");
        let out2 = tmp.join("out2");
        let out2_fresh = tmp.join("out2-fresh");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(
            app.join("app.json"),
            r#"{"name":"serve","app":{"id":"dev.exact.serve","name":"Serve"}}"#,
        )
        .unwrap();
        std::fs::write(
            app.join("leaf.contract"),
            "component Leaf\n  view\n    text \"v1\"\n",
        )
        .unwrap();
        std::fs::write(
            app.join("app.contract"),
            "use Leaf from \"./leaf.contract\"\ncomponent App\n  view\n    Leaf()\n",
        )
        .unwrap();

        let compile_into = |id: u64, out: &Path| {
            handle_request(&serde_json::json!({
                "id": id,
                "op": "compile",
                "args": [
                    "js",
                    app.join("app.contract").to_str().unwrap(),
                    "-o",
                    out.to_str().unwrap(),
                    "--app",
                    app.to_str().unwrap(),
                    "--sites",
                    "--dev-reload"
                ],
                "gpuSurfaces": "",
                "unregisteredSurfaces": "",
                "warningsWhole": false
            }))
        };

        let r1 = compile_into(2, &out1);
        assert_eq!(r1["status"], 0, "v1 compile failed: {}", r1["stderr"]);
        assert!(std::fs::read_to_string(out1.join("app.js"))
            .unwrap()
            .contains("v1"));

        // Edit only leaf.contract: resident worker must reflect the change while reusing app.contract's AST.
        std::fs::write(
            app.join("leaf.contract"),
            "component Leaf\n  view\n    text \"v2\"\n",
        )
        .unwrap();
        let r2 = compile_into(3, &out2);
        assert_eq!(r2["status"], 0, "v2 compile failed: {}", r2["stderr"]);
        assert!(std::fs::read_to_string(out2.join("app.js"))
            .unwrap()
            .contains("v2"));

        // Compare against a clean one-shot run_compile call on the same state.
        let (st, _) = run_compile(
            vec![
                "js".into(),
                app.join("app.contract").to_string_lossy().into_owned(),
                "-o".into(),
                out2_fresh.to_string_lossy().into_owned(),
                "--app".into(),
                app.to_string_lossy().into_owned(),
                "--sites".into(),
                "--dev-reload".into(),
            ],
            false,
        );
        assert_eq!(st, 0);
        for file in ["app.js", "app.plan", "names.js", "app.plan.map.json"] {
            assert_eq!(
                std::fs::read(out2.join(file)).unwrap(),
                std::fs::read(out2_fresh.join(file)).unwrap(),
                "mismatch in {file}"
            );
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
