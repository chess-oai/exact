//! Sends that wait their turn (LLP 1092 D2–D4): a `queue` mutation has one
//! request in flight; a later send waits, with the arguments it was made
//! with, and is asked in a `next` commit of its own once the mutation is
//! free — its reply landed or let go, and that reply's `then` run.
//!
//! The waiting sends and the stalls are in the commit's checkpoint, so a
//! refused action queues nothing and a refused `next` puts its head back.
//! A due `next` or `then` is cleared before its commit's checkpoint, so a
//! refusal does not retry it. Reconciliation can cancel other instances'
//! deadlines, which the checkpoint restores when that commit refuses.

use super::provenance::Cause;
use super::*;
use std::collections::VecDeque;
use std::rc::Rc;

/// At most this many sends wait per mutation (LLP 1092 D4); the send in
/// flight does not count. One more refuses its action: dropping a write
/// silently is the bug a queue removes (LLP 1041 D2). It bounds a parallel
/// mutation's sends in flight too (LLP 1161.000 D2).
pub const QUEUE_BOUND: usize = 64;

/// A send that waits: the source it names and its send-time arguments.
#[derive(Clone)]
#[cfg_attr(test, derive(Debug))]
pub(super) struct Waiting {
    source: String,
    args: Vec<Value>,
    /// The optimistic write made when this send was accepted, if any.
    write: Option<u64>,
    /// A refused `next` restored this head. It stays first for its retry (D3).
    attempted: bool,
    /// The cause of the commit that sent it, which its `next` runs under
    /// (LLP 1133.023 D7a).
    cause: Cause,
}

/// The state a refused `next` saw. A standing commit that changes a slot,
/// a resource or a derive value from it clears the stall (D3); one that
/// changes none of them leaves the send waiting, so a permanently failing
/// ask is not retried every frame.
#[cfg_attr(test, derive(Debug))]
pub(super) struct Basis {
    slots: Vec<Value>,
    derives: Vec<Option<Value>>,
    resources: Vec<Option<crate::held::Held>>,
}

/// Every mutation's waiting sends, when its head is due, and its stall; and
/// a parallel mutation's sends' numbers ([`Target::Sent`]).
#[derive(Default)]
pub(super) struct Queues {
    waiting: Vec<VecDeque<Waiting>>,
    /// The last send number given, by any parallel mutation. Not put back
    /// by a refusal, so a number is never given twice.
    pub(super) sends: u64,
    /// Each parallel mutation's latest concluded send, by number: its reply
    /// landed or it failed without one (LLP 1161.000 D4); 0 for none.
    pub(super) concluded: Vec<u64>,
    /// When each mutation's head is asked, as a one-shot timer: infinite
    /// while nothing is due. Reported by `timer_due_ms` as `then_due` is.
    pub(super) next_due: Vec<f64>,
    stalled: Vec<Option<Rc<Basis>>>,
    /// The last advance stopped on a `next`'s refusal: a frame's armed
    /// frame tasks fire anyway (D3).
    pub(super) stopped_on_next: bool,
}

/// What a commit's checkpoint keeps of the queues.
#[cfg_attr(test, derive(Debug))]
pub(super) struct Saved {
    waiting: Vec<VecDeque<Waiting>>,
    stalled: Vec<Option<Rc<Basis>>>,
    concluded: Vec<u64>,
    next_due: Vec<f64>,
}

/// How a `next` commit was refused: by its own ask (the source erred, or
/// its answer missed the shape), which can never succeed, or by anything
/// else, which may once the state changes.
pub(super) enum NextRefusal {
    Ask,
    Other,
}

impl Queues {
    pub(super) fn new(mutations: usize) -> Queues {
        Queues {
            waiting: vec![VecDeque::new(); mutations],
            next_due: vec![f64::INFINITY; mutations],
            stalled: vec![None; mutations],
            stopped_on_next: false,
            sends: 0,
            concluded: vec![0; mutations],
        }
    }

    pub(super) fn save(&self) -> Saved {
        Saved {
            waiting: self.waiting.clone(),
            stalled: self.stalled.clone(),
            concluded: self.concluded.clone(),
            next_due: self.next_due.clone(),
        }
    }

    pub(super) fn restore(&mut self, s: Saved) {
        self.waiting = s.waiting;
        self.stalled = s.stalled;
        self.concluded = s.concluded;
        self.next_due = s.next_due;
    }

