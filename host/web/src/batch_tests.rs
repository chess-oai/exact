//! Golden tests: each op's JSON as the batch writes it, byte for byte (the
//! texts were taken from the `format!`-built writer these replaced).

use crate::batch::Batch;
use exact_plan::Value;
use exact_runner::{HttpScheduling, Request, RequestOut, SurfaceRequest};

/// The host work these tests hand out (LLP 1047.001 D12).
struct TestWork;
impl exact_runner::HostWork for TestWork {}

fn one(op: impl FnOnce(&mut Batch)) -> String {
    let mut batch = Batch::new();
    op(&mut batch);
    batch.finish(None, false, 0.0, None)
}

/// The app's own request, whose op names no origin (`batch.rs`).
fn request(ticket: u64, mut request: Request, forced: bool) -> RequestOut {
    request.reach.origin = exact_runner::CallOrigin::App;
    RequestOut {
        completion: None,
        class: exact_runner::RequestClass::Ordered,
        ticket,
        target: "feed \"home\"".into(),
        request,
        forced,
    }
}

fn cases() -> Vec<(&'static str, String)> {
    let mut http = Request::get("https://api.example/articles?tag=a b");
    http.method = "POST".into();
    http.headers = vec![
        ("content-type".into(), "application/json".into()),
        ("x".into(), "\"q\"".into()),
    ];
    http.body = b"{\"a\":1}".to_vec();
    http.grants = Some("net.fetch https://api.example".into());
    let mut independent = Request::get("https://api.example/big");
    independent.http = HttpScheduling::Independent {
        max_response_bytes: 1 << 20,
    };
    let mut capture = Request::get("");
    capture.surface = Some(Box::new(SurfaceRequest::Capture {
        name: "sketch".into(),
    }));
    capture.grants = Some("surface.carry sketch".into());
    let mut restore = Request::get("");
    restore.surface = Some(Box::new(SurfaceRequest::Restore {
        name: "sketch".into(),
        bytes: vec![1, 2, 3, 250],
    }));
    let mut mixed = Request::get("https://x.example/");
    mixed.surface = Some(Box::new(SurfaceRequest::Capture { name: "s".into() }));
    let mut storage = Request::storage(b"{\"op\":\"get\",\"key\":\"k\"}".to_vec());
    storage.grants = Some("store.local notes".into());
    let head = exact_runner::Head {
        title: Some("Home \"Conduit\"".into()),
        description: None,
        image: Some("/i.png".into()),
        canonical: None,
        robots: Some("noindex".into()),
        theme_color: None,
        status: Some(404),
        edited: false,
    };
    let bare = exact_runner::Head::default();
    let surface = exact_runner::SurfaceUpdate {
        view: 31,
        name: "chart".into(),
        mode: exact_plan::SurfaceArgsMode::Named,
        names: vec!["points".into(), "label".into()],
        values: vec![
            Value::list(vec![Value::Number(1.5), Value::Number(-2.0)]),
            Value::str("a\"b"),
        ],
        colors: vec![],
        types: vec![None, None],
    };
    vec![
        (
            "router",
            one(|b| {
                b.router(&exact_runner::RouterChange {
                    top: 5,
                    url: "/tag/\"x\"?q=1".into(),
                    external: false,
                    fragment: "moves".into(),
                    scroll: true,
                    activation: 3,
                    removed: vec![],
                    visits: vec![(1, "/".into()), (5, "/tag/\"x\"?q=1".into())],
                    roots: vec![1],
                    tab: "home".into(),
                    chain: vec![
                        destination("/", "home"),
                        destination("/tag/\"x\"?q=1", "home"),
                    ],
                    pattern: String::new(),
                    params: vec![],
                    due: false,
                    traversed: None,
                    delivery: None,
                    previous: None,
                    launched: vec![],
                })
            }),
        ),
        (
            "router-removed",
            one(|b| {
                b.router(&exact_runner::RouterChange {
                    top: 18_446_744_073_709_551_615,
                    url: "/".into(),
                    external: false,
                    fragment: String::new(),
                    scroll: false,
                    activation: 0,
                    removed: vec![1, 22, 333],
                    visits: vec![(18_446_744_073_709_551_615, "/".into())],
                    roots: vec![18_446_744_073_709_551_615],
                    tab: String::new(),
                    chain: vec![destination("/", "")],
                    pattern: String::new(),
                    params: vec![],
                    due: false,
                    traversed: Some(exact_route::Traversed {
                        delivery: 4,
                        top: 18_446_744_073_709_551_615,
                        rebound: vec![(2, 9), (3, 18_446_744_073_709_551_615)],
                    }),
                    delivery: Some(4),
                    previous: Some((22, "/a?q=1#top".into())),
                    launched: vec![],
                })
            }),
        ),
        ("traversal", one(|b| b.traversal_ran(4))),
        ("collections", one(|b| b.collections("[{\"view\":1}]"))),
        ("refuse", one(|b| b.refuse(9, "no \"way\"\n"))),
        ("abort", one(|b| b.abort(7))),
        (
            "grants",
            one(|b| {
                b.grants("# reach\n\n net.fetch https://api.example \nsecret.keep app.token\nsurface.read \"sketch\"\n")
            }),
        ),
        // Crew's set (the port report of 2026-09-24, F1): one bad line, and
        // the page is handed nothing to admit.
        (
            "grants-unparsed",
            one(|b| b.grants("net.fetch https://crew.test\nsecret.keep crewHost")),
        ),
        ("textflow", one(|b| b.textflow("[]"))),
        (
            "create",
            one(|b| {
                b.create(
                    7,
                    "a",
                    false,
                    &[
                        ("href", "/x".into()),
                        ("data-exact-on", "click input".into()),
                    ],
                    "color: red; content: \"\\\"",
                    &["click", "input"],
                )
            }),
        ),
        (
            "create-bare",
            one(|b| b.create(4_294_967_295, "div", false, &[], "", &[])),
        ),
        (
            "create-svg",
            one(|b| b.create(5, "feGaussianBlur", true, &[], "", &[])),
        ),
        ("head", one(|b| b.head(&head))),
        ("head-bare", one(|b| b.head(&bare))),
        (
            "adopt",
            one(|b| {
                b.adopt(true);
                b.adopt(false)
            }),
        ),
        (
            "props",
            one(|b| b.props(3, &[("value", "a\tb".into())], &["checked", "disabled"])),
        ),
        ("props-bare", one(|b| b.props(0, &[], &[]))),
        ("style", one(|b| b.style(12, "width: 1.5px"))),
        (
            "children",
            one(|b| {
                b.children(1, &[]);
                b.children(2, &[5, 6, 4_294_967_295])
            }),
        ),
        (
            "animate",
            one(|b| {
                b.animate(
                    8,
                    "opacity",
                    0.0,
                    16.5,
                    &[[0.0; 4], [0.25, 1.0, 0.0, 0.0], [1e21, -0.0, 0.0, 0.0]],
                    false,
                )
            }),
        ),
        (
            "animate-pairs",
            one(|b| {
                b.animate(
                    9,
                    "translate",
                    12.25,
                    300.0,
                    &[[0.1, 0.2, 0.0, 0.0], [-3.5, 1e-7, 0.0, 0.0]],
                    true,
                )
            }),
        ),
        (
            "animate-stop",
            one(|b| b.animate(10, "scale", 0.0, 0.0, &[], false)),
        ),
        (
            "spring",
            one(|b| {
                b.spring(
                    2500.5,
                    9,
                    "translate",
                    (0.0, 300.0),
                    &[[0.1, 0.2, 0.0, 0.0], [0.0; 4]],
                )
            }),
        ),
        ("retire-motion", one(|b| b.retire_motion(11, "transform"))),
        ("timelines", one(|b| b.timelines())),
        ("surface", one(|b| b.surface(&surface))),
        ("request", one(|b| b.request(&request(41, http, true)))),
        (
            "request-independent",
            one(|b| b.request(&request(42, independent, false))),
        ),
        (
            "request-body-from",
            one(|b| {
                let mut upload =
                    Request::get("https://api.example/blob").body_from("app:/tmp/a.jpg");
                upload.method = "POST".into();
                b.request(&request(48, upload, false))
            }),
        ),
        (
            "request-manual-redirect",
            one(|b| {
                let mut authorize = Request::get("https://api.example/authorize");
                authorize.redirect = exact_runner::Redirect::Manual;
                b.request(&request(49, authorize, false))
            }),
        ),
        (
            "request-long-poll",
            one(|b| {
                let exact_runner::Answer::Later(poll) = exact_runner::Answer::stream(
                    Request::get("https://api.example/changes?since=0")
                        .independent_http(4096)
                        .long_poll("since", "meta.seq"),
                ) else {
                    unreachable!()
                };
                b.request(&request(50, poll, false))
            }),
        ),
        (
            "request-continue",
            one(|b| {
                b.request(&request(
                    43,
                    Request::continuation::<TestWork>(9_007_199_254_740_993),
                    false,
                ))
            }),
        ),
        (
            "request-storage",
            one(|b| b.request(&request(44, storage, false))),
        ),
        (
            "request-capture",
            one(|b| b.request(&request(45, capture, false))),
        ),
        (
            "request-restore",
            one(|b| b.request(&request(46, restore, false))),
        ),
        (
            "request-mixed",
            one(|b| b.request(&request(47, mixed, false))),
        ),
        ("destroy", one(|b| b.destroy(13))),
        (
            "hold",
            one(|b| {
                b.hold(&[
                    (7, Some(3), Some(2)),
                    (9, None, Some(2)),
                    (10, Some(2), None),
                ])
            }),
        ),
        (
            "at",
            one(|b| {
                b.at(16.5);
                b.at(0.1 + 0.2);
                b.at(-0.0)
            }),
        ),
        (
            "roots",
            one(|b| {
                b.roots(&[]);
                b.roots(&[1, 2, 30])
            }),
        ),
        (
            "command",
            one(|b| {
                b.command(
                    "copy",
                    &[
                        Value::Number(1.5),
                        Value::Number(f64::NAN),
                        Value::Bool(true),
                        Value::str("t"),
                        Value::Option(None),
                        Value::list(vec![Value::Number(3.0), Value::Unit]),
                    ],
                    Some(7),
                )
            }),
        ),
        ("finish-timers", {
            let mut b = Batch::new();
            b.destroy(1);
            b.accept_collection();
            b.finish(Some(16.0), false, 1234.5, Some("refused: \"x\""))
        }),
        ("finish-empty", Batch::new().finish(None, false, 0.0, None)),
        (
            "finish-fraction",
            Batch::new().finish(Some(0.1), false, 1e-7, None),
        ),
    ]
}

