//! Cross-axis band passing across reached scrollers (LLP 1123 D13, D14, C33): a scroller that
//! does not scroll on an edge's axis and reaches into the area there passes that area and its
//! reached scrollport clip to extensions, nested scrollers, and explicit-reach boxes while
//! keeping layout observations and `auto` plain fills inside its content unchanged.
use super::*;

/// Owner bands with both vertical and side chrome, like an open Duo or landscape phone.
const SIDE_BAND: [f32; 4] = [47.0, 84.0, 34.0, 120.0];

fn extend_edges(edges: &'static str) -> Vec<(StyleId, &'static str)> {
    vec![(StyleId::SafeAreaExtend, edges)]
}

#[test]
fn vertical_scroller_passes_side_bands_to_nested_horizontal_scroller_and_extension() {
    // 6 is a default vertical `<scroll>` filling the content root (120..306 wide, 47..810 tall);
    // inside it, 4 extends on top/start/end and 5 is a nested horizontal scroller.
    let outer = column(&[]);
    let mut hero = extend_edges("top start end");
    hero.push((StyleId::Height, "120"));
    let strip = vec![
        (StyleId::OverflowX, "scroll"),
        (StyleId::OverflowY, "hidden"),
        (StyleId::Height, "140"),
    ];
    let k = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, outer.clone())],
        &[(6, 4, hero.clone()), (6, 5, strip.clone())],
        &[6],
        None,
    );
    assert_eq!(terms(&k, 6).reach, SIDE_BAND);
    // 4 mirrors into the reached left and right bands, never across 6's vertical scrolling axis.
    assert_eq!(extension(&k, 4), Some([0.0, 84.0, 0.0, 120.0]));
    // 5 reaches into both side bands, stays on UIKit's live band projection (`reserved` None),
    // and takes no vertical band from 6.
    let inner = terms(&k, 5);
    assert_eq!(inner.reach, [0.0, 84.0, 0.0, 120.0]);
    assert_eq!(inner.band_reaches, [false, true, false, true]);
    assert_eq!(inner.reserved, [None; 4]);
    assert_eq!(inner.container, [true; 4]);

    // An outer reservation on the right side joins the side band and passes through as `reserved`.
    let k_res = owner_with(
        Some(SIDE_BAND),
        &[(StyleId::AdditionalSafeAreaRight, "20")],
        &[(6, outer.clone())],
        &[(6, 4, hero.clone()), (6, 5, strip.clone())],
        &[6],
        None,
    );
    assert_eq!(terms(&k_res, 6).reach[1], 104.0);
    assert_eq!(extension(&k_res, 4), Some([0.0, 104.0, 0.0, 120.0]));
    let inner_res = terms(&k_res, 5);
    assert_eq!(inner_res.reach[1], 104.0);
    assert_eq!(inner_res.reserved[1], Some(104.0));
    assert!(inner_res.band_reaches[1]);

    // Stopping the outer scroller on the right (no right reach, a right border, or an own right
    // bar) stops the cross-axis pass on the right while leaving the left intact; a transform stops
    // every edge.
    for (blocker, left_passes) in [
        (column(&reach("top bottom left")), true),
        (
            column(&[
                (StyleId::BorderWidthRight, "1"),
                (StyleId::BorderStyleRight, "solid"),
            ]),
            true,
        ),
        (column(&[(StyleId::Rotate, "10deg")]), false),
    ] {
        let k_stop = owner_with(
            Some(SIDE_BAND),
            &[],
            &[(6, blocker.clone())],
            &[(6, 4, hero.clone()), (6, 5, strip.clone())],
            &[6],
            None,
        );
        let expect_left = if left_passes { 120.0 } else { 0.0 };
        assert_eq!(extension(&k_stop, 4).unwrap()[1], 0.0, "{blocker:?}");
        assert_eq!(
            extension(&k_stop, 4).unwrap()[3],
            expect_left,
            "{blocker:?}"
        );
        let t = terms(&k_stop, 5);
        assert_eq!(t.reach[1], 0.0, "{blocker:?}");
        assert_eq!(t.reach[3], expect_left, "{blocker:?}");
        assert!(!t.band_reaches[1], "{blocker:?}");
        assert_eq!(t.band_reaches[3], left_passes, "{blocker:?}");
    }
    // An own right bar on a default vertical `<scroll>` (CSS Overflow 3 paired `overflow-x: auto`)
    // adds horizontal travel (`settled_inset[1] > reach[1]`), withholding both horizontal sides;
    // with `overflow-x: hidden` the axis cannot travel so the opposite left side still passes.
    let right_bar = vec![(StyleId::SafeAreaBar, "right"), (StyleId::Width, "40")];
    let k_bar_auto = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, outer.clone())],
        &[
            (6, 4, hero.clone()),
            (6, 5, strip.clone()),
            (6, 7, right_bar.clone()),
        ],
        &[6],
        None,
    );
    assert_eq!(
        extension(&k_bar_auto, 4),
        Some([0.0; 4]),
        "own right bar on paired auto"
    );
    let t_bar_auto = terms(&k_bar_auto, 5);
    assert_eq!(t_bar_auto.reach, [0.0; 4], "own right bar on paired auto");
    assert_eq!(
        t_bar_auto.band_reaches, [false; 4],
        "own right bar on paired auto"
    );

    let hidden_x = column(&[
        (StyleId::OverflowX, "hidden"),
        (StyleId::OverflowY, "scroll"),
    ]);
    let k_bar_hidden = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, hidden_x.clone())],
        &[
            (6, 4, hero.clone()),
            (6, 5, strip.clone()),
            (6, 7, right_bar),
        ],
        &[],
        None,
    );
    assert_eq!(
        extension(&k_bar_hidden, 4),
        Some([0.0, 0.0, 0.0, 120.0]),
        "own right bar with overflow-x: hidden still passes left"
    );
    let t_bar_hidden = terms(&k_bar_hidden, 5);
    assert_eq!(t_bar_hidden.reach, [0.0, 0.0, 0.0, 120.0]);
    assert_eq!(t_bar_hidden.band_reaches, [false, false, false, true]);

    // An own left (leading) bar shifts resting horizontal content rightward on both paired `auto`
    // and `overflow-x: hidden`, withholding both horizontal sides.
    let left_bar = vec![(StyleId::SafeAreaBar, "left"), (StyleId::Width, "40")];
    for (outer_style, is_sv) in [(outer.clone(), true), (hidden_x, false)] {
        let svs: &[ViewId] = if is_sv { &[6] } else { &[] };
        let k_left_bar = owner_with(
            Some(SIDE_BAND),
            &[],
            &[(6, outer_style)],
            &[
                (6, 4, hero.clone()),
                (6, 5, strip.clone()),
                (6, 7, left_bar.clone()),
            ],
            svs,
            None,
        );
        assert_eq!(
            extension(&k_left_bar, 4),
            Some([0.0; 4]),
            "own left bar (sv={is_sv})"
        );
        assert_eq!(
            terms(&k_left_bar, 5).reach,
            [0.0; 4],
            "own left bar (sv={is_sv})"
        );
    }

    // D9 observations inside the vertical scroller stay unchanged (0 on all edges it consumes),
    // while a sibling outside the scroller in an ignoring owner reads the full side bands.
    let mut ops = create(3..=5);
    ops.push(Op::CreateView {
        id: 6,
        node_type: NodeType::ScrollView,
    });
    ops.push(style(
        2,
        vec![],
        &[
            (StyleId::SafeAreaIgnore, "container"),
            (StyleId::Display, "flex"),
            (StyleId::FlexDirection, "column"),
            (StyleId::Height, "100%"),
        ],
    ));
    ops.push(style(6, vec![], &outer));
    let reader_trees = vec![
        (StyleId::PaddingLeft, observed(Edge::Left, Some(0.0))),
        (StyleId::PaddingRight, observed(Edge::Right, Some(0.0))),
    ];
    ops.push(style(3, reader_trees.clone(), &[(StyleId::Height, "40")]));
    ops.push(style(4, reader_trees, &[(StyleId::Height, "40")]));
    ops.push(children(1, &[2]));
    ops.push(children(2, &[3, 6]));
    ops.push(children(6, &[4]));
    let mut k_obs = owner(390.0, 844.0, ops);
    k_obs.set_owner_band(2, Some(SIDE_BAND), &[]).unwrap();
    lay_out(&mut k_obs);
    let outside = k_obs.arena.inset(slot(&k_obs, 3)).unwrap().padding;
    assert_eq!((outside[0], outside[2]), (120.0, 84.0));
    let inside = k_obs.arena.inset(slot(&k_obs, 4)).unwrap().padding;
    assert_eq!((inside[0], inside[2]), (0.0, 0.0));
}

