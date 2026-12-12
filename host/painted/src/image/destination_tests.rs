//! A picture under `display: none` is not decoded: its natural size and its
//! `load` come from its header, it decodes once it shows, and a source that
//! fails for good leaves no picture and no natural size (LLP 1145 D5).
use super::*;
use exact_kernel::{Display, Op, StyleId, StyleProps};

const SETTLED: Duration = Duration::from_secs(60);

#[test]
fn a_picture_under_display_none_loads_from_its_header_and_decodes_once_shown() {
    let mut k = hidden("2");
    let mut images = Images::with_assets(assets(|_| encoded(18, 12)));
    let mut reports = images.sync(&k, &[2]);
    reports.extend(images.wait(SETTLED));
    assert_eq!(reports, [(2, Some((18., 12.)))], "the size from its header");
    assert!(images.views[&2].request.is_none());
    assert!(!images.bitmaps.contains_key(&2));
    assert!(!images.awaited(), "a window shows without it");
    assert_eq!(loads(&images), [None]);

    show(&mut k, Display::Block);
    images.sync(&k, &[2]);
    images.wait(SETTLED);
    assert_eq!(images.bitmaps[&2].natural(), (18, 12));
    assert_eq!(loads(&images), [None], "one event per source");
    let first = images.bitmaps[&2].clone();

    // Hidden again: its pixels go cold, and showing it again takes them from the cache.
    show(&mut k, Display::None);
    images.sync(&k, &[2]);
    images.wait(SETTLED);
    assert!(!images.bitmaps.contains_key(&2));
    assert!(images.views[&2].lease.is_none());

    show(&mut k, Display::Block);
    images.sync(&k, &[2]);
    assert!(
        images
            .bitmaps
            .get(&2)
            .is_some_and(|b| Arc::ptr_eq(b, &first)),
        "shown again from the cache without decoding"
    );
}

#[test]
fn a_decode_that_fails_after_a_header_load_leaves_no_size_and_asks_no_more() {
    let mut k = hidden("2");
    let mut images = Images::with_assets(assets(|_| {
        // A header that reads and pixels that do not: compressed data that inflates to nothing
        let mut png = encoded(18, 12).to_vec();
        let data = png.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
        png[data..data + 8].fill(0xff);
        png.into()
    }));
    let mut reports = images.sync(&k, &[2]);
    reports.extend(images.wait(SETTLED));
    assert_eq!(reports, [(2, Some((18., 12.)))]);

    show(&mut k, Display::Block);
    let mut reports = images.sync(&k, &[2]);
    reports.extend(images.wait(SETTLED));
    assert_eq!(
        reports,
        [(2, None)],
        "a picture that fails for good has no natural size"
    );
    assert!(images.views[&2].errored);
    assert!(
        !images.pending() && !images.awaited(),
        "nothing more is asked"
    );
    assert_eq!(loads(&images), [None], "no error follows its load");
}

#[test]
fn an_over_long_replacement_clears_a_size_from_a_header() {
    let mut k = hidden("2");
    let mut images = Images::with_assets(assets(|_| encoded(18, 12)));
    images.sync(&k, &[2]);
    images.wait(SETTLED);
    let long = format!("data:image/png;base64,{}", "A".repeat(2 << 20));
    k.apply(0, k.epoch() + 1, &[source(2, &long)]).unwrap();
    assert_eq!(images.sync(&k, &[2]), [(2, None)]);
}

