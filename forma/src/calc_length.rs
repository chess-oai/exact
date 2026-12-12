//! CSS length math over `px` and `rem` for type tokens (`calc()`, `min()`,
//! `max()`, `clamp()`, CSS Values 4 §10; LLP 1121 D3, D6).
//!
//! Pure `px` expressions fold to [`Length::Px`], pure `rem` expressions to
//! [`Length::Rem`], and mixed `px`/`rem` expressions keep a canonical, bounded
//! [`CalcLength`] that every host evaluates against its root font size (16 px
//! default on web/Android, 17 pt default on iOS, scaling with Dynamic Type and
//! browser text size). A two-argument `min(<text style>, <px>)` folds to
//! [`Length::Capped`], matching the kernel's `Unit::TextStyleAtMost`.

use crate::css::{self, Item};
use crate::fold::{fail, FoldError, Named, Names};
use crate::measure::{num, Length};

/// Maximum values (numbers and lengths) in a folded math length, matching
/// `exact_kernel::style::calc::MAX_VALUES` (CSS Values 4 §10.8).
pub const MAX_CALC_VALUES: usize = 32;

/// Maximum nesting depth in a folded math length, matching
/// `exact_kernel::style::calc::MAX_DEPTH` (CSS Values 4 §10.8).
pub const MAX_CALC_DEPTH: usize = 32;

/// CSS `medium` root font size (16 px), used to check that a math font size is
/// positive and to produce a fallback pixel size for DTCG export.
pub(crate) const DEFAULT_ROOT_PX: f64 = 16.0;

/// A canonical CSS length math expression over `px` and `rem`.
#[derive(Debug, Clone, PartialEq)]
pub struct CalcLength {
    /// Nested comparison terms and their non-zero finite coefficients, in written order.
    pub terms: Vec<(CalcTerm, f64)>,
    /// Coefficient of `rem` (`0.0` when absent).
    pub rem: f64,
    /// Constant pixel offset (`0.0` when absent).
    pub px: f64,
}

/// A comparison term inside a [`CalcLength`].
#[derive(Debug, Clone, PartialEq)]
pub enum CalcTerm {
    /// `min(a, b, ...)`, with at least two distinct arguments.
    Min(Vec<CalcLength>),
    /// `max(a, b, ...)`, with at least two distinct arguments.
    Max(Vec<CalcLength>),
    /// `clamp(low, middle, high)`.
    Clamp(Box<[CalcLength; 3]>),
}

impl CalcLength {
    pub(crate) fn px(n: f64) -> Self {
        Self {
            terms: Vec::new(),
            rem: 0.0,
            px: clean_zero(n),
        }
    }

    pub(crate) fn rem(r: f64) -> Self {
        Self {
            terms: Vec::new(),
            rem: clean_zero(r),
            px: 0.0,
        }
    }

    fn term(term: CalcTerm) -> Self {
        Self {
            terms: vec![(term, 1.0)],
            rem: 0.0,
            px: 0.0,
        }
    }

    /// Constant px when neither `rem` nor any comparison term remains.
    pub fn as_px(&self) -> Option<f64> {
        (self.terms.is_empty() && self.rem == 0.0).then_some(self.px)
    }

    /// Pure `rem` when neither `px` nor any comparison term remains.
    pub fn as_rem(&self) -> Option<f64> {
        (self.terms.is_empty() && self.px == 0.0 && self.rem != 0.0).then_some(self.rem)
    }

    fn plus(mut self, other: Self, sign: f64) -> Self {
        for (term, c) in other.terms {
            self.add_term(term, sign * c);
        }
        self.rem = clean_zero(self.rem + sign * other.rem);
        self.px = clean_zero(self.px + sign * other.px);
        self
    }

    fn add_term(&mut self, term: CalcTerm, c: f64) {
        match self.terms.iter_mut().find(|(t, _)| *t == term) {
            Some(entry) => entry.1 = clean_zero(entry.1 + c),
            None => self.terms.push((term, clean_zero(c))),
        }
        self.terms.retain(|(_, c)| *c != 0.0);
    }