#[test]
fn cross_axis_pass_is_symmetric_and_checks_authored_and_scrollable_overflow() {
    // Helper to author explicit `overflow-x`/`overflow-y` (`"auto"`, `"scroll"`, `"hidden"`, …)
    // since `observe_tests::style` maps `"auto"` to `StyleValue::Auto` for dimension rows.
    let with_overflow = |ox: Option<&str>, oy: Option<&str>, child_rows: &[(StyleId, &str)]| {
        let mut ops: Vec<Op> = (3..=6).map(|id| create(id..=id).remove(0)).collect();
        ops.push(style(
            2,
            vec![],
            &[
                (StyleId::SafeAreaIgnore, "none"),
                (StyleId::Display, "flex"),
                (StyleId::FlexDirection, "column"),
                (StyleId::Height, "100%"),
            ],
        ));
        let mut patch = StyleProps::default();
        for (row, val) in [
            (StyleId::FlexGrow, StyleValue::Number(1.0)),
            (StyleId::Display, StyleValue::Text("flex".into())),
            (StyleId::FlexDirection, StyleValue::Text("column".into())),
        ] {
            patch.set_dynamic(row, &val).unwrap();
        }
        if let Some(x) = ox {
            patch
                .set_dynamic(StyleId::OverflowX, &StyleValue::Text(x.into()))
                .unwrap();
        }
        if let Some(y) = oy {
            patch
                .set_dynamic(StyleId::OverflowY, &StyleValue::Text(y.into()))
                .unwrap();
        }
        ops.push(Op::SetStyle {
            id: 6,
            patch: Box::new(patch),
        });
        ops.push(style(4, vec![], child_rows));
        ops.push(children(1, &[2]));
        ops.push(children(2, &[6]));
        ops.push(children(6, &[4]));
        let mut k = owner(390.0, 844.0, ops);
        k.set_owner_band(2, Some(SIDE_BAND), &[]).unwrap();
        lay_out(&mut k);
        k
    };

    // A horizontal scroller (`overflow-x: auto`, `overflow-y: hidden`) whose content fits
    // horizontally still scrolls on x by authorship (so it never passes left/right even while
    // short), and does not scroll on y (so it passes top/bottom across its reached vertical port).
    let mut tall = extend_edges("top right bottom left");
    tall.push((StyleId::FlexGrow, "1"));
    let k = with_overflow(Some("auto"), Some("hidden"), &tall);
    assert_eq!(terms(&k, 6).reach, SIDE_BAND);
    assert_eq!(extension(&k, 4), Some([47.0, 0.0, 34.0, 0.0]));

    // A nested vertical scroller inside that non-vertically-scrolling horizontal scroller reaches
    // the top and bottom bands and stays clear of left and right.
    let k_nest = with_overflow(Some("auto"), Some("hidden"), &scroller(&[]));
    let inner = terms(&k_nest, 4);
    assert_eq!(inner.reach, [47.0, 0.0, 34.0, 0.0]);
    assert_eq!(inner.band_reaches, [true, false, true, false]);

    // A default `<scroll>` whose child overflows horizontally (`scroll_max(x) > 0.5`) scrolls on x
    // and therefore stops the cross-axis pass on left and right.
    let wide = vec![
        (StyleId::Width, "500"),
        (StyleId::Height, "100"),
        (StyleId::SafeAreaExtend, "start end"),
    ];
    let k_wide = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, column(&[]))],
        &[(6, 4, wide)],
        &[6],
        None,
    );
    assert_eq!(extension(&k_wide, 4), Some([0.0; 4]));

    // Explicitly authoring `overflow-x: auto` on a vertical scroller stops left/right even when
    // content fits horizontally.
    let k_authored = with_overflow(Some("auto"), Some("auto"), &tall);
    assert_eq!(extension(&k_authored, 4), Some([0.0; 4]));
}

#[test]
fn auto_plain_fill_inside_scroller_keeps_its_box_while_explicit_reach_crosses() {
    // Plain-fill rows inside a vertical scroller (`SafeAreaReach::Auto`, as in striped lists) stay
    // inside the content width; an explicit `-exact-safe-area-reach` crosses the non-scrolling
    // axis up to the scroller's reached scrollport.
    let auto_row = vec![
        (StyleId::Height, "60"),
        (StyleId::BackgroundColor, "#336699"),
    ];
    let mut explicit_row = vec![
        (StyleId::Height, "60"),
        (StyleId::BackgroundColor, "#336699"),
    ];
    explicit_row.extend_from_slice(&reach("left right"));
    let k = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, column(&[]))],
        &[(6, 4, auto_row), (6, 5, explicit_row)],
        &[6],
        None,
    );
    assert_eq!(box_reach(&k, 4), Some([0.0; 4]));
    assert_eq!(box_reach(&k, 5), Some([0.0, 84.0, 0.0, 120.0]));
}

