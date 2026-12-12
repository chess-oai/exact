//! UIKit control fonts, chrome and the environment seam. @ref LLP 1104 D4–D5.
use exact_kernel::{
    ControlFont, ControlTextStyles, FieldChrome, FieldChromeRequest, FieldKind, FontStyle,
};
use exact_plan::HOST_FONT_STACK;
use std::ffi::c_void;

/// A platform control font, the host's answer to [`ControlTextFn`].
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CControlFont {
    /// Borrowed UTF-8 family name, valid until the next callback.
    pub family: *const u8,
    /// Byte length of `family`.
    pub family_len: usize,
    /// Logical points.
    pub size: f32,
    /// CSS font weight.
    pub weight: u16,
    /// Nonzero for italic.
    pub italic: u8,
}
/// Ask the host for a control font before layout. The third argument is the
/// font id kernel text carries for the control font. The host binds it to its
/// kind 0 font.
pub type ControlTextFn = extern "C" fn(*mut c_void, u8, u16) -> CControlFont;

/// The kernel's resolved field chrome request.
#[repr(C)]
pub struct CFieldChromeRequest {
    /// 0 field, 1 secure, 2 search, 3 textarea; plus 4 for a field in a
    /// grouped list's row, which iOS draws borderless in its cell
    /// (LLP 1116.005 D2). AppKit's field is the same anywhere.
    pub kind: u8,
    /// 0 mini, 1 small, 2 medium, 3 large (`2` for textarea).
    pub control_size: u8,
    /// Host font registry id.
    pub family_id: u16,
    /// Logical font size.
    pub size: f32,
    /// CSS weight.
    pub weight: u16,
    /// Nonzero for italic.
    pub italic: u8,
}
/// Chrome outside the content box and authored padding, in points.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CFieldChrome {
    /// Top inset.
    pub top: f32,
    /// Right inset.
    pub right: f32,
    /// Bottom inset.
    pub bottom: f32,
    /// Left inset.
    pub left: f32,
    /// Single-line minimum outer height.
    pub minimum_height: f32,
    /// Nonzero if the answer requires another layout before presentation.
    pub provisional: u8,
}
/// Answer from the cache; a miss is measured on main before it returns. A
/// provisional answer is laid out again before the batch is presented.
pub type FieldChromeFn = extern "C" fn(*mut c_void, *const CFieldChromeRequest) -> CFieldChrome;

fn control_font(f: CControlFont) -> ControlFont {
    ControlFont {
        family: crate::app_module::text(f.family, f.family_len),
        family_id: HOST_FONT_STACK,
        size: f.size,
        weight: f.weight,
        style: if f.italic == 0 {
            FontStyle::Normal
        } else {
            FontStyle::Italic
        },
    }
}

pub(crate) struct ControlFonts {
    pub styles: ControlTextStyles,
    pub button_fonts: Option<exact_kernel::ButtonFonts>,
    pub field_fonts: Option<exact_kernel::ButtonFonts>,
    pub bar_item_font: Option<ControlFont>,
}

pub(crate) fn text_styles(f: ControlTextFn, ctx: *mut c_void) -> ControlTextStyles {
    let font = control_font(f(ctx, 0, HOST_FONT_STACK));
    ControlTextStyles {
        field: font.clone(),
        textarea: font.clone(),
        button: font,
    }
}
/// A plain bar item title's font (kind 5), which a readout the bar hosts takes
/// for what it leaves unsaid (LLP 1141.004 D3); `None` where the host has none.
pub(crate) fn bar_item_font(f: ControlTextFn, ctx: *mut c_void) -> Option<ControlFont> {
    let f = f(ctx, 5, HOST_FONT_STACK);
    (f.size.is_finite() && f.size > 0.0).then(|| control_font(f))
}
pub(crate) fn button_fonts(f: ControlTextFn, ctx: *mut c_void) -> exact_kernel::ButtonFonts {
    let font = |kind| Some(control_font(f(ctx, kind, HOST_FONT_STACK)));
    exact_kernel::ButtonFonts {
        mini: font(1),
        small: font(2),
        medium: font(3),
        large: font(4),
    }
}
/// Per-size single-line field fonts (kinds 6–9: mini, small, medium, large);
/// `None` where the host returns size 0 (iOS keeps Dynamic Type `.body`).
pub(crate) fn field_fonts(f: ControlTextFn, ctx: *mut c_void) -> Option<exact_kernel::ButtonFonts> {
    let font = |kind| {
        let cf = f(ctx, kind, HOST_FONT_STACK);
        (cf.size.is_finite() && cf.size > 0.0).then(|| control_font(cf))
    };
    let fonts = exact_kernel::ButtonFonts {
        mini: font(6),
        small: font(7),
        medium: font(8),
        large: font(9),
    };
    (fonts.mini.is_some()
        || fonts.small.is_some()
        || fonts.medium.is_some()
        || fonts.large.is_some())
    .then_some(fonts)
}
pub(crate) fn chrome(f: FieldChromeFn, ctx: *mut c_void, r: &FieldChromeRequest) -> FieldChrome {
    let r = CFieldChromeRequest {
        kind: match r.kind {
            FieldKind::Field => 0,
            FieldKind::SecureField => 1,
            FieldKind::SearchField => 2,
            FieldKind::Textarea => 3,
        } | if r.cell { 4 } else { 0 },
        control_size: match r.control_size {
            exact_kernel::ControlSize::Mini => 0,
            exact_kernel::ControlSize::Small => 1,
            exact_kernel::ControlSize::Medium => 2,
            exact_kernel::ControlSize::Large => 3,
        },
        family_id: r.font.family_id,
        size: r.font.size,
        weight: r.font.weight,
        italic: u8::from(r.font.style != FontStyle::Normal),
    };
    let c = f(ctx, &r);
    FieldChrome {
        top: c.top,
        right: c.right,
        bottom: c.bottom,
        left: c.left,
        minimum_height: c.minimum_height,
        provisional: c.provisional != 0,
    }
}

