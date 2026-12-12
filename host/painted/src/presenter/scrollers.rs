//! Scrolling by a shell that owns the gesture (LLP 1115.001 D7.1 to D7.3):
//! Android's reader takes a finger's drag and its fling with the platform's
//! own classes, moves the scroller's drawing itself, and tells the presenter
//! after. The presenter never recognizes a scroll. What crosses is this:
//!
//! - **Which scrollers are under a point** ([`Presenter::scrollers_at`]):
//!   the scroll containers from the node hit there outward, then the page,
//!   each with the axes it takes part on, how far it scrolls, where it is,
//!   its box and the directions its gestures claim from the shell.
//! - **The reader moved one** ([`Presenter::reader_scrolled`]): by a
//!   distance, clamped here. The reader is the authority while its gesture
//!   or fling runs.
//! - **What the reader is told back** ([`Presenter::reader_scrollers`]):
//!   where each scroller it was told of is now and how far it scrolls, with
//!   a revision that moves on whenever the offset is not where the reader's
//!   own moves left it: the app wrote `scrollTop`, revealed a node, a
//!   reorder dragged the list along. The reader ends its fling at a new
//!   revision and takes the offset told; a move it sent before it knew is
//!   dropped here by its old revision. A list's own correction of its
//!   offset (its rows turned out taller than estimated) is not such a move:
//!   the content stays where it is, and the reader's fling goes on.
//!
//! A scroll that wins a touch cancels that touch here
//! ([`Presenter::pointer_cancel`]): no press fires for it.
pub use super::contact::policy::PanSet;
use super::contact::{policy, Candidate};
use super::*;
use exact_kernel::NodeKey;
use std::collections::BTreeSet;

#[cfg(test)]
mod hidden_tests;

/// The page itself, scrolled where the document is larger than the viewport
/// and no scroller holds it: no node has this id.
pub const PAGE: ViewId = 0;

/// One scroller as a shell is told it, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scroller {
    /// The scroll container's node, or [`PAGE`].
    pub id: ViewId,
    /// Whether it scrolls sideways, and up and down: the axis overflows and
    /// has somewhere to go.
    pub axes: (bool, bool),
    /// The least offset on each axis (negative x only for RTL overflow; 0 otherwise).
    pub min: (f32, f32),
    /// The farthest offset on each axis.
    pub max: (f32, f32),
    /// Where it is, measured from the right on x when `from_right` is true.
    pub offset: (f32, f32),
    /// Whether horizontal offsets increase toward the left (a painted RTL input).
    pub from_right: bool,
    /// The box it shows in, in the viewport: x, y, width, height.
    pub port: [f32; 4],
    /// Whether the painter keeps its rows apart, so a shell that replays
    /// them can move them without a paint.
    pub node: bool,
}

/// What is under a point, for a shell deciding what a drag there is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Under {
    /// The scrollers there, innermost first. Each one's `axes` are those it
    /// takes part on for a drag from this point: an `overscroll-behavior`
    /// other than `auto` ends the chain on its axis. A zoomable container
    /// is there with no axes while it has no travel.
    pub chain: Vec<Scroller>,
    /// Physical scroll directions a gesture of the presenter's own there claims.
    pub claims: PanSet,
    /// Directions claimed by an exclusive Exact gesture (`Swipe`, `Height`,
    /// `Transform`, `Group`/`Lift`, a `pan` on the hit node itself, or a modal
    /// scrim) that a hosted view's `dragAxes` cannot override (LLP 1133.008 D8 item 6).
    pub hard_claims: PanSet,
    /// Whether the top sheet's vertical drag yields to hosted views that disallow interception.
    pub sheet: bool,
    /// Finger directions a nested sheet takes: up before its list, down at
    /// the list's start. The reader retains scrolling and fling physics.
    pub sheet_directions: (bool, bool),
    /// The reader can share one drag with this sheet. Its top and limits are in viewport points.
    pub nested_sheet: Option<(exact_kernel::NodeKey, [f32; 3])>,
    /// The text field the shell hosts that a touch there is for, when the
    /// node hit is one (LLP 1115.001 D8): the touch is then that field's,
    /// and the presenter hears of the focus it takes, not of the touch.
    pub field: Option<ViewId>,
}

/// What a reader that scrolls by itself has been told: per scroller, the
/// revision it knows and where its own moves left the offset.
#[derive(Default)]
pub(super) struct Reader {
    pub(super) lifting_slop: Option<super::contact::crossing::Slop>,
    pub(super) pending_height_end: Option<exact_kernel::NodeKey>,
    pub(super) height_scroll_release: Option<(exact_kernel::NodeKey, f32)>,
    /// What a pair became since the reader was last told, for the reader
    /// that scrolls by itself: a scroller's drag, or (`pair_held`) the
    /// transform's, which may already have ended. `pair_waits`: the reader
    /// waits on the word for a pair, and `pair` is that word
    /// ([`Presenter::note_pair`]).
    pub(super) pair_scroll: Option<PairScroll>,
    pub(super) pair_held: bool,
    pub(super) pair_waits: bool,
    pub(super) pair: Option<Vec<i32>>,
    tracked: BTreeMap<ViewId, (u32, (f32, f32))>,
    /// The last statement [`Presenter::reader_scrollers`] returned.
    #[cfg(any(target_os = "android", test))]
    last: Vec<i32>,
    #[cfg(any(target_os = "android", test))]
    last_scale: f32,
    /// The scrollers the picture the last statement read showed claimed (LLP 1123 D14).
    #[cfg(any(target_os = "android", test))]
    claimed: std::collections::BTreeSet<ViewId>,
    /// The last painted pixel port bits told to the reader for each tracked scroller.
    #[cfg(any(target_os = "android", test))]
    ports: BTreeMap<ViewId, [i32; 4]>,
    /// A move since the last statement did not land as the reader sent it
    /// (dropped, or stopped at an end): the reader draws it as sent until
    /// a stream acknowledges it.
    missed: bool,
    /// The reader moved the drawing while these hit boxes stayed in place.
    #[cfg(any(target_os = "android", test))]
    pub(super) shifted_boxes: Option<u64>,
    /// Single-call hit cache shared across `reader_under` and `reader_module`.
    scoped_hit: Option<Option<ViewId>>,
}

/// Where a pair of fingers became scroller `target`'s drag along `axis` (0
/// sideways): its midpoint's travel there from where the pair formed, in
/// points, its fingers (`u64::MAX` the touch's own), and the touch's origin.
#[derive(Clone, Copy)]
pub(super) struct PairScroll {
    pub(super) target: ViewId,
    pub(super) axis: usize,
    pub(super) travel: f32,
    pub(super) fingers: [Option<u64>; 2],
    pub(super) origin: (f32, f32),
}

impl Reader {
    /// A scroller corrected its own offset from `was` to `now`: its content
    /// stays where it shows, so the reader's moves still stand.
    /// A reader that stood where it was stands where it is now, exactly: in
    /// f32, `at + now - was` can miss `now` by an ulp, which the revision's
    /// exact compare would take for an app scroll.
    pub(super) fn rebased(&mut self, id: ViewId, was: (f32, f32), now: (f32, f32)) {
        if let Some((_, at)) = self.tracked.get_mut(&id) {
            let axis = |at: f32, was: f32, now: f32| if at == was { now } else { at + now - was };
            *at = (axis(at.0, was.0, now.0), axis(at.1, was.1, now.1));
        }
    }
}

