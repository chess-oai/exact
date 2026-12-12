//! `exact-bake compat <app-dir> --platform <p> [--target <triple>] [--json]`
//! — the compatibility id (LLP 1030 D3a) the bake writes beside the plan,
//! and with `--json` the inputs it digests, for reading why two differ.
//! `--grants` and `--rust-grants` supply a fresh bake's source declarations.
//! `exact-bake graph <app.plan> <compat.json> <target> <app-dir>` — the plan's
//! requirement graph against those compatibility inputs (`scripts/push.mjs`).

use std::process::ExitCode;

mod verify_head;

const USAGE: &str = "usage:
  exact-bake compat <app-dir> --platform <ios|macos|linux|android|web> [--target <triple>] [--host <crate>] [--host-features <csv>] [--build-host <triple>] [--whole-lock] [--target-cfg <json>] [--links-overrides <json>] [--grants <text>] [--rust-grants <text>] [--settings <json>] [--json]
  exact-bake graph <app.plan> <compat.json> <target> <app-dir> [--entry <name>]
  exact-bake verify-head  (framed request JSON then framed heads on stdin, one JSON reply per head)
  exact-bake verify-head --retired  (framed request, head and receipt blob on stdin; proves retirement)
  exact-bake appdrop-origin [--check]  (length-framed deploy.signing JSON on stdin; resolves or checks AppDrop trust)";

fn main() -> ExitCode {
    if std::env::var_os(exact_bake::BUILD_HOST_RUSTC).is_some()
        || std::env::var_os(exact_bake::TARGET_CFG_RUSTC).is_some()
    {
        return exact_bake::rustc_for_compat(std::env::args_os().skip(1));
    }
    contract::output::blocking_output();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--help" | "-h") if args.len() == 1 => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some("compat") => compat(&args[1..]),
        Some("graph") if args.len() == 5 => graph(&args[1], &args[2], &args[3], &args[4], None),
        Some("graph") if args.len() == 7 && args[5] == "--entry" => {
            graph(&args[1], &args[2], &args[3], &args[4], Some(&args[6]))
        }
        Some("verify-head") if args.len() == 1 || (args.len() == 2 && args[1] == "--retired") => {
            match if args.len() == 2 {
                verify_head::run_retired()
            } else {
                verify_head::run()
            } {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("exact-bake verify-head: {error}");
                    ExitCode::from(1)
                }
            }
        }
        Some("appdrop-origin") if args.len() == 1 || (args.len() == 2 && args[1] == "--check") => {
            match appdrop_origin(args.len() == 2) {
                Ok(Some(url)) => {
                    println!("{url}");
                    ExitCode::SUCCESS
                }
                Ok(None) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("exact-bake appdrop-origin: {error}");
                    ExitCode::from(1)
                }
            }
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

struct CompatOptions<'a> {
    dir: &'a str,
    platform: &'a str,
    target: Option<&'a str>,
    host: Option<&'a str>,
    host_features: Option<&'a str>,
    build_host: Option<&'a str>,
    whole_lock: bool,
    target_cfg: Option<&'a str>,
    links_overrides: Option<&'a str>,
    grants: Option<&'a str>,
    rust_grants: Option<&'a str>,
    settings: Option<&'a str>,
    json: bool,
}

