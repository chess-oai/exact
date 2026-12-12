//! A store reader that failed is asked again when a reply's turn writes the
//! store, as a browser's continuation writes it outside every commit (LLP
//! 1146 §2.3). A write an action makes in its commit leaves the failure
//! standing, on every host.
use exact_kernel::Kernel;
use exact_plan::Value;
use exact_runner::{Answer, DataError, DataSource, Outcome, Request, Response, Runner, Store};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const SOURCE: &str = r##"shape Row
  n: number
shape Done
  ok: bool
component App
  state pokes = 0
  resource reader = reader() as shape Row
  mutation forgot as shape Done
  mutation wrote as shape Done
  mutation fetched as shape Done
  mutation posted as shape Done
  mutation settled as shape Done
  mutation stamped as shape Done
  mutation refused as shape Done
  mutation repeated as shape Done
  mutation dispatched as shape Done
  mutation tainted as shape Done
  action forget
    send forgot = forget()
  action write
    send wrote = write()
  action fetch
    send fetched = fetch()
  action post
    send posted = post()
  action settle
    send settled = settle()
  action stamp
    send stamped = stamp()
  action refuse
    send refused = refuse()
  action repeat
    send repeated = repeat()
  action dispatch
    send dispatched = dispatch()
  action taint
    send tainted = taint()
  action poke
    pokes = pokes + 1
  view
    text `${reader.n} ${pokes}`
"##;

/// `reader` asks with a GET and answers what the store keeps under `k` when
/// the reply lands, failing without it; `forget` and `write` change `k` in
/// their commit, and `fetch` and `post` in their reply's turn, `post`'s reply
/// answering outside its shape so that its commit is refused. `settle` writes
/// `k` past its first `await`, in the commit that asks it, and so does
/// `refuse`, which then refuses that commit, and `repeat`, which writes the
/// same value before that `await` too; `stamp`'s reply's turn stands for
/// a first turn run at dispatch, writing `k` before its first `await`, which
/// it says falls at its end; `dispatch`'s writes `j` before that `await` and
/// `k` past it, then refuses its commit. `taint` writes `j` before its first
/// `await` and, past it, `k` from what it reads of `j`, then refuses its
/// commit.
struct Source {
    asks: Arc<AtomicUsize>,
}

impl DataSource for Source {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
    ) -> Result<Answer, DataError> {
        let unavailable = |e| DataError::Unavailable(format!("{e:?}"));
        let done = || Value::record(vec![Value::Bool(true)]);
        match source {
            "reader" => {
                self.asks.fetch_add(1, Ordering::SeqCst);
                Ok(Answer::Later(Request::get("https://example.test/reader")))
            }
            "forget" => store
                .forget("k")
                .map(|_| Answer::Now(done()))
                .map_err(unavailable),
            "write" => store
                .set("k", "2")
                .map(|_| Answer::Now(done()))
                .map_err(unavailable),
            "settle" => {
                store.continue_answer();
                store.set("k", "5").map_err(unavailable)?;
                Ok(Answer::Now(done()))
            }
            "refuse" => {
                store.continue_answer();
                store.set("k", "7").map_err(unavailable)?;
                Err(DataError::UnknownSource("refused".into()))
            }
            "repeat" => {
                store.set("k", "10").map_err(unavailable)?;
                store.continue_answer();
                store.set("k", "10").map_err(unavailable)?;
                Err(DataError::UnknownSource("refused".into()))
            }
            "taint" => {
                store.set("j", "11").map_err(unavailable)?;
                store.continue_answer();
                let j = store.get("j").unwrap_or("0").to_string();
                store.set("k", &j).map_err(unavailable)?;
                Err(DataError::UnknownSource("refused".into()))
            }
            "dispatch" => Ok(Answer::Later(Request::get("https://example.test/dispatch"))),
            "fetch" => Ok(Answer::Later(Request::get("https://example.test/fetch"))),
            "stamp" => Ok(Answer::Later(Request::get("https://example.test/stamp"))),
            "post" => Ok(Answer::Later(Request::post_json(
                "https://example.test/post",
                "{}",
            ))),
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }

    fn parse(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        let unavailable = |e| DataError::Unavailable(format!("{e:?}"));
        if source == "fetch" {
            store.set("k", "3").map_err(unavailable)?;
            return Ok(Answer::Now(Value::record(vec![Value::Bool(true)])));
        }
        if source == "stamp" {
            store.set("k", "6").map_err(unavailable)?;
            store.continue_answer();
            return Ok(Answer::Now(Value::record(vec![Value::Bool(true)])));
        }
        if source == "post" {
            store.set("k", "4").map_err(unavailable)?;
            return Ok(Answer::Now(Value::str("outside its shape")));
        }
        if source == "dispatch" {
            store.set("j", "8").map_err(unavailable)?;
            store.continue_answer();
            store.set("k", "9").map_err(unavailable)?;
            return Err(DataError::UnknownSource("refused".into()));
        }
        let n = (store.get("k")).ok_or_else(|| DataError::Unavailable("nothing kept".into()))?;
        Ok(Answer::Now(Value::record(vec![Value::Number(
            n.parse().unwrap(),
        )])))
    }

    fn grants(&self) -> &str {
        "secret.keep k\nsecret.keep j"
    }
}

