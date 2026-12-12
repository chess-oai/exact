//! Parked HTTP fetches held by `hold fetch "<prefix>" [method <M>]`
//! (LLP 1158.000, #2899).
//!
//! Parked fetches live on this lane rather than `data_timers` or `in_flight`:
//! - `has_pending()` and `in_flight()` leave them out so `clock data` and
//!   `clock settle` return immediately while `pending(resource)` UI stays true.
//! - Virtual `exactTimeout` / `AbortSignal.timeout` deadlines are excluded from
//!   `clock settle` (`data_timer_due_ms()`), while explicit `clock +<ms>` walks
//!   to each deadline in chronological order and credits `failureHits` once.
//! - Aborts and safe-request let-go prune parked fetches immediately.
//! - `release fetch` disarms matching holds and re-enqueues matching parked
//!   fetches in FIFO issue order against the current fault table with remaining
//!   deadline preserved.

use super::super::faults::{check_hold_method, url_starts_with_prefix};
use super::super::*;
use crate::{Advanced, DataSource, FailureKind, Outcome, RequestOut, RunnerError, Timed};

pub(super) struct HeldFetch {
    pub(in crate::runner) req: RequestOut,
    pub(in crate::runner) rule_prefix: String,
    pub(in crate::runner) rule_method: Option<String>,
    pub(in crate::runner) original_timeout_ms: Option<u32>,
    pub(in crate::runner) deadline: Option<f64>,
}

impl<D: DataSource> Runner<D> {
    pub(in crate::runner) fn park_held_fetch(
        &mut self,
        req: RequestOut,
        rule_prefix: String,
        rule_method: Option<String>,
    ) {
        let original_timeout_ms = req.request.timeout_ms;
        let deadline = original_timeout_ms.map(|ms| self.now_ms + f64::from(ms));
        self.faults
            .count_hold_hit(&rule_prefix, rule_method.as_deref());
        self.log(format!(
            "fetch held (driver fault): {}",
            super::super::faults::Faults::log_url(&req.request.url)
        ));
        self.clock.held_fetches.push(HeldFetch {
            req,
            rule_prefix,
            rule_method,
            original_timeout_ms,
            deadline,
        });
    }

    pub(in crate::runner) fn is_held_fetch(&self, ticket: u64) -> bool {
        self.clock
            .held_fetches
            .iter()
            .any(|h| h.req.ticket == ticket)
    }

    fn is_live_held_fetch(&self, ticket: u64) -> bool {
        self.holds(ticket) && !self.module_aborts.contains(&ticket)
    }

    pub(in crate::runner) fn remove_held_fetch(&mut self, ticket: u64) -> bool {
        let before = self.clock.held_fetches.len();
        self.clock.held_fetches.retain(|h| h.req.ticket != ticket);
        self.clock.held_fetches.len() != before
    }

    pub(in crate::runner) fn prune_held_fetches(&mut self) {
        if !self.clock.held_fetches.is_empty() {
            let mut held = std::mem::take(&mut self.clock.held_fetches);
            held.retain(|h| self.is_live_held_fetch(h.req.ticket));
            self.clock.held_fetches = held;
        }
    }

    pub(in crate::runner) fn held_fetch_parked_count(
        &self,
        prefix: &str,
        method: Option<&str>,
    ) -> u32 {
        self.clock
            .held_fetches
            .iter()
            .filter(|h| {
                self.is_live_held_fetch(h.req.ticket)
                    && exact_grants::same_fault_prefix(&h.rule_prefix, prefix)
                    && h.rule_method.as_deref() == method
            })
            .count() as u32
    }

    /// Earliest virtual timeout deadline among live parked fetches. Excluded
    /// from `data_timer_due_ms()` so `clock settle` never advances past it,
    /// while explicit `clock +<ms>` walks to it in chronological order.
    pub(super) fn held_fetch_due_ms(&self) -> Option<f64> {
        self.clock
            .held_fetches
            .iter()
            .filter(|h| self.is_live_held_fetch(h.req.ticket))
            .filter_map(|h| h.deadline)
            .reduce(f64::min)
    }

