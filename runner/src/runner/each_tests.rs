//! Keyed resource families (`each.rs`): source-change refreshes, uploads,
//! clock-driven keys/arguments, and row reuse.
use super::*;
use crate::{
    Answer, CallOrigin, DataError, Message, Outcome, Request, RequestOut, ResourceChange, Response,
    Store,
};
use exact_kernel::{CommitReceipt, Kernel};

#[path = "each_diff_tests.rs"]
mod diff;

const POSTS: &str = r#"shape Got
  phase: string
component App
  state keys = ["a", "b"]
  state revision = "0"
  resource selection = post("selection", "0") as shape Got
  derive members = keys.filter(k => k != selection.phase).concat(["c"].filter(k => k == selection.phase))
  resource got = post(k, revision) for k in members key=k as shape Got
  resource plain = post("plain", revision) as shape Got
  action show(xs: string[])
    keys = xs
  action revise(next: string)
    revision = next
  derive phases = got.map(g => g.phase).join(",")
  derive waiting = pending(got)
  derive fresh = current(got)
  view
    column
      text phases
      text plain.phase
"#;

#[derive(Default)]
struct Posts {
    selection: &'static str,
    next_keys: Option<String>,
    write_tag: Option<String>,
    seen_revisions: Vec<String>,
    store_write_order: Vec<String>,
}

impl DataSource for Posts {
    fn grants(&self) -> &str {
        "secret.keep keys\nsecret.keep write_tag\nprocess.spawn path:t3\n"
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
            "store_keys" => {
                let raw = store.get("keys").unwrap_or("a");
                let items = raw
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(Value::str)
                    .collect();
                return Ok(Answer::Now(Value::record(vec![Value::list(items)])));
            }
            "sync_keys" => {
                return Ok(Answer::Later(Request::get("https://example.test/sync")));
            }
            "osc_read" => {
                let phase = match (args[0].as_str().unwrap(), store.get("keys")) {
                    ("go", None) => "same1",
                    _ => "same0",
                };
                return Ok(Answer::Now(Value::record(vec![Value::str(phase)])));
            }
            "osc_write" => {
                if args[0].as_str().unwrap() == "go" && store.get("keys").is_none() {
                    store.set("keys", "back")?;
                }
                return Ok(Answer::Now(Value::record(vec![Value::str("done")])));
            }
            "write_store" => {
                if let Some(tag) = self.write_tag.take() {
                    store.set("write_tag", &tag)?;
                    self.store_write_order.push("write".into());
                }
                return Ok(Answer::Now(Value::record(vec![Value::str("done")])));
            }
            "child" => {
                let body = serde_json::json!({
                    "kind": "spawn",
                    "program": "path:t3",
                    "args": [args[0].as_str().unwrap()],
                });
                return Ok(Answer::Later(Request::process(
                    body.to_string().into_bytes(),
                    true,
                    1 << 20,
                )));
            }
            "post" => {}
            other => return Err(DataError::UnknownSource(other.into())),
        }
        if args.is_empty() {
            return Ok(Answer::stream(
                Request::post_json("https://example.test/upload", "{}").upload_progress(),
            ));
        }
        let key = args[0].as_str().unwrap();
        if key == "selection" {
            return Ok(Answer::Now(Value::record(vec![Value::str(self.selection)])));
        }
        if key == "store-a" || key == "store-read" {
            let _ = store.get("keys");
            let _ = store.get("write_tag");
        }
        let url = format!("https://example.test/{key}");
        let revision = args.get(1).and_then(Value::as_str).unwrap_or("");
        if key == "store-read" {
            self.store_write_order.push(format!("get:{revision}"));
        }
        if key == "a" || key == "store-a" || key == "store-read" {
            self.seen_revisions.push(revision.to_string());
        }
        Ok(match (key, revision) {
            ("read" | "fresh" | "store-read", _) | (_, "get") => Answer::Later(Request::get(&url)),
            (k, "post" | "fail") if k.starts_with("upload") => {
                Answer::Later(Request::post_json(&url, revision))
            }
            (k, _) if k.starts_with("upload") => {
                Answer::stream(Request::post_json(&url, "{}").upload_progress())
            }
            (_, "same0" | "same1") => Answer::Later(Request::post_json(&url, "{}")),
            _ => Answer::Later(Request::post_json(&url, revision)),
        })
    }

    fn parse(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        if source == "child" {
            return Ok(match outcome {
                Outcome::Message(m) => Answer::Now(Value::record(vec![Value::str(&m.event)])),
                Outcome::Closed { .. } => {
                    Answer::Later(Request::get("https://example.test/child-final"))
                }
                Outcome::Response(reply) => {
                    let phase = std::str::from_utf8(&reply.body).unwrap();
                    Answer::Now(Value::record(vec![Value::str(phase)]))
                }
                Outcome::Failed { message, .. } => return Err(DataError::Unavailable(message)),
                other => panic!("unexpected child outcome: {other:?}"),
            });
        }
        let Outcome::Response(reply) = outcome else {
            if let Outcome::Failed { message, .. } = outcome {
                return Err(DataError::Unavailable(message));
            }
            panic!("expected a test reply");
        };
        if source == "sync_keys" {
            if let Some(next) = self.next_keys.take() {
                store.set("keys", &next)?;
                return Ok(Answer::Later(Request::get(
                    "https://example.test/sync-next",
                )));
            }
        }
        let phase = std::str::from_utf8(&reply.body).unwrap();
        Ok(Answer::Now(Value::record(vec![Value::str(phase)])))
    }
}

fn boot_posts(plan: exact_plan::Plan) -> Runner<Posts> {
    boot_posts_with(plan, Posts::default())
}

