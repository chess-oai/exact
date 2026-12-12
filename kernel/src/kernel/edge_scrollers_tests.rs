//! `Kernel::edge_scrollers`: the scroller each owner registers on its top and bottom (LLP 1123, the
//! insets model's rule 4).
use super::*;

/// The owner 2's registered scrollers, top then bottom.
fn registered(k: &Kernel) -> [Option<ViewId>; 2] {
    let all = k.edge_scrollers();
    all.iter()
        .find(|(owner, _)| *owner == 2)
        .expect("2 is an owner")
        .1
}

fn prop(id: ViewId, prop: crate::PropId, value: &str) -> Op {
    Op::SetProp {
        id,
        prop,
        value: value.into(),
    }
}

#[test]
fn the_first_scroller_meeting_each_edges_band_registers_there() {
    // The short list 3 meets the top band and the list 4 below it the bottom one
    let short = scroller(&[(StyleId::FlexGrow, "0"), (StyleId::Height, "300")]);
    let k = holding(&[(3, short), (4, scroller(&[]))], None);
    assert_eq!(registered(&k), [Some(3), Some(4)]);
    // Under a header the list meets only the bottom band: no scroller registers on the top
    let header = vec![(StyleId::Height, "50")];
    let k = holding(&[(3, header), (4, scroller(&[]))], None);
    assert_eq!(registered(&k), [None, Some(4)]);
}

#[test]
fn a_scroller_registers_where_it_meets_the_band_though_it_reaches_none_of_it() {
    let bottom_only = scroller(&reach("bottom"));
    let k = holding(&[(3, bottom_only)], None);
    assert_eq!(terms(&k, 3).reach[0], 0.0);
    assert_eq!(registered(&k), [Some(3), Some(3)]);
}

#[test]
fn a_hidden_or_sideways_scroller_is_passed_over() {
    let hidden = scroller(&[(StyleId::Display, "none")]);
    let k = holding(&[(3, hidden), (4, scroller(&[]))], None);
    assert_eq!(registered(&k), [Some(4), Some(4)]);
    let sideways = vec![
        (StyleId::OverflowX, "scroll"),
        (StyleId::OverflowY, "hidden"),
        (StyleId::Height, "300"),
    ];
    let k = holding(&[(3, sideways), (4, scroller(&[]))], None);
    assert_eq!(registered(&k), [None, Some(4)]);
}

#[test]
fn navigation_scroll_names_the_registered_scroller_on_both_edges() {
    // The root names the second list, which does not meet the top band, and it registers on both edges
    let short = scroller(&[(StyleId::FlexGrow, "0"), (StyleId::Height, "300")]);
    let mut k = holding(&[(3, short), (4, scroller(&[]))], None);
    let names = [
        prop(2, crate::PropId::NavigationScroll, "list"),
        prop(4, crate::PropId::Id, "list"),
        prop(3, crate::PropId::Id, "plain"),
    ];
    k.apply(0, 9, &names).unwrap();
    assert_eq!(registered(&k), [Some(4), Some(4)]);
    // A name on a box that does not scroll registers none, on either edge
    k.apply(
        0,
        10,
        &[
            prop(4, crate::PropId::Id, "other"),
            prop(3, crate::PropId::Id, "list"),
        ],
    )
    .unwrap();
    k.apply(
        0,
        11,
        &[style(3, vec![], &[(StyleId::OverflowY, "visible")])],
    )
    .unwrap();
    lay_out(&mut k);
    assert_eq!(registered(&k), [None, None]);
}

#[test]
fn a_bottom_edge_with_no_contact_falls_back_to_the_owners_vertical_scroller() {
    let spacer = vec![(StyleId::Height, "120"), (StyleId::FlexShrink, "0")];
    let middle = scroller(&[
        (StyleId::FlexGrow, "0"),
        (StyleId::FlexShrink, "0"),
        (StyleId::Height, "300"),
    ]);
    let below = vec![(StyleId::FlexGrow, "1")];
    let tall = vec![(StyleId::Height, "2000"), (StyleId::FlexShrink, "0")];
    // Away from both bands: top stays none (a large title does not collapse), bottom falls back to
    // the scroller so UIKit's tab bar observes it.
    let k = owner_with(
        Some(BAND),
        &[],
        &[(3, spacer.clone()), (4, middle.clone()), (5, below.clone())],
        &[(4, 6, tall.clone())],
        &[],
        None,
    );
    assert_eq!(registered(&k), [None, Some(4)]);
    // A horizontal shelf with `overflow-x: scroll` (whose `overflow-y` computes to `auto` with no
    // vertical overflow) yields the fallback to a later vertical scroller that overflows vertically.
    let shelf = vec![
        (StyleId::OverflowX, "scroll"),
        (StyleId::Height, "80"),
        (StyleId::FlexShrink, "0"),
    ];
    let k = owner_with(
        Some(BAND),
        &[],
        &[(3, shelf), (4, middle.clone()), (5, below.clone())],
        &[(4, 6, tall)],
        &[],
        None,
    );
    assert_eq!(registered(&k), [Some(3), Some(4)]);
    // With no overflowing candidate, a visible vertical scroller away from both bands still takes
    // the fallback; a horizontal-only scroller does not.
    let k = holding(
        &[(3, spacer.clone()), (4, middle), (5, below.clone())],
        None,
    );
    assert_eq!(registered(&k), [None, Some(4)]);
    let sideways = vec![
        (StyleId::OverflowX, "scroll"),
        (StyleId::OverflowY, "hidden"),
        (StyleId::Height, "300"),
        (StyleId::FlexShrink, "0"),
    ];
    let k = holding(&[(3, spacer), (4, sideways), (5, below)], None);
    assert_eq!(registered(&k), [None, None]);
}

#[test]
fn top_layer_popover_and_hidden_navigation_scroll_targets_do_not_register() {
    // 3 is a scrolling popover (`TopLayer` boundary) before the owner's real scroller 4:
    // the popover holds its own top-layer area and must not hijack owner 2's registration.
    let mut k = holding(&[(3, scroller(&[])), (4, scroller(&[]))], None);
    k.apply(0, 9, &[prop(3, crate::PropId::Popover, "auto")])
        .unwrap();
    lay_out(&mut k);
    assert_eq!(registered(&k), [Some(4), Some(4)]);

    // `navigationScroll` pointing to a `display: none` scroller does not register that hidden node.
    let mut k = holding(
        &[
            (3, scroller(&[(StyleId::Display, "none")])),
            (4, scroller(&[])),
        ],
        None,
    );
    k.apply(
        0,
        9,
        &[
            prop(2, crate::PropId::NavigationScroll, "hidden-list"),
            prop(3, crate::PropId::Id, "hidden-list"),
        ],
    )
    .unwrap();
    lay_out(&mut k);
    assert_eq!(registered(&k), [None, None]);

    // A closed `<dialog>` holding a scroller before the owner's real scroller
    // (even with an authored `display: flex`) is not laid out and never steals
    // the owner's top or bottom edge registration or receives edge reach margins.
    let mut k = owner_with(
        Some(BAND),
        &[],
        &[(3, vec![(StyleId::Display, "flex")]), (5, scroller(&[]))],
        &[(3, 4, scroller(&[]))],
        &[],
        None,
    );
    k.apply(0, 9, &[prop(3, crate::PropId::SemanticTag, "dialog")])
        .unwrap();
    lay_out(&mut k);
    assert_eq!(registered(&k), [Some(5), Some(5)]);
    assert!(k.scroll_terms(k.arena.key(slot(&k, 4))).is_none());
}
