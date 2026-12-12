//! Neutral top-layer defaults, and the Mac's menu inset and rows; the host
//! admits and opens the retained subtree.
use super::*;
use crate::{
    generated::metric,
    style::{metrics, BoxShadow, BoxShadows, Color, ColorValue, Vec2},
    Dimension, StyleValue,
};
use std::sync::LazyLock;

#[derive(Clone, Debug, Default)]
pub(crate) struct State {
    pub prefixes: SlotSet,
    /// Dialogs whose host needs a viewport box before presenting them.
    pub measured_dialogs: SlotSet,
    /// Popovers a shown source opened as choosers (`set_popover_source_visible`).
    pub choosers: SlotSet,
    /// Top-layer boxes the host shows now (`Kernel::set_shown_top_layer`).
    pub shown: SlotSet,
}

impl State {
    pub fn clear(&mut self) {
        self.measured_dialogs.clear();
        self.prefixes.clear();
        self.choosers.clear();
        self.shown.clear();
    }

    pub fn remove(&mut self, slot: u32) {
        self.measured_dialogs.remove(slot);
        self.prefixes.remove(slot);
        self.choosers.remove(slot);
        self.shown.remove(slot);
    }
}

fn rows(values: &[(StyleId, &str)]) -> StyleProps {
    let mut s = StyleProps::default();
    for (id, value) in values {
        s.set_dynamic(
            *id,
            &value
                .parse::<f64>()
                .map(StyleValue::Number)
                .unwrap_or_else(|_| StyleValue::Text((*value).into())),
        )
        .expect("alert CSS row");
    }
    s
}
fn metric_row(s: &mut StyleProps, id: StyleId, metric: usize) {
    let n = metrics::length_in(metric, metrics::Column::Neutral, 16., 16.).unwrap();
    s.set_dynamic(id, &StyleValue::Number(n as f64))
        .expect("alert metric");
}
fn drop_shadow(s: &mut StyleProps, y: usize, blur: usize, alpha: usize) {
    let px = |m| metrics::length_in(m, metrics::Column::Neutral, 16., 16.).unwrap();
    let crate::MetricValue::Number(alpha) = crate::generated::METRICS[alpha].neutral() else {
        unreachable!()
    };
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    // Construct the typed shadow directly instead of invoking the optionally
    // linked CSS shadow parser, which is absent in production wasm builds that
    // author no `box-shadow`.
    s.box_shadow = BoxShadows(vec![BoxShadow {
        color: Some(ColorValue::Fixed(Color::rgba(0, 0, 0, a))),
        offset: Vec2 { x: 0.0, y: px(y) },
        blur: px(blur),
        spread: 0.0,
        inset: false,
    }]);
    s.mask.set(StyleId::BoxShadow);
}
static ALERT: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut s = rows(&[
        (StyleId::Display, "flex"),
        (StyleId::FlexWrap, "wrap"),
        (StyleId::BoxSizing, "border-box"),
        (StyleId::TextAlign, "start"),
        (
            StyleId::BackgroundColor,
            "-exact-secondary-grouped-background",
        ),
        (StyleId::TextColor, "-exact-label"),
        (StyleId::OverflowX, "auto"),
        (StyleId::OverflowY, "auto"),
    ]);
    for id in [
        StyleId::PaddingTop,
        StyleId::PaddingRight,
        StyleId::PaddingBottom,
        StyleId::PaddingLeft,
    ] {
        metric_row(&mut s, id, metric::ALERT_PADDING);
    }
    for id in [
        StyleId::BorderRadiusTopLeft,
        StyleId::BorderRadiusTopRight,
        StyleId::BorderRadiusBottomRight,
        StyleId::BorderRadiusBottomLeft,
    ] {
        metric_row(&mut s, id, metric::SURFACE_RADIUS);
    }
    metric_row(&mut s, StyleId::RowGap, metric::ALERT_GAP);
    metric_row(&mut s, StyleId::ColumnGap, metric::ALERT_ACTION_GAP);
    drop_shadow(
        &mut s,
        metric::MODAL_SHADOW_Y,
        metric::MODAL_SHADOW_BLUR,
        metric::MODAL_SHADOW_ALPHA,
    );
    s
});
fn surface(s: &mut StyleProps, y: usize, blur: usize, alpha: usize) {
    for id in [
        StyleId::BorderRadiusTopLeft,
        StyleId::BorderRadiusTopRight,
        StyleId::BorderRadiusBottomRight,
        StyleId::BorderRadiusBottomLeft,
    ] {
        metric_row(s, id, metric::SURFACE_RADIUS);
    }
    drop_shadow(s, y, blur, alpha);
}

