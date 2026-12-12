//! Presenter-level package picture retirement and fragment anchoring (LLP 1145 D5).
use super::*;
use exact_runner::{DataError, DataSource, Value};

#[derive(Default)]
struct PhotoGrants;

impl DataSource for PhotoGrants {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }

    fn grants(&self) -> &str {
        "device.photos\n"
    }
}

fn photo_plan(source: &str) -> Vec<u8> {
    let plan = contract::compile(source).unwrap();
    let src = exact_plan::SourcesId(
        plan.sources
            .iter()
            .position(|s| plan.str(s.name) == "counted")
            .unwrap() as u32,
    );
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
    builder.module(
        src,
        ("photos", "@fixture/photos"),
        "counted",
        false,
        true,
        "never",
        "",
        r#"{"default":0,"implementation":true,"images":{"scheme":"photos","grants":["device.photos"]}}"#,
    );
    builder.finish().unwrap().encode()
}

fn picture_request_ids(words: Option<Vec<i32>>) -> Vec<u32> {
    let Some(words) = words else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let end = at + 3 + words[at + 2] as usize;
        if words[at] == 11 {
            let bytes: Vec<u8> = (0..words[at + 3] as usize)
                .map(|k| (words[at + 4 + k / 4] >> (8 * (k % 4))) as u8)
                .collect();
            if String::from_utf8_lossy(&bytes).contains("\"picture\"") {
                ids.push(words[at + 1] as u32);
            }
        }
        at = end;
    }
    ids
}

fn cancel_picture_ids(words: Option<Vec<i32>>) -> Vec<u32> {
    let Some(words) = words else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let count = words[at + 2] as usize;
        let end = at + 3 + count;
        if words[at] == 27 && count >= 1 {
            ids.push(words[at + 3] as u32);
        }
        at = end;
    }
    ids
}

fn test_id(p: &Presenter<PhotoGrants>, name: &str) -> ViewId {
    let k = p.host().kernel();
    let key = k.find_by_test_id(name)[0];
    k.node_by_key(key).unwrap().id
}

fn settle(p: &mut Presenter<PhotoGrants>) {
    for _ in 0..4 {
        assert!(p.pump(p.host.now()).is_none());
        if p.dirty() {
            let _ = p.frame();
        }
    }
}

