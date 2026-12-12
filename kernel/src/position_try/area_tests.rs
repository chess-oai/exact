use super::*;
type Margins = [f32; 4];
type Rect4 = Rect;

fn place(
    area: &str,
    fallbacks: &str,
    rtl: bool,
    margins: Margins,
    anchor: Rect4,
    size: (f32, f32),
    viewport: (f32, f32),
) -> (f32, f32) {
    let mut style = StyleProps::default();
    style
        .set_dynamic(StyleId::PositionArea, &crate::StyleValue::Text(area.into()))
        .unwrap();
    style
        .set_dynamic(
            StyleId::PositionTryFallbacks,
            &crate::StyleValue::Text(fallbacks.into()),
        )
        .unwrap();
    style.direction = if rtl { Direction::Rtl } else { Direction::Ltr };
    [
        style.margin_top,
        style.margin_right,
        style.margin_bottom,
        style.margin_left,
    ] = margins.map(Dimension::Points);
    origin(
        &style,
        &Env::default(),
        style.direction,
        anchor,
        size,
        viewport,
        &mut History::default(),
    )
}

#[test]
fn last_successful_option_survives_more_room_but_resets_for_size_and_style() {
    let mut history = History::default();
    let env = Env::default();
    let mut style = StyleProps::default();
    let anchor = (100., 170., 40., 20.);
    assert_eq!(
        origin(
            &style,
            &env,
            Direction::Ltr,
            anchor,
            (80., 50.),
            (300., 200.),
            &mut history
        ),
        (100., 120.)
    );
    assert_eq!(history.choice, 1);
    assert_eq!(
        origin(
            &style,
            &env,
            Direction::Ltr,
            (100., 20., 40., 20.),
            (80., 50.),
            (300., 60.),
            &mut history
        ),
        (100., 0.)
    );
    assert_eq!(history.choice, 1);
    assert_eq!(
        origin(
            &style,
            &env,
            Direction::Ltr,
            anchor,
            (80., 50.),
            (300., 300.),
            &mut history
        ),
        (100., 120.)
    );
    assert_eq!(
        origin(
            &style,
            &env,
            Direction::Ltr,
            anchor,
            (80., 60.),
            (300., 300.),
            &mut history
        ),
        (100., 190.)
    );
    assert_eq!(history.choice, 0);
    assert_eq!(
        origin(
            &style,
            &env,
            Direction::Ltr,
            anchor,
            (80., 60.),
            (300., 200.),
            &mut history
        ),
        (100., 110.)
    );
    style.margin_top = Dimension::Points(4.);
    assert_eq!(
        origin(
            &style,
            &env,
            Direction::Ltr,
            anchor,
            (80., 60.),
            (300., 300.),
            &mut history
        ),
        (100., 194.)
    );
    assert_eq!(history.choice, 0);
}

#[test]
fn scrolling_keeps_the_sizing_region_until_another_option_wins() {
    let mut style = StyleProps::default();
    style
        .set_dynamic(
            StyleId::PositionArea,
            &crate::StyleValue::Text("bottom span-right".into()),
        )
        .unwrap();
    style
        .set_dynamic(
            StyleId::PositionTryFallbacks,
            &crate::StyleValue::Text("flip-block".into()),
        )
        .unwrap();
    let env = Env::default();
    let mut history = History::default();
    let place = |anchor, scroll, history: &mut History| {
        super::place(
            &style,
            &env,
            Direction::Ltr,
            anchor,
            (400., 600.),
            scroll,
            history,
            |block| {
                let size = (block.width.length() / 2., block.height.length() / 2.);
                Ok::<_, ()>(BlockMeasure {
                    border: size,
                    used: size,
                    margin: [0.; 4],
                    ..Default::default()
                })
            },
        )
        .unwrap()
    };
    let first = place((100., 100., 40., 20.), (0., 0.), &mut history);
    assert_eq!(first.origin, (100., 120.));
    assert_eq!(first.block.unwrap().height, BlockAxis::Region(480.));
    let scrolled = place((100., 40., 40., 20.), (0., 60.), &mut history);
    assert_eq!(scrolled.origin, (100., 60.));
    assert_eq!(scrolled.block, first.block);
    let flipped = place((100., 500., 40., 20.), (0., -400.), &mut history);
    assert_eq!(history.choice, 1);
    assert_eq!(flipped.origin, (100., 250.));
    assert_eq!(flipped.block.unwrap().height, BlockAxis::Region(500.));
    let scrolled = place((100., 440., 40., 20.), (0., -340.), &mut history);
    assert_eq!(scrolled.origin, (100., 190.));
    assert_eq!(scrolled.block, flipped.block);
}

