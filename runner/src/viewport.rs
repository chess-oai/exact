//! Layout viewport facts in CSS pixels (points on Apple), and the host's
//! display and accessibility readings.
//! @ref LLP 1039 D1–D4; LLP 1061 D4; LLP 1069.000 D1; LLP 1078 D2

use exact_plan::{Plan, ResourcesRow, TypeKind, TypesId, Value};

/// Reserved resource source, answered before the app data seam.
pub const SOURCE: &str = "exactViewport";
/// Fields an app may declare, filled by name. `gpuTier` is the page facts'
/// (`crate::Page::gpu_tier`), which the runner answers beside these.
pub const FIELDS: &[&str] = &[
    "width",
    "height",
    "devicePixelRatio",
    "safeAreaTop",
    "safeAreaRight",
    "safeAreaBottom",
    "safeAreaLeft",
    "segments",
    "keyboardHeight",
    "prefersReducedMotion",
    "prefersReducedTransparency",
    "prefersContrast",
    "prefersColorScheme",
    "colorGamut",
    "dynamicRange",
    "displayMode",
    "devicePosture",
    "horizontalViewportSegments",
    "verticalViewportSegments",
    "pointer",
    "hover",
    "anyPointer",
    "anyHover",
    "gpuTier",
    "accessibilityTextSize",
    "screenReader",
    "update",
    "orientationType",
    "orientationAngle",
    "fullscreen",
];

/// The host's layout viewport, before the first settlement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// Width in CSS pixels, including any scrollbar.
    pub width: f64,
    /// Height in CSS pixels, under the host's interactive-widget policy.
    pub height: f64,
    /// Display pixels per logical point; absent until a host reports its scale.
    pub device_pixel_ratio: Option<f64>,
    /// How much of the layout viewport the software keyboard covers, before
    /// the page avoids it, in CSS pixels: `env(keyboard-inset-height)`, 0
    /// with no keyboard (LLP 1039 D9).
    pub keyboard_height: f64,
    /// The host's display and accessibility readings.
    pub preferences: Preferences,
    /// The device's posture and the segments a fold makes of the viewport
    /// (LLP 1078 D2); a host without a fold says `continuous`, 1 × 1.
    pub fold: Fold,
}

/// The Device Posture API's postures: `folded` while the device forms an
/// angle short of flat (a hinge partially open), `continuous` otherwise —
/// flat, closed on one panel, or a device with no fold (LLP 1078 D1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Posture {
    /// `continuous`.
    #[default]
    Continuous,
    /// `folded`.
    Folded,
}

impl Posture {
    /// CSS's keyword.
    pub fn keyword(self) -> &'static str {
        match self {
            Posture::Continuous => "continuous",
            Posture::Folded => "folded",
        }
    }

    /// The posture by CSS keyword.
    pub fn from_keyword(keyword: &str) -> Option<Posture> {
        match keyword {
            "continuous" => Some(Posture::Continuous),
            "folded" => Some(Posture::Folded),
            _ => None,
        }
    }

    /// The hosts' wire form: 0 continuous, anything else folded.
    pub fn from_bits(bits: u32) -> Posture {
        if bits == 0 {
            Posture::Continuous
        } else {
            Posture::Folded
        }
    }
}

/// `device-posture` and the viewport segment counts (Media Queries 5's
/// `horizontal-viewport-segments` and `vertical-viewport-segments`), as
/// `exactViewport()` answers them (LLP 1078 D1, D2). The kernel also
/// supplies their rectangles to `segments` and CSS `env()` lengths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fold {
    /// `devicePosture`.
    pub posture: Posture,
    /// `horizontalViewportSegments`: columns of segments, at least 1.
    pub cols: u32,
    /// `verticalViewportSegments`: rows of segments, at least 1.
    pub rows: u32,
}

impl Default for Fold {
    /// No fold: `continuous`, one segment — the bake's answer and every
    /// flat host's.
    fn default() -> Self {
        Fold::FLAT
    }
}

impl Fold {
    /// `continuous`, 1 × 1.
    pub const FLAT: Fold = Fold {
        posture: Posture::Continuous,
        cols: 1,
        rows: 1,
    };

    /// Refuse a grid with no column or no row.
    pub fn validate(self) -> Result<(), crate::RunnerError> {
        if self.cols >= 1 && self.rows >= 1 {
            Ok(())
        } else {
            Err(crate::RunnerError::InvalidViewport)
        }
    }
}

/// The segments a host without a fold makes for the agent's `prefer
/// segments <cols>x<rows> [gap <points>]` (LLP 1078 D7): the viewport split
/// evenly, the gap centred on each divider, as `[x, y, w, h]` row-major —
/// none for 1 × 1. Refused by name: a zero count, a negative or non-finite
/// gap, a gap wider than the viewport (the dividers leave no room), more
/// segments than the kernel's largest grid holds (it counts each axis in a
/// byte, which its host checks).
pub fn even_segments(
    width: f64,
    height: f64,
    cols: u32,
    rows: u32,
    gap: f64,
) -> Result<Vec<[f64; 4]>, String> {
    if cols == 0 || rows == 0 {
        return Err(format!("segments {cols}x{rows}: each count is at least 1"));
    }
    if !gap.is_finite() || gap < 0.0 {
        return Err(format!("segments: gap {gap} is not a non-negative length"));
    }
    if cols == 1 && rows == 1 {
        return Ok(Vec::new());
    }
    let span = |total: f64, n: u32| -> Result<f64, String> {
        let bands = f64::from(n - 1) * gap;
        if bands >= total {
            return Err(format!(
                "segments {cols}x{rows} gap {gap}: the gap is wider than the viewport ({width} × {height})"
            ));
        }
        Ok((total - bands) / f64::from(n))
    };
    let (w, h) = (span(width, cols)?, span(height, rows)?);
    let most = u64::from(u8::MAX) * u64::from(u8::MAX);
    if u64::from(cols) * u64::from(rows) > most {
        return Err(format!("segments: {cols}x{rows} is past the kernel's grid"));
    }
    let mut out = Vec::with_capacity((cols * rows) as usize);
    for y in 0..rows {
        for x in 0..cols {
            out.push([f64::from(x) * (w + gap), f64::from(y) * (h + gap), w, h]);
        }
    }
    Ok(out)
}

