//! A held source's results (LLP 1103 D5a). While `hold source` holds a
//! source, each of its resources is asked, sent and answered as without the
//! hold; what the ask ends with, a value or a failure, is kept on an ask the
//! runner holds and never sends, and `release source` publishes it through
//! the path a reply lands on. The resource stays pending until then.

use super::super::*;
use crate::failure::Failure;
use crate::held::Held;

/// What a held resource's ask ended with: a shape-checked value (with any
/// staged sampled-source cursor) or a failure, and whether a driver fault
/// failed one of the ask's own requests or `fail source` failed it.
#[derive(Clone)]
#[cfg_attr(test, derive(Debug))]
pub(in crate::runner) enum Kept {
    Value(Held, Option<f64>),
    Failure(Failure, bool),
}

impl<D: DataSource> Runner<D> {
    /// Whether ask `p`'s end is kept: a resource's one-shot ask whose source
    /// is held. A stream's messages and end, and a mutation's reply, are not.
    pub(in crate::runner) fn should_keep(&self, p: &PendingReq) -> bool {
        matches!(p.target, Target::Resource(_))
            && p.stream.is_none()
            && !p.upload
            && self.faults.source_held(&p.source)
    }

    fn push_kept(&mut self, label: &str, mut req: PendingReq, end: Kept) {
        let what = match end {
            Kept::Value(..) => "answer",
            Kept::Failure(..) => "failure",
        };
        self.log(format!(
            "{label}: its {what} is kept while {} is held (ticket {})",
            req.source, req.ticket
        ));
        let target = req.target;
        req.module_again = Some(self.store.revision());
        req.kept = Some(end);
        self.pending.push(req);
        if let Target::Resource(i) = target {
            self.mark_member_dirty(i);
        }
    }

    /// Keeps `end`, the end of ask `p`, which has left `pending` with its
    /// target's other tickets, on a kept ask under a fresh ticket that takes
    /// `p`'s cause, owned by no invocation; returns that ticket. Tickets
    /// order the kept asks as their results became ready. `p` may be an
    /// overrun's re-ask wait, which a spent streak or its invocation's end
    /// fails. The hold counts the result once the commit that keeps it stands.
    pub(in crate::runner) fn keep_end(&mut self, p: PendingReq, end: Kept) -> u64 {
        debug_assert!(self.should_keep(&p) && p.kept.is_none());
        debug_assert!(p.reask_at.is_none() || matches!(end, Kept::Failure(..)));
        debug_assert!(
            p.write.is_none()
                && p.stream_meta.is_none()
                && p.stream_url.is_none()
                && p.asked_args.is_none()
        );
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.restamp_kept(p.ticket, ticket);
        let label = format!("request {} ({})", p.ticket, self.target_name(p.target));
        let replay_unsafe = p.is_replay_unsafe();
        let mut req = PendingReq::new(ticket, p.target, p.source, p.args, p.origin, p.launch);
        (req.inspection_generation, req.ask_again) = (p.inspection_generation, p.ask_again);
        req.replay_unsafe = replay_unsafe;
        self.push_kept(&label, req, end);
        self.sync_pending_flags();
        ticket
    }

    /// Kept ask `kept` of `target` stands, past any rollback: the hold
    /// counts its result, and the handles its reply carried are kept with
    /// it, or disposed of if the commit that kept it let it go.
    pub(in crate::runner) fn kept_stands(
        &mut self,
        kept: u64,
        target: Target,
        handles: Option<(String, Vec<String>)>,
    ) {
        let Target::Resource(i) = target else {
            unreachable!("only a resource's result is kept")
        };
        let source = self.plan.str(self.resource_row(i).source);
        self.faults.count_hold_source_hit(source);
        if let Some(handles) = handles {
            self.kept_handles.push((kept, handles));
            self.dispose_let_go_handles();
            debug_assert!(self.kept_handles.len() <= self.resources.len());
        }
    }

