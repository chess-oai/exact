//! Work that outlives its answer (LLP 1146 D2). A request with effects
//! ([`crate::Request::has_effects`]) that the runner lets go runs to its
//! end, as a browser lets a fetch finish: cancelling it would not undo what
//! its server did. The source keeps it ([`DataSource::keep_sent`]), the host
//! goes on running it (`holds`), and its reply reaches the let-go answer's
//! continuation in a module turn: outside every answer and every commit's
//! checkpoint, inside `fulfill`, so what the turn writes to the store stands,
//! and the commit after it reaches the host as any reply's does, presented
//! and persisted.
use super::provenance::Cause;
use super::{
    CommitReceipt, DataSource, InFlight, PendingReq, Reporter, Runner, RunnerError, Target,
};
use crate::request::{Outcome, RequestClass, RequestOut};
use crate::store::StoreCheckpoint;
use std::collections::BTreeMap;

/// What the journal and `state.pending` call a kept request.
pub(super) const NAME: &str = "module work";

#[derive(Clone)]
struct Authority {
    completion: Option<super::CompletionReply>,
    module: Option<super::ModuleInstance>,
    /// The cause its continuations run under (LLP 1133.023 D7a).
    cause: Cause,
}

#[derive(Default)]
pub(super) struct ModuleWork {
    /// Kept requests in flight: the runner's ticket, the source's token.
    tickets: BTreeMap<u64, (u64, Authority)>,
    /// Their module fetch tickets, so the app's abort still names one
    /// (`Runner::match_aborts`) for as long as it runs, with no cap.
    pub(super) fetches: BTreeMap<u64, u64>,
    /// Requests with effects the commit being made let go, offered to the
    /// source when it ends.
    letting: Vec<(PendingReq, Authority)>,
    /// The store as a reply's turn whose writes stand left it (`reply.rs`),
    /// and the revision from which those writes ask failed readers again: a
    /// refused commit goes back to here, not to before the reply.
    pub(super) standing: Option<(StoreCheckpoint, u64)>,
    /// The writes past an answer's first `await` that the commit being made
    /// holds after `standing`: a refused commit makes them again
    /// (`Store::continue_answer`).
    pub(super) continued: Vec<Continued>,
    /// The resource whose reply's turn read the store in the commit being
    /// made, and which secrets it read: a refusal keeps that read, as it
    /// keeps the reply's failure.
    pub(super) reply_reader: Option<(usize, crate::StoreReadSet)>,
    /// A refused commit's kept writes moved the store: the next settlement
    /// asks their readers, and is owed at once
    /// ([`Runner::keep_refused_writes`]).
    pub(super) readers_owed: bool,
    /// Kept tickets the host refused at admission, settled as failures, and
    /// whether each was ordered.
    refused: Vec<(u64, String, bool)>,
}

/// A write past an answer's first `await` in the commit being made.
pub(super) struct Continued {
    /// Whose answer made it: its own write does not ask it again.
    pub(super) writer: Target,
    pub(super) write: crate::StoreWrite,
    /// Its answer read, past that `await`, what the commit wrote before it
    /// (`Store::take_read_uncommitted`).
    pub(super) read_uncommitted: bool,
}

impl ModuleWork {
    pub(super) fn completion(
        &mut self,
        ticket: u64,
    ) -> Option<&mut Option<super::CompletionReply>> {
        Some(&mut self.tickets.get_mut(&ticket)?.1.completion)
    }
}

impl<D: DataSource> Runner<D> {
    pub(super) fn failed_module_work(&self) -> Vec<(u64, String)> {
        self.module_work
            .tickets
            .iter()
            .filter_map(|(ticket, (_, authority))| {
                Some((*ticket, authority.module.as_ref()?.failure()?.to_owned()))
            })
            .collect()
    }

    pub(super) fn drop_module_work(&mut self, ticket: u64) {
        self.module_work.tickets.remove(&ticket);
        self.module_work.fetches.retain(|_, t| *t != ticket);
        self.module_work.refused.retain(|(t, ..)| *t != ticket);
    }

    /// Whether `ticket` is a kept request's.
    pub(super) fn is_module_work(&self, ticket: u64) -> bool {
        self.module_work.tickets.contains_key(&ticket)
    }

