//! Coalesced reply batching for keyed resource families (#3126).
//!
//! Consecutive ready answers for keyed resource family members share one
//! settlement, tree update, and kernel batch per wake (bounded at
//! [`BATCH_LIMIT`]) while preserving per-reply semantics for plain resources,
//! mutations, streams, and non-clean turns (LLP 1162 D3). A settlement or
//! kernel refusal rolls back the batch and replays each staged entry singly
//! from its already-parsed value, never invoking [`DataSource::parse`] twice.

use super::commit::Checkpoint;
use super::reply::{reply_summary, DeferredStoreWrites, ParsedTurn, ReadRecord};
use super::*;

/// Maximum keyed-family replies coalesced into one runner transaction.
const BATCH_LIMIT: usize = 32;

/// One ready host reply passed into [`Runner::fulfill_batch`].
pub type ReadyReply = (u64, Outcome, Option<crate::CompletionTiming>);

/// The commits and terminal error produced by one [`Runner::fulfill_batch`] call.
#[derive(Default)]
pub struct BatchOutcome {
    /// Commits that stood during this batch, in arrival order.
    pub receipts: Vec<CommitReceipt>,
    /// Tickets whose reply stood in one of [`Self::receipts`].
    pub committed_tickets: Vec<u64>,
    /// The first error that ended fulfillment; prior receipts stand.
    pub error: Option<RunnerError>,
}

/// A reply held across turns when a batch rollback or host yield stops a pump
/// after the reply was already pulled or parsed.
pub(super) enum DeferredReply {
    Raw(ReadyReply),
    Staged(StagedEntry),
    Parsed(Box<DeferredParsed>),
}

pub(super) struct StagedEntry {
    ticket: u64,
    target_idx: usize,
    family_idx: usize,
    value: Value,
    summary: String,
    name: String,
    reads: Option<ReadRecord>,
    topics: Vec<String>,
    was_pending: bool,
}

pub(super) struct DeferredParsed {
    ticket: u64,
    summary: String,
    handles: Option<(String, Vec<String>)>,
    parsed: ParsedTurn,
}

struct OpenBatch {
    checkpoint: Checkpoint,
    cause: provenance::Cause,
    launch: bool,
    was_poisoned: bool,
    prev_arrived: bool,
    clean_dirty_start: bool,
    entries: Vec<StagedEntry>,
}

struct BatchCandidate {
    target_idx: usize,
    family_idx: usize,
    cause: provenance::Cause,
    launch: bool,
}

impl<D: DataSource> Runner<D> {
    /// Whether replies deferred by an earlier batch yield or rollback wait for
    /// the next [`Runner::fulfill_batch`] turn.
    pub fn has_deferred_replies(&self) -> bool {
        !self.deferred_replies.is_empty()
    }

    /// Fulfill ready replies from `next` in arrival order, coalescing
    /// consecutive batch-clean keyed resource family answers into one commit
    /// (up to 32 per batch) and stopping when `stop(self)` becomes true or an
    /// error ends fulfillment.
    pub fn fulfill_batch(
        &mut self,
        mut next: impl FnMut(&mut Self) -> Option<ReadyReply>,
        mut stop: impl FnMut(&Self) -> bool,
    ) -> BatchOutcome {
        let mut out = BatchOutcome::default();
        let mut open: Option<OpenBatch> = None;
        let answering = std::mem::replace(&mut self.churn.answering, true);

        loop {
            if out.error.is_some() || stop(self) {
                break;
            }
            if let Some(deferred) = self.deferred_replies.pop_front() {
                self.step_deferred(deferred, &mut open, &mut out, &mut stop);
                continue;
            }
            let Some((ticket, outcome, timing)) = next(self) else {
                break;
            };
            self.step_incoming((ticket, outcome, timing), &mut open, &mut out, &mut stop);
        }

        if let Some(batch) = open.take() {
            self.flush_batch(batch, &mut out, &mut stop);
        }
        self.churn.answering = answering;
        out
    }

