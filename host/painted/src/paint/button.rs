//! Linux's synchronous native button look and face layout. LLP 1069.011.001 D1–D17.
use super::presented::press_mix;
use super::{control, look, rgba, Painter, Rect4, Shape};
use crate::text::{Paragraph, TextEngine};
use exact_kernel::generated::metric;
use exact_kernel::{
    AxisOffer, ButtonFaceStyle, ButtonImagePlacement, ButtonMeasure, ButtonMeasureRequest,
    ControlCornerStyle, Dimension, Display, NodeRef, NodeType, PropId, StyleId, StyleProps,
    TextAlign, WhiteSpace,
};
use std::rc::Rc;
use tiny_skia::Transform;

#[path = "icon_button.rs"]
mod icon_button;
#[path = "segment.rs"]
pub(super) mod segment;
#[path = "text_button.rs"]
mod text_button;
pub(crate) use icon_button::material_icon;
pub(crate) use text_button::{material_button, MaterialButton};

pub(crate) fn look(name: &str) -> &'static str {
    exact_kernel::generated::button_style(name).map_or("ua", |s| s.look)
}

/// A control's authored pressed background (LLP 1061 D7) and how far its
/// press is toward it; `None` when it writes none or shows no press.
#[derive(Clone, Copy)]
struct PressBackground(Option<([u8; 4], f32)>);

impl PressBackground {
    fn new(node: &NodeRef<'_>, dark: bool, progress: f32) -> Self {
        Self(
            (progress != 0. && node.style.mask.has(StyleId::PressBackgroundColor)).then(|| {
                (
                    rgba(node.style.press_background_color.resolve(dark)),
                    progress,
                )
            }),
        )
    }

    /// `base` (none: transparent) with the pressed background blended over
    /// it; none when neither shows.
    fn mix(self, base: Option<[u8; 4]>) -> Option<[u8; 4]> {
        match self.0 {
            Some((pressed, progress)) => Some(press_mix(base.unwrap_or([0; 4]), pressed, progress)),
            None => base,
        }
    }

    /// `base` with the pressed background blended over it.
    fn over(self, base: [u8; 4]) -> [u8; 4] {
        self.0.map_or(base, |(pressed, progress)| {
            press_mix(base, pressed, progress)
        })
    }

    /// How far the authored background replaces the control's own look.
    fn progress(self) -> f32 {
        self.0.map_or(0., |(_, progress)| progress.clamp(0., 1.))
    }
}

/// The neutral look's button type (LLP 1115.000 D17), as the page's sheet
/// sets it: the size the button inherits, or the one its `controlSize`
/// names in rem (LLP 1069.011.001 D8), at weight 500 on its font's own line.
/// A size or weight the author wrote is theirs.
fn neutral_typography(style: &StyleProps, size: Option<f32>) -> StyleProps {
    let mut out = style.clone();
    if let Some(size) = size.filter(|_| !style.mask.has(StyleId::FontSize)) {
        out.font_size = size;
    }
    if !style.mask.has(StyleId::FontWeight) {
        out.font_weight = look::number(metric::CONTROL_WEIGHT) as u16;
    }
    if !style.mask.has(StyleId::WhiteSpace) {
        out.white_space = WhiteSpace::Normal;
    }
    if !style.mask.has(StyleId::TextAlign) {
        out.text_align = TextAlign::Center;
    }
    out
}

/// A length of the Material look, dp.
pub(super) fn material_dp(index: usize) -> f32 {
    exact_kernel::style::metrics::length_in(
        index,
        exact_kernel::style::metrics::Column::Material,
        0.0,
        0.0,
    )
    .expect("a Material row")
}

/// A number of the Material look.
pub(super) fn material_number(index: usize) -> f32 {
    exact_kernel::style::metrics::number_in(index, exact_kernel::style::metrics::Column::Material)
        .expect("a Material row")
}

/// Material's label-large (14 sp on a 20 sp line, weight 500, 0.1 sp
/// tracking) at the control's starting size, 16 sp: 14 of it, by the
/// `controlSize`'s `scale`. What the author wrote wins.
fn material_typography(style: &StyleProps, scale: f32) -> StyleProps {
    let mut out = style.clone();
    out.font_family = 0;
    out.font_style = exact_kernel::FontStyle::Normal;
    out.line_height = exact_kernel::LineHeight::Number(f64::from(20.0f32 / 14.0));
    out.letter_spacing = 0.1 * style.font_size / 16.0;
    if !style.mask.has(StyleId::FontSize) {
        out.font_size = style.font_size * 14.0 / 16.0 * scale;
    }
    if !style.mask.has(StyleId::FontWeight) {
        out.font_weight = 500;
    }
    if !style.mask.has(StyleId::WhiteSpace) {
        out.white_space = WhiteSpace::Normal;
    }
    if !style.mask.has(StyleId::TextAlign) {
        out.text_align = TextAlign::Center;
    }
    out
}

/// Geometry resolved by `ButtonFaceStyle::resolve_geometry` before host layout.
fn points(d: Dimension) -> f32 {
    match d {
        Dimension::Points(n) => n,
        _ => 0.0,
    }
}

fn typography(style: &StyleProps, scale: f32) -> StyleProps {
    let mut out = style.clone();
    // Linux's control typography is independent of an ancestor's font.
    out.font_family = 0;
    out.font_style = exact_kernel::FontStyle::Normal;
    out.line_height = exact_kernel::LineHeight::Normal;
    out.letter_spacing = 0.0;
    if !style.mask.has(StyleId::FontSize) {
        out.font_size = 16.0 * scale;
    }
    if !style.mask.has(StyleId::FontWeight) {
        out.font_weight = 400;
    }
    if !style.mask.has(StyleId::WhiteSpace) {
        out.white_space = WhiteSpace::Normal;
    }
    if !style.mask.has(StyleId::TextAlign) {
        out.text_align = TextAlign::Center;
    }
    out
}

fn declared(style: &StyleProps, id: StyleId) -> bool {
    style.mask.union(style.written).has(id)
}

fn tab_length(rows: &ButtonFaceStyle, id: usize, em: f32) -> f32 {
    exact_kernel::style::metrics::length_in(
        id,
        exact_kernel::style::metrics::Column::Neutral,
        em,
        rows.neutral_tab_root.expect("admitted neutral tab"),
    )
    .expect("neutral tab metric")
}