const X: i32 = 1;
const Y: i32 = 2;
/// Word 0 of [`Presenter::reader_under`] (`TouchPolicy` in `Crossing.kt`):
/// bits 0..3 carry [`PanSet`] claims, bits 4..7 carry the yieldable subset.
pub(in crate::presenter) const UNDER_YIELD_SHIFT: u32 = 4;
pub(in crate::presenter) const UNDER_SHEET: i32 = 1 << 8;
pub(in crate::presenter) const UNDER_SHEET_UP: i32 = 1 << 9;
pub(in crate::presenter) const UNDER_SHEET_DOWN: i32 = 1 << 10;
pub(in crate::presenter) const UNDER_NESTED_SHEET: i32 = 1 << 11;
pub(in crate::presenter) const UNDER_ARRANGE: i32 = 1 << 12;
pub(in crate::presenter) const UNDER_PINCHES: i32 = 1 << 13;
const NODE: i32 = 4;
const BARLESS: i32 = 8;
/// Bits 6 and 7: what a drag of it does to the keyboard, its authored
/// `keyboardDismissMode`; unsaid, Android's: nothing (LLP 1115.001 D12).
/// Android shows no accessory bar over its keyboard, so UIKit's accessory
/// modes are the plain ones (LLP 1123 D7).
const DISMISS_ON_DRAG: i32 = 64;
const DISMISS_INTERACTIVE: i32 = 128;
/// Bits 4 and 5: it hears `refresh`, and its `refreshing` is true: the
/// reader's pull to refresh (`scroll_drag.rs`).
const REFRESH: i32 = 16;
const REFRESHING: i32 = 32;
/// Bit 8: a zoomable container, whose pinch and pan are the reader's
/// (LLP 1057.001.000 §5); bit 9, in a touch's answer only: a double tap
/// there zooms it (D5).
const ZOOM: i32 = 256;
const DOUBLE_TAP: i32 = 512;
/// Bit 10, in a statement only: a scroller whose statement carries six more
/// words, its claim's record (LLP 1123 D14): one the acknowledged picture shows
/// claimed, or one the first picture after its release shows unclaimed.
#[cfg(any(target_os = "android", test))]
const CLAIMED: i32 = 1024;
/// Bit 11, in a statement only: an unclaimed scroller whose painted port moved
/// since the reader was last told, followed by four pixel-rect words (x, y, w, h).
#[cfg(any(target_os = "android", test))]
const PORT: i32 = 2048;
/// Bit 12, in a statement only: a scroller painted under a non-identity linear
/// transform, followed by twelve words (`TRANSFORM_WORDS`) after any claim or
/// port record: its local size (`w, h`), the 2D affine mapping its local box
/// `[0, w] × [0, h]` into viewport pixels (`sx, kx, ox, ky, sy, oy`), and its
/// viewport clip (`cx, cy, cw, ch`; `cw < 0` when unclipped).
#[cfg(any(target_os = "android", test))]
const TRANSFORM: i32 = 4096;
#[cfg(any(target_os = "android", test))]
const STATEMENT_WORDS: usize = 11;
/// A claimed scroller's record: the displacement its content is painted at
/// past its offset, in points, x then y, and its reached port in pixels, x,
/// y, width and height.
#[cfg(any(target_os = "android", test))]
const CLAIM_WORDS: usize = 6;
#[cfg(any(target_os = "android", test))]
const PORT_WORDS: usize = 4;
#[cfg(any(target_os = "android", test))]
const TRANSFORM_WORDS: usize = 12;

/// A scroller's port as its picture painted it: a claimed one's reached frame, which takes its hits (LLP 1123 D13),
/// else its box, within its clip.
pub(super) fn painted_port(b: &crate::paint::PaintedBox) -> [f32; 4] {
    let rect = if b.claim.is_some() {
        b.for_hit().rect
    } else {
        b.rect
    };
    shown(rect, b.clip)
}

/// Local port size, local-to-viewport-pixel affine matrix, and viewport clip
/// for a scroller painted under a non-identity linear transform (turned,
/// scaled, reflected, or sheared), so the Android reader aligns and clips its
/// `ScrollIndicator` along the transformed edge.
#[cfg(any(target_os = "android", test))]
fn painted_port_transform(
    b: &crate::paint::PaintedBox,
    scale: f32,
) -> Option<[i32; TRANSFORM_WORDS]> {
    let hit = b.claim.is_some().then(|| b.for_hit());
    let src = hit.as_ref().unwrap_or(b);
    let (ts, local) = src.affine?;
    if ts.sx == 1.0 && ts.sy == 1.0 && ts.kx == 0.0 && ts.ky == 0.0 {
        return None;
    }
    let ox = (ts.sx * local.0 + ts.kx * local.1 + ts.tx) * scale;
    let oy = (ts.ky * local.0 + ts.sy * local.1 + ts.ty) * scale;
    let (cx, cy, cw, ch) = match src.clip {
        Some(c) => (c.0 * scale, c.1 * scale, c.2 * scale, c.3 * scale),
        None => (0.0, 0.0, -1.0, -1.0),
    };
    Some(
        [
            local.2 * scale,
            local.3 * scale,
            ts.sx,
            ts.kx,
            ox,
            ts.ky,
            ts.sy,
            oy,
            cx,
            cy,
            cw,
            ch,
        ]
        .map(bits),
    )
}

fn scrolls(o: Overflow) -> bool {
    matches!(o, Overflow::Scroll | Overflow::Auto)
}

impl<D: DataSource> Presenter<D> {
    /// The page as a scroller: the document past the viewport.
    pub(super) fn page_scroller(&self) -> Scroller {
        let doc = self.document();
        let viewport = self.display.viewport().unwrap_or(self.viewport);
        let max = ((doc.0 - viewport.0).max(0.0), (doc.1 - viewport.1).max(0.0));
        Scroller {
            id: PAGE,
            axes: (max.0 > 0.0, max.1 > 0.0),
            min: (0.0, 0.0),
            max,
            offset: self.page,
            from_right: false,
            port: [0.0, 0.0, viewport.0, viewport.1],
            node: false,
        }
    }

    /// Scroller `id` as it stands, without its port (a painted box, looked
    /// up only for a touch); `None` for a node that is no scroll container.
    pub(super) fn scroller(&self, id: ViewId, limits: &BTreeMap<ViewId, f32>) -> Option<Scroller> {
        if id == PAGE {
            return Some(self.page_scroller());
        }
        let bounds = self.scroll_bounds_of(id, limits)?;
        let (ox, oy) = bounds.axes;
        if !scrolls(ox) && !scrolls(oy) {
            return None;
        }
        let min = (bounds.min.0.min(0.0), bounds.min.1.min(0.0));
        let max = (bounds.max.0.max(0.0), bounds.max.1.max(0.0));
        Some(Scroller {
            id,
            axes: (
                scrolls(ox) && (min.0 < 0.0 || max.0 > 0.0),
                scrolls(oy) && (min.1 < 0.0 || max.1 > 0.0),
            ),
            min,
            max,
            offset: self.scroll.get(&id).copied().unwrap_or((0.0, 0.0)),
            from_right: self
                .brush
                .field_text
                .get(&id)
                .is_some_and(|field| field.scrolls_from_right()),
            port: [0.0; 4],
            node: self.brush.row_groups().iter().any(|g| g.0 == id),
        })
    }

