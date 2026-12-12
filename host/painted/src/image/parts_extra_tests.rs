//! Budget, reveal, sharing, and pan/zoom edge-case tests for optional picture parts (#3221).
use super::*;

#[test]
fn panning_past_a_part_the_last_frame_did_not_draw_asks_for_the_next_part_at_once() {
    let (g, _w, mut i) = iso(assets(vec![], stub_png(4000, 3000)));
    let k = tree(&[(1, "photo.png", (6400., 4800.))]);
    drawn_from_part(&g, &mut i, &k, &[1], WIDE);
    assert!(i.views[&1].sharp.drawn && i.views[&1].sharp.held.is_some());
    // Frame paints panned past part A: show_parts falls back to ordinary,
    // frame_submitted clears `drawn`, then post-paint sync runs step_part.
    let panned = (-2000., -1800.);
    i.show_parts(&k, &walk(&k, &[1], panned, true), WIDE, |_| false);
    i.frame_submitted();
    assert!(!i.views[&1].sharp.drawn && i.views[&1].sharp.held.is_some());
    place_at(&mut i, &k, &[1], WIDE, panned);
    assert!(!i.reveal.parts_returning && i.views[&1].sharp.held.is_none());
    assert!(
        i.views[&1].sharp.asked.is_some(),
        "replacement part must be asked in the same poll"
    );
    assert!(deliver(&g, &i));
    i.poll();
    i.show_parts(&k, &walk(&k, &[1], panned, true), WIDE, |_| false);
    assert!(i.shows_part());
}