fn face_typography(
    rows: &ButtonFaceStyle,
    material: bool,
    icon: bool,
) -> (StyleProps, Option<StyleProps>, StyleProps) {
    let neutral = look::neutral();
    let segment = rows.segment.is_some() && look::material();
    let tab_root = rows.neutral_tab_root;
    let tab_length = |id, em| tab_length(rows, id, em);
    let scale = exact_kernel::control::size_scale(rows.button.control_size);
    let said_size = rows.button.mask.has(StyleId::ControlSize).then(|| {
        exact_kernel::control::neutral_font_rem(rows.button.control_size) * rows.root_font_size
    });
    let type_of = |s: &StyleProps| {
        if material || segment {
            material_typography(s, scale)
        } else if neutral {
            let mut style =
                neutral_typography(s, if tab_root.is_some() { None } else { said_size });
            if tab_root.is_some()
                && !declared(s, StyleId::FontSize)
                && !rows.button.written.has(StyleId::FontSize)
            {
                style.font_size = tab_length(metric::TABBAR_FONT, style.font_size);
            }
            style
        } else {
            typography(s, scale)
        }
    };
    let title_style = type_of(&rows.title);
    let subtitle_style = rows.subtitle.as_ref().map(|s| {
        let mut s = type_of(s);
        if !s.mask.has(StyleId::FontSize)
            && !(tab_root.is_some() && s.written.has(StyleId::FontSize))
        {
            s.font_size = title_style.font_size * 0.8;
        }
        s
    });
    let mut symbol_style = rows.symbol.clone();
    if !symbol_style.mask.has(StyleId::FontSize)
        && !(tab_root.is_some() && symbol_style.written.has(StyleId::FontSize))
    {
        symbol_style.font_size = title_style.font_size;
    }
    if tab_root.is_some() && !declared(&rows.symbol, StyleId::FontSize) {
        symbol_style.font_size = tab_length(metric::TABBAR_SYMBOL, title_style.font_size);
    }
    if !symbol_style.mask.has(StyleId::FontWeight) {
        symbol_style.font_weight = title_style.font_weight;
    }
    if let Some((_, size)) = rows.neutral_bar_symbol {
        symbol_style.font_size = size;
    }
    if icon && !symbol_style.mask.has(StyleId::FontSize) {
        symbol_style.font_size = material_dp(metric::ICON_BUTTON_ICON) * scale;
    }
    // A Material button's symbol is beside its title (alone, it is an icon button).
    if material && !declared(&symbol_style, StyleId::FontSize) {
        symbol_style.font_size = material_dp(metric::FILLED_BUTTON_ICON) * scale;
    }
    (title_style, subtitle_style, symbol_style)
}

fn symbol_scale(face: &exact_kernel::PressFace, rows: &ButtonFaceStyle) -> f32 {
    match face.symbol.as_deref() {
        Some(role) if rows.neutral_bar_symbol.is_none() && !rows.neutral_role_floor => {
            look::symbol_scale(role, true)
        }
        _ => 1.0,
    }
}

/// A native button image has no layout frame: decode at its face's drawn size.
pub(crate) fn image_size(kernel: &exact_kernel::Kernel, image: &NodeRef<'_>) -> Option<f32> {
    let parent = kernel.node(image.parent?)?;
    let rows = kernel.button_face_style(parent.id)?;
    let face = kernel.press_face(parent.id)?;
    face.symbol.as_ref()?;
    let said = parent.props.str(PropId::ButtonStyle);
    let icon = material_icon(said, &face, &rows).is_some();
    let material = material_button(said, &rows).is_some() && !icon;
    let (_, _, style) = face_typography(&rows, material, icon);
    Some(style.font_size * symbol_scale(&face, &rows))
}

