use super::*;

#[test]
fn http_is_ordered_until_the_source_explicitly_opts_in() {
    for request in [
        Request::get("https://example.test"),
        Request::post_json("https://example.test", "{}"),
        Request::continuation::<crate::host_work::TestWork>(1),
        Request::storage(vec![]),
    ] {
        assert_eq!(request.http, HttpScheduling::Ordered);
    }
    let request = Request::get("https://example.test").independent_http(4096);
    assert_eq!(
        request.http,
        HttpScheduling::Independent {
            max_response_bytes: 4096
        }
    );
}

#[test]
fn surface_scope_must_be_admitted_and_name_the_operation() {
    let admitted = "surface.read world\nsurface.write world\nsurface.read map";
    assert!(Request::capture_surface("world")
        .check_surface_grant(admitted)
        .is_ok());
    assert!(Request::restore_surface("world", vec![])
        .check_surface_grant(admitted)
        .is_ok());
    let mut narrowed = Request::capture_surface("world");
    narrowed.grants = Some("surface.read map".into());
    assert!(narrowed.check_surface_grant(admitted).is_err());
    narrowed.grants = Some("surface.read world\nsurface.write other".into());
    assert!(narrowed.check_surface_grant(admitted).is_err());
    let mut mixed = Request::capture_surface("world");
    mixed.storage = Some(Vec::new());
    assert!(mixed
        .check_surface_grant(admitted)
        .unwrap_err()
        .contains("multiple host-work kinds"));
    assert_eq!(
        io_grants(
            "fs.read app:/data\nsurface.read world\ndevice.microphone p\nruntime.allow-jit Helpers/node/bin/node\nsurface.write world\nauth.session https://x.test\nauth.callback a.b:/c"
        ),
        "fs.read app:/data"
    );
}

#[test]
fn a_body_from_a_file_is_http_with_no_other_body() {
    let post = |path: &str| Request::post_json("https://x.test", "").body_from(path);
    assert_eq!(post("app:/tmp/a.jpg").body_from_refusal(), None);
    assert_eq!(Request::get("https://x.test").body_from_refusal(), None);
    assert!(post("/tmp/a.jpg")
        .body_from_refusal()
        .unwrap()
        .contains("app:/"));
    let mut both = post("app:/tmp/a.jpg");
    both.body = b"x".to_vec();
    assert!(both.body_from_refusal().unwrap().contains("one body"));
    for method in ["GET", "head"] {
        let mut read = post("app:/tmp/a.jpg");
        read.method = method.into();
        assert!(read.body_from_refusal().unwrap().contains("GET or HEAD"));
    }
    let socket = Answer::stream(post("app:/tmp/a.jpg"));
    let Answer::Later(mut socket) = socket else {
        unreachable!()
    };
    socket.url = "WSS://x.test/feed".into();
    assert!(socket.body_from_refusal().unwrap().contains("WebSocket"));
    let native = Request::native(Vec::new()).body_from("app:/tmp/a.jpg");
    assert_eq!(
        native.body_from_refusal(),
        Some("only HTTP takes exactBodyFrom")
    );
    let mut storage = Request::storage(Vec::new()).body_from("app:/tmp/a.jpg");
    storage.method = "POST".into();
    assert_eq!(
        storage.body_from_refusal(),
        Some("only HTTP takes exactBodyFrom")
    );
}

#[test]
fn a_body_to_a_file_is_an_http_reply_written_by_the_host() {
    let get = |path: &str| Request::get("https://x.test").body_to(path);
    assert_eq!(get("app:/cache/a.jpg").body_to_refusal(), None);
    let mut post = Request::post_json("https://x.test", "{}").body_to("app:/cache/a.jpg");
    assert_eq!(post.body_to_refusal(), None);
    post.body_from = Some("app:/tmp/b".into());
    post.body.clear();
    assert_eq!(post.body_to_refusal(), None);
    for (path, why) in [
        ("/cache/a.jpg", "app:/"),
        ("app:/cache/../a", ". or .."),
        ("app:/cache/./a", ". or .."),
        ("app:/cache/a\0", ". or .."),
    ] {
        assert!(get(path).body_to_refusal().unwrap().contains(why), "{path}");
    }
    let long = format!("app:/cache/{}", "a".repeat(4096));
    assert!(get(&long).body_to_refusal().unwrap().contains("4096"));
    let mut head = get("app:/cache/a");
    head.method = "HEAD".into();
    assert!(head.body_to_refusal().unwrap().contains("HEAD"));
    let Answer::Later(stream) = Answer::stream(get("app:/cache/a")) else {
        unreachable!()
    };
    assert!(stream.body_to_refusal().unwrap().contains("stream"));
    assert_eq!(
        Request::native(Vec::new())
            .body_to("app:/cache/a")
            .body_to_refusal(),
        Some("only HTTP takes exactBodyTo")
    );
    // The ceiling: up to 1 GiB for a body written to a file, 64 MiB otherwise.
    let big = get("app:/cache/a").independent_http(MAX_BODY_TO_BYTES);
    assert_eq!(big.ceiling_refusal(), None);
    assert!(get("app:/cache/a")
        .independent_http(MAX_BODY_TO_BYTES + 1)
        .ceiling_refusal()
        .is_some());
    assert!(Request::get("https://x.test")
        .independent_http((64 << 20) + 1)
        .ceiling_refusal()
        .is_some());
    let written = Response {
        status: 200,
        headers: vec![(BODY_WRITTEN.into(), "17".into())],
        body: Vec::new(),
    };
    assert_eq!(written.body_written(), Some(17));
}