    fn times(self, n: f64) -> Self {
        self.scaled(|c| c * n)
    }

    fn over(self, n: f64) -> Self {
        self.scaled(|c| c / n)
    }

    fn scaled(mut self, f: impl Fn(f64) -> f64) -> Self {
        for (_, c) in &mut self.terms {
            *c = clean_zero(f(*c));
        }
        self.terms.retain(|(_, c)| *c != 0.0);
        self.rem = clean_zero(f(self.rem));
        self.px = clean_zero(f(self.px));
        self
    }

    /// Fold `min(...)` or `max(...)`, merging pure-`px` arguments together and
    /// pure-`rem` arguments together (valid because `root_font_size > 0`) at
    /// the position of the first argument of that kind.
    fn pick(args: Vec<Self>, max: bool) -> Self {
        let better = |a: f64, b: f64| if max { a.max(b) } else { a.min(b) };
        let mut out: Vec<Self> = Vec::with_capacity(args.len());
        let mut px_slot: Option<usize> = None;
        let mut rem_slot: Option<usize> = None;
        for a in args {
            if let Some(n) = a.as_px() {
                match px_slot {
                    Some(i) => out[i].px = clean_zero(better(out[i].px, n)),
                    None => {
                        px_slot = Some(out.len());
                        out.push(Self::px(n));
                    }
                }
            } else if let Some(r) = a.as_rem() {
                match rem_slot {
                    Some(i) => out[i].rem = clean_zero(better(out[i].rem, r)),
                    None => {
                        rem_slot = Some(out.len());
                        out.push(Self::rem(r));
                    }
                }
            } else if !out.contains(&a) {
                out.push(a);
            }
        }
        if out.len() == 1 {
            return out.pop().expect("one");
        }
        Self::term(if max {
            CalcTerm::Max(out)
        } else {
            CalcTerm::Min(out)
        })
    }

    fn clamp(lo: Self, mid: Self, hi: Self) -> Self {
        if let (Some(a), Some(b), Some(c)) = (lo.as_px(), mid.as_px(), hi.as_px()) {
            return Self::px(b.min(c).max(a));
        }
        if let (Some(a), Some(b), Some(c)) = (lo.as_rem(), mid.as_rem(), hi.as_rem()) {
            return Self::rem(b.min(c).max(a));
        }
        Self::term(CalcTerm::Clamp(Box::new([lo, mid, hi])))
    }

    fn finite(&self) -> bool {
        self.px.is_finite()
            && self.rem.is_finite()
            && self.terms.iter().all(|(t, c)| {
                c.is_finite()
                    && match t {
                        CalcTerm::Min(a) | CalcTerm::Max(a) => a.iter().all(Self::finite),
                        CalcTerm::Clamp(a) => a.iter().all(Self::finite),
                    }
            })
    }

    /// Number of leaf values `css()` emits, matching `kernel::style::calc::MAX_VALUES`.
    pub fn value_count(&self) -> usize {
        let mut n = 0usize;
        for (term, c) in &self.terms {
            n += term.value_count() + usize::from(*c != 1.0);
        }
        if self.rem != 0.0 {
            n += 1;
        }
        if self.px != 0.0 || (self.terms.is_empty() && self.rem == 0.0) {
            n += 1;
        }
        n
    }

    /// Maximum nesting depth `css()` emits, matching `kernel::style::calc::MAX_DEPTH`.
    pub fn css_depth(&self) -> usize {
        match self.terms.as_slice() {
            [(term, c)] if *c == 1.0 && self.rem == 0.0 && self.px == 0.0 => term.depth(),
            _ => 1 + self.inner_depth(),
        }
    }

    fn inner_depth(&self) -> usize {
        self.terms.iter().map(|(t, _)| t.depth()).max().unwrap_or(0)
    }

    /// Evaluate at `root_px` per CSS Values 4 §10.9; `None` when non-finite.
    pub fn eval(&self, root_px: f64) -> Option<f64> {
        let v = self.eval_inner(root_px);
        if v.is_nan() {
            Some(0.0)
        } else {
            v.is_finite().then_some(v)
        }
    }

