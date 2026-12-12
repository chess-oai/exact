use super::*;

#[test]
fn method_specific_answers_share_a_prefix_and_survive_reload() {
    let f = Faults::default();
    let url = "https://goals.example.test/goal";
    for (method, text) in [
        (Some("GET"), "old"),
        (Some("PUT"), "saved"),
        (None, "fallback"),
    ] {
        f.answer_method(
            url,
            method,
            &serde_json::json!({"status":200,"headers":{},"body":text}),
        )
        .unwrap();
    }
    let f = Faults::parse(&f.spec()).unwrap();
    for (method, text) in [("GET", "old"), ("PUT", "saved"), ("POST", "fallback")] {
        let response = f.take_method(url, method, true).unwrap().unwrap();
        assert_eq!(response.body, text.as_bytes());
    }
    assert!(f.pass(url));
    assert!(f.take_method(url, "GET", true).is_none());
}

#[test]
fn failure_counts_survive_replacement_and_reload() {
    let f = Faults::default();
    let prefix = "https://api.test/";
    f.arm(prefix, None).unwrap();
    assert!(f.take(prefix));
    f.answer(
        prefix,
        &serde_json::json!({"status":200,"headers":{},"body":"ok"}),
    )
    .unwrap();
    assert!(f.take_response(prefix, true).is_some());
    let f = Faults::parse(&f.spec()).unwrap();
    {
        let table = f.table();
        assert_eq!((table[0].hits, table[0].failure_hits), (1, 1));
    }
    f.arm(prefix, None).unwrap();
    assert!(f.take(prefix));
    let f = Faults::parse(&f.spec()).unwrap();
    {
        let table = f.table();
        assert_eq!((table[0].hits, table[0].failure_hits), (1, 2));
    }
}

