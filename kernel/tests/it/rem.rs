//! `rem` and `em` over a root font size the host sets (LLP 1069.000 D3), as
//! CSS computes them: `rem` against the root, `em` against the element's
//! font size — for `font-size` itself, the parent's — and `px` never scales.
//!
//! The expected numbers are literal Chrome's (headless, 2026-09-27): the same
//! three `div`s as plain HTML under `html { font-size: 16px }` and `24px`,
//! measured with `getBoundingClientRect` against the outer box and
//! `getComputedStyle` — `b` at (0, 24) 400 × 48, `c` 40 wide, letter-spacing
//! 20px, fonts 20/40/40/16; at 24: (0, 32) 600 × 72, 60, 30px, 30/60/60/24.

use exact_kernel::{
    Dimension, Kernel, KernelError, LayoutError, NodeType, Offer, Op, RowValue, StyleId,
    StyleProps, StyleValue,
};

fn style(rows: &[(StyleId, &str)]) -> Box<StyleProps> {
    let mut s = StyleProps::default();
    for (id, text) in rows {
        let value = match text.parse::<f64>() {
            Ok(n) => StyleValue::Number(n),
            Err(_) => StyleValue::Text((*text).into()),
        };
        s.set_dynamic(*id, &value).unwrap();
    }
    Box::new(s)
}

/// 1: a column, `padding: 1rem`, `font-size: 1.25em` (of the root's).
/// 2: its child, `font-size: 2em` (of 1's), `width: 10em` (of its own),
///    `height: 3rem`, `margin-top: 8px` — pixels that never scale.
/// 3: 2's child, no font size: it inherits 2's computed pixels;
///    `width: 1em` of those, `letter-spacing: 0.5em`.
/// 4: a root sibling with no font size at all: the root's, `medium`.
fn tree() -> Kernel {
    let mut kernel = Kernel::with_monospace();
    let ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 1,
            patch: style(&[
                (StyleId::PaddingTop, "1rem"),
                (StyleId::FontSize, "1.25em"),
                (StyleId::Width, "390"),
            ]),
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 2,
            patch: style(&[
                (StyleId::FontSize, "2em"),
                (StyleId::Width, "10em"),
                (StyleId::Height, "3rem"),
                (StyleId::MarginTop, "8"),
            ]),
        },
        Op::CreateView {
            id: 3,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 3,
            patch: style(&[
                (StyleId::Width, "1em"),
                (StyleId::Height, "1px"),
                (StyleId::LetterSpacing, "0.5em"),
            ]),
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
        Op::CreateView {
            id: 4,
            node_type: NodeType::View,
        },
        Op::AttachRoot { id: 4 },
    ];
    kernel.apply(0, 1, &ops).unwrap();
    kernel
}

fn font(kernel: &Kernel, id: u32) -> f32 {
    match kernel.node(id).unwrap().computed(StyleId::FontSize) {
        RowValue::Number(n) => n as f32,
        other => panic!("{other:?}"),
    }
}

#[test]
fn scalar_viewport_lengths_resolve_on_resize_and_keep_inherited_fonts() {
    let mut kernel = Kernel::with_monospace();
    kernel
        .apply(
            0,
            1,
            &[
                Op::CreateView {
                    id: 1,
                    node_type: NodeType::View,
                },
                Op::SetStyle {
                    id: 1,
                    patch: style(&[
                        (StyleId::FontSize, "5vw"),
                        (StyleId::RowGap, "2vh"),
                        (StyleId::ColumnGap, "3vmin"),
                        (StyleId::BorderWidthTop, "1vmax"),
                        (StyleId::LetterSpacing, "0.5vw"),
                        (StyleId::TextIndent, "-1vw"),
                        (StyleId::BorderSpacing, "1svw"),
                    ]),
                },
                Op::CreateView {
                    id: 2,
                    node_type: NodeType::View,
                },
                Op::SetStyle {
                    id: 2,
                    patch: style(&[(StyleId::Width, "2em")]),
                },
                Op::SetChildren {
                    id: 1,
                    children: vec![2],
                },
                Op::AttachRoot { id: 1 },
            ],
        )
        .unwrap();
    for (w, h) in [(400.0, 600.0), (800.0, 300.0), (400.0, 600.0)] {
        kernel.compute_layout(1, Offer::definite(w, h)).unwrap();
        assert_eq!(font(&kernel, 1), w * 0.05);
        assert_eq!(font(&kernel, 2), w * 0.05);
        assert_eq!(kernel.node(2).unwrap().frame.width, w * 0.1);
        let s = kernel.node(1).unwrap().style;
        assert_eq!(s.row_gap, h * 0.02);
        assert_eq!(s.column_gap, w.min(h) * 0.03);
        assert_eq!(s.border_width_top, w.max(h) * 0.01);
        assert_eq!(s.letter_spacing, w * 0.005);
        assert_eq!(s.text_indent, -w * 0.01);
        assert_eq!(s.rare.border_spacing, w * 0.01);
    }
}