    /// Room for `n` mutation rows (LLP 1035.005.004 D6: a child's sends
    /// have rows after the declared ones).
    pub(super) fn grow(&mut self, n: usize) {
        self.waiting
            .resize(n.max(self.waiting.len()), VecDeque::new());
        self.next_due
            .resize(n.max(self.next_due.len()), f64::INFINITY);
        self.stalled.resize(n.max(self.stalled.len()), None);
        self.concluded.resize(n.max(self.concluded.len()), 0);
    }

    /// Row `m` as a new instance's first send finds it: nothing waits.
    pub(super) fn reset(&mut self, m: usize) {
        self.waiting[m].clear();
        self.next_due[m] = f64::INFINITY;
        self.stalled[m] = None;
        self.concluded[m] = 0;
    }

    /// Whether a send of `m` waits.
    pub(super) fn waits(&self, m: usize) -> bool {
        self.waiting.get(m).is_some_and(|w| !w.is_empty())
    }
}

impl<D: DataSource> Runner<D> {
    /// Whether a send to `source` can be asked now: the source can answer,
    /// and the host does not hold the module it is addressed to.
    pub(super) fn send_source_ready(&self, source: &str) -> bool {
        !self.waits_for_module(source)
            && (self.source_ready(source) || exact_plan::runner_owned_source(source))
    }

    /// Whether a `queue` mutation has a send waiting for its source, its
    /// module or its turn. One behind a request in flight is `has_pending`'s
    /// to count, which leaves a held request out; a stalled queue waits for
    /// a change that may never come.
    pub(super) fn has_waiting_queue_heads(&self) -> bool {
        self.queues.waiting.iter().enumerate().any(|(m, queue)| {
            !queue.is_empty()
                && self.queues.stalled[m].is_none()
                && !self.queue_request_in_flight(m)
        })
    }

    fn queue_request_in_flight(&self, m: usize) -> bool {
        self.pending.has_target(Target::Mutation(m))
    }

    /// A head armed before the host said it holds its modules waits for
    /// them: the scan after the hold arms it again (`arm_next`).
    pub(super) fn disarm_queues_waiting_for_modules(&mut self) {
        for (m, queue) in self.queues.waiting.iter().enumerate() {
            if self.queues.next_due[m].is_finite()
                && queue
                    .front()
                    .is_some_and(|w| self.waits_for_module(&w.source))
            {
                self.queues.next_due[m] = f64::INFINITY;
            }
        }
    }

    /// Whether `m` is free (D3): no request of it in flight, neither its
    /// `then` nor its `next` armed, and not stalled. Checked from state,
    /// never from the kind of commit.
    fn idle(&self, m: usize) -> bool {
        !self.queue_request_in_flight(m)
            && self.then_due[m].is_none()
            && !self.queues.next_due[m].is_finite()
            && self.queues.stalled[m].is_none()
    }

    /// Whether a send of queue mutation `m` made now is asked now (D2):
    /// `m` is free and no send waits before it.
    pub(super) fn asks_now(&self, m: usize) -> bool {
        self.idle(m) && !self.queues.waits(m)
    }

