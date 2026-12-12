use super::*;

#[test]
fn reader_under_marks_a_touch_a_second_finger_may_pair_on_a_transform() {
    // The claims are the drag's own; what a pair does is exact2's to decide (`note_pair`).
    for (touch_action, claims) in [
        ("pan-y", PanSet::X),
        ("pan-x pan-y", PanSet::NONE),
        ("pan-right pan-y", PanSet::LEFT),
        ("none", PanSet::ALL),
    ] {
        let src = format!(
            r#"component App
  state n = 0
  action geom(w: number, h: number, pw: number, ph: number)
    n = n
  action release(x: number, y: number, s: number, vx: number, vy: number, vs: number)
    n = n
  view
    scroll width=400 height=400
      box width=400 height=240 overflow="hidden" box-sizing="border-box"
        box id="card" width="100%" height="100%" box-sizing="border-box" translate="0px 0px" scale=1
          box transformDragFor="card" transformgeometry=geom transformrelease=release touch-action="{touch_action}" width=400 height=240
      box height=600
"#
        );
        let mut p = boot(&src);
        let w = p.reader_under(400., 240., 2.);
        assert_eq!(
            w[0],
            UNDER_PINCHES | i32::from(claims.bits()),
            "touch-action={touch_action}"
        );
        // Nothing follows the one scroller's words.
        assert_eq!(w.len(), 3 + 11, "touch-action={touch_action}");
    }

    let mut swipe = boot(
        r#"component App
  state n = 0
  action archive
    n = n + 1
  view
    scroll width=400 height=400
      box swipe=archive swipe-follow="left" width=400 height=120
      box height=600
"#,
    );
    let w = swipe.reader_under(200., 60., 1.);
    assert_eq!(w[0] & UNDER_PINCHES, 0);
}

#[test]
fn swipe_candidate_yields_horizontal_claim_inside_gesture_edge() {
    // Sub-case A: directional touch-action ("pan-left pan-y") keeps only RIGHT (finger left)
    // and leaves LEFT (finger right) free; Candidate::Swipe holds RIGHT hard outside the edge
    // and drops its exclusive claim inside the edge, leaving CSS touch_kept yieldable.
    let mut directional = boot(
        r#"component App
  state count = 0
  action archive
    count = count + 1
  view
    column width=400 height=400
      box testId="row" swipe=archive swipe-follow="left" touch-action="pan-left pan-y" width=400 height=80
"#,
    );
    assert!(directional
        .set_window(Window {
            size: (400., 400.),
            gestures: [0., 12., 0., 12.],
            ..Window::default()
        })
        .is_none());
    settle(&mut directional);
    let center = directional.scrollers_at(200., 40.);
    assert_eq!(center.claims, PanSet::RIGHT);
    assert_eq!(center.hard_claims, PanSet::RIGHT);
    assert_eq!(
        directional.reader_under(400., 80., 2.)[0],
        i32::from(PanSet::RIGHT.bits())
    );
    // Exact boundary check: at < gestures[3] (12) or at >= size.0 - gestures[1] (388) yields.
    for claimed_x in [12., 387.9] {
        let inside = directional.scrollers_at(claimed_x, 40.);
        assert_eq!(inside.claims, PanSet::RIGHT, "claimed x={claimed_x}");
        assert_eq!(inside.hard_claims, PanSet::RIGHT, "claimed x={claimed_x}");
    }
    for edge_x in [5., 11.9, 388., 392.] {
        let edge = directional.scrollers_at(edge_x, 40.);
        assert_eq!(edge.claims, PanSet::RIGHT, "directional edge x={edge_x}");
        assert_eq!(
            edge.hard_claims,
            PanSet::NONE,
            "directional edge x={edge_x}"
        );
        assert_eq!(
            directional.reader_under(edge_x * 2., 80., 2.)[0],
            i32::from(PanSet::RIGHT.bits())
                | (i32::from(PanSet::RIGHT.bits()) << UNDER_YIELD_SHIFT),
            "directional wire flags at scale=2 x={edge_x}"
        );
    }

    // Sub-case B: touch-action="pan-y" keeps both X directions as soft CSS touch_kept claims,
    // while Candidate::Swipe yields its exclusive (hard) claim inside the system gesture edges.
    let mut pan_y = boot(
        r#"component App
  state count = 0
  action archive
    count = count + 1
  view
    column width=400 height=400
      box testId="row" swipe=archive swipe-follow="left" touch-action="pan-y" width=400 height=80
"#,
    );
    assert!(pan_y
        .set_window(Window {
            size: (400., 400.),
            gestures: [0., 12., 0., 12.],
            ..Window::default()
        })
        .is_none());
    settle(&mut pan_y);
    let center = pan_y.scrollers_at(200., 40.);
    assert_eq!(center.claims, PanSet::X);
    assert_eq!(center.hard_claims, PanSet::X);
    assert_eq!(
        pan_y.reader_under(400., 80., 2.)[0],
        i32::from(PanSet::X.bits())
    );
    for edge_x in [5., 11.9, 388., 392.] {
        let edge = pan_y.scrollers_at(edge_x, 40.);
        assert_eq!(edge.claims, PanSet::X, "pan-y edge x={edge_x}");
        assert_eq!(edge.hard_claims, PanSet::NONE, "pan-y edge x={edge_x}");
        assert_eq!(
            pan_y.reader_under(edge_x * 2., 80., 2.)[0],
            i32::from(PanSet::X.bits()) | (i32::from(PanSet::X.bits()) << UNDER_YIELD_SHIFT),
            "pan-y wire flags at scale=2 x={edge_x}"
        );
    }
}

