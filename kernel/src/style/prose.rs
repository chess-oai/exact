//! The HTML user agent margins and list indentation for native layout
//! (HTML §15.3.3 and §15.3.7). Web hosts use the browser's sheet.

use super::sides::Pair;
use crate::arena::NodeArena;
use crate::layout::LayoutMirror;
use crate::{Direction, NodeKey, NodeType, PropId, StyleId};
use taffy::prelude::length;

pub(crate) fn is_list_tag(tag: &str) -> bool {
    matches!(tag, "ul" | "ol")
}

fn is_list(arena: &NodeArena, slot: u32) -> bool {
    arena
        .props(slot)
        .str(PropId::SemanticTag)
        .is_some_and(is_list_tag)
}

/// The lists that hold `from`, itself included, nearest first.
pub(crate) fn list_ancestors(
    arena: &NodeArena,
    from: Option<u32>,
) -> impl Iterator<Item = u32> + '_ {
    std::iter::successors(from, |&slot| arena.parent(slot)).filter(|&slot| is_list(arena, slot))
}

/// Derive again the engine style of each list in `slot`'s subtree with no
/// list above it there, after the subtree came into a list or left one:
/// [`apply`] gives a list its block margins by whether a list holds it, and
/// a box's style is otherwise derived only when its own rows change. A list
/// below another in the subtree is nested wherever the subtree stands.
pub(crate) fn restyle_outer_lists(
    arena: &NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    touched: &mut Vec<NodeKey>,
) {
    // In document order with no stack: every row a long list mounts comes here.
    let mut at = slot;
    loop {
        if !is_list(arena, at) {
            if let Some(&child) = arena.children(at).first() {
                at = child;
                continue;
            }
        } else if let (NodeType::View, Some(node)) = (arena.node_type(at), arena.taffy(at)) {
            layout.restyle(arena, at, node);
            touched.push(arena.key(at));
        }
        // The next box that is not below `at`, while one is left in the subtree
        loop {
            if at == slot {
                return;
            }
            let Some(parent) = arena.parent(at) else {
                return;
            };
            match arena.children(parent).get(arena.child_index(at) + 1) {
                Some(&sibling) => {
                    at = sibling;
                    break;
                }
                None => at = parent,
            }
        }
    }
}

/// Whether a node of this type and tag has margins or padding from [`apply`].
pub(crate) fn styled_tag(node_type: NodeType, tag: Option<&str>) -> bool {
    matches!(
        (node_type, tag),
        (
            NodeType::View,
            Some("ul" | "ol" | "dl" | "dd" | "blockquote")
        ) | (NodeType::Text, Some("p"))
    )
}

fn styled(arena: &NodeArena, slot: u32) -> bool {
    styled_tag(
        arena.node_type(slot),
        arena.props(slot).str(PropId::SemanticTag),
    )
}

pub(crate) fn apply(arena: &NodeArena, slot: u32, s: &mut taffy::style::Style) {
    if !styled(arena, slot) {
        return;
    }
    let tag = arena.props(slot).str(PropId::SemanticTag).unwrap();
    let style = arena.style(slot);
    let said = |id| style.mask.has(id) || style.written.has(id);
    let direction = arena.computed_source(slot, StyleId::Direction).direction;
    let rtl = direction == Direction::Rtl;
    let on = |pair| style.physical_rows(pair, direction);
    if tag == "dd" {
        let [left, right] = on(Pair::Margin);
        if rtl && !said(right) {
            s.margin.right = length(40.);
        } else if !rtl && !said(left) {
            s.margin.left = length(40.);
        }
        return;
    }
    if tag == "blockquote" {
        let [left, right] = on(Pair::Margin);
        if !said(left) {
            s.margin.left = length(40.);
        }
        if !said(right) {
            s.margin.right = length(40.);
        }
    }
    if is_list_tag(tag) {
        let [left, right] = on(Pair::Padding);
        if rtl && !said(right) {
            s.padding.right = length(40.);
        } else if !rtl && !said(left) {
            s.padding.left = length(40.);
        }
        if list_ancestors(arena, arena.parent(slot)).next().is_some() {
            return;
        }
    }
    let em = arena.computed_source(slot, StyleId::FontSize).font_size;
    if !said(StyleId::MarginTop) {
        s.margin.top = length(em);
    }
    if !said(StyleId::MarginBottom) {
        s.margin.bottom = length(em);
    }
}

impl<'a> crate::NodeRef<'a> {
    /// Outside markers in document order. A hidden item with a layout box
    /// still advances the counter. An item with no box as a list item has no
    /// marker and [advances no counter]: one whose `display` is written, and
    /// a popover its host does not show
    /// ([`crate::Kernel::set_shown_top_layer`]), closed or shown as the
    /// platform's own menu.
    ///
    /// [advances no counter]: https://drafts.csswg.org/css-lists-3/#counters-without-boxes
    pub fn list_markers(&self) -> Option<impl Iterator<Item = (Self, Option<String>)> + 'a> {
        use crate::ListMarkerType;
        let tag = self.props.str(PropId::SemanticTag)?;
        if !is_list_tag(tag) {
            return None;
        }
        let marker = if self.style.mask.has(StyleId::ListStyleType) {
            self.style.list_style_type
        } else if tag == "ol" {
            ListMarkerType::Decimal
        } else {
            match list_ancestors(self.arena, self.arena.parent(self.slot))
                .take(2)
                .count()
            {
                0 => ListMarkerType::Disc,
                1 => ListMarkerType::Circle,
                _ => ListMarkerType::Square,
            }
        };
        let mut ordinal = 0;
        Some(self.child_nodes().filter_map(move |item| {
            if item.props.str(PropId::SemanticTag) != Some("li") {
                return None;
            }
            let unshown_popover = item.props.str(PropId::Popover).is_some()
                && !item.arena.alert_state.shown.contains(item.slot);
            if item.style.mask.has(StyleId::Display) || unshown_popover {
                return Some((item, None));
            }
            ordinal += 1;
            let kind = if item.style.mask.has(StyleId::ListStyleType) {
                item.style.list_style_type
            } else {
                marker
            };
            let label = match kind {
                ListMarkerType::Decimal => format!("{ordinal}."),
                ListMarkerType::Disc => "•".into(),
                ListMarkerType::Circle => "◦".into(),
                ListMarkerType::Square => "▪".into(),
                ListMarkerType::None => return Some((item, None)),
            };
            Some((item, Some(label)))
        }))
    }
}