/// What a node is to the Mac menu it stands in (LLP 1021 D4): a native
/// button whose author wrote no `buttonStyle`, sized as an `NSMenu` item;
/// an `hr`, spaced as a separator item; or a `role="group"` section,
/// whose own buttons and `hr`s are rows too.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum MacMenuPart {
    Button,
    Separator,
    Section,
}

/// A menu metric's value in the Mac's column, which holds a number for each.
pub(crate) fn mac_menu_metric(row: usize) -> f32 {
    metrics::length_in(row, metrics::Column::Mac, 16., 16.).unwrap()
}
static POPOVER: LazyLock<StyleProps> = LazyLock::new(|| {
    rows(&[
        (StyleId::OverflowX, "auto"),
        (StyleId::OverflowY, "auto"),
        (StyleId::MarginTop, "4"),
        (StyleId::MarginBottom, "4"),
    ])
});
/// Anchor-inset popovers keep `margin: 0` in the neutral look (`host/web/neutral.css`).
static POPOVER_ANCHOR: LazyLock<StyleProps> =
    LazyLock::new(|| rows(&[(StyleId::OverflowX, "auto"), (StyleId::OverflowY, "auto")]));
static SURFACE: LazyLock<StyleProps> = LazyLock::new(|| {
    rows(&[
        (StyleId::OverflowX, "auto"),
        (StyleId::OverflowY, "auto"),
        (
            StyleId::BackgroundColor,
            "-exact-secondary-grouped-background",
        ),
        (StyleId::TextColor, "-exact-label"),
    ])
});
static RAISED: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut s = SURFACE.clone();
    for id in [StyleId::MarginTop, StyleId::MarginBottom] {
        s.set_dynamic(id, &StyleValue::Number(4.)).unwrap();
    }
    surface(
        &mut s,
        metric::RAISED_SHADOW_Y,
        metric::RAISED_SHADOW_BLUR,
        metric::RAISED_SHADOW_ALPHA,
    );
    s
});
static RAISED_ANCHOR: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut s = SURFACE.clone();
    surface(
        &mut s,
        metric::RAISED_SHADOW_Y,
        metric::RAISED_SHADOW_BLUR,
        metric::RAISED_SHADOW_ALPHA,
    );
    s
});
/// An `NSMenu` leaves this much space above and below its items and insets
/// their highlight by the same amount at either end. This padding is visible
/// only when Exact paints the menu (LLP 1021 D4).
static MAC_MENU: LazyLock<StyleProps> = LazyLock::new(|| {
    let inset = mac_menu_metric(metric::MENU_PADDING);
    let mut s = StyleProps::default();
    for id in [
        StyleId::PaddingTop,
        StyleId::PaddingRight,
        StyleId::PaddingBottom,
        StyleId::PaddingLeft,
    ] {
        s.set_dynamic(id, &StyleValue::Number(inset as f64))
            .expect("menu inset");
    }
    s
});
static DIALOG: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut s = SURFACE.clone();
    for id in [
        StyleId::PaddingTop,
        StyleId::PaddingRight,
        StyleId::PaddingBottom,
        StyleId::PaddingLeft,
    ] {
        s.set_dynamic(id, &StyleValue::Text("1em".into())).unwrap();
    }
    surface(
        &mut s,
        metric::MODAL_SHADOW_Y,
        metric::MODAL_SHADOW_BLUR,
        metric::MODAL_SHADOW_ALPHA,
    );
    s
});
/// Material 3's modal dialog surface on Android (`SurfaceContainerHigh`,
/// 28 dp corners, 24 dp padding; LLP 1115.001 D10, `top/look.rs`), applied
/// under authored styles so an unpainted plain `<dialog>` carries the
/// platform surface while authored styles still win.
static MATERIAL_DIALOG: LazyLock<StyleProps> = LazyLock::new(|| {
    rows(&[
        (StyleId::OverflowX, "auto"),
        (StyleId::OverflowY, "auto"),
        (
            StyleId::BackgroundColor,
            "-exact-tertiary-grouped-background",
        ),
        (StyleId::TextColor, "-exact-label"),
        (StyleId::PaddingTop, "24"),
        (StyleId::PaddingRight, "24"),
        (StyleId::PaddingBottom, "24"),
        (StyleId::PaddingLeft, "24"),
        (StyleId::BorderRadiusTopLeft, "28"),
        (StyleId::BorderRadiusTopRight, "28"),
        (StyleId::BorderRadiusBottomRight, "28"),
        (StyleId::BorderRadiusBottomLeft, "28"),
    ])
});
static TEXT: LazyLock<StyleProps> = LazyLock::new(|| {
    rows(&[
        (StyleId::FlexBasis, "100%"),
        (StyleId::TextColor, "-exact-secondary-label"),
    ])
});
static LAST_TEXT: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut s = TEXT.clone();
    metric_row(&mut s, StyleId::MarginBottom, metric::ALERT_MESSAGE_GAP);
    s
});
static BUTTON: LazyLock<StyleProps> = LazyLock::new(|| {
    rows(&[
        (StyleId::FlexGrow, "1"),
        (StyleId::FlexShrink, "1"),
        (StyleId::FlexBasis, "0%"),
    ])
});
// An alert the compiler grouped (`alertPart`, contract/lower/src/alert_parts.rs)
// is a column: its message box shrinks to fit the dialog's ceiling and
// scrolls, while its title, a prompt's field and its actions keep their size
// (host/web/index.html).
static GROUPED: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut s = ALERT.clone();
    s.set_dynamic(StyleId::FlexDirection, &StyleValue::Text("column".into()))
        .expect("alert CSS row");
    s.set_dynamic(StyleId::FlexWrap, &StyleValue::Text("nowrap".into()))
        .expect("alert CSS row");
    s
});
// Its title (unless it is the label's prefix, layout/alert.rs) and a prompt's
// field keep their size and read as the message does
static KEPT: LazyLock<StyleProps> = LazyLock::new(|| {
    rows(&[
        (StyleId::FlexShrink, "0"),
        (StyleId::TextColor, "-exact-secondary-label"),
    ])
});
static MESSAGE: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut s = rows(&[
        (StyleId::FlexGrow, "0"),
        (StyleId::FlexShrink, "1"),
        (StyleId::MinHeight, "0"),
        (StyleId::OverflowX, "auto"),
        (StyleId::OverflowY, "auto"),
    ]);
    metric_row(&mut s, StyleId::RowGap, metric::ALERT_GAP);
    s
});
// Room at its inline end for an overlay scroll indicator, which draws there
// beside the words: on the right, and on the left in right-to-left text,
// where the layout mirrors the sides it set (`StyleProps::inline_relative`;
// host/web/neutral.css's `padding-inline-end`)
static MESSAGE_BOX: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut s = MESSAGE.clone();
    metric_row(&mut s, StyleId::PaddingRight, metric::ALERT_SCROLL_GUTTER);
    s
});
// Its texts read as a flat alert's do. The box leaves color to them, so a
// text that inherits its color takes the alert's.
static MESSAGE_TEXT: LazyLock<StyleProps> =
    LazyLock::new(|| rows(&[(StyleId::TextColor, "-exact-secondary-label")]));