#[test]
fn step_parts_budget_tracks_unclamped_reservations_and_returning_parts() {
    // 1. Dropping a drawn part mid-loop must block subsequent views (including
    // one cancelling its own queued part) from asking while drawn bytes return.
    {
        let named = vec![
            ("a.png", stub_png(4000, 1000)),
            ("b.png", stub_png(4000, 1000)),
            ("c.png", stub_png(4000, 1000)),
        ];
        let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
        let mut k = tree(&[
            (1, "a.png", (6400., 1600.)),
            (2, "b.png", (6400., 1600.)),
            (3, "c.png", (6400., 1600.)),
        ]);
        // View 1 gets ordinary + drawn part; views 2 and 3 get ordinary only.
        drawn_from_part(&g, &mut i, &k, &[1], STAGE);
        place(&mut i, &k, &[1, 2], STAGE);
        while i.backend.prepare() {}
        place(&mut i, &k, &[1, 2], STAGE);
        assert!(deliver(&g, &i)); // view 2 ordinary
        i.poll();
        // View 2's part is queued. Bring view 3's ordinary decode in without
        // letting parts decode.
        assert!(i.views[&2].sharp.asked.is_some());
        place(&mut i, &k, &[1, 2, 3], STAGE);
        while i.backend.prepare() {}
        place(&mut i, &k, &[1, 2, 3], STAGE);
        // View 3 ordinary has higher rank than the queued part.
        assert!(deliver(&g, &i));
        // Now view 1 shrinks back to ordinary (drops its drawn part mid-loop)
        // and view 2 pans past its queued part.
        resize(&mut k, 1, (1000., 250.));
        i.sync_placed(&k, &[1, 2, 3], 1., &|id, _| {
            let (w, h) = size(&k, id);
            let at = if id == 2 { (-2000., 0.) } else { (0., 0.) };
            order::Placement {
                shown: order::shown_part((at.0, at.1, w, h), None, STAGE, (w, h), 1.)
                    .map_or(order::Shown::None, order::Shown::Box),
                ..order::Placement::from_visibility(true, true)
            }
        });
        assert!(i.reveal.parts_returning);
        assert!(
            i.views[&2].sharp.asked.is_none(),
            "view 2 must not ask while drawn bytes return"
        );
        assert!(
            i.views[&3].sharp.asked.is_none(),
            "view 3 must not ask while drawn bytes return"
        );
    }

    // 2. Clamping `unheld - (reserved + queued)` to 0 and adding `own` back
    // must not fabricate headroom when reserved_bytes already consumes unheld.
    {
        let named = vec![
            ("a.png", stub_png(4000, 2000)),
            ("b.png", stub_png(4000, 2000)),
            ("big.png", stub_png(1920, 1920)),
        ];
        let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
        let stage = (2400., 800.);
        let mut k = tree(&[
            (1, "a.png", (6400., 3200.)),
            (2, "b.png", (2048., 1024.)),
            (3, "big.png", (1920., 1920.)),
        ]);
        // View 1 and 2 ordinary decodes pin 16 MiB (leaving 16 MiB unheld);
        // View 1 queues an uncached part (not yet taken by a worker).
        place(&mut i, &k, &[1, 2], stage);
        while i.backend.prepare() {}
        place(&mut i, &k, &[1, 2], stage);
        assert!(deliver(&g, &i)); // view 1 ordinary (8 MiB)
        assert!(deliver(&g, &i)); // view 2 ordinary (8 MiB)
        i.poll();
        assert!(i.views[&1].sharp.asked.is_some());
        let queued_peak = i.views[&1].sharp.asked.unwrap().peak_bytes;
        // Now view 3 starts an in-flight ordinary decode reserving ~15 MiB.
        place(&mut i, &k, &[1, 2, 3], stage);
        assert!(i.backend.prepare());
        i.poll();
        let in_flight = g.next_decode().expect("view 3 ordinary decode");
        assert_eq!(in_flight.key().pixels, px(1920, 1920));
        let unheld = i.backend.session.unheld_bytes();
        let reserved = i.stats().reserved_bytes;
        assert!(
            reserved + queued_peak > unheld && unheld.saturating_sub(reserved) < queued_peak,
            "unheld={unheld} reserved={reserved} queued={queued_peak}"
        );
        // Pan view 1 so it cancels its queued part, and zoom view 2. Neither may
        // ask for a new part while `in_flight` leaves too little headroom.
        resize(&mut k, 2, (6400., 3200.));
        i.sync_placed(&k, &[1, 2, 3], 1., &|id, _| {
            let (w, h) = size(&k, id);
            let at = if id == 1 { (-2000., -1000.) } else { (0., 0.) };
            order::Placement {
                shown: order::shown_part((at.0, at.1, w, h), None, stage, (w, h), 1.)
                    .map_or(order::Shown::None, order::Shown::Box),
                ..order::Placement::from_visibility(true, true)
            }
        });
        assert!(
            i.views[&1].sharp.asked.is_none() && i.views[&2].sharp.asked.is_none(),
            "neither view may fabricate headroom past reserved_bytes"
        );
        drop(in_flight);
    }

    // 3. Taking an immediately ready cached part pins it (reflected in live
    // unheld_bytes) and must return 0 spent so a second view isn't double-charged.
    {
        let named = vec![
            ("pad.png", stub_png(2048, 512)),
            ("a.png", stub_png(4000, 1000)),
            ("b.png", stub_png(4000, 1000)),
        ];
        let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
        assert_eq!(i.backend.session.budget(), SESSION_BYTES);
        let stage = (2000., 1000.);
        // Pad holds 4 MiB, views 1 and 2 hold 1 MiB ordinary each (6 MiB; 26 MiB unheld).
        // View 1's part is ~10 MB output / ~11.57 MB peak, leaving ~14.1 MB unheld:
        // enough for view 2 (~11.57 MB), but NOT if view 1's peak is double-charged.
        let mut k = tree(&[
            (1, "a.png", (4000., 1000.)),
            (2, "b.png", (1000., 250.)),
            (3, "pad.png", (2048., 512.)),
        ]);
        // Warm ONLY view 1's part into cold cache (view 2 stays uncached).
        drawn_from_part(&g, &mut i, &k, &[1, 2, 3], stage);
        let key1 = i.views[&1].sharp.held.as_ref().unwrap().key();
        let src1 = i.views[&1].source_id.as_ref().unwrap().id;
        let Prepared::Ready(h1) = i.backend.prepared(src1).unwrap() else {
            panic!("header 1");
        };
        let v1_peak = DecodePlan::of_key(h1, &key1).unwrap().peak_bytes();
        // Fit view 1 back to ordinary so `key1` moves to the cold cache.
        resize(&mut k, 1, (1000., 250.));
        place(&mut i, &k, &[1, 2, 3], stage);
        while deliver(&g, &i) {
            i.poll();
        }
        paint(&mut i, &k, &[1, 2, 3], stage);
        assert!(!i.has_parts());
        // Zoom both 1 and 2 in one step: view 1 takes cached `key1` immediately,
        // and uncached view 2 must fit in the live remaining unheld bytes.
        resize(&mut k, 1, (4000., 1000.));
        resize(&mut k, 2, (4000., 1000.));
        place(&mut i, &k, &[1, 2, 3], stage);
        assert_eq!(
            i.views[&1].sharp.held.as_ref().map(RasterLease::key),
            Some(key1)
        );
        let unheld_after_v1 = i.backend.session.unheld_bytes();
        let v2_peak = v1_peak;
        assert!(
            unheld_after_v1 >= v2_peak && unheld_after_v1.saturating_sub(v1_peak) < v2_peak,
            "test must fail if view 1's taken part is double-charged: unheld={unheld_after_v1} v1={v1_peak} v2={v2_peak}"
        );
        assert!(
            i.views[&2].sharp.asked.is_some(),
            "view 2 must not be blocked by double-counting view 1's immediately taken part"
        );
    }
}

#[test]
fn a_cover_picture_in_a_fully_visible_box_is_drawn_sharp_where_it_shows() {
    let mut i = Images::with_assets(assets(vec![], png_4000()));
    i.fit(WIDE, 1.);
    let mut k = tree(&[(1, "photo.png", WIDE)]);
    let mut patch = StyleProps::default().with_rows(|r| {
        r.object_fit = exact_kernel::ObjectFit::Cover;
    });
    patch.mask.set(Sid::ObjectFit);
    apply(
        &mut k,
        &[Op::SetStyle {
            id: 1,
            patch: Box::new(patch),
        }],
    );
    lay_out(&mut k);
    settle(&mut i, &k, &[1], WIDE);
    let bm = &i.bitmaps[&1];
    assert!(
        !bm.crop().whole() && bm.width() == 3424 && i.shows_part(),
        "expected 3424-wide cover crop, got {}x{} whole={}",
        bm.width(),
        bm.height(),
        bm.crop().whole()
    );
    // An unclipped `contain` picture in a fully visible box (including
    // non-power-of-two dimensions where `nw * (w / nw)` rounds) stays ordinary.
    let mut contain = StyleProps::default().with_rows(|r| {
        r.object_fit = exact_kernel::ObjectFit::Contain;
    });
    contain.mask.set(Sid::ObjectFit);
    apply(
        &mut k,
        &[Op::SetStyle {
            id: 1,
            patch: Box::new(contain),
        }],
    );
    resize(&mut k, 1, (2401., 1801.));
    settle(&mut i, &k, &[1], (2401., 1801.));
    assert!(i.bitmaps[&1].crop().whole() && i.bitmaps[&1].width() == 2048 && !i.has_parts());
}

