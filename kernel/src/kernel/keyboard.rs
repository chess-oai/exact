//! The keyboard (LLP 1123 D7): what the host reports of it for each content
//! owner and for the session, the depth it occupies there, what an owner's
//! root clears of it, which the first root's `interactive-widget` decides
//! (LLP 1008 §9), and what each box reads of it.
//!
//! The host reads the keyboard from guides of its own in each window and
//! converts their frame into each owner's coordinates (D7, "What the host
//! reports"), so nothing here is a measurement of the kernel's: a frame, a
//! docked state and a policy, each as reported.
use super::area::{scroll_axes, Space};
use super::block::BlockAxis;
use super::{ignore, Kernel};
use crate::arena::NodeArena;
use crate::error::{KernelError, LayoutError};
use crate::generated::SafeAreaIgnore;
use crate::id::{IdMap, IdSet, ViewId};

/// What the host reports of the keyboard for one content owner, in its
/// block's space (D2), or for the session, in the document's: a docked
/// keyboard's frame, or an undocked keyboard's rectangle, which occupies
/// nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyboard {
    /// Its x, y, width and height.
    pub frame: [f32; 4],
    /// Whether UIKit docks it: the host's guide that does not follow
    /// undocked keyboards has height (D7).
    pub docked: bool,
}

/// What an owner's host reports of its keyboard (D2, D7): nothing, where it does not know, as
/// before its window's first keyboard editor; that it is dismissed; or the keyboard that shows.
/// Layout takes an unreported keyboard as a dismissed one; D6's facts tell them apart.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum KeyboardReport {
    /// The host does not know.
    #[default]
    Unreported,
    /// No keyboard shows.
    Dismissed,
    /// This keyboard shows.
    Shown(Keyboard),
}

impl KeyboardReport {
    /// The keyboard that shows, if one does.
    pub fn shown(self) -> Option<Keyboard> {
        match self {
            KeyboardReport::Shown(k) => Some(k),
            _ => None,
        }
    }
}

/// D6's keyboard facts for a box (D7), in its owner's space, or the document's outside every
/// owner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyboardFacts {
    /// The box's guide, x y width height: the keyboard's frame while one shows, docked or
    /// undocked, as a guide that follows an undocked keyboard and leaves out the bottom safe area
    /// gives it, and while it is dismissed a rectangle of no height along the box's bottom;
    /// `None` where the kernel is not told where the box lies.
    pub guide: Option<[f32; 4]>,
    /// The owner's occupancy: the docked keyboard's overlap with its allocation, as a rectangle
    /// along the allocation's bottom, of no height where it occupies nothing.
    pub occupancy: [f32; 4],
    /// Whether a docked keyboard shows.
    pub docked: bool,
}

/// What layout does with the keyboard: the first root's
/// `interactive-widget` (LLP 1008 §9), which the host reads and reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardPolicy {
    /// Each owner's content root ends at what its root clears on the bottom
    /// edge, the keyboard's occupancy included (D3).
    ResizesContent,
    /// Layout keeps its size, and scrollers take the keyboard as a content
    /// inset (D14).
    ResizesVisual,
    /// Nothing is cleared; a box places itself by its observation.
    OverlaysContent,
}

impl KeyboardPolicy {
    /// Every policy, in wire order.
    pub const ALL: [KeyboardPolicy; 3] = [
        KeyboardPolicy::ResizesContent,
        KeyboardPolicy::ResizesVisual,
        KeyboardPolicy::OverlaysContent,
    ];
}

/// What the host reports of a paired search's receiving owner (LLP 1127.000 D2; LLP 1123's paired
/// search rule): its results, or the route whose list shows while they hide. Its band is the
/// ordinary band, sourced apart from UIKit's raw band, which can hold the keys and the search
/// field. Its scrollers take the keys and the eligible field as one obstruction, under
/// `resizes-content` as under `resizes-visual`, and its content root clears neither.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PairedSearch {
    /// The eligible search field in the owner's block space, x y width height: the capsule UIKit
    /// floats it in, the field UIKit carried onto the keys, or with the keys away the band UIKit
    /// keeps for the field in the owner's safe area; `None` where none is eligible, as for a
    /// results root whose `keyboardAvoidance` is `none`.
    pub field: Option<[f32; 4]>,
}

/// The keyboard as the host last reported it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Keyboards {
    /// Each owner root's keyboard, absent while it is dismissed, with the
    /// width and height of the owner view it was converted into.
    owners: IdMap<u32, (Keyboard, (f32, f32))>,
    /// The policy; `None` until the host reports one, when the keyboard lays
    /// nothing out, as a host that gives no block lays out as before.
    pub(crate) policy: Option<KeyboardPolicy>,
    /// The session's keyboard, in the document's space, which the boxes
    /// outside every owner read (D7).
    session: Option<Keyboard>,
    /// The owner roots whose hosts reported their keyboard, shown or dismissed.
    reported: IdSet<u32>,
    /// Whether the host reported the session's keyboard.
    session_reported: bool,
    /// The owner roots a paired search receives in ([`PairedSearch`]).
    paired: IdMap<u32, PairedSearch>,
    /// The owner roots that hold the keyboard's editor, whose keyboard toolbars ride the keys.
    editors: IdSet<u32>,
}

