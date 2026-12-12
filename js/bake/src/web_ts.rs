//! `--web-ts <script.js> <plan.plan>` (expo/exact#3608): runs a bundled
//! TypeScript entry in Hermes under an interruptible per-operation execution
//! deadline covering both module initialization and source calls, serving
//! line-delimited JSON requests for `exact-logic-bake` during mixed web bakes.
//! Keeping this runner in `exact-js-bake` leaves `exact-logic-bake` free of
//! Hermes so Rust-only web builds never require Hermes.

use exact_plan::{Plan, Value};
use exact_runner::{Answer, DataError, DataSource, Store, Target};
use serde_json::{json, Value as Json};
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

const DEADLINE: Duration = Duration::from_millis(5_000);
const MAX_OPS: usize = 65_536;

fn send(out: &mut impl Write, line: &Json) -> bool {
    writeln!(out, "{line}").and_then(|_| out.flush()).is_ok()
}

fn decode_bytes(v: &Json) -> Result<Vec<u8>, String> {
    let arr = v.as_array().ok_or("expected byte array")?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let b = item
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .ok_or("byte out of range")?;
        out.push(b);
    }
    Ok(out)
}

fn decode_target(v: &Json) -> Result<Option<Target>, String> {
    if v.is_null() {
        return Ok(None);
    }
    let kind = v["kind"].as_str().ok_or("target kind missing")?;
    let row = v["row"].as_u64().ok_or("target row missing")? as usize;
    match kind {
        "resource" => Ok(Some(Target::Resource(row))),
        "mutation" => Ok(Some(Target::Mutation(row))),
        "sent" => {
            let send = v["send"].as_u64().ok_or("target send missing")?;
            Ok(Some(Target::Sent(row, send)))
        }
        other => Err(format!("unknown target kind: {other}")),
    }
}

fn encode_error(err: DataError) -> Json {
    match err {
        DataError::UnknownSource(m) => json!({"kind": "err", "variant": "unknown", "message": m}),
        DataError::BadArguments(m) => json!({"kind": "err", "variant": "bad_args", "message": m}),
        DataError::Unavailable(m) => json!({"kind": "err", "variant": "unavailable", "message": m}),
        DataError::DeferredAtBake {
            message,
            warning,
            fact,
        } => {
            json!({"kind": "err", "variant": "deferred", "message": message, "warning": warning, "fact": fact})
        }
        DataError::Interface(m) => json!({"kind": "err", "variant": "interface", "message": m}),
        DataError::Failed(code, message, reason) => json!({
            "kind": "err",
            "variant": "failed",
            "code": code.name(),
            "message": message,
            "reason": reason
        }),
        DataError::Overrun(m) => json!({"kind": "err", "variant": "overrun", "message": m}),
    }
}

fn init_module(bytecode: &[u8], plan: &Plan) -> Result<exact_js::Module, String> {
    let mut module = exact_js::Module::inspect_with_deadline(bytecode.to_vec(), DEADLINE)?;
    // Build-time execution is bounded by the interruptible `DEADLINE` watchdog
    // rather than the 100 ms device turn budget (LLP 1027 §6).
    module.set_budget_ms(f64::INFINITY);
    module.bind(plan);
    Ok(module)
}

pub(super) fn run(script: &Path, plan_path: &Path) -> ExitCode {
    let mut out = std::io::stdout().lock();
    let plan = match std::fs::read(plan_path)
        .map_err(|e| format!("{}: {e}", plan_path.display()))
        .and_then(|bytes| Plan::decode(&bytes).map_err(|e| format!("{e:?}")))
    {
        Ok(plan) => plan,
        Err(error) => {
            let _ = send(&mut out, &json!({"ok": false, "error": error}));
            return ExitCode::from(1);
        }
    };
    let bytecode = match crate::mixed::compile_web_script(script) {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = send(&mut out, &json!({"ok": false, "error": error}));
            return ExitCode::from(1);
        }
    };
    let mut module = match init_module(&bytecode, &plan) {
        Ok(module) => module,
        Err(error) => {
            let _ = send(&mut out, &json!({"ok": false, "error": error}));
            return ExitCode::from(1);
        }
    };

    let (amb_clock, amb_entropy) = module.ambient_taint("");
    if !send(
        &mut out,
        &json!({
            "ok": true,
            "appId": module.app_id(),
            "grants": module.grants(),
            "ambient": [amb_clock, amb_entropy],
        }),
    ) {
        return ExitCode::from(1);
    }

    let stdin = std::io::stdin();
    for line in stdin.lock().lines().take(MAX_OPS) {
        let Ok(line) = line else {
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        let req: Json = match serde_json::from_str(&line) {
            Ok(req) => req,
            Err(error) => {
                let _ = send(&mut out, &json!({"ok": false, "error": error.to_string()}));
                return ExitCode::from(1);
            }
        };
        let reply = match req["op"].as_str() {
            Some("reset") => match init_module(&bytecode, &plan) {
                Ok(fresh) => {
                    module = fresh;
                    let (amb_clock, amb_entropy) = module.ambient_taint("");
                    json!({
                        "ok": true,
                        "appId": module.app_id(),
                        "grants": module.grants(),
                        "ambient": [amb_clock, amb_entropy],
                    })
                }
                Err(error) => json!({"ok": false, "error": error}),
            },
            Some("render_web") => {
                module.render_web(None);
                json!({"ok": true})
            }
            Some("discard") => {
                if let Some(token) = req["token"].as_u64() {
                    module.discard(token);
                }
                json!({"ok": true})
            }
            Some("forgotten") => {
                let empty = Store::new(module.grants(), []);
                module.forgotten(&empty, &[]);
                json!({"ok": true})
            }
            Some("answer") => handle_answer(&mut module, &req),
            Some("query") => handle_query(&mut module, &req),
            other => json!({"ok": false, "error": format!("unknown op: {other:?}")}),
        };
        let fatal_timeout = reply["kind"].as_str() == Some("timeout");
        if !send(&mut out, &reply) || fatal_timeout {
            return if fatal_timeout {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            };
        }
    }
    ExitCode::SUCCESS
}

