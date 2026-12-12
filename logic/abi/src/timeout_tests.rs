//! Request and stream idle deadlines across the Rust module seam
//! (LLP 1016 D4, LLP 1016.000 D11).
use super::*;

#[test]
fn deadlines_cross_the_rust_module_seam() {
    let round_trip = |answer: Answer, expected_tag: u8| {
        let mut encoded = Writer::default();
        encode_result(&mut encoded, Ok(answer.clone()));
        let bytes = encoded.into_vec();
        assert_eq!(bytes[0], expected_tag);
        let mut reader = Reader::new(&bytes);
        assert_eq!(read_result(&mut reader).unwrap(), Ok(answer));
        end(&reader).unwrap();
    };
    let url = "https://example.test/shop";
    for request in [
        Request::get(url).timeout(5_000),
        Request::post_json(url, "x").timeout(1),
        Request::get(url).independent_http(4096).timeout(3_600_000),
        Request::get(url)
            .held()
            .cache(CacheMode::NoStore)
            .independent_http(4096)
            .timeout(5_000),
        Request::get(url)
            .held()
            .prefetch()
            .preload("feed")
            .unwrap()
            .cache(CacheMode::ForceCache)
            .timeout(2_500),
    ] {
        round_trip(Answer::Later(request), 19);
    }
    for request in [
        Request::get("https://example.test/events").idle_timeout(5_000),
        Request::get("/events").idle_timeout(1),
        Request::get("wss://example.test/ws").idle_timeout(3_600_000),
        Request::socket("wss://example.test/ws")
            .protocols(["chat.v1"])
            .unwrap()
            .idle_timeout(5_000),
        Request::get("https://example.test/events")
            .held()
            .preload("feed")
            .unwrap()
            .cache(CacheMode::NoStore)
            .independent_http(8192)
            .idle_timeout(2_500),
    ] {
        round_trip(Answer::stream(request), 20);
    }
    // Invalid deadline terms cross the seam intact so host admission refuses
    // them as `FailureKind::Refused` and delivers that outcome to `parse`.
    for (answer, expected_tag) in [
        (Answer::Later(Request::get(url).timeout(0)), 19u8),
        (
            Answer::Later(Request::get(url).timeout(exact_runner::MAX_TIMEOUT_MS + 1)),
            19,
        ),
        (Answer::stream(Request::get(url).timeout(5_000)), 19),
        (Answer::Later(Request::storage(vec![]).timeout(5_000)), 19),
        (
            Answer::Later(Request::capture_surface("w").timeout(5_000)),
            19,
        ),
        (
            Answer::Later(Request::capture_canvas("s", "app:/a.png").timeout(5_000)),
            19,
        ),
        (
            Answer::Later(Request::get("exact-native:").timeout(5_000)),
            19,
        ),
        (Answer::Later(Request::get(url).idle_timeout(5_000)), 20),
        (Answer::stream(Request::get(url).idle_timeout(0)), 20),
        (
            Answer::stream(Request::get(url).idle_timeout(exact_runner::MAX_TIMEOUT_MS + 1)),
            20,
        ),
        (
            Answer::stream(Request::get(url).long_poll("c", "s").idle_timeout(5_000)),
            20,
        ),
        (
            Answer::stream(Request::get("ftp://example.test/x").idle_timeout(5_000)),
            20,
        ),
        (
            Answer::Later(Request::storage(vec![]).idle_timeout(5_000)),
            20,
        ),
        (
            Answer::stream(Request::get(url).timeout(5_000).idle_timeout(5_000)),
            19,
        ),
        (
            Answer::Later(Request::get(url).timeout(5_000).idle_timeout(5_000)),
            19,
        ),
    ] {
        let Answer::Later(ref req) = answer else {
            unreachable!()
        };
        assert!(req.timeout_refusal().is_some(), "{req:?}");
        round_trip(answer, expected_tag);
    }
    let timeout = Outcome::Failed {
        kind: FailureKind::Timeout,
        message: "the request timed out after 5000 ms".into(),
    };
    let mut encoded = Writer::default();
    encode_outcome(&mut encoded, &timeout);
    let bytes = encoded.into_vec();
    assert_eq!(bytes[0], 9);
    let mut reader = Reader::new(&bytes);
    assert_eq!(read_outcome(&mut reader).unwrap(), timeout);
    end(&reader).unwrap();
}