#[test]
fn vertical_scroller_on_page_passes_cross_axis_session_margins() {
    // Outside every owner, a full-height vertical scroller reaches into the right and bottom
    // session margins (84 and 34). Its content crosses only the non-scrolling right axis.
    let mut k = Kernel::with_monospace();
    let mut ops = create(1..=1);
    ops.push(Op::CreateView {
        id: 2,
        node_type: NodeType::ScrollView,
    });
    ops.extend(create(3..=4));
    ops.push(style(
        1,
        vec![],
        &[
            (StyleId::Display, "flex"),
            (StyleId::FlexDirection, "column"),
            (StyleId::Height, "644"),
        ],
    ));
    ops.push(style(2, vec![], &column(&[])));
    ops.push(style(
        3,
        vec![],
        &[
            (StyleId::Height, "120"),
            (StyleId::SafeAreaExtend, "end bottom"),
        ],
    ));
    ops.push(style(
        4,
        vec![],
        &[
            (StyleId::OverflowX, "scroll"),
            (StyleId::OverflowY, "hidden"),
            (StyleId::Height, "120"),
        ],
    ));
    ops.push(children(1, &[2]));
    ops.push(children(2, &[3, 4]));
    ops.push(Op::AttachRoot { id: 1 });
    k.apply(0, 1, &ops).unwrap();
    k.update_session(crate::kernel::SessionUpdate {
        margins: MARGINS,
        ..Default::default()
    })
    .unwrap();
    k.compute_layout(1, Offer::definite(382.0, 644.0)).unwrap();

    assert_eq!(terms(&k, 2).reach, MARGINS);
    assert_eq!(extension(&k, 3), Some([0.0, 84.0, 0.0, 0.0]));
    let strip = terms(&k, 4);
    assert_eq!(strip.reach, [0.0, 84.0, 0.0, 0.0]);
    assert_eq!(strip.reserved, [None, Some(84.0), None, None]);
}

#[test]
fn inner_scroller_own_reservation_preserves_d9_and_isolated_d4_state() {
    // Two vertical scrollers ending at the viewport bottom under a 34pt bottom band: outer (3)
    // takes the band; inner (4) ignores container bottom, reserves 20pt bottom safe-area padding,
    // and has 100pt of content below its port. Without a same-edge bar, inner carries its own 20pt
    // reservation to its content end so the port-end reader (5) observes 0 and the content-end
    // reader (6) observes 20. With a same-edge bottom bar (7) on inner, both observe 0.
    let build = |with_bar: bool| {
        let mut ops = vec![
            Op::CreateView {
                id: 3,
                node_type: NodeType::ScrollView,
            },
            Op::CreateView {
                id: 4,
                node_type: NodeType::ScrollView,
            },
        ];
        ops.extend(create(5..=8));
        ops.push(style(
            2,
            vec![],
            &[
                (StyleId::SafeAreaIgnore, "container"),
                (StyleId::Display, "flex"),
                (StyleId::FlexDirection, "column"),
                (StyleId::Height, "100%"),
            ],
        ));
        ops.push(style(3, vec![], &column(&[])));
        ops.push(style(
            4,
            vec![],
            &[
                (StyleId::Display, "flex"),
                (StyleId::FlexDirection, "column"),
                (StyleId::Height, "844"),
                (StyleId::SafeAreaIgnore, "container bottom"),
                (StyleId::SafeAreaPaddingBottom, "20"),
            ],
        ));
        let bottom_reader = vec![(StyleId::PaddingBottom, observed(Edge::Bottom, Some(0.0)))];
        ops.push(style(
            5,
            bottom_reader.clone(),
            &[(StyleId::Height, "844"), (StyleId::FlexShrink, "0")],
        ));
        // 80pt in-flow spacer plus 4's 20pt safe-area padding puts 4's content end 100pt below its
        // 844pt port (y = 944); out-of-flow 6 sits flush at that content end (y = 924..944) so it
        // reads the carried 20pt reservation without pushing the content end further down.
        ops.push(style(
            8,
            vec![],
            &[(StyleId::Height, "80"), (StyleId::FlexShrink, "0")],
        ));
        ops.push(style(
            6,
            bottom_reader,
            &[
                (StyleId::PositionType, "absolute"),
                (StyleId::Top, "924"),
                (StyleId::Height, "20"),
            ],
        ));
        if with_bar {
            ops.push(style(7, vec![], &bar("bottom", "40")));
        }
        ops.push(children(1, &[2]));
        ops.push(children(2, &[3]));
        ops.push(children(3, &[4]));
        ops.push(children(
            4,
            if with_bar { &[5, 8, 6, 7] } else { &[5, 8, 6] },
        ));
        let mut k = owner(390.0, 844.0, ops);
        k.set_owner_band(2, Some([0.0, 0.0, 34.0, 0.0]), &[])
            .unwrap();
        lay_out(&mut k);
        k
    };

    let without_bar = build(false);
    // `inset.padding` is `[left, top, right, bottom]`
    assert_eq!(
        without_bar
            .arena
            .inset(slot(&without_bar, 5))
            .unwrap()
            .padding[3],
        0.0,
        "port-end reader observes 0 when inner carries its own bottom reservation"
    );
    assert_eq!(
        without_bar
            .arena
            .inset(slot(&without_bar, 6))
            .unwrap()
            .padding[3],
        20.0,
        "content-end reader observes inner's 20pt bottom reservation"
    );

    let with_bar = build(true);
    assert_eq!(
        with_bar.arena.inset(slot(&with_bar, 5)).unwrap().padding[3],
        0.0,
        "port-end reader observes 0 with a same-edge bar"
    );
    assert_eq!(
        with_bar.arena.inset(slot(&with_bar, 6)).unwrap().padding[3],
        0.0,
        "content-end reader observes 0 with a same-edge bar"
    );

    // An outer vertical scroller's drawable cross-axis pass on the right must never allow a deeper
    // horizontal scroller's `-exact-safe-area-ignore: container right` to D4-pass that band into
    // its horizontal scrolling content or to D9 readers.
    let mut ops = vec![
        Op::CreateView {
            id: 3,
            node_type: NodeType::ScrollView,
        },
        Op::CreateView {
            id: 4,
            node_type: NodeType::View,
        },
    ];
    ops.extend(create(5..=7));
    ops.push(style(
        2,
        vec![],
        &[
            (StyleId::SafeAreaIgnore, "none"),
            (StyleId::Display, "flex"),
            (StyleId::FlexDirection, "column"),
            (StyleId::Height, "100%"),
        ],
    ));
    ops.push(style(3, vec![], &column(&[])));
    ops.push(style(
        4,
        vec![],
        &[
            (StyleId::Display, "flex"),
            (StyleId::FlexDirection, "column"),
            (StyleId::OverflowX, "scroll"),
            (StyleId::OverflowY, "hidden"),
            (StyleId::Height, "200"),
            (StyleId::SafeAreaIgnore, "container right"),
        ],
    ));
    ops.push(style(
        5,
        vec![],
        &[(StyleId::Height, "60"), (StyleId::SafeAreaExtend, "end")],
    ));
    ops.push(style(
        6,
        vec![],
        &[(StyleId::OverflowY, "scroll"), (StyleId::Height, "60")],
    ));
    ops.push(style(
        7,
        vec![(StyleId::PaddingRight, observed(Edge::Right, Some(0.0)))],
        &[(StyleId::Height, "40")],
    ));
    ops.push(children(1, &[2]));
    ops.push(children(2, &[3]));
    ops.push(children(3, &[4]));
    ops.push(children(4, &[5, 6, 7]));
    let mut k_iso = owner(390.0, 844.0, ops);
    k_iso.set_owner_band(2, Some(SIDE_BAND), &[]).unwrap();
    lay_out(&mut k_iso);
    assert_eq!(terms(&k_iso, 4).reach[1], 84.0);
    assert_eq!(extension(&k_iso, 5), Some([0.0; 4]));
    let deep = terms(&k_iso, 6);
    assert_eq!(deep.reach[1], 0.0);
    assert!(!deep.band_reaches[1]);
    assert_eq!(k_iso.arena.inset(slot(&k_iso, 7)).unwrap().padding[2], 0.0);
}

