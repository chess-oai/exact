//! A change inside an absolutely positioned box replays at its containing
//! block (`absolute.rs`): a step strip's cells (`flex: 1`, `position:
//! relative`, so their row asks their content's sizes) gain and lose a
//! playhead dot. Each case compares every frame and scroll extent, bit for
//! bit, with a fresh engine.
use crate::{Kernel, MonospaceMeasurer, NodeType, Offer, Op, StyleId, StyleProps};
use crate::{StyleValue, ViewId};

const OFFER: Offer = Offer {
    width: crate::AxisOffer::Definite(402.0),
    height: crate::AxisOffer::Definite(874.0),
};

fn style(id: ViewId, rows: &[(StyleId, StyleValue)]) -> Op {
    let mut patch = StyleProps::default();
    for (row, value) in rows {
        patch.set_dynamic(*row, value).unwrap();
    }
    Op::SetStyle {
        id,
        patch: Box::new(patch),
    }
}
fn text(s: &str) -> StyleValue<'_> {
    StyleValue::Text(s.into())
}

/// A page (1) holding a strip (2) of sixteen cells (10..26), each with a
/// light (30..46) in flow.
struct Strip {
    k: Kernel,
    batch: u64,
    /// The roots laid out, in order.
    roots: Vec<ViewId>,
}

impl Strip {
    fn new() -> Strip {
        let k = Kernel::with_monospace();
        let mut ops = vec![
            Op::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            Op::CreateView {
                id: 2,
                node_type: NodeType::View,
            },
            style(
                2,
                &[
                    (StyleId::Display, text("flex")),
                    (StyleId::FlexDirection, text("row")),
                    (StyleId::ColumnGap, StyleValue::Number(4.0)),
                ],
            ),
        ];
        for cell in 10..26 {
            ops.push(Op::CreateView {
                id: cell,
                node_type: NodeType::View,
            });
            ops.push(style(
                cell,
                &[
                    (StyleId::Display, text("flex")),
                    (StyleId::FlexDirection, text("column")),
                    (StyleId::AlignItems, text("center")),
                    (StyleId::FlexGrow, StyleValue::Number(1.0)),
                    (StyleId::Height, StyleValue::Number(22.0)),
                    (StyleId::PositionType, text("relative")),
                ],
            ));
            ops.push(Op::CreateView {
                id: cell + 20,
                node_type: NodeType::View,
            });
            ops.push(style(
                cell + 20,
                &[
                    (StyleId::Width, StyleValue::Number(5.0)),
                    (StyleId::Height, StyleValue::Number(5.0)),
                ],
            ));
            ops.push(Op::SetChildren {
                id: cell,
                children: vec![cell + 20],
            });
        }
        ops.push(Op::SetChildren {
            id: 2,
            children: (10..26).collect(),
        });
        ops.push(Op::SetChildren {
            id: 1,
            children: vec![2],
        });
        ops.push(Op::AttachRoot { id: 1 });
        let mut strip = Strip {
            k,
            batch: 1,
            roots: vec![1],
        };
        strip.apply(&ops);
        strip
    }

    /// A playhead dot `id` in `cell`, `left` from its edge.
    fn dot(&mut self, id: ViewId, cell: ViewId, left: f64) -> Vec<Op> {
        vec![
            Op::CreateView {
                id,
                node_type: NodeType::View,
            },
            style(
                id,
                &[
                    (StyleId::PositionType, text("absolute")),
                    (StyleId::Top, StyleValue::Number(3.0)),
                    (StyleId::Left, StyleValue::Number(left)),
                    (StyleId::Width, StyleValue::Number(5.6)),
                    (StyleId::Height, StyleValue::Number(5.6)),
                ],
            ),
            Op::SetChildren {
                id: cell,
                children: vec![cell + 20, id],
            },
        ]
    }

    fn apply(&mut self, ops: &[Op]) {
        self.batch += 1;
        self.k.apply(0, self.batch, ops).unwrap();
        let mut fresh = self.k.rehydrate(Box::new(MonospaceMeasurer::default()));
        for root in &self.roots {
            self.k.compute_layout(*root, OFFER).unwrap();
            fresh.compute_layout(*root, OFFER).unwrap();
        }
        let (a, b) = (self.k.arena(), fresh.arena());
        for slot in a.iter_live() {
            let id = a.local_id(slot);
            let other = b.slot_of(id).unwrap();
            assert!(a.frame(slot).bits_eq(b.frame(other)), "frame of {id}");
            let bits = |(w, h): (f32, f32)| (w.to_bits(), h.to_bits());
            assert_eq!(
                bits(a.content(slot)),
                bits(b.content(other)),
                "scroll extent of {id}"
            );
        }
    }

