//! EXACT PATCH 18 (LLP 1074): one solver for an absolutely positioned box,
//! shared by the block, flex and grid algorithms, as CSS 2.1 §10.3.7 and
//! §10.6.4 and Chrome size and place it.
//!
//! - The sizes go through `compute::ratio` (patch 12), as an in-flow box's do.
//!   With a ratio and neither dimension given, the inline size comes first
//!   (from both insets, from the height both block insets stretch to, else
//!   shrink-to-fit) and the ratio gives the block size. A content keyword
//!   height, minimum height or maximum height is the ratio's (patch 100).
//! - With both insets in an axis, `inset + margin + size + margin + inset` is
//!   the containing block's size: auto margins take the space left (equal
//!   shares; in the inline axis a negative share goes to the end margin alone),
//!   and an over-constrained box ignores its end inset.
//! - With one inset or none, an auto margin is zero. With none, the box sits
//!   at its static position, which the calling algorithm supplies.
//! - A box without a width is measured in the space its insets and margins
//!   leave (shrink-to-fit).
use crate::compute::common::sizing_keyword::resolve_absolute_sizing_keywords;
use crate::compute::ratio::{floors_height, Ratio};
use crate::geometry::{AbsoluteAxis, Line, Point, Rect, Size};
use crate::style::{
    AlignItemsKeyword, AlignSelf, AlignmentSafety, AvailableSpace, BoxSizing, CalcHandle, CoreStyle, Dimension,
    Direction, Overflow,
};
use crate::style_helpers::TaffyMaxContent;
#[cfg(feature = "content_size")]
use crate::compute::common::scrollable_overflow::{
    compute_scrollable_overflow_contribution, ScrollableOverflowContainer,
};
use crate::tree::{
    Layout, LayoutOutput, LayoutPartialTree, LayoutPartialTreeExt, NodeId, SizingMode, StaticAlignment, StaticPosition,
};
use crate::util::sys::f32_max;
use crate::util::{MaybeMath, MaybeResolve, ResolveOrZero};
use crate::BoxGenerationMode;

/// An absolutely positioned box's styles, resolved against its containing
/// block (`area_size`).
struct AbsoluteBox {
    /// Margins; `None` is `auto`.
    margin: Rect<Option<f32>>,
    /// Padding.
    padding: Rect<f32>,
    /// Border widths.
    border: Rect<f32>,
    /// Insets; `None` is `auto`.
    inset: Rect<Option<f32>>,
    /// The authored size, for its sizing keywords.
    size_style: Size<Dimension>,
    /// The border-box size, min and max the styles give, before the ratio.
    size: Size<Option<f32>>,
    /// See `size`.
    min_size: Size<Option<f32>>,
    /// See `size`.
    max_size: Size<Option<f32>>,
    /// Padding + border of each axis.
    padding_border_sum: Size<f32>,
    /// The preferred ratio, if usable.
    ratio: Option<Ratio>,
    /// Whether a height the ratio derives is a floor content can pass.
    floors_height: bool,
    /// EXACT PATCH 100: with a ratio, whether the minimum and the maximum
    /// height are content keywords, which the ratio resolves from the width.
    keyword_height: Line<bool>,
    /// A replaced element's insets place it, never size it (patch 17).
    is_replaced: bool,
    /// `overflow`.
    overflow: Point<Overflow>,
    /// `contain`.
    #[cfg(feature = "content_size")]
    contain: crate::style::Contain,
    /// `scrollbar-width`.
    scrollbar_width: f32,
    /// EXACT PATCH 101: self-alignment and own direction for out-of-flow sizing and placement.
    align_self: Option<AlignSelf>,
    justify_self: Option<AlignSelf>,
    direction: Direction,
}

/// Where the solver put a box: its border box in the container's coordinates,
/// and its layout's output.
struct Placed {
    /// The border box's origin.
    #[cfg_attr(not(feature = "content_size"), allow(dead_code))]
    location: Point<f32>,
    /// The border box's size.
    #[cfg_attr(not(feature = "content_size"), allow(dead_code))]
    size: Size<f32>,
    /// The output of the box's own layout.
    #[cfg_attr(not(feature = "content_size"), allow(dead_code))]
    output: LayoutOutput,
}

