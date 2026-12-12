//! Dynamic key-dependency tracking and revision-indexed secret-history scaling
//! tests for keyed resource families (#3126).

use super::scale_tests::{reset_work, take_checkpoint_copies, take_pending_probes, take_work};
use super::*;
use crate::{Answer, DataError, Outcome, Request, Response, Store};
use exact_kernel::Kernel;
use std::rc::Rc;

fn ok_resp(body: &str) -> Outcome {
    Outcome::Response(Response {
        status: 200,
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
    })
}

#[derive(Clone, Default)]
struct ReadyCountSource {
    ready_calls: Rc<std::cell::Cell<usize>>,
}

impl DataSource for ReadyCountSource {
    fn grants(&self) -> &str {
        "process.spawn path:worker\n"
    }

    fn ready(&self) -> bool {
        self.ready_calls.set(self.ready_calls.get() + 1);
        true
    }

    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        match source {
            "media" => {
                let id = args.first().and_then(Value::as_number).unwrap_or(0.0) as usize;
                let hdr = args.get(1).and_then(Value::as_str).unwrap_or("");
                Ok(Answer::Later(Request::get(&format!(
                    "https://example.test/media/{id}?h={hdr}"
                ))))
            }
            "extra_src" => {
                let n = args.first().and_then(Value::as_number).unwrap_or(0.0) as usize;
                Ok(Answer::Now(Value::Number(n as f64)))
            }
            "other_item" => {
                let id = args.first().and_then(Value::as_number).unwrap_or(0.0) as usize;
                let rev = args.get(1).and_then(Value::as_number).unwrap_or(0.0) as usize;
                Ok(Answer::Now(Value::str(&format!("o{id}r{rev}"))))
            }
            "other_async" => {
                let id = args.first().and_then(Value::as_number).unwrap_or(0.0) as usize;
                Ok(Answer::Later(Request::get(&format!(
                    "https://example.test/other/{id}"
                ))))
            }
            "media_flag" => {
                let id = args.first().and_then(Value::as_number).unwrap_or(0.0) as usize;
                let flag = args.get(1).and_then(Value::as_bool).unwrap_or(false);
                Ok(Answer::Later(Request::get(&format!(
                    "https://example.test/media-flag/{id}?f={flag}"
                ))))
            }
            "spawn_worker" => {
                let id = args.first().and_then(Value::as_number).unwrap_or(0.0) as usize;
                let rev = args.get(1).and_then(Value::as_number).unwrap_or(0.0) as usize;
                let body = serde_json::json!({
                    "kind": "spawn",
                    "program": "path:worker",
                    "args": [id.to_string(), rev.to_string()],
                });
                Ok(Answer::Later(Request::process(
                    body.to_string().into_bytes(),
                    true,
                    1 << 20,
                )))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }

    fn parse(
        &mut self,
        _: &mut Store,
        source: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        match (source, outcome) {
            ("spawn_worker", Outcome::Message(_)) => Ok(Answer::Now(Value::str("running"))),
            ("spawn_worker", Outcome::Closed { .. }) => Ok(Answer::Now(Value::str("done"))),
            (_, Outcome::Response(resp)) => Ok(Answer::Now(Value::str(
                std::str::from_utf8(&resp.body).unwrap_or(""),
            ))),
            other => panic!("unexpected parse: {other:?}"),
        }
    }
}

#[test]
fn untaken_key_branch_keeps_single_member_reply_o1() {
    for n in [12usize, 120, 1200] {
        let src = format!(
            r#"component App
  state includeSalt = false
  state salt = 10000
  derive shown = range({n})
  resource files = media(i) for i in shown key=(includeSalt ? extra + i : i) as shape string
  resource extra = extra_src(salt) as shape number
  action enable_salt
    includeSalt = true
  action disable_salt
    includeSalt = false
  action bump_salt
    salt = salt + 1
  view
    text `${{files.length}}:${{extra}}`
"#
        );
        let ready_calls = Rc::new(std::cell::Cell::new(0usize));
        let source = ReadyCountSource {
            ready_calls: Rc::clone(&ready_calls),
        };
        let plan = contract::compile(&src).unwrap();
        let mut fast = Runner::boot(
            plan.clone(),
            source,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let mut full = Runner::boot(
            plan,
            ReadyCountSource::default(),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        full.set_full_evaluation(true);
        let fast_reqs = fast.take_requests();
        let full_reqs = full.take_requests();
        assert_eq!(fast_reqs.len(), n);
        assert_eq!(full_reqs.len(), n);

        // With `includeSalt == false` and `extra` declared after `files`, one
        // member reply must not re-evaluate keys or settle all N members.
        reset_work();
        ready_calls.set(0);
        let r_fast = fast.fulfill(fast_reqs[0].ticket, ok_resp("v0")).unwrap();
        let work = take_work();
        let calls = ready_calls.get();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "N={n}: untaken key branch must keep reply O(1)"
        );
        assert!(
            work.publish_visits <= 6,
            "N={n}: untaken key branch visited {} rows during publish",
            work.publish_visits
        );
        assert!(
            calls <= 6,
            "N={n}: untaken key branch made {calls} DataSource::ready() calls (expected O(1))"
        );
        let r_full = full.fulfill(full_reqs[0].ticket, ok_resp("v0")).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // Changing `extra` while `includeSalt == false` must still keep keys cached.
        reset_work();
        ready_calls.set(0);
        let r_fast = fast.act("bump_salt", vec![]).unwrap();
        let work = take_work();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 0),
            "N={n}: changing unread `extra` while branch untaken must settle 0 members"
        );
        assert!(ready_calls.get() <= 6);
        let r_full = full.act("bump_salt", vec![]).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // Flipping `includeSalt` to true must detect the change and re-key via `extra`.
        let r_fast = fast.act("enable_salt", vec![]).unwrap();
        let r_full = full.act("enable_salt", vec![]).unwrap();
        assert_eq!(r_fast, r_full);
        let salt_fast = fast.take_requests();
        let salt_full = full.take_requests();
        assert_eq!(salt_fast.len(), n);
        assert_eq!(salt_full.len(), n);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // With `includeSalt == true` and `extra` unchanged, a reply still settles
        // only 1 member after deferring for `extra` without re-scanning all keys.
        reset_work();
        ready_calls.set(0);
        let r_fast = fast.fulfill(salt_fast[0].ticket, ok_resp("s0")).unwrap();
        let work = take_work();
        let calls = ready_calls.get();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "N={n}: active key branch with unchanged `extra` must stay O(1)"
        );
        assert!(
            calls <= 6,
            "N={n}: active key branch with unchanged `extra` made {calls} ready() calls"
        );
        let r_full = full.fulfill(salt_full[0].ticket, ok_resp("s0")).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // Changing `extra` while `includeSalt == true` must re-key all N members.
        let r_fast = fast.act("bump_salt", vec![]).unwrap();
        let r_full = full.act("bump_salt", vec![]).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(fast.take_requests().len(), n);
        assert_eq!(full.take_requests().len(), n);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // Turning `includeSalt` back off drops `extra` from `each_reads` again.
        let r_fast = fast.act("disable_salt", vec![]).unwrap();
        let r_full = full.act("disable_salt", vec![]).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(fast.take_requests().len(), n);
        assert_eq!(full.take_requests().len(), n);
        reset_work();
        ready_calls.set(0);
        let r_fast = fast.act("bump_salt", vec![]).unwrap();
        let work = take_work();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 0),
            "N={n}: after disabling salt branch, changing `extra` must settle 0 members"
        );
        assert!(ready_calls.get() <= 6);
        let r_full = full.act("bump_salt", vec![]).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    }
}

