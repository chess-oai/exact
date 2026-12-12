//! The kernel facade: one object, one write path, columnar reads.
//!
//! A [`Kernel`] owns a tree and its derived layout. Producers mutate it through
//! [`Kernel::apply_frame`] (EXWF bytes) or [`Kernel::apply`] (in-process ops);
//! both share the validate-then-apply engine. Hosts read it through receipts,
//! the typed rows, or the EXNODE envelope. It is single-owner and adds no
//! threads.

use std::collections::VecDeque;

use crate::arena::NodeArena;
use crate::error::{KernelError, LayoutError};
use crate::export::{self, NodeRow};
use crate::generated::{BoxSizing, Display, NodeType, PropId, StyleId, StyleMask, StyleProps};
use crate::id::{Frame, NodeFlags, NodeKey, Offer, ViewId};
use crate::layout::{LayoutMirror, LayoutReceipt, LayoutTree, Unmirrored};
use crate::props::PropList;
use crate::selector::SelectorIndex;
use crate::style::{uses_env, ColorValue, Dimension, Env, Rect, RowValue};
use crate::text::{MonospaceMeasurer, TextMeasurer, TextRun, TextStyle};
use crate::txn::{self, CommitReceipt, Target};
use crate::wire::{self, Op};
mod alert;
pub(crate) mod area;
pub(crate) mod bar;
pub(crate) mod block;
mod cover;
pub(crate) mod document;
mod edge_bar;
mod edge_scrollers;
mod environment;
mod geometry;
mod height_targets;
mod history;
mod in_place;
use history::RetainedReceipt;
pub(crate) mod ignore;
mod intrinsic;
mod keyboard;
pub(crate) mod margins;
pub(crate) mod observe;
mod observed_max;
pub(crate) mod owner;
#[cfg(test)]
mod owner_layout_tests;
mod owner_update;
mod provenance;
pub(crate) mod readers;
mod regions;
mod replacement;
mod reports;
mod root_fit;
mod segments;
mod session_update;
pub(crate) mod targets;
mod window_map;
pub(crate) use intrinsic::apply_projection;
mod pinned_depth;
mod row_memo;
mod scroll_terms;
mod sticky;
mod table;
mod trim;
mod wide;

pub(crate) use block::{apply as apply_block, publication_start, Blocks};
pub use block::{
    BlockAxis, BlockMeasure, BlockShown, BlockSpace, FitCandidate, FitCarry, FitLimits, FitResult,
    FitState, FitStep, HostBlock, TrialState,
};
pub use cover::HostCover;
pub(crate) use cover::{
    apply as apply_cover, chain_changed as cover_chain_changed,
    children_changed as cover_children_changed, contributed_padding as cover_padding, is_room,
    layout_hidden, restyle as restyle_cover, room_moves, style_changed as cover_style_changed,
};
pub use edge_bar::BarEdgeEffect;
pub use keyboard::{Keyboard, KeyboardFacts, KeyboardPolicy, KeyboardReport, PairedSearch};
pub use margins::{OwnerMargins, WindowCorners};
pub use owner_update::{
    decode_registration, encode_registration, BarRegion, KeyboardTracking, Overscan, OwnerChrome,
    OwnerUpdate, ScrollGeometry, VerticalBarEdge,
};
pub use provenance::{Contribution, Operation};
pub use regions::{RegionKind, ReservedRegion};
pub(crate) use scroll_terms::reach_sets;
pub use scroll_terms::ScrollTerms;
pub use session_update::SessionUpdate;
pub use sticky::StickyConstraint;
pub use table::TablePlace;
pub use window_map::WindowMap;

/// How many receipts the kernel retains for late readers.
pub const RECEIPT_RING: usize = 64;

/// One sampled CSS height for a live numeric-height box or border-box auto height.
/// This replaces only derived layout height, respecting current box sizing,
/// min/max constraints and aspect ratio. It never authors a style or a commit.
/// Runtime/engine identity remains the caller's responsibility, as with NodeKey.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresentedHeight {
    /// The live generational allocation whose height is presented.
    pub node: NodeKey,
    /// The current authored kernel epoch; refresh after unrelated commits too.
    pub epoch: u64,
    /// Nonnegative finite CSS height in logical pixels (not border-box height).
    pub px: f32,
}

/// One node, borrowed.
#[derive(Debug, Clone, Copy)]
pub struct NodeRef<'a> {
    /// Wire id.
    pub id: ViewId,
    /// Generation-checked key.
    pub key: NodeKey,
    /// Type.
    pub node_type: NodeType,
    /// Parent wire id.
    pub parent: Option<ViewId>,
    /// Style rows.
    pub style: &'a StyleProps,
    /// Props.
    pub props: &'a PropList,
    /// Absolute frame from the last layout.
    pub frame: Frame,
    /// Scrollable overflow from the last layout: the content's extent in the
    /// node's own space (width, height) — what a scroll container's document
    /// is sized to. Includes padding and every descendant's overflow, as CSS's
    /// `scrollWidth`/`scrollHeight` do.
    pub content: (f32, f32),
    /// Whether the node is a root.
    pub is_root: bool,
    pub(crate) arena: &'a NodeArena,
    pub(crate) slot: u32,
}

impl<'a> NodeRef<'a> {
    fn at(arena: &'a NodeArena, slot: u32) -> Self {
        Self {
            id: arena.local_id(slot),
            key: arena.key(slot),
            node_type: arena.node_type(slot),
            parent: arena.parent(slot).map(|p| arena.local_id(p)),
            style: arena.style(slot),
            props: arena.props(slot),
            frame: arena.frame(slot),
            content: arena.content(slot),
            is_root: arena.is_root(slot),
            arena,
            slot,
        }
    }

