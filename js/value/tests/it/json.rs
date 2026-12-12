//! The lean codec against serde_json and std: the same trees, the same
//! errors at the same positions, and floats read as std reads them
//! (correctly rounded), which is where serde_json's reader can differ.

use exact_js_value::json::{self, Json, Number};

/// xorshift64*, deterministic.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// A number token and the value std reads it as, classified as serde_json
/// classifies integers.
fn number(rng: &mut Rng) -> (String, Number) {
    let text = match rng.below(9) {
        0 => rng.below(1000).to_string(),
        1 => format!("-{}", rng.below(1 << 40)),
        2 => rng.next().to_string(),
        3 => format!("{}{}", rng.next(), rng.below(1000)), // past u64
        4 => format!("{}", f64::from_bits(rng.next() >> 2) * 1e-3),
        5 => format!("{:e}", f64::from_bits(rng.next() >> 1)),
        6 => format!("{}.{}", rng.below(100_000), rng.next()),
        7 => format!(
            "-0.{:017}e{}",
            rng.next() % 100_000_000_000_000_000,
            rng.below(40) as i64 - 20
        ),
        _ => format!("{}e-{}", rng.below(1 << 53), rng.below(330)),
    };
    let integer = !text.contains(['.', 'e', 'E']);
    let value = match (integer, text.parse::<u64>(), text.parse::<i64>()) {
        (true, Ok(n), _) => Number::PosInt(n),
        (true, _, Ok(n)) if n < 0 => Number::NegInt(n),
        (true, _, _) if text == "-0" => Number::Float(-0.0),
        _ => Number::Float(text.parse::<f64>().unwrap()),
    };
    (text, value)
}

fn string(rng: &mut Rng) -> (String, String) {
    let pieces = [
        'a', 'é', '😀', '"', '\\', '/', '\n', '\t', '\u{0}', '\u{1f}', '\u{7f}', '\u{2028}', ' ',
        'z',
    ];
    let mut value = String::new();
    let mut text = String::from("\"");
    for _ in 0..rng.below(8) {
        let c = pieces[rng.below(pieces.len() as u64) as usize];
        value.push(c);
        let escape = rng.below(2) == 0;
        match c {
            '"' => text.push_str("\\\""),
            '\\' => text.push_str("\\\\"),
            c if (c as u32) < 0x20 => text.push_str(&format!("\\u{:04x}", c as u32)),
            '/' if escape => text.push_str("\\/"),
            c if escape && (c as u32) >= 0x10000 => {
                for unit in c.encode_utf16(&mut [0u16; 2]) {
                    text.push_str(&format!("\\u{unit:04X}"));
                }
            }
            c if escape => text.push_str(&format!("\\u{:04x}", c as u32)),
            c => text.push(c),
        }
    }
    text.push('"');
    (text, value)
}

/// A document and the tree it denotes.
fn document(rng: &mut Rng, depth: u32) -> (String, Json) {
    let space = |rng: &mut Rng| [" ", "", "\n", "\t", "\r\n "][rng.below(5) as usize].to_string();
    match rng.below(if depth > 4 { 6 } else { 8 }) {
        0 => ("null".into(), Json::Null),
        1 => ("true".into(), Json::Bool(true)),
        2 => ("false".into(), Json::Bool(false)),
        3 | 4 => {
            let (text, value) = number(rng);
            (text, Json::Number(value))
        }
        5 => {
            let (text, value) = string(rng);
            (text, Json::String(value))
        }
        6 => {
            let mut text = String::from("[");
            let mut items = Vec::new();
            for i in 0..rng.below(5) {
                if i > 0 {
                    text.push(',');
                }
                text.push_str(&space(rng));
                let (t, v) = document(rng, depth + 1);
                text.push_str(&t);
                text.push_str(&space(rng));
                items.push(v);
            }
            text.push(']');
            (text, Json::Array(items))
        }
        _ => {
            let mut text = String::from("{");
            let mut object = json::Object::new();
            for i in 0..rng.below(5) {
                if i > 0 {
                    text.push(',');
                }
                let (key_text, key) = string(rng);
                let (t, v) = document(rng, depth + 1);
                text.push_str(&format!(
                    "{}{key_text}{}:{}{t}",
                    space(rng),
                    space(rng),
                    space(rng)
                ));
                object.insert(key, v);
            }
            text.push('}');
            (text, Json::Object(object))
        }
    }
}

