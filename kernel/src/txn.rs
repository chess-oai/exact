//! The transactional apply engine: validate the whole batch, then apply.
//!
//! A batch is validated in its entirety against a staged view of the tree
//! (the current arena plus the batch's own earlier ops) before anything is
//! written. Rejection yields a typed [`ApplyError`] and leaves the arena, the
//! layout engine, the selector index, and every receipt exactly as they were.
//! Both ingress forms — decoded EXWF frames and in-process structured apply —
//! enter here; there is no other write path.
//!
//! The apply phase assumes what validation established. If that assumption
//! ever fails it stops and reports [`ApplyError::Internal`] — loud and typed,
//! never a silent skip and never a panic.

use crate::id::{IdMap, IdSet};
use crate::sorted::SortedSet;

use crate::arena::NodeArena;
use crate::error::{ApplyError, StyleDomainError};
use crate::generated::{Display, InheritedStyle, NodeType, PropId, StyleMask};
use crate::id::{NodeFlags, NodeKey, ViewId};
use crate::layout::LayoutMirror;
use crate::segmented;
use crate::selector::SelectorIndex;
use crate::style::prose;
use crate::wire::Op;
mod animation;
mod capacity;
mod defaults;
mod inherited;
mod receipt;
mod staged;
pub(crate) use inherited::propagate_inherited;
use inherited::{inherited_changed, written_direction};
use receipt::rendered;
pub use receipt::{CommitReceipt, Exit};
use staged::{Staged, State, Walk};
mod text_style;

/// The deepest a node may sit below the top of its tree (a root is 0). Layout
/// recurses once per level: a release build uses up to ~3.5 KiB of stack a
/// level (flex; grid 3.3, block 1.9, nested inline runs 0.7), and hosts lay
/// out on their main thread, whose stack is 1 MiB on iOS. 128 levels take
/// ~450 KiB of it; the deepest app tree measured is 9 (Caltrain). A deeper
/// batch is refused with [`ApplyError::TooDeep`] instead of aborting the
/// process on a stack overflow (20,000 levels did).
pub const MAX_DEPTH: u32 = 128;

fn validate(arena: &NodeArena, ops: &[Op]) -> Result<capacity::Batch, ApplyError> {
    let capacity = capacity::Batch::new(arena, ops);
    let mut staged = Staged::new(arena, &capacity);
    let mut creates: u64 = 0;
    // Children placed under a parent they did not have: what can deepen a tree.
    let mut arrivals: Vec<(usize, ViewId)> = Vec::new();
    let mut scratch: Vec<ViewId> = Vec::new();
    for (op_index, op) in ops.iter().enumerate() {
        match op {
            Op::CreateView { id, node_type } => match staged.state(*id) {
                State::Live(existing) | State::Created(existing) => {
                    if existing != *node_type {
                        return Err(ApplyError::TypeMismatch {
                            op_index,
                            id: *id,
                            existing,
                            requested: *node_type,
                        });
                    }
                }
                State::Destroyed | State::Unknown => {
                    staged.destroyed.remove(id);
                    staged.created.insert(*id, *node_type);
                    staged.parents.insert(*id, None);
                    staged.children.insert(*id, Vec::new());
                    creates += 1;
                }
            },
            Op::DestroyView { id } => {
                staged.require(op_index, *id)?;
                staged.destroy(*id, &mut scratch);
            }
            Op::SetProp { id, prop, value } => {
                staged.require(op_index, *id)?;
                if value.kind() != prop.kind() {
                    return Err(ApplyError::PropKindMismatch {
                        op_index,
                        prop: *prop,
                        expected: prop.kind(),
                        actual: value.kind(),
                    });
                }
            }
            Op::SetLooks { id, looks } => {
                staged.require(op_index, *id)?;
                let mut last = None;
                for (state, patch) in looks {
                    // Each state once, ascending; only the rows `schema.json` admits for
                    // that state, set or cleared.
                    let rows = crate::look_rows_for(*state);
                    if rows.is_empty()
                        || last.is_some_and(|l| l >= *state)
                        || !patch.mask.union(patch.written).minus(rows).is_empty()
                        || patch.validate_domain().is_err()
                    {
                        return Err(ApplyError::LookRow {
                            op_index,
                            state: *state,
                        });
                    }
                    last = Some(*state);
                }
            }
            Op::SetStyle { id, patch } => {
                staged.require(op_index, *id)?;
                // `outline-style: solid` is admitted in `:focus-visible` looks alone (LLP 1104 D6).
                if patch.mask.has(crate::StyleId::OutlineStyle)
                    && patch.outline_style == crate::OutlineStyle::Solid
                {
                    return Err(ApplyError::KeywordNotAdmitted {
                        op_index,
                        style: crate::StyleId::OutlineStyle,
                    });
                }
                if let Err(error) = patch.validate_domain() {
                    return Err(match error {
                        StyleDomainError::InvalidLineHeight => {
                            ApplyError::InvalidLineHeight { op_index }
                        }
                        StyleDomainError::NonFinite(style) => {
                            ApplyError::NonFiniteStyle { op_index, style }
                        }
                        StyleDomainError::AutoNotAdmitted(style) => {
                            ApplyError::AutoNotAdmitted { op_index, style }
                        }
                        StyleDomainError::PercentNotAdmitted(style) => {
                            ApplyError::PercentNotAdmitted { op_index, style }
                        }
                        StyleDomainError::KeywordNotAdmitted(style) => {
                            ApplyError::KeywordNotAdmitted { op_index, style }
                        }
                        StyleDomainError::TooManyTracks { style, count } => {
                            ApplyError::TooManyTracks {
                                op_index,
                                style,
                                count,
                            }
                        }
                        StyleDomainError::InvalidGridTrack(style) => {
                            ApplyError::InvalidGridTrack { op_index, style }
                        }
                        StyleDomainError::InvalidGridSpan(style) => {
                            ApplyError::InvalidGridSpan { op_index, style }
                        }
                        StyleDomainError::InvalidTransition(error) => {
                            ApplyError::InvalidTransition { op_index, error }
                        }
                        StyleDomainError::InvalidAnimation(error) => {
                            ApplyError::InvalidAnimation { op_index, error }
                        }
                    });
                }
            }
            Op::ClearProp { id, .. } | Op::ClearStyle { id, .. } => {
                staged.require(op_index, *id)?;
            }
            Op::SetChildren { id, children } => {
                let node_type = staged.require(op_index, *id)?;
                if !node_type.can_hold_children() && !children.is_empty() {
                    return Err(ApplyError::LeafCannotHoldChildren {
                        op_index,
                        id: *id,
                        node_type,
                    });
                }
                let mut seen = IdSet::with_capacity_and_hasher(children.len(), Default::default());
                let (ancestors, walk) = if children.is_empty() {
                    (IdSet::default(), Walk::Ended)
                } else {
                    staged.ancestors(*id)
                };
                for child in children {
                    if *child == *id {
                        return Err(ApplyError::SelfChild { op_index, id: *id });
                    }
                    if !seen.insert(*child) {
                        return Err(ApplyError::DuplicateChild {
                            op_index,
                            parent: *id,
                            child: *child,
                        });
                    }
                    let child_type = staged.require(op_index, *child)?;
                    if node_type == NodeType::Text && !child_type.in_text() {
                        return Err(ApplyError::InlineRunNotText {
                            op_index,
                            parent: *id,
                            child: *child,
                            node_type: child_type,
                        });
                    }
                    // @ref LLP 1055 D3 — an `svg` or `g` holds SVG elements
                    // and nothing else; an SVG element lives only there.
                    let svg_parent = node_type.is_svg_container();
                    if svg_parent != child_type.is_svg_element() {
                        return Err(ApplyError::SvgContent {
                            op_index,
                            parent: *id,
                            child: *child,
                        });
                    }
                    if staged.is_root(*child) {
                        return Err(ApplyError::RootAsChild {
                            op_index,
                            parent: *id,
                            child: *child,
                        });
                    }
                    if walk == Walk::Cycle || ancestors.contains(child) {
                        return Err(ApplyError::Cycle {
                            op_index,
                            parent: *id,
                            child: *child,
                        });
                    }
                }
                if walk == Walk::TooDeep {
                    return Err(ApplyError::TooDeep {
                        op_index,
                        id: children[0],
                        depth: MAX_DEPTH + 1,
                    });
                }
                scratch.clear();
                staged.for_each_child(*id, |old| {
                    if !seen.contains(&old) {
                        scratch.push(old);
                    }
                });
                for &old in &scratch {
                    staged.parents.insert(old, None);
                }
                // A child arriving from another parent leaves it by this
                // write alone: that parent's staged list filters it out.
                for child in children {
                    if staged.parent_of(*child) != Some(*id) {
                        arrivals.push((op_index, *child));
                        staged.parents.insert(*child, Some(*id));
                    }
                }
                staged.children.insert(*id, children.clone());
            }
            Op::AttachRoot { id } => {
                staged.require(op_index, *id)?;
                if staged.parent_of(*id).is_some() {
                    return Err(ApplyError::RootHasParent { op_index, id: *id });
                }
                staged.roots_removed.remove(id);
                staged.roots_added.insert(*id);
            }
        }
    }
    staged.check_depth(&arrivals)?;
    animation::validate(arena, &staged, ops)?;
    // Conservative: ignores free-slot reuse, so it only ever refuses a batch that
    // would have fit within a few slots of the four-billion-node ceiling.
    if arena.slot_space() as u64 + creates > u32::MAX as u64 {
        return Err(ApplyError::SlotSpaceExhausted);
    }
    Ok(capacity)
}