    /// The node's host-known state looks (LLP 1121 D8), each a state
    /// ([`crate::LOOK_HOVER`],
    /// [`crate::LOOK_FOCUS_VISIBLE`]) and its patch, resolved, ascending by
    /// state: a host composes them over [`Self::style`] on its own tracking.
    pub fn looks(&self) -> &'a [(u8, StyleProps)] {
        self.arena.looks(self.slot)
    }

    /// How the node is positioned for layout: its `position`, but absolute in
    /// the top layer (an open or closed popover, unless its author wrote
    /// `sticky`). A host's layout-side read goes through this, not
    /// `style.position_type`.
    pub fn layout_position(&self) -> crate::PositionType {
        crate::style::top_layer::layout_position(self.arena, self.slot)
    }

    /// Containing block of a `position: fixed` node (LLP 1083.001 D2).
    pub fn fixed_containing_block(&self) -> Option<crate::FixedContainingBlock> {
        crate::style::fixed::containing_block(self.arena, self.slot)
    }

    /// Whether this node establishes a CSS containing block for `position: fixed` descendants.
    pub fn is_fixed_containing_block(&self) -> bool {
        crate::style::fixed::establishes_cb(self.arena, self.slot)
    }

    /// The editor content box in this native field's local frame (LLP 1104 D5).
    pub fn field_content_rect(&self) -> Option<Frame> {
        self.arena.field_content_rect(self.slot)
    }

    /// Resolved exclusions in leaf border-box coordinates, in document order.
    /// @ref LLP 1043.000 §3 D4 — derived geometry, never paragraph inputs.
    pub fn flow_shapes(&self) -> &'a [exact_textflow::FlowShape] {
        self.arena.flow_shapes(self.slot)
    }

    /// Why this auto-height leaf keeps ordinary layout beside an exclusion.
    pub fn flow_refusal(&self) -> Option<crate::FlowRefusal> {
        self.arena.flow_refusal(self.slot)
    }

    /// Current input identity for an independent Text/TextInput paragraph.
    /// Inline children return None; use the owner's runs and stamp together.
    /// This is not a layout-offer, catalog, attachment or publication proof.
    pub fn paragraph_stamp(&self) -> Option<crate::text::ParagraphStamp> {
        self.arena.paragraph_stamp(self.slot)
    }

    /// The node whose own row supplies `id` here: this node when it sets the
    /// row; for a row the schema marks inherited, the nearest logical ancestor
    /// that does; `None` when the initial value applies (LLP 1035.000 D1).
    /// For line height this also names a text style inherited through a clear.
    /// Which rows have own values stays in `style.mask`, and which declarations the
    /// author wrote in `style.written`; this is where a computed value came
    /// from.
    pub fn source_of(&self, id: StyleId) -> Option<ViewId> {
        self.arena
            .provenance_source(self.slot, id)
            .map(|s| self.arena.local_id(s))
    }

    /// Whether a platform control's start stops the inherited row `id` at
    /// this node (LLP 1104 D4): an ancestor's value, and its motion, do not
    /// reach it. An authored clear (`color="inherit"`) takes it through, as
    /// [`Self::source_of`] does.
    pub fn starts(&self, id: StyleId) -> bool {
        !self.style.written.has(id)
            && self
                .arena
                .style_starts(self.slot)
                .any(|start| start.mask.has(id))
    }

    /// The row `id` supplied by the highest-priority platform start at this
    /// node, or `None` when no start applies or `id` was explicitly written.
    pub fn start_row<T>(&self, id: StyleId, read: impl FnOnce(&StyleProps) -> T) -> Option<T> {
        if self.style.written.has(id) {
            return None;
        }
        self.arena
            .style_starts(self.slot)
            .find(|start| start.mask.has(id))
            .map(read)
    }

    /// Whether an author declaration chooses this row, including an explicit
    /// CSS clear that inherits or uses the initial value (LLP 1115.000 D2).
    /// `style.written` is this node's declarations alone; an inherited row
    /// can also be chosen by an ancestor. A platform start stops that walk.
    pub fn says(&self, id: StyleId) -> bool {
        self.arena.says(self.slot, id)
    }

    /// CSS's computed value of a row: the own row; else, for an inherited
    /// row, the nearest logical ancestor's; else the initial value.
    pub fn computed(&self, id: StyleId) -> RowValue<'a> {
        self.arena.computed_source(self.slot, id).get(id)
    }

    /// The node's rows with the inherited rows in `rows` resolved through the
    /// logical ancestors (`NodeArena::computed_style`): what a host paints
    /// and measures with.
    pub fn computed_style(&self, rows: StyleMask) -> StyleProps {
        self.arena.computed_style(self.slot, rows)
    }

    /// One row of [`NodeRef::computed_style`], read where it is set
    /// (`NodeArena::computed_source`), without copying a style.
    pub fn computed_row<T>(&self, id: StyleId, read: impl FnOnce(&StyleProps) -> T) -> T {
        read(self.arena.computed_source(self.slot, id))
    }

    /// The initial containing block's writing direction.
    pub fn document_direction(&self) -> crate::Direction {
        self.arena.document_style.direction
    }

    /// The run style this node's text measures and paints with: its own text
    /// rows, else its paragraph's, else the initial values.
    pub fn text_style(&self) -> TextStyle {
        self.arena.text_style(self.slot)
    }

    /// The resolved paragraph inputs used by the layout measurer, without
    /// copying unrelated style rows.
    pub fn paragraph(&self) -> crate::text::Paragraph {
        self.arena.paragraph(self.slot)
    }

    /// [`crate::text::Paragraph::natural`] alone, without the paragraph.
    pub fn is_natural_text(&self) -> bool {
        crate::text::natural::is_natural(self.arena, self.slot)
    }

    /// The nearest explicit HTML spelling-check hint in the logical tree.
    /// Empty means true; missing/invalid values inherit. None leaves the
    /// editor's platform/user default in charge, without changing authored props.
    pub fn spellcheck(&self) -> Option<bool> {
        self.inherited_html_bool(PropId::Spellcheck)
    }

    /// The nearest explicit HTML `writingsuggestions` hint in the logical tree
    /// (HTML Living Standard §6.10.2). Empty means true; missing/invalid values
    /// inherit; None leaves the platform default in charge.
    pub fn writing_suggestions(&self) -> Option<bool> {
        self.inherited_html_bool(PropId::WritingSuggestions)
    }

    fn inherited_html_bool(&self, prop: PropId) -> Option<bool> {
        let mut slot = Some(self.slot);
        while let Some(current) = slot {
            if let Some(value) = self.arena.props(current).str(prop) {
                if value.is_empty() || value.eq_ignore_ascii_case("true") {
                    return Some(true);
                }
                if value.eq_ignore_ascii_case("false") {
                    return Some(false);
                }
            }
            slot = self.arena.parent(current);
        }
        None
    }

    /// CSS `color`, computed: the nearest declared value through the logical
    /// tree, a light/dark pair kept intact for the painting host to resolve.
    /// One instance of [`NodeRef::computed`].
    pub fn text_color(&self) -> ColorValue {
        match self.computed(StyleId::TextColor) {
            RowValue::ColorValue(c) => c,
            _ => unreachable!("text_color is a colour row"),
        }
    }

    /// The colour scheme this node's subtree asks for (LLP 1034 §8): its
    /// computed `color-scheme`, `None` for `normal`, the surrounding one.
    pub fn color_scheme_dark(&self) -> Option<bool> {
        match self.computed_row(StyleId::ColorScheme, |s| s.color_scheme) {
            crate::ColorScheme::Normal => None,
            crate::ColorScheme::Light => Some(false),
            crate::ColorScheme::Dark => Some(true),
        }
    }

    /// Whether this text node is an inline run owned by a Text parent.
    pub fn is_inline_run(&self) -> bool {
        self.arena.is_inline_run(self.slot)
    }

    /// The canonical ordered runs used to measure this paragraph. Inline
    /// descendants have no independent boxes; painting uses the owner's
    /// content width and these same inherited metric styles.
    pub fn text_runs(&self) -> Vec<TextRun<'a>> {
        let mut runs = Vec::new();
        self.arena.text_runs(self.slot, &mut runs);
        runs
    }

    /// The node each of a paragraph's [`Self::text_runs`] is made from, in
    /// their order: a text leaf, or an image in the text (LLP 1011.002).
    /// Empty for a text input, whose runs are its own.
    pub fn text_leaves(&self) -> Vec<ViewId> {
        let mut leaves = Vec::new();
        self.arena.text_leaves(self.slot, &mut leaves);
        for leaf in &mut leaves {
            *leaf = self.arena.local_id(*leaf);
        }
        leaves
    }

    /// [`Self::text_runs`]' text as it is read and set in a title
    /// (LLP 1011.002 D4): an image's `aria-label` in its run's place, and
    /// nothing for an image that has none, is `aria-hidden` or is not
    /// `visibility: visible`.
    pub fn read_runs(&self) -> Vec<std::borrow::Cow<'a, str>> {
        self.arena.read_runs(self.slot)
    }

    /// The scale this paragraph is drawn at, as its last layout chose it
    /// (`-exact-fit: shrink`, LLP 1116.001 D1.4): 1 unless it was shrunk to
    /// fit its box. [`Self::text_runs`] are at it already; a host that draws
    /// from the style rows multiplies their sizes by it.
    pub fn fit_scale(&self) -> f32 {
        self.arena.fit_scale(self.slot)
    }

    /// Child wire ids, in order.
    pub fn children(&self) -> Vec<ViewId> {
        self.arena
            .children(self.slot)
            .iter()
            .map(|c| self.arena.local_id(*c))
            .collect()
    }

    /// Borrow the children in tree order, without allocating an id snapshot
    /// or resolving those ids again. The arena stays borrowed for the walk.
    pub fn child_nodes(&self) -> impl ExactSizeIterator<Item = Self> + DoubleEndedIterator + 'a {
        let arena = self.arena;
        arena
            .children(self.slot)
            .iter()
            .map(move |&slot| Self::at(arena, slot))
    }
}