#[test]
fn a_package_picture_retires_in_flight_asks_on_hide_and_emits_one_load_when_drawn() {
    let mut k = hidden("photos:agent-1");
    let mut size = StyleProps::default().with_rows(|rows| {
        rows.width = exact_kernel::Dimension::Points(20.);
        rows.height = exact_kernel::Dimension::Points(15.);
    });
    size.mask.set(StyleId::Width);
    size.mask.set(StyleId::Height);
    k.apply(
        0,
        k.epoch() + 1,
        &[Op::SetStyle {
            id: 2,
            patch: Box::new(size),
        }],
    )
    .unwrap();
    let mut images = Images::with_assets(assets(|name| {
        panic!("a package picture opened as a file: {name}")
    }));
    images.set_package_schemes(vec!["photos".into()]);
    images.sync(&k, &[2]);
    assert!(images.package_asks().is_empty(), "not asked without a box");
    assert!(loads(&images).is_empty());

    // Show, let the shell take the ask, then hide before the reply lands.
    show(&mut k, Display::Block);
    k.compute_layout(1, exact_kernel::Offer::definite(400., 400.))
        .unwrap();
    images.sync(&k, &[2]);
    let ask1 = images.package_asks().remove(0);
    show(&mut k, Display::None);
    images.sync(&k, &[2]);
    let pix = |w, h| tiny_skia::Pixmap::new(w, h).unwrap();
    assert!(
        images
            .package_answer(ask1.ticket, Ok(pix(40, 30)))
            .is_empty(),
        "a hidden reply installs neither bitmap nor size"
    );
    assert!(!images.bitmaps.contains_key(&2));
    assert!(loads(&images).is_empty(), "no load while hidden");

    // Showing again asks anew, ignores the stale ticket, draws, and emits one load.
    show(&mut k, Display::Block);
    k.compute_layout(1, exact_kernel::Offer::definite(400., 400.))
        .unwrap();
    images.sync(&k, &[2]);
    let ask2 = images.package_asks().remove(0);
    assert_ne!(ask2.ticket, ask1.ticket);
    assert!(images
        .package_answer(ask1.ticket, Ok(pix(10, 10)))
        .is_empty());
    assert_eq!(
        images.package_answer(ask2.ticket, Ok(pix(40, 30))),
        [(2, Some((40., 30.)))]
    );
    assert_eq!(images.bitmaps[&2].natural(), (40, 30));
    assert_eq!(loads(&images), [None], "first drawn reply emits load");

    // A later growth re-ask of the same assignment emits no second load.
    images.sync_visible(&k, &[2], 4., |_| true);
    let ask3 = images.package_asks().remove(0);
    assert_eq!(
        images.package_answer(ask3.ticket, Ok(pix(80, 60))),
        [(2, Some((80., 60.)))]
    );
    assert_eq!(loads(&images), [None], "one load per source assignment");
}

#[test]
fn a_failed_replacement_while_hidden_clears_a_drawn_or_header_natural_size() {
    // Drawn A -> collapse (bitmap goes cold) -> corrupt local B while hidden: clears A's size.
    let mut k = hidden("good");
    show(&mut k, Display::Block);
    let mut images = Images::with_assets(assets(|name| {
        if name == "good" {
            encoded(18, 12)
        } else {
            b"not a png".to_vec().into()
        }
    }));
    images.sync(&k, &[2]);
    images.wait(SETTLED);
    assert_eq!(images.bitmaps[&2].natural(), (18, 12));
    show(&mut k, Display::None);
    images.sync(&k, &[2]);
    images.wait(SETTLED);
    assert!(!images.bitmaps.contains_key(&2));
    k.apply(0, k.epoch() + 1, &[source(2, "broken")]).unwrap();
    let mut reports = images.sync(&k, &[2]);
    reports.extend(images.wait(SETTLED));
    assert_eq!(reports, [(2, None)], "previous drawn size is withdrawn");
    assert!(images.views[&2].errored);
    assert_eq!(loads(&images).len(), 1);
    assert!(loads(&images)[0].is_some());

    // Hidden header-only A -> corrupt local B while hidden: clears A's header size.
    let mut k = hidden("good");
    let mut images = Images::with_assets(assets(|name| {
        if name == "good" {
            encoded(24, 16)
        } else {
            b"not a png".to_vec().into()
        }
    }));
    let mut reports = images.sync(&k, &[2]);
    reports.extend(images.wait(SETTLED));
    assert_eq!(reports, [(2, Some((24., 16.)))]);
    k.apply(0, k.epoch() + 1, &[source(2, "broken")]).unwrap();
    let mut reports = images.sync(&k, &[2]);
    reports.extend(images.wait(SETTLED));
    assert_eq!(reports, [(2, None)], "previous header size is withdrawn");
    assert!(images.views[&2].errored);
    assert_eq!(loads(&images).len(), 1);
    assert!(loads(&images)[0].is_some());
}