    fn step_deferred(
        &mut self,
        deferred: DeferredReply,
        open: &mut Option<OpenBatch>,
        out: &mut BatchOutcome,
        stop: &mut impl FnMut(&Self) -> bool,
    ) {
        match deferred {
            DeferredReply::Raw(reply) => self.step_incoming(reply, open, out, stop),
            DeferredReply::Staged(entry) => {
                if let Some(batch) = open.take() {
                    if !self.flush_batch(batch, out, stop) {
                        self.deferred_replies
                            .push_front(DeferredReply::Staged(entry));
                        return;
                    }
                }
                self.land_staged_single(entry, out);
            }
            DeferredReply::Parsed(parsed) => {
                if let Some(batch) = open.take() {
                    if !self.flush_batch(batch, out, stop) {
                        self.deferred_replies
                            .push_front(DeferredReply::Parsed(parsed));
                        return;
                    }
                }
                self.land_preparsed_single(*parsed, out);
            }
        }
    }

    fn step_incoming(
        &mut self,
        (ticket, outcome, timing): ReadyReply,
        open: &mut Option<OpenBatch>,
        out: &mut BatchOutcome,
        stop: &mut impl FnMut(&Self) -> bool,
    ) {
        let (outcome, timing) = match self.park_fixture_reply(ticket, outcome, timing) {
            Some(reply) => reply,
            None => return,
        };
        if let Some(binding) = self.request_completion(ticket) {
            let _ = binding.delivery();
        }
        self.hear_aborted();
        let Some(cand) = self.batch_candidate(ticket, &outcome) else {
            if let Some(batch) = open.take() {
                if !self.flush_batch(batch, out, stop) {
                    self.deferred_replies
                        .push_front(DeferredReply::Raw((ticket, outcome, timing)));
                    return;
                }
            }
            self.deliver_single_reply(ticket, outcome, timing, out);
            return;
        };

        let same_batch = open.as_ref().is_some_and(|b| {
            b.cause == cand.cause
                && b.launch == cand.launch
                && b.entries.len() < BATCH_LIMIT
                && b.entries.iter().all(|e| e.target_idx != cand.target_idx)
        });
        if open.is_some() && !same_batch {
            let batch = open.take().expect("checked");
            if !self.flush_batch(batch, out, stop) {
                self.deferred_replies
                    .push_front(DeferredReply::Raw((ticket, outcome, timing)));
                return;
            }
        }

        // Check landed handles before staging; handles take the single-reply path.
        let handles = self.landed_handles(ticket);
        if handles.is_some() {
            if let Some(batch) = open.take() {
                if !self.flush_batch(batch, out, stop) {
                    // `landed_handles` already removed these handles from the arrived queue;
                    // dispose of them rather than leaking when this turn stops before landing.
                    if let Some(h) = handles {
                        self.dispose(h, "deferred reply stopped before commit");
                    }
                    self.deferred_replies
                        .push_front(DeferredReply::Raw((ticket, outcome, timing)));
                    return;
                }
            }
            let summary = reply_summary(&outcome, timing);
            self.retired_fetches.retain(|r| r.1 != ticket);
            self.remove_held_fetch(ticket);
            self.landed_send(ticket);
            self.cancel_stream_fixture(ticket);
            let res = self.arrived(|r| {
                r.land_reply(ticket, &summary, handles, |r, p| {
                    r.fulfill_inner(p, outcome)
                })
            });
            record_single_result(ticket, res, out);
            return;
        }

        let summary = reply_summary(&outcome, timing);
        let target_idx = cand.target_idx;
        let ty = self.resource_row(target_idx).ty;
        let name = self.target_name(Target::Resource(target_idx));

        let started_here = open.is_none();
        if started_here {
            let prev_arrived = self.begin_arrived();
            let was_poisoned = self.poisoned;
            let clean_dirty_start = self.dirty_members.is_empty();
            let checkpoint = self.checkpoint();
            self.overrun.replied = false;
            self.overrun.launch = cand.launch;
            *open = Some(OpenBatch {
                checkpoint,
                cause: cand.cause,
                launch: cand.launch,
                was_poisoned,
                prev_arrived,
                clean_dirty_start,
                entries: Vec::new(),
            });
        }

        let store_sp = self.store.savepoint();
        let p_ref = self
            .pending
            .get(ticket)
            .expect("candidate pending ticket")
            .clone();
        let mut parsed = self.parse_reply_turn(&p_ref, outcome, false, ty);
        let wrote_store = self.store.revision() != parsed.revision_before
            || self.store.writes().len() != parsed.writes_before;
        let clean_value = matches!(
            (&parsed.worker, &parsed.parsed),
            (Ok(()), Ok(Some(Answer::Now(v))))
                if !wrote_store && parsed.answer_sockets.is_empty() && self.conforms(v, ty)
        );

        if clean_value {
            let Ok(Some(Answer::Now(value))) = parsed.parsed else {
                unreachable!("checked clean_value");
            };
            self.retired_fetches.retain(|r| r.1 != ticket);
            self.remove_held_fetch(ticket);
            self.landed_send(ticket);
            self.cancel_stream_fixture(ticket);
            let p = self.pending.remove_ticket(ticket).expect("pending ticket");
            let was_pending = self.stage_clean_member(
                target_idx,
                p,
                value.clone(),
                parsed.reads.as_ref(),
                &parsed.topics,
            );
            let batch = open.as_mut().expect("open batch");
            batch.entries.push(StagedEntry {
                ticket,
                target_idx,
                family_idx: cand.family_idx,
                value,
                summary,
                name,
                reads: parsed.reads,
                topics: parsed.topics,
                was_pending,
            });
            if batch.entries.len() >= BATCH_LIMIT {
                let batch = open.take().expect("open batch");
                self.flush_batch(batch, out, stop);
            }
            return;
        }

        // Non-clean turn (error, shape mismatch, Answer::Later, store write,
        // worker conflict, or staged sockets): isolate from any prior staged
        // replies without calling DataSource::parse a second time.
        if started_here {
            // No prior entries in `open`: finish this reply inside the already-open
            // checkpoint so its store writes stay in place.
            let batch = open.take().expect("open batch");
            self.retired_fetches.retain(|r| r.1 != ticket);
            self.remove_held_fetch(ticket);
            self.landed_send(ticket);
            self.cancel_stream_fixture(ticket);
            let res = self.finish_in_open_checkpoint(
                batch.checkpoint,
                batch.was_poisoned,
                batch.cause,
                ticket,
                &summary,
                None,
                parsed,
            );
            self.end_arrived(batch.prev_arrived);
            record_single_result(ticket, res, out);
            return;
        }

        // Prior entries `0..k` are staged in `open`: detach any store writes made
        // by reply `k`, flush `0..k` cleanly first, then land reply `k` singly.
        if wrote_store {
            let writes = self.store.writes()[parsed.writes_before..].to_vec();
            let continued_rel_at = parsed.continued.map(|(_, at)| at - parsed.writes_before);
            self.store.restore(store_sp);
            parsed.deferred_writes = Some(DeferredStoreWrites {
                writes,
                continued_rel_at,
            });
        } else {
            parsed.detached_clean = true;
        }
        let preparsed = DeferredParsed {
            ticket,
            summary,
            handles: None,
            parsed,
        };
        let batch = open.take().expect("open batch");
        if !self.flush_batch(batch, out, stop) {
            self.deferred_replies
                .push_front(DeferredReply::Parsed(Box::new(preparsed)));
            return;
        }
        self.land_preparsed_single(preparsed, out);
    }

