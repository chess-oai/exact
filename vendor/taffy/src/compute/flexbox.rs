//! Computes the [flexbox](https://css-tricks.com/snippets/css/a-guide-to-flexbox/) layout algorithm on [`TaffyTree`](crate::TaffyTree) according to the [spec](https://www.w3.org/TR/css-flexbox-1/)
mod main_size;
mod cross_size;
#[cfg(feature = "content_size")]
mod placed;
#[cfg(feature = "content_size")]
pub(crate) use placed::place_children;
use main_size::*;
use cross_size::*;

use crate::compute::common::alignment::{child_first_baseline, compute_alignment_offset};
use crate::geometry::{Line, Point, Rect, Size};
use crate::style::{
    AlignContent, AlignContentKeyword, AlignItems, AlignItemsKeyword, AlignSelf, AlignmentSafety, AvailableSpace,
    CompactLength, Contain, FlexWrap, JustifyContent, LengthPercentageAuto, Overflow, Position,
};
use crate::style::{CoreStyle, FlexDirection, FlexboxContainerStyle, FlexboxItemStyle};
use crate::style_helpers::{TaffyMaxContent, TaffyMinContent};
use crate::tree::{
    Baselines, Layout, LayoutInput, LayoutOutput, RunMode, SizingMode, StaticAlignment, StaticPosition,
};
use crate::tree::{LayoutFlexboxContainer, LayoutPartialTreeExt, NodeId};
use crate::compute::common::absolute::AbsolutePass;
use crate::compute::ratio::{container_sizes_through_ratio, sizes_through_ratio, transfer_into_unsized, Ratio};
use crate::util::debug::debug_log;
use crate::util::sys::{f32_max, f32_min, floor, new_vec_with_capacity, Vec};
use crate::util::MaybeMath;
use crate::util::{MaybeResolve, ResolveOrZero};
use crate::{BoxGenerationMode, BoxSizing, Dimension, Direction, RequestedAxis};

use super::common::alignment::apply_alignment_fallback;
#[cfg(feature = "content_size")]
use super::common::scrollable_overflow::{
    compute_scrollable_overflow_contribution, finalize_scrollable_overflow, ScrollableOverflowContainer,
};
use super::common::sizing_keyword::{has_keyword_bounds, keyword_bounds, own_keyword_bounds, OwnKeywordBounds,
    measure_keyword_width, resolve_sizing_keyword, SizingKeywordResolution,
};

/// The intermediate results of a flexbox calculation for a single item
struct FlexItem {
    /// The identifier for the associated node
    node: NodeId,

    /// The order of the node relative to it's siblings
    order: u32,

    /// The base size of this item
    size: Size<Option<f32>>,
    /// The raw size style of this item. Used to detect and resolve sizing
    /// keywords (`min-content`, `max-content`, `fit-content`, `fit-content(...)`, and `stretch`)
    size_style: Size<Dimension>,
    /// EXACT PATCH 99: cached `flex-basis` style, box-sizing, replaced flag, and `min-width: auto`
    /// so `determine_flex_base_size`, `determine_hypothetical_cross_size`, and `determine_used_cross_size`
    /// avoid re-reading `child_style` on non-ratio items.
    flex_basis_style: Dimension,
    /// The minimum allowable size of this item
    min_size: Size<Option<f32>>,
    /// The maximum allowable size of this item
    max_size: Size<Option<f32>>,
    /// The aspect ratio of this item
    aspect_ratio: Option<f32>,
    /// EXACT PATCH 89: whether a minimum or maximum size is a content keyword.
    keyword_bounds: bool,
    box_sizing_is_content: bool,
    is_compressible_replaced: bool,
    min_width_is_auto: bool,
    /// The cross-alignment of this item
    align_self: AlignSelf,

    /// The overflow style of the item
    overflow: Point<Overflow>,
    /// The contain style of the item
    contain: Contain,
    /// The width of the scrollbars (if it has any)
    scrollbar_width: f32,
    /// The flex shrink style of the item
    flex_shrink: f32,
    /// The flex grow style of the item
    flex_grow: f32,
    /// Whether the computed flex base size is definite, including a size transferred through a ratio.
    flex_basis_is_definite: bool,
    /// Whether flex-basis (or the main size for auto) resolves without a content calculation.
    used_flex_basis_is_definite: bool,

    /// The minimum size of the item. This differs from min_size above because it also
    /// takes into account content based automatic minimum sizes
    resolved_minimum_main_size: f32,
    /// EXACT PATCH 92: the content probe of an automatic minimum no step has read yet.
    deferred_minimum: Option<DeferredMinimum>,

    /// The `position: relative` offset of this item, resolved to (width, height) in the
    /// container's coordinate space (zero for non-relative items)
    relative_inset: Size<f32>,
    /// The margin of this item
    margin: Rect<f32>,
    /// Whether each margin is an auto margin or not
    margin_is_auto: Rect<bool>,
    /// The padding of this item
    padding: Rect<f32>,
    /// The border of this item
    border: Rect<f32>,

    /// The default size of this item
    flex_basis: f32,
    /// The default size of this item, minus padding and border
    inner_flex_basis: f32,
    /// The amount by which this item has deviated from its target size
    violation: f32,
    /// Is the size of this item locked
    frozen: bool,

    /// The proposed inner size of this item
    hypothetical_inner_size: Size<f32>,
    /// The proposed outer size of this item
    hypothetical_outer_size: Size<f32>,
    /// The size that this item wants to be
    target_size: Size<f32>,
    /// The size that this item wants to be, plus any padding and border
    outer_target_size: Size<f32>,
    /// Whether stretching changed the cross size at browser layout-unit precision
    cross_size_was_stretched: bool,

    /// The position of the bottom edge of this item
    baseline: f32,

    /// A temporary value for the main offset
    ///
    /// Offset is the relative position from the item's natural flow position based on
    /// relative position values, alignment, and justification. Does not include margin/padding/border.
    offset_main: f32,
    /// A temporary value for the cross offset
    ///
    /// Offset is the relative position from the item's natural flow position based on
    /// relative position values, alignment, and justification. Does not include margin/padding/border.
    offset_cross: f32,
}

impl FlexItem {
    /// The size that the item's size styles exclude: padding + border for `box-sizing: content-box`, otherwise zero
    #[inline(always)]
    fn box_sizing_adjustment(&self) -> Size<f32> {
        if self.box_sizing_is_content { (self.padding + self.border).sum_axes() } else { Size::ZERO }
    }

    /// Returns true if the item is a <https://www.w3.org/TR/css-overflow-3/#scroll-container>
    fn is_scroll_container(&self) -> bool {
        self.overflow.x.is_scroll_container() | self.overflow.y.is_scroll_container()
    }

    /// Whether the used cross size of the item is the cross size of its flex line: it has a cross size of
    /// `stretch`, or of `auto` with `align-self: stretch`, and neither of its cross-axis margins is `auto`.
    #[inline(always)]
    fn is_stretched(&self, dir: FlexDirection) -> bool {
        let cross_size = self.size_style.cross(dir);
        !self.margin_is_auto.cross_start(dir)
            && !self.margin_is_auto.cross_end(dir)
            && (cross_size.is_stretch() || (self.align_self == AlignSelf::STRETCH && cross_size.is_auto()))
    }

    /// Returns true if the item participates in baseline alignment: it has `align-self: baseline`
    /// and neither of its cross-axis margins are `auto`.
    /// See <https://www.w3.org/TR/css-flexbox-1/#baseline-participation>
    fn participates_in_baseline_alignment(&self, dir: FlexDirection) -> bool {
        self.align_self == AlignSelf::BASELINE
            && !self.margin_is_auto.cross_start(dir)
            && !self.margin_is_auto.cross_end(dir)
    }
}

/// EXACT PATCH 91: a container's lines, its first kept inline: most hold one.
type FlexLines<'a> = smallvec::SmallVec<[FlexLine<'a>; 1]>;

/// A line of [`FlexItem`] used for intermediate computation
struct FlexLine<'a> {
    /// The slice of items to iterate over during computation of this line
    items: &'a mut [FlexItem],
    /// The dimensions of the cross-axis
    cross_size: f32,
    /// The relative offset of the cross-axis
    offset_cross: f32,
}

/// Values that can be cached during the flexbox algorithm
struct AlgoConstants {
    /// The direction of the current segment being laid out
    dir: FlexDirection,
    /// The layout direction of the current segment being laid out
    layout_direction: Direction,
    /// Is this segment a row
    is_row: bool,
    /// Is this segment a column
    is_column: bool,
    /// Is wrapping enabled (in either direction)
    is_wrap: bool,
    /// Is the wrap direction inverted
    is_wrap_reverse: bool,
    /// Are items balanced across lines (`flex-wrap: balance`)?
    #[cfg(feature = "flexbox_balance")]
    is_balance: bool,
    /// The requested minimum number of lines (`flex-line-count`). `Some` for every
    /// multi-line container, `None` for `nowrap`.
    #[cfg(feature = "flexbox_balance")]
    line_count: Option<u16>,

    /// The item's min_size style
    min_size: Size<Option<f32>>,
    /// The item's max_size style
    max_size: Size<Option<f32>>,
    /// The border of this section
    border: Rect<f32>,
    /// The space between the content box and the border box.
    /// This consists of padding + border + scrollbar_gutter.
    content_box_inset: Rect<f32>,
    /// The border and scrollbar gutters surrounding the padding box.
    padding_box_inset: Rect<f32>,
    /// The resolved padding used for scrollable overflow contributions.
    #[cfg(feature = "content_size")]
    padding: Rect<f32>,
    /// The size reserved for scrollbar gutters in each axis
    scrollbar_gutter: Point<f32>,
    /// Whether the node being laid out is a scroll container
    #[cfg(feature = "content_size")]
    is_scroll_container: bool,
    /// The gap of this section
    gap: Size<f32>,
    /// The align_items property of this node
    align_items: AlignItems,
    /// The align_content property of this node
    align_content: AlignContent,
    /// The justify_content property of this node
    justify_content: JustifyContent,