    /// A send of `m` that joins its queue: nothing is asked and nothing
    /// read again (D4) until its turn. The 65th waiter refuses its action.
    pub(super) fn wait_turn(
        &mut self,
        m: usize,
        source: &str,
        args: &[Value],
    ) -> Result<(), RunnerError> {
        let mut cause = self.cause();
        // Only the application data source can opt in, and an unasked
        // tail must belong to the same foreground cause. A queue with
        // `then` owes one action per reply (LLP 1092 D4).
        let replacement = if cause.ordinary_app()
            && self.mutation_row(m).then.is_none()
            && self.source_ready(source)
            && self.seams.source_answer.is_none()
            && !Self::activity_send(source)
            && self.plan.module_named(source).is_none()
            && self.plan.fetch_named(source).is_none()
            && self.queues.waiting[m]
                .back()
                .is_some_and(|tail| !tail.attempted && tail.cause == cause && tail.source == source)
        {
            self.data
                .queued_send_replacer(Some(source))
                .and_then(|merge| {
                    let tail = self.queues.waiting[m].back().expect("checked tail");
                    if self.has_intervening_write(m, tail.write)
                        || !tail.args.iter().chain(args).all(Value::fits_codec)
                    {
                        return None;
                    }
                    merge(source, &tail.args, args)
                })
        } else {
            None
        }
        // A replacement must fit both the value codec and the source's
        // signature before it can displace an accepted send (LLP 1027 D2,
        // LLP 1027.002 D4, LLP 1092 D4).
        .filter(|args| {
            self.plan.sources.iter().any(|row| {
                self.plan.str(row.name) == source
                    && row.params.len as usize == args.len()
                    && row.params.iter().zip(args).all(|(p, arg)| {
                        arg.conforms_and_fits_codec(
                            &self.plan,
                            self.plan.source_params[p.0 as usize].ty,
                        )
                    })
            })
        });
        if replacement.is_none() && self.queues.waiting[m].len() >= QUEUE_BOUND {
            return Err(RunnerError::QueueFull {
                mutation: self.mutation_name(m).to_string(),
            });
        }
        // The merged send, and the write it shows in, keep lineage only where
        // both sends had it (LLP 1123 D6).
        if let Some(tail) = replacement.as_ref().and(self.queues.waiting[m].back()) {
            cause = cause.lineage_with(tail.cause);
        }
        let write = self.accept_write(
            Target::Mutation(m),
            source,
            replacement.as_deref().unwrap_or(args),
            cause,
        );
        if replacement.is_some() {
            let tail = self.queues.waiting[m]
                .pop_back()
                .expect("replacement has a tail");
            self.end_waiting(m, tail);
        }
        self.queues.waiting[m].push_back(Waiting {
            source: source.to_string(),
            args: replacement.unwrap_or_else(|| args.to_vec()),
            write,
            attempted: false,
            cause,
        });
        self.pending_mut[m] = true;
        Ok(())
    }

    /// The scan (D3), after every commit concludes, whether it stood or
    /// was refused: a stalled
    /// mutation whose basis a standing commit changed is let go, and a
    /// free mutation with a send waiting is due now.
    pub(super) fn arm_next(&mut self, stood: bool) {
        for m in 0..self.queues.waiting.len() {
            if stood
                && self.queues.stalled[m]
                    .as_ref()
                    .is_some_and(|b| self.changed_from(b))
            {
                self.queues.stalled[m] = None;
            }
            // A head made before the source could answer waits for it, as
            // an unqueued send does (`unsent`); `data_ready` scans again.
            if self.queues.waiting[m]
                .front()
                .is_some_and(|w| self.send_source_ready(&w.source))
                && self.idle(m)
            {
                self.queues.next_due[m] = self.armed_at();
            }
        }
    }