    fn eval_inner(&self, root_px: f64) -> f64 {
        let mut out = self.rem * root_px + self.px;
        for (term, c) in &self.terms {
            let v = match term {
                CalcTerm::Min(args) => args
                    .iter()
                    .map(|a| a.eval_inner(root_px))
                    .fold(f64::INFINITY, |m, v| nan_or(m, v, f64::min)),
                CalcTerm::Max(args) => args
                    .iter()
                    .map(|a| a.eval_inner(root_px))
                    .fold(f64::NEG_INFINITY, |m, v| nan_or(m, v, f64::max)),
                CalcTerm::Clamp(args) => {
                    let [lo, mid, hi] = &**args;
                    let (lo, mid, hi) = (
                        lo.eval_inner(root_px),
                        mid.eval_inner(root_px),
                        hi.eval_inner(root_px),
                    );
                    nan_or(nan_or(mid, hi, f64::min), lo, f64::max)
                }
            };
            out += c * v;
        }
        out
    }

    /// Canonical CSS text that both browsers and `exact_kernel::style::calc` parse.
    pub fn css(&self) -> String {
        match self.terms.as_slice() {
            [(term, c)] if *c == 1.0 && self.rem == 0.0 && self.px == 0.0 => term.css(),
            _ => format!("calc({})", self.sum_css()),
        }
    }

    fn sum_css(&self) -> String {
        // Collect signed pieces `(negative, lead_text, follow_text)` so positive
        // pieces can lead sums like `calc(40px - max(10px, 1rem))` cleanly, and a
        // leading negative scaled term emits `-2 * max(...)` instead of `-1 * max(...) * 2`.
        let mut pieces: Vec<(bool, String, String)> = Vec::new();
        for (term, c) in &self.terms {
            let base = term.css();
            let follow = if c.abs() != 1.0 {
                format!("{base} * {}", num(c.abs()))
            } else {
                base.clone()
            };
            let lead = if *c < 0.0 {
                format!("{} * {base}", num(*c))
            } else {
                follow.clone()
            };
            pieces.push((*c < 0.0, lead, follow));
        }
        if self.rem != 0.0 {
            let follow = format!("{}rem", num(self.rem.abs()));
            let lead = format!("{}rem", num(self.rem));
            pieces.push((self.rem < 0.0, lead, follow));
        }
        if self.px != 0.0 || pieces.is_empty() {
            let follow = format!("{}px", num(self.px.abs()));
            let lead = format!("{}px", num(self.px));
            pieces.push((self.px < 0.0, lead, follow));
        }
        // Lead with the first positive piece when one exists so a subtraction
        // writes `40px - 0.5rem` instead of `-0.5rem + 40px`.
        if pieces[0].0 {
            if let Some(pos) = pieces.iter().position(|(neg, _, _)| !*neg) {
                let lead = pieces.remove(pos);
                pieces.insert(0, lead);
            }
        }
        let mut out = String::new();
        for (i, (neg, lead, follow)) in pieces.into_iter().enumerate() {
            if i == 0 {
                out.push_str(&lead);
            } else {
                out.push_str(if neg { " - " } else { " + " });
                out.push_str(&follow);
            }
        }
        out
    }
}

impl CalcTerm {
    fn value_count(&self) -> usize {
        match self {
            CalcTerm::Min(a) | CalcTerm::Max(a) => a.iter().map(CalcLength::value_count).sum(),
            CalcTerm::Clamp(a) => a.iter().map(CalcLength::value_count).sum(),
        }
    }

    fn depth(&self) -> usize {
        let child = match self {
            CalcTerm::Min(a) | CalcTerm::Max(a) => {
                a.iter().map(CalcLength::inner_depth).max().unwrap_or(0)
            }
            CalcTerm::Clamp(a) => a.iter().map(CalcLength::inner_depth).max().unwrap_or(0),
        };
        1 + child
    }

