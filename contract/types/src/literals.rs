//! Roster parameters checked against literals at the call: a style (`"medium" |
//! "month-year"`), a digit count (`0..=100`), or `formatNumber`'s
//! style-dependent third argument. Value arguments (`formatNumber`'s currency
//! code and decimal digit count, and `toFixed`'s digit count) may also be
//! computed expressions of their type (@ref LLP 1054.000.003 D9).

use crate::{err, Shapes, Ty, TypeError};
use contract_syntax::{Expr, Span, UnOp};
use exact_plan::Stdlib;

const STYLE: &str = "type-format-style";
const DIGITS: &str = "type-literal-digits";

/// A value supplied by an expression can become a literal after component substitution.
pub(crate) fn has_computed_format_value(name: &str, args: &[Expr]) -> bool {
    let arg = if name == Stdlib::FormatNumber.name() {
        args.get(2)
    } else if name == Stdlib::ToFixed.name() {
        args.get(1)
    } else {
        return false;
    };
    arg.is_some_and(|arg| !is_literal(arg))
}

/// Whether `arg` at `call_span` is computed rather than written as a literal
/// at the call (either non-literal now, or non-literal before component
/// substitution).
fn is_computed_value(arg: &Expr, call_span: Span, shapes: &Shapes) -> bool {
    !is_literal(arg) || shapes.computed_format_calls.contains(&call_span)
}

/// Check a roster parameter whose table spec names literals (string choices, a
/// whole-number range, or `formatNumber`'s style-dependent third argument).
/// Returns `Ok(None)` when a literal was accepted (recording its type in
/// `given`), or `Ok(Some(spec))` for the roster type spec the caller must infer
/// and check against (`"string"` or `"number"` for a computed currency code or
/// digit count, else `spec` unchanged).
pub(crate) fn check_argument(
    f: Stdlib,
    i: usize,
    spec: &'static str,
    args: &[Expr],
    call_span: Span,
    shapes: &Shapes,
    given: &mut Vec<Ty>,
) -> Result<Option<&'static str>, TypeError> {
    debug_assert!(i < args.len());
    let arg = &args[i];
    if f == Stdlib::FormatNumber && i == 2 {
        return format_number_option(spec, args, arg, call_span, shapes, given);
    }
    if spec.starts_with('"') {
        debug_assert!(
            !spec.contains("..="),
            "hybrid literal/range parameter `{}`[{i}] must dispatch on its selector",
            f.name()
        );
        literal_argument(f.name(), i, None, spec, arg, None)?;
        given.push(Ty::String);
        return Ok(None);
    }
    if let Some(range) = spec.split_once("..=") {
        if f == Stdlib::ToFixed && is_computed_value(arg, call_span, shapes) {
            return Ok(Some("number"));
        }
        digits_argument(f.name(), i, None, range, arg, DIGITS, None)?;
        given.push(Ty::Number);
        return Ok(None);
    }
    Ok(Some(spec))
}

/// Check style-dependent required trailing arguments after the present
/// arguments pass: `"currency"` requires its ISO 4217 code (@ref LLP 1116 D8).
pub(crate) fn check_required(f: Stdlib, args: &[Expr], span: Span) -> Result<(), TypeError> {
    if f == Stdlib::FormatNumber
        && args.len() == 2
        && matches!(args.get(1), Some(Expr::Str(style, _)) if style == "currency")
    {
        return err(
            STYLE,
            "`formatNumber(n, \"currency\", code)` names its currency: an ISO 4217 code written as a string literal, as in `formatNumber(total, \"currency\", \"USD\")`",
            span,
        );
    }
    Ok(())
}