    /// Whether a slot, resource or derive value differs from `basis`.
    fn changed_from(&self, basis: &Basis) -> bool {
        use crate::compare::equivalent;
        let held = |a: &Option<crate::held::Held>, b: &Option<crate::held::Held>| match (a, b) {
            (Some(a), Some(b)) => crate::held::Held::equivalent(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let derive = |a: &Option<Value>, b: &Option<Value>| match (a, b) {
            (Some(a), Some(b)) => equivalent(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        !(basis.slots.len() == self.slots.len()
            && basis
                .slots
                .iter()
                .zip(&self.slots)
                .all(|(a, b)| equivalent(a, b))
            && basis
                .derives
                .iter()
                .zip(&self.derives)
                .all(|(a, b)| derive(a, b))
            && basis
                .resources
                .iter()
                .zip(crate::vm::Column::rows(&self.resources, |row| &row.value))
                .all(|(a, b)| held(a, b)))
    }

    /// The earliest due `next` by `now_ms`, by index on ties.
    pub(super) fn due_next(&self, now_ms: f64) -> Option<(usize, f64)> {
        self.queues
            .next_due
            .iter()
            .enumerate()
            .filter(|(_, at)| **at <= now_ms)
            .min_by(|(ia, a), (ib, b)| a.partial_cmp(b).unwrap().then(ia.cmp(ib)))
            .map(|(m, at)| (m, *at))
    }

    /// A `next` commit (D3): `m`'s head, popped and asked as an action's
    /// send is. Its own ask's refusal drops the head (it can never be
    /// asked), the successor is due, and the refusal comes back beside the
    /// receipt of the commit that ended the send, when one was made; a
    /// refusal of that commit comes back instead. Any other refusal keeps
    /// the head and stalls `m` until a standing commit changes the state.
    pub(super) fn run_next(
        &mut self,
        m: usize,
    ) -> (Option<CommitReceipt>, Result<(), RunnerError>) {
        self.queues.next_due[m] = f64::INFINITY;
        let name = self.mutation_name(m).to_string();
        let was_poisoned = self.poisoned;
        let checkpoint = self.checkpoint();
        let cause = (self.queues.waiting[m].front()).map_or(Cause::none(), |w| w.cause);
        let next = self.as_cause(cause, |r| r.next_inner(m, &name));
        let (result, refusal) = match next {
            Ok(receipt) => (Ok(receipt), None),
            Err((e, why)) => (Err(e), Some(why)),
        };
        self.conclude(checkpoint, &result, was_poisoned);
        // Its `then`, and the commit a refused ask makes, are the queued
        // send's: armed and made under its cause.
        self.as_cause(cause, |r| r.arm_then(result.is_ok()));
        let mut ended = Ok(None);
        if let Err(e) = &result {
            if self.poisoned {
                self.log_outcome(&format!("{name} next"), &result, was_poisoned);
            } else if let Some(NextRefusal::Ask) = refusal {
                let was = self.pending_mut[m];
                let head = self.queues.waiting[m].pop_front().expect("restored head");
                let shown = self.end_waiting(m, head);
                self.sync_pending_flags();
                self.log(format!("{name} queued send refused: {e:?}"));
                // As after a failed reply, the view hears `pending` end
                // when no send waits or is in flight, and the resources
                // showing the write drop it. The host applies the commit,
                // and the advance still stops with the ask's refusal.
                if (was && !self.pending_mut[m]) || shown {
                    ended = self
                        .as_cause(cause, |r| {
                            r.commit_again(Vec::new(), "a refused queued send")
                        })
                        .map(Some);
                }
            } else {
                self.queues.waiting[m]
                    .front_mut()
                    .expect("restored head")
                    .attempted = true;
                self.queues.stalled[m] = Some(Rc::new(Basis {
                    slots: self.slots.clone(),
                    derives: self.derives.clone(),
                    resources: crate::vm::Column::rows(&self.resources, |row| &row.value).to_vec(),
                }));
                self.log(format!("{name} next refused ({e:?}); waits for a change"));
            }
        }
        self.arm_next(result.is_ok());
        let (receipt, outcome) = match (result, ended) {
            (Ok(receipt), _) => (Some(receipt), Ok(())),
            (_, Err(e)) => (None, Err(e)),
            (Err(e), Ok(receipt)) => (receipt, Err(e)),
        };
        self.record_ran("queue", self.mutation_row(m).name, was_poisoned, &outcome);
        (receipt, outcome)
    }

    fn next_inner(
        &mut self,
        m: usize,
        name: &str,
    ) -> Result<CommitReceipt, (RunnerError, NextRefusal)> {
        let other = |e| (e, NextRefusal::Other);
        if self.poisoned {
            return Err(other(RunnerError::Poisoned));
        }
        let Some(head) = self.queues.waiting[m].pop_front() else {
            return self.update().map_err(other);
        };
        let waiting = self.queues.waiting[m].len();
        self.log(format!("{name} next ({waiting} waiting)"));
        // Inside next's checkpoint: a refused settlement restores the old failure.
        self.failed_mut[m] = None;
        let later = match self.ask_send(Target::Mutation(m), &head.source, &head.args, head.write) {
            Ok(Asked::Now(slot, value)) => {
                self.record_landing(m, &value);
                self.land_send(m, slot, Value::some(value));
                None
            }
            Ok(Asked::Later(request)) => Some(request),
            Ok(Asked::Failed) => None,
            Err(e) => return Err((e, NextRefusal::Ask)),
        };
        self.sync_pending_flags();
        if later.is_some() {
            self.pending_mut[m] = true;
        }
        // Answered at once, it has landed: what it changes is asked, as an
        // action's or a reply's landing asks it. In flight, its write shows
        // through the overlay.
        if self.landed.iter().any(|l| l.mutation == m) {
            for r in self.declared_refreshes(m) {
                self.force_refresh(r);
            }
        }
        if let Err(e) = self
            .router_change()
            .and_then(|_| self.settle_with_mutations_unsynced(false, later.is_some()))
            .and_then(|_| {
                // As in an action's commit: the request goes out after the
                // step, and a gate reads it pending.
                self.pending_mut[m] |= later.is_some();
                self.gate_step()
            })
        {
            if let Some(request) = &later {
                self.discard_request(request);
            }
            return Err(other(e));
        }
        if let Some(request) = later {
            self.enqueue(Target::Mutation(m), head.source, head.args, request, false);
        }
        self.update().map_err(other)
    }

    fn end_waiting(&mut self, m: usize, send: Waiting) -> bool {
        send.write
            .is_some_and(|id| self.end_write(Target::Mutation(m), Some(id)))
    }

    /// Whether a send of invocation `id` waits its turn.
    pub(super) fn queued_of(&self, id: u64) -> bool {
        id != 0 && (self.queues.waiting.iter()).any(|w| w.iter().any(|s| s.cause.owner() == id))
    }

    /// Drop invocation `id`'s waiting sends and their writes. A dropped
    /// head takes its stall with it. Whether anything was dropped.
    pub(super) fn drop_queued_of(&mut self, id: u64) -> bool {
        if id == 0 {
            return false;
        }
        let mut dropped = false;
        for m in 0..self.queues.waiting.len() {
            if self.queues.waiting[m]
                .front()
                .is_some_and(|s| s.cause.owner() == id)
            {
                self.queues.stalled[m] = None;
                self.queues.next_due[m] = f64::INFINITY;
            }
            let mut kept = VecDeque::new();
            let mut n = 0;
            while let Some(send) = self.queues.waiting[m].pop_front() {
                if send.cause.owner() == id {
                    self.end_waiting(m, send);
                    n += 1;
                } else {
                    kept.push_back(send);
                }
            }
            self.queues.waiting[m] = kept;
            if n > 0 {
                dropped = true;
                let name = self.mutation_name(m).to_string();
                self.log(super::lines::forgot_waiting(n, &name));
            }
        }
        self.sync_pending_flags();
        dropped
    }

    /// Drop `m`'s waiting sends and their writes: its instance is gone
    /// (LLP 1035.005.004 D4).
    pub(super) fn drop_waiting(&mut self, m: usize) {
        let waiting = std::mem::take(&mut self.queues.waiting[m]);
        let n = waiting.len();
        for send in waiting {
            self.end_waiting(m, send);
        }
        self.queues.next_due[m] = f64::INFINITY;
        self.queues.stalled[m] = None;
        if n > 0 {
            let name = self.mutation_name(m).to_string();
            self.log(super::lines::forgot_waiting(n, &name));
        }
    }

    /// Drop every waiting send — poison, or a reload that does not carry
    /// them (D4). They were never asked: no ticket, no source call, one
    /// journal line per mutation.
    pub(super) fn forget_waiting(&mut self) {
        for m in 0..self.queues.waiting.len() {
            let waiting = std::mem::take(&mut self.queues.waiting[m]);
            let n = waiting.len();
            for send in waiting {
                self.end_waiting(m, send);
            }
            self.queues.next_due[m] = f64::INFINITY;
            self.queues.stalled[m] = None;
            if n > 0 {
                let name = self.mutation_name(m).to_string();
                self.log(super::lines::forgot_waiting(n, &name));
            }
        }
    }

    /// Each mutation with sends waiting, and how many (the agent's
    /// `state.queued`, LLP 1092 D10).
    pub fn queued(&self) -> Vec<(String, usize)> {
        self.queues
            .waiting
            .iter()
            .enumerate()
            .filter(|(_, w)| !w.is_empty())
            .map(|(m, w)| (self.mutation_name(m).to_string(), w.len()))
            .collect()
    }

    /// Whether any `queue` mutation has unfinished work: waiting sends, a due
    /// `next`, an unsent send made before its source was ready, or an admitted
    /// in-flight request regardless of HTTP method or continuation kind.
    /// Stalled queues count too so hosts cap them with a bounded hold instead
    /// of inferring executor liveness.
    pub(super) fn has_unfinished_queues(&self) -> bool {
        if self.poisoned {
            return false;
        }
        self.queues.waiting.iter().enumerate().any(|(m, w)| {
            self.mutation_row(m).mode == MutationMode::Queue
                && (!w.is_empty() || self.queues.next_due[m].is_finite())
        }) || self.unsent.iter().any(|u| {
            u.0.mutation()
                .is_some_and(|m| self.mutation_row(m).mode == MutationMode::Queue)
        }) || self.pending.iter().any(|p| {
            p.in_flight()
                && p.refusal.is_none()
                && !p.refused
                && !p.unsent()
                && p.target
                    .mutation()
                    .is_some_and(|m| self.mutation_row(m).mode == MutationMode::Queue)
        })
    }
}

/// What asking a send gave: an answer now for the mutation's slot, or a
/// request for the host.
// (most sends that reach the host are requests: boxing one would cost each an allocation)
#[allow(clippy::large_enum_variant)]
pub(super) enum Asked {
    // The slot and the reply before the slot wraps it in `some`.
    Now(usize, Value),
    Later(Request),
    Failed,
}

impl<D: DataSource> Runner<D> {
    pub(crate) fn failed_mutations(&self) -> Vec<(&str, &str, &str)> {
        self.plan
            .mutations
            .iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let f = self.failed_mut.get(i)?.as_ref()?;
                Some((self.plan.str(row.name), f.code.name(), f.message.as_str()))
            })
            .collect()
    }

    /// What answers one send, by what owns `source`. A send asked at once
    /// and one kept until the data source was ready (`send_one`) both come
    /// here, so a kept send reaches the same owner.
    pub(super) fn route_send(
        &mut self,
        target: Target,
        source: &str,
        args: &[Value],
    ) -> Result<super::Answer, DataError> {
        let send_ty = target
            .mutation()
            .map(|m| self.mutation_row(m).ty)
            .or_else(|| {
                self.plan
                    .sources
                    .iter()
                    .find(|s| self.plan.str(s.name) == source)
                    .map(|s| s.ty)
            });
        if let Some(answer) = (!self.is_listed_source(source))
            .then(|| {
                let ty = send_ty?;
                self.seams
                    .source_answer
                    .and_then(|f| f(&mut self.data, source, args, ty))
            })
            .flatten()
        {
            return answer.map(super::Answer::Now);
        }
        if Self::activity_send(source) {
            self.activity_request(source, args)
        } else if let Some(outcome) = (!self.is_listed_source(source))
            .then(|| self.faults.take_source(source, false))
            .flatten()
        {
            self.take_fault_logs();
            match outcome {
                super::faults::SourceFault::Fail(message) => Err(DataError::Failed(
                    crate::failure::FailureCode::Error,
                    message,
                    String::new(),
                )),
                super::faults::SourceFault::Answer(json) => {
                    let ty = target
                        .mutation()
                        .map(|m| self.mutation_row(m).ty)
                        .or_else(|| {
                            self.plan
                                .sources
                                .iter()
                                .find(|s| self.plan.str(s.name) == source)
                                .map(|s| s.ty)
                        })
                        .ok_or_else(|| DataError::UnknownSource(source.into()))?;
                    crate::entry::decode_source_answer(&self.plan, ty, &json)
                        .map(super::Answer::Now)
                        .map_err(|e| DataError::Interface(format!("answer source {source}: {e}")))
                }
            }
        } else if self.plan.module_named(source).is_some() {
            // A native module's send (LLP 1133.002 D13): the runner's substitute.
            self.module_send(target, source, args)
        } else if self.plan.fetch_named(source).is_some() {
            // A source declared in Contract (LLP 1162.001 D6).
            self.fetch_answer(source, args)
        } else {
            let answer = self.answer_mutation(target, source, args);
            let answer = self.single_answer(target, answer);
            self.refuse_locked(answer)
        }
    }

    /// Ask the source for one send (`target`, a mutation's or one of a
    /// parallel mutation's sends; LLP 1016 §4): an answer now must conform
    /// to the mutation's shape.
    pub(super) fn ask_send(
        &mut self,
        target: Target,
        source: &str,
        args: &[Value],
        write: Option<u64>,
    ) -> Result<Asked, RunnerError> {
        let m = target
            .mutation()
            .expect("a send's target names its mutation");
        let ty = self.mutation_row(m).ty;
        let name = self.mutation_name(m).to_string();
        let name = |_: &Plan| name.clone();
        self.check_send_arguments(m, args)?;
        self.snapshot_sockets();
        self.sync_store_clock();
        self.sent_log.record(source, args);
        let answer = self.route_send(target, source, args);
        // What its source staged on sockets goes out only with an answer
        // now that conforms (LLP 1016.000 D7); what the turns after its
        // source sent goes whatever it answers (the amendment of 2026-10-18).
        self.stage_answer(target);
        let staged = self.store.take_sockets();
        // A mutation's console lines, including a refusal, reach the agent's
        // logs whether the answer comes now or the send waited its turn.
        self.take_data_logs();
        if let Err(error @ (DataError::Failed(..) | DataError::Overrun(_))) = &answer {
            let failure = crate::failure::Failure::from_data(error);
            self.discard_staged_sockets(&staged, &failure.message);
            let name = name(&self.plan);
            let overrun = failure.is_overrun();
            let line = if overrun {
                format!(
                    "mutation {name} failed: {}; it is not retried",
                    failure.message
                )
            } else {
                super::lines::send_failed_now(&name, &failure.message)
            };
            if self.conclude_send(target) {
                self.failed_mut[m] = Some(failure);
            }
            self.source_alert(line, overrun);
            self.end_write(target, write);
            return Ok(Asked::Failed);
        }
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => {
                let why = crate::failure::Failure::from_data(&error).message;
                self.discard_staged_sockets(&staged, &why);
                return Err(RunnerError::Data {
                    resource: name(&self.plan),
                    error,
                });
            }
        };
        match answer {
            Answer::Now(v) => {
                if !self.conforms(&v, ty) {
                    let err = self.shape(name(&self.plan), &v, ty);
                    let why = crate::failure::Failure::of(&err).message;
                    self.discard_staged_sockets(&staged, &why);
                    return Err(err);
                }
                if let Err(why) = self.stage_sockets(m, &staged) {
                    self.discard_staged_sockets(&staged, &why);
                    self.alert(super::lines::send_failed_now(&name(&self.plan), &why));
                    self.end_write(target, write);
                    return Ok(Asked::Failed);
                }
                let slot = self.mutation_slot(m)?;
                self.conclude_send(target);
                self.land_write(target, write, &v);
                Ok(Asked::Now(slot, v))
            }
            Answer::Later(request) if !staged.is_empty() => {
                self.discard_listed_forward(&request.body);
                let why = "a socket mutation must answer synchronously";
                self.discard_staged_sockets(&staged, why);
                self.alert(super::lines::send_failed_now(&name(&self.plan), why));
                self.end_write(target, write);
                Ok(Asked::Failed)
            }
            Answer::Later(request) => Ok(Asked::Later(request)),
        }
    }
}

#[derive(Default)]
pub(super) struct SentLog {
    requests: u64,
    sources: std::collections::BTreeMap<String, (u64, Vec<Value>)>,
}

impl SentLog {
    fn record(&mut self, source: &str, args: &[Value]) {
        self.requests += 1;
        let entry = self
            .sources
            .entry(source.to_string())
            .or_insert_with(|| (0, Vec::new()));
        entry.0 += 1;
        entry.1 = args.to_vec();
    }
}

impl<D: DataSource> Runner<D> {
    /// Mutation source requests issued this incarnation, excluding continuations and reads.
    /// Monotonic across a refused commit: the source was actually asked.
    pub fn mutation_requests(&self) -> u64 {
        self.sent_log.requests
    }