/// The Screen Orientation API's type and clockwise angle (LLP 1133.029 §12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenOrientation {
    kind: u8,
    turns: u8,
}

impl ScreenOrientation {
    /// On a naturally landscape panel, 270 degrees is primary portrait, as on Android.
    pub fn rotated(natural_portrait: bool, quarter_turns: u8) -> Self {
        let turns = quarter_turns % 4;
        Self {
            kind: (turns + u8::from(!natural_portrait)) % 4,
            turns,
        }
    }

    /// Bits 0–1 are the type in clockwise order from primary portrait, 2–3
    /// the clockwise quarter turns. Bit 4 distinguishes a reading from no screen.
    pub fn from_code(code: u32) -> Option<Self> {
        (code & 16 != 0).then_some(Self {
            kind: (code & 3) as u8,
            turns: ((code >> 2) & 3) as u8,
        })
    }

    fn code(self) -> u32 {
        16 | (u32::from(self.turns) << 2) | u32::from(self.kind)
    }

    fn keyword(self) -> &'static str {
        [
            "portrait-primary",
            "landscape-primary",
            "portrait-secondary",
            "landscape-secondary",
        ][usize::from(self.kind)]
    }
}

/// The host's display and accessibility readings, including CSS's
/// user-preference media features (Media Queries 5 §11): `prefers-reduced-motion: reduce`,
/// `prefers-reduced-transparency: reduce`, `prefers-contrast` and
/// `prefers-color-scheme`. The runner has no policy of its own
/// (`rules/DEFERRED.md` §Motion): the app reads these and chooses.
/// @ref LLP 1061 D5; LLP 1069.000 D1
#[derive(Debug, Clone, Copy, Default, Eq)]
pub struct Preferences {
    /// The screen containing the window, when the host has one.
    pub orientation: Option<ScreenOrientation>,
    /// The platform's screen-reader reading, or unknown where it cannot detect one.
    pub screen_reader: ScreenReader,
    /// Android's system font scale is at least 1.3 (LLP 1039 D10).
    pub accessibility_text_size: bool,
    /// The user asked for less motion.
    pub reduced_motion: bool,
    /// The user asked for less transparency (materials, blur).
    pub reduced_transparency: bool,
    /// `prefers-contrast`: `more` and `less` as read; both at once is
    /// `custom`.
    pub contrast: Contrast,
    /// `prefers-color-scheme: dark` — the system's scheme, beneath any
    /// `setScheme` the app chose (LLP 1034 D3 as amended).
    pub dark: bool,
    /// `pointer`: the primary input's pointing accuracy.
    pub pointer: Pointer,
    /// `hover`: whether the primary input can hover.
    pub hover: Hover,
    /// Additional pointing capabilities beyond `pointer` and `hover` (bits 25–27:
    /// `EXTRA_COARSE` | `EXTRA_FINE` | `EXTRA_HOVER`; LLP 1069.000 D1).
    pub extra_input: u8,
    /// `color-gamut`: the widest of `srgb`, `p3`, `rec2020` the display
    /// covers (Media Queries 5 §6.4; LLP 1100 D9).
    pub gamut: Gamut,
    /// `dynamic-range: high` (Media Queries 5 §6.5; LLP 1100 D9).
    /// `video-dynamic-range` is the same on every host Exact has.
    pub high_dynamic_range: bool,
    /// The window's presentation, CSS's `display-mode` media feature.
    pub display_mode: DisplayMode,
    /// Bold Text is on (LLP 1115.000 D12.3): no media feature, the
    /// kernel's, which weights the system font (`Kernel::set_bold_text`).
    pub bold_text: bool,
    /// `update`: how often the output can change once shown.
    pub update: Update,
    /// The session's window, or on the web the document's root element, holds
    /// the full screen `exitFullscreen()` leaves (LLP 1039 D7).
    pub fullscreen: bool,
}

/// A detected screen reader; inability to detect one never means off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScreenReader {
    /// The host cannot detect a screen reader.
    #[default]
    Unknown,
    /// The platform reports no screen reader running.
    Off,
    /// The platform reports a screen reader running.
    On,
}

impl ScreenReader {
    /// The viewport fact's keyword.
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Off => "off",
            Self::On => "on",
        }
    }

    /// The hosts' wire form: 0 unknown, 1 off, 2 on; invalid readings are unknown.
    pub fn from_bits(bits: u32) -> Self {
        match bits {
            1 => Self::Off,
            2 => Self::On,
            _ => Self::Unknown,
        }
    }
}

/// Media Queries 4's `update` values (§6.4): how often the output device
/// can change what it shows. A screen is `fast`; output that cannot change
/// once written, the terminal's print mode, is `none` (LLP 1101.003 D6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Update {
    /// `fast`, and what a host that reports nothing says.
    #[default]
    Fast,
    /// `slow`.
    Slow,
    /// `none`.
    None,
}

impl Update {
    /// CSS's keyword.
    pub fn keyword(self) -> &'static str {
        match self {
            Update::Fast => "fast",
            Update::Slow => "slow",
            Update::None => "none",
        }
    }
}

/// CSS's `display-mode`, including the Window Controls Overlay extension.
/// Native windows default to `standalone`; the web reports its media query.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum DisplayMode {
    /// `standalone`.
    #[default]
    Standalone = 0,
    /// `browser`.
    Browser = 1,
    /// `fullscreen`.
    Fullscreen = 2,
    /// `minimal-ui`.
    MinimalUi = 3,
    /// `window-controls-overlay`.
    WindowControlsOverlay = 4,
    /// `picture-in-picture`.
    PictureInPicture = 5,
    /// `tabbed`.
    Tabbed = 6,
}

