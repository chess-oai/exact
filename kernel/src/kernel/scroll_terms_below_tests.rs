//! Reach where a box lies at the band's inner side (LLP 1123 D13): a box laid out against the
//! inner side of the area that reaches it meets that area, and one that only lies at the inner side
//! of a band an ancestor covers, below what that ancestor lays out in the band, does not.
use super::*;

/// A macOS window's title bar and toolbar over its full-size content: the session's band.
const TITLE_BAR: [f32; 4] = [52.0, 0.0, 0.0, 0.0];

/// A page covering the session view under `band`: its root 1 an 800 by 600 flex column with
/// `root`'s rows, holding `held`, each `(id, rows)`, and `nested`, each `(parent, id, rows)` under
/// a box `held` makes. Frames are in the viewport.
fn covered(
    band: [f32; 4],
    root: &[(StyleId, &'static str)],
    held: &[(ViewId, Rows)],
    nested: &[(ViewId, ViewId, Rows)],
) -> Kernel {
    let mut k = Kernel::with_monospace();
    let mut ops = create(1..=1);
    for (id, _) in held {
        ops.extend(create(*id..=*id));
    }
    for (_, id, _) in nested {
        ops.extend(create(*id..=*id));
    }
    let mut own = vec![
        (StyleId::Display, "flex"),
        (StyleId::FlexDirection, "column"),
        (StyleId::Height, "600"),
    ];
    own.extend_from_slice(root);
    ops.push(style(1, vec![], &own));
    for (id, rows) in held {
        ops.push(style(*id, vec![], rows));
    }
    for (_, id, rows) in nested {
        ops.push(style(*id, vec![], rows));
    }
    ops.push(children(
        1,
        &held.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
    ));
    for (parent, _) in held {
        let under: Vec<ViewId> = nested
            .iter()
            .filter(|(p, _, _)| p == parent)
            .map(|(_, id, _)| *id)
            .collect();
        if !under.is_empty() {
            ops.push(children(*parent, &under));
        }
    }
    ops.push(Op::AttachRoot { id: 1 });
    k.apply(0, 1, &ops).unwrap();
    let update = crate::kernel::SessionUpdate {
        band,
        ..Default::default()
    };
    k.update_session(update).unwrap();
    k.compute_layout(1, Offer::definite(800.0, 600.0)).unwrap();
    k
}

fn header(height: &'static str) -> Rows {
    vec![
        (StyleId::Height, height),
        (StyleId::FlexShrink, "0"),
        (StyleId::BackgroundColor, "#ffffff"),
    ]
}

#[test]
fn a_scroller_below_a_header_that_fills_the_band_reaches_nothing() {
    // The header 2 fills the 52-point band the page covers; the list 3 starts at the band's inner
    // side, below the header, not at the window's top: it reaches nothing and the band lies over
    // none of it
    let k = covered(
        TITLE_BAR,
        &[],
        &[(2, header("52")), (3, scroller(&[]))],
        &[],
    );
    assert_eq!(frame(&k, 3), (0.0, 52.0, 800.0, 548.0));
    assert_eq!(terms(&k, 3).reach, [0.0; 4]);
    assert_eq!(k.scroll_band(k.arena.key(slot(&k, 3))), Some([0.0; 4]));
    // The header, at the window's top, reaches nothing past its box either: it lies in the band
    assert_eq!(box_reach(&k, 2), Some([0.0; 4]));
}

#[test]
fn a_scroller_at_the_windows_top_or_inside_the_band_still_reaches_it() {
    // With no header the list lies at the window's top, its box already in the whole band, which
    // lies over its top; below a header shorter than the band its edge lies inside the band, which
    // it reaches to its outer side
    let k = covered(TITLE_BAR, &[], &[(3, scroller(&[]))], &[]);
    assert_eq!(terms(&k, 3).reach, [0.0; 4]);
    assert_eq!(k.scroll_band(k.arena.key(slot(&k, 3))), Some(TITLE_BAR));
    let k = covered(
        TITLE_BAR,
        &[],
        &[(2, header("40")), (3, scroller(&[]))],
        &[],
    );
    assert_eq!(terms(&k, 3).reach, [40.0, 0.0, 0.0, 0.0]);
}

#[test]
fn a_box_below_a_bar_or_beside_a_column_that_fills_a_band_reaches_nothing_there() {
    // A 20-point bottom band filled by a footer and a 30-point left one by a column beside the
    // list: the list meets each band's inner side only, past boxes laid out in it, and so does a
    // plain fill in the list's place
    let band = [0.0, 0.0, 20.0, 30.0];
    let row = vec![
        (StyleId::Display, "flex"),
        (StyleId::FlexGrow, "1"),
        (StyleId::FlexDirection, "row"),
    ];
    let side = vec![(StyleId::Width, "30"), (StyleId::FlexShrink, "0")];
    let fill = vec![
        (StyleId::FlexGrow, "1"),
        (StyleId::BackgroundColor, "#336699"),
    ];
    for (id, rows) in [(4, scroller(&[])), (4, fill)] {
        let k = covered(
            band,
            &[],
            &[(2, row.clone()), (3, header("20"))],
            &[(2, 5, side.clone()), (2, id, rows)],
        );
        assert_eq!(frame(&k, 4), (30.0, 0.0, 770.0, 580.0));
        let reach = match k.scroll_terms(k.arena.key(slot(&k, 4))) {
            Some(t) => t.reach,
            None => box_reach(&k, 4).unwrap(),
        };
        assert_eq!(reach, [0.0; 4]);
    }
}

#[test]
fn a_reservation_below_a_header_in_the_band_starts_an_area_apart() {
    // 4 adds 20 on its top below the 52-point header: it does not join the band it lies below, so
    // the list it holds reaches its padding edge, 20 up, not the window's top
    let reserving = vec![
        (StyleId::AdditionalSafeAreaTop, "20"),
        (StyleId::FlexGrow, "1"),
        (StyleId::Display, "flex"),
        (StyleId::FlexDirection, "column"),
    ];
    let k = covered(
        TITLE_BAR,
        &[],
        &[(2, header("52")), (4, reserving)],
        &[(4, 3, scroller(&[]))],
    );
    assert_eq!(frame(&k, 3).1, 72.0);
    let t = terms(&k, 3);
    assert_eq!((t.reach[0], t.reserved[0]), (20.0, Some(20.0)));
}

#[test]
fn a_scroller_in_a_box_that_takes_the_band_and_pads_clear_of_it_reaches_nothing() {
    // In a route that clears its band, 6 takes the band on its top and pads its content clear of
    // it by the inset it reads; the list at its padding edge lies below what 6 paints in the band
    let rows = column(&[
        (StyleId::SafeAreaIgnore, "container top"),
        (StyleId::PaddingTop, "var(--exact-safe-area-inset-top)"),
    ]);
    let k = owner_with(
        Some(BAND),
        &[],
        &[(6, rows)],
        &[(6, 4, scroller(&[]))],
        &[],
        None,
    );
    assert_eq!(frame(&k, 4).1, 47.0);
    assert_eq!(terms(&k, 4).reach, [0.0, 0.0, 34.0, 0.0]);
}

/// The sides, top right bottom left, of the area that reaches `id` and whether an ancestor lies
/// across each inner side, in both of the walk's passes, which agree here.
fn walked(k: &Kernel, id: ViewId) -> ([[f32; 2]; 4], [bool; 4]) {
    use crate::kernel::area::{band_at, walk, Pass};
    let at = slot(k, id);
    let space = band_at(k, at);
    let band = space.band.unwrap();
    let observed = walk(&k.arena, at, &space, band, None, Pass::Observed);
    let drawn = walk(&k.arena, at, &space, band, None, Pass::Drawable(k));
    assert_eq!(
        (observed.sides, observed.spanned),
        (drawn.sides, drawn.spanned)
    );
    (drawn.sides, drawn.spanned)
}

#[test]
fn a_reservation_whose_padding_edge_meets_the_band_joins_it_past_its_own_border() {
    // 6 starts 5 above the root's top, the band's inner side at 28, and its 5-point border ends
    // there: its own border box lies across the band, but its padding edge meets it, so its 20
    // join the band and the list it lays out at 48 lies in one area from 0
    let rows = column(&[
        (StyleId::MarginTop, "-5"),
        (StyleId::BorderWidthTop, "5"),
        (StyleId::BorderStyleTop, "solid"),
        (StyleId::AdditionalSafeAreaTop, "20"),
    ]);
    let band = Some([28.0, 0.0, 0.0, 0.0]);
    let k = owner_with(band, &[], &[(6, rows)], &[(6, 4, scroller(&[]))], &[], None);
    assert_eq!(walked(&k, 4).0[0], [0.0, 48.0]);
}

#[test]
fn an_ancestor_that_ends_short_of_the_inner_side_does_not_lie_across_it() {
    // 6, drawn from 0 to 10 in the 28-point band with visible overflow, holds the list 4 at the
    // band's inner side: 6 ends short of that side, so the list meets the band and reaches it
    let root = [(StyleId::PositionType, "relative")];
    let wrapper = vec![
        (StyleId::PositionType, "absolute"),
        (StyleId::Top, "-28"),
        (StyleId::Height, "10"),
        (StyleId::Left, "0"),
        (StyleId::Right, "0"),
    ];
    let list = vec![
        (StyleId::OverflowY, "scroll"),
        (StyleId::PositionType, "absolute"),
        (StyleId::Top, "28"),
        (StyleId::Height, "100"),
        (StyleId::Left, "0"),
        (StyleId::Right, "0"),
    ];
    let band = Some([28.0, 0.0, 0.0, 0.0]);
    let k = owner_with(band, &root, &[(6, wrapper)], &[(6, 4, list)], &[], None);
    assert_eq!(walked(&k, 4).1[0], false);
    assert_eq!(terms(&k, 4).reach[0], 28.0);
}

/// What an ancestor of the box in [`grid`] draws through on the edge under test.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Deco {
    Plain,
    Padding,
    Border,
    Clip,
    Scroll,
    Transform,
}

/// How deep the band of [`grid`] is on its one edge, and the walk's half device pixel at 1×.
const INNER: f32 = 30.0;
const TOLERANCE: f32 = 0.5;

/// A length row's value, kept for the life of the test.
fn len(v: f32) -> &'static str {
    Box::leak(format!("{v}").into_boxed_str())
}