/// LLP 1146 D2: what may change its server runs to its end once its
/// answer is let go; what cannot (a safe method), or what is Exact's own
/// work, a stream or a held request, does not.
#[test]
fn a_request_has_effects_only_when_its_method_is_unsafe_over_http() {
    /// Whether a POST so changed has effects.
    fn with(change: impl FnOnce(&mut Request)) -> bool {
        let mut r = Request::post_json("https://example.test/x", "{}");
        change(&mut r);
        r.has_effects()
    }
    assert!(with(|_| {}));
    assert!(with(
        |r| (r.method, r.url) = ("delete".into(), "HTTP://example.test/x".into())
    ));
    assert!(with(|r| r.url = " \tht\ntp:example.test/x ".into()));
    for safe in ["GET", "HEAD", "OPTIONS", "TRACE"] {
        assert!(!with(|r| r.method = safe.into()), "{safe}");
    }
    assert!(!with(|r| r.url = crate::auth::AUTH_URL.into()));
    assert!(!with(|r| r.url = NATIVE_URL.into()));
    assert!(!with(|r| r.stream = true));
    assert!(!with(|r| r.held = true));
    assert!(!with(|r| r.continuation = Some(1)));
    assert!(!with(|r| r.socket = true));
    assert!(!with(|r| r.storage = Some(Vec::new())));
    assert!(!with(|r| r.surface = Request::capture_surface("x").surface));
    assert!(!Request::continuation::<crate::host_work::TestWork>(7).has_effects());
}

#[test]
fn a_held_mark_does_not_remove_a_file_transfers_effects() {
    let post = Request::post_json("https://example.test/x", "");
    for request in [
        post.clone().body_from("app:/data/a"),
        post.clone().body_to("app:/data/b"),
        post.body_from("app:/data/a").body_to("app:/data/b"),
    ] {
        assert!(request.has_effects());
        let request = request.held();
        assert!(!request.is_held());
        assert!(request.has_effects(), "{request:?}");
    }
    assert!(!Request::get("https://example.test/x")
        .body_to("app:/data/b")
        .held()
        .has_effects());
}

#[test]
fn cache_mode_is_part_of_request_equality() {
    let default = Request::get("https://example.test");
    assert_ne!(default, default.clone().cache(super::CacheMode::Default));
    for word in [
        "no-store",
        "reload",
        "no-cache",
        "force-cache",
        "only-if-cached",
    ] {
        let mode = super::CacheMode::parse(Some(word)).unwrap();
        assert_eq!(mode.name(), word);
        assert_ne!(default, default.clone().cache(mode));
    }
    assert!(super::CacheMode::parse(Some("other")).is_err());
}

#[test]
fn preload_names_follow_the_manifest_grammar() {
    for name in ["feed", "a", "feed-2", "a-"] {
        let request = Request::get("https://example.test").preload(name).unwrap();
        assert_eq!(request.preload.as_deref(), Some(name));
        assert_ne!(request, Request::get("https://example.test"));
    }
    for name in [
        "",
        "Feed",
        "2feed",
        "feed_name",
        "feed.name",
        "feed\n",
        "fée",
    ] {
        assert!(Request::get("https://example.test").preload(name).is_err());
    }
}

#[test]
fn prefetch_is_part_of_equality_and_only_plain_http_takes_it() {
    let request = Request::get("https://example.test");
    assert_ne!(request, request.clone().prefetch());
    assert!(request.clone().prefetch().prefetch_refusal().is_none());
    for request in [
        request.clone().body_to("app:/data/a"),
        Request::post_json("https://example.test", "").body_from("app:/data/a"),
        request.independent_http(1024),
    ] {
        assert!(request.prefetch().prefetch_refusal().is_some());
    }
}

#[test]
fn a_summary_is_the_text_format_wrote() {
    for (status, len) in [(200, 0), (404, 5), (u16::MAX, 70_000)] {
        let outcome = Outcome::Response(Response {
            status,
            headers: vec![],
            body: vec![0; len],
        });
        assert_eq!(outcome.summary(), format!("HTTP {status}, {len} bytes"));
        let storage = Outcome::Storage(vec![1; len]);
        assert_eq!(storage.summary(), format!("storage, {len} bytes"));
        let captured = Outcome::Surface(SurfaceOutcome::Captured(vec![2; len]));
        assert_eq!(captured.summary(), format!("surface captured, {len} bytes"));
    }
}

