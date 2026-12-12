//! HTML's top layer on kernel hosts (stage 14 B): a popover is laid out in
//! the viewport, a block the kernel implies (`Kernel::imply_blocks`), not in
//! its nearest positioned ancestor.
use super::*;
use crate::{BlockAxis, HostBlock, StyleValue};

const OFFER: Offer = Offer::definite(800.0, 600.0);

/// The rows as the author's (`written`), as a page's CSS is.
fn style(id: ViewId, rows: &[(StyleId, StyleValue)]) -> Op {
    let mut patch = StyleProps::default();
    for (row, value) in rows {
        patch.set_dynamic(*row, value).unwrap();
        patch.written.set(*row);
    }
    Op::SetStyle {
        id,
        patch: Box::new(patch),
    }
}
fn t(s: &str) -> StyleValue<'_> {
    StyleValue::Text(s.into())
}
fn n(x: f64) -> StyleValue<'static> {
    StyleValue::Number(x)
}
fn popover(id: ViewId) -> Op {
    Op::SetProp {
        id,
        prop: PropId::Popover,
        value: "auto".into(),
    }
}

/// A root (1, a column) holding a 100-point positioned box (2), holding the
/// popover (3, with `rows`), holding a text (4) when `text` is given; and a
/// box after it in the root (5, 20 points).
fn page(rows: &[(StyleId, StyleValue)], text: Option<&str>) -> Kernel {
    let mut k = Kernel::with_monospace();
    let mut ops = vec![];
    for id in 1..=5 {
        let node_type = if id == 4 {
            NodeType::Text
        } else {
            NodeType::View
        };
        ops.push(Op::CreateView { id, node_type });
    }
    ops.push(style(
        1,
        &[
            (StyleId::Display, t("flex")),
            (StyleId::FlexDirection, t("column")),
        ],
    ));
    ops.push(style(
        2,
        &[
            (StyleId::PositionType, t("relative")),
            (StyleId::Width, n(100.0)),
            (StyleId::Height, n(100.0)),
        ],
    ));
    ops.push(style(3, rows));
    ops.push(popover(3));
    ops.push(style(5, &[(StyleId::Height, n(20.0))]));
    if let Some(text) = text {
        ops.push(Op::SetProp {
            id: 4,
            prop: PropId::Text,
            value: text.into(),
        });
        ops.push(Op::SetChildren {
            id: 3,
            children: vec![4],
        });
    }
    ops.push(Op::SetChildren {
        id: 2,
        children: vec![3],
    });
    ops.push(Op::SetChildren {
        id: 1,
        children: vec![2, 5],
    });
    ops.push(Op::AttachRoot { id: 1 });
    k.apply(0, 1, &ops).unwrap();
    k.compute_layout(1, OFFER).unwrap();
    k
}

fn frame(k: &Kernel, id: ViewId) -> Frame {
    k.node(id).unwrap().frame
}

#[test]
fn a_dialog_returns_its_native_sheet_block_to_the_viewport() {
    let mut k = page(&[(StyleId::Width, t("100%"))], None);
    k.apply(
        1,
        2,
        &[
            Op::ClearProp {
                id: 3,
                prop: PropId::Popover,
            },
            Op::SetProp {
                id: 3,
                prop: PropId::SemanticTag,
                value: "dialog".into(),
            },
        ],
    )
    .unwrap();
    k.compute_layout(1, OFFER).unwrap();
    let slot = k.node(3).unwrap().key.index;
    assert_eq!(frame(&k, 3).width, 0.);
    k.compute_layout(
        1,
        Offer {
            width: crate::AxisOffer::Definite(800.),
            height: crate::AxisOffer::MaxContent,
        },
    )
    .unwrap();
    assert_eq!(frame(&k, 3).width, 0.);
    assert!(k.measure_dialog(3, true));
    k.compute_layout(
        1,
        Offer {
            width: crate::AxisOffer::Definite(800.),
            height: crate::AxisOffer::MaxContent,
        },
    )
    .unwrap();
    assert_eq!(frame(&k, 3).width, 800.);
    k.compute_layout(1, OFFER).unwrap();
    let viewport = k.host_block(3).unwrap();
    for given in [Some(viewport), None] {
        k.set_host_block(3, given).unwrap();
        k.compute_layout(1, OFFER).unwrap();
        assert_eq!(frame(&k, 3).width, 800.);
        assert_eq!(super::block::owns(k.arena(), slot), given.is_some());
    }
    k.apply(
        2,
        3,
        &[Op::ClearProp {
            id: 3,
            prop: PropId::SemanticTag,
        }],
    )
    .unwrap();
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!(frame(&k, 3).width, 100.);
}