    /// How far node `id` scrolls and on which axes, as painted or laid out.
    pub(super) fn scroll_bounds_of(
        &self,
        id: ViewId,
        limits: &BTreeMap<ViewId, f32>,
    ) -> Option<crate::paint::ScrollBounds> {
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        Some(self.display.bounds(kernel, id).unwrap_or_else(|| {
            self.brush.scroll_bounds(
                kernel,
                self.host.content_region(),
                &node,
                limits.get(&id).copied(),
                &|id| self.host.presented(id),
                self.host.transformed_presented(),
            )
        }))
    }

    /// Whether scroller `id` hears `refresh` and scrolls up and down by its
    /// overflow, whether or not it has anywhere to go: a pull takes it, short
    /// or empty, as UIKit's scroll view with a refresh control always bounces
    /// vertically.
    fn pulls_to_refresh(&self, id: ViewId, limits: &BTreeMap<ViewId, f32>) -> bool {
        self.host
            .runner()
            .handlers_of(id)
            .contains(&EventKind::Refresh)
            && self
                .scroll_bounds_of(id, limits)
                .is_some_and(|b| scrolls(b.axes.1))
    }

    /// The scrollers under a point of the viewport, innermost first, and
    /// the physical scroll directions claimed by the presenter's gestures.
    pub fn scrollers_at(&mut self, x: f32, y: f32) -> Under {
        let Some(hit) = self.reader.scoped_hit.unwrap_or_else(|| self.hit(x, y)) else {
            return Under::default();
        };
        let limits = self.collection_scroll_limits();
        let mut chain = Vec::new();
        // The axes still open to the scrollers farther out.
        let mut open = (true, true);
        let mut at = Some(hit);
        while let Some(id) = at {
            let kernel = self.host.kernel();
            let Some(node) = kernel.node(id) else { break };
            let contained =
                |b: exact_kernel::OverscrollBehavior| b != exact_kernel::OverscrollBehavior::Auto;
            let cut = (
                contained(node.style.overscroll_behavior_x),
                contained(node.style.overscroll_behavior_y),
            );
            // A zoomable container is under the touch with no travel too:
            // its pinch and double tap are the reader's (LLP 1057.001.000 §5).
            let zooms = crate::paint::zoom::range(&node).is_some();
            let parent = self.scroll_parent(id).or_else(|| {
                node.node_type
                    .is_svg_element()
                    .then_some(node.parent)
                    .flatten()
            });
            if let Some(mut s) = self.scroller(id, &limits) {
                s.axes.1 |= self.pulls_to_refresh(id, &limits);
                s.axes = (s.axes.0 && open.0, s.axes.1 && open.1);
                open = (open.0 && !cut.0, open.1 && !cut.1);
                if s.axes.0 || s.axes.1 || zooms {
                    if let Some(b) = self.box_of(id) {
                        s.port = painted_port(&b);
                    }
                    chain.push(s);
                }
            }
            at = parent;
        }
        let mut page = self.page_scroller();
        page.axes = (page.axes.0 && open.0, page.axes.1 && open.1);
        if page.axes.0 || page.axes.1 {
            chain.push(page);
        }
        let (mut claims, hard_claims) = self.claims_at(hit, x);
        let mut sheet = false;
        let mut sheet_directions = (false, false);
        let mut nested_sheet = None;
        // A sheet's scrim takes every drag; on the sheet, a drag up or down
        // follows the sheet/list direction rules in `stage/touch.rs`. Touches
        // inside an open modal box or painted popover bypass sheet claims and
        // never chain past the top layer into a sheet or its page.
        if self.alert_inert() || (!self.alerts.is_empty() && self.in_popover(hit)) {
            if self.alert_inert() || self.stage_claims(x, y).is_some() {
                chain.retain(|s| s.id != PAGE && self.alert_holds(s.id));
            }
        } else {
            match self.stage_claims(x, y) {
                Some(false) => {
                    return Under {
                        chain: Vec::new(),
                        claims: PanSet::ALL,
                        hard_claims: PanSet::ALL,
                        sheet: false,
                        sheet_directions,
                        nested_sheet,
                        field: None,
                    }
                }
                Some(true) => {
                    let route = self.top_sheet().map(|(id, _)| id);
                    chain
                        .retain(|s| s.id != PAGE && route.is_some_and(|r| self.is_inside(s.id, r)));
                    if !claims.contains(PanSet::Y) {
                        let handle = self.on_sheet_handle(y);
                        let raw = if handle {
                            (true, true)
                        } else {
                            self.sheet_drag_directions(&chain)
                        };
                        sheet_directions = (
                            raw.0 && !claims.contains(PanSet::DOWN),
                            raw.1 && !claims.contains(PanSet::UP),
                        );
                        if !handle && chain.iter().any(|s| s.axes.1 && s.max.1 > 0.) {
                            nested_sheet = self.nested_sheet_bounds();
                        }
                    }
                    sheet = sheet_directions == (true, true);
                    if sheet {
                        claims = claims.union(PanSet::Y);
                    }
                }
                None => {}
            }
        }
        Under {
            chain,
            claims,
            hard_claims,
            sheet,
            sheet_directions,
            nested_sheet,
            field: self.hosted_at(hit),
        }
    }

    /// Physical scroll directions a contact on `hit` would be the presenter's
    /// own gesture along: what its candidates accept (`contact.rs`), alongside
    /// the subset (`hard_claims`) that comes from an exclusive Exact gesture
    /// rather than a strict ancestor `pan` or CSS `touch-action` (LLP 1133.008 D8 item 6).
    fn claims_at(&self, hit: ViewId, at_x: f32) -> (PanSet, PanSet) {
        let kernel = self.host.kernel();
        let Some(key) = kernel.node(hit).map(|n| n.key) else {
            return (PanSet::NONE, PanSet::NONE);
        };
        if !self.input_allowed(key) {
            return (PanSet::NONE, PanSet::NONE);
        }
        let (allowed, ends) = policy::walk(kernel, key);
        let scope = |candidate| self.claim_scope(key, candidate, ends);
        let css_claims = |candidate| {
            kernel.node_by_key(candidate).map_or(PanSet::NONE, |n| {
                policy::gives(n.style.touch_action)
                    .kept()
                    .intersect(scope(candidate))
            })
        };
        if !self.input_live(key) {
            let Some(Candidate::Pan(pan_key)) = self.pan_candidate(key) else {
                return (PanSet::NONE, PanSet::NONE);
            };
            return (css_claims(pan_key), PanSet::NONE);
        }
        let mut claims = allowed.kept();
        let mut hard = PanSet::NONE;
        for candidate in self.candidates(key) {
            let (claimed, exclusive) = match candidate {
                // An ordinary grip takes a finger on the platform's long press.
                // Before then only touch-action keeps the list from scrolling.
                Candidate::Arrange(_) => (PanSet::NONE, false),
                Candidate::Height { .. } => (PanSet::Y, true),
                Candidate::Swipe(swipe_key) => {
                    if self.in_gesture_edge(at_x) {
                        (PanSet::NONE, false)
                    } else {
                        (css_claims(swipe_key).intersect(PanSet::X), true)
                    }
                }
                Candidate::Transform(b) => (self.transform_claim(b, scope(b.handle), at_x), true),
                // A mouse's lift takes a drag in any direction (LLP 1094.000 D13).
                Candidate::Group(_) | Candidate::Lift { .. } => (PanSet::ALL, true),
                // A `pan` hears what its `touch-action` does not give to
                // scrolling, as a browser cancels a pointer it pans with.
                // Only a `pan` on the hit node itself is exclusive over a hosted
                // view's `dragAxes`; a strict ancestor `pan` yields (LLP 1133.008 D8 item 6).
                Candidate::Pan(pan_key) if pan_key == key => (css_claims(pan_key), true),
                Candidate::Pan(_) => (PanSet::NONE, false),
            };
            claims = claims.union(claimed);
            if exclusive {
                hard = hard.union(claimed);
            }
        }
        debug_assert!(hard.without(claims).is_empty());
        (claims, hard)
    }

