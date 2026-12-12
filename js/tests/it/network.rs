//! Resource request sets over the native executor and held HTTP replies (LLP 1162 D1, D2).
#![cfg(all(exact_js_engine, unix))]

use exact_js::Module;
use exact_kernel::Kernel;
use exact_plan::Value;
mod body_pull;
mod executor;
use exact_runner::{DataSource, Dispatch, Runner};
use executor::Executor;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const HBC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/network.hbc"));
const MODULE_GRANTS: &str =
    "net.fetch http:\nfs.read app:/data\nfs.write app:/data\nsecret.keep token\nsecret.keep seen\nsecret.keep diary_cache\nsecret.keep plan_cache\n";
const LIMIT: Duration = Duration::from_secs(30);
const SHAPE: &str = "shape Result\n  text: string\n  order: string\n";

#[test]
fn relative_fetch_names_the_missing_native_origin() {
    use exact_runner::{DataSource, Store};
    let mut module = Module::loaded(HBC.to_vec(), "test.network", MODULE_GRANTS).unwrap();
    let plan = contract::compile(&format!(
        "{SHAPE}component App\n  resource row = one(\"\", \"data.json\", \"GET\") as shape Result\n  view\n    text row.text\n"
    )).unwrap();
    module.bind(&plan);
    let error = module
        .answer(
            &mut Store::default(),
            "one",
            &[Value::str(""), Value::str("data.json"), Value::str("GET")],
        )
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("no document origin on this host: write an absolute URL"),
        "{error}"
    );
}

#[derive(Default)]
struct Counts {
    arrived: usize,
    active: usize,
    peak: usize,
    released: Vec<String>,
    first_release: Option<usize>,
}

struct Arrival {
    stream: TcpStream,
    method: String,
    path: String,
    body: Vec<u8>,
    released_before: Vec<String>,
}

struct Server {
    addr: SocketAddr,
    arrivals: Receiver<Arrival>,
    counts: Arc<Mutex<Counts>>,
    stopping: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, arrivals) = channel();
        let counts = Arc::new(Mutex::new(Counts::default()));
        let stopping = Arc::new(AtomicBool::new(false));
        let (seen, stop) = (counts.clone(), stopping.clone());
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                if stop.load(Ordering::Acquire) {
                    break;
                }
                stream.set_read_timeout(Some(LIMIT)).unwrap();
                stream.set_write_timeout(Some(LIMIT)).unwrap();
                let released_before = seen.lock().unwrap().released.clone();
                let mut reader = BufReader::new(stream);
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut words = first.split_whitespace();
                let method = words.next().unwrap().to_owned();
                let path = words.next().unwrap().trim_start_matches('/').to_owned();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                {
                    let mut c = seen.lock().unwrap();
                    c.arrived += 1;
                    c.active += 1;
                    c.peak = c.peak.max(c.active);
                }
                if tx
                    .send(Arrival {
                        stream: reader.into_inner(),
                        method,
                        path,
                        body,
                        released_before,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            addr,
            arrivals,
            counts,
            stopping,
            thread: Some(thread),
        }
    }

    fn origin(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn take(&self, count: usize) -> Vec<Arrival> {
        (0..count)
            .map(|_| {
                self.arrivals
                    .recv_timeout(LIMIT)
                    .expect("a request reached the server")
            })
            .collect()
    }

    fn release(&self, mut arrival: Arrival) {
        {
            let mut c = self.counts.lock().unwrap();
            let arrived = c.arrived;
            c.first_release.get_or_insert(arrived);
            c.active -= 1;
            c.released.push(arrival.path.clone());
        }
        write!(
            arrival.stream,
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            arrival.path.len(),
            arrival.path
        )
        .unwrap();
        arrival.stream.shutdown(Shutdown::Write).unwrap();
    }

    fn assert_counts(&self, total: usize, peak: usize) {
        let c = self.counts.lock().unwrap();
        assert_eq!(c.arrived, total);
        assert_eq!(c.released.len(), total);
        assert_eq!(c.active, 0);
        assert_eq!(c.peak, peak);
        assert_eq!(c.first_release, Some(peak));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        self.thread.take().unwrap().join().unwrap();
    }
}