fn boot_posts_with(plan: exact_plan::Plan, source: Posts) -> Runner<Posts> {
    Runner::boot(
        plan,
        source,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn boot_with_clock(
    plan: exact_plan::Plan,
    live_clock: bool,
) -> (Runner<Posts>, std::rc::Rc<std::cell::Cell<f64>>) {
    let mut r = boot_posts(plan);
    let clock = std::rc::Rc::new(std::cell::Cell::new(0.0));
    if live_clock {
        let read = std::rc::Rc::clone(&clock);
        r.set_live_clock(Some(Box::new(move || read.get())));
    }
    (r, clock)
}

fn post_key(post: &RequestOut) -> &str {
    assert_eq!(post.request.method, "POST");
    request_key(post)
}

fn request_key(request: &RequestOut) -> &str {
    request
        .request
        .url
        .strip_prefix("https://example.test/")
        .unwrap()
}

fn reply(post: &RequestOut) -> Outcome {
    Outcome::Response(Response {
        status: 200,
        headers: Vec::new(),
        body: request_key(post).as_bytes().to_vec(),
    })
}

#[test]
fn a_source_change_asks_idle_members_and_marks_a_member_with_a_post_out() {
    let plan = contract::compile(POSTS).unwrap();
    let mut r = boot_posts(plan);
    let boot = r.take_requests();
    let a = boot.iter().find(|post| post_key(post) == "a").unwrap();
    for post in boot.iter().filter(|post| post_key(post) != "a") {
        r.fulfill(post.ticket, reply(post)).unwrap().unwrap();
    }
    assert_eq!(r.pending().len(), 1);
    assert_eq!(r.derive("waiting"), Some(&Value::Bool(true)));
    assert_eq!(r.derive("fresh"), Some(&Value::Bool(false)));
    assert!(r.take_requests().is_empty());

    r.data().selection = "c";
    r.announce_source("post");
    let (commits, error) = r.apply_announced_sources();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(commits.len(), 1);
    let changed = r.take_requests();
    assert_eq!(
        changed.iter().map(post_key).collect::<Vec<_>>(),
        ["plain", "b", "c"]
    );
    assert!(changed.iter().all(|post| post.forced));
    assert!(r.holds(a.ticket));

    r.fulfill(a.ticket, reply(a)).unwrap().unwrap();
    let after_reply = r.take_requests();
    assert_eq!(after_reply.iter().map(post_key).collect::<Vec<_>>(), ["a"]);
    assert!(after_reply[0].forced);
    assert_eq!(r.derive("phases"), Some(&Value::str("a,b,")));
    assert_eq!(r.derive("waiting"), Some(&Value::Bool(true)));
    assert_eq!(r.derive("fresh"), Some(&Value::Bool(false)));
    for post in changed.iter().chain(&after_reply) {
        r.fulfill(post.ticket, reply(post)).unwrap().unwrap();
    }
    assert!(r.take_requests().is_empty());
    assert_eq!(r.derive("phases"), Some(&Value::str("a,b,c")));
    assert_eq!(r.derive("waiting"), Some(&Value::Bool(false)));
    assert_eq!(r.derive("fresh"), Some(&Value::Bool(true)));
}

#[test]
fn a_source_change_with_only_in_flight_members_keeps_tickets_and_departed_refresh() {
    let plan = contract::compile(
        r#"shape Got
  phase: string
component App
  state keys = ["a", "b", "read"]
  resource got = post(k, "0") for k in keys key=k as shape Got
  action show(xs: string[])
    keys = xs
  view
    text got.map(g => g.phase).join(",")
"#,
    )
    .unwrap();
    let mut r = boot_posts(plan);
    let boot = r.take_requests();
    let read = boot.iter().find(|req| request_key(req) == "read").unwrap();
    r.fulfill(read.ticket, reply(read)).unwrap().unwrap();
    r.act(
        "show",
        vec![Value::list(vec![Value::str("a"), Value::str("b")])],
    )
    .unwrap();
    assert_eq!(r.pending().len(), 2);
    assert!(r.take_requests().is_empty());

    for _ in 0..2 {
        r.announce_source("post");
        let (commits, error) = r.apply_announced_sources();
        assert!(error.is_none(), "{error:?}");
        assert_eq!(commits.len(), 1);
        assert!(r.take_requests().is_empty());
    }
    assert!(
        r.refresh_next.is_empty(),
        "departed row must not stay in refresh_next: {:?}",
        r.refresh_next
    );

    // A member taking the departed row does not inherit a refresh owed to the departed row.
    r.act(
        "show",
        vec![Value::list(vec![
            Value::str("a"),
            Value::str("b"),
            Value::str("read"),
        ])],
    )
    .unwrap();
    let restored = r.take_requests();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].request.method, "GET");
    assert_eq!(request_key(&restored[0]), "read");
    assert!(
        !restored[0].forced,
        "member reusing a departed row must not inherit a forced refresh"
    );
    r.fulfill(restored[0].ticket, reply(&restored[0]))
        .unwrap()
        .unwrap();

    for post in boot.iter().filter(|req| request_key(req) != "read") {
        assert!(r.holds(post.ticket));
        r.fulfill(post.ticket, reply(post)).unwrap().unwrap();
        let again = r.take_requests();
        assert_eq!(
            again.iter().map(post_key).collect::<Vec<_>>(),
            [post_key(post)]
        );
        assert!(again[0].forced);
        r.fulfill(again[0].ticket, reply(post)).unwrap().unwrap();
        assert!(r.take_requests().is_empty());
    }
    assert!(r.pending().is_empty());

    // A poisoned runner still reports poison on a source change even when every member waits.
    let mut poisoned = boot_posts(
        contract::compile(
            r#"shape Got
  phase: string
component App
  resource got = post(k, "0") for k in ["a"] key=k as shape Got
  view
    text got.map(g => g.phase).join(",")
"#,
        )
        .unwrap(),
    );
    let _ = poisoned.take_requests();
    poisoned.poisoned = true;
    assert!(matches!(
        poisoned.changed(ResourceChange::Source("post")),
        Err(RunnerError::Poisoned)
    ));
}