#[test]
fn scalar_viewport_units_round_trip_and_follow_the_window_outside_a_smaller_sheet() {
    use exact_kernel::{wire, Env, ViewportUnit};
    // With no query container, container units use the small viewport (LLP 1123 D16).
    for unit in ViewportUnit::ALL {
        let text = format!("2{}", unit.name());
        let rows = [
            StyleId::FontSize,
            StyleId::LineHeight,
            StyleId::RowGap,
            StyleId::ColumnGap,
            StyleId::LetterSpacing,
            StyleId::TextIndent,
            StyleId::BorderSpacing,
            StyleId::BorderWidthTop,
            StyleId::BorderWidthRight,
            StyleId::BorderWidthBottom,
            StyleId::BorderWidthLeft,
            StyleId::ShapeMargin,
        ];
        let patch = style(&rows.map(|id| (id, text.as_str())));
        let ops = [
            Op::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            Op::SetStyle { id: 1, patch },
            Op::AttachRoot { id: 1 },
        ];
        let encoded = wire::encode(1, 0, &ops);
        assert_eq!(wire::decode(&encoded).unwrap().ops, ops, "{text}");
        let mut kernel = Kernel::with_monospace();
        kernel.apply_frame(&encoded).unwrap();
        for (w, h) in [(800.0, 600.0), (500.0, 900.0)] {
            kernel
                .set_env(Env::default().with_screen(Some((w, h))))
                .unwrap();
            kernel
                .compute_layout(1, Offer::definite(200.0, 300.0))
                .unwrap();
            use ViewportUnit::*;
            let basis = match unit {
                Vw | Svw | Lvw | Dvw | Cqw | Cqi => w,
                Vh | Svh | Lvh | Dvh | Cqh | Cqb => h,
                Vmin | Cqmin => w.min(h),
                Vmax | Cqmax => w.max(h),
            };
            let expected = f64::from(basis / 100.0 * 2.0);
            for id in rows {
                let value = kernel.node(1).unwrap().style.get(id);
                if id == StyleId::LineHeight {
                    assert_eq!(
                        value,
                        RowValue::LineHeight(exact_kernel::LineHeight::Length(expected as f32))
                    );
                } else {
                    assert_eq!(value, RowValue::Number(expected), "{id:?}: {text}");
                }
            }
        }
    }
}

#[test]
fn viewport_fonts_remeasure_text_and_a_pixel_binding_stops_following_resize() {
    let mut kernel = Kernel::with_monospace();
    kernel
        .apply(
            0,
            1,
            &[
                Op::CreateView {
                    id: 1,
                    node_type: NodeType::View,
                },
                Op::SetStyle {
                    id: 1,
                    patch: style(&[(StyleId::FontSize, "5vw")]),
                },
                Op::CreateView {
                    id: 2,
                    node_type: NodeType::Text,
                },
                Op::SetProp {
                    id: 2,
                    prop: exact_kernel::PropId::Text,
                    value: "Viewport text".into(),
                },
                Op::SetStyle {
                    id: 2,
                    patch: style(&[
                        (StyleId::FontSize, "2em"),
                        (StyleId::LetterSpacing, "0.5vw"),
                    ]),
                },
                Op::SetChildren {
                    id: 1,
                    children: vec![2],
                },
                Op::AttachRoot { id: 1 },
            ],
        )
        .unwrap();
    kernel
        .compute_layout(1, Offer::definite(400.0, 600.0))
        .unwrap();
    let before = kernel.node(2).unwrap().paragraph_stamp();
    let height = kernel.node(2).unwrap().frame.height;
    kernel
        .compute_layout(1, Offer::definite(800.0, 600.0))
        .unwrap();
    assert_ne!(before, kernel.node(2).unwrap().paragraph_stamp());
    assert_eq!(kernel.node(2).unwrap().frame.height, height * 2.0);
    kernel
        .apply(
            0,
            2,
            &[Op::SetStyle {
                id: 1,
                patch: style(&[(StyleId::FontSize, "12px")]),
            }],
        )
        .unwrap();
    for width in [400.0, 800.0] {
        kernel
            .compute_layout(1, Offer::definite(width, 600.0))
            .unwrap();
        assert_eq!(font(&kernel, 2), 24.0);
        assert_eq!(kernel.node(2).unwrap().style.letter_spacing, width * 0.005);
    }
}

