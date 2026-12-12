//! The formatters in locales other than `en-US` against the web's `Intl`
//! (LLP 1054.000.003 D6, amended 2026-11-12): each row of
//! `format_locales.json` (written by `contract/lower/cldr/formats.mjs
//! --oracle` from Bun 1.4.2, ICU 78.1) through the format data the compiler
//! bakes for a table of that locale, Gregorian dates at a fixed offset.
//! `formatDay`'s relative words take the medium date's place in Intl's
//! `{ dateStyle: "medium", timeStyle: "short" }`, as Foundation's relative
//! formatting puts them.

use exact_plan::builder::PlanBuilder;
use exact_plan::{Plan, Stdlib, TypeKind, Value};
use exact_runner::formatting;

/// A plan whose tables are `tags`, each with its locale's format data.
fn plan(tags: &[&str]) -> Plan {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let string = b.primitive(TypeKind::String);
    let init = b.constant(&Value::str(tags[0]));
    let locale = b.slot("#locale", string, init);
    let init = b.constant(&Value::str(tags[0]));
    let format = b.slot("#format", string, init);
    for tag in tags {
        b.locale(tag, false, &contract_lower::formats::record(tag), &[]);
    }
    b.set_locale(locale);
    b.set_format(format);
    b.finish().expect("a plan with format data")
}

