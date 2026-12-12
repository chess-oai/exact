//! Full-evaluation parity and scaling tests for incremental keyed-family
//! settlement: item-branching waiting dependencies and per-argument waiting
//! order, departing stale store readers, router refusals in family expressions,
//! selective store-key invalidation, structurally shared secret-reader
//! indexing, live keyed upload authority joins, and lazy list preservation
//! across `Map`/`Filter`/`Record` index expressions.

use super::scale_tests::{reset_work, take_work};
use super::*;
use crate::{Answer, DataError, Outcome, Request, Response, Store};
use exact_kernel::Kernel;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn ok_resp(body: &str) -> Outcome {
    Outcome::Response(Response {
        status: 200,
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
    })
}

fn boot_pair<D: DataSource + Clone>(src: &str, source: D) -> (Runner<D>, Runner<D>) {
    let plan = contract::compile(src).unwrap();
    let fast = Runner::boot(
        plan.clone(),
        source.clone(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan,
        source,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);
    (fast, full)
}

#[derive(Clone, Default)]
struct ItemBranchWaitSource {
    seen: Rc<RefCell<Vec<String>>>,
    refuse_stale: bool,
}

impl DataSource for ItemBranchWaitSource {
    fn grants(&self) -> &str {
        "secret.keep tag\n"
    }

    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        match source {
            "plain" => Ok(Answer::Now(Value::str("p"))),
            "write_store" => {
                let trigger = args.first().and_then(Value::as_number).unwrap_or(0.0) as i64;
                if trigger > 0 {
                    let _ = store.set("tag", "new");
                    Ok(Answer::Now(Value::str("w1")))
                } else {
                    Ok(Answer::Now(Value::str("w0")))
                }
            }
            "item" => {
                let dep = args.first().and_then(Value::as_str).unwrap_or("");
                let idx = args.get(1).and_then(Value::as_number).unwrap_or(0.0) as i64;
                if idx == 1 {
                    let tag = store.get("tag").unwrap_or("old");
                    Ok(Answer::Now(Value::str(tag)))
                } else {
                    Ok(Answer::Now(Value::str(dep)))
                }
            }
            "observe" => {
                let joined = match args.first() {
                    Some(Value::List(items)) => items
                        .iter()
                        .map(|v| v.as_str().unwrap_or(""))
                        .collect::<Vec<_>>()
                        .join(","),
                    _ => String::new(),
                };
                self.seen.borrow_mut().push(joined.clone());
                if self.refuse_stale && joined == "w1,old" {
                    return Err(DataError::Unavailable("stale pair refused".into()));
                }
                Ok(Answer::Now(Value::str(&joined)))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

#[test]
fn item_branching_waiting_dependency_matches_full_commit_and_refusal() {
    let src = r#"component App
  state trigger = 0
  resource fam1 = item(i == 0 ? late_r : "const", i) for i in [0, 1] key=i as shape string
  resource late_r = write_store(trigger, fam2) as shape string
  resource fam2 = plain(i) for i in [0] key=i as shape string
  resource obs = observe(fam1) as shape string
  action fire
    trigger = 1
  view
    text obs
"#;
    // 1. Refusal parity: full evaluation settles key 1 before `late_r` writes
    // `"tag"`, so `obs` receives `"w1,old"` and refuses the commit. Sparse
    // settlement must refuse identically.
    let (mut fast, mut full) = boot_pair(
        src,
        ItemBranchWaitSource {
            seen: Rc::new(RefCell::new(Vec::new())),
            refuse_stale: true,
        },
    );
    let r_fast = fast.act("fire", vec![]);
    let r_full = full.act("fire", vec![]);
    assert_eq!(
        r_fast.is_err(),
        r_full.is_err(),
        "sparse must refuse commit just as full evaluation does: fast={r_fast:?} full={r_full:?}"
    );
    assert!(r_full.is_err());
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

    // 2. Observation sequence parity when `obs` does not refuse: both must see
    // `"w1,old"` in Pass 1 and `"w1,new"` in Pass 2.
    let fast_seen = Rc::new(RefCell::new(Vec::new()));
    let full_seen = Rc::new(RefCell::new(Vec::new()));
    let plan = contract::compile(src).unwrap();
    let mut fast = Runner::boot(
        plan.clone(),
        ItemBranchWaitSource {
            seen: fast_seen.clone(),
            refuse_stale: false,
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan,
        ItemBranchWaitSource {
            seen: full_seen.clone(),
            refuse_stale: false,
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);
    fast_seen.borrow_mut().clear();
    full_seen.borrow_mut().clear();
    fast.act("fire", vec![]).unwrap();
    full.act("fire", vec![]).unwrap();
    assert_eq!(*fast_seen.borrow(), *full_seen.borrow());
    assert_eq!(*full_seen.borrow(), ["w1,old", "w1,new"]);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone, Default)]
struct DepartingStoreSource;

impl DataSource for DepartingStoreSource {
    fn grants(&self) -> &str {
        "secret.keep tag\n"
    }

    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        match source {
            "reader" => {
                let tag = store.get("tag").unwrap_or("v0");
                Ok(Answer::Now(Value::str(tag)))
            }
            "writer" => {
                let keep = args.first().and_then(Value::as_bool).unwrap_or(true);
                if !keep {
                    let _ = store.set("tag", "v1");
                }
                Ok(Answer::Now(Value::Bool(keep)))
            }
            "other" => Ok(Answer::Now(Value::str("o"))),
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

#[test]
fn removing_last_key_while_writing_store_does_not_run_extra_pass() {
    let src = r#"shape Time
  utcOffset: number

component App
  state keep = true
  derive marker = keep ? 1 : 2
  resource fam1 = reader(i) for i in (keep ? [1] : []) key=i as shape string
  resource w = writer(keep) as shape bool
  resource fam2 = other(i) for i in [1, 2] key=i as shape string
  resource clock = exactTime() as shape Time
  action drop_all
    keep = false
  view
    text `${marker}:${fam1.length}:${w}:${fam2.length}:${clock.utcOffset}`
"#;
    let (mut fast, mut full) = boot_pair(src, DepartingStoreSource);
    let fast_derives_before = fast.derives_evaluated;
    let full_derives_before = full.derives_evaluated;
    let fast_seq_before = fast.writes.seq;
    let full_seq_before = full.writes.seq;

    fast.act("drop_all", vec![]).unwrap();
    full.act("drop_all", vec![]).unwrap();

    assert_eq!(
        fast.derives_evaluated - fast_derives_before,
        full.derives_evaluated - full_derives_before,
        "departing member must not trigger an extra settlement pass"
    );
    assert_eq!(
        fast.writes.seq - fast_seq_before,
        full.writes.seq - full_seq_before,
        "departing member must not re-ask exactTime in an extra pass"
    );
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone, Default)]
struct RouterArgSource;

impl DataSource for RouterArgSource {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        match source {
            "src" => {
                let p = args.first().and_then(Value::as_str).unwrap_or("");
                let d = args.get(1).and_then(Value::as_number).unwrap_or(0.0) as i64;
                Ok(Answer::Later(Request::get(&format!(
                    "https://example.test/r?p={p}&d={d}"
                ))))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }

    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        match outcome {
            Outcome::Response(resp) => Ok(Answer::Now(Value::str(
                std::str::from_utf8(&resp.body).unwrap_or(""),
            ))),
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
}

#[test]
fn router_refusal_in_keyed_family_expression_preserved_in_journal() {
    let src = r#"routes nav
  home "/"
  page_a "/a"

component App
  resource files = src(p, depth(push(nav, p))) for p in ["/a", "/missing"] key=p as shape string
  view
    text files.join(",")
"#;
    let (mut fast, mut full) = boot_pair(src, RouterArgSource);
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_eq!(fast_reqs.len(), 2);
    assert_eq!(full_reqs.len(), 2);

    let fast_before = fast
        .journal()
        .filter(|l| l.contains("router push refused"))
        .count();
    let full_before = full
        .journal()
        .filter(|l| l.contains("router push refused"))
        .count();
    assert_eq!(fast_before, full_before);

    fast.fulfill(fast_reqs[0].ticket, ok_resp("ok-a")).unwrap();
    full.fulfill(full_reqs[0].ticket, ok_resp("ok-a")).unwrap();

    let fast_after = fast
        .journal()
        .filter(|l| l.contains("router push refused"))
        .count();
    let full_after = full
        .journal()
        .filter(|l| l.contains("router push refused"))
        .count();
    assert_eq!(
        fast_after, full_after,
        "sparse runner must record the same router refusal journal entries as full evaluation"
    );
    assert_eq!(full_after, full_before + 1);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone)]
struct SelectiveStoreSource {
    ready_calls: Rc<Cell<usize>>,
    key_reader_idx: Option<i64>,
    wildcard_idx: Option<i64>,
}

impl DataSource for SelectiveStoreSource {
    fn grants(&self) -> &str {
        "secret.keep tag\nsecret.keep keys\n"
    }

    fn ready(&self) -> bool {
        self.ready_calls.set(self.ready_calls.get() + 1);
        true
    }

    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        match source {
            "item" => {
                let idx = args.first().and_then(Value::as_number).unwrap_or(0.0) as i64;
                if self.wildcard_idx == Some(idx) {
                    store.observe_any_secret_read();
                    let tag = store.get("tag").unwrap_or("t0");
                    return Ok(Answer::Later(Request::get(&format!(
                        "https://example.test/w/{idx}?tag={tag}"
                    ))));
                }
                if self.key_reader_idx == Some(idx) {
                    let k = store.get("keys").unwrap_or("k0");
                    return Ok(Answer::Later(Request::get(&format!(
                        "https://example.test/k/{idx}?k={k}"
                    ))));
                }
                let tag = store.get("tag").unwrap_or("t0");
                Ok(Answer::Later(Request::get(&format!(
                    "https://example.test/t/{idx}?tag={tag}"
                ))))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }

    fn parse(
        &mut self,
        store: &mut Store,
        _: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        let idx = args.first().and_then(Value::as_number).unwrap_or(0.0) as i64;
        match outcome {
            Outcome::Response(resp) => {
                let body = std::str::from_utf8(&resp.body).unwrap_or("");
                if let Some(val) = body.strip_prefix("write-keys:") {
                    let _ = store.set("keys", val);
                }
                Ok(Answer::Now(Value::str(&format!("{idx}:{body}"))))
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
}

#[test]
fn unrelated_store_write_keeps_o1_settlement_and_selective_invalidation() {
    // 1. Every member reads only `"tag"`; a reply writes `"keys"` across N = 12, 120, 1200.
    for n in [12usize, 120, 1_200] {
        let src = format!(
            r#"component App
  derive shown = range({n})
  resource files = item(i) for i in shown key=i as shape string
  view
    text `${{files.length}}`
"#
        );
        let plan = contract::compile(&src).unwrap();
        let ready_calls = Rc::new(Cell::new(0));
        let mut fast = Runner::boot(
            plan.clone(),
            SelectiveStoreSource {
                ready_calls: ready_calls.clone(),
                key_reader_idx: None,
                wildcard_idx: None,
            },
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let mut full = Runner::boot(
            plan,
            SelectiveStoreSource {
                ready_calls: Rc::new(Cell::new(0)),
                key_reader_idx: None,
                wildcard_idx: None,
            },
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        full.set_full_evaluation(true);
        let fast_reqs = fast.take_requests();
        let full_reqs = full.take_requests();
        assert_eq!(fast_reqs.len(), n);

        ready_calls.set(0);
        reset_work();
        let r_fast = fast
            .fulfill(fast_reqs[0].ticket, ok_resp("write-keys:v1"))
            .unwrap();
        let work = take_work();
        let calls = ready_calls.get();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "N={n}: unrelated store write must settle only the replying member"
        );
        assert!(
            calls <= 4,
            "N={n}: unrelated store write must take O(1) ready() calls, got {calls}"
        );
        let r_full = full
            .fulfill(full_reqs[0].ticket, ok_resp("write-keys:v1"))
            .unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(fast.take_requests().len(), full.take_requests().len());
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    }

    // 2. Selective member invalidation: 119 members read `"tag"`, 1 member (77)
    // reads `"keys"`. A reply writing `"keys"` settles only the replying member
    // and member 77 (2 members, O(1) ready calls), matching full evaluation.
    let src = r#"component App
  derive shown = range(120)
  resource files = item(i) for i in shown key=i as shape string
  derive first_s = match files.at(0) { case some(v) => v, case none => "" }
  derive hit_s = match files.at(77) { case some(v) => v, case none => "" }
  view
    text `${first_s}:${hit_s}`
"#;
    let plan = contract::compile(src).unwrap();
    let ready_calls = Rc::new(Cell::new(0));
    let mut fast = Runner::boot(
        plan.clone(),
        SelectiveStoreSource {
            ready_calls: ready_calls.clone(),
            key_reader_idx: Some(77),
            wildcard_idx: None,
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan,
        SelectiveStoreSource {
            ready_calls: Rc::new(Cell::new(0)),
            key_reader_idx: Some(77),
            wildcard_idx: None,
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();

    ready_calls.set(0);
    reset_work();
    let r_fast = fast
        .fulfill(fast_reqs[0].ticket, ok_resp("write-keys:v2"))
        .unwrap();
    let work = take_work();
    let calls = ready_calls.get();
    assert_eq!(
        (work.rows, work.elements, work.members),
        (0, 0, 2),
        "selective store write must settle only replying member and affected reader"
    );
    assert!(
        calls <= 6,
        "selective store write must take O(1) ready() calls, got {calls}"
    );
    let r_full = full
        .fulfill(full_reqs[0].ticket, ok_resp("write-keys:v2"))
        .unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(fast.take_requests().len(), full.take_requests().len());
    assert_eq!(fast.take_requests().len(), 0);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

    // 3. Unknown store dependency (`StoreReadSet::All`) falls back to full settlement.
    let plan = contract::compile(src).unwrap();
    let mut fast = Runner::boot(
        plan.clone(),
        SelectiveStoreSource {
            ready_calls: Rc::new(Cell::new(0)),
            key_reader_idx: None,
            wildcard_idx: Some(50),
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan,
        SelectiveStoreSource {
            ready_calls: Rc::new(Cell::new(0)),
            key_reader_idx: None,
            wildcard_idx: Some(50),
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    let r_fast = fast
        .fulfill(fast_reqs[0].ticket, ok_resp("write-keys:v3"))
        .unwrap();
    let r_full = full
        .fulfill(full_reqs[0].ticket, ok_resp("write-keys:v3"))
        .unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(fast.take_requests().len(), full.take_requests().len());
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone, Default)]
struct LazyIndexSource;

impl DataSource for LazyIndexSource {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        match source {
            "mediaPath" => {
                let idx = args.first().and_then(Value::as_number).unwrap_or(0.0) as i64;
                Ok(Answer::Later(Request::get(&format!(
                    "https://example.test/m/{idx}"
                ))))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }

    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        match outcome {
            Outcome::Response(resp) => Ok(Answer::Now(Value::str(
                std::str::from_utf8(&resp.body).unwrap_or(""),
            ))),
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
}

#[test]
fn lazy_list_preserved_across_map_filter_and_record_index_expressions() {
    let src = r#"shape BoxIdx
  i: number

component App
  state pos = 0
  derive shown = range(120)
  resource files = mediaPath(i) for i in shown key=i as shape string
  derive mapped = match files.at([pos].map(x => x).length - 1) { case some(v) => v, case none => "" }
  derive mapped_empty = match files.at([pos].filter(x => x < 0).map(x => x).length) { case some(v) => v, case none => "" }
  derive filtered = match files.at([pos].filter(x => x >= 0).length - 1) { case some(v) => v, case none => "" }
  derive boxed = match files.at(BoxIdx(i=pos).i) { case some(v) => v, case none => "" }
  derive nested = match files.at(match [pos].map(x => files.length - 1 - x).at(0) { case some(n) => n, case none => 0 }) { case some(v) => v, case none => "" }
  view
    text `${mapped}|${mapped_empty}|${filtered}|${boxed}|${nested}`
"#;
    let (mut fast, mut full) = boot_pair(src, LazyIndexSource);
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_eq!(fast_reqs.len(), 120);

    reset_work();
    let r_fast = fast.fulfill(fast_reqs[0].ticket, ok_resp("p0")).unwrap();
    let work = take_work();
    assert_eq!((work.rows, work.elements, work.members), (0, 0, 1));
    assert!(
        work.copied <= crate::held::LAZY_LIST_LEAF_CAP,
        "indexed reads through map/filter/record must not materialize the 120-element list: copied={}",
        work.copied
    );
    let r_full = full.fulfill(full_reqs[0].ticket, ok_resp("p0")).unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

    // Also answer the last element (read by `nested`).
    reset_work();
    let r_fast = fast
        .fulfill(fast_reqs[119].ticket, ok_resp("p119"))
        .unwrap();
    let work = take_work();
    assert_eq!((work.rows, work.elements, work.members), (0, 0, 1));
    assert!(
        work.copied <= crate::held::LAZY_LIST_LEAF_CAP,
        "updating last element must not materialize the 120-element list: copied={}",
        work.copied
    );
    let r_full = full
        .fulfill(full_reqs[119].ticket, ok_resp("p119"))
        .unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone)]
struct MidSweepSelectiveSource {
    ready_calls: Rc<Cell<usize>>,
    key_reader_idx: Option<i64>,
    write_secret: &'static str,
}

impl DataSource for MidSweepSelectiveSource {
    fn grants(&self) -> &str {
        "secret.keep tag\nsecret.keep keys\n"
    }

    fn ready(&self) -> bool {
        self.ready_calls.set(self.ready_calls.get() + 1);
        true
    }

    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        match source {
            "write_member" => {
                let tick = args.get(1).and_then(Value::as_number).unwrap_or(0.0) as i64;
                if tick > 0 {
                    let _ = store.set(self.write_secret, &format!("v{tick}"));
                }
                Ok(Answer::Now(Value::str(&format!("w{tick}"))))
            }
            "item" => {
                let idx = args.first().and_then(Value::as_number).unwrap_or(0.0) as i64;
                if self.key_reader_idx == Some(idx) {
                    let k = store.get("keys").unwrap_or("k0");
                    Ok(Answer::Now(Value::str(&format!("{idx}:{k}"))))
                } else {
                    let t = store.get("tag").unwrap_or("t0");
                    Ok(Answer::Now(Value::str(&format!("{idx}:{t}"))))
                }
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

#[test]
fn runtime_mid_sweep_selective_store_write_stays_o1_and_matches_full() {
    let src = r#"component App
  state tick = 0
  derive shown = range(120)
  resource writer_fam = write_member(i, tick) for i in [0] key=i as shape string
  resource files = item(i) for i in shown key=i as shape string
  derive w0 = match writer_fam.at(0) { case some(v) => v, case none => "" }
  derive f77 = match files.at(77) { case some(v) => v, case none => "" }
  action bump
    tick = tick + 1
  view
    text `${w0}:${f77}:${files.length}`
"#;
    // 1. Writer writes `"keys"` while all 120 members of `files` read only `"tag"`:
    // mid-sweep runtime write must not activate any member of `files`.
    let plan = contract::compile(src).unwrap();
    let ready_calls = Rc::new(Cell::new(0));
    let mut fast = Runner::boot(
        plan.clone(),
        MidSweepSelectiveSource {
            ready_calls: ready_calls.clone(),
            key_reader_idx: None,
            write_secret: "keys",
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan.clone(),
        MidSweepSelectiveSource {
            ready_calls: Rc::new(Cell::new(0)),
            key_reader_idx: None,
            write_secret: "keys",
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);
    ready_calls.set(0);
    reset_work();
    let r_fast = fast.act("bump", vec![]).unwrap();
    let work = take_work();
    let calls = ready_calls.get();
    assert_eq!(
        (work.elements, work.members),
        (0, 1),
        "unrelated mid-sweep runtime store write must only settle writer member (writer_fam list unchanged)"
    );
    assert!(calls <= 6, "expected O(1) ready() calls, got {calls}");
    let r_full = full.act("bump", vec![]).unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

    // 2. Writer writes `"keys"` and ONLY member 77 (row > writer_row) reads `"keys"`:
    // mid-sweep runtime write activates only member 77 in the same sweep.
    let ready_calls = Rc::new(Cell::new(0));
    let mut fast = Runner::boot(
        plan.clone(),
        MidSweepSelectiveSource {
            ready_calls: ready_calls.clone(),
            key_reader_idx: Some(77),
            write_secret: "keys",
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan,
        MidSweepSelectiveSource {
            ready_calls: Rc::new(Cell::new(0)),
            key_reader_idx: Some(77),
            write_secret: "keys",
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);
    ready_calls.set(0);
    reset_work();
    let r_fast = fast.act("bump", vec![]).unwrap();
    let work = take_work();
    let calls = ready_calls.get();
    assert_eq!(
        (work.elements, work.members),
        (0, 2),
        "selective mid-sweep runtime write must settle only writer and affected reader"
    );
    assert!(calls <= 8, "expected O(1) ready() calls, got {calls}");
    let r_full = full.act("bump", vec![]).unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone)]
struct KeyedUploadSource {
    only_first_upload: bool,
}

impl DataSource for KeyedUploadSource {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        match source {
            "uploadItem" => {
                let idx = args.first().and_then(Value::as_number).unwrap_or(0.0) as i64;
                if self.only_first_upload && idx != 0 {
                    return Ok(Answer::Now(Value::str(&format!("static-{idx}"))));
                }
                Ok(Answer::stream(
                    Request::post_json(&format!("https://example.test/up/{idx}"), "{}")
                        .upload_progress(),
                ))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }

    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        let idx = args.first().and_then(Value::as_number).unwrap_or(0.0) as i64;
        match outcome {
            Outcome::Response(resp) if resp.body == b"step1" => Ok(Answer::Later(Request::get(
                &format!("https://example.test/next/{idx}"),
            ))),
            Outcome::Response(resp) => Ok(Answer::Now(Value::str(
                std::str::from_utf8(&resp.body).unwrap_or(""),
            ))),
            Outcome::Message(_) => Ok(Answer::Now(Value::str("progress"))),
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
}

#[test]
fn pending_keyed_upload_joins_commit_authority_after_unchanged_mark() {
    let src = r#"component App
  state unrelated = 0
  resource uploads = uploadItem(i) for i in range(4) key=i as shape string
  action bump
    unrelated = unrelated + 1
  view
    text `${unrelated}:${uploads.length}`
"#;
    let (mut fast, mut full) = boot_pair(
        src,
        KeyedUploadSource {
            only_first_upload: false,
        },
    );
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_eq!(fast_reqs.len(), 4);
    assert_eq!(full_reqs.len(), 4);

    // First unrelated commit from App settles densely (`!Rc::ptr_eq` after boot enqueue)
    // and stores `settled.uploads == self.uploads.marks`.
    fast.act_from(crate::CallOrigin::App, "bump", vec![])
        .unwrap();
    full.act_from(crate::CallOrigin::App, "bump", vec![])
        .unwrap();

    // Second unrelated commit from Tool sees an unchanged `uploads.marks` pointer,
    // and must still join Tool authority into every live upload ticket.
    fast.act_from(crate::CallOrigin::Tool, "bump", vec![])
        .unwrap();
    full.act_from(crate::CallOrigin::Tool, "bump", vec![])
        .unwrap();

    assert_eq!(
        full.ticket_cause(full_reqs[0].ticket).origin(),
        crate::CallOrigin::Tool
    );
    assert_eq!(
        fast.ticket_cause(fast_reqs[0].ticket).origin(),
        crate::CallOrigin::Tool,
        "live upload ticket origin must match full evaluation after Tool commit"
    );

    let r_fast = fast.fulfill(fast_reqs[0].ticket, ok_resp("step1")).unwrap();
    let r_full = full.fulfill(full_reqs[0].ticket, ok_resp("step1")).unwrap();
    assert_eq!(r_fast, r_full);
    let fast_next = fast.take_requests();
    let full_next = full.take_requests();
    assert_eq!(fast_next.len(), 1);
    assert_eq!(full_next.len(), 1);
    assert_eq!(
        fast_next[0].request.reach.origin, full_next[0].request.reach.origin,
        "follow-up request origin must match full evaluation"
    );
    assert_eq!(fast_next[0].request.reach.origin, crate::CallOrigin::Tool);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

    // Only active uploading members settle on an unrelated commit (O(1) for 1
    // upload in a 120-member family), and once the upload finishes, unrelated
    // commits settle 0 members.
    let sparse_src = r#"component App
  state unrelated = 0
  resource uploads = uploadItem(i) for i in range(120) key=i as shape string
  action bump
    unrelated = unrelated + 1
  view
    text `${unrelated}:${uploads.length}`
"#;
    let (mut fast, mut full) = boot_pair(
        sparse_src,
        KeyedUploadSource {
            only_first_upload: true,
        },
    );
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_eq!(fast_reqs.len(), 1);
    assert_eq!(full_reqs.len(), 1);

    fast.act_from(crate::CallOrigin::App, "bump", vec![])
        .unwrap();
    full.act_from(crate::CallOrigin::App, "bump", vec![])
        .unwrap();

    reset_work();
    fast.act_from(crate::CallOrigin::Tool, "bump", vec![])
        .unwrap();
    let work = take_work();
    assert_eq!(
        (work.rows, work.elements, work.members),
        (0, 0, 1),
        "only the 1 live upload member should settle on an unrelated commit"
    );
    full.act_from(crate::CallOrigin::Tool, "bump", vec![])
        .unwrap();
    assert_eq!(
        fast.ticket_cause(fast_reqs[0].ticket).origin(),
        crate::CallOrigin::Tool
    );
    assert_eq!(
        full.ticket_cause(full_reqs[0].ticket).origin(),
        crate::CallOrigin::Tool
    );

    // Finish the upload (`step1` -> follow-up -> `done`), then confirm unrelated
    // commits return to settling 0 members.
    fast.fulfill(fast_reqs[0].ticket, ok_resp("step1")).unwrap();
    full.fulfill(full_reqs[0].ticket, ok_resp("step1")).unwrap();
    let fast_next = fast.take_requests();
    let full_next = full.take_requests();
    assert_eq!(fast_next[0].request.reach.origin, crate::CallOrigin::Tool);
    assert_eq!(full_next[0].request.reach.origin, crate::CallOrigin::Tool);
    fast.fulfill(fast_next[0].ticket, ok_resp("done")).unwrap();
    full.fulfill(full_next[0].ticket, ok_resp("done")).unwrap();
    assert!(fast.take_requests().is_empty());
    assert!(full.take_requests().is_empty());

    reset_work();
    fast.act_from(crate::CallOrigin::App, "bump", vec![])
        .unwrap();
    let work = take_work();
    assert_eq!(
        (work.rows, work.elements, work.members),
        (0, 0, 0),
        "finished upload must no longer force member settlement on unrelated commits"
    );
    full.act_from(crate::CallOrigin::App, "bump", vec![])
        .unwrap();
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone)]
struct WaitingArgOrderSource {
    ready_calls: Rc<Cell<usize>>,
}

impl DataSource for WaitingArgOrderSource {
    fn ready(&self) -> bool {
        self.ready_calls.set(self.ready_calls.get() + 1);
        true
    }

    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        match source {
            "meta" => Ok(Answer::Now(Value::str("hdr-v1"))),
            "thumbnail" => {
                let a = args.first().map(|v| format!("{v:?}")).unwrap_or_default();
                let b = args.get(1).map(|v| format!("{v:?}")).unwrap_or_default();
                Ok(Answer::Later(Request::get(&format!(
                    "https://example.test/thumb/{a}/{b}"
                ))))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }

    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        match outcome {
            Outcome::Response(resp) => Ok(Answer::Now(Value::str(
                std::str::from_utf8(&resp.body).unwrap_or(""),
            ))),
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
}

#[test]
fn unrelated_item_conditional_keeps_waiting_family_o1_across_scales() {
    for &n in &[12usize, 120, 1200] {
        let src = format!(
            r#"component App
  derive shown = range({n})
  resource thumbs = thumbnail(header, i < 0 ? 0 : i) for i in shown key=i as shape string
  resource later = meta(k) for k in [0] key=k as shape string
  derive header = match later.at(0) {{ case some(v) => v, case none => "" }}
  derive first_thumb = match thumbs.at(0) {{ case some(v) => v, case none => "" }}
  view
    text `${{header}}:${{first_thumb}}:${{thumbs.length}}`
"#
        );
        let plan = contract::compile(&src).unwrap();
        let ready_calls = Rc::new(Cell::new(0));
        let mut fast = Runner::boot(
            plan.clone(),
            WaitingArgOrderSource {
                ready_calls: ready_calls.clone(),
            },
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let fast_reqs = fast.take_requests();
        assert_eq!(fast_reqs.len(), n);

        ready_calls.set(0);
        reset_work();
        let r_fast = fast.fulfill(fast_reqs[0].ticket, ok_resp("img-0")).unwrap();
        let work = take_work();
        let calls = ready_calls.get();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "N={n}: unrelated item conditional in arg 2 must not promote family waiting on arg 1"
        );
        assert!(
            calls <= 6,
            "N={n}: expected O(1) ready() calls while waiting on header, got {calls}"
        );

        if n <= 120 {
            let mut full = Runner::boot(
                plan,
                WaitingArgOrderSource {
                    ready_calls: Rc::new(Cell::new(0)),
                },
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            full.set_full_evaluation(true);
            let full_reqs = full.take_requests();
            let r_full = full.fulfill(full_reqs[0].ticket, ok_resp("img-0")).unwrap();
            assert_eq!(r_fast, r_full);
            assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
        }
    }

    // Reversed argument order: unchanged item conditional in arg 1, waiting
    // shared header in arg 2 — arg 1 is statically Unchanged so the family
    // still waits once on arg 2 in O(1).
    let reversed_src = r#"component App
  derive shown = range(120)
  resource thumbs = thumbnail(i < 0 ? 0 : i, header) for i in shown key=i as shape string
  resource later = meta(k) for k in [0] key=k as shape string
  derive header = match later.at(0) { case some(v) => v, case none => "" }
  derive first_thumb = match thumbs.at(0) { case some(v) => v, case none => "" }
  view
    text `${header}:${first_thumb}:${thumbs.length}`
"#;
    let plan = contract::compile(reversed_src).unwrap();
    let ready_calls = Rc::new(Cell::new(0));
    let mut fast = Runner::boot(
        plan.clone(),
        WaitingArgOrderSource {
            ready_calls: ready_calls.clone(),
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan,
        WaitingArgOrderSource {
            ready_calls: Rc::new(Cell::new(0)),
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    ready_calls.set(0);
    reset_work();
    let r_fast = fast.fulfill(fast_reqs[0].ticket, ok_resp("rev-0")).unwrap();
    let work = take_work();
    let calls = ready_calls.get();
    assert_eq!((work.rows, work.elements, work.members), (0, 0, 1));
    assert!(calls <= 6, "expected O(1) ready() calls, got {calls}");
    let r_full = full.fulfill(full_reqs[0].ticket, ok_resp("rev-0")).unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone)]
struct DistinctSecretPerMemberSource {
    grants: String,
    names: Rc<Vec<String>>,
}

impl DataSource for DistinctSecretPerMemberSource {
    fn grants(&self) -> &str {
        &self.grants
    }

    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        match source {
            "media" => {
                let idx = args.first().and_then(Value::as_number).unwrap_or(0.0) as usize;
                Ok(Answer::Later(Request::get(&format!(
                    "https://example.test/sec/{idx}"
                ))))
            }
            "trigger" => {
                let tick = args.first().and_then(Value::as_number).unwrap_or(0.0) as usize;
                if tick > 0 {
                    let _ = store.set(&self.names[77], &format!("updated-{tick}"));
                }
                Ok(Answer::Now(Value::str(&format!("t{tick}"))))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }

    fn parse(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        match (source, outcome) {
            ("media", Outcome::Response(resp)) => {
                let idx = args.first().and_then(Value::as_number).unwrap_or(0.0) as usize;
                let secret = store.get(&self.names[idx]).unwrap_or("none");
                let body = std::str::from_utf8(&resp.body).unwrap_or("");
                Ok(Answer::Now(Value::str(&format!("{body}:{secret}"))))
            }
            other => panic!("unexpected parse: {other:?}"),
        }
    }
}

#[test]
fn distinct_member_secret_reads_avoid_quadratic_index_clones() {
    // Unit-check SecretReaders across 16-way radix depth boundaries (0, 16, 17, 256, 257, 1200).
    for secret_count in [0usize, 1, 16, 17, 120, 256, 257, 1200] {
        let mut readers = super::SecretReaders::empty(secret_count, 64);
        assert!(readers.is_empty());
        assert!(readers.get(0).is_none());
        if secret_count == 0 {
            continue;
        }
        let max_copies_per_insert = if secret_count <= 16 {
            16
        } else if secret_count <= 256 {
            32
        } else {
            48
        };
        let ids = [0usize, secret_count / 2, secret_count - 1];
        for (i, &id) in ids.iter().enumerate() {
            let snap = readers.clone();
            let _ = super::scale_tests::take_secret_entries_copied();
            readers.insert(id, i);
            let copied = super::scale_tests::take_secret_entries_copied();
            assert!(
                copied <= max_copies_per_insert,
                "secret_count={secret_count} id={id}: copied {copied} > {max_copies_per_insert}"
            );
            assert!(readers.contains(id, i));
            assert!(!snap.contains(id, i));
            // Re-inserting an existing (secret_id, pos) must copy nothing.
            let _snap2 = readers.clone();
            let _ = super::scale_tests::take_secret_entries_copied();
            readers.insert(id, i);
            assert_eq!(super::scale_tests::take_secret_entries_copied(), 0);
        }
    }

    let n = 120usize;
    let names: Vec<String> = (0..n)
        .map(|i| format!("secret_member_key_padding_for_47_bytes_idx_{i:04}"))
        .collect();
    assert!(names.iter().all(|s| s.len() == 47));
    let grants: String = names.iter().map(|s| format!("secret.keep {s}\n")).collect();
    let src = format!(
        r#"component App
  state tick = 0
  derive shown = range({n})
  resource writer = trigger(tick) as shape string
  resource files = media(i) for i in shown key=i as shape string
  derive f77 = match files.at(77) {{ case some(v) => v, case none => "" }}
  action bump
    tick = tick + 1
  view
    text `${{writer}}:${{f77}}:${{files.length}}`
"#
    );
    let source = DistinctSecretPerMemberSource {
        grants,
        names: Rc::new(names),
    };
    let (mut fast, mut full) = boot_pair(&src, source);
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_eq!(fast_reqs.len(), n);

    let mut total_copied = 0usize;
    for idx in 0..n {
        reset_work();
        let _ = super::scale_tests::take_secret_entries_copied();
        let r_fast = fast
            .fulfill(fast_reqs[idx].ticket, ok_resp(&format!("v{idx}")))
            .unwrap();
        let work = take_work();
        let copied = super::scale_tests::take_secret_entries_copied();
        total_copied += copied;
        assert_eq!((work.rows, work.elements, work.members), (0, 0, 1));
        assert!(
            copied <= 32,
            "idx={idx}: expected <= 32 copied secret-index slots (O(log G)), got {copied}"
        );
        let r_full = full
            .fulfill(full_reqs[idx].ticket, ok_resp(&format!("v{idx}")))
            .unwrap();
        assert_eq!(r_fast, r_full);
    }
    assert!(
        total_copied <= n * 32,
        "total secret-index slot copies {total_copied} must stay O(N log G), not O(N^2)"
    );
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

    // Writing ONLY secret #77 invalidates and re-asks ONLY member #77 in O(1).
    reset_work();
    let r_fast = fast.act("bump", vec![]).unwrap();
    let work = take_work();
    assert_eq!(
        (work.rows, work.elements, work.members),
        (0, 0, 1),
        "writing secret #77 must settle only member #77"
    );
    let r_full = full.act("bump", vec![]).unwrap();
    assert_eq!(r_fast, r_full);
    let fast_reask = fast.take_requests();
    let full_reask = full.take_requests();
    assert_eq!(fast_reask.len(), 1);
    assert_eq!(full_reask.len(), 1);
    assert_eq!(fast_reask[0].request.url, full_reask[0].request.url);
    assert_eq!(fast_reask[0].request.url, "https://example.test/sec/77");

    // Re-fulfilling member #77 (reading the same already-indexed secret #77)
    // must copy 0 secret-index entries and preserve full parity.
    reset_work();
    let _ = super::scale_tests::take_secret_entries_copied();
    let r_fast = fast
        .fulfill(fast_reask[0].ticket, ok_resp("v77-b"))
        .unwrap();
    let work = take_work();
    assert_eq!((work.rows, work.elements, work.members), (0, 0, 1));
    assert_eq!(super::scale_tests::take_secret_entries_copied(), 0);
    let r_full = full
        .fulfill(full_reask[0].ticket, ok_resp("v77-b"))
        .unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}