fn layout(kernel: &mut Kernel) -> ((f32, f32), (f32, f32, f32), f32) {
    kernel
        .compute_layout(1, Offer::definite(390.0, 844.0))
        .unwrap();
    let f = |id| kernel.node(id).unwrap().frame;
    (
        (f(2).x, f(2).y),
        (f(2).width, f(2).height, f(3).width),
        kernel.node(3).unwrap().style.letter_spacing,
    )
}

#[test]
fn at_the_initial_root_size_rem_and_em_are_css_pixels() {
    let mut kernel = tree();
    assert_eq!(kernel.root_font_size(), 16.0);
    assert_eq!(font(&kernel, 1), 20.0, "1.25em of 16");
    assert_eq!(font(&kernel, 2), 40.0, "2em of the parent's 20");
    assert_eq!(font(&kernel, 3), 40.0, "inherits the computed pixels");
    assert_eq!(font(&kernel, 4), 16.0, "medium");
    let ((x, y), (w, h, w3), spacing) = layout(&mut kernel);
    assert_eq!((x, y), (0.0, 16.0 + 8.0), "padding 1rem, margin 8px");
    assert_eq!((w, h), (400.0, 48.0), "10em of 40, 3rem of 16");
    assert_eq!(w3, 40.0, "1em of the inherited 40");
    assert_eq!(spacing, 20.0, "0.5em of 40");
    assert_eq!(
        kernel.node(2).unwrap().style.height,
        Dimension::Points(48.0),
        "every reader sees pixels"
    );
}

#[test]
fn a_new_root_size_rescales_rem_and_em_but_never_px() {
    let mut kernel = tree();
    layout(&mut kernel);
    assert_eq!(kernel.set_root_font_size(24.0), Ok(true));
    assert_eq!(kernel.set_root_font_size(24.0), Ok(false), "the same size");
    let receipt = kernel.apply(0, 2, &[]).unwrap();
    assert!(receipt.layout_invalidated);
    for id in [1, 2, 3, 4] {
        assert!(
            receipt
                .touched
                .iter()
                .any(|k| kernel.node(id).unwrap().key == *k),
            "{id} is republished: {receipt:?}"
        );
    }
    assert_eq!(font(&kernel, 1), 30.0);
    assert_eq!(font(&kernel, 2), 60.0);
    assert_eq!(font(&kernel, 3), 60.0);
    assert_eq!(font(&kernel, 4), 24.0, "medium is the root's size");
    let ((_, y), (w, h, w3), spacing) = layout(&mut kernel);
    assert_eq!(y, 24.0 + 8.0, "the margin stays 8px");
    assert_eq!((w, h, w3, spacing), (600.0, 72.0, 60.0, 30.0));
    // Back to 16: the same pixels as before.
    kernel.set_root_font_size(16.0).unwrap();
    kernel.apply(0, 3, &[]).unwrap();
    assert_eq!(font(&kernel, 4), 16.0);
    let ((_, y), (w, h, w3), spacing) = layout(&mut kernel);
    assert_eq!((y, w, h, w3, spacing), (24.0, 400.0, 48.0, 40.0, 20.0));
}

#[test]
fn a_parent_font_size_change_reaches_em_below_it() {
    let mut kernel = tree();
    layout(&mut kernel);
    kernel
        .apply(
            0,
            2,
            &[Op::SetStyle {
                id: 1,
                patch: style(&[(StyleId::FontSize, "10")]),
            }],
        )
        .unwrap();
    assert_eq!(font(&kernel, 2), 20.0, "2em of 10px");
    let (_, (w, ..), spacing) = layout(&mut kernel);
    assert_eq!((w, spacing), (200.0, 10.0));
    // Written again the same relative way: no change at all.
    let receipt = kernel
        .apply(
            0,
            3,
            &[Op::SetStyle {
                id: 2,
                patch: style(&[(StyleId::FontSize, "2em")]),
            }],
        )
        .unwrap();
    assert!(receipt.touched.is_empty(), "{receipt:?}");
    // Moving 3 to a root: it inherits the root's size now.
    kernel
        .apply(
            0,
            4,
            &[
                Op::SetChildren {
                    id: 2,
                    children: vec![],
                },
                Op::AttachRoot { id: 3 },
            ],
        )
        .unwrap();
    assert_eq!(kernel.node(3).unwrap().style.width, Dimension::Points(16.0));
}

#[test]
fn an_unusable_root_size_is_refused_and_kept_across_a_reset() {
    let mut kernel = tree();
    for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            kernel.set_root_font_size(bad),
            Err(KernelError::from(LayoutError::InvalidRootFontSize))
        );
    }
    kernel.set_root_font_size(20.0).unwrap();
    kernel.apply(0, 2, &[]).unwrap();
    kernel.reset();
    assert_eq!(kernel.root_font_size(), 20.0, "the host's, not the tree's");
    let mut kernel2 = kernel;
    let ops = [
        Op::CreateView {
            id: 9,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 9,
            patch: style(&[(StyleId::Width, "2rem")]),
        },
        Op::AttachRoot { id: 9 },
    ];
    kernel2.apply(0, 3, &ops).unwrap();
    assert_eq!(
        kernel2.node(9).unwrap().style.width,
        Dimension::Points(40.0)
    );
}

