//! The JSON both sides of the host door speak: a fetch as the prelude
//! records it, a reply as `__exact_fulfill` and `__exact_message` take it,
//! and the Canvas 2D recorder's text and image questions (ops 9 and 10).
use super::{Engine, HostState};
use exact_runner::{CacheMode, Outcome, Redirect, Request};
use serde_json::{json, Value as Json};

pub(crate) fn request_from_json(t: &str, body: Option<&[u8]>) -> Result<(Request, bool), String> {
    let j: Json = serde_json::from_str(t).map_err(|e| e.to_string())?;
    let same = j["same_origin_credentials"].as_bool().unwrap_or(false);
    let field = |k: &str| j.get(k).and_then(Json::as_str).map(str::to_string);
    let mut headers = Vec::new();
    if let Some(list) = j.get("headers").and_then(Json::as_array) {
        for pair in list {
            match (
                pair.get(0).and_then(Json::as_str),
                pair.get(1).and_then(Json::as_str),
            ) {
                (Some(k), Some(v)) => headers.push((k.to_string(), v.to_string())),
                _ => return Err("a header that is not a name and a value".into()),
            }
        }
    }
    let request = Request {
        module: None,
        http: match j.get("max_response_bytes") {
            None => exact_runner::HttpScheduling::Ordered,
            Some(value) => exact_runner::HttpScheduling::Independent {
                // Up to 1 GiB for a body written to a file (`ceiling_refusal`, below).
                max_response_bytes: value
                    .as_u64()
                    .filter(|n| (1..=u64::from(exact_runner::MAX_BODY_TO_BYTES)).contains(n))
                    .ok_or("invalid independent HTTP response ceiling")?
                    as u32,
            },
        },
        continuation: None,
        source_turn: false,
        independent_continuation: None,
        fetch_body_pull: None,
        local: false,
        storage: None,
        surface: None,
        grants: None,
        method: field("method").ok_or("no method")?,
        url: field("url").ok_or("no url")?,
        headers,
        // A BufferSource body arrives beside its metadata through the bytes door.
        body: match body {
            Some(bytes) => bytes.to_vec(),
            None => field("body").unwrap_or_default().into_bytes(),
        },
        stream: j.get("stream").and_then(Json::as_bool).unwrap_or(false),
        stream_open: match j.get("stream_open") {
            None | Some(Json::Null) => false,
            Some(Json::Bool(b)) => *b,
            Some(_) => return Err("exactStreamOpen is true or false".into()),
        },
        protocols: serde_json::from_value(j.get("protocols").cloned().unwrap_or_else(|| json!([])))
            .map_err(|_| "exactProtocols must be an array of protocol names")?,
        socket: j.get("socket").and_then(Json::as_bool).unwrap_or(false),
        bytes: j.get("bytes").and_then(Json::as_bool).unwrap_or(false),
        // `exactUploadProgress` (LLP 1016.000 D10).
        upload_progress: j
            .get("upload_progress")
            .and_then(Json::as_bool)
            .unwrap_or(false),
        // `exactLongPoll` (LLP 1016.000 D8): its cursor parameter and the reply field it is taken from.
        long_poll: match j.get("long_poll") {
            None | Some(Json::Null) => None,
            Some(lp) => {
                let name = |k: &str| {
                    lp.get(k)
                        .and_then(Json::as_str)
                        .filter(|s| (1..=256).contains(&s.chars().count()))
                        .map(str::to_string)
                        .ok_or_else(|| {
                            format!("exactLongPoll.{k} must be a name of 1 to 256 characters")
                        })
                };
                Some(Box::new(exact_runner::LongPoll {
                    cursor: name("cursor")?,
                    from: name("from")?,
                    same_cursor_event: match lp.get("same_cursor_event") {
                        None | Some(Json::Null) => false,
                        Some(Json::Bool(b)) => *b,
                        Some(_) => {
                            return Err(
                                "exactLongPoll.sameCursor is \"heartbeat\" or \"event\"".into()
                            )
                        }
                    },
                }))
            }
        },
        timeout_ms: match j.get("timeout_ms") {
            None | Some(Json::Null) => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .filter(|n| (1..=u64::from(exact_runner::MAX_TIMEOUT_MS)).contains(n))
                    .ok_or("a request timeout must be 1 to 3600000 ms")? as u32,
            ),
        },
        // `exactIdleTimeout` (LLP 1016.000 D11), as the prelude checked it.
        idle_timeout_ms: match j.get("idle_timeout_ms") {
            None | Some(Json::Null) => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .filter(|n| (1..=u64::from(exact_runner::MAX_TIMEOUT_MS)).contains(n))
                    .ok_or("an idle timeout must be 1 to 3600000 ms")? as u32,
            ),
        },
        // `exactBodyFrom`: the path alone; the host reads the file when it
        // runs the request, so the bytes never cross the module.
        body_from: match j.get("body_from") {
            None | Some(Json::Null) => None,
            Some(Json::String(path)) => Some(path.clone()),
            Some(_) => return Err("exactBodyFrom must be an app:/ path".into()),
        },
        // `exactBodyTo`: the path alone; the host writes a 2xx body there.
        body_to: match j.get("body_to") {
            None | Some(Json::Null) => None,
            Some(Json::String(path)) => Some(path.clone()),
            Some(_) => return Err("exactBodyTo must be an app:/ path".into()),
        },
        redirect: Redirect::parse(j.get("redirect").and_then(Json::as_str))?,
        cache: CacheMode::parse(j.get("cache").and_then(Json::as_str))?,
        preload: match j.get("preload") {
            None | Some(Json::Null) => None,
            Some(Json::String(name)) => Some(name.as_str().into()),
            Some(_) => return Err("exactPreload must match ^[a-z][a-z0-9-]*$".into()),
        },
        prefetch: match j.get("prefetch") {
            None | Some(Json::Null) => false,
            Some(Json::Bool(value)) => *value,
            Some(_) => return Err("exactPrefetch is true or false".into()),
        },
        keepalive: match j.get("keepalive") {
            None | Some(Json::Null) => false,
            Some(Json::Bool(value)) => *value,
            Some(_) => return Err("keepalive is true or false".into()),
        },
        held: j.get("held").and_then(Json::as_bool).unwrap_or(false),
        mutation_ticket: None,
        call: Default::default(),
        reach: Default::default(),
        // `exactListen`'s options (LLP 1133.005 D1); the defaults where unsaid.
        listen: match j.get("listen") {
            None | Some(Json::Null) => None,
            Some(l) => {
                let number = |k: &str, default: u32| match l.get(k) {
                    None | Some(Json::Null) => Ok(default),
                    Some(v) => (v.as_u64().and_then(|n| u32::try_from(n).ok()))
                        .ok_or(format!("exactListen: {k} is not a number")),
                };
                let defaults = exact_runner::listen::Listen::default();
                Some(Box::new(exact_runner::listen::Listen {
                    takeover: l.get("takeover").and_then(Json::as_bool).unwrap_or(false),
                    first_line_timeout_ms: Some(number("first_line_timeout_ms", 0)?)
                        .filter(|ms| *ms > 0),
                    max_line_bytes: number("max_line_bytes", defaults.max_line_bytes)?,
                    max_connections: number("max_connections", defaults.max_connections)?,
                }))
            }
        },
        due_ms: None,
        wake_ms: None,
        // Set when its answer awaits it (`Module::begin`), the name an abort uses.
        fetch: None,
    };
    request.check_protocols()?;
    if let Some(why) = request.prefetch_refusal().or(request.preload_refusal()) {
        return Err(why.into());
    }
    // A long poll's terms, checked as every host checks them (LLP 1016.000 D8), and an upload's.
    match (request.long_poll_refusal().or(request.ceiling_refusal()))
        .or(request.upload_progress_refusal())
        .or(request.idle_timeout_refusal())
        .or(request.stream_open_refusal())
        .or(request.keepalive_refusal())
    {
        Some(why) => Err(why.into()),
        None => match request.listen_refusal() {
            Some(why) => Err(why),
            None => Ok((request, same)),
        },
    }
}

