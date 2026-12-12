//! Turns run and retire on the module's owner.
use super::*;
use std::sync::atomic::AtomicUsize;

/// Completion state and observations of one dispatched owner turn, so draws
/// and ambient clock reads survive even if its reply is let go or dropped
/// before the runner parses its envelope (LLP 1069.005 D2).
#[derive(Default)]
pub(super) struct TurnRecord {
    pub(super) done: AtomicBool,
    pub(super) handoffs: Mutex<HashMap<u64, Handoff>>,
    draws: AtomicUsize,
    clocks: AtomicUsize,
}

/// Independent host work a worker's turn moved out of its module, with the
/// body a fetch body pull reads: the envelope carries only the token.
pub(super) type Handoff = (Work, Option<exact_runner::response_body::BodyPull>);

/// Marks a dispatched turn finished on drop, whether it completed, failed,
/// panicked, or was dropped unsent after let-go or retirement.
pub(super) struct TurnGuard(pub(super) Arc<TurnRecord>);

impl TurnGuard {
    fn finish(self, local: &Store) {
        self.0.draws.store(local.entropy_draws(), Ordering::Relaxed);
        self.0.clocks.store(local.clock_reads(), Ordering::Relaxed);
        // Drop publishes `done` with Release so Acquire readers see the counts.
    }
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        self.0.done.store(true, Ordering::Release);
    }
}

