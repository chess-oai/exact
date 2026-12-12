//! Native field chrome is engine geometry, never authored rows. LLP 1104 D5; LLP 1208.000 D2.
use super::*;
use crate::{ControlFont, FieldChrome, FieldChromeRequest, FieldKind};

pub(super) fn shrink_map_if_sparse<K: Eq + std::hash::Hash, V>(map: &mut IdMap<K, V>) {
    if map.is_empty() {
        *map = IdMap::default();
    } else if map.capacity() > 2 * map.len().max(16) {
        map.shrink_to_fit();
    }
}

pub(super) fn shrink_set_if_sparse<K: Eq + std::hash::Hash>(set: &mut IdSet<K>) {
    if set.is_empty() {
        *set = IdSet::default();
    } else if set.capacity() > 2 * set.len().max(16) {
        set.shrink_to_fit();
    }
}

impl LayoutTree {
    pub(super) fn index_field(&mut self, arena: &NodeArena, slot: u32, node: NodeId) {
        if !arena.node_type(slot).is_measured_leaf() {
            return;
        }
        let native = arena.is_native_text_control(slot);
        use std::collections::hash_map::Entry;
        match self.field_chrome.entry(node) {
            Entry::Vacant(entry) if native => {
                entry.insert(None);
            }
            Entry::Occupied(entry) if !native && entry.get().is_none() => {
                entry.remove();
                shrink_map_if_sparse(&mut self.field_chrome);
            }
            _ => {}
        }
    }

    /// Local editor geometry from the engine that measured the field's chrome.
    /// Shared by ordinary, shell and retained-region publication (LLP 1104 D5).
    pub(crate) fn field_content_rect(
        &self,
        arena: &NodeArena,
        slot: u32,
        node: NodeId,
    ) -> Option<Frame> {
        self.field_content_rect_for(arena, slot, self.layout(node))
    }

    pub(crate) fn field_content_rect_for(
        &self,
        arena: &NodeArena,
        slot: u32,
        l: taffy::tree::Layout,
    ) -> Option<Frame> {
        if !arena.is_native_text_control(slot) {
            return None;
        }
        let inset = l.border + l.padding;
        Some(Frame {
            x: inset.left,
            y: inset.top,
            width: (l.size.width - inset.left - inset.right).max(0.0),
            height: (l.size.height - inset.top - inset.bottom).max(0.0),
        })
    }