/// A stream's outcome for its mapper, as [`outcome_to_json`] spells it but
/// with a binary message's bytes handed back beside it, its JSON naming
/// only their `size`: the prelude copies them into an ArrayBuffer through
/// the bytes door (op 9), where base64 would cost a byte-by-byte decode in
/// the interpreter.
pub(crate) fn message_to_json(outcome: Outcome) -> (String, Vec<u8>) {
    match outcome {
        Outcome::Message(m) if m.binary.is_some() => {
            let bytes = m.binary.unwrap_or_default();
            let text = json!({
                "message": { "event": m.event, "id": m.id, "data": "", "coalesced": m.coalesced, "protocol": m.protocol, "size": bytes.len() }
            });
            (text.to_string(), bytes)
        }
        other => (outcome_to_json(&other).to_string(), Vec::new()),
    }
}

/// Heap-owned [`HostState`] held behind a raw pointer instead of `Box` so
/// Hermes's saved `ctx` pointer and short-lived Rust accesses share one
/// provenance without `Box`'s uniqueness claim spanning `Engine::call`.
///
/// [`crate::Module`] declares `engine` before `host` and drops `engine` in
/// `drop_runtime`, so `ctx` is never dereferenced after this drops.
pub(super) struct HostBox(std::ptr::NonNull<HostState>);