impl Keyboards {
    /// What a reset keeps: the policy and the session's keyboard, which are
    /// the session's. Each owner's keyboard goes with the tree, as its band
    /// does.
    pub(crate) fn after_reset(&self) -> Self {
        Keyboards {
            policy: self.policy,
            session: self.session,
            session_reported: self.session_reported,
            ..Default::default()
        }
    }

    /// Forget a freed owner's keyboard, whose slot a new node may take.
    pub(crate) fn forget(&mut self, slot: u32) {
        self.owners.remove(&slot);
        self.reported.remove(&slot);
        self.paired.remove(&slot);
        self.editors.remove(&slot);
    }

    /// The document's virtual-keyboard intersection rectangle for `env(keyboard-inset-*)`
    /// when the host has reported the session keyboard; `None` when unreported so direct
    /// `set_env` / `set_keyboard_inset` callers keep control.
    pub(crate) fn session_keyboard_rect(&self, viewport: (f32, f32)) -> Option<crate::Rect> {
        if !self.session_reported {
            return None;
        }
        Some(session_keyboard_rect(self.session, viewport))
    }
}

/// The intersection of a session keyboard frame with the layout viewport `[0, vw] × [0, vh]`,
/// or empty when dismissed or outside the viewport (W3C VirtualKeyboard API §4.3).
fn session_keyboard_rect(keyboard: Option<Keyboard>, (vw, vh): (f32, f32)) -> crate::Rect {
    let Some(k) = keyboard else {
        return crate::Rect::default();
    };
    let [x, y, w, h] = k.frame;
    if vw > 0.0 && vh > 0.0 {
        let x0 = x.clamp(0.0, vw);
        let y0 = y.clamp(0.0, vh);
        let x1 = (x + w).clamp(0.0, vw);
        let y1 = (y + h).clamp(0.0, vh);
        let rw = (x1 - x0).max(0.0);
        let rh = (y1 - y0).max(0.0);
        if rw > 0.0 && rh > 0.0 {
            crate::Rect::new(x0, y0, rw, rh)
        } else {
            crate::Rect::default()
        }
    } else if w > 0.0 && h > 0.0 {
        crate::Rect::new(x.max(0.0), y.max(0.0), w, h)
    } else {
        crate::Rect::default()
    }
}

/// How deep a docked session keyboard overlaps `viewport` for the measured
/// modal dialog `slot` under `resizes-content`: zero for popovers, under other
/// policies, when `slot` ignores the keyboard bottom edge, when no docked
/// session keyboard overlaps `viewport` (including hosts that already shrink
/// `env.viewport_height` above the keyboard), or when `viewport` has no
/// definite height.
pub(super) fn modal_dialog_occupancy(arena: &NodeArena, slot: u32, viewport: (f32, f32)) -> f32 {
    let keyboards = &arena.observations.keyboards;
    if viewport.1 <= 0.0
        || keyboards.policy != Some(KeyboardPolicy::ResizesContent)
        || arena.props(slot).str(crate::PropId::SemanticTag) != Some("dialog")
        || arena.props(slot).str(crate::PropId::Popover).is_some()
        || ignore::edges(arena, slot, SafeAreaIgnore::Keyboard)[2]
    {
        return 0.0;
    }
    keyboards.session.map_or(0.0, |k| overlap(&k, viewport))
}

/// The depth the keyboard occupies on `slot`'s bottom edge: a docked
/// keyboard's overlap with the owner's allocation, the owner view's bounds
/// its frame was converted into, from their bottom up to the keyboard's top
/// (D7). Nothing for an undocked keyboard, for none, or for a box with no
/// allocation. The bounds are those when the host reported it, so a trial
/// that weighs another block keeps the occupancy the owner has.
pub(crate) fn occupancy(arena: &NodeArena, slot: u32) -> f32 {
    match arena.observations.keyboards.owners.get(&slot) {
        Some((keyboard, bounds)) => overlap(keyboard, *bounds),
        None => 0.0,
    }
}

/// The depth a docked `keyboard` occupies of bounds `(width, height)` in its
/// space: its overlap with them, from their bottom up to its top; nothing
/// for an undocked keyboard, an empty frame, or one clear of them.
fn overlap(keyboard: &Keyboard, (width, height): (f32, f32)) -> f32 {
    let [x, y, w, h] = keyboard.frame;
    let overlaps = w > 0.0 && h > 0.0 && x < width && x + w > 0.0 && y < height && y + h > 0.0;
    match keyboard.docked && overlaps {
        true => height - y.max(0.0),
        false => 0.0,
    }
}

