//! Drags from outside the app over the displayed tree: files, plain text and
//! a link (LLP 1069.010 D1, LLP 1094.001 D1).
mod hover;

use super::*;
use exact_kernel::NodeKey;
use exact_plan::EventKind;
use exact_runner::{DropEvent, KeyModifiers};
use std::path::PathBuf;

/// A drag's edge band (points), its speed (points a second) and the most
/// time one step catches up (seconds), as the reorder's (LLP 1094 D7,
/// `group.rs`), for a drag held near a scroller's edge (LLP 1094.000 D15).
const EDGE_BAND: f32 = 32.;
const EDGE_SPEED: f32 = 720.;
const EDGE_CATCH_UP: f64 = 0.032;

/// The events a node in the hover's chain hears (LLP 1094.001 D2, LLP
/// 1094.000 D18).
const HOVER: [EventKind; 3] = [
    EventKind::Dragenter,
    EventKind::Dragover,
    EventKind::Dragleave,
];

/// What a drag drops: files by path, minted as `doc:` handles when they are
/// delivered, its plain text and its first link that is not a file, each
/// empty when it carries none.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Dropped {
    /// The dropped files, in the order the platform gave them.
    pub paths: Vec<PathBuf>,
    /// The drag's plain text.
    pub text: String,
    /// The drag's first link that is not a file.
    pub url: String,
}

/// What became of a drop when it landed (LLP 1094.002 D6).
enum Landing {
    /// The node that took it.
    Taken(ViewId),
    /// The target the release chose took no drop once its `dragenter` ran, or is gone.
    Refused,
    /// No target, nothing that arrived, or a handler that failed.
    Missed,
}