#[test]
fn an_async_replacement_that_fails_clears_old_pixels_and_natural_size() {
    let mut k = hidden("good");
    show(&mut k, Display::Block);
    let mut images = Images::with_assets(assets(|name| {
        if name == "good" {
            encoded(18, 12)
        } else {
            b"not a png".to_vec().into()
        }
    }));
    images.sync(&k, &[2]);
    images.wait(SETTLED);
    assert_eq!(images.bitmaps[&2].natural(), (18, 12));
    assert_eq!(loads(&images), [None]);

    k.apply(0, k.epoch() + 1, &[source(2, "broken")]).unwrap();
    let mut reports = images.sync(&k, &[2]);
    reports.extend(images.wait(SETTLED));
    assert_eq!(reports, [(2, None)]);
    assert!(!images.bitmaps.contains_key(&2));
    assert!(images.views[&2].lease.is_none());
    assert!(images.views[&2].errored);
    assert!(!images.pending() && !images.awaited());
    assert_eq!(loads(&images).len(), 1);
    assert!(loads(&images)[0].is_some());
}

#[test]
fn hiding_a_picture_while_its_decode_runs_cancels_the_decode_even_when_off_screen() {
    let mut k = hidden("2");
    show(&mut k, Display::Block);
    let mut images = Images::with_assets(assets(|_| encoded(18, 12)));
    assert!(images.prepare_metadata(&k, &[2], SETTLED));

    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    struct ReleaseOnDrop(Option<std::sync::mpsc::Sender<()>>);
    impl Drop for ReleaseOnDrop {
        fn drop(&mut self) {
            if let Some(tx) = self.0.take() {
                let _ = tx.send(());
            }
        }
    }
    let mut release = ReleaseOnDrop(Some(release_tx));
    let started = std::sync::Mutex::new(started_tx);
    let gate = std::sync::Mutex::new(release_rx);
    *images.backend.hook.lock().unwrap() = Some(Arc::new(move |_, _| {
        let _ = started.lock().unwrap().send(());
        let _ = gate.lock().unwrap().recv();
    }));

    images.enable_decode();
    images.poll();
    let req = images.views[&2]
        .request
        .expect("decode request submitted")
        .0;
    started_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("decode worker started");
    assert_eq!(
        images.backend.session.status(req),
        Some(RequestStatus::Decoding)
    );

    // Collapse the picture and take it out of the visible viewport at the same time.
    show(&mut k, Display::None);
    let reports = images.sync_visible(&k, &[2], 1., |_| false);
    assert_eq!(reports, [(2, Some((18., 12.)))]);
    assert!(images.views[&2].request.is_none());
    assert!(images.stats().cancelled >= 1);
    assert!(!images.bitmaps.contains_key(&2));
    assert!(!images.pending_shown());
    assert_eq!(loads(&images), [None]);

    if let Some(tx) = release.0.take() {
        let _ = tx.send(());
    }
    images.wait(SETTLED);
}

#[test]
fn pending_shown_ignores_hidden_pictures_waiting_on_their_header() {
    let (gate_tx, gate_rx) = std::sync::mpsc::channel();
    let gate = std::sync::Mutex::new(gate_rx);
    let k = hidden("slow");
    let mut images = Images::with_assets(assets(move |_| {
        let _ = gate.lock().unwrap().recv();
        encoded(18, 12)
    }));
    images.sync(&k, &[2]);
    assert!(images.pending(), "header read is still in flight");
    assert!(
        !images.pending_shown(),
        "a fragment does not wait on a hidden picture"
    );
    let _ = gate_tx.send(());
    images.wait(SETTLED);
    assert!(!images.pending());
}

