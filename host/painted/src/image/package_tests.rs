//! A package's pictures through the image sync: asked once a showing box,
//! drawn when answered, emptied when revoked or refused, asked again after
//! a commit (a refusal) or an announcement (a change).
use super::super::*;
use exact_kernel::Op;

fn kernel(sources: &[&str]) -> Kernel {
    let mut k = Kernel::with_monospace();
    let mut ops = Vec::new();
    for (i, s) in sources.iter().enumerate() {
        let id = i as u32 + 1;
        ops.push(Op::CreateView {
            id,
            node_type: NodeType::Image,
        });
        ops.push(Op::SetProp {
            id,
            prop: PropId::ImageSource,
            value: (*s).into(),
        });
        ops.push(Op::AttachRoot { id });
    }
    k.apply(0, 1, &ops).unwrap();
    k
}

fn door() -> Images {
    let mut images = Images::with_assets(Assets::selected(
        PathBuf::new(),
        Arc::new(|name| panic!("a package picture opened as a file: {name}")),
    ));
    images.set_package_schemes(vec!["photos".into()]);
    images
}

/// A commit that changes something (one that changes nothing keeps the epoch).
fn commit(k: &mut Kernel) {
    let (epoch, id) = (k.epoch(), 100 + k.epoch() as u32);
    let node_type = NodeType::View;
    k.apply(0, epoch + 1, &[Op::CreateView { id, node_type }])
        .unwrap();
    assert_eq!(k.epoch(), epoch + 1);
}

fn pixels(w: u32, h: u32) -> tiny_skia::Pixmap {
    tiny_skia::Pixmap::new(w, h).unwrap()
}

#[test]
fn each_box_is_asked_once_and_drawn_when_answered() {
    let k = kernel(&["photos:agent-1", "photos:agent-2"]);
    let mut images = door();
    let roots = k.roots();
    assert!(images.sync(&k, &roots).is_empty());
    let asks = images.package_asks();
    assert_eq!(
        asks.iter().map(|a| a.source.as_str()).collect::<Vec<_>>(),
        ["photos:agent-1", "photos:agent-2"]
    );
    assert_eq!(asks[0].fit, "fill", "CSS's unsaid object-fit");
    // Asked and waiting: no second ask, and nothing for the workers to wait on.
    images.sync(&k, &roots);
    assert!(images.package_asks().is_empty());
    assert!(!images.pending());
    let drawn = images.package_answer(asks[1].ticket, Ok(pixels(30, 20)));
    assert_eq!(drawn, [(roots[1], Some((30., 20.)))]);
    assert!(images.bitmaps.contains_key(&roots[1]));
    assert!(
        images.stats().resident_bytes >= 30 * 20 * 4,
        "charged to the budget"
    );
    // An answer to no ask in flight changes nothing.
    assert!(images
        .package_answer(asks[1].ticket, Ok(pixels(1, 1)))
        .is_empty());
}

#[test]
fn a_revoked_picture_empties_its_box_and_drops_the_reply_in_flight() {
    let k = kernel(&["photos:agent-2"]);
    let mut images = door();
    let roots = k.roots();
    images.sync(&k, &roots);
    let first = images.package_asks().remove(0);
    images.package_answer(first.ticket, Ok(pixels(8, 8)));
    assert_eq!(
        images.package_changed("photos:agent-2", true),
        [(roots[0], None)]
    );
    assert!(!images.bitmaps.contains_key(&roots[0]));
    images.sync(&k, &roots);
    assert!(images.package_asks().is_empty(), "not asked again");
    // A changed one is asked again, at the next sync.
    let k = kernel(&["photos:agent-3"]);
    let roots = k.roots();
    let mut images = door();
    images.sync(&k, &roots);
    let ask = images.package_asks().remove(0);
    assert!(images.package_changed("photos:agent-3", false).is_empty());
    assert!(
        images
            .package_answer(ask.ticket, Ok(pixels(4, 4)))
            .is_empty(),
        "the old ask's reply is dropped"
    );
    images.sync(&k, &roots);
    assert_eq!(images.package_asks().len(), 1);
}