#[derive(Clone)]
struct PopulatedHistorySource {
    grants: String,
    names: Rc<Vec<String>>,
}

impl DataSource for PopulatedHistorySource {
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
            "seed_all" => {
                let tick = args.first().and_then(Value::as_number).unwrap_or(0.0) as usize;
                if tick == 1 {
                    for (i, name) in self.names.iter().enumerate() {
                        store.set(name, &format!("init-{i}"))?;
                    }
                } else if tick == 2 {
                    store.set(&self.names[5], "after-full-history")?;
                } else if tick == 3 {
                    // Write then refuse so rollback must restore `changed_by_rev`.
                    store.set(&self.names[7], "rolled-back")?;
                    return Err(DataError::Unavailable("refuse-write".into()));
                }
                Ok(Answer::Now(Value::str(&format!("t{tick}"))))
            }
            "member" => {
                let idx = args.first().and_then(Value::as_number).unwrap_or(0.0) as usize;
                let secret = store.get(&self.names[idx]).unwrap_or("none");
                Ok(Answer::Later(Request::get(&format!(
                    "https://example.test/member/{idx}/{secret}"
                ))))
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
            ("member", Outcome::Response(resp)) => {
                let idx = args.first().and_then(Value::as_number).unwrap_or(0.0) as usize;
                let body = std::str::from_utf8(&resp.body).unwrap_or("");
                if let Some(target) = body.strip_prefix("write:") {
                    let target: usize = target.parse().expect("target index");
                    store.set(&self.names[target], &format!("from-{idx}"))?;
                }
                let secret = store.get(&self.names[idx]).unwrap_or("none");
                Ok(Answer::Now(Value::str(&format!("{body}:{secret}"))))
            }
            other => panic!("unexpected parse: {other:?}"),
        }
    }
}