/// Answers each request out, and says how many there were.
fn reply(r: &mut Runner<Source>) -> usize {
    let tickets: Vec<u64> = r.take_requests().iter().map(|o| o.ticket).collect();
    for &ticket in &tickets {
        let body = b"{}".to_vec();
        let reply = Outcome::Response(Response {
            status: 200,
            headers: Vec::new(),
            body,
        });
        let _ = r.fulfill(ticket, reply);
    }
    tickets.len()
}

/// Boots on `SOURCE` with `k` kept as 1.
fn stored(source: Source) -> Runner<Source> {
    let plan = contract::compile(SOURCE).unwrap();
    let snapshot = vec![("k".to_string(), b"1".to_vec())];
    let kernel = Kernel::with_monospace();
    Runner::boot_stored(plan, source, kernel, snapshot, Default::default(), "/").unwrap()
}

#[test]
fn a_failed_store_reader_is_asked_again_when_a_reply_writes_the_store() {
    let asks = Arc::new(AtomicUsize::new(0));
    let source = Source { asks: asks.clone() };
    let plan = contract::compile(SOURCE).unwrap();
    let snapshot = vec![("k".to_string(), b"1".to_vec())];
    let kernel = Kernel::with_monospace();
    let mut r =
        Runner::boot_stored(plan, source, kernel, snapshot, Default::default(), "/").unwrap();
    reply(&mut r);
    assert_eq!(r.resource("reader"), Some(&row(1.0)));
    r.act("forget", vec![]).unwrap();
    assert_eq!(reply(&mut r), 1, "a reader that stood is asked again");
    assert_eq!(r.failed_resources().len(), 1, "it fails without `k`");
    let failed = asks.load(Ordering::SeqCst);
    r.act("poke", vec![]).unwrap();
    r.act("write", vec![]).unwrap();
    assert_eq!(
        reply(&mut r),
        0,
        "an action's write leaves the failure standing"
    );
    assert_eq!(asks.load(Ordering::SeqCst), failed);
    r.act("fetch", vec![]).unwrap();
    assert_eq!(reply(&mut r), 1, "`fetch`'s GET");
    assert_eq!(reply(&mut r), 1, "its reply's write asks the reader again");
    assert!(
        r.failed_resources().is_empty(),
        "{:?}",
        r.failed_resources()
    );
    assert_eq!(r.resource("reader"), Some(&row(3.0)));
}

fn row(n: f64) -> Value {
    Value::record(vec![Value::Number(n)])
}