/// `formatNumber`'s third argument depends on its style (already checked at
/// argument 2): `"currency"` takes an ISO 4217 code (@ref LLP 1116 D8),
/// `"decimal"` an optional fraction digit count (expo/exact#491), and
/// `"compact"` and `"percent"` take only two arguments. Literals are checked
/// here; computed values are typed by the caller as `string` or `number`
/// (@ref LLP 1054.000.003 D9).
fn format_number_option(
    spec: &str,
    args: &[Expr],
    arg: &Expr,
    call_span: Span,
    shapes: &Shapes,
    given: &mut Vec<Ty>,
) -> Result<Option<&'static str>, TypeError> {
    let Some(Expr::Str(style, _)) = args.get(1) else {
        unreachable!("formatNumber style was checked at argument 2");
    };
    let (codes, range) = split_choice_and_range(spec);
    match style.as_str() {
        "currency" => {
            if is_computed_value(arg, call_span, shapes) {
                return Ok(Some("string"));
            }
            let note = is_number_literal(arg).then_some(
                "a number is a fraction digit count only with `\"decimal\"` (`formatNumber(n, \"decimal\", 1)`)",
            );
            literal_argument("formatNumber", 2, Some("currency"), codes, arg, note)?;
            given.push(Ty::String);
            Ok(None)
        }
        "decimal" => {
            if is_computed_value(arg, call_span, shapes) {
                return Ok(Some("number"));
            }
            let (id, note) = if matches!(arg, Expr::Str(..)) {
                (
                    STYLE,
                    Some(
                        "a currency code is written only with `\"currency\"` (`formatNumber(total, \"currency\", \"USD\")`)",
                    ),
                )
            } else {
                (DIGITS, None)
            };
            digits_argument("formatNumber", 2, Some("decimal"), range, arg, id, note)?;
            given.push(Ty::Number);
            Ok(None)
        }
        "compact" | "percent" => err(
            STYLE,
            format!(
                "`formatNumber` with `\"{style}\"` takes two arguments: argument 3 is a currency code written only with `\"currency\"` (`formatNumber(total, \"currency\", \"USD\")`), or a fraction digit count only with `\"decimal\"` (`formatNumber(n, \"decimal\", 1)`)"
            ),
            arg.span(),
        ),
        other => unreachable!("formatNumber style `{other}` was checked at argument 2"),
    }
}

/// Split `plan/tables/format.json`'s hybrid spec (`"USD" | … | 0..=100`),
/// whose shape `plan/build.rs` validates at build time.
fn split_choice_and_range(spec: &str) -> (&str, (&str, &str)) {
    let (codes, tail) = spec
        .rsplit_once(" | ")
        .expect("formatNumber argument 3 lists currency codes then a digit range");
    let range = tail
        .split_once("..=")
        .expect("formatNumber argument 3 ends with a digit range");
    debug_assert!(codes.starts_with('"') && !codes.contains("..="));
    (codes, range)
}

fn subject(name: &str, i: usize, style: Option<&str>) -> String {
    let arg = contract_syntax::idioms::argument(name, i);
    match style {
        Some(style) => format!("{arg} with `\"{style}\"`"),
        None => arg,
    }
}

/// Checks a literal string argument against the quoted choices in `spec`
/// (`"medium" | "month-year"`): a style must be written as a literal, and
/// `formatNumber`'s currency code is checked here when written as one
/// (@ref LLP 1054.000.003 D9; the precedent is `path()`'s route name).
fn literal_argument(
    name: &str,
    i: usize,
    style: Option<&str>,
    spec: &str,
    arg: &Expr,
    note: Option<&str>,
) -> Result<(), TypeError> {
    debug_assert!(
        spec.split(" | ")
            .all(|choice| choice.starts_with('"') && choice.ends_with('"') && choice.len() >= 2),
        "literal_argument spec must list quoted choices: {spec}"
    );
    if let Expr::Str(value, _) = arg {
        if spec
            .split(" | ")
            .any(|choice| choice.strip_prefix('"').and_then(|c| c.strip_suffix('"')) == Some(value))
        {
            return Ok(());
        }
    }
    let suffix = note.map_or_else(String::new, |n| format!("; {n}"));
    err(
        STYLE,
        format!(
            "{} is one of {}, written as a string literal; given {}{suffix}",
            subject(name, i, style),
            spec.split(" | ")
                .map(|c| format!("`{c}`"))
                .collect::<Vec<_>>()
                .join(", "),
            written(arg)
        ),
        arg.span(),
    )
}