fn compat_options(args: &[String]) -> Option<CompatOptions<'_>> {
    let (dir, flags) = args.split_first()?;
    if dir.is_empty() || dir.starts_with('-') {
        return None;
    }
    let (mut platform, mut target, mut host, mut host_features, mut build_host) =
        (None, None, None, None, None);
    let (mut whole_lock, mut json) = (false, false);
    let (mut target_cfg, mut links_overrides) = (None, None);
    let (mut grants, mut rust_grants) = (None, None);
    let mut settings = None;
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        match flag.as_str() {
            "--platform" if platform.is_none() => {
                let value = flags.next()?.as_str();
                if !matches!(value, "ios" | "macos" | "linux" | "android" | "web") {
                    return None;
                }
                platform = Some(value);
            }
            "--target" if target.is_none() => {
                let value = flags.next()?.as_str();
                if value.is_empty() || value.starts_with('-') {
                    return None;
                }
                target = Some(value);
            }
            "--host" if host.is_none() => {
                let value = flags.next()?.as_str();
                if value.is_empty() || value.starts_with('-') {
                    return None;
                }
                host = Some(value);
            }
            "--host-features" if host_features.is_none() => {
                let value = flags.next()?.as_str();
                if value.starts_with("--") {
                    return None;
                }
                host_features = Some(value);
            }
            "--build-host" if build_host.is_none() => {
                let value = flags.next()?.as_str();
                if value.is_empty() || value.starts_with('-') {
                    return None;
                }
                build_host = Some(value);
            }
            "--whole-lock" if !whole_lock => whole_lock = true,
            "--target-cfg" if target_cfg.is_none() => {
                let value = flags.next()?.as_str();
                if value.is_empty() || value.starts_with("--") {
                    return None;
                }
                target_cfg = Some(value);
            }
            "--links-overrides" if links_overrides.is_none() => {
                let value = flags.next()?.as_str();
                if value.is_empty() || value.starts_with("--") {
                    return None;
                }
                links_overrides = Some(value);
            }
            "--json" if !json => json = true,
            "--grants" if grants.is_none() => {
                grants = Some(flags.next()?.as_str()).filter(|v| !v.starts_with("--"));
                grants?;
            }
            "--rust-grants" if rust_grants.is_none() => {
                rust_grants = Some(flags.next()?.as_str()).filter(|v| !v.starts_with("--"));
                rust_grants?;
            }
            "--settings" if settings.is_none() => settings = Some(flags.next()?.as_str()),
            _ => return None,
        }
    }
    if rust_grants.is_some() && grants.is_none() {
        return None;
    }
    Some(CompatOptions {
        dir,
        platform: platform?,
        target,
        host,
        host_features,
        build_host,
        whole_lock,
        target_cfg,
        links_overrides,
        grants,
        rust_grants,
        settings,
        json,
    })
}

fn parse_links_overrides(raw: &str) -> Result<Vec<(String, String)>, String> {
    let items: Vec<String> =
        serde_json::from_str(raw).map_err(|e| format!("links-overrides: {e}"))?;
    items
        .into_iter()
        .map(|entry| {
            let (triple, links) = entry.split_once(':').ok_or_else(|| {
                format!("links-overrides entry {entry:?} must be <triple>:<links>")
            })?;
            if !triple.contains('-') || links.is_empty() {
                return Err(format!(
                    "links-overrides entry {entry:?} must be <triple>:<links>"
                ));
            }
            Ok((triple.to_owned(), links.to_owned()))
        })
        .collect()
}