    pub(super) fn claim_scope(&self, hit: NodeKey, candidate: NodeKey, ends: [usize; 2]) -> PanSet {
        let Some(depth) = self.depth(hit, candidate) else {
            return PanSet::NONE;
        };
        [(PanSet::X, ends[0]), (PanSet::Y, ends[1])]
            .into_iter()
            .filter(|&(_, end)| depth <= end)
            .fold(PanSet::NONE, |scope, (axis, _)| scope.union(axis))
    }

    pub(super) fn transform_claim(
        &self,
        b: exact_kernel::TransformDragBinding,
        scope: PanSet,
        x: f32,
    ) -> PanSet {
        use exact_kernel::{TouchAction, TransformDragAxis};
        let axis = match b.axis {
            TransformDragAxis::Both => PanSet::ALL,
            TransformDragAxis::X if self.in_gesture_edge(x) => return PanSet::NONE,
            TransformDragAxis::X => PanSet::X,
            TransformDragAxis::Y => PanSet::Y,
        };
        self.host
            .kernel()
            .node_by_key(b.handle)
            .map_or(PanSet::NONE, |n| {
                let kept = match n.style.touch_action {
                    TouchAction::Auto | TouchAction::Manipulation => PanSet::ALL,
                    action => policy::gives(action).kept(),
                };
                kept.intersect(scope).intersect(axis)
            })
    }

    /// Scroll `id` to `to`, clamped to its travel on the axes it scrolls
    /// along; where it then is, or `None` when `id` is no scroll container.
    /// The person's: a key, a scrollbar, an accessibility action, a tab
    /// reselected, the agent's `scroll`.
    pub fn scroll_to(&mut self, id: ViewId, to: (f32, f32)) -> Option<(f32, f32)> {
        if !to.0.is_finite() || !to.1.is_finite() {
            return None;
        }
        self.person_scrolls += 1;
        self.restore_scroll_anchors();
        // An absolute destination supersedes the previous position's correction.
        self.cancel_anchor_correction(id);
        self.retire_for_wheel(id);
        let result = self.scroll_to_completion(id, to, Completion::Instant, None);
        self.arm_scroll_anchors();
        result.map(|_| {
            if id == PAGE {
                self.page
            } else {
                self.scroll_of(id)
            }
        })
    }

    pub(super) fn scroll_to_completion(
        &mut self,
        id: ViewId,
        to: (f32, f32),
        completion: Completion,
        relative: Option<(f32, f32)>,
    ) -> Option<((f32, f32), (f32, f32))> {
        if !to.0.is_finite() || !to.1.is_finite() {
            return None;
        }
        let limits = self.collection_scroll_limits();
        let s = self.scroller(id, &limits)?;
        self.scroll_scroller_to_completion(id, s, to, completion, relative)
    }

    fn scroll_scroller_to_completion(
        &mut self,
        id: ViewId,
        s: Scroller,
        to: (f32, f32),
        completion: Completion,
        relative: Option<(f32, f32)>,
    ) -> Option<((f32, f32), (f32, f32))> {
        if !to.0.is_finite() || !to.1.is_finite() {
            return None;
        }
        let next = (
            if s.axes.0 {
                to.0.clamp(s.min.0, s.max.0)
            } else {
                s.offset.0
            },
            if s.axes.1 {
                to.1.clamp(s.min.1, s.max.1)
            } else {
                s.offset.1
            },
        );
        let moved = relative
            .and_then(|by| self.anchor_input(id, s.offset, if s.axes.1 { by.1 } else { 0. }, next));
        if next == s.offset && moved.is_none_or(|dy| dy == 0.) {
            return Some((next, (0., 0.)));
        }
        let movement = (next.0 - s.offset.0, moved.unwrap_or(next.1 - s.offset.1));
        if completion == Completion::Reader {
            if let Some((_, accepted)) = self.reader.tracked.get_mut(&id) {
                // A scroll handler may rebase this position before dispatch returns.
                *accepted = next;
            }
        }
        // A reader's move carries the list's own pending position across it (`ack.rs`).
        if completion == Completion::Reader {
            self.keep_own_position(id);
        }
        self.set_scroll_offset(id, s.offset, next, completion);
        Some((next, movement))
    }

    pub(super) fn clamp_scroll(&mut self) -> bool {
        self.restore_scroll_anchors();
        let (collection_limits, held) = (self.collection_scroll_limits(), self.hidden_scrollers());
        let kernel = self.host.kernel();
        let region = self.host.content_region();
        let mut gone = Vec::new();
        let mut clamped = Vec::new();
        let mut changed = false;
        for (id, off) in self.scroll.iter_mut().filter(|(id, _)| !held.contains(*id)) {
            match kernel.node(*id) {
                Some(n) => {
                    let next = self
                        .display
                        .bounds(kernel, *id)
                        .unwrap_or_else(|| {
                            self.brush.scroll_bounds(
                                kernel,
                                region,
                                &n,
                                collection_limits.get(id).copied(),
                                &|id| self.host.presented(id),
                                self.host.transformed_presented(),
                            )
                        })
                        .clamp(*off);
                    if *off != next {
                        clamped.push((*id, *off, next));
                        changed = true;
                    }
                    *off = next;
                }
                None => gone.push(*id),
            }
        }
        for (id, before, after) in clamped {
            self.rebase_clamped_anchor(id, before, after);
            self.queue_clamped_scroll(id);
        }
        changed |= !gone.is_empty();
        for id in gone {
            self.scroll.remove(&id);
        }
        let doc = self.document();
        let viewport = self.display.viewport().unwrap_or(self.viewport);
        let page = self.page;
        self.page.0 = self.page.0.clamp(0.0, (doc.0 - viewport.0).max(0.0));
        self.page.1 = self.page.1.clamp(0.0, (doc.1 - viewport.1).max(0.0));
        self.rebase_clamped_anchor(PAGE, page, self.page);
        self.publish_scroll();
        changed || self.page != page
    }

