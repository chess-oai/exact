use exact_update::{canonical_bytes, sha256_hex, MAX_ENVELOPE_BYTES};
use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Stdio},
    sync::OnceLock,
};

const COMPOSITE_FIXTURE: &[u8] =
    include_bytes!("../../../update/tests/it/fixtures/trust/bun-composite-head.json");
const APP: &str = "com.exact.retired";
const CHANNEL: &str = "prod";

struct Keys {
    a_pub: String,
    a_pem: String,
    b_pub: String,
    b_pem: String,
}

fn keys() -> &'static Keys {
    static KEYS: OnceLock<Keys> = OnceLock::new();
    KEYS.get_or_init(|| {
        let out = exact_bake::bun()
            .args([
                "-e",
                r#"
const { generateKeyPairSync } = require('node:crypto');
const make = () => {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  return {
    pub: publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64'),
    pem: privateKey.export({ type: 'pkcs8', format: 'pem' }),
  };
};
process.stdout.write(JSON.stringify({ a: make(), b: make() }));
"#,
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        Keys {
            a_pub: v["a"]["pub"].as_str().unwrap().into(),
            a_pem: v["a"]["pem"].as_str().unwrap().into(),
            b_pub: v["b"]["pub"].as_str().unwrap().into(),
            b_pem: v["b"]["pem"].as_str().unwrap().into(),
        }
    })
}

fn sign_batch(items: &[(&str, &str, Vec<u8>)]) -> Vec<Value> {
    let payload: Vec<Value> = items
        .iter()
        .map(|(pem, key_id, canonical)| {
            json!({ "pem": pem, "keyId": key_id, "body": String::from_utf8(canonical.clone()).unwrap() })
        })
        .collect();
    let mut child = exact_bake::bun()
        .args([
            "-e",
            r#"
const { sign } = require('node:crypto');
const items = JSON.parse(require('node:fs').readFileSync(0, 'utf8'));
const out = items.map(({ pem, keyId, body }) => ({
  keyId,
  ed25519: sign(null, Buffer.from(body), pem).toString('base64'),
}));
process.stdout.write(JSON.stringify(out));
"#,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&payload).unwrap())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn frame(parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        out.extend_from_slice(&u32::try_from(part.len()).unwrap().to_be_bytes());
        out.extend_from_slice(part);
    }
    out
}

fn run_retired_raw(stdin_bytes: &[u8]) -> Result<Value, String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_exact-bake"))
        .args(["verify-head", "--retired"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(stdin_bytes);
    let out = child.wait_with_output().unwrap();
    if out.status.success() {
        let text = String::from_utf8(out.stdout).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1, "expected one reply line, got: {text:?}");
        Ok(serde_json::from_str(lines[0]).unwrap())
    } else {
        Err(String::from_utf8(out.stderr).unwrap())
    }
}

fn run_retired(request: &Value, head: &[u8], receipt: &[u8]) -> Value {
    let req_bytes = serde_json::to_vec(request).unwrap();
    run_retired_raw(&frame(&[&req_bytes, head, receipt])).unwrap()
}

fn inputs_for(app: &str, trust: &str, platform: &str, keys: Value) -> Value {
    json!({
        "app": app, "platform": platform, "store": { "L": "A" },
        "executors": [], "trust": trust, "keys": keys,
    })
}

fn receipt_bytes_for(id: &str, inputs: &Value) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "version": 1,
        "compat": { "id": id, "inputs": inputs, "target": "aarch64-apple-ios" },
        "sources": {},
        "binary": "0".repeat(64),
    }))
    .unwrap()
}

fn unsigned_head(id: &str, cohort_card: Option<Value>, inline_cohort: Option<Value>) -> Value {
    let plan_bytes = b"plan";
    let mut head = json!({
        "exact": 1,
        "app": { "id": APP, "name": "Retired" },
        "plan": {
            "url": "../../blobs/plan",
            "sha256": sha256_hex(plan_bytes),
            "bytes": plan_bytes.len(),
            "formatVersion": 4,
            "kernelSchema": "0".repeat(16),
        },
        "stream": { "app": APP, "channel": CHANNEL, "compatibilityId": id, "seq": 1 },
        "release": "r-1",
    });
    if let Some(card) = cohort_card {
        head["cohortReceipt"] = card;
    }
    if let Some(inline) = inline_cohort {
        head["cohort"] = inline;
    }
    head
}