/// A reply with effects whose commit is refused keeps what its turn wrote
/// (LLP 1146 §2.3), and that write asks a failed store reader again too.
#[test]
fn a_refused_reply_s_kept_write_asks_a_failed_store_reader_again() {
    let source = Source {
        asks: Arc::new(AtomicUsize::new(0)),
    };
    let plan = contract::compile(SOURCE).unwrap();
    let snapshot = vec![("k".to_string(), b"1".to_vec())];
    let kernel = Kernel::with_monospace();
    let mut r =
        Runner::boot_stored(plan, source, kernel, snapshot, Default::default(), "/").unwrap();
    reply(&mut r);
    r.act("forget", vec![]).unwrap();
    reply(&mut r);
    assert_eq!(r.failed_resources().len(), 1, "it fails without `k`");
    r.act("post", vec![]).unwrap();
    assert_eq!(reply(&mut r), 1, "`post`'s POST");
    assert_eq!(reply(&mut r), 1, "its kept write asks the reader again");
    assert_eq!(r.resource("reader"), Some(&row(4.0)));
}

/// What an answer's first turn writes past its first `await` asks a failed
/// store reader again, as a browser's continuation does after the commit.
/// What it writes before that `await` is the asking commit's, which leaves the
/// failure standing, whether the turn runs in that commit or at dispatch.
#[test]
fn only_a_first_turn_s_write_past_its_first_await_asks_a_failed_reader_again() {
    let source = Source {
        asks: Arc::new(AtomicUsize::new(0)),
    };
    let mut r = stored(source);
    reply(&mut r);
    r.act("forget", vec![]).unwrap();
    reply(&mut r);
    assert_eq!(r.failed_resources().len(), 1, "it fails without `k`");
    r.act("stamp", vec![]).unwrap();
    assert_eq!(reply(&mut r), 1, "`stamp`'s GET");
    assert_eq!(reply(&mut r), 0, "a write before the first `await`");
    assert_eq!(r.store().get("k"), Some("6"));
    r.act("settle", vec![]).unwrap();
    assert_eq!(reply(&mut r), 1, "a write past the first `await`");
    assert!(r.failed_resources().is_empty());
    assert_eq!(r.resource("reader"), Some(&row(5.0)));
}

/// What a first turn writes past its answer's first `await` stands when the
/// commit that lands it is refused, as a browser writes it outside every
/// commit, the value the commit held for the name included, and asks the
/// readers of the name again, a failed one too: in the commit that asked, or
/// in its reply's, where what it wrote before that `await` goes. The readers
/// are asked in a commit due at once, or in the commit that follows a refused
/// reply.
#[test]
fn a_first_turn_s_write_past_its_first_await_stands_when_its_commit_is_refused() {
    for failed in [true, false] {
        for (action, kept) in [("refuse", 7.0), ("repeat", 10.0), ("dispatch", 9.0)] {
            let case = format!("{action}, failed: {failed}");
            let source = Source {
                asks: Arc::new(AtomicUsize::new(0)),
            };
            let mut r = stored(source);
            reply(&mut r);
            if failed {
                r.act("forget", vec![]).unwrap();
                reply(&mut r);
                assert_eq!(r.failed_resources().len(), 1, "it fails without `k`");
            }
            r.take_store_writes();
            let refused = r.act(action, vec![]);
            if action == "dispatch" {
                refused.unwrap();
                assert_eq!(reply(&mut r), 1, "`dispatch`'s GET");
            } else {
                assert!(refused.is_err(), "{case}: its commit is refused");
                let due = r.timer_due_ms().expect("the readers are owed a commit");
                r.advance(due).unwrap();
            }
            assert_eq!(r.timer_due_ms(), None, "{case}: one commit was owed");
            let written: Vec<_> = (r.take_store_writes().into_iter())
                .map(|w| (w.name, w.value))
                .collect();
            let value = format!("{kept}").into_bytes();
            assert_eq!(written, [("k".to_string(), Some(value))], "{case}");
            assert_eq!(reply(&mut r), 1, "{case}: the reader is asked again");
            assert!(r.failed_resources().is_empty(), "{case}");
            assert_eq!(r.resource("reader"), Some(&row(kept)), "{case}");
        }
    }
}