    /// The border-box size of the node being laid out (if known)
    node_outer_size: Size<Option<f32>>,
    /// The content-box size of the node being laid out (if known)
    node_inner_size: Size<Option<f32>>,
    /// Whether the known main size of the node (if any) is definite. This is `false` when a parent
    /// imposes a main size on this node that is derived from the node's own content, in which case
    /// it is indefinite for the purposes of resolving percentage sizes of items and collecting items
    /// into flex lines. See <https://www.w3.org/TR/css-flexbox-1/#definite-sizes>.
    known_main_size_is_definite: bool,
    /// Whether the node has a known main size which is definite (as of the start of layout,
    /// before the main size is determined from the node's contents)
    has_definite_main_size: bool,
    /// Whether the node has a known cross size which is definite
    has_definite_cross_size: bool,
    /// Whether the cross-axis space that non-stretched items are fit-content sized into is
    /// definite (either the node's cross size is definite, or the cross-axis available space is).
    /// A size resolved by fit-content sizing against definite available space is itself definite
    /// (see <https://www.w3.org/TR/css-sizing-3/#definite>).
    cross_axis_available_space_is_definite: bool,

    /// The size of the virtual container containing the flex items.
    container_size: Size<f32>,
    /// The size of the internal container
    inner_container_size: Size<f32>,
}

impl AlgoConstants {
    /// When a multi-line container requests a minimum number of lines (`flex-line-count`),
    /// definite cross-axis available space for measuring items is divided between the requested
    /// number of lines (after subtracting the cross-axis gaps between them).
    /// See <https://github.com/w3c/csswg-drafts/issues/13414>
    #[inline]
    fn divided_cross_space(&self, cross_available_space: f32) -> f32 {
        #[cfg(feature = "flexbox_balance")]
        if let Some(line_count) = self.line_count {
            if line_count > 1 {
                let line_count = line_count as f32;
                return (cross_available_space - (line_count - 1.0) * self.gap.cross(self.dir)) / line_count;
            }
        }
        cross_available_space
    }
    /// Map main/cross reversal to physical axes, including RTL inline progression.
    #[cfg(feature = "content_size")]
    fn scroll_origin_reversed(&self) -> Point<bool> {
        let main = self.dir.is_reverse();
        let cross = self.is_wrap_reverse;
        let (x, y) = if self.is_column { (cross, main) } else { (main, cross) };
        Point { x: x ^ self.layout_direction.is_rtl(), y }
    }
}
/// Computes the layout of a box according to the flexbox algorithm
pub fn compute_flexbox_layout(
    tree: &mut impl LayoutFlexboxContainer,
    node: NodeId,
    inputs: LayoutInput,
) -> LayoutOutput {
    let run_mode = inputs.run_mode;
    let own = own_keyword_bounds(tree, node, inputs);
    let sizes = container_sizes(tree, node, own, inputs);
    let ContainerSizes { padding, border, min_size, max_size, known: styled_based_known_dimensions, .. } = sizes;
    let padding_border_sum = padding.sum_axes() + border.sum_axes();
    let style = tree.get_flexbox_container_style(node);
    let contain = style.contain();

    // Short-circuit layout if the container's size is fully determined by the container's size and the run mode
    // is ComputeSize (and thus the container's size is all that we're interested in)
    if run_mode == RunMode::ComputeSize {
        if let Size { width: Some(width), height: Some(height) } = styled_based_known_dimensions {
            return LayoutOutput::from_outer_size(Size { width, height });
        }

        // We can also short-circuit if the width is known and only the width has been requested.
        if inputs.axis == RequestedAxis::Horizontal {
            if let Some(width) = styled_based_known_dimensions.width {
                return LayoutOutput::from_outer_size(Size { width, height: 0.0 });
            }
        }
    }

    debug_log!("FLEX:", dbg:style.flex_direction());

    let known_dimensions_are_definite = sizes.definite(&style, inputs);
    // EXACT PATCH 84, 93: a single-line container asked only for its width under a min-content or max-content
    // constraint takes it from its items' contributions.
    let intrinsic_width = run_mode == RunMode::ComputeSize
        && inputs.axis == RequestedAxis::Horizontal
        && matches!(inputs.available_space.width, AvailableSpace::MinContent | AvailableSpace::MaxContent)
        && style.flex_wrap() == FlexWrap::NoWrap
        && style.aspect_ratio().is_none()
        && !style.is_compressible_replaced()
        && style.overflow().x == Overflow::Visible
        && style.overflow().y == Overflow::Visible
        && contain == Contain::NONE;
    let is_column = style.flex_direction().is_column();
    drop(style);
    if intrinsic_width {
        let content = if is_column {
            // Items grow or shrink in a column whose height is known or bounded.
            let flexes =
                styled_based_known_dimensions.height.is_some() || min_size.height.is_some() || max_size.height.is_some();
            intrinsic_column_width(tree, node, inputs.available_space.width, flexes)
        } else if styled_based_known_dimensions.height.is_none() {
            let height = inputs.available_space.height.maybe_sub(padding_border_sum.height).maybe_max(0.0);
            intrinsic_row_width(tree, node, Size { width: inputs.available_space.width, height })
        } else {
            None
        };
        if let Some(content) = content {
            let width = (content + padding.horizontal_axis_sum() + border.horizontal_axis_sum())
                .maybe_clamp(min_size.width, max_size.width)
                .max(padding_border_sum.width);
            return LayoutOutput::from_outer_size(Size { width, height: 0.0 });
        }
    }

    let precomputed = own.is_none().then_some(PrecomputedContainer {
        padding,
        border,
        padding_border_sum,
        raw_min_size: sizes.raw_min_size,
        raw_max_size: sizes.raw_max_size,
    });
    let mut output = compute_preliminary(
        tree,
        node,
        LayoutInput { known_dimensions: styled_based_known_dimensions, known_dimensions_are_definite, ..inputs },
        precomputed,
    );

    // Layout containment suppresses the box's baseline for baseline-alignment purposes
    if contain.suppresses_baseline() {
        output.baselines = Baselines::NONE;
    }

    output
}

/// A flex container's resolved padding, border and bounds, and the known dimensions it is laid out
/// at.
#[derive(Clone, Copy)]
struct ContainerSizes {
    padding: Rect<f32>,
    border: Rect<f32>,
    min_size: Size<Option<f32>>,
    max_size: Size<Option<f32>>,
    raw_min_size: Size<Option<f32>>,
    raw_max_size: Size<Option<f32>>,
    known: Size<Option<f32>>,
    /// The height its style gives, and that clamped by its bounds (none under `ContentSize`).
    style_height: Option<f32>,
    clamped_height: Option<f32>,
}

/// EXACT PATCH 99: container padding, border, and raw bounds already resolved in
/// `compute_flexbox_layout`, reused by `compute_constants` when `own_keyword_bounds` is empty.
#[derive(Clone, Copy)]
struct PrecomputedContainer {
    padding: Rect<f32>,
    border: Rect<f32>,
    padding_border_sum: Size<f32>,
    raw_min_size: Size<Option<f32>>,
    raw_max_size: Size<Option<f32>>,
}

impl ContainerSizes {
    /// Which of `known` are definite, for the container `style` laid out under `inputs`.
    #[inline(always)]
    fn definite(&self, style: &impl FlexboxContainerStyle, inputs: LayoutInput) -> Size<bool> {
        // Parent flags apply only to supplied dimensions. Resolved preferred sizes are definite.
        let mut definite = inputs
            .known_dimensions_are_definite
            .zip_map(inputs.known_dimensions, |is_definite, known_dimension| is_definite || known_dimension.is_none());
        // EXACT PATCH 44: height bounds and an absolute row's measured, capped
        // auto height supply a used cross size, not a definite flex basis input.
        // Authored sizes, ratios and opposing insets still supply definite heights.
        let measured_absolute_height = style.position().is_out_of_flow()
            && self.style_height.is_none()
            && style.aspect_ratio().is_none()
            && self.max_size.height.is_some()
            && (style.inset().top.is_auto() || style.inset().bottom.is_auto());
        if style.flex_direction().is_row()
            && (measured_absolute_height || (inputs.known_dimensions.height.is_none() && self.clamped_height.is_none()))
        {
            definite.height = false;
        }
        definite
    }
}

/// The sizes `compute_flexbox_layout` lays `node` out at under `inputs` (`compute_preliminary`'s
/// known dimensions), and its own bounds: `own` and those its style gives.
#[inline(always)]
fn container_sizes(
    tree: &mut impl LayoutFlexboxContainer,
    node: NodeId,
    own: OwnKeywordBounds,
    inputs: LayoutInput,
) -> ContainerSizes {
    let LayoutInput { known_dimensions, parent_size, .. } = inputs;
    let style = tree.get_flexbox_container_style(node);
    let padding = style.padding().resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
    let border = style.border().resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
    let padding_border_sum = padding.sum_axes() + border.sum_axes();
    let box_sizing_adjustment =
        if style.box_sizing() == BoxSizing::ContentBox { padding_border_sum } else { Size::ZERO };

    // EXACT PATCH 12: the container's own size styles through the ratio (`compute::ratio`).
    let raw_min_size = crate::compute::content_min(
        own.min(style.min_size().maybe_resolve(parent_size, |val, basis| tree.calc(val, basis)).maybe_add(box_sizing_adjustment)),
        &style,
        padding_border_sum,
    );
    let raw_max_size =
        own.max(style.max_size().maybe_resolve(parent_size, |val, basis| tree.calc(val, basis)).maybe_add(box_sizing_adjustment));
    let (style_size, min_size, mut max_size) = sizes_through_ratio(
        &style,
        padding_border_sum,
        style.size().maybe_resolve(parent_size, |val, basis| tree.calc(val, basis)).maybe_add(box_sizing_adjustment),
        raw_min_size,
        raw_max_size,
    );
    // EXACT PATCH 57: with a supplied height, transferred bounds must not short-circuit the inline content probe.
    if inputs.sizing_mode == SizingMode::ContentSize && !style.is_compressible_replaced() && known_dimensions.height.is_some() {
        max_size.width = raw_max_size.width;
    }
    let clamped_style_size = if inputs.sizing_mode == SizingMode::InherentSize {
        style_size.maybe_clamp(min_size, max_size)
    } else {
        Size::NONE
    };

    // EXACT PATCH 43: height bounds must not size an unresolved intrinsic width.
    // Width bounds still size height, including in a flex column's content probe.
    // A block parent's intrinsic width probe uses InherentSize for its child.
    let mut min_max_definite_size = min_size.zip_map(max_size, |min, max| match (min, max) {
        (Some(min), Some(max)) if max <= min => Some(min),
        _ => None,
    });
    if known_dimensions.or(clamped_style_size).or(min_max_definite_size).width.is_none()
        && (inputs.sizing_mode == SizingMode::ContentSize || !inputs.available_space.width.is_definite())
    {
        min_max_definite_size.height = None;
    }

    // The size of the container should be floored by the padding and border
    let known = known_dimensions.or(min_max_definite_size.or(clamped_style_size).maybe_max(padding_border_sum));
    ContainerSizes {
        padding,
        border,
        min_size,
        max_size,
        raw_min_size,
        raw_max_size,
        known,
        style_height: style_size.height,
        clamped_height: clamped_style_size.height,
    }
}

