//! A native GET's on-demand body read is part of the answer that asked for
//! it (#3597, LLP 1195.000 D5): its continuation keeps the answer's store, it
//! races the answer's timers as the GET did, and a read made after the
//! answer returned is its own; one made after it replied, or from background
//! work, is refused rather than stranded.
use super::*;
use exact_runner::{DataError, Placement};

fn boot_with_token(server: &Server, component: &str) -> (Runner<Module>, Executor) {
    let mut module = Module::loaded(HBC.to_vec(), "test.network", MODULE_GRANTS).unwrap();
    module.set_budget_ms(f64::INFINITY);
    boot_source(server, component, module)
}

fn boot_source<D: DataSource>(
    server: &Server,
    component: &str,
    source: D,
) -> (Runner<D>, Executor) {
    let src = format!("{SHAPE}{}", component.replace("ORIGIN", &server.origin()));
    let runner = Runner::boot_stored(
        contract::compile(&src).unwrap(),
        source,
        Kernel::with_monospace(),
        vec![("token".into(), "tok-1".into())],
        Default::default(),
        "/",
    )
    .unwrap();
    // The app's grants, which a composer's requests carry as their scope.
    (runner, Executor::start(MODULE_GRANTS))
}

/// Pump until a body read is handed out (`target`'s, or any with `None`);
/// whose it is. Every request taken with it is dispatched. The read counts as
/// in flight before the host takes it.
fn pump_until_body_pull<D: DataSource>(
    r: &mut Runner<D>,
    executor: &Executor,
    parked: &mut std::collections::BTreeMap<u64, exact_runner::RequestOut>,
    target: Option<&str>,
) -> String {
    let until = Instant::now() + LIMIT;
    loop {
        let (mut found, in_flight) = (None, r.has_pending());
        for request in r.take_requests() {
            let pull = request.request.fetch_body_pull.is_some()
                && target.is_none_or(|target| request.target == target);
            if pull && found.is_none() {
                found = Some(request.target.clone());
            }
            let dispatch = request.request.continuation.map(|t| r.dispatch_work(t));
            dispatch_one(executor, parked, request, dispatch);
        }
        for (token, dispatch) in r.release_work() {
            if let Some(request) = parked.remove(&token) {
                dispatch_one(executor, parked, request, Some(dispatch));
            }
        }
        if let Some(found) = found {
            assert!(in_flight, "a queued body read of {found} is not in flight");
            return found;
        }
        assert!(Instant::now() < until, "no body read: {:?}", r.pending());
        executor.wait(until);
        for (ticket, outcome, elapsed) in executor.drain() {
            r.fulfill_measured(ticket, outcome, elapsed).unwrap();
        }
    }
}

/// The response's head and the body's first byte: a platform transport may
/// hold a head back until a byte of its body arrives.
fn head(arrival: &mut Arrival, body: &str) {
    write!(
        arrival.stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        &body[..1]
    )
    .unwrap();
    arrival.stream.flush().unwrap();
}

/// The rest of the body `head` began.
fn finish(mut arrival: Arrival, body: &str) {
    arrival.stream.write_all(&body.as_bytes()[1..]).unwrap();
    arrival.stream.shutdown(Shutdown::Write).unwrap();
}

/// What the module saw outside a reply (`observed[name]` in the fixture).
fn probe<D: DataSource>(r: &mut Runner<D>, name: &str) -> String {
    r.act("inspect", vec![Value::str(name)]).unwrap();
    match r.slot("check") {
        Some(Value::Option(Some(v))) => match v.as_ref() {
            Value::Record(fields) => fields[0].as_str().unwrap().to_string(),
            other => panic!("unexpected probe: {other:?}"),
        },
        other => panic!("missing probe: {other:?}"),
    }
}

const PROBE: &str =
    "  mutation check as shape Result\n  action inspect(name: string)\n    send check = probe(name)\n";

