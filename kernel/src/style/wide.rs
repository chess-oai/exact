//! Colours in their own spaces (LLP 1100 D2), alone or as a half of
//! `light-dark()`, interned as `ColorValue::Wide(id)`.

use super::{Color, ColorValue};
use exact_color::{Space, Wide};
use std::sync::Arc;

/// One colour, or a `light-dark()` pair with at least one wide half.
#[derive(Debug, Clone, PartialEq)]
pub struct WideValue {
    /// The colour, or the light half.
    pub light: Wide,
    /// The dark half of a `light-dark()` pair.
    pub dark: Option<Wide>,
    /// CSS's serialisation.
    pub text: Box<str>,
    /// Whether each authored half uses modern syntax (CSS interpolation).
    pub modern: [bool; 2],
}

impl WideValue {
    /// The half an appearance uses.
    pub fn half(&self, dark: bool) -> Wide {
        match (dark, self.dark) {
            (true, Some(d)) => d,
            _ => self.light,
        }
    }

    /// The 8-bit sRGB clip.
    pub fn fallback(&self) -> ColorValue {
        let clip = |w: Wide| {
            let c = w.srgb8();
            Color::rgba(c.r, c.g, c.b, (c.a * 255.0).round() as u8)
        };
        match self.dark {
            Some(d) => ColorValue::LightDark(clip(self.light), clip(d)),
            None => ColorValue::Fixed(clip(self.light)),
        }
    }
}

/// What this host can show, when not every colour (LLP 1100 D1): others
/// are refused as invalid.
static AVAILABLE: std::sync::OnceLock<fn(&Wide) -> bool> = std::sync::OnceLock::new();

/// Set once at boot by a host that shows only some colours.
pub fn set_available(shows: fn(&Wide) -> bool) {
    let _ = AVAILABLE.set(shows);
}

/// Whether this host shows only some colours; then it shows no profile's
/// colour either (LLP 1100 D10).
pub fn limited() -> bool {
    AVAILABLE.get().is_some()
}

/// Bounds colours a data source writes at run time.
const WIDE_CAP: usize = 4096;

/// An interned wide colour by id; `None` for an id whose slot was swept
/// and reused (a stale id).
pub fn wide(id: u16) -> Option<Arc<WideValue>> {
    let found = table().ok()?.get(id);
    if found.is_none() {
        stale(id);
    }
    found
}

/// Where a reader finds a wide colour by id: the table ([`wide`]), or
/// values captured with what holds the ids ([`Values::get`]).
pub type Lookup<'a> = &'a dyn Fn(u16) -> Option<Arc<WideValue>>;

/// The wide colours some ids named when captured, by value: what a host
/// keeps beside paint it retains with ids in it (a gradient, whose ramp
/// needs each stop's exact colour), so it holds no slot (LLP 1121 stage 4).
/// After a sweep the ids mean nothing to the table; the paint reads its own
/// stops through [`get`](Self::get) and nothing else.
#[derive(Debug, Clone, Default)]
pub struct Values(Box<[(u16, Arc<WideValue>)]>);

impl Values {
    /// The values of each wide colour among `colors`, as the table holds
    /// them now.
    pub fn of(colors: impl IntoIterator<Item = ColorValue>) -> Values {
        let mut out: Vec<(u16, Arc<WideValue>)> = Vec::new();
        for c in colors {
            if let ColorValue::Wide(id) = c {
                if !out.iter().any(|(i, _)| *i == id) {
                    if let Some(v) = wide(id) {
                        out.push((id, v));
                    }
                }
            }
        }
        Values(out.into())
    }

    /// The value `id` named when captured.
    pub fn get(&self, id: u16) -> Option<Arc<WideValue>> {
        self.0
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, v)| v.clone())
    }
}

/// One CSS colour as a half: a legacy one as written, which an
/// interpolation reads (`hsl()` in `hsl`, its `none`s missing).
fn half(text: &str) -> Option<Wide> {
    match exact_color::parse(text)? {
        exact_color::Parsed::Wide(w) | exact_color::Parsed::Legacy(_, w) => Some(w),
        exact_color::Parsed::Current => None,
    }
}

/// Exact 8-bit sRGB bytes of a `Space::Srgb` colour without `none`.
fn exact_srgb8(w: &Wide) -> Option<Color> {
    if w.space != Space::Srgb || w.missing != [false; 4] {
        return None;
    }
    let byte = |v: f64| {
        if !(0.0..=1.0).contains(&v) {
            return None;
        }
        let b = (v * 255.0).round() as u8;
        (f64::from(b) / 255.0 == v).then_some(b)
    };
    Some(Color::rgba(
        byte(w.c[0])?,
        byte(w.c[1])?,
        byte(w.c[2])?,
        byte(w.alpha)?,
    ))
}

