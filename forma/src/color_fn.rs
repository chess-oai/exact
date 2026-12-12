//! CSS's colour functions over literals, dials and tokens (CSS Color 4
//! and 5): absolute (`rgb()`, `oklch()`, `color()` …), relative (`from`),
//! and `color-mix()`, with `calc()` typed as CSS types it.

use crate::css::Item;
use crate::fold::{color_item, fail, per_side, FoldError, Folded, Half, Named, Names};
use exact_color::{Interpolation, MixSpace, Parsed, Space, Wide};

/// A typed calc value (CSS Values 4 §10.9): a number, an angle in degrees,
/// or a percentage not yet resolved.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Num {
    N(f64),
    Angle(f64),
    Pct(f64),
}

/// What a component slot takes.
#[derive(Debug, Clone, Copy)]
enum Slot {
    /// A number, or a percentage of this reference.
    Channel(f64),
    /// A number or an angle, in degrees.
    Hue,
    /// A percentage, as in `color-mix()`.
    Percentage,
}

fn syntax(message: impl Into<String>) -> FoldError {
    FoldError {
        id: "forma-syntax",
        message: message.into(),
    }
}

/// A relative colour's channel keywords and their values.
struct Channels<'a> {
    names: [&'a str; 3],
    values: [f64; 3],
    /// A powerless channel (CSS Color 4 §4.4: an achromatic colour's hue),
    /// which a further fold would need to carry as missing.
    missing: [bool; 3],
    alpha: Option<f64>,
}

const NO_CHANNELS: Channels<'static> = Channels {
    names: ["", "", ""],
    values: [0.0; 3],
    missing: [false; 3],
    alpha: None,
};

impl Channels<'_> {
    fn get(&self, word: &str) -> Option<Result<f64, FoldError>> {
        if word.eq_ignore_ascii_case("alpha") {
            return self.alpha.map(Ok);
        }
        let i = self
            .names
            .iter()
            .position(|n| !n.is_empty() && n.eq_ignore_ascii_case(word))?;
        if self.missing[i] {
            return Some(Err(syntax(format!(
                "`{word}` is missing (powerless) in an achromatic colour, which is not folded yet; write its value"
            ))));
        }
        Some(Ok(self.values[i]))
    }
}

fn is_math(f: &str) -> bool {
    matches!(f, "calc" | "min" | "max" | "clamp" | "")
}

/// One component, typed for its slot, as a number (degrees for a hue, a
/// percentage's number for a percentage slot).
fn component(
    item: &Item,
    slot: Slot,
    ch: &Channels,
    names: &mut dyn Names,
) -> Result<f64, FoldError> {
    let v = match (typed(item, slot, ch, names)?, slot) {
        (Num::Pct(p), Slot::Channel(reference)) => p / 100.0 * reference,
        (Num::N(v) | Num::Angle(v) | Num::Pct(v), _) => v,
    };
    finite(v)
}

/// One component checked against its slot, a percentage in a channel left
/// one.
fn typed(item: &Item, slot: Slot, ch: &Channels, names: &mut dyn Names) -> Result<Num, FoldError> {
    let value = operand(item, ch, names)?;
    match (value, slot) {
        (Num::N(v), Slot::Channel(_) | Slot::Hue)
        | (Num::Angle(v), Slot::Hue)
        | (Num::Pct(v), Slot::Channel(_) | Slot::Percentage) => finite(v).map(|_| value),
        (Num::Angle(_), _) => Err(syntax("an angle where a colour takes a number")),
        (Num::Pct(_), _) => Err(syntax(
            "a percentage where a hue takes a number or an angle",
        )),
        (Num::N(_), Slot::Percentage) => {
            Err(syntax("a number where `color-mix()` takes a percentage"))
        }
    }
}

fn finite(v: f64) -> Result<f64, FoldError> {
    match v.is_finite() {
        true => Ok(v),
        false => Err(syntax("a component that is not finite")),
    }
}

