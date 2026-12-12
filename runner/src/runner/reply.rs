//! Request replies and their transactions.

use super::*;

impl<D: DataSource> Runner<D> {
    /// A long poll's reply, an event or not (LLP 1016.000 D8): from its first
    /// it is held, and each raises `heldReplies` for `clock held`.
    fn long_poll_replied(&mut self, ticket: u64) {
        let p = self.pending.get_mut(ticket).expect("pending ticket");
        p.replied = true;
        let target = p.target;
        if let Target::Resource(i) = target {
            self.mark_member_dirty(i);
        }
        self.count_held_reply(target);
        self.sync_pending_flags();
    }

    pub(super) fn count_held_reply(&mut self, target: Target) {
        let name = self.target_name(target);
        match self.held_replies.iter_mut().find(|(n, _)| *n == name) {
            Some((_, count)) => *count += 1,
            None => self.held_replies.push((name, 1)),
        }
    }

    /// Whether request `ticket` is still wanted. A host asks after each
    /// commit and lets go of the work for any it holds that isn't (LLP 1016
    /// D5): a superseded or forgotten reply would only be dropped here, except
    /// a superseded request with effects, which keeps its transport until
    /// settlement asks its source whether to keep it as module work.
    pub fn holds(&self, ticket: u64) -> bool {
        if self.is_superseded(ticket) {
            return !self.poisoned
                && self
                    .pending
                    .iter()
                    .any(|p| p.ticket == ticket && p.admitted_effects());
        }
        self.is_background(ticket)
            || self.is_tool(ticket)
            || self.is_module_work(ticket)
            || self.is_mapper_turn(ticket)
            || self.pending.contains_ticket(ticket)
    }

    /// The host brought back the outcome of request `ticket`: the source
    /// parses it, the resource takes its value or the mutation's slot its
    /// `some`, and everything downstream settles as after an action — one
    /// commit. A ticket no longer held (forgotten, D5) is dropped with a
    /// journal line and no commit.
    pub fn fulfill(
        &mut self,
        ticket: u64,
        outcome: Outcome,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        self.fulfill_measured(ticket, outcome, None)
    }

    /// Fulfill with execution and delivery wait measured by the executor,
    /// never by the seekable agent clock. Missing measurements stay unnamed.
    pub fn fulfill_measured(
        &mut self,
        ticket: u64,
        outcome: Outcome,
        timing: Option<crate::CompletionTiming>,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let (outcome, timing) = match self.park_fixture_reply(ticket, outcome, timing) {
            Some(reply) => reply,
            None => return Ok(None),
        };
        let binding = self.request_completion(ticket);
        let completion = match &binding {
            Some(binding) => binding.completion(outcome, timing),
            None => Completion::Reply { outcome, timing },
        };
        let capability = binding.as_ref().and_then(CompletionReply::delivery);
        match capability {
            Some(capability) => self.deliver(capability, completion),
            // Unissued, consumed or retired requests keep their integer
            // protocol during carry (LLP 1172.019 §2 item 1).
            None => self.deliver_reply(ticket, completion),
        }
    }

    pub(super) fn deliver_reply(
        &mut self,
        ticket: u64,
        completion: Completion,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let (Completion::Reply { outcome, timing }
        | Completion::Subscription { outcome, timing }
        | Completion::DurableOperation { outcome, timing }) = completion
        else {
            unreachable!("callback dispatched by deliver")
        };
        // A let-go request's reply: it has ended, and an abort names it no more.
        self.retired_fetches.retain(|r| r.1 != ticket);
        let answering = std::mem::replace(&mut self.churn.answering, true);
        let out = self.arrived(|r| r.fulfill_now(ticket, outcome, timing));
        self.churn.answering = answering;
        out
    }