    fn css(&self) -> String {
        let join = |f: &str, args: &[CalcLength]| {
            let each: Vec<String> = args.iter().map(CalcLength::sum_css).collect();
            format!("{f}({})", each.join(", "))
        };
        match self {
            CalcTerm::Min(a) => join("min", a),
            CalcTerm::Max(a) => join("max", a),
            CalcTerm::Clamp(a) => join("clamp", &a[..]),
        }
    }
}

fn clean_zero(n: f64) -> f64 {
    if n == 0.0 {
        0.0
    } else {
        n
    }
}

fn nan_or(a: f64, b: f64, f: fn(f64, f64) -> f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        f(a, b)
    }
}

enum Qty {
    Number(f64),
    Length(CalcLength),
}

impl Qty {
    fn is_length(&self) -> bool {
        matches!(self, Qty::Length(_))
    }
}

/// Fold a CSS math expression (`calc()`, `min()`, `max()`, `clamp()`) used as a
/// type token's `font-size` (`positive = true`, `allow_capped_style = true`) or
/// `line-height` (`positive = false`, `allow_capped_style = false`).
pub(crate) fn fold_math(
    text: &str,
    names: &mut dyn Names,
    named: &dyn Fn(&str) -> bool,
    allow_capped_style: bool,
    positive: bool,
) -> Result<Length, FoldError> {
    let items = css::parse(text).map_err(|m| FoldError {
        id: css::refusal_id(text, &m),
        message: m,
    })?;
    let [Item::Func(f, args, _)] = items.as_slice() else {
        return fail(
            "forma-kind",
            format!("`{text}` is not a valid length math expression"),
        );
    };
    if f == "var" {
        return fail(
            "forma-var",
            "a token is named bare (`size.body`), not through `var()` (LLP 1121 D3)",
        );
    }
    if !matches!(f.as_str(), "calc" | "min" | "max" | "clamp") {
        return fail(
            "forma-kind",
            format!("`{text}`: inside a type token, length math uses `calc()`, `min()`, `max()` or `clamp()`"),
        );
    }
    // Two-argument `min(<text style>, <px>)` / `min(<px>, <text style>)` matches
    // the kernel's `Unit::TextStyleAtMost` (LLP 1115 D3).
    if f == "min" {
        if let Some(capped) = try_capped_style(args, text, names, named, allow_capped_style)? {
            return Ok(capped);
        }
    }
    let q = eval_func(f, args, text, names, named)?;
    let Qty::Length(calc) = q else {
        return fail(
            "forma-kind",
            format!("`{text}` is a number; a type token's size is a length"),
        );
    };
    if calc.value_count() > MAX_CALC_VALUES {
        return fail(
            "forma-length-size",
            format!("`{text}` holds more than {MAX_CALC_VALUES} values"),
        );
    }
    if calc.css_depth() > MAX_CALC_DEPTH {
        return fail(
            "forma-value-depth",
            format!("`{text}` nests deeper than {MAX_CALC_DEPTH} functions"),
        );
    }
    let check_bound = |n: f64| -> Result<(), FoldError> {
        let ok = if positive {
            n > 0.0 && n.is_finite()
        } else {
            n >= 0.0 && n.is_finite()
        };
        if ok {
            Ok(())
        } else if positive {
            fail("forma-kind", format!("`{text}`: a size is positive"))
        } else {
            fail(
                "forma-kind",
                format!("`{text}`: a line height is not negative"),
            )
        }
    };
    if let Some(px) = calc.as_px() {
        check_bound(px)?;
        return Ok(Length::Px(px));
    }
    if let Some(rem) = calc.as_rem() {
        check_bound(rem)?;
        return Ok(Length::Rem(rem));
    }
    let at_default = calc.eval(DEFAULT_ROOT_PX).ok_or_else(|| FoldError {
        id: "forma-kind",
        message: format!("`{text}` does not fold to a finite value"),
    })?;
    check_bound(at_default)?;
    Ok(Length::Calc(calc))
}

fn is_text_style(word: &str, named: &dyn Fn(&str) -> bool) -> bool {
    named(word) && word != "-exact-hairline"
}

