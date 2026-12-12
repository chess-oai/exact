//! A resource's two-way socket (LLP 1016.000 D7). A mutation's source
//! stages operations on a socket handle it kept from a resource's mapper,
//! and the mapper itself may stage replies on its own socket as it answers
//! the socket's `open` or a `message`. The runner addresses them to the
//! stream ticket of the resource that owns the socket now, and hands them
//! to the host only once the commit that staged them stands. A refused
//! commit takes them back with everything else (`commit.rs`'s checkpoint).
//! An answer in flight sends too (the amendment of 2026-10-18): each turn's
//! operations are one batch, sent once the commit that ran the turn stands
//! whatever the answer turns out to be.
use super::*;
use crate::request::{SocketOp, SocketOrigin, SocketSend};

#[path = "listen.rs"]
mod listen;

/// A socket transport's live outbound buffer counts: queued bytes and queued
/// outbound data frames (LLP 1016.000 D7, #3003).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SocketBuffer {
    /// Queued outbound bytes.
    pub bytes: u64,
    /// Queued outbound data frames.
    pub messages: u32,
}

/// The host's live view of a socket transport's outbound buffer, by stream
/// ticket; `None` for a ticket it holds no socket for.
pub type SocketReader = std::sync::Arc<dyn Fn(u64) -> Option<SocketBuffer> + Send + Sync>;

/// Per-socket outcome of publishing one [`SocketSend`] batch (LLP 1016.000 D7,
/// #3003): healthy sockets succeed independently while any refused or errored
/// socket is reported by ticket and latched closed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SocketPublished {
    /// `(ticket, frames_sent, buffered_bytes)` for each socket whose operations went out.
    pub sent: Vec<(u64, u64, u64)>,
    /// `(ticket, reason)` for each socket whose operations were refused or failed.
    pub refused: Vec<(u64, String)>,
}

impl SocketPublished {
    /// Convenience constructor when every socket in a batch succeeded.
    pub fn ok(sent: Vec<(u64, u64, u64)>) -> Self {
        Self {
            sent,
            refused: Vec::new(),
        }
    }

    /// Convenience constructor when one socket in a batch was refused.
    pub fn refused(ticket: u64, why: impl Into<String>) -> Self {
        Self {
            sent: Vec::new(),
            refused: vec![(ticket, why.into())],
        }
    }

    /// Collapse into a single-batch `Result`, returning the first refusal if any.
    pub fn into_result(self) -> Result<Vec<(u64, u64, u64)>, String> {
        match self.refused.into_iter().next() {
            Some((_, why)) => Err(why),
            None => Ok(self.sent),
        }
    }
}

/// The host's live views of its sockets and listeners, when it has them.
#[derive(Clone, Default)]
pub(super) struct Readers {
    buffered: Option<SocketReader>,
    listen: Option<crate::listen::ListenReader>,
}

/// What `state.streams` shows of a resource's socket.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SocketState {
    /// The WebSocket `readyState` as the runner knows it: 0 until the
    /// socket's `open` is delivered (a listener's `listening`), then 1; 3 when
    /// latched closed after accepted data frames were discarded. Its end takes
    /// the stream away.
    pub ready_state: u8,
    /// Frames the host has accepted for sending.
    pub sent: u64,
    /// The transport's buffered bytes as of the last turn or publication.
    pub buffered: u64,
    /// The transport's buffered outbound data frames as of the last turn.
    pub buffered_messages: u32,
    /// A local listener's address, where it stands (LLP 1133.005 D2).
    pub listen: Option<crate::listen::Standing>,
}

impl<D: DataSource> Runner<D> {
    /// Read each socket's buffered bytes and frames from the host's transport
    /// with `reader`, at the start of every turn that may read a handle.
    pub fn set_socket_reader(&mut self, reader: SocketReader) {
        self.socket_reader.buffered = Some(reader);
    }

