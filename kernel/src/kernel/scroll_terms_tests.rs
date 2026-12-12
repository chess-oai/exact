//! A scroller's terms for its host's writer (LLP 1123 D13, D14): its reach on each edge, and
//! from the reached edge the depth of what Exact reserves there and of the keyboard it takes.
use super::*;
use crate::kernel::{Keyboard, KeyboardPolicy, ScrollTerms};

/// A box's style rows, as `style` takes them.
type Rows = Vec<(StyleId, &'static str)>;

/// The owner root 2, 390 by 844 under `band`, which it clears, a flex column filling its
/// content root with `root`'s rows, holding `held`, each `(id, rows)`, and `nested`, each
/// `(parent, id, rows)` under a box `held` makes; `scroll_views` are made as scroll views by
/// their type. Its keyboard is `keyboard`, `(policy, top)`. Frames are in the owner's space.
fn owner_with(
    band: Option<[f32; 4]>,
    root: &[(StyleId, &'static str)],
    held: &[(ViewId, Rows)],
    nested: &[(ViewId, ViewId, Rows)],
    scroll_views: &[ViewId],
    keyboard: Option<(KeyboardPolicy, f32)>,
) -> Kernel {
    let mut own = vec![
        (StyleId::SafeAreaIgnore, "none"),
        (StyleId::Display, "flex"),
        (StyleId::FlexDirection, "column"),
        (StyleId::Height, "100%"),
    ];
    own.extend_from_slice(root);
    let mut ops: Vec<Op> = (3..=9)
        .map(|id| match scroll_views.contains(&id) {
            true => Op::CreateView {
                id,
                node_type: NodeType::ScrollView,
            },
            false => create(id..=id).remove(0),
        })
        .collect();
    ops.push(style(2, vec![], &own));
    for (id, rows) in held {
        ops.push(style(*id, vec![], rows));
    }
    for (_, id, rows) in nested {
        ops.push(style(*id, vec![], rows));
    }
    ops.push(children(1, &[2]));
    ops.push(children(
        2,
        &held.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
    ));
    assert!(
        nested
            .iter()
            .all(|(parent, _, _)| held.iter().any(|(id, _)| id == parent)),
        "a nested box's parent is held"
    );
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
    let mut k = owner(390.0, 844.0, ops);
    k.set_owner_band(2, band, &[]).unwrap();
    if let Some((policy, top)) = keyboard {
        k.set_keyboard_policy(Some(policy));
        let frame = [0.0, top, 390.0, 844.0 - top];
        k.set_owner_keyboard(
            2,
            Some(Keyboard {
                frame,
                docked: true,
            }),
        )
        .unwrap();
    }
    lay_out(&mut k);
    k
}

/// [`owner_with`] for boxes the root holds alone.
fn holding(held: &[(ViewId, Rows)], keyboard: Option<(KeyboardPolicy, f32)>) -> Kernel {
    owner_with(Some(BAND), &[], held, &[], &[], keyboard)
}

const BAND: [f32; 4] = [47.0, 0.0, 34.0, 0.0];

/// The 18 Pro's keyboard, 328 points deep: its top 516 points down.
const UP: f32 = 516.0;

fn scroller(rows: &[(StyleId, &'static str)]) -> Vec<(StyleId, &'static str)> {
    let mut all = vec![(StyleId::OverflowY, "scroll"), (StyleId::FlexGrow, "1")];
    all.extend_from_slice(rows);
    all
}

/// A flex column growing to fill what its siblings leave, with `rows`.
fn column(rows: &[(StyleId, &'static str)]) -> Vec<(StyleId, &'static str)> {
    let mut all = vec![
        (StyleId::FlexGrow, "1"),
        (StyleId::Display, "flex"),
        (StyleId::FlexDirection, "column"),
    ];
    all.extend_from_slice(rows);
    all
}

/// `-exact-safe-area-reach` naming `edges`, as Contract lowers it: `edges` and the edges.
fn reach(edges: &'static str) -> [(StyleId, &'static str); 2] {
    [
        (StyleId::SafeAreaReach, "edges"),
        (StyleId::SafeAreaReachEdges, edges),
    ]
}

fn bar(edge: &'static str, depth: &'static str) -> Vec<(StyleId, &'static str)> {
    vec![(StyleId::SafeAreaBar, edge), (StyleId::Height, depth)]
}

fn terms(k: &Kernel, id: ViewId) -> ScrollTerms {
    k.scroll_terms(k.arena.key(slot(k, id))).unwrap()
}

#[test]
fn a_scroller_on_the_band_reaches_it_and_nothing_is_reserved() {
    // 4 fills the content root, 47 to 810: it reaches the band's 47 and 34, and with nothing
    // reserved its own native band is the whole container term
    let k = holding(&[(4, scroller(&[]))], None);
    assert_eq!(frame(&k, 4), (0.0, 47.0, 390.0, 763.0));
    let t = terms(&k, 4);
    assert_eq!(t.reach, [47.0, 0.0, 34.0, 0.0]);
    assert_eq!(
        (t.reserved, t.keyboard, t.container),
        ([None; 4], [0.0; 4], [true; 4])
    );
}

#[test]
fn a_scroller_between_bars_reaches_under_them_and_reserves_their_far_sides() {
    // A 50-point top bar and a 40-point bottom one: 4 runs from 97 to 770, reaches both edges
    // and reserves 47 + 50 and 34 + 40, as D14's 84 for a 50-point bar on a 34-point band
    let k = holding(
        &[
            (3, bar("top", "50")),
            (4, scroller(&[])),
            (5, bar("bottom", "40")),
        ],
        None,
    );
    assert_eq!(frame(&k, 4), (0.0, 97.0, 390.0, 673.0));
    let t = terms(&k, 4);
    assert_eq!(t.reach, [97.0, 0.0, 74.0, 0.0]);
    assert_eq!(t.reserved, [Some(97.0), None, Some(74.0), None]);
}

#[test]
fn reach_follows_the_edges_it_names_and_the_terms_start_from_the_reached_edge() {
    // `top` alone: the bottom stays at the bar's inner side, from which nothing is reserved;
    // `none`: neither edge reaches, and each bar's far side is the scroller's own edge
    let rows = |edges| {
        [
            (3, bar("top", "50")),
            (4, scroller(&reach(edges))),
            (5, bar("bottom", "40")),
        ]
    };
    let top = terms(&holding(&rows("top"), None), 4);
    assert_eq!(
        (top.reach, top.reserved),
        ([97.0, 0.0, 0.0, 0.0], [Some(97.0), None, Some(0.0), None])
    );
    let none = terms(&holding(&rows("none"), None), 4);
    assert_eq!(
        (none.reach, none.reserved),
        ([0.0; 4], [Some(0.0), None, Some(0.0), None])
    );
}

#[test]
fn start_and_end_follow_the_scrollers_direction() {
    // A 30-point left band and a 20-point right one: `start` is the left in `ltr` and the right
    // in `rtl`, `end` the other
    let band = [47.0, 20.0, 34.0, 30.0];
    let with = |edge, direction| {
        let [kind, edges] = reach(edge);
        let k = owner_with(
            Some(band),
            &[],
            &[(4, scroller(&[kind, edges, (StyleId::Direction, direction)]))],
            &[],
            &[],
            None,
        );
        terms(&k, 4).reach
    };
    assert_eq!(with("start", "ltr"), [0.0, 0.0, 0.0, 30.0]);
    assert_eq!(with("start", "rtl"), [0.0, 20.0, 0.0, 0.0]);
    assert_eq!(with("end", "ltr"), [0.0, 20.0, 0.0, 0.0]);
}

#[test]
fn a_scroller_clear_of_the_band_does_not_reach_it() {
    // 3, 100 tall, puts 4's top 100 below the band's inner side
    let t = terms(
        &holding(
            &[(3, vec![(StyleId::Height, "100")]), (4, scroller(&[]))],
            None,
        ),
        4,
    );
    assert_eq!(t.reach, [0.0, 0.0, 34.0, 0.0]);
}

#[test]
fn a_scrollers_band_is_how_deep_its_owners_band_lies_over_its_reached_frame() {
    // On the band it reaches the whole band on both edges; 100 below it, the band lies over none of its top
    let band = |k: &Kernel, id: ViewId| k.scroll_band(k.arena.key(slot(k, id))).unwrap();
    assert_eq!(
        band(&holding(&[(4, scroller(&[]))], None), 4),
        [47.0, 0.0, 34.0, 0.0]
    );
    let clear = holding(
        &[(3, vec![(StyleId::Height, "100")]), (4, scroller(&[]))],
        None,
    );
    assert_eq!(band(&clear, 4), [0.0, 0.0, 34.0, 0.0]);
}

#[test]
fn a_scrollers_band_clamps_to_the_spaces_band_when_the_scroller_overflows_it() {
    let band = |k: &Kernel, id: ViewId| k.scroll_band(k.arena.key(slot(k, id))).unwrap();
    // A scroller extending 30 points past its space's bottom takes 0 under a zero band and at most
    // the band's 34 under a 34-point band (never 30 or 64), matching D9/D14 band overlap.
    let overflow = [
        (
            3,
            vec![(StyleId::Height, "774"), (StyleId::FlexShrink, "0")],
        ),
        (
            4,
            scroller(&[
                (StyleId::FlexGrow, "0"),
                (StyleId::FlexShrink, "0"),
                (StyleId::Height, "100"),
            ]),
        ),
    ];
    let zero = owner_with(Some([0.0; 4]), &[], &overflow, &[], &[], None);
    assert_eq!(frame(&zero, 4), (0.0, 774.0, 390.0, 100.0));
    assert_eq!(band(&zero, 4), [0.0; 4]);
    let barred = owner_with(
        Some(BAND),
        &[(StyleId::SafeAreaIgnore, "container")],
        &overflow,
        &[],
        &[],
        None,
    );
    assert_eq!(frame(&barred, 4), (0.0, 774.0, 390.0, 100.0));
    assert_eq!(band(&barred, 4), [0.0, 0.0, 34.0, 0.0]);
    // Ending 10 points above the bottom edge (24 points inside the 34-point bottom band) with reach
    // off reports the 24-point partial overlap.
    let partial = owner_with(
        Some(BAND),
        &[(StyleId::SafeAreaIgnore, "container")],
        &[(
            4,
            scroller(&[
                (StyleId::FlexGrow, "0"),
                (StyleId::PositionType, "absolute"),
                (StyleId::Left, "0"),
                (StyleId::Top, "734"),
                (StyleId::Width, "390"),
                (StyleId::Height, "100"),
                reach("none")[0],
                reach("none")[1],
            ]),
        )],
        &[],
        &[],
        None,
    );
    assert_eq!(frame(&partial, 4), (0.0, 734.0, 390.0, 100.0));
    assert_eq!(terms(&partial, 4).reach, [0.0; 4]);
    assert_eq!(band(&partial, 4), [0.0, 0.0, 24.0, 0.0]);
    // Reaching into session margins with a zero band leaves scroll_band at 0 while reserved carries the margins.
    let fit = page(MARGINS, &[], &[(2, scroller(&[]))]);
    assert_eq!(band(&fit, 2), [0.0; 4]);
    assert_eq!(
        terms(&fit, 2).reserved,
        [None, Some(84.0), Some(34.0), None]
    );
}

#[test]
fn an_overflowing_scroller_takes_no_phantom_reserved_inset_under_margins_or_reservations() {
    // On a fitted page with bottom margin 34, a scroller overflowing 30 points past the bottom does
    // not reach into the margin and takes no phantom 30-point reserved inset.
    let overflow_page = page(
        MARGINS,
        &[],
        &[
            (
                2,
                vec![(StyleId::Height, "574"), (StyleId::FlexShrink, "0")],
            ),
            (
                3,
                scroller(&[
                    (StyleId::FlexGrow, "0"),
                    (StyleId::FlexShrink, "0"),
                    (StyleId::Height, "100"),
                ]),
            ),
        ],
    );
    assert_eq!(frame(&overflow_page, 3), (0.0, 574.0, 382.0, 100.0));
    let t = terms(&overflow_page, 3);
    assert_eq!(t.reach[2], 0.0);
    assert_eq!(t.reserved[2], None);

    // Reaching through both an ancestor's 16-point safe-area padding and the 34-point session
    // margin carries their 50-point sum.
    let stacked_page = page(
        MARGINS,
        &[
            (StyleId::BoxSizing, "border-box"),
            (StyleId::SafeAreaPaddingBottom, "16"),
        ],
        &[(2, scroller(&[]))],
    );
    assert_eq!(frame(&stacked_page, 2), (0.0, 0.0, 382.0, 628.0));
    let t = terms(&stacked_page, 2);
    assert_eq!(t.reach[2], 50.0);
    assert_eq!(t.reserved[2], Some(50.0));

    // Under an ancestor reservation that cancels a 34-point bottom band to 0, or adds 20 over a
    // zero band, a scroller overflowing 30 points past the bottom clamps to 0 and 20 (never 30 or 50).
    let holder = |extra: &'static str| {
        vec![
            (StyleId::AdditionalSafeAreaBottom, extra),
            (StyleId::Display, "flex"),
            (StyleId::FlexDirection, "column"),
            (StyleId::Height, "100%"),
        ]
    };
    let inside = [
        (
            6,
            3,
            vec![(StyleId::Height, "774"), (StyleId::FlexShrink, "0")],
        ),
        (
            6,
            4,
            scroller(&[
                (StyleId::FlexGrow, "0"),
                (StyleId::FlexShrink, "0"),
                (StyleId::Height, "100"),
            ]),
        ),
    ];
    let canceled = owner_with(
        Some(BAND),
        &[(StyleId::SafeAreaIgnore, "container")],
        &[(6, holder("-34"))],
        &inside,
        &[],
        None,
    );
    assert_eq!(frame(&canceled, 4), (0.0, 774.0, 390.0, 100.0));
    assert_eq!(terms(&canceled, 4).reserved[2], Some(0.0));

    let added = owner_with(
        Some([0.0; 4]),
        &[],
        &[(6, holder("20"))],
        &inside,
        &[],
        None,
    );
    assert_eq!(frame(&added, 4), (0.0, 774.0, 390.0, 100.0));
    assert_eq!(terms(&added, 4).reserved[2], Some(20.0));
}

#[test]
fn reach_goes_to_a_reserving_ancestors_padding_edge_clear_of_the_band() {
    // 6, 200 below the band, adds 20 on its top: 4, laid out clear of it at 267, reaches 6's
    // padding edge, 20 up, not the allocation's edge, and reserves the 20
    let rows = vec![
        (StyleId::AdditionalSafeAreaTop, "20"),
        (StyleId::Height, "300"),
        (StyleId::Display, "flex"),
        (StyleId::FlexDirection, "column"),
    ];
    let k = owner_with(
        Some(BAND),
        &[],
        &[(3, vec![(StyleId::Height, "200")]), (6, rows)],
        &[(6, 4, scroller(&[]))],
        &[],
        None,
    );
    assert_eq!(frame(&k, 4).1, 267.0);
    let t = terms(&k, 4);
    assert_eq!((t.reach[0], t.reserved[0]), (20.0, Some(20.0)));
}

#[test]
fn a_negative_additional_inset_inside_the_root_is_the_reserved_term() {
    // 6 takes the band on its top and adds −20 there: 4 observes 27, which replaces the native
    // band's 47, which no controller's insets reduce
    let rows = column(&[
        (StyleId::SafeAreaIgnore, "container top"),
        (StyleId::AdditionalSafeAreaTop, "-20"),
    ]);
    let k = owner_with(
        Some(BAND),
        &[],
        &[(6, rows)],
        &[(6, 4, scroller(&[]))],
        &[],
        None,
    );
    let t = terms(&k, 4);
    assert_eq!(t.reserved[0], Some(27.0));
    assert_eq!((frame(&k, 4).1, t.reach[0]), (0.0, 0.0));
}

#[test]
fn an_ancestor_that_clips_transforms_or_has_a_border_stops_reach_at_its_padding_edge() {
    // 6 fills the content root and holds 4: clipping on both axes or translated, it keeps 4
    // from reaching either band; neither, it does not
    for (rows, reach) in [
        (vec![], [47.0, 0.0, 34.0, 0.0]),
        (
            vec![
                (StyleId::OverflowX, "hidden"),
                (StyleId::OverflowY, "hidden"),
            ],
            [0.0; 4],
        ),
        (vec![(StyleId::Translate, "0px 1px")], [0.0; 4]),
    ] {
        let k = owner_with(
            Some(BAND),
            &[],
            &[(6, column(&rows))],
            &[(6, 4, scroller(&[]))],
            &[],
            None,
        );
        assert_eq!(terms(&k, 4).reach, reach, "{rows:?}");
    }
    // 6 takes the band on its top, with a 5-point top border and 30 of padding, so 4 lies inside
    // the band: 4 reaches up to 6's padding edge, 30, not to the allocation's edge, 35
    let rows = column(&[
        (StyleId::SafeAreaIgnore, "container top"),
        (StyleId::BorderWidthTop, "5"),
        (StyleId::BorderStyleTop, "solid"),
        (StyleId::PaddingTop, "30"),
    ]);
    let k = owner_with(
        Some(BAND),
        &[],
        &[(6, rows)],
        &[(6, 4, scroller(&[]))],
        &[],
        None,
    );
    assert_eq!(frame(&k, 4).1, 35.0);
    assert_eq!(terms(&k, 4).reach[0], 30.0);
}

#[test]
fn a_scroll_view_by_its_type_stops_reach_at_its_scrollport() {
    // 6 is a scroll view with no overflow row, passing the band on its top while aligned to its
    // bottom, so it stays at 47: 4 at its top touches the band but stays inside 6's scrollport
    let rows = column(&[
        (StyleId::SafeAreaIgnore, "container top"),
        (StyleId::SafeAreaIgnoreAlign, "bottom"),
    ]);
    let k = owner_with(
        Some(BAND),
        &[],
        &[(6, rows)],
        &[(
            6,
            4,
            scroller(&[(StyleId::Height, "100"), (StyleId::FlexGrow, "0")]),
        )],
        &[6],
        None,
    );
    assert_eq!((frame(&k, 6).1, frame(&k, 4).1), (47.0, 47.0));
    assert_eq!(terms(&k, 4).reach[0], 0.0);
}

#[test]
fn an_owners_root_that_scrolls_reaches_past_its_own_additional_insets() {
    // The root is the scroller: it reaches the band, and past 60 more of its own on the bottom,
    // as a controller's view lies under its own additional insets
    let rows = |extra: &[(StyleId, &'static str)]| {
        let mut all = vec![(StyleId::OverflowY, "scroll")];
        all.extend_from_slice(extra);
        all
    };
    let plain = terms(&owner_with(Some(BAND), &rows(&[]), &[], &[], &[], None), 2);
    assert_eq!(
        (plain.reach, plain.reserved),
        ([47.0, 0.0, 34.0, 0.0], [None; 4])
    );
    let inset = terms(
        &owner_with(
            Some(BAND),
            &rows(&[(StyleId::AdditionalSafeAreaBottom, "60")]),
            &[],
            &[],
            &[],
            None,
        ),
        2,
    );
    assert_eq!((inset.reach[2], inset.reserved[2]), (94.0, Some(94.0)));
}

#[test]
fn under_resizes_visual_a_vertical_scroller_takes_the_keyboard_from_its_reached_edge() {
    // Layout keeps its size, and 4 above a 40-point bottom bar reaches the allocation's bottom,
    // so it takes the keyboard's whole 328 there; a horizontal one, or one that ignores the
    // keyboard region, takes none
    let rows = |extra| [(4, scroller(extra)), (5, bar("bottom", "40"))];
    let visual = Some((KeyboardPolicy::ResizesVisual, UP));
    let t = terms(&holding(&rows(&[]), visual), 4);
    assert_eq!(
        (t.reach[2], t.reserved[2], t.keyboard[2]),
        (74.0, Some(74.0), 328.0)
    );
    let sideways = [
        (StyleId::OverflowY, "hidden"),
        (StyleId::OverflowX, "scroll"),
    ];
    assert_eq!(
        terms(&holding(&rows(&sideways), visual), 4).keyboard,
        [0.0; 4]
    );
    let ignores = [(StyleId::SafeAreaIgnore, "keyboard")];
    let t = terms(&holding(&rows(&ignores), visual), 4);
    assert_eq!((t.keyboard, t.container), ([0.0; 4], [true; 4]));
}

#[test]
fn a_scroller_inside_one_that_takes_the_keyboard_takes_none_of_it() {
    // 4 takes the keyboard; 6, a scroller inside it, reaches nothing and takes no keyboard
    let k = owner_with(
        Some(BAND),
        &[],
        &[(
            4,
            scroller(&[
                (StyleId::Display, "flex"),
                (StyleId::FlexDirection, "column"),
            ]),
        )],
        &[(
            4,
            6,
            scroller(&[(StyleId::Height, "100"), (StyleId::FlexGrow, "0")]),
        )],
        &[],
        Some((KeyboardPolicy::ResizesVisual, UP)),
    );
    assert_eq!(terms(&k, 4).keyboard[2], 328.0);
    let inner = terms(&k, 6);
    assert_eq!(
        (inner.reach, inner.reserved, inner.keyboard),
        ([0.0; 4], [None; 4], [0.0; 4])
    );
    // The band reaches 4, which takes it, so it reaches 6 on no edge
    assert_eq!(terms(&k, 4).band_reaches, [true; 4]);
    assert_eq!(inner.band_reaches, [false; 4]);
}

#[test]
fn a_scroller_passes_the_band_on_an_edge_it_ignores_where_it_reaches_the_area() {
    // 4 ignores the container region on the top, where its box reaches the band, so the band
    // reaches 6, inside it, there, and on the other edges 4 takes it
    let k = owner_with(
        Some(BAND),
        &[],
        &[(
            4,
            scroller(&[
                (StyleId::Display, "flex"),
                (StyleId::FlexDirection, "column"),
                (StyleId::SafeAreaIgnore, "container top"),
            ]),
        )],
        &[(
            4,
            6,
            scroller(&[(StyleId::Height, "100"), (StyleId::FlexGrow, "0")]),
        )],
        &[],
        None,
    );
    assert_eq!(terms(&k, 6).band_reaches, [true, false, false, false]);
}

#[test]
fn under_resizes_content_a_scroller_reaches_under_the_keys_and_takes_them() {
    // The content root ends at the keyboard's top, 516, and 4, filling it, reaches the allocation's
    // bottom through the keyboard and takes its 328, as a `UITableViewController`'s table does
    let alone = holding(
        &[(4, scroller(&[]))],
        Some((KeyboardPolicy::ResizesContent, UP)),
    );
    let t = terms(&alone, 4);
    assert_eq!(
        (t.reach[2], t.reserved[2], t.keyboard[2]),
        (328.0, None, 328.0)
    );
    // A bottom bar rests on the keyboard's top, 476 to 516, and 4 reaches under the bar and the
    // keyboard, reserving to the bar's top and taking the keyboard
    let k = holding(
        &[(4, scroller(&[])), (5, bar("bottom", "40"))],
        Some((KeyboardPolicy::ResizesContent, UP)),
    );
    assert_eq!(frame(&k, 5).1 + 40.0, UP);
    let t = terms(&k, 4);
    assert_eq!(
        (t.reach[2], t.reserved[2], t.keyboard[2]),
        (368.0, Some(368.0), 328.0)
    );
    // One that scrolls only sideways reaches under the bar alone and takes no keyboard
    let sideways = scroller(&[
        (StyleId::OverflowY, "hidden"),
        (StyleId::OverflowX, "scroll"),
    ]);
    let k = holding(
        &[(4, sideways), (5, bar("bottom", "40"))],
        Some((KeyboardPolicy::ResizesContent, UP)),
    );
    let t = terms(&k, 4);
    assert_eq!((t.reach[2], t.keyboard[2]), (40.0, 0.0));
}

#[test]
fn under_a_root_that_takes_the_keyboard_region_a_vertical_scroller_in_the_layer_takes_it() {
    // The root ignores the keyboard region, so its content root runs under the keys to the band's
    // inner side, and 4, laid out there, takes the keyboard's overlap with its reached box, as each
    // UIKit scroll view has its own guide; one that scrolls only sideways takes none
    let at = |rows: &[(StyleId, &'static str)]| {
        let k = owner_with(
            Some(BAND),
            &[(StyleId::SafeAreaIgnore, "keyboard")],
            &[(4, scroller(rows))],
            &[],
            &[],
            Some((KeyboardPolicy::ResizesContent, UP)),
        );
        let t = terms(&k, 4);
        (t.reach[2], t.keyboard[2])
    };
    assert_eq!(at(&[]), (34.0, 328.0));
    let sideways = [
        (StyleId::OverflowY, "hidden"),
        (StyleId::OverflowX, "scroll"),
    ];
    assert_eq!(at(&sideways), (34.0, 0.0));
}

#[test]
fn under_resizes_content_a_plain_fill_and_a_scroller_clear_of_the_keys_stop_at_their_top() {
    // 5, a 50-point composer with a plain fill, rests on the keyboard and reaches none of it, as
    // SwiftUI's `background(_:ignoresSafeAreaEdges:)` stops at the keyboard's top; 4 above it
    // touches no edge there, so it reaches nothing and takes no keyboard
    let composer = vec![
        (StyleId::Height, "50"),
        (StyleId::BackgroundColor, "#336699"),
    ];
    let k = holding(
        &[(4, scroller(&[])), (5, composer)],
        Some((KeyboardPolicy::ResizesContent, UP)),
    );
    assert_eq!(frame(&k, 5).1 + 50.0, UP);
    assert_eq!(box_reach(&k, 5).unwrap()[2], 0.0);
    let t = terms(&k, 4);
    assert_eq!((t.reach[2], t.keyboard[2]), (0.0, 0.0));
}

#[test]
fn a_scroller_that_ignores_the_container_region_on_one_edge_observes_it_on_the_others() {
    let t = terms(
        &holding(
            &[(4, scroller(&[(StyleId::SafeAreaIgnore, "container top")]))],
            None,
        ),
        4,
    );
    assert_eq!(t.container, [false, true, true, true]);
}

#[test]
fn with_no_band_a_scroller_reaches_nothing() {
    let t = terms(
        &owner_with(None, &[], &[(4, scroller(&[]))], &[], &[], None),
        4,
    );
    assert_eq!(
        (t.reach, t.reserved, t.band_reaches, t.container),
        ([0.0; 4], [None; 4], [false; 4], [true; 4])
    );
}

#[test]
fn only_a_laid_out_scroller_has_terms() {
    // 3 is no scroller, and 7, styled as one, was never attached
    let mut k = holding(
        &[(3, vec![(StyleId::Height, "10")]), (4, scroller(&[]))],
        None,
    );
    k.apply(0, 2, &[style(7, vec![], &scroller(&[]))]).unwrap();
    lay_out(&mut k);
    assert_eq!(k.scroll_terms(k.arena.key(slot(&k, 3))), None);
    assert!(k.scroll_terms(k.arena.key(slot(&k, 4))).is_some());
    assert_eq!(k.scroll_terms(k.arena.key(slot(&k, 7))), None);
}

#[test]
fn the_scrollers_and_the_boxes_that_can_reach_follow_their_type_and_style() {
    // 4 scrolls by its style and 6, a scroll view by its type, unstyled and unattached, by its
    // type; 3 paints a plain fill, 5 nothing, and 7 to 9 are unstyled
    let fill = (StyleId::BackgroundColor, "#336699");
    let held = [
        (3, vec![fill]),
        (4, scroller(&[])),
        (5, vec![(StyleId::Height, "10")]),
    ];
    let mut k = owner_with(Some(BAND), &[], &held, &[], &[6], None);
    let ids = |k: &Kernel, keys: Vec<crate::NodeKey>| {
        let mut ids: Vec<ViewId> = keys
            .into_iter()
            .map(|key| k.arena.local_id(k.arena.resolve(key).unwrap()))
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(ids(&k, k.scrollers()), [4, 6]);
    assert_eq!(ids(&k, k.reaching_boxes()), [3]);
    assert!(k.extending_boxes().is_empty());
    // A rotation draws 3 through a transform, 5 names an edge and extends, 4 stops scrolling and 6 goes
    let [r0, r1] = reach("top");
    let ops = [
        style(3, vec![], &[(StyleId::Rotate, "10deg")]),
        style(5, vec![], &[r0, r1, (StyleId::SafeAreaExtend, "top")]),
        style(4, vec![], &[(StyleId::OverflowY, "visible")]),
        Op::DestroyView { id: 6 },
    ];
    k.apply(0, 2, &ops).unwrap();
    assert_eq!(ids(&k, k.scrollers()), Vec::<ViewId>::new());
    assert_eq!(ids(&k, k.reaching_boxes()), [5]);
    assert_eq!(ids(&k, k.extending_boxes()), [5]);
    k.apply(
        0,
        3,
        &[style(5, vec![], &[(StyleId::SafeAreaExtend, "none")])],
    )
    .unwrap();
    assert!(k.extending_boxes().is_empty());
    k.apply(
        0,
        4,
        &[style(5, vec![], &[(StyleId::SafeAreaExtend, "bottom")])],
    )
    .unwrap();
    assert_eq!(ids(&k, k.extending_boxes()), [5]);
    k.apply(0, 5, &[Op::DestroyView { id: 5 }]).unwrap();
    assert!(k.extending_boxes().is_empty());
}

#[test]
fn a_holder_reaches_only_the_edges_it_touches() {
    let band = [47.0, 18.0, 34.0, 12.0];
    let mut k = owner_with(
        Some(band),
        &[],
        &[(3, vec![(StyleId::Height, "0")]), (4, column(&[]))],
        &[],
        &[],
        None,
    );
    let holder = k.arena.key(slot(&k, 4));
    assert_eq!(k.holder_reach(holder), Some(band));
    assert_eq!(frame(&k, 4), (12.0, 47.0, 360.0, 763.0));

    k.apply(0, 2, &[style(3, vec![], &[(StyleId::Height, "10")])])
        .unwrap();
    lay_out(&mut k);
    assert_eq!(
        k.holder_reach(holder),
        Some([0.0, band[1], band[2], band[3]])
    );
}

#[test]
fn a_holder_obeys_named_edges_and_clipping() {
    for (rows, reach) in [
        (reach("none").to_vec(), [0.0; 4]),
        (reach("bottom").to_vec(), [0.0, 0.0, BAND[2], 0.0]),
        (
            vec![(StyleId::OverflowX, "clip"), (StyleId::OverflowY, "clip")],
            [0.0; 4],
        ),
    ] {
        let k = holding(&[(4, column(&rows))], None);
        assert_eq!(k.holder_reach(k.arena.key(slot(&k, 4))), Some(reach));
    }
}

#[test]
fn a_holder_stays_inside_ancestor_padding_on_the_reserved_edge() {
    let band = [47.0, 18.0, 34.0, 12.0];
    let mut k = owner_with(
        Some(band),
        &[],
        &[(3, column(&[(StyleId::SafeAreaPaddingTop, "12")]))],
        &[(3, 4, column(&[]))],
        &[],
        None,
    );
    assert_eq!(frame(&k, 4), (12.0, 59.0, 360.0, 751.0));
    let holder = k.arena.key(slot(&k, 4));
    assert_eq!(
        k.holder_reach(holder),
        Some([0.0, band[1], band[2], band[3]])
    );

    k.apply(0, 2, &[style(4, vec![], &reach("top"))]).unwrap();
    lay_out(&mut k);
    assert_eq!(k.holder_reach(holder), Some([59.0, 0.0, 0.0, 0.0]));
    assert_eq!(k.holder_reach(holder), k.box_reach(holder));
}

#[test]
fn a_holder_with_a_fill_stays_inside_a_reserved_bar_slot() {
    let k = holding(
        &[
            (3, bar("top", "50")),
            (4, column(&[(StyleId::BackgroundColor, "#336699")])),
        ],
        None,
    );
    let holder = k.arena.key(slot(&k, 4));
    assert_eq!(frame(&k, 4), (0.0, 97.0, 390.0, 713.0));
    assert_eq!(k.box_reach(holder), Some([97.0, 0.0, BAND[2], 0.0]));
    assert_eq!(k.holder_reach(holder), Some([0.0, 0.0, BAND[2], 0.0]));
}

#[test]
fn an_owners_root_that_scrolls_reaches_under_the_keys_with_its_padding_on_them() {
    // Unpadded, it reaches through the keyboard and takes it
    let k = owner_with(
        Some(BAND),
        &[(StyleId::OverflowY, "scroll")],
        &[],
        &[],
        &[],
        Some((KeyboardPolicy::ResizesContent, UP)),
    );
    let t = terms(&k, 2);
    assert_eq!(
        (t.reach[2], t.reserved[2], t.keyboard[2]),
        (328.0, None, 328.0)
    );
    // Under `resizes-content` the root's 10 of safe-area padding rides on the keyboard's top: the
    // root reaches the allocation's bottom through the padding and the keyboard, reserves both,
    // and takes the keyboard's 328, as a `UITableViewController`'s table does
    let rows = [
        (StyleId::OverflowY, "scroll"),
        (StyleId::SafeAreaPaddingBottom, "10"),
    ];
    let k = owner_with(
        Some(BAND),
        &rows,
        &[],
        &[],
        &[],
        Some((KeyboardPolicy::ResizesContent, UP)),
    );
    let t = terms(&k, 2);
    assert_eq!(
        (t.reach[2], t.reserved[2], t.keyboard[2]),
        (338.0, Some(338.0), 328.0)
    );
}

#[test]
fn an_ancestor_clipping_one_axis_stops_reach_on_that_axis_alone() {
    // Under side bands of 20 and 30, a filling ancestor that clips only across keeps 4 from the
    // side bands and lets it reach the top and bottom
    let band = [47.0, 20.0, 34.0, 30.0];
    let k = owner_with(
        Some(band),
        &[],
        &[(6, column(&[(StyleId::OverflowX, "clip")]))],
        &[(6, 4, scroller(&[]))],
        &[],
        None,
    );
    assert_eq!(terms(&k, 4).reach, [47.0, 0.0, 34.0, 0.0]);
}

#[test]
fn an_owners_root_that_clips_stops_its_scrollers_reach() {
    let root = [
        (StyleId::OverflowX, "hidden"),
        (StyleId::OverflowY, "hidden"),
    ];
    let k = owner_with(Some(BAND), &root, &[(4, scroller(&[]))], &[], &[], None);
    assert_eq!(terms(&k, 4).reach, [0.0; 4]);
}

#[test]
fn an_owners_root_that_scrolls_and_takes_its_bottom_keeps_its_own_inset_there() {
    // The root takes the container region on its bottom and adds 60 there: it reaches and
    // reserves the 60 and observes it, as D4 applies the root's reservations after its ignore,
    // so its content stays clear of its own inset
    let rows = [
        (StyleId::OverflowY, "scroll"),
        (StyleId::SafeAreaIgnore, "container bottom"),
        (StyleId::AdditionalSafeAreaBottom, "60"),
    ];
    let t = terms(&owner_with(Some(BAND), &rows, &[], &[], &[], None), 2);
    assert_eq!(
        (t.reach[2], t.reserved[2], t.container[2]),
        (60.0, Some(60.0), true)
    );
}

/// `-exact-safe-area-extend` naming `edges`, with `bounds` rows where given.
fn extend(edges: &'static str, bounds: &[(StyleId, &'static str)]) -> Vec<(StyleId, &'static str)> {
    let mut all = vec![(StyleId::Height, "200"), (StyleId::SafeAreaExtend, edges)];
    all.extend_from_slice(bounds);
    all
}

fn extension(k: &Kernel, id: ViewId) -> Option<[f32; 4]> {
    k.extension(k.arena.key(slot(k, id)))
}

#[test]
fn an_extension_on_the_band_goes_as_far_as_reach_would_whatever_reach_says() {
    // 4, a plain box with reach `none`, at the band's inner side: `auto` on the top is the band's
    // 47, reach's distance there, and nothing on the edges it does not extend on
    let k = holding(&[(4, extend("top", &reach("none")))], None);
    assert_eq!(frame(&k, 4).1, 47.0);
    assert_eq!(extension(&k, 4), Some([47.0, 0.0, 0.0, 0.0]));
}

#[test]
fn an_extension_clear_of_the_band_reaches_nothing_by_default_and_a_length_stands() {
    // 3, 100 tall, puts 4 100 below the band's inner side: `auto` is 0 there, a length is given
    let gap = (3, vec![(StyleId::Height, "100")]);
    let k = holding(&[gap.clone(), (4, extend("top", &[]))], None);
    assert_eq!(extension(&k, 4), Some([0.0; 4]));
    let k = holding(
        &[
            gap,
            (
                4,
                extend("top", &[(StyleId::SafeAreaExtendBoundsTop, "20")]),
            ),
        ],
        None,
    );
    assert_eq!(extension(&k, 4), Some([20.0, 0.0, 0.0, 0.0]));
}

#[test]
fn an_extension_with_no_band_extends_a_length_and_nothing_by_auto() {
    let rows = extend("top bottom", &[(StyleId::SafeAreaExtendBoundsBottom, "12")]);
    let k = owner_with(None, &[], &[(4, rows)], &[], &[], None);
    assert_eq!(extension(&k, 4), Some([0.0, 0.0, 12.0, 0.0]));
}

#[test]
fn an_extension_stops_where_reach_stops() {
    // 6 fills the content root and holds 4 at its top: clipping on both axes, it keeps 4's
    // extension from the band as it keeps reach; not clipping, the extension goes to it
    for (rows, top) in [
        (vec![], 47.0),
        (
            vec![
                (StyleId::OverflowX, "hidden"),
                (StyleId::OverflowY, "hidden"),
            ],
            0.0,
        ),
    ] {
        let k = owner_with(
            Some(BAND),
            &[],
            &[(6, column(&rows))],
            &[(6, 4, extend("top", &[]))],
            &[],
            None,
        );
        assert_eq!(extension(&k, 4).map(|e| e[0]), Some(top), "{rows:?}");
    }
}

#[test]
fn an_extensions_start_and_end_follow_the_boxs_direction() {
    let band = [47.0, 20.0, 34.0, 30.0];
    let with = |edge, direction| {
        let mut rows = extend(edge, &[]);
        rows.push((StyleId::Direction, direction));
        let k = owner_with(Some(band), &[], &[(4, rows)], &[], &[], None);
        extension(&k, 4).unwrap()
    };
    assert_eq!(with("start", "ltr"), [0.0, 0.0, 0.0, 30.0]);
    assert_eq!(with("start", "rtl"), [0.0, 20.0, 0.0, 0.0]);
    assert_eq!(with("end", "ltr"), [0.0, 20.0, 0.0, 0.0]);
    assert_eq!(with("end", "rtl"), [0.0, 0.0, 0.0, 30.0]);
}

#[test]
fn an_extensions_bounds_count_only_on_its_edges_and_never_below_zero() {
    // A bound on an edge the box does not extend on does nothing; a calculation below 0 is 0
    let rows = extend(
        "top",
        &[
            (StyleId::SafeAreaExtendBoundsTop, "calc(10px - 30px)"),
            (StyleId::SafeAreaExtendBoundsBottom, "12"),
        ],
    );
    let k = holding(&[(4, rows)], None);
    assert_eq!(extension(&k, 4), Some([0.0; 4]));
}

#[test]
fn a_box_that_extends_nothing_has_no_extension() {
    let k = holding(&[(4, vec![(StyleId::Height, "200")])], None);
    assert_eq!(extension(&k, 4), None);
}

#[test]
fn an_owners_root_that_does_not_scroll_and_reserves_lies_clear_of_the_band() {
    // The root reserves 12 more on its top but does not scroll: laid out below its reservation,
    // its border edge is clear of the band, so `auto` is 0; only a root that scrolls takes what
    // its host clears as its area, as reach's terms do
    let k = owner_with(
        Some(BAND),
        &[
            (StyleId::SafeAreaExtend, "top"),
            (StyleId::AdditionalSafeAreaTop, "12"),
        ],
        &[(4, vec![(StyleId::Height, "100")])],
        &[],
        &[],
        None,
    );
    assert_eq!(frame(&k, 4).1, 59.0);
    assert_eq!(extension(&k, 2).map(|e| e[0]), Some(0.0));
}

#[test]
fn an_extensions_bound_resolves_when_read_and_a_fallback_to_auto_is_auto() {
    // A fallback to `auto` goes as far as reach would, the band's 47
    let rows = extend(
        "top",
        &[(
            StyleId::SafeAreaExtendBoundsTop,
            "env(titlebar-area-width, auto)",
        )],
    );
    assert_eq!(
        extension(&holding(&[(4, rows)], None), 4),
        Some([47.0, 0.0, 0.0, 0.0])
    );
    // A calculation that resolves only when read, through `env()`, counts as 0 below 0
    let at = |bound| {
        let rows = extend("top", &[(StyleId::SafeAreaExtendBoundsTop, bound)]);
        extension(&holding(&[(4, rows)], None), 4).unwrap()[0]
    };
    assert_eq!(at("calc(env(safe-area-inset-top, 0px) + 10px)"), 10.0);
    assert_eq!(at("calc(env(safe-area-inset-top, 0px) - 60px)"), 0.0);
}

#[test]
fn reach_and_extension_touch_within_half_a_device_pixel_with_no_solve_and_not_where_no_area_is() {
    // 3, 0.25 tall, puts 4 a quarter point inside the band's inner side, within half a point at 1×,
    // in a layout no observation reads: it touches; on the sides, where no band is, it reaches nothing
    let k = holding(
        &[
            (3, vec![(StyleId::Height, "0.25")]),
            (4, extend("top left", &[])),
        ],
        None,
    );
    assert_eq!(extension(&k, 4), Some([47.25, 0.0, 0.0, 0.0]));
}

#[test]
fn a_reservation_joins_the_band_within_half_a_device_pixel_with_no_solve() {
    // 6, a quarter point below the band's inner side, adds 20 on its top and holds 4 below it: in a
    // layout no observation reads, its padding edge still joins the band, so 4 reaches and extends
    // to the band's outer side, 67.25 above its own edge
    let rows = vec![
        (StyleId::AdditionalSafeAreaTop, "20"),
        (StyleId::Height, "300"),
        (StyleId::Display, "flex"),
        (StyleId::FlexDirection, "column"),
    ];
    let k = owner_with(
        Some(BAND),
        &[],
        &[(3, vec![(StyleId::Height, "0.25")]), (6, rows)],
        &[(6, 4, scroller(&[(StyleId::SafeAreaExtend, "top")]))],
        &[],
        None,
    );
    assert_eq!(frame(&k, 4).1, 67.25);
    assert_eq!(terms(&k, 4).reach[0], 67.25);
    assert_eq!(extension(&k, 4).map(|e| e[0]), Some(67.25));
}

#[test]
fn an_edge_a_scroller_above_takes_gives_no_reach_and_no_extension_within_half_a_pixel() {
    // The root ignores the container region on its top, so 6, a scroller filling it, lies at the
    // space's top edge and takes the band there; 4, a scroller inside it a quarter point below its
    // padding edge, finds no area there: neither reach nor extension
    let nested = [
        (6, 3, vec![(StyleId::Height, "0.25")]),
        (6, 4, scroller(&[(StyleId::SafeAreaExtend, "top")])),
    ];
    let root = [(StyleId::SafeAreaIgnore, "container top")];
    let k = owner_with(Some(BAND), &root, &[(6, scroller(&[]))], &nested, &[], None);
    assert_eq!(frame(&k, 4).1, 0.25);
    assert_eq!(terms(&k, 4).reach[0], 0.0);
    assert_eq!(extension(&k, 4).map(|e| e[0]), Some(0.0));
}

#[test]
fn an_extensions_bound_reads_the_boxs_own_containers() {
    // The root is laid out in its 763-point content root, so its `100cqh` is 763 and the bound
    // 763 − 800 counts as 0; read against the 844-point block outside it would be 44
    let k = owner_with(
        Some(BAND),
        &[
            (StyleId::SafeAreaExtend, "top"),
            (StyleId::SafeAreaExtendBoundsTop, "calc(100cqh - 800px)"),
        ],
        &[(4, vec![(StyleId::Height, "100")])],
        &[],
        &[],
        None,
    );
    assert_eq!(extension(&k, 2).map(|e| e[0]), Some(0.0));
}

#[test]
fn a_scrollers_own_bar_is_its_reserved_term_from_the_reached_edge() {
    // 4 fills the content root and scrolls; its 50-point bar lies on its scrollport's top, its
    // content keeping its place: it reaches the band and reserves the band and the bar, 97, and
    // with no band the bar alone, 50
    let held = |band| {
        owner_with(
            Some(band),
            &[],
            &[(4, scroller(&[]))],
            &[
                (4, 5, bar("top", "50")),
                (4, 6, vec![(StyleId::Height, "2000")]),
            ],
            &[],
            None,
        )
    };
    let k = held(BAND);
    assert_eq!(frame(&k, 5), (0.0, 47.0, 390.0, 50.0));
    assert_eq!(frame(&k, 6).1, 47.0, "the content is not moved");
    let t = terms(&k, 4);
    assert_eq!(
        (t.reach[0], t.reserved[0], t.container[0]),
        (47.0, Some(97.0), true)
    );
    assert_eq!(t.reserved[2], None);
    let none = held([0.0; 4]);
    assert_eq!(terms(&none, 4).reserved[0], Some(50.0));
}

#[test]
fn a_scroller_in_a_scrollers_bar_lies_on_the_incoming_side_of_what_that_scroller_takes() {
    // The root scrolls and takes the band from its content, but its bars lie on its scrollport:
    // the chips scrolling sideways in its top bar have the top band reach them, and under
    // `resizes-visual` those in its bottom bar take the keyboard
    let chips = || vec![(StyleId::OverflowX, "scroll"), (StyleId::Height, "40")];
    let k = owner_with(
        Some(BAND),
        &[(StyleId::OverflowY, "scroll")],
        &[
            (3, bar("top", "40")),
            (4, vec![(StyleId::Height, "2000")]),
            (5, bar("bottom", "40")),
        ],
        &[(3, 6, chips()), (5, 7, chips())],
        &[],
        Some((KeyboardPolicy::ResizesVisual, UP)),
    );
    assert!(terms(&k, 6).band_reaches[0], "{:?}", terms(&k, 6));
    assert!(terms(&k, 7).keyboard[2] > 0.0, "{:?}", terms(&k, 7));
}

#[test]
fn a_scrollers_scrolling_bar_takes_what_is_reserved_outside_that_scroller() {
    // The root reserves 20; 4 lies clear of it, at its inner side, and its bar 5 scrolls
    // sideways: the reservation lies in 5's area, past 4, which takes the area only from its
    // content, though 4's clip stops 5's reach at its own top
    let chips = vec![
        (StyleId::SafeAreaBar, "top"),
        (StyleId::Height, "40"),
        (StyleId::OverflowX, "scroll"),
    ];
    let k = owner_with(
        Some(BAND),
        &[(StyleId::AdditionalSafeAreaTop, "20")],
        &[(4, scroller(&[]))],
        &[(4, 5, chips), (4, 6, vec![(StyleId::Height, "2000")])],
        &[],
        None,
    );
    assert_eq!((frame(&k, 4).1, frame(&k, 5).1), (67.0, 67.0));
    let t = terms(&k, 5);
    assert_eq!((t.reach[0], t.reserved[0]), (0.0, Some(0.0)));
}

// An edge-effect bar registers with the first scroller beneath its slot (D12)
#[path = "edge_bar_tests.rs"]
mod edge_bar;

// The scroller each owner registers on its top and bottom (the insets model's rule 4)
#[path = "edge_scrollers_tests.rs"]
mod edge_scrollers;

fn box_reach(k: &Kernel, id: ViewId) -> Option<[f32; 4]> {
    k.box_reach(k.arena.key(slot(k, id)))
}

#[test]
fn a_plain_fill_on_the_band_reaches_it_and_a_decorated_box_keeps_its_place() {
    // 4, 200 tall at the band's inner side: a background colour reaches the band's 47 on the top,
    // a translucent one too, and a box with none, or with any decoration besides, reaches nothing
    let at = |rows: &[(StyleId, &'static str)]| {
        let mut all = vec![(StyleId::Height, "200")];
        all.extend_from_slice(rows);
        box_reach(&holding(&[(4, all)], None), 4).unwrap()[0]
    };
    let fill = (StyleId::BackgroundColor, "#336699");
    assert_eq!(at(&[fill]), 47.0);
    assert_eq!(
        at(&[(StyleId::BackgroundColor, "rgba(0, 0, 0, 0.5)")]),
        47.0
    );
    for decorated in [
        vec![],
        vec![(StyleId::BackgroundColor, "transparent")],
        vec![fill, (StyleId::BorderRadiusTopLeft, "8")],
        vec![
            fill,
            (StyleId::BorderWidthTop, "1"),
            (StyleId::BorderStyleTop, "solid"),
        ],
        vec![fill, (StyleId::BoxShadow, "0 2px 4px #000000")],
        vec![
            fill,
            (
                StyleId::BackgroundImage,
                "linear-gradient(#ff0000, #0000ff)",
            ),
        ],
        vec![fill, (StyleId::Rotate, "10deg")],
        vec![fill, reach("none")[0], reach("none")[1]],
        vec![(StyleId::BackgroundColor, "light-dark(transparent, #336699)")],
        vec![fill, (StyleId::BackgroundClip, "content-box")],
        vec![fill, (StyleId::SafeAreaExtend, "top")],
    ] {
        assert_eq!(at(&decorated), 0.0, "{decorated:?}");
    }
    // Edges it names it reaches whatever it paints, but not where it clips its overflow
    assert_eq!(at(&reach("top")), 47.0);
    assert_eq!(
        at(&[
            fill,
            (StyleId::BorderRadiusTopLeft, "8"),
            reach("top")[0],
            reach("top")[1]
        ]),
        47.0
    );
    assert_eq!(
        at(&[
            fill,
            (StyleId::OverflowX, "hidden"),
            (StyleId::OverflowY, "hidden"),
            reach("top")[0],
            reach("top")[1]
        ]),
        0.0
    );
}

#[test]
fn a_boxs_reach_stops_where_a_scrollers_does_and_a_scroller_has_none_of_its_own() {
    // A plain fill clear of the band reaches nothing; one under a box that clips reaches its padding
    // edge; with no band, nothing; a scroller's reach is in its terms
    let fill = vec![
        (StyleId::Height, "200"),
        (StyleId::BackgroundColor, "#336699"),
    ];
    let k = holding(
        &[(3, vec![(StyleId::Height, "100")]), (4, fill.clone())],
        None,
    );
    assert_eq!(box_reach(&k, 4), Some([0.0; 4]));
    let clip = column(&[
        (StyleId::OverflowX, "hidden"),
        (StyleId::OverflowY, "hidden"),
    ]);
    let k = owner_with(
        Some(BAND),
        &[],
        &[(6, clip)],
        &[(6, 4, fill.clone())],
        &[],
        None,
    );
    assert_eq!(box_reach(&k, 4), Some([0.0; 4]));
    let k = owner_with(None, &[], &[(4, fill)], &[], &[], None);
    assert_eq!(box_reach(&k, 4), Some([0.0; 4]));
    let k = holding(
        &[(4, scroller(&[(StyleId::BackgroundColor, "#336699")]))],
        None,
    );
    assert_eq!(box_reach(&k, 4), None);
    assert_eq!(terms(&k, 4).reach[0], 47.0);
}

/// The closed iPhone Duo's session margins: its 84-point right and 34-point bottom bands, past a
/// page fitted inside them (D13, "The session's margins").
const MARGINS: [f32; 4] = [0.0, 84.0, 34.0, 0.0];

/// A page outside every owner: its root 1 a 382 by 644 flex column with `root`'s rows, fitted
/// inside the session view's safe area with the session's margins `margins`, holding `held`, each
/// `(id, rows)`. Frames are in the page's area.
fn page(margins: [f32; 4], root: &[(StyleId, &'static str)], held: &[(ViewId, Rows)]) -> Kernel {
    let mut k = Kernel::with_monospace();
    let ids: Vec<ViewId> = held.iter().map(|(id, _)| *id).collect();
    let mut ops = create(1..=1);
    ops.extend(ids.iter().flat_map(|&id| create(id..=id)));
    let mut own = vec![
        (StyleId::Display, "flex"),
        (StyleId::FlexDirection, "column"),
        (StyleId::Height, "644"),
    ];
    own.extend_from_slice(root);
    ops.push(style(1, vec![], &own));
    for (id, rows) in held {
        ops.push(style(*id, vec![], rows));
    }
    ops.push(children(1, &ids));
    ops.push(Op::AttachRoot { id: 1 });
    k.apply(0, 1, &ops).unwrap();
    let update = crate::kernel::SessionUpdate {
        margins,
        ..Default::default()
    };
    k.update_session(update).unwrap();
    k.compute_layout(1, Offer::definite(382.0, 644.0)).unwrap();
    k
}

#[test]
fn a_pages_edge_scroller_reaches_through_the_sessions_margins_and_carries_them() {
    // The full-height list 2 fills the page's area and reaches 84 and 34 past it, to the view's
    // edges, carrying both as its depth there, so its content keeps inside the page's area
    let k = page(MARGINS, &[], &[(2, scroller(&[]))]);
    assert_eq!(frame(&k, 2), (0.0, 0.0, 382.0, 644.0));
    let t = terms(&k, 2);
    assert_eq!(t.reach, MARGINS);
    assert_eq!(t.reserved, [None, Some(84.0), Some(34.0), None]);
    assert_eq!(t.container, [true; 4]);
    // One that ignores the container region at the bottom reaches there too, carrying nothing
    let k = page(
        MARGINS,
        &[],
        &[(
            2,
            scroller(&[(StyleId::SafeAreaIgnore, "container bottom")]),
        )],
    );
    let t = terms(&k, 2);
    assert_eq!((t.reach, t.reserved[2]), (MARGINS, None));
    // A document that covers the view has none: the band, 0 here, is all that reaches
    assert_eq!(
        terms(&page([0.0; 4], &[], &[(2, scroller(&[]))]), 2).reach,
        [0.0; 4]
    );
}

#[test]
fn reach_into_the_sessions_margins_stops_where_reach_stops() {
    // A root that clips stops it on every edge; one with a bottom border, on the bottom
    let clips = [
        (StyleId::OverflowX, "hidden"),
        (StyleId::OverflowY, "hidden"),
    ];
    assert_eq!(
        terms(&page(MARGINS, &clips, &[(2, scroller(&[]))]), 2).reach,
        [0.0; 4]
    );
    let border = [
        (StyleId::BorderWidthBottom, "1"),
        (StyleId::BorderStyleBottom, "solid"),
    ];
    assert_eq!(
        terms(&page(MARGINS, &border, &[(2, scroller(&[]))]), 2).reach,
        [0.0, 84.0, 0.0, 0.0]
    );
    // A list short of the page's foot does not meet the edge there
    let short = scroller(&[(StyleId::FlexGrow, "0"), (StyleId::Height, "300")]);
    assert_eq!(
        terms(&page(MARGINS, &[], &[(2, short)]), 2).reach,
        [0.0, 84.0, 0.0, 0.0]
    );
}

#[test]
fn a_box_the_page_scrolls_reaches_a_far_margin_only_while_the_document_fits() {
    // The page overflows by 300: the box 2 ending at the fold meets the page's area's bottom at
    // the page's offset zero, but the document runs on past it, so only its side reaches; the
    // fixed bar 4 and the popover 5 filling the viewport, a document top-layer box as a modal
    // dialog's backdrop is, which the page does not scroll, reach every margin where they are drawn
    let fill = (StyleId::BackgroundColor, "#336699");
    let fold = vec![fill, (StyleId::Height, "644"), (StyleId::FlexShrink, "0")];
    let below = vec![(StyleId::Height, "300"), (StyleId::FlexShrink, "0")];
    let bar = vec![
        fill,
        (StyleId::PositionType, "fixed"),
        (StyleId::Left, "0"),
        (StyleId::Right, "0"),
        (StyleId::Bottom, "0"),
        (StyleId::Height, "50"),
    ];
    let layer = vec![fill, (StyleId::Width, "100%"), (StyleId::Height, "100%")];
    let mut k = page(
        MARGINS,
        &[],
        &[(2, fold.clone()), (3, below), (4, bar), (5, layer)],
    );
    let popover = Op::SetProp {
        id: 5,
        prop: crate::PropId::Popover,
        value: "auto".into(),
    };
    k.apply(0, 2, &[popover]).unwrap();
    k.compute_layout(1, Offer::definite(382.0, 644.0)).unwrap();
    assert_eq!(frame(&k, 5), (0.0, 0.0, 382.0, 644.0));
    assert_eq!(box_reach(&k, 2), Some([0.0, 84.0, 0.0, 0.0]));
    assert_eq!(box_reach(&k, 4), Some(MARGINS));
    assert_eq!(box_reach(&k, 5), Some(MARGINS));
    // With nothing below it the document fits, and the box at its foot reaches the bottom too
    let k = page(MARGINS, &[], &[(2, fold)]);
    assert_eq!(box_reach(&k, 2), Some(MARGINS));
}

#[test]
fn the_first_root_takes_no_reach_for_its_colour_where_the_sessions_canvas_paints_it() {
    // The session's canvas paints the root's ground over the whole view, so the root's own plain
    // fill reaches nothing; edges it names it still reaches, and a document that covers the view
    // has no canvas of the session's
    let fill = (StyleId::BackgroundColor, "#336699");
    let held = [(2, vec![(StyleId::FlexGrow, "1")])];
    assert_eq!(box_reach(&page(MARGINS, &[fill], &held), 1), Some([0.0; 4]));
    let named = [fill, reach("bottom")[0], reach("bottom")[1]];
    assert_eq!(
        box_reach(&page(MARGINS, &named, &held), 1),
        Some([0.0, 0.0, 34.0, 0.0])
    );
}

#[path = "scroll_terms_cross_tests.rs"]
mod cross_axis;

#[path = "scroll_terms_below_tests.rs"]
mod below;