    pub(super) fn fire_held_fetch_timeouts(
        &mut self,
        at: f64,
        receipts: &mut Vec<Timed>,
    ) -> Result<bool, RunnerError> {
        let mut fired = false;
        while let Some((i, _)) = self
            .clock
            .held_fetches
            .iter()
            .enumerate()
            .filter(|(_, h)| h.deadline.is_some_and(|d| d <= at))
            .min_by(|(_, a), (_, b)| a.deadline.unwrap().total_cmp(&b.deadline.unwrap()))
        {
            let h = self.clock.held_fetches.remove(i);
            if !self.is_live_held_fetch(h.req.ticket) {
                continue;
            }
            let ms = h.original_timeout_ms.unwrap_or(0);
            self.faults
                .count_hold_timeout(&h.rule_prefix, h.rule_method.as_deref());
            self.fault_failed(h.req.ticket);
            self.log(format!(
                "fetch timed out while held (driver fault): {}",
                super::super::faults::Faults::log_url(&h.req.request.url)
            ));
            let outcome = Outcome::Failed {
                kind: FailureKind::Timeout,
                message: format!("the request timed out after {ms} ms"),
            };
            if let Some(receipt) = self.fulfill_measured(h.req.ticket, outcome, None)? {
                receipts.push(Timed {
                    at_ms: self.now_ms,
                    receipt,
                });
            }
            fired = true;
        }
        Ok(fired)
    }

    /// Disarm matching `hold fetch` rule(s) and re-enqueue matching parked
    /// fetches in FIFO issue order against the current fault table, preserving
    /// each fetch's remaining deadline from its original issue time.
    pub(crate) fn release_held_fetches(
        &mut self,
        prefix: &str,
        method: Option<&str>,
    ) -> Result<Advanced, String> {
        if prefix.is_empty() || prefix.contains(['\t', '\r', '\n']) {
            return Err("release fetch needs a URL prefix without tabs or newlines".into());
        }
        let method = method.map(check_hold_method).transpose()?;
        self.hear_aborted();
        self.prune_held_fetches();
        let disarmed = self.faults.disarm_hold(prefix, method.as_deref());
        let held = std::mem::take(&mut self.clock.held_fetches);
        let mut kept = Vec::with_capacity(held.len());
        let mut released = Vec::new();
        for h in held {
            let matches = (exact_grants::same_fault_prefix(&h.rule_prefix, prefix)
                || url_starts_with_prefix(&h.req.request.url, prefix))
                && method
                    .as_deref()
                    .is_none_or(|m| h.req.request.method.eq_ignore_ascii_case(m));
            if matches {
                released.push(h);
            } else {
                kept.push(h);
            }
        }
        self.clock.held_fetches = kept;
        if !disarmed && released.is_empty() {
            return Err(format!(
                "release fetch {prefix:?} matched no armed hold or parked fetch"
            ));
        }
        let mut receipts = Vec::new();
        let mut error = None;
        for mut h in released {
            if !self.is_live_held_fetch(h.req.ticket) {
                continue;
            }
            if let Some((next_prefix, next_method)) = self
                .faults
                .match_hold(&h.req.request.url, &h.req.request.method)
            {
                self.faults
                    .count_hold_hit(&next_prefix, next_method.as_deref());
                h.rule_prefix = next_prefix;
                h.rule_method = next_method;
                self.clock.held_fetches.push(h);
                continue;
            }
            if let Some(deadline) = h.deadline {
                let remaining = deadline - self.now_ms;
                if remaining <= 0.0 {
                    let ms = h.original_timeout_ms.unwrap_or(0);
                    self.faults
                        .count_hold_timeout(&h.rule_prefix, h.rule_method.as_deref());
                    self.fault_failed(h.req.ticket);
                    self.log(format!(
                        "fetch timed out while held (driver fault): {}",
                        super::super::faults::Faults::log_url(&h.req.request.url)
                    ));
                    let outcome = Outcome::Failed {
                        kind: FailureKind::Timeout,
                        message: format!("the request timed out after {ms} ms"),
                    };
                    match self.fulfill_measured(h.req.ticket, outcome, None) {
                        Ok(Some(receipt)) => receipts.push(Timed {
                            at_ms: self.now_ms,
                            receipt,
                        }),
                        Ok(None) => {}
                        Err(e) => {
                            error.get_or_insert(e);
                        }
                    }
                    continue;
                }
                h.req.request.timeout_ms =
                    Some(remaining.ceil().clamp(1.0, f64::from(u32::MAX)) as u32);
            }
            self.requests.push(h.req);
        }
        Ok(Advanced {
            receipts,
            now_ms: self.now_ms,
            error,
            stopped_on_request: false,
            needs_apply: false,
        })
    }
}
