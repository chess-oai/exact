use super::*;

impl<D: DataSource> Host<D> {
    /// Fulfill ready replies (coalescing consecutive keyed resource family
    /// answers into one commit, and keeping plain replies per-transaction per
    /// LLP 1162 D3), then lay out once. A returned error ends fulfillment;
    /// prior transactions stand.
    pub fn fulfill_all(
        &mut self,
        outcomes: Vec<crate::executor::pump::Completion>,
        now_ms: f64,
    ) -> Option<String> {
        let mut outcomes = outcomes.into_iter();
        self.fulfill_ready(|_| outcomes.next(), now_ms, false)
    }

    pub(crate) fn fulfill_ready(
        &mut self,
        next: impl FnMut(&mut Runner<D>) -> Option<crate::executor::pump::Completion>,
        now_ms: f64,
        yield_removed: bool,
    ) -> Option<String> {
        self.now_ms = now_ms.max(self.now_ms);
        // Announced topics first: what the device said before these replies.
        let (announced, failed) = self.runner.apply_announced_yielding(yield_removed);
        let mut error = failed.map(|e| format!("{e:?}"));
        let mut receipts: Vec<Timed> = announced
            .into_iter()
            .map(|receipt| Timed {
                at_ms: self.now_ms,
                receipt,
            })
            .collect();
        if !(yield_removed && self.has_focus_yield()) {
            let batch = self.runner.fulfill_batch(next, |runner| {
                yield_removed
                    && (runner.kernel().has_removed_focus()
                        || runner.kernel().has_autofocus_yield()
                        || (runner.kernel().watching_focus() && runner.has_focus_command()))
            });
            for receipt in batch.receipts {
                receipts.push(Timed {
                    at_ms: self.now_ms,
                    receipt,
                });
            }
            if let Some(e) = batch.error {
                error = Some(format!("{e:?}"));
            }
        }
        self.commit(&receipts, error)
    }
}