/// A containing block for an absolutely positioned child.
pub(crate) struct AbsoluteArea {
    /// The containing block's used dimensions.
    pub(crate) size: Size<f32>,
    /// Its origin in the container's border-box coordinates.
    pub(crate) offset: Point<f32>,
}

/// EXACT PATCH 20 (LLP 1074 T1): a container's pass over the absolutely
/// positioned boxes it is the containing block of. Its own children are
/// given by its algorithm, each with its [`StaticPosition`]; the descendants
/// whose parents are `Static` come from the tree
/// ([`LayoutPartialTree::hoisted_absolute`]).
pub(crate) struct AbsolutePass {
    /// The container's padding box less its scrollbar gutter, before native clearance.
    pub(crate) area_size: Size<f32>,
    /// That box's origin in the container's border-box coordinates.
    pub(crate) area_offset: Point<f32>,
    /// EXACT PATCH 75: native chrome clears this part of the padding box.
    pub(crate) clearance: Rect<f32>,
    /// The container's direction.
    pub(crate) direction: Direction,
    /// How the boxes are measured.
    pub(crate) sizing_mode: SizingMode,
    /// Whether the container scrolls, for the overflow its boxes add.
    #[cfg(feature = "content_size")]
    pub(crate) is_scroll_container: bool,
    /// The container's scroll-origin reversal in each physical axis.
    #[cfg(feature = "content_size")]
    pub(crate) reversed: Point<bool>,
}

impl AbsolutePass {
    /// The containing block inside native chrome (LLP 1123 D3).
    pub(crate) fn inner_area(&self) -> AbsoluteArea {
        let (size, offset) = if self.clearance == Rect::ZERO {
            (self.area_size, self.area_offset)
        } else {
            (
                (self.area_size - self.clearance.sum_axes()).map(|n| f32_max(n, 0.0)),
                Point { x: self.area_offset.x + self.clearance.left, y: self.area_offset.y + self.clearance.top },
            )
        };
        AbsoluteArea { size, offset }
    }

    /// Sizes, lays out and places one box, and returns what it adds to the
    /// container's scrollable overflow. `area` is the box's containing block
    /// where that is not the whole padding box (a grid area). `origin` is the
    /// origin of the box's parent in the container's coordinates.
    pub(crate) fn place(
        &self,
        tree: &mut impl LayoutPartialTree,
        node: NodeId,
        position: StaticPosition,
        area: Option<AbsoluteArea>,
        origin: Point<f32>,
    ) -> Rect<f32> {
        self.place_box(tree, node, position, area, origin).1
    }

    pub(crate) fn place_root(
        &self,
        tree: &mut impl LayoutPartialTree,
        node: NodeId,
        position: StaticPosition,
    ) -> (Point<f32>, Size<f32>) {
        self.place_box(tree, node, position, None, Point::ZERO).0
    }