#[test]
fn ancestor_pan_cannot_claim_past_the_scroll_boundary() {
    let source = r#"component App
  state seen = 0
  action drag(x: number, y: number)
    seen = seen + 1
  view
    column pan=drag touch-action="pan-left pan-up" width=400 height=400
      scroll width=400 height=300
        box width=400 height=600
"#;
    for (overflow, claims) in [
        ("", PanSet::NONE),
        (" overflow-x=\"hidden\"", PanSet::RIGHT),
    ] {
        let mut p =
            boot(&source.replace("scroll width=400", &format!("scroll{overflow} width=400")));
        let under = p.scrollers_at(100., 100.);
        assert!(under.chain.iter().any(|s| s.axes.1 && !s.axes.0));
        assert_eq!(under.claims, claims);
    }
}

#[test]
fn transformed_scroller_emits_local_port_matrix_and_clip_and_clears_when_upright() {
    let source = r#"component App
  state mode = 0
  action skew
    mode = 1
  action rotate
    mode = 2
  action upright
    mode = 0
  view
    box width=300 height=300 overflow="hidden"
      scroll testId="sc" position="absolute" left=20 top=20 width=100 height=160 transform-origin="0 0" transform=(mode == 1 ? "skewX(45deg)" : mode == 2 ? "rotate(10deg)" : "none")
        box width=100 height=400
      button testId="skew" press=skew
        text "S"
      button testId="rot" press=rotate
        text "R"
      button testId="up" press=upright
        text "U"
"#;
    let mut p = boot(source);
    let sc = id(&p, "sc");
    let scale = 2.0_f32;
    let decode_tf = |words: &[i32]| -> Option<[f32; TRANSFORM_WORDS]> {
        let s = statements(words).find(|s| s[0] as ViewId == sc)?;
        if s[1] & TRANSFORM == 0 {
            return None;
        }
        let start = s.len() - TRANSFORM_WORDS;
        let mut out = [0.0_f32; TRANSFORM_WORDS];
        for (dst, &w) in out.iter_mut().zip(&s[start..]) {
            *dst = f32::from_bits(w as u32);
        }
        Some(out)
    };

    // Upright scroller emits no TRANSFORM record.
    p.reader_under(60. * scale, 60. * scale, scale);
    let initial = p.reader_scrollers(&[], scale).unwrap();
    assert!(
        decode_tf(&initial).is_none(),
        "upright scroller stays compact"
    );

    // Skewed scroller (`skewX(45deg)` about local (0, 0) at (20, 20), clipped to 300×300).
    let click = |p: &mut Presenter<()>, name: &str| {
        let k = id(p, name);
        assert!(p
            .host
            .dispatch_at(k, exact_runner::Event::Press, 0.)
            .is_none());
        p.after_commit();
        let _ = p.frame();
    };
    click(&mut p, "skew");
    let skewed = p.reader_scrollers(&[], scale).expect("transform statement");
    let tf = decode_tf(&skewed).expect("skewed TRANSFORM record");
    // [localW, localH, sx, kx, ox, ky, sy, oy, clipX, clipY, clipW, clipH]
    assert!(
        (tf[0] - 200.0).abs() < 1e-3 && (tf[1] - 320.0).abs() < 1e-3,
        "local size: {tf:?}"
    );
    assert!(
        (tf[2] - 1.0).abs() < 1e-4 && (tf[3] - 1.0).abs() < 1e-4,
        "skewX(45deg) linear: {tf:?}"
    );
    assert!(
        (tf[4] - 40.0).abs() < 1e-3 && (tf[7] - 40.0).abs() < 1e-3,
        "origin px: {tf:?}"
    );
    assert!(
        tf[5].abs() < 1e-4 && (tf[6] - 1.0).abs() < 1e-4,
        "skewX(45deg) row2: {tf:?}"
    );
    assert!(
        (tf[8] - 0.0).abs() < 1e-3
            && (tf[9] - 0.0).abs() < 1e-3
            && (tf[10] - 600.0).abs() < 1e-3
            && (tf[11] - 600.0).abs() < 1e-3,
        "viewport clip px: {tf:?}"
    );
    assert_eq!(
        p.reader_scrollers(&[], scale),
        None,
        "unchanged transform does not re-emit"
    );

    // Rotated scroller (`rotate(10deg)`).
    click(&mut p, "rot");
    let rotated = p.reader_scrollers(&[], scale).expect("rotated statement");
    let rtf = decode_tf(&rotated).expect("rotated TRANSFORM record");
    let (s10, c10) = 10.0_f32.to_radians().sin_cos();
    assert!(
        (rtf[2] - c10).abs() < 1e-4 && (rtf[3] + s10).abs() < 1e-4,
        "rotate row1: {rtf:?}"
    );
    assert!(
        (rtf[5] - s10).abs() < 1e-4 && (rtf[6] - c10).abs() < 1e-4,
        "rotate row2: {rtf:?}"
    );

    // Returning upright emits a statement without TRANSFORM so the reader clears its animation matrix.
    click(&mut p, "up");
    let cleared = p
        .reader_scrollers(&[], scale)
        .expect("upright clear statement");
    assert!(
        decode_tf(&cleared).is_none(),
        "cleared TRANSFORM flag when upright again"
    );
}