#[test]
fn an_optional_whole_decode_above_ordinary_cap_is_not_pinned_by_an_ordinary_view() {
    let (g, _w, mut i) = iso(assets(vec![], stub_png(4000, 3000)));
    i.backend.session.set_budget(64 * 1024 * 1024);
    let stage = (2799., 2100.);
    let mut k = tree(&[
        (1, "photo.png", (1600., 1200.)),
        (2, "photo.png", (2048., 1536.)),
    ]);
    // View 1 starts fitted (ordinary 1664×1248), then zooms to 2800×2100 where
    // the pan margin reaches every edge: its optional decode is whole 2800×2100.
    place(&mut i, &k, &[1], stage);
    assert!(i.backend.prepare());
    place(&mut i, &k, &[1], stage);
    assert!(deliver(&g, &i));
    i.poll();
    assert_eq!(
        i.views[&1].lease.as_ref().unwrap().key().pixels,
        px(1664, 1248)
    );
    resize(&mut k, 1, (2800., 2100.));
    for _ in 0..4 {
        place(&mut i, &k, &[1], stage);
        deliver(&g, &i);
        paint(&mut i, &k, &[1], stage);
    }
    let opt = i.views[&1]
        .sharp
        .held
        .as_ref()
        .expect("optional whole part")
        .key();
    assert!(opt.crop.whole() && opt.pixels == px(2800, 2100));
    // View 2 opens at ordinary 2048×1536: must not pin the optional whole decode.
    place(&mut i, &k, &[1, 2], stage);
    while deliver(&g, &i) {
        i.poll();
    }
    let ord2 = i.views[&2].lease.as_ref().expect("view 2 ordinary").key();
    assert_eq!(
        ord2.pixels,
        px(2048, 1536),
        "ordinary view pinned oversized optional whole decode"
    );
    place(&mut i, &k, &[2], stage);
    assert!(!i.has_parts());
    assert_eq!(i.stats().pinned_bytes, 2048 * 1536 * 4);
    // An ordinary whole decode above 2,048 px (such as Android's DCT-snapped
    // 2200×1650 for a 4400×3300 JPEG) remains reusable by another ordinary view.
    let (g2, _w2, mut i2) = iso(assets(vec![], stub_png(4400, 3300)));
    let k2 = tree(&[(1, "big.png", (2048., 1536.))]);
    place(&mut i2, &k2, &[1], stage);
    assert!(i2.backend.prepare());
    let src = i2.views[&1].source_id.as_ref().unwrap().id;
    let Prepared::Ready(h) = i2.backend.prepared(src).unwrap() else {
        panic!("header");
    };
    let snapped = DecodePlan::new(h, (2200, 1650)).unwrap();
    let req = i2
        .backend
        .session
        .request(Demand {
            view: ViewKey {
                view: 99,
                generation: i2.generation,
            },
            key: RasterKey {
                source: src,
                generation: i2.generation,
                pixels: snapped.pixels,
                variant: snapped.storage(),
                crop: snapped.crop,
            },
            metadata: h.metadata,
            cost: snapped.cost,
            priority: Priority::Visible,
            rank: 1,
        })
        .unwrap();
    assert!(deliver(&g2, &i2));
    let _lease = i2.backend.session.take_ready(req).unwrap();
    assert_eq!(
        sizing::covering(
            &i2.backend.session,
            src,
            i2.generation,
            snapped.storage(),
            px(1920, 1440),
        ),
        Some(px(2200, 1650)),
        "ordinary >2048 px decode must remain reusable by ordinary covering"
    );
}

#[test]
fn take_part_keeps_queued_and_decoding_parts_and_takes_ready_ones_directly() {
    let (g, _w, mut i) = iso(assets(vec![], stub_png(4000, 3000)));
    let k = tree(&[(1, "photo.png", (6400., 4800.))]);
    place(&mut i, &k, &[1], STAGE);
    assert!(i.backend.prepare());
    place(&mut i, &k, &[1], STAGE);
    assert!(deliver(&g, &i));
    i.poll();
    assert!(i.views[&1].sharp.asked.is_some());
    i.take_part(1);
    assert!(i.views[&1].sharp.asked.is_some() && i.views[&1].sharp.held.is_none());
    let permit = g.next_decode().expect("part permit");
    i.take_part(1);
    assert!(i.views[&1].sharp.asked.is_some() && i.views[&1].sharp.held.is_none());
    let key = permit.key();
    assert!(complete(permit, &i));
    i.take_part(1);
    assert!(i.views[&1].sharp.asked.is_none());
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(key)
    );
}