/// Everything the apply engine writes.
pub struct Target<'a> {
    /// The arena.
    pub arena: &'a mut NodeArena,
    /// The layout engine's side of the commit. A kernel that builds its
    /// tree only when a layout is first asked for (a browser host, whose
    /// browser lays out) passes [`crate::layout::Unmirrored`]: new nodes get
    /// no engine node, and every other engine call follows a node's engine
    /// handle, so none reaches a tree.
    pub layout: &'a mut dyn LayoutMirror,
    /// The selector index.
    pub selectors: &'a mut SelectorIndex,
}

fn live_slot(arena: &NodeArena, op_index: usize, id: ViewId) -> Result<u32, ApplyError> {
    arena.slot_of(id).ok_or(ApplyError::Internal {
        op_index,
        what: "validated op targets a dead id",
    })
}

/// Validate every op, then apply them all. On `Err`, nothing changed — except
/// for [`ApplyError::Internal`], which is a kernel defect (see its docs).
pub fn apply(
    target: Target<'_>,
    ops: &[Op],
    batch: u64,
    root_id: u32,
    epoch: u64,
) -> Result<CommitReceipt, ApplyError> {
    apply_document(target, ops, batch, root_id, epoch, None)
}

pub(crate) fn apply_document(
    target: Target<'_>,
    ops: &[Op],
    batch: u64,
    root_id: u32,
    epoch: u64,
    language: Option<(&str, crate::Direction)>,
) -> Result<CommitReceipt, ApplyError> {
    let mut commit = DocumentCommit::new(batch, root_id, epoch);
    let Target {
        arena,
        layout,
        selectors,
    } = target;
    continue_document(
        Target {
            arena,
            layout,
            selectors,
        },
        ops,
        language,
        &mut commit,
    )?;
    Ok(finish_document(arena, commit))
}

/// Private work retained until a logical document commit publishes once.
/// The ordinary apply path keeps this on its stack; only continuation boxes it.
pub(crate) struct DocumentCommit {
    receipt: CommitReceipt,
    touched: Vec<NodeKey>,
    created: IdSet<u32>,
    left: IdMap<NodeKey, NodeKey>,
    leavers: Vec<crate::handoff::Leaver>,
    pub(crate) removed_focus: Option<crate::kernel::document::CapturedFocus>,
    pub(crate) failed: bool,
}

impl DocumentCommit {
    pub(crate) fn new(batch: u64, root_id: u32, epoch: u64) -> Self {
        Self {
            receipt: CommitReceipt {
                batch,
                root_id,
                epoch,
                ..CommitReceipt::default()
            },
            touched: Vec::new(),
            created: IdSet::default(),
            left: IdMap::default(),
            leavers: Vec::new(),
            removed_focus: None,
            failed: false,
        }
    }
}

