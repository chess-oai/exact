//! A containing block a host gives a subtree (@ref LLP 1115.002 D8.2).
//!
//! A host shows some subtrees of one page in views of their own: a route in
//! a split's pane, a modal route in a sheet. Each is laid out in a box that
//! is not the window, and the host says which: a width and a height, each
//! the size (a pane reports its own), a maximum, or a content-fit limit
//! that an authored size may exceed. The kernel learns nothing else of panes or
//! sheets, and where the host puts the result is the host's.
//!
//! While a node has a block it is out of its parent's layout, as a box in
//! CSS's top layer is out of flow, and is laid out as a root is, in the
//! block instead of the viewport: it is the engine's root for its subtree,
//! so a block that changes lays out that subtree and nothing else. Its
//! frames are in the block's own space. A content owner's root is laid out
//! in its content root, the block less what its host clears of it, and
//! placed there (`clearance`, @ref LLP 1123 D3). Under a maximum it is
//! sized as a modal `dialog` is (`apply`). Viewport units, `env()`, `rem`
//! and a hairline's device pixel stay the window's: no block reaches the
//! environment, the root font size or the display's scale, which are
//! resolved into rows at a commit while a block never touches a row. Only
//! container units read the block, through the content root it sizes
//! (`owner::container_at`, LLP 1123 D16): what is derived from them is
//! derived again when its fixed lengths move (`clear_block`).
//! Authored rows never change, and a host that gives no block lays out
//! exactly as before.
//!
//! The kernel implies one block itself: the viewport, for each box in
//! HTML's top layer that the host measures (`Kernel::imply_blocks`), fitting its
//! content as the UA sheet's `fit-content` does. A host's block for the
//! same box wins, and taking it back leaves the viewport.

use super::{engine, Kernel};
use crate::arena::NodeArena;
use crate::error::{KernelError, LayoutError};
use crate::id::{NodeFlags, Offer, ViewId};
use crate::layout::{self, LayoutMirror, LayoutReceipt};
use crate::style::resolve_calc;
use taffy::style::{BoxSizing, LengthPercentageAuto as Lpa, Position};
use taffy::util::{MaybeResolve, ResolveOrZero};

#[cfg(test)]
thread_local! {
    pub(super) static HELD_COMPARISONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[path = "block_measure.rs"]
mod measure;
#[path = "block_placement.rs"]
mod placement;
#[path = "block_space.rs"]
mod space;
pub use space::BlockSpace;
#[path = "reservation.rs"]
pub(crate) mod reservation;
pub use measure::{
    BlockMeasure, FitCandidate, FitCarry, FitLimits, FitResult, FitState, FitStep, TrialState,
};
pub(crate) use placement::{
    bar_slots_at, cleared_at, cleared_taking, cleared_taking_at, own_placement, region_slots_at,
    root_offset, transparent_bar,
};

/// One axis of a host's containing block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BlockAxis {
    /// The block is this long: a pane's side.
    Is(f32),
    /// The host sizes the root's border box to this allocation, as a resizable pane does.
    Fill(f32),
    /// Size an automatic root to the allocation, respecting its margins.
    Stretch(f32),
    /// The block is at most this long, and as long as its content: a sheet's.
    AtMost(f32),
    /// An automatic size fits its content under this limit. An authored
    /// size or minimum may exceed it; percentages still use this basis.
    Fit(f32),
    /// The region a box is placed in, CSS's inset-modified containing block
    /// for a `position-area` (a popover's option, LLP 1021 D2): across, an
    /// automatic size is `fit-content` in it, its content's min-content
    /// winning where that is wider; down, its content's height, which may
    /// overflow it (whether it does is what picks the option). Percentages
    /// use it, and an authored size is the author's.
    Region(f32),
    /// The axis a host sizes to the box's content (an arranged pane's, LLP
    /// 1123 D7), measured as `Region` is. The size this answers is the basis
    /// of the box's own percentages on the axis, so they are cyclic (CSS
    /// Sizing 3 §5.2.1): `auto` for a preferred size and `none` for a maximum
    /// that holds one, and a minimum's percentage terms resolved against
    /// zero; the size the host then gives is their basis.
    Content(f32),
    /// Viewport `basis` (percentage basis) with both block insets resolved to
    /// leave `room` points between them (CSS Anchor Positioning §5): an
    /// automatic height stretches to `room` minus margins (beating
    /// `aspect-ratio` under `align-self: stretch`), while definite heights and
    /// `min-height`/`max-height` resolve percentages against `basis`.
    Inset(f32, f32),
}

impl BlockAxis {
    /// The length the host gave, the size or the maximum.
    pub fn length(self) -> f32 {
        match self {
            Self::Is(v)
            | Self::Fill(v)
            | Self::Stretch(v)
            | Self::AtMost(v)
            | Self::Fit(v)
            | Self::Region(v)
            | Self::Content(v)
            | Self::Inset(v, _) => v,
        }
    }

    /// Whether every length carried by this axis is finite and nonnegative.
    pub(crate) fn valid(self) -> bool {
        let ok = |v: f32| v.is_finite() && v >= 0.0;
        match self {
            Self::Inset(basis, room) => ok(basis) && ok(room),
            _ => ok(self.length()),
        }
    }

    /// A definite host allocation, also used by container units.
    pub fn fixed_length(self) -> Option<f32> {
        match self {
            Self::Is(v) | Self::Fill(v) | Self::Stretch(v) => Some(v),
            _ => None,
        }
    }

    /// This axis less `by`, at least 0.
    fn less(self, by: f32) -> Self {
        let v = (self.length() - by).max(0.0);
        match self {
            BlockAxis::Is(_) => BlockAxis::Is(v),
            BlockAxis::Fill(_) => BlockAxis::Fill(v),
            BlockAxis::Stretch(_) => BlockAxis::Stretch(v),
            BlockAxis::AtMost(_) => BlockAxis::AtMost(v),
            BlockAxis::Fit(_) => BlockAxis::Fit(v),
            BlockAxis::Region(_) => BlockAxis::Region(v),
            BlockAxis::Content(_) => BlockAxis::Content(v),
            BlockAxis::Inset(_, room) => BlockAxis::Inset(v, (room - by).max(0.0)),
        }
    }
}

/// A containing block a host gives one node, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostBlock {
    /// The selected position-try transformation, applied before sizing.
    pub tactic: crate::position_try::BlockTactic,
    /// Its width.
    pub width: BlockAxis,
    /// Its height.
    pub height: BlockAxis,
}

/// How a host shows a block's route against the route its stack has on top
/// (LLP 1127 D8), which the runner's liveness reads and layout does not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlockShown {
    /// As its stack shows it: live when it is the top.
    #[default]
    InStack,
    /// Beside the top, live: a split's list column beside its detail, which a
    /// point meets in front of the stack's last route, whose view spans the
    /// list's column on iOS 26.
    Beside,
    /// Beside the top, live, in a column of its own that the top's does not
    /// span: a painted split's list beside its detail's pane, which a point
    /// meets in its place among its siblings, as the host draws it.
    Alongside,
    /// Under a pane shown over it, not live though shown: a split's detail
    /// under the list that overlays it, and a split's columns under a sheet.
    Under,
    /// Not shown though its stack selects it: a split's detail the router
    /// keeps while the folded split shows its list (LLP 1127 D5, D12). Not
    /// live, and holds no lock.
    Hidden,
}