    /// Publish an offset already constrained to the range of the picture it belongs to.
    pub(super) fn set_scroll_offset(
        &mut self,
        id: ViewId,
        from: (f32, f32),
        next: (f32, f32),
        completion: Completion,
    ) {
        if id == PAGE {
            self.retire_for_wheel(PAGE);
            self.page = next;
            self.publish_scroll_offset(PAGE);
        } else {
            self.scroll.insert(id, next);
            self.publish_scroll_offset(id);
            self.scroll_end_input(id, from, completion);
            self.collection_scroll_input(id, from);
        }
        self.scroll_timelines();
        self.dirty = true;
        // The scroll moved what a drag may be over (LLP 1094.000 D18)
        self.drag_moved();
        if let Some(error) = self.refresh_transform_geometry() {
            self.host.log(error);
        }
    }

    /// The reader moved scroller `id` by `by`, knowing revision `rev` of
    /// it: how far it went here, or `None` for a move the reader sent before
    /// it knew the app had moved the scroller (dropped), or for a scroller
    /// it was never told of.
    pub fn reader_scrolled(&mut self, id: ViewId, by: (f32, f32), rev: u32) -> Option<(f32, f32)> {
        self.reader_sample(id, by, rev)
            .map(|(acknowledged, _)| acknowledged)
    }

    /// Accept and stamp a shell sample if either offset moves. Return the
    /// model's movement for prefetching; acknowledged movement alone is no travel.
    #[cfg(any(target_os = "android", all(test, not(windows))))]
    pub(crate) fn reader_sample_at(
        &mut self,
        id: ViewId,
        by: (f32, f32),
        rev: u32,
        at: f64,
    ) -> Option<(f32, f32)> {
        let (acknowledged, model) = self.reader_sample(id, by, rev)?;
        if acknowledged == (0., 0.) && model == (0., 0.) {
            return None;
        }
        self.scroll_end_reader_sampled(id, at);
        Some(model)
    }

    /// The acknowledged delta and the input's movement in the model. The shell
    /// stamps actual movement even before it is acknowledged.
    pub(crate) fn reader_sample(
        &mut self,
        id: ViewId,
        by: (f32, f32),
        rev: u32,
    ) -> Option<((f32, f32), (f32, f32))> {
        self.restore_scroll_anchors();
        // Missed unless it lands where it was sent.
        let missed = std::mem::replace(&mut self.reader.missed, true);
        if !self.reader.tracked.contains_key(&id) {
            return None;
        }
        let limits = self.collection_scroll_limits();
        let s = self.scroller(id, &limits)?;
        // Moved since the reader's last move: its revision moves on now,
        // not at the next statement, and this move is the stale one.
        if self.reader_revision(&s) != rev {
            return None;
        }
        if by.0 != 0. {
            self.use_touch_snap(id, false);
        }
        if by.1 != 0. {
            self.use_touch_snap(id, true);
        }
        let from = s.offset;
        let sent = (from.0 + by.0, from.1 + by.1);
        let (to, movement) =
            self.scroll_scroller_to_completion(id, s, sent, Completion::Reader, Some(by))?;
        self.reader.missed = missed || to != sent;
        let moved = (to.0 - from.0, to.1 - from.1);
        // Only a sample that moves counts as the person's scroll: a dropped
        // one must not cancel a fragment scroll or a load's hold.
        if moved != (0., 0.) || movement != (0., 0.) {
            self.person_scrolls += 1;
        }
        Some((moved, movement))
    }

    /// An agent's phased wheel supplies one reader sample on the existing clock.
    pub(crate) fn reader_wheel(&mut self, id: ViewId, dx: f32, dy: f32) -> Result<String, String> {
        if id != PAGE && (self.host.route_visibility(id).1 || self.box_of(id).is_none()) {
            return Err(format!("view {id} is hidden or inert"));
        }
        let limits = self.collection_scroll_limits();
        let s = self
            .scroller(id, &limits)
            .ok_or_else(|| format!("view {id} is not a scroller"))?;
        let revision = self.reader_revision(&s);
        let by = (if s.from_right { -dx } else { dx }, dy);
        self.reader_scrolled(id, by, revision)
            .ok_or_else(|| format!("view {id} refused the reader sample"))?;
        Ok(format!(
            "{{\"tapped\":{id},\"wheel\":[{},{}],\"gesture\":true}}",
            num(dx as f64),
            num(dy as f64)
        ))
    }

    /// A driver from outside moves `id` itself from now on (the benchmark's
    /// `scroll`): the reader is told nothing more of it.
    pub fn reader_forgets(&mut self, id: ViewId) {
        self.reader.tracked.remove(&id);
    }

    /// Whether the reader was told of scroller `id`, and so may drag it.
    pub(super) fn reader_knows(&self, id: ViewId) -> bool {
        self.reader.tracked.contains_key(&id)
    }

    /// Scroller `id`, which a driver scrolls ([`Presenter::scroll_by`]) and the reader is not told of
    /// ([`Presenter::reader_forgets`]), for the reader to place its rows and the layers that follow it where it is
    /// and to clamp the driver's next scrolls as it will be clamped: its id, then as float bits its offset down in
    /// points, where `drawn` (the last delivered paint's groups, recorded at `scale`) has its rows down in pixels,
    /// the least and greatest offset down it scrolls to in points, and the vertical claim displacement the
    /// acknowledged picture painted it with in points (0 when unclaimed). `None` for the page, a scroller the reader
    /// is told of, and one that is gone.
    #[cfg(any(target_os = "android", test))]
    pub fn reader_driven(
        &mut self,
        id: ViewId,
        drawn: &[(ViewId, (f32, f32))],
        scale: f32,
    ) -> Option<[i32; 6]> {
        if id == PAGE || self.reader_knows(id) {
            return None;
        }
        let (min, max) = self.travel_down(id)?;
        let at = self.scroll.get(&id).map_or(0.0, |offset| offset.1);
        let claim_y = self
            .box_of(id)
            .and_then(|b| b.claim.as_deref().copied())
            .map_or(0.0, |c| c.displacement((0.0, 0.0)).1);
        let painted = drawn
            .iter()
            .find(|(group, _)| *group == id)
            .map_or((at + claim_y) * scale, |(_, painted)| {
                crate::paint::grid::device_pixel(painted.1, scale) as f32
            });
        Some([
            id as i32,
            bits(at),
            bits(painted),
            bits(min),
            bits(max),
            bits(claim_y),
        ])
    }