fn style_arg(
    arg: &[Item],
    names: &mut dyn Names,
    named: &dyn Fn(&str) -> bool,
) -> Result<Option<String>, FoldError> {
    let [Item::Ident(word)] = arg else {
        return Ok(None);
    };
    if is_text_style(word, named) {
        return Ok(Some(word.clone()));
    }
    if named(word) {
        return Ok(None);
    }
    match names.named(word)? {
        Named::Length(Length::Named(n)) if is_text_style(&n, named) => Ok(Some(n)),
        _ => Ok(None),
    }
}

fn try_capped_style(
    args: &[Vec<Item>],
    text: &str,
    names: &mut dyn Names,
    named: &dyn Fn(&str) -> bool,
    allow_capped_style: bool,
) -> Result<Option<Length>, FoldError> {
    if args.len() != 2 {
        return Ok(None);
    }
    let a = style_arg(&args[0], names, named)?;
    let b = style_arg(&args[1], names, named)?;
    let (style, cap_items) = match (a, b) {
        (Some(s), None) => (s, &args[1]),
        (None, Some(s)) => (s, &args[0]),
        (Some(_), Some(_)) => {
            return fail(
                "forma-kind",
                format!("`{text}`: `min()` caps a text style with a positive px length"),
            );
        }
        (None, None) => return Ok(None),
    };
    if !allow_capped_style {
        return fail(
            "forma-kind",
            format!("`{text}`: a line height does not take a text style"),
        );
    }
    let Qty::Length(cap) = eval_sum(cap_items, text, names, named)? else {
        return fail(
            "forma-kind",
            format!("`{text}`: a text style cap in `min()` is positive px"),
        );
    };
    let Some(px) = cap.as_px() else {
        return fail(
            "forma-kind",
            format!("`{text}`: a text style cap in `min()` is positive px"),
        );
    };
    if !(px > 0.0 && px.is_finite()) {
        return fail("forma-kind", format!("`{text}`: a size is positive"));
    }
    Ok(Some(Length::Capped(style, px)))
}

fn eval_func(
    f: &str,
    args: &[Vec<Item>],
    text: &str,
    names: &mut dyn Names,
    named: &dyn Fn(&str) -> bool,
) -> Result<Qty, FoldError> {
    let Some(_level) = crate::bound::deeper() else {
        let (id, why) = crate::bound::too_deep();
        return fail(id, why);
    };
    if args.is_empty() {
        return fail("forma-syntax", format!("`{text}` is empty"));
    }
    let mut each = Vec::with_capacity(args.len());
    let mut values = 0usize;
    for a in args {
        let q = eval_sum(a, text, names, named)?;
        if let Qty::Length(c) = &q {
            values += c.value_count();
            if values > MAX_CALC_VALUES {
                return fail(
                    "forma-length-size",
                    format!("`{text}` holds more than {MAX_CALC_VALUES} values"),
                );
            }
        }
        each.push(q);
    }
    let lengths = each.iter().filter(|q| q.is_length()).count();
    if lengths != 0 && lengths != each.len() {
        return fail(
            "forma-kind",
            format!("`{text}` mixes a length and a number"),
        );
    }
    let num_val = |q: &Qty| match q {
        Qty::Number(n) => *n,
        Qty::Length(_) => f64::NAN,
    };
    match (f, each.len()) {
        ("calc" | "", 1) => Ok(each.pop().expect("one")),
        ("calc", _) => fail(
            "forma-syntax",
            format!("`{text}`: `calc()` takes one expression"),
        ),
        ("min" | "max", _) if lengths > 0 => {
            let ls = each
                .into_iter()
                .map(|q| match q {
                    Qty::Length(l) => l,
                    Qty::Number(_) => unreachable!(),
                })
                .collect();
            Ok(Qty::Length(CalcLength::pick(ls, f == "max")))
        }
        ("min", _) => Ok(Qty::Number(
            each[1..]
                .iter()
                .fold(num_val(&each[0]), |m, q| m.min(num_val(q))),
        )),
        ("max", _) => Ok(Qty::Number(
            each[1..]
                .iter()
                .fold(num_val(&each[0]), |m, q| m.max(num_val(q))),
        )),
        ("clamp", 3) if lengths > 0 => {
            let mut it = each.into_iter().map(|q| match q {
                Qty::Length(l) => l,
                Qty::Number(_) => unreachable!(),
            });
            let (Some(lo), Some(mid), Some(hi)) = (it.next(), it.next(), it.next()) else {
                unreachable!()
            };
            Ok(Qty::Length(CalcLength::clamp(lo, mid, hi)))
        }
        ("clamp", 3) => {
            let (lo, mid, hi) = (num_val(&each[0]), num_val(&each[1]), num_val(&each[2]));
            Ok(Qty::Number(mid.min(hi).max(lo)))
        }
        ("clamp", _) => fail(
            "forma-syntax",
            format!("`{text}`: `clamp()` takes three values"),
        ),
        _ => fail("forma-kind", format!("`{text}` is not folded")),
    }
}

