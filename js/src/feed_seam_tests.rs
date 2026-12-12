//! Run alone with `cargo test -p exact-js --lib feed_seam_phase_costs -- --ignored --nocapture`.
use super::*;
use std::cell::RefCell;
use std::time::Duration;

const SOURCE: &str = "feed";
const APP: &str = "test.feed-seam";
const GRANTS: &str = "net.fetch https://feed.test";
const HBC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/feed-seam.hbc"));
const PROBE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/prelude-with-feed-probe.hbc"));
const WARMUP: usize = 5;
const SAMPLES: usize = 25;

thread_local! {
    static MARKS: RefCell<Vec<(String, Instant)>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn mark(name: &str) {
    let at = Instant::now();
    MARKS.with_borrow_mut(|marks| marks.push((name.to_owned(), at)));
}

fn feed(rows: usize) -> Outcome {
    let ascii = "The feed describes each item in enough detail to fill out its row. ".repeat(5);
    let unicode = "雨の日の便り · café · 😀 ".repeat(8);
    let entries: Vec<_> = (0..rows)
        .map(|id| {
            let mut row = serde_json::json!({
                "source_id": id, "headline": format!("Feed item {id}"),
                "description": if id % 10 == 0 { &unicode } else { &ascii },
                "category": "Updates and announcements", "author": "The news desk",
                "rank": id + 11, "available": id % 3 == 0,
            });
            if id % 5 != 0 {
                row["annotation"] = "Published this week".into();
            }
            row
        })
        .collect();
    Outcome::Response(exact_runner::Response {
        status: 200,
        headers: vec![("content-type".into(), "application/json".into())],
        body: serde_json::to_vec(&entries).unwrap(),
    })
}

fn setup(source: &str, probe: bool) -> Module {
    let mut module = Module::new(HBC.to_vec(), APP, GRANTS);
    module.set_budget_ms(f64::INFINITY);
    module.set_max_heap(256 << 20);
    if probe {
        let engine = module.load_engine_with_prelude(PROBE).unwrap();
        module.install(engine).unwrap();
    } else {
        module.load().unwrap();
    }
    let fields = [
        ("id", Shape::Number),
        ("title", Shape::String),
        ("summary", Shape::String),
        ("category", Shape::String),
        ("author", Shape::String),
        ("rank", Shape::Number),
        ("available", Shape::Bool),
        ("annotation", Shape::Option(Box::new(Shape::String))),
    ];
    module.sigs.insert(
        source.into(),
        Sig {
            params: Vec::new(),
            result: Shape::List(Box::new(Shape::Record(
                fields
                    .into_iter()
                    .map(|(key, ty)| (key.into(), ty))
                    .collect(),
            ))),
            rows: Default::default(),
        },
    );
    module
}

fn check_rows(value: Value, rows: usize) {
    let Value::List(items) = value else {
        panic!("the reply was not a list");
    };
    assert_eq!(items.len(), rows);
}

fn whole(feed: Outcome, rows: usize) -> Duration {
    let mut module = setup(SOURCE, false);
    let mut store = Store::new(GRANTS, Vec::<(String, Vec<u8>)>::new());
    assert!(matches!(
        module.begin(Some(&mut store), None, SOURCE, &[]).unwrap(),
        Answer::Later(_)
    ));
    let started = Instant::now();
    let result = module
        .resume(Some(&mut store), None, SOURCE, &[], feed)
        .unwrap();
    let elapsed = started.elapsed();
    let Answer::Now(value) = result else {
        panic!("a single fetch should complete the answer");
    };
    check_rows(value, rows);
    elapsed
}

fn phases(feed: Outcome, rows: usize, source: &str) -> [Duration; 8] {
    let mut module = setup(source, true);
    let mut store = Store::new(GRANTS, Vec::<(String, Vec<u8>)>::new());
    assert!(matches!(
        module.begin(Some(&mut store), None, source, &[]).unwrap(),
        Answer::Later(_)
    ));
    MARKS.with_borrow_mut(Vec::clear);
    let call = module.parked[0].1.call;
    let ticket = module.parked[0].1.ticket;
    let started = Instant::now();
    let wire = wire::FetchWire::new(feed);
    let written = Instant::now();
    let engine = module.engine.as_mut().unwrap();
    module.host.store = Some(&mut store);
    module_work::begin_turn(engine, call, source).unwrap();
    let hand = Instant::now();
    wire.fulfill(engine, &mut module.host, ticket).unwrap();
    engine.drain().unwrap();
    let text = engine
        .call("__exact_settle", [&call.to_string(), "", ""])
        .unwrap();
    let returned = Instant::now();
    engine.drain().unwrap();
    let sig = &module.sigs[source];
    let decode = Instant::now();
    let decoded = Module::decode_reply(sig, engine, source, &text).unwrap();
    let decoded_at = Instant::now();
    check_rows(decoded.value.unwrap(), rows);
    module.host.store = None;
    MARKS.with_borrow(|marks| {
        let expected_path = match source {
            SOURCE => "productionPlain",
            "old" => "oldPath",
            _ => "candidatePlain",
        };
        assert!(
            marks.iter().any(|(key, _)| key == expected_path),
            "{source}"
        );
        let at = |name| marks.iter().find(|(key, _)| key == name).unwrap().1;
        [
            written - started,
            at("enter") - hand,
            at("envelopeEnd") - at("envelopeStart"),
            at("mapStart") - at("parseStart"),
            at("mapEnd") - at("mapStart"),
            at("replyEnd") - at("replyStart"),
            returned - at("leave"),
            decoded_at - decode,
        ]
    })
}

#[test]
#[ignore = "manual comparison of reply checks through the lean VM"]
fn feed_reply_preflight_costs() {
    for rows in [2_000, 25_000] {
        let feed = feed(rows);
        let modes = ["old", "plain", "bounded", "keys", "bulk", SOURCE];
        let sample = || modes.map(|mode| phases(feed.clone(), rows, mode)[5]);
        eprintln!(
            "{rows} rows, {SAMPLES} samples after {WARMUP} warmups; load before: {}",
            phase_cost_tests::load()
        );
        for _ in 0..WARMUP {
            sample();
        }
        let samples: Vec<_> = (0..SAMPLES).map(|_| sample()).collect();
        for (index, mode) in modes.into_iter().enumerate() {
            eprintln!(
                "{mode:>12} {:9.3}",
                median(samples.iter().map(|times| times[index]).collect())
            );
        }
        eprintln!("load after: {}", phase_cost_tests::load());
    }
}

#[test]
fn plain_replies_match_the_replacer_even_with_json_hooks_and_captures() {
    let mut module = setup(SOURCE, true);
    let sig = &module.sigs[SOURCE];
    let engine = module.engine.as_mut().unwrap();
    let mut serialize = |mode, seed: u32, case| {
        MARKS.with_borrow_mut(Vec::clear);
        let text = engine
            .call("__feedProperty", [mode, &seed.to_string(), case])
            .unwrap();
        let mut decoded: Json = exact_js_value::json::parse(text.as_bytes()).unwrap().into();
        let captured = engine.has_reply_strings();
        if matches!(case, "typed" | "large-early" | "large-late") {
            let reply = Module::decode_reply(sig, engine, SOURCE, &text).unwrap();
            let Step::Done(result) = Module::step(sig, engine, SOURCE, reply, None) else {
                panic!("expected a typed answer");
            };
            decoded = to_json(&result.unwrap(), &sig.result).unwrap();
        } else {
            engine.restore_reply(&mut decoded).unwrap();
        }
        let plain =
            MARKS.with_borrow(|marks| marks.iter().any(|(key, _)| key == "productionPlain"));
        (text, decoded, plain, captured)
    };

    for (case, seeds, plain, captured) in [
        ("records", 128, true, false),
        ("nested", 128, true, false),
        ("typed", 16, true, false),
        ("omitted", 32, false, false),
        ("frozen", 32, false, false),
        ("boxed", 32, false, false),
        ("boxed-plain-prototype", 32, false, false),
        ("toJSON", 32, false, true),
        ("getter", 32, false, false),
        ("proxy", 32, false, false),
        ("large-early", 4, false, true),
        ("large-late", 4, false, true),
    ] {
        for seed in 1..=seeds {
            let old = serialize("old", seed, case);
            let current = serialize("", seed, case);
            assert_eq!(
                (&current.0, &current.1),
                (&old.0, &old.1),
                "{case} seed {seed}"
            );
            assert!(!old.2, "{case} seed {seed}");
            assert_eq!(current.2, plain, "{case} seed {seed}");
            assert_eq!(current.3, captured, "{case} seed {seed}");
            if matches!(case, "getter" | "proxy" | "toJSON") {
                assert_eq!(
                    current.1["value"][1]["reads"],
                    serde_json::json!(1),
                    "{case} seed {seed}"
                );
            }
        }
    }
}

#[test]
fn large_ascii_and_utf8_feed_bodies_round_trip_through_hermes_without_corruption() {
    for rows in [1, 20] {
        let mut module = setup(SOURCE, false);
        let mut store = Store::new(GRANTS, Vec::<(String, Vec<u8>)>::new());
        assert!(matches!(
            module.begin(Some(&mut store), None, SOURCE, &[]).unwrap(),
            Answer::Later(_)
        ));
        let Outcome::Response(resp) = feed(rows) else {
            unreachable!()
        };
        let expected_entries: Vec<serde_json::Value> = serde_json::from_slice(&resp.body).unwrap();
        let Answer::Now(Value::List(items)) = module
            .resume(Some(&mut store), None, SOURCE, &[], Outcome::Response(resp))
            .unwrap()
        else {
            panic!("expected list answer");
        };
        assert_eq!(items.len(), rows);
        for (row, entry) in items.iter().zip(&expected_entries) {
            let Value::Record(fields) = row else {
                panic!("expected record");
            };
            assert_eq!(fields[1].as_str(), entry["headline"].as_str());
            assert_eq!(fields[2].as_str(), entry["description"].as_str());
        }
    }
    // Also exercise pure-ASCII body > 256 bytes (createFromAscii fast path).
    let ascii_entries: Vec<_> = (0..10)
        .map(|id| {
            serde_json::json!({
                "source_id": id,
                "headline": format!("Plain ASCII headline {id}"),
                "description": "Plain ASCII description crossing the 256-byte threshold cleanly.",
                "category": "Updates",
                "author": "Desk",
                "rank": id,
                "available": true,
                "annotation": "note",
            })
        })
        .collect();
    let body = serde_json::to_vec(&ascii_entries).unwrap();
    assert!(body.len() > 256 && body.is_ascii());
    let mut module = setup(SOURCE, false);
    let mut store = Store::new(GRANTS, Vec::<(String, Vec<u8>)>::new());
    assert!(matches!(
        module.begin(Some(&mut store), None, SOURCE, &[]).unwrap(),
        Answer::Later(_)
    ));
    let outcome = Outcome::Response(exact_runner::Response {
        status: 200,
        headers: vec![("content-type".into(), "application/json".into())],
        body,
    });
    let Answer::Now(Value::List(items)) = module
        .resume(Some(&mut store), None, SOURCE, &[], outcome)
        .unwrap()
    else {
        panic!("expected list answer");
    };
    assert_eq!(items.len(), 10);
    let Value::Record(first) = &items[0] else {
        panic!("expected record");
    };
    assert_eq!(first[1].as_str(), Some("Plain ASCII headline 0"));

    // Exercise exact 255 / 256 / 257-byte boundary bodies and embedded NUL / 2-3-4-byte UTF-8.
    for (pad_len, suffix) in [
        (80, ""),
        (81, ""),
        (82, ""),
        (120, "\0café雨😀\0tail"),
        (127, "😀雨é"),
    ] {
        let desc = format!("{}{suffix}", "a".repeat(pad_len));
        let body = serde_json::to_vec(&serde_json::json!([{
            "source_id": 1,
            "headline": "h",
            "description": desc,
            "category": "c",
            "author": "a",
            "rank": 1,
            "available": true,
            "annotation": null,
        }]))
        .unwrap();
        let mut module = setup(SOURCE, false);
        let mut store = Store::new(GRANTS, Vec::<(String, Vec<u8>)>::new());
        assert!(matches!(
            module.begin(Some(&mut store), None, SOURCE, &[]).unwrap(),
            Answer::Later(_)
        ));
        let outcome = Outcome::Response(exact_runner::Response {
            status: 200,
            headers: vec![("content-type".into(), "application/json".into())],
            body,
        });
        let Answer::Now(Value::List(items)) = module
            .resume(Some(&mut store), None, SOURCE, &[], outcome)
            .unwrap()
        else {
            panic!("expected list answer");
        };
        let Value::Record(row) = &items[0] else {
            panic!("expected record");
        };
        assert_eq!(row[2].as_str(), Some(desc.as_str()));
    }
}

fn median(mut values: Vec<Duration>) -> f64 {
    values.sort_unstable();
    values[values.len() / 2].as_secs_f64() * 1000.0
}

#[test]
#[ignore = "manual feed measurement with the production lean VM"]
fn feed_seam_phase_costs() {
    assert!(hermes_lean_sys::LEAN_ENGINE_DIGEST.is_some());
    assert_eq!(
        hermes_lean_sys::LINKED_ENGINE_DIGEST,
        hermes_lean_sys::LEAN_ENGINE_DIGEST
    );
    for rows in [2_000, 25_000] {
        let feed = feed(rows);
        let Outcome::Response(response) = &feed else {
            unreachable!()
        };
        eprintln!(
            "{rows} rows, {} body bytes, {SAMPLES} samples after {WARMUP} warmups",
            response.body.len()
        );
        eprintln!("load before: {}", phase_cost_tests::load());
        let sample = || {
            (
                whole(feed.clone(), rows),
                phases(feed.clone(), rows, SOURCE),
                phases(feed.clone(), rows, "plain")[5],
            )
        };
        for _ in 0..WARMUP {
            sample();
        }
        let samples: Vec<_> = (0..SAMPLES).map(|_| sample()).collect();
        for (i, label) in [
            "write envelope",
            "hand to engine",
            "parse envelope",
            "app r.json()",
            "app map",
            "keptReply",
            "text out + engine housekeeping",
            "decode_reply",
        ]
        .into_iter()
        .enumerate()
        {
            eprintln!(
                "{label:>30} {:9.3}",
                median(samples.iter().map(|s| s.1[i]).collect())
            );
        }
        eprintln!(
            "{:>30} {:9.3}",
            "plain stringify",
            median(samples.iter().map(|s| s.2).collect())
        );
        eprintln!(
            "{:>30} {:9.3}",
            "whole resume",
            median(samples.iter().map(|s| s.0).collect())
        );
        eprintln!("load after: {}", phase_cost_tests::load());
    }
}
