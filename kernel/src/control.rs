//! Form controls by their HTML names (LLP 1069.001): which widget a
//! `Control` node is, the size a host shows before it reports its own, and a
//! `select`'s options as every host reads them.
//!
//! The rules here are HTML's, so the runner can hold every host to them: a
//! select's value is one of its enabled options' values.

use crate::generated::{NodeType, PropId, StyleId};
use crate::id::ViewId;
use crate::kernel::{Kernel, NodeRef};
use crate::props::PropList;

/// Which platform control a `Control` node is, by its `type` prop (and a
/// checkbox's role).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    /// `input type="checkbox"`.
    Checkbox,
    /// `input type="checkbox" switch`.
    Switch,
    /// `input type="radio"` (x2apps survey #2): one of the radios of its
    /// `name` ([`Kernel::radio_group`]).
    Radio,
    /// `input type="file"` (LLP 1069.002).
    File,
    /// `select`, its options the node's children.
    Select,
    /// `input type="range"`.
    Range,
    /// `input type="date"`: `yyyy-mm-dd`.
    Date,
    /// `input type="time"`: `hh:mm`, or with seconds.
    Time,
    /// `input type="datetime-local"`: a date, `T`, a time; no zone.
    DateTimeLocal,
    /// `button appearance="auto"`: the platform's button (LLP 1069.011),
    /// its title and image its children.
    Button,
    /// `progress` with no `value`: HTML's indeterminate progress, shown as
    /// the platform's activity indicator (LLP 1069.001, amended 2026-10-07).
    Progress,
    /// `progress` with a `value`: HTML's determinate progress bar, the
    /// platform's own ([`Progress`]; LLP 1116 D8).
    ProgressBar,
}

impl ControlKind {
    /// The kind of a node, or `None` when it is not a `Control`.
    pub fn of(node_type: NodeType, props: &PropList) -> Option<ControlKind> {
        if node_type != NodeType::Control {
            return None;
        }
        Some(match props.str(PropId::Type) {
            Some("button") => ControlKind::Button,
            Some("progress")
                if props.get(PropId::Value).is_some() || props.get(PropId::Start).is_some() =>
            {
                ControlKind::ProgressBar
            }
            Some("progress") => ControlKind::Progress,
            Some("file") => ControlKind::File,
            Some("select") => ControlKind::Select,
            Some("range") => ControlKind::Range,
            Some("date") => ControlKind::Date,
            Some("time") => ControlKind::Time,
            Some("datetime-local") => ControlKind::DateTimeLocal,
            Some("radio") => ControlKind::Radio,
            _ if props.str(PropId::AccessibilityRole) == Some("switch") => ControlKind::Switch,
            _ => ControlKind::Checkbox,
        })
    }

    /// The content size a host that reports none shows (LLP 1069.001 D3),
    /// for a control whose font size is `em`.
    ///
    /// A checkbox, a radio, a switch and a range's height are the look's
    /// this process draws, rows of the schema's `metrics` (LLP 1115.000
    /// D17). Under the neutral look they follow the control's font size (a
    /// mark is the line's height, 20 px at 16), as the page's sheet sizes
    /// them, so the kernel and a page lay the same box out. In every other
    /// column they are Chrome's bare control under the web reset, and the
    /// switch WebKit's own box, 38 × 22: an Apple host shows them until it
    /// reports its control's size, and Android's reader paints them.
    ///
    /// The rest are the same in every look: an empty select, the page's
    /// 36 px tall select (its line, padding and line), and a date, time or
    /// local date-time control in the same field look (LLP 1116.001 D1),
    /// Chrome's on macOS with an empty value. A host that knows any
    /// control's size reports it.
    pub fn default_size(self, em: f32) -> (f32, f32) {
        use crate::generated::metric;
        // None of these rows is in `rem`, and each has a value in every column.
        let look = |index| crate::style::metrics::length(index, em, em).unwrap_or(0.0);
        match self {
            ControlKind::Checkbox | ControlKind::Radio => {
                (look(metric::MARK_SIZE), look(metric::MARK_SIZE))
            }
            ControlKind::Switch => (look(metric::SWITCH_WIDTH), look(metric::SWITCH_HEIGHT)),
            ControlKind::File => (347.0, 25.0),
            ControlKind::Select => (46.0, 36.0),
            ControlKind::Range => (129.0, look(metric::RANGE_HEIGHT)),
            ControlKind::Date => (164.0, 36.0),
            ControlKind::Time => (131.796_88, 36.0),
            ControlKind::DateTimeLocal => (247.0, 36.0),
            // UIKit's medium button, rounded (LLP 1069.011 §2: 63.33 × 34.33
            // for a short title): frame one until the host reports.
            ControlKind::Button => (64.0, 34.0),
            // UIKit's medium activity indicator, 20 × 20, on every host: it
            // is the size, not a host's report (LLP 1069.001, amended
            // 2026-10-07).
            ControlKind::Progress => (20.0, 20.0),
            // `10em` by `1em` at CSS's 16 px. Layout reads the node's own
            // font size ([`progress_size`]), never this.
            ControlKind::ProgressBar => (160.0, 16.0),
        }
    }

    /// [`Self::default_size`] adjusted for an authored `-exact-control-size`
    /// (`None` when unsaid or `appearance: none`).
    pub fn default_size_for(self, em: f32, control_size: Option<crate::ControlSize>) -> (f32, f32) {
        let (w, h) = self.default_size(em);
        let Some(size) = control_size else {
            return (w, h);
        };
        match crate::style::metrics::column() {
            crate::style::metrics::Column::Neutral
                if matches!(
                    self,
                    ControlKind::Select
                        | ControlKind::Date
                        | ControlKind::Time
                        | ControlKind::DateTimeLocal
                ) =>
            {
                let factor = em / crate::style::relative::MEDIUM;
                (w * factor, h * factor)
            }
            crate::style::metrics::Column::Material => {
                let factor = size_scale(size);
                match self {
                    ControlKind::Checkbox | ControlKind::Radio | ControlKind::Switch => {
                        (w * factor, h * factor)
                    }
                    ControlKind::Range => (w, h * factor),
                    _ => (w, h),
                }
            }
            _ => (w, h),
        }
    }

    /// Whether `value` is one a date control's kind takes, in HTML's value
    /// format (a valid date, time or local date and time string): the
    /// empty string, a cleared control's, included. Other kinds take any.
    pub fn valid_value(self, value: &str) -> bool {
        if value.is_empty() {
            return true;
        }
        match self {
            ControlKind::Date | ControlKind::Time | ControlKind::DateTimeLocal => {
                self.date_value(value).is_some()
            }
            _ => true,
        }
    }

