//! A page laid out for its reader's viewport (LLP 1048.006): the client
//! hints, else the class the user agent names; a kept page kept per class.

use super::serve::{dist, header, BOUND};
use exact_plan::Value;
use exact_render::{Serve, Server};
use exact_runner::{Answer, DataError, DataSource, Store};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const SRC: &str = r#"
routes nav
  tab home "/" render=cached
    plain "/plain" render=cached
  notfound render=build

shape Viewport
  width: number

component Page
  resource viewport = exactViewport() as shape Viewport
  derive narrow = viewport.width <= 700
  view
    column flex-direction=(narrow ? "column" : "row")
      if narrow
        text "narrow" testId="narrow"
      if not narrow
        text "wide" testId="wide"
"#;

struct Nothing;

impl DataSource for Nothing {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, _: &[Value]) -> Result<Answer, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

/// Status, headers (names lowercased) and body of a GET with `headers`.
fn get(addr: SocketAddr, target: &str, headers: &str) -> (u16, Vec<(String, String)>, String) {
    let mut stream = TcpStream::connect_timeout(&addr, BOUND).unwrap();
    stream.set_read_timeout(Some(BOUND)).unwrap();
    write!(
        stream,
        "GET {target} HTTP/1.1\r\n{headers}Connection: close\r\n\r\n"
    )
    .unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let mut lines = head.lines();
    let status = lines.next().unwrap()[9..12].parse().unwrap();
    let headers = lines
        .filter_map(|l| l.split_once(": "))
        .map(|(n, v)| (n.to_ascii_lowercase(), v.to_string()))
        .collect();
    (status, headers, body.to_string())
}

#[test]
fn a_page_is_rendered_for_its_reader_s_viewport_and_kept_per_class() {
    super::warm_transport();
    let dist = dist("viewport");
    let serve = Serve {
        dist: dist.to_path_buf(),
        port: 0,
        name: "Page".into(),
        origin: None,
        deadline: Duration::from_secs(5),
        renders: 2,
        queue: 8,
        viewport: Default::default(),
        lifetime: Duration::from_secs(120),
        generations: None,
    };
    let plan = contract::compile(SRC).unwrap();
    let server = Server::bind(serve, plan, "").unwrap();
    let addr = server.addr();
    std::thread::spawn(move || server.run(|| Nothing));

    // A client that says nothing: the page viewport (390 wide), narrow.
    let (status, headers, body) = get(addr, "/", "");
    assert_eq!(status, 200);
    assert!(body.contains(">narrow<"), "{body}");
    // The page asks for the width and says what it varies by; its CSP stays.
    assert_eq!(header(&headers, "accept-ch"), Some("Sec-CH-Viewport-Width"));
    let vary: Vec<_> = headers
        .iter()
        .filter(|(n, _)| n == "vary")
        .map(|(_, v)| v.as_str())
        .collect();
    assert!(
        vary.contains(&"Sec-CH-Viewport-Width, Viewport-Width, Sec-CH-UA-Mobile, User-Agent"),
        "{vary:?}"
    );
    assert!(header(&headers, "content-security-policy").is_some());

    // A width hint: laid out for it.
    let (_, _, body) = get(addr, "/plain", "Sec-CH-Viewport-Width: 1440\r\n");
    assert!(body.contains(">wide<"), "{body}");
    // Another width of the same class is the kept page, a third class is not.
    let (_, headers, again) = get(addr, "/plain", "Sec-CH-Viewport-Width: 1024\r\n");
    assert!(header(&headers, "age").is_some(), "{headers:?}");
    assert_eq!(again, body);
    let (_, headers, narrow) = get(addr, "/plain", "Sec-CH-Viewport-Width: 600\r\n");
    assert!(header(&headers, "age").is_none(), "{headers:?}");
    assert!(narrow.contains(">narrow<"), "{narrow}");
    // Legacy Viewport-Width chooses the same classes and is named in Vary.
    let (_, headers, legacy_wide) = get(addr, "/plain", "Viewport-Width: 1440\r\n");
    assert!(legacy_wide.contains(">wide<"), "{legacy_wide}");
    assert!(header(&headers, "age").is_some(), "{headers:?}");
    let (_, headers, legacy_narrow) = get(addr, "/plain", "Viewport-Width: 600\r\n");
    assert!(legacy_narrow.contains(">narrow<"), "{legacy_narrow}");
    assert!(header(&headers, "age").is_some(), "{headers:?}");
    // A desktop browser without the width hint: its class, wide — the kept
    // page of that class.
    let (_, headers, desktop) = get(addr, "/plain", "Sec-CH-UA-Mobile: ?0\r\n");
    assert!(desktop.contains(">wide<"), "{desktop}");
    assert!(header(&headers, "age").is_some(), "{headers:?}");
    let safari = "User-Agent: Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Version/18.0 Safari/605.1.15\r\n";
    let (_, _, body) = get(addr, "/", safari);
    assert!(body.contains(">wide<"), "{body}");
    // A 304 sends every `Vary` its 200 sends (RFC 9110 §15.4.5): a cache that
    // updates its copy from the 304 keeps the page keyed by the viewport.
    let tag = header(&headers, "etag")
        .expect("the kept page's tag")
        .to_string();
    let (status, headers, _) = get(
        addr,
        "/plain",
        &format!("Sec-CH-UA-Mobile: ?0\r\nIf-None-Match: {tag}\r\n"),
    );
    assert_eq!(status, 304, "{headers:?}");
    let vary: Vec<_> = headers
        .iter()
        .filter(|(n, _)| n == "vary")
        .map(|(_, v)| v.as_str())
        .collect();
    assert!(
        vary.contains(&"Sec-CH-Viewport-Width, Viewport-Width, Sec-CH-UA-Mobile, User-Agent"),
        "{vary:?}"
    );
}