#[test]
fn zooming_in_one_to_two_to_four_upgrades_to_natural_resolution() {
    // Both the smallest app (1600→3200→6400 on STAGE) and the issue's WIDE
    // window (1868→3736→7472) must upgrade from the 2× crop to 4,000 px at 4×.
    for (stage, s1, s2, s4, cut2) in [
        (STAGE, (1600., 1200.), (3200., 2400.), (6400., 4800.), 3200),
        (WIDE, (1868., 1401.), (3736., 2802.), (7472., 5604.), 3736),
    ] {
        let (g, _w, mut i) = iso(assets(vec![], stub_png(4000, 3000)));
        i.fit(stage, 1.);
        let mut k = tree(&[(1, "photo.png", s1)]);
        place(&mut i, &k, &[1], stage);
        assert!(i.backend.prepare());
        place(&mut i, &k, &[1], stage);
        assert!(deliver(&g, &i));
        i.poll();
        // 2×: lands at cut2.
        resize(&mut k, 1, s2);
        drawn_from_part(&g, &mut i, &k, &[1], stage);
        let k2 = i.views[&1].sharp.held.as_ref().unwrap().key();
        assert_eq!(cut(&k2), cut2);
        // 4×: must upgrade to natural 4,000 px while keeping the 2× crop usable.
        resize(&mut k, 1, s4);
        place(&mut i, &k, &[1], stage);
        assert_eq!(
            i.views[&1].sharp.held.as_ref().map(RasterLease::key),
            Some(k2)
        );
        assert_eq!(i.views[&1].sharp.asked.map(|a| cut(&a.key)), Some(4000));
        assert!(deliver(&g, &i));
        place(&mut i, &k, &[1], stage);
        paint(&mut i, &k, &[1], stage);
        let k4 = i.views[&1].sharp.held.as_ref().unwrap().key();
        assert_eq!(cut(&k4), 4000);
        // 8×: keeps natural 4,000 px without re-decoding.
        resize(&mut k, 1, (s4.0 * 2., s4.1 * 2.));
        place(&mut i, &k, &[1], stage);
        assert_eq!(
            i.views[&1].sharp.held.as_ref().map(RasterLease::key),
            Some(k4)
        );
        assert!(i.views[&1].sharp.asked.is_none());
    }
}

#[test]
fn a_late_pan_decode_keeps_a_held_part_that_still_covers_and_defers_while_stale() {
    let (g, _w, mut i) = iso(assets(vec![], stub_png(6000, 4500)));
    let mut k = tree(&[(1, "photo.png", (3200., 2400.))]);
    // Hold crop A at 3200 covering the left side (x in [0..0.5]).
    drawn_from_part(&g, &mut i, &k, &[1], STAGE);
    let crop_a = i.views[&1].sharp.held.as_ref().unwrap().key();
    assert_eq!(cut(&crop_a), 3200);
    // Zoom to 6400 (cut = 6000, past 1.25× of 3200) at x = -1400 (still inside crop A).
    resize(&mut k, 1, (6400., 4800.));
    place_at(&mut i, &k, &[1], STAGE, (-1400., 0.));
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(crop_a)
    );
    let crop_b = i.views[&1].sharp.asked.expect("crop B").key;
    assert_eq!(cut(&crop_b), 6000);
    assert!(crop_b.crop.x > 0, "crop B must not cover x=0");
    // Crop B finishes decoding, then we pan back to (0, 0) inside crop A and outside crop B.
    assert!(deliver(&g, &i));
    place_at(&mut i, &k, &[1], STAGE, (0., 0.));
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(crop_a),
        "late pan decode outside current pan must not discard covering held crop A"
    );
    i.show_parts(&k, &walk(&k, &[1], (0., 0.), true), STAGE, |_| false);
    assert!(i.shows_part(), "paint must still draw held crop A");
    i.frame_submitted();
    // Stale placement deferral: evict cold crop B, ask again, let it finish, sync with Stale.
    i.backend.session.trim();
    place_at(&mut i, &k, &[1], STAGE, (-1400., 0.));
    let crop_b2 = i.views[&1].sharp.asked.expect("crop B2").key;
    assert!(deliver(&g, &i));
    i.sync_placed(&k, &[1], 1., &|_, _| order::Placement {
        shown: order::Shown::Stale,
        ..order::Placement::from_visibility(true, true)
    });
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(crop_a),
        "stale placement must defer swapping crop B over held crop A"
    );
    assert!(
        !i.parts_pending(),
        "ready deferred part must not stall wait_images"
    );
    // Paint at (0, 0) keeps crop A; paint at (-1400, 0) promotes covering crop B2.
    i.show_parts(&k, &walk(&k, &[1], (0., 0.), true), STAGE, |_| false);
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(crop_a)
    );
    i.frame_submitted();
    i.show_parts(&k, &walk(&k, &[1], (-1400., 0.), true), STAGE, |_| false);
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(crop_b2)
    );
    assert!(i.shows_part());
}

#[test]
fn two_zoomed_views_share_a_source_resolution_part_under_tight_unheld_bytes() {
    let (g, _w, mut i) = iso(assets(vec![], stub_png(8000, 4000)));
    i.backend.session.set_budget(46 * 1024 * 1024);
    let corner = (4000., 2000.);
    let k = tree(&[
        (1, "big.png", (8000., 4000.)),
        (2, "big.png", (8000., 4000.)),
    ]);
    // View 1 decodes ordinary (8 MiB) + source-res 4000×2000 corner (~30.5 MiB) -> ~7.5 MiB unheld.
    drawn_from_part(&g, &mut i, &k, &[1], corner);
    let k1 = i.views[&1].sharp.held.as_ref().unwrap().key();
    assert_eq!(cut(&k1), 8000);
    assert!(
        i.backend.session.unheld_bytes() <= 8 * 1024 * 1024,
        "unheld={}",
        i.backend.session.unheld_bytes()
    );
    // View 2 opens on the exact same corner: must share view 1's 8000 crop at zero cost.
    for _ in 0..2 {
        place(&mut i, &k, &[1, 2], corner);
    }
    assert_eq!(
        i.views[&2].sharp.held.as_ref().map(RasterLease::key),
        Some(k1),
        "view 2 must share resident source-res crop instead of decoding a blurrier duplicate"
    );
    assert!(i.views[&2].sharp.asked.is_none() && g.next_decode().is_none());
}

