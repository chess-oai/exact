//! The platform's own Back and Forward on the host (LLP 1115 D5; LLP
//! 1115.001 D6; LLP 1115.000 D5.5): the router's `back` or `go`, written by
//! the runner as one commit.
use super::*;
use exact_runner::runner::NativeNavigation;

impl<D: DataSource> Host<D> {
    /// The platform's own Back from the selected visit `id`, at `now_ms`:
    /// what a route with no authored Back control gets under a navigation
    /// root with no `navigate` handler ([`Runner::host_back`]). Whether the
    /// router popped: `false` when `id` is not the selected top, or is its
    /// stack's root. A refused commit is the error, and the tree is
    /// untouched.
    pub fn host_back(&mut self, id: u64, now_ms: f64) -> Result<bool, String> {
        self.now_ms = now_ms.max(self.now_ms);
        match self.runner.host_back(id) {
            Ok(Some(receipt)) => {
                let at_ms = self.now_ms;
                match self.commit(&[Timed { at_ms, receipt }], None) {
                    None => Ok(true),
                    Some(error) => Err(error),
                }
            }
            Ok(None) => Ok(false),
            Err(e) => Err(format!("host back: {e:?}")),
        }
    }

    /// The router as a boot at `location` makes it ([`Runner::host_launch`]),
    /// at `now_ms`. `false` when no route matches the location.
    pub fn host_launch(&mut self, location: &str, now_ms: f64) -> Result<bool, String> {
        self.now_ms = now_ms.max(self.now_ms);
        match self.runner.host_launch(location) {
            Ok(Some(receipt)) => {
                let at_ms = self.now_ms;
                match self.commit(&[Timed { at_ms, receipt }], None) {
                    None => Ok(true),
                    Some(error) => Err(error),
                }
            }
            Ok(None) => Ok(false),
            Err(e) => Err(format!("host launch: {e:?}")),
        }
    }

    /// Native Forward through the root's handler or the runner's own `go`.
    /// Timers run before the delivery acquires its Forward direction.
    pub fn host_forward(&mut self, root: ViewId, now_ms: f64) -> Option<String> {
        self.now_ms = now_ms.max(self.now_ms);
        let a = self
            .runner
            .host_navigation_at(NativeNavigation::Forward(root), self.now_ms);
        self.acts.dispatch_focus_yield |= a.needs_apply && self.has_focus_yield();
        self.commit(&a.receipts, a.error.map(|e| format!("host forward: {e:?}")))
    }

    /// System Back through the navigation root's `navigate` handler or direct
    /// pop (LLP 1115 D5), keeping the visit identity so a top visit sharing the
    /// destination URL still pops to the visit beneath `from`.
    pub(crate) fn host_back_navigate(
        &mut self,
        root: ViewId,
        from: u64,
        now_ms: f64,
    ) -> Option<String> {
        self.now_ms = now_ms.max(self.now_ms);
        let a = self.runner.host_navigation_at(
            NativeNavigation::Back {
                root,
                from: Some(from),
                to: None,
                acted: false,
            },
            self.now_ms,
        );
        self.acts.dispatch_focus_yield |= a.needs_apply && self.has_focus_yield();
        self.commit(
            &a.receipts,
            a.error.map(|e| format!("host back navigate: {e:?}")),
        )
    }

    /// Android Back to the first declared tab through the root's `navigate`
    /// handler or the runner's `select` (LLP 1115.001 D6).
    pub(crate) fn host_tab_back(&mut self, root: ViewId, from: u64, now_ms: f64) -> Option<String> {
        self.now_ms = now_ms.max(self.now_ms);
        let a = self
            .runner
            .host_navigation_at(NativeNavigation::BackToFirstTab { root, from }, self.now_ms);
        self.acts.dispatch_focus_yield |= a.needs_apply && self.has_focus_yield();
        self.commit(
            &a.receipts,
            a.error.map(|e| format!("host tab back: {e:?}")),
        )
    }
}
