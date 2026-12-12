//! Versioned, bounded data-only module seam. No Rust allocation or layout crosses it.
//! @ref LLP 1029.000 — Rust logic replacement after first pixel.

use exact_plan::{
    bytes::{Reader, Writer},
    Plan, Value,
};
use exact_runner::failure::FailureCode;
use exact_runner::{
    Answer, CacheMode, DataError, DataSource, FailureKind, HttpScheduling, LongPoll, Outcome,
    Overlaid, Redirect, Request, Response, Socket, SocketCall, SocketOp, Store, SurfaceOutcome,
    SurfaceRequest, Target, Write, MAX_KEEPALIVE_BYTES,
};

pub mod draw;
mod export;
mod forgotten;
#[cfg(all(target_arch = "wasm32", getrandom_backend = "custom"))]
mod random;
pub mod sources;

pub use forgotten::forgotten_request;

/// Seam version, independent of the plan format version.
pub const ABI: u32 = 20;
/// Maximum request or response bytes, enforced on both sides.
pub const MAX_MESSAGE: usize = exact_runner::MAX_HOST_WORK_BYTES;

fn error(e: impl std::fmt::Debug) -> String {
    format!("logic ABI: {e:?}")
}
fn bytes(w: &mut Writer, data: &[u8]) {
    w.u32(data.len() as u32);
    w.bytes(data);
}
fn read_bytes<'a>(r: &mut Reader<'a>) -> Result<&'a [u8], String> {
    let n = r.count().map_err(error)?;
    r.bytes(n).map_err(error)
}
fn pairs(w: &mut Writer, data: &[(String, String)]) {
    w.u32(data.len() as u32);
    for (a, b) in data {
        w.string(a);
        w.string(b);
    }
}
fn read_pairs(r: &mut Reader<'_>) -> Result<Vec<(String, String)>, String> {
    let n = r.count().map_err(error)?;
    (0..n)
        .map(|_| Ok((r.string().map_err(error)?, r.string().map_err(error)?)))
        .collect()
}
// A store value is length-prefixed bytes, as a string is
fn store_value(w: &mut Writer, value: &[u8]) {
    w.u32(value.len() as u32);
    w.bytes(value);
}
fn read_store_value(r: &mut Reader<'_>) -> Result<Vec<u8>, String> {
    let n = r.count().map_err(error)?;
    Ok(r.bytes(n).map_err(error)?.to_vec())
}
fn store_pairs(w: &mut Writer, data: &[(String, Vec<u8>)]) {
    w.u32(data.len() as u32);
    for (name, value) in data {
        w.string(name);
        store_value(w, value);
    }
}
fn read_store_pairs(r: &mut Reader<'_>) -> Result<Vec<(String, Vec<u8>)>, String> {
    let n = r.count().map_err(error)?;
    (0..n)
        .map(|_| Ok((r.string().map_err(error)?, read_store_value(r)?)))
        .collect()
}
fn finish(w: Writer) -> Result<Vec<u8>, String> {
    if w.len() > MAX_MESSAGE {
        Err("logic ABI message too large".into())
    } else {
        Ok(w.into_vec())
    }
}
fn header(op: u8) -> Writer {
    let mut w = Writer::default();
    w.u32(ABI);
    w.u8(op);
    w
}
fn reader(data: &[u8]) -> Result<Reader<'_>, String> {
    if data.len() > MAX_MESSAGE {
        return Err("logic ABI message too large".into());
    }
    let mut r = Reader::new(data);
    if r.u32().map_err(error)? != ABI {
        return Err("logic ABI version differs".into());
    }
    Ok(r)
}
fn end(r: &Reader<'_>) -> Result<(), String> {
    if r.is_empty() {
        Ok(())
    } else {
        Err("logic ABI trailing bytes".into())
    }
}

/// Read-only metadata request; creating a session and dispatching it is post-pixel.
pub fn metadata_request() -> Vec<u8> {
    header(0).into_vec()
}
/// Bind the plan's declared source shapes before activation.
pub fn bind_request(plan: &[u8]) -> Result<Vec<u8>, String> {
    let mut w = header(1);
    bytes(&mut w, plan);
    finish(w)
}
/// Activate the app's data implementation.
pub fn activate_request() -> Vec<u8> {
    header(2).into_vec()
}
/// Encode an answer or parse operation with its target and grant-filtered snapshot.
pub fn call_request(
    target: Option<Target>,
    store: &Store,
    source: &str,
    args: &[Value],
    outcome: Option<&Outcome>,
) -> Result<Vec<u8>, String> {
    let mut w = header(if outcome.is_some() { 4 } else { 3 });
    w.string(source);
    Value::list(args.to_vec()).encode(&mut w);
    // No target (query/answer/parse), resource, mutation, or parallel send.
    // Row indices are u32; a parallel send's sequence is u64.
    match target {
        None => w.u8(0),
        Some(Target::Resource(i)) => {
            w.u8(1);
            w.u32(u32::try_from(i).map_err(error)?);
        }
        Some(Target::Mutation(i)) => {
            w.u8(2);
            w.u32(u32::try_from(i).map_err(error)?);
        }
        Some(Target::Sent(i, send)) => {
            w.u8(3);
            w.u32(u32::try_from(i).map_err(error)?);
            w.u64(send);
        }
    }
    w.u8(u8::from(store.call().is_some()));
    if let Some(id) = store.call() {
        w.u64(id);
    }
    w.u8(u8::from(store.web_callback().is_some()));
    if let Some(page) = store.web_callback() {
        w.string(page);
    }
    w.u32(store.granted().len() as u32);
    for name in store.granted() {
        w.string(name);
    }
    let snapshot = store.call_snapshot(store.granted());
    store_pairs(&mut w, &snapshot);
    let mut turn = Writer::default();
    encode_socket_turn(&mut turn, store);
    if let Some(outcome) = outcome {
        encode_call_outcome(&mut w, outcome, turn.len());
    }
    w.bytes(&turn.into_vec());
    finish(w)
}