/// The kernel.
pub struct Kernel {
    arena: NodeArena,
    /// The layout engine, when it mirrors the arena (LLP 1047 D4). Boxed only
    /// on the layout path, so a kernel that never lays out links no engine.
    layout: Option<Box<dyn LayoutMirror>>,
    measurer: Box<dyn TextMeasurer>,
    pub(crate) selectors: SelectorIndex,
    epoch: u64,
    shared_element_epoch: u64,
    incarnation: u64,
    provisional_layouts: u64,
    /// The layouts made whose frames and observations stand.
    layouts: u64,
    /// What hosts' reports changed of the geometry facts' inputs (LLP 1123 D6).
    reports: reports::Reports,
    /// The boxes restyled in place that no layout's receipt has named yet
    /// ([`Kernel::restyle_readers`], [`LayoutReceipt::restyled`]).
    restyled: crate::id::IdSet<NodeKey>,
    receipts: VecDeque<RetainedReceipt>,
    document_commit: Option<Box<txn::DocumentCommit>>,
    document_commit_shared_elements: bool,
    document_commit_values: Vec<(NodeKey, String)>,
    value_revisions: crate::id::IdMap<NodeKey, u64>,
    region: Option<crate::region::RegionState>,
    region_leases: crate::region::RegionLeases,
    /// A kernel with layout on demand builds the engine only when a layout
    /// is first asked for, and again only then after a reset.
    on_demand: bool,
    /// Keeps nothing ([`Kernel::detached`]).
    detached: bool,
    /// List rows mounted out of their port that hold an animation waiting
    /// for the row to show (`-exact-animation-trigger: view`, LLP 1055 D13).
    pub(crate) awaiting: crate::id::IdSet<NodeKey>,
    /// The measurer's revision its symbols were last measured under, `None`
    /// before this kernel's measurer measured any: a new one asks about
    /// every symbol again (`measure_symbols`).
    symbol_revision: Option<u64>,
    /// The measurer's revision the kernel last measured UIKit's segmented controls under
    /// (`Kernel::measure_segments`): a new one measures every group again.
    segments_revision: Option<u64>,
    /// Paragraphs whose inline-image box changed outside a commit (`inline_image_resized`).
    pub(crate) inline_image_paragraphs: Vec<NodeKey>,
    /// This kernel as a holder of wide colours, for the table's sweep.
    wide: crate::style::wide::Holder,
    focus_watch: document::FocusWatch,
}

/// The engine tree, which a layout path has made sure of with `mirror`.
fn engine(layout: &mut Option<Box<dyn LayoutMirror>>) -> &mut LayoutTree {
    layout
        .as_deref_mut()
        .and_then(LayoutMirror::tree)
        .expect("the layout path mirrors the arena")
}

impl Kernel {
    /// Whether any live node has a non-identity scale row or tracked box transform.
    pub fn has_scale(&self) -> bool {
        !self.arena.scaled.is_empty()
    }

    /// Whether any live node has a non-identity `scale`, `translate_z` or box `transform` list.
    pub fn has_overflow_transform(&self) -> bool {
        !self.arena.scaled.is_empty()
            || !self.arena.translated_z.is_empty()
            || !self.arena.transform_lists.is_empty()
    }

    /// Whether a descendant has a non-identity `scale`, `translate_z` or box `transform` list.
    pub fn has_transformed_descendant(&self, key: NodeKey) -> bool {
        self.arena.holds_below(&self.arena.scaled, key)
            || self.arena.holds_below(&self.arena.translated_z, key)
            || self.arena.holds_below(&self.arena.transform_lists, key)
    }