/// The policy `owner`'s keyboard is laid out by: the session's, except that a paired search's
/// owner ([`PairedSearch`]) gives the keys to its scrollers under `resizes-content` as under
/// `resizes-visual`, so its scrollers keep their drawn frames.
fn policy_in(arena: &NodeArena, owner: Option<u32>) -> Option<KeyboardPolicy> {
    let keyboards = &arena.observations.keyboards;
    match keyboards.policy {
        Some(KeyboardPolicy::ResizesContent)
            if owner.is_some_and(|o| keyboards.paired.contains_key(&o)) =>
        {
            Some(KeyboardPolicy::ResizesVisual)
        }
        policy => policy,
    }
}

/// How deep the bottom obstruction lies in `space`, up from its bottom, where its scrollers take
/// the keyboard: the docked keyboard's depth, and in a paired search's owner the deepest of the
/// ordinary band, the eligible field and the docked keys, the field joining the keys across the
/// gap UIKit leaves between them.
fn obstruction(arena: &NodeArena, space: &Space) -> f32 {
    let keys = docked_depth(arena, space);
    let Some(paired) = space
        .owner
        .and_then(|o| arena.observations.keyboards.paired.get(&o))
    else {
        return keys;
    };
    let band = space.band.map_or(0.0, |b| b[2]);
    let field = paired.field.map_or(0.0, |[x, y, w, h]| {
        let (width, height) = space.size;
        match h > 0.0 && x < width && x + w > 0.0 {
            true => (height - y).max(0.0),
            false => 0.0,
        }
    });
    keys.max(band).max(field)
}

/// How deep the docked keyboard lies in `space`, up from its bottom: its
/// owner's occupancy, or outside every owner the session's keyboard's
/// overlap with the viewport (D7).
fn docked_depth(arena: &NodeArena, space: &Space) -> f32 {
    match space.owner {
        Some(owner) => occupancy(arena, owner),
        None => (arena.observations.keyboards.session).map_or(0.0, |k| overlap(&k, space.size)),
    }
}

/// What `slot`'s host clears of the keyboard around its content root, top
/// right bottom left: on the bottom edge its occupancy under
/// `resizes-content`, unless the root takes the keyboard region (D3, D4).
/// It covers the band and the root's additional inset where it is deeper,
/// and the root's safe-area padding stacks on it ([`super::block`]).
pub(crate) fn cover(arena: &NodeArena, slot: u32) -> [f32; 4] {
    if !resizes_owner(arena, slot) {
        return [0.0; 4];
    }
    [0.0, 0.0, occupancy(arena, slot), 0.0]
}

/// Whether `slot`'s content root clears the keyboard region under `resizes-content`.
pub(crate) fn resizes_owner(arena: &NodeArena, slot: u32) -> bool {
    let keyboards = &arena.observations.keyboards;
    policy_in(arena, Some(slot)) == Some(KeyboardPolicy::ResizesContent)
        && !keyboards.owners.is_empty()
        && !ignore::edges(arena, slot, SafeAreaIgnore::Keyboard)[2]
}

/// Where a docked keyboard is reported at or below an at-most block's top under
/// `resizes-content`, the bounds it was measured on cap the block so the keys never grow it
/// and never let the content root extend past them (LLP 1123 D7).
pub(crate) fn key_cap(arena: &NodeArena, slot: u32, block: super::block::HostBlock) -> Option<f32> {
    let BlockAxis::AtMost(most) = block.height else {
        return None;
    };
    if !resizes_owner(arena, slot) {
        return None;
    }
    let &(keyboard, (w, h)) = arena.observations.keyboards.owners.get(&slot)?;
    let [kx, ky, kw, kh] = keyboard.frame;
    if !keyboard.docked || kx >= w || kx + kw <= 0.0 || ky + kh <= 0.0 {
        return None;
    }
    let cap = most.min(h);
    (cap < most).then_some(cap)
}

/// `block` with its `AtMost` height capped by [`key_cap`], where a docked keyboard applies.
pub(crate) fn above_keys(
    arena: &NodeArena,
    slot: u32,
    block: super::block::HostBlock,
) -> super::block::HostBlock {
    match key_cap(arena, slot, block) {
        Some(cap) => super::block::HostBlock {
            height: BlockAxis::AtMost(cap),
            ..block
        },
        None => block,
    }
}

/// How far in from the bottom of `owner`'s allocation its keyboard layer
/// reaches, the layer that every box inside the root observes or takes on
/// that edge (D4, D9): the occupancy under `resizes-content`, whether or not
/// the root itself takes the keyboard region, as every UIKit view has a
/// keyboard guide of its own whatever its superviews do; nothing under the
/// other policies, where the keyboard region lays nothing out.
pub(crate) fn layer(arena: &NodeArena, owner: u32) -> f32 {
    match policy_in(arena, Some(owner)) {
        Some(KeyboardPolicy::ResizesContent) => occupancy(arena, owner),
        _ => 0.0,
    }
}