fn eval_sum(
    items: &[Item],
    text: &str,
    names: &mut dyn Names,
    named: &dyn Fn(&str) -> bool,
) -> Result<Qty, FoldError> {
    let mut terms = items.split(|i| matches!(i, Item::Op('+' | '-')));
    let ops: Vec<char> = items
        .iter()
        .filter_map(|i| match i {
            Item::Op(c @ ('+' | '-')) => Some(*c),
            _ => None,
        })
        .collect();
    let mut out = eval_product(terms.next().unwrap_or(&[]), text, names, named)?;
    for (op, term) in ops.into_iter().zip(terms) {
        let t = eval_product(term, text, names, named)?;
        out = match (out, t) {
            (Qty::Number(a), Qty::Number(b)) => Qty::Number(if op == '+' { a + b } else { a - b }),
            (Qty::Length(a), Qty::Length(b)) => {
                let sign = if op == '+' { 1.0 } else { -1.0 };
                let sum = a.plus(b, sign);
                if sum.value_count() > MAX_CALC_VALUES {
                    return fail(
                        "forma-length-size",
                        format!("`{text}` holds more than {MAX_CALC_VALUES} values"),
                    );
                }
                Qty::Length(sum)
            }
            _ => return fail("forma-kind", format!("`{text}` adds a length and a number")),
        };
    }
    check_finite(out, text)
}

fn eval_product(
    items: &[Item],
    text: &str,
    names: &mut dyn Names,
    named: &dyn Fn(&str) -> bool,
) -> Result<Qty, FoldError> {
    let mut out: Option<Qty> = None;
    let mut op: Option<char> = None;
    for item in items {
        match item {
            Item::Op('*') | Item::Slash if out.is_some() && op.is_none() => {
                op = Some(if matches!(item, Item::Slash) {
                    '/'
                } else {
                    '*'
                });
                continue;
            }
            Item::Op('*') | Item::Slash => {
                return fail("forma-syntax", format!("`{text}`: an operand is missing"))
            }
            _ if out.is_some() && op.is_none() => {
                return fail(
                    "forma-syntax",
                    format!("`{text}`: two operands need an operator between them"),
                )
            }
            _ => {}
        }
        let op = op.take().unwrap_or('*');
        let q = eval_operand(item, text, names, named)?;
        out = Some(match out {
            None => q,
            Some(a) => match (a, q, op) {
                (Qty::Number(a), Qty::Number(b), '*') => Qty::Number(a * b),
                (Qty::Number(a), Qty::Number(b), _) => Qty::Number(a / b),
                (Qty::Length(a), Qty::Number(b), '*') | (Qty::Number(b), Qty::Length(a), '*') => {
                    Qty::Length(a.times(b))
                }
                (Qty::Length(a), Qty::Number(b), _) => Qty::Length(a.over(b)),
                (Qty::Number(_), Qty::Length(_), _) => {
                    return fail(
                        "forma-kind",
                        format!("`{text}`: a number over a length is no length"),
                    )
                }
                _ => {
                    return fail(
                        "forma-kind",
                        format!("`{text}`: a length times or over a length is no length"),
                    )
                }
            },
        });
        if let Some(q) = out.take() {
            out = Some(check_finite(q, text)?);
        }
    }
    if op.is_some() {
        return fail("forma-syntax", format!("`{text}`: an operand is missing"));
    }
    match out {
        Some(q) => check_finite(q, text),
        None => fail("forma-syntax", format!("`{text}`: an operand is missing")),
    }
}