    fn held(&self) -> usize {
        self.k.tree().boundary_replays
    }

    /// The replays that kept their flow and placed what changed alone.
    fn placed(&self) -> usize {
        self.k.tree().absolute.placed_alone
    }
}

#[test]
fn a_dot_made_moved_and_dropped_lays_out_only_its_cells() {
    let mut strip = Strip::new();
    let ops = strip.dot(100, 12, 3.0);
    strip.apply(&ops);
    assert_eq!(strip.held(), 1, "made in one cell");
    assert_eq!(strip.placed(), 1, "its flow kept");
    // Moved: dropped from one cell, made in the next.
    let mut ops = vec![
        Op::SetChildren {
            id: 12,
            children: vec![32],
        },
        Op::DestroyView { id: 100 },
    ];
    ops.extend(strip.dot(101, 13, 3.0));
    strip.apply(&ops);
    assert_eq!(strip.held(), 2, "one replay per cell");
    assert_eq!(strip.placed(), 2);
    // Its own inset moves.
    strip.apply(&[style(101, &[(StyleId::Left, StyleValue::Number(6.0))])]);
    assert_eq!((strip.held(), strip.placed()), (1, 1));
}

/// A wrapping row (2) of fixed 17 by 17 cells (10..14), which `clip` or
/// not, each a column with `cell` rows holding a 5 by 3 bar (30..34).
fn cells(clip: bool, cell: &[(StyleId, StyleValue<'static>)]) -> Strip {
    let mut ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::View,
        },
        style(
            2,
            &[
                (StyleId::Display, text("flex")),
                (StyleId::FlexDirection, text("row")),
                (StyleId::FlexWrap, text("wrap")),
            ],
        ),
    ];
    for id in 10..14 {
        let mut rows = vec![
            (StyleId::Display, text("flex")),
            (StyleId::FlexDirection, text("column")),
            (StyleId::Width, StyleValue::Number(17.0)),
            (StyleId::Height, StyleValue::Number(17.0)),
        ];
        if clip {
            rows.push((StyleId::OverflowX, text("hidden")));
            rows.push((StyleId::OverflowY, text("hidden")));
        }
        rows.extend_from_slice(cell);
        ops.extend([
            Op::CreateView {
                id,
                node_type: NodeType::View,
            },
            Op::CreateView {
                id: id + 20,
                node_type: NodeType::View,
            },
            style(id, &rows),
            style(
                id + 20,
                &[
                    (StyleId::Width, StyleValue::Number(5.0)),
                    (StyleId::Height, StyleValue::Number(3.0)),
                ],
            ),
            Op::SetChildren {
                id,
                children: vec![id + 20],
            },
        ]);
    }
    ops.extend([
        Op::SetChildren {
            id: 2,
            children: (10..14).collect(),
        },
        Op::SetChildren {
            id: 1,
            children: vec![2],
        },
        Op::AttachRoot { id: 1 },
    ]);
    laid_out(&ops)
}

/// The tree `ops` make, rooted at 1, laid out.
fn laid_out(ops: &[Op]) -> Strip {
    let mut tree = Strip {
        k: Kernel::with_monospace(),
        batch: 1,
        roots: vec![1],
    };
    tree.apply(ops);
    tree
}

/// A page (1) 200 by 200 styled `page` holding a box (2) styled `outer` that holds a box (3)
/// styled `inner`.
fn nested(
    page: &[(StyleId, StyleValue)],
    outer: &[(StyleId, StyleValue)],
    inner: &[(StyleId, StyleValue)],
) -> Strip {
    let size = [
        (StyleId::Width, StyleValue::Number(200.0)),
        (StyleId::Height, StyleValue::Number(200.0)),
    ];
    laid_out(&[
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
        style(1, &size),
        style(1, page),
        style(2, outer),
        style(3, inner),
        Op::SetChildren {
            id: 2,
            children: vec![3],
        },
        Op::SetChildren {
            id: 1,
            children: vec![2],
        },
        Op::AttachRoot { id: 1 },
    ])
}