    pub(super) fn fulfill_now(
        &mut self,
        ticket: u64,
        outcome: Outcome,
        timing: Option<crate::CompletionTiming>,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        self.hear_aborted();
        self.remove_held_fetch(ticket);
        if self.is_superseded(ticket) {
            let failed = self.failed_tickets.remove(&ticket).is_some();
            self.cancel_stream_fixture(ticket);
            let handles = self.landed_handles(ticket);
            self.landed_send(ticket);
            // Settlement would let a superseded request with effects go and its
            // source keep it as module work, waiting on this reply. It is let
            // go now instead, so a source that keeps it is handed this reply.
            // A stripped superseded stand-in keeps `target`'s pending state and
            // asked arguments stable across `module_commit` until settlement
            // applies the scripted source answer.
            if failed {
                if let Some(p) = self.pending.get_mut(ticket) {
                    p.effects = false;
                }
            } else if !self.poisoned {
                let stand_in = self
                    .pending
                    .get(ticket)
                    .filter(|p| p.admitted_effects())
                    .map(|p| (p.target, p.superseded_stand_in(self.next_ticket)));
                if let Some((target, stand_in)) = stand_in {
                    if self.forget_ticket(target) {
                        self.next_ticket += 1;
                        self.hear_forgotten();
                        self.keep_sent(false);
                        self.hear_aborted();
                        self.announced.supersede([stand_in.ticket]);
                        self.pending.push(stand_in);
                        self.prune_superseded();
                        self.prune_fixture_replies();
                        if self.is_module_work(ticket) {
                            if let Some(handles) = handles {
                                self.dispose(handles, "its reply was dropped");
                            }
                            return self.module_work_landed(ticket, outcome);
                        }
                    }
                }
            }
            self.prune_fixture_replies();
            if let Some(handles) = handles {
                self.dispose(handles, "its reply was dropped");
            }
            let summary = reply_summary(&outcome, timing);
            self.log(super::lines::dropped(ticket, &summary));
            self.data.dropped_reply(&mut self.store, &outcome);
            self.dispose_dropped();
            return Ok(None);
        }
        if let Some(message) = self.failed_tickets.remove(&ticket) {
            // An upload's start (or message) arriving before the retired
            // executor's failure confirms the upload reached the network (LLP 1016.000 D10).
            if let Some(p) = self.pending.get_mut(ticket).filter(|p| p.upload) {
                if matches!(&outcome, Outcome::Message(m) if m.upload_started())
                    || (p.stream.is_some() && !outcome.messages().is_empty())
                {
                    p.sent = true;
                }
            }
            let result = self.executor_failed(ticket, message);
            self.data.dropped_reply(&mut self.store, &outcome);
            return result;
        }
        if self.is_background(ticket) {
            // Its own path (LLP 1097 D5): no commit, no `then`, no update.
            self.background_landed(outcome);
            return Ok(None);
        }
        if self.is_tool(ticket) {
            // A handler's request (LLP 1133.016 D9): its turn resumes, no commit.
            self.tool_landed(ticket, outcome);
            return Ok(None);
        }
        if self.is_module_work(ticket) {
            // Module work's (LLP 1146 D2): its turn, then a commit of its own.
            return self.module_work_landed(ticket, outcome);
        }
        // A stream's mapper turn, and what lands behind one (`mapper_turns.rs`).
        let outcome = match self.behind_turns(ticket, outcome) {
            std::ops::ControlFlow::Continue(outcome) => outcome,
            std::ops::ControlFlow::Break(done) => return done,
        };
        let summary = reply_summary(&outcome, timing);
        // A kept ask was never sent (`advance/kept.rs`): no reply is its.
        let Some(p) = self.pending.get(ticket).filter(|p| p.kept.is_none()) else {
            self.log(super::lines::dropped(ticket, &summary));
            self.data.dropped_reply(&mut self.store, &outcome);
            // A module's reply carrying handles that is not delivered
            // disposes of them (LLP 1133.009 D6).
            self.dispose_dropped();
            return Ok(None);
        };
        let (stream, long_poll, upload, fixture, target, reask) = (
            p.stream.is_some(),
            p.long_poll,
            p.upload,
            p.stream_meta.as_deref().is_some_and(|m| m.fixture),
            p.target,
            p.reask_at.is_some(),
        );
        let handles = self.landed_handles(ticket);
        self.landed_send(ticket);
        if let (true, Outcome::Message(m)) = (stream, &outcome) {
            // A long poll's reply that is no event (LLP 1016.000 D8): it holds.
            if long_poll && m.event == crate::LONG_POLL_REPLY {
                self.long_poll_replied(ticket);
                return Ok(None);
            }
            // A listener's word on its address alone (LLP 1133.005 D2).
            if self.listen_event(ticket, m) {
                return Ok(None);
            }
            // An upload's start (LLP 1016.000 D10): noted; no mapper sees it.
            if upload && m.upload_started() {
                self.pending.get_mut(ticket).expect("pending ticket").sent = true;
                return Ok(None);
            }
            return self.message(ticket, outcome, &summary);
        }
        // Messages that waited together (LLP 1016.000 D4): one commit.
        // An empty batch marks a parked/empty stream fixture open so `clock data`
        // no longer waits on it while `pending(r)` still waits for a mapped value.
        if let (true, Outcome::Messages(ms)) = (stream, &outcome) {
            if ms.is_empty() {
                if fixture {
                    self.pending
                        .get_mut(ticket)
                        .expect("pending ticket")
                        .fixture_opened = true;
                    if let Target::Resource(i) = target {
                        self.mark_member_dirty(i);
                    }
                    self.sync_pending_flags();
                }
                return Ok(None);
            }
            return self.message(ticket, outcome, &summary);
        }
        self.cancel_stream_fixture(ticket);
        // A re-ask's wait was never sent (`overrun.rs`): only its invocation's end fails it.
        if reask {
            return self.reask_answered(ticket, outcome, &summary);
        }
        // An upload's reply says it reached the network too (D10), which a
        // refused commit of it does not undo.
        let p = self.pending.get_mut(ticket).expect("pending ticket");
        p.sent |= p.upload && !matches!(outcome, Outcome::Failed { .. });
        self.land_reply(ticket, &summary, handles, |r, p| {
            r.fulfill_inner(p, outcome)
        })
    }