#[test]
fn a_closed_dialog_that_is_a_layout_root_has_no_box() {
    let mut k = Kernel::with_monospace();
    k.apply(
        0,
        1,
        &[
            Op::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            style(1, &[(StyleId::Width, n(300.)), (StyleId::Height, n(200.))]),
            Op::SetProp {
                id: 1,
                prop: PropId::SemanticTag,
                value: "dialog".into(),
            },
            Op::AttachRoot { id: 1 },
        ],
    )
    .unwrap();
    let size = |k: &Kernel| (frame(k, 1).width, frame(k, 1).height);
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!(size(&k), (0., 0.));
    assert!(k.measure_dialog(1, true));
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!(size(&k), (300., 200.));
    assert!(k.measure_dialog(1, false));
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!(size(&k), (0., 0.));
}

#[test]
fn a_content_region_allows_a_plain_dialogs_native_sheet_block() {
    for measured in [false, true] {
        let mut k = page(
            &[(StyleId::Width, t("100%")), (StyleId::Height, t("50%"))],
            None,
        );
        let mut ops = vec![
            Op::ClearProp {
                id: 3,
                prop: PropId::Popover,
            },
            Op::SetProp {
                id: 3,
                prop: PropId::SemanticTag,
                value: "dialog".into(),
            },
        ];
        for id in 6..=8 {
            ops.push(Op::CreateView {
                id,
                node_type: NodeType::View,
            });
        }
        ops.extend([
            style(
                6,
                &[
                    (StyleId::PositionType, t("relative")),
                    (StyleId::Width, n(120.)),
                    (StyleId::Height, n(80.)),
                    (StyleId::OverflowX, t("hidden")),
                    (StyleId::OverflowY, t("hidden")),
                ],
            ),
            style(8, &[(StyleId::PositionType, t("absolute"))]),
            Op::SetChildren {
                id: 6,
                children: vec![7, 8],
            },
            Op::SetChildren {
                id: 1,
                children: vec![2, 5, 6],
            },
        ]);
        k.apply(1, 2, &ops).unwrap();
        let key = |id| k.node(id).unwrap().key;
        k.set_content_region(Some(crate::ContentRegion {
            owner: key(6),
            content: key(7),
            pending: key(8),
        }))
        .unwrap();
        let inputs = crate::RegionInputs {
            catalog: 1,
            consumer_revision: 1,
        };
        k.compute_region_layout(1, OFFER, inputs).unwrap();
        assert_eq!(frame(&k, 3).width, 0.);
        let sheet = HostBlock {
            tactic: Default::default(),
            width: BlockAxis::Is(320.),
            height: BlockAxis::AtMost(240.),
        };
        assert!(
            k.set_host_block(2, Some(sheet)).is_err(),
            "an ordinary box still cannot take a block"
        );
        k.measure_dialog(3, measured);
        k.set_host_block(3, Some(sheet)).unwrap();
        let shown = k.compute_region_layout(1, OFFER, inputs).unwrap();
        assert_eq!((frame(&k, 3).width, frame(&k, 3).height), (320., 120.));
        assert_eq!((frame(&k, 6).width, frame(&k, 6).height), (120., 80.));
        k.set_host_block(3, None).unwrap();
        k.measure_dialog(3, false);
        let closed = k.compute_region_layout(1, OFFER, inputs).unwrap();
        assert_eq!(frame(&k, 3).width, 0.);
        match (shown.selection, closed.selection) {
            (
                crate::region::RegionSelection::Accepted(a),
                crate::region::RegionSelection::Accepted(b),
            ) => assert_eq!(a.ticket(), b.ticket()),
            _ => panic!("the region must keep its accepted content"),
        }
    }
}

/// QUEUE's repro: `width: 50%` in a 100-point positioned box is half the
/// viewport, as on the web, not 50 points; a percentage height likewise.
#[test]
fn a_popovers_percentages_are_the_viewports() {
    let k = page(
        &[(StyleId::Width, t("50%")), (StyleId::Height, t("50%"))],
        None,
    );
    let f = frame(&k, 3);
    assert_eq!((f.x, f.y, f.width, f.height), (0.0, 0.0, 400.0, 300.0));
    let viewport = Some(HostBlock {
        tactic: Default::default(),
        width: BlockAxis::Fit(800.0),
        height: BlockAxis::Fit(600.0),
    });
    assert_eq!(k.host_block(3), viewport);
    assert_eq!(k.host_block_size(3), Some((400.0, 300.0)));
}