/// A cell's bar (an item of its single-line column) resized across the
/// column keeps the cell's flow: placed alone (Taffy's patch 96), under each
/// alignment and with a margin. In a row, the first item resized moves the
/// row's baseline. A bar that bounds its width, one resized along the
/// column, or a cell that wraps, is laid out whole.
#[test]
fn an_item_resized_across_its_line_is_placed_alone() {
    let wide = |w: f64| style(31, &[(StyleId::Width, StyleValue::Number(w))]);
    for align in ["center", "flex-start", "flex-end", "stretch", "end"] {
        let mut grid = cells(true, &[(StyleId::AlignItems, text(align))]);
        grid.apply(&[style(31, &[(StyleId::MarginLeft, StyleValue::Number(1.5))])]);
        grid.apply(&[wide(9.0)]);
        assert_eq!((grid.held(), grid.placed()), (1, 1), "{align}");
    }
    // A relative bar in a positioned cell whose end padding its scroll
    // extent reaches, then a dot made in it, placed by the same replay.
    let mut grid = cells(
        true,
        &[
            (StyleId::PositionType, text("relative")),
            (StyleId::PaddingRight, StyleValue::Number(1.0)),
            (StyleId::PaddingBottom, StyleValue::Number(2.0)),
        ],
    );
    let relative = [
        (StyleId::PositionType, text("relative")),
        (StyleId::Top, StyleValue::Number(1.0)),
    ];
    grid.apply(&[style(31, &relative)]);
    grid.apply(&[wide(19.0)]);
    assert_eq!(grid.placed(), 1, "a scroll container");
    let ops = grid.dot(100, 11, 3.0);
    grid.apply(&ops);
    assert_eq!(grid.placed(), 1, "a dot in it");
    let mut grid = cells(
        true,
        &[
            (StyleId::FlexDirection, text("row")),
            (StyleId::AlignItems, text("flex-end")),
        ],
    );
    grid.apply(&[style(31, &[(StyleId::Height, StyleValue::Number(9.0))])]);
    assert_eq!(grid.placed(), 1, "the first item, the row's baseline");
    let mut grid = cells(true, &[]);
    grid.apply(&[style(31, &[(StyleId::MinWidth, StyleValue::Number(2.0))])]);
    grid.apply(&[wide(9.0)]);
    assert_eq!(grid.placed(), 0, "a bounded width");
    let mut grid = cells(true, &[(StyleId::FlexWrap, text("wrap"))]);
    grid.apply(&[wide(9.0)]);
    assert_eq!(grid.placed(), 0, "a wrapping cell");
    let mut grid = cells(true, &[]);
    grid.apply(&[style(31, &[(StyleId::Height, StyleValue::Number(9.0))])]);
    assert_eq!(grid.placed(), 0, "along its line");
}

/// Cells fixed in size that do not clip, as bench/props lays them out, are
/// replayed while what their row reads of them stands: a bar resized inside
/// its cell is placed alone; one resized past the cell's edge, its border
/// counted, moves the overflow its row adds, and the row is laid out from
/// the root. In a row
/// aligned by baselines, a bar resized across keeps its cell's baseline and
/// one resized along its column moves it.
#[test]
fn a_fixed_cell_that_does_not_clip_replays_while_its_reach_stands() {
    let wide = |w: f64| style(31, &[(StyleId::Width, StyleValue::Number(w))]);
    let mut grid = cells(
        false,
        &[
            (StyleId::PositionType, text("relative")),
            (StyleId::AlignItems, text("center")),
            (StyleId::JustifyContent, text("center")),
        ],
    );
    grid.apply(&[wide(9.0)]);
    assert_eq!((grid.held(), grid.placed()), (1, 1), "inside its cell");
    grid.apply(&[wide(25.0)]);
    assert_eq!(grid.held(), 0, "past its cell's edge");
    // A left border of 4 makes the cell 21 wide: a bar 19 wide ends 19 from
    // its padding box's edge, inside 21, but 23 from its border box's.
    let border = [
        (StyleId::BorderStyleLeft, text("solid")),
        (StyleId::BorderWidthLeft, StyleValue::Number(4.0)),
    ];
    let mut grid = cells(false, &border);
    grid.apply(&[wide(19.0)]);
    assert_eq!(grid.held(), 0, "past its cell's edge by its border");
    let mut grid = cells(false, &[]);
    grid.apply(&[style(2, &[(StyleId::AlignItems, text("baseline"))])]);
    grid.apply(&[wide(9.0)]);
    assert_eq!(grid.held(), 1, "its cell's baseline stands");
    grid.apply(&[style(31, &[(StyleId::Height, StyleValue::Number(9.0))])]);
    assert_eq!(grid.held(), 0, "its cell's baseline moves");
}