#[test]
fn defaults_authored_areas_and_margins() {
    let env = Env::default();
    let mut s = StyleProps::default().with_rows(|rows| {
        rows.margin_top = Dimension::Points(4.);
    });
    assert_eq!(
        origin(
            &s,
            &env,
            Direction::Ltr,
            (100., 80., 40., 20.),
            (80., 50.),
            (300., 200.),
            &mut History::default()
        ),
        (100., 104.)
    );
    // Default area reads the containing block's direction, not the popover's own.
    s.direction = Direction::Rtl;
    assert_eq!(
        origin(
            &s,
            &env,
            Direction::Ltr,
            (100., 80., 40., 20.),
            (80., 50.),
            (300., 200.),
            &mut History::default()
        ),
        (100., 104.)
    );
    s.direction = Direction::Ltr;
    assert_eq!(
        origin(
            &s,
            &env,
            Direction::Rtl,
            (100., 80., 40., 20.),
            (80., 50.),
            (300., 200.),
            &mut History::default()
        ),
        (60., 104.)
    );
    s.position_area = crate::PositionArea::TopSpanLeft;
    s.mask.set(StyleId::PositionArea);
    s.margin_bottom = Dimension::Points(6.);
    assert_eq!(
        origin(
            &s,
            &env,
            Direction::Rtl,
            (100., 80., 40., 20.),
            (80., 50.),
            (300., 200.),
            &mut History::default()
        ),
        (60., 24.)
    );
}

#[test]
fn flip_start_and_percent_margins_agree_between_physical_and_logical_twins() {
    // LTR doc + RTL popover: both `right` and `inline-end` flip below to (320, 270).
    // RTL doc + LTR popover: both `left` and `inline-end` flip below to (0, 270).
    for (cb, pop_dir, anchor, areas, at) in [
        (
            Direction::Ltr,
            Direction::Rtl,
            (350., 250., 40., 20.),
            [PositionArea::Right, PositionArea::InlineEnd],
            (320., 270.),
        ),
        (
            Direction::Rtl,
            Direction::Ltr,
            (10., 250., 40., 20.),
            [PositionArea::Left, PositionArea::InlineEnd],
            (0., 270.),
        ),
    ] {
        for area in areas {
            let style = StyleProps::default().with_rows(|rows| {
                rows.direction = pop_dir;
                rows.position_area = area;
                rows.position_try_fallbacks =
                    crate::position_try::PositionTryFallbacks::parse("flip-start").unwrap();
                rows.mask.set(StyleId::PositionArea);
                rows.mask.set(StyleId::PositionTryFallbacks);
            });
            assert_eq!(
                origin(
                    &style,
                    &Env::default(),
                    cb,
                    anchor,
                    (80., 80.),
                    (400., 600.),
                    &mut History::default()
                ),
                at,
                "{area:?} cb={cb:?} pop={pop_dir:?}"
            );
        }
    }
    // Percentage margins resolve identically for physical and logical twins
    // when laid out in each option's region via `place`.
    for (anchor_x, expected_y) in [(120., 182.), (320., 172.)] {
        for area in [
            PositionArea::TopSpanRight,
            PositionArea::BlockStartSpanInlineEnd,
        ] {
            let style = StyleProps::default().with_rows(|rows| {
                rows.position_area = area;
                rows.position_try_fallbacks =
                    crate::position_try::PositionTryFallbacks::parse("flip-inline").unwrap();
                rows.margin_bottom = Dimension::Percent(10.);
                rows.mask.set(StyleId::PositionArea);
                rows.mask.set(StyleId::PositionTryFallbacks);
                rows.mask.set(StyleId::MarginBottom);
            });
            let env = Env::default();
            let (_, y) = super::place(
                &style,
                &env,
                Direction::Ltr,
                (anchor_x, 250., 60., 30.),
                (400., 600.),
                (0., 0.),
                &mut History::default(),
                |block| {
                    let basis = block.width.length();
                    let margins = [
                        style.margin_top.clone(),
                        style.margin_right.clone(),
                        style.margin_bottom.clone(),
                        style.margin_left.clone(),
                    ]
                    .map(|d| d.at_basis(&env, basis));
                    Ok::<_, ()>(BlockMeasure {
                        border: (120., 40.),
                        used: (120., 40.),
                        margin: block.tactic.0.map(|i| margins[usize::from(i)]),
                        ..Default::default()
                    })
                },
            )
            .unwrap()
            .origin;
            assert_eq!(y, expected_y, "{area:?} anchor_x={anchor_x}");
        }
    }
    // Without a host block, `origin` leaves unresolved percentage margins at zero
    // across viewport widths while keeping point margins.
    for (area, expected_x) in [
        (PositionArea::None, 106.),
        (PositionArea::Bottom, 83.),
        (PositionArea::BlockEnd, 83.),
    ] {
        let style = StyleProps::default().with_rows(|rows| {
            rows.position_area = area;
            rows.margin_top = Dimension::Percent(4.);
            rows.margin_left = Dimension::Points(6.);
            rows.mask.set(StyleId::PositionArea);
            rows.mask.set(StyleId::MarginTop);
            rows.mask.set(StyleId::MarginLeft);
        });
        for viewport_w in [400., 640.] {
            let (x, y) = origin(
                &style,
                &Env::default(),
                Direction::Ltr,
                (100., 144., 40., 16.),
                (80., 32.),
                (viewport_w, 320.),
                &mut History::default(),
            );
            assert_eq!(
                (x, y),
                (expected_x, 160.),
                "{area:?} viewport_w={viewport_w}"
            );
        }
    }
}