/// EXACT PATCH 84: the min-content or max-content width (`available`) of single-line column `node` is the
/// largest min-content or max-content contribution of its in-flow items (CSS Flexbox §9.9.2), each measured once
/// with no height. The flex algorithm measures an item's width at the height it flexes to, so this answers None,
/// for that algorithm, where that height could change the width: an item with a ratio, replaced content or a
/// keyword width; a height from a flex basis or a bound, or that is neither `auto` nor a length; an item that
/// grows, or has children, in a column whose height `flexes`; and an item with children that wraps its lines, or
/// is a grid, whose columns can depend on its height (CSS Grid §11.1, step 3). Otherwise a measure function is
/// taken to give a childless item the same width at the height the flex algorithm gives it as with none.
fn intrinsic_column_width(
    tree: &mut impl LayoutFlexboxContainer,
    node: NodeId,
    available: AvailableSpace,
    flexes: bool,
) -> Option<f32> {
    for index in 0..tree.child_count(node) {
        let child = tree.get_child_id(node, index);
        let leaf = tree.child_count(child) == 0;
        let wraps = !leaf && tree.get_flexbox_container_style(child).flex_wrap() != FlexWrap::NoWrap;
        let style = tree.get_flexbox_child_style(child);
        if style.position().is_out_of_flow() || style.box_generation_mode() == BoxGenerationMode::None {
            continue;
        }
        let (size, min, max) = (style.size(), style.min_size(), style.max_size());
        if style.aspect_ratio().is_some()
            || style.is_compressible_replaced()
            || [size.width, min.width, max.width].iter().any(|width| width.is_sizing_keyword())
            || !style.flex_basis().is_auto()
            || !size.height.is_auto() && size.height.tag() != CompactLength::LENGTH_TAG
            || !min.height.is_auto()
            || !max.height.is_auto()
            || flexes && (!leaf || style.flex_grow() > 0.0)
            || !leaf && (wraps || style.is_grid())
        {
            return None;
        }
    }
    let mut width: f32 = 0.0;
    for index in 0..tree.child_count(node) {
        let child = tree.get_child_id(node, index);
        let style = tree.get_flexbox_child_style(child);
        if style.position().is_out_of_flow() || style.box_generation_mode() == BoxGenerationMode::None {
            continue;
        }
        let margin = style.margin().resolve_or_zero(None, |val, basis| tree.calc(val, basis)).horizontal_axis_sum();
        let padding_border = (style.padding().resolve_or_zero(None, |val, basis| tree.calc(val, basis))
            + style.border().resolve_or_zero(None, |val, basis| tree.calc(val, basis)))
        .horizontal_axis_sum();
        drop(style);
        // No height constraint: under a min-content one, a nested wrapping column would break after every item.
        let measured = tree.measure_child_size(
            child,
            Size::NONE,
            Size::NONE,
            Size { width: available, height: AvailableSpace::MaxContent },
            SizingMode::InherentSize,
            crate::AbsoluteAxis::Horizontal,
            Line::FALSE,
        );
        width = f32_max(width, f32_max(measured, padding_border) + margin);
    }
    Some(width)
}