/// With no size a popover fits its content, as the UA sheet's
/// `fit-content`, capped at the viewport: no positioned ancestor trims it.
#[test]
fn a_popover_with_no_size_fits_its_content_under_the_viewport() {
    let k = page(&[], Some("Pins"));
    let f = frame(&k, 3);
    assert_eq!(
        f.width,
        frame(&k, 4).width,
        "fit-content, not the 100-point box"
    );
    assert!(f.width > 0.0 && f.height > 0.0);

    let long = "word ".repeat(400);
    let k = page(&[], Some(&long));
    let f = frame(&k, 3);
    assert_eq!(f.width, 800.0, "capped at the viewport's width");
    assert!(f.height > 20.0, "and wraps there");
}

/// Opening a popover moves nothing on the page: its parent's size and
/// scroll extent, and the box after it, are as without it.
#[test]
fn a_popover_takes_no_room_and_no_extent() {
    let big = [(StyleId::Width, n(2000.0)), (StyleId::Height, n(3000.0))];
    let mut k = page(&big, None);
    let open = (frame(&k, 2), k.node(2).unwrap().content, frame(&k, 5));
    k.apply(
        1,
        2,
        &[Op::ClearProp {
            id: 3,
            prop: PropId::Popover,
        }],
    )
    .unwrap();
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!(k.host_block(3), None, "out of the top layer: no block");
    let closed = k.node(2).unwrap().content;
    assert!(
        closed.0 >= 2000.0,
        "in its parent again, it adds its extent"
    );
    assert_eq!(open.0, frame(&k, 2));
    assert!(
        open.1 .0 <= 100.0 && open.1 .1 <= 100.0,
        "the popover adds none"
    );
    assert_eq!(open.2, frame(&k, 5));
}

/// The prop set and cleared moves the box into its block and out again; a
/// popover its author made sticky keeps its flow and has none.
#[test]
fn the_prop_and_sticky_move_a_box_in_and_out_of_its_block() {
    let width = [(StyleId::Width, t("50%"))];
    let mut k = page(&width, None);
    assert_eq!(frame(&k, 3).width, 400.0);
    k.apply(
        1,
        2,
        &[Op::ClearProp {
            id: 3,
            prop: PropId::Popover,
        }],
    )
    .unwrap();
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!((k.host_block(3), frame(&k, 3).width), (None, 50.0));
    k.apply(2, 3, &[popover(3)]).unwrap();
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!(frame(&k, 3).width, 400.0, "and back in");

    let mut sticky = StyleProps::default();
    sticky
        .set_dynamic(StyleId::PositionType, &t("sticky"))
        .unwrap();
    sticky.written = sticky.mask;
    k.apply(
        3,
        4,
        &[Op::SetStyle {
            id: 3,
            patch: Box::new(sticky),
        }],
    )
    .unwrap();
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!((k.host_block(3), frame(&k, 3).width), (None, 50.0));
}

/// A host's block wins over the viewport, and taking it back leaves the
/// viewport, not the popover's parent.
#[test]
fn a_hosts_block_wins_and_none_falls_back_to_the_viewport() {
    let mut k = page(&[(StyleId::Width, t("50%"))], None);
    let screen = Some(HostBlock {
        tactic: Default::default(),
        width: BlockAxis::AtMost(300.0),
        height: BlockAxis::AtMost(500.0),
    });
    k.set_host_block(3, screen).unwrap();
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!((k.host_block(3), frame(&k, 3).width), (screen, 150.0));
    k.set_host_block(3, None).unwrap();
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!(frame(&k, 3).width, 400.0);
    assert!(k.host_block(3).is_some());
}

/// The block is the viewport of each layout: a new offer resizes it.
#[test]
fn a_new_viewport_resizes_the_block() {
    let mut k = page(&[(StyleId::Width, t("50%"))], None);
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 3).width, 195.0);
    assert_eq!(
        k.host_block(3).map(|b| (b.width, b.height)),
        Some((BlockAxis::Fit(390.0), BlockAxis::Fit(844.0)))
    );
}