#[test]
fn continuation_resolves_inherited_em_before_the_next_phase() {
    let mut kernel = tree();
    let epoch = kernel.epoch();
    kernel
        .begin_document_commit(
            0,
            2,
            &[
                Op::SetStyle {
                    id: 1,
                    patch: style(&[(StyleId::FontSize, "30px")]),
                },
                Op::SetStyle {
                    id: 3,
                    patch: style(&[(StyleId::ScrollPaddingTop, "2em")]),
                },
            ],
            None,
        )
        .unwrap();
    assert_eq!(font(&kernel, 3), 60.0);
    assert_eq!(
        kernel.node(3).unwrap().style.rare.scroll_padding_top,
        Dimension::Points(120.0)
    );
    kernel
        .continue_document_commit(&[Op::SetStyle {
            id: 1,
            patch: style(&[(StyleId::FontSize, "40px")]),
        }])
        .unwrap();
    assert_eq!(font(&kernel, 3), 80.0);
    assert_eq!(
        kernel.node(3).unwrap().style.rare.scroll_padding_top,
        Dimension::Points(160.0)
    );
    assert_eq!(kernel.epoch(), epoch);
    assert_eq!(kernel.finish_document_commit().unwrap().epoch, epoch + 1);
}

/// A `rem` inside a calculation or a grid track is the root font size's at
/// layout, and a new root size reaches it (CSS Values 4 §6.1.2). In a 400 px
/// column: `repeat(auto-fill, minmax(8rem, 1fr))` holds three 133.33 px
/// tracks at 16 px and two 200 px ones at 20; the responsive-columns form,
/// `minmax(min(100%, 12rem), 1fr)`, two 200 px tracks at 16 and one 400 px
/// at 20 (12rem is 240, more than half); `width: min(100%, 20rem)` is 320
/// px, then 400.
#[test]
fn rem_in_a_calculation_or_a_grid_track_follows_the_root_size() {
    let mut kernel = Kernel::with_monospace();
    let mut ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 1,
            patch: style(&[(StyleId::Width, "400")]),
        },
    ];
    let grids = [
        (2, "repeat(auto-fill, minmax(8rem, 1fr))"),
        (3, "repeat(auto-fill, minmax(min(100%, 12rem), 1fr))"),
    ];
    for (id, tracks) in grids {
        ops.push(Op::CreateView {
            id,
            node_type: NodeType::View,
        });
        ops.push(Op::SetStyle {
            id,
            patch: style(&[
                (StyleId::Display, "grid"),
                (StyleId::GridTemplateColumns, tracks),
            ]),
        });
        let cells: Vec<u32> = (0..3).map(|i| id * 10 + i).collect();
        for &cell in &cells {
            ops.push(Op::CreateView {
                id: cell,
                node_type: NodeType::View,
            });
            ops.push(Op::SetStyle {
                id: cell,
                patch: style(&[(StyleId::Height, "10")]),
            });
        }
        ops.push(Op::SetChildren {
            id,
            children: cells,
        });
    }
    ops.extend([
        Op::CreateView {
            id: 4,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 4,
            patch: style(&[(StyleId::Width, "min(100%, 20rem)"), (StyleId::Height, "1")]),
        },
        Op::SetChildren {
            id: 1,
            children: vec![2, 3, 4],
        },
        Op::AttachRoot { id: 1 },
    ]);
    kernel.apply(0, 1, &ops).unwrap();
    let measure = |kernel: &mut Kernel| {
        kernel
            .compute_layout(1, Offer::definite(400.0, 844.0))
            .unwrap();
        let f = |id| kernel.node(id).unwrap().frame;
        (
            [f(20).width, f(21).x, f(22).y],
            [f(30).width, f(31).y - f(3).y, f(3).height],
            f(4).width,
        )
    };
    let third = 400.0 / 3.0;
    assert_eq!(
        measure(&mut kernel),
        ([third, third, 0.0], [200.0, 0.0, 20.0], 320.0),
        "at 16 px"
    );
    kernel.set_root_font_size(20.0).unwrap();
    let receipt = kernel.apply(0, 2, &[]).unwrap();
    assert!(receipt.layout_invalidated);
    assert_eq!(
        measure(&mut kernel),
        ([200.0, 200.0, 10.0], [400.0, 10.0, 30.0], 400.0),
        "at 20 px"
    );
}

