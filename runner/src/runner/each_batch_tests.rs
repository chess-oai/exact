//! Coalesced reply batching and O(1) `join` free-row allocation tests (#3126).

use super::super::each::scale_tests::{reset_work, take_work};
use super::*;
use crate::{Answer, DataError, FailureKind, Outcome, Request, RequestOut, Response, Store};
use exact_kernel::Kernel;
use std::collections::HashMap;

fn ok_resp(body: &str) -> Outcome {
    Outcome::Response(Response {
        status: 200,
        headers: vec![],
        body: body.as_bytes().to_vec(),
    })
}

fn storage_outcome(body: &str) -> Outcome {
    Outcome::Storage(body.as_bytes().to_vec())
}

fn req_id(req: &RequestOut) -> usize {
    req.request
        .url
        .rsplit('/')
        .next()
        .and_then(|s| s.parse().ok())
        .expect("numeric request id")
}

#[derive(Default)]
struct BatchSource {
    grants: String,
    parse_calls: HashMap<usize, usize>,
    fail_parse_at: Option<usize>,
    bad_shape_at: Option<usize>,
    write_store_at: Option<(usize, String, String)>,
    later_at: Option<usize>,
}

impl DataSource for BatchSource {
    fn grants(&self) -> &str {
        &self.grants
    }

    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::str(""))
    }

    fn answer(&mut self, _: &mut Store, _: &str, args: &[Value]) -> Result<Answer, DataError> {
        let id = args[0].as_number().unwrap_or(0.0) as usize;
        Ok(Answer::Later(Request::get(&format!(
            "https://img.test/{id}"
        ))))
    }

    fn parse(
        &mut self,
        store: &mut Store,
        _: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        let id = args[0].as_number().unwrap_or(0.0) as usize;
        *self.parse_calls.entry(id).or_default() += 1;
        if self.fail_parse_at == Some(id) {
            return Err(DataError::Unavailable("parse boom".into()));
        }
        if self.bad_shape_at == Some(id) {
            return Ok(Answer::Now(Value::Number(999.0)));
        }
        if let Some((target, key, val)) = &self.write_store_at {
            if *target == id {
                store
                    .set(key, val)
                    .map_err(|e| DataError::Unavailable(format!("{e:?}")))?;
            }
        }
        if self.later_at == Some(id) {
            if let Outcome::Response(ref r) = outcome {
                if r.body.as_slice() == b"FIRST_STEP" {
                    return Ok(Answer::Later(Request::get(&format!(
                        "https://img.test/step2/{id}"
                    ))));
                }
            }
        }
        match outcome {
            Outcome::Response(r) => Ok(Answer::Now(Value::str(&String::from_utf8_lossy(&r.body)))),
            Outcome::Storage(bytes) => {
                Ok(Answer::Now(Value::str(&String::from_utf8_lossy(&bytes))))
            }
            Outcome::Failed { message, .. } => Err(DataError::Unavailable(message)),
            other => Err(DataError::Unavailable(format!("unexpected: {other:?}"))),
        }
    }
}

fn tree_nodes<D: DataSource>(runner: &Runner<D>) -> serde_json::Value {
    let v: serde_json::Value = serde_json::from_str(&crate::agent::tree(runner)).unwrap();
    v["nodes"].clone()
}