#[test]
fn sharing_a_part_after_budget_shrink_skips_oversized_parts_without_permanent_refusal() {
    let (g, _w, mut i) = iso(assets(vec![], stub_png(6000, 4500)));
    i.backend.session.set_budget(64 * 1024 * 1024);
    let big_stage = (3600., 2400.);
    let k = tree(&[
        (1, "photo.png", (6000., 4500.)),
        (2, "photo.png", (6000., 4500.)),
    ]);
    drawn_from_part(&g, &mut i, &k, &[1], big_stage);
    let k1 = i.views[&1].sharp.held.as_ref().unwrap().key();
    let src = i.views[&1].source_id.as_ref().unwrap().id;
    let Prepared::Ready(h) = i.backend.prepared(src).unwrap() else {
        panic!("header");
    };
    assert!(DecodePlan::of_key(h, &k1).unwrap().peak_bytes() > SESSION_BYTES);
    // Window shrinks back to 32 MiB while view 1 keeps k1 pinned.
    // Two `place` calls attach view 2's source/ordinary lease and run step_part(2)
    // against view 1's > 32 MiB held crop.
    i.backend.session.set_budget(SESSION_BYTES);
    for _ in 0..2 {
        place(&mut i, &k, &[1, 2], STAGE);
    }
    assert!(
        i.views[&2].sharp.refused.is_none(),
        "oversized shared part must not permanently refuse parts for view 2"
    );
    // Once view 1 leaves, view 2 can still obtain its own fitting part.
    place(&mut i, &k, &[2], STAGE);
    paint(&mut i, &k, &[2], STAGE);
    place(&mut i, &k, &[2], STAGE);
    assert!(i.views[&2].sharp.asked.is_some() || i.views[&2].sharp.held.is_some());
}

#[test]
fn a_shown_picture_reclaims_a_held_part_before_cached_subscription_limit() {
    let sub = SUBSCRIPTIONS as ViewId;
    let named = vec![
        ("photo.png", stub_png(4000, 3000)),
        ("big.png", stub_png(1200, 1000)),
    ];
    let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
    // Warm "big.png" into the core's cold cache.
    let warm_k = tree(&[(9000, "big.png", (1200., 1000.))]);
    place(&mut i, &warm_k, &[9000], (1200., 1000.));
    assert!(i.backend.prepare());
    place(&mut i, &warm_k, &[9000], (1200., 1000.));
    assert!(deliver(&g, &i));
    i.poll();
    let big_src = i.views[&9000].source_id.clone().unwrap();
    let mut pictures = vec![(1, "photo.png", (6400., 4800.))];
    pictures.extend((2..sub).map(|id| (id, "t.png", (8., 8.))));
    pictures.push((sub, "big.png", (1200., 1000.)));
    let k = tree(&pictures);
    // Pictures 1 to 1,023 and picture 1's part hold every subscription.
    let live: Vec<_> = (1..sub).collect();
    i.frame_submitted();
    place(&mut i, &k, &live, STAGE);
    while i.backend.prepare() {}
    for _ in 0..4 {
        place(&mut i, &k, &live, STAGE);
        while deliver(&g, &i) {}
        i.poll();
    }
    paint(&mut i, &k, &[1], STAGE);
    assert!(i.has_parts() && i.stats().subscriptions == SUBSCRIPTIONS);
    let shown = RevealWalk {
        pictures: vec![VisiblePicture {
            id: sub,
            rect: (0., 0., 1200., 1000.),
            clip: None,
            on_screen: true,
            rank: 1,
            zoom: 1.,
            on_pixel_grid: true,
        }],
    };
    i.prepare_reveal_before_paint(&k, &shown, 1.);
    i.views.get_mut(&sub).unwrap().source_id = Some(big_src);
    i.prepare_reveal_before_paint(&k, &shown, 1.);
    assert!(
        i.bitmaps.contains_key(&sub),
        "a shown picture must reclaim the part and take the cached pixels"
    );
}

/// Minimal baseline JPEG header of `w`×`h` (25 bytes), carrying the full Linux
/// JPEG scratch charge without spending test time encoding pixels.
fn stub_jpeg(w: u16, h: u16) -> Arc<[u8]> {
    let mut b =
        *b"\xff\xd8\xff\xc0\0\x0b\x08\0\0\0\0\x01\x01\x11\0\xff\xda\0\x08\x01\x01\0\0\x3f\0";
    b[7..9].copy_from_slice(&h.to_be_bytes());
    b[9..11].copy_from_slice(&w.to_be_bytes());
    Arc::from(b.as_slice())
}