#[test]
fn hiding_a_package_picture_suppresses_queued_request_and_releases_waiting_entries() {
    let source = r#"component App
  resource value = counted() as shape number
  state shown = true
  action toggle
    shown = !shown
  view
    column width=200 height=200
      button press=toggle testId="toggle"
        text value.toString()
      column display=shown ? "flex" : "none"
        image "photos:item" width=40 height=30 testId="pic"
"#;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &photo_plan(source),
        PhotoGrants,
        (200., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_requests();
    p.bind_modules(vec![], vec!["photos".into()]);
    p.bind_pictures();
    // Show -> hide BEFORE take_requests(): queued picture request is suppressed.
    p.tap(test_id(&p, "toggle")).unwrap();
    settle(&mut p);
    let ids = picture_request_ids(p.take_requests());
    assert!(
        ids.is_empty(),
        "hiding before take_requests must suppress the queued picture request: {ids:?}"
    );
    assert!(
        !p.requests
            .waiting
            .values()
            .any(|w| matches!(w, Waiting::Picture { .. })),
        "suppressed picture request leaves no waiting entry"
    );

    // Repeated show -> take_requests (held) -> hide -> show must not accumulate waiting entries.
    p.tap(test_id(&p, "toggle")).unwrap();
    settle(&mut p);
    let first = picture_request_ids(p.take_requests());
    assert_eq!(first.len(), 1);
    let waiting_count = |p: &Presenter<PhotoGrants>| {
        p.requests
            .waiting
            .values()
            .filter(|w| matches!(w, Waiting::Picture { .. }))
            .count()
    };
    assert_eq!(waiting_count(&p), 1);

    p.tap(test_id(&p, "toggle")).unwrap();
    settle(&mut p);
    assert_eq!(
        waiting_count(&p),
        0,
        "hiding releases the dispatched waiting entry"
    );
    assert_eq!(
        cancel_picture_ids(p.take_requests()),
        vec![first[0]],
        "hiding a dispatched picture request emits a shell cancellation"
    );

    p.tap(test_id(&p, "toggle")).unwrap();
    settle(&mut p);
    let second = picture_request_ids(p.take_requests());
    assert_eq!(second.len(), 1);
    assert_ne!(first[0], second[0]);
    assert_eq!(waiting_count(&p), 1, "only the current show waits");

    // Late completion for the retired first ask is ignored; current ask draws.
    assert!(!p.picture_answered(first[0], Ok(tiny_skia::Pixmap::new(40, 30).unwrap())));
    assert!(p.images().bitmaps.is_empty());
    assert!(p.picture_answered(second[0], Ok(tiny_skia::Pixmap::new(40, 30).unwrap())));
    assert_eq!(p.images().bitmaps.len(), 1);
}

fn answer_non_picture_requests(p: &mut Presenter<PhotoGrants>) -> bool {
    let Some(words) = p.take_requests() else {
        return false;
    };
    let mut answered = false;
    let mut at = 0;
    while at < words.len() {
        let end = at + 3 + words[at + 2] as usize;
        if words[at] == 11 {
            let bytes: Vec<u8> = (0..words[at + 3] as usize)
                .map(|k| (words[at + 4 + k / 4] >> (8 * (k % 4))) as u8)
                .collect();
            let body = String::from_utf8_lossy(&bytes);
            if body.contains("\"source\"") {
                p.answer_request(words[at + 1] as u32, Some("1"));
                answered = true;
            } else if !body.contains("\"picture\"") {
                p.answer_request(words[at + 1] as u32, Some("{}"));
                answered = true;
            }
        }
        at = end;
    }
    answered
}

#[cfg(unix)]
fn wait_executor_wake(p: &Presenter<PhotoGrants>, limit: std::time::Duration) {
    let mut fd = libc::pollfd {
        fd: p.executor.fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let ms = limit.as_millis().clamp(1, 50) as i32;
    // SAFETY: one valid pollfd for the duration of the call.
    #[allow(unsafe_code)]
    unsafe {
        libc::poll(&mut fd, 1, ms);
    }
}

#[cfg(not(unix))]
fn wait_executor_wake(_: &Presenter<PhotoGrants>, limit: std::time::Duration) {
    std::thread::sleep(limit.min(std::time::Duration::from_millis(5)));
}

/// Boot a photo-backed route fixture and wait until its module resources settle,
/// answering non-picture requests as the executor worker delivers them.
fn boot_photo_app(source: &str) -> Presenter<PhotoGrants> {
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &photo_plan(source),
        PhotoGrants,
        (300., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_requests();
    p.bind_modules(vec![], vec!["photos".into()]);
    p.bind_pictures();
    let value_landed = |p: &Presenter<PhotoGrants>| {
        serde_json::from_str::<serde_json::Value>(&exact_runner::agent::state(p.host().runner()))
            .ok()
            .and_then(|s| s["resources"]["value"].as_f64())
            == Some(1.)
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        p.run_commands(|| PhotoGrants);
        settle(&mut p);
        let answered = answer_non_picture_requests(&mut p);
        if !answered && !p.pending() && value_landed(&p) {
            break;
        }
        let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) else {
            panic!(
                "photo app boot did not settle: pending={} state={}",
                p.pending(),
                exact_runner::agent::state(p.host().runner()),
            );
        };
        if !answered {
            wait_executor_wake(&p, left);
        }
    }
    settle(&mut p);
    let _ = p.take_requests();
    p
}

#[test]
fn fragment_anchor_holds_for_shown_package_picture_and_releases_on_reply_or_hide() {
    let source = r##"routes nav
  home "/"
    detail "/detail"
component App
  resource value = counted() as shape number
  state showHero = true
  action open(url: string)
    nav = push(nav, url)
  action follow(url: string)
    nav = go(nav, url)
  action back
    nav = back(nav)
  action hideHero
    showHero = false
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          if e.name == "home"
            button press=open("/detail#target") testId="go"
              text value.toString()
          if e.name == "detail"
            button press=hideHero testId="hide"
              text "Hide"
            scroll testId="port" height=100
              column
                box height=50
                column display=showHero ? "flex" : "none"
                  image "photos:hero" width=100 testId="hero"
                box id="target" testId="target" height=50
                box height=400
"##;
    // Part A: fragment below a shown fitted package photo stays held until pixels arrive,
    // without blocking worker waits (`images.pending()` stays false).
    let mut p = boot_photo_app(source);
    p.tap(test_id(&p, "go")).unwrap();
    settle(&mut p);
    p.run_commands(|| PhotoGrants);
    settle(&mut p);
    let port = test_id(&p, "port");
    let before = p.scroll_of(port).1;
    assert_eq!(
        before, 50.,
        "initially scrolled past the 50 px box above hero"
    );
    assert!(
        p.fragment_anchor.is_some(),
        "fragment stays held while shown package hero awaits first pixels"
    );
    assert!(
        !p.images().pending(),
        "worker wait must not block on shell-answered package pictures"
    );
    let ids = picture_request_ids(p.take_requests());
    assert_eq!(ids.len(), 1);
    assert!(p.picture_answered(ids[0], Ok(tiny_skia::Pixmap::new(100, 200).unwrap())));
    settle(&mut p);
    assert_eq!(
        p.scroll_of(port).1,
        250.,
        "fragment restored below the 200 px photo's intrinsic height"
    );
    assert!(
        p.fragment_anchor.is_none(),
        "fragment anchor released once the photo's first pixels landed"
    );

    // Part B: hiding the package photo before it replies releases the fragment anchor.
    let mut p = boot_photo_app(source);
    p.tap(test_id(&p, "go")).unwrap();
    settle(&mut p);
    p.run_commands(|| PhotoGrants);
    settle(&mut p);
    assert!(p.fragment_anchor.is_some());
    p.tap(test_id(&p, "hide")).unwrap();
    settle(&mut p);
    assert!(
        p.fragment_anchor.is_none(),
        "hiding the awaiting package photo releases the fragment anchor"
    );
}

#[test]
fn fragment_anchor_survives_shell_cancellation_across_frames_until_retry_lands() {
    let source = r##"routes nav
  home "/"
    detail "/detail"
component App
  resource value = counted() as shape number
  state bumpCount = 0
  state loads = 0
  state errors = 0
  action open(url: string)
    nav = push(nav, url)
  action follow(url: string)
    nav = go(nav, url)
  action back
    nav = back(nav)
  action bump
    bumpCount = bumpCount + 1
  action onLoad
    loads = loads + 1
  action onError(message: string)
    errors = errors + 1
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          if e.name == "home"
            button press=open("/detail#target") testId="go"
              text value.toString()
          if e.name == "detail"
            button press=bump testId="bump"
              text `${bumpCount}:${loads}:${errors}`
            scroll testId="port" height=100
              column
                box height=50
                image "photos:hero" width=100 load=onLoad error=onError testId="hero"
                box id="target" testId="target" height=50
                box height=400
"##;
    let mut p = boot_photo_app(source);

    p.tap(test_id(&p, "go")).unwrap();
    settle(&mut p);
    p.run_commands(|| PhotoGrants);
    settle(&mut p);
    let port = test_id(&p, "port");
    assert_eq!(p.scroll_of(port).1, 50.);
    assert!(p.fragment_anchor.is_some());
    let first = picture_request_ids(p.take_requests());
    assert_eq!(first.len(), 1);

    let slot = |p: &Presenter<PhotoGrants>, name: &str| -> i64 {
        let state: serde_json::Value =
            serde_json::from_str(&exact_runner::agent::state(p.host().runner())).unwrap();
        let prefix = format!("{name}#");
        state["slots"]
            .as_object()
            .unwrap()
            .iter()
            .find(|(k, _)| k.as_str() == name || k.starts_with(&prefix))
            .and_then(|(_, v)| v.as_f64())
            .unwrap_or_else(|| panic!("missing numeric slot {name} in {}", state["slots"]))
            as i64
    };

    // Shell cancels with no answer: wait ends, no `error` fires, and anchor stays held across frames before the next commit.
    assert!(p.answer_request(first[0], None));
    assert!(
        !p.requests.waiting.contains_key(&first[0]),
        "cancelled picture wait must be removed"
    );
    p.dirty = true;
    let _ = p.frame();
    settle(&mut p);
    assert_eq!(
        slot(&p, "errors"),
        0,
        "retryable shell cancellation must emit no error event"
    );
    assert_eq!(slot(&p, "loads"), 0);
    assert!(
        p.fragment_anchor.is_some(),
        "retryable shell cancellation must not prematurely release fragment anchor"
    );

    // Next commit retries the unchanged source; once pixels land, fragment restores and anchor releases.
    p.tap(test_id(&p, "bump")).unwrap();
    settle(&mut p);
    let retry = picture_request_ids(p.take_requests());
    assert_eq!(retry.len(), 1);
    assert!(p.picture_answered(retry[0], Ok(tiny_skia::Pixmap::new(100, 200).unwrap())));
    settle(&mut p);
    assert_eq!(
        slot(&p, "loads"),
        1,
        "load event fires once when retry succeeds"
    );
    assert_eq!(
        slot(&p, "errors"),
        0,
        "no error event fired across cancellation and retry"
    );
    assert_eq!(p.scroll_of(port).1, 250.);
    assert!(p.fragment_anchor.is_none());
}

#[test]
fn update_activation_and_dev_reload_retire_old_package_requests_and_ignore_held_replies() {
    let plan_a = photo_plan(
        r#"component App
  resource value = counted() as shape number
  state showSecond = false
  action showTwo
    showSecond = true
  view
    column width=200 height=200
      button press=showTwo testId="two"
        text value.toString()
      image "photos:old-held" width=40 height=30 testId="a1"
      column display=showSecond ? "flex" : "none"
        image "photos:old-queued" width=40 height=30 testId="a2"
"#,
    );
    let plan_b = photo_plan(
        r#"component App
  resource value = counted() as shape number
  view
    column width=200 height=200
      text value.toString()
      image "photos:new-b" width=40 height=30 testId="b1"
"#,
    );

    // Part A: development reload (`replace`) with one held dispatched ask and one queued ask.
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &plan_a,
        PhotoGrants,
        (200., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_requests();
    p.bind_modules(vec![], vec!["photos".into()]);
    p.bind_pictures();
    let held_ids = picture_request_ids(p.take_requests());
    assert_eq!(held_ids.len(), 1);
    // Queue a second picture request without calling take_requests().
    p.tap(test_id(&p, "two")).unwrap();
    settle(&mut p);
    assert!(
        p.requests
            .waiting
            .values()
            .filter(|w| matches!(w, Waiting::Picture { .. }))
            .count()
            == 2
    );

    assert!(p
        .reload_now(&plan_b, PhotoGrants, None, false)
        .unwrap()
        .is_none());
    p.bind_pictures();
    let words = p.take_requests();
    // Old queued ask was suppressed; dispatched ask got a cancelPicture; only new-b is asked.
    assert_eq!(cancel_picture_ids(words.clone()), vec![held_ids[0]]);
    let new_ids = picture_request_ids(words);
    assert_eq!(new_ids.len(), 1);
    // Late reply for the old held request is rejected and never installs pixels or consumes new_ids[0].
    assert!(!p.picture_answered(held_ids[0], Ok(tiny_skia::Pixmap::new(12, 12).unwrap())));
    assert!(p.images().bitmaps.is_empty());
    assert!(p.picture_answered(new_ids[0], Ok(tiny_skia::Pixmap::new(50, 40).unwrap())));
    assert_eq!(p.images().bitmaps.len(), 1);

    // Part B: update-style candidate store replacement (`candidate()` + `replaced()`) also never collides tickets.
    let (mut p2, error) = Presenter::boot_with_fixture_fonts(
        &plan_a,
        PhotoGrants,
        (200., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p2.serve_requests();
    p2.bind_modules(vec![], vec!["photos".into()]);
    p2.bind_pictures();
    let old_held = picture_request_ids(p2.take_requests());
    assert_eq!(old_held.len(), 1);
    let old_ticket = match p2.requests.waiting.get(&old_held[0]) {
        Some(Waiting::Picture { ticket, .. }) => *ticket,
        other => panic!("expected Waiting::Picture, got {other:?}"),
    };
    p2.tap(test_id(&p2, "two")).unwrap();
    settle(&mut p2);
    let old_queued_id = *p2
        .requests
        .waiting
        .keys()
        .find(|&&id| id != old_held[0])
        .unwrap();

    let mut candidate = p2.images.candidate(p2.assets.clone());
    p2.replaced();
    candidate.enable_decode();
    candidate.fit(p2.viewport, p2.brush.scale);
    p2.images = candidate;
    p2.bind_pictures();
    let words2 = p2.take_requests();
    assert_eq!(cancel_picture_ids(words2.clone()), vec![old_held[0]]);
    let fresh_ids = picture_request_ids(words2);
    assert_eq!(fresh_ids.len(), 2);
    assert!(!fresh_ids.contains(&old_held[0]));
    assert!(!fresh_ids.contains(&old_queued_id));
    // Old ticket passed straight into the candidate store cannot collide with the new store's ticket.
    assert!(p2
        .images
        .package_answer(old_ticket, Ok(tiny_skia::Pixmap::new(9, 9).unwrap()))
        .is_empty());
    assert!(p2.images().bitmaps.is_empty());
    assert!(!p2.picture_answered(old_held[0], Ok(tiny_skia::Pixmap::new(9, 9).unwrap())));
    assert!(p2.images().bitmaps.is_empty());
    assert!(p2.picture_answered(fresh_ids[0], Ok(tiny_skia::Pixmap::new(40, 30).unwrap())));
    assert_eq!(p2.images().bitmaps.len(), 1);
}