#[test]
fn logical_areas_resolve_to_their_physical_twins_and_ignore_popover_direction() {
    // Every logical twin, its physical resolution in LTR and RTL, and the
    // Chromium oracle origin for a 120×40 popover anchored to (160, 250, 60, 30)
    // in a 400×600 viewport (host/web/tests/position-area-logical.test.mjs).
    let logical = [
        (
            "block-end span-inline-end",
            "bottom span-right",
            (160., 280.),
            "bottom span-left",
            (100., 280.),
        ),
        ("block-end", "bottom", (130., 280.), "bottom", (130., 280.)),
        (
            "block-end span-all",
            "bottom span-all",
            (130., 280.),
            "bottom span-all",
            (130., 280.),
        ),
        (
            "block-start span-inline-end",
            "top span-right",
            (160., 210.),
            "top span-left",
            (100., 210.),
        ),
        ("block-start", "top", (130., 210.), "top", (130., 210.)),
        (
            "block-start span-all",
            "top span-all",
            (130., 210.),
            "top span-all",
            (130., 210.),
        ),
        (
            "inline-end span-block-end",
            "right span-bottom",
            (220., 250.),
            "left span-bottom",
            (40., 250.),
        ),
        (
            "block-end span-inline-start",
            "bottom span-left",
            (100., 280.),
            "bottom span-right",
            (160., 280.),
        ),
        (
            "block-start span-inline-start",
            "top span-left",
            (100., 210.),
            "top span-right",
            (160., 210.),
        ),
        ("inline-start", "left", (40., 245.), "right", (220., 245.)),
        ("inline-end", "right", (220., 245.), "left", (40., 245.)),
        (
            "inline-start span-block-start",
            "left span-top",
            (40., 240.),
            "right span-top",
            (220., 240.),
        ),
        (
            "inline-start span-block-end",
            "left span-bottom",
            (40., 250.),
            "right span-bottom",
            (220., 250.),
        ),
        (
            "inline-start span-all",
            "left span-all",
            (40., 245.),
            "right span-all",
            (220., 245.),
        ),
        (
            "inline-end span-block-start",
            "right span-top",
            (220., 240.),
            "left span-top",
            (40., 240.),
        ),
        (
            "inline-end span-all",
            "right span-all",
            (220., 245.),
            "left span-all",
            (40., 245.),
        ),
        (
            "block-start inline-start",
            "top left",
            (40., 210.),
            "top right",
            (220., 210.),
        ),
        (
            "block-start inline-end",
            "top right",
            (220., 210.),
            "top left",
            (40., 210.),
        ),
        (
            "block-end inline-start",
            "bottom left",
            (40., 280.),
            "bottom right",
            (220., 280.),
        ),
        (
            "block-end inline-end",
            "bottom right",
            (220., 280.),
            "bottom left",
            (40., 280.),
        ),
    ];
    let (anchor, size, viewport, env) = (
        (160., 250., 60., 30.),
        (120., 40.),
        (400., 600.),
        Env::default(),
    );
    for (name, ltr_name, ltr_at, rtl_name, rtl_at) in logical {
        let area = PositionArea::from_name(name).unwrap();
        let ltr = PositionArea::from_name(ltr_name).unwrap();
        let rtl = PositionArea::from_name(rtl_name).unwrap();
        assert_eq!(resolve(area, Direction::Ltr), ltr, "{name} in ltr");
        assert_eq!(resolve(area, Direction::Rtl), rtl, "{name} in rtl");
        assert_eq!(resolve(ltr, Direction::Ltr), ltr);
        assert_eq!(resolve(rtl, Direction::Rtl), rtl);
        for (cb, twin, expected) in [(Direction::Ltr, ltr, ltr_at), (Direction::Rtl, rtl, rtl_at)] {
            for pop_dir in [Direction::Ltr, Direction::Rtl] {
                for candidate in [area, twin] {
                    let mut style = StyleProps::default();
                    style.position_area = candidate;
                    style.mask.set(StyleId::PositionArea);
                    style.direction = pop_dir;
                    assert_eq!(
                        origin(
                            &style,
                            &env,
                            cb,
                            anchor,
                            size,
                            viewport,
                            &mut History::default()
                        ),
                        expected,
                        "{candidate:?} cb={cb:?} pop={pop_dir:?}"
                    );
                }
            }
        }
    }
    // Every enum value resolves idempotently to one of the 22 physical/neutral variants.
    let logical_names: Vec<_> = logical.iter().map(|r| r.0).collect();
    assert_eq!(StyleId::PositionArea.enum_names().len(), 42);
    for &name in StyleId::PositionArea.enum_names() {
        let area = PositionArea::from_name(name).unwrap();
        if !logical_names.contains(&name) {
            assert_eq!(resolve(area, Direction::Ltr), area, "{name}");
            assert_eq!(resolve(area, Direction::Rtl), area, "{name}");
        }
    }
}

