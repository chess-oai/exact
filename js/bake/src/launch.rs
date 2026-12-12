//! Resolved grant locations (LLP 1016 D6) and the launch settings they admit
//! (LLP 1153.002), including the reserved launch module and grant lines.

/// The launch module's name, whatever its extension, or a directory, in the
/// app's captured files: the entry's and app.ts's `./__exact_launch` is the
/// producer's.
pub(crate) fn module_name(
    captured: &std::collections::BTreeMap<std::path::PathBuf, Vec<u8>>,
) -> Result<(), String> {
    match captured.keys().find(|path| {
        (path.components().next()).is_some_and(|first| {
            let first = first.as_os_str().to_string_lossy();
            first == "__exact_launch" || first.starts_with("__exact_launch.")
        })
    }) {
        Some(path) => Err(format!(
            "{}: __exact_launch is the producer's launch module; rename it",
            path.display()
        )),
        None => Ok(()),
    }
}

/// The settings app.ts read (`import.meta.env`, LLP 1153 D4), each with the
/// value inlined and its source (`typescript.mjs` `configure`; none without
/// app.ts), once the module's grants carry exactly the names they mark.
pub(crate) fn settings(stage: &std::path::Path, grants: &str) -> Result<serde_json::Value, String> {
    let settings = match std::fs::read(stage.join("__exact_env.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
        Err(_) => serde_json::Value::Null,
    };
    self::grants(grants, &settings)?;
    Ok(settings)
}

/// Read and immediately unlink the ephemeral in-memory-only setting values written by
/// `typescript.mjs` for `{env:NAME}` preload expansion (LLP 1153 D4.5, #2723).
pub(crate) fn take_values(stage: &std::path::Path) -> Result<serde_json::Value, String> {
    let path = stage.join("__exact_env_values.json");
    let result = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::Value::Null),
        Err(err) => Err(err.to_string()),
    };
    let _ = std::fs::remove_file(&path);
    result
}

/// Each resolved grant line and its source location (LLP 1016 D6).
pub(crate) fn grant_sources(
    stage: &std::path::Path,
    grants: &str,
) -> Result<Vec<serde_json::Value>, String> {
    let bytes = std::fs::read(stage.join("__exact_grants.json")).map_err(|e| e.to_string())?;
    let mut sources: Vec<serde_json::Value> =
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let lines: Vec<_> = grants
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if sources.len() != lines.len() {
        return Err("app.ts: resolved grants differ from the bundled grants".into());
    }
    for (source, line) in sources.iter_mut().zip(lines) {
        let authored = source["grant"].as_str().ok_or("missing resolved grant")?;
        if line != authored && line != format!("{authored} development") {
            return Err("app.ts: resolved grants differ from the bundled grants".into());
        }
        source["grant"] = line.into();
    }
    Ok(sources)
}

/// A host answers a launch's value only for a name the module's grants carry
/// (`env.launch`, LLP 1153.002 D2), so the module's grants, as it evaluated
/// them, carry exactly the names app.json marks, which the bake wrote:
/// a line that reached them another way is refused.
pub(crate) fn grants(grants: &str, settings: &serde_json::Value) -> Result<(), String> {
    let marked: std::collections::BTreeSet<&str> = (settings.as_object().into_iter().flatten())
        .filter(|(_, setting)| setting["launch"] == true)
        .map(|(name, _)| name.as_str())
        .collect();
    let carried: std::collections::BTreeSet<&str> =
        exact_runner::grants::launch_names(grants).collect();
    let stray: Vec<_> = carried
        .difference(&marked)
        .map(|n| format!("`env.launch {n}`"))
        .collect();
    let missing: Vec<_> = marked
        .difference(&carried)
        .map(|n| format!("`env.launch {n}`"))
        .collect();
    match (stray.is_empty(), missing.is_empty()) {
        (true, true) => Ok(()),
        (false, _) => Err(format!("app.ts: the module's grants carry {}, which app.json's \"env\" does not mark \"launch\": true; only the bake writes these lines", stray.join(", "))),
        (_, false) => Err(format!("app.ts: the module's grants lack {}, which the bake writes for each name app.json marks", missing.join(", "))),
    }
}

/// Whether `app.json`'s `commands.server` is a checkout fixture server that reads `PORT`
/// (matching `typescript.mjs` `fixtureBackendSelection`). Watching `PORT` only then keeps
/// an unrelated launch setting named `PORT` out of `inputs.json` and the reuse key.
pub(crate) fn watches_port(app: &std::path::Path) -> bool {
    let Ok(bytes) = std::fs::read(app.join("app.json")) else {
        return false;
    };
    let Ok(manifest) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    let Some(argv) = manifest["commands"]["server"]
        .as_array()
        .and_then(|items| items.iter().map(|v| v.as_str()).collect::<Option<Vec<_>>>())
    else {
        return false;
    };
    let Some(first) = argv.first() else {
        return false;
    };
    if *first != "bun" && !first.ends_with("/bun") {
        return false;
    }
    let Some(entry) = argv
        .iter()
        .enumerate()
        .skip(1)
        .find_map(|(i, a)| (!a.starts_with('-')).then_some(i))
    else {
        return false;
    };
    let parts: Vec<_> = argv[entry].split(['/', '\\']).collect();
    let is_fixture = parts
        .iter()
        .take(parts.len().saturating_sub(1))
        .any(|part| *part == "fixture" || *part == "fixtures");
    is_fixture && !argv[entry + 1..].contains(&"--port")
}

#[cfg(test)]
#[test]
fn the_module_grants_carry_exactly_the_names_app_json_marks() {
    let launch_grants = grants;
    let settings = serde_json::json!({"API": {"value": "x", "source": "default", "launch": true}, "PLAIN": {"value": "y", "source": "default"}});
    assert!(launch_grants("net.fetch https:\nenv.launch API", &settings).is_ok());
    let stray = launch_grants("env.launch API\nenv.launch HOME", &settings).unwrap_err();
    assert!(stray.contains("carry `env.launch HOME`"), "{stray}");
    let missing = launch_grants("net.fetch https:", &settings).unwrap_err();
    assert!(missing.contains("lack `env.launch API`"), "{missing}");
    assert!(launch_grants("env.launch HOME", &serde_json::Value::Null).is_err());
}
