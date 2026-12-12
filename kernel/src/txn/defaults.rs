//! Structural defaults can change with identical inherited ink.
use super::*;
use crate::arena::{alert::MacMenuPart, defaults::DefaultContext};
use crate::style::metrics::{self, Column};

pub(super) fn before_prop(
    arena: &NodeArena,
    slot: u32,
    prop: PropId,
) -> Vec<(u32, DefaultContext)> {
    match metrics::column() {
        Column::Mac => {
            return match prop {
                PropId::AccessibilityRole | PropId::Popover
                    if prop == PropId::Popover || arena.has_prop(PropId::Popover) =>
                {
                    std::iter::once(slot)
                        .chain(arena.children(slot).iter().copied())
                        .map(|s| (s, arena.default_context(s)))
                        .collect()
                }
                PropId::ButtonStyle
                | PropId::ContextPreview
                | PropId::SemanticTag
                | PropId::Type
                    if arena.has_prop(PropId::Popover) =>
                {
                    vec![(slot, arena.default_context(slot))]
                }
                _ => Vec::new(),
            };
        }
        Column::Neutral => {}
        _ => return Vec::new(),
    }
    match prop {
        PropId::SemanticTag => std::iter::once(slot)
            .chain(rows(arena, slot))
            .map(|s| (s, arena.default_context(s)))
            .collect(),
        PropId::NavigationKey => arena
            .children(slot)
            .iter()
            .copied()
            .filter(|s| arena.props(*s).str(PropId::SemanticTag) == Some("header"))
            .map(|s| (s, arena.default_context(s)))
            .collect(),
        PropId::AccessibilityRole
        | PropId::AccessibilityControls
        | PropId::AccessibilityOrientation
        | PropId::Type
        | PropId::ButtonStyle
        | PropId::Popover
        | PropId::DefaultSurface
        | PropId::AlertPart => {
            let mut before = vec![(slot, arena.default_context(slot))];
            if let Some(parent) = arena.parent(slot) {
                before.push((parent, arena.default_context(parent)));
                if arena.neutral_alert(parent) {
                    before.extend(
                        arena
                            .children(parent)
                            .iter()
                            .copied()
                            .map(|s| (s, arena.default_context(s))),
                    );
                }
            }
            if matches!(prop, PropId::AccessibilityRole | PropId::AlertPart) {
                before.extend(rows(arena, slot).map(|row| (row, arena.default_context(row))));
            }
            before
        }
        _ => Vec::new(),
    }
}

/// `slot`'s rows, whose defaults its tag, role or part decides: its
/// children, and an alert's rows in its part boxes too (arena/alert.rs)
fn rows(arena: &NodeArena, slot: u32) -> impl Iterator<Item = u32> + '_ {
    arena.children(slot).iter().flat_map(move |&child| {
        let parts = matches!(
            arena.props(child).str(PropId::AlertPart),
            Some("message" | "actions")
        );
        std::iter::once(child).chain(
            parts
                .then(|| arena.children(child))
                .into_iter()
                .flatten()
                .copied(),
        )
    })
}

pub(super) fn after_prop(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    before: Vec<(u32, DefaultContext)>,
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
) {
    for (slot, context) in before {
        changed(arena, layout, slot, context, touched, receipt);
    }
}

pub(super) fn changed(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    before: DefaultContext,
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
) {
    if arena.parent(slot).is_none() && !arena.is_root(slot) {
        crate::segmented::detached_keyed(arena, layout, slot);
    }
    let after = arena.default_context(slot);
    apply_changed(arena, layout, slot, before, after, touched, receipt);
}

pub(super) fn changed_with_after(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    before: DefaultContext,
    after: DefaultContext,
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
) {
    if arena.parent(slot).is_none() && !arena.is_root(slot) {
        crate::segmented::detached_keyed(arena, layout, slot);
    }
    apply_changed(arena, layout, slot, before, after, touched, receipt);
}

fn apply_changed(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    before: DefaultContext,
    after: DefaultContext,
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
) {
    // Whether a symbol image draws in its colour (LLP 1121 stage 9 B) can
    // change with the colour equal: its images are sent again.
    if before.ink_said != after.ink_said {
        for s in arena.subtree(slot) {
            let symbol = arena.node_type(s) == NodeType::Image
                && arena
                    .props(s)
                    .str(PropId::ImageSource)
                    .is_some_and(|v| v.starts_with("symbol:"));
            if symbol {
                arena.mark_export_dirty(s, NodeFlags::PAINT_DIRTY);
                touched.push(arena.key(s));
            }
        }
    }
    if before
        == (DefaultContext {
            ink_said: before.ink_said,
            ..after
        })
    {
        return;
    }
    let mut rows = StyleMask::EMPTY;
    if before.alert != after.alert {
        rows = rows.union(NodeArena::alert_rows());
    }
    if before.header != after.header {
        arena.refresh_style_sets(slot);
        rows = rows.union(NodeArena::header_rows());
    }
    if before.tab_bar != after.tab_bar {
        rows = rows.union(NodeArena::tab_bar_rows());
    }
    if before.segmented != after.segmented {
        rows = rows.union(NodeArena::segmented_rows());
    }
    if !rows.is_empty() {
        style_changed(arena, layout, slot, rows, touched, receipt);
        propagate_inherited(arena, layout, slot, rows, touched, receipt);
    }
    // A source can change a descendant's text style with equal values here.
    let said = before
        .said_style
        .minus(after.said_style)
        .union(after.said_style.minus(before.said_style));
    propagate_inherited(arena, layout, slot, said.minus(rows), touched, receipt);
    if before.native_tab != after.native_tab {
        control_env_changed(arena, layout, slot, touched, receipt);
        receipt.layout_invalidated = true;
    }
    if before.mac_menu != after.mac_menu {
        if matches!(
            before.mac_menu,
            Some(MacMenuPart::Button | MacMenuPart::Separator)
        ) || matches!(
            after.mac_menu,
            Some(MacMenuPart::Button | MacMenuPart::Separator)
        ) {
            restyle_menu_row(arena, layout, slot, touched, receipt);
        }
        if before.mac_menu == Some(MacMenuPart::Section)
            || after.mac_menu == Some(MacMenuPart::Section)
        {
            for child in arena.children(slot).to_vec() {
                if arena.mac_menu_row(child).is_some() {
                    restyle_menu_row(arena, layout, child, touched, receipt);
                }
            }
        }
    }
    // Retained buttons can lose/gain their edge with equal inherited text,
    // even when the enclosing surface has authored all its own style rows.
    for child in arena.subtree(slot) {
        arena.mark_export_dirty(child, NodeFlags::PAINT_DIRTY);
        touched.push(arena.key(child));
    }
}

fn restyle_menu_row(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
) {
    if let Some(node) = arena.taffy(slot) {
        layout.restyle(arena, slot, node);
    }
    arena.flags_mut(slot).insert(NodeFlags::STYLE_DIRTY);
    arena.mark_export_dirty(slot, NodeFlags::PAINT_DIRTY);
    touched.push(arena.key(slot));
    receipt.layout_invalidated = true;
}