impl DisplayMode {
    /// CSS's keyword, in the media fact wire's order (bits 11–13).
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Standalone => "standalone",
            Self::Browser => "browser",
            Self::Fullscreen => "fullscreen",
            Self::MinimalUi => "minimal-ui",
            Self::WindowControlsOverlay => "window-controls-overlay",
            Self::PictureInPicture => "picture-in-picture",
            Self::Tabbed => "tabbed",
        }
    }

    fn from_bits(bits: u32) -> Self {
        match (bits >> 11) & 7 {
            1 => Self::Browser,
            2 => Self::Fullscreen,
            3 => Self::MinimalUi,
            4 => Self::WindowControlsOverlay,
            5 => Self::PictureInPicture,
            6 => Self::Tabbed,
            _ => Self::Standalone,
        }
    }
}

/// CSS's `pointer` values (Media Queries 4 §7.1): a mouse is `fine`, a
/// finger `coarse`, a TV remote's D-pad `none`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Pointer {
    /// `fine`.
    #[default]
    Fine,
    /// `coarse`.
    Coarse,
    /// `none`.
    None,
}

impl Pointer {
    /// CSS's keyword.
    pub fn keyword(self) -> &'static str {
        match self {
            Pointer::Fine => "fine",
            Pointer::Coarse => "coarse",
            Pointer::None => "none",
        }
    }
}

/// CSS's `hover` values (Media Queries 4 §7.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Hover {
    /// `hover`.
    #[default]
    Hover,
    /// `none`.
    None,
}

impl Hover {
    /// CSS's keyword.
    pub fn keyword(self) -> &'static str {
        match self {
            Hover::Hover => "hover",
            Hover::None => "none",
        }
    }
}

/// Media Queries 5's `color-gamut` values.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Gamut {
    /// `srgb`, and what a host that reads nothing says.
    #[default]
    Srgb,
    /// `p3`.
    P3,
    /// `rec2020`.
    Rec2020,
}

impl Gamut {
    /// CSS's keyword.
    pub fn keyword(self) -> &'static str {
        match self {
            Gamut::Srgb => "srgb",
            Gamut::P3 => "p3",
            Gamut::Rec2020 => "rec2020",
        }
    }
}

/// CSS's `prefers-contrast` values (Media Queries 5 §11.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Contrast {
    /// `no-preference`.
    #[default]
    NoPreference,
    /// `more`.
    More,
    /// `less`.
    Less,
    /// `custom`: a specific set of colours the user chose.
    Custom,
}

impl Contrast {
    /// CSS's keyword.
    pub fn keyword(self) -> &'static str {
        match self {
            Contrast::NoPreference => "no-preference",
            Contrast::More => "more",
            Contrast::Less => "less",
            Contrast::Custom => "custom",
        }
    }
}

impl PartialEq for Preferences {
    fn eq(&self, other: &Self) -> bool {
        self.bits() == other.bits()
    }
}

impl Preferences {
    /// Bit 0 of `extra_input` (wire bit 25): another coarse pointer is present.
    pub const EXTRA_COARSE: u8 = 1;
    /// Bit 1 of `extra_input` (wire bit 26): another fine pointer is present.
    pub const EXTRA_FINE: u8 = 2;
    /// Bit 2 of `extra_input` (wire bit 27): another input can hover.
    pub const EXTRA_HOVER: u8 = 4;
    /// Wire bits 25–27: the canonical `extra_input` mask in [`Self::bits`].
    pub(crate) const EXTRA_INPUT_MASK: u32 =
        ((Self::EXTRA_COARSE | Self::EXTRA_FINE | Self::EXTRA_HOVER) as u32) << 25;

    /// No preference stated, a light system: what a host that reads nothing
    /// reports.
    pub const NONE: Preferences = Preferences {
        orientation: None,
        screen_reader: ScreenReader::Unknown,
        accessibility_text_size: false,
        reduced_motion: false,
        reduced_transparency: false,
        contrast: Contrast::NoPreference,
        dark: false,
        pointer: Pointer::Fine,
        hover: Hover::Hover,
        extra_input: 0,
        gamut: Gamut::Srgb,
        high_dynamic_range: false,
        display_mode: DisplayMode::Standalone,
        bold_text: false,
        update: Update::Fast,
        fullscreen: false,
    };

    /// The hosts' wire form: bit 0 reduced motion, bit 1 reduced
    /// transparency, bit 2 contrast `more`, bit 3 contrast `less` (both is
    /// `custom`), bit 4 a dark system scheme, bit 5 pointer `coarse`, bit 6
    /// pointer `none` (over bit 5), bit 7 hover `none`, bits 8–9 the gamut
    /// (0 sRGB, 1 P3, 2 rec2020), bit 10 a high dynamic range, bits 11–13
    /// the [`DisplayMode`] discriminant, bit 14 Bold Text, bits 15–16
    /// `update` (0 `fast`, 1 `slow`, 2 `none`), bits 17–18 screen reader
    /// (0 unknown, 1 off, 2 on), bit 19 Android's large-text range, bits 20–24 the screen orientation,
    /// bits 25–27 additional `any-pointer: coarse`, `any-pointer: fine` and `any-hover: hover`,
    /// bit 28 the window's full screen.
    /// Zero is a mouse's `fine` and `hover` (`["fine"]`, `hover`) on a screen.
    pub fn from_bits(bits: u32) -> Self {
        let mut prefs = Self {
            orientation: ScreenOrientation::from_code(bits >> 20),
            screen_reader: ScreenReader::from_bits((bits >> 17) & 3),
            accessibility_text_size: bits & (1 << 19) != 0,
            reduced_motion: bits & 1 != 0,
            reduced_transparency: bits & 2 != 0,
            contrast: match (bits & 4 != 0, bits & 8 != 0) {
                (false, false) => Contrast::NoPreference,
                (true, false) => Contrast::More,
                (false, true) => Contrast::Less,
                (true, true) => Contrast::Custom,
            },
            dark: bits & 16 != 0,
            pointer: match (bits & 32 != 0, bits & 64 != 0) {
                (false, false) => Pointer::Fine,
                (true, false) => Pointer::Coarse,
                (_, true) => Pointer::None,
            },
            hover: if bits & 128 != 0 {
                Hover::None
            } else {
                Hover::Hover
            },
            extra_input: ((bits >> 25) & 7) as u8,
            gamut: match (bits >> 8) & 3 {
                1 => Gamut::P3,
                2 | 3 => Gamut::Rec2020,
                _ => Gamut::Srgb,
            },
            high_dynamic_range: bits & 1024 != 0,
            display_mode: DisplayMode::from_bits(bits),
            bold_text: bits & (1 << 14) != 0,
            update: match (bits >> 15) & 3 {
                1 => Update::Slow,
                2 | 3 => Update::None,
                _ => Update::Fast,
            },
            fullscreen: bits & (1 << 28) != 0,
        };
        prefs.extra_input &= !prefs.primary_input_mask();
        prefs
    }