/// A peer's notification that changes nothing makes no settlement, so the
/// commit a refused commit's kept write owes its readers stays due.
#[test]
fn a_peer_s_unchanged_store_leaves_the_owed_commit_due() {
    let source = Source {
        asks: Arc::new(AtomicUsize::new(0)),
    };
    let mut r = stored(source);
    reply(&mut r);
    assert!(r.act("refuse", vec![]).is_err());
    let due = r.timer_due_ms().expect("the reader is owed a commit");
    let snapshot = vec![("k".to_string(), b"7".to_vec())];
    let changed = r.store_changed(snapshot, exact_plan::PersistScope::App, None);
    assert!(changed.unwrap().is_none(), "nothing changed");
    assert_eq!(r.timer_due_ms(), Some(due));
    r.advance(due).unwrap();
    assert_eq!(reply(&mut r), 1, "the reader is asked again");
    assert_eq!(r.resource("reader"), Some(&row(7.0)));
}

/// Natively a first turn runs past an `await` of a settled promise inside
/// the commit that asked, where a browser runs it after that commit: what it
/// reads there of the commit's own writes a refusal of the commit undoes, so
/// what it then wrote from them is lost with the commit, never made again.
#[test]
fn a_write_from_what_the_refused_commit_wrote_is_lost_with_it() {
    let source = Source {
        asks: Arc::new(AtomicUsize::new(0)),
    };
    let mut r = stored(source);
    reply(&mut r);
    r.take_store_writes();
    assert!(r.act("taint", vec![]).is_err());
    assert_eq!((r.store().get("j"), r.store().get("k")), (None, Some("1")));
    assert!(r.take_store_writes().is_empty());
    assert_eq!(r.timer_due_ms(), None, "nothing moved");
    assert_eq!(r.resource("reader"), Some(&row(1.0)));
}

/// `refused` asks with a GET and writes `mark` as `Write` says; `marked`
/// reads `mark` in its first turn.
const MARK: &str = r##"shape Row
  n: number
component App
  resource refused = refused() as shape Row
  resource marked = marked() as shape Row
  view
    text `${marked.n}`
"##;

/// What `refused` writes, and in which turn: `mark` one more than it read, in
/// the first turn of its reply, or in its answer, the turn that asks, which
/// may then go over its budget; a removal of `mark`, which it never had, in
/// the first turn of its reply; or, there, only what a lease on `mark` read,
/// nothing, which is not the answer's write; or nothing as it first asks,
/// going over its budget, then `mark` one more past its answer's first
/// `await` as it is asked again, refusing that commit.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Write {
    Reply,
    Ask,
    AskOver,
    Forget,
    Sync,
    Reask,
}

/// `refused`'s reply: whether each turn of it continues an answer, as each
/// turn the TypeScript executor resumes does and a Rust `parse` does not; how
/// many turns ask with another GET before the last; and how the last ends.
struct Mark {
    continues: bool,
    yields: usize,
    end: fn() -> DataError,
    write: Write,
    turns: usize,
    asks: usize,
    marked_asks: usize,
}

fn increment(store: &mut Store) -> Result<(), DataError> {
    let n: u32 = store.get("mark").map_or(0, |n| n.parse().unwrap());
    Ok(store.set("mark", &(n + 1).to_string())?)
}

impl DataSource for Mark {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
    ) -> Result<Answer, DataError> {
        match source {
            "refused" => {
                self.asks += 1;
                if self.write == Write::Reask {
                    if self.asks == 1 {
                        return Err(overrun());
                    }
                    store.continue_answer();
                    increment(store)?;
                    return Err(DataError::UnknownSource("refused".into()));
                }
                if matches!(self.write, Write::Ask | Write::AskOver) {
                    increment(store)?;
                }
                if self.write == Write::AskOver {
                    return Err(overrun());
                }
                Ok(Answer::Later(Request::get("https://example.test/refused")))
            }
            "marked" => {
                self.marked_asks += 1;
                let n = store.get("mark").map_or(0.0, |n| n.parse().unwrap());
                Ok(Answer::Now(row(n)))
            }
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }

    fn parse(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        assert_eq!(source, "refused");
        if self.continues {
            store.stand_writes();
        }
        self.turns += 1;
        match (self.turns, self.write) {
            (1, Write::Reply) => increment(store)?,
            (1, Write::Forget) => store.forget("mark")?,
            (1, Write::Sync) => store.sync_leased("mark", None)?,
            _ => {}
        }
        if self.turns <= self.yields {
            return Ok(Answer::Later(Request::get("https://example.test/again")));
        }
        Err((self.end)())
    }

    fn grants(&self) -> &str {
        "secret.keep mark"
    }
}

