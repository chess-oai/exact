//! Regression and full-evaluation parity tests for incremental keyed-family
//! settlement edge cases (uploads, scheduling order, owned child rows, retired
//! write overlays, `data_ready` mutation flags, keyed geometry, and rollback).

use super::scale_tests::{reset_work, take_work};
use super::*;
use crate::failure::FailureCode;
use crate::{Answer, DataError, FailureKind, Outcome, Overlaid, Request, Response, Store, Write};
use exact_kernel::Kernel;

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
struct UploadPairSource;

impl DataSource for UploadPairSource {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, _: &[Value]) -> Result<Answer, DataError> {
        match source {
            "upload" => Ok(Answer::stream(
                Request::post_json("https://example.test/upload", "{}").upload_progress(),
            )),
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
            Outcome::Failed { kind, message } => Err(DataError::Failed(
                FailureCode::of_kind(kind),
                message,
                String::new(),
            )),
            other => panic!("unexpected upload outcome: {other:?}"),
        }
    }
}

#[test]
fn failed_upload_leaves_sibling_upload_active() {
    let src = r#"component App
  resource sent = upload(0) for i in [1, 2] key=i as shape string
  action retry
    refresh sent
  view
    text sent.join(",")
"#;
    let (mut fast, mut full) = boot_pair(src, UploadPairSource);
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_eq!(fast_reqs.len(), 2);
    assert_eq!(full_reqs.len(), 2);

    // Fail the second ticket before it started: its shared mark is removed
    // while the first member's upload ticket remains in flight.
    fast.fulfill(fast_reqs[1].ticket, fail_resp("offline"))
        .unwrap();
    full.fulfill(full_reqs[1].ticket, fail_resp("offline"))
        .unwrap();

    // Refresh must keep the first upload in flight and only resend the failed
    // second member, without panicking in debug builds.
    fast.act("retry", vec![]).unwrap();
    full.act("retry", vec![]).unwrap();
    let retry_fast = fast.take_requests();
    let retry_full = full.take_requests();
    assert_eq!(retry_fast.len(), 1);
    assert_eq!(retry_full.len(), 1);
    assert_eq!(fast.pending(), full.pending());
}

#[derive(Clone, Default)]
struct OrderSource {
    calls: usize,
    log: Vec<String>,
}

impl DataSource for OrderSource {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, _: &[Value]) -> Result<Answer, DataError> {
        self.calls += 1;
        self.log.push(source.to_string());
        Ok(Answer::Now(Value::str(&format!("{}", self.calls))))
    }
}