#[test]
fn a_failure_summary_lowers_its_kind_as_unicode_would() {
    for kind in [
        FailureKind::Network,
        FailureKind::Refused,
        FailureKind::Unsupported,
        FailureKind::Aborted,
        FailureKind::Timeout,
        FailureKind::NotFound,
    ] {
        // Every variant is listed: adding one breaks this match.
        match kind {
            FailureKind::Network
            | FailureKind::Refused
            | FailureKind::Unsupported
            | FailureKind::Aborted
            | FailureKind::Timeout
            | FailureKind::NotFound => {}
        }
        let name = format!("{kind:?}");
        assert!(name.is_ascii(), "{name}");
        let outcome = Outcome::Failed {
            kind,
            message: "no".into(),
        };
        assert_eq!(outcome.summary(), format!("{}: no", name.to_lowercase()));
    }
}

#[test]
fn keepalive_refusal_matrix_and_equality() {
    use super::MAX_KEEPALIVE_BYTES;
    assert_eq!(MAX_KEEPALIVE_BYTES, 65_536);

    let url = "https://example.test/beacon";
    let base = Request::post_json(url, "{}");
    assert!(!base.keepalive);
    assert_ne!(base, base.clone().keepalive());

    // keepalive == false never refuses, even with >64 KiB body or non-HTTP/stream flags.
    let mut big_plain = Request::post_json("ftp://example.test/x", "");
    big_plain.body = vec![b'x'; MAX_KEEPALIVE_BYTES + 1];
    big_plain.stream = true;
    assert_eq!(big_plain.keepalive_refusal(), None);

    // Valid plain HTTP requests up to 65_536 bytes (any method, relative URL, timeout, independent).
    let mut exact_64k = Request::post_json(url, "");
    exact_64k.body = vec![b'a'; MAX_KEEPALIVE_BYTES];
    for ok in [
        Request::get(url).keepalive(),
        Request::get("/beacon?at=12:30").keepalive(),
        exact_64k.keepalive(),
        Request::post_json("http://127.0.0.1:9/b", "{}")
            .timeout(5_000)
            .independent_http(4096)
            .keepalive(),
    ] {
        assert_eq!(ok.keepalive_refusal(), None, "{ok:?}");
    }

    // 65_537 bytes refused.
    let mut over_64k = Request::post_json(url, "");
    over_64k.body = vec![b'a'; MAX_KEEPALIVE_BYTES + 1];
    assert_eq!(
        over_64k.keepalive().keepalive_refusal(),
        Some("keepalive: request body exceeds 64 KiB")
    );

    // Streams refused.
    let stream = |r: Request| match super::Answer::stream(r) {
        super::Answer::Later(r) => r,
        _ => unreachable!(),
    };
    let mut bytes_req = Request::get(url).keepalive();
    bytes_req.bytes = true;
    for bad in [
        stream(Request::get(url)).keepalive(),
        Request::socket("wss://example.test/ws").keepalive(),
        stream(Request::get(url).stream_open()).keepalive(),
        stream(Request::post_json(url, "x").upload_progress()).keepalive(),
        stream(Request::get(url).long_poll("c", "s")).keepalive(),
        bytes_req,
    ] {
        assert_eq!(
            bad.keepalive_refusal(),
            Some("keepalive: a stream cannot use keepalive"),
            "{bad:?}"
        );
    }

    // body_from / body_to refused.
    assert_eq!(
        Request::post_json(url, "")
            .body_from("app:/data/a")
            .keepalive()
            .keepalive_refusal(),
        Some("keepalive: cannot be combined with exactBodyFrom")
    );
    assert_eq!(
        Request::get(url)
            .body_to("app:/data/a")
            .keepalive()
            .keepalive_refusal(),
        Some("keepalive: cannot be combined with exactBodyTo")
    );

    // Non-HTTP work and non-HTTP URL schemes refused.
    struct DummyWork;
    impl crate::HostWork for DummyWork {}
    for bad in [
        Request::storage(b"{}".to_vec()).keepalive(),
        Request::continuation::<DummyWork>(1).keepalive(),
        Request::capture_surface("s").keepalive(),
        Request::capture_canvas("s", "app:/a.png").keepalive(),
        Request::listen("unix:/tmp/a.sock", Default::default()).keepalive(),
        Request::native(vec![]).keepalive(),
        Request::auth(vec![]).keepalive(),
        Request::share_ack(vec![]).keepalive(),
        Request::process(vec![], false, 1024).keepalive(),
        Request::get("ftp://example.test/x").keepalive(),
        Request::get("wss://example.test/ws").keepalive(),
        Request::get("exact-activity:").keepalive(),
    ] {
        assert_eq!(
            bad.keepalive_refusal(),
            Some("keepalive: only HTTP takes keepalive"),
            "{bad:?}"
        );
    }
}