fn eval_operand(
    item: &Item,
    text: &str,
    names: &mut dyn Names,
    named: &dyn Fn(&str) -> bool,
) -> Result<Qty, FoldError> {
    match item {
        Item::Number(n) => Ok(Qty::Number(*n)),
        Item::Dim(n, unit) if unit == "px" => Ok(Qty::Length(CalcLength::px(*n))),
        Item::Dim(n, unit) if unit == "rem" => Ok(Qty::Length(CalcLength::rem(*n))),
        Item::Dim(_, unit) if unit == "em" => fail(
            "forma-kind",
            format!("`{text}`: `em` is not supported inside `calc()`, `min()`, `max()` or `clamp()`; write `rem` or `px`"),
        ),
        Item::Dim(n, unit) => fail(
            "forma-kind",
            format!("`{}{unit}` in `{text}`: a type token's math length uses `px` or `rem`", num(*n)),
        ),
        Item::Func(f, args, inner)
            if matches!(f.as_str(), "calc" | "min" | "max" | "clamp" | "") =>
        {
            eval_func(f, args, inner, names, named)
        }
        Item::Func(f, _, _) if f == "var" => fail(
            "forma-var",
            "a token is named bare (`size.body`), not through `var()` (LLP 1121 D3)",
        ),
        Item::Func(_, _, inner) => fail(
            "forma-kind",
            format!("`{inner}` in `{text}`: only `calc()`, `min()`, `max()` and `clamp()` are supported"),
        ),
        Item::Ident(name) if is_text_style(name, named) => fail(
            "forma-kind",
            format!("`{name}` in `{text}`: only `min(<text style>, <px>)` combines a text style with px"),
        ),
        Item::Ident(name) if named(name) => fail(
            "forma-kind",
            format!("`{name}` is a named length no font size takes"),
        ),
        Item::Ident(name) => match names.named(name)? {
            Named::Number(n) => Ok(Qty::Number(n)),
            Named::Length(Length::Px(n)) => Ok(Qty::Length(CalcLength::px(n))),
            Named::Length(Length::Rem(r)) => Ok(Qty::Length(CalcLength::rem(r))),
            Named::Length(Length::Calc(c)) => Ok(Qty::Length(c)),
            Named::Length(Length::Em(_)) => fail(
                "forma-kind",
                format!("`{name}` in `{text}`: `em` is not supported inside `calc()`, `min()`, `max()` or `clamp()`; write `rem` or `px`"),
            ),
            Named::Length(Length::Named(n)) if is_text_style(&n, named) => fail(
                "forma-kind",
                format!("`{name}` in `{text}`: only `min(<text style>, <px>)` combines a text style with px"),
            ),
            Named::Length(Length::Named(n)) => fail(
                "forma-kind",
                format!("`{name}` is `{n}`, which no font size takes"),
            ),
            Named::Length(l @ Length::Base(_)) => fail(
                "forma-kind",
                format!(
                    "`{name}` is `{}`, over a base length, which no font size takes",
                    l.css()
                ),
            ),
            Named::Length(Length::Capped(..)) => fail(
                "forma-kind",
                format!("`{name}` in `{text}`: a capped text style cannot be nested in another math function"),
            ),
            Named::Unknown => fail(
                "forma-unknown-token",
                format!("`{name}` in `{text}` is no token or dial"),
            ),
            _ => fail("forma-kind", format!("`{name}` in `{text}` is not a length or number")),
        },
        Item::Percent(_) => fail(
            "forma-kind",
            format!("`{text}`: a percentage is not supported in a type token's math length"),
        ),
        _ => fail("forma-syntax", format!("`{text}` is not a calculation")),
    }
}