/// The keyboard layer that reaches `slot` in `space`: its owner's ([`layer`]),
/// past every scroller between them that passes it ([`past_scrollers`]), as a
/// scroller takes the area that reaches it (D9). Content at rest below a
/// scroller's fold lies in the layer only by its scroll offset at zero, so
/// a scroller that does not pass the layer gives its content none.
pub(crate) fn layer_at(arena: &NodeArena, slot: u32, space: &Space) -> f32 {
    let layer = space.owner.map_or(0.0, |owner| layer(arena, owner));
    match layer > 0.0 && past_scrollers(arena, slot, space, layer) {
        true => layer,
        false => 0.0,
    }
}

/// Whether the docked keyboard, `depth` deep in `space`, reaches `slot` past
/// the scrollers between it and its layout's root, each of which passes it
/// ([`passes`]).
fn past_scrollers(arena: &NodeArena, slot: u32, space: &Space, depth: f32) -> bool {
    let policy = policy_in(arena, space.owner);
    if !matches!(
        policy,
        Some(KeyboardPolicy::ResizesContent | KeyboardPolicy::ResizesVisual)
    ) {
        return true;
    }
    let mut above = (space.root != Some(slot))
        .then(|| arena.parent(slot))
        .flatten();
    let mut via = slot;
    while let Some(s) = above {
        // A scroller's bar lies on its scrollport, on the incoming side of what it takes (D12)
        if super::area::takes_from(arena, s, via) && !passes(arena, s, space, depth) {
            return false;
        }
        via = s;
        above = (space.root != Some(s)).then(|| arena.parent(s)).flatten();
    }
    true
}

/// Whether the scroller `s` passes the docked keyboard, `depth` deep in
/// `space`, to its content rather than taking it (D7, D9). Under
/// `resizes-content` it passes it where it ignores the keyboard region on
/// the bottom edge and its box reaches the keyboard's top; under
/// `resizes-visual` a vertical scroller that observes the keyboard region
/// takes it as its content inset (D14), and one that ignores it, or one that
/// scrolls only sideways, passes it; under the other policies none takes it.
pub(super) fn passes(arena: &NodeArena, s: u32, space: &Space, depth: f32) -> bool {
    let ignores = || ignore::edges(arena, s, SafeAreaIgnore::Keyboard)[2];
    match policy_in(arena, space.owner) {
        Some(KeyboardPolicy::ResizesContent) => {
            let tolerance = super::area::tolerance(arena);
            ignores() && space.edges(arena, s)[2] <= depth + tolerance
        }
        Some(KeyboardPolicy::ResizesVisual) => ignores() || !scroll_axes(arena, s).1,
        _ => true,
    }
}

/// D14's keyboard term for the scroller `s`, whose bottom edge its reach
/// moves `reach` points down: under `resizes-visual`, and in an owner under
/// `resizes-content` for a vertical scroller, where it takes the docked
/// keyboard that reaches it, the keyboard's overlap with its reached box,
/// measured up from the space's bottom as the occupancy is (D7), and in a
/// paired search's owner the overlap of the whole bottom obstruction
/// ([`obstruction`]); else 0. Under `resizes-content` a reached box lies in
/// the keyboard layer where the scroller reaches through it (D13) or is laid
/// out in it, under a root that takes the keyboard region.
pub(super) fn taken(arena: &NodeArena, s: u32, space: &Space, reach: f32) -> f32 {
    let native = arena.node_type(s) == crate::NodeType::NativeView;
    match policy_in(arena, space.owner) {
        Some(KeyboardPolicy::ResizesVisual) => {}
        Some(KeyboardPolicy::ResizesContent)
            if space.owner.is_some() && (native || scroll_axes(arena, s).1) => {}
        _ => return 0.0,
    }
    let depth = obstruction(arena, space);
    let skipped = if native {
        ignore::edges(arena, s, SafeAreaIgnore::Keyboard)[2]
    } else {
        passes(arena, s, space, depth)
    };
    if depth <= 0.0 || skipped || !past_scrollers(arena, s, space, depth) {
        return 0.0;
    }
    super::area::depth([0.0, depth], space.edges(arena, s)[2] - reach)
}

/// Whether the scroller `s` passes a docked keyboard in `space` to its
/// content, which the solve keeps so as to measure that content again when
/// it changes (`check_scrollers`).
pub(super) fn passing(arena: &NodeArena, s: u32, space: &Space) -> bool {
    let depth = docked_depth(arena, space);
    depth > 0.0 && passes(arena, s, space, depth)
}

