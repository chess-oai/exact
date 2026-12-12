#![cfg(target_os = "linux")]

use exact_painted::executor::Executor;
use exact_runner::{Outcome, Request, RequestClass, RequestOut, Work};
use std::sync::mpsc::{channel, TryRecvError};
use std::time::{Duration, Instant};

/// The host work these tests hand out (LLP 1047.001 D12).
struct TestWork;
impl exact_runner::HostWork for TestWork {}

/// C that sets `at` to the outcome tag of an op 4 `call_request` from the stubs
/// below: past the header and source, the empty args list (u8 tag 6 + u32 0),
/// target tag 0 (u8), call id tag 0 (u8), web callback tag 0 (u8), empty granted
/// names (u32 0) and empty store pairs (u32 0). Both stubs share it so a layout
/// change in `call_request` reaches both.
const SKIP_TO_OUTCOME: &str = "uint32_t at = 5;
    at += 4 + rd32(b + at);
    at += 1 + 4 + 1 + 1 + 1 + 4 + 4;";

#[test]
fn retained_handoff_outcomes_drain_and_release_room_for_the_next_turn() {
    let executor = Executor::start("");
    let (handed, replies) = channel();
    for ticket in 1..=5 {
        let handed = handed.clone();
        executor
            .run(
                RequestOut {
                    completion: None,
                    class: RequestClass::Ordered,
                    ticket,
                    target: "test".into(),
                    request: Request::continuation::<TestWork>(ticket),
                    forced: false,
                },
                Some(Work::Later(Box::new(move |reply| {
                    handed.send((ticket, reply)).unwrap();
                }))),
            )
            .unwrap();
    }
    // Four 120 MiB outcomes leave no room for the next turn's ceiling.
    // These capacities reserve address space without filling the buffers.
    for ticket in 1..=4 {
        let (seen, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(seen, ticket);
        reply.send(Outcome::Storage(Vec::with_capacity(120 << 20)));
    }
    assert!(
        matches!(replies.try_recv(), Err(TryRecvError::Empty)),
        "the fifth handoff started before a drain released room"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    wait_ready(&executor, deadline);
    executor.begin_pump();
    assert!(
        matches!(replies.try_recv(), Err(TryRecvError::Empty)),
        "the fifth handoff started before a drain released room"
    );
    let mut done = executor.drain();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].0, 1);
    let (ticket, reply) = replies.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(ticket, 5);
    reply.send(Outcome::Storage(Vec::with_capacity(120 << 20)));
    while done.len() < 5 {
        wait_ready(&executor, deadline);
        executor.begin_pump();
        done.extend(executor.drain());
    }
    assert_eq!(
        done.iter().map(|d| d.0).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
    for (_, outcome, _) in done {
        assert!(matches!(outcome, Outcome::Storage(ref bytes) if bytes.capacity() == 120 << 20));
    }
    assert!(executor.ordered_idle());
}

#[allow(unsafe_code)]
fn wait_ready(executor: &Executor, deadline: Instant) {
    let mut fd = libc::pollfd {
        fd: executor.fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "executor did not become ready");
        let timeout = remaining.as_millis().max(1).min(i32::MAX as u128) as i32;
        // SAFETY: fd is valid for this call and poll receives one record.
        let ready = unsafe { libc::poll(&mut fd, 1, timeout) };
        if ready < 0 {
            let error = std::io::Error::last_os_error();
            assert_eq!(error.kind(), std::io::ErrorKind::Interrupted, "{error}");
            continue;
        }
        assert!(ready > 0, "executor did not become ready");
        assert_eq!(fd.revents, libc::POLLIN);
        return;
    }
}