#[test]
fn invalid_deadline_results_and_unknown_tags_are_refused_before_effects() {
    let prefix = || {
        let mut w = header(2);
        w.u8(1);
        w.u32(0);
        w.u32(0);
        w.u32(1);
        w.string("token");
        w.u8(1);
        w.string("private");
        w.u8(0);
        w.u32(0);
        w.u8(0);
        w.u32(0);
        w.u32(0);
        w.u8(0);
        w.string("");
        w
    };
    let check = |data: &[u8]| {
        let mut store = Store::new("secret.keep token", []);
        assert!(call_reply(data, &mut store).is_err());
        assert!(store.take_writes().is_empty());
        assert_eq!(store.reads(), 0);
    };
    for answer in [
        Answer::Later(Request::get("https://e.t/a").timeout(5_000)),
        Answer::stream(Request::get("https://e.t/e").idle_timeout(5_000)),
    ] {
        let mut w = prefix();
        encode_result(&mut w, Ok(answer));
        let data = w.into_vec();
        for len in 0..data.len() {
            check(&data[..len]);
        }
    }
    for (outer, bad_inner) in [
        (19u8, &[0u8, 2, 3, 4, 18, 19, 22, 255][..]),
        (20u8, &[0u8, 2, 3, 4, 18, 19, 20, 22, 255][..]),
    ] {
        for &inner in bad_inner {
            let mut w = prefix();
            w.u8(outer);
            w.u32(5_000);
            w.u8(inner);
            check(&w.into_vec());
        }
    }
    // Unknown tags (what an older reader sees for 19/20/21) fail before writes apply.
    for tag in [22u8, 255] {
        let mut w = prefix();
        w.u8(tag);
        check(&w.into_vec());
    }
    // Held cannot wrap non-HTTP storage even beneath a deadline wrapper.
    for outer in [19u8, 20] {
        let mut w = prefix();
        w.u8(outer);
        w.u32(5_000);
        w.u8(15);
        encode_result(&mut w, Ok(Answer::Later(Request::storage(vec![]))));
        check(&w.into_vec());
    }
}