#[test]
fn symbol_replacement_retires_package_ask_and_allows_returning_to_same_photo() {
    let mut k = hidden("photos:sym");
    show(&mut k, Display::Block);
    let mut images = Images::with_assets(assets(|_| encoded(16, 16)));
    images.set_package_schemes(vec!["photos".into()]);
    let pix = |w, h| tiny_skia::Pixmap::new(w, h).unwrap();

    // Part A: held failure after switching to a symbol clears neither size nor emits error.
    let _ = images.sync(&k, &[2]);
    let held = images.package_asks().remove(0);
    k.apply(0, k.epoch() + 1, &[source(2, "symbol:star")])
        .unwrap();
    let _ = images.sync(&k, &[2]);
    assert!(
        images
            .package_answer(
                held.ticket,
                Err(PackageError::Failed("NotFoundError".into()))
            )
            .is_empty(),
        "late package failure after symbol replacement is dropped"
    );
    assert!(
        loads(&images).is_empty(),
        "symbol receives no package error"
    );

    // Part B: drawn photo -> symbol -> same photo asks fresh and restores pixels.
    k.apply(0, k.epoch() + 1, &[source(2, "photos:return")])
        .unwrap();
    let _ = images.sync(&k, &[2]);
    let first = images.package_asks().remove(0);
    assert_eq!(
        images.package_answer(first.ticket, Ok(pix(24, 18))),
        [(2, Some((24., 18.)))]
    );
    assert!(images.bitmaps.contains_key(&2));
    k.apply(0, k.epoch() + 1, &[source(2, "symbol:star")])
        .unwrap();
    let _ = images.sync(&k, &[2]);
    assert!(!images.bitmaps.contains_key(&2));
    k.apply(0, k.epoch() + 1, &[source(2, "photos:return")])
        .unwrap();
    let _ = images.sync(&k, &[2]);
    let again = images.package_asks();
    assert_eq!(
        again.len(),
        1,
        "returning from symbol re-asks the same photo"
    );
    assert_eq!(
        images.package_answer(again[0].ticket, Ok(pix(24, 18))),
        [(2, Some((24., 18.)))]
    );
    assert!(images.bitmaps.contains_key(&2));
}

#[test]
fn revoking_displayed_package_source_during_replacement_clears_it_and_keeps_replacement() {
    let mut k = hidden("photos:a");
    show(&mut k, Display::Block);
    let mut images = Images::with_assets(assets(|_| encoded(16, 16)));
    images.set_package_schemes(vec!["photos".into()]);
    let pix = |w, h| tiny_skia::Pixmap::new(w, h).unwrap();

    let _ = images.sync(&k, &[2]);
    let ask_a = images.package_asks().remove(0);
    assert_eq!(
        images.package_answer(ask_a.ticket, Ok(pix(40, 30))),
        [(2, Some((40., 30.)))]
    );
    assert!(images.bitmaps.contains_key(&2));
    assert_eq!(loads(&images), [None]);

    // Replace with slow photos:b, then revoke photos:a before photos:b answers.
    k.apply(0, k.epoch() + 1, &[source(2, "photos:b")]).unwrap();
    let _ = images.sync(&k, &[2]);
    let ask_b = images.package_asks().remove(0);
    assert!(
        images.bitmaps.contains_key(&2),
        "replacement keeps A visible until B or revocation"
    );
    assert_eq!(
        images.package_changed("photos:a", true),
        [(2, None)],
        "revoking A clears A's pixels and natural size even while B is requested"
    );
    assert!(!images.bitmaps.contains_key(&2));
    assert!(loads(&images).is_empty(), "revoking A emits no error for B");

    // B's in-flight ask still lands and draws.
    assert_eq!(
        images.package_answer(ask_b.ticket, Ok(pix(80, 60))),
        [(2, Some((80., 60.)))]
    );
    assert!(images.bitmaps.contains_key(&2));
    assert_eq!(loads(&images), [None]);
}

#[test]
fn refused_package_picture_emits_error_once_and_cancelled_ask_retries_without_error() {
    let mut k = hidden("photos:denied");
    show(&mut k, Display::Block);
    let mut images = Images::with_assets(assets(|_| encoded(16, 16)));
    images.set_package_schemes(vec!["photos".into()]);
    let pix = |w, h| tiny_skia::Pixmap::new(w, h).unwrap();

    // Part A: admission refusal delivers `error` once; later retry draws without a second `load`.
    let _ = images.sync(&k, &[2]);
    let ask1 = images.package_asks().remove(0);
    assert_eq!(
        images.package_answer(ask1.ticket, Err(PackageError::Refused("denied".into()))),
        [(2, None)]
    );
    assert_eq!(loads(&images), [Some("denied".into())]);
    k.apply(
        0,
        k.epoch() + 1,
        &[Op::CreateView {
            id: 99,
            node_type: NodeType::View,
        }],
    )
    .unwrap();
    let _ = images.sync(&k, &[2]);
    let ask2 = images.package_asks().remove(0);
    assert_eq!(
        images.package_answer(ask2.ticket, Ok(pix(32, 24))),
        [(2, Some((32., 24.)))]
    );
    assert!(images.bitmaps.contains_key(&2));
    assert_eq!(
        loads(&images),
        [Some("denied".into())],
        "successful readmission after refusal delivers no second load"
    );

    // Part B: shell cancellation delivers no `error`; retry after commit draws and delivers `load` once.
    k.apply(0, k.epoch() + 1, &[source(2, "photos:cancel")])
        .unwrap();
    let _ = images.sync(&k, &[2]);
    let cancel_ask = images.package_asks().remove(0);
    assert!(images
        .package_answer(cancel_ask.ticket, Err(PackageError::Cancelled))
        .is_empty());
    assert_eq!(loads(&images), [], "cancellation emits no error");
    assert!(
        images.bitmaps.contains_key(&2),
        "cancellation does not clear previously displayed pixels"
    );
    k.apply(
        0,
        k.epoch() + 1,
        &[Op::CreateView {
            id: 100,
            node_type: NodeType::View,
        }],
    )
    .unwrap();
    let _ = images.sync(&k, &[2]);
    let retry_ask = images.package_asks().remove(0);
    assert_eq!(
        images.package_answer(retry_ask.ticket, Ok(pix(20, 10))),
        [(2, Some((20., 10.)))]
    );
    assert_eq!(
        loads(&images),
        [None],
        "retry after cancellation delivers load once"
    );
}