/// A popover destroyed takes its block with it, and with no viewport yet
/// (no definite offer) there is none: it stays in its positioned ancestor.
#[test]
fn no_viewport_no_block_and_destroy_drops_it() {
    let mut k = Kernel::with_monospace();
    let mut ops = vec![];
    for id in 1..=2 {
        ops.push(Op::CreateView {
            id,
            node_type: NodeType::View,
        });
    }
    ops.push(style(1, &[(StyleId::Width, n(100.0))]));
    ops.push(style(2, &[(StyleId::Width, t("50%"))]));
    ops.push(popover(2));
    ops.push(Op::SetChildren {
        id: 1,
        children: vec![2],
    });
    ops.push(Op::AttachRoot { id: 1 });
    k.apply(0, 1, &ops).unwrap();
    k.compute_layout(1, Offer::MAX_CONTENT).unwrap();
    assert_eq!((k.host_block(2), frame(&k, 2).width), (None, 50.0));
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!(frame(&k, 2).width, 400.0);
    k.apply(1, 2, &[Op::DestroyView { id: 2 }]).unwrap();
    k.compute_layout(1, OFFER).unwrap();
    assert!(!k.arena.blocks.any());
}

/// What-if heights read a popover's own layout: its block's subtree, laid
/// out under the offer given, at that offer's viewport.
#[test]
fn heights_are_measured_in_the_popovers_block_at_the_offers_viewport() {
    let long = "word ".repeat(60);
    let mut k = page(
        &[(StyleId::Width, t("50%")), (StyleId::Height, n(200.0))],
        Some(&long),
    );
    let key = k.node(3).unwrap().key;
    let (auto, _) = k.measure_auto_height(key).unwrap();
    assert!(auto.height < 200.0, "its content's height, {}", auto.height);
    // At a narrower viewport the text wraps more: the measure reads that
    // viewport, not the last layout's.
    let rows = [
        (StyleId::Width, t("50%")),
        (StyleId::BoxSizing, t("border-box")),
    ];
    let mut k = page(&rows, Some(&long));
    let key = k.node(3).unwrap().key;
    let wide = frame(&k, 3).height;
    let narrow = Offer::definite(400.0, 600.0);
    let measured = k.measure_height_targets(1, narrow, &[key]).unwrap()[0].px;
    k.compute_layout(1, narrow).unwrap();
    assert_eq!(measured, frame(&k, 3).height);
    assert!(measured > wide, "{measured} wraps more than {wide}");
}

/// A popover whose ancestors move out from under a box its host replaced
/// whole is styled again: no longer hidden with that box, it is laid out.
#[test]
fn a_popover_moved_out_from_under_a_replaced_box_is_laid_out() {
    let mut k = Kernel::with_monospace();
    let mut ops = vec![];
    for id in 1..=5 {
        ops.push(Op::CreateView {
            id,
            node_type: NodeType::View,
        });
    }
    ops.push(style(
        5,
        &[(StyleId::Width, t("50%")), (StyleId::Height, n(30.0))],
    ));
    ops.push(popover(5));
    ops.push(Op::SetChildren {
        id: 4,
        children: vec![5],
    });
    ops.push(Op::SetChildren {
        id: 2,
        children: vec![4],
    });
    ops.push(Op::SetChildren {
        id: 1,
        children: vec![2, 3],
    });
    ops.push(Op::AttachRoot { id: 1 });
    k.apply(0, 1, &ops).unwrap();
    // A bar's box hides it too: the kernel implies its block, which no bar
    // shows, unless a block the bar's host gives holds it (a popover in a
    // hosted item, LLP 1141.004 D2).
    for cover in [crate::HostCover::Bar, crate::HostCover::Whole] {
        k.set_host_cover(2, Some(cover)).unwrap();
        k.compute_layout(1, OFFER).unwrap();
        assert_eq!(
            frame(&k, 5).width,
            0.0,
            "hidden with the replaced box: {cover:?}"
        );
    }
    let given = Some(crate::HostBlock {
        tactic: Default::default(),
        width: crate::BlockAxis::Fit(200.0),
        height: crate::BlockAxis::Fit(44.0),
    });
    k.set_host_block(4, given).unwrap();
    k.set_host_cover(2, Some(crate::HostCover::Bar)).unwrap();
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!(frame(&k, 5).width, 400.0, "in a hosted item: shown");
    k.set_host_cover(2, Some(crate::HostCover::Whole)).unwrap();
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!(frame(&k, 5).width, 0.0, "replaced whole: hidden");
    k.set_host_block(4, None).unwrap();
    let moved = [
        Op::SetChildren {
            id: 2,
            children: vec![],
        },
        Op::SetChildren {
            id: 3,
            children: vec![4],
        },
    ];
    k.apply(1, 2, &moved).unwrap();
    k.compute_layout(1, OFFER).unwrap();
    assert_eq!(frame(&k, 5).width, 400.0);
}