fn rows() -> Vec<(String, Stdlib, Vec<Value>, String)> {
    let text = include_str!("format_locales.json");
    let file: serde_json::Value = serde_json::from_str(text).unwrap();
    file["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let args = row[2]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| match a {
                    serde_json::Value::Number(n) => Value::Number(n.as_f64().unwrap()),
                    serde_json::Value::String(s) if s == "-0" => Value::Number(-0.0),
                    serde_json::Value::String(s) => Value::str(s),
                    other => panic!("{other}"),
                })
                .collect();
            (
                row[0].as_str().unwrap().to_owned(),
                Stdlib::from_name(row[1].as_str().unwrap()).unwrap(),
                args,
                row[3].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn every_formatter_is_intl_s_in_each_locale() {
    let rows = rows();
    let mut tags: Vec<&str> = rows
        .iter()
        .map(|r| r.0.split(' ').next().unwrap())
        .collect();
    tags.dedup();
    let plan = plan(&tags);
    let mut wrong = Vec::new();
    for (locale, f, mut args, want) in rows.clone() {
        args.push(Value::str(&locale));
        let got = formatting(f, &args, &plan);
        if got != Some(Value::str(&want)) {
            wrong.push(format!(
                "{locale} {}{args:?}: {got:?}, Intl {want:?}",
                f.name()
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} rows:\n{}",
        wrong.len(),
        rows.len(),
        wrong.join("\n")
    );
}

#[test]
fn day_keys_use_the_table_s_date_formats() {
    let tags = ["de", "fr", "pl", "ar-EG"];
    let plan = plan(&tags);
    for (key, midnight) in [
        ("2024-02-29", 1_709_164_800_000.0),
        ("0001-01-01", -62_135_596_800_000.0),
        ("9999-12-31", 253_402_214_400_000.0),
    ] {
        for tag in tags {
            for style in [
                "medium",
                "month-year",
                "month-day",
                "weekday",
                "weekday-short",
                "weekday-narrow",
                "month",
                "month-short",
                "iso",
            ] {
                let want = formatting(
                    Stdlib::FormatDate,
                    &[
                        Value::Number(midnight),
                        Value::Number(0.0),
                        Value::str(style),
                        Value::str(tag),
                    ],
                    &plan,
                );
                assert_ne!(want, Some(Value::str("")));
                for offset in [-1080.0, 0.0, 1080.0] {
                    let got = formatting(
                        Stdlib::FormatDate,
                        &[
                            Value::str(key),
                            Value::Number(offset),
                            Value::str(style),
                            Value::str(tag),
                        ],
                        &plan,
                    );
                    assert_eq!(got, want, "{key} {tag} {style} {offset}");
                }
                for (key, offset) in [("1900-02-29", 0.0), (key, 1081.0)] {
                    assert_eq!(
                        formatting(
                            Stdlib::FormatDate,
                            &[
                                Value::str(key),
                                Value::Number(offset),
                                Value::str(style),
                                Value::str(tag)
                            ],
                            &plan,
                        ),
                        Some(Value::str("")),
                    );
                }
            }
        }
    }
    // Standalone forms are probed alone, never cut from another pattern:
    // `de` prints `"Sep"` standalone vs `"21. Sept."` in `month-day`; `pl`
    // prints nominative `"styczeń"` standalone; `fr` keeps lowercase `"vendredi"`.
    let fmt = |key: &str, style: &str, tag: &str| {
        formatting(
            Stdlib::FormatDate,
            &[
                Value::str(key),
                Value::Number(0.0),
                Value::str(style),
                Value::str(tag),
            ],
            &plan,
        )
    };
    assert_eq!(
        fmt("2026-09-21", "month-short", "de"),
        Some(Value::str("Sep"))
    );
    assert_eq!(
        fmt("2026-09-21", "month-day", "de"),
        Some(Value::str("21. Sept."))
    );
    assert_eq!(
        fmt("2026-01-05", "month", "pl"),
        Some(Value::str("styczeń"))
    );
    assert_eq!(
        fmt("2026-10-16", "weekday", "fr"),
        Some(Value::str("vendredi"))
    );
    assert_eq!(
        fmt("2026-10-16", "weekday-short", "fr"),
        Some(Value::str("ven."))
    );
    assert_eq!(
        fmt("2026-10-16", "weekday-narrow", "fr"),
        Some(Value::str("V"))
    );
    // Still refused in a localized table too, even on invalid input.
    assert_eq!(fmt("2026-01-05", "month-narrow", "de"), None);
    assert_eq!(fmt("not-a-date", "month-narrow", "de"), None);
}

/// The fixture's records, which the JS target's test formats with, are the
/// compiler's.
#[test]
fn the_fixture_s_records_are_the_compiler_s() {
    let file: serde_json::Value =
        serde_json::from_str(include_str!("format_locales.json")).unwrap();
    let records = file["records"].as_object().unwrap();
    assert!(records.len() > 20);
    for (tag, record) in records {
        assert_eq!(
            record.as_str(),
            Some(contract_lower::formats::record(tag).as_str()),
            "{tag}"
        );
    }
}

/// `en`'s data prints what the runner's own `en-US` forms print, row for
/// row, so a plan that bakes it for an `en` table beside another formats
/// English as one with no data does.
#[test]
fn en_s_data_is_the_built_in_en_us() {
    let plan = plan(&["en", "de"]);
    let mut checked = 0;
    for (locale, f, args, _) in rows() {
        if locale != "en" || f == Stdlib::FormatTime {
            continue;
        }
        let mut with = args.clone();
        with.push(Value::str("en"));
        let mut without = args;
        without.push(Value::str(""));
        assert_eq!(
            formatting(f, &with, &plan),
            formatting(f, &without, &plan),
            "{} {with:?}",
            f.name()
        );
        checked += 1;
    }
    assert!(checked > 100);
}

/// A table CLDR lists none of the prefixes of formats as `en`; a table's
/// region and script choose among CLDR's (`de-CH`'s apostrophes, `ar-EG`'s
/// digits); a table is named whole, extension and all; only `h12` and `h23`
/// force an hour cycle, the viewer's after a space, else the name's own.
#[test]
fn a_table_formats_as_its_nearest_listed_locale() {
    let record = contract_lower::formats::record;
    assert_eq!(record("tlh"), record("en"));
    assert_eq!(record("de-AT-x-private"), record("de-AT"));
    assert_ne!(record("de-CH"), record("de"));
    assert_eq!(record("DE-ch"), record("de-CH"));
    assert!(contract_lower::formats::records(["en", "en-US"]).is_none());
    assert!(contract_lower::formats::records(["en", "fr"]).is_some());
    let plan = plan(&["de", "de-u-ca-gregory", "de-u-hc-h12"]);
    let at = |locale: &str| {
        formatting(
            Stdlib::FormatTime,
            &[
                Value::Number(1790000000000.0),
                Value::Number(0.0),
                Value::str("short"),
                Value::str(locale),
            ],
            &plan,
        )
    };
    assert_eq!(at("de"), Some(Value::str("14:13")));
    assert_eq!(at("de h12"), Some(Value::str("02:13 PM")));
    assert_eq!(at("de h11"), Some(Value::str("14:13")));
    assert_eq!(at("de-u-ca-gregory"), Some(Value::str("14:13")));
    assert_eq!(at("de-u-ca-gregory h12"), Some(Value::str("02:13 PM")));
    assert_eq!(at("de-u-hc-h12"), Some(Value::str("02:13 PM")));
    // The format slot's spelling: the name's own cycle stands over the viewer's.
    let tag = exact_plan::strings::format_tag;
    assert_eq!(
        tag("de-u-ca-gregory", "en-US-u-hc-h12"),
        "de-u-ca-gregory h12"
    );
    assert_eq!(tag("de-u-hc-h12", "en-US-u-hc-h23"), "de-u-hc-h12");
    assert_eq!(tag("de", "en-US-u-rg-gbzzzz-hc-h23"), "de h23");
    assert_eq!(tag("de", "de-DE-u-hc-h11"), "de");
    // A table the plan lacks is refused, never guessed.
    assert_eq!(at("fr"), None);
}

/// LLP 1054.000.003 D7/D9: computed currency codes and digit counts in `en-US`
/// (`""`) and a baked locale (`"de"`). Every listed code formats as its oracle
/// row; an unlisted code or an out-of-range digit count prints `""`, and `-0`
/// is 0.
#[test]
fn computed_codes_and_digits_print_blank_outside_the_rule_in_en_and_de() {
    let plan = plan(&["de"]);
    let codes: Vec<&str> = Stdlib::FormatNumber.params()[2]
        .split(" | ")
        .filter(|c| c.starts_with('"'))
        .map(|c| c.trim_matches('"'))
        .collect();
    assert_eq!(codes.len(), 24);
    let oracle: std::collections::BTreeMap<(String, String), String> = rows()
        .into_iter()
        .filter_map(|(loc, f, args, want)| {
            if !matches!(loc.as_str(), "en" | "de") || f != Stdlib::FormatNumber {
                return None;
            }
            if args.first().and_then(Value::as_number) != Some(-1234.5)
                || args.get(1).and_then(Value::as_str) != Some("currency")
            {
                return None;
            }
            let code = args.get(2)?.as_str()?.to_owned();
            Some(((loc, code), want))
        })
        .collect();
    assert_eq!(oracle.len(), 48);
    assert_eq!(oracle[&("de".into(), "CAD".into())], "-1.234,50\u{a0}CA$");
    for (loc, oracle_loc) in [("", "en"), ("de", "de")] {
        for &code in &codes {
            let want = &oracle[&(oracle_loc.to_owned(), code.to_owned())];
            let got = formatting(
                Stdlib::FormatNumber,
                &[
                    Value::Number(-1234.5),
                    Value::str("currency"),
                    Value::str(code),
                    Value::str(loc),
                ],
                &plan,
            );
            assert_eq!(got, Some(Value::str(want)), "{loc:?} {code}");
        }
        for bad in ["XXX", "usd", " USD", "", "toString", "__proto__"] {
            assert_eq!(
                formatting(
                    Stdlib::FormatNumber,
                    &[
                        Value::Number(1.5),
                        Value::str("currency"),
                        Value::str(bad),
                        Value::str(loc),
                    ],
                    &plan,
                ),
                Some(Value::str("")),
                "{loc:?} code {bad:?}"
            );
        }
        for bad in [-1.0, 101.0, 2.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                formatting(
                    Stdlib::FormatNumber,
                    &[
                        Value::Number(1.5),
                        Value::str("decimal"),
                        Value::Number(bad),
                        Value::str(loc),
                    ],
                    &plan,
                ),
                Some(Value::str("")),
                "{loc:?} decimal digits {bad}"
            );
        }
        for n in [1.5, -0.0] {
            let neg_zero = formatting(
                Stdlib::FormatNumber,
                &[
                    Value::Number(n),
                    Value::str("decimal"),
                    Value::Number(-0.0),
                    Value::str(loc),
                ],
                &plan,
            );
            let pos_zero = formatting(
                Stdlib::FormatNumber,
                &[
                    Value::Number(n),
                    Value::str("decimal"),
                    Value::Number(0.0),
                    Value::str(loc),
                ],
                &plan,
            );
            assert_eq!(neg_zero, pos_zero, "{loc:?} decimal -0 for {n}");
        }
        assert_eq!(
            formatting(
                Stdlib::FormatNumber,
                &[
                    Value::Number(1.5),
                    Value::str("currency"),
                    Value::Number(2.0),
                    Value::str(loc),
                ],
                &plan,
            ),
            None,
            "{loc:?} non-string currency code traps"
        );
    }
    for bad in [-1.0, 101.0, 2.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            formatting(
                Stdlib::ToFixed,
                &[Value::Number(1.5), Value::Number(bad)],
                &plan
            ),
            Some(Value::str("")),
            "toFixed digits {bad}"
        );
        assert_eq!(
            formatting(
                Stdlib::ToFixed,
                &[Value::Number(1e21), Value::Number(bad)],
                &plan
            ),
            Some(Value::str("")),
            "toFixed 1e21 digits {bad}"
        );
    }
    for n in [1.5, -0.0] {
        assert_eq!(
            formatting(
                Stdlib::ToFixed,
                &[Value::Number(n), Value::Number(-0.0)],
                &plan
            ),
            formatting(
                Stdlib::ToFixed,
                &[Value::Number(n), Value::Number(0.0)],
                &plan
            ),
            "toFixed -0 for {n}"
        );
    }
}
