//! Layout-model helpers for [`super::safe_area_readers`] (`lower-value-moves-reader`).

use super::super::width::last;
use super::super::BOXES;
use super::{has_own_incoming_var, parse_vars, Capture, OwnDecl};
use crate::overflow::Overflow;
use contract_syntax::{Attr, Expr};
use exact_kernel::style::env::{Edge, Side};
use exact_kernel::style::safe_area_properties::is_author_name;
use exact_kernel::style::sides as box_sides;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Axis {
    X,
    Y,
}

impl Axis {
    pub(super) fn of_side(side: Side) -> Self {
        match side {
            Side::Top | Side::Bottom => Axis::Y,
            Side::Left | Side::Right | Side::Start | Side::End => Axis::X,
        }
    }

    pub(super) fn of_edge(edge: Edge) -> Self {
        match edge {
            Edge::Top | Edge::Bottom => Axis::Y,
            Edge::Left | Edge::Right => Axis::X,
        }
    }

    pub(super) fn word(self) -> &'static str {
        match self {
            Axis::X => "horizontally",
            Axis::Y => "vertically",
        }
    }
}

/// How an element is sized on one axis, as far as lowering can prove.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AxisSize {
    Definite,
    ContentSized,
    Unknown,
}

/// Classification of an element's `width` or `height` declaration.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DimKind {
    /// Unwritten, `auto`, `initial`, `unset`, or cyclic percentage.
    Auto,
    /// Explicit `fit-content`, `min-content`, or `max-content`.
    ContentKeyword,
    /// Definite length, resolved percentage, or out-of-flow inset pair.
    Definite,
    /// Computed, unresolved percentage, or reads an incoming observation.
    Unknown,
}

/// Alignment of children along one axis, keeping flex-relative keywords
/// distinct from logical/physical keywords (CSS Box Alignment 3 §5.2).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Align {
    FlexStart,
    FlexEnd,
    Start,
    End,
    Left,
    Right,
    Stretch,
    Center,
    Unknown,
}

