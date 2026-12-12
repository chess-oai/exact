//! `translate`'s value as the engine's four components, for the readers
//! below the kernel: a keyframe's `translate`, and the JS target's motion
//! seam, which reads a bound `translate` without the kernel. Each axis is a
//! `<length-percentage>` of the box (CSS Transforms 2 §5.1): a length, a
//! percentage, or a CSS math function (`calc()`, `min()`, `max()`, `clamp()`)
//! that simplifies to `px` + `rem` (when a root font size is supplied) + `%`
//! or a single viewport unit (when a viewport basis is supplied) + `%`, held
//! as resolved px plus a percentage, which is how CSS interpolates it.

use crate::parse::split_top_level;
use crate::{word, Value};

/// Flag bit: `x` or `y` carries a non-zero `rem` coefficient.
pub const READS_REM: u8 = 1;
/// Flag bit: `x` or `y` carries a non-zero viewport length.
pub const READS_VIEWPORT: u8 = 2;

/// `translate` as lengths in px then percentages of the box: x, y, x%, y%.
/// One or two axes; with `z`, a third value, a px length, which the engine
/// does not animate (it is the kernel's `translate_z` row).
pub fn translate(text: &str, z: bool) -> Option<Value> {
    translate_parts(text, z, None, None, true).map(|(v, _)| v)
}

/// [`translate`] resolving `rem` (bare or inside CSS math) against `root_px`
/// when supplied (a finite positive pixel size).
pub fn translate_with_root(text: &str, z: bool, root_px: Option<f64>) -> Option<Value> {
    translate_with_root_info(text, z, root_px).map(|(v, _)| v)
}

/// [`translate_with_root`] alongside whether `x` or `y` carries a non-zero
/// `rem` coefficient (so callers know when a root-font change moves the node).
pub fn translate_with_root_info(
    text: &str,
    z: bool,
    root_px: Option<f64>,
) -> Option<(Value, bool)> {
    translate_parts(text, z, root_px, None, false).map(|(v, f)| (v, f & READS_REM != 0))
}

/// [`translate_with_root`] also resolving viewport lengths (`vw`, `vh`,
/// `vmin`, `vmax`, `svw`, `svh`, `lvw`, `lvh`, `dvw`, `dvh`) on `x` and `y`
/// against `viewport` (`(width, height)` in CSS pixels, finite and nonnegative),
/// returning [`READS_REM`] and [`READS_VIEWPORT`] flags for `x` and `y`.
pub fn translate_with_env_info(
    text: &str,
    z: bool,
    root_px: Option<f64>,
    viewport: Option<(f64, f64)>,
) -> Option<(Value, u8)> {
    translate_parts(text, z, root_px, viewport, false)
}