fn card_for(bytes: &[u8]) -> Value {
    let sha = sha256_hex(bytes);
    json!({ "url": format!("../../blobs/{sha}"), "sha256": sha, "bytes": bytes.len() })
}

fn sign_all(mut heads: Vec<(&str, &str, Value)>) -> Vec<Vec<u8>> {
    let reqs: Vec<(&str, &str, Vec<u8>)> = heads
        .iter()
        .map(|(pem, key_id, head)| (*pem, *key_id, canonical_bytes(&head.to_string()).unwrap()))
        .collect();
    let sigs = sign_batch(&reqs);
    heads
        .iter_mut()
        .zip(sigs)
        .map(|((_, _, head), sig)| {
            head["signature"] = sig;
            serde_json::to_vec(head).unwrap()
        })
        .collect()
}

#[test]
fn retired_proof_accepts_rotated_tables_inline_cohort_and_unsorted_receipt_blobs() {
    let k = keys();
    let comp_fixture: Value = serde_json::from_slice(COMPOSITE_FIXTURE).unwrap();
    let comp_pub = comp_fixture["publicKey"].as_str().unwrap();

    // 1. Standard rotated Ed25519 table: stream trusts {a}, manifest trusts {b}.
    let inputs_a = inputs_for(APP, "production", "ios", json!({ "a": k.a_pub }));
    let id_a = exact_bake::compatibility_digest(&inputs_a);
    let receipt_a = receipt_bytes_for(&id_a, &inputs_a);
    let head_a_unsigned = unsigned_head(&id_a, Some(card_for(&receipt_a)), None);

    // 2. Inline cohort head (no cohortReceipt card).
    let inline_val = json!({
        "version": 1,
        "compat": { "id": id_a, "inputs": inputs_a, "target": "aarch64-apple-ios" },
        "sources": {},
        "binary": "0".repeat(64),
    });
    let head_inline_unsigned = unsigned_head(&id_a, None, Some(inline_val));

    // 3. Receipt blob with whitespace and unsorted members, whose card commits to those bytes.
    let messy_receipt = format!(
        "{{\n  \"sources\": {{}},\n  \"compat\": {{\n    \"target\": \"aarch64-apple-ios\",\n    \"inputs\": {{\n      \"trust\": \"production\",\n      \"keys\": {{ \"a\": {:?} }},\n      \"executors\": [],\n      \"store\": {{ \"L\": \"A\" }},\n      \"platform\": \"macos\",\n      \"app\": {:?}\n    }},\n    \"id\": \"ignored\"\n  }},\n  \"version\": 1\n}}\n",
        k.a_pub, APP
    );
    let messy_inputs = inputs_for(APP, "production", "macos", json!({ "a": k.a_pub }));
    let id_messy = exact_bake::compatibility_digest(&messy_inputs);
    let messy_receipt = messy_receipt.replace("\"ignored\"", &format!("{id_messy:?}"));
    let messy_bytes = messy_receipt.as_bytes();
    let head_messy_unsigned = unsigned_head(&id_messy, Some(card_for(messy_bytes)), None);

    // 4. Literal `$serde_json::private::RawValue` key id works as an ordinary key id.
    let raw_id = "$serde_json::private::RawValue";
    let inputs_raw = inputs_for(APP, "production", "linux", json!({ raw_id: k.a_pub }));
    let id_raw = exact_bake::compatibility_digest(&inputs_raw);
    let receipt_raw = receipt_bytes_for(&id_raw, &inputs_raw);
    let head_raw_unsigned = unsigned_head(&id_raw, Some(card_for(&receipt_raw)), None);

    let signed = sign_all(vec![
        (&k.a_pem, "a", head_a_unsigned),
        (&k.a_pem, "a", head_inline_unsigned),
        (&k.a_pem, "a", head_messy_unsigned),
        (&k.a_pem, raw_id, head_raw_unsigned),
    ]);

    // Different key id -> proven, returning only retired + platform (no inputs, no receipt).
    let req_b = json!({ "app": APP, "channel": CHANNEL, "compatibilityId": id_a, "keys": { "b": k.b_pub } });
    let reply = run_retired(&req_b, &signed[0], &receipt_a);
    assert_eq!(reply, json!({ "retired": true, "platform": "ios" }));

    // Another key under the same key id -> proven.
    let req_same_id_other_key = json!({ "app": APP, "channel": CHANNEL, "compatibilityId": id_a, "keys": { "a": k.b_pub } });
    assert_eq!(
        run_retired(&req_same_id_other_key, &signed[0], &receipt_a),
        json!({ "retired": true, "platform": "ios" })
    );

    // Manifest holding a composite key (table of the other kind) -> proven.
    let req_comp = json!({ "app": APP, "channel": CHANNEL, "compatibilityId": id_a, "keys": { "a": comp_pub } });
    assert_eq!(
        run_retired(&req_comp, &signed[0], &receipt_a),
        json!({ "retired": true, "platform": "ios" })
    );

    // Inline cohort -> proven with empty receipt frame.
    assert_eq!(
        run_retired(&req_b, &signed[1], &[]),
        json!({ "retired": true, "platform": "ios" })
    );

    // Receipt blob with whitespace and unsorted members -> proven.
    let req_messy = json!({ "app": APP, "channel": CHANNEL, "compatibilityId": id_messy, "keys": { "b": k.b_pub } });
    assert_eq!(
        run_retired(&req_messy, &signed[2], messy_bytes),
        json!({ "retired": true, "platform": "macos" })
    );

    // Literal `$serde_json::private::RawValue` key id: different key proven, equal key refused.
    let req_raw_diff = json!({ "app": APP, "channel": CHANNEL, "compatibilityId": id_raw, "keys": { raw_id: k.b_pub } });
    assert_eq!(
        run_retired(&req_raw_diff, &signed[3], &receipt_raw),
        json!({ "retired": true, "platform": "linux" })
    );
    let req_raw_same = json!({ "app": APP, "channel": CHANNEL, "compatibilityId": id_raw, "keys": { raw_id: k.a_pub } });
    let same = run_retired(&req_raw_same, &signed[3], &receipt_raw);
    assert!(
        same["problem"].as_str().unwrap().contains("matches"),
        "{same}"
    );
    assert!(same.get("retired").is_none());
}