// Its actions wrap in a row, `ALERT_MESSAGE_GAP` below a row above them
// (ACTIONS), as a flat alert's buttons are below its last text; under only the
// label's title (an empty message box), the alert's gap alone (ACTIONS_FIRST)
static ACTIONS_FIRST: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut s = rows(&[(StyleId::FlexShrink, "0"), (StyleId::FlexWrap, "wrap")]);
    metric_row(&mut s, StyleId::RowGap, metric::ALERT_GAP);
    metric_row(&mut s, StyleId::ColumnGap, metric::ALERT_ACTION_GAP);
    s
});
static ACTIONS: LazyLock<StyleProps> = LazyLock::new(|| {
    let mut s = ACTIONS_FIRST.clone();
    metric_row(&mut s, StyleId::MarginTop, metric::ALERT_MESSAGE_GAP);
    s
});
impl NodeArena {
    /// An alert's defaults read its children: whether it is grouped or a
    /// part box empty (its own and, for its actions' margin, its
    /// siblings'), and a row's place among them. Restyle them when
    /// `parent`'s children change.
    pub(crate) fn alert_children_changed(
        &self,
        layout: &mut dyn crate::layout::LayoutMirror,
        parent: u32,
        node: taffy::NodeId,
    ) {
        if !self.neutral_alert(parent) && !self.alert_group(parent) {
            return;
        }
        layout.restyle(self, parent, node);
        let siblings = match self.parent(parent) {
            Some(alert) if self.alert_group(parent) => self.children(alert),
            _ => &[],
        };
        for child in self.children(parent).iter().chain(siblings) {
            if let Some(node) = self.taffy(*child) {
                layout.restyle(self, *child, node);
                layout.mark_dirty(node);
            }
        }
    }