impl Align {
    /// Resolve `self` to a movement reason on `axis`. `reverse` flips ONLY
    /// `FlexStart` / `FlexEnd` (for `row-reverse`, `column-reverse`, `wrap-reverse`).
    pub(super) fn moves_reader(
        self,
        axis: Axis,
        reverse: bool,
        rtl: Option<bool>,
    ) -> Option<&'static str> {
        let effective = if reverse {
            match self {
                Align::FlexStart => Align::FlexEnd,
                Align::FlexEnd => Align::FlexStart,
                other => other,
            }
        } else {
            self
        };
        match effective {
            Align::Center => Some("centred"),
            Align::FlexEnd | Align::End => Some("end-aligned"),
            Align::Right if axis == Axis::X => match rtl {
                Some(false) => Some("end-aligned"),
                _ => None,
            },
            Align::Left if axis == Axis::X => match rtl {
                Some(true) => Some("end-aligned"),
                _ => None,
            },
            _ => None,
        }
    }

    fn is_non_stretch(self) -> bool {
        !matches!(self, Align::Stretch | Align::Unknown)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FlexWrap {
    NoWrap,
    Wrap,
    WrapReverse,
    Unknown,
}

/// How the immediate parent lays out its in-flow children.
#[derive(Clone, Copy)]
pub(super) enum ParentBox {
    Viewport,
    Block {
        x: AxisSize,
        y: AxisSize,
        justify_items: Align,
        align_content: Align,
    },
    Flex {
        horizontal: bool,
        reverse: bool,
        wrap: FlexWrap,
        x: AxisSize,
        y: AxisSize,
        justify_content: Align,
        align_items: Align,
        align_content: Align,
    },
    Grid {
        x: AxisSize,
        y: AxisSize,
        align_items: Align,
        align_content: Align,
        justify_items: Align,
        justify_content: Align,
    },
    Unknown,
}

impl ParentBox {
    pub(super) fn axis_size(self, axis: Axis) -> AxisSize {
        match (self, axis) {
            (ParentBox::Viewport, _) => AxisSize::Definite,
            (
                ParentBox::Block { x, .. } | ParentBox::Flex { x, .. } | ParentBox::Grid { x, .. },
                Axis::X,
            ) => x,
            (
                ParentBox::Block { y, .. } | ParentBox::Flex { y, .. } | ParentBox::Grid { y, .. },
                Axis::Y,
            ) => y,
            (ParentBox::Unknown, _) => AxisSize::Unknown,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pos {
    Static,
    Relative,
    Sticky,
    Absolute,
    Fixed,
    Unknown,
}

impl Pos {
    /// Whether `top`/`right`/`bottom`/`left`/`inset` move the box in layout.
    /// `sticky` insets are scroll-time thresholds only (`kernel/src/style.rs`).
    pub(super) fn inset_moves_layout(self) -> bool {
        matches!(self, Pos::Relative | Pos::Absolute | Pos::Fixed)
    }
}

pub(super) fn effective_position(top_layer: bool, all: &[&Attr]) -> Pos {
    match word_lower(all, "position").as_str() {
        Some(None) => {
            if top_layer {
                Pos::Absolute
            } else {
                Pos::Static
            }
        }
        Some(Some("static" | "initial" | "unset")) => Pos::Static,
        Some(Some("relative")) => Pos::Relative,
        Some(Some("sticky")) => Pos::Sticky,
        Some(Some("absolute")) => Pos::Absolute,
        Some(Some("fixed")) => Pos::Fixed,
        _ => Pos::Unknown,
    }
}

/// `-exact-safe-area-bar` parsed for an element.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BarEdge {
    None,
    Edge(Side),
    Computed,
}

pub(super) fn bar_edge(all: &[&Attr]) -> BarEdge {
    match word_lower(all, "-exact-safe-area-bar").as_str() {
        Some(None | Some("none" | "initial" | "unset")) => BarEdge::None,
        Some(Some(val)) => val
            .split_whitespace()
            .next()
            .and_then(Side::from_name)
            .map_or(BarEdge::None, BarEdge::Edge),
        None => BarEdge::Computed,
    }
}

/// Route-level sizing metadata (LLP 1123 D2, D7, D15).
#[derive(Clone, Copy, Default)]
pub(super) struct RouteInfo {
    pub(super) is_route: bool,
    pub(super) fitted_y: bool,
    pub(super) width_follows_preferred: bool,
    pub(super) definite_x: bool,
    pub(super) definite_y: bool,
}

pub(super) fn route_info(is_route: bool, attrs: &[Attr]) -> RouteInfo {
    if !is_route {
        return RouteInfo::default();
    }
    let pres = literal_lower(attrs, "navigationPresentation");
    let is_popover = pres.as_deref() == Some("popover");
    let computed_pres = computed_attr(attrs, "navigationPresentation");
    let detent = literal_lower(attrs, "navigationDetent");
    let sizing = literal_lower(attrs, "navigationSizing");
    let fitted_y = sizing.as_deref() == Some("fitted")
        || detent
            .as_deref()
            .is_some_and(|d| d.split_whitespace().any(|w| w == "fit-content"));
    let computed_detent = computed_attr(attrs, "navigationDetent");
    let computed_sizing = computed_attr(attrs, "navigationSizing");
    let width_follows = literal_lower(attrs, "navigationWidthFollowsPreferredContentSize")
        .as_deref()
        == Some("true");
    let computed_width_follows = computed_attr(attrs, "navigationWidthFollowsPreferredContentSize");

    let definite_x = !is_popover && !computed_pres && !width_follows && !computed_width_follows;
    let definite_y =
        !is_popover && !computed_pres && !fitted_y && !computed_detent && !computed_sizing;
    RouteInfo {
        is_route: true,
        fitted_y,
        width_follows_preferred: width_follows,
        definite_x,
        definite_y,
    }
}

fn default_overflow_y(tag: &str) -> &'static str {
    if matches!(tag, "scroll" | "list") {
        "scroll"
    } else {
        "visible"
    }
}

/// Exact CSS Overflow 3 §3.1 vertical-scroll check via `crate::overflow::Overflow`.
pub(super) fn is_vertical_scroller(tag: &str, all: &[&Attr]) -> bool {
    Overflow::of(all.iter().copied(), default_overflow_y(tag)).scrolls_y() == Some(true)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum InsetState {
    Auto,
    Definite,
    Unknown,
}

pub(super) struct BoxInfo {
    pub(super) position: Pos,
    pub(super) abs_or_fixed: bool,
    pub(super) out_of_flow: bool,
    pub(super) route_content_x: bool,
    pub(super) route_content_y: bool,
    pub(super) is_bar: bool,
    pub(super) bar: BarEdge,
    pub(super) certainly_content_box: bool,
    pub(super) width_dim: DimKind,
    pub(super) height_dim: DimKind,
    /// Out-of-flow (`absolute`/`fixed`) with both insets definite and `auto`
    /// dimension (CSS 2 §10.6.4): border box is fixed to insets regardless of
    /// `box-sizing` and auto margins resolve to 0.
    pub(super) sized_by_insets_x: bool,
    pub(super) sized_by_insets_y: bool,
    pub(super) fills_parent_x: bool,
    pub(super) fills_parent_y: bool,
    pub(super) parent_x: AxisSize,
    pub(super) parent_y: AxisSize,
    pub(super) auto_margins: [Option<bool>; 4],
    pub(super) insets: [InsetState; 4],
    pub(super) align_self: Option<Align>,
}

impl BoxInfo {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        tag: &str,
        all: &[&Attr],
        position: Pos,
        top_layer: bool,
        route: RouteInfo,
        is_bar: bool,
        bar: BarEdge,
        parent: ParentBox,
        own_decls: &BTreeMap<String, OwnDecl>,
        ancestors: &BTreeMap<String, Capture>,
        rtl: Option<bool>,
    ) -> Self {
        let abs_or_fixed = matches!(position, Pos::Absolute | Pos::Fixed);
        let out_of_flow = top_layer || route.is_route || abs_or_fixed;
        let route_content_x = route.is_route && route.width_follows_preferred;
        let route_content_y = route.is_route && route.fitted_y;
        let certainly_content_box = match word_lower(all, "box-sizing").as_str() {
            Some(None) => !matches!(tag, "input" | "progress" | "select" | "table" | "td" | "th"),
            Some(Some("content-box" | "initial" | "unset")) => true,
            _ => false,
        };
        let align_self = parse_align_self(all);
        let auto_margins = effective_auto_margins(all, rtl);
        let insets = effective_insets(all, rtl);
        let (parent_x, parent_y) = if route.is_route {
            let rx = if route.definite_x {
                AxisSize::Definite
            } else if route.width_follows_preferred {
                AxisSize::ContentSized
            } else {
                AxisSize::Unknown
            };
            let ry = if route.fitted_y {
                AxisSize::ContentSized
            } else if route.definite_y {
                AxisSize::Definite
            } else {
                AxisSize::Unknown
            };
            (rx, ry)
        } else if out_of_flow {
            (AxisSize::Definite, AxisSize::Definite)
        } else {
            (parent.axis_size(Axis::X), parent.axis_size(Axis::Y))
        };

        let both_x = insets[3] == InsetState::Definite && insets[1] == InsetState::Definite;
        let both_y = insets[0] == InsetState::Definite && insets[2] == InsetState::Definite;
        let raw_w = raw_dim(all, "width", parent_x, own_decls, ancestors);
        let raw_h = raw_dim(all, "height", parent_y, own_decls, ancestors);

        // In the kernel (`block.rs`), a fitted/content-sized route axis clears
        // `top`/`bottom` (or `left`/`right`) via `unplaced`, and non-absolute/fixed
        // elements never size from insets.
        let sized_by_insets_x =
            abs_or_fixed && !route_content_x && both_x && raw_w == DimKind::Auto;
        let sized_by_insets_y =
            abs_or_fixed && !route_content_y && both_y && raw_h == DimKind::Auto;
        let mut width_dim = if sized_by_insets_x {
            DimKind::Definite
        } else {
            raw_w
        };
        let mut height_dim = if sized_by_insets_y {
            DimKind::Definite
        } else {
            raw_h
        };

        let mut flex_fills_x = false;
        let mut flex_fills_y = false;
        if !out_of_flow && !is_bar {
            if let ParentBox::Flex { horizontal, .. } = parent {
                let main_parent = if horizontal { parent_x } else { parent_y };
                let (grow, basis_dim) = flex_main_props(all, main_parent, own_decls, ancestors);
                let min_prop = if horizontal {
                    "min-width"
                } else {
                    "min-height"
                };
                let min_bounded = flex_min_is_zero(all, min_prop)
                    || Overflow::of(all.iter().copied(), default_overflow_y(tag))
                        .clips_or_scrolls(horizontal);
                let main_auto =
                    has_auto_margin(auto_margins, if horizontal { Axis::X } else { Axis::Y });
                let main_dim = if horizontal {
                    &mut width_dim
                } else {
                    &mut height_dim
                };
                if grow.is_some_and(|g| g > 0.0)
                    && basis_dim == DimKind::Definite
                    && min_bounded
                    && !main_auto
                {
                    if horizontal {
                        flex_fills_x = true;
                    } else {
                        flex_fills_y = true;
                    }
                } else if grow == Some(0.0) && basis_dim == DimKind::Definite {
                    *main_dim = if min_bounded {
                        DimKind::Definite
                    } else {
                        DimKind::Unknown
                    };
                } else if basis_dim == DimKind::ContentKeyword {
                    *main_dim = DimKind::ContentKeyword;
                } else if (grow.is_none() || basis_dim == DimKind::Unknown)
                    && *main_dim == DimKind::Auto
                {
                    *main_dim = DimKind::Unknown;
                }
            }
        }

        let fills_parent_x = if is_bar {
            bar_fills_axis(bar, Axis::X, rtl, align_self, auto_margins)
                && width_dim == DimKind::Auto
        } else {
            !out_of_flow
                && (flex_fills_x
                    || (width_dim == DimKind::Auto
                        && fills_parent_on_x(tag, all, parent, align_self, auto_margins)))
        };
        let fills_parent_y = if is_bar {
            bar_fills_axis(bar, Axis::Y, rtl, align_self, auto_margins)
                && height_dim == DimKind::Auto
        } else {
            !out_of_flow
                && (flex_fills_y
                    || (height_dim == DimKind::Auto
                        && fills_parent_on_y(parent, align_self, auto_margins)))
        };

        Self {
            position,
            abs_or_fixed,
            out_of_flow,
            route_content_x,
            route_content_y,
            is_bar,
            bar,
            certainly_content_box,
            width_dim,
            height_dim,
            sized_by_insets_x,
            sized_by_insets_y,
            fills_parent_x,
            fills_parent_y,
            parent_x,
            parent_y,
            auto_margins,
            insets,
            align_self,
        }
    }

    pub(super) fn fixed_by_parent(&self, axis: Axis) -> bool {
        match axis {
            Axis::X => self.fills_parent_x && self.parent_x != AxisSize::ContentSized,
            Axis::Y => self.fills_parent_y && self.parent_y != AxisSize::ContentSized,
        }
    }

    fn grid_may_stretch(&self, axis: Axis, dim: DimKind, parent: ParentBox) -> bool {
        if self.out_of_flow || self.is_bar || dim != DimKind::Auto {
            return false;
        }
        if let ParentBox::Grid {
            align_items,
            justify_items,
            ..
        } = parent
        {
            match axis {
                Axis::Y => !self.align_self.unwrap_or(align_items).is_non_stretch(),
                Axis::X => !justify_items.is_non_stretch(),
            }
        } else {
            false
        }
    }

    pub(super) fn padding_changes_size(&self, axis: Axis, parent: ParentBox) -> bool {
        let (dim, sized_by_insets) = match axis {
            Axis::X => (self.width_dim, self.sized_by_insets_x),
            Axis::Y => (self.height_dim, self.sized_by_insets_y),
        };
        if sized_by_insets || self.grid_may_stretch(axis, dim, parent) || self.fixed_by_parent(axis)
        {
            return false;
        }
        match dim {
            DimKind::Auto | DimKind::ContentKeyword => true,
            DimKind::Definite => self.certainly_content_box,
            DimKind::Unknown => false,
        }
    }

    pub(super) fn is_auto_size(&self, axis: Axis, parent: ParentBox) -> bool {
        let dim = match axis {
            Axis::X => self.width_dim,
            Axis::Y => self.height_dim,
        };
        matches!(dim, DimKind::Auto | DimKind::ContentKeyword)
            && !self.fixed_by_parent(axis)
            && !self.grid_may_stretch(axis, dim, parent)
    }
}

fn bar_fills_axis(
    bar: BarEdge,
    axis: Axis,
    rtl: Option<bool>,
    align_self: Option<Align>,
    auto_margins: [Option<bool>; 4],
) -> bool {
    let BarEdge::Edge(side) = bar else {
        return false;
    };
    let bar_axis = Axis::of_side(side);
    if bar_axis == axis {
        // Depth across the bar's edge is content-sized unless explicit length.
        return false;
    }
    let _ = rtl;
    !has_auto_margin(auto_margins, axis) && align_self.unwrap_or(Align::Stretch) == Align::Stretch
}

pub(super) fn side_to_edge(side: Side, rtl: Option<bool>) -> Option<Edge> {
    match side {
        Side::Top => Some(Edge::Top),
        Side::Right => Some(Edge::Right),
        Side::Bottom => Some(Edge::Bottom),
        Side::Left => Some(Edge::Left),
        Side::Start | Side::End => rtl.map(|is_rtl| side.edge(is_rtl)),
    }
}

pub(super) fn alignment_on_axis(
    info: &BoxInfo,
    parent: ParentBox,
    axis: Axis,
    side: Side,
    rtl: Option<bool>,
    parent_rtl: Option<bool>,
) -> Option<&'static str> {
    // A bar is laid out in its own anonymous slot (LLP 1123 D12), not as a
    // flex/grid item of its parent.
    if info.is_bar {
        let BarEdge::Edge(bar_side) = info.bar else {
            return None;
        };
        let bar_edge = side_to_edge(bar_side, parent_rtl);
        let bar_axis = Axis::of_side(bar_side);
        if axis == bar_axis {
            // A bottom/right bar is pinned to the far edge: growing shifts its start edge.
            let end_pinned = matches!(bar_edge, Some(Edge::Bottom | Edge::Right));
            let start_edge = if axis == Axis::Y {
                Edge::Top
            } else {
                Edge::Left
            };
            if end_pinned && side_to_edge(side, rtl) == Some(start_edge) {
                return Some("end-aligned");
            }
            return None;
        }
        // Along the bar's edge, the slot is a flex container with `align-self`.
        if let Some(m) = auto_margin_alignment(axis, info.auto_margins, parent_rtl) {
            return m;
        }
        return info
            .align_self
            .unwrap_or(Align::Stretch)
            .moves_reader(axis, false, parent_rtl);
    }

    if info.abs_or_fixed {
        let (start_i, end_i, start_edge, sized_by_insets, route_content) = match axis {
            Axis::Y => (
                0,
                2,
                Edge::Top,
                info.sized_by_insets_y,
                info.route_content_y,
            ),
            Axis::X => (
                3,
                1,
                Edge::Left,
                info.sized_by_insets_x,
                info.route_content_x,
            ),
        };
        if sized_by_insets || route_content {
            return None;
        }
        let both_insets = info.insets[start_i] == InsetState::Definite
            && info.insets[end_i] == InsetState::Definite;
        let autos = [info.auto_margins[start_i], info.auto_margins[end_i]];
        if both_insets && autos == [Some(true); 2] {
            return Some("centred");
        }
        let end_anchored = (info.insets[end_i] == InsetState::Definite
            && info.insets[start_i] == InsetState::Auto)
            || (both_insets && autos == [Some(true), Some(false)]);
        if end_anchored && side_to_edge(side, rtl) == Some(start_edge) {
            return Some("end-aligned");
        }
        return None;
    }

    if info.out_of_flow {
        return None;
    }

    let block_parent = matches!(parent, ParentBox::Viewport | ParentBox::Block { .. });
    let auto_margin_applies = match axis {
        Axis::X => !block_parent || info.width_dim != DimKind::Auto,
        Axis::Y => matches!(parent, ParentBox::Flex { .. } | ParentBox::Grid { .. }),
    };
    if auto_margin_applies {
        if let Some(m) = auto_margin_alignment(axis, info.auto_margins, parent_rtl) {
            return m;
        }
    }

    match parent {
        ParentBox::Flex {
            horizontal,
            reverse,
            wrap,
            justify_content,
            align_items,
            align_content,
            ..
        } => {
            let main = if horizontal { Axis::X } else { Axis::Y };
            if axis == main {
                justify_content.moves_reader(axis, reverse, parent_rtl)
            } else {
                let cross_rev = wrap == FlexWrap::WrapReverse;
                let item = info
                    .align_self
                    .unwrap_or(align_items)
                    .moves_reader(axis, cross_rev, parent_rtl);
                item.or_else(|| {
                    matches!(wrap, FlexWrap::Wrap | FlexWrap::WrapReverse)
                        .then(|| align_content.moves_reader(axis, cross_rev, parent_rtl))
                        .flatten()
                })
            }
        }
        ParentBox::Grid {
            align_items,
            align_content,
            justify_items,
            justify_content,
            ..
        } => match axis {
            Axis::Y => info
                .align_self
                .unwrap_or(align_items)
                .moves_reader(axis, false, parent_rtl)
                .or_else(|| align_content.moves_reader(axis, false, parent_rtl)),
            Axis::X => justify_items
                .moves_reader(axis, false, parent_rtl)
                .or_else(|| justify_content.moves_reader(axis, false, parent_rtl)),
        },
        ParentBox::Block {
            justify_items,
            align_content,
            ..
        } => match axis {
            Axis::X => justify_items.moves_reader(axis, false, parent_rtl),
            Axis::Y => align_content.moves_reader(axis, false, parent_rtl),
        },
        _ => None,
    }
}

/// Auto-margin resolution on `axis`: `Some(Some(reason))` if auto margins
/// centre or end-align, `Some(None)` if one pins the box to start, or to a
/// side only a direction unknown here would name (overriding container
/// alignment per CSS Flexbox §8.1), `None` if no auto margin applies.
fn auto_margin_alignment(
    axis: Axis,
    auto_margins: [Option<bool>; 4],
    parent_rtl: Option<bool>,
) -> Option<Option<&'static str>> {
    const AUTO: Option<bool> = Some(true);
    const SET: Option<bool> = Some(false);
    match axis {
        Axis::Y => match (auto_margins[0], auto_margins[2]) {
            (AUTO, AUTO) => Some(Some("centred")),
            (AUTO, SET) => Some(Some("end-aligned")),
            (SET, SET) => None,
            _ => Some(None),
        },
        Axis::X => match (auto_margins[3], auto_margins[1], parent_rtl) {
            (AUTO, AUTO, _) => Some(Some("centred")),
            (AUTO, SET, Some(false)) | (SET, AUTO, Some(true)) => Some(Some("end-aligned")),
            (SET, SET, _) => None,
            _ => Some(None),
        },
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn child_layout<'a>(
    tag: &'a str,
    all: &[&Attr],
    info: &BoxInfo,
    parent: ParentBox,
    scrolls_y: bool,
    route: RouteInfo,
) -> (ParentBox, Option<&'a str>, Option<&'a str>) {
    if !is_container_tag(tag) || tag == "list" {
        return (ParentBox::Unknown, None, None);
    }
    let (display_word, direction_word) = (
        word_lower(all, "display"),
        word_lower(all, "flex-direction"),
    );
    let (Some(display), Some(direction)) = (display_word.as_str(), direction_word.as_str()) else {
        return (ParentBox::Unknown, None, None);
    };

    let inline_box = matches!(
        display,
        Some("inline-flex" | "inline-block" | "inline-grid")
    );
    let in_grid = !info.out_of_flow && !info.is_bar && matches!(parent, ParentBox::Grid { .. });

    let x = if route.is_route {
        if info.width_dim == DimKind::Definite || route.definite_x {
            AxisSize::Definite
        } else if info.width_dim == DimKind::ContentKeyword || route.width_follows_preferred {
            AxisSize::ContentSized
        } else {
            AxisSize::Unknown
        }
    } else if info.width_dim == DimKind::Definite {
        AxisSize::Definite
    } else if info.width_dim == DimKind::ContentKeyword || inline_box {
        AxisSize::ContentSized
    } else if info.fills_parent_x {
        info.parent_x
    } else if info.width_dim == DimKind::Auto {
        if in_grid || (matches!(parent, ParentBox::Unknown) && !info.out_of_flow) {
            AxisSize::Unknown
        } else {
            AxisSize::ContentSized
        }
    } else {
        AxisSize::Unknown
    };

    let y = if route.is_route {
        if info.height_dim == DimKind::Definite || route.definite_y {
            AxisSize::Definite
        } else if info.height_dim == DimKind::ContentKeyword || route.fitted_y {
            AxisSize::ContentSized
        } else {
            AxisSize::Unknown
        }
    } else if info.height_dim == DimKind::Definite {
        AxisSize::Definite
    } else if info.height_dim == DimKind::ContentKeyword {
        AxisSize::ContentSized
    } else if info.fills_parent_y {
        info.parent_y
    } else if scrolls_y {
        AxisSize::Unknown
    } else if info.height_dim == DimKind::Auto {
        if in_grid {
            AxisSize::Unknown
        } else {
            AxisSize::ContentSized
        }
    } else {
        AxisSize::Unknown
    };

    let child_sizes_x = (x == AxisSize::ContentSized).then_some(tag);
    let child_sizes_y = (y == AxisSize::ContentSized).then_some(tag);

    let parent_box = match display {
        None if matches!(tag, "row" | "column") => {
            let (horizontal, reverse) = flex_dir(tag, direction);
            ParentBox::Flex {
                horizontal,
                reverse,
                wrap: parse_flex_wrap(all),
                x,
                y,
                justify_content: parse_align(all, "justify-content", Align::FlexStart),
                align_items: parse_align(all, "align-items", Align::Stretch),
                align_content: parse_align(all, "align-content", Align::Stretch),
            }
        }
        Some("flex" | "inline-flex") => {
            let (horizontal, reverse) = flex_dir(tag, direction);
            ParentBox::Flex {
                horizontal,
                reverse,
                wrap: parse_flex_wrap(all),
                x,
                y,
                justify_content: parse_align(all, "justify-content", Align::FlexStart),
                align_items: parse_align(all, "align-items", Align::Stretch),
                align_content: parse_align(all, "align-content", Align::Stretch),
            }
        }
        Some("grid" | "inline-grid") => ParentBox::Grid {
            x,
            y,
            align_items: parse_align(all, "align-items", Align::Stretch),
            align_content: parse_align(all, "align-content", Align::Start),
            justify_items: parse_align(all, "justify-items", Align::Stretch),
            justify_content: parse_align(all, "justify-content", Align::Start),
        },
        None | Some("block" | "flow-root" | "inline-block") => ParentBox::Block {
            x,
            y,
            justify_items: parse_align(all, "justify-items", Align::Stretch),
            align_content: parse_align(all, "align-content", Align::Start),
        },
        _ => ParentBox::Unknown,
    };

    (parent_box, child_sizes_x, child_sizes_y)
}

fn is_container_tag(tag: &str) -> bool {
    BOXES.contains(&tag) || matches!(tag, "scroll" | "form" | "dialog")
}

fn flex_dir(tag: &str, direction: Option<&str>) -> (bool, bool) {
    match direction {
        Some("row") => (true, false),
        Some("row-reverse") => (true, true),
        Some("column") => (false, false),
        Some("column-reverse") => (false, true),
        _ => (tag != "column", false),
    }
}

fn parse_flex_wrap(all: &[&Attr]) -> FlexWrap {
    match word_lower(all, "flex-wrap").as_str() {
        Some(None | Some("nowrap" | "initial" | "unset")) => FlexWrap::NoWrap,
        Some(Some("wrap")) => FlexWrap::Wrap,
        Some(Some("wrap-reverse")) => FlexWrap::WrapReverse,
        _ => FlexWrap::Unknown,
    }
}

fn fills_parent_on_x(
    tag: &str,
    all: &[&Attr],
    parent: ParentBox,
    align_self: Option<Align>,
    auto_margins: [Option<bool>; 4],
) -> bool {
    if matches!(
        word_lower(all, "display").as_str(),
        Some(Some("inline-flex" | "inline-block" | "inline-grid"))
    ) {
        return false;
    }
    let block_parent = matches!(parent, ParentBox::Viewport | ParentBox::Block { .. });
    if !block_parent && has_auto_margin(auto_margins, Axis::X) {
        return false;
    }
    match parent {
        ParentBox::Viewport => is_container_tag(tag),
        ParentBox::Block { justify_items, .. } => {
            is_container_tag(tag) && matches!(justify_items, Align::Start | Align::Stretch)
        }
        ParentBox::Flex {
            horizontal: false,
            wrap: FlexWrap::NoWrap,
            align_items,
            ..
        } => align_self.unwrap_or(align_items) == Align::Stretch,
        _ => false,
    }
}

fn fills_parent_on_y(
    parent: ParentBox,
    align_self: Option<Align>,
    auto_margins: [Option<bool>; 4],
) -> bool {
    if has_auto_margin(auto_margins, Axis::Y) {
        return false;
    }
    match parent {
        ParentBox::Flex {
            horizontal: true,
            wrap: FlexWrap::NoWrap,
            align_items,
            ..
        } => align_self.unwrap_or(align_items) == Align::Stretch,
        _ => false,
    }
}

fn flex_main_props(
    all: &[&Attr],
    parent_axis: AxisSize,
    own_decls: &BTreeMap<String, OwnDecl>,
    ancestors: &BTreeMap<String, Capture>,
) -> (Option<f64>, DimKind) {
    let mut grow = Some(0.0);
    let mut basis = DimKind::Auto;
    for a in all {
        match a.name.as_str() {
            "flex" => {
                if let Some((g, _, b)) = crate::values::flex_longhands(&a.value) {
                    grow = Some(g);
                    basis = classify_dim_str(&b, parent_axis, own_decls, ancestors, true);
                } else {
                    grow = None;
                    basis = DimKind::Unknown;
                }
            }
            "flex-grow" => grow = crate::values::numeric_literal(&a.value),
            "flex-basis" => {
                basis = classify_dim_expr(&a.value, parent_axis, own_decls, ancestors, true);
            }
            _ => {}
        }
    }
    (grow, basis)
}

fn flex_min_is_zero(all: &[&Attr], min_prop: &str) -> bool {
    match last(all, min_prop) {
        Some(Attr {
            value: Expr::Number(n, _),
            ..
        }) => *n == 0.0,
        Some(Attr {
            value: Expr::Str(s, _),
            ..
        }) => {
            matches!(s.trim().to_ascii_lowercase().as_str(), "0" | "0px")
        }
        _ => false,
    }
}

fn raw_dim(
    all: &[&Attr],
    prop: &str,
    parent_axis: AxisSize,
    own_decls: &BTreeMap<String, OwnDecl>,
    ancestors: &BTreeMap<String, Capture>,
) -> DimKind {
    match last(all, prop) {
        None => DimKind::Auto,
        Some(attr) => classify_dim_expr(&attr.value, parent_axis, own_decls, ancestors, false),
    }
}

fn classify_dim_expr(
    value: &Expr,
    parent_axis: AxisSize,
    own_decls: &BTreeMap<String, OwnDecl>,
    ancestors: &BTreeMap<String, Capture>,
    is_flex_basis: bool,
) -> DimKind {
    match value {
        Expr::Number(..) => DimKind::Definite,
        Expr::Str(v, _) => classify_dim_str(v, parent_axis, own_decls, ancestors, is_flex_basis),
        _ => DimKind::Unknown,
    }
}

fn classify_dim_str(
    v: &str,
    parent_axis: AxisSize,
    own_decls: &BTreeMap<String, OwnDecl>,
    ancestors: &BTreeMap<String, Capture>,
    is_flex_basis: bool,
) -> DimKind {
    let lower = v.trim().to_ascii_lowercase();
    if matches!(lower.as_str(), "auto" | "initial" | "unset") {
        return DimKind::Auto;
    }
    if matches!(
        lower.as_str(),
        "fit-content" | "min-content" | "max-content"
    ) || (is_flex_basis && lower == "content")
    {
        return DimKind::ContentKeyword;
    }
    if is_flex_basis && matches!(lower.as_str(), "0" | "0px" | "0%") {
        return match parent_axis {
            AxisSize::ContentSized if lower == "0%" => DimKind::Auto,
            _ => DimKind::Definite,
        };
    }
    let calls = parse_vars(v);
    if has_own_incoming_var(&calls, own_decls, ancestors)
        || calls.iter().any(|c| is_author_name(&c.name))
    {
        return DimKind::Unknown;
    }
    if has_css_percent(v) {
        return match parent_axis {
            AxisSize::Definite => DimKind::Definite,
            // CSS Sizing 3 §5.2.1 / LLP 1123 D7: cyclic percentage resolves to auto.
            AxisSize::ContentSized => DimKind::Auto,
            AxisSize::Unknown => DimKind::Unknown,
        };
    }
    DimKind::Definite
}

/// Whether `text` contains a `%` outside quoted strings and `/* ... */` comments.
fn has_css_percent(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 1 + text[i + 1..].chars().next().map_or(1, char::len_utf8);
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"/*") {
            i = text[i + 2..]
                .find("*/")
                .map_or(bytes.len(), |end| i + 2 + end + 2);
            continue;
        }
        if b == b'%' {
            return true;
        }
        i += 1;
    }
    false
}