const GOLDEN: &[(&str, &str)] = &[
    (
        "router",
        r#"{"ops":[{"op":"router","top":5,"url":"/tag/\"x\"?q=1#moves","fragment":"moves","scroll":true,"activation":3,"removed":[],"visits":[[1,"/"],[5,"/tag/\"x\"?q=1"]],"roots":[1],"tab":"home","chain":[["/","home"],["/tag/\"x\"?q=1","home"]]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "router-removed",
        r#"{"ops":[{"op":"router","top":18446744073709551615,"url":"/","fragment":"","scroll":false,"activation":0,"removed":[1,22,333],"visits":[[18446744073709551615,"/"]],"previous":[22,"/a?q=1#top"],"roots":[18446744073709551615],"tab":"","chain":[["/",""]],"traversed":{"delivery":4,"top":18446744073709551615,"rebound":[[2,9],[3,18446744073709551615]]},"delivery":4}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "traversal",
        r#"{"ops":[{"op":"traversal","delivery":4}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "collections",
        r#"{"ops":[{"op":"collections","items":[{"view":1}]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "refuse",
        r#"{"ops":[{"op":"refuse","ticket":9,"message":"no \"way\"\n"}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "abort",
        r#"{"ops":[{"op":"abort","ticket":7}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "grants",
        r##"{"ops":[{"op":"grants","lines":["net.fetch https://api.example","secret.keep app.token","surface.read \"sketch\""],"set":{"version":1,"entries":[[1,"# reach",null,null],[3,"net.fetch https://api.example",["fetch","https","api.example",443],null],[4,"secret.keep app.token",["secret-keep","app.token"],null],[5,"surface.read \"sketch\"",null,null]],"error":null,"seal":"3893be14039d3936"}}],"timers":false,"clock":0,"error":null}"##,
    ),
    (
        "grants-unparsed",
        r#"{"ops":[{"op":"grants","lines":[],"error":"the app's grants did not parse: line 2: `crewHost` is not a secret name ([a-z0-9._-]{1,64})","set":{"version":1,"entries":[[1,"net.fetch https://crew.test",["fetch","https","crew.test",443],null],[2,"secret.keep crewHost",null,"`crewHost` is not a secret name ([a-z0-9._-]{1,64})"]],"error":"the app's grants did not parse: line 2: `crewHost` is not a secret name ([a-z0-9._-]{1,64})","seal":"b5982a07c9ad54f7"}}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "textflow",
        r#"{"ops":[{"op":"textflow","contexts":[]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "create",
        r#"{"ops":[{"op":"create","id":7,"tag":"a","props":{"href":"/x","data-exact-on":"click input"},"css":"color: red; content: \"\\\"","handlers":["click","input"]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "create-bare",
        r#"{"ops":[{"op":"create","id":4294967295,"tag":"div","props":{},"css":"","handlers":[]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "create-svg",
        r#"{"ops":[{"op":"create","id":5,"tag":"feGaussianBlur","ns":"http://www.w3.org/2000/svg","props":{},"css":"","handlers":[]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "head",
        r#"{"ops":[{"op":"head","title":"Home \"Conduit\"","description":null,"image":"/i.png","canonical":null,"robots":"noindex","themeColor":null,"status":404}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "head-bare",
        r#"{"ops":[{"op":"head","title":null,"description":null,"image":null,"canonical":null,"robots":null,"themeColor":null,"status":null}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "adopt",
        r#"{"ops":[{"op":"adopt","adopted":true},{"op":"adopt","adopted":false}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "props",
        r#"{"ops":[{"op":"props","id":3,"set":{"value":"a\tb"},"clear":["checked","disabled"]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "props-bare",
        r#"{"ops":[{"op":"props","id":0,"set":{},"clear":[]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "style",
        r#"{"ops":[{"op":"style","id":12,"css":"width: 1.5px"}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "children",
        r#"{"ops":[{"op":"children","id":1,"ids":[]},{"op":"children","id":2,"ids":[5,6,4294967295]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "animate",
        r#"{"ops":[{"op":"animate","id":8,"property":"opacity","delay":0,"duration":16.5,"values":[0,0.25,1000000000000000000000]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "animate-pairs",
        r#"{"ops":[{"op":"animate","id":9,"property":"translate","delay":12.25,"duration":300,"values":[[0.1,0.2],[-3.5,0.0000001]]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "animate-stop",
        r#"{"ops":[{"op":"animate","id":10,"property":"scale","delay":0,"duration":0,"values":[]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "spring",
        r#"{"ops":[{"op":"animate","id":9,"property":"translate","at":2500.5,"delay":0,"duration":300,"values":[[0.1,0.2],[0,0]]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "retire-motion",
        r#"{"ops":[{"op":"retire-motion","id":11,"property":"transform"}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "timelines",
        r#"{"ops":[{"op":"timelines"}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "surface",
        r#"{"ops":[{"op":"surface","id":31,"name":"chart","values":{"points":[1.5,-2],"label":"a\"b"}}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "request",
        r#"{"ops":[{"op":"request","ticket":41,"target":"feed \"home\"","scope":"net.fetch https://api.example","method":"POST","url":"https://api.example/articles?tag=a b","headers":[["content-type","application/json"],["x","\"q\""]],"body":"eyJhIjoxfQ==","cache":"reload"}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "request-independent",
        r#"{"ops":[{"op":"request","ticket":42,"target":"feed \"home\"","scope":null,"nativeHttp":"independent","maxResponseBytes":1048576,"method":"GET","url":"https://api.example/big","headers":[],"body":""}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "request-body-from",
        r#"{"ops":[{"op":"request","ticket":48,"target":"feed \"home\"","scope":null,"method":"POST","url":"https://api.example/blob","headers":[],"bodyFrom":"app:/tmp/a.jpg","body":""}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "request-manual-redirect",
        r#"{"ops":[{"op":"request","ticket":49,"target":"feed \"home\"","scope":null,"method":"GET","url":"https://api.example/authorize","headers":[],"redirect":"manual","body":""}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "request-long-poll",
        r#"{"ops":[{"op":"request","ticket":50,"target":"feed \"home\"","scope":null,"nativeHttp":"independent","maxResponseBytes":4096,"method":"GET","url":"https://api.example/changes?since=0","headers":[],"body":"","stream":true,"longPoll":{"cursor":"since","from":"meta.seq","sameCursorEvent":false}}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "request-continue",
        r#"{"ops":[{"op":"continue","ticket":43,"token":9007199254740993}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "request-storage",
        r#"{"ops":[{"op":"storage","ticket":44,"payload":"{\"op\":\"get\",\"key\":\"k\"}","scope":"store.local notes"}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "request-capture",
        r#"{"ops":[{"op":"surfaceWork","ticket":45,"mode":"capture","name":"sketch","scope":"surface.carry sketch"}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "request-restore",
        r#"{"ops":[{"op":"surfaceWork","ticket":46,"mode":"restore","name":"sketch","scope":null,"body":"AQID+g=="}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "request-mixed",
        r#"{"ops":[{"op":"surfaceWork","ticket":47,"mode":"capture","name":"s","scope":null,"refusal":"surface request combines multiple host-work kinds"}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "destroy",
        r#"{"ops":[{"op":"destroy","id":13}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "hold",
        r#"{"ops":[{"op":"hold","movers":[[7,3,2],[9,null,2],[10,2,null]]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "at",
        r#"{"ops":[{"op":"at","ms":16.5},{"op":"at","ms":0.30000000000000004},{"op":"at","ms":-0}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "roots",
        r#"{"ops":[{"op":"roots","ids":[]},{"op":"roots","ids":[1,2,30]}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "command",
        r#"{"ops":[{"op":"command","name":"copy","args":[1.5,null,true,"t",null,[3,null]],"source":7}],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "finish-timers",
        r#"{"ops":[{"op":"destroy","id":1}],"timer_due_ms":16,"accepted":true,"timers":true,"clock":1234.5,"error":"refused: \"x\""}"#,
    ),
    (
        "finish-empty",
        r#"{"ops":[],"timers":false,"clock":0,"error":null}"#,
    ),
    (
        "finish-fraction",
        r#"{"ops":[],"timer_due_ms":0.1,"timers":true,"clock":0.0000001,"error":null}"#,
    ),
];