#[test]
fn line_height_length_math_updates_on_viewport_and_root_font_changes_and_inherits() {
    use exact_kernel::LineHeight;

    let mut kernel = Kernel::with_monospace();
    let ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 1,
            patch: style(&[(StyleId::LineHeight, "clamp(20px, 4vw, 32px)")]),
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::Text,
        },
        Op::CreateView {
            id: 3,
            node_type: NodeType::Text,
        },
        Op::SetStyle {
            id: 3,
            patch: style(&[(StyleId::LineHeight, "calc(1rem + 4px)")]),
        },
        Op::SetChildren {
            id: 1,
            children: vec![2, 3],
        },
        Op::AttachRoot { id: 1 },
    ];
    kernel.apply(0, 1, &ops).unwrap();

    let line_height =
        |kernel: &Kernel, id: u32| match kernel.node(id).unwrap().computed(StyleId::LineHeight) {
            RowValue::LineHeight(lh) => lh,
            other => panic!("unexpected line-height {other:?}"),
        };

    // Viewport width 400 -> 4vw = 16 -> clamped to 20px; inherited by child 2.
    kernel
        .compute_layout(1, Offer::definite(400.0, 800.0))
        .unwrap();
    assert_eq!(line_height(&kernel, 1), LineHeight::Length(20.0));
    assert_eq!(line_height(&kernel, 2), LineHeight::Length(20.0));
    assert_eq!(line_height(&kernel, 3), LineHeight::Length(20.0));

    // Viewport width 700 -> 4vw = 28px; child 2 inherits the updated computed length.
    kernel
        .compute_layout(1, Offer::definite(700.0, 800.0))
        .unwrap();
    assert_eq!(line_height(&kernel, 1), LineHeight::Length(28.0));
    assert_eq!(line_height(&kernel, 2), LineHeight::Length(28.0));

    // Viewport width 1200 -> 4vw = 48 -> clamped to 32px.
    kernel
        .compute_layout(1, Offer::definite(1200.0, 800.0))
        .unwrap();
    assert_eq!(line_height(&kernel, 1), LineHeight::Length(32.0));
    assert_eq!(line_height(&kernel, 2), LineHeight::Length(32.0));

    // Root font size 24 -> calc(1rem + 4px) = 28px.
    kernel.set_root_font_size(24.0).unwrap();
    let receipt = kernel.apply(0, 2, &[]).unwrap();
    assert!(receipt.layout_invalidated);
    kernel
        .compute_layout(1, Offer::definite(1200.0, 800.0))
        .unwrap();
    assert_eq!(line_height(&kernel, 3), LineHeight::Length(28.0));
}

#[test]
fn line_height_equal_pixel_math_replacements_and_infinite_viewport_censor() {
    use exact_kernel::LineHeight;

    let mut kernel = Kernel::with_monospace();
    kernel
        .apply(
            0,
            1,
            &[
                Op::CreateView {
                    id: 1,
                    node_type: NodeType::Text,
                },
                Op::SetStyle {
                    id: 1,
                    patch: style(&[(StyleId::LineHeight, "20px")]),
                },
                Op::CreateView {
                    id: 2,
                    node_type: NodeType::Text,
                },
                Op::SetStyle {
                    id: 2,
                    patch: style(&[(StyleId::LineHeight, "calc(infinity * 1vw)")]),
                },
                Op::CreateView {
                    id: 3,
                    node_type: NodeType::Text,
                },
                Op::SetStyle {
                    id: 3,
                    patch: style(&[(StyleId::LineHeight, "calc(-infinity * 1vw)")]),
                },
                Op::AttachRoot { id: 1 },
                Op::AttachRoot { id: 2 },
                Op::AttachRoot { id: 3 },
            ],
        )
        .unwrap();
    let lh = |kernel: &Kernel, id: u32| match kernel.node(id).unwrap().computed(StyleId::LineHeight)
    {
        RowValue::LineHeight(v) => v,
        other => panic!("{other:?}"),
    };
    // Unset viewport: 0 * infinity -> NaN -> censored to 0px.
    assert_eq!(lh(&kernel, 2), LineHeight::Length(0.0));
    assert_eq!(lh(&kernel, 3), LineHeight::Length(0.0));
    // Positive viewport: +infinity -> LARGEST (2^25 px), -infinity -> clamped to 0px.
    kernel
        .compute_layout(2, Offer::definite(400.0, 800.0))
        .unwrap();
    assert_eq!(lh(&kernel, 2), LineHeight::Length(33_554_432.0));
    assert_eq!(lh(&kernel, 3), LineHeight::Length(0.0));

    // Equal-pixel replacement at 16px root: 20px -> calc(1rem + 4px) -> root 24px => 28px.
    kernel
        .apply(
            0,
            2,
            &[Op::SetStyle {
                id: 1,
                patch: style(&[(StyleId::LineHeight, "calc(1rem + 4px)")]),
            }],
        )
        .unwrap();
    kernel.set_root_font_size(24.0).unwrap();
    kernel.apply(0, 3, &[]).unwrap();
    assert_eq!(lh(&kernel, 1), LineHeight::Length(28.0));

    // Equal-pixel replacement between two math expressions at 16px root:
    // calc(1rem + 4px) -> calc(0.5rem + 12px) -> root 24px => 24px.
    kernel.set_root_font_size(16.0).unwrap();
    kernel.apply(0, 4, &[]).unwrap();
    assert_eq!(lh(&kernel, 1), LineHeight::Length(20.0));
    kernel
        .apply(
            0,
            5,
            &[Op::SetStyle {
                id: 1,
                patch: style(&[(StyleId::LineHeight, "calc(0.5rem + 12px)")]),
            }],
        )
        .unwrap();
    kernel.set_root_font_size(24.0).unwrap();
    kernel.apply(0, 6, &[]).unwrap();
    assert_eq!(lh(&kernel, 1), LineHeight::Length(24.0));

    // Equal-pixel replacement back from Math to plain px at 16px root: stops following root.
    kernel.set_root_font_size(16.0).unwrap();
    kernel.apply(0, 7, &[]).unwrap();
    assert_eq!(lh(&kernel, 1), LineHeight::Length(20.0));
    kernel
        .apply(
            0,
            8,
            &[Op::SetStyle {
                id: 1,
                patch: style(&[(StyleId::LineHeight, "20px")]),
            }],
        )
        .unwrap();
    kernel.set_root_font_size(24.0).unwrap();
    kernel.apply(0, 9, &[]).unwrap();
    assert_eq!(lh(&kernel, 1), LineHeight::Length(20.0));
}