/// How far the keyboard toolbar `t` (`toolbarPlacement="keyboard"`) rides up to the keys under
/// `overlays-content` (D7), in points: by how far the top of its owner's docked keyboard lies above
/// its laid-out bottom, less its own bottom padding, which already clears the home indicator, and
/// never by less than 0; only where its owner holds the keyboard's editor, and 0 for an undocked
/// keyboard, for a toolbar with no laid-out box, outside every owner, and in an owner whose
/// allocation the keys do not overlap (a sheet whose content root already ends at them). The lift
/// is a translation at paint: layout keeps the laid-out box.
pub(crate) fn toolbar_lift(kernel: &Kernel, t: u32) -> f32 {
    let arena = &kernel.arena;
    if !super::geometry::has_laid_out_slot(arena, t) {
        return 0.0;
    }
    let space = super::area::band_at(kernel, t);
    let Some(owner) = space.owner else {
        return 0.0;
    };
    toolbar_lift_in(arena, t, owner, &space)
}

fn toolbar_lift_in(arena: &NodeArena, t: u32, owner: u32, space: &Space) -> f32 {
    if arena
        .props(t)
        .str(crate::generated::PropId::ToolbarPlacement)
        != Some("keyboard")
    {
        return 0.0;
    }
    let keyboards = &arena.observations.keyboards;
    if policy_in(arena, Some(owner)) != Some(KeyboardPolicy::OverlaysContent)
        || !keyboards.editors.contains(&owner)
    {
        return 0.0;
    }
    let bottom = space.edges(arena, t)[2];
    let padding = arena.inset(t).unwrap_or_default().padding[3];
    (occupancy(arena, owner) - bottom - padding).max(0.0)
}

/// D14's keyboard term on the bottom edge of the scroller `s`, whose reach moves its bottom edge
/// `reach` points down, from the keyboard toolbars it meets (D7, `overlays-content`): where it is a
/// vertical scroller that observes the keyboard region, outermost on its path, and its laid-out
/// bottom edge lies on a lifted toolbar's laid-out top and overlaps it across, the depth from its
/// final bottom edge up to that toolbar's raised top, the lift and whatever it reaches under the
/// toolbar; the deepest where two toolbars meet it, and 0 elsewhere.
pub(super) fn under_toolbars_in(arena: &NodeArena, s: u32, space: &Space, reach: f32) -> f32 {
    let Some(owner) = space.owner else {
        return 0.0;
    };
    if arena.toolbar_slots.is_empty()
        || policy_in(arena, Some(owner)) != Some(KeyboardPolicy::OverlaysContent)
        || !observes_keys(arena, s)
    {
        return 0.0;
    }
    let mut above = (space.root != Some(s)).then(|| arena.parent(s)).flatten();
    while let Some(a) = above {
        if observes_keys(arena, a) {
            return 0.0;
        }
        above = (space.root != Some(a)).then(|| arena.parent(a)).flatten();
    }
    let (tolerance, width) = (super::area::tolerance(arena), space.size.0);
    let edges = space.edges(arena, s);
    let mut deepest = 0.0f32;
    for t in arena.toolbar_slots.iter() {
        if !super::geometry::has_laid_out_slot(arena, t)
            || super::area::holder(arena, t) != super::area::Holder::Owner(owner)
        {
            continue;
        }
        let lift = toolbar_lift_in(arena, t, owner, space);
        let te = space.edges(arena, t);
        let top = te[2] + arena.frame(t).height;
        let across = edges[3] < width - te[1] && width - edges[1] > te[3];
        if lift > 0.0 && across && (edges[2] - top).abs() <= tolerance {
            deepest = deepest.max(top + lift - (edges[2] - reach));
        }
    }
    deepest.max(0.0)
}

/// Whether `s` is a vertical scroller that observes the keyboard region on its bottom edge.
fn observes_keys(arena: &NodeArena, s: u32) -> bool {
    scroll_axes(arena, s).1 && !ignore::edges(arena, s, SafeAreaIgnore::Keyboard)[2]
}

/// What `slot` reads of the keyboard in `space` (D7), each on every edge:
/// the docked keyboard's guide (`--exact-keyboard-inset-*`), then the guide
/// that follows an undocked keyboard too (`--exact-keyboard-undocked-inset-*`);
/// and the most each can be, the keyboard's depth across each edge. As a
/// view's guide is the keyboard's frame in its coordinates, not clipped to
/// it, a reading is not limited by the box's size. The keyboard is its
/// owner's, or for a box outside every owner the session's; the docked one
/// is measured up from the space's bottom, as its occupancy is, and reaches
/// no box past a scroller that takes it. `None` where the kernel is not told
/// where the box lies ([`Space::placed`]).
pub(crate) fn readings(
    arena: &NodeArena,
    slot: u32,
    space: &Space,
) -> Option<([[f32; 4]; 2], [f32; 4])> {
    if !space.placed() {
        return None;
    }
    let keyboards = &arena.observations.keyboards;
    let keyboard = match space.owner {
        Some(owner) => keyboards.owners.get(&owner).map(|(k, _)| *k),
        None => keyboards.session,
    };
    let Some(keyboard) = keyboard else {
        return Some(([[0.0; 4]; 2], [0.0; 4]));
    };
    let f = arena.frame(slot);
    let (x, y) = (f.x + space.origin.0, f.y + space.origin.1);
    let [kx, ky, kw, kh] = keyboard.frame;
    if !keyboard.docked {
        let followed = crossing(
            [x, y, x + f.width, y + f.height],
            [kx, ky, kx + kw, ky + kh],
        );
        return Some(([[0.0; 4], followed], [kh, kw, kh, kw]));
    }
    let depth = docked_depth(arena, space);
    let reach = match depth > 0.0 && past_scrollers(arena, slot, space, depth) {
        true => super::area::depth([0.0, depth], space.edges(arena, slot)[2]),
        false => 0.0,
    };
    let docked = [0.0, 0.0, reach, 0.0];
    Some(([docked, docked], [0.0, 0.0, depth, 0.0]))
}

