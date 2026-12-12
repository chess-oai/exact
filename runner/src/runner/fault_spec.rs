//! Wire encoding, size bounds, and validation for driver fault entries (LLP 1103).

use super::{
    headers_to_json, parse_fixture_headers, stream_fixture_json, Fault, FaultFamily, Response,
};

pub(super) const PAYLOAD_KEYS: &[&str] = &[
    "status",
    "headers",
    "body",
    "afterMs",
    "hold",
    "holdSource",
    "source",
    "answer",
    "message",
    "stream",
];

pub(super) fn response_json(response: &Response, after_ms: u32) -> serde_json::Value {
    let mut value = serde_json::json!({"status": response.status,
        "headers": headers_to_json(&response.headers),
        "body": String::from_utf8_lossy(&response.body)});
    if after_ms != 0 {
        value["afterMs"] = after_ms.into();
    }
    value
}

pub(super) fn is_http_token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

pub(super) fn check_method(method: &str) -> Result<String, String> {
    if !is_http_token(method) {
        return Err("answer fetch: method must be an HTTP token".into());
    }
    Ok(method.into())
}

pub(in crate::runner) fn check_hold_method(method: &str) -> Result<String, String> {
    if !is_http_token(method) {
        return Err("hold fetch: method must be an HTTP token".into());
    }
    Ok(method.to_ascii_uppercase())
}

pub(super) fn check_hold_source(source: &str) -> Result<(), String> {
    if source.is_empty() || source.contains(['\0', '\t', '\r', '\n']) {
        return Err("hold source needs a source name without NUL, tabs or newlines".into());
    }
    let fact = if exact_plan::runner_owned_source(source) {
        "a runner-owned source"
    } else if crate::native_geometry::is_geometry(source) {
        "a geometry fact"
    } else {
        return Ok(());
    };
    Err(format!(
        "hold source {source}: `{source}` is {fact} and cannot be held"
    ))
}

pub(super) fn parse_response(value: &serde_json::Value) -> Result<(Response, u32), String> {
    let bad = || {
        "answer fetch needs a status (200–599, excluding redirects), string headers and a text body of at most 64 KiB".to_string()
    };
    let status = value["status"]
        .as_u64()
        .filter(|n| (200..=599).contains(n) && ![301, 302, 303, 307, 308].contains(n))
        .ok_or_else(bad)? as u16;
    let body = value["body"].as_str().ok_or_else(bad)?;
    if body.len() > 64 * 1024 || ([204, 205, 304].contains(&status) && !body.is_empty()) {
        return Err(bad());
    }
    let headers = parse_fixture_headers(value.get("headers"), "answer fetch")?;
    let after_ms = value
        .get("afterMs")
        .map(|v| {
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| "answer fetch: invalid delay in milliseconds".to_string())
        })
        .transpose()?
        .unwrap_or(0);
    Ok((
        Response {
            status,
            headers,
            body: body.as_bytes().to_vec(),
        },
        after_ms,
    ))
}

pub(super) fn table_spec(entries: &[Fault]) -> String {
    let n = |c: Option<u32>| c.map_or("-".to_string(), |n| n.to_string());
    entries
        .iter()
        .map(|f| {
            let escape_prefix = f.escapes_prefix();
            let payload = if escape_prefix {
                serde_json::json!({ "prefix": f.prefix }).to_string()
            } else if f.family == FaultFamily::Hold {
                r#"{"hold":true}"#.to_string()
            } else if f.family == FaultFamily::HoldSource {
                r#"{"holdSource":true}"#.to_string()
            } else if f.family == FaultFamily::Source {
                if let Some(answer) = &f.source_value {
                    format!("{{\"source\":true,\"answer\":{answer}}}")
                } else {
                    match &f.message {
                        Some(msg) => {
                            serde_json::json!({ "source": true, "message": msg }).to_string()
                        }
                        None => serde_json::json!({ "source": true }).to_string(),
                    }
                }
            } else if let Some(stream) = &f.stream {
                serde_json::json!({ "stream": stream_fixture_json(stream) }).to_string()
            } else {
                f.response
                    .as_ref()
                    .map(|r| response_json(r, f.after_ms).to_string())
                    .unwrap_or_default()
            };
            format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}{}\n",
                if escape_prefix { "" } else { f.prefix.as_str() },
                n(f.times),
                n(f.left),
                f.hits,
                u8::from(f.armed),
                payload,
                f.failure_hits,
                f.method
                    .as_ref()
                    .map(|m| format!("\t{m}"))
                    .unwrap_or_default()
            )
        })
        .collect()
}

pub(super) fn table_bytes(entries: &[Fault]) -> usize {
    // Both cumulative counts can grow while the table must remain reloadable.
    let growth: usize = entries
        .iter()
        .map(|f| 20 - f.hits.to_string().len() - f.failure_hits.to_string().len())
        .sum();
    let rust_len = table_spec(entries).len();
    // Check the browser carrier's `JSON.stringify` encoding separately from the
    // reload wire: ECMA-262 expands numbers like `1e20` while the wire keeps `-0.0`.
    let (wire_answers, js_answers) = entries
        .iter()
        .filter(|f| f.family == FaultFamily::Source)
        .filter_map(|f| f.source_value.as_ref())
        .fold((0usize, 0usize), |(wire, js), answer| {
            (
                wire.saturating_add(answer.to_string().len()),
                js.saturating_add(crate::json::js_json_len(answer)),
            )
        });
    debug_assert!(rust_len >= wire_answers);
    let browser_len = (rust_len - wire_answers).saturating_add(js_answers);
    rust_len.max(browser_len).saturating_add(growth)
}

pub(super) fn table_fits(entries: &[Fault]) -> Result<(), String> {
    table_fits_extra(entries, 0)
}

pub(super) fn table_fits_extra(entries: &[Fault], extra_bytes: usize) -> Result<(), String> {
    if !entries.iter().any(Fault::has_payload) {
        return Ok(());
    }
    if table_bytes(entries).saturating_add(extra_bytes) > 65536 {
        return Err("answer fetch: launch fixtures exceed 64 KiB".into());
    }
    Ok(())
}