/// A legacy colour that is its bytes, as written.
fn bytes(c: exact_color::Rgba8) -> Wide {
    Wide::new(
        Space::Srgb,
        [c.r, c.g, c.b].map(|v| f64::from(v) / 255.0),
        c.a,
    )
}

/// `#rrggbbaa`, as a legacy half is written back.
fn hex(c: exact_color::Rgba8) -> String {
    format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        c.r,
        c.g,
        c.b,
        (c.a * 255.0).round() as u8
    )
}

/// A legacy colour, or a `light-dark()` of two, whose bytes are not all a
/// gradient's interpolation reads (CSS Color 4 §12): an `rgb()`, `hsl()` or
/// `hwb()` with a `none`, a fraction of a byte, or hsl or hwb components (a
/// gray's written hue), interned as written. `None` for any other, which its
/// bytes give exactly.
pub fn parse_written(text: &str) -> Option<ColorValue> {
    admit(value(text, true)?)
}

/// A modern colour, or a `light-dark()` with a modern half, interned.
pub fn parse_wide(text: &str) -> Option<ColorValue> {
    admit(value(text, false)?)
}

/// What [`parse_wide`] interns, or with `legacy`, what [`parse_written`]
/// does, not yet interned: a parse that may yet refuse what holds it (a
/// gradient's later stop) takes no slot ([`admit`]).
pub(crate) fn value(text: &str, legacy: bool) -> Option<WideValue> {
    let text = text.trim();
    let modern = |t: &str| matches!(exact_color::parse(t), Some(exact_color::Parsed::Wide(_)));
    // A legacy colour that its bytes do not give exactly.
    let unrounded = |t: &str| match exact_color::parse(t) {
        Some(exact_color::Parsed::Legacy(c, w)) => w != bytes(c),
        _ => false,
    };
    // A legacy one as `#rrggbbaa` when its 8-bit RGBA bytes are all it says, as
    // canonical `rgb()` when only alpha is fractional (so `#00000080` and
    // `rgb(0 0 0 / 0.5)` never alias in `by_text`), else as written.
    let css = |w: Wide, t: &str| match exact_color::parse(t) {
        Some(exact_color::Parsed::Legacy(c, _)) if exact_srgb8(&w).is_some() => hex(c),
        Some(exact_color::Parsed::Legacy(c, _)) if w == bytes(c) => {
            format!("rgb({} {} {} / {})", c.r, c.g, c.b, exact_num::js(w.alpha))
        }
        Some(exact_color::Parsed::Legacy(..)) => t.to_ascii_lowercase(),
        _ => w.css(),
    };
    let (light, dark, canonical, modern) = if let Some((a, b)) = exact_color::light_dark(text) {
        let wanted = if legacy {
            !modern(a) && !modern(b) && (unrounded(a) || unrounded(b))
        } else {
            modern(a) || modern(b)
        };
        if !wanted {
            return None;
        }
        let (l, d) = (half(a)?, half(b)?);
        let canonical = format!("light-dark({}, {})", css(l, a), css(d, b));
        (l, Some(d), canonical, [modern(a), modern(b)])
    } else {
        match exact_color::parse(text)? {
            exact_color::Parsed::Wide(w) if !legacy => (w, None, w.css(), [true; 2]),
            exact_color::Parsed::Legacy(_, w) if legacy && unrounded(text) => {
                (w, None, css(w, text), [false; 2])
            }
            _ => return None,
        }
    };
    if let Some(shows) = AVAILABLE.get() {
        if !shows(&light) || dark.is_some_and(|d| !shows(&d)) {
            return None;
        }
    }
    Some(WideValue {
        light,
        dark,
        text: canonical.into(),
        modern,
    })
}

/// `value` interned; `None` when every slot is held, which the table counts
/// among its refusals.
pub(crate) fn admit(value: WideValue) -> Option<ColorValue> {
    let mut table = table().ok()?;
    let interned = table.intern(value);
    drop(table);
    interned.map(ColorValue::Wide)
}

pub use marks::{coloured, Colors, Settle};
pub use reclaim::{refusals, used, Batch, Holder, Keep, WideMark, GRACE, SPAN};
use reclaim::{stale, table};

mod marks;
mod reclaim;

impl ColorValue {
    /// Straight linear-light sRGB at this appearance, retaining a wide colour's gamut.
    pub fn linear_rgba(self, dark: bool) -> [f32; 4] {
        let color = super::roles::painted_override(self).unwrap_or(self);
        if let ColorValue::Wide(id) = color {
            if let Some(wide) = wide(id) {
                let half = wide.half(dark);
                let [r, g, b] = half.linear_srgb();
                return [r as f32, g as f32, b as f32, half.alpha as f32];
            }
        }
        let c = color.resolve(dark);
        let [r, g, b] =
            [c.r(), c.g(), c.b()].map(|v| exact_color::srgb_to_linear(f64::from(v) / 255.) as f32);
        [r, g, b, f32::from(c.a()) / 255.]
    }
}