/// The JSON around a storage reply's bytes (`fs.readFile`, `fs.readRange`).
const BASE64_OPEN: &[u8] = br#"{"base64":""#;
const BASE64_CLOSE: &[u8] = br#""}"#;
/// A storage reply `{"base64":"…"}` crosses as its bytes (tag 13) when tag 5
/// would carry its call past [`MAX_MESSAGE`]: the reply to a 12,582,900-byte
/// read is 16,777,213 bytes of JSON, which no call around it fits. A call that
/// tag 5 carries keeps tag 5, so a module built before tag 13 is refused only
/// calls it could never take. `after` counts the bytes the call writes after
/// the outcome.
fn encode_call_outcome(w: &mut Writer, outcome: &Outcome, after: usize) {
    if let Outcome::Storage(reply) = outcome {
        if w.len() + 1 + 4 + reply.len() + after > MAX_MESSAGE {
            if let Some(bytes_read) = base64_reply(reply) {
                w.u8(13);
                bytes(w, &bytes_read);
                return;
            }
        }
    }
    encode_outcome(w, outcome);
}
/// The bytes a `{"base64":"…"}` reply carries, when the module can rebuild
/// the reply from them byte for byte; `None` for any other reply.
fn base64_reply(reply: &[u8]) -> Option<Vec<u8>> {
    let text = reply
        .strip_prefix(BASE64_OPEN)?
        .strip_suffix(BASE64_CLOSE)?;
    let text = std::str::from_utf8(text).ok()?;
    let bytes_read = exact_runner::agent::unbase64(text)?;
    (exact_runner::agent::base64(&bytes_read) == text).then_some(bytes_read)
}

/// The call's socket turn (LLP 1016.003 D5): which sockets it may send on,
/// and each open socket's resource, ticket, buffered bytes and buffered messages.
fn encode_socket_turn(w: &mut Writer, store: &Store) {
    match store.socket_call() {
        SocketCall::None => w.u8(0),
        SocketCall::Mutation => w.u8(1),
        SocketCall::Mapper(own) => {
            w.u8(2);
            w.u32(own.resource() as u32);
            w.u64(own.ticket());
        }
    }
    let open = store.socket_open();
    w.u32(open.len() as u32);
    for &(resource, ticket) in open {
        let buffered = (store.socket_buffered().iter())
            .find(|(i, _)| *i == resource)
            .map_or(0, |(_, n)| *n);
        let messages = (store.socket_buffered_messages().iter())
            .find(|(i, _)| *i == resource)
            .map_or(0, |(_, n)| *n);
        w.u32(resource as u32);
        w.u64(ticket);
        w.u64(buffered);
        w.u32(messages);
    }
}
fn read_socket_turn(r: &mut Reader<'_>, store: &mut Store) -> Result<(), String> {
    let call = match r.u8().map_err(error)? {
        0 => SocketCall::None,
        1 => SocketCall::Mutation,
        2 => {
            let resource = r.u32().map_err(error)? as usize;
            SocketCall::Mapper(Socket::new(resource, r.u64().map_err(error)?))
        }
        _ => return Err("invalid socket call".into()),
    };
    let n = r.count().map_err(error)?;
    let (mut open, mut buffered, mut messages) = (
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
    );
    for _ in 0..n {
        let resource = r.u32().map_err(error)? as usize;
        open.push((resource, r.u64().map_err(error)?));
        buffered.push((resource, r.u64().map_err(error)?));
        messages.push((resource, r.u32().map_err(error)?));
    }
    store.set_socket_call(call);
    store.set_socket_open(open);
    store.set_socket_buffered(buffered);
    store.set_socket_buffered_messages(messages);
    Ok(())
}

/// What a call staged on sockets, by resource, plus any invalid-op refusal.
fn encode_socket_ops(w: &mut Writer, store: &mut Store) {
    // A socket handle stages nothing else (`Socket::send`); an operation a
    // source staged itself on the store's lower door fails the call.
    let (ops, other): (Vec<_>, Vec<_>) = (store.take_sockets().into_iter()).partition(|(_, op)| {
        matches!(
            op,
            SocketOp::Text(_)
                | SocketOp::Binary(_)
                | SocketOp::Close { .. }
                | SocketOp::NotifyWhenLow(_)
        )
    });
    let invalid = (!other.is_empty())
        .then_some("a Rust module's socket operation is text, binary, a close or notifyWhenLow");
    w.u32(ops.len() as u32);
    for (resource, op) in ops {
        w.u32(resource as u32);
        match op {
            SocketOp::Text(text) => {
                w.u8(0);
                w.string(&text);
            }
            SocketOp::Binary(data) => {
                w.u8(1);
                bytes(w, &data);
            }
            SocketOp::Close { code, reason } => {
                w.u8(2);
                w.u16(code);
                w.string(&reason);
            }
            SocketOp::NotifyWhenLow(threshold) => {
                w.u8(3);
                w.u32(threshold);
            }
            _ => unreachable!("partitioned above"),
        }
    }
    w.u8(u8::from(invalid.is_some()));
    w.string(invalid.unwrap_or(""));
}
#[allow(clippy::type_complexity)]
fn read_socket_ops(r: &mut Reader<'_>) -> Result<(Vec<(usize, SocketOp)>, Option<String>), String> {
    let n = r.count().map_err(error)?;
    let mut ops = Vec::with_capacity(n);
    for _ in 0..n {
        let resource = r.u32().map_err(error)? as usize;
        let op = match r.u8().map_err(error)? {
            0 => SocketOp::Text(r.string().map_err(error)?),
            1 => SocketOp::Binary(read_bytes(r)?.to_vec()),
            2 => SocketOp::Close {
                code: r.u16().map_err(error)?,
                reason: r.string().map_err(error)?,
            },
            3 => SocketOp::NotifyWhenLow(r.u32().map_err(error)?),
            _ => return Err("invalid socket operation".into()),
        };
        ops.push((resource, op));
    }
    let invalid = match (r.u8().map_err(error)?, r.string().map_err(error)?) {
        (0, _) => None,
        (1, why) => Some(why),
        _ => return Err("invalid socket error".into()),
    };
    Ok((ops, invalid))
}

/// Encode an overlay operation (additive, as later outcome tags were): the
/// resource's answer and the writes laid over it. No store crosses it.
pub fn overlay_request(
    source: &str,
    args: &[Value],
    answer: &Value,
    writes: &[Write<'_>],
) -> Result<Vec<u8>, String> {
    let mut w = header(5);
    w.string(source);
    Value::list(args.to_vec()).encode(&mut w);
    answer.encode(&mut w);
    w.u32(writes.len() as u32);
    for write in writes {
        w.u64(write.id);
        w.string(write.mutation);
        w.string(write.source);
        Value::list(write.args.to_vec()).encode(&mut w);
        match write.reply {
            Some(reply) => {
                w.u8(1);
                reply.encode(&mut w);
            }
            None => w.u8(0),
        }
        w.u8(u8::from(write.answered));
    }
    finish(w)
}

/// Decode an overlay reply: the value shown and the answered writes it
/// keeps, or none (the answer shows).
pub fn overlay_reply(data: &[u8]) -> Result<Option<Overlaid>, DataError> {
    let decode = || -> Result<Result<Option<Overlaid>, DataError>, String> {
        let mut r = reader(data)?;
        if r.u8().map_err(error)? != 3 {
            return Err("expected overlay reply".into());
        }
        let result = match r.u8().map_err(error)? {
            0 => Ok(None),
            1 => {
                let value = Value::decode(&mut r).map_err(error)?;
                let count = r.count().map_err(error)?;
                let keep = (0..count)
                    .map(|_| r.u64().map_err(error))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Some(Overlaid { value, keep }))
            }
            2 => Err(DataError::Unavailable(r.string().map_err(error)?)),
            3 => Err(DataError::UnknownSource(r.string().map_err(error)?)),
            _ => return Err("invalid overlay tag".into()),
        };
        end(&r)?;
        Ok(result)
    };
    decode().map_err(DataError::Interface)?
}