    fn batch_candidate(&self, ticket: u64, outcome: &Outcome) -> Option<BatchCandidate> {
        if self.poisoned
            || self.is_superseded(ticket)
            || self.failed_tickets.contains_key(&ticket)
            || self.is_background(ticket)
            || self.is_tool(ticket)
            || self.is_module_work(ticket)
            || self.is_mapper_turn(ticket)
            || !matches!(outcome, Outcome::Response(_) | Outcome::Storage(_))
        {
            return None;
        }
        let p = self.pending.get(ticket)?;
        if p.kept.is_some()
            || p.stream.is_some()
            || p.long_poll
            || p.upload
            || p.reask_at.is_some()
            || p.held
            || p.effects
            || p.keepable
                .as_ref()
                .and_then(|r| self.module_topic(&r.body))
                .is_some()
            || p.ask_again.refresh
            || p.ask_again.context
            || self.should_keep(p)
            || Self::activity_send(&p.source)
            || self.plan.module_named(&p.source).is_some()
        {
            return None;
        }
        let Target::Resource(i) = p.target else {
            return None;
        };
        let member = self.member(i).filter(|m| !m.gone)?;
        if self.resources[i].stale
            || self
                .pending
                .for_target(p.target)
                .any(|q| q.ticket != p.ticket)
        {
            return None;
        }
        Some(BatchCandidate {
            target_idx: i,
            family_idx: member.family,
            cause: self.ticket_cause(ticket),
            launch: p.launch,
        })
    }