    /// HTML's numeric date/time value: milliseconds since 1970-01-01,
    /// or since midnight for `time`, without a time-zone conversion.
    /// Empty or invalid strings and other control kinds have no number.
    /// `i128` holds milliseconds for every year the date parser accepts.
    pub fn date_value(self, value: &str) -> Option<i128> {
        match self {
            ControlKind::Date => date_value(value),
            ControlKind::Time => time_value(value),
            ControlKind::DateTimeLocal => {
                let (date, time) = value.split_once(['T', ' '])?;
                Some(date_value(date)? + time_value(time)?)
            }
            _ => None,
        }
    }
}

/// Painted/Material scale factor for `-exact-control-size` (LLP 1069.011.001 D8).
pub fn size_scale(size: crate::ControlSize) -> f32 {
    match size {
        crate::ControlSize::Mini => 0.75,
        crate::ControlSize::Small => 0.875,
        crate::ControlSize::Medium => 1.0,
        crate::ControlSize::Large => 1.125,
    }
}

/// The neutral look's font-size multiplier in `rem` for `-exact-control-size`
/// (LLP 1069.011.001 D8; LLP 1115.000 D4 part B): subheadline for `mini` and
/// `small`, body for `medium`, and body × 18/16 for `large`. Independent of
/// the process's metric column so every neutral caller reads the same ratio.
pub fn neutral_font_rem(size: crate::ControlSize) -> f32 {
    let medium = crate::style::relative::MEDIUM;
    let body_index = crate::TEXT_STYLE_BODIES
        .iter()
        .position(|&b| b == medium)
        .expect("schema textStyleBodies includes 16");
    let style_rem = |name| {
        let id = crate::style::relative::text_style(name).expect("schema text style");
        crate::TEXT_STYLES[usize::from(id)].sizes[body_index] / medium
    };
    let rem = match size {
        crate::ControlSize::Mini | crate::ControlSize::Small => style_rem("-exact-subheadline"),
        crate::ControlSize::Medium => style_rem("-exact-body"),
        crate::ControlSize::Large => style_rem("-exact-body") * 18.0 / 16.0,
    };
    debug_assert!(rem.is_finite() && rem > 0.0);
    rem
}

/// Default content size for `slot`, passing its authored `-exact-control-size`
/// when native.
pub(crate) fn default_size(
    arena: &crate::arena::NodeArena,
    slot: u32,
    kind: ControlKind,
) -> (f32, f32) {
    let style = arena.style(slot);
    let em = arena.computed_source(slot, StyleId::FontSize).font_size;
    let size = (style.appearance != crate::Appearance::None
        && style.mask.has(StyleId::ControlSize))
    .then_some(style.control_size);
    kind.default_size_for(em, size)
}

/// Cache key for a shared native mark size (`kind`, `font_size.to_bits()`, `control_size`).
pub(crate) type MarkSizeKey = (ControlKind, u32, crate::ControlSize);

/// The kind, font size and (where the host sizes marks by it) control size of a
/// mark its host draws one size for every node of that combination: a
/// checkbox's, a radio's and a switch's, shown natively.
///
/// UIKit (`Column::Ios`) has no control-size API on checkboxes, radios or
/// switches, so all `-exact-control-size` values share one measurement key per
/// `(kind, font_size)` there (LLP 1069.011.001 D8).
pub(crate) fn mark_key(arena: &crate::arena::NodeArena, slot: u32) -> Option<MarkSizeKey> {
    let kind = ControlKind::of(arena.node_type(slot), arena.props(slot))?;
    let mark = matches!(
        kind,
        ControlKind::Checkbox | ControlKind::Radio | ControlKind::Switch
    );
    let font = arena.computed_source(slot, StyleId::FontSize).font_size;
    let style = arena.style(slot);
    let size = if crate::style::metrics::column() == crate::style::metrics::Column::Ios {
        crate::ControlSize::Medium
    } else {
        style.control_size
    };
    (mark && style.appearance != crate::Appearance::None).then(|| (kind, font.to_bits(), size))
}

/// The size `slot`'s host last reported for a mark of its kind and font
/// size, which stands for it until it reports its own. The kind's default
/// (LLP 1069.001 D3) is the look's, and an Apple host's checkbox is not:
/// every new list row with one was laid out at 13 points, reported 22 and
/// laid out again, in a batch of its own.
pub(crate) fn shared_size(arena: &crate::arena::NodeArena, slot: u32) -> Option<(f32, f32)> {
    let key = mark_key(arena, slot)?;
    arena
        .mark_sizes
        .iter()
        .find(|(k, _)| *k == key)
        .map(|&(_, size)| size)
}