    pub(crate) fn alert_title_style(&self, slot: u32) -> StyleProps {
        let mut title = self.computed_style(slot, StyleMask::INHERITED);
        title.font_size = metrics::length_in(
            metric::ALERT_TITLE,
            metrics::Column::Neutral,
            title.font_size,
            self.root_font_size(),
        )
        .unwrap();
        title.font_weight = self.emboldened(slot, 600, title.font_family);
        title
    }

    pub(crate) fn has_alert_prefix(&self, slot: u32) -> bool {
        self.alert_state.prefixes.contains(slot)
    }

    pub(crate) fn set_alert_prefix(&mut self, slot: u32, present: bool) {
        if present {
            self.alert_state.prefixes.insert(slot);
        } else {
            self.alert_state.prefixes.remove(slot);
        }
    }

    pub(crate) fn neutral_alert(&self, slot: u32) -> bool {
        metrics::column() == metrics::Column::Neutral
            && self.props(slot).str(PropId::SemanticTag) == Some("dialog")
            && self.props(slot).str(PropId::AccessibilityRole) == Some("alertdialog")
    }
    pub(crate) fn neutral_content_popover(&self, slot: u32) -> bool {
        metrics::column() == metrics::Column::Neutral
            && self.props(slot).str(PropId::Popover).is_some()
            && !matches!(
                self.props(slot).str(PropId::AccessibilityRole),
                Some("menu" | "alertdialog")
            )
    }
    fn is_alert_button(&self, slot: u32) -> bool {
        self.is_button(slot) || self.is_native_button(slot)
    }
    fn alert_part(&self, slot: u32) -> Option<&str> {
        self.props(slot).str(PropId::AlertPart)
    }
    /// Whether `slot` is a neutral alert the compiler grouped: its buttons
    /// are in its `actions` box.
    pub(crate) fn grouped_alert(&self, slot: u32) -> bool {
        self.neutral_alert(slot)
            && self
                .children(slot)
                .iter()
                .any(|c| self.alert_part(*c) == Some("actions"))
    }
    /// Whether `slot` is a grouped neutral alert's `message` or `actions`
    /// box, whose children take the alert's defaults too.
    pub(crate) fn alert_group(&self, slot: u32) -> bool {
        metrics::column() == metrics::Column::Neutral
            && matches!(self.alert_part(slot), Some("message" | "actions"))
            && self.parent(slot).is_some_and(|p| self.neutral_alert(p))
    }
    pub(crate) fn alert_context(&self, slot: u32) -> u8 {
        match metrics::column() {
            metrics::Column::Mac => {
                if !self.has_prop(PropId::Popover) {
                    return 0;
                }
                return if self.menu_popover(slot) { 18 } else { 0 };
            }
            metrics::Column::Material => {
                if !self.has_prop(PropId::SemanticTag) {
                    return 0;
                }
                let props = self.props(slot);
                return if props.str(PropId::SemanticTag) == Some("dialog")
                    && props.str(PropId::AccessibilityRole) != Some("alertdialog")
                    && props.str(PropId::Popover).is_none()
                {
                    23
                } else {
                    0
                };
            }
            metrics::Column::Neutral => {}
            _ => return 0,
        }
        let has_popover = self.has_prop(PropId::Popover);
        let has_semantic = self.has_prop(PropId::SemanticTag);
        if !has_popover && !has_semantic {
            return 0;
        }
        let props = self.props(slot);
        if !props.is_empty() {
            if has_popover
                && props.str(PropId::Popover).is_some()
                && props.str(PropId::AccessibilityRole) != Some("menu")
            {
                let anchored = crate::position_try::anchor::uses_anchor(self.style(slot));
                // A retained popover must relayout when its role or anchor insets change defaults.
                return match (
                    props.bool(PropId::DefaultSurface) == Some(true),
                    self.neutral_content_popover(slot),
                    anchored,
                ) {
                    (false, false, false) => 14,
                    (true, false, false) => 15,
                    (false, true, false) => 16,
                    (true, true, false) => 17,
                    (false, false, true) => 19,
                    (true, false, true) => 20,
                    (false, true, true) => 21,
                    (true, true, true) => 22,
                };
            }
            if has_semantic && props.str(PropId::SemanticTag) == Some("dialog") {
                if props.str(PropId::AccessibilityRole) != Some("alertdialog") {
                    return 13;
                }
                return if self.grouped_alert(slot) { 5 } else { 1 };
            }
        }
        if !has_semantic {
            return 0;
        }
        let Some(parent) = self.parent(slot) else {
            return 0;
        };
        if self.alert_group(parent) {
            return match self.alert_part(parent) {
                Some("message") => 10,
                _ if self.is_alert_button(slot) => 2,
                _ => 0,
            };
        }
        if !self.neutral_alert(parent) {
            return 0;
        }
        if self.grouped_alert(parent) {
            return match self.alert_part(slot) {
                Some("message" | "actions") if self.children(slot).is_empty() => 8,
                Some("message") => 7,
                Some("actions")
                    if self
                        .children(parent)
                        .iter()
                        .take_while(|row| **row != slot)
                        .all(|row| {
                            self.alert_part(*row) == Some("message")
                                && self.children(*row).is_empty()
                        }) =>
                {
                    12
                }
                Some("actions") => 9,
                _ => 6,
            };
        }
        if self.is_alert_button(slot) {
            return 2;
        }
        let next_button = self
            .children(parent)
            .windows(2)
            .any(|pair| pair[0] == slot && self.is_alert_button(pair[1]));
        if next_button {
            4
        } else {
            3
        }
    }