impl HostBox {
    pub(super) fn new(state: HostState) -> Self {
        let ptr = Box::into_raw(Box::new(state));
        Self(std::ptr::NonNull::new(ptr).expect("Box::into_raw is non-null"))
    }

    pub(super) fn as_ptr(&self) -> *mut HostState {
        self.0.as_ptr()
    }
}

impl std::ops::Deref for HostBox {
    type Target = HostState;

    fn deref(&self) -> &HostState {
        // SAFETY: Valid until `HostBox::drop`, and no Hermes callback runs
        // concurrently with a Rust access on the owning thread.
        unsafe { self.0.as_ref() }
    }
}

impl std::ops::DerefMut for HostBox {
    fn deref_mut(&mut self) -> &mut HostState {
        // SAFETY: Valid until `HostBox::drop`, and no `&mut HostState` is held
        // across an `Engine::call` that re-enters through `ctx`.
        unsafe { self.0.as_mut() }
    }
}

impl Drop for HostBox {
    fn drop(&mut self) {
        // SAFETY: Allocated with `Box::into_raw` in `HostBox::new`; `Module`
        // drops `engine` before `host`, leaving no live Hermes `ctx`.
        unsafe { drop(Box::from_raw(self.0.as_ptr())) };
    }
}

/// A fetched body crosses beside the metadata (LLP 1204 §7).
pub(super) struct FetchWire {
    pub(super) metadata: String,
    body: FetchBody,
}

enum FetchBody {
    Reader(exact_runner::response_body::ResponseBody),
    Text(String),
    Bytes(Vec<u8>),
}

impl FetchWire {
    pub(super) fn new(outcome: Outcome) -> Self {
        use exact_runner::response_body::BodyDelivery;
        if let Outcome::FetchBody(delivery) = outcome {
            return match delivery {
                BodyDelivery::Head(head, reader) => Self {
                    metadata: json!({ "response": { "status": head.status, "headers": head.headers, "readable": true } }).to_string(),
                    body: FetchBody::Reader(reader),
                },
                BodyDelivery::Chunk(bytes) => Self {
                    metadata: json!({"chunk": bytes.len()}).to_string(),
                    body: FetchBody::Bytes(bytes),
                },
            };
        }
        let Outcome::Response(response) = outcome else {
            return Self {
                metadata: outcome_to_json(&outcome).to_string(),
                body: FetchBody::Text(String::new()),
            };
        };
        let mut metadata = json!({
            "response": { "status": response.status, "headers": response.headers }
        });
        let body = match String::from_utf8(response.body) {
            Ok(text) => FetchBody::Text(text),
            Err(invalid) => {
                let bytes = invalid.into_bytes();
                metadata["response"]["bodySize"] = json!(bytes.len());
                FetchBody::Bytes(bytes)
            }
        };
        Self {
            metadata: metadata.to_string(),
            body,
        }
    }

    pub(super) fn fulfill(
        self,
        engine: &mut Engine,
        // Hermes calls back into the same HostState through `ctx` to take the
        // reader or bytes. Borrow the raw-pointer owner so no `&mut HostState`
        // or `Box` uniqueness claim spans `engine.call`.
        host: &mut HostBox,
        ticket: u64,
    ) -> Result<String, String> {
        let ticket = ticket.to_string();
        match self.body {
            FetchBody::Reader(reader) => {
                host.bodies.opening = Some(reader);
                let result = engine.call("__exact_fulfill", [&ticket, &self.metadata, ""]);
                host.bodies.opening = None;
                result
            }
            FetchBody::Text(text) => {
                engine.call("__exact_fulfill", [&ticket, &self.metadata, &text])
            }
            FetchBody::Bytes(bytes) => {
                let previous = std::mem::replace(&mut host.binary, bytes);
                let result = engine.call("__exact_fulfill", [&ticket, &self.metadata, ""]);
                host.binary = previous;
                result
            }
        }
    }
}