#[test]
fn authored_scroll_content_inset_withholds_synthesized_cross_axis_pass() {
    let mut hero = extend_edges("top right bottom left");
    hero.push((StyleId::Height, "120"));
    let strip = vec![
        (StyleId::OverflowX, "scroll"),
        (StyleId::OverflowY, "hidden"),
        (StyleId::Height, "140"),
    ];

    // A default vertical `<scroll>` whose children fit horizontally passes side bands at rest and
    // when only vertical `-exact-scroll-content-inset` is non-zero (with horizontal edges 0).
    for outer_extra in [
        vec![],
        vec![
            (StyleId::ScrollContentInsetTop, "20"),
            (StyleId::ScrollContentInsetRight, "0"),
            (StyleId::ScrollContentInsetLeft, "0"),
        ],
    ] {
        let k = owner_with(
            Some(SIDE_BAND),
            &[],
            &[(6, column(&outer_extra))],
            &[(6, 4, hero.clone()), (6, 5, strip.clone())],
            &[6],
            None,
        );
        assert_eq!(
            extension(&k, 4),
            Some([0.0, 84.0, 0.0, 120.0]),
            "{outer_extra:?}"
        );
        assert_eq!(
            terms(&k, 5).reach,
            [0.0, 84.0, 0.0, 120.0],
            "{outer_extra:?}"
        );
    }

    // Authoring a non-zero horizontal `-exact-scroll-content-inset` on that vertical `<scroll>`
    // withholds the cross-axis pass because CSS Overflow 3 pairing gives it effective `auto` on x.
    let k_inset = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, column(&[(StyleId::ScrollContentInsetRight, "20")]))],
        &[(6, 4, hero.clone()), (6, 5, strip.clone())],
        &[6],
        None,
    );
    assert_eq!(extension(&k_inset, 4), Some([0.0; 4]));
    let inner = terms(&k_inset, 5);
    assert_eq!(inner.reach, [0.0; 4]);
    assert_eq!(inner.band_reaches, [false; 4]);

    // A short explicitly authored horizontal carousel (`overflow-x: auto`, `overflow-y: hidden`)
    // never passes left/right even with zero inset and fitting content, and passes top/bottom only
    // when no vertical `-exact-scroll-content-inset` is authored.
    let build_carousel = |inset_bottom: Option<&str>| {
        let mut ops: Vec<Op> = (3..=6).map(|id| create(id..=id).remove(0)).collect();
        ops.push(style(
            2,
            vec![],
            &[
                (StyleId::SafeAreaIgnore, "none"),
                (StyleId::Display, "flex"),
                (StyleId::FlexDirection, "column"),
                (StyleId::Height, "100%"),
            ],
        ));
        let mut patch = StyleProps::default();
        for (row, val) in [
            (StyleId::FlexGrow, StyleValue::Number(1.0)),
            (StyleId::Display, StyleValue::Text("flex".into())),
            (StyleId::FlexDirection, StyleValue::Text("column".into())),
            (StyleId::OverflowX, StyleValue::Text("auto".into())),
            (StyleId::OverflowY, StyleValue::Text("hidden".into())),
        ] {
            patch.set_dynamic(row, &val).unwrap();
        }
        if let Some(b) = inset_bottom {
            patch
                .set_dynamic(
                    StyleId::ScrollContentInsetBottom,
                    &StyleValue::Number(b.parse().unwrap()),
                )
                .unwrap();
        }
        ops.push(Op::SetStyle {
            id: 6,
            patch: Box::new(patch),
        });
        let mut tall = extend_edges("top right bottom left");
        tall.push((StyleId::FlexGrow, "1"));
        ops.push(style(4, vec![], &tall));
        ops.push(children(1, &[2]));
        ops.push(children(2, &[6]));
        ops.push(children(6, &[4]));
        let mut k = owner(390.0, 844.0, ops);
        k.set_owner_band(2, Some(SIDE_BAND), &[]).unwrap();
        lay_out(&mut k);
        k
    };
    assert_eq!(
        extension(&build_carousel(None), 4),
        Some([47.0, 0.0, 34.0, 0.0])
    );
    // Any non-zero authored `-exact-scroll-content-inset` on the cross axis withholds the pass on
    // both `overflow-y: hidden` and CSS-Overflow-3-paired `overflow-y: auto`.
    assert_eq!(extension(&build_carousel(Some("12")), 4), Some([0.0; 4]));
    let mut ops: Vec<Op> = (3..=6).map(|id| create(id..=id).remove(0)).collect();
    ops.push(style(
        2,
        vec![],
        &[
            (StyleId::SafeAreaIgnore, "none"),
            (StyleId::Display, "flex"),
            (StyleId::FlexDirection, "column"),
            (StyleId::Height, "100%"),
        ],
    ));
    let mut paired = StyleProps::default();
    for (row, val) in [
        (StyleId::FlexGrow, StyleValue::Number(1.0)),
        (StyleId::Display, StyleValue::Text("flex".into())),
        (StyleId::FlexDirection, StyleValue::Text("column".into())),
        (StyleId::OverflowX, StyleValue::Text("auto".into())),
        (StyleId::ScrollContentInsetBottom, StyleValue::Number(12.0)),
    ] {
        paired.set_dynamic(row, &val).unwrap();
    }
    ops.push(Op::SetStyle {
        id: 6,
        patch: Box::new(paired),
    });
    let mut tall = extend_edges("top right bottom left");
    tall.push((StyleId::FlexGrow, "1"));
    ops.push(style(4, vec![], &tall));
    ops.push(children(1, &[2]));
    ops.push(children(2, &[6]));
    ops.push(children(6, &[4]));
    let mut k_paired = owner(390.0, 844.0, ops);
    k_paired.set_owner_band(2, Some(SIDE_BAND), &[]).unwrap();
    lay_out(&mut k_paired);
    assert_eq!(extension(&k_paired, 4), Some([0.0; 4]));
}