fn encode_outcome(w: &mut Writer, outcome: &Outcome) {
    match outcome {
        Outcome::Storage(payload) => {
            w.u8(5);
            bytes(w, payload);
        }
        Outcome::Surface(SurfaceOutcome::Captured(payload)) => {
            w.u8(6);
            bytes(w, payload);
        }
        Outcome::Surface(SurfaceOutcome::Restored) => w.u8(7),
        Outcome::FetchBody(_) => {
            w.u8(3);
            w.string("a native response reader cannot cross the Wasm ABI");
        }
        Outcome::Response(r) => {
            w.u8(0);
            w.u16(r.status);
            pairs(w, &r.headers);
            bytes(w, &r.body);
        }
        // One message of a stream (LLP 1016.000): tag 8, or 12 for a
        // socket's binary frame (LLP 1016.003 D5).
        Outcome::Message(m) => {
            w.u8(if m.binary.is_some() { 12 } else { 8 });
            w.string(&m.event);
            w.string(&m.id);
            match &m.binary {
                Some(data) => bytes(w, data),
                None => w.string(&m.data),
            }
            w.u32(m.coalesced);
            w.string(&m.protocol);
        }
        // The runner parses a batch one message at a time: none crosses.
        Outcome::Messages(_) => {
            w.u8(3);
            w.string("a source parses a stream's messages one at a time");
        }
        Outcome::Closed {
            code,
            reason,
            was_clean,
        } => {
            w.u8(11);
            w.u16(*code);
            w.string(reason);
            w.u8(u8::from(*was_clean));
        }
        Outcome::Failed { kind, message } => {
            w.u8(match kind {
                FailureKind::Network => 1,
                FailureKind::Refused => 2,
                FailureKind::Unsupported => 3,
                FailureKind::Aborted => 4,
                // Additive, as tags 5–8 were.
                FailureKind::Timeout => 9,
                FailureKind::NotFound => 10,
            });
            w.string(message);
        }
    }
}
fn read_outcome(r: &mut Reader<'_>) -> Result<Outcome, String> {
    let tag = r.u8().map_err(error)?;
    if tag == 0 {
        return Ok(Outcome::Response(Response {
            status: r.u16().map_err(error)?,
            headers: read_pairs(r)?,
            body: read_bytes(r)?.to_vec(),
        }));
    }
    if tag == 5 {
        return Ok(Outcome::Storage(read_bytes(r)?.to_vec()));
    }
    // The storage reply `encode_call_outcome` carried as its bytes, rebuilt. No
    // host sends a reply past the host-work bound, as JSON or as its bytes.
    if tag == 13 {
        let carried = read_bytes(r)?;
        let length = BASE64_OPEN.len() + carried.len().div_ceil(3) * 4 + BASE64_CLOSE.len();
        if length > exact_runner::MAX_HOST_WORK_BYTES {
            return Err("storage reply exceeds its byte limit".into());
        }
        let encoded = exact_runner::agent::base64(carried);
        let mut reply = Vec::with_capacity(BASE64_OPEN.len() + encoded.len() + BASE64_CLOSE.len());
        reply.extend_from_slice(BASE64_OPEN);
        reply.extend_from_slice(encoded.as_bytes());
        reply.extend_from_slice(BASE64_CLOSE);
        return Ok(Outcome::Storage(reply));
    }
    if tag == 6 {
        return Ok(Outcome::Surface(SurfaceOutcome::Captured(
            read_bytes(r)?.to_vec(),
        )));
    }
    if tag == 7 {
        return Ok(Outcome::Surface(SurfaceOutcome::Restored));
    }
    if tag == 8 || tag == 12 {
        let (event, id) = (r.string().map_err(error)?, r.string().map_err(error)?);
        let (data, binary) = match tag {
            8 => (r.string().map_err(error)?, None),
            _ => (String::new(), Some(read_bytes(r)?.to_vec())),
        };
        return Ok(Outcome::Message(exact_runner::Message {
            event,
            id: id.into_boxed_str(),
            data,
            coalesced: r.u32().map_err(error)?,
            protocol: r.string().map_err(error)?.into(),
            binary,
            head: None,
        }));
    }
    if tag == 11 {
        return Ok(Outcome::Closed {
            code: r.u16().map_err(error)?,
            reason: r.string().map_err(error)?,
            was_clean: match r.u8().map_err(error)? {
                0 => false,
                1 => true,
                _ => return Err("invalid close".into()),
            },
        });
    }
    let kind = match tag {
        1 => FailureKind::Network,
        2 => FailureKind::Refused,
        3 => FailureKind::Unsupported,
        4 => FailureKind::Aborted,
        9 => FailureKind::Timeout,
        10 => FailureKind::NotFound,
        _ => return Err("invalid outcome tag".into()),
    };
    Ok(Outcome::Failed {
        kind,
        message: r.string().map_err(error)?,
    })
}
fn encode_result(w: &mut Writer, result: Result<Answer, DataError>) {
    match result {
        Ok(Answer::Later(r)) if r.prefetch_refusal().is_some() => encode_result(
            w,
            Err(DataError::Unavailable(r.prefetch_refusal().unwrap().into())),
        ),
        Ok(Answer::Later(r)) if r.preload_refusal().is_some() => encode_result(
            w,
            Err(DataError::Unavailable(r.preload_refusal().unwrap().into())),
        ),
        // Protocols on work other than a WebSocket stream (LLP 1016.000) are
        // refused, never dropped so the host admits the request without them.
        Ok(Answer::Later(r)) if r.protocols_refusal().is_some() => encode_result(
            w,
            Err(DataError::Unavailable(
                r.protocols_refusal().unwrap().into(),
            )),
        ),
        // A long poll that is no stream's independent GET, or with bad terms (LLP
        // 1016.000 D8), is refused before it crosses, ahead of every other kind.
        Ok(Answer::Later(r))
            if r.long_poll.is_some()
                && (r.long_poll_refusal().is_some()
                    || r.storage.is_some()
                    || r.http == HttpScheduling::Ordered) =>
        {
            let why = r
                .long_poll_refusal()
                .unwrap_or("exactLongPoll: a long poll is a stream's independent HTTP request")
                .to_string();
            encode_result(w, Err(DataError::Unavailable(why)))
        }
        Ok(Answer::Later(r))
            if (r.storage.is_some() || r.continuation.is_some() || r.surface.is_some())
                && r.http != HttpScheduling::Ordered =>
        {
            encode_result(
                w,
                Err(DataError::Unavailable(
                    "independent scheduling is HTTP-only".into(),
                )),
            );
        }
        Ok(Answer::Later(r))
            if r.held
                && (r.storage.is_some() || r.continuation.is_some() || r.surface.is_some()) =>
        {
            encode_result(
                w,
                Err(DataError::Unavailable(
                    "a held mark is HTTP-only at the Rust module seam".into(),
                )),
            )
        }
        // A keepalive request the seam cannot carry, or would carry only by
        // copying a payload the rule refuses at any size (storage, a surface),
        // crosses as its stand-in (tag 21, tag 22, the stand-in's index,
        // whether it is ordered), so `parse` sees the refusal a linked
        // source's would, on its own lane.
        Ok(Answer::Later(r))
            if r.keepalive
                && (r.storage.is_some()
                    || r.surface.is_some()
                    || r.upload_progress
                    || r.body_from.is_some()
                    || r.body_to.is_some()
                    || r.listen.is_some()
                    || r.stream_open
                    || r.bytes
                    || r.continuation.is_some()
                    || (r.socket && (!r.stream || r.is_process()))
                    || (r.stream && r.http == HttpScheduling::Ordered)) =>
        {
            let (index, _) = r
                .refused_stand_in()
                .expect("a keepalive request the seam cannot carry is refused before its body");
            w.u8(21);
            w.u8(22);
            w.u8(index);
            w.u8(u8::from(r.is_ordered()));
        }
        // Nor an upload's progress: refused, never sent as a plain stream.
        Ok(Answer::Later(r)) if r.upload_progress => encode_result(
            w,
            Err(DataError::Unavailable(
                "an upload's progress cannot cross the Rust module seam yet".into(),
            )),
        ),
        // Nor has it a file body (LLP 1108 D6 R2): refused, never sent empty.
        Ok(Answer::Later(r)) if r.body_from.is_some() => encode_result(
            w,
            Err(DataError::Unavailable(
                "exactBodyFrom cannot cross the Rust module seam".into(),
            )),
        ),
        // Nor a body written to a file: refused, never read into memory instead.
        Ok(Answer::Later(r)) if r.body_to.is_some() => encode_result(
            w,
            Err(DataError::Unavailable(
                "exactBodyTo cannot cross the Rust module seam".into(),
            )),
        ),
        // A two-way socket crosses as a WebSocket alone (LLP 1016.003 D5),
        // and a listener (LLP 1133.005) not at all, socket mark or none.
        Ok(Answer::Later(r))
            if r.listen.is_some() || (r.socket && (!r.stream || r.is_process())) =>
        {
            encode_result(
                w,
                Err(DataError::Unavailable(
                    "a listener's or a child's socket cannot cross the Rust module seam".into(),
                )),
            )
        }
        // Nor a stream's opt-in open head event (LLP 1016.000 D12).
        Ok(Answer::Later(r)) if r.stream_open => encode_result(
            w,
            Err(DataError::Unavailable(
                "exactStreamOpen cannot cross the Rust module seam".into(),
            )),
        ),
        // Nor a byte stream: refused, never read as events instead.
        Ok(Answer::Later(r)) if r.bytes => encode_result(
            w,
            Err(DataError::Unavailable(
                "a byte stream cannot cross the Rust module seam yet".into(),
            )),
        ),
        Ok(Answer::Now(v)) => {
            w.u8(0);
            v.encode(w);
        }
        Ok(Answer::Later(r))
            if r.continuation.is_none()
                && r.storage.is_none()
                && r.surface.is_some()
                && r.method == "GET"
                && r.url.is_empty()
                && r.headers.is_empty()
                && r.body.is_empty() =>
        {
            write_deadlines(w, &r);
            match r.surface.as_deref().unwrap() {
                SurfaceRequest::Capture { name } => {
                    w.u8(7);
                    w.string(name);
                }
                SurfaceRequest::Restore {
                    name,
                    bytes: payload,
                } => {
                    w.u8(8);
                    w.string(name);
                    bytes(w, payload);
                }
                // A type or quality asked for is additive tag 17, which an
                // older host refuses; the default PNG stays tag 16.
                SurfaceRequest::Canvas {
                    name,
                    path,
                    encoding,
                    ..
                } => {
                    let png = *encoding == exact_runner::canvas_capture::Encoding::default();
                    w.u8(if png { 16 } else { 17 });
                    w.string(name);
                    w.string(path);
                    if !png {
                        w.string(&encoding.media_type);
                        w.u8(u8::from(encoding.quality.is_some()));
                        w.f64(encoding.quality.unwrap_or(0.0));
                    }
                }
            }
            w.u8(u8::from(r.grants.is_some()));
            w.string(r.grants.as_deref().unwrap_or(""));
        }
        Ok(Answer::Later(r))
            if r.continuation.is_none() && r.surface.is_none() && r.storage.is_some() =>
        {
            write_deadlines(w, &r);
            w.u8(5);
            bytes(w, r.storage.as_ref().unwrap());
            w.u8(u8::from(r.grants.is_some()));
            w.string(r.grants.as_deref().unwrap_or(""));
        }
        // A stream at the seam is independent (tags 9 to 11): one still on the
        // ordered lane is refused, never sent as an ordered request.
        Ok(Answer::Later(r)) if r.stream && r.http == HttpScheduling::Ordered => encode_result(
            w,
            Err(DataError::Unavailable(
                "an ordered stream cannot cross the Rust module seam; answer Answer::stream".into(),
            )),
        ),
        // The seam's HTTP kinds carry no redirect mode yet: a module asking
        // for one is refused, never silently followed.
        Ok(Answer::Later(r)) if r.redirect != Redirect::Follow => encode_result(
            w,
            Err(DataError::Unavailable(
                "a redirect mode cannot cross the Rust module seam yet".into(),
            )),
        ),
        Ok(Answer::Later(r))
            if r.continuation.is_none() && r.surface.is_none() && r.storage.is_none() =>
        {
            // Additive HTTP result kind. Older hosts reject tag 6 before
            // executing effects; it must never silently decode as ordered.
            // A stream (tag 9) is always independent (LLP 1016.000); a long
            // poll (tag 10, D8) is a stream with its terms after the body; a
            // two-way socket (tag 11, LLP 1016.003) is a stream.
            // A whole-request deadline (tag 19, LLP 1016 D4) or a stream's idle
            // timeout (tag 20, LLP 1016.000 D11) wraps the result and its other
            // markers; bad terms cross to host admission so `parse` sees Refused.
            write_deadlines(w, &r);
            // A held mark (LLP 1016.000 D9, tag 15) wraps the HTTP result
            // and its other markers; hosts without it reject it before effects.
            if r.held {
                w.u8(15);
            }
            // Prefetch wraps the HTTP result and its other markers (LLP 1162.000 D5).
            if r.prefetch {
                w.u8(14);
            }
            if let Some(name) = &r.preload {
                w.u8(13);
                w.string(name);
            }
            if !r.socket && r.cache != CacheMode::Unspecified {
                w.u8(12);
                w.string(r.cache.name());
            }
            let poll = r.long_poll.as_ref().filter(|_| r.stream);
            match r.http {
                HttpScheduling::Ordered => w.u8(1),
                HttpScheduling::Independent { max_response_bytes } => {
                    w.u8(match (r.stream, poll) {
                        (true, Some(_)) => 10,
                        (true, None) if r.socket => 11,
                        (true, None) => 9,
                        _ => 6,
                    });
                    w.u32(max_response_bytes);
                }
            }
            w.u8(u8::from(r.grants.is_some()));
            w.string(r.grants.as_deref().unwrap_or(""));
            w.string(&r.method);
            w.string(&r.url);
            pairs(w, &r.headers);
            // Every host refuses a keepalive body over 64 KiB (`Request::keepalive_refusal`), so the seam
            // carries one byte past the limit, which keeps the refusal and no reply over `MAX_MESSAGE`.
            let sent = if r.keepalive { r.body.len().min(MAX_KEEPALIVE_BYTES + 1) } else { r.body.len() };
            bytes(w, &r.body[..sent]);
            if r.stream {
                w.u32(r.protocols.len() as u32);
                for name in &r.protocols {
                    w.string(name);
                }
            }
            if let (Some(p), HttpScheduling::Independent { .. }) = (poll, r.http) {
                w.string(&p.cursor);
                w.string(&p.from);
                w.u8(u8::from(p.same_cursor_event));
            }
        }
        Ok(Answer::Later(r)) if r.continuation.is_some() => encode_result(
            w,
            Err(DataError::Unavailable(
                "executor-local continuations cannot cross the Rust module seam (LLP 1029.000 §3): chain host requests (Request::get/post, Request::stream, Request::auth, Request::storage) across answer/parse and commit shared state through Store, or gate native-only continuations with #[cfg(not(target_arch = \"wasm32\"))] (see docs/recipes/web-rust-data.md)".into(),
            )),
        ),
        Ok(Answer::Later(_)) => encode_result(
            w,
            Err(DataError::Unavailable(
                "request combines multiple host-work kinds".into(),
            )),
        ),
        // A coded failure keeps its class and reason (LLP 1109 D3) as
        // additive tag 18, which an older host refuses; one with neither is
        // `Unavailable`, as the TypeScript seam reads it (`seam_error`).
        Err(DataError::Failed(code, message, reason))
            if code != FailureCode::Error || !reason.is_empty() =>
        {
            w.u8(18);
            w.string(code.name());
            w.string(&message);
            w.string(&reason);
        }
        Err(e) => {
            let (tag, message) = match e {
                DataError::UnknownSource(s) => (2, s),
                DataError::BadArguments(s) => (3, s),
                // (an overrun is exact-js's; a Rust module's seam never makes one)
                DataError::Unavailable(s)
                | DataError::Interface(s)
                | DataError::DeferredAtBake { message: s, .. }
                | DataError::Overrun(s)
                | DataError::Failed(_, s, _) => (4, s),
            };
            w.u8(tag);
            w.string(&message);
        }
    }
}
fn write_deadlines(w: &mut Writer, r: &Request) {
    if let Some(ms) = r.timeout_ms {
        w.u8(19);
        w.u32(ms);
    }
    if let Some(ms) = r.idle_timeout_ms {
        w.u8(20);
        w.u32(ms);
    }
    if r.keepalive {
        w.u8(21);
    }
}
fn read_result(r: &mut Reader<'_>) -> Result<Result<Answer, DataError>, String> {
    let mut tag = r.u8().map_err(error)?;
    let timeout_ms = if tag == 19 {
        let ms = r.u32().map_err(error)?;
        tag = r.u8().map_err(error)?;
        if !matches!(tag, 1 | 5..=17 | 20 | 21) {
            return Err("invalid timed result tag".into());
        }
        Some(ms)
    } else {
        None
    };
    let idle_timeout_ms = if tag == 20 {
        let ms = r.u32().map_err(error)?;
        tag = r.u8().map_err(error)?;
        if !matches!(tag, 1 | 5..=17 | 21) {
            return Err("invalid idle-timed result tag".into());
        }
        Some(ms)
    } else {
        None
    };
    // Keepalive wraps HTTP and its markers alone: other work crosses as its stand-in (22).
    let keepalive = tag == 21;
    if keepalive {
        tag = r.u8().map_err(error)?;
        if !matches!(tag, 1 | 6 | 9..=15 | 22) {
            return Err("invalid keepalive result tag".into());
        }
    }
    let held = tag == 15;
    if held {
        tag = r.u8().map_err(error)?;
        if !matches!(tag, 1 | 6 | 9..=14) {
            return Err("invalid held HTTP result tag".into());
        }
    }
    let prefetch = tag == 14;
    if prefetch {
        tag = r.u8().map_err(error)?;
        if !matches!(tag, 1 | 12 | 13) {
            return Err("invalid prefetch HTTP result tag".into());
        }
    }
    let preload = if tag == 13 {
        let name = r.string().map_err(error)?;
        tag = r.u8().map_err(error)?;
        if !matches!(tag, 1 | 6 | 9..=12) {
            return Err("invalid preload HTTP result tag".into());
        }
        Some(name)
    } else {
        None
    };
    let mut answer = match tag {
        0 => Ok(Answer::Now(Value::decode(r).map_err(error)?)),
        1 | 6 | 9..=11 => Ok(Answer::Later(read_http(r, tag)?)),
        12 => {
            let cache = CacheMode::parse(Some(&r.string().map_err(error)?))?;
            let tag = r.u8().map_err(error)?;
            if !matches!(tag, 1 | 6 | 9 | 10) {
                return Err("invalid cached HTTP result tag".into());
            }
            let mut request = read_http(r, tag)?;
            request.cache = cache;
            Ok(Answer::Later(request))
        }
        5 => {
            let payload = read_bytes(r)?.to_vec();
            let present = r.u8().map_err(error)?;
            let scope = r.string().map_err(error)?;
            let mut request = Request::storage(payload);
            request.grants = match present {
                0 => None,
                1 => Some(scope),
                _ => return Err("invalid grant scope tag".into()),
            };
            Ok(Answer::Later(request))
        }
        tag @ (7 | 8 | 16 | 17) => {
            let name = r.string().map_err(error)?;
            let path = if tag >= 16 {
                Some(r.string().map_err(error)?)
            } else {
                None
            };
            let (media_type, quality) = if tag == 17 {
                let media_type = r.string().map_err(error)?;
                let present = r.u8().map_err(error)?;
                let quality = r.f64().map_err(error)?;
                match present {
                    0 => (media_type, None),
                    1 => (media_type, Some(quality)),
                    _ => return Err("invalid canvas quality tag".into()),
                }
            } else {
                (String::new(), None)
            };
            let payload = if tag == 8 {
                Some(read_bytes(r)?.to_vec())
            } else {
                None
            };
            let present = r.u8().map_err(error)?;
            let scope = r.string().map_err(error)?;
            let mut request = match (payload, path) {
                (Some(bytes), _) => Request::restore_surface(name, bytes),
                (None, Some(path)) => Request::capture_canvas_as(name, path, &media_type, quality),
                (None, None) => Request::capture_surface(name),
            };
            request.grants = match present {
                0 => None,
                1 => Some(scope),
                _ => return Err("invalid grant scope tag".into()),
            };
            Ok(Answer::Later(request))
        }
        2 => Err(DataError::UnknownSource(r.string().map_err(error)?)),
        3 => Err(DataError::BadArguments(r.string().map_err(error)?)),
        4 => Err(DataError::Unavailable(r.string().map_err(error)?)),
        18 => {
            let code = FailureCode::from_name(&r.string().map_err(error)?)
                .ok_or("invalid failure code")?;
            let message = r.string().map_err(error)?;
            Err(DataError::Failed(code, message, r.string().map_err(error)?))
        }
        // A stand-in's deadlines are its own: wrapped in another's, it would be refused in other words.
        22 if keepalive && timeout_ms.is_none() && idle_timeout_ms.is_none() => {
            let index = r.u8().map_err(error)?;
            let ordered = match r.u8().map_err(error)? {
                0 => false,
                1 => true,
                _ => return Err("invalid keepalive refusal lane".into()),
            };
            Ok(Answer::Later(
                Request::refused_stand_in_at(index, ordered)
                    .ok_or("invalid keepalive refusal stand-in")?,
            ))
        }
        _ => return Err("invalid result tag".into()),
    };
    if let (Some(name), Ok(Answer::Later(request))) = (preload, &mut answer) {
        request.preload = Some(name.into_boxed_str());
        if let Some(why) = request.preload_refusal() {
            return Err(why.into());
        }
    }
    if let (true, Ok(Answer::Later(request))) = (held, &mut answer) {
        request.held = true;
    }
    if prefetch {
        let Ok(Answer::Later(request)) = &mut answer else {
            return Err("invalid prefetch HTTP result".into());
        };
        request.prefetch = true;
        if let Some(why) = request.prefetch_refusal() {
            return Err(why.into());
        }
    }
    if timeout_ms.is_some() || idle_timeout_ms.is_some() {
        let Ok(Answer::Later(request)) = &mut answer else {
            return Err("invalid timed result".into());
        };
        request.timeout_ms = timeout_ms;
        request.idle_timeout_ms = idle_timeout_ms;
    }
    if keepalive {
        let Ok(Answer::Later(request)) = &mut answer else {
            return Err("invalid keepalive result".into());
        };
        request.keepalive = true;
    }
    Ok(answer)
}