fn handle_query(module: &mut exact_js::Module, req: &Json) -> Json {
    let Some(source) = req["source"].as_str() else {
        return json!({"ok": false, "error": "query source missing"});
    };
    let args = match decode_bytes(&req["args"]).and_then(|b| {
        Value::from_bytes(&b)
            .map_err(|e| format!("{e:?}"))
            .and_then(|v| match v {
                Value::List(items) => Ok(items),
                _ => Err("query args must be a list".into()),
            })
    }) {
        Ok(args) => args,
        Err(error) => return json!({"ok": false, "error": error}),
    };
    let (result, timed_out) = module.with_deadline(DEADLINE, |m| m.query(source, &args));
    if timed_out {
        return json!({
            "ok": true,
            "kind": "timeout",
            "message": format!("app.ts source `{source}` exceeded the {} ms web-bake deadline", DEADLINE.as_millis()),
        });
    }
    let (amb_clock, amb_entropy) = module.ambient_taint(source);
    let mut body = match result {
        Ok(value) => json!({"kind": "now", "value": value.to_bytes()}),
        Err(err) => encode_error(err),
    };
    body["ok"] = json!(true);
    body["ambient"] = json!([amb_clock, amb_entropy]);
    body
}

fn handle_answer(module: &mut exact_js::Module, req: &Json) -> Json {
    let Some(source) = req["source"].as_str() else {
        return json!({"ok": false, "error": "answer source missing"});
    };
    let target = match decode_target(&req["target"]) {
        Ok(target) => target,
        Err(error) => return json!({"ok": false, "error": error}),
    };
    let args = match decode_bytes(&req["args"]).and_then(|b| {
        Value::from_bytes(&b)
            .map_err(|e| format!("{e:?}"))
            .and_then(|v| match v {
                Value::List(items) => Ok(items),
                _ => Err("answer args must be a list".into()),
            })
    }) {
        Ok(args) => args,
        Err(error) => return json!({"ok": false, "error": error}),
    };
    let mut snapshot = Vec::new();
    if let Some(entries) = req["snapshot"].as_array() {
        for entry in entries {
            let Some(pair) = entry.as_array().filter(|a| a.len() == 2) else {
                return json!({"ok": false, "error": "invalid snapshot entry"});
            };
            let Some(name) = pair[0].as_str() else {
                return json!({"ok": false, "error": "invalid snapshot key"});
            };
            let bytes = match decode_bytes(&pair[1]) {
                Ok(b) => b,
                Err(error) => return json!({"ok": false, "error": error}),
            };
            snapshot.push((name.to_owned(), bytes));
        }
    }
    let mut store = Store::new(module.grants(), snapshot);
    if let Some(ms) = req["clockMs"].as_f64() {
        store.set_clock_ms(ms);
    }
    if let Some(epoch) = req["epochAtZero"].as_f64() {
        store.set_epoch_at_zero(epoch);
    }
    store.set_call(req["call"].as_u64());

    let (reads_0, draws_0, clocks_0, natives_0) = store.observations();
    let facts_0 = store.fact_reads();
    let (result, timed_out) = module.with_deadline(DEADLINE, |m| match target {
        Some(target) => m.answer_for(target, &mut store, source, &args),
        None => m.answer(&mut store, source, &args),
    });
    if timed_out {
        return json!({
            "ok": true,
            "kind": "timeout",
            "message": format!("app.ts source `{source}` exceeded the {} ms web-bake deadline", DEADLINE.as_millis()),
        });
    }
    let (reads_1, draws_1, clocks_1, natives_1) = store.observations();
    let facts_1 = store.fact_reads();
    let writes: Vec<Json> = store
        .take_writes()
        .into_iter()
        .map(|w| {
            json!({
                "name": w.name,
                "value": w.value,
                "durable": w.durable,
            })
        })
        .collect();
    let (read_keys, unkeyed_read) = store.take_read_keys();
    let (written_keys, unkeyed_write) = store.take_written_keys();
    let (amb_clock, amb_entropy) = module.ambient_taint(source);
    let mut body = match result {
        Ok(Answer::Now(value)) => json!({"kind": "now", "value": value.to_bytes()}),
        Ok(Answer::Later(request)) => json!({
            "kind": "later",
            "continuation": request.continuation,
            "url": request.url,
        }),
        Err(err) => encode_error(err),
    };
    body["ok"] = json!(true);
    body["obs"] = json!([
        reads_1.saturating_sub(reads_0),
        draws_1.saturating_sub(draws_0),
        clocks_1.saturating_sub(clocks_0),
        natives_1.saturating_sub(natives_0),
        facts_1.saturating_sub(facts_0),
    ]);
    body["writes"] = json!(writes);
    body["readKeys"] = json!(read_keys);
    body["unkeyedRead"] = json!(unkeyed_read);
    body["writtenKeys"] = json!(written_keys);
    body["unkeyedWrite"] = json!(unkeyed_write);
    body["ambient"] = json!([amb_clock, amb_entropy]);
    body
}