#[test]
fn retired_proof_refuses_every_unproven_case_and_equal_reordered_tables() {
    let k = keys();

    let inputs_a = inputs_for(APP, "production", "ios", json!({ "a": k.a_pub }));
    let id_a = exact_bake::compatibility_digest(&inputs_a);
    let receipt_a = receipt_bytes_for(&id_a, &inputs_a);

    // Multi-key table {a, b} for testing equal tables written in another member order.
    let inputs_ab = inputs_for(
        APP,
        "production",
        "ios",
        json!({ "a": k.a_pub, "b": k.b_pub }),
    );
    let id_ab = exact_bake::compatibility_digest(&inputs_ab);
    let receipt_ab = receipt_bytes_for(&id_ab, &inputs_ab);

    // Chunked card.
    let mut chunked_card = card_for(&receipt_a);
    chunked_card["chunked"] = json!(true);

    // Receipt for another app whose inputs still hash to its stream id.
    let inputs_other_app = inputs_for(
        "com.exact.other",
        "production",
        "ios",
        json!({ "a": k.a_pub }),
    );
    let id_other_app = exact_bake::compatibility_digest(&inputs_other_app);
    let receipt_other_app = receipt_bytes_for(&id_other_app, &inputs_other_app);

    // Development-trust receipt whose inputs hash to its stream id.
    let inputs_dev = inputs_for(APP, "development", "ios", json!({ "a": k.a_pub }));
    let id_dev = exact_bake::compatibility_digest(&inputs_dev);
    let receipt_dev = receipt_bytes_for(&id_dev, &inputs_dev);

    // Receipt whose inputs do NOT hash to id_a.
    let inputs_wrong_digest = inputs_for(APP, "production", "android", json!({ "a": k.a_pub }));
    let receipt_wrong_digest = receipt_bytes_for(&id_a, &inputs_wrong_digest);

    let head_a = unsigned_head(&id_a, Some(card_for(&receipt_a)), None);
    let head_resigned_b = unsigned_head(&id_a, Some(card_for(&receipt_a)), None);
    let head_ab = unsigned_head(&id_ab, Some(card_for(&receipt_ab)), None);
    let head_no_receipt = unsigned_head(&id_a, None, None);
    let head_chunked = unsigned_head(&id_a, Some(chunked_card), None);
    let head_wrong_digest = unsigned_head(&id_a, Some(card_for(&receipt_wrong_digest)), None);
    let head_other_app = unsigned_head(&id_other_app, Some(card_for(&receipt_other_app)), None);
    let head_dev = unsigned_head(&id_dev, Some(card_for(&receipt_dev)), None);
    let head_unsigned =
        serde_json::to_vec(&unsigned_head(&id_a, Some(card_for(&receipt_a)), None)).unwrap();

    let signed = sign_all(vec![
        (&k.a_pem, "a", head_a),
        (&k.b_pem, "b", head_resigned_b),
        (&k.a_pem, "a", head_ab),
        (&k.a_pem, "a", head_no_receipt),
        (&k.a_pem, "a", head_chunked),
        (&k.a_pem, "a", head_wrong_digest),
        (&k.a_pem, "a", head_other_app),
        (&k.a_pem, "a", head_dev),
    ]);

    let req_b = |id: &str| json!({ "app": APP, "channel": CHANNEL, "compatibilityId": id, "keys": { "b": k.b_pub } });
    let assert_problem = |label: &str, reply: Value, needle: &str| {
        assert!(
            reply.get("retired").is_none(),
            "{label}: unexpected retired: {reply}"
        );
        let problem = reply["problem"].as_str().unwrap_or_default();
        assert!(
            problem.contains(needle),
            "{label}: expected {needle:?} in {reply}"
        );
    };

    // 1. Altered head (1 byte changed).
    let altered = String::from_utf8(signed[0].clone())
        .unwrap()
        .replace("r-1", "r-2");
    assert_problem(
        "altered head",
        run_retired(&req_b(&id_a), altered.as_bytes(), &receipt_a),
        "does not verify",
    );

    // 2. Head re-signed with the manifest's new key (not in the stream's own table).
    assert_problem(
        "signed with manifest key",
        run_retired(&req_b(&id_a), &signed[1], &receipt_a),
        "does not carry",
    );

    // 3. Stream's table IS the manifest's (same order, different member order, and damaged).
    let req_a = json!({ "app": APP, "channel": CHANNEL, "compatibilityId": id_a, "keys": { "a": k.a_pub } });
    assert_problem(
        "same table",
        run_retired(&req_a, &signed[0], &receipt_a),
        "matches",
    );
    assert_problem(
        "damaged on current stream",
        run_retired(&req_a, altered.as_bytes(), &receipt_a),
        "does not verify",
    );
    // Equal tables written in reversed member order: {"b": ..., "a": ...} raw JSON bytes.
    let reordered_req = format!(
        r#"{{"app":{APP:?},"channel":{CHANNEL:?},"compatibilityId":{id_ab:?},"keys":{{"b":{:?},"a":{:?}}}}}"#,
        k.b_pub, k.a_pub
    );
    let reordered_reply =
        run_retired_raw(&frame(&[reordered_req.as_bytes(), &signed[2], &receipt_ab])).unwrap();
    assert_problem("reordered equal tables", reordered_reply, "matches");

    // 4. No receipt named.
    assert_problem(
        "no receipt",
        run_retired(&req_b(&id_a), &signed[3], &[]),
        "no cohort receipt",
    );

    // 5. Chunked card.
    assert_problem(
        "chunked card",
        run_retired(&req_b(&id_a), &signed[4], &[]),
        "chunked",
    );

    // 6. Blob absent.
    assert_problem(
        "blob absent",
        run_retired(&req_b(&id_a), &signed[0], &[]),
        "missing",
    );
    // Part-order check: missing blob on same-table stream reports Part 1 (missing), not Part 3 (matches).
    assert_problem(
        "order: missing blob first",
        run_retired(&req_a, &signed[0], &[]),
        "missing",
    );

    // 7. Blob not the card's bytes.
    let mut tampered_blob = receipt_a.clone();
    tampered_blob.push(b' ');
    assert_problem(
        "blob tampered",
        run_retired(&req_b(&id_a), &signed[0], &tampered_blob),
        "does not match",
    );

    // 8. Inputs do not hash to the id.
    assert_problem(
        "wrong digest",
        run_retired(&req_b(&id_a), &signed[5], &receipt_wrong_digest),
        "hashes to",
    );

    // 9. Inputs for another app.
    assert_problem(
        "other app inputs",
        run_retired(&req_b(&id_other_app), &signed[6], &receipt_other_app),
        "not for app",
    );

    // 10. Not production trust.
    assert_problem(
        "dev trust",
        run_retired(&req_b(&id_dev), &signed[7], &receipt_dev),
        "production trust",
    );

    // 11. Unsigned head.
    assert_problem(
        "unsigned head",
        run_retired(&req_b(&id_a), &head_unsigned, &receipt_a),
        "unsigned",
    );

    // 12. Wrong channel.
    let req_other_chan =
        json!({ "app": APP, "channel": "beta", "compatibilityId": id_a, "keys": { "b": k.b_pub } });
    assert_problem(
        "wrong channel",
        run_retired(&req_other_chan, &signed[0], &receipt_a),
        "channel",
    );

    // 13. Empty manifest key table differs from the stream's production key table -> proven retired,
    //     while an altered or unsigned head still refuses under parts 1-2.
    let req_empty = json!({ "app": APP, "channel": CHANNEL, "compatibilityId": id_a, "keys": {} });
    assert_eq!(
        run_retired(&req_empty, &signed[0], &receipt_a),
        json!({ "retired": true, "platform": "ios" })
    );
    assert_problem(
        "empty manifest keys with altered head",
        run_retired(&req_empty, altered.as_bytes(), &receipt_a),
        "does not verify",
    );
    assert_problem(
        "empty manifest keys with unsigned head",
        run_retired(&req_empty, &head_unsigned, &receipt_a),
        "unsigned",
    );

    // 14. Repeated member name in request or head.
    let dup_req = format!(
        r#"{{"app":{APP:?},"channel":{CHANNEL:?},"compatibilityId":{id_a:?},"keys":{{"b":{:?},"b":{:?}}}}}"#,
        k.b_pub, k.a_pub
    );
    assert!(
        run_retired_raw(&frame(&[dup_req.as_bytes(), &signed[0], &receipt_a]))
            .unwrap_err()
            .contains("repeats")
    );
    let dup_head = String::from_utf8(signed[0].clone())
        .unwrap()
        .replace(r#""release":"r-1""#, r#""release":"r-0","release":"r-1""#);
    assert_problem(
        "repeated head member",
        run_retired(&req_b(&id_a), dup_head.as_bytes(), &receipt_a),
        "repeats",
    );

    // 15. Framing bounds: oversized head, truncated u32::MAX frame (no OOM), and trailing bytes.
    let req_bytes = serde_json::to_vec(&req_b(&id_a)).unwrap();
    let oversized = vec![b' '; MAX_ENVELOPE_BYTES + 1];
    assert!(run_retired_raw(&frame(&[&req_bytes, &oversized, &[]]))
        .unwrap_err()
        .contains("65536"));
    let mut truncated = frame(&[&req_bytes]);
    truncated.extend_from_slice(&u32::MAX.to_be_bytes());
    assert!(run_retired_raw(&truncated).unwrap_err().contains("65536"));
    let mut with_trailing = frame(&[&req_bytes, &signed[0], &receipt_a]);
    with_trailing.push(b'\n');
    assert!(run_retired_raw(&with_trailing)
        .unwrap_err()
        .contains("trailing bytes"));
}

#[test]
fn retired_proof_accepts_chunked_receipts_and_normalized_inputs_with_local_exact_inputs() {
    let k = keys();

    // 1. Chunked cohort receipt split across two chunks.
    let inputs_a = inputs_for(APP, "production", "ios", json!({ "a": k.a_pub }));
    let id_a = exact_bake::compatibility_digest(&inputs_a);
    let receipt_a = receipt_bytes_for(&id_a, &inputs_a);
    let mid = receipt_a.len() / 2;
    let (chunk0, chunk1) = (&receipt_a[..mid], &receipt_a[mid..]);
    let manifest_bytes = serde_json::to_vec(&json!({
        "chunks": [
            { "url": format!("./{}", sha256_hex(chunk0)), "sha256": sha256_hex(chunk0), "bytes": chunk0.len() },
            { "url": format!("./{}", sha256_hex(chunk1)), "sha256": sha256_hex(chunk1), "bytes": chunk1.len() },
        ]
    }))
    .unwrap();
    let mut manifest_card = card_for(&manifest_bytes);
    manifest_card["chunked"] = json!(true);
    let head_chunked = unsigned_head(&id_a, Some(manifest_card), None);

    // 2. Normalized published receipt (`1.0` published as `1`) whose exact inputs hash to `id_rank`.
    let exact_rank_inputs: Value = serde_json::from_str(&format!(
        r#"{{"app":{APP:?},"platform":"macos","store":{{"L":"A"}},"executors":[],"trust":"production","keys":{{"a":{:?}}},"rank":1.0}}"#,
        k.a_pub
    ))
    .unwrap();
    let norm_rank_inputs: Value = serde_json::from_str(&format!(
        r#"{{"app":{APP:?},"platform":"macos","store":{{"L":"A"}},"executors":[],"trust":"production","keys":{{"a":{:?}}},"rank":1}}"#,
        k.a_pub
    ))
    .unwrap();
    let id_rank = exact_bake::compatibility_digest(&exact_rank_inputs);
    assert_ne!(id_rank, exact_bake::compatibility_digest(&norm_rank_inputs));
    let norm_receipt = receipt_bytes_for(&id_rank, &norm_rank_inputs);
    let head_norm = unsigned_head(&id_rank, Some(card_for(&norm_receipt)), None);

    let signed = sign_all(vec![
        (&k.a_pem, "a", head_chunked),
        (&k.a_pem, "a", head_norm),
    ]);

    // Chunked receipt succeeds when manifest and both chunks match.
    let req_b = json!({ "app": APP, "channel": CHANNEL, "compatibilityId": id_a, "keys": { "b": k.b_pub } });
    let req_b_bytes = serde_json::to_vec(&req_b).unwrap();
    let ok = run_retired_raw(&frame(&[
        &req_b_bytes,
        &signed[0],
        &manifest_bytes,
        chunk0,
        chunk1,
    ]))
    .unwrap();
    assert_eq!(ok, json!({ "retired": true, "platform": "ios" }));

    // Missing chunk or tampered chunk is refused.
    let missing_chunk =
        run_retired_raw(&frame(&[&req_b_bytes, &signed[0], &manifest_bytes, chunk0])).unwrap();
    assert!(
        missing_chunk["problem"]
            .as_str()
            .unwrap()
            .contains("manifest names 2"),
        "{missing_chunk}"
    );
    let mut bad_chunk1 = chunk1.to_vec();
    bad_chunk1[0] ^= 0xff;
    let tampered = run_retired_raw(&frame(&[
        &req_b_bytes,
        &signed[0],
        &manifest_bytes,
        chunk0,
        &bad_chunk1,
    ]))
    .unwrap();
    assert!(
        tampered["problem"]
            .as_str()
            .unwrap()
            .contains("does not match"),
        "{tampered}"
    );

    // Normalized published receipt fails without local exact inputs, succeeds with them,
    // and refuses local inputs that differ beyond JS number spelling.
    let req_norm = json!({ "app": APP, "channel": CHANNEL, "compatibilityId": id_rank, "keys": { "b": k.b_pub } });
    let without_exact = run_retired(&req_norm, &signed[1], &norm_receipt);
    assert!(
        without_exact["problem"]
            .as_str()
            .unwrap()
            .contains("hashes to"),
        "{without_exact}"
    );

    let req_with_exact = format!(
        r#"{{"app":{APP:?},"channel":{CHANNEL:?},"compatibilityId":{id_rank:?},"keys":{{"b":{:?}}},"inputs":{{"app":{APP:?},"platform":"macos","store":{{"L":"A"}},"executors":[],"trust":"production","keys":{{"a":{:?}}},"rank":1.0}}}}"#,
        k.b_pub, k.a_pub
    );
    let with_exact = run_retired_raw(&frame(&[
        req_with_exact.as_bytes(),
        &signed[1],
        &norm_receipt,
    ]))
    .unwrap();
    assert_eq!(with_exact, json!({ "retired": true, "platform": "macos" }));

    let req_different_rank = format!(
        r#"{{"app":{APP:?},"channel":{CHANNEL:?},"compatibilityId":{id_rank:?},"keys":{{"b":{:?}}},"inputs":{{"app":{APP:?},"platform":"macos","store":{{"L":"A"}},"executors":[],"trust":"production","keys":{{"a":{:?}}},"rank":2.0}}}}"#,
        k.b_pub, k.a_pub
    );
    let wrong_exact = run_retired_raw(&frame(&[
        req_different_rank.as_bytes(),
        &signed[1],
        &norm_receipt,
    ]))
    .unwrap();
    assert!(wrong_exact.get("retired").is_none(), "{wrong_exact}");
}