/// Compute a preliminary size for an item
fn compute_preliminary(
    tree: &mut impl LayoutFlexboxContainer,
    node: NodeId,
    inputs: LayoutInput,
    precomputed: Option<PrecomputedContainer>,
) -> LayoutOutput {
    let LayoutInput { known_dimensions, parent_size, available_space, run_mode, .. } = inputs;

    // Define some general constants we will need for the remainder of the algorithm.
    let own = if precomputed.is_some() { OwnKeywordBounds::NONE } else { own_keyword_bounds(tree, node, inputs) };
    let mut constants = compute_constants(
        tree,
        tree.get_flexbox_container_style(node),
        own,
        precomputed,
        known_dimensions,
        inputs.known_dimensions_are_definite,
        parent_size,
        available_space,
        inputs.sizing_mode,
    );
    let known_dimensions = constants.node_outer_size;

    // A container with no children (and no hoisted absolutes) has no flex items or lines, so its
    // size follows directly from its own style and the available space.
    if tree.child_count(node) == 0 && tree.hoisted_absolute_count(node) == 0 {
        return compute_empty_container_layout(tree, inputs, constants);
    }

    // 9. Flex Layout Algorithm

    // 9.1. Initial Setup

    // 1. Generate anonymous flex items as described in §4 Flex Items.
    debug_log!("generate_anonymous_flex_items");
    // EXACT PATCH 4: retain capacity, never results, across flex layouts.
    let mut flex_items = flex_item_scratch::Scratch::take();
    let item_flags = generate_anonymous_flex_items(tree, node, &constants, &mut flex_items);
    // EXACT PATCH 54: a column's automatic inline minimum depends on the
    // flexed height. Resolve it during cross sizing, not before main sizing.
    if constants.is_row && item_flags.has_aspect_ratio {
        for child in flex_items.iter_mut() {
            if child.aspect_ratio.is_some() {
                if let Some(width) = crate::compute::ratio::minimum_ratio_width(tree, child.node, constants.node_inner_size, None) {
                    child.min_size.width = Some(width).maybe_max(child.min_size.width);
                }
            }
        }
    }

    // 9.2. Line Length Determination

    // 2. Determine the available main and cross space for the flex items
    debug_log!("determine_available_space");
    let available_space = determine_available_space(known_dimensions, available_space, &constants);
    if item_flags.has_keyword_bounds {
        resolve_item_keyword_bounds(tree, &constants, available_space.width, &mut flex_items);
    }

    // 3. Determine the flex base size and hypothetical main size of each item.
    debug_log!("determine_flex_base_size");
    determine_flex_base_size(tree, &constants, available_space, &mut flex_items);

    #[cfg(feature = "debug")]
    for item in flex_items.iter() {
        debug_log!("item.flex_basis", item.flex_basis);
        debug_log!("item.inner_flex_basis", item.inner_flex_basis);
        debug_log!("item.hypothetical_outer_size", dbg:item.hypothetical_outer_size);
        debug_log!("item.hypothetical_inner_size", dbg:item.hypothetical_inner_size);
        debug_log!("item.resolved_minimum_main_size", dbg:item.resolved_minimum_main_size);
    }

    // 4. Determine the main size of the flex container
    // This has already been done as part of compute_constants. The inner size is exposed as constants.node_inner_size.

    // 9.3. Main Size Determination

    // 5. Collect flex items into flex lines.
    debug_log!("collect_flex_lines");
    #[cfg(feature = "flexbox_balance")]
    let mut flex_lines = if constants.is_balance {
        collect_balanced_flex_lines(&constants, available_space, &mut flex_items)
    } else {
        collect_flex_lines(&constants, available_space, &mut flex_items)
    };
    #[cfg(not(feature = "flexbox_balance"))]
    let mut flex_lines = collect_flex_lines(&constants, available_space, &mut flex_items);

    // If container size is undefined, determine the container's main size
    // and then re-resolve gaps based on newly determined size
    debug_log!("determine_container_main_size");
    // EXACT PATCH 59: a ratio height in node_inner_size is a percentage
    // basis, not a used automatic height; content can exceed its floor.
    if let Some(outer_main_size) = constants.node_outer_size.main(constants.dir) {
        let inner_main_size = f32_max(outer_main_size - constants.content_box_inset.main_axis_sum(constants.dir), 0.0);
        constants.inner_container_size.set_main(constants.dir, inner_main_size);
        constants.container_size.set_main(constants.dir, outer_main_size);
    } else {
        // Sets constants.container_size and constants.outer_container_size
        determine_container_main_size(tree, available_space, &mut flex_lines, &mut constants);
        constants.node_inner_size.set_main(constants.dir, Some(constants.inner_container_size.main(constants.dir)));
        constants.node_outer_size.set_main(constants.dir, Some(constants.container_size.main(constants.dir)));

        // If only the container's main size has been requested then we are done, as nothing below changes it.
        if run_mode == RunMode::ComputeSize && constants.dir.main_axis_is_requested_axis(inputs.axis) {
            let size = Size::ZERO.with_main(constants.dir, constants.container_size.main(constants.dir));
            return LayoutOutput::from_outer_size(size);
        }

        // EXACT PATCH 61: repeat item generation once the intrinsic width
        // supplies the ratio's percentage-height basis. Pass only the width:
        // the automatic height can grow beyond that basis with the content.
        // The known width prevents another repeat; retain the input definiteness.
        // https://www.w3.org/TR/css-sizing-4/#aspect-ratio-automatic
        if constants.is_row && known_dimensions.height.is_none()
            && tree.get_flexbox_container_style(node).aspect_ratio().is_some()
        {
            let known_dimensions = known_dimensions.with_main(constants.dir, Some(constants.container_size.width));
            drop(flex_lines);
            drop(flex_items);
            return compute_preliminary(tree, node, LayoutInput { known_dimensions, ..inputs }, None);
        }

        debug_log!("constants.node_outer_size", dbg:constants.node_outer_size);
        debug_log!("constants.node_inner_size", dbg:constants.node_inner_size);

        // Re-resolve percentage gaps
        let style = tree.get_flexbox_container_style(node);
        let inner_container_size = constants.inner_container_size.main(constants.dir);
        let new_gap = style
            .gap()
            .main(constants.dir)
            .maybe_resolve(inner_container_size, |val, basis| tree.calc(val, basis))
            .unwrap_or(0.0);
        drop(style);
        constants.gap.set_main(constants.dir, new_gap);

        // EXACT PATCH 47: max-content width uses the unwrapped sum, but its
        // clamped inner width governs line breaks for both measured height and
        // final frames. A max-content root need not receive another layout pass.
        // https://www.w3.org/TR/css-flexbox-1/#main-sizing
        // EXACT PATCH 48: min-content width can fit several flex bases, or be
        // narrower than the maximum used for initial line collection. It also
        // needs fresh flex bases and line breaks at the resolved width before
        // measuring height. A base measured under MinContent can be smaller
        // than its content-based size once the container width is known.
        let rewrap = constants.is_row
            && constants.is_wrap
            && (available_space.width == AvailableSpace::MinContent
                || (available_space.width == AvailableSpace::MaxContent && constants.max_size.width.is_some()));
        #[cfg(feature = "flexbox_balance")]
        let rewrap = rewrap && !constants.is_balance;
        if rewrap {
            drop(flex_lines);
            if available_space.width == AvailableSpace::MinContent {
                let known_dimensions = known_dimensions.with_main(
                    constants.dir, Some(constants.container_size.main(constants.dir)),
                );
                drop(flex_items);
                return compute_preliminary(tree, node, LayoutInput { known_dimensions, ..inputs }, None);
            }
            flex_lines = collect_flex_lines(
                &constants,
                Size { width: AvailableSpace::Definite(inner_container_size), ..available_space },
                &mut flex_items,
            );
        }
    }

    // If only the container's main size has been requested then we are done, as nothing below changes it. This
    // avoids measuring the cross size of every item.
    if run_mode == RunMode::ComputeSize && constants.dir.main_axis_is_requested_axis(inputs.axis) {
        let size = Size::ZERO.with_main(constants.dir, constants.container_size.main(constants.dir));
        return LayoutOutput::from_outer_size(size);
    }

    // 6. Resolve the flexible lengths of all the flex items to find their used main size.
    debug_log!("resolve_flexible_lengths");
    for line in &mut flex_lines {
        resolve_flexible_lengths(tree, line, &constants);
    }

    // 9.4. Cross Size Determination

    // 7. Determine the hypothetical cross size of each item.
    debug_log!("determine_hypothetical_cross_size");
    for line in &mut flex_lines {
        determine_hypothetical_cross_size(tree, line, &constants, known_dimensions, available_space);
    }

    // Calculate child baselines. This function is internally smart and only computes child baselines
    // if they are necessary.
    debug_log!("calculate_children_base_lines");
    let laid_out_children = calculate_children_base_lines(tree, known_dimensions, available_space, &mut flex_lines, &constants);
    // EXACT PATCH 72: the cached final layout no longer describes these children.
    if run_mode == RunMode::ComputeSize && laid_out_children {
        tree.invalidate_final_layout(node);
    }

    // 8. Calculate the cross size of each flex line.
    debug_log!("calculate_cross_size");
    calculate_cross_size(&mut flex_lines, known_dimensions, &constants);

    // 9. Handle 'align-content: stretch'.
    debug_log!("handle_align_content_stretch");
    handle_align_content_stretch(&mut flex_lines, known_dimensions, &constants);

    // 10. Collapse visibility:collapse items. If any flex items have visibility: collapse,
    //     note the cross size of the line they’re in as the item’s strut size, and restart
    //     layout from the beginning.
    //
    //     In this second layout round, when collecting items into lines, treat the collapsed
    //     items as having zero main size. For the rest of the algorithm following that step,
    //     ignore the collapsed items entirely (as if they were display:none) except that after
    //     calculating the cross size of the lines, if any line’s cross size is less than the
    //     largest strut size among all the collapsed items in the line, set its cross size to
    //     that strut size.
    //
    //     Skip this step in the second layout round.

    // TODO implement once (if ever) we support visibility:collapse

    // 11. Determine the used cross size of each flex item.
    debug_log!("determine_used_cross_size");
    determine_used_cross_size(tree, &mut flex_lines, &constants);

    // 9.5. Main-Axis Alignment

    // 12. Distribute any remaining free space.
    debug_log!("distribute_remaining_free_space");
    distribute_remaining_free_space(&mut flex_lines, &constants);

    // 9.6. Cross-Axis Alignment

    // 13. Resolve cross-axis auto margins (also includes 14).
    debug_log!("resolve_cross_axis_auto_margins");
    resolve_cross_axis_auto_margins(&mut flex_lines, &constants);

    // 15. Determine the flex container’s used cross size.
    debug_log!("determine_container_cross_size");
    let total_line_cross_size = determine_container_cross_size(&flex_lines, known_dimensions, &mut constants);

    // EXACT PATCH 61: a column learns its intrinsic width during cross sizing.
    // Regenerate items against that width's ratio height, retaining the input
    // definiteness and allowing content to exceed the percentage basis.
    // The known width bounds the repeat even when the height remains automatic.
    if constants.is_column && known_dimensions.width.is_none() && known_dimensions.height.is_none()
        && tree.get_flexbox_container_style(node).aspect_ratio().is_some()
    {
        let known_dimensions = Size { width: Some(constants.container_size.width), ..known_dimensions };
        drop(flex_lines);
        drop(flex_items);
        return compute_preliminary(tree, node, LayoutInput { known_dimensions, ..inputs }, None);
    }

    // We have the container size.
    // If our caller does not care about performing layout we are done now.
    if run_mode == RunMode::ComputeSize {
        return LayoutOutput::from_outer_size(constants.container_size);
    }

    // 16. Align all flex lines per align-content.
    debug_log!("align_flex_lines_per_align_content");
    align_flex_lines_per_align_content(&mut flex_lines, &constants, total_line_cross_size);

    // Do a final layout pass and gather the resulting layouts
    debug_log!("final_layout_pass");
    let inflow_overflow_rect = final_layout_pass(tree, node, &mut flex_lines, &constants);

    // Before returning we perform absolute layout on all absolutely positioned children
    debug_log!("perform_absolute_layout_on_absolute_children");
    let absolute_overflow_rect = if item_flags.has_out_of_flow || tree.hoisted_absolute_count(node) > 0 {
        perform_absolute_layout_on_absolute_children(tree, node, &constants)
    } else {
        Rect::ZERO
    };

    debug_log!("hidden_layout");
    if item_flags.has_hidden {
        let len = tree.child_count(node);
        for order in 0..len {
            let child = tree.get_child_id(node, order);
            if tree.get_flexbox_child_style(child).box_generation_mode() == BoxGenerationMode::None {
                tree.set_unrounded_layout(child, &Layout::with_order(order as u32));
                tree.perform_child_layout(
                    child,
                    Size::NONE,
                    Size::NONE,
                    Size::MAX_CONTENT,
                    SizingMode::ContentSize,
                    Line::FALSE,
                );
            }
        }
    }

    // 8.5. Flex Container Baselines: calculate the flex container's first baseline
    // See https://www.w3.org/TR/css-flexbox-1/#flex-baselines
    // The baselines are generated from the startmost flex line, where "startmost" refers to the
    // line's visual position: for wrap-reverse containers the cross axis is flipped, so the
    // startmost line is the last line in flex-line order rather than the first.
    let first_line = if constants.is_wrap_reverse { flex_lines.last() } else { flex_lines.first() };
    let first_vertical_baseline = first_line.and_then(|line| {
        if constants.is_column {
            // For column containers the baseline is generated from the startmost item in the line,
            // which for reverse-direction containers is the last item in flex order.
            let item = if constants.dir.is_reverse() { line.items.last() } else { line.items.first() };
            item.map(|child| child.baseline)
        } else {
            line.items
                .iter()
                .find(|item| item.participates_in_baseline_alignment(constants.dir))
                .or_else(|| line.items.iter().next())
                .map(|child| child.baseline)
        }
    });

    LayoutOutput::from_sizes_and_baselines(
        constants.container_size,
        {
            #[cfg(feature = "content_size")]
            {
                finalize_scrollable_overflow(
                    inflow_overflow_rect.union(absolute_overflow_rect),
                    constants.container_size
                        - constants.border.sum_axes()
                        - Size { width: constants.scrollbar_gutter.x, height: constants.scrollbar_gutter.y },
                    constants.scroll_origin_reversed(),
                    constants.is_scroll_container,
                )
            }
            #[cfg(not(feature = "content_size"))]
            {
                let _ = (inflow_overflow_rect, absolute_overflow_rect);
                crate::tree::ScrollableOverflow::ZERO
            }
        },
        Baselines::from_first(first_vertical_baseline),
    )
}

/// Compute the layout of a flex container with no children. Equivalent to running the remainder of
/// [`compute_preliminary`] with zero flex items, without generating items or lines.
fn compute_empty_container_layout(
    tree: &mut impl LayoutFlexboxContainer,
    inputs: LayoutInput,
    mut constants: AlgoConstants,
) -> LayoutOutput {
    let LayoutInput { available_space, run_mode, .. } = inputs;
    let known_dimensions = constants.node_outer_size;
    let dir = constants.dir;

    let available_space = determine_available_space(known_dimensions, available_space, &constants);

    if let Some(outer_main_size) = constants.node_outer_size.main(dir) {
        let inner_main_size = f32_max(outer_main_size - constants.content_box_inset.main_axis_sum(dir), 0.0);
        constants.inner_container_size.set_main(dir, inner_main_size);
        constants.container_size.set_main(dir, outer_main_size);
    } else {
        determine_container_main_size(tree, available_space, &mut [], &mut constants);
    }

    if run_mode == RunMode::ComputeSize && dir.main_axis_is_requested_axis(inputs.axis) {
        let size = Size::ZERO.with_main(dir, constants.container_size.main(dir));
        return LayoutOutput::from_outer_size(size);
    }

    let _ = determine_container_cross_size(&[], known_dimensions, &mut constants);

    #[allow(unused_mut)]
    let mut output = LayoutOutput::from_outer_size(constants.container_size);
    #[cfg(feature = "content_size")]
    {
        output.scrollable_overflow_rect = finalize_scrollable_overflow(
            Rect {
                right: if constants.layout_direction.is_rtl() {
                    (constants.container_size.width
                        - constants.border.horizontal_axis_sum()
                        - constants.scrollbar_gutter.x)
                        .max(0.0)
                } else {
                    0.0
                },
                ..Rect::ZERO
            },
            constants.container_size
                - constants.border.sum_axes()
                - Size { width: constants.scrollbar_gutter.x, height: constants.scrollbar_gutter.y },
            constants.scroll_origin_reversed(),
            constants.is_scroll_container,
        );
    }
    output
}

