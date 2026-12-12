//! LLP 1145 D6 on the painted host: the read-only geometry walk that finds the
//! pictures a frame shows, and (on Windows) a streamed JPEG decode a smaller
//! picture shares.
use super::*;
use crate::presenter::PainterChoice;
use crate::Presenter;
use exact_kernel::PropId;

fn encoded_png(w: u32, h: u32) -> Arc<[u8]> {
    let mut pix = tiny_skia::Pixmap::new(w, h).unwrap();
    pix.fill(tiny_skia::Color::from_rgba8(24, 152, 188, 255));
    pix.encode_png().unwrap().into()
}

fn data_png(w: u32, h: u32) -> String {
    use base64::Engine;
    let bytes = encoded_png(w, h);
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    )
}

#[cfg(windows)]
fn assets_from(f: impl Fn(&str) -> Arc<[u8]> + Send + Sync + 'static) -> Assets {
    Assets::selected(PathBuf::new(), Arc::new(move |name| Ok(Some(f(name)))))
}

fn find_id(p: &Presenter<()>, test_id: &str) -> ViewId {
    let k = p.host().kernel();
    let roots = p.host().roots();
    k.preorder_where(&roots, |_, props| {
        props.str(PropId::TestId) == Some(test_id)
    })
    .into_iter()
    .next()
    .unwrap_or_else(|| panic!("missing testId {test_id}"))
}