/// An HTTP result's request (tags 1, 6 and 9–11): a stream's, a long poll's
/// terms after its body (LLP 1016.000 D8), a two-way socket's (LLP 1016.003).
fn read_http(r: &mut Reader<'_>, tag: u8) -> Result<Request, String> {
    let mut request = Request {
        module: None,
        stream: tag >= 9,
        stream_open: false,
        socket: tag == 11,
        bytes: false,
        upload_progress: false,
        long_poll: None,
        timeout_ms: None,
        idle_timeout_ms: None,
        protocols: Vec::new(),
        body_from: None,
        body_to: None,
        redirect: Redirect::Follow,
        cache: Default::default(),
        preload: None,
        prefetch: false,
        keepalive: false,
        held: false,
        mutation_ticket: None,
        call: Default::default(),
        reach: Default::default(),
        listen: None,
        due_ms: None,
        wake_ms: None,
        // A Rust source names no module fetch (the TypeScript prelude does).
        fetch: None,
        http: if tag != 1 {
            let limit = r.u32().map_err(error)?;
            if limit == 0 || limit > 64 << 20 {
                return Err("invalid independent HTTP response limit".into());
            }
            HttpScheduling::Independent {
                max_response_bytes: limit,
            }
        } else {
            HttpScheduling::Ordered
        },
        continuation: None,
        source_turn: false,
        independent_continuation: None,
        fetch_body_pull: None,
        local: false,
        storage: None,
        surface: None,
        grants: {
            let present = r.u8().map_err(error)?;
            let s = r.string().map_err(error)?;
            match present {
                0 => None,
                1 => Some(s),
                _ => return Err("invalid grant scope tag".into()),
            }
        },
        method: r.string().map_err(error)?,
        url: r.string().map_err(error)?,
        headers: read_pairs(r)?,
        body: read_bytes(r)?.to_vec(),
    };
    if tag >= 9 {
        for _ in 0..r.count().map_err(error)? {
            request.protocols.push(r.string().map_err(error)?);
        }
        request.check_protocols()?;
    }
    if tag == 10 {
        let (cursor, from) = (r.string().map_err(error)?, r.string().map_err(error)?);
        let same = r.u8().map_err(error)?;
        if same > 1 {
            return Err("invalid long poll terms".into());
        }
        request.long_poll = Some(Box::new(LongPoll {
            cursor,
            from,
            same_cursor_event: same == 1,
        }));
        if let Some(why) = request.long_poll_refusal() {
            return Err(why.into());
        }
    }
    Ok(request)
}