/// Resolve the `normal` alignment keyword, which behaves as `stretch` for flex items.
/// <https://www.w3.org/TR/css-align-3/#align-flex>
#[inline(always)]
fn resolve_normal_alignment(alignment: AlignItems) -> AlignItems {
    match alignment.keyword {
        AlignItemsKeyword::Normal => AlignItems::STRETCH,
        _ => alignment,
    }
}

/// Resolve a `position: relative` item's inset to a single offset in the container's flex axes,
/// accounting for flex direction and writing direction.
fn resolve_relative_inset(inset: Rect<Option<f32>>, constants: &AlgoConstants) -> Size<f32> {
    let direction = constants.dir;
    let is_rtl_row = direction.is_row() && constants.layout_direction.is_rtl();
    let is_rtl_column = direction.is_column() && constants.layout_direction.is_rtl();
    let main = if is_rtl_row {
        inset.main_end(direction).or(inset.main_start(direction).map(|pos| -pos)).unwrap_or(0.0)
    } else {
        inset.main_start(direction).or(inset.main_end(direction).map(|pos| -pos)).unwrap_or(0.0)
    };
    let cross = if is_rtl_column {
        inset.cross_end(direction).map(|pos| -pos).or(inset.cross_start(direction)).unwrap_or(0.0)
    } else {
        inset.cross_start(direction).or(inset.cross_end(direction).map(|pos| -pos)).unwrap_or(0.0)
    };
    let mut out = Size::ZERO;
    out.set_main(direction, main);
    out.set_cross(direction, cross);
    out
}

/// Compute constants that can be reused during the flexbox algorithm.
#[inline]
#[allow(clippy::too_many_arguments)]
fn compute_constants(
    tree: &impl LayoutFlexboxContainer,
    style: impl FlexboxContainerStyle,
    own: OwnKeywordBounds,
    precomputed: Option<PrecomputedContainer>,
    known_dimensions: Size<Option<f32>>,
    known_dimensions_are_definite: Size<bool>,
    parent_size: Size<Option<f32>>,
    available_space: Size<AvailableSpace>,
    sizing_mode: SizingMode,
) -> AlgoConstants {
    let dir = style.flex_direction();
    let is_row = dir.is_row();
    let is_column = dir.is_column();
    let flex_wrap = style.flex_wrap();
    let is_wrap = flex_wrap.is_multi_line();
    let is_wrap_reverse = flex_wrap.is_reverse();
    #[cfg(feature = "flexbox_balance")]
    let is_balance = flex_wrap.is_balance();
    #[cfg(feature = "flexbox_balance")]
    let line_count = if is_wrap { Some(style.flex_line_count().max(1)) } else { None };

    let (padding, border, padding_border_sum, raw_min_size, raw_max_size) = match precomputed {
        Some(pre) => (pre.padding, pre.border, pre.padding_border_sum, pre.raw_min_size, pre.raw_max_size),
        None => {
            let padding = style.padding().resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
            let border = style.border().resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
            let padding_border_sum = padding.sum_axes() + border.sum_axes();
            let box_sizing_adjustment =
                if style.box_sizing() == BoxSizing::ContentBox { padding_border_sum } else { Size::ZERO };
            let raw_min_size = crate::compute::content_min(
                own.min(style.min_size().maybe_resolve(parent_size, |val, basis| tree.calc(val, basis)).maybe_add(box_sizing_adjustment)),
                &style,
                padding_border_sum,
            );
            let raw_max_size = own.max(
                style.max_size().maybe_resolve(parent_size, |val, basis| tree.calc(val, basis)).maybe_add(box_sizing_adjustment),
            );
            (padding, border, padding_border_sum, raw_min_size, raw_max_size)
        }
    };

    // `normal` behaves as `stretch` for flex items. This is resolved once here so that
    // items with an `align_self` of `None`, which defer to this value, are also resolved.
    let align_items = resolve_normal_alignment(style.align_items());
    // `normal` behaves as `stretch` for flex containers. In the main axis `stretch` behaves as
    // `flex-start`, so a `normal` justify-content is resolved straight to `flex-start`.
    // <https://www.w3.org/TR/css-align-3/#distribution-flex>
    let align_content = match style.align_content() {
        AlignContent { keyword: AlignContentKeyword::Normal, .. } => AlignContent::STRETCH,
        align_content => align_content,
    };
    let justify_content = match style.justify_content() {
        JustifyContent { keyword: AlignContentKeyword::Normal, .. } => JustifyContent::FLEX_START,
        justify_content => justify_content,
    };
    let layout_direction = style.direction();

    // Scrollbar gutters are reserved when the `overflow` property is set to `Overflow::Scroll`.
    // However, the axis are switched (transposed) because a node that scrolls vertically needs
    // *horizontal* space to be reserved for a scrollbar
    let scrollbar_gutter = style.overflow().transpose().map(|overflow| match overflow {
        Overflow::Scroll => style.scrollbar_width(),
        _ => 0.0,
    });
    #[cfg(feature = "content_size")]
    let is_scroll_container = {
        let overflow = style.overflow();
        overflow.x.is_scroll_container() || overflow.y.is_scroll_container()
    };
    let mut content_box_inset = padding + border;
    content_box_inset.bottom += scrollbar_gutter.y;

    match layout_direction {
        Direction::Ltr => content_box_inset.right += scrollbar_gutter.x,
        Direction::Rtl => content_box_inset.left += scrollbar_gutter.x,
    };

    let padding_box_inset = border
        + Rect {
            left: if layout_direction.is_rtl() { scrollbar_gutter.x } else { 0.0 },
            right: if layout_direction.is_rtl() { 0.0 } else { scrollbar_gutter.x },
            top: 0.0,
            bottom: scrollbar_gutter.y,
        };

    // EXACT PATCH 56: transfer the incoming dimensions during measurement.
    // ContentSize omits preferred sizes; final dimensions must not regain a
    // ratio floor derived from an authored size that flexing has replaced.
    let ratio_height = if known_dimensions.height.is_none() {
        crate::compute::ratio::percentage_height(&style, padding_border_sum, known_dimensions.width)
    } else {
        None
    };
    let (known_dimensions, min_size, max_size) = container_sizes_through_ratio(
        &style,
        padding_border_sum,
        known_dimensions,
        raw_min_size,
        raw_max_size,
        sizing_mode,
    );
    let node_outer_size = known_dimensions;
    let node_inner_size = node_outer_size.map_height(|height| height.or(ratio_height))
        .maybe_sub(content_box_inset.sum_axes());
    let known_main_size_is_definite = known_dimensions_are_definite.main(dir);
    let has_definite_main_size = known_main_size_is_definite && known_dimensions.main(dir).is_some();
    // EXACT PATCH 56: a ratio height from a definite width is definite for
    // item sizing even when content can exceed its floor (CSS Sizing 4 §4.2).
    let has_definite_cross_size = (known_dimensions_are_definite.cross(dir) && known_dimensions.cross(dir).is_some())
        || (is_row && known_dimensions_are_definite.width && ratio_height.is_some());
    let cross_axis_available_space_is_definite =
        has_definite_cross_size || matches!(available_space.cross(dir), AvailableSpace::Definite(_));
    let gap = style.gap().resolve_or_zero(node_inner_size.or(Size::zero()), |val, basis| tree.calc(val, basis));

    let container_size = Size::zero();
    let inner_container_size = Size::zero();

    AlgoConstants {
        dir,
        layout_direction,
        is_row,
        is_column,
        is_wrap,
        is_wrap_reverse,
        #[cfg(feature = "flexbox_balance")]
        is_balance,
        #[cfg(feature = "flexbox_balance")]
        line_count,
        min_size,
        max_size,
        border,
        gap,
        content_box_inset,
        padding_box_inset,
        #[cfg(feature = "content_size")]
        padding,
        scrollbar_gutter,
        #[cfg(feature = "content_size")]
        is_scroll_container,
        align_items,
        align_content,
        justify_content,
        node_outer_size,
        node_inner_size,
        known_main_size_is_definite,
        has_definite_main_size,
        has_definite_cross_size,
        cross_axis_available_space_is_definite,
        container_size,
        inner_container_size,
    }
}

// EXACT PATCH (RFC 0491 WS-A allocation axes): a thread-local pool of
// `Vec<FlexItem>` scratch buffers.
//
// `compute_preliminary` builds one `Vec<FlexItem>` per flex container per
// layout pass and drops it on the way out. On Exact's pinned 1,000-node
// fixture that was 600 allocations and 537,600 bytes per full relayout — 74%
// of all bytes allocated by a layout pass, and the single largest allocation
// site in the engine. The buffer's *contents* are fully overwritten on every
// use, so retaining its capacity between passes cannot change a computed
// value; only the allocator traffic changes.
//
// The pool is a stack of buffers rather than a single buffer because flexbox
// recurses: a container measures its children, which may themselves be flex
// containers holding a live borrow of their own buffer. Depth is therefore the
// tree's flex nesting depth, and buffers are handed back on unwind-safe Drop.
#[cfg(feature = "std")]
/// Thread-local pool of reusable `FlexItem` scratch buffers.
mod flex_item_scratch {
    use super::FlexItem;
    use crate::util::sys::Vec;
    use core::cell::RefCell;
    use core::ops::{Deref, DerefMut};

    /// Cap on retained buffers, so a pathologically deep tree cannot pin an
    /// unbounded amount of memory for the lifetime of the thread.
    const MAX_POOLED_BUFFERS: usize = 32;

    std::thread_local! {
        static POOL: RefCell<Vec<Vec<FlexItem>>> = const { RefCell::new(Vec::new()) };
    }

    /// A checked-out scratch buffer that returns itself to the pool on drop.
    pub(super) struct Scratch(Option<Vec<FlexItem>>);

    impl Scratch {
        /// Check a buffer out of the pool, allocating only if the pool is empty.
        pub(super) fn take() -> Self {
            let buffer = POOL.with(|pool| pool.borrow_mut().pop()).unwrap_or_default();
            Self(Some(buffer))
        }
    }

    impl Deref for Scratch {
        type Target = Vec<FlexItem>;
        #[inline]
        fn deref(&self) -> &Self::Target {
            self.0.as_ref().expect("flex item scratch buffer is live until drop")
        }
    }

