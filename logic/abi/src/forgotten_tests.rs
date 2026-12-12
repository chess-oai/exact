//! Operation 6 (`DataSource::forgotten`) round-trip and malformed-frame tests.

use super::*;
use exact_runner::InFlight;

type RecordedFlight = (
    Target,
    String,
    Vec<Value>,
    Option<u64>,
    Option<u64>,
    Option<u64>,
);

#[derive(Default)]
struct Recorded {
    calls: Vec<Vec<RecordedFlight>>,
    secrets: Vec<(Option<String>, Option<String>)>,
}

impl DataSource for Recorded {
    fn grants(&self) -> &str {
        "secret.keep allowed\n"
    }
    fn query(&mut self, s: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(s.into()))
    }
    fn answer(&mut self, _: &mut Store, s: &str, _: &[Value]) -> Result<Answer, DataError> {
        Err(DataError::UnknownSource(s.into()))
    }
    fn forgotten(&mut self, store: &Store, in_flight: &[InFlight<'_>]) {
        assert_eq!(store.call(), None);
        self.secrets.push((
            store.get("allowed").map(str::to_owned),
            store.get("other").map(str::to_owned),
        ));
        self.calls.push(
            in_flight
                .iter()
                .map(|f| {
                    (
                        f.target,
                        f.source.to_string(),
                        f.args.to_vec(),
                        f.fetch,
                        f.continuation,
                        f.call,
                    )
                })
                .collect(),
        );
    }
}

#[test]
fn forgotten_round_trips_targets_args_call_ids_and_scoped_store() {
    let mut session = Session::new(Recorded::default());
    let store = Store::new(
        "secret.keep allowed",
        [
            ("allowed".into(), b"visible".to_vec()),
            ("other".into(), b"hidden".to_vec()),
        ],
    );
    let args_a = [Value::str("url"), Value::Number(7.0)];
    let args_b = [Value::Bool(true)];
    let in_flight = [
        InFlight {
            target: Target::Resource(0),
            source: "feed",
            args: &args_a,
            fetch: Some(11),
            continuation: Some(22),
            call: Some(33),
        },
        InFlight {
            target: Target::Mutation(4),
            source: "save",
            args: &[],
            fetch: None,
            continuation: None,
            call: Some(u64::MAX),
        },
        InFlight {
            target: Target::Sent(2, 99),
            source: "par",
            args: &args_b,
            fetch: None,
            continuation: Some(5),
            call: None,
        },
    ];

    let req = forgotten_request(&store, &in_flight).unwrap();
    session.dispatch(&req).unwrap();
    unit_reply(session.output()).unwrap();

    let empty = forgotten_request(&store, &[]).unwrap();
    session.dispatch(&empty).unwrap();
    unit_reply(session.output()).unwrap();

    assert_eq!(
        session.data.secrets,
        vec![
            (Some("visible".into()), None),
            (Some("visible".into()), None),
        ]
    );
    assert_eq!(session.data.calls.len(), 2);
    assert_eq!(
        session.data.calls[0],
        vec![
            (
                Target::Resource(0),
                "feed".into(),
                args_a.to_vec(),
                Some(11),
                Some(22),
                Some(33),
            ),
            (
                Target::Mutation(4),
                "save".into(),
                vec![],
                None,
                None,
                Some(u64::MAX),
            ),
            (
                Target::Sent(2, 99),
                "par".into(),
                args_b.to_vec(),
                None,
                Some(5),
                None,
            ),
        ]
    );
    assert!(session.data.calls[1].is_empty());
}

#[test]
fn forgotten_rejects_invalid_tags_non_list_args_and_trailing_bytes() {
    let mut session = Session::new(Recorded::default());
    let base = || {
        let mut w = header(6);
        w.u32(0); // granted names
        w.u32(0); // store pairs
        w.u32(1); // one in-flight entry
        w
    };

    // Invalid target tag 0 (untargeted is not valid in InFlight) and 4.
    for tag in [0u8, 4u8] {
        let mut w = base();
        w.u8(tag);
        let err = session.dispatch(&w.into_vec()).unwrap_err();
        assert!(err.contains("invalid in-flight target tag"), "{err}");
    }

    // Non-list args.
    let mut w = base();
    w.u8(1);
    w.u32(0);
    w.string("src");
    Value::Unit.encode(&mut w);
    let err = session.dispatch(&w.into_vec()).unwrap_err();
    assert!(err.contains("arguments must be a list"), "{err}");

    // Invalid opt-u64 tags for fetch, continuation, and call id.
    for (bad_slot, expected) in [
        (0, "invalid fetch tag"),
        (1, "invalid continuation tag"),
        (2, "invalid call id tag"),
    ] {
        let mut w = base();
        w.u8(1);
        w.u32(0);
        w.string("src");
        Value::list(vec![]).encode(&mut w);
        for slot in 0..3 {
            w.u8(if slot == bad_slot { 2 } else { 0 });
        }
        let err = session.dispatch(&w.into_vec()).unwrap_err();
        assert!(err.contains(expected), "{err}");
    }

    // Trailing bytes on an otherwise valid empty op 6 frame.
    let mut trailing = forgotten_request(&Store::default(), &[]).unwrap();
    trailing.push(0);
    let err = session.dispatch(&trailing).unwrap_err();
    assert_eq!(err, "logic ABI trailing bytes");
    assert!(session.data.calls.is_empty());
}