    pub(crate) fn is_mac_menu_popover(&self, slot: u32) -> bool {
        self.menu_popover(slot)
    }

    pub(crate) fn is_mac_menu_section_in_popover(&self, slot: u32) -> bool {
        self.menu_section(slot) && self.parent(slot).is_some_and(|p| self.menu_popover(p))
    }

    fn menu_popover(&self, slot: u32) -> bool {
        let props = self.props(slot);
        props.str(PropId::Popover).is_some() && props.str(PropId::AccessibilityRole) == Some("menu")
    }

    fn menu_content(&self, slot: u32) -> bool {
        let props = self.props(slot);
        props.str(PropId::Popover).is_none() && props.bool(PropId::ContextPreview) != Some(true)
    }

    fn menu_section(&self, slot: u32) -> bool {
        self.props(slot).str(PropId::AccessibilityRole) == Some("group")
            && self.menu_content(slot)
            && self.node_type(slot) != NodeType::Pressable
            && !self.is_native_button(slot)
    }

    /// What `slot` is as a row, wherever it stands: [`Self::mac_menu_part`]
    /// says whether it stands in a menu.
    pub(crate) fn mac_menu_row(&self, slot: u32) -> Option<MacMenuPart> {
        if !self.menu_content(slot) {
            return None;
        }
        if self.is_native_button(slot) && self.props(slot).str(PropId::ButtonStyle).is_none() {
            Some(MacMenuPart::Button)
        } else if self.props(slot).str(PropId::SemanticTag) == Some("hr") {
            Some(MacMenuPart::Separator)
        } else {
            None
        }
    }