/// Borrowed face/row JSON, identical to `exact_press_face`, and a border-box width offer.
#[repr(C)]
pub struct CButtonMeasureRequest {
    /// UTF-8 face and authored rows, alive for this call.
    pub face: *const u8,
    /// Byte length of face.
    pub face_len: usize,
    /// 0 definite, 1 min-content, 2 max-content.
    pub width_kind: u8,
    /// Logical border-box width when definite.
    pub width: f32,
}
/// UIKit's real fitting border box.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CButtonMeasure {
    /// Fitting width.
    pub width: f32,
    /// Height at the offered width.
    pub height: f32,
    /// Nonzero on a cache miss, requiring silent relayout.
    pub provisional: u8,
}
/// One segment of a segmented control to measure (`SegmentedMeasureFn`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CSegment {
    /// 0 words, 1 a native button's symbol, 2 a picture (on iOS and tvOS).
    pub kind: u8,
    /// The words, or the symbol's SF Symbol name: UTF-8, not NUL-terminated,
    /// borrowed for the call.
    pub text: *const u8,
    /// `text`'s length in bytes.
    pub text_len: usize,
}

/// A segmented control to measure, borrowed for the call.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CSegmentedRequest {
    /// Its segments, in order.
    pub segments: *const CSegment,
    /// How many.
    pub count: usize,
    /// Its `-exact-control-size`: 0 mini, 1 small, 2 medium, 3 large.
    pub control_size: u8,
}

/// The segmented control's size its host draws for a request, its narrowest
/// width then its height in `out`: 1 when it says, 0 when it cannot. Called
/// on the runtime's thread with the text engine context.
pub type SegmentedMeasureFn =
    extern "C" fn(*mut c_void, *const CSegmentedRequest, out: *mut f32) -> u8;

pub(crate) fn segmented_size(
    f: SegmentedMeasureFn,
    ctx: *mut c_void,
    r: &exact_kernel::SegmentedRequest,
) -> Option<(f32, f32)> {
    let segments: Vec<CSegment> = (r.segments.iter())
        .map(|segment| {
            let (kind, text) = match segment {
                exact_kernel::SegmentFace::Title(words) => (0, words.as_str()),
                exact_kernel::SegmentFace::Symbol(role) => (1, role.as_str()),
                exact_kernel::SegmentFace::Picture => (2, ""),
            };
            CSegment {
                kind,
                text: text.as_ptr(),
                text_len: text.len(),
            }
        })
        .collect();
    let request = CSegmentedRequest {
        segments: segments.as_ptr(),
        count: segments.len(),
        control_size: r.control_size as u8,
    };
    let mut out = [0f32; 2];
    (f(ctx, &request, out.as_mut_ptr()) == 1).then_some((out[0], out[1]))
}

/// Optional native button measure callback, with the text engine context.
pub type ButtonMeasureFn =
    extern "C" fn(*mut c_void, *const CButtonMeasureRequest) -> CButtonMeasure;

pub(crate) fn button_measure(
    f: ButtonMeasureFn,
    ctx: *mut c_void,
    r: &exact_kernel::ButtonMeasureRequest,
) -> exact_kernel::ButtonMeasure {
    // The `aria-label` and a tab's badge measure nothing. The label is often
    // a row's own words: with it, the host's cache, keyed by these bytes,
    // missed for every row's button and measured a configured `UIButton` on
    // main again.
    let face = exact_kernel::PressFace {
        spoken_title: None,
        label: None,
        badge: None,
        item_badge: None,
        ..r.face.clone()
    };
    let face = crate::button::face_json(Some(&face), Some(&r.style), r.button_style.as_deref());
    let (width_kind, width) = match r.width {
        exact_kernel::AxisOffer::Definite(w) => (0, w),
        exact_kernel::AxisOffer::MinContent => (1, 0.0),
        exact_kernel::AxisOffer::MaxContent => (2, 0.0),
    };
    let request = CButtonMeasureRequest {
        face: face.as_ptr(),
        face_len: face.len(),
        width_kind,
        width,
    };
    let answer = f(ctx, &request);
    exact_kernel::ButtonMeasure {
        width: answer.width,
        height: answer.height,
        provisional: answer.provisional != 0,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn c_header_abi_version_tracks_field_chrome_control_size() {
        let header = include_str!("../include/exact.h");
        let version: u32 = header
            .lines()
            .find_map(|line| line.trim().strip_prefix("#define EXACT_ABI_VERSION"))
            .and_then(|rest| rest.trim().parse().ok())
            .expect("exact.h declares EXACT_ABI_VERSION");
        assert!(
            header.contains("uint8_t control_size;"),
            "exact.h must declare ExactFieldChromeRequest.control_size"
        );
        assert!(
            version >= 27,
            "EXACT_ABI_VERSION must be at least 27 for ExactFieldChromeRequest.control_size, got {version}"
        );
    }
}