    /// Count and last arguments sent to each mutation source this incarnation (#2458).
    pub(crate) fn sent_sources(&self) -> &std::collections::BTreeMap<String, (u64, Vec<Value>)> {
        &self.sent_log.sources
    }

    /// A request a refused transaction dropped before it was handed out:
    /// its continuation token is never dispatched, so the source forgets it.
    pub(super) fn discard_request(&mut self, request: &Request) {
        self.discard_listed_forward(&request.body);
        if let Some(token) = request.continuation {
            self.data.discard(token);
        } else {
            // A plain request has no token: the source hears what is still
            // in flight (`forgotten`) and drops the call it parked for it.
            self.forgot = true;
        }
    }

    /// The `Later` sends an action collected before a refusal dropped them.
    pub(super) fn discard_later(&mut self, later: &[Later]) {
        for (_, _, _, request) in later {
            self.discard_request(request);
        }
    }

    /// The requests the host is to run since the last take (LLP 1016 D2).
    /// The module's background round goes out here when it has one (LLP
    /// 1097 D5), and its journal lines come in.
    pub fn take_requests(&mut self) -> Vec<RequestOut> {
        self.take_fault_logs();
        self.take_data_logs();
        self.arm_background();
        let mut requests = std::mem::take(&mut self.requests);
        // A request the app aborted before it was handed out is never sent:
        // the next pump answers it aborted.
        requests.retain(|r| !self.module_aborts.contains(&r.ticket));
        // A stream whose ticket was already let go before handoff has no live
        // owner left (checked across `pending`, background, tool, module work,
        // and mapper turns); drop it so the host never opens an unused socket.
        requests.retain(|r| {
            if !r.request.stream || self.owns_ticket(r.ticket) {
                return true;
            }
            if r.request.upload_progress {
                self.uploads.unmark(r.ticket);
            }
            false
        });
        // Only a live mutation's own native call may carry `mutation_ticket` (`append_request`).
        self.clear_unowned_mutation_tickets(&mut requests);
        let mut requests = self.hold_data_timers(requests);
        self.issue_completions(&mut requests);
        requests
    }