#[test]
fn attempts_flip_the_base_in_order_and_keep_margins() {
    let bounds = (300., 200.);
    let size = (80., 50.);
    assert_eq!(
        place(
            "bottom span-right",
            DEFAULT_FALLBACKS,
            false,
            [4., 3., 6., 2.],
            (250., 170., 40., 20.),
            size,
            bounds
        ),
        (208., 116.)
    );
    assert_eq!(
        flipped("flip-start flip-block", (1, 2), [1., 2., 3., 4.], false),
        (2, -1, [2., 3., 4., 1.])
    );
    assert_eq!(
        flipped("flip-block flip-start", (1, 2), [1., 2., 3., 4.], false),
        (-2, 1, [4., 1., 2., 3.])
    );
    assert_eq!(
        flipped("flip-start", (1, 2), [1., 2., 3., 4.], true),
        (-2, -1, [2., 1., 4., 3.])
    );
    assert_eq!(
        place(
            "center",
            "none",
            false,
            [0.; 4],
            (140., 90., 20., 20.),
            size,
            bounds
        ),
        (110., 75.)
    );
    assert_eq!(
        place(
            "right",
            "none",
            false,
            [0.; 4],
            (280., 80., 20., 20.),
            size,
            bounds
        ),
        (220., 65.)
    );
    assert_eq!(
        place(
            "center",
            "none",
            true,
            [0.; 4],
            (140., 90., 20., 20.),
            (400., 250.),
            bounds
        ),
        (-100., 0.)
    );
    // An anchor outside the viewport takes its area there, and the
    // overflow limit with it: the box is not drawn back in (Chrome 158).
    assert_eq!(
        place(
            "bottom span-right",
            "none",
            false,
            [0.; 4],
            (-60., 180., 20., 20.),
            size,
            bounds
        ),
        (-60., 150.)
    );
    assert_eq!(
        place(
            "bottom span-right",
            "none",
            false,
            [0.; 4],
            (340., 180., 20., 20.),
            size,
            bounds
        ),
        (280., 150.)
    );
}