    fn place_box(
        &self,
        tree: &mut impl LayoutPartialTree,
        node: NodeId,
        position: StaticPosition,
        area: Option<AbsoluteArea>,
        origin: Point<f32>,
    ) -> ((Point<f32>, Size<f32>), Rect<f32>) {
        let AbsoluteArea { size: area_size, offset: area_offset } = area.unwrap_or_else(|| self.inner_area());
        let style = tree.get_core_container_style(node);
        // EXACT PATCH 81: a bar's parent places it in its slot, and adds its overflow there
        if style.is_bar() {
            return ((Point::ZERO, Size::ZERO), Rect::ZERO);
        }
        let Some(absolute) = AbsoluteBox::of(&style, area_size, |val, basis| tree.calc(val, basis)) else {
            return ((Point::ZERO, Size::ZERO), Rect::ZERO);
        };
        drop(style);
        #[cfg(feature = "content_size")]
        let (overflow, contain, border) = (absolute.overflow, absolute.contain, absolute.border);
        #[cfg_attr(not(feature = "content_size"), allow(unused_variables))]
        // CSS 2.1 §10.3.7: the inset is the static position before the box is sized, so the
        // space runs from the static edge to the containing block's far edge; for a centred
        // position, twice the distance to the nearer edge (as Chrome measures it).
        let static_inline_space = match position.align.x {
            StaticAlignment::Start => area_size.width - (position.rect.left + origin.x - area_offset.x),
            StaticAlignment::End => position.rect.right + origin.x - area_offset.x,
            StaticAlignment::Center => {
                let centre = (position.rect.left + position.rect.right) / 2.0 + origin.x - area_offset.x;
                2.0 * crate::util::sys::f32_min(centre, area_size.width - centre)
            }
        };
        let placed = absolute.layout(
            tree,
            node,
            position.order,
            area_size,
            area_offset,
            self.direction,
            self.sizing_mode,
            origin,
            static_inline_space,
            |size, margin| {
                let at = position.resolve(size, margin);
                Point { x: at.x + origin.x, y: at.y + origin.y }
            },
        );

        #[cfg(feature = "content_size")]
        let overflow = {
            let location =
                Point { x: placed.location.x - self.area_offset.x, y: placed.location.y - self.area_offset.y };
            let overflow_container = ScrollableOverflowContainer {
                parent_is_scroll_container: self.is_scroll_container,
                parent_size: self.area_size,
                reversed: self.reversed,
                padding: Rect::ZERO,
                inflow: Default::default(),
            };
            compute_scrollable_overflow_contribution(
                location,
                placed.size,
                placed.output.scrollable_overflow_rect.rect(),
                border,
                overflow,
                contain,
                &overflow_container,
                None,
            )
        };
        #[cfg(not(feature = "content_size"))]
        let overflow = Rect::ZERO;
        ((placed.location, placed.size), overflow)
    }

    /// Places the descendants `node` contains that are not its children.
    pub(crate) fn place_hoisted(&self, tree: &mut impl LayoutPartialTree, node: NodeId) -> Rect<f32> {
        let mut overflow = Rect::ZERO;
        for index in 0..tree.hoisted_absolute_count(node) {
            if let Some((child, position, origin)) = tree.hoisted_absolute(node, index) {
                overflow = overflow.union(self.place(tree, child, position, None, origin));
            }
        }
        overflow
    }

    /// Places `position: fixed` descendants hoisted to the layout root `node`
    /// (LLP 1083.001). Viewport-fixed boxes never add to scrollable overflow.
    pub(crate) fn place_hoisted_fixed(&self, tree: &mut impl LayoutPartialTree, node: NodeId) {
        for index in 0..tree.hoisted_fixed_count(node) {
            if let Some((child, position, origin)) = tree.hoisted_fixed(node, index) {
                let _ = self.place(tree, child, position, None, origin);
            }
        }
    }
}