/// A replaced native Rust module carries both `Request::timeout` (tag 19) and
/// `Request::idle_timeout` (tag 20) across the logic ABI into the Linux
/// executor, which cancels a silent HTTP exchange and a stalling SSE stream
/// as `FailureKind::Timeout` and delivers that outcome back into `parse`.
#[test]
fn replaced_rust_module_deadlines_time_out_on_native_executor() {
    use exact_plan::{bytes::Writer, Value};
    use exact_runner::{Answer, DataSource, FailureKind, Store};
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let port = addr.port();
    let origin = format!("http://127.0.0.1:{port}");
    let grants = format!("net.fetch {origin}");
    let done = Arc::new(AtomicBool::new(false));
    let stop = Arc::clone(&done);
    let peer = std::thread::spawn(move || {
        for _ in 0..8 {
            if stop.load(Ordering::Acquire) {
                break;
            }
            let Ok((mut conn, _)) = listener.accept() else {
                break;
            };
            if stop.load(Ordering::Acquire) {
                break;
            }
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = conn.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                if head.contains("GET /events ") {
                    let _ = write!(
                        conn,
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
                    );
                    let _ = conn.flush();
                }
                let _ = conn.set_read_timeout(Some(Duration::from_secs(10)));
                while matches!(conn.read(&mut buf), Ok(k) if k > 0) {}
            });
        }
    });
    struct StopPeer {
        done: Arc<AtomicBool>,
        addr: std::net::SocketAddr,
        peer: Option<std::thread::JoinHandle<()>>,
    }
    impl Drop for StopPeer {
        fn drop(&mut self) {
            self.done.store(true, Ordering::Release);
            let _ = TcpStream::connect_timeout(&self.addr, Duration::from_secs(1));
            if let Some(peer) = self.peer.take() {
                let _ = peer.join();
            }
        }
    }
    let _stop_peer = StopPeer {
        done,
        addr,
        peer: Some(peer),
    };

    let encode = |op: u8, body: &dyn Fn(&mut Writer)| {
        let mut w = Writer::default();
        w.u32(exact_logic::ABI);
        w.u8(op);
        body(&mut w);
        w.into_vec()
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(",")
    };
    let write_call_prefix = |w: &mut Writer| {
        w.u8(0); // observed
        w.u32(0); // topics
        w.u32(0); // entropy
        w.u32(0); // facts
        w.u32(0); // writes
        w.u8(0); // unkeyed_read
        w.u32(0); // read_keys
        w.u8(0); // unkeyed_write
        w.u32(0); // written_keys
        w.u32(0); // socket ops
        w.u8(0); // overload
        w.string("");
    };
    let metadata = encode(0, &|w| {
        w.string("test.deadline.native");
        w.string(&grants);
    });
    let unit = encode(1, &|w| {
        w.u8(0);
        Value::Unit.encode(w);
    });
    // Tag 19 (timeout_ms = 250) wrapping tag 1 (ordered GET /hang).
    let timed_reply = encode(2, &|w| {
        write_call_prefix(w);
        w.u8(19);
        w.u32(250);
        w.u8(1);
        w.u8(0);
        w.string("");
        w.string("GET");
        w.string(&format!("{origin}/hang"));
        w.u32(0);
        w.u32(0);
    });
    // Tag 20 (idle_timeout_ms = 250) wrapping tag 9 (SSE GET /events).
    let idle_reply = encode(2, &|w| {
        write_call_prefix(w);
        w.u8(20);
        w.u32(250);
        w.u8(9);
        w.u32(1 << 20);
        w.u8(0);
        w.string("");
        w.string("GET");
        w.string(&format!("{origin}/events"));
        w.u32(0);
        w.u32(0);
        w.u32(0);
    });
    // Tag 19 (timeout_ms = 0) wrapping tag 1 (ordered GET /hang), refused at host admission.
    let zero_reply = encode(2, &|w| {
        write_call_prefix(w);
        w.u8(19);
        w.u32(0);
        w.u8(1);
        w.u8(0);
        w.string("");
        w.string("GET");
        w.string(&format!("{origin}/hang"));
        w.u32(0);
        w.u32(0);
    });
    let parsed_timeout = encode(2, &|w| {
        write_call_prefix(w);
        w.u8(0);
        Value::str("timeout").encode(w);
    });
    let parsed_refused = encode(2, &|w| {
        write_call_prefix(w);
        w.u8(0);
        Value::str("refused").encode(w);
    });
    let parsed_other = encode(2, &|w| {
        write_call_prefix(w);
        w.u8(0);
        Value::str("other").encode(w);
    });

    // Minimal C module exporting the ABI: op 3 checks the source's first byte
    // ('h' -> timed HTTP, 'z' -> timeout(0), 'e' -> idle SSE); op 4 checks
    // outcome tag 9 (`Timeout`) or 2 (`Refused`).
    let dir = tempfile::tempdir().unwrap();
    let c_path = dir.path().join("deadline.c");
    let so_path = dir.path().join("deadline.so");
    let c_source = format!(
        r#"
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
static const uint8_t META[] = {{{metadata}}};
static const uint8_t UNIT[] = {{{unit}}};
static const uint8_t TIMED[] = {{{timed_reply}}};
static const uint8_t IDLE[] = {{{idle_reply}}};
static const uint8_t ZERO[] = {{{zero_reply}}};
static const uint8_t OK_TO[] = {{{parsed_timeout}}};
static const uint8_t OK_REF[] = {{{parsed_refused}}};
static const uint8_t OTHER[] = {{{parsed_other}}};
typedef struct {{ const uint8_t *out; uint32_t len; }} Session;
static uint32_t rd32(const uint8_t *p) {{
  return (uint32_t)p[0] | ((uint32_t)p[1]<<8) | ((uint32_t)p[2]<<16) | ((uint32_t)p[3]<<24);
}}
uint32_t exact_logic_abi(void) {{ return {abi}; }}
uintptr_t exact_logic_create(void) {{ return (uintptr_t)calloc(1, sizeof(Session)); }}
void exact_logic_destroy(uintptr_t s) {{ free((void*)s); }}
uintptr_t exact_logic_alloc(uint32_t n) {{ return (uintptr_t)malloc(n ? n : 1); }}
void exact_logic_dealloc(uintptr_t p, uint32_t n) {{ (void)n; free((void*)p); }}
uint32_t exact_logic_call(uintptr_t h, uintptr_t p, uint32_t len) {{
  Session *s = (Session*)h;
  const uint8_t *b = (const uint8_t*)p;
  if (len < 5) return 1;
  uint8_t op = b[4];
  if (op == 0) {{ s->out = META; s->len = sizeof(META); return 0; }}
  if (op == 1 || op == 2) {{ s->out = UNIT; s->len = sizeof(UNIT); return 0; }}
  if (op == 3) {{
    uint32_t slen = rd32(b + 5);
    if (slen > 0 && b[9] == 'h') {{ s->out = TIMED; s->len = sizeof(TIMED); }}
    else if (slen > 0 && b[9] == 'z') {{ s->out = ZERO; s->len = sizeof(ZERO); }}
    else {{ s->out = IDLE; s->len = sizeof(IDLE); }}
    return 0;
  }}
  if (op == 4) {{
    {skip_to_outcome}
    if (at < len && b[at] == 9) {{ s->out = OK_TO; s->len = sizeof(OK_TO); }}
    else if (at < len && b[at] == 2) {{ s->out = OK_REF; s->len = sizeof(OK_REF); }}
    else {{ s->out = OTHER; s->len = sizeof(OTHER); }}
    return 0;
  }}
  return 1;
}}
uintptr_t exact_logic_output(uintptr_t h) {{ return (uintptr_t)((Session*)h)->out; }}
uint32_t exact_logic_output_len(uintptr_t h) {{ return ((Session*)h)->len; }}
"#,
        abi = exact_logic::ABI,
        skip_to_outcome = SKIP_TO_OUTCOME,
    );
    std::fs::write(&c_path, c_source).unwrap();
    let compiled = std::process::Command::new("cc")
        .args(["-shared", "-fPIC"])
        .arg(&c_path)
        .arg("-o")
        .arg(&so_path)
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let so_bytes = std::fs::read(&so_path).unwrap();

    let mut plan = exact_plan::builder::PlanBuilder::new(0, 0)
        .finish()
        .unwrap();
    plan.app_id = "test.deadline.native".into();
    let plan_bytes = plan.encode();
    let card = |file: &str, bytes: &[u8]| {
        serde_json::json!({
            "file": file,
            "bytes": bytes.len(),
            "sha256": format!("{:x}", Sha256::digest(bytes)),
        })
    };
    let receipt = serde_json::json!({
        "version": 1,
        "kind": "rust",
        "abi": exact_logic::ABI,
        "appId": "test.deadline.native",
        "grants": grants,
        "target": exact_logic::TARGET,
        "executor": "native",
        "plan": card("app.plan", &plan_bytes),
        "module": card("app.module.so", &so_bytes),
    })
    .to_string();

    struct Embedded(String);
    impl DataSource for Embedded {
        fn app_id(&self) -> &str {
            "test.deadline.native"
        }
        fn grants(&self) -> &str {
            &self.0
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, exact_runner::DataError> {
            Ok(Value::Unit)
        }
    }
    let mut module = exact_logic::Swappable::native(Embedded(grants.clone()))
        .replacement(&plan_bytes, &receipt, so_bytes)
        .unwrap();
    let (preloaded, ready) = channel();
    module.when_preloaded(Box::new(move || {
        let _ = preloaded.send(());
    }));
    if !module.preload().unwrap() {
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    module.activate_for_validation().unwrap();

    let executor = Executor::start(&grants);
    let mut store = Store::new(&grants, []);
    for (ticket, source, expected_msg) in [
        (1u64, "hang", "the request timed out after 250 ms"),
        (2u64, "events", "nothing arrived for 250 ms"),
    ] {
        let Answer::Later(request) = module.answer(&mut store, source, &[]).unwrap() else {
            panic!("expected request from {source}");
        };
        assert_eq!(request.timeout_ms, (source == "hang").then_some(250));
        assert_eq!(request.idle_timeout_ms, (source == "events").then_some(250));
        executor
            .run(
                RequestOut {
                    completion: None,
                    class: if request.stream {
                        RequestClass::Ordered
                    } else {
                        RequestClass::Read
                    },
                    ticket,
                    target: source.into(),
                    request,
                    forced: false,
                },
                None,
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut outcomes = Vec::new();
        while outcomes.is_empty() {
            wait_ready(&executor, deadline);
            executor.begin_pump();
            outcomes = executor.drain();
        }
        assert_eq!(outcomes.len(), 1, "{source}: {outcomes:?}");
        let (done_ticket, outcome, _) = outcomes.into_iter().next().unwrap();
        assert_eq!(done_ticket, ticket);
        assert!(
            matches!(&outcome, Outcome::Failed { kind: FailureKind::Timeout, message } if message == expected_msg),
            "{source}: {outcome:?}"
        );
        assert_eq!(
            module.parse(&mut store, source, &[], outcome).unwrap(),
            Answer::Now(Value::str("timeout"))
        );
    }
    // Invalid deadline terms cross the seam to host admission and deliver Refused to `parse`.
    let Answer::Later(zero_req) = module.answer(&mut store, "zero", &[]).unwrap() else {
        panic!("expected request from zero");
    };
    assert_eq!(zero_req.timeout_ms, Some(0));
    let refused_msg = executor
        .run(
            RequestOut {
                completion: None,
                class: RequestClass::Read,
                ticket: 3,
                target: "zero".into(),
                request: zero_req,
                forced: false,
            },
            None,
        )
        .unwrap_err();
    assert_eq!(refused_msg, "a request timeout must be 1 to 3600000 ms");
    assert_eq!(
        module
            .parse(
                &mut store,
                "zero",
                &[],
                Outcome::Failed {
                    kind: FailureKind::Refused,
                    message: refused_msg,
                }
            )
            .unwrap(),
        Answer::Now(Value::str("refused"))
    );
}

/// Modules built at an older ABI are rejected, while replaced native modules carry
/// `Request::keepalive` (tag 21) into the Linux executor: `<= 64 KiB` succeeds
/// as a validated no-op against loopback HTTP, and `65_537` bytes is refused
/// with `FailureKind::Refused` before contacting the server.
#[test]
fn replaced_rust_module_keepalive_enforces_contract_on_native_executor() {
    use exact_plan::{bytes::Writer, Value};
    use exact_runner::{Answer, DataSource, FailureKind, Store, MAX_KEEPALIVE_BYTES};
    use sha2::{Digest, Sha256};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    };

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let origin = format!("http://127.0.0.1:{}", addr.port());
    let grants = format!("net.fetch {origin}");
    let done = Arc::new(AtomicBool::new(false));
    let hits = Arc::new(AtomicUsize::new(0));
    let (stop, hits_bg) = (Arc::clone(&done), Arc::clone(&hits));
    let peer = std::thread::spawn(move || {
        for _ in 0..8 {
            if stop.load(Ordering::Acquire) {
                break;
            }
            let Ok((mut conn, _)) = listener.accept() else {
                break;
            };
            if stop.load(Ordering::Acquire) {
                break;
            }
            let hits_bg = Arc::clone(&hits_bg);
            std::thread::spawn(move || {
                let mut raw = Vec::new();
                let mut buf = [0u8; 8192];
                let mut header_end = None;
                let mut content_len = 0usize;
                let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
                while let Ok(n) = conn.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let head = String::from_utf8_lossy(&raw[..pos]);
                            for line in head.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if raw.len() >= end + content_len {
                            break;
                        }
                    }
                }
                hits_bg.fetch_add(1, Ordering::AcqRel);
                let body = format!("len:{content_len}");
                let _ = write!(
                    conn,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = conn.flush();
            });
        }
    });
    struct StopPeer {
        done: Arc<AtomicBool>,
        addr: std::net::SocketAddr,
        peer: Option<std::thread::JoinHandle<()>>,
    }
    impl Drop for StopPeer {
        fn drop(&mut self) {
            self.done.store(true, Ordering::Release);
            let _ = TcpStream::connect_timeout(&self.addr, Duration::from_secs(1));
            if let Some(peer) = self.peer.take() {
                let _ = peer.join();
            }
        }
    }
    let _stop = StopPeer {
        done,
        addr,
        peer: Some(peer),
    };

    let to_c = |bytes: Vec<u8>| {
        bytes
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(",")
    };
    let encode = |op: u8, body: &dyn Fn(&mut Writer)| {
        let mut w = Writer::default();
        w.u32(exact_logic::ABI);
        w.u8(op);
        body(&mut w);
        to_c(w.into_vec())
    };
    let write_call_prefix = |w: &mut Writer| {
        w.u8(0); // observed
        w.u32(0); // topics
        w.u32(0); // entropy
        w.u32(0); // facts
        w.u32(0); // writes
        w.u8(0); // unkeyed_read
        w.u32(0); // read_keys
        w.u8(0); // unkeyed_write
        w.u32(0); // written_keys
        w.u32(0); // socket ops
        w.u8(0); // overload
        w.string("");
    };
    let metadata = encode(0, &|w| {
        w.string("test.keepalive.native");
        w.string(&grants);
    });
    let unit = encode(1, &|w| {
        w.u8(0);
        Value::Unit.encode(w);
    });
    let ka_prefix = |path: &str, with_timeout: bool| {
        let mut w = Writer::default();
        w.u32(exact_logic::ABI);
        w.u8(2);
        write_call_prefix(&mut w);
        if with_timeout {
            w.u8(19);
            w.u32(5_000);
        }
        w.u8(21);
        w.u8(1);
        w.u8(0);
        w.string("");
        w.string("POST");
        w.string(&format!("{origin}{path}"));
        w.u32(0);
        to_c(w.into_vec())
    };
    let ok_head = ka_prefix("/beacon", true);
    let over_head = ka_prefix("/over", false);
    // A keepalive request with a file body crosses as its stand-in, on the ordered lane.
    let (body_from_stand_in, _) = Request::post_json("https://x.test/batch", "")
        .body_from("app:/batch")
        .keepalive()
        .refused_stand_in()
        .unwrap();
    let body_from_refused = encode(2, &|w| {
        write_call_prefix(w);
        w.u8(21);
        w.u8(22);
        w.u8(body_from_stand_in);
        w.u8(1);
    });
    let parsed_ok = encode(2, &|w| {
        write_call_prefix(w);
        w.u8(0);
        Value::str("ok").encode(w);
    });
    let parsed_refused = encode(2, &|w| {
        write_call_prefix(w);
        w.u8(0);
        Value::str("refused").encode(w);
    });
    let parsed_other = encode(2, &|w| {
        write_call_prefix(w);
        w.u8(0);
        Value::str("other").encode(w);
    });

    let dir = tempfile::tempdir().unwrap();
    let build_so = |name: &str, abi: u32| {
        let c_path = dir.path().join(format!("{name}.c"));
        let so_path = dir.path().join(format!("{name}.so"));
        let c_source = format!(
            r#"
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
static const uint8_t META[] = {{{metadata}}};
static const uint8_t UNIT[] = {{{unit}}};
static const uint8_t OK_HEAD[] = {{{ok_head}}};
static const uint8_t OVER_HEAD[] = {{{over_head}}};
static const uint8_t BODY_FROM_REF[] = {{{body_from_refused}}};
static const uint8_t PARSED_OK[] = {{{parsed_ok}}};
static const uint8_t PARSED_REF[] = {{{parsed_refused}}};
static const uint8_t OTHER[] = {{{parsed_other}}};
typedef struct {{ uint8_t *dyn; const uint8_t *out; uint32_t len; }} Session;
static uint32_t rd32(const uint8_t *p) {{
  return (uint32_t)p[0] | ((uint32_t)p[1]<<8) | ((uint32_t)p[2]<<16) | ((uint32_t)p[3]<<24);
}}
static void wr32(uint8_t *p, uint32_t v) {{
  p[0] = v & 0xff; p[1] = (v >> 8) & 0xff; p[2] = (v >> 16) & 0xff; p[3] = (v >> 24) & 0xff;
}}
static void set_body(Session *s, const uint8_t *head, uint32_t hlen, uint32_t blen) {{
  free(s->dyn);
  s->dyn = (uint8_t*)malloc(hlen + 4 + blen);
  memcpy(s->dyn, head, hlen);
  wr32(s->dyn + hlen, blen);
  memset(s->dyn + hlen + 4, 'a', blen);
  s->out = s->dyn; s->len = hlen + 4 + blen;
}}
uint32_t exact_logic_abi(void) {{ return {abi}; }}
uintptr_t exact_logic_create(void) {{ return (uintptr_t)calloc(1, sizeof(Session)); }}
void exact_logic_destroy(uintptr_t s) {{ Session *p = (Session*)s; free(p->dyn); free(p); }}
uintptr_t exact_logic_alloc(uint32_t n) {{ return (uintptr_t)malloc(n ? n : 1); }}
void exact_logic_dealloc(uintptr_t p, uint32_t n) {{ (void)n; free((void*)p); }}
uint32_t exact_logic_call(uintptr_t h, uintptr_t p, uint32_t len) {{
  Session *s = (Session*)h;
  const uint8_t *b = (const uint8_t*)p;
  if (len < 5) return 1;
  uint8_t op = b[4];
  if (op == 0) {{ s->out = META; s->len = sizeof(META); return 0; }}
  if (op == 1 || op == 2) {{ s->out = UNIT; s->len = sizeof(UNIT); return 0; }}
  if (op == 3) {{
    uint32_t slen = rd32(b + 5);
    if (slen == 2 && b[9] == 'o') set_body(s, OK_HEAD, sizeof(OK_HEAD), {ok_len});
    else if (slen == 4 && b[9] == 'f') {{ s->out = BODY_FROM_REF; s->len = sizeof(BODY_FROM_REF); }}
    else set_body(s, OVER_HEAD, sizeof(OVER_HEAD), {over_len});
    return 0;
  }}
  if (op == 4) {{
    {skip_to_outcome}
    if (at < len && b[at] == 0) {{ s->out = PARSED_OK; s->len = sizeof(PARSED_OK); }}
    else if (at < len && b[at] == 2) {{ s->out = PARSED_REF; s->len = sizeof(PARSED_REF); }}
    else {{ s->out = OTHER; s->len = sizeof(OTHER); }}
    return 0;
  }}
  return 1;
}}
uintptr_t exact_logic_output(uintptr_t h) {{ return (uintptr_t)((Session*)h)->out; }}
uint32_t exact_logic_output_len(uintptr_t h) {{ return ((Session*)h)->len; }}
"#,
            ok_len = MAX_KEEPALIVE_BYTES,
            over_len = MAX_KEEPALIVE_BYTES + 1,
            skip_to_outcome = SKIP_TO_OUTCOME,
        );
        std::fs::write(&c_path, c_source).unwrap();
        let compiled = std::process::Command::new("cc")
            .args(["-shared", "-fPIC"])
            .arg(&c_path)
            .arg("-o")
            .arg(&so_path)
            .output()
            .unwrap();
        assert!(
            compiled.status.success(),
            "{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        std::fs::read(&so_path).unwrap()
    };

    let mut plan = exact_plan::builder::PlanBuilder::new(0, 0)
        .finish()
        .unwrap();
    plan.app_id = "test.keepalive.native".into();
    let plan_bytes = plan.encode();
    let receipt_for = |abi: u32, bytes: &[u8]| {
        let card = |file: &str, data: &[u8]| {
            serde_json::json!({
                "file": file,
                "bytes": data.len(),
                "sha256": format!("{:x}", Sha256::digest(data)),
            })
        };
        serde_json::json!({
            "version": 1,
            "kind": "rust",
            "abi": abi,
            "appId": "test.keepalive.native",
            "grants": grants,
            "target": exact_logic::TARGET,
            "executor": "native",
            "plan": card("app.plan", &plan_bytes),
            "module": card("app.module.so", bytes),
        })
        .to_string()
    };
    struct Embedded(String);
    impl DataSource for Embedded {
        fn app_id(&self) -> &str {
            "test.keepalive.native"
        }
        fn grants(&self) -> &str {
            &self.0
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, exact_runner::DataError> {
            Ok(Value::Unit)
        }
    }

    // A module built at the previous ABI is rejected before loading.
    let old_so = build_so("keepalive-old", exact_logic::ABI - 1);
    assert!(exact_logic::Swappable::native(Embedded(grants.clone()))
        .replacement(
            &plan_bytes,
            &receipt_for(exact_logic::ABI - 1, &old_so),
            old_so
        )
        .is_err());

    // A module at this ABI loads and enforces keepalive through the Linux executor.
    let so_bytes = build_so("keepalive", exact_logic::ABI);
    let mut module = exact_logic::Swappable::native(Embedded(grants.clone()))
        .replacement(
            &plan_bytes,
            &receipt_for(exact_logic::ABI, &so_bytes),
            so_bytes,
        )
        .unwrap();
    let (preloaded, ready) = channel();
    module.when_preloaded(Box::new(move || {
        let _ = preloaded.send(());
    }));
    if !module.preload().unwrap() {
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
    }
    module.activate_for_validation().unwrap();

    let executor = Executor::start(&grants);
    let mut store = Store::new(&grants, []);

    let Answer::Later(ok_req) = module.answer(&mut store, "ok", &[]).unwrap() else {
        panic!("expected ok request");
    };
    assert!(ok_req.keepalive);
    assert_eq!(ok_req.timeout_ms, Some(5_000));
    assert_eq!(ok_req.body.len(), MAX_KEEPALIVE_BYTES);
    executor
        .run(
            RequestOut {
                completion: None,
                class: RequestClass::Ordered,
                ticket: 1,
                target: "ok".into(),
                request: ok_req,
                forced: false,
            },
            None,
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut outcomes = Vec::new();
    while outcomes.is_empty() {
        wait_ready(&executor, deadline);
        executor.begin_pump();
        outcomes = executor.drain();
    }
    let (done_ticket, outcome, _) = outcomes.into_iter().next().unwrap();
    assert_eq!(done_ticket, 1);
    assert!(
        matches!(&outcome, Outcome::Response(r) if r.status == 200 && r.body == b"len:65536"),
        "{outcome:?}"
    );
    assert_eq!(
        module.parse(&mut store, "ok", &[], outcome).unwrap(),
        Answer::Now(Value::str("ok"))
    );
    assert_eq!(hits.load(Ordering::Acquire), 1);

    let Answer::Later(over_req) = module.answer(&mut store, "over", &[]).unwrap() else {
        panic!("expected over request");
    };
    assert!(over_req.keepalive);
    assert_eq!(over_req.body.len(), MAX_KEEPALIVE_BYTES + 1);
    let refused_msg = executor
        .run(
            RequestOut {
                completion: None,
                class: RequestClass::Ordered,
                ticket: 2,
                target: "over".into(),
                request: over_req,
                forced: false,
            },
            None,
        )
        .unwrap_err();
    assert_eq!(refused_msg, "keepalive: request body exceeds 64 KiB");
    assert_eq!(hits.load(Ordering::Acquire), 1);
    assert_eq!(
        module
            .parse(
                &mut store,
                "over",
                &[],
                Outcome::Failed {
                    kind: FailureKind::Refused,
                    message: refused_msg,
                }
            )
            .unwrap(),
        Answer::Now(Value::str("refused"))
    );
    assert!(executor.resume_ordered().is_empty());

    // Non-encodable keepalive request (`body_from`) settles as FailureKind::Refused in `parse`.
    let Answer::Later(from_req) = module.answer(&mut store, "from", &[]).unwrap() else {
        panic!("expected body_from keepalive sentinel request");
    };
    assert!(from_req.keepalive);
    let from_refused = executor
        .run(
            RequestOut {
                completion: None,
                class: RequestClass::Ordered,
                ticket: 3,
                target: "from".into(),
                request: from_req,
                forced: false,
            },
            None,
        )
        .unwrap_err();
    assert_eq!(
        from_refused,
        "keepalive: cannot be combined with exactBodyFrom"
    );
    assert_eq!(
        module
            .parse(
                &mut store,
                "from",
                &[],
                Outcome::Failed {
                    kind: FailureKind::Refused,
                    message: from_refused,
                }
            )
            .unwrap(),
        Answer::Now(Value::str("refused"))
    );
}