/// Every float in `serde`'s tree that differs from `expected`'s, bit for bit.
fn float_differences(expected: &Json, serde: &serde_json::Value, out: &mut Vec<(f64, f64)>) {
    match (expected, serde) {
        (Json::Number(Number::Float(a)), serde_json::Value::Number(n)) => {
            let b = n.as_f64().unwrap();
            if a.to_bits() != b.to_bits() {
                out.push((*a, b));
            }
        }
        (Json::Array(a), serde_json::Value::Array(b)) => {
            for (a, b) in a.iter().zip(b) {
                float_differences(a, b, out);
            }
        }
        (Json::Object(a), serde_json::Value::Object(b)) => {
            for (key, a) in a.iter() {
                float_differences(a, &b[key.as_str()], out);
            }
        }
        _ => {}
    }
}

/// `a` equals `b` with every float compared bit for bit (-0 is not 0).
fn same(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Number(Number::Float(x)), Json::Number(Number::Float(y))) => {
            x.to_bits() == y.to_bits()
        }
        (Json::Array(x), Json::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (Json::Object(x), Json::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|((kx, vx), (ky, vy))| kx == ky && same(vx, vy))
        }
        _ => a == b,
    }
}

#[test]
fn documents_parse_to_their_trees_and_serde_json_agrees_but_for_rounding() {
    let mut rng = Rng(0x1234_5678_9abc_def0);
    let mut differences = Vec::new();
    for _ in 0..20_000 {
        let (text, expected) = document(&mut rng, 0);
        let parsed = json::parse(text.as_bytes()).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert!(same(&parsed, &expected), "{text}\n{parsed:?}\n{expected:?}");
        // serde_json reads the same structure; its floats may miss by an ulp.
        let serde: serde_json::Value = serde_json::from_str(&text).unwrap();
        let before = differences.len();
        float_differences(&expected, &serde, &mut differences);
        if differences.len() == before {
            assert_eq!(serde_json::Value::from(parsed.clone()), serde, "{text}");
        }
        // Written back, it reads as the same tree, to us; serde_json reads
        // it as JSON (its floats, again, up to its rounding).
        let written = parsed.text();
        let again = json::parse(written.as_bytes()).unwrap();
        assert!(same(&again, &parsed), "{written}");
        let serde_again: serde_json::Value = serde_json::from_str(&written).unwrap();
        let mut misses = Vec::new();
        float_differences(&parsed, &serde_again, &mut misses);
        if misses.is_empty() {
            assert_eq!(
                serde_again,
                serde_json::Value::from(parsed.clone()),
                "{written}"
            );
        }
    }
    // Where serde_json's reader lands off the correctly rounded value (what
    // std, and JavaScript's Number(), read): the reason for the lean reader.
    eprintln!(
        "{} floats serde_json reads off by rounding; e.g. {:?}",
        differences.len(),
        &differences[..differences.len().min(3)]
    );
    for (correct, serde) in &differences {
        // Same sign and a few units in the last place apart.
        assert!(
            correct.to_bits().abs_diff(serde.to_bits()) <= 4,
            "{correct:e} vs {serde:e}"
        );
    }
}