#[test]
fn populated_secret_history_single_write_scales_o1_and_matches_full() {
    for n in [12usize, 120] {
        let names: Vec<String> = (0..n).map(|i| format!("sec_hist_{i:04}")).collect();
        let grants: String = names.iter().map(|s| format!("secret.keep {s}\n")).collect();
        let src = format!(
            r#"component App
  state tick = 0
  derive shown = range({n})
  resource writer = seed_all(tick) as shape string
  resource files = member(i) for i in shown key=i as shape string
  derive f5 = match files.at(5) {{ case some(v) => v, case none => "" }}
  derive f7 = match files.at(7) {{ case some(v) => v, case none => "" }}
  action set_tick(v: number)
    tick = v
  view
    text `${{writer}}:${{f5}}:${{f7}}:${{files.length}}`
"#
        );
        let source = PopulatedHistorySource {
            grants,
            names: Rc::new(names),
        };
        let plan = contract::compile(&src).unwrap();
        let mut fast = Runner::boot(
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
        let _ = fast.take_requests();
        let _ = full.take_requests();

        // Populate `changed_at` / `changed_by_rev` history for ALL N distinct secrets.
        let r_fast = fast.act("set_tick", vec![Value::Number(1.0)]).unwrap();
        let r_full = full.act("set_tick", vec![Value::Number(1.0)]).unwrap();
        assert_eq!(r_fast, r_full);
        let fast_reqs = fast.take_requests();
        let full_reqs = full.take_requests();
        assert_eq!(fast_reqs.len(), n);
        assert_eq!(full_reqs.len(), n);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // Writing ONLY secret #5 after populating all N secrets must scan O(1)
        // store changes and settle only member #5.
        reset_work();
        let _ = crate::store::take_changed_scan_steps();
        let r_fast = fast.act("set_tick", vec![Value::Number(2.0)]).unwrap();
        let work = take_work();
        let scan_steps = crate::store::take_changed_scan_steps();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "N={n}: single secret write after full history must settle only 1 member"
        );
        assert!(
            scan_steps <= 2,
            "N={n}: single secret write scanned {scan_steps} store history entries (expected O(1))"
        );
        assert!(
            work.publish_visits <= 6,
            "N={n}: single secret write visited {} rows during publish",
            work.publish_visits
        );
        let r_full = full.act("set_tick", vec![Value::Number(2.0)]).unwrap();
        assert_eq!(r_fast, r_full);
        let reask_fast = fast.take_requests();
        let reask_full = full.take_requests();
        assert_eq!(reask_fast.len(), 1);
        assert_eq!(reask_full.len(), 1);
        assert_eq!(reask_fast[0].request.url, reask_full[0].request.url);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // A reply on member #0 whose parser writes secret #5 must scan O(1)
        // history entries and settle only members #0 and #5.
        reset_work();
        let _ = crate::store::take_changed_scan_steps();
        let r_fast = fast
            .fulfill(fast_reqs[0].ticket, ok_resp("write:5"))
            .unwrap();
        let work = take_work();
        let scan_steps = crate::store::take_changed_scan_steps();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 2),
            "N={n}: reply writing secret #5 must settle only members #0 and #5"
        );
        assert!(
            scan_steps <= 2,
            "N={n}: reply writing secret #5 scanned {scan_steps} store history entries"
        );
        let r_full = full
            .fulfill(full_reqs[0].ticket, ok_resp("write:5"))
            .unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(fast.take_requests().len(), 1);
        assert_eq!(full.take_requests().len(), 1);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // A refused action that wrote secret #7 must roll back `changed_by_rev`
        // so a subsequent reply does not spuriously invalidate member #7.
        assert!(fast.act("set_tick", vec![Value::Number(3.0)]).is_err());
        assert!(full.act("set_tick", vec![Value::Number(3.0)]).is_err());
        reset_work();
        let _ = crate::store::take_changed_scan_steps();
        let r_fast = fast.fulfill(fast_reqs[1].ticket, ok_resp("plain")).unwrap();
        let work = take_work();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "N={n}: rolled-back secret write must not leak into subsequent reply"
        );
        assert_eq!(crate::store::take_changed_scan_steps(), 0);
        let r_full = full.fulfill(full_reqs[1].ticket, ok_resp("plain")).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    }
}

#[test]
fn untaken_shared_arg_branch_keeps_single_member_reply_o1() {
    for n in [12usize, 120, 1200] {
        let src = format!(
            r#"component App
  state includeHeader = false
  state otherRev = 0
  derive shown = range({n})
  resource files = media(i, includeHeader ? other.join(",") : "") for i in shown key=i as shape string
  resource other = other_item(k, otherRev) for k in [1, 2] key=k as shape string
  action enable_header
    includeHeader = true
  action disable_header
    includeHeader = false
  action bump_other
    otherRev = otherRev + 1
  view
    text `${{files.length}}:${{other.length}}`
"#
        );
        let ready_calls = Rc::new(std::cell::Cell::new(0usize));
        let source = ReadyCountSource {
            ready_calls: Rc::clone(&ready_calls),
        };
        let plan = contract::compile(&src).unwrap();
        let mut fast = Runner::boot(
            plan.clone(),
            source,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let mut full = Runner::boot(
            plan,
            ReadyCountSource::default(),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        full.set_full_evaluation(true);
        let fast_reqs = fast.take_requests();
        let full_reqs = full.take_requests();
        assert_eq!(fast_reqs.len(), n);
        assert_eq!(full_reqs.len(), n);

        // With `includeHeader == false` and `other` a later-declared keyed family,
        // one thumbnail reply must stay sparse (O(1) members settled and O(1) ready calls).
        reset_work();
        ready_calls.set(0);
        let r_fast = fast.fulfill(fast_reqs[0].ticket, ok_resp("v0")).unwrap();
        let work = take_work();
        let calls = ready_calls.get();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "N={n}: untaken shared-arg branch must keep reply O(1) (ready_calls={calls})"
        );
        assert!(
            calls <= 6,
            "N={n}: untaken shared-arg branch made {calls} DataSource::ready() calls (expected O(1))"
        );
        let r_full = full.fulfill(full_reqs[0].ticket, ok_resp("v0")).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // Changing `other` while `includeHeader == false` must settle 0 `files` members.
        reset_work();
        ready_calls.set(0);
        let r_fast = fast.act("bump_other", vec![]).unwrap();
        let work = take_work();
        assert_eq!(
            work.members, 2,
            "N={n}: changing unread `other` must settle only `other`'s 2 members, not `files`"
        );
        assert!(ready_calls.get() <= 8);
        let r_full = full.act("bump_other", vec![]).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // Flipping `includeHeader` to true must re-request all N members with `other`'s header.
        let r_fast = fast.act("enable_header", vec![]).unwrap();
        let r_full = full.act("enable_header", vec![]).unwrap();
        assert_eq!(r_fast, r_full);
        let hdr_fast = fast.take_requests();
        let hdr_full = full.take_requests();
        assert_eq!(hdr_fast.len(), n);
        assert_eq!(hdr_full.len(), n);
        assert_eq!(hdr_fast[0].request.url, hdr_full[0].request.url);
        assert!(hdr_fast[0].request.url.ends_with("?h=o1r1,o2r1"));
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // While `includeHeader == true` and `other` is unchanged, a reply must
        // still settle only 1 member after deferring for `other`.
        reset_work();
        ready_calls.set(0);
        let r_fast = fast.fulfill(hdr_fast[0].ticket, ok_resp("h0")).unwrap();
        let work = take_work();
        let calls = ready_calls.get();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "N={n}: active shared-arg branch with unchanged `other` must stay O(1)"
        );
        assert!(calls <= 6);
        let r_full = full.fulfill(hdr_full[0].ticket, ok_resp("h0")).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // Changing `other` while `includeHeader == true` must re-request all N `files`.
        let r_fast = fast.act("bump_other", vec![]).unwrap();
        let r_full = full.act("bump_other", vec![]).unwrap();
        assert_eq!(r_fast, r_full);
        let re_fast = fast.take_requests();
        let re_full = full.take_requests();
        assert_eq!(re_fast.len(), n);
        assert_eq!(re_full.len(), n);
        assert!(re_fast[0].request.url.ends_with("?h=o1r2,o2r2"));
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // Disabling `includeHeader` drops `other` from observed shared args again.
        let r_fast = fast.act("disable_header", vec![]).unwrap();
        let r_full = full.act("disable_header", vec![]).unwrap();
        assert_eq!(r_fast, r_full);
        let off_fast = fast.take_requests();
        let off_full = full.take_requests();
        assert_eq!(off_fast.len(), n);
        assert_eq!(off_full.len(), n);
        assert!(off_fast[0].request.url.ends_with("?h="));
        reset_work();
        ready_calls.set(0);
        let r_fast = fast.act("bump_other", vec![]).unwrap();
        let work = take_work();
        assert_eq!(
            work.members, 2,
            "N={n}: after disabling header, changing `other` must settle only `other`"
        );
        assert!(ready_calls.get() <= 8);
        let r_full = full.act("bump_other", vec![]).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    }
}

