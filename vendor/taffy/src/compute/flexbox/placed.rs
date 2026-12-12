//! EXACT PATCH 94 and 96: a flex container's flow kept, what changed placed again alone.
//!
//! No step of the flex algorithm before the absolute pass reads an absolutely positioned
//! child (CSS Flexbox §4.1: it does not participate in flex layout), so where only those
//! children changed since the container's final layout, its flow is as that layout left it.
//! What the layout would change is what its absolute pass writes, and the container's
//! scrollable overflow: the union of its flow's (each in-flow item's contribution, as
//! `calculate_flex_item` adds it, and a scroll container's end padding, as
//! `final_layout_pass` does) and the absolute pass's.
//!
//! Patch 96: in a single-line container of definite cross size, the line is that size (§9.4
//! step 8), so an item's cross size moves no other item. Where an item's cross size alone
//! changed, between lengths, and the item is a leaf that measures nothing (so its main size
//! does not read its cross size) and is neither stretched nor aligned by its baseline, its
//! main size and position stand; its new cross size and its cross position are what steps 7,
//! 11 and 14 give it, and a row's first baseline is its first item's.
//!
//! The caller checks the result against the general layout in debug
//! (`kernel/src/layout/replay.rs`).
use super::*;
use crate::tree::RoundTree;

/// Lay out `node`'s items that are `resized` and its absolutely positioned children, the rest of
/// its flow as its final layout `previous` (under `inputs`) left it; the container's new output.
/// None for a right-to-left container and a resized item that does not qualify.
pub(crate) fn place_children(
    tree: &mut (impl LayoutFlexboxContainer + RoundTree),
    node: NodeId,
    inputs: LayoutInput,
    previous: LayoutOutput,
    resized: &impl Fn(NodeId) -> bool,
) -> Option<LayoutOutput> {
    let style = tree.get_flexbox_container_style(node);
    if style.direction() == Direction::Rtl {
        return None;
    }
    let suppresses_baseline = style.contain().suppresses_baseline();
    // `container_sizes` is not given the container's own keyword bounds, which take a measure.
    let bounds = [style.min_size(), style.max_size()];
    if bounds.iter().any(|s| s.width.is_sizing_keyword() || s.height.is_sizing_keyword()) {
        return None;
    }
    // The sizes the flex algorithm lays it out at, which a relative item's insets resolve
    // against: an axis of automatic size is indefinite there, whatever size its layout took.
    // Both given, they are those, as the caller said, but for an absolute row's height (patch 44).
    let given = inputs.known_dimensions.width.is_some()
        && inputs.known_dimensions.height.is_some()
        && !(style.position().is_out_of_flow() && style.flex_direction().is_row());
    drop(style);
    let (known, definite, precomputed) = if given {
        (inputs.known_dimensions, inputs.known_dimensions_are_definite, None)
    } else {
        let sizes = container_sizes(tree, node, OwnKeywordBounds::NONE, inputs);
        let pre = PrecomputedContainer {
            padding: sizes.padding,
            border: sizes.border,
            padding_border_sum: sizes.padding.sum_axes() + sizes.border.sum_axes(),
            raw_min_size: sizes.raw_min_size,
            raw_max_size: sizes.raw_max_size,
        };
        (sizes.known, sizes.definite(&tree.get_flexbox_container_style(node), inputs), Some(pre))
    };
    let mut constants = compute_constants(
        tree,
        tree.get_flexbox_container_style(node),
        OwnKeywordBounds::NONE,
        precomputed,
        known,
        definite,
        inputs.parent_size,
        inputs.available_space,
        inputs.sizing_mode,
    );
    constants.container_size = previous.size;
    let mut baselines = previous.baselines;
    if tree.child_ids(node).any(resized) {
        baselines =
            resize(tree, node, inputs, &constants, resized)?.filter(|_| !suppresses_baseline).unwrap_or(baselines);
    }
    let client = constants.container_size
        - constants.border.sum_axes()
        - Size { width: constants.scrollbar_gutter.x, height: constants.scrollbar_gutter.y };
    let container = ScrollableOverflowContainer {
        parent_is_scroll_container: constants.is_scroll_container,
        parent_size: client,
        reversed: constants.scroll_origin_reversed(),
        padding: constants.padding,
        inflow: Default::default(),
    };
    let mut flow = Rect::ZERO;
    for order in 0..tree.child_count(node) {
        let child = tree.get_child_id(node, order);
        let style = tree.get_flexbox_child_style(child);
        // A hidden child as `compute_preliminary` lays it out.
        if style.box_generation_mode() == BoxGenerationMode::None {
            drop(style);
            tree.set_unrounded_layout(child, &Layout::with_order(order as u32));
            tree.perform_child_layout(
                child,
                Size::NONE,
                Size::NONE,
                Size::MAX_CONTENT,
                SizingMode::ContentSize,
                Line::FALSE,
            );
            continue;
        }
        if style.position().is_out_of_flow() {
            continue;
        }
        let (overflow, contain) = (style.overflow(), style.contain());
        let shift = match style.position() {
            Position::Relative => {
                let inset = style
                    .inset()
                    .zip_size(constants.node_inner_size, |p, s| p.maybe_resolve(s, |val, basis| tree.calc(val, basis)));
                resolve_relative_inset(inset, &constants)
            }
            _ => Size::ZERO,
        };
        drop(style);
        // An item's order is its index among all the children (`generate_anonymous_flex_items`).
        let mut l = tree.get_unrounded_layout(child);
        if l.order != order as u32 {
            l.order = order as u32;
            tree.set_unrounded_layout(child, &l);
        }
        let location = Point {
            x: l.location.x - constants.padding_box_inset.left,
            y: l.location.y - constants.padding_box_inset.top,
        };
        // Its margin box before its relative offset (patch 67), which a scroll container's end padding extends.
        let unoffset = Point { x: location.x - shift.width, y: location.y - shift.height };
        flow = flow.union(compute_scrollable_overflow_contribution(
            location,
            l.size,
            l.scrollable_overflow_rect.rect(),
            l.border,
            overflow,
            contain,
            &container,
            Some((unoffset, l.margin)),
        ));
    }
    if constants.is_scroll_container {
        flow =
            flow.union(Rect { left: 0.0, right: constants.padding.right, top: 0.0, bottom: constants.padding.bottom });
        tree.set_inflow_bounds(node, container.inflow.get());
    }
    let absolute = perform_absolute_layout_on_absolute_children(tree, node, &constants);
    let rect = finalize_scrollable_overflow(
        flow.union(absolute),
        client,
        constants.scroll_origin_reversed(),
        constants.is_scroll_container,
    );
    Some(LayoutOutput { scrollable_overflow_rect: rect, baselines, ..previous })
}