fn digits(s: &str, n: usize) -> Option<u32> {
    (s.len() == n && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// `yyyy-mm-dd`, the year four or more digits and never 0, the day one the
/// month has (February's 29th in a leap year).
fn date_value(s: &str) -> Option<i128> {
    let mut parts = s.rsplitn(3, '-');
    let (d, m, y) = (parts.next()?, parts.next()?, parts.next()?);
    let (d, m) = (digits(d, 2)?, digits(m, 2)?);
    let y = (y.len() >= 4)
        .then(|| digits(y, y.len()))
        .flatten()
        .filter(|y| *y > 0)?;
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let months = [
        31,
        28 + u32::from(leap),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=12).contains(&m) || !(1..=months[(m - 1) as usize]).contains(&d) {
        return None;
    }
    let years = i128::from(y - 1);
    let days = 365 * years + years / 4 - years / 100
        + years / 400
        + i128::from(months[..(m - 1) as usize].iter().sum::<u32>() + d - 1);
    // 719162 days precede 1970-01-01 in the proleptic Gregorian calendar.
    Some((days - 719_162) * 86_400_000)
}

/// `hh:mm`, `hh:mm:ss` or `hh:mm:ss.sss` (one to three fraction digits).
fn time_value(s: &str) -> Option<i128> {
    let mut parts = s.splitn(3, ':');
    let h = digits(parts.next()?, 2).filter(|h| *h < 24)?;
    let m = digits(parts.next()?, 2).filter(|m| *m < 60)?;
    let seconds = match parts.next() {
        None => 0,
        Some(sec) => {
            let (whole, fraction) = sec.split_once('.').unwrap_or((sec, ""));
            let whole = digits(whole, 2).filter(|s| *s < 60)?;
            let fraction = if fraction.is_empty() && !sec.ends_with('.') {
                0
            } else if (1..=3).contains(&fraction.len()) {
                digits(fraction, fraction.len())? * 10_u32.pow(3 - fraction.len() as u32)
            } else {
                return None;
            };
            whole * 1000 + fraction
        }
    };
    Some(i128::from((h * 60 + m) * 60_000 + seconds))
}

/// A range's `min`, `max` and `step` by HTML's rules (the value
/// sanitization algorithm of `input type=range`): `min` 0 and `max` 100 by
/// default, a `max` below `min` is `min`, `step` 1 by default and none for
/// `any`, an unusable one the default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    /// The least value.
    pub min: f64,
    /// The greatest value.
    pub max: f64,
    /// The step from `min`; `None` for `any`.
    pub step: Option<f64>,
}

fn number(s: Option<&str>) -> Option<f64> {
    s.and_then(|s| exact_num::parse_f64(s.trim()).ok())
        .filter(|n| n.is_finite())
}

impl Range {
    /// A range's bounds from its props.
    pub fn of(props: &PropList) -> Range {
        let min = number(props.str(PropId::Min)).unwrap_or(0.0);
        let max = number(props.str(PropId::Max)).unwrap_or(100.0).max(min);
        let step = match props.str(PropId::Step) {
            Some(s) if s.trim().eq_ignore_ascii_case("any") => None,
            s => Some(number(s).filter(|n| *n > 0.0).unwrap_or(1.0)),
        };
        Range { min, max, step }
    }

    /// The increments used by Arrow and Page keys, before clamping or snapping.
    pub fn keyboard_steps(&self) -> (f64, f64) {
        let span = self.max - self.min;
        let small = self.step.unwrap_or(span / 100.0);
        (small, small.max(span / 10.0))
    }

    /// `value` clamped and snapped as HTML sanitizes it: to the nearest
    /// step from `min` (half up), within `min` and `max`.
    pub fn sanitize(&self, value: f64) -> f64 {
        let clamped = value.clamp(self.min, self.max);
        let Some(step) = self.step else {
            return clamped;
        };
        let mut snapped = self.min + ((clamped - self.min) / step + 0.5).floor() * step;
        if snapped > self.max {
            snapped -= step;
        }
        // Tidy the float: a step of 0.01 lands on 0.85, not 0.8500000000000001.
        let tidy = (snapped * 1e9).round() / 1e9;
        tidy.clamp(self.min, self.max)
    }

    /// The value a range shows: its `value` sanitized, or with none (or an
    /// unreadable one) the midpoint, as HTML's default is.
    pub fn shown(&self, props: &PropList) -> f64 {
        let value =
            number(props.str(PropId::Value)).unwrap_or(self.min + (self.max - self.min) / 2.0);
        self.sanitize(value)
    }
}

/// A determinate progress's `value` and `max` by HTML's rules (the
/// `progress` element's current value and maximum): `max` is 1 unless it
/// reads as a number above 0; `value` is 0 unless it reads as one, and
/// then held to 0 and `max` (LLP 1116 D8).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    /// The current value.
    pub value: f64,
    /// The maximum.
    pub max: f64,
}

impl Progress {
    /// A progress's value and maximum from its props.
    pub fn of(props: &PropList) -> Progress {
        let max = number(props.str(PropId::Max))
            .filter(|m| *m > 0.0)
            .unwrap_or(1.0);
        let value = number(props.str(PropId::Value))
            .unwrap_or(0.0)
            .clamp(0.0, max);
        Progress { value, max }
    }

    /// How much of the bar is filled, 0 to 1 (HTML's `position`).
    pub fn fraction(&self) -> f64 {
        self.value / self.max
    }
}

/// A determinate `progress`'s box (LLP 1116 D8; LLP 1115.000 D10.2). It is
/// HTML's `<progress>` made a block: a box with no content of its own whose
/// intrinsic size is `10em` by `1em` ([`progress_size`]; on the page,
/// `contain-intrinsic-size`), so with `width: auto` it fills a block
/// container as a `<div>` does and is `10em` wide where CSS sizes a box by
/// its content: a flex row's basis, a shrink-to-fit box. It shrinks below
/// that in a flex row (the page's `min-width: 0`), so a bar that is as wide
/// as its row gives way to its neighbours. Lowering writes it `width: 100%`;
/// under no width row at all it keeps the UA sheet's `width: 10em`, and
/// under no height row the UA's `height: 1em`, in a border box (Chrome 154,
/// as Gecko and WebKit). Its font size is a layout row, so a change to it
/// restyles the node. `kernel/tests/it/browser_controls.rs` holds each case
/// to Chrome's boxes.
pub(crate) fn progress_box(arena: &crate::arena::NodeArena, slot: u32, s: &mut taffy::Style) {
    let style = arena.style(slot);
    let em = arena.computed_source(slot, StyleId::FontSize).font_size;
    s.item_is_table = false;
    if !style.mask.has(StyleId::Width) {
        s.size.width = taffy::prelude::length(10.0 * em);
    }
    if !style.mask.has(StyleId::Height) {
        s.size.height = taffy::prelude::length(em);
    }
    if !style.mask.has(StyleId::BoxSizing) {
        s.box_sizing = taffy::style::BoxSizing::BorderBox;
    }
    if style.min_width == crate::Dimension::Auto {
        s.min_size.width = taffy::prelude::length(0.0);
    }
}

/// A determinate `progress`'s intrinsic size, `10em` by `1em` of its own
/// font size: what it falls back to where no row sizes an axis, whatever
/// size the host's own bar reports (UIKit's is 4 points tall).
pub(crate) fn progress_size(arena: &crate::arena::NodeArena, slot: u32) -> (f32, f32) {
    let em = arena.computed_source(slot, StyleId::FontSize).font_size;
    (10.0 * em, em)
}

/// A range whose `width` is a percentage shrinks below its intrinsic width
/// in a flex row, as Chrome's does (CSS Sizing 3 §5.2.2: a form control
/// with a percentage width is compressible, its automatic minimum zero): a
/// range is `width: 100%` unless its author says otherwise (LLP 1115.000
/// D10.2), and beside a row's other children it takes what they leave.
/// An authored `min-width` is the author's.
pub(crate) fn range_box(arena: &crate::arena::NodeArena, slot: u32, s: &mut taffy::Style) {
    let style = arena.style(slot);
    if matches!(style.width, crate::Dimension::Percent(_))
        && style.min_width == crate::Dimension::Auto
    {
        s.min_size.width = taffy::prelude::length(0.0);
    }
}