#[test]
fn empty_d4_pass_coexists_with_cross_axis_session_margin() {
    // On a page with right/bottom session margins and zero incoming band, `-exact-safe-area-ignore:
    // container right` on a vertical scroller creates an empty D4 interval on right; the scroller
    // still passes the 84pt session margin across its non-scrolling x axis while D9 reads 0, and
    // blocks the margin once it actually scrolls horizontally.
    let run = |extra_outer: &[(StyleId, &str)], wide_child: bool| {
        let mut k = Kernel::with_monospace();
        let mut ops = create(1..=1);
        ops.push(Op::CreateView {
            id: 2,
            node_type: NodeType::ScrollView,
        });
        ops.extend(create(3..=5));
        ops.push(style(
            1,
            vec![],
            &[
                (StyleId::Display, "flex"),
                (StyleId::FlexDirection, "column"),
                (StyleId::Height, "644"),
            ],
        ));
        let mut outer = column(&[(StyleId::SafeAreaIgnore, "container right")]);
        outer.extend_from_slice(extra_outer);
        ops.push(style(2, vec![], &outer));
        let mut ext = vec![
            (StyleId::Height, "120"),
            (StyleId::SafeAreaExtend, "end bottom"),
        ];
        if wide_child {
            ext.push((StyleId::Width, "500"));
        }
        ops.push(style(3, vec![], &ext));
        ops.push(style(
            4,
            vec![],
            &[
                (StyleId::OverflowX, "scroll"),
                (StyleId::OverflowY, "hidden"),
                (StyleId::Height, "120"),
            ],
        ));
        ops.push(style(
            5,
            vec![(StyleId::PaddingRight, observed(Edge::Right, Some(0.0)))],
            &[(StyleId::Height, "40")],
        ));
        ops.push(children(1, &[2]));
        ops.push(children(2, &[3, 4, 5]));
        ops.push(Op::AttachRoot { id: 1 });
        k.apply(0, 1, &ops).unwrap();
        k.update_session(crate::kernel::SessionUpdate {
            margins: MARGINS,
            ..Default::default()
        })
        .unwrap();
        k.compute_layout(1, Offer::definite(382.0, 644.0)).unwrap();
        k
    };

    let k = run(&[], false);
    assert_eq!(terms(&k, 2).reach, MARGINS);
    assert_eq!(extension(&k, 3), Some([0.0, 84.0, 0.0, 0.0]));
    let strip = terms(&k, 4);
    assert_eq!(strip.reach, [0.0, 84.0, 0.0, 0.0]);
    assert_eq!(strip.reserved, [None, Some(84.0), None, None]);
    assert_eq!(k.arena.inset(slot(&k, 5)).unwrap().padding[2], 0.0);

    // Explicitly scrolling x or overflowing horizontally blocks the margin.
    for k_blocked in [
        run(&[(StyleId::OverflowX, "scroll")], false),
        run(&[], true),
    ] {
        assert_eq!(extension(&k_blocked, 3), Some([0.0; 4]));
        assert_eq!(terms(&k_blocked, 4).reach, [0.0; 4]);
        assert_eq!(
            k_blocked.arena.inset(slot(&k_blocked, 5)).unwrap().padding[2],
            0.0
        );
    }
}

#[test]
fn classic_scrollbar_gutter_stops_cross_axis_pass_on_gutter_edge() {
    let mut hero = extend_edges("top right bottom left");
    hero.push((StyleId::Height, "120"));
    let strip = vec![
        (StyleId::OverflowX, "scroll"),
        (StyleId::OverflowY, "hidden"),
        (StyleId::Height, "140"),
    ];

    // LTR: a 15pt vertical classic scrollbar gutter sits on the right edge, stopping the right
    // cross-axis pass while leaving the left edge open; overlay (0 gutter) passes both.
    let mut k = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, column(&[]))],
        &[(6, 4, hero.clone()), (6, 5, strip.clone())],
        &[6],
        None,
    );
    k.set_host_cover(6, Some(crate::HostCover::Gutter([0.0, 0.0])))
        .unwrap();
    lay_out(&mut k);
    assert_eq!(extension(&k, 4), Some([0.0, 84.0, 0.0, 120.0]));
    assert_eq!(terms(&k, 5).reach, [0.0, 84.0, 0.0, 120.0]);

    k.set_host_cover(6, Some(crate::HostCover::Gutter([15.0, 0.0])))
        .unwrap();
    lay_out(&mut k);
    assert_eq!(extension(&k, 4), Some([0.0, 0.0, 0.0, 120.0]));
    let t_ltr = terms(&k, 5);
    assert_eq!(t_ltr.reach, [0.0, 0.0, 0.0, 120.0]);
    assert_eq!(t_ltr.band_reaches, [false, false, false, true]);

    // RTL: Taffy reserves the vertical gutter on the left while AppKit keeps its vertical scroller
    // on the right, so a classic vertical gutter stops horizontal cross-axis passing on both sides.
    let mut k_rtl = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, column(&[(StyleId::Direction, "rtl")]))],
        &[(6, 4, hero), (6, 5, strip)],
        &[6],
        None,
    );
    k_rtl
        .set_host_cover(6, Some(crate::HostCover::Gutter([15.0, 0.0])))
        .unwrap();
    lay_out(&mut k_rtl);
    assert_eq!(extension(&k_rtl, 4), Some([0.0; 4]));
    let t_rtl = terms(&k_rtl, 5);
    assert_eq!(t_rtl.reach, [0.0; 4]);
    assert_eq!(t_rtl.band_reaches, [false; 4]);
}