#[test]
fn a_source_change_refreshes_an_empty_family_and_its_reused_row() {
    let plan = contract::compile(
        r#"shape Got
  phase: string
component App
  state keys = ["read"]
  resource got = post(k, "0") for k in keys key=k as shape Got
  action show(xs: string[])
    keys = xs
  view
    text got.map(g => g.phase).join(",")
"#,
    )
    .unwrap();
    let mut r = boot_posts(plan);
    let first = r.take_requests().pop().unwrap();
    r.fulfill(first.ticket, reply(&first)).unwrap().unwrap();
    r.act("show", vec![Value::list(vec![])]).unwrap();
    for _ in 0..2 {
        r.announce_source("post");
        let (commits, error) = r.apply_announced_sources();
        assert!(error.is_none(), "{error:?}");
        assert_eq!(commits.len(), 1);
        assert!(r.take_requests().is_empty());
    }
    assert!(
        r.refresh_next.is_empty(),
        "departed row must not stay in refresh_next: {:?}",
        r.refresh_next
    );
    r.act("show", vec![Value::list(vec![Value::str("read")])])
        .unwrap();
    let requests = r.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].request.method, "GET");
    assert_eq!(requests[0].request.url, first.request.url);
    assert!(!requests[0].forced);
}

#[test]
fn a_source_change_handles_in_flight_and_completed_member_uploads() {
    let plan = contract::compile(
        r#"shape Got
  phase: string
component App
  resource selection = post("selection", "0") as shape Got
  resource got = post(k, selection.phase) for k in ["upload"] key=k as shape Got
  view
    text got.map(g => g.phase).join(",")
"#,
    )
    .unwrap();
    // In-flight upload whose arguments switch to a GET must bypass cache.
    let mut live = boot_posts(plan.clone());
    let upload = live.take_requests().pop().unwrap();
    assert!(upload.request.upload_progress);
    assert!(live
        .changed(ResourceChange::Source("post"))
        .unwrap()
        .is_some());
    assert!(live.take_requests().is_empty());
    assert!(live.holds(upload.ticket));
    live.data().selection = "get";
    assert!(live
        .changed(ResourceChange::Source("post"))
        .unwrap()
        .is_some());
    let requests = live.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].request.method, "GET");
    assert!(
        requests[0].forced,
        "GET replacing an in-flight upload must bypass cache"
    );

    // Completed upload keeps its answer at unchanged arguments and bypasses cache on GET.
    let mut done = boot_posts(plan);
    let upload = done.take_requests().pop().unwrap();
    assert!(upload.request.upload_progress);
    done.fulfill(upload.ticket, reply(&upload))
        .unwrap()
        .unwrap();
    assert!(done.take_requests().is_empty());

    assert!(done
        .changed(ResourceChange::Source("post"))
        .unwrap()
        .is_some());
    assert!(done.take_requests().is_empty());

    done.data().selection = "get";
    assert!(done
        .changed(ResourceChange::Source("post"))
        .unwrap()
        .is_some());
    let requests = done.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].request.method, "GET");
    assert!(requests[0].forced);
    let get = &requests[0];
    done.fulfill(get.ticket, reply(get)).unwrap().unwrap();

    done.data().selection = "";
    assert!(done
        .changed(ResourceChange::Source("post"))
        .unwrap()
        .is_some());
    assert!(done.take_requests().is_empty());

    // A standalone 0-arg upload family produces no empty commit, matching main.
    let standalone = contract::compile(
        r#"shape Got
  phase: string
component App
  resource got = post() for k in ["a"] key=k as shape Got
  view
    text got.map(g => g.phase).join(",")
"#,
    )
    .unwrap();
    let mut solo = boot_posts(standalone);
    let upload = solo.take_requests().pop().unwrap();
    assert!(upload.request.upload_progress);
    assert!(
        solo.changed(ResourceChange::Source("post"))
            .unwrap()
            .is_none(),
        "in-flight standalone upload needs no commit"
    );
    solo.fulfill(upload.ticket, reply(&upload))
        .unwrap()
        .unwrap();
    assert!(
        solo.changed(ResourceChange::Source("post"))
            .unwrap()
            .is_none(),
        "completed standalone upload needs no commit"
    );
    assert!(solo.take_requests().is_empty());
}