/// Which of a box's margins, top, right, bottom and left, are `auto`:
/// `None` on the left and the right where one of them is and the box's
/// direction, unknown here (`rtl`), would say which. A logical side is on
/// the edge its direction places it. Beside one, `margin` gives the left
/// and right one value (`logical_sides`), the start's and the end's.
fn effective_auto_margins(all: &[&Attr], rtl: Option<bool>) -> [Option<bool>; 4] {
    let mut auto = [false; 4];
    // The inline start and end, once a logical side is written.
    let mut inline: Option<[bool; 2]> = None;
    for a in all {
        match a.name.as_str() {
            "margin-inline" => {
                let parts = match &a.value {
                    Expr::Str(v, _) => box_sides::values(v),
                    _ => Vec::new(),
                };
                let at = |i: usize| parts.get(i.min(parts.len().saturating_sub(1)));
                inline =
                    Some([0, 1].map(|i| at(i).is_some_and(|p| p.eq_ignore_ascii_case("auto"))));
            }
            "margin-inline-start" | "margin-inline-end" => {
                let mut sides = inline.unwrap_or([auto[3], auto[1]]);
                sides[usize::from(a.name.ends_with("-end"))] = is_auto_word(&a.value);
                inline = Some(sides);
            }
            "margin" => match &a.value {
                Expr::Str(v, _) => {
                    let parts = box_sides::values(v);
                    if !parts.is_empty() {
                        let count = parts.len().min(4);
                        for (i, slot) in auto.iter_mut().enumerate() {
                            *slot = parts[box_sides::pick(count, i)].eq_ignore_ascii_case("auto");
                        }
                    }
                }
                _ => auto = [false; 4],
            },
            "margin-top" => auto[0] = is_auto_word(&a.value),
            "margin-right" => auto[1] = is_auto_word(&a.value),
            "margin-bottom" => auto[2] = is_auto_word(&a.value),
            "margin-left" => auto[3] = is_auto_word(&a.value),
            _ => {}
        }
        if a.name == "margin" {
            inline = inline.map(|_| [auto[3], auto[1]]);
        }
    }
    let mut out = auto.map(Some);
    if let Some([start, end]) = inline {
        [out[3], out[1]] = match rtl {
            Some(false) => [Some(start), Some(end)],
            Some(true) => [Some(end), Some(start)],
            None if start == end => [Some(start); 2],
            None => [None; 2],
        };
    }
    out
}