#[test]
fn settled_d14_insets_gate_cross_axis_pass_on_overlap_leading_margin_and_keyboard() {
    // 1. Unreached band overlap on the leading edge: in a 390pt ignoring owner with
    // `SIDE_BAND = [0, 84, 0, 120]`, a default vertical `<scroll>` at x = 0..310 reaches right by
    // 80 while overlapping the left 120pt band without reaching left (`settled_inset[3] = 120 !=
    // reach[3] = 0`). Resting content shifts rightward and gains travel, so right is withheld.
    let mut ops = create(3..=5);
    ops.push(Op::CreateView {
        id: 6,
        node_type: NodeType::ScrollView,
    });
    ops.push(style(
        2,
        vec![],
        &[
            (StyleId::SafeAreaIgnore, "container"),
            (StyleId::Display, "flex"),
            (StyleId::FlexDirection, "column"),
            (StyleId::Height, "100%"),
        ],
    ));
    ops.push(style(6, vec![], &column(&[(StyleId::Width, "310")])));
    ops.push(style(
        4,
        vec![],
        &[(StyleId::Height, "120"), (StyleId::SafeAreaExtend, "end")],
    ));
    ops.push(style(
        5,
        vec![],
        &[
            (StyleId::OverflowX, "scroll"),
            (StyleId::OverflowY, "hidden"),
            (StyleId::Height, "120"),
        ],
    ));
    ops.push(children(1, &[2]));
    ops.push(children(2, &[6]));
    ops.push(children(6, &[4, 5]));
    let mut k_overlap = owner(390.0, 844.0, ops);
    k_overlap
        .set_owner_band(2, Some([0.0, 84.0, 0.0, 120.0]), &[])
        .unwrap();
    lay_out(&mut k_overlap);
    assert_eq!(terms(&k_overlap, 6).reach, [0.0, 80.0, 0.0, 0.0]);
    assert_eq!(extension(&k_overlap, 4), Some([0.0; 4]));
    assert_eq!(terms(&k_overlap, 5).reach, [0.0; 4]);

    // 2. Ignored leading session margin (mirror of `empty_d4_pass_coexists_with_cross_axis_session_margin`):
    // with a left session margin of 84pt and `-exact-safe-area-ignore: container left`, the outer
    // scroller's resting content already runs into `-84` (`settled_inset[3] = 0 != reach[3] = 84`),
    // so passing left again would double-outset to `-168` and must be withheld.
    let mut k_left_margin = Kernel::with_monospace();
    let mut ops = create(1..=1);
    ops.push(Op::CreateView {
        id: 2,
        node_type: NodeType::ScrollView,
    });
    ops.extend(create(3..=4));
    ops.push(style(
        1,
        vec![],
        &[
            (StyleId::Display, "flex"),
            (StyleId::FlexDirection, "column"),
            (StyleId::Height, "644"),
        ],
    ));
    ops.push(style(
        2,
        vec![],
        &column(&[(StyleId::SafeAreaIgnore, "container left")]),
    ));
    ops.push(style(
        3,
        vec![],
        &[(StyleId::Height, "120"), (StyleId::SafeAreaExtend, "start")],
    ));
    ops.push(style(
        4,
        vec![],
        &[
            (StyleId::OverflowX, "scroll"),
            (StyleId::OverflowY, "hidden"),
            (StyleId::Height, "120"),
        ],
    ));
    ops.push(children(1, &[2]));
    ops.push(children(2, &[3, 4]));
    ops.push(Op::AttachRoot { id: 1 });
    k_left_margin.apply(0, 1, &ops).unwrap();
    k_left_margin
        .update_session(crate::kernel::SessionUpdate {
            margins: [0.0, 0.0, 34.0, 84.0],
            ..Default::default()
        })
        .unwrap();
    k_left_margin
        .compute_layout(1, Offer::definite(382.0, 644.0))
        .unwrap();
    assert_eq!(terms(&k_left_margin, 2).reach, [0.0, 0.0, 34.0, 84.0]);
    assert_eq!(extension(&k_left_margin, 3), Some([0.0; 4]));
    assert_eq!(terms(&k_left_margin, 4).reach, [0.0; 4]);

    // 3. Paired vertical axis + keyboard (`resizes-visual`): a horizontal scroller (`overflow-x:
    // auto`, unset `overflow-y` -> paired `auto`) passes top/bottom when no keyboard shows, and
    // withholds top/bottom once the docked keyboard raises its bottom D14 inset past reach.
    let build_horiz = |kb: Option<(KeyboardPolicy, f32)>| {
        let mut ops: Vec<Op> = (3..=6).map(|id| create(id..=id).remove(0)).collect();
        ops.push(style(
            2,
            vec![],
            &[
                (StyleId::SafeAreaIgnore, "none"),
                (StyleId::Display, "flex"),
                (StyleId::FlexDirection, "column"),
                (StyleId::Height, "100%"),
            ],
        ));
        let mut patch = StyleProps::default();
        for (row, val) in [
            (StyleId::FlexGrow, StyleValue::Number(1.0)),
            (StyleId::Display, StyleValue::Text("flex".into())),
            (StyleId::FlexDirection, StyleValue::Text("column".into())),
            (StyleId::OverflowX, StyleValue::Text("auto".into())),
        ] {
            patch.set_dynamic(row, &val).unwrap();
        }
        ops.push(Op::SetStyle {
            id: 6,
            patch: Box::new(patch),
        });
        let mut tall = extend_edges("top bottom");
        tall.push((StyleId::FlexGrow, "1"));
        ops.push(style(4, vec![], &tall));
        ops.push(children(1, &[2]));
        ops.push(children(2, &[6]));
        ops.push(children(6, &[4]));
        let mut k = owner(390.0, 844.0, ops);
        k.set_owner_band(2, Some(SIDE_BAND), &[]).unwrap();
        if let Some((policy, top)) = kb {
            k.set_keyboard_policy(Some(policy));
            k.set_owner_keyboard(
                2,
                Some(Keyboard {
                    frame: [0.0, top, 390.0, 844.0 - top],
                    docked: true,
                }),
            )
            .unwrap();
        }
        lay_out(&mut k);
        k
    };
    assert_eq!(
        extension(&build_horiz(None), 4),
        Some([47.0, 0.0, 34.0, 0.0])
    );
    assert_eq!(
        extension(&build_horiz(Some((KeyboardPolicy::ResizesVisual, UP))), 4),
        Some([0.0; 4])
    );
}

#[test]
fn scroll_max_cache_invalidates_when_child_overflow_grows_and_shrinks() {
    let mut hero = extend_edges("start end");
    hero.push((StyleId::Height, "120"));
    hero.push((StyleId::Width, "100%"));
    let strip = vec![
        (StyleId::OverflowX, "scroll"),
        (StyleId::OverflowY, "hidden"),
        (StyleId::Height, "140"),
    ];
    let mut k = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, column(&[]))],
        &[(6, 4, hero), (6, 5, strip)],
        &[6],
        None,
    );
    // Warm query & repeat query on the settled layout both pass side bands.
    assert_eq!(extension(&k, 4), Some([0.0, 84.0, 0.0, 120.0]));
    assert_eq!(terms(&k, 5).reach, [0.0, 84.0, 0.0, 120.0]);
    assert_eq!(extension(&k, 4), Some([0.0, 84.0, 0.0, 120.0]));

    // Growing child 4 past the 186pt scrollport invalidates the cached `scroll_max` and stops pass.
    k.apply(0, 2, &[style(4, vec![], &[(StyleId::Width, "500")])])
        .unwrap();
    lay_out(&mut k);
    assert_eq!(extension(&k, 4), Some([0.0; 4]));
    assert_eq!(terms(&k, 5).reach, [0.0; 4]);

    // Shrinking child 4 back to fit invalidates the cache again and restores the cross-axis pass.
    k.apply(0, 3, &[style(4, vec![], &[(StyleId::Width, "100%")])])
        .unwrap();
    lay_out(&mut k);
    assert_eq!(extension(&k, 4), Some([0.0, 84.0, 0.0, 120.0]));
    assert_eq!(terms(&k, 5).reach, [0.0, 84.0, 0.0, 120.0]);
}