    /// Before every turn that may read a handle (a mutation's, a mapper's,
    /// an answer's): each open socket's buffered bytes and outbound data-frame
    /// count, fresh from the transport, plus earlier turns' batches the host
    /// has not taken. Without a reader, the counts the last turn/publication left.
    pub(super) fn snapshot_sockets(&mut self) {
        let (mut snapshot, mut messages, mut open, mut closed) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let reader = self.socket_reader.buffered.as_ref();
        let batches = &self.sockets;
        self.pending.for_each_socket_mut(|p| {
            let (Target::Resource(i), Some(socket)) =
                (p.target, p.stream.as_mut().and_then(|s| s.socket.as_mut()))
            else {
                return;
            };
            if socket.ready_state == 3 && socket.listen.is_none() {
                closed.push(i);
            } else if socket.ready_state == 1 {
                if let Some(buf) = reader.and_then(|r| r(p.ticket)) {
                    socket.buffered = buf.bytes;
                    socket.buffered_messages = buf.messages;
                }
                let held_bytes: u64 = (batches.iter().flat_map(|b| &b.ops))
                    .filter(|(t, ..)| *t == p.ticket)
                    .map(|(.., op)| op.size() as u64)
                    .sum();
                let held_msgs = (batches.iter().flat_map(|b| &b.ops))
                    .filter(|(t, _, op)| *t == p.ticket && op.is_data_frame())
                    .count()
                    .min(u32::MAX as usize) as u32;
                snapshot.push((i, socket.buffered.saturating_add(held_bytes)));
                messages.push((i, socket.buffered_messages.saturating_add(held_msgs)));
                open.push((i, p.ticket));
            }
        });
        self.store.set_socket_buffered(snapshot);
        self.store.set_socket_buffered_messages(messages);
        self.store.set_socket_open(open);
        self.store.set_socket_closed(closed);
    }

    /// The answer to a mutation's send (`target`), which may send on its module's open sockets
    /// through a Rust handle (LLP 1016.003 D4).
    pub(super) fn answer_mutation(
        &mut self,
        target: Target,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        self.store.set_socket_call(crate::SocketCall::Mutation);
        let answer = self.answer_call(target, source, args);
        let answer = answer.map_err(|error| match error {
            DataError::BadArguments(why) | DataError::Unavailable(why)
                if !exact_plan::runner_owned_source(source) =>
            {
                DataError::Failed(crate::failure::FailureCode::Error, why, String::new())
            }
            other => other,
        });
        self.store.end_socket_call(answer)
    }

    /// `p`'s source parses `outcome`. Answering a message of a resource's
    /// own two-way socket (`open` or a frame) it is the socket's mapper, and
    /// a Rust handle may send on that socket (LLP 1016.003 D4).
    pub(super) fn parse_frame(
        &mut self,
        p: &PendingReq,
        message: bool,
        outcome: Outcome,
    ) -> Result<Option<Answer>, DataError> {
        let socket = p.stream.and_then(|s| s.socket);
        let call = match p.target {
            Target::Resource(i) if message && socket.is_some_and(|s| s.listen.is_none()) => {
                crate::SocketCall::Mapper(crate::Socket::new(i, p.ticket))
            }
            _ => crate::SocketCall::None,
        };
        self.store.set_socket_call(call);
        let parsed = self.source_turn(p.call, &p.source, |r| {
            r.data.parse_fetch_for(
                p.target,
                p.fetch,
                &mut r.store,
                &p.source,
                p.source_args(),
                outcome,
            )
        });
        let parsed = parsed.map(|answer| {
            answer.map(|mut answer| {
                if let Answer::Later(request) = &mut answer {
                    request.module = p.module.clone();
                    request.call = crate::CallId(p.call);
                }
                answer
            })
        });
        self.store.end_socket_call(parsed)
    }

    /// Read each long poll's backoff wait from the host with `reader`, for
    /// `state.streams` (LLP 1016.000 D8).
    pub fn set_retry_reader(&mut self, reader: crate::RetryReader) {
        self.retry_reader = Some(reader);
    }

    /// Long poll `ticket`'s backoff wait now, if it is waiting.
    pub fn retrying(&self, ticket: u64) -> Option<crate::Retrying> {
        self.retry_reader.as_ref().and_then(|read| read(ticket))
    }

    /// Socket `ticket`'s buffered bytes now: the host's count, else `last`.
    pub fn socket_buffered(&self, ticket: u64, last: u64) -> u64 {
        (self.socket_reader.buffered.as_ref())
            .and_then(|read| read(ticket))
            .map_or(last, |buf| buf.bytes)
    }

