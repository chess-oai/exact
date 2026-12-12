//! Live platform defaults below authored rows. @ref LLP 1115.000 D2, D4.13, D17.
use super::*;
use crate::style::metrics::{self, Column};
use std::borrow::Cow;

#[derive(Clone, Copy)]
enum CascadeSource {
    Initial,
    Row(u32),
    Start(u32),
    Bare(u32),
    Body(u32),
}

impl CascadeSource {
    fn text_style_slot(self, arena: &NodeArena, rows: &StyleProps) -> Option<u32> {
        match self {
            Self::Bare(slot) | Self::Body(slot) => Some(slot),
            Self::Start(slot)
                if arena
                    .text_style_start(slot)
                    .is_some_and(|s| std::ptr::eq(s, rows)) =>
            {
                Some(slot)
            }
            _ => None,
        }
    }
}

static HEADER: std::sync::LazyLock<StyleProps> = std::sync::LazyLock::new(|| {
    // Static defaults keep roles, independent of the initializing app's theme.
    let role = |name| {
        let metric = metrics::named(name).expect("schema header metric");
        let crate::generated::MetricValue::Text(name) = metric.neutral() else {
            panic!("schema header role");
        };
        crate::ColorValue::Role(crate::style::roles::role(name).expect("schema header role"))
    };
    let mut style = StyleProps::default().with_rows(|rows| {
        rows.background_color = Some(role("-exact-header-ground"));
        rows.text_color = role("-exact-header-color");
    });
    style.border_color_bottom = Some(role("-exact-header-edge-color"));
    for id in [
        StyleId::BackgroundColor,
        StyleId::TextColor,
        StyleId::BorderColorBottom,
    ] {
        style.mask.set(id);
    }
    for (id, name) in [
        (StyleId::BorderWidthBottom, "-exact-header-edge-width"),
        (StyleId::BorderStyleBottom, "-exact-header-edge-style"),
        (StyleId::MinHeight, "-exact-header-min-height"),
        (StyleId::PaddingTop, "-exact-header-padding-block"),
        (StyleId::PaddingBottom, "-exact-header-padding-block"),
        (StyleId::PaddingLeft, "-exact-header-padding-inline"),
        (StyleId::PaddingRight, "-exact-header-padding-inline"),
        (StyleId::PositionType, "-exact-header-position"),
        (StyleId::Top, "-exact-header-top"),
    ] {
        let metric = metrics::named(name).expect("schema header metric");
        let value = metrics::as_written(id, metric.neutral()).expect("neutral header row");
        style.set_dynamic(id, &value).expect("schema header value");
    }
    style
});

static TAB_BAR: std::sync::LazyLock<StyleProps> = std::sync::LazyLock::new(|| {
    let role =
        |name| crate::ColorValue::Role(crate::style::roles::role(name).expect("schema role"));
    let mut style = StyleProps::default().with_rows(|rows| {
        rows.background_color = Some(role("-exact-background"));
        rows.border_width_top = metrics::length_in(
            crate::generated::metric::CONTROL_LINE,
            Column::Neutral,
            1.0,
            1.0,
        )
        .expect("neutral separator width");
        rows.border_style_top = crate::BorderStyle::Solid;
    });
    // Keep role identities: a static default must not capture one app's theme.
    style.border_color_top = Some(role("-exact-separator"));
    for id in [
        StyleId::BackgroundColor,
        StyleId::BorderWidthTop,
        StyleId::BorderStyleTop,
        StyleId::BorderColorTop,
    ] {
        style.mask.set(id);
    }
    style
});

/// The neutral segmented control's track (`host/web/neutral.css`, "A
/// segmented control"): a `radiogroup` of radios on a fill, round at the
/// control's radius, its radios inside its padding ([`crate::segmented`]).
static SEGMENTED: std::sync::LazyLock<StyleProps> = std::sync::LazyLock::new(|| {
    let role =
        |name| crate::ColorValue::Role(crate::style::roles::role(name).expect("schema role"));
    let length = |index| {
        let px = metrics::length_in(index, Column::Neutral, 1.0, 1.0).expect("neutral row");
        crate::StyleValue::Number(px as f64)
    };
    let mut style = StyleProps::default().with_rows(|rows| {
        rows.background_color = Some(role("-exact-tertiary-fill"));
    });
    style.mask.set(StyleId::BackgroundColor);
    let padding = length(crate::generated::metric::SEGMENTED_PADDING);
    let radius = length(crate::generated::metric::CONTROL_RADIUS);
    for (id, value) in [
        (StyleId::PaddingTop, &padding),
        (StyleId::PaddingRight, &padding),
        (StyleId::PaddingBottom, &padding),
        (StyleId::PaddingLeft, &padding),
        (StyleId::BorderRadiusTopLeft, &radius),
        (StyleId::BorderRadiusTopRight, &radius),
        (StyleId::BorderRadiusBottomRight, &radius),
        (StyleId::BorderRadiusBottomLeft, &radius),
    ] {
        style
            .set_dynamic(id, value)
            .expect("schema segmented value");
    }
    style
});