impl HostBlock {
    /// This block less `clear`, top right bottom left: the content root a
    /// content owner's root is laid out in (@ref LLP 1123 D3).
    fn less(self, [top, right, bottom, left]: [f32; 4]) -> Self {
        HostBlock {
            width: self.width.less(left + right),
            height: self.height.less(top + bottom),
            ..self
        }
    }
}

/// What the host clears of `slot`'s allocation for its content root, top
/// right bottom left (@ref LLP 1123 D3): a content owner's incoming band,
/// none of it on each edge whose container region the root takes (D4), and
/// the root's reservations (D11), with the keyboard's occupancy under
/// `resizes-content` covering the band and the additional inset where it is
/// deeper and the padding stacked on it (D7). No band while it is
/// unavailable, as UIKit gives a view outside a window zero safe-area
/// insets; and nothing for a box that is no content owner.
pub(crate) fn clearance(arena: &NodeArena, slot: u32) -> [f32; 4] {
    arena
        .blocks
        .held(slot)
        .map_or([0.0; 4], |b| cleared(arena, b))
}

/// [`clearance`] without the keyboard's occupancy (LLP 1123 D7).
pub(crate) fn clearance_no_keys(arena: &NodeArena, slot: u32) -> [f32; 4] {
    arena
        .blocks
        .held(slot)
        .map_or([0.0; 4], |b| cleared_taking(arena, b, true, false))
}

/// [`clearance`] for `held`'s root, with no search of the blocks.
fn cleared(arena: &NodeArena, held: &Held) -> [f32; 4] {
    cleared_taking(arena, held, true, true)
}

/// `held`'s content root's width and height where its host fixes them, the
/// block less `clear`, which its band, the keyboard, the root's reservations
/// and its ignore size (LLP 1123 D16); neither for a box that is no owner,
/// whose block fixes no container (D2).
fn fixed_lengths(arena: &NodeArena, held: &Held, clear: [f32; 4]) -> [Option<f32>; 2] {
    let given = held.given.filter(|_| is_owner(arena, held));
    let fixed = |axis: Option<BlockAxis>, by: f32| match axis {
        Some(BlockAxis::Is(length) | BlockAxis::Fill(length) | BlockAxis::Stretch(length)) => {
            Some((length - by).max(0.0))
        }
        _ => None,
    };
    [
        fixed(given.map(|b| b.width), clear[1] + clear[3]),
        fixed(given.map(|b| b.height), clear[0] + clear[2]),
    ]
}

/// [`fixed_lengths`] of `slot`'s block as it stands, for a length in a
/// container unit (`owner::container_at`); a read of lengths other than those
/// the block was last laid out with marks it, so that its next layout derives
/// the readers again whatever the lengths are by then.
pub(crate) fn container_lengths(arena: &NodeArena, slot: u32) -> Option<[Option<f32>; 2]> {
    let held = arena.blocks.held(slot)?;
    let lengths = fixed_lengths(arena, held, cleared(arena, held));
    if lengths != held.content {
        held.read_off.set(true);
    }
    Some(lengths)
}

/// Whether `slot` is a content owner's root: a box its host gave a block
/// that is no top-layer box, which is no owner whatever block it has (D2).
pub(crate) fn owns(arena: &NodeArena, slot: u32) -> bool {
    arena.blocks.held(slot).is_some_and(|b| is_owner(arena, b))
}

fn is_owner(arena: &NodeArena, held: &Held) -> bool {
    held.given.is_some() && !arena.top_layer_slots.contains(held.slot)
}

/// The blocks in registration order (LLP 1123 D2).
#[derive(Clone, Debug, Default)]
pub(crate) struct Blocks {
    list: Vec<Held>,
    /// Membership by arena slot so an ancestor walk can find layout roots
    /// without reading the blocks of other subtrees.
    block_slots: crate::sorted::SlotSet,
    /// The window's aspect-fit guide a host fits the first root to (LLP 1123 D16, `root_fit.rs`).
    root_fits: super::root_fit::RootFits,
    /// How each slot's host shows it against its stack's top, where not in its stack; a slot with no block too, as a
    /// native search's results cover an in-flow subtree.
    shown: Vec<(u32, BlockShown)>,
    /// The routes their host will present with a block of its own and has not yet placed (LLP 1123, "a presented
    /// owner waits for its block"), laid out nowhere until it gives one (`set_pending`).
    pending: crate::sorted::SlotSet,
    /// The root routes of the stacks that show the route above the root in place, and the routes of theirs that
    /// wait in `pending` for their first block (`in_place.rs`).
    pub(super) in_place: crate::sorted::SlotSet,
    pub(super) arriving: crate::sorted::SlotSet,
    /// The fitted owners whose host's last transaction ended unsettled (LLP 1123 D7, `set_fit_unsettled`).
    pub(super) fit_unsettled: crate::sorted::SlotSet,
}

/// One node's block: the one in force, the host's or else the one the
/// kernel implies (a top-layer box's, the viewport: HTML's top layer), its
/// used size, and whether an ancestor hid it when it was last published.
#[derive(Clone, Debug)]
pub(crate) struct Held {
    slot: u32,
    block: HostBlock,
    used: (f32, f32),
    hidden: bool,
    given: Option<HostBlock>,
    implied: Option<HostBlock>,
    /// Whether a box above it was replaced whole when it was last styled
    /// (`apply` makes it `display: none` then).
    buried: bool,
    /// Whether its host shows it as a navigation bar's item, a readout that
    /// takes the bar's type (`Kernel::set_bar_item`; LLP 1141.004 D3).
    pub(crate) bar_item: bool,
    /// What the host cleared of it for its content root when it was last
    /// laid out (`clearance`).
    cleared: [f32; 4],
    /// How far in from each edge of its block its root's own placement put it
    /// with nothing cleared when it was last laid out (`own_placement`), or
    /// `None` for a non-owner or before its first layout as an owner.
    pub(super) offset: Option<[f32; 4]>,
    /// Any `AtMost` height cap the keyboard applied when it was last laid out (`keyboard::key_cap`).
    key_cap: Option<f32>,
    /// How far past its content root's edge its bars' slots began when it
    /// was last laid out (`bar_slots`).
    slots: [f32; 4],
    /// Where its region bars' slots lay on each edge when it was last laid
    /// out (`region_slots`).
    regions: [Option<[f32; 3]>; 4],
    /// Its content root's width and height where its host fixes them, as
    /// they were when it was last laid out: what container units below read
    /// (`owner::container_at`, LLP 1123 D16).
    content: [Option<f32>; 2],
    /// Where its host shows it ([`BlockSpace`]).
    space: BlockSpace,
    /// Where its block lay in its parent's space when its root was last
    /// published: its parent's border box's origin in the document's
    /// surface, else (0, 0).
    origin: (f32, f32),
    /// Whether a length was derived since its last layout against a content
    /// root other than `content`, which its next layout derives again.
    read_off: std::cell::Cell<bool>,
}

impl Blocks {
    pub(crate) fn root_fits(&self) -> &super::root_fit::RootFits {
        &self.root_fits
    }
    pub(crate) fn root_fits_mut(&mut self) -> &mut super::root_fit::RootFits {
        &mut self.root_fits
    }