/// Validate one phase before writes, then resolve its computed styles. No
/// lifecycle finalization or receipt publication occurs at this boundary.
pub(crate) fn continue_document(
    target: Target<'_>,
    ops: &[Op],
    language: Option<(&str, crate::Direction)>,
    commit: &mut DocumentCommit,
) -> Result<(), ApplyError> {
    let capacity = validate(target.arena, ops)?;
    let Target {
        arena,
        layout,
        selectors,
    } = target;
    let DocumentCommit {
        receipt,
        touched,
        created,
        left,
        leavers,
        ..
    } = commit;
    created.reserve(capacity.created);
    let mut detach = Detach {
        seen: IdSet::with_capacity_and_hasher(capacity.destroyed, Default::default()),
        ..Detach::default()
    };
    // A node this batch creates and then styles: its first engine style
    // would be derived twice, at the create (from the default style) and at
    // the style. It is created with the engine's default instead and derived
    // once: at its style when that changes a layout row, else at the end of
    // the batch (`unstyled`). A list row's mount is a create and a style per
    // node.
    // Most updates create no engine nodes; collect this lookup only when
    // a non-text creation actually needs it.
    let mut styled: Option<IdSet<u32>> = None;
    let mut unstyled: IdSet<u32> = IdSet::default();
    // A text node's final parent decides whether it is a measured paragraph
    // or an inline run. Only paragraphs need an engine node. Defer creation
    // and changes of ownership until this batch's topology and styles settle.
    let mut text_nodes = Vec::new();
    // Creation identity spans the logical commit; text ownership settles each
    // phase. Earlier creations must be resynced when this phase moves them.
    // Keep the ordinary single-phase path's duplicate avoidance allocation-free.
    let earlier_creations = !created.is_empty();
    // Cached parent cascades across `SetChildren` ops in a top-down mount,
    // invalidated on any style/prop/detach mutation (LLP 1214).
    let mut cascade_cache: IdMap<u32, crate::arena::defaults::ParentCascade> = IdMap::default();

    let applied = (|| -> Result<(), ApplyError> {
        for (op_index, op) in ops.iter().enumerate() {
            if !matches!(op, Op::DestroyView { .. }) {
                detach.flush(arena, layout, selectors, touched, receipt);
            }
            match op {
                Op::CreateView { id, node_type } => {
                    if arena.slot_of(*id).is_some() {
                        continue; // live no-op
                    }
                    selectors.references.clear();
                    let slot = arena
                        .alloc(*id, *node_type)
                        .map_err(|_| ApplyError::Internal {
                            op_index,
                            what: "validated batch exhausted slot space",
                        })?;
                    let leaf = if *node_type == NodeType::Text {
                        text_nodes.push(arena.key(slot));
                        None
                    } else if styled
                        .get_or_insert_with(|| {
                            ops.iter()
                                .filter_map(|op| match op {
                                    Op::SetStyle { id, .. } => Some(*id),
                                    _ => None,
                                })
                                .collect()
                        })
                        .contains(id)
                    {
                        unstyled.insert(slot);
                        layout.new_leaf_unstyled(slot, node_type.is_measured_leaf())
                    } else {
                        layout.new_leaf(arena, slot, node_type.is_measured_leaf())
                    };
                    if let Some(node) = leaf {
                        arena.set_taffy(slot, Some(node));
                    }
                    created.insert(slot);
                    receipt.created.push(arena.key(slot));
                    receipt.layout_invalidated = true;
                }
                Op::DestroyView { id } => {
                    let slot = live_slot(arena, op_index, *id)?;
                    selectors.references.clear();
                    cascade_cache.clear();
                    if let Some(exit) = exit(arena, created, left, slot) {
                        receipt.exits.push(exit);
                    }
                    if let Some(parent) = arena.parent(slot) {
                        if arena.node_type(parent) == NodeType::Text {
                            invalidate_text(arena, layout, parent);
                        }
                        detach.parent(parent, arena.default_context(parent));
                        arena.flags_mut(parent).insert(NodeFlags::CHILDREN_DIRTY);
                        touched.push(arena.key(parent));
                    }
                    detach.begin();
                    let subtree = (!arena.children(slot).is_empty()).then(|| arena.subtree(slot));
                    let single = [slot];
                    let victims = subtree.as_deref().unwrap_or(&single);
                    for &s in victims {
                        if let Some(test_id) = arena.props(s).str(PropId::TestId) {
                            detach.selectors.push((test_id.to_string(), s));
                        }
                        if let Some(id) = arena.props(s).str(PropId::Id) {
                            detach.selectors.push((SelectorIndex::id_key(id), s));
                        }
                        if let Some(node) = arena.taffy(s) {
                            detach.nodes.push(node);
                        }
                        if !created.contains(&s) {
                            leavers.extend(crate::handoff::leaver(arena, s));
                        }
                        receipt.destroyed.push(arena.key(s));
                        created.remove(&s);
                        left.remove(&arena.key(s));
                        arena.free_slot(s);
                    }
                    receipt.layout_invalidated = true;
                }
                Op::SetProp { id, prop, value } => {
                    let slot = live_slot(arena, op_index, *id)?;
                    if arena.props(slot).get(*prop) == Some(value) {
                        continue;
                    }
                    if !cascade_cache.is_empty()
                        && matches!(
                            prop,
                            PropId::SemanticTag
                                | PropId::NavigationKey
                                | PropId::AccessibilityRole
                                | PropId::AccessibilityControls
                                | PropId::AccessibilityOrientation
                                | PropId::Type
                                | PropId::ButtonStyle
                                | PropId::Popover
                                | PropId::DefaultSurface
                                | PropId::AlertPart
                                | PropId::ContextPreview
                                | PropId::FontShorthand
                        )
                    {
                        cascade_cache.clear();
                    }
                    let starts = defaults::before_prop(arena, slot, *prop);
                    let font = relative::before_prop(arena, slot);
                    let was_out_of_flow = text_style::is_out_of_flow(arena, slot);
                    let old = arena.set_prop(slot, *prop, value.clone());
                    if *prop == PropId::TestId {
                        selectors.update(
                            slot,
                            old.as_ref().and_then(|v| v.as_str()),
                            value.as_str(),
                        );
                    }
                    if *prop == PropId::Id {
                        selectors.update_id(
                            slot,
                            old.as_ref().and_then(|v| v.as_str()),
                            value.as_str(),
                        );
                    }
                    arena.mark_export_dirty(slot, NodeFlags::PROPS_DIRTY);
                    view_box_changed(arena, layout, slot, *prop, receipt);
                    // A first `value` makes a `progress` the bar (LLP 1116 D8).
                    let changed = (*prop, old.as_ref());
                    receipt.layout_invalidated |=
                        crate::style::top_layer::prop_changed(arena, layout, slot, changed);
                    text_style::flow_changed(arena, slot, was_out_of_flow);
                    if matches!(
                        prop,
                        PropId::Type | PropId::AccessibilityRole | PropId::Href
                    ) || (*prop == PropId::Value && old.is_none())
                    {
                        if let Some(node) = arena.taffy(slot) {
                            layout.restyle(arena, slot, node);
                        }
                        receipt.layout_invalidated = true;
                    }
                    if prop.affects_measure() {
                        invalidate_text(arena, layout, slot);
                        receipt.layout_invalidated = true;
                    } else {
                        arena.revise_text(slot, false);
                        if *prop == PropId::Href {
                            invalidate_text_sources(arena, slot);
                        }
                    }
                    defaults::after_prop(arena, layout, starts, touched, receipt);
                    relative::after_prop(arena, layout, slot, font, touched, receipt);
                    source_changed(arena, slot, *prop, receipt);
                    text_style::shorthand_changed(arena, layout, slot, *prop, touched, receipt);
                    receipt.layout_invalidated |=
                        crate::rows::prop_changed(arena, layout, slot, changed, touched);
                    receipt.layout_invalidated |=
                        segmented::prop_changed(arena, layout, slot, *prop, touched);
                    if *prop == PropId::NavigationBar
                        && (old.as_ref().and_then(|v| v.as_str()) == Some("transparent"))
                            != (value.as_str() == Some("transparent"))
                    {
                        arena.observations.invalidate_band(Some(slot));
                        receipt.layout_invalidated = true;
                    }
                    touched.push(arena.key(slot));
                }
                Op::ClearProp { id, prop } => {
                    let slot = live_slot(arena, op_index, *id)?;
                    if !cascade_cache.is_empty() {
                        cascade_cache.clear();
                    }
                    let starts = defaults::before_prop(arena, slot, *prop);
                    let font = relative::before_prop(arena, slot);
                    let was_out_of_flow = text_style::is_out_of_flow(arena, slot);
                    if let Some(old) = arena.remove_prop(slot, *prop) {
                        if *prop == PropId::TestId {
                            selectors.update(slot, old.as_str(), None);
                        }
                        if *prop == PropId::Id {
                            selectors.update_id(slot, old.as_str(), None);
                        }
                        arena.mark_export_dirty(slot, NodeFlags::PROPS_DIRTY);
                        view_box_changed(arena, layout, slot, *prop, receipt);
                        let changed = (*prop, Some(&old));
                        receipt.layout_invalidated |=
                            crate::style::top_layer::prop_changed(arena, layout, slot, changed);
                        text_style::flow_changed(arena, slot, was_out_of_flow);
                        if matches!(
                            prop,
                            PropId::Type | PropId::AccessibilityRole | PropId::Href | PropId::Value
                        ) {
                            if let Some(node) = arena.taffy(slot) {
                                layout.restyle(arena, slot, node);
                            }
                            receipt.layout_invalidated = true;
                        }
                        if prop.affects_measure() {
                            invalidate_text(arena, layout, slot);
                            receipt.layout_invalidated = true;
                        } else {
                            arena.revise_text(slot, false);
                            if *prop == PropId::Href {
                                invalidate_text_sources(arena, slot);
                            }
                        }
                        defaults::after_prop(arena, layout, starts, touched, receipt);
                        relative::after_prop(arena, layout, slot, font, touched, receipt);
                        source_changed(arena, slot, *prop, receipt);
                        text_style::shorthand_changed(arena, layout, slot, *prop, touched, receipt);
                        receipt.layout_invalidated |=
                            crate::rows::prop_changed(arena, layout, slot, changed, touched);
                        receipt.layout_invalidated |=
                            segmented::prop_changed(arena, layout, slot, *prop, touched);
                        if *prop == PropId::NavigationBar && old.as_str() == Some("transparent") {
                            arena.observations.invalidate_band(Some(slot));
                            receipt.layout_invalidated = true;
                        }
                        touched.push(arena.key(slot));
                    }
                }
                Op::SetLooks { id, looks } => {
                    let slot = live_slot(arena, op_index, *id)?;
                    if arena.set_looks(slot, looks) {
                        touched.push(arena.key(slot));
                    }
                }
                Op::SetStyle { id, patch } => {
                    let slot = live_slot(arena, op_index, *id)?;
                    let changed = arena.style(slot).changed_mask(patch);
                    if changed.is_empty() {
                        continue;
                    }
                    if !cascade_cache.is_empty()
                        && (changed.intersects(StyleMask::INHERITED)
                            || changed.has(crate::StyleId::Appearance)
                            || changed.has(crate::StyleId::ControlSize))
                        && (cascade_cache.contains_key(&slot) || !arena.children(slot).is_empty())
                    {
                        cascade_cache.clear();
                    }
                    let before = crate::kernel::owner::before_style(arena, slot, changed);
                    let excluded = crate::flow::is_exclusion(arena, slot);
                    let named = arena.named_text_style(slot).is_some();
                    let was_out_of_flow = text_style::is_out_of_flow(arena, slot);
                    arena.patch_style(slot, patch);
                    arena.update_exclusion_count(slot, excluded);
                    text_style::flow_changed(arena, slot, was_out_of_flow);
                    if changed.has(crate::StyleId::Display) {
                        receipt.display_changed.push(arena.key(slot));
                    }
                    // A text style's weight and leading move with its size.
                    let changed = text_style::with_style_rows(arena, slot, changed, named);
                    style_changed(arena, layout, slot, changed, touched, receipt);
                    receipt.layout_invalidated |=
                        segmented::style_changed(arena, layout, slot, changed, touched);
                    if changed.intersects(StyleMask::LAYOUT) {
                        unstyled.remove(&slot);
                    }
                    touched.push(arena.key(slot));
                    propagate_inherited(arena, layout, slot, changed, touched, receipt);
                    crate::kernel::owner::after_style(
                        arena, layout, slot, before, touched, receipt,
                    );
                }
                Op::ClearStyle { id, mask, written } => {
                    let slot = live_slot(arena, op_index, *id)?;
                    let changed = arena.style(slot).cleared_mask(*mask, *written);
                    if changed.is_empty() {
                        continue;
                    }
                    if !cascade_cache.is_empty() {
                        cascade_cache.clear();
                    }
                    let before = crate::kernel::owner::before_style(arena, slot, changed);
                    let excluded = crate::flow::is_exclusion(arena, slot);
                    let named = arena.named_text_style(slot).is_some();
                    let was_out_of_flow = text_style::is_out_of_flow(arena, slot);
                    arena.clear_style(slot, *mask, *written);
                    arena.update_exclusion_count(slot, excluded);
                    text_style::flow_changed(arena, slot, was_out_of_flow);
                    if changed.has(crate::StyleId::Display) {
                        receipt.display_changed.push(arena.key(slot));
                    }
                    let changed = text_style::with_style_rows(arena, slot, changed, named);
                    style_changed(arena, layout, slot, changed, touched, receipt);
                    receipt.layout_invalidated |=
                        segmented::style_changed(arena, layout, slot, changed, touched);
                    touched.push(arena.key(slot));
                    propagate_inherited(arena, layout, slot, changed, touched, receipt);
                    crate::kernel::owner::after_style(
                        arena, layout, slot, before, touched, receipt,
                    );
                }
                Op::SetChildren { id, children } => {
                    let slot = live_slot(arena, op_index, *id)?;
                    let new: Vec<u32> = children
                        .iter()
                        .map(|c| arena.slot_of(*c))
                        .collect::<Option<Vec<u32>>>()
                        .ok_or(ApplyError::Internal {
                            op_index,
                            what: "validated child is not live",
                        })?;
                    if arena.children(slot) == new.as_slice() {
                        continue;
                    }
                    selectors.references.clear();
                    let slot_gp = arena.parent(slot).and_then(|p| cascade_cache.get(&p));
                    let slot_fast_ctx = slot_gp
                        .filter(|gp| arena.child_can_use_parent_cascade(slot, gp))
                        .map(|gp| arena.child_default_context_from_parent(slot, gp));
                    let context = slot_fast_ctx.unwrap_or_else(|| arena.default_context(slot));
                    let (old, retained, detached) = if arena.children(slot).is_empty() {
                        (Vec::new(), IdSet::default(), Vec::new())
                    } else {
                        let old: Vec<u32> = arena.children(slot).to_vec();
                        let retained: IdSet<u32> = new.iter().copied().collect();
                        let detached: Vec<_> = old
                            .iter()
                            .copied()
                            .filter(|o| !retained.contains(o))
                            .map(|o| (o, arena.computed_inherited(o), arena.default_context(o)))
                            .collect();
                        (old, retained, detached)
                    };
                    let arriving_count = new
                        .iter()
                        .filter(|n| arena.parent(**n) != Some(slot))
                        .count();
                    // Whether a grouped list's margins reach each box that
                    // arrives or leaves, read before any parent changes.
                    let reached: Vec<(u32, bool)> =
                        if arena.has_grouped_margins() || arena.has_prop(PropId::ListRows) {
                            let arriving = new.iter().filter(|n| arena.parent(**n) != Some(slot));
                            let leaving = detached.iter().map(|d| &d.0);
                            let at = |n: &u32| (*n, crate::grouped::reached(arena, *n));
                            arriving.chain(leaving).map(at).collect()
                        } else {
                            Vec::new()
                        };
                    let written = written_direction(
                        arena,
                        new.iter()
                            .copied()
                            .filter(|n| arena.parent(*n) != Some(slot))
                            .chain(detached.iter().map(|d| d.0)),
                    );
                    // Whether a list holds each child that moves decides its
                    // lists' margins (`prose::apply`); only two lists can nest.
                    let lists =
                        arena.prose_lists >= 2 && (arriving_count > 0 || !detached.is_empty());
                    let nested = lists && prose::list_ancestors(arena, Some(slot)).next().is_some();
                    // A child arriving from another parent takes its inherited
                    // rows from its new ancestors: remember what it computed
                    // under the old ones, to propagate only what differs. Orphans
                    // and fresh nodes already compute their own/default rows too.
                    // That, and whether a list held it, are read before any
                    // parent changes: a child that leaves in the loop below
                    // may be above one that arrives.
                    let mut moved = Vec::with_capacity(arriving_count);
                    // The last old parent asked, and whether a list held it:
                    // siblings arrive from one parent.
                    let mut held = (None, false);
                    for &n in &new {
                        let parent = arena.parent(n);
                        if parent != Some(slot) {
                            let (before, before_ctx) = if parent.is_none() {
                                arena.simple_orphan_before(n).unwrap_or_else(|| {
                                    (arena.computed_inherited(n), arena.default_context(n))
                                })
                            } else {
                                (arena.computed_inherited(n), arena.default_context(n))
                            };
                            if lists && parent != held.0 {
                                let in_list = prose::list_ancestors(arena, parent).next().is_some();
                                held = (parent, in_list);
                            }
                            let list_changed = lists && held.1 != nested;
                            moved.push((n, before, before_ctx, list_changed));
                        }
                    }
                    for o in &old {
                        if !retained.contains(o) {
                            // @ref LLP 1003.003 D6 — every child detached,
                            // which motion reads as the commit leaves it: a
                            // leaf this batch made is synced whole as created
                            if !created.contains(o) || !arena.children(*o).is_empty() {
                                receipt.reparented.push(arena.key(*o));
                            }
                            arena.set_parent(*o, None);
                            // One that leaves a box a bar keeps the room of takes its space back
                            if crate::kernel::is_room(arena, slot) {
                                crate::kernel::restyle_cover(arena, layout, &[*o]);
                            }
                            // A producer detaches before it destroys: the
                            // parent an exit leaves from is the one it had.
                            if leaving_with(arena, *o).is_some() {
                                left.insert(arena.key(*o), arena.key(slot));
                            }
                        }
                    }
                    // @ref LLP 1003.003 D6 — a node brought from elsewhere
                    // whose subtree this op takes into or out of being
                    // rendered. Until a batch has changed what renders (a
                    // `display`, a detach, a root), each node renders as the
                    // engine last heard; after, the op's view may not be
                    // what the engine heard, so every such node is observed
                    // as the commit leaves it.
                    let shaken =
                        !receipt.reparented.is_empty() || !receipt.display_changed.is_empty();
                    let slot_rendered = !shaken && rendered(arena, slot);
                    for (m, ..) in &moved {
                        // A node this batch made is synced whole as created,
                        // but what it holds may not be
                        if created.contains(m) && arena.children(*m).is_empty() {
                            continue;
                        }
                        let now = slot_rendered && arena.style(*m).display != Display::None;
                        if shaken || rendered(arena, *m) != now {
                            receipt.reparented.push(arena.key(*m));
                        }
                    }
                    // Each arriving child leaves its previous parent, and each
                    // such parent is pruned once — one pass and one engine update
                    // however many of its children moved here.
                    let mut sources = Vec::new();
                    let mut seen: IdSet<u32> = IdSet::default();
                    // A child that comes into a box a bar keeps the room of, or
                    // leaves one, takes no space there or takes it back
                    let rooms = crate::kernel::room_moves(arena, slot, &new);
                    for n in &new {
                        if let Some(p) = arena.parent(*n) {
                            if p != slot && seen.insert(p) {
                                sources.push((p, arena.default_context(p)));
                            }
                        }
                        arena.set_parent(*n, Some(slot));
                    }
                    crate::kernel::restyle_cover(arena, layout, &rooms);
                    let slot_has_reparented = !detached.is_empty() || !sources.is_empty();
                    for (p, context) in sources {
                        if arena.node_type(p) == NodeType::Text {
                            invalidate_text(arena, layout, p);
                        }
                        #[cfg(test)]
                        count(arena.children(p).len(), 0);
                        arena.prune_children(p);
                        sync_children(arena, layout, p);
                        crate::kernel::cover_children_changed(arena, layout, p, touched);
                        arena.flags_mut(p).insert(NodeFlags::CHILDREN_DIRTY);
                        touched.push(arena.key(p));
                        defaults::changed(arena, layout, p, context, touched, receipt);
                    }
                    arena.set_children(slot, new);
                    sync_children(arena, layout, slot);
                    crate::kernel::cover_children_changed(arena, layout, slot, touched);
                    // A box into or out of a grouped list takes or sheds the platform's margins.
                    for (n, was) in reached {
                        if was || crate::grouped::reached(arena, n) {
                            crate::grouped::restyle(arena, layout, n);
                        }
                    }
                    arena.flags_mut(slot).insert(NodeFlags::CHILDREN_DIRTY);
                    if arena.node_type(slot) == NodeType::Text {
                        invalidate_text(arena, layout, slot);
                    }
                    touched.push(arena.key(slot));
                    receipt.layout_invalidated = true;
                    if let Some(after_slot_ctx) = slot_fast_ctx {
                        defaults::changed_with_after(
                            arena,
                            layout,
                            slot,
                            context,
                            after_slot_ctx,
                            touched,
                            receipt,
                        );
                    } else {
                        defaults::changed(arena, layout, slot, context, touched, receipt);
                    }
                    for (orphan, before, context) in detached {
                        if matches!(arena.node_type(orphan), NodeType::Text | NodeType::Image) {
                            text_nodes.push(arena.key(orphan));
                        }
                        defaults::changed(arena, layout, orphan, context, touched, receipt);
                        inherited_after_move(
                            arena, layout, orphan, before, None, &written, touched, receipt,
                        );
                        if nested {
                            prose::restyle_outer_lists(arena, layout, orphan, touched);
                        }
                    }
                    // Pre-compute `slot`'s cascade once for all arriving children
                    // (reusing its parent's cached cascade in top-down mounts)
                    // so simple newly attached children derive their post-move
                    // `DefaultContext` and `InheritedStyle` in O(1) instead of
                    // re-walking `slot`'s ancestors per child (LLP 1214).
                    if slot_has_reparented {
                        cascade_cache.clear();
                    }
                    let parent_cascade = (!moved.is_empty()).then(|| {
                        let gp = arena.parent(slot).and_then(|p| cascade_cache.get(&p));
                        arena.parent_cascade_from_cached(slot, gp)
                    });
                    for (m, before, context, list_changed) in moved {
                        if arena.node_type(m) == NodeType::Image
                            || arena.node_type(m) == NodeType::Text
                                && (earlier_creations || !created.contains(&m))
                        {
                            text_nodes.push(arena.key(m));
                        }
                        let fast = parent_cascade
                            .as_ref()
                            .filter(|pc| arena.child_can_use_parent_cascade(m, pc));
                        if let Some(pc) = fast {
                            let after_ctx = arena.child_default_context_from_parent(m, pc);
                            defaults::changed_with_after(
                                arena, layout, m, context, after_ctx, touched, receipt,
                            );
                            let after_inh = arena.child_inherited_from_parent(m, pc);
                            let dir_written = arena.child_direction_written_from_parent(m, pc);
                            inherited_after_move(
                                arena,
                                layout,
                                m,
                                before,
                                Some((after_inh, dir_written)),
                                &written,
                                touched,
                                receipt,
                            );
                        } else {
                            defaults::changed(arena, layout, m, context, touched, receipt);
                            inherited_after_move(
                                arena, layout, m, before, None, &written, touched, receipt,
                            );
                        }
                        if list_changed {
                            prose::restyle_outer_lists(arena, layout, m, touched);
                        }
                    }
                    if let Some(pc) = parent_cascade {
                        cascade_cache.insert(slot, pc);
                    }
                }
                Op::AttachRoot { id } => {
                    let slot = live_slot(arena, op_index, *id)?;
                    if !arena.is_root(slot) {
                        arena.set_root(slot, true);
                        receipt.reparented.push(arena.key(slot));
                        // A root's engine style differs from a child's (a static
                        // root is positioned): re-derive it now that the node is one.
                        if let Some(node) = arena.taffy(slot) {
                            layout.restyle(arena, slot, node);
                        }
                        touched.push(arena.key(slot));
                        receipt.layout_invalidated = true;
                    }
                }
            }
        }
        Ok(())
    })();
    detach.flush(arena, layout, selectors, touched, receipt);
    applied?;
    for slot in unstyled {
        if let Some(node) = arena.is_live(slot).then(|| arena.taffy(slot)).flatten() {
            layout.restyle(arena, slot, node);
        }
    }

    if let Some((lang, direction)) = language {
        let changed = arena.document_language != lang;
        let turned = arena.document_style.direction != direction;
        if changed || turned {
            arena.document_language = lang.into();
            arena.document_style.direction = direction;
            arena.document_style.mask.set(crate::StyleId::Direction);
            let rows = StyleMask::of(crate::StyleId::Direction);
            let slots: Vec<_> = arena.iter_live().collect();
            for slot in slots {
                if turned
                    && arena
                        .inherited_source(slot, crate::StyleId::Direction)
                        .is_none()
                {
                    inherited_changed(arena, layout, slot, rows, touched, receipt);
                    touched.push(arena.key(slot));
                } else if changed
                    && matches!(arena.node_type(slot), NodeType::Text | NodeType::TextInput)
                {
                    invalidate_text(arena, layout, slot);
                    receipt.layout_invalidated = true;
                    touched.push(arena.key(slot));
                } else if turned {
                    use crate::{position_try::area::resolve, Direction};
                    let area = arena.style(slot).position_area;
                    if resolve(area, Direction::Ltr) != resolve(area, Direction::Rtl) {
                        touched.push(arena.key(slot));
                    }
                }
            }
        }
    }

    relative::resolve(arena, layout, touched, receipt);
    sync_text_nodes(arena, layout, text_nodes);

    Ok(())
}