/// One `option` of a `select`, as a menu shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// The option's node.
    pub view: ViewId,
    /// Its `value`, or its text content with HTML whitespace collapsed, before CSS.
    pub value: String,
    /// Its display text, with HTML whitespace stripped and collapsed.
    pub label: String,
    /// Whether it may not be chosen.
    pub disabled: bool,
}

/// A native face's raster image and its decoded natural size, in points.
#[derive(Debug, Clone, PartialEq)]
pub struct ButtonRasterImage {
    /// The authored image receives intrinsic-size reports even though it has no native view.
    pub view: ViewId,
    /// The authored source, resolved by the host's image pipeline.
    pub source: String,
    /// The decoded natural dimensions; unknown until the host reports them.
    pub size: Option<(f32, f32)>,
}

/// A badge child on a tab or bar button (LLP 1075.003 §9.9, #2489): either a
/// string badge (`text: Some(...)`) or an indicator dot (`text: None`), with
/// its box's fill and any explicitly authored text foreground color.
#[derive(Debug, Clone, PartialEq)]
pub struct ButtonBadge {
    /// The badge box's view id, so hosts can read its authored box style.
    pub view: ViewId,
    /// The badge's spoken text (`None` when `aria-hidden` or an unlabelled dot).
    pub accessibility_text: Option<String>,
    /// The badge's text, or `None` for an indicator dot.
    pub text: Option<String>,
    /// The badge box's `background-color` (always visible when present).
    pub background: crate::style::ColorValue,
    /// Explicitly authored `color` on the badge text or box, `None` when unsaid.
    pub foreground: Option<crate::style::ColorValue>,
}

/// A button's face (LLP 1069.011.000 D1): what every host projection shows
/// of it — a toolbar item, a tab, a menu row, a swipe action, a shortcut —
/// read live from its direct children, a custom `button` (`Pressable`) and a
/// native one (`ControlKind::Button`) alike. A `display: none` child is no
/// part of it, and neither is a text, an image or a badge that `visibility`
/// hides inside a custom button; a native button's children are read
/// whatever their `visibility` (`NodeRef::shows_in_face`).
/// An `aria-hidden` text is drawn, so it is in the face; leaving it out of a
/// name is its reader's rule.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PressFace {
    /// Its first `text` child's text, processed by its effective `white-space`
    /// style; none when empty.
    pub title: Option<String>,
    /// Spoken title when an `aria-hidden` run makes what is spoken differ from
    /// `title` (including `Some("")` when every word is `aria-hidden`). `None`
    /// when identical to `title`.
    pub spoken_title: Option<String>,
    /// The second text, the platform's semantic subtitle (LLP 1069.011.001 D3).
    pub subtitle: Option<String>,
    /// Axis and child order resolved to the platform's image placement.
    pub placement: crate::ButtonImagePlacement,
    /// Its one `image` child's symbol (`send`, or `sf/paperplane` for an SF
    /// Symbol by name), without `symbol:`.
    pub symbol: Option<String>,
    /// Whether that image child is a raster instead (the projection keeps its
    /// own path for it).
    pub raster: bool,
    /// Raster source and geometry beside the projection's raster flag.
    pub image: Option<ButtonRasterImage>,
    /// Whether the image comes before the title (the inline start).
    pub leading: bool,
    /// Its `aria-label`.
    pub label: Option<String>,
    /// Whether projections can show its direct children: at most one `text`
    /// and one `image`, with nothing else (LLP 1069.011.000 D1). A native
    /// button can additionally carry `subtitle` without fitting a projection.
    pub fits: bool,
    /// A tab or bar button's text badge (LLP 1075.003 §9.9): the text of the
    /// one shown, filled box beside its face that holds only a text. None for
    /// indicator dots, other buttons, and where a button has no such box or two.
    pub badge: Option<String>,
    /// A tab or bar button's full badge metadata (dot or text, with authored
    /// colors) when one filled badge box sits beside the button's face (#2489).
    pub item_badge: Option<ButtonBadge>,
}

/// Whether `node` is an `option`: a text node the `option` tag made.
pub fn is_option(node: &NodeRef<'_>) -> bool {
    is_option_node(node.node_type, node.props)
}

/// [`is_option`], from a node's type and props.
pub fn is_option_node(node_type: NodeType, props: &crate::PropList) -> bool {
    node_type == NodeType::Text && props.str(PropId::SemanticTag) == Some("option")
}

/// Collapse HTML's ASCII whitespace in an option's text.
pub fn option_label(text: &str) -> String {
    text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where an arrow, Home or End at a member of a painted group goes
/// (`Kernel::role_step_order`, LLP 1166.000 D2): to the first of `order` the
/// host can focus; with none, the key is consumed where it is. For a host
/// the kernel cannot ask while it decides: the Apple host's views live on
/// the main thread, its runtime on another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleStep {
    /// The group whose key it is.
    pub group: ViewId,
    /// The group's role, a row of the `roles` table.
    pub role: &'static str,
    /// The eligible members the key moves to, in the order they are tried.
    /// Home's and End's hold the focused member in its place when it is
    /// eligible: reached first, it is that end and the key moves nothing.
    pub order: Vec<ViewId>,
    /// Whether a move presses the member it reaches.
    pub press: bool,
}

/// What was typed into a group with type-ahead (a menu) in its last half
/// second, which `Kernel::role_type_ahead` reads and adds each key to. The
/// host keeps one, as the kernel keeps no time.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TypeAhead {
    typed: String,
    at_ms: Option<f64>,
}

/// How long a type-ahead search lasts after its last key (WAI-ARIA APG's
/// menu pattern leaves it to the author; the web's menus take half a second).
const TYPE_AHEAD_MS: f64 = 500.0;

/// A painted group's one Tab stop (`Kernel::role_tab_order`, LLP 1166.000
/// D2). A menu has no stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleStop {
    /// The member's group.
    pub group: ViewId,
    /// The group's role, a row of the `roles` table.
    pub role: &'static str,
    /// A member has the focus: the first of `order` is the stop whatever
    /// the host can focus, and none when that member's `tabindex` is negative.
    pub held: bool,
    /// The members that can be the stop, in the order they are tried: the
    /// first the host can focus is the stop.
    pub order: Vec<ViewId>,
}

/// Pre-removal recovery order for a painted `roles`-table group (LLP 1166.000 D6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleRecovery {
    /// The member's group and its allocation before the commit.
    pub group: ViewId,
    /// The group's allocation guards against reuse of its view ID.
    pub group_key: crate::NodeKey,
    /// The role whose table row supplies the group's keys.
    pub role: &'static str,
    /// Eligible candidates and their allocations in recovery order.
    pub order: Vec<(ViewId, crate::NodeKey)>,
}