#[test]
fn a_source_change_marks_an_ordinary_post_pending_over_a_completed_upload() {
    let with_sibling = contract::compile(
        r#"shape Got
  phase: string
component App
  state mode = ""
  resource got = post(k, mode) for k in ["upload", "b"] key=k as shape Got
  action set_mode(next: string)
    mode = next
  view
    text got.map(g => g.phase).join(",")
"#,
    )
    .unwrap();
    let mut r = boot_posts(with_sibling);
    for req in r.take_requests() {
        r.fulfill(req.ticket, reply(&req)).unwrap().unwrap();
    }
    r.act("set_mode", vec![Value::str("post")]).unwrap();
    let started = r.take_requests();
    let upload_post = started
        .iter()
        .find(|req| post_key(req) == "upload")
        .unwrap()
        .clone();
    assert!(!upload_post.request.upload_progress);
    let b_post = started.iter().find(|req| post_key(req) == "b").unwrap();
    r.fulfill(b_post.ticket, reply(b_post)).unwrap().unwrap();
    assert!(r.take_requests().is_empty());

    // With an idle sibling: mark the pending ordinary POST instead of duplicating it.
    assert!(r.changed(ResourceChange::Source("post")).unwrap().is_some());
    let on_change = r.take_requests();
    assert_eq!(
        on_change.iter().map(post_key).collect::<Vec<_>>(),
        ["b"],
        "ordinary POST over completed upload must not be duplicated"
    );
    assert!(on_change[0].forced);
    assert!(r.holds(upload_post.ticket));

    r.fulfill(upload_post.ticket, reply(&upload_post))
        .unwrap()
        .unwrap();
    let after_reply = r.take_requests();
    assert_eq!(
        after_reply.iter().map(post_key).collect::<Vec<_>>(),
        ["upload"]
    );
    assert!(after_reply[0].forced);

    // Alone (no sibling): keeps the pending POST and refreshes once on reply.
    let solo_plan = contract::compile(
        r#"shape Got
  phase: string
component App
  state mode = ""
  resource got = post(k, mode) for k in ["upload"] key=k as shape Got
  action set_mode(next: string)
    mode = next
  view
    text got.map(g => g.phase).join(",")
"#,
    )
    .unwrap();
    let mut solo = boot_posts(solo_plan);
    let upload = solo.take_requests().pop().unwrap();
    assert!(upload.request.upload_progress);
    solo.fulfill(upload.ticket, reply(&upload))
        .unwrap()
        .unwrap();
    solo.act("set_mode", vec![Value::str("post")]).unwrap();
    let post = solo.take_requests().pop().unwrap();
    assert!(!post.request.upload_progress);
    assert!(solo
        .changed(ResourceChange::Source("post"))
        .unwrap()
        .is_some());
    assert!(solo.take_requests().is_empty());
    assert!(solo.holds(post.ticket));
    solo.fulfill(post.ticket, reply(&post)).unwrap().unwrap();
    let after_solo = solo.take_requests();
    assert_eq!(
        after_solo.iter().map(post_key).collect::<Vec<_>>(),
        ["upload"],
        "solo member's ordinary POST must refresh after its reply"
    );
    assert!(after_solo[0].forced);
    solo.fulfill(after_solo[0].ticket, reply(&after_solo[0]))
        .unwrap()
        .unwrap();
    // Return to the completed upload answer, then fail an ordinary POST over it:
    // a source change must retry the failed ordinary POST.
    solo.act("set_mode", vec![Value::str("")]).unwrap();
    assert!(solo.take_requests().is_empty());
    solo.act("set_mode", vec![Value::str("fail")]).unwrap();
    let failing = solo.take_requests().pop().unwrap();
    assert!(!failing.request.upload_progress);
    solo.fulfill(
        failing.ticket,
        Outcome::Failed {
            kind: crate::FailureKind::Network,
            message: "offline".into(),
        },
    )
    .unwrap()
    .unwrap();
    assert!(solo.take_requests().is_empty());
    assert!(solo
        .changed(ResourceChange::Source("post"))
        .unwrap()
        .is_some());
    let retried = solo.take_requests();
    assert_eq!(retried.iter().map(post_key).collect::<Vec<_>>(), ["upload"]);
    assert!(retried[0].forced);

    // Plain resource displaying a completed upload with an ordinary POST in flight.
    let plain_plan = contract::compile(
        r#"shape Got
  phase: string
component App
  state mode = ""
  resource plain = post("upload", mode) as shape Got
  action set_mode(next: string)
    mode = next
  view
    text plain.phase
"#,
    )
    .unwrap();
    let mut plain = boot_posts(plain_plan);
    let upload = plain.take_requests().pop().unwrap();
    assert!(upload.request.upload_progress);
    plain
        .fulfill(upload.ticket, reply(&upload))
        .unwrap()
        .unwrap();
    plain.act("set_mode", vec![Value::str("post")]).unwrap();
    let post = plain.take_requests().pop().unwrap();
    assert!(!post.request.upload_progress);
    assert!(plain
        .changed(ResourceChange::Source("post"))
        .unwrap()
        .is_none());
    assert!(plain.holds(post.ticket));
    plain.fulfill(post.ticket, reply(&post)).unwrap().unwrap();
    let after_plain = plain.take_requests();
    assert_eq!(
        after_plain.iter().map(post_key).collect::<Vec<_>>(),
        ["upload"]
    );
    assert!(after_plain[0].forced);
}

#[test]
fn a_source_change_settles_clock_driven_family_arguments_and_keys() {
    let upload_to_get = contract::compile(
        r#"shape Got
  phase: string
component App
  resource got = post(k, performanceNow() < 250 ? "" : "get") for k in ["upload"] key=k as shape Got
  view
    text got.map(g => g.phase).join(",")
"#,
    )
    .unwrap();
    for live_clock in [false, true] {
        let (mut r, clock) = boot_with_clock(upload_to_get.clone(), live_clock);
        let upload = r.take_requests().pop().unwrap();
        assert!(upload.request.upload_progress);
        r.fulfill(upload.ticket, reply(&upload)).unwrap().unwrap();
        assert!(r.take_requests().is_empty());
        if live_clock {
            clock.set(300.0);
        } else {
            assert!(r.advance(300.0).unwrap().is_empty());
        }
        let commit = r.changed(ResourceChange::Source("post")).unwrap();
        assert!(commit.is_some(), "live_clock={live_clock}");
        let requests = r.take_requests();
        assert_eq!(requests.len(), 1, "live_clock={live_clock}");
        assert_eq!(requests[0].request.method, "GET", "live_clock={live_clock}");
        assert!(requests[0].forced, "live_clock={live_clock}");
    }

    // All live members waiting on ordinary POSTs while the clock adds a key.
    let growing_keys = contract::compile(
        r#"shape Got
  phase: string
component App
  derive keys = performanceNow() < 250 ? ["a"] : ["a", "b"]
  resource got = post(k, "0") for k in keys key=k as shape Got
  view
    text got.map(g => g.phase).join(",")
"#,
    )
    .unwrap();
    for live_clock in [false, true] {
        let (mut r, clock) = boot_with_clock(growing_keys.clone(), live_clock);
        let a = r.take_requests().pop().unwrap();
        assert_eq!(post_key(&a), "a");
        assert!(
            r.changed(ResourceChange::Source("post")).unwrap().is_some(),
            "family settles on source change (live_clock={live_clock})"
        );
        assert!(r.take_requests().is_empty());
        assert!(r.holds(a.ticket));
        if live_clock {
            clock.set(300.0);
        } else {
            assert!(r.advance(300.0).unwrap().is_empty());
        }
        assert!(
            r.changed(ResourceChange::Source("post")).unwrap().is_some(),
            "live_clock={live_clock}"
        );
        let added = r.take_requests();
        assert_eq!(
            added.iter().map(post_key).collect::<Vec<_>>(),
            ["b"],
            "live_clock={live_clock}"
        );
        assert!(added[0].forced, "live_clock={live_clock}");
        assert!(
            r.holds(a.ticket),
            "in-flight member must not be duplicated (live_clock={live_clock})"
        );
        r.fulfill(a.ticket, reply(&a)).unwrap().unwrap();
        let after_a = r.take_requests();
        assert_eq!(
            after_a.iter().map(post_key).collect::<Vec<_>>(),
            ["a"],
            "live_clock={live_clock}"
        );
        assert!(after_a[0].forced, "live_clock={live_clock}");
    }
}