    /// `slot`'s part in a menu on the Mac: a child of a `role="menu"`
    /// popover, or of a section of one. A popover written among the rows (a
    /// submenu) and a context menu's preview are no rows, as the Mac's own
    /// menu reads them (`menuRows`, `MenuShape.swift`).
    pub(crate) fn mac_menu_part(&self, slot: u32) -> Option<MacMenuPart> {
        if metrics::column() != metrics::Column::Mac || !self.has_prop(PropId::Popover) {
            return None;
        }
        let parent = self.parent(slot)?;
        if self.menu_popover(parent) {
            self.mac_menu_row(slot)
                .or_else(|| self.menu_section(slot).then_some(MacMenuPart::Section))
        } else if self.menu_section(parent)
            && self.parent(parent).is_some_and(|p| self.menu_popover(p))
        {
            self.mac_menu_row(slot)
        } else {
            None
        }
    }

    /// A Mac menu's row as an `NSMenu` lays out an item (`menu-row-height`,
    /// `menu-row-padding-inline`, `menu-separator-height`), on each side its
    /// author wrote nothing for. A button gets the item's minimum height up
    /// to an authored maximum, and its title stands the item's inset from
    /// either end. An `hr` has the same inset and a separator item's margin
    /// box height. Its line stays the `hr`'s, where AppKit draws its own.
    pub(crate) fn mac_menu_layout(
        &self,
        slot: u32,
        style: &StyleProps,
        env: &crate::Env,
        s: &mut taffy::style::Style,
    ) {
        use taffy::style::{Dimension, LengthPercentage as Lp, LengthPercentageAuto as Lpa};
        let written = self.style(slot).written;
        match self.mac_menu_part(slot) {
            Some(MacMenuPart::Button) => {
                let inset = Lp::length(mac_menu_metric(metric::MENU_ROW_PADDING_INLINE));
                if !written.has(StyleId::PaddingLeft) {
                    s.padding.left = inset;
                }
                if !written.has(StyleId::PaddingRight) {
                    s.padding.right = inset;
                }
                if !written.has(StyleId::Height) && !written.has(StyleId::MinHeight) {
                    let floor = mac_menu_metric(metric::MENU_ROW_HEIGHT);
                    let max = if written.has(StyleId::MaxHeight) {
                        style.max_height.resolve(env)
                    } else {
                        crate::Dimension::Auto
                    };
                    match max {
                        crate::Dimension::Auto => s.min_size.height = Dimension::length(floor),
                        crate::Dimension::Points(max) => {
                            s.min_size.height = Dimension::length(floor.min(max.max(0.)));
                        }
                        // Under a maximum that is no fixed length (a
                        // percentage, a size keyword) the row keeps its
                        // content's height.
                        _ => {}
                    }
                }
            }
            Some(MacMenuPart::Separator) => {
                let inset = mac_menu_metric(metric::MENU_ROW_PADDING_INLINE);
                let [above, _, below, _] = style.border_widths_in(env);
                let space =
                    (mac_menu_metric(metric::MENU_SEPARATOR_HEIGHT) - above - below).max(0.);
                let top = (space / 2.).floor();
                for (row, side, value) in [
                    (StyleId::MarginLeft, &mut s.margin.left, inset),
                    (StyleId::MarginRight, &mut s.margin.right, inset),
                    (StyleId::MarginTop, &mut s.margin.top, top),
                    (StyleId::MarginBottom, &mut s.margin.bottom, space - top),
                ] {
                    if !written.has(row) {
                        *side = Lpa::length(value);
                    }
                }
            }
            _ => {}
        }
    }
    pub(crate) fn alert_start(&self, slot: u32) -> Option<&StyleProps> {
        match self.alert_context(slot) {
            1 => Some(&ALERT),
            2 => Some(&BUTTON),
            3 => Some(&TEXT),
            4 => Some(&LAST_TEXT),
            5 => Some(&GROUPED),
            6 => Some(&KEPT),
            7 => Some(&MESSAGE_BOX),
            8 => None,
            9 => Some(&ACTIONS),
            10 => Some(&MESSAGE_TEXT),
            12 => Some(&ACTIONS_FIRST),
            13 => Some(&DIALOG),
            14 | 16 => Some(&POPOVER),
            15 | 17 => Some(&RAISED),
            18 => Some(&MAC_MENU),
            19 | 21 => Some(&POPOVER_ANCHOR),
            20 | 22 => Some(&RAISED_ANCHOR),
            23 => Some(&MATERIAL_DIALOG),
            _ => None,
        }
    }
    pub(crate) fn alert_rows() -> StyleMask {
        [
            &ALERT,
            &TEXT,
            &LAST_TEXT,
            &BUTTON,
            &GROUPED,
            &KEPT,
            &MESSAGE_BOX,
            &MESSAGE_TEXT,
            &ACTIONS,
            &ACTIONS_FIRST,
            &DIALOG,
            &MATERIAL_DIALOG,
            &POPOVER,
            &RAISED,
            &MAC_MENU,
        ]
        .into_iter()
        .fold(StyleMask::EMPTY, |mask, s| mask.union(s.mask))
    }
    pub(crate) fn alert_layout(&self, slot: u32, s: &mut taffy::style::Style) {
        // A part box its `if` leaves empty takes no room. The compiler writes
        // the box's `display`, which a default row cannot override
        // (`effective_style`), so the layout leaves it out here (the web says
        // it with `!important`).
        let context = self.alert_context(slot);
        if context == 8 {
            s.display = taffy::Display::None;
            return;
        }
        let content_popover = self.neutral_content_popover(slot);
        if !content_popover && !self.neutral_alert(slot) && !matches!(context, 13 | 23) {
            return;
        }
        let own = self.style(slot).mask.union(self.style(slot).written);
        let em = self.computed_source(slot, StyleId::FontSize).font_size;
        let px =
            |m| metrics::length_in(m, metrics::Column::Neutral, em, self.root_font_size()).unwrap();
        if content_popover {
            // The neutral sheet's 1rem follows the page, even under an authored font.
            let padding = taffy::style::LengthPercentage::length(px(metric::POPOVER_PADDING));
            for (row, side) in [
                (StyleId::PaddingTop, &mut s.padding.top),
                (StyleId::PaddingRight, &mut s.padding.right),
                (StyleId::PaddingBottom, &mut s.padding.bottom),
                (StyleId::PaddingLeft, &mut s.padding.left),
            ] {
                if !own.has(row) {
                    *side = padding;
                }
            }
            return;
        }
        if self.neutral_alert(slot) && !own.has(StyleId::Width) {
            s.size.width = taffy::style::Dimension::length(
                px(metric::ALERT_WIDTH)
                    .min((self.env().viewport_width - px(metric::ALERT_MARGIN)).max(0.)),
            );
        }
        // Chromium's modal dialog UA ceiling: calc(100% - 2em - 6px),
        // measured independently of the Neutral sheet's authored width.
        let ceiling = Dimension::Calc(100., -2. * em - 6.).floor_lpa(self.env());
        if !own.has(StyleId::MaxWidth) {
            s.max_size.width = ceiling.into();
        }
        if !own.has(StyleId::MaxHeight) {
            s.max_size.height = ceiling.into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_default_shadows_match_css_grammar_without_parsing() {
        let check = |s: &StyleProps, y: usize, blur: usize, alpha: usize| {
            let px = |m| metrics::length_in(m, metrics::Column::Neutral, 16., 16.).unwrap();
            let crate::MetricValue::Number(a) = crate::generated::METRICS[alpha].neutral() else {
                unreachable!()
            };
            let css = format!("0 {}px {}px rgb(0 0 0 / {a})", px(y), px(blur));
            assert!(s.mask.has(StyleId::BoxShadow));
            assert_eq!(s.box_shadow, BoxShadows::check(&css).unwrap());
        };
        check(
            &ALERT,
            metric::MODAL_SHADOW_Y,
            metric::MODAL_SHADOW_BLUR,
            metric::MODAL_SHADOW_ALPHA,
        );
        check(
            &RAISED,
            metric::RAISED_SHADOW_Y,
            metric::RAISED_SHADOW_BLUR,
            metric::RAISED_SHADOW_ALPHA,
        );
        check(
            &DIALOG,
            metric::MODAL_SHADOW_Y,
            metric::MODAL_SHADOW_BLUR,
            metric::MODAL_SHADOW_ALPHA,
        );
    }
}