#[test]
fn body_reads_keep_store_and_exact_host_across_json_text_reader_and_post() {
    for (mode, body, value) in [
        ("json", r#"{"value":"j1"}"#, "j1"),
        ("text", "t1", "t1"),
        ("reader", "r1", "r1"),
        ("post", r#"{"value":"p1"}"#, "p1"),
    ] {
        let server = Server::start();
        let (mut r, executor) = boot_with_token(
            &server,
            &format!(
                "component App\n  resource feed = bodyWithStore(\"ORIGIN\", \"{mode}\", \"x\") as shape Result\n  view\n    text feed.text\n"
            ),
        );
        assert_eq!(submit(&mut r, &executor), 1);
        let mut arrival = server.take(1).remove(0);
        assert_eq!(arrival.path, format!("{mode}/x"));
        head(&mut arrival, body);
        finish(arrival, body);
        settle(&mut r, &executor);
        assert_eq!(
            r.resource("feed"),
            Some(&result(&format!("{value}|tok-1|native|36"), mode)),
            "{mode}"
        );
        assert_eq!(r.store().get("seen"), Some(value), "{mode}");
    }
}

/// An answer that awaits a slow body commits what it wrote after the read,
/// once, after an answer that finished first; a newer answer for a resource
/// whose body is being read supersedes it, and the one let go has no store.
#[test]
fn a_slow_body_read_commits_in_order_and_a_newer_answer_supersedes_one_reading() {
    let server = Server::start();
    let (mut r, executor) = boot_with_token(
        &server,
        &format!(
            r#"
component App
  state key = "first"
  resource slow = commitOrder("ORIGIN", "slow", "seen") as shape Result
  resource fast = commitOrder("ORIGIN", "fast", "seen") as shape Result
  resource replaceable = bodyWithStore("ORIGIN", "supersede", key) as shape Result
  action switch(next: string)
    key = next
{PROBE}  view
    text slow.text
"#
        ),
    );
    let mut parked = std::collections::BTreeMap::new();
    assert_eq!(submit_parked(&mut r, &executor, &mut parked), 3);
    let mut arrivals = server.take(3);
    let mut take = |path: &str| {
        let at = arrivals.iter().position(|a| a.path == path).unwrap();
        arrivals.remove(at)
    };
    let (mut slow, mut fast, mut first) = (take("slow"), take("fast"), take("supersede/first"));
    let (slow_body, fast_body) = (r#"{"value":"slow-v"}"#, r#"{"value":"fast-v"}"#);
    head(&mut slow, slow_body);
    pump_until_body_pull(&mut r, &executor, &mut parked, Some("slow"));
    head(&mut first, r#"{"value":"old-v"}"#);
    pump_until_body_pull(&mut r, &executor, &mut parked, Some("replaceable"));
    head(&mut fast, fast_body);
    finish(fast, fast_body);
    pump_until(&mut r, &executor, &mut parked, |r| {
        r.resource("fast") == Some(&result("fast-v", "fast"))
    });
    assert_eq!(r.store().get("seen"), Some("fast-v"));

    finish(slow, slow_body);
    pump_until(&mut r, &executor, &mut parked, |r| {
        r.resource("slow") == Some(&result("slow-v", "fast/slow"))
    });
    assert_eq!(r.store().get("seen"), Some("slow-v"));

    r.act("switch", vec![Value::str("second")]).unwrap();
    submit_parked(&mut r, &executor, &mut parked);
    let mut second = server.take(1).remove(0);
    assert_eq!(second.path, "supersede/second");
    let second_body = r#"{"value":"new-v"}"#;
    head(&mut second, second_body);
    finish(second, second_body);
    drop(first);
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    assert_eq!(
        r.resource("replaceable"),
        Some(&result("new-v|tok-1|native|36", "supersede"))
    );
    assert_eq!(r.store().get("seen"), Some("new-v"));
    let superseded = probe(&mut r, "superseded");
    let [kind, store, host] = superseded.split('|').collect::<Vec<_>>()[..] else {
        panic!("{superseded}");
    };
    assert_eq!(kind, "Aborted");
    assert!(store.contains("no store here"), "{store}");
    assert!(
        host.contains("exactHost() is unavailable outside an answer"),
        "{host}"
    );
}

/// A Rust child for the mixed composer that answers nothing.
struct Quiet;
impl DataSource for Quiet {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
    fn app_id(&self) -> &str {
        "test.network"
    }
}

/// `Promise.race([response.json(), timeout])` gives up on time while the body
/// is held, as it did when the GET was raced, and the late body still reaches
/// the losing branch, read on as module work: by the module, and behind the
/// composers a native app wraps it in, which route those reads to it.
#[test]
fn an_answer_s_timer_outruns_its_body_read_and_the_late_body_is_read_on() {
    const RACED: &str = "component App\n  resource raced = raceBody(\"ORIGIN\") as shape Result\n";
    let component = format!("{RACED}{PROBE}  view\n    text raced.text\n");
    let server = Server::start();
    let (r, executor) = boot_with_token(&server, &component);
    assert_race(r, executor, &server);

    let server = Server::start();
    let mut module = Module::loaded(HBC.to_vec(), "test.network", MODULE_GRANTS).unwrap();
    module.set_budget_ms(f64::INFINITY);
    let mixed = exact_data::Mixed::new(
        module.placed(Placement::Main),
        exact_data::Placed::new(Quiet, Placement::Main),
        &["raceBody", "probe"],
        &[],
    )
    .unwrap();
    let mut data = exact_data_host::Storage::new(mixed);
    data.activate().unwrap();
    let (r, executor) = boot_source(&server, &component, data);
    assert_race(r, executor, &server);
}

fn assert_race<D: DataSource>(mut r: Runner<D>, executor: Executor, server: &Server) {
    let mut parked = std::collections::BTreeMap::new();
    assert_eq!(submit_parked(&mut r, &executor, &mut parked), 1);
    let mut arrival = server.take(1).remove(0);
    assert_eq!(arrival.path, "race");
    let body = r#"{"value":"late"}"#;
    head(&mut arrival, body);
    pump_until_body_pull(&mut r, &executor, &mut parked, Some("raced"));
    assert_eq!(r.data_timer_due_ms(), Some(50.));
    assert!(r.has_pending(), "a body read racing a timer is I/O");
    r.advance(50.).unwrap();
    pump_until(&mut r, &executor, &mut parked, |r| {
        r.resource("raced") == Some(&result("timeout", "timer"))
    });
    finish(arrival, body);
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    assert_eq!(probe(&mut r, "late"), "late");
}

/// A live answer's read after its timer outran an earlier read is its own:
/// superseded during it, the answer has no store, and the read never lands.
#[test]
fn a_live_answer_s_read_after_its_timer_fired_is_let_go_with_it() {
    let server = Server::start();
    let (mut r, executor) = boot_with_token(
        &server,
        &format!(
            "component App\n  state key = \"old\"\n  resource timed = timedRead(\"ORIGIN\", key) as shape Result\n  action switch(next: string)\n    key = next\n{PROBE}  view\n    text timed.text\n"
        ),
    );
    let mut parked = std::collections::BTreeMap::new();
    assert_eq!(submit_parked(&mut r, &executor, &mut parked), 1);
    let mut old = server.take(1).remove(0);
    assert_eq!(old.path, "timed/old");
    let old_body = r#"{"value":"stale"}"#;
    head(&mut old, old_body);
    pump_until_body_pull(&mut r, &executor, &mut parked, Some("timed"));
    // The timer outruns the first read, which runs on as module work; its
    // byte resumes the answer, whose next read is its own.
    r.advance(50.).unwrap();
    assert_eq!(
        pump_until_body_pull(&mut r, &executor, &mut parked, None),
        "timed"
    );

    r.act("switch", vec![Value::str("new")]).unwrap();
    submit_parked(&mut r, &executor, &mut parked);
    let mut new = server.take(1).remove(0);
    assert_eq!(new.path, "timed/new");
    let new_body = r#"{"value":"new-v"}"#;
    head(&mut new, new_body);
    finish(new, new_body);
    pump_until(&mut r, &executor, &mut parked, |r| {
        r.store().get("seen") == Some(new_body)
    });
    // The rest of the old body, which no read takes any more.
    let _ = old.stream.write_all(&old_body.as_bytes()[1..]);
    drop(old);
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    assert_eq!(r.store().get("seen"), Some(new_body));
    let timed = probe(&mut r, "timed");
    let [kind, store, host] = timed.split('|').collect::<Vec<_>>()[..] else {
        panic!("{timed}");
    };
    assert_eq!(kind, "Aborted");
    assert!(store.contains("no store here"), "{store}");
    assert!(
        host.contains("exactHost() is unavailable outside an answer"),
        "{host}"
    );
}

/// The timer outran a body read whose byte then lands before the timer's
/// turn, in which the answer reads on and gives the timer's value: the read
/// it leaves unawaited runs on as module work, as the one before it did, so
/// the answer replies now rather than once the server sends more.
#[test]
fn a_read_left_unawaited_after_its_timer_outran_the_body_runs_on() {
    let server = Server::start();
    let (mut r, executor) = boot_with_token(
        &server,
        &format!("component App\n  resource raced = raceReader(\"ORIGIN\") as shape Result\n{PROBE}  view\n    text raced.text\n"),
    );
    let mut parked = std::collections::BTreeMap::new();
    assert_eq!(submit_parked(&mut r, &executor, &mut parked), 1);
    let mut arrival = server.take(1).remove(0);
    assert_eq!(arrival.path, "raceReader");
    head(&mut arrival, "abc");
    // The first read takes the byte that came with the head; the second waits.
    for _ in 0..2 {
        pump_until_body_pull(&mut r, &executor, &mut parked, Some("raced"));
    }
    assert_eq!(r.data_timer_due_ms(), Some(50.));
    r.advance(50.).unwrap();
    arrival.stream.write_all(b"b").unwrap();
    arrival.stream.flush().unwrap();
    // That byte lands before the timer's turn is taken.
    let until = Instant::now() + LIMIT;
    let mut landed = executor.drain();
    while landed.is_empty() {
        assert!(Instant::now() < until, "the second read never landed");
        executor.wait(until);
        landed = executor.drain();
    }
    for (ticket, outcome, elapsed) in landed {
        r.fulfill_measured(ticket, outcome, elapsed).unwrap();
    }
    assert_eq!(
        pump_until_body_pull(&mut r, &executor, &mut parked, None),
        "module work"
    );
    assert_eq!(r.resource("raced"), Some(&result("timeout", "timer")));
    arrival.stream.write_all(b"c").unwrap();
    arrival.stream.shutdown(Shutdown::Write).unwrap();
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    assert_eq!(probe(&mut r, "raceReader"), "3");
}

/// Two answers share one reader. The read one asks for while the other's is
/// in flight is pulled in the turn that other read lands in, and is still the
/// asker's: the other answer superseded takes nothing from it.
#[test]
fn a_shared_reader_s_read_is_the_answer_s_that_asked_for_it() {
    let server = Server::start();
    let (mut r, executor) = boot_with_token(
        &server,
        "component App\n  state key = \"old\"\n  resource a = holder(\"ORIGIN\", key) as shape Result\n  resource b = userOfBody(\"ORIGIN\") as shape Result\n  action switch(next: string)\n    key = next\n  view\n    text b.text\n",
    );
    let mut parked = std::collections::BTreeMap::new();
    submit_parked(&mut r, &executor, &mut parked);
    let mut old = server.take(1).remove(0);
    assert_eq!(old.path, "share/old");
    head(&mut old, "shared");
    assert_eq!(
        pump_until_body_pull(&mut r, &executor, &mut parked, None),
        "a"
    );
    assert_eq!(
        pump_until_body_pull(&mut r, &executor, &mut parked, None),
        "b"
    );

    r.act("switch", vec![Value::str("new")]).unwrap();
    submit_parked(&mut r, &executor, &mut parked);
    let mut new = server.take(1).remove(0);
    assert_eq!(new.path, "share/new");
    head(&mut new, "n");
    finish(new, "n");
    finish(old, "shared");
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    assert_eq!(r.resource("a"), Some(&result("n", "holder")));
    assert_eq!(r.resource("b"), Some(&result("hared", "user")));
    assert_eq!(r.store().get("seen"), Some("hared"));
}

/// A body read made after its answer replied has no answer to take its
/// reply: it is refused by name, not left waiting forever.
#[test]
fn a_body_read_after_its_answer_replied_is_refused() {
    let server = Server::start();
    let (mut r, executor) = boot_with_token(
        &server,
        &format!("component App\n  resource feed = laterRead(\"ORIGIN\") as shape Result\n{PROBE}  view\n    text feed.text\n"),
    );
    let mut parked = std::collections::BTreeMap::new();
    assert_eq!(submit_parked(&mut r, &executor, &mut parked), 1);
    let mut later = server.take(1).remove(0);
    assert_eq!(later.path, "later");
    head(&mut later, "data");
    finish(later, "data");
    pump_until(&mut r, &executor, &mut parked, |r| {
        r.resource("feed") == Some(&result("200", ""))
    });
    probe(&mut r, "release");
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    assert_eq!(
        probe(&mut r, "later"),
        "error: fetch body read outside a live answer"
    );
}

/// An ask whose first request reads a body an earlier ask fetched replaces
/// that earlier ask, parked under the same arguments, as a GET would: the
/// earlier one is let go, not left parked on a reply no one takes.
#[test]
fn a_re_ask_whose_first_request_is_a_body_read_lets_the_earlier_ask_go() {
    let server = Server::start();
    let (mut r, executor) = boot_with_token(
        &server,
        &format!("component App\n  resource feed = stashedBody(\"ORIGIN\") as shape Result\n  action again\n    refresh feed\n{PROBE}  view\n    text feed.text\n"),
    );
    let mut parked = std::collections::BTreeMap::new();
    submit_parked(&mut r, &executor, &mut parked);
    let first = r.pending()[0].1;
    let mut stash = server.take(1).remove(0);
    assert_eq!(stash.path, "stash");
    head(&mut stash, "stashed");
    // The first ask's second GET is out: it is parked on that.
    pump_until(&mut r, &executor, &mut parked, |r| {
        r.pending().iter().any(|&(_, ticket)| ticket != first)
    });
    let hold = server.take(1).remove(0);
    assert_eq!(hold.path, "hold");
    r.act("again", vec![]).unwrap();
    finish(stash, "stashed");
    pump_until(&mut r, &executor, &mut parked, |r| {
        r.resource("feed") == Some(&result("stashed", "stashed"))
    });
    assert_eq!(probe(&mut r, "stashed"), "Aborted");
    drop(hold);
}

/// A body read made after its answer returned is that answer's, as the GET
/// was, while another resource is still in flight.
#[test]
fn a_body_read_after_its_answer_returned_lands_while_another_is_in_flight() {
    let server = Server::start();
    let (mut r, executor) = boot_with_token(
        &server,
        &format!(
            "component App\n  resource a = postReturnRead(\"ORIGIN\") as shape Result\n  resource b = one(\"ORIGIN\", \"sibling\", \"GET\", true) as shape Result\n{PROBE}  view\n    text a.text\n"
        ),
    );
    let mut parked = std::collections::BTreeMap::new();
    assert_eq!(submit_parked(&mut r, &executor, &mut parked), 2);
    let mut arrivals = server.take(2);
    let at = arrivals.iter().position(|x| x.path == "post").unwrap();
    let mut a = arrivals.remove(at);
    let b = arrivals.remove(0);
    assert_eq!(b.path, "sibling");
    head(&mut a, "body-a");
    finish(a, "body-a");
    // `b` stays at the server until `a` has answered.
    pump_until(&mut r, &executor, &mut parked, |r| {
        r.resource("a") == Some(&result("200", ""))
    });
    server.release(b);
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    assert_eq!(r.resource("b"), Some(&result("sibling", "sibling")));
    assert_eq!(probe(&mut r, "postReturn"), "body-a");
}

/// Background work cannot fetch (LLP 1097 D2), so it cannot read a body
/// either: the read is refused by name rather than left waiting forever.
#[test]
fn a_body_read_from_background_work_is_refused() {
    let server = Server::start();
    let dir = std::env::temp_dir().join(format!("exact-network-bg-body-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut module = Module::new(HBC.to_vec(), "test.network", MODULE_GRANTS);
    module.set_budget_ms(f64::INFINITY);
    module
        .configure_storage(dir.join("data"), dir.join("cache"), dir.join("tmp"))
        .unwrap();
    module.activate().unwrap();
    let (mut r, executor) = boot_source(
        &server,
        &format!("component App\n  resource a = backgroundBodyRead(\"ORIGIN\") as shape Result\n{PROBE}  view\n    text a.text\n"),
        module,
    );
    let mut parked = std::collections::BTreeMap::new();
    assert_eq!(submit_parked(&mut r, &executor, &mut parked), 1);
    let mut a = server.take(1).remove(0);
    assert_eq!(a.path, "bg");
    head(&mut a, "data");
    finish(a, "data");
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    assert_eq!(r.resource("a"), Some(&result("200", "")));
    assert_eq!(
        probe(&mut r, "background"),
        "error: fetch body read from background work: it was never run. Read the body inside an answer"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn body_reads_keep_store_and_exact_host_across_all_response_consumers() {
    let gzip_bytes = vec![
        31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 75, 175, 210, 205, 207, 6, 0, 179, 6, 34, 225, 5, 0, 0,
        0,
    ];

    for (mode, body, value) in [
        ("arrayBuffer", b"ab1".to_vec(), "ab1"),
        ("bytes", b"by1".to_vec(), "by1"),
        ("blob", b"bl1".to_vec(), "bl1"),
        ("forAwait", b"fa1".to_vec(), "fa1"),
        ("pipeText", b"pt1".to_vec(), "pt1"),
        ("pipeGzip", gzip_bytes, "gz-ok"),
        ("clone", br#"{"value":"cl1"}"#.to_vec(), "cl1+cl1"),
    ] {
        let server = Server::start();
        let (mut r, executor) = boot_with_token(
            &server,
            &format!(
                "component App\n  resource feed = bodyWithStore(\"ORIGIN\", \"{mode}\", \"x\") as shape Result\n  view\n    text feed.text\n"
            ),
        );
        assert_eq!(submit(&mut r, &executor), 1);
        let mut arrival = server.take(1).remove(0);
        assert_eq!(arrival.path, format!("{mode}/x"));
        write!(
            arrival.stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        arrival.stream.write_all(&body[..1]).unwrap();
        arrival.stream.flush().unwrap();
        let mut parked = std::collections::BTreeMap::new();
        pump_until_body_pull(&mut r, &executor, &mut parked, Some("feed"));
        arrival.stream.write_all(&body[1..]).unwrap();
        arrival.stream.shutdown(Shutdown::Write).unwrap();
        pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
        assert_eq!(
            r.resource("feed"),
            Some(&result(&format!("{value}|tok-1|native|36"), mode)),
            "{mode}"
        );
        assert_eq!(r.store().get("seen"), Some(value), "{mode}");
    }
}

#[test]
fn a_cloned_response_branch_keeps_its_own_answer_when_the_cloner_is_superseded() {
    let server = Server::start();
    let (mut r, executor) = boot_with_token(
        &server,
        "component App\n  state key = \"old\"\n  resource a = cloneHolder(\"ORIGIN\", key) as shape Result\n  resource b = cloneUser(\"ORIGIN\") as shape Result\n  action switch(next: string)\n    key = next\n  view\n    text b.text\n",
    );
    let mut parked = std::collections::BTreeMap::new();
    submit_parked(&mut r, &executor, &mut parked);
    let mut old = server.take(1).remove(0);
    assert_eq!(old.path, "clone/old");
    let body = r#"{"value":"cloned-ok"}"#;
    head(&mut old, body);
    // Pull 1 delivers the head byte under `a`; pull 2 is driven by `b`'s branch.
    assert_eq!(
        pump_until_body_pull(&mut r, &executor, &mut parked, None),
        "a"
    );
    assert_eq!(
        pump_until_body_pull(&mut r, &executor, &mut parked, None),
        "b"
    );
    r.act("switch", vec![Value::str("new")]).unwrap();
    submit_parked(&mut r, &executor, &mut parked);
    let mut new = server.take(1).remove(0);
    assert_eq!(new.path, "clone/new");
    let new_body = r#"{"value":"fresh"}"#;
    head(&mut new, new_body);
    finish(new, new_body);
    finish(old, body);
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    assert!(
        r.failed_resources().is_empty(),
        "failed: {:?}",
        r.failed_resources()
    );
    assert_eq!(r.resource("a"), Some(&result("fresh", "holder")));
    assert_eq!(
        r.resource("b"),
        Some(&result("cloned-ok|tok-1|native", "cloneUser"))
    );
    assert_eq!(r.store().get("seen"), Some("cloned-ok"));
}

#[test]
fn a_piped_stream_keeps_its_reader_answer_when_the_piper_is_superseded() {
    let server = Server::start();
    let (mut r, executor) = boot_with_token(
        &server,
        "component App\n  state key = \"old\"\n  resource a = pipeHolder(\"ORIGIN\", key) as shape Result\n  resource b = pipeUser(\"ORIGIN\") as shape Result\n  action switch(next: string)\n    key = next\n  view\n    text b.text\n",
    );
    let mut parked = std::collections::BTreeMap::new();
    submit_parked(&mut r, &executor, &mut parked);
    let mut old = server.take(1).remove(0);
    assert_eq!(old.path, "pipe/old");
    let body = "piped-body-ok";
    head(&mut old, body);
    // Pull 1 delivers the head byte under `a`; after `TextDecoderStream` hands it to `b`,
    // backpressure lifts under `b`, so pull 2 belongs to `b`.
    assert_eq!(
        pump_until_body_pull(&mut r, &executor, &mut parked, None),
        "a"
    );
    let hold = server.take(1).remove(0);
    assert_eq!(hold.path, "pipeHold/old");
    assert_eq!(
        pump_until_body_pull(&mut r, &executor, &mut parked, None),
        "b"
    );
    // Now supersede `a` while `b` owns the in-flight pull on the piped stream.
    r.act("switch", vec![Value::str("new")]).unwrap();
    submit_parked(&mut r, &executor, &mut parked);
    let mut new_pipe = server.take(1).remove(0);
    assert_eq!(new_pipe.path, "pipe/new");
    head(&mut new_pipe, "x");
    finish(new_pipe, "x");
    finish(old, body);
    drop(hold);
    let peer = std::thread::spawn(move || {
        let mut new_hold = server.take(1).remove(0);
        assert_eq!(new_hold.path, "pipeHold/new");
        head(&mut new_hold, "y");
        finish(new_hold, "y");
    });
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    peer.join().unwrap();
    assert!(
        r.failed_resources().is_empty(),
        "failed: {:?}",
        r.failed_resources()
    );
    assert_eq!(
        r.resource("b"),
        Some(&result("piped-body-ok|tok-1|native", "pipeUser"))
    );
    assert_eq!(r.store().get("seen"), Some("piped-body-ok"));
}

#[test]
fn a_superseded_piper_aborts_text_decoder_stream_cleanly() {
    let server = Server::start();
    let (mut r, executor) = boot_with_token(
        &server,
        "component App\n  state key = \"old\"\n  resource a = pipeHolder(\"ORIGIN\", key) as shape Result\n  resource b = pipeUser(\"ORIGIN\") as shape Result\n  action switch(next: string)\n    key = next\n  view\n    text b.text\n",
    );
    let mut parked = std::collections::BTreeMap::new();
    submit_parked(&mut r, &executor, &mut parked);
    let mut old = server.take(1).remove(0);
    assert_eq!(old.path, "pipe/old");
    // Send headers only (no bytes yet) so pull 1 stays in flight under `a`.
    write!(
        old.stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 4\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    old.stream.flush().unwrap();
    assert_eq!(
        pump_until_body_pull(&mut r, &executor, &mut parked, None),
        "a"
    );
    let hold = server.take(1).remove(0);
    assert_eq!(hold.path, "pipeHold/old");
    // Superseding `a` aborts pull 1 and must propagate the error through `TextDecoderStream`
    // rather than crashing in missing `cancel` and stranding `b` ("pending on nothing").
    r.act("switch", vec![Value::str("new")]).unwrap();
    submit_parked(&mut r, &executor, &mut parked);
    let mut new_pipe = server.take(1).remove(0);
    assert_eq!(new_pipe.path, "pipe/new");
    head(&mut new_pipe, "x");
    finish(new_pipe, "x");
    drop(old);
    drop(hold);
    let peer = std::thread::spawn(move || {
        let mut new_hold = server.take(1).remove(0);
        assert_eq!(new_hold.path, "pipeHold/new");
        head(&mut new_hold, "y");
        finish(new_hold, "y");
    });
    pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
    peer.join().unwrap();
    assert_eq!(r.resource("a"), Some(&result("held", "pipeHolder")));
    let failed = r.failed_resources();
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0].0, "b");
    assert!(
        !failed[0].1.contains("pending on nothing"),
        "b must fail with abort propagation, not strand: {:?}",
        failed[0].1
    );
}

#[test]
fn worker_placement_and_mixed_ordered_sets_preserve_store_across_body_reads_and_promise_all() {
    struct QuietWithSecret;
    impl DataSource for QuietWithSecret {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn app_id(&self) -> &str {
            "test.network"
        }
        fn grants(&self) -> &str {
            "secret.keep token\n"
        }
    }

    #[derive(Clone, Default)]
    struct TestSecrets(Arc<Mutex<Option<String>>>);
    struct TestWait(TestSecrets);
    struct TestLease(TestSecrets);
    impl exact_runner::SharedSecrets for TestSecrets {
        fn acquire(
            &self,
            _: &str,
            _: Arc<dyn Fn() + Send + Sync>,
        ) -> Box<dyn exact_runner::SecretWait> {
            Box::new(TestWait(self.clone()))
        }
    }
    impl exact_runner::SecretWait for TestWait {
        fn take(&mut self) -> Option<Result<Arc<dyn exact_runner::SecretLease>, String>> {
            Some(Ok(Arc::new(TestLease(self.0.clone()))))
        }
    }
    impl exact_runner::SecretLease for TestLease {
        fn read(&self) -> Result<Option<String>, String> {
            Ok(self.0 .0.lock().unwrap().clone())
        }
        fn write(&self, value: Option<&str>) -> Result<(), String> {
            *self.0 .0.lock().unwrap() = value.map(str::to_owned);
            Ok(())
        }
    }

    // 1. Worker placement: bodyWithStore + promiseAllJson + exclusiveJson
    for (source_call, paths, expected_text, expected_order) in [
        (
            r#"bodyWithStore("ORIGIN", "json", "w")"#,
            vec![("json/w", r#"{"value":"wj"}"#)],
            "wj|tok-1|native|36",
            "json",
        ),
        (
            r#"promiseAllJson("ORIGIN")"#,
            vec![
                ("all/a", r#"{"value":"wa"}"#),
                ("all/b", r#"{"value":"wb"}"#),
            ],
            "wa+wb|tok-1|native",
            "all",
        ),
        (
            r#"promiseAllBodies("ORIGIN")"#,
            vec![
                ("bodies/a", r#"{"value":"ba"}"#),
                ("bodies/b", r#"{"value":"bb"}"#),
            ],
            "ba+bb|tok-1|native",
            "bodies",
        ),
        (
            r#"exclusiveJson("ORIGIN")"#,
            vec![("exclusive", r#"{"value":"tok-2"}"#)],
            "tok-1->tok-2|native",
            "exclusive",
        ),
    ] {
        let server = Server::start();
        let mut module = Module::new(HBC.to_vec(), "test.network", MODULE_GRANTS);
        module.set_budget_ms(f64::INFINITY);
        let secrets = TestSecrets(Arc::new(Mutex::new(Some("tok-1".into()))));
        let mut data = exact_data_host::Storage::new(module.placed(Placement::Worker));
        data.configure_secrets(Arc::new(secrets)).unwrap();
        let component = format!(
            "component App\n  resource feed = {source_call} as shape Result\n  view\n    text feed.text\n"
        );
        let (mut r, executor) = boot_source(&server, &component, data);
        r.data().activate().unwrap();
        r.data_ready().unwrap();
        let mut parked = std::collections::BTreeMap::new();
        let peer = std::thread::spawn(move || {
            let arrivals = server.take(paths.len());
            for mut a in arrivals {
                let (_, body) = paths.iter().find(|(p, _)| *p == a.path).unwrap();
                head(&mut a, body);
                finish(a, body);
            }
        });
        pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
        peer.join().unwrap();
        assert!(
            r.failed_resources().is_empty(),
            "worker {source_call}: {:?}",
            r.failed_resources()
        );
        assert_eq!(
            r.resource("feed"),
            Some(&result(expected_text, expected_order)),
            "worker {source_call}"
        );
    }

    // 2. Mixed ordered sets (JS Main + Rust Worker, and JS Worker + Rust Main) with both
    // `promiseAllJson` and `promiseAllBodies` (two body pulls yielded in one turn via `more_for`).
    for (js_place, rust_place) in [
        (Placement::Main, Placement::Worker),
        (Placement::Worker, Placement::Main),
    ] {
        for (source_name, path_a, path_b, expected_text, expected_order) in [
            (
                "promiseAllJson",
                "all/a",
                "all/b",
                "ma+mb|tok-1|native",
                "all",
            ),
            (
                "promiseAllBodies",
                "bodies/a",
                "bodies/b",
                "ma+mb|tok-1|native",
                "bodies",
            ),
        ] {
            let server = Server::start();
            let mut module = Module::new(HBC.to_vec(), "test.network", MODULE_GRANTS);
            module.set_budget_ms(f64::INFINITY);
            let mixed = exact_data::Mixed::new(
                module.placed(js_place),
                exact_data::Placed::new(QuietWithSecret, rust_place),
                &[source_name],
                &["rustOnly"],
            )
            .unwrap();
            let data = exact_data_host::Storage::new(mixed);
            let component = format!(
                "component App\n  resource feed = {source_name}(\"ORIGIN\") as shape Result\n  view\n    text feed.text\n"
            );
            let (mut r, executor) = boot_source(&server, &component, data);
            r.data().activate().unwrap();
            r.data_ready().unwrap();
            let mut parked = std::collections::BTreeMap::new();
            let peer = std::thread::spawn(move || {
                let arrivals = server.take(2);
                for mut a in arrivals {
                    let body = if a.path == path_a {
                        r#"{"value":"ma"}"#
                    } else {
                        assert_eq!(a.path, path_b);
                        r#"{"value":"mb"}"#
                    };
                    head(&mut a, body);
                    finish(a, body);
                }
            });
            pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
            peer.join().unwrap();
            assert!(
                r.failed_resources().is_empty(),
                "mixed {source_name} ({js_place:?}, {rust_place:?}): {:?}",
                r.failed_resources()
            );
            assert_eq!(
                r.resource("feed"),
                Some(&result(expected_text, expected_order)),
                "mixed {source_name} ({js_place:?}, {rust_place:?})"
            );
            assert_eq!(r.store().get("seen"), Some("ma+mb"));
        }
    }
}

#[test]
fn timed_json_before_and_after_fetch_keeps_store_and_exact_host() {
    for before in [false, true] {
        let server = Server::start();
        let (mut r, executor) = boot_with_token(
            &server,
            &format!(
                "component App\n  resource feed = timedJson(\"ORIGIN\", {before}) as shape Result\n  view\n    text feed.text\n"
            ),
        );
        let mut parked = std::collections::BTreeMap::new();
        submit_parked(&mut r, &executor, &mut parked);
        let mut arrival = server.take(1).remove(0);
        let body = r#"{"value":"tj"}"#;
        if before {
            // Timer fires BEFORE response headers arrive!
            r.advance(50.).unwrap();
            submit_parked(&mut r, &executor, &mut parked);
            head(&mut arrival, body);
            finish(arrival, body);
        } else {
            // Timer fires DURING body pull!
            head(&mut arrival, body);
            pump_until_body_pull(&mut r, &executor, &mut parked, Some("feed"));
            r.advance(50.).unwrap();
            submit_parked(&mut r, &executor, &mut parked);
            finish(arrival, body);
        }
        pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
        assert!(
            r.failed_resources().is_empty(),
            "before={before}: {:?}",
            r.failed_resources()
        );
        assert_eq!(
            r.resource("feed"),
            Some(&result("tj|tok-1|native", "timedJson")),
            "before={before}"
        );
        assert_eq!(r.store().get("seen"), Some("tj"));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn apple_executor_concurrent_prospre_shape_loads_on_main_and_worker_with_http_cache() {
    for placement in [Placement::Main, Placement::Worker] {
        let server = Server::start();
        let mut module = Module::new(HBC.to_vec(), "test.network", MODULE_GRANTS);
        module.set_budget_ms(f64::INFINITY);
        let data = exact_data_host::Storage::new(module.placed(placement));
        let src = format!(
            "{SHAPE}{}",
            r#"
component App
  state day = "2026-12-09"
  state cacheKey = "diary_cache"
  resource diary = prospreLoad("ORIGIN", day, cacheKey) as shape Result
  resource plan = prospreLoad("ORIGIN", "plan", "plan_cache") as shape Result
  action rereadCached
    cacheKey = "seen"
  view
    column
      text diary.text
      text plan.text
"#
            .replace("ORIGIN", &server.origin())
        );
        let mut r = Runner::boot_stored(
            contract::compile(&src).unwrap(),
            data,
            Kernel::with_monospace(),
            vec![("token".into(), "tok-1".into())],
            Default::default(),
            "/",
        )
        .unwrap();
        r.data().activate().unwrap();
        r.data_ready().unwrap();
        let executor = Executor::apple(MODULE_GRANTS);
        let mut parked = std::collections::BTreeMap::new();
        let padding = "x".repeat(60_000);
        let diary_body = format!(r#"{{"value":"diary-ok","pad":"{padding}"}}"#);
        let plan_body = format!(r#"{{"value":"plan-ok","pad":"{padding}"}}"#);
        let (diary_body_clone, plan_body_clone) = (diary_body.clone(), plan_body.clone());
        let peer = std::thread::spawn(move || {
            let mut handles = Vec::new();
            for _ in 0..2 {
                let mut a = server.take(1).remove(0);
                let body = if a.path == "2026-12-09" {
                    diary_body_clone.clone()
                } else {
                    plan_body_clone.clone()
                };
                handles.push(std::thread::spawn(move || {
                    write!(
                        a.stream,
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nCache-Control: max-age=60\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .unwrap();
                    for chunk in body.as_bytes().chunks(16_384) {
                        a.stream.write_all(chunk).unwrap();
                        a.stream.flush().unwrap();
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    a.stream.shutdown(Shutdown::Write).unwrap();
                }));
            }
            for h in handles {
                h.join().unwrap();
            }
        });
        pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
        peer.join().unwrap();
        assert!(
            r.failed_resources().is_empty(),
            "placement={placement:?}: {:?}",
            r.failed_resources()
        );
        assert_eq!(
            r.resource("diary"),
            Some(&result("diary-ok|tok-1|native", "diary_cache")),
            "placement={placement:?}"
        );
        assert_eq!(
            r.resource("plan"),
            Some(&result("plan-ok|tok-1|native", "plan_cache")),
            "placement={placement:?}"
        );
        assert_eq!(r.store().get("diary_cache"), Some(diary_body.as_str()));
        assert_eq!(r.store().get("plan_cache"), Some(plan_body.as_str()));
        // Re-asking `diary` with a different cacheKey (not a forced `refresh`) fetches the
        // same URL + Authorization header, hitting the HTTP cache (`Cache-Control: max-age=60`)
        // with no second server round-trip while keeping store and `exactHost()`.
        r.act("rereadCached", vec![]).unwrap();
        pump_until(&mut r, &executor, &mut parked, |r| !r.has_pending());
        assert!(
            r.failed_resources().is_empty(),
            "cache hit placement={placement:?}: {:?}",
            r.failed_resources()
        );
        assert_eq!(
            r.resource("diary"),
            Some(&result("diary-ok|tok-1|native", "seen")),
            "cache hit placement={placement:?}"
        );
        assert_eq!(r.store().get("seen"), Some(diary_body.as_str()));
    }
}

#[test]
fn a_tool_handler_under_storage_reads_a_streamed_get_body_and_keeps_store_and_host() {
    use exact_runner::{RequestClass, RequestOut, Store};

    struct QuietWithSecret;
    impl DataSource for QuietWithSecret {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn app_id(&self) -> &str {
            "test.network"
        }
        fn grants(&self) -> &str {
            "secret.keep token\n"
        }
    }

    fn drive_tool<D: DataSource>(label: &str, mut data: D) {
        let server = Server::start();
        data.activate().unwrap();
        let mut store = Store::new(MODULE_GRANTS, [("token".into(), b"tok-1".to_vec())]);
        let executor = Executor::start(MODULE_GRANTS);
        let source = "tool:fetchJson";
        let args = [Value::str(&format!(
            r#"{{"origin":"{}","path":"tool-json"}}"#,
            server.origin()
        ))];
        let body = r#"{"value":"tool-ok"}"#;
        let peer = std::thread::spawn(move || {
            let mut arrival = server.take(1).remove(0);
            assert_eq!(arrival.path, "tool-json");
            head(&mut arrival, body);
            finish(arrival, body);
        });
        let mut answer = data.answer(&mut store, source, &args).unwrap();
        let mut ticket = 1u64;
        let until = Instant::now() + LIMIT;
        let value = loop {
            match answer {
                exact_runner::Answer::Now(v) => break v,
                exact_runner::Answer::Later(request) => {
                    // Simulate an unrelated resource commit triggering `forgotten(&store, &[])`
                    // while this untargeted tool's continuation is still pending.
                    data.forgotten(&store, &[]);
                    let fetch = request.fetch;
                    let continuation = request.continuation;
                    let work = continuation.map(|t| match data.dispatch(t, &store) {
                        Dispatch::Run(w) => w,
                        Dispatch::Missing => {
                            panic!("{label}: tool continuation {t} dispatch returned Missing")
                        }
                        Dispatch::Held => {
                            panic!("{label}: tool continuation {t} dispatch returned Held")
                        }
                        Dispatch::Again => {
                            panic!("{label}: tool continuation {t} dispatch returned Again")
                        }
                        _ => panic!("{label}: tool continuation {t} returned unexpected variant"),
                    });
                    // Second `forgotten` after dispatch (while waiting on the reply).
                    data.forgotten(&store, &[]);
                    let out = RequestOut {
                        completion: None,
                        class: RequestClass::Ordered,
                        ticket,
                        target: "tool".into(),
                        request,
                        forced: false,
                    };
                    ticket += 1;
                    executor.run(out, work).unwrap();
                    let outcome = loop {
                        if let Some((_, outcome, _)) = executor.drain().into_iter().next() {
                            break outcome;
                        }
                        assert!(Instant::now() < until, "{label}: tool request timed out");
                        executor.wait(until);
                    };
                    answer = data
                        .parse_tool(fetch, continuation, &mut store, source, &args, outcome)
                        .unwrap();
                }
            }
        };
        peer.join().unwrap();
        assert_eq!(
            value.as_str(),
            Some(r#"{"value":"tool-ok","token":"tok-1","host":"native"}"#),
            "{label}"
        );
        assert_eq!(store.get("seen"), Some("tool-ok"), "{label}");
    }

    let make_module = || {
        let mut m = Module::loaded(HBC.to_vec(), "test.network", MODULE_GRANTS).unwrap();
        m.set_budget_ms(f64::INFINITY);
        m
    };
    drive_tool(
        "storage(main)",
        exact_data_host::Storage::new(make_module()),
    );
    drive_tool(
        "storage(worker)",
        exact_data_host::Storage::new(make_module().placed(Placement::Worker)),
    );
    for (label, js_place, rust_place) in [
        (
            "storage(mixed main+worker)",
            Placement::Main,
            Placement::Worker,
        ),
        (
            "storage(mixed worker+main)",
            Placement::Worker,
            Placement::Main,
        ),
    ] {
        let mixed = exact_data::Mixed::new(
            make_module().placed(js_place),
            exact_data::Placed::new(QuietWithSecret, rust_place),
            &["tool:fetchJson"],
            &["rustOnly"],
        )
        .unwrap();
        drive_tool(label, exact_data_host::Storage::new(mixed));
    }
}