    /// For every live node whose X or Y layout position comes from a containing block rather than
    /// its parent's normal flow, returns `(id, x_anchor, y_anchor)` in preorder.
    pub fn layout_anchors(&self) -> Vec<(ViewId, crate::LayoutAnchor, crate::LayoutAnchor)> {
        self.layout
            .as_deref()
            .and_then(LayoutMirror::tree_ref)
            .map_or_else(Vec::new, |tree| tree.layout_anchors(&self.arena))
    }

    /// Nodes the layout engine holds: the live nodes, when every removal
    /// reached it.
    #[cfg(test)]
    pub(crate) fn engine_nodes(&self) -> usize {
        self.layout
            .as_deref()
            .and_then(LayoutMirror::tree_ref)
            .map_or(0, LayoutTree::node_count)
    }

    /// The engine tree (tests read its counters and presentation).
    #[cfg(test)]
    pub(crate) fn tree(&self) -> &LayoutTree {
        self.layout
            .as_deref()
            .and_then(LayoutMirror::tree_ref)
            .expect("a mirrored kernel")
    }

    /// The engine tree, mutably.
    pub(crate) fn tree_mut(&mut self) -> &mut LayoutTree {
        engine(&mut self.layout)
    }

    /// A kernel with the given host text measurer. It links every grammar
    /// and grid layout ([`crate::style::link_all`]).
    pub fn new(measurer: Box<dyn TextMeasurer>) -> Self {
        crate::style::link_all();
        Self::by_use(measurer)
    }

    /// [`Kernel::new`] for a host that links grid layout and the style
    /// grammars by use (LLP 1047.001 D10): a grid, or a row whose grammar is
    /// linked by use, needs the host to have linked it.
    pub fn by_use(measurer: Box<dyn TextMeasurer>) -> Self {
        let mut kernel = Self::on_demand(measurer);
        kernel.layout = Some(Box::new(LayoutTree::new()));
        kernel.on_demand = false;
        kernel
    }

    /// A kernel keeping no layout engine tree until a layout is first asked
    /// for, when it builds one from the arena. For a host whose platform lays
    /// out (the browser): commits then create no engine nodes and derive no
    /// engine styles, and a kernel that never lays out links no engine code.
    /// Layout, when asked for, is the same, a grid's once linked; it links
    /// no grammar ([`Kernel::by_use`]).
    pub fn on_demand(measurer: Box<dyn TextMeasurer>) -> Self {
        Kernel {
            arena: NodeArena::new(),
            layout: None,
            measurer,
            selectors: SelectorIndex::new(),
            epoch: 0,
            shared_element_epoch: 0,
            incarnation: 1,
            provisional_layouts: 0,
            layouts: 0,
            reports: Default::default(),
            restyled: Default::default(),
            receipts: VecDeque::new(),
            document_commit: None,
            document_commit_shared_elements: false,
            document_commit_values: Vec::new(),
            value_revisions: Default::default(),
            region: None,
            region_leases: Default::default(),
            on_demand: true,
            detached: false,
            awaiting: Default::default(),
            symbol_revision: None,
            segments_revision: None,
            inline_image_paragraphs: Vec::new(),
            wide: Default::default(),
            focus_watch: Default::default(),
        }
    }

    /// A kernel with the deterministic reference measurer.
    pub fn with_monospace() -> Self {
        Self::new(Box::new(MonospaceMeasurer::default()))
    }

    /// [`Kernel::on_demand`] with the deterministic reference measurer,
    /// linking grid layout as [`Kernel::new`] does.
    pub fn with_monospace_on_demand() -> Self {
        crate::layout::link_grid_layout();
        Self::on_demand(Box::new(MonospaceMeasurer::default()))
    }

    /// Build the engine's tree when it doesn't yet mirror the arena.
    /// Ready for any layout, the main one, a content region's or a height
    /// probe's: the engine tree, and the natural sizes the kernel measures
    /// itself (`measure_symbols`).
    fn mirror(&mut self) {
        if self.layout.is_none() {
            self.layout = Some(Box::new(LayoutTree::rebuild(&mut self.arena)));
        }
        self.measure_symbols(true);
        self.measure_segments();
        self.reopen_whole();
    }

    /// Live node count.
    pub fn live_count(&self) -> usize {
        self.arena.live_count()
    }

    /// The arena, for readers that want the columns directly.
    pub fn arena(&self) -> &NodeArena {
        &self.arena
    }

    /// The arena, for a crate module that keeps a registry in it.
    pub(crate) fn arena_mut(&mut self) -> &mut NodeArena {
        &mut self.arena
    }

    /// The arena, the engine tree and the measurer, for the multicol probe.
    #[cfg(test)]
    pub(crate) fn parts(&mut self) -> (&NodeArena, &LayoutTree, &mut dyn TextMeasurer) {
        let tree = self.layout.as_deref().and_then(LayoutMirror::tree_ref);
        (&self.arena, tree.expect("laid out"), self.measurer.as_mut())
    }

    /// Root wire ids in attach order.
    pub fn roots(&self) -> Vec<ViewId> {
        self.arena
            .roots()
            .iter()
            .map(|r| self.arena.local_id(*r))
            .collect()
    }

    /// Register one explicitly sized content region. No schema/authoring change.
    /// Ordinary layout is refused while registered so hosts cannot bypass the
    /// selected publication and accidentally measure/paint pending live source.
    pub fn set_content_region(
        &mut self,
        binding: Option<crate::ContentRegion>,
    ) -> Result<bool, KernelError> {
        self.set_content_region_profile(binding, crate::region::RegionProfile::PinnedOffers)
    }

    /// Explicit kernel count policy. SplitFacts callers must understand request
    /// purpose and separately admit native bytes/external retained owners.
    /// Existing registration keeps PinnedOffers64 and all its artifact semantics.
    pub fn set_content_region_profile(
        &mut self,
        binding: Option<crate::ContentRegion>,
        profile: crate::region::RegionProfile,
    ) -> Result<bool, KernelError> {
        self.mirror();
        if binding.is_some() && self.arena.blocks.any_given() {
            return Err(LayoutError::HostBlock("no content region beside a block").into());
        }
        if binding.is_some() && engine(&mut self.layout).has_presented_height() {
            return Err(LayoutError::ContentRegion(
                "clear the presented height before region registration",
            )
            .into());
        }
        if self.region.as_ref().map(|r| (r.binding, r.profile)) == binding.map(|b| (b, profile)) {
            return Ok(false);
        }
        if binding.is_some()
            && profile == crate::region::RegionProfile::PinnedOffers
            && self.region_leases.has_live()
        {
            return Err(
                LayoutError::ContentRegion("split leases prevent profile downgrade").into(),
            );
        }
        let replacing = self.region.is_some();
        let next = binding
            .map(|b| {
                crate::region::RegionState::new(&self.arena, b, profile, self.region_leases.clone())
            })
            .transpose()?;
        self.region = next;
        self.imply_blocks();
        // The previous region cut its owner's ordinary child edge. Restore
        // current authored topology when replacing or removing it, only AFTER
        // the new binding passed preflight. Invalid replacement leaves it intact.
        if replacing || binding.is_none() {
            self.layout = Some(Box::new(LayoutTree::rebuild(&mut self.arena)));
        }
        Ok(true)
    }