    /// Stage one clean keyed-family member answer inside an open batch without
    /// scanning the family's rows for `pending` on every entry.
    fn stage_clean_member(
        &mut self,
        i: usize,
        p: PendingReq,
        value: Value,
        reads: Option<&ReadRecord>,
        topics: &[String],
    ) -> bool {
        let was_pending = self.resources[i].pending;
        let now_pending = self.resources[i].awaiting
            || self
                .pending
                .for_target(Target::Resource(i))
                .any(PendingReq::in_flight);
        self.resources[i].pending = now_pending;
        if let Some(rec) = reads {
            self.apply_read_record(i, rec, false);
        }
        for topic in topics {
            if !self.resources[i].watching.contains(topic) {
                self.resources[i].watching.push(topic.clone());
            }
        }
        self.mark_member_dirty(i);
        let shown = self.resources[i].state.take();
        self.revalidated(i, shown.as_ref(), &value);
        self.resources[i].stale = false;
        self.resources[i].failed_args = None;
        self.resources[i].fact_reader = self.resources[i].ask_fact_reader;
        self.resources[i].replay_unsafe = p.is_replay_unsafe();
        let args = p.asked_args.unwrap_or(p.args);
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
        was_pending && !now_pending
    }

    /// Reconcile `self.resources[family].pending` once for all families touched
    /// by `batch` in O(batch.entries.len()) when `settled` matches, falling back
    /// to a scan only if pre-batch dirty members were already present.
    fn sync_batch_family_pending(&mut self, batch: &OpenBatch) {
        let mut counts: Vec<(usize, usize, bool)> = Vec::new();
        for entry in &batch.entries {
            if !entry.was_pending {
                continue;
            }
            let in_settled = batch.clean_dirty_start
                && self.settled.as_ref().is_some_and(|s| {
                    s.pending_res().get(entry.target_idx) == Some(&true)
                        && s.families
                            .get(entry.family_idx)
                            .and_then(Option::as_ref)
                            .is_some_and(|sf| sf.positions.contains_key(&entry.target_idx))
                });
            if let Some(slot) = counts.iter_mut().find(|(fam, ..)| *fam == entry.family_idx) {
                slot.1 += 1;
                slot.2 &= in_settled;
            } else {
                counts.push((entry.family_idx, 1, in_settled));
            }
        }
        let declared = self.plan.resources.len();
        for (family, cleared, exact) in counts {
            self.resources[family].pending = if exact {
                self.settled.as_ref().expect("checked").families[family]
                    .as_ref()
                    .expect("checked")
                    .pending_count
                    > cleared
            } else {
                (declared..self.resources.len()).any(|m| {
                    #[cfg(test)]
                    super::each::count_publish_visit();
                    self.resources[m].pending
                        && self
                            .member(m)
                            .is_some_and(|x| x.family == family && !x.gone)
                })
            };
        }
    }