impl AbsoluteBox {
    /// The styles of a child that generates a box, resolved against `area_size`.
    /// `None` for `display: none`.
    fn of(
        style: &impl CoreStyle,
        area_size: Size<f32>,
        calc: impl Fn(CalcHandle, f32) -> f32 + Copy,
    ) -> Option<Self> {
        if style.box_generation_mode() == BoxGenerationMode::None {
            return None;
        }
        let padding = style.padding().resolve_or_zero(Some(area_size.width), calc);
        let border = style.border().resolve_or_zero(Some(area_size.width), calc);
        let padding_border_sum = (padding + border).sum_axes();
        let box_sizing_adjustment =
            if style.box_sizing() == BoxSizing::ContentBox { padding_border_sum } else { Size::ZERO };
        let inset = style.inset();
        let min_size = crate::compute::content_min(
            style.min_size().maybe_resolve(area_size, calc).maybe_add(box_sizing_adjustment),
            &style,
            padding_border_sum,
        );
        let ratio = Ratio::of(style, padding_border_sum);
        let keyword_height = Line {
            start: ratio.is_some() && super::sizing_keyword::is_content_keyword(style.min_size().height),
            end: ratio.is_some() && super::sizing_keyword::is_content_keyword(style.max_size().height),
        };
        Some(Self {
            margin: style.margin().map(|margin| margin.resolve_to_option(area_size.width, calc)),
            padding,
            border,
            inset: Rect {
                left: inset.left.maybe_resolve(area_size.width, calc),
                right: inset.right.maybe_resolve(area_size.width, calc),
                top: inset.top.maybe_resolve(area_size.height, calc),
                bottom: inset.bottom.maybe_resolve(area_size.height, calc),
            },
            size_style: style.size(),
            size: style.size().maybe_resolve(area_size, calc).maybe_add(box_sizing_adjustment),
            min_size,
            max_size: style.max_size().maybe_resolve(area_size, calc).maybe_add(box_sizing_adjustment),
            padding_border_sum,
            ratio,
            // EXACT PATCH 100: a content keyword minimum or maximum height holds the height
            // at the ratio's, as a definite limit would.
            floors_height: floors_height(style, min_size.height) && !keyword_height.start && !keyword_height.end,
            keyword_height,
            is_replaced: style.is_compressible_replaced(),
            overflow: style.overflow(),
            #[cfg(feature = "content_size")]
            contain: style.contain(),
            scrollbar_width: style.scrollbar_width(),
            align_self: style.absolute_align_self(),
            justify_self: style.absolute_justify_self(),
            direction: style.direction(),
        })
    }

    /// EXACT PATCH 100: sets the height limits `keyword` names in `min` and `max` to the
    /// height the ratio gives `width`, clamped by their width limits.
    fn keyword_height_limits(
        keyword: Line<bool>,
        ratio: Ratio,
        width: f32,
        min: &mut Size<Option<f32>>,
        max: &mut Size<Option<f32>>,
    ) {
        let height = ratio.height(width.maybe_clamp(min.width, max.width));
        if keyword.start {
            min.height = Some(height);
        }
        if keyword.end {
            max.height = Some(height);
        }
    }