/// A phone's primary input is a coarse pointer that cannot hover (Media Queries 4 §7), as its runtime reads it: a page
/// that reads the pointer is drawn for the request's device class, kept per class, and varies by what names the class.
#[test]
fn a_phone_s_page_is_drawn_for_touch() {
    super::warm_transport();
    let plan = contract::compile(
        r#"
routes nav
  home "/" render=cached

shape Viewport
  pointer: string

component App
  resource viewport = exactViewport() as shape Viewport
  derive touch = viewport.pointer == "coarse"
  view
    text (touch ? "touch" : "mouse")
"#,
    )
    .unwrap();
    let dist = dist("pointer");
    let server = Server::bind(
        Serve {
            dist: dist.to_path_buf(),
            port: 0,
            name: "Page".into(),
            origin: None,
            deadline: Duration::from_secs(5),
            renders: 1,
            queue: 4,
            viewport: Default::default(),
            lifetime: Duration::from_secs(120),
            generations: None,
        },
        plan,
        "",
    )
    .unwrap();
    let addr = server.addr();
    let stop = server.stopper();
    let thread = std::thread::spawn(move || server.run(|| Nothing));
    let iphone = "User-Agent: Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148\r\n";
    // (the text drawn, whether the page was a kept one)
    let page = |headers: &str| {
        let (status, headers, body) = get(addr, "/", headers);
        assert_eq!(status, 200);
        assert_eq!(header(&headers, "accept-ch"), None, "{headers:?}");
        assert!(
            headers
                .iter()
                .any(|(n, v)| n == "vary" && v == "Sec-CH-UA-Mobile, User-Agent"),
            "{headers:?}"
        );
        let drawn = ["touch", "mouse"]
            .into_iter()
            .find(|text| body.contains(&format!(">{text}<")));
        (drawn, header(&headers, "age").is_some())
    };
    assert_eq!(page(iphone), (Some("touch"), false));
    assert_eq!(page("Sec-CH-UA-Mobile: ?1\r\n"), (Some("touch"), true));
    assert_eq!(page("Sec-CH-UA-Mobile: ?0\r\n"), (Some("mouse"), false));
    // A client that names no device is drawn as the page viewport says
    assert_eq!(page(""), (Some("mouse"), true));
    stop.stop();
    thread.join().unwrap().unwrap();
}

#[test]
fn a_page_that_reads_no_viewport_asks_for_no_hints() {
    let (status, headers, _) = super::serve::get(super::serve::start("nohints", 1, 4, 5).addr, "/");
    assert_eq!(status, 200);
    assert_eq!(header(&headers, "accept-ch"), None);
    assert!(headers
        .iter()
        .all(|(n, v)| n != "vary" || !v.contains("Sec-CH")));
}