/// Final lifecycle facts use the final tree and every phase's raw leavers.
pub(crate) fn finish_document(arena: &NodeArena, commit: DocumentCommit) -> CommitReceipt {
    let DocumentCommit {
        mut receipt,
        touched,
        created,
        leavers,
        ..
    } = commit;
    // A later op can destroy an exit's parent: then that op's root leaves
    // (and exits, if it declares one) and this node goes inside it.
    receipt
        .exits
        .retain(|exit| arena.resolve(exit.parent).is_some());
    // Compare whole keys: a slot freed and reallocated in one batch carries two generations.
    receipt.created.retain(|key| {
        arena
            .resolve(*key)
            .is_some_and(|slot| created.contains(&slot))
    });
    receipt.handoffs = crate::handoff::pair(arena, &receipt.created, leavers);
    // Publication needs sorted unique live keys, not a tree update for every op.
    // Generations discard touches from a node destroyed earlier in this batch:
    // only a slot's live key resolves, so a set of slots, read back in order,
    // is the sorted unique live keys, with no sort.
    let mut live = crate::sorted::SlotSet::default();
    for key in touched {
        if let Some(slot) = arena.resolve(key).filter(|slot| !created.contains(slot)) {
            live.insert(slot);
        }
    }
    let mut touched: Vec<NodeKey> = live.iter().map(|slot| arena.key(slot)).collect();
    // Receipts outlive this batch; do not retain scratch for duplicates or dead nodes.
    touched.shrink_to_fit();
    receipt.touched = touched;
    if receipt.display_changed.len() > 1 {
        let mut seen = IdSet::default();
        receipt
            .display_changed
            .retain(|key| arena.resolve(*key).is_some() && seen.insert(*key));
    } else {
        receipt
            .display_changed
            .retain(|key| arena.resolve(*key).is_some());
    }
    if !receipt.reparented.is_empty() {
        receipt.reparented.sort_unstable();
        receipt.reparented.dedup();
        receipt
            .reparented
            .retain(|key| arena.resolve(*key).is_some());
    }
    receipt
}