#[test]
fn from_css_normalizes_case_and_css_whitespace_preserving_order() {
    for (input, expected) in [
        (
            "block-end  span-inline-end",
            PositionArea::BlockEndSpanInlineEnd,
        ),
        (
            "BLOCK-END span-inline-end",
            PositionArea::BlockEndSpanInlineEnd,
        ),
        (
            "\tBlock-End\n\r\u{000C}Span-Inline-End ",
            PositionArea::BlockEndSpanInlineEnd,
        ),
        ("  NONE  ", PositionArea::None),
        ("CENTER", PositionArea::Center),
        ("  TOP   SPAN-RIGHT ", PositionArea::TopSpanRight),
    ] {
        assert_eq!(PositionArea::from_css(input), Some(expected), "{input:?}");
        let mut style = StyleProps::default();
        style
            .set_dynamic(
                StyleId::PositionArea,
                &crate::StyleValue::Text(input.into()),
            )
            .unwrap_or_else(|e| panic!("{input:?}: {e:?}"));
        assert_eq!(style.position_area, expected, "{input:?}");
    }
    for refused in [
        "",
        "   ",
        "span-inline-end block-end",
        "SPAN-INLINE-END  BLOCK-END",
        "block-end span-inline-end extra",
        "block-end\u{000B}span-inline-end",
        "block-end\u{00A0}span-inline-end",
        "self-inline-end",
        "x-start",
        "start",
    ] {
        assert_eq!(PositionArea::from_css(refused), None, "{refused:?}");
        let mut style = StyleProps::default();
        assert!(
            style
                .set_dynamic(
                    StyleId::PositionArea,
                    &crate::StyleValue::Text(refused.into()),
                )
                .is_err(),
            "{refused:?}"
        );
    }
}

