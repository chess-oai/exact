use super::*;
use crate::image::{measure_allocations, Assets, Images, SESSION_BYTES};
use crate::presenter::PainterChoice;
use crate::Presenter;
use exact_kernel::{Dimension, Kernel, NodeType, Op, PropId, StyleId, StyleProps};
use exact_raster::RequestStatus;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

#[path = "journal_diff_tests.rs"]
mod diff;

const SETTLED: Duration = Duration::from_secs(60);

#[cfg(not(any(windows, target_os = "android")))]
fn jpeg_4000x3000(rgb: [u8; 3]) -> Arc<[u8]> {
    let mut out = Vec::new();
    let encoder = jpeg_encoder::Encoder::new(&mut out, 80);
    let pixels = rgb.repeat(4000 * 3000);
    encoder
        .encode(&pixels, 4000, 3000, jpeg_encoder::ColorType::Rgb)
        .expect("encode 4000x3000 JPEG");
    out.into()
}

#[cfg(not(any(windows, target_os = "android")))]
fn cached_big_jpeg() -> Arc<[u8]> {
    static BYTES: OnceLock<Arc<[u8]>> = OnceLock::new();
    BYTES.get_or_init(|| jpeg_4000x3000([180, 90, 40])).clone()
}

fn encoded_png(w: u32, h: u32, color: [u8; 4]) -> Arc<[u8]> {
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, w, h);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    {
        use std::io::Write;
        let row: Vec<u8> = (0..w).flat_map(|_| color).collect();
        let mut stream = writer.stream_writer().unwrap();
        for _ in 0..h {
            stream.write_all(&row).unwrap();
        }
        stream.finish().unwrap();
    }
    writer.finish().unwrap();
    data.into()
}

fn cached_wide_oversized_png() -> Arc<[u8]> {
    // 300_000 x 1 RGBA PNG: scratch = 32 * 1,200,000 + 1 MiB = 39,448,576 B > 32 MiB on every OS.
    static BYTES: OnceLock<Arc<[u8]>> = OnceLock::new();
    BYTES
        .get_or_init(|| encoded_png(300_000, 1, [20, 140, 210, 255]))
        .clone()
}

fn cached_small_png() -> Arc<[u8]> {
    static BYTES: OnceLock<Arc<[u8]>> = OnceLock::new();
    BYTES
        .get_or_init(|| encoded_png(32, 24, [30, 180, 90, 255]))
        .clone()
}

fn corrupt_idat_png() -> Arc<[u8]> {
    // Valid 1x1 PNG header and chunk length so `inspect` succeeds and worker
    // decode fails with `RequestStatus::Failed(Refusal::DecodeFailed)`.
    let mut bytes = encoded_png(1, 1, [10, 20, 30, 255]).to_vec();
    let idat = bytes
        .windows(4)
        .position(|w| w == b"IDAT")
        .expect("IDAT chunk");
    bytes[idat + 4] ^= 0xff;
    bytes.into()
}

fn parse_budget_reason(text: &str) -> Option<(u64, u64)> {
    let rest = text.strip_prefix("too large for the image budget: needs ")?;
    let (needs, rest) = rest.split_once(" bytes, budget ")?;
    Some((needs.parse().ok()?, rest.parse().ok()?))
}

fn assert_valid_journal_line(line: &str) {
    assert!(
        !line.chars().any(is_journal_control),
        "control char in {line:?}"
    );
    let rest = line
        .strip_prefix("image ")
        .unwrap_or_else(|| panic!("missing prefix: {line:?}"));
    let (source, reason) = rest
        .split_once(": ")
        .unwrap_or_else(|| panic!("missing reason separator: {line:?}"));
    assert!(
        !source.contains(['?', '#']),
        "query/fragment leaked in {line:?}"
    );
    assert!(
        !source.starts_with("data:") || source == "data:",
        "data: payload leaked in {line:?}"
    );
    let closed_set = [
        "overflow",
        "invalid dimensions",
        "encoded limit",
        "header limit",
        "source pixels",
        "too large",
        "subscriber limit",
        "conflicting metadata",
        "shutdown",
        "actual exceeds reservation",
        "decode failed",
    ];
    if let Some((needs, budget)) = parse_budget_reason(reason) {
        assert!(needs > budget, "needs must exceed budget in {line:?}");
    } else {
        assert!(
            closed_set.contains(&reason),
            "journal reason outside closed policy set: {line:?}"
        );
    }
}

