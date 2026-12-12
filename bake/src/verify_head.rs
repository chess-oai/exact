use std::{
    borrow::Cow,
    collections::BTreeMap,
    io::{self, Read, Write},
};

use exact_update::{
    document, Baked, Envelope, FileCard, Trust, TrustRoot, MAX_ENVELOPE_BYTES, MAX_FILE_BYTES,
};
use serde::Deserialize;
use serde_json::{json, value::RawValue, Value};

const MAX_BATCH: usize = 64;
const MAX_RETIRED_CHUNKS: usize = 64;

fn app_id(head: &document::Members<'_>) -> Option<String> {
    let app = document::members(head.get("app")?.get().as_bytes()).ok()?;
    serde_json::from_str(app.get("id")?.get()).ok()
}

fn carried_json(raw: &RawValue, inline: bool) -> Result<Value, String> {
    let value = document::read(raw.get().as_bytes()).map_err(|error| error.to_string())?;
    let mut canonical_value = Cow::Borrowed(&value);
    // The former inline-to-blob encoder used the envelope's top-level signature omission.
    if inline && value.get("signature").is_some() {
        let mut unsigned = value.clone();
        unsigned.as_object_mut().unwrap().remove("signature");
        canonical_value = Cow::Owned(unsigned);
    }
    let canonical = exact_update::envelope::canonical_value(&canonical_value)?;
    Ok(json!({ "raw": raw.get(), "canonical": canonical, "value": value }))
}

fn file_card(card: &FileCard) -> Value {
    json!({ "url": card.url, "sha256": card.sha256, "bytes": card.bytes })
}

fn publisher_head(envelope: &Envelope) -> Value {
    let mut plan = file_card(&envelope.plan);
    if let Some(version) = envelope.format_version {
        plan["formatVersion"] = json!(version);
    }
    if let Some(schema) = &envelope.kernel_schema {
        plan["kernelSchema"] = json!(schema);
    }
    let assets = envelope.index.as_ref().map(|index| {
        let mut card = file_card(&index.card);
        card["count"] = json!(index.count);
        card
    });
    json!({
        "app": { "id": envelope.app_id, "name": envelope.app_name },
        "plan": plan,
        "stream": {
            "app": envelope.stream.app, "channel": envelope.stream.channel,
            "compatibilityId": envelope.stream.compatibility_id, "seq": envelope.stream.seq,
        },
        "assets": assets,
        "sunset": envelope.sunset.as_ref().map(|card| json!({ "message": card.message, "store": card.store })),
        "release": envelope.release,
        "signature": envelope.signature.as_ref().map(|signature| json!({ "keyId": signature.key_id })),
    })
}

fn baked_for(id: &str, channel: &str, inputs: &Value) -> Result<Baked, String> {
    let empty_sha = exact_update::sha256_hex(&[]);
    let compat = json!({
        "id": id, "inputs": inputs, "delivery": { "channel": channel },
        "embedded": { "seq": 0, "genesis": true, "assets": [], "plan": { "sha256": empty_sha, "bytes": 0 } },
    });
    Baked::from_compat_value(&compat, &[])
}