#[test]
fn damaged_documents_fail_as_serde_json_fails_them() {
    let mut rng = Rng(0x0fed_cba9_8765_4321);
    let damage = b" \n\t\"\\{}[],:.-+0123456789eEnultrfas\x00\x1f\x7f\xc3\xa9\xff";
    for _ in 0..50_000 {
        let (text, _) = document(&mut rng, 0);
        let mut bytes = text.into_bytes();
        for _ in 0..1 + rng.below(3) {
            let at = rng.below(bytes.len() as u64 + 1) as usize;
            let byte = damage[rng.below(damage.len() as u64) as usize];
            match rng.below(3) {
                0 if at < bytes.len() => {
                    bytes.remove(at);
                }
                1 if at < bytes.len() => bytes[at] = byte,
                _ => bytes.insert(at, byte),
            }
        }
        let ours = json::parse(&bytes);
        let theirs = serde_json::from_slice::<serde_json::Value>(&bytes);
        match (&ours, &theirs) {
            (Err(a), Err(b)) => assert_eq!(
                a.to_string(),
                b.to_string(),
                "{:?}",
                String::from_utf8_lossy(&bytes)
            ),
            (Ok(a), Ok(b)) => {
                let mut differences = Vec::new();
                float_differences(a, b, &mut differences);
                if differences.is_empty() {
                    assert_eq!(
                        &serde_json::Value::from(a.clone()),
                        b,
                        "{:?}",
                        String::from_utf8_lossy(&bytes)
                    );
                }
            }
            _ => {
                // Only a number at the edge of f64's range may parse on one
                // side and overflow on the other.
                let message = ours
                    .as_ref()
                    .err()
                    .map(ToString::to_string)
                    .or(theirs.as_ref().err().map(ToString::to_string))
                    .unwrap();
                assert!(
                    message.starts_with("number out of range"),
                    "{:?}: {ours:?} vs {theirs:?}",
                    String::from_utf8_lossy(&bytes)
                );
            }
        }
    }
}

#[test]
fn edges_read_as_serde_json_reads_them() {
    let mut rounding = Vec::new();
    for text in [
        "0",
        "-0",
        "-0.0",
        "0.0e0",
        "1e-400",
        "-1e-400",
        "1e308",
        "1e309",
        "-1e309",
        "1.7976931348623157e308",
        "1.7976931348623158e308",
        "1.7976931348623159e308",
        "18446744073709551615",
        "18446744073709551616",
        "-9223372036854775808",
        "-9223372036854775809",
        "1e2147483647",
        "1e2147483648",
        "1e-2147483648",
        "0e2147483648",
        "-0e99999999999",
        "1.5e99999999999",
        "12.5e-99999999999",
        "\"\\ud83d\\ude00\"",
        "\"\\ud83d\"",
        "\"\\ud83d\\u0041\"",
        "\"\\ud83d\\\"",
        "\"\\ud83d x\"",
        "\"\\udc00\"",
        "\"\\u12\"",
        "\"\\uGGGG\"",
        "\"\\",
        "\"abc",
        "[1,2",
        "[1 2]",
        "{\"a\" 1}",
        "{\"a\":1 \"b\":2}",
        "{1:2}",
        "{\"a\":1,}",
        "[1,]",
        "[,1]",
        "tru",
        "nul",
        "fals",
        "truex",
        "\n\n  [\n 1,\n x]",
        "\u{feff}1",
        "1 2",
        "{\"a\":{\"b\":[1,{\"c\":}]}}",
    ] {
        let ours = json::parse(text.as_bytes())
            .map(serde_json::Value::from)
            .map_err(|e| e.to_string());
        let theirs = serde_json::from_str::<serde_json::Value>(text).map_err(|e| e.to_string());
        if ours != theirs {
            // Only where serde_json's reader misses the correctly rounded
            // value: there ours is std's, and JavaScript's Number(text).
            let std = text.parse::<f64>().unwrap();
            assert_eq!(ours, Ok(serde_json::Value::from(std)), "{text:?}");
            rounding.push(text);
        }
    }
    assert_eq!(
        rounding,
        ["1.7976931348623158e308"],
        "serde_json's reader overflows below f64::MAX + half an ulp"
    );
    // Nesting: serde_json's limit of 128.
    for depth in [126, 127, 128, 129] {
        let text = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
        let ours = json::parse(text.as_bytes())
            .map_err(|e| e.to_string())
            .err();
        let theirs = serde_json::from_str::<serde_json::Value>(&text)
            .map_err(|e| e.to_string())
            .err();
        assert_eq!(ours, theirs, "depth {depth}");
    }
}