    /// The block `slot` has, its host's or the kernel's.
    pub(crate) fn get(&self, slot: u32) -> Option<HostBlock> {
        self.held(slot).map(|b| b.block)
    }

    /// The block `slot`'s host gave it: a content owner's (LLP 1123 D2).
    pub(crate) fn given(&self, slot: u32) -> Option<HostBlock> {
        self.held(slot).and_then(|b| b.given)
    }

    /// How far past its content root's edge `slot`'s bars' slots begin, as
    /// it was last laid out (LLP 1123 D12): 0 but on an edge an owner's root
    /// takes.
    pub(crate) fn bar_slots(&self, slot: u32) -> [f32; 4] {
        self.held(slot).map_or([0.0; 4], |b| b.slots)
    }

    /// Where `slot`'s region bars' slots lay when it was last laid out (`region_slots`).
    pub(crate) fn region_slots(&self, slot: u32) -> [Option<[f32; 3]>; 4] {
        self.held(slot).map_or([None; 4], |b| b.regions)
    }

    /// Whether `slot`'s bars' slots, region slots, or keyboard height cap would
    /// differ from its last layout (`bar_slots_at`, `region_slots_at`): a band's
    /// change on an edge an owner's root takes, or a bar region's change, moves
    /// them though its clearance stays.
    pub(crate) fn slots_moved(arena: &NodeArena, slot: u32) -> bool {
        (arena.blocks.held(slot)).is_some_and(|b| {
            let bars_moved = if is_owner(arena, b) && super::bar::has_bars(arena, slot) {
                let (offset, from_size) = own_placement(arena, b);
                let clear = cleared_at(arena, b, offset);
                b.slots != bar_slots_at(arena, b, offset, clear)
                    || b.regions != region_slots_at(arena, b, offset, from_size, clear)
            } else {
                b.slots != [0.0; 4] || b.regions != [None; 4]
            };
            bars_moved || b.key_cap != super::keyboard::key_cap(arena, slot, b.block)
        })
    }

    /// Whether `slot` is the root of a layout of its own.
    pub(crate) fn holds(&self, slot: u32) -> bool {
        self.block_slots.contains(slot)
    }

    /// The roots of the blocks.
    pub(crate) fn roots(&self) -> impl Iterator<Item = u32> + '_ {
        self.list.iter().map(|b| b.slot)
    }

    /// Whether any node has one.
    pub(crate) fn any(&self) -> bool {
        !self.list.is_empty()
    }

    /// Whether a host gave any block.
    pub(crate) fn any_given(&self) -> bool {
        self.list.iter().any(|b| b.given.is_some())
    }

    /// The block a host gives `slot` (`None`: takes it back, leaving the
    /// implied one, if any).
    pub(crate) fn set(&mut self, slot: u32, block: Option<HostBlock>) {
        let implied = self.held(slot).and_then(|b| b.implied);
        self.put(slot, block, implied);
    }

    /// The block the kernel implies for `slot` (`None`: none).
    pub(crate) fn imply(&mut self, slot: u32, block: Option<HostBlock>) {
        let given = self.held(slot).and_then(|b| b.given);
        self.put(slot, given, block);
    }

    /// The block the kernel implies for `slot`.
    pub(crate) fn implied(&self, slot: u32) -> Option<HostBlock> {
        self.held(slot).and_then(|b| b.implied)
    }

    /// Every implied block: the slots that hold one.
    pub(crate) fn implied_slots(&self) -> Vec<u32> {
        let implied = self.list.iter().filter(|b| b.implied.is_some());
        implied.map(|b| b.slot).collect()
    }

    /// How the host shows `slot` against its stack's top.
    pub(crate) fn shown(&self, slot: u32) -> BlockShown {
        self.shown
            .iter()
            .find(|(s, _)| *s == slot)
            .map_or(BlockShown::InStack, |(_, shown)| *shown)
    }

    /// Records how the host shows `slot`; whether that changed. A slot needs no block to take it.
    pub(crate) fn set_shown(&mut self, slot: u32, shown: BlockShown) -> bool {
        if self.shown(slot) == shown {
            return false;
        }
        self.shown.retain(|(s, _)| *s != slot);
        if shown != BlockShown::InStack {
            self.shown.push((slot, shown));
        }
        true
    }

    /// `slot` gone: neither block stands, nor its wait for one.
    pub(crate) fn remove(&mut self, slot: u32) {
        self.remove_block(slot);
        self.shown.retain(|(s, _)| *s != slot);
        self.pending.remove(slot);
        self.in_place.remove(slot);
        self.arriving.remove(slot);
        self.fit_unsettled.remove(slot);
    }

    /// Whether `slot` waits for the block its host will present it in (`Kernel::set_pending`).
    pub(crate) fn pending(&self, slot: u32) -> bool {
        self.pending.contains(slot)
    }

    pub(crate) fn held(&self, slot: u32) -> Option<&Held> {
        if !self.holds(slot) {
            return None;
        }
        let held = self.list.iter().find(|b| {
            #[cfg(test)]
            HELD_COMPARISONS.set(HELD_COMPARISONS.get() + 1);
            b.slot == slot
        });
        debug_assert!(held.is_some());
        held
    }

    /// What `slot`'s host cleared of its block for its content root when it was last laid out, top, right, bottom
    /// and left; none for a box that holds no block.
    pub(crate) fn cleared(&self, slot: u32) -> [f32; 4] {
        self.held(slot).map_or([0.0; 4], |b| b.cleared)
    }

    /// Where `slot`'s block is shown (`Kernel::set_block_space`), for a box that holds one.
    pub(crate) fn space(&self, slot: u32) -> Option<BlockSpace> {
        self.held(slot).map(|b| b.space)
    }

    /// Where `slot`'s block lay in its parent's space when its root was last published, which
    /// places the block's frames there in the document's surface ([`BlockSpace::Document`]); (0,
    /// 0) for any other box.
    pub(crate) fn origin(&self, slot: u32) -> (f32, f32) {
        self.held(slot).map_or((0.0, 0.0), |h| h.origin)
    }

    fn held_mut(&mut self, slot: u32) -> Option<&mut Held> {
        if !self.holds(slot) {
            return None;
        }
        let held = self.list.iter_mut().find(|b| b.slot == slot);
        debug_assert!(held.is_some());
        held
    }

    fn remove_block(&mut self, slot: u32) {
        if self.block_slots.remove(slot) {
            let before = self.list.len();
            self.list.retain(|b| b.slot != slot);
            debug_assert_eq!(self.list.len() + 1, before);
        }
    }

    fn put(&mut self, slot: u32, given: Option<HostBlock>, implied: Option<HostBlock>) {
        match (self.held_mut(slot), given.or(implied)) {
            (Some(held), Some(block)) => {
                // A block given anew, or taken back, is its own until its host says where it shows
                if held.given != given {
                    held.space = BlockSpace::Own;
                }
                if held.given.is_some() != given.is_some() {
                    held.offset = None;
                }
                (held.block, held.given, held.implied) = (block, given, implied)
            }
            (Some(_), None) => self.remove_block(slot),
            (None, Some(block)) => {
                let inserted = self.block_slots.insert(slot);
                debug_assert!(inserted);
                self.list.push(Held {
                    slot,
                    block,
                    used: (0.0, 0.0),
                    hidden: false,
                    given,
                    implied,
                    buried: false,
                    bar_item: false,
                    cleared: [0.0; 4],
                    offset: None,
                    key_cap: None,
                    slots: [0.0; 4],
                    regions: [None; 4],
                    content: [None; 2],
                    read_off: Default::default(),
                    space: BlockSpace::Own,
                    origin: (0.0, 0.0),
                });
            }
            (None, None) => {}
        }
    }
}