fn baked_from_inputs(id: &str, app: &str, channel: &str, inputs: &Value) -> Result<Baked, String> {
    if !inputs.is_object() {
        return Err("compat.inputs must be a JSON object".into());
    }
    let digest = exact_bake::compatibility_digest(inputs);
    if digest != id {
        return Err(format!("compat.inputs hashes to {digest}, not {id}"));
    }
    if inputs.get("app").and_then(Value::as_str) != Some(app) {
        return Err(format!("compat.inputs is not for app {app}"));
    }
    baked_for(id, channel, inputs)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HeadRequest {
    app: String,
    channel: String,
    compatibility_id: String,
    /// The trust roots of a request without cohort `inputs`; a request with them takes the inputs' `keys`, as the
    /// binary they describe does, so a large table crosses the frame once.
    keys: Option<BTreeMap<String, String>>,
    trust: String,
}

impl HeadRequest {
    fn baked(&self, inputs: Option<&Value>) -> Result<Baked, String> {
        let Some(inputs) = inputs else {
            debug_assert!(
                self.keys.is_some(),
                "run() admits a request without inputs only with keys"
            );
            let synthetic = json!({ "app": self.app, "trust": self.trust, "keys": self.keys });
            return baked_for(&self.compatibility_id, &self.channel, &synthetic);
        };
        debug_assert!(
            self.keys.is_none(),
            "run() admits a request with inputs only without keys"
        );
        let baked = baked_from_inputs(&self.compatibility_id, &self.app, &self.channel, inputs)?;
        if inputs.get("trust").and_then(Value::as_str) != Some(self.trust.as_str()) {
            return Err(format!("compat.inputs trust is not {}", self.trust));
        }
        if !baked.store_linked {
            return Err("compat.inputs links no update store".into());
        }
        Ok(baked)
    }

    fn inspect(&self, baked: &Baked, bytes: &[u8]) -> Result<Value, String> {
        debug_assert!(bytes.len() <= MAX_ENVELOPE_BYTES);
        let text = std::str::from_utf8(bytes)
            .map_err(|error| format!("the envelope is not UTF-8: {error}"))?;
        // A foreign version can use values this reader cannot decode. Discover its app ID
        // from the head's members before the installed reader interprets the document.
        let head = document::members(bytes);
        if let Some(id) = head
            .as_ref()
            .ok()
            .and_then(app_id)
            .filter(|id| !id.is_empty() && *id != self.app)
        {
            return Ok(json!({ "foreignApp": true, "problem": format!(
                "the head is for {id}; this binary is {}", self.app
            ) }));
        }
        let envelope = match Envelope::parse_for(bytes, &baked.embedded.verification_keys) {
            Ok(envelope) => envelope,
            Err(problem)
                if problem.starts_with("the envelope is not JSON:")
                    && serde_json::from_str::<&RawValue>(text).is_err() =>
            {
                return Ok(json!({ "problem": problem, "malformedJson": true }));
            }
            Err(problem) => return Err(problem),
        };
        envelope.validate_stream(&self.app, &self.channel, &self.compatibility_id)?;
        baked.embedded.verify(&envelope)?;
        let authenticated = envelope.signature.is_some();

        let head = head.map_err(|error| error.to_string())?;
        let inline_cohort = head
            .get("cohort")
            .map(|raw| carried_json(raw, true))
            .transpose()?;
        let cohort_card = head
            .get("cohortReceipt")
            .map(|raw| carried_json(raw, false))
            .transpose()?;
        Ok(json!({
            "authenticated": authenticated,
            "entryDigest": envelope.digest,
            "head": publisher_head(&envelope),
            "inlineCohort": inline_cohort,
            "cohortCard": cohort_card,
        }))
    }
}

pub(super) fn run() -> Result<(), String> {
    let mut input = io::stdin().lock();
    let req_bytes = read_frame(&mut input, "request", MAX_FILE_BYTES)?;
    let mut raw_req =
        document::read(&req_bytes).map_err(|error| format!("invalid request: {error}"))?;
    let Some(members) = raw_req.as_object_mut() else {
        return Err("invalid request: expected a JSON object".into());
    };
    let inputs = members.remove("inputs");
    if inputs.as_ref().is_some_and(|value| !value.is_object()) {
        return Err("invalid request: compat.inputs must be a JSON object".into());
    }
    // A member is named by being present: `"keys": null` beside `inputs` names the trust roots twice.
    let keys = members.get("keys");
    if keys.is_some_and(|value| !value.is_object()) {
        return Err("invalid request: keys must be a JSON object".into());
    }
    if keys.is_some() == inputs.is_some() {
        return Err(
            "invalid request: name the trust roots once, as keys or as compat.inputs.keys".into(),
        );
    }
    let request =
        HeadRequest::deserialize(raw_req).map_err(|error| format!("invalid request: {error}"))?;
    debug_assert_eq!(request.keys.is_some(), inputs.is_none());
    let mut output = io::stdout().lock();
    let baked = request.baked(inputs.as_ref());
    let mut seen = false;
    for _ in 0..MAX_BATCH {
        let mut length = [0; 4];
        if input
            .read(&mut length[..1])
            .map_err(|error| error.to_string())?
            == 0
        {
            return if !seen && inputs.is_some() {
                baked.map(|_| ())
            } else {
                Ok(())
            };
        }
        seen = true;
        input
            .read_exact(&mut length[1..])
            .map_err(|error| format!("reading frame length: {error}"))?;
        let length = u32::from_be_bytes(length) as usize;
        let answer = if length > MAX_ENVELOPE_BYTES {
            let discarded = io::copy(&mut input.by_ref().take(length as u64), &mut io::sink())
                .map_err(|error| format!("discarding oversized envelope frame: {error}"))?;
            if discarded != length as u64 {
                return Err(format!(
                    "oversized envelope frame ended after {discarded} of {length} bytes"
                ));
            }
            Err(format!(
                "the envelope is {length} bytes; the most is {MAX_ENVELOPE_BYTES}"
            ))
        } else {
            let mut bytes = vec![0; length];
            input
                .read_exact(&mut bytes)
                .map_err(|error| format!("reading envelope frame: {error}"))?;
            baked
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|baked| request.inspect(baked, &bytes))
        };
        let answer = answer.unwrap_or_else(|problem| json!({ "problem": problem }));
        reply(&mut output, answer)?;
    }
    if input.read(&mut [0]).map_err(|error| error.to_string())? != 0 {
        return Err(format!("a batch may contain at most {MAX_BATCH} envelopes"));
    }
    Ok(())
}