    impl DerefMut for Scratch {
        #[inline]
        fn deref_mut(&mut self) -> &mut Self::Target {
            self.0.as_mut().expect("flex item scratch buffer is live until drop")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            if let Some(mut buffer) = self.0.take() {
                buffer.clear();
                POOL.with(|pool| {
                    let mut pool = pool.borrow_mut();
                    if pool.len() < MAX_POOLED_BUFFERS {
                        pool.push(buffer);
                    }
                });
            }
        }
    }
}

// Without `std` there is no thread-local storage, so the scratch buffer
// degrades to the incumbent allocate-per-container behavior.
#[cfg(not(feature = "std"))]
/// `no_std` shim: allocates a fresh buffer per container, as upstream does.
mod flex_item_scratch {
    use super::FlexItem;
    use crate::util::sys::Vec;
    use core::ops::{Deref, DerefMut};

    pub(super) struct Scratch(Vec<FlexItem>);

    impl Scratch {
        /// Allocate a fresh buffer; there is no pool without thread-local storage.
        pub(super) fn take() -> Self {
            Self(Vec::new())
        }
    }

    impl Deref for Scratch {
        type Target = Vec<FlexItem>;
        #[inline]
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

    impl DerefMut for Scratch {
        #[inline]
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.0
        }
    }
}

#[derive(Default, Clone, Copy)]
struct FlexItemFlags {
    has_aspect_ratio: bool,
    has_keyword_bounds: bool,
    has_out_of_flow: bool,
    has_hidden: bool,
}

/// Generate anonymous flex items.
///
/// # [9.1. Initial Setup](https://www.w3.org/TR/css-flexbox-1/#box-manip)
///
/// - [**Generate anonymous flex items**](https://www.w3.org/TR/css-flexbox-1/#algo-anon-box) as described in [§4 Flex Items](https://www.w3.org/TR/css-flexbox-1/#flex-items).
#[inline]
fn generate_anonymous_flex_items(
    tree: &impl LayoutFlexboxContainer,
    node: NodeId,
    constants: &AlgoConstants,
    out: &mut Vec<FlexItem>,
) -> FlexItemFlags {
    // Percentage sizes of items resolve against the container's inner size, but only if that size
    // is definite. A known main size which is derived from the container's own content is treated
    // as indefinite here.
    let percent_resolution_size = if constants.known_main_size_is_definite {
        constants.node_inner_size
    } else {
        constants.node_inner_size.with_main(constants.dir, None)
    };

    // EXACT PATCH 99: reserve child count up front and push directly to avoid `Vec::spec_extend`
    // growth checks caused by `.filter()` hiding iterator length.
    let mut flags = FlexItemFlags::default();
    out.clear();
    out.reserve(tree.child_count(node));
    for (index, child) in tree.child_ids(node).enumerate() {
        let child_style = tree.get_flexbox_child_style(child);
        if child_style.box_generation_mode() == BoxGenerationMode::None {
            flags.has_hidden = true;
            continue;
        }
        let position = child_style.position();
        if position.is_out_of_flow() {
            flags.has_out_of_flow = true;
            continue;
        }
        let aspect_ratio = child_style.aspect_ratio();
        let padding = child_style
            .padding()
            .resolve_or_zero(constants.node_inner_size.width, |val, basis| tree.calc(val, basis));
        let border = child_style
            .border()
            .resolve_or_zero(constants.node_inner_size.width, |val, basis| tree.calc(val, basis));
        let pb_sum = (padding + border).sum_axes();
        let box_sizing_is_content = child_style.box_sizing() == BoxSizing::ContentBox;
        let box_sizing_adjustment = if box_sizing_is_content { pb_sum } else { Size::ZERO };
        // EXACT PATCH 12: the size through the ratio (`compute::ratio`); the
        // algorithm transfers min/max itself, so they stay as authored.
        let style_min = child_style.min_size();
        let style_max = child_style.max_size();
        let min_size = crate::compute::content_min(
            style_min
                .maybe_resolve(percent_resolution_size, |val, basis| tree.calc(val, basis))
                .maybe_add(box_sizing_adjustment),
            &child_style,
            pb_sum,
        );
        let max_size = style_max
            .maybe_resolve(percent_resolution_size, |val, basis| tree.calc(val, basis))
            .maybe_add(box_sizing_adjustment);
        let size_style = child_style.size();
        let given = size_style
            .maybe_resolve(percent_resolution_size, |val, basis| tree.calc(val, basis))
            .maybe_add(box_sizing_adjustment);
        let is_compressible_replaced = child_style.is_compressible_replaced();
        let size = if aspect_ratio.is_some() {
            flags.has_aspect_ratio = true;
            let (mut size, _, _) = sizes_through_ratio(&child_style, pb_sum, given, min_size, max_size);
            // EXACT PATCH 37 + 54: a replaced item's cross size, or a column
            // item's width, follows its flexed main size (§9.4). The preferred
            // main size must not feed back into its automatic minimum (§4.5).
            if is_compressible_replaced || constants.is_column {
                size.set_cross(constants.dir, given.cross(constants.dir));
            }
            size
        } else {
            given
        };
        let keyword_bounds = has_keyword_bounds(style_min, style_max);
        flags.has_keyword_bounds |= keyword_bounds;
        let style_margin = child_style.margin();
        out.push(FlexItem {
            node: child,
            order: index as u32,
            size,
            size_style,
            flex_basis_style: child_style.flex_basis(),
            min_size,
            max_size,
            aspect_ratio,
            keyword_bounds,
            box_sizing_is_content,
            is_compressible_replaced,
            min_width_is_auto: style_min.width.is_auto(),

            // EXACT PATCH 20: a `Static` box's insets do nothing.
            relative_inset: if position == Position::Relative {
                let inset = child_style.inset().zip_size(constants.node_inner_size, |p, s| {
                    p.maybe_resolve(s, |val, basis| tree.calc(val, basis))
                });
                resolve_relative_inset(inset, constants)
            } else {
                Size::ZERO
            },
            margin: style_margin
                .resolve_or_zero(constants.node_inner_size.width, |val, basis| tree.calc(val, basis)),
            margin_is_auto: style_margin.map(LengthPercentageAuto::is_auto),
            padding,
            border,
            align_self: resolve_normal_alignment(child_style.align_self().unwrap_or(constants.align_items))
                .resolve_self_relative(child_style.direction(), constants.layout_direction, constants.is_column),
            overflow: child_style.overflow(),
            contain: child_style.contain(),
            scrollbar_width: child_style.scrollbar_width(),
            flex_grow: child_style.flex_grow(),
            flex_shrink: child_style.flex_shrink(),
            flex_basis_is_definite: false,
            used_flex_basis_is_definite: false,
            flex_basis: 0.0,
            inner_flex_basis: 0.0,
            violation: 0.0,
            frozen: false,

            resolved_minimum_main_size: 0.0,
            deferred_minimum: None,
            hypothetical_inner_size: Size::zero(),
            hypothetical_outer_size: Size::zero(),
            target_size: Size::zero(),
            outer_target_size: Size::zero(),
            cross_size_was_stretched: false,

            baseline: 0.0,

            offset_main: 0.0,
            offset_cross: 0.0,
        });
    }
    flags
}

/// EXACT PATCH 78: the items' keyword minimum and maximum sizes (`min-content`,
/// `max-content`, `fit-content`), where their lengths resolved to none. A keyword minimum is
/// then a definite minimum, so it replaces the automatic minimum (CSS Flexbox 1 §4.5), and
/// both enter the container's intrinsic contributions as bounds do. A `fit-content` bound
/// clamps against the inline space less the item's margins; a block-axis bound is the
/// content height at the item's width, or at that space where the width is not known.
fn resolve_item_keyword_bounds(
    tree: &mut impl LayoutFlexboxContainer,
    constants: &AlgoConstants,
    available_width: AvailableSpace,
    items: &mut [FlexItem],
) {
    for item in items.iter_mut().filter(|item| item.keyword_bounds) {
        let stretch = available_width.map_definite_value(|w| (w - item.margin.horizontal_axis_sum()).max(0.0));
        let (min, max) = keyword_bounds(tree, item.node, constants.node_inner_size, item.size, stretch);
        item.min_size = item.min_size.or(min);
        item.max_size = item.max_size.or(max);
    }
}

/// Determine the available main and cross space for the flex items.
///
/// # [9.2. Line Length Determination](https://www.w3.org/TR/css-flexbox-1/#line-sizing)
///
/// - [**Determine the available main and cross space for the flex items**](https://www.w3.org/TR/css-flexbox-1/#algo-available).
///
/// For each dimension, if that dimension of the flex container’s content box is a definite size, use that;
/// if that dimension of the flex container is being sized under a min or max-content constraint, the available space in that dimension is that constraint;
/// otherwise, subtract border and padding from the border-box space supplied by the parent.
/// EXACT PATCH 25: the parent has already subtracted this container's margins.
/// **This might result in an infinite value**.
#[inline]
#[must_use]
fn determine_available_space(
    known_dimensions: Size<Option<f32>>,
    outer_available_space: Size<AvailableSpace>,
    constants: &AlgoConstants,
) -> Size<AvailableSpace> {
    // Note: min/max/preferred size styles have already been applied to known_dimensions in the `compute` function above
    let width = match known_dimensions.width {
        Some(node_width) => {
            AvailableSpace::Definite((node_width - constants.content_box_inset.horizontal_axis_sum()).max(0.0))
        }
        None => outer_available_space
            .width
            .maybe_sub(constants.content_box_inset.horizontal_axis_sum())
            .maybe_max(0.0),
    };

    let height = match known_dimensions.height {
        Some(node_height) => {
            AvailableSpace::Definite((node_height - constants.content_box_inset.vertical_axis_sum()).max(0.0))
        }
        None => outer_available_space
            .height
            .maybe_sub(constants.content_box_inset.vertical_axis_sum())
            .maybe_max(0.0),
    };

    let height = if constants.is_row && constants.has_definite_cross_size {
        constants.node_inner_size.height.map(AvailableSpace::Definite).unwrap_or(height)
    } else {
        height
    };

    Size { width, height }
}