/// Portable across Linux, macOS, Windows, and Android (no `jpeg_encoder`).
#[test]
fn oversized_image_reports_budget_bytes_and_journals_once_on_every_target() {
    let big = cached_wide_oversized_png();
    let big2 = encoded_png(300_000, 1, [200, 40, 80, 255]);
    let small = cached_small_png();
    let assets = Assets::selected(
        PathBuf::new(),
        Arc::new(move |name| match name {
            "big.png" => Ok(Some(big.clone())),
            "big2.png" => Ok(Some(big2.clone())),
            "small.png" => Ok(Some(small.clone())),
            _ => Ok(None),
        }),
    );

    let mut kernel = Kernel::with_monospace();
    let mut style = StyleProps::default();
    style.mask.set(StyleId::Width);
    style.mask.set(StyleId::Height);
    style.width = Dimension::Points(800.);
    style.height = Dimension::Points(600.);
    kernel
        .apply(
            0,
            1,
            &[
                Op::CreateView {
                    id: 1,
                    node_type: NodeType::View,
                },
                Op::CreateView {
                    id: 2,
                    node_type: NodeType::Image,
                },
                Op::SetProp {
                    id: 2,
                    prop: PropId::ImageSource,
                    value: "big.png".into(),
                },
                Op::SetStyle {
                    id: 2,
                    patch: Box::new(style),
                },
                Op::SetChildren {
                    id: 1,
                    children: vec![2],
                },
                Op::AttachRoot { id: 1 },
            ],
        )
        .unwrap();
    kernel
        .compute_layout(1, exact_kernel::Offer::definite(800., 600.))
        .unwrap();

    let mut images = Images::local(assets);
    images.enable_journal();
    images.backend.session.set_budget(SESSION_BYTES);

    // Candidate inherits journaling enabled.
    let cand = images.candidate(Assets::embedded(PathBuf::new()));
    assert!(cand.journal.is_enabled());

    images.sync(&kernel, &[2]);
    images.wait(SETTLED);
    assert!(images.bitmaps.is_empty());
    let events = std::mem::take(&mut images.load_events);
    assert_eq!(events.len(), 1);
    let msg = events[0].error.as_deref().expect("expected error event");
    let (needs, budget) = parse_budget_reason(msg).expect("expected byte counts");
    assert_eq!(budget, SESSION_BYTES);
    assert!(needs > budget);
    let journal = images.take_journal();
    assert_eq!(journal, vec![format!("image big.png: {msg}")]);

    // Extra polls emit neither a second error nor a second journal line.
    images.poll();
    images.sync(&kernel, &[2]);
    assert!(images.load_events.is_empty());
    assert!(images.take_journal().is_empty());

    // Swapping to a smaller source decodes with zero errors and zero journal lines.
    kernel
        .apply(
            0,
            2,
            &[Op::SetProp {
                id: 2,
                prop: PropId::ImageSource,
                value: "small.png".into(),
            }],
        )
        .unwrap();
    images.sync(&kernel, &[2]);
    images.wait(SETTLED);
    assert!(images.bitmaps.contains_key(&2));
    let events = std::mem::take(&mut images.load_events);
    assert_eq!(events.len(), 1);
    assert!(events[0].error.is_none(), "expected load event");
    assert!(images.take_journal().is_empty());

    // Renewing with a distinct failing source fires once and journals once.
    kernel
        .apply(
            0,
            3,
            &[Op::SetProp {
                id: 2,
                prop: PropId::ImageSource,
                value: "big2.png".into(),
            }],
        )
        .unwrap();
    images.renew(&kernel, &[2]);
    images.sync(&kernel, &[2]);
    images.wait(SETTLED);
    let events = std::mem::take(&mut images.load_events);
    assert_eq!(events.len(), 1);
    assert!(events[0]
        .error
        .as_deref()
        .and_then(parse_budget_reason)
        .is_some());
    assert_eq!(images.take_journal().len(), 1);

    // Reset keeps journaling enabled and clears prior logged assignments.
    images.reset();
    images.sync(&kernel, &[2]);
    images.wait(SETTLED);
    assert_eq!(images.take_journal().len(), 1);
}