    /// Publish the shell and attempt one UI-owned content layout. A miss returns
    /// a usable shell plus an explicit selected branch, never fake final metrics.
    pub fn compute_region_layout(
        &mut self,
        root: ViewId,
        offer: Offer,
        inputs: crate::RegionInputs,
    ) -> Result<crate::RegionLayoutReceipt, KernelError> {
        self.mirror();
        if !offer.is_finite() {
            return Err(LayoutError::InvalidOffer.into());
        }
        let slot = self
            .arena
            .slot_of(root)
            .ok_or(LayoutError::UnknownView(root))?;
        if !self.arena.is_root(slot) {
            return Err(LayoutError::NotARoot(root).into());
        }
        self.apply_layout_viewport(offer)?;
        self.imply_blocks();
        let withheld = self.withhold_observations();
        let mut result = self.region_pass(slot, offer, inputs)?;
        self.solve_region_observations(slot, offer, inputs, &withheld, &mut result)?;
        self.layouts += 1;
        self.reports.laid_out(&self.arena);
        result.shell.restyled = self.take_restyled(slot);
        Ok(result)
    }

    /// One layout of the root `slot` with its content region: the region's
    /// shell and content, then the top-layer subtrees.
    fn region_pass(
        &mut self,
        slot: u32,
        offer: Offer,
        inputs: crate::RegionInputs,
    ) -> Result<crate::RegionLayoutReceipt, KernelError> {
        let region = self
            .region
            .as_mut()
            .ok_or(LayoutError::ContentRegion("no registered region"))?;
        let result = region.compute(
            &mut self.arena,
            engine(&mut self.layout),
            self.measurer.as_mut(),
            (slot, offer),
            inputs,
            self.epoch,
        );
        if result.is_err() {
            // A numeric callback error can have cached its containment zero in
            // the shell too. No failed derived cache is reused on recovery.
            self.layout = Some(Box::new(LayoutTree::rebuild(&mut self.arena)));
        }
        let provisional = region.provisional_chrome;
        let mut result = result?;
        // Top-layer subtrees are independent of the region's publication.
        if let Err(e) = self.lay_out_blocks(slot, &mut result.shell) {
            self.layout = Some(Box::new(LayoutTree::rebuild(&mut self.arena)));
            return Err(e.into());
        }
        if provisional || engine(&mut self.layout).provisional_chrome() {
            self.provisional_layouts += 1;
        }
        Ok(result)
    }

    /// Bounded kernel-owned source/offer retention, separately from native heap.
    pub fn region_retention(&self) -> crate::region::RegionRetention {
        self.region
            .as_ref()
            .map_or_else(Default::default, |r| r.retention())
    }

    /// At most one immutable first-missing request. Copying shares its snapshot.
    pub fn region_text_request(&self) -> Option<&crate::RegionTextRequest> {
        self.region.as_ref()?.pending.as_ref()
    }

    /// Deliver an exact answer. Default/final-paint requests retain their
    /// source/shape owner; explicit split measurements release the payload.
    /// Final-paint metrics must exactly match the prior scalar fact.
    /// Stale/duplicate delivery returns false before metric validation. The host
    /// must budget opaque allocations; this API bounds their number, not heap.
    pub fn resolve_region_text(
        &mut self,
        request: &crate::RegionTextRequest,
        metrics: crate::TextMetrics,
        artifact: std::rc::Rc<dyn std::any::Any>,
    ) -> Result<bool, KernelError> {
        match &mut self.region {
            Some(r) => Ok(r.resolve(request, metrics, artifact)?),
            None => Ok(false),
        }
    }

    /// Lay out one root under an offer and publish frames. The receipt names
    /// every node whose frame changed.
    pub fn compute_layout(
        &mut self,
        root: ViewId,
        offer: Offer,
    ) -> Result<LayoutReceipt, KernelError> {
        self.compute_layout_presented(root, offer, &[])
    }

    /// Lay out with cached derived heights; an empty slice clears all owners.
    /// Preflight is atomic with respect to the previous projection/publication.
    /// Equal samples reuse layout caches; central authored style writes refresh
    /// every other field while retaining the sample. Clearing/switching restores
    /// current authored lowering, never a saved target. Publication stays per
    /// root: clearing a projection in another root dirties that root for its next
    /// layout but does not publish it in this receipt.
    ///
    /// Matches ordinary authored lowering: a root keeps its authored box sizing.
    ///
    /// Auto height requires border-box sizing; percent, env, negative, hidden
    /// and inline heights are unsupported. Sampling auto is explicit host intent,
    /// not automatic transition adoption or a change to authored CSS defaults.
    /// If authoring changes eligibility, the adapter must retire its height
    /// ownership and omit that sample; unsupported samples are refused.
    pub fn compute_layout_presented(
        &mut self,
        root: ViewId,
        offer: Offer,
        presented: &[PresentedHeight],
    ) -> Result<LayoutReceipt, KernelError> {
        let out = (|| -> Result<LayoutReceipt, KernelError> {
            self.mirror();
            engine(&mut self.layout).reset_size_cache_counts();
            let slot = self.layout_root_slot(root, offer)?;
            self.tree_mut().height_slots.clear();
            for sample in presented {
                self.validate_presented_height(slot, *sample)?;
                let slots = &mut self.tree_mut().height_slots;
                if slots.insert(sample.node, None).is_some() {
                    return Err(LayoutError::DuplicatePresentedHeight(sample.node).into());
                }
            }
            self.apply_layout_viewport(offer)?;
            self.imply_blocks();
            engine(&mut self.layout).present_heights(&self.arena, presented);
            // The root, then each subtree a host gave a block (LLP 1115.002 D8.2) or aspect-fit guide (LLP 1123 D16)
            let offer = self.root_offer(slot, offer);
            self.seed_new_observers(slot);
            let first = self.lay_out_roots(slot, offer);
            // Measure every observation again after a pass that failed, whose frames no receipt names
            if first.is_err() {
                self.arena.observations.invalidate();
            }
            let result = match first {
                ok @ Ok(_) => ok,
                Err(LayoutError::Engine(_)) => {
                    // The engine tree is derived state: rebuild it from the columns and retry once.
                    self.layout = Some(Box::new(LayoutTree::rebuild(&mut self.arena)));
                    engine(&mut self.layout).present_heights(&self.arena, presented);
                    self.lay_out_roots(slot, offer)
                }
                Err(e) => Err(e),
            };
            let mut receipt = match result {
                Ok(receipt) => receipt,
                Err(e) => {
                    // Rebuild derived state so the next valid measurement retries instead of publishing cached zeros.
                    self.layout = Some(Box::new(LayoutTree::rebuild(&mut self.arena)));
                    return Err(e.into());
                }
            };
            let relayout = &mut |k: &mut Kernel| Ok(k.lay_out_roots(slot, offer)?);
            self.solve_observations(slot, relayout, &[], &mut receipt)?;
            self.layouts += 1;
            self.reports.laid_out(&self.arena);
            receipt.restyled = self.take_restyled(slot);
            receipt.epoch = self.epoch;
            if engine(&mut self.layout).provisional_chrome() {
                self.provisional_layouts += 1;
            }
            Ok(receipt)
        })();
        self.arena.observations.takings.adopted.clear();
        self.arena.observations.starts.clear();
        out
    }