#[test]
fn a_refusal_empties_the_box_and_is_asked_again_after_a_commit() {
    let mut k = kernel(&["photos:agent-1"]);
    let mut images = door();
    let roots = k.roots();
    images.sync(&k, &roots);
    let ask = images.package_asks().remove(0);
    assert_eq!(
        images.package_answer(
            ask.ticket,
            Err(PackageError::Refused("permission photos is prompt".into())),
        ),
        [(roots[0], None)]
    );
    images.sync(&k, &roots);
    assert!(
        images.package_asks().is_empty(),
        "the same epoch asks nothing"
    );
    commit(&mut k);
    images.sync(&k, &roots);
    assert_eq!(
        images.package_asks().len(),
        1,
        "a commit later, admission is asked again"
    );
}

#[test]
fn an_implementation_failure_is_not_asked_again_until_the_source_changes() {
    let mut k = kernel(&["photos:agent-1"]);
    let mut images = door();
    let roots = k.roots();
    images.sync(&k, &roots);
    let ask = images.package_asks().remove(0);
    images.package_answer(
        ask.ticket,
        Err(PackageError::Failed("NotFoundError".into())),
    );
    commit(&mut k);
    images.sync(&k, &roots);
    assert!(images.package_asks().is_empty());
    let epoch = k.epoch();
    k.apply(
        0,
        epoch + 1,
        &[Op::SetProp {
            id: 1,
            prop: PropId::ImageSource,
            value: "photos:agent-4".into(),
        }],
    )
    .unwrap();
    images.sync(&k, &roots);
    assert_eq!(images.package_asks()[0].source, "photos:agent-4");
}

/// A larger picture the budget could not take leaves the box at the size it
/// shows, so the next sync asks for the larger one again.
#[test]
fn a_growth_the_budget_refused_is_asked_again() {
    let k = kernel(&["photos:agent-1"]);
    let mut images = door();
    let (id, source, fit) = (
        k.roots()[0],
        "photos:agent-1",
        exact_kernel::ObjectFit::Fill,
    );
    images
        .package
        .want(id, source, (10., 10.), 1., fit, true, SESSION_BYTES);
    let first = images.package_asks().remove(0);
    images.package_answer(first.ticket, Ok(pixels(10, 10)));
    images
        .package
        .want(id, source, (40., 40.), 1., fit, true, SESSION_BYTES);
    let grown = images.package_asks().remove(0);
    assert_eq!((grown.width, grown.height), (40, 40));
    images.backend.session.pause();
    assert!(images
        .package_answer(grown.ticket, Ok(pixels(40, 40)))
        .is_empty());
    images.backend.session.resume();
    images
        .package
        .want(id, source, (40., 40.), 1., fit, true, SESSION_BYTES);
    let again = images.package_asks();
    assert_eq!(
        again
            .iter()
            .map(|a| (a.width, a.height))
            .collect::<Vec<_>>(),
        [(40, 40)],
        "asked again at the size the budget refused"
    );
}

#[test]
fn oversized_package_bitmap_emits_error_journals_and_does_not_retry() {
    let k = kernel(&["photos:huge"]);
    let mut images = door();
    images.enable_journal();
    images.backend.session.set_budget(SESSION_BYTES);
    let budget = images.backend.session.budget();
    // 3000×3000 RGBA is 36,000,000 bytes, exceeding SESSION_BYTES (33,554,432) so
    // reserve_allocation returns Refusal::TooLarge.
    let roots = k.roots();
    images.sync(&k, &roots);
    let ask = images.package_asks().remove(0);
    let report = images.package_answer(ask.ticket, Ok(pixels(3000, 3000)));
    assert_eq!(report, [(roots[0], None)]);
    assert!(!images.bitmaps.contains_key(&roots[0]));

    let expected = format!("too large for the image budget: needs 36000000 bytes, budget {budget}");
    let events = std::mem::take(&mut images.load_events);
    assert_eq!(events.len(), 1);
    let err = events[0]
        .error
        .as_deref()
        .expect("TooLarge emits an error= event");
    assert!(err.contains(&expected), "unexpected error: {err}");
    let lines = images.take_journal();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0], format!("image photos:huge: {expected}"));

    // Subsequent syncs do not retry the permanently oversized assignment.
    images.sync(&k, &roots);
    assert!(images.package_asks().is_empty());
    assert!(images.load_events.is_empty());
    assert!(images.take_journal().is_empty());
}