/// Inline runs and images are their paragraph's measurement, never layout
/// boxes (an image created with one sheds it there). A promoted run gets its
/// computed style; a paragraph moved into another releases its engine node.
/// Keys discard destroyed generations, including slots reused in this batch.
fn sync_text_nodes(arena: &mut NodeArena, layout: &mut dyn LayoutMirror, nodes: Vec<NodeKey>) {
    let mut parents = IdSet::default();
    for key in nodes {
        let Some(slot) = arena.resolve(key) else {
            continue;
        };
        if arena.in_paragraph(slot) {
            if let Some(node) = arena.taffy(slot) {
                arena.fit_scales.remove(&slot);
                layout.remove(node);
                arena.set_taffy(slot, None);
            }
        } else if arena.taffy(slot).is_none() {
            let node = layout.new_leaf(arena, slot, true);
            arena.set_taffy(slot, node);
            if node.is_some() {
                parents.extend(arena.parent(slot));
            }
        }
    }
    // Every new handle exists before any parent is linked. Sync each parent
    // once, so mounting a paragraph per list row remains linear in its rows.
    for parent in parents {
        sync_children(arena, layout, parent);
    }
}

/// The exit a destroyed subtree root plays, if any (LLP 1063). Not for a
/// node this batch created (nothing presented it), a root or inline run
/// (nowhere to stay), or a virtualized list's row the window scrolled away
/// ([`leaving_with`]).
fn exit(
    arena: &NodeArena,
    created: &IdSet<u32>,
    left: &IdMap<NodeKey, NodeKey>,
    slot: u32,
) -> Option<Exit> {
    if created.contains(&slot) {
        return None;
    }
    let parent = arena
        .parent(slot)
        .or_else(|| {
            left.get(&arena.key(slot))
                .and_then(|key| arena.resolve(*key))
        })
        .filter(|p| arena.is_live(*p))?;
    if created.contains(&parent) || arena.node_type(parent) == NodeType::Text {
        return None;
    }
    Some(Exit {
        key: arena.key(slot),
        parent: arena.key(parent),
        animations: leaving_with(arena, slot)?.clone(),
    })
}