/// `exact-bake compat <app-dir> --platform <p> [--target <triple>] [--host <crate>] [--host-features <csv>] [--build-host <triple>] [--whole-lock] [--target-cfg <json>] [--links-overrides <json>] [--json]`:
/// the compatibility id of the app built for that platform — the id alone,
/// or with `--json` the id and every input it digests. Callers can supply
/// source grants from a completed bake without linking the native host.
fn compat(args: &[String]) -> ExitCode {
    // `exact-bake compat` is a standalone CLI query, never a Cargo build script:
    // keep `OUT_DIR` available for reading `app.plan` / writing `EXACT_BAKE_OUTPUT`
    // while suppressing `cargo:` stdout directives ahead of `--json` output.
    exact_bake::suppress_cargo_directives();
    const USAGE: &str = "usage: exact-bake compat <app-dir> --platform <ios|macos|linux|android|web> [--target <triple>] [--host <crate>] [--host-features <csv>] [--build-host <triple>] [--whole-lock] [--target-cfg <json>] [--links-overrides <json>] [--grants <text>] [--rust-grants <text>] [--settings <json>] [--json]";
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let Some(CompatOptions {
        dir,
        platform,
        target,
        host,
        host_features,
        build_host,
        whole_lock,
        target_cfg,
        links_overrides,
        grants,
        rust_grants,
        settings,
        json,
    }) = compat_options(args)
    else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let target = target
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS));
    let app_dir = std::path::Path::new(dir);
    // Cargo resolves another build machine's graph or a replayed target cfg
    // with this executable as its rustc wrapper (`exact_bake::rustc_for_compat`).
    let wrapper = std::env::current_exe().ok();
    let result = contract::Manifest::read(app_dir).and_then(|m| {
        let settings = settings
            .map(serde_json::from_str)
            .transpose()
            .map_err(|e| format!("settings: {e}"))?
            .unwrap_or(serde_json::Value::Null);
        let target_cfg: Option<exact_bake::TargetCfg> = target_cfg
            .map(|raw| {
                let cfg: exact_bake::TargetCfg =
                    serde_json::from_str(raw).map_err(|e| format!("target-cfg: {e}"))?;
                cfg.validate()?;
                Ok::<_, String>(cfg)
            })
            .transpose()?;
        let links_overrides = links_overrides.map(parse_links_overrides).transpose()?;
        exact_bake::compatibility_id_with_host(
            app_dir,
            platform,
            &target,
            &m,
            grants,
            rust_grants,
            None,
            None,
            &settings,
            // Outside a build no linked set is named, which host work selects into.
            false,
            exact_bake::HostSpec {
                crate_name: host,
                features: host_features,
                build_host,
                whole_lock,
                target_cfg: target_cfg.as_ref(),
                links_overrides: links_overrides.as_deref(),
                rustc_wrapper: wrapper.as_deref(),
            },
        )
    });
    match result {
        Ok(c) => {
            if json {
                print!("{}", c.to_json());
            } else {
                println!("{}", c.id);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("exact-bake compat: {e}");
            ExitCode::from(1)
        }
    }
}

/// `exact-bake appdrop-origin [--check]`: resolve `"appdrop"` or check an
/// explicit AppDrop URL's `deploy.signing` table from length-framed JSON on
/// stdin (4-byte big-endian byte length, then payload).
fn appdrop_origin(check_only: bool) -> Result<Option<String>, String> {
    use std::io::Read;
    let mut stdin = std::io::stdin().lock();
    let read_err = |error| format!("reading deploy.signing JSON: {error}");
    let mut length = [0u8; 4];
    stdin.read_exact(&mut length).map_err(read_err)?;
    let length = u32::from_be_bytes(length) as usize;
    let mut input = Vec::new();
    let read = stdin
        .by_ref()
        .take(length as u64)
        .read_to_end(&mut input)
        .map_err(read_err)?;
    if read != length {
        return Err(format!(
            "deploy.signing JSON frame ended after {read} of {length} bytes"
        ));
    }
    if stdin.read(&mut [0u8; 1]).map_err(read_err)? != 0 {
        return Err("trailing bytes after deploy.signing JSON frame".into());
    }
    if check_only {
        exact_bake::check_appdrop_signing_json(&input)?;
        Ok(None)
    } else {
        exact_bake::appdrop_origin_json(&input).map(Some)
    }
}

/// `exact-bake graph <app.plan> <compat.json> <target> <app-dir> [--entry <name>]`: the graph as JSON.
fn graph(plan: &str, compat: &str, target: &str, app: &str, entry: Option<&str>) -> ExitCode {
    let result = std::fs::read(plan)
        .map_err(|e| format!("{plan}: {e}"))
        .and_then(|plan| {
            let compat = exact_update::document::read(
                &std::fs::read(compat).map_err(|e| format!("{compat}: {e}"))?,
            )
            .map_err(|e| format!("{compat}: {e}"))?;
            exact_bake::plan_graph_entry(
                &plan,
                &compat["inputs"],
                target,
                std::path::Path::new(app),
                entry,
            )
        });
    match result {
        Ok(graph) => {
            println!("{graph}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("exact-bake graph: {error}");
            ExitCode::FAILURE
        }
    }
}