impl Kernel {
    /// A select's options in order, from its children (LLP 1069.001 D2);
    /// empty for any other node.
    pub fn select_choices(&self, view: ViewId) -> Vec<Choice> {
        let Some(select) = self.node(view) else {
            return Vec::new();
        };
        if ControlKind::of(select.node_type, select.props) != Some(ControlKind::Select) {
            return Vec::new();
        }
        let disabled = select.props.bool(PropId::Disabled) == Some(true);
        select
            .children()
            .into_iter()
            .filter_map(|id| self.node(id))
            .filter(is_option)
            .map(|option| Choice {
                view: option.id,
                value: option
                    .props
                    .str(PropId::Value)
                    .map_or_else(|| self.option_text(option.id, false), str::to_owned),
                label: self.option_text(option.id, true),
                disabled: disabled || option.props.bool(PropId::Disabled) == Some(true),
            })
            .collect()
    }

    // HTML's option text: the text content of the option and its
    // descendants, whitespace collapsed. Its value reads it before CSS
    // transforms; its label (`shown`) as each node's `text-transform` shows it.
    fn option_text(&self, view: ViewId, shown: bool) -> String {
        let mut text = String::new();
        let mut pending = vec![view];
        while let Some(id) = pending.pop() {
            if let Some(node) = self.node(id) {
                let own = node.props.str(PropId::Text).unwrap_or("");
                match node.shown_text().filter(|_| shown) {
                    Some(transformed) => text.push_str(&transformed),
                    None => text.push_str(own),
                }
                pending.extend(node.children().into_iter().rev());
            }
        }
        option_label(&text)
    }

    /// A radio's group, HTML's radio button group: every attached radio of
    /// its non-empty `name`, in tree order, itself included; itself alone
    /// when its name is empty or it is not attached. Empty for a node that
    /// is not a radio.
    pub fn radio_group(&self, view: ViewId) -> Vec<ViewId> {
        let Some(radio) = self.node(view) else {
            return Vec::new();
        };
        if ControlKind::of(radio.node_type, radio.props) != Some(ControlKind::Radio) {
            return Vec::new();
        }
        let name = radio.props.str(PropId::Name).unwrap_or("");
        if name.is_empty() {
            return vec![view];
        }
        let mut group = Vec::new();
        let mut stack: Vec<ViewId> = self.roots().into_iter().rev().collect();
        while let Some(id) = stack.pop() {
            let Some(node) = self.node(id) else { continue };
            if ControlKind::of(node.node_type, node.props) == Some(ControlKind::Radio)
                && node.props.str(PropId::Name) == Some(name)
            {
                group.push(id);
            }
            stack.extend(node.children().into_iter().rev());
        }
        if !group.contains(&view) {
            return vec![view];
        }
        group
    }

    /// The radio an arrow key moves the check to from `view` (HTML: the
    /// next or previous enabled radio of its group, wrapping): `None` when
    /// no other enabled radio is in its group.
    pub fn radio_step(&self, view: ViewId, forward: bool) -> Option<ViewId> {
        let group = self.radio_group(view);
        let at = group.iter().position(|id| *id == view)?;
        let n = group.len();
        (1..n)
            .map(|i| {
                group[if forward {
                    (at + i) % n
                } else {
                    (at + n - i) % n
                }]
            })
            .find(|id| {
                self.node(*id)
                    .is_some_and(|r| r.props.bool(PropId::Disabled) != Some(true))
            })
    }

    fn role_member(&self, view: ViewId, row: &crate::RoleKeys) -> bool {
        let Some(node) = self.node(view) else {
            return false;
        };
        // A native radio's role is the lowering's; its group is HTML's, by
        // `name` (`radio_group`), and its keys `radio_step`'s.
        if ControlKind::of(node.node_type, node.props) == Some(ControlKind::Radio) {
            return false;
        }
        let role = node.props.str(PropId::AccessibilityRole).unwrap_or("");
        // Member tags follow the web's element and attributes (host/web/src/element.rs).
        // An empty href keeps the anchor's box but supplies no destination.
        let link = node.props.link().is_some()
            && (node.node_type == NodeType::Pressable || node.is_inline_run());
        row.member_roles.iter().any(|member| {
            member
                .strip_suffix('*')
                .map_or(role == *member, |prefix| role.starts_with(prefix))
        }) || row.member_tags.iter().any(|tag| match *tag {
            "button" => node.is_button_element(),
            "a[href]" => link,
            _ => false,
        })
    }

    fn role_group(
        &self,
        view: ViewId,
        children: bool,
    ) -> Option<(ViewId, &'static crate::RoleKeys)> {
        let member = self.node(view)?;
        let mut at = member.parent;
        if children {
            let parent = at.and_then(|id| self.node(id))?;
            return crate::ROLE_KEYS
                .iter()
                .find(|r| {
                    !r.descendants
                        && parent.props.str(PropId::AccessibilityRole) == Some(r.role)
                        && self.role_member(view, r)
                })
                .map(|row| (parent.id, row));
        }
        if crate::ROLE_KEYS
            .iter()
            .any(|r| r.descendants && member.props.str(PropId::AccessibilityRole) == Some(r.role))
        {
            return None;
        }
        while let Some(id) = at {
            let node = self.node(id)?;
            if let Some(row) = crate::ROLE_KEYS.iter().find(|r| {
                r.descendants && node.props.str(PropId::AccessibilityRole) == Some(r.role)
            }) {
                return self.role_member(view, row).then_some((id, row));
            }
            at = node.parent;
        }
        None
    }

    fn role_members(&self, group: ViewId, row: &crate::RoleKeys) -> Vec<ViewId> {
        let Some(node) = self.node(group) else {
            return Vec::new();
        };
        let candidates = if row.descendants {
            self.preorder_where(&node.children(), |_, _| true)
        } else {
            node.children()
        };
        candidates
            .into_iter()
            .filter(|id| {
                self.role_group(*id, !row.descendants)
                    .is_some_and(|(owner, _)| owner == group)
            })
            .collect()
    }

    fn display_or_inert_hidden(&self, slot: u32, check_inert: bool, shown: &[ViewId]) -> bool {
        let arena = self.arena();
        let mut at = Some(slot);
        for _ in 0..arena.live_count() {
            let Some(s) = at else {
                return false;
            };
            if arena.style(s).display == crate::Display::None
                || (check_inert && arena.props(s).bool(PropId::Inert) == Some(true))
            {
                return true;
            }
            if shown.contains(&arena.local_id(s)) {
                return false;
            }
            at = arena.parent(s);
        }
        debug_assert!(at.is_none(), "parent chain exceeded live node count");
        at.is_some()
    }