#[test]
fn js_server_with_authored_media_omits_viewport_vary_writes_media_marks_and_hashes_assets() {
    super::warm_transport();
    let src = r#"routes nav
  home "/" render=request

style Shell
  display="flex"
  flex-direction="column"
  @media (width >= 900px)
    flex-direction="row"

component App
  view
    main class=Shell
      image "assets/hero.png" alt="Hero"
      text "One"
"#;
    let plan = contract::compile(src).unwrap();
    let media_node = plan.media[0].node.0;
    let js_shell = "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<title>Shell</title>\n\
        <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
        <style>#exact-root#exact-root{.c1{display:flex;flex-direction:column;}}\
        @media (min-width:900px){#exact-root#exact-root [data-exact-media=\"1\"]{flex-direction:row;}}</style>\n\
        <div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n";

    let js_dist = dist("js-media-assets");
    std::fs::create_dir_all(js_dist.join(".gen")).unwrap();
    std::fs::write(js_dist.join("shell.html"), js_shell).unwrap();
    std::fs::write(
        js_dist.join(".gen/nodes.json"),
        serde_json::json!({
            "plan": exact_web::document::plan_digest(&plan), "sites": false,
            "media": { media_node.to_string(): 1 }, "nodes": {},
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        js_dist.join("routes.json"),
        r#"{"routes":[],"files":{},"mediaAssets":{"assets/hero.png":"abcd1234"}}"#,
    )
    .unwrap();
    std::fs::write(js_dist.join(".gen/page-style.json"), "[]").unwrap();
    let js_server = Server::bind(
        Serve {
            dist: js_dist.to_path_buf(),
            port: 0,
            name: "Shell".into(),
            origin: None,
            deadline: Duration::from_secs(5),
            renders: 1,
            queue: 4,
            viewport: Default::default(),
            lifetime: Duration::from_secs(60),
            generations: None,
        },
        plan.clone(),
        "",
    )
    .unwrap();
    let js_addr = js_server.addr();
    let js_stop = js_server.stopper();
    let js_thread = std::thread::spawn(move || js_server.run(|| Nothing));

    let (status, headers, body) = get(js_addr, "/", "Sec-Fetch-Dest: document\r\n");
    assert_eq!(status, 200);
    assert_eq!(header(&headers, "accept-ch"), None, "{headers:?}");
    assert!(
        headers
            .iter()
            .all(|(n, v)| n != "vary" || (!v.contains("User-Agent") && !v.contains("Sec-CH"))),
        "{headers:?}"
    );
    assert!(body.contains("data-exact-media=\"1\""), "{body}");
    assert!(
        body.contains("<link rel=\"preload\" as=\"image\" href=\"assets/hero-abcd1234.png\""),
        "{body}"
    );
    assert!(body.contains("src=\"assets/hero-abcd1234.png\""), "{body}");
    js_stop.stop();
    js_thread.join().unwrap().unwrap();

    // Wasm shell on the same plan still varies by viewport and keeps unhashed asset names.
    let wasm_dist = dist("wasm-media-assets");
    let wasm_server = Server::bind(
        Serve {
            dist: wasm_dist.to_path_buf(),
            port: 0,
            name: "Shell".into(),
            origin: None,
            deadline: Duration::from_secs(5),
            renders: 1,
            queue: 4,
            viewport: Default::default(),
            lifetime: Duration::from_secs(60),
            generations: None,
        },
        plan,
        "",
    )
    .unwrap();
    let wasm_addr = wasm_server.addr();
    let wasm_stop = wasm_server.stopper();
    let wasm_thread = std::thread::spawn(move || wasm_server.run(|| Nothing));

    let (status, headers, body) = get(wasm_addr, "/", "");
    assert_eq!(status, 200);
    assert_eq!(header(&headers, "accept-ch"), Some("Sec-CH-Viewport-Width"));
    assert!(
        headers
            .iter()
            .any(|(n, v)| n == "vary" && v.contains("User-Agent")),
        "{headers:?}"
    );
    assert!(!body.contains("data-exact-media"), "{body}");
    assert!(body.contains("src=\"assets/hero.png\""), "{body}");
    wasm_stop.stop();
    wasm_thread.join().unwrap().unwrap();
}
