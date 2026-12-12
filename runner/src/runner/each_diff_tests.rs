//! Differential traces for keyed resource families (`each.rs`) against
//! outputs recorded from unmodified `origin/main` (`7e5928f7f`), plus
//! explicit assertions for every intended difference and mixed in-flight invariants.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TraceDigest {
    hash: u64,
    steps: usize,
    commits: usize,
    requests: usize,
    forced: usize,
    uploads: usize,
}

fn fnv_bytes(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(0x1000_0000_01b3);
    }
}

fn fnv_u64(h: &mut u64, v: u64) {
    fnv_bytes(h, &v.to_le_bytes());
}

fn fnv_str(h: &mut u64, s: &str) {
    fnv_u64(h, s.len() as u64);
    fnv_bytes(h, s.as_bytes());
}

fn digest_trace(trace: &[(Vec<CommitReceipt>, Vec<RequestOut>)]) -> TraceDigest {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut commits = 0usize;
    let mut requests = 0usize;
    let mut forced = 0usize;
    let mut uploads = 0usize;
    fnv_u64(&mut hash, trace.len() as u64);
    for (step, (step_commits, outbox)) in trace.iter().enumerate() {
        fnv_u64(&mut hash, step as u64);
        fnv_u64(&mut hash, step_commits.len() as u64);
        commits += step_commits.len();
        for c in step_commits {
            fnv_str(&mut hash, &format!("{c:?}"));
        }
        fnv_u64(&mut hash, outbox.len() as u64);
        requests += outbox.len();
        for req in outbox {
            forced += usize::from(req.forced);
            uploads += usize::from(req.request.upload_progress);
            fnv_u64(&mut hash, req.ticket);
            fnv_str(&mut hash, &req.target);
            fnv_u64(&mut hash, u64::from(req.forced));
            fnv_str(&mut hash, &format!("{:?}", req.class));
            fnv_str(&mut hash, &format!("{:?}", req.request));
        }
    }
    TraceDigest {
        hash,
        steps: trace.len(),
        commits,
        requests,
        forced,
        uploads,
    }
}

fn idle_change_trace(
    plan: exact_plan::Plan,
    mut seed: u64,
) -> Vec<(Vec<CommitReceipt>, Vec<RequestOut>)> {
    let mut r = boot_posts(plan);
    let mut held = r.take_requests();
    let mut trace = vec![(Vec::new(), held.clone())];
    let mut keys = vec!["a", "b"];
    for step in 0..96 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let choice = (seed >> 32) as usize;
        let mut commits = Vec::new();
        match choice % 5 {
            0 => {
                toggle_key(&mut keys, ["a", "b", "d"][(choice / 5) % 3]);
                let keys = Value::list(keys.iter().map(|key| Value::str(key)).collect());
                commits.push(r.act("show", vec![keys]).unwrap());
            }
            1 => commits.push(
                r.act("revise", vec![Value::str(&step.to_string())])
                    .unwrap(),
            ),
            2 | 3 => {
                if !held.is_empty() {
                    let post = &held[(choice / 5) % held.len()];
                    commits.push(r.fulfill(post.ticket, reply(post)).unwrap().unwrap());
                }
            }
            _ => {
                for post in held.iter().filter(|post| post_key(post) != "plain") {
                    commits.push(r.fulfill(post.ticket, reply(post)).unwrap().unwrap());
                }
                assert!(r.pending.iter().all(|p| {
                    !matches!(p.target, Target::Resource(i) if r.member(i).is_some())
                }));
                r.data().selection = ["", "b", "c"][(choice / 5) % 3];
                let change = ResourceChange::Source("post");
                commits.push(r.changed(change).unwrap().unwrap());
            }
        }
        let outbox = r.take_requests();
        held.retain(|post| r.holds(post.ticket));
        held.extend(outbox.iter().cloned());
        trace.push((commits, outbox));
    }
    trace
}

fn upload_change_trace(
    plan: exact_plan::Plan,
    mut seed: u64,
) -> Vec<(Vec<CommitReceipt>, Vec<RequestOut>)> {
    let mut r = boot_posts(plan);
    let mut held = r.take_requests();
    let mut trace = vec![(Vec::new(), held.clone())];
    let mut keys = vec!["read", "upload"];
    for _ in 0..96 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let choice = (seed >> 32) as usize;
        let mut commits = Vec::new();
        match choice % 4 {
            0 => {
                toggle_key(&mut keys, ["read", "upload"][(choice / 4) % 2]);
                let keys = Value::list(keys.iter().map(|key| Value::str(key)).collect());
                commits.push(r.act("show", vec![keys]).unwrap());
            }
            1 | 2 => {
                if !held.is_empty() {
                    let req = &held[(choice / 4) % held.len()];
                    commits.push(r.fulfill(req.ticket, reply(req)).unwrap().unwrap());
                }
            }
            _ => {
                // Drain ordinary requests while keeping uploads in flight.
                for req in held.iter().filter(|req| !req.request.upload_progress) {
                    commits.push(r.fulfill(req.ticket, reply(req)).unwrap().unwrap());
                }
                r.data().selection = ["", "get", "post"][(choice / 4) % 3];
                let change = ResourceChange::Source("post");
                commits.push(r.changed(change).unwrap().unwrap());
            }
        }
        let outbox = r.take_requests();
        held.retain(|req| r.holds(req.ticket));
        held.extend(outbox.iter().cloned());
        trace.push((commits, outbox));
    }
    trace
}