#[test]
fn revocation_retires_refusal_retry_and_repeated_revocations_are_idempotent() {
    let mut k = hidden("photos:deny-revoke");
    show(&mut k, Display::Block);
    let mut images = Images::with_assets(assets(|_| encoded(16, 16)));
    images.set_package_schemes(vec!["photos".into()]);
    let pix = |w, h| tiny_skia::Pixmap::new(w, h).unwrap();

    // Part A: denial -> revocation -> later commit must not restart the revoked assignment.
    let _ = images.sync(&k, &[2]);
    let ask1 = images.package_asks().remove(0);
    assert_eq!(
        images.package_answer(ask1.ticket, Err(PackageError::Refused("denied".into()))),
        [(2, None)]
    );
    assert_eq!(loads(&images), [Some("denied".into())]);
    assert!(images
        .package_changed("photos:deny-revoke", true)
        .is_empty());
    assert_eq!(
        loads(&images),
        [Some("denied".into())],
        "revoking an already-denied unshown picture adds no duplicate error"
    );
    k.apply(
        0,
        k.epoch() + 1,
        &[Op::CreateView {
            id: 101,
            node_type: NodeType::View,
        }],
    )
    .unwrap();
    let _ = images.sync(&k, &[2]);
    assert!(
        images.package_asks().is_empty(),
        "revoked picture does not restart after a later commit"
    );

    // Part B: displayed photo revoked twice emits one revocation withdrawal and error.
    k.apply(0, k.epoch() + 1, &[source(2, "photos:twice")])
        .unwrap();
    let _ = images.sync(&k, &[2]);
    let ask2 = images.package_asks().remove(0);
    assert_eq!(
        images.package_answer(ask2.ticket, Ok(pix(30, 20))),
        [(2, Some((30., 20.)))]
    );
    assert_eq!(loads(&images), [None]);
    assert_eq!(images.package_changed("photos:twice", true), [(2, None)]);
    assert_eq!(loads(&images), [None, Some("revoked".into())]);
    assert!(
        images.package_changed("photos:twice", true).is_empty(),
        "second revocation produces no duplicate size withdrawal"
    );
    assert_eq!(
        loads(&images),
        [None, Some("revoked".into())],
        "second revocation emits no duplicate error"
    );

    // Part C: revoking a displayed photo while a content refresh is held still
    // withdraws its pixels and emits one revocation error, and a repeat is a no-op.
    k.apply(0, k.epoch() + 1, &[source(2, "photos:refresh-revoke")])
        .unwrap();
    let _ = images.sync(&k, &[2]);
    let initial = images.package_asks().remove(0);
    assert_eq!(
        images.package_answer(initial.ticket, Ok(pix(32, 24))),
        [(2, Some((32., 24.)))]
    );
    assert!(images.bitmaps.contains_key(&2));
    assert_eq!(loads(&images), [None]);
    assert!(images
        .package_changed("photos:refresh-revoke", false)
        .is_empty());
    let _ = images.sync(&k, &[2]);
    let refresh = images.package_asks().remove(0);
    assert!(
        images.bitmaps.contains_key(&2),
        "previous pixels remain displayed while refresh is held"
    );
    assert_eq!(
        images.package_changed("photos:refresh-revoke", true),
        [(2, None)]
    );
    assert!(!images.bitmaps.contains_key(&2));
    assert_eq!(
        images.take_retired_package_tickets(),
        [refresh.ticket],
        "revocation retires the held refresh ask"
    );
    assert_eq!(
        loads(&images),
        [None, Some("revoked".into())],
        "revocation during refresh emits the required revocation error"
    );
    assert!(
        images
            .package_changed("photos:refresh-revoke", true)
            .is_empty(),
        "second revocation after refresh-revocation is idempotent"
    );
    assert_eq!(
        loads(&images),
        [None, Some("revoked".into())],
        "second revocation adds no duplicate error"
    );
}