    pub(super) fn prepare_fields(
        &mut self,
        root: NodeId,
        arena: &NodeArena,
        measurer: &mut dyn TextMeasurer,
        _node_for: &dyn Fn(u32) -> Option<NodeId>,
    ) -> Result<(), LayoutError> {
        #[cfg(test)]
        {
            self.probes.field_visits = 0;
        }
        self.provisional_chrome = false;
        if self.field_chrome.is_empty() && self.raw_leaves.is_empty() {
            #[cfg(any(debug_assertions, test))]
            self.shadow_check_fields(root, arena, _node_for);
            return Ok(());
        }
        let mut candidates: Vec<NodeId> =
            Vec::with_capacity(self.field_chrome.len() + self.raw_leaves.len());
        candidates.extend(self.field_chrome.keys().copied());
        if !self.raw_leaves.is_empty() {
            for &node in &self.raw_leaves {
                if !self.field_chrome.contains_key(&node) {
                    candidates.push(node);
                }
            }
        }
        let mut answers = Vec::new();
        for node in candidates {
            #[cfg(test)]
            {
                self.probes.field_visits += 1;
            }
            let Some(&slot) = self.slots.get(&node) else {
                continue;
            };
            let native = arena.is_native_text_control(slot);
            if !native {
                match self.field_chrome.get(&node) {
                    None => continue,
                    Some(None) => {
                        answers.push((node, slot, None));
                        continue;
                    }
                    Some(Some(_)) => {}
                }
            }
            let mut at = Some(node);
            let mut visible = true;
            let mut inside = false;
            while let Some(n) = at {
                visible &= self
                    .taffy
                    .style(n)
                    .is_ok_and(|s| s.display != taffy::Display::None);
                if n == root {
                    inside = true;
                    break;
                }
                at = self.taffy.parent(n);
            }
            if !inside || !visible {
                continue;
            }
            let chrome = if native {
                let text = arena.text_style(slot);
                let kind = FieldKind::from_props(arena.props(slot));
                let platform = arena.control_font(slot);
                let family = platform
                    .filter(|f| f.family_id == text.font_family)
                    .map_or_else(String::new, |f| f.family.clone());
                let control_size = if kind == FieldKind::Textarea {
                    crate::ControlSize::Medium
                } else {
                    arena.style(slot).control_size
                };
                let request = FieldChromeRequest {
                    kind,
                    control_size,
                    font: ControlFont {
                        family,
                        family_id: text.font_family,
                        size: text.font_size,
                        weight: text.font_weight,
                        style: text.font_style,
                    },
                    cell: arena.is_cell_field(slot),
                    labelled: (arena.props(slot).str(crate::PropId::Placeholder))
                        .is_some_and(|p| !p.is_empty()),
                };
                let chrome = measurer.field_chrome(&request);
                if !chrome.is_valid() {
                    return Err(LayoutError::InvalidFieldChrome(arena.local_id(slot)));
                }
                Some(chrome)
            } else {
                None
            };
            answers.push((node, slot, chrome));
        }
        // Validate all answers before changing any derived engine style.
        self.provisional_chrome = answers
            .iter()
            .any(|(_, _, c)| c.is_some_and(|c| c.provisional));
        let mut removed = false;
        for (node, slot, chrome) in answers {
            if chrome.is_none() && self.field_chrome.get(&node).is_some_and(Option::is_none) {
                self.field_chrome.remove(&node);
                removed = true;
                continue;
            }
            // Keep engine-only overrides, such as an auto-height measurement.
            // Only border insets and the field floor belong to this derivation.
            let authored = crate::style::taffy_style(arena, slot);
            let mut style = self.taffy.style(node).expect("field node").clone();
            style.border = authored.border;
            style.min_size.height = authored.min_size.height;
            if let Some(chrome) = chrome {
                let previous = self
                    .field_chrome
                    .entry(node)
                    .or_insert(None)
                    .replace(chrome);
                if previous.map(|mut c| {
                    c.provisional = false;
                    c
                }) != Some(crate::FieldChrome {
                    provisional: false,
                    ..chrome
                }) {
                    // A minimum-only change may leave the engine style equal.
                    // Drop its resolved floor and force a new measure probe.
                    self.field_minima.remove(&node);
                    self.mark_dirty(node);
                }
                add_chrome(&mut style, chrome);
                if chrome.minimum_height == 0.0
                    || crate::FieldKind::from_props(arena.props(slot)) == crate::FieldKind::Textarea
                {
                    self.field_minima.remove(&node);
                }
                if let Some(&minimum) = self.field_minima.get(&node) {
                    style.min_size.height = taffy::Dimension::length(minimum);
                }
                self.set_style(node, style);
            } else {
                self.field_chrome.remove(&node);
                self.field_minima.remove(&node);
                removed = true;
                self.set_style(node, style);
            }
        }
        if removed {
            shrink_map_if_sparse(&mut self.field_chrome);
            shrink_map_if_sparse(&mut self.field_minima);
        }
        #[cfg(any(debug_assertions, test))]
        self.shadow_check_fields(root, arena, _node_for);
        Ok(())
    }

    #[cfg(any(debug_assertions, test))]
    fn shadow_check_fields(
        &self,
        root: NodeId,
        arena: &NodeArena,
        node_for: &dyn Fn(u32) -> Option<NodeId>,
    ) {
        if self.slots.len() > 512 {
            return;
        }
        for (&node, &slot) in &self.slots {
            // Skip synthetic holder leaves whose slot maps to a different handle.
            if self.raw_leaves.is_empty() && node_for(slot) != Some(node) {
                continue;
            }
            let mut at = Some(node);
            let mut visible = true;
            let mut inside = false;
            while let Some(n) = at {
                visible &= self
                    .taffy
                    .style(n)
                    .is_ok_and(|s| s.display != taffy::Display::None);
                if n == root {
                    inside = true;
                    break;
                }
                at = self.taffy.parent(n);
            }
            if !inside || !visible {
                continue;
            }
            let native = arena.is_native_text_control(slot);
            if native {
                assert!(
                    self.field_chrome.get(&node).is_some_and(Option::is_some),
                    "visible native field {slot} missing chrome in field_chrome"
                );
            } else {
                assert!(
                    !self.field_chrome.get(&node).is_some_and(Option::is_some),
                    "non-native visible node {slot} retained stale field_chrome"
                );
            }
        }
    }