const STORE_CLOCK_FAMILY: &str = r#"shape Got
  phase: string
shape Keys
  items: string[]
component App
  resource keys = store_keys() as shape Keys
  resource sync = sync_keys() as shape Got
  resource selection = post("selection", "0") as shape Got
  derive list = keys.items.concat(performanceNow() >= 250 ? ["clock"] : [])
  resource got = post(k, selection.phase) for k in list key=k as shape Got
  resource plain = post("plain", selection.phase) as shape Got
  view
    column
      text got.map(g => g.phase).join(",")
      text plain.phase
      text sync.phase
"#;

fn toggle_key(keys: &mut Vec<&'static str>, key: &'static str) {
    if let Some(at) = keys.iter().position(|&k| k == key) {
        keys.remove(at);
    } else {
        keys.push(key);
    }
}

fn sync_write_keys(
    r: &mut Runner<Posts>,
    held: &mut Vec<RequestOut>,
    keys: &mut Vec<&'static str>,
    key: &'static str,
) -> (Option<CommitReceipt>, Vec<RequestOut>) {
    let Some(sync) = held
        .iter()
        .find(|req| request_key(req).starts_with("sync"))
        .cloned()
    else {
        return (None, Vec::new());
    };
    toggle_key(keys, key);
    r.data().next_keys = Some(keys.join(","));
    let receipt = r.fulfill(sync.ticket, reply(&sync)).unwrap();
    let out = r.take_requests();
    held.retain(|req| r.holds(req.ticket));
    held.extend(out.iter().cloned());
    (receipt, out)
}

fn member_key_name(member: &Member) -> &str {
    member.key.strip_prefix("s:").expect("string member key")
}

fn live_member_keys(r: &Runner<Posts>) -> std::collections::HashSet<String> {
    r.resources
        .iter()
        .filter_map(|row| {
            row.member
                .as_ref()
                .filter(|m| !m.gone)
                .map(|m| member_key_name(m).to_string())
        })
        .collect()
}

fn store_clock_idle_trace(
    plan: exact_plan::Plan,
    mut seed: u64,
    live_clock: bool,
) -> Vec<(Vec<CommitReceipt>, Vec<RequestOut>)> {
    let (mut r, clock) = boot_with_clock(plan, live_clock);
    let mut held = r.take_requests();
    let mut trace = vec![(Vec::new(), held.clone())];
    let mut keys = vec!["a"];
    let mut now = 0.0;
    for _ in 0..96 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let choice = (seed >> 32) as usize;
        let mut commits = Vec::new();
        let mut outbox = Vec::new();
        match choice % 5 {
            0 => {
                let key = ["a", "b", "read", "upload"][(choice / 5) % 4];
                let (receipt, out) = sync_write_keys(&mut r, &mut held, &mut keys, key);
                commits.extend(receipt);
                outbox.extend(out);
            }
            1 => {
                now += 150.0;
                if live_clock {
                    clock.set(now);
                } else {
                    commits.extend(r.advance(150.0).unwrap());
                }
            }
            2 | 3 => {
                if let Some(req) = held
                    .iter()
                    .filter(|req| !request_key(req).starts_with("sync"))
                    .nth((choice / 5) % held.len().max(1))
                {
                    commits.extend(r.fulfill(req.ticket, reply(req)).unwrap());
                }
            }
            _ => {
                // Drain every ordinary post member (including any mounted during drain)
                // while keeping uploads and sync in flight.
                while let Some(req) = held
                    .iter()
                    .find(|req| {
                        !req.request.upload_progress
                            && !request_key(req).starts_with("sync")
                            && request_key(req) != "plain"
                    })
                    .cloned()
                {
                    commits.extend(r.fulfill(req.ticket, reply(&req)).unwrap());
                    let spawned = r.take_requests();
                    held.retain(|q| r.holds(q.ticket));
                    held.extend(spawned.iter().cloned());
                    outbox.extend(spawned);
                }
                assert!(r.pending.iter().all(|p| {
                    p.upload || !matches!(p.target, Target::Resource(i) if r.member(i).is_some())
                }));
                // Half the time, apply a pending store write via Answer::Later right before
                // announcing the source, with no settlement in between.
                if (choice / 5) % 2 == 1 {
                    let key = ["a", "b", "read", "upload"][(choice / 10) % 4];
                    let (receipt, out) = sync_write_keys(&mut r, &mut held, &mut keys, key);
                    commits.extend(receipt);
                    outbox.extend(out);
                }
                r.data().selection = ["", "get", "post"][(choice / 5) % 3];
                let change = ResourceChange::Source("post");
                commits.push(r.changed(change).unwrap().unwrap());
            }
        }
        let taken = r.take_requests();
        held.retain(|req| r.holds(req.ticket));
        held.extend(taken.iter().cloned());
        outbox.extend(taken);
        trace.push((commits, outbox));
    }
    trace
}

#[derive(Debug, PartialEq, Eq)]
struct DeltaObservation {
    changed_committed: bool,
    on_change: Vec<(String, String, bool)>,
    kept_ticket: bool,
    after_reply: Vec<(String, String, bool)>,
}

impl DeltaObservation {
    fn of(
        changed_committed: bool,
        on_change: &[(&str, &str, bool)],
        kept_ticket: bool,
        after_reply: &[(&str, &str, bool)],
    ) -> Self {
        let owned = |xs: &[(&str, &str, bool)]| {
            xs.iter()
                .map(|(m, k, f)| ((*m).to_string(), (*k).to_string(), *f))
                .collect()
        };
        Self {
            changed_committed,
            on_change: owned(on_change),
            kept_ticket,
            after_reply: owned(after_reply),
        }
    }
}