impl<D: DataSource + 'static> Placed<D> {
    pub(super) fn abandon_turns(&mut self, pred: impl Fn(u64) -> bool) {
        let gone: Vec<u64> = self
            .turn_records
            .keys()
            .copied()
            .filter(|t| pred(*t))
            .collect();
        for token in gone {
            if let Some(record) = self.turn_records.remove(&token) {
                self.abandoned.push(record);
            }
        }
        self.sweep_abandoned();
    }

    pub(super) fn sweep_abandoned(&mut self) {
        let mut i = 0;
        while i < self.abandoned.len() {
            if self.abandoned[i].done.load(Ordering::Acquire) {
                let record = self.abandoned.swap_remove(i);
                let draws = record.draws.load(Ordering::Relaxed);
                let clocks = record.clocks.load(Ordering::Relaxed);
                self.abandoned_draws = self.abandoned_draws.saturating_add(draws);
                self.abandoned_clocks = self.abandoned_clocks.saturating_add(clocks);
                self.abandoned_entropy |= draws > 0;
                self.abandoned_clock |= clocks > 0;
            } else {
                i += 1;
            }
        }
    }

    pub(super) fn flush_abandoned(&mut self, store: &Store) {
        self.sweep_abandoned();
        let draws = std::mem::take(&mut self.abandoned_draws);
        let clocks = std::mem::take(&mut self.abandoned_clocks);
        store.observe_entropy_draws(draws);
        store.observe_clock_reads(clocks);
    }

    pub(super) fn abandoned_taint(&self) -> (bool, bool) {
        let (mut clock, mut entropy) = (self.abandoned_clock, self.abandoned_entropy);
        if !(clock && entropy) {
            for record in &self.abandoned {
                if record.done.load(Ordering::Acquire) {
                    clock |= record.clocks.load(Ordering::Relaxed) > 0;
                    entropy |= record.draws.load(Ordering::Relaxed) > 0;
                    if clock && entropy {
                        break;
                    }
                }
            }
        }
        (clock, entropy)
    }

    /// Publish rules from the executing instance without waiting for it to
    /// start (LLP 1027.002 D2). Until publication the runner keeps FIFO.
    pub(super) fn request_send_replacers(&self) {
        if let Some(owner) = &self.owner {
            let _ = owner.lock().unwrap().turn(Job::SendReplacers(
                self.queued_send_names.clone(),
                self.queued_send_replacers.clone(),
            ));
        }
    }

    pub(super) fn sync_generation(&mut self) {
        if self.generation.as_ref().and_then(|m| m.failure()).is_none() {
            return;
        }
        self.abandoned
            .extend(self.turn_records.drain().map(|(_, r)| r));
        self.abandoned
            .extend(self.delivery_records.drain().map(|(_, r)| r));
        self.sweep_abandoned();
        self.recorded.clear();
        self.hosted.clear();
        self.worker_work.clear();
        self.sent.clear();
        self.kept.clear();
        self.deliveries.clear();
        self.delivery_waiters.clear();
        self.stages.clear();
        self.more.clear();
        self.clear_order();
        if let Some(owner) = &self.owner {
            owner.lock().unwrap().unqueued.clear();
        }
        self.generation = self.identity.as_ref().map(|m| m.instance());
    }

    /// Start the owner (LLP 1027.002 D2): it obtains its instance, then runs
    /// turns in order until this proxy retires it.
    pub(super) fn spawn_owner(
        &mut self,
        obtain: Obtain<D>,
        initial_changes: Option<exact_runner::Changed>,
    ) -> Result<(), DataError> {
        let (jobs, rx) = channel::<Job>();
        let grants = self.parsed_grants.clone();
        let storage_changed = self.storage_changed.clone();
        let ambient_clock = self.ambient_clock.clone();
        let ambient_entropy = self.ambient_entropy.clone();
        let aborted = self.aborted.clone();
        let abort_wake = self.abort_wake.clone();
        let identity = self.identity.clone();
        let retired = self.retired.clone();
        std::thread::Builder::new()
            .name("exact-owner".into())
            .spawn(move || {
                let mut source = obtain();
                if let (Ok(source), Some(changed)) = (&mut source, initial_changes) {
                    source.changes(changed);
                }
                let sync_taint = |src: &Result<D, DataError>, name: &str| {
                    if let Ok(s) = src {
                        let (c, e) = s.ambient_taint(name);
                        if c {
                            ambient_clock.store(true, Ordering::Release);
                        }
                        if e {
                            ambient_entropy.store(true, Ordering::Release);
                        }
                    }
                };
                sync_taint(&source, "");
                for job in rx {
                    if retired.load(Ordering::Acquire) {
                        break;
                    }
                    let instance = identity.as_ref().map(|m| m.instance());
                    let _wake = RetirementWake {
                        instance,
                        wake: abort_wake.clone(),
                    };
                    let (instance, target, name, args, outcome, snapshot, facts, guard, reply) =
                        match job {
                            Job::SendReplacers(names, rules) => {
                                if let Ok(source) = &mut source {
                                    let _ = rules.set(SendReplacers::read(source, names));
                                }
                                continue;
                            }
                            Job::Changes(changed) => {
                                if let Ok(source) = &mut source {
                                    source.changes(changed);
                                }
                                continue;
                            }
                            Job::SequenceAdvanced(key, order) => {
                                if let Ok(source) = &mut source {
                                    source.sequence_advanced(&key, &order);
                                }
                                continue;
                            }
                            Job::Keep {
                                calls,
                                snapshot,
                                refused,
                            } => {
                                if let Ok(source) = &mut source {
                                    let decoded: Vec<_> = calls
                                        .iter()
                                        .filter_map(|((target, name, args), fetch, call)| {
                                            Some((
                                                *target,
                                                name.as_str(),
                                                decode_args(args).ok()?,
                                                *fetch,
                                                *call,
                                            ))
                                        })
                                        .collect();
                                    let view: Vec<_> = decoded
                                        .iter()
                                        .map(|(target, name, args, fetch, call)| InFlight {
                                            target: *target,
                                            source: name,
                                            args,
                                            fetch: *fetch,
                                            continuation: None,
                                            call: *call,
                                        })
                                        .collect();
                                    let local = Store::new_parsed(&grants, snapshot);
                                    source.keep_sent(&local, &view, refused);
                                    if local.clock_reads() > 0 {
                                        ambient_clock.store(true, Ordering::Release);
                                    }
                                    if local.entropy_draws() > 0 {
                                        ambient_entropy.store(true, Ordering::Release);
                                    }
                                }
                                sync_taint(&source, "");
                                continue;
                            }
                            Job::KeptReply {
                                token,
                                outcome,
                                snapshot,
                                facts,
                                guard,
                                reply,
                            } => {
                                let mut local = Store::new_parsed(&grants, snapshot);
                                local.set_facts(facts);
                                let result = match &mut source {
                                    Ok(source) => source
                                        .module_landed(&mut local, token, outcome)
                                        .map(|()| Answer::Now(Value::Unit)),
                                    Err(error) => Err(error.clone()),
                                };
                                sync_taint(&source, "");
                                if source.as_mut().is_ok_and(|s| s.take_storage_changed()) {
                                    storage_changed
                                        .store(true, std::sync::atomic::Ordering::Release);
                                }
                                let logs =
                                    source.as_mut().map(|s| s.take_logs()).unwrap_or_default();
                                if let Ok(source) = source.as_mut() {
                                    publish_aborts(source.take_aborted(), &aborted, &abort_wake);
                                }
                                // Publish counts before sending the reply so a caller receiving the
                                // reply observes `done == true` without racing the owner thread.
                                guard.finish(&local);
                                reply.send(envelope::encode(result, &mut local, logs));
                                continue;
                            }
                            Job::Forgotten(slot) => {
                                let retirement = slot.lock().unwrap().take();
                                if let (Ok(source), Some((in_flight, snapshot))) =
                                    (&mut source, retirement)
                                {
                                    let local = Store::new_parsed(&grants, snapshot);
                                    forget(source, &local, &in_flight);
                                    if local.clock_reads() > 0 {
                                        ambient_clock.store(true, Ordering::Release);
                                    }
                                    if local.entropy_draws() > 0 {
                                        ambient_entropy.store(true, Ordering::Release);
                                    }
                                    // A let-go call's continuations run here, and
                                    // may abort another call's fetch.
                                    publish_aborts(source.take_aborted(), &aborted, &abort_wake);
                                }
                                sync_taint(&source, "");
                                continue;
                            }
                            Job::Answer {
                                instance,
                                target,
                                source,
                                args,
                                snapshot,
                                facts,
                                guard,
                                reply,
                            } => (
                                instance, target, source, args, None, snapshot, facts, guard, reply,
                            ),
                            Job::Resume {
                                instance,
                                fetch,
                                continuation,
                                target,
                                source,
                                args,
                                outcome,
                                snapshot,
                                facts,
                                guard,
                                reply,
                            } => (
                                instance,
                                target,
                                source,
                                args,
                                Some((fetch, continuation, outcome)),
                                snapshot,
                                facts,
                                guard,
                                reply,
                            ),
                        };
                    let mut local = Store::new_parsed(&grants, snapshot);
                    local.set_facts(facts);
                    let first = outcome.is_none();
                    let result = match &mut source {
                        Err(e) => Err(e.clone()),
                        Ok(source) => match instance.as_ref().and_then(|i| i.failure()) {
                            Some(message) => Err(unavailable(message)),
                            None => decode_args(&args).and_then(|args| {
                                turn(source, &mut local, target, &name, &args, outcome, &retired)
                            }),
                        },
                    };
                    if first {
                        envelope::first_turn(&result, &mut local);
                    }
                    sync_taint(&source, &name);
                    if source.as_mut().is_ok_and(|s| s.take_storage_changed()) {
                        storage_changed.store(true, std::sync::atomic::Ordering::Release);
                    }
                    let logs = source.as_mut().map(|s| s.take_logs()).unwrap_or_default();
                    if let Ok(source) = source.as_mut() {
                        publish_aborts(source.take_aborted(), &aborted, &abort_wake);
                    }
                    let more = if matches!(result, Ok(Some(Answer::Later(_)))) {
                        target
                            .and_then(|target| source.as_mut().ok().map(|s| s.more_for(target)))
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    // The envelope carries tokens. Move their independent host work
                    // out of the module while it is still on its owner thread,
                    // keeping the call id on `local` for `dispatch`.
                    if let (Ok(source), Ok(Some(Answer::Later(first)))) = (source.as_mut(), &result)
                    {
                        for request in std::iter::once(first).chain(&more) {
                            if let Some(token) = request.continuation.filter(|token| {
                                request.is_independent_continuation()
                                    && source.host_continuation(*token)
                            }) {
                                if let Dispatch::Run(work) = source.dispatch(token, &local) {
                                    let pull = request.fetch_body_pull.clone();
                                    guard.0.handoffs.lock().unwrap().insert(token, (work, pull));
                                }
                            }
                        }
                    }
                    guard.finish(&local);
                    reply.send(envelope::encode_optional(result, more, &mut local, logs));
                }
                // Retired on its owner, after its last turn.
                drop(source);
            })
            .map_err(|e| unavailable(format!("the owner thread could not start: {e}")))?;
        self.owner = Some(Arc::new(Mutex::new(OwnerQueue {
            sender: jobs,
            pending: None,
            unqueued: HashMap::new(),
        })));
        Ok(())
    }
}