fn check_finite(q: Qty, text: &str) -> Result<Qty, FoldError> {
    let ok = match &q {
        Qty::Number(n) => n.is_finite(),
        Qty::Length(c) => c.finite(),
    };
    match ok {
        true => Ok(q),
        false => fail(
            "forma-kind",
            format!("`{text}` does not fold to a finite value"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mock;
    impl Names for Mock {
        fn named(&mut self, name: &str) -> Result<Named, FoldError> {
            Ok(match name {
                "min.px" => Named::Length(Length::Px(23.0)),
                "scale.rem" => Named::Length(Length::Rem(1.3529)),
                "factor" => Named::Number(2.0),
                "bad.em" => Named::Length(Length::Em(1.2)),
                "style.body" => Named::Length(Length::Named("-exact-body".into())),
                _ => Named::Unknown,
            })
        }
    }

    fn named(w: &str) -> bool {
        w.starts_with("-exact-")
    }

    #[test]
    fn folds_max_min_clamp_and_calc_over_px_and_rem() {
        let l = fold_math("max(23px, 1.3529rem)", &mut Mock, &named, true, true).unwrap();
        assert_eq!(l.css(), "max(23px, 1.3529rem)");
        let Length::Calc(ref c) = l else {
            panic!("expected Calc, got {l:?}");
        };
        assert_eq!(c.eval(16.0), Some(23.0));
        assert_eq!(c.eval(17.0), Some(23.0));
        assert!((c.eval(20.0).unwrap() - 27.058).abs() < 1e-9);

        assert_eq!(
            fold_math("min(24px, 1.5rem)", &mut Mock, &named, true, true)
                .unwrap()
                .css(),
            "min(24px, 1.5rem)"
        );
        assert_eq!(
            fold_math("clamp(14px, 1rem, 24px)", &mut Mock, &named, true, true)
                .unwrap()
                .css(),
            "clamp(14px, 1rem, 24px)"
        );
        assert_eq!(
            fold_math("calc(1rem + 2px)", &mut Mock, &named, true, true)
                .unwrap()
                .css(),
            "calc(1rem + 2px)"
        );
        assert_eq!(
            fold_math("max(min.px, scale.rem)", &mut Mock, &named, true, true)
                .unwrap()
                .css(),
            "max(23px, 1.3529rem)"
        );
        // Constant folding collapses pure px and pure rem.
        assert_eq!(
            fold_math("max(16px, 23px)", &mut Mock, &named, true, true).unwrap(),
            Length::Px(23.0)
        );
        assert_eq!(
            fold_math("calc(1rem * factor / 2)", &mut Mock, &named, true, true).unwrap(),
            Length::Rem(1.0)
        );
        assert_eq!(
            fold_math("max(1rem, 1.5rem)", &mut Mock, &named, true, true).unwrap(),
            Length::Rem(1.5)
        );
        // Capped text style in either argument order.
        assert_eq!(
            fold_math(
                "min(-exact-subheadline, 31px)",
                &mut Mock,
                &named,
                true,
                true
            )
            .unwrap(),
            Length::Capped("-exact-subheadline".into(), 31.0)
        );
        assert_eq!(
            fold_math("min(31px, style.body)", &mut Mock, &named, true, true).unwrap(),
            Length::Capped("-exact-body".into(), 31.0)
        );
    }

    #[test]
    fn refuses_invalid_and_nonpositive_math() {
        for bad in [
            "max(23px, 1.5em)",
            "max(23px, bad.em)",
            "max(23px, 50%)",
            "max(23px, 10vw)",
            "max(23px, 2)",
            "max(2, 3)",
            "calc(1rem * 2px)",
            "calc(1rem / 0)",
            "min(0px, 1rem)",
            "max(-10px, -1rem)",
            "clamp(14px, 1rem)",
            "calc(1rem, 2px)",
            "max(-exact-body, 24px)",
            "min(-exact-body, 1.5rem)",
            "min(-exact-body, 0px)",
            "var(--size)",
        ] {
            assert!(
                fold_math(bad, &mut Mock, &named, true, true).is_err(),
                "{bad} should be refused"
            );
        }
    }
}