/// Where a popover sits in the viewport by its insets (`top_layer_origin`,
/// CSS 2 §10.3.7 and §10.6.4): two `auto` margins share even a negative
/// room down; across, the document's direction (`<html dir>`, not `main`'s
/// authored `direction`) picks the inset that wins when both are written
/// and the static inline start when neither is written.
#[test]
fn a_popovers_insets_place_it_by_the_css_rules() {
    use crate::Direction;
    let place = |doc_dir: Direction,
                 root: &[(StyleId, StyleValue)],
                 rows: &[(StyleId, StyleValue)],
                 offer: Offer| {
        let mut k = Kernel::with_monospace();
        let mut ops = vec![];
        for id in 1..=2 {
            ops.push(Op::CreateView {
                id,
                node_type: NodeType::View,
            });
        }
        ops.push(style(1, root));
        ops.push(style(2, rows));
        ops.push(popover(2));
        ops.push(Op::SetChildren {
            id: 1,
            children: vec![2],
        });
        ops.push(Op::AttachRoot { id: 1 });
        let lang = if doc_dir == Direction::Rtl {
            "ar"
        } else {
            "en"
        };
        k.apply_document(0, 1, &ops, Some((lang, doc_dir))).unwrap();
        k.compute_layout(1, offer).unwrap();
        let (crate::AxisOffer::Definite(w), crate::AxisOffer::Definite(h)) =
            (offer.width, offer.height)
        else {
            unreachable!()
        };
        k.top_layer_origin(2, (w, h)).unwrap()
    };
    let tall = [
        (StyleId::Width, n(80.0)),
        (StyleId::Height, n(400.0)),
        (StyleId::Top, n(0.0)),
        (StyleId::Bottom, n(0.0)),
        (StyleId::MarginTop, StyleValue::Auto),
        (StyleId::MarginBottom, StyleValue::Auto),
    ];
    let (_, y) = place(Direction::Ltr, &[], &tall, Offer::definite(800.0, 320.0));
    assert_eq!(y, -40.0, "down, a negative share is shared");
    let both = [
        (StyleId::Width, n(80.0)),
        (StyleId::Height, n(40.0)),
        (StyleId::Left, n(0.0)),
        (StyleId::Right, n(0.0)),
    ];
    let (x, _) = place(Direction::Ltr, &[], &both, OFFER);
    assert_eq!(x, 0.0, "left to right, the left inset wins");
    let rtl_main = [(StyleId::Direction, t("rtl"))];
    let (x, _) = place(Direction::Ltr, &rtl_main, &both, OFFER);
    assert_eq!(x, 0.0, "RTL main on LTR document keeps left inset");
    let (x, _) = place(Direction::Rtl, &[], &both, OFFER);
    assert_eq!(x, 720.0, "right to left document, the right inset wins");
    // Its right margin as laid out, though a negative left one makes its
    // margin box narrower than nothing (Astra's re-check).
    let pulled = [both.as_slice(), &[(StyleId::MarginLeft, n(-100.0))]].concat();
    let (x, _) = place(Direction::Rtl, &[], &pulled, OFFER);
    assert_eq!(x, 720.0, "the right inset and margin, not a clamped width");
    // With neither inline inset, its static position: the viewport's inline
    // start, governed by document direction (Chromium 159: 0 for RTL main on
    // LTR document; 280 and 270 in 400 for RTL document).
    let neither = [
        (StyleId::Width, n(120.0)),
        (StyleId::Height, n(40.0)),
        (StyleId::MarginLeft, n(5.0)),
    ];
    let offer = Offer::definite(400.0, 600.0);
    assert_eq!(place(Direction::Ltr, &[], &neither, offer).0, 5.0);
    assert_eq!(
        place(Direction::Ltr, &rtl_main, &neither[..2], offer).0,
        0.0
    );
    assert_eq!(place(Direction::Rtl, &[], &neither[..2], offer).0, 280.0);
    let right_margin = [neither.as_slice(), &[(StyleId::MarginRight, n(10.0))]].concat();
    assert_eq!(place(Direction::Rtl, &[], &right_margin, offer).0, 270.0);

    // An auto-width popover with both inline insets stretches between them and
    // keeps `top_layer_origin` free of double-counted `left`.
    let stretched = [
        (StyleId::Left, n(14.0)),
        (StyleId::Right, n(14.0)),
        (StyleId::PaddingLeft, n(16.0)),
        (StyleId::PaddingRight, n(16.0)),
    ];
    let k = page(&stretched, Some("Slowing"));
    assert_eq!(frame(&k, 3).width, 772.0);
    assert_eq!(
        k.top_layer_origin(3, (800.0, 600.0)).map(|p| p.0),
        Some(14.0)
    );

    // Negative inline IMCB floors to 0 at the start edge (CSS Position 3 §4.1).
    let neg_inline = [
        (StyleId::Left, n(300.0)),
        (StyleId::Right, n(200.0)),
        (StyleId::Width, n(40.0)),
        (StyleId::Height, n(20.0)),
        (StyleId::MarginLeft, StyleValue::Auto),
        (StyleId::MarginRight, n(10.0)),
    ];
    assert_eq!(
        place(
            Direction::Ltr,
            &[],
            &neg_inline,
            Offer::definite(400.0, 600.0)
        )
        .0,
        250.0,
        "LTR negative inline IMCB floors right edge to left=300"
    );
    assert_eq!(
        place(
            Direction::Ltr,
            &rtl_main,
            &neg_inline,
            Offer::definite(400.0, 600.0)
        )
        .0,
        250.0,
        "RTL main on LTR document still floors to left=300"
    );
    assert_eq!(
        place(
            Direction::Rtl,
            &[],
            &neg_inline,
            Offer::definite(400.0, 600.0)
        )
        .0,
        150.0,
        "RTL document negative inline IMCB floors left edge to right=200"
    );

    // Single inline inset on an auto-width anchor() popover shrink-to-fits in
    // the remaining viewport width rather than clearing the inset to 400 px.
    let single_anchor = [
        (StyleId::Left, n(100.0)),
        (StyleId::AnchorTop, t("anchor(bottom)")),
    ];
    let long = "word ".repeat(30);
    let mut k = Kernel::with_monospace();
    let mut ops = vec![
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
        style(2, &single_anchor),
        popover(2),
        Op::SetProp {
            id: 3,
            prop: PropId::Text,
            value: long.as_str().into(),
        },
        Op::SetChildren {
            id: 2,
            children: vec![3],
        },
        Op::SetChildren {
            id: 1,
            children: vec![2],
        },
        Op::AttachRoot { id: 1 },
    ];
    k.apply(0, 1, &ops).unwrap();
    ops.clear();
    k.compute_layout(1, Offer::definite(400.0, 600.0)).unwrap();
    assert_eq!(
        frame(&k, 2).width,
        300.0,
        "single left=100 anchor() card wraps within 300px remaining room"
    );
    assert_eq!(
        k.viewport_origin(2, (400.0, 600.0)).map(|p| p.0),
        Some(100.0)
    );
}

