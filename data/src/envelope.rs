//! The turn envelope (LLP 1027.002 D3): what a module instance produced
//! against its own copy of the store, carried back as an `Outcome` for the
//! runner to commit inside its transaction. Values cross; nothing else does.

use exact_plan::Value;
use exact_runner::failure::FailureCode;
use exact_runner::{
    Answer, CacheMode, DataError, HttpScheduling, Outcome, Redirect, Request, Response, Store,
    StoreReadSet,
};
use serde_json::{json, Value as Json};

/// The header that marks a response as a turn's reply, not a host's.
pub const HEADER: (&str, &str) = ("exact-turn", "1");

/// Binary-framed turn reply magic: `EXBT` + 4-byte little-endian JSON header
/// length + JSON header + raw `Value::to_bytes()` payload, avoiding base64 and
/// JSON string-escaping overhead on `Answer::Now` values.
const FRAMED_MAGIC: [u8; 4] = *b"EXBT";

fn unavailable(message: impl Into<String>) -> DataError {
    DataError::Unavailable(message.into())
}

/// A module's scoped snapshot of the committed store: its own `secret.keep`
/// names and their presence occupancy, never the runner's kept answers or
/// persisted states (LLP 1027.002 D3, change 1; LLP 1116 D5; LLP 1133.010 D5).
pub fn snapshot(store: &Store, grants: &str) -> Vec<(String, Vec<u8>)> {
    store.call_snapshot(Store::new(grants, []).granted())
}

/// [`snapshot`] reusing grants already parsed by [`exact_runner::ParsedGrants`].
pub fn snapshot_parsed(
    store: &Store,
    grants: &exact_runner::ParsedGrants,
) -> Vec<(String, Vec<u8>)> {
    store.call_snapshot(grants.granted())
}

/// One turn's reply: the writes it made to `local`, in order, whether they
/// stand ([`Store::stand_writes`]), where the turn went on past its answer's
/// first `await` ([`Store::continue_answer`]) and how many were a lease's
/// sync ([`Store::sync_leased`]); how many device
/// observations it made; its `console` lines; and the answer — a value, the
/// next request (a yield at storage or `fetch`), or an error.
pub fn encode(result: Result<Answer, DataError>, local: &mut Store, logs: Vec<String>) -> Outcome {
    encode_optional(result.map(Some), vec![], local, logs)
}

/// A resource's turn may leave its other fetches in flight (LLP 1162 D2).
pub fn encode_optional(
    result: Result<Option<Answer>, DataError>,
    more: Vec<Request>,
    local: &mut Store,
    logs: Vec<String>,
) -> Outcome {
    let continued = local.take_continued().map(|(_, at)| at);
    let writes: Vec<Json> = local
        .take_writes()
        .into_iter()
        // A module writes only secrets, which are text
        .map(|w| {
            json!([
                w.name,
                w.value.map(|v| String::from_utf8_lossy(&v).into_owned()),
                w.durable
            ])
        })
        .collect();
    let secret_reads = match local.take_secret_reads() {
        StoreReadSet::None => Json::Array(Vec::new()),
        StoreReadSet::Names(names) => json!(names),
        StoreReadSet::All => Json::String("*".into()),
    };
    let mut body = json!({
        "turn": 1,
        "reads": local.reads(),
        "secret_reads": secret_reads,
        "draws": local.entropy_draws(),
        "facts": local.fact_reads(),
        "clocks": local.clock_reads(),
        "native_calls": local.native_calls(),
        "topics": local.take_topics(),
        "announced": local.take_announced(),
        "stand": local.take_stand_writes(),
        "continued": continued,
        "synced": local.take_synced(),
        "writes": writes,
        "logs": logs
    });
    let mut raw_value: Option<Vec<u8>> = None;
    match result {
        Ok(Some(Answer::Now(value))) => raw_value = Some(value.to_bytes()),
        // A long poll no host may run (LLP 1016.000 D8) is refused before it crosses: the envelope carries
        // no surface, so its far side couldn't tell.
        Ok(Some(Answer::Later(request))) if request.long_poll_refusal().is_some() => {
            let why = request.long_poll_refusal().unwrap_or_default();
            body["error"] = error_json(&unavailable(why));
        }
        Ok(Some(Answer::Later(request))) if request.stream_open_refusal().is_some() => {
            let why = request.stream_open_refusal().unwrap_or_default();
            body["error"] = error_json(&unavailable(why));
        }
        // A listener's connections are handles a worker's turn cannot hold,
        // as a socket's are (LLP 1133.005); the envelope carries no listener.
        // A keepalive one crosses as its stand-in, which the rule refuses first.
        Ok(Some(Answer::Later(request)))
            if std::iter::once(&request)
                .chain(&more)
                .any(|r| r.listen.is_some() && !r.keepalive) =>
        {
            body["error"] = error_json(&unavailable(
                "exactListen is unavailable in a worker-placed source; place it on main",
            ));
        }
        Ok(Some(Answer::Later(request))) => {
            body["request"] = crossing_json(&request);
            body["more"] = Json::Array(more.iter().map(crossing_json).collect());
        }
        Ok(None) => body["waiting"] = Json::Bool(true),
        Err(error) => body["error"] = error_json(&error),
    }
    let header_bytes = body.to_string().into_bytes();
    let payload = if let Some(val_bytes) = raw_value {
        let mut framed = Vec::with_capacity(8 + header_bytes.len() + val_bytes.len());
        framed.extend_from_slice(&FRAMED_MAGIC);
        framed.extend_from_slice(&(header_bytes.len() as u32).to_le_bytes());
        framed.extend_from_slice(&header_bytes);
        framed.extend_from_slice(&val_bytes);
        framed
    } else {
        header_bytes
    };
    Outcome::Response(Response {
        status: 200,
        headers: vec![(HEADER.0.into(), HEADER.1.into())],
        body: payload,
    })
}