/// One component of an absolute colour as `exact_color::parse` is to read
/// it. A literal keeps the unit it was written in, so the parser makes the
/// one conversion it makes of the same literal in a value built at run time
/// (LLP 1095 D10); a dial or a `calc()` is its typed value.
fn written(item: &Item, slot: Slot, names: &mut dyn Names) -> Result<(f64, Unit), FoldError> {
    if let (Item::Dim(n, unit), Slot::Hue) = (item, slot) {
        let unit = [Unit::Deg, Unit::Grad, Unit::Rad, Unit::Turn]
            .into_iter()
            .find(|u| u.suffix() == unit);
        if let Some(unit) = unit {
            // Typed too, so its degrees, which the parser makes, are finite.
            typed(item, slot, &NO_CHANNELS, names)?;
            return Ok((*n, unit));
        }
    }
    Ok(match typed(item, slot, &NO_CHANNELS, names)? {
        Num::N(v) => (v, Unit::Number),
        Num::Pct(p) => (p, Unit::Percent),
        Num::Angle(d) => (d, Unit::Deg),
    })
}

/// A component's unit, as `written` keeps it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Unit {
    Number,
    Percent,
    Deg,
    Grad,
    Rad,
    Turn,
}

impl Unit {
    fn suffix(self) -> &'static str {
        match self {
            Unit::Number => "",
            Unit::Percent => "%",
            Unit::Deg => "deg",
            Unit::Grad => "grad",
            Unit::Rad => "rad",
            Unit::Turn => "turn",
        }
    }
}

/// A number and its unit, as `written` gives them.
fn show((v, unit): (f64, Unit)) -> String {
    format!("{}{}", exact_num::js(v), unit.suffix())
}