/// A change under the second of two roots waits for that root's layout.
#[test]
fn a_dot_under_a_second_root_stays_local() {
    let mut strip = Strip::new();
    strip.roots = vec![300, 1];
    strip.apply(&[
        Op::CreateView {
            id: 300,
            node_type: NodeType::View,
        },
        Op::AttachRoot { id: 300 },
    ]);
    let ops = strip.dot(100, 12, 3.0);
    strip.apply(&ops);
    assert_eq!(strip.held(), 1);
}

#[test]
fn what_the_block_s_ancestors_read_lays_out_from_the_root() {
    // A dot that reaches past its cell moves the strip's scroll extent.
    let mut strip = Strip::new();
    let ops = strip.dot(100, 25, 40.0);
    strip.apply(&ops);
    assert_eq!(strip.held(), 0);
    // An in-flow child changes the cell's own content.
    let mut strip = Strip::new();
    strip.apply(&[style(32, &[(StyleId::Width, StyleValue::Number(30.0))])]);
    assert_eq!(strip.held(), 0);
    // A dot made in a cell whose light is resized in the same batch.
    let mut strip = Strip::new();
    let mut ops = strip.dot(100, 12, 3.0);
    ops.push(style(32, &[(StyleId::Width, StyleValue::Number(30.0))]));
    strip.apply(&ops);
    assert_eq!(strip.held(), 0);
    // The dot joins the flow.
    let mut strip = Strip::new();
    let ops = strip.dot(100, 12, 3.0);
    strip.apply(&ops);
    strip.apply(&[style(100, &[(StyleId::PositionType, text("relative"))])]);
    assert_eq!(strip.held(), 0);
    // A block cell: margins inside it may collapse through it.
    let mut strip = Strip::new();
    strip.apply(&[style(12, &[(StyleId::Display, text("block"))])]);
    let ops = strip.dot(100, 12, 3.0);
    strip.apply(&ops);
    assert_eq!(strip.held(), 0);
    // A static cell does not contain the dot: the strip's page does.
    let mut strip = Strip::new();
    strip.apply(&[style(12, &[(StyleId::PositionType, text("static"))])]);
    let ops = strip.dot(100, 12, 3.0);
    strip.apply(&ops);
    assert_eq!(strip.held(), 0);
}

/// A wrapping row of fixed 17 by 17 cells that do not clip, each a centred
/// column holding a bar: a dot made at the top right of one and dropped
/// keeps the cell's flow (Taffy's patch 94).
#[test]
fn a_dot_in_a_fixed_cell_keeps_its_flow() {
    let mut strip = Strip::new();
    let mut ops = vec![style(
        2,
        &[
            (StyleId::FlexWrap, text("wrap")),
            (StyleId::PaddingLeft, StyleValue::Number(4.0)),
            (StyleId::PaddingTop, StyleValue::Number(4.0)),
        ],
    )];
    for cell in 10..26 {
        ops.push(style(
            cell,
            &[
                (StyleId::FlexGrow, StyleValue::Number(0.0)),
                (StyleId::Width, StyleValue::Number(17.0)),
                (StyleId::Height, StyleValue::Number(17.0)),
                (StyleId::MarginLeft, StyleValue::Number(0.5)),
                (StyleId::MarginTop, StyleValue::Number(0.5)),
                (StyleId::RowGap, StyleValue::Number(1.0)),
                (StyleId::JustifyContent, text("center")),
            ],
        ));
    }
    strip.apply(&ops);
    let dot = [
        Op::CreateView {
            id: 100,
            node_type: NodeType::View,
        },
        style(
            100,
            &[
                (StyleId::PositionType, text("absolute")),
                (StyleId::Top, StyleValue::Number(1.0)),
                (StyleId::Right, StyleValue::Number(1.0)),
                (StyleId::Width, StyleValue::Number(3.0)),
                (StyleId::Height, StyleValue::Number(3.0)),
            ],
        ),
        Op::SetChildren {
            id: 11,
            children: vec![31, 100],
        },
    ];
    strip.apply(&dot);
    assert_eq!((strip.held(), strip.placed()), (1, 1), "mounted");
    strip.apply(&[
        Op::SetChildren {
            id: 11,
            children: vec![31],
        },
        Op::DestroyView { id: 100 },
    ]);
    assert_eq!((strip.held(), strip.placed()), (1, 1), "unmounted");
}

