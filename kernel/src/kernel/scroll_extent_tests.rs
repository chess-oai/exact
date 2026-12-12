//! Transformed scrollable overflow and `Kernel::scroll_max` tests (LLP 1055.000 D5).
use super::scroll_content::holding;
use super::*;
use crate::Env;

#[path = "scroll_extent_3d_tests.rs"]
mod perspective;

#[test]
fn kernel_scroll_max_unifies_multicol_sheared_rect_and_svg_viewport_overflow() {
    let box100 = [
        (StyleId::Width, "100"),
        (StyleId::Height, "100"),
        (StyleId::OverflowX, "scroll"),
        (StyleId::OverflowY, "scroll"),
    ];

    // 1. Multi-column container preserves its column layout and folds transformed descendants.
    let mut k = holding(&box100, &[], [0.0; 4]);
    let mut ops = create([20, 21]);
    ops.extend([
        children(3, &[20]),
        children(20, &[21]),
        style(
            20,
            vec![],
            &[
                (StyleId::Display, "block"),
                (StyleId::ColumnCount, "1"),
                (StyleId::Width, "100"),
            ],
        ),
        style(
            21,
            vec![],
            &[
                (StyleId::Width, "40"),
                (StyleId::Height, "40"),
                (StyleId::TransformOrigin, "0 0"),
                (StyleId::Transform, "translateX(200px) skewX(45deg)"),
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
        (bounds[2] - 280.0).abs() < 0.01,
        "multicol bounds: {bounds:?}"
    );
    assert!((k.scroll_max(scroller, true) - 180.0).abs() < 0.01);

    // 2. Kernel::scroll_max maps a sheared wrapper's overflow as one rectangle (matching Chromium and content_extent).
    let mut k = holding(&box100, &[], [0.0; 4]);
    let mut ops = create([20, 21, 22]);
    ops.extend([
        children(3, &[20]),
        children(20, &[21, 22]),
        style(
            20,
            vec![],
            &[
                (StyleId::Width, "100"),
                (StyleId::Height, "100"),
                (StyleId::TransformOrigin, "0 0"),
                (StyleId::Transform, "skewX(45deg)"),
            ],
        ),
        style(
            21,
            vec![],
            &[
                (StyleId::PositionType, "absolute"),
                (StyleId::Left, "1000"),
                (StyleId::Top, "0"),
                (StyleId::Width, "10"),
                (StyleId::Height, "10"),
            ],
        ),
        style(
            22,
            vec![],
            &[
                (StyleId::PositionType, "absolute"),
                (StyleId::Left, "0"),
                (StyleId::Top, "1000"),
                (StyleId::Width, "10"),
                (StyleId::Height, "10"),
            ],
        ),
    ]);
    k.apply(0, 2, &ops).unwrap();
    lay_out(&mut k);
    let scroller = k.arena.slot_of(3).unwrap();
    assert!(
        (k.scroll_max(scroller, true) - 1920.0).abs() < 0.01,
        "expected 1920, got {}",
        k.scroll_max(scroller, true)
    );

    // 3. An outer `svg` applies its own `transform` once to its viewport, while an inner shape's
    // `transform` stays with the SVG scene and does not move the outer `svg` box.
    {
        let mut k = holding(&box100, &[], [0.0; 4]);
        let ops = [
            Op::CreateView {
                id: 20,
                node_type: NodeType::Svg,
            },
            Op::CreateView {
                id: 21,
                node_type: NodeType::SvgRect,
            },
            children(3, &[20]),
            children(20, &[21]),
            style(
                20,
                vec![],
                &[
                    (StyleId::Width, "50"),
                    (StyleId::Height, "50"),
                    (StyleId::TransformOrigin, "0 0"),
                    (StyleId::Transform, "translate(120,0)"),
                ],
            ),
            style(21, vec![], &[(StyleId::Transform, "translate(300,0)")]),
        ];
        k.apply(0, 2, &ops).unwrap();
        lay_out(&mut k);
        let scroller = k.arena.slot_of(3).unwrap();
        let bounds = k
            .transformed_overflow_bounds(k.arena.key(scroller), true)
            .unwrap();
        assert!(
            (bounds[2] - 170.0).abs() < 0.01,
            "outer svg translate(120,0): bounds={bounds:?}"
        );
        assert!(
            (k.scroll_max(scroller, true) - 70.0).abs() < 0.01,
            "outer svg scroll_max={}",
            k.scroll_max(scroller, true)
        );
    }
    for (scale_val, want_right, want_range) in [("2 1", 100.0, 0.0), ("3 1", 150.0, 50.0)] {
        let mut k = holding(&box100, &[], [0.0; 4]);
        let ops = [
            Op::CreateView {
                id: 20,
                node_type: NodeType::Svg,
            },
            Op::CreateView {
                id: 21,
                node_type: NodeType::SvgRect,
            },
            children(3, &[20]),
            children(20, &[21]),
            style(
                20,
                vec![],
                &[
                    (StyleId::Width, "50"),
                    (StyleId::Height, "50"),
                    (StyleId::Scale, scale_val),
                    (StyleId::TransformOrigin, "0 0"),
                ],
            ),
            style(21, vec![], &[(StyleId::Transform, "translate(300,0)")]),
        ];
        k.apply(0, 2, &ops).unwrap();
        lay_out(&mut k);
        let scroller = k.arena.slot_of(3).unwrap();
        let bounds = k
            .transformed_overflow_bounds(k.arena.key(scroller), true)
            .unwrap();
        assert!(
            (bounds[2] - want_right).abs() < 0.01,
            "svg scale={scale_val}: bounds={bounds:?}"
        );
        assert!(
            (k.scroll_max(scroller, true) - want_range).abs() < 0.01,
            "svg scale={scale_val}: scroll_max={}",
            k.scroll_max(scroller, true)
        );
        let arena_ranges = crate::scroll_extent::scroll_ranges(&k.arena, scroller);
        assert!(
            (f64::from(arena_ranges[1]) - want_range).abs() < 0.01,
            "svg scale={scale_val}: arena scroll_ranges={arena_ranges:?}"
        );
    }
}

#[test]
fn zero_width_wrapper_root_transform_and_fragmented_multicol_scroll_extent() {
    let box100 = [
        (StyleId::Width, "100"),
        (StyleId::Height, "100"),
        (StyleId::OverflowX, "scroll"),
        (StyleId::OverflowY, "scroll"),
    ];
    let text_op = |id: u32, s: String| Op::SetProp {
        id,
        prop: crate::PropId::Text,
        value: crate::PropValue::Str(s.into()),
    };

    // 1. Zero-width wrapper with a child to its left keeps its positive horizontal span.
    let mut k = holding(&box100, &[], [0.0; 4]);
    let mut ops = create([20, 21]);
    ops.extend([
        children(3, &[20]),
        children(20, &[21]),
        style(
            20,
            vec![],
            &[
                (StyleId::PositionType, "relative"),
                (StyleId::Width, "0"),
                (StyleId::Height, "20"),
                (StyleId::TransformOrigin, "0 0"),
                (
                    StyleId::Transform,
                    "translateX(200px) scaleX(-1) skewX(1deg)",
                ),
            ],
        ),
        style(
            21,
            vec![],
            &[
                (StyleId::PositionType, "absolute"),
                (StyleId::Left, "-100"),
                (StyleId::Top, "0"),
                (StyleId::Width, "40"),
                (StyleId::Height, "20"),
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
        (bounds[2] - 300.0).abs() < 0.01,
        "zero-width bounds: {bounds:?}"
    );
    assert!((k.scroll_max(scroller, true) - 200.0).abs() < 0.01);

    // 2. Transformed document root projects page scroll range even when no descendant is transformed.
    for (transform, with_child, want_max) in [
        ("skewX(45deg)", false, 100.0_f64),
        ("skewX(45deg)", true, 200.0),
        ("scale(0)", false, -300.0),
    ] {
        let mut k = Kernel::new(Box::new(crate::MonospaceMeasurer::default()));
        let mut ops = vec![
            Op::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            Op::AttachRoot { id: 1 },
            style(
                1,
                vec![],
                &[
                    (StyleId::PositionType, "relative"),
                    (StyleId::Width, "300"),
                    (StyleId::Height, "100"),
                    (StyleId::TransformOrigin, "0 0"),
                    (StyleId::Transform, transform),
                ],
            ),
        ];
        if with_child {
            ops.extend([
                Op::CreateView {
                    id: 2,
                    node_type: NodeType::View,
                },
                children(1, &[2]),
                style(
                    2,
                    vec![],
                    &[
                        (StyleId::PositionType, "absolute"),
                        (StyleId::Left, "300"),
                        (StyleId::Top, "100"),
                        (StyleId::Width, "50"),
                        (StyleId::Height, "50"),
                    ],
                ),
            ]);
        }
        k.apply(0, 1, &ops).unwrap();
        k.compute_layout(1, Offer::definite(300.0, 400.0)).unwrap();
        let max = k.scroll_max(k.arena.slot_of(1).unwrap(), true);
        if want_max > 0.0 {
            assert!(
                (max - want_max).abs() < 0.01,
                "root {transform} child={with_child}: {max}"
            );
        } else {
            assert!(max <= 0.0, "singular root {transform}: {max}");
        }
    }

    // 3. Multi-column containers seed from held column rects, not untransformed child overflow.
    let mc_scroller = [
        (StyleId::Display, "block"),
        (StyleId::ColumnCount, "1"),
        (StyleId::Width, "100"),
        (StyleId::Height, "100"),
        (StyleId::OverflowX, "scroll"),
        (StyleId::OverflowY, "scroll"),
    ];
    for (on_scroller, transform, want_right) in [
        (false, "scale(0)", 100.0_f64),
        (false, "scale(0.5)", 200.0),
        (false, "translateX(-500px) skewX(45deg)", 100.0),
        (true, "scale(0)", 100.0),
        (true, "scale(0.5)", 200.0),
        (true, "translateX(-500px) skewX(45deg)", 100.0),
    ] {
        let mut k = holding(
            if on_scroller {
                mc_scroller.as_slice()
            } else {
                box100.as_slice()
            },
            &[],
            [0.0; 4],
        );
        let mut ops = if on_scroller {
            vec![
                Op::CreateView {
                    id: 21,
                    node_type: NodeType::View,
                },
                children(3, &[21]),
            ]
        } else {
            let mut o = create([20, 21]);
            o.extend([
                children(3, &[20]),
                children(20, &[21]),
                style(
                    20,
                    vec![],
                    &[
                        (StyleId::Display, "block"),
                        (StyleId::ColumnCount, "1"),
                        (StyleId::Width, "100"),
                    ],
                ),
            ]);
            o
        };
        ops.push(style(
            21,
            vec![],
            &[
                (StyleId::Width, "400"),
                (StyleId::Height, "40"),
                (StyleId::TransformOrigin, "0 0"),
                (StyleId::Transform, transform),
            ],
        ));
        k.apply(0, 2, &ops).unwrap();
        lay_out(&mut k);
        let scroller = k.arena.slot_of(3).unwrap();
        let bounds = k
            .transformed_overflow_bounds(k.arena.key(scroller), true)
            .unwrap();
        assert!(
            (f64::from(bounds[2]) - want_right).abs() < 0.01,
            "multicol {on_scroller} {transform}: {bounds:?}"
        );
        assert!((k.scroll_max(scroller, true) - (want_right - 100.0)).abs() < 0.01);
    }

    // 4. Absolute child in column-count=1 shifted back inside the scroller leaves no blank scroll.
    let mut k = holding(&box100, &[], [0.0; 4]);
    let mut ops = create([20, 21]);
    ops.extend([
        children(3, &[20]),
        children(20, &[21]),
        style(
            20,
            vec![],
            &[
                (StyleId::PositionType, "relative"),
                (StyleId::Display, "block"),
                (StyleId::ColumnCount, "1"),
                (StyleId::Width, "100"),
            ],
        ),
        style(
            21,
            vec![],
            &[
                (StyleId::PositionType, "absolute"),
                (StyleId::Left, "400"),
                (StyleId::Top, "0"),
                (StyleId::Width, "40"),
                (StyleId::Height, "40"),
                (StyleId::TransformOrigin, "0 0"),
                (StyleId::Transform, "translateX(-400px) skewX(15deg)"),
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
        (bounds[2] - 100.0).abs() < 0.01,
        "multicol shifted-back absolute: {bounds:?}"
    );

    // 5. Fragmented text inside a multi-column box does not leak unfragmented height.
    let long_words = "word ".repeat(30);
    let mut k = holding(
        &[
            (StyleId::Width, "200"),
            (StyleId::Height, "100"),
            (StyleId::OverflowX, "scroll"),
            (StyleId::OverflowY, "scroll"),
        ],
        &[],
        [0.0; 4],
    );
    let mut ops = create([20, 21]);
    ops.extend([
        Op::CreateView {
            id: 22,
            node_type: NodeType::Text,
        },
        children(3, &[20, 21]),
        children(21, &[22]),
        text_op(22, long_words.clone()),
        style(
            20,
            vec![],
            &[
                (StyleId::Width, "1"),
                (StyleId::Height, "1"),
                (StyleId::Transform, "skewX(1deg)"),
            ],
        ),
        style(
            21,
            vec![],
            &[
                (StyleId::Display, "block"),
                (StyleId::ColumnCount, "2"),
                (StyleId::Width, "200"),
                (StyleId::Height, "40"),
            ],
        ),
    ]);
    k.apply(0, 2, &ops).unwrap();
    lay_out(&mut k);
    let scroller = k.arena.slot_of(3).unwrap();
    assert!(k
        .arena
        .frag
        .fragments
        .contains_key(&k.arena.slot_of(22).unwrap()));
    let bounds = k
        .transformed_overflow_bounds(k.arena.key(scroller), true)
        .unwrap();
    assert!(
        (bounds[3] - 100.0).abs() < 0.01,
        "fragmented text with sibling: {bounds:?}"
    );
    assert!(k.scroll_max(scroller, false).abs() < 0.01);

    // 5b. Untransformed 200×100 root in a 200×100 viewport with the same fragmented multicol text.
    let mut k = Kernel::new(Box::new(crate::MonospaceMeasurer::default()));
    let ops = [
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::View,
        },
        Op::CreateView {
            id: 3,
            node_type: NodeType::Text,
        },
        Op::AttachRoot { id: 1 },
        children(1, &[2]),
        children(2, &[3]),
        text_op(3, long_words),
        style(
            1,
            vec![],
            &[(StyleId::Width, "200"), (StyleId::Height, "100")],
        ),
        style(
            2,
            vec![],
            &[
                (StyleId::Display, "block"),
                (StyleId::ColumnCount, "2"),
                (StyleId::Width, "200"),
                (StyleId::Height, "40"),
            ],
        ),
    ];
    k.apply(0, 1, &ops).unwrap();
    k.compute_layout(1, Offer::definite(200.0, 100.0)).unwrap();
    assert!(k
        .arena
        .frag
        .fragments
        .contains_key(&k.arena.slot_of(3).unwrap()));
    assert!(k.scroll_max(k.arena.slot_of(1).unwrap(), false) <= 0.01);
}

#[test]
fn a_sheared_multicol_text_adds_its_columns_through_the_shear() {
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
    let ops = [
        Op::CreateView {
            id: 20,
            node_type: NodeType::Text,
        },
        children(3, &[20]),
        Op::SetProp {
            id: 20,
            prop: crate::PropId::Text,
            value: crate::PropValue::Str("word ".repeat(30).into()),
        },
        style(
            20,
            vec![],
            &[
                (StyleId::ColumnCount, "2"),
                (StyleId::ColumnGap, "10"),
                (StyleId::Width, "100"),
                (StyleId::Height, "40"),
                (StyleId::TransformOrigin, "0 0"),
                (StyleId::Transform, "skewX(45deg)"),
            ],
        ),
    ];
    k.apply(0, 2, &ops).unwrap();
    lay_out(&mut k);
    let text = k.arena.slot_of(20).unwrap();
    let columns = &k.arena.frag.multicol[&text].columns.columns;
    let right = columns
        .iter()
        .filter(|c| c.holds)
        .map(|c| c.x + c.width)
        .fold(0.0_f32, f32::max);
    assert!(right > 200.0, "the columns overflow the text: {right}");
    let scroller = k.arena.slot_of(3).unwrap();
    let bounds = k
        .transformed_overflow_bounds(k.arena.key(scroller), true)
        .unwrap();
    // `skewX(45deg)` about the top left moves the columns' bottom right by their 40 px height.
    assert!(
        (bounds[2] - (right + 40.0)).abs() < 0.01,
        "sheared columns: {bounds:?} for {right}"
    );
    assert!((bounds[3] - 100.0).abs() < 0.01, "{bounds:?}");
}

#[test]
fn scroll_terms_and_pinned_depth_use_transformed_scroll_ranges() {
    // 1. Safe-area session margins (`page_overflow`) follow `Kernel::scroll_max` on transformed roots.
    let extend_right = |root_rows: &[(StyleId, &'static str)], child_w: Option<&'static str>| {
        let mut k = Kernel::with_monospace();
        let mut ops = create([1]);
        let mut rows = vec![
            (StyleId::Display, "flex"),
            (StyleId::FlexDirection, "column"),
            (StyleId::SafeAreaExtend, "right"),
            (StyleId::TransformOrigin, "0 0"),
        ];
        rows.extend_from_slice(root_rows);
        ops.push(style(1, vec![], &rows));
        if let Some(w) = child_w {
            ops.extend(create([2]));
            ops.push(style(
                2,
                vec![],
                &[
                    (StyleId::Width, w),
                    (StyleId::Height, "100"),
                    (StyleId::FlexShrink, "0"),
                ],
            ));
            ops.push(children(1, &[2]));
        }
        ops.push(Op::AttachRoot { id: 1 });
        k.apply(0, 1, &ops).unwrap();
        k.set_env(Env {
            viewport_width: 300.0,
            viewport_height: 300.0,
            ..Env::default()
        })
        .unwrap();
        k.update_session(crate::kernel::SessionUpdate {
            margins: [0.0, 84.0, 0.0, 0.0],
            ..Default::default()
        })
        .unwrap();
        k.compute_layout(1, Offer::definite(300.0, 300.0)).unwrap();
        k.extension(k.arena.key(k.arena.slot_of(1).unwrap()))
            .unwrap()[1]
    };
    // 300×100 root holding 600 px child at `scaleX(0.5)` fits 300 px viewport -> reaches right margin.
    assert_eq!(
        extend_right(
            &[
                (StyleId::Width, "300"),
                (StyleId::Height, "100"),
                (StyleId::Transform, "scaleX(0.5)"),
            ],
            Some("600"),
        ),
        84.0
    );
    // 300×100 root with `skewX(45deg)` overflows to 400 px -> stops before right margin.
    assert_eq!(
        extend_right(
            &[
                (StyleId::Width, "300"),
                (StyleId::Height, "100"),
                (StyleId::Transform, "skewX(45deg)"),
            ],
            None,
        ),
        0.0
    );

    // 2. `pinned_depth` uses `Kernel::scroll_max` for `document_scrolls` (second root holds a viewport-fixed overlay).
    let doc_pinned = |root_w: &'static str, transform: &'static str| {
        let mut k = Kernel::with_monospace();
        let mut ops = create([1, 2, 3, 4, 5]);
        ops.extend([
            style(
                1,
                vec![],
                &[
                    (StyleId::Display, "flex"),
                    (StyleId::FlexDirection, "column"),
                    (StyleId::Width, root_w),
                    (StyleId::Height, "300"),
                    (StyleId::TransformOrigin, "0 0"),
                    (StyleId::Transform, transform),
                ],
            ),
            style(
                2,
                vec![],
                &[
                    (StyleId::Width, "100"),
                    (StyleId::Height, "300"),
                    (StyleId::FlexShrink, "0"),
                    (StyleId::OverflowY, "scroll"),
                    (StyleId::SafeAreaReach, "edges"),
                    (StyleId::SafeAreaReachEdges, "none"),
                ],
            ),
            style(
                3,
                vec![],
                &[(StyleId::Width, "100"), (StyleId::Height, "600")],
            ),
            style(
                4,
                vec![],
                &[
                    (StyleId::PositionType, "fixed"),
                    (StyleId::Left, "0"),
                    (StyleId::Right, "0"),
                    (StyleId::Bottom, "0"),
                    (StyleId::Height, "60"),
                    (StyleId::BackgroundColor, "#222222"),
                ],
            ),
            style(
                5,
                vec![],
                &[(StyleId::Width, "300"), (StyleId::Height, "300")],
            ),
            children(1, &[2]),
            children(2, &[3]),
            children(5, &[4]),
            Op::AttachRoot { id: 1 },
            Op::AttachRoot { id: 5 },
        ]);
        k.apply(0, 1, &ops).unwrap();
        k.set_env(Env {
            viewport_width: 300.0,
            viewport_height: 300.0,
            ..Env::default()
        })
        .unwrap();
        k.update_session(crate::kernel::SessionUpdate {
            band: [0.0; 4],
            ..Default::default()
        })
        .unwrap();
        k.compute_layout(1, Offer::definite(300.0, 300.0)).unwrap();
        k.compute_layout(5, Offer::definite(300.0, 300.0)).unwrap();
        k.scroll_terms(k.arena.key(k.arena.slot_of(2).unwrap()))
            .unwrap()
            .pinned_depth
    };
    // 600×300 root with `scaleX(0.5)` does not scroll -> overlay resolves instead of returning None.
    assert_eq!(doc_pinned("600", "scaleX(0.5)"), Some(60.0));
    // 300×300 root with `scaleX(2)` scrolls horizontally -> viewport-fixed overlay is unavailable.
    assert_eq!(doc_pinned("300", "scaleX(2)"), None);

    // 3. `pinned_depth` uses `Kernel::scroll_ranges` for enclosing scrollers whose transformed child fits.
    let enclosing_pinned = |child_rows: &[(StyleId, &'static str)]| {
        let mut k = Kernel::with_monospace();
        let mut ops = create([1, 2, 3, 4, 5, 6]);
        ops.extend([
            style(
                1,
                vec![],
                &[
                    (StyleId::PositionType, "relative"),
                    (StyleId::Width, "100"),
                    (StyleId::Height, "100"),
                ],
            ),
            style(
                2,
                vec![],
                &[
                    (StyleId::PositionType, "relative"),
                    (StyleId::Width, "100"),
                    (StyleId::Height, "100"),
                    (StyleId::OverflowX, "scroll"),
                    (StyleId::OverflowY, "hidden"),
                ],
            ),
            style(
                3,
                vec![],
                &[
                    (StyleId::Width, "100"),
                    (StyleId::Height, "100"),
                    (StyleId::OverflowY, "scroll"),
                    (StyleId::SafeAreaReach, "edges"),
                    (StyleId::SafeAreaReachEdges, "none"),
                ],
            ),
            style(
                4,
                vec![],
                &[(StyleId::Width, "100"), (StyleId::Height, "300")],
            ),
            style(5, vec![], child_rows),
            style(
                6,
                vec![],
                &[
                    (StyleId::PositionType, "absolute"),
                    (StyleId::Left, "0"),
                    (StyleId::Right, "0"),
                    (StyleId::Bottom, "0"),
                    (StyleId::Height, "30"),
                    (StyleId::BackgroundColor, "#222222"),
                ],
            ),
            children(1, &[2, 6]),
            children(2, &[3, 5]),
            children(3, &[4]),
            Op::AttachRoot { id: 1 },
        ]);
        k.apply(0, 1, &ops).unwrap();
        k.set_env(Env {
            viewport_width: 100.0,
            viewport_height: 100.0,
            ..Env::default()
        })
        .unwrap();
        k.update_session(crate::kernel::SessionUpdate {
            band: [0.0; 4],
            ..Default::default()
        })
        .unwrap();
        k.compute_layout(1, Offer::definite(100.0, 100.0)).unwrap();
        k.scroll_terms(k.arena.key(k.arena.slot_of(3).unwrap()))
            .unwrap()
            .pinned_depth
    };
    // Absolute child at left=400 pulled back inside 100×100 scroller -> enclosing scroller cannot scroll -> resolves.
    assert_eq!(
        enclosing_pinned(&[
            (StyleId::PositionType, "absolute"),
            (StyleId::Left, "400"),
            (StyleId::Top, "0"),
            (StyleId::Width, "40"),
            (StyleId::Height, "40"),
            (StyleId::TransformOrigin, "0 0"),
            (StyleId::Transform, "translateX(-400px) skewX(15deg)"),
        ]),
        Some(30.0)
    );
    // Without the pullback, the enclosing scroller scrolls horizontally -> unavailable.
    assert_eq!(
        enclosing_pinned(&[
            (StyleId::PositionType, "absolute"),
            (StyleId::Left, "400"),
            (StyleId::Top, "0"),
            (StyleId::Width, "40"),
            (StyleId::Height, "40"),
            (StyleId::TransformOrigin, "0 0"),
            (StyleId::Transform, "skewX(15deg)"),
        ]),
        None
    );
}

#[test]
fn a_sheared_sibling_keeps_a_relatively_shifted_inflow_childs_overflow() {
    let mut k = holding(
        &[
            (StyleId::Display, "block"),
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
        children(3, &[20, 21]),
        style(
            20,
            vec![],
            &[
                (StyleId::Width, "1"),
                (StyleId::Height, "1"),
                (StyleId::TransformOrigin, "0 0"),
                (StyleId::Transform, "skewX(2deg)"),
            ],
        ),
        style(
            21,
            vec![],
            &[
                (StyleId::PositionType, "relative"),
                (StyleId::Top, "-50"),
                (StyleId::Width, "400"),
                (StyleId::Height, "40"),
            ],
        ),
    ]);
    k.apply(0, 2, &ops).unwrap();
    lay_out(&mut k);
    let scroller = k.arena.slot_of(3).unwrap();
    let bounds = k
        .transformed_overflow_bounds(k.arena.key(scroller), true)
        .unwrap();
    assert!((bounds[2] - 400.0).abs() < 0.01, "bounds={bounds:?}");
    assert!((k.scroll_max(scroller, true) - 300.0).abs() < 0.01);
}

#[test]
fn overflow_projects_3d_rotation_with_list_and_sheared_zero_width_boxes() {
    let measure = |child_rows: &[(StyleId, &'static str)]| {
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
        ops.extend([children(3, &[20]), style(20, vec![], child_rows)]);
        k.apply(0, 2, &ops).unwrap();
        lay_out(&mut k);
        let scroller = k.arena.slot_of(3).unwrap();
        let b = k
            .transformed_overflow_bounds(k.arena.key(scroller), true)
            .unwrap();
        (b[2], b[3])
    };
    // 100×100 with `rotate: y 60deg` + `transform: skewX(45deg)` foreshortens 200 px to 100 px (Chromium: 100×100).
    let (w, h) = measure(&[
        (StyleId::PositionType, "absolute"),
        (StyleId::Left, "0"),
        (StyleId::Top, "0"),
        (StyleId::Width, "100"),
        (StyleId::Height, "100"),
        (StyleId::TransformOrigin, "0 0"),
        (StyleId::RotateAxis, "y"),
        (StyleId::Rotate, "60deg"),
        (StyleId::Transform, "skewX(45deg)"),
    ]);
    assert!(
        (w - 100.0).abs() < 0.05 && (h - 100.0).abs() < 0.05,
        "y 60deg: {w}x{h}"
    );

    // `rotate: y 60deg`, `scale: 2 1`, `transform: skewX(45deg)` -> scale(2) before rotate(y 60) gives 200×100.
    let (w, h) = measure(&[
        (StyleId::PositionType, "absolute"),
        (StyleId::Left, "0"),
        (StyleId::Top, "0"),
        (StyleId::Width, "100"),
        (StyleId::Height, "100"),
        (StyleId::TransformOrigin, "0 0"),
        (StyleId::RotateAxis, "y"),
        (StyleId::Rotate, "60deg"),
        (StyleId::Scale, "2 1"),
        (StyleId::Transform, "skewX(45deg)"),
    ]);
    assert!(
        (w - 200.0).abs() < 0.05 && (h - 100.0).abs() < 0.05,
        "y 60deg scale 2: {w}x{h}"
    );

    // `rotate: 1 1 1 60deg` + `transform: skewX(45deg)` -> Chromium: 100×200.
    let (w, h) = measure(&[
        (StyleId::PositionType, "absolute"),
        (StyleId::Left, "0"),
        (StyleId::Top, "0"),
        (StyleId::Width, "100"),
        (StyleId::Height, "100"),
        (StyleId::TransformOrigin, "0 0"),
        (StyleId::RotateAxis, "1 1 1"),
        (StyleId::Rotate, "60deg"),
        (StyleId::Transform, "skewX(45deg)"),
    ]);
    assert!(
        (w - 100.0).abs() < 0.05 && (h - 200.0).abs() < 0.05,
        "1 1 1 60deg: {w}x{h}"
    );

    // `rotate: 1 1 0 90deg` + `transform: translateX(500px)` -> non-empty diagonal projection 350×350 (Chromium: 350×350).
    let (w, h) = measure(&[
        (StyleId::PositionType, "absolute"),
        (StyleId::Left, "0"),
        (StyleId::Top, "0"),
        (StyleId::Width, "100"),
        (StyleId::Height, "100"),
        (StyleId::TransformOrigin, "0 0"),
        (StyleId::RotateAxis, "1 1 0"),
        (StyleId::Rotate, "90deg"),
        (StyleId::Transform, "translateX(500px)"),
    ]);
    assert!(
        (w - 350.0).abs() < 0.05 && (h - 350.0).abs() < 0.05,
        "1 1 0 90deg: {w}x{h}"
    );

    // `rotate: y 90deg` + `translate: 500px 0` + `skewX(45deg)` -> 0-width edge-on projection adds nothing (100×100).
    let (w, h) = measure(&[
        (StyleId::PositionType, "absolute"),
        (StyleId::Left, "0"),
        (StyleId::Top, "0"),
        (StyleId::Width, "100"),
        (StyleId::Height, "100"),
        (StyleId::TransformOrigin, "0 0"),
        (StyleId::Translate, "500px 0"),
        (StyleId::RotateAxis, "y"),
        (StyleId::Rotate, "90deg"),
        (StyleId::Transform, "skewX(45deg)"),
    ]);
    assert!(
        (w - 100.0).abs() < 0.05 && (h - 100.0).abs() < 0.05,
        "y 90deg: {w}x{h}"
    );

    // 0×40 child with `translateX(500px) skewX(45deg)` projects to [500, 0, 540, 40] -> 540 (Chromium: 540).
    let (w, h) = measure(&[
        (StyleId::PositionType, "absolute"),
        (StyleId::Left, "0"),
        (StyleId::Top, "0"),
        (StyleId::Width, "0"),
        (StyleId::Height, "40"),
        (StyleId::TransformOrigin, "0 0"),
        (StyleId::Transform, "translateX(500px) skewX(45deg)"),
    ]);
    assert!(
        (w - 540.0).abs() < 0.05 && (h - 100.0).abs() < 0.05,
        "0x40 skewX: {w}x{h}"
    );

    // 100×0 child with `translateX(500px) skewX(45deg)` stays 0-height -> 100; with `skewY(45deg)` -> 600.
    let (w, h) = measure(&[
        (StyleId::PositionType, "absolute"),
        (StyleId::Left, "0"),
        (StyleId::Top, "0"),
        (StyleId::Width, "100"),
        (StyleId::Height, "0"),
        (StyleId::TransformOrigin, "0 0"),
        (StyleId::Transform, "translateX(500px) skewX(45deg)"),
    ]);
    assert!(
        (w - 100.0).abs() < 0.05 && (h - 100.0).abs() < 0.05,
        "100x0 skewX: {w}x{h}"
    );
    let (w, h) = measure(&[
        (StyleId::PositionType, "absolute"),
        (StyleId::Left, "0"),
        (StyleId::Top, "0"),
        (StyleId::Width, "100"),
        (StyleId::Height, "0"),
        (StyleId::TransformOrigin, "0 0"),
        (StyleId::Transform, "translateX(500px) skewY(45deg)"),
    ]);
    assert!(
        (w - 600.0).abs() < 0.05 && (h - 100.0).abs() < 0.05,
        "100x0 skewY: {w}x{h}"
    );

    // Singular `scale(0)` still produces no overflow even with `0×40` and `skewX(45deg)`.
    let (w, h) = measure(&[
        (StyleId::PositionType, "absolute"),
        (StyleId::Left, "0"),
        (StyleId::Top, "0"),
        (StyleId::Width, "0"),
        (StyleId::Height, "40"),
        (StyleId::TransformOrigin, "0 0"),
        (
            StyleId::Transform,
            "translateX(500px) scale(0) skewX(45deg)",
        ),
    ]);
    assert!(
        (w - 100.0).abs() < 0.05 && (h - 100.0).abs() < 0.05,
        "0x40 scale(0): {w}x{h}"
    );
}

#[test]
fn sheared_sibling_keeps_zero_height_inflow_childs_horizontal_scroll_range() {
    for (label, extra) in [
        ("block", &[(StyleId::Display, "block")][..]),
        (
            "flex",
            &[
                (StyleId::Display, "flex"),
                (StyleId::FlexDirection, "column"),
            ][..],
        ),
    ] {
        let mut sc = vec![
            (StyleId::Width, "100"),
            (StyleId::Height, "100"),
            (StyleId::OverflowX, "scroll"),
            (StyleId::OverflowY, "scroll"),
        ];
        sc.extend_from_slice(extra);
        let mut k = holding(&sc, &[], [0.0; 4]);
        let mut ops = create([20, 21]);
        ops.extend([
            children(3, &[20, 21]),
            style(
                20,
                vec![],
                &[
                    (StyleId::Width, "400"),
                    (StyleId::Height, "0"),
                    (StyleId::FlexShrink, "0"),
                ],
            ),
            style(
                21,
                vec![],
                &[
                    (StyleId::Width, "1"),
                    (StyleId::Height, "1"),
                    (StyleId::FlexShrink, "0"),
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
            (bounds[2] - 400.0).abs() < 0.05 && (bounds[3] - 100.0).abs() < 0.05,
            "{label}: expected 400x100, got {bounds:?}"
        );
    }

    // An out-of-flow 400×0 child still adds no horizontal scroll range (Chromium: 100).
    let mut k = holding(
        &[
            (StyleId::Display, "block"),
            (StyleId::PositionType, "relative"),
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
        children(3, &[20, 21]),
        style(
            20,
            vec![],
            &[
                (StyleId::PositionType, "absolute"),
                (StyleId::Left, "0"),
                (StyleId::Top, "0"),
                (StyleId::Width, "400"),
                (StyleId::Height, "0"),
            ],
        ),
        style(
            21,
            vec![],
            &[
                (StyleId::Width, "1"),
                (StyleId::Height, "1"),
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
        "abs 400x0: expected 100x100, got {bounds:?}"
    );
}