#[test]
fn a_source_change_settles_clock_driven_plain_resource_after_aged_upload_failure() {
    let plan = contract::compile(
        r#"shape Got
  phase: string
component App
  state key = "upload-0"
  resource plain = post(performanceNow() < 250 ? key : "fresh", "0") as shape Got
  action set_key(next: string)
    key = next
  view
    text plain.phase
"#,
    )
    .unwrap();
    let mut r = boot_posts(plan);
    let first = r.take_requests().pop().unwrap();
    assert!(first.request.upload_progress);
    r.fulfill(first.ticket, reply(&first)).unwrap().unwrap();
    // Age "upload-0" past ANSWERS_KEPT so its ledger entry becomes UploadEnd::Gone.
    for n in 1..=super::super::uploads::ANSWERS_KEPT + 1 {
        r.act("set_key", vec![Value::str(&format!("upload-{n}"))])
            .unwrap();
        let upload = r.take_requests().pop().unwrap();
        assert!(upload.request.upload_progress);
        r.fulfill(upload.ticket, reply(&upload)).unwrap().unwrap();
    }
    // Display a non-upload answer, then fail against the aged upload mark.
    r.act("set_key", vec![Value::str("read")]).unwrap();
    let read = r.take_requests().pop().unwrap();
    assert_eq!(read.request.method, "GET");
    r.fulfill(read.ticket, reply(&read)).unwrap().unwrap();
    r.act("set_key", vec![Value::str("upload-0")]).unwrap();
    assert!(r.take_requests().is_empty());
    assert_eq!(
        r.resources[0].failed_args,
        Some(vec![Value::str("upload-0"), Value::str("0")])
    );
    assert_eq!(
        r.resources[0].failed_why.as_ref().map(|f| f.reason()),
        Some("already-sent")
    );

    assert!(r.advance(300.0).unwrap().is_empty());
    assert!(r.changed(ResourceChange::Source("post")).unwrap().is_some());
    let requests = r.take_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].request.method, "GET");
    assert_eq!(request_key(&requests[0]), "fresh");
    assert!(requests[0].forced);
}