/// Tell the instance on its owner what is still in flight, without tokens:
/// the proxy's mean nothing there. An argument that doesn't cross leaves its
/// request out, which only lets its call go too.
pub(super) fn forget<D: DataSource>(source: &mut D, store: &Store, in_flight: &[Flight]) {
    let decoded: Vec<_> = in_flight
        .iter()
        .filter_map(|((target, name, args), fetch, call)| {
            Some((
                *target,
                name.as_str(),
                decode_args(args).ok()?,
                *fetch,
                *call,
            ))
        })
        .collect();
    let view: Vec<InFlight<'_>> = decoded
        .iter()
        .map(|(target, source, args, fetch, call)| InFlight {
            target: *target,
            source,
            args,
            fetch: *fetch,
            continuation: None,
            call: *call,
        })
        .collect();
    source.forgotten(store, &view);
}

#[allow(clippy::too_many_arguments)]
fn parse_fetch<D: DataSource>(
    source: &mut D,
    target: Option<Target>,
    request: (Option<u64>, Option<u64>),
    store: &mut Store,
    name: &str,
    args: &[Value],
    outcome: Outcome,
) -> Result<Option<Answer>, DataError> {
    let (fetch, continuation) = request;
    match target {
        Some(target) => source.parse_fetch_for(target, fetch, store, name, args, outcome),
        None => source
            .parse_tool(fetch, continuation, store, name, args, outcome)
            .map(Some),
    }
}