/// The `-exact-exit-animation` `slot` plays as it leaves: its own row, unless it
/// is a virtualized list's row wrapper (it carries `listItemKey`). The window
/// destroys rows that scroll away as well as rows whose item left the data,
/// and empties the key of the latter alone; such a wrapper leaves as the
/// row, where the window placed it, with its one root's row.
fn leaving_with(arena: &NodeArena, slot: u32) -> Option<&exact_motion::Animations> {
    let own = match arena.props(slot).str(PropId::ListItemKey) {
        None => slot,
        Some("") => match arena.children(slot) {
            [root] => *root,
            _ => return None,
        },
        Some(_) => return None,
    };
    Some(&arena.style(own).rare.exit_animation).filter(|a| !a.0.is_empty())
}

/// Push the arena's child list for `parent` into the layout engine. A `Text`
/// parent's children are inline runs: they are measured with it, not laid out.
pub(crate) fn sync_children(arena: &mut NodeArena, layout: &mut dyn LayoutMirror, parent: u32) {
    let Some(node) = arena.taffy(parent) else {
        return;
    };
    let _entries = layout.sync_children(arena, parent, node);
    // Styles that read a box's children.
    arena.alert_children_changed(layout, parent, node);
    crate::segmented::children_changed(arena, layout, parent);
    crate::kernel::bar::children_changed(arena, layout, parent, node);
    #[cfg(test)]
    count(_entries, 0);
}

