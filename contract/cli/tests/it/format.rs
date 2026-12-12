//! `formatTime`, `formatDate` and `formatNumber` (LLP 1054.000.003): a
//! post's date line and its like count, formatted in the view from numbers
//! the view holds, so an optimistic `+1` is a view change.

use crate::source::{boxed, NoData, Source};
use exact_kernel::{Kernel, PropId};
use exact_runner::{Runner, Value};

const SRC: &str = r#"component App
  state createdAt = 1790000000000
  state offset = 0
  state likes = 1249
  action like
    likes = likes + 1
  action move(minutes: number)
    offset = minutes
  view
    column
      text `${formatDate(createdAt, offset, "medium")} at ${formatTime(createdAt, offset, "short")}` testId="stamp"
      text `Joined ${formatDate(createdAt, offset, "month-year")}` testId="joined"
      text (likes > 0 ? formatNumber(likes, "compact") : "") testId="likes"
"#;

fn text(r: &Runner<Source>, id: &str) -> String {
    let k = r.kernel();
    let key = k.find_by_test_id(id)[0];
    let node = k.node_by_key(key).unwrap();
    node.props.str(PropId::Text).unwrap_or("").to_string()
}

#[test]
fn a_date_input_s_day_key_has_a_label() {
    let src = r#"fn label(day: string): string = formatDate(day, -420, "medium")
component App
  state due = "2026-10-16"
  action pick(day: string)
    due = day
  view
    column
      input type="date" value=due change=pick
      text label(due) testId="due"
      text formatDate(due, 840, "iso") testId="key"
"#;
    let plan = contract::compile(src).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text(&r, "due"), "Oct 16, 2026");
    assert_eq!(text(&r, "key"), "2026-10-16");
    r.act("pick", vec![Value::str("2024-02-29")]).unwrap();
    assert_eq!(text(&r, "due"), "Feb 29, 2024");
    r.act("pick", vec![Value::str("2026-02-29")]).unwrap();
    assert_eq!(text(&r, "due"), "");
    for call in [
        r#"formatDate(true, 0, "medium")"#,
        r#"formatDate(["2026-10-16"], 0, "medium")"#,
        r#"formatDate(some("2026-10-16"), 0, "medium")"#,
        r#"formatTime("2026-10-16", 0, "short")"#,
    ] {
        let err =
            contract::compile(&format!("component A\n  view\n    text {call}\n")).unwrap_err();
        assert_eq!(err.id, "type-argument", "{call}: {err}");
    }
}

#[test]
fn a_post_s_date_and_count_are_formatted_in_the_view() {
    let plan = contract::compile(SRC).unwrap();
    assert_eq!(exact_runner::uses(&plan).to_string(), "format");
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    // 1790000000000 is 2026-09-21T14:13:20Z.
    assert_eq!(text(&r, "stamp"), "Sep 21, 2026 at 2:13 PM");
    assert_eq!(text(&r, "joined"), "Joined September 2026");
    assert_eq!(text(&r, "likes"), "1.2K");
    r.act("like", vec![]).unwrap();
    assert_eq!(text(&r, "likes"), "1.2K", "1,250 truncates");
    // UTC+14 is past midnight: the date moves with the time.
    r.act("move", vec![Value::Number(840.0)]).unwrap();
    assert_eq!(text(&r, "stamp"), "Sep 22, 2026 at 4:13 AM");
    // An offset past ±18 h is invalid, and invalid is blank.
    r.act("move", vec![Value::Number(1200.0)]).unwrap();
    assert_eq!(text(&r, "stamp"), " at ");
}

