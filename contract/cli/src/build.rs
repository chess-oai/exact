//! The build CLI's human and structured diagnostics. @ref LLP 1035.005 D2.

use std::{path::Path, process::ExitCode};

pub(crate) const USAGE: &str = "usage: contract build <file.contract> [--stdin | --stdin-as <used.contract>] [-o <file.plan>] [--json] [--errors-only] [--map (requires -o)] [--entry <kind> (requires -o; no --map or --stdin)] [--surface terminal (no --entry)]";

struct Options<'a> {
    input: &'a str,
    output: Option<&'a str>,
    json: bool,
    errors_only: bool,
    map: bool,
    /// The file's text is stdin's, read as if saved at `input` (an editor's
    /// unsaved buffer): its `use` lines and diagnostics name that path.
    stdin: bool,
    /// `--stdin-as`: stdin's text is instead read as if saved at this file,
    /// one the input uses (the unsaved buffer of a file built with its app).
    stdin_as: Option<&'a str>,
    /// A widget entry's kind (LLP 1126 D2): its plan instead of the app's,
    /// compiled as the bake compiles it from `app.json` beside the input.
    entry: Option<&'a str>,
    /// `--surface terminal`: the terminal's lowering of a GUI source, for
    /// measuring it on the terminal host (LLP 1121 stage 11 C), which runs
    /// only a terminal plan (LLP 1101.003 D9).
    profile: contract_lower::Profile,
}

fn options(args: &[String]) -> Option<Options<'_>> {
    let (mut input, mut output, mut json, mut map, mut entry) = (None, None, false, false, None);
    let (mut errors_only, mut stdin, mut profile) = (false, false, None);
    let mut stdin_as = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" if !json => json = true,
            "--errors-only" if !errors_only => errors_only = true,
            "--map" if !map => map = true,
            "--stdin" if !stdin => stdin = true,
            "--stdin-as" if !stdin => {
                stdin = true;
                stdin_as = Some(args.next()?.as_str());
                if stdin_as?.starts_with('-') {
                    return None;
                }
            }
            "-o" if output.is_none() => {
                output = Some(args.next()?.as_str());
                if output?.starts_with('-') {
                    return None;
                }
            }
            "--entry" if entry.is_none() => {
                entry = Some(args.next()?.as_str());
                if entry?.starts_with('-') {
                    return None;
                }
            }
            "--surface" if profile.is_none() => {
                profile = Some(match args.next()?.as_str() {
                    "gui" => contract_lower::Profile::Web,
                    "terminal" => contract_lower::Profile::Terminal,
                    _ => return None,
                });
            }
            name if !name.starts_with('-') && input.is_none() => input = Some(name),
            _ => return None,
        }
    }
    // An entry plan has no source map yet: `--map` with `--entry` is refused.
    if (map || entry.is_some()) && output.is_none()
        || (map || stdin || profile.is_some()) && entry.is_some()
    {
        return None;
    }
    Some(Options {
        input: input?,
        output,
        json,
        errors_only,
        map,
        stdin,
        stdin_as,
        entry,
        profile: profile.unwrap_or_default(),
    })
}

/// `--entry`: the named widget's plan, from `app.json` beside the input.
fn build_entry(input: &str, kind: &str, output: &str, json: bool) -> ExitCode {
    let dir = Path::new(input)
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let manifest = match contract::Manifest::read(dir) {
        Ok(manifest) => manifest,
        Err(message) => {
            return report(
                &error("contract-build-manifest", message, Some(input)),
                json,
                1,
            )
        }
    };
    let entries = match contract::snapshot::compile_entries(dir, &manifest) {
        Ok(entries) => entries,
        Err(errors) => return report_all(&errors, &[], json, 1),
    };
    let Some(entry) = entries.get(kind) else {
        let message = format!(
            "app.json declares no widget `{kind}`; its kinds are {:?}",
            entries.keys().collect::<Vec<_>>()
        );
        return report(
            &error("contract-build-entry", message, Some(input)),
            json,
            1,
        );
    };
    let bytes = entry.plan.encode();
    if let Err(error) = write_output(output, &bytes) {
        return report(&error, json, 1);
    }
    if json {
        return report_all(&[], &[], true, 0);
    }
    println!(
        "{input}: entry {kind}, {} nodes, {} bytes",
        entry.plan.nodes.len(),
        bytes.len()
    );
    ExitCode::SUCCESS
}