/// A call's first turn run at dispatch (on a worker, or as an ordered set's
/// member) lands in its reply's commit, which an error refuses. What it
/// wrote past its answer's first `await` stands whatever that commit does, as
/// a browser writes it outside every commit ([`Store::continue_answer`]); a
/// turn whose executor did not say where that `await` fell had none. What it
/// wrote before is the asking commit's, which asks no failed reader again.
/// Run inline it would land in that commit, which an answer that fails only
/// its resource or goes over its budget leaves standing (LLP 1027.000 D3):
/// so then it stands here too.
pub fn first_turn(result: &Result<Option<Answer>, DataError>, local: &mut Store) {
    if matches!(result, Err(DataError::Failed(..) | DataError::Overrun(_))) {
        local.stand_writes();
    }
    local.continue_answer();
}

/// Whether an outcome is a turn's reply.
pub fn is_turn(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Response(r) if r.headers.iter().any(|(k, v)| k == HEADER.0 && v == HEADER.1))
}

/// Commit a turn's reply into the live store, inside the runner's
/// transaction: its observations, its writes in order, then the answer. The
/// writes are applied even when the answer is an error; a refused
/// transaction undoes them unless they stand ([`Store::stand_writes`]) or
/// follow the answer's first `await` ([`Store::continue_answer`]). `logs`
/// receives the turn's `console`.
pub fn apply(
    outcome: Outcome,
    store: &mut Store,
    logs: &mut Vec<String>,
) -> Result<Answer, DataError> {
    apply_optional(outcome, store, logs, &mut Vec::new())?
        .ok_or_else(|| unavailable("turn reply: no answer"))
}

/// Apply the turn's writes and observations even while its answer waits.
pub fn apply_optional(
    outcome: Outcome,
    store: &mut Store,
    logs: &mut Vec<String>,
    more: &mut Vec<Request>,
) -> Result<Option<Answer>, DataError> {
    let body = match outcome {
        Outcome::Response(r)
            if r.headers
                .iter()
                .any(|(k, v)| k == HEADER.0 && v == HEADER.1) =>
        {
            r.body
        }
        Outcome::Failed { message, .. } => return Err(unavailable(message)),
        _ => return Err(unavailable("a turn's reply was expected")),
    };
    let (json_slice, framed_value): (&[u8], Option<&[u8]>) = if body.starts_with(&FRAMED_MAGIC) {
        if body.len() < 8 {
            return Err(unavailable("turn reply: truncated binary frame"));
        }
        let header_len = u32::from_le_bytes([body[4], body[5], body[6], body[7]]) as usize;
        let header_end = 8usize
            .checked_add(header_len)
            .filter(|&end| end <= body.len())
            .ok_or_else(|| unavailable("turn reply: truncated binary header"))?;
        (&body[8..header_end], Some(&body[header_end..]))
    } else {
        (&body, None)
    };
    let json: Json =
        serde_json::from_slice(json_slice).map_err(|e| unavailable(format!("turn reply: {e}")))?;
    for line in json["logs"].as_array().into_iter().flatten() {
        if let Some(line) = line.as_str() {
            logs.push(line.to_string());
        }
    }
    // Topics the turn watched (LLP 1016.002), before its reads: each also
    // counts one, which the reads below would otherwise count twice.
    let topics: Vec<&str> = json["topics"]
        .as_array()
        .map(|t| t.iter().filter_map(|t| t.as_str()).collect())
        .unwrap_or_default();
    for topic in &topics {
        store.observe_topic(topic);
    }
    // Draws of randomness cross as draws (LLP 1069.005 D2), each a read too
    let draws = json["draws"].as_u64().unwrap_or(0);
    store.observe_entropy_draws(usize::try_from(draws).unwrap_or(usize::MAX));
    let facts = json["facts"].as_u64().unwrap_or(0);
    store.observe_fact_reads(usize::try_from(facts).unwrap_or(usize::MAX));
    let clocks = json["clocks"].as_u64().unwrap_or(0);
    store.observe_clock_reads(usize::try_from(clocks).unwrap_or(usize::MAX));
    // Synchronous native calls cross as native calls (LLP 1069.008.000 D7), each a read too.
    let native_calls = json["native_calls"].as_u64().unwrap_or(0);
    store.observe_native_calls(usize::try_from(native_calls).unwrap_or(usize::MAX));
    let secret_counted: u64 = match &json["secret_reads"] {
        Json::String(s) if s == "*" => {
            store.observe_any_secret_read();
            1
        }
        Json::Array(names) => names
            .iter()
            .filter_map(|v| v.as_str())
            .inspect(|name| store.observe_secret_read(name))
            .count() as u64,
        _ => 0,
    };
    let counted = (topics.len() as u64)
        .saturating_add(draws)
        .saturating_add(facts)
        .saturating_add(native_calls)
        .saturating_add(secret_counted);
    for _ in counted..json["reads"].as_u64().unwrap_or(0) {
        store.observe_external_read();
    }
    store.check_worker_reads()?;
    for topic in json["announced"].as_array().into_iter().flatten() {
        if let Some(topic) = topic.as_str() {
            store.announce_topic(topic);
        }
    }
    if json["stand"].as_bool() == Some(true) {
        store.stand_writes();
    }
    let writes = json["writes"].as_array().map_or(&[][..], Vec::as_slice);
    let continued = match json["continued"].as_u64() {
        None => None,
        Some(at) => Some(
            (usize::try_from(at).ok())
                .filter(|at| *at <= writes.len())
                .ok_or_else(|| unavailable("turn reply: `continued` is past its writes"))?,
        ),
    };
    let synced = usize::try_from(json["synced"].as_u64().unwrap_or(0)).unwrap_or(usize::MAX);
    if synced > writes.iter().filter(|w| w[2] == true).count() {
        return Err(unavailable(
            "turn reply: `synced` names more writes than were durable",
        ));
    }
    for (at, write) in writes.iter().enumerate() {
        if continued == Some(at) {
            store.continue_answer();
        }
        let name = write[0]
            .as_str()
            .ok_or_else(|| unavailable("turn reply: an invalid write"))?;
        match (&write[1], write[2].as_bool().unwrap_or(false)) {
            (Json::String(value), true) => store.set_durable(name, value)?,
            (Json::Null, true) => store.forget_durable(name)?,
            (Json::String(value), false) => store.set(name, value)?,
            (Json::Null, false) => store.forget(name)?,
            _ => return Err(unavailable("turn reply: an invalid store value")),
        }
    }
    if continued == Some(writes.len()) {
        store.continue_answer();
    }
    store.count_synced(synced);
    if let Some(error) = json.get("error") {
        return Err(error_from(error));
    }
    if let Some(request) = json.get("request") {
        let request = request_from(request)?;
        let requests = json["more"]
            .as_array()
            .into_iter()
            .flatten()
            .map(request_from)
            .collect::<Result<Vec<_>, _>>()?;
        more.extend(requests);
        return Ok(Some(Answer::Later(request)));
    }
    if json["waiting"] == Json::Bool(true) {
        return Ok(None);
    }
    if let Some(raw) = framed_value {
        return Value::from_bytes(raw)
            .map(|v| Some(Answer::Now(v)))
            .map_err(|e| unavailable(format!("turn reply: {e:?}")));
    }
    let bytes = json["value"]
        .as_str()
        .and_then(unbase64)
        .ok_or_else(|| unavailable("turn reply: no answer"))?;
    Value::from_bytes(&bytes)
        .map(|v| Some(Answer::Now(v)))
        .map_err(|e| unavailable(format!("turn reply: {e:?}")))
}