    /// The undispatched pending request or mapper turn owning continuation
    /// `token` (`(is_mapper, key, call)`), so reused tokens after dispatch
    /// match the new request instead of an already-dispatched earlier one.
    fn pending_continuation(&self, token: u64) -> Option<(bool, u64, Option<u64>)> {
        self.pending
            .iter()
            .find(|p| p.continuation == Some(token) && !p.continuation_dispatched)
            .map(|p| (false, p.ticket, p.call))
            .or_else(|| {
                self.mapper_turns
                    .pending_continuation(token)
                    .map(|(stream, call)| (true, stream, call))
            })
    }

    fn mark_continuation_dispatched(&mut self, (mapper, key, _): (bool, u64, Option<u64>)) {
        if mapper {
            self.mapper_turns.mark_dispatched(key);
        } else if let Some(p) = self.pending.get_mut(key) {
            p.continuation_dispatched = true;
        }
    }

    /// The work behind continuation `token` (LLP 1027.002 D3): a host asks
    /// on this thread, after the commit that handed the request out, so a
    /// worker's snapshot is the store as committed then.
    pub fn dispatch_work(&mut self, token: u64) -> Dispatch {
        self.hear_aborted();
        // A module request the runner holds for the agent (LLP 1133.002 §6).
        if let Some(dispatch) = self.module_dispatch(token).or(Self::held_dispatch(token)) {
            return dispatch;
        }
        let owner = self.pending_continuation(token);
        let call = owner.and_then(|(_, _, call)| call);
        let dispatch = self.with_source_store(call, |r| r.data.dispatch(token, &r.store));
        self.worker_dispatched(token, &dispatch);
        if matches!(dispatch, Dispatch::Run(_)) {
            if let Some(owner) = owner {
                self.mark_continuation_dispatched(owner);
            }
        }
        dispatch
    }