pub(crate) struct FaceLayout {
    pub(crate) title: Option<Rc<Paragraph>>,
    pub(crate) subtitle: Option<Rc<Paragraph>>,
    pub(crate) title_style: StyleProps,
    pub(crate) subtitle_style: Option<StyleProps>,
    pub(crate) symbol_style: StyleProps,
    pub(crate) padding: [f32; 4],
    pub(crate) text: (f32, f32),
    pub(crate) symbol: f32,
    pub(crate) symbol_box: (f32, f32),
    pub(crate) symbol_offset: (f32, f32),
    pub(crate) gap: f32,
    pub(crate) column: bool,
    pub(crate) leading: bool,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

pub(crate) fn face_layout(
    engine: &mut TextEngine,
    face: &exact_kernel::PressFace,
    rows: &ButtonFaceStyle,
    width: AxisOffer,
    material: Option<MaterialButton>,
    bordered: bool,
    icon: bool,
) -> FaceLayout {
    // Material's buttons share `ButtonDefaults`' metrics, the `filled-button-`
    // rows, but for a text button's narrower padding.
    let material_face = material.is_some();
    let neutral = look::neutral();
    // A member of a segmented group (`exact_kernel::segmented`): Material's
    // segmented button, or the neutral look's segment.
    let segment = rows.segment.is_some() && look::material();
    let neutral_segment = rows.segment.is_some() && neutral;
    let tab_root = rows.neutral_tab_root;
    let tab_length = |id, em| tab_length(rows, id, em);
    let scale = exact_kernel::control::size_scale(rows.button.control_size);
    let (title_style, subtitle_style, symbol_style) = face_typography(rows, material_face, icon);
    let mut column = matches!(
        face.placement,
        ButtonImagePlacement::Top | ButtonImagePlacement::Bottom
    );
    let leading = matches!(
        face.placement,
        ButtonImagePlacement::Leading | ButtonImagePlacement::Top
    );
    if tab_root.is_some() && !declared(&rows.button, StyleId::FlexDirection) {
        column = leading;
    }
    let lone_symbol =
        (face.symbol.is_some() || face.raster) && face.title.is_none() && face.subtitle.is_none();
    // A lone bar item's symbol is already at the bar's scaled size.
    let bar_symbol = rows.neutral_bar_symbol.filter(|_| face.symbol.is_some());
    let symbol_scale = symbol_scale(face, rows);
    let offer = match width {
        AxisOffer::Definite(w) => Some(w),
        AxisOffer::MinContent => Some(0.0),
        AxisOffer::MaxContent => None,
    };
    // The ordinary neutral control's size removes its default padding/floor
    // on that axis. The more specific narrow-tab rule keeps its rem padding
    // and minimum until those properties themselves are authored.
    let em = title_style.font_size;
    let said = |id| (neutral || material_face || segment || icon) && rows.button.written.has(id);
    let (said_width, said_height) = (said(StyleId::Width), said(StyleId::Height));
    let padding_block = neutral
        && !rows.neutral_role_floor
        && (said(StyleId::PaddingTop) || said(StyleId::PaddingBottom));
    let padding_inline = neutral
        && !rows.neutral_role_floor
        && (said(StyleId::PaddingLeft) || said(StyleId::PaddingRight));
    // An icon button's icon sits in the middle of its container.
    let icon_pad =
        (material_dp(metric::ICON_BUTTON_SIZE) - material_dp(metric::ICON_BUTTON_ICON)) / 2.0;
    let inline = if tab_root.is_some() {
        tab_length(metric::TABBAR_PADDING_INLINE, em)
    } else if icon {
        icon_pad * scale
    } else if material == Some(MaterialButton::Text) {
        material_dp(metric::TEXT_BUTTON_PADDING_INLINE) * scale
    } else if material_face {
        material_dp(metric::FILLED_BUTTON_PADDING_INLINE) * scale
    } else if segment {
        material_dp(metric::SEGMENTED_BUTTON_PADDING_INLINE) * scale
    } else if neutral_segment {
        look::px(metric::SEGMENT_PADDING_INLINE, em)
    } else if said_width {
        0.0
    } else if lone_symbol {
        look::px(metric::BUTTON_PADDING_INLINE_SYMBOL, em)
    } else {
        look::px(metric::BUTTON_PADDING_INLINE, em)
    };
    // An icon beside the title has `ButtonDefaults`' `…WithIconContentPadding`:
    // its own side, Compose's start, and the title's, its end.
    let with_icon = material_face
        && !column
        && (face.title.is_some() || face.subtitle.is_some())
        && (face.symbol.is_some() || face.raster);
    let (icon_side, title_side) = match material {
        Some(MaterialButton::Text) if with_icon => (
            inline,
            material_dp(metric::TEXT_BUTTON_PADDING_WITH_ICON) * scale,
        ),
        Some(_) if with_icon => (
            material_dp(metric::FILLED_BUTTON_PADDING_ICON) * scale,
            inline,
        ),
        _ => (inline, inline),
    };
    let icon_left = leading != (rows.button.direction == exact_kernel::Direction::Rtl);
    let (left, right) = if icon_left {
        (icon_side, title_side)
    } else {
        (title_side, icon_side)
    };
    let block = if tab_root.is_some() {
        tab_length(metric::TABBAR_PADDING_BLOCK, em)
    } else if icon {
        icon_pad * scale
    } else if material_face {
        material_dp(metric::FILLED_BUTTON_PADDING_BLOCK) * scale
    } else if segment {
        material_dp(metric::SEGMENTED_BUTTON_PADDING_BLOCK) * scale
    } else if neutral_segment {
        look::px(metric::SEGMENT_PADDING_BLOCK, em)
    } else if said_height {
        if symbol_scale > 1.0 && !column && !lone_symbol {
            em * 0.125
        } else {
            0.0
        }
    } else {
        look::px(metric::BUTTON_PADDING_BLOCK, em)
    };
    let edge = if tab_root.is_some() {
        0.0
    } else if neutral {
        look::px(metric::CONTROL_LINE, em)
    } else {
        0.0
    };
    // The rows that pad the button's left and right, as its direction
    // places them (`StyleProps::physical`).
    let pair = exact_kernel::style::sides::Pair::Padding;
    let [left_id, right_id] = rows.button.physical_rows(pair, rows.button.direction);
    let [left_d, right_d] = rows.button.physical(pair, rows.button.direction);
    let padding = [
        (
            StyleId::PaddingTop,
            rows.button.padding_top.clone(),
            7.0,
            block,
        ),
        (right_id, right_d.clone(), 9.0, right),
        (
            StyleId::PaddingBottom,
            rows.button.padding_bottom.clone(),
            7.0,
            block,
        ),
        (left_id, left_d.clone(), 9.0, left),
    ]
    .map(|(id, d, default, look)| {
        let edge = if !bordered
            && match id {
                StyleId::PaddingTop | StyleId::PaddingBottom => padding_block,
                _ => padding_inline,
            } {
            0.0
        } else {
            edge
        };
        edge + if rows.button.mask.has(id) || (tab_root.is_some() && rows.button.written.has(id)) {
            points(d)
        } else if neutral || material_face || segment || icon {
            look
        } else {
            default * scale
        }
    });
    let symbol = if face.symbol.is_some() {
        symbol_style.font_size * symbol_scale
    } else {
        0.0
    };
    // The neutral sheet lets the large symbol overhang its one-em slot.
    // Beside a title it keeps its full width; stacked, only its margin
    // toward the title is negative, a quarter of the box's growth.
    let (symbol_box, symbol_offset) = if let Some((slot, _)) = bar_symbol {
        let offset = (slot - symbol) / 2.0;
        ((slot, slot), (offset, offset))
    } else if symbol_scale > 1.0 {
        let em = symbol_style.font_size;
        let growth = symbol - em;
        if lone_symbol {
            ((em, em), (-growth / 2.0, -growth / 2.0))
        } else if column {
            (
                (symbol, symbol - growth / 4.0),
                (0.0, if leading { 0.0 } else { -growth / 4.0 }),
            )
        } else {
            ((symbol, em), (0.0, -growth / 2.0))
        }
    } else {
        ((symbol, symbol), (0.0, 0.0))
    };
    let (sw, sh) = symbol_box;
    let gap = if symbol > 0.0 && (face.title.is_some() || face.subtitle.is_some()) {
        if tab_root.is_some() {
            let (id, own_gap) = if column {
                (StyleId::RowGap, rows.button.row_gap)
            } else {
                (StyleId::ColumnGap, rows.button.column_gap)
            };
            if declared(&rows.button, id) {
                own_gap
            } else if column {
                tab_length(metric::TABBAR_GAP, em)
            } else {
                0.0
            }
        } else {
            rows.image_gap.unwrap_or_else(|| {
                if material_face {
                    material_dp(metric::FILLED_BUTTON_ICON_GAP) * scale
                } else if !neutral {
                    title_style.font_size * 0.5
                } else if !rows.neutral_role_floor {
                    look::px(metric::BUTTON_IMAGE_GAP, em)
                } else if column {
                    // A stacked face's space is `var(--exact-button-row-gap, 1em)`
                    // (button_css.rs), which only the ordinary face sets.
                    em
                } else if rows.neutral_menu_row && !rows.button.mask.has(StyleId::FlexDirection) {
                    look::px(metric::MENU_ROW_GAP, em)
                } else {
                    // A space in the button's type: the shell's own, which a
                    // written direction restores on a menu row (button_css.rs).
                    let mut wide = |text| {
                        engine
                            .paragraph(&super::text_spec(&title_style, text), None)
                            .width
                    };
                    (wide("a a") - wide("aa")).max(0.0)
                }
            })
        }
    } else {
        0.0
    };
    let floor = |said: bool| {
        if neutral && !said {
            look::px(metric::CONTROL_HEIGHT, em)
        } else if icon && !said {
            material_dp(metric::ICON_BUTTON_SIZE) * scale
        } else if material_face && !said {
            material_dp(metric::FILLED_BUTTON_HEIGHT) * scale
        } else if segment && !said {
            material_dp(metric::SEGMENTED_BUTTON_HEIGHT) * scale
        } else {
            0.0
        }
    };
    let min_width = if material_face && !said_width {
        material_dp(metric::FILLED_BUTTON_MIN_WIDTH) * scale
    } else if segment && !said_width {
        material_dp(metric::SEGMENTED_BUTTON_MIN_WIDTH) * scale
    } else {
        floor(said_width || padding_inline)
    };
    // A Material segment keeps room for its check beside the label whether
    // or not it shows, so it keeps its size as the choice moves.
    let check = if segment {
        segment::check_room(scale)
    } else {
        0.0
    };
    let min_height = if tab_root.is_some() {
        if declared(&rows.button, StyleId::MinHeight) {
            0.0
        } else {
            tab_length(metric::TABBAR_HEIGHT, em)
        }
    } else if neutral_segment && !said_height {
        // The control's height less the track's padding either side.
        look::px(metric::CONTROL_HEIGHT, em) - 2.0 * look::px(metric::SEGMENTED_PADDING, em)
    } else {
        floor(said_height || padding_block)
    };
    let title_spec = face
        .title
        .as_deref()
        .map(|t| super::text_spec(&title_style, t));
    let subtitle_spec = face
        .subtitle
        .as_deref()
        .zip(subtitle_style.as_ref())
        .map(|(t, s)| super::text_spec(s, t));
    let natural = [title_spec.as_ref(), subtitle_spec.as_ref()]
        .into_iter()
        .flatten()
        .map(|spec| engine.paragraph(spec, None).width)
        .fold(0.0f32, f32::max);
    let room = offer.map(|w| {
        (w - padding[1] - padding[3] - check - if column { 0.0 } else { sw + gap }).max(0.0)
    });
    let room = room.map(|room| room.min(natural));
    let mut paragraph = |spec: Option<&_>, style: &StyleProps| {
        spec.map(|spec| {
            let p = engine.paragraph(spec, room);
            if style.white_space == WhiteSpace::Nowrap {
                room.and_then(|w| p.ellipsized(w)).unwrap_or(p)
            } else {
                p
            }
        })
    };
    let title = paragraph(title_spec.as_ref(), &title_style);
    let subtitle = subtitle_style
        .as_ref()
        .and_then(|s| paragraph(subtitle_spec.as_ref(), s));
    let extent = title
        .as_ref()
        .map_or(0.0, |p| p.width)
        .max(subtitle.as_ref().map_or(0.0, |p| p.width));
    let tw = room.filter(|w| *w > 0.0).unwrap_or(extent);
    let th = title.as_ref().map_or(0.0, |p| p.height) + subtitle.as_ref().map_or(0.0, |p| p.height);
    let (w, h) = if column {
        (tw.max(sw), th + sh + gap)
    } else {
        (tw + sw + gap, th.max(sh))
    };
    let w = w + check;
    FaceLayout {
        title,
        subtitle,
        title_style,
        subtitle_style,
        symbol_style,
        padding,
        text: (tw, th),
        symbol,
        symbol_box,
        symbol_offset,
        gap,
        column,
        leading,
        width: offer
            .filter(|_| width != AxisOffer::MinContent)
            .map_or((w + padding[1] + padding[3]).max(min_width), |off| {
                (w + padding[1] + padding[3]).max(min_width).min(off)
            }),
        height: (h + padding[0] + padding[2]).max(min_height),
    }
}

pub(crate) fn measure(engine: &mut TextEngine, request: &ButtonMeasureRequest) -> ButtonMeasure {
    let said = request.button_style.as_deref();
    let icon = material_icon(said, &request.face, &request.style).is_some();
    let face = face_layout(
        engine,
        &request.face,
        &request.style,
        request.width,
        material_button(said, &request.style).filter(|_| !icon),
        said.unwrap_or("bordered") == "bordered",
        icon,
    );
    ButtonMeasure {
        width: face.width,
        height: face.height,
        provisional: false,
    }
}

impl Painter {
    /// Whether `id` shows pressed, for what draws from the pressed control
    /// rather than from a press's progress (a row's wash, Material's ripple,
    /// a field's arrival): a contact's press or a held one.
    pub(crate) fn presses(&self, id: exact_kernel::ViewId) -> bool {
        self.feedback.1 == Some(id) || self.held_press == Some(id)
    }