    /// Whether a kept request the host has not refused is in flight.
    pub(super) fn module_work_effects(&self) -> bool {
        let refused = |t: &u64| self.module_work.refused.iter().any(|(r, ..)| r == t);
        (self.module_work.tickets.keys()).any(|t| !refused(t))
    }

    /// Kept requests' tickets in flight, for `pending`, `in_flight` and `clock settle`.
    pub(super) fn module_work_tickets(&self) -> Vec<(String, u64)> {
        (self.module_work.tickets.keys())
            .map(|t| (NAME.to_owned(), *t))
            .collect()
    }

    /// The host refused a kept ticket at admission: it settles as a failure,
    /// in its turn among the other refusals.
    pub(super) fn refuse_module_work(&mut self, ticket: u64, reason: String, ordered: bool) {
        self.module_work.refused.push((ticket, reason, ordered));
    }

    /// A refusal of a kept ticket that may settle now (an ordered one only
    /// when ordered work may), if one is waiting.
    pub(super) fn module_work_refusal(&mut self, allow_ordered: bool) -> Option<(u64, String)> {
        let refused = &mut self.module_work.refused;
        let at = refused
            .iter()
            .position(|(_, _, ordered)| !ordered || allow_ordered)?;
        let (ticket, reason, _) = refused.remove(at);
        Some((ticket, reason))
    }

    /// Whether a refusal of a kept ticket that may settle now is waiting.
    pub(super) fn has_module_work_refusal(&self, allow_ordered: bool) -> bool {
        (self.module_work.refused.iter()).any(|(_, _, ordered)| !ordered || allow_ordered)
    }

    /// Whether an ordered kept ticket's refusal is waiting: it fences ordered work.
    pub(super) fn has_ordered_module_work_refusal(&self) -> bool {
        (self.module_work.refused.iter()).any(|(_, _, ordered)| *ordered)
    }

    /// Request `ticket` runs on as module work, its reply delivered under the
    /// source's `token`: its answer's own timer came due first and resumes
    /// the answer without it (`data_timers.rs`). A module's send in it is
    /// not cancelled: as a browser's `Promise.race`, the loser runs on.
    pub(super) fn keep_running(&mut self, ticket: u64, token: u64, fetch: Option<u64>) {
        let (completion, module) = self
            .pending
            .get(ticket)
            .map_or((None, None), |p| (p.completion.clone(), p.module.clone()));
        if let Some(reply) = &completion {
            reply.retain();
        }
        let authority = Authority {
            completion,
            module,
            cause: self.ticket_cause(ticket),
        };
        self.module_work.tickets.insert(ticket, (token, authority));
        if let Some(fetch) = fetch {
            self.module_work.fetches.insert(fetch, ticket);
        }
        self.keep_send(ticket);
    }

    /// The source's reports (LLP 1175 D3), each sent now as module work: no
    /// answer waits for it, and its reply reaches the listener's continuation
    /// in a module turn. Taken after every call into the source and before an
    /// origin's commit ends, so that `by`'s records are still the runner's.
    pub(super) fn take_reports(&mut self) {
        let reports = self.data.take_reports();
        // A poisoned runner sends nothing more.
        if self.poisoned {
            return;
        }
        for report in reports {
            let cause = self.report_cause(report.by);
            let mut request = report.request;
            request.mutation_ticket = None;
            let ticket = self.next_ticket;
            self.next_ticket += 1;
            request.reach = self.reach_of(cause);
            self.log(super::lines::enqueued(ticket, NAME, &request));
            let authority = Authority {
                completion: None,
                module: request.module.clone(),
                cause,
            };
            self.module_work
                .tickets
                .insert(ticket, (report.token, authority));
            if let Some(fetch) = request.fetch {
                self.module_work.fetches.insert(fetch, ticket);
            }
            self.requests.push(RequestOut {
                completion: None,
                class: RequestClass::Ordered,
                ticket,
                target: NAME.into(),
                request,
                forced: false,
            });
        }
        // An abort the module heard before the report was taken waited for
        // its request; it is named now, so the report is never handed out.
        if !self.heard_aborts.is_empty() {
            self.match_aborts();
        }
    }