fn reply(output: &mut impl Write, answer: Value) -> Result<(), String> {
    serde_json::to_writer(&mut *output, &answer)
        .map_err(|error| format!("writing verifier reply: {error}"))?;
    writeln!(output).map_err(|error| format!("writing verifier reply: {error}"))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RetiredRequest {
    app: String,
    channel: String,
    compatibility_id: String,
    keys: BTreeMap<String, String>,
}

fn read_frame(input: &mut impl Read, name: &str, max: usize) -> Result<Vec<u8>, String> {
    let mut len = [0; 4];
    input
        .read_exact(&mut len)
        .map_err(|e| format!("reading {name} length: {e}"))?;
    let len = u32::from_be_bytes(len) as usize;
    if len > max {
        return Err(format!("the {name} is {len} bytes; the most is {max}"));
    }
    let mut bytes = Vec::new();
    match input.by_ref().take(len as u64).read_to_end(&mut bytes) {
        Ok(n) if n == len => Ok(bytes),
        Ok(n) => Err(format!("{name} frame ended after {n} of {len} bytes")),
        Err(e) => Err(format!("reading {name}: {e}")),
    }
}

fn read_optional_frame(
    input: &mut impl Read,
    name: &str,
    max: usize,
) -> Result<Option<Vec<u8>>, String> {
    let mut len = [0; 4];
    if input.read(&mut len[..1]).map_err(|e| e.to_string())? == 0 {
        return Ok(None);
    }
    input
        .read_exact(&mut len[1..])
        .map_err(|_| "trailing bytes after retired-head frames".to_string())?;
    let len = u32::from_be_bytes(len) as usize;
    if len > max {
        return Err(format!("the {name} is {len} bytes; the most is {max}"));
    }
    let mut bytes = Vec::new();
    match input.by_ref().take(len as u64).read_to_end(&mut bytes) {
        Ok(n) if n == len => Ok(Some(bytes)),
        Ok(n) => Err(format!("{name} frame ended after {n} of {len} bytes")),
        Err(e) => Err(format!("reading {name}: {e}")),
    }
}

fn head_has_chunked_receipt(head_bytes: &[u8]) -> bool {
    let Ok(head) = document::members(head_bytes) else {
        return false;
    };
    let Some(raw_card) = head.get("cohortReceipt") else {
        return false;
    };
    read_json(raw_card.get().as_bytes(), "the cohort receipt card")
        .ok()
        .and_then(|card| card.get("chunked")?.as_bool())
        == Some(true)
}

fn read_json(bytes: &[u8], what: &str) -> Result<Value, String> {
    document::read(bytes).map_err(|e| format!("{what} is not JSON: {e}"))
}

fn same_js_normalized(exact: &Value, published: &Value) -> bool {
    match (exact, published) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => {
            a == b
                || a.as_f64()
                    .zip(b.as_f64())
                    .is_some_and(|(x, y)| x.is_finite() && x == y)
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|(x, y)| same_js_normalized(x, y))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, va)| b.get(k).is_some_and(|vb| same_js_normalized(va, vb)))
        }
        _ => false,
    }
}