    /// Whether each scroller the reader knows is where its own moves left
    /// it, each landed as sent: no revision would move on, so a statement
    /// would tell it only those moves.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn reader_moves_stand(&self) -> bool {
        !self.reader.missed
            && self.reader.tracked.iter().all(|(id, (_, at))| {
                *at == if *id == PAGE {
                    self.page
                } else {
                    self.scroll.get(id).copied().unwrap_or_default()
                }
            })
    }

    /// The reader has the exact starting offset and recording scale its
    /// pending samples need to place these rows on the painter's pixels.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn reader_places_group(&self, id: ViewId, scale: f32) -> bool {
        self.reader.last_scale == scale
            && self.reader_knows(id)
            && statements(&self.reader.last).any(|s| s[0] as ViewId == id && s[1] & NODE != 0)
    }

    /// The scrollers the clamp leaves alone: each a list kept while its route is hidden (a
    /// full-screen route over it), or shown again but not yet painted where it shows. The
    /// picture holds no travel for such a list, so the clamp would put it at its top and it
    /// would show its first rows when its route came back (Excord's picture dismiss). Shown
    /// again, its first frame is bounded by its layout's travel, staged as its own clamp
    /// (`stage_shown`) with its input offset kept until that frame is acknowledged, any rows put
    /// above it while hidden kept by its anchor; painted, it is clamped as before. Only the node
    /// whose offset it is keeps it: the one a shown clamp saw, or the one the acknowledged
    /// picture painted at its id, however its offset was written (`shown_keys`). A hidden
    /// tree built again is fresh ids, clamped afresh: no stale offset.
    pub(super) fn hidden_scrollers(&mut self) -> BTreeSet<ViewId> {
        let mut held = BTreeSet::new();
        let limits = self.collection_scroll_limits();
        for id in self.scroll.keys().copied().collect::<Vec<_>>() {
            let Some(key) = self.host.kernel().node(id).map(|n| n.key) else {
                self.collection.shown_keys.remove(&id);
                continue;
            };
            let hidden = self.host.route_visibility(id).0;
            if self.display.painted_key(id) == Some(key)
                || (!hidden && self.display.witnessed(self.host.kernel(), id))
            {
                self.collection.shown_keys.insert(id, key);
            }
            if !hidden && self.display.witnessed(self.host.kernel(), id) {
                continue;
            }
            if self.collection.shown_keys.get(&id) != Some(&key) {
                continue;
            }
            if !hidden {
                let kernel = self.host.kernel();
                let node = kernel.node(id).unwrap();
                let region = self.host.content_region();
                let bounds = self.brush.scroll_bounds(
                    kernel,
                    region,
                    &node,
                    limits.get(&id).copied(),
                    &|id| self.host.presented(id),
                    self.host.transformed_presented(),
                );
                self.stage_shown(id, key, bounds);
            }
            held.insert(id);
        }
        held
    }

    /// The reader's revision of scroller `id`, moved on when the offset is
    /// not where the reader's own moves left it; tracked from here on.
    fn reader_revision(&mut self, s: &Scroller) -> u32 {
        let entry = self.reader.tracked.entry(s.id).or_insert((0, s.offset));
        if entry.1 != s.offset {
            *entry = (entry.0 + 1, s.offset);
        }
        entry.0
    }

    /// [`Presenter::scrollers_at`] for a reader, in its pixels (`scale` to a
    /// point): word 0 encodes the claim policy (bits 0..3: physical scroll
    /// directions [`PanSet::LEFT`], [`PanSet::RIGHT`], [`PanSet::UP`],
    /// [`PanSet::DOWN`]; bits 4..7: the subset of those claims that yields to a
    /// hosted view's `dragAxes`; bit 8: vertical claim is a sheet's drag alone:
    /// [`Under::sheet`]; bits 9 and 10: a nested sheet's upward and downward
    /// finger-drag claims over a list; bit 11: five nested-sheet words follow
    /// the scrollers; bit 12: a lifted reorder row; bit 13: a second finger may
    /// pair with this one on a transform, which the reader then waits on:
    /// [`Presenter::note_pair`]), a count, the hosted text field the touch is
    /// for (0: none; LLP 1115.001 D8), and eleven words a scroller: id, flags
    /// (bit 0 it takes a sideways drag from here, bit 1 one up or down, bit 2
    /// it has rows the reader can move, bit 3 no scrollbar, bit 4 it hears
    /// `refresh`, bit 5 its `refreshing` is true, bit 6 a drag of it puts the
    /// keyboard away and bit 7 the keyboard follows that drag, bit 8 it zooms,
    /// bit 9 a double tap from here zooms it), revision, then as float bits its
    /// offset (x, y), its farthest offset (x, y) and its port (x, y, width,
    /// height). The reader is told of each from now on
    /// ([`Presenter::reader_scrollers`]).
    pub fn reader_under(&mut self, x: f32, y: f32, scale: f32) -> Vec<i32> {
        self.scroll_end_release_all();
        let prev = self.reader.scoped_hit;
        let hit = prev.unwrap_or_else(|| self.hit(x / scale, y / scale));
        self.reader.scoped_hit = Some(hit);
        let under = self.scrollers_at(x / scale, y / scale);
        self.reader.scoped_hit = prev;
        debug_assert!(under.hard_claims.without(under.claims).is_empty());
        debug_assert!(!under.sheet || under.claims.contains(PanSet::Y));
        let yields = under
            .claims
            .without(under.hard_claims)
            .without(if under.sheet { PanSet::Y } else { PanSet::NONE });
        let mut word0 = i32::from(under.claims.bits())
            | (i32::from(yields.bits()) << UNDER_YIELD_SHIFT)
            | if under.sheet { UNDER_SHEET } else { 0 }
            | if under.sheet_directions.0 && !under.sheet {
                UNDER_SHEET_UP
            } else {
                0
            }
            | if under.sheet_directions.1 && !under.sheet {
                UNDER_SHEET_DOWN
            } else {
                0
            };
        if self
            .contact
            .as_ref()
            .and_then(|c| c.hold.as_ref())
            .is_some_and(|h| matches!(h.kind, super::contact::HeldKind::Arrange(_)))
        {
            word0 |= UNDER_ARRANGE;
        }
        if hit.is_some_and(|hit| self.pinch_binding_at(hit).is_some()) {
            word0 |= UNDER_PINCHES;
        }
        let mut out = vec![
            word0,
            under.chain.len() as i32,
            under.field.unwrap_or(0) as i32,
        ];
        let tapped = hit.and_then(|hit| self.double_tap_container(hit));
        for s in &under.chain {
            let allows_pinch = hit.is_some_and(|hit| self.allows_touch_zoom(hit, Some(s.id)));
            let tap = if tapped == Some(s.id) { DOUBLE_TAP } else { 0 };
            let flags = self.reader_flags(s);
            let flags = (if allows_pinch { flags } else { flags & !ZOOM }) | tap;
            out.extend(self.reader_link(s, flags, scale));
        }
        if let Some((modal, bounds)) = under.nested_sheet {
            out[0] |= UNDER_NESTED_SHEET;
            out.extend([modal.index as i32, modal.generation as i32]);
            out.extend(bounds.map(|v| bits(v * scale)));
        }
        out
    }

    #[cfg(any(target_os = "android", test))]
    pub(crate) fn reader_under_and_module(
        &mut self,
        x: f32,
        y: f32,
        scale: f32,
        kind: PointerKind,
    ) -> Vec<i32> {
        if self.reader.shifted_boxes == Some(self.boxes_serial) && !self.picture_coming() {
            let _ = self.frame_for(crate::paint::FrameTarget::Geometry);
        }
        self.scroll_end_release_all();
        let hit = self.hit(x / scale, y / scale);
        self.reader.scoped_hit = Some(hit);
        let previous = self.pointer_kind;
        let previous_pen = self.pointers.pen_above;
        self.set_pointer_kind(kind);
        let mut words = self.reader_under(x, y, scale);
        words.extend(self.reader_module(x, y, scale));
        self.set_pointer_kind(previous);
        self.pointers.pen_above = previous_pen;
        self.reader.scoped_hit = None;
        words
    }

    /// Scroller `id`'s eleven words in [`Presenter::reader_under`]'s answer
    /// for a touch at `at` (points), when it is under there.
    pub(super) fn reader_scroller(
        &mut self,
        at: (f32, f32),
        id: ViewId,
        scale: f32,
    ) -> Option<[i32; 11]> {
        let under = self.scrollers_at(at.0, at.1);
        let s = under.chain.iter().find(|s| s.id == id)?;
        let flags = self.reader_flags(s) & !ZOOM;
        Some(self.reader_link(s, flags, scale))
    }

    fn reader_link(&mut self, s: &Scroller, flags: i32, scale: f32) -> [i32; 11] {
        let rev = self.reader_revision(s);
        #[cfg(any(target_os = "android", test))]
        self.reader
            .ports
            .insert(s.id, s.port.map(|v| bits(v * scale)));
        let px = [s.offset.0, s.offset.1, s.max.0, s.max.1];
        let mut words = [s.id as i32, flags, rev as i32, 0, 0, 0, 0, 0, 0, 0, 0];
        for (word, v) in words[3..].iter_mut().zip(px.iter().chain(&s.port)) {
            *word = bits(v * scale);
        }
        words
    }

    /// The scrollers the reader knows, sent when they change or a rejected
    /// move needs acknowledging. Eleven words per scroller: id, flags,
    /// revision, then pairs of float bits for the current logical offset in
    /// points, the recorded offset in pixels, and the logical maximum and
    /// minimum in points. A scroller with flag [`CLAIMED`] has its claim's
    /// record after them, as the acknowledged picture painted it: the
    /// displacement its content is painted at past its offset in points, its
    /// recording's offset being that displaced one, and its port in pixels, so
    /// the reader places its rows and its edges as the claim moves them (LLP
    /// 1123 D14); the first picture that shows a claim released gives the
    /// record once more, at no displacement and the port as laid out. An
    /// omitted scroller is gone: the reader forgets it.
    #[cfg(any(target_os = "android", test))]
    pub fn reader_scrollers(
        &mut self,
        drawn: &[(ViewId, (f32, f32))],
        scale: f32,
    ) -> Option<Vec<i32>> {
        let missed = std::mem::take(&mut self.reader.missed);
        if self.reader.tracked.is_empty() {
            self.reader.ports.clear();
            let removed = !std::mem::take(&mut self.reader.last).is_empty();
            return (removed || missed).then(Vec::new);
        }
        let limits = self.collection_scroll_limits();
        let ids: Vec<ViewId> = self.reader.tracked.keys().copied().collect();
        let mut base = Vec::with_capacity(ids.len() * STATEMENT_WORDS);
        let mut out = Vec::with_capacity(ids.len() * STATEMENT_WORDS);
        let mut claimed = std::collections::BTreeSet::new();
        let mut ports = BTreeMap::new();
        let mut any_port_changed = false;
        for id in ids {
            let Some(mut s) = self.scroller(id, &limits) else {
                self.reader.tracked.remove(&id);
                continue;
            };
            let rev = self.reader_revision(&s);
            let painted = drawn.iter().find(|(owner, _)| *owner == id);
            s.node = painted.is_some();
            let at = painted.map_or((s.offset.0 * scale, s.offset.1 * scale), |(_, at)| {
                let pixel = |v| crate::paint::grid::device_pixel(v, scale) as f32;
                (pixel(at.0), pixel(at.1))
            });
            // The record is the picture's, as the claim painted it: a scroller the picture shows claimed gives its
            // displacement and its reached port, and the first picture that shows a claim released gives its record
            // once, at no displacement and its port as laid out, which the reader keeps from the last record
            let painted_box = self.box_of(id);
            let claim = painted_box
                .as_ref()
                .and_then(|b| b.claim.as_deref().copied());
            let released = claim.is_none() && self.reader.claimed.contains(&id);
            if claim.is_some() {
                claimed.insert(id);
            }
            let displaced = claim.map_or((0., 0.), |c| c.displacement((0., 0.)));
            let record = claim.is_some() || released;
            let port = painted_box.as_ref().map_or(s.port, painted_port);
            let port_px = port.map(|v| bits(v * scale));
            let port_changed = !record && self.reader.ports.get(&id) != Some(&port_px);
            any_port_changed |= port_changed;
            ports.insert(id, port_px);
            let port_transform = painted_box
                .as_ref()
                .and_then(|b| painted_port_transform(b, scale));
            let base_flags = self.reader_flags(&s)
                | if record { CLAIMED } else { 0 }
                | if port_transform.is_some() {
                    TRANSFORM
                } else {
                    0
                };
            let out_flags = base_flags | if port_changed { PORT } else { 0 };
            let words = [
                s.offset.0, s.offset.1, at.0, at.1, s.max.0, s.max.1, s.min.0, s.min.1,
            ]
            .map(bits);
            base.extend([id as i32, base_flags, rev as i32]);
            base.extend(words);
            out.extend([id as i32, out_flags, rev as i32]);
            out.extend(words);
            if record {
                let disp = [displaced.0, displaced.1].map(bits);
                base.extend(disp);
                base.extend(port_px);
                out.extend(disp);
                out.extend(port_px);
            } else if port_changed {
                out.extend(port_px);
            }
            if let Some(tf) = port_transform {
                base.extend(tf);
                out.extend(tf);
            }
        }
        self.reader.claimed = claimed;
        self.reader.ports = ports;
        if !missed
            && !any_port_changed
            && base == self.reader.last
            && scale == self.reader.last_scale
        {
            return None;
        }
        self.reader.last = base;
        self.reader.last_scale = scale;
        Some(out)
    }

    fn reader_flags(&self, s: &Scroller) -> i32 {
        // The synthetic page has no node: its scrollbar policy is the root's.
        let id = if s.id == PAGE {
            self.host.roots().first().copied()
        } else {
            Some(s.id)
        };
        let node = id.and_then(|id| self.host.kernel().node(id));
        let barless = node
            .as_ref()
            .is_some_and(|n| n.style.scrollbar_width == exact_kernel::ScrollbarWidth::None);
        let dismiss = match node
            .as_ref()
            .filter(|_| s.id != PAGE)
            .and_then(|n| n.props.str(exact_kernel::PropId::KeyboardDismissMode))
        {
            Some("on-drag" | "on-drag-with-accessory") => DISMISS_ON_DRAG,
            Some("interactive" | "interactive-with-accessory") => DISMISS_INTERACTIVE,
            _ => 0,
        };
        let refresh = if s.id == PAGE
            || !self
                .host
                .runner()
                .handlers_of(s.id)
                .contains(&EventKind::Refresh)
        {
            0
        } else if node
            .as_ref()
            .and_then(|n| n.props.bool(exact_kernel::PropId::Refreshing))
            == Some(true)
        {
            REFRESH | REFRESHING
        } else {
            REFRESH
        };
        let zoom = node
            .as_ref()
            .filter(|_| s.id != PAGE)
            .is_some_and(|n| crate::paint::zoom::range(n).is_some());
        let dismiss_pad = node
            .as_ref()
            .filter(|_| s.id != PAGE && dismiss == DISMISS_INTERACTIVE)
            .map_or(0, |n| {
                let pts = n
                    .style
                    .rare
                    .keyboard_dismiss_padding
                    .at_basis(&self.host.kernel().env_of(n.id), 0.0)
                    .max(0.0);
                if pts.is_finite() {
                    ((pts * 4.0).round().clamp(0.0, 32767.0) as i32) << 16
                } else {
                    0
                }
            });
        (if s.axes.0 { X } else { 0 })
            | (if s.axes.1 { Y } else { 0 })
            | (if s.node { NODE } else { 0 })
            | (if zoom { ZOOM } else { 0 })
            | (if barless { BARLESS } else { 0 })
            | dismiss
            | dismiss_pad
            | refresh
    }
}