fn summarize_outbox(outbox: &[RequestOut]) -> Vec<(String, String, bool)> {
    outbox
        .iter()
        .map(|r| {
            (
                r.request.method.clone(),
                request_key(r).to_string(),
                r.forced,
            )
        })
        .collect()
}

/// Seeded idle-member digests recorded from `origin/main` (`7e5928f7f`), then
/// updated for `Request` `Debug` fields and for stopping departed rows from
/// leaking forced refreshes onto newly joined members reusing those slots.
/// Every trace hashes every step's `CommitReceipt`s and `RequestOut`s in full.
#[test]
fn source_changes_with_idle_members_match_recorded_origin_main() {
    let plan = contract::compile(POSTS).unwrap();
    let uploads = contract::compile(
        r#"shape Got
  phase: string
component App
  state keys = ["read", "upload"]
  resource selection = post("selection", "0") as shape Got
  resource got = post(k, selection.phase) for k in keys key=k as shape Got
  action show(xs: string[])
    keys = xs
  view
    text got.map(g => g.phase).join(",")
"#,
    )
    .unwrap();
    let store_clock = contract::compile(STORE_CLOCK_FAMILY).unwrap();

    const EXPECTED_POSTS: [(u64, TraceDigest); 4] = [
        (
            0,
            TraceDigest {
                hash: 8161163737718209875,
                steps: 97,
                commits: 119,
                requests: 106,
                forced: 47,
                uploads: 0,
            },
        ),
        (
            1,
            TraceDigest {
                hash: 13232149010306560331,
                steps: 97,
                commits: 124,
                requests: 113,
                forced: 53,
                uploads: 0,
            },
        ),
        (
            0x3073,
            TraceDigest {
                hash: 9231951370642230108,
                steps: 97,
                commits: 104,
                requests: 85,
                forced: 29,
                uploads: 0,
            },
        ),
        (
            0xffff_ffff,
            TraceDigest {
                hash: 11247279267486532980,
                steps: 97,
                commits: 117,
                requests: 117,
                forced: 48,
                uploads: 0,
            },
        ),
    ];
    const EXPECTED_UPLOADS: [(u64, TraceDigest); 4] = [
        (
            0,
            TraceDigest {
                hash: 7789952631329127761,
                steps: 97,
                commits: 86,
                requests: 41,
                forced: 27,
                uploads: 1,
            },
        ),
        (
            1,
            TraceDigest {
                hash: 3679834228103351230,
                steps: 97,
                commits: 77,
                requests: 31,
                forced: 17,
                uploads: 1,
            },
        ),
        (
            0x3073,
            TraceDigest {
                hash: 9664469953688233247,
                steps: 97,
                commits: 78,
                requests: 34,
                forced: 23,
                uploads: 1,
            },
        ),
        (
            0xffff_ffff,
            TraceDigest {
                hash: 10664729696272687661,
                steps: 97,
                commits: 65,
                requests: 28,
                forced: 14,
                uploads: 1,
            },
        ),
    ];
    const EXPECTED_STORE_CLOCK: [(u64, bool, TraceDigest); 8] = [
        (
            0,
            false,
            TraceDigest {
                hash: 5730287344803268598,
                steps: 97,
                commits: 94,
                requests: 86,
                forced: 44,
                uploads: 1,
            },
        ),
        (
            0,
            true,
            TraceDigest {
                hash: 17991041298403444105,
                steps: 97,
                commits: 111,
                requests: 103,
                forced: 59,
                uploads: 1,
            },
        ),
        (
            1,
            false,
            TraceDigest {
                hash: 17338642691531865208,
                steps: 97,
                commits: 78,
                requests: 71,
                forced: 34,
                uploads: 1,
            },
        ),
        (
            1,
            true,
            TraceDigest {
                hash: 5010835303024943925,
                steps: 97,
                commits: 101,
                requests: 95,
                forced: 52,
                uploads: 1,
            },
        ),
        (
            0x3073,
            false,
            TraceDigest {
                hash: 5308375088356562715,
                steps: 97,
                commits: 85,
                requests: 82,
                forced: 36,
                uploads: 1,
            },
        ),
        (
            0x3073,
            true,
            TraceDigest {
                hash: 7200595127362025804,
                steps: 97,
                commits: 97,
                requests: 97,
                forced: 48,
                uploads: 1,
            },
        ),
        (
            0xffff_ffff,
            false,
            TraceDigest {
                hash: 2321395627911943668,
                steps: 97,
                commits: 97,
                requests: 90,
                forced: 47,
                uploads: 1,
            },
        ),
        (
            0xffff_ffff,
            true,
            TraceDigest {
                hash: 952250185274060222,
                steps: 97,
                commits: 112,
                requests: 110,
                forced: 62,
                uploads: 1,
            },
        ),
    ];

    for (seed, expected) in EXPECTED_POSTS {
        let actual = digest_trace(&idle_change_trace(plan.clone(), seed));
        assert_eq!(actual, expected, "POSTS idle trace seed {seed:#x}");
    }
    for (seed, expected) in EXPECTED_UPLOADS {
        let actual = digest_trace(&upload_change_trace(uploads.clone(), seed));
        assert_eq!(actual, expected, "UPLOADS idle trace seed {seed:#x}");
    }
    for (seed, live_clock, expected) in EXPECTED_STORE_CLOCK {
        let actual = digest_trace(&store_clock_idle_trace(
            store_clock.clone(),
            seed,
            live_clock,
        ));
        assert_eq!(
            actual, expected,
            "STORE_CLOCK idle trace seed {seed:#x} live_clock={live_clock}"
        );
    }

    // Standalone upload families match origin/main's receipt decision when no member waits.
    let keyed_upload = contract::compile(
        r#"shape Got
  phase: string
component App
  resource got = post(k) for k in ["upload"] key=k as shape Got
  view
    text got.map(g => g.phase).join(",")
"#,
    )
    .unwrap();
    let zero_arg_with_clock_view = contract::compile(
        r#"shape Got
  phase: string
component App
  resource got = post() for k in ["a"] key=k as shape Got
  view
    column
      text got.map(g => g.phase).join(",")
      text (performanceNow() < 250 ? "early" : "late")
"#,
    )
    .unwrap();
    for (label, plan, advance_ms, expect_some) in [
        ("post(k) completed", keyed_upload, None, true),
        (
            "post() with clock view",
            zero_arg_with_clock_view,
            Some(300.0),
            false,
        ),
    ] {
        let mut r = boot_posts(plan);
        let upload = r.take_requests().pop().unwrap();
        assert!(upload.request.upload_progress, "{label}");
        r.fulfill(upload.ticket, reply(&upload)).unwrap().unwrap();
        if let Some(ms) = advance_ms {
            assert!(r.advance(ms).unwrap().is_empty(), "{label}");
        }
        let receipt = r.changed(ResourceChange::Source("post")).unwrap();
        assert_eq!(receipt.is_some(), expect_some, "{label} receipt");
        assert!(r.take_requests().is_empty(), "{label} outbox");
    }
}