/// How far an undocked keyboard `k` reaches into a box `b`, each `[left,
/// top, right, bottom]` in one space, top right bottom left: on each edge it
/// crosses or meets, from that edge to the keyboard's far side, inside the
/// box; 0 on an edge it does not reach, on both edges
/// of an axis across which it spans the box, as a keyboard as wide as the box
/// enters it from neither side, and on every edge where it lies wholly inside
/// the box or clear of it.
fn crossing(b: [f32; 4], k: [f32; 4]) -> [f32; 4] {
    let [bx0, by0, bx1, by1] = b;
    let [kx0, ky0, kx1, ky1] = k;
    if kx0 >= bx1 || kx1 <= bx0 || ky0 >= by1 || ky1 <= by0 {
        return [0.0; 4];
    }
    let (spans_x, spans_y) = (kx0 <= bx0 && kx1 >= bx1, ky0 <= by0 && ky1 >= by1);
    let across = |crosses: bool, depth: f32| if crosses { depth } else { 0.0 };
    [
        across(!spans_y && ky0 <= by0, ky1 - by0),
        across(!spans_x && kx1 >= bx1, bx1 - kx0),
        across(!spans_y && ky1 >= by1, by1 - ky0),
        across(!spans_x && kx0 <= bx0, kx1 - bx0),
    ]
}

impl Kernel {
    /// D6's keyboard facts for the box `view` (D7), from the last layout, in its owner's space or
    /// the document's: `None` where its holder's host reported nothing of the keyboard, the
    /// session's included.
    pub fn keyboard_facts(&self, view: ViewId) -> Option<KeyboardFacts> {
        let slot = self.arena.slot_of(view)?;
        let space = super::area::band_at(self, slot);
        let keyboards = &self.arena.observations.keyboards;
        let keyboard = match space.owner {
            Some(owner) if keyboards.reported.contains(&owner) => {
                keyboards.owners.get(&owner).map(|(k, _)| *k)
            }
            None if keyboards.session_reported => keyboards.session,
            _ => return None,
        };
        let f = self.arena.frame(slot);
        let (x, y) = (f.x + space.origin.0, f.y + space.origin.1);
        let guide = space.placed().then_some(match keyboard {
            Some(k) => k.frame,
            None => [x, y + f.height, f.width, 0.0],
        });
        let (width, height) = space.size;
        let depth = docked_depth(&self.arena, &space);
        Some(KeyboardFacts {
            guide,
            occupancy: [0.0, height - depth, width, depth],
            docked: keyboard.is_some_and(|k| k.docked),
        })
    }

    /// Set the keyboard of the content owner whose root is `view`, in its
    /// block's space, or `None` while it is dismissed (LLP 1123 D2's owner
    /// update, D7). The frame is in the owner view as its bounds are now: on
    /// each axis the block's length where the block is the size, and its last
    /// used size where it is a maximum or fits. The host sets a new block
    /// before it reports the keyboard in it, and reports the keyboard again
    /// whenever those bounds change. Returns whether a layout is owed: what
    /// the root clears of it, or the layer its boxes take, changed, and that
    /// moved the content root, or some box reads an observation or ignores
    /// (D4, D9); or a box in the owner reads the keyboard (D7). A frame
    /// that is not finite, or whose size is negative, is refused, keeping
    /// the last.
    /// A host reports this field with the owner's others through
    /// [`Kernel::update_owner`], which applies them whole or not at all.
    pub fn set_owner_keyboard(
        &mut self,
        view: ViewId,
        keyboard: Option<Keyboard>,
    ) -> Result<bool, KernelError> {
        let report = keyboard.map_or(KeyboardReport::Dismissed, KeyboardReport::Shown);
        self.set_owner_keyboard_report(view, report, None)
    }

