use super::*;

impl<D: DataSource> Host<D> {
    /// Fulfill ready replies (coalescing consecutive keyed resource family
    /// answers into one commit, and keeping plain replies per-transaction per
    /// LLP 1162 D3), then present one batch. A returned error ends fulfillment;
    /// prior transactions stand.
    pub fn fulfill_all(
        &mut self,
        outcomes: impl IntoIterator<Item = crate::executor::pump::Completion>,
        now_ms: f64,
    ) -> String {
        let mut outcomes = outcomes.into_iter();
        self.fulfill_ready(|_| outcomes.next(), now_ms)
    }

    pub(crate) fn fulfill_ready(
        &mut self,
        next: impl FnMut(&mut Runner<D>) -> Option<crate::executor::pump::Completion>,
        now_ms: f64,
    ) -> String {
        self.now_ms = now_ms.max(self.now_ms);
        let (batch, intersect_error, announced, failed) = if self.holds_told.quit_drain {
            // During close/quit drain, deliver in-flight replies without running
            // unrelated intersection observers or announced device/module actions.
            (Batch::new(), None, Vec::new(), None)
        } else {
            // Native blocks and covers arrive after the previous batch was applied.
            // Diagnose that layout before any reply changes the tree again.
            self.journal_route_overflow();
            // Sample the presented batch's authored scroll before this pump changes geometry.
            let (batch, intersect_error) = self.intersect_round(Batch::new(), None);
            // Announced topics first: what the device said before these replies.
            let (announced, failed) = self.runner.apply_announced();
            (batch, intersect_error, announced, failed)
        };
        let mut error = failed.map(|e| format!("{e:?}"));
        let mut receipts: Vec<Timed> = announced
            .into_iter()
            .map(|receipt| Timed {
                at_ms: self.now_ms,
                receipt,
            })
            .collect();
        let fulfilled = self.runner.fulfill_batch(next, |_| false);
        if let Some(preloads) = self.preloads.as_ref() {
            for ticket in fulfilled.committed_tickets {
                self.preload_content.extend(preloads.fulfilled(ticket));
            }
        }
        for receipt in fulfilled.receipts {
            receipts.push(Timed {
                at_ms: self.now_ms,
                receipt,
            });
        }
        if let Some(e) = fulfilled.error {
            error = Some(format!("{e:?}"));
        }
        // Lay out only what the commits move: blocks and covers, which move the tree too, lay out as they arrive
        self.in_inert_entry(|host| host.commit_into(&receipts, error.or(intersect_error), batch))
    }
}