/// Whether `slot` is hidden from above (LLP 1141.004 D2): under a box its
/// host replaced whole, which hides every block in it (a tab not yet built,
/// LLP 1075.003 §9.12); under a box a bar replaced with no block its host
/// gave on the way down to `slot`, `slot`'s own included, since the bar shows
/// such a block in a view of its own; under a box a bar keeps the room of,
/// which shows nothing it holds; or, with `authored`, under a box
/// authored `display: none`. `itself`: `slot`'s own cover counts too.
fn hidden_by(arena: &NodeArena, slot: u32, itself: bool, authored: bool) -> bool {
    let mut given = false;
    let mut at = Some(slot);
    while let Some(s) = at {
        let above = s != slot;
        if above || itself {
            match arena.cover(s) {
                Some(super::HostCover::Whole) => return true,
                Some(super::HostCover::Bar) if !given => return true,
                Some(super::HostCover::Room(_)) if above => return true,
                _ => {}
            }
        }
        if authored && above && arena.style(s).display == crate::Display::None {
            return true;
        }
        given |= arena.blocks.given(s).is_some();
        at = arena.parent(s);
    }
    false
}

pub(crate) fn closed_dialog(arena: &NodeArena, slot: u32) -> bool {
    !arena.alert_state.measured_dialogs.contains(slot)
        && !arena.blocks.holds(slot)
        && arena.props(slot).str(crate::PropId::SemanticTag) == Some("dialog")
}

/// Whether an ancestor of `slot` is `display: none`, as authored or as a box
/// a host replaced (`hidden_by`).
fn hidden_above(arena: &NodeArena, slot: u32) -> bool {
    hidden_by(arena, slot, false, true)
}

/// Whether `slot` is not laid out because it is, or is under, a box a host
/// replaced (`hidden_by`).
pub(crate) fn replaced_over(arena: &NodeArena, slot: u32) -> bool {
    hidden_by(arena, slot, true, false)
}

/// Whether an ancestor of `slot` is a box a host replaced that hides it (`hidden_by`).
fn replaced_above(arena: &NodeArena, slot: u32) -> bool {
    hidden_by(arena, slot, false, false)
}

/// What publication starts a block's root with: whether an ancestor hides
/// it, whether its whole subtree is published (it took or lost a block, or
/// what hides it, its content root's place or, in the document's surface,
/// the block's place changed), and where its content root starts: in the
/// block's space, or for a block in the document's surface
/// ([`BlockSpace::Document`]) in its parent's, which is published before
/// it. None of them for a root without a block.
pub(crate) fn publication_start(arena: &mut NodeArena, root: u32) -> (bool, bool, (f32, f32)) {
    let hidden =
        hidden_above(arena, root) || arena.cover(root).is_some_and(super::HostCover::replaces);
    let whole = arena.flags(root).has(NodeFlags::ATTACHED);
    // A block in the document's surface lies at its parent's border box, published before it
    let parent = arena.parent(root).map_or((0.0, 0.0), |p| {
        let f = arena.frame(p);
        (f.x, f.y)
    });
    let Some(held) = arena.blocks.held_mut(root) else {
        // A root the window's aspect-fit guide places starts at the guide's origin (LLP 1123 D16)
        let key = arena.key(root);
        let (origin, moved) = arena.blocks.root_fits_mut().publish(key);
        return (false, moved, origin);
    };
    let was = std::mem::replace(&mut held.hidden, hidden);
    let origin = match held.space {
        BlockSpace::Own => (0.0, 0.0),
        BlockSpace::Document => parent,
    };
    let moved = std::mem::replace(&mut held.origin, origin) != origin;
    let [top, _, _, left] = held.cleared;
    (
        hidden,
        whole || was != hidden || moved,
        (left + origin.0, top + origin.1),
    )
}