    /// A report's cause, from the runner's records, never the module's
    /// word. An answer's is the join of its requests in flight and the
    /// commit asking it now; a tool's handler's, the join of its own and the
    /// commit's (LLP 1133.023 D7a). With no
    /// answer running, a report gets what any data-code call gets
    /// ([`Self::data_cause`]), as a fresh invocation's.
    fn report_cause(&mut self, by: Reporter) -> Cause {
        match by {
            Reporter::Answer(target) => (self.pending.iter())
                .filter(|p| p.target == target && !p.unsent())
                .map(|p| self.ticket_cause(p.ticket))
                .fold(self.cause_for(target), |a, b| self.join_causes(a, b)),
            Reporter::Tool => {
                let now = self.cause();
                self.tool_cause()
                    .map_or(now, |tool| self.join_causes(now, tool))
            }
            Reporter::None => {
                let id = self.next_invocation();
                self.data_cause().fresh(id)
            }
        }
        // A package's report is its own event: no lineage (LLP 1123 D6).
        .untraced()
    }

    /// Request `p` is let go by the commit being made: one with effects is
    /// offered to its source when the commit ends.
    pub(super) fn let_go_request(&mut self, p: PendingReq) {
        // An upload let go before its reply is cut off; one the host refused
        // never reached the network and is not marked as asked; of any other
        // the host says after the commit whether it had started (LLP 1016.000 D10).
        if p.upload && p.sent {
            let end = super::UploadEnd::Failed(super::uploads::interrupted());
            self.upload_over(p.ticket, true, end);
        } else if p.upload && (p.refusal.is_some() || p.refused) {
            self.uploads.unmark(p.ticket);
        } else if p.upload {
            self.upload_let_go(p.ticket);
        }
        if p.admitted_effects() && !self.poisoned {
            let authority = Authority {
                completion: p.completion.clone(),
                module: p.module.clone(),
                cause: self.ticket_cause(p.ticket),
            };
            self.module_work.letting.push((p, authority));
        }
    }

    /// How many let-go requests with effects the commit being made collected.
    pub(super) fn letting_len(&self) -> usize {
        self.module_work.letting.len()
    }

    /// A refused commit put the requests it let go back in flight; those
    /// collected before its checkpoint are still let go.
    pub(super) fn letting_restored(&mut self, len: usize) {
        self.module_work.letting.truncate(len);
    }

    /// Put the store back for a refused commit: to where a reply's turn
    /// whose writes stand left it, when one ran, journaling what so stands.
    /// When it kept any write, the revision from which they ask failed
    /// readers again.
    pub(super) fn restore_store_refused(&mut self, c: StoreCheckpoint) -> Option<u64> {
        let since = c.writes;
        match self.module_work.standing.take() {
            Some((standing, asks_from)) => {
                let kept = standing.writes > since;
                self.store.restore(standing);
                self.log_store_writes(since);
                kept.then_some(asks_from)
            }
            None => {
                self.store.restore(c);
                None
            }
        }
    }

    /// After a refused commit has put the store back and its `refresh_next`
    /// with it: what a reply's turn whose writes stand left (`kept`, the
    /// revision they ask from), and what it then makes again
    /// ([`Self::rewrite_continued`]), ask the failed readers of their names
    /// again. When they moved the store from where the commit found it
    /// (`refused_from`), the readers they made stale, live or failed, are
    /// owed a settlement at once ([`Self::readers_owed_due`]), as a browser
    /// commits after a write it makes outside every commit.
    pub(super) fn keep_refused_writes(&mut self, kept: Option<u64>, refused_from: u64) {
        if let Some(since) = kept {
            self.ask_failed_readers(None, since);
        }
        self.rewrite_continued();
        self.module_work.readers_owed |= self.store.revision() != refused_from;
    }

    /// When the settlement [`Self::keep_refused_writes`] owes is due: at once.
    pub(super) fn readers_owed_due(&self) -> Option<f64> {
        self.module_work.readers_owed.then_some(self.now_ms)
    }

    /// What settlement asks again as it starts (`refresh_next`). It asks
    /// every store reader now out of date too, so it makes the settlement
    /// [`Self::keep_refused_writes`] owes; a refused commit puts the debt
    /// back with the rest.
    pub(super) fn take_refresh_next(&mut self) -> Vec<usize> {
        self.module_work.readers_owed = false;
        std::mem::take(&mut self.refresh_next)
    }