#[test]
fn rem_and_calc_in_translate_and_press_translate_follow_root_font_size() {
    use exact_kernel::Vec2;

    let mut kernel = Kernel::with_monospace();
    let ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 2,
            patch: style(&[
                (StyleId::Translate, "calc(1rem - 4px) 0px"),
                (StyleId::TranslatePercent, "calc(1rem - 4px) 0px"),
                (StyleId::TranslateZ, "calc(1rem - 4px) 0px"),
            ]),
        },
        Op::CreateView {
            id: 3,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 3,
            patch: style(&[
                (
                    StyleId::Translate,
                    "calc(50% + 1rem - 4px) -0.5rem calc(2rem - 6px)",
                ),
                (
                    StyleId::TranslatePercent,
                    "calc(50% + 1rem - 4px) -0.5rem calc(2rem - 6px)",
                ),
                (
                    StyleId::TranslateZ,
                    "calc(50% + 1rem - 4px) -0.5rem calc(2rem - 6px)",
                ),
                (
                    StyleId::PressTranslate,
                    "calc(1rem - 4px) calc(25% + 0.5rem)",
                ),
                (
                    StyleId::PressTranslatePercent,
                    "calc(1rem - 4px) calc(25% + 0.5rem)",
                ),
            ]),
        },
        Op::SetChildren {
            id: 1,
            children: vec![2, 3],
        },
        Op::AttachRoot { id: 1 },
    ];
    kernel.apply(0, 1, &ops).unwrap();
    kernel
        .compute_layout(1, Offer::definite(400.0, 200.0))
        .unwrap();

    // At 16px root: 1rem - 4px = 12px, -0.5rem = -8px, 2rem - 6px = 26px.
    assert_eq!(
        kernel.node(2).unwrap().style.translate,
        Vec2 { x: 12.0, y: 0.0 }
    );
    assert_eq!(
        kernel.node(3).unwrap().style.translate,
        Vec2 { x: 12.0, y: -8.0 }
    );
    assert_eq!(
        kernel.node(3).unwrap().style.translate_percent,
        Vec2 { x: 50.0, y: 0.0 }
    );
    assert_eq!(kernel.node(3).unwrap().style.translate_z, 26.0);
    assert_eq!(
        kernel.node(3).unwrap().style.press_translate,
        Vec2 { x: 12.0, y: 8.0 }
    );
    assert_eq!(
        kernel.node(3).unwrap().style.press_translate_percent,
        Vec2 { x: 0.0, y: 25.0 }
    );

    // Viewport resize does not disturb rem-only translates.
    assert!(!kernel.set_viewport_basis(800.0, 600.0).unwrap());
    assert!(kernel.restated_is_empty());

    // Root font size change to 24px re-resolves translate, translate_z, and press_translate.
    assert!(kernel.set_root_font_size(24.0).unwrap());
    let receipt = kernel.apply(1, 2, &[]).unwrap();
    assert!(receipt.touched.contains(&kernel.node(2).unwrap().key));
    assert!(receipt.touched.contains(&kernel.node(3).unwrap().key));
    assert_eq!(
        kernel.node(2).unwrap().style.translate,
        Vec2 { x: 20.0, y: 0.0 }
    );
    assert_eq!(
        kernel.node(3).unwrap().style.translate,
        Vec2 { x: 20.0, y: -12.0 }
    );
    assert_eq!(
        kernel.node(3).unwrap().style.translate_percent,
        Vec2 { x: 50.0, y: 0.0 }
    );
    assert_eq!(kernel.node(3).unwrap().style.translate_z, 42.0);
    assert_eq!(
        kernel.node(3).unwrap().style.press_translate,
        Vec2 { x: 20.0, y: 12.0 }
    );
    assert_eq!(
        kernel.node(3).unwrap().style.press_translate_percent,
        Vec2 { x: 0.0, y: 25.0 }
    );

    // Equal-pixel replacement from rem calc to plain px at 24px root stops following root.
    kernel
        .apply(
            2,
            3,
            &[Op::SetStyle {
                id: 2,
                patch: style(&[(StyleId::Translate, "20px 0px")]),
            }],
        )
        .unwrap();
    kernel.set_root_font_size(32.0).unwrap();
    kernel.apply(3, 4, &[]).unwrap();
    assert_eq!(
        kernel.node(2).unwrap().style.translate,
        Vec2 { x: 20.0, y: 0.0 }
    );
    assert_eq!(
        kernel.node(3).unwrap().style.translate,
        Vec2 { x: 28.0, y: -16.0 }
    );

    // Equal-pixel replacement from plain px (20px) to calc(1rem - 12px) at 32px root resumes following root.
    kernel
        .apply(
            4,
            5,
            &[Op::SetStyle {
                id: 2,
                patch: style(&[(StyleId::Translate, "calc(1rem - 12px) 0px")]),
            }],
        )
        .unwrap();
    assert_eq!(
        kernel.node(2).unwrap().style.translate,
        Vec2 { x: 20.0, y: 0.0 }
    );
    kernel.set_root_font_size(16.0).unwrap();
    kernel.apply(5, 6, &[]).unwrap();
    assert_eq!(
        kernel.node(2).unwrap().style.translate,
        Vec2 { x: 4.0, y: 0.0 }
    );
}