fn mark(continues: bool, yields: usize, end: fn() -> DataError, write: Write) -> Runner<Mark> {
    let source = Mark {
        continues,
        yields,
        end,
        write,
        turns: 0,
        asks: 0,
        marked_asks: 0,
    };
    let plan = contract::compile(MARK).unwrap();
    let kernel = Kernel::with_monospace();
    Runner::boot(plan, source, kernel, Default::default(), "/").unwrap()
}

/// `refused`'s request in flight answers 403.
fn forbid(r: &mut Runner<Mark>) {
    let tickets: Vec<u64> = r.take_requests().iter().map(|o| o.ticket).collect();
    let [ticket] = tickets[..] else {
        panic!("one request, `refused`'s GET: {tickets:?}");
    };
    let reply = Outcome::Response(Response {
        status: 403,
        headers: Vec::new(),
        body: Vec::new(),
    });
    r.fulfill(ticket, reply).unwrap();
}

/// What a turn that continues an answer writes before the answer fails
/// stands, whatever the request (LLP 1146 §2.3), as on the web: the host
/// keeps it, and a reader of the name is asked again. A Rust `parse`'s write
/// goes with the commit its failure refuses (LLP 1018 D1).
#[test]
fn a_continued_answer_s_write_stands_when_it_fails_and_asks_its_readers_again() {
    for continues in [true, false] {
        let unavailable = || DataError::Unavailable("refused".into());
        let mut r = mark(continues, 0, unavailable, Write::Reply);
        assert_eq!(r.resource("marked"), Some(&row(0.0)));
        forbid(&mut r);
        let failed = r.failed_resources();
        assert!(
            matches!(failed[..], [("refused", why)] if why.contains("refused")),
            "{failed:?}"
        );
        let writes: Vec<_> = (r.take_store_writes().into_iter())
            .map(|w| (w.name, w.value))
            .collect();
        let (kept, n, asks) = match continues {
            true => (vec![("mark".to_string(), Some(b"1".to_vec()))], 1.0, 2),
            false => (Vec::new(), 0.0, 1),
        };
        assert_eq!(writes, kept, "continues: {continues}");
        assert_eq!(
            r.resource("marked"),
            Some(&row(n)),
            "continues: {continues}"
        );
        assert_eq!(r.data().marked_asks, asks, "continues: {continues}");
    }
}

fn overrun() -> DataError {
    DataError::Overrun("`refused` took 180.0 ms of its own (CPU) time".into())
}

/// A resource whose turn went over its budget is asked again only when no
/// turn of its answer left a write standing, which asking again would make
/// twice. The write of a turn that continues an answer stands, a removal of
/// an absent name included; so does an earlier turn's once its commit stood,
/// the asking turn's among them, whose own overrun leaves that commit
/// standing. A Rust `parse`'s write goes with the commit its overrun refuses,
/// and the resource is asked again, as is one whose lease only read.
#[test]
fn a_turn_over_its_budget_is_not_asked_again_once_its_answer_s_write_stands() {
    for (continues, yields, write, again) in [
        (true, 0, Write::Reply, false),
        (false, 1, Write::Reply, false),
        (false, 0, Write::Reply, true),
        (true, 0, Write::Forget, false),
        (false, 0, Write::Ask, false),
        (false, 0, Write::AskOver, false),
        (true, 0, Write::Sync, true),
    ] {
        let case = format!("{write:?}, continues: {continues}, yields: {yields}");
        let mut r = mark(continues, yields, overrun, write);
        if write != Write::AskOver {
            for _ in 0..=yields {
                forbid(&mut r);
            }
        }
        let mark = r.store().get("mark").map(str::to_string);
        assert_eq!(r.reask_due_ms().is_some(), again, "{case}");
        assert_eq!(r.failed_resources().is_empty(), again, "{case}");
        let kept = !again && write != Write::Forget && write != Write::Sync;
        assert_eq!(mark.as_deref(), kept.then_some("1"), "{case}");
    }
}

