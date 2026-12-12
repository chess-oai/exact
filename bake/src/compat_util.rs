use contract::Manifest;
use std::path::Path;

/// The declared shader inventory, by stem and interface digest;
/// `null` when the app has no shaders.
pub(super) fn gpu_surfaces(
    app_dir: &Path,
    manifest: &Manifest,
) -> Result<serde_json::Value, String> {
    // The bake, hosts and dev server share the declared-root inventory.
    // @ref llp/1046.006.000-render-hooks.rfc.md#d5-shaders-that-live-with-the-game
    let gate = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/app.mjs");
    let cargo = std::env::var_os("OUT_DIR").is_some();
    if cargo {
        crate::cargo_line!("cargo:rerun-if-changed={}", gate.display());
    }
    let code = r#"
        import {readFileSync} from 'node:fs';
        import {pathToFileURL} from 'node:url';
        const {shaderFiles,shaderRoots,shaderPreludeFiles} = await import(pathToFileURL(process.argv[1]));
        const app={dir:process.argv[2],manifest:JSON.parse(readFileSync(0,'utf8'))};
        process.stdout.write(JSON.stringify({roots:[...shaderRoots(app),...shaderPreludeFiles(app)],files:[...shaderFiles(app)].map(([name,bytes])=>[name,bytes.toString('utf8')])}));
    "#;
    let manifest_json = crate::shader_manifest_json(manifest);
    let mut command = crate::bun();
    command
        .args(["--input-type=module", "-e", code])
        .arg(gate)
        .arg(app_dir);
    let result = crate::bun_output_with_stdin(&mut command, manifest_json.as_bytes())
        .map_err(|e| format!("shader inventory: {}", crate::bun_error(e)))?;
    if !result.status.success() {
        return Err(format!(
            "shader inventory: {}",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    let inventory: serde_json::Value =
        serde_json::from_slice(&result.stdout).map_err(|e| e.to_string())?;
    for root in inventory["roots"].as_array().unwrap() {
        let path = Path::new(root.as_str().unwrap());
        if cargo && path.exists() {
            crate::cargo_line!("cargo:rerun-if-changed={}", path.display());
        }
    }
    let mut shaders = Vec::new();
    for pair in inventory["files"].as_array().unwrap() {
        let name = pair[0].as_str().unwrap();
        let digest = exact_gpu_reflect::interface_digest(pair[1].as_str().unwrap())
            .map_err(|e| format!("shader {name}: {e}"))?;
        shaders.push((
            name.trim_end_matches(".wgsl").to_string(),
            format!("{digest:016x}"),
        ));
    }
    if shaders.is_empty() {
        return Ok(serde_json::Value::Null);
    }
    shaders.sort();
    Ok(serde_json::json!(shaders
        .into_iter()
        .map(|(name, interface)| serde_json::json!({ "name": name, "interface": interface }))
        .collect::<Vec<_>>()))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// JSON with sorted keys and no whitespace: the same bytes for the same
/// inputs, whatever built the value.
pub(crate) fn canonical(v: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => out.push_str(&serde_json::to_string(s).unwrap_or_default()),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push(':');
                canonical(&map[*k], out);
            }
            out.push('}');
        }
    }
}
