//! 3D rotation and parent `perspective` tests for transformed scrollable overflow.
use super::super::scroll_content::holding;
use super::super::*;

#[test]
fn perspective_projects_child_z_into_scroll_bounds() {
    let measure = |parent_rows: &[(StyleId, &'static str)],
                   child_rows: &[(StyleId, &'static str)]| {
        let mut sc = vec![
            (StyleId::PositionType, "relative"),
            (StyleId::Width, "100"),
            (StyleId::Height, "100"),
            (StyleId::OverflowX, "scroll"),
            (StyleId::OverflowY, "scroll"),
        ];
        sc.extend_from_slice(parent_rows);
        let mut k = holding(&sc, &[], [0.0; 4]);
        let mut ops = create([20]);
        ops.extend([children(3, &[20]), style(20, vec![], child_rows)]);
        k.apply(0, 2, &ops).unwrap();
        lay_out(&mut k);
        let scroller = k.arena.slot_of(3).unwrap();
        let b = k
            .transformed_overflow_bounds(k.arena.key(scroller), true)
            .unwrap();
        (
            b[2],
            b[3],
            k.scroll_max(scroller, true),
            k.scroll_max(scroller, false),
        )
    };

    // 50×50 child with `translate: 0 0 100px` and top-left `skewX(45deg)` under
    // `perspective: 200px; perspective-origin: 0 0`: (100, 50, 100) / (1 - 100/200) = (200, 100).
    let (w, h, mx, my) = measure(
        &[
            (StyleId::Perspective, "200px"),
            (StyleId::PerspectiveOrigin, "0 0"),
        ],
        &[
            (StyleId::Width, "50"),
            (StyleId::Height, "50"),
            (StyleId::TranslateZ, "100"),
            (StyleId::TransformOrigin, "0 0"),
            (StyleId::Transform, "skewX(45deg)"),
        ],
    );
    assert!(
        (w - 200.0).abs() < 0.05 && (h - 100.0).abs() < 0.05,
        "persp 200 origin 0 0: {w}x{h}"
    );
    assert!(
        (mx - 100.0).abs() < 0.05 && my.abs() < 0.05,
        "scroll_max: {mx}x{my}"
    );

    // At `perspective-origin: 50px 50px`, (100, 50, 100) projects to (50 + 50/0.5, 50) = (150, 50).
    let (w, h, _, _) = measure(
        &[
            (StyleId::Perspective, "200px"),
            (StyleId::PerspectiveOrigin, "50px 50px"),
        ],
        &[
            (StyleId::Width, "50"),
            (StyleId::Height, "50"),
            (StyleId::TranslateZ, "100"),
            (StyleId::TransformOrigin, "0 0"),
            (StyleId::Transform, "skewX(45deg)"),
        ],
    );
    assert!(
        (w - 150.0).abs() < 0.05 && (h - 100.0).abs() < 0.05,
        "persp 200 origin 50 50: {w}x{h}"
    );

    // At `perspective-origin: 0 0`, `tz = 200` (`w == 0`) stays within `[0, 100]` and
    // `tz = 250` (`w < 0`) inverts wholly before the scroll origin (both 100×100 in Chromium).
    for tz in ["200", "250"] {
        let (w, h, _, _) = measure(
            &[
                (StyleId::Perspective, "200px"),
                (StyleId::PerspectiveOrigin, "0 0"),
            ],
            &[
                (StyleId::Width, "50"),
                (StyleId::Height, "50"),
                (StyleId::TranslateZ, tz),
                (StyleId::TransformOrigin, "0 0"),
                (StyleId::Transform, "skewX(45deg)"),
            ],
        );
        assert!(
            (w - 100.0).abs() < 0.05 && (h - 100.0).abs() < 0.05,
            "tz={tz}: {w}x{h}"
        );
    }

    // `perspective` on a non-scrolling parent applies to its direct child, not a grandchild.
    let mut k = holding(
        &[
            (StyleId::Width, "100"),
            (StyleId::Height, "100"),
            (StyleId::OverflowX, "scroll"),
            (StyleId::OverflowY, "scroll"),
        ],
        &[],
        [0.0; 4],
    );
    let mut ops = create([20, 21]);
    ops.extend([
        children(3, &[20]),
        children(20, &[21]),
        style(
            20,
            vec![],
            &[
                (StyleId::Width, "100"),
                (StyleId::Height, "100"),
                (StyleId::Perspective, "200px"),
                (StyleId::PerspectiveOrigin, "0 0"),
            ],
        ),
        style(
            21,
            vec![],
            &[
                (StyleId::Width, "50"),
                (StyleId::Height, "50"),
                (StyleId::TranslateZ, "100"),
                (StyleId::TransformOrigin, "0 0"),
                (StyleId::Transform, "skewX(45deg)"),
            ],
        ),
    ]);
    k.apply(0, 2, &ops).unwrap();
    lay_out(&mut k);
    let scroller = k.arena.slot_of(3).unwrap();
    let b = k
        .transformed_overflow_bounds(k.arena.key(scroller), true)
        .unwrap();
    assert!(
        (b[2] - 200.0).abs() < 0.05 && (b[3] - 100.0).abs() < 0.05,
        "wrapper persp: {b:?}"
    );

    let mut k2 = holding(
        &[
            (StyleId::Width, "100"),
            (StyleId::Height, "100"),
            (StyleId::OverflowX, "scroll"),
            (StyleId::OverflowY, "scroll"),
            (StyleId::Perspective, "200px"),
            (StyleId::PerspectiveOrigin, "0 0"),
        ],
        &[],
        [0.0; 4],
    );
    let mut ops2 = create([20, 21]);
    ops2.extend([
        children(3, &[20]),
        children(20, &[21]),
        style(
            21,
            vec![],
            &[
                (StyleId::PositionType, "absolute"),
                (StyleId::Left, "0"),
                (StyleId::Top, "0"),
                (StyleId::Width, "50"),
                (StyleId::Height, "50"),
                (StyleId::TranslateZ, "100"),
                (StyleId::TransformOrigin, "0 0"),
                (StyleId::Transform, "skewX(45deg)"),
            ],
        ),
    ]);
    k2.apply(0, 2, &ops2).unwrap();
    lay_out(&mut k2);
    let scroller2 = k2.arena.slot_of(3).unwrap();
    let b2 = k2
        .transformed_overflow_bounds(k2.arena.key(scroller2), true)
        .unwrap();
    assert!(
        (b2[2] - 100.0).abs() < 0.05 && (b2[3] - 100.0).abs() < 0.05,
        "grandchild must not inherit perspective: {b2:?}"
    );

    // A non-origin scroller (at `(50, 50)`) with `perspective: 200px` and a child with
    // only `translate_z` goes through `transformed_overflow_bounds` and projects about
    // the scroller's own origin.
    let mut k3 = holding(
        &[
            (StyleId::PositionType, "absolute"),
            (StyleId::Left, "50"),
            (StyleId::Top, "50"),
            (StyleId::Width, "100"),
            (StyleId::Height, "100"),
            (StyleId::OverflowX, "scroll"),
            (StyleId::OverflowY, "scroll"),
            (StyleId::Perspective, "200px"),
            (StyleId::PerspectiveOrigin, "0 0"),
        ],
        &[],
        [0.0; 4],
    );
    let mut ops3 = create([20]);
    ops3.extend([
        children(3, &[20]),
        style(
            20,
            vec![],
            &[
                (StyleId::Width, "80"),
                (StyleId::Height, "50"),
                (StyleId::TranslateZ, "100"),
                (StyleId::TransformOrigin, "0 0"),
            ],
        ),
    ]);
    k3.apply(0, 2, &ops3).unwrap();
    lay_out(&mut k3);
    let scroller3 = k3.arena.slot_of(3).unwrap();
    let b3 = k3
        .transformed_overflow_bounds(k3.arena.key(scroller3), true)
        .expect("translate_z enters transformed_overflow_bounds");
    assert!(
        (b3[2] - 160.0).abs() < 0.05 && (b3[3] - 100.0).abs() < 0.05,
        "translate_z persp bounds at (50,50): {b3:?}"
    );
    let mx3 = k3.scroll_max(scroller3, true);
    assert!(
        (mx3 - 60.0).abs() < 0.05,
        "translate_z persp scroll_max at (50,50): {mx3}"
    );
    // Removing the `translate_z` node clears it from `translated_z`.
    k3.apply(0, 3, &[children(3, &[]), Op::DestroyView { id: 20 }])
        .unwrap();
    assert!(!k3.has_overflow_transform());
    assert!(!k3.has_transformed_descendant(k3.arena.key(scroller3)));

    // A direct child wrapper with only `translate_z` under a perspective scroller projects
    // its overflowing grandchild (50x50 wrapper holding 80x50 grandchild -> 160x100).
    let mut k4 = holding(
        &[
            (StyleId::Width, "100"),
            (StyleId::Height, "100"),
            (StyleId::OverflowX, "scroll"),
            (StyleId::OverflowY, "scroll"),
            (StyleId::Perspective, "200px"),
            (StyleId::PerspectiveOrigin, "0 0"),
        ],
        &[],
        [0.0; 4],
    );
    let mut ops4 = create([20, 21]);
    ops4.extend([
        children(3, &[20]),
        children(20, &[21]),
        style(
            20,
            vec![],
            &[
                (StyleId::Width, "50"),
                (StyleId::Height, "50"),
                (StyleId::TranslateZ, "100"),
                (StyleId::TransformOrigin, "0 0"),
            ],
        ),
        style(
            21,
            vec![],
            &[(StyleId::Width, "80"), (StyleId::Height, "50")],
        ),
    ]);
    k4.apply(0, 2, &ops4).unwrap();
    lay_out(&mut k4);
    let scroller4 = k4.arena.slot_of(3).unwrap();
    let b4 = k4
        .transformed_overflow_bounds(k4.arena.key(scroller4), true)
        .expect("translate_z wrapper enters transformed_overflow_bounds");
    assert!(
        (b4[2] - 160.0).abs() < 0.05 && (b4[3] - 100.0).abs() < 0.05,
        "translate_z wrapper grandchild bounds: {b4:?}"
    );
    let mx4 = k4.scroll_max(scroller4, true);
    assert!(
        (mx4 - 60.0).abs() < 0.05,
        "translate_z wrapper grandchild scroll_max: {mx4}"
    );
    // Clearing `translate_z` (in-place to 0) removes it from overflow-transform tracking.
    k4.apply(0, 3, &[style(20, vec![], &[(StyleId::TranslateZ, "0")])])
        .unwrap();
    lay_out(&mut k4);
    assert!(!k4.has_overflow_transform());
    assert!(k4
        .transformed_overflow_bounds(k4.arena.key(scroller4), true)
        .is_none());

    // Crossing the perspective eye plane projects the 4 corners directly (Chromium: 100×533).
    let (w, h, mx, my) = measure(
        &[
            (StyleId::Perspective, "100px"),
            (StyleId::PerspectiveOrigin, "0 0"),
        ],
        &[
            (StyleId::Width, "100"),
            (StyleId::Height, "100"),
            (StyleId::TransformOrigin, "0 0"),
            (StyleId::TranslateZ, "80"),
            (StyleId::RotateAxis, "y"),
            (StyleId::Rotate, "-45deg"),
            (StyleId::Transform, "skewX(1deg)"),
        ],
    );
    assert!(
        (w - 100.0).abs() < 0.05 && (h - 532.89).abs() < 0.1,
        "crossing eye plane: {w}x{h} (scroll_max {mx}x{my})"
    );
    // Exact `w == 0` on two corners (`tz == d`, `porigin: 50px 50px`, Chromium: 100×121).
    let (w0, h0, _, _) = measure(
        &[
            (StyleId::Perspective, "100px"),
            (StyleId::PerspectiveOrigin, "50px 50px"),
        ],
        &[
            (StyleId::Width, "100"),
            (StyleId::Height, "100"),
            (StyleId::TransformOrigin, "0 0"),
            (StyleId::TranslateZ, "100"),
            (StyleId::RotateAxis, "y"),
            (StyleId::Rotate, "45deg"),
        ],
    );
    assert!(
        (w0 - 100.0).abs() < 0.05 && (h0 - 120.71).abs() < 0.1,
        "w==0 corners: {w0}x{h0}"
    );
    // CSS Transforms 2 §4.1: subpixel `perspective` clamps to 1 px used distance
    // (`perspective: 0.5px` + `translateZ(0.5px)` + `skewX(45deg)` -> 400×200, matching Chromium).
    let (ws, hs, _, _) = measure(
        &[
            (StyleId::Perspective, "0.5px"),
            (StyleId::PerspectiveOrigin, "0 0"),
        ],
        &[
            (StyleId::Width, "100"),
            (StyleId::Height, "100"),
            (StyleId::TransformOrigin, "0 0"),
            (StyleId::TranslateZ, "0.5"),
            (StyleId::Transform, "skewX(45deg)"),
        ],
    );
    assert!(
        (ws - 400.0).abs() < 0.05 && (hs - 200.0).abs() < 0.05,
        "subpixel perspective 0.5px clamps to 1px: {ws}x{hs}"
    );
}

#[test]
fn edge_on_quarter_turn_rotation_adds_no_vertical_scroll() {
    for (axis, angle, translate) in [
        ("y", "90deg", "0 500px"),
        ("y", "270deg", "0 500px"),
        ("y", "-90deg", "0 500px"),
        ("y", "450deg", "0 500px"),
        ("x", "90deg", "500px 0"),
    ] {
        let mut k = holding(
            &[
                (StyleId::PositionType, "relative"),
                (StyleId::Width, "100"),
                (StyleId::Height, "100"),
                (StyleId::OverflowX, "scroll"),
                (StyleId::OverflowY, "scroll"),
            ],
            &[],
            [0.0; 4],
        );
        let mut ops = create([20]);
        ops.extend([
            children(3, &[20]),
            style(
                20,
                vec![],
                &[
                    (StyleId::PositionType, "absolute"),
                    (StyleId::Left, "0"),
                    (StyleId::Top, "0"),
                    (StyleId::Width, "100"),
                    (StyleId::Height, "100"),
                    (StyleId::TransformOrigin, "0 0"),
                    (StyleId::Translate, translate),
                    (StyleId::RotateAxis, axis),
                    (StyleId::Rotate, angle),
                    (StyleId::Transform, "skewX(45deg)"),
                ],
            ),
        ]);
        k.apply(0, 2, &ops).unwrap();
        lay_out(&mut k);
        let scroller = k.arena.slot_of(3).unwrap();
        let bounds = k
            .transformed_overflow_bounds(k.arena.key(scroller), true)
            .unwrap();
        assert!(
            (bounds[2] - 100.0).abs() < 0.05 && (bounds[3] - 100.0).abs() < 0.05,
            "rotate {axis} {angle} translate {translate}: expected 100x100, got {bounds:?}"
        );
    }
}