    pub(crate) fn hidden_in(
        &self,
        id: ViewId,
        check_inert: bool,
        shown: &[ViewId],
    ) -> Option<bool> {
        let arena = self.arena();
        let slot = arena.slot_of(id)?;
        if arena.computed_source(slot, StyleId::Visibility).visibility != crate::Visibility::Visible
        {
            return Some(true);
        }
        Some(self.display_or_inert_hidden(slot, check_inert, shown))
    }

    /// Effective `visibility` of `id`, reading active presented `visibility`
    /// overrides from `presented` before falling back to computed/inherited
    /// style rows (CSS Transitions 1 §7; CSS 2.2 §11.2).
    pub fn effective_visibility(
        &self,
        id: ViewId,
        presented: impl Fn(crate::NodeKey) -> Option<crate::Visibility>,
    ) -> crate::Visibility {
        let arena = self.arena();
        let mut at = arena.slot_of(id);
        for _ in 0..arena.live_count() {
            let Some(slot) = at else {
                return crate::Visibility::Visible;
            };
            if let Some(v) = presented(arena.key(slot)) {
                return v;
            }
            let style = arena.style(slot);
            if style.mask.has(StyleId::Visibility) {
                return style.visibility;
            }
            at = arena.parent(slot);
        }
        debug_assert!(at.is_none(), "parent chain exceeded live node count");
        crate::Visibility::Visible
    }

    /// Whether `view` is rendered and reachable: computed `visibility: visible`,
    /// and neither it nor an ancestor is `display: none` or `inert`.
    pub fn is_reachable(&self, view: ViewId) -> bool {
        self.hidden_in(view, true, &[]) == Some(false)
    }

    /// Whether `id` is hidden by CSS `visibility` (inherited) or `display: none`
    /// on itself or an ancestor, stopping at any root in `shown` (open alerts).
    pub fn css_hidden(&self, id: ViewId, shown: &[ViewId]) -> bool {
        self.hidden_in(id, false, shown) == Some(true)
    }

    /// [`Self::css_hidden`] reading active presented `visibility` overrides.
    pub fn css_hidden_with(
        &self,
        id: ViewId,
        shown: &[ViewId],
        presented: impl Fn(crate::NodeKey) -> Option<crate::Visibility>,
    ) -> bool {
        let Some(slot) = self.arena().slot_of(id) else {
            return false;
        };
        if self.effective_visibility(id, presented) != crate::Visibility::Visible {
            return true;
        }
        self.display_or_inert_hidden(slot, false, shown)
    }

    /// Whether `id` loses focus under HTML's focus fixup: CSS-hidden, or a
    /// disabled form control when `keep_disabled` is false (non-TV hosts).
    pub fn focus_lost(&self, id: ViewId, keep_disabled: bool, shown: &[ViewId]) -> bool {
        self.focus_lost_with(id, keep_disabled, shown, |_| None)
    }

    /// [`Self::focus_lost`] reading active presented `visibility` overrides.
    pub fn focus_lost_with(
        &self,
        id: ViewId,
        keep_disabled: bool,
        shown: &[ViewId],
        presented: impl Fn(crate::NodeKey) -> Option<crate::Visibility>,
    ) -> bool {
        if self.css_hidden_with(id, shown, presented) {
            return true;
        }
        !keep_disabled
            && self.node(id).is_some_and(|node| {
                node.props.bool(PropId::Disabled) == Some(true)
                    && match node.node_type {
                        NodeType::Pressable => node.props.str(PropId::Href).is_none(),
                        NodeType::TextInput => true,
                        NodeType::Control => !matches!(
                            ControlKind::of(node.node_type, node.props),
                            Some(ControlKind::Progress | ControlKind::ProgressBar)
                        ),
                        _ => false,
                    }
            })
    }

    /// Eligibility from what the kernel holds (LLP 1166.000 D1); the host's
    /// "can focus" is applied to the orders below.
    fn role_eligible_in(&self, view: ViewId, shown: &[ViewId]) -> bool {
        let Some(node) = self.node(view) else {
            return false;
        };
        node.props.bool(PropId::Disabled) != Some(true)
            && node.props.bool(PropId::AccessibilityDisabled) != Some(true)
            && self.hidden_in(view, true, shown) == Some(false)
    }

    fn role_eligible(&self, view: ViewId) -> bool {
        self.role_eligible_in(view, &[])
    }

    /// The first answer `found` gives at `view` or, walking up, its nearest
    /// ancestor.
    fn closest<T>(&self, view: ViewId, found: impl Fn(&NodeRef<'_>) -> Option<T>) -> Option<T> {
        let mut at = self.node(view);
        for _ in 0..=self.live_count() {
            let node = at?;
            if let Some(answer) = found(&node) {
                return Some(answer);
            }
            at = node.parent.and_then(|id| self.node(id));
        }
        debug_assert!(
            at.is_none(),
            "a parent chain longer than the live node count"
        );
        None
    }

    /// Whether `aria-disabled` keeps `view` from a menu's keys (LLP 1166.000
    /// D4): the nearest of `view` and its ancestors that sets it says `true`.
    /// ARIA gives the state to an element's focusable descendants, and the
    /// web's menu code reads it so; D1's eligibility reads only the member's
    /// own. A view the tree does not hold, such as a tray menu's own Exit
    /// row, has none.
    pub fn role_menu_disabled(&self, view: ViewId) -> bool {
        self.closest(view, |node| node.props.bool(PropId::AccessibilityDisabled)) == Some(true)
    }

    /// The `role="menu"` popover that ArrowDown or ArrowUp at `invoker`, a
    /// focused button, opens, and whether the menu takes the focus at its
    /// last eligible member (ArrowUp) rather than its first (LLP 1166.000 D4,
    /// the WAI-ARIA APG's Menu Button pattern). `None` for any other key, for
    /// an invoker that is no button element (a `button` with an `href` is the
    /// web's link), that D1 makes ineligible or [`Self::role_menu_disabled`]
    /// holds, for one inside a tablist or a menu, whose arrows the web leaves
    /// to that group, and for a button that shows or toggles no menu by
    /// HTML's rule (`Invocation::of`). The host knows whether the menu is
    /// already open and which modifiers are held.
    pub fn role_menu_button(&self, invoker: ViewId, key: &str) -> Option<(crate::NodeKey, bool)> {
        let last = match key {
            "ArrowDown" => false,
            "ArrowUp" => true,
            _ => return None,
        };
        let button = self.node(invoker).filter(NodeRef::is_button_element)?;
        let grouped = |node: &NodeRef<'_>| {
            let role = node.props.str(PropId::AccessibilityRole);
            matches!(role, Some("tablist" | "menu")).then_some(())
        };
        if !self.role_eligible(invoker)
            || self.role_menu_disabled(invoker)
            || self.closest(invoker, grouped).is_some()
        {
            return None;
        }
        let invocation =
            crate::Invocation::of(self, &button).filter(crate::Invocation::opens_popover)?;
        let menu = self.node_by_key(invocation.target)?;
        (menu.props.str(PropId::AccessibilityRole) == Some("menu"))
            .then_some((invocation.target, last))
    }

