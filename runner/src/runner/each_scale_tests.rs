//! Scaling and incremental-settlement parity checks for keyed resource families (#3126).

use super::*;
use crate::failure::FailureCode;
use crate::{Answer, DataError, FailureKind, Outcome, Request, RequestOut, Response, Store};
use exact_kernel::{CommitReceipt, Kernel};
use std::cell::Cell;
use std::time::{Duration, Instant};

thread_local! {
    static ROW_EXAMINATIONS: Cell<usize> = const { Cell::new(0) };
    static ELEMENTS_EVALUATED: Cell<usize> = const { Cell::new(0) };
    static MEMBERS_SETTLED: Cell<usize> = const { Cell::new(0) };
    static PUBLISH_VISITS: Cell<usize> = const { Cell::new(0) };
    static PENDING_PROBES: Cell<usize> = const { Cell::new(0) };
    static CHECKPOINT_COPIES: Cell<usize> = const { Cell::new(0) };
    static ASKS_AGAIN_SCANS: Cell<usize> = const { Cell::new(0) };
    static FAILED_ENTRIES_COPIED: Cell<usize> = const { Cell::new(0) };
    static SECRET_ENTRIES_COPIED: Cell<usize> = const { Cell::new(0) };
}

pub(in crate::runner) fn count_row() {
    ROW_EXAMINATIONS.with(|count| count.set(count.get() + 1));
}

pub(in crate::runner) fn count_element_evaluated() {
    ELEMENTS_EVALUATED.with(|count| count.set(count.get() + 1));
}

pub(in crate::runner) fn count_member_settled() {
    MEMBERS_SETTLED.with(|count| count.set(count.get() + 1));
}

pub(in crate::runner) fn count_publish_visit() {
    PUBLISH_VISITS.with(|count| count.set(count.get() + 1));
}

pub(in crate::runner) fn count_pending_probe() {
    PENDING_PROBES.with(|count| count.set(count.get() + 1));
}

pub(super) fn take_pending_probes() -> usize {
    PENDING_PROBES.with(|c| c.replace(0))
}

pub(in crate::runner) fn count_checkpoint_copy() {
    CHECKPOINT_COPIES.with(|count| count.set(count.get() + 1));
}

pub(in crate::runner) fn take_checkpoint_copies() -> usize {
    CHECKPOINT_COPIES.with(|c| c.replace(0))
}

pub(in crate::runner) fn count_asks_again_scan() {
    ASKS_AGAIN_SCANS.with(|count| count.set(count.get() + 1));
}

pub(super) fn take_asks_again_scans() -> usize {
    ASKS_AGAIN_SCANS.with(|c| c.replace(0))
}

pub(in crate::runner) fn count_failed_entries_copied(n: usize) {
    FAILED_ENTRIES_COPIED.with(|count| count.set(count.get() + n));
}

pub(super) fn take_failed_entries_copied() -> usize {
    FAILED_ENTRIES_COPIED.with(|c| c.replace(0))
}

pub(in crate::runner) fn count_secret_entries_copied(n: usize) {
    SECRET_ENTRIES_COPIED.with(|count| count.set(count.get() + n));
}