    /// Commit an open batch. Returns `true` if fulfillment may continue with
    /// subsequent replies, or `false` if an error or `stop(self)` ended the pump.
    fn flush_batch(
        &mut self,
        batch: OpenBatch,
        out: &mut BatchOutcome,
        stop: &mut impl FnMut(&Self) -> bool,
    ) -> bool {
        debug_assert!(!batch.entries.is_empty());
        self.sync_batch_family_pending(&batch);
        let result = self.as_cause(batch.cause, |r| r.settle_landed());
        self.conclude(batch.checkpoint, &result, batch.was_poisoned);
        self.end_arrived(batch.prev_arrived);

        match result {
            Ok(receipt) => {
                self.as_cause(batch.cause, |r| r.arm_then(true));
                self.arm_next(true);
                let what = if batch.entries.len() == 1 {
                    let e = &batch.entries[0];
                    super::lines::fulfilling(e.ticket, &e.name, &e.summary)
                } else {
                    let first = &batch.entries[0];
                    let last = batch.entries.last().expect("non-empty");
                    super::lines::fulfilling_batch(
                        batch.entries.len(),
                        first.ticket,
                        last.ticket,
                        &first.name,
                    )
                };
                self.log_outcome(&what, &Ok(receipt.clone()), batch.was_poisoned);
                for entry in &batch.entries {
                    out.committed_tickets.push(entry.ticket);
                }
                out.receipts.push(receipt);
                !stop(self)
            }
            Err(e) if batch.entries.len() == 1 || self.poisoned => {
                self.as_cause(batch.cause, |r| r.arm_then(false));
                self.arm_next(false);
                let first = &batch.entries[0];
                let what = if batch.entries.len() == 1 {
                    super::lines::fulfilling(first.ticket, &first.name, &first.summary)
                } else {
                    let last = batch.entries.last().expect("non-empty");
                    super::lines::fulfilling_batch(
                        batch.entries.len(),
                        first.ticket,
                        last.ticket,
                        &first.name,
                    )
                };
                let err_res: Result<CommitReceipt, RunnerError> = Err(e);
                self.log_outcome(&what, &err_res, batch.was_poisoned);
                let Err(e) = err_res else { unreachable!() };
                if batch.entries.len() == 1 {
                    if let Some(rec) = &first.reads {
                        if rec.reads > 0 {
                            self.resources[first.target_idx].store_reader = true;
                            self.resources[first.target_idx]
                                .secret_reads
                                .merge(&rec.secrets);
                        }
                    }
                    let target = Target::Resource(first.target_idx);
                    if self.holds(first.ticket) {
                        if self.hold_overrun_reply(first.ticket, target, &e) {
                            return !stop(self);
                        }
                        let released = self.release_failed_as_asked(
                            first.ticket,
                            target,
                            crate::failure::Failure::of(&e),
                        );
                        record_single_result(first.ticket, released, out);
                        return out.error.is_none() && !stop(self);
                    }
                }
                out.error = Some(e);
                false
            }
            Err(_) => {
                // Multi-entry batch refused without poisoning: `conclude` rolled
                // back the whole batch. Replay staged entries one by one using
                // their already-parsed values so healthy siblings stand and only
                // the offending reply is isolated.
                let mut iter = batch.entries.into_iter();
                while let Some(entry) = iter.next() {
                    self.land_staged_single(entry, out);
                    if out.error.is_some() || stop(self) {
                        for rest in iter.rev() {
                            self.deferred_replies
                                .push_front(DeferredReply::Staged(rest));
                        }
                        return false;
                    }
                }
                true
            }
        }
    }

    fn land_staged_single(&mut self, entry: StagedEntry, out: &mut BatchOutcome) {
        if self.is_superseded(entry.ticket)
            || self
                .pending
                .get(entry.ticket)
                .is_none_or(|p| p.kept.is_some())
        {
            self.log(super::lines::dropped(entry.ticket, &entry.summary));
            return;
        }
        let target = Target::Resource(entry.target_idx);
        let res = self.arrived(|r| {
            r.retired_fetches.retain(|x| x.1 != entry.ticket);
            r.remove_held_fetch(entry.ticket);
            r.landed_send(entry.ticket);
            r.cancel_stream_fixture(entry.ticket);
            r.overrun.replied = false;
            debug_assert!(r.kept_landing.is_none());
            let was_poisoned = r.poisoned;
            let checkpoint = r.checkpoint();
            let p = r
                .pending
                .remove_ticket(entry.ticket)
                .expect("staged pending ticket");
            r.sync_pending_after_remove(p.target);
            r.overrun.launch = p.launch;
            let what = super::lines::fulfilling(p.ticket, &entry.name, &entry.summary);
            let cause = r.ticket_cause(p.ticket);
            let result = r.as_cause(cause, |r| {
                if r.poisoned {
                    return Err(RunnerError::Poisoned);
                }
                if let Some(rec) = &entry.reads {
                    r.apply_read_record(entry.target_idx, rec, true);
                }
                for topic in &entry.topics {
                    if !r.resources[entry.target_idx].watching.contains(topic) {
                        r.resources[entry.target_idx].watching.push(topic.clone());
                    }
                }
                r.mark_member_dirty(entry.target_idx);
                let shown = r.resources[entry.target_idx].state.take();
                r.revalidated(entry.target_idx, shown.as_ref(), &entry.value);
                r.resources[entry.target_idx].stale = false;
                r.resources[entry.target_idx].failed_args = None;
                r.resources[entry.target_idx].fact_reader =
                    r.resources[entry.target_idx].ask_fact_reader;
                r.resources[entry.target_idx].replay_unsafe = p.is_replay_unsafe();
                let args = p.asked_args.unwrap_or(p.args);
                r.resources[entry.target_idx].state = Some(ResourceState {
                    inspection_generation: p.inspection_generation,
                    args,
                    value: crate::held::Held::new(entry.value),
                    store_revision: r.store.revision(),
                    placeholder: false,
                    kept_seed: false,
                    from_page: false,
                    answered_for: None,
                    asleep: false,
                    slept: false,
                    origin: p.origin,
                });
                r.inspected_success(entry.target_idx, p.inspection_generation);
                r.settle_landed()
            });
            r.conclude(checkpoint, &result, was_poisoned);
            r.as_cause(cause, |r| r.arm_then(result.is_ok()));
            r.arm_next(result.is_ok());
            r.log_outcome(&what, &result, was_poisoned);
            if let Err(e) = &result {
                if r.holds(entry.ticket) {
                    if r.hold_overrun_reply(entry.ticket, target, e) {
                        return Ok(None);
                    }
                    return r.release_failed_as_asked(
                        entry.ticket,
                        target,
                        crate::failure::Failure::of(e),
                    );
                }
            }
            result.map(Some)
        });
        record_single_result(entry.ticket, res, out);
    }