fn check_blob_card(
    card: &serde_json::Map<String, Value>,
    bytes: &[u8],
    what: &str,
) -> Result<(), String> {
    let sha = exact_update::sha256_hex(bytes);
    let bytes_ok = card.get("bytes").and_then(Value::as_u64) == Some(bytes.len() as u64);
    if !bytes_ok || card.get("sha256").and_then(Value::as_str) != Some(sha.as_str()) {
        return Err(format!("{what} does not match its card"));
    }
    Ok(())
}

fn receipt_from_head(
    head_bytes: &[u8],
    receipt_bytes: &[u8],
    chunks: &[Vec<u8>],
) -> Result<Value, String> {
    let head =
        document::members(head_bytes).map_err(|e| format!("the envelope is not JSON: {e}"))?;
    if let Some(raw_card) = head.get("cohortReceipt") {
        let card = read_json(raw_card.get().as_bytes(), "the cohort receipt card")?;
        let Some(obj) = card.as_object() else {
            return Err("the cohort receipt is not a file card".into());
        };
        let chunked = match obj.get("chunked") {
            None => false,
            Some(Value::Bool(true)) => true,
            Some(_) => return Err("the cohort receipt has an invalid chunked flag".into()),
        };
        if receipt_bytes.is_empty() {
            return Err(if chunked {
                "the chunked cohort receipt manifest is missing".into()
            } else {
                "the cohort receipt blob is missing".into()
            });
        }
        check_blob_card(obj, receipt_bytes, "the cohort receipt blob")?;
        if !chunked {
            return read_json(receipt_bytes, "the cohort receipt");
        }
        let manifest = read_json(receipt_bytes, "the cohort receipt manifest")?;
        let Some(cards) = manifest
            .get("chunks")
            .and_then(Value::as_array)
            .filter(|c| !c.is_empty())
        else {
            return Err("the cohort receipt manifest has no chunks".into());
        };
        if cards.len() > MAX_RETIRED_CHUNKS {
            return Err(format!(
                "the cohort receipt manifest names {} chunks; the most is {MAX_RETIRED_CHUNKS}",
                cards.len()
            ));
        }
        if chunks.len() != cards.len() {
            return Err(format!(
                "the cohort receipt supplied {} chunks; its manifest names {}",
                chunks.len(),
                cards.len()
            ));
        }
        let mut assembled = Vec::new();
        for (chunk_card, chunk_bytes) in cards.iter().zip(chunks.iter()) {
            let Some(chunk_obj) = chunk_card.as_object() else {
                return Err("a cohort receipt chunk is not a file card".into());
            };
            check_blob_card(chunk_obj, chunk_bytes, "a cohort receipt chunk")?;
            assembled.extend_from_slice(chunk_bytes);
        }
        return read_json(&assembled, "the cohort receipt");
    }
    let Some(raw) = head.get("cohort") else {
        return Err("the head names no cohort receipt".into());
    };
    read_json(raw.get().as_bytes(), "the inline cohort")
}