/// A block's part of its root's engine style. A root holds the absolutely
/// positioned boxes no positioned box inside it holds, so a `static` one is
/// `relative`. On an axis where the block is a maximum the root is sized as
/// a modal `dialog` is in its viewport: an automatic size is `fit-content`,
/// its border box is at most the maximum, and its insets and automatic
/// margins, which would place it against the edge being asked for, do not
/// apply. `fit-content` is what CSS gives an absolutely positioned box with
/// no inset, and the engine sizes one before it lays its children out, so
/// their percentages have their basis: under a maximum width a root that
/// is in flow is laid out as such a box, at its static position. `Fit`
/// uses the same placement, but supplies a ceiling only for an automatic
/// size; CSS's own minimum can exceed that ceiling.
///
/// A block in a box a host replaced whole (a tab not yet built, LLP
/// 1075.003 §9.12) is `display: none` as that box is: none of its subtree
/// is measured, and it is published hidden until the box is given back. A
/// box a bar replaced buries only the blocks its host did not give.
pub(crate) fn apply(
    arena: &NodeArena,
    slot: u32,
    block: Option<HostBlock>,
    s: &mut taffy::style::Style,
) {
    let Some(block) = block else {
        // A route waiting for the block its host presents it in is laid out nowhere until then, as a closed dialog is
        if closed_dialog(arena, slot) || arena.blocks.pending(slot) {
            s.display = taffy::Display::None;
        }
        return;
    };
    if replaced_above(arena, slot) {
        s.display = taffy::style::Display::None;
        return;
    }
    let (clear, no_keys) = (clearance(arena, slot), clearance_no_keys(arena, slot));
    let full_height = block.height;
    let block = super::keyboard::above_keys(arena, slot, block).less(clear);
    block.tactic.apply(s);
    let _env = crate::style::LayoutEnv::set(arena.env());
    placement::cyclic(block, s);
    let in_flow = !s.position.is_out_of_flow();
    if s.position == Position::Static {
        s.position = Position::Relative;
    }
    let basis = Some(block.width.length());
    let edges = s.padding.resolve_or_zero(basis, resolve_calc)
        + s.border.resolve_or_zero(basis, resolve_calc);
    let content_box = s.box_sizing == BoxSizing::ContentBox;
    let fill = |length: f32, edges: f32| {
        taffy::Dimension::length((length - if content_box { edges } else { 0.0 }).max(0.0))
    };
    if let BlockAxis::Fill(width) = block.width {
        s.size.width = fill(width, edges.horizontal_axis_sum());
        s.min_size.width = s.size.width;
        s.max_size.width = s.size.width;
    }
    if let BlockAxis::Fill(height) = block.height {
        s.size.height = fill(height, edges.vertical_axis_sum());
        s.min_size.height = s.size.height;
        s.max_size.height = s.size.height;
    }
    let ceiling = |most: f32, edges: f32, own: taffy::Dimension, basis: f32| {
        let most = (most - if content_box { edges } else { 0.0 }).max(0.0);
        let own = own.maybe_resolve(Some(basis), resolve_calc);
        taffy::Dimension::length(own.map_or(most, |own: f32| own.min(most)))
    };
    let unplaced = |inset: &mut Lpa, margin: &mut Lpa| {
        *inset = Lpa::auto();
        if margin.is_auto() {
            *margin = Lpa::length(0.0);
        }
    };
    // A region sets no ceiling: the engine sizes an absolutely positioned
    // box with no inset as `fit-content` in its available width, which the
    // block's length is, min-content winning, and down as its content.
    let capped = |axis: BlockAxis, auto: bool| match axis {
        BlockAxis::AtMost(_) => true,
        BlockAxis::Fit(_) => auto,
        BlockAxis::Is(_)
        | BlockAxis::Fill(_)
        | BlockAxis::Stretch(_)
        | BlockAxis::Region(_)
        | BlockAxis::Content(_)
        | BlockAxis::Inset(..) => false,
    };
    // An auto-width top-layer popover with no `position-area` preserves both
    // inline insets to stretch between them, and an `anchor()` card keeps its
    // inline insets and omits the viewport width ceiling so shrink-to-fit and
    // `fit-content` resolve against the inset-modified containing block
    // (CSS 2.1 §10.3.7).
    let eff = arena.effective_style(slot);
    let both_inline = s.size.width.is_auto() && !s.inset.left.is_auto() && !s.inset.right.is_auto();
    let keep_inline = matches!(block.width, BlockAxis::Fit(_))
        && !in_flow
        && arena.top_layer_slots.contains(slot)
        && eff.position_area == crate::PositionArea::None
        && (both_inline || crate::position_try::anchor::uses_anchor(&eff));
    if let BlockAxis::AtMost(most)
    | BlockAxis::Fit(most)
    | BlockAxis::Region(most)
    | BlockAxis::Content(most) = block.width
    {
        if !keep_inline {
            unplaced(&mut s.inset.left, &mut s.margin.left);
            unplaced(&mut s.inset.right, &mut s.margin.right);
        }
        if in_flow {
            s.position = Position::Absolute;
            (s.inset.top, s.inset.bottom) = (Lpa::auto(), Lpa::auto());
        }
        if !keep_inline && capped(block.width, s.size.width.is_auto()) {
            s.max_size.width = ceiling(most, edges.horizontal_axis_sum(), s.max_size.width, most);
        }
    }
    if let BlockAxis::AtMost(most)
    | BlockAxis::Fit(most)
    | BlockAxis::Region(most)
    | BlockAxis::Content(most) = block.height
    {
        unplaced(&mut s.inset.top, &mut s.margin.top);
        unplaced(&mut s.inset.bottom, &mut s.margin.bottom);
        if capped(block.height, s.size.height.is_auto()) {
            let basis = match full_height {
                BlockAxis::AtMost(full) => (full - no_keys[0] - no_keys[2]).max(0.0),
                _ => most,
            };
            s.max_size.height = ceiling(most, edges.vertical_axis_sum(), s.max_size.height, basis);
        }
    }
    if let BlockAxis::Inset(length, room) = block.height {
        let align = arena.effective_style(slot).align_self;
        if align == crate::AlignSelf::Auto {
            // The engine sizes the box between the two insets as any absolutely positioned
            // box (CSS 2 §10.6.4, CSS Sizing 4 §5): they leave `room` from the block's top,
            // where its host places it, and their `auto` margins are the host's. The bottom
            // inset is negative when `room` passes the viewport, as for a source scrolled
            // above it.
            if !s.position.is_out_of_flow() {
                s.position = Position::Absolute;
            }
            s.inset.top = Lpa::length(0.0);
            s.inset.bottom = Lpa::length(length - room);
            for margin in [&mut s.margin.top, &mut s.margin.bottom] {
                if margin.is_auto() {
                    *margin = Lpa::length(0.0);
                }
            }
        } else {
            unplaced(&mut s.inset.top, &mut s.margin.top);
            unplaced(&mut s.inset.bottom, &mut s.margin.bottom);
            // An authored `stretch` beats a ratio and a replaced box's natural size; any
            // other alignment leaves an automatic height its content's (CSS Position 3,
            // "Automatic Sizes of Absolutely-Positioned Boxes").
            if align == crate::AlignSelf::Stretch && s.size.height.is_auto() {
                let margins = s
                    .margin
                    .resolve_or_zero(basis, resolve_calc)
                    .vertical_axis_sum();
                let edge = if content_box {
                    edges.vertical_axis_sum()
                } else {
                    0.0
                };
                s.size.height = taffy::Dimension::length((room - margins - edge).max(0.0));
            }
        }
    }
    if matches!(block.width, BlockAxis::Stretch(_)) || matches!(block.height, BlockAxis::Stretch(_))
    {
        let margins = s.margin.resolve_or_zero(basis, resolve_calc);
        let stretch = |axis: BlockAxis, size: &mut taffy::Dimension, edges: f32, margins: f32| {
            if let (BlockAxis::Stretch(length), true) = (axis, size.is_auto()) {
                let edges = if content_box { edges } else { 0.0 };
                *size = taffy::Dimension::length((length - edges - margins).max(0.0));
            }
        };
        stretch(
            block.width,
            &mut s.size.width,
            edges.horizontal_axis_sum(),
            margins.horizontal_axis_sum(),
        );
        stretch(
            block.height,
            &mut s.size.height,
            edges.vertical_axis_sum(),
            margins.vertical_axis_sum(),
        );
    }
}

impl Kernel {
    /// Say that `view`, a route its host will present with a block of its own, waits for that block (LLP 1123, "a
    /// presented owner waits for its block"), or no longer does; whether that changed. Until the host gives the block
    /// (`set_host_block`, which ends the wait), the route has no layout box: none of its subtree is laid out in its
    /// parent's flow or published, and its geometry is unavailable, as a closed dialog's is. The host decides it before
    /// the layout of the batch that creates the route.
    pub fn set_pending(&mut self, view: ViewId, pending: bool) -> Result<bool, KernelError> {
        let slot = self
            .arena
            .slot_of(view)
            .ok_or(LayoutError::UnknownView(view))?;
        let changed = match pending && self.arena.blocks.given(slot).is_none() {
            true => self.arena.blocks.pending.insert(slot),
            false => self.arena.blocks.pending.remove(slot),
        };
        if changed {
            if let (Some(node), Some(layout)) = (self.arena.taffy(slot), self.layout.as_deref_mut())
            {
                layout.restyle(&self.arena, slot, node);
                layout.mark_dirty(node);
            }
        }
        Ok(changed)
    }

    /// Why [`Kernel::set_host_block`] would refuse `block` for the box `slot`: nonfinite or
    /// negative lengths, a root, an inline run, or an ordinary box while a content region is
    /// registered.
    pub(super) fn check_host_block(&self, slot: u32, block: HostBlock) -> Result<(), KernelError> {
        if !block.width.valid() || !block.height.valid() {
            return Err(LayoutError::InvalidOffer.into());
        }
        let refused = if self.arena.is_root(slot) {
            Some("a root is laid out in its offer")
        } else if self.arena.in_paragraph(slot) {
            Some("an inline run or image has no box of its own")
        } else if self.region.is_some()
            && !self.arena.top_layer_slots.contains(slot)
            && self.arena.props(slot).str(crate::PropId::SemanticTag) != Some("dialog")
        {
            Some("only a top-layer or dialog block while a content region is registered")
        } else {
            None
        };
        match refused {
            Some(why) => Err(LayoutError::HostBlock(why).into()),
            None => Ok(()),
        }
    }

