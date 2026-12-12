//! The entries `vocab` answers for names no table lists: the attributes the
//! compiler consumes itself, and the headings.

use super::*;

#[test]
fn viewport_and_container_units_name_the_supported_lengths_and_their_limits() {
    let mut names = vec![
        "--json",
        "viewport-and-container-units",
        "viewport-units",
        "cqw",
    ];
    names.extend(
        exact_kernel::ViewportUnit::ALL
            .into_iter()
            .map(|unit| unit.name()),
    );
    let entries: Value = serde_json::from_str(&stdout(&vocab(&names))).unwrap();
    for entry in entries.as_array().unwrap() {
        assert_eq!(entry["concept"]["name"], "viewport-and-container-units");
        let answer = entry["concept"]["answer"].as_str().unwrap();
        assert!(answer.contains("calc(100vw - 100%)"));
        assert!(answer.contains("small, large and dynamic"));
        assert!(answer.contains("grid tracks"));
    }
    for source in entries[0]["concept"]["contract"].as_array().unwrap() {
        contract::compile(source.as_str().unwrap()).unwrap();
    }
    let text = stdout(&vocab(&["vw", "dvh", "cqw"]));
    assert_eq!(
        text.matches("viewport-and-container-units (a concept)")
            .count(),
        1
    );
}

#[test]
fn module_tags_distinguish_app_props_from_package_declarations() {
    let one: Value = serde_json::from_str(&stdout(&vocab(&["--json", "exact-map"]))).unwrap();
    let note = one["note"].as_str().unwrap();
    for expected in [
        "app.json's `modules`",
        "direct dependency's exact.json `views`",
        "an app module's other attributes are its props",
        "a package view accepts only its declared props and events",
        "standard box attributes",
        "press, change, hover, focus, blur, key, submit, load and message",
    ] {
        assert!(note.contains(expected), "missing {expected}: {note}");
    }
    let all: Value = serde_json::from_str(&stdout(&vocab(&["--json"]))).unwrap();
    assert_eq!(all["notes"]["modules"], note);
    for args in [&["exact-map"][..], &["--all"]] {
        let text = stdout(&vocab(args));
        assert!(text.contains(note), "{args:?}: {text}");
    }
}