    /// Address the operations mutation `m`'s answer staged to the open
    /// sockets of the resources they name, for publication once the commit
    /// stands. A resource whose socket is not open now refuses the whole
    /// send, as the handle's `InvalidStateError` would have.
    pub(super) fn stage_sockets(
        &mut self,
        m: usize,
        staged: &[(usize, SocketOp)],
    ) -> Result<(), String> {
        if staged.is_empty() {
            return Ok(());
        }
        let ops = self.address(staged)?;
        let mutation = self.mutation_name(m).to_string();
        let origin = SocketOrigin::Mutation(mutation);
        self.push_batch(SocketSend { origin, ops });
        Ok(())
    }

    /// Each staged operation addressed to the open socket of the resource
    /// it names; refused whole when one of them is not open.
    #[allow(clippy::type_complexity)]
    fn address(
        &self,
        staged: &[(usize, SocketOp)],
    ) -> Result<Vec<(u64, String, SocketOp)>, String> {
        let mut ops = Vec::with_capacity(staged.len());
        for (i, op) in staged {
            let open = self.pending.for_target(Target::Resource(*i)).find(|p| {
                p.stream
                    .and_then(|s| s.socket)
                    .is_some_and(|s| s.ready_state == 1)
            });
            let Some(p) = open else {
                return Err("InvalidStateError: the socket is not open".into());
            };
            ops.push((p.ticket, self.target_name(p.target), op.clone()));
        }
        Ok(ops)
    }

    /// Address what `target`'s answer sent in the turn just run, one batch
    /// in the order it made them, behind the batches of earlier turns. It
    /// goes out once the commit that ran the turn stands, whatever the
    /// turn's answer was ([`Runner::refuse_batches`]); operations on any
    /// socket that is not open are refused while healthy sockets still go.
    pub(super) fn stage_answer(&mut self, target: Target) {
        let staged = self.store.take_answer_sockets();
        self.stage_answer_ops(target, staged);
    }

    pub(super) fn stage_answer_ops(
        &mut self,
        target: Target,
        staged: Vec<(usize, crate::SocketOp)>,
    ) {
        if staged.is_empty() {
            return;
        }
        let origin = SocketOrigin::Answer(self.target_name(target));
        match self.address(&staged) {
            Ok(ops) => self.push_batch(SocketSend { origin, ops }),
            Err(why) => {
                self.discard_staged_sockets(&staged, &why);
                self.log(refused(&origin, &why));
            }
        }
    }

    /// Synchronously latch open socket `ticket` closed and queue a terminal
    /// host error because accepted data frames were discarded (LLP 1016.000 D7,
    /// #3003). Idempotent per ticket.
    pub(super) fn latch_failed_socket(
        &mut self,
        ticket: u64,
        kind: crate::FailureKind,
        why: String,
    ) {
        let Some(p) = self.pending.get_mut(ticket) else {
            return;
        };
        let Some(socket) = p
            .stream
            .as_mut()
            .and_then(|s| s.socket.as_mut())
            .filter(|s| s.listen.is_none())
        else {
            return;
        };
        if socket.ready_state != 1 {
            return;
        }
        socket.ready_state = 3;
        if !self.failed_sockets.iter().any(|(t, ..)| *t == ticket) {
            self.failed_sockets.push((ticket, kind, why));
        }
    }

    /// Latch every open socket in `staged` whose accepted data frames (`Text`
    /// or `Binary`) are being discarded without reaching the transport.
    pub(super) fn discard_staged_sockets(&mut self, staged: &[(usize, SocketOp)], why: &str) {
        let mut resources = Vec::new();
        for (resource, op) in staged {
            if op.is_data_frame() && !resources.contains(resource) {
                resources.push(*resource);
            }
        }
        let tickets: Vec<u64> = resources
            .into_iter()
            .filter_map(|i| {
                self.pending.for_target(Target::Resource(i)).find_map(|p| {
                    p.stream
                        .and_then(|s| s.socket)
                        .is_some_and(|s| s.ready_state == 1 && s.listen.is_none())
                        .then_some(p.ticket)
                })
            })
            .collect();
        for ticket in tickets {
            self.latch_failed_socket(ticket, crate::FailureKind::Refused, why.to_string());
        }
    }

