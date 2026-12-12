//! @ref LLP 1095 D10 — a `color-mix()` in a value built at run time. No
//! row's grammar reads one; after a row refuses such a value, the runner has
//! [`resolve`] make each mix with `exact_color::color_mix`, the function the
//! build folds a mix with, and write it as the build writes a folded mix, so
//! the row reads the same colour the same mix written in the source gives.
//!
//! An operand is a colour, a `light-dark()` of two (whose halves name no
//! token, LLP 1095 D1), another mix, or a colour token of the bound theme
//! (LLP 1095 D4), read in the theme's app tuple and recorded as a row's read
//! is, so the runner sets the row again when the token or the tuple changes.
//! A pair is mixed side by side into a `light-dark()`, which each node shows
//! in its own scheme. A platform colour (a role the design does not
//! override, or one drawn in the accent (`AccentColor`, `LinkText`,
//! `-exact-link`), which follows an authored `accent-color`, a token standing
//! for one, or a `-exact-platform-color()`) is refused by name: a mix made
//! here could not follow it when the platform changes it.

use super::{roles, theme};
use cssparser::{ParseError, Parser, Token};
use exact_color::{Interpolation, Parsed, Wide};

/// What [`resolve`] made of a value.
#[derive(Debug, Clone, PartialEq)]
pub enum Resolved {
    /// The value with each mix written as its colour.
    Made(String),
    /// A mix names a platform colour ([`PLATFORM_OPERAND`]).
    Platform,
    /// The value holds no mix, or one that is not made here.
    Unmade,
}

/// Why a row refused a mix [`resolve`] found [`Resolved::Platform`].
pub const PLATFORM_OPERAND: &str = "color-mix() built at run time takes no platform colour (a role, a token that stands for one, or -exact-platform-color()), whose changes a mix made once could not follow";

/// How deep functions, blocks and mixes may nest in a value read here.
const MAX_DEPTH: u8 = 16;

/// `text` with each `color-mix()` outside a string, a `url()`, a `var()` and
/// a `-exact-platform-color()` written as the colour it makes.
pub fn resolve(text: &str) -> Resolved {
    let mut p = Parser::new(text);
    let mut out = Out {
        text: String::new(),
        from: p.position(),
        made: false,
        failed: None,
    };
    scan(&mut p, &mut out, 0, None, false);
    match (out.failed, out.made) {
        (Some(Fail::Platform), _) => Resolved::Platform,
        (Some(Fail::Unmade), _) | (None, false) => Resolved::Unmade,
        (None, true) => Resolved::Made(out.text + p.slice_from(out.from)),
    }
}

/// The value as written so far.
struct Out {
    text: String,
    /// Where the text not yet copied starts.
    from: cssparser::SourcePosition,
    /// A mix was written.
    made: bool,
    /// Why a mix was not made; the first platform colour outranks the rest.
    failed: Option<Fail>,
}