#[test]
fn modal_dialog_centers_in_top_layer_and_observes_session_band_overlap() {
    let mut k = Kernel::with_monospace();
    let ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::View,
        },
        Op::SetProp {
            id: 2,
            prop: PropId::SemanticTag,
            value: "dialog".into(),
        },
        style(
            1,
            &[(StyleId::Width, n(390.0)), (StyleId::Height, n(844.0))],
        ),
        style(
            2,
            &[
                (StyleId::Width, n(280.0)),
                (StyleId::Height, n(180.0)),
                (
                    StyleId::PaddingLeft,
                    t("var(--exact-safe-area-inset-top, 0px)"),
                ),
            ],
        ),
        Op::SetChildren {
            id: 1,
            children: vec![2],
        },
        Op::AttachRoot { id: 1 },
    ];
    k.apply(0, 1, &ops).unwrap();
    k.set_viewport_basis(390.0, 844.0).unwrap();
    k.measure_dialog(2, true);
    k.set_session_band([47.0, 0.0, 34.0, 0.0]).unwrap();
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    // Centred modal dialog clears both top and bottom session bands
    let (x, y) = k.top_layer_origin(2, (390.0, 844.0)).unwrap();
    assert_eq!((x, y), (55.0, 332.0));
    assert_eq!(k.observation(2).unwrap(), [Some(0.0); 4]);
    // Authored `top: 0` places the dialog against the top safe area
    k.apply(0, 2, &[style(2, &[(StyleId::Top, n(0.0))])])
        .unwrap();
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(k.top_layer_origin(2, (390.0, 844.0)).unwrap().1, 0.0);
    assert_eq!(k.observation(2).unwrap()[0], Some(47.0));
}