/// One CSS `<length-percentage>` token as `(px, pct)`: unitless `0`, `<number>px`,
/// `<number>%`, or CSS math of them. Rejects nonzero unitless numbers and preserves
/// full `f64` precision for drag-bound order checks.
pub fn parse_length_percentage(token: &str) -> Option<(f64, f64)> {
    let parsed = parse_axis(token, false, false, false, false)?;
    debug_assert_eq!(parsed.rem, 0.0);
    debug_assert!(parsed.vp.is_none());
    (parsed.px.is_finite() && parsed.pct.is_finite()).then_some((parsed.px, parsed.pct))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VpUnit {
    Vw,
    Vh,
    Vmin,
    Vmax,
    Svw,
    Svh,
    Lvw,
    Lvh,
    Dvw,
    Dvh,
}

impl VpUnit {
    const ALL: [(Self, &'static str); 10] = [
        (Self::Vmin, "vmin"),
        (Self::Vmax, "vmax"),
        (Self::Svw, "svw"),
        (Self::Svh, "svh"),
        (Self::Lvw, "lvw"),
        (Self::Lvh, "lvh"),
        (Self::Dvw, "dvw"),
        (Self::Dvh, "dvh"),
        (Self::Vw, "vw"),
        (Self::Vh, "vh"),
    ];

    fn from_lower(s: &str) -> Option<Self> {
        match s {
            "vw" => Some(Self::Vw),
            "vh" => Some(Self::Vh),
            "vmin" => Some(Self::Vmin),
            "vmax" => Some(Self::Vmax),
            "svw" => Some(Self::Svw),
            "svh" => Some(Self::Svh),
            "lvw" => Some(Self::Lvw),
            "lvh" => Some(Self::Lvh),
            "dvw" => Some(Self::Dvw),
            "dvh" => Some(Self::Dvh),
            _ => None,
        }
    }

    fn resolve_px(self, n: f32, (w, h): (f64, f64)) -> f64 {
        let w = f64::from(w as f32);
        let h = f64::from(h as f32);
        let basis = match self {
            Self::Vw | Self::Svw | Self::Lvw | Self::Dvw => w,
            Self::Vh | Self::Svh | Self::Lvh | Self::Dvh => h,
            Self::Vmin => w.min(h),
            Self::Vmax => w.max(h),
        };
        narrow_px(basis * f64::from(n) / 100.0)
    }
}

#[derive(Clone, Copy)]
struct AxisParts {
    px: f64,
    rem: f64,
    vp: Option<(VpUnit, f32)>,
    pct: f64,
    has_pct: bool,
}

impl AxisParts {
    const ZERO: Self = Self {
        px: 0.0,
        rem: 0.0,
        vp: None,
        pct: 0.0,
        has_pct: false,
    };

    fn resolve(
        self,
        root_px: Option<f64>,
        viewport: Option<(f64, f64)>,
        check_f32_default: bool,
    ) -> Option<(f64, f64)> {
        if let Some((unit, n)) = self.vp {
            debug_assert_eq!(self.px, 0.0);
            debug_assert_eq!(self.rem, 0.0);
            if !n.is_finite() || !self.pct.is_finite() {
                return None;
            }
            if check_f32_default && !(self.pct as f32).is_finite() {
                return None;
            }
            let px = if n == 0.0 {
                0.0
            } else {
                unit.resolve_px(n, viewport?)
            };
            return (px.is_finite() && self.pct.is_finite()).then_some((px + 0.0, self.pct + 0.0));
        }
        if !self.px.is_finite() || !self.rem.is_finite() || !self.pct.is_finite() {
            return None;
        }
        if check_f32_default
            && (!((self.px + self.rem * 16.0) as f32).is_finite() || !(self.pct as f32).is_finite())
        {
            return None;
        }
        let px = match root_px {
            Some(root) => {
                let raw = self.px + self.rem * root;
                if self.rem != 0.0 {
                    let limit = f64::from(f32::MAX);
                    if raw.is_nan() {
                        0.0
                    } else {
                        raw.clamp(-limit, limit)
                    }
                } else {
                    raw
                }
            }
            None => {
                debug_assert_eq!(self.rem, 0.0);
                self.px
            }
        };
        (px.is_finite() && self.pct.is_finite()).then_some((px + 0.0, self.pct + 0.0))
    }
}

fn translate_parts(
    text: &str,
    z: bool,
    root_px: Option<f64>,
    viewport: Option<(f64, f64)>,
    allow_bare_px: bool,
) -> Option<(Value, u8)> {
    if root_px.is_some_and(|r| !r.is_finite() || r <= 0.0) {
        return None;
    }
    if viewport.is_some_and(|(w, h)| {
        !w.is_finite()
            || !h.is_finite()
            || w < 0.0
            || h < 0.0
            || !(w as f32).is_finite()
            || !(h as f32).is_finite()
    }) {
        return None;
    }
    let allow_rem = root_px.is_some();
    let allow_vp = viewport.is_some();
    let check_default = !allow_bare_px;
    let parts: Vec<&str> = split_top_level(text, ' ')
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect();
    let (x, y) = match parts[..] {
        [x] => (
            parse_axis(x, allow_rem, allow_vp, allow_bare_px, true)?,
            AxisParts::ZERO,
        ),
        [x, y] => (
            parse_axis(x, allow_rem, allow_vp, allow_bare_px, true)?,
            parse_axis(y, allow_rem, allow_vp, allow_bare_px, true)?,
        ),
        [x, y, d] if z => {
            let depth = parse_axis(d, allow_rem, false, allow_bare_px, true)?;
            if depth.has_pct || depth.resolve(root_px, None, check_default).is_none() {
                return None;
            }
            (
                parse_axis(x, allow_rem, allow_vp, allow_bare_px, true)?,
                parse_axis(y, allow_rem, allow_vp, allow_bare_px, true)?,
            )
        }
        _ => return None,
    };
    let (x_px, x_pct) = x.resolve(root_px, viewport, check_default)?;
    let (y_px, y_pct) = y.resolve(root_px, viewport, check_default)?;
    let mut flags = 0u8;
    if x.rem != 0.0 || y.rem != 0.0 {
        flags |= READS_REM;
    }
    if x.vp.is_some_and(|(_, n)| n != 0.0) || y.vp.is_some_and(|(_, n)| n != 0.0) {
        flags |= READS_VIEWPORT;
    }
    Some((Value::four(x_px, y_px, x_pct, y_pct), flags))
}

/// One axis as linear `(px, rem, vp, pct)` plus whether any percentage token appeared.
/// Bare nonzero numbers are admitted only when `allow_bare_px` is true (keyframes).
/// Lone-`px` calculations narrow to `f32` layout precision only when `narrow_lone_px`
/// is true (`translate`); drag bounds preserve `f64` so equal bounds stay comparable.
fn parse_axis(
    token: &str,
    allow_rem: bool,
    allow_vp: bool,
    allow_bare_px: bool,
    narrow_lone_px: bool,
) -> Option<AxisParts> {
    let number = |n: &str| word::number(n).filter(|v| v.is_finite());
    if !token.contains('(') {
        if let Some(pct) = word::strip_unit(token, "%").and_then(number) {
            return Some(AxisParts {
                px: 0.0,
                rem: 0.0,
                vp: None,
                pct,
                has_pct: true,
            });
        }
        if allow_rem {
            if let Some(rem) = word::strip_unit(token, "rem").and_then(number) {
                return Some(AxisParts {
                    px: 0.0,
                    rem,
                    vp: None,
                    pct: 0.0,
                    has_pct: false,
                });
            }
        }
        if allow_vp {
            for (unit, suffix) in VpUnit::ALL {
                if let Some(n) = word::strip_unit(token, suffix).and_then(number) {
                    let n32 = n as f32 + 0.0;
                    if !n32.is_finite() {
                        return None;
                    }
                    return Some(AxisParts {
                        px: 0.0,
                        rem: 0.0,
                        vp: (n32 != 0.0).then_some((unit, n32)),
                        pct: 0.0,
                        has_pct: false,
                    });
                }
            }
        }
        if let Some(px) = word::strip_unit(token, "px").and_then(number) {
            return Some(AxisParts {
                px,
                rem: 0.0,
                vp: None,
                pct: 0.0,
                has_pct: false,
            });
        }
        if let Some(n) = number(token) {
            let zero_mantissa = token
                .split(['e', 'E'])
                .next()
                .is_some_and(|m| !m.bytes().any(|b| b.is_ascii_digit() && b != b'0'));
            if allow_bare_px || (n == 0.0 && zero_mantissa) {
                return Some(AxisParts {
                    px: n,
                    rem: 0.0,
                    vp: None,
                    pct: 0.0,
                    has_pct: false,
                });
            }
        }
        return None;
    }
    let mut p = Calc {
        src: token,
        s: token.as_bytes(),
        at: 0,
        depth: 0,
        values: 0,
        allow_rem,
        allow_vp,
    };
    p.space();
    if !p.starts_math_function() {
        return None;
    }
    let term = p.value()?;
    p.space();
    match (term, p.at == token.len()) {
        (
            Term::Length {
                px,
                has_px: true,
                has_rem: false,
                vp_unit: None,
                vp_mixed: false,
                has_pct: false,
                ..
            },
            true,
        ) if narrow_lone_px => Some(AxisParts {
            px: narrow_px(px),
            rem: 0.0,
            vp: None,
            pct: 0.0,
            has_pct: false,
        }),
        (
            Term::Length {
                vp,
                vp_unit: Some(unit),
                vp_mixed: false,
                pct,
                has_px: false,
                has_rem: false,
                has_pct,
                ..
            },
            true,
        ) if vp.is_finite() && pct.is_finite() => {
            let n32 = vp as f32 + 0.0;
            if !n32.is_finite() {
                return None;
            }
            Some(AxisParts {
                px: 0.0,
                rem: 0.0,
                vp: (n32 != 0.0).then_some((unit, n32)),
                pct,
                has_pct,
            })
        }
        (
            Term::Length {
                px,
                rem,
                vp_unit: None,
                vp_mixed: false,
                pct,
                has_pct,
                ..
            },
            true,
        ) if px.is_finite() && rem.is_finite() && pct.is_finite() => Some(AxisParts {
            px,
            rem,
            vp: None,
            pct,
            has_pct,
        }),
        _ => None,
    }
}

/// Largest calculation length, matching `exact_kernel::style::calc::LARGEST` (2^25 px).
const LARGEST_CALC_PX: f64 = 33_554_432.0;

/// Censor a lone `px` calculation result to `f32` layout precision (CSS Values 4 §10.9.2).
fn narrow_px(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        f64::from(v.clamp(-LARGEST_CALC_PX, LARGEST_CALC_PX) as f32 + 0.0)
    }
}

/// A calculation's type and linear value (CSS Values 4 §10.7). Presence flags
/// mirror `exact_kernel`'s `calc::simplify`, which keeps zero terms so
/// `calc(0% + 1px)` retains its percentage and `calc(1rem + 0px)` is not a
/// single-unit comparable value.
#[derive(Clone, Copy)]
enum Term {
    Number(f64),
    Length {
        px: f64,
        rem: f64,
        vp: f64,
        vp_unit: Option<VpUnit>,
        vp_mixed: bool,
        pct: f64,
        has_px: bool,
        has_rem: bool,
        has_pct: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompUnit {
    Number,
    Px,
    Rem,
    Vp(VpUnit),
}

impl Term {
    fn is_length(self) -> bool {
        matches!(self, Self::Length { .. })
    }

    fn comparable(self) -> Option<(CompUnit, f64)> {
        match self {
            Self::Number(v) => Some((CompUnit::Number, v)),
            Self::Length {
                px,
                has_px: true,
                has_rem: false,
                vp_unit: None,
                vp_mixed: false,
                has_pct: false,
                ..
            } => Some((CompUnit::Px, px)),
            Self::Length {
                rem,
                has_px: false,
                has_rem: true,
                vp_unit: None,
                vp_mixed: false,
                has_pct: false,
                ..
            } => Some((CompUnit::Rem, rem)),
            Self::Length {
                vp,
                vp_unit: Some(unit),
                vp_mixed: false,
                has_px: false,
                has_rem: false,
                has_pct: false,
                ..
            } => Some((CompUnit::Vp(unit), vp)),
            Self::Length { .. } => None,
        }
    }

    fn from_comparable(unit: CompUnit, v: f64) -> Self {
        match unit {
            CompUnit::Number => Self::Number(v),
            CompUnit::Px => Self::Length {
                px: v,
                rem: 0.0,
                vp: 0.0,
                vp_unit: None,
                vp_mixed: false,
                pct: 0.0,
                has_px: true,
                has_rem: false,
                has_pct: false,
            },
            CompUnit::Rem => Self::Length {
                px: 0.0,
                rem: v,
                vp: 0.0,
                vp_unit: None,
                vp_mixed: false,
                pct: 0.0,
                has_px: false,
                has_rem: true,
                has_pct: false,
            },
            CompUnit::Vp(vp_unit) => Self::Length {
                px: 0.0,
                rem: 0.0,
                vp: v,
                vp_unit: Some(vp_unit),
                vp_mixed: false,
                pct: 0.0,
                has_px: false,
                has_rem: false,
                has_pct: false,
            },
        }
    }

    fn scale(self, factor: f64, divide: bool) -> Option<Self> {
        let Self::Length {
            px,
            rem,
            vp,
            vp_unit,
            vp_mixed,
            pct,
            has_px,
            has_rem,
            has_pct,
        } = self
        else {
            return None;
        };
        let apply = |v: f64, present: bool| {
            if !present {
                0.0
            } else if divide {
                v / factor
            } else {
                v * factor
            }
        };
        Some(Self::Length {
            px: apply(px, has_px),
            rem: apply(rem, has_rem),
            vp: apply(vp, vp_unit.is_some()),
            vp_unit,
            vp_mixed,
            pct: apply(pct, has_pct),
            has_px,
            has_rem,
            has_pct,
        })
    }
}

/// CSS Values 4 §10.9.2 min/max comparison (`-0` < `0`, `NaN` propagates).
fn pick(a: f64, b: f64, max: bool) -> f64 {
    if a.is_nan() || b.is_nan() {
        return f64::NAN;
    }
    let a_first = if a == b {
        a.is_sign_negative() != max
    } else {
        (a < b) != max
    };
    if a_first {
        a
    } else {
        b
    }
}

/// CSS Values 4 §10.8 nesting and value limits, matching `exact_kernel`'s calc parser.
const MAX_DEPTH: usize = 32;
const MAX_VALUES: usize = 32;

/// A recursive-descent reader for CSS math functions (`calc()`, `min()`,
/// `max()`, `clamp()`) that simplify to linear `px` + `rem` + `%`, following
/// CSS Syntax 3 escape decoding (§4.3.7, §4.3.11) and EOF block closure (§5.4.8).
struct Calc<'a> {
    src: &'a str,
    s: &'a [u8],
    at: usize,
    depth: usize,
    values: usize,
    allow_rem: bool,
    allow_vp: bool,
}

fn is_valid_escape_at(s: &[u8], i: usize) -> bool {
    s.get(i) == Some(&b'\\')
        && s.get(i + 1)
            .is_some_and(|b| !matches!(b, b'\n' | b'\r' | 0x0c))
}

fn is_ident_start_byte(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b >= 0x80
}

impl Calc<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    /// Skips ASCII whitespace and `/* ... */` comments; returns whether any
    /// whitespace byte was seen (comments alone do not separate `+`/`-`).
    fn space(&mut self) -> bool {
        let mut saw_ws = false;
        loop {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r' | 0x0c)) {
                self.at += 1;
                saw_ws = true;
            }
            if self.s.get(self.at..self.at + 2) == Some(b"/*") {
                self.at += 2;
                while self.at < self.s.len() && self.s.get(self.at..self.at + 2) != Some(b"*/") {
                    let ch = self.src[self.at..].chars().next().expect("valid utf8");
                    self.at += ch.len_utf8();
                }
                if self.s.get(self.at..self.at + 2) == Some(b"*/") {
                    self.at += 2;
                }
                continue;
            }
            break;
        }
        saw_ws
    }

    fn starts_ident(&self) -> bool {
        match self.peek() {
            Some(b) if is_ident_start_byte(b) => true,
            Some(b'\\') => is_valid_escape_at(self.s, self.at),
            Some(b'-') => {
                self.s
                    .get(self.at + 1)
                    .is_some_and(|&b| is_ident_start_byte(b) || b == b'-')
                    || is_valid_escape_at(self.s, self.at + 1)
            }
            _ => false,
        }
    }

    /// Consume a CSS escape starting at `\` (CSS Syntax 3 §4.3.7).
    fn consume_escape(&mut self) -> Option<char> {
        if !is_valid_escape_at(self.s, self.at) {
            return None;
        }
        self.at += 1;
        let hex_start = self.at;
        while self.at - hex_start < 6 && self.s.get(self.at).is_some_and(u8::is_ascii_hexdigit) {
            self.at += 1;
        }
        if self.at > hex_start {
            let cp = u32::from_str_radix(&self.src[hex_start..self.at], 16).ok()?;
            if self.s.get(self.at..self.at + 2) == Some(b"\r\n") {
                self.at += 2;
            } else if matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r' | 0x0c)) {
                self.at += 1;
            }
            let ch = if cp == 0 || cp > 0x10_FFFF || (0xD800..=0xDFFF).contains(&cp) {
                '\u{FFFD}'
            } else {
                char::from_u32(cp).unwrap_or('\u{FFFD}')
            };
            return Some(ch);
        }
        let ch = self.src[self.at..].chars().next()?;
        self.at += ch.len_utf8();
        Some(ch)
    }

    /// Consume a CSS identifier, decoding escapes (CSS Syntax 3 §4.3.11).
    fn consume_ident(&mut self) -> Option<String> {
        debug_assert!(self.src.is_char_boundary(self.at));
        if !self.starts_ident() {
            return None;
        }
        let mut out = String::new();
        while self.at < self.s.len() {
            if is_valid_escape_at(self.s, self.at) {
                out.push(self.consume_escape()?);
            } else if self.peek().is_some_and(is_ident_byte) {
                let ch = self.src[self.at..].chars().next()?;
                self.at += ch.len_utf8();
                out.push(ch);
            } else {
                break;
            }
        }
        Some(out)
    }

    fn starts_math_function(&mut self) -> bool {
        let saved = self.at;
        let ok = self
            .consume_ident()
            .filter(|_| self.peek() == Some(b'('))
            .is_some_and(|name| {
                matches!(
                    name.to_ascii_lowercase().as_str(),
                    "calc" | "min" | "max" | "clamp"
                )
            });
        self.at = saved;
        ok
    }

    fn eat_none_arg(&mut self) -> bool {
        let saved = self.at;
        let Some(word) = self.consume_ident() else {
            return false;
        };
        if !word.eq_ignore_ascii_case("none") || self.peek() == Some(b'(') {
            self.at = saved;
            return false;
        }
        self.space();
        if matches!(self.peek(), Some(b',' | b')') | None) {
            true
        } else {
            self.at = saved;
            false
        }
    }

    /// `<calc-sum>`: `+` and `-` need white space on both sides.
    fn sum(&mut self) -> Option<Term> {
        let mut a = self.product()?;
        loop {
            let back = self.at;
            let sign = match (self.space(), self.peek()) {
                (true, Some(b'+')) => 1.0,
                (true, Some(b'-')) => -1.0,
                _ => {
                    self.at = back;
                    return Some(a);
                }
            };
            self.at += 1;
            if !self.space() {
                return None;
            }
            a = match (a, self.product()?) {
                (Term::Number(x), Term::Number(y)) => Term::Number(x + sign * y),
                (
                    Term::Length {
                        px: x1,
                        rem: r1,
                        vp: v1,
                        vp_unit: vu1,
                        vp_mixed: vm1,
                        pct: p1,
                        has_px: hp1,
                        has_rem: hr1,
                        has_pct: hc1,
                    },
                    Term::Length {
                        px: x2,
                        rem: r2,
                        vp: v2,
                        vp_unit: vu2,
                        vp_mixed: vm2,
                        pct: p2,
                        has_px: hp2,
                        has_rem: hr2,
                        has_pct: hc2,
                    },
                ) => {
                    let (vp_unit, vp, vp_mixed) = match (vu1, vu2) {
                        (None, None) => (None, 0.0, false),
                        (Some(u), None) => (Some(u), v1, vm1),
                        (None, Some(u)) => (Some(u), sign * v2, vm2),
                        (Some(a), Some(b)) if a == b => (Some(a), v1 + sign * v2, vm1 || vm2),
                        (Some(_), Some(_)) => (vu1, f64::NAN, true),
                    };
                    Term::Length {
                        px: x1 + sign * x2,
                        rem: r1 + sign * r2,
                        vp,
                        vp_unit,
                        vp_mixed,
                        pct: p1 + sign * p2,
                        has_px: hp1 || hp2,
                        has_rem: hr1 || hr2,
                        has_pct: hc1 || hc2,
                    }
                }
                _ => return None,
            };
        }
    }

    /// `<calc-product>`: a length times or over a number, never two lengths.
    fn product(&mut self) -> Option<Term> {
        let mut a = self.value()?;
        loop {
            let back = self.at;
            self.space();
            let op = match self.peek() {
                Some(op @ (b'*' | b'/')) => op,
                _ => {
                    self.at = back;
                    return Some(a);
                }
            };
            self.at += 1;
            self.space();
            a = match (a, self.value()?, op) {
                (Term::Number(x), Term::Number(y), b'*') => Term::Number(x * y),
                (Term::Number(x), Term::Number(y), _) => Term::Number(x / y),
                (Term::Number(n), len @ Term::Length { .. }, b'*')
                | (len @ Term::Length { .. }, Term::Number(n), b'*') => len.scale(n, false)?,
                (len @ Term::Length { .. }, Term::Number(n), _) => len.scale(n, true)?,
                _ => return None,
            };
        }
    }

    /// `<calc-value>`: a number, constant, length, percentage, parenthesised
    /// sum, or nested math function.
    fn value(&mut self) -> Option<Term> {
        if self.peek() == Some(b'(') {
            if self.depth == MAX_DEPTH {
                return None;
            }
            self.depth += 1;
            self.at += 1;
            self.space();
            let v = self.sum()?;
            self.space();
            match self.peek() {
                Some(b')') => self.at += 1,
                None => {}
                _ => return None,
            }
            self.depth -= 1;
            return Some(v);
        }
        if self.starts_ident() {
            let word = self.consume_ident()?;
            let lower = word.to_ascii_lowercase();
            if self.peek() == Some(b'(') {
                if !matches!(lower.as_str(), "calc" | "min" | "max" | "clamp")
                    || self.depth == MAX_DEPTH
                {
                    return None;
                }
                self.depth += 1;
                self.at += 1;
                let v = if lower == "calc" {
                    self.space();
                    let v = self.sum()?;
                    self.space();
                    match self.peek() {
                        Some(b')') => self.at += 1,
                        None => {}
                        _ => return None,
                    }
                    v
                } else {
                    self.function(&lower)?
                };
                self.depth -= 1;
                return Some(v);
            }
            self.values += 1;
            if self.values > MAX_VALUES {
                return None;
            }
            let c = match lower.as_str() {
                "e" => std::f64::consts::E,
                "pi" => std::f64::consts::PI,
                "infinity" => f64::INFINITY,
                "-infinity" => f64::NEG_INFINITY,
                "nan" => f64::NAN,
                _ => return None,
            };
            return Some(Term::Number(c));
        }
        self.dimension()
    }

    /// `min()`, `max()`, or `clamp()`, folding only when simplification yields
    /// a single comparable unit (or 1-argument `min`/`max`).
    fn function(&mut self, name: &str) -> Option<Term> {
        let is_clamp = name == "clamp";
        let mut args: Vec<Option<Term>> = Vec::new();
        let mut ty: Option<bool> = None;
        loop {
            self.space();
            if args.len() > MAX_VALUES {
                return None;
            }
            if is_clamp && args.len() != 1 && self.eat_none_arg() {
                args.push(None);
            } else {
                let arg = self.sum()?;
                if ty.is_some_and(|prev| prev != arg.is_length()) {
                    return None;
                }
                ty = Some(arg.is_length());
                args.push(Some(arg));
                self.space();
            }
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b')') => {
                    self.at += 1;
                    break;
                }
                None => break,
                _ => return None,
            }
        }
        if ty.is_none() || (is_clamp && args.len() != 3) || (!is_clamp && args.is_empty()) {
            return None;
        }
        if !is_clamp && args.len() == 1 {
            return args[0];
        }
        let mut unit: Option<CompUnit> = None;
        let mut vals: Vec<Option<f64>> = Vec::with_capacity(args.len());
        for arg in args {
            match arg {
                None => vals.push(None),
                Some(term) => {
                    let (u, v) = term.comparable()?;
                    if unit.is_some_and(|prev| prev != u) {
                        return None;
                    }
                    unit = Some(u);
                    vals.push(Some(v));
                }
            }
        }
        let unit = unit?;
        if is_clamp {
            let mut v = vals[1]?;
            if let Some(hi) = vals[2] {
                v = pick(v, hi, false);
            }
            if let Some(lo) = vals[0] {
                v = pick(lo, v, true);
            }
            return Some(Term::from_comparable(unit, v));
        }
        let is_max = name == "max";
        let mut acc = vals[0]?;
        for v in &vals[1..] {
            acc = pick(acc, (*v)?, is_max);
        }
        Some(Term::from_comparable(unit, acc))
    }

    /// `<number>[<unit>|%]`. Absolute lengths convert to px (CSS Values 4
    /// §6.2); `ch`/`lh` use the kernel's cell metrics.
    fn dimension(&mut self) -> Option<Term> {
        self.values += 1;
        if self.values > MAX_VALUES {
            return None;
        }
        let start = self.at;
        let digit = |b: Option<&u8>| b.is_some_and(u8::is_ascii_digit);
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.at += 1;
        }
        let int_start = self.at;
        while digit(self.s.get(self.at)) {
            self.at += 1;
        }
        let int_digits = self.at > int_start;
        if self.peek() == Some(b'.') {
            if !digit(self.s.get(self.at + 1)) {
                return None;
            }
            self.at += 1;
            while digit(self.s.get(self.at)) {
                self.at += 1;
            }
        } else if !int_digits {
            return None;
        }
        if matches!(self.peek(), Some(b'e' | b'E'))
            && (digit(self.s.get(self.at + 1))
                || (matches!(self.s.get(self.at + 1), Some(b'+' | b'-'))
                    && digit(self.s.get(self.at + 2))))
        {
            self.at += 2;
            while digit(self.s.get(self.at)) {
                self.at += 1;
            }
        }
        // CSS Values 4 §5 / §10.9.2: literal `-0` is unsigned zero, and values
        // past `f64::MAX` clamp to finite bounds before arithmetic.
        let n =
            (exact_num::parse_f64(&self.src[start..self.at]).ok()? + 0.0).clamp(f64::MIN, f64::MAX);
        if self.peek() == Some(b'%') {
            self.at += 1;
            return Some(Term::Length {
                px: 0.0,
                rem: 0.0,
                vp: 0.0,
                vp_unit: None,
                vp_mixed: false,
                pct: n,
                has_px: false,
                has_rem: false,
                has_pct: true,
            });
        }
        let unit = if self.starts_ident() {
            self.consume_ident()?
        } else {
            return Some(Term::Number(n));
        };
        let lower = unit.to_ascii_lowercase();
        if let Some(vp_unit) = VpUnit::from_lower(&lower) {
            return self.allow_vp.then_some(Term::Length {
                px: 0.0,
                rem: 0.0,
                vp: n,
                vp_unit: Some(vp_unit),
                vp_mixed: false,
                pct: 0.0,
                has_px: false,
                has_rem: false,
                has_pct: false,
            });
        }
        let px = match lower.as_str() {
            "rem" => {
                return self.allow_rem.then_some(Term::Length {
                    px: 0.0,
                    rem: n,
                    vp: 0.0,
                    vp_unit: None,
                    vp_mixed: false,
                    pct: 0.0,
                    has_px: false,
                    has_rem: true,
                    has_pct: false,
                });
            }
            "px" => 1.0,
            "in" => 96.0,
            "cm" => 96.0 / 2.54,
            "mm" => 96.0 / 25.4,
            "q" => 96.0 / 101.6,
            "pt" => 96.0 / 72.0,
            "pc" => 16.0,
            "ch" => 8.0,
            "lh" => 16.0,
            _ => return None,
        };
        Some(Term::Length {
            px: n * px,
            rem: 0.0,
            vp: 0.0,
            vp_unit: None,
            vp_mixed: false,
            pct: 0.0,
            has_px: true,
            has_rem: false,
            has_pct: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translate_reads_calc_as_px_plus_a_percentage() {
        let four = |x, y, px, py| Some(Value::four(x, y, px, py));
        assert_eq!(translate("10px\t50%", false), four(10.0, 0.0, 0.0, 50.0));
        assert_eq!(
            translate("calc(50% - 12px) calc(-100% + 4px)", false),
            four(-12.0, 4.0, 50.0, -100.0)
        );
        assert_eq!(
            translate("CALC((50% + 1in) / 2) calc(2 * calc(3px - 1px))", false),
            four(48.0, 4.0, 25.0, 0.0)
        );
        assert_eq!(
            translate("min(8px, 16px) max(4px, 2px)", false),
            four(8.0, 4.0, 0.0, 0.0)
        );
        assert_eq!(
            translate("clamp(none, 12px, 8px) calc(/* c */ 2px + 3px)", false),
            four(8.0, 5.0, 0.0, 0.0)
        );
        assert_eq!(
            translate("calc(10px) 0 5px", true),
            four(10.0, 0.0, 0.0, 0.0)
        );
        // The web's keyframe text for a value reads back as it.
        let v = Value::four(-4.0, 3.0, -50.0, 25.0);
        let css = crate::animation::value_css(crate::Property::Translate, v);
        assert_eq!(translate(&css, false), Some(v));
        // CSS Syntax 3 §5.4.8 closes open math blocks at EOF, and lone-px
        // calculations censor infinities/NaN to the kernel's calculation range.
        assert_eq!(translate("calc(10px", false), four(10.0, 0.0, 0.0, 0.0));
        assert_eq!(
            translate("calc(1px / 0)", false),
            four(LARGEST_CALC_PX, 0.0, 0.0, 0.0)
        );
        assert_eq!(
            translate("calc(-1px / 0)", false),
            four(-LARGEST_CALC_PX, 0.0, 0.0, 0.0)
        );
        assert_eq!(translate("calc(0px / 0)", false), four(0.0, 0.0, 0.0, 0.0));
        for refused in [
            "calc(50% -12px)",
            "calc(50%-12px)",
            "calc(10px * 2px)",
            "calc(1rem + 50%)",
            "calc(2 + 3)",
            "(10px)",
            "min(10px, 50%)",
            "min(10%, 20%)",
            "calc(1% / 0)",
            "calc(50% + 1px / 0)",
            "1.px",
            "10px 0 5px",
        ] {
            assert_eq!(translate(refused, false), None, "{refused}");
        }
        assert_eq!(translate("0 0 5%", true), None);
        assert_eq!(translate("0 0 calc(0% + 1px)", true), None);
    }

    #[test]
    fn translate_with_root_resolves_rem_and_calc() {
        let four = |x, y, px, py| Some(Value::four(x, y, px, py));
        assert_eq!(
            translate_with_root_info("1rem 0px", true, Some(16.0)),
            Some((Value::four(16.0, 0.0, 0.0, 0.0), true))
        );
        assert_eq!(
            translate_with_root("calc(1rem - 4px) 0px", true, Some(16.0)),
            four(12.0, 0.0, 0.0, 0.0)
        );
        assert_eq!(
            translate_with_root("calc(1rem - 4px) 0px", true, Some(24.0)),
            four(20.0, 0.0, 0.0, 0.0)
        );
        assert_eq!(
            translate_with_root_info("calc(min(1rem, 2rem) - 4px) 0px", true, Some(16.0)),
            Some((Value::four(12.0, 0.0, 0.0, 0.0), true))
        );
        assert_eq!(
            translate_with_root_info("calc(min(1rem, 2rem) - 4px) 0px", true, Some(24.0)),
            Some((Value::four(20.0, 0.0, 0.0, 0.0), true))
        );
        assert_eq!(
            translate_with_root("calc(1048576rem - 16777217px) 0px", true, Some(16.0)),
            four(-1.0, 0.0, 0.0, 0.0)
        );
        assert_eq!(
            translate_with_root_info("calc(1rem - 1rem) 4px", true, Some(16.0)),
            Some((Value::four(0.0, 4.0, 0.0, 0.0), false))
        );
        assert_eq!(
            translate_with_root("calc(50% + 1rem - 4px) -0.5rem 2rem", true, Some(20.0)),
            four(16.0, -10.0, 50.0, 0.0)
        );
        assert_eq!(
            translate_with_root("10px 20px", true, None),
            four(10.0, 20.0, 0.0, 0.0)
        );
        assert_eq!(
            translate_with_root("/*a*/calc(1rem)/*b*/ 0", true, Some(16.0)),
            four(16.0, 0.0, 0.0, 0.0)
        );
        // CSS escapes and EOF-closed math functions match `exact-kernel` and browsers.
        assert_eq!(
            translate_with_root_info("calc(1r\\65m - 4px) 0px", true, Some(16.0)),
            Some((Value::four(12.0, 0.0, 0.0, 0.0), true))
        );
        assert_eq!(
            translate_with_root_info("c\\61lc(1r\\65 m - 4p\\78)", true, Some(24.0)),
            Some((Value::four(20.0, 0.0, 0.0, 0.0), true))
        );
        assert_eq!(
            translate_with_root_info("calc(1rem - 4px", true, Some(16.0)),
            Some((Value::four(12.0, 0.0, 0.0, 0.0), true))
        );
        assert_eq!(
            translate_with_root_info("clamp(n\\6fne, 1rem, 2rem", true, Some(24.0)),
            Some((Value::four(24.0, 0.0, 0.0, 0.0), true))
        );
        assert_eq!(
            translate_with_root("calc(1px / 0) 0px", true, Some(16.0)),
            four(LARGEST_CALC_PX, 0.0, 0.0, 0.0)
        );
        assert_eq!(
            translate_with_root("calc(1rem + 1px / 0)", true, Some(16.0)),
            None
        );
        assert_eq!(
            translate_with_root("2e37rem 1rem", true, Some(24.0)),
            four(f64::from(f32::MAX), 24.0, 0.0, 0.0)
        );
        assert_eq!(
            translate_with_root("-2e37rem 1rem", true, Some(24.0)),
            four(-f64::from(f32::MAX), 24.0, 0.0, 0.0)
        );
        assert_eq!(
            translate_with_root("calc(1rem - 4px))", true, Some(16.0)),
            None
        );
        // Drag-bound `<length-percentage>` parsing keeps full f64 precision (no f32
        // rounding on lone-px calc()) so equal bounds like `calc(0.1px) 0.1px` stay valid.
        assert_eq!(parse_length_percentage("calc(0.1px)"), Some((0.1, 0.0)));
        assert_eq!(parse_length_percentage("0.1px"), Some((0.1, 0.0)));
        assert_eq!(parse_length_percentage("calc(1px / 0)"), None);
        let bounds = crate::TransformDragBounds::parse("calc(0.1px) 0.1px")
            .expect("equal calc and literal bounds must parse");
        assert_eq!(bounds.min.px(), 0.1);
        assert_eq!(bounds.max.px(), 0.1);
        assert_eq!(translate_with_root("1rem", true, None), None);
        assert_eq!(translate_with_root("1rem", true, Some(0.0)), None);
        assert_eq!(translate_with_root("1rem", true, Some(-16.0)), None);
        assert_eq!(translate_with_root("1rem", true, Some(f64::NAN)), None);
        for refused in [
            "min(1rem, 20px)",
            "clamp(8px, 1rem, 24px)",
            "min(calc(1rem + 0px), 2rem)",
            "1.rem",
            "10",
            "1e-400",
            "1e38rem",
            "0 0 calc(0% + 1rem)",
            "0 0 calc(0% + 1px)",
            "1💡",
        ] {
            assert_eq!(
                translate_with_root(refused, true, Some(16.0)),
                None,
                "{refused}"
            );
        }
    }

    #[test]
    fn translate_with_env_resolves_viewport_units_and_flags() {
        let vp = Some((400.0, 200.0));
        assert_eq!(
            translate_with_env_info("0 50vh", true, Some(16.0), vp),
            Some((Value::four(0.0, 100.0, 0.0, 0.0), READS_VIEWPORT))
        );
        assert_eq!(
            translate_with_env_info("50svw 25dvh", true, Some(16.0), vp),
            Some((Value::four(200.0, 50.0, 0.0, 0.0), READS_VIEWPORT))
        );
        assert_eq!(
            translate_with_env_info("10vmin 10vmax", true, Some(16.0), vp),
            Some((Value::four(20.0, 40.0, 0.0, 0.0), READS_VIEWPORT))
        );
        assert_eq!(
            translate_with_env_info("1rem 50vh", true, Some(16.0), vp),
            Some((
                Value::four(16.0, 100.0, 0.0, 0.0),
                READS_REM | READS_VIEWPORT
            ))
        );
        assert_eq!(
            translate_with_env_info("calc(50svh - 25%) calc(10lvw + 50%)", true, Some(16.0), vp),
            Some((Value::four(100.0, 40.0, -25.0, 50.0), READS_VIEWPORT))
        );
        assert_eq!(
            translate_with_env_info(
                "min(10vh, 20vh) clamp(none, 50vh, 20vh)",
                true,
                Some(16.0),
                vp
            ),
            Some((Value::four(20.0, 40.0, 0.0, 0.0), READS_VIEWPORT))
        );
        // Zero viewport terms collapse and do not set READS_VIEWPORT.
        assert_eq!(
            translate_with_env_info("0vw calc(10vh - 10vh + 25%)", true, Some(16.0), vp),
            Some((Value::four(0.0, 0.0, 0.0, 25.0), 0))
        );
        // Keyframes (`translate`) and missing/invalid viewports refuse viewport units.
        assert_eq!(translate("0 50vh", false), None);
        assert_eq!(
            translate_with_env_info("0 50vh", true, Some(16.0), None),
            None
        );
        assert_eq!(
            translate_with_env_info("0 50vh", true, Some(16.0), Some((-1.0, 200.0))),
            None
        );
        assert_eq!(
            translate_with_env_info("0 50vh", true, Some(16.0), Some((f64::NAN, 200.0))),
            None
        );
        for refused in [
            "50cqw",
            "calc(50vh - 12px)",
            "calc(50vh + 0px)",
            "calc(50vh + 1rem)",
            "calc(10vw + 20vh)",
            "min(10vh, 20vw)",
            "calc(1vh / 0)",
            "1e39vh",
            "0 0 50vh",
            "0 0 calc(50vh)",
        ] {
            assert_eq!(
                translate_with_env_info(refused, true, Some(16.0), vp),
                None,
                "{refused}"
            );
        }
    }
}