#[test]
fn live_child_process_keeps_unrelated_family_sparse() {
    for n in [12usize, 120, 1200] {
        let src = format!(
            r#"component App
  derive shown = range({n})
  resource worker = spawn_worker(0) as shape string
  resource files = media(i) for i in shown key=i as shape string
  view
    text `${{worker}}:${{files.length}}`
"#
        );
        let ready_calls = Rc::new(std::cell::Cell::new(0usize));
        let source = ReadyCountSource {
            ready_calls: Rc::clone(&ready_calls),
        };
        let plan = contract::compile(&src).unwrap();
        let mut fast = Runner::boot(
            plan.clone(),
            source,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let mut full = Runner::boot(
            plan,
            ReadyCountSource::default(),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        full.set_full_evaluation(true);
        let fast_reqs = fast.take_requests();
        let full_reqs = full.take_requests();
        assert_eq!(fast_reqs.len(), n + 1);
        assert_eq!(full_reqs.len(), n + 1);
        let fast_worker = fast_reqs.iter().find(|r| r.request.is_process()).unwrap();
        let full_worker = full_reqs.iter().find(|r| r.request.is_process()).unwrap();
        assert!(fast.holds(fast_worker.ticket));
        assert!(full.holds(full_worker.ticket));
        let fast_media = fast_reqs.iter().find(|r| !r.request.is_process()).unwrap();
        let full_media = full_reqs.iter().find(|r| !r.request.is_process()).unwrap();

        // Fulfill one thumbnail while `worker` is still live.
        reset_work();
        ready_calls.set(0);
        let r_fast = fast.fulfill(fast_media.ticket, ok_resp("thumb0")).unwrap();
        let work = take_work();
        let probes = take_pending_probes();
        let calls = ready_calls.get();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "N={n}: live unrelated child process must keep gallery reply O(1) (ready_calls={calls})"
        );
        assert!(
            calls <= 6,
            "N={n}: live unrelated child process made {calls} ready() calls (expected O(1))"
        );
        assert!(
            probes <= 20,
            "N={n}: live unrelated child process made {probes} pending probes (expected O(1))"
        );
        let r_full = full.fulfill(full_media.ticket, ok_resp("thumb0")).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    }
}

#[test]
fn untaken_nested_item_branch_and_multi_arg_keep_single_member_reply_o1() {
    for n in [12usize, 120, 1200] {
        let src = format!(
            r#"component App
  state useExtra = false
  state useNested = false
  state otherRev = 0
  derive shown = range({n})
  resource files = media(i, useNested ? (i == 0 ? other.join(",") : "") : (useExtra ? extra.join(",") : "")) for i in shown key=i as shape string
  resource other = other_item(k, otherRev) for k in [1, 2] key=k as shape string
  resource extra = other_item(k, 9) for k in [3] key=k as shape string
  action enable_extra
    useExtra = true
  action enable_nested
    useNested = true
  action bump_other
    otherRev = otherRev + 1
  view
    text `${{files.length}}:${{other.length}}:${{extra.length}}`
"#
        );
        let ready_calls = Rc::new(std::cell::Cell::new(0usize));
        let plan = contract::compile(&src).unwrap();
        let mut fast = Runner::boot(
            plan.clone(),
            ReadyCountSource {
                ready_calls: Rc::clone(&ready_calls),
            },
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let mut full = Runner::boot(
            plan,
            ReadyCountSource::default(),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        full.set_full_evaluation(true);
        let fast_reqs = fast.take_requests();
        let full_reqs = full.take_requests();
        assert_eq!(fast_reqs.len(), n);
        assert_eq!(full_reqs.len(), n);

        // Neither `other` (inside item-branching arm) nor `extra` is read when
        // both flags are false, so a reply stays sparse on Sweep 1.
        reset_work();
        ready_calls.set(0);
        let r_fast = fast.fulfill(fast_reqs[0].ticket, ok_resp("g0")).unwrap();
        let work = take_work();
        let probes = take_pending_probes();
        assert_eq!((work.rows, work.elements, work.members), (0, 0, 1));
        assert!(ready_calls.get() <= 6);
        assert!(probes <= 20);
        let r_full = full.fulfill(full_reqs[0].ticket, ok_resp("g0")).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // Flip `useExtra` on: `extra` is now read (unchanged on reply), while
        // `other` remains untaken inside the `useNested` arm.
        assert_eq!(
            fast.act("enable_extra", vec![]).unwrap(),
            full.act("enable_extra", vec![]).unwrap()
        );
        let extra_fast = fast.take_requests();
        let extra_full = full.take_requests();
        assert_eq!(extra_fast.len(), n);
        assert_eq!(extra_full.len(), n);
        assert!(extra_fast[0].request.url.ends_with("?h=o3r9"));
        // Even with `useExtra == true` and `other` changing, `other` is still
        // untaken (and `i` was never read in the taken branch) so bumping
        // `other` must settle only `other`'s 2 members, not `files`.
        reset_work();
        ready_calls.set(0);
        let r_fast = fast.act("bump_other", vec![]).unwrap();
        let work = take_work();
        assert_eq!(work.members, 2);
        assert!(ready_calls.get() <= 8);
        let r_full = full.act("bump_other", vec![]).unwrap();
        assert_eq!(r_fast, r_full);

        // Flip `useNested` on and bump `other`: member 0 must re-request with `other`.
        assert_eq!(
            fast.act("enable_nested", vec![]).unwrap(),
            full.act("enable_nested", vec![]).unwrap()
        );
        let nested_fast = fast.take_requests();
        let nested_full = full.take_requests();
        assert_eq!(nested_fast.len(), n);
        assert_eq!(nested_full.len(), n);
        assert_eq!(nested_fast[0].request.url, nested_full[0].request.url);
        assert!(nested_fast[0].request.url.ends_with("?h=o1r1,o2r1"));
        assert!(nested_fast[1].request.url.ends_with("?h="));
        assert_eq!(
            fast.act("bump_other", vec![]).unwrap(),
            full.act("bump_other", vec![]).unwrap()
        );
        let bumped_fast = fast.take_requests();
        let bumped_full = full.take_requests();
        assert_eq!(bumped_fast.len(), 1);
        assert_eq!(bumped_full.len(), 1);
        assert!(bumped_fast[0].request.url.ends_with("?h=o1r2,o2r2"));
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    }
}

#[test]
fn keyed_child_family_and_refused_child_keep_unrelated_family_sparse() {
    for n in [12usize, 120, 1200] {
        let src = format!(
            r#"component App
  state rev = 0
  derive shown = range({n})
  resource workers = spawn_worker(w, rev) for w in [0, 1] key=w as shape string
  resource files = media(i) for i in shown key=i as shape string
  action bump_worker
    rev = rev + 1
  view
    text `${{workers.length}}:${{files.length}}`
"#
        );
        let ready_calls = Rc::new(std::cell::Cell::new(0usize));
        let plan = contract::compile(&src).unwrap();
        let mut fast = Runner::boot(
            plan.clone(),
            ReadyCountSource {
                ready_calls: Rc::clone(&ready_calls),
            },
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let mut full = Runner::boot(
            plan,
            ReadyCountSource::default(),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        full.set_full_evaluation(true);
        let fast_reqs = fast.take_requests();
        let full_reqs = full.take_requests();
        assert_eq!(fast_reqs.len(), n + 2);
        assert_eq!(full_reqs.len(), n + 2);
        let fast_workers: Vec<_> = fast_reqs
            .iter()
            .filter(|r| r.request.is_process())
            .collect();
        let full_workers: Vec<_> = full_reqs
            .iter()
            .filter(|r| r.request.is_process())
            .collect();
        let fast_media: Vec<_> = fast_reqs
            .iter()
            .filter(|r| !r.request.is_process())
            .collect();
        let full_media: Vec<_> = full_reqs
            .iter()
            .filter(|r| !r.request.is_process())
            .collect();
        assert_eq!(fast_workers.len(), 2);

        // 1. Live keyed child rows activate individually while `files` stays sparse.
        reset_work();
        ready_calls.set(0);
        let r_fast = fast.fulfill(fast_media[0].ticket, ok_resp("t0")).unwrap();
        let work = take_work();
        let probes = take_pending_probes();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 3),
            "N={n}: only the 2 live child members + 1 thumbnail member should settle"
        );
        assert!(ready_calls.get() <= 8);
        assert!(probes <= 24);
        let r_full = full.fulfill(full_media[0].ticket, ok_resp("t0")).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // 2. Model-tool origin tries to re-ask `workers`: both children are kept
        // running and their new args are recorded in `processes.refused`.
        let r_fast = fast
            .as_cause(crate::runner::provenance::Cause::model_tool(), |r| {
                r.act_named("bump_worker", vec![])
            })
            .unwrap();
        let r_full = full
            .as_cause(crate::runner::provenance::Cause::model_tool(), |r| {
                r.act_named("bump_worker", vec![])
            })
            .unwrap();
        assert_eq!(r_fast, r_full);
        assert!(fast.take_requests().is_empty());
        assert!(full.take_requests().is_empty());
        assert!(fast.holds(fast_workers[0].ticket) && fast.holds(fast_workers[1].ticket));
        assert_eq!(
            fast.journal().collect::<Vec<_>>(),
            full.journal().collect::<Vec<_>>()
        );

        // 3. Close both workers so `processes.live` is empty while `processes.refused`
        // still tracks both worker rows; a thumbnail reply must still stay sparse.
        let close = Outcome::Closed {
            code: 1000,
            reason: serde_json::json!({ "code": 0, "signal": null, "drained": true }).to_string(),
            was_clean: true,
        };
        for w in 0..2 {
            let r_fast = fast.fulfill(fast_workers[w].ticket, close.clone()).unwrap();
            let r_full = full.fulfill(full_workers[w].ticket, close.clone()).unwrap();
            assert_eq!(r_fast, r_full);
        }
        assert!(fast.take_requests().is_empty());
        assert!(full.take_requests().is_empty());

        reset_work();
        ready_calls.set(0);
        let r_fast = fast.fulfill(fast_media[1].ticket, ok_resp("t1")).unwrap();
        let work = take_work();
        let probes = take_pending_probes();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 3),
            "N={n}: refused child rows activate individually while unrelated family stays sparse"
        );
        assert!(ready_calls.get() <= 8);
        assert!(probes <= 24);
        let r_full = full.fulfill(full_media[1].ticket, ok_resp("t1")).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    }
}

#[test]
fn dirty_member_bit_deduplicates_in_constant_time_and_clears_cleanly() {
    let n = 1200usize;
    let src = format!(
        r#"component App
  derive shown = range({n})
  resource files = media(i) for i in shown key=i as shape string
  view
    text `${{files.length}}`
"#
    );
    let plan = contract::compile(&src).unwrap();
    let mut runner = Runner::boot(
        plan,
        ReadyCountSource::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let reqs = runner.take_requests();
    assert_eq!(reqs.len(), n);
    assert!(runner.dirty_members.is_empty());
    assert!(runner.resources.iter().all(|row| !row.dirty));

    let declared = runner.plan.resources.len();
    for m in declared..runner.resources.len() {
        runner.mark_member_dirty(m);
        runner.mark_member_dirty(m);
    }
    assert_eq!(runner.dirty_members.len(), n);
    assert!(runner.resources[declared..].iter().all(|row| row.dirty));
    runner.clear_dirty_members();
    assert!(runner.dirty_members.is_empty());
    assert!(runner.resources.iter().all(|row| !row.dirty));
}

#[test]
fn refused_child_process_replacement_rolls_back_children_cleanly() {
    let src = r#"component App
  state rev = 0
  state other = 0
  resource worker = spawn_worker(0, rev) as shape string
  task guard key=(rev > 0 ? 0 / 0 : 1)
    change(noop)
  action noop
    other = other
  action replace_and_fail
    rev = rev + 1
  action bump_other
    other = other + 1
  view
    text `${worker}:${other}`
"#;
    let plan = contract::compile(src).unwrap();
    let mut fast = Runner::boot(
        plan.clone(),
        ReadyCountSource::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan,
        ReadyCountSource::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_eq!(fast_reqs.len(), 1);
    assert_eq!(full_reqs.len(), 1);
    let orig_ticket = fast_reqs[0].ticket;
    assert!(fast.child_state(orig_ticket).is_some());

    // Replacing `spawn_worker(0, 0)` with `spawn_worker(0, 1)` runs
    // `publish_settlement` + `note_child`, then rolls back when the keyed task
    // traps `0 / 0` in `gate_step()`.
    assert!(fast.act("replace_and_fail", vec![]).is_err());
    assert!(full.act("replace_and_fail", vec![]).is_err());
    assert!(fast.holds(orig_ticket));
    assert!(
        fast.child_state(orig_ticket).is_some(),
        "rollback must restore original ticket in processes.children"
    );

    // Next unrelated commit must not panic in `live_children_in_sync` and must
    // still protect the original child under non-App origin.
    assert_eq!(
        fast.act("bump_other", vec![]).unwrap(),
        full.act("bump_other", vec![]).unwrap()
    );
    assert!(fast.holds(orig_ticket));
    assert!(fast
        .as_cause(crate::runner::provenance::Cause::model_tool(), |r| {
            r.act_named("replace_and_fail", vec![])
        })
        .is_err());
    assert!(fast.holds(orig_ticket));
    assert!(fast.child_state(orig_ticket).is_some());
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[test]
fn sparse_gated_child_process_close_under_tool_preserves_pending_and_parity() {
    let src = r#"component App
  state run = true
  state tick = 0
  derive shown = range(12)
  resource worker = spawn_worker(0, 0) when run as shape string
  resource files = media(i) for i in shown key=i as shape string
  derive wp = pending(worker)
  action close_gate
    run = false
  action bump
    tick = tick + 1
  view
    text `${worker}:${files.length}:${wp}:${tick}`
"#;
    let plan = contract::compile(src).unwrap();
    let mut fast = Runner::boot(
        plan.clone(),
        ReadyCountSource::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan,
        ReadyCountSource::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_eq!(fast_reqs.len(), 13);
    assert_eq!(full_reqs.len(), 13);
    let fast_media: Vec<_> = fast_reqs
        .iter()
        .filter(|r| !r.request.is_process())
        .collect();
    let full_media: Vec<_> = full_reqs
        .iter()
        .filter(|r| !r.request.is_process())
        .collect();

    // Closing the gate under Tool origin hits `holds_child` on `worker` before
    // its stream's first message commits (`in_flight() == true`).
    let r_fast = fast
        .as_cause(crate::runner::provenance::Cause::model_tool(), |r| {
            r.act_named("close_gate", vec![])
        })
        .unwrap();
    let r_full = full
        .as_cause(crate::runner::provenance::Cause::model_tool(), |r| {
            r.act_named("close_gate", vec![])
        })
        .unwrap();
    assert_eq!(r_fast, r_full);
    assert!(fast.resources[0].pending && full.resources[0].pending);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    assert_eq!(
        fast.journal().collect::<Vec<_>>(),
        full.journal().collect::<Vec<_>>()
    );

    // A follow-up Tool commit keeps `worker` held (`pending == true`), whereas
    // an App-origin thumbnail reply cancels the closed child (`pending == false`),
    // both matching full evaluation identically.
    let r_fast = fast
        .as_cause(crate::runner::provenance::Cause::model_tool(), |r| {
            r.act_named("bump", vec![])
        })
        .unwrap();
    let r_full = full
        .as_cause(crate::runner::provenance::Cause::model_tool(), |r| {
            r.act_named("bump", vec![])
        })
        .unwrap();
    assert_eq!(r_fast, r_full);
    assert!(fast.resources[0].pending && full.resources[0].pending);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

    let r_fast = fast.fulfill(fast_media[0].ticket, ok_resp("t0")).unwrap();
    let r_full = full.fulfill(full_media[0].ticket, ok_resp("t0")).unwrap();
    assert_eq!(r_fast, r_full);
    assert!(!fast.resources[0].pending && !full.resources[0].pending);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    assert_eq!(
        fast.journal().collect::<Vec<_>>(),
        full.journal().collect::<Vec<_>>()
    );
}

#[test]
fn pending_read_before_item_branch_waits_once_for_later_family() {
    for n in [12usize, 120, 1200] {
        let src = format!(
            r#"component App
  state rev = 1
  derive shown = range({n})
  resource files = media(later.length + (i < 0 ? 0 : i)) for i in shown key=i as shape string
  resource later = other_item(k, rev) for k in [1, 2] key=k as shape string
  action bump_later
    rev = rev + 1
  view
    text `${{files.length}}:${{later.length}}`
"#
        );
        let ready_calls = Rc::new(std::cell::Cell::new(0usize));
        let plan = contract::compile(&src).unwrap();
        let mut fast = Runner::boot(
            plan.clone(),
            ReadyCountSource {
                ready_calls: Rc::clone(&ready_calls),
            },
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let mut full = Runner::boot(
            plan,
            ReadyCountSource::default(),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        full.set_full_evaluation(true);
        let fast_reqs = fast.take_requests();
        let full_reqs = full.take_requests();
        assert_eq!(fast_reqs.len(), n);
        assert_eq!(full_reqs.len(), n);

        reset_work();
        ready_calls.set(0);
        let r_fast = fast.fulfill(fast_reqs[0].ticket, ok_resp("ok0")).unwrap();
        let work = take_work();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "N={n}: pending read before item branch must wait once and stay O(1)"
        );
        assert!(
            ready_calls.get() <= 6,
            "N={n}: expected O(1) ready() calls, got {}",
            ready_calls.get()
        );
        let r_full = full.fulfill(full_reqs[0].ticket, ok_resp("ok0")).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    }
}

#[test]
fn pending_flag_dependency_ignores_value_changes_while_flag_unchanged() {
    for n in [12usize, 120, 1200] {
        // Test both declaration orders: `other` before `files`, and `other` after `files`.
        for other_first in [true, false] {
            let decls = if other_first {
                r#"  resource other = other_async(k) for k in [0, 1] key=k as shape string
  resource files = media_flag(i, pending(other)) for i in shown key=i as shape string"#
            } else {
                r#"  resource files = media_flag(i, pending(other)) for i in shown key=i as shape string
  resource other = other_async(k) for k in [0, 1] key=k as shape string"#
            };
            let src = format!(
                r#"component App
  derive shown = range({n})
{decls}
  view
    text `${{files.length}}:${{other.length}}`
"#
            );
            let ready_calls = Rc::new(std::cell::Cell::new(0usize));
            let plan = contract::compile(&src).unwrap();
            let mut fast = Runner::boot(
                plan.clone(),
                ReadyCountSource {
                    ready_calls: Rc::clone(&ready_calls),
                },
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            let mut full = Runner::boot(
                plan,
                ReadyCountSource::default(),
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            full.set_full_evaluation(true);
            let fast_reqs = fast.take_requests();
            let full_reqs = full.take_requests();
            assert_eq!(fast_reqs.len(), n + 2);
            assert_eq!(full_reqs.len(), n + 2);
            let fast_other: Vec<_> = fast_reqs
                .iter()
                .filter(|r| r.request.url.contains("/other/"))
                .collect();
            let full_other: Vec<_> = full_reqs
                .iter()
                .filter(|r| r.request.url.contains("/other/"))
                .collect();
            assert_eq!(fast_other.len(), 2);

            // Answering the first `other` member changes `other`'s value while
            // `pending(other)` stays `true`: `files` must not re-settle.
            reset_work();
            ready_calls.set(0);
            let r_fast = fast.fulfill(fast_other[0].ticket, ok_resp("o0")).unwrap();
            let work = take_work();
            assert_eq!(
                (work.rows, work.elements, work.members),
                (0, 0, 1),
                "N={n} other_first={other_first}: unchanged pending(other) must settle only other[0]"
            );
            assert!(
                ready_calls.get() <= 6,
                "N={n} other_first={other_first}: expected O(1) ready() calls, got {}",
                ready_calls.get()
            );
            let r_full = full.fulfill(full_other[0].ticket, ok_resp("o0")).unwrap();
            assert_eq!(r_fast, r_full);
            assert!(fast.take_requests().is_empty());
            assert!(full.take_requests().is_empty());
            assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

            // Answering the second `other` member flips `pending(other)` to
            // `false`: `files` must re-ask all N members and match full.
            let r_fast = fast.fulfill(fast_other[1].ticket, ok_resp("o1")).unwrap();
            let r_full = full.fulfill(full_other[1].ticket, ok_resp("o1")).unwrap();
            assert_eq!(r_fast, r_full);
            let fast_reasks = fast.take_requests();
            let full_reasks = full.take_requests();
            assert_eq!(fast_reasks.len(), n);
            assert_eq!(full_reasks.len(), n);
            assert!(fast_reasks[0].request.url.ends_with("?f=false"));
            assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
        }
    }

    // `current(other)` and `failed(other)` also stay independent of `other`'s
    // values and of `pending(other)` when their own flags do not change.
    let src = r#"component App
  derive shown = range(120)
  resource other = other_async(k) for k in [0, 1] key=k as shape string
  resource by_cur = media_flag(i, current(other)) for i in shown key=i as shape string
  resource by_fail = media_flag(i, failed(other)) for i in shown key=i as shape string
  action retry_other
    refresh other
  view
    text `${by_cur.length}:${by_fail.length}:${other.length}`
"#;
    let ready_calls = Rc::new(std::cell::Cell::new(0usize));
    let plan = contract::compile(src).unwrap();
    let mut fast = Runner::boot(
        plan.clone(),
        ReadyCountSource {
            ready_calls: Rc::clone(&ready_calls),
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan,
        ReadyCountSource::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    let fast_other: Vec<_> = fast_reqs
        .iter()
        .filter(|r| r.request.url.contains("/other/"))
        .collect();
    let full_other: Vec<_> = full_reqs
        .iter()
        .filter(|r| r.request.url.contains("/other/"))
        .collect();
    // Answering first `other` member leaves `current(other) == false` and
    // `failed(other) == false`: neither `by_cur` nor `by_fail` re-settles.
    reset_work();
    ready_calls.set(0);
    let r_fast = fast.fulfill(fast_other[0].ticket, ok_resp("a")).unwrap();
    assert_eq!(take_work().members, 1);
    assert!(ready_calls.get() <= 6);
    let r_full = full.fulfill(full_other[0].ticket, ok_resp("a")).unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    // Answering second `other` member flips `current(other)` to `true` while
    // `failed(other)` stays `false`: only `by_cur` re-asks, not `by_fail`.
    reset_work();
    let r_fast = fast.fulfill(fast_other[1].ticket, ok_resp("b")).unwrap();
    assert_eq!(take_work().members, 121);
    let r_full = full.fulfill(full_other[1].ticket, ok_resp("b")).unwrap();
    assert_eq!(r_fast, r_full);
    let fast_reasks = fast.take_requests();
    let full_reasks = full.take_requests();
    assert_eq!(fast_reasks.len(), 120);
    assert_eq!(full_reasks.len(), 120);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    // Refreshing `other` flips `pending(other)` to `true` while `current(other)`
    // stays `true` and `failed(other)` stays `false`: neither `by_cur` nor
    // `by_fail` re-settles.
    reset_work();
    ready_calls.set(0);
    let r_fast = fast.act("retry_other", vec![]).unwrap();
    assert_eq!(take_work().members, 2);
    assert!(ready_calls.get() <= 8);
    let r_full = full.act("retry_other", vec![]).unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[test]
fn transactional_checkpoint_rollback_stays_o1_and_restores_exact_state() {
    let mut baseline_copies: Option<usize> = None;
    for n in [12usize, 120, 1200] {
        let src = format!(
            r#"component App
  state bad = false
  state dummy = 0
  derive shown = range({n})
  resource files = media(i) for i in shown key=i as shape string
  task guard key=(bad ? 0 / 0 : 1)
    change(noop)
  action noop
    dummy = dummy
  action fail_tx
    bad = true
  view
    text `${{files.length}}`
"#
        );
        let plan = contract::compile(&src).unwrap();
        let mut fast = Runner::boot(
            plan.clone(),
            ReadyCountSource::default(),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let mut full = Runner::boot(
            plan,
            ReadyCountSource::default(),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        full.set_full_evaluation(true);
        let fast_reqs = fast.take_requests();
        let full_reqs = full.take_requests();
        assert_eq!(fast_reqs.len(), n);

        // Even with a keyed task making `Checkpoint::published` Some, a single
        // reply records constant O(1) rollback copies across N=12/120/1,200.
        reset_work();
        let r_fast = fast.fulfill(fast_reqs[0].ticket, ok_resp("v0")).unwrap();
        let copies = take_checkpoint_copies();
        let expected = *baseline_copies.get_or_insert(copies);
        assert!(copies <= 16, "N={n}: expected O(1) copies, got {copies}");
        assert_eq!(
            copies, expected,
            "N={n}: copies must stay constant across N"
        );
        let r_full = full.fulfill(full_reqs[0].ticket, ok_resp("v0")).unwrap();
        assert_eq!(r_fast, r_full);

        // A refused transactional commit restores resources, pending, origins,
        // and settled identically, and the next reply still succeeds in O(1).
        assert!(fast.act("fail_tx", vec![]).is_err());
        assert!(full.act("fail_tx", vec![]).is_err());
        assert_eq!(fast.pending(), full.pending());
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        reset_work();
        let r_fast = fast
            .fulfill(fast_reqs[n - 1].ticket, ok_resp("vlast"))
            .unwrap();
        assert_eq!(take_work().members, 1);
        let r_full = full
            .fulfill(full_reqs[n - 1].ticket, ok_resp("vlast"))
            .unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(fast.pending(), full.pending());
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    }
}

#[test]
fn settled_checkpoint_survives_replace_none_then_some_and_nested_rollback() {
    let src = r#"component App
  derive shown = range(4)
  resource files = media(i) for i in shown key=i as shape string
  view
    text `${files.length}`
"#;
    let plan = contract::compile(src).unwrap();
    let mut r = Runner::boot(
        plan,
        ReadyCountSource::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let _ = r.take_requests();

    // `Some -> None -> Some` inside one checkpoint must commit without losing depth.
    let cp = r.settled_checkpoint();
    r.replace_settled(None);
    r.settle(false).unwrap();
    assert!(r.settled.is_some());
    r.settled_commit(cp);

    // Same transition rolled back must restore the original snapshot cleanly.
    let orig_rev = r.settled.as_ref().unwrap().store_revision;
    let cp = r.settled_checkpoint();
    r.replace_settled(None);
    r.settle(false).unwrap();
    r.settled_rollback(cp);
    assert_eq!(r.settled.as_ref().unwrap().store_revision, orig_rev);

    // Nested checkpoint: inner replaces and commits, outer rolls back to original.
    let cp_outer = r.settled_checkpoint();
    let cp_inner = r.settled_checkpoint();
    r.replace_settled(None);
    r.settle(false).unwrap();
    r.settled_commit(cp_inner);
    r.settled_rollback(cp_outer);
    assert_eq!(r.settled.as_ref().unwrap().store_revision, orig_rev);
}