    /// Pre-seed newly mounted non-hidden observers from an already-settled sibling in the same
    /// container or list (matching `components`) before the first `lay_out_roots` pass, so virtualized
    /// list fills settle in round 0 without forcing a second full `lay_out_roots` pass.
    fn seed_new_observers(&mut self, root: u32) {
        if self.arena.readers.observers.is_empty() || self.arena.observations.inputs.is_empty() {
            return;
        }
        let scope = |arena: &NodeArena, s: u32| -> Option<u32> {
            let parent = arena.parent(s)?;
            if area::scroll_view(arena, parent) {
                return Some(parent);
            }
            if let Some(grand) = arena.parent(parent) {
                if area::scroll_view(arena, grand) {
                    return Some(grand);
                }
            }
            Some(parent)
        };
        let mut unseeded: Vec<(u32, u32, crate::style::calc::Components)> = Vec::new();
        for s in self.arena.readers.observers.iter() {
            if self.arena.observations.inputs.contains_key(&s)
                || self.arena.observations.has_readout(s)
                || !self.arena.is_live(s)
                || self.arena.flags(s).has(NodeFlags::HIDDEN)
                || !observe::within(&self.arena, s, root)
            {
                continue;
            }
            if let (Some(container), Some(&components)) =
                (scope(&self.arena, s), self.arena.readers.observed.get(&s))
            {
                unseeded.push((s, container, components));
            }
        }
        if unseeded.is_empty() {
            return;
        }
        let mut seeds: crate::id::IdMap<(u32, crate::style::calc::Components), observe::Observed> =
            crate::id::IdMap::default();
        for (&s, &input) in &self.arena.observations.inputs {
            if !self.arena.is_live(s) || self.arena.flags(s).has(NodeFlags::HIDDEN) {
                continue;
            }
            if let (Some(container), Some(&components)) =
                (scope(&self.arena, s), self.arena.readers.observed.get(&s))
            {
                seeds.entry((container, components)).or_insert(input);
            }
        }
        if seeds.is_empty() {
            return;
        }
        let mut seeded = Vec::new();
        for (s, container, components) in unseeded {
            if let Some(&input) = seeds.get(&(container, components)) {
                self.arena.observations.inputs.insert(s, input);
                seeded.push(s);
            }
        }
        if !seeded.is_empty() {
            let captured = readers::Readers::captured(&mut self.arena, &seeded);
            self.restyle_readers(&seeded);
            self.restyle_readers(&captured);
        }
    }

    fn layout_root_slot(&self, root: ViewId, offer: Offer) -> Result<u32, KernelError> {
        if self.region.is_some() {
            return Err(
                LayoutError::ContentRegion("use compute_region_layout while registered").into(),
            );
        }
        if !offer.is_finite() {
            return Err(LayoutError::InvalidOffer.into());
        }
        let slot = self
            .arena
            .slot_of(root)
            .ok_or(LayoutError::UnknownView(root))?;
        if !self.arena.is_root(slot) {
            return Err(LayoutError::NotARoot(root).into());
        }
        Ok(slot)
    }

    fn validate_presented_height(&self, root: u32, p: PresentedHeight) -> Result<(), LayoutError> {
        if !p.px.is_finite() || p.px < 0.0 {
            return Err(LayoutError::InvalidPresentedHeight);
        }
        if p.epoch != self.epoch {
            return Err(LayoutError::StalePresentedHeight {
                expected: self.epoch,
                actual: p.epoch,
            });
        }
        self.validate_height_owner(root, p.node)
    }

    fn validate_height_owner(&self, root: u32, node: NodeKey) -> Result<(), LayoutError> {
        let slot = self
            .arena
            .resolve(node)
            .ok_or(LayoutError::UnknownPresentedNode(node))?;
        if slot != root && !self.arena.is_ancestor(root, slot) {
            return Err(LayoutError::PresentedHeightOutsideRoot(node));
        }
        let style = self.arena.style(slot);
        let supported = match style.height {
            Dimension::Points(px) => px.is_finite() && px >= 0.0,
            Dimension::Auto => style.box_sizing == BoxSizing::BorderBox,
            _ => false,
        };
        let mut ancestors = std::iter::successors(Some(slot), |&s| self.arena.parent(s));
        let hidden = |s| self.arena.style(s).display == Display::None;
        if !supported || self.arena.in_paragraph(slot) || ancestors.any(hidden) {
            return Err(LayoutError::UnsupportedPresentedHeight(node));
        }
        Ok(())
    }

    /// A native worker replaced pending paragraph metrics. Stale allocation or
    /// source completions cannot invalidate a successor paragraph.
    pub fn invalidate_text_metrics(&mut self, key: NodeKey, revision: u64) -> bool {
        let Some(node) = self.node_by_key(key) else {
            return false;
        };
        if !node
            .paragraph_stamp()
            .is_some_and(|s| s.metric_revision() == revision)
        {
            return false;
        }
        if let (Some(node), Some(layout)) =
            (self.arena.taffy(key.index), self.layout.as_deref_mut())
        {
            layout.mark_dirty(node);
        }
        true
    }