    /// A painted group's key destination and whether to press it (LLP 1166.000 D2).
    /// `axis` overrides orientation for a host's sidebar. Direction is the group's
    /// computed CSS direction. `None` means the view or key is not the group's;
    /// a destination equal to `view` consumes the key without a press.
    pub fn role_step(
        &self,
        view: ViewId,
        key: &str,
        axis: Option<crate::RoleAxis>,
        mut can_focus: impl FnMut(ViewId) -> bool,
    ) -> Option<(ViewId, bool)> {
        let step = self.role_step_order(view, key, axis)?;
        let to = step
            .order
            .into_iter()
            .find(|id| can_focus(*id))
            .unwrap_or(view);
        Some((to, step.press && to != view))
    }

    /// `role_step` for a host that applies its "can focus" itself: the
    /// eligible members the key moves to, in the order they are tried.
    pub fn role_step_order(
        &self,
        view: ViewId,
        key: &str,
        axis: Option<crate::RoleAxis>,
    ) -> Option<RoleStep> {
        use crate::{Direction, RoleAxis};
        let (group, row, forward) = [true, false].into_iter().find_map(|children| {
            let (group, row) = self.role_group(view, children)?;
            let node = self.node(group)?;
            let vertical = row.orientation
                && node.props.str(PropId::AccessibilityOrientation) == Some("vertical");
            let axis = axis.unwrap_or(if vertical {
                RoleAxis::Vertical
            } else {
                row.axis
            });
            let rtl = node.computed_row(StyleId::Direction, |s| s.direction) == Direction::Rtl;
            let forward = match key {
                "ArrowDown" if axis != RoleAxis::Horizontal => Some(true),
                "ArrowUp" if axis != RoleAxis::Horizontal => Some(false),
                "ArrowRight" if axis != RoleAxis::Vertical => Some(!rtl),
                "ArrowLeft" if axis != RoleAxis::Vertical => Some(rtl),
                "Home" | "End" if row.ends => None,
                _ => return None,
            };
            Some((group, row, forward))
        })?;
        let members = self.role_members(group, row);
        let at = members.iter().position(|id| *id == view)?;
        let (before, after) = (&members[..at], &members[at + 1..]);
        // Past one end, around from the other when the row wraps.
        let around = |part: &[ViewId]| if row.wraps { part.to_vec() } else { Vec::new() };
        let order: Vec<ViewId> = match forward {
            Some(true) => after.iter().copied().chain(around(before)).collect(),
            Some(false) => before
                .iter()
                .rev()
                .copied()
                .chain(around(after).into_iter().rev())
                .collect(),
            // Home and End go to the first and last eligible member the host
            // can focus (D1), which only the host's predicate settles: every
            // member from that end, the focused one in its place. Reached
            // first, it is that end and the key moves nothing.
            None if key == "Home" => members,
            None => members.into_iter().rev().collect(),
        };
        Some(RoleStep {
            group,
            role: row.role,
            order: order
                .into_iter()
                .filter(|id| self.role_eligible(*id))
                .collect(),
            press: row.press && forward.is_some(),
        })
    }

    /// Eligible members after `view` in group order, then those before it, nearest first (LLP 1166.000 D6).
    pub fn role_recovery_order(&self, view: ViewId) -> Option<RoleRecovery> {
        self.role_recovery_order_in(view, &[])
    }

    /// Recovery order within an open top-layer root's visibility and inert boundary.
    pub fn role_recovery_order_in(&self, view: ViewId, shown: &[ViewId]) -> Option<RoleRecovery> {
        let (group, row) = self
            .role_group(view, true)
            .or_else(|| self.role_group(view, false))?;
        let group_key = self.node(group)?.key;
        let members = self.role_members(group, row);
        let at = members.iter().position(|id| *id == view)?;
        let order: Vec<_> = members[at + 1..]
            .iter()
            .chain(members[..at].iter().rev())
            .copied()
            .filter(|id| self.role_eligible_in(*id, shown))
            .filter_map(|id| self.node(id).map(|n| (id, n.key)))
            .collect();
        debug_assert!(!order.iter().any(|(id, _)| *id == view) && order.len() < members.len());
        Some(RoleRecovery {
            group,
            group_key,
            role: row.role,
            order,
        })
    }

    /// First surviving candidate of `recovery` still in the same group, eligible, and focusable.
    pub fn role_recover(
        &self,
        recovery: &RoleRecovery,
        can_focus: impl FnMut(ViewId) -> bool,
    ) -> Option<ViewId> {
        self.role_recover_in(recovery, &[], can_focus)
    }

    /// Choose a surviving member within an open top-layer root's visibility and inert boundary.
    pub fn role_recover_in(
        &self,
        recovery: &RoleRecovery,
        shown: &[ViewId],
        mut can_focus: impl FnMut(ViewId) -> bool,
    ) -> Option<ViewId> {
        let row = crate::ROLE_KEYS.iter().find(|r| r.role == recovery.role)?;
        self.node(recovery.group)
            .filter(|n| n.key == recovery.group_key)?;
        recovery.order.iter().copied().find_map(|(id, key)| {
            (self.node(id).is_some_and(|n| n.key == key)
                && self
                    .role_group(id, !row.descendants)
                    .is_some_and(|(g, r)| g == recovery.group && r.role == row.role)
                && self.role_eligible_in(id, shown)
                && can_focus(id))
            .then_some(id)
        })
    }