    fn primary_input_mask(self) -> u8 {
        let pointer = match self.pointer {
            Pointer::Coarse => Self::EXTRA_COARSE,
            Pointer::Fine => Self::EXTRA_FINE,
            Pointer::None => 0,
        };
        pointer
            | if self.hover == Hover::Hover {
                Self::EXTRA_HOVER
            } else {
                0
            }
    }

    /// Derive `(anyPointer, anyHover)` from the primary pair joined with `extra_input`
    /// (LLP 1069.000 D1). `Viewport::field` is its only caller.
    fn any_input(self) -> (Vec<Value>, Hover) {
        let mask = (self.extra_input & 7) | self.primary_input_mask();
        let mut pointers = Vec::with_capacity(2);
        if mask & Self::EXTRA_COARSE != 0 {
            pointers.push(Value::str("coarse"));
        }
        if mask & Self::EXTRA_FINE != 0 {
            pointers.push(Value::str("fine"));
        }
        let hover = if mask & Self::EXTRA_HOVER != 0 {
            Hover::Hover
        } else {
            Hover::None
        };
        debug_assert!(
            self.pointer == Pointer::None || pointers.contains(&Value::str(self.pointer.keyword()))
        );
        debug_assert!(self.hover != Hover::Hover || hover == Hover::Hover);
        (pointers, hover)
    }

    /// The inverse of [`Preferences::from_bits`].
    pub fn bits(self) -> u32 {
        let contrast = match self.contrast {
            Contrast::NoPreference => 0,
            Contrast::More => 4,
            Contrast::Less => 8,
            Contrast::Custom => 12,
        };
        let extra = self.extra_input & !self.primary_input_mask() & 7;
        debug_assert_eq!(extra & !7, 0);
        debug_assert_eq!(extra & self.primary_input_mask(), 0);
        u32::from(self.reduced_motion)
            | (self.orientation.map_or(0, ScreenOrientation::code) << 20)
            | ((self.screen_reader as u32) << 17)
            | (u32::from(self.accessibility_text_size) << 19)
            | (u32::from(self.reduced_transparency) << 1)
            | contrast
            | (u32::from(self.dark) << 4)
            | match self.pointer {
                Pointer::Fine => 0,
                Pointer::Coarse => 32,
                Pointer::None => 64,
            }
            | (u32::from(self.hover == Hover::None) << 7)
            | (u32::from(extra) << 25)
            | (match self.gamut {
                Gamut::Srgb => 0,
                Gamut::P3 => 1,
                Gamut::Rec2020 => 2,
            } << 8)
            | (u32::from(self.high_dynamic_range) << 10)
            | ((self.display_mode as u32) << 11)
            | (u32::from(self.bold_text) << 14)
            | (match self.update {
                Update::Fast => 0,
                Update::Slow => 1,
                Update::None => 2,
            } << 15)
            | (u32::from(self.fullscreen) << 28)
    }

    /// `"light"` or `"dark"`, CSS's words for the system's scheme.
    pub fn color_scheme(self) -> &'static str {
        if self.dark {
            "dark"
        } else {
            "light"
        }
    }
}

impl Default for Viewport {
    /// The bake's LINT_VIEWPORT: 390 × 844 (LLP 1039 D3), no preference.
    fn default() -> Self {
        Self::sized(390.0, 844.0)
    }
}

impl Viewport {
    /// A size with no stated preference.
    pub fn sized(width: f64, height: f64) -> Self {
        Self {
            width,
            height,
            device_pixel_ratio: None,
            keyboard_height: 0.0,
            preferences: Preferences::default(),
            fold: Fold::default(),
        }
    }

    /// Refuse invalid sizes before changing any runner state.
    pub fn validate(self) -> Result<(), crate::RunnerError> {
        if self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
            && self
                .device_pixel_ratio
                .is_none_or(|s| s.is_finite() && s > 0.0)
            && self.keyboard_height.is_finite()
            && self.keyboard_height >= 0.0
        {
            Ok(())
        } else {
            Err(crate::RunnerError::InvalidViewport)
        }
    }

    fn orientation(self) -> ScreenOrientation {
        self.preferences
            .orientation
            .unwrap_or_else(|| ScreenOrientation::rotated(self.height >= self.width, 0))
    }

    /// Fill a declared field; unknown names are refused.
    pub fn field(self, name: &str) -> Option<Value> {
        match name {
            "width" => Some(Value::Number(self.width)),
            "height" => Some(Value::Number(self.height)),
            "devicePixelRatio" => Some(
                self.device_pixel_ratio
                    .map_or(Value::NONE, |s| Value::some(Value::Number(s))),
            ),
            "orientationType" => Some(Value::str(self.orientation().keyword())),
            "orientationAngle" => Some(Value::Number(f64::from(self.orientation().turns) * 90.0)),
            "keyboardHeight" => Some(Value::Number(self.keyboard_height)),
            "screenReader" => Some(Value::str(self.preferences.screen_reader.keyword())),
            "prefersReducedMotion" => Some(Value::Bool(self.preferences.reduced_motion)),
            "prefersReducedTransparency" => {
                Some(Value::Bool(self.preferences.reduced_transparency))
            }
            "prefersContrast" => Some(Value::str(self.preferences.contrast.keyword())),
            "prefersColorScheme" => Some(Value::str(self.preferences.color_scheme())),
            "colorGamut" => Some(Value::str(self.preferences.gamut.keyword())),
            "dynamicRange" => Some(Value::str(if self.preferences.high_dynamic_range {
                "high"
            } else {
                "standard"
            })),
            "displayMode" => Some(Value::str(self.preferences.display_mode.keyword())),
            "fullscreen" => Some(Value::Bool(self.preferences.fullscreen)),
            "devicePosture" => Some(Value::str(self.fold.posture.keyword())),
            "horizontalViewportSegments" => Some(Value::Number(f64::from(self.fold.cols))),
            "verticalViewportSegments" => Some(Value::Number(f64::from(self.fold.rows))),
            "pointer" => Some(Value::str(self.preferences.pointer.keyword())),
            "hover" => Some(Value::str(self.preferences.hover.keyword())),
            "anyPointer" => Some(Value::list(self.preferences.any_input().0)),
            "anyHover" => Some(Value::str(self.preferences.any_input().1.keyword())),
            "update" => Some(Value::str(self.preferences.update.keyword())),
            _ => None,
        }
    }
}