fn error(id: &str, message: String, file: Option<&str>) -> contract::CompileError {
    contract::CompileError {
        pass: "cli",
        id: id.into(),
        message,
        span: contract_syntax::Span::default(),
        file: file.map(|file| Path::new(file).into()),
        related: Box::new([]),
    }
}

fn report(error: &contract::CompileError, json: bool, code: u8) -> ExitCode {
    report_all(std::slice::from_ref(error), &[], json, code)
}

/// The refusals as text, or the full diagnostic array (LLP 1116 D6).
fn report_all(
    errors: &[contract::CompileError],
    warnings: &[contract::CompileError],
    json: bool,
    code: u8,
) -> ExitCode {
    if json {
        let all: Vec<String> = errors.iter().chain(warnings).map(|e| e.to_json()).collect();
        println!("[{}]", all.join(","));
    } else {
        print_errors(errors);
    }
    ExitCode::from(code)
}

fn print_errors(errors: &[contract::CompileError]) {
    for error in errors {
        eprintln!("{error}{}", contract::excerpt(error));
    }
}

fn report_compile(
    errors: &[contract::CompileError],
    warnings: &[contract::CompileError],
    omitted: usize,
    options: &Options<'_>,
    code: u8,
) -> ExitCode {
    debug_assert!(!options.json || omitted == 0);
    let exit = report_all(errors, warnings, options.json, code);
    if !options.json {
        print_warnings(warnings);
        if omitted > 0 {
            let advice = if options.stdin {
                "repeat the original pipeline with `--json` and the same input".into()
            } else {
                format!("`{}` lists them all", json_command(options))
            };
            eprintln!("  … and {omitted} more ({advice})");
        }
    }
    exit
}

/// The warnings as text, in their rank's order (`contract::warning_rank`),
/// with the SF Symbols only the web draws blank in one line
/// (`contract::web_only_line`), and the literal colours that stay one in
/// dark mode in one line past one (`warning_rank::one_scheme_line`).
fn print_warnings(warnings: &[contract::CompileError]) {
    use contract_lower::warning_rank::{one_scheme_close, one_scheme_line, one_scheme_site};
    let (web, rest): (Vec<_>, Vec<_>) = warnings.iter().partition(|w| contract::web_only(w));
    let sites: Vec<String> = rest
        .iter()
        .filter(|w| one_scheme_site(&w.id, &w.message))
        .map(|w| w.to_string())
        .collect();
    let close = rest.iter().find(|w| one_scheme_close(&w.id, &w.message));
    let one = match close {
        Some(close) if sites.len() > 1 => Some(one_scheme_line(&close.to_string(), &sites)),
        _ => None,
    };
    let mut said = false;
    for warning in rest {
        if let Some(line) = one.as_ref().filter(|_| {
            one_scheme_site(&warning.id, &warning.message)
                || one_scheme_close(&warning.id, &warning.message)
        }) {
            if !said {
                eprintln!("{line}{}", contract::excerpt(warning));
                said = true;
            }
            continue;
        }
        eprintln!("{warning}{}", contract::excerpt(warning));
    }
    if let Some(first) = web.first() {
        eprintln!("{}", contract::web_only_line(&first.to_string(), web.len()));
    }
}

fn json_command(options: &Options<'_>) -> String {
    let shell_arg = |arg: &str| {
        if arg
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_./:+-".contains(&c))
        {
            arg.to_owned()
        } else if cfg!(windows) {
            format!("'{}'", arg.replace('\'', "''"))
        } else {
            format!("'{}'", arg.replace('\'', "'\\''"))
        }
    };
    let mut build = format!("build {} --json", shell_arg(options.input));
    if options.profile == contract_lower::Profile::Terminal {
        build.push_str(" --surface terminal");
    }
    if let Ok(script) = std::env::var("EXACT_CONTRACT_SCRIPT") {
        let bun = std::env::var("EXACT_CONTRACT_BUN").unwrap_or_else(|_| "bun".into());
        let call = if cfg!(windows) && bun != "bun" {
            "& "
        } else {
            ""
        };
        if let Some(variant) = std::env::var("EXACT_CONTRACT_VARIANT")
            .ok()
            .filter(|name| !name.is_empty())
        {
            build.push_str(&format!(" --variant {}", shell_arg(&variant)));
        }
        format!(
            "{call}{} {} contract {build}",
            shell_arg(&bun),
            shell_arg(&script)
        )
    } else {
        let executable = std::env::current_exe().unwrap_or_else(|_| {
            std::env::args_os()
                .next()
                .expect("compiler invocation")
                .into()
        });
        let executable = shell_arg(&executable.to_string_lossy());
        let root = shell_arg(&contract::root::sdk_root().to_string_lossy());
        if cfg!(windows) {
            format!(
                "& {{ $savedRoot = $env:EXACT_ROOT; \
                 try {{ $env:EXACT_ROOT = {root}; & {executable} {build} }} \
                 finally {{ $env:EXACT_ROOT = $savedRoot }} }}"
            )
        } else {
            format!("EXACT_ROOT={root} {executable} {build}")
        }
    }
}