    /// A printable key at a member of a group with type-ahead (the `roles`
    /// table's `typeAhead`: a menu), as the WAI-ARIA menu pattern's
    /// type-ahead: the eligible members whose label (`aria-label`, else the
    /// text) starts with what `typed` holds once `key` is added, in the
    /// order tried. One letter, or the same one again, steps on from `view`
    /// to the next it starts, wrapping; more letters refine the match from
    /// `view`, which then may keep the focus. The host moves the focus to
    /// the first it can focus and, with none, leaves the key to the page.
    /// `None`, and `typed` unchanged, for a view that is no such member and
    /// for a key that starts no search: one that is not a character, or
    /// Space with no search under way, which presses. `view` may be the
    /// menu itself, a menu no item of which has the focus, searched from its
    /// first item.
    pub fn role_type_ahead(
        &self,
        view: ViewId,
        key: &str,
        now_ms: f64,
        typed: &mut TypeAhead,
    ) -> Option<RoleStep> {
        let role = self.node(view)?.props.str(PropId::AccessibilityRole);
        let (group, row) = crate::ROLE_KEYS
            .iter()
            .find(|row| row.descendants && role == Some(row.role))
            .map(|row| (view, row))
            .or_else(|| {
                [true, false]
                    .into_iter()
                    .find_map(|children| self.role_group(view, children))
            })
            .filter(|(_, row)| row.type_ahead)?;
        let fresh = typed.at_ms.is_some_and(|at| now_ms - at <= TYPE_AHEAD_MS);
        if key.chars().count() != 1 || key == " " && !fresh {
            return None;
        }
        if !fresh {
            typed.typed.clear();
        }
        typed.typed.push_str(&key.to_lowercase());
        typed.at_ms = Some(now_ms);
        let mut letters = typed.typed.chars();
        let first = letters.next()?;
        let again = letters.all(|c| c == first);
        let prefix = if again {
            first.to_string()
        } else {
            typed.typed.clone()
        };
        let members = self.role_members(group, row);
        let at = if view == group {
            0
        } else {
            members.iter().position(|id| *id == view)? + usize::from(again)
        };
        let label = |id: ViewId| {
            self.node(id)
                .and_then(|n| n.props.str(PropId::AccessibilityLabel).map(option_label))
                .unwrap_or_else(|| self.option_text(id, false))
                .to_lowercase()
        };
        let order = members[at..]
            .iter()
            .chain(&members[..at])
            .copied()
            .filter(|id| {
                !(again && *id == view)
                    && (*id == view || self.role_eligible(*id))
                    && label(*id).starts_with(&prefix)
            })
            .collect();
        Some(RoleStep {
            group,
            role: row.role,
            order,
            press: false,
        })
    }

    /// Whether a painted member is its group's one Tab stop (LLP 1166.000 D2).
    /// `None` leaves the Tab rule to the host: for a nonmember, and for a
    /// member of a group that sets no stop (a menu).
    /// A focused member suppresses the others even when it is ineligible or
    /// has an authored negative `tabindex`, which never becomes a stop.
    pub fn role_tab_stop(
        &self,
        view: ViewId,
        focused: Option<ViewId>,
        mut can_focus: impl FnMut(ViewId) -> bool,
    ) -> Option<bool> {
        let stop = self.role_tab_order(view, focused)?;
        let stop = if stop.held {
            stop.order.first().copied()
        } else {
            stop.order.into_iter().find(|id| can_focus(*id))
        };
        Some(stop == Some(view))
    }

    /// `role_tab_stop` for a host that applies its "can focus" itself:
    /// `view`'s group and the members that can be its stop, in the order
    /// they are tried.
    pub fn role_tab_order(&self, view: ViewId, focused: Option<ViewId>) -> Option<RoleStop> {
        let (group, row) = self
            .role_group(view, true)
            .or_else(|| self.role_group(view, false))?;
        let stop = |held, order| RoleStop {
            group,
            role: row.role,
            held,
            order,
        };
        // A row with no entry (a menu) sets no stop: its members keep the host's rule.
        let entry = row.tab_entry?;
        let allowed = |id| {
            self.node(id).is_some_and(|n| {
                n.props
                    .get(PropId::TabIndex)
                    .and_then(|v| v.as_int())
                    .is_none_or(|i| i >= 0)
            })
        };
        let all = self.role_members(group, row);
        if let Some(at) = focused.filter(|at| all.contains(at)) {
            return Some(stop(true, allowed(at).then_some(at).into_iter().collect()));
        }
        // The named member first, then the rest in tree order.
        let (named, rest): (Vec<_>, Vec<_>) = all
            .into_iter()
            .filter(|id| allowed(*id) && self.role_eligible(*id))
            .partition(|id| {
                self.node(*id).is_some_and(|n| {
                    n.props.bool(entry) == Some(true) || n.props.str(entry) == Some("true")
                })
            });
        Some(stop(false, named.into_iter().chain(rest).collect()))
    }

    /// A radio's value, HTML's: its `value`, or `on` when it has none.
    pub fn radio_value(&self, view: ViewId) -> String {
        self.node(view)
            .and_then(|r| r.props.str(PropId::Value).map(str::to_owned))
            .unwrap_or_else(|| "on".into())
    }

    /// A button's face (LLP 1069.011.000 D1), its children read as they now
    /// stand (an `if` between them included); `None` for a node that is not
    /// a custom or native button.
    pub fn press_face(&self, view: ViewId) -> Option<PressFace> {
        let slot = self.arena().slot_of(view)?;
        self.arena().press_face(slot)
    }

    /// Computed native face rows, with masks recording only authored rows.
    /// A live query beside `press_face`, shared with measurement, avoids a
    /// second style snapshot that a host could read from a different epoch.
    pub fn button_face_style(&self, view: ViewId) -> Option<crate::ButtonFaceStyle> {
        self.arena().button_face_style(self.arena().slot_of(view)?)
    }

    /// Whether AppKit places this button's title by its Mac menu row insets.
    pub fn takes_mac_menu_inset(&self, view: crate::NodeKey) -> bool {
        self.arena().resolve(view).is_some_and(|slot| {
            self.arena().mac_menu_part(slot) == Some(crate::arena::alert::MacMenuPart::Button)
        })
    }

    /// The option a select shows: the one whose value its `value` names;
    /// with no `value`, the first enabled option, as an uncontrolled HTML
    /// select starts. `None` when its value names no option.
    pub fn select_chosen(&self, view: ViewId) -> Option<Choice> {
        let choices = self.select_choices(view);
        match self.node(view)?.props.str(PropId::Value) {
            Some(value) => choices.into_iter().find(|c| c.value == value),
            None => choices.into_iter().find(|c| !c.disabled),
        }
    }
}

mod fields;
pub use fields::*;

#[cfg(test)]
mod tests;