/// Decode identity exported by the actual instantiated module.
pub fn metadata_reply(data: &[u8]) -> Result<(String, String), String> {
    let mut r = reader(data)?;
    if r.u8().map_err(error)? != 0 {
        return Err("expected metadata reply".into());
    }
    let result = (r.string().map_err(error)?, r.string().map_err(error)?);
    end(&r)?;
    Ok(result)
}
/// Decode a bind or activate acknowledgement.
pub fn unit_reply(data: &[u8]) -> Result<(), String> {
    let mut r = reader(data)?;
    if r.u8().map_err(error)? != 1 {
        return Err("expected unit reply".into());
    }
    match read_result(&mut r)? {
        Ok(Answer::Now(Value::Unit)) => {}
        other => return Err(error(other)),
    };
    end(&r)
}
/// Validate the complete reply before applying its ordered, grant-checked writes.
/// An observed read remains observed even when the module returns a data error.
pub fn call_reply(data: &[u8], store: &mut Store) -> Result<Answer, DataError> {
    let decode = || -> Result<_, String> {
        let mut r = reader(data)?;
        if r.u8().map_err(error)? != 2 {
            return Err("expected call reply".into());
        }
        let observed = match r.u8().map_err(error)? {
            0 => false,
            1 => true,
            _ => return Err("invalid read flag".into()),
        };
        let topics = (0..r.count().map_err(error)?)
            .map(|_| r.string().map_err(error))
            .collect::<Result<Vec<_>, _>>()?;
        let entropy = r.u32().map_err(error)?;
        let facts = r.u32().map_err(error)?;
        let count = r.count().map_err(error)?;
        let mut writes = Vec::new();
        for _ in 0..count {
            let name = r.string().map_err(error)?;
            if name.starts_with(Store::KEPT) || !store.granted().contains(&name) {
                return Err(format!("module wrote ungranted secret {name}"));
            }
            // Bit 0: a value follows (else the name is forgotten); bit 1: the
            // module persisted it under an exclusive lease (`set_durable`).
            let tag = r.u8().map_err(error)?;
            if tag > 3 {
                return Err("invalid write tag".into());
            }
            let value = match tag & 1 {
                1 => Some(r.string().map_err(error)?),
                _ => None,
            };
            writes.push((name, value, tag & 2 != 0));
        }
        let unkeyed_read = match r.u8().map_err(error)? {
            0 => false,
            1 => true,
            _ => return Err("invalid read-keys flag".into()),
        };
        let read_key_count = r.count().map_err(error)?;
        if read_key_count > Store::MAX_OBSERVED_KEYS {
            return Err(format!(
                "read-keys count {read_key_count} exceeds {}",
                Store::MAX_OBSERVED_KEYS
            ));
        }
        let read_keys = (0..read_key_count)
            .map(|_| r.string().map_err(error))
            .collect::<Result<Vec<_>, _>>()?;
        let unkeyed_write = match r.u8().map_err(error)? {
            0 => false,
            1 => true,
            _ => return Err("invalid written-keys flag".into()),
        };
        let written_key_count = r.count().map_err(error)?;
        if written_key_count > Store::MAX_OBSERVED_KEYS {
            return Err(format!(
                "written-keys count {written_key_count} exceeds {}",
                Store::MAX_OBSERVED_KEYS
            ));
        }
        let written_keys = (0..written_key_count)
            .map(|_| {
                let name = r.string().map_err(error)?;
                if name.starts_with(Store::KEPT) || !store.granted().contains(&name) {
                    return Err(format!("module wrote ungranted secret {name}"));
                }
                Ok(name)
            })
            .collect::<Result<Vec<_>, String>>()?;
        let sockets = read_socket_ops(&mut r)?;
        let result = read_result(&mut r)?;
        end(&r)?;
        Ok((
            observed,
            topics,
            entropy,
            facts,
            writes,
            (read_keys, unkeyed_read),
            (written_keys, unkeyed_write),
            sockets,
            result,
        ))
    };
    let (
        observed,
        topics,
        entropy,
        facts,
        writes,
        (read_keys, unkeyed_read),
        (written_keys, unkeyed_write),
        (ops, overload),
        result,
    ) = decode().map_err(DataError::Unavailable)?;
    if observed {
        store.observe_any_secret_read();
    }
    store.observe_read_keys(&read_keys);
    if unkeyed_read {
        store.observe_unkeyed_secret_read();
    }
    // What the answer watched and drew, as an embedded source's store
    // records it: the runner takes them after the reply (LLP 1016.002, LLP
    // 1069.005 D2).
    for topic in &topics {
        store.observe_topic(topic);
    }
    store.observe_entropy_draws(entropy as usize);
    store.observe_fact_reads(facts as usize);
    for (name, value, durable) in writes {
        match (value, durable) {
            (Some(value), false) => store.set(&name, &value)?,
            (Some(value), true) => store.set_durable(&name, &value)?,
            (None, false) => store.forget(&name)?,
            (None, true) => store.forget_durable(&name)?,
        };
    }
    store.observe_written_keys(&written_keys);
    if unkeyed_write {
        store.observe_unkeyed_secret_write();
    }
    // What the module staged, through the same checks on the turn the
    // runner set (LLP 1016.003 D5); a socket it named is open here too.
    for (resource, op) in ops {
        let open = store.socket_open().iter().find(|(i, _)| *i == resource);
        let ticket = open.map_or(u64::MAX, |(_, t)| *t);
        Socket::new(resource, ticket).send(store, op)?;
    }
    if let Some(why) = overload {
        return Err(DataError::Unavailable(why));
    }
    result
}