/// Lay out each in-flow item that is `resized` at its new cross size and position (patch 96), as
/// `compute_preliminary` would, reading what `generate_anonymous_flex_items` resolves of it.
/// None where one does not qualify; else the container's first baseline where the first item
/// moved it (a row's), and None where it stands.
fn resize(
    tree: &mut (impl LayoutFlexboxContainer + RoundTree),
    node: NodeId,
    inputs: LayoutInput,
    constants: &AlgoConstants,
    resized: &impl Fn(NodeId) -> bool,
) -> Option<Option<Baselines>> {
    let dir = constants.dir;
    // Both axes given and definite: the line is the container's (step 8), and each item's
    // known main size definite (`item_known_dimension_definiteness`).
    let known = inputs.known_dimensions;
    let definite = inputs.known_dimensions_are_definite;
    if constants.is_wrap || known.width.is_none() || known.height.is_none() || !definite.width || !definite.height {
        return None;
    }
    // Step 8's line, single and definite, and step 16's offset of it.
    let inset = constants.content_box_inset.cross_axis_sum(dir);
    let line_cross = constants
        .node_outer_size
        .cross(dir)
        .maybe_clamp(constants.min_size.cross(dir), constants.max_size.cross(dir))
        .maybe_sub(inset)
        .maybe_max(0.0)
        .unwrap_or(0.0);
    let free_line = f32_max(constants.container_size.cross(dir) - inset, 0.0) - line_cross;
    let align_content = apply_alignment_fallback(free_line, 1, constants.align_content);
    let line_offset = compute_alignment_offset(free_line, 1, constants.gap.cross(dir), align_content, false, true);
    let percent = if constants.known_main_size_is_definite {
        constants.node_inner_size
    } else {
        constants.node_inner_size.with_main(dir, None)
    };
    let start = constants.content_box_inset.cross_start(dir);
    // Each in-flow item, the first of which gives a row its baseline; none aligned by its
    // baseline. Every resized one qualifies before any is laid out, so that a None changes nothing.
    let mut items: smallvec::SmallVec<[_; 2]> = smallvec::SmallVec::new();
    let mut first = true;
    for order in 0..tree.child_count(node) {
        let child = tree.get_child_id(node, order);
        let style = tree.get_flexbox_child_style(child);
        if style.position().is_out_of_flow() || style.box_generation_mode() == BoxGenerationMode::None {
            continue;
        }
        let align = resolve_normal_alignment(style.align_self().unwrap_or(constants.align_items))
            .resolve_self_relative(style.direction(), constants.layout_direction, constants.is_column);
        if align.keyword == AlignItemsKeyword::Baseline {
            return None;
        }
        let is_first = core::mem::replace(&mut first, false);
        if !resized(child) {
            continue;
        }
        let old = tree.get_unrounded_layout(child);
        let pb_sum = (old.padding + old.border).sum_axes();
        let adjustment = if style.box_sizing() == BoxSizing::ContentBox { pb_sum } else { Size::ZERO };
        let cross_style = style.size().cross(dir);
        let bounds = [style.min_size().cross(dir), style.max_size().cross(dir)];
        let margin_is_auto = style.margin().map(LengthPercentageAuto::is_auto);
        if Ratio::of(&style, pb_sum).is_some()
            || style.is_compressible_replaced()
            || cross_style.is_auto()
            || cross_style.is_stretch()
            || cross_style.is_sizing_keyword()
            || bounds.iter().any(|b| !b.is_auto())
            || style.content_min_size() != Size::NONE
            || margin_is_auto.cross_start(dir)
            || margin_is_auto.cross_end(dir)
        {
            return None;
        }
        let given =
            style.size().maybe_resolve(percent, |val, basis| tree.calc(val, basis)).maybe_add(adjustment).cross(dir)?;
        let relative = if style.position() == Position::Relative {
            let inset = style
                .inset()
                .zip_size(constants.node_inner_size, |p, s| p.maybe_resolve(s, |val, basis| tree.calc(val, basis)));
            resolve_relative_inset(inset, constants).cross(dir)
        } else {
            0.0
        };
        let overflow_y = style.overflow().y;
        drop(style);
        // Step 7: a definite cross size, floored by padding and border; step 11: no stretch.
        items.push((child, is_first, align, given.max(pb_sum.cross(dir)), relative, overflow_y));
    }
    let mut baselines = None;
    for (child, is_first, align, cross, relative, overflow_y) in items {
        let old = tree.get_unrounded_layout(child);
        // Its margins, padding and border are as its last layout resolved them: its style
        // changed in its size alone, and the container's inner width stands.
        let margin = old.margin;
        let target = old.size.with_cross(dir, cross);
        // Step 14 (`align_flex_items_along_cross_axis`, left to right on one line), and
        // `calculate_flex_item`'s sums in its order.
        let free = line_cross - (cross + margin.cross_axis_sum(dir));
        let offset = match align.keyword {
            _ if align.is_safe() && free < 0.0 => 0.0,
            AlignItemsKeyword::End | AlignItemsKeyword::FlexEnd => free,
            AlignItemsKeyword::Center => free / 2.0,
            _ => 0.0,
        };
        let offset_cross = start + offset + line_offset + margin.cross_start(dir) + relative;
        let output = tree.compute_child_layout(
            child,
            LayoutInput {
                run_mode: RunMode::PerformLayout,
                sizing_mode: SizingMode::ContentSize,
                axis: RequestedAxis::Both,
                known_dimensions: target.map(Some),
                known_dimensions_are_definite: Size { width: true, height: true },
                parent_size: constants.node_inner_size,
                available_space: (constants.container_size - margin.sum_axes()).map(|s| s.max(0.0).into()),
                vertical_margins_are_collapsible: Line::FALSE,
            },
        );
        let location = if constants.is_row {
            if is_first {
                let inner = child_first_baseline(output.baselines.first, output.size.height, overflow_y)
                    .unwrap_or(output.size.height);
                baselines =
                    Some(Baselines::from_first(Some(start + offset + line_offset + margin.cross_start(dir) + inner)));
            }
            Point { x: old.location.x, y: offset_cross }
        } else {
            Point { x: offset_cross, y: old.location.y }
        };
        let layout = Layout {
            size: output.size,
            #[cfg(feature = "content_size")]
            scrollable_overflow_rect: output.scrollable_overflow_rect,
            location,
            ..old
        };
        tree.set_unrounded_layout(child, &layout);
    }
    Some(baselines)
}