/// A box within its clip: x, y, width, height.
/// Each statement of `words`, a claimed one with its claim's record.
#[cfg(any(target_os = "android", test))]
fn statements(words: &[i32]) -> impl Iterator<Item = &[i32]> {
    let mut rest = words;
    std::iter::from_fn(move || {
        let flags = *rest.get(1)?;
        let len = STATEMENT_WORDS
            + if flags & CLAIMED != 0 {
                CLAIM_WORDS
            } else if flags & PORT != 0 {
                PORT_WORDS
            } else {
                0
            }
            + if flags & TRANSFORM != 0 {
                TRANSFORM_WORDS
            } else {
                0
            };
        let (one, after) = rest.split_at_checked(len)?;
        rest = after;
        Some(one)
    })
}

fn shown(r: Rect4, clip: Option<Rect4>) -> [f32; 4] {
    let Some(c) = clip else {
        return [r.0, r.1, r.2, r.3];
    };
    let (x, y) = (r.0.max(c.0), r.1.max(c.1));
    let right = (r.0 + r.2).min(c.0 + c.2);
    let bottom = (r.1 + r.3).min(c.1 + c.3);
    [x, y, (right - x).max(0.0), (bottom - y).max(0.0)]
}

fn bits(v: f32) -> i32 {
    v.to_bits() as i32
}