const SAFE_AREA: [&str; 4] = [
    "safeAreaTop",
    "safeAreaRight",
    "safeAreaBottom",
    "safeAreaLeft",
];

/// Expected type name of an `exactViewport()` field (`FIELDS`), or `None` if unknown.
pub fn field_type(name: &str) -> Option<&'static str> {
    match name {
        _ if SAFE_AREA.contains(&name) => Some("number"),
        "accessibilityTextSize" => Some("bool"),
        "gpuTier" => Some("string"),
        "segments" => Some("segments"),
        _ => Some(match Viewport::default().field(name)? {
            Value::Number(_) => "number",
            Value::Bool(_) => "bool",
            Value::Option(_) => "option<number>",
            Value::List(_) => "string[]",
            _ => "string",
        }),
    }
}

/// Whether `ty` is a record declaring `field`.
pub fn type_has_field(plan: &Plan, ty: TypesId, field: &str) -> bool {
    let t = plan.type_(ty);
    let has = |f| plan.str(plan.field(f).name) == field;
    t.kind == TypeKind::Record && t.fields.iter().any(has)
}

/// Whether `plan` has an `exactViewport()` reader declaring `fullscreen` (LLP 1039 D7).
pub fn plan_reads_fullscreen(plan: &Plan) -> bool {
    plan.resources
        .iter()
        .any(|r| plan.str(r.source) == SOURCE && type_has_field(plan, r.ty, "fullscreen"))
}

/// Closed sets of host answers for `exactViewport()` string and `string[]` fields.
pub fn field_answers(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "orientationType" => &[
            "portrait-primary",
            "landscape-primary",
            "portrait-secondary",
            "landscape-secondary",
        ],
        "screenReader" => &["unknown", "off", "on"],
        "prefersContrast" => &["no-preference", "more", "less", "custom"],
        "prefersColorScheme" => &["light", "dark"],
        "colorGamut" => &["srgb", "p3", "rec2020"],
        "dynamicRange" => &["standard", "high"],
        "displayMode" => &[
            "standalone",
            "browser",
            "fullscreen",
            "minimal-ui",
            "window-controls-overlay",
            "picture-in-picture",
            "tabbed",
        ],
        "devicePosture" => &["continuous", "folded"],
        "pointer" => &["fine", "coarse", "none"],
        "hover" | "anyHover" => &["hover", "none"],
        "anyPointer" => &["coarse", "fine"],
        "update" => &["fast", "slow", "none"],
        "gpuTier" => &["high", "mid", "low"],
        _ => return None,
    })
}