#[test]
fn modal_dialog_implied_block_shrinks_above_docked_session_keyboard_under_resizes_content() {
    use crate::{Keyboard, KeyboardPolicy};

    let mut k = Kernel::with_monospace();
    let ops = vec![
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
            node_type: NodeType::View,
        },
        Op::SetProp {
            id: 2,
            prop: PropId::SemanticTag,
            value: "dialog".into(),
        },
        Op::SetProp {
            id: 3,
            prop: PropId::SemanticTag,
            value: "dialog".into(),
        },
        Op::SetProp {
            id: 3,
            prop: PropId::Popover,
            value: "auto".into(),
        },
        style(
            1,
            &[(StyleId::Width, n(390.0)), (StyleId::Height, n(844.0))],
        ),
        style(
            2,
            &[
                (StyleId::Width, StyleValue::Percent(100.0)),
                (StyleId::Height, StyleValue::Percent(100.0)),
                (StyleId::MaxWidth, StyleValue::Percent(100.0)),
                (StyleId::MaxHeight, StyleValue::Percent(100.0)),
                (
                    StyleId::PaddingLeft,
                    t("var(--exact-safe-area-inset-top, 0px)"),
                ),
            ],
        ),
        style(
            3,
            &[
                (StyleId::Width, StyleValue::Percent(100.0)),
                (StyleId::Height, StyleValue::Percent(100.0)),
            ],
        ),
        Op::SetChildren {
            id: 1,
            children: vec![2, 3],
        },
        Op::AttachRoot { id: 1 },
    ];
    k.apply(0, 1, &ops).unwrap();
    k.set_viewport_basis(390.0, 844.0).unwrap();
    k.measure_dialog(2, true);
    k.measure_dialog(3, true);
    k.set_session_band([47.0, 0.0, 34.0, 0.0]).unwrap();
    k.set_keyboard_policy(Some(KeyboardPolicy::ResizesContent));
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();

    // No keyboard: full viewport height, observing both top and bottom safe areas.
    assert_eq!(frame(&k, 2).height, 844.0);
    assert_eq!(k.top_layer_origin(2, (390.0, 844.0)), Some((0.0, 0.0)));
    assert_eq!(
        k.observation(2).unwrap(),
        [Some(47.0), Some(0.0), Some(34.0), Some(0.0)]
    );

    // Docked session keyboard on an unshrunk viewport (iOS with navigation root or open dialog):
    // modal dialog shrinks above the keyboard, keeps top safe area, clears bottom home indicator;
    // popover dialog is unaffected.
    let docked = Keyboard {
        frame: [0.0, 544.0, 390.0, 300.0],
        docked: true,
    };
    assert!(k.set_session_keyboard(Some(docked)).unwrap());
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(
        k.host_block(2).map(|b| (b.width, b.height)),
        Some((BlockAxis::Fit(390.0), BlockAxis::Fit(544.0)))
    );
    assert_eq!(frame(&k, 2).height, 544.0);
    assert_eq!(k.top_layer_origin(2, (390.0, 844.0)), Some((0.0, 0.0)));
    assert_eq!(
        k.observation(2).unwrap(),
        [Some(47.0), Some(0.0), Some(0.0), Some(0.0)]
    );
    assert_eq!(frame(&k, 3).height, 844.0, "popover dialog is unaffected");

    // Undocked (floating) keyboard does not shrink the dialog.
    let undocked = Keyboard {
        frame: [40.0, 500.0, 310.0, 260.0],
        docked: false,
    };
    assert!(k.set_session_keyboard(Some(undocked)).unwrap());
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 844.0);

    // Restored docked keyboard + policy switch to overlays-content / resizes-visual leaves full height.
    assert!(k.set_session_keyboard(Some(docked)).unwrap());
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 544.0);
    for policy in [
        KeyboardPolicy::OverlaysContent,
        KeyboardPolicy::ResizesVisual,
    ] {
        assert!(k.set_keyboard_policy(Some(policy)));
        k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
        assert_eq!(frame(&k, 2).height, 844.0);
        assert!(k.set_keyboard_policy(Some(KeyboardPolicy::ResizesContent)));
        k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
        assert_eq!(frame(&k, 2).height, 544.0);
    }

    // Opting out of keyboard avoidance keeps full height under resizes-content.
    k.apply(
        0,
        2,
        &[style(2, &[(StyleId::SafeAreaIgnore, t("keyboard"))])],
    )
    .unwrap();
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 844.0);
    k.apply(0, 3, &[style(2, &[(StyleId::SafeAreaIgnore, t("none"))])])
        .unwrap();
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 544.0);

    // Already-shrunk viewport (Android window.rs): keyboard lies at viewport bottom, zero overlap,
    // so the dialog does not double-shrink.
    let android_keys = Keyboard {
        frame: [0.0, 544.0, 390.0, 300.0],
        docked: true,
    };
    k.set_viewport_basis(390.0, 544.0).unwrap();
    let _ = k.set_session_keyboard(Some(android_keys)).unwrap();
    k.compute_layout(1, Offer::definite(390.0, 544.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 544.0);

    // Restoring unshrunk viewport and dismissing keyboard restores full height and bottom safe area.
    k.set_viewport_basis(390.0, 844.0).unwrap();
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 544.0);
    assert!(k.set_session_keyboard(None).unwrap());
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 844.0);
    assert_eq!(
        k.observation(2).unwrap(),
        [Some(47.0), Some(0.0), Some(34.0), Some(0.0)]
    );

    // Explicit host block (sheet dialog) takes precedence and owes no spurious layout on keyboard change.
    let sheet = HostBlock {
        tactic: Default::default(),
        width: BlockAxis::Is(390.0),
        height: BlockAxis::Fit(420.0),
    };
    k.set_host_block(2, Some(sheet)).unwrap();
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 420.0);
    assert!(!k.set_session_keyboard(Some(docked)).unwrap());
    assert_eq!(k.host_block(2), Some(sheet));
}