/// Whether one of a box's margins on `axis` is `auto`, or may be.
fn has_auto_margin(auto_margins: [Option<bool>; 4], axis: Axis) -> bool {
    let [start, end] = match axis {
        Axis::X => [3, 1],
        Axis::Y => [0, 2],
    };
    auto_margins[start] != Some(false) || auto_margins[end] != Some(false)
}

fn effective_insets(all: &[&Attr], rtl: Option<bool>) -> [InsetState; 4] {
    let mut out = [InsetState::Auto; 4];
    let mut inline: Option<[InsetState; 2]> = None;
    for a in all {
        match a.name.as_str() {
            "inset-inline" => {
                inline = Some(match &a.value {
                    Expr::Number(..) => [InsetState::Definite; 2],
                    Expr::Str(v, _) => {
                        let parts = box_sides::values(v);
                        if parts.is_empty() {
                            [InsetState::Unknown; 2]
                        } else {
                            let at = |i: usize| parts[i.min(parts.len() - 1)];
                            [inset_token_state(at(0)), inset_token_state(at(1))]
                        }
                    }
                    _ => [InsetState::Unknown; 2],
                });
            }
            "inset-inline-start" | "inset-inline-end" => {
                let mut sides = inline.unwrap_or([out[3], out[1]]);
                sides[usize::from(a.name.ends_with("-end"))] = inset_expr_state(&a.value);
                inline = Some(sides);
            }
            "inset" => match &a.value {
                Expr::Number(..) => out = [InsetState::Definite; 4],
                Expr::Str(v, _) => {
                    let parts = box_sides::values(v);
                    if !parts.is_empty() {
                        let count = parts.len().min(4);
                        for (i, slot) in out.iter_mut().enumerate() {
                            *slot = inset_token_state(parts[box_sides::pick(count, i)]);
                        }
                    } else {
                        out = [InsetState::Unknown; 4];
                    }
                }
                _ => out = [InsetState::Unknown; 4],
            },
            "top" => out[0] = inset_expr_state(&a.value),
            "right" => out[1] = inset_expr_state(&a.value),
            "bottom" => out[2] = inset_expr_state(&a.value),
            "left" => out[3] = inset_expr_state(&a.value),
            _ => {}
        }
        if a.name == "inset" {
            inline = inline.map(|_| [out[3], out[1]]);
        }
    }
    if let Some([start, end]) = inline {
        [out[3], out[1]] = match rtl {
            Some(true) => [end, start],
            _ => [start, end],
        };
    }
    out
}