    /// [`Kernel::set_owner_keyboard`], with what the host reports of the keyboard, an unreported
    /// one laid out as a dismissed one, and the owner view's bounds when reported.
    pub(super) fn set_owner_keyboard_report(
        &mut self,
        view: ViewId,
        report: KeyboardReport,
        bounds: Option<(f32, f32)>,
    ) -> Result<bool, KernelError> {
        let slot = self
            .arena
            .slot_of(view)
            .ok_or(LayoutError::UnknownView(view))?;
        let keyboard = report.shown();
        if let Some(k) = &keyboard {
            check(k)?;
        }
        let reported = &mut self.arena.observations.keyboards.reported;
        match report {
            KeyboardReport::Unreported => reported.remove(&slot),
            _ => reported.insert(slot),
        };
        let (cleared, laid) = (super::block::clearance(&self.arena, slot), self.laid(slot));
        let bounds = bounds.unwrap_or_else(|| self.view_bounds(slot));
        let owners = &mut self.arena.observations.keyboards.owners;
        let reported = keyboard.map(|k| (k, bounds));
        if owners.get(&slot).copied() == reported {
            return Ok(false);
        }
        match reported {
            Some(r) => owners.insert(slot, r),
            None => owners.remove(&slot),
        };
        let observations = &mut self.arena.observations;
        let read = observations
            .forget_keyboard_readings(&self.arena.readers.observed, |o| o == Some(slot));
        Ok(self.laid_again(slot, cleared, laid) || read)
    }

    /// Set what the host reports of a paired search's receiving owner, `view`'s ([`PairedSearch`]),
    /// or `None` where no paired search receives in it. Returns whether a layout is owed, as
    /// [`Kernel::set_keyboard_policy`] does. A field that is not finite, or whose size is
    /// negative, is refused, keeping the last.
    pub(super) fn set_owner_paired(
        &mut self,
        view: ViewId,
        paired: Option<PairedSearch>,
    ) -> Result<bool, KernelError> {
        let slot = self
            .arena
            .slot_of(view)
            .ok_or(LayoutError::UnknownView(view))?;
        check_paired(paired.as_ref())?;
        if self.arena.observations.keyboards.paired.get(&slot) == paired.as_ref() {
            return Ok(false);
        }
        let (cleared, laid) = (super::block::clearance(&self.arena, slot), self.laid(slot));
        let store = &mut self.arena.observations.keyboards.paired;
        match paired {
            Some(p) => store.insert(slot, p),
            None => store.remove(&slot),
        };
        Ok(self.laid_again(slot, cleared, laid))
    }

    /// Set whether the owner whose root is `view` holds the keyboard's editor (D7). Returns whether a
    /// layout is owed, which no layout is: a toolbar's lift and the term it gives the scroller above
    /// it are read after each report.
    pub(super) fn set_owner_holds_editor(
        &mut self,
        view: ViewId,
        holds: bool,
    ) -> Result<bool, KernelError> {
        let slot = self
            .arena
            .slot_of(view)
            .ok_or(LayoutError::UnknownView(view))?;
        let editors = &mut self.arena.observations.keyboards.editors;
        match holds {
            true => editors.insert(slot),
            false => editors.remove(&slot),
        };
        Ok(false)
    }

    /// Each keyboard toolbar with how far it rides up to the keys (D7, [`toolbar_lift`]), for a host
    /// that draws the lift and a runner that reports it.
    pub fn keyboard_toolbar_lifts(&self) -> Vec<(ViewId, f32)> {
        let arena = &self.arena;
        let toolbars = arena.toolbar_slots.iter().filter(|&t| arena.is_live(t));
        toolbars
            .map(|t| (arena.local_id(t), toolbar_lift(self, t)))
            .collect()
    }

    /// Set the session's keyboard, in the document's space, or `None` while
    /// it is dismissed, which the boxes outside every owner read (LLP 1123
    /// D7). Returns whether a layout is owed: one of those boxes reads the
    /// keyboard. A frame that is not finite, or whose size is negative, is
    /// refused, keeping the last.
    pub fn set_session_keyboard(
        &mut self,
        keyboard: Option<Keyboard>,
    ) -> Result<bool, KernelError> {
        let report = keyboard.map_or(KeyboardReport::Dismissed, KeyboardReport::Shown);
        self.set_session_keyboard_report(report)
    }

    /// [`Kernel::set_session_keyboard`], with what the host reports of the keyboard, an
    /// unreported one laid out as a dismissed one.
    pub(super) fn set_session_keyboard_report(
        &mut self,
        report: KeyboardReport,
    ) -> Result<bool, KernelError> {
        let keyboard = report.shown();
        if let Some(k) = &keyboard {
            check(k)?;
        }
        let keyboards = &mut self.arena.observations.keyboards;
        let was_reported = keyboards.session_reported;
        keyboards.session_reported = report != KeyboardReport::Unreported;
        let session_changed = keyboards.session != keyboard;
        if !session_changed && was_reported == keyboards.session_reported {
            return Ok(false);
        }
        keyboards.session = keyboard;
        let obs_owed = if session_changed {
            self.arena
                .observations
                .forget_keyboard_readings(&self.arena.readers.observed, |o| o.is_none())
        } else {
            false
        };
        let rect = session_keyboard_rect(
            keyboard,
            (
                self.arena.env().viewport_width,
                self.arena.env().viewport_height,
            ),
        );
        let env_owed = self.replace_env(self.arena.env().with_keyboard_inset(rect))?;
        let blocks_owed = self.imply_blocks();
        if blocks_owed {
            self.arena.observations.invalidate_band(None);
        }
        Ok(obs_owed || env_owed || blocks_owed)
    }