#[test]
fn compiler_attributes_answer_in_text_json_and_listings() {
    for source in [
        "style Card\n  padding=12\ncomponent App\n  view\n    column class=Card -exact-row-look=\"platform\"\n      text \"a\"\n",
        "component App\n  state on = false\n  action flip(v: bool)\n    on = v\n  view\n    SwitchRow(id=\"a\", checked=on, set=flip)\ncomponent SwitchRow\n  props\n    id: string\n    checked: bool\n    set: action\n  parts\n    switch: control\n  view\n    row\n      input part=\"switch\" type=\"checkbox\" switch testId=id checked=checked change=set aria-label=\"x\"\n",
    ] {
        contract::compile(source).unwrap_or_else(|e| panic!("{e}\n{source}"));
    }
    let all: Value = serde_json::from_str(&stdout(&vocab(&["--json"]))).unwrap();
    let listing = stdout(&vocab(&["--all"]));
    for (name, accepts, rule) in [
        ("class", "class=(cond ? A : B)", "node's own attributes win"),
        ("part", "string literal", "parts"),
        ("-exact-row-look", "platform", "grouped list"),
    ] {
        let text = stdout(&vocab(&[name]));
        let one: Value = serde_json::from_str(&stdout(&vocab(&["--json", name]))).unwrap();
        let attr = &one["attribute"];
        assert_eq!(attr["name"], name, "{one}");
        assert_eq!(attr["kind"], "compile-time", "{one}");
        assert!(attr["accepts"].as_str().unwrap().contains(accepts), "{one}");
        assert!(attr["note"].as_str().unwrap().contains(rule), "{one}");
        for key in ["accepts", "only", "note"] {
            assert!(text.contains(attr[key].as_str().unwrap()), "{text}");
        }
        assert!(listing.contains(&format!("  {name} ")), "{name}");
        let listed: Vec<_> = all["attributes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["name"] == name)
            .collect();
        assert_eq!(listed, vec![attr], "{name}");
    }
}

#[test]
fn headings_answer_in_text_json_and_listings() {
    let all: Value = serde_json::from_str(&stdout(&vocab(&["--json"]))).unwrap();
    let listing = stdout(&vocab(&["--all"]));
    for level in 1..=6 {
        let name = format!("h{level}");
        contract::compile(&format!("component App\n  view\n    {name} \"Title\"\n")).unwrap();
        let text = stdout(&vocab(&[&name]));
        let one: Value = serde_json::from_str(&stdout(&vocab(&["--json", &name]))).unwrap();
        let tag = &one["tag"];
        assert_eq!(tag["name"], name);
        assert_eq!(tag["node"], "Text");
        assert_eq!(tag["positional"], "text");
        assert_eq!(
            tag["fixedProps"],
            serde_json::json!([
                { "prop": "accessibilityRole", "value": "heading" },
                { "prop": "accessibilityHeadingLevel", "value": level.to_string() },
            ])
        );
        let note = tag["note"].as_str().unwrap();
        assert_eq!(text.trim(), format!("{name}: {note}"));
        assert!(note.contains(&format!(
            "`text \"Title\" role=\"heading\" aria-level={level}`"
        )));
        assert!(listing.contains(&format!("  {name} ")), "{name}");
        let listed: Vec<_> = all["tags"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["name"] == name)
            .collect();
        assert_eq!(listed, vec![tag], "{name}");
    }
    let many: Value = serde_json::from_str(&stdout(&vocab(&["--json", "h2", "text"]))).unwrap();
    assert_eq!(many[0]["name"], "h2");
    assert_eq!(many[1]["name"], "text");
    for name in ["h0", "h7", "h01", "h+1"] {
        assert!(
            contract::compile(&format!("component App\n  view\n    {name} \"Title\"\n")).is_err()
        );
        assert_eq!(vocab(&[name]).status.code(), Some(1), "{name}");
        assert_eq!(vocab(&["--json", name]).status.code(), Some(1), "{name}");
    }
}

/// LLP 1043.000 §3 D1: the keywords `vocab` lists for a row are those the
/// compiler admits where the attribute is admitted, and the schema's
/// `refused` ones are named as refused, in text and JSON alike; `buttonStyle`
/// lists its names in JSON too.
#[test]
fn listed_keywords_compile_and_refused_ones_are_named() {
    let at = |attr: &str, v: &str| {
        match attr {
        "wrap-flow" => format!("component A\n  view\n    column position=\"relative\"\n      text \"x\"\n      box position=\"absolute\" wrap-flow=\"{v}\" width=40 height=40\n"),
        "user-select" => format!("component A\n  view\n    text \"x\" user-select=\"{v}\"\n"),
        _ => format!("component A\n  action go\n  view\n    button \"Go\" press=go buttonStyle=\"{v}\"\n"),
    }
    };
    for (attr, refused) in [
        (
            "wrap-flow",
            &["start", "end", "minimum", "maximum", "clear"][..],
        ),
        ("user-select", &["contain"]),
    ] {
        let one: Value = serde_json::from_str(&stdout(&vocab(&["--json", attr]))).unwrap();
        let row = &one["attribute"]["rows"][0];
        assert_eq!(row["refused"], serde_json::json!(refused), "{one}");
        let text = stdout(&vocab(&[attr]));
        assert!(
            text.contains(&format!("; refused: {}", refused.join("|"))),
            "{text}"
        );
        for v in row["values"].as_array().unwrap() {
            let v = v.as_str().unwrap();
            assert!(!refused.contains(&v), "{one}");
            contract::compile(&at(attr, v)).unwrap_or_else(|e| panic!("{attr}={v}: {e}"));
        }
        for v in refused {
            let error = contract::compile(&at(attr, v)).unwrap_err();
            assert!(error.message.contains("Write one of auto, "), "{error}");
        }
    }
    let one: Value = serde_json::from_str(&stdout(&vocab(&["--json", "buttonStyle"]))).unwrap();
    let names = one["attribute"]["values"].as_array().unwrap();
    assert_eq!(names.len(), 12, "{one}");
    for v in names {
        let v = v.as_str().unwrap();
        contract::compile(&at("buttonStyle", v)).unwrap_or_else(|e| panic!("{v}: {e}"));
    }
}

#[test]
fn top_and_bottom_vocab_list_anchor_rows_and_native_host_gaps() {
    for (attr, anchor_row) in [("top", "anchor_top"), ("bottom", "anchor_bottom")] {
        let one: Value = serde_json::from_str(&stdout(&vocab(&["--json", attr]))).unwrap();
        let rows = one["attribute"]["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{one}");
        assert_eq!(rows[0]["row"], attr, "{one}");
        assert!(rows[0].get("hosts").is_none(), "{one}");
        assert_eq!(rows[1]["row"], anchor_row, "{one}");
        assert_eq!(rows[1]["codec"], "anchorInset", "{one}");
        assert_eq!(
            rows[1]["values"],
            serde_json::json!(["anchor(top)", "anchor(center)", "anchor(bottom)"]),
            "{one}"
        );
        let hosts: Vec<_> = rows[1]["hosts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| (h["host"].as_str().unwrap(), h["fidelity"].as_str().unwrap()))
            .collect();
        assert_eq!(
            hosts,
            [
                ("ios", "best-effort"),
                ("macos", "best-effort"),
                ("android", "best-effort"),
                ("linux", "best-effort"),
                ("windows", "best-effort"),
            ],
            "{one}"
        );
        let text = stdout(&vocab(&[attr]));
        assert!(
            text.contains(anchor_row)
                && text.contains("ios, macos: differs:")
                && text.contains("android: differs:")
                && text.contains("linux, windows: differs:")
                && text.contains("no gap is recorded for the other hosts"),
            "{text}"
        );
    }
    let val: Value = serde_json::from_str(&stdout(&vocab(&["--json", "anchor(bottom)"]))).unwrap();
    assert_eq!(
        val["valueOf"],
        serde_json::json!(["bottom", "top"]),
        "{val}"
    );
}

#[test]
fn cbrt_and_atan2_answer_in_vocab_and_on_the_card() {
    let text = stdout(&vocab(&["cbrt", "atan2", "sqrt", "exp"]));
    for needle in [
        "cbrt: standard function",
        "signature: cbrt(number) -> number",
        "`cbrt(-8)` is `-2`",
        "write `cbrt(n)`",
        "atan2: standard function",
        "signature: atan2(number, number) -> number",
        "`atan2(0, 1)` is `0`",
        "write `atan2(y, x)`",
        "sqrt: standard function",
        "signature: sqrt(number) -> number",
        "`sqrt(9)` is `3`",
        "write `sqrt(n)`",
        "exp: standard function",
        "signature: exp(number) -> number",
        "`exp(0)` is `1`",
        "write `exp(n)`",
    ] {
        assert!(text.contains(needle), "missing {needle}:\n{text}");
    }
    let card = stdout(&vocab(&[]));
    assert!(card.contains("cbrt|exp|sqrt(x) -> number"), "{card}");
    assert!(card.contains("atan2(y, x) -> number"), "{card}");
}

#[test]
fn fold_accents_answers_in_vocab_and_on_the_card() {
    let text = stdout(&vocab(&["foldAccents"]));
    for needle in [
        "foldAccents: standard function",
        "signature: foldAccents(string) -> string",
        "NFD",
        "Hangul syllables",
        "fold_accents",
        "`foldAccents(\"CALÉ\".toLowerCase())` is `\"cale\"`",
    ] {
        assert!(text.contains(needle), "missing {needle}:\n{text}");
    }
    let card = stdout(&vocab(&[]));
    assert!(card.contains("foldAccents(text) -> string"), "{card}");
}

#[test]
fn transform_vocab_names_the_box_refusal_and_individual_properties() {
    let text = stdout(&vocab(&["transform"]));
    let json: Value = serde_json::from_str(&stdout(&vocab(&["--json", "transform"]))).unwrap();
    assert!(text.contains("only on SVG elements"), "{text}");
    assert!(json["attribute"]["only"]
        .as_str()
        .unwrap()
        .contains("SVG elements"));
    for host in ["macos", "android"] {
        assert!(
            text.contains(&format!("{host}, on a box: differs")),
            "{host}: {text}"
        );
    }
    assert!(text.contains("selection handles"), "{text}");
    for host in ["ios", "linux", "windows"] {
        assert!(!text.contains(host), "unexpected {host}: {text}");
    }
    assert!(
        json["attribute"]["rows"][0]["hosts"]
            .as_array()
            .is_some_and(|hosts| {
                hosts.len() == 2
                    && ["macos", "android"].iter().zip(hosts).all(|(host, h)| {
                        h["host"] == *host && h["on"] == "box" && h["fidelity"] == "best-effort"
                    })
            }),
        "expected the macos and android best-effort box entries in {json}"
    );
    for note in [text.as_str(), json["attribute"]["note"].as_str().unwrap()] {
        for expected in [
            "`transform`",
            "2D function list",
            "LLP 1055.000 D5",
            "LLP 1077 D8",
            "`translate`",
            "`rotate`",
            "`scale`",
            "`transform-origin`",
        ] {
            assert!(note.contains(expected), "{expected}: {note}");
        }
    }
}

#[test]
fn backdrop_and_motion_vocab_state_their_working_forms_and_host_limits() {
    let backdrop = stdout(&vocab(&["::backdrop"]));
    for needle in [
        "backdrop-filter=\"blur(10px)\"",
        "dark in the dark appearance",
        "`opacity` in `::backdrop` is refused",
    ] {
        assert!(backdrop.contains(needle), "missing {needle}:\n{backdrop}");
    }
    let motion = stdout(&vocab(&["motion"]));
    assert!(!motion.contains("children jump"), "{motion}");
    for needle in ["children ride", "centre only"] {
        assert!(motion.contains(needle), "missing {needle}:\n{motion}");
    }
}

#[test]
fn optional_bool_aria_props_advertise_option_bool_and_absence_in_vocab() {
    let listing = stdout(&vocab(&["--all"]));
    for attr in [
        "aria-selected",
        "aria-expanded",
        "aria-disabled",
        "aria-busy",
        "aria-hidden",
        "aria-modal",
        "aria-required",
        "aria-atomic",
        "aria-multiselectable",
        "aria-readonly",
    ] {
        let doc: Value = serde_json::from_str(&stdout(&vocab(&["--json", attr]))).unwrap();
        assert_eq!(
            doc["attribute"]["type"], "bool | option<bool>",
            "{attr}: {doc}"
        );
        let accepts = doc["attribute"]["accepts"].as_str().unwrap_or_default();
        assert!(
            accepts.contains("option<bool>") && accepts.contains("`none` leaves the attribute out"),
            "{attr}: {accepts}"
        );
        let text = stdout(&vocab(&[attr]));
        assert!(
            text.contains("bool | option<bool>")
                && text.contains("`none` leaves the attribute out"),
            "{attr}: {text}"
        );
        assert!(
            listing.contains(&format!("  {attr:<28} bool | option<bool>")),
            "{attr} missing from listing"
        );
    }
    for (attr, word, omits_empty) in [
        ("aria-checked", "\"mixed\"", true),
        ("aria-pressed", "\"mixed\"", true),
        ("aria-invalid", "\"spelling\"", false),
        ("aria-haspopup", "\"menu\"", true),
        ("aria-current", "\"page\"", true),
    ] {
        let doc: Value = serde_json::from_str(&stdout(&vocab(&["--json", attr]))).unwrap();
        assert_eq!(
            doc["attribute"]["type"], "str | bool | option<bool>",
            "{attr}: {doc}"
        );
        let accepts = doc["attribute"]["accepts"].as_str().unwrap_or_default();
        assert!(
            accepts.contains("option<bool>")
                && accepts.contains(word)
                && accepts.contains("leaves the attribute out"),
            "{attr}: {accepts}"
        );
        assert_eq!(
            accepts.contains("`none` or `\"\"`"),
            omits_empty,
            "{attr}: {accepts}"
        );
        let text = stdout(&vocab(&[attr]));
        assert!(
            text.contains("str | bool | option<bool>") && text.contains("leaves the attribute out"),
            "{attr}: {text}"
        );
        assert!(
            listing.contains(&format!("  {attr:<28} str | bool | option<bool>")),
            "{attr} missing from listing"
        );
    }
    for (attr, want_type) in [
        ("aria-sort", "str"),
        ("aria-live", "str"),
        ("aria-label", "str"),
        ("disabled", "bool"),
    ] {
        let doc: Value = serde_json::from_str(&stdout(&vocab(&["--json", attr]))).unwrap();
        assert_eq!(doc["attribute"]["type"], want_type, "{attr}: {doc}");
        assert!(doc["attribute"].get("accepts").is_none(), "{attr}: {doc}");
    }
}