    /// Where this app's long native calls go: the source's own slot, or,
    /// for a source with none (a Rust source), the runner's. The host
    /// installs the app module in it (LLP 1067.000 Q6, Q9).
    pub fn native_slot(&self) -> crate::Native {
        self.data.native().unwrap_or_else(|| self.native.clone())
    }

    /// The work behind a long native call ([`Request::is_native`]): hand its
    /// body to the source's native handler with the reply, on the host's
    /// worker, which returns at once — the module's own thread answers.
    pub fn native_work(&mut self, request: &Request) -> Dispatch {
        // A module request whose reply carries handles: watched as it leaves
        // the implementation (LLP 1133.009 D6).
        if let Some(dispatch) = self.handled_work(&request.body) {
            return dispatch;
        }
        // A store's presence call: the host's backend, on the store's own
        // path, never a module's (LLP 1133.010 D13).
        if let Some(dispatch) = self.presence_call(&request.body, request.grants.as_deref()) {
            return dispatch;
        }
        // A module's name called from data code: the runner's admission, then
        // the module (LLP 1133.002 D14).
        if let Some(dispatch) = self.module_call(request) {
            return dispatch;
        }
        let handler = self.native_slot().handler();
        let body = request.body.clone();
        Dispatch::Run(crate::Work::Later(Box::new(move |reply| match handler {
            Some(handler) => handler(body, reply),
            None => reply.send(crate::Outcome::Failed {
                kind: crate::FailureKind::Unsupported,
                message: "no native module here takes long calls".into(),
            }),
        })))
    }

    /// Work the source held at dispatch and the last commit releases, in
    /// order, then the waits an answer's timer released (`data_timers.rs`);
    /// a host asks after every commit and advance.
    pub fn release_work(&mut self) -> Vec<(u64, Dispatch)> {
        self.hear_aborted();
        let mut out = self.data.release(&self.store);
        for (token, dispatch) in &out {
            self.worker_dispatched(*token, dispatch);
            if matches!(dispatch, Dispatch::Run(_)) {
                if let Some(owner) = self.pending_continuation(*token) {
                    self.mark_continuation_dispatched(owner);
                }
            }
        }
        out.extend(self.module_release());
        // A wait whose answer's timer came due (`data_timers.rs`).
        out.extend(self.take_woken());
        out
    }
}