/// Checks a literal whole-number digit count in `lo..=hi` (@ref LLP 1102 §3.2,
/// LLP 1054.000.003 D9): `formatDecimal`'s digits must be a literal; `toFixed`'s
/// and `formatNumber(..., "decimal", ...)`'s are checked here when written as
/// literals and typed as `number` otherwise.
fn digits_argument(
    name: &str,
    i: usize,
    style: Option<&str>,
    (lo, hi): (&str, &str),
    arg: &Expr,
    id: &'static str,
    note: Option<&str>,
) -> Result<(), TypeError> {
    let lo_num: u32 = lo.parse().expect("plan/build.rs validates u32 range");
    let hi_num: u32 = hi.parse().expect("plan/build.rs validates u32 range");
    debug_assert!(lo_num <= hi_num);
    if let Expr::Number(v, _) = arg {
        if v.fract() == 0.0 && (f64::from(lo_num)..=f64::from(hi_num)).contains(v) {
            return Ok(());
        }
    }
    let suffix = note.map_or_else(String::new, |n| format!("; {n}"));
    err(
        id,
        format!(
            "{} is a whole number from {lo} to {hi}, written as a number literal; given {}{suffix}",
            subject(name, i, style),
            written(arg)
        ),
        arg.span(),
    )
}

/// Whether `arg` is written as a literal value (including a negated number
/// literal such as `-1` or `-0`), as checked by roster literal parameters.
pub fn is_literal(arg: &Expr) -> bool {
    let lit =
        matches!(arg, Expr::Str(..) | Expr::Bool(..) | Expr::None(_)) || is_number_literal(arg);
    debug_assert_eq!(lit, written(arg) != "an expression");
    lit
}

fn is_number_literal(arg: &Expr) -> bool {
    matches!(arg, Expr::Number(..))
        || matches!(arg, Expr::Unary(UnOp::Neg, inner, _) if matches!(**inner, Expr::Number(..)))
}

/// How a refused literal argument appears in its diagnostic: the literal
/// written when it is one, else `"an expression"`.
fn written(arg: &Expr) -> String {
    match arg {
        Expr::Str(value, _) => code_span(&string_literal(value)),
        Expr::Number(v, _) => format!("`{v}`"),
        Expr::Unary(UnOp::Neg, inner, _) => match **inner {
            Expr::Number(v, _) => format!("`-{v}`"),
            _ => "an expression".into(),
        },
        Expr::Bool(b, _) => format!("`{b}`"),
        Expr::None(_) => "`none`".into(),
        _ => "an expression".into(),
    }
}