/// A re-ask after a turn over its budget whose answer writes past its first
/// `await`, then refuses the commit that asked, leaves that write standing:
/// the streak ends there, the resource failing, as asking a third time would
/// make the write twice.
#[test]
fn a_reask_whose_write_stands_through_its_refused_commit_ends_its_streak() {
    let mut r = mark(false, 0, overrun, Write::Reask);
    let due = r.reask_due_ms().expect("asked again after its overrun");
    assert_eq!(r.store().get("mark"), None);
    let _ = r.advance(due);
    assert_eq!(r.store().get("mark"), Some("1"));
    assert_eq!(r.reask_due_ms(), None, "no third ask");
    let failed = r.failed_resources();
    assert!(matches!(failed[..], [("refused", _)]), "{failed:?}");
    assert_eq!(r.data().asks, 2);
}

/// `read(0)` writes `mark` as it asks; `read(1)` asks with the same GET and
/// writes nothing.
const REREAD: &str = r##"shape Row
  n: number
component App
  state n = 0
  resource read = read(n) as shape Row
  action next
    n = 1
  view
    text `${read.n}`
"##;

/// Every reply to `read`'s GET goes over its budget.
struct Reread;

impl DataSource for Reread {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        assert_eq!(source, "read");
        if args == [Value::Number(0.0)] {
            store.set("mark", "1")?;
        }
        Ok(Answer::Later(Request::get("https://example.test/read")))
    }

    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        Err(overrun())
    }

    fn grants(&self) -> &str {
        "secret.keep mark"
    }
}