pub(super) fn run(args: &[String]) -> ExitCode {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let Some(options) = options(args) else {
        return report(
            &error("contract-build-usage", USAGE.into(), None),
            args.iter().any(|arg| arg == "--json"),
            2,
        );
    };
    if let (Some(kind), Some(output)) = (options.entry, options.output) {
        return build_entry(options.input, kind, output, options.json);
    }
    if !options.stdin {
        return build(&options);
    }
    let mut text = String::new();
    if let Err(cause) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text) {
        let message = format!("stdin: {cause}");
        return report(
            &error("contract-build-stdin", message, Some(options.input)),
            options.json,
            1,
        );
    }
    let held = options.stdin_as.unwrap_or(options.input);
    contract::with_contract_texts(vec![(held.into(), text)], || build(&options))
}

fn build(options: &Options) -> ExitCode {
    let &Options {
        input,
        output,
        json,
        errors_only,
        map,
        stdin,
        profile,
        ..
    } = options;
    // The map is always built: it prices each component for the summary.
    let want_map = map;
    // A game's surface arguments are checked apart: against a declaration
    // older than the game's Rust they are warnings, never hiding the
    // compile's own refusals (the platformer's diary, R4).
    let limit = if json {
        usize::MAX
    } else {
        contract_lower::MAX_WARNINGS
    };
    let contract::Advised {
        compiled: (compiled, mut warnings),
        omitted,
        surfaces,
        clocks,
    } = contract::compile_path_advised(Path::new(input), true, profile, limit);
    let mut refused = match &surfaces {
        Ok(s) if s.newer.is_none() => s.findings.clone(),
        Ok(_) => Vec::new(),
        // An unreadable declaration; the compile reports unreadable sources.
        Err(all) => all
            .iter()
            .filter(|e| e.id == "analyze-surface-declaration")
            .cloned()
            .collect(),
    };
    refused.extend(crate::ambient::check(Path::new(input)));
    let mut words = 0;
    if let Err(errors) = &compiled {
        // Undeclared `data-*` words lead `compiled` (`Refused::join`) and stay
        // outside `MAX_DIAGNOSTICS`, so text and JSON prepend them to what the
        // build reports once those words are declared.
        words = errors
            .iter()
            .take_while(|e| e.id == "bake-undeclared-data")
            .count();
        debug_assert!(errors[words..]
            .iter()
            .all(|e| e.id != "bake-undeclared-data"));
        if !json {
            print_errors(&errors[..words]);
        }
    }
    if !json && !errors_only {
        for finding in &clocks {
            eprintln!("{}", crate::warning(finding.clone()));
        }
    }
    // Warnings never fail the build; they follow its refusals (LLP 1116 D6).
    if let Ok(s) = &surfaces {
        if s.newer.is_some() && !json && !errors_only {
            crate::surface_warnings(s);
        }
    }
    // Under `--json` the advice above joins the array's warnings: stdout is
    // one JSON value and stderr stays empty.
    if json {
        let stale = surfaces.as_ref().ok().filter(|s| s.newer.is_some());
        warnings.extend(
            clocks
                .into_iter()
                .chain(stale.map(|s| s.findings.clone()).unwrap_or_default())
                .map(|e| contract::CompileError {
                    pass: "warning",
                    ..e
                }),
        );
    }
    if errors_only {
        warnings.clear();
    }
    let report = |errors: &[contract::CompileError], code| {
        report_compile(
            errors,
            &warnings,
            if errors_only { 0 } else { omitted },
            options,
            code,
        )
    };
    let (plan, map) = match compiled {
        Ok(_) if !refused.is_empty() => {
            let errors = contract::CompileError::distinct(refused, contract::MAX_DIAGNOSTICS);
            return report(&errors, 1);
        }
        Ok(compiled) => compiled,
        Err(mut errors) => {
            let mut tail = errors.split_off(words);
            tail.extend(refused);
            debug_assert!(tail.iter().all(|e| e.id != "bake-undeclared-data"));
            let limit = if tail
                .iter()
                .any(|e| contract_syntax::migrate::is_retired(&e.id))
            {
                usize::MAX
            } else {
                contract::MAX_DIAGNOSTICS
            };
            let tail = contract::CompileError::distinct(tail, limit);
            if json {
                errors.extend(tail);
                return report(&errors, 1);
            }
            return report(&tail, 1);
        }
    };
    let report_output_error = |error| report_all(&[error], &warnings, json, 1);
    // Existing declarations are an author's data seam. Refresh them from this
    // successful compile, including imported source changes, without creating
    // declarations for builds that never requested TypeScript. Text that is
    // not saved (`--stdin`) writes none: they stay the saved sources'.
    let declaration = format!("{input}.d.ts");
    if !stdin && Path::new(&declaration).is_file() {
        let exports = contract::design_exports(Path::new(&input));
        let types = match contract::typescript_exporting(&plan, exports.as_deref(), &[]) {
            Ok(types) => types,
            Err(message) => {
                return report_output_error(error("contract-types", message, Some(input)))
            }
        };
        if std::fs::read(&declaration).ok().as_deref() != Some(types.as_bytes()) {
            if let Err(error) = write_output(&declaration, types.as_bytes()) {
                return report_output_error(error);
            }
            if !json {
                eprintln!("{declaration}: regenerated, since a source's signature changed (the types app.ts imports)");
            }
        }
    }
    let bytes = plan.encode();
    if let Some(output) = output {
        if let Some(map) = map.as_ref().filter(|_| want_map) {
            // Publish the map first. Between these atomic renames a reader
            // may see a digest mismatch, which it must refuse; it can never
            // mistake a partial map or a partial plan for an accepted pair.
            if let Err(error) =
                write_output(&format!("{output}.map.json"), map.json(&bytes).as_bytes())
            {
                return report_output_error(error);
            }
        }
        if let Err(error) = write_output(output, &bytes) {
            return report_output_error(error);
        }
    }
    if !json {
        println!(
            "{input}: {} slots, {} derives, {} resources, {} actions, {} nodes, {} regions, {} bytes",
            plan.slots.len(),
            plan.derives.len(),
            plan.resources.len(),
            plan.actions.len(),
            plan.nodes.len(),
            plan.regions.len(),
            bytes.len()
        );
        // Every use is inlined: name what the plan's size is made of.
        if let Some(map) = &map {
            let code = map.component_code_costs(&plan);
            let top: Vec<_> = code
                .iter()
                .take(5)
                .map(|(name, instances, bytes)| {
                    format!(
                        "{name}: {bytes} B ({instances} instance{})",
                        if *instances == 1 { "" } else { "s" }
                    )
                })
                .collect();
            println!(
                "  own plan code by component (shared bodies counted per use): {}",
                top.join(", ")
            );
            let costs = map.component_costs();
            if !costs.is_empty() {
                let top: Vec<String> = costs
                    .iter()
                    .take(5)
                    .map(|(name, uses, nodes)| format!("{name} {nodes} ({uses}×)"))
                    .collect();
                println!(
                    "  nodes by component, inlined uses included: {}",
                    top.join(", ")
                );
            }
        }
    }
    report(&[], 0)
}

fn write_output(path: &str, bytes: &[u8]) -> Result<(), contract::CompileError> {
    contract::write_output(std::path::Path::new(path), bytes)
        .map_err(|cause| error("contract-output-write", cause.to_string(), Some(path)))
}

#[cfg(test)]
mod options_tests {
    use super::options;

    #[test]
    fn an_entry_takes_an_output_and_no_map() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(options(&args(&["a.contract", "--entry", "card", "-o", "card.plan"])).is_some());
        assert!(options(&args(&["a.contract", "--entry", "card"])).is_none());
        assert!(options(&args(&[
            "a.contract",
            "--entry",
            "card",
            "--map",
            "-o",
            "card.plan"
        ]))
        .is_none());
    }
}