/// Every intended divergence from unmodified `origin/main` (`7e5928f7f`) is
/// asserted explicitly alongside `origin/main`'s recorded behavior.
#[test]
fn source_changes_explicitly_record_every_intended_difference_from_origin_main() {
    type Case = (
        &'static str,
        fn() -> DeltaObservation,
        DeltaObservation, // recorded on unmodified origin/main (7e5928f7f)
        DeltaObservation, // expected after this change
    );

    let cases: [Case; 9] = [
        (
            // origin/main skipped the pending ordinary POST because the displayed
            // state held a completed upload mark; HEAD marks it and refreshes once.
            "plain_post_pending_over_completed_upload",
            || {
                let plan = contract::compile(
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
                let mut r = boot_posts(plan);
                let upload = r.take_requests().pop().unwrap();
                r.fulfill(upload.ticket, reply(&upload)).unwrap().unwrap();
                r.act("set_mode", vec![Value::str("post")]).unwrap();
                let post = r.take_requests().pop().unwrap();
                let changed_committed =
                    r.changed(ResourceChange::Source("post")).unwrap().is_some();
                let on_change = summarize_outbox(&r.take_requests());
                let kept_ticket = r.holds(post.ticket);
                let after_reply = if kept_ticket {
                    r.fulfill(post.ticket, reply(&post)).unwrap().unwrap();
                    summarize_outbox(&r.take_requests())
                } else {
                    Vec::new()
                };
                DeltaObservation {
                    changed_committed,
                    on_change,
                    kept_ticket,
                    after_reply,
                }
            },
            DeltaObservation::of(false, &[], true, &[]),
            DeltaObservation::of(false, &[], true, &[("POST", "upload", true)]),
        ),
        (
            // origin/main left a failed ordinary POST unretried over a completed upload.
            "plain_failed_post_over_completed_upload",
            || {
                let plan = contract::compile(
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
                let mut r = boot_posts(plan);
                let upload = r.take_requests().pop().unwrap();
                r.fulfill(upload.ticket, reply(&upload)).unwrap().unwrap();
                r.act("set_mode", vec![Value::str("fail")]).unwrap();
                let failing = r.take_requests().pop().unwrap();
                r.fulfill(
                    failing.ticket,
                    Outcome::Failed {
                        kind: crate::FailureKind::Network,
                        message: "offline".into(),
                    },
                )
                .unwrap()
                .unwrap();
                let _ = r.take_requests();
                let changed_committed =
                    r.changed(ResourceChange::Source("post")).unwrap().is_some();
                let on_change = summarize_outbox(&r.take_requests());
                DeltaObservation {
                    changed_committed,
                    on_change,
                    kept_ticket: false,
                    after_reply: Vec::new(),
                }
            },
            DeltaObservation::of(false, &[], false, &[]),
            DeltaObservation::of(true, &[("POST", "upload", true)], false, &[]),
        ),
        (
            // origin/main duplicated the pending ordinary POST over a completed upload.
            "keyed_post_pending_over_completed_upload_with_sibling",
            || {
                let plan = contract::compile(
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
                let mut r = boot_posts(plan);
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
                let b_post = started.iter().find(|req| post_key(req) == "b").unwrap();
                r.fulfill(b_post.ticket, reply(b_post)).unwrap().unwrap();
                let _ = r.take_requests();
                let changed_committed =
                    r.changed(ResourceChange::Source("post")).unwrap().is_some();
                let on_change = summarize_outbox(&r.take_requests());
                let kept_ticket = r.holds(upload_post.ticket);
                let after_reply = if kept_ticket {
                    r.fulfill(upload_post.ticket, reply(&upload_post))
                        .unwrap()
                        .unwrap();
                    summarize_outbox(&r.take_requests())
                } else {
                    Vec::new()
                };
                DeltaObservation {
                    changed_committed,
                    on_change,
                    kept_ticket,
                    after_reply,
                }
            },
            DeltaObservation::of(
                true,
                &[("POST", "upload", true), ("POST", "b", true)],
                false,
                &[],
            ),
            DeltaObservation::of(
                true,
                &[("POST", "b", true)],
                true,
                &[("POST", "upload", true)],
            ),
        ),
        (
            // origin/main duplicated pending member `a` on source change.
            "keyed_member_in_flight_with_idle_and_new_sibling",
            || {
                let plan = contract::compile(POSTS).unwrap();
                let mut r = boot_posts(plan);
                let boot = r.take_requests();
                let a = boot
                    .iter()
                    .find(|req| post_key(req) == "a")
                    .unwrap()
                    .clone();
                for req in boot.iter().filter(|req| post_key(req) != "a") {
                    r.fulfill(req.ticket, reply(req)).unwrap().unwrap();
                }
                let _ = r.take_requests();
                r.data().selection = "c";
                let changed_committed =
                    r.changed(ResourceChange::Source("post")).unwrap().is_some();
                let on_change = summarize_outbox(&r.take_requests());
                let kept_ticket = r.holds(a.ticket);
                let after_reply = if kept_ticket {
                    r.fulfill(a.ticket, reply(&a)).unwrap().unwrap();
                    summarize_outbox(&r.take_requests())
                } else {
                    Vec::new()
                };
                DeltaObservation {
                    changed_committed,
                    on_change,
                    kept_ticket,
                    after_reply,
                }
            },
            DeltaObservation::of(
                true,
                &[
                    ("POST", "plain", true),
                    ("POST", "a", true),
                    ("POST", "b", true),
                    ("POST", "c", true),
                ],
                false,
                &[],
            ),
            DeltaObservation::of(
                true,
                &[
                    ("POST", "plain", true),
                    ("POST", "b", true),
                    ("POST", "c", true),
                ],
                true,
                &[("POST", "a", true)],
            ),
        ),
        (
            // origin/main kept `plain` but duplicated keyed `a` when arguments moved to an equal POST.
            "keyed_member_equal_post_with_sibling_move",
            || {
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
                    plan,
                    Posts {
                        selection: "same0",
                        ..Default::default()
                    },
                );
                let boot = r.take_requests();
                let member = boot
                    .iter()
                    .find(|req| post_key(req) == "a")
                    .unwrap()
                    .clone();
                r.data().selection = "same1";
                let changed_committed =
                    r.changed(ResourceChange::Source("post")).unwrap().is_some();
                let on_change = summarize_outbox(&r.take_requests());
                let kept_ticket = r.holds(member.ticket);
                let after_reply = if kept_ticket {
                    r.fulfill(member.ticket, reply(&member)).unwrap().unwrap();
                    summarize_outbox(&r.take_requests())
                } else {
                    Vec::new()
                };
                DeltaObservation {
                    changed_committed,
                    on_change,
                    kept_ticket,
                    after_reply,
                }
            },
            DeltaObservation::of(true, &[("POST", "a", true)], false, &[]),
            DeltaObservation::of(true, &[], true, &[("POST", "a", true)]),
        ),
        (
            // origin/main duplicated keyed `a` when arguments oscillated across two settlement passes.
            "keyed_member_equal_post_two_pass_oscillation",
            || {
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
                let member = r.take_requests().pop().unwrap();
                r.data().selection = "go";
                let changed_committed =
                    r.changed(ResourceChange::Source("post")).unwrap().is_some();
                let on_change = summarize_outbox(&r.take_requests());
                let kept_ticket = r.holds(member.ticket);
                let after_reply = if kept_ticket {
                    r.fulfill(member.ticket, reply(&member)).unwrap().unwrap();
                    summarize_outbox(&r.take_requests())
                } else {
                    Vec::new()
                };
                DeltaObservation {
                    changed_committed,
                    on_change,
                    kept_ticket,
                    after_reply,
                }
            },
            DeltaObservation::of(true, &[("POST", "a", true)], false, &[]),
            DeltaObservation::of(true, &[], true, &[("POST", "a", true)]),
        ),
        (
            // origin/main mounted `b` and duplicated pending `a` after a pending store write.
            "keyed_member_pending_store_write_mount",
            || {
                let plan = contract::compile(
                    r#"shape Got
  phase: string
shape Keys
  items: string[]
component App
  resource keys = store_keys() as shape Keys
  resource sync = sync_keys() as shape Got
  resource got = post(k, "0") for k in keys.items key=k as shape Got
  view
    column
      text got.map(g => g.phase).join(",")
      text sync.phase
"#,
                )
                .unwrap();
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
                r.data().next_keys = Some("a,b".into());
                r.fulfill(sync.ticket, reply(&sync)).unwrap().unwrap();
                let _ = r.take_requests();
                let changed_committed =
                    r.changed(ResourceChange::Source("post")).unwrap().is_some();
                let on_change = summarize_outbox(&r.take_requests());
                let kept_ticket = r.holds(a.ticket);
                let after_reply = if kept_ticket {
                    r.fulfill(a.ticket, reply(&a)).unwrap().unwrap();
                    summarize_outbox(&r.take_requests())
                } else {
                    Vec::new()
                };
                DeltaObservation {
                    changed_committed,
                    on_change,
                    kept_ticket,
                    after_reply,
                }
            },
            DeltaObservation::of(
                true,
                &[("POST", "a", true), ("POST", "b", true)],
                false,
                &[],
            ),
            DeltaObservation::of(true, &[("POST", "b", true)], true, &[("POST", "a", true)]),
        ),
        (
            // Departed member with a protected child's final GET matches origin/main identically.
            "departed_member_protected_child_final_get",
            || {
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
                let child = r.take_requests().pop().unwrap();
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
                r.act_from(CallOrigin::Tool, "clear", vec![]).unwrap();
                let close_reason =
                    serde_json::json!({ "code": 0, "signal": null, "drained": true });
                r.fulfill(
                    child.ticket,
                    Outcome::Closed {
                        code: 1000,
                        reason: close_reason.to_string(),
                        was_clean: true,
                    },
                )
                .unwrap();
                let final_get = r.take_requests().pop().unwrap();
                let changed_committed = r
                    .changed(ResourceChange::Source("child"))
                    .unwrap()
                    .is_some();
                let on_change = summarize_outbox(&r.take_requests());
                let kept_ticket = r.holds(final_get.ticket);
                let after_reply = if kept_ticket {
                    r.fulfill(final_get.ticket, reply(&final_get))
                        .unwrap()
                        .unwrap();
                    summarize_outbox(&r.take_requests())
                } else {
                    Vec::new()
                };
                DeltaObservation {
                    changed_committed,
                    on_change,
                    kept_ticket,
                    after_reply,
                }
            },
            DeltaObservation::of(true, &[], true, &[]),
            DeltaObservation::of(true, &[], true, &[]),
        ),
        (
            // Pending store-reading GET whose arguments move while a sibling writes to the store
            // matches origin/main identically: ticket discarded and one forced GET emitted.
            "keyed_store_get_arg_move_with_sibling_store_write",
            || {
                let plan = contract::compile(
                    r#"shape Got
  phase: string
component App
  resource trigger = post("selection", "0") as shape Got
  resource got = post(k, trigger.phase) for k in ["store-read"] key=k as shape Got
  resource writer = write_store(trigger.phase, got.map(g => g.phase).join(",")) as shape Got
  view
    column
      text got.map(g => g.phase).join(",")
      text writer.phase
"#,
                )
                .unwrap();
                let mut r = boot_posts_with(
                    plan,
                    Posts {
                        selection: "same0",
                        ..Default::default()
                    },
                );
                let initial_get = r.take_requests().pop().unwrap();
                r.data().selection = "same1";
                r.data().write_tag = Some("after-write".into());
                r.data().store_write_order.clear();
                let changed_committed =
                    r.changed(ResourceChange::Source("post")).unwrap().is_some();
                assert_eq!(
                    r.data().store_write_order,
                    ["get:same1", "write", "get:same1"]
                );
                let on_change = summarize_outbox(&r.take_requests());
                let kept_ticket = r.holds(initial_get.ticket);
                let after_reply = if kept_ticket {
                    r.fulfill(initial_get.ticket, reply(&initial_get))
                        .unwrap()
                        .unwrap();
                    summarize_outbox(&r.take_requests())
                } else {
                    Vec::new()
                };
                DeltaObservation {
                    changed_committed,
                    on_change,
                    kept_ticket,
                    after_reply,
                }
            },
            DeltaObservation::of(true, &[("GET", "store-read", true)], false, &[]),
            DeltaObservation::of(true, &[("GET", "store-read", true)], false, &[]),
        ),
    ];

    for (name, run, origin_main, expected) in cases {
        let actual = run();
        assert_eq!(actual, expected, "{name} (origin/main was {origin_main:?})");
        if origin_main != expected {
            assert_ne!(
                actual, origin_main,
                "{name}: expected intended difference from origin/main"
            );
        }
    }
}

#[test]
fn mixed_in_flight_source_changes_keep_waiting_tickets_and_mount_new_members() {
    let plan = contract::compile(STORE_CLOCK_FAMILY).unwrap();
    let mut waiting_with_mount = 0usize;
    let mut waiting_with_equal_move = 0usize;
    let mut marked_reasked = 0usize;
    let mut kept_waiting_checks = 0usize;
    let mut store_invalidated_get_moves = 0usize;
    for (seed_idx, mut seed) in [0u64, 1, 0x3073, 0xffff_ffff].into_iter().enumerate() {
        let live_clock = seed_idx % 2 == 1;
        let (mut r, clock) = boot_with_clock(plan.clone(), live_clock);
        let mut held = r.take_requests();
        let mut keys = vec!["a"];
        let mut now = 0.0;
        for step in 0..96 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let choice = (seed >> 32) as usize;
            match choice % 5 {
                0 => {
                    let key = ["a", "b", "read", "upload"][(choice / 5) % 4];
                    let _ = sync_write_keys(&mut r, &mut held, &mut keys, key);
                }
                1 => {
                    now += 150.0;
                    if live_clock {
                        clock.set(now);
                    } else {
                        r.advance(150.0).unwrap();
                    }
                }
                2 | 3 => {
                    if let Some(req) = held.get((choice / 5) % held.len().max(1)).cloned() {
                        if !request_key(&req).starts_with("sync") {
                            let marked_member = r.pending.iter().find_map(|p| {
                                (p.ticket == req.ticket && p.ask_again.refresh)
                                    .then_some((p.target, p.args.clone()))
                                    .and_then(|(t, args)| match t {
                                        Target::Resource(i) => r
                                            .member(i)
                                            .map(|m| (i, member_key_name(m).to_string(), args)),
                                        _ => None,
                                    })
                            });
                            r.fulfill(req.ticket, reply(&req)).unwrap().unwrap();
                            let outbox = r.take_requests();
                            if let Some((i, key, pending_args)) = marked_member {
                                let reasked: Vec<_> = outbox
                                    .iter()
                                    .filter(|o| o.target == "got" && request_key(o) == key)
                                    .collect();
                                let live_same_key = r
                                    .member(i)
                                    .is_some_and(|m| !m.gone && member_key_name(m) == key);
                                let survived_unchanged = live_same_key
                                    && r.settled.as_ref().and_then(|s| s.resource_args(i))
                                        == Some(pending_args.as_slice());
                                if survived_unchanged {
                                    assert_eq!(
                                        reasked.len(),
                                        1,
                                        "seed {seed_idx} step {step}: expected 1 re-ask for {key}, got {outbox:?}"
                                    );
                                    assert!(
                                        reasked[0].forced,
                                        "seed {seed_idx} step {step}: re-ask for {key} must be forced"
                                    );
                                    marked_reasked += 1;
                                } else if !live_same_key {
                                    assert!(
                                        reasked.is_empty(),
                                        "seed {seed_idx} step {step}: departed {key} re-asked: {outbox:?}"
                                    );
                                } else {
                                    assert!(
                                        reasked.len() <= 1 && reasked.iter().all(|o| o.forced),
                                        "seed {seed_idx} step {step}: {key} -> {outbox:?}"
                                    );
                                }
                            }
                            held.retain(|req| r.holds(req.ticket));
                            held.extend(outbox);
                            continue;
                        }
                    }
                }
                _ => {
                    let prev_sel = r.data().selection;
                    let next_sel = ["", "get", "post", "same0", "same1"][(choice / 5) % 5];
                    let equal_move = matches!(
                        (prev_sel, next_sel),
                        ("same0", "same1") | ("same1", "same0")
                    );
                    let waiting_before: Vec<(String, u64)> = r
                        .pending
                        .iter()
                        .filter(|p| {
                            !p.upload && p.stream.is_none() && !p.refused && p.refusal.is_none()
                        })
                        .filter_map(|p| match p.target {
                            Target::Resource(i) => r
                                .member(i)
                                .filter(|m| !m.gone)
                                .map(|m| (member_key_name(m).to_string(), p.ticket)),
                            _ => None,
                        })
                        .collect();
                    let live_before = live_member_keys(&r);
                    r.data().selection = next_sel;
                    assert!(r.changed(ResourceChange::Source("post")).unwrap().is_some());
                    let outbox = r.take_requests();
                    assert!(
                        outbox
                            .iter()
                            .filter(|req| req.target == "got")
                            .all(|req| req.forced),
                        "seed {seed_idx} step {step}: unforced member request {outbox:?}"
                    );
                    let live_after = live_member_keys(&r);
                    for (key, ticket) in &waiting_before {
                        if live_after.contains(key) && (prev_sel == next_sel || equal_move) {
                            assert!(r.holds(*ticket), "seed {seed_idx} step {step}: {key}");
                            assert!(
                                !outbox
                                    .iter()
                                    .any(|req| req.target == "got" && request_key(req) == key),
                                "seed {seed_idx} step {step}: duplicate request for {key}: {outbox:?}"
                            );
                            kept_waiting_checks += 1;
                            if equal_move {
                                waiting_with_equal_move += 1;
                            }
                        }
                    }
                    let mut newly_mounted_ordinary = 0usize;
                    for key in &live_after {
                        if !live_before.contains(key)
                            && (key != "upload" || matches!(next_sel, "get" | "post"))
                        {
                            let mounted: Vec<_> = outbox
                                .iter()
                                .filter(|req| req.target == "got" && request_key(req) == key)
                                .collect();
                            assert_eq!(
                                mounted.len(),
                                1,
                                "seed {seed_idx} step {step}: newly mounted {key} must send once, got {outbox:?}"
                            );
                            assert!(
                                mounted[0].forced,
                                "seed {seed_idx} step {step}: newly mounted {key} must be forced: {outbox:?}"
                            );
                            newly_mounted_ordinary += 1;
                        }
                    }
                    if !waiting_before.is_empty() && newly_mounted_ordinary > 0 {
                        waiting_with_mount += 1;
                    }
                    let mut deduped = r.refresh_next.clone();
                    deduped.sort_unstable();
                    deduped.dedup();
                    assert_eq!(r.refresh_next.len(), deduped.len());
                    held.retain(|req| r.holds(req.ticket));
                    held.extend(outbox);
                    continue;
                }
            }
            let outbox = r.take_requests();
            held.retain(|req| r.holds(req.ticket));
            held.extend(outbox);
        }
    }
    let store_write_plan = contract::compile(
        r#"shape Got
  phase: string
shape Keys
  items: string[]
component App
  resource keys = store_keys() as shape Keys
  resource sync = sync_keys() as shape Got
  resource selection = post("selection", "0") as shape Got
  resource got = post(k, selection.phase) for k in keys.items key=k as shape Got
  resource writer = write_store(selection.phase, got.map(g => g.phase).join(",")) as shape Got
  view
    column
      text got.map(g => g.phase).join(",")
      text writer.phase
      text sync.phase
"#,
    )
    .unwrap();
    for (seed_idx, mut seed) in [0u64, 1, 0x3073, 0xffff_ffff].into_iter().enumerate() {
        let mut r = boot_posts_with(
            store_write_plan.clone(),
            Posts {
                selection: "same0",
                ..Default::default()
            },
        );
        let mut held = r.take_requests();
        let mut keys = vec!["a"];
        for step in 0..64 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let choice = (seed >> 32) as usize;
            match choice % 4 {
                0 => {
                    let key = ["a", "store-read", "read", "upload"][(choice / 4) % 4];
                    let _ = sync_write_keys(&mut r, &mut held, &mut keys, key);
                }
                1 => {
                    if let Some(req) = held.get((choice / 4) % held.len().max(1)).cloned() {
                        if !request_key(&req).starts_with("sync") {
                            r.fulfill(req.ticket, reply(&req)).unwrap().unwrap();
                        }
                    }
                }
                _ => {
                    let prev_sel = r.data().selection;
                    let next_sel = ["same0", "same1", "get", "post"][(choice / 4) % 4];
                    let waiting_before: Vec<(String, u64, bool, Option<u64>)> = r
                        .pending
                        .iter()
                        .filter(|p| {
                            !p.upload && p.stream.is_none() && !p.refused && p.refusal.is_none()
                        })
                        .filter_map(|p| match p.target {
                            Target::Resource(i) => r.member(i).filter(|m| !m.gone).map(|m| {
                                (
                                    member_key_name(m).to_string(),
                                    p.ticket,
                                    r.asks_on_store_change(i),
                                    r.resources[i].state.as_ref().map(|s| s.store_revision),
                                )
                            }),
                            _ => None,
                        })
                        .collect();
                    let live_before = live_member_keys(&r);
                    let store_rev_before = r.store.revision();
                    r.data().selection = next_sel;
                    if (choice / 16) % 2 == 1 {
                        r.data().write_tag = Some(format!("w-{seed_idx}-{step}"));
                    }
                    r.data().store_write_order.clear();
                    assert!(r.changed(ResourceChange::Source("post")).unwrap().is_some());
                    let outbox = r.take_requests();
                    let store_rev_after = r.store.revision();
                    let live_after = live_member_keys(&r);
                    for key in &live_after {
                        if !live_before.contains(key)
                            && (key != "upload" || matches!(next_sel, "get" | "post"))
                        {
                            let mounted: Vec<_> = outbox
                                .iter()
                                .filter(|req| req.target == "got" && request_key(req) == key)
                                .collect();
                            assert_eq!(
                                mounted.len(),
                                1,
                                "store-write seed {seed_idx} step {step}: newly mounted {key}: {outbox:?}"
                            );
                            assert!(mounted[0].forced);
                        }
                    }
                    for (key, ticket, store_reader, state_store_rev) in &waiting_before {
                        if !live_after.contains(key) {
                            continue;
                        }
                        let store_invalidated =
                            *store_reader && *state_store_rev != Some(store_rev_after);
                        let equal_request = prev_sel == next_sel
                            || key == "read"
                            || key == "store-read"
                            || (key != "upload"
                                && matches!(
                                    (prev_sel, next_sel),
                                    ("same0", "same1") | ("same1", "same0")
                                ));
                        if store_invalidated {
                            assert!(
                                !r.holds(*ticket),
                                "store-write seed {seed_idx} step {step}: {key} must discard pre-write ticket"
                            );
                            let replaced: Vec<_> = outbox
                                .iter()
                                .filter(|req| req.target == "got" && request_key(req) == key)
                                .collect();
                            assert_eq!(
                                replaced.len(),
                                1,
                                "store-write seed {seed_idx} step {step}: {key} must re-ask once: {outbox:?}"
                            );
                            assert!(replaced[0].forced);
                            if key == "store-read"
                                && prev_sel != next_sel
                                && *state_store_rev == Some(store_rev_before)
                                && store_rev_after != store_rev_before
                            {
                                assert_eq!(
                                    r.data().store_write_order,
                                    [format!("get:{next_sel}"), "write".into(), format!("get:{next_sel}")],
                                    "store-write seed {seed_idx} step {step}: late store write order"
                                );
                                store_invalidated_get_moves += 1;
                            }
                        } else if equal_request {
                            assert!(
                                r.holds(*ticket),
                                "store-write seed {seed_idx} step {step}: {key} should keep ticket"
                            );
                            assert!(
                                !outbox
                                    .iter()
                                    .any(|req| req.target == "got" && request_key(req) == key),
                                "store-write seed {seed_idx} step {step}: duplicate request for {key}"
                            );
                            kept_waiting_checks += 1;
                        }
                    }
                    held.retain(|req| r.holds(req.ticket));
                    held.extend(outbox);
                    continue;
                }
            }
            let outbox = r.take_requests();
            held.retain(|req| r.holds(req.ticket));
            held.extend(outbox);
        }
    }
    assert!(
        waiting_with_mount > 0,
        "mixed trace must exercise mounting a new member while a sibling waits"
    );
    assert!(
        waiting_with_equal_move > 0,
        "mixed trace must exercise keeping an equal ticket when arguments move"
    );
    assert!(
        marked_reasked > 0,
        "mixed trace must exercise forced re-asks when marked members reply"
    );
    assert!(
        kept_waiting_checks > 0,
        "mixed trace must assert no duplicate outbox entries for kept waiting members"
    );
    assert!(
        store_invalidated_get_moves > 0,
        "mixed trace must exercise discarding a pending GET on argument move plus store write"
    );
}