    /// The neutral look's button under its title (LLP 1115.000 D17), and the
    /// ink the title takes: emphasis is a fill, and a state adds one thing.
    /// The unsaid button and `bordered` are an outline in the label's ink and
    /// `gray` a neutral fill; `fill` is the accent under the ink that reads
    /// on it; `soft` and `text` are the accent as ink, on a tint of it or on
    /// nothing. A destructive button's accent is the red. Where a pointer
    /// hovers a wash of the ink lies over the fill, and a stronger one while
    /// pressed, except `fill` and `text`, which fade their ink (neutral.css);
    /// disabled, the ink is the grey and an accent fill a neutral.
    #[allow(clippy::too_many_arguments)]
    fn neutral_face(
        &mut self,
        node: &NodeRef<'_>,
        shape: &Shape,
        style: &str,
        gray: bool,
        menu_row: bool,
        segment: bool,
        press: super::Presented,
        walk: &super::Walk<'_, '_>,
        ts: Transform,
    ) -> [u8; 4] {
        use look::{fade, number, role};
        let dark = self.dark;
        let disabled = node.props.bool(PropId::Disabled) == Some(true);
        let destructive = node.props.bool(PropId::Destructive) == Some(true);
        let authored = control::accent(node, dark);
        let accent = match authored {
            None if destructive => role("-exact-system-red", dark),
            _ => control::accents(authored, dark).color,
        };
        let hover = !disabled && self.feedback.0 == Some(node.id);
        let background = PressBackground::new(node, dark, press.press_background);
        // The button's own pressed look, where no authored background
        // replaces it; each moves on its own track (LLP 1061 D7 "Timing").
        let (mut background_progress, mut color_progress) = (
            if background.0.is_some() {
                0.
            } else {
                press.press_background
            },
            press.press_color,
        );
        if let Some(palette) = look::contrast().filter(|_| authored.is_none()) {
            // A segment's chosen member is the selected item, disabled or
            // not, and a pointer over one, or a press, gives it none of that
            // pair, as the web's sheet has it under forced colours
            // (`SelectedItem`).
            let chosen = segment && segment::chosen(node);
            if segment {
                (background_progress, color_progress) = (0., 0.);
            }
            let active = chosen || (!segment && !disabled && (hover || style == "fill"));
            let ink = if active {
                palette.highlighted_text
            } else if disabled {
                palette.disabled
            } else {
                press_mix(
                    palette.button_text,
                    palette.highlighted_text,
                    color_progress,
                )
            };
            if !node.style.written.has(StyleId::BackgroundColor) {
                let fill = if active {
                    palette.highlight
                } else {
                    press_mix(palette.button, palette.highlight, background_progress)
                };
                self.backend.fill(shape, background.over(fill), ts);
            }
            if style != "text" || active || background_progress > 0. {
                super::neutral::edge(
                    self.backend.as_mut(),
                    shape,
                    1.,
                    if style == "text" && !active {
                        fade(ink, background_progress)
                    } else {
                        ink
                    },
                    ts,
                );
            }
            return ink;
        }
        if segment {
            return self.neutral_segment(node, shape, hover, background, ts);
        }
        let label = role("-exact-label", dark);
        if node.is_neutral_tab()
            && matches!(
                node.props.str(PropId::ButtonStyle).unwrap_or("bordered"),
                "bordered" | "gray"
            )
        {
            if let Some(background) = background.mix(None) {
                self.backend.fill(shape, background, ts);
            }
            return if disabled {
                role("GrayText", dark)
            } else if node.props.bool(PropId::AccessibilitySelected) == Some(true) {
                control::accents(authored, dark).color
            } else if hover {
                label
            } else {
                role("-exact-secondary-label", dark)
            };
        }
        // A wash of a role where the fill is neutral, of the ink where it is
        // the accent's.
        let mix_wash = |hover_wash, pressed_wash| {
            let rest = if hover { hover_wash } else { [0; 4] };
            let color = press_mix(rest, pressed_wash, background_progress);
            (color[3] > 0).then_some(color)
        };
        let neutral_wash = || {
            mix_wash(
                role("-exact-quaternary-fill", dark),
                role("-exact-tertiary-fill", dark),
            )
        };
        let line = look::px(metric::CONTROL_LINE, super::neutral::em(node));
        let (fill, edge, wash, ink) = match style {
            "fill" if disabled => (Some(role("-exact-tertiary-fill", dark)), None, None, label),
            "fill" => {
                let ink = look::ink_over(accent, || self.ink_ground(walk, node.id));
                let alpha = number(metric::BUTTON_PRESSED_ALPHA);
                let wash = mix_wash(
                    fade(ink, number(metric::BUTTON_HOVER_FILLED)),
                    if dark {
                        fade([255; 4], number(metric::BUTTON_PRESSED_LIGHTEN))
                    } else {
                        [0; 4]
                    },
                );
                let fill = if dark {
                    accent
                } else {
                    press_mix(accent, fade(accent, alpha), background_progress)
                };
                (
                    Some(fill),
                    None,
                    wash,
                    press_mix(ink, fade(ink, alpha), color_progress),
                )
            }
            "soft" if disabled => (Some(role("-exact-tertiary-fill", dark)), None, None, label),
            "soft" => {
                let wash = mix_wash(
                    fade(accent, number(metric::BUTTON_HOVER_TINTED)),
                    fade(accent, number(metric::BUTTON_PRESSED_TINTED)),
                );
                let tint = fade(accent, number(metric::BUTTON_TINT_ALPHA));
                (Some(tint), None, wash, accent)
            }
            "text" => (None, None, menu_row.then(neutral_wash).flatten(), accent),
            _ => {
                let ink = if destructive { accent } else { label };
                let fill = gray.then(|| role("-exact-secondary-fill", dark));
                let edge = (!gray).then(|| {
                    if disabled {
                        role("-exact-separator", dark)
                    } else {
                        look::line(dark)
                    }
                });
                (fill, edge, neutral_wash(), ink)
            }
        };
        for color in [
            background.mix(fill),
            wash.map(|c| fade(c, 1. - background.progress())),
        ]
        .into_iter()
        .flatten()
        .filter(|c| c[3] != 0)
        {
            self.backend.fill(shape, color, ts);
        }
        let bar_button = node.props.str(PropId::ButtonStyle).unwrap_or("bordered") == "bordered"
            && !matches!(
                node.props.str(PropId::AccessibilityRole),
                Some("tab" | "radio")
            )
            && node.inside_neutral_header();
        if let Some(color) = edge.filter(|_| !bar_button) {
            super::neutral::edge(self.backend.as_mut(), shape, line, color, ts);
        }
        if disabled {
            role("GrayText", dark)
        } else {
            ink
        }
    }