fn error_json(error: &DataError) -> Json {
    use DataError::*;
    let (kind, message) = match error {
        UnknownSource(m) => ("UnknownSource", m),
        BadArguments(m) => ("BadArguments", m),
        DeferredAtBake {
            message: m,
            warning: w,
            fact: f,
        } => {
            return json!({"kind": "DeferredAtBake", "message": m, "warning": w, "fact": f});
        }
        Unavailable(m) | Interface(m) => ("Unavailable", m),
        // Transient: a peer that predates it reads it as `Unavailable` (`error_from`'s catch-all).
        Overrun(m) => ("Overrun", m),
        // Its class travels with it (LLP 1109 D3).
        Failed(code, m, reason) => {
            return json!({"kind": "Failed", "code": code.name(), "message": m, "reason": reason});
        }
    };
    json!({"kind": kind, "message": message})
}

fn error_from(error: &Json) -> DataError {
    let message = error["message"].as_str().unwrap_or("").to_string();
    match error["kind"].as_str() {
        Some("UnknownSource") => DataError::UnknownSource(message),
        Some("BadArguments") => DataError::BadArguments(message),
        Some("DeferredAtBake") => DataError::DeferredAtBake {
            message,
            warning: error["warning"] == Json::Bool(true),
            fact: error["fact"] == Json::Bool(true),
        },
        Some("Overrun") => DataError::Overrun(message),
        Some("Failed") => match error["code"].as_str().and_then(FailureCode::from_name) {
            Some(code) => {
                let reason = error["reason"].as_str().unwrap_or("").to_string();
                DataError::Failed(code, message, reason)
            }
            None => DataError::Unavailable(message),
        },
        _ => DataError::Unavailable(message),
    }
}

/// A request as it crosses. The envelope carries no surface or listener, and
/// what it would cross as passes the keepalive rule: a keepalive surface
/// request or listener crosses as its stand-in (`Request::refused_stand_in`).
fn crossing_json(request: &Request) -> Json {
    if !(request.keepalive && (request.surface.is_some() || request.listen.is_some())) {
        return request_json(request);
    }
    let (_, stand_in) = request
        .refused_stand_in()
        .expect("a surface or a listener is refused keepalive");
    request_json(&stand_in)
}

fn request_json(request: &Request) -> Json {
    json!({
        "continuation": request.continuation,
        "source_turn": request.source_turn.then_some(true),
        "independent_continuation": request.independent_continuation,
        "local": request.local.then_some(true),
        "max_response_bytes": match request.http {
            HttpScheduling::Ordered => None,
            HttpScheduling::Independent { max_response_bytes } => Some(max_response_bytes),
        },
        "storage": request.storage.as_deref().map(base64),
        "grants": request.grants,
        "method": request.method,
        "url": request.url,
        "headers": request.headers,
        "body": base64(&request.body),
        "stream": request.stream,
        "stream_open": request.stream_open.then_some(true),
        "protocols": request.protocols,
        "upload_progress": request.upload_progress.then_some(true),
        "long_poll": request.long_poll.as_ref().map(|p| json!({
            "cursor": p.cursor, "from": p.from, "same_cursor_event": p.same_cursor_event,
        })),
        "timeout_ms": request.timeout_ms,
        "idle_timeout_ms": request.idle_timeout_ms,
        "body_from": request.body_from,
        "body_to": request.body_to,
        "redirect": (request.redirect != Redirect::Follow).then(|| request.redirect.name()),
        "cache": (request.cache != CacheMode::Unspecified).then(|| request.cache.name()),
        "preload": request.preload,
        "prefetch": request.prefetch,
        "keepalive": request.keepalive.then_some(true),
        "held": request.held.then_some(true),
        "due_ms": request.due_ms,
        "wake_ms": request.wake_ms,
        "fetch": request.fetch,
    })
}