#[test]
fn every_op_writes_the_json_it_always_wrote() {
    let cases = cases();
    assert_eq!(cases.len(), GOLDEN.len());
    for ((name, text), (golden_name, golden)) in cases.iter().zip(GOLDEN) {
        assert_eq!(name, golden_name);
        assert_eq!(text, golden, "{name}");
    }
}

/// LLP 1016.000 D8 on the web page: a long poll attached to work that is no
/// HTTP request is refused in the batch, before `emit_request` dispatches any
/// continuation, auth or storage work (host.rs `emit_request`, first line).
#[test]
fn a_long_poll_on_other_work_is_refused_before_dispatch() {
    for request in [
        Request::continuation::<TestWork>(7).long_poll("since", "seq"),
        Request::storage(b"{}".to_vec()).long_poll("since", "seq"),
        Request::native(b"x".to_vec()).long_poll("since", "seq"),
    ] {
        let why = crate::batch::request_refusal(&request);
        assert!(
            why.is_some_and(|w| w.starts_with("exactLongPoll")),
            "{why:?}"
        );
    }
}

/// LLP 1016.000 D11 on the web wasm host: valid stream idle timeouts serialize
/// `idleTimeoutMs` beside `timeoutMs`; invalid terms are refused by `timeout_refusal`.
#[test]
fn an_idle_timeout_crosses_and_refuses_bad_terms_on_the_wasm_host() {
    let stream = |r: Request| match exact_runner::Answer::stream(r) {
        exact_runner::Answer::Later(r) => r,
        _ => unreachable!(),
    };
    for (url, ms) in [
        ("https://example.test/events", 250u32),
        ("wss://example.test/feed", 60_000),
    ] {
        let req = stream(Request::get(url).idle_timeout(ms));
        assert_eq!(crate::batch::request_refusal(&req), None);
        let text = one(|b| b.request(&request(1, req, false)));
        assert!(
            text.contains(&format!(r#","idleTimeoutMs":{ms},"#))
                && text.contains(r#","stream":true"#),
            "{text}"
        );
    }
    for bad in [
        Request::get("https://example.test/plain").idle_timeout(250),
        stream(Request::get("https://example.test/events").idle_timeout(0)),
        stream(
            Request::get("https://example.test/events")
                .idle_timeout(exact_runner::MAX_TIMEOUT_MS + 1),
        ),
        stream(
            Request::get("https://example.test/poll")
                .long_poll("c", "s")
                .idle_timeout(250),
        ),
        stream(Request::get("ftp://example.test/x").idle_timeout(250)),
    ] {
        let why = bad.timeout_refusal().unwrap();
        assert_eq!(crate::batch::request_refusal(&bad), Some(why));
        let text = one(|b| b.request(&request(2, bad, false)));
        assert!(
            text.contains(r#""op":"refuse""#) && text.contains(why),
            "{text}"
        );
    }
    // A Rust source's two-way socket (LLP 1016.003) is still refused, not opened to only listen.
    assert_eq!(
        crate::batch::request_refusal(&Request::socket("wss://example.test/feed")),
        Some("Request::socket is unavailable on the web's wasm host")
    );
}

#[test]
fn keepalive_crosses_and_refuses_invalid_terms_on_the_wasm_host() {
    let stream = |r: Request| match exact_runner::Answer::stream(r) {
        exact_runner::Answer::Later(r) => r,
        _ => unreachable!(),
    };
    let mut exact_64k = Request::post_json("https://example.test/beacon", "");
    exact_64k.body = vec![b'a'; exact_runner::MAX_KEEPALIVE_BYTES];
    let ok = exact_64k.keepalive().timeout(5_000);
    assert_eq!(crate::batch::request_refusal(&ok), None);
    let text = one(|b| b.request(&request(1, ok, false)));
    assert!(
        text.contains(r#","timeoutMs":5000,"#) && text.contains(r#","keepalive":true,"#),
        "{text}"
    );
    let mut over_64k = Request::post_json("https://example.test/beacon", "");
    over_64k.body = vec![b'a'; exact_runner::MAX_KEEPALIVE_BYTES + 1];
    for bad in [
        over_64k.keepalive(),
        stream(Request::get("https://example.test/events")).keepalive(),
        Request::post_json("https://example.test/b", "")
            .body_from("app:/a")
            .keepalive(),
        Request::get("https://example.test/b")
            .body_to("app:/a")
            .keepalive(),
        Request::storage(b"{}".to_vec()).keepalive(),
        Request::get("ftp://example.test/x").keepalive(),
    ] {
        let why = bad.keepalive_refusal().unwrap();
        assert_eq!(crate::batch::request_refusal(&bad), Some(why));
        let text = one(|b| b.request(&request(2, bad, false)));
        assert!(
            text.contains(r#""op":"refuse""#) && text.contains(why),
            "{text}"
        );
    }
}

/// LLP 1016.000 D10 on the web page: an upload's op says so (the page sends
/// it with XMLHttpRequest, http-body.js `upload`), and the batch refuses, in
/// the words of the native hosts, an upload they refuse.
#[test]
fn an_upload_is_marked_and_refused_where_the_native_hosts_refuse_it() {
    let mut upload = Request::get("https://api.example/upload")
        .independent_http(4096)
        .upload_progress();
    upload.method = "POST".into();
    upload.body = vec![7; 3];
    let exact_runner::Answer::Later(upload) = exact_runner::Answer::stream(upload) else {
        unreachable!()
    };
    let text = one(|b| b.request(&request(1, upload.clone(), false)));
    assert!(text.contains(r#","stream":true,"upload":true"#), "{text}");
    let mut get = upload.clone();
    get.method = "GET".into();
    let mut manual = upload.clone();
    manual.redirect = exact_runner::Redirect::Manual;
    let mut socket = upload.clone();
    socket.url = "wss://api.example/upload".into();
    let mut native = upload.clone();
    native.url = "exact-native:".into();
    let mut plain = upload.clone();
    plain.stream = false;
    for (refused, why) in [
        (
            get,
            "exactUploadProgress: a GET or HEAD request sends no body",
        ),
        (
            manual,
            "exactUploadProgress: an upload follows its redirects",
        ),
        (socket, "exactUploadProgress: a WebSocket sends no body"),
        (
            native,
            "exactUploadProgress: an upload is an http: or https: request",
        ),
        (
            plain,
            "exactUploadProgress reports an upload's progress to its stream: give exactStream too",
        ),
    ] {
        assert_eq!(crate::batch::request_refusal(&refused), Some(why));
        let text = one(|b| b.request(&request(2, refused, false)));
        assert!(
            text.contains(r#""op":"refuse""#) && !text.contains("\"upload\""),
            "{text}"
        );
    }
}

#[test]
fn request_cache_mode_reaches_the_browser_and_forced_asks_reload() {
    for word in [
        "unspecified",
        "default",
        "no-store",
        "reload",
        "no-cache",
        "force-cache",
        "only-if-cached",
    ] {
        for forced in [false, true] {
            let mode =
                exact_runner::CacheMode::parse((word != "unspecified").then_some(word)).unwrap();
            let batch = one(|b| {
                b.request(&request(
                    1,
                    Request::get("https://example.test").cache(mode),
                    forced,
                ))
            });
            let batch: serde_json::Value = serde_json::from_str(&batch).unwrap();
            if word == "unspecified" && !forced {
                assert!(batch["ops"][0].get("cache").is_none());
                continue;
            }
            assert_eq!(
                batch["ops"][0]["cache"],
                if forced && mode != exact_runner::CacheMode::NoStore {
                    "reload"
                } else {
                    word
                }
            );
        }
    }
}

#[test]
fn streams_polls_and_uploads_keep_unsaid_and_explicit_default_distinct() {
    for kind in ["stream", "poll", "upload"] {
        for mode in [
            exact_runner::CacheMode::Unspecified,
            exact_runner::CacheMode::Default,
        ] {
            let mut req = Request::get("https://api.example/feed")
                .independent_http(4096)
                .cache(mode);
            req.stream = true;
            if kind == "poll" {
                req = req.long_poll("cursor", "seq");
            }
            if kind == "upload" {
                req.method = "POST".into();
                req.upload_progress = true;
            }
            let batch: serde_json::Value =
                serde_json::from_str(&one(|b| b.request(&request(1, req, false)))).unwrap();
            assert_eq!(
                batch["ops"][0].get("cache"),
                (mode == exact_runner::CacheMode::Default).then_some(&serde_json::json!("default")),
                "{kind}"
            );
        }
    }
}

#[test]
fn prefetch_is_ignored_for_web_reads_and_refused_for_sends_and_other_work() {
    let mut read = request(1, Request::get("https://example.test").prefetch(), false);
    read.class = exact_runner::RequestClass::Read;
    let batch: serde_json::Value = serde_json::from_str(&one(|b| b.request(&read))).unwrap();
    assert_eq!(batch["ops"][0]["op"], "request");
    assert!(batch["ops"][0].get("prefetch").is_none());
    for invalid in [
        request(2, Request::get("https://example.test").prefetch(), false),
        request(3, Request::continuation::<TestWork>(7).prefetch(), false),
        request(
            4,
            Request::get("https://example.test")
                .body_to("app:/data/a")
                .prefetch(),
            false,
        ),
    ] {
        let batch: serde_json::Value = serde_json::from_str(&one(|b| b.request(&invalid))).unwrap();
        assert_eq!(batch["ops"][0]["op"], "refuse");
        assert_eq!(
            batch["ops"][0]["message"],
            "exactPrefetch requires a plain HTTP read"
        );
    }
}

#[test]
fn stream_open_is_marked_and_refused_where_the_native_hosts_refuse_it() {
    let open_req = Request::get("https://api.example/events")
        .independent_http(4096)
        .stream_open();
    let exact_runner::Answer::Later(open_req) = exact_runner::Answer::stream(open_req) else {
        unreachable!()
    };
    let text = one(|b| b.request(&request(1, open_req.clone(), false)));
    assert!(
        text.contains(r#","stream":true"#) && text.contains(r#","streamOpen":true"#),
        "{text}"
    );

    let mut plain = open_req.clone();
    plain.stream = false;
    let mut socket = open_req.clone();
    socket.url = "wss://api.example/events".into();
    let mut poll = open_req.clone().long_poll("since", "seq");
    let mut upload = open_req.clone().upload_progress();
    upload.method = "POST".into();
    upload.body = vec![1];
    poll.stream = true;
    for (refused, why) in [
        (
            plain,
            "exactStreamOpen reports an HTTP stream's response head on open: give exactStream too",
        ),
        (
            socket,
            "exactStreamOpen: only an HTTP event or byte stream takes exactStreamOpen",
        ),
        (
            poll,
            "exactStreamOpen: only an HTTP event or byte stream takes exactStreamOpen",
        ),
        (
            upload,
            "exactStreamOpen: only an HTTP event or byte stream takes exactStreamOpen",
        ),
    ] {
        assert_eq!(crate::batch::request_refusal(&refused), Some(why));
        let text = one(|b| b.request(&request(2, refused, false)));
        assert!(
            text.contains(r#""op":"refuse""#) && !text.contains("\"streamOpen\""),
            "{text}"
        );
    }
}

#[test]
fn router_launched_entries_serialize_preserving_holes_tabs_and_fragments() {
    let text = one(|b| {
        b.router(&exact_runner::RouterChange {
            top: 3,
            url: "/b".into(),
            external: false,
            fragment: String::new(),
            scroll: false,
            activation: 0,
            removed: vec![],
            visits: vec![
                (0, "/".into()),
                (1, "/a".into()),
                (2, "/more".into()),
                (3, "/b".into()),
            ],
            roots: vec![0, 2],
            tab: "home".into(),
            chain: vec![destination("/", "home"), destination("/b", "home")],
            pattern: String::new(),
            params: vec![],
            due: false,
            traversed: None,
            delivery: None,
            previous: None,
            launched: vec![
                Some(exact_runner::LaunchedEntry {
                    id: 0,
                    url: "/".into(),
                    tab: "home".into(),
                    beneath: vec![],
                    under: vec![],
                }),
                None,
                Some(exact_runner::LaunchedEntry {
                    id: 1,
                    url: "/a".into(),
                    tab: "home".into(),
                    beneath: vec![0],
                    under: vec!["/".into()],
                }),
                Some(exact_runner::LaunchedEntry {
                    id: 1,
                    url: "/a#notes".into(),
                    tab: "home".into(),
                    beneath: vec![0],
                    under: vec!["/".into()],
                }),
                Some(exact_runner::LaunchedEntry {
                    id: 2,
                    url: "/more".into(),
                    tab: "more".into(),
                    beneath: vec![],
                    under: vec![],
                }),
            ],
        })
    });
    let batch: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        batch["ops"][0]["launched"],
        serde_json::json!([
            { "id": 0, "url": "/", "tab": "home", "beneath": [], "under": [] },
            null,
            { "id": 1, "url": "/a", "tab": "home", "beneath": [0], "under": ["/"] },
            { "id": 1, "url": "/a#notes", "tab": "home", "beneath": [0], "under": ["/"] },
            { "id": 2, "url": "/more", "tab": "more", "beneath": [], "under": [] }
        ])
    );
}

fn destination(url: &str, tab: &str) -> exact_route::Destination {
    exact_route::Destination {
        name: String::new(),
        url: url.into(),
        tab: tab.into(),
        params: Default::default(),
    }
}