#[test]
fn a_cold_cached_jpeg_part_is_reused_when_scratch_no_longer_fits() {
    let named = vec![
        ("photo.jpg", stub_jpeg(4000, 3000)),
        ("whole.jpg", stub_jpeg(3000, 2000)),
        ("pad1.png", stub_png(2048, 1536)),
        ("pad2.png", stub_png(2048, 1536)),
        ("pad3.png", stub_png(2048, 1536)),
        ("pad4.png", stub_png(2048, 1536)),
    ];
    let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
    let generous = 256 * 1024 * 1024;
    i.backend.session.set_budget(generous);
    let mut k = tree(&[
        (1, "photo.jpg", (6400., 4800.)),
        (2, "pad1.png", (2048., 1536.)),
        (3, "pad2.png", (2048., 1536.)),
        (4, "whole.jpg", (3000., 2000.)),
        (5, "whole.jpg", (2048., 1366.)),
        (6, "pad3.png", (2048., 1536.)),
        (7, "pad4.png", (2048., 1536.)),
    ]);
    let pad_ids = [2, 3, 6, 7];
    // 1. Decode region A of 4000×3000 JPEG at (0, 0).
    drawn_from_part(&g, &mut i, &k, &[1], STAGE);
    let crop_a = i.views[&1].sharp.held.as_ref().unwrap().key();
    assert_eq!(cut(&crop_a), 4000);
    let src = i.views[&1].source_id.as_ref().unwrap().id;
    let Prepared::Ready(h) = i.backend.prepared(src).unwrap() else {
        panic!("jpeg header");
    };
    let plan_a = DecodePlan::of_key(h, &crop_a).unwrap();
    let (out_a, peak_a) = (plan_a.output_bytes(), plan_a.peak_bytes());
    assert!(peak_a > out_a);
    let target_unheld_a = out_a + (peak_a - out_a) / 2;
    // Pin pads while crop_a is still pinned so tightening budget never trims crop_a,
    // and unheld lands strictly between crop output and host scratch peak on every OS.
    let mut active_a = vec![1];
    for pad in pad_ids {
        if i.stats().pinned_bytes.saturating_sub(out_a) + target_unheld_a
            >= peak_a.max(SESSION_BYTES)
        {
            break;
        }
        active_a.push(pad);
        place(&mut i, &k, &active_a, STAGE);
        while i.backend.prepare() {}
        for _ in 0..4 {
            place(&mut i, &k, &active_a, STAGE);
            while deliver(&g, &i) {}
        }
    }
    let tight_budget_a = i.stats().pinned_bytes - out_a + target_unheld_a;
    assert!(tight_budget_a >= peak_a.max(SESSION_BYTES));
    i.backend.session.set_budget(tight_budget_a);
    // Shrink to 1× so crop_a moves to the cold cache.
    resize(&mut k, 1, (1280., 960.));
    place(&mut i, &k, &active_a, STAGE);
    paint(&mut i, &k, &active_a, STAGE);
    assert!(!i.has_parts() && i.stats().cold_bytes >= out_a);
    let unheld = i.backend.session.unheld_bytes();
    assert!(
        unheld < peak_a && unheld >= out_a,
        "unheld={unheld} peak={peak_a} out={out_a}"
    );
    // Zoom/pan back to region A: cold crop_a must be reused without decoding.
    resize(&mut k, 1, (6400., 4800.));
    place(&mut i, &k, &active_a, STAGE);
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(crop_a),
        "cold cached JPEG part must be reused when scratch no longer fits"
    );
    assert!(
        g.next_decode().is_none(),
        "cold reuse must not queue a decode"
    );
    // 2. Also verify a cold optional whole decode preserves `optional = true` on reuse.
    i.backend.session.set_budget(generous);
    let stage_w = (2600., 1800.);
    place(&mut i, &k, &[4], stage_w);
    while i.backend.prepare() {}
    for _ in 0..4 {
        place(&mut i, &k, &[4], stage_w);
        while deliver(&g, &i) {}
        paint(&mut i, &k, &[4], stage_w);
    }
    let whole_opt = i.views[&4]
        .sharp
        .held
        .as_ref()
        .expect("optional whole")
        .key();
    assert!(whole_opt.crop.whole() && cut(&whole_opt) == 3000);
    let src_w = i.views[&4].source_id.as_ref().unwrap().id;
    let Prepared::Ready(h_w) = i.backend.prepared(src_w).unwrap() else {
        panic!("whole jpeg header");
    };
    let plan_w = DecodePlan::of_key(h_w, &whole_opt).unwrap();
    let (out_w, peak_w) = (plan_w.output_bytes(), plan_w.peak_bytes());
    assert!(peak_w > out_w);
    let target_unheld_w = out_w + (peak_w - out_w) / 2;
    let mut active_w = vec![4];
    for pad in pad_ids {
        if i.stats().pinned_bytes.saturating_sub(out_w) + target_unheld_w
            >= peak_w.max(SESSION_BYTES)
        {
            break;
        }
        active_w.push(pad);
        place(&mut i, &k, &active_w, stage_w);
        while i.backend.prepare() {}
        for _ in 0..4 {
            place(&mut i, &k, &active_w, stage_w);
            while deliver(&g, &i) {}
        }
    }
    let tight_budget_w = i.stats().pinned_bytes - out_w + target_unheld_w;
    assert!(tight_budget_w >= peak_w.max(SESSION_BYTES));
    i.backend.session.set_budget(tight_budget_w);
    // Drop whole_opt to cold with unheld strictly between output and peak, then reuse it.
    resize(&mut k, 4, (1200., 800.));
    place(&mut i, &k, &active_w, stage_w);
    paint(&mut i, &k, &active_w, stage_w);
    let unheld_w = i.backend.session.unheld_bytes();
    assert!(
        unheld_w < peak_w && unheld_w >= out_w,
        "unheld={unheld_w} peak={peak_w} out={out_w}"
    );
    resize(&mut k, 4, (3000., 2000.));
    place(&mut i, &k, &active_w, stage_w);
    assert_eq!(
        i.views[&4].sharp.held.as_ref().map(RasterLease::key),
        Some(whole_opt),
        "cold optional whole decode must be reused"
    );
    assert!(g.next_decode().is_none());
    // Ordinary view 5 must still NOT pin whole_opt via `covering`.
    active_w.push(5);
    place(&mut i, &k, &active_w, stage_w);
    let v5_key = i.views[&5].requested_demand.expect("v5 demand").key;
    assert_ne!(
        v5_key, whole_opt,
        "reusing a cold optional whole decode must preserve its optional flag"
    );
}