/// A relative item's percentage inset resolves against its column's height, and to 0 where
/// that height is automatic (CSS 2 §9.4.3, §10.5): a dot placed in a scrolling column of
/// automatic height leaves the scroll extent its end padding gives it.
#[test]
fn a_dot_beside_an_item_offset_by_a_percentage_keeps_the_scroll_extent() {
    for inset in [StyleId::Bottom, StyleId::Top] {
        let mut tree = nested(
            &[(StyleId::Display, text("block"))],
            &[
                (StyleId::Display, text("flex")),
                (StyleId::FlexDirection, text("column")),
                (StyleId::PositionType, text("relative")),
                (StyleId::OverflowY, text("scroll")),
                (StyleId::Width, StyleValue::Number(100.0)),
                (StyleId::PaddingBottom, StyleValue::Number(20.0)),
            ],
            &[
                (StyleId::PositionType, text("relative")),
                (inset, text("50%")),
                (StyleId::Height, StyleValue::Number(50.0)),
            ],
        );
        let mut ops = tree.dot(100, 2, 3.0);
        ops.pop();
        ops.push(Op::SetChildren {
            id: 2,
            children: vec![3, 100],
        });
        tree.apply(&ops);
        assert_eq!(tree.placed(), 1, "{inset:?}");
    }
}

/// A row that gives its parent no baseline (`safe-area-ignore`) gives none when an item
/// resized across it is placed alone.
#[test]
fn an_item_resized_in_a_row_without_a_baseline_gives_it_none() {
    let mut tree = nested(
        &[
            (StyleId::Display, text("flex")),
            (StyleId::AlignItems, text("baseline")),
        ],
        &[
            (StyleId::Display, text("flex")),
            (StyleId::AlignItems, text("flex-end")),
            (StyleId::Width, StyleValue::Number(100.0)),
            (StyleId::Height, StyleValue::Number(50.0)),
            (StyleId::SafeAreaIgnore, text("top")),
        ],
        &[
            (StyleId::Width, StyleValue::Number(20.0)),
            (StyleId::Height, StyleValue::Number(10.0)),
        ],
    );
    tree.apply(&[style(3, &[(StyleId::Height, StyleValue::Number(30.0))])]);
    assert_eq!((tree.held(), tree.placed()), (1, 1));
}