    /// Give `view` a containing block, or take it back (`None`): at the next
    /// layout its subtree is laid out in the block, or in its parent again
    /// (in the viewport for a top-layer box, the block the kernel implies).
    /// Nonfinite or negative lengths are refused, as is a block for a root
    /// (the offer is its), for an inline run, and for an ordinary box while
    /// a content region is registered. Top-layer subtrees remain independent.
    pub fn set_host_block(
        &mut self,
        view: ViewId,
        block: Option<HostBlock>,
    ) -> Result<(), KernelError> {
        let slot = self
            .arena
            .slot_of(view)
            .ok_or(LayoutError::UnknownView(view))?;
        if let Some(b) = block {
            self.check_host_block(slot, b)?;
        }
        let before = self.arena.blocks.get(slot);
        let hosted = self.arena.hosted_readout(slot);
        // The block its host presents it in ends a route's wait (`set_pending`)
        if block.is_some() {
            self.arena.blocks.pending.remove(slot);
        }
        // Measure the readers under a box that gains or gives back a block again, which
        // changes the band they observe; a reader elsewhere that this moves has a frame
        // that moved
        let was_owner = owns(&self.arena, slot);
        let placed = self.arena.blocks.given(slot).is_some() != block.is_some();
        if placed {
            self.arena.observations.moved(slot);
        }
        self.arena.blocks.set(slot, block);
        if block.is_none() {
            // A bar item is a block the host gives: one implied in its place is not
            if let Some(held) = self.arena.blocks.held_mut(slot) {
                held.bar_item = false;
            }
        }
        self.block_changed(slot, before);
        // Gaining a host block or giving it back can change which child ends a covered box
        // (`cover.rs`), so the covered box above lays its bottom out again
        if was_owner != owns(&self.arena, slot) {
            if let Some(layout) = self.layout.as_deref_mut() {
                super::cover::chain_changed(&self.arena, layout, slot);
            }
            // And a content region measures again, as a cover's change makes it (`set_host_cover`)
            if let Some(region) = &mut self.region {
                region.intrinsic(slot);
            }
        }
        if hosted && !self.arena.hosted_readout(slot) {
            self.bar_text_changed(slot);
        }
        // Derive the owner segments' readers below a box whose host starts or stops placing
        // it while its implied block stands
        if placed && before.is_some() && self.arena.blocks.get(slot).is_some() {
            if was_owner != owns(&self.arena, slot) {
                // A native sheet can take over a measured dialog at the same size.
                self.restyle_block(slot);
                self.resize_content_root(slot);
                self.targets_moved(slot);
            } else {
                self.segments_moved(slot);
            }
        }
        Ok(())
    }

    /// Each top-layer box's block made the viewport, and a box that left the
    /// top layer (or became a root or an inline run, or its host replaced
    /// it whole) its own again: HTML's
    /// top layer, where `width: 50%` is half the viewport whatever box the
    /// popover was written in. Before each layout, after the viewport is
    /// the offer's; until a definite offer has given a viewport there is
    /// none, and a top-layer box stays in its positioned ancestor.
    pub(super) fn imply_blocks(&mut self) -> bool {
        let (wants, moved) = self.implied_changes();
        let mut changed = !moved.is_empty();
        for (slot, want) in wants {
            let before = self.arena.blocks.get(slot);
            self.arena.blocks.imply(slot, want);
            if before != self.arena.blocks.get(slot) {
                changed = true;
            }
            self.block_changed(slot, before);
        }
        // A block moved under a box replaced whole, or out from under one
        // (its ancestors reparented), is styled again: `apply` reads that.
        for slot in moved {
            self.restyle_block(slot);
        }
        // Derive the raw readers and the owner segments' readers again below
        // each box that joined or left the top layer
        for slot in std::mem::take(&mut self.arena.observations.targets.moved) {
            if self.arena.is_live(slot) {
                self.targets_moved(slot);
            }
        }
        changed
    }

    /// What `imply_blocks` would change: each box whose implied block is
    /// to be another, and each block root to be styled again.
    fn implied_changes(&self) -> (Vec<(u32, Option<HostBlock>)>, Vec<u32>) {
        let arena = &self.arena;
        let dialogs = &arena.alert_state.measured_dialogs;
        if arena.top_layer_slots.is_empty() && dialogs.is_empty() && !arena.blocks.any() {
            return (Vec::new(), Vec::new());
        }
        let (env, lifted) = (arena.env(), &arena.top_layer_slots);
        let (width, height) = (env.viewport_width, env.viewport_height);
        let viewport = (width > 0.0 && height > 0.0).then_some(HostBlock {
            tactic: Default::default(),
            width: BlockAxis::Fit(width),
            height: BlockAxis::Fit(height),
        });
        // A terminal or an intrinsic measurement can leave one viewport axis
        // indefinite. On that axis the dialog sizes to its content.
        let dialog_width = if width > 0. {
            BlockAxis::Fit(width)
        } else {
            BlockAxis::Content(0.)
        };
        let mut slots = arena.blocks.implied_slots();
        slots.extend(lifted.iter().filter(|s| arena.blocks.implied(*s).is_none()));
        slots.extend(
            dialogs
                .iter()
                .filter(|s| !lifted.contains(*s) && arena.blocks.implied(*s).is_none()),
        );
        let wants: Vec<_> = slots
            .into_iter()
            .map(|slot| {
                let boxed = !arena.is_root(slot)
                    && !arena.in_paragraph(slot)
                    && arena.cover(slot) != Some(super::HostCover::Whole);
                let wanted = if arena.props(slot).str(crate::PropId::SemanticTag) == Some("dialog")
                {
                    (boxed && dialogs.contains(slot)).then(|| {
                        let occupancy =
                            super::keyboard::modal_dialog_occupancy(arena, slot, (width, height));
                        let dialog_height = if height > 0. {
                            BlockAxis::Fit((height - occupancy).max(0.))
                        } else {
                            BlockAxis::Content(0.)
                        };
                        HostBlock {
                            tactic: Default::default(),
                            width: dialog_width,
                            height: dialog_height,
                        }
                    })
                } else {
                    viewport.filter(|_| boxed && lifted.contains(slot))
                };
                (slot, wanted)
            })
            .filter(|&(slot, want)| arena.blocks.implied(slot) != want)
            .collect();
        let moved: Vec<u32> = (arena.blocks.list.iter())
            .filter(|b| b.buried != replaced_above(arena, b.slot))
            .map(|b| b.slot)
            .collect();
        (wants, moved)
    }

    /// Whether `view` is a top-layer box under its current rows, including
    /// while its host covers it whole because it is closed. An inline run
    /// that says `popover` is not: it stays in its paragraph.
    pub fn is_top_layer(&self, view: ViewId) -> bool {
        self.arena
            .slot_of(view)
            .is_some_and(|s| crate::style::top_layer::is_box(&self.arena, s))
    }