impl Out {
    fn fail(&mut self, why: Fail) {
        if self.failed != Some(Fail::Platform) {
            self.failed = Some(why);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Fail {
    Platform,
    Unmade,
}

/// A colour, or the two sides of a `light-dark()`.
#[derive(Debug, Clone, Copy)]
enum Value {
    One(Wide),
    Pair(Wide, Wide),
}

impl Value {
    fn side(self, dark: bool) -> Wide {
        match self {
            Value::One(w) => w,
            Value::Pair(light, dark_side) => match dark {
                false => light,
                true => dark_side,
            },
        }
    }

    /// As the build writes a folded colour (`exact_forma`'s `Folded::css`).
    fn css(self) -> String {
        match self {
            Value::One(w) => w.css(),
            Value::Pair(l, d) => format!("light-dark({}, {})", l.css(), d.css()),
        }
    }
}

/// Copies a block's tokens, writing each mix found. `side` is the arm of an
/// enclosing `light-dark()` (`Some(true)` its dark one), where a mix that
/// makes a pair is that arm's side of it; `arms` says this block is that
/// `light-dark()`'s own, whose comma starts the dark arm.
fn scan(p: &mut Parser, out: &mut Out, depth: u8, mut side: Option<bool>, arms: bool) {
    debug_assert!(!arms || side.is_some());
    loop {
        let start = p.position();
        let function = match p.next_including_whitespace_and_comments() {
            Ok(Token::Comma) if arms => {
                side = Some(true);
                continue;
            }
            Ok(Token::Function(name)) => Some(name.to_ascii_lowercase()),
            Ok(Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock) => {
                None
            }
            Ok(_) => continue,
            Err(_) => return,
        };
        if depth >= MAX_DEPTH {
            out.fail(Fail::Unmade);
            return;
        }
        let made = p.parse_nested_block(|p| {
            Ok::<_, ParseError<()>>(match function.as_deref() {
                Some("color-mix") => {
                    let made = mix(p, depth + 1);
                    Some(drained(p, made))
                }
                Some("url" | "var" | "-exact-platform-color") => drained(p, None),
                Some("light-dark") => {
                    scan(p, out, depth + 1, Some(false), true);
                    None
                }
                _ => {
                    scan(p, out, depth + 1, side, false);
                    None
                }
            })
        });
        match made {
            Ok(None) => {}
            Ok(Some(Ok(value))) => {
                let css = match (side, value) {
                    (Some(dark), Value::Pair(..)) => value.side(dark).css(),
                    _ => value.css(),
                };
                out.text.push_str(p.slice(out.from..start));
                out.text.push_str(&css);
                out.from = p.position();
                out.made = true;
            }
            Ok(Some(Err(why))) => out.fail(why),
            Err(_) => out.fail(Fail::Unmade),
        }
    }
}

/// Record a failure, letting a platform colour outrank `Unmade`.
fn record_fail(failed: &mut Option<Fail>, why: Fail) {
    if *failed != Some(Fail::Platform) {
        *failed = Some(why);
    }
}

/// A `color-mix()`'s arguments: an optional `in <space> [<method> hue]`,
/// then colours, each with an optional percentage; mixed side by side when
/// one is a pair. Reads every operand even after a failure so a platform
/// colour later in the argument list still reports [`Fail::Platform`].
fn mix(p: &mut Parser, depth: u8) -> Result<Value, Fail> {
    let mut how = None;
    let mut colours: Vec<(Value, Option<f64>)> = Vec::new();
    let mut failed = None;
    loop {
        let (got, more) = part(p, depth, true);
        match got {
            Ok(Part::Method(words)) if how.is_none() && colours.is_empty() && failed.is_none() => {
                match Interpolation::parse(&words) {
                    Some((method, taken)) if taken == words.len() => how = Some(method),
                    _ => record_fail(&mut failed, Fail::Unmade),
                }
            }
            Ok(Part::Method(_)) => record_fail(&mut failed, Fail::Unmade),
            Ok(Part::Colour(value, pct)) => {
                if failed.is_none() {
                    colours.push((value, pct));
                }
            }
            Err(why) => record_fail(&mut failed, why),
        }
        if !more {
            break;
        }
    }
    if let Some(why) = failed {
        return Err(why);
    }
    let how = how.unwrap_or(Interpolation::OKLAB);
    let side = |dark: bool| {
        let sides: Vec<(Wide, Option<f64>)> = colours
            .iter()
            .map(|&(v, pct)| (v.side(dark), pct))
            .collect();
        exact_color::color_mix(how, &sides).ok_or(Fail::Unmade)
    };
    match colours.iter().any(|(v, _)| matches!(v, Value::Pair(..))) {
        false => side(false).map(Value::One),
        true => Ok(Value::Pair(side(false)?, side(true)?)),
    }
}

/// One comma-separated argument of a mix.
enum Part<'i> {
    /// Words alone: the interpolation method.
    Method(Vec<&'i str>),
    /// A colour and its percentage.
    Colour(Value, Option<f64>),
}

/// The argument up to the next comma, and whether there was one (it is
/// read). `names` says whether a word may be a token: not in a
/// `light-dark()` half.
fn part<'i>(p: &mut Parser<'i>, depth: u8, names: bool) -> (Result<Part<'i>, Fail>, bool) {
    let (mut words, mut colour, mut pct) = (Vec::<&'i str>::new(), None, None);
    let mut failed = None;
    // Where the last word starts and ends: a dotted token name
    // (`surface.card`) is identifiers and `.`s with nothing between them.
    let mut word = None;
    let more = loop {
        let start = p.position();
        let item = match p.next_including_whitespace_and_comments() {
            Ok(Token::Comma) => break true,
            Err(_) => break false,
            Ok(Token::WhiteSpace(_) | Token::Comment(_)) => continue,
            Ok(Token::Ident(_) | Token::Delim('.')) => {
                let from = match word {
                    Some((from, end)) if end == start => {
                        words.pop();
                        from
                    }
                    _ => start,
                };
                words.push(p.slice_from(from));
                word = Some((from, p.position()));
                continue;
            }
            Ok(Token::Percentage { .. }) => {
                let parsed = p
                    .slice_from(start)
                    .strip_suffix('%')
                    .and_then(|n| exact_num::parse_f64(n).ok());
                match parsed {
                    Some(value) if pct.replace(value).is_none() => {}
                    _ => record_fail(&mut failed, Fail::Unmade),
                }
                continue;
            }
            Ok(Token::Hash(_) | Token::IDHash(_)) => literal(p.slice_from(start)),
            Ok(Token::Function(name)) => {
                let name = name.to_ascii_lowercase();
                if depth >= MAX_DEPTH {
                    let _ = p.parse_nested_block(|p| {
                        drained(p, ());
                        Ok::<_, ParseError<()>>(())
                    });
                    Err(Fail::Unmade)
                } else {
                    let inner = p.parse_nested_block(|p| {
                        let made = match name.as_str() {
                            "color-mix" => Some(mix(p, depth + 1)),
                            "light-dark" => Some(light_dark(p, depth + 1)),
                            "-exact-platform-color" => Some(Err(Fail::Platform)),
                            _ => None,
                        };
                        Ok::<_, ParseError<()>>(drained(p, made))
                    });
                    match inner {
                        Ok(Some(value)) => value,
                        Ok(None) => literal(p.slice_from(start)),
                        Err(_) => Err(Fail::Unmade),
                    }
                }
            }
            Ok(_) => Err(Fail::Unmade),
        };
        match item {
            Ok(value) => {
                if colour.replace(value).is_some() {
                    record_fail(&mut failed, Fail::Unmade);
                }
            }
            Err(why) => record_fail(&mut failed, why),
        }
    };
    if failed == Some(Fail::Platform) {
        return (Err(Fail::Platform), more);
    }
    if failed.is_some() {
        if let [word] = words.as_slice() {
            if let Err(Fail::Platform) = named(word, names) {
                return (Err(Fail::Platform), more);
            }
        }
        return (Err(Fail::Unmade), more);
    }
    let part = match (colour, words.as_slice()) {
        (None, [first, ..]) if first.eq_ignore_ascii_case("in") && pct.is_none() => {
            Ok(Part::Method(words))
        }
        (None, [word]) => named(word, names).map(|c| Part::Colour(c, pct)),
        (Some(value), []) => Ok(Part::Colour(value, pct)),
        _ => Err(Fail::Unmade),
    };
    (part, more)
}

/// `light-dark(a, b)` inside a mix: each half a colour or a mix, never a
/// token; a half that is a pair is its own scheme's side.
fn light_dark(p: &mut Parser, depth: u8) -> Result<Value, Fail> {
    let mut failed = None;
    let (light, more) = part(p, depth, false);
    if let Err(why) = &light {
        record_fail(&mut failed, *why);
    }
    if !more {
        return Err(failed.unwrap_or(Fail::Unmade));
    }
    let (dark, mut rest) = part(p, depth, false);
    if let Err(why) = &dark {
        record_fail(&mut failed, *why);
    }
    while rest {
        let (extra, more) = part(p, depth, false);
        record_fail(&mut failed, extra.err().unwrap_or(Fail::Unmade));
        rest = more;
    }
    if let Some(why) = failed {
        return Err(why);
    }
    match (light, dark) {
        (Ok(Part::Colour(light, None)), Ok(Part::Colour(dark, None))) => {
            Ok(Value::Pair(light.side(false), dark.side(true)))
        }
        _ => Err(Fail::Unmade),
    }
}

/// `made`, with the rest of the block read: a block left unread is an error
/// to `parse_nested_block`, which would hide why a mix was not made.
fn drained<T>(p: &mut Parser, made: T) -> T {
    while p.next_including_whitespace_and_comments().is_ok() {}
    made
}

/// A colour written out: a hash or a colour function, as written (CSS Color
/// 4 §12: a legacy colour unrounded, `hsl()` in its own components).
fn literal(text: &str) -> Result<Value, Fail> {
    colour(exact_color::parse(text))
}

/// A colour parsed, `currentcolor` none here.
fn colour(parsed: Option<Parsed>) -> Result<Value, Fail> {
    match parsed {
        Some(Parsed::Legacy(_, w) | Parsed::Wide(w)) => Ok(Value::One(w)),
        Some(Parsed::Current) | None => Err(Fail::Unmade),
    }
}

/// A word: a token of the bound theme (`names`), a named colour, or a role.
fn named(word: &str, names: bool) -> Result<Value, Fail> {
    if names {
        if let Some(entry) = theme::resolved(word, entry) {
            return entry;
        }
    }
    half(word, exact_color::parse)
}

/// A colour read without the theme by `read`: a platform colour, which is
/// refused, or a colour written out.
fn half(text: &str, read: fn(&str) -> Option<Parsed>) -> Result<Value, Fail> {
    let text = text.trim();
    if roles::role(text).is_some() || text.starts_with("-exact-platform-color(") {
        return Err(Fail::Platform);
    }
    colour(read(text))
}

/// A colour token's text, as the plan carries it: a colour, a `light-dark()`
/// of two, or a platform colour. Read unclamped: a relative colour's
/// components are carried past what its syntax clamps to, and the fold
/// mixed them so (`oklab(from white 1.4 0 0)`, carried as `oklab(1.4 0 0)`).
fn entry(text: &str) -> Result<Value, Fail> {
    let read = exact_color::parse_unclamped;
    match exact_color::light_dark(text.trim()) {
        Some((light, dark)) => match (half(light, read), half(dark, read)) {
            (Ok(l), Ok(d)) => Ok(Value::Pair(l.side(false), d.side(true))),
            (Err(Fail::Platform), _) | (_, Err(Fail::Platform)) => Err(Fail::Platform),
            _ => Err(Fail::Unmade),
        },
        None => half(text, read),
    }
}

#[cfg(test)]
#[path = "color_mix_tests.rs"]
mod tests;