/// Negative-margin crossed-inset auto-height absolute boxes and non-root
/// `align-self` / `justify-self` placement and sizing match Chromium 159
/// (CSS Position 3 §4.1, §4.4, §5.1; CSS Box Alignment 3 §5.3).
#[test]
fn absolute_negative_margins_and_self_alignment_match_chromium() {
    let place = |cb_rows: &[(StyleId, StyleValue)],
                 child_rows: &[(StyleId, StyleValue)],
                 content_h: Option<f32>| {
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
        ];
        let mut cb = vec![
            (StyleId::PositionType, text("relative")),
            (StyleId::Width, StyleValue::Number(400.0)),
            (StyleId::Height, StyleValue::Number(600.0)),
        ];
        cb.extend_from_slice(cb_rows);
        ops.push(style(1, &cb));
        let mut child = vec![(StyleId::PositionType, text("absolute"))];
        child.extend_from_slice(child_rows);
        ops.push(style(2, &child));
        if let Some(h) = content_h {
            ops.push(Op::CreateView {
                id: 3,
                node_type: NodeType::View,
            });
            ops.push(style(3, &[(StyleId::Height, StyleValue::Number(h.into()))]));
            ops.push(Op::SetChildren {
                id: 2,
                children: vec![3],
            });
        }
        ops.push(Op::SetChildren {
            id: 1,
            children: vec![2],
        });
        ops.push(Op::AttachRoot { id: 1 });
        k.apply(0, 1, &ops).unwrap();
        k.compute_layout(1, Offer::definite(400.0, 600.0)).unwrap();
        let f = k.node(2).unwrap().frame;
        (f.x, f.y, f.width, f.height)
    };

    // Negative-margin auto-height boxes with crossed insets floor the IMCB at 0
    // before subtracting margins (Chromium: height 30 at both inset pairs).
    assert_eq!(
        place(
            &[],
            &[
                (StyleId::Top, StyleValue::Number(555.0)),
                (StyleId::Bottom, StyleValue::Number(46.0)),
                (StyleId::MarginTop, StyleValue::Number(-10.0)),
                (StyleId::MarginBottom, StyleValue::Number(-20.0)),
                (StyleId::Width, StyleValue::Number(50.0)),
            ],
            None,
        ),
        (0.0, 545.0, 50.0, 30.0)
    );
    assert_eq!(
        place(
            &[],
            &[
                (StyleId::Top, StyleValue::Number(570.0)),
                (StyleId::Bottom, StyleValue::Number(60.0)),
                (StyleId::MarginTop, StyleValue::Number(-10.0)),
                (StyleId::MarginBottom, StyleValue::Number(-20.0)),
                (StyleId::Width, StyleValue::Number(50.0)),
            ],
            None,
        ),
        (0.0, 560.0, 50.0, 30.0)
    );

    // Non-root `align-self` between both block insets (`end` => 506, `center` => 493, `start` => 480).
    for (align, want_y) in [("end", 506.0), ("center", 493.0), ("start", 480.0)] {
        let (_, y, _, h) = place(
            &[],
            &[
                (StyleId::Top, StyleValue::Number(480.0)),
                (StyleId::Bottom, StyleValue::Number(14.0)),
                (StyleId::Height, StyleValue::Number(80.0)),
                (StyleId::Width, StyleValue::Number(50.0)),
                (StyleId::AlignSelf, text(align)),
            ],
            None,
        );
        assert_eq!((y, h), (want_y, 80.0), "align-self: {align}");
    }

    // Explicit non-stretch `align-self` leaves `height: auto` at content size instead of stretching.
    assert_eq!(
        place(
            &[],
            &[
                (StyleId::Top, StyleValue::Number(480.0)),
                (StyleId::Bottom, StyleValue::Number(14.0)),
                (StyleId::Width, StyleValue::Number(50.0)),
                (StyleId::AlignSelf, text("end")),
            ],
            Some(20.0),
        ),
        (0.0, 566.0, 50.0, 20.0)
    );

    // Single inset ignores `align-self`; auto margin beats `align-self`.
    assert_eq!(
        place(
            &[],
            &[
                (StyleId::Top, StyleValue::Number(480.0)),
                (StyleId::Height, StyleValue::Number(80.0)),
                (StyleId::Width, StyleValue::Number(50.0)),
                (StyleId::AlignSelf, text("end")),
            ],
            None,
        ),
        (0.0, 480.0, 50.0, 80.0)
    );
    assert_eq!(
        place(
            &[],
            &[
                (StyleId::Top, StyleValue::Number(480.0)),
                (StyleId::Bottom, StyleValue::Number(14.0)),
                (StyleId::Height, StyleValue::Number(80.0)),
                (StyleId::Width, StyleValue::Number(50.0)),
                (StyleId::MarginTop, StyleValue::Auto),
                (StyleId::AlignSelf, text("start")),
            ],
            None,
        ),
        (0.0, 506.0, 50.0, 80.0)
    );

    // Default overflow alignment shifts an overflowing box back into the containing block (CSS Position 3 §4.4).
    assert_eq!(
        place(
            &[],
            &[
                (StyleId::Top, StyleValue::Number(550.0)),
                (StyleId::Bottom, StyleValue::Number(10.0)),
                (StyleId::Height, StyleValue::Number(80.0)),
                (StyleId::Width, StyleValue::Number(50.0)),
                (StyleId::AlignSelf, text("center")),
            ],
            None,
        ),
        (0.0, 520.0, 50.0, 80.0)
    );
    assert_eq!(
        place(
            &[],
            &[
                (StyleId::Top, StyleValue::Number(10.0)),
                (StyleId::Bottom, StyleValue::Number(580.0)),
                (StyleId::Height, StyleValue::Number(80.0)),
                (StyleId::Width, StyleValue::Number(50.0)),
                (StyleId::AlignSelf, text("end")),
            ],
            None,
        ),
        (0.0, 0.0, 50.0, 80.0)
    );

    // Explicit `align-self: stretch` beats `aspect-ratio`; `align-self: end` keeps the ratio height.
    assert_eq!(
        place(
            &[],
            &[
                (StyleId::Top, StyleValue::Number(0.0)),
                (StyleId::Bottom, StyleValue::Number(0.0)),
                (StyleId::Width, StyleValue::Number(100.0)),
                (StyleId::AspectRatio, StyleValue::Number(2.0)),
                (StyleId::AlignSelf, text("stretch")),
            ],
            None,
        ),
        (0.0, 0.0, 100.0, 600.0)
    );
    assert_eq!(
        place(
            &[],
            &[
                (StyleId::Top, StyleValue::Number(0.0)),
                (StyleId::Bottom, StyleValue::Number(0.0)),
                (StyleId::Width, StyleValue::Number(100.0)),
                (StyleId::AspectRatio, StyleValue::Number(2.0)),
                (StyleId::AlignSelf, text("end")),
            ],
            None,
        ),
        (0.0, 550.0, 100.0, 50.0)
    );

    // A flex container's `align-items: end` does not override an absolute child's `align-self: auto`.
    assert_eq!(
        place(
            &[
                (StyleId::Display, text("flex")),
                (StyleId::AlignItems, text("end")),
            ],
            &[
                (StyleId::Top, StyleValue::Number(480.0)),
                (StyleId::Bottom, StyleValue::Number(14.0)),
                (StyleId::Height, StyleValue::Number(80.0)),
                (StyleId::Width, StyleValue::Number(50.0)),
            ],
            None,
        ),
        (0.0, 480.0, 50.0, 80.0)
    );

    // Inline `justify-self` (not a Contract attribute; exercised on `taffy::Style`)
    // respects RTL, child `direction`, and safe/unsafe/default overflow clamping.
    use taffy::{prelude::*, AlignmentSafety, Direction, TaffyTree};
    let unsafe_end = JustifySelf::END.with_safety(AlignmentSafety::Unsafe);
    for (cb_dir, child_dir, js, left, right, want_x) in [
        (
            Direction::Rtl,
            Direction::Rtl,
            JustifySelf::START,
            10.0,
            30.0,
            270.0,
        ),
        (
            Direction::Rtl,
            Direction::Rtl,
            JustifySelf::END,
            10.0,
            30.0,
            10.0,
        ),
        (
            Direction::Rtl,
            Direction::Ltr,
            JustifySelf::SELF_START,
            10.0,
            30.0,
            10.0,
        ),
        (
            Direction::Rtl,
            Direction::Ltr,
            JustifySelf::SELF_END,
            10.0,
            30.0,
            270.0,
        ),
        (
            Direction::Rtl,
            Direction::Rtl,
            JustifySelf::END,
            380.0,
            10.0,
            300.0,
        ),
        (
            Direction::Ltr,
            Direction::Ltr,
            JustifySelf::SAFE_END,
            10.0,
            380.0,
            10.0,
        ),
        (
            Direction::Ltr,
            Direction::Ltr,
            unsafe_end,
            10.0,
            380.0,
            -80.0,
        ),
    ] {
        let mut tree: TaffyTree = TaffyTree::new();
        let child = tree
            .new_leaf(taffy::Style {
                position: Position::Absolute,
                direction: child_dir,
                inset: Rect {
                    left: length(left),
                    right: length(right),
                    top: auto(),
                    bottom: auto(),
                },
                size: Size {
                    width: length(100.0),
                    height: length(20.0),
                },
                justify_self: Some(js),
                ..taffy::Style::default()
            })
            .unwrap();
        let root = tree
            .new_with_children(
                taffy::Style {
                    display: Display::Block,
                    position: Position::Relative,
                    direction: cb_dir,
                    size: Size {
                        width: length(400.0),
                        height: length(600.0),
                    },
                    ..taffy::Style::default()
                },
                &[child],
            )
            .unwrap();
        tree.compute_layout(root, Size::MAX_CONTENT).unwrap();
        let x = tree.layout(child).unwrap().location.x;
        assert_eq!(x, want_x, "justify-self={js:?} dir={child_dir:?}");
    }
}