/// Differential check: every request without a deadline encodes to the exact
/// bytes `origin/main` produced before tags 19 and 20 were added.
#[test]
fn requests_without_deadlines_keep_origin_main_bytes() {
    let encode = |answer: Answer| {
        let mut w = Writer::default();
        encode_result(&mut w, Ok(answer));
        w.into_vec()
    };
    let expected: [(&str, Answer, &[u8]); 10] = [
        (
            "get",
            Answer::Later(Request::get("https://e.t/a")),
            b"\x01\x00\x00\x00\x00\x00\x03\x00\x00\x00GET\x0d\x00\x00\x00https://e.t/a\x00\x00\x00\x00\x00\x00\x00\x00",
        ),
        (
            "post",
            Answer::Later(Request::post_json("https://e.t/b", "x")),
            b"\x01\x00\x00\x00\x00\x00\x04\x00\x00\x00POST\x0d\x00\x00\x00https://e.t/b\x01\x00\x00\x00\x0c\x00\x00\x00content-type\x10\x00\x00\x00application/json\x01\x00\x00\x00x",
        ),
        (
            "ind",
            Answer::Later(Request::get("https://e.t/a").independent_http(4096)),
            b"\x06\x00\x10\x00\x00\x00\x00\x00\x00\x00\x03\x00\x00\x00GET\x0d\x00\x00\x00https://e.t/a\x00\x00\x00\x00\x00\x00\x00\x00",
        ),
        (
            "sse",
            Answer::stream(Request::get("https://e.t/e").independent_http(8192)),
            b"\x09\x00\x20\x00\x00\x00\x00\x00\x00\x00\x03\x00\x00\x00GET\x0d\x00\x00\x00https://e.t/e\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00",
        ),
        (
            "poll",
            Answer::stream(
                Request::get("https://e.t/p")
                    .independent_http(4096)
                    .long_poll("c", "s"),
            ),
            b"\x0a\x00\x10\x00\x00\x00\x00\x00\x00\x00\x03\x00\x00\x00GET\x0d\x00\x00\x00https://e.t/p\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00c\x01\x00\x00\x00s\x00",
        ),
        (
            "ws",
            Answer::stream(Request::socket("wss://e.t/w").protocols(["v1"]).unwrap()),
            b"\x0b\x00\x00\x10\x00\x00\x00\x00\x00\x00\x03\x00\x00\x00GET\x0b\x00\x00\x00wss://e.t/w\x00\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x02\x00\x00\x00v1",
        ),
        (
            "cache",
            Answer::Later(Request::get("https://e.t/a").cache(CacheMode::NoStore)),
            b"\x0c\x08\x00\x00\x00no-store\x01\x00\x00\x00\x00\x00\x03\x00\x00\x00GET\x0d\x00\x00\x00https://e.t/a\x00\x00\x00\x00\x00\x00\x00\x00",
        ),
        (
            "all_wrap",
            Answer::Later(
                Request::get("https://e.t/a")
                    .held()
                    .prefetch()
                    .preload("f")
                    .unwrap()
                    .cache(CacheMode::ForceCache),
            ),
            b"\x0f\x0e\x0d\x01\x00\x00\x00f\x0c\x0b\x00\x00\x00force-cache\x01\x00\x00\x00\x00\x00\x03\x00\x00\x00GET\x0d\x00\x00\x00https://e.t/a\x00\x00\x00\x00\x00\x00\x00\x00",
        ),
        (
            "storage",
            Answer::Later(Request::storage(b"{}".to_vec())),
            b"\x05\x02\x00\x00\x00{}\x00\x00\x00\x00\x00",
        ),
        (
            "canvas",
            Answer::Later(Request::capture_canvas("s", "app:/a.png")),
            b"\x10\x01\x00\x00\x00s\x0a\x00\x00\x00app:/a.png\x00\x00\x00\x00\x00",
        ),
    ];
    for (name, answer, main_bytes) in expected {
        assert_eq!(encode(answer).as_slice(), main_bytes, "{name}");
    }
}