    /// Sizes the box, lays it out, places it in its containing block (`area_size`
    /// at `area_offset` in the container's coordinates) and writes its layout.
    ///
    /// `static_position` gives the border box's origin, in the container's
    /// coordinates, for an axis with neither inset: it is given the box's size
    /// and its margins with `auto` as zero. `origin` is the origin of the box's
    /// parent in the container's coordinates (zero for the container's own
    /// child): a layout's location is relative to the parent.
    #[allow(clippy::too_many_arguments)]
    fn layout(
        mut self,
        tree: &mut impl LayoutPartialTree,
        node: NodeId,
        order: u32,
        area_size: Size<f32>,
        area_offset: Point<f32>,
        direction: Direction,
        sizing_mode: SizingMode,
        origin: Point<f32>,
        static_inline_space: f32,
        static_position: impl FnOnce(Size<f32>, Rect<f32>) -> Point<f32>,
    ) -> Placed {
        let Self { margin, inset, .. } = self;
        let non_auto_margin = margin.map(|m| m.unwrap_or(0.0));
        // What a `stretch` size fills: the inset-modified containing block less the margins.
        // EXACT PATCH 100: the block is floored at zero before the margins come off it (CSS
        // Position 3 §4.1), so a negative margin widens a box whose insets cross, as
        // `solve_axis` places it.
        let stretch_size = Size {
            width: f32_max(area_size.width - inset.left.unwrap_or(0.0) - inset.right.unwrap_or(0.0), 0.0)
                - non_auto_margin.horizontal_axis_sum(),
            height: f32_max(area_size.height - inset.top.unwrap_or(0.0) - inset.bottom.unwrap_or(0.0), 0.0)
                - non_auto_margin.vertical_axis_sum(),
        }
        .map(|space| f32_max(space, 0.0));
        // The space the insets and margins leave: what an auto size fills with both insets, and
        // what a box without them is measured in.
        let inset_space = Size {
            width: if inset.left.is_none() && inset.right.is_none() {
                f32_max(static_inline_space - non_auto_margin.horizontal_axis_sum(), 0.0)
            } else {
                stretch_size.width
            },
            height: stretch_size.height,
        };
        // EXACT PATCH 100: with a ratio, a content keyword height is the height the width
        // transfers, which content can pass, as an automatic height's is (CSS Sizing 4 §5.1):
        // it is neither measured before the width nor stretched between the insets.
        let ratio_height =
            self.ratio.is_some() && super::sizing_keyword::is_content_keyword(self.size_style.height);
        let size_style = Size {
            width: self.size_style.width,
            height: if ratio_height { Dimension::auto() } else { self.size_style.height },
        };
        // EXACT PATCH 101: explicit self-alignment between both insets opts out of
        // implicit stretch for non-`stretch` keywords and forces stretch for `stretch`
        // (CSS Position 3 §5.1).
        let explicit_align = |a: Option<AlignSelf>| a.filter(|a| a.keyword != AlignItemsKeyword::Normal);
        let align_x = explicit_align(self.justify_self);
        let align_y = explicit_align(self.align_self);
        let stretch_x = align_x.is_some_and(|a| a.keyword == AlignItemsKeyword::Stretch);
        let stretch_y = align_y.is_some_and(|a| a.keyword == AlignItemsKeyword::Stretch);
        let between_insets = Size {
            width: (inset.left.is_some()
                && inset.right.is_some()
                && (stretch_x || (align_x.is_none() && !self.is_replaced)))
            .then_some(inset_space.width),
            height: (inset.top.is_some()
                && inset.bottom.is_some()
                && (stretch_y || (align_y.is_none() && !self.is_replaced && !ratio_height)))
            .then_some(inset_space.height),
        };
        let parent_size = area_size.map(Some);
        // EXACT PATCH 78: keyword bounds, which resolve to none as lengths; `fit-content`
        // against the space the insets and margins leave. EXACT PATCH 100: measured, as
        // the shrink-to-fit width below is, at the height both insets stretch an automatic
        // one to, which a ratio transfers.
        let stretched_height = (self.size.height)
            .or(between_insets.height.filter(|_| size_style.height.is_auto()))
            .map(|height| {
                height.maybe_clamp(self.min_size.height, self.max_size.height).max(self.padding_border_sum.height)
            });
        let (mut keyword_min, mut keyword_max) = super::sizing_keyword::keyword_bounds(
            tree,
            node,
            parent_size,
            Size { width: self.size.width, height: stretched_height },
            AvailableSpace::Definite(inset_space.width),
        );
        // EXACT PATCH 100: with a ratio, a content keyword minimum or maximum height is the
        // ratio's height from the width (CSS Sizing 4 §5.1), resolved below once the width is
        // known; until then it bounds nothing, nor transfers into the width.
        if self.ratio.is_some() {
            (keyword_min.height, keyword_max.height) = (None, None);
        }
        self.min_size = self.min_size.or(keyword_min);
        self.max_size = self.max_size.or(keyword_max);

        if let Some(min) = crate::compute::ratio::minimum_ratio_width(tree, node, parent_size, None) {
            self.min_size.width = Some(min).maybe_max(self.min_size.width);
        }
        let mut given = self.size;
        if stretch_x && inset.left.is_some() && inset.right.is_some() && size_style.width.is_auto() {
            given.width = Some(stretch_size.width);
        }
        if stretch_y && inset.top.is_some() && inset.bottom.is_some() && self.size_style.height.is_auto() {
            given.height = Some(stretch_size.height);
        }
        if size_style.width.is_sizing_keyword() || size_style.height.is_sizing_keyword() {
            resolve_absolute_sizing_keywords(
                tree,
                node,
                &mut given,
                size_style,
                area_size,
                stretch_size,
                stretched_height,
                sizing_mode,
            );
        }

        // CSS shrink-to-fit clamps available width between the intrinsic
        // widths; a wrapped leaf's measured ink width is not its used width.
        if given.width.is_none()
            && (self.ratio.is_none() || (given.height.is_none() && between_insets.height.is_none()))
            && between_insets.width.is_none() && !self.is_replaced {
            // EXACT PATCH 40: a definite height sizes stretched flex items during
            // the intrinsic width probe. Height bounds alone do not make it definite.
            let height = given.height.or(between_insets.height).map(|height| {
                height.maybe_clamp(self.min_size.height, self.max_size.height).max(self.padding_border_sum.height)
            });
            given.width = Some(super::fit_content_width(
                tree, node, Size { width: None, height }, Size { width: true, height: true },
                parent_size, inset_space.width, sizing_mode,
            ));
        }

        let (size, min_size, max_size) = match self.ratio {
            None => (given.or(between_insets), self.min_size, self.max_size),
            Some(ratio) => {
                let keyword_height = self.keyword_height.start || self.keyword_height.end;
                // EXACT PATCH 100: a replaced element's content keyword height is its height
                // at an automatic one: the ratio's from its given or natural width, clamped.
                if self.is_replaced && keyword_height {
                    let width = given.width.unwrap_or_else(|| {
                        tree.measure_child_size(
                            node,
                            Size::NONE,
                            parent_size,
                            Size::MAX_CONTENT,
                            SizingMode::ContentSize,
                            AbsoluteAxis::Horizontal,
                            Line::FALSE,
                        )
                    });
                    let keyword = self.keyword_height;
                    Self::keyword_height_limits(keyword, ratio, width, &mut self.min_size, &mut self.max_size);
                }
                if given.width.is_none() && given.height.is_none() {
                    // An automatic size takes the limits the ratio transfers from the other axis.
                    let (_, min, max) = ratio.resolve(given, self.min_size, self.max_size, false);
                    if let Some(width) = between_insets.width {
                        given.width = Some(width.maybe_clamp(min.width, max.width));
                    } else if let Some(height) = between_insets.height {
                        // EXACT PATCH 100: the stretched height gives the width, at least the
                        // automatic minimum's, and the ratio gives the height back from that
                        // width, which content can pass as an automatic height's can (CSS
                        // Position 3 §5.1, CSS Sizing 4 §5.2).
                        let height = height.maybe_clamp(min.height, max.height);
                        let width = crate::compute::ratio::minimum_ratio_width(tree, node, parent_size, Some(height))
                            .unwrap_or_else(|| ratio.width(height));
                        given.width = Some(width.maybe_clamp(min.width, max.width));
                    } else if !self.is_replaced {
                        // Shrink-to-fit inline size first; the ratio gives the block size from it.
                        let width = tree.measure_child_size(
                            node,
                            Size::NONE,
                            parent_size,
                            Size {
                                width: AvailableSpace::Definite(inset_space.width.maybe_clamp(min.width, max.width)),
                                height: AvailableSpace::Definite(inset_space.height),
                            },
                            sizing_mode,
                            AbsoluteAxis::Horizontal,
                            Line::FALSE,
                        );
                        given.width = Some(width.maybe_clamp(min.width, max.width));
                    }
                }
                let (size, mut min, mut max) = ratio.resolve(given, self.min_size, self.max_size, self.floors_height);
                // EXACT PATCH 100: anything else's is the ratio's from its used width.
                if !self.is_replaced && keyword_height {
                    let width = size.width.expect("the ratio gives a non-replaced box its width");
                    Self::keyword_height_limits(self.keyword_height, ratio, width, &mut min, &mut max);
                }
                (size, min, max)
            }
        };
        let min_size = min_size.or(self.padding_border_sum.map(Some)).maybe_max(self.padding_border_sum);
        let known_dimensions = size.maybe_clamp(min_size, max_size);
        let available_space = Size {
            width: AvailableSpace::Definite(inset_space.width.maybe_clamp(min_size.width, max_size.width)),
            height: AvailableSpace::Definite(inset_space.height.maybe_clamp(min_size.height, max_size.height)),
        };

        let final_size = match (known_dimensions.width, known_dimensions.height) {
            (Some(width), Some(height)) => Size { width, height },
            _ => {
                let measured_size = tree.measure_child_size_both(
                    node,
                    known_dimensions,
                    parent_size,
                    available_space,
                    sizing_mode,
                    Line::FALSE,
                );
                known_dimensions.unwrap_or(measured_size)
            }
        }
        .maybe_clamp(min_size, max_size);

        let output = tree.perform_child_layout(
            node,
            final_size.map(Some),
            parent_size,
            available_space,
            sizing_mode,
            Line::FALSE,
        );

        let x = solve_axis(
            area_size.width,
            Line { start: inset.left, end: inset.right },
            final_size.width,
            Line { start: margin.left, end: margin.right },
            true,
            direction.is_rtl(),
            self.direction.is_rtl(),
            align_x,
        );
        let y = solve_axis(
            area_size.height,
            Line { start: inset.top, end: inset.bottom },
            final_size.height,
            Line { start: margin.top, end: margin.bottom },
            false,
            false,
            false,
            align_y,
        );
        let static_position =
            if x.is_none() || y.is_none() { static_position(final_size, non_auto_margin) } else { Point::ZERO };
        let (x, x_margin) = match x {
            Some((offset, margin)) => (area_offset.x + offset, margin),
            None => (static_position.x, Line { start: non_auto_margin.left, end: non_auto_margin.right }),
        };
        let (y, y_margin) = match y {
            Some((offset, margin)) => (area_offset.y + offset, margin),
            None => (static_position.y, Line { start: non_auto_margin.top, end: non_auto_margin.bottom }),
        };
        let location = Point { x, y };

        // Note: axis intentionally switched here as scrollbars take up space in the opposite axis
        // to the axis in which scrolling is enabled.
        let scrollbar_size = Size {
            width: if self.overflow.y == Overflow::Scroll { self.scrollbar_width } else { 0.0 },
            height: if self.overflow.x == Overflow::Scroll { self.scrollbar_width } else { 0.0 },
        };
        tree.set_unrounded_layout(
            node,
            &Layout {
                order,
                size: final_size,
                #[cfg(feature = "content_size")]
                scrollable_overflow_rect: output.scrollable_overflow_rect,
                scrollbar_size,
                location: Point { x: location.x - origin.x, y: location.y - origin.y },
                padding: self.padding,
                border: self.border,
                margin: Rect { left: x_margin.start, right: x_margin.end, top: y_margin.start, bottom: y_margin.end },
            },
        );

        Placed { location, size: final_size, output }
    }
}