    /// Derive again the lengths in container units below `slot`, a block's
    /// root whose content root, which they read, may have resized, or whose
    /// box joined or left the top layer, where it is no owner (LLP 1123 D16).
    fn resize_content_root(&mut self, slot: u32) {
        let sized = super::readers::container_readers(&self.arena, slot);
        self.restyle_readers(&sized);
        // Resolve the relative rows in container units again, which are resolved apart from
        // the others (`txn::relative`)
        let mut queued = false;
        for &s in &sized {
            queued |= super::owner::queue_contained(&mut self.arena, s);
        }
        if queued {
            let mut unmirrored = crate::layout::Unmirrored;
            let layout = self.layout.as_deref_mut().unwrap_or(&mut unmirrored);
            let mut touched = Vec::new();
            crate::txn::relative::resolve_queued(&mut self.arena, layout, &mut touched);
            self.restyled.extend(touched);
        }
    }

    /// Whether the host shows `view`, a block it gave, as a navigation bar's
    /// item (LLP 1141.004 D3): a readout that takes the bar's type for what
    /// it leaves unsaid. A block taken back is no item. Returns whether that
    /// changed, which a layout then owes; refused for a view with no given
    /// block.
    pub fn set_bar_item(&mut self, view: ViewId, item: bool) -> Result<bool, KernelError> {
        let slot = self
            .arena
            .slot_of(view)
            .ok_or(LayoutError::UnknownView(view))?;
        let Some(held) = (self.arena.blocks.held_mut(slot)).filter(|b| b.given.is_some()) else {
            return match item {
                true => Err(LayoutError::HostBlock("a bar item is a block its host gives").into()),
                false => Ok(false),
            };
        };
        if held.bar_item == item {
            return Ok(false);
        }
        held.bar_item = item;
        self.bar_text_changed(slot);
        Ok(true)
    }

    /// The readouts that came to take a bar's type, or stopped, since the
    /// last call (LLP 1141.004 D3). Their rows changed outside the commit
    /// that styled them, so a host sends their subtrees' rows again.
    pub fn take_bar_text_flips(&mut self) -> Vec<ViewId> {
        std::mem::take(&mut self.arena.bar_text.flips)
    }

    /// `slot`'s text and symbol measured again in the type a bar gives it,
    /// or no longer gives it, and its descendants that inherit it, the
    /// lengths that read its font included (LLP 1141.004 D3).
    fn bar_text_changed(&mut self, slot: u32) {
        let mut unmirrored = crate::layout::Unmirrored;
        let layout = self.layout.as_deref_mut().unwrap_or(&mut unmirrored);
        let mut touched = Vec::new();
        crate::arena::bar_text::bar_type_changed(&mut self.arena, layout, slot, &mut touched);
        crate::txn::relative::resolve_queued(&mut self.arena, layout, &mut touched);
        self.restyled.extend(touched);
    }

    /// `slot`'s block root styled again, as its block or what is above it
    /// now says.
    pub(super) fn restyle_block(&mut self, slot: u32) {
        let buried = replaced_above(&self.arena, slot);
        if let Some(held) = self.arena.blocks.held_mut(slot) {
            held.buried = buried;
        }
        if let (Some(node), Some(layout)) = (self.arena.taffy(slot), self.layout.as_deref_mut()) {
            layout.restyle(&self.arena, slot, node);
            layout.mark_dirty(node);
        }
    }

    /// `slot`'s block was `before`: restyled for the one it has now, and if
    /// it gained or lost one, moved out of its parent's layout or into it.
    fn block_changed(&mut self, slot: u32, before: Option<HostBlock>) {
        let block = self.arena.blocks.get(slot);
        if before == block {
            return;
        }
        self.restyle_block(slot);
        // A block taken back is laid out no more, so its readers are derived here, and
        // a given one's when it is laid out (`clear_block`)
        if block.is_none() {
            self.resize_content_root(slot);
        }
        if before.is_some() == block.is_some() {
            return;
        }
        if self.arena.observations.bars.styled.contains(slot) {
            self.bar_block_changed(slot);
        }
        self.targets_moved(slot);
        if let Some(region) = &mut self.region {
            if !self.arena.top_layer_slots.contains(slot)
                && self.arena.is_ancestor(region.binding.content.index, slot)
            {
                region.invalidate();
            }
        }
        // It leaves its parent's layout, or returns to it: published whole
        // in the space it is now in, and its parent's children again.
        self.arena.flags_mut(slot).insert(NodeFlags::ATTACHED);
        if let Some(parent) = self.arena.parent(slot) {
            self.arena
                .flags_mut(parent)
                .insert(NodeFlags::CHILDREN_DIRTY);
            if let (Some(node), Some(layout)) =
                (self.arena.taffy(parent), self.layout.as_deref_mut())
            {
                layout.sync_children(&self.arena, parent, node);
                layout.mark_dirty(node);
            }
        }
    }

    /// The containing block `view` is laid out in: its host's, or for a
    /// top-layer box the viewport, as of the last layout.
    pub fn host_block(&self, view: ViewId) -> Option<HostBlock> {
        self.arena.blocks.get(self.arena.slot_of(view)?)
    }

    /// How `view`'s host shows its block against the route its stack has on
    /// top (LLP 1127): beside it as a split's list column, under it as a
    /// split's detail under the list that overlays it, or in its stack.
    pub fn host_block_shown(&self, view: ViewId) -> BlockShown {
        self.arena
            .slot_of(view)
            .map_or(BlockShown::InStack, |slot| self.arena.blocks.shown(slot))
    }

    /// Say how `view`'s block is shown against its stack's top; whether that
    /// changed. Layout does not read it: the runner's liveness does.
    pub fn set_host_block_shown(&mut self, view: ViewId, shown: BlockShown) -> bool {
        match self.arena.slot_of(view) {
            Some(slot) => self.arena.blocks.set_shown(slot, shown),
            None => false,
        }
    }

