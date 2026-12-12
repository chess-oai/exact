//! Layout transition on the painted hosts (Linux, Windows and Android's
//! reader), and their refusal of exit animation (LLP 1063).
//!
//! A node with a `-exact-layout-transition` has its laid-out box in its parent
//! (`Kernel::layout_box`) observed as `Property::Layout` after every layout;
//! the engine's transition rules apply. What it shows against the laid-out
//! box is an offset, which the painter applies outermost, and a size
//! difference, which only its surface and the clip on its children take, from
//! the box's top-left corner (`Presented::layout`), so a moving parent carries
//! its children and nothing is laid out per frame. A node that gains the row is
//! seeded with the box it had before the commit's layout, so its first move
//! after gaining it animates.
//!
//! Exit animation is refused here: this painter reads the live kernel tree
//! every frame, and a destroyed node is not in it, so there is nothing to
//! keep painting. A removed node leaves at once and the journal says so.
//!
//! Desktop Linux refuses shared-element flights (LLP 1013.000): an arriver
//! appears in place. Android's reader retains live subtrees (`flights.rs`).

use super::*;
use exact_kernel::motion::LayoutMotion;

/// What the host keeps for layout transitions.
#[derive(Debug, Default)]
pub(super) struct Presence {
    /// Nodes declaring a layout transition.
    pub(super) layout: LayoutMotion,
    /// Whether the refusal of exit animation is in the journal.
    refused: bool,
    /// Whether the refusal of shared-element flights is.
    refused_flights: bool,
    /// A resize lays out next: positions are taken, not animated.
    pub(super) snap: bool,
    /// The next `observe_layout` is for a host's fact, not an app's commit
    /// (an inset, the text size, a picture's size): a box it finds moved
    /// takes its place unless it is moving already, as on the web, where a
    /// layout transition plays only what a commit moved.
    pub(super) unauthored: bool,
}

impl<D: DataSource> Host<D> {
    /// Which nodes declare a layout transition, after a commit and before
    /// its layout; and the refusal, the first time a node leaves with an exit.
    pub(super) fn track_presence(&mut self, receipts: &[Timed]) {
        for t in receipts {
            if !t.receipt.exits.is_empty() && !self.presence.refused {
                self.presence.refused = true;
                self.log(format!("-exact-exit-animation: refused on {} (LLP 1063): the painter reads the live tree, so a removed node leaves at once; keep it mounted and fade it on a leaving state instead", crate::agent::HOST_NAME));
            }
            if !t.receipt.handoffs.is_empty()
                && !self.flights.enabled
                && !self.presence.refused_flights
            {
                self.presence.refused_flights = true;
                self.log(format!("shared element: flights are not drawn on {} (LLP 1013.000); an arriver appears in place", crate::agent::HOST_NAME));
            }
            let retired =
                self.presence
                    .layout
                    .seed(self.runner.kernel(), &t.receipt, &mut self.engine);
            self.retire_layout(retired);
        }
    }

    /// An agent's jump to `to`, stopping after a timer that sends
    /// ([`exact_runner::Runner::advance_until_request`]). The engine hears
    /// each commit of a jump at its timer's due time (LLP 1002 D3), but the
    /// kernel holds only the jump's last tree, laid out at its end: a box a
    /// timer moved inside the jump would start its layout transition there.
    /// While a node declares a layout transition, the jump lays out at each
    /// due time, as real frames would; only a request stops it short of `to`,
    /// so these stops spend none of the agent's request stops.
    pub(crate) fn advance_in_layout_steps(&mut self, to: f64) -> (Option<String>, bool, bool) {
        if self.presence.layout.is_empty() {
            let a = self.runner.advance_until_request(to);
            let (stopped, needs_apply) = (a.stopped_on_request, a.needs_apply);
            return (self.advanced(a).0, stopped, needs_apply);
        }
        let mut error = None;
        let mut stopped_on_request = false;
        let mut needs_apply = false;
        for _ in 0..LAYOUT_STOPS {
            let due = self.runner.timer_due_ms().unwrap_or(to);
            let step = due.max(self.runner.now_ms()).min(to);
            let a = self.runner.advance_until_request(step);
            // A commit that sent stops the jump: the next send would drop
            // its reply (LLP 1016 D5).
            stopped_on_request = a.stopped_on_request;
            needs_apply = a.needs_apply;
            let stopped = a.error.is_some() || a.stopped_on_request || a.needs_apply || step >= to;
            error = error.or(self.advanced(a).0);
            if stopped || self.presence.layout.is_empty() {
                break;
            }
        }
        (error, stopped_on_request, needs_apply)
    }

    /// [`Host::set_intrinsics`], also reporting whether layout moved any box.
    pub(crate) fn set_intrinsics_changed(
        &mut self,
        sizes: impl IntoIterator<Item = (ViewId, Option<(f32, f32)>)>,
    ) -> (Option<String>, bool) {
        let mut error = None;
        let mut changed = false;
        for (view, size) in sizes {
            match self.runner.kernel_mut().set_intrinsic_size(view, size) {
                Ok(owed) => changed |= owed,
                Err(e) => error = error.or(Some(format!("intrinsic: {e:?}"))),
            }
        }
        let mut laid = false;
        if changed {
            match self.layout_unauthored() {
                Ok(moved) => laid = moved,
                Err(e) => error = error.or(Some(e)),
            }
        }
        (error, laid)
    }

    /// Lay out again for a host's fact and observe it: a box it moved takes
    /// its place unless it is moving already.
    pub(crate) fn layout_unauthored(&mut self) -> Result<bool, String> {
        self.presence.unauthored = true;
        let laid = self.layout();
        self.observe_layout();
        if self.restated_motion {
            self.present();
        }
        laid
    }

    /// Observe every tracked node's box, after a layout.
    pub(super) fn observe_layout(&mut self) {
        let snap = std::mem::take(&mut self.presence.snap);
        let unauthored = std::mem::take(&mut self.presence.unauthored);
        let (kernel, layout) = (self.runner.kernel(), &mut self.presence.layout);
        let retired = if unauthored && !snap {
            layout.observe_all_unauthored(kernel, &mut self.engine)
        } else {
            layout.observe_all(kernel, &mut self.engine, snap)
        };
        self.retire_layout(retired);
    }

    fn retire_layout(&mut self, retired: Vec<NodeKey>) {
        for key in retired {
            if let Some(p) = self.keys.get(&key).and_then(|v| self.presented.get_mut(v)) {
                p.layout = Presented::IDENTITY.layout;
            }
        }
    }
}

/// The most layout stops one agent call makes: a frame task's every frame
/// across ten minutes. The agent's loop calls again past it.
const LAYOUT_STOPS: usize = 60 * 60 * 10;