/// One axis of CSS 2.1 §10.3.7 / §10.6.4 and CSS Position 3 §4.1 / §4.4 for a
/// box whose size is known: its offset from the containing block's start edge
/// and its used margins, or `None` when neither inset is set (the static position).
#[allow(clippy::too_many_arguments)]
fn solve_axis(
    area: f32,
    inset: Line<Option<f32>>,
    size: f32,
    margin: Line<Option<f32>>,
    inline: bool,
    rtl: bool,
    child_rtl: bool,
    alignment: Option<AlignSelf>,
) -> Option<(f32, Line<f32>)> {
    let non_auto = Line { start: margin.start.unwrap_or(0.0), end: margin.end.unwrap_or(0.0) };
    match (inset.start, inset.end) {
        (Some(start), Some(end)) => {
            // EXACT PATCH 86: an inset-modified containing block is never negative: the
            // inset that gives way is reduced to bring it to zero (CSS Position 3 §4.1),
            // so the auto margins share only what the box itself leaves of it.
            let (imcb_lo, imcb_hi) = if rtl {
                let hi = area - end;
                (start.min(hi), hi)
            } else {
                (start, (area - end).max(start))
            };
            let free_space = (imcb_hi - imcb_lo) - size - non_auto.start - non_auto.end;
            let margin = match (margin.start, margin.end) {
                (None, None) if inline && free_space < 0.0 => {
                    if rtl {
                        Line { start: free_space, end: 0.0 }
                    } else {
                        Line { start: 0.0, end: free_space }
                    }
                }
                (None, None) => Line { start: free_space / 2.0, end: free_space / 2.0 },
                (None, Some(end)) => Line { start: free_space, end },
                (Some(start), None) => Line { start, end: free_space },
                (Some(m_start), Some(m_end)) => {
                    // EXACT PATCH 101: explicit self-alignment places non-auto-margin boxes
                    // inside the inset-modified containing block (CSS Position 3 §4.1, §4.4;
                    // CSS Box Alignment 3 §5.3).
                    if let Some(align) = alignment {
                        let mut kw = match align.keyword {
                            AlignItemsKeyword::SelfStart if inline && child_rtl != rtl => AlignItemsKeyword::End,
                            AlignItemsKeyword::SelfStart => AlignItemsKeyword::Start,
                            AlignItemsKeyword::SelfEnd if inline && child_rtl != rtl => AlignItemsKeyword::Start,
                            AlignItemsKeyword::SelfEnd => AlignItemsKeyword::End,
                            AlignItemsKeyword::Left if inline => {
                                if rtl { AlignItemsKeyword::End } else { AlignItemsKeyword::Start }
                            }
                            AlignItemsKeyword::Right if inline => {
                                if rtl { AlignItemsKeyword::Start } else { AlignItemsKeyword::End }
                            }
                            AlignItemsKeyword::Left | AlignItemsKeyword::Right => AlignItemsKeyword::Start,
                            other => other,
                        };
                        if align.safety == AlignmentSafety::Safe && free_space < 0.0 {
                            kw = AlignItemsKeyword::Start;
                        }
                        let mut offset = match kw {
                            AlignItemsKeyword::End | AlignItemsKeyword::FlexEnd => {
                                if rtl { imcb_lo + m_start } else { imcb_hi - m_end - size }
                            }
                            AlignItemsKeyword::Center => imcb_lo + m_start + free_space / 2.0,
                            _ => {
                                if rtl { imcb_hi - m_end - size } else { imcb_lo + m_start }
                            }
                        };
                        if align.safety == AlignmentSafety::Default {
                            let lo = imcb_lo.min(0.0) + m_start;
                            let hi = imcb_hi.max(area) - m_end - size;
                            offset = if rtl { offset.max(lo).min(hi) } else { offset.min(hi).max(lo) };
                        }
                        return Some((offset, Line { start: m_start, end: m_end }));
                    }
                    Line { start: m_start, end: m_end }
                }
            };
            // Over-constrained: the end inset gives way (the start inset, in an RTL inline axis).
            let offset = if rtl { area - end - size - margin.end } else { start + margin.start };
            Some((offset, margin))
        }
        (Some(start), None) => Some((start + non_auto.start, non_auto)),
        (None, Some(end)) => Some((area - end - size - non_auto.end, non_auto)),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::AlignSelf;

    #[test]
    fn solve_axis_respects_safe_unsafe_and_default_alignment_safety() {
        let inset = Line { start: Some(10.0), end: Some(580.0) };
        let margin = Line { start: Some(0.0), end: Some(0.0) };
        // Default safety shifts overflowing `end` back to container edge 0.
        assert_eq!(solve_axis(600.0, inset, 80.0, margin, false, false, false, Some(AlignSelf::END)).unwrap().0, 0.0);
        // `unsafe end` stays at `imcb_hi - size = 20 - 80 = -60`.
        assert_eq!(
            solve_axis(
                600.0,
                inset,
                80.0,
                margin,
                false,
                false,
                false,
                Some(AlignSelf::END.with_safety(AlignmentSafety::Unsafe)),
            )
            .unwrap()
            .0,
            -60.0
        );
        // `safe end` falls back to `imcb_lo = 10`.
        assert_eq!(
            solve_axis(600.0, inset, 80.0, margin, false, false, false, Some(AlignSelf::SAFE_END)).unwrap().0,
            10.0
        );
    }
}