#[test]
fn zoomed_package_picture_asks_at_resting_zoom_caps_ask_and_keeps_natural_size_apart() {
    let mut k = Kernel::with_monospace();
    let mut style = exact_kernel::StyleProps::default();
    style.mask.set(exact_kernel::StyleId::Width);
    style.mask.set(exact_kernel::StyleId::Height);
    style.width = exact_kernel::Dimension::Points(200.);
    style.height = exact_kernel::Dimension::Points(150.);
    k.apply(
        0,
        1,
        &[
            Op::CreateView {
                id: 1,
                node_type: NodeType::Image,
            },
            Op::SetProp {
                id: 1,
                prop: PropId::ImageSource,
                value: "photos:agent-1".into(),
            },
            Op::SetStyle {
                id: 1,
                patch: Box::new(style),
            },
            Op::AttachRoot { id: 1 },
        ],
    )
    .unwrap();
    k.compute_layout(1, exact_kernel::Offer::definite(400., 400.))
        .unwrap();

    let mut images = door();
    let place = |zoom: f32| order::Placement {
        visible: true,
        on_screen: true,
        rank: 1,
        zoom,
        shown: order::Shown::None,
    };

    // At 1× zoom, ask at layout box pixels (200×150) and record explicit natural size 4000×3000.
    images.sync_placed(&k, &[1], 1., &|_, _| place(1.));
    let ask1 = images.package_asks().remove(0);
    assert_eq!((ask1.width, ask1.height), (200, 150));
    let report1 = images.package_answer_sized(
        ask1.ticket,
        Ok(PackagePicture {
            pixels: pixels(200, 150),
            natural: Some((4000, 3000)),
        }),
    );
    assert_eq!(report1, [(1, Some((4000., 3000.)))]);
    assert_eq!(images.bitmaps[&1].natural(), (4000, 3000));
    assert_eq!(
        (images.bitmaps[&1].width(), images.bitmaps[&1].height()),
        (200, 150)
    );

    // At 4× resting zoom, ask at 4× box pixels (800×600) while keeping natural size 4000×3000.
    images.sync_placed(&k, &[1], 1., &|_, _| place(4.));
    let ask4 = images.package_asks().remove(0);
    assert_eq!((ask4.width, ask4.height), (800, 600));
    let report4 = images.package_answer_sized(
        ask4.ticket,
        Ok(PackagePicture {
            pixels: pixels(800, 600),
            natural: Some((4000, 3000)),
        }),
    );
    assert_eq!(report4, [(1, Some((4000., 3000.)))]);
    assert_eq!(images.bitmaps[&1].natural(), (4000, 3000));
    assert_eq!(
        (images.bitmaps[&1].width(), images.bitmaps[&1].height()),
        (800, 600)
    );

    // At 20× resting zoom (4000×3000 desired), cap the ask to MAX_ORDINARY_SIDE (2048) preserving aspect ratio.
    images.sync_placed(&k, &[1], 1., &|_, _| place(20.));
    let capped = images.package_asks().remove(0);
    assert_eq!((capped.width, capped.height), (2048, 1536));

    // Even when an extension omits explicit natural size, zooming from 1× to 4× keeps the 1× natural size.
    let mut images2 = door();
    images2.sync_placed(&k, &[1], 1., &|_, _| place(1.));
    let a1 = images2.package_asks().remove(0);
    assert_eq!(
        images2.package_answer(a1.ticket, Ok(pixels(200, 150))),
        [(1, Some((200., 150.)))]
    );
    images2.sync_placed(&k, &[1], 1., &|_, _| place(4.));
    let a4 = images2.package_asks().remove(0);
    assert_eq!((a4.width, a4.height), (800, 600));
    assert_eq!(
        images2.package_answer(a4.ticket, Ok(pixels(800, 600))),
        [(1, Some((200., 150.)))],
        "zoomed answer without explicit natural size must not inflate layout's intrinsic size"
    );
    assert_eq!(images2.bitmaps[&1].natural(), (200, 150));
    assert_eq!(
        (images2.bitmaps[&1].width(), images2.bitmaps[&1].height()),
        (800, 600)
    );
}