    /// Make the commit [`Self::keep_refused_writes`] owes, if no settlement
    /// has since. One refused in turn leaves the readers to the next
    /// settlement, so the owed commits end.
    pub(super) fn ask_owed_readers(&mut self) -> Option<Result<CommitReceipt, RunnerError>> {
        if !self.module_work.readers_owed {
            return None;
        }
        let result = self.commit_again(Vec::new(), "store readers a kept write made stale");
        self.module_work.readers_owed = false;
        Some(result)
    }

    /// Hold the writes from the `at`th, which `writer`'s answer made past its
    /// first `await` in the commit being made, for a refusal to make again.
    pub(super) fn hold_continued(&mut self, writer: Target, at: usize) {
        let read_uncommitted = self.store.take_read_uncommitted();
        self.hold_continued_with(writer, at, read_uncommitted);
    }

    pub(super) fn hold_continued_with(
        &mut self,
        writer: Target,
        at: usize,
        read_uncommitted: bool,
    ) {
        let held = self.store.writes()[at..].iter().map(|write| Continued {
            writer,
            write: write.clone(),
            read_uncommitted,
        });
        self.module_work.continued.extend(held);
    }

    /// After a refused commit has put the store back, make again, in order,
    /// the writes past an answer's first `await` that it held, journaling
    /// them: a browser makes them outside every commit. Each asks the failed
    /// readers of its name again, but the answer that made it, whose own
    /// write does not ask it again (LLP 1146 §2.3). A write from what its
    /// answer read there of the commit's own writes is lost with the commit,
    /// since a browser would have read what the refusal put back.
    pub(super) fn rewrite_continued(&mut self) {
        let since = self.store.writes().len();
        for c in std::mem::take(&mut self.module_work.continued) {
            let revision = self.store.revision();
            // The grants that let it be made let it be made again; only a
            // presence name's occupancy, put back with the commit, can differ.
            let made = match c.read_uncommitted {
                true => Err("its answer read what the commit wrote".to_string()),
                false => (self.store.rewrite(&c.write))
                    .map_err(|e| crate::DataError::from(e).to_string()),
            };
            if let Err(why) = made {
                self.log(super::lines::store_write_lost(&c.write.name, &why));
                continue;
            }
            if self.store.revision() != revision {
                self.ask_failed_readers(Some(c.writer), revision);
            }
            // A re-ask whose write stands ends its streak (`overrun.rs`).
            if matches!(self.overrun.reasking, Some((i, ..)) if c.writer == Target::Resource(i)) {
                self.overrun.wrote = true;
            }
        }
        self.log_store_writes(since);
    }

    /// A reply's turn wrote the store, as a browser's continuation writes it
    /// outside every commit: each store reader that failed, but `except`, is
    /// asked again (LLP 1146 §2.3). A write an action makes in a commit
    /// leaves a failure standing until its arguments change or `refresh`.
    pub(super) fn ask_failed_readers(&mut self, except: Option<Target>, since_rev: u64) {
        for i in 0..self.resources.len() {
            // (an upload's failure is never asked again at its arguments: D10)
            let failed = self.store_stale(i, since_rev)
                && self.resources[i].failed_args.is_some()
                && !self.upload_failed(i);
            if failed && except != Some(Target::Resource(i)) {
                self.force_refresh(i);
            }
        }
    }

    /// At the end of every commit, after `forgotten`: the source keeps the
    /// let-go requests with effects it owns, and the host cancels the rest,
    /// as it cancels any request let go. A poisoned runner keeps nothing.
    pub(super) fn keep_sent(&mut self, refused: bool) {
        let mut letting = std::mem::take(&mut self.module_work.letting);
        if self.poisoned {
            letting.clear();
        }
        let in_flight: Vec<InFlight<'_>> = letting.iter().map(|(p, _)| p.source_flight()).collect();
        let kept = self.data.keep_sent(&self.store, &in_flight, refused);
        for ((p, authority), token) in letting.iter().zip(kept) {
            if let Some(token) = token {
                if let Some(reply) = &authority.completion {
                    reply.retain();
                }
                self.module_work
                    .tickets
                    .insert(p.ticket, (token, authority.clone()));
                if let Some(fetch) = p.fetch {
                    self.module_work.fetches.insert(fetch, p.ticket);
                }
                let name = self.target_name(p.target);
                self.log(format!(
                    "keep request {} ({name}): it may have changed its server, so it runs to its end",
                    p.ticket
                ));
            }
        }
    }