#[test]
fn projected_status_demand_gives_a_css_hidden_image_a_destination_until_removed() {
    // Ordinary image under `display: none` with active status projection decodes,
    // and drops its bitmap with no decode owed once projection ends.
    let mut k = hidden("icon.png");
    let mut images = Images::with_assets(assets(|_| encoded(64, 64)));
    images.status_sizes.insert(2, 24);
    let _ = images.sync(&k, &[2]);
    let _ = images.wait(SETTLED);
    assert!(
        images.bitmaps.contains_key(&2),
        "projected status image decodes even when authored display: none"
    );
    assert_eq!(loads(&images), [None]);

    images.status_sizes.clear();
    let _ = images.sync(&k, &[]);
    let _ = images.poll();
    assert!(!images.bitmaps.contains_key(&2));
    assert!(!images.pending());
    assert!(!images.pending_shown());

    // Package picture under `display: none` asks while projected and retires when unprojected.
    k.apply(0, k.epoch() + 1, &[source(2, "photos:tray")])
        .unwrap();
    images.set_package_schemes(vec!["photos".into()]);
    images.status_sizes.insert(2, 24);
    let _ = images.sync(&k, &[2]);
    let asks = images.package_asks();
    assert_eq!(asks.len(), 1);
    assert_eq!((asks[0].width, asks[0].height), (24, 24));
    images.status_sizes.clear();
    let _ = images.sync(&k, &[]);
    assert_eq!(images.take_retired_package_tickets(), [asks[0].ticket]);
    assert!(!images.pending_shown());
}

/// Image 2 in view 1, which is `display: none`.
fn hidden(src: &str) -> Kernel {
    let mut k = Kernel::with_monospace();
    let (view, image) = (NodeType::View, NodeType::Image);
    let ops = [
        Op::CreateView {
            id: 1,
            node_type: view,
        },
        Op::CreateView {
            id: 2,
            node_type: image,
        },
        source(2, src),
        Op::SetStyle {
            id: 1,
            patch: display(Display::None),
        },
        Op::SetChildren {
            id: 1,
            children: vec![2],
        },
        Op::AttachRoot { id: 1 },
    ];
    k.apply(0, 1, &ops).unwrap();
    k
}

fn show(k: &mut Kernel, value: Display) {
    let patch = display(value);
    k.apply(0, k.epoch() + 1, &[Op::SetStyle { id: 1, patch }])
        .unwrap();
}

fn display(value: Display) -> Box<StyleProps> {
    let mut style = StyleProps::default().with_rows(|rows| {
        rows.display = value;
    });
    style.mask.set(StyleId::Display);
    Box::new(style)
}

fn source(id: ViewId, value: &str) -> Op {
    Op::SetProp {
        id,
        prop: PropId::ImageSource,
        value: value.into(),
    }
}

/// Each image 2 event's error.
fn loads(images: &Images) -> Vec<Option<String>> {
    images
        .load_events
        .iter()
        .filter(|e| e.id == 2)
        .map(|e| e.error.clone())
        .collect()
}

fn assets(bytes: impl Fn(&str) -> Arc<[u8]> + Send + Sync + 'static) -> Assets {
    Assets::selected(PathBuf::new(), Arc::new(move |name| Ok(Some(bytes(name)))))
}

fn encoded(w: u32, h: u32) -> Arc<[u8]> {
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, w, h);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&vec![120; (w * h * 4) as usize])
        .unwrap();
    writer.finish().unwrap();
    data.into()
}