/// A run of `DestroyView`s detaches lazily. Each op records its parent once
/// and its subtree's engine nodes and `testId`s; [`Detach::flush`] — before
/// any other op reads the tree, and when the batch ends — prunes every
/// recorded parent in one pass and one engine update, then removes the
/// engine nodes with no sibling scans. Destroying N children of one parent
/// one op each costs O(N) this way, not O(N²).
#[derive(Default)]
struct Detach {
    parents: Vec<(u32, crate::arena::defaults::DefaultContext)>,
    seen: IdSet<u32>,
    selectors: Vec<(String, u32)>,
    nodes: Vec<taffy::NodeId>,
    /// Where each op's subtree starts in `nodes`: root first, then preorder.
    runs: Vec<usize>,
}

impl Detach {
    fn parent(&mut self, parent: u32, context: crate::arena::defaults::DefaultContext) {
        if self.seen.insert(parent) {
            self.parents.push((parent, context));
        }
    }

    fn begin(&mut self) {
        self.runs.push(self.nodes.len());
    }

    fn flush(
        &mut self,
        arena: &mut NodeArena,
        layout: &mut dyn LayoutMirror,
        selectors: &mut SelectorIndex,
        touched: &mut Vec<NodeKey>,
        receipt: &mut CommitReceipt,
    ) {
        if self.runs.is_empty() {
            return;
        }
        // A parent destroyed later in the run was freed with its list.
        for (parent, context) in self.parents.drain(..) {
            if arena.is_live(parent) {
                #[cfg(test)]
                count(arena.children(parent).len(), 0);
                arena.prune_children(parent);
                sync_children(arena, layout, parent);
                crate::kernel::cover_children_changed(arena, layout, parent, touched);
                defaults::changed(arena, layout, parent, context, touched, receipt);
            }
        }
        self.seen.clear();
        // Sorted once and taken a name at a time: inserting each name into a
        // sorted map moves its tail, N²/2 moves when the names descend.
        self.selectors.sort_unstable();
        let mut slots = IdSet::default();
        for run in self.selectors.chunk_by(|a, b| a.0 == b.0) {
            slots.clear();
            slots.extend(run.iter().map(|&(_, slot)| slot));
            selectors.remove_all(&run[0].0, &slots);
        }
        self.selectors.clear();
        // A later op can only have destroyed an ancestor of an earlier one's
        // root (a destroyed node's descendants go with it), and each subtree
        // lists its root first. Removing the ops' nodes in reverse therefore
        // removes every engine parent before its children: no removal scans
        // a sibling list.
        let mut end = self.nodes.len();
        for start in self.runs.drain(..).rev() {
            for &node in &self.nodes[start..end] {
                #[cfg(test)]
                count(0, layout.attached(node) as usize);
                layout.remove(node);
            }
            end = start;
        }
        self.nodes.clear();
    }
}

#[cfg(test)]
thread_local! {
    /// Child-list entries this thread's transactions scanned, pruned or
    /// handed to the engine, and engine nodes removed while still attached
    /// to a parent: the batching above, counted.
    pub(crate) static CHILD_WORK: std::cell::Cell<(usize, usize)> =
        const { std::cell::Cell::new((0, 0)) };
}

#[cfg(test)]
fn count(entries: usize, attached: usize) {
    CHILD_WORK.with(|w| {
        let (e, a) = w.get();
        w.set((e + entries, a + attached));
    });
}

/// An image's source changed: it may have become a system symbol or
/// stopped being one (`remeasure_symbol`).
fn source_changed(arena: &mut NodeArena, slot: u32, prop: PropId, receipt: &mut CommitReceipt) {
    if prop == PropId::ImageSource && arena.node_type(slot) == NodeType::Image {
        remeasure_symbol(arena, slot, receipt);
    }
}

/// A system symbol's font changed, its own or an inherited size or weight
pub(crate) fn symbol_font_changed(
    arena: &mut NodeArena,
    slot: u32,
    rows: StyleMask,
    receipt: &mut CommitReceipt,
) {
    if rows.intersects(StyleMask::TEXT) && crate::replaced::symbol_role(arena, slot).is_some() {
        remeasure_symbol(arena, slot, receipt);
    }
}