    pub(super) fn button_control(
        &mut self,
        node: &NodeRef<'_>,
        rect: Rect4,
        ts: Transform,
        face: &exact_kernel::PressFace,
        rows: &ButtonFaceStyle,
        walk: &super::Walk<'_, '_>,
    ) -> Shape {
        let focused = walk.scene.focus == Some(node.id) && self.ringless != Some(node.id);
        let mut ancestor = node.parent;
        let mut menu_row = false;
        while let Some(parent) = ancestor.and_then(|id| walk.scene.kernel.node(id)) {
            if parent.props.str(PropId::AccessibilityRole) == Some("menu") {
                menu_row = true;
                break;
            }
            ancestor = parent.parent;
        }
        let dark = self.dark;
        let neutral = look::neutral();
        let disabled = node.props.bool(PropId::Disabled) == Some(true);
        let icon = material_icon(node.props.str(PropId::ButtonStyle), face, rows);
        let material =
            material_button(node.props.str(PropId::ButtonStyle), rows).filter(|_| icon.is_none());
        let filled = material == Some(MaterialButton::Filled);
        // A member of a segmented group: this face with the segment's chrome.
        let material_segment = rows.segment.filter(|_| look::material());
        let checked = segment::chosen(node);
        let rtl =
            node.computed_row(StyleId::Direction, |s| s.direction) == exact_kernel::Direction::Rtl;
        // The neutral look's disabled button is the grey ink, not a fade;
        // Material's is its own colours (below).
        let dim = |mut c: [u8; 4]| {
            // A Material segment's disabled colours are its own (`segment.rs`).
            if disabled
                && !neutral
                && material.is_none()
                && material_segment.is_none()
                && icon.is_none()
            {
                c[3] = (c[3] as f32 * 0.45) as u8;
            }
            c
        };
        let authored_accent = control::accent(node, dark);
        let accents = control::accents(authored_accent, dark);
        let accent = accents.color;
        let accent_paint = |c| if authored_accent.is_some() { c } else { dim(c) };
        let soft = |a| [accent[0], accent[1], accent[2], a];
        let label = if dark { [255; 4] } else { [0, 0, 0, 255] };
        let name = node.props.str(PropId::ButtonStyle).unwrap_or("bordered");
        let look = look(name);
        let radii = [
            (
                StyleId::BorderRadiusTopLeft,
                rows.button.border_radius_top_left.clone(),
            ),
            (
                StyleId::BorderRadiusTopRight,
                rows.button.border_radius_top_right.clone(),
            ),
            (
                StyleId::BorderRadiusBottomRight,
                rows.button.border_radius_bottom_right.clone(),
            ),
            (
                StyleId::BorderRadiusBottomLeft,
                rows.button.border_radius_bottom_left.clone(),
            ),
        ]
        .map(|(id, radius)| {
            if rows.button.mask.has(id) {
                points(radius)
            } else if icon.is_some() {
                // `IconButtonDefaults`' shapes are round.
                rect.3 / 2.0
            } else if material.is_some()
                && matches!(
                    rows.button.control_corner_style,
                    ControlCornerStyle::Dynamic | ControlCornerStyle::Capsule
                )
            {
                rect.3 / 2.0
            } else if neutral {
                // One shape for every style, and a capsule where one is said.
                match rows.button.control_corner_style {
                    ControlCornerStyle::Capsule => rect.3 / 2.0,
                    _ => look::px(metric::CONTROL_RADIUS, rows.button.font_size),
                }
            } else {
                match rows.button.control_corner_style {
                    ControlCornerStyle::Capsule => rect.3 / 2.0,
                    ControlCornerStyle::Small => 4.0,
                    ControlCornerStyle::Medium => 6.0,
                    ControlCornerStyle::Large => 10.0,
                    ControlCornerStyle::Dynamic if look.contains("glass") => rect.3 / 2.0,
                    ControlCornerStyle::Dynamic => 6.0,
                }
            }
        });
        // A corner style the author wrote is theirs, as a radius is.
        let cornered = rows.button.mask.has(StyleId::ControlCornerStyle);
        let radii = match rows.segment.filter(|_| !cornered) {
            Some(place) => {
                let em = rows.button.font_size;
                let own = segment::radii(place, rtl, rect.3, look::neutral(), em);
                let said = [
                    StyleId::BorderRadiusTopLeft,
                    StyleId::BorderRadiusTopRight,
                    StyleId::BorderRadiusBottomRight,
                    StyleId::BorderRadiusBottomLeft,
                ];
                std::array::from_fn(|i| match rows.button.mask.has(said[i]) {
                    true => radii[i],
                    false => own[i],
                })
            }
            None => radii,
        };
        // Compose lays its button out in whole pixels: Material's is drawn
        // with its edges on the pixel grid.
        let drawn = match material.is_some() || material_segment.is_some() || icon.is_some() {
            true => {
                let grid = |v, vertical| super::material::on_grid(v, ts, vertical, self.scale);
                let (x0, y0) = (grid(rect.0, false), grid(rect.1, true));
                let (x1, y1) = (grid(rect.0 + rect.2, false), grid(rect.1 + rect.3, true));
                (x0, y0, x1 - x0, y1 - y0)
            }
            false => rect,
        };
        let shape = Shape::new(drawn, radii);
        let press = (walk.scene.presented)(node.id);
        let background = PressBackground::new(node, dark, press.press_background);
        let ground = |native| background.over(native);
        let ink = match look {
            // Material's filled button: `primary` under `onPrimary`, and
            // disabled `onSurface` under `onSurfaceVariant`, each at its
            // `filled-button-disabled-` row's opacity
            // (`ButtonDefaults.buttonColors`).
            _ if material_segment.is_some() => {
                self.material_segment(node, &shape, checked, focused, background, ts)
            }
            _ if icon.is_some() => {
                let kind = icon.expect("an icon button");
                self.material_icon_button(node, &shape, kind, accents, walk, background, ts)
            }
            _ if material.is_some() && !filled => {
                let kind = material.expect("a Material button");
                self.material_button(node, &shape, kind, accent, background, ts)
            }
            _ if filled && disabled && authored_accent.is_none() => {
                let at = |role: &str, index: usize| {
                    let mut c = look::role(role, dark);
                    c[3] = (f32::from(c[3]) * material_number(index)).round() as u8;
                    c
                };
                let container = at("CanvasText", metric::FILLED_BUTTON_DISABLED_CONTAINER);
                self.backend.fill(&shape, container, ts);
                at(
                    "-exact-secondary-label",
                    metric::FILLED_BUTTON_DISABLED_LABEL,
                )
            }
            _ if filled => {
                self.backend.fill(&shape, ground(accent), ts);
                accents.ink(|| self.ink_ground(walk, node.id))
            }
            "glass" | "glass-fill" if neutral && disabled => {
                // The look merges clear and ordinary glass; the authored name
                // retains which material replaces a disabled prominent fill.
                let material = exact_kernel::generated::material(if name.contains("clear") {
                    "glass-clear"
                } else {
                    "glass"
                })
                .unwrap();
                self.backend.fill(
                    &shape,
                    if dark { material.dark } else { material.light },
                    ts,
                );
                look::role("GrayText", dark)
            }
            _ if neutral && !look.contains("glass") => {
                let segment = rows.segment.is_some();
                self.neutral_face(
                    node,
                    &shape,
                    look,
                    name == "gray",
                    menu_row,
                    segment,
                    press,
                    walk,
                    ts,
                )
            }
            "text" => {
                if let Some(color) = background.mix(None) {
                    self.backend.fill(&shape, color, ts);
                }
                accent
            }
            "soft" => {
                self.backend
                    .fill(&shape, ground(accent_paint(soft(38))), ts);
                accent
            }
            "fill" | "glass-fill" => {
                self.backend.fill(&shape, ground(accent_paint(accent)), ts);
                accents.ink(|| self.ink_ground(walk, node.id))
            }
            "glass" => {
                self.backend.fill(
                    &shape,
                    ground(dim(if dark {
                        [38, 38, 41, 179]
                    } else {
                        [255, 255, 255, 179]
                    })),
                    ts,
                );
                label
            }
            _ => {
                self.backend.fill(
                    &shape,
                    dim(if dark {
                        [72, 72, 74, 255]
                    } else {
                        [198, 198, 200, 255]
                    }),
                    ts,
                );
                self.backend.fill(
                    &shape.inset(1.0),
                    ground(dim(if dark {
                        [44, 44, 46, 255]
                    } else {
                        [239, 239, 239, 255]
                    })),
                    ts,
                );
                label
            }
        };
        // Material's press (D9), and a key's focus as the state layer, in the
        // content's colour; a segment draws its own.
        if material_segment.is_none() && !disabled {
            if focused && look::material() && !control::ringless(node) {
                self.focus_layer(&shape, ink, ts);
            }
            self.ripple(node, &shape, ink, ts);
        }
        // The title has the room layout gave it: a box drawn on whole pixels
        // can be a fraction of one narrower, and would wrap or cut the title.
        let room = rect.2 + (node.frame.width - self.drawn(node).width);
        let layout = face_layout(
            &mut self.text.borrow_mut(),
            face,
            rows,
            AxisOffer::Definite(room),
            material,
            name == "bordered",
            icon.is_some(),
        );
        let (x, y, w, h) = rect;
        let [pt, pr, pb, pl] = layout.padding;
        // A checked Material segment's check, before the content in its
        // line (after it, right to left), as Compose places its icon.
        let scale = exact_kernel::control::size_scale(rows.button.control_size);
        let check = (material_segment.is_some() && checked).then(|| segment::check_room(scale));
        let room = check.unwrap_or(0.0);
        let (sw, sh) = layout.symbol_box;
        // The content (a line, or a stack in a column) and the check beside
        // it, in one horizontal line.
        let (stack, ch) = if layout.column {
            (layout.text.0.max(sw), layout.text.1 + sh + layout.gap)
        } else {
            (layout.text.0 + sw + layout.gap, layout.text.1.max(sh))
        };
        let cw = stack + room;
        let free = (w - pl - pr - cw).max(0.0);
        let align = layout
            .title_style
            .text_align
            .physical(layout.title_style.direction);
        let start = x
            + pl
            + match align {
                TextAlign::Left | TextAlign::Start => 0.0,
                TextAlign::Right | TextAlign::End => free,
                _ => free / 2.0,
            };
        let bx = start + if rtl { 0.0 } else { room };
        let tab = rows.neutral_tab_root.is_some();
        let vertical_free = (h - pt - pb - ch) / 2.0;
        let by = y
            + pt
            + if tab && !layout.column {
                vertical_free
            } else {
                vertical_free.max(0.0)
            };
        let leading = layout.leading;
        // In an overconstrained tab grid the text track can shrink below its
        // line. The image keeps its size; the centered title is clipped by the
        // authored button box, as on the page.
        let text_room = if tab && layout.column {
            (h - pt - pb - sh - layout.gap).max(0.0).min(layout.text.1)
        } else {
            layout.text.1
        };
        let text_shift = (text_room - layout.text.1) / 2.0;
        let (tx, ty, sx, sy) = if layout.column {
            (
                bx + (stack - layout.text.0) / 2.0,
                by + text_shift + if leading { sh + layout.gap } else { 0.0 },
                bx + (stack - sw) / 2.0,
                by + if leading { 0.0 } else { text_room + layout.gap },
            )
        } else {
            let symbol_left = leading != (rows.button.direction == exact_kernel::Direction::Rtl);
            let mut ty = by + (ch - layout.text.1) / 2.0;
            // Center single-line neutral button labels on their cap-height ink
            // band and snap the baseline to the nearest device pixel (#2572).
            if neutral
                && layout.subtitle.is_none()
                && layout.title_style.text_box_trim == exact_kernel::TextBoxTrim::None
            {
                if let Some(p) = &layout.title {
                    if let Some(cap) = p.single_line_cap_height() {
                        let scale = self.scale.max(f32::EPSILON);
                        let ideal_baseline = by + (ch + cap) / 2.0;
                        let snapped = (ideal_baseline * scale).round();
                        ty = snapped / scale - p.first_baseline;
                        // Both CPU (`ink::physical`) and Ink GPU floor `(origin.1 + baseline) * scale`.
                        if (ty + p.first_baseline) * scale < snapped {
                            ty = ty.next_up();
                        }
                    }
                }
            }
            (
                bx + if symbol_left { sw + layout.gap } else { 0.0 },
                ty,
                bx + if symbol_left {
                    0.0
                } else {
                    layout.text.0 + layout.gap
                },
                by + (ch - sh) / 2.0,
            )
        };
        let fade_face = neutral && look == "text" && !disabled && !menu_row;
        let active_ink = (node.style.mask.has(StyleId::PressColor) && press.press_color != 0.)
            .then(|| rgba(node.style.press_color.resolve(dark)));
        let color = |style: &StyleProps, fallback, child: Option<&NodeRef<'_>>| {
            let resolved = if style.mask.has(StyleId::TextColor) {
                rgba(style.text_color.resolve(dark))
            } else if authored_accent.is_some() {
                fallback
            } else {
                dim(fallback)
            };
            // Resolve authored ink before fading or pressing it; an explicitly
            // tinted symbol bypasses this closure and the focus ring is
            // painted separately.
            if let Some(ink) = active_ink
                .filter(|_| child.is_none_or(|c| c.source_of(StyleId::TextColor) != Some(c.id)))
            {
                press_mix(resolved, ink, press.press_color)
            } else if fade_face {
                press_mix(
                    resolved,
                    look::fade(resolved, look::number(metric::BUTTON_PRESSED_ALPHA)),
                    press.press_color,
                )
            } else {
                resolved
            }
        };
        let texts: Vec<_> = if active_ink.is_some() {
            node.child_nodes()
                .filter(|n| n.node_type == NodeType::Text && n.style.display != Display::None)
                .collect()
        } else {
            Vec::new()
        };
        // Only the lone neutral symbol overhangs the face's clip. Ancestor
        // clips still apply, and hit testing keeps the button's border box.
        let overhang = neutral
            && !rows.neutral_role_floor
            && face.title.is_none()
            && face.subtitle.is_none()
            && face
                .symbol
                .as_deref()
                .is_some_and(|s| look::symbol_scale(s, true) > 1.0)
            && !node.is_neutral_sheet_word();
        let face_clip = if overhang {
            super::field::overflow_clip(&shape, [0.0; 4], super::field::effective_overflow(node))
        } else {
            Some(Shape::rect(rect))
        };
        if let Some(clip) = &face_clip {
            self.backend.push_clip(clip, ts);
        }
        if let Some(p) = &layout.title {
            let painted = super::material::FieldText::painted(p, (tx, ty), ts);
            self.row_field_text(node.id, super::material::Part::Label, painted);
            let palette = [crate::text::RunPaint {
                color: color(&layout.title_style, ink, texts.first()),
                source: node.id,
            }];
            self.backend
                .text(&mut self.text.borrow_mut(), p, &palette, (tx, ty), ts);
        }
        if let (Some(p), Some(style)) = (&layout.subtitle, &layout.subtitle_style) {
            let palette = [crate::text::RunPaint {
                color: color(
                    style,
                    [
                        ink[0],
                        ink[1],
                        ink[2],
                        (u16::from(ink[3]) * 180 / 255) as u8,
                    ],
                    texts.get(1),
                ),
                source: node.id,
            }];
            self.backend.text(
                &mut self.text.borrow_mut(),
                p,
                &palette,
                (tx, ty + layout.title.as_ref().map_or(0.0, |p| p.height)),
                ts,
            );
        }
        if let Some(symbol) = face
            .symbol
            .as_ref()
            .filter(|_| !self.split_hides_symbol(node))
        {
            let image = node
                .child_nodes()
                .find(|n| n.node_type == NodeType::Image && n.style.display != Display::None);
            let tint = if layout.symbol_style.mask.has(StyleId::TintColor) {
                layout
                    .symbol_style
                    .tint_color
                    .map(|c| rgba(c.resolve(dark)))
                    .unwrap_or(ink)
            } else {
                color(&layout.title_style, ink, image.as_ref())
            };
            let rect = (
                sx + layout.symbol_offset.0,
                sy + layout.symbol_offset.1,
                layout.symbol,
                layout.symbol,
            );
            if let Some(image) = image.filter(|n| {
                n.props
                    .str(PropId::ImageSource)
                    .and_then(crate::image::file_icon)
                    .is_some()
            }) {
                let edge = Shape::rect(rect);
                self.row_image(image.id, walk.scene.images.get(&image.id));
                self.row_slot(image.id, rect, edge, ts);
                self.backend.slot_begin(image.id);
                self.picture(walk, &image, rect, edge, ts);
                self.backend.slot_end();
            } else {
                self.symbol_face(symbol, &layout.symbol_style, rect, tint, ts);
            }
        }
        if let Some((badge, root)) = face.item_badge.as_ref().zip(
            rows.neutral_tab_root
                .or_else(|| node.inside_neutral_header().then_some(rows.root_font_size)),
        ) {
            let at = match face.symbol.is_some() {
                true => (sx + layout.symbol / 2.0, sy),
                false => (
                    tx + (layout.text.0 + layout.title.as_ref().map_or(0.0, |p| p.width)) / 2.0,
                    ty,
                ),
            };
            self.tab_badge(node.id, badge, at, root, rtl, &layout.title_style, ts);
        }
        if check.is_some() {
            let icon = material_dp(metric::SEGMENTED_BUTTON_ICON) * scale;
            let cx = if rtl { start + cw - icon } else { start };
            let cy = by + (ch - icon) / 2.0;
            let tint = color(&layout.title_style, ink, texts.first());
            let style = layout.title_style.clone();
            self.segment_check((cx, cy, icon, icon), &style, tint, ts);
        }
        if face_clip.is_some() {
            self.backend.pop_clip();
        }
        if focused && !disabled && !look::material() && !super::control::ringless(node) {
            self.field_ring(&shape, accent, ts);
        }
        shape
    }
}