/// Validate an `exactViewport()` resource's arguments, field types, and enum
/// coverage against every keyword a host can answer before boot, including
/// gated (`when`) readers.
pub fn validate_resource(plan: &Plan, row: &ResourcesRow) -> Result<(), crate::RunnerError> {
    use crate::{DataError, RunnerError};
    let resource = plan.str(row.name).to_string();
    let sample = Viewport {
        device_pixel_ratio: Some(1.0),
        ..Viewport::default()
    };
    let answer = match Geometry::default().answer(
        plan,
        row,
        sample,
        crate::Page::default().gpu_tier(),
        false,
    ) {
        Ok(v) => v,
        Err(DataError::Unavailable(why)) => return Err(RunnerError::Shape { resource, why }),
        Err(error) => return Err(RunnerError::Data { resource, error }),
    };
    crate::conform::check_enum_answers(plan, &resource, SOURCE, row.ty, |name| {
        field_answers(name).map(|answers| (name == "anyPointer", answers))
    })?;
    if answer.conforms(plan, row.ty) {
        Ok(())
    } else {
        Err(RunnerError::Shape {
            resource,
            why: crate::conform::mismatch(plan, &answer, row.ty),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        even_segments, Contrast, Fold, Pointer, Posture, Preferences, Value, Viewport, FIELDS,
    };

    #[test]
    fn even_segments_split_the_viewport_with_the_gap_centred() {
        assert!(even_segments(951.0, 669.0, 1, 1, 40.0).unwrap().is_empty());
        assert_eq!(
            even_segments(951.0, 669.0, 2, 1, 40.0).unwrap(),
            vec![[0.0, 0.0, 455.5, 669.0], [495.5, 0.0, 455.5, 669.0]]
        );
        assert_eq!(
            even_segments(100.0, 100.0, 2, 2, 0.0).unwrap(),
            vec![
                [0.0, 0.0, 50.0, 50.0],
                [50.0, 0.0, 50.0, 50.0],
                [0.0, 50.0, 50.0, 50.0],
                [50.0, 50.0, 50.0, 50.0]
            ]
        );
        assert!(even_segments(100.0, 100.0, 0, 1, 0.0).is_err());
        assert!(even_segments(100.0, 100.0, 1, 0, 0.0).is_err());
        assert!(even_segments(100.0, 100.0, 2, 1, 100.0).is_err());
        assert!(even_segments(100.0, 100.0, 2, 1, -1.0).is_err());
        assert!(even_segments(300.0, 300.0, 100_000, 100_000, 0.0).is_err());
        assert!(even_segments(300.0, 300.0, 256, 256, 0.0).is_err());
        assert_eq!(
            even_segments(300.0, 300.0, 255, 255, 0.0).unwrap().len(),
            65025
        );
        assert!(even_segments(100.0, 100.0, 2, 1, f64::NAN).is_err());
    }

    /// LLP 1078 D2: the three fold fields fill by name; the bake answers
    /// `continuous`, 1, 1.
    #[test]
    fn fold_fields_fill_by_name_and_default_flat() {
        use exact_plan::Value;
        let v = Viewport::default();
        assert_eq!(v.fold, Fold::FLAT);
        assert_eq!(v.field("devicePosture"), Some(Value::str("continuous")));
        assert_eq!(
            v.field("horizontalViewportSegments"),
            Some(Value::Number(1.0))
        );
        assert_eq!(
            v.field("verticalViewportSegments"),
            Some(Value::Number(1.0))
        );
        let folded = Viewport {
            fold: Fold {
                posture: Posture::Folded,
                cols: 2,
                rows: 1,
            },
            ..v
        };
        assert_eq!(folded.field("devicePosture"), Some(Value::str("folded")));
        assert_eq!(
            folded.field("horizontalViewportSegments"),
            Some(Value::Number(2.0))
        );
        for name in [
            "devicePosture",
            "horizontalViewportSegments",
            "verticalViewportSegments",
        ] {
            assert!(FIELDS.contains(&name));
        }
        assert_eq!(Posture::from_keyword("folded"), Some(Posture::Folded));
        assert_eq!(Posture::from_keyword("open"), None);
        assert_eq!(Posture::from_bits(0), Posture::Continuous);
        assert_eq!(Posture::from_bits(1).keyword(), "folded");
        assert!(Fold {
            cols: 0,
            ..Fold::FLAT
        }
        .validate()
        .is_err());
        assert!(Fold {
            rows: 0,
            ..Fold::FLAT
        }
        .validate()
        .is_err());
    }

    #[test]
    fn screen_orientation_uses_the_panel_and_falls_back_to_the_viewport() {
        let types = [
            "portrait-primary",
            "landscape-primary",
            "portrait-secondary",
            "landscape-secondary",
        ];
        for portrait in [false, true] {
            let mut viewport = if portrait {
                Viewport::sized(80., 48.)
            } else {
                Viewport::sized(48., 80.)
            };
            assert_eq!(
                viewport.field("orientationType"),
                Some(Value::str(types[usize::from(portrait)]))
            );
            assert_eq!(viewport.field("orientationAngle"), Some(Value::Number(0.)));
            for turns in 0..4 {
                let screen = super::ScreenOrientation::rotated(portrait, turns);
                viewport.preferences.orientation = Some(screen);
                assert_eq!(
                    Preferences::from_bits(viewport.preferences.bits()).orientation,
                    Some(screen)
                );
                assert_eq!(
                    viewport.field("orientationType"),
                    Some(Value::str(
                        types[(usize::from(turns) + usize::from(!portrait)) % 4]
                    ))
                );
                assert_eq!(
                    viewport.field("orientationAngle"),
                    Some(Value::Number(f64::from(turns) * 90.))
                );
            }
        }
    }

    #[test]
    fn display_mode_is_a_viewport_fact_with_a_native_default() {
        assert_eq!(
            Viewport::default().field("displayMode"),
            Some(Value::str("standalone"))
        );
        assert!(FIELDS.contains(&"displayMode"));
        for (code, name) in [
            (0, "standalone"),
            (1, "browser"),
            (2, "fullscreen"),
            (3, "minimal-ui"),
            (4, "window-controls-overlay"),
            (5, "picture-in-picture"),
            (6, "tabbed"),
        ] {
            let preferences = Preferences::from_bits(code << 11);
            let viewport = Viewport {
                preferences,
                ..Viewport::default()
            };
            assert_eq!(viewport.field("displayMode"), Some(Value::str(name)));
            assert_eq!(preferences.bits(), code << 11);
        }
    }

    #[test]
    fn fullscreen_uses_bit_28_and_defaults_false() {
        assert!(FIELDS.contains(&"fullscreen"));
        assert_eq!(
            Viewport::default().field("fullscreen"),
            Some(Value::Bool(false))
        );
        assert!(!Preferences::default().fullscreen);
        assert_eq!(Preferences::NONE.bits() & (1 << 28), 0);
        let full = Preferences::from_bits(1 << 28);
        assert!(full.fullscreen);
        assert_eq!(full.bits(), 1 << 28);
        assert_eq!(
            Viewport {
                preferences: full,
                ..Viewport::default()
            }
            .field("fullscreen"),
            Some(Value::Bool(true))
        );
        // Bit 28 stays independent of displayMode and every lower preference bit.
        let combined = Preferences {
            fullscreen: true,
            display_mode: super::DisplayMode::Browser,
            reduced_motion: true,
            dark: true,
            extra_input: Preferences::EXTRA_COARSE,
            ..Preferences::NONE
        };
        assert_eq!(Preferences::from_bits(combined.bits()), combined);
        assert!(!Preferences::from_bits(2 << 11).fullscreen);
        assert!(!Preferences::from_bits(1 << 25).fullscreen);
    }

    #[test]
    fn validate_resource_uses_default_gpu_tier_for_enum_shapes() {
        use exact_plan::builder::PlanBuilder;
        let mut b = PlanBuilder::new(0, 1);
        let tier = b.string_enum(&["low".into(), "mid".into(), "high".into()]);
        let vp = b.record("Viewport", &[("gpuTier", tier)]);
        b.resource("viewport", super::SOURCE, &[], vp, None);
        let plan = b.finish().unwrap();
        super::validate_resource(&plan, &plan.resources[0]).unwrap();
    }

    #[test]
    fn every_string_viewport_field_lists_all_host_answers_and_refuses_narrow_enums() {
        use exact_plan::builder::PlanBuilder;
        for &field in FIELDS {
            let ty = super::field_type(field).unwrap();
            let answers = super::field_answers(field);
            if matches!(ty, "string" | "string[]") {
                let answers = answers.unwrap_or_else(|| {
                    panic!("exactViewport.{field} ({ty}) must list its host answers")
                });
                assert!(!answers.is_empty(), "{field}");
                // Full enum passes.
                let mut full = PlanBuilder::new(0, 1);
                let members: Vec<String> = answers.iter().map(|s| (*s).into()).collect();
                let ety = full.string_enum(&members);
                let fty = if ty == "string[]" {
                    full.list(ety)
                } else {
                    ety
                };
                let vp = full.record("Viewport", &[(field, fty)]);
                full.resource("viewport", super::SOURCE, &[], vp, None);
                let plan = full.finish().unwrap();
                super::validate_resource(&plan, &plan.resources[0]).unwrap();

                // Omitting any single host answer is refused, even when the
                // default answer stays present (such as `pointer: enum<"fine">`).
                for (drop_idx, &omitted) in answers.iter().enumerate() {
                    let narrowed: Vec<String> = answers
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != drop_idx)
                        .map(|(_, s)| (*s).into())
                        .collect();
                    let mut bad = PlanBuilder::new(0, 1);
                    let ety = bad.string_enum(&narrowed);
                    let fty = if ty == "string[]" { bad.list(ety) } else { ety };
                    let vp = bad.record("Viewport", &[(field, fty)]);
                    bad.resource("viewport", super::SOURCE, &[], vp, None);
                    let plan = bad.finish().unwrap();
                    match super::validate_resource(&plan, &plan.resources[0]) {
                        Err(crate::RunnerError::Shape { resource, why }) => {
                            assert_eq!(resource, "viewport");
                            assert!(
                                why.contains(&format!("Viewport.{field}"))
                                    && why.contains(&format!("{omitted:?}")),
                                "{field} omitting {omitted:?}: {why}"
                            );
                        }
                        other => panic!(
                            "{field} omitting {omitted:?}: expected Shape refusal, got {other:?}"
                        ),
                    }
                }
            } else {
                assert!(
                    answers.is_none(),
                    "non-string exactViewport.{field} ({ty}) should not declare string answers"
                );
            }
        }
    }

    #[test]
    fn bits_round_trip() {
        assert_eq!(Preferences::from_bits(0), Preferences::NONE);
        for bits in 0..32 {
            assert_eq!(Preferences::from_bits(bits).bits(), bits);
        }
        assert_eq!(Preferences::from_bits(4).contrast, Contrast::More);
        assert_eq!(Preferences::from_bits(8).contrast.keyword(), "less");
        assert_eq!(Preferences::from_bits(12).contrast.keyword(), "custom");
        assert_eq!(Preferences::from_bits(16).color_scheme(), "dark");
        for (code, name) in [(0, "unknown"), (1, "off"), (2, "on"), (3, "unknown")] {
            let preferences = Preferences::from_bits((code << 17) | (1 << 19) | 31);
            assert_eq!(preferences.screen_reader.keyword(), name);
            assert!(preferences.accessibility_text_size);
            assert_eq!(
                preferences.bits(),
                ((if code == 3 { 0 } else { code }) << 17) | (1 << 19) | 31
            );
        }
        // LLP 1100 D9: the display's gamut and range.
        for bits in [0, 256, 512, 1024, 256 | 1024] {
            assert_eq!(Preferences::from_bits(bits).bits(), bits);
        }
        // LLP 1101.003 D6: `update`, unset `fast`.
        for (bits, name) in [(0, "fast"), (1 << 15, "slow"), (2 << 15, "none")] {
            assert_eq!(Preferences::from_bits(bits).bits(), bits);
            let viewport = Viewport {
                preferences: Preferences::from_bits(bits),
                ..Viewport::default()
            };
            assert_eq!(viewport.field("update"), Some(Value::str(name)));
        }
        // LLP 1115.000 D12.3: Bold Text.
        assert!(Preferences::from_bits(1 << 14).bold_text);
        assert_eq!(Preferences::from_bits(1 << 14 | 16).bits(), 1 << 14 | 16);
        let v = |bits| Viewport {
            preferences: Preferences::from_bits(bits),
            ..Viewport::default()
        };
        assert_eq!(
            v(0).field("colorGamut"),
            Some(exact_plan::Value::str("srgb"))
        );
        assert_eq!(
            v(256).field("colorGamut"),
            Some(exact_plan::Value::str("p3"))
        );
        assert_eq!(
            v(768).field("colorGamut"),
            Some(exact_plan::Value::str("rec2020")),
            "a rec2020 panel covers p3 too"
        );
        assert_eq!(
            v(0).field("dynamicRange"),
            Some(exact_plan::Value::str("standard"))
        );
        assert_eq!(
            v(1024).field("dynamicRange"),
            Some(exact_plan::Value::str("high"))
        );
    }

    #[test]
    fn pointer_and_hover_bits_fill_their_fields() {
        let field = |bits: u32, name: &str| {
            Viewport {
                preferences: Preferences::from_bits(bits),
                ..Viewport::default()
            }
            .field(name)
        };
        assert_eq!(field(0, "pointer"), Some(Value::str("fine")));
        assert_eq!(field(0, "hover"), Some(Value::str("hover")));
        assert_eq!(field(32 | 128, "pointer"), Some(Value::str("coarse")));
        assert_eq!(field(64 | 128, "pointer"), Some(Value::str("none")));
        assert_eq!(field(64 | 128, "hover"), Some(Value::str("none")));
        assert_eq!(
            Preferences::from_bits(96).pointer,
            Pointer::None,
            "none wins over coarse"
        );
        for bits in [32, 64, 128, 32 | 128, 64 | 128 | 16] {
            assert_eq!(Preferences::from_bits(bits).bits(), bits);
        }
    }

    #[test]
    fn any_pointer_and_any_hover_table_and_canonical_equality() {
        use super::Hover;
        assert!(FIELDS.contains(&"anyPointer") && FIELDS.contains(&"anyHover"));
        let zero = Viewport {
            preferences: Preferences::from_bits(0),
            ..Viewport::default()
        };
        assert_eq!(
            zero.field("anyPointer"),
            Some(Value::list(vec![Value::str("fine")]))
        );
        assert_eq!(zero.field("anyHover"), Some(Value::str("hover")));

        let mut cases = Vec::new();
        for (p_bits, primary) in [
            (0u32, Pointer::Fine),
            (32, Pointer::Coarse),
            (64, Pointer::None),
        ] {
            for (h_bits, hover) in [(0u32, Hover::Hover), (128, Hover::None)] {
                for extra in 0u32..8 {
                    let raw = p_bits | h_bits | (extra << 25);
                    let from_raw = Preferences::from_bits(raw);
                    let literal = Preferences {
                        pointer: primary,
                        hover,
                        extra_input: extra as u8,
                        ..Preferences::NONE
                    };
                    assert_eq!(from_raw.pointer, primary);
                    assert_eq!(from_raw.hover, hover);
                    assert_eq!(from_raw, literal, "raw={raw:#x}");
                    assert_eq!(from_raw.bits(), literal.bits(), "raw={raw:#x}");
                    assert_eq!(Preferences::from_bits(from_raw.bits()), from_raw);
                    let expect_coarse = primary == Pointer::Coarse || (extra & 1 != 0);
                    let expect_fine = primary == Pointer::Fine || (extra & 2 != 0);
                    let expect_hover = hover == Hover::Hover || (extra & 4 != 0);
                    let mut list = Vec::new();
                    if expect_coarse {
                        list.push(Value::str("coarse"));
                    }
                    if expect_fine {
                        list.push(Value::str("fine"));
                    }
                    let expected_hover = if expect_hover { "hover" } else { "none" };
                    for prefs in [from_raw, literal] {
                        let v = Viewport {
                            preferences: prefs,
                            ..Viewport::default()
                        };
                        assert_eq!(v.field("anyPointer"), Some(Value::list(list.clone())));
                        assert_eq!(v.field("anyHover"), Some(Value::str(expected_hover)));
                    }
                    cases.push((from_raw, literal, (primary, hover, list, expected_hover)));
                }
            }
        }
        assert_eq!(cases.len(), 48);
        for (a_raw, a_lit, a_ans) in &cases {
            for (b_raw, b_lit, b_ans) in &cases {
                if a_ans == b_ans {
                    assert_eq!(a_raw, b_raw);
                    assert_eq!(a_lit, b_lit);
                    assert_eq!(a_raw.bits(), b_raw.bits());
                    assert_eq!(a_lit.bits(), b_lit.bits());
                } else {
                    assert_ne!(a_raw, b_raw);
                    assert_ne!(a_raw.bits(), b_raw.bits());
                }
            }
        }
    }
}

/// The kernel environment last published to viewport readers.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Geometry {
    pub insets: [f32; 4],
    pub segments: Vec<exact_kernel::Rect>,
    pub cols: u8,
    pub rows: u8,
}