#[test]
fn document_direction_change_retains_unchanged_fitting_fallback() {
    let env = Env::default();
    let viewport = (400., 600.);
    // An explicitly LTR popover with `bottom` + `flip-block` flips above near the
    // bottom edge, stays above when moved to y=250, and stays above when only the
    // document turns RTL (matching Chromium).
    for area in [PositionArea::Bottom, PositionArea::BlockEnd] {
        let mut style = StyleProps::default();
        style.direction = Direction::Ltr;
        style.position_area = area;
        style.position_try_fallbacks =
            crate::position_try::PositionTryFallbacks::parse("flip-block").unwrap();
        style.mask.set(StyleId::PositionArea);
        style.mask.set(StyleId::PositionTryFallbacks);
        let mut history = History::default();
        assert_eq!(
            origin(
                &style,
                &env,
                Direction::Ltr,
                (160., 565., 60., 25.),
                (80., 40.),
                viewport,
                &mut history,
            ),
            (150., 525.),
            "{area:?} open near bottom"
        );
        assert_eq!(history.choice, 1);
        assert_eq!(
            origin(
                &style,
                &env,
                Direction::Ltr,
                (160., 250., 60., 25.),
                (80., 40.),
                viewport,
                &mut history,
            ),
            (150., 210.),
            "{area:?} stays above after anchor moves"
        );
        assert_eq!(history.choice, 1);
        assert_eq!(
            origin(
                &style,
                &env,
                Direction::Rtl,
                (160., 250., 60., 25.),
                (80., 40.),
                viewport,
                &mut history,
            ),
            (150., 210.),
            "{area:?} retains fitting flip-block when document turns RTL"
        );
        assert_eq!(history.choice, 1);
    }
    // `flip-inline` on a physical area is also invariant under direction.
    let mut inline_style = StyleProps::default();
    inline_style.direction = Direction::Ltr;
    inline_style.position_area = PositionArea::BottomSpanRight;
    inline_style.position_try_fallbacks =
        crate::position_try::PositionTryFallbacks::parse("flip-inline").unwrap();
    inline_style.mask.set(StyleId::PositionArea);
    inline_style.mask.set(StyleId::PositionTryFallbacks);
    let mut history = History::default();
    assert_eq!(
        origin(
            &inline_style,
            &env,
            Direction::Ltr,
            (350., 250., 40., 25.),
            (120., 40.),
            viewport,
            &mut history,
        ),
        (270., 275.)
    );
    assert_eq!(history.choice, 1);
    assert_eq!(
        origin(
            &inline_style,
            &env,
            Direction::Rtl,
            (160., 250., 40., 25.),
            (120., 40.),
            viewport,
            &mut history,
        ),
        (80., 275.)
    );
    assert_eq!(history.choice, 1);
    // `block-end span-inline-end` + `flip-block` retains the fitting flip across
    // LTR -> RTL and remeasures it in the new direction (`top span-left` at (140, 210)),
    // matching Chromium instead of resetting to base `(140, 275)`.
    let mut logical_block = StyleProps::default();
    logical_block.position_area = PositionArea::BlockEndSpanInlineEnd;
    logical_block.position_try_fallbacks =
        crate::position_try::PositionTryFallbacks::parse("flip-block").unwrap();
    logical_block.mask.set(StyleId::PositionArea);
    logical_block.mask.set(StyleId::PositionTryFallbacks);
    let mut history = History::default();
    assert_eq!(
        origin(
            &logical_block,
            &env,
            Direction::Ltr,
            (160., 565., 60., 25.),
            (80., 40.),
            viewport,
            &mut history,
        ),
        (160., 525.)
    );
    assert_eq!(history.choice, 1);
    assert_eq!(
        origin(
            &logical_block,
            &env,
            Direction::Ltr,
            (160., 250., 60., 25.),
            (80., 40.),
            viewport,
            &mut history,
        ),
        (160., 210.)
    );
    assert_eq!(history.choice, 1);
    assert_eq!(
        origin(
            &logical_block,
            &env,
            Direction::Rtl,
            (160., 250., 60., 25.),
            (80., 40.),
            viewport,
            &mut history,
        ),
        (140., 210.),
        "logical block-end span-inline-end retains fitting flip-block in RTL"
    );
    assert_eq!(history.choice, 1);
    // Switching to the matching physical twin keeps the fallback; a different area resets.
    logical_block.position_area = PositionArea::BottomSpanLeft;
    assert_eq!(
        origin(
            &logical_block,
            &env,
            Direction::Rtl,
            (160., 250., 60., 25.),
            (80., 40.),
            viewport,
            &mut history
        ),
        (140., 210.)
    );
    assert_eq!(history.choice, 1);
    logical_block.position_area = PositionArea::BottomSpanRight;
    assert_eq!(
        origin(
            &logical_block,
            &env,
            Direction::Rtl,
            (160., 250., 60., 25.),
            (80., 40.),
            viewport,
            &mut history
        ),
        (160., 275.)
    );
    assert_eq!(history.choice, 0);

    // `block-end span-inline-end` + `flip-inline` retains `choice=1` when it still
    // fits in RTL, and falls back to base (`choice=0`) when the flipped side overflows.
    let mut logical_inline = StyleProps::default();
    logical_inline.position_area = PositionArea::BlockEndSpanInlineEnd;
    logical_inline.position_try_fallbacks =
        crate::position_try::PositionTryFallbacks::parse("flip-inline").unwrap();
    logical_inline.mask.set(StyleId::PositionArea);
    logical_inline.mask.set(StyleId::PositionTryFallbacks);
    let mut history = History::default();
    assert_eq!(
        origin(
            &logical_inline,
            &env,
            Direction::Ltr,
            (350., 250., 40., 25.),
            (120., 40.),
            viewport,
            &mut history,
        ),
        (270., 275.)
    );
    assert_eq!(history.choice, 1);
    assert_eq!(
        origin(
            &logical_inline,
            &env,
            Direction::Ltr,
            (160., 250., 40., 25.),
            (120., 40.),
            viewport,
            &mut history,
        ),
        (80., 275.)
    );
    assert_eq!(
        origin(
            &logical_inline,
            &env,
            Direction::Rtl,
            (160., 250., 40., 25.),
            (120., 40.),
            viewport,
            &mut history,
        ),
        (160., 275.),
        "logical flip-inline stays selected when it still fits in RTL"
    );
    assert_eq!(history.choice, 1);
    // When the retained fallback overflows in RTL, fall back to base (`choice=0`).
    let mut history = History::default();
    assert_eq!(
        origin(
            &logical_inline,
            &env,
            Direction::Ltr,
            (350., 250., 40., 25.),
            (120., 40.),
            viewport,
            &mut history,
        ),
        (270., 275.)
    );
    assert_eq!(history.choice, 1);
    assert_eq!(
        origin(
            &logical_inline,
            &env,
            Direction::Rtl,
            (350., 250., 40., 25.),
            (120., 40.),
            viewport,
            &mut history,
        ),
        (270., 275.)
    );
    assert_eq!(history.choice, 0);

    // Unauthored default retains a fitting fallback across LTR -> RTL and when
    // made explicit in the current direction's physical twin or logical form.
    let unauthored = StyleProps::default();
    let mut history = History::default();
    assert_eq!(
        origin(
            &unauthored,
            &env,
            Direction::Ltr,
            (160., 565., 60., 25.),
            (80., 40.),
            viewport,
            &mut history
        ),
        (160., 525.)
    );
    assert_eq!(history.choice, 1);
    assert_eq!(
        origin(
            &unauthored,
            &env,
            Direction::Rtl,
            (160., 250., 60., 25.),
            (80., 40.),
            viewport,
            &mut history
        ),
        (140., 210.)
    );
    assert_eq!(history.choice, 1);
    for (dir, same, diff, keep_at, reset_at) in [
        (
            Direction::Ltr,
            PositionArea::BottomSpanRight,
            PositionArea::BottomSpanLeft,
            (160., 210.),
            (140., 275.),
        ),
        (
            Direction::Rtl,
            PositionArea::BottomSpanLeft,
            PositionArea::BottomSpanRight,
            (140., 210.),
            (160., 275.),
        ),
    ] {
        let mut h = History::default();
        let _ = origin(
            &unauthored,
            &env,
            dir,
            (160., 565., 60., 25.),
            (80., 40.),
            viewport,
            &mut h,
        );
        assert_eq!(h.choice, 1);
        let mut explicit = StyleProps::default();
        explicit.position_area = same;
        explicit.position_try_fallbacks =
            crate::position_try::PositionTryFallbacks::parse(DEFAULT_FALLBACKS).unwrap();
        explicit.mask.set(StyleId::PositionArea);
        explicit.mask.set(StyleId::PositionTryFallbacks);
        assert_eq!(
            origin(
                &explicit,
                &env,
                dir,
                (160., 250., 60., 25.),
                (80., 40.),
                viewport,
                &mut h
            ),
            keep_at
        );
        assert_eq!(h.choice, 1);
        explicit.position_area = PositionArea::BlockEndSpanInlineEnd;
        assert_eq!(
            origin(
                &explicit,
                &env,
                dir,
                (160., 250., 60., 25.),
                (80., 40.),
                viewport,
                &mut h
            ),
            keep_at
        );
        assert_eq!(h.choice, 1);
        explicit.position_area = diff;
        assert_eq!(
            origin(
                &explicit,
                &env,
                dir,
                (160., 250., 60., 25.),
                (80., 40.),
                viewport,
                &mut h
            ),
            reset_at
        );
        assert_eq!(h.choice, 0);
    }

    // `flip-start` also retains its selected choice when it still fits in RTL
    // (`right` in LTR -> `left` in RTL, matching Chromium).
    let mut start_style = StyleProps::default();
    start_style.direction = Direction::Ltr;
    start_style.position_area = PositionArea::Bottom;
    start_style.position_try_fallbacks =
        crate::position_try::PositionTryFallbacks::parse("flip-start").unwrap();
    start_style.mask.set(StyleId::PositionArea);
    start_style.mask.set(StyleId::PositionTryFallbacks);
    let mut history = History::default();
    assert_eq!(
        origin(
            &start_style,
            &env,
            Direction::Ltr,
            (180., 560., 40., 20.),
            (80., 80.),
            viewport,
            &mut history,
        ),
        (220., 520.)
    );
    assert_eq!(history.choice, 1);
    assert_eq!(
        origin(
            &start_style,
            &env,
            Direction::Ltr,
            (180., 250., 40., 20.),
            (80., 80.),
            viewport,
            &mut history,
        ),
        (220., 220.)
    );
    assert_eq!(history.choice, 1);
    assert_eq!(
        origin(
            &start_style,
            &env,
            Direction::Rtl,
            (180., 250., 40., 20.),
            (80., 80.),
            viewport,
            &mut history,
        ),
        (100., 220.),
        "flip-start retains choice=1 and remeasures to left in RTL"
    );
    assert_eq!(history.choice, 1);
}