    /// The reply of `ticket`, landed by `inner` as one commit.
    /// A kept result is published through it too (`advance/kept.rs`).
    pub(super) fn land_reply(
        &mut self,
        ticket: u64,
        summary: &str,
        handles: Option<(String, Vec<String>)>,
        inner: impl FnOnce(&mut Self, PendingReq) -> Result<CommitReceipt, RunnerError>,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        self.overrun.replied = false;
        debug_assert!(self.kept_landing.is_none());
        let was_poisoned = self.poisoned;
        let checkpoint = self.checkpoint();
        let p = self.pending.remove_ticket(ticket).expect("pending ticket");
        self.sync_pending_after_remove(p.target);
        if p.held || p.long_poll {
            self.count_held_reply(p.target);
        }
        let what = super::lines::fulfilling(p.ticket, &self.target_name(p.target), summary);
        let (ticket, target, again) = (p.ticket, p.target, p.ask_again);
        // An answer lands as a commit of its request's origin (LLP 1133.002
        // D12), with every cause the request has (LLP 1133.035 D16 item 6).
        let cause = self.ticket_cause(ticket);
        let result = self.as_cause(cause, |r| inner(r, p));
        self.conclude(checkpoint, &result, was_poisoned);
        // Its `then` is armed under the same origin, invocation and causes.
        self.as_cause(cause, |r| r.arm_then(result.is_ok()));
        self.arm_next(result.is_ok());
        self.log_outcome(&what, &result, was_poisoned);
        match (self.kept_landing.take(), handles, &result) {
            (Some(kept), handles, Ok(_)) => self.kept_stands(kept, target, handles),
            (_, Some(handles), Err(e))
                if e.is_held_at_once()
                    && self.pending.get(ticket).is_some_and(|p| p.kept.is_some()) =>
            {
                self.kept_handles.push((ticket, handles));
            }
            (_, Some(handles), Err(_)) => self.dispose(handles, "its commit was refused"),
            _ => {}
        }
        if let Err(e) = &result {
            // A one-shot reply is spent whatever refused its commit: the host
            // delivers it once, so left in flight by the rollback it would be
            // pending forever (a mutation's write shown, a resource's
            // `pending(…)`, a clock waiting on it), whether the source failed
            // to take it, a refusal's shaped failure trapped, or a value it
            // took trapped in a derive. The failure is in the journal (above);
            // what the host needs now is the commit that takes the target out
            // of `pending`. Admission refusal alone cannot restart a source
            // whose earlier turns may have written. A held at-once refusal
            // belongs to the hold, not this reader, so propagate it directly.
            if self.holds(ticket) && !e.is_held_at_once() {
                // Its own turn over its budget: asked again (`overrun.rs`).
                if self.hold_overrun_reply(ticket, target, e) {
                    return Ok(None);
                }
                return self.release_failed_as_asked(
                    ticket,
                    target,
                    crate::failure::Failure::of(e),
                );
            }
        }
        self.as_cause(cause, |r| r.after_kept_read(target, ticket, again, result))
            .map(Some)
    }

    /// One message of the open stream at `pos` (LLP 1016.000 D1): parsed
    /// like a single reply and committed as its own settlement, with the
    /// ticket kept open. A message the source cannot take ends the stream,
    /// as a failed reply ends a request.
    fn message(
        &mut self,
        ticket: u64,
        outcome: Outcome,
        summary: &str,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let was_poisoned = self.poisoned;
        // An upload's bytes sent: it has reached the network (D10), which a
        // refused commit of this message does not undo.
        let p = self.pending.get_mut(ticket).expect("pending stream");
        let (upload, long_poll) = (p.upload, p.long_poll);
        p.sent |= upload;
        let checkpoint = self.checkpoint();
        if long_poll {
            self.long_poll_replied(ticket);
        }
        let p = self.pending.get_mut(ticket).expect("pending stream");
        if let Some(count) = p.stream.as_mut() {
            for m in outcome.messages() {
                count.coalesced += u64::from(m.coalesced);
                sockets::socket_message(count, m);
            }
        }
        let p = p.clone();
        if let Target::Resource(i) = p.target {
            self.mark_member_dirty(i);
        }
        self.note_child_outcome(p.ticket, &outcome);
        let (ticket, target, name) = (p.ticket, p.target, self.target_name(p.target));
        let what = super::lines::fulfilling(ticket, &name, summary);
        let before = self.sockets.len();
        crate::stream_timing::entered(ticket);
        // A frame lands as a commit of its stream's origin (LLP 1133.002
        // D12), with every cause its request has (LLP 1133.035 D16 item 6),
        // as a one-shot's reply does: a stream a tool asked answers as the
        // tool's, frame after frame.
        let cause = self.ticket_cause(ticket);
        let result = self.as_cause(cause, |r| r.fulfill_inner(p, outcome));
        // What the mapper staged answering this frame (LLP 1016.000 D7):
        // addressed for the commit, or left staged by a frame that failed.
        // The commit's answers may have sent too (its amendment of
        // 2026-10-18); their batches are not the mapper's.
        let left_ops = self.store.take_sockets();
        let left = !left_ops.is_empty();
        let mapper = |b: &crate::SocketSend| matches!(b.origin, crate::SocketOrigin::Mapper(_));
        let replied = left || self.sockets[before..].iter().any(mapper);
        self.conclude(checkpoint, &result, was_poisoned);
        crate::stream_timing::committed(result.is_ok());
        self.as_cause(cause, |r| r.arm_then(result.is_ok()));
        self.arm_next(result.is_ok());
        self.log_outcome(&what, &result, was_poisoned);
        // Or by one whose answer reopened the stream, which sends none.
        if replied && (result.is_err() || left) {
            let why = (result.as_ref().err())
                .map_or("its answer reopened the stream".into(), |e| {
                    crate::failure::Failure::of(e).message
                });
            if left {
                self.discard_staged_sockets(&left_ops, &why);
            }
            self.log(sockets::refused(&crate::SocketOrigin::Mapper(name), &why));
        }
        if let (Err(e), true) = (&result, self.holds(ticket)) {
            if !e.is_held_at_once() {
                return self.release_failed_as_asked(
                    ticket,
                    target,
                    crate::failure::Failure::of(e),
                );
            }
        }
        result.map(Some)
    }