pub(super) fn take_secret_entries_copied() -> usize {
    SECRET_ENTRIES_COPIED.with(|c| c.replace(0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::runner) struct SettlementWork {
    pub(in crate::runner) rows: usize,
    pub(in crate::runner) elements: usize,
    pub(in crate::runner) members: usize,
    pub(in crate::runner) copied: usize,
    pub(in crate::runner) publish_visits: usize,
}

pub(in crate::runner) fn reset_work() {
    ROW_EXAMINATIONS.with(|c| c.set(0));
    ELEMENTS_EVALUATED.with(|c| c.set(0));
    MEMBERS_SETTLED.with(|c| c.set(0));
    PUBLISH_VISITS.with(|c| c.set(0));
    PENDING_PROBES.with(|c| c.set(0));
    CHECKPOINT_COPIES.with(|c| c.set(0));
    ASKS_AGAIN_SCANS.with(|c| c.set(0));
    FAILED_ENTRIES_COPIED.with(|c| c.set(0));
    crate::held::reset_copied_elements();
}

pub(in crate::runner) fn take_work() -> SettlementWork {
    SettlementWork {
        rows: ROW_EXAMINATIONS.with(|c| c.replace(0)),
        elements: ELEMENTS_EVALUATED.with(|c| c.replace(0)),
        members: MEMBERS_SETTLED.with(|c| c.replace(0)),
        copied: crate::held::take_copied_elements(),
        publish_visits: PUBLISH_VISITS.with(|c| c.replace(0)),
    }
}

#[derive(Clone, Default)]
struct TestSource {
    header_version: usize,
}

fn arg_text(arg: Option<&Value>) -> String {
    match arg {
        Some(Value::Number(n)) => format!("{}", *n as i64),
        Some(other) => other
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("{other:?}")),
        None => String::new(),
    }
}

impl DataSource for TestSource {
    fn grants(&self) -> &str {
        "secret.keep keys\nsecret.keep tag\n"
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
            "mediaPath" => {
                let id = arg_text(args.first());
                Ok(Answer::Later(Request::get(&format!(
                    "https://img.test/{id}"
                ))))
            }
            "parent" => {
                let id = arg_text(args.first());
                Ok(Answer::Later(Request::get(&format!(
                    "https://parent.test/{id}"
                ))))
            }
            "child" => {
                let id = arg_text(args.first());
                Ok(Answer::Later(Request::get(&format!(
                    "https://child.test/{id}"
                ))))
            }
            "tagged" => {
                let tag = arg_text(args.first());
                let id = arg_text(args.get(1));
                Ok(Answer::Later(Request::get(&format!(
                    "https://tagged.test/{tag}/{id}"
                ))))
            }
            "header" => {
                self.header_version += 1;
                Ok(Answer::Now(Value::str(&format!(
                    "h{}",
                    self.header_version
                ))))
            }
            "storeKeys" => {
                let raw = store.get("keys").unwrap_or("1,2");
                let items = raw
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(|s| Value::Number(s.parse::<f64>().expect("numeric key")))
                    .collect();
                Ok(Answer::Now(Value::list(items)))
            }
            "storeReader" => {
                let tag = store.get("tag").unwrap_or("t0").to_string();
                let id = arg_text(args.first());
                Ok(Answer::Later(Request::get(&format!(
                    "https://store.test/{tag}/{id}"
                ))))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }

    fn parse(
        &mut self,
        store: &mut Store,
        _: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        match outcome {
            Outcome::Response(resp) => {
                let text = std::str::from_utf8(&resp.body).unwrap_or("");
                if let Some(rest) = text.strip_prefix("write-keys:") {
                    store.set("keys", rest)?;
                    return Ok(Answer::Now(Value::str(rest)));
                }
                if let Some(rest) = text.strip_prefix("write-tag:") {
                    store.set("tag", rest)?;
                    return Ok(Answer::Now(Value::str(rest)));
                }
                Ok(Answer::Now(Value::str(text)))
            }
            Outcome::Failed { kind, message } => Err(DataError::Failed(
                FailureCode::of_kind(kind),
                message,
                String::new(),
            )),
            other => panic!("unexpected test outcome: {other:?}"),
        }
    }
}

fn ok_resp(body: &str) -> Outcome {
    Outcome::Response(Response {
        status: 200,
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
    })
}

fn fail_resp(message: &str) -> Outcome {
    Outcome::Failed {
        kind: FailureKind::Network,
        message: message.to_string(),
    }
}

fn boot(plan: exact_plan::Plan, source: TestSource) -> Runner<TestSource> {
    Runner::boot(
        plan,
        source,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn boot_pair(src: &str, source: TestSource) -> (Runner<TestSource>, Runner<TestSource>) {
    let plan = contract::compile(src).unwrap();
    let fast = boot(plan.clone(), source.clone());
    let mut full = boot(plan, source);
    full.set_full_evaluation(true);
    (fast, full)
}

fn request_sig(reqs: &[RequestOut]) -> Vec<(u64, String, String, String)> {
    reqs.iter()
        .map(|r| {
            (
                r.ticket,
                r.target.clone(),
                r.request.method.clone(),
                r.request.url.clone(),
            )
        })
        .collect()
}

fn assert_requests_agree(fast: &[RequestOut], full: &[RequestOut], ctx: &str) {
    assert_eq!(
        request_sig(fast),
        request_sig(full),
        "{ctx}: request list mismatch"
    );
}

fn assert_runners_agree(fast: &Runner<TestSource>, full: &Runner<TestSource>, ctx: &str) {
    assert_eq!(
        crate::agent::tree(fast),
        crate::agent::tree(full),
        "{ctx}: tree mismatch"
    );
    let declared = fast.plan.resources.len();
    for r in 0..declared {
        let (a, b) = (&fast.resources[r], &full.resources[r]);
        assert_eq!(
            (a.pending, a.current, &a.failed_args, &a.failed_why),
            (b.pending, b.current, &b.failed_args, &b.failed_why),
            "{ctx}: declared resource {r} flags"
        );
        let same_value = match (a.value.as_ref(), b.value.as_ref()) {
            (Some(x), Some(y)) => {
                Held::equivalent(x, y)
                    && crate::compare::equivalent(x.get(&fast.plan), y.get(&full.plan))
            }
            (None, None) => true,
            _ => false,
        };
        assert!(same_value, "{ctx}: declared resource {r} shown value");
        let same_answer = match (a.state.as_ref(), b.state.as_ref()) {
            (Some(x), Some(y)) => {
                Held::equivalent(&x.value, &y.value)
                    && crate::compare::equivalent(x.value.get(&fast.plan), y.value.get(&full.plan))
            }
            (None, None) => true,
            _ => false,
        };
        assert!(same_answer, "{ctx}: declared resource {r} state answer");
    }
    assert_eq!(
        fast.derives.len(),
        full.derives.len(),
        "{ctx}: derive count"
    );
    for d in 0..fast.derives.len() {
        let same = match (&fast.derives[d], &full.derives[d]) {
            (Some(a), Some(b)) => crate::compare::equivalent(a, b),
            (None, None) => true,
            _ => false,
        };
        assert!(same, "{ctx}: derive {d} mismatch");
    }
    assert_eq!(
        fast.derive_store_dependent, full.derive_store_dependent,
        "{ctx}: derive store provenance mismatch"
    );
    assert_eq!(fast.pending(), full.pending(), "{ctx}: pending tickets");
    assert_eq!(
        fast.failed_resources(),
        full.failed_resources(),
        "{ctx}: failed resources"
    );
    let fast_log: Vec<&str> = fast.journal().collect();
    let full_log: Vec<&str> = full.journal().collect();
    assert_eq!(fast_log, full_log, "{ctx}: journal mismatch");
}

fn req_id(req: &RequestOut) -> usize {
    req.request
        .url
        .strip_prefix("https://img.test/")
        .expect("mediaPath url")
        .parse()
        .expect("numeric key")
}

fn assert_delivered(
    runner: &Runner<TestSource>,
    receipt: Option<CommitReceipt>,
    slot: usize,
    expected: &str,
    ctx: &str,
) {
    assert!(receipt.is_some(), "{ctx}: reply did not commit");
    let row = &runner.resources[0];
    assert!(
        row.failed_args.is_none() && row.failed_why.is_none(),
        "{ctx}: family failed ({:?})",
        row.failed_why
    );
    let held = row.value.as_ref().expect("family value");
    assert!(
        held.decoded().is_none(),
        "{ctx}: flat family list must remain deferred until a reader demands it"
    );
    let item = held
        .list()
        .expect("family value must be backed by LazyList")
        .get(slot)
        .expect("valid family slot");
    assert_eq!(item.as_str(), Some(expected), "{ctx}: slot {slot}");
}

#[test]
fn keyed_family_scale() {
    let mut baseline_probes: Option<usize> = None;
    let mut baseline_checkpoint_copies: Option<usize> = None;
    for n in [12usize, 120, 1200] {
        let src = format!(
            r#"component App
  derive shown = range({n})
  resource files = mediaPath(i) for i in shown key=i as shape string
  derive selected = files.at(0)
  derive count = files.length
  derive head = match selected {{ case some(v) => v, case none => "" }}
  view
    column
      text `${{head}}:${{count}}`
"#
        );
        let (mut runner, mut full) = boot_pair(&src, TestSource::default());
        let reqs = runner.take_requests();
        let full_reqs = full.take_requests();
        assert_eq!(reqs.len(), n);
        assert_requests_agree(&reqs, &full_reqs, &format!("boot N={n}"));

        let mut total = Duration::ZERO;
        for idx in [0, n / 2, n - 1] {
            assert_eq!(req_id(&reqs[idx]), idx);
            let body = format!("app:/cache/t/{idx}.webp");
            let ctx = format!("scaling N={n} idx={idx}");
            reset_work();
            let start = Instant::now();
            let receipt = runner.fulfill(reqs[idx].ticket, ok_resp(&body)).unwrap();
            total += start.elapsed();
            let work = take_work();
            let probes = take_pending_probes();
            let checkpoint_copies = take_checkpoint_copies();
            assert_eq!(
                (work.rows, work.elements, work.members),
                (0, 0, 1),
                "{ctx}: single-member reply must do O(1) settlement work"
            );
            assert!(
                work.copied <= crate::held::LAZY_LIST_LEAF_CAP,
                "{ctx}: single-member reply copied {} elements (cap {})",
                work.copied,
                crate::held::LAZY_LIST_LEAF_CAP
            );
            assert!(
                work.publish_visits <= 4,
                "{ctx}: single-member reply visited {} rows during publish (expected O(1))",
                work.publish_visits
            );
            assert!(
                probes <= 16,
                "{ctx}: single-member reply made {probes} pending-ticket probes (expected O(1))"
            );
            let expected_probes = *baseline_probes.get_or_insert(probes);
            assert_eq!(
                probes, expected_probes,
                "{ctx}: pending-ticket probes must stay constant across N=12/120/1200"
            );
            assert!(
                checkpoint_copies <= 16,
                "{ctx}: single-member reply recorded {checkpoint_copies} checkpoint copies (expected O(1))"
            );
            let expected_copies = *baseline_checkpoint_copies.get_or_insert(checkpoint_copies);
            assert_eq!(
                checkpoint_copies, expected_copies,
                "{ctx}: checkpoint copies must stay constant across N=12/120/1200"
            );
            assert_delivered(&runner, receipt.clone(), idx, &body, &ctx);
            reset_work();
            let full_receipt = full.fulfill(full_reqs[idx].ticket, ok_resp(&body)).unwrap();
            let full_work = take_work();
            assert_eq!(
                full_work.elements, n,
                "{ctx}: full twin must evaluate all N elements"
            );
            assert_eq!(
                full_work.members, n,
                "{ctx}: full twin must settle all N members"
            );
            assert_eq!(receipt, full_receipt, "{ctx}: receipt mismatch");
            assert_requests_agree(&runner.take_requests(), &full.take_requests(), &ctx);
            assert_runners_agree(&runner, &full, &ctx);
        }
        eprintln!(
            "keyed_family_scale N={n}: {:.3} ms/answer (rows=0, elements=0, members=1)",
            total.as_secs_f64() * 1000.0 / 3.0,
        );
    }

    let scroll_src = r#"component App
  state top = 0
  derive shown = range(120).map(i => top * 18 + i)
  resource files = mediaPath(i) for i in shown key=i as shape string
  action scroll
    top = top + 3
  view
    list id="grid" virtualized=true height=1440 estimated-item-height=170
      for r in range(4000) key=r
        row height=170
          for c in range(18) key=c
            column width=170 height=170
              text `${r * 18 + c}`
"#;
    let mut grid = boot(
        contract::compile(scroll_src).unwrap(),
        TestSource::default(),
    );
    let initial_reqs = grid.take_requests();
    assert_eq!(initial_reqs.len(), 120, "initial scroll grid requests");
    for req in initial_reqs {
        let slot = req_id(&req);
        let body = format!("app:/cache/t/{slot}.webp");
        reset_work();
        let receipt = grid.fulfill(req.ticket, ok_resp(&body)).unwrap();
        let work = take_work();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "initial slot={slot}: expected O(1) settlement"
        );
        assert!(
            work.copied <= crate::held::LAZY_LIST_LEAF_CAP,
            "initial slot={slot}: copied {} elements (cap {})",
            work.copied,
            crate::held::LAZY_LIST_LEAF_CAP
        );
        assert!(
            work.publish_visits <= 4,
            "initial slot={slot}: visited {} rows during publish",
            work.publish_visits
        );
        assert_delivered(&grid, receipt, slot, &body, &format!("initial slot={slot}"));
    }
    let mut scroll_time = Duration::ZERO;
    let mut scroll_replies = 0usize;
    for step in 0..48usize {
        grid.act("scroll", vec![]).unwrap();
        let window_start = (step + 1) * 54;
        let reqs = grid.take_requests();
        assert_eq!(reqs.len(), 54, "step {step}: expected 54 new keys");
        for req in reqs {
            let slot = req_id(&req)
                .checked_sub(window_start)
                .expect("key in window");
            let body = format!("app:/cache/t/{scroll_replies}.webp");
            let ctx = format!("step {step} reply {scroll_replies}");
            reset_work();
            let start = Instant::now();
            let receipt = grid.fulfill(req.ticket, ok_resp(&body)).unwrap();
            scroll_time += start.elapsed();
            let work = take_work();
            assert_eq!(
                (work.rows, work.elements, work.members),
                (0, 0, 1),
                "{ctx}: scroll reply must do O(1) settlement work"
            );
            assert!(
                work.copied <= crate::held::LAZY_LIST_LEAF_CAP,
                "{ctx}: scroll reply copied {} elements (cap {})",
                work.copied,
                crate::held::LAZY_LIST_LEAF_CAP
            );
            assert!(
                work.publish_visits <= 4,
                "{ctx}: scroll reply visited {} rows during publish",
                work.publish_visits
            );
            assert_delivered(&grid, receipt, slot, &body, &ctx);
            scroll_replies += 1;
        }
    }
    assert_eq!(scroll_replies, 2592);
    eprintln!(
        "keyed_family_scale scroll (120 keys, 48x54={scroll_replies} answers): {:.3} ms/answer ({:.1} ms total)",
        scroll_time.as_secs_f64() * 1000.0 / scroll_replies as f64,
        scroll_time.as_secs_f64() * 1000.0,
    );
}

#[test]
fn member_answer_changing_family_list_falls_back_and_matches_full() {
    // Case A: a member answer in `parents` changes `children`'s list expression.
    let chained = r#"component App
  derive seed = [1, 2]
  resource parents = parent(i) for i in seed key=i as shape string
  resource children = child(p) for p in parents key=p as shape string
  view
    column
      text `${parents.join(",")}|${children.join(",")}`
"#;
    let (mut fast, mut full) = boot_pair(chained, TestSource::default());
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_requests_agree(&fast_reqs, &full_reqs, "chained boot");
    // Two parent requests plus one child request for the duplicated "" placeholder key.
    assert_eq!(fast_reqs.len(), 3);

    // Fulfilling parent 1 changes `parents` from ["", ""] to ["a", ""]: `parents`
    // settles incrementally while `children` falls back to full and adds key "a".
    let t_p1 = fast_reqs[0].ticket;
    let t_p2 = fast_reqs[1].ticket;
    let r_fast = fast.fulfill(t_p1, ok_resp("a")).unwrap();
    let r_full = full.fulfill(t_p1, ok_resp("a")).unwrap();
    assert_eq!(r_fast, r_full, "parent 1 receipt");
    let fast_new = fast.take_requests();
    let full_new = full.take_requests();
    assert_requests_agree(&fast_new, &full_new, "parent 1 adds child a");
    assert_eq!(fast_new.len(), 1);
    assert_eq!(fast_new[0].request.url, "https://child.test/a");
    let t_ca = fast_new[0].ticket;
    assert_runners_agree(&fast, &full, "after parent 1");

    // Fulfilling parent 2 drops "" from `children` and adds "b".
    let r_fast = fast.fulfill(t_p2, ok_resp("b")).unwrap();
    let r_full = full.fulfill(t_p2, ok_resp("b")).unwrap();
    assert_eq!(r_fast, r_full, "parent 2 receipt");
    let fast_new = fast.take_requests();
    let full_new = full.take_requests();
    assert_requests_agree(&fast_new, &full_new, "parent 2 replaces empty child with b");
    assert_eq!(fast_new.len(), 1);
    assert_eq!(fast_new[0].request.url, "https://child.test/b");
    assert_runners_agree(&fast, &full, "after parent 2");

    // Now neither `parents` nor `children`'s list changes: child reply is O(1).
    reset_work();
    let r_fast = fast.fulfill(t_ca, ok_resp("ca")).unwrap();
    let work = take_work();
    assert_eq!(
        (work.rows, work.elements, work.members),
        (0, 0, 1),
        "child reply with unchanged lists must settle incrementally"
    );
    let r_full = full.fulfill(t_ca, ok_resp("ca")).unwrap();
    assert_eq!(r_fast, r_full, "child a receipt");
    assert_requests_agree(
        &fast.take_requests(),
        &full.take_requests(),
        "after child a",
    );
    assert_runners_agree(&fast, &full, "after child a");

    // Case B: a member reply writes to Store, changing a store-reading `keys`
    // resource and invalidating a sibling store-reading member.
    let store_driven = r#"component App
  resource keys = storeKeys() as shape number[]
  resource files = storeReader(k) for k in keys key=k as shape string
  view
    column
      text files.join(",")
"#;
    let (mut fast, mut full) = boot_pair(store_driven, TestSource::default());
    let reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_requests_agree(&reqs, &full_reqs, "store boot");
    assert_eq!(reqs.len(), 2);

    // Member 1's reply writes a new key list into Store ("2,3"), causing `keys`
    // to change, key 1 to leave, and key 3 to join.
    let t1 = reqs[0].ticket;
    let t2 = reqs[1].ticket;
    let r_fast = fast.fulfill(t1, ok_resp("write-keys:2,3")).unwrap();
    let r_full = full.fulfill(t1, ok_resp("write-keys:2,3")).unwrap();
    assert_eq!(r_fast, r_full, "store keys write receipt");
    let fast_after = fast.take_requests();
    let full_after = full.take_requests();
    assert_requests_agree(&fast_after, &full_after, "store keys write requests");
    assert_runners_agree(&fast, &full, "after store keys write");

    // Fulfill key 2 with a store write to `tag`: key 3 reads `tag` from Store
    // and must re-ask with the new tag rather than staying cached.
    let r_fast = fast.fulfill(t2, ok_resp("write-tag:t1")).unwrap();
    let r_full = full.fulfill(t2, ok_resp("write-tag:t1")).unwrap();
    assert_eq!(r_fast, r_full, "store tag write receipt");
    let fast_reask = fast.take_requests();
    let full_reask = full.take_requests();
    assert_requests_agree(&fast_reask, &full_reask, "store tag write re-asks sibling");
    assert!(
        fast_reask
            .iter()
            .any(|r| r.request.url == "https://store.test/t1/3"),
        "expected sibling key 3 to re-ask with tag t1: {fast_reask:?}"
    );
    assert_runners_agree(&fast, &full, "after store tag write");
}

#[test]
fn single_member_failure_order_recovery_and_refusal_match_full() {
    let src = r#"component App
  derive shown = range(5)
  resource files = mediaPath(i) for i in shown key=i as shape string
  derive waiting = pending(files)
  derive fresh = current(files)
  derive broken = failed(files)
  action retry
    refresh files
  view
    column
      text files.join(",")
"#;
    let (mut fast, mut full) = boot_pair(src, TestSource::default());
    let reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_requests_agree(&reqs, &full_reqs, "failure boot");
    assert_eq!(reqs.len(), 5);

    // Member 3 fails first: O(1) settlement, family failed_why is member 3's.
    reset_work();
    let r_fast = fast.fulfill(reqs[3].ticket, fail_resp("boom-3")).unwrap();
    let work = take_work();
    assert_eq!(
        work,
        SettlementWork {
            rows: 0,
            elements: 0,
            members: 1,
            copied: 0,
            publish_visits: 2,
        },
        "single-member failure must settle incrementally"
    );
    let r_full = full
        .fulfill(full_reqs[3].ticket, fail_resp("boom-3"))
        .unwrap();
    assert_eq!(r_fast, r_full, "member 3 failure receipt");
    assert_eq!(
        fast.resources[0]
            .failed_why
            .as_ref()
            .map(|f| f.message.as_str()),
        Some("boom-3")
    );
    assert_runners_agree(&fast, &full, "after member 3 fails");

    // Earlier member 1 fails: O(1) settlement, family failed_why switches to member 1's.
    reset_work();
    let r_fast = fast.fulfill(reqs[1].ticket, fail_resp("boom-1")).unwrap();
    let work = take_work();
    assert_eq!(
        work,
        SettlementWork {
            rows: 0,
            elements: 0,
            members: 1,
            copied: 0,
            publish_visits: 2,
        },
        "earlier-member failure must settle incrementally"
    );
    let r_full = full
        .fulfill(full_reqs[1].ticket, fail_resp("boom-1"))
        .unwrap();
    assert_eq!(r_fast, r_full, "member 1 failure receipt");
    assert_eq!(
        fast.resources[0]
            .failed_why
            .as_ref()
            .map(|f| f.message.as_str()),
        Some("boom-1")
    );
    assert_runners_agree(&fast, &full, "after member 1 fails");

    // Host admission refusal on member 2: must stay O(1) and preserve member 1 as first failure.
    fast.refuse_request(reqs[2].ticket, "admission-denied-2", true);
    full.refuse_request(full_reqs[2].ticket, "admission-denied-2", true);
    let (ft, fo) = fast.take_request_refusal(true).unwrap();
    let (ut, uo) = full.take_request_refusal(true).unwrap();
    assert_eq!(ft, ut);
    reset_work();
    let r_fast = fast.fulfill(ft, fo).unwrap();
    let work = take_work();
    assert_eq!(
        work,
        SettlementWork {
            rows: 0,
            elements: 0,
            members: 1,
            copied: 0,
            publish_visits: 2,
        },
        "host refusal on one member must settle incrementally"
    );
    let r_full = full.fulfill(ut, uo).unwrap();
    assert_eq!(r_fast, r_full, "member 2 refusal receipt");
    assert_eq!(
        fast.resources[0]
            .failed_why
            .as_ref()
            .map(|f| f.message.as_str()),
        Some("boom-1")
    );
    assert_runners_agree(&fast, &full, "after member 2 admission refusal");

    // Refresh clears failures as members answer; answering member 1 before 3 leaves
    // member 3's failure active only if 3 fails again.
    fast.act("retry", vec![]).unwrap();
    full.act("retry", vec![]).unwrap();
    let retry_fast = fast.take_requests();
    let retry_full = full.take_requests();
    assert_requests_agree(&retry_fast, &retry_full, "retry requests");
    assert_eq!(retry_fast.len(), 5);
    assert_runners_agree(&fast, &full, "after retry action");

    // Answering each refreshed member recovers the family in O(1) per reply.
    for (idx, req) in retry_fast.iter().enumerate() {
        let body = format!("ok-{idx}");
        reset_work();
        let r_fast = fast.fulfill(req.ticket, ok_resp(&body)).unwrap();
        let work = take_work();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "recovery reply {idx} must settle incrementally"
        );
        let r_full = full
            .fulfill(retry_full[idx].ticket, ok_resp(&body))
            .unwrap();
        assert_eq!(r_fast, r_full, "recovery {idx} receipt");
        assert_runners_agree(&fast, &full, &format!("after recovery {idx}"));
    }
    assert!(!fast.resources[0].pending);
    assert!(fast.resources[0].current);
    assert!(fast.resources[0].failed_args.is_none());

    // Derive trap on a single member reply rolls back and releases the ticket as failed.
    let trap_src = r#"component App
  derive shown = [0, 1]
  resource files = mediaPath(i) for i in shown key=i as shape string
  derive check = files.map(x => x == "trap" ? 0 / 0 : 1)
  view
    column
      text `${check.length}`
"#;
    let (mut fast, mut full) = boot_pair(trap_src, TestSource::default());
    let reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_requests_agree(&reqs, &full_reqs, "trap boot");
    // Answer member 0 with "a" first.
    fast.fulfill(reqs[0].ticket, ok_resp("a")).unwrap();
    full.fulfill(full_reqs[0].ticket, ok_resp("a")).unwrap();
    assert_runners_agree(&fast, &full, "trap after member 0");
    // Answer member 1 with "trap": `0 / 0` produces NonFiniteValue,
    // rolling back the commit and failing member 1 via `release_failed_as_asked`.
    let r_fast = fast.fulfill(reqs[1].ticket, ok_resp("trap")).unwrap();
    let r_full = full.fulfill(full_reqs[1].ticket, ok_resp("trap")).unwrap();
    assert_eq!(r_fast, r_full, "trap rollback receipt");
    assert!(fast.resources[0].failed_why.is_some());
    assert_runners_agree(&fast, &full, "after derive trap rollback");
}

#[test]
fn duplicate_keys_and_leaving_keys_match_full() {
    let src = r#"component App
  state ids = [1, 2, 1, 3, 2]
  resource files = mediaPath(i) for i in ids key=i as shape string
  derive waiting = pending(files)
  derive fresh = current(files)
  action set_ids(next: number[])
    ids = next
  view
    column
      text files.join(",")
"#;
    let (mut fast, mut full) = boot_pair(src, TestSource::default());
    let reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_requests_agree(&reqs, &full_reqs, "dup boot");
    // 5 elements, 3 distinct keys: 1, 2, 3.
    assert_eq!(reqs.len(), 3);
    assert_eq!(req_id(&reqs[0]), 1);
    assert_eq!(req_id(&reqs[1]), 2);
    assert_eq!(req_id(&reqs[2]), 3);

    // Fulfill duplicated key 1 -> updates indices 0 and 2 in O(1); family still pending.
    reset_work();
    let r_fast = fast.fulfill(reqs[0].ticket, ok_resp("one")).unwrap();
    let work = take_work();
    assert_eq!(
        (work.rows, work.elements, work.members),
        (0, 0, 1),
        "duplicate key 1 reply must settle incrementally"
    );
    let r_full = full.fulfill(full_reqs[0].ticket, ok_resp("one")).unwrap();
    assert_eq!(r_fast, r_full, "dup key 1 receipt");
    assert!(fast.resources[0].pending);
    assert!(!fast.resources[0].current);
    assert_runners_agree(&fast, &full, "after dup key 1");

    // Fulfill key 3, then duplicated key 2 (last distinct pending member).
    reset_work();
    let r_fast = fast.fulfill(reqs[2].ticket, ok_resp("three")).unwrap();
    assert_eq!(take_work().members, 1);
    let r_full = full.fulfill(full_reqs[2].ticket, ok_resp("three")).unwrap();
    assert_eq!(r_fast, r_full, "dup key 3 receipt");
    assert!(fast.resources[0].pending);
    assert_runners_agree(&fast, &full, "after dup key 3");

    reset_work();
    let r_fast = fast.fulfill(reqs[1].ticket, ok_resp("two")).unwrap();
    let work = take_work();
    assert_eq!(
        (work.rows, work.elements, work.members),
        (0, 0, 1),
        "last distinct duplicate key reply must settle incrementally"
    );
    let r_full = full.fulfill(full_reqs[1].ticket, ok_resp("two")).unwrap();
    assert_eq!(r_fast, r_full, "dup key 2 receipt");
    assert!(!fast.resources[0].pending);
    assert!(fast.resources[0].current);
    assert_runners_agree(&fast, &full, "after dup key 2");

    // Drop keys 1 and 3, keep duplicated key 2, add key 4.
    let next = Value::list(vec![
        Value::Number(2.0),
        Value::Number(4.0),
        Value::Number(2.0),
    ]);
    fast.act("set_ids", vec![next.clone()]).unwrap();
    full.act("set_ids", vec![next]).unwrap();
    let new_fast = fast.take_requests();
    let new_full = full.take_requests();
    assert_requests_agree(&new_fast, &new_full, "leaving keys");
    assert_eq!(new_fast.len(), 1);
    assert_eq!(req_id(&new_fast[0]), 4);
    assert_runners_agree(&fast, &full, "after leaving keys");

    // Fulfill newly added key 4: back to O(1) settlement.
    reset_work();
    let r_fast = fast.fulfill(new_fast[0].ticket, ok_resp("four")).unwrap();
    let work = take_work();
    assert_eq!(
        (work.rows, work.elements, work.members),
        (0, 0, 1),
        "reply after leaving keys must return to O(1)"
    );
    let r_full = full.fulfill(new_full[0].ticket, ok_resp("four")).unwrap();
    assert_eq!(r_fast, r_full, "key 4 receipt");
    assert!(!fast.resources[0].pending);
    assert!(fast.resources[0].current);
    assert_runners_agree(&fast, &full, "after key 4");
}

#[test]
fn stale_and_cancelled_tickets_match_full() {
    let src = r#"component App
  state ids = [1, 2, 3]
  resource files = mediaPath(i) for i in ids key=i as shape string
  action set_ids(next: number[])
    ids = next
  view
    column
      text files.join(",")
"#;
    let (mut fast, mut full) = boot_pair(src, TestSource::default());
    let reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_requests_agree(&reqs, &full_reqs, "stale boot");
    let t1_old = reqs[0].ticket;
    let t2 = reqs[1].ticket;

    // Remove key 1 (cancelling t1_old) and add key 4.
    let drop_1 = Value::list(vec![
        Value::Number(2.0),
        Value::Number(3.0),
        Value::Number(4.0),
    ]);
    fast.act("set_ids", vec![drop_1.clone()]).unwrap();
    full.act("set_ids", vec![drop_1]).unwrap();
    let after_drop_fast = fast.take_requests();
    let after_drop_full = full.take_requests();
    assert_requests_agree(&after_drop_fast, &after_drop_full, "drop key 1");
    assert_runners_agree(&fast, &full, "after dropping key 1");

    // Stale cancelled ticket t1_old is dropped with no commit.
    assert!(fast.fulfill(t1_old, ok_resp("stale-1")).unwrap().is_none());
    assert!(full.fulfill(t1_old, ok_resp("stale-1")).unwrap().is_none());
    assert_runners_agree(&fast, &full, "after stale cancelled ticket");

    // Re-add key 1 -> gets a fresh ticket; old ticket still ignored, new ticket is O(1).
    let readd_1 = Value::list(vec![
        Value::Number(1.0),
        Value::Number(2.0),
        Value::Number(3.0),
        Value::Number(4.0),
    ]);
    fast.act("set_ids", vec![readd_1.clone()]).unwrap();
    full.act("set_ids", vec![readd_1]).unwrap();
    let readd_fast = fast.take_requests();
    let readd_full = full.take_requests();
    assert_requests_agree(&readd_fast, &readd_full, "re-add key 1");
    assert_eq!(readd_fast.len(), 1);
    let t1_new = readd_fast[0].ticket;
    assert_ne!(t1_new, t1_old);

    assert!(fast
        .fulfill(t1_old, ok_resp("stale-again"))
        .unwrap()
        .is_none());
    assert!(full
        .fulfill(t1_old, ok_resp("stale-again"))
        .unwrap()
        .is_none());
    assert_runners_agree(&fast, &full, "after second stale delivery");

    reset_work();
    let r_fast = fast.fulfill(t1_new, ok_resp("fresh-1")).unwrap();
    let work = take_work();
    assert_eq!(
        (work.rows, work.elements, work.members),
        (0, 0, 1),
        "re-added key reply must settle incrementally"
    );
    let r_full = full.fulfill(t1_new, ok_resp("fresh-1")).unwrap();
    assert_eq!(r_fast, r_full, "re-added key 1 receipt");
    assert_runners_agree(&fast, &full, "after re-added key 1");

    // Fulfill t2 once, then deliver t2 a second time (stale already-answered ticket).
    reset_work();
    let r_fast = fast.fulfill(t2, ok_resp("two")).unwrap();
    assert_eq!(take_work().members, 1);
    let r_full = full.fulfill(t2, ok_resp("two")).unwrap();
    assert_eq!(r_fast, r_full, "key 2 receipt");
    assert!(fast.fulfill(t2, ok_resp("two-late")).unwrap().is_none());
    assert!(full.fulfill(t2, ok_resp("two-late")).unwrap().is_none());
    assert_runners_agree(&fast, &full, "after duplicate ticket delivery");
}

#[test]
fn derive_dependencies_shared_args_and_deferred_deps_match_full() {
    let src = r#"component App
  state unrelated = 0
  state tag = "v1"
  derive shown = range(20)
  resource files = tagged(tag, i) for i in shown key=i as shape string
  derive summary = files.join(",")
  derive status = `${pending(files)}:${current(files)}:${failed(files)}`
  action bump_unrelated
    unrelated = unrelated + 1
  action set_tag(next: string)
    tag = next
  view
    column
      text `${unrelated}`
      text summary
      text status
"#;
    let (mut fast, mut full) = boot_pair(src, TestSource::default());
    let reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_requests_agree(&reqs, &full_reqs, "derive boot");
    assert_eq!(reqs.len(), 20);

    // Unrelated state edit must not evaluate the list or settle any member.
    reset_work();
    fast.act("bump_unrelated", vec![]).unwrap();
    let work = take_work();
    assert_eq!(
        work,
        SettlementWork {
            rows: 0,
            elements: 0,
            members: 0,
            copied: 0,
            publish_visits: 1,
        },
        "unrelated state edit must settle zero family members"
    );
    full.act("bump_unrelated", vec![]).unwrap();
    assert_runners_agree(&fast, &full, "after unrelated state edit");

    // Equal-value reply ("", matching placeholder) preserves the family's Held
    // identity and does not re-evaluate value-only derives.
    let held_before = fast.resources[0].value.clone().expect("family held");
    reset_work();
    let r_fast = fast.fulfill(reqs[5].ticket, ok_resp("")).unwrap();
    let work = take_work();
    assert_eq!(
        work,
        SettlementWork {
            rows: 0,
            elements: 0,
            members: 1,
            copied: 0,
            publish_visits: 2,
        },
        "equal-value reply must settle incrementally"
    );
    let r_full = full.fulfill(full_reqs[5].ticket, ok_resp("")).unwrap();
    assert_eq!(r_fast, r_full, "equal-value reply receipt");
    assert!(
        Held::same(
            &held_before,
            fast.resources[0].value.as_ref().expect("family held")
        ),
        "equal-value reply must preserve family Held identity"
    );
    assert_runners_agree(&fast, &full, "after equal-value reply");

    // Changing replies update downstream derives incrementally; the last reply
    // flips pending(files) and current(files) in `status`.
    for idx in 0..20usize {
        if idx == 5 {
            continue;
        }
        let body = format!("item-{idx}");
        reset_work();
        let r_fast = fast.fulfill(reqs[idx].ticket, ok_resp(&body)).unwrap();
        let work = take_work();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "reply {idx} must settle incrementally"
        );
        let r_full = full.fulfill(full_reqs[idx].ticket, ok_resp(&body)).unwrap();
        assert_eq!(r_fast, r_full, "reply {idx} receipt");
        assert_runners_agree(&fast, &full, &format!("after reply {idx}"));
    }
    assert!(!fast.resources[0].pending);
    assert!(fast.resources[0].current);

    // Changing the shared argument `tag` must fall back to full settlement and
    // re-ask every member with the new tag.
    fast.act("set_tag", vec![Value::str("v2")]).unwrap();
    full.act("set_tag", vec![Value::str("v2")]).unwrap();
    let v2_fast = fast.take_requests();
    let v2_full = full.take_requests();
    assert_requests_agree(&v2_fast, &v2_full, "shared arg change");
    assert_eq!(v2_fast.len(), 20);
    assert!(v2_fast[0]
        .request
        .url
        .starts_with("https://tagged.test/v2/"));
    assert_runners_agree(&fast, &full, "after shared arg change");

    // Subsequent single-member reply returns to O(1).
    reset_work();
    let r_fast = fast.fulfill(v2_fast[0].ticket, ok_resp("v2-0")).unwrap();
    let work = take_work();
    assert_eq!(
        (work.rows, work.elements, work.members),
        (0, 0, 1),
        "reply after shared arg change must settle incrementally"
    );
    let r_full = full.fulfill(v2_full[0].ticket, ok_resp("v2-0")).unwrap();
    assert_eq!(r_fast, r_full, "v2 reply 0 receipt");
    assert_runners_agree(&fast, &full, "after v2 reply 0");

    // Dependency declared AFTER the family resolves at the sweep boundary.
    let deferred_src = r#"component App
  derive shown = range(10)
  resource files = tagged(late_hdr, i) for i in shown key=i as shape string
  resource late_hdr = header() as shape string
  action refresh_hdr
    refresh late_hdr
  view
    column
      text `${late_hdr}:${files.join(",")}`
"#;
    let (mut fast, mut full) = boot_pair(deferred_src, TestSource::default());
    let reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_requests_agree(&reqs, &full_reqs, "deferred dep boot");
    assert_eq!(reqs.len(), 10);

    // When `late_hdr` is unchanged, `files` checks shared args after `late_hdr`
    // settles in the same sweep, then settles member 0 incrementally in O(1).
    reset_work();
    let r_fast = fast.fulfill(reqs[0].ticket, ok_resp("d0")).unwrap();
    let work = take_work();
    assert_eq!(
        (work.rows, work.elements, work.members),
        (0, 0, 1),
        "family depending on later-declared unchanged resource must settle O(1)"
    );
    let r_full = full.fulfill(full_reqs[0].ticket, ok_resp("d0")).unwrap();
    assert_eq!(r_fast, r_full, "deferred dep reply 0 receipt");
    assert_runners_agree(&fast, &full, "after deferred dep reply 0");

    // Refreshing `late_hdr` changes its answer ("h1" -> "h2"), forcing full fallback.
    fast.act("refresh_hdr", vec![]).unwrap();
    full.act("refresh_hdr", vec![]).unwrap();
    let h2_fast = fast.take_requests();
    let h2_full = full.take_requests();
    assert_requests_agree(&h2_fast, &h2_full, "deferred dep changed");
    assert_eq!(h2_fast.len(), 10);
    assert!(h2_fast[0]
        .request
        .url
        .starts_with("https://tagged.test/h2/"));
    assert_runners_agree(&fast, &full, "after deferred dep refresh");
}

#[test]
fn failing_many_members_copies_logarithmic_failure_entries() {
    // Unit-check PositionSet across leaf and multi-level branch boundaries.
    for len in [0usize, 1, 64, 65, 120, 1024, 1025, 1200] {
        let mut set = super::PositionSet::empty(len);
        assert_eq!(set.first(), None);
        assert_eq!(set.count(), 0);
        if len == 0 {
            continue;
        }
        let samples = [len - 1, len / 2, 0];
        let mut expected = std::collections::BTreeSet::new();
        for pos in samples {
            let snap = set.clone();
            set.set(pos, true);
            expected.insert(pos);
            assert!(set.contains(pos));
            assert_eq!(set.first(), expected.first().copied());
            assert_eq!(set.count(), expected.len());
            assert_eq!(snap.contains(pos), expected.len() == snap.count());
            let mut visited = Vec::new();
            set.for_each_set(|p| visited.push(p));
            assert_eq!(visited, expected.iter().copied().collect::<Vec<_>>());
        }
        for pos in [0, len - 1, len / 2] {
            let _snap = set.clone();
            set.set(pos, false);
            expected.remove(&pos);
            assert!(!set.contains(pos));
            assert_eq!(set.first(), expected.first().copied());
            assert_eq!(set.count(), expected.len());
        }
        assert_eq!(set.first(), None);
    }

    // End-to-end: fail all 120 distinct members in reverse order (worst case
    // for first-failure updates) and assert exact parity with full evaluation
    // while copying at most one 16-slot branch per failure.
    let src_120 = r#"component App
  derive shown = range(120)
  resource files = mediaPath(i) for i in shown key=i as shape string
  derive broken = failed(files)
  view
    text `${broken}:${files.length}`
"#;
    let (mut fast, mut full) = boot_pair(src_120, TestSource::default());
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_eq!(fast_reqs.len(), 120);
    let mut total_copied = 0usize;
    for idx in (0..120usize).rev() {
        let msg = format!("err-{idx}");
        reset_work();
        let r_fast = fast
            .fulfill(fast_reqs[idx].ticket, fail_resp(&msg))
            .unwrap();
        let work = take_work();
        let fail_copied = take_failed_entries_copied();
        total_copied += fail_copied;
        assert_eq!((work.rows, work.elements, work.members), (0, 0, 1));
        assert!(
            work.publish_visits <= 4,
            "idx={idx}: expected O(1) publish visits on failure, got {}",
            work.publish_visits
        );
        assert!(
            fail_copied <= 16,
            "idx={idx}: expected <= 16 copied failure-tree entries, got {fail_copied}"
        );
        let r_full = full
            .fulfill(full_reqs[idx].ticket, fail_resp(&msg))
            .unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(
            fast.resources[0]
                .failed_why
                .as_ref()
                .map(|f| f.message.as_str()),
            Some(msg.as_str())
        );
    }
    assert!(
        total_copied <= 120 * 16,
        "total failure-tree copies {total_copied} must stay O(N log N), not O(N^2)"
    );
    assert_runners_agree(&fast, &full, "after failing all 120 members");

    // At N=1200 (2 branch levels above 64-bit leaves), failing 200 distinct
    // members copies at most 32 entries per failure.
    let src_1200 = r#"component App
  derive shown = range(1200)
  resource files = mediaPath(i) for i in shown key=i as shape string
  view
    text `${files.length}`
"#;
    let mut wide = boot(contract::compile(src_1200).unwrap(), TestSource::default());
    let reqs = wide.take_requests();
    assert_eq!(reqs.len(), 1200);
    for idx in (1000..1200usize).rev() {
        reset_work();
        wide.fulfill(reqs[idx].ticket, fail_resp(&format!("e-{idx}")))
            .unwrap();
        let fail_copied = take_failed_entries_copied();
        assert!(
            fail_copied <= 32,
            "N=1200 idx={idx}: copied {fail_copied} failure entries (cap 32)"
        );
    }
}

#[test]
fn lazy_list_indexed_length_first_isempty_and_local_reads_stay_unmaterialized() {
    let src = r#"fn pick(xs: string[], idx: number): option<string> = xs.at(idx)

component App
  state cond = true
  derive shown = range(120)
  resource files = mediaPath(i) for i in shown key=i as shape string
  derive len = files.length
  derive empty = files.isEmpty()
  derive head = first(files)
  derive tail = files.at(-1)
  derive chosen = pick(files, cond ? 0 : 119)
  derive head_text = match head { case some(v) => v, case none => "-" }
  derive tail_text = match tail { case some(v) => v, case none => "-" }
  derive chosen_text = match chosen { case some(v) => v, case none => "-" }
  action flip
    cond = !cond
  view
    column
      text `${len}:${empty}`
      text head_text
      text tail_text
      text chosen_text
"#;
    let (mut fast, mut full) = boot_pair(src, TestSource::default());
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_eq!(fast_reqs.len(), 120);
    // Boot reads .length, .isEmpty(), first(), .at(-1), and pick(files, ...) without
    // materializing a flat Value::List.
    assert!(
        fast.resources[0]
            .value
            .as_ref()
            .expect("family value")
            .decoded()
            .is_none(),
        "lazy list must stay unmaterialized across indexed/length/local reads"
    );
    assert_eq!(fast.derive_store_dependent, full.derive_store_dependent);

    // Directly verify lazy LoadResource propagates store_dependent provenance.
    {
        let (plan, res, store_dep) = (&fast.plan, [fast.resources[0].value.clone()], [true]);
        let env = crate::vm::Env {
            plan,
            strings: &fast.strings,
            router: None,
            traversal: None,
            lists: None,
            format: None,
            #[cfg(not(target_arch = "wasm32"))]
            fold_accents: None,
            geometry: None,
            slots: &fast.slots,
            derives: &fast.derives,
            resources: (&res[..]).into(),
            params: &[],
            frames: &[],
            now_ms: 0.0,
            pending_resources: (&[false][..]).into(),
            current_resources: (&[true][..]).into(),
            failed_resources: (&[None][..]).into(),
            failed_why: (&[None][..]).into(),
            pending_mutations: &[],
            failed_mutations: &[],
            store_dependent_derives: &fast.derive_store_dependent,
            store_dependent_resources: (&store_dep[..]).into(),
            child_derives: None,
        };
        let out = crate::vm::eval(plan.code(plan.derives[1].body), &env, &[]).unwrap();
        assert_eq!(out.value, Value::Number(120.0));
        assert!(out.store_dependent);
        assert!(res[0].as_ref().unwrap().decoded().is_none());
    }

    for (idx, body) in [(0, "first-val"), (119, "last-val"), (60, "mid-val")] {
        reset_work();
        let r_fast = fast.fulfill(fast_reqs[idx].ticket, ok_resp(body)).unwrap();
        let work = take_work();
        assert_eq!((work.rows, work.elements, work.members), (0, 0, 1));
        assert!(
            work.copied <= crate::held::LAZY_LIST_LEAF_CAP,
            "idx={idx}: copied {} elements",
            work.copied
        );
        assert!(
            fast.resources[0]
                .value
                .as_ref()
                .expect("family value")
                .decoded()
                .is_none(),
            "idx={idx}: family list must stay unmaterialized"
        );
        let r_full = full.fulfill(full_reqs[idx].ticket, ok_resp(body)).unwrap();
        assert_eq!(r_fast, r_full);
        assert_runners_agree(&fast, &full, &format!("lazy read idx={idx}"));
    }

    fast.act("flip", vec![]).unwrap();
    full.act("flip", vec![]).unwrap();
    assert_eq!(
        fast.derive("chosen"),
        Some(&Value::some(Value::str("last-val")))
    );
    assert_runners_agree(&fast, &full, "after flipping conditional index");
}

#[test]
fn closed_when_gate_does_not_force_grid_publish_scan() {
    for n in [12usize, 120, 1200] {
        let src = format!(
            r#"component App
  state show_detail = false
  derive shown = range({n})
  resource detail = mediaPath(99999) when show_detail as shape string
  resource files = mediaPath(i) for i in shown key=i as shape string
  action toggle
    show_detail = !show_detail
  view
    text `${{detail}}:${{files.length}}:${{pending(detail)}}:${{pending(files)}}`
"#
        );
        let (mut fast, mut full) = boot_pair(&src, TestSource::default());
        let fast_reqs = fast.take_requests();
        let full_reqs = full.take_requests();
        assert_eq!(fast_reqs.len(), n);
        assert_eq!(full_reqs.len(), n);

        // Permanently closed `when` gate on `detail` must not trigger O(N)
        // publication scans on single thumbnail replies.
        for idx in [0usize, n / 2, n - 1] {
            let body = format!("thumb-{idx}");
            reset_work();
            let r_fast = fast.fulfill(fast_reqs[idx].ticket, ok_resp(&body)).unwrap();
            let work = take_work();
            assert_eq!(
                (work.rows, work.elements, work.members),
                (0, 0, 1),
                "N={n} idx={idx}: expected O(1) settlement"
            );
            assert!(
                work.publish_visits <= 6,
                "N={n} idx={idx}: closed `when` gate caused {} publish visits (expected O(1))",
                work.publish_visits
            );
            let r_full = full.fulfill(full_reqs[idx].ticket, ok_resp(&body)).unwrap();
            assert_eq!(r_fast, r_full);
            assert_runners_agree(&fast, &full, &format!("closed gate N={n} idx={idx}"));
        }

        // Opening then closing `detail` enqueues and cancels its single ticket
        // without scanning all N grid members.
        reset_work();
        fast.act("toggle", vec![]).unwrap();
        let open_work = take_work();
        assert_eq!(
            (open_work.rows, open_work.elements, open_work.members),
            (0, 0, 0),
            "N={n}: opening unrelated detail must not settle grid members"
        );
        assert!(
            open_work.publish_visits <= 6,
            "N={n}: opening detail caused {} publish visits (expected O(1))",
            open_work.publish_visits
        );
        full.act("toggle", vec![]).unwrap();
        let open_fast = fast.take_requests();
        let open_full = full.take_requests();
        assert_requests_agree(&open_fast, &open_full, &format!("open detail N={n}"));
        assert_eq!(open_fast.len(), 1);
        assert!(fast.resources[0].pending);
        assert_runners_agree(&fast, &full, &format!("opened detail N={n}"));

        reset_work();
        let r_fast = fast.act("toggle", vec![]).unwrap();
        let work = take_work();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 0),
            "N={n}: closing unrelated detail must not settle grid members"
        );
        assert!(
            work.publish_visits <= 6,
            "N={n}: closing active detail caused {} publish visits (expected O(1))",
            work.publish_visits
        );
        let r_full = full.act("toggle", vec![]).unwrap();
        assert_eq!(r_fast, r_full);
        assert!(!fast.resources[0].pending);
        assert_runners_agree(&fast, &full, &format!("closed active detail N={n}"));
    }
}

#[test]
fn ordinary_pending_resources_do_not_scan_tickets_on_unrelated_action() {
    for n in [12usize, 120] {
        let mut src = String::from("component App\n  state tick = 0\n");
        for i in 0..n {
            src.push_str(&format!(
                "  resource r{i} = mediaPath({i}) as shape string\n"
            ));
        }
        src.push_str("  action bump\n    tick = tick + 1\n  view\n    text `${tick}:${r0}`\n");
        let (mut fast, mut full) = boot_pair(&src, TestSource::default());
        assert_eq!(fast.take_requests().len(), n);
        assert_eq!(full.take_requests().len(), n);

        reset_work();
        let r_fast = fast.act("bump", vec![]).unwrap();
        let scans = take_asks_again_scans();
        assert_eq!(
            scans, 0,
            "N={n}: unrelated action scanned {scans} pending tickets in asks_again_after_reply (expected 0)"
        );
        let r_full = full.act("bump", vec![]).unwrap();
        assert_eq!(r_fast, r_full);
        assert_runners_agree(&fast, &full, &format!("ordinary pending N={n}"));
    }
}