#[test]
fn a_view_holding_a_3200_part_upgrades_to_another_views_4000_part_under_tight_headroom() {
    let named = vec![
        ("photo.png", stub_png(4000, 3000)),
        ("pad.png", stub_png(1664, 1408)),
    ];
    let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
    let mut k = tree(&[
        (1, "photo.png", (3200., 2400.)),
        (2, "photo.png", (6400., 4800.)),
        (3, "photo.png", (3200., 2400.)),
        (4, "pad.png", (1664., 1408.)),
    ]);
    // Views 1 and 3 share a 3,200 px crop (`held_bytes == 0` when view 1 upgrades);
    // View 2 holds a covering 4,000 px crop.
    drawn_from_part(&g, &mut i, &k, &[1], STAGE);
    let k1 = i.views[&1].sharp.held.as_ref().unwrap().key();
    assert_eq!(cut(&k1), 3200);
    for _ in 0..4 {
        place(&mut i, &k, &[1, 2, 3], STAGE);
        while deliver(&g, &i) {}
        paint(&mut i, &k, &[1, 2, 3], STAGE);
    }
    let k2 = i.views[&2].sharp.held.as_ref().unwrap().key();
    assert_eq!(cut(&k2), 4000);
    assert_eq!(
        i.views[&3].sharp.held.as_ref().map(RasterLease::key),
        Some(k1)
    );
    // Pin `pad.png` (~9 MiB) so `unheld_bytes` alone cannot fit a fresh 4,000 px
    // decode (`exact == false` from `fitted`), while `k2` stays within `SESSION_BYTES`.
    place(&mut i, &k, &[1, 2, 3, 4], STAGE);
    while i.backend.prepare() {}
    for _ in 0..4 {
        place(&mut i, &k, &[1, 2, 3, 4], STAGE);
        while deliver(&g, &i) {}
    }
    assert!(i.views[&4].lease.is_some());
    let src = i.views[&2].source_id.as_ref().unwrap().id;
    let Prepared::Ready(h) = i.backend.prepared(src).unwrap() else {
        panic!("header");
    };
    let k2_peak = DecodePlan::of_key(h, &k2).unwrap().peak_bytes();
    let unheld = i.backend.session.unheld_bytes();
    assert!(unheld < k2_peak, "unheld={unheld} k2_peak={k2_peak}");
    // Zoom View 1 to natural resolution (6400×4800): `fitted` cannot reach 4,000 px,
    // so View 1 must still upgrade to View 2's resident 4,000 px crop.
    resize(&mut k, 1, (6400., 4800.));
    place(&mut i, &k, &[1, 2, 3, 4], STAGE);
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(k2),
        "view holding 3,200 px crop must upgrade to another view's 4,000 px crop at natural zoom"
    );
    assert!(g.next_decode().is_none());
}

#[test]
fn ordinary_budget_waiters_reclaim_parts_at_most_once_per_poll() {
    let sub = SUBSCRIPTIONS as ViewId;
    let named = vec![
        ("hold1.png", stub_png(2048, 1536)),
        ("hold2.png", stub_png(2048, 1536)),
        ("hold3.png", stub_png(1024, 1024)),
        ("wait.png", stub_png(2048, 1024)),
    ];
    let (g, _w, mut i) = iso(assets(named, stub_png(8, 8)));
    // 32 MiB budget: hold1 + hold2 + hold3 pin 28 MiB, leaving 4 MiB so all 1,021
    // `wait.png` views (8 MiB+ peak) park on `WaitingBudget`.
    let mut pics = vec![
        (1, "hold1.png", (2048., 1536.)),
        (2, "hold2.png", (2048., 1536.)),
        (3, "hold3.png", (1024., 1024.)),
    ];
    pics.extend((4..=sub).map(|id| (id, "wait.png", (2048., 1024.))));
    let k = tree(&pics);
    let live: Vec<_> = (1..=sub).collect();
    place(&mut i, &k, &[1, 2, 3], (2048., 1536.));
    while i.backend.prepare() {}
    for _ in 0..4 {
        place(&mut i, &k, &[1, 2, 3], (2048., 1536.));
        while deliver(&g, &i) {}
    }
    assert!(i.backend.session.unheld_bytes() <= 4 * 1024 * 1024);
    // Subscribe all 1,021 remaining views to `wait.png` and park it on WaitingBudget.
    place(&mut i, &k, &live, (2048., 1536.));
    while i.backend.prepare() {}
    place(&mut i, &k, &live, (2048., 1536.));
    assert!(g.next_decode().is_none());
    let wait_req = i.views[&4].request.expect("wait req").0;
    assert_eq!(
        i.backend.session.status(wait_req),
        Some(Status::WaitingBudget)
    );
    i.reveal.part_reclaim_scans = 0;
    i.poll();
    assert_eq!(
        i.reveal.part_reclaim_scans, 1,
        "ordinary budget waiters must trigger part reclamation at most once per poll pass"
    );
}