fn inherited_structural_rows() -> StyleMask {
    StyleMask::of(StyleId::TextColor).union(StyleMask::of(StyleId::TextAlign))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct DefaultContext {
    pub alert: u8,
    pub mac_menu: Option<super::alert::MacMenuPart>,
    pub header: bool,
    pub inside_header: bool,
    pub tab_bar: bool,
    pub tab: bool,
    pub native_tab: bool,
    pub segmented: bool,
    /// [`NodeArena::said_style_rows`].
    pub said_style: StyleMask,
    /// [`NodeArena::ink_said`]: a move can change it with the colour equal.
    pub ink_said: bool,
}

/// Parent cascade facts computed once for `slot` in `Op::SetChildren` so each
/// newly attached child can derive its `InheritedStyle` and `DefaultContext`
/// in O(1) without re-walking `slot`'s ancestors (LLP 1214).
pub(crate) struct ParentCascade {
    pub(crate) inherited: StyleProps,
    /// Rows supplied by `slot` or above (excluding bare-style fallbacks).
    pub(crate) said_style: StyleMask,
    pub(crate) inside_header: bool,
    /// Whether `slot` or an ancestor writes `color` (or a bar start supplies it).
    pub(crate) ink_said: bool,
    /// Whether `slot` is a `NodeType::Control` (suppresses `ink_said` on its children).
    pub(crate) is_control: bool,
    /// Whether `slot` has `NavigationKey` (makes a `header` child a neutral header).
    pub(crate) has_nav_key: bool,
    /// Whether `slot` is a neutral `tablist` (affects `tab` / `native_tab` children).
    pub(crate) is_tablist: bool,
    /// Whether `slot` is a neutral alert or alert group (affects child `alert_context`).
    pub(crate) is_alert_parent: bool,
    /// Whether `slot` is a Mac menu popover or menu section (affects child `mac_menu_part`).
    pub(crate) is_mac_menu_parent: bool,
    /// Whether `slot` or an ancestor sets a `Direction` row (for `natural_text`).
    pub(crate) direction_written: bool,
    /// Whether `slot` itself (as a `Text`/`TextInput` on iOS) has `implicit_body_leading`.
    pub(crate) ios_parent_body: bool,
    /// Whether `slot` or any ancestor has a bare `font-size` text style.
    pub(crate) has_bare_ancestor: bool,
}

impl NodeArena {
    /// The sets a slot's style puts it in: sticky, a scroller, a box that can reach.
    pub(crate) fn refresh_style_sets(&mut self, slot: u32) {
        // Sticky for layout: a popover's platform start's sticky is not.
        let pos = crate::style::top_layer::layout_position(self, slot);
        if pos == crate::PositionType::Sticky {
            self.sticky_slots.insert(slot);
        } else {
            self.sticky_slots.remove(slot);
        }
        if pos.is_out_of_flow() {
            self.pinned_slots.insert(slot);
        } else {
            self.pinned_slots.remove(slot);
        }
        self.refresh_reach_sets(slot);
        // What moves a box in or out of sticky moves it out of or into the
        // top layer: its block follows at the next layout.
        let lifted = crate::style::top_layer::lifted(self, slot);
        // Measure the readers under a box that joins or leaves the top layer again, and at
        // the next layout derive the raw readers and the owner segments' readers below again:
        // their holder, and with it their band, targets and segments, changes; a reader
        // elsewhere that this moves has a frame that moved
        if lifted != self.top_layer_slots.contains(slot) {
            self.observations.moved(slot);
            if !self.readers.targets.is_empty() || crate::kernel::owner::segments_differ(self) {
                self.observations.targets.moved.push(slot);
            }
        }
        if lifted {
            self.top_layer_slots.insert(slot);
        } else {
            self.top_layer_slots.remove(slot);
        }
    }

    /// Puts the slot in the scrollers, boxes that can reach, and boxes that extend, as its type and
    /// style make it (`Kernel::scrollers`, `Kernel::reaching_boxes`, `Kernel::extending_boxes`).
    pub(crate) fn refresh_reach_sets(&mut self, slot: u32) {
        let (scrolls, reaches, extends) = crate::kernel::reach_sets(self, slot);
        let native = self.node_type(slot) == crate::NodeType::NativeView;
        for (set, member) in [
            (&mut self.reach_slots.0, scrolls),
            (&mut self.reach_slots.1, reaches),
            (&mut self.reach_slots.2, extends),
            (&mut self.reach_slots.3, native),
        ] {
            if member {
                set.insert(slot);
            } else {
                set.remove(slot);
            }
        }
    }

    pub(crate) fn is_neutral_header(&self, slot: u32) -> bool {
        self.is_neutral_header_in(slot, metrics::column())
    }

    fn is_neutral_header_in(&self, slot: u32, column: Column) -> bool {
        column == Column::Neutral
            && self.has_prop(PropId::SemanticTag)
            && self.has_prop(PropId::NavigationKey)
            && self.props(slot).str(PropId::SemanticTag) == Some("header")
            && self
                .parent(slot)
                .is_some_and(|parent| self.props(parent).get(PropId::NavigationKey).is_some())
    }

    pub(crate) fn inside_neutral_header(&self, slot: u32) -> bool {
        if metrics::column() != Column::Neutral
            || !self.has_prop(PropId::SemanticTag)
            || !self.has_prop(PropId::NavigationKey)
        {
            return false;
        }
        let mut parent = self.parent(slot);
        while let Some(p) = parent {
            if self.is_neutral_header_in(p, Column::Neutral) {
                return true;
            }
            parent = self.parent(p);
        }
        false
    }

    /// The neutral sheet's large-title line belongs to level-1 text in
    /// the route's first header, outside any dialog or popover.
    pub(crate) fn neutral_header_title_in(&self, slot: u32, column: Column) -> bool {
        if column != Column::Neutral
            || self.node_type(slot) != NodeType::Text
            || self.props(slot).str(PropId::AccessibilityRole) != Some("heading")
            || self.props(slot).get(PropId::AccessibilityHeadingLevel) != Some(&PropValue::Int(1))
        {
            return false;
        }
        let mut at = Some(slot);
        let mut header = None;
        while let Some(s) = at {
            let props = self.props(s);
            if props.get(PropId::Popover).is_some()
                || props.str(PropId::SemanticTag) == Some("dialog")
            {
                return false;
            }
            if header.is_none() && self.is_neutral_header_in(s, column) {
                header = Some(s);
            }
            at = self.parent(s);
        }
        let Some(header) = header else { return false };
        let style = self.style(header);
        if style.appearance == crate::Appearance::None && style.written.has(StyleId::Appearance) {
            return false;
        }
        // A site's navigation is authored chrome, as on the web
        // (`host/web/src/document_bars.rs`, `site_header`).
        fn site(arena: &NodeArena, slot: u32, menu: bool, links: &mut u32) -> bool {
            arena.children(slot).iter().any(|&child| {
                let props = arena.props(child);
                let tag = props.str(PropId::SemanticTag);
                let menu = menu || props.get(PropId::Popover).is_some() || tag == Some("dialog");
                if !menu
                    && (props.get(PropId::Href).is_some()
                        || props.str(PropId::AccessibilityRole) == Some("link"))
                {
                    *links += 1;
                }
                tag == Some("nav") || *links > 1 || site(arena, child, menu, links)
            })
        }
        if site(self, header, false, &mut 0) {
            return false;
        }
        let route = self.parent(header).expect("route header");
        if self
            .children(route)
            .iter()
            .copied()
            .find(|&child| !self.node_type(child).is_metadata())
            != Some(header)
        {
            return false;
        }
        let presented = |r| self.props(r).presentation().is_some();
        !presented(route)
            && !self.parent(route).is_some_and(|stack| {
                self.children(stack)
                    .iter()
                    .take_while(|&&r| r != route)
                    .any(|&r| presented(r))
            })
    }

    pub(crate) fn neutral_title_layout(
        &self,
        slot: u32,
        line: f32,
        style: &mut taffy::style::Style,
    ) {
        let own = self.style(slot).mask.union(self.style(slot).written);
        // The web scales the 16px text-style row in rem. Its bar never
        // collapses, but keeps iOS's large-title leading (neutral.css).
        let large = crate::TEXT_STYLES
            .iter()
            .position(|s| s.name == "large-title")
            .expect("large-title text style") as u8;
        let large_line =
            crate::style::relative::text_style_size(large, 16.) * self.root_font_size() / 16. * 1.2;
        let margin = ((large_line - line) / 2.).max(0.);
        if !own.has(StyleId::MinHeight) {
            style.min_size.height = taffy::style::Dimension::length(line);
        }
        if !own.has(StyleId::MarginTop) {
            style.margin.top = taffy::style::LengthPercentageAuto::length(margin);
        }
        if !own.has(StyleId::MarginBottom) {
            style.margin.bottom = taffy::style::LengthPercentageAuto::length(margin);
        }
    }

    pub(crate) fn is_neutral_tab_bar(&self, slot: u32) -> bool {
        metrics::column() == Column::Neutral
            && self.has_prop(PropId::AccessibilityRole)
            && self.props(slot).str(PropId::AccessibilityRole) == Some("tablist")
            && self.children(slot).iter().any(|child| {
                self.is_live(*child)
                    && self.props(*child).str(PropId::AccessibilityRole) == Some("tab")
                    && self
                        .props(*child)
                        .str(PropId::AccessibilityControls)
                        .is_some_and(|s| !s.is_empty())
            })
    }

    pub(crate) fn is_neutral_tab(&self, slot: u32) -> bool {
        metrics::column() == Column::Neutral
            && self.has_prop(PropId::AccessibilityRole)
            && self.props(slot).str(PropId::AccessibilityRole) == Some("tab")
            && self
                .props(slot)
                .str(PropId::AccessibilityControls)
                .is_some_and(|s| !s.is_empty())
            && self.parent(slot).is_some_and(|parent| {
                self.props(parent).str(PropId::AccessibilityRole) == Some("tablist")
            })
    }

    /// Pre-compute `slot`'s cascade facts once for all children being attached
    /// to `slot` in `Op::SetChildren` (LLP 1214).
    /// When `parent_cascade` is already known for `slot`'s own parent (e.g.
    /// cached across top-down `SetChildren` ops in one batch), pass it to avoid
    /// re-walking `slot`'s ancestors.
    pub(crate) fn parent_cascade(&self, slot: u32) -> ParentCascade {
        let column = metrics::column();
        let inherited = self.computed_rows(slot, StyleMask::INHERITED);
        let said_style = self.said_style_rows(slot);
        let inside_header =
            self.is_neutral_header_in(slot, column) || self.inside_neutral_header(slot);
        let ink_said = {
            let bar = self.bar_text.start.as_deref().is_some_and(|start| {
                std::ptr::eq(self.computed_source(slot, StyleId::TextColor), start)
            });
            bar || self.says(slot, StyleId::TextColor)
        };
        let is_control = self.node_type(slot) == NodeType::Control;
        let has_nav_key = column == Column::Neutral
            && self.has_prop(PropId::NavigationKey)
            && self.props(slot).get(PropId::NavigationKey).is_some();
        let is_tablist = column == Column::Neutral
            && self.has_prop(PropId::AccessibilityRole)
            && self.props(slot).str(PropId::AccessibilityRole) == Some("tablist");
        let is_alert_parent = column == Column::Neutral
            && self.has_prop(PropId::SemanticTag)
            && (self.neutral_alert(slot) || self.alert_group(slot));
        let is_mac_menu_parent = column == Column::Mac
            && self.has_prop(PropId::Popover)
            && (self.is_mac_menu_popover(slot) || self.is_mac_menu_section_in_popover(slot));
        let direction_written =
            self.natural_text && self.inherited_source(slot, StyleId::Direction).is_some();
        let ios_parent_body = column == Column::Ios && self.implicit_body_leading(slot).is_some();
        let mut has_bare_ancestor = false;
        let mut cur = Some(slot);
        while let Some(s) = cur {
            if !self.styles[s as usize].relative.is_empty() && self.bare_style_rows(s).is_some() {
                has_bare_ancestor = true;
                break;
            }
            cur = self.parents[s as usize];
        }
        ParentCascade {
            inherited,
            said_style,
            inside_header,
            ink_said,
            is_control,
            has_nav_key,
            is_tablist,
            is_alert_parent,
            is_mac_menu_parent,
            direction_written,
            ios_parent_body,
            has_bare_ancestor,
        }
    }

    /// Derive `slot`'s `ParentCascade` from its parent's already-cached
    /// `ParentCascade` in O(1) when `slot` has no non-trivial cascade stops,
    /// falling back to `self.parent_cascade(slot)` otherwise (LLP 1214).
    pub(crate) fn parent_cascade_from_cached(
        &self,
        slot: u32,
        grandparent: Option<&ParentCascade>,
    ) -> ParentCascade {
        let Some(gp) = grandparent else {
            return self.parent_cascade(slot);
        };
        if !self.child_can_use_parent_cascade(slot, gp) {
            return self.parent_cascade(slot);
        }
        let column = metrics::column();
        let own = &self.styles[slot as usize];
        let own_inherited = own.mask.intersect(StyleMask::INHERITED);
        let mut inherited = gp.inherited.clone();
        if !own_inherited.is_empty() {
            inherited.copy_rows(own, own_inherited);
        }
        let mut said_style = gp.said_style;
        if own.mask.has(StyleId::FontWeight) {
            said_style.set(StyleId::FontWeight);
        }
        if own.mask.has(StyleId::LineHeight) {
            said_style.set(StyleId::LineHeight);
        }
        if column == Column::Ios && own.mask.has(StyleId::FontSize) {
            said_style.set(StyleId::FontSize);
        }
        let ink_said = if own.written.has(StyleId::TextColor) {
            true
        } else if own.mask.has(StyleId::TextColor) {
            false
        } else {
            gp.ink_said
        };
        let has_nav_key = column == Column::Neutral
            && self.has_prop(PropId::NavigationKey)
            && self.props(slot).get(PropId::NavigationKey).is_some();
        let direction_written =
            self.natural_text && (own.mask.has(StyleId::Direction) || gp.direction_written);
        // `child_can_use_parent_cascade` already guaranteed:
        // - slot is not Control/TextInput (so is_control == false, ios_parent_body == false)
        // - slot has no Popover/SemanticTag/AccessibilityRole when has_structural_candidates()
        //   (so is_neutral_header == false, is_tablist == false, is_alert_parent == false,
        //    is_mac_menu_parent == false)
        // - neither gp nor slot has bare text style (has_bare_ancestor == false)
        ParentCascade {
            inherited,
            said_style,
            inside_header: gp.inside_header,
            ink_said,
            is_control: false,
            has_nav_key,
            is_tablist: false,
            is_alert_parent: false,
            is_mac_menu_parent: false,
            direction_written,
            ios_parent_body: false,
            has_bare_ancestor: false,
        }
    }

    /// Derive a detached/fresh orphan's pre-move `DefaultContext` and
    /// `InheritedStyle` in O(1) without walking `copy_cascade` / `default_context`
    /// when `slot` is a simple newly-created orphan (`parent(slot).is_none()`).
    /// Returns `None` for any non-trivial node so the caller falls back to the
    /// exact full computation.
    #[inline]
    pub(crate) fn simple_orphan_before(
        &self,
        slot: u32,
    ) -> Option<(InheritedStyle, DefaultContext)> {
        if self.bold_text {
            return None;
        }
        let own = &self.styles[slot as usize];
        if !own.relative.is_empty() {
            return None;
        }
        let ty = self.node_type(slot);
        if matches!(ty, NodeType::Control | NodeType::TextInput) {
            return None;
        }
        if self.bar_text.start.is_some() && self.hosted_readout(slot) {
            return None;
        }
        let column = metrics::column();
        if column == Column::Ios && ty == NodeType::Text {
            return None;
        }
        if self.has_structural_candidates() {
            let props = self.props(slot);
            if !props.is_empty()
                && (props.get(PropId::Popover).is_some()
                    || props.get(PropId::SemanticTag).is_some()
                    || props.get(PropId::AccessibilityRole).is_some())
            {
                return None;
            }
        }
        // Orphan with no parent, no starts, no bare style, no bold_text:
        // InheritedStyle is own rows + document_style for any unset inherited rows.
        let mut inh = InheritedStyle::new(own);
        let doc_fill = self
            .document_style
            .mask
            .intersect(StyleMask::INHERITED)
            .minus(own.mask);
        if !doc_fill.is_empty() {
            inh.copy_rows(&self.document_style, doc_fill);
        }
        let mut said_style = StyleMask::EMPTY;
        if own.mask.has(StyleId::FontWeight) {
            said_style.set(StyleId::FontWeight);
        }
        if own.mask.has(StyleId::LineHeight) {
            said_style.set(StyleId::LineHeight);
        }
        if column == Column::Ios && own.mask.has(StyleId::FontSize) {
            said_style.set(StyleId::FontSize);
        }
        let ctx = DefaultContext {
            alert: 0,
            mac_menu: None,
            header: false,
            inside_header: false,
            tab_bar: false,
            tab: false,
            native_tab: false,
            segmented: false,
            said_style,
            ink_said: own.written.has(StyleId::TextColor),
        };
        Some((inh, ctx))
    }

    /// True if `child` (now with `parent(child) == Some(slot)`) can safely
    /// derive its `InheritedStyle` and `DefaultContext` in O(1) from
    /// `parent_cascade` without re-walking `slot`'s ancestors (LLP 1214).
    /// Any non-trivial cascade stop falls back to the exact full walk.
    #[inline]
    pub(crate) fn child_can_use_parent_cascade(&self, child: u32, parent: &ParentCascade) -> bool {
        if self.bold_text {
            return false;
        }
        let own = &self.styles[child as usize];
        // Bare `font-size` text style on an ancestor or on `child` can interact
        // with `written` clears and `said_style`.
        if parent.has_bare_ancestor || !own.relative.is_empty() {
            return false;
        }
        // Any child that is a native control/field/button, a hosted readout,
        // or could have structural starts or special parent-dependent context.
        let ty = self.node_type(child);
        if matches!(ty, NodeType::Control | NodeType::TextInput) {
            return false;
        }
        if self.bar_text.start.is_some()
            && (self.hosted_readout(child) || self.bar_overrides_implied_color(child))
        {
            return false;
        }
        if parent.is_alert_parent || parent.is_mac_menu_parent || parent.is_tablist {
            return false;
        }
        if parent.has_nav_key && self.props(child).str(PropId::SemanticTag) == Some("header") {
            return false;
        }
        let column = metrics::column();
        if column == Column::Ios {
            // iOS implicit body leading applies to Text when LineHeight is unsaid
            // and FontSize/FontFamily match document defaults. When `parent`
            // already sets FontSize (said_style has FontSize) and `slot` does not
            // have `ios_parent_body`, `implicit_body_leading` is guaranteed None.
            if parent.ios_parent_body {
                return false;
            }
            if ty == NodeType::Text
                && !own.mask.has(StyleId::LineHeight)
                && !own.written.has(StyleId::LineHeight)
                && !parent.said_style.has(StyleId::LineHeight)
                && !parent.said_style.has(StyleId::FontSize)
                && !own.mask.has(StyleId::FontSize)
            {
                return false;
            }
        }
        // Any structural start on `child` itself (dialog, popover, tablist,
        // segmented radiogroup).
        if self.has_structural_candidates() {
            let props = self.props(child);
            if !props.is_empty()
                && (props.get(PropId::Popover).is_some()
                    || props.get(PropId::SemanticTag).is_some()
                    || props.get(PropId::AccessibilityRole).is_some())
            {
                return false;
            }
        }
        true
    }

    /// Derive `child`'s `InheritedStyle` in O(1) from its parent's pre-computed
    /// `ParentCascade`. Caller must have checked `child_can_use_parent_cascade`.
    #[inline]
    pub(crate) fn child_inherited_from_parent(
        &self,
        child: u32,
        parent: &ParentCascade,
    ) -> InheritedStyle {
        let own = &self.styles[child as usize];
        let own_inherited = own.mask.intersect(StyleMask::INHERITED);
        let mut out = InheritedStyle::new(&parent.inherited);
        if !own_inherited.is_empty() {
            out.copy_rows(own, own_inherited);
        }
        out
    }

    /// Derive `child`'s `DefaultContext` in O(1) from its parent's pre-computed
    /// `ParentCascade`. Caller must have checked `child_can_use_parent_cascade`.
    #[inline]
    pub(crate) fn child_default_context_from_parent(
        &self,
        child: u32,
        parent: &ParentCascade,
    ) -> DefaultContext {
        let own = &self.styles[child as usize];
        let mut said_style = parent.said_style;
        if own.mask.has(StyleId::FontWeight) {
            said_style.set(StyleId::FontWeight);
        }
        if own.mask.has(StyleId::LineHeight) {
            said_style.set(StyleId::LineHeight);
        }
        if metrics::column() == Column::Ios && own.mask.has(StyleId::FontSize) {
            said_style.set(StyleId::FontSize);
        }
        let ink_said = if parent.is_control {
            false
        } else if own.written.has(StyleId::TextColor) {
            true
        } else if own.mask.has(StyleId::TextColor) {
            false
        } else {
            parent.ink_said
        };
        DefaultContext {
            alert: 0,
            mac_menu: None,
            header: false,
            inside_header: parent.inside_header,
            tab_bar: false,
            tab: false,
            native_tab: false,
            segmented: false,
            said_style,
            ink_said,
        }
    }

    /// Derive `child`'s `direction` provenance in O(1) for `natural_text`.
    /// Caller must have checked `child_can_use_parent_cascade`.
    #[inline]
    pub(crate) fn child_direction_written_from_parent(
        &self,
        child: u32,
        parent: &ParentCascade,
    ) -> bool {
        let own = &self.styles[child as usize];
        own.mask.has(StyleId::Direction) || parent.direction_written
    }

    pub(crate) fn default_context(&self, slot: u32) -> DefaultContext {
        DefaultContext {
            alert: self.alert_context(slot),
            mac_menu: self.mac_menu_part(slot),
            header: self.is_neutral_header(slot),
            inside_header: self.inside_neutral_header(slot),
            tab_bar: self.is_neutral_tab_bar(slot),
            tab: self.is_neutral_tab(slot),
            native_tab: self.neutral_tab_root(slot).is_some(),
            segmented: self.is_neutral_segmented(slot),
            said_style: self.said_style_rows(slot),
            ink_said: self.ink_said(slot),
        }
    }

    pub(crate) fn header_rows() -> StyleMask {
        HEADER.mask
    }

    pub(crate) fn tab_bar_rows() -> StyleMask {
        TAB_BAR.mask
    }

    pub(crate) fn segmented_rows() -> StyleMask {
        SEGMENTED.mask
    }

    fn is_neutral_segmented(&self, slot: u32) -> bool {
        metrics::column() == Column::Neutral
            && self.has_prop(PropId::AccessibilityRole)
            && self.segmented_members(slot).is_some()
            && !self.grouped_row(slot)
    }

    #[inline]
    fn has_structural_candidates(&self) -> bool {
        match metrics::column() {
            Column::Neutral => {
                self.has_prop(PropId::SemanticTag)
                    || self.has_prop(PropId::Popover)
                    || self.has_prop(PropId::AccessibilityRole)
            }
            Column::Mac => self.has_prop(PropId::Popover),
            Column::Material => self.has_prop(PropId::SemanticTag),
            _ => false,
        }
    }

    fn structural_starts(&self, slot: u32) -> impl Iterator<Item = &StyleProps> {
        // A route header can also be a tablist. The later header rule wins
        // shared rows while the tab bar's top edge still accompanies its bottom.
        let (header, tab_bar, segmented, alert) = match metrics::column() {
            Column::Neutral if self.has_structural_candidates() => (
                self.is_neutral_header_in(slot, Column::Neutral)
                    .then(|| &*HEADER),
                self.is_neutral_tab_bar(slot).then(|| &*TAB_BAR),
                self.is_neutral_segmented(slot).then(|| &*SEGMENTED),
                self.alert_start(slot),
            ),
            Column::Mac if self.has_prop(PropId::Popover) => {
                (None, None, None, self.alert_start(slot))
            }
            Column::Material if self.has_prop(PropId::SemanticTag) => {
                (None, None, None, self.alert_start(slot))
            }
            _ => (None, None, None, None),
        };
        [header, tab_bar, segmented, alert].into_iter().flatten()
    }

    pub(crate) fn style_starts(&self, slot: u32) -> impl Iterator<Item = &StyleProps> {
        self.style_starts_for(slot, [true; 4])
    }

    pub(super) fn style_starts_for(
        &self,
        slot: u32,
        [structural, shorthand, control, bar]: [bool; 4],
    ) -> impl Iterator<Item = &StyleProps> {
        // A style the author names beats a control's own type, and a hosted readout's bar's.
        (structural && self.has_structural_candidates())
            .then(|| self.structural_starts(slot))
            .into_iter()
            .flatten()
            .chain(shorthand.then(|| self.text_style_start(slot)).flatten())
            .chain(control.then(|| self.control_text_start(slot)).flatten())
            .chain(bar.then(|| self.bar_text_start(slot)).flatten())
    }

    /// Effective own rows never alter stored ownership. Inherited text is
    /// resolved separately, including a written clear which bypasses a start.
    pub(crate) fn effective_style(&self, slot: u32) -> Cow<'_, StyleProps> {
        let own = self.style(slot);
        let mut out = Cow::Borrowed(own);
        for start in self.structural_starts(slot) {
            let defaults = start.mask.minus(out.mask.union(own.written));
            if !defaults.is_empty() {
                out.to_mut().copy_rows(start, defaults);
            }
        }
        self.bar_symbol_style(slot, &mut out);
        out
    }

    #[inline]
    fn own_row_ignored(&self, slot: u32, id: StyleId) -> bool {
        let own = &self.styles[slot as usize];
        !own.written.has(id)
            && ((id == StyleId::FontSize && self.control_size_overrides_implied_font(slot))
                || (id == StyleId::TextColor && self.bar_overrides_implied_color(slot)))
    }

    /// The slot whose own row supplies `id` for `slot`: the slot itself when
    /// it sets the row; for a row the schema marks inherited, the nearest
    /// logical ancestor that does; `None` when the initial value applies
    /// (CSS inheritance, LLP 1035.000 D1).
    pub fn inherited_source(&self, slot: u32, id: StyleId) -> Option<u32> {
        let mut cur = Some(slot);
        while let Some(s) = cur {
            let own = &self.styles[s as usize];
            if own.mask.has(id) && !self.own_row_ignored(s, id) {
                return Some(s);
            }
            if self
                .style_starts(s)
                .any(|start| start.mask.has(id) && !own.written.has(id))
            {
                return None;
            }
            if !id.inherited() {
                return None;
            }
            cur = self.parents[s as usize];
        }
        None
    }

    /// The node's rows with the inherited rows in `rows` resolved through the
    /// logical ancestors: an own row stays; a missing inherited row takes the
    /// nearest ancestor's and is marked set; a row no ancestor sets keeps the
    /// initial value, unmarked. Rows outside `rows`, and rows the schema does
    /// not mark inherited, keep the effective own rows, including structural
    /// defaults below stored values and authored clears. One walk.
    pub fn computed_style(&self, slot: u32, rows: StyleMask) -> StyleProps {
        let mut out = self.computed_rows(slot, rows);
        if self.bold_text && (rows.has(StyleId::FontWeight) || out.mask.has(StyleId::FontWeight)) {
            let family = self.computed_source(slot, StyleId::FontFamily).font_family;
            let weight = self.emboldened(slot, out.font_weight, family);
            if weight != out.font_weight {
                // Said, so a host sent the rows paints what was measured.
                out.font_weight = weight;
                out.mask.set(StyleId::FontWeight);
            }
        }
        out
    }

    /// [`Self::computed_style`] as CSS computes it, before Bold Text (LLP
    /// 1115.000 D12.3): what a cascade of its own (an SVG's) starts from.
    pub(crate) fn computed_rows(&self, slot: u32, rows: StyleMask) -> StyleProps {
        let mut out = self.effective_style(slot).into_owned();
        self.copy_inherited(slot, rows, |from, mask| out.copy_rows(from, mask));
        out
    }

    /// The style that supplies row `id` of [`NodeArena::computed_style`]:
    /// one row read without copying a whole style.
    pub fn computed_source(&self, slot: u32, id: StyleId) -> &StyleProps {
        let original = &self.styles[slot as usize];
        if original.mask.has(id)
            && !(id == StyleId::FontSize
                && !original.written.has(StyleId::FontSize)
                && self.control_size_overrides_implied_font(slot))
        {
            return original;
        }
        if id == StyleId::LineHeight {
            return self.line_height_source(slot).0;
        }
        // Only inherited rows walk ancestors. Use row IDs to skip providers
        // without building their styles or consulting the session's theme.
        static STARTS: std::sync::LazyLock<[StyleMask; 4]> = std::sync::LazyLock::new(|| {
            [
                inherited_structural_rows(),
                super::text_style::start_rows(),
                super::control_text::start_rows(),
                super::bar_text::rows(),
            ]
        });
        let inherited = id.inherited();
        let mut starts = STARTS.map(|mask| mask.has(id));
        if !inherited {
            starts[0] = true;
        }
        starts[0] &= self.has_structural_candidates();
        starts[3] &= self.bar_text.start.is_some();
        let check_starts = starts != [false; 4];
        if !inherited {
            if check_starts && !original.written.has(id) {
                if let Some(start) = self
                    .style_starts_for(slot, starts)
                    .find(|start| start.mask.has(id))
                {
                    return start;
                }
            }
            return original;
        }
        let mut cur = Some(slot);
        while let Some(s) = cur {
            let own = &self.styles[s as usize];
            if own.mask.has(id) && !self.own_row_ignored(s, id) {
                return own;
            }
            if check_starts && !own.written.has(id) {
                let start = self
                    .style_starts_for(s, starts)
                    .find(|start| start.mask.has(id));
                if let Some(start) = start {
                    return start;
                }
            }
            cur = self.parents[s as usize];
        }
        // A bare `font-size` style fills what nothing above says (LLP
        // 1115.000 D12.2).
        if let Some((_, style)) = self.bare_text_style(slot, id) {
            return style;
        }
        if self.document_style.mask.has(id) {
            return &self.document_style;
        }
        original
    }

    fn line_height_source(&self, slot: u32) -> (&StyleProps, CascadeSource) {
        let own = self.style(slot);
        if own.mask.has(StyleId::LineHeight) {
            return (own, CascadeSource::Row(slot));
        }
        let mut winner = (own, CascadeSource::Initial);
        self.copy_cascade(
            slot,
            StyleMask::of(StyleId::LineHeight),
            |rows, _, source| {
                winner = (rows, source);
            },
        );
        winner
    }

    pub(crate) fn provenance_source(&self, slot: u32, id: StyleId) -> Option<u32> {
        if id != StyleId::LineHeight {
            return self.inherited_source(slot, id);
        }
        let (rows, source) = self.line_height_source(slot);
        match source {
            CascadeSource::Row(from) => Some(from),
            CascadeSource::Body(from) if from != slot => Some(from),
            _ if self.style(slot).written.has(StyleId::LineHeight) => {
                source.text_style_slot(self, rows)
            }
            _ => None,
        }
    }

    /// The slot whose text style supplies row `id` (LLP 1115.000 D12.2).
    /// A shorthand takes precedence over inheritance, a bare `font-size`
    /// fills an unsaid row, and iOS body leading can supply `line-height`.
    pub fn text_style_source(&self, slot: u32, id: StyleId) -> Option<u32> {
        if id == StyleId::LineHeight {
            let (rows, source) = self.line_height_source(slot);
            return source.text_style_slot(self, rows);
        }
        let mut cur = Some(slot);
        while let Some(s) = cur {
            let own = &self.styles[s as usize];
            if own.mask.has(id) && !self.own_row_ignored(s, id) {
                return None;
            }
            if self
                .text_style_start(s)
                .is_some_and(|start| start.mask.has(id) && !own.written.has(id))
            {
                return Some(s);
            }
            if self
                .style_starts(s)
                .any(|start| start.mask.has(id) && !own.written.has(id))
                || !id.inherited()
            {
                return None;
            }
            cur = self.parents[s as usize];
        }
        self.bare_text_style(slot, id).map(|(s, _)| s)
    }

    /// The computed text style without copying unrelated rows.
    pub fn text_style(&self, slot: u32) -> crate::text::TextStyle {
        let mut style =
            crate::text::TextStyle::from_rows(&self.styles[slot as usize], |rows, take| {
                self.copy_inherited(slot, rows, take)
            });
        if self.strong_text(slot) {
            style.font_weight = crate::text::css_bolder(style.font_weight);
        }
        self.embolden(slot, &mut style);
        style
    }

    /// Inherited values for comparison across a topology change.
    pub(crate) fn computed_inherited(&self, slot: u32) -> InheritedStyle {
        let mut out = InheritedStyle::new(&self.styles[slot as usize]);
        self.copy_inherited(slot, StyleMask::INHERITED, |from, mask| {
            out.copy_rows(from, mask)
        });
        if self.bold_text {
            let weight = self.computed_source(slot, StyleId::FontWeight).font_weight;
            let family = self.computed_source(slot, StyleId::FontFamily).font_family;
            let bold = StyleProps::default().with_rows(|rows| {
                rows.font_weight = self.emboldened(slot, weight, family);
            });
            out.copy_rows(&bold, StyleMask::of(StyleId::FontWeight));
        }
        out
    }

    pub(super) fn copy_inherited(
        &self,
        slot: u32,
        rows: StyleMask,
        mut copy: impl FnMut(&StyleProps, StyleMask),
    ) {
        self.copy_cascade(slot, rows, |from, mask, _| copy(from, mask));
    }

    fn copy_cascade<'a>(
        &'a self,
        slot: u32,
        rows: StyleMask,
        mut copy: impl FnMut(&'a StyleProps, StyleMask, CascadeSource),
    ) {
        let effective_mask = |s: u32, style: &StyleProps, want: StyleMask| {
            let mut mask = style.mask;
            if want.has(StyleId::FontSize)
                && mask.has(StyleId::FontSize)
                && self.own_row_ignored(s, StyleId::FontSize)
            {
                mask = mask.minus(StyleMask::of(StyleId::FontSize));
            }
            if want.has(StyleId::TextColor)
                && mask.has(StyleId::TextColor)
                && self.own_row_ignored(s, StyleId::TextColor)
            {
                mask = mask.minus(StyleMask::of(StyleId::TextColor));
            }
            mask
        };
        let own = &self.styles[slot as usize];
        let own_mask = effective_mask(slot, own, rows);
        let mut pending = rows.intersect(StyleMask::INHERITED).minus(own_mask);
        if pending.is_empty() {
            return;
        }
        static STARTS: std::sync::LazyLock<[StyleMask; 4]> = std::sync::LazyLock::new(|| {
            [
                inherited_structural_rows(),
                super::text_style::start_rows(),
                super::control_text::start_rows(),
                super::bar_text::rows(),
            ]
        });
        let has_structural = self.has_structural_candidates();
        let has_bar = self.bar_text.start.is_some();
        let is_ios = metrics::column() == Column::Ios;
        let bare_mask = STARTS[1];
        let mut cur = Some(slot);
        // Per row, the nearest bare `font-size` style on the way up whose
        // node does not write the row (LLP 1115.000 D12.2): a style gives
        // two rows, so two fills at most.
        let mut bare = [None; 2];
        let mut claimed = StyleMask::default();
        let mut inherited_body = None;
        while !pending.is_empty() {
            let Some(p) = cur else { break };
            let ancestor: &StyleProps = &self.styles[p as usize];
            if pending.intersects(bare_mask) && !ancestor.relative.is_empty() {
                if let Some(rows) = self.bare_style_rows(p) {
                    let claim = rows.mask.minus(ancestor.written).minus(claimed);
                    if let Some(free) = bare.iter_mut().find(|b| b.is_none()) {
                        if !claim.is_empty() {
                            *free = Some((p, rows, claim));
                            claimed = claimed.union(claim);
                        }
                    }
                }
            }
            let mask = effective_mask(p, ancestor, pending);
            let found = pending.intersect(mask);
            if !found.is_empty() {
                copy(ancestor, found, CascadeSource::Row(p));
                pending = pending.minus(found);
                if pending.is_empty() {
                    break;
                }
            }
            let starts = [
                has_structural && pending.intersects(STARTS[0]),
                !ancestor.relative.is_empty() && pending.intersects(STARTS[1]),
                pending.intersects(STARTS[2]),
                has_bar && pending.intersects(STARTS[3]),
            ];
            if starts != [false; 4] {
                for start in self.style_starts_for(p, starts) {
                    let stopped = pending.intersect(start.mask).minus(ancestor.written);
                    if !stopped.is_empty() {
                        copy(start, stopped, CascadeSource::Start(p));
                        pending = pending.minus(stopped);
                    }
                }
            }
            if is_ios && pending.has(StyleId::LineHeight) && inherited_body.is_none() {
                inherited_body = self.inherited_body_leading(p);
            }
            cur = self.parents[p as usize];
        }
        if let Some((from, body)) = inherited_body {
            if pending.has(StyleId::LineHeight) {
                let row = StyleMask::of(StyleId::LineHeight);
                copy(body, row, CascadeSource::Body(from));
                pending = pending.minus(row);
            }
        }
        // What nothing above says, a bare style fills.
        for (from, style, claim) in bare.into_iter().flatten() {
            let found = pending.intersect(claim);
            if !found.is_empty() {
                copy(style, found, CascadeSource::Bare(from));
                pending = pending.minus(found);
            }
        }
        let found = pending.intersect(self.document_style.mask);
        if !found.is_empty() {
            copy(&self.document_style, found, CascadeSource::Initial);
            pending = pending.minus(found);
        }
        if is_ios && pending.has(StyleId::LineHeight) {
            if let Some(body) = self.implicit_body_leading(slot) {
                copy(
                    body,
                    StyleMask::of(StyleId::LineHeight),
                    CascadeSource::Body(slot),
                );
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn structural_mask_matches_every_inherited_default() {
        let built = HEADER
            .mask
            .union(TAB_BAR.mask)
            .union(SEGMENTED.mask)
            .union(NodeArena::alert_rows());
        assert_eq!(
            inherited_structural_rows(),
            built.intersect(StyleMask::INHERITED)
        );
    }
}