#[test]
fn a_fetch_failure_prefix_with_delimiters_survives_replacement_and_reload() {
    let plan = || contract::compile("component App\n  view\n    text \"feed\"\n").unwrap();
    for prefix in [
        "/feed\rcursor",
        "/feed\tsegment",
        "/feed\nsegment",
        "/feed\r\nsegment",
    ] {
        let runner = Runner::boot(
            plan(),
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        runner.faults().arm(prefix, Some(2)).unwrap();
        let before = runner.faults().json();
        let spec = runner.faults().spec();
        if prefix == "/feed\rcursor" {
            assert_eq!(spec, "/feed\rcursor\t2\t2\t0\t1\t\t0\n");
        }
        assert_eq!(Faults::parse(&spec).unwrap().json(), before);
        let carried = runner.carry();
        let reloaded = Runner::boot_carrying(
            plan(),
            (),
            exact_kernel::Kernel::with_monospace(),
            &carried,
            Default::default(),
            "/",
        )
        .unwrap();
        assert_eq!(reloaded.faults().json(), before);
        assert!(reloaded.faults().take(&format!("{prefix}/item")));
    }
    assert_eq!(
        Faults::parse("/feed\t-\t-\t0\t1\t{\"prefix\":true}\t0").unwrap_err(),
        "fault entry kind `prefix` is unavailable"
    );
    assert_eq!(
        Faults::parse("\t-\t-\t0\t1\t{\"prefix\":\"/feed\\tsegment\",\"sourceHold\":true}\t0")
            .unwrap_err(),
        "fault entry kind `sourceHold` is unavailable"
    );
    for non_delimiter in [
        "\t-\t-\t0\t1\t{\"prefix\":\"/api\"}\t0",
        "\t-\t-\t0\t1\t{\"prefix\":\"/feed\\rcursor\"}\t0",
    ] {
        assert_eq!(
            Faults::parse(non_delimiter).unwrap_err(),
            "fail fetch: each line names a non-empty prefix"
        );
    }
}

#[test]
fn escaped_prefix_tables_reserve_hit_count_growth_within_the_64_kib_budget() {
    let second = "https://example.test/";
    let probe = Faults::default();
    probe.arm("/a\t", None).unwrap();
    probe.arm(second, None).unwrap();
    let base_bytes = probe.spec().len();

    // Exact 65,536-byte spec with trailing newline leaves no room for two zero-hit rows to grow.
    let full_prefix = format!("/a\t{}", "b".repeat(65536 - base_bytes));
    let full_spec = format!(
        "\t-\t-\t0\t1\t{}\t0\n{second}\t-\t-\t0\t1\t\t0\n",
        serde_json::json!({ "prefix": full_prefix })
    );
    assert_eq!(full_spec.len(), 65536);
    assert_eq!(
        Faults::parse(&full_spec).unwrap_err(),
        "answer fetch: launch fixtures exceed 64 KiB"
    );
    let faults = Faults::default();
    faults.arm(second, None).unwrap();
    let before = faults.json();
    assert_eq!(
        faults.arm(&full_prefix, None).unwrap_err(),
        "answer fetch: launch fixtures exceed 64 KiB"
    );
    assert_eq!(faults.json(), before);

    // Two zero-hit rows reserve 36 growth bytes; 10 hits on the second rule still reload cleanly.
    let fit_prefix = format!("/a\t{}", "b".repeat(65536 - base_bytes - 36));
    let fitting = Faults::default();
    fitting.arm(&fit_prefix, None).unwrap();
    fitting.arm(second, None).unwrap();
    for _ in 0..10 {
        assert!(fitting.take(second));
    }
    let carried = fitting.spec();
    assert!(carried.len() <= 65536);
    assert_eq!(Faults::parse(&carried).unwrap().json(), fitting.json());
}

#[test]
fn a_live_drive_loads_launch_faults_before_boot() {
    const CHILD: &str = "EXACT_FAULT_PARSE_CHILD";
    const PREFIX: &str = "https://api.test/";
    if let Ok(fixture) = std::env::var(CHILD) {
        let mut builder = exact_plan::builder::PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        builder.node(
            exact_kernel::NodeType::View as u8,
            None,
            None,
            0,
            &[],
            &[],
            None,
        );
        let result = Runner::boot(
            builder.finish().unwrap(),
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        );
        if fixture == "invalid" {
            assert!(result.is_err(), "invalid launch fixtures must refuse boot");
        } else {
            assert!(result.unwrap().faults().take("https://api.test/first"));
        }
        return;
    }
    for mode in ["1", "live"] {
        for (fixture, spec) in [
            ("valid", PREFIX),
            ("invalid", "https://api.test/\t-\t-\t0\t1\t{"),
        ] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "runner::faults::tests::a_live_drive_loads_launch_faults_before_boot",
                ])
                .env(CHILD, fixture)
                .env("EXACT_AGENT", mode)
                .env("EXACT_AGENT_FAIL_FETCH", spec)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{mode} {fixture}: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

#[test]
fn unicode_launch_fixture_has_the_same_byte_budget_as_javascript() {
    let head = "https://api.test/\t-\t-\t0\t1\t";
    let mut body = "\u{2028}".to_string();
    let json = |body: &str| format!("{{\"status\":200,\"headers\":{{}},\"body\":\"{body}\"}}");
    body.push_str(&"a".repeat(65514 - head.len() - json(&body).len()));
    let spec = format!("{head}{}", json(&body));
    assert_eq!(spec.len(), 65514);
    let faults = Faults::parse(&spec).unwrap();
    assert_eq!(faults.spec().len(), 65517);
    assert!(Faults::parse(&faults.spec()).is_ok());
    body.push_str("aa");
    assert!(Faults::parse(&format!("{head}{}", json(&body))).is_err());
}

#[test]
fn response_fixtures_refuse_an_unreloadable_table_without_replacing_it() {
    let faults = Faults::default();
    let response = serde_json::json!({"status":200,"headers":{},"body":"a".repeat(40000)});
    faults.answer("https://api.test/a", &response).unwrap();
    let before = faults.json();
    assert!(faults.answer("https://api.test/b", &response).is_err());
    assert_eq!(faults.json(), before);
    let escaped = serde_json::json!({"status":200,"headers":{},"body":"\n".repeat(40000)});
    assert!(faults.answer("https://api.test/a", &escaped).is_err());
    assert_eq!(faults.json(), before);
    assert!(Faults::parse(&faults.spec()).is_ok());
}

#[test]
fn response_header_limit_is_checked_before_arming() {
    let faults = Faults::default();
    let prefix = "https://api.test/";
    let headers = (0..1024)
        .map(|i| (format!("x-{i}"), serde_json::json!("v")))
        .collect::<serde_json::Map<_, _>>();
    let mut response = serde_json::json!({"status":200,"headers":headers,"body":"ok"});
    faults.answer(prefix, &response).unwrap();
    let before = faults.json();
    response["headers"]["x-excess"] = serde_json::json!("v");
    assert!(faults.answer(prefix, &response).is_err());
    assert_eq!(faults.json(), before);
    assert!(Faults::parse(&format!("{prefix}\t-\t-\t0\t1\t{response}")).is_err());
    assert!(faults.lines.lock().unwrap().is_empty());
}

#[test]
fn response_fixtures_refuse_oversized_bodies_and_preserve_duplicate_set_cookie_headers() {
    let faults = Faults::default();
    let oversized = serde_json::json!({"status":200,"headers":{},"body":"a".repeat(70 * 1024)});
    assert!(
        faults.answer("https://api.test/", &oversized).is_err(),
        "accepted oversized fixture"
    );
    assert!(Faults::parse(&format!("https://api.test/\t-\t-\t0\t1\t{oversized}")).is_err());
    assert!(faults.is_empty());

    let with_cookies = serde_json::json!({
        "status": 200,
        "headers": [
            ["Set-Cookie", "sid=1; HttpOnly"],
            ["Set-Cookie", "csrf=2; SameSite=Strict"],
            ["Set-Cookie2", "old=3"],
            ["Content-Type", "application/json"]
        ],
        "body": "{}"
    });
    faults.answer("https://api.test/", &with_cookies).unwrap();
    let reloaded = Faults::parse(&faults.spec()).unwrap();
    assert_eq!(reloaded.json(), faults.json());
    let answer = reloaded
        .take_response("https://api.test/login", true)
        .unwrap()
        .unwrap();
    assert_eq!(
        answer.headers,
        vec![
            ("set-cookie".into(), "sid=1; HttpOnly".into()),
            ("set-cookie".into(), "csrf=2; SameSite=Strict".into()),
            ("set-cookie2".into(), "old=3".into()),
            ("content-type".into(), "application/json".into()),
        ]
    );
}

#[test]
fn response_fixtures_validate_before_replacing_and_round_trip_at_launch() {
    let faults = Faults::default();
    let response = serde_json::json!({"status": 200, "headers": {"Content-Type": "application/json"}, "body": "{\"text\":\"Hello 🌍\\n\"}"});
    faults.answer("https://api.test/", &response).unwrap();
    assert_eq!(Faults::parse(&faults.spec()).unwrap().json(), faults.json());
    assert!(
        !faults.take("https://api.test/"),
        "long polls leave answers unused"
    );
    for bad in [
        serde_json::json!({"status": 302, "headers": {}, "body": ""}),
        serde_json::json!({"status": 204, "headers": {}, "body": "not empty"}),
        serde_json::json!({"status": 200, "headers": {"x": "one\r\ntwo"}, "body": ""}),
        serde_json::json!({"status": 200, "headers": {}, "body": "x".repeat(1024 * 1024 + 1)}),
    ] {
        assert!(faults.answer("https://api.test/", &bad).is_err());
    }
    let answer = faults
        .take_response("https://api.test/greeting", true)
        .unwrap()
        .unwrap();
    assert_eq!(answer.status, 200);
    assert_eq!(answer.headers[0].0, "content-type");
    faults.arm("https://api.test/", None).unwrap();
    assert!(faults
        .take_response("https://api.test/greeting", true)
        .unwrap()
        .is_none());
}

#[test]
fn poll_attempts_share_live_faults_but_other_streams_do_not_take_them() {
    let mut builder = exact_plan::builder::PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    builder.node(
        exact_kernel::NodeType::View as u8,
        None,
        None,
        0,
        &[],
        &[],
        None,
    );
    let mut runner = Runner::boot(
        builder.finish().unwrap(),
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let fault = runner.fetch_fault();
    let url = "https://api.test/changes?since=0";
    runner.faults().arm("https://api.test/", None).unwrap();
    runner.faults().arm(url, Some(1)).unwrap();
    for kind in 0..5 {
        let mut request = crate::Request::get(url);
        request.stream = true;
        match kind {
            1 => request.bytes = true,
            2 => request.socket = true,
            3 => request.upload_progress = true,
            4 => request = request.long_poll("since", "seq"),
            _ => {}
        }
        let out = RequestOut {
            completion: None,
            ticket: 1,
            target: "live".into(),
            request,
            class: Default::default(),
            forced: false,
        };
        assert!(runner.fault_dispatch(&out).is_none());
    }
    assert!(runner.faults().json().contains("\"left\":1,\"hits\":0"));
    assert!(fault(url).unwrap().contains(url));
    assert!(
        fault(url).is_some(),
        "the spent prefix lets the shorter one decide"
    );
    runner.faults().pass("https://api.test/");
    assert!(fault(url).is_none());
    assert!(fault("https://other.test/").is_none());
    runner.take_requests();
    assert_eq!(
        runner
            .journal()
            .filter(|l| l.contains("fetch failed (driver fault)"))
            .count(),
        2
    );
}

#[test]
fn answers_do_not_hide_shorter_failures_from_polls_or_presence() {
    let faults = Faults::default();
    faults.arm("https://api.test/", Some(2)).unwrap();
    faults
        .answer(
            "https://api.test/items",
            &serde_json::json!({"status": 200, "headers": {}, "body": "fixture"}),
        )
        .unwrap();
    assert!(!faults.holds("https://api.test/items"));
    assert!(faults.take("https://api.test/items/stream"));
    assert!(faults.take("https://api.test/items/stream"));
    assert!(!faults.take("https://api.test/items/stream"));
    let table = faults.table();
    assert_eq!(table[0].hits, 2);
    assert_eq!(table[1].hits, 0);
}

#[test]
fn the_longest_prefix_decides_counts_run_out_and_pass_keeps_hits() {
    let f = Faults::default();
    f.arm("https://api.test/", None).unwrap();
    f.arm("https://api.test/recipes", Some(1)).unwrap();
    assert!(f.take("https://api.test/recipes/3"));
    let json = f.json();
    assert!(
        json.contains("\"prefix\":\"https://api.test/recipes\""),
        "{json}"
    );
    assert!(json.contains("\"left\":0"), "{json}");
    // Its count spent, the shorter prefix decides.
    assert!(f.take("https://api.test/recipes/3"));
    assert!(!f.take("https://other.test/"));
    assert!(f.pass("https://api.test/"));
    assert!(!f.take("https://api.test/x"));
    assert!(
        f.json()
            .contains("\"left\":null,\"hits\":1,\"armed\":false"),
        "{}",
        f.json()
    );
    // Arming again replaces the entry.
    f.arm("https://api.test/", Some(2)).unwrap();
    assert!(f.json().contains("\"left\":2,\"hits\":0"), "{}", f.json());
    assert!(f.arm("", None).is_err());
    assert!(f.arm("x", Some(0)).is_err());
}

#[test]
fn a_reload_carries_the_table_as_it_is() {
    let f = Faults::default();
    f.arm("https://a.test/", Some(1)).unwrap();
    assert!(f.take("https://a.test/1"));
    f.arm("https://b.test/", None).unwrap();
    f.pass("https://b.test/");
    let carried = Faults::parse(&f.spec()).unwrap();
    assert_eq!(carried.json(), f.json());
    assert!(
        !carried.take("https://a.test/2"),
        "a spent count stays spent"
    );
    assert!(
        !carried.take("https://b.test/"),
        "a passed prefix stays passed"
    );
    assert!(Faults::parse("\t2").is_err());
    assert!(Faults::parse("x\t0").is_err());
    assert!(Faults::parse("x\tmany").is_err());
    let launch = Faults::parse("https://c.test/\nhttps://d.test/\t2\n").unwrap();
    assert!(launch
        .json()
        .contains("\"prefix\":\"https://d.test/\",\"times\":2,\"left\":2"));
}

#[test]
fn a_reload_refuses_an_unknown_fault_without_losing_the_live_table() {
    let plan = || contract::compile("component App\n  view\n    text \"feed\"\n").unwrap();
    let runner = Runner::boot(
        plan(),
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    runner
        .faults()
        .arm_source("feedWindow", None, None)
        .unwrap();
    let before = runner.faults().json();
    let mut carried = runner.carry();
    carried
        .faults
        .as_mut()
        .unwrap()
        .push_str("\nfeedWindow\t-\t-\t0\t1\t{\"sourceHold\":true}\t0");
    let replacement = Runner::boot_carrying(
        plan(),
        (),
        exact_kernel::Kernel::with_monospace(),
        &carried,
        Default::default(),
        "/",
    );
    assert!(matches!(replacement,
        Err(super::super::RunnerError::InvalidFaults(message))
            if message == "fault entry kind `sourceHold` is unavailable"));
    assert_eq!(runner.faults().json(), before);
}

#[test]
fn launch_checks_for_unknown_keys_before_selecting_the_fixture_kind() {
    let head = "/feed\t-\t-\t0\t1\t";
    let unknown = format!("{head}{{\"message\":\"waiting\",\"sourceHold\":true}}");
    assert_eq!(
        Faults::parse(&unknown).unwrap_err(),
        "fault entry kind `sourceHold` is unavailable"
    );
    assert_eq!(
        Faults::parse("/feed\t0\t0\t0\t1\t{\"sourceHold\":true}\t0").unwrap_err(),
        "fault entry kind `sourceHold` is unavailable"
    );
    assert_eq!(
        Faults::parse_admitting("/feed\t0\t0\t0\t1\t{\"holdSource\":true}\t0", |f| {
            (f != FaultFamily::HoldSource)
                .then_some(())
                .ok_or_else(|| "hold source is unavailable on the web".into())
        })
        .unwrap_err(),
        "hold source is unavailable on the web"
    );
    assert_eq!(
        Faults::parse("/feed\t0\t0\t0\t1\t{\"holdSource\":true}\t0").unwrap_err(),
        "hold source does not take a count"
    );
    let response = r#""status":201,"headers":{},"body":"ok""#;
    let table = Faults::parse(&format!("{head}{{{response},\"source\":false}}")).unwrap();
    assert_eq!(
        table.json(),
        Faults::parse(&format!("{head}{{{response}}}"))
            .unwrap()
            .json()
    );
}

#[test]
fn source_fault_operation_replies_match_the_wire_snapshots() {
    let plan = contract::compile(
        "component App\n  resource feed = feedWindow() when false as shape string else empty()\n  view\n    text feed\n",
    ).unwrap();
    let runner = Runner::boot(
        plan,
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    for (faults, entry) in [
        (
            r#"{"failSource":"feedWindow","times":2,"message":"down"}"#,
            r#"{"prefix":"feedWindow","family":"source","message":"down","times":2,"left":2,"hits":0,"armed":true,"failureHits":0}"#,
        ),
        (
            r#"{"answerSource":"feedWindow","value":"ready"}"#,
            r#"{"prefix":"feedWindow","family":"source","times":null,"left":null,"hits":0,"armed":true,"failureHits":0,"hasAnswer":true,"answer":"ready"}"#,
        ),
        (
            r#"{"failSource":"feedWindow"}"#,
            r#"{"prefix":"feedWindow","family":"source","times":null,"left":null,"hits":0,"armed":true,"failureHits":0}"#,
        ),
        (
            r#"{"passSource":"feedWindow"}"#,
            r#"{"prefix":"feedWindow","family":"source","times":null,"left":null,"hits":0,"armed":false,"failureHits":0}"#,
        ),
    ] {
        let reply =
            crate::agent::handle(&runner, &format!(r#"{{"op":"prefer","faults":{faults}}}"#));
        assert_eq!(
            reply,
            format!(r#"{{"faults":[{entry}],"generation":1,"epoch":1,"incarnation":1,"clock":0}}"#)
        );
    }
}

#[test]
fn error_status_response_fixtures_count_as_failures_in_both_paths() {
    let mut builder = exact_plan::builder::PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    builder.node(
        exact_kernel::NodeType::View as u8,
        None,
        None,
        0,
        &[],
        &[],
        None,
    );
    struct Granted;
    impl DataSource for Granted {
        fn query(
            &mut self,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, crate::DataError> {
            Err(crate::DataError::UnknownSource(source.into()))
        }
        fn grants(&self) -> &str {
            "net.fetch https://api.test"
        }
    }
    let mut runner = Runner::boot(
        builder.finish().unwrap(),
        Granted,
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let faults = runner.faults().clone();
    faults
        .answer(
            "https://api.test/ok",
            &serde_json::json!({"status": 200, "headers": {}, "body": "ok"}),
        )
        .unwrap();
    faults
        .answer(
            "https://api.test/missing",
            &serde_json::json!({"status": 404, "headers": {}, "body": "nope"}),
        )
        .unwrap();
    faults
        .answer(
            "https://api.test/broken",
            &serde_json::json!({"status": 500, "headers": {}, "body": "boom"}),
        )
        .unwrap();
    // Path 1: `take_response`.
    assert_eq!(
        faults
            .take_response("https://api.test/ok", true)
            .unwrap()
            .unwrap()
            .status,
        200
    );
    assert_eq!(
        faults
            .take_response("https://api.test/missing", true)
            .unwrap()
            .unwrap()
            .status,
        404
    );
    // Path 2: `Runner::fault_dispatch` (the normal HTTP dispatch closure).
    let out = RequestOut {
        completion: None,
        ticket: 7,
        target: "items".into(),
        request: crate::Request::get("https://api.test/broken"),
        class: Default::default(),
        forced: false,
    };
    let work = runner.fault_dispatch(&out).expect("matched 500 answer");
    match work {
        Dispatch::Run(Work::HttpResponse(run)) => match run() {
            Outcome::Response(response) => assert_eq!(response.status, 500),
            other => panic!("expected Response outcome, got {other:?}"),
        },
        _ => panic!("expected Dispatch::Run(Work::HttpResponse)"),
    }
    let table = faults.table();
    let counts: Vec<_> = table
        .iter()
        .map(|f| (f.prefix.as_str(), f.hits, f.failure_hits))
        .collect();
    assert_eq!(
        counts,
        vec![
            ("https://api.test/ok", 1, 0),
            ("https://api.test/missing", 1, 1),
            ("https://api.test/broken", 1, 1),
        ]
    );
    drop(table);
    let carried = Faults::parse(&faults.spec()).unwrap();
    assert_eq!(carried.json(), faults.json());
}

#[test]
fn hold_fetch_rules_are_orthogonal_to_fetch_rules_and_round_trip_tsv() {
    let faults = Faults::default();
    faults.hold_method("https://api.test/items", None).unwrap();
    faults
        .hold_method("https://api.test/items", Some("post"))
        .unwrap();
    faults
        .answer_method(
            "https://api.test/items",
            Some("POST"),
            &serde_json::json!({"status": 200, "headers": {}, "body": "ok"}),
        )
        .unwrap();

    // Hold namespace matches independently of answer/fail namespace, preferring explicit method.
    assert_eq!(
        faults.match_hold("https://api.test/items/1", "POST"),
        Some(("https://api.test/items".into(), Some("POST".into())))
    );
    assert_eq!(
        faults.match_hold("https://api.test/items/1", "GET"),
        Some(("https://api.test/items".into(), None))
    );
    // Count hit + timeout on POST hold; failureHits increments only on timeout.
    faults.count_hold_hit("https://api.test/items", Some("POST"));
    faults.count_hold_timeout("https://api.test/items", Some("POST"));
    faults.count_hold_hit("https://api.test/items", None);

    let json: serde_json::Value = serde_json::from_str(&faults.json_with_parked(|p, m| {
        if p == "https://api.test/items" && m.is_none() {
            2
        } else {
            0
        }
    }))
    .unwrap();
    let arr = json.as_array().unwrap();
    let get_hold = arr
        .iter()
        .find(|f| f["family"] == "hold" && f.get("method").is_none())
        .unwrap();
    assert_eq!(get_hold["hits"], 1);
    assert_eq!(get_hold["failureHits"], 0);
    assert_eq!(get_hold["parked"], 2);
    let post_hold = arr
        .iter()
        .find(|f| f["family"] == "hold" && f["method"] == "POST")
        .unwrap();
    assert_eq!(post_hold["hits"], 1);
    assert_eq!(post_hold["failureHits"], 1);
    assert_eq!(post_hold["parked"], 0);

    // Exact-method disarm leaves wildcard hold armed; wildcard disarm disarms remaining holds.
    assert!(faults.disarm_hold("https://api.test/items", Some("POST")));
    assert!(!faults.disarm_hold("https://api.test/items", Some("POST")));
    assert_eq!(
        faults.match_hold("https://api.test/items/1", "POST"),
        Some(("https://api.test/items".into(), None))
    );
    assert!(faults.disarm_hold("https://api.test/items", None));
    assert!(faults
        .match_hold("https://api.test/items/1", "GET")
        .is_none());
    // Answer rule on same prefix is untouched.
    assert!(faults
        .take_method("https://api.test/items", "POST", true)
        .is_some());

    // Launch TSV round-trip preserves hold family, method, armed flag, hits, and failureHits.
    let carried = Faults::parse(&faults.spec()).unwrap();
    assert_eq!(carried.json(), faults.json());
}

#[test]
fn fetch_log_records_answer_fetch_in_issue_order_and_clears_on_share_faults() {
    use crate::{HttpScheduling, Request, RequestClass, RequestOut, Runner};

    struct Granted;
    impl DataSource for Granted {
        fn query(
            &mut self,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, crate::DataError> {
            Err(crate::DataError::UnknownSource(source.into()))
        }
        fn grants(&self) -> &str {
            "net.fetch https://api.test\nfs.read app:/data"
        }
    }

    let plan = contract::compile("component App\n  view\n    text \"hi\"\n").unwrap();
    let mut runner = Runner::boot(
        plan.clone(),
        Granted,
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    runner
        .faults()
        .answer_method(
            "https://api.test/v1/items",
            Some("POST"),
            &serde_json::json!({"status": 204, "headers": {}, "body": ""}),
        )
        .unwrap();
    runner
        .faults()
        .answer_method(
            "https://api.test/api",
            Some("POST"),
            &serde_json::json!({"status": 200, "headers": {}, "body": "ok"}),
        )
        .unwrap();
    runner
        .faults()
        .hold_method("https://api.test/api/first", Some("POST"))
        .unwrap();
    runner.faults().arm("https://api.test/down", None).unwrap();

    let post = |url: &str, body: Vec<u8>| {
        let mut r = Request::get(url);
        r.method = "POST".into();
        r.body = body;
        r
    };
    let mk = |ticket: u64, request: Request| RequestOut {
        completion: None,
        ticket,
        target: "m".into(),
        class: RequestClass::Ordered,
        request,
        forced: false,
    };
    let run_answer = |runner: &mut Runner<_>, out: &RequestOut| {
        let Some(Dispatch::Run(Work::HttpResponse(f))) = runner.fault_dispatch(out) else {
            panic!("expected answer fetch Work::HttpResponse");
        };
        f()
    };

    // 1. Out-of-order completion preserves issue order via `r.ticket`, strips forbidden
    //    ibex headers, and redacts credential headers to null.
    let mut r1 = post("https://api.test/v1/items", b"{\"seq\":1}".to_vec());
    r1.headers = vec![
        ("Content-Type".into(), "application/json".into()),
        ("Authorization".into(), "Bearer secret-tok".into()),
        ("Cookie".into(), "sid=abc".into()),
        ("Proxy-Authorization".into(), "Basic xyz".into()),
        ("Host".into(), "evil.test".into()),
        ("X-Custom".into(), " first ".into()),
        ("x-custom".into(), "second".into()),
    ];
    let mut r2 = post("https://api.test/v1/items", b"{\"seq\":2}".to_vec());
    r2.headers = vec![("Content-Type".into(), "application/json".into())];
    let Some(Dispatch::Run(Work::HttpResponse(f1))) = runner.fault_dispatch(&mk(10, r1)) else {
        panic!("expected f1");
    };
    let Some(Dispatch::Run(Work::HttpResponse(f2))) = runner.fault_dispatch(&mk(11, r2)) else {
        panic!("expected f2");
    };
    // Complete ticket 11 BEFORE ticket 10: ticket 11 must remain `last`.
    assert!(matches!(f2(), Outcome::Response(_)));
    assert!(matches!(f1(), Outcome::Response(_)));
    let log: serde_json::Value = serde_json::from_str(&runner.faults().fetches_json(true)).unwrap();
    let rec = log
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["prefix"] == "https://api.test/v1/items")
        .unwrap();
    assert_eq!(rec["times"], 2);
    assert_eq!(rec["method"], "POST");
    assert_eq!(rec["last"]["body"], "{\"seq\":2}");

    // Verify credential redaction and forbidden-header stripping on a third ticket (ticket 12).
    let mut r3 = post("https://api.test/v1/items", b"{\"seq\":3}".to_vec());
    r3.headers = vec![
        ("Authorization".into(), "Bearer secret-tok".into()),
        ("Cookie".into(), "sid=abc".into()),
        ("Proxy-Authorization".into(), "Basic xyz".into()),
        ("Host".into(), "evil.test".into()),
        ("X-Tag".into(), " a ".into()),
        ("x-tag".into(), "b".into()),
    ];
    assert!(matches!(
        run_answer(&mut runner, &mk(12, r3)),
        Outcome::Response(_)
    ));
    let raw_log = runner.faults().fetches_json(true);
    assert!(!raw_log.contains("secret-tok"), "{raw_log}");
    assert!(!raw_log.contains("sid=abc"), "{raw_log}");
    assert!(!raw_log.contains("Basic xyz"), "{raw_log}");
    let log: serde_json::Value = serde_json::from_str(&raw_log).unwrap();
    let rec = log
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["prefix"] == "https://api.test/v1/items")
        .unwrap();
    assert_eq!(rec["times"], 3);
    assert_eq!(
        rec["last"]["headers"]["authorization"],
        serde_json::Value::Null
    );
    assert_eq!(rec["last"]["headers"]["cookie"], serde_json::Value::Null);
    assert_eq!(
        rec["last"]["headers"]["proxy-authorization"],
        serde_json::Value::Null
    );
    assert!(rec["last"]["headers"].get("host").is_none());
    assert_eq!(rec["last"]["headers"]["x-tag"], "a, b");

    // 2. Astra R3 #5: hold ticket 20 at /api/first, send ticket 21 to /api/second,
    //    then release ticket 20 -> /api records times == 2 and keeps ticket 21 as last!
    let held_out = mk(
        20,
        post("https://api.test/api/first", b"{\"id\":1}".to_vec()),
    );
    assert!(matches!(
        runner.fault_dispatch(&held_out),
        Some(Dispatch::Held)
    ));
    let second_out = mk(
        21,
        post("https://api.test/api/second", b"{\"id\":2}".to_vec()),
    );
    assert!(matches!(
        run_answer(&mut runner, &second_out),
        Outcome::Response(_)
    ));
    // Releasing ticket 20 re-dispatches with its original ticket 20 into /api.
    assert!(runner
        .faults()
        .disarm_hold("https://api.test/api/first", Some("POST")));
    assert!(matches!(
        run_answer(&mut runner, &held_out),
        Outcome::Response(_)
    ));
    let log: serde_json::Value = serde_json::from_str(&runner.faults().fetches_json(true)).unwrap();
    let api_rec = log
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["prefix"] == "https://api.test/api")
        .unwrap();
    assert_eq!(api_rec["times"], 2);
    assert_eq!(api_rec["last"]["body"], "{\"id\":2}");

    // 3. `fail fetch` and unmatched/ungranted requests record nothing.
    let fail_out = mk(30, post("https://api.test/down", b"{}".to_vec()));
    assert!(matches!(
        runner.fault_dispatch(&fail_out),
        Some(Dispatch::Run(Work::Now(_)))
    ));
    let unmatched_out = mk(31, Request::get("https://api.test/unmatched"));
    assert!(runner.fault_dispatch(&unmatched_out).is_none());
    let ungranted_out = mk(32, post("https://evil.test/v1/items", b"{}".to_vec()));
    assert!(runner.fault_dispatch(&ungranted_out).is_none());
    let log: serde_json::Value = serde_json::from_str(&runner.faults().fetches_json(true)).unwrap();
    assert!(log
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["prefix"] != "https://api.test/down"));

    // 4. Special body classifications: >64 KiB, non-UTF-8, exactBodyFrom (no file I/O),
    //    and maxResponseBytes refusal still increments times.
    let over = mk(40, post("https://api.test/v1/items", vec![b'a'; 65 * 1024]));
    assert!(matches!(
        run_answer(&mut runner, &over),
        Outcome::Response(_)
    ));
    let log: serde_json::Value = serde_json::from_str(&runner.faults().fetches_json(true)).unwrap();
    let rec = log
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["prefix"] == "https://api.test/v1/items")
        .unwrap();
    assert_eq!(rec["last"]["bodyOverLimit"], true);
    assert_eq!(rec["last"]["bodyBytes"], 65 * 1024);

    let bin = mk(41, post("https://api.test/v1/items", vec![0xff, 0xfe]));
    assert!(matches!(
        run_answer(&mut runner, &bin),
        Outcome::Response(_)
    ));
    let log: serde_json::Value = serde_json::from_str(&runner.faults().fetches_json(true)).unwrap();
    let rec = log
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["prefix"] == "https://api.test/v1/items")
        .unwrap();
    assert_eq!(rec["last"]["bodyBinary"], true);

    let mut file_req = post("https://api.test/v1/items", Vec::new());
    file_req.body_from = Some("app:/data/never-opened.json".into());
    assert!(matches!(
        run_answer(&mut runner, &mk(42, file_req)),
        Outcome::Response(_)
    ));
    let log: serde_json::Value = serde_json::from_str(&runner.faults().fetches_json(true)).unwrap();
    let rec = log
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["prefix"] == "https://api.test/v1/items")
        .unwrap();
    assert!(rec["last"]["bodyUnreadable"]
        .as_str()
        .unwrap()
        .contains("exactBodyFrom"));

    let mut tiny = post("https://api.test/api", b"{\"tiny\":true}".to_vec());
    tiny.http = HttpScheduling::Independent {
        max_response_bytes: 1,
    };
    assert!(matches!(
        run_answer(&mut runner, &mk(43, tiny)),
        Outcome::Failed { .. }
    ));
    let log: serde_json::Value = serde_json::from_str(&runner.faults().fetches_json(true)).unwrap();
    let api_rec = log
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["prefix"] == "https://api.test/api")
        .unwrap();
    assert_eq!(api_rec["times"], 3);

    // 5. Leading UTF-8 BOM is preserved on raw text capture (matching web `ignoreBOM: true`).
    let bom_req = post(
        "https://api.test/v1/items",
        "\u{FEFF}sample".as_bytes().to_vec(),
    );
    assert!(matches!(
        run_answer(&mut runner, &mk(51, bom_req)),
        Outcome::Response(_)
    ));
    let bom_log: serde_json::Value =
        serde_json::from_str(&runner.faults().fetches_json(true)).unwrap();
    let bom_rec = bom_log
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["prefix"] == "https://api.test/v1/items")
        .unwrap();
    assert_eq!(bom_rec["last"]["body"], "\u{FEFF}sample");

    // A methodless fixture keeps the method of its last request in issue order,
    // uppercased: `GET, PATCH` and `PATCH, GET` read differently.
    runner
        .faults()
        .answer_method(
            "https://api.test/any",
            None,
            &serde_json::json!({"status": 204, "headers": {}, "body": ""}),
        )
        .unwrap();
    let last_method = |runner: &mut Runner<_>, first: u64, then: u64| {
        let get = Request::get("https://api.test/any");
        let mut patch = post("https://api.test/any", Vec::new());
        patch.method = "patch".into();
        assert!(matches!(
            run_answer(runner, &mk(first, get)),
            Outcome::Response(_)
        ));
        assert!(matches!(
            run_answer(runner, &mk(then, patch)),
            Outcome::Response(_)
        ));
        let log: serde_json::Value =
            serde_json::from_str(&runner.faults().fetches_json(true)).unwrap();
        let rec = log
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["prefix"] == "https://api.test/any")
            .unwrap();
        assert!(rec.get("method").is_none());
        rec["last"]["method"].as_str().unwrap().to_string()
    };
    assert_eq!(last_method(&mut runner, 70, 71), "PATCH");
    // The PATCH issued first (ticket 72) completes after the GET (73): the GET stays last.
    assert_eq!(last_method(&mut runner, 73, 72), "GET");

    // 6. `share_faults` on in-process reload clears `state.fetches`, keeps fault entries,
    //    and isolates from late completions of the replaced runner.
    let old_faults = runner.faults().clone();
    let mut reloaded = Runner::boot(
        plan,
        Granted,
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    reloaded.share_faults(&old_faults);
    assert!(reloaded.faults().fetches_empty());
    assert!(!reloaded.faults().is_empty());
    // Retiring request recording into old_faults does not leak into reloaded.
    assert!(matches!(
        run_answer(
            &mut runner,
            &mk(60, post("https://api.test/api", b"{}".to_vec()))
        ),
        Outcome::Response(_)
    ));
    assert!(reloaded.faults().fetches_empty());
}

/// A request may carry a secret in any header name or value, its body or its
/// URL (#3518). A plain `state` read shows each fixture's count alone, whatever
/// the request held; a revealed read adds its headers and body, never the URL,
/// and never a credential header's value. Each request puts the sentinel in one
/// more place, including where earlier redaction missed it: a header a source
/// filled from the store, padded with whitespace, a body field, a JSON key, a
/// query and a fragment.
#[test]
fn a_plain_state_read_shows_nothing_a_matched_request_carried() {
    use crate::{agent, Request, RequestClass, RequestOut, Runner};
    const SENTINEL: &str = "sentinel-7f3a";
    struct Kept;
    impl DataSource for Kept {
        fn query(
            &mut self,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, crate::DataError> {
            Err(crate::DataError::UnknownSource(source.into()))
        }
        fn grants(&self) -> &str {
            "net.fetch https://api.test\nsecret.keep api.key"
        }
    }
    let plan = contract::compile("component App\n  view\n    text \"hi\"\n").unwrap();
    let mut runner = Runner::boot_stored(
        plan,
        Kept,
        exact_kernel::Kernel::with_monospace(),
        vec![("api.key".into(), SENTINEL.as_bytes().to_vec())],
        Default::default(),
        "/",
    )
    .unwrap();
    let fixture = serde_json::json!({"status": 204, "headers": {}, "body": ""});
    (runner.faults())
        .answer_method("https://api.test/v1/items", Some("POST"), &fixture)
        .unwrap();
    let header = |name: &str, value: &str| vec![(name.to_string(), value.to_string())];
    let carriers = [
        (String::new(), header("X-API-Key", SENTINEL), String::new()),
        (
            String::new(),
            header("X-Signed", &format!(" Bearer {SENTINEL} ")),
            String::new(),
        ),
        (
            String::new(),
            header(&format!("x-{SENTINEL}"), "name"),
            String::new(),
        ),
        (
            String::new(),
            header("Authorization", SENTINEL),
            String::new(),
        ),
        (
            String::new(),
            Vec::new(),
            format!("{{\"refresh_token\":\"{SENTINEL}\"}}"),
        ),
        (String::new(), Vec::new(), format!("{{\"{SENTINEL}\":1}}")),
        (
            format!("?key={SENTINEL}#access_token={SENTINEL}"),
            Vec::new(),
            "q".into(),
        ),
    ];
    for (ticket, (suffix, headers, body)) in carriers.into_iter().enumerate() {
        let mut request = Request::get(&format!("https://api.test/v1/items{suffix}"));
        request.method = "POST".into();
        request.headers = headers.clone();
        request.body = body.clone().into_bytes();
        let out = RequestOut {
            completion: None,
            ticket: ticket as u64 + 1,
            target: "m".into(),
            class: RequestClass::Ordered,
            request,
            forced: false,
        };
        let Some(Dispatch::Run(Work::HttpResponse(answer))) = runner.fault_dispatch(&out) else {
            panic!("expected answer fetch Work::HttpResponse");
        };
        assert!(matches!(answer(), Outcome::Response(_)));
        let plain = agent::state_masking(&runner, r#"{"op":"state"}"#, 0.0, vec![]);
        assert!(!plain.contains(SENTINEL), "{plain}");
        let fetches = &serde_json::from_str::<serde_json::Value>(&plain).unwrap()["fetches"];
        let times = ticket as u64 + 1;
        assert_eq!(
            fetches,
            &serde_json::json!([{"prefix": "https://api.test/v1/items", "method": "POST", "times": times}])
        );
        let revealed =
            agent::state_masking(&runner, r#"{"op":"state","reveal":true}"#, 0.0, vec![]);
        let last =
            &serde_json::from_str::<serde_json::Value>(&revealed).unwrap()["fetches"][0]["last"];
        assert_eq!(last["body"], body.as_str());
        for (name, value) in &headers {
            let lower = name.to_ascii_lowercase();
            let kept = if lower == "authorization" {
                serde_json::Value::Null
            } else {
                value.trim().into()
            };
            assert_eq!(last["headers"][&lower], kept, "{revealed}");
        }
        assert!(!last.to_string().contains("access_token"), "{revealed}");
        assert!(!last.to_string().contains("key="), "{revealed}");
    }
}

#[test]
fn hold_source_refuses_runner_and_geometry_facts_and_round_trips() {
    let f = Faults::default();
    for blocked in [
        "exactTime",
        "exactGeometry",
        "exactNativeChain",
        "exactSafeAreaUnsettled",
    ] {
        assert!(f.hold_source(blocked).unwrap_err().contains(blocked));
        let line = format!("{blocked}\t-\t-\t0\t1\t{{\"holdSource\":true}}\t0");
        assert!(Faults::parse(&line).unwrap_err().contains(blocked));
    }
    for bad in [
        "feed\t2\t2\t0\t1\t{\"holdSource\":true}\t0",
        "feed\t-\t-\t0\t1\t{\"holdSource\":true}\t0\tGET",
        "feed\t-\t-\t0\t1\t{\"holdSource\":false}\t0",
        "feed\t-\t-\t0\t1\t{\"hold\":true,\"holdSource\":true}\t0",
        "feed\0x\t-\t-\t0\t1\t{\"holdSource\":true}\t0",
    ] {
        assert!(Faults::parse(bad).is_err(), "{bad}");
    }
    assert!(f.hold_source("feed\0x").is_err());
    f.hold_source("feedWindow").unwrap();
    assert!(f.source_held("feedWindow") && f.has_source_hold());
    f.count_hold_source_hit("feedWindow");
    // Re-arming an armed hold changes nothing and keeps its hit count.
    f.hold_source("feedWindow").unwrap();
    let carried = Faults::parse(&f.spec()).unwrap();
    assert_eq!(carried.json(), f.json());
    assert!(f.json().contains("\"family\":\"holdSource\""));
    assert!(f.json().contains("\"hits\":1,\"armed\":true"));
    // Release removes the entry, so the carried table holds nothing.
    assert!(f.release_source_hold("feedWindow"));
    assert!(!f.release_source_hold("feedWindow") && !f.json().contains("holdSource"));
    assert!(!Faults::parse(&f.spec()).unwrap().has_source_hold());
    // Arming again after release starts a fresh entry with hits 0.
    f.hold_source("feedWindow").unwrap();
    assert!(f.json().contains("\"hits\":0,\"armed\":true"));
    // A carried count at its largest stays there.
    let full = Faults::parse("feed\t-\t-\t4294967295\t1\t{\"holdSource\":true}\t0").unwrap();
    full.count_hold_source_hit("feed");
    assert!(full.json().contains("\"hits\":4294967295,\"armed\":true"));
    // Even an unarmed holdSource row refuses a render, matching the web validator.
    let unarmed = Faults::parse("feed\t-\t-\t0\t0\t{\"holdSource\":true}\t0").unwrap();
    assert!(!unarmed.source_held("feed") && unarmed.has_source_hold());
}

/// Launch lines arm in order, as `prefer` arms rules (LLP 1103 D5a): an
/// armed answer ends an earlier hold on its source, and a hold after an
/// answer keeps what the answer gives pending.
#[test]
fn launch_lines_arm_in_order_so_an_answer_ends_an_earlier_hold() {
    let f = Faults::default();
    f.answer_source("feed", serde_json::json!("A")).unwrap();
    let (answer, hold) = (f.spec(), "feed\t-\t-\t0\t1\t{\"holdSource\":true}\t0");
    let ended = Faults::parse(&format!("{hold}\n{answer}")).unwrap();
    assert!(!ended.has_source_hold() && ended.has_source_answer("feed"));
    let kept = Faults::parse(&format!("{answer}\n{hold}")).unwrap();
    assert!(kept.source_held("feed") && kept.has_source_answer("feed"));
    f.hold_source("feed").unwrap();
    assert_eq!(Faults::parse(&f.spec()).unwrap().json(), kept.json());
    f.answer_source("feed", serde_json::json!("A")).unwrap();
    assert_eq!(f.json(), ended.json());
    // A passed answer answers nothing, so it ends no hold.
    assert!(f.pass_source("feed"));
    let passed = Faults::parse(&format!("{hold}\n{}", f.spec())).unwrap();
    assert!(passed.source_held("feed") && !passed.has_source_answer("feed"));
    // A consumer that carries no hold (a render) refuses the hold line, though the answer after it ends the hold.
    let unheld = |family| match family {
        FaultFamily::HoldSource => Err("no holds".to_string()),
        _ => Ok(()),
    };
    let refused = Faults::parse_admitting(&format!("{hold}\n{answer}"), unheld);
    assert_eq!(refused.err().as_deref(), Some("no holds"));
    assert!(Faults::parse_admitting(&answer, unheld)
        .unwrap()
        .has_source_answer("feed"));
}

#[test]
fn source_spec_and_parse_source_only_filter_non_source_families() {
    let fetch_only = Faults::parse("https://api.example/feed\t1\t1\t0\t1\t\t0").unwrap();
    assert_eq!(fetch_only.source_spec(), None);
    let mixed = Faults::parse(
        "https://api.example/feed\t1\t1\t0\t1\t\t0\n\
         https://api.example/hold\t-\t-\t0\t1\t{\"hold\":true}\t0\n\
         feed\t1\t0\t1\t1\t{\"source\":true}\t0\n\
         other\t-\t-\t1\t1\t{\"source\":true,\"answer\":\"OK\"}\t0",
    )
    .unwrap();
    let src = mixed.source_spec().expect("source entries");
    assert!(
        !src.contains("https://api.example/"),
        "non-source leaked: {src}"
    );
    let parsed = Faults::parse_source_only(&src).unwrap();
    assert!(parsed.has_source_rule("feed") && parsed.has_source_rule("other"));
    for bad in [
        "",
        "   \n",
        "https://api.example/feed\t1\t1\t0\t1\t\t0",
        "https://api.example/hold\t-\t-\t0\t1\t{\"hold\":true}\t0",
        "https://api.example/s\t-\t-\t0\t1\t{\"stream\":{\"status\":200,\"headers\":{},\"events\":[]}}\t0",
        "feed\t-\t-\t0\t1\t{\"holdSource\":true}\t0",
        "feed\t-\t-\t0\t0\t{\"holdSource\":true}\t0",
        "feed\t1\t0\t1\t1\t{\"source\":true}\t0\nhttps://api.example/feed\t1\t1\t0\t1\t\t0",
        // A hold the answer after it ends is still a line of another family.
        "feed\t-\t-\t0\t1\t{\"holdSource\":true}\t0\nfeed\t-\t-\t0\t1\t{\"source\":true,\"answer\":1}\t0",
    ] {
        assert!(Faults::parse_source_only(bad).is_err(), "{bad}");
    }
    // `for_checkpoint` merges carried `Source` rules by name without wiping other launch rules.
    let launch = "https://api.example/feed\t1\t1\t0\t1\t\t0\n\
                  feed\t1\t1\t0\t1\t{\"source\":true}\t0\n\
                  other\t1\t1\t0\t1\t{\"source\":true}\t0";
    let carried = "feed\t1\t0\t1\t1\t{\"source\":true}\t1\n\
                   extra\t-\t-\t0\t1\t{\"source\":true,\"answer\":\"X\"}\t0";
    let merged = crate::time::with_launch_faults(Some(launch.into()), || {
        Faults::for_checkpoint(Some(carried), 0).unwrap()
    });
    let spec = merged.spec();
    assert!(
        spec.contains("https://api.example/feed\t1\t1\t0\t1\t")
            && spec.contains("feed\t1\t0\t1\t1\t")
            && spec.contains("other\t1\t1\t0\t1\t")
            && spec.contains("extra\t-\t-\t0\t1\t"),
        "{spec}"
    );
}

#[test]
fn a_fail_source_message_counts_toward_the_table_bound() {
    let msg = "x".repeat(35_000);
    let launch = format!("a\t1\t1\t0\t1\t{{\"source\":true,\"message\":\"{msg}\"}}\t0");
    let carried = format!("b\t1\t1\t0\t1\t{{\"source\":true,\"message\":\"{msg}\"}}\t0");
    assert!(Faults::parse(&launch).is_ok());
    assert!(Faults::parse_source_only(&carried).is_ok());
    let err = crate::time::with_launch_faults(Some(launch.clone()), || {
        Faults::for_checkpoint(Some(&carried), 0).unwrap_err()
    });
    assert_eq!(err, "answer fetch: launch fixtures exceed 64 KiB");
    let extra_err = crate::time::with_launch_faults(Some(String::new()), || {
        Faults::for_checkpoint(Some(&carried), 35_100).unwrap_err()
    });
    assert_eq!(extra_err, "answer fetch: launch fixtures exceed 64 KiB");

    // Arming the second rule is refused too, leaving the table.
    let faults = Faults::parse(&launch).unwrap();
    let before = faults.json();
    assert_eq!(
        faults.arm_source("b", Some(&msg), Some(1)).unwrap_err(),
        "answer fetch: launch fixtures exceed 64 KiB"
    );
    assert_eq!(faults.json(), before);

    // One rule whose line fills the bound exactly leaves no room for its counts to grow.
    let probe = Faults::default();
    probe.arm_source("a", Some(""), None).unwrap();
    let base = probe.spec().len();
    let full = "y".repeat(65_536 - base);
    let full_spec = format!("a\t-\t-\t0\t1\t{{\"source\":true,\"message\":\"{full}\"}}\t0\n");
    assert_eq!(full_spec.len(), 65_536);
    assert_eq!(
        Faults::parse(&full_spec).unwrap_err(),
        "answer fetch: launch fixtures exceed 64 KiB"
    );
}

#[test]
fn source_answer_round_trips_exact_numbers_signed_zero_and_bounds_both_encodings() {
    // Correctly rounded decimal parsing and signed zero preservation across reload wire.
    let exact = 3.371967863448407e19_f64.to_bits();
    let tricky = 985.6906946328695_f64.to_bits();
    let neg_zero_bits = (-0.0_f64).to_bits();
    let cases = [
        ("exact_exp", "3.371967863448407e19", exact),
        ("browser_int", "33719678634484070000", exact),
        ("tricky_ulp", "985.6906946328695", tricky),
        ("neg_zero_float", "-0.0", neg_zero_bits),
        ("neg_zero_int", "-0", neg_zero_bits),
    ];
    let take_bits = |faults: &Faults, name: &str| {
        let Some(SourceFault::Answer(v)) = faults.take_source(name, true) else {
            panic!("{name}: missing answer");
        };
        v.as_f64().unwrap().to_bits()
    };
    for (name, lit, want_bits) in cases {
        let line = format!("{name}\t-\t-\t0\t1\t{{\"source\":true,\"answer\":{lit}}}\t0\n");
        let first = Faults::parse(&line).unwrap();
        let spec1 = first.spec();
        let second = Faults::parse(&spec1).unwrap();
        assert_eq!(spec1, second.spec(), "{name}: spec drifted across reload");
        assert_eq!(take_bits(&first, name), want_bits, "{name}: first parse");
        assert_eq!(take_bits(&second, name), want_bits, "{name}: reload parse");
    }
    let neg_zero = Faults::default();
    neg_zero
        .answer_source("z", serde_json::json!(-0.0))
        .unwrap();
    assert!(neg_zero.spec().contains(r#""answer":-0.0}"#));
    assert!(neg_zero.json().contains(r#""answer":-0.0}"#));

    // Mid-drive `answerSource` via the agent wire also rounds correctly and keeps `-0.0`.
    let num_plan = contract::compile(
        "component App\n  resource feed = feedNum() when false as shape number\n  view\n    text `${feed}`\n",
    )
    .unwrap();
    let runner = Runner::boot(
        num_plan,
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    for (_, lit, want_bits) in cases {
        let op =
            format!(r#"{{"op":"prefer","faults":{{"answerSource":"feedNum","value":{lit}}}}}"#);
        let reply = crate::agent::handle(&runner, &op);
        assert!(!reply.contains("error"), "{lit}: {reply}");
        assert_eq!(take_bits(runner.faults(), "feedNum"), want_bits, "{lit}");
    }

    // 2,200 copies of `1e20` serialize to 13 KB on the Rust wire, but expand to 48 KB in JS.
    let over = "answer fetch: launch fixtures exceed 64 KiB";
    let faults = Faults::default();
    let expanded = serde_json::Value::Array(vec![serde_json::json!(1e20); 2200]);
    let raw_spec = format!("feed\t-\t-\t0\t1\t{{\"source\":true,\"answer\":{expanded}}}\t0\n");
    assert!(raw_spec.len() < 20_000, "raw len {}", raw_spec.len());
    let err = crate::time::with_launch_faults(Some(String::new()), || {
        Faults::for_checkpoint(Some(&raw_spec), 30_100).unwrap_err()
    });
    assert_eq!(err, over);
    // 3,200 copies alone exceed 64 KiB once expanded to ECMA-262 decimal integers.
    let over_alone = serde_json::Value::Array(vec![serde_json::json!(1e20); 3200]);
    assert_eq!(faults.answer_source("big", over_alone).unwrap_err(), over);
    // 14,000 copies of `-0.0` fit in JS (~28 KB as `0`) but exceed 64 KiB on the Rust wire (~70 KB as `-0.0`).
    let neg_zeros = serde_json::Value::Array(vec![serde_json::json!(-0.0); 14_000]);
    assert_eq!(faults.answer_source("zeros", neg_zeros).unwrap_err(), over);
}

#[test]
fn fault_dispatch_skips_requests_with_keepalive_refusal() {
    struct Granted;
    impl DataSource for Granted {
        fn query(
            &mut self,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, crate::DataError> {
            Err(crate::DataError::UnknownSource(source.into()))
        }
        fn grants(&self) -> &str {
            "net.fetch https://api.test"
        }
    }
    let mut runner = Runner::boot(
        contract::compile("component App\n  view\n    text \"ok\"\n").unwrap(),
        Granted,
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    runner
        .faults()
        .answer_method(
            "https://api.test/over",
            Some("POST"),
            &serde_json::json!({"status": 200, "headers": {}, "body": "wrong"}),
        )
        .unwrap();
    runner
        .faults()
        .hold_method("https://api.test/hold", Some("POST"))
        .unwrap();
    runner.faults().arm("https://api.test/fail", None).unwrap();
    for url in [
        "https://api.test/over",
        "https://api.test/hold",
        "https://api.test/fail",
    ] {
        let mut req = Request::post_json(url, "").keepalive();
        req.body = vec![b'a'; crate::MAX_KEEPALIVE_BYTES + 1];
        let out = RequestOut {
            completion: None,
            ticket: 1,
            target: "t".into(),
            class: crate::RequestClass::Ordered,
            request: req,
            forced: false,
        };
        assert!(runner.fault_dispatch(&out).is_none(), "{url}");
    }
}
