//! A picture laid out larger than its ordinary decode, of which a part
//! shows, is drawn from a sharper decode of that part (#3221).
use super::super::{order, workers, Assets, Backend};
use super::*;
use crate::paint::reveal_walk::{RevealWalk, VisiblePicture};
use exact_kernel::{AxisOffer::Definite, Dimension, NodeType, Offer, Op, Overflow, PropId};
use exact_kernel::{StyleId as Sid, StyleProps};
use exact_raster::{DecodePermit, Gate, PixelSize, ResidentBytes, PENDING_JOBS, SESSION_BYTES};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

const STAGE: (f32, f32) = (1280., 800.);
/// The issue's window.
const WIDE: (f32, f32) = (3424., 1401.);
/// The box the pictures are laid out in.
const ROOT: ViewId = 5000;

fn px(width: u32, height: u32) -> PixelSize {
    PixelSize { width, height }
}
fn png(w: u32, h: u32) -> Arc<[u8]> {
    let (mut data, row) = (Vec::new(), vec![120u8; w as usize * 3]);
    let mut enc = png::Encoder::new(&mut data, w, h);
    enc.set_color(png::ColorType::Rgb);
    let mut wr = enc.write_header().unwrap();
    let mut s = wr.stream_writer().unwrap();
    (0..h).for_each(|_| std::io::Write::write_all(&mut s, &row).unwrap());
    s.finish().unwrap();
    wr.finish().unwrap();
    data.into()
}
fn png_4000() -> Arc<[u8]> {
    static B: OnceLock<Arc<[u8]>> = OnceLock::new();
    B.get_or_init(|| png(4000, 3000)).clone()
}
/// A PNG header of `w`×`h` and no pixels: what the isolated workers read
/// before the test decodes for them.
fn stub_png(w: u32, h: u32) -> Arc<[u8]> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut crc = !0u32;
    for &byte in &b[12..29] {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    b.extend_from_slice(&(!crc).to_be_bytes());
    b.extend_from_slice(b"\0\0\0\0IDAT\0\0\0\0");
    b.into()
}
fn assets(named: Vec<(&'static str, Arc<[u8]>)>, other: Arc<[u8]>) -> Assets {
    Assets::selected(
        PathBuf::new(),
        Arc::new(move |n| {
            let hit = named.iter().find(|&&(k, _)| k == n).map(|(_, v)| v.clone());
            Ok(Some(hit.unwrap_or_else(|| other.clone())))
        }),
    )
}
fn apply(k: &mut Kernel, ops: &[Op]) {
    k.apply(0, k.epoch() + 1, ops).unwrap();
}
/// Pictures `(id, source, size)` laid out in a block box.
fn tree(pictures: &[(ViewId, &str, (f32, f32))]) -> Kernel {
    let mut k = Kernel::with_monospace();
    let (node_type, prop) = (NodeType::View, PropId::ImageSource);
    let mut ops = vec![Op::CreateView {
        id: ROOT,
        node_type,
    }];
    for &(id, src, size) in pictures {
        let (node_type, value) = (NodeType::Image, src.into());
        ops.extend([
            Op::CreateView { id, node_type },
            Op::SetProp { id, prop, value },
        ]);
        ops.push(Op::SetStyle {
            id,
            patch: sized(size),
        });
    }
    let children = pictures.iter().map(|p| p.0).collect();
    ops.extend([
        Op::SetChildren { id: ROOT, children },
        Op::AttachRoot { id: ROOT },
    ]);
    apply(&mut k, &ops);
    lay_out(&mut k);
    k
}
fn sized((w, h): (f32, f32)) -> Box<StyleProps> {
    let mut s = StyleProps::default().with_rows(|r| {
        (r.width, r.height) = (Dimension::Points(w), Dimension::Points(h));
    });
    s.mask.set(Sid::Width);
    s.mask.set(Sid::Height);
    Box::new(s)
}
fn lay_out(k: &mut Kernel) {
    let (width, height) = (Definite(STAGE.0), Definite(STAGE.1));
    k.compute_layout(ROOT, Offer { width, height }).unwrap();
}
fn resize(k: &mut Kernel, id: ViewId, size: (f32, f32)) {
    apply(
        k,
        &[Op::SetStyle {
            id,
            patch: sized(size),
        }],
    );
    lay_out(k);
}
fn size(k: &Kernel, id: ViewId) -> (f32, f32) {
    let f = k.node(id).unwrap().frame;
    (f.width, f.height)
}
/// Each picture placed at the stage's corner, as the presenter places it.
fn place(i: &mut Images, k: &Kernel, ids: &[ViewId], stage: (f32, f32)) {
    place_at(i, k, ids, stage, (0., 0.));
}
/// Each picture placed at `at` on the stage.
fn place_at(i: &mut Images, k: &Kernel, ids: &[ViewId], stage: (f32, f32), at: (f32, f32)) {
    i.sync_placed(k, ids, 1., &|id, _| {
        let (w, h) = size(k, id);
        order::Placement {
            shown: order::shown_part((at.0, at.1, w, h), None, stage, (w, h), 1.)
                .map_or(order::Shown::None, order::Shown::Box),
            ..order::Placement::from_visibility(true, true)
        }
    });
}
/// A frame's walk: each picture at its laid-out size, at `at`.
fn walk(k: &Kernel, ids: &[ViewId], at: (f32, f32), on_pixel_grid: bool) -> RevealWalk {
    let pictures = (ids.iter())
        .map(|&id| VisiblePicture {
            id,
            rect: (at.0, at.1, size(k, id).0, size(k, id).1),
            clip: None,
            on_screen: true,
            rank: 1,
            zoom: 1.,
            on_pixel_grid,
        })
        .collect();
    RevealWalk { pictures }
}
/// A frame: each part drawn where it holds what shows, then submitted.
fn paint(i: &mut Images, k: &Kernel, ids: &[ViewId], stage: (f32, f32)) {
    i.show_parts(k, &walk(k, ids, (0., 0.), true), stage, |_| false);
    i.frame_submitted();
}
/// Placed, polled and painted as the presenter does until the pictures and
/// parts land: what of a picture shows is found once its header is read,
/// and a part is asked for once a frame returns the bytes of one let go.
fn settle(i: &mut Images, k: &Kernel, ids: &[ViewId], stage: (f32, f32)) {
    for _ in 0..4 {
        place(i, k, ids, stage);
        i.wait_until(Duration::from_secs(30), |i| !i.pending());
        i.poll();
        paint(i, k, ids, stage);
    }
}
/// Whether picture `id`'s drawn pixels hold all of it that shows on `stage`.
fn sharp_where_it_shows(i: &Images, k: &Kernel, id: ViewId, stage: (f32, f32)) -> bool {
    let (w, h) = size(k, id);
    let p = i.bitmaps[&id].placed((0., 0., w, h));
    p.0 <= 0. && p.1 <= 0. && p.0 + p.2 >= stage.0.min(w) && p.1 + p.3 >= stage.1.min(h)
}
fn iso(a: Assets) -> (Gate, workers::Workers, Images) {
    let g = Gate::new();
    let w = workers::Workers::isolated(g.clone());
    let i = Images::make(a, Backend::for_workers_local(&w));
    (g, w, i)
}
/// The next decode the gate admits, done by the test: blank pixels.
fn deliver(g: &Gate, i: &Images) -> bool {
    g.next_decode().is_some_and(|p| complete(p, i))
}
/// A decode admitted, done by the test: blank pixels.
fn complete(p: DecodePermit, i: &Images) -> bool {
    let (s, n, output) = (p.key().pixels, p.metadata().natural, p.cost().output_bytes);
    let pixels = tiny_skia::Pixmap::new(s.width, s.height).unwrap().into();
    let src = (i.views.values().filter_map(|v| v.source_id.as_ref()))
        .find(|s| s.id == p.key().source)
        .cloned()
        .unwrap();
    let (crop, charge) = (p.key().crop, p.allocation_charge());
    let bm = Bitmap::from_source(pixels, (n.width, n.height), crop, charge, src);
    p.complete(Arc::new(bm), ResidentBytes { output, copy: 0 })
        .unwrap()
}
/// The pictures `ids` of `k` decoded, picture 1 drawn from its part on `stage`.
fn drawn_from_part(g: &Gate, i: &mut Images, k: &Kernel, ids: &[ViewId], stage: (f32, f32)) {
    place(i, k, ids, stage);
    while i.backend.prepare() {}
    // Each round decodes one ordinary picture or the part, and paints.
    for _ in 0..6 {
        place(i, k, ids, stage);
        deliver(g, i);
        paint(i, k, ids, stage);
    }
    place(i, k, ids, stage);
    paint(i, k, ids, stage);
    assert!(!i.bitmaps[&1].crop().whole() && i.shows_part());
}

#[test]
fn the_issues_photo_is_drawn_sharp_where_it_shows() {
    let mut i = Images::with_assets(assets(vec![], png_4000()));
    let mut k = tree(&[(1, "photo.png", (1600., 1200.))]);
    settle(&mut i, &k, &[1], STAGE);
    let bm = &i.bitmaps[&1];
    assert!(bm.crop().whole() && bm.width() == 1664 && !i.has_parts());
    let ordinary = i.views[&1].lease.as_ref().unwrap().key();
    // 4×, then 2×, where what shows has left the part cut for 4×.
    for ((w, h), full) in [
        ((6400., 4800.), px(4000, 3000)),
        ((3200., 2400.), px(3200, 2400)),
    ] {
        resize(&mut k, 1, (w, h));
        settle(&mut i, &k, &[1], STAGE);
        assert!(i.bitmaps[&1].crop().full == full && sharp_where_it_shows(&i, &k, 1, STAGE));
        // Its ordinary decode stays as it was, within its resize band.
        assert_eq!(i.views[&1].lease.as_ref().unwrap().key(), ordinary);
    }
    // A part sends no `load` or `error`.
    assert!(i.load_events.len() == 1 && i.load_events[0].error.is_none());
    resize(&mut k, 1, (1000., 750.));
    settle(&mut i, &k, &[1], STAGE);
    assert!(i.bitmaps[&1].crop().whole() && !i.has_parts());
}

#[test]
fn the_issues_jpeg_on_its_window_is_cut_within_the_bytes_no_picture_holds() {
    let mut pic = tiny_skia::Pixmap::new(4000, 3000).unwrap();
    pic.fill(tiny_skia::Color::from_rgba8(180, 90, 40, 255));
    let enc = exact_runner::canvas_capture::Encoding::new("image/jpeg", Some(0.9));
    let jpeg = Arc::<[u8]>::from(crate::canvas2d::capture::encode(&pic, &enc).unwrap().0);
    let header = png_decode::inspect(&mut std::io::Cursor::new(&jpeg), jpeg.len() as u64).unwrap();
    let mut i = Images::with_assets(assets(vec![], jpeg));
    i.fit(WIDE, 1.);
    // Zoomed 4× from fitted to the window, then 2×.
    let mut k = tree(&[(1, "photo.jpg", (6400., 4800.))]);
    settle(&mut i, &k, &[1], WIDE);
    assert_eq!(i.bitmaps[&1].crop().full, px(4000, 3000));
    resize(&mut k, 1, (3736., 2802.));
    settle(&mut i, &k, &[1], WIDE);
    let key = i.views[&1].sharp.held.as_ref().expect("a part").key();
    assert!(cut(&key) > 3000 && sharp_where_it_shows(&i, &k, 1, WIDE));
    // Above the session's least budget: what the window's budget allows.
    let peak = DecodePlan::of_key(header, &key).unwrap().peak_bytes();
    assert!(peak <= i.backend.session.budget());
    #[cfg(target_os = "linux")]
    assert!(peak > SESSION_BYTES, "{peak}");
    // A painter whose texture side is 2,048 px gets no larger part.
    i.set_max_part_side(2048);
    resize(&mut k, 1, (6400., 4800.));
    settle(&mut i, &k, &[1], WIDE);
    let bm = &i.bitmaps[&1];
    assert!(!bm.crop().whole() && bm.width() <= 2048 && bm.height() <= 2048);
    assert!(sharp_where_it_shows(&i, &k, 1, WIDE));
}

#[test]
fn a_part_is_planned_within_the_painters_side_and_the_bytes_it_may_have() {
    let b = stub_png(4000, 3000);
    let h = png_decode::inspect(&mut std::io::Cursor::new(&b), b.len() as u64).unwrap();
    // The stage's corner of the photo laid out at 6400×4800.
    let corner = |side| ([[0., 0.2], [0., 1. / 6.]], side);
    let plan = |max_side, bytes| fitted(h, corner(4000), 2048, max_side, bytes);
    // A quarter of what shows each side, at the picture's own pixels.
    let wide = plan(16384, SESSION_BYTES).unwrap();
    assert!(wide.full() == px(4000, 3000) && wide.pixels == px(1002, 627));
    // A narrower margin, or a smaller cut, within the side or the bytes.
    let side = plan(900, SESSION_BYTES).unwrap();
    assert!(long(side.pixels) <= 900 && long(side.full()) > 2048);
    let bytes = wide.peak_bytes() - 1;
    let tight = plan(16384, bytes).unwrap();
    assert!(tight.peak_bytes() <= bytes && long(tight.full()) > 2048);
    // Below the least part's bytes, or within the ordinary decode's band: none.
    assert!(plan(16384, 1 << 20).is_none());
    assert!(fitted(h, corner(2400), 2048, 16384, SESSION_BYTES).is_none());
}

#[test]
fn a_picture_nearly_all_of_which_shows_is_drawn_whole_and_sharper() {
    let mut i = Images::with_assets(assets(vec![], png(3072, 1024)));
    let k = tree(&[(1, "wide.png", (3072., 1024.))]);
    settle(&mut i, &k, &[1], (3071., 1024.));
    let bm = &i.bitmaps[&1];
    assert!(bm.crop().whole() && (bm.width(), bm.height()) == (3072, 1024) && i.shows_part());
}

#[test]
fn a_frame_draws_the_part_only_where_it_holds_what_shows() {
    let (named, other) = (vec![("next.png", stub_png(400, 300))], stub_png(4000, 3000));
    let (g, _w, mut i) = iso(assets(named, other));
    let mut k = tree(&[(1, "photo.png", (6400., 4800.))]);
    drawn_from_part(&g, &mut i, &k, &[1], STAGE);
    // Nothing above it moves without a paint while the part is drawn.
    assert_eq!(i.part_ancestors(&k), [1, ROOT]);
    let mut frame = |at, on_pixel_grid, off_box| {
        i.show_parts(&k, &walk(&k, &[1], at, on_pixel_grid), STAGE, |_| off_box);
        !i.bitmaps[&1].crop().whole() && i.shows_part()
    };
    // Flipped or turned, under a filter or a zoom, or panned past the part:
    // the ordinary decode, in the same frame.
    assert!(!frame((0., 0.), false, false));
    assert!(frame((0., 0.), true, false));
    assert!(!frame((0., 0.), true, true));
    assert!(!frame((-3200., -2400.), true, false));
    assert!(frame((-100., -100.), true, false));
    i.show_parts(&k, &RevealWalk::default(), STAGE, |_| false);
    assert!(i.bitmaps[&1].crop().whole() && i.part_ancestors(&k).is_empty());
    paint(&mut i, &k, &[1], STAGE);
    // A new source draws the old picture whole until its own lands.
    apply(
        &mut k,
        &[Op::SetProp {
            id: 1,
            prop: PropId::ImageSource,
            value: "next.png".into(),
        }],
    );
    place(&mut i, &k, &[1], STAGE);
    assert!(i.backend.prepare());
    i.poll();
    let bm = &i.bitmaps[&1];
    assert!(bm.crop().whole() && bm.natural() == (4000, 3000) && !i.has_parts());
    assert!(deliver(&g, &i));
    i.poll();
    assert_eq!(i.bitmaps[&1].natural(), (400, 300));
}

#[test]
fn a_part_lets_go_before_a_picture_waits_shrinks_or_is_released() {
    let named = vec![
        ("photo.png", stub_png(4000, 3000)),
        ("next.png", stub_png(2048, 2048)),
    ];
    let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
    let k = tree(&[
        (1, "photo.png", (6400., 4800.)),
        (2, "next.png", (2048., 2048.)),
    ]);
    // Picture 2 needs more than the part leaves, and less than it holds.
    drawn_from_part(&g, &mut i, &k, &[1], WIDE);
    place(&mut i, &k, &[1, 2], WIDE);
    assert!(i.backend.prepare());
    i.poll();
    let asked = i.views[&2].requested_demand.unwrap();
    let unheld = i.backend.session.unheld_bytes();
    assert!(asked.cost.peak().unwrap() > unheld && g.next_decode().is_none());
    // The last frame drew the part: its bytes return when the next is submitted.
    let painted = i.bitmaps[&1].clone();
    i.poll();
    assert!(!i.has_parts() && i.bitmaps[&1].crop().whole());
    assert!(g.next_decode().is_none());
    i.poll();
    assert_eq!(i.views[&2].requested_demand.unwrap().key, asked.key);
    drop(painted);
    i.frame_submitted();
    assert!(deliver(&g, &i));
    i.poll();
    let views = &i.views;
    assert!(views[&1].lease.is_some() && views[&2].requested_demand.unwrap().key == asked.key);
    assert_eq!(i.bitmaps[&2].width(), 2048);
    assert!(i.stats().pinned_bytes <= SESSION_BYTES);
}

#[test]
fn a_part_leaves_its_subscription_to_a_picture_and_a_canvas_read() {
    let sub = SUBSCRIPTIONS as ViewId;
    let named = vec![("photo.png", stub_png(4000, 3000))];
    let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
    // Pictures 2 to 1,024 show one small picture: each a subscription.
    let mut pictures = vec![(1, "photo.png", (6400., 4800.))];
    pictures.extend((2..=sub).map(|id| (id, "t.png", (8., 8.))));
    let k = tree(&pictures);
    let ids: Vec<_> = pictures.iter().map(|p| p.0).collect();
    let (all, but_last) = (&ids[..], &ids[..ids.len() - 1]);
    drawn_from_part(&g, &mut i, &k, but_last, STAGE);
    assert!(i.has_parts() && i.stats().subscribers + 1 == SUBSCRIPTIONS);
    i.ask_canvas("canvas.png".into());
    i.start_canvas_reads();
    while i.backend.prepare() {}
    i.start_canvas_reads();
    assert!(i.canvas_reads["canvas.png"].request.is_some() && !i.has_parts());
    assert!(i.bitmaps[&1].crop().whole());
    i.cancel_canvas("canvas.png");
    drawn_from_part(&g, &mut i, &k, but_last, STAGE);
    place(&mut i, &k, all, STAGE);
    i.poll();
    let refused = i
        .views
        .values()
        .filter(|v| v.refusal.is_some() || v.errored);
    assert!(refused.count() == 0 && !i.has_parts() && i.views[&sub].request.is_some());
    assert!(i.bitmaps[&1].crop().whole());
}

#[test]
fn a_part_that_cannot_be_decoded_ends_parts_for_its_source_without_an_error() {
    let (g, _w, mut i) = iso(assets(vec![], stub_png(4000, 3000)));
    let k = tree(&[(1, "photo.png", (6400., 4800.))]);
    place(&mut i, &k, &[1], STAGE);
    assert!(i.backend.prepare());
    place(&mut i, &k, &[1], STAGE);
    assert!(deliver(&g, &i));
    i.poll();
    let part = g.next_decode().expect("a part");
    let (key, source) = (part.key(), i.views[&1].source_id.clone().unwrap());
    assert!(!key.crop.whole() && !i.backend.keep_failed_source(key, || false, &source));
    // A source that decoded keeps its download for a part that fails, and
    // not for an ordinary picture that fails.
    source
        .decoded
        .store(true, std::sync::atomic::Ordering::Release);
    assert!(i.backend.keep_failed_source(key, || false, &source));
    let ordinary = i.views[&1].lease.as_ref().unwrap().key();
    assert!(!i.backend.keep_failed_source(ordinary, || false, &source));
    part.fail();
    for _ in 0..2 {
        i.poll();
        paint(&mut i, &k, &[1], STAGE);
    }
    assert!(!i.has_parts() && g.next_decode().is_none() && i.bitmaps[&1].crop().whole());
    let v = &i.views[&1];
    assert!(!v.errored && i.load_events.len() == 1 && i.load_events[0].error.is_none());
}

#[test]
fn a_picture_a_little_larger_than_its_ordinary_decode_is_cut_at_its_own_pixels() {
    // 2,400 px is within the ordinary decode's band of its 2,048, and all
    // the picture has.
    let mut i = Images::with_assets(assets(vec![], png(2400, 1800)));
    let k = tree(&[(1, "photo.png", (4800., 3600.))]);
    settle(&mut i, &k, &[1], STAGE);
    let bm = &i.bitmaps[&1];
    assert!(!bm.crop().whole() && bm.crop().full == px(2400, 1800));
    assert!(sharp_where_it_shows(&i, &k, 1, STAGE));
}

#[test]
fn a_part_of_the_source_shown_before_goes_with_it() {
    let named = vec![("photo.png", stub_png(4000, 3000))];
    let (g, _w, mut i) = iso(assets(named, stub_png(4000, 3000)));
    // Picture 2 holds the next photo's ordinary decode, at the size picture
    // 1's is.
    let next = |k: &mut Kernel, src: &str| {
        let (id, prop, value) = (1, PropId::ImageSource, src.into());
        apply(k, &[Op::SetProp { id, prop, value }]);
    };
    let mut k = tree(&[
        (1, "photo.png", (6400., 4800.)),
        (2, "next.png", (2048., 1536.)),
    ]);
    drawn_from_part(&g, &mut i, &k, &[1, 2], STAGE);
    // Picture 1 shows it: its ordinary decode is taken at once, the old
    // drawn part goes, and once the next frame returns its bytes one of
    // the next photo is asked for.
    next(&mut k, "next.png");
    place(&mut i, &k, &[1, 2], STAGE);
    let v = &i.views[&1];
    let source = v.source_id.as_ref().unwrap().id;
    assert!(v.lease.as_ref().is_some_and(|l| l.key().source == source));
    assert!(v.sharp.held.is_none() && v.sharp.asked.is_none() && i.reveal.parts_returning);
    paint(&mut i, &k, &[1, 2], STAGE);
    i.poll();
    let v = &i.views[&1];
    assert!(v.sharp.held.is_none() && v.sharp.asked.is_some_and(|a| a.key.source == source));
    // Shown again while that part decodes, the first photo gets its own
    // part: the next one's failing refuses it nothing.
    let decoding = g.next_decode().expect("the next photo's part");
    next(&mut k, "photo.png");
    place(&mut i, &k, &[1, 2], STAGE);
    while i.backend.prepare() {}
    decoding.fail();
    for _ in 0..4 {
        i.poll();
        deliver(&g, &i);
        paint(&mut i, &k, &[1, 2], STAGE);
    }
    let photo = i.views[&1].source_id.as_ref().unwrap().id;
    assert!(i.shows_part() && i.bitmaps[&1].crop().full == px(4000, 3000));
    assert_eq!(i.views[&1].sharp.held.as_ref().unwrap().key().source, photo);
}

#[test]
fn a_part_is_asked_for_once_the_bytes_a_decode_in_flight_holds_return() {
    let named = vec![("next.png", stub_png(2048, 2048))];
    let (g, _w, mut i) = iso(assets(named, stub_png(4000, 3000)));
    let k = tree(&[
        (1, "photo.png", (6400., 4800.)),
        (2, "next.png", (2048., 2048.)),
    ]);
    place(&mut i, &k, &[1], STAGE);
    assert!(i.backend.prepare());
    place(&mut i, &k, &[1], STAGE);
    assert!(deliver(&g, &i));
    i.poll();
    assert!(i.views[&1].sharp.asked.is_some());
    // Picture 2's decode goes first and leaves the part less than it needs.
    place(&mut i, &k, &[1, 2], STAGE);
    assert!(i.backend.prepare());
    i.poll();
    let in_flight = g.next_decode().expect("picture 2's decode");
    let reserved = i.stats().reserved_bytes;
    assert!(g.next_decode().is_none());
    // The part waits for bytes: it is let go and not asked for again while
    // they are reserved, for each ask would wait.
    for _ in 0..3 {
        i.poll();
        assert!(i.views[&1].sharp.asked.is_none() && g.next_decode().is_none());
        assert_eq!(i.stats().reserved_bytes, reserved);
    }
    assert!(complete(in_flight, &i));
    i.poll();
    assert!(i.views[&1].sharp.asked.is_some() && deliver(&g, &i));
    i.poll();
    paint(&mut i, &k, &[1, 2], STAGE);
    assert!(i.shows_part());
}

#[test]
fn a_part_lets_go_before_a_canvas_read_asks_smaller() {
    let named = vec![("canvas.png", stub_png(2048, 2048))];
    let (g, _w, mut i) = iso(assets(named, stub_png(4000, 3000)));
    let k = tree(&[(1, "photo.png", (6400., 4800.))]);
    // The part the window shows leaves the canvas's picture less than it needs.
    drawn_from_part(&g, &mut i, &k, &[1], WIDE);
    i.ask_canvas("canvas.png".into());
    i.start_canvas_reads();
    while i.backend.prepare() {}
    i.start_canvas_reads();
    let peak = |i: &Images| i.canvas_reads["canvas.png"].request.unwrap().1;
    let asked = peak(&i);
    assert!(g.next_decode().is_none());
    // The last frame drew the part: the read waits for its bytes, asking the same.
    let painted = i.bitmaps[&1].clone();
    for _ in 0..2 {
        i.poll();
        assert!(!i.has_parts() && peak(&i) == asked && g.next_decode().is_none());
    }
    drop(painted);
    i.frame_submitted();
    let read = g.next_decode().expect("the canvas's picture");
    assert_eq!(read.key().pixels, px(2048, 2048));
}

#[test]
fn a_part_leaves_its_queue_place_to_a_canvas_read() {
    let named = vec![("photo.png", stub_png(4000, 3000))];
    let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
    // Pictures 2 to 64, each of its own source, wait for a worker beside
    // picture 1's part: the queue is full.
    let names: Vec<_> = (2..=PENDING_JOBS).map(|n| format!("{n}.png")).collect();
    let mut pictures = vec![(1, "photo.png", (6400., 4800.))];
    let small = names
        .iter()
        .zip(2..)
        .map(|(n, id)| (id, n.as_str(), (8., 8.)));
    pictures.extend(small);
    let k = tree(&pictures);
    let ids: Vec<_> = pictures.iter().map(|p| p.0).collect();
    place(&mut i, &k, &[1], STAGE);
    assert!(i.backend.prepare());
    i.poll();
    assert!(deliver(&g, &i));
    i.poll();
    place(&mut i, &k, &ids, STAGE);
    while i.backend.prepare() {}
    i.poll();
    assert!(i.has_parts() && i.stats().queued == PENDING_JOBS);
    assert!(i.views.values().all(|v| v.refusal.is_none()));
    i.ask_canvas("canvas.png".into());
    i.start_canvas_reads();
    while i.backend.prepare() {}
    i.start_canvas_reads();
    assert!(i.canvas_reads["canvas.png"].request.is_some() && !i.has_parts());
}

#[test]
fn a_part_decoded_before_is_taken_as_it_is_asked_for_again() {
    let (g, _w, mut i) = iso(assets(vec![], stub_png(4000, 3000)));
    let mut k = tree(&[(1, "photo.png", (6400., 4800.))]);
    drawn_from_part(&g, &mut i, &k, &[1], STAGE);
    let key = i.views[&1].sharp.held.as_ref().unwrap().key();
    // Fitted, it lets its part go, which stays decoded.
    resize(&mut k, 1, (1600., 1200.));
    place(&mut i, &k, &[1], STAGE);
    while deliver(&g, &i) {
        i.poll();
    }
    paint(&mut i, &k, &[1], STAGE);
    assert!(!i.has_parts());
    // Zoomed again, the poll that asks for it takes it: no decode's end
    // polls again.
    resize(&mut k, 1, (6400., 4800.));
    place(&mut i, &k, &[1], STAGE);
    let v = &i.views[&1];
    assert!(v.sharp.asked.is_none() && v.sharp.held.as_ref().is_some_and(|l| l.key() == key));
}

#[test]
fn a_part_a_frame_drew_returns_its_bytes_with_the_next_frame_whatever_replaced_it() {
    let (g, _w, mut i) = iso(assets(vec![], stub_png(4000, 3000)));
    let k = tree(&[(1, "photo.png", (6400., 4800.))]);
    let hidden = |_, _| order::Placement::from_visibility(false, false);
    // A part the last frame did not draw lets go at once; one it drew,
    // with the next frame, even where its picture went first (out of view).
    for drew in [false, true] {
        drawn_from_part(&g, &mut i, &k, &[1], STAGE);
        if !drew {
            let panned = walk(&k, &[1], (-3200., -2400.), true);
            i.show_parts(&k, &panned, STAGE, |_| false);
        }
        i.frame_submitted();
        i.sync_placed(&k, &[1], 1., &hidden);
        assert!(!i.has_parts() && i.reveal.parts_returning == drew);
        i.frame_submitted();
    }
}

#[test]
fn a_part_drawn_at_less_than_half_the_size_it_was_cut_at_lets_go() {
    // Drawn whole at its own 4,200 px, then at 2,080 px: within the band
    // of its ordinary decode's 2,048, which serves it again.
    let mut i = Images::with_assets(assets(vec![], png(4200, 1050)));
    let mut k = tree(&[(1, "wide.png", (4200., 1050.))]);
    settle(&mut i, &k, &[1], (4199., 1050.));
    let bm = &i.bitmaps[&1];
    assert!(bm.crop().whole() && bm.width() == 4200 && i.shows_part());
    resize(&mut k, 1, (2080., 520.));
    settle(&mut i, &k, &[1], (2079., 520.));
    assert!(i.bitmaps[&1].width() == 2048 && !i.has_parts());
}

#[test]
fn no_part_is_asked_for_while_a_drawn_parts_bytes_return() {
    let (g, _w, mut i) = iso(assets(vec![], stub_png(4000, 3000)));
    let k = tree(&[(1, "photo.png", (6400., 4800.))]);
    drawn_from_part(&g, &mut i, &k, &[1], WIDE);
    // Panned past its part, whose bytes the next part needs: the last frame
    // holds them until the next is submitted.
    let painted = i.bitmaps[&1].clone();
    place_at(&mut i, &k, &[1], WIDE, (-2000., -1800.));
    assert!(!i.has_parts() && i.reveal.parts_returning);
    i.poll();
    assert!(i.views[&1].sharp.asked.is_none() && g.next_decode().is_none());
    drop(painted);
    i.frame_submitted();
    i.poll();
    assert!(i.views[&1].sharp.asked.is_some() && g.next_decode().is_some());
}

#[test]
fn a_part_another_picture_holds_is_shared() {
    let b = stub_png(4000, 3000);
    let h = png_decode::inspect(&mut std::io::Cursor::new(&b), b.len() as u64).unwrap();
    let (g, _w, mut i) = iso(assets(vec![], b));
    // Two pictures of one photo at one size; the first's part leaves too
    // few bytes for the second to decode one as wide.
    let k = tree(&[
        (1, "photo.png", (6400., 4800.)),
        (2, "photo.png", (6400., 4800.)),
    ]);
    drawn_from_part(&g, &mut i, &k, &[1], WIDE);
    let key = i.views[&1].sharp.held.as_ref().unwrap().key();
    let peak = DecodePlan::of_key(h, &key).unwrap().peak_bytes();
    assert!(i.backend.session.unheld_bytes() < peak);
    // The second is placed, then, its header read, what of it shows found.
    for _ in 0..2 {
        place(&mut i, &k, &[1, 2], WIDE);
    }
    let held = |id| i.views[&id].sharp.held.as_ref().map(RasterLease::key);
    assert!(held(2) == Some(key) && g.next_decode().is_none());
}

#[test]
fn only_an_animated_picture_names_its_animation_file() {
    let dir = std::env::temp_dir().join(format!("exact-parts-animation-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let still = *b"RIFF\x16\0\0\0WEBPVP8 \0\0\0\0\0\0\0\0\0\0\xa0\x0f\xb8\x0b";
    std::fs::write(dir.join("still.webp"), still).unwrap();
    std::fs::write(dir.join("moving.gif"), *b"GIF89a\xa0\x0f\xb8\x0b\0\0\0;").unwrap();
    let part = exact_raster::Crop {
        x: 0,
        y: 0,
        full: px(4000, 3000),
    };
    for (name, animated) in [("still.webp", false), ("moving.gif", true)] {
        let (_g, _w, mut i) = iso(Assets::embedded(dir.clone()));
        place(&mut i, &tree(&[(1, name, (6400., 4800.))]), &[1], STAGE);
        assert!(i.backend.prepare(), "{name}");
        let src = i.views[&1].source_id.clone().unwrap();
        for crop in [Default::default(), part] {
            let charge = i.backend.session.reserve_allocation(1024).unwrap().charge();
            let pixels = tiny_skia::Pixmap::new(16, 16).unwrap().into();
            let bm = Bitmap::from_source(pixels, (4000, 3000), crop, charge, src.clone());
            assert_eq!(bm.animation_file().is_some(), animated, "{name}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_softer_cached_or_held_crop_never_replaces_a_sharper_ordinary_decode() {
    let named = vec![
        ("photo.png", stub_png(4000, 3000)),
        ("pad1.png", stub_png(2048, 1536)),
        ("pad2.png", stub_png(2048, 1024)),
    ];
    let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
    let k = tree(&[
        (1, "photo.png", (1800., 1350.)),
        (2, "photo.png", (2150., 1613.)),
        (3, "pad1.png", (2048., 1536.)),
        (4, "pad2.png", (2048., 1024.)),
    ]);
    // Pin 20 MiB of pads (12 MiB + 8 MiB of 32 MiB budget) so view 1's 1,920×1,440
    // ordinary decode (~12.2 MiB peak) downsizes to 960×720 (~2.6 MiB), leaving
    // ~9.4 MiB unheld: still below 1,920×1,440 so pressure keeps ordinary reduced,
    // yet enough for an unshrunk 1,800-cut sharp crop.
    place(&mut i, &k, &[3, 4], STAGE);
    while i.backend.prepare() {}
    for _ in 0..4 {
        place(&mut i, &k, &[3, 4], STAGE);
        while deliver(&g, &i) {}
    }
    let full_stage = (1800., 1350.);
    place(&mut i, &k, &[1, 3, 4], full_stage);
    while i.backend.prepare() {}
    for _ in 0..4 {
        place(&mut i, &k, &[1, 3, 4], full_stage);
        while deliver(&g, &i) {}
    }
    let ord1 = i.views[&1].lease.as_ref().expect("reduced ordinary").key();
    assert!(cut(&ord1) <= 1024, "ord1={ord1:?}");
    assert!(i.views[&1].sharp.held.is_none());
    // Clip view 1 on STAGE while the pads hold pressure so it decodes an 1,800-cut crop.
    for _ in 0..4 {
        place(&mut i, &k, &[1, 3, 4], STAGE);
        while deliver(&g, &i) {}
        paint(&mut i, &k, &[1, 3, 4], STAGE);
    }
    let pin_1800 = i.views[&1].sharp.held.clone().expect("1800 crop");
    assert_eq!(cut(&pin_1800.key()), 1800);
    // Drop the pads and view 1 while keeping the 1,800-cut crop pinned; mount view 2
    // drawn at 2,150 px: its ordinary decode is 2,048 px and must not pick the pinned crop.
    for _ in 0..4 {
        place(&mut i, &k, &[2], STAGE);
        while deliver(&g, &i) {}
        paint(&mut i, &k, &[2], STAGE);
    }
    assert_eq!(cut(&i.views[&2].lease.as_ref().unwrap().key()), 2048);
    assert!(
        i.views[&2].sharp.held.is_none() && i.bitmaps[&2].crop().whole(),
        "view with 2,048 px ordinary must not pick another view's pinned 1,800-cut crop"
    );
    // Drop the pin so the 1,800-cut crop moves to the cold cache; view 2 must still refuse it.
    drop(pin_1800);
    place(&mut i, &k, &[2], STAGE);
    paint(&mut i, &k, &[2], STAGE);
    place(&mut i, &k, &[2], STAGE);
    paint(&mut i, &k, &[2], STAGE);
    assert!(
        i.views[&2].sharp.held.is_none() && i.bitmaps[&2].crop().whole(),
        "view with 2,048 px ordinary must not pick a cold-cached 1,800-cut crop"
    );
    // Also verify a view whose ordinary decode upgrades past a held 1,800-cut crop
    // drops the softer crop and paints its sharper 2,048 px ordinary decode:
    // view 1 starts at 1,536 px (ordinary downsizes to 768 under pressure), takes
    // view 2's 1,800-cut crop (in band for 1,536), then pressure clears and view 1
    // resizes to 2,150 px so ordinary upgrades to 2,048.
    let (g3, _w3, mut i3) = iso(assets(
        vec![
            ("photo.png", stub_png(4000, 3000)),
            ("pad1.png", stub_png(2048, 1536)),
            ("pad2.png", stub_png(2048, 1536)),
        ],
        stub_png(8, 8),
    ));
    let mut k3 = tree(&[
        (1, "photo.png", (1536., 1152.)),
        (2, "photo.png", (1800., 1350.)),
        (3, "pad1.png", (2048., 1536.)),
        (4, "pad2.png", (2048., 1536.)),
    ]);
    place(&mut i3, &k3, &[3, 4], full_stage);
    while i3.backend.prepare() {}
    for _ in 0..4 {
        place(&mut i3, &k3, &[3, 4], full_stage);
        while deliver(&g3, &i3) {}
    }
    place(&mut i3, &k3, &[1, 2, 3, 4], full_stage);
    while i3.backend.prepare() {}
    for _ in 0..4 {
        place(&mut i3, &k3, &[1, 2, 3, 4], full_stage);
        while deliver(&g3, &i3) {}
    }
    assert!(cut(&i3.views[&1].lease.as_ref().unwrap().key()) <= 1024);
    assert!(cut(&i3.views[&2].lease.as_ref().unwrap().key()) <= 1024);
    // Drop pad2 without polling and pin enough alongside pad1 to leave 8.4 MB
    // unheld: below view 1's 1,536 ordinary (~8.74 MB) and view 2's 1,920 ordinary
    // (~12.75 MB), yet above view 2's quarter-margin 1,800-cut crop (~8.08 MB),
    // so view 2 decodes a crop covering view 1 while both keep reduced ordinaries.
    i3.backend.forget_source(i3.generation, "pad2.png");
    i3.remove(4);
    let hold_bytes = i3.backend.session.unheld_bytes() - 8_400_000;
    let pressure = i3
        .backend
        .session
        .reserve_allocation(hold_bytes)
        .unwrap()
        .commit(hold_bytes)
        .unwrap();
    for _ in 0..4 {
        i3.sync_placed(&k3, &[1, 2, 3], 1., &|id, _| {
            let (w, h) = size(&k3, id);
            let shown = if id == 2 {
                order::shown_part((0., 0., w, h), None, STAGE, (w, h), 1.)
                    .map_or(order::Shown::None, order::Shown::Box)
            } else {
                order::Shown::None
            };
            order::Placement {
                shown,
                ..order::Placement::from_visibility(true, true)
            }
        });
        while deliver(&g3, &i3) {}
        paint(&mut i3, &k3, &[1, 2, 3], STAGE);
    }
    assert_eq!(
        i3.views[&2].sharp.held.as_ref().map(|l| cut(&l.key())),
        Some(1800)
    );
    // Now clip view 1 on STAGE: it shares view 2's covering 1,800-cut crop.
    place(&mut i3, &k3, &[1, 2, 3], STAGE);
    paint(&mut i3, &k3, &[1, 2, 3], STAGE);
    assert_eq!(
        i3.views[&1].sharp.held.as_ref().map(|l| cut(&l.key())),
        Some(1800)
    );
    // Release pressure and pad1, then resize view 1 from 1,536 to 2,150 px: ordinary
    // upgrades to 2,048 px; the softer held 1,800-cut crop must be dropped.
    drop(pressure);
    resize(&mut k3, 1, (2150., 1613.));
    for _ in 0..4 {
        place(&mut i3, &k3, &[1, 2], STAGE);
        while deliver(&g3, &i3) {}
        paint(&mut i3, &k3, &[1, 2], STAGE);
    }
    assert_eq!(cut(&i3.views[&1].lease.as_ref().unwrap().key()), 2048);
    assert!(
        i3.views[&1].sharp.held.is_none() && i3.bitmaps[&1].crop().whole(),
        "upgrading ordinary to 2,048 px must drop a softer 1,800-cut held crop"
    );
}

#[test]
fn a_sharp_covering_held_part_is_not_replaced_by_a_coarser_budget_shrunk_target() {
    let named = vec![
        ("photo.png", stub_png(8000, 6000)),
        ("pad1.png", stub_png(2048, 1536)),
        ("pad2.png", stub_png(2048, 1536)),
    ];
    let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
    i.backend.session.set_budget(128 * 1024 * 1024);
    let mut k = tree(&[
        (1, "photo.png", (5600., 4200.)),
        (2, "photo.png", (5600., 4200.)),
        (3, "pad1.png", (2048., 1536.)),
        (4, "pad2.png", (2048., 1536.)),
    ]);
    // Views 1 and 2 share a covering 5,600-cut crop (`held_bytes == 0`), plus pads pinned.
    drawn_from_part(&g, &mut i, &k, &[1], STAGE);
    let k5600 = i.views[&1].sharp.held.as_ref().unwrap().key();
    assert_eq!(cut(&k5600), 5600);
    for _ in 0..4 {
        place(&mut i, &k, &[1, 2, 3, 4], STAGE);
        while i.backend.prepare() {}
        while deliver(&g, &i) {}
        paint(&mut i, &k, &[1, 2, 3, 4], STAGE);
    }
    assert_eq!(
        i.views[&2].sharp.held.as_ref().map(RasterLease::key),
        Some(k5600)
    );
    // Compute exact peaks at 7/8 ladder steps 3,185 and 2,786 for zoom 7,100×5,325.
    let src = i.views[&1].source_id.as_ref().unwrap().id;
    let Prepared::Ready(h) = i.backend.prepared(src).unwrap() else {
        panic!("header");
    };
    let spans_7100 = [[0., 1280. / 7100.], [0., 800. / 5325.]];
    let peak_at = |side: u32| {
        let whole = DecodePlan::new(h, sizing::at_side(h.metadata.natural, side)).unwrap();
        let (x, y, px) = crop::shown_in(spans_7100, whole.pixels, 0.).unwrap();
        whole.part(x, y, px).unwrap().peak_bytes()
    };
    let (peak_2786, peak_3185) = (peak_at(2786), peak_at(3185));
    assert!(peak_2786 < peak_3185);
    let tight_unheld = peak_2786 + (peak_3185 - peak_2786) / 2;
    let pinned = i.stats().pinned_bytes;
    assert!(pinned + tight_unheld >= SESSION_BYTES);
    i.backend.session.set_budget(pinned + tight_unheld);
    assert_eq!(i.backend.session.unheld_bytes(), tight_unheld);
    // Zoom view 1 to 7,100×5,325: `serves_want` is false (`7100*4 > 5600*5`) while
    // `fitted` shrinks to `target = 2786` (`2786*2 < 5600`). View 1 must keep 5,600.
    resize(&mut k, 1, (7100., 5325.));
    for _ in 0..3 {
        place(&mut i, &k, &[1, 2, 3, 4], STAGE);
        while deliver(&g, &i) {}
        paint(&mut i, &k, &[1, 2, 3, 4], STAGE);
    }
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(k5600),
        "covering 5,600-cut crop must not be replaced by a coarser 2,786-cut budget-shrunk decode"
    );
    assert!(i.views[&1].sharp.asked.is_none() && g.next_decode().is_none());
}

#[test]
fn a_shared_held_part_is_not_dropped_at_subscription_limit() {
    let sub = SUBSCRIPTIONS as ViewId;
    let named = vec![("photo.png", stub_png(4000, 3000))];
    let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
    i.backend.session.set_budget(64 * 1024 * 1024);
    // Views 1 & 2 share a 3,200-cut crop; view 3 seeds a cold 4,000-cut crop;
    // views 3..=1023 fill ordinary subscriptions so total subscriptions == SUBSCRIPTIONS.
    let mut pics = vec![
        (1, "photo.png", (3200., 2400.)),
        (2, "photo.png", (3200., 2400.)),
        (3, "photo.png", (6400., 4800.)),
    ];
    pics.extend((4..=sub - 1).map(|id| (id, "t.png", (8., 8.))));
    let mut k = tree(&pics);
    // Decode 3,200-cut crop shared by views 1 & 2, and a 4,000-cut crop via view 3.
    drawn_from_part(&g, &mut i, &k, &[1], STAGE);
    let k3200 = i.views[&1].sharp.held.as_ref().unwrap().key();
    assert_eq!(cut(&k3200), 3200);
    for _ in 0..4 {
        place(&mut i, &k, &[1, 2, 3], STAGE);
        while deliver(&g, &i) {}
        paint(&mut i, &k, &[1, 2, 3], STAGE);
    }
    let k4000 = i.views[&3].sharp.held.as_ref().unwrap().key();
    assert_eq!(cut(&k4000), 4000);
    assert_eq!(
        i.views[&2].sharp.held.as_ref().map(RasterLease::key),
        Some(k3200)
    );
    // Shrink view 3 to 1× so k4000 moves to the cold cache, then fill to SUBSCRIPTIONS.
    resize(&mut k, 3, (1280., 960.));
    let live: Vec<_> = (1..=sub - 1).collect();
    place(&mut i, &k, &live, STAGE);
    while i.backend.prepare() {}
    for _ in 0..4 {
        place(&mut i, &k, &live, STAGE);
        while deliver(&g, &i) {}
        i.poll();
    }
    paint(&mut i, &k, &[1, 2], STAGE);
    assert_eq!(i.stats().subscriptions, SUBSCRIPTIONS);
    assert!(i.stats().cold_entries >= 1);
    // 1. Cold-cached 4,000-cut path (`take_ready_part`): view 1 zooms to 4× at SUBSCRIPTIONS.
    // Releasing view 1's shared k3200 frees 0 subscriptions, so k3200 must stay held.
    resize(&mut k, 1, (6400., 4800.));
    place(&mut i, &k, &live, STAGE);
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(k3200),
        "cold take_ready_part at SUBSCRIPTIONS must not drop a shared held part"
    );
    assert!(!i.bitmaps[&1].crop().whole() && !i.reveal.parts_returning);
    // 2. Fresh decode path (`step_part` / `fitted`): trim cold k4000 and retry at SUBSCRIPTIONS.
    i.backend.session.trim();
    assert_eq!(i.stats().subscriptions, SUBSCRIPTIONS);
    place(&mut i, &k, &live, STAGE);
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(k3200),
        "step_part at SUBSCRIPTIONS must not drop a shared held part"
    );
    assert!(!i.bitmaps[&1].crop().whole() && !i.reveal.parts_returning);
    // 3. Sharing with another view's ordinary `ov.lease` (pixelated view pinning the
    // same whole key) is also detected by `RasterLease::is_shared()`.
    let (g2, _w2, mut i2) = iso(assets(vec![], stub_png(2800, 2100)));
    i2.backend.session.set_budget(64 * 1024 * 1024);
    let mut k2 = tree(&[
        (1, "photo.png", (2800., 2100.)),
        (2, "photo.png", (2800., 2100.)),
    ]);
    let mut pix = StyleProps::default().with_rows(|r| {
        r.image_rendering = ImageRendering::Pixelated;
    });
    pix.mask.set(Sid::ImageRendering);
    apply(
        &mut k2,
        &[Op::SetStyle {
            id: 2,
            patch: Box::new(pix),
        }],
    );
    for _ in 0..4 {
        place(&mut i2, &k2, &[1, 2], (2400., 1800.));
        while i2.backend.prepare() {}
        while deliver(&g2, &i2) {}
        paint(&mut i2, &k2, &[1, 2], (2400., 1800.));
    }
    let v1_part = i2.views[&1].sharp.held.as_ref().expect("v1 whole part");
    let v2_ord = i2.views[&2].lease.as_ref().expect("v2 pixelated ordinary");
    assert!(i2.views[&2].sharp.held.is_none());
    assert_eq!(v1_part.key(), v2_ord.key());
    assert!(
        v1_part.is_shared(),
        "part co-pinned by another view's ordinary lease must report is_shared()"
    );
}

#[test]
fn an_over_budget_shrink_keeps_a_covering_crop_instead_of_dropping_it_for_nothing() {
    let named = vec![
        ("photo.png", stub_png(4000, 3000)),
        ("pad1.png", stub_png(2048, 1536)),
        ("pad2.png", stub_png(2048, 1536)),
        ("pad3.png", stub_png(2048, 1536)),
    ];
    let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
    i.backend.session.set_budget(128 * 1024 * 1024);
    let mut k = tree(&[
        (1, "photo.png", (3200., 2400.)),
        (2, "pad1.png", (2048., 1536.)),
        (3, "pad2.png", (2048., 1536.)),
        (4, "pad3.png", (2048., 1536.)),
    ]);
    // Decode View 1's 3,200-cut crop and pin 3 ordinary 12 MiB pads (48 MiB ordinary > 32 MiB).
    drawn_from_part(&g, &mut i, &k, &[1], STAGE);
    let k3200 = i.views[&1].sharp.held.as_ref().unwrap().key();
    assert_eq!(cut(&k3200), 3200);
    for _ in 0..4 {
        place(&mut i, &k, &[1, 2, 3, 4], STAGE);
        while i.backend.prepare() {}
        while deliver(&g, &i) {}
        paint(&mut i, &k, &[1, 2, 3, 4], STAGE);
    }
    let crop_bytes = i.views[&1]
        .sharp
        .held
        .as_ref()
        .unwrap()
        .payload::<Arc<Bitmap>>()
        .unwrap()
        .bytes();
    assert!(i.stats().pinned_bytes - crop_bytes > SESSION_BYTES);
    // Shrink to 32 MiB: unheld is 0 and even dropping the 3,200-cut crop leaves >32 MiB pinned.
    i.backend.session.set_budget(SESSION_BYTES);
    assert_eq!(i.backend.session.unheld_bytes(), 0);
    // Zoom further to 4× (natural 4,000 px): replacement cannot fit, so k3200 must stay held.
    resize(&mut k, 1, (6400., 4800.));
    place(&mut i, &k, &[1, 2, 3, 4], STAGE);
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(k3200),
        "over-budget shrink must not drop a sharp covering crop when releasing it frees no capacity"
    );
    assert!(!i.bitmaps[&1].crop().whole() && !i.reveal.parts_returning);
}

#[test]
fn a_third_zoomed_view_shares_a_held_part_at_subscription_limit_with_pixelated_subscriber() {
    let sub = SUBSCRIPTIONS as ViewId;
    let named = vec![("photo.png", stub_png(2800, 2100))];
    let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
    i.backend.session.set_budget(64 * 1024 * 1024);
    let stage = (2400., 1800.);
    // View 1 (zoomed auto) holds 2800×2100 part; View 2 (pixelated ordinary) subscribes to
    // that same backing; View 3 starts at ordinary 2,048 px cap; Views 4..=1024 fill
    // ordinary subscriptions to 1,024.
    let mut pics = vec![
        (1, "photo.png", (2800., 2100.)),
        (2, "photo.png", (2800., 2100.)),
        (3, "photo.png", (2048., 1536.)),
    ];
    pics.extend((4..=sub).map(|id| (id, "t.png", (8., 8.))));
    let mut k = tree(&pics);
    let mut pix = StyleProps::default().with_rows(|r| {
        r.image_rendering = ImageRendering::Pixelated;
    });
    pix.mask.set(Sid::ImageRendering);
    apply(
        &mut k,
        &[Op::SetStyle {
            id: 2,
            patch: Box::new(pix),
        }],
    );
    let live: Vec<_> = (1..=sub).collect();
    place(&mut i, &k, &[1, 2], stage);
    while i.backend.prepare() {}
    for _ in 0..4 {
        place(&mut i, &k, &[1, 2], stage);
        while deliver(&g, &i) {}
        paint(&mut i, &k, &[1, 2], stage);
    }
    let v1_part = i.views[&1].sharp.held.as_ref().expect("v1 part").key();
    assert_eq!(
        i.views[&2].lease.as_ref().map(RasterLease::key),
        Some(v1_part)
    );
    assert!(i.views[&2].request.is_some());
    place(&mut i, &k, &live, stage);
    while i.backend.prepare() {}
    for _ in 0..4 {
        place(&mut i, &k, &live, stage);
        while deliver(&g, &i) {}
        i.poll();
    }
    assert_eq!(i.stats().subscriptions, SUBSCRIPTIONS);
    assert!(i.views[&3].sharp.held.is_none());
    // Zoom View 3 to 2800×2100 at SUBSCRIPTIONS: must clone View 1's held lease directly.
    resize(&mut k, 3, (2800., 2100.));
    place(&mut i, &k, &live, stage);
    assert_eq!(
        i.views[&3].sharp.held.as_ref().map(RasterLease::key),
        Some(v1_part),
        "third zoomed view must share held part directly at SUBSCRIPTIONS despite pixelated subscriber"
    );
    assert_eq!(i.stats().subscriptions, SUBSCRIPTIONS);
    assert!(g.next_decode().is_none());
}

#[test]
fn a_picture_in_a_list_takes_no_part_where_an_ordinary_decode_serves_it() {
    // Partly on the stage, in a list, a plain box and a scroller that zooms.
    let parted = |size, scrolls: bool, zooms: bool| {
        let mut i = Images::with_assets(assets(vec![], stub_png(4000, 3000)));
        let mut k = tree(&[(1, "photo.png", size)]);
        if scrolls {
            let patch = Box::new(StyleProps::default().with_rows(|r| {
                (r.overflow_x, r.overflow_y) = (Overflow::Auto, Overflow::Auto);
                r.mask.set(Sid::OverflowX);
                r.mask.set(Sid::OverflowY);
                if zooms {
                    r.rare.max_zoom = 3.;
                    r.mask.set(Sid::MaxZoom);
                }
            }));
            apply(&mut k, &[Op::SetStyle { id: ROOT, patch }]);
            lay_out(&mut k);
        }
        place(&mut i, &k, &[1], (300., 400.));
        while i.backend.prepare() {}
        i.poll();
        place(&mut i, &k, &[1], (300., 400.));
        matches!(i.views[&1].sharp.shown, SharpShown::Part(..))
    };
    let (served, past) = ((1800., 1350.), (3200., 2400.));
    assert!(!parted(served, true, false), "a list's");
    assert!(parted(past, true, false), "past any ordinary decode");
    assert!(parted(served, false, false), "in no list");
    assert!(parted(served, true, true), "in one that zooms");
}

#[path = "parts_extra_tests.rs"]
mod extra;
#[path = "parts_reach_tests.rs"]
mod reach;