impl Geometry {
    pub fn of(kernel: &exact_kernel::Kernel) -> Self {
        let env = kernel.env();
        Self {
            insets: [env.top, env.right, env.bottom, env.left],
            segments: env.segments,
            cols: env.cols,
            rows: env.rows,
        }
    }

    pub fn restore(&self, kernel: &mut exact_kernel::Kernel) {
        let [top, right, bottom, left] = self.insets;
        let env = kernel.env().with_insets(top, right, bottom, left);
        let _ = kernel.set_env(env);
        let _ = kernel.set_segments(self.cols, self.rows, self.segments.clone());
    }

    pub fn field(
        &self,
        plan: &exact_plan::Plan,
        ty: exact_plan::TypesId,
        name: &str,
        viewport: Viewport,
    ) -> Result<Option<Value>, crate::DataError> {
        if let Some(i) = SAFE_AREA.iter().position(|n| *n == name) {
            return Ok(Some(Value::Number(self.insets[i] as f64)));
        }
        if name != "segments" {
            return Ok(None);
        }
        let list = plan.type_(ty);
        let record = list
            .elem
            .map(|t| plan.type_(t))
            .filter(|t| {
                list.kind == exact_plan::TypeKind::List && t.kind == exact_plan::TypeKind::Record
            })
            .ok_or_else(|| {
                crate::DataError::Unavailable(
                    "exactViewport.segments needs a list of rectangle records".into(),
                )
            })?;
        let fields = record
            .fields
            .iter()
            .map(|f| {
                let field = plan.field(f);
                let name = plan.str(field.name);
                ["x", "y", "width", "height"]
                    .iter()
                    .position(|n| *n == name)
                    .filter(|_| plan.type_(field.ty).kind == exact_plan::TypeKind::Number)
                    .ok_or_else(|| {
                        crate::DataError::Unavailable(format!(
                            "exactViewport.segments has no numeric field `{name}`"
                        ))
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let rect = |[x, y, w, h]: [f64; 4]| {
            let values = [x, y, w, h];
            Value::record(fields.iter().map(|i| Value::Number(values[*i])).collect())
        };
        let values = if viewport.fold.cols == 1 && viewport.fold.rows == 1 {
            vec![rect([0.0, 0.0, viewport.width, viewport.height])]
        } else {
            self.segments
                .iter()
                .map(|r| rect([r.x as f64, r.y as f64, r.width as f64, r.height as f64]))
                .collect()
        };
        Ok(Some(Value::list(values)))
    }

    pub(crate) fn answer(
        &self,
        plan: &Plan,
        row: &ResourcesRow,
        viewport: Viewport,
        gpu_tier: &str,
        a11y: bool,
    ) -> Result<Value, crate::DataError> {
        use crate::DataError::{BadArguments, Unavailable};
        if row.args.len > 0 {
            return Err(BadArguments(format!("{SOURCE} takes no arguments")));
        }
        let ty = plan.type_(row.ty);
        if ty.kind != TypeKind::Record {
            return Err(Unavailable(format!(
                "{SOURCE} answers a record; this one is declared `{}`",
                plan.str(ty.name)
            )));
        }
        ty.fields
            .iter()
            .map(|f| {
                let (name, fty) = (plan.str(plan.field(f).name), plan.field(f).ty);
                let val = match name {
                    "gpuTier" => Some(Value::str(gpu_tier)),
                    "accessibilityTextSize" => Some(Value::Bool(a11y)),
                    _ => self
                        .field(plan, fty, name, viewport)?
                        .or_else(|| viewport.field(name)),
                };
                val.ok_or_else(|| Unavailable(format!("{SOURCE} has no field `{name}`")))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Value::record)
    }
}