/// Align all flex lines per `align-content`.
///
/// # [9.6. Cross-Axis Alignment](https://www.w3.org/TR/css-flexbox-1/#cross-alignment)
///
/// - [**Align all flex lines**](https://www.w3.org/TR/css-flexbox-1/#algo-line-align) per `align-content`.
#[inline]
fn align_flex_lines_per_align_content(flex_lines: &mut [FlexLine], constants: &AlgoConstants, total_cross_size: f32) {
    let num_lines = flex_lines.len();
    let gap = constants.gap.cross(constants.dir);
    let total_cross_axis_gap = sum_axis_gaps(gap, num_lines);
    let free_space = constants.inner_container_size.cross(constants.dir) - total_cross_size - total_cross_axis_gap;

    let align_content_mode = apply_alignment_fallback(free_space, num_lines, constants.align_content);

    let align_line = |(i, line): (usize, &mut FlexLine)| {
        line.offset_cross =
            compute_alignment_offset(free_space, num_lines, gap, align_content_mode, constants.is_wrap_reverse, i == 0);
    };

    if constants.is_wrap_reverse {
        flex_lines.iter_mut().rev().enumerate().for_each(align_line);
    } else {
        flex_lines.iter_mut().enumerate().for_each(align_line);
    }
}

/// Calculates the layout for a flex-item
#[allow(clippy::too_many_arguments)]
fn calculate_flex_item(
    tree: &mut impl LayoutFlexboxContainer,
    item: &mut FlexItem,
    total_offset_main: &mut f32,
    total_offset_cross: f32,
    line_offset_cross: f32,
    #[cfg(feature = "content_size")] total_overflow_rect: &mut Rect<f32>,
    #[cfg(feature = "content_size")] overflow_container: &ScrollableOverflowContainer,
    constants: &AlgoConstants,
) {
    let container_size = constants.container_size;
    let node_inner_size = constants.node_inner_size;
    let direction = constants.dir;
    let layout_direction = constants.layout_direction;
    let mut item_known_dimension_definiteness = item_known_dimension_definiteness(constants, item);
    // EXACT PATCH 49: a changed stretch size is definite for percentages
    // (Flexbox §9.4). An unchanged content-grown ratio height keeps patch 12's
    // preferred percentage basis.
    if item.cross_size_was_stretched {
        item_known_dimension_definiteness.set_cross(direction, true);
    }
    let layout_output = tree.compute_child_layout(
        item.node,
        LayoutInput {
            run_mode: RunMode::PerformLayout,
            sizing_mode: SizingMode::ContentSize,
            axis: RequestedAxis::Both,
            known_dimensions: item.target_size.map(|s| s.into()),
            known_dimensions_are_definite: item_known_dimension_definiteness,
            parent_size: node_inner_size,
            // The available space passed to the child excludes the child's margins
            available_space: (container_size - item.margin.sum_axes()).map(|s| s.max(0.0).into()),
            vertical_margins_are_collapsible: Line::FALSE,
        },
    );
    let LayoutOutput {
        size,
        #[cfg(feature = "content_size")]
        scrollable_overflow_rect,
        ..
    } = layout_output;

    let is_rtl_row = direction.is_row() && layout_direction.is_rtl();
    let is_rtl_column = direction.is_column() && layout_direction.is_rtl();
    let main_relative_inset = item.relative_inset.main(direction);
    let cross_relative_inset = item.relative_inset.cross(direction);
    let effective_line_offset_cross = if is_rtl_column { 0.0 } else { line_offset_cross };

    let offset_main = if is_rtl_row {
        *total_offset_main - item.offset_main - item.margin.main_end(direction) - main_relative_inset - size.width
    } else {
        *total_offset_main + item.offset_main + item.margin.main_start(direction) + main_relative_inset
    };

    let offset_cross = total_offset_cross
        + item.offset_cross
        + effective_line_offset_cross
        + item.margin.cross_start(direction)
        + cross_relative_inset;

    let inner_baseline =
        child_first_baseline(layout_output.baselines.first, size.height, item.overflow.y).unwrap_or(size.height);
    if direction.is_row() {
        let baseline_offset_cross =
            total_offset_cross + item.offset_cross + effective_line_offset_cross + item.margin.cross_start(direction);
        item.baseline = baseline_offset_cross + inner_baseline;
    } else {
        let baseline_offset_main = *total_offset_main + item.offset_main + item.margin.main_start(direction);
        item.baseline = baseline_offset_main + inner_baseline;
    }

    let location = if direction.is_row() {
        Point { x: offset_main, y: offset_cross }
    } else {
        Point { x: offset_cross, y: offset_main }
    };
    let scrollbar_size = Size {
        width: if item.overflow.y == Overflow::Scroll { item.scrollbar_width } else { 0.0 },
        height: if item.overflow.x == Overflow::Scroll { item.scrollbar_width } else { 0.0 },
    };

    tree.set_unrounded_layout(
        item.node,
        &Layout {
            order: item.order,
            size,
            #[cfg(feature = "content_size")]
            scrollable_overflow_rect,
            scrollbar_size,
            location,
            padding: item.padding,
            border: item.border,
            margin: item.margin,
        },
    );

    if is_rtl_row {
        *total_offset_main -= item.offset_main + item.margin.main_axis_sum(direction) + size.main(direction);
    } else {
        *total_offset_main += item.offset_main + item.margin.main_axis_sum(direction) + size.main(direction);
    }

    #[cfg(feature = "content_size")]
    {
        let contribution_location =
            Point { x: location.x - constants.padding_box_inset.left, y: location.y - constants.padding_box_inset.top };
        // EXACT PATCH 67: the margin box where the item sits before its relative offset.
        let main_shift = if is_rtl_row { -main_relative_inset } else { main_relative_inset };
        let shift = if direction.is_row() {
            Point { x: main_shift, y: cross_relative_inset }
        } else {
            Point { x: cross_relative_inset, y: main_shift }
        };
        let unoffset_location = Point { x: contribution_location.x - shift.x, y: contribution_location.y - shift.y };
        let contribution = compute_scrollable_overflow_contribution(
            contribution_location,
            size,
            scrollable_overflow_rect.rect(),
            item.border,
            item.overflow,
            item.contain,
            overflow_container,
            Some((unoffset_location, item.margin)),
        );
        *total_overflow_rect = total_overflow_rect.union(contribution);
    }
}

/// Calculates the layout line
#[allow(clippy::too_many_arguments)]
fn calculate_layout_line(
    tree: &mut impl LayoutFlexboxContainer,
    line: &mut FlexLine,
    total_offset_cross: &mut f32,
    #[cfg(feature = "content_size")] overflow_rect: &mut Rect<f32>,
    #[cfg(feature = "content_size")] overflow_container: &ScrollableOverflowContainer,
    constants: &AlgoConstants,
) {
    let container_size = constants.container_size;
    let padding_border = constants.content_box_inset;
    let direction = constants.dir;
    let layout_direction = constants.layout_direction;
    let mut total_offset_main = if layout_direction.is_rtl() && direction.is_row() {
        container_size.width - padding_border.main_end(direction)
    } else {
        padding_border.main_start(direction)
    };
    let line_offset_cross = line.offset_cross;

    let is_rtl_column = layout_direction.is_rtl() && direction.is_column();
    if is_rtl_column {
        *total_offset_cross -= line_offset_cross + line.cross_size;
    }

    if direction.is_reverse() {
        for item in line.items.iter_mut().rev() {
            calculate_flex_item(
                tree,
                item,
                &mut total_offset_main,
                *total_offset_cross,
                line_offset_cross,
                #[cfg(feature = "content_size")]
                overflow_rect,
                #[cfg(feature = "content_size")]
                overflow_container,
                constants,
            );
        }
    } else {
        for item in line.items.iter_mut() {
            calculate_flex_item(
                tree,
                item,
                &mut total_offset_main,
                *total_offset_cross,
                line_offset_cross,
                #[cfg(feature = "content_size")]
                overflow_rect,
                #[cfg(feature = "content_size")]
                overflow_container,
                constants,
            );
        }
    }

    if !is_rtl_column {
        *total_offset_cross += line_offset_cross + line.cross_size;
    }
}

/// Do a final layout pass and collect the resulting layouts.
#[inline]
fn final_layout_pass(
    tree: &mut impl LayoutFlexboxContainer,
    #[cfg_attr(not(feature = "content_size"), allow(unused_variables))] node: NodeId,
    flex_lines: &mut [FlexLine],
    constants: &AlgoConstants,
) -> Rect<f32> {
    #[cfg(feature = "content_size")]
    let overflow_container = ScrollableOverflowContainer {
        parent_is_scroll_container: constants.is_scroll_container,
        parent_size: constants.container_size
            - constants.border.sum_axes()
            - Size { width: constants.scrollbar_gutter.x, height: constants.scrollbar_gutter.y },
        reversed: constants.scroll_origin_reversed(),
        padding: constants.padding,
        inflow: Default::default(),
    };
    let mut total_offset_cross = if constants.is_column && constants.layout_direction.is_rtl() {
        constants.container_size.width - constants.content_box_inset.cross_end(constants.dir)
    } else {
        constants.content_box_inset.cross_start(constants.dir)
    };

    #[cfg_attr(not(feature = "content_size"), allow(unused_mut))]
    let mut overflow_rect = Rect::ZERO;

    if constants.is_wrap_reverse {
        for line in flex_lines.iter_mut().rev() {
            calculate_layout_line(
                tree,
                line,
                &mut total_offset_cross,
                #[cfg(feature = "content_size")]
                &mut overflow_rect,
                #[cfg(feature = "content_size")]
                &overflow_container,
                constants,
            );
        }
    } else {
        for line in flex_lines.iter_mut() {
            calculate_layout_line(
                tree,
                line,
                &mut total_offset_cross,
                #[cfg(feature = "content_size")]
                &mut overflow_rect,
                #[cfg(feature = "content_size")]
                &overflow_container,
                constants,
            );
        }
    }

    #[cfg(feature = "content_size")]
    if constants.layout_direction.is_rtl() {
        let client_width =
            (constants.container_size.width - constants.border.horizontal_axis_sum() - constants.scrollbar_gutter.x)
                .max(0.0);
        overflow_rect = overflow_rect.union(Rect { right: client_width, ..Rect::ZERO });
    }

    #[cfg(feature = "content_size")]
    if constants.is_scroll_container {
        let client_width =
            (constants.container_size.width - constants.border.horizontal_axis_sum() - constants.scrollbar_gutter.x)
                .max(0.0);
        overflow_rect = overflow_rect.union(Rect {
            left: if constants.layout_direction.is_rtl() {
                (client_width - constants.padding.left).min(0.0)
            } else {
                0.0
            },
            right: if constants.layout_direction.is_rtl() { client_width } else { constants.padding.right },
            top: 0.0,
            bottom: constants.padding.bottom,
        });
        tree.set_inflow_bounds(node, overflow_container.inflow.get());
    }

    overflow_rect
}