#[test]
fn sparse_preserves_source_call_order_with_unchanged_family() {
    let src = r#"component App
  state n = 0
  resource family = item(i) for i in [1, 2] key=i as shape string
  resource a = call_a(n, family) as shape string
  resource b = call_b(n) as shape string
  action bump
    n = n + 1
  view
    text `${a}/${b}`
"#;
    let (mut fast, mut full) = boot_pair(src, OrderSource::default());
    fast.data().log.clear();
    full.data().log.clear();
    fast.data().calls = 0;
    full.data().calls = 0;

    fast.act("bump", vec![]).unwrap();
    full.act("bump", vec![]).unwrap();

    assert_eq!(fast.data().log, full.data().log);
    assert_eq!(fast.data().log, vec!["call_b", "call_a"]);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[test]
fn sparse_preserves_source_call_order_with_late_shared_arg_and_two_families() {
    let src = r#"component App
  state n = 0
  resource fam1 = call_f1(shared, i) for i in [1] key=i as shape string
  resource fam2 = call_f2(n, i) for i in [1] key=i as shape string
  resource shared = call_shared(n) as shape string
  action bump
    n = n + 1
  view
    text `${fam1.join(",")}|${fam2.join(",")}`
"#;
    let (mut fast, mut full) = boot_pair(src, OrderSource::default());
    fast.data().log.clear();
    full.data().log.clear();

    fast.act("bump", vec![]).unwrap();
    full.act("bump", vec![]).unwrap();

    assert_eq!(fast.data().log, full.data().log);
    assert_eq!(fast.data().log, vec!["call_shared", "call_f1", "call_f2"]);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

    // Also verify chained families (`fam1` reading `fam2` in its args) preserve
    // exact sweep order for downstream resources `use1(fam1)` and `use2(fam2)`
    // even when `fam2` is unchanged and no member is dirty.
    let chained_src = r#"component App
  state n = 0
  resource fam1 = call_f1(fam2, i) for i in [1] key=i as shape string
  resource fam2 = call_f2(i) for i in [1] key=i as shape string
  resource u1 = call_u1(n, fam1) as shape string
  resource u2 = call_u2(n, fam2) as shape string
  action bump
    n = n + 1
  view
    text `${u1}/${u2}`
"#;
    let (mut fast, mut full) = boot_pair(chained_src, OrderSource::default());
    fast.data().log.clear();
    full.data().log.clear();
    fast.act("bump", vec![]).unwrap();
    full.act("bump", vec![]).unwrap();
    assert_eq!(fast.data().log, full.data().log);
    assert_eq!(fast.data().log, vec!["call_u2", "call_u1"]);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[test]
fn boot_sweep_visits_new_family_members_on_next_sweep() {
    let src = r#"component App
  resource a = call_a(hdr) as shape string
  resource fam = call_item(i) for i in [0] key=i as shape string
  resource hdr = call_hdr() as shape string
  view
    text `${a}:${fam.join(",")}:${hdr}`
"#;
    let (mut fast, mut full) = boot_pair(src, OrderSource::default());
    assert_eq!(fast.data().log, vec!["call_hdr", "call_a", "call_item"]);
    assert_eq!(full.data().log, vec!["call_hdr", "call_a", "call_item"]);
}

#[derive(Clone, Default)]
struct ChildGridSource {
    ready_calls: std::rc::Rc<std::cell::Cell<usize>>,
}

impl DataSource for ChildGridSource {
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
                let id = match args.first() {
                    Some(Value::Number(n)) => *n as i64,
                    _ => -1,
                };
                Ok(Answer::Later(Request::get(&format!(
                    "https://img.test/{id}"
                ))))
            }
            "child_tag" => Ok(Answer::Now(Value::str("badge"))),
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
fn owned_child_resource_does_not_disable_incremental_family() {
    for n in [12usize, 120] {
        let src = format!(
            r#"component App
  state show_child = true
  derive shown = range({n})
  resource files = media(i) for i in shown key=i as shape string
  action toggle
    show_child = !show_child
  view
    column
      if show_child
        Badge(id=1)
      text "grid"

component Badge
  props
    id: number
  resource tag = child_tag(id) as shape string
  view
    text tag
"#
        );
        let fast_ready = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let full_ready = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let plan = contract::compile(&src).unwrap();
        let mut fast = Runner::boot(
            plan.clone(),
            ChildGridSource {
                ready_calls: fast_ready.clone(),
            },
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let mut full = Runner::boot(
            plan,
            ChildGridSource {
                ready_calls: full_ready,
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

        // While child with owned resource is mounted, fulfilling one family member stays O(1).
        fast_ready.set(0);
        reset_work();
        let r_fast = fast.fulfill(fast_reqs[0].ticket, ok_resp("p0")).unwrap();
        let work = take_work();
        let ready_mounted = fast_ready.get();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "N={n}: mounted unrelated child resource must not disable incremental family settlement"
        );
        assert!(
            work.copied <= crate::held::LAZY_LIST_LEAF_CAP,
            "N={n}: copied {} elements while child mounted",
            work.copied
        );
        assert!(
            ready_mounted < 6,
            "N={n}: expected O(1) ready() calls while child mounted, got {ready_mounted}"
        );
        let r_full = full.fulfill(full_reqs[0].ticket, ok_resp("p0")).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

        // Unmount child (leaving a `gone` owned row), then fulfill another member: still O(1).
        fast.act("toggle", vec![]).unwrap();
        full.act("toggle", vec![]).unwrap();

        fast_ready.set(0);
        reset_work();
        let r_fast = fast.fulfill(fast_reqs[1].ticket, ok_resp("p1")).unwrap();
        let work = take_work();
        let ready_removed = fast_ready.get();
        assert_eq!(
            (work.rows, work.elements, work.members),
            (0, 0, 1),
            "N={n}: removed child resource must not disable incremental family settlement"
        );
        assert!(
            work.copied <= crate::held::LAZY_LIST_LEAF_CAP,
            "N={n}: copied {} elements after child removed",
            work.copied
        );
        assert!(
            ready_removed < 6,
            "N={n}: expected O(1) ready() calls after child removed, got {ready_removed}"
        );
        let r_full = full.fulfill(full_reqs[1].ticket, ok_resp("p1")).unwrap();
        assert_eq!(r_fast, r_full);
        assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
    }
}

#[derive(Clone, Default)]
struct OverlaySource;

impl DataSource for OverlaySource {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, _: &[Value]) -> Result<Answer, DataError> {
        match source {
            "look" => Ok(Answer::Now(Value::str("server"))),
            "save" => Ok(Answer::Later(Request::post_json(
                "https://example.test/save",
                "{}",
            ))),
            other => Err(DataError::UnknownSource(other.into())),
        }
    }

    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        Ok(Answer::Now(Value::Bool(true)))
    }

    fn overlay(
        &mut self,
        _: &str,
        _: &[Value],
        _: &Value,
        _: &[Write<'_>],
    ) -> Result<Option<Overlaid>, DataError> {
        // `show_landed = true` with `keep: []`: returns overlaid value on the
        // retiring pass, then clears on the next commit.
        Ok(Some(Overlaid {
            value: Value::str("writing"),
            keep: Vec::new(),
        }))
    }
}

#[test]
fn retired_optimistic_write_overlay_clears_on_next_commit() {
    let src = r#"component App
  state tick = 0
  state urls = ["a", "b"]
  resource got = look(u) for u in urls key=u as shape string
  mutation saved as shape bool refreshes got
  action save
    send saved = save()
  action bump
    tick = tick + 1
  view
    text `${tick}:${got.join(",")}`
"#;
    let (mut fast, mut full) = boot_pair(src, OverlaySource);
    fast.act("save", vec![]).unwrap();
    full.act("save", vec![]).unwrap();
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_eq!(fast_reqs.len(), 1);
    assert_eq!(full_reqs.len(), 1);

    // Fulfill the mutation: refreshed members answer "server" while overlay shows
    // "writing" and retires the write.
    fast.fulfill(fast_reqs[0].ticket, ok_resp("")).unwrap();
    full.fulfill(full_reqs[0].ticket, ok_resp("")).unwrap();
    assert!(fast.writes().is_empty());
    assert_eq!(
        fast.shown_resource("got"),
        Some(&Value::list(vec![Value::str("writing"); 2]))
    );
    assert_eq!(fast.shown_resource("got"), full.shown_resource("got"));

    // Next unrelated commit must clear the retired overlay to ["server", "server"].
    fast.act("bump", vec![]).unwrap();
    full.act("bump", vec![]).unwrap();
    assert_eq!(
        full.shown_resource("got"),
        Some(&Value::list(vec![Value::str("server"); 2]))
    );
    assert_eq!(fast.shown_resource("got"), full.shown_resource("got"));
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone)]
struct HeldMutationSource {
    save_ready: bool,
}

impl DataSource for HeldMutationSource {
    fn ready(&self) -> bool {
        self.save_ready
    }

    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, _: &[Value]) -> Result<Answer, DataError> {
        match source {
            "save" => Ok(Answer::Later(Request::post_json(
                "https://example.test/save",
                "{}",
            ))),
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

#[test]
fn data_ready_with_deferred_unsent_mutation_matches_full_in_gate_step() {
    let src = r#"shape Item
  name: string

source item(k: string) as shape Item
  url "https://api.example.test/item/{k}"

component App
  state armed = 0
  resource items = item(k) for k in ["a", "b"] key=k as shape Item
  mutation saved as shape bool
  action do_save
    send saved = save()
  action mark
    armed = armed + 1
  task watch when pending(saved)
    after(10, mark)
  view
    text `${armed}:${items.length}`
"#;
    let (mut fast, mut full) = boot_pair(src, HeldMutationSource { save_ready: false });
    let fast_boot = fast.take_requests();
    let full_boot = full.take_requests();
    assert_eq!(fast_boot.len(), 2);
    assert_eq!(full_boot.len(), 2);
    fast.act("do_save", vec![]).unwrap();
    full.act("do_save", vec![]).unwrap();
    assert_eq!(fast.take_requests().len(), 0);
    assert_eq!(full.take_requests().len(), 0);

    fast.data().save_ready = true;
    full.data().save_ready = true;
    let r_fast = fast.data_ready().unwrap();
    let r_full = full.data_ready().unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(fast.one_shot_armed(), full.one_shot_armed());
    assert_eq!(fast.pending(), full.pending());
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone, Default)]
struct NoData;

impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        panic!("unexpected query {source}");
    }
}

#[test]
fn keyed_geometry_family_updates_current_after_mark_inputs_off() {
    let src = r#"shape Rect
  x: number
  y: number
  width: number
  height: number
shape Hero
  available: bool
  generation: number
  frame: option<Rect>
component App
  state ids = ["a"]
  state tick = 0
  resource gs = exactGeometry(id) for id in ids key=id as shape Hero
  derive fresh = current(gs)
  action add
    ids = ["a", "b"]
  action bump
    tick = tick + 1
  view
    column
      column id="a" width=100 height=10
      column id="b" width=100 height=10
      text `${tick}:${fresh}`
"#;
    let (mut fast, mut full) = boot_pair(src, NoData);
    fast.mark_inputs(true);
    full.mark_inputs(true);

    fast.act("add", vec![]).unwrap();
    full.act("add", vec![]).unwrap();
    assert_eq!(fast.derive("fresh"), Some(&Value::Bool(false)));
    assert_eq!(full.derive("fresh"), Some(&Value::Bool(false)));

    fast.mark_inputs(false);
    full.mark_inputs(false);

    fast.act("bump", vec![]).unwrap();
    full.act("bump", vec![]).unwrap();
    assert_eq!(full.derive("fresh"), Some(&Value::Bool(true)));
    assert_eq!(fast.derive("fresh"), full.derive("fresh"));
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone, Default)]
struct ContinuingReplySource;