/// A newer ask that keeps the request in flight is the call its reply
/// answers: it is asked again after that reply's turn goes over its budget
/// when it wrote nothing, whatever the older ask wrote.
#[test]
fn a_newer_ask_keeping_the_request_is_asked_again_for_its_own_writes_only() {
    let plan = contract::compile(REREAD).unwrap();
    let mut r = Runner::boot(
        plan,
        Reread,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let tickets: Vec<u64> = r.take_requests().iter().map(|o| o.ticket).collect();
    let [ticket] = tickets[..] else {
        panic!("one request, `read`'s GET: {tickets:?}");
    };
    assert_eq!(r.store().get("mark"), Some("1"));
    r.act("next", vec![]).unwrap();
    assert!(r.take_requests().is_empty(), "the GET in flight is kept");
    let reply = Outcome::Response(Response {
        status: 200,
        headers: Vec::new(),
        body: Vec::new(),
    });
    let _ = r.fulfill(ticket, reply);
    assert!(
        r.failed_resources().is_empty(),
        "{:?}",
        r.failed_resources()
    );
    assert!(r.reask_due_ms().is_some(), "it is asked again");
}

/// `picky` answers its first ask without reading the store; asked again when
/// `ended`'s write ends, a reconciling ask, it reads `k` and fails without it.
/// `fetched`'s reply writes `k` in its turn.
const RECONCILING: &str = r##"shape Row
  n: number
shape Done
  ok: bool
component App
  resource picky = picky() as shape Row
  mutation ended as shape Done refreshes picky
  mutation fetched as shape Done
  action end
    send ended = end()
  action fetch
    send fetched = fetch()
  view
    text `${picky.n}`
"##;

struct Picky {
    asks: usize,
}

impl DataSource for Picky {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
    ) -> Result<Answer, DataError> {
        match source {
            "picky" => {
                self.asks += 1;
                if self.asks == 1 {
                    return Ok(Answer::Now(row(0.0)));
                }
                let n = (store.get("k"))
                    .ok_or_else(|| DataError::Unavailable("nothing kept".into()))?;
                Ok(Answer::Now(row(n.parse().unwrap())))
            }
            "end" => Ok(Answer::Later(Request::get("https://example.test/end"))),
            "fetch" => Ok(Answer::Later(Request::get("https://example.test/fetch"))),
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }

    fn parse(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        if source == "fetch" {
            store
                .set("k", "5")
                .map_err(|e| DataError::Unavailable(format!("{e:?}")))?;
        }
        Ok(Answer::Now(Value::record(vec![Value::Bool(true)])))
    }

    fn grants(&self) -> &str {
        "secret.keep k"
    }
}

/// A reconciling ask that reads the store and fails at once leaves a failed
/// store reader, which a reply's write asks again (LLP 1146 §2.3).
#[test]
fn a_reconciling_ask_that_read_the_store_and_failed_is_asked_again() {
    let plan = contract::compile(RECONCILING).unwrap();
    let mut r = Runner::boot(
        plan,
        Picky { asks: 0 },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(r.resource("picky"), Some(&row(0.0)));
    r.act("end", vec![]).unwrap();
    assert_eq!(reply_picky(&mut r), 1, "`end`'s request");
    assert_eq!(r.failed_resources().len(), 1, "its reconciling ask failed");
    r.act("fetch", vec![]).unwrap();
    assert_eq!(reply_picky(&mut r), 1, "`fetch`'s request");
    assert_eq!(r.resource("picky"), Some(&row(5.0)));
}

/// Answers each request out, and says how many there were.
fn reply_picky(r: &mut Runner<Picky>) -> usize {
    let tickets: Vec<u64> = r.take_requests().iter().map(|o| o.ticket).collect();
    for &ticket in &tickets {
        let reply = Outcome::Response(Response {
            status: 200,
            headers: Vec::new(),
            body: b"{}".to_vec(),
        });
        let _ = r.fulfill(ticket, reply);
    }
    tickets.len()
}

struct ForgettingReaders {
    forget_from: f64,
    asks: Vec<String>,
}

impl DataSource for ForgettingReaders {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        self.asks.push(source.into());
        let n = args[0].as_number().unwrap();
        assert_eq!(store.get("k"), None);
        if n >= self.forget_from {
            store.forget("k")?;
        }
        Ok(Answer::Now(row(n)))
    }

    fn grants(&self) -> &str {
        "secret.keep k"
    }
}

fn forgetting_readers(forget_from: f64) -> Runner<ForgettingReaders> {
    let plan = contract::compile(
        r#"shape Row
  n: number
component App
  state n = 0
  resource a = a(n) as shape Row
  resource b = b(n) as shape Row
  action bump
    n = n + 1
  view
    text `${a.n} ${b.n}`
"#,
    )
    .unwrap();
    Runner::boot(
        plan,
        ForgettingReaders {
            forget_from,
            asks: Vec::new(),
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .expect("readers that forget an absent name settle")
}

#[test]
fn readers_that_forget_an_absent_name_settle_at_boot() {
    let mut r = forgetting_readers(0.0);
    assert_eq!(r.data().asks, ["a", "b"]);
    assert_eq!(r.resource("a"), Some(&row(0.0)));
    assert_eq!(r.resource("b"), Some(&row(0.0)));
}

#[test]
fn readers_that_forget_an_absent_name_settle_after_an_action() {
    let mut r = forgetting_readers(1.0);
    assert_eq!(r.data().asks, ["a", "b"]);
    for n in [1.0, 2.0] {
        r.data().asks.clear();
        r.act("bump", vec![]).expect("the action stands");
        assert_eq!(r.slot("n"), Some(&Value::Number(n)));
        assert_eq!(r.resource("a"), Some(&row(n)));
        assert_eq!(r.resource("b"), Some(&row(n)));
        assert_eq!(r.data().asks, ["a", "b"]);
    }
}