#[test]
fn overflowing_rem_translate_axis_clamps_without_freezing_sibling_axis() {
    use exact_kernel::Vec2;

    let mut kernel = Kernel::with_monospace();
    let ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 2,
            patch: style(&[
                (StyleId::Translate, "2e37rem 1rem 2e37rem"),
                (StyleId::TranslatePercent, "2e37rem 1rem 2e37rem"),
                (StyleId::TranslateZ, "2e37rem 1rem 2e37rem"),
                (StyleId::PressTranslate, "-2e37rem 1rem"),
                (StyleId::PressTranslatePercent, "-2e37rem 1rem"),
            ]),
        },
        Op::SetChildren {
            id: 1,
            children: vec![2],
        },
        Op::AttachRoot { id: 1 },
    ];
    kernel.apply(0, 1, &ops).unwrap();
    kernel
        .compute_layout(1, Offer::definite(400.0, 200.0))
        .unwrap();

    assert_eq!(
        kernel.node(2).unwrap().style.translate,
        Vec2 {
            x: (2e37_f64 * 16.0) as f32,
            y: 16.0,
        }
    );
    assert_eq!(
        kernel.node(2).unwrap().style.translate_z,
        (2e37_f64 * 16.0) as f32
    );
    assert_eq!(
        kernel.node(2).unwrap().style.press_translate,
        Vec2 {
            x: (-2e37_f64 * 16.0) as f32,
            y: 16.0,
        }
    );

    // Growing root to 24px overflows 2e37rem past f32::MAX; x/z clamp independently
    // while y still updates from 16px to 24px.
    assert!(kernel.set_root_font_size(24.0).unwrap());
    kernel.apply(1, 2, &[]).unwrap();
    assert_eq!(
        kernel.node(2).unwrap().style.translate,
        Vec2 {
            x: f32::MAX,
            y: 24.0,
        }
    );
    assert_eq!(kernel.node(2).unwrap().style.translate_z, f32::MAX);
    assert_eq!(
        kernel.node(2).unwrap().style.press_translate,
        Vec2 {
            x: -f32::MAX,
            y: 24.0,
        }
    );

    // Shrinking back to 16px restores the exact resolved values.
    assert!(kernel.set_root_font_size(16.0).unwrap());
    kernel.apply(2, 3, &[]).unwrap();
    assert_eq!(
        kernel.node(2).unwrap().style.translate,
        Vec2 {
            x: (2e37_f64 * 16.0) as f32,
            y: 16.0,
        }
    );
    assert_eq!(
        kernel.node(2).unwrap().style.translate_z,
        (2e37_f64 * 16.0) as f32
    );
    assert_eq!(
        kernel.node(2).unwrap().style.press_translate,
        Vec2 {
            x: (-2e37_f64 * 16.0) as f32,
            y: 16.0,
        }
    );

    // 1e38rem overflows even at CSS's initial 16px root and stays refused.
    assert!(StyleProps::default()
        .set_dynamic(StyleId::Translate, &StyleValue::Text("1e38rem 0px".into()))
        .is_err());
}