fn request_from(json: &Json) -> Result<Request, DataError> {
    let text = |key: &str| json[key].as_str().map(str::to_string);
    let storage = match &json["storage"] {
        Json::Null => None,
        Json::String(s) => {
            Some(unbase64(s).ok_or_else(|| unavailable("turn reply: an invalid storage payload"))?)
        }
        _ => return Err(unavailable("turn reply: an invalid storage payload")),
    };
    let headers = json["headers"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|pair| match (pair[0].as_str(), pair[1].as_str()) {
                    (Some(k), Some(v)) => Ok((k.to_string(), v.to_string())),
                    _ => Err(unavailable("turn reply: an invalid header")),
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?
        .unwrap_or_default();
    let request = Request {
        module: None,
        surface: None,
        // The runner stamps who asked when the request goes out.
        mutation_ticket: None,
        call: Default::default(),
        reach: Default::default(),
        listen: None,
        continuation: json["continuation"].as_u64(),
        source_turn: json["source_turn"].as_bool().unwrap_or_default(),
        independent_continuation: match &json["independent_continuation"] {
            Json::Null => None,
            value => Some(
                value
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| {
                        unavailable("turn reply: invalid continuation response limit")
                    })?,
            ),
        },
        // A pull's body stays in process: the worker hands it over beside its
        // work (`placed::worker::Handoff`).
        fetch_body_pull: None,
        local: json["local"].as_bool().unwrap_or(false),
        http: match &json["max_response_bytes"] {
            Json::Null => HttpScheduling::Ordered,
            value => HttpScheduling::Independent {
                max_response_bytes: value
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| unavailable("turn reply: invalid HTTP response limit"))?,
            },
        },
        storage,
        grants: text("grants"),
        method: text("method").unwrap_or_default(),
        url: text("url").unwrap_or_default(),
        headers,
        body: json["body"].as_str().and_then(unbase64).unwrap_or_default(),
        stream: json["stream"].as_bool().unwrap_or(false),
        stream_open: match &json["stream_open"] {
            Json::Null => false,
            Json::Bool(b) => *b,
            _ => return Err(unavailable("exactStreamOpen is true or false")),
        },
        // A worker's stream only listens: its handle is the main thread's
        // (LLP 1016.000 D7, worker-placed streams). Nor does it read a byte
        // stream: a body that is not events is its one answer.
        socket: false,
        bytes: false,
        // An upload (LLP 1016.000 D10): its progress and reply are a
        // stream's messages and end, which the main thread delivers as for any.
        upload_progress: json["upload_progress"].as_bool().unwrap_or(false),
        // A long poll (LLP 1016.000 D8) a worker's source asked for: its
        // terms, checked as the prelude checks them.
        long_poll: match &json["long_poll"] {
            Json::Null => None,
            poll => {
                let name = |key: &str| {
                    (poll[key].as_str())
                        .filter(|s| (1..=256).contains(&s.chars().count()))
                        .map(str::to_string)
                        .ok_or_else(|| unavailable("turn reply: invalid long poll terms"))
                };
                Some(Box::new(exact_runner::LongPoll {
                    cursor: name("cursor")?,
                    from: name("from")?,
                    same_cursor_event: match &poll["same_cursor_event"] {
                        Json::Null => false,
                        Json::Bool(b) => *b,
                        _ => return Err(unavailable("turn reply: invalid long poll terms")),
                    },
                }))
            }
        },
        protocols: serde_json::from_value(json["protocols"].clone())
            .map_err(|_| unavailable("invalid socket protocols"))?,
        idle_timeout_ms: match &json["idle_timeout_ms"] {
            Json::Null => None,
            value => Some(
                value
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| unavailable("turn reply: an invalid idle timeout"))?,
            ),
        },
        timeout_ms: match &json["timeout_ms"] {
            Json::Null => None,
            value => Some(
                value
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| unavailable("turn reply: an invalid request timeout"))?,
            ),
        },
        body_from: match &json["body_from"] {
            Json::Null => None,
            Json::String(path) => Some(path.clone()),
            _ => return Err(unavailable("turn reply: an invalid exactBodyFrom")),
        },
        body_to: match &json["body_to"] {
            Json::Null => None,
            Json::String(path) => Some(path.clone()),
            _ => return Err(unavailable("turn reply: an invalid exactBodyTo")),
        },
        redirect: Redirect::parse(json["redirect"].as_str())
            .map_err(|_| unavailable("turn reply: an invalid redirect mode"))?,
        cache: CacheMode::parse(json["cache"].as_str())
            .map_err(|_| unavailable("turn reply: an invalid cache mode"))?,
        preload: match &json["preload"] {
            Json::Null => None,
            Json::String(name) => Some(name.as_str().into()),
            _ => return Err(unavailable("exactPreload must match ^[a-z][a-z0-9-]*$")),
        },
        prefetch: match &json["prefetch"] {
            Json::Null => false,
            Json::Bool(value) => *value,
            _ => return Err(unavailable("exactPrefetch is true or false")),
        },
        keepalive: match &json["keepalive"] {
            Json::Null => false,
            Json::Bool(value) => *value,
            _ => return Err(unavailable("keepalive is true or false")),
        },
        held: json["held"].as_bool().unwrap_or(false),
        due_ms: json["due_ms"].as_u64(),
        wake_ms: json["wake_ms"].as_u64(),
        fetch: json["fetch"].as_u64(),
    };
    request.check_protocols().map_err(unavailable)?;
    if let Some(why) = request.prefetch_refusal().or(request.preload_refusal()) {
        return Err(unavailable(why));
    }
    // A long poll's terms, checked as every host checks them (LLP 1016.000 D8), and an upload's.
    match request
        .long_poll_refusal()
        .or(request.upload_progress_refusal())
        .or(request.stream_open_refusal())
    {
        Some(why) => Err(unavailable(format!("turn reply: {why}"))),
        None => Ok(request),
    }
}

