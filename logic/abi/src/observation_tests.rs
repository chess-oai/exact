//! Per-key secret read/write observations and bounds across the Rust logic ABI.

use super::*;

#[test]
fn per_key_read_and_write_observations_cross_abi_and_ungranted_writes_are_refused() {
    assert_eq!(ABI, 20);
    for old in [17u32, 18u32, 19u32] {
        let mut frame = header(0).into_vec();
        frame[..4].copy_from_slice(&old.to_le_bytes());
        assert!(matches!(reader(&frame), Err(e) if e == "logic ABI version differs"));
    }

    struct KeyOps;
    impl DataSource for KeyOps {
        fn grants(&self) -> &str {
            "secret.keep shared\nsecret.keep profile\n"
        }
        fn query(&mut self, s: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(s.into()))
        }
        fn answer(&mut self, store: &mut Store, s: &str, _: &[Value]) -> Result<Answer, DataError> {
            match s {
                "equalWrite" => {
                    let _ = store.get("profile");
                    store.set("shared", "0").map_err(DataError::from)?;
                    Ok(Answer::Now(Value::str("ok")))
                }
                _ => Err(DataError::UnknownSource(s.into())),
            }
        }
    }
    let mut module = Session::new(KeyOps);
    let mut store = Store::new(KeyOps.grants(), [("shared".into(), b"0".to_vec())]);
    let req = call_request(None, &store, "equalWrite", &[], None).unwrap();
    module.dispatch(&req).unwrap();
    let _ = store.take_read_keys();
    let _ = store.take_written_keys();
    assert_eq!(
        call_reply(module.output(), &mut store).unwrap(),
        Answer::Now(Value::str("ok"))
    );
    assert!(store.take_writes().is_empty());
    assert_eq!(store.take_read_keys(), (vec!["profile".into()], false));
    assert_eq!(store.take_written_keys(), (vec!["shared".into()], false));

    // A forged reply naming an ungranted key in `written_keys` fails before applying effects.
    let mut bad = header(2);
    bad.u8(1); // observed
    bad.u32(0); // topics
    bad.u32(0); // entropy
    bad.u32(0); // facts
    bad.u32(1); // writes
    bad.string("shared");
    bad.u8(1);
    bad.string("new");
    bad.u8(0); // unkeyed_read
    bad.u32(0); // read_keys
    bad.u8(0); // unkeyed_write
    bad.u32(1); // written_keys
    bad.string("ungranted");
    bad.u32(0); // socket ops
    bad.u8(0);
    bad.string("");
    encode_result(&mut bad, Ok(Answer::Now(Value::Unit)));
    let mut host = Store::new("secret.keep shared", []);
    assert!(call_reply(&bad.into_vec(), &mut host).is_err());
    assert!(host.take_writes().is_empty());
    assert_eq!(host.reads(), 0);
}

#[test]
fn call_reply_rejects_observed_key_counts_over_4096_before_decoding() {
    let build_reply = |read_count: u32, write_count: u32| {
        let mut w = header(2);
        w.u8(1); // observed
        w.u32(0); // topics
        w.u32(0); // entropy
        w.u32(0); // facts
        w.u32(0); // writes
        w.u8(0); // unkeyed_read
        w.u32(read_count);
        for _ in 0..read_count {
            w.string("shared");
        }
        w.u8(0); // unkeyed_write
        w.u32(write_count);
        for _ in 0..write_count {
            w.string("shared");
        }
        w.u32(0); // socket ops
        w.u8(0);
        w.string("");
        encode_result(&mut w, Ok(Answer::Now(Value::Unit)));
        w.into_vec()
    };

    let mut host = Store::new("secret.keep shared", []);
    let err_read = call_reply(&build_reply(4097, 0), &mut host).unwrap_err();
    assert!(
        err_read.to_string().contains("4097") || err_read.to_string().contains("4096"),
        "expected read-key bound refusal, got: {err_read}"
    );
    assert_eq!(host.reads(), 0);

    let err_write = call_reply(&build_reply(0, 4097), &mut host).unwrap_err();
    assert!(
        err_write.to_string().contains("4097") || err_write.to_string().contains("4096"),
        "expected written-key bound refusal, got: {err_write}"
    );
    assert_eq!(host.reads(), 0);

    // At the exact 4,096 bound, decoding still succeeds.
    assert_eq!(
        call_reply(&build_reply(4096, 0), &mut host).unwrap(),
        Answer::Now(Value::Unit)
    );
}