#[test]
fn keepalive_crosses_the_rust_module_seam_and_rejects_invalid_frames() {
    use exact_runner::MAX_KEEPALIVE_BYTES;
    assert_eq!(ABI, 20);
    let mut abi19 = header(0).into_vec();
    abi19[..4].copy_from_slice(&19u32.to_le_bytes());
    assert!(matches!(reader(&abi19), Err(e) if e == "logic ABI version differs"));

    let round_trip = |answer: Answer, expected_tag: u8| {
        let mut encoded = Writer::default();
        encode_result(&mut encoded, Ok(answer.clone()));
        let bytes = encoded.into_vec();
        assert_eq!(bytes[0], expected_tag);
        let mut r = Reader::new(&bytes);
        assert_eq!(read_result(&mut r).unwrap(), Ok(answer));
        end(&r).unwrap();
    };
    let url = "https://example.test/beacon";
    let mut exact_64k = Request::post_json(url, "");
    exact_64k.body = vec![b'a'; MAX_KEEPALIVE_BYTES];
    for (req, expected_tag) in [
        (Request::get(url).keepalive(), 21u8),
        (exact_64k.keepalive(), 21),
        (Request::post_json(url, "{}").timeout(5_000).keepalive(), 19),
        (
            Request::get(url)
                .held()
                .prefetch()
                .preload("feed")
                .unwrap()
                .cache(CacheMode::NoStore)
                .keepalive(),
            21,
        ),
        (
            Request::get(url)
                .held()
                .cache(CacheMode::NoStore)
                .independent_http(4096)
                .timeout(2_500)
                .keepalive(),
            19,
        ),
    ] {
        assert_eq!(req.keepalive_refusal(), None, "{req:?}");
        round_trip(Answer::Later(req), expected_tag);
    }

    // Encodable invalid keepalive requests (>64 KiB, streams, non-HTTP URLs)
    // cross intact so host admission delivers FailureKind::Refused.
    let mut over_64k = Request::post_json(url, "");
    over_64k.body = vec![b'a'; MAX_KEEPALIVE_BYTES + 1];
    for answer in [
        Answer::Later(over_64k.keepalive()),
        Answer::stream(Request::get(url).keepalive()),
        Answer::stream(Request::socket("wss://example.test/ws").keepalive()),
        Answer::stream(Request::get(url).long_poll("c", "s").keepalive()),
        Answer::Later(Request::get("ftp://example.test/x").keepalive()),
    ] {
        let Answer::Later(ref req) = answer else {
            unreachable!()
        };
        assert!(req.keepalive_refusal().is_some(), "{req:?}");
        round_trip(answer, 21);
    }

    // A keepalive body as large as a whole message crosses as one byte past the limit:
    // still refused at the host, and no reply over MAX_MESSAGE.
    let mut huge = Request::post_json(url, "");
    huge.body = vec![b'a'; MAX_MESSAGE];
    let mut encoded = Writer::default();
    encode_result(&mut encoded, Ok(Answer::Later(huge.keepalive())));
    let bytes = encoded.into_vec();
    assert!(bytes.len() < MAX_KEEPALIVE_BYTES + 1024, "{}", bytes.len());
    let mut r = Reader::new(&bytes);
    let Ok(Answer::Later(decoded)) = read_result(&mut r).unwrap() else {
        panic!("expected a request");
    };
    end(&r).unwrap();
    assert_eq!(decoded.body.len(), MAX_KEEPALIVE_BYTES + 1);
    assert_eq!(
        decoded.keepalive_refusal(),
        Some("keepalive: request body exceeds 64 KiB")
    );

    // Non-encodable keepalive requests (file bodies, upload_progress, stream_open,
    // bytes, listen, continuation), and storage and surfaces, whose payload the rule
    // refuses at any size, cross as their stand-ins (tag 21 + 22 + index + lane), so
    // host admission refuses each in the words a linked source's request gets, deadline
    // rules first, on the request's own lane: an independent one's refusal waits for no
    // ordered work, nor fences any.
    struct DummyWork;
    impl exact_runner::HostWork for DummyWork {}
    let mut bytes_req = Request::get(url).keepalive();
    bytes_req.bytes = true;
    let mut ordered_stream = Request::get(url).keepalive();
    ordered_stream.stream = true;
    let streamed = |request: Request| match Answer::stream(request) {
        Answer::Later(request) => request,
        Answer::Now(_) => unreachable!("a stream is a request"),
    };
    let refusal = |r: &Request| r.timeout_refusal().or(r.keepalive_refusal());
    let mut seen = std::collections::BTreeSet::new();
    for bad in [
        Request::post_json(url, "").body_from("app:/a").keepalive(),
        Request::get(url).body_to("app:/a").keepalive(),
        Request::get(url)
            .body_to("app:/a")
            .independent_http(1 << 30)
            .keepalive(),
        Request::post_json(url, "x").upload_progress().keepalive(),
        streamed(Request::post_json(url, "x").upload_progress().keepalive()),
        Request::get(url).stream_open().keepalive(),
        streamed(Request::get(url).stream_open().keepalive()),
        bytes_req.clone(),
        streamed(bytes_req),
        ordered_stream,
        Request::process(vec![], true, 1024).keepalive(),
        Request::listen("unix:/tmp/a.sock", Default::default()).keepalive(),
        streamed(Request::listen("unix:/tmp/a.sock", Default::default()).keepalive()),
        Request::continuation::<DummyWork>(1).keepalive(),
        Request::continuation::<DummyWork>(1)
            .independent(4096)
            .keepalive(),
        Request::storage(vec![0; 16 << 20]).keepalive(),
        Request::restore_surface("ink", vec![0; 16 << 20]).keepalive(),
        Request::capture_surface("w").keepalive(),
        Request::capture_canvas("s", "app:/a.png").keepalive(),
        // A deadline's rule comes first, as on every host.
        Request::storage(vec![]).timeout(5_000).keepalive(),
        Request::post_json(url, "")
            .body_from("app:/a")
            .timeout(0)
            .keepalive(),
        streamed(Request::get(url).stream_open().timeout(5_000).keepalive()),
        streamed(
            Request::get(url)
                .stream_open()
                .idle_timeout(5_000)
                .keepalive(),
        ),
        streamed(Request::get(url).stream_open().idle_timeout(0).keepalive()),
        streamed(
            Request::post_json(url, "x")
                .upload_progress()
                .timeout(5_000)
                .keepalive(),
        ),
        streamed(
            Request::post_json(url, "x")
                .upload_progress()
                .idle_timeout(5_000)
                .keepalive(),
        ),
        Request::continuation::<DummyWork>(1)
            .timeout(5_000)
            .keepalive(),
    ] {
        let why = refusal(&bad).unwrap();
        let ordered = bad.is_ordered();
        let mut encoded = Writer::default();
        encode_result(&mut encoded, Ok(Answer::Later(bad)));
        let bytes = encoded.into_vec();
        assert_eq!(bytes[..2], [21, 22], "{why}");
        assert_eq!(bytes.len(), 4, "{why}");
        let mut r = Reader::new(&bytes);
        let Ok(Answer::Later(decoded)) = read_result(&mut r).unwrap() else {
            panic!("expected refused keepalive request for {why}");
        };
        end(&r).unwrap();
        assert!(decoded.keepalive);
        assert_eq!(refusal(&decoded), Some(why));
        assert_eq!(decoded.is_ordered(), ordered, "{why}");
        seen.insert(why);
    }
    // Each stand-in is refused in its own words, on either lane.
    let stand_ins: Vec<_> = (0..)
        .map_while(|i| Request::refused_stand_in_at(i, true))
        .collect();
    assert_eq!(stand_ins.len(), 9);
    for (i, stand_in) in (0..).zip(&stand_ins) {
        let why = refusal(stand_in).unwrap();
        assert!(stand_ins[..usize::from(i)]
            .iter()
            .all(|s| refusal(s) != Some(why)));
        let independent = Request::refused_stand_in_at(i, false).unwrap();
        assert_eq!(refusal(&independent), Some(why));
        assert!(stand_in.is_ordered() && !independent.is_ordered());
    }
    assert_eq!(seen.len(), stand_ins.len(), "{seen:?}");

    // Malformed tag-21 frames and truncated payloads fail before Store writes apply.
    let prefix = || {
        let mut w = header(2);
        w.u8(1);
        w.u32(0);
        w.u32(0);
        w.u32(1);
        w.string("token");
        w.u8(1);
        w.string("private");
        w.u32(0);
        w.u8(0);
        w.string("");
        w
    };
    let check = |data: &[u8]| {
        let mut store = Store::new("secret.keep token", []);
        assert!(call_reply(data, &mut store).is_err());
        assert!(store.take_writes().is_empty());
        assert_eq!(store.reads(), 0);
    };
    let mut w = prefix();
    encode_result(&mut w, Ok(Answer::Later(Request::get(url).keepalive())));
    let data = w.into_vec();
    for len in 0..data.len() {
        check(&data[..len]);
    }
    for inner in [0u8, 2, 3, 4, 18, 19, 20, 21, 22, 23, 255] {
        let mut w = prefix();
        w.u8(21);
        w.u8(inner);
        check(&w.into_vec());
    }
    // Tag 22 with an out-of-range stand-in or lane, or inside a deadline's tag, fails before
    // Store writes apply.
    for (index, lane) in [(9u8, 0u8), (255, 0), (0, 2), (1, 255)] {
        let mut w = prefix();
        w.u8(21);
        w.u8(22);
        w.u8(index);
        w.u8(lane);
        check(&w.into_vec());
    }
    for deadline in [19u8, 20] {
        let mut w = prefix();
        w.u8(deadline);
        w.u32(5_000);
        w.u8(21);
        w.u8(22);
        w.u8(0);
        w.u8(1);
        check(&w.into_vec());
    }
    let mut w = prefix();
    w.u8(21);
    w.u8(15);
    encode_result(&mut w, Ok(Answer::Later(Request::storage(vec![]))));
    check(&w.into_vec());
    // Keepalive wraps HTTP alone: whole storage or surface work after tag 21 fails too.
    for work in [
        Request::storage(vec![]),
        Request::capture_surface("w"),
        Request::restore_surface("w", vec![1]),
        Request::capture_canvas("s", "app:/a.png"),
    ] {
        let mut w = prefix();
        w.u8(21);
        encode_result(&mut w, Ok(Answer::Later(work)));
        check(&w.into_vec());
    }
}