#[test]
fn content_shorter_than_the_port_still_counts_the_keyboard_as_travel() {
    // 6 scrolls sideways and its unset `overflow-y` pairs to `auto`; its one row, 4, is 120 tall in
    // its port, so its layout overflow on y is below zero. The docked keyboard's bottom inset still
    // gives that axis travel on every host, so 6 passes no top band to 4.
    let mut ops: Vec<Op> = (3..=6).map(|id| create(id..=id).remove(0)).collect();
    ops.push(style(
        2,
        vec![],
        &[
            (StyleId::SafeAreaIgnore, "none"),
            (StyleId::Display, "flex"),
            (StyleId::FlexDirection, "column"),
            (StyleId::Height, "100%"),
        ],
    ));
    let mut patch = StyleProps::default();
    for (row, val) in [
        (StyleId::FlexGrow, StyleValue::Number(1.0)),
        (StyleId::Display, StyleValue::Text("flex".into())),
        (StyleId::FlexDirection, StyleValue::Text("column".into())),
        (StyleId::OverflowX, StyleValue::Text("auto".into())),
    ] {
        patch.set_dynamic(row, &val).unwrap();
    }
    ops.push(Op::SetStyle {
        id: 6,
        patch: Box::new(patch),
    });
    let mut short = extend_edges("top bottom");
    short.push((StyleId::Height, "120"));
    ops.push(style(4, vec![], &short));
    ops.push(children(1, &[2]));
    ops.push(children(2, &[6]));
    ops.push(children(6, &[4]));
    let mut k = owner(390.0, 844.0, ops);
    k.set_owner_band(2, Some(SIDE_BAND), &[]).unwrap();
    k.set_keyboard_policy(Some(KeyboardPolicy::ResizesVisual));
    k.set_owner_keyboard(
        2,
        Some(Keyboard {
            frame: [0.0, UP, 390.0, 844.0 - UP],
            docked: true,
        }),
    )
    .unwrap();
    lay_out(&mut k);
    assert_eq!(extension(&k, 4).map(|e| e[0]), Some(0.0));
}

#[test]
fn a_paint_only_transform_that_overflows_stops_the_pass_at_once() {
    let mut hero = extend_edges("start end");
    hero.push((StyleId::Height, "120"));
    hero.push((StyleId::Translate, "0px 0px"));
    let mut k = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, column(&[]))],
        &[(6, 4, hero)],
        &[6],
        None,
    );
    assert_eq!(extension(&k, 4), Some([0.0, 84.0, 0.0, 120.0]));
    // Moving 4 500 points sideways is paint only, with no layout pass after it, yet it overflows 6
    // on x, so the pass stops at once
    k.apply(
        0,
        2,
        &[style(4, vec![], &[(StyleId::Translate, "500px 0px")])],
    )
    .unwrap();
    assert_eq!(extension(&k, 4), Some([0.0; 4]));
}

#[test]
fn band_extra_tracks_pure_additive_stacks_and_clears_when_non_additive() {
    // A 58-point D12 bar on the owner root stacks purely onto the live band, so `band_extra[0]`
    // is 58 while `reserved[0]` is `47 + 58 = 105`.
    let k = owner_with(
        Some(BAND),
        &[],
        &[(3, bar("top", "58")), (4, scroller(&[]))],
        &[],
        &[],
        None,
    );
    let t = terms(&k, 4);
    assert_eq!(t.reserved[0], Some(105.0));
    assert_eq!(t.band_extra[0], Some(58.0));

    // A non-owner inner ancestor adding positive safe-area inset also stacks onto the live band.
    let k = owner_with(
        Some(BAND),
        &[],
        &[(
            3,
            column(&[
                (StyleId::AdditionalSafeAreaTop, "12"),
                (StyleId::FlexGrow, "1"),
            ]),
        )],
        &[(3, 4, scroller(&[]))],
        &[],
        None,
    );
    let t = terms(&k, 4);
    assert_eq!(t.reserved[0], Some(59.0));
    assert_eq!(t.band_extra[0], Some(12.0));

    // A negative ancestor inset is non-additive: `band_extra` stays `None` while `reserved` stands.
    let k = owner_with(
        Some(BAND),
        &[(StyleId::SafeAreaIgnore, "container top")],
        &[(
            3,
            column(&[
                (StyleId::AdditionalSafeAreaTop, "-10"),
                (StyleId::FlexGrow, "1"),
            ]),
        )],
        &[(3, 4, scroller(&[]))],
        &[],
        None,
    );
    let t = terms(&k, 4);
    assert_eq!(t.reserved[0], Some(37.0));
    assert_eq!(t.band_extra[0], None);

    // An owner root's own `additional_safe_area` is written to UIKit's `additionalSafeAreaInsets`
    // (`owner_writes`), so it must not be duplicated into `band_extra`.
    let k = owner_with(
        Some(BAND),
        &[(StyleId::AdditionalSafeAreaTop, "12")],
        &[(4, scroller(&[]))],
        &[],
        &[],
        None,
    );
    let t = terms(&k, 4);
    assert_eq!(t.reserved[0], Some(59.0));
    assert_eq!(t.band_extra[0], None);

    // A `region` bar replaces rather than stacks onto the live band, so `band_extra` stays `None`.
    let region_bar = vec![
        (StyleId::SafeAreaBar, "top region"),
        (StyleId::Height, "58"),
    ];
    let k = owner_with(
        Some(BAND),
        &[],
        &[(3, region_bar), (4, scroller(&[]))],
        &[],
        &[],
        None,
    );
    let t = terms(&k, 4);
    assert_eq!(t.band_extra[0], None);
}

#[test]
fn d4_passed_outer_scroller_emits_explicit_carried_depth_including_zero() {
    // 6 is a filling outer scroller that passes its top band under D4 (`-exact-safe-area-ignore: container top`);
    // Carry the zero depth in `carried[0]` while keeping `reserved[0]` and `band_extra[0]` as
    // `None` so reservation and bar provenance stay separate from D4 carry
    let mut outer = scroller(&[(StyleId::SafeAreaIgnore, "container top")]);
    outer.push((StyleId::Height, "100%"));
    let k = owner_with(
        Some([0.0; 4]),
        &[],
        &[(6, outer)],
        &[(6, 4, scroller(&[]))],
        &[],
        None,
    );
    let t = terms(&k, 4);
    assert_eq!(t.reserved[0], None);
    assert_eq!(t.carried[0], Some(0.0));
    assert_eq!(t.band_extra[0], None);
    assert!(t.band_reaches[0]);
}