    /// `view`'s node, unless it is laid out in a block of its own (a
    /// host's, or a popover's viewport): its frame is in that block's space,
    /// not its parent's.
    pub fn node_unblocked(&self, view: ViewId) -> Option<crate::NodeRef<'_>> {
        self.node(view).filter(|_| self.host_block(view).is_none())
    }

    /// Whether `view`'s block is the one the kernel implies (a top-layer
    /// box's, the viewport), no host having given it one.
    pub fn host_block_implied(&self, view: ViewId) -> bool {
        let Some(slot) = self.arena.slot_of(view) else {
            return false;
        };
        let held = self.arena.blocks.held(slot);
        held.is_some_and(|b| b.given.is_none())
    }

    /// The used size of `view`'s block as last laid out: the given length
    /// where the block is the size, and where it is a maximum the root's
    /// border box and margins with what the host clears around its content
    /// root, clamped only for `AtMost`. Zero while the root is hidden;
    /// `None` when `view` has no block.
    pub fn host_block_size(&self, view: ViewId) -> Option<(f32, f32)> {
        let slot = self.arena.slot_of(view)?;
        self.arena.blocks.held(slot).map(|b| b.used)
    }

    /// The blocks under `root`, each with its offer: the lengths the host
    /// gave less what it clears for a content root, which a maximum's root
    /// is sized inside (`apply`). A block whose clearance or bars' slots
    /// changed since its last layout, by a band or what its root takes of it,
    /// is restyled, and published whole where its content root's corner
    /// moved, which moves every frame in it (@ref LLP 1123 D3).
    fn blocks_under(&mut self, root: u32) -> Vec<(u32, Offer)> {
        let arena = &self.arena;
        let under = |b: &&Held| b.slot != root && arena.is_ancestor(root, b.slot);
        // Outer blocks first: a block in the document's surface lies where its parent was published
        let depth = |slot: u32| std::iter::successors(Some(slot), |&s| arena.parent(s)).count();
        let mut clears: Vec<_> = (arena.blocks.list.iter().enumerate())
            .filter(|(_, b)| under(b))
            .map(|(i, b)| {
                let (offset, from_size) = match is_owner(arena, b) {
                    true => own_placement(arena, b),
                    false => ([0.0; 4], [false; 4]),
                };
                (
                    depth(b.slot),
                    i,
                    offset,
                    from_size,
                    cleared_at(arena, b, offset),
                )
            })
            .collect();
        clears.sort_by_key(|&(depth, i, _, _, _)| (depth, i));
        clears
            .into_iter()
            .map(|(_, i, offset, from_size, clear)| self.clear_block(i, offset, from_size, clear))
            .collect()
    }

    /// Give the `i`th block its placement `(offset, from_size)` and clearance
    /// `clear`, and return its root and offer: the block less the clearance. A
    /// clearance or bars' slots that changed restyle the block, and a clearance
    /// that moved the content root's corner publishes it whole.
    fn clear_block(
        &mut self,
        i: usize,
        offset: [f32; 4],
        from_size: [bool; 4],
        clear: [f32; 4],
    ) -> (u32, Offer) {
        let held = &self.arena.blocks.list[i];
        let owner = is_owner(&self.arena, held);
        let content = fixed_lengths(&self.arena, held, clear);
        let slots = bar_slots_at(&self.arena, held, offset, clear);
        let regions = region_slots_at(&self.arena, held, offset, from_size, clear);
        let no_keys = cleared_taking_at(&self.arena, held, offset, true, false);
        let cap = super::keyboard::key_cap(&self.arena, held.slot, held.block);
        let held = &mut self.arena.blocks.list[i];
        let (slot, inner) = (held.slot, held.block.less(clear));
        // An at-most owner's percentage basis stays its no-keyboard maximum (LLP 1123 D7)
        let offer_h = match held.block.height {
            BlockAxis::AtMost(full) => (full - no_keys[0] - no_keys[2]).max(0.0),
            _ => inner.height.length(),
        };
        let was = std::mem::replace(&mut held.cleared, clear);
        held.offset = owner.then_some(offset);
        let cap_moved = std::mem::replace(&mut held.key_cap, cap) != cap;
        let slotted = std::mem::replace(&mut held.slots, slots) != slots;
        let slotted = (std::mem::replace(&mut held.regions, regions) != regions) || slotted;
        let moved = std::mem::replace(&mut held.content, content) != content;
        let resized = held.read_off.replace(false) || moved;
        if was != clear || cap_moved || slotted {
            self.restyle_block(slot);
        }
        if resized {
            self.resize_content_root(slot);
        }
        if (was[0], was[3]) != (clear[0], clear[3]) {
            self.arena.flags_mut(slot).insert(NodeFlags::ATTACHED);
        }
        (slot, Offer::definite(inner.width.length(), offer_h))
    }

    /// Lay `root` out under `offer`, then each subtree with a block under
    /// it in its block, and publish them: one receipt, the page's nodes
    /// first and each block's after.
    pub(super) fn lay_out_roots(
        &mut self,
        root: u32,
        offer: Offer,
    ) -> Result<LayoutReceipt, LayoutError> {
        let mut receipt = layout::compute(
            &mut self.arena,
            engine(&mut self.layout),
            self.measurer.as_mut(),
            root,
            offer,
        )?;
        self.lay_out_blocks(root, &mut receipt)?;
        Ok(receipt)
    }

    /// Lay each subtree with a block under `root` out in its block and
    /// publish it, into `receipt`: after the page's nodes, or a content
    /// region's (a top-layer box leaves the region's trial).
    pub(super) fn lay_out_blocks(
        &mut self,
        root: u32,
        receipt: &mut LayoutReceipt,
    ) -> Result<(), LayoutError> {
        if !self.arena.blocks.any() {
            return Ok(());
        }
        for (slot, offer) in self.blocks_under(root) {
            let tree = engine(&mut self.layout);
            let provisional = tree.provisional_chrome();
            let part = layout::compute(&mut self.arena, tree, self.measurer.as_mut(), slot, offer);
            // One answer for the whole layout: a stand-in measure anywhere.
            tree.keep_provisional_chrome(provisional);
            let part = part?;
            let used = self.used_size(slot);
            let held = self.arena.blocks.held_mut(slot);
            let moved = held.is_some_and(|b| std::mem::replace(&mut b.used, used) != used);
            receipt.changed.extend(part.changed);
            receipt.updated.extend(part.updated);
            let key = self.arena.key(slot);
            if moved && !receipt.updated.contains(&key) {
                receipt.updated.push(key);
            }
            receipt.flow_changed.extend(part.flow_changed);
            receipt.restyled.extend(part.restyled);
            receipt.flow_skipped.extend(part.flow_skipped);
            receipt.fragment_skipped = part.fragment_skipped;
            receipt.flow_passes += part.flow_passes;
            receipt.flow_comparisons += part.flow_comparisons;
        }
        Ok(())
    }

    /// Lay each subtree with a block under `root` out in the engine alone,
    /// publishing nothing: what a measurement of authored heights reads.
    pub(super) fn lay_out_blocks_unpublished(&mut self, root: u32) -> Result<(), LayoutError> {
        if !self.arena.blocks.any() {
            return Ok(());
        }
        for (slot, offer) in self.blocks_under(root) {
            if let Some(node) = self.arena.taffy(slot) {
                engine(&mut self.layout).compute(
                    node,
                    offer,
                    &self.arena,
                    self.measurer.as_mut(),
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn used_size(&self, slot: u32) -> (f32, f32) {
        let shown = !self.arena.flags(slot).has(NodeFlags::HIDDEN);
        let tree = self.layout.as_deref().and_then(LayoutMirror::tree_ref);
        let (Some(held), Some(node), Some(tree)) = (
            self.arena.blocks.held(slot),
            self.arena.taffy(slot).filter(|_| shown),
            tree,
        ) else {
            return (0.0, 0.0);
        };
        used_in(
            super::keyboard::above_keys(&self.arena, slot, held.block),
            held.cleared,
            &tree.layout(node),
        )
    }
}

/// A block root's used size from its engine layout: the given length where
/// the block is the size, and where it is a maximum or a fit its border box
/// and margins with what the host cleared around its content root, `clear`,
/// clamped only for `AtMost`.
fn used_in(block: HostBlock, clear: [f32; 4], l: &taffy::tree::Layout) -> (f32, f32) {
    let [top, right, bottom, left] = clear;
    let axis = |axis: BlockAxis, end: f32| match axis {
        BlockAxis::Is(length) | BlockAxis::Fill(length) | BlockAxis::Stretch(length) => length,
        BlockAxis::AtMost(most) => end.clamp(0.0, most),
        BlockAxis::Fit(_) | BlockAxis::Region(_) | BlockAxis::Content(_) | BlockAxis::Inset(..) => {
            end.max(0.0)
        }
    };
    (
        axis(
            block.width,
            left + l.location.x + l.size.width + l.margin.right + right,
        ),
        axis(
            block.height,
            top + l.location.y + l.size.height + l.margin.bottom + bottom,
        ),
    )
}