    /// Re-apply latched socket closures onto `self.pending` after a refused
    /// commit restores its checkpointed `pending` vector.
    pub(super) fn apply_failed_sockets(&mut self) {
        for &(ticket, ..) in &self.failed_sockets {
            if let Some(socket) = self
                .pending
                .get_mut(ticket)
                .and_then(|p| p.stream.as_mut()?.socket.as_mut())
            {
                if socket.ready_state == 1 {
                    socket.ready_state = 3;
                }
            }
        }
    }

    /// Sockets whose accepted data frames were discarded by a refused commit
    /// or post-send failure, waiting for the host executor to close and fail
    /// them.
    pub fn take_failed_sockets(&mut self) -> Vec<(u64, crate::FailureKind, String)> {
        std::mem::take(&mut self.failed_sockets)
    }

    /// A refused commit takes back the batches its turns staged after
    /// `from`, as it takes back their fetches: the answers whose turns sent
    /// them are let go with it. Any open socket whose accepted data frames
    /// were taken back is synchronously latched closed and queued for a
    /// terminal `error` event (LLP 1016.000 D7, #3003).
    pub(super) fn refuse_batches(&mut self, from: usize, why: &str) {
        let taken = self.sockets.split_off(from.min(self.sockets.len()));
        let mut failed = Vec::new();
        for batch in &taken {
            if matches!(
                batch.origin,
                SocketOrigin::Answer(_) | SocketOrigin::Mutation(_)
            ) {
                self.log(refused(&batch.origin, why));
            }
            for (ticket, _, op) in &batch.ops {
                if op.is_data_frame() && !failed.contains(ticket) {
                    failed.push(*ticket);
                }
            }
        }
        for ticket in failed {
            self.latch_failed_socket(ticket, crate::FailureKind::Refused, why.to_string());
        }
    }

    /// Address the replies the mapper of `p`, a resource's open socket,
    /// staged as it answered one frame: they go to that socket alone, in
    /// the order the mapper made them, once this frame's commit stands. A
    /// reply on any other socket refuses the frame and leaves them staged,
    /// for the caller to journal.
    pub(super) fn stage_replies(&mut self, p: &PendingReq) -> Result<(), String> {
        let staged = self.store.staged_sockets();
        if staged.is_empty() {
            return Ok(());
        }
        let own = match p.target {
            Target::Resource(i) => Some(i),
            Target::Mutation(_) | Target::Sent(..) => None,
        };
        if staged.iter().any(|(i, _)| Some(*i) != own) {
            return Err("a mapper sends only on its own socket".into());
        }
        if !(p.stream.and_then(|s| s.socket)).is_some_and(|s| s.ready_state == 1) {
            return Err("InvalidStateError: the socket is not open".into());
        }
        let name = self.target_name(p.target);
        let ops = (self.store.take_sockets().into_iter())
            .map(|(_, op)| (p.ticket, name.clone(), op))
            .collect();
        let origin = SocketOrigin::Mapper(name);
        self.push_batch(SocketSend { origin, ops });
        Ok(())
    }

    /// `batch` for publication once its commit stands. A write to, an end
    /// of or a signal to a child from an origin that may not (LLP 1133.007
    /// D13) is dropped and said, and a tool's call ends `person-required`
    /// (LLP 1111 D4a); the batch's other operations go, and the commit
    /// stands either way.
    fn push_batch(&mut self, mut batch: SocketSend) {
        let mut dropped = Vec::new();
        batch.ops.retain(|(_, _, op)| {
            let SocketOp::Process { op, .. } = op else {
                return true;
            };
            let why = self.admit_process(op.declared(), None).err();
            let kept = why.is_none();
            dropped.extend(why);
            kept
        });
        for why in &dropped {
            self.log(refused_op(&batch.origin, why));
        }
        if dropped.iter().any(|why| why.starts_with("person-required")) {
            self.call_person_required();
        }
        if !batch.ops.is_empty() {
            self.sockets.push(batch);
        }
    }

    /// The socket operations of the commits that stood since the last
    /// take, one batch per mutation, mapper call or answer turn, in the
    /// order they were made; an answer turn's whether or not its commit
    /// stood. A host takes them after it has let go of the tickets the
    /// runner no longer holds, so a socket the same commit released refuses
    /// its batch.
    pub fn take_socket_sends(&mut self) -> Vec<SocketSend> {
        std::mem::take(&mut self.sockets)
    }