#[test]
fn non_filling_scrolling_owner_root_reserves_only_its_cleared_depth() {
    // Owner root 2 scrolls vertically (`overflow-y: scroll`) and has a fixed height of 300 inside
    // an 844-point block under `BAND` ([47, 0, 34, 0]). Its bottom edge stops well short of the
    // 34-point bottom band, so its own scrolling reservation must not stretch across empty space
    // to claim the bottom band or reach past its own bottom.
    let k = owner_with(
        Some(BAND),
        &[
            (StyleId::OverflowY, "scroll"),
            (StyleId::Height, "300"),
            (StyleId::FlexGrow, "0"),
        ],
        &[(4, vec![(StyleId::Height, "1000")])],
        &[],
        &[],
        None,
    );
    let t = terms(&k, 2);
    assert_eq!(t.reach[0], 47.0);
    assert_eq!(
        t.reach[2], 0.0,
        "non-filling scrolling root does not reach the bottom band"
    );
    assert_eq!(
        t.reserved[2], None,
        "no bottom reservation stretched across empty space"
    );
}

#[test]
fn cross_axis_x_stays_steady_across_bands_and_rejects_ineligible_scrollers() {
    let child = vec![(StyleId::Height, "1000")];
    // Folded (zero side bands), unfolded (SIDE_BAND), and band-unavailable all keep cross_axis_x true.
    let k_folded = owner_with(
        Some(BAND),
        &[],
        &[(6, column(&[]))],
        &[(6, 4, child.clone())],
        &[6],
        None,
    );
    assert!(terms(&k_folded, 6).cross_axis_x, "folded vertical scroll");

    let k_open = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, column(&[]))],
        &[(6, 4, child.clone())],
        &[6],
        None,
    );
    assert!(terms(&k_open, 6).cross_axis_x, "unfolded vertical scroll");

    let k_unavailable = owner_with(
        None,
        &[],
        &[(6, column(&[]))],
        &[(6, 4, child.clone())],
        &[6],
        None,
    );
    assert!(
        terms(&k_unavailable, 6).cross_axis_x,
        "band-unavailable vertical scroll"
    );

    // Content that flows from the right keeps the insets, with a side band or without
    for band in [BAND, SIDE_BAND] {
        let rtl = column(&[(StyleId::Direction, "rtl")]);
        let k_rtl = owner_with(
            Some(band),
            &[],
            &[(6, rtl)],
            &[(6, 4, child.clone())],
            &[6],
            None,
        );
        assert!(
            !terms(&k_rtl, 6).cross_axis_x,
            "right-to-left vertical scroll, {band:?}"
        );
    }

    // Horizontal strip, authored overflow-x: auto, overflowing content, scroll-inset-adjustment: always,
    // a horizontal border and an authored side content inset all disable cross_axis_x.
    let k_strip = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(
            6,
            column(&[
                (StyleId::OverflowX, "scroll"),
                (StyleId::OverflowY, "hidden"),
            ]),
        )],
        &[(
            6,
            4,
            vec![(StyleId::Width, "200"), (StyleId::Height, "100")],
        )],
        &[6],
        None,
    );
    assert!(!terms(&k_strip, 6).cross_axis_x, "horizontal strip");

    let mut k_authored_x = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, column(&[(StyleId::OverflowY, "scroll")]))],
        &[(6, 4, child.clone())],
        &[6],
        None,
    );
    let mut patch_x = StyleProps::default();
    patch_x
        .set_dynamic(StyleId::OverflowX, &StyleValue::Text("auto".into()))
        .unwrap();
    k_authored_x
        .apply(
            1,
            2,
            &[Op::SetStyle {
                id: 6,
                patch: Box::new(patch_x),
            }],
        )
        .unwrap();
    lay_out(&mut k_authored_x);
    assert!(!terms(&k_authored_x, 6).cross_axis_x, "authored overflow-x");

    let k_wide = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, column(&[]))],
        &[(
            6,
            4,
            vec![(StyleId::Width, "500"), (StyleId::Height, "1000")],
        )],
        &[6],
        None,
    );
    assert!(
        !terms(&k_wide, 6).cross_axis_x,
        "horizontally overflowing scroll"
    );

    let k_always = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, column(&[(StyleId::ScrollInsetAdjustment, "always")]))],
        &[(6, 4, child.clone())],
        &[6],
        None,
    );
    assert!(
        !terms(&k_always, 6).cross_axis_x,
        "scroll-inset-adjustment always"
    );

    let k_bordered = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(
            6,
            column(&[
                (StyleId::BorderWidthLeft, "1"),
                (StyleId::BorderStyleLeft, "solid"),
            ]),
        )],
        &[(6, 4, child.clone())],
        &[6],
        None,
    );
    assert!(
        !terms(&k_bordered, 6).cross_axis_x,
        "bordered vertical scroll"
    );

    let k_side_inset = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(6, column(&[(StyleId::ScrollContentInsetLeft, "24")]))],
        &[(6, 4, child.clone())],
        &[6],
        None,
    );
    assert!(
        !terms(&k_side_inset, 6).cross_axis_x,
        "authored side content inset"
    );

    // Zoomable scrollers (`min-zoom` or `max-zoom`) keep UIKit's zoom proxy out of `cross_axis_x`.
    for (row, val, label) in [
        (StyleId::MinZoom, 1.0, "min-zoom"),
        (StyleId::MaxZoom, 4.0, "max-zoom"),
    ] {
        let mut k_zoom = owner_with(
            Some(SIDE_BAND),
            &[],
            &[(6, column(&[]))],
            &[(6, 4, child.clone())],
            &[6],
            None,
        );
        let mut patch_zoom = StyleProps::default();
        patch_zoom
            .set_dynamic(row, &StyleValue::Number(val))
            .unwrap();
        k_zoom
            .apply(
                1,
                2,
                &[Op::SetStyle {
                    id: 6,
                    patch: Box::new(patch_zoom),
                }],
            )
            .unwrap();
        lay_out(&mut k_zoom);
        assert!(!terms(&k_zoom, 6).cross_axis_x, "{label} vertical scroll");
    }

    // Horizontal overflow disables `cross_axis_x` even under `overflow-x: hidden; overflow-y: scroll`
    // because scripts can still read/write `scrollLeft`.
    let k_hidden_wide = owner_with(
        Some(SIDE_BAND),
        &[],
        &[(
            6,
            column(&[
                (StyleId::OverflowX, "hidden"),
                (StyleId::OverflowY, "scroll"),
            ]),
        )],
        &[(
            6,
            4,
            vec![(StyleId::Width, "500"), (StyleId::Height, "1000")],
        )],
        &[],
        None,
    );
    assert!(
        !terms(&k_hidden_wide, 6).cross_axis_x,
        "overflow-x hidden with horizontal overflow"
    );
}