    /// Disposes of the handles kept with each result whose ask is no longer
    /// pending: no reply names a kept ask's ticket, so one let go unpublished
    /// (by a standing commit, poison or the runner's end) is never delivered
    /// (LLP 1133.009 D6).
    pub(in crate::runner) fn dispose_let_go_handles(&mut self) {
        let pending = &self.pending;
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.kept_handles)
            .into_iter()
            .partition(|(t, _)| !pending.contains_ticket(*t));
        self.kept_handles = kept;
        for (_, handles) in gone {
            self.dispose(handles, "its kept result was let go");
        }
    }

    /// A driver fault failed request `ticket`, as the fault table counts a
    /// failure: a failure its ask ends with, in this turn or a later one, is
    /// the test's when a release publishes it (LLP 1146 D4). Marked where the
    /// runner dispatches the request or ends it, since an immediate fixture's
    /// failure is counted on a transport thread that knows no ask.
    pub(in crate::runner) fn fault_failed(&mut self, ticket: u64) {
        if let Some(p) = self.pending.get_mut(ticket) {
            p.faulted = true;
        }
    }

    /// Keeps settlement's at-once results on fresh tickets in answer order (LLP 1103 D5a).
    pub(in crate::runner) fn keep_settled_asks(
        &mut self,
        mut kept: Vec<(usize, usize, Vec<Value>, Kept)>,
    ) {
        kept.sort_by_key(|(order, ..)| *order);
        debug_assert!(kept.windows(2).all(|w| w[0].0 < w[1].0));
        for (_, i, args, end) in kept {
            let source = self.plan.str(self.resource_row(i).source).to_string();
            debug_assert!(
                self.faults.source_held(&source)
                    && !exact_plan::runner_owned_source(&source)
                    && !crate::native_geometry::is_geometry(&source)
            );
            let target = Target::Resource(i);
            if !self.forget_ticket(target) {
                continue;
            }
            let ticket = self.next_ticket;
            self.next_ticket += 1;
            self.note_kept_asked(i, ticket);
            self.finish_activation_wait(i);
            let label = format!("resource {} ({source})", self.target_name(target));
            self.kept_settled.push(source.clone());
            let mut req = PendingReq::new(
                ticket,
                target,
                source,
                args,
                self.writes.tick(),
                self.launch.contains(&i),
            );
            req.inspection_generation = self.inspected_request(i);
            self.push_kept(&label, req, end);
        }
    }

    /// Counts the kept asks settlement created in a standing commit.
    pub(in crate::runner) fn kept_settled_stood(&mut self) {
        for source in std::mem::take(&mut self.kept_settled) {
            self.faults.count_hold_source_hit(&source);
        }
    }

    /// Refuses a held at-once ask that cannot stay pending (`else` row, no stand-in).
    pub(in crate::runner) fn refuse_held_at_once(&self, i: usize) -> Result<(), RunnerError> {
        let source = self.plan.str(self.resource_row(i).source);
        if !self.faults.source_held(source) {
            return Ok(());
        }
        Err(RunnerError::HeldAtOnce {
            source: source.to_string(),
            resource: self.target_name(Target::Resource(i)),
        })
    }

    /// `release source <source>` (LLP 1103 D5a): removes the hold, then
    /// publishes each result kept under it that is still its resource's, in
    /// the order the results became ready, each as its own commit under its
    /// ask's cause. A refused publication fails its resource, as a refused
    /// reply does, and the rest are still published; one that poisons the
    /// runner ends the release, and the rest go with every pending ask.
    pub(crate) fn release_source(&mut self, source: &str) -> Result<Advanced, String> {
        self.take_fault_logs();
        if !self.faults.release_source_hold(source) {
            return Err(format!(
                "release source {source}: no hold is armed for {source}"
            ));
        }
        let mut cohort: Vec<u64> = (self.pending.iter())
            .filter(|p| p.kept.is_some() && p.source == source && !self.is_superseded(p.ticket))
            .map(|p| p.ticket)
            .collect();
        cohort.sort_unstable();
        let (mut receipts, mut error) = (Vec::new(), None);
        for ticket in cohort {
            if self.poisoned {
                break;
            }
            match self.publish_kept(ticket) {
                Ok(Some(receipt)) => receipts.push(Timed {
                    at_ms: self.now_ms,
                    receipt,
                }),
                Ok(None) => {}
                Err(e) => {
                    if self.poisoned {
                        error = Some(e);
                        break;
                    }
                    error.get_or_insert(e);
                }
            }
        }
        Ok(Advanced {
            receipts,
            now_ms: self.now_ms,
            error,
            stopped_on_request: false,
            needs_apply: false,
        })
    }

    /// Publishes kept ask `ticket` as its reply would have landed: a value,
    /// with the handles its reply carried, through `land_answer`, a failure
    /// through `release_failed`.
    fn publish_kept(&mut self, ticket: u64) -> Result<Option<CommitReceipt>, RunnerError> {
        // An earlier publication retired it (new arguments, an unmount).
        let Some(p) = self.pending.get(ticket) else {
            return Ok(None);
        };
        let target = p.target;
        let kept = p.kept.clone().expect("a kept ask");
        let handles = (self.kept_handles.iter().position(|(t, _)| *t == ticket))
            .map(|at| self.kept_handles.remove(at).1);
        debug_assert!(handles.is_none() || matches!(kept, Kept::Value(..)));
        let answering = std::mem::replace(&mut self.churn.answering, true);
        let out = self.arrived(|r| match kept {
            Kept::Failure(why, arranged) => {
                let out = r.release_failed_as_asked(ticket, target, why);
                if let (true, Target::Resource(i)) = (arranged, target) {
                    r.count_arranged(i);
                }
                out
            }
            Kept::Value(value, cursor) => {
                r.land_reply(ticket, "its kept answer", handles, |r, p| {
                    let Target::Resource(i) = target else {
                        unreachable!("only a resource's result is kept")
                    };
                    if let Some(seq) = cursor {
                        r.sample_cursor(i, Some(seq));
                    }
                    let named = (r.target_name(target), r.resource_row(i).ty);
                    r.land_answer(p, value.read(&r.plan), named, false, false, 1)
                })
            }
        });
        self.churn.answering = answering;
        out
    }
}

/// A runner that ends, replaced at a reload or with its session, lets every
/// ask go: the handles kept with its results are disposed of while its
/// native handler is still there. Not while the thread unwinds a panic, when
/// a handler that panicked too would abort the process.
impl<D: DataSource> Drop for Runner<D> {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.pending.clear();
            self.dispose_let_go_handles();
            self.release_dropped_registrations();
        }
    }
}

#[cfg(test)]
#[path = "kept_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "kept_wire_tests.rs"]
mod wire_tests;