    /// Whether this layout used a stand-in chrome answer, including cache hits.
    pub fn provisional_chrome(&self) -> bool {
        self.provisional_chrome
    }

    /// A stand-in answer an earlier root's pass of this layout used stands.
    pub(crate) fn keep_provisional_chrome(&mut self, earlier: bool) {
        self.provisional_chrome |= earlier;
    }

    pub(super) fn settle_field_minima(&mut self, minima: IdMap<NodeId, f32>) -> bool {
        let mut changed = false;
        for (node, minimum) in minima {
            self.field_minima.insert(node, minimum);
            let mut style = self.taffy.style(node).expect("measured node").clone();
            let next = taffy::Dimension::length(minimum);
            if style.min_size.height != next {
                style.min_size.height = next;
                self.set_style(node, style);
                changed = true;
            }
        }
        changed
    }
}

/// A leaf's text, measured. A text control's is its host's control's own
/// where the host says so ([`TextMeasurer::field_text`], LLP 1115.001 D8);
/// every other paragraph, and a control's on a host that paints it, is the
/// paragraph engine's.
pub(super) fn text(
    arena: &NodeArena,
    slot: u32,
    measurer: &mut dyn TextMeasurer,
    stamp: Option<&crate::text::ParagraphStamp>,
    request: &TextMeasureRequest<'_>,
) -> TextMetrics {
    if arena.node_type(slot) == NodeType::TextInput {
        let props = arena.props(slot);
        let kind = FieldKind::from_props(props);
        // A content-sized field with no value measures its placeholder
        // (`text_runs`), which every host draws as plain text: a Markdown
        // field's is not Markdown source, and a placeholder is not the node's
        // paragraph for a region reader.
        if (arena.markup(slot) == crate::text::Markup::Markdown || arena.has_atoms(slot))
            && arena.style(slot).field_sizing == crate::FieldSizing::Content
            && crate::control::bound_field_value(props).is_empty()
        {
            let mut plain = request.clone();
            plain.paragraph.markup = crate::text::Markup::None;
            plain.atoms = crate::text::MarkupAtoms::default();
            return measurer
                .field_text(kind, None, &plain)
                .or_else(|| measurer.measure_reservation(&plain))
                .unwrap_or_else(|| measurer.measure(&plain));
        }
        if let Some(metrics) = measurer.field_text(kind, stamp, request) {
            return metrics;
        }
    }
    match stamp {
        Some(stamp) => measurer.measure_identified(stamp, request),
        None => measurer.measure(request),
    }
}

fn add_chrome(style: &mut taffy::Style, chrome: FieldChrome) {
    // Authored borders are absolute lengths. Chrome is kept in a separate
    // record, but is represented as additional border inset inside Taffy so
    // parents, flex/grid probes and constraints all see the full outer frame.
    for (edge, extra) in [
        (&mut style.border.top, chrome.top),
        (&mut style.border.right, chrome.right),
        (&mut style.border.bottom, chrome.bottom),
        (&mut style.border.left, chrome.left),
    ] {
        *edge = taffy::LengthPercentage::length(
            edge.resolve_or_zero(None, crate::style::resolve_calc) + extra,
        );
    }
}

/// Resolve the frame floor into the node's sizing box using this pass's
/// actual percentage bases. Returning it to the engine lets flex/grid use
/// the same floor on their next size probe, before any frame is published.
pub(super) fn minimum(
    arena: &NodeArena,
    slot: u32,
    inputs: LayoutInput,
    style: &taffy::Style,
    chrome: FieldChrome,
) -> Option<f32> {
    if chrome.minimum_height == 0.0
        || FieldKind::from_props(arena.props(slot)) == FieldKind::Textarea
    {
        return None;
    }
    let inset = style
        .padding
        .resolve_or_zero(inputs.parent_size.width, crate::style::resolve_calc)
        + style
            .border
            .resolve_or_zero(inputs.parent_size.width, crate::style::resolve_calc);
    let floor = if style.box_sizing == taffy::BoxSizing::ContentBox {
        (chrome.minimum_height - inset.top - inset.bottom).max(0.0)
    } else {
        chrome.minimum_height
    };
    let authored = crate::style::taffy_style(arena, slot)
        .min_size
        .height
        .maybe_resolve(inputs.parent_size.height, crate::style::resolve_calc)
        .unwrap_or(0.0);
    Some(authored.max(floor))
}