/// A legacy colour function as the build hands it to `exact_color::parse`
/// (`written`'s components): what the plan carries for a colour whose
/// bytes are not its value (`Half::Written`). Numbers, not text, so a
/// `Half` stays `Copy` and no larger: every level of a fold holds several,
/// and `MAX_REFERENCE_DEPTH` levels must fit a thread's stack.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Written {
    function: Function,
    /// The three channels and the alpha, each in its `units` entry.
    values: [f64; 4],
    units: [Unit; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Function {
    Rgb,
    Hsl,
    Hwb,
}

impl Written {
    fn new(name: &str, parts: [(f64, Unit); 4]) -> Option<Written> {
        let function = match name {
            "rgb" | "rgba" => Function::Rgb,
            "hsl" | "hsla" => Function::Hsl,
            "hwb" => Function::Hwb,
            _ => return None,
        };
        Some(Written {
            function,
            values: parts.map(|(v, _)| v),
            units: parts.map(|(_, u)| u),
        })
    }

    /// `hsl(120 0% 100%)`, `rgb(0 136 255 / 0.12)`.
    pub fn css(&self) -> String {
        let name = match self.function {
            Function::Rgb => "rgb",
            Function::Hsl => "hsl",
            Function::Hwb => "hwb",
        };
        let [a, b, c, alpha] = std::array::from_fn(|i| show((self.values[i], self.units[i])));
        let alpha = match (self.values[3], self.units[3]) {
            (1.0, Unit::Number) => String::new(),
            _ => format!(" / {alpha}"),
        };
        format!("{name}({a} {b} {c}{alpha})")
    }
}

/// One operand, typed; a percentage stays one until its slot resolves it
/// (CSS Values 4 §10.9), so `calc(10 + 50%)` is a sum of two types.
fn operand(item: &Item, ch: &Channels, names: &mut dyn Names) -> Result<Num, FoldError> {
    Ok(match item {
        Item::Number(n) => Num::N(*n),
        Item::Percent(p) => Num::Pct(*p),
        Item::Dim(n, unit) => match unit.as_str() {
            "deg" => Num::Angle(*n),
            "grad" => Num::Angle(n * 0.9),
            "rad" => Num::Angle(n.to_degrees()),
            "turn" => Num::Angle(n * 360.0),
            _ => return Err(syntax(format!("`{n}{unit}`: a length in a colour"))),
        },
        Item::Ident(w) if w.eq_ignore_ascii_case("none") => {
            return fail(
                "forma-syntax",
                "a missing component (`none`) is not folded yet; write its value",
            )
        }
        Item::Ident(w) => match ch.get(w) {
            Some(v) => Num::N(v?),
            None => match names.named(w)? {
                Named::Number(n) => Num::N(n),
                _ => return fail("forma-kind", format!("`{w}` is not a number here")),
            },
        },
        Item::Func(f, args, _) if is_math(f) => math(f, args, ch, names)?,
        _ => return Err(syntax("not a number")),
    })
}

/// `calc()`, `min()`, `max()`, `clamp()` or a group.
fn math(
    f: &str,
    args: &[Vec<Item>],
    ch: &Channels,
    names: &mut dyn Names,
) -> Result<Num, FoldError> {
    let mut each = Vec::new();
    for arg in args {
        each.push(sum(arg, ch, names)?);
    }
    let same = each
        .windows(2)
        .all(|w| std::mem::discriminant(&w[0]) == std::mem::discriminant(&w[1]));
    if !same {
        return Err(syntax(format!("`{f}()` over values of different types")));
    }
    let v = |n: &Num| match *n {
        Num::N(v) | Num::Angle(v) | Num::Pct(v) => v,
    };
    let pick = |x: f64| match each[0] {
        Num::N(_) => Num::N(x),
        Num::Angle(_) => Num::Angle(x),
        Num::Pct(_) => Num::Pct(x),
    };
    match (f, each.as_slice()) {
        ("calc" | "", [one]) => Ok(*one),
        ("min", [_, ..]) => Ok(pick(each.iter().map(v).fold(f64::INFINITY, f64::min))),
        ("max", [_, ..]) => Ok(pick(each.iter().map(v).fold(f64::NEG_INFINITY, f64::max))),
        ("clamp", [lo, x, hi]) => Ok(pick(v(x).min(v(hi)).max(v(lo)))),
        _ => Err(syntax(format!("`{f}()` has the wrong number of arguments"))),
    }
}

/// Terms joined by `+` and `-`, each factors joined by `*` and `/`: a sum
/// takes one type, a product a number on one side, a quotient a number
/// below.
fn sum(items: &[Item], ch: &Channels, names: &mut dyn Names) -> Result<Num, FoldError> {
    let missing = || syntax("an operator without an operand");
    let mut total: Option<Num> = None;
    let mut sign = 1.0;
    let (mut term, mut pending): (Option<Num>, Option<char>) = (None, None);
    let add = |total: Option<Num>, sign: f64, t: Num| -> Result<Num, FoldError> {
        let t = scale(t, sign);
        match (total, t) {
            (None, t) => Ok(t),
            (Some(Num::N(a)), Num::N(b)) => Ok(Num::N(a + b)),
            (Some(Num::Angle(a)), Num::Angle(b)) => Ok(Num::Angle(a + b)),
            (Some(Num::Pct(a)), Num::Pct(b)) => Ok(Num::Pct(a + b)),
            _ => Err(syntax("a sum of values of different types")),
        }
    };
    for item in items {
        match item {
            Item::Op(c @ ('+' | '-')) if pending.is_none() => {
                total = Some(add(total, sign, term.take().ok_or_else(missing)?)?);
                sign = if *c == '-' { -1.0 } else { 1.0 };
            }
            Item::Op('*') if term.is_some() && pending.is_none() => pending = Some('*'),
            Item::Slash if term.is_some() && pending.is_none() => pending = Some('/'),
            Item::Op(_) | Item::Slash => return Err(missing()),
            _ => {
                let v = operand(item, ch, names)?;
                term = Some(match (term, pending.take(), v) {
                    (None, None, v) => v,
                    (Some(Num::N(a)), Some('*'), v) => scale(v, a),
                    (Some(t), Some('*'), Num::N(b)) => scale(t, b),
                    (Some(t), Some('/'), Num::N(b)) => scale(t, 1.0 / b),
                    (Some(_), Some(_), _) => {
                        return Err(syntax(
                            "a product needs a number on one side, a quotient a number below",
                        ))
                    }
                    _ => return Err(syntax("two operands without an operator")),
                });
            }
        }
    }
    if pending.is_some() {
        return Err(missing());
    }
    add(total, sign, term.ok_or_else(missing)?)
}

fn scale(n: Num, by: f64) -> Num {
    match n {
        Num::N(v) => Num::N(v * by),
        Num::Angle(v) => Num::Angle(v * by),
        Num::Pct(v) => Num::Pct(v * by),
    }
}

/// A function's space, its channel keywords and slots, and whether its
/// channels are 0–255 (`rgb()`).
fn spec(name: &str) -> Option<(MixSpace, [&'static str; 3], [Slot; 3])> {
    use Slot::{Channel as C, Hue};
    Some(match name {
        "rgb" | "rgba" => (MixSpace::Srgb, ["r", "g", "b"], [C(255.0); 3]),
        "hsl" | "hsla" => (MixSpace::Hsl, ["h", "s", "l"], [Hue, C(100.0), C(100.0)]),
        "hwb" => (MixSpace::Hwb, ["h", "w", "b"], [Hue, C(100.0), C(100.0)]),
        "lab" => (
            MixSpace::Lab,
            ["l", "a", "b"],
            [C(100.0), C(125.0), C(125.0)],
        ),
        "lch" => (MixSpace::Lch, ["l", "c", "h"], [C(100.0), C(150.0), Hue]),
        "oklab" => (MixSpace::Oklab, ["l", "a", "b"], [C(1.0), C(0.4), C(0.4)]),
        "oklch" => (MixSpace::Oklch, ["l", "c", "h"], [C(1.0), C(0.4), Hue]),
        _ => return None,
    })
}

/// `color()`'s space after its leading identifier.
fn color_space(id: &str) -> Option<(MixSpace, [&'static str; 3])> {
    let space = Interpolation::parse(&["in", &id.to_ascii_lowercase()])?
        .0
        .space;
    match space {
        MixSpace::Hsl
        | MixSpace::Hwb
        | MixSpace::Lab
        | MixSpace::Lch
        | MixSpace::Oklab
        | MixSpace::Oklch => None,
        MixSpace::XyzD50 | MixSpace::XyzD65 => Some((space, ["x", "y", "z"])),
        _ => Some((space, ["r", "g", "b"])),
    }
}

/// The three channels and the alpha of a space-separated component list.
fn channels<'i>(
    items: &'i [Item],
    text: &str,
) -> Result<(&'i [Item], Option<&'i Item>), FoldError> {
    let (main, alpha) = match items.iter().position(|i| *i == Item::Slash) {
        Some(at) => match &items[at + 1..] {
            [a] => (&items[..at], Some(a)),
            _ => return Err(syntax(format!("`{text}`: one alpha after `/`"))),
        },
        None => (items, None),
    };
    if main.len() != 3 {
        return Err(syntax(format!(
            "`{text}`: three channels and an optional `/ alpha`"
        )));
    }
    Ok((main, alpha))
}

/// `rgb(…)`, `hsl(…)`, `oklch(…)`, `color(<space> …)`: each component
/// typed for its slot (dials and `calc()` put in), then read by
/// `exact_color` as the kernel reads the literal (`written`). A legacy
/// result keeps its unquantised value for a further fold, and what it was
/// read from.
pub(crate) fn absolute(
    name: &str,
    args: &[Vec<Item>],
    text: &str,
    names: &mut dyn Names,
) -> Result<Folded, FoldError> {
    let not = || fail("forma-kind", format!("`{text}` is not a colour"));
    let (slots, items): ([Slot; 3], Vec<&Item>) = if name == "color" {
        let [arg] = args else { return not() };
        let Some((Item::Ident(id), rest)) = arg.split_first() else {
            return not();
        };
        if hdr_space(id).is_none() && color_space(id).is_none() {
            return fail("forma-syntax", format!("`{id}` is not a `color()` space"));
        }
        ([Slot::Channel(1.0); 3], rest.iter().collect())
    } else {
        let (_, _, slots) = spec(name).ok_or_else(|| syntax(format!("`{name}()`")))?;
        match args {
            [one] => (slots, one.iter().collect()),
            // CSS's legacy comma syntax: rgb() and hsl() only, one item each.
            [a, b, c, rest @ ..]
                if rest.len() <= 1 && matches!(name, "rgb" | "rgba" | "hsl" | "hsla") =>
            {
                let mut all: Vec<&Item> = Vec::new();
                for arg in [a, b, c] {
                    let [one] = arg.as_slice() else { return not() };
                    all.push(one);
                }
                if let [alpha] = rest {
                    let [one] = alpha.as_slice() else {
                        return not();
                    };
                    all.push(&Item::Slash);
                    all.push(one);
                }
                // Typed after calc(): rgb() all numbers or all percentages,
                // hsl() percentages after its hue.
                let mut pct = [false; 3];
                for i in 0..3 {
                    pct[i] = matches!(operand(all[i], &NO_CHANNELS, names)?, Num::Pct(_));
                }
                let legal = if name.starts_with("rgb") {
                    pct == [false; 3] || pct == [true; 3]
                } else {
                    pct[1] && pct[2]
                };
                if !legal {
                    return not();
                }
                (slots, all)
            }
            _ => return not(),
        }
    };
    let owned: Vec<Item> = items.into_iter().cloned().collect();
    let (main, alpha) = channels(&owned, text)?;
    let mut parts = [(0.0, Unit::Number); 4];
    for i in 0..3 {
        parts[i] = written(&main[i], slots[i], names)?;
    }
    parts[3] = match alpha {
        Some(a) => written(a, Slot::Channel(1.0), names)?,
        None => (1.0, Unit::Number),
    };
    // The unquantised colour as written, which a further fold starts from:
    // `hsl()` and `hwb()` in their own components.
    if let Some(written) = Written::new(name, parts) {
        return Half::read(written).map(Folded::One).map_or_else(not, Ok);
    }
    let [a, b, c, alpha] = parts.map(show);
    let canonical = match name {
        "color" => {
            let [Item::Ident(id), ..] = args[0].as_slice() else {
                return not();
            };
            format!("color({id} {a} {b} {c} / {alpha})")
        }
        _ => format!("{name}({a} {b} {c} / {alpha})"),
    };
    match exact_color::parse(&canonical) {
        Some(Parsed::Wide(w)) => Ok(Folded::One(Half::Wide(w))),
        _ => not(),
    }
}

/// `rgb(from X r g b / alpha)`, `oklch(from X l c h)`, `color(from X
/// display-p3 r g b)` … (CSS Color 5 §4): X's channels in the function's
/// space (0–255 for `rgb()`), each component typed for its slot. The result
/// is `Wide` (LLP 1121 D7).
pub(crate) fn relative(
    name: &str,
    args: &[Vec<Item>],
    text: &str,
    names: &mut dyn Names,
) -> Result<Folded, FoldError> {
    let [arg] = args else {
        return fail(
            "forma-syntax",
            format!("`{text}`: a relative colour has no commas"),
        );
    };
    let Some(source) = arg.get(1) else {
        return fail("forma-syntax", format!("`{text}`: `from` takes a colour"));
    };
    let mut rest = &arg[2..];
    let (space, keys, slots) = match spec(name) {
        Some(s) => s,
        None => {
            let Some((Item::Ident(id), tail)) = rest.split_first() else {
                return fail(
                    "forma-syntax",
                    format!("`{text}`: `color(from X <space> …)`"),
                );
            };
            if let Some(hdr) = hdr_space(id) {
                return relative_hdr(hdr, source, tail, text, names);
            }
            let Some((space, keys)) = color_space(id) else {
                return fail("forma-syntax", format!("`{id}` is not a `color()` space"));
            };
            rest = tail;
            (space, keys, [Slot::Channel(1.0); 3])
        }
    };
    let bytes = matches!(name, "rgb" | "rgba");
    let (main, alpha) = channels(rest, text)?;
    let source = color_item(source, names)?;
    per_side(&[&source], text, |s| {
        let src = s[0].wide();
        let mut values = space.components(&src);
        if bytes {
            values = values.map(|v| v * 255.0);
        }
        let polar = [
            matches!(space, MixSpace::Hsl | MixSpace::Hwb),
            false,
            matches!(space, MixSpace::Lch | MixSpace::Oklch),
        ];
        let rgb = MixSpace::Srgb.components(&src);
        // CSS Color 4's thresholds: an hsl or hwb grey, a chroma under
        // 0.0015 in lch, under 0.000004 in oklch (§9.3, §9.5). A hue
        // written in the space is the source's own, gray or not (§4.4.1).
        let gray = space.own() != src.space
            && match space {
                MixSpace::Hsl | MixSpace::Hwb => {
                    rgb[0].max(rgb[1]).max(rgb[2]) - rgb[0].min(rgb[1]).min(rgb[2]) < 1e-6
                }
                MixSpace::Lch => values[1].abs() < 0.0015,
                _ => values[1].abs() < 0.000_004,
            };
        let ch = Channels {
            names: keys,
            values,
            missing: polar.map(|p| p && gray),
            alpha: Some(src.alpha),
        };
        let mut c = [0.0; 3];
        for i in 0..3 {
            c[i] = component(&main[i], slots[i], &ch, names)?;
        }
        let a = match alpha {
            Some(a) => component(a, Slot::Channel(1.0), &ch, names)?,
            None => src.alpha,
        };
        if bytes {
            c = c.map(|v| v / 255.0);
        }
        Ok(Half::Wide(space.colour(c, a)))
    })
}

/// A Rec. 2100 space `color()` names, which no interpolation method does.
fn hdr_space(id: &str) -> Option<Space> {
    match id.to_ascii_lowercase().as_str() {
        "rec2100-pq" => Some(Space::Rec2100Pq),
        "rec2100-hlg" => Some(Space::Rec2100Hlg),
        "rec2100-linear" => Some(Space::Rec2100Linear),
        _ => None,
    }
}

/// `color(from X rec2100-pq r g b)`: X's channels in the HDR space.
fn relative_hdr(
    space: Space,
    source: &Item,
    rest: &[Item],
    text: &str,
    names: &mut dyn Names,
) -> Result<Folded, FoldError> {
    let (main, alpha) = channels(rest, text)?;
    let source = color_item(source, names)?;
    per_side(&[&source], text, |s| {
        let src = s[0].wide();
        let values = if src.space == space {
            src.c
        } else {
            exact_color::rec2100_from_linear_srgb(space, src.linear_srgb()).unwrap_or(src.c)
        };
        let ch = Channels {
            names: ["r", "g", "b"],
            values,
            missing: [false; 3],
            alpha: Some(src.alpha),
        };
        let mut c = [0.0; 3];
        for i in 0..3 {
            c[i] = component(&main[i], Slot::Channel(1.0), &ch, names)?;
        }
        let a = match alpha {
            Some(a) => component(a, Slot::Channel(1.0), &ch, names)?,
            None => src.alpha,
        };
        Ok(Half::Wide(Wide {
            space,
            c,
            alpha: a.clamp(0.0, 1.0),
            missing: [false; 4],
        }))
    })
}

/// `color-mix([in <space>,] a [p], b [q], …)` (CSS Color 5 §2): the method
/// is optional (oklab); one or more colours, each side of a pair mixed
/// apart, by `exact_color::color_mix`, which a mix made at run time calls
/// too; the result is `Wide` in the mix's space even in sRGB (LLP 1121 D7).
pub(crate) fn mix(
    args: &[Vec<Item>],
    text: &str,
    names: &mut dyn Names,
) -> Result<Folded, FoldError> {
    let shape = "`color-mix([in <space>,] <colour> [<percentage>], …)`";
    let explicit = matches!(args.first().and_then(|a| a.first()), Some(Item::Ident(w)) if w.eq_ignore_ascii_case("in"));
    let (how, colours) = match args.split_first() {
        Some((first, rest)) if explicit => {
            let words: Vec<String> = first
                .iter()
                .map(|i| match i {
                    Item::Ident(w) => Ok(w.to_ascii_lowercase()),
                    _ => Err(syntax(shape)),
                })
                .collect::<Result<_, _>>()?;
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            let Some((how, _)) = Interpolation::parse(&words).filter(|(_, n)| *n == words.len())
            else {
                return fail("forma-syntax", shape);
            };
            (how, rest)
        }
        _ => (Interpolation::OKLAB, args),
    };
    if colours.is_empty() {
        return fail(
            "forma-syntax",
            format!("`{text}`: {shape} takes at least one colour"),
        );
    }
    let mut folded = Vec::new();
    let mut given = Vec::new();
    for arg in colours {
        let (color, pct): (Vec<&Item>, Vec<&Item>) = arg.iter().partition(|i| {
            !matches!(i, Item::Percent(_)) && !matches!(i, Item::Func(f, ..) if is_math(f))
        });
        let [color] = color.as_slice() else {
            return fail("forma-syntax", shape);
        };
        let pct = match pct.as_slice() {
            [] => None,
            [p] => Some(component(p, Slot::Percentage, &NO_CHANNELS, names)?),
            _ => return fail("forma-syntax", shape),
        };
        if pct.is_some_and(|p| !(0.0..=100.0).contains(&p)) {
            return fail("forma-syntax", format!("`{text}`: percentages are 0–100%"));
        }
        folded.push(color_item(color, names)?);
        given.push(pct);
    }
    let refs: Vec<&Folded> = folded.iter().collect();
    per_side(&refs, text, |s| {
        let colours: Vec<(Wide, Option<f64>)> =
            s.iter().zip(&given).map(|(h, &p)| (h.wide(), p)).collect();
        // Percentages and `none` are refused above: `color_mix` gives none
        // here only for a mix past f64's range.
        exact_color::color_mix(how, &colours)
            .map(Half::Wide)
            .ok_or_else(|| syntax(format!("`{text}`: a mix with no value, past f64's range")))
    })
}