#[test]
fn accessors_and_comparisons_answer_as_serde_json_does() {
    let text = br#"{"tag":2,"float":2.0,"neg":-3,"big":18446744073709551615,"s":"x","t":true,"n":null,"a":[1,"two"]}"#;
    let ours = json::parse(text).unwrap();
    let theirs: serde_json::Value = serde_json::from_slice(text).unwrap();
    for key in ["tag", "float", "neg", "big", "s", "t", "n", "a", "missing"] {
        let (a, b) = (&ours[key], &theirs[key]);
        assert_eq!(a.as_u64(), b.as_u64(), "{key}");
        assert_eq!(a.as_i64(), b.as_i64(), "{key}");
        assert_eq!(a.as_f64(), b.as_f64(), "{key}");
        assert_eq!(a.as_str(), b.as_str(), "{key}");
        assert_eq!(a.as_bool(), b.as_bool(), "{key}");
        assert_eq!(a.is_null(), b.is_null(), "{key}");
        assert_eq!(*a == 2, *b == 2, "{key}");
        assert_eq!(*a == true, *b == true, "{key}");
        assert_eq!(*a == "x", *b == "x", "{key}");
    }
    assert_eq!(ours["a"][1], "two");
    assert!(ours["a"][9].is_null());
    let mut built = json::object([("op", "answer".into()), ("id", 7u64.into())]);
    built["op"] = "resume".into();
    built["extra"] = Json::Array(vec![Json::Null]);
    assert_eq!(built.text(), r#"{"extra":[null],"id":7,"op":"resume"}"#);
}

#[test]
fn numbers_are_written_as_the_formatter_wrote_them() {
    // The reference: `{}` for integers; for a float, `{}` of its shortest
    // form and `.0` when that has no point or exponent.
    let reference = |n: &Number| match *n {
        Number::PosInt(n) => format!("{n}"),
        Number::NegInt(n) => format!("{n}"),
        Number::Float(n) if !n.is_finite() => "null".into(),
        Number::Float(n) => {
            let text = format!("{}", exact_num::Shortest(n));
            if text.contains(['.', 'e']) {
                text
            } else {
                text + ".0"
            }
        }
    };
    let mut rng = Rng(0x0dd_ba11);
    let mut numbers = vec![
        Number::PosInt(0),
        Number::PosInt(u64::MAX),
        Number::NegInt(-1),
        Number::NegInt(i64::MIN),
        Number::Float(0.0),
        Number::Float(-0.0),
        Number::Float(1e21),
        Number::Float(1e-7),
        Number::Float(f64::NAN),
    ];
    for _ in 0..20_000 {
        let bits = rng.next();
        numbers.push(Number::PosInt(bits >> rng.below(64)));
        numbers.push(Number::NegInt(-((bits >> 1) as i64) >> rng.below(63)));
        numbers.push(Number::Float(f64::from_bits(bits)));
    }
    for n in &numbers {
        assert_eq!(Json::Number(*n).text(), reference(n), "{n:?}");
    }
}

/// Inline and shared text with the same bytes cross the JSON bridge as one
/// text, both ways (Charlie, 2026-09-28, LLP 1017.003 "The value's text").
#[test]
fn inline_and_shared_text_are_one_text_across_the_bridge() {
    use exact_js_value::Shape;
    use exact_plan::Value;
    for s in [
        "",
        "bold",
        "exactly14bytes",
        "👍👍👍",
        "longer than fourteen bytes",
    ] {
        let (built, shared) = (Value::str(s), Value::str_shared_for_tests(s));
        let a = json::encode(&built, &Shape::String).unwrap();
        let b = json::encode(&shared, &Shape::String).unwrap();
        assert!(matches!(&a, Json::String(t) if t == s));
        assert!(same(&a, &b));
        let back = json::decode(&a, &Shape::String).unwrap();
        assert_eq!(back, built);
        assert_eq!(back, shared);
        assert_eq!(
            back.str_strong_count().is_none(),
            s.len() <= exact_plan::InlineStr::CAP,
            "decode picks inline for short text"
        );
    }
}

#[test]
fn a_wide_object_parses_in_time_independent_of_its_key_order() {
    // 50,000 members: inserting each in its sorted place moves ~1.25e9
    // members when the keys descend, seconds where one sort takes
    // milliseconds.
    let n = 50_000;
    let text = |keys: &mut dyn Iterator<Item = usize>| {
        let members: Vec<String> = keys.map(|i| format!("\"k{i:07}\":{i}")).collect();
        format!("{{{}}}", members.join(","))
    };
    let ascending = text(&mut (0..n));
    let descending = text(&mut (0..n).rev());
    let timed = |text: &str| {
        let start = std::time::Instant::now();
        let Json::Object(object) = json::parse(text.as_bytes()).unwrap() else {
            panic!("not an object");
        };
        let elapsed = start.elapsed();
        assert_eq!(object.len(), n);
        assert!(object.keys().zip(object.keys().skip(1)).all(|(a, b)| a < b));
        assert_eq!(
            object.get("k0000007"),
            Some(&Json::Number(Number::PosInt(7)))
        );
        elapsed
    };
    let (up, down) = (timed(&ascending), timed(&descending));
    assert!(
        down < up * 5 + std::time::Duration::from_millis(200),
        "descending keys took {down:?}, ascending {up:?}"
    );
}

#[test]
fn members_in_any_order_keep_the_last_of_a_repeated_key_as_serde_json_does() {
    for text in [
        r#"{"b":1,"a":2,"b":3,"c":{"z":1,"y":2,"z":3},"a":4}"#,
        r#"{"c":1,"b":2,"a":3,"b":4,"c":5}"#,
        r#"{"x":[{"q":1,"p":2}],"w":{},"x":null}"#,
    ] {
        let lean = json::parse(text.as_bytes()).unwrap();
        let serde: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(lean.to_string(), serde.to_string(), "{text}");
    }
    let text = r#"{"b":1,"a":2,"a"}"#;
    let lean = json::parse(text.as_bytes()).unwrap_err();
    let serde = serde_json::from_str::<serde_json::Value>(text).unwrap_err();
    assert_eq!(lean.to_string(), serde.to_string());
}

#[test]
fn string_scanning_handles_every_escape_and_utf8_byte_at_every_word_offset() {
    let specials: Vec<char> = (0u8..=0x1f)
        .map(char::from)
        .chain(['"', '\\', '\x7f', '\u{80}', 'é', '雨', '😀'])
        .collect();
    for ch in specials {
        for prefix_len in 0..=16 {
            for suffix_len in [0, 1, 7, 8, 9, 15, 16, 23] {
                let mut s = String::with_capacity(prefix_len + 4 + suffix_len);
                for _ in 0..prefix_len {
                    s.push('a');
                }
                s.push(ch);
                for _ in 0..suffix_len {
                    s.push('z');
                }
                let mut written = String::new();
                json::write_str(&s, &mut written);
                let expected = serde_json::to_string(&s).unwrap();
                assert_eq!(
                    written, expected,
                    "write_str mismatch for {ch:?} prefix={prefix_len} suffix={suffix_len}"
                );
                let parsed = json::parse(written.as_bytes()).unwrap();
                assert_eq!(parsed, Json::String(s.clone()));
                let direct =
                    exact_js_value::from_json_text(&written, &exact_js_value::Shape::String)
                        .unwrap();
                assert_eq!(direct.as_str(), Some(s.as_str()));
            }
        }
    }
    for raw in [b"\"ab\xffz\"", b"\"\\n\xffz\""] {
        let error = json::parse(raw).unwrap_err();
        assert_eq!(
            error.to_string(),
            "invalid unicode code point at line 1 column 4"
        );
    }
    // Unescaped raw control bytes inside a JSON string must fail at every SWAR offset.
    for ctrl in 0u8..=0x1f {
        for offset in 0..=16 {
            let mut raw = Vec::with_capacity(offset + 4);
            raw.push(b'"');
            raw.resize(1 + offset, b'x');
            raw.push(ctrl);
            raw.extend_from_slice(b"tail\"");
            let ours = json::parse(&raw).unwrap_err();
            let theirs = serde_json::from_slice::<serde_json::Value>(&raw).unwrap_err();
            assert_eq!(
                ours.to_string(),
                theirs.to_string(),
                "ctrl=0x{ctrl:02x} offset={offset}"
            );
        }
    }
}

#[test]
fn streaming_encode_text_matches_dom_encode_across_shapes_orders_and_errors() {
    use exact_js_value::Shape;
    use exact_plan::Value;

    let check = |value: &Value, shape: &Shape, label: &str| {
        let dom = json::encode(value, shape).map(|j| j.text());
        let direct = json::encode_text(value, shape);
        assert_eq!(direct, dom, "{label}");
        let mut out = String::from("prefix:");
        let written = json::write_value(value, shape, &mut out);
        match (&dom, &written) {
            (Ok(expected), Ok(())) => assert_eq!(&out["prefix:".len()..], expected, "{label}"),
            (Err(expected), Err(actual)) => {
                assert_eq!(actual, expected, "{label}");
                assert_eq!(out, "prefix:", "{label}: buffer must truncate on error");
            }
            _ => panic!("{label}: dom={dom:?}, written={written:?}"),
        }
    };

    let unsorted = Shape::Record(vec![
        ("zeta".into(), Shape::String),
        ("alpha".into(), Shape::Number),
        ("mid".into(), Shape::Option(Box::new(Shape::Bool))),
        ("quote\"key".into(), Shape::String),
    ]);
    let rows = Value::list(
        (0..8)
            .map(|i| {
                Value::record(vec![
                    Value::str(if i % 2 == 0 {
                        "plain text"
                    } else {
                        "line\n\"quoted\"\\é😀"
                    }),
                    Value::Number(if i == 0 { -0.0 } else { f64::from(i) * 1.5 }),
                    Value::Option((i % 3 != 0).then(|| std::rc::Rc::new(Value::Bool(i % 2 == 0)))),
                    Value::str("v"),
                ])
            })
            .collect(),
    );
    check(
        &rows,
        &Shape::List(Box::new(unsorted.clone())),
        "unsorted list",
    );

    let sorted = Shape::Record(vec![
        ("a".into(), Shape::Number),
        ("b".into(), Shape::Bool),
        ("c".into(), Shape::String),
    ]);
    let sorted_rows = Value::list(
        (0..6)
            .map(|i| {
                Value::record(vec![
                    Value::Number(f64::from(i)),
                    Value::Bool(true),
                    Value::str("ok"),
                ])
            })
            .collect(),
    );
    check(&sorted_rows, &Shape::List(Box::new(sorted)), "sorted list");

    // Wide record (> 16 fields) in descending key order exercises heap `RecordOrder` and `QuotedKeys`.
    let wide = Shape::Record(
        (0..20)
            .rev()
            .map(|i| (format!("f{i:02}"), Shape::Number))
            .collect(),
    );
    let wide_rows = Value::list(
        (0..5)
            .map(|r| {
                Value::record(
                    (0..20)
                        .map(|i| Value::Number(f64::from(r * 20 + i)))
                        .collect(),
                )
            })
            .collect(),
    );
    check(
        &wide_rows,
        &Shape::List(Box::new(wide)),
        "wide descending list",
    );

    // Duplicate field names keep last value, and validate overwritten fields in declared order.
    let dup = Shape::Record(vec![
        ("b".into(), Shape::Number),
        ("a".into(), Shape::String),
        ("b".into(), Shape::Bool),
    ]);
    check(
        &Value::record(vec![
            Value::Number(1.0),
            Value::str("ok"),
            Value::Bool(true),
        ]),
        &dup,
        "dup valid",
    );
    check(
        &Value::record(vec![
            Value::Number(f64::NAN),
            Value::str("ok"),
            Value::Bool(true),
        ]),
        &dup,
        "dup invalid overwritten field",
    );

    // Declared-order error precedence when two fields fail in an unsorted record:
    // field 0 ("zeta") is wrong shape, field 1 ("alpha") is non-finite.
    check(
        &Value::record(vec![
            Value::Bool(false),
            Value::Number(f64::INFINITY),
            Value::Option(None),
            Value::str("x"),
        ]),
        &unsorted,
        "unsorted declared-order error precedence",
    );
    // Reverse: field 0 is non-finite, field 1 is wrong shape.
    let rev_err = Shape::Record(vec![
        ("z".into(), Shape::Number),
        ("a".into(), Shape::Number),
    ]);
    check(
        &Value::record(vec![Value::Number(f64::NAN), Value::Bool(true)]),
        &rev_err,
        "unsorted declared-order nan before wrong type",
    );
    check(
        &Value::record(vec![Value::Number(1.0)]),
        &unsorted,
        "field count mismatch",
    );

    // Small record list (< 4 rows: exercises `quoted_keys = None`).
    let short_rows = Value::list(vec![
        Value::record(vec![
            Value::str("a"),
            Value::Number(1.0),
            Value::Option(None),
            Value::str("x"),
        ]),
        Value::record(vec![
            Value::str("b"),
            Value::Number(2.0),
            Value::Option(Some(std::rc::Rc::new(Value::Bool(true)))),
            Value::str("y"),
        ]),
    ]);
    check(
        &short_rows,
        &Shape::List(Box::new(unsorted.clone())),
        "short unsorted list (<4 rows)",
    );

    // Error on row > 0 with QuotedKeys active (list length >= 4), plus non-record item in List(Record).
    let bad_later_row = Value::list(
        (0..5)
            .map(|i| {
                Value::record(vec![
                    Value::str("ok"),
                    Value::Number(if i == 3 { f64::NAN } else { f64::from(i) }),
                    Value::Option(None),
                    Value::str("v"),
                ])
            })
            .collect(),
    );
    check(
        &bad_later_row,
        &Shape::List(Box::new(unsorted.clone())),
        "error on row 3 with QuotedKeys",
    );
    let non_record_item = Value::list(vec![
        Value::record(vec![
            Value::str("ok"),
            Value::Number(1.0),
            Value::Option(None),
            Value::str("v"),
        ]),
        Value::Number(99.0),
    ]);
    check(
        &non_record_item,
        &Shape::List(Box::new(unsorted)),
        "non-record item in list of records",
    );

    // Wide (> 16 field) record with duplicate keys and errors.
    let mut wide_dup_fields: Vec<(String, Shape)> = (0..18)
        .rev()
        .map(|i| (format!("k{i:02}"), Shape::Number))
        .collect();
    wide_dup_fields.push(("k05".into(), Shape::Bool));
    let wide_dup = Shape::Record(wide_dup_fields);
    let mut wide_dup_vals: Vec<Value> = (0..18).map(|i| Value::Number(f64::from(i))).collect();
    wide_dup_vals.push(Value::Bool(true));
    check(
        &Value::record(wide_dup_vals.clone()),
        &wide_dup,
        "wide dup valid",
    );
    wide_dup_vals[12] = Value::Number(f64::NAN);
    check(
        &Value::record(wide_dup_vals),
        &wide_dup,
        "wide dup invalid overwritten field",
    );
}