    /// Set the root font size (CSS's `medium`, 16 by default): what `rem`
    /// resolves against and what text no ancestor sizes inherits. The host's
    /// fact — Dynamic Type on iOS, the browser's root size on the web — which
    /// the next commit applies, re-resolving every `rem`/`em` row and
    /// invalidating what inherits it, so an empty batch is enough. `px`
    /// never scales. `false` when it is the size already set.
    /// @ref LLP 1069.000 D3
    pub fn set_root_font_size(&mut self, px: f32) -> Result<bool, KernelError> {
        if !px.is_finite() || px <= 0.0 {
            return Err(LayoutError::InvalidRootFontSize.into());
        }
        if self.arena.root_font_size() == px {
            return Ok(false);
        }
        self.arena.root_font_size_next = Some(px);
        Ok(true)
    }

    /// The root font size, as last set (LLP 1069.000 D3).
    pub fn root_font_size(&self) -> f32 {
        self.arena.root_font_size()
    }

    /// Set the display's scale, device pixels a px (1 by default): what a
    /// hairline (`-exact-hairline`) resolves against. The host's fact, as the
    /// root font size is: UIKit's `displayScale`, AppKit's
    /// `backingScaleFactor`, the browser's `devicePixelRatio`, the pixels a
    /// point a shell draws at. The next commit applies it, re-resolving
    /// every hairline row and, on a pixel-snapping host, every border width.
    /// An empty batch is enough. `false` when it is the scale already set.
    /// @ref LLP 1115.000 D10.3
    pub fn set_display_scale(&mut self, scale: f32) -> Result<bool, KernelError> {
        if !scale.is_finite() || scale <= 0.0 {
            return Err(LayoutError::InvalidDisplayScale.into());
        }
        if self.display_scale() == scale {
            self.arena.display_scale_next = Some(scale);
            return Ok(false);
        }
        self.arena.display_scale_next = Some(scale);
        Ok(true)
    }

    /// Whether any live node has a hairline row (on its own style or a state look).
    pub fn has_hairlines(&self) -> bool {
        self.arena.has_hairlines()
    }

    /// The display's scale, as last set (LLP 1115.000 D10.3).
    pub fn display_scale(&self) -> f32 {
        let arena = &self.arena;
        arena
            .display_scale_next
            .or(arena.display_scale)
            .unwrap_or(1.0)
    }

    /// The display scale the host reported, without the layout fallback.
    pub fn reported_display_scale(&self) -> Option<f32> {
        self.arena.display_scale_next.or(self.arena.display_scale)
    }

    /// The EXNODE envelope for `root`, or for every root when `None`.
    pub fn export(&self, root: Option<ViewId>) -> Result<Vec<u8>, KernelError> {
        let slot = match root {
            Some(id) => Some(self.arena.slot_of(id).ok_or(LayoutError::UnknownView(id))?),
            None => None,
        };
        Ok(export::encode(&self.arena, slot, self.epoch)?)
    }

    /// The typed preorder rows for `root`, or for every root when `None`.
    pub fn rows(&self, root: Option<ViewId>) -> Result<Vec<NodeRow>, KernelError> {
        let slot = match root {
            Some(id) => Some(self.arena.slot_of(id).ok_or(LayoutError::UnknownView(id))?),
            None => None,
        };
        Ok(export::rows(&self.arena, slot)
            .into_iter()
            .map(|(_, row)| row)
            .collect())
    }

    /// One typed export row, with depth zero as for an exported subtree root.
    /// Does not visit the node's descendants; detached live nodes are included.
    pub fn row(&self, id: ViewId) -> Option<NodeRow> {
        Some(export::row(&self.arena, self.arena.slot_of(id)?, 0))
    }