/// An owner whose root clears a band `INNER` deep on edge `e` alone, holding the ancestor 6,
/// absolutely placed with visible overflow, its border box from `near` to `far` in from the
/// space's edge `e`, drawn through `deco` there and reserving `reserve` on `e`, and in it the box
/// 4, `fill` a plain fill or else a scroller, placed absolutely with its edge `at` in from that
/// edge. Each placement runs along `e`'s axis; across it both boxes fill the root.
#[allow(clippy::too_many_arguments)]
fn grid(
    e: usize,
    rtl: bool,
    near: f32,
    far: f32,
    deco: Deco,
    reserve: f32,
    at: f32,
    fill: bool,
) -> Kernel {
    use StyleId::*;
    let side = [Top, Right, Bottom, Left];
    let size = [Height, Width, Height, Width];
    let cross = match e % 2 {
        0 => [Left, Right],
        _ => [Top, Bottom],
    };
    let border = match deco {
        Deco::Border => 2.0,
        _ => 0.0,
    };
    let mut a = vec![
        (PositionType, "absolute"),
        (BoxSizing, "border-box"),
        (side[e], len(near - INNER)),
        (size[e], len(far - near)),
        (cross[0], "0"),
        (cross[1], "0"),
    ];
    match deco {
        Deco::Plain => {}
        Deco::Padding => a.push((
            [PaddingTop, PaddingRight, PaddingBottom, PaddingLeft][e],
            "6",
        )),
        Deco::Border => a.extend([
            (
                [
                    BorderWidthTop,
                    BorderWidthRight,
                    BorderWidthBottom,
                    BorderWidthLeft,
                ][e],
                "2",
            ),
            (
                [
                    BorderStyleTop,
                    BorderStyleRight,
                    BorderStyleBottom,
                    BorderStyleLeft,
                ][e],
                "solid",
            ),
        ]),
        Deco::Clip => a.extend([(OverflowX, "hidden"), (OverflowY, "hidden")]),
        Deco::Scroll => a.extend([(OverflowX, "scroll"), (OverflowY, "scroll")]),
        Deco::Transform => a.push((Translate, "1px 1px")),
    }
    if reserve > 0.0 {
        let added = [
            AdditionalSafeAreaTop,
            AdditionalSafeAreaRight,
            AdditionalSafeAreaBottom,
            AdditionalSafeAreaLeft,
        ];
        a.push((added[e], len(reserve)));
    }
    let mut b = vec![
        (PositionType, "absolute"),
        (side[e], len(at - near - border)),
        (size[e], "100"),
        (cross[0], "0"),
        (cross[1], "0"),
    ];
    b.push(match fill {
        true => (BackgroundColor, "#336699"),
        false => (OverflowY, "scroll"),
    });
    let mut root = vec![(PositionType, "relative")];
    if rtl {
        root.push((Direction, "rtl"));
    }
    let mut band = [0.0; 4];
    band[e] = INNER;
    let root: &'static [(StyleId, &'static str)] = Box::leak(root.into_boxed_slice());
    owner_with(Some(band), root, &[(6, a)], &[(6, 4, b)], &[], None)
}