/// A `controlSize`'s scale of the face's starting size.
impl Painter {
    /// A root tab's badge (LLP 1075.003 §9.9, `PressFace.badge`) as the
    /// neutral look draws it, the web's sheet's `tabbar-badge-` rows: a pill
    /// in the system red, its text white, starting its padding past `at`
    /// toward the trailing side. `root`: the root font size its rem rows read.
    #[allow(clippy::too_many_arguments)]
    fn tab_badge(
        &mut self,
        node: exact_kernel::ViewId,
        badge: &exact_kernel::ButtonBadge,
        at: (f32, f32),
        root: f32,
        rtl: bool,
        title: &StyleProps,
        ts: Transform,
    ) {
        let metric = |id| {
            exact_kernel::style::metrics::length_in(
                id,
                exact_kernel::style::metrics::Column::Neutral,
                root,
                root,
            )
            .expect("neutral tab badge metric")
        };
        let (height, pad, fill) = (
            metric(metric::TABBAR_BADGE_HEIGHT),
            metric(metric::TABBAR_BADGE_PADDING),
            rgba(badge.background.resolve(self.dark)),
        );
        let Some(text) = badge.text.as_deref() else {
            let dot = height / 2.0;
            let x = if rtl { at.0 - pad - dot } else { at.0 + pad };
            self.backend
                .fill(&Shape::new((x, at.1, dot, dot), [dot / 2.0; 4]), fill, ts);
            return;
        };
        let mut style = title.clone();
        style.font_size = metric(metric::TABBAR_BADGE_FONT);
        style.font_weight = 400;
        style.white_space = WhiteSpace::Nowrap;
        let p = self
            .text
            .borrow_mut()
            .paragraph(&super::text_spec(&style, text), None);
        let width = (p.width + 2.0 * pad).max(height);
        let x = if rtl { at.0 - pad - width } else { at.0 + pad };
        self.backend.fill(
            &Shape::new((x, at.1, width, height), [height / 2.0; 4]),
            fill,
            ts,
        );
        let color = badge
            .foreground
            .map_or([255; 4], |c| rgba(c.resolve(self.dark)));
        let palette = [crate::text::RunPaint {
            color,
            source: node,
        }];
        let origin = (
            x + (width - p.width) / 2.0,
            at.1 + (height - p.height) / 2.0,
        );
        self.backend
            .text(&mut self.text.borrow_mut(), &p, &palette, origin, ts);
    }
}

#[cfg(test)]
#[path = "button_leading_tests.rs"]
mod leading_tests;