fn check_retired(
    req: &RetiredRequest,
    exact_inputs: Option<&Value>,
    head: &[u8],
    receipt: &[u8],
    chunks: &[Vec<u8>],
) -> Result<Value, String> {
    debug_assert!(head.len() <= MAX_ENVELOPE_BYTES && receipt.len() <= MAX_FILE_BYTES);
    let id = &req.compatibility_id;
    let receipt = receipt_from_head(head, receipt, chunks)?;
    let Some(inputs) = receipt.pointer("/compat/inputs").filter(|v| v.is_object()) else {
        return Err("the cohort receipt holds no compat.inputs object".into());
    };
    let baked = match baked_from_inputs(id, &req.app, &req.channel, inputs) {
        Ok(baked) => baked,
        Err(err) => match exact_inputs {
            Some(local) if same_js_normalized(local, inputs) => {
                baked_from_inputs(id, &req.app, &req.channel, local)?
            }
            _ => return Err(err),
        },
    };
    if baked.embedded.trust != Trust::Production {
        return Err("compat.inputs is not production trust".into());
    }
    let envelope = Envelope::parse_for(head, &baked.embedded.verification_keys)?;
    envelope.validate_stream(&req.app, &req.channel, id)?;
    baked.embedded.verify(&envelope)?;
    debug_assert!(!baked.embedded.verification_keys.is_empty() && envelope.signature.is_some());
    let entries = req.keys.iter().map(|(k, v)| (k.as_str(), v.as_str()));
    let manifest = TrustRoot::parse_table("manifest keys", entries)?;
    if baked.embedded.verification_keys == manifest {
        return Err("the stream's key table matches the manifest's".into());
    }
    Ok(json!({ "retired": true, "platform": inputs.get("platform").and_then(Value::as_str) }))
}

pub(super) fn run_retired() -> Result<(), String> {
    let mut input = io::stdin().lock();
    let req_bytes = read_frame(&mut input, "request", MAX_FILE_BYTES)?;
    let head = read_frame(&mut input, "envelope", MAX_ENVELOPE_BYTES)?;
    let receipt = read_frame(&mut input, "cohort receipt", MAX_FILE_BYTES)?;
    let mut chunks = Vec::new();
    if head_has_chunked_receipt(&head) {
        while let Some(chunk) =
            read_optional_frame(&mut input, "cohort receipt chunk", MAX_FILE_BYTES)?
        {
            if chunks.len() >= MAX_RETIRED_CHUNKS {
                return Err(format!(
                    "too many cohort receipt chunks; the most is {MAX_RETIRED_CHUNKS}"
                ));
            }
            chunks.push(chunk);
        }
    } else if input.read(&mut [0]).map_err(|e| e.to_string())? != 0 {
        return Err("trailing bytes after retired-head frames".into());
    }
    let mut raw_req = read_json(&req_bytes, "request")?;
    let Some(members) = raw_req.as_object_mut() else {
        return Err("invalid request: expected a JSON object".into());
    };
    let exact_inputs = members.remove("inputs");
    if exact_inputs.as_ref().is_some_and(|v| !v.is_object()) {
        return Err("invalid request: compat.inputs must be a JSON object".into());
    }
    let req = RetiredRequest::deserialize(raw_req).map_err(|e| format!("invalid request: {e}"))?;
    if req.app.is_empty() || req.channel.is_empty() || req.compatibility_id.is_empty() {
        return Err("invalid request: app, channel and compatibilityId must be nonempty".into());
    }
    let answer = check_retired(&req, exact_inputs.as_ref(), &head, &receipt, &chunks)
        .unwrap_or_else(|p| json!({ "problem": p }));
    reply(&mut io::stdout().lock(), answer)
}
