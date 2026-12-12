//! Each commit resolves the relative rows whose inputs changed (LLP 1069.000 D3).
//! A root font size the host set reaches the nodes that inherit it, and
//! affected rows receive their new pixels — parents before children, so an
//! `em` font size builds on its parent's resolved one, as CSS computes it.
//! A hairline row (LLP 1115.000
//! D10.3) is resolved with them, against the display's scale as the host
//! last set it. Hosts that snap borders resolve their used widths against
//! that scale before layout too, without changing the authored rows. A
//! `rem` inside a calculation or a grid track is no row of its own: it
//! resolves at layout against the environment's root font size, which a
//! change here writes, restyling the nodes that hold one.
//! Scalar viewport lengths resolve with these rows; a changed viewport basis
//! invalidates their owners through `Kernel::replace_env` before layout.
use super::*;
use crate::generated::StyleProps;
use crate::style::env::root_font_readers;
use crate::style::relative::{LengthSpec, Relative, MEDIUM};
use crate::StyleId;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

#[derive(Debug, Default, Clone)]
pub(crate) struct Slots {
    pub(crate) all: crate::sorted::SlotSet,
    /// Live slots whose style retains a viewport-relative `Translate` or `PressTranslate`.
    pub(crate) translates: crate::sorted::SlotSet,
    pending: IdSet<u32>,
    // A sparse queue avoids scanning arena-sized bitsets for a small edit.
    queue: Vec<u32>,
    /// Live nodes whose `Translate` or `PressTranslate` px changed outside a
    /// commit, paired with the rows that changed (LLP 1001 §1).
    pub(crate) restated: IdMap<NodeKey, StyleMask>,
    /// Live nodes whose non-translate style or look rows resolved to new px
    /// outside a commit (viewport, container, or bar-type change), drained by
    /// hosts that mirror resolved styles (`Kernel::take_restated_styles`).
    pub(crate) restated_styles: IdSet<NodeKey>,
}

/// Whether `relative` retains a viewport-relative `Translate` or `PressTranslate`.
pub(crate) fn retains_viewport_translate(relative: &Relative) -> bool {
    relative.iter_specs().any(|(_, spec)| {
        matches!(
            spec,
            LengthSpec::Translate(axes) if axes.iter().any(|a| a.reads_viewport())
        )
    })
}

impl Slots {
    pub(crate) fn update(&mut self, slot: u32, relative: &Relative, looks_relative: bool) {
        if relative.is_empty() && !looks_relative {
            return self.forget(slot, None);
        }
        self.all.insert(slot);
        self.invalidate(slot);
        if retains_viewport_translate(relative) {
            self.translates.insert(slot);
        } else {
            self.translates.remove(slot);
        }
    }

    pub(crate) fn forget(&mut self, slot: u32, key: Option<NodeKey>) {
        self.all.remove(slot);
        self.translates.remove(slot);
        self.pending.remove(&slot);
        if let Some(key) = key {
            self.restated.remove(&key);
            self.restated_styles.remove(&key);
        }
    }

    pub(crate) fn invalidate(&mut self, slot: u32) {
        if self.all.contains(slot) && self.pending.insert(slot) {
            self.queue.push(slot);
        }
    }

    pub(crate) fn record_restated(&mut self, key: NodeKey, rows: StyleMask, live_count: usize) {
        let allowed =
            StyleMask::of(StyleId::Translate).union(StyleMask::of(StyleId::PressTranslate));
        debug_assert!(!rows.is_empty() && rows.minus(allowed).is_empty());
        self.restated
            .entry(key)
            .and_modify(|m| *m = m.union(rows))
            .or_insert(rows);
        debug_assert!(
            self.restated.len() <= live_count,
            "restated map must stay bounded by live nodes"
        );
    }

    pub(crate) fn record_restated_style(&mut self, key: NodeKey, live_count: usize) {
        self.restated_styles.insert(key);
        debug_assert!(
            self.restated_styles.len() <= live_count,
            "restated_styles set must stay bounded by live nodes"
        );
    }