#[test]
fn a_source_change_leaves_carried_upload_failures_standing() {
    let plan = contract::compile(
        r#"shape Got
  phase: string
component App
  resource plain = post("upload", "") as shape Got
  view
    text plain.phase
"#,
    )
    .unwrap();
    // Case 1: unconfirmed carried upload (UploadEnd::Sent -> interrupted).
    let mut before_sent = boot_posts(plan.clone());
    let in_flight = before_sent.take_requests().pop().unwrap();
    assert!(in_flight.request.upload_progress);
    let carried_sent = before_sent.carry();
    let mut after_sent = Runner::boot_carrying(
        plan.clone(),
        Posts::default(),
        Kernel::with_monospace(),
        &carried_sent,
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(after_sent.take_requests().is_empty());
    assert_eq!(
        after_sent.resources[0]
            .failed_why
            .as_ref()
            .map(|f| f.reason()),
        Some("interrupted")
    );
    let journal_before = after_sent.journal().count();
    assert!(
        after_sent
            .changed(ResourceChange::Source("post"))
            .unwrap()
            .is_none(),
        "carried Sent upload failure must stand on source change"
    );
    assert_eq!(after_sent.journal().count(), journal_before);

    // Case 2: carried upload answer whose shape changed (UploadEnd::Answered -> shape failure).
    let mut before_shape = boot_posts(plan);
    let upload = before_shape.take_requests().pop().unwrap();
    before_shape
        .fulfill(upload.ticket, reply(&upload))
        .unwrap()
        .unwrap();
    let carried_answered = before_shape.carry();
    let changed_shape = contract::compile(
        r#"shape Got
  count: number
component App
  resource plain = post("upload", "") as shape Got
  view
    text (plain.count > 0 ? "ok" : "zero")
"#,
    )
    .unwrap();
    let mut after_shape = Runner::boot_carrying(
        changed_shape,
        Posts::default(),
        Kernel::with_monospace(),
        &carried_answered,
        Default::default(),
        "/",
    )
    .unwrap();
    assert!(after_shape.take_requests().is_empty());
    assert_eq!(
        after_shape.resources[0].failed_why.as_ref().map(|f| f.code),
        Some(crate::failure::FailureCode::Shape)
    );
    assert_eq!(
        after_shape.resources[0]
            .failed_why
            .as_ref()
            .map(|f| f.reason()),
        Some("interrupted")
    );
    let journal_before = after_shape.journal().count();
    assert!(
        after_shape
            .changed(ResourceChange::Source("post"))
            .unwrap()
            .is_none(),
        "carried shape-mismatched upload failure must stand on source change"
    );
    assert_eq!(after_shape.journal().count(), journal_before);
}

#[test]
fn a_source_change_mounts_a_member_added_by_a_pending_store_write() {
    let plan = contract::compile(
        r#"shape Got
  phase: string
shape Keys
  items: string[]
component App
  resource keys = store_keys() as shape Keys
  resource sync = sync_keys() as shape Got
  resource got = post(k, "0") for k in keys.items key=k as shape Got
  derive phases = got.map(g => g.phase).join(",")
  view
    column
      text phases
      text sync.phase
"#,
    )
    .unwrap();
    // Keep `a`'s original ticket pending, send exactly one forced POST for `b`,
    // and re-ask `a` once forced after its reply lands.
    let mut r = boot_posts(plan);
    let boot = r.take_requests();
    let a = boot
        .iter()
        .find(|req| request_key(req) == "a")
        .unwrap()
        .clone();
    let sync = boot
        .iter()
        .find(|req| request_key(req) == "sync")
        .unwrap()
        .clone();
    assert_eq!(a.request.method, "POST");
    r.data().next_keys = Some("a,b".into());
    r.fulfill(sync.ticket, reply(&sync)).unwrap().unwrap();
    let sync_follow = r.take_requests();
    assert_eq!(
        sync_follow.iter().map(request_key).collect::<Vec<_>>(),
        ["sync-next"]
    );
    assert!(r.holds(a.ticket));

    assert!(r.changed(ResourceChange::Source("post")).unwrap().is_some());
    let on_change = r.take_requests();
    assert_eq!(
        on_change.iter().map(post_key).collect::<Vec<_>>(),
        ["b"],
        "newly mounted member must be sent once while pending `a` stays in flight"
    );
    assert!(on_change[0].forced);
    assert!(r.holds(a.ticket), "`a`'s original ticket must be kept");

    r.fulfill(a.ticket, reply(&a)).unwrap().unwrap();
    let after_a = r.take_requests();
    assert_eq!(after_a.iter().map(post_key).collect::<Vec<_>>(), ["a"]);
    assert!(after_a[0].forced);

    for req in on_change.iter().chain(&after_a) {
        r.fulfill(req.ticket, reply(req)).unwrap().unwrap();
    }
    assert!(r.take_requests().is_empty());
    assert_eq!(r.derive("phases"), Some(&Value::str("a,b")));
}

#[test]
fn a_source_change_keeps_cache_bypass_when_a_sibling_replaces_a_pending_member() {
    let plan = contract::compile(
        r#"shape Got
  phase: string
component App
  resource selection = post("selection", "0") as shape Got
  resource got = post(k, selection.phase) for k in ["a", "b"] key=k as shape Got
  view
    text got.map(g => g.phase).join(",")
"#,
    )
    .unwrap();
    let mut r = boot_posts(plan);
    let boot = r.take_requests();
    let a = boot
        .iter()
        .find(|req| post_key(req) == "a")
        .unwrap()
        .clone();
    let b = boot.iter().find(|req| post_key(req) == "b").unwrap();
    r.fulfill(b.ticket, reply(b)).unwrap().unwrap();
    assert!(r.take_requests().is_empty());

    r.data().selection = "get";
    let commit = r.changed(ResourceChange::Source("post")).unwrap();
    assert!(commit.is_some());
    assert!(!r.holds(a.ticket));
    let requests = r.take_requests();
    assert_eq!(
        requests.iter().map(request_key).collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert!(requests.iter().all(|req| req.request.method == "GET"));
    assert!(
        requests.iter().all(|req| req.forced),
        "replacement GET must bypass cache"
    );
    for req in requests {
        r.fulfill(req.ticket, reply(&req)).unwrap().unwrap();
    }
    assert!(
        r.take_requests().is_empty(),
        "mark goes with the replaced ticket"
    );
}

#[test]
fn a_source_change_keeps_an_equal_pending_post_when_a_sibling_moves_arguments() {
    let plan = contract::compile(
        r#"shape Got
  phase: string
component App
  resource selection = post("selection", "0") as shape Got
  resource plain = post("plain", selection.phase) as shape Got
  resource got = post(k, selection.phase) for k in ["a"] key=k as shape Got
  view
    column
      text got.map(g => g.phase).join(",")
      text plain.phase
"#,
    )
    .unwrap();
    let mut r = boot_posts_with(
        plan.clone(),
        Posts {
            selection: "same0",
            ..Default::default()
        },
    );
    let boot = r.take_requests();
    let plain = boot
        .iter()
        .find(|req| post_key(req) == "plain")
        .unwrap()
        .clone();
    let member = boot
        .iter()
        .find(|req| post_key(req) == "a")
        .unwrap()
        .clone();

    // Synchronous sibling changes arguments while both sources produce the exact same POST.
    r.data().selection = "same1";
    assert!(r.changed(ResourceChange::Source("post")).unwrap().is_some());
    assert!(r.changed(ResourceChange::Source("post")).unwrap().is_some());
    let on_change = r.take_requests();
    assert!(
        on_change.is_empty(),
        "equal POST must keep its ticket instead of re-issuing: {on_change:?}"
    );
    assert!(r.holds(plain.ticket), "plain resource kept its ticket");
    assert!(r.holds(member.ticket), "keyed member must keep its ticket");

    r.fulfill(plain.ticket, reply(&plain)).unwrap().unwrap();
    let after_plain = r.take_requests();
    assert_eq!(
        after_plain.iter().map(post_key).collect::<Vec<_>>(),
        ["plain"]
    );
    assert!(after_plain[0].forced);

    r.fulfill(member.ticket, reply(&member)).unwrap().unwrap();
    let after_member = r.take_requests();
    assert_eq!(after_member.iter().map(post_key).collect::<Vec<_>>(), ["a"]);
    assert!(after_member[0].forced);

    for req in after_plain.iter().chain(&after_member) {
        r.fulfill(req.ticket, reply(req)).unwrap().unwrap();
    }
    assert!(r.take_requests().is_empty());
    assert!(r.pending().is_empty());

    // After keeping an equal POST, a subsequent change to a different request still bypasses cache.
    let mut r2 = boot_posts_with(
        plan,
        Posts {
            selection: "same0",
            ..Default::default()
        },
    );
    let boot2 = r2.take_requests();
    let member2 = boot2
        .iter()
        .find(|req| post_key(req) == "a")
        .unwrap()
        .clone();
    let plain2 = boot2
        .iter()
        .find(|req| post_key(req) == "plain")
        .unwrap()
        .clone();
    r2.fulfill(plain2.ticket, reply(&plain2)).unwrap().unwrap();
    r2.data().selection = "same1";
    assert!(r2
        .changed(ResourceChange::Source("post"))
        .unwrap()
        .is_some());
    let kept_out = r2.take_requests();
    assert_eq!(kept_out.iter().map(post_key).collect::<Vec<_>>(), ["plain"]);
    assert!(r2.holds(member2.ticket));

    r2.data().selection = "get";
    assert!(r2
        .changed(ResourceChange::Source("post"))
        .unwrap()
        .is_some());
    assert!(!r2.holds(member2.ticket));
    let replaced = r2.take_requests();
    let member_get = replaced
        .iter()
        .find(|req| request_key(req) == "a")
        .expect("replacement GET for a");
    assert_eq!(member_get.request.method, "GET");
    assert!(member_get.forced, "changed request must bypass cache");
    for req in replaced {
        r2.fulfill(req.ticket, reply(&req)).unwrap().unwrap();
    }
    assert!(r2.take_requests().is_empty());
}

#[test]
fn a_source_change_keeps_an_equal_pending_post_when_arguments_oscillate_across_passes() {
    let plan = contract::compile(
        r#"shape Got
  phase: string
component App
  resource trigger = post("selection", "0") as shape Got
  resource reader = osc_read(trigger.phase) as shape Got
  resource got = post(k, reader.phase) for k in ["a"] key=k as shape Got
  resource writer = osc_write(trigger.phase) as shape Got
  view
    column
      text got.map(g => g.phase).join(",")
      text writer.phase
"#,
    )
    .unwrap();
    let mut r = boot_posts(plan);
    let boot = r.take_requests();
    let [member] = boot.as_slice() else {
        panic!("expected one member POST at boot: {boot:?}");
    };
    assert_eq!(post_key(member), "a");

    // Pass 1 moves `reader.phase` from "same0" to "same1" while `writer` sets store "keys";
    // Pass 2 re-evaluates `reader` back to "same0". Every pass produces the exact same POST.
    r.data().seen_revisions.clear();
    r.data().selection = "go";
    assert!(r.changed(ResourceChange::Source("post")).unwrap().is_some());
    assert_eq!(r.data().seen_revisions, ["same1", "same0"]);
    let on_change = r.take_requests();
    assert!(
        on_change.is_empty(),
        "two-pass oscillation back to equal POST must keep the marked ticket: {on_change:?}"
    );
    assert!(
        r.holds(member.ticket),
        "original ticket must stay in flight"
    );

    r.fulfill(member.ticket, reply(member)).unwrap().unwrap();
    let after_reply = r.take_requests();
    assert_eq!(after_reply.iter().map(post_key).collect::<Vec<_>>(), ["a"]);
    assert!(after_reply[0].forced);
    r.fulfill(after_reply[0].ticket, reply(&after_reply[0]))
        .unwrap()
        .unwrap();
    assert!(r.take_requests().is_empty());
    assert!(r.pending().is_empty());

    // Independent store invalidation on a store-reading member still replaces the ticket.
    let store_plan = contract::compile(
        r#"shape Got
  phase: string
component App
  resource trigger = post("selection", "0") as shape Got
  resource reader = osc_read(trigger.phase) as shape Got
  resource got = post(k, reader.phase) for k in ["store-a"] key=k as shape Got
  resource writer = osc_write(trigger.phase) as shape Got
  view
    column
      text got.map(g => g.phase).join(",")
      text writer.phase
"#,
    )
    .unwrap();
    let mut rs = boot_posts(store_plan);
    let boot_s = rs.take_requests();
    let [store_member] = boot_s.as_slice() else {
        panic!("expected one store-a POST at boot: {boot_s:?}");
    };
    rs.data().seen_revisions.clear();
    rs.data().selection = "go";
    assert!(rs
        .changed(ResourceChange::Source("post"))
        .unwrap()
        .is_some());
    assert_eq!(rs.data().seen_revisions, ["same1", "same0"]);
    assert!(
        !rs.holds(store_member.ticket),
        "independent store write must replace a store-reading member's ticket"
    );
    let replaced_s = rs.take_requests();
    assert_eq!(
        replaced_s.iter().map(post_key).collect::<Vec<_>>(),
        ["store-a"]
    );
    assert!(replaced_s[0].forced);
    rs.fulfill(replaced_s[0].ticket, reply(&replaced_s[0]))
        .unwrap()
        .unwrap();
    assert!(rs.take_requests().is_empty());

    // Two-pass key-list oscillation (`["a"] -> [] -> ["a"]`) also keeps the marked ticket.
    let list_plan = contract::compile(
        r#"shape Got
  phase: string
component App
  resource trigger = post("selection", "0") as shape Got
  resource reader = osc_read(trigger.phase) as shape Got
  derive list = reader.phase == "same0" ? ["a"] : []
  resource got = post(k, "same0") for k in list key=k as shape Got
  resource writer = osc_write(trigger.phase) as shape Got
  view
    column
      text got.map(g => g.phase).join(",")
      text writer.phase
"#,
    )
    .unwrap();
    let mut rl = boot_posts(list_plan);
    let boot_l = rl.take_requests();
    let [listed_member] = boot_l.as_slice() else {
        panic!("expected one listed POST at boot: {boot_l:?}");
    };
    rl.data().selection = "go";
    assert!(rl
        .changed(ResourceChange::Source("post"))
        .unwrap()
        .is_some());
    assert_eq!(rl.store.get("keys"), Some("back"));
    assert!(rl.take_requests().is_empty());
    assert!(rl.holds(listed_member.ticket));
    rl.fulfill(listed_member.ticket, reply(listed_member))
        .unwrap()
        .unwrap();
    let after_l = rl.take_requests();
    assert_eq!(after_l.iter().map(post_key).collect::<Vec<_>>(), ["a"]);
    assert!(after_l[0].forced);
    rl.fulfill(after_l[0].ticket, reply(&after_l[0]))
        .unwrap()
        .unwrap();
    assert!(rl.take_requests().is_empty());
}

#[test]
fn a_source_change_forces_a_pending_get_when_arguments_move_and_a_sibling_writes_the_store() {
    let sibling_after = r#"shape Got
  phase: string
component App
  resource trigger = post("selection", "0") as shape Got
  resource got = post(k, trigger.phase) for k in ["store-read"] key=k as shape Got
  resource writer = write_store(trigger.phase, got.map(g => g.phase).join(",")) as shape Got
  derive phases = got.map(g => g.phase).join(",")
  view
    column
      text phases
      text writer.phase
"#;
    let sibling_before = r#"shape Got
  phase: string
component App
  resource trigger = post("selection", "0") as shape Got
  resource writer = write_store(trigger.phase) as shape Got
  resource got = post(k, trigger.phase) for k in ["store-read"] key=k as shape Got
  derive phases = got.map(g => g.phase).join(",")
  view
    column
      text phases
      text writer.phase
"#;
    for (label, source, expected_order) in [
        (
            "sibling writes after member (pass 2)",
            sibling_after,
            &["get:same1", "write", "get:same1"][..],
        ),
        (
            "sibling writes before member (pass 1)",
            sibling_before,
            &["write", "get:same1"][..],
        ),
    ] {
        let plan = contract::compile(source).unwrap();
        let mut r = boot_posts_with(
            plan,
            Posts {
                selection: "same0",
                ..Default::default()
            },
        );
        let boot = r.take_requests();
        let [initial_get] = boot.as_slice() else {
            panic!("{label}: expected one GET at boot: {boot:?}");
        };
        assert_eq!(initial_get.request.method, "GET");
        assert_eq!(request_key(initial_get), "store-read");

        r.data().selection = "same1";
        r.data().write_tag = Some("after-write".into());
        r.data().store_write_order.clear();
        assert!(
            r.changed(ResourceChange::Source("post")).unwrap().is_some(),
            "{label}"
        );
        assert_eq!(
            r.data().store_write_order,
            expected_order,
            "{label}: unexpected member/writer evaluation order"
        );
        assert!(
            !r.holds(initial_get.ticket),
            "{label}: store write must discard pre-write GET ticket"
        );
        let on_change = r.take_requests();
        assert_eq!(
            on_change.len(),
            1,
            "{label}: expected 1 forced replacement GET, got {on_change:?}"
        );
        assert_eq!(on_change[0].request.method, "GET", "{label}");
        assert_eq!(request_key(&on_change[0]), "store-read", "{label}");
        assert!(
            on_change[0].forced,
            "{label}: replacement GET must be forced"
        );

        // Pre-write reply on the discarded ticket must not be published.
        let stale = Outcome::Response(Response {
            status: 200,
            headers: Vec::new(),
            body: b"pre-write".to_vec(),
        });
        assert!(
            r.fulfill(initial_get.ticket, stale).unwrap().is_none(),
            "{label}: stale ticket reply must be ignored"
        );
        let fresh = Outcome::Response(Response {
            status: 200,
            headers: Vec::new(),
            body: b"post-write".to_vec(),
        });
        r.fulfill(on_change[0].ticket, fresh).unwrap().unwrap();
        assert_eq!(
            r.derive("phases"),
            Some(&Value::str("post-write")),
            "{label}"
        );
        assert!(r.take_requests().is_empty(), "{label}");
    }
}

#[test]
fn a_source_change_with_a_departed_members_final_get_does_not_panic() {
    let plan = contract::compile(
        r#"shape Got
  phase: string
component App
  state keys = ["a"]
  resource got = child(k) for k in keys key=k as shape Got
  action clear
    keys = []
  view
    text got.map(g => g.phase).join(",")
"#,
    )
    .unwrap();
    let mut r = boot_posts(plan);
    let requests = r.take_requests();
    let [child] = requests.as_slice() else {
        panic!("expected one child spawn: {requests:?}");
    };
    assert!(child.request.is_process());
    let spawn_data = serde_json::json!({
        "pid": 41,
        "restarts": 0,
        "incarnation": 1,
        "ran": "script:s.json",
    });
    r.fulfill(
        child.ticket,
        Outcome::Message(Message {
            event: "spawn".into(),
            data: spawn_data.to_string(),
            ..Message::default()
        }),
    )
    .unwrap();
    // Removing the member from a tool action keeps the protected child running.
    r.act_from(CallOrigin::Tool, "clear", vec![]).unwrap();
    assert!(r.holds(child.ticket));
    let close_reason = serde_json::json!({ "code": 0, "signal": null, "drained": true });
    r.fulfill(
        child.ticket,
        Outcome::Closed {
            code: 1000,
            reason: close_reason.to_string(),
            was_clean: true,
        },
    )
    .unwrap();
    let after_close = r.take_requests();
    let [final_get] = after_close.as_slice() else {
        panic!("expected one final GET after child close: {after_close:?}");
    };
    assert_eq!(final_get.request.method, "GET");
    assert_eq!(request_key(final_get), "child-final");
    assert!(r.pending.iter().any(|p| {
        p.ticket == final_get.ticket
            && matches!(p.target, Target::Resource(i) if r.member(i).is_some_and(|m| m.gone))
    }));

    assert!(r
        .changed(ResourceChange::Source("child"))
        .unwrap()
        .is_some());
    assert!(r.take_requests().is_empty());
    assert!(r.holds(final_get.ticket));

    r.fulfill(final_get.ticket, reply(final_get))
        .unwrap()
        .unwrap();
    assert!(r.take_requests().is_empty());
    assert!(r.pending().is_empty());
}

/// `look(u)` answers at once, with `u` as the phase.
struct Look;

impl DataSource for Look {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn answer(&mut self, _: &mut Store, _: &str, args: &[Value]) -> Result<Answer, DataError> {
        Ok(Answer::Now(Value::record(vec![args[0].clone()])))
    }
}

/// A member whose element left is a row a later element takes: a window
/// moved half a window at a time, many times over and back again, keeps as
/// many rows as one move has elements (those that stay, leave and join). The
/// list reads a resource declared after it, so its elements are read in a
/// later sweep than the members whose elements left.
#[test]
fn a_list_whose_elements_change_keeps_rows_for_the_elements_live() {
    let plan = contract::compile(
        "shape Got\n  phase: string\ncomponent App\n  state ids: string[] = []\n  resource got = look(u) for u in ids.filter(x => x != skip.phase) as shape Got\n  resource skip = look(\"none\") as shape Got\n  action show(xs: string[])\n    ids = xs\n  derive phases = got.map(g => g.phase).join(\",\")\n  view\n    text phases\n",
    )
    .unwrap();
    let mut r = Runner::boot(
        plan,
        Look,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let declared = r.declared_resources().len();
    let mut most = 0;
    for round in 0..300 {
        // Pages 0, 1, 0, 1, 2, 1, 2, 3, 2…: keys leave and return.
        let page = round / 3 + usize::from(round % 3 == 1);
        let ids: Vec<String> = (page * 25..page * 25 + 50).map(|n| n.to_string()).collect();
        let list = Value::list(ids.iter().map(|s| Value::str(s)).collect());
        r.act("show", vec![list]).unwrap();
        let phases = r.derive("phases").unwrap().as_str().unwrap().to_string();
        assert_eq!(phases, ids.join(","), "round {round}");
        most = most.max(r.resources.len());
    }
    assert_eq!(r.declared_resources().len(), declared);
    assert!(
        most <= declared + 75,
        "{most} rows for 50 elements live and 25 joining"
    );
}