fn is_auto_word(value: &Expr) -> bool {
    matches!(value, Expr::Str(s, _) if s.trim().eq_ignore_ascii_case("auto"))
}

fn inset_token_state(token: &str) -> InsetState {
    if matches!(
        token.trim().to_ascii_lowercase().as_str(),
        "auto" | "initial" | "unset"
    ) {
        InsetState::Auto
    } else if parse_vars(token).iter().any(|c| is_author_name(&c.name)) {
        InsetState::Unknown
    } else {
        InsetState::Definite
    }
}

fn inset_expr_state(value: &Expr) -> InsetState {
    match value {
        Expr::Number(..) => InsetState::Definite,
        Expr::Str(s, _) => inset_token_state(s),
        _ => InsetState::Unknown,
    }
}

fn parse_align(all: &[&Attr], prop: &str, default: Align) -> Align {
    let word = word_lower(all, prop);
    let Some(opt) = word.as_str() else {
        return Align::Unknown;
    };
    let Some(raw) = opt else {
        return default;
    };
    // Strip optional `safe` / `unsafe` overflow-position prefix.
    let mut words = raw.split_whitespace();
    let first = words.next().unwrap_or("");
    let kw = if matches!(first, "safe" | "unsafe") {
        words.next().unwrap_or("")
    } else {
        first
    };
    if words.next().is_some() {
        return Align::Unknown;
    }
    match kw {
        "normal" | "initial" | "unset" => default,
        "stretch" => {
            if default == Align::Stretch {
                Align::Stretch
            } else {
                Align::Start
            }
        }
        "flex-start" => Align::FlexStart,
        "flex-end" => Align::FlexEnd,
        "start" | "self-start" | "baseline" | "legacy" | "space-between" => Align::Start,
        "end" | "self-end" => Align::End,
        "left" => Align::Left,
        "right" => Align::Right,
        "center" | "space-around" | "space-evenly" => Align::Center,
        _ => Align::Unknown,
    }
}