/// One turn (LLP 1027.002 D3, change 3): begin or resume; stay on the owner
/// through every wait the source runs itself (its storage, its own worker
/// closures); end at an answer, an error, or a request only the host can run
/// (`fetch`, the portable storage protocol) — a yield.
#[allow(clippy::too_many_arguments)]
fn turn<D: DataSource>(
    source: &mut D,
    local: &mut Store,
    target: Option<Target>,
    name: &str,
    args: &[Value],
    outcome: Option<(Option<u64>, Option<u64>, Outcome)>,
    retired: &AtomicBool,
) -> Result<Option<Answer>, DataError> {
    let mut result = match outcome {
        None => crate::answer(source, target, local, name, args).map(Some),
        Some((fetch, continuation, outcome)) => parse_fetch(
            source,
            target,
            (fetch, continuation),
            local,
            name,
            args,
            outcome,
        ),
    };
    loop {
        match result {
            // A long poll on the worker's own work (LLP 1016.000 D8): refused before that work runs.
            Ok(Some(Answer::Later(request))) if request.long_poll_refusal().is_some() => {
                if let Some(token) = request.continuation {
                    source.discard(token);
                }
                return Err(unavailable(request.long_poll_refusal().unwrap_or_default()));
            }
            // Keepalive on the worker's own work, or on a socket it would refuse to place: the rule refuses it
            // first, as every host does, so its stand-in crosses to `parse` (`Request::refused_stand_in`).
            Ok(Some(Answer::Later(request)))
                if (request.continuation.is_some() || request.socket) && request.keepalive =>
            {
                if let Some(token) = request.continuation {
                    source.discard(token);
                }
                let (_, stand_in) = request
                    .refused_stand_in()
                    .expect("work or a socket is refused keepalive");
                return Ok(Some(Answer::Later(stand_in)));
            }
            // A Rust source's two-way socket (`Request::socket`, LLP 1016.003): its turns
            // are the main thread's, so it is refused rather than opened to only listen.
            // A TypeScript module's socket, whose request names its fetch, listens as
            // LLP 1016.000 D7 declares for a worker.
            Ok(Some(Answer::Later(request)))
                if request.socket
                    && request.fetch.is_none()
                    && request.listen.is_none()
                    && !request.is_process() =>
            {
                return Err(unavailable(
                    "Request::socket is unavailable in a worker-placed source; place it on main",
                ));
            }
            // A wait for the answer's own timer is the runner's to keep
            // until due (LLP 1027.000 D1): it yields, as a fetch does.
            Ok(Some(Answer::Later(request)))
                if request.continuation.is_some()
                    && request.due_ms.is_none()
                    && !source.host_continuation(request.continuation.expect("checked")) =>
            {
                let token = request.continuation.expect("checked");
                let Some(work) = source.continuation(token) else {
                    return Err(unavailable(format!(
                        "`{name}`: a continuation with no work on its owner"
                    )));
                };
                let outcome = work();
                if retired.load(Ordering::Acquire) {
                    return Err(unavailable("the module's worker was retired"));
                }
                result = parse_fetch(
                    source,
                    target,
                    (request.fetch, request.continuation),
                    local,
                    name,
                    args,
                    outcome,
                );
            }
            other => return other,
        }
    }
}