    pub(super) fn worker_dispatched(&mut self, token: u64, dispatch: &Dispatch) {
        if matches!(dispatch, Dispatch::Run(_)) {
            let ticket = self
                .pending
                .iter()
                .find(|p| {
                    p.source_turn && p.continuation == Some(token) && !p.continuation_dispatched
                })
                .map(|p| p.ticket);
            if let Some(p) = ticket.and_then(|t| self.pending.get_mut(t)) {
                debug_assert!(p.worker_revision.is_none());
                p.worker_revision = Some(self.store.revision());
            }
        }
    }

    pub(super) fn fulfill_inner(
        &mut self,
        p: PendingReq,
        outcome: Outcome,
    ) -> Result<CommitReceipt, RunnerError> {
        if self.poisoned {
            return Err(RunnerError::Poisoned);
        }
        self.overrun.launch = p.launch;
        let name = self.target_name(p.target);
        let turn = std::mem::take(&mut self.mapper_turns.landing);
        let message = p.stream.is_some() && !outcome.messages().is_empty();
        let messages = outcome.messages().len().max(1) as u64;
        let ty = match p.target {
            Target::Resource(i) => self.resource_row(i).ty,
            Target::Mutation(m) | Target::Sent(m, _) => self.mutation_row(m).ty,
        };
        let parsed = self.parse_reply_turn(&p, outcome, message, ty);
        self.finish_parsed_turn(p, parsed, name, ty, message, turn, messages)
    }

    pub(super) fn parse_reply_turn(
        &mut self,
        p: &PendingReq,
        outcome: Outcome,
        message: bool,
        ty: exact_plan::TypesId,
    ) -> ParsedTurn {
        self.store.take_topics();
        self.store.take_secret_reads();
        self.store.take_stand_writes();
        self.store.take_continued();
        self.store.take_synced();
        self.snapshot_sockets();
        // A live module source's answer may name when it goes stale (LLP
        // 1133.015 D7), whether Contract or data code reads it.
        let live = (self.plan.module_named(&p.source))
            .filter(|row| row.live && !row.send)
            .map(|row| self.module_key(row))
            .or_else(|| (p.keepable.as_ref()).and_then(|r| self.module_topic(&r.body)));
        let outcome = match (live, outcome) {
            (Some(key), Outcome::Response(mut response)) => {
                response.body = self.take_stale(&key, std::mem::take(&mut response.body));
                Outcome::Response(response)
            }
            (_, outcome) => outcome,
        };
        self.sync_store_clock();
        let obs_before = self.store.observations();
        let facts_before = self.store.fact_reads();
        let revision_before = self.store.revision();
        let writes_before = self.store.writes().len();
        let (stale_before_parse, module_wait_active) = match p.target {
            Target::Resource(i) => (
                self.resources[i].state.as_ref().is_some_and(|s| {
                    self.store_stale(i, self.effective_state_store_revision(i, s))
                }),
                p.module_again.is_some_and(|m| !self.store_stale(i, m)),
            ),
            _ => (false, false),
        };
        let worker = self.store.start_worker_reply(p.worker_revision);
        let parsed = if Self::activity_send(&p.source) {
            Self::activity_reply(&self.plan, ty, outcome).map(Some)
        } else if self.plan.module_named(&p.source).is_some() {
            self.module_parse(p.target, ty, &p.source, outcome)
                .map(Some)
        } else if self.plan.fetch_named(&p.source).is_some() {
            self.fetch_parse(ty, &p.source, outcome).map(Some)
        } else {
            let parsed = match outcome {
                Outcome::Messages(batch) => self.parse_batch(p, batch),
                outcome => self.parse_frame(p, message, outcome),
            };
            let parsed = parsed.and_then(|answer| match answer {
                Some(answer) if p.target.mutation().is_some() => {
                    self.single_answer(p.target, Ok(answer)).map(Some)
                }
                answer => Ok(answer),
            });
            self.refuse_locked(parsed)
        };
        let worker = self.store.finish_worker_reply(worker);
        self.take_data_logs();
        let reads = self.take_read_record(obs_before, facts_before);
        let topics = self.store.take_topics();
        let stand_writes = self.store.take_stand_writes();
        let continued = self.store.take_continued();
        let read_uncommitted = self.store.take_read_uncommitted();
        let synced = self.store.take_synced();
        if !message {
            self.store.take_sockets();
        }
        let answer_sockets = self.store.take_answer_sockets();
        ParsedTurn {
            parsed,
            worker,
            reads,
            topics,
            stale_before_parse,
            module_wait_active,
            revision_before,
            writes_before,
            stand_writes,
            continued,
            read_uncommitted,
            synced,
            answer_sockets,
            deferred_writes: None,
            detached_clean: false,
        }
    }