fn boot(server: &Server, component: &str) -> (Runner<Module>, Executor) {
    boot_on(server, component, Executor::start)
}

fn boot_on(
    server: &Server,
    component: &str,
    start: fn(&str) -> Executor,
) -> (Runner<Module>, Executor) {
    let src = format!("{SHAPE}{}", component.replace("ORIGIN", &server.origin()));
    let mut module = Module::loaded(HBC.to_vec(), "test.network", MODULE_GRANTS).unwrap();
    module.set_budget_ms(f64::INFINITY);
    let runner = Runner::boot(
        contract::compile(&src).unwrap(),
        module,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let executor = start(&format!("net.fetch {}", server.origin()));
    (runner, executor)
}

fn dispatch_one(
    executor: &Executor,
    parked: &mut std::collections::BTreeMap<u64, exact_runner::RequestOut>,
    request: exact_runner::RequestOut,
    dispatch: Option<Dispatch>,
) {
    match dispatch {
        Some(Dispatch::Run(work)) => executor.run(request, Some(work)).unwrap(),
        Some(Dispatch::Held) => {
            let token = request.request.continuation.unwrap();
            parked.insert(token, request);
        }
        Some(Dispatch::Again) => executor.again(&request).unwrap(),
        None | Some(Dispatch::Missing) => executor.run(request, None).unwrap(),
        _ => panic!("unexpected host dispatch"),
    }
}

fn submit_parked<D: DataSource>(
    r: &mut Runner<D>,
    executor: &Executor,
    parked: &mut std::collections::BTreeMap<u64, exact_runner::RequestOut>,
) -> usize {
    let requests = r.take_requests();
    let count = requests.len();
    for request in requests {
        let dispatch = request
            .request
            .continuation
            .map(|token| r.dispatch_work(token));
        dispatch_one(executor, parked, request, dispatch);
    }
    for (token, dispatch) in r.release_work() {
        if let Some(request) = parked.remove(&token) {
            dispatch_one(executor, parked, request, Some(dispatch));
        }
    }
    count
}

fn submit(r: &mut Runner<Module>, executor: &Executor) -> usize {
    let mut parked = std::collections::BTreeMap::new();
    let count = submit_parked(r, executor, &mut parked);
    assert!(parked.is_empty(), "unexpected held dispatch");
    count
}

fn settle(r: &mut Runner<Module>, executor: &Executor) -> usize {
    let mut submitted = 0;
    let until = Instant::now() + LIMIT;
    loop {
        submitted += submit(r, executor);
        if !r.has_pending() {
            assert!(
                r.failed_resources().is_empty(),
                "{:?}",
                r.failed_resources()
            );
            assert_eq!(r.data().in_flight(), 0);
            return submitted;
        }
        let outcomes = executor.drain();
        if outcomes.is_empty() {
            assert!(Instant::now() < until, "pending: {:?}", r.pending());
            executor.wait(until);
        } else {
            for (ticket, outcome, elapsed) in outcomes {
                r.fulfill_measured(ticket, outcome, elapsed).unwrap();
            }
        }
    }
}

fn result(text: &str, order: &str) -> Value {
    Value::record(vec![Value::str(text), Value::str(order)])
}

#[test]
fn fetch_exposes_the_head_and_first_byte_before_eof() {
    let url_session = cfg!(target_vendor = "apple")
        && std::env::var("EXACT_RENDER_TRANSPORT").as_deref() == Ok("platform");
    assert_early_fetch(Executor::start, "", url_session);
}

#[test]
fn fetch_exposes_a_typed_response_before_eof() {
    assert_early_fetch(
        Executor::start,
        "Content-Type: application/octet-stream\r\n",
        false,
    );
}

fn assert_early_fetch(
    start: fn(&str) -> Executor,
    mime_header: &'static str,
    probe_untyped_apple: bool,
) {
    let server = Server::start();
    let (mut runner, executor) = boot_on(
        &server,
        r#"component App
  resource result = readBody("ORIGIN") as shape Result
  view
    text result.text
"#,
        start,
    );
    submit(&mut runner, &executor);
    let peer = std::thread::spawn(move || {
        let arrival = server.take(1).pop().unwrap();
        assert_eq!(arrival.path, "body");
        let mut body = arrival.stream;
        write!(
            body,
            "HTTP/1.1 201 Created\r\n{mime_header}Content-Length: 4\r\nConnection: close\r\n\r\nA"
        )
        .unwrap();
        // #3209: URLSession may wait for more bytes to identify an untyped body.
        // Record whether it delivered the head during the pause, then let the
        // client finish. Typed responses and rustls must acknowledge both steps.
        let mut tail_sent = false;
        for path in ["head-201", "first-65"] {
            let mut ack = if probe_untyped_apple && !tail_sent {
                match server.arrivals.recv_timeout(Duration::from_millis(250)) {
                    Ok(ack) => ack,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        eprintln!("#3209: URLSession held /{path} until the untyped peer released the tail");
                        body.write_all(b"B\0\xff").unwrap();
                        tail_sent = true;
                        server.take(1).pop().unwrap()
                    }
                    Err(error) => panic!("peer stopped while waiting for /{path}: {error}"),
                }
            } else {
                server.take(1).pop().unwrap()
            };
            assert_eq!(ack.path, path);
            ack.stream
                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .unwrap();
        }
        if !tail_sent {
            body.write_all(b"B\0\xff").unwrap();
        }
    });
    settle(&mut runner, &executor);
    peer.join().unwrap();
    assert_eq!(runner.resource("result"), Some(&result("66,0,255", "")));
}