/// Standard base64 with padding, as the runner's agent module spells it.
pub fn base64(bytes: &[u8]) -> String {
    exact_runner::agent::base64(bytes)
}

/// The inverse of [`base64`]; `None` for anything that is not base64.
pub fn unbase64(text: &str) -> Option<Vec<u8>> {
    exact_runner::agent::unbase64(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The host work these tests hand out (LLP 1047.001 D12).
    struct TestWork;
    impl exact_runner::HostWork for TestWork {}

    /// Whether a turn's writes stand, and where it went on past its answer's
    /// first `await`, cross with them. A first turn run at dispatch stands
    /// when its answer fails only its resource or goes over its budget, and
    /// went on at its end unless its executor said where.
    #[test]
    fn standing_writes_and_the_first_await_cross() {
        let grants = "secret.keep k\nsecret.keep j";
        let first = |result: Result<Option<Answer>, DataError>, drained: bool| {
            let mut local = Store::new(grants, []);
            local.set("k", "v").unwrap();
            if drained {
                local.continue_answer();
            }
            local.set("j", "w").unwrap();
            first_turn(&result, &mut local);
            let refused = result.is_err();
            let outcome = encode_optional(result, vec![], &mut local, Vec::new());
            let mut store = Store::new(grants, []);
            let applied = apply_optional(outcome, &mut store, &mut Vec::new(), &mut Vec::new());
            assert_eq!(applied.is_err(), refused);
            assert_eq!((store.get("k"), store.get("j")), (Some("v"), Some("w")));
            (store.take_stand_writes(), store.take_continued())
        };
        let failed = DataError::Failed(FailureCode::Error, "no".into(), String::new());
        assert_eq!(first(Err(failed), true), (true, Some((1, 1))));
        let over = DataError::Overrun("over its budget".into());
        assert_eq!(first(Err(over), false), (true, Some((2, 2))));
        assert!(!first(Err(DataError::Unavailable("no".into())), false).0);
        assert!(!first(Ok(Some(Answer::Now(Value::Unit))), false).0);
        let mut resumed = Store::new(grants, []);
        resumed.stand_writes();
        resumed.set("k", "v").unwrap();
        let outcome = encode(Err(unavailable("no")), &mut resumed, Vec::new());
        let mut store = Store::new(grants, []);
        assert!(apply(outcome, &mut store, &mut Vec::new()).is_err());
        assert!(store.take_stand_writes(), "a resumed turn's word crosses");
        assert_eq!(store.take_continued(), None, "it went on from its start");
    }

    /// A worker's resumed turn writes a snapshot of the store as dispatched.
    /// Keeping the value the snapshot held is still a write, made again in
    /// the live store, which may hold another value by then.
    #[test]
    fn a_resumed_turn_s_unchanged_write_crosses_to_a_changed_store() {
        let grants = "secret.keep k";
        let mut local = Store::new(grants, [("k".into(), b"dispatched".to_vec())]);
        local.stand_writes();
        local.set("k", "dispatched").unwrap();
        let outcome = encode(Err(unavailable("refused")), &mut local, Vec::new());
        let mut live = Store::new(grants, [("k".into(), b"changed".to_vec())]);
        assert!(apply(outcome, &mut live, &mut Vec::new()).is_err());
        assert_eq!(live.get("k"), Some("dispatched"));
        assert!(live.take_stand_writes());
    }

    #[test]
    fn preload_and_prefetch_types_are_checked_at_the_envelope() {
        let request = Request::get("https://example.test");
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
                let mut wire = request_json(&request);
                wire[key] = value;
                assert_eq!(request_from(&wire).unwrap_err(), unavailable(why));
            }
            for value in [None, Some(Json::Null)] {
                let mut wire = request_json(&request);
                wire.as_object_mut().unwrap().remove(key);
                if let Some(value) = value {
                    wire[key] = value;
                }
                assert_eq!(request_from(&wire).unwrap(), request);
            }
        }
        let mut wire = request_json(&request);
        wire["prefetch"] = json!(false);
        wire["preload"] = json!("feed-2");
        assert_eq!(
            request_from(&wire).unwrap(),
            request.preload("feed-2").unwrap()
        );
    }

    #[test]
    fn preload_names_cross_a_module_turn_and_invalid_names_are_refused() {
        let request = Request::get("https://example.test")
            .preload("feed-2")
            .unwrap();
        let mut wire = request_json(&request);
        assert_eq!(wire["preload"], "feed-2");
        assert_eq!(request_from(&wire).unwrap(), request);
        wire["preload"] = Json::String("Bad".into());
        assert!(request_from(&wire)
            .unwrap_err()
            .to_string()
            .contains("exactPreload"));
    }

    #[test]
    fn prefetch_crosses_a_module_turn_and_non_http_is_refused() {
        let request = Request::get("https://example.test").prefetch();
        let mut wire = request_json(&request);
        assert_eq!(wire["prefetch"], true);
        assert_eq!(request_from(&wire).unwrap(), request);
        wire["stream"] = Json::Bool(true);
        assert!(request_from(&wire)
            .unwrap_err()
            .to_string()
            .contains("exactPrefetch"));
    }

    #[test]
    fn every_cache_mode_crosses_a_module_turn() {
        for word in [
            "unspecified",
            "default",
            "no-store",
            "reload",
            "no-cache",
            "force-cache",
            "only-if-cached",
        ] {
            let request = Request::get("https://example.test")
                .cache(CacheMode::parse((word != "unspecified").then_some(word)).unwrap());
            let wire = request_json(&request);
            assert_eq!(
                wire["cache"].as_str(),
                (word != "unspecified").then_some(word)
            );
            assert_eq!(request_from(&wire).unwrap(), request);
        }
    }

    #[test]
    fn a_turn_round_trips_its_value_writes_reads_and_yields() {
        let mut local = Store::new("secret.keep a", [("a".to_string(), "1".into())]);
        let _ = local.get("a");
        local.set("a", "2").unwrap();
        let value = Value::record(vec![Value::str("x"), Value::Number(2.0)]);
        let outcome = encode(
            Ok(Answer::Now(value.clone())),
            &mut local,
            vec!["hi".into()],
        );
        assert!(is_turn(&outcome));
        let mut live = Store::new("secret.keep a\nsecret.keep b", []);
        let mut logs = Vec::new();
        match apply(outcome, &mut live, &mut logs).unwrap() {
            Answer::Now(v) => assert_eq!(v.to_bytes(), value.to_bytes()),
            _ => panic!("a value"),
        }
        assert_eq!(
            live.take_secret_reads(),
            StoreReadSet::Names(vec!["a".into()])
        );
        assert_eq!(live.get("a"), Some("2"));
        assert_eq!(live.reads(), 2);
        // A draw crosses as a draw, beside a read of what the store holds
        let mut drawing = Store::default();
        drawing.observe_external_read();
        drawing.observe_entropy();
        let outcome = encode(Ok(Answer::Now(value.clone())), &mut drawing, vec![]);
        let mut fresh = Store::default();
        apply(outcome, &mut fresh, &mut logs).unwrap();
        assert_eq!((fresh.reads(), fresh.entropy_draws()), (2, 1));
        assert_eq!(logs, vec!["hi".to_string()]);

        // Synchronous native calls and device-fact reads cross without double-counting reads.
        let mut native = Store::default();
        native.observe_external_read();
        native.observe_entropy();
        native.observe_fact();
        native.observe_clock();
        native.observe_topic("health");
        native.observe_native_call();
        native.observe_native_call();
        let outcome = encode(Ok(Answer::Now(value.clone())), &mut native, vec![]);
        let mut applied = Store::default();
        apply(outcome, &mut applied, &mut logs).unwrap();
        assert_eq!(applied.observations(), (6, 1, 1, 2));
        assert_eq!(applied.fact_reads(), 1);
        assert_eq!(applied.native_calls(), 2);
        assert_eq!(applied.take_secret_reads(), StoreReadSet::None);

        // Nameless wildcard secret reads round-trip as `All`.
        let mut wildcard = Store::new("secret.keep a", []);
        wildcard.observe_any_secret_read();
        let outcome = encode(Ok(Answer::Now(value.clone())), &mut wildcard, vec![]);
        let mut applied_all = Store::new("secret.keep a", []);
        apply(outcome, &mut applied_all, &mut logs).unwrap();
        assert_eq!(applied_all.take_secret_reads(), StoreReadSet::All);

        // An envelope whose `native_calls` exceeds `reads` saturates without panicking.
        let malformed = Outcome::Response(Response {
            status: 200,
            headers: vec![(HEADER.0.into(), HEADER.1.into())],
            body: json!({
                "turn": 1,
                "reads": 1,
                "native_calls": 3,
                "value": base64(&value.to_bytes()),
            })
            .to_string()
            .into_bytes(),
        });
        let mut saturated = Store::default();
        apply(malformed, &mut saturated, &mut logs).unwrap();
        assert_eq!(saturated.observations(), (3, 0, 0, 3));

        let mut request = Request::post_json("https://x.test", "{}").independent_http(4096);
        request.grants = Some("net.fetch https://x.test".into());
        let outcome = encode(
            Ok(Answer::Later(request.clone())),
            &mut Store::default(),
            vec![],
        );
        match apply(outcome, &mut live, &mut logs).unwrap() {
            Answer::Later(r) => assert_eq!(r, request),
            _ => panic!("a yield"),
        }
        let storage = Request::storage(vec![0, 255, 7]);
        let outcome = encode(
            Ok(Answer::Later(storage.clone())),
            &mut Store::default(),
            vec![],
        );
        match apply(outcome, &mut live, &mut logs).unwrap() {
            Answer::Later(r) => assert_eq!(r, storage),
            _ => panic!("a storage yield"),
        }
        let mut local_continuation = Request::get("");
        local_continuation.continuation = Some(9);
        local_continuation.local = true;
        let outcome = encode(
            Ok(Answer::Later(local_continuation.clone())),
            &mut Store::default(),
            vec![],
        );
        match apply(outcome, &mut live, &mut logs).unwrap() {
            Answer::Later(r) => assert_eq!(r, local_continuation),
            _ => panic!("a local continuation yield"),
        }
    }

    #[test]
    fn a_durable_secret_write_crosses_without_becoming_a_retryable_write() {
        let mut local = Store::new("secret.keep token", []);
        local.set_durable("token", "rotated").unwrap();
        let outcome = encode(Ok(Answer::Now(Value::Unit)), &mut local, vec![]);
        let mut live = Store::new("secret.keep token", [("token".into(), b"old".to_vec())]);
        apply(outcome, &mut live, &mut vec![]).unwrap();
        let writes = live.take_writes();
        assert_eq!(writes.len(), 1);
        assert!(writes[0].durable);
        assert_eq!(writes[0].value.as_deref(), Some(b"rotated".as_slice()));
        local.forget_durable("token").unwrap();
        let outcome = encode(Ok(Answer::Now(Value::Unit)), &mut local, vec![]);
        apply(outcome, &mut live, &mut vec![]).unwrap();
        assert!(live.take_writes()[0].durable);
        assert_eq!(live.get("token"), None);
        let copied = live.copied_bytes();
        local.forget_durable("token").unwrap();
        let outcome = encode(Ok(Answer::Now(Value::Unit)), &mut local, vec![]);
        apply(outcome, &mut live, &mut vec![]).unwrap();
        assert_eq!(live.copied_bytes(), copied);
        let writes = live.take_writes();
        assert_eq!(writes.len(), 1);
        assert!(writes[0].durable && writes[0].value.is_none());
    }

    /// A turn over its budget keeps its class across the envelope, so a
    /// worker's or a mixed member's is asked again as an in-process one is;
    /// a kind an older peer doesn't know reads as `Unavailable`.
    #[test]
    fn an_overrun_keeps_its_class_across_the_envelope() {
        let why = "`r` took 180.0 ms of its own (CPU) time, over the 100 ms budget for one turn";
        let back = error_from(&error_json(&DataError::Overrun(why.into())));
        assert!(
            matches!(back, DataError::Overrun(ref m) if m == why),
            "{back:?}"
        );
        let older = error_from(&json!({"kind": "SomethingNewer", "message": why}));
        assert!(
            matches!(older, DataError::Unavailable(ref m) if m == why),
            "{older:?}"
        );
    }

    #[test]
    fn a_bake_deferral_keeps_its_warning_class_across_the_envelope() {
        for (warning, fact) in [(false, false), (true, false), (false, true)] {
            let error = DataError::DeferredAtBake {
                message: "deferred call".into(),
                warning,
                fact,
            };
            assert_eq!(error_from(&error_json(&error)), error);
        }
    }

    #[test]
    fn a_worker_stream_is_neither_a_socket_nor_a_byte_stream() {
        let request = Request {
            stream: true,
            socket: true,
            bytes: true,
            ..Request::get("https://x.test/screen.avcc").independent_http(4096)
        };
        let outcome = encode(Ok(Answer::Later(request)), &mut Store::default(), vec![]);
        match apply(outcome, &mut Store::default(), &mut Vec::new()).unwrap() {
            Answer::Later(r) => assert!(r.stream && !r.socket && !r.bytes, "{r:?}"),
            _ => panic!("a yield"),
        }
    }

    #[test]
    fn each_keepalive_request_crosses_refused_in_its_own_words_on_its_own_lane() {
        let refusal = |r: &Request| r.timeout_refusal().or(r.keepalive_refusal());
        let fetched = |fetch, request: Request| Request {
            fetch: Some(fetch),
            ..request
        };
        let asked = [
            fetched(1, Request::capture_surface("ink").keepalive()),
            fetched(
                2,
                Request::capture_surface("ink").timeout(5_000).keepalive(),
            ),
            Request {
                stream: true,
                bytes: true,
                ..Request::get("https://x.test/feed")
                    .independent_http(4096)
                    .keepalive()
            },
            Request::socket("wss://x.test/ws").keepalive(),
            fetched(
                3,
                Request {
                    stream: true,
                    ..Request::listen("unix:/tmp/a.sock", Default::default())
                }
                .keepalive(),
            ),
            Request {
                stream: true,
                idle_timeout_ms: Some(0),
                ..Request::listen("unix:/tmp/a.sock", Default::default())
            }
            .keepalive(),
            // Work a member hands on crosses as itself; the rule refuses it before it runs.
            Request::continuation::<TestWork>(1)
                .independent(4096)
                .keepalive(),
            Request::get("https://x.test/a"),
        ];
        for first in &asked {
            let outcome = encode_optional(
                Ok(Some(Answer::Later(first.clone()))),
                asked.to_vec(),
                &mut Store::default(),
                vec![],
            );
            let mut more = Vec::new();
            let Some(Answer::Later(request)) =
                apply_optional(outcome, &mut Store::default(), &mut Vec::new(), &mut more).unwrap()
            else {
                panic!("a yield");
            };
            let sent = std::iter::once(first).chain(&asked);
            assert_eq!(more.len(), asked.len());
            for (sent, crossed) in sent.zip(std::iter::once(&request).chain(&more)) {
                assert_eq!(refusal(crossed), refusal(sent), "{sent:?}");
                assert_eq!(crossed.is_ordered(), sent.is_ordered(), "{sent:?}");
                assert_eq!(crossed.fetch, sent.fetch, "{sent:?}");
            }
        }
    }

    #[test]
    fn a_worker_fetch_keeps_the_module_ticket_an_abort_names_it_by() {
        let request = Request {
            fetch: Some(42),
            ..Request::get("https://x.test/held")
        };
        let outcome = encode(Ok(Answer::Later(request)), &mut Store::default(), vec![]);
        match apply(outcome, &mut Store::default(), &mut Vec::new()).unwrap() {
            Answer::Later(r) => assert_eq!(r.fetch, Some(42)),
            _ => panic!("a yield"),
        }
    }

    #[test]
    fn a_worker_s_long_poll_keeps_its_terms() {
        let request = Request {
            stream: true,
            ..Request::get("https://x.test/changes?since=0")
                .independent_http(4096)
                .long_poll("since", "seq")
        };
        let outcome = encode(
            Ok(Answer::Later(request.clone())),
            &mut Store::default(),
            vec![],
        );
        match apply(outcome, &mut Store::default(), &mut Vec::new()).unwrap() {
            Answer::Later(r) => assert_eq!(r.long_poll, request.long_poll),
            _ => panic!("a yield"),
        }
    }

    #[test]
    fn a_worker_s_stream_open_round_trips_and_invalid_ones_are_refused() {
        let request = Request {
            stream: true,
            ..Request::get("https://x.test/events")
                .independent_http(4096)
                .stream_open()
        };
        let outcome = encode(Ok(Answer::Later(request)), &mut Store::default(), vec![]);
        match apply(outcome, &mut Store::default(), &mut Vec::new()).unwrap() {
            Answer::Later(r) => assert!(r.stream && r.stream_open, "{r:?}"),
            _ => panic!("a yield"),
        }
        let invalid = Request::get("https://x.test/events").stream_open();
        let outcome = encode(Ok(Answer::Later(invalid)), &mut Store::default(), vec![]);
        let refused = apply(outcome, &mut Store::default(), &mut Vec::new()).unwrap_err();
        assert!(
            format!("{refused:?}").contains("exactStreamOpen"),
            "{refused:?}"
        );
    }

    #[test]
    fn a_long_poll_no_host_may_run_is_refused_before_it_crosses() {
        // The envelope carries no surface: a long poll on one (here a continuation) is refused on this side.
        let request = Request::continuation::<TestWork>(3).long_poll("since", "seq");
        let outcome = encode(Ok(Answer::Later(request)), &mut Store::default(), vec![]);
        let refused = apply(outcome, &mut Store::default(), &mut Vec::new()).unwrap_err();
        assert!(
            format!("{refused:?}").contains("exactLongPoll"),
            "{refused:?}"
        );
    }

    #[test]
    fn a_listener_is_refused_by_name_before_it_crosses() {
        let listener = || {
            let request = Request::listen("unix:/tmp/a.sock", Default::default());
            Request {
                stream: true,
                ..request
            }
        };
        let fetch = Request::get("https://x.test/a");
        for (request, more) in [
            (listener(), vec![]),
            (fetch.clone(), vec![fetch.clone(), listener()]),
        ] {
            let outcome = encode_optional(
                Ok(Some(Answer::Later(request))),
                more,
                &mut Store::default(),
                vec![],
            );
            let refused = apply(outcome, &mut Store::default(), &mut Vec::new()).unwrap_err();
            assert_eq!(
                refused,
                unavailable(
                    "exactListen is unavailable in a worker-placed source; place it on main"
                )
            );
        }
    }

    #[test]
    fn an_error_keeps_its_kind_and_its_writes_stand_for_the_runner_to_roll_back() {
        let mut local = Store::new("secret.keep a", []);
        local.set("a", "written").unwrap();
        let outcome = encode(Err(DataError::BadArguments("n".into())), &mut local, vec![]);
        let mut live = Store::new("secret.keep a", []);
        let mut logs = Vec::new();
        assert_eq!(
            apply(outcome, &mut live, &mut logs).unwrap_err(),
            DataError::BadArguments("n".into())
        );
        assert_eq!(live.get("a"), Some("written"));
        assert_eq!(
            apply(
                Outcome::Failed {
                    kind: exact_runner::FailureKind::Aborted,
                    message: "the owner ended without a reply".into()
                },
                &mut live,
                &mut logs
            )
            .unwrap_err(),
            DataError::Unavailable("the owner ended without a reply".into())
        );
    }

    #[test]
    fn a_snapshot_is_scoped_and_never_carries_kept_answers() {
        let store = Store::new(
            "secret.keep a\nsecret.keep b",
            [
                ("a".to_string(), "1".into()),
                ("b".to_string(), "2".into()),
                ("exact.kept.x".to_string(), "k".into()),
            ],
        );
        assert_eq!(
            snapshot(&store, "secret.keep b\nnet.fetch https://x"),
            vec![("b".to_string(), "2".into())]
        );
        assert_eq!(unbase64(&base64(b"hello, turn")).unwrap(), b"hello, turn");
        assert_eq!(unbase64("!!"), None);
    }

    #[test]
    fn binary_framed_value_and_legacy_base64_value_round_trip_identically() {
        let payload = Value::list(
            (0..256)
                .map(|i| Value::str(&format!("note-{i}: payload text for envelope parity")))
                .collect(),
        );
        let mut local = Store::new("secret.keep a", []);
        local.set("a", "v").unwrap();
        let outcome = encode(
            Ok(Answer::Now(payload.clone())),
            &mut local,
            vec!["hi".into()],
        );
        let Outcome::Response(ref r) = outcome else {
            panic!("expected response outcome");
        };
        assert!(
            r.body.starts_with(&FRAMED_MAGIC),
            "Answer::Now should use binary-framed EXBT envelope"
        );
        let mut live = Store::new("secret.keep a", []);
        let mut logs = Vec::new();
        let decoded = apply(outcome, &mut live, &mut logs).unwrap();
        assert_eq!(decoded, Answer::Now(payload.clone()));
        assert_eq!(live.get("a"), Some("v"));
        assert_eq!(logs, vec!["hi"]);

        let legacy = Outcome::Response(Response {
            status: 200,
            headers: vec![(HEADER.0.into(), HEADER.1.into())],
            body: json!({
                "turn": 1,
                "reads": 0,
                "secret_reads": [],
                "draws": 0,
                "facts": 0,
                "clocks": 0,
                "native_calls": 0,
                "topics": [],
                "announced": [],
                "stand": false,
                "continued": null,
                "synced": 0,
                "writes": [],
                "logs": [],
                "value": base64(&payload.to_bytes()),
            })
            .to_string()
            .into_bytes(),
        });
        let mut live2 = Store::new("secret.keep a", []);
        assert_eq!(
            apply(legacy, &mut live2, &mut Vec::new()).unwrap(),
            Answer::Now(payload)
        );
    }
}