fn parse_align_self(all: &[&Attr]) -> Option<Align> {
    match word_lower(all, "align-self").as_str() {
        Some(None | Some("auto" | "initial" | "unset")) => None,
        _ => Some(parse_align(all, "align-self", Align::Stretch)),
    }
}

pub(super) enum Word {
    Absent,
    Lit(String),
    Computed,
}

impl Word {
    pub(super) fn as_str(&self) -> Option<Option<&str>> {
        match self {
            Word::Absent => Some(None),
            Word::Lit(s) => Some(Some(s.as_str())),
            Word::Computed => None,
        }
    }
}

pub(super) fn word_lower(all: &[&Attr], name: &str) -> Word {
    match last(all, name) {
        None => Word::Absent,
        Some(Attr {
            value: Expr::Str(v, _),
            ..
        }) => Word::Lit(v.trim().to_ascii_lowercase()),
        Some(_) => Word::Computed,
    }
}

fn literal_lower(attrs: &[Attr], name: &str) -> Option<String> {
    match attrs
        .iter()
        .rev()
        .find(|a| a.name == name)
        .map(|a| &a.value)
    {
        Some(Expr::Str(v, _)) => Some(v.trim().to_ascii_lowercase()),
        _ => None,
    }
}

fn computed_attr(attrs: &[Attr], name: &str) -> bool {
    attrs
        .iter()
        .rev()
        .find(|a| a.name == name)
        .is_some_and(|a| !matches!(a.value, Expr::Str(..)))
}