fn boot<D: DataSource>(plan: exact_plan::Plan, data: D) -> Runner<D> {
    Runner::boot(
        plan,
        data,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn wide_grid_plan(total: usize, cols: usize, rows: usize) -> exact_plan::Plan {
    let src = format!(
        r#"component App
  state offset = 0
  derive keys = range(offset + {total}).slice(offset)
  resource files = mediaPath(k) for k in keys key=k as shape string
  action shift
    offset = offset + 54
  view
    column
      for r in range({rows}) key=r
        row
          for c in range({cols}) key=c
            text `${{match files.at(r * {cols} + c) {{ case some(v) => v, case none => "" }}}}` testId=`cell-${{r * {cols} + c}}`
"#
    );
    contract::compile(&src).unwrap()
}

#[test]
fn join_reuses_and_allocates_free_rows_in_linear_work() {
    let src = r#"component App
  state start = 0
  state count = 0
  derive keys = range(start + count).slice(start)
  resource files = mediaPath(k) for k in keys key=k as shape string
  action setRange(s: number, c: number)
    start = s
    count = c
  view
    text `${files.length}`
"#;
    let plan = contract::compile(src).unwrap();
    let mut runner = boot(plan, BatchSource::default());

    // Mounting 120 new keys with no gone rows must scan O(N) rows, not O(N^2).
    reset_work();
    runner
        .act("setRange", vec![Value::Number(0.0), Value::Number(120.0)])
        .unwrap();
    let w120 = take_work();
    assert!(
        w120.rows <= 600,
        "mounting 120 keys examined {} rows (expected linear, not O(N^2))",
        w120.rows
    );
    let reqs_120 = runner.take_requests();
    assert_eq!(reqs_120.len(), 120);

    // Grow to 1,200 new keys on top of the 120 existing keys: still linear.
    reset_work();
    runner
        .act("setRange", vec![Value::Number(0.0), Value::Number(1200.0)])
        .unwrap();
    let w1200 = take_work();
    assert!(
        w1200.rows <= 6000,
        "mounting 1,200 keys examined {} rows (expected O(N), not O(N^2))",
        w1200.rows
    );
    let _ = runner.take_requests();

    // Now test reuse order: shrink to 10 keys, answer them, then replace with
    // 10 new keys — gone non-pending rows must be reused in ascending index order,
    // without growing `resources.len()`.
    let reuse_plan = contract::compile(src).unwrap();
    let mut r = boot(reuse_plan, BatchSource::default());
    r.act("setRange", vec![Value::Number(0.0), Value::Number(10.0)])
        .unwrap();
    let first_reqs = r.take_requests();
    assert_eq!(first_reqs.len(), 10);
    let len_after_10 = r.resources.len();
    // Answer all 10 so none stay pending when they leave.
    let mut iter = first_reqs
        .into_iter()
        .map(|req| (req.ticket, ok_resp("ok"), None));
    let batch = r.fulfill_batch(|_| iter.next(), |_| false);
    assert!(batch.error.is_none());
    assert_eq!(batch.receipts.len(), 1);

    // Replace keys 0..10 with 100..110: keys 0..10 keep their rows until the
    // settlement stands, then become `gone` and reusable.
    r.act("setRange", vec![Value::Number(100.0), Value::Number(10.0)])
        .unwrap();
    let len_with_gone = r.resources.len();
    assert_eq!(len_with_gone, len_after_10 + 10);
    // Replace keys 100..110 with 200..210: all 10 gone non-pending rows from
    // 0..10 must be reused in ascending index order without growing the table.
    r.act("setRange", vec![Value::Number(200.0), Value::Number(10.0)])
        .unwrap();
    assert_eq!(
        r.resources.len(),
        len_with_gone,
        "all 10 gone non-pending rows must be reused without growing the table"
    );
    let declared = r.plan.resources.len();
    for offset in 0..10 {
        let member = r.resources[declared + offset].member.as_ref().unwrap();
        assert!(!member.gone);
        assert_eq!(member.key, format!("n:{}", 200 + offset));
    }
}

#[test]
fn coalesced_batch_matches_single_fulfill_on_wide_grid() {
    let plan_single = wide_grid_plan(180, 18, 10);
    let plan_batch = wide_grid_plan(180, 18, 10);
    let mut single = boot(plan_single, BatchSource::default());
    let mut batched = boot(plan_batch, BatchSource::default());

    let mut reqs_s = single.take_requests().into_iter();
    let mut reqs_b = batched.take_requests().into_iter();

    // Burst 1: 18 Outcome::Response answers -> 1 commit vs 18 commits.
    let s_seq = single.seq();
    let b_seq = batched.seq();
    let mut burst_b = Vec::new();
    for _ in 0..18 {
        let rs = reqs_s.next().unwrap();
        let rb = reqs_b.next().unwrap();
        let id = req_id(&rs);
        assert_eq!(id, req_id(&rb));
        let body = format!("app:/cache/t/{id}.webp");
        single.fulfill(rs.ticket, ok_resp(&body)).unwrap();
        burst_b.push((rb.ticket, ok_resp(&body), None));
    }
    let mut it = burst_b.into_iter();
    let out = batched.fulfill_batch(|_| it.next(), |_| false);
    assert!(out.error.is_none());
    assert_eq!(out.receipts.len(), 1, "18 responses coalesce into 1 commit");
    assert_eq!(out.committed_tickets.len(), 18);
    assert_eq!(single.seq() - s_seq, 18);
    assert_eq!(batched.seq() - b_seq, 1);
    assert_eq!(
        tree_nodes(&single),
        tree_nodes(&batched),
        "tree after 18 Response answers must match single-reply fulfillment"
    );

    // Burst 2: 32 Outcome::Storage answers (cached thumbnail stat path) -> 1 commit vs 32.
    let b_seq = batched.seq();
    let mut burst_b = Vec::new();
    for _ in 0..32 {
        let rs = reqs_s.next().unwrap();
        let rb = reqs_b.next().unwrap();
        let id = req_id(&rs);
        let body = format!("app:/cache/stat/{id}.webp");
        single.fulfill(rs.ticket, storage_outcome(&body)).unwrap();
        burst_b.push((rb.ticket, storage_outcome(&body), None));
    }
    let mut it = burst_b.into_iter();
    let out = batched.fulfill_batch(|_| it.next(), |_| false);
    assert!(out.error.is_none());
    assert_eq!(
        out.receipts.len(),
        1,
        "32 storage replies coalesce into 1 commit"
    );
    assert_eq!(out.committed_tickets.len(), 32);
    assert_eq!(batched.seq() - b_seq, 1);
    assert_eq!(tree_nodes(&single), tree_nodes(&batched),);

    // Burst 3: 54 answers -> bounded at 32 per batch => 2 commits (32 + 22) vs 54.
    let b_seq = batched.seq();
    let mut burst_b = Vec::new();
    for _ in 0..54 {
        let rs = reqs_s.next().unwrap();
        let rb = reqs_b.next().unwrap();
        let id = req_id(&rs);
        let body = format!("app:/cache/scroll/{id}.webp");
        single.fulfill(rs.ticket, ok_resp(&body)).unwrap();
        burst_b.push((rb.ticket, ok_resp(&body), None));
    }
    let mut it = burst_b.into_iter();
    let out = batched.fulfill_batch(|_| it.next(), |_| false);
    assert!(out.error.is_none());
    assert_eq!(
        out.receipts.len(),
        2,
        "54 replies split cleanly into 32 + 22"
    );
    assert_eq!(out.committed_tickets.len(), 54);
    assert_eq!(batched.seq() - b_seq, 2);
    assert_eq!(tree_nodes(&single), tree_nodes(&batched),);
}

#[test]
fn mid_batch_failed_outcome_isolates_and_preserves_order() {
    let plan_s = wide_grid_plan(10, 5, 2);
    let plan_b = wide_grid_plan(10, 5, 2);
    let mut single = boot(plan_s, BatchSource::default());
    let mut batched = boot(plan_b, BatchSource::default());

    let reqs_s = single.take_requests();
    let reqs_b = batched.take_requests();
    let mut burst = Vec::new();
    for (rs, rb) in reqs_s.into_iter().zip(reqs_b) {
        let id = req_id(&rs);
        let outcome = if id == 4 {
            Outcome::Failed {
                kind: FailureKind::Network,
                message: "offline".into(),
            }
        } else {
            ok_resp(&format!("v{id}"))
        };
        single.fulfill(rs.ticket, outcome.clone()).unwrap();
        burst.push((rb.ticket, outcome, None));
    }
    let b_seq = batched.seq();
    let mut it = burst.into_iter();
    let out = batched.fulfill_batch(|_| it.next(), |_| false);
    assert!(out.error.is_none());
    // 0..4 (1 commit) + 4 failed (1 commit) + 5..10 (1 commit) = 3 commits.
    assert_eq!(out.receipts.len(), 3);
    assert_eq!(batched.seq() - b_seq, 3);
    assert_eq!(tree_nodes(&single), tree_nodes(&batched),);
    assert_eq!(
        single.failed_resources().len(),
        batched.failed_resources().len()
    );
}

#[test]
fn mid_batch_parse_error_and_shape_mismatch_call_parse_once() {
    for (fail_parse_at, bad_shape_at) in [(Some(3), None), (None, Some(3))] {
        let src_s = BatchSource {
            fail_parse_at,
            bad_shape_at,
            ..Default::default()
        };
        let src_b = BatchSource {
            fail_parse_at,
            bad_shape_at,
            ..Default::default()
        };

        let mut single = boot(wide_grid_plan(8, 4, 2), src_s);
        let mut batched = boot(wide_grid_plan(8, 4, 2), src_b);
        let reqs_s = single.take_requests();
        let reqs_b = batched.take_requests();

        let mut burst = Vec::new();
        for (rs, rb) in reqs_s.into_iter().zip(reqs_b) {
            let id = req_id(&rs);
            let outcome = ok_resp(&format!("v{id}"));
            single.fulfill(rs.ticket, outcome.clone()).unwrap();
            burst.push((rb.ticket, outcome, None));
        }
        let mut it = burst.into_iter();
        let out = batched.fulfill_batch(|_| it.next(), |_| false);
        assert!(out.error.is_none());
        assert_eq!(out.receipts.len(), 3, "0..3 + bad 3 + 4..8 = 3 commits");
        for id in 0..8 {
            assert_eq!(
                batched.data_ref().parse_calls.get(&id).copied(),
                Some(1),
                "parse must be called strictly once for id={id}"
            );
        }
        assert_eq!(tree_nodes(&single), tree_nodes(&batched),);
    }
}

#[test]
fn mid_batch_derive_trap_rolls_back_and_replays_without_reparsing() {
    let src = r#"component App
  derive keys = range(8)
  resource files = mediaPath(k) for k in keys key=k as shape string
  derive guard = match files.at(4) { case some(v) => v == "TRAP" ? 1 / 0 : 1, case none => 1 }
  view
    column
      text `${guard}` testId="guard"
      for k in range(8) key=k
        text `${match files.at(k) { case some(v) => v, case none => "" }}` testId=`item-${k}`
"#;
    let mut single = boot(contract::compile(src).unwrap(), BatchSource::default());
    let mut batched = boot(contract::compile(src).unwrap(), BatchSource::default());
    let reqs_s = single.take_requests();
    let reqs_b = batched.take_requests();

    let mut burst = Vec::new();
    for (rs, rb) in reqs_s.into_iter().zip(reqs_b) {
        let id = req_id(&rs);
        let body = if id == 4 {
            "TRAP".to_string()
        } else {
            format!("ok-{id}")
        };
        single.fulfill(rs.ticket, ok_resp(&body)).unwrap();
        burst.push((rb.ticket, ok_resp(&body), None));
    }
    let mut it = burst.into_iter();
    let out = batched.fulfill_batch(|_| it.next(), |_| false);
    assert!(out.error.is_none());
    assert!(!batched.has_deferred_replies());
    // Every ticket was parsed strictly once even though the 8-reply batch rolled back and replayed.
    for id in 0..8 {
        assert_eq!(
            batched.data_ref().parse_calls.get(&id).copied(),
            Some(1),
            "rollback + single replay must never re-invoke parse for id={id}"
        );
    }
    assert_eq!(tree_nodes(&single), tree_nodes(&batched),);
    assert_eq!(
        single.failed_resources().len(),
        batched.failed_resources().len()
    );
}

#[test]
fn mid_batch_store_write_commits_prior_batch_first() {
    let src_s = BatchSource {
        grants: "secret.keep tok".into(),
        write_store_at: Some((3, "tok".into(), "v2".into())),
        ..Default::default()
    };
    let src_b = BatchSource {
        grants: "secret.keep tok".into(),
        write_store_at: Some((3, "tok".into(), "v2".into())),
        ..Default::default()
    };

    let mut single = boot(wide_grid_plan(7, 7, 1), src_s);
    let mut batched = boot(wide_grid_plan(7, 7, 1), src_b);
    let reqs_s = single.take_requests();
    let reqs_b = batched.take_requests();

    let mut burst = Vec::new();
    for (rs, rb) in reqs_s.into_iter().zip(reqs_b) {
        let id = req_id(&rs);
        let outcome = ok_resp(&format!("v{id}"));
        single.fulfill(rs.ticket, outcome.clone()).unwrap();
        burst.push((rb.ticket, outcome, None));
    }
    let mut it = burst.into_iter();
    let out = batched.fulfill_batch(|_| it.next(), |_| false);
    assert!(out.error.is_none());
    assert_eq!(
        out.receipts.len(),
        3,
        "0..3 + store-writer 3 + 4..7 = 3 commits"
    );
    for id in 0..7 {
        assert_eq!(batched.data_ref().parse_calls.get(&id).copied(), Some(1));
    }
    assert_eq!(batched.store().get("tok"), Some("v2"));
    assert_eq!(single.store().get("tok"), batched.store().get("tok"));
    assert_eq!(tree_nodes(&single), tree_nodes(&batched),);
}

#[test]
fn mid_batch_answer_later_enqueues_continuation_without_dropping() {
    let src_s = BatchSource {
        later_at: Some(3),
        ..Default::default()
    };
    let src_b = BatchSource {
        later_at: Some(3),
        ..Default::default()
    };

    let mut single = boot(wide_grid_plan(7, 7, 1), src_s);
    let mut batched = boot(wide_grid_plan(7, 7, 1), src_b);
    let reqs_s = single.take_requests();
    let reqs_b = batched.take_requests();

    let mut burst = Vec::new();
    for (rs, rb) in reqs_s.into_iter().zip(reqs_b) {
        let id = req_id(&rs);
        let outcome = if id == 3 {
            ok_resp("FIRST_STEP")
        } else {
            ok_resp(&format!("v{id}"))
        };
        single.fulfill(rs.ticket, outcome.clone()).unwrap();
        burst.push((rb.ticket, outcome, None));
    }
    let mut it = burst.into_iter();
    let out = batched.fulfill_batch(|_| it.next(), |_| false);
    assert!(out.error.is_none());
    assert_eq!(
        out.receipts.len(),
        3,
        "0..3 + Answer::Later 3 + 4..7 = 3 commits"
    );
    for id in 0..7 {
        assert_eq!(batched.data_ref().parse_calls.get(&id).copied(), Some(1));
    }

    // Both single and batched emitted the continuation request for id=3.
    let cont_s = single.take_requests();
    let cont_b = batched.take_requests();
    assert_eq!(cont_s.len(), 1);
    assert_eq!(cont_b.len(), 1);
    assert_eq!(cont_s[0].request.url, cont_b[0].request.url);

    single
        .fulfill(cont_s[0].ticket, ok_resp("v3-final"))
        .unwrap();
    let mut cont_it = std::iter::once((cont_b[0].ticket, ok_resp("v3-final"), None));
    let out2 = batched.fulfill_batch(|_| cont_it.next(), |_| false);
    assert!(out2.error.is_none());
    assert_eq!(out2.receipts.len(), 1);
    assert_eq!(tree_nodes(&single), tree_nodes(&batched),);
}

#[test]
fn plain_declared_resources_keep_one_commit_per_reply_llp_1162_d3() {
    let src = r#"component App
  resource r0 = mediaPath(0) as shape string else empty()
  resource r1 = mediaPath(1) as shape string else empty()
  resource r2 = mediaPath(2) as shape string else empty()
  resource r3 = mediaPath(3) as shape string else empty()
  view
    column
      text r0
      text r1
      text r2
      text r3
"#;
    let mut runner = boot(contract::compile(src).unwrap(), BatchSource::default());
    let reqs = runner.take_requests();
    assert_eq!(reqs.len(), 4);
    let seq = runner.seq();
    let mut it = reqs
        .into_iter()
        .map(|r| (r.ticket, ok_resp(&format!("v{}", req_id(&r))), None));
    let out = runner.fulfill_batch(|_| it.next(), |_| false);
    assert!(out.error.is_none());
    assert_eq!(
        out.receipts.len(),
        4,
        "plain resources stay one commit per reply"
    );
    assert_eq!(runner.seq() - seq, 4);
}

#[test]
fn stop_callback_yields_and_defers_remaining_replies_cleanly() {
    // Trigger rollback + single replay, and stop immediately after entry 2 commits.
    let src = r#"component App
  derive keys = range(6)
  resource files = mediaPath(k) for k in keys key=k as shape string
  derive guard = match files.at(4) { case some(v) => v == "TRAP" ? 1 / 0 : 1, case none => 1 }
  view
    column
      text `${guard}`
      for k in range(6) key=k
        text `${match files.at(k) { case some(v) => v, case none => "" }}`
"#;
    let mut runner = boot(contract::compile(src).unwrap(), BatchSource::default());
    let reqs = runner.take_requests();
    let mut it = reqs.into_iter().map(|r| {
        let id = req_id(&r);
        let body = if id == 4 {
            "TRAP".to_string()
        } else {
            format!("v{id}")
        };
        (r.ticket, ok_resp(&body), None)
    });

    let start_seq = runner.seq();
    let out1 = runner.fulfill_batch(|_| it.next(), |r| r.seq() >= start_seq + 2);
    assert!(out1.error.is_none());
    assert_eq!(
        out1.receipts.len(),
        2,
        "stopped right after 2nd replayed reply"
    );
    assert!(
        runner.has_deferred_replies(),
        "remaining replayed entries must wait in deferred_replies"
    );

    // Next turn drains all remaining deferred replies without calling `parse` again.
    let out2 = runner.fulfill_batch(|_| None, |_| false);
    assert!(out2.error.is_none());
    assert!(!runner.has_deferred_replies());
    assert_eq!(out2.receipts.len(), 4, "remaining 4 entries landed");
    for id in 0..6 {
        assert_eq!(
            runner.data_ref().parse_calls.get(&id).copied(),
            Some(1),
            "deferred entries must never re-invoke parse for id={id}"
        );
    }
}