    /// Hand each batch of the commits that stood to `send`, the host's
    /// executor, and deliver any runner-latched discard failures to `fail`.
    /// A host calls it after it has let go of the tickets the runner released.
    pub fn publish_sockets(
        &mut self,
        mut send: impl FnMut(&SocketSend) -> SocketPublished,
        mut fail: impl FnMut(u64, crate::FailureKind, String),
    ) {
        for (ticket, kind, why) in self.take_failed_sockets() {
            fail(ticket, kind, why);
        }
        for batch in self.take_socket_sends() {
            let result = send(&batch);
            self.socket_published(&batch, result);
        }
    }

    /// Record the per-socket outcome of a batch [`Runner::take_socket_sends`]
    /// handed to the host: healthy sockets update their `sent` and `buffered`
    /// counters; any refused or errored socket is logged and latched closed.
    pub fn socket_published(&mut self, batch: &SocketSend, result: SocketPublished) {
        for (ticket, name, op) in &batch.ops {
            if result.refused.iter().any(|(t, _)| t == ticket) {
                continue;
            }
            if matches!(op, SocketOp::NotifyWhenLow(_)) {
                continue;
            }
            self.log(match op.connection() {
                Some(c) => listen::sent(name, c, op),
                None => exact_num::text!("socket {}: {} bytes ({})", op.name(), op.size(), name),
            });
        }
        for (ticket, _, op) in &batch.ops {
            if result.refused.iter().any(|(t, _)| t == ticket) {
                continue;
            }
            if let SocketOp::Process { op, .. } = op {
                self.note_child_sent(*ticket, op.size() as u64);
            }
        }
        for (ticket, sent, buffered) in result.sent {
            let socket = self
                .pending
                .get_mut(ticket)
                .and_then(|p| p.stream.as_mut()?.socket.as_mut());
            if let Some(socket) = socket {
                socket.sent += sent;
                socket.buffered = buffered;
            }
        }
        for (ticket, why) in result.refused {
            self.log(refused(&batch.origin, &why));
            let has_data = batch
                .ops
                .iter()
                .any(|(t, _, op)| *t == ticket && op.is_data_frame());
            if has_data {
                if let Some(socket) = self
                    .pending
                    .get_mut(ticket)
                    .and_then(|p| p.stream.as_mut()?.socket.as_mut())
                {
                    if socket.ready_state == 1 && socket.listen.is_none() {
                        socket.ready_state = 3;
                    }
                }
            }
        }
    }
}

/// The journal's line for a batch that will not be sent, and why.
pub(super) fn refused(origin: &SocketOrigin, why: &str) -> String {
    let (verb, name) = origin.words();
    exact_num::text!(
        "{} {} failed: {}; socket frames were refused",
        verb,
        name,
        why
    )
}

/// A child's operation dropped from its batch (LLP 1133.007 D13).
pub(super) fn refused_op(origin: &SocketOrigin, why: &str) -> String {
    let (verb, name) = origin.words();
    exact_num::text!(
        "{} {}: {}; dropped, the batch's other operations go",
        verb,
        name,
        why
    )
}

/// A stream's count for a request: a two-way socket's state too.
pub(super) fn stream_count(request: &crate::Request) -> Option<StreamCount> {
    request.stream.then(|| StreamCount {
        socket: request.socket.then(|| SocketState {
            listen: request
                .listen
                .is_some()
                .then_some(crate::listen::Standing::Binding),
            ..SocketState::default()
        }),
        ..StreamCount::default()
    })
}

/// A delivered message's effect on its socket's state: `open` (a
/// listener's `listening`) opens it, as a child's first `spawn` does (LLP
/// 1133.007 D2), which stays open across its restarts.
pub(super) fn socket_message(count: &mut StreamCount, message: &crate::Message) {
    if let Some(socket) = count.socket.as_mut() {
        let opens = if socket.listen.is_some() {
            "listening"
        } else {
            "open"
        };
        if (message.event == opens || message.event == "spawn") && socket.ready_state == 0 {
            socket.ready_state = 1;
            socket.listen = socket.listen.map(|_| crate::listen::Standing::Listening);
        }
    }
}