pub(crate) fn outcome_to_json(outcome: &Outcome) -> Json {
    match outcome {
        Outcome::Storage(_) => {
            json!({"failed":{"kind":"Unsupported","message":"storage result supplied to a fetch continuation"}})
        }
        Outcome::Surface(_) => {
            json!({"failed":{"kind":"Unsupported","message":"surface result supplied to a fetch continuation"}})
        }
        Outcome::FetchBody(_) => {
            json!({"failed":{"kind":"Unsupported","message":"unexpected streaming reply"}})
        }
        Outcome::Response(r) => json!({
            "response": {
                "status": r.status,
                "headers": r.headers.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
                "body": String::from_utf8_lossy(&r.body),
            }
        }),
        Outcome::Failed { kind, message } => json!({
            "failed": { "kind": format!("{kind:?}"), "message": message }
        }),
        Outcome::Message(m) if m.head.is_some() => {
            let head = m.head.as_deref().unwrap();
            json!({
                "message": {
                    "event": m.event,
                    "id": m.id,
                    "data": "",
                    "coalesced": m.coalesced,
                    "protocol": m.protocol,
                    "head": {
                        "status": head.status,
                        "headers": head.headers.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
                    }
                }
            })
        }
        Outcome::Message(m) => match &m.binary {
            Some(bytes) => json!({
                "message": { "event": m.event, "id": m.id, "data": "", "coalesced": m.coalesced, "protocol": m.protocol, "binary": base64(bytes) }
            }),
            None => json!({
                "message": { "event": m.event, "id": m.id, "data": m.data, "coalesced": m.coalesced, "protocol": m.protocol }
            }),
        },
        Outcome::Closed {
            code,
            reason,
            was_clean,
        } => json!({
            "closed": { "code": code, "reason": reason, "wasClean": was_clean }
        }),
        // The runner hands a mapper a batch's messages one at a time.
        Outcome::Messages(_) => {
            json!({"failed":{"kind":"Unsupported","message":"a mapper is given a stream's messages one at a time"}})
        }
    }
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.len();
        let v = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(T[(v >> 18) as usize & 63] as char);
        out.push(T[(v >> 12) as usize & 63] as char);
        out.push(if n > 1 {
            T[(v >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if n > 2 {
            T[v as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// `measureText`'s run from the TypeScript recorder, measured by the
/// canvas's text engine on this thread (LLP 1056 D8): the eleven raw metrics
/// as a JSON array.
pub(crate) fn canvas_measure(
    env: Option<&exact_runner::exact_canvas::Env>,
    json: &str,
) -> Result<String, String> {
    use exact_runner::exact_canvas::font::{Estimate, Font, TextEngine, TextRun};
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let n = |x: &serde_json::Value| x.as_f64().unwrap_or(0.0);
    let f = &v["font"];
    let font = Font {
        size: n(&f[0]),
        weight: n(&f[1]) as u16,
        style: n(&f[2]) as u8,
        stretch: n(&f[3]),
        caps: n(&f[4]) as u8,
        families: v["families"]
            .as_str()
            .unwrap_or("")
            .split(',')
            .map(str::to_string)
            .collect(),
    };
    let run = TextRun {
        font: &font,
        text: v["text"].as_str().unwrap_or(""),
        rtl: v["rtl"].as_bool().unwrap_or(false),
        letter_spacing: n(&v["ls"]),
        word_spacing: n(&v["ws"]),
        kerning: n(&v["kerning"]) as u8,
    };
    let raw = match env.and_then(|e| e.text.as_ref()) {
        Some(engine) => engine.measure(&run),
        None => Estimate.measure(&run),
    };
    serde_json::to_string(&raw.to_array()).map_err(|e| e.to_string())
}

/// An image handle's natural size for the TypeScript recorder, or nothing
/// while it is not decoded (which asks the host for it).
pub(crate) fn canvas_image(
    env: Option<&exact_runner::exact_canvas::Env>,
    json: &str,
) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let env = env?;
    let (w, h) =
        exact_runner::exact_canvas::images_in(&env.images).size(env.canvas, v["src"].as_str()?)?;
    Some(format!("[{w},{h}]"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetched_body_stays_beside_the_json_metadata() {
        for (body, valid) in [
            (&b""[..], true),
            (&b"plain"[..], true),
            ("雨é😀".as_bytes(), true),
            (&b"\xef\xbb\xbf\0"[..], true),
            (&b"\0\xff"[..], false),
        ] {
            let wire = FetchWire::new(Outcome::Response(exact_runner::Response {
                status: 200,
                headers: vec![("content-type".into(), "application/json".into())],
                body: body.to_vec(),
            }));
            let response =
                json!({"status": 200, "headers": [["content-type", "application/json"]]});
            let mut expected = json!({"response": response});
            match wire.body {
                FetchBody::Reader(_) => panic!("a buffered response must carry its bytes"),
                FetchBody::Text(text) => {
                    assert!(valid);
                    assert_eq!(text.as_bytes(), body);
                }
                FetchBody::Bytes(bytes) => {
                    assert!(!valid);
                    assert_eq!(bytes, body);
                    expected["response"]["bodySize"] = json!(bytes.len());
                }
            }
            assert_eq!(
                serde_json::from_str::<Json>(&wire.metadata).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn preload_and_prefetch_types_are_checked_at_the_wire() {
        let base = json!({"method": "GET", "url": "https://example.test"});
        let request = request_from_json(&base.to_string(), None).unwrap();
        for (key, why) in [
            ("preload", "exactPreload must match ^[a-z][a-z0-9-]*$"),
            ("prefetch", "exactPrefetch is true or false"),
        ] {
            for value in [json!(7), json!([]), json!({}), json!(true), json!("true")] {
                if (key == "prefetch" && value.is_boolean())
                    || (key == "preload" && value.is_string())
                {
                    continue;
                }
                let mut wire = base.clone();
                wire[key] = value;
                assert_eq!(request_from_json(&wire.to_string(), None).unwrap_err(), why);
            }
            let mut wire = base.clone();
            wire[key] = Json::Null;
            assert_eq!(request_from_json(&wire.to_string(), None).unwrap(), request);
        }
        let mut wire = base;
        wire["prefetch"] = json!(false);
        wire["preload"] = json!("feed-2");
        assert_eq!(
            request_from_json(&wire.to_string(), None).unwrap(),
            (request.0.preload("feed-2").unwrap(), false)
        );
    }

    #[test]
    fn keepalive_is_validated_at_the_wire() {
        let base = json!({"method": "POST", "url": "https://example.test/beacon"});
        for bad in [json!(1), json!("true"), json!([]), json!({})] {
            let mut wire = base.clone();
            wire["keepalive"] = bad;
            assert_eq!(
                request_from_json(&wire.to_string(), None).unwrap_err(),
                "keepalive is true or false"
            );
        }
        let mut wire = base.clone();
        wire["keepalive"] = json!(true);
        let ok_body = vec![b'a'; exact_runner::MAX_KEEPALIVE_BYTES];
        let (req, _) = request_from_json(&wire.to_string(), Some(&ok_body)).unwrap();
        assert!(req.keepalive);
        assert_eq!(req.body.len(), exact_runner::MAX_KEEPALIVE_BYTES);

        let over_body = vec![b'a'; exact_runner::MAX_KEEPALIVE_BYTES + 1];
        assert_eq!(
            request_from_json(&wire.to_string(), Some(&over_body)).unwrap_err(),
            "keepalive: request body exceeds 64 KiB"
        );
        let mut stream = wire.clone();
        stream["stream"] = json!(true);
        assert_eq!(
            request_from_json(&stream.to_string(), None).unwrap_err(),
            "keepalive: a stream cannot use keepalive"
        );
        let mut non_http =
            json!({"method": "GET", "url": "ftp://example.test/x", "keepalive": true});
        assert_eq!(
            request_from_json(&non_http.to_string(), None).unwrap_err(),
            "keepalive: only HTTP takes keepalive"
        );
        non_http["url"] = json!("https://example.test/beacon");
        non_http["body_to"] = json!("app:/a");
        assert_eq!(
            request_from_json(&non_http.to_string(), None).unwrap_err(),
            "keepalive: cannot be combined with exactBodyTo"
        );
    }
}