#[test]
fn type_token_math_font_size_holds_floor_at_16px_and_17pt_and_scales_with_dynamic_type() {
    use exact_kernel::style::theme::{self, Kind};
    use exact_kernel::LineHeight;

    let table = theme::kinded([
        (
            "type.section",
            "max(23px, 1.3529rem)/1.2174 #0",
            false,
            Kind::Type,
            false,
        ),
        (
            "type.clamped",
            "clamp(14px, 1rem, 24px)/max(20px, 1.25rem) #0",
            false,
            Kind::Type,
            false,
        ),
        (
            "type.capped",
            "min(-exact-subheadline, 24px)/1.2 #0",
            false,
            Kind::Type,
            false,
        ),
    ]);
    let _scope = theme::bind(&table);

    let mut kernel = Kernel::with_monospace();
    let ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::Text,
        },
        Op::SetStyle {
            id: 2,
            patch: style(&[
                (StyleId::FontSize, "type.section"),
                (StyleId::LineHeight, "type.section"),
            ]),
        },
        Op::CreateView {
            id: 3,
            node_type: NodeType::Text,
        },
        Op::SetStyle {
            id: 3,
            patch: style(&[
                (StyleId::FontSize, "type.clamped"),
                (StyleId::LineHeight, "type.clamped"),
            ]),
        },
        Op::CreateView {
            id: 4,
            node_type: NodeType::Text,
        },
        Op::SetStyle {
            id: 4,
            patch: style(&[
                (StyleId::FontSize, "type.capped"),
                (StyleId::LineHeight, "type.capped"),
            ]),
        },
        Op::SetChildren {
            id: 1,
            children: vec![2, 3, 4],
        },
        Op::AttachRoot { id: 1 },
    ];
    kernel.apply(0, 1, &ops).unwrap();

    let size = |k: &Kernel, id: u32| k.node(id).unwrap().style.font_size;
    let leading = |k: &Kernel, id: u32| k.node(id).unwrap().style.line_height;

    // Web / Android default 16px: max(23, 21.6464) = 23.
    assert_eq!(size(&kernel, 2), 23.0);
    assert_eq!(
        leading(&kernel, 2),
        LineHeight::Number(f64::from(1.2174_f32))
    );
    assert_eq!(size(&kernel, 3), 16.0);
    assert_eq!(leading(&kernel, 3), LineHeight::Length(20.0));

    // iOS default 17pt: max(23, 22.9993) = 23 — exact mock-up size without 6.25% inflation.
    assert!(kernel.set_root_font_size(17.0).unwrap());
    kernel.apply(1, 2, &[]).unwrap();
    assert_eq!(size(&kernel, 2), 23.0);
    assert_eq!(size(&kernel, 3), 17.0);
    assert_eq!(leading(&kernel, 3), LineHeight::Length(21.25));

    // Larger Dynamic Type (20pt): 1.3529 * 20 = 27.058 > 23, so section scales up.
    assert!(kernel.set_root_font_size(20.0).unwrap());
    kernel.apply(2, 3, &[]).unwrap();
    assert!((size(&kernel, 2) - (1.3529_f64 * 20.0) as f32).abs() < 1e-4);
    assert_eq!(size(&kernel, 3), 20.0);
    assert_eq!(leading(&kernel, 3), LineHeight::Length(25.0));

    // Accessibility size (28pt): section grows further, clamped caps at 24, capped caps at 24.
    assert!(kernel.set_root_font_size(28.0).unwrap());
    kernel.apply(3, 4, &[]).unwrap();
    assert!((size(&kernel, 2) - (1.3529_f64 * 28.0) as f32).abs() < 1e-4);
    assert_eq!(size(&kernel, 3), 24.0);
    assert_eq!(size(&kernel, 4), 24.0);

    // Small text size (12pt): clamped floors at 14, section holds 23.
    assert!(kernel.set_root_font_size(12.0).unwrap());
    kernel.apply(4, 5, &[]).unwrap();
    assert_eq!(size(&kernel, 2), 23.0);
    assert_eq!(size(&kernel, 3), 14.0);
    assert_eq!(leading(&kernel, 3), LineHeight::Length(20.0));
}