#[test]
fn a_dropped_unusable_part_does_not_suppress_a_snapped_replacement() {
    let (g, _w, mut i) = iso(assets(vec![], stub_jpeg(5600, 3000)));
    i.set_max_part_side(4096);
    let mut k = tree(&[(1, "photo.jpg", (2700., 3000.))]);
    let cover = || {
        let mut s = StyleProps::default().with_rows(|r| {
            r.object_fit = exact_kernel::ObjectFit::Cover;
        });
        s.mask.set(Sid::ObjectFit);
        Box::new(s)
    };
    apply(
        &mut k,
        &[Op::SetStyle {
            id: 1,
            patch: cover(),
        }],
    );
    lay_out(&mut k);
    let box_stage = (2700., 3000.);
    // Prepare header and enable Android power-of-two DCT snapping.
    place(&mut i, &k, &[1], box_stage);
    while i.backend.prepare() {}
    let src = i.views[&1].source_id.as_ref().unwrap().id;
    i.backend.force_snap_header(src);
    let Prepared::Ready(h) = i.backend.prepared(src).unwrap() else {
        panic!("jpeg header");
    };
    let full_peak = DecodePlan::new(h, (5600, 3000)).unwrap().peak_bytes();
    // Leave room for the ordinary decode plus the host's computed peak on every OS.
    i.backend
        .session
        .set_budget(full_peak.saturating_add(64 * 1024 * 1024));
    // Decode ordinary + 5,600-cut part, leaving `v.sharp.drawn == false`.
    for _ in 0..4 {
        place(&mut i, &k, &[1], box_stage);
        while deliver(&g, &i) {}
    }
    let held = i.views[&1]
        .sharp
        .held
        .as_ref()
        .expect("5600-cut part")
        .key();
    assert_eq!(cut(&held), 5600);
    assert!(!i.views[&1].sharp.drawn);
    // Resize to 1800×1446 (`drawn_long = 2700`, `2700*2 < 5600` -> unusable; Android
    // DCT snap picks `target = 2800`, where `2800*2 >= 5600` would match the dropped key).
    resize(&mut k, 1, (1800., 1446.));
    place(&mut i, &k, &[1], box_stage);
    assert!(i.views[&1].sharp.held.is_none());
    let asked = i.views[&1]
        .sharp
        .asked
        .expect("dropped unusable part must ask for snapped 2,800-cut replacement");
    assert_eq!(cut(&asked.key), 2800);
    // Resize also recuts the ordinary `object-fit: cover` crop ahead of the part.
    assert!(deliver(&g, &i));
    while deliver(&g, &i) {}
    place(&mut i, &k, &[1], box_stage);
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(|l| cut(&l.key())),
        Some(2800)
    );
}

#[test]
fn a_cold_cached_jpeg_crop_is_reused_after_shrinking_budget_below_original_scratch() {
    let (g, _w, mut i) = iso(assets(
        vec![("photo.jpg", stub_jpeg(4000, 3000))],
        stub_png(8, 8),
    ));
    i.backend.session.set_budget(128 * 1024 * 1024);
    let mut k = tree(&[(1, "photo.jpg", (6400., 4800.))]);
    // Decode a 4,000-cut JPEG crop in a large window while held.
    drawn_from_part(&g, &mut i, &k, &[1], STAGE);
    let crop_a = i.views[&1].sharp.held.as_ref().unwrap().key();
    assert_eq!(cut(&crop_a), 4000);
    let src = i.views[&1].source_id.as_ref().unwrap().id;
    let Prepared::Ready(h) = i.backend.prepared(src).unwrap() else {
        panic!("jpeg header");
    };
    let plan_a = DecodePlan::of_key(h, &crop_a).unwrap();
    let out_a = plan_a.output_bytes();
    assert!(out_a < SESSION_BYTES);
    // Shrink session to 32 MiB while crop_a is held (below original JPEG full-frame scratch on Linux/macOS).
    i.backend.session.set_budget(SESSION_BYTES);
    // Pan/zoom away so crop_a moves to the cold cache (resident output fits easily in 32 MiB).
    resize(&mut k, 1, (1280., 960.));
    place(&mut i, &k, &[1], STAGE);
    paint(&mut i, &k, &[1], STAGE);
    assert!(!i.has_parts() && i.stats().cold_bytes >= out_a);
    // Return to the same region: resident cold crop_a must be reused without decoding.
    resize(&mut k, 1, (6400., 4800.));
    place(&mut i, &k, &[1], STAGE);
    assert_eq!(
        i.views[&1].sharp.held.as_ref().map(RasterLease::key),
        Some(crop_a),
        "cold cached JPEG crop must be reused after shrinking budget below original scratch"
    );
    assert!(g.next_decode().is_none());
}