/// A module-owned session; used by the export macro, useful for codec fixtures.
pub struct Session<D> {
    data: D,
    output: Vec<u8>,
    recorders: Option<Box<dyn core::any::Any + Send + Sync>>,
}
impl<D: DataSource> Session<D> {
    /// Construct one data source for one host session.
    pub fn new(data: D) -> Self {
        Self {
            data,
            output: Vec::new(),
            recorders: None,
        }
    }
    /// Borrow the last output until the next dispatch.
    pub fn output(&self) -> &[u8] {
        &self.output
    }
    /// Dispatch one bounded byte request; no filesystem host capabilities exist.
    pub fn dispatch(&mut self, input: &[u8]) -> Result<(), String> {
        let mut r = reader(input)?;
        let op = r.u8().map_err(error)?;
        let mut w = header(match op {
            0 => 0,
            1 | 2 | 6 => 1,
            3 | 4 => 2,
            5 => 3,
            _ => return Err("unknown logic operation".into()),
        });
        match op {
            0 => {
                end(&r)?;
                w.string(self.data.app_id());
                w.string(self.data.grants());
            }
            1 => {
                let plan = Plan::decode(read_bytes(&mut r)?).map_err(error)?;
                end(&r)?;
                self.data.bind(&plan);
                encode_result(&mut w, Ok(Answer::Now(Value::Unit)));
            }
            2 => {
                end(&r)?;
                encode_result(
                    &mut w,
                    self.data.activate().map(|_| Answer::Now(Value::Unit)),
                );
            }
            3 | 4 => {
                let source = r.string().map_err(error)?;
                let Value::List(args) = Value::decode(&mut r).map_err(error)? else {
                    return Err("arguments must be a list".into());
                };
                let target = match r.u8().map_err(error)? {
                    0 => None,
                    1 => Some(Target::Resource(r.u32().map_err(error)? as usize)),
                    2 => Some(Target::Mutation(r.u32().map_err(error)? as usize)),
                    3 => Some(Target::Sent(
                        r.u32().map_err(error)? as usize,
                        r.u64().map_err(error)?,
                    )),
                    _ => return Err("invalid call target tag".into()),
                };
                let call = match r.u8().map_err(error)? {
                    0 => None,
                    1 => Some(r.u64().map_err(error)?),
                    _ => return Err("invalid call id tag".into()),
                };
                let web_callback = match r.u8().map_err(error)? {
                    0 => None,
                    1 => Some(r.string().map_err(error)?),
                    _ => return Err("invalid web callback tag".into()),
                };
                let count = r.count().map_err(error)?;
                let scope = (0..count)
                    .map(|_| {
                        r.string()
                            .map(|name| format!("secret.keep {name}"))
                            .map_err(error)
                    })
                    .collect::<Result<Vec<_>, _>>()?
                    .join("\n");
                let mut store = Store::module_mirror(self.data.grants(), read_store_pairs(&mut r)?);
                store.set_call(call);
                store.set_web_callback(web_callback);
                let outcome = if op == 4 {
                    Some(read_outcome(&mut r)?)
                } else {
                    None
                };
                read_socket_turn(&mut r, &mut store)?;
                end(&r)?;
                let result = store.with_grants(&scope, |store| match (target, outcome) {
                    (Some(target), Some(outcome)) => {
                        self.data.parse_for(target, store, &source, &args, outcome)
                    }
                    (Some(target), None) => self.data.answer_for(target, store, &source, &args),
                    (None, Some(outcome)) => self.data.parse(store, &source, &args, outcome),
                    (None, None) => self.data.answer(store, &source, &args),
                });
                // An answer that read a locked presence name with `get` fails,
                // as it does in process (LLP 1133.010 D5).
                let result = match store.take_locked_read() {
                    Some(name) => Err(exact_runner::StoreError::Locked(name).into()),
                    None => result,
                };
                // Facts and draws cross separately from the nameless read flag.
                let (draws, facts) = (store.entropy_draws(), store.fact_reads());
                w.u8(u8::from(store.reads() > draws.saturating_add(facts)));
                let (read_keys, unkeyed_read) = store.take_read_keys();
                let (written_keys, unkeyed_write) = store.take_written_keys();
                debug_assert!(read_keys.len() <= Store::MAX_OBSERVED_KEYS);
                debug_assert!(written_keys.len() <= Store::MAX_OBSERVED_KEYS);
                let topics = store.take_topics();
                w.u32(topics.len() as u32);
                for topic in &topics {
                    w.string(topic);
                }
                w.u32(u32::try_from(draws).map_err(error)?);
                w.u32(u32::try_from(facts).map_err(error)?);
                let writes = store.take_writes();
                w.u32(writes.len() as u32);
                for write in writes {
                    w.string(&write.name);
                    w.u8(u8::from(write.value.is_some()) | u8::from(write.durable) << 1);
                    if let Some(value) = write.value {
                        store_value(&mut w, &value);
                    }
                }
                w.u8(u8::from(unkeyed_read));
                w.u32(read_keys.len() as u32);
                for key in &read_keys {
                    w.string(key);
                }
                w.u8(u8::from(unkeyed_write));
                w.u32(written_keys.len() as u32);
                for key in &written_keys {
                    w.string(key);
                }
                encode_socket_ops(&mut w, &mut store);
                encode_result(&mut w, result);
            }
            5 => {
                let source = r.string().map_err(error)?;
                let Value::List(args) = Value::decode(&mut r).map_err(error)? else {
                    return Err("arguments must be a list".into());
                };
                let answer = Value::decode(&mut r).map_err(error)?;
                let count = r.count().map_err(error)?;
                let mut decoded = Vec::with_capacity(count);
                for _ in 0..count {
                    let id = r.u64().map_err(error)?;
                    let mutation = r.string().map_err(error)?;
                    let source = r.string().map_err(error)?;
                    let Value::List(args) = Value::decode(&mut r).map_err(error)? else {
                        return Err("arguments must be a list".into());
                    };
                    let reply = match r.u8().map_err(error)? {
                        0 => None,
                        1 => Some(Value::decode(&mut r).map_err(error)?),
                        _ => return Err("invalid reply tag".into()),
                    };
                    let answered = r.u8().map_err(error)? == 1;
                    decoded.push((id, mutation, source, args, reply, answered));
                }
                end(&r)?;
                let writes: Vec<Write<'_>> = decoded
                    .iter()
                    .map(|(id, mutation, source, args, reply, answered)| Write {
                        id: *id,
                        mutation,
                        source,
                        args,
                        reply: reply.as_ref(),
                        answered: *answered,
                    })
                    .collect();
                match self.data.overlay(&source, &args, &answer, &writes) {
                    Ok(None) => w.u8(0),
                    Ok(Some(o)) => {
                        w.u8(1);
                        o.value.encode(&mut w);
                        w.u32(o.keep.len() as u32);
                        for id in o.keep {
                            w.u64(id);
                        }
                    }
                    // A source this module does not answer: a mixed app's
                    // other half may overlay it.
                    Err(DataError::UnknownSource(name)) => {
                        w.u8(3);
                        w.string(&name);
                    }
                    Err(e) => {
                        w.u8(2);
                        w.string(&format!("{e:?}"));
                    }
                }
            }
            6 => {
                forgotten::dispatch(&mut self.data, &mut r)?;
                encode_result(&mut w, Ok(Answer::Now(Value::Unit)));
            }
            _ => unreachable!(),
        }
        self.output = finish(w)?;
        Ok(())
    }
}

#[cfg(test)]
mod forgotten_tests;
#[cfg(test)]
mod observation_tests;
#[cfg(test)]
mod socket_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod timeout_tests;