    /// One node by wire id.
    pub fn node(&self, id: ViewId) -> Option<NodeRef<'_>> {
        let slot = self.arena.slot_of(id)?;
        Some(self.node_at(slot))
    }

    /// The nodes under `roots`, in preorder, whose type and props `keep`
    /// accepts: a
    /// walk over the arena's own child lists, allocating nothing per node
    /// (a host's per-commit scan for the few nodes it cares about).
    pub fn preorder_where(
        &self,
        roots: &[ViewId],
        mut keep: impl FnMut(NodeType, &PropList) -> bool,
    ) -> Vec<ViewId> {
        let mut out = Vec::new();
        let mut stack: Vec<u32> = roots
            .iter()
            .rev()
            .filter_map(|id| self.arena.slot_of(*id))
            .collect();
        while let Some(slot) = stack.pop() {
            if keep(self.arena.node_type(slot), self.arena.props(slot)) {
                out.push(self.arena.local_id(slot));
            }
            stack.extend(self.arena.children(slot).iter().rev());
        }
        out
    }

    /// Whether any live node has prop `id` (a [`Kernel::preorder_where`]
    /// for it can be skipped when none does).
    pub fn has_prop(&self, id: PropId) -> bool {
        self.arena.has_prop(id)
    }

    /// Whether any live node is a `node_type`.
    pub fn has_type(&self, node_type: NodeType) -> bool {
        self.arena.has_type(node_type)
    }

    /// One node by key; `None` once that allocation is gone.
    pub fn node_by_key(&self, key: NodeKey) -> Option<NodeRef<'_>> {
        let slot = self.arena.resolve(key)?;
        Some(self.node_at(slot))
    }

    fn node_at(&self, slot: u32) -> NodeRef<'_> {
        NodeRef::at(&self.arena, slot)
    }

    /// Every node whose `id` prop is `id`, oldest first: what a command
    /// naming an element (`showPicker("attach")`) resolves.
    pub fn find_by_id(&self, id: &str) -> Vec<NodeKey> {
        self.selectors
            .lookup_id(id)
            .iter()
            .map(|slot| self.arena.key(*slot))
            .collect()
    }

    /// Of `views`, the one first in tree order (preorder from the roots in
    /// attach order): the one `document.getElementById` finds among them.
    /// A view under no root comes after every attached one, and a view the
    /// kernel does not hold after those, the lowest id first in each.
    /// `None` only for no views; one view alone is answered without a walk.
    pub fn first_in_tree_order(&self, views: impl IntoIterator<Item = ViewId>) -> Option<ViewId> {
        let mut views = views.into_iter();
        let first = views.next()?;
        let Some(second) = views.next() else {
            return Some(first);
        };
        [first, second]
            .into_iter()
            .chain(views)
            .min_by_key(|&view| {
                let path = self.arena.slot_of(view).map(|slot| self.tree_path(slot));
                let rank = match path {
                    Some(Some(_)) => 0,
                    Some(None) => 1,
                    None => 2,
                };
                (rank, path.flatten(), view)
            })
    }

    /// Whether `key`'s node is in the tree: a root, or under one.
    pub fn in_tree(&self, key: NodeKey) -> bool {
        (self.arena.resolve(key)).is_some_and(|slot| self.tree_path(slot).is_some())
    }

    /// Where `slot` stands in the tree: its root's place among the roots,
    /// then its place among each parent's children down to it, which order
    /// as preorder does (an ancestor's path is a prefix of its
    /// descendants'). `None` for a slot under no root.
    fn tree_path(&self, slot: u32) -> Option<Vec<usize>> {
        let mut path = Vec::new();
        let mut at = slot;
        while let Some(parent) = self.arena.parent(at) {
            let place = self.arena.child_index(at);
            debug_assert_eq!(self.arena.children(parent).get(place), Some(&at));
            path.push(place);
            assert!(
                path.len() < self.arena.slot_count(),
                "a parent chain has no cycle"
            );
            at = parent;
        }
        path.push(self.arena.roots().iter().position(|&root| root == at)?);
        path.reverse();
        Some(path)
    }

    /// Every node carrying `test_id`, in structural tree order.
    pub fn find_by_test_id(&self, test_id: &str) -> Vec<NodeKey> {
        let mut hits = crate::sorted::SlotSet::default();
        for &slot in self.selectors.lookup(test_id) {
            hits.insert(slot);
        }
        if hits.is_empty() {
            return Vec::new();
        }
        let order: Vec<u32> = export::rows(&self.arena, None)
            .into_iter()
            .map(|(slot, _)| slot)
            .collect();
        let mut out: Vec<NodeKey> = order
            .iter()
            .filter(|s| hits.contains(**s))
            .map(|s| self.arena.key(*s))
            .collect();
        // Detached nodes (no root above them) come last, by slot.
        let mut ordered = crate::sorted::SlotSet::default();
        for &slot in &order {
            ordered.insert(slot);
        }
        out.extend(
            hits.iter()
                .filter(|s| !ordered.contains(*s))
                .map(|s| self.arena.key(s)),
        );
        out
    }

    /// First match in the same order as `find_by_test_id`, without collecting all matches.
    pub fn find_first_by_test_id(&self, test_id: &str) -> Option<NodeKey> {
        let indexed = self.selectors.lookup(test_id);
        if indexed.len() <= 1 {
            return indexed.first().map(|slot| self.arena.key(*slot));
        }
        let mut stack: Vec<u32> = self.arena.roots().iter().rev().copied().collect();
        while let Some(slot) = stack.pop() {
            if self.arena.props(slot).str(crate::generated::PropId::TestId) == Some(test_id) {
                return Some(self.arena.key(slot));
            }
            stack.extend(self.arena.children(slot).iter().rev().copied());
        }
        // No attached match: the existing all-match query orders detached slots last.
        indexed.iter().min().map(|slot| self.arena.key(*slot))
    }

    /// Retained commit receipts, oldest first, decoded when requested.
    /// Commits return their receipt directly; history reads own their copies.
    pub fn receipts(&self) -> impl Iterator<Item = CommitReceipt> + '_ {
        self.receipts.iter().map(RetainedReceipt::receipt)
    }

    /// Destroy every node and bump the incarnation. Keys minted before never resolve again.
    pub fn reset(&mut self) {
        self.document_commit = None;
        self.document_commit_shared_elements = false;
        self.document_commit_values.clear();
        self.value_revisions.clear();
        self.region = None;
        self.arena.reset();
        self.layout =
            (!self.on_demand).then(|| Box::new(LayoutTree::new()) as Box<dyn LayoutMirror>);
        self.selectors.clear();
        self.receipts.clear();
        self.restyled.clear();
        self.awaiting.clear();
        self.inline_image_paragraphs.clear();
        self.focus_watch = Default::default();
        self.incarnation += 1;
        self.epoch += 1;
        self.shared_element_epoch += 1;
        self.wide_changed();
    }

    /// A second kernel built from this one's columns alone — the layout engine
    /// and indexes are reconstructed, never copied. Used by the result-equality
    /// gate: a rehydrated kernel must lay out bit-identically to the original.
    pub fn rehydrate(&self, measurer: Box<dyn TextMeasurer>) -> Kernel {
        // Public arena cloning itself creates a fresh paragraph namespace;
        // rehydration is not the only way callers can fork authored state.
        let mut arena = self.arena.clone();
        // What this kernel's measurer answered is not the new one's to give
        arena.segment_measures.clear();
        let layout: Option<Box<dyn LayoutMirror>> = Some(Box::new(LayoutTree::rebuild(&mut arena)));
        let mut selectors = SelectorIndex::new();
        for slot in arena.iter_live() {
            selectors.index(slot, arena.props(slot));
        }
        Kernel {
            arena,
            layout,
            measurer,
            selectors,
            epoch: self.epoch,
            shared_element_epoch: self.shared_element_epoch,
            incarnation: self.incarnation,
            provisional_layouts: self.provisional_layouts,
            layouts: self.layouts,
            reports: self.reports.clone(),
            restyled: self.restyled.clone(),
            receipts: VecDeque::new(),
            document_commit: None,
            document_commit_shared_elements: false,
            document_commit_values: Vec::new(),
            value_revisions: self.value_revisions.clone(),
            region: None,
            region_leases: Default::default(),
            on_demand: self.on_demand,
            detached: self.detached,
            awaiting: Default::default(),
            symbol_revision: None,
            segments_revision: None,
            inline_image_paragraphs: Vec::new(),
            wide: Default::default(),
            focus_watch: Default::default(),
        }
        .published()
    }
}

impl std::fmt::Debug for Kernel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kernel")
            .field("live", &self.arena.live_count())
            .field("roots", &self.roots())
            .field("epoch", &self.epoch)
            .field("incarnation", &self.incarnation)
            .finish()
    }
}

#[cfg(test)]
mod block_tests;
#[cfg(test)]
mod cover_tests;
#[cfg(test)]
mod measure_block_tests;
#[cfg(test)]
mod presented_height_tests;
#[cfg(test)]
mod root_fit_tests;
#[cfg(test)]
mod top_layer_tests;

#[cfg(test)]
mod paragraph_domain_tests;

#[cfg(test)]
mod locality_tests;

#[cfg(test)]
mod layout_on_demand_tests;