/// How far in from the space's edge `e` the near and far edges of [`grid`]'s ancestor 6 and the
/// near edge of its box 4 lie, as laid out.
fn placed(k: &Kernel, e: usize) -> (f32, f32, f32) {
    let space = crate::kernel::area::band_at(k, slot(k, 4));
    let extent = if e % 2 == 0 {
        space.size.1
    } else {
        space.size.0
    };
    let (a, b) = (
        space.edges(&k.arena, slot(k, 6)),
        space.edges(&k.arena, slot(k, 4)),
    );
    (a[e], extent - a[(e + 2) % 4], b[e])
}

/// The reach of the box 4 of [`grid`], a scroller's from its terms and a fill's from `box_reach`.
fn grid_reach(k: &Kernel, fill: bool) -> [f32; 4] {
    match fill {
        true => box_reach(k, 4).unwrap(),
        false => terms(k, 4).reach,
    }
}

#[test]
fn an_ancestor_lies_across_the_inner_side_where_it_starts_outside_it_and_reaches_it() {
    // The rule: an ancestor lies across the area's inner side on an edge where its border box
    // starts more than half a device pixel outside that side and ends no more than half a pixel
    // short of it; a box at that side, within half a pixel, then does not meet the area, and one
    // inside the area does, unless it is a plain fill reaching under `auto`, which paints where
    // the ancestor lays it out. Each edge, either direction, the ancestor's near and far edges
    // either side of the inner side and within and past the half pixel, the box at, inside and
    // outside the side, a plain fill or a scroller, under an ancestor that is plain, padded,
    // bordered, clipping, scrolling or transformed
    let offsets = [-10.0, -1.0, -0.25, 0.0, 0.25, 10.0];
    let decos = [
        Deco::Plain,
        Deco::Padding,
        Deco::Border,
        Deco::Clip,
        Deco::Scroll,
        Deco::Transform,
    ];
    let mut rows = 0;
    for e in 0..4 {
        for rtl in [false, true] {
            for (&dn, &df) in offsets
                .iter()
                .flat_map(|n| offsets.iter().map(move |f| (n, f)))
            {
                let thick = 6.0f32;
                if df - dn < thick {
                    continue;
                }
                let (near, far) = (INNER + dn, INNER + df);
                for deco in decos {
                    for db in [-1.0, -0.25, 0.0, 0.25, 1.0] {
                        for fill in [false, true] {
                            let k = grid(e, rtl, near, far, deco, 0.0, INNER + db, fill);
                            // Where layout put them: as asked left to right, while right to left
                            // places an absolute box's physical `right` as its `left`
                            let (near, far, at) = placed(&k, e);
                            if !rtl {
                                assert_eq!((near, far, at), (INNER + dn, INNER + df, INNER + db));
                            }
                            let spans = near < INNER - TOLERANCE && far >= INNER - TOLERANCE;
                            let meets =
                                at <= INNER + TOLERANCE && !(spans && at >= INNER - TOLERANCE);
                            let stop = match deco {
                                Deco::Border => near + 2.0,
                                Deco::Clip | Deco::Transform => near,
                                _ => 0.0,
                            };
                            let mut want = [0.0; 4];
                            if meets && deco != Deco::Scroll && !(fill && spans) {
                                want[e] = (at - stop.max(0.0)).max(0.0);
                            }
                            let case = format!(
                                "edge {e} rtl {rtl} near {near} far {far} {deco:?} at {at} fill {fill}"
                            );
                            let (sides, spanned) = walked(&k, 4);
                            match deco {
                                Deco::Scroll => assert_eq!(sides[e], [0.0, 0.0], "{case}"),
                                _ => assert_eq!(
                                    (sides[e], spanned[e]),
                                    ([0.0, INNER], spans),
                                    "{case}"
                                ),
                            }
                            assert_eq!(grid_reach(&k, fill), want, "{case}");
                            rows += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(rows > 1000, "{rows}");
}

#[test]
fn an_ancestors_reservation_joins_the_band_by_its_padding_edge_before_its_own_border_spans() {
    // A reserving ancestor sets the area past its padding edge first: that edge, at or inside the
    // band's inner side within half a pixel, joins the band whatever its border box does, and the
    // box laid at the reservation's inner side meets the area; past the half pixel it starts an
    // area apart. Each edge, the ancestor's near edge either side of the inner side, with and
    // without a border between its border and padding edges
    for e in 0..4 {
        for dn in [-10.0, -2.0, -0.25, 0.0, 0.25, 2.0, 10.0] {
            for deco in [Deco::Plain, Deco::Border] {
                let border = if deco == Deco::Border { 2.0 } else { 0.0 };
                let near = INNER + dn;
                let pe = near + border;
                let joins = pe <= INNER + TOLERANCE;
                let inner = pe + (INNER - pe).clamp(0.0, INNER) + 20.0;
                let outer = if joins { 0.0f32.min(pe) } else { pe };
                let k = grid(e, false, near, near + 300.0, deco, 20.0, inner, false);
                let case = format!("edge {e} near {near} {deco:?}");
                let (sides, spanned) = walked(&k, 4);
                assert_eq!((sides[e], spanned[e]), ([outer, inner], false), "{case}");
                let stop = if deco == Deco::Border { pe } else { 0.0 };
                assert_eq!(terms(&k, 4).reach[e], inner - outer.max(stop), "{case}");
            }
        }
    }
}

#[test]
fn a_plain_fill_laid_out_in_the_band_paints_where_it_lies() {
    // A 1-point translucent hairline at the bottom of the white header that fills the 52-point
    // title bar: its top edge lies inside the band, but the header lays it out there, so it
    // reaches nothing and the header's white shows over the band; the header, at the window's
    // top, reaches nothing either. Named edges and an extension still reach, as asked
    let header = vec![
        (StyleId::Height, "52"),
        (StyleId::FlexShrink, "0"),
        (StyleId::BackgroundColor, "#ffffff"),
        (StyleId::PositionType, "relative"),
    ];
    let hairline = |rows: &[(StyleId, &'static str)]| {
        let mut all = vec![
            (StyleId::PositionType, "absolute"),
            (StyleId::Left, "0"),
            (StyleId::Right, "0"),
            (StyleId::Bottom, "0"),
            (StyleId::Height, "1"),
            (StyleId::BackgroundColor, "rgba(0, 0, 0, 0.06)"),
        ];
        all.extend_from_slice(rows);
        all
    };
    let at = |rows: &[(StyleId, &'static str)]| {
        covered(
            TITLE_BAR,
            &[],
            &[(2, header.clone()), (3, scroller(&[]))],
            &[(2, 4, hairline(rows))],
        )
    };
    let k = at(&[]);
    assert_eq!(frame(&k, 4).1, 51.0);
    assert_eq!(box_reach(&k, 4), Some([0.0; 4]));
    assert_eq!(box_reach(&k, 2), Some([0.0; 4]));
    assert_eq!(
        box_reach(&at(&reach("top")), 4),
        Some([51.0, 0.0, 0.0, 0.0])
    );
    let extend = [(StyleId::SafeAreaExtend, "top")];
    assert_eq!(extension(&at(&extend), 4), Some([51.0, 0.0, 0.0, 0.0]));
    // A page's own fill in the band on every edge, under the root that covers it
    for e in 0..4 {
        let mut band = [0.0; 4];
        band[e] = 20.0;
        let side = [StyleId::Top, StyleId::Right, StyleId::Bottom, StyleId::Left];
        let size = [
            StyleId::Height,
            StyleId::Width,
            StyleId::Height,
            StyleId::Width,
        ];
        let cross = match e % 2 {
            0 => [StyleId::Left, StyleId::Right],
            _ => [StyleId::Top, StyleId::Bottom],
        };
        let fill = vec![
            (StyleId::PositionType, "absolute"),
            (side[e], "10"),
            (size[e], "40"),
            (cross[0], "0"),
            (cross[1], "0"),
            (StyleId::BackgroundColor, "#336699"),
        ];
        let root = [(StyleId::PositionType, "relative")];
        let k = covered(band, &root, &[(2, fill)], &[]);
        assert_eq!(box_reach(&k, 2), Some([0.0; 4]), "edge {e}");
    }
}