#[test]
fn modal_dialog_ignores_empty_docked_session_keyboard_frames() {
    use crate::{Keyboard, KeyboardPolicy};

    let mut k = Kernel::with_monospace();
    let ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::View,
        },
        Op::SetProp {
            id: 2,
            prop: PropId::SemanticTag,
            value: "dialog".into(),
        },
        style(
            1,
            &[(StyleId::Width, n(390.0)), (StyleId::Height, n(844.0))],
        ),
        style(
            2,
            &[
                (StyleId::Width, StyleValue::Percent(100.0)),
                (StyleId::Height, StyleValue::Percent(100.0)),
                (StyleId::MaxWidth, StyleValue::Percent(100.0)),
                (StyleId::MaxHeight, StyleValue::Percent(100.0)),
            ],
        ),
        Op::SetChildren {
            id: 1,
            children: vec![2],
        },
        Op::AttachRoot { id: 1 },
    ];
    k.apply(0, 1, &ops).unwrap();
    k.set_viewport_basis(390.0, 844.0).unwrap();
    k.measure_dialog(2, true);
    k.set_keyboard_policy(Some(KeyboardPolicy::ResizesContent));
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 844.0);
    assert_eq!(k.top_layer_origin(2, (390.0, 844.0)), Some((0.0, 0.0)));

    // Zero-height and zero-width docked keyboard frames inside the viewport have zero area
    // and must not shrink modal dialogs.
    let zero_height = Keyboard {
        frame: [0.0, 544.0, 390.0, 0.0],
        docked: true,
    };
    assert!(!k.set_session_keyboard(Some(zero_height)).unwrap());
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 844.0);
    assert_eq!(k.top_layer_origin(2, (390.0, 844.0)), Some((0.0, 0.0)));

    let zero_width = Keyboard {
        frame: [100.0, 544.0, 0.0, 300.0],
        docked: true,
    };
    assert!(!k.set_session_keyboard(Some(zero_width)).unwrap());
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 844.0);
    assert_eq!(k.top_layer_origin(2, (390.0, 844.0)), Some((0.0, 0.0)));

    // Collapsing from a real docked keyboard to a zero-height frame restores full height.
    let docked = Keyboard {
        frame: [0.0, 544.0, 390.0, 300.0],
        docked: true,
    };
    assert!(k.set_session_keyboard(Some(docked)).unwrap());
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 544.0);

    assert!(k.set_session_keyboard(Some(zero_height)).unwrap());
    k.compute_layout(1, Offer::definite(390.0, 844.0)).unwrap();
    assert_eq!(frame(&k, 2).height, 844.0);
}