/// Perform absolute layout on the absolutely positioned boxes this container is the
/// containing block of.
///
/// EXACT PATCH 18, 20: sized and placed by the shared solver (`common::absolute`). A box
/// with no inset on an axis sits where it would as the container's only item (CSS Flexbox
/// §4.1): aligned in the content box by `justify-content` and its `align-self`. A `Static`
/// container keeps that static position for the box that contains its absolute children.
#[inline]
fn perform_absolute_layout_on_absolute_children(
    tree: &mut impl LayoutFlexboxContainer,
    node: NodeId,
    constants: &AlgoConstants,
) -> Rect<f32> {
    let claims = tree.get_core_container_style(node).is_containing_block();
    let pass = AbsolutePass {
        clearance: tree.get_core_container_style(node).absolute_clearance(),
        area_size: constants.container_size - constants.padding_box_inset.sum_axes(),
        area_offset: Point { x: constants.padding_box_inset.left, y: constants.padding_box_inset.top },
        direction: constants.layout_direction,
        sizing_mode: SizingMode::ContentSize,
        #[cfg(feature = "content_size")]
        is_scroll_container: constants.is_scroll_container,
        #[cfg(feature = "content_size")]
        reversed: constants.scroll_origin_reversed(),
    };
    let content_box = Rect {
        left: constants.content_box_inset.left,
        right: constants.container_size.width - constants.content_box_inset.right,
        top: constants.content_box_inset.top,
        bottom: constants.container_size.height - constants.content_box_inset.bottom,
    };
    let main_is_rtl = constants.is_row && constants.layout_direction.is_rtl();
    let cross_is_rtl = !constants.is_row && constants.layout_direction.is_rtl();
    let main_axis_flex_start_reversed = constants.dir.is_reverse() ^ main_is_rtl;
    let cross_axis_flex_start_reversed = constants.is_wrap_reverse ^ cross_is_rtl;
    let edge = |at_start: bool| if at_start { StaticAlignment::Start } else { StaticAlignment::End };

    // Stretch is an invalid value for justify_content in the flexbox algorithm, so we
    // treat it as if it wasn't set (and thus we default to FlexStart behaviour).
    //
    // The `safe` overflow-position keyword is intentionally NOT applied here, even when
    // the abs-positioned item would overflow the main axis: Chrome does not apply safe
    // fallback to `justify-content` on absolutely-positioned flex items (only the
    // cross-axis `align-self` does so).
    // `start`/`end` are writing-mode relative (they flip for RTL but not for
    // reversed flex-directions), whereas `flex-start`/`flex-end` and the
    // distributed keywords' fallbacks are flex-relative.
    let main = match constants.justify_content.keyword() {
        AlignContentKeyword::Start => edge(!main_is_rtl),
        AlignContentKeyword::End => edge(main_is_rtl),
        AlignContentKeyword::Normal
        | AlignContentKeyword::SpaceBetween
        | AlignContentKeyword::Stretch
        | AlignContentKeyword::FlexStart => edge(!main_axis_flex_start_reversed),
        AlignContentKeyword::FlexEnd => edge(main_axis_flex_start_reversed),
        AlignContentKeyword::SpaceEvenly | AlignContentKeyword::SpaceAround | AlignContentKeyword::Center => {
            StaticAlignment::Center
        }
    };
    // `start`/`end` (and `baseline`, whose static-position fallback is `start`) are
    // writing-mode relative: they flip for RTL but not for `wrap-reverse`.
    // `flex-start`/`flex-end` and the `stretch` fallback are flex-relative. Stretch alignment
    // does not apply to absolutely positioned items: see "Example 3" at
    // https://www.w3.org/TR/css-flexbox-1/#abspos-items
    let cross_of = |keyword: AlignItemsKeyword| match keyword {
        AlignItemsKeyword::Start | AlignItemsKeyword::Baseline => edge(!cross_is_rtl),
        AlignItemsKeyword::End => edge(cross_is_rtl),
        AlignItemsKeyword::Stretch | AlignItemsKeyword::FlexStart => edge(!cross_axis_flex_start_reversed),
        AlignItemsKeyword::FlexEnd => edge(cross_axis_flex_start_reversed),
        AlignItemsKeyword::Center => StaticAlignment::Center,
        // Normal is resolved to Stretch, and SelfStart/SelfEnd are resolved to Start/End below.
        AlignItemsKeyword::Normal
        | AlignItemsKeyword::SelfStart
        | AlignItemsKeyword::SelfEnd
        | AlignItemsKeyword::Left
        | AlignItemsKeyword::Right => unreachable!(),
    };

    let mut overflow_rect = Rect::ZERO;
    for order in 0..tree.child_count(node) {
        let child = tree.get_child_id(node, order);
        let child_style = tree.get_flexbox_child_style(child);

        // Skip items that are display:none or are not out-of-flow
        let child_pos = child_style.position();
        if child_style.box_generation_mode() == BoxGenerationMode::None || !child_pos.is_out_of_flow() {
            continue;
        }
        let align_self = resolve_normal_alignment(child_style.align_self().unwrap_or(constants.align_items))
            .resolve_self_relative(child_style.direction(), constants.layout_direction, constants.is_column);
        drop(child_style);
        let cross = cross_of(align_self.keyword);
        let cross_safe =
            matches!(align_self.safety, AlignmentSafety::Safe).then(|| cross_of(AlignItemsKeyword::Start));
        let position = StaticPosition {
            rect: content_box,
            align: if constants.is_row { Point { x: main, y: cross } } else { Point { x: cross, y: main } },
            safe: if constants.is_row { Point { x: None, y: cross_safe } } else { Point { x: cross_safe, y: None } },
            order: order as u32,
        };
        if claims.for_position(child_pos) {
            overflow_rect = overflow_rect.union(pass.place(tree, child, position, None, Point::ZERO));
        } else {
            tree.set_static_position(child, position);
        }
    }
    overflow_rect = overflow_rect.union(pass.place_hoisted(tree, node));
    overflow_rect
}

/// Computes the total space taken up by gaps in an axis given:
///   - The size of each gap
///   - The number of items (children or flex-lines) between which there are gaps
#[inline(always)]
fn sum_axis_gaps(gap: f32, num_items: usize) -> f32 {
    // Gaps only exist between items, so...
    if num_items <= 1 {
        // ...if there are less than 2 items then there are no gaps
        0.0
    } else {
        // ...otherwise there are (num_items - 1) gaps
        gap * (num_items - 1) as f32
    }
}

/// EXACT PATCH 93: the min-content or max-content width (`available.width`) of single-line row `node`, whose
/// height is not known, is the sum of its in-flow items' contributions and the gaps between them (CSS Flexbox
/// §9.9.1), as `determine_container_main_size` sums them. Without a flex basis, a maximum width or a ratio, no
/// item's contribution depends on its flex base size or automatic minimum, so neither is found. `available.height`
/// is the row's inner available height. None, for the flex algorithm, when an item has an aspect ratio, replaced
/// content, a flex basis other than `auto`, a keyword width, a maximum width or a keyword bound.
fn intrinsic_row_width(
    tree: &mut impl LayoutFlexboxContainer,
    node: NodeId,
    available: Size<AvailableSpace>,
) -> Option<f32> {
    let (mut width, mut items) = (0.0, 0);
    for index in 0..tree.child_count(node) {
        let child = tree.get_child_id(node, index);
        let style = tree.get_flexbox_child_style(child);
        if style.position().is_out_of_flow() || style.box_generation_mode() == BoxGenerationMode::None {
            continue;
        }
        if style.aspect_ratio().is_some()
            || style.is_compressible_replaced()
            || !style.flex_basis().is_auto()
            || style.size().width.is_sizing_keyword()
            || !style.max_size().width.is_auto()
            || has_keyword_bounds(style.min_size(), style.max_size())
        {
            return None;
        }
        // The container's width is not known, so the item's percentages resolve against nothing.
        let margin = style.margin().resolve_or_zero(None, |val, basis| tree.calc(val, basis));
        let padding_border = (style.padding().resolve_or_zero(None, |val, basis| tree.calc(val, basis))
            + style.border().resolve_or_zero(None, |val, basis| tree.calc(val, basis)))
        .sum_axes();
        let adjustment = if style.box_sizing() == BoxSizing::ContentBox { padding_border } else { Size::ZERO };
        let size = style.size().maybe_resolve(Size::NONE, |val, basis| tree.calc(val, basis)).maybe_add(adjustment);
        let min = crate::compute::content_min(
            style.min_size().maybe_resolve(Size::NONE, |val, basis| tree.calc(val, basis)).maybe_add(adjustment),
            &style,
            padding_border,
        );
        let max = style.max_size().maybe_resolve(Size::NONE, |val, basis| tree.calc(val, basis)).maybe_add(adjustment);
        drop(style);
        let contribution = match size.width {
            Some(width) => width.max(padding_border.width),
            None => {
                let margin_y = margin.vertical_axis_sum();
                let height = available
                    .height
                    .maybe_clamp(min.height.maybe_add(margin_y), max.height.maybe_add(margin_y))
                    .maybe_sub(margin_y);
                tree.measure_child_size(
                    child,
                    Size { width: None, height: size.height },
                    Size::NONE,
                    Size { width: available.width, height },
                    SizingMode::ContentSize,
                    crate::AbsoluteAxis::Horizontal,
                    Line::FALSE,
                )
            }
        };
        width += contribution.maybe_max(min.width) + margin.horizontal_axis_sum();
        items += 1;
    }
    let gap = tree.get_flexbox_container_style(node).gap().width;
    Some(width + sum_axis_gaps(gap.resolve_or_zero(Some(0.0), |val, basis| tree.calc(val, basis)), items))
}

#[cfg(feature = "flexbox_balance")]
mod balance;

#[cfg(all(test, feature = "taffy_tree"))]
#[path = "flexbox_cross_margins_tests.rs"]
mod cross_margins_tests;

#[cfg(all(test, feature = "taffy_tree", feature = "grid"))]
mod intrinsic_tests;
