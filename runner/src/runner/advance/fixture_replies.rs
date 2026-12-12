//! A test response is admitted and read through the usual executor. Only its
//! delivery waits for the authored deadline. Replacing a rule cannot alter a
//! reply already selected for a ticket.

use super::super::faults::counts_as_failure;
use super::super::*;
use crate::{CompletionTiming, FailureKind, Outcome, Response};
use std::sync::Arc;

type Reply = (Outcome, Option<CompletionTiming>);

pub(in crate::runner) struct FetchCredit {
    pub(in crate::runner) prefix: String,
    pub(in crate::runner) fixture: Arc<Response>,
    pub(in crate::runner) url: String,
}

struct StreamCredit {
    prefix: String,
    method: Option<String>,
    url: String,
    is_failure: bool,
    wasm_handoff: bool,
}

pub(super) struct Delayed {
    ticket: u64,
    due: f64,
    timeout: Option<u32>,
    reply: Option<Reply>,
    fetch_credit: Option<FetchCredit>,
    stream_credit: Option<StreamCredit>,
}

impl<D: DataSource> Runner<D> {
    /// Delay delivery of the fixture selected for this exchange. The caller
    /// supplies the request's timeout so an earlier deadline still wins.
    pub fn delay_fetch_fixture(
        &mut self,
        ticket: u64,
        asked_at: f64,
        delay_ms: u32,
        timeout_ms: Option<u32>,
    ) {
        self.delay_fetch_fixture_credit(ticket, asked_at, delay_ms, timeout_ms, None);
    }

    pub(in crate::runner) fn delay_fetch_fixture_credit(
        &mut self,
        ticket: u64,
        asked_at: f64,
        delay_ms: u32,
        timeout_ms: Option<u32>,
        fetch_credit: Option<FetchCredit>,
    ) {
        if delay_ms == 0 || !asked_at.is_finite() || !self.holds(ticket) {
            return;
        }
        let timeout = timeout_ms.filter(|ms| *ms <= delay_ms);
        self.clock.fixtures.push(Delayed {
            ticket,
            due: asked_at + f64::from(timeout.unwrap_or(delay_ms)),
            timeout,
            reply: None,
            fetch_credit,
            stream_credit: None,
        });
    }

    /// Delay a buffered `answer stream` reply and defer hit/failure accounting until delivery.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::runner) fn delay_stream_fixture_reply(
        &mut self,
        ticket: u64,
        asked_at: f64,
        delay_ms: u32,
        prefix: String,
        method: Option<String>,
        url: String,
        is_failure: bool,
        wasm_handoff: bool,
    ) {
        if delay_ms == 0 || !asked_at.is_finite() || !self.holds(ticket) {
            return;
        }
        self.clock.fixtures.push(Delayed {
            ticket,
            due: asked_at + f64::from(delay_ms),
            timeout: None,
            reply: None,
            fetch_credit: None,
            stream_credit: Some(StreamCredit {
                prefix,
                method,
                url,
                is_failure,
                wasm_handoff,
            }),
        });
    }

    pub(in crate::runner) fn park_fixture_reply(
        &mut self,
        ticket: u64,
        outcome: Outcome,
        timing: Option<CompletionTiming>,
    ) -> Option<Reply> {
        let Some(i) = self.clock.fixtures.iter().position(|f| f.ticket == ticket) else {
            return Some((outcome, timing));
        };
        if !self.holds(ticket) {
            self.clock.fixtures.remove(i);
            return Some((outcome, timing));
        }
        // An explicit abort, grant refusal or failed body read wins immediately;
        // a delayed `exactBodyTo` fixture whose timeout beat `after_ms` returns
        // Timeout early to avoid writing the file and still waits until `f.due`.
        let delayed_timeout = self.clock.fixtures[i].timeout.is_some()
            && matches!(
                outcome,
                Outcome::Failed {
                    kind: FailureKind::Timeout,
                    ..
                }
            );
        if !matches!(
            outcome,
            Outcome::Response(_) | Outcome::FetchBody(crate::response_body::BodyDelivery::Head(..))
        ) && !delayed_timeout
        {
            self.clock.fixtures.remove(i);
            return Some((outcome, timing));
        }
        let f = &mut self.clock.fixtures[i];
        let timed_out = f.timeout.is_some();
        let outcome = match f.timeout {
            Some(ms) => Outcome::Failed {
                kind: FailureKind::Timeout,
                message: format!("the request timed out after {ms} ms"),
            },
            None => outcome,
        };
        if f.due <= self.now_ms {
            let f = self.clock.fixtures.remove(i);
            if let Some(credit) = f.fetch_credit {
                self.credit_fetch_fixture(ticket, credit, timed_out);
            }
            return Some((outcome, timing));
        }
        if f.reply.is_none() {
            f.reply = Some((outcome, timing));
        }
        None
    }

    /// Counts a delayed fixture's delivery to `ticket` in the fault table,
    /// and marks its ask when the fixture failed it.
    fn credit_fetch_fixture(&mut self, ticket: u64, credit: FetchCredit, timed_out: bool) {
        self.faults
            .count_fetch_delivery(&credit.prefix, &credit.fixture, timed_out, &credit.url);
        if timed_out || counts_as_failure(Some(&credit.fixture)) {
            self.fault_failed(ticket);
        }
    }

    pub(in crate::runner) fn prune_fixture_replies(&mut self) {
        if !self.clock.fixtures.is_empty() {
            let mut fixtures = std::mem::take(&mut self.clock.fixtures);
            fixtures.retain(|f| self.holds(f.ticket));
            self.clock.fixtures = fixtures;
        }
    }

    pub(super) fn fixture_due(&self, ticket: Option<u64>) -> Option<f64> {
        self.clock
            .fixtures
            .iter()
            .filter(|f| {
                f.reply.is_some()
                    && ticket.is_none_or(|t| t == f.ticket)
                    && self.holds(f.ticket)
                    && !self.is_superseded(f.ticket)
            })
            .map(|f| f.due)
            .reduce(f64::min)
    }

    pub(super) fn release_fixture_replies(
        &mut self,
        at: f64,
        receipts: &mut Vec<Timed>,
    ) -> Result<(), RunnerError> {
        while let Some((i, _)) = self
            .clock
            .fixtures
            .iter()
            .enumerate()
            .filter(|(_, f)| f.reply.is_some() && f.due <= at && !self.is_superseded(f.ticket))
            .min_by(|(_, a), (_, b)| a.due.total_cmp(&b.due))
        {
            let f = self.clock.fixtures.remove(i);
            if !self.holds(f.ticket) {
                continue;
            }
            if let Some(credit) = f.fetch_credit {
                self.credit_fetch_fixture(f.ticket, credit, f.timeout.is_some());
            }
            if let Some(credit) = f.stream_credit {
                self.record_stream_credit(
                    &credit.prefix,
                    credit.method.as_deref(),
                    &credit.url,
                    true,
                    credit.is_failure,
                    credit.wasm_handoff,
                );
            }
            let (outcome, timing) = f.reply.unwrap();
            if let Some(receipt) = self.fulfill_measured(f.ticket, outcome, timing)? {
                receipts.push(Timed {
                    at_ms: self.now_ms,
                    receipt,
                });
            }
        }
        Ok(())
    }
}