/// Measure an image's symbol again before the next layout
/// (`Kernel::measure_symbols`). The size measured for its old inputs stops
/// being the kernel's at once, so a report its host makes first (a picture's)
/// is its size.
fn remeasure_symbol(arena: &mut NodeArena, slot: u32, receipt: &mut CommitReceipt) {
    arena.measured_symbols.remove(slot);
    arena.symbols_owed.insert(slot);
    receipt.layout_invalidated = true;
}

fn invalidate_text(arena: &mut NodeArena, layout: &mut dyn LayoutMirror, slot: u32) {
    let owner = arena.measure_owner(slot);
    arena.revise_text(owner, true);
    arena.flags_mut(owner).insert(NodeFlags::TEXT_DIRTY);
    if let Some(node) = arena.taffy(owner) {
        layout.mark_dirty(node);
        if let Some(tree) = layout.tree() {
            tree.runs_changed(arena, owner, node);
        }
    }
}

/// A changed logical ancestry can change run-origin navigation/paint metadata
/// without changing metrics. Scratch is bounded by this subtree's live owners.
fn invalidate_text_sources(arena: &mut NodeArena, slot: u32) {
    if !arena.has_type(NodeType::Text) && !arena.has_type(NodeType::TextInput) {
        return;
    }
    if arena.children(slot).is_empty() {
        if matches!(arena.node_type(slot), NodeType::Text | NodeType::TextInput) {
            let owner = arena.measure_owner(slot);
            arena.revise_text(owner, false);
        }
        return;
    }
    let owners: SortedSet<u32> = arena
        .subtree(slot)
        .into_iter()
        .filter(|s| matches!(arena.node_type(*s), NodeType::Text | NodeType::TextInput))
        .map(|s| arena.measure_owner(s))
        .collect();
    for owner in owners {
        arena.revise_text(owner, false);
    }
}

fn inherited_after_move(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    before: InheritedStyle,
    precomputed: Option<(InheritedStyle, bool)>,
    written: &[u32],
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
) {
    // A formerly inline node may now expose its own paragraph. Its old local
    // revision did not track edits consumed by its former owner.
    if matches!(arena.node_type(slot), NodeType::Text | NodeType::TextInput) {
        invalidate_text(arena, layout, slot);
    }
    invalidate_text_sources(arena, slot);
    receipt.layout_invalidated |=
        crate::kernel::owner::moved(arena, layout, slot, touched, receipt);
    let (after, dir_written) = match precomputed {
        Some((after, dir_written)) => (after, dir_written),
        None => (
            arena.computed_inherited(slot),
            arena.natural_text
                && arena
                    .inherited_source(slot, crate::StyleId::Direction)
                    .is_some(),
        ),
    };
    let mut changed = before.changed_mask(&after);
    // Natural text turns on whether a `direction` is authored above, which a
    // move can change while every value stays (LLP 1060.000 D3).
    if arena.natural_text && written.contains(&slot) != dir_written {
        changed = changed.union(StyleMask::of(crate::StyleId::Direction));
    }
    if !changed.is_empty() {
        inherited_changed(arena, layout, slot, changed, touched, receipt);
        touched.push(arena.key(slot));
        propagate_inherited(arena, layout, slot, changed, touched, receipt);
    }
}

/// An `svg`'s `viewBox` is its natural aspect ratio (LLP 1055.000 D4): a
/// change restyles and re-measures the box.
fn view_box_changed(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    prop: PropId,
    receipt: &mut CommitReceipt,
) {
    if prop != PropId::ViewBox || arena.node_type(slot) != NodeType::Svg {
        return;
    }
    arena.flags_mut(slot).insert(NodeFlags::STYLE_DIRTY);
    if let Some(node) = arena.taffy(slot) {
        layout.restyle(arena, slot, node);
        layout.mark_dirty(node);
    }
    receipt.layout_invalidated = true;
}

pub(crate) fn style_changed(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    mask: StyleMask,
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
) {
    if mask.has(crate::StyleId::FontSize) {
        arena.relative.invalidate(slot);
    }
    if (mask.has(crate::StyleId::Appearance) || mask.has(crate::StyleId::ControlSize))
        && matches!(
            arena.node_type(slot),
            NodeType::TextInput | NodeType::Control
        )
    {
        control_env_changed(arena, layout, slot, touched, receipt);
        receipt.layout_invalidated = true;
    }
    if mask.intersects(StyleMask::LAYOUT)
        || crate::style::fixed::style_changed(arena, layout, slot, &mask)
    {
        arena.flags_mut(slot).insert(NodeFlags::STYLE_DIRTY);
        if let Some(node) = arena.taffy(slot) {
            layout.restyle(arena, slot, node);
        }
        // CSS `order` (feed F19) is the engine's child order in a flex or
        // grid container: an item's moves it, a container's `display`
        // decides whether its ordered children are reordered.
        if mask.has(crate::StyleId::Order) {
            if let Some(p) = arena.parent(slot) {
                sync_children(arena, layout, p);
            }
        }
        if mask.has(crate::StyleId::Display)
            && arena
                .children(slot)
                .iter()
                .any(|&c| arena.style(c).order != 0)
        {
            sync_children(arena, layout, slot);
        }
        // What a cover takes of the box's parent or covered box (`cover::style_changed`).
        crate::kernel::cover_style_changed(arena, layout, slot, &mask);
        // A bar's parent places it: one that becomes or stops being a bar restyles it,
        // and moves in an ordered parent's child list, where `order` moves no bar
        for parent in crate::kernel::bar::style_changed(arena, layout, slot, &mask)
            .into_iter()
            .flatten()
        {
            sync_children(arena, layout, parent);
        }
        receipt.layout_invalidated = true;
    }
    if arena.remeasures(slot, mask) {
        invalidate_text(arena, layout, slot);
        receipt.layout_invalidated = true;
    }
    symbol_font_changed(arena, slot, mask, receipt);
    if !mask.minus(StyleMask::LAYOUT).is_empty() {
        arena.mark_export_dirty(slot, NodeFlags::PAINT_DIRTY);
        text_style::paint_changed(arena, slot, mask);
    }
}

/// A control's computed starting style changed outside an authored commit.
pub(crate) fn control_env_changed(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
) {
    arena.relative.invalidate(slot);
    arena.flags_mut(slot).insert(NodeFlags::STYLE_DIRTY);
    arena.mark_export_dirty(slot, NodeFlags::PAINT_DIRTY);
    invalidate_text(arena, layout, slot);
    if let Some(node) = arena.taffy(slot) {
        layout.restyle(arena, slot, node);
        layout.mark_dirty(node);
    }
    touched.push(arena.key(slot));
    propagate_inherited(
        arena,
        layout,
        slot,
        crate::arena::control_text::stopped_rows(),
        touched,
        receipt,
    );
}

pub(crate) mod relative;

#[cfg(test)]
mod tests;