#[test]
fn read_only_walk_respects_display_none_clip_and_transform_without_mutating_painter() {
    let thumb = data_png(24, 24);
    let source = format!(
        r#"component App
  view
    column width=200 height=200
      image "{thumb}" width=24 height=24 testId="vis"
      box display="none" width=24 height=24
        image "{thumb}" width=24 height=24 testId="none"
      box width=40 height=40 overflow="hidden"
        box width=40 height=200
          image "{thumb}" width=24 height=24 margin-top=100 testId="clipped"
      box transform="translateX(500px)" width=24 height=24
        image "{thumb}" width=24 height=24 testId="offscreen_tx"
"#
    );
    let (p, err) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(&source),
        (),
        (200., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(err.is_none(), "{err:?}");

    let rank_passes_before = p.brush.rank_passes;
    let roots = p.host().roots();
    let scroll = BTreeMap::new();
    let host = p.host();
    let hidden = |id: ViewId| host.route_visibility(id).0;
    let presented = |id: ViewId| host.presented(id);
    let clips = |id: ViewId| host.presented_clip(id);
    let scene = crate::paint::reveal_walk::RevealScene {
        kernel: host.kernel(),
        hidden: &hidden,
        roots: &roots,
        presented: &presented,
        clips: &clips,
        scroll: &scroll,
        page: (0.0, 0.0),
        viewport: (200.0, 200.0),
    };
    let walked = crate::paint::reveal_walk::walk(&p.brush, &scene);
    assert_eq!(
        p.brush.rank_passes, rank_passes_before,
        "read-only walk mutates no painter state"
    );

    let vis = find_id(&p, "vis");
    let none = find_id(&p, "none");
    let clipped = find_id(&p, "clipped");
    let offscreen_tx = find_id(&p, "offscreen_tx");

    let by_id: BTreeMap<ViewId, _> = walked.pictures.iter().map(|pic| (pic.id, *pic)).collect();
    assert!(by_id.get(&vis).is_some_and(|pic| pic.on_screen));
    assert!(!by_id.contains_key(&none), "display:none skipped by walk");
    assert!(
        by_id.get(&clipped).is_some_and(|pic| !pic.on_screen),
        "overflow-clipped image is off screen"
    );
    assert!(
        by_id.get(&offscreen_tx).is_some_and(|pic| !pic.on_screen),
        "translated off-viewport image is off screen"
    );
}

#[cfg(windows)]
fn deliver_gate(g: &Gate) -> bool {
    g.next_decode().is_some_and(|p| {
        let (px, n, output) = (p.key().pixels, p.metadata().natural, p.cost().output_bytes);
        let pix = tiny_skia::Pixmap::new(px.width, px.height).unwrap();
        let bmp = Arc::new(Bitmap::new(pix, (n.width, n.height), p.allocation_charge()));
        p.complete(bmp, exact_raster::ResidentBytes { output, copy: 0 })
            .unwrap()
    })
}

#[cfg(windows)]
#[test]
fn windows_a_smaller_plan_shares_a_resident_streamed_baseline_jpeg() {
    use crate::image::workers::Workers;
    use exact_kernel::{Op, StyleId, StyleProps};
    use exact_raster::variant;
    use png_decode::DecodePlan;
    use std::io::Cursor;

    // A 3-component 1536x512 baseline JPEG, which WIC reduces 2x in its DCT
    // to decode at 384x128 (768x256 >= 2 * 384x128).
    let mut j = b"\xff\xd8\xff\xc0\0\x11\x08\x02\x00\x06\x00\x03\x01\x22\0\x02\x11\x01\x03\x11\x01\xff\xda\0\x0c\x03\x01\0\x02\x11\x03\x11\0\x3f\0".to_vec();
    j.resize(64 << 10, 0);
    let jpeg: Arc<[u8]> = j.into();
    let header = png_decode::inspect(&mut Cursor::new(&jpeg), jpeg.len() as u64).unwrap();
    let preferred = DecodePlan::new(header, (384, 128)).unwrap();
    let streamed = preferred.streamed().unwrap();
    assert_eq!(preferred.storage(), variant::SRGB8);
    assert_eq!(streamed.storage(), variant::WIC_STREAMED_SRGB8);
    assert!(streamed.peak_bytes() < preferred.peak_bytes());

    let mut k = Kernel::with_monospace();
    let mut style = StyleProps::default().with_rows(|rows| {
        rows.width = exact_kernel::Dimension::Points(320.);
        rows.height = exact_kernel::Dimension::Points(106.);
    });
    style.mask.set(StyleId::Width);
    style.mask.set(StyleId::Height);
    // View 2 warms 384x128 as WIC_STREAMED_SRGB8.
    let ops = [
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
            value: "photo.jpg".into(),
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
    ];
    k.apply(0, 1, &ops).unwrap();
    k.compute_layout(1, exact_kernel::Offer::definite(400., 400.))
        .unwrap();

    let gate = Gate::new();
    let workers = Workers::isolated(gate.clone());
    let mut images = Images::make(
        assets_from(move |_| jpeg.clone()),
        Backend::for_workers_local(&workers),
    );
    // Hold enough budget so view 2 parks under DCT and falls back to WIC_STREAMED_SRGB8.
    let pin_bytes = images.backend.session.budget() - streamed.peak_bytes();
    let pin = images
        .backend
        .session
        .reserve_allocation(pin_bytes)
        .unwrap()
        .commit(pin_bytes)
        .unwrap();
    images.sync_visible(&k, &[2], 1.0, |_| true);
    while images.backend.prepare() {}
    images.poll();
    assert!(gate.next_decode().is_none());
    images.poll();
    assert!(deliver_gate(&gate));
    images.poll();
    assert_eq!(
        (images.bitmaps[&2].width(), images.bitmaps[&2].height()),
        (384, 128)
    );
    assert_eq!(
        images.views[&2].requested_demand.unwrap().key.variant,
        variant::WIC_STREAMED_SRGB8
    );
    // Released, the pin leaves the full session budget, under which a smaller
    // 256x86 plans SRGB8 and shares the resident 384x128 within 2.5x its area.
    drop(pin);

    let smaller = DecodePlan::new(header, (256, 86)).unwrap();
    assert_eq!(smaller.storage(), variant::SRGB8);
    let source_id = images.views[&2].source_id.as_ref().unwrap().id;
    let (adopted, covered) = sizing::share_covering(
        &images.backend.session,
        source_id,
        images.generation,
        header,
        smaller,
        images.backend.session.budget(),
    );
    assert!(covered);
    assert_eq!(adopted.storage(), variant::WIC_STREAMED_SRGB8);
    assert_eq!((adopted.pixels.width, adopted.pixels.height), (384, 128));
}