#[test]
fn another_answer_can_acknowledge_a_pending_body_read_on_the_same_worker() {
    let server = Server::start();
    let src = format!("{SHAPE}component App\n  resource slow = one(\"ORIGIN\", \"held\", \"GET\") as shape Result\n  mutation ack as shape Result\n  action acknowledge\n    send ack = one(\"ORIGIN\", \"ack\", \"GET\")\n  view\n    text slow.text\n").replace("ORIGIN", &server.origin());
    let plan = contract::compile(&src).unwrap();
    let mut module = Module::new(HBC.to_vec(), "test.network", MODULE_GRANTS);
    module.set_budget_ms(f64::INFINITY);
    let mut data = module.placed(exact_runner::Placement::Worker);
    data.bind(&plan);
    data.activate().unwrap();
    let mut r = Runner::boot(
        plan,
        data,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let executor = Executor::start(&format!("net.fetch {}", server.origin()));
    let peer = std::thread::spawn(move || {
        let mut first = server.take(1).pop().unwrap();
        assert_eq!(first.path, "held");
        first.stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 2\r\nConnection: close\r\n\r\nA").unwrap();
        let ack = server.take(1).pop().unwrap();
        assert_eq!(ack.path, "ack");
        server.release(ack);
        first.stream.write_all(b"B").unwrap();
    });
    let mut parked = std::collections::BTreeMap::new();
    let until = Instant::now() + LIMIT;
    loop {
        let mut pulling = false;
        for request in r.take_requests() {
            pulling |= request.request.is_independent_continuation();
            let dispatch = request
                .request
                .continuation
                .map(|token| r.dispatch_work(token));
            dispatch_one(&executor, &mut parked, request, dispatch);
        }
        if pulling {
            break;
        }
        assert!(Instant::now() < until, "owner did not yield the body pull");
        executor.wait(until);
        for (ticket, outcome, elapsed) in executor.drain() {
            r.fulfill_measured(ticket, outcome, elapsed).unwrap();
        }
    }
    r.act("acknowledge", vec![]).unwrap();
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    peer.join().unwrap();
    assert!(r.failed_resources().is_empty());
    assert!(
        matches!(r.resource("slow"), Some(Value::Record(fields)) if fields[0].as_str() == Some("AB"))
    );
}

/// A worker-placed module's body pulls are admitted outside lane 1, as a
/// module on main's are: neither lane 1's workers, its bytes nor its tickets
/// can hold a read of a body the executor already opened.
#[test]
fn a_worker_s_body_pull_needs_no_lane_worker_bytes_or_ticket() {
    // exact-executor's lane 1: six workers, 128 tickets, and room for one
    // 64 MiB body and a little more.
    let crowds: [&[u32]; 3] = [&[1 << 10; 6], &[64 << 20, 3840 << 10], &[1 << 10; 128]];
    for ceilings in crowds {
        let server = Server::start();
        let keys = (ceilings.iter().enumerate())
            .map(|(n, ceiling)| format!("\"{ceiling}-{n}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let src = format!("{SHAPE}component App\n  state keys = [{keys}]\n  resource crowd = independent(\"ORIGIN\", k) for k in keys key=k as shape Result\n  resource slow = one(\"ORIGIN\", \"held\", \"GET\") as shape Result\n  view\n    text slow.text\n").replace("ORIGIN", &server.origin());
        let plan = contract::compile(&src).unwrap();
        let mut module = Module::new(HBC.to_vec(), "test.network", MODULE_GRANTS);
        module.set_budget_ms(f64::INFINITY);
        let mut data = module.placed(exact_runner::Placement::Worker);
        data.bind(&plan);
        data.activate().unwrap();
        let mut r = Runner::boot(
            plan,
            data,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let executor = Executor::start(&format!("net.fetch {}", server.origin()));
        let (done, finished) = channel::<()>();
        // The module's turns run in order: those that send the crowd run before
        // the one that reads the body, so lane 1 is full when the read comes.
        let peer = std::thread::spawn(move || {
            let mut crowd = Vec::new();
            let mut held = loop {
                let arrival = server.take(1).pop().unwrap();
                if arrival.path == "held" {
                    break arrival;
                }
                crowd.push(arrival);
            };
            held.stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 2\r\nConnection: close\r\n\r\nAB").unwrap();
            // The crowd waits unanswered until the body is read.
            let _ = finished.recv();
            drop(crowd);
        });
        let mut parked = std::collections::BTreeMap::new();
        let until = Instant::now() + LIMIT;
        while !matches!(r.resource("slow"), Some(Value::Record(fields)) if fields[0].as_str() == Some("AB"))
        {
            for request in r.take_requests() {
                assert!(
                    !request.request.is_independent_continuation()
                        || request.request.fetch_body_pull.is_some(),
                    "a worker's body pull lost its body"
                );
                let dispatch = request
                    .request
                    .continuation
                    .map(|token| r.dispatch_work(token));
                dispatch_one(&executor, &mut parked, request, dispatch);
            }
            for (token, dispatch) in r.release_work() {
                if let Some(request) = parked.remove(&token) {
                    dispatch_one(&executor, &mut parked, request, Some(dispatch));
                }
            }
            // The crowd ends only when its connections time out, long after a
            // read that does not wait for it.
            assert!(
                r.failed_resources().is_empty(),
                "{} crowding requests held the body's read until they failed",
                ceilings.len()
            );
            assert!(Instant::now() < until, "the body's read did not finish");
            executor.wait(until);
            for (ticket, outcome, elapsed) in executor.drain() {
                r.fulfill_measured(ticket, outcome, elapsed).unwrap();
            }
        }
        done.send(()).unwrap();
        peer.join().unwrap();
    }
}

#[test]
fn overlapping_fetches_keep_their_own_response_bodies() {
    let server = Server::start();
    let (mut runner, executor) = boot(
        &server,
        r#"component App
  resource left = one("ORIGIN", "left", "GET") as shape Result
  resource right = one("ORIGIN", "right", "GET") as shape Result
  view
    column
      text left.text
      text right.text
"#,
    );
    submit(&mut runner, &executor);
    let mut replies = server.take(2);
    for reply in &mut replies {
        write!(reply.stream, "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", reply.path.len()).unwrap();
    }
    for mut reply in replies.into_iter().rev() {
        reply.stream.write_all(reply.path.as_bytes()).unwrap();
    }
    settle(&mut runner, &executor);
    for name in ["left", "right"] {
        let Some(Value::Record(fields)) = runner.resource(name) else {
            panic!("{name} did not finish");
        };
        assert_eq!(fields[0].as_str(), Some(name));
    }
}

#[test]
fn a_whole_body_consumer_reads_a_large_response_in_bounded_batches() {
    let server = Server::start();
    let (mut runner, executor) = boot(
        &server,
        r#"component App
  resource result = wholeBody("ORIGIN") as shape Result
  view
    text result.text
"#,
    );
    submit(&mut runner, &executor);
    let peer = std::thread::spawn(move || {
        let mut stream = server.take(1).pop().unwrap().stream;
        let text = format!("\u{feff}{}€{}", "a".repeat(262140), "z".repeat(262144));
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len()).unwrap();
        stream.write_all(text.as_bytes()).unwrap();
    });
    let pulls = settle(&mut runner, &executor);
    peer.join().unwrap();
    assert_eq!(runner.resource("result"), Some(&result("524285", "a€z")));
    assert_eq!(pulls, 4, "three batches and EOF");
}

#[test]
fn an_unread_large_response_leaves_the_connection_pool_usable() {
    assert_backpressure(Executor::start);
}

fn assert_backpressure(start: fn(&str) -> Executor) {
    let server = Server::start();
    let (mut runner, executor) = boot_on(
        &server,
        r#"component App
  resource result = pausedBody("ORIGIN") as shape Result
  view
    text result.text
"#,
        start,
    );
    submit(&mut runner, &executor);
    const SIZE: usize = 3 << 20;
    let peer = std::thread::spawn(move || {
        let mut stream = server.take(1).pop().unwrap().stream;
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {SIZE}\r\nConnection: close\r\n\r\n").unwrap();
        let bytes: Vec<_> = (0..SIZE).map(|i| (i % 251) as u8).collect();
        let (resume, resumed) = channel();
        let writer = std::thread::spawn(move || {
            stream.write_all(&bytes[..(3 << 19)]).unwrap();
            resumed.recv_timeout(LIMIT).unwrap();
            stream.write_all(&bytes[(3 << 19)..]).unwrap();
        });
        let mut probe = server.take(1).pop().unwrap();
        assert_eq!(probe.path, "probe");
        probe
            .stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nready")
            .unwrap();
        resume.send(()).unwrap();
        writer.join().unwrap();
    });
    settle(&mut runner, &executor);
    peer.join().unwrap();
    assert_eq!(
        runner.resource("result"),
        Some(&result(&SIZE.to_string(), ""))
    );
}

#[test]
fn cancelling_a_fetch_body_releases_the_connection_before_eof() {
    assert_cancel(Executor::start);
}

fn assert_cancel(start: fn(&str) -> Executor) {
    for method in ["abort", "cancel", "abort-collect", "abort-idle"] {
        let server = Server::start();
        let (mut runner, executor) = boot_on(
            &server,
            &format!(
                r#"component App
  resource result = cancelBody("ORIGIN", "{method}") as shape Result
  view
    text result.text
"#
            ),
            start,
        );
        submit(&mut runner, &executor);
        let mut stream = server.take(1).pop().unwrap().stream;
        stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Type: application/octet-stream\r\nX-Content-Type-Options: nosniff\r\nContent-Length: 10\r\nConnection: close\r\n\r\nA").unwrap();
        let peer = std::thread::spawn(move || {
            if method != "cancel" {
                let mut ack = server.take(1).pop().unwrap();
                assert_eq!(ack.path, "abort");
                ack.stream
                    .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                    .unwrap();
            }
            assert_eq!(stream.read(&mut [0]).unwrap(), 0, "{method}");
        });
        settle(&mut runner, &executor);
        assert_eq!(runner.resource("result"), Some(&result("404", "")));
        peer.join().unwrap();
    }
}

#[test]
fn dropping_a_response_releases_its_socket_while_the_request_signal_stays_live() {
    assert_abandon(Executor::start);
}

fn assert_abandon(start: fn(&str) -> Executor) {
    let server = Server::start();
    let (mut runner, executor) = boot_on(
        &server,
        r#"component App
  resource result = abandonBody("ORIGIN") as shape Result
  view
    text result.text
"#,
        start,
    );
    submit(&mut runner, &executor);
    let mut stream = server.take(1).pop().unwrap().stream;
    stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nX-Content-Type-Options: nosniff\r\nContent-Length: 10\r\nConnection: close\r\n\r\nA").unwrap();
    settle(&mut runner, &executor);
    assert_eq!(runner.resource("result"), Some(&result("200", "false")));
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    assert_eq!(stream.read(&mut [0]).unwrap(), 0);
}

#[cfg(target_os = "macos")]
#[test]
fn apple_executor_streams_typed_gets_and_releases_paused_or_abandoned_bodies() {
    assert_early_fetch(
        Executor::apple,
        "Content-Type: application/octet-stream\r\n",
        false,
    );
    assert_backpressure(Executor::apple);
    assert_cancel(Executor::apple);
    assert_abandon(Executor::apple);
}

#[cfg(target_os = "macos")]
#[test]
fn apple_executor_records_the_untyped_handshake_for_issue_3209() {
    assert_early_fetch(Executor::apple, "", true);
}

fn numbers(count: usize) -> String {
    (0..count)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join("/")
}

fn batch(method: &str) {
    let server = Server::start();
    let (mut r, executor) = boot(
        &server,
        &format!(
            r#"
component App
  resource result = batch("ORIGIN", 10, "{method}") as shape Result
  view
    text result.text
"#
        ),
    );
    assert_eq!(submit(&mut r, &executor), 10);
    for count in [6, 4] {
        let arrivals = server.take(count);
        for a in &arrivals {
            assert_eq!(a.method, method);
            if method == "POST" {
                let body: serde_json::Value = serde_json::from_slice(&a.body).unwrap();
                assert_eq!(body["variables"]["id"], a.path);
                assert!(body["query"].as_str().unwrap().starts_with("query "));
            }
        }
        for a in arrivals {
            server.release(a);
        }
    }
    settle(&mut r, &executor);
    server.assert_counts(10, 6);
    let Some(Value::Record(fields)) = r.resource("result") else {
        panic!("missing result");
    };
    assert_eq!(fields[0], Value::str(&numbers(10)));
    let mut order: Vec<_> = fields[1].as_str().unwrap().split('/').collect();
    order.sort_unstable();
    assert_eq!(order, ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]);
}

#[test]
fn ten_gets_from_one_answer_overlap_six_at_a_time() {
    batch("GET");
}

#[test]
fn ten_graphql_posts_from_one_answer_overlap_six_at_a_time() {
    batch("POST");
}

#[test]
fn twenty_resources_overlap_six_at_a_time_and_all_settle() {
    let server = Server::start();
    let mut component = "component App\n".to_owned();
    for i in 0..20 {
        component.push_str(&format!(
            "  resource row{i} = one(\"ORIGIN\", \"{i}\", \"GET\", true) as shape Result\n"
        ));
    }
    component.push_str("  view\n    text row19.text\n");
    let (mut r, executor) = boot(&server, &component);
    assert_eq!(submit(&mut r, &executor), 20);
    for count in [6, 6, 6, 2] {
        for a in server.take(count) {
            assert_eq!(a.method, "GET");
            server.release(a);
        }
    }
    settle(&mut r, &executor);
    server.assert_counts(20, 6);
    for i in 0..20 {
        let Some(Value::Record(fields)) = r.resource(&format!("row{i}")) else {
            panic!("missing row{i}");
        };
        assert_eq!(fields[0], Value::str(&i.to_string()));
        assert_eq!(
            fields[1].as_str().unwrap().rsplit('/').next(),
            Some(i.to_string().as_str())
        );
    }
}

#[test]
fn a_send_waits_for_the_read_before_it_and_holds_the_read_after_it() {
    let server = Server::start();
    let (mut r, executor) = boot(
        &server,
        r#"
component App
  state next = false
  resource first = one("ORIGIN", "first", "GET", true) as shape Result
  mutation written as shape Result
  resource second = one("ORIGIN", "second", "GET", next) as shape Result
  action write
    send written = one("ORIGIN", "write", "POST", true)
  action read
    next = true
  view
    column
      text first.text
      text second.text
"#,
    );
    assert_eq!(submit(&mut r, &executor), 1);
    let first = server.take(1).remove(0);
    assert_eq!(first.path, "first");
    assert_eq!(first.method, "GET");
    assert!(first.released_before.is_empty());
    r.act("write", vec![]).unwrap();
    assert_eq!(submit(&mut r, &executor), 1);
    r.act("read", vec![]).unwrap();
    assert_eq!(submit(&mut r, &executor), 1);
    server.release(first);
    pump_until(&mut r, &executor, &mut Default::default(), |r| {
        r.resource("first") == Some(&result("first", "first"))
    });
    for (path, method, before) in [
        ("write", "POST", vec!["first"]),
        ("second", "GET", vec!["first", "write"]),
    ] {
        let a = server.take(1).remove(0);
        assert_eq!(a.path, path);
        assert_eq!(a.method, method);
        assert_eq!(a.released_before, before);
        server.release(a);
    }
    settle(&mut r, &executor);
    server.assert_counts(3, 1);
    assert_eq!(
        r.resource("second"),
        Some(&result("second", "first/write/second"))
    );
}

#[test]
fn three_sends_of_a_parallel_mutation_reach_the_server_together() {
    let server = Server::start();
    let (mut r, executor) = boot(
        &server,
        r#"
component App
  mutation sent as shape Result parallel
  action go
    send sent = one("ORIGIN", "0", "POST", true)
    send sent = one("ORIGIN", "1", "POST", true)
    send sent = one("ORIGIN", "2", "POST", true)
  view
    text "parallel"
"#,
    );
    r.act("go", vec![]).unwrap();
    assert_eq!(submit(&mut r, &executor), 3);
    let arrivals = server.take(3);
    for a in arrivals {
        assert_eq!(a.method, "POST");
        assert!(a.released_before.is_empty());
        server.release(a);
    }
    settle(&mut r, &executor);
    server.assert_counts(3, 3);
}

#[test]
fn reverse_replies_resume_the_modules_continuations_in_completion_order() {
    let server = Server::start();
    let (mut r, executor) = boot(
        &server,
        r#"
component App
  resource result = batch("ORIGIN", 6, "GET") as shape Result
  view
    text result.text
"#,
    );
    assert_eq!(submit(&mut r, &executor), 6);
    let mut arrivals = server.take(6);
    arrivals.sort_by(|a, b| b.path.cmp(&a.path));
    let until = Instant::now() + LIMIT;
    for a in arrivals {
        let expected = a.path.clone();
        server.release(a);
        // Drive each body through EOF before the next release so completion order is deterministic.
        loop {
            submit(&mut r, &executor);
            let outcomes = executor.drain();
            let delivered = outcomes.iter().any(|(_, outcome, _)| match outcome {
                exact_runner::Outcome::Response(_) => true,
                exact_runner::Outcome::FetchBody(
                    exact_runner::response_body::BodyDelivery::Chunk(bytes),
                ) => bytes.is_empty(),
                _ => false,
            });
            for (ticket, outcome, elapsed) in outcomes {
                r.fulfill_measured(ticket, outcome, elapsed).unwrap();
            }
            if delivered {
                break;
            }
            assert!(Instant::now() < until, "timed out waiting for {expected}");
            submit(&mut r, &executor);
            executor.wait(until);
        }
    }
    settle(&mut r, &executor);
    server.assert_counts(6, 6);
    assert_eq!(
        server.counts.lock().unwrap().released,
        ["5", "4", "3", "2", "1", "0"]
    );
    assert_eq!(
        r.resource("result"),
        Some(&result(&numbers(6), "5/4/3/2/1/0"))
    );
}

fn pump_until<D: DataSource>(
    r: &mut Runner<D>,
    executor: &Executor,
    parked: &mut std::collections::BTreeMap<u64, exact_runner::RequestOut>,
    done: impl Fn(&Runner<D>) -> bool,
) {
    let until = Instant::now() + LIMIT;
    loop {
        submit_parked(r, executor, parked);
        if done(r) {
            return;
        }
        let outcomes = executor.drain();
        if outcomes.is_empty() {
            assert!(Instant::now() < until, "pending: {:?}", r.pending());
            executor.wait(until);
        } else {
            for (ticket, outcome, elapsed) in outcomes {
                r.fulfill_measured(ticket, outcome, elapsed).unwrap();
            }
        }
    }
}

/// Regression for expo/exact#1917: an answer waiting on another answer's
/// `serial` promise chain (using plain `.then` + `scheduler.yield()` or
/// `storage.fs.readdir`) and a fast HTTP read both settle while an unrelated
/// slow HTTP GET is still held at the server.
#[test]
fn serial_promise_chain_and_fast_read_settle_while_unrelated_fetch_is_held() {
    let server = Server::start();
    let dir = std::env::temp_dir().join(format!("exact-network-1917-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let src = format!(
        "{SHAPE}{}",
        r#"
component App
  state clicked = false
  resource slow = one("ORIGIN", "slow", "GET", true) as shape Result
  resource first = serial("first", "yield") as shape Result
  resource second = serial("second", "storage") as shape Result
  resource fast = one("ORIGIN", "fast", "GET", clicked) as shape Result
  resource click = serial("click", "yield") as shape Result
  action go
    clicked = true
  view
    column
      text slow.text
      text first.text
      text second.text
      text fast.text
      text click.text
"#
        .replace("ORIGIN", &server.origin())
    );
    let grants = format!(
        "net.fetch {}\nfs.read app:/data\nfs.write app:/data\n",
        server.origin()
    );
    let mut module = Module::new(HBC.to_vec(), "test.network", MODULE_GRANTS);
    module.set_budget_ms(f64::INFINITY);
    module
        .configure_storage(dir.join("data"), dir.join("cache"), dir.join("tmp"))
        .unwrap();
    module.activate().unwrap();
    let mut r = Runner::boot(
        contract::compile(&src).unwrap(),
        module,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let executor = Executor::start(&grants);
    let mut parked = std::collections::BTreeMap::new();

    submit_parked(&mut r, &executor, &mut parked);
    let slow = server.take(1).remove(0);
    assert_eq!(slow.path, "slow");

    // Both `first` (yield), `second` (storage chained via plain `.then`), and
    // `click` (chained behind `second`) settle while `slow` is still held.
    let empty = result("", "");
    pump_until(&mut r, &executor, &mut parked, |r| {
        r.resource("first") != Some(&empty)
            && r.resource("second") != Some(&empty)
            && r.resource("click") != Some(&empty)
    });
    assert_eq!(r.resource("first"), Some(&result("first", "yield:first")));
    assert_eq!(
        r.resource("second"),
        Some(&result("second", "storage:second"))
    );
    assert_eq!(r.resource("click"), Some(&result("click", "yield:click")));
    assert_eq!(
        r.resource("slow"),
        Some(&empty),
        "slow GET is still held while serial continuations settled"
    );

    // Triggering a fast GET while `slow` is still held delivers `fast` immediately.
    r.act("go", vec![]).unwrap();
    submit_parked(&mut r, &executor, &mut parked);
    let fast = server.take(1).remove(0);
    assert_eq!(fast.path, "fast");
    server.release(fast);
    pump_until(&mut r, &executor, &mut parked, |r| {
        r.resource("fast") == Some(&result("fast", "fast"))
    });
    assert_eq!(
        r.resource("slow"),
        Some(&empty),
        "fast GET settled while slow GET was still held"
    );

    // Finally release `slow`.
    server.release(slow);
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    assert!(
        r.failed_resources().is_empty(),
        "{:?}",
        r.failed_resources()
    );
    assert_eq!(r.data().in_flight(), 0);
    assert!(parked.is_empty());
    assert_eq!(r.resource("slow"), Some(&result("slow", "fast/slow")));
    let _ = std::fs::remove_dir_all(&dir);
}