impl<D: DataSource> Presenter<D> {
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn module_ancestor(&self, mut id: ViewId) -> Option<ViewId> {
        loop {
            let node = self.host.kernel().node(id)?;
            if node.node_type == NodeType::NativeView {
                return Some(id);
            }
            id = node.parent?;
        }
    }

    /// Resolve an addressed finger to the allocation the reader must actually touch.
    /// The reader answers after Android dispatch. Other inputs stay with the presenter.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn reader_agent_tap(
        &mut self,
        request: &serde_json::Value,
        scale: f32,
    ) -> Option<Result<serde_json::Value, String>> {
        let args = request.as_object()?;
        if request["op"] != "tap"
            || !args.keys().all(|key| {
                matches!(
                    key.as_str(),
                    "op" | "id" | "at" | "phase" | "x" | "y" | "session" | "modifiers"
                )
            })
            || args.contains_key("phase") && request["phase"] != "down"
        {
            return None;
        }
        let id = u32::try_from(request["id"].as_u64()?).ok()?;
        let module = self.module_ancestor(id)?;
        let mut aim = || -> Result<_, String> {
            if self.contact_position().is_some() {
                return Err("a contact is already down".into());
            }
            let b = self
                .box_of(id)
                .ok_or_else(|| format!("view {id} has no painted box"))?;
            let coord = |v: &serde_json::Value| {
                v.as_f64()
                    .map(|n| n as f32)
                    .ok_or("invalid tap coordinates")
            };
            let (x, y) = if let Some(at) = args.get("at") {
                if at.as_array().map(Vec::len) != Some(2) {
                    return Err("tap at needs two coordinates".into());
                }
                (b.rect.0 + coord(&at[0])?, b.rect.1 + coord(&at[1])?)
            } else if args.contains_key("x") || args.contains_key("y") {
                (coord(&request["x"])?, coord(&request["y"])?)
            } else {
                b.center()
            };
            let hit = self.hit(x, y);
            if !b.contains(x, y)
                || !self.alert_allows(id)
                || self.host.route_visibility(id).1
                || self.placement_hidden(id)
                || !hit.is_some_and(|h| h == id || self.is_inside(h, id))
            {
                return Err(format!(
                    "view {id} is covered or not hittable at ({x}, {y})"
                ));
            }
            let under = self.reader_module(x * scale, y * scale, scale);
            if under[0] as u32 != module {
                return Err(format!("module view {module} is not hittable"));
            }
            if args.contains_key("modifiers") {
                return Err("Android module touches with modifiers are unsupported".into());
            }
            Ok(
                serde_json::json!({"moduleContact":{"id":module,"slot":under[5],"generation":under[6],
                "session":self.brush.native_session}, "at":[x,y]}),
            )
        };
        Some(aim())
    }

    /// The module view under a point of the Android reader (pixels), for
    /// its hit reply (`Native.under` in `host/android/canvas` has the
    /// words): its id, border box, allocation slot and generation, the
    /// long-press count, the painter's session token, the painted origin of
    /// its content box and the node a long press there would give to. A
    /// frame's WebView is offered its contacts as a module's view is.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn reader_module(&mut self, x: f32, y: f32, scale: f32) -> [i32; 13] {
        let module = self
            .reader
            .scoped_hit
            .unwrap_or_else(|| self.hit(x / scale, y / scale))
            .filter(|id| {
                // A video with `controls` takes its gestures as a module's view does (LLP 1042.001 D4).
                self.host.kernel().node(*id).is_some_and(|node| {
                    (matches!(node.node_type, NodeType::NativeView | NodeType::WebView)
                        || (node.node_type == NodeType::Video
                            && node.props.bool(PropId::Controls) == Some(true)))
                        && self.host.retained_action_eligible(node.key)
                })
            });
        let painted = module.and_then(|id| self.box_of(id));
        let rect = painted.as_ref().map(|b| b.rect).unwrap_or_default();
        let node = module.and_then(|id| self.host.kernel().node(id));
        let content = painted
            .zip(node.as_ref())
            .and_then(|(b, node)| b.native_content(self.host.kernel(), node));
        let key = node.as_ref().map(|node| node.key);
        // Player rounds the mapped content origin before drawing the native RenderNode.
        let content = content.unwrap_or_default();
        let origin = |v: f32| bits((v * scale + 0.5).floor());
        let session = self.brush.native_session;
        [
            module.unwrap_or(0) as i32,
            bits(rect.0 * scale),
            bits(rect.1 * scale),
            bits(rect.2 * scale),
            bits(rect.3 * scale),
            key.map_or(0, |key| key.index as i32),
            key.map_or(0, |key| key.generation as i32),
            self.long_presses() as i32,
            session as i32,
            (session >> 32) as i32,
            origin(content.0),
            origin(content.1),
            (self.context_menu_at(x / scale, y / scale).map(|v| v.0))
                .or_else(|| self.lift_source_at(x / scale, y / scale))
                .or_else(|| {
                    self.arrange_hold_at(x / scale, y / scale)
                        .and_then(|b| self.host.kernel().node_by_key(b.handle).map(|n| n.id))
                })
                .map_or(0, |id| id as i32),
        ]
    }
}

#[cfg(test)]
#[path = "scrollers_tests.rs"]
mod tests;