    /// Set the keyboard policy, the first root's `interactive-widget`, or
    /// `None` where the host reports none (LLP 1008 §9, LLP 1123 D7).
    /// Returns whether a layout is owed, as [`Kernel::set_owner_keyboard`]
    /// does, for any owner, or some box reads the keyboard, whose scrollers
    /// may take it now or no longer.
    pub fn set_keyboard_policy(&mut self, policy: Option<KeyboardPolicy>) -> bool {
        if self.arena.observations.keyboards.policy == policy {
            return false;
        }
        let owners: Vec<u32> = (self.arena.observations.keyboards.owners.keys())
            .copied()
            .collect();
        let before: Vec<_> = (owners.iter())
            .map(|&s| (super::block::clearance(&self.arena, s), self.laid(s)))
            .collect();
        self.arena.observations.keyboards.policy = policy;
        let observations = &mut self.arena.observations;
        let mut owed =
            observations.forget_keyboard_readings(&self.arena.readers.observed, |_| true);
        for (&slot, (cleared, laid)) in owners.iter().zip(before) {
            owed |= self.laid_again(slot, cleared, laid);
        }
        let blocks_owed = self.imply_blocks();
        if blocks_owed {
            self.arena.observations.invalidate_band(None);
        }
        owed || blocks_owed
    }

    /// The width and height of `slot`'s owner view: on each axis the length
    /// its host gave where the block is the size, and otherwise its used size
    /// from the last layout, which the host made the view; 0 for no block.
    fn view_bounds(&self, slot: u32) -> (f32, f32) {
        let Some(block) = self.arena.blocks.given(slot) else {
            return (0.0, 0.0);
        };
        let used = self.used_size(slot);
        let length = |axis: BlockAxis, used: f32| axis.fixed_length().unwrap_or(used);
        (length(block.width, used.0), length(block.height, used.1))
    }

    /// What `slot`'s keyboard lays out: what its root clears of it, the layer
    /// its boxes take, and any `AtMost` cap the keys put on it.
    fn laid(&self, slot: u32) -> ([f32; 4], f32, Option<f32>) {
        let cap = self
            .arena
            .blocks
            .get(slot)
            .and_then(|b| key_cap(&self.arena, slot, b));
        (cover(&self.arena, slot), layer(&self.arena, slot), cap)
    }

    /// Whether `slot`'s keyboard laying out something other than `laid`, its
    /// clearance having been `cleared`, owes a layout: it moved the content
    /// root, or some box reads an observation or ignores, whose area or
    /// layer moved. Its readers and takers are measured again where it did.
    fn laid_again(
        &mut self,
        slot: u32,
        cleared: [f32; 4],
        laid: ([f32; 4], f32, Option<f32>),
    ) -> bool {
        let now = self.laid(slot);
        if now == laid {
            return false;
        }
        self.arena.observations.invalidate_band(Some(slot));
        super::block::clearance(&self.arena, slot) != cleared
            || now.2 != laid.2
            || self.band_read(Some(slot))
    }
}

/// Refuse a frame that is not finite or has a negative size.
pub(super) fn check(keyboard: &Keyboard) -> Result<(), KernelError> {
    let [.., w, h] = keyboard.frame;
    match keyboard.frame.iter().all(|v| v.is_finite()) && w >= 0.0 && h >= 0.0 {
        true => Ok(()),
        false => Err(LayoutError::Keyboard(
            "the frame is not finite or has a negative size: report a docked keyboard's frame, \
             or an undocked one's rectangle, in the owner's block space or the document's, and \
             none while it is dismissed",
        )
        .into()),
    }
}

/// Refuse a paired search's field that is not finite or has a negative size.
pub(super) fn check_paired(paired: Option<&PairedSearch>) -> Result<(), KernelError> {
    match paired.and_then(|p| p.field) {
        Some([x, y, w, h]) if ![x, y, w, h].iter().all(|v| v.is_finite()) || w < 0.0 || h < 0.0 => {
            Err(LayoutError::Keyboard(
                "a paired search's field is not finite or has a negative size: report the \
                 eligible field's frame in the owner's block space, or none",
            )
            .into())
        }
        _ => Ok(()),
    }
}

/// Whether a reader's `components` read the keyboard.
pub(crate) fn reads_keyboard(components: crate::style::calc::Components) -> bool {
    use crate::style::calc::Family;
    components & (Family::Keyboard.bits() | Family::KeyboardUndocked.bits()) != 0
}