    fn land_preparsed_single(&mut self, preparsed: DeferredParsed, out: &mut BatchOutcome) {
        let DeferredParsed {
            ticket,
            summary,
            handles,
            parsed,
        } = preparsed;
        if self.is_superseded(ticket) || self.pending.get(ticket).is_none_or(|p| p.kept.is_some()) {
            if let Some(handles) = handles {
                self.dispose(handles, "its reply was dropped");
            }
            self.log(super::lines::dropped(ticket, &summary));
            return;
        }
        let res = self.arrived(|r| {
            r.retired_fetches.retain(|x| x.1 != ticket);
            r.remove_held_fetch(ticket);
            r.landed_send(ticket);
            r.cancel_stream_fixture(ticket);
            let was_poisoned = r.poisoned;
            let checkpoint = r.checkpoint();
            let cause = r.ticket_cause(ticket);
            r.finish_in_open_checkpoint(
                checkpoint,
                was_poisoned,
                cause,
                ticket,
                &summary,
                handles,
                parsed,
            )
        });
        record_single_result(ticket, res, out);
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_in_open_checkpoint(
        &mut self,
        checkpoint: Checkpoint,
        was_poisoned: bool,
        cause: provenance::Cause,
        ticket: u64,
        summary: &str,
        handles: Option<(String, Vec<String>)>,
        parsed: ParsedTurn,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        self.overrun.replied = false;
        debug_assert!(self.kept_landing.is_none());
        let p = self.pending.remove_ticket(ticket).expect("pending ticket");
        self.sync_pending_after_remove(p.target);
        if p.held || p.long_poll {
            self.count_held_reply(p.target);
        }
        let name = self.target_name(p.target);
        let what = super::lines::fulfilling(p.ticket, &name, summary);
        let (ticket, target, again) = (p.ticket, p.target, p.ask_again);
        let ty = match target {
            Target::Resource(i) => self.resource_row(i).ty,
            Target::Mutation(m) | Target::Sent(m, _) => self.mutation_row(m).ty,
        };
        let result = self.as_cause(cause, |r| {
            if r.poisoned {
                return Err(RunnerError::Poisoned);
            }
            r.overrun.launch = p.launch;
            r.finish_parsed_turn(p, parsed, name, ty, false, false, 1)
        });
        self.conclude(checkpoint, &result, was_poisoned);
        self.as_cause(cause, |r| r.arm_then(result.is_ok()));
        self.arm_next(result.is_ok());
        self.log_outcome(&what, &result, was_poisoned);
        match (self.kept_landing.take(), handles, &result) {
            (Some(kept), handles, Ok(_)) => self.kept_stands(kept, target, handles),
            (_, Some(handles), Err(_)) => self.dispose(handles, "its commit was refused"),
            _ => {}
        }
        if let Err(e) = &result {
            if self.holds(ticket) {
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

    fn deliver_single_reply(
        &mut self,
        ticket: u64,
        outcome: Outcome,
        timing: Option<crate::CompletionTiming>,
        out: &mut BatchOutcome,
    ) {
        let res = self.deliver_reply(ticket, Completion::Reply { outcome, timing });
        record_single_result(ticket, res, out);
    }
}

fn record_single_result(
    ticket: u64,
    res: Result<Option<CommitReceipt>, RunnerError>,
    out: &mut BatchOutcome,
) {
    match res {
        Ok(Some(receipt)) => {
            out.committed_tickets.push(ticket);
            out.receipts.push(receipt);
        }
        Ok(None) => {}
        Err(e) => out.error = Some(e),
    }
}

#[cfg(test)]
#[path = "each_batch_tests.rs"]
mod tests;