    pub(super) fn take_read_record(
        &self,
        obs_before: (usize, usize, usize, usize),
        facts_before: usize,
    ) -> Option<ReadRecord> {
        let (reads, draws, clocks, natives) = self.store.observations();
        let facts = self.store.fact_reads() - facts_before;
        let reads = reads - obs_before.0;
        let clocks = clocks - obs_before.2;
        if reads == 0 && clocks == 0 {
            return None;
        }
        let secrets = self.store.take_secret_reads();
        Some(ReadRecord {
            reads,
            draws: draws - obs_before.1,
            clocks,
            natives: natives - obs_before.3,
            facts,
            secrets,
        })
    }

    pub(super) fn apply_read_record(&mut self, i: usize, rec: &ReadRecord, set_reply_reader: bool) {
        debug_assert!(rec.reads >= rec.draws.saturating_add(rec.facts));
        let first_clock = rec.clocks > 0 && !self.resources[i].clock_reader;
        let row = &mut self.resources[i];
        row.store_reader |= rec.reads > 0;
        row.entropy_reader |= rec.draws > 0;
        row.ask_fact_reader |= rec.facts > 0;
        row.clock_reader |= rec.clocks > 0;
        row.native_caller |= rec.natives > 0;
        row.secret_reads.merge(&rec.secrets);
        row.reads_known = true;
        if let crate::StoreReadSet::Names(names) = &row.secret_reads {
            debug_assert!(names.len() <= self.store.granted().len());
        }
        if first_clock {
            let source = self.plan.str(self.resource_row(i).source);
            if !exact_plan::runner_owned_source(source) {
                let name = self.plan.str(self.resource_row(i).name).to_string();
                let warning = format!(
                    "warning [ambient-clock] resource `{name}` read the ambient clock; its answer is excluded from bake and will not auto-refresh on elapsed time (use exactTime or every(...) for reactive time)"
                );
                self.log(warning.clone());
                if !self.bake_warnings.contains(&warning) {
                    self.bake_warnings.push(warning);
                }
            }
        }
        if set_reply_reader && rec.reads > 0 {
            self.module_work.reply_reader = Some((i, rec.secrets.clone()));
        }
        self.mark_member_dirty(i);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish_parsed_turn(
        &mut self,
        mut p: PendingReq,
        parsed_turn: ParsedTurn,
        name: String,
        ty: exact_plan::TypesId,
        message: bool,
        turn: bool,
        messages: u64,
    ) -> Result<CommitReceipt, RunnerError> {
        let ParsedTurn {
            parsed,
            worker,
            reads,
            topics,
            stale_before_parse,
            module_wait_active,
            revision_before,
            writes_before,
            stand_writes,
            continued,
            read_uncommitted,
            synced,
            answer_sockets,
            deferred_writes,
            detached_clean,
        } = parsed_turn;
        let (revision_before, writes_before, continued) = if let Some(dw) = deferred_writes {
            let rev_before = self.store.revision();
            let w_before = self.store.writes().len();
            if stand_writes {
                self.store.stand_writes();
            }
            let mut cont = None;
            for (idx, write) in dw.writes.iter().enumerate() {
                if dw.continued_rel_at == Some(idx) {
                    cont = Some((self.store.revision(), self.store.writes().len()));
                    self.store.continue_answer();
                }
                let _ = self.store.rewrite(write);
            }
            if dw.continued_rel_at == Some(dw.writes.len()) {
                cont = Some((self.store.revision(), self.store.writes().len()));
                self.store.continue_answer();
            }
            let _ = self.store.take_stand_writes();
            let _ = self.store.take_continued();
            let _ = self.store.take_read_uncommitted();
            (rev_before, w_before, cont)
        } else if detached_clean {
            let rev = self.store.revision();
            let w = self.store.writes().len();
            (rev, w, continued.map(|_| (rev, w)))
        } else {
            (revision_before, writes_before, continued)
        };
        // What this reply's turn watched joins the resource's topics whatever
        // the reply says: a turn that yields another request (a long native
        // call) watched them as much as the one that answers.
        if let Target::Resource(i) = p.target {
            // A read in a later turn (after an `await`) makes a store reader
            // as one in the first does (LLP 1146 §2.3).
            if let Some(rec) = &reads {
                self.apply_read_record(i, rec, true);
            }
            for topic in topics {
                if !self.resources[i].watching.contains(&topic) {
                    self.resources[i].watching.push(topic);
                }
            }
        }
        if let Err(error) = worker {
            if let Ok(Some(Answer::Later(request))) = &parsed {
                self.discard_request(request);
                for request in self.data.more_for(p.target) {
                    self.discard_request(&request);
                }
            }
            if let Target::Resource(i) = p.target {
                let effects = p.is_replay_unsafe()
                    || self
                        .pending
                        .iter()
                        .any(|q| q.target == p.target && q.is_replay_unsafe());
                if !effects {
                    self.forget(p.target);
                    self.forgot = true;
                    self.force_refresh(i);
                    return self.settle_landed();
                }
            }
            return Err(RunnerError::Data {
                resource: name,
                error,
            });
        }
        // What the turn wrote stands, whatever the commit then does, when its
        // source says so (`Store::stand_writes`: a TypeScript answer's turn
        // after an `await`, which may then fail or answer outside its shape)
        // or it takes the reply to a request with effects, keeping what the
        // server did: a browser runs either outside every commit (LLP 1146
        // §2.3). Otherwise what a first turn run at dispatch wrote past its
        // answer's first `await` stands (`Store::continue_answer`), made again
        // after a refusal (`rewrite_continued`). A name the turn wrote asks
        // its failed readers again, but for what it wrote before that
        // `await`, the asking commit's.
        let asks_from = continued.map_or(revision_before, |(rev, _)| rev);
        debug_assert!((revision_before..=self.store.revision()).contains(&asks_from));
        let writes_after = self.store.writes().len();
        let stands_from = match (stand_writes || p.effects, continued) {
            (true, _) => {
                debug_assert!(self.module_work.standing.is_none());
                debug_assert!(self.module_work.continued.is_empty());
                self.module_work.standing = Some((self.store.checkpoint(), asks_from));
                writes_before
            }
            (false, Some((_, at))) => {
                debug_assert!((writes_before..=writes_after).contains(&at));
                self.hold_continued_with(p.target, at, read_uncommitted);
                at
            }
            (false, None) => writes_after,
        };
        // A re-ask after a turn over its budget runs the answer from its start
        // and would make a write that stands a second time: this turn's, when
        // it stands whatever the commit does, and, for the answer's later
        // rounds, any this turn made once its commit stands. A removal of an
        // absent name is a write too, though it changes no revision. A lease's
        // sync is not the answer's write: the re-ask syncs again
        // (`Store::sync_leased`).
        debug_assert!(synced <= writes_after - writes_before);
        let own = writes_after - writes_before - synced;
        let replayable = own == 0 || stands_from == writes_after;
        p.replay_unsafe |= own != 0;
        if self.store.revision() != asks_from {
            self.ask_failed_readers(Some(p.target), asks_from);
        }
        // A socket mapper stages for this commit (LLP 1016.000 D7).
        // An answer sends whatever its turn staged (2026-10-18 amendment).
        self.stage_answer_ops(p.target, answer_sockets);
        self.overrun.replied = matches!(parsed, Err(DataError::Overrun(_))) && replayable;
        if let (Target::Resource(i), Err(DataError::DeferredAtBake { fact, .. }), false) =
            (p.target, &parsed, p.is_replay_unsafe())
        {
            self.forget_ticket(p.target);
            let r = &mut self.resources[i];
            (r.state, r.failed_args, r.failed_why) = (None, None, None);
            r.fact_reader = false;
            self.refresh_next.retain(|&forced| forced != i);
            self.deferred_reply = Some((i, p.args, *fact));
            self.sync_pending_flags();
            return self.settle_landed();
        }
        let parsed = parsed.map_err(|error| RunnerError::Data {
            resource: name.clone(),
            error,
        })?;
        let Some(parsed) = parsed else {
            if p.target.mutation().is_some()
                || !self
                    .pending
                    .for_target(p.target)
                    .any(|q| q.ticket != p.ticket)
            {
                return Err(RunnerError::Data {
                    resource: name,
                    error: DataError::Unavailable(
                        "an answer without new work needs another resource request in flight"
                            .into(),
                    ),
                });
            }
            self.continue_answer(&p);
            return self.finish_continuing_turn(&p, stale_before_parse, module_wait_active);
        };
        if let (Target::Resource(i), Answer::Later(request)) = (p.target, &parsed) {
            if self.is_placeholder_row(i) && !request.immediate_source_turn() {
                self.discard_request(request);
                for request in self.data.more_for(p.target) {
                    self.discard_request(&request);
                }
                return Err(self.unanswerable(i));
            }
        }
        let value = match parsed {
            Answer::Now(value) => value,
            // A mapper that answered with a promise: its next turn (`mapper_turns.rs`).
            // What it sent before its first `await` goes with this commit.
            Answer::Later(request) if (message || turn) && request.continuation.is_some() => {
                if let (true, Err(why)) = (message, self.stage_replies(&p)) {
                    let error = DataError::Unavailable(why);
                    return Err(RunnerError::Data {
                        resource: name,
                        error,
                    });
                }
                self.mapper_turn(p.ticket, request);
                return self.finish_continuing_turn(&p, stale_before_parse, module_wait_active);
            }
            Answer::Later(request) if message && !request.stream => {
                // A message commits as its own settlement; a request that is
                // not a stream would replace the stream's ticket with one
                // answer (LLP 1016.000 D1).
                return Err(RunnerError::Data {
                    resource: name,
                    error: DataError::Unavailable(
                        "a stream's message answers now, or reopens the stream".into(),
                    ),
                });
            }
            Answer::Later(request) => {
                self.log(super::lines::one_more(&name));
                let requests = if p.target.mutation().is_some() {
                    vec![request]
                } else {
                    self.requests_for(p.target, request)
                        .map_err(|error| RunnerError::Data {
                            resource: name.clone(),
                            error,
                        })?
                };
                let ticket = self.next_ticket;
                if message || !self.pending.has_target(p.target) {
                    self.enqueue_requests(
                        p.target,
                        p.source.clone(),
                        p.args.clone(),
                        requests,
                        super::resources::Enqueue::Ordinary,
                    );
                } else {
                    for request in requests {
                        self.append_request(
                            p.target,
                            p.source.clone(),
                            p.args.clone(),
                            request,
                            false,
                            false,
                        );
                    }
                }
                self.continue_answer(&p);
                // What a reply asks for next is part of its ask: the launch's
                // while the replied ask is (LLP 1162.000 D1)
                let launch = self.overrun.launch;
                let uploads = &mut self.uploads;
                self.pending.for_target_mut(p.target, |next| {
                    if next.ticket >= ticket {
                        next.launch = launch;
                        next.asked_args.clone_from(&p.asked_args);
                        if p.upload {
                            uploads.continue_at(p.ticket, next, p.sent);
                        }
                    }
                });
                return self.finish_continuing_turn(&p, stale_before_parse, module_wait_active);
            }
        };
        self.land_answer(p, value, (name, ty), message, turn, messages)
    }

    /// Advance the owning resource's store revision across a continuing `parse`
    /// turn so its own writes or newly read secrets do not self-cancel on a
    /// subsequent commit.
    fn finish_continuing_turn(
        &mut self,
        p: &PendingReq,
        stale_before_parse: bool,
        module_wait_active: bool,
    ) -> Result<CommitReceipt, RunnerError> {
        let rev = self.store.revision();
        if let Target::Resource(i) = p.target {
            self.mark_member_dirty(i);
            if !stale_before_parse {
                if let Some(state) = &mut self.resources[i].state {
                    state.store_revision = rev;
                }
            } else if module_wait_active {
                debug_assert!(p.module_again.is_some());
                self.pending.for_target_mut(p.target, |next| {
                    if next.module_again.is_some() {
                        next.module_again = Some(rev);
                    }
                });
            }
        }
        self.update()
    }

    pub(super) fn land_answer(
        &mut self,
        p: PendingReq,
        value: Value,
        (name, ty): (String, exact_plan::TypesId),
        message: bool,
        turn: bool,
        messages: u64,
    ) -> Result<CommitReceipt, RunnerError> {
        if !message && !turn && self.forget_ticket_removed(p.target).1 {
            self.sync_pending_after_remove(p.target);
        }
        if !self.conforms(&value, ty) {
            return Err(self.shape(name, &value, ty));
        }
        // While its source is held, the result is kept, and this commit
        // publishes the rest of its turn (LLP 1103 D5a).
        if self.should_keep(&p) {
            debug_assert!(!message && !turn, "a stream is never held");
            let cursor = match p.target {
                Target::Resource(i) => self.sample_cursor(i, None),
                _ => None,
            };
            let kept = super::advance::kept::Kept::Value(crate::held::Held::new(value), cursor);
            self.kept_landing = Some(self.keep_end(p, kept));
            return self.settle_landed();
        }
        // Its replies go out once this frame's commit stands (D7).
        if message {
            if let Err(why) = self.stage_replies(&p) {
                let error = DataError::Unavailable(why);
                return Err(RunnerError::Data {
                    resource: name,
                    error,
                });
            }
        }
        if message || turn {
            let pending = self.pending.get_mut(p.ticket);
            if let Some(count) = pending.and_then(|p| p.stream.as_mut()) {
                count.messages += messages;
            }
            self.sync_pending_flags();
        }
        match p.target {
            Target::Resource(i) => {
                self.mark_member_dirty(i);
                let shown = self.resources[i].state.take();
                self.revalidated(i, shown.as_ref(), &value);
                self.resources[i].stale = false;
                self.resources[i].failed_args = None;
                self.resources[i].fact_reader = self.resources[i].ask_fact_reader;
                self.resources[i].replay_unsafe = p.is_replay_unsafe();
                let upload_end = p.upload && !message && !turn;
                // A sent upload's end answers the arguments its resource asks, as its
                // mark does (D10); anything else, those its source was asked at.
                let args = if upload_end && p.sent {
                    p.args
                } else {
                    p.asked_args.unwrap_or(p.args)
                };
                self.keep_answer(i, &args, &value);
                if upload_end {
                    let end = super::UploadEnd::Answered(value.clone());
                    self.upload_over(p.ticket, p.sent, end);
                }
                if p.ask_again.context {
                    self.resources[i].landing_read = true;
                }
                if p.ask_again.refresh {
                    if !p.ask_again.context {
                        self.log(super::lines::asked_again(p.ticket, &name, false));
                    }
                    if p.ask_again.untraced {
                        self.note_untraced_ask(i);
                    }
                    self.force_refresh(i);
                }
                self.resources[i].state = Some(ResourceState {
                    inspection_generation: p.inspection_generation,
                    args,
                    value: crate::held::Held::new(value),
                    store_revision: self.store.revision(),
                    placeholder: false,
                    kept_seed: false,
                    from_page: false,
                    answered_for: None,
                    asleep: false,
                    slept: false,
                    origin: p.origin,
                });
                self.inspected_success(i, p.inspection_generation);
            }
            Target::Mutation(m) | Target::Sent(m, _) => {
                let slot = self.mutation_slot(m)?;
                self.land_write(p.target, p.write, &value);
                self.record_landing(m, &value);
                // A parallel send's reply concluding after a later send's
                // leaves the slot and the failure (LLP 1161.000 D4).
                if self.conclude_send(p.target) {
                    self.failed_mut[m] = None;
                    self.land_send(m, slot, Value::some(value));
                }
                // The reply landed: what the mutation changed is asked again
                // in this commit (LLP 1054.000.000 D1); its write shows until
                // that answer lands.
                for r in self.declared_refreshes(m) {
                    self.force_refresh(r);
                }
            }
        }
        self.settle_landed()
    }

    /// The rest of a landing's commit: what it changed settles, then the frame.
    pub(super) fn settle_landed(&mut self) -> Result<CommitReceipt, RunnerError> {
        self.router_change()
            .and_then(|_| self.settle(false))
            .and_then(|_| self.gate_step())?;
        self.update()
    }

    /// Messages that waited together, parsed in arrival order (LLP
    /// 1016.000 D4): the last one's answer is the batch's, and the values
    /// before it are the mapper's to fold. One answered otherwise than now
    /// stops the batch there: a mapper's next turn holds the rest behind
    /// it, in order, and a stream reopened lets them go with its old ticket.
    fn parse_batch(
        &mut self,
        p: &PendingReq,
        batch: Vec<crate::Message>,
    ) -> Result<Option<Answer>, DataError> {
        let mut rest = batch.into_iter();
        let mut last = None;
        while let Some(m) = rest.next() {
            match self.parse_frame(p, true, Outcome::Message(m))? {
                Some(Answer::Now(value)) => last = Some(Answer::Now(value)),
                Some(Answer::Later(request)) if request.continuation.is_some() => {
                    self.hold_behind_turn(p.ticket, rest.collect())
                        .map_err(DataError::Unavailable)?;
                    return Ok(Some(Answer::Later(request)));
                }
                other => return Ok(other),
            }
        }
        Ok(last)
    }

    fn continue_answer(&mut self, previous: &PendingReq) {
        let effects = previous.admitted_effects();
        self.pending.for_target_mut(previous.target, |next| {
            next.ask_again.refresh |= previous.ask_again.refresh;
            next.ask_again.untraced |= previous.ask_again.untraced;
            next.ask_again.context |=
                previous.ask_again.context && next.stream.is_none() && !next.upload;
            next.module_again = next.module_again.or(previous.module_again);
            next.origin = previous.origin;
            next.inspection_generation = previous.inspection_generation;
            next.write = previous.write;
            next.reasks = previous.reasks;
            next.effects |= next.continuation.is_some() && effects;
            next.replay_unsafe |= previous.is_replay_unsafe();
            next.faulted |= previous.faulted;
        });
    }
}

#[derive(Clone)]
pub(super) struct ReadRecord {
    pub(super) reads: usize,
    pub(super) draws: usize,
    pub(super) clocks: usize,
    pub(super) natives: usize,
    pub(super) facts: usize,
    pub(super) secrets: crate::StoreReadSet,
}

pub(super) struct DeferredStoreWrites {
    pub(super) writes: Vec<crate::StoreWrite>,
    pub(super) continued_rel_at: Option<usize>,
}

pub(super) struct ParsedTurn {
    pub(super) parsed: Result<Option<Answer>, DataError>,
    pub(super) worker: Result<(), DataError>,
    pub(super) reads: Option<ReadRecord>,
    pub(super) topics: Vec<String>,
    pub(super) stale_before_parse: bool,
    pub(super) module_wait_active: bool,
    pub(super) revision_before: u64,
    pub(super) writes_before: usize,
    pub(super) stand_writes: bool,
    pub(super) continued: Option<(u64, usize)>,
    pub(super) read_uncommitted: bool,
    pub(super) synced: usize,
    pub(super) answer_sockets: Vec<(usize, crate::SocketOp)>,
    pub(super) deferred_writes: Option<DeferredStoreWrites>,
    pub(super) detached_clean: bool,
}

pub(super) fn reply_summary(outcome: &Outcome, timing: Option<crate::CompletionTiming>) -> String {
    let mut summary = outcome.summary();
    if let Some(timing) = timing {
        if timing.cached {
            summary.push_str("; HTTP cache");
        }
        exact_num::push_text!(&mut summary, "; wall {} ms", timing.elapsed_ms);
        if timing.delivery_wait_ms > 0 {
            exact_num::push_text!(
                &mut summary,
                "; delivery wait {} ms",
                timing.delivery_wait_ms
            );
        }
    }
    summary
}

/// A held data-code call's two halves, whichever comes first: the host's
/// reply, or the answer to send through it.
#[derive(Default)]
pub(in crate::runner) struct Pending {
    pub(in crate::runner) reply: Option<crate::Reply>,
    pub(in crate::runner) outcome: Option<Outcome>,
}

impl Pending {
    pub(in crate::runner) fn complete(slot: &std::sync::Mutex<Pending>, outcome: Outcome) {
        let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
        match s.reply.take() {
            Some(reply) => reply.send(outcome),
            None => s.outcome = Some(outcome),
        }
    }

    /// `work` run now, on this thread, so what it hands an implementation
    /// arrives before anything the runner hands it later; the host's reply
    /// takes its outcome.
    pub(in crate::runner) fn run_now(work: crate::Dispatch) -> crate::Dispatch {
        let crate::Dispatch::Run(crate::Work::Later(run)) = work else {
            return work;
        };
        let slot = std::sync::Arc::new(std::sync::Mutex::new(Pending::default()));
        let answered = slot.clone();
        run(crate::Reply::new(move |outcome| {
            Pending::complete(&answered, outcome)
        }));
        crate::Dispatch::Run(crate::Work::Later(Box::new(move |reply| {
            let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
            match s.outcome.take() {
                Some(outcome) => reply.send(outcome),
                None => s.reply = Some(reply),
            }
        })))
    }
}

pub(in crate::runner) fn response(answer: &serde_json::Value) -> Outcome {
    Outcome::Response(crate::request::Response {
        status: 200,
        headers: Vec::new(),
        body: answer.to_string().into_bytes(),
    })
}