#[cfg(not(any(windows, target_os = "android")))]
#[test]
fn headless_presenter_12mp_jpeg_refusal_swap_and_recycled_list() {
    if !crate::own_process() {
        return;
    }
    std::env::set_var("EXACT_PICTURES_AT_MOUNT", "0");
    std::env::set_var("EXACT_PICTURE_PARTS", "1");
    std::env::set_var("EXACT_IMAGE_VIEWPORTS", "8");

    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let dir = std::env::temp_dir().join(format!("exact-r18-presenter-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _cleanup = Cleanup(dir.clone());
    let cache = dir.join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::create_dir_all(dir.join("tmp")).unwrap();
    let big = cached_big_jpeg();
    let small = cached_small_png();
    std::fs::write(cache.join("12mp.jpg"), big.as_ref()).unwrap();
    std::fs::write(cache.join("12mp-unbound.jpg"), big.as_ref()).unwrap();
    std::fs::write(cache.join("small.png"), small.as_ref()).unwrap();
    for i in 0..24 {
        std::fs::write(cache.join(format!("row-{i}.jpg")), big.as_ref()).unwrap();
    }
    crate::picker::set_roots(dir.join("data"), cache, dir.join("tmp"));

    let source = r#"component App
  state src = "app:/cache/12mp.jpg"
  state errors = 0
  state loads = 0
  state message = ""
  state rowLog = ""
  action failed(m: string)
    errors = errors + 1
    message = m
  action loaded
    loads = loads + 1
  action swapSmall
    src = "app:/cache/small.png"
  action rowFailed(row: number, m: string)
    rowLog = `${rowLog}${row},`
  view
    column width=800 height=600
      button "Swap" press=swapSmall testId="swap" width=100 height=30
      image src alt="" width=800 height=200 object-fit="contain" error=failed load=loaded testId="bound"
      image "app:/cache/12mp-unbound.jpg" alt="" width=200 height=80 object-fit="contain" testId="unbound"
      image "app:/cache/small.png" alt="" width=40 height=40 testId="clean"
      list virtualized=true width=800 height=200 estimated-item-height=100 testId="feed"
        for i in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23] key=i
          image `app:/cache/row-${i}.jpg` alt="" width=200 height=100 object-fit="contain" error=rowFailed(i)
"#;
    let plan = crate::test_plan(source);
    let (mut p, err) = Presenter::boot_with_fixture_fonts(
        &plan,
        (),
        (800., 600.),
        1.,
        dir.clone(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(err.is_none(), "{err:?}");

    let settle = |p: &mut Presenter<()>| {
        for _ in 0..4 {
            let now = p.host().now() + 16.;
            p.advance(now);
            let _ = p.frame();
            p.wait_images(SETTLED);
            p.poll_images();
        }
        let _ = p.frame();
    };
    let get_slots = |p: &mut Presenter<()>| -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(&crate::agent::handle(p, r#"{"op":"state"}"#))
            .unwrap()["slots"]
            .clone()
    };
    let get_logs = |p: &mut Presenter<()>| -> Vec<String> {
        let v: serde_json::Value =
            serde_json::from_str(&crate::agent::handle(p, r#"{"op":"logs"}"#)).unwrap();
        v["lines"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|s| s.as_str().map(str::to_owned))
            .collect()
    };
    let parse_row_log = |slots: &serde_json::Value| -> Vec<usize> {
        slots["rowLog"]
            .as_str()
            .unwrap()
            .split(',')
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<usize>().unwrap())
            .collect()
    };
    let mounted_rows = |p: &Presenter<()>, only_wanted: bool| -> BTreeMap<usize, ViewId> {
        let k = p.host().kernel();
        let mut out = BTreeMap::new();
        for id in p.host().preorder() {
            if only_wanted && !p.images().wanted(id) {
                continue;
            }
            if let Some(src) = k.node(id).and_then(|n| n.props.str(PropId::ImageSource)) {
                if let Some(row) = src
                    .strip_prefix("app:/cache/row-")
                    .and_then(|s| s.strip_suffix(".jpg"))
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    out.insert(row, id);
                }
            }
        }
        out
    };

    settle(&mut p);

    let find = |p: &Presenter<()>, test_id: &str| {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
    };
    let bound_id = find(&p, "bound");
    let unbound_id = find(&p, "unbound");
    let clean_id = find(&p, "clean");
    assert!(
        !p.images().bitmaps.contains_key(&bound_id),
        "12 MP JPEG must stay empty"
    );
    assert!(
        !p.images().bitmaps.contains_key(&unbound_id),
        "unbound 12 MP JPEG must stay empty"
    );
    assert!(
        p.images().bitmaps.contains_key(&clean_id),
        "small image must draw"
    );

    let s = get_slots(&mut p);
    assert_eq!(
        s["errors"].as_f64(),
        Some(1.0),
        "bound 12 MP JPEG fires error= once: {s}"
    );
    assert_eq!(s["loads"].as_f64(), Some(0.0), "{s}");
    let msg = s["message"].as_str().unwrap();
    let (needs, budget) = parse_budget_reason(msg).expect("byte counts in error= message");
    assert_eq!(budget, SESSION_BYTES);
    assert!(needs > budget);

    let logs = get_logs(&mut p);
    let bound_logs: Vec<_> = logs
        .iter()
        .filter(|l| l.contains("image app:/cache/12mp.jpg: "))
        .collect();
    assert_eq!(
        bound_logs.len(),
        1,
        "one journal line for bound 12 MP JPEG: {logs:?}"
    );
    assert!(bound_logs[0].ends_with(msg), "{bound_logs:?}");
    let unbound_logs: Vec<_> = logs
        .iter()
        .filter(|l| l.contains("image app:/cache/12mp-unbound.jpg: "))
        .collect();
    assert_eq!(
        unbound_logs.len(),
        1,
        "one journal line for unbound 12 MP JPEG: {logs:?}"
    );
    assert!(
        !logs.iter().any(|l| l.contains("app:/cache/small.png")),
        "clean image must write no journal line: {logs:?}"
    );

    // Every initially mounted visible failing row fires error= once and writes one matching journal line.
    // Overscan rows may either fail before the first paint clips them offscreen or defer without failing;
    // in either case every row's event count and journal line count must agree 1-to-1 and never repeat.
    let initial_mounted: BTreeSet<usize> = mounted_rows(&p, false).into_keys().collect();
    let initial_wanted: BTreeSet<usize> = mounted_rows(&p, true).into_keys().collect();
    assert!(
        initial_wanted.len() >= 2,
        "virtualized list must show initial failing rows: {initial_wanted:?}"
    );
    let initial_events = parse_row_log(&s);
    let initial_event_set: BTreeSet<usize> = initial_events.iter().copied().collect();
    assert_eq!(
        initial_events.len(),
        initial_event_set.len(),
        "initial failing rows must not fire duplicate error= events: {initial_events:?}"
    );
    assert!(
        initial_wanted.is_subset(&initial_event_set),
        "every initial visible failing row must fire error= once: events={initial_events:?} wanted={initial_wanted:?}"
    );
    assert!(
        initial_event_set.is_subset(&initial_mounted),
        "only mounted rows may fire error=: events={initial_events:?} mounted={initial_mounted:?}"
    );
    for &row in &initial_mounted {
        let expected_prefix =
            format!("image app:/cache/row-{row}.jpg: too large for the image budget: ");
        let matches = logs.iter().filter(|l| l.contains(&expected_prefix)).count();
        let expected_count = usize::from(initial_event_set.contains(&row));
        assert_eq!(
            matches, expected_count,
            "initial row {row} journal count must match error= count: events={initial_events:?}"
        );
    }

    // Extra frames do not fire row errors or add journal lines per frame.
    settle(&mut p);
    assert_eq!(
        parse_row_log(&get_slots(&mut p)),
        initial_events,
        "extra frames must not re-fire error= on mounted failing rows"
    );

    // Scroll virtualized list to recycle rows onto new failing sources.
    let feed_id = find(&p, "feed");
    p.wheel(feed_id, 0., 1400.).unwrap();
    settle(&mut p);
    let after_mounted: BTreeSet<usize> = mounted_rows(&p, false).into_keys().collect();
    let after_wanted: BTreeSet<usize> = mounted_rows(&p, true).into_keys().collect();
    let newly_mounted: BTreeSet<usize> = after_mounted
        .difference(&initial_mounted)
        .copied()
        .collect();
    let newly_wanted: BTreeSet<usize> =
        after_wanted.difference(&initial_mounted).copied().collect();
    assert!(
        newly_wanted.len() >= 2,
        "scroll must mount multiple new visible failing rows: initial={initial_mounted:?} after_wanted={after_wanted:?}"
    );
    let scrolled_events = parse_row_log(&get_slots(&mut p));
    assert!(
        scrolled_events.starts_with(&initial_events),
        "prior row events must be preserved"
    );
    let new_events = &scrolled_events[initial_events.len()..];
    let new_event_set: BTreeSet<usize> = new_events.iter().copied().collect();
    assert_eq!(
        new_events.len(),
        new_event_set.len(),
        "no recycled row may fire duplicate error= events: {new_events:?}"
    );
    assert!(
        newly_wanted.is_subset(&new_event_set),
        "every newly mounted visible recycled row must fire error= once: events={new_events:?} newly_wanted={newly_wanted:?}"
    );
    assert!(
        new_event_set.is_subset(&newly_mounted),
        "only newly mounted rows may fire error= after scroll: events={new_events:?} newly_mounted={newly_mounted:?}"
    );
    let scrolled_logs = get_logs(&mut p);
    for &row in &newly_mounted {
        let expected_prefix =
            format!("image app:/cache/row-{row}.jpg: too large for the image budget: ");
        let matches = scrolled_logs
            .iter()
            .filter(|l| l.contains(&expected_prefix))
            .count();
        let expected_count = usize::from(new_event_set.contains(&row));
        assert_eq!(
            matches, expected_count,
            "newly mounted recycled row {row} journal count must match error= count: events={new_events:?}"
        );
    }

    // Extra frames after scroll do not re-fire recycled rows or duplicate their journal lines.
    settle(&mut p);
    assert_eq!(
        parse_row_log(&get_slots(&mut p)),
        scrolled_events,
        "recycled failing rows must not re-fire per frame"
    );
    let settled_logs = get_logs(&mut p);
    for &row in &new_event_set {
        let expected_prefix =
            format!("image app:/cache/row-{row}.jpg: too large for the image budget: ");
        assert_eq!(
            settled_logs
                .iter()
                .filter(|l| l.contains(&expected_prefix))
                .count(),
            1,
            "recycled row {row} must not re-journal per frame"
        );
    }

    // Swap bound image to a smaller file: shows and fires load= with no new error or journal line.
    let swap_btn = find(&p, "swap");
    let now = p.host().now();
    assert!(p
        .host_mut()
        .dispatch_at(swap_btn, exact_runner::Event::Press, now)
        .is_none());
    let _ = p.after_commit();
    settle(&mut p);
    let s2 = get_slots(&mut p);
    assert!(
        p.images().bitmaps.contains_key(&bound_id),
        "swapped smaller file must show"
    );
    assert_eq!(
        s2["errors"].as_f64(),
        Some(1.0),
        "swap to fitting image fires no new error: {s2}"
    );
    assert_eq!(
        s2["loads"].as_f64(),
        Some(1.0),
        "swap to fitting image fires load=: {s2}"
    );
    let logs2 = get_logs(&mut p);
    assert_eq!(
        logs2
            .iter()
            .filter(|l| l.contains("app:/cache/12mp.jpg"))
            .count(),
        1
    );
    assert!(!logs2.iter().any(|l| l.contains("app:/cache/small.png")));
}

#[test]
fn http_redirect_to_data_url_does_not_leak_payload_into_journal() {
    if !crate::own_process() {
        return;
    }
    for key in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ] {
        std::env::remove_var(key);
    }
    std::env::set_var("NO_PROXY", "127.0.0.1,localhost");
    std::env::set_var("EXACT_PICTURES_AT_MOUNT", "0");
    std::env::set_var("EXACT_PICTURE_PARTS", "1");
    std::env::set_var("EXACT_IMAGE_VIEWPORTS", "8");

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = stop.clone();
    let secret = "SECRET_BASE64_PAYLOAD_XYZ";
    let server = std::thread::spawn(move || {
        use std::io::{Read, Write};
        if let Ok((mut stream, _)) = listener.accept() {
            if stop_srv.load(Ordering::Acquire) {
                return;
            }
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let reply = format!(
                "HTTP/1.1 302 Found\r\nLocation: data:image/png;base64,{secret}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(reply.as_bytes());
        }
    });

    struct ShutdownGuard {
        addr: std::net::SocketAddr,
        stop: Arc<AtomicBool>,
        handle: Option<std::thread::JoinHandle<()>>,
    }
    impl Drop for ShutdownGuard {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            let _ = std::net::TcpStream::connect_timeout(&self.addr, Duration::from_secs(1));
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }
    let _guard = ShutdownGuard {
        addr,
        stop,
        handle: Some(server),
    };

    let url = format!("http://{addr}/redir.png?sig=tok#frag");
    let source = format!(
        r#"component App
  state errors = 0
  action failed(m: string)
    errors = errors + 1
  view
    column width=300 height=300
      image "{url}" width=100 height=100 error=failed testId="pic"
"#
    );
    let (mut p, err) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(&source),
        (),
        (300., 300.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(err.is_none(), "{err:?}");
    for _ in 0..4 {
        let _ = p.frame();
        p.wait_images(SETTLED);
        p.poll_images();
    }

    let state: serde_json::Value =
        serde_json::from_str(&crate::agent::handle(&mut p, r#"{"op":"state"}"#)).unwrap();
    assert_eq!(state["slots"]["errors"].as_f64(), Some(1.0));
    let logs: serde_json::Value =
        serde_json::from_str(&crate::agent::handle(&mut p, r#"{"op":"logs"}"#)).unwrap();
    let lines: Vec<&str> = logs["lines"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    let expected = format!("image http://{addr}/redir.png: decode failed");
    assert!(
        lines.iter().any(|l| l.ends_with(&expected)),
        "expected redacted closed-set journal line {expected:?}, got {lines:?}"
    );
    for line in &lines {
        assert!(
            !line.contains(secret),
            "redirect payload leaked into journal: {line:?}"
        );
        assert!(
            !line.contains("sig=tok"),
            "query leaked into journal: {line:?}"
        );
    }
}

#[test]
fn journal_source_redacts_secrets_and_preserves_readable_paths() {
    assert_eq!(journal_source("app:/cache/12mp.jpg"), "app:/cache/12mp.jpg");
    assert_eq!(
        journal_source("app:/cache/My Photo.jpg?token=secret#frag"),
        "app:/cache/My Photo.jpg"
    );
    assert_eq!(journal_source("app:/cache/café.jpg"), "app:/cache/café.jpg");
    assert_eq!(
        journal_source("app:/dir/user@2x.png"),
        "app:/dir/user@2x.png"
    );
    // Significant filename spaces and path controls stay faithful instead of naming another asset.
    assert_eq!(journal_source(" Beach.jpg"), " Beach.jpg");
    assert_eq!(journal_source("Beach.jpg "), "Beach.jpg ");
    assert_eq!(journal_source("assets/A\tB.jpg"), "assets/A\\tB.jpg");
    assert_eq!(
        journal_source("app:/cache/ Beach\t1.jpg?tok=1#frag"),
        "app:/cache/ Beach\\t1.jpg"
    );
    assert_eq!(
        journal_source("https://reader:secret@cdn.example/photo.jpg?sig=1#top"),
        "https://cdn.example/photo.jpg"
    );
    assert_eq!(
        journal_source("https://reader:secret@cdn.example/A\tB.jpg?sig=1"),
        "https://cdn.example/A\\tB.jpg"
    );
    assert_eq!(
        journal_source(" https://reader:secret@cdn.example/photo.jpg"),
        " https://cdn.example/photo.jpg"
    );
    assert_eq!(
        journal_source("https://us\ter:pa\nss@cdn.example/photo.jpg"),
        "https://cdn.example/photo.jpg"
    );
    assert_eq!(
        journal_source("//reader:secret@cdn.example/photo.jpg"),
        "//cdn.example/photo.jpg"
    );
    assert_eq!(
        journal_source("/\t/reader:secret@cdn.example/photo.jpg"),
        "/\\t/cdn.example/photo.jpg"
    );
    assert_eq!(
        journal_source(" \t\r\nDaTa:\nimage/png;base64,AAAA"),
        "data:"
    );
    assert_eq!(journal_source("https://user:pass@"), "invalid URL");
    assert_eq!(journal_source("https://user:pass@ "), "invalid URL");
    assert_eq!(
        journal_source("/\u{2028}logo@2x.png"),
        "/\\u{2028}logo@2x.png"
    );
    assert_eq!(
        journal_source("file:///tmp/user@2x.png"),
        "file:///tmp/user@2x.png"
    );
    assert_eq!(
        journal_source("file://user:pass@host/photo.png"),
        "file://host/photo.png"
    );
    assert_eq!(journal_source("data:?secret=1"), "data:");
    assert_eq!(journal_source("?data:image/png;base64,AAAA"), "");
    assert_eq!(journal_source("da?ta:image/png;base64,AAAA"), "da");
    assert_eq!(
        journal_source("data\x00:image/png;base64,AAAA"),
        "data\\u{0}:image/png;base64,AAAA"
    );
    assert_eq!(
        journal_source("data :image/png;base64,AAAA"),
        "data :image/png;base64,AAAA"
    );
    assert_eq!(
        journal_source(" \t\r\nDa\tTa:\nimage/png;base64,AAAA"),
        "data:"
    );

    // A 1 MiB data: URL is recognized from its scheme prefix without scanning
    // the payload or allocating the URL normalization/offset buffers.
    let one_mib_data = format!("data:image/jpeg;base64,{}@", "A".repeat(1024 * 1024));
    let (redacted, peak, _) = measure_allocations(|| journal_source(&one_mib_data));
    assert_eq!(redacted, "data:");
    assert_eq!(
        peak, 0,
        "1 MiB data: URL redaction must allocate zero bytes, got peak={peak}"
    );
    let spaced_one_mib = format!(
        " \t\r\nDa\tTa:\nimage/jpeg;base64,{}",
        "A".repeat(1024 * 1024)
    );
    let (redacted_spaced, peak_spaced, _) = measure_allocations(|| journal_source(&spaced_one_mib));
    assert_eq!(redacted_spaced, "data:");
    assert_eq!(
        peak_spaced, 0,
        "whitespace-prefixed 1 MiB data: URL redaction must allocate zero bytes, got peak={peak_spaced}"
    );
    let (plain, peak_plain, _) =
        measure_allocations(|| journal_source("app:/cache/12mp.jpg?sig=1"));
    assert_eq!(plain, "app:/cache/12mp.jpg");
    assert_eq!(peak_plain, 0);
    let (_, peak_16, _) = measure_allocations(|| {
        let mut j = RefusalJournal::default();
        j.enable();
        let key = ViewKey {
            view: 1,
            generation: 1,
        };
        for assignment in 0..16u64 {
            j.record(2, key, assignment, &one_mib_data, "too large");
        }
        j.take()
    });
    assert!(
        peak_16 < 16 * 1024,
        "16 refusals of a 1 MiB data: URL must not allocate per-payload buffers, got peak={peak_16}"
    );
}

#[test]
fn refusal_reason_covers_all_variants() {
    assert_eq!(
        refusal_reason(Refusal::TooLarge, Some((43_846_993, 33_554_432))),
        "too large for the image budget: needs 43846993 bytes, budget 33554432"
    );
    assert_eq!(refusal_reason(Refusal::TooLarge, None), "too large");
    for (variant, expected) in [
        (Refusal::Overflow, "overflow"),
        (Refusal::InvalidDimensions, "invalid dimensions"),
        (Refusal::EncodedLimit, "encoded limit"),
        (Refusal::HeaderLimit, "header limit"),
        (Refusal::SourcePixels, "source pixels"),
        (Refusal::Budget, "budget"),
        (Refusal::QueueFull, "queue full"),
        (Refusal::SubscriberLimit, "subscriber limit"),
        (Refusal::ConflictingMetadata, "conflicting metadata"),
        (Refusal::Paused, "paused"),
        (Refusal::Shutdown, "shutdown"),
        (Refusal::Stale, "stale"),
        (
            Refusal::ActualExceedsReservation,
            "actual exceeds reservation",
        ),
        (Refusal::DecodeFailed, "decode failed"),
    ] {
        assert_eq!(refusal_reason(variant, None), expected);
    }
}

#[test]
fn one_sync_drains_1025_refusals_and_full_queue_does_not_mark_logged() {
    // 1. One sync observes a failed decode going offscreen plus SUBSCRIPTIONS newly
    //    assigned missing `app:/` files (1,025 refusals in one sync): none is lost.
    let bad = corrupt_idat_png();
    let assets = Assets::selected(
        PathBuf::new(),
        Arc::new(move |name| match name {
            "corrupt-decode.png" => Ok(Some(bad.clone())),
            _ => Ok(None),
        }),
    );

    let mut kernel = Kernel::with_monospace();
    let mut style = StyleProps::default();
    style.mask.set(StyleId::Width);
    style.mask.set(StyleId::Height);
    style.width = Dimension::Points(32.);
    style.height = Dimension::Points(32.);
    let ids: Vec<ViewId> = (2..(2 + exact_raster::SUBSCRIPTIONS as ViewId)).collect();
    let mut ops = Vec::with_capacity(ids.len() * 2 + 4);
    ops.push(Op::CreateView {
        id: 1,
        node_type: NodeType::View,
    });
    for &id in &ids {
        ops.push(Op::CreateView {
            id,
            node_type: NodeType::Image,
        });
        ops.push(Op::SetStyle {
            id,
            patch: Box::new(style.clone()),
        });
    }
    ops.push(Op::SetProp {
        id: 2,
        prop: PropId::ImageSource,
        value: "corrupt-decode.png".into(),
    });
    ops.push(Op::SetChildren {
        id: 1,
        children: ids.clone(),
    });
    ops.push(Op::AttachRoot { id: 1 });
    kernel.apply(0, 1, &ops).unwrap();
    kernel
        .compute_layout(1, exact_kernel::Offer::definite(200., 200.))
        .unwrap();

    let mut images = Images::local(assets);
    images.enable_journal();
    images.sync(&kernel, &[2]);
    // Wait for the header to prepare and decode request to be submitted, then let
    // the worker fail that decode without calling `poll()` to consume the failure.
    let deadline = std::time::Instant::now() + SETTLED;
    let req = loop {
        if let Some((req, _)) = images.views.get(&2).and_then(|v| v.request) {
            break req;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "decode request timed out"
        );
        let rev = images.revision();
        images.poll();
        if images.views.get(&2).and_then(|v| v.request).is_none() {
            images.pause_wait(rev, Duration::from_millis(20));
        }
    };
    while images.backend.session.status(req) != Some(RequestStatus::Failed(Refusal::DecodeFailed)) {
        assert!(
            std::time::Instant::now() < deadline,
            "corrupt decode failure timed out"
        );
        let rev = images.revision();
        if images.backend.session.status(req) != Some(RequestStatus::Failed(Refusal::DecodeFailed))
        {
            images.pause_wait(rev, Duration::from_millis(20));
        }
    }
    assert!(images.take_journal().is_empty());

    // Now move view 2 offscreen while assigning SUBSCRIPTIONS missing `app:/` files
    // across all views (including view 2) in one `sync_visible` call.
    let pid = std::process::id();
    let assign_ops: Vec<Op> = ids
        .iter()
        .map(|&id| Op::SetProp {
            id,
            prop: PropId::ImageSource,
            value: format!("app:/cache/exact-r18-missing-{pid}-{id}.jpg").into(),
        })
        .collect();
    kernel.apply(0, 2, &assign_ops).unwrap();
    images.sync_visible(&kernel, &ids, 1.0, |id| id != 2);

    let lines = images.take_journal();
    assert_eq!(
        lines.len(),
        exact_raster::SUBSCRIPTIONS + 1,
        "one sync with 1 offscreen decode failure + SUBSCRIPTIONS missing app:/ files must emit all 1,025 lines"
    );
    assert_eq!(lines[0], "image corrupt-decode.png: decode failed");
    let last_expected = format!(
        "image app:/cache/exact-r18-missing-{pid}-{}.jpg: decode failed",
        ids.last().unwrap()
    );
    assert!(
        lines.iter().any(|l| l == &last_expected),
        "1,025th refusal must not be dropped"
    );

    // 2. When the pending buffer reaches MAX_PENDING_LINES without draining, an
    //    overflowing assignment is neither accepted nor marked logged, and is
    //    accepted once drained.
    let mut j = RefusalJournal::default();
    j.enable();
    let key = ViewKey {
        view: 1,
        generation: 1,
    };
    for assignment in 0..(MAX_PENDING_LINES as u64) {
        j.record(2, key, assignment, "missing.png", "decode failed");
    }
    let overflow = MAX_PENDING_LINES as u64;
    j.record(2, key, overflow, "overflow.png", "decode failed");
    assert_ne!(
        j.logged.get(&2),
        Some(&(key, overflow)),
        "rejected line must not be marked logged"
    );
    assert_eq!(j.take().len(), MAX_PENDING_LINES);
    j.record(2, key, overflow, "overflow.png", "decode failed");
    assert_eq!(j.take(), vec!["image overflow.png: decode failed"]);
    // Now marked logged: recording the same assignment again emits nothing.
    j.record(2, key, overflow, "overflow.png", "decode failed");
    assert!(j.take().is_empty());
}

#[test]
fn standalone_images_retains_no_refusal_history() {
    let mut kernel = Kernel::with_monospace();
    let mut style = StyleProps::default();
    style.mask.set(StyleId::Width);
    style.mask.set(StyleId::Height);
    style.width = Dimension::Points(64.);
    style.height = Dimension::Points(64.);
    kernel
        .apply(
            0,
            1,
            &[
                Op::CreateView {
                    id: 1,
                    node_type: NodeType::View,
                },
                Op::CreateView {
                    id: 2,
                    node_type: NodeType::Image,
                },
                Op::SetStyle {
                    id: 2,
                    patch: Box::new(style),
                },
                Op::SetChildren {
                    id: 1,
                    children: vec![2],
                },
                Op::AttachRoot { id: 1 },
            ],
        )
        .unwrap();
    kernel
        .compute_layout(1, exact_kernel::Offer::definite(128., 128.))
        .unwrap();

    let mut images = Images::local(Assets::selected(PathBuf::new(), Arc::new(|_| Ok(None))));
    let mut epoch = 1u64;
    // Warm one cycle so one-time map/worker allocations are already live.
    for path in ["missing-a.png", "missing-b.png"] {
        epoch += 1;
        kernel
            .apply(
                0,
                epoch,
                &[Op::SetProp {
                    id: 2,
                    prop: PropId::ImageSource,
                    value: path.into(),
                }],
            )
            .unwrap();
        images.sync(&kernel, &[2]);
        images.wait(SETTLED);
        images.load_events.clear();
    }

    let (_, _, retained) = measure_allocations(|| {
        for i in 0..512u64 {
            let path = if i % 2 == 0 {
                "missing-a.png"
            } else {
                "missing-b.png"
            };
            epoch += 1;
            kernel
                .apply(
                    0,
                    epoch,
                    &[Op::SetProp {
                        id: 2,
                        prop: PropId::ImageSource,
                        value: path.into(),
                    }],
                )
                .unwrap();
            images.sync(&kernel, &[2]);
            images.wait(SETTLED);
            images.load_events.clear();
        }
    });
    assert!(
        retained < 64 * 1024,
        "standalone Images without journaling must retain no refusal history, retained={retained}"
    );
    assert!(images.take_journal().is_empty());
}

#[test]
fn overlong_non_data_source_writes_journal_line_and_renews_when_recycled() {
    let overlong = format!(
        "https://user:secret@example.com/assets/{}?token=xyz",
        "a".repeat(4100)
    );
    let mut kernel = Kernel::with_monospace();
    kernel
        .apply(
            0,
            1,
            &[
                Op::CreateView {
                    id: 1,
                    node_type: NodeType::View,
                },
                Op::CreateView {
                    id: 2,
                    node_type: NodeType::Image,
                },
                Op::SetProp {
                    id: 2,
                    prop: PropId::ImageSource,
                    value: overlong.as_str().into(),
                },
                Op::SetChildren {
                    id: 1,
                    children: vec![2],
                },
                Op::AttachRoot { id: 1 },
            ],
        )
        .unwrap();
    kernel
        .compute_layout(1, exact_kernel::Offer::definite(128., 128.))
        .unwrap();

    let mut images = Images::local(Assets::selected(PathBuf::new(), Arc::new(|_| Ok(None))));
    images.enable_journal();
    images.sync(&kernel, &[2]);
    let events = std::mem::take(&mut images.load_events);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].error.as_deref(), Some("a source over 4096 bytes"));
    let lines = images.take_journal();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("image https://example.com/assets/")
            && lines[0].ends_with(": a source over 4096 bytes"),
        "expected redacted journal line: {:?}",
        lines[0]
    );
    assert!(!lines[0].contains("secret") && !lines[0].contains("token=xyz"));

    // Repeating sync on the same row emits neither a second event nor a second line.
    images.sync(&kernel, &[2]);
    assert!(images.load_events.is_empty());
    assert!(images.take_journal().is_empty());

    // Recycling the pixel-less row to the same over-long source resets state and re-emits error + journal.
    images.renew(&kernel, &[2]);
    images.sync(&kernel, &[2]);
    let events = std::mem::take(&mut images.load_events);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].error.as_deref(), Some("a source over 4096 bytes"));
    assert_eq!(images.take_journal().len(), 1);
}

#[test]
fn renew_resets_event_state_for_pixel_less_same_source_recycled_rows() {
    let small_bytes = cached_small_png();
    let big_bytes = cached_wide_oversized_png();
    let mut kernel = Kernel::with_monospace();
    let mut style = StyleProps::default();
    style.mask.set(StyleId::Width);
    style.mask.set(StyleId::Height);
    style.width = Dimension::Points(800.);
    style.height = Dimension::Points(600.);
    kernel
        .apply(
            0,
            1,
            &[
                Op::CreateView {
                    id: 1,
                    node_type: NodeType::View,
                },
                Op::CreateView {
                    id: 2,
                    node_type: NodeType::Image,
                },
                Op::SetStyle {
                    id: 2,
                    patch: Box::new(style),
                },
                Op::SetProp {
                    id: 2,
                    prop: PropId::ImageSource,
                    value: "big.png".into(),
                },
                Op::SetChildren {
                    id: 1,
                    children: vec![2],
                },
                Op::AttachRoot { id: 1 },
            ],
        )
        .unwrap();
    kernel
        .compute_layout(1, exact_kernel::Offer::definite(800., 600.))
        .unwrap();

    let small_for_loader = small_bytes.clone();
    let big_for_loader = big_bytes.clone();
    let mut images = Images::local(Assets::selected(
        PathBuf::new(),
        Arc::new(move |name| match name {
            "small.png" => Ok(Some(small_for_loader.clone())),
            "big.png" => Ok(Some(big_for_loader.clone())),
            _ => Ok(None),
        }),
    ));
    images.enable_journal();
    images.backend.session.set_budget(SESSION_BYTES);

    // 1. Pixel-less budget refusal: renewing to the same source re-emits error= and journals again.
    images.sync(&kernel, &[2]);
    images.wait(SETTLED);
    assert!(!images.bitmaps.contains_key(&2));
    let events = std::mem::take(&mut images.load_events);
    assert_eq!(events.len(), 1);
    assert!(events[0].error.is_some());
    assert_eq!(images.take_journal().len(), 1);

    images.renew(&kernel, &[2]);
    images.sync(&kernel, &[2]);
    images.wait(SETTLED);
    let events = std::mem::take(&mut images.load_events);
    assert_eq!(events.len(), 1, "recycled row must emit a fresh error=");
    assert!(events[0].error.is_some());
    assert_eq!(images.take_journal().len(), 1);

    // 2. Metadata-only (`display: none`, pixel-less) load: renewing to the same source re-emits load=.
    let mut hidden = StyleProps::default();
    hidden.mask.set(StyleId::Display);
    hidden.display = exact_kernel::Display::None;
    kernel
        .apply(
            0,
            2,
            &[
                Op::SetStyle {
                    id: 2,
                    patch: Box::new(hidden),
                },
                Op::SetProp {
                    id: 2,
                    prop: PropId::ImageSource,
                    value: "small.png".into(),
                },
            ],
        )
        .unwrap();
    images.sync(&kernel, &[2]);
    images.wait(SETTLED);
    assert!(!images.bitmaps.contains_key(&2));
    let events = std::mem::take(&mut images.load_events);
    assert_eq!(events.len(), 1);
    assert!(events[0].error.is_none());

    images.renew(&kernel, &[2]);
    images.sync(&kernel, &[2]);
    images.wait(SETTLED);
    let events = std::mem::take(&mut images.load_events);
    assert_eq!(
        events.len(),
        1,
        "recycled pixel-less row must emit a fresh metadata load="
    );
    assert!(events[0].error.is_none());
}