    fn invalidate_all(&mut self) {
        for slot in self.all.iter() {
            if self.pending.insert(slot) {
                self.queue.push(slot);
            }
        }
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static RESOLVED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static FONT_BASIS_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn before_prop(arena: &NodeArena, slot: u32) -> Option<(f32, f32)> {
    matches!(
        arena.node_type(slot),
        NodeType::Control | NodeType::TextInput
    )
    .then(|| {
        (
            font_basis(arena, slot),
            arena.computed_source(slot, StyleId::FontSize).font_size,
        )
    })
}

pub(super) fn after_prop(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    before: Option<(f32, f32)>,
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
) {
    let Some(prev) = before else {
        return;
    };
    let after = (
        font_basis(arena, slot),
        arena.computed_source(slot, StyleId::FontSize).font_size,
    );
    if prev != after {
        arena.relative.invalidate(slot);
        if !arena.style(slot).mask.has(StyleId::FontSize)
            || arena.control_size_overrides_implied_font(slot)
        {
            propagate_inherited(
                arena,
                layout,
                slot,
                StyleMask::of(StyleId::FontSize),
                touched,
                receipt,
            );
        }
    }
}

fn font_basis(arena: &NodeArena, slot: u32) -> f32 {
    #[cfg(test)]
    FONT_BASIS_LOOKUPS.with(|count| count.set(count.get() + 1));
    // A platform control's own type, or the bar's for a readout it hosts, is
    // the size an `em` font-size written on the node reads, not its parent's.
    // Neutral `-exact-control-size` sets a `rem` rule like the web's CSS
    // rather than a platform font boundary, so authored relative `font-size`
    // resolves against the parent while non-font `em` rows still read the
    // control's computed font size in `queued`.
    let platform_control = (!arena.neutral_sized_control(slot))
        .then(|| {
            arena
                .control_text_start(slot)
                .filter(|s| s.mask.has(StyleId::FontSize))
        })
        .flatten();
    platform_control
        .or_else(|| arena.bar_text_start(slot))
        .map_or_else(
            || {
                arena
                    .parent(slot)
                    .map_or(arena.document_style.font_size, |s| {
                        arena.computed_source(s, StyleId::FontSize).font_size
                    })
            },
            |s| s.font_size,
        )
}

pub(crate) fn resolve(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
) {
    host_facts(arena, layout, touched, receipt);
    queued(arena, layout, touched, receipt, false);
}

/// Resolves the queued rows between commits, after the host changes a block,
/// a bar item or the environment they read, and returns whether layout is
/// owed. The root font size, display scale and Bold Text the host set wait
/// for the next commit, whose receipt names the nodes they change.
pub(crate) fn resolve_queued(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    touched: &mut Vec<NodeKey>,
) -> bool {
    let mut receipt = CommitReceipt::default();
    queued(arena, layout, touched, &mut receipt, true);
    receipt.layout_invalidated
}

/// Applies the root font size, display scale and Bold Text the host set
/// since the last commit.
fn host_facts(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
) {
    if let Some(px) = arena.root_font_size_next.take() {
        if px != arena.document_style.font_size {
            arena.relative.invalidate_all();
            arena.document_style.font_size = px;
            arena.ios_text_styles = Default::default();
            arena.neutral_sized_styles = Default::default();
            if px == MEDIUM {
                arena.document_style.mask = arena
                    .document_style
                    .mask
                    .minus(StyleMask::of(StyleId::FontSize));
            } else {
                arena.document_style.mask.set(StyleId::FontSize);
            }
            let rows = StyleMask::of(StyleId::FontSize);
            let slots: Vec<u32> = arena.iter_live().collect();
            for slot in slots {
                // Top-layer and tab metrics use rem even when an authored local
                // font stops inheritance. Refresh their layout and host offers.
                if arena.neutral_tab_root(slot).is_some()
                    || arena.neutral_alert(slot)
                    || arena.neutral_content_popover(slot)
                    || arena.neutral_sized_control(slot)
                {
                    control_env_changed(arena, layout, slot, touched, receipt);
                    receipt.layout_invalidated = true;
                }
                let follows_root_size = arena.inherited_source(slot, StyleId::FontSize).is_none()
                    && !arena
                        .control_text_start(slot)
                        .is_some_and(|s| s.mask.has(StyleId::FontSize));
                let changed = if follows_root_size {
                    rows
                } else if crate::style::metrics::column() == crate::style::metrics::Column::Ios
                    && matches!(arena.node_type(slot), NodeType::Text | NodeType::TextInput)
                    && arena.text_style_source(slot, StyleId::LineHeight).is_some()
                {
                    // A fixed-size run can still inherit a text style's changing ratio.
                    StyleMask::of(StyleId::LineHeight)
                } else {
                    StyleMask::EMPTY
                };
                if !changed.is_empty() {
                    inherited_changed(arena, layout, slot, changed, touched, receipt);
                    touched.push(arena.key(slot));
                }
            }
            // A `rem` in a calculation or a grid track resolves under the
            // environment, by the handle it was given: a replayed layout
            // would keep what the handle resolved to before
            let mut env = arena.env().clone();
            env.root_font_size = px;
            arena.set_env(env);
            let readers: Vec<(u32, StyleMask)> = (arena.iter_live())
                .map(|slot| (slot, root_font_readers(arena.style(slot))))
                .filter(|(_, rows)| !rows.is_empty())
                .collect();
            if !readers.is_empty() {
                if let Some(tree) = layout.tree() {
                    tree.forget_memo();
                }
            }
            for (slot, rows) in readers {
                style_changed(arena, layout, slot, rows, touched, receipt);
                if let Some(node) = arena.taffy(slot) {
                    layout.mark_dirty(node);
                }
                touched.push(arena.key(slot));
                propagate_inherited(arena, layout, slot, rows, touched, receipt);
            }
        }
    }
    if let Some(scale) = arena.display_scale_next.take() {
        if arena.display_scale.unwrap_or(1.0) != scale {
            arena.relative.invalidate_all();
        }
        arena.display_scale = Some(scale);
        if arena.env().border_scale.is_some_and(|old| old != scale) {
            let mut env = arena.env().clone();
            env.border_scale = Some(scale);
            arena.set_env(env);
            let slots: Vec<_> = arena
                .iter_live()
                .filter(|&slot| {
                    arena
                        .effective_style(slot)
                        .border_widths()
                        .iter()
                        .any(|w| *w > 0.0)
                })
                .collect();
            let rows = StyleMask::of(StyleId::BorderWidthTop)
                .union(StyleMask::of(StyleId::BorderWidthRight))
                .union(StyleMask::of(StyleId::BorderWidthBottom))
                .union(StyleMask::of(StyleId::BorderWidthLeft));
            for slot in slots {
                style_changed(arena, layout, slot, rows, touched, receipt);
                touched.push(arena.key(slot));
            }
        }
    }
    // Bold Text (LLP 1115.000 D12.3): every text is measured and drawn again
    // at the weight it now means.
    if let Some(on) = arena
        .bold_text_next
        .take()
        .filter(|on| *on != arena.bold_text)
    {
        arena.bold_text = on;
        let rows = StyleMask::of(StyleId::FontWeight);
        let slots: Vec<u32> = arena.iter_live().collect();
        for slot in slots {
            inherited_changed(arena, layout, slot, rows, touched, receipt);
            touched.push(arena.key(slot));
        }
    }
}

fn queued(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    touched: &mut Vec<NodeKey>,
    receipt: &mut CommitReceipt,
    record_restated: bool,
) {
    if arena.relative.queue.is_empty() {
        return;
    }
    let device = crate::style::relative::device_pixel(arena.display_scale.unwrap_or(1.0));
    let depth = |arena: &NodeArena, mut slot: u32| {
        let mut depth = 0u32;
        while let Some(parent) = arena.parent(slot) {
            depth += 1;
            slot = parent;
        }
        depth
    };
    let mut slots = BinaryHeap::new();
    let root = arena.document_style.font_size;
    loop {
        // Resolving a font can invalidate more descendants. Order those
        // with the remaining work before resolving any child of theirs.
        while let Some(slot) = arena.relative.queue.pop() {
            if arena.relative.pending.contains(&slot) {
                slots.push(Reverse((depth(arena, slot), slot)));
            }
        }
        let Some(Reverse((_, slot))) = slots.pop() else {
            break;
        };
        if !arena.relative.pending.contains(&slot) {
            continue;
        }
        #[cfg(test)]
        RESOLVED.with(|count| count.set(count.get() + 1));
        let parent = font_basis(arena, slot);
        let mut next = StyleProps::clone(arena.style(slot));
        let mut changed = StyleMask::EMPTY;
        let relative: Vec<_> = next
            .relative
            .iter_specs()
            .map(|(id, spec)| (id, spec.clone()))
            .collect();
        // A container unit is a share of the box's query containers, the content roots it lies
        // in (LLP 1123 D16), which the arena's environment does not hold
        let looks_relative = arena
            .looks(slot)
            .iter()
            .any(|(_, p)| !p.relative.is_empty());
        let contained = relative.iter().any(|(_, spec)| spec.is_container())
            || (looks_relative
                && arena
                    .looks(slot)
                    .iter()
                    .any(|(_, p)| p.relative.iter_specs().any(|(_, spec)| spec.is_container())));
        let env = match contained {
            true => {
                let mut env = arena.env().clone();
                env.container = Some(crate::kernel::owner::container_at(arena, slot));
                std::borrow::Cow::Owned(env)
            }
            false => std::borrow::Cow::Borrowed(arena.env()),
        };
        // `font-size` first: an `em` elsewhere on the node is its font size.
        let mut font = arena.computed_source(slot, StyleId::FontSize).font_size;
        for (id, spec) in &relative {
            if *id != StyleId::FontSize {
                continue;
            }
            let px = spec.px(*id, root, parent, device, &env);
            if next.set_resolved(*id, px) {
                changed.set(*id);
            }
        }
        if next.mask.has(StyleId::FontSize) && !arena.control_size_overrides_implied_font(slot) {
            font = next.font_size;
        }
        let mut tr_env = None;
        for (id, spec) in relative {
            if id == StyleId::FontSize {
                continue;
            }
            let row_changed = match spec {
                LengthSpec::Translate(_) => {
                    let tenv = tr_env.get_or_insert_with(|| arena.translate_env());
                    debug_assert_eq!(tenv.root_font_size, root);
                    let v = spec.vec2(tenv).expect("Translate resolves to Vec2");
                    next.set_resolved_vec2(id, v)
                }
                LengthSpec::TranslateZ(z) => {
                    let tenv = tr_env.get_or_insert_with(|| arena.translate_env());
                    debug_assert_eq!(tenv.root_font_size, root);
                    next.set_resolved_translate_z(z.px(tenv))
                }
                _ => {
                    let px = spec.px(id, root, font, device, &env);
                    next.set_resolved(id, px)
                }
            };
            if row_changed {
                changed.set(id);
            }
        }
        if looks_relative {
            let mut next_looks = arena.looks(slot).to_vec();
            let mut looks_changed = false;
            for (_, look) in next_looks.iter_mut() {
                let specs: Vec<_> = look
                    .relative
                    .iter_specs()
                    .map(|(id, spec)| (id, spec.clone()))
                    .collect();
                for (id, spec) in specs {
                    let px = spec.px(id, root, font, device, &env);
                    if look.set_resolved(id, px) {
                        looks_changed = true;
                    }
                }
            }
            if looks_changed {
                arena.replace_resolved_looks(slot, next_looks);
                arena.mark_export_dirty(slot, NodeFlags::PAINT_DIRTY);
                let key = arena.key(slot);
                touched.push(key);
                if record_restated {
                    let live = arena.live_count();
                    arena.relative.record_restated_style(key, live);
                }
            }
        }
        if changed.is_empty() {
            arena.relative.pending.remove(&slot);
            continue;
        }
        let excluded = crate::flow::is_exclusion(arena, slot);
        let before = crate::kernel::owner::before_style(arena, slot, changed);
        arena.set_style(slot, next);
        arena.update_exclusion_count(slot, excluded);
        if record_restated {
            let translate_mask =
                StyleMask::of(StyleId::Translate).union(StyleMask::of(StyleId::PressTranslate));
            let translate_rows = changed.intersect(translate_mask);
            let (key, live) = (arena.key(slot), arena.live_count());
            if !translate_rows.is_empty() {
                arena.relative.record_restated(key, translate_rows, live);
            }
            if !changed.minus(translate_mask).is_empty() {
                arena.relative.record_restated_style(key, live);
            }
        }
        style_changed(arena, layout, slot, changed, touched, receipt);
        touched.push(arena.key(slot));
        let before_inherited = touched.len();
        propagate_inherited(arena, layout, slot, changed, touched, receipt);
        if record_restated && touched.len() > before_inherited {
            let live = arena.live_count();
            for &descendant in &touched[before_inherited..] {
                arena.relative.record_restated_style(descendant, live);
            }
        }
        crate::kernel::owner::after_style(arena, layout, slot, before, touched, receipt);
        arena.relative.pending.remove(&slot);
    }
}

#[cfg(test)]
mod prop_tests {
    use super::FONT_BASIS_LOOKUPS;
    use crate::{Kernel, NodeType, Op, PropId, PropValue};

    #[test]
    fn ordinary_view_prop_updates_do_not_look_up_inherited_fonts() {
        let mut kernel = Kernel::with_monospace();
        let mut ops = Vec::new();
        for id in 1..=16u32 {
            ops.push(Op::CreateView {
                id,
                node_type: NodeType::View,
            });
            if id > 1 {
                ops.push(Op::SetChildren {
                    id: id - 1,
                    children: vec![id],
                });
            }
        }
        ops.push(Op::AttachRoot { id: 1 });
        kernel.apply(0, 1, &ops).unwrap();

        FONT_BASIS_LOOKUPS.with(|count| count.set(0));
        let prop_ops: Vec<_> = (1..=16u32)
            .map(|id| Op::SetProp {
                id,
                prop: PropId::AccessibilityLabel,
                value: PropValue::Str(format!("view-{id}").into()),
            })
            .collect();
        kernel.apply(1, 2, &prop_ops).unwrap();
        assert_eq!(
            FONT_BASIS_LOOKUPS.with(|count| count.get()),
            0,
            "ordinary view prop changes must not resolve inherited fonts"
        );
    }
}