impl Landing {
    fn taken(self) -> Option<ViewId> {
        match self {
            Landing::Taken(t) => Some(t),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct DragIn {
    /// The nodes under the drag that hear `dragenter` or `dragleave`,
    /// innermost first.
    chain: Vec<Member>,
    /// Whether a drag is over the window at `point`, even where no node
    /// hears drags.
    over: bool,
    point: (f32, f32),
    held: KeyModifiers,
    /// The drops released whose items have yet to arrive (`drop_released`).
    pending: Vec<Pending>,
    /// The enters and leaves decided and not yet sent, in order. Each is
    /// recorded before any handler runs, and sent only while its node is
    /// still the one it was decided for (`drag_renewed`) and, for an enter,
    /// still hears drags.
    outbox: std::collections::VecDeque<Sent>,
    /// The last pending drop's number, kept across a new plan so that no
    /// copy that arrives late lands on a drop of the new one.
    last: u32,
    /// While a drop is released behind earlier ones (`claim_drop_behind`),
    /// the newest of them: what is queued meanwhile waits for them to land.
    behind: Option<u32>,
    /// An adapter is securing the pending reads. No release callback may run yet.
    claiming: bool,
    /// Whether the drag is the platform's, which the host reports: only it
    /// scrolls a scroller it is held near (LLP 1094.000 D15), not the
    /// agent's `dragenter`, which holds still until the next step.
    native: bool,
    /// The scroller the drag scrolls where it was last found, its axis and
    /// its speed, and the time of its last step.
    edge: Option<(ViewId, bool, f32)>,
    edge_clock: Option<f64>,
    /// A scroll or motion moved what is under the drag: it is found again
    /// at a display frame once the picture the hit test reads was rendered
    /// after `moved`, the `boxes_serial` of the first move no found picture
    /// shows, and again for `moved_last`, the latest's, while one keeps
    /// coming (LLP 1094.000 D15, D18).
    refind: bool,
    moved: u64,
    moved_last: u64,
    /// A commit landed while the drag was over the window: the drag is
    /// found again once the painted picture shows the kernel at this epoch.
    committed: Option<u64>,
    /// A frame's look is owed (LLP 1094.000 D18): the drag moved or its
    /// offer changed, a scroll, motion or a commit moved what is under it,
    /// or an enter went out, while a node in the window hears `dragover`.
    look: bool,
    /// What the drag offers, as its host's last report gave it, which the
    /// look answers from (LLP 1094.000 D18).
    offer: Offer,
    /// The host reported the drag's exit, which it ends on a later turn
    /// (Android, whose exit from the page view may be the drag moving onto
    /// a hosted field): the host looks no more until the drag is reported
    /// again, and the chain keeps its visits until it leaves.
    paused: bool,
    /// The paths, text and link of the agent's drag held over the window,
    /// which a `dragenter` of the same moves (LLP 1094.000 D18).
    agent: Option<Dropped>,
    /// The lifts under way, heard at their source (LLP 1094.000 D16), and
    /// the last lift's number, kept across a new plan as `last` is.
    pub(super) lifting: Vec<super::drag_source::Lifting>,
    pub(super) lifts: u32,
}

/// A node under the drag, and whether it heard the drag's `dragenter`: one
/// a pending drop is over has not, until that drop lands or this drag drops
/// (LLP 1094.001 D2). `over` is the last `dragover` record it heard on this
/// visit, which the next must differ from (LLP 1094.000 D18).
#[derive(Clone, Copy, PartialEq)]
struct Member {
    key: NodeKey,
    entered: bool,
    heard: bool,
    exit: Option<ExitVisit>,
    over: Option<Over>,
}

#[derive(Clone, Copy, PartialEq)]
struct ExitVisit {
    view: ViewId,
    root: NodeKey,
    record: Record,
}

/// What a drag offers: whether it carries files, which decides whether an
/// Android field keeps it (LLP 1094.001 D5), and whether its source allows
/// a copy, the one operation a drop here takes.
#[derive(Clone, Copy, PartialEq)]
struct Offer {
    files: bool,
    copy: bool,
}

/// A host that reports no offer allows a copy, as Android's drags all do.
impl Default for Offer {
    fn default() -> Self {
        Offer {
            files: false,
            copy: true,
        }
    }
}

/// A `dragover`'s record, compared whole: the offsets, the point from the
/// viewport, the modifiers and the host's answer for the node there.
#[derive(Clone, Copy, PartialEq)]
struct Over {
    offset: (f64, f64),
    client: (f64, f64),
    held: KeyModifiers,
    copy: bool,
}

/// An enter or a leave to send, with its record's point and modifiers, for
/// the drag under way (`drop` none) or for pending drop `drop`; held, with
/// what is queued after it, while a pending drop numbered `after` or lower
/// has not landed. `record` is its offsets and viewport point, taken as the
/// flush that sends it begins (`drag_flush`).
struct Sent {
    key: NodeKey,
    kind: EventKind,
    point: (f32, f32),
    held: KeyModifiers,
    drop: Option<u32>,
    after: Option<u32>,
    record: Option<Record>,
    retiring: Option<ExitVisit>,
    /// A release can close a visit already heard even while earlier drops hold other enters.
    release_leave: bool,
}

impl DragIn {
    /// A new plan's tracker: its views are new, so no drop or drag is over
    /// them yet.
    pub(super) fn reset(&mut self) {
        *self = DragIn {
            last: self.last,
            lifts: self.lifts,
            ..Default::default()
        };
    }

    fn send(
        &mut self,
        key: NodeKey,
        kind: EventKind,
        at: ((f32, f32), KeyModifiers),
        drop: Option<u32>,
    ) {
        let (point, held) = at;
        self.outbox.push_back(Sent {
            key,
            kind,
            point,
            held,
            drop,
            after: self.behind,
            record: None,
            retiring: None,
            release_leave: false,
        });
    }

    /// `key` heard no enter of the drag under way, or of pending drop
    /// `drop`, after all, so it hears no leave of that one either; another's
    /// is still owed.
    fn unentered(&mut self, key: NodeKey, drop: Option<u32>, mut discard: impl FnMut(ViewId)) {
        let visit = match drop {
            None => self.chain.iter_mut().find(|m| m.key == key),
            Some(id) => self
                .pending
                .iter_mut()
                .find(|p| p.id == id)
                .and_then(|p| p.visit.as_mut())
                .filter(|m| m.key == key),
        };
        if let Some(visit) = visit {
            visit.entered = false;
        }
        self.outbox.retain(|s| {
            let canceled = s.key == key && s.drop == drop && s.kind == EventKind::Dragleave;
            if let Some(exit) = s.retiring.filter(|_| canceled) {
                discard(exit.view);
            }
            !canceled
        });
    }
}

/// A synchronous drop can hold its own leaves even while other drops are pending.
fn waits(pending: &[Pending], sent: &Sent) -> bool {
    sent.after
        .is_some_and(|after| pending.iter().any(|p| p.id <= after))
        || (sent.kind == EventKind::Dragleave
            && sent
                .drop
                .is_some_and(|id| pending.iter().any(|p| p.id == id && p.synchronous)))
}

/// A drop released before its items arrived: its target (none once the
/// target is a new mount, LLP 1078), its release record and the taker's
/// hover visit. Only the taker can still be owed a leave (LLP 1094.001 D2).
struct Pending {
    id: u32,
    target: Option<NodeKey>,
    offsets: (f64, f64),
    /// The release's point from the viewport (LLP 1094.000 D18).
    client: (f64, f64),
    point: (f32, f32),
    held: KeyModifiers,
    visit: Option<Member>,
    synchronous: bool,
}

/// A record's offsets and viewport point, `None` for a node with no box.
type Record = Option<((f64, f64), (f64, f64))>;

impl<D: DataSource> Presenter<D> {
    /// The drag is at `point`: the nodes under it hear their enters and
    /// leaves, then the innermost node that takes a drop there, if any, is
    /// what a host shows its copy feedback for.
    pub fn drag_over(&mut self, point: (f32, f32), held: KeyModifiers) -> Option<ViewId> {
        // A host that asks again at the same point (Linux's turn, Windows' repeated `DragOver`) owes no look
        let moved = !self.drag_in.over
            || self.drag_in.paused
            || self.drag_in.point != point
            || self.drag_in.held != held;
        self.drag_in.native = true;
        self.drag_in.paused = false;
        self.drag_in.agent = None;
        let target = self.drag_hover(point, held);
        if moved {
            self.drag_owes_look();
        }
        target
    }

    /// The host reported the drag's exit, which it ends on a later turn: no
    /// look and no frame of the drag until it is reported again.
    pub fn drag_paused(&mut self) {
        if self.drag_in.over {
            self.drag_in.paused = true;
            self.drag_in.look = false;
        }
    }

    /// The frame's look is owed, while the drag is over the window and a
    /// node in it hears `dragover`.
    fn drag_owes_look(&mut self) {
        if self.drag_in.over && !self.drag_in.paused {
            self.drag_in.look |= self.host.runner().hears_any(&[EventKind::Dragover]);
        }
    }

    /// Something under a drag moved (a scroll, motion): while a node in the
    /// window hears `dragover`, the drag is found again on the next frame,
    /// once the picture shows the move.
    pub(super) fn drag_moved(&mut self) {
        if self.drag_in.over
            && !self.drag_in.paused
            && self.host.runner().hears_any(&[EventKind::Dragover])
        {
            if !self.drag_in.refind {
                self.drag_in.moved = self.boxes_serial;
            }
            self.drag_in.moved_last = self.boxes_serial;
            self.drag_in.refind = true;
        }
    }

    /// `drag_over` for a drag the agent makes, which scrolls nothing.
    fn drag_hover(&mut self, point: (f32, f32), held: KeyModifiers) -> Option<ViewId> {
        // The platform's answer comes from the declarations before any action runs (LLP 1094.000 D16, D18)
        let hit = self.drag_at(point, held);
        let target = self.drop_target(hit);
        self.drag_flush();
        target
    }

    /// Whether a node under the drag at its last reported point takes it now,
    /// asking nothing more of it: a host's feedback after a commit (Linux).
    pub fn drag_takes(&mut self) -> bool {
        self.drag_in.over && {
            let hit = self.drag_hit(self.drag_in.point);
            self.drop_target(hit).is_some()
        }
    }

    /// What the drag over the window offers, as its host's report gives it:
    /// whether it carries files (an Android field keeps a drag of text or a
    /// link, LLP 1094.001 D5) and whether its source allows a copy, which
    /// `dragover`'s answer reads (LLP 1094.000 D18).
    pub fn drag_offer(&mut self, files: bool, copy: bool) {
        let offer = Offer { files, copy };
        if self.drag_in.offer != offer {
            self.drag_in.offer = offer;
            self.drag_owes_look();
        }
    }

    /// The scroller the drag scrolls, its axis and its speed, while it is
    /// over the window (LLP 1094.000 D15).
    pub(super) fn drag_edge(&self) -> Option<(ViewId, bool, f32)> {
        self.drag_in.edge.filter(|_| self.drag_in.over)
    }

    /// Whether the drag is held near the edge of a scroller it scrolls, as
    /// Windows marks it (`DROPEFFECT_SCROLL`).
    pub fn drag_scrolls(&self) -> bool {
        self.drag_edge().is_some()
    }

    /// Whether a drag is over the window.
    pub(super) fn drag_over_window(&self) -> bool {
        self.drag_in.over
    }

    /// Whether a drag needs a frame: it is held near an edge, or the last
    /// step's move is yet to be found under it.
    pub(super) fn drag_needs_frame(&self) -> bool {
        self.drag_in.over
            && !self.drag_in.paused
            && (self.drag_in.edge.is_some()
                || self.drag_in.refind
                || self.drag_in.committed.is_some()
                || self.drag_in.look)
    }

    /// A frame of a drag over the window (LLP 1094.000 D15). After a step,
    /// the drag is found again at its point on the picture that shows the
    /// move, so the nodes there hear their enters and leaves and the host
    /// learns what takes it; then the scroller it is near moves on at
    /// `EDGE_SPEED`, by at most `EDGE_CATCH_UP` since the last step.
    pub(super) fn tick_drag_edge(&mut self, now: f64, display: bool) {
        // A drag's frame is a display frame: the Canvas reader's input turns between them leave it waiting
        if !self.drag_in.over || self.drag_in.paused || !display {
            return;
        }
        let (point, held) = (self.drag_in.point, self.drag_in.held);
        // A commit's picture may not be shown yet: while one is on its way, the request to look again stays; with
        // none coming (a paint that failed), the drag is found again on the picture there is, rather than waiting
        let shown = self.drag_in.committed.is_some_and(|epoch| {
            self.hit_epoch().is_some_and(|shown| shown >= epoch) || !self.picture_coming()
        });
        if shown {
            self.drag_in.committed = None;
        }
        // A move is found once the picture the hit test reads shows it, or when none is coming (a paint that failed)
        let none_coming = !self.picture_coming();
        let moved = self.drag_in.refind && (self.hit_after(self.drag_in.moved) || none_coming);
        if moved {
            // A later move the picture does not show yet is found at a later frame, on each newer picture until one
            // shows the latest
            self.drag_in.refind = !(self.hit_after(self.drag_in.moved_last) || none_coming);
            self.drag_in.moved = self.hit_serial();
        }
        if moved || shown {
            self.drag_at(point, held);
            self.drag_owes_look();
        }
        self.drag_look();
        // What the drag may scroll is found on this frame's picture, after any enter it heard ran: a commit, or a
        // handler that made the scroller inert or took the last listener away, may have changed it
        if self.drag_in.native {
            self.drag_in.edge = self.drag_edge_at(point);
        }
        let Some((id, vertical, speed)) = self.drag_edge() else {
            self.drag_in.edge_clock = None;
            return;
        };
        let dt = self.drag_in.edge_clock.replace(now).map_or(0., |last| {
            ((now - last) / 1000.).clamp(0., EDGE_CATCH_UP) as f32
        });
        let limits = self.collection_scroll_limits();
        let Some(s) = self.scroller(id, &limits) else {
            self.drag_in.edge = None;
            return;
        };
        let by = if vertical {
            (0., speed * dt)
        } else {
            (speed * dt, 0.)
        };
        if by == (0., 0.) {
            return;
        }
        let to = (s.offset.0 + by.0, s.offset.1 + by.1);
        self.restore_scroll_anchors();
        let moved =
            self.scroll_to_completion(id, to, super::scroll_end::Completion::DragEdge, Some(by));
        self.arm_scroll_anchors();
        if moved.is_some_and(|(_, movement)| movement != (0., 0.)) {
            self.publish_scroll();
            self.drag_in.refind = true;
        }
    }

    /// A commit landed: a platform's drag over the window is found again on
    /// the next frame, since what it may scroll, and the nodes under it, may
    /// have changed though it did not move (a timer that mounts the first
    /// `drop`, a scroller that grows under it).
    pub(super) fn drag_committed(&mut self) {
        // The agent's drag holds still, and is found again only where a node hears `dragover` (LLP 1094.000 D18)
        let found = self.drag_in.native || self.host.runner().hears_any(&[EventKind::Dragover]);
        if self.drag_in.over && !self.drag_in.paused && found {
            self.drag_in.committed = Some(self.host.kernel().epoch());
        }
    }

    /// The drag is over for the window: what it scrolled stops, and a later
    /// drag starts its clock again.
    fn drag_edge_ended(&mut self) {
        self.drag_in.native = false;
        self.drag_in.edge = None;
        self.drag_in.edge_clock = None;
        self.drag_in.refind = false;
        self.drag_in.committed = None;
        self.drag_in.look = false;
        self.drag_in.offer = Offer::default();
        self.drag_in.paused = false;
        self.drag_in.agent = None;
    }

    /// The scroller a drag at `point` scrolls (LLP 1094.000 D15): of the
    /// scrollers a reader's scroll there would move, innermost first and the
    /// page last (`scrollers_at`, which leaves out an axis an inner
    /// scroller's `overscroll-behavior` keeps and the page under an open
    /// surface), the first whose port, as far as it shows, holds the point
    /// within `EDGE_BAND` of an edge it can still move toward, vertically
    /// first, the nearer edge where the two bands meet; one a route covers,
    /// and a field, are passed over. None unless a node in the window hears
    /// `drop`, `dragenter`, `dragover` or `dragleave`.
    fn drag_edge_at(&mut self, point: (f32, f32)) -> Option<(ViewId, bool, f32)> {
        let kinds = [
            EventKind::Drop,
            EventKind::Dragenter,
            EventKind::Dragover,
            EventKind::Dragleave,
        ];
        if !self.host.runner().hears_any(&kinds) {
            return None;
        }
        let under = self.scrollers_at(point.0, point.1);
        under.chain.into_iter().find_map(|s| {
            // A field takes no drag on these hosts (LLP 1094.001 D2), so its text is no scroller here
            if s.id != super::scrollers::PAGE
                && (self.host.route_visibility(s.id).1 || self.brush.field_text.contains_key(&s.id))
            {
                return None;
            }
            let [x, y, w, h] = s.port;
            if point.0 < x || point.0 > x + w || point.1 < y || point.1 > y + h {
                return None;
            }
            // (a right-to-left scroller's offsets run from a negative minimum up to zero)
            [
                (
                    true,
                    s.axes.1,
                    point.1 - y,
                    y + h - point.1,
                    s.offset.1,
                    s.min.1,
                    s.max.1,
                ),
                (
                    false,
                    s.axes.0,
                    point.0 - x,
                    x + w - point.0,
                    s.offset.0,
                    s.min.0,
                    s.max.0,
                ),
            ]
            .into_iter()
            .filter(|axis| axis.1)
            .find_map(|(vertical, _, from_start, to_end, offset, min, max)| {
                // The nearer edge's band, then whether the scroller can move that way: a short port held near both
                // edges does not turn back at one
                let toward_end = match (from_start < EDGE_BAND, to_end < EDGE_BAND) {
                    (true, true) => to_end < from_start,
                    (back, on) if back || on => on,
                    _ => return None,
                };
                let travels = if toward_end {
                    offset < max
                } else {
                    offset > min
                };
                travels.then_some((
                    s.id,
                    vertical,
                    if toward_end { EDGE_SPEED } else { -EDGE_SPEED },
                ))
            })
        })
    }

    /// Cancel the drag, including when it leaves the window: the nodes under
    /// it hear their leave, and the enters it waited for are not sent.
    pub fn drag_left(&mut self) {
        self.drag_in.over = false;
        self.drag_edge_ended();
        self.drag_crossings(Vec::new());
        self.drag_flush();
    }

    /// The drag dropped at `point` where no node takes it, or a field took
    /// it: the nodes under it there hear the enters it waited for, then
    /// every one hears its leave (LLP 1094.001 D2).
    pub fn drag_dropped(&mut self, point: (f32, f32), held: KeyModifiers) {
        self.drag_at(point, held);
        self.drag_ended();
        self.drag_take_records(true);
        self.drag_flush();
    }

    /// Deliver what a drag drops once, its files in platform order, to the
    /// innermost node that takes a drop, a field's included: Exact's fields
    /// take no drag on this host (LLP 1094.001 D2). None, and a leave, when
    /// nothing takes it or nothing it carried arrived.
    pub fn dropped(
        &mut self,
        point: (f32, f32),
        held: KeyModifiers,
        dropped: &Dropped,
    ) -> Option<ViewId> {
        self.dropped_lift(point, held, dropped, None)
    }

    /// Deliver an in-hand payload, including one from a drag the app started.
    pub fn dropped_lift(
        &mut self,
        point: (f32, f32),
        held: KeyModifiers,
        dropped: &Dropped,
        lift: Option<u32>,
    ) -> Option<ViewId> {
        self.drop_now(point, held, dropped, lift).taken()
    }

    fn drop_now(
        &mut self,
        point: (f32, f32),
        held: KeyModifiers,
        dropped: &Dropped,
        lift: Option<u32>,
    ) -> Landing {
        let Some(id) = self.release_drop(point, held, lift, true) else {
            return Landing::Missed;
        };
        self.drop_landing(id, dropped)
    }

    /// Release the drag at `point` while the drops pending now are about to
    /// land, as a second drop on Linux ends their wait (LLP 1094.001 D8):
    /// this drop's target and records are taken now. New enters wait for those
    /// drops to land so their actions cannot clear what this drag drew.
    pub fn claim_drop_behind(
        &mut self,
        point: (f32, f32),
        held: KeyModifiers,
        lift: Option<u32>,
    ) -> Option<u32> {
        self.drag_in.behind = self.drag_in.pending.iter().map(|p| p.id).max();
        let id = self.claim_drop(point, held, lift);
        self.drag_in.behind = None;
        id
    }

    /// Release the drag at `point` before its items arrive, as Android's
    /// copies do (LLP 1094.001 D2): the innermost node that takes a drop
    /// there and its record become the drop's, which `drop_landed` delivers.
    /// The release sends any held enters and closes every visit but the
    /// taker's. The target and records are decided before any handler runs.
    /// Returns None when nothing takes the drop.
    #[cfg(test)]
    pub fn drop_released(&mut self, point: (f32, f32), held: KeyModifiers) -> Option<u32> {
        self.drop_released_lift(point, held, None)
    }

    /// [`Presenter::drop_released`] of a drag the host's drop side knows as
    /// the app's own lift `lift` (LLP 1094.000 D16), whose end then waits
    /// for this drop to land.
    #[cfg(test)]
    pub fn drop_released_lift(
        &mut self,
        point: (f32, f32),
        held: KeyModifiers,
        lift: Option<u32>,
    ) -> Option<u32> {
        let id = self.claim_drop(point, held, lift);
        self.finish_drop_release();
        id
    }

    /// Capture the release so the adapter can secure the reads before running its handlers.
    pub fn claim_drop(
        &mut self,
        point: (f32, f32),
        held: KeyModifiers,
        lift: Option<u32>,
    ) -> Option<u32> {
        assert!(
            !self.drag_in.claiming,
            "drop release is already being claimed"
        );
        self.drag_in.claiming = true;
        self.release_drop(point, held, lift, false)
    }

    /// Run release handlers once the adapter has requested the reads.
    pub fn finish_drop_release(&mut self) {
        // A plan replacement resets the tracker while an adapter is obtaining its read grant.
        if std::mem::take(&mut self.drag_in.claiming) {
            self.drag_flush();
        }
    }

    fn release_drop(
        &mut self,
        point: (f32, f32),
        held: KeyModifiers,
        lift: Option<u32>,
        synchronous: bool,
    ) -> Option<u32> {
        let hit = self.drag_point(point, held);
        let found = self.drop_target(hit).and_then(|t| {
            let key = self.host.kernel().node(t)?.key;
            let record = self.pointer_record(t, point.0, point.1, -1, 0)?;
            Some((
                key,
                (record.offset_x, record.offset_y),
                (record.client_x, record.client_y),
            ))
        });
        // Geometry can dispatch a caret reveal that renews a queued view.
        let crossing_start = self.drag_in.outbox.len();
        self.drag_crossings(self.drag_chain(hit));
        let Some((target, offsets, client)) = found else {
            self.drag_ended();
            self.drag_take_records(true);
            self.drag_flush();
            return None;
        };
        self.drag_in.over = false;
        self.drag_edge_ended();
        let mut chain = std::mem::take(&mut self.drag_in.chain);
        self.drag_in.last += 1;
        let id = self.drag_in.last;
        let crossings = self.drag_in.outbox.split_off(crossing_start);
        // A release can cross a sibling since the last hover. Its leave is part of the release too.
        for sent in &mut self.drag_in.outbox {
            if sent.drop.is_none() && chain.iter().any(|m| m.key == sent.key) {
                sent.drop = Some(id);
            }
        }
        let (enters, leaves): (Vec<_>, Vec<_>) = crossings
            .into_iter()
            .partition(|sent| sent.kind == EventKind::Dragenter);
        self.drag_in
            .outbox
            .extend(enters.into_iter().map(|mut sent| {
                sent.drop = Some(id);
                sent
            }));
        for m in chain.iter_mut().filter(|m| !m.entered) {
            m.entered = true;
            self.drag_in
                .send(m.key, EventKind::Dragenter, (point, held), Some(id));
        }
        self.drag_in
            .outbox
            .extend(leaves.into_iter().map(|mut sent| {
                sent.drop = Some(id);
                sent
            }));
        let mut visit = None;
        for mut m in chain {
            if m.key == target {
                debug_assert!(visit.is_none());
                if let Some(exit) = m.exit.take() {
                    self.host.runner_mut().discard_drag_visit(exit.view);
                }
                visit = Some(m);
            } else {
                self.drag_send_leave(m, (point, held), Some(id));
            }
        }
        // Its enters and leaves are measured now, though a drop it is released behind may hold their delivery
        self.drag_take_records(true);
        let target = Some(target);
        self.lift_drops(id, lift);
        self.drag_in.pending.push(Pending {
            id,
            target,
            offsets,
            client,
            point,
            held,
            visit,
            synchronous,
        });
        if synchronous {
            self.drag_flush();
        }
        Some(id)
    }

    /// The items of pending drop `id` arrived: its files, each a `Picked`
    /// record whose `path` is a minted `doc:` handle, its text and its link go
    /// to its target if that is still the same node and still takes a drop,
    /// which closes its visit. A failed delivery leaves only the taker's
    /// visit. A newer drag can then enter the taker. Returns the target when
    /// delivered.
    pub fn drop_landed(&mut self, id: u32, dropped: &Dropped) -> Option<ViewId> {
        self.drop_landing(id, dropped).taken()
    }

    /// [`Presenter::drop_landed`], saying what became of the drop (`Landing`)
    fn drop_landing(&mut self, id: u32, dropped: &Dropped) -> Landing {
        self.landed(id, dropped, !dropped.paths.is_empty(), |paths, log| {
            paths
                .iter()
                .filter_map(|p| {
                    let sized = if p.is_absolute() {
                        exact_data::documents::mint_sized(p, 0)
                    } else {
                        Err(std::io::ErrorKind::InvalidInput.into())
                    };
                    match sized {
                        Ok((doc, s)) => {
                            Some(exact_runner::Picked::from_document(doc, s.bytes, s.folder))
                        }
                        Err(why) => {
                            log(format!("drop: {}: could not be opened: {why}", p.display()));
                            None
                        }
                    }
                })
                .collect()
        })
    }

    /// [`Presenter::drop_landed`] for files the host checked off this
    /// thread, each with its folder held and its size already read on the
    /// drop worker (a Flatpak sandbox's, LLP 1094.001 D8).
    #[cfg(target_os = "linux")]
    pub fn drop_landed_checked(
        &mut self,
        id: u32,
        dropped: &Dropped,
        checked: Vec<exact_data::documents::Checked>,
    ) -> Option<ViewId> {
        self.landed(id, dropped, !checked.is_empty(), |_, log| {
            checked
                .into_iter()
                .filter_map(|c| {
                    let s = c.size();
                    exact_data::documents::mint_checked(c, 0)
                        .map(|p| exact_runner::Picked::from_document(p, s.bytes, s.folder))
                        .or_else(|| {
                            log("drop: a file could not be opened".into());
                            None
                        })
                })
                .collect()
        })
        .taken()
    }

    /// Land drop `id`, its files the records `mint` gives for its paths, when
    /// it has a target.
    fn landed(
        &mut self,
        id: u32,
        dropped: &Dropped,
        had_files: bool,
        mint: impl FnOnce(&[PathBuf], &mut dyn FnMut(String)) -> Vec<exact_runner::Picked>,
    ) -> Landing {
        let Some(at) = self.drag_in.pending.iter().position(|p| p.id == id) else {
            return Landing::Missed;
        };
        let pending = self.drag_in.pending.remove(at);
        let target = pending
            .target
            .and_then(|key| self.host.kernel().node_by_key(key).map(|n| n.id))
            .filter(|&t| {
                self.pointer_node(t, &[EventKind::Drop]) == Some(t)
                    && !self.top_inert(t)
                    && !self.brush.region_blocks_action(t)
            });
        let files = match target {
            Some(_) => mint(&dropped.paths, &mut |line| self.host.log(line)),
            None => Vec::new(),
        };
        let arrived = !(files.is_empty() && dropped.text.is_empty() && dropped.url.is_empty());
        if target.is_some() && had_files && !arrived {
            self.host.log("drop: no file could be opened");
        }
        let delivered = target.filter(|&t| {
            arrived
                && self.deliver_drop(
                    t,
                    &pending,
                    files,
                    dropped.text.clone(),
                    dropped.url.clone(),
                )
        });
        // A failed delivery closes the taker's visit before a newer enter can draw its hover.
        if let Some(visit) = pending.visit.filter(|m| m.entered && delivered.is_none()) {
            let leave = Sent {
                key: visit.key,
                kind: EventKind::Dragleave,
                point: pending.point,
                held: pending.held,
                drop: Some(id),
                after: None,
                record: Some(Some((pending.offsets, pending.client))),
                retiring: None,
                release_leave: false,
            };
            if pending.synchronous {
                self.drag_in.outbox.push_back(leave);
            } else {
                self.drag_in.outbox.push_front(leave);
            }
        }
        self.drag_flush();
        self.lift_landed(id, delivered.is_some());
        // A drag whose exit was reported (Android's, ended on a later turn) is found again only by its next report
        if self.drag_in.over && !self.drag_in.paused {
            self.drag_at(self.drag_in.point, self.drag_in.held);
            self.drag_flush();
        }
        match delivered {
            Some(t) => Landing::Taken(t),
            // Every pending drop had a target at its release, which renewal can take away
            None if target.is_none() => Landing::Refused,
            None => Landing::Missed,
        }
    }

    /// The host's drags went away with what reported them (Linux's listener):
    /// each drop still waiting for its items fails, with its leaves, and each
    /// lift ends with nothing taking it (LLP 1094.000 D16).
    pub fn drags_gone(&mut self) {
        let pending: Vec<u32> = self.drag_in.pending.iter().map(|p| p.id).collect();
        for drop in pending {
            self.drop_landed(drop, &Dropped::default());
        }
        let held = self.modifiers();
        let lifts: Vec<u32> = self.drag_in.lifting.iter().map(|s| s.id).collect();
        for lift in lifts {
            self.lift_ended(lift, false, held);
        }
    }

    /// Who takes a drop that Android gives hosted field `id`'s view at
    /// `point` (LLP 1094.001 D5): -1 not the field, which another node is
    /// painted over there or which takes no touch; else as `drop_owner`.
    pub fn field_drop(&mut self, id: ViewId, point: (f32, f32)) -> i32 {
        if self.drag_hit(point) != Some(id) || self.field_inert(id) {
            return -1;
        }
        self.drop_owner(id)
    }

    /// Which node takes a drop over `id`: 0 none, 1 `id` itself, 2 one above
    /// it, so a hosted field knows whether to give a drag away (LLP 1094.001 D5).
    pub fn drop_owner(&self, id: ViewId) -> i32 {
        match self.pointer_node(id, &[EventKind::Drop]) {
            None => 0,
            Some(n) if n == id => 1,
            Some(_) => 2,
        }
    }

    /// Views a commit renewed (LLP 1078) are new mounts: a pending drop's
    /// target among them is not its target, none of them heard a drag's
    /// enter, and a lift's source among them hears no more of its drag.
    pub(super) fn drag_renewed(&mut self, renewed: &[ViewId]) {
        let kernel = self.host.kernel();
        let keys: Vec<NodeKey> = renewed
            .iter()
            .filter_map(|id| kernel.node(*id).map(|n| n.key))
            .collect();
        if keys.is_empty() {
            return;
        }
        let drag = &mut self.drag_in;
        for source in drag.lifting.iter_mut().filter(|s| keys.contains(&s.key)) {
            source.renewed = true;
        }
        drag.chain.retain(|m| {
            let renewed = keys.contains(&m.key);
            if let Some(exit) = m.exit.filter(|_| renewed) {
                self.host.runner_mut().discard_drag_visit(exit.view);
            }
            !renewed
        });
        drag.outbox.retain(|s| {
            let renewed = keys.contains(&s.key);
            if let Some(exit) = s.retiring.filter(|_| renewed) {
                self.host.runner_mut().discard_drag_visit(exit.view);
            }
            !renewed
        });
        for pending in &mut drag.pending {
            if pending.target.is_some_and(|k| keys.contains(&k)) {
                pending.target = None;
                pending.visit = None;
            }
        }
    }

    pub(crate) fn agent_drag(
        &mut self,
        id: Option<ViewId>,
        request: &serde_json::Value,
    ) -> Result<String, String> {
        let id = id.ok_or("a drag requires a target")?;
        if request.get("dragleave").is_some() {
            self.drag_left();
            return Ok(
                serde_json::json!({"tapped":id, "dragleave":true, "delivery":"presenter"})
                    .to_string(),
            );
        }
        let kind = if request.get("drop").is_some() {
            "drop"
        } else {
            "dragenter"
        };
        // Refuse custom items rather than drop them unread, so that a test of them fails here (LLP 1094.002 D6)
        if request
            .get("items")
            .and_then(|items| items.as_array())
            .is_some_and(|items| !items.is_empty())
        {
            return Err(format!(
                "{kind}: this host reads no custom drag items; test them on ios, macos or web"
            ));
        }
        let paths: Vec<PathBuf> = serde_json::from_value(request[kind].clone())
            .map_err(|_| format!("{kind} requires a list of file paths"))?;
        let [text, url] = ["text", "url"].map(|key| match request.get(key) {
            None => Ok(String::new()),
            Some(value) => value
                .as_str()
                .map(str::to_owned)
                .ok_or(format!("{kind}'s {key} is a string")),
        });
        let dropped = Dropped {
            paths,
            text: text?,
            url: url?,
        };
        if dropped == Dropped::default() {
            return Err(format!(
                "{kind} requires a file path, --text or --url: a drag carries something"
            ));
        }
        let at: Option<[f32; 2]> = serde_json::from_value(request["at"].clone())
            .map_err(|_| "a drag's at requires two coordinates")?;
        let mut point = self.pointer_target(id, at.map(|[x, y]| (x, y)))?;
        let held = match request.get("modifiers") {
            None => self.modifiers(),
            Some(keys) => keys
                .as_str()
                .and_then(KeyModifiers::held)
                .ok_or("invalid drag modifiers")?,
        };
        if let Some(path) = (kind == "drop" && cfg!(target_os = "android"))
            .then(|| dropped.paths.iter().find(|p| !p.is_file()))
            .flatten()
        {
            return Err(format!(
                "{} is no file on the device: the reader's carrier puts a drop's files there, and the headless one does not",
                path.display()
            ));
        }
        // The same paths, text and link move the agent's held drag; another payload ends it first (LLP 1094.000 D18).
        // A relayed drop compares by the paths it was written with (`heldAs`), as its own name the device's copies.
        let offer = match request
            .get("heldAs")
            .and_then(|paths| serde_json::from_value::<Vec<PathBuf>>(paths.clone()).ok())
        {
            Some(paths) => Dropped {
                paths,
                ..dropped.clone()
            },
            None => dropped.clone(),
        };
        if self.drag_in.over
            && self
                .drag_in
                .agent
                .as_ref()
                .is_some_and(|held| *held != offer)
        {
            let mount = self.host.kernel().node(id).map(|n| n.key);
            self.drag_left();
            // The held drag's leaves can replace the node under its id, which the new offer did not aim at
            if self.host.kernel().node(id).map(|n| n.key) != mount {
                return Err(format!("view {id} was replaced as the held drag left it"));
            }
            // They can also change what the point hits, so the new offer aims again (LLP 1094.002 D6)
            point = self.pointer_target(id, at.map(|[x, y]| (x, y)))?;
        }
        // A field that keeps the drop ends the drag as a person's release there does: the enters it held, then every
        // leave, at the release's point (`drag_dropped`)
        if kind == "drop" && cfg!(target_os = "android") && self.field_keeps(point, &dropped) {
            self.drag_dropped(point, held);
            return Err(format!(
                "view {id} is under a field, which keeps a drop of text or a link on Android when its own node takes none (LLP 1094.001 D2), and the driver inserts nothing: drop a file with it, or drop on a node that is not a field"
            ));
        }
        let target = if kind == "drop" {
            let miss = format!(
                "view {id} took no drop: nothing under it declares `drop`, or none of its files could be opened"
            );
            // The landing says whether the target the release chose refused the drop, taking none once its
            // `dragenter` ran, before any of the release's leaves could change that (LLP 1094.002 D6)
            match self.drop_now(point, held, &dropped, None) {
                Landing::Taken(target) => target,
                Landing::Refused => {
                    return Ok(serde_json::json!({"error": format!("drop: refused: the target under view {id} takes no drop once its `dragenter` ran"), "refused": true}).to_string());
                }
                Landing::Missed => return Err(miss),
            }
        } else {
            self.drag_in.agent = Some(dropped.clone());
            self.drag_in.native = false;
            self.drag_offer(!dropped.paths.is_empty(), true);
            // The step runs one hover frame of its own, so the next step reads what its `dragover`s did
            self.drag_at(point, held);
            self.drag_owes_look();
            self.drag_look();
            id
        };
        Ok(serde_json::json!({"tapped":target, "at":point, (kind):dropped.paths.len(), "delivery":"presenter"}).to_string())
    }

    /// Whether the field at `point` keeps `dropped`, as Android's text view
    /// does a drag of text or a link that its own node takes no drop of; one
    /// that carries a file goes to the `drop` above it (LLP 1094.001 D5).
    fn field_keeps(&mut self, point: (f32, f32), dropped: &Dropped) -> bool {
        dropped.paths.is_empty()
            && self
                .drag_hit(point)
                .is_some_and(|hit| self.field_keeps_at(hit, point))
    }

    /// Whether `hit`, under `point`, is a hosted field that keeps a drag of
    /// text or a link: it takes touches, its own node takes no drop, and
    /// `point` is in its content box. Android gives the field's view that
    /// box alone, of a drag as of a touch, so in the field's padding the
    /// root takes the drop and delivers it to the node that takes it there
    /// (LLP 1094.001 D5).
    fn field_keeps_at(&mut self, hit: ViewId, point: (f32, f32)) -> bool {
        if !self.hosts_field(hit) || self.field_inert(hit) || self.drop_owner(hit) == 1 {
            return false;
        }
        let Some(within) = self.brush.field_content.get(&hit).copied() else {
            return false;
        };
        self.box_of(hit).is_some_and(|b| {
            let (x, y) = (
                point.0 - b.rect.0 - within[0],
                point.1 - b.rect.1 - within[1],
            );
            x >= 0. && y >= 0. && x < within[2] && y < within[3]
        })
    }

    fn drag_hit(&mut self, point: (f32, f32)) -> Option<ViewId> {
        self.hit(point.0, point.1)
            .filter(|id| !self.brush.region_blocks_action(*id))
    }

    /// Send pending drop `drop` to `target` with what arrived, at the record it had at its release.
    fn deliver_drop(
        &mut self,
        target: ViewId,
        drop: &Pending,
        files: Vec<exact_runner::Picked>,
        text: String,
        url: String,
    ) -> bool {
        let data = DropEvent {
            offset_x: drop.offsets.0,
            offset_y: drop.offsets.1,
            client_x: drop.client.0,
            client_y: drop.client.1,
            held: drop.held,
            files,
            text,
            url,
            drop_effect: exact_runner::DropEffect::Copy,
            types: Vec::new(),
            items: Vec::new(),
        };
        if let Some(error) = self.pointer_dispatch(
            target,
            EventKind::Drop,
            Event::Drop(data),
            self.pointer_now(),
        ) {
            self.host.log(error);
            return false;
        }
        true
    }
}

#[cfg(test)]
#[path = "file_drop_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "file_drop_hover_tests.rs"]
mod hover_tests;