/// `s` as a Contract string literal, in the escapes its lexer accepts
/// (`\"`, `\\`, `\n`, `\t`, and `\u{…}` for other controls and line separators).
fn string_literal(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Wrap `code` in backticks, widening the fence when `code` contains one.
fn code_span(code: &str) -> String {
    let mut longest = 0usize;
    let mut run = 0usize;
    for b in code.bytes() {
        if b == b'`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    if longest == 0 {
        format!("`{code}`")
    } else {
        let fence = "`".repeat(longest + 1);
        format!("{fence} {code} {fence}")
    }
}

/// Levenshtein distance in Unicode scalar values for diagnostic suggestions.
pub(super) fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (diagonal + usize::from(ca != *cb))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diagonal = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use crate::{check, infer, Scope, Shapes, Ty, TypeError};
    use contract_syntax::{Expr, Span};

    fn check_expr(body: &str) -> Result<(), TypeError> {
        let src = format!(
            "component App\n  state n = 2\n  state code = \"USD\"\n  state style = \"decimal\"\n  state unit = \"years\"\n  view\n    text {body}\n"
        );
        let file = contract_syntax::parse(&src).unwrap();
        check(&file, |_| false).map(|_| ())
    }

    fn fail(body: &str) -> TypeError {
        check_expr(body).expect_err("expected refusal")
    }

    #[test]
    fn numeric_negative_zero_is_a_valid_digit_count() {
        let span = Span::default();
        let call = Expr::Call(
            "formatDecimal".into(),
            vec![Expr::Number(12.0, span), Expr::Number(-0.0, span)],
            span,
        );
        assert_eq!(
            infer(&call, &Scope::default(), &Shapes::default()),
            Ok(Ty::String)
        );
    }

    #[test]
    fn a_literal_containing_the_unknown_marker_is_an_independent_refusal() {
        let use_label = r#"Show(label=(1.5).toFixed("`?`"))
component Show
  props
    label: string
  view
    text label"#;
        for (second, index) in [(r#"text (1.5).toFixed("`?`")"#, 1), (use_label, 0)] {
            let file = contract_syntax::parse(&format!(
                "component App
  view
    column
      text formatDecimal(1, 21)
      {second}
"
            ))
            .unwrap();
            let errors = crate::check_all(&file, false, |_| false, None)
                .err()
                .expect("expected refusals");
            assert_eq!(errors.len(), 2, "{errors:?}");
            assert_eq!(errors[index].id, "type-literal-digits");
            assert!(
                errors[index].message.contains(r#"given `` "`?`" ``"#),
                "{errors:?}"
            );
        }
    }

    #[test]
    fn format_number_third_argument_matches_its_style() {
        for ok in [
            r#"formatNumber(1.5, "decimal")"#,
            r#"formatNumber(1.5, "decimal", 0)"#,
            r#"formatNumber(1.5, "decimal", 100)"#,
            r#"formatNumber(1.5, "decimal", n)"#,
            r#"formatNumber(1.5, "decimal", 1 + 1)"#,
            r#"formatNumber(1.5, "currency", "USD")"#,
            r#"formatNumber(1.5, "currency", code)"#,
            r#"formatNumber(1.5, "compact")"#,
            r#"formatNumber(1.5, "percent")"#,
            "(1.5).toFixed(n)",
            "(1.5).toFixed(1 + 1)",
        ] {
            check_expr(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
        }

        // Issue #2786: `"decimal"` takes a fraction digit count 0..=100, never currency codes.
        for (call, given) in [
            (r#"formatNumber(1.5, "decimal", -1)"#, "given `-1`"),
            (r#"formatNumber(1.5, "decimal", -0)"#, "given `-0`"),
            (r#"formatNumber(1.5, "decimal", 101)"#, "given `101`"),
            (r#"formatNumber(1.5, "decimal", 1.5)"#, "given `1.5`"),
            (r#"formatNumber(1.5, "decimal", true)"#, "given `true`"),
            (r#"formatNumber(1.5, "decimal", none)"#, "given `none`"),
        ] {
            let e = fail(call);
            assert_eq!(e.id, "type-literal-digits", "{call}: {e}");
            assert!(
                e.message
                    .contains(r#"argument 3 of `formatNumber` with `"decimal"`"#)
                    && e.message.contains("whole number from 0 to 100")
                    && e.message.ends_with(given)
                    && !e.message.contains("USD"),
                "{call}: {e}"
            );
        }

        // Wrapper `fn`s and component props forward a currency code or digit count (LLP 1054.000.003 D9).
        for src in [
            "fn dec(v: number, d: number): string = formatNumber(v, \"decimal\", d)\ncomponent App\n  view\n    text dec(1.5, 2)\n",
            "fn cur(v: number, c: string): string = formatNumber(v, \"currency\", c)\ncomponent App\n  view\n    text cur(1.5, \"USD\")\n",
            "fn fix(v: number, d: number): string = v.toFixed(d)\ncomponent App\n  view\n    text fix(1.5, 2)\n",
            "enum Currency\n  \"USD\"\n  \"EUR\"\ncomponent App\n  state code: Currency = \"USD\"\n  view\n    text formatNumber(1.5, \"currency\", code)\n",
            "component App\n  state code = \"USD\"\n  state digits = 2\n  view\n    Price(amount=1.5, code=code, digits=digits)\ncomponent Price\n  props\n    amount: number\n    code: string\n    digits: number\n  view\n    column\n      text formatNumber(amount, \"currency\", code)\n      text formatNumber(amount, \"decimal\", digits)\n      text amount.toFixed(digits)\n",
        ] {
            let file = contract_syntax::parse(src).unwrap();
            check(&file, |_| false).unwrap_or_else(|e| panic!("{src}: {e}"));
        }

        // A non-literal of the wrong type is refused with `type-argument`.
        for (call, expect) in [
            (
                r#"formatNumber(1.5, "currency", n)"#,
                "argument 3 of `formatNumber` expects `string`, given `number`",
            ),
            (
                r#"formatNumber(1.5, "currency", 1 + 1)"#,
                "argument 3 of `formatNumber` expects `string`, given `number`",
            ),
            (
                r#"formatNumber(1.5, "decimal", code)"#,
                "argument 3 of `formatNumber` expects `number`, given `string`",
            ),
            (
                "(1.5).toFixed(code)",
                "argument 1 of `.toFixed(…)` expects `number`, given `string`",
            ),
        ] {
            let e = fail(call);
            assert_eq!(e.id, "type-argument", "{call}: {e}");
            assert_eq!(e.message, expect, "{call}: {e}");
        }

        // A string literal on `"decimal"` states the whole-number range and never lists currency codes.
        for (call, given) in [
            (r#"formatNumber(1.5, "decimal", "USD")"#, r#"given `"USD"`"#),
            (r#"formatNumber(1.5, "decimal", "XYZ")"#, r#"given `"XYZ"`"#),
            (r#"formatNumber(1.5, "decimal", "2")"#, r#"given `"2"`"#),
            (r#"formatNumber(1.5, "decimal", "2.5")"#, r#"given `"2.5"`"#),
            (
                r#"formatNumber(1.5, "decimal", "1\n2")"#,
                r#"given `"1\n2"`"#,
            ),
        ] {
            let e = fail(call);
            assert_eq!(e.id, "type-format-style", "{call}: {e}");
            assert!(
                e.message
                    .contains(r#"argument 3 of `formatNumber` with `"decimal"`"#)
                    && e.message.contains("whole number from 0 to 100")
                    && e.message.contains(given)
                    && !e.message.contains('\n')
                    && e.message.contains(r#"written only with `"currency"`"#)
                    && !e.message.contains("EUR"),
                "{call}: {e}"
            );
        }

        // `"compact"` and `"percent"` take two arguments regardless of what argument 3 looks like.
        for (style, arg) in [
            ("compact", "n"),
            ("compact", r#""USD""#),
            ("compact", r#""XYZ""#),
            ("compact", "2"),
            ("compact", "101"),
            ("compact", "-1"),
            ("percent", "n"),
            ("percent", r#""XYZ""#),
            ("percent", "0"),
            ("percent", "101"),
            ("percent", "1.5"),
        ] {
            let call = format!(r#"formatNumber(1.5, "{style}", {arg})"#);
            let e = fail(&call);
            assert_eq!(e.id, "type-format-style", "{call}: {e}");
            assert!(
                e.message.contains(&format!(
                    r#"`formatNumber` with `"{style}"` takes two arguments"#
                )) && e
                    .message
                    .contains(r#"fraction digit count only with `"decimal"`"#)
                    && !e.message.contains("EUR")
                    && !e.message.contains("0 to 100"),
                "{call}: {e}"
            );
        }

        // `"currency"` with any number literal lists the accepted currency codes and notes digits are decimal-only.
        for (arg, given) in [
            ("2", "given `2`"),
            ("101", "given `101`"),
            ("1.5", "given `1.5`"),
            ("-1", "given `-1`"),
        ] {
            let call = format!(r#"formatNumber(1.5, "currency", {arg})"#);
            let e = fail(&call);
            assert_eq!(e.id, "type-format-style", "{call}: {e}");
            assert!(
                e.message
                    .contains(r#"argument 3 of `formatNumber` with `"currency"`"#)
                    && e.message.contains(r#"one of `"USD"`, `"EUR""#)
                    && e.message.contains(r#"`"VND"`"#)
                    && e.message.contains(given)
                    && e.message
                        .contains(r#"fraction digit count only with `"decimal"`"#)
                    && !e.message.contains("0 to 100"),
                "{call}: {e}"
            );
        }

        // `"currency"` with an unknown literal lists the currency codes for `"currency"`.
        for (arg, given) in [
            (r#""XYZ""#, r#"given `"XYZ"`"#),
            (r#""KWD""#, r#"given `"KWD"`"#),
            (r#""\"USD\"""#, r#"given `"\"USD\""`"#),
            ("true", "given `true`"),
        ] {
            let call = format!(r#"formatNumber(1.5, "currency", {arg})"#);
            let e = fail(&call);
            assert_eq!(e.id, "type-format-style", "{call}: {e}");
            assert!(
                e.message
                    .contains(r#"argument 3 of `formatNumber` with `"currency"`"#)
                    && e.message.contains(r#"`"USD"`"#)
                    && e.message.ends_with(given),
                "{call}: {e}"
            );
        }
    }

    #[test]
    fn neighbouring_literal_roster_arguments_name_what_was_written() {
        for (call, id, expect, given) in [
            (
                "(1.5).toFixed(-1)",
                "type-literal-digits",
                "argument 1 of `.toFixed(…)` is a whole number from 0 to 100",
                "given `-1`",
            ),
            (
                r#"(1.5).toFixed("2")"#,
                "type-literal-digits",
                "argument 1 of `.toFixed(…)` is a whole number from 0 to 100",
                r#"given `"2"`"#,
            ),
            (
                r#"(1.5).toFixed("1\n2")"#,
                "type-literal-digits",
                "argument 1 of `.toFixed(…)` is a whole number from 0 to 100",
                r#"given `"1\n2"`"#,
            ),
            (
                r#"(1.5).toFixed("\"2\"")"#,
                "type-literal-digits",
                "argument 1 of `.toFixed(…)` is a whole number from 0 to 100",
                r#"given `"\"2\""`"#,
            ),
            (
                r#"(1.5).toFixed("a\\b\tc\u{d}")"#,
                "type-literal-digits",
                "argument 1 of `.toFixed(…)` is a whole number from 0 to 100",
                r#"given `"a\\b\tc\u{d}"`"#,
            ),
            (
                r#"(1.5).toFixed("a`b")"#,
                "type-literal-digits",
                "argument 1 of `.toFixed(…)` is a whole number from 0 to 100",
                r#"given `` "a`b" ``"#,
            ),
            (
                "formatDecimal(5, -1)",
                "type-literal-digits",
                "argument 2 of `formatDecimal` is a whole number from 0 to 20",
                "given `-1`",
            ),
            (
                r#"formatDecimal(5, "2")"#,
                "type-literal-digits",
                "argument 2 of `formatDecimal` is a whole number from 0 to 20",
                r#"given `"2"`"#,
            ),
            (
                "formatDecimal(5, n)",
                "type-literal-digits",
                "argument 2 of `formatDecimal` is a whole number from 0 to 20",
                "given an expression",
            ),
            (
                "formatDate(0, 0, 1)",
                "type-format-style",
                r#"argument 3 of `formatDate` is one of `"medium"`, `"month-year"`, `"month-day"`, `"weekday"`, `"weekday-short"`, `"weekday-narrow"`, `"month"`, `"month-short"`, `"iso"`"#,
                "given `1`",
            ),
            (
                r#"formatDate(0, 0, "a\n\"b\"")"#,
                "type-format-style",
                r#"argument 3 of `formatDate` is one of `"medium"`, `"month-year"`, `"month-day"`, `"weekday"`, `"weekday-short"`, `"weekday-narrow"`, `"month"`, `"month-short"`, `"iso"`"#,
                r#"given `"a\n\"b\""`"#,
            ),
            (
                r#"formatDate(0, 0, "month-narrow")"#,
                "type-format-style",
                r#"argument 3 of `formatDate` is one of `"medium"`, `"month-year"`, `"month-day"`, `"weekday"`, `"weekday-short"`, `"weekday-narrow"`, `"month"`, `"month-short"`, `"iso"`"#,
                r#"given `"month-narrow"`"#,
            ),
            (
                "formatTime(0, 0, true)",
                "type-format-style",
                r#"argument 3 of `formatTime` is one of `"short"`, `"2-digit"`, `"iso"`"#,
                "given `true`",
            ),
            (
                "formatDay(0, 0, 0, -1)",
                "type-format-style",
                r#"argument 4 of `formatDay` is one of `"day"`, `"day-time"`, `"list"`, `"section"`"#,
                "given `-1`",
            ),
            (
                r#"(calendarDiff("2024-01-01", "2025-01-01", 2) == none).toString()"#,
                "type-format-style",
                r#"argument 3 of `calendarDiff` is one of `"years"`, `"months"`"#,
                "given `2`",
            ),
            (
                r#"(calendarDiff("2024-01-01", "2025-01-01", unit) == none).toString()"#,
                "type-format-style",
                r#"argument 3 of `calendarDiff` is one of `"years"`, `"months"`"#,
                "given an expression",
            ),
            (
                r#"formatNumber(1.5, style)"#,
                "type-format-style",
                r#"argument 2 of `formatNumber` is one of `"compact"`, `"decimal"`, `"currency"`, `"percent"`"#,
                "given an expression",
            ),
        ] {
            let e = fail(call);
            assert_eq!(e.id, id, "{call}: {e}");
            assert!(
                e.message.contains(expect)
                    && e.message.ends_with(given)
                    && !e.message.contains('\n'),
                "{call}: {e}"
            );
        }

        // Every escaped string literal round-trips through Contract's lexer without raw controls.
        for sample in [
            "",
            "2",
            "1\n2",
            "\"2\"",
            "a\\b\tc\r\0",
            "line\u{2028}para\u{2029}",
            "a`b``c",
            "café 'ok'",
        ] {
            let escaped = super::string_literal(sample);
            assert!(
                !escaped
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')),
                "{sample:?} -> {escaped}"
            );
            let tokens = contract_syntax::Lexer::tokenize(&escaped, 1)
                .unwrap_or_else(|e| panic!("{sample:?} -> {escaped}: {}", e.message));
            assert!(
                matches!(
                    tokens.first().map(|t| &t.kind),
                    Some(contract_syntax::TokenKind::Str(decoded)) if decoded == sample
                ),
                "{sample:?} -> {escaped} -> {tokens:?}"
            );
        }
    }

    #[test]
    fn substituted_literals_in_expanded_components_keep_their_authored_form() {
        // Substituted prop, inject, enum, derive, and subtree-inferred literals
        // must not trigger call-site literal refusals in children.
        let guarded_props = r#"component App
  view
    NumberDisplay(value=42, currency="", decimals=-1)

component NumberDisplay
  props
    value: number
    currency: string
    decimals: number
  view
    column
      if currency != ""
        text formatNumber(value, "currency", currency)
      else
        if decimals >= 0
          text formatNumber(value, "decimal", decimals)
          text value.toFixed(decimals)
        else
          text formatNumber(value, "decimal")
"#;
        let direct_props = r#"component App
  view
    column
      Price(amount=1.5, code="XXX", digits=-0)
      Price(amount=1.5, code="usd", digits=101)
      Price(amount=1.5, code="", digits=2.5)

component Price
  props
    amount: number
    code: string
    digits: number
  view
    column
      text formatNumber(amount, "currency", code)
      text formatNumber(amount, "decimal", digits)
      text amount.toFixed(digits)
"#;
        let provided_injects = r#"component App
  provide
    currency = "XXX"
    digits = -0
  view
    Child()

component Child
  inject
    currency: string
    digits: number
  derive shown = formatNumber(1.5, "currency", currency)
  view
    column
      text shown
      text formatNumber(1.5, "decimal", digits)
      text (1.5).toFixed(digits)
"#;
        let named_enum_prop = r#"enum Cur
  "USD"
  "NONE"

component App
  view
    Price(code="NONE")

component Price
  props
    code: Cur
  view
    text formatNumber(1.5, "currency", code)
"#;
        let child_derives = r#"component App
  view
    Child()

component Child
  derive code = "XXX"
  derive digits = -1
  view
    column
      text formatNumber(1.5, "currency", code)
      text formatNumber(1.5, "decimal", digits)
      text (1.5).toFixed(digits)
"#;
        let subtree_action = r#"component App
  view
    A()

component A
  state picked = ""
  action pick(s)
    picked = s
  view
    B(code="", digits=-0, run=pick)

component B
  props
    code: string
    digits: number
    run: action
  view
    button "Go" press=run(code != "" ? formatNumber(1.5, "currency", code) : (1.5).toFixed(digits))
"#;
        let negated_prop = r#"component App
  view
    Neg(d=1, z=0)

component Neg
  props
    d: number
    z: number
  view
    column
      text (1.5).toFixed(-d)
      text formatNumber(1.5, "decimal", -z)
"#;
        let chained_child_derives = r#"component App
  view
    Child()

component Child
  derive a = "XXX"
  derive b = formatNumber(1.5, "currency", a)
  view
    text b
"#;
        for src in [
            guarded_props,
            direct_props,
            provided_injects,
            named_enum_prop,
            child_derives,
            subtree_action,
            negated_prop,
            chained_child_derives,
        ] {
            let file = contract_syntax::parse(src).unwrap();
            check(&file, |_| false).unwrap_or_else(|e| panic!("{src}: {e}"));
        }

        // A child prop of the wrong scalar type is refused as `type-argument`
        // rather than a currency-literal refusal after substitution.
        let bad_prop_type = "component App\n  view\n    Price(code=2)\ncomponent Price\n  props\n    code: number\n  view\n    text formatNumber(1.5, \"currency\", code)\n";
        let file = contract_syntax::parse(bad_prop_type).unwrap();
        let errors = crate::check_all(&file, false, |_| false, None)
            .err()
            .expect(bad_prop_type);
        assert!(
            errors.iter().all(|e| e.id == "type-argument"),
            "{bad_prop_type}: {errors:?}"
        );

        // A multi-component root (or child) that writes a bad literal directly
        // at the formatter call is still refused at that exact span.
        let helper = "component Show\n  props\n    label: string\n  view\n    text label\n";
        let card = "component Card\n  slot\n  view\n    column\n      children\n";
        for (src, id, line, given) in [
            (
                format!("component App\n  view\n    column\n      Show(label=\"ok\")\n      text (1).toFixed(101)\n{helper}"),
                "type-literal-digits",
                5,
                "given `101`",
            ),
            (
                format!(
                    "component App\n  view\n    column\n      text formatNumber(1.5, \"currency\", \"XXX\")\n      Show(label=\"ok\")\n{helper}"
                ),
                "type-format-style",
                4,
                r#"given `"XXX"`"#,
            ),
            (
                format!(
                    "component App\n  view\n    Show(label=formatNumber(1.5, \"currency\", \"XXX\"))\n{helper}"
                ),
                "type-format-style",
                3,
                r#"given `"XXX"`"#,
            ),
            (
                format!(
                    "component App\n  view\n    Show(label=(1.5).toFixed(-0))\n{helper}"
                ),
                "type-literal-digits",
                3,
                "given `-0`",
            ),
            (
                format!(
                    "component App\n  view\n    Card()\n      text formatNumber(1.5, \"decimal\", -1)\n{card}"
                ),
                "type-literal-digits",
                4,
                "given `-1`",
            ),
            (
                "component App\n  provide\n    label = formatNumber(1.5, \"currency\", \"XXX\")\n  view\n    Child()\ncomponent Child\n  inject\n    label: string\n  view\n    text label\n"
                    .to_string(),
                "type-format-style",
                3,
                r#"given `"XXX"`"#,
            ),
            (
                "component App\n  provide\n    unused = formatNumber(1.5, \"currency\", \"XXX\")\n  view\n    Child()\ncomponent Child\n  view\n    text \"ok\"\n"
                    .to_string(),
                "type-format-style",
                3,
                r#"given `"XXX"`"#,
            ),
            (
                "component App\n  view\n    Card()\n      text formatNumber(1.5, \"currency\", \"YYY\")\n      Price(code=\"XXX\")\ncomponent Card\n  slot\n  view\n    column\n      children\ncomponent Price\n  props\n    code: string\n  view\n    text formatNumber(1.5, \"currency\", code)\n"
                    .to_string(),
                "type-format-style",
                4,
                r#"given `"YYY"`"#,
            ),
            (
                "component App\n  view\n    Child()\ncomponent Child\n  view\n    text formatNumber(1.5, \"currency\", \"XXX\")\n"
                    .to_string(),
                "type-format-style",
                6,
                r#"given `"XXX"`"#,
            ),
            (
                format!(
                    "component App\n  view\n    Show(label=formatNumber(1.5, \"currency\", 2))\n{helper}"
                ),
                "type-format-style",
                3,
                "given `2`",
            ),
            (
                "component App\n  view\n    Price(code=2)\ncomponent Price\n  props\n    code: string\n  view\n    text formatNumber(1.5, \"currency\", code)\n"
                    .to_string(),
                "type-prop",
                3,
                "`code` expects `string`, given `number`",
            ),
        ] {
            let file = contract_syntax::parse(&src).unwrap();
            let errors = crate::check_all(&file, false, |_| false, None)
                .err()
                .expect(&src);
            if id != "type-prop" {
                assert_eq!(errors.len(), 1, "{src}: {errors:?}");
            }
            let e = &errors[0];
            assert_eq!((e.id, e.span.line), (id, line), "{src}: {e}");
            assert!(e.message.contains(given), "{src}: {e}");
        }
    }
}