    /// A kept request came back (a refusal included): the let-go answer's
    /// continuation takes it in a module turn, then a commit of its own.
    pub(super) fn module_work_landed(
        &mut self,
        ticket: u64,
        outcome: Outcome,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let Some((token, authority)) = self.module_work.tickets.remove(&ticket) else {
            return Ok(None);
        };
        self.module_work.fetches.retain(|_, t| *t != ticket);
        self.as_cause(authority.cause, |r| {
            r.sync_store_clock();
            let (revision, writes) = (r.store.revision(), r.store.writes().len());
            r.log(format!("{NAME} {ticket}: {}", outcome.summary()));
            match r.data.module_delivery(&mut r.store, token, outcome) {
                Ok(Some(mut request))
                    if request.continuation.is_some()
                        && request.storage.is_none()
                        && request.surface.is_none()
                        && request.url.is_empty() =>
                {
                    let next = r.next_ticket;
                    r.next_ticket += 1;
                    request.reach = r.reach_of(authority.cause);
                    let mut next_authority = authority.clone();
                    next_authority.completion = None;
                    r.module_work.tickets.insert(next, (token, next_authority));
                    r.requests.push(RequestOut {
                        completion: None,
                        class: crate::RequestClass::Ordered,
                        ticket: next,
                        target: NAME.into(),
                        request,
                        forced: false,
                    });
                }
                Ok(Some(_)) => r.log(format!(
                    "{NAME} failed: delivery must yield a local continuation"
                )),
                Ok(None) => {}
                Err(e) => r.log(format!("{NAME} failed: {e}")),
            }
            r.take_data_logs();
            // Its writes are in the store before the commit's checkpoint, which journals only those after
            r.log_store_writes(writes);
            r.module_commit(revision).map(Some)
        })
    }

    /// Whether resource `i` is a store reader in flight that module work
    /// wrote under: it is asked again once its reply lands, and until then,
    /// while no other write follows, its answer in flight stands. A watched
    /// topic's reader waits for its reply too, but another write asks it
    /// again at once.
    pub(super) fn asks_again_after_reply(&self, i: usize) -> bool {
        self.pending.for_target(Target::Resource(i)).any(|p| {
            #[cfg(test)]
            super::each::count_asks_again_scan();
            p.module_again.is_some_and(|rev| !self.store_stale(i, rev))
        })
    }

    /// The commit after a module turn. When the turn wrote to the store, its
    /// readers of changed secrets are asked again: those not in flight now,
    /// those in flight once their reply lands, so a reader that awaits the
    /// kept request's work is not replaced while that work finishes. A stream,
    /// a long poll or a held request may never land, so its reader is asked
    /// again now. A turn that wrote nothing asks nothing again. Its refusal
    /// leaves the turn's writes standing: they were in the store before its
    /// checkpoint.
    fn module_commit(&mut self, since_rev: u64) -> Result<CommitReceipt, RunnerError> {
        let mut now = Vec::new();
        // A turn with no lineage asks its readers again with none (LLP 1123 D6).
        let untraced = !self.cause().independent();
        if self.store.revision() != since_rev {
            let revision = self.store.revision();
            // An upload is asked once for its arguments (LLP 1016.000 D10).
            let readers: Vec<usize> = (self.stale_store_readers(Some(since_rev)).into_iter())
                .filter(|i| !self.upload_stands(*i))
                .collect();
            for i in readers {
                let mut again = Vec::new();
                self.pending.for_target_mut(Target::Resource(i), |p| {
                    if p.stream.is_none() && !p.long_poll && !p.held {
                        p.ask_again.refresh = true;
                        p.ask_again.untraced |= untraced;
                        p.module_again = Some(revision);
                        again.push(p.ticket);
                    }
                });
                if again.is_empty() {
                    now.push(i);
                } else {
                    self.mark_member_dirty(i);
                }
                // Its next ask reads what this work wrote (LLP 1133.023 D7a).
                for ticket in again {
                    self.note_kept(Target::Resource(i), ticket);
                }
            }
        }
        self.commit_again(now, NAME)
    }
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod report_tests;