impl DataSource for ContinuingReplySource {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, _: &[Value]) -> Result<Answer, DataError> {
        match source {
            "other" => Ok(Answer::Later(Request::get("https://example.test/other/1"))),
            "mut_src" => Ok(Answer::Later(Request::post_json(
                "https://example.test/mut/1",
                "{}",
            ))),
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
            ("other", Outcome::Response(resp)) if resp.body == b"continue" => {
                Ok(Answer::Later(Request::get("https://example.test/other/2")))
            }
            ("mut_src", Outcome::Response(resp)) if resp.body == b"continue" => Ok(Answer::Later(
                Request::post_json("https://example.test/mut/2", "{}"),
            )),
            (_, Outcome::Response(resp)) => Ok(Answer::Now(Value::str(
                std::str::from_utf8(&resp.body).unwrap_or(""),
            ))),
            other => panic!("unexpected continuing outcome: {other:?}"),
        }
    }
}

#[test]
fn mark_inputs_off_and_continuing_resource_reply_keep_geometry_family_current_fresh() {
    let src = r#"shape Rect
  x: number
  y: number
  width: number
  height: number
shape Hero
  available: bool
  generation: number
  frame: option<Rect>
component App
  state ids = ["a"]
  state seen = false
  resource gs = exactGeometry(id) for id in ids key=id as shape Hero
  resource other = other(0) as shape string
  mutation ping as shape string
  action add
    ids = ["a", "b"]
  action send_ping
    send ping = mut_src()
  action capture
    seen = current(gs)
  view
    column
      column id="a" width=100 height=10
      column id="b" width=100 height=10
      text `${seen}:${other}`
"#;
    let plan = contract::compile(src).unwrap();
    let run_case = |via_mutation: bool| -> bool {
        let mut r = Runner::boot(
            plan.clone(),
            ContinuingReplySource,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let init_reqs = r.take_requests();
        assert_eq!(init_reqs.len(), 1);
        let res_ticket = init_reqs[0].ticket;

        r.mark_inputs(true);
        r.act("add", vec![]).unwrap();
        let ticket = if via_mutation {
            r.act("send_ping", vec![]).unwrap();
            let mut_reqs = r.take_requests();
            assert_eq!(mut_reqs.len(), 1);
            mut_reqs[0].ticket
        } else {
            res_ticket
        };
        r.mark_inputs(false);
        // Continuing reply (`Answer::Later` from `parse`): never runs settlement.
        r.fulfill(ticket, ok_resp("continue")).unwrap();
        let next_reqs = r.take_requests();
        assert_eq!(next_reqs.len(), 1);

        r.act("capture", vec![]).unwrap();
        r.slots[1] == Value::Bool(true)
    };
    let from_mutation = run_case(true);
    let from_resource = run_case(false);
    assert!(
        from_mutation,
        "mutation continuation must see current(gs) == true"
    );
    assert_eq!(
        from_resource, from_mutation,
        "continuing resource reply must see the same current(gs) == true as mutation continuation"
    );
}

#[derive(Clone, Default)]
struct RollbackReaderSource;

impl DataSource for RollbackReaderSource {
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
            "item" => {
                let id = match args.first() {
                    Some(Value::Number(n)) => *n as i64,
                    _ => -1,
                };
                // Initial ask does not read `store`, so `store_reader == false`.
                Ok(Answer::Later(Request::get(&format!(
                    "https://item.test/{id}"
                ))))
            }
            "writer" => {
                let n = match args.first() {
                    Some(Value::Number(n)) => *n as i64,
                    _ => 0,
                };
                if n > 0 {
                    store.set("tag", &format!("t{n}"))?;
                }
                Ok(Answer::Now(Value::Number(n as f64)))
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
                let body = std::str::from_utf8(&resp.body).unwrap_or("");
                if body == "read-and-trip" {
                    let _ = store.get("tag");
                    return Ok(Answer::Now(Value::str("trip")));
                }
                Ok(Answer::Now(Value::str(body)))
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }
}

#[test]
fn rolled_back_reply_store_reader_persists_after_published_restore() {
    // `task guard` fails in `gate_step()` AFTER `publish_settlement` succeeds,
    // so `c.published` is `Some` and rollback restores `p.settled`.
    let src = r#"component App
  state rev = 0
  resource files = item(i) for i in [1, 2] key=i as shape string
  resource w = writer(rev) as shape number
  action noop
    rev = rev
  action write_store
    rev = rev + 1
  task guard key=(files.join(",") == "trip," ? 0 / 0 : 1)
    after(100000, noop)
  view
    text `${w}:${files.join(",")}`
"#;
    let (mut fast, _) = boot_pair(src, RollbackReaderSource);
    let fast_reqs = fast.take_requests();
    assert_eq!(fast_reqs.len(), 2);

    // Direct rollback invariant check when `c.published` is `Some`: rolling
    // back a commit that recorded `module_work.reply_reader` must preserve
    // `sf.secret_readers` / `sf.wildcard_store_readers` on the restored
    // `self.settled` immediately (before any follow-up commit).
    let m0 = fast.plan.resources.len();
    assert!(!fast.resources[m0].store_reader);
    assert!(fast.settled.as_ref().is_some_and(|s| s.families[0]
        .as_ref()
        .is_some_and(|sf| !sf.has_any_secret_reader())));
    let cp = fast.checkpoint();
    assert!(
        cp.published.is_some(),
        "keyed task makes checkpoint transactional"
    );
    fast.module_work.reply_reader = Some((m0, crate::StoreReadSet::All));
    fast.conclude::<()>(cp, &Err(RunnerError::Cycle), false);
    assert!(fast.resources[m0].store_reader);
    assert!(
        fast.settled.as_ref().is_some_and(|s| s.families[0]
            .as_ref()
            .is_some_and(|sf| sf.has_wildcard_store_reader())),
        "restored Settled must record rolled-back member store_reader immediately after conclude"
    );

    // Also verify end-to-end parity on a real reply rollback followed by a store write.
    let (mut fast, mut full) = boot_pair(src, RollbackReaderSource);
    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    fast.fulfill(fast_reqs[0].ticket, ok_resp("read-and-trip"))
        .unwrap();
    full.fulfill(full_reqs[0].ticket, ok_resp("read-and-trip"))
        .unwrap();
    assert!(fast.resources[m0].store_reader);
    assert!(
        fast.settled.as_ref().is_some_and(|s| s.families[0]
            .as_ref()
            .is_some_and(|sf| sf.has_any_secret_reader())),
        "Settled must record rolled-back member store_reader"
    );

    // Writing `tag` in Store must re-ask member 0 just as full evaluation does.
    fast.act("write_store", vec![]).unwrap();
    full.act("write_store", vec![]).unwrap();
    assert_eq!(fast.take_requests().len(), full.take_requests().len());
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[test]
fn untaken_branch_to_other_family_matches_full_sweep_order() {
    let src = r#"component App
  state flag = false
  state n = 0
  resource fam1 = call_f1(flag ? fam2.join(",") : "ok", i) for i in [1] key=i as shape string
  resource fam2 = call_f2(i) for i in [1] key=i as shape string
  resource u1 = call_u1(n, fam1) as shape string
  resource u2 = call_u2(n, fam2) as shape string
  action bump
    n = n + 1
  view
    text `${u1}/${u2}`
"#;
    let (mut fast, mut full) = boot_pair(src, OrderSource::default());
    fast.data().log.clear();
    full.data().log.clear();
    fast.act("bump", vec![]).unwrap();
    full.act("bump", vec![]).unwrap();
    // Because `flag` is false, `fam1` does NOT depend on `fam2` in this sweep,
    // so `fam1` and `fam2` both settle on sweep 2 and `call_u1` runs before `call_u2`.
    assert_eq!(fast.data().log, full.data().log);
    assert_eq!(fast.data().log, vec!["call_u1", "call_u2"]);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone, Default)]
struct RuntimeStoreWriteSource {
    observe_log: Vec<String>,
    refuse_stale: bool,
}

impl DataSource for RuntimeStoreWriteSource {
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
            "writer_member" => {
                store.observe_topic("go");
                if store.get("tag").is_none() && self.observe_log.is_empty() {
                    return Ok(Answer::Now(Value::str("init")));
                }
                store.set("tag", "new")?;
                Ok(Answer::Now(Value::str("new")))
            }
            "reader_member" => {
                let tag = store.get("tag").unwrap_or("old").to_string();
                Ok(Answer::Now(Value::str(&tag)))
            }
            "same_family_item" => {
                let id = match args.first() {
                    Some(Value::Number(n)) => *n as i64,
                    _ => -1,
                };
                if id == 0 {
                    store.observe_topic("go");
                    if self.observe_log.is_empty() {
                        return Ok(Answer::Now(Value::str("v0")));
                    }
                    store.set("tag", "v1")?;
                    Ok(Answer::Now(Value::str("v1")))
                } else {
                    let tag = store.get("tag").unwrap_or("v0").to_string();
                    Ok(Answer::Now(Value::str(&tag)))
                }
            }
            "child_writer" => {
                store.observe_topic("go");
                if self.observe_log.is_empty() {
                    return Ok(Answer::Now(Value::str("v0")));
                }
                store.set("tag", "v1")?;
                Ok(Answer::Now(Value::str("v1")))
            }
            "observe" => {
                let s = format!("{args:?}");
                self.observe_log.push(s.clone());
                if self.refuse_stale {
                    let has_new = args.iter().any(|v| {
                        v.as_str() == Some("new")
                            || matches!(v, Value::List(xs) if xs.iter().any(|x| x.as_str() == Some("new")))
                    });
                    let has_old = args.iter().any(|v| {
                        v.as_str() == Some("old")
                            || matches!(v, Value::List(xs) if xs.iter().any(|x| x.as_str() == Some("old")))
                    });
                    if has_new && has_old {
                        return Err(DataError::Unavailable("stale pair".into()));
                    }
                }
                Ok(Answer::Now(Value::str(&s)))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

#[test]
fn runtime_store_write_promotes_later_store_readers_in_sweep() {
    // Case 1: two keyed families where fam1 writes "new" and
    // fam2 reads "tag"; downstream observe refuses stale ("new", "old").
    let two_fams = r#"component App
  resource fam1 = writer_member(i) for i in [1] key=i as shape string
  resource fam2 = reader_member(i) for i in [1] key=i as shape string
  resource after = observe(fam1, fam2) as shape string
  view
    text after
"#;
    let (mut fast, mut full) = boot_pair(
        two_fams,
        RuntimeStoreWriteSource {
            observe_log: Vec::new(),
            refuse_stale: true,
        },
    );
    let r_fast = fast.changed("go");
    let r_full = full.changed("go");
    assert!(r_full.is_ok(), "full evaluation should commit: {r_full:?}");
    assert!(
        r_fast.is_ok(),
        "sparse settlement should commit: {r_fast:?}"
    );
    assert_eq!(r_fast.unwrap(), r_full.unwrap());
    assert_eq!(fast.data().observe_log, full.data().observe_log);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

    // Case 2: same family where m0 writes "v1" on topic "go"
    // and m1 read "tag" at boot, with a trapping consistency derive and observe.
    let same_fam = r#"component App
  resource files = same_family_item(i) for i in [0, 1] key=i as shape string
  derive f0 = match files.at(0) { case some(v) => v, case none => "" }
  derive f1 = match files.at(1) { case some(v) => v, case none => "" }
  derive consistent = f0 == "v1" && f1 == "v0" ? 0 / 0 : 1
  resource after = observe(files) as shape string
  view
    text `${consistent}:${after}`
"#;
    let (mut fast, mut full) = boot_pair(same_fam, RuntimeStoreWriteSource::default());
    let r_fast = fast.changed("go");
    let r_full = full.changed("go");
    assert!(r_full.is_ok(), "full should commit: {r_full:?}");
    assert!(r_fast.is_ok(), "sparse should commit: {r_fast:?}");
    assert_eq!(r_fast.unwrap(), r_full.unwrap());
    assert_eq!(fast.data().observe_log, full.data().observe_log);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

    // Case 3: a live child-owned row (< m_reader) writes to
    // store on topic "go" ahead of a store-reading family member.
    let owned_writer = r#"component App
  state list_on = false
  resource files = reader_member(i) for i in (list_on ? [1] : []) key=i as shape string
  resource after = observe(files) as shape string
  action mount_list
    list_on = true
  view
    column
      WriterChild()
      text `${after}`

component WriterChild
  resource w = child_writer() as shape string
  view
    text w
"#;
    let (mut fast, mut full) = boot_pair(owned_writer, RuntimeStoreWriteSource::default());
    // Child-owned row allocated at boot (< family member allocated on mount_list).
    fast.act("mount_list", vec![]).unwrap();
    full.act("mount_list", vec![]).unwrap();
    fast.data().observe_log.clear();
    full.data().observe_log.clear();
    // Seed one entry so child_writer writes "v1" on topic "go".
    fast.data().observe_log.push("booted".into());
    full.data().observe_log.push("booted".into());
    let r_fast = fast.changed("go").unwrap();
    let r_full = full.changed("go").unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(fast.data().observe_log, full.data().observe_log);
    assert_eq!(fast.shown_resource("files"), full.shown_resource("files"));
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

    // Case 4: interleaved member order `m_reader0 < m_writer < m_reader1`:
    // m_reader1 updates in Pass 1 Sweep 1 and m_reader0 refreshes in Pass 2.
    let interleaved = r#"component App
  state phase = 0
  resource fam2 = reader_member(i) for i in (phase < 2 ? [1] : [1, 2]) key=i as shape string
  resource fam1 = writer_member(i) for i in (phase == 0 ? [] : [1]) key=i as shape string
  resource after = observe(fam1, fam2) as shape string
  action next_phase
    phase = phase + 1
  view
    text after
"#;
    let (mut fast, mut full) = boot_pair(interleaved, RuntimeStoreWriteSource::default());
    // Phase 0 allocates fam2[1] at declared+0; Phase 1 allocates fam1[1] at
    // declared+1; Phase 2 allocates fam2[2] at declared+2 (`m_r0 < m_w < m_r1`).
    fast.act("next_phase", vec![]).unwrap();
    full.act("next_phase", vec![]).unwrap();
    fast.act("next_phase", vec![]).unwrap();
    full.act("next_phase", vec![]).unwrap();
    let d = fast.plan.resources.len();
    assert_eq!(fast.member(d).map(|m| m.family), Some(0));
    assert_eq!(fast.member(d + 1).map(|m| m.family), Some(1));
    assert_eq!(fast.member(d + 2).map(|m| m.family), Some(0));
    fast.data().observe_log.clear();
    full.data().observe_log.clear();
    fast.data().observe_log.push("ready".into());
    full.data().observe_log.push("ready".into());
    let r_fast = fast.changed("go").unwrap();
    let r_full = full.changed("go").unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(fast.data().observe_log, full.data().observe_log);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone, Default)]
struct RefuseActionSource;

impl DataSource for RefuseActionSource {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        match source {
            "thing" => Ok(Answer::Now(Value::str("ok"))),
            "gate_src" => match args.first() {
                Some(Value::Number(n)) if *n > 0.0 => Err(DataError::Unavailable("refused".into())),
                _ => Ok(Answer::Now(Value::str("ready"))),
            },
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

#[test]
fn toggling_mark_inputs_preserves_current_after_rollback() {
    let src = r#"component App
  state bad = 0
  resource r = thing(1) as shape string
  resource g = gate_src(bad) as shape string
  derive cur = current(r)
  action trip
    bad = 1
  view
    text `${r}:${g}:${cur}`
"#;
    let (mut fast, mut full) = boot_pair(src, RefuseActionSource);
    assert!(fast.resources[0].current);
    assert!(full.resources[0].current);

    fast.mark_inputs(true);
    full.mark_inputs(true);

    assert!(fast.act("trip", vec![]).is_err());
    assert!(full.act("trip", vec![]).is_err());
    assert!(
        full.resources[0].current,
        "full: current(r) stays true after rollback"
    );
    assert!(
        fast.resources[0].current,
        "fast: current(r) must stay true after mark_inputs(true) + rollback"
    );

    fast.mark_inputs(false);
    full.mark_inputs(false);
    assert!(fast.act("trip", vec![]).is_err());
    assert!(full.act("trip", vec![]).is_err());
    assert_eq!(fast.resources[0].current, full.resources[0].current);
    assert!(fast.resources[0].current);
}

#[derive(Clone, Default)]
struct DiscardOrderSource {
    discarded: std::rc::Rc<std::cell::RefCell<Vec<u64>>>,
}

impl DataSource for DiscardOrderSource {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        match source {
            "item" => {
                let tag = args.first().and_then(Value::as_str).unwrap_or("");
                let id = match args.get(1) {
                    Some(Value::Number(n)) => *n as u64,
                    _ => 0,
                };
                if tag == "v1" {
                    Ok(Answer::Now(Value::str(&format!("init-{id}"))))
                } else {
                    Ok(Answer::Later(Request::continuation::<
                        crate::host_work::TestWork,
                    >(id)))
                }
            }
            "blocker" => match args.first().and_then(Value::as_str) {
                Some("v2") => Err(DataError::Unavailable("blocked".into())),
                _ => Ok(Answer::Now(Value::str("ok"))),
            },
            other => Err(DataError::UnknownSource(other.into())),
        }
    }

    fn discard(&mut self, token: u64) {
        self.discarded.borrow_mut().push(token);
    }
}

#[test]
fn rollback_discards_staged_continuations_in_resource_row_order() {
    let src = r#"component App
  state ids = [1, 2]
  state tag = "v1"
  resource files = item(tag, i) for i in ids key=i as shape string
  resource block = blocker(tag, files) as shape string
  action reorder_and_fail
    ids = [2, 1]
    tag = "v2"
  view
    text `${block}:${files.join(",")}`
"#;
    let fast_discarded = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let full_discarded = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let plan = contract::compile(src).unwrap();
    let mut fast = Runner::boot(
        plan.clone(),
        DiscardOrderSource {
            discarded: fast_discarded.clone(),
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan,
        DiscardOrderSource {
            discarded: full_discarded.clone(),
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);

    assert!(fast.act("reorder_and_fail", vec![]).is_err());
    assert!(full.act("reorder_and_fail", vec![]).is_err());
    assert_eq!(
        *fast_discarded.borrow(),
        *full_discarded.borrow(),
        "discard order on rollback must match full evaluation"
    );
    assert_eq!(*fast_discarded.borrow(), vec![1, 2]);
}

#[derive(Clone, Default)]
struct ChildProcessAndGallerySource {
    ready_calls: std::rc::Rc<std::cell::Cell<usize>>,
}

impl DataSource for ChildProcessAndGallerySource {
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
            "spawn_worker" => {
                let body = serde_json::json!({
                    "kind": "spawn",
                    "program": "path:worker",
                    "args": [],
                });
                Ok(Answer::Later(Request::process(
                    body.to_string().into_bytes(),
                    true,
                    1 << 20,
                )))
            }
            "media" => {
                let id = match args.first() {
                    Some(Value::Number(n)) => *n as i64,
                    _ => -1,
                };
                Ok(Answer::Later(Request::get(&format!(
                    "https://img.test/{id}"
                ))))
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
            ("media", Outcome::Response(resp)) => Ok(Answer::Now(Value::str(
                std::str::from_utf8(&resp.body).unwrap_or(""),
            ))),
            other => panic!("unexpected parse: {other:?}"),
        }
    }
}

#[test]
fn completed_child_process_does_not_disable_sparse_settlement() {
    let src = r#"component App
  derive shown = range(120)
  resource worker = spawn_worker() as shape string
  resource files = media(i) for i in shown key=i as shape string
  view
    text `${worker}:${files.length}`
"#;
    let fast_ready = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let full_ready = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let plan = contract::compile(src).unwrap();
    let mut fast = Runner::boot(
        plan.clone(),
        ChildProcessAndGallerySource {
            ready_calls: fast_ready.clone(),
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan,
        ChildProcessAndGallerySource {
            ready_calls: full_ready,
        },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);

    let fast_reqs = fast.take_requests();
    let full_reqs = full.take_requests();
    assert_eq!(fast_reqs.len(), 121);
    let fast_child = fast_reqs
        .iter()
        .find(|r| r.request.is_process())
        .expect("child process request");
    let full_child = full_reqs
        .iter()
        .find(|r| r.request.is_process())
        .expect("child process request");
    let fast_media = fast_reqs
        .iter()
        .find(|r| !r.request.is_process())
        .expect("media request");
    let full_media = full_reqs
        .iter()
        .find(|r| !r.request.is_process())
        .expect("media request");

    let close = Outcome::Closed {
        code: 1000,
        reason: serde_json::json!({ "code": 0, "signal": null, "drained": true }).to_string(),
        was_clean: true,
    };
    fast.fulfill(fast_child.ticket, close.clone()).unwrap();
    full.fulfill(full_child.ticket, close).unwrap();
    assert!(!fast.holds(fast_child.ticket));
    assert!(
        fast.child_state(fast_child.ticket).is_some(),
        "retained diagnostics stay available after close"
    );

    // Next unrelated gallery reply must run sparse settlement (O(1) ready calls).
    fast_ready.set(0);
    reset_work();
    let r_fast = fast.fulfill(fast_media.ticket, ok_resp("p0")).unwrap();
    let work = take_work();
    let ready_calls = fast_ready.get();
    assert_eq!(
        (work.rows, work.elements, work.members),
        (0, 0, 1),
        "gallery reply after completed child process must settle incrementally"
    );
    assert!(
        ready_calls < 6,
        "expected O(1) ready() calls after completed child process, got {ready_calls}"
    );
    let r_full = full.fulfill(full_media.ticket, ok_resp("p0")).unwrap();
    assert_eq!(r_fast, r_full);
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}

#[derive(Clone)]
struct BakedAwaitingSource {
    ready: bool,
}

impl DataSource for BakedAwaitingSource {
    fn ready(&self) -> bool {
        self.ready
    }

    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, source: &str, _: &[Value]) -> Result<Answer, DataError> {
        match source {
            "load_detail" => Ok(Answer::Now(Value::str("live"))),
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

#[test]
fn sparse_publish_syncs_pending_when_baked_awaiting_changes() {
    let src = r#"shape Item
  name: string

source item(k: string) as shape Item
  url "https://api.example.test/item/{k}"

component App
  state q = "boot"
  state armed = 0
  resource detail = load_detail(q) as shape string
  resource items = item(k) for k in ["a", "b"] key=k as shape Item
  action set_q(next: string)
    q = next
  action mark
    armed = armed + 1
  task watch when pending(detail)
    after(10, mark)
  view
    text `${detail}:${armed}:${items.length}`
"#;
    let compiled = contract::compile(src).unwrap();
    let mut b = exact_plan::builder::PlanBuilder::from_plan(compiled);
    b.set_resource_initial(exact_plan::ResourcesId(0), &Value::str("cached"));
    b.set_resource_initial_args(exact_plan::ResourcesId(0), &[Value::str("boot")]);
    let plan = b.finish().unwrap();

    let mut fast = Runner::boot(
        plan.clone(),
        BakedAwaitingSource { ready: false },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mut full = Runner::boot(
        plan,
        BakedAwaitingSource { ready: false },
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    full.set_full_evaluation(true);
    let _ = fast.take_requests();
    let _ = full.take_requests();

    assert!(!fast.resources[0].pending);
    assert!(!full.resources[0].pending);
    assert!(!fast.one_shot_armed());
    assert!(!full.one_shot_armed());

    // 1. Changing q off initial_args ("boot" -> "next") sets awaiting = true:
    // pending(detail) must become true and arm `watch`.
    fast.act("set_q", vec![Value::str("next")]).unwrap();
    full.act("set_q", vec![Value::str("next")]).unwrap();
    assert!(full.resources[0].pending);
    assert!(
        fast.resources[0].pending,
        "sparse publish must set pending=true when baked awaiting turns true"
    );
    assert_eq!(fast.one_shot_armed(), full.one_shot_armed());
    assert!(fast.one_shot_armed());
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));

    // 2. Changing q back onto initial_args ("next" -> "boot") clears awaiting:
    // pending(detail) must clear to false and disarm `watch`.
    fast.act("set_q", vec![Value::str("boot")]).unwrap();
    full.act("set_q", vec![Value::str("boot")]).unwrap();
    assert!(!full.resources[0].pending);
    assert!(
        !fast.resources[0].pending,
        "sparse publish must clear pending=false when baked awaiting turns false"
    );
    assert_eq!(fast.one_shot_armed(), full.one_shot_armed());
    assert!(!fast.one_shot_armed());
    assert_eq!(crate::agent::tree(&fast), crate::agent::tree(&full));
}