/// D9: a style is a string literal the roster lists, written at the call.
#[test]
fn a_style_is_a_listed_literal() {
    let refused = |from: &str, to: &str| {
        let src = SRC.replace(from, to);
        let e = contract::compile(&src).unwrap_err();
        assert_eq!(e.id, "type-format-style", "{to}: {e}");
        e.message
    };
    let m = refused(
        r#"formatDate(createdAt, offset, "medium")"#,
        r#"formatDate(createdAt, offset, "long")"#,
    );
    assert!(
        m.contains(r#"one of `"medium"`, `"month-year"`"#) && m.ends_with(r#"given `"long"`"#),
        "{m}"
    );
    refused(r#""compact")"#, r#"(likes > 1 ? "compact" : "compact"))"#);
    refused(r#"offset, "short")"#, r#"offset, `short`)"#);
    // LLP 1116.020 D8: `formatDay`'s mode likewise.
    let e = contract::compile(
        "component A\n  state m = \"day\"\n  view\n    text formatDay(0, 0, 0, m)\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "type-format-style", "{e}");
    assert!(
        e.message
            .contains(r#"one of `"day"`, `"day-time"`, `"list"`, `"section"`"#),
        "{e}"
    );
    // A wrapper can't forward a style: its parameter is an expression.
    let e = contract::compile(
        "fn day(t: number, s: string): string = formatDate(t, 0, s)\ncomponent A\n  view\n    text day(0, \"medium\")\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "type-format-style", "{e}");
    // A wrapper that writes its own literal is fine.
    contract::compile(
        "fn count(n: number): string = formatNumber(n, \"compact\")\ncomponent A\n  view\n    text count(3)\n",
    )
    .unwrap();
}

#[test]
fn the_roster_names_are_the_roster_s() {
    // An app's own `fn` shadows a roster entry of its name, so a roster
    // that gains a name never breaks an app that had it first (x2apps
    // files' `fn indexOf`, batch 6): every call in the program is the
    // app's, the built-in's arity and types no longer apply, and
    // `link-by-use` sees no roster call.
    for (src, shown) in [
        (
            "fn formatDate(t: number): string = `day ${t}`\ncomponent A\n  view\n    text formatDate(3) testId=\"x\"\n",
            "day 3",
        ),
        (
            "fn indexOf(xs: string[], p: string): number = 7\ncomponent A\n  state s = [\"a\", \"b\"]\n  view\n    text `${indexOf(s, \"b\")}` testId=\"x\"\n",
            "7",
        ),
        (
            "fn t(key: string): string = `[${key}]`\ncomponent A\n  view\n    text t(\"hi\") testId=\"x\"\n",
            "[hi]",
        ),
    ] {
        let plan = contract::compile(src).unwrap();
        assert_eq!(exact_runner::uses(&plan).to_string(), "", "{src}");
        let r = Runner::boot(
            plan,
            boxed(NoData),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        assert_eq!(text(&r, "x"), shown, "{src}");
    }
    let e = contract::compile("component A\n  view\n    text formatClockTime(0)\n").unwrap_err();
    assert_eq!(e.id, "type-unknown-function", "{e}");
    let e = contract::compile("component A\n  view\n    text formatDate(0, 0)\n").unwrap_err();
    assert_eq!(e.id, "type-arity", "{e}");
    assert!(
        e.message.contains(
            r#"formatDate(number | string, number, "medium" | "month-year" | "month-day" | "weekday" | "weekday-short" | "weekday-narrow" | "month" | "month-short" | "iso")"#
        ),
        "{e}"
    );
}

/// LLP 1054.000.003 D2 & D6.1 (expo/exact#2786): the five standalone weekday
/// and month `formatDate` styles work on epoch ms and day keys in `en-US` and
/// localized tables, link the `format` capability, and keep `"month-narrow"`
/// and non-literal styles refused.
#[test]
fn standalone_weekday_and_month_styles_compile_and_format() {
    let src = r#"component App
  state at = 1792108800000
  state day = "2026-10-16"
  view
    column
      text `${formatDate(at, 0, "weekday")} | ${formatDate(at, 0, "weekday-short")} | ${formatDate(at, 0, "weekday-narrow")} | ${formatDate(at, 0, "month")} | ${formatDate(at, 0, "month-short")}` testId="epoch"
      text `${formatDate(day, -420, "weekday")} | ${formatDate(day, 840, "weekday-short")} | ${formatDate(day, 0, "weekday-narrow")} | ${formatDate(day, 0, "month")} | ${formatDate(day, 0, "month-short")}` testId="day"
"#;
    let plan = contract::compile(src).unwrap();
    assert_eq!(exact_runner::uses(&plan).to_string(), "format");
    let r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text(&r, "epoch"), "Friday | Fri | F | October | Oct");
    assert_eq!(text(&r, "day"), "Friday | Fri | F | October | Oct");
    for bad in [r#""month-narrow""#, r#""weekday-long""#, "style"] {
        let e = contract::compile(&format!(
            "component A\n  state style = \"weekday\"\n  view\n    text formatDate(0, 0, {bad})\n"
        ))
        .unwrap_err();
        assert_eq!(e.id, "type-format-style", "{bad}: {e}");
    }
}

/// LLP 1102 §3.1–§3.4: a birthday field's text read as a number, a total
/// rounded as JavaScript rounds it, a day as `YYYY-MM-DD`, and an age in
/// whole years, through the compiler and the runner. Only `iso` links the
/// `format` capability; the reads are the core's.
#[test]
fn a_field_s_number_an_age_and_an_iso_day() {
    let src = r#"component App
  state field = " 12.5 "
  state born = "2024-02-29"
  derive amount = match parseNumber(field) { case some(n) => n, case none => 0 }
  derive age = match calendarDiff(born, "2025-02-28", "years") { case some(n) => n.toString(), case none => "?" }
  action type(s: string)
    field = s
  view
    column
      text `${round(amount)} ${ceil(amount)} ${round(-amount)}` testId="amount"
      text age testId="age"
"#;
    let plan = contract::compile(src).unwrap();
    assert_eq!(exact_runner::uses(&plan).to_string(), "");
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text(&r, "amount"), "13 13 -12");
    assert_eq!(text(&r, "age"), "0", "Feb 29 completes a year on Mar 1");
    r.act("type", vec![Value::str("12px")]).unwrap();
    assert_eq!(text(&r, "amount"), "0 0 0");
    let iso =
        "component App\n  view\n    text formatDate(1790000000000, 0, \"iso\") testId=\"x\"\n";
    let plan = contract::compile(iso).unwrap();
    assert_eq!(exact_runner::uses(&plan).to_string(), "format");
    let r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text(&r, "x"), "2026-09-21");
    // A unit is a listed literal, as a style is.
    let e = contract::compile(
        "component A\n  view\n    text (calendarDiff(\"2024-01-01\", \"2025-01-01\", \"days\") == none).toString()\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "type-format-style", "{e}");
    assert!(e.message.contains(r#"one of `"years"`, `"months"`"#), "{e}");
    let e =
        contract::compile("component A\n  view\n    text round(\"2\").toString()\n").unwrap_err();
    assert_eq!(e.id, "type-argument", "{e}");
}

/// LLP 1102 §3.2 (decided (c)), LLP 1054.000.003 D9: `toFixed` and
/// `formatDecimal` are linked `format` entries; `formatDecimal`'s `digits`
/// stays a whole-number literal (`0..=20`), while `toFixed`'s and
/// `formatNumber(..., "decimal", ...)`'s are checked at compile time when
/// written as literals.
#[test]
fn money_is_format_decimal_and_a_measure_is_to_fixed() {
    let src = r#"component App
  state price = 19.995
  state km = 1.005
  view
    column
      text `$${formatDecimal(round(price * 100), 2)}` testId="price"
      text `${km.toFixed(2)} km` testId="km"
"#;
    let plan = contract::compile(src).unwrap();
    assert_eq!(exact_runner::uses(&plan).to_string(), "format");
    let r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text(&r, "price"), "$20.00");
    assert_eq!(
        text(&r, "km"),
        "1.00 km",
        "the binary value of 1.005 is below it"
    );
    for (call, given) in [
        ("(1.5).toFixed(101)", "given `101`"),
        ("(1.5).toFixed(2.5)", "given `2.5`"),
        ("(1.5).toFixed(-1)", "given `-1`"),
        ("formatDecimal(5, 21)", "given `21`"),
        ("formatDecimal(5, -1)", "given `-1`"),
        ("formatDecimal(5, 1 + 1)", "given an expression"),
        (r#"formatNumber(1, "decimal", 101)"#, "given `101`"),
        (r#"formatNumber(1, "decimal", 1.5)"#, "given `1.5`"),
        (r#"formatNumber(1, "decimal", -1)"#, "given `-1`"),
    ] {
        let e = contract::compile(&format!("component A\n  view\n    text {call}\n")).unwrap_err();
        assert_eq!(e.id, "type-literal-digits", "{call}: {e}");
        assert!(e.message.contains(given), "{call}: {e}");
    }
    // `formatDecimal`'s digits stay a literal: a wrapper cannot forward them.
    let e = contract::compile(
        "fn dec_units(v: number, d: number): string = formatDecimal(v, d)\ncomponent A\n  view\n    text dec_units(100, 2)\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "type-literal-digits", "{e}");
    let e = contract::compile("component A\n  view\n    text \"1.5\".toFixed(2)\n").unwrap_err();
    assert_eq!(e.id, "type-argument", "{e}");
}

/// LLP 1054.000.003 D7/D9 (expo/exact#2786): `formatNumber`'s currency code and
/// decimal digit count, and `toFixed`'s digit count, take computed values of
/// their type; values outside the 24 codes or 0..=100 print `""`.
#[test]
fn computed_currency_code_and_digit_count_compile_and_format() {
    let codes: Vec<&str> = exact_plan::Stdlib::FormatNumber.params()[2]
        .split(" | ")
        .filter(|c| c.starts_with('"'))
        .map(|c| c.trim_matches('"'))
        .collect();
    let literals: String = codes
        .iter()
        .map(|c| {
            format!("      text formatNumber(1234.5, \"currency\", \"{c}\") testId=\"lit-{c}\"\n")
        })
        .collect();
    let src = format!(
        r#"fn dec(v: number, d: number): string = formatNumber(v, "decimal", d)
fn cur(v: number, c: string): string = formatNumber(v, "currency", c)
fn fix(v: number, d: number): string = v.toFixed(d)

component App
  state amount = 1.5
  state code = "USD"
  state n = 2
  state zero = 0
  action setCode(c: string)
    code = c
  action setDigits(d: number)
    n = d
  action setAmount(a: number)
    amount = a
  view
    column
      text formatNumber(amount, "currency", code) testId="cur"
      text formatNumber(amount, "decimal", n) testId="dec"
      text amount.toFixed(n) testId="fix"
      text formatNumber(amount, "decimal", zero / zero) testId="dec-nan"
      text formatNumber(amount, "decimal", 1 / zero) testId="dec-inf"
      text amount.toFixed(zero / zero) testId="fix-nan"
      text amount.toFixed(1 / zero) testId="fix-inf"
      text cur(amount, code) testId="fn-cur"
      text dec(amount, n) testId="fn-dec"
      text fix(amount, n) testId="fn-fix"
      Price(amount=amount, code=code, digits=n)
      LiteralPrice(amount=1.5, code="XXX", digits=-0)
{literals}
component Price
  props
    amount: number
    code: string
    digits: number
  view
    column
      text formatNumber(amount, "currency", code) testId="prop-cur"
      text formatNumber(amount, "decimal", digits) testId="prop-dec"
      text amount.toFixed(digits) testId="prop-fix"

component LiteralPrice
  props
    amount: number
    code: string
    digits: number
  view
    column
      text formatNumber(amount, "currency", code) testId="lit-prop-cur"
      text formatNumber(amount, "decimal", digits) testId="lit-prop-dec"
      text amount.toFixed(digits) testId="lit-prop-fix"
"#
    );
    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir = TempDir(std::env::temp_dir().join(format!(
        "exact-contract-format-computed-{}",
        std::process::id()
    )));
    std::fs::create_dir_all(dir.0.join("strings")).unwrap();
    std::fs::write(dir.0.join("app.contract"), &src).unwrap();
    std::fs::write(dir.0.join("strings/en.json"), "{}").unwrap();
    std::fs::write(dir.0.join("strings/de.json"), "{}").unwrap();
    let (plan, _) = contract::compile_path_all(&dir.0.join("app.contract"), false).unwrap();
    assert_eq!(exact_runner::uses(&plan).to_string(), "format");
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    for (locale, usd_15, dec_15, cad_12345) in [
        ("en-US", "$1.50", "1.50", "CA$1,234.50"),
        ("de-DE", "1,50\u{a0}$", "1,50", "1.234,50\u{a0}CA$"),
    ] {
        r.set_place(locale, "UTC", None).unwrap();
        r.act("setAmount", vec![Value::Number(1.5)]).unwrap();
        r.act("setCode", vec![Value::str("USD")]).unwrap();
        r.act("setDigits", vec![Value::Number(2.0)]).unwrap();
        for id in ["cur", "fn-cur", "prop-cur"] {
            assert_eq!(text(&r, id), usd_15, "{locale} {id}");
        }
        for id in ["dec", "fn-dec", "prop-dec"] {
            assert_eq!(text(&r, id), dec_15, "{locale} {id}");
        }
        for id in ["fix", "fn-fix", "prop-fix"] {
            assert_eq!(text(&r, id), "1.50", "{locale} {id}");
        }
        for id in ["dec-nan", "dec-inf", "fix-nan", "fix-inf"] {
            assert_eq!(text(&r, id), "", "{locale} {id}");
        }
        // Literal props substituted into a child keep their runtime semantics.
        assert_eq!(text(&r, "lit-prop-cur"), "", "{locale} lit-prop-cur");
        assert_eq!(text(&r, "lit-prop-dec"), "2", "{locale} lit-prop-dec");
        assert_eq!(text(&r, "lit-prop-fix"), "2", "{locale} lit-prop-fix");
        // Every one of the 24 codes computed equals its literal's string.
        r.act("setAmount", vec![Value::Number(1234.5)]).unwrap();
        for &c in &codes {
            r.act("setCode", vec![Value::str(c)]).unwrap();
            let want = text(&r, &format!("lit-{c}"));
            if c == "CAD" {
                assert_eq!(want, cad_12345, "{locale} CAD");
            }
            assert_eq!(text(&r, "cur"), want, "{locale} {c}");
            assert_eq!(text(&r, "prop-cur"), want, "{locale} prop {c}");
        }
        // Invalid computed codes print `""` without trapping.
        for bad in ["XXX", "usd", " USD", ""] {
            r.act("setCode", vec![Value::str(bad)]).unwrap();
            assert_eq!(text(&r, "cur"), "", "{locale} code {bad:?}");
        }
        // Invalid computed counts print `""`, and `-0` equals `0`.
        r.act("setAmount", vec![Value::Number(1.5)]).unwrap();
        for bad in [-1.0, 101.0, 2.5] {
            r.act("setDigits", vec![Value::Number(bad)]).unwrap();
            assert_eq!(text(&r, "dec"), "", "{locale} decimal {bad}");
            assert_eq!(text(&r, "fix"), "", "{locale} toFixed {bad}");
        }
        r.act("setDigits", vec![Value::Number(-0.0)]).unwrap();
        assert_eq!(text(&r, "dec"), "2", "{locale} decimal -0");
        assert_eq!(text(&r, "fix"), "2", "{locale} toFixed -0");
    }
}

/// Keyframe declarations are not component-expanded, so bad formatter literals
/// (including negated numbers) stay refused beside child components and beside
/// valid substituted-prop calls, without changing non-formatter roster calls or
/// enum-comparison handling; expanded views still infer and fold substituted
/// props cleanly.
#[test]
fn keyframes_still_refuse_bad_formatter_literals_beside_components() {
    let layouts = [
        (
            "single",
            "component App\n  view\n    text \"a\" animation=\"k 1s\"\n",
        ),
        (
            "two-components",
            "component App\n  view\n    column\n      text \"a\" animation=\"k 1s\"\n      Child()\ncomponent Child\n  view\n    text \"b\"\n",
        ),
        (
            "with-deferred-prop",
            "component App\n  view\n    column\n      text \"a\" animation=\"k 1s\"\n      Price(code=\"XXX\", digits=-1)\ncomponent Price\n  props\n    code: string\n    digits: number\n  view\n    column\n      text formatNumber(1.5, \"currency\", code)\n      text `${(1.5).toFixed(digits)}`\n",
        ),
    ];
    for (label, body) in layouts {
        for bad in [
            "(1).toFixed(101).length",
            "(1).toFixed(-1).length",
            "(1).toFixed(-0).length",
            r#"sum([0].map(i => i == 0 ? 1 : formatNumber(1, "currency", "XXX").length))"#,
            r#"sum([0].map(i => i == 0 ? 1 : formatNumber(1, "decimal", -1).length))"#,
            r#"sum([0].map(i => i == 0 ? 1 : formatNumber(1, "decimal", 101).length))"#,
        ] {
            let src = format!("keyframes k\n  from opacity={bad}\n  to opacity=1\n{body}");
            let err = contract::compile(&src).unwrap_err();
            assert_eq!(err.id, "lower-keyframes", "{label} {bad}: {err}");
        }
        // Computed values forwarded via a `fn` parameter and non-formatter calls
        // in untaken branches keep folding in keyframes.
        for ok in [
            "fn show(d: number): number = (1).toFixed(d).length\nkeyframes k\n  from opacity=show(-1)\n  to opacity=show(101)\n",
            "keyframes k\n  from opacity=(1).toFixed(0).length\n  to opacity=1\n",
            "keyframes k\n  from opacity=sum([0].map(i => i == 0 ? 1 : sum(range(-1))))\n  to opacity=1\n",
        ] {
            let src = format!("{ok}{body}");
            contract::compile(&src).unwrap_or_else(|e| panic!("{label} {ok}: {e}"));
        }
    }

    // Keyframe formatter checks stay independent of enum-comparison handling.
    let enum_kf = "enum Mode\n  \"a\"\n  \"b\"\nfn ms(): Mode[] = []\nkeyframes k\n  from opacity=max(ms().includes(\"a\") ? 0 : 1, 0)\n  to opacity=1\n";
    for (label, body) in layouts {
        let src = format!("{enum_kf}{body}");
        contract::compile(&src).unwrap_or_else(|e| panic!("{label} enum-kf: {e}"));
    }

    // Expanded view lowering still infers substituted-prop formatter calls as `string`
    // (for example refusing a computed string branch on `opacity`, rather than losing its type).
    let expanded_style = r#"component App
  state on = true
  view
    Price(on=on, code="XXX")
component Price
  props
    on: bool
    code: string
  view
    box opacity=(on ? 1 : formatNumber(1.5, "currency", code))
"#;
    let err = contract::compile(expanded_style).unwrap_err();
    assert_eq!(err.id, "lower-attr-type", "{err}");
}

/// LLP 1116 D8: a bill's grouped total, its currency and a share as a
/// percent, through the compiler and the runner: Intl's `en-US` forms, the
/// code written with `"currency"` only, and listed.
#[test]
fn a_total_its_currency_and_a_share() {
    let src = r#"component App
  state total = 1481.4666
  state share = 0.256
  action refund
    total = -5
  view
    column
      text formatNumber(total, "decimal") testId="grouped"
      text formatNumber(total, "currency", "USD") testId="usd"
      text formatNumber(total, "currency", "JPY") testId="yen"
      text formatNumber(share, "percent") testId="share"
      text formatNumber(total, "decimal", 2) testId="cents"
"#;
    let plan = contract::compile(src).unwrap();
    assert_eq!(exact_runner::uses(&plan).to_string(), "format");
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text(&r, "grouped"), "1,481.467");
    assert_eq!(text(&r, "usd"), "$1,481.47");
    assert_eq!(text(&r, "yen"), "¥1,481");
    assert_eq!(text(&r, "share"), "26%");
    assert_eq!(text(&r, "cents"), "1,481.47");
    r.act("refund", vec![]).unwrap();
    assert_eq!(text(&r, "usd"), "-$5.00");
    for (call, says) in [
        (
            r#"formatNumber(total, "currency")"#,
            "names its currency: an ISO 4217 code",
        ),
        (
            r#"formatNumber(total, "decimal", "USD")"#,
            r#"written only with `"currency"`"#,
        ),
        (
            r#"formatNumber(total, "currency", "XYZ")"#,
            r#"given `"XYZ"`"#,
        ),
        (r#"formatNumber(total, "money")"#, r#"given `"money"`"#),
        // expo/exact#491: a digit count is `decimal`'s only.
        (
            r#"formatNumber(total, "currency", 2)"#,
            r#"fraction digit count only with `"decimal"`"#,
        ),
        (
            r#"formatNumber(total, "percent", 0)"#,
            r#"fraction digit count only with `"decimal"`"#,
        ),
    ] {
        let e =
            contract::compile(&src.replace(r#"formatNumber(total, "decimal")"#, call)).unwrap_err();
        assert_eq!(e.id, "type-format-style", "{call}: {e}");
        assert!(e.message.contains(says), "{call}: {e}");
    }
    let e = contract::compile("component A\n  view\n    text formatNumber(1)\n").unwrap_err();
    assert_eq!(e.id, "type-arity", "{e}");
    assert!(
        e.message.contains(
            r#"formatNumber(number, "compact" | "decimal" | "currency" | "percent", "USD" | "EUR" | … | 0..=100?)"#
        ),
        "{e}"
    );
    // Listed currency codes in backticks are string literals, never shape type mismatches.
    let e = contract::compile(
        "shape USD\n  amount: number\nshape EUR\n  amount: number\ncomponent App\n  view\n    text formatNumber(1.5, \"currency\", 2)\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "type-format-style", "{e}");
    assert!(
        e.message
            .contains(r#"fraction digit count only with `"decimal"`"#)
            && !e.message.contains("have the same fields"),
        "{e}"
    );
}

#[test]
fn format_time_iso_formats_24_hour_seconds_without_loading_format_tables() {
    let src = r#"component App
  state at = 1790000000000
  state offset = 0
  action shift(ms: number, off: number)
    at = ms
    offset = off
  view
    column
      text formatTime(at, offset, "iso") testId="iso"
"#;
    let plan = contract::compile(src).unwrap();
    assert!(plan.format.is_none());
    assert_eq!(exact_runner::uses(&plan).to_string(), "");
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text(&r, "iso"), "14:13:20");
    r.act("shift", vec![Value::Number(-1000.0), Value::Number(0.0)])
        .unwrap();
    assert_eq!(text(&r, "iso"), "23:59:59");
    r.act("shift", vec![Value::Number(-0.5), Value::Number(0.0)])
        .unwrap();
    assert_eq!(text(&r, "iso"), "00:00:00");
    r.act("shift", vec![Value::Number(0.0), Value::Number(1081.0)])
        .unwrap();
    assert_eq!(text(&r, "iso"), "");
}
