use crate::{
    Frame, Kernel, MonospaceMeasurer, NodeType, Offer, Op, PropId, StyleId, StyleProps, StyleValue,
};

fn kernel(ops: &[Op]) -> Kernel {
    let mut k = Kernel::new(Box::new(MonospaceMeasurer::default()));
    k.apply(0, 1, ops).unwrap();
    k
}

fn create(ids: impl IntoIterator<Item = u32>, node_type: NodeType) -> Vec<Op> {
    ids.into_iter()
        .map(|id| Op::CreateView { id, node_type })
        .collect()
}

#[test]
fn retirement_tracking_cannot_start_after_a_view_was_removed() {
    let mut k = kernel(&create([5], NodeType::View));
    k.apply(0, 2, &[Op::DestroyView { id: 5 }]).unwrap();
    assert!(!k.view_was_removed(5));
    k = k.with_view_retirement_tracking();
    k.apply(0, 3, &create([7], NodeType::View)).unwrap();
    k.apply(0, 4, &[Op::DestroyView { id: 7 }]).unwrap();
    assert!(!k.view_was_removed(7));
}

#[test]
fn a_removed_view_id_survives_rehydration_but_can_be_live_again() {
    let mut k = Kernel::with_monospace().with_view_retirement_tracking();
    k.apply(0, 1, &create([5, 7], NodeType::View)).unwrap();
    k.apply(0, 2, &[Op::DestroyView { id: 5 }]).unwrap();
    assert!(k.view_was_removed(5));
    assert!(!k.view_was_removed(6));
    assert!(!k.view_was_removed(7));
    k = k.rehydrate(Box::new(MonospaceMeasurer::default()));
    assert!(k.view_was_removed(5));
    k.apply(0, 3, &create([5], NodeType::View)).unwrap();
    assert!(!k.view_was_removed(5));
    k.apply(0, 4, &[Op::DestroyView { id: 5 }]).unwrap();
    assert!(k.view_was_removed(5));
    k.reset();
    assert!(!k.view_was_removed(5));
    k.apply(0, 5, &create([7], NodeType::View)).unwrap();
    k.apply(0, 6, &[Op::DestroyView { id: 7 }]).unwrap();
    assert!(k.view_was_removed(7));
}

fn staged_capacities(staged: &super::Staged<'_>) -> [usize; 6] {
    [
        staged.created.capacity(),
        staged.destroyed.capacity(),
        staged.parents.capacity(),
        staged.children.capacity(),
        staged.roots_added.capacity(),
        staged.roots_removed.capacity(),
    ]
}

#[test]
fn transaction_capacity_follows_the_operations_and_is_bounded_by_nodes() {
    let kids: Vec<_> = (10..1_010).collect();
    let mut ops = create([1, 2], NodeType::View);
    ops.extend(create(kids.iter().copied(), NodeType::View));
    ops.extend([children(1, &kids), Op::AttachRoot { id: 1 }]);
    let k = kernel(&ops);
    let arena = k.arena();

    for ops in [vec![], vec![tall(1, 20.0); 100]] {
        let capacity = super::capacity::Batch::new(arena, &ops);
        let staged = super::Staged::new(arena, &capacity);
        assert_eq!(staged_capacities(&staged), [0; 6]);
    }
    // Both incoming children and those detached from an existing list can
    // outnumber operations. Repeated lists still name only this tree's IDs.
    for ops in [
        vec![children(2, &kids)],
        vec![children(1, &[])],
        vec![children(2, &kids); 100],
    ] {
        let capacity = super::capacity::Batch::new(arena, &ops);
        assert!(capacity.parents >= kids.len());
        assert!(capacity.parents <= arena.live_count());
        let staged = super::Staged::new(arena, &capacity);
        assert!(staged.parents.capacity() >= kids.len());
        assert!(staged.parents.capacity() < 2 * arena.live_count());
        assert_eq!(staged.created.capacity(), 0);
        assert_eq!(staged.destroyed.capacity(), 0);
        assert_eq!(staged.roots_added.capacity(), 0);
        assert_eq!(staged.roots_removed.capacity(), 0);
    }

    let ops = create(2_000..2_020, NodeType::View);
    let capacity = super::capacity::Batch::new(arena, &ops);
    let staged = super::Staged::new(arena, &capacity);
    assert!(staged.created.capacity() >= 20);
    assert!(staged.parents.capacity() >= 20);
    assert!(staged.children.capacity() >= 20);
    assert_eq!(staged.destroyed.capacity(), 0);
    assert_eq!(staged.roots_added.capacity(), 0);
    assert_eq!(staged.roots_removed.capacity(), 0);

    for (ops, added, removed) in [
        (vec![Op::DestroyView { id: 10 }], 0, 0),
        (vec![Op::DestroyView { id: 1 }], 0, 1),
        (
            vec![Op::AttachRoot { id: 2 }, Op::DestroyView { id: 2 }],
            1,
            1,
        ),
    ] {
        let capacity = super::capacity::Batch::new(arena, &ops);
        assert_eq!(capacity.roots_added, added);
        assert_eq!(capacity.roots_removed, removed);
    }
}

#[test]
fn subtree_reservation_uses_the_staged_tree() {
    let kids: Vec<_> = (10..1_010).collect();
    let mut ops = create([1, 2, 3], NodeType::View);
    ops.extend(create(kids.iter().copied(), NodeType::View));
    ops.extend([children(2, &kids), children(1, &[2, 3])]);
    let k = kernel(&ops);
    let arena = k.arena();
    let ops = [Op::DestroyView { id: 3 }];
    let capacity = super::capacity::Batch::new(arena, &ops);
    let mut staged = super::Staged::new(arena, &capacity);
    // A preceding op moves a sibling and its children under this target.
    staged.parents.insert(2, Some(3));
    staged.children.insert(3, vec![2]);
    staged.destroy(3, &mut Vec::new());
    assert_eq!(staged.destroyed.len(), 1_002);
    assert!(!staged.destroyed.contains(&1));
    assert_eq!(staged.parent_of(3), None);
    assert!(kids.iter().all(|id| staged.destroyed.contains(id)));
}

#[test]
fn continuation_reserves_each_phases_creations_and_keeps_receipt_order() {
    use crate::arena::NodeArena;
    use crate::layout::Unmirrored;
    use crate::selector::SelectorIndex;

    let mut arena = NodeArena::new();
    let mut layout = Unmirrored;
    let mut selectors = SelectorIndex::default();
    let mut commit = super::DocumentCommit::new(7, 0, 1);
    let mut expected = Vec::new();
    for ids in [1..21, 21..61] {
        let ops = create(ids.clone(), NodeType::View);
        super::continue_document(
            super::Target {
                arena: &mut arena,
                layout: &mut layout,
                selectors: &mut selectors,
            },
            &ops,
            None,
            &mut commit,
        )
        .unwrap();
        expected.extend(ids.map(|id| arena.key_of(id).unwrap()));
        assert_eq!(commit.created.len(), expected.len());
        assert!(commit.created.capacity() >= expected.len());
    }
    let before = commit.created.capacity();
    super::continue_document(
        super::Target {
            arena: &mut arena,
            layout: &mut layout,
            selectors: &mut selectors,
        },
        &[tall(1, 10.0)],
        None,
        &mut commit,
    )
    .unwrap();
    assert_eq!(commit.created.capacity(), before);
    assert_eq!(super::finish_document(&arena, commit).created, expected);
}

fn children(id: u32, children: &[u32]) -> Op {
    Op::SetChildren {
        id,
        children: children.to_vec(),
    }
}

fn tall(id: u32, height: f64) -> Op {
    let mut patch = StyleProps::default();
    patch
        .set_dynamic(StyleId::Height, &StyleValue::Number(height))
        .unwrap();
    Op::SetStyle {
        id,
        patch: Box::new(patch),
    }
}

fn relative_style(id: u32, rows: &[(StyleId, &str)]) -> Op {
    let mut patch = StyleProps::default();
    for &(row, value) in rows {
        patch
            .set_dynamic(row, &StyleValue::Text(value.into()))
            .unwrap();
    }
    Op::SetStyle {
        id,
        patch: Box::new(patch),
    }
}

fn relative_work(f: impl FnOnce()) -> usize {
    super::relative::RESOLVED.with(|count| count.set(0));
    f();
    super::relative::RESOLVED.with(|count| count.get())
}

#[test]
fn viewport_resolution_visits_only_changed_bases_and_their_font_dependents() {
    let mut ops = create(1..=4, NodeType::View);
    ops.extend([
        relative_style(2, &[(StyleId::FontSize, "5vw")]),
        relative_style(3, &[(StyleId::FontSize, "5vh")]),
        relative_style(4, &[(StyleId::Width, "2em")]),
        children(2, &[4]),
        children(1, &[2, 3]),
        Op::AttachRoot { id: 1 },
    ]);
    let mut k = kernel(&ops);
    k.compute_layout(1, Offer::definite(400.0, 600.0)).unwrap();
    assert_eq!(
        relative_work(|| {
            k.compute_layout(1, Offer::definite(400.0, 800.0)).unwrap();
        }),
        1
    );
    assert_eq!(
        relative_work(|| {
            k.compute_layout(1, Offer::definite(800.0, 800.0)).unwrap();
        }),
        2
    );
    assert_eq!(
        relative_work(|| {
            k.set_env(crate::Env::new(10.0, 0.0, 0.0, 0.0)).unwrap();
            k.compute_layout(1, Offer::definite(800.0, 800.0)).unwrap();
            k.apply(0, 2, &[]).unwrap();
        }),
        0
    );
}

#[test]
fn unrelated_commits_do_not_resolve_relative_rows() {
    let mut ops = create(1..=1_001, NodeType::View);
    let ramp = format!("-exact-{}", crate::LENGTH_RAMPS[0].0);
    for id in 2..=1_001 {
        let rows: &[(StyleId, &str)] = match id % 5 {
            0 => &[
                (StyleId::PaddingLeft, "1rem"),
                (StyleId::MarginBottom, "1rem"),
            ],
            1 => &[(StyleId::FontSize, "2em"), (StyleId::Width, "1em")],
            2 => &[(StyleId::FontSize, "-exact-body")],
            3 => &[(StyleId::BorderWidthTop, "-exact-hairline")],
            _ => &[(StyleId::Height, &ramp)],
        };
        ops.push(relative_style(id, rows));
    }
    ops.extend([
        children(1, &(2..=1_001).collect::<Vec<_>>()),
        Op::AttachRoot { id: 1 },
    ]);
    let mut k = kernel(&ops);
    assert_eq!(
        relative_work(|| {
            k.apply(0, 2, &[prop(1, PropId::TestId, "renamed")])
                .unwrap();
            k.apply(0, 3, &[prop(1_001, PropId::TestId, "leaf")])
                .unwrap();
            k.apply(0, 4, &[]).unwrap();
            k.set_bold_text(true);
            k.apply(0, 5, &[]).unwrap();
        }),
        0
    );
    assert_eq!(
        relative_work(|| {
            k.apply(
                0,
                6,
                &[relative_style(1_000, &[(StyleId::PaddingLeft, "2rem")])],
            )
            .unwrap();
        }),
        1
    );
    assert_eq!(
        k.node(1_000).unwrap().style.padding_left,
        crate::Dimension::Points(32.0)
    );
    assert_eq!(
        relative_work(|| {
            k.set_root_font_size(24.0).unwrap();
            k.set_display_scale(2.0).unwrap();
            k.apply(0, 7, &[]).unwrap();
        }),
        1_000
    );
    assert_eq!(
        k.node(1_000).unwrap().style.padding_left,
        crate::Dimension::Points(48.0)
    );
    assert_eq!(k.node(3).unwrap().style.border_width_top, 0.5);
    assert_eq!(
        relative_work(|| {
            k.apply(0, 8, &[]).unwrap();
        }),
        0
    );
}

#[test]
fn relative_font_changes_resolve_only_the_dependent_branch_in_parent_order() {
    let mut ops = create(1..=9, NodeType::View);
    ops.extend([
        relative_style(1, &[(StyleId::FontSize, "10px")]),
        relative_style(3, &[(StyleId::FontSize, "2em")]),
        relative_style(5, &[(StyleId::FontSize, "3em")]),
        relative_style(6, &[(StyleId::Width, "1em")]),
        relative_style(7, &[(StyleId::FontSize, "40px")]),
        relative_style(8, &[(StyleId::FontSize, "2em")]),
        relative_style(9, &[(StyleId::Width, "1em")]),
        children(1, &[2, 7]),
        children(2, &[3]),
        children(3, &[4]),
        children(4, &[5]),
        children(5, &[6]),
        children(7, &[8]),
        children(8, &[9]),
        Op::AttachRoot { id: 1 },
    ]);
    let mut k = kernel(&ops);
    // The leaf is already queued when resolving 3 discovers that 5 needs
    // resolving too. Its new font must reach 6 before 6 resolves its width.
    assert_eq!(
        relative_work(|| {
            k.apply(
                0,
                2,
                &[
                    relative_style(6, &[(StyleId::Width, "2em")]),
                    relative_style(1, &[(StyleId::FontSize, "12px")]),
                ],
            )
            .unwrap();
        }),
        3
    );
    assert_eq!(k.node(3).unwrap().style.font_size, 24.0);
    assert_eq!(k.node(5).unwrap().style.font_size, 72.0);
    assert_eq!(
        k.node(6).unwrap().style.width,
        crate::Dimension::Points(144.0)
    );
    assert_eq!(
        k.node(9).unwrap().style.width,
        crate::Dimension::Points(80.0)
    );
    assert_eq!(
        relative_work(|| {
            k.apply(0, 3, &[children(7, &[8, 3])]).unwrap();
        }),
        3
    );
    assert_eq!(k.node(3).unwrap().style.font_size, 80.0);
    assert_eq!(
        k.node(6).unwrap().style.width,
        crate::Dimension::Points(480.0)
    );
    assert_eq!(
        relative_work(|| {
            k.apply(0, 4, &[children(7, &[8]), Op::AttachRoot { id: 3 }])
                .unwrap();
        }),
        3
    );
    assert_eq!(k.node(3).unwrap().style.font_size, 32.0);
    assert_eq!(
        k.node(6).unwrap().style.width,
        crate::Dimension::Points(192.0)
    );
}

#[test]
fn pending_relative_rows_do_not_survive_removal_or_slot_reuse() {
    let mut k = kernel(&create([1, 2], NodeType::View));
    assert_eq!(
        relative_work(|| {
            k.apply(
                0,
                2,
                &[
                    relative_style(1, &[(StyleId::Width, "1em")]),
                    Op::ClearStyle {
                        id: 1,
                        mask: crate::StyleMask::of(StyleId::Width),
                        written: false,
                    },
                    relative_style(2, &[(StyleId::Width, "1em")]),
                    Op::DestroyView { id: 2 },
                    Op::CreateView {
                        id: 3,
                        node_type: NodeType::View,
                    },
                    relative_style(3, &[(StyleId::Width, "2rem")]),
                ],
            )
            .unwrap();
        }),
        1
    );
    assert_eq!(k.node(1).unwrap().style.width, crate::Dimension::Auto);
    assert_eq!(
        k.node(3).unwrap().style.width,
        crate::Dimension::Points(32.0)
    );
    assert_eq!(
        relative_work(|| {
            k.apply(0, 3, &[]).unwrap();
        }),
        0
    );
}

/// `color` on `id`, written by its author or implied by the compiler.
fn colour(id: u32, value: &str, written: bool) -> Op {
    let mut patch = StyleProps::default();
    patch
        .set_dynamic(StyleId::TextColor, &StyleValue::Text(value.into()))
        .unwrap();
    if written {
        patch.written.set(StyleId::TextColor);
    }
    Op::SetStyle {
        id,
        patch: Box::new(patch),
    }
}

/// LLP 1115.000 D2: "written" is a fact each row carries. A patch says it
/// for each row it sets, the node keeps it beside the row, and a child that
/// only inherits the value has no row and so no bit.
#[test]
fn a_node_keeps_which_of_its_rows_its_author_wrote() {
    let mut ops = create([1, 2, 3], NodeType::View);
    ops.extend([children(1, &[2, 3]), Op::AttachRoot { id: 1 }]);
    ops.extend([colour(1, "#111111", true), colour(2, "#111111", false)]);
    let mut k = kernel(&ops);
    let wrote = |k: &Kernel, id: u32| k.node(id).unwrap().style.written;
    let row = crate::StyleMask::of(StyleId::TextColor);
    assert_eq!(wrote(&k, 1), row, "the author's row");
    assert!(
        wrote(&k, 2).is_empty(),
        "the compiler's row: set, not written"
    );
    assert!(k.node(2).unwrap().style.mask.has(StyleId::TextColor));
    // Inherited: the value arrives, the bit does not.
    let child = k.node(3).unwrap();
    let computed = child.computed_style(crate::StyleMask::INHERITED);
    assert_eq!(computed.text_color, k.node(1).unwrap().style.text_color);
    assert!(computed.written.is_empty() && child.style.written.is_empty());
    // A written value equal to the parent's is still written; the same
    // value with another bit is a change the node's hosts hear of.
    let touched = k.apply(0, 2, &[colour(2, "#111111", true)]).unwrap();
    assert_eq!(wrote(&k, 2), row);
    assert!(touched.touched.contains(&k.node(2).unwrap().key));
    // Another row's patch leaves the bit; the row's own patch replaces it.
    k.apply(0, 3, &[tall(1, 40.0)]).unwrap();
    assert_eq!(wrote(&k, 1), row);
    k.apply(0, 4, &[colour(1, "#222222", false)]).unwrap();
    assert!(wrote(&k, 1).is_empty(), "the winner's bit");
    // A cleared row has no bit.
    k.apply(
        0,
        5,
        &[Op::ClearStyle {
            id: 2,
            mask: row,
            written: false,
        }],
    )
    .unwrap();
    assert!(wrote(&k, 2).is_empty() && !k.node(2).unwrap().style.mask.has(StyleId::TextColor));
}

#[test]
fn explicit_clear_intent_changes_without_an_own_value() {
    let color = StyleId::TextColor;
    let row = crate::StyleMask::of(color);
    let mut ops = create([1, 2, 3], NodeType::View);
    ops.extend([children(1, &[2]), Op::AttachRoot { id: 1 }]);
    ops.push(colour(1, "#123456", true));
    let mut k = kernel(&ops);
    let clear = |id| {
        let mut patch = StyleProps::default();
        patch.written = row;
        Op::SetStyle {
            id,
            patch: Box::new(patch),
        }
    };
    let initial = k.node(3).unwrap().text_color();
    for id in [2, 3] {
        let before = k.node(id).unwrap().text_color();
        let receipt = k.apply(0, 2, &[clear(id)]).unwrap();
        let node = k.node(id).unwrap();
        assert!(!node.style.mask.has(color));
        assert!(node.style.written.has(color));
        assert_eq!(node.text_color(), before);
        assert!(
            receipt.touched.contains(&node.key),
            "intent is observable even at the same color"
        );
        assert!(k.apply(0, 3, &[clear(id)]).unwrap().touched.is_empty());
    }
    k.apply(0, 3, &[tall(2, 40.0)]).unwrap();
    assert!(!k.node(2).unwrap().style.mask.has(color));
    assert!(k.node(2).unwrap().style.written.has(color));
    k.apply(0, 4, &[colour(1, "#654321", true)]).unwrap();
    assert_eq!(
        k.node(2).unwrap().text_color(),
        k.node(1).unwrap().text_color()
    );
    k.apply(0, 5, &[children(1, &[])]).unwrap();
    assert_eq!(
        k.node(2).unwrap().text_color(),
        initial,
        "detaching does not freeze inherited ink"
    );
    k.apply(0, 6, &[children(1, &[2])]).unwrap();
    assert_eq!(
        k.node(2).unwrap().text_color(),
        k.node(1).unwrap().text_color()
    );
    k.apply(0, 7, &[colour(2, "#654321", true)]).unwrap();
    assert!(k.node(2).unwrap().style.mask.has(color));
    k.apply(0, 8, &[clear(2)]).unwrap();
    assert!(!k.node(2).unwrap().style.mask.has(color));
    assert!(k.node(2).unwrap().style.written.has(color));
    let removed = k
        .apply(
            0,
            9,
            &[Op::ClearStyle {
                id: 2,
                mask: row,
                written: false,
            }],
        )
        .unwrap();
    assert!(removed.touched.contains(&k.node(2).unwrap().key));
    assert!(!k.node(2).unwrap().style.written.has(color));
}

fn prop(id: u32, prop: PropId, value: &str) -> Op {
    Op::SetProp {
        id,
        prop,
        value: value.into(),
    }
}

/// Child-list work and attached engine removals during `f`.
fn work(f: impl FnOnce()) -> (usize, usize) {
    super::CHILD_WORK.with(|w| w.set((0, 0)));
    f();
    super::CHILD_WORK.with(|w| w.get())
}

/// Frames of `ids` after one layout, and whether the engine holds exactly
/// the live layout boxes (inline runs belong to their paragraph).
fn laid_out(k: &mut Kernel, ids: &[u32]) -> (Vec<(u32, Frame)>, bool) {
    k.compute_layout(1, Offer::definite(400.0, 800.0)).unwrap();
    let frames = ids
        .iter()
        .map(|&id| (id, k.node(id).unwrap().frame))
        .collect();
    let boxes = k
        .arena()
        .iter_live()
        .filter(|s| !k.arena().is_inline_run(*s))
        .count();
    (frames, k.engine_nodes() == boxes)
}

#[test]
fn inline_runs_need_no_engine_nodes_and_promote_with_current_style() {
    let mut first = create([1, 5], NodeType::View);
    first.extend(create(2..5, NodeType::Text));
    first.extend([
        prop(3, PropId::Text, "alpha"),
        prop(4, PropId::Text, " beta"),
        children(3, &[4]),
        children(2, &[3]),
        children(1, &[2, 5]),
        Op::AttachRoot { id: 1 },
    ]);
    let batches = [
        first,
        vec![tall(3, 37.0), prop(4, PropId::Text, " changed inline")],
        vec![children(5, &[3])],
        vec![children(2, &[3])],
        vec![children(2, &[])],
        vec![children(5, &[3]), children(2, &[3]), children(5, &[3])],
        vec![
            Op::DestroyView { id: 3 },
            Op::CreateView {
                id: 3,
                node_type: NodeType::Text,
            },
            prop(3, PropId::Text, "reused"),
            children(2, &[3]),
        ],
        vec![children(2, &[]), Op::AttachRoot { id: 3 }],
    ];
    for on_demand in [false, true] {
        let mut k = if on_demand {
            Kernel::with_monospace_on_demand()
        } else {
            Kernel::with_monospace()
        };
        for (round, batch) in batches.iter().enumerate() {
            k.apply(0, round as u64, batch).unwrap();
            let mut rebuilt = k.rehydrate(Box::new(MonospaceMeasurer::default()));
            let mut replay = Kernel::with_monospace();
            for (i, ops) in batches[..=round].iter().enumerate() {
                replay.apply(0, i as u64, ops).unwrap();
            }
            for root in k.roots() {
                for tree in [&mut k, &mut rebuilt, &mut replay] {
                    tree.compute_layout(root, Offer::definite(400.0, 800.0))
                        .unwrap();
                }
            }
            for slot in k.arena().iter_live() {
                let arena = k.arena();
                assert_eq!(arena.taffy(slot).is_none(), arena.is_inline_run(slot));
                let id = arena.local_id(slot);
                let frame = k.node(id).unwrap().frame;
                assert_eq!(
                    frame,
                    rebuilt.node(id).unwrap().frame,
                    "round {round}: rebuild {id}"
                );
                assert_eq!(
                    frame,
                    replay.node(id).unwrap().frame,
                    "round {round}: replay {id}"
                );
            }
            if round == 0 {
                assert_eq!(k.engine_nodes(), 3);
                assert_eq!(k.live_count(), 5);
            }
            if round == 2 || round == 5 {
                assert_eq!(k.node(3).unwrap().frame.height, 37.0);
                assert_eq!(k.node(4).unwrap().frame, Frame::default());
            }
        }
    }
}

/// Moving N children in one op and destroying N children one op each
/// once cost O(N²): every moved or destroyed child cloned and filtered
/// its siblings in validation, then pruned and re-sent them to the
/// engine (8,000 moves: 685 ms; 8,000 destroys: 802 ms, release). Each
/// old parent is now pruned once per op or run of destroys.
#[test]
fn moving_or_destroying_many_children_is_linear_in_them() {
    for n in [1_000u32, 8_000] {
        let kids: Vec<u32> = (10..10 + n).collect();
        let mut ops = create([1, 2, 3], NodeType::View);
        ops.extend(create(kids.iter().copied(), NodeType::View));
        for &id in &kids {
            ops.push(tall(id, 1.0));
            ops.push(prop(id, PropId::TestId, "row"));
        }
        ops.extend([
            children(2, &kids),
            children(1, &[2, 3]),
            Op::AttachRoot { id: 1 },
        ]);
        let mut k = kernel(&ops);
        let (entries, attached) = work(|| {
            k.apply(0, 2, &[children(3, &kids)]).unwrap();
        });
        assert!(entries <= 4 * n as usize, "moving {n}: {entries} entries");
        assert_eq!(attached, 0);
        assert!(k.node(2).unwrap().children().is_empty());
        assert_eq!(k.node(3).unwrap().children(), kids);
        let (frames, engine_matches) = laid_out(&mut k, &[3]);
        assert_eq!(frames[0].1.height, n as f32);
        assert!(engine_matches);

        let destroys: Vec<Op> = kids.iter().map(|&id| Op::DestroyView { id }).collect();
        let (entries, attached) = work(|| {
            let receipt = k.apply(0, 3, &destroys).unwrap();
            assert_eq!(receipt.destroyed.len(), n as usize);
        });
        assert!(
            entries <= 4 * n as usize,
            "destroying {n}: {entries} entries"
        );
        assert_eq!(attached, 0);
        assert!(k.node(3).unwrap().children().is_empty());
        assert!(k.find_by_test_id("row").is_empty());
        let (frames, engine_matches) = laid_out(&mut k, &[3]);
        assert_eq!(frames[0].1.height, 0.0);
        assert!(engine_matches);
        assert_eq!(k.live_count(), 3);
    }
}

/// Destroying a subtree once grouped its departing selector names by
/// inserting each into a sorted vector, which moved the vector's tail for
/// every name that arrived before the last: N²/2 moves when the names
/// descend (40,000 children: 682 ms, release). Destroying one parent of
/// 40,000 children takes about as long in either order.
#[test]
fn destroying_a_subtree_takes_as_long_whatever_its_selector_names_order() {
    let n = 40_000u32;
    let destroy = |descending: bool| {
        let kids: Vec<u32> = (10..10 + n).collect();
        let mut ops = create([1], NodeType::View);
        ops.extend(create(kids.iter().copied(), NodeType::View));
        for (i, &id) in kids.iter().enumerate() {
            let rank = if descending { n as usize - i } else { i };
            let name = format!("row-{rank:08}");
            // Every hundredth child shares one test id; every tenth also
            // carries an `id`.
            if i % 100 == 0 {
                ops.push(prop(id, PropId::TestId, "shared"));
            } else {
                ops.push(prop(id, PropId::TestId, &name));
            }
            if i % 10 == 0 {
                ops.push(prop(id, PropId::Id, &name));
            }
        }
        ops.extend([children(1, &kids), Op::AttachRoot { id: 1 }]);
        let mut k = kernel(&ops);
        assert_eq!(k.find_by_test_id("shared").len(), n as usize / 100);
        let start = std::time::Instant::now();
        let receipt = k.apply(0, 2, &[Op::DestroyView { id: 1 }]).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(receipt.destroyed.len(), n as usize + 1);
        assert_eq!(k.live_count(), 0);
        assert!(k.find_by_test_id("shared").is_empty());
        for rank in [1, 5, n as usize - 10, n as usize - 1] {
            let name = format!("row-{rank:08}");
            assert!(k.find_by_test_id(&name).is_empty(), "{name}");
            assert!(k.find_by_id(&name).is_empty(), "{name}");
        }
        elapsed
    };
    let (up, down) = (destroy(false), destroy(true));
    assert!(
        down < up * 2 + std::time::Duration::from_millis(100),
        "descending names took {down:?}, ascending {up:?}"
    );
}

/// The batched detach against what one op at a time built: destroys
/// that later ops read, a parent destroyed after its children, a slot
/// reused within the batch, moves from several parents, inline runs.
#[test]
fn batched_detaches_leave_the_tree_a_fresh_build_has() {
    let base = || {
        let mut ops = create([1, 2, 3, 4], NodeType::View);
        ops.extend(create(10..15, NodeType::View));
        ops.extend((10..15).map(|id| tall(id, id as f64)));
        ops.extend([
            prop(12, PropId::TestId, "twelve"),
            children(2, &[10, 11, 12]),
            children(3, &[13, 14]),
            children(1, &[2, 3, 4]),
            Op::AttachRoot { id: 1 },
        ]);
        ops
    };
    let ids = [1, 2, 3, 4];
    let cases: Vec<(&str, Vec<Op>, Vec<Op>)> = vec![
        (
            "children then their parent",
            vec![
                Op::DestroyView { id: 10 },
                Op::DestroyView { id: 11 },
                Op::DestroyView { id: 2 },
            ],
            vec![Op::DestroyView { id: 2 }],
        ),
        (
            "a destroy then a reorder of the survivors",
            vec![Op::DestroyView { id: 10 }, children(2, &[12, 11])],
            vec![Op::DestroyView { id: 10 }, children(2, &[12, 11])],
        ),
        (
            "a destroyed id made again in the same batch",
            vec![
                Op::DestroyView { id: 10 },
                Op::DestroyView { id: 11 },
                Op::CreateView {
                    id: 10,
                    node_type: NodeType::View,
                },
                tall(10, 7.0),
                children(2, &[10, 12]),
            ],
            vec![
                Op::DestroyView { id: 11 },
                tall(10, 7.0),
                children(2, &[10, 12]),
            ],
        ),
        (
            "moves from two parents at once",
            vec![children(4, &[11, 13])],
            vec![
                children(2, &[10, 12]),
                children(3, &[14]),
                children(4, &[11, 13]),
            ],
        ),
        (
            "a destroy, a move, a destroy",
            vec![
                Op::DestroyView { id: 13 },
                children(4, &[12]),
                Op::DestroyView { id: 10 },
            ],
            vec![
                Op::DestroyView { id: 10 },
                Op::DestroyView { id: 13 },
                children(4, &[12]),
            ],
        ),
    ];
    for (name, batch, one_by_one) in cases {
        let mut batched = kernel(&base());
        batched.apply(0, 2, &batch).unwrap();
        let mut expected = kernel(&base());
        for op in &one_by_one {
            expected.apply(0, 2, std::slice::from_ref(op)).unwrap();
        }
        for id in ids {
            if let (Some(a), Some(b)) = (batched.node(id), expected.node(id)) {
                assert_eq!(a.children(), b.children(), "{name}: children of {id}");
            }
        }
        let (a, engine_matches) = laid_out(&mut batched, &[1]);
        let (b, _) = laid_out(&mut expected, &[1]);
        assert_eq!(a, b, "{name}");
        assert!(engine_matches, "{name}: engine nodes");
        assert_eq!(batched.live_count(), expected.live_count(), "{name}");
        assert_eq!(
            batched.find_by_test_id("twelve").len(),
            expected.find_by_test_id("twelve").len(),
            "{name}"
        );
    }
    // Inline runs destroyed one op each re-measure their paragraph.
    let mut ops = create([1], NodeType::View);
    ops.extend(create(5..9, NodeType::Text));
    ops.extend([
        prop(6, PropId::Text, "aaaa"),
        prop(7, PropId::Text, "bb"),
        prop(8, PropId::Text, "c"),
        children(5, &[6, 7, 8]),
        children(1, &[5]),
        Op::AttachRoot { id: 1 },
    ]);
    let mut k = kernel(&ops);
    let (before, _) = laid_out(&mut k, &[5]);
    k.apply(
        0,
        2,
        &[Op::DestroyView { id: 6 }, Op::DestroyView { id: 8 }],
    )
    .unwrap();
    let (after, engine_matches) = laid_out(&mut k, &[5]);
    assert_eq!(k.node(5).unwrap().children(), vec![7]);
    assert!(after[0].1.width < before[0].1.width || before[0].1.width == 400.0);
    assert!(engine_matches);
}

/// A chain of `levels` nodes below root 1 (ids 2..): each the only child
/// of the one before, linked top-down or bottom-up.
fn chain(levels: u32, node_type: NodeType, bottom_up: bool) -> Vec<Op> {
    let mut ops = create([1], NodeType::View);
    ops.extend(create(2..levels + 2, node_type));
    let mut links: Vec<Op> = (1..levels + 1).map(|id| children(id, &[id + 1])).collect();
    if bottom_up {
        links.reverse();
    }
    ops.extend(links);
    ops.push(Op::AttachRoot { id: 1 });
    ops
}

fn too_deep(k: &mut Kernel, ops: &[Op]) -> bool {
    let before = k.export(None).unwrap();
    let refused = matches!(
        k.apply(0, 9, ops),
        Err(crate::KernelError::Apply(super::ApplyError::TooDeep { depth, .. }))
            if depth == super::MAX_DEPTH + 1
    );
    refused && k.export(None).unwrap() == before
}

/// Taffy recurses once per level, so a 20,000-deep tree overflowed the
/// stack and aborted the process. Past `MAX_DEPTH` a batch is refused
/// whole, however it builds the tree; at the bound every layout mode and
/// nested inline runs lay out (on a debug build's larger frames, so on a
/// roomy thread here).
#[test]
fn trees_past_the_depth_bound_are_refused_whole() {
    let max = super::MAX_DEPTH;
    for node_type in [NodeType::View, NodeType::Text] {
        for bottom_up in [false, true] {
            let mut k = kernel(&[]);
            assert!(too_deep(&mut k, &chain(max + 1, node_type, bottom_up)));
            assert_eq!(k.live_count(), 0);
            k.apply(0, 1, &chain(max, node_type, bottom_up)).unwrap();
        }
    }
    // Onto an existing tree: one more level under the deepest node.
    let mut k = kernel(&chain(max, NodeType::View, false));
    let deeper = [
        Op::CreateView {
            id: 900,
            node_type: NodeType::View,
        },
        children(max + 1, &[900]),
    ];
    assert!(too_deep(&mut k, &deeper));
    // Moving a subtree deeper: 10 levels (ids 500..=509) under root 1.
    let mut ops = create(500..510, NodeType::View);
    ops.extend((500..509).map(|id| children(id, &[id + 1])));
    ops.push(children(1, &[2, 500]));
    k.apply(0, 2, &ops).unwrap();
    // Under the node at depth max - 9 its last level would be max + 1;
    // one level up it fits exactly.
    let at = |depth: u32| depth + 1;
    assert!(too_deep(
        &mut k,
        &[children(at(max - 9), &[at(max - 8), 500])]
    ));
    k.apply(0, 3, &[children(at(max - 10), &[at(max - 9), 500])])
        .unwrap();
    // Reordering under the deepest parent moves nothing deeper.
    k.apply(0, 4, &[children(at(max - 10), &[500, at(max - 9)])])
        .unwrap();

    for display in ["block", "flex", "grid", "inline runs"] {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let text = display == "inline runs";
                let mut ops = chain(
                    max,
                    if text { NodeType::Text } else { NodeType::View },
                    false,
                );
                ops.push(prop(max + 1, PropId::Text, "leaf"));
                if !text {
                    for id in 1..max + 2 {
                        let mut patch = StyleProps::default();
                        patch
                            .set_dynamic(StyleId::Display, &StyleValue::Text(display.into()))
                            .unwrap();
                        ops.push(Op::SetStyle {
                            id,
                            patch: Box::new(patch),
                        });
                    }
                }
                if !text {
                    ops.push(tall(max + 1, 10.0));
                }
                let mut k = kernel(&ops);
                k.compute_layout(1, Offer::definite(400.0, 800.0)).unwrap();
                let height = k.node(1).unwrap().frame.height;
                assert!(
                    if text { height > 0.0 } else { height == 10.0 },
                    "{display}: {height}"
                );
            })
            .unwrap()
            .join()
            .unwrap();
    }
}

#[test]
fn continuation_rejects_misuse_and_never_publishes_a_failed_commit() {
    use crate::{ApplyError, KernelError};
    let mut k = kernel(&create([1], NodeType::View));
    let (epoch, history) = (k.epoch(), k.receipts().count());
    assert!(matches!(
        k.continue_document_commit(&[]),
        Err(KernelError::DocumentCommit(_))
    ));
    assert!(matches!(
        k.finish_document_commit(),
        Err(KernelError::DocumentCommit(_))
    ));
    let invalid = [tall(1, 20.0), Op::DestroyView { id: 99 }];
    assert!(matches!(
        k.begin_document_commit(0, 2, &invalid, None),
        Err(KernelError::Apply(_))
    ));
    assert_eq!(k.node(1).unwrap().style.height, crate::Dimension::Auto);
    // Rejected initial validation did not reserve a continuation.
    k.begin_document_commit(0, 2, &[tall(1, 30.0)], None)
        .unwrap();
    assert!(matches!(
        k.begin_document_commit(0, 3, &[], None),
        Err(KernelError::DocumentCommit(_))
    ));
    assert!(matches!(
        k.apply(0, 3, &[]),
        Err(KernelError::DocumentCommit(_))
    ));
    assert!(matches!(
        k.apply_document(0, 3, &[], None),
        Err(KernelError::DocumentCommit(_))
    ));
    assert!(matches!(
        k.continue_document_commit(&invalid),
        Err(KernelError::Apply(ApplyError::UnknownView { .. }))
    ));
    assert_eq!(
        k.node(1).unwrap().style.height,
        crate::Dimension::Points(30.0)
    );
    assert_eq!((k.epoch(), k.receipts().count()), (epoch, history));
    assert!(matches!(
        k.finish_document_commit(),
        Err(KernelError::DocumentCommit(_))
    ));
    assert!(matches!(
        k.continue_document_commit(&[]),
        Err(KernelError::DocumentCommit(_))
    ));
    assert!(matches!(
        k.apply(0, 3, &[]),
        Err(KernelError::DocumentCommit(_))
    ));
    assert_eq!((k.epoch(), k.receipts().count()), (epoch, history));
    k.reset();
    k.apply(0, 3, &create([1], NodeType::View)).unwrap();
}

#[test]
fn continuation_preserves_detached_and_unchanged_commit_behavior() {
    let mut detached = Kernel::detached();
    let invalid = [Op::DestroyView { id: 99 }];
    let expected = detached.apply_document(7, 2, &invalid, None).unwrap();
    detached
        .begin_document_commit(7, 2, &invalid, None)
        .unwrap();
    detached.continue_document_commit(&invalid).unwrap();
    assert!(detached.apply(0, 3, &[]).is_err());
    assert_eq!(detached.finish_document_commit().unwrap(), expected);
    assert_eq!(detached.live_count(), 0);
    assert_eq!(detached.receipts().count(), 0);

    let mut k = kernel(&create([1], NodeType::View));
    let (epoch, history) = (k.epoch(), k.receipts().count());
    k.begin_document_commit(7, 2, &[], None).unwrap();
    k.continue_document_commit(&[]).unwrap();
    let receipt = k.finish_document_commit().unwrap();
    assert_eq!(
        receipt,
        crate::CommitReceipt {
            batch: 2,
            root_id: 7,
            epoch,
            ..Default::default()
        }
    );
    assert_eq!((k.epoch(), k.receipts().count()), (epoch, history + 1));
}

#[test]
fn continuation_filters_and_deduplicates_final_live_display_keys() {
    let display = |id, value: &str| {
        let mut patch = StyleProps::default();
        patch
            .set_dynamic(StyleId::Display, &StyleValue::Text(value.into()))
            .unwrap();
        Op::SetStyle {
            id,
            patch: Box::new(patch),
        }
    };
    let mut k = kernel(&create([1, 2], NodeType::View));
    let old = k.node(2).unwrap().key;
    k.begin_document_commit(0, 2, &[display(1, "none"), display(2, "none")], None)
        .unwrap();
    k.continue_document_commit(&[display(1, "flex"), Op::DestroyView { id: 2 }])
        .unwrap();
    k.continue_document_commit(&create([2], NodeType::View))
        .unwrap();
    k.continue_document_commit(&[display(2, "none")]).unwrap();
    let fresh = k.node(2).unwrap().key;
    assert_ne!(old, fresh);
    let receipt = k.finish_document_commit().unwrap();
    assert_eq!(receipt.display_changed, vec![k.node(1).unwrap().key, fresh]);
    assert_eq!(receipt.created, vec![fresh]);
    assert_eq!(receipt.destroyed, vec![old]);
    assert_eq!(receipt.touched, vec![k.node(1).unwrap().key]);
}

#[test]
fn continuation_resynchronizes_text_created_in_an_earlier_phase() {
    for on_demand in [false, true] {
        for promote in [true, false] {
            let mut k = if on_demand {
                Kernel::with_monospace_on_demand()
            } else {
                Kernel::with_monospace()
            };
            let mut initial = create([1], NodeType::View);
            initial.extend(create([2], NodeType::Text));
            initial.extend([children(1, &[2]), Op::AttachRoot { id: 1 }]);
            k.apply(0, 1, &initial).unwrap();
            let mut height = StyleProps::default();
            height
                .set_dynamic(StyleId::Height, &StyleValue::Text("2em".into()))
                .unwrap();
            let mut first = create([3], NodeType::Text);
            first.extend([
                Op::SetStyle {
                    id: 3,
                    patch: Box::new(height),
                },
                prop(3, PropId::Text, "alpha"),
            ]);
            first.push(if promote {
                children(2, &[3])
            } else {
                children(1, &[2, 3])
            });
            k.begin_document_commit(0, 2, &first, None).unwrap();
            // Move directly: the source parent's children are pruned by the op.
            // Lifecycle creation identity persists, but text ownership must sync
            // again when a later phase promotes or demotes this same allocation.
            let mut font = StyleProps::default();
            font.set_dynamic(StyleId::FontSize, &StyleValue::Number(20.0))
                .unwrap();
            k.continue_document_commit(&[
                Op::SetStyle {
                    id: 1,
                    patch: Box::new(font),
                },
                if promote {
                    children(1, &[2, 3])
                } else {
                    children(2, &[3])
                },
            ])
            .unwrap();
            let receipt = k.finish_document_commit().unwrap();
            let key = k.node(3).unwrap().key;
            assert_eq!(receipt.created, vec![key]);
            assert_eq!(k.receipts().last(), Some(receipt));
            k.compute_layout(1, Offer::definite(400.0, 800.0)).unwrap();
            let slot = k.arena().slot_of(3).unwrap();
            assert_eq!(
                k.arena().taffy(slot).is_some(),
                promote,
                "on_demand={on_demand}, promote={promote}: final text ownership"
            );
            let mut rebuilt = k.rehydrate(Box::new(MonospaceMeasurer::default()));
            rebuilt
                .compute_layout(1, Offer::definite(400.0, 800.0))
                .unwrap();
            assert_eq!(k.node(3).unwrap().frame, rebuilt.node(3).unwrap().frame);
            assert_eq!(
                k.node(3).unwrap().style.height,
                crate::Dimension::Points(40.0)
            );
            if promote {
                assert_eq!(k.node(3).unwrap().frame.height, 40.0);
            }
        }
    }
}

/// @ref LLP 1121 D8 — a node's looks hold only the rows `schema.json` admits
/// for each state (set or cleared), each state once; relative lengths in a look
/// resolve with the node's font size, and looks go with the node.
#[test]
fn looks_take_the_look_rows_only_and_go_with_the_node() {
    use crate::{LOOK_FOCUS_VISIBLE, LOOK_HOVER};
    let mut k = kernel(&create([1], NodeType::View));
    let mut fill = StyleProps::default();
    fill.set_dynamic(
        StyleId::BackgroundColor,
        &StyleValue::Text("#ff0000".into()),
    )
    .unwrap();
    fill.set_dynamic(
        StyleId::TextDecorationLine,
        &StyleValue::Text("underline".into()),
    )
    .unwrap();
    fill.set_dynamic(
        StyleId::TextDecorationStyle,
        &StyleValue::Text("wavy".into()),
    )
    .unwrap();
    fill.set_dynamic(
        StyleId::TextDecorationColor,
        &StyleValue::Text("#0066cc".into()),
    )
    .unwrap();
    fill.set_dynamic(
        StyleId::TextDecorationThickness,
        &StyleValue::Text("2px".into()),
    )
    .unwrap();
    let mut width = StyleProps::default();
    width.written.set(StyleId::Width);
    let mut outline = StyleProps::default();
    outline
        .set_dynamic(StyleId::OutlineStyle, &StyleValue::Text("solid".into()))
        .unwrap();
    outline
        .set_dynamic(StyleId::OutlineWidth, &StyleValue::Text("2px".into()))
        .unwrap();
    outline
        .set_dynamic(StyleId::OutlineColor, &StyleValue::Text("#0066cc".into()))
        .unwrap();
    outline
        .set_dynamic(StyleId::OutlineOffset, &StyleValue::Text("0.5em".into()))
        .unwrap();
    let mut font = StyleProps::default();
    font.set_dynamic(StyleId::FontSize, &StyleValue::Number(24.0))
        .unwrap();
    k.apply(
        1,
        2,
        &[Op::SetStyle {
            id: 1,
            patch: Box::new(font),
        }],
    )
    .unwrap();
    for (looks, ok) in [
        (vec![(LOOK_HOVER, width)], false),
        // Outline rows belong to `:focus-visible` alone, never `:hover`.
        (vec![(LOOK_HOVER, outline.clone())], false),
        (
            vec![
                (LOOK_FOCUS_VISIBLE, fill.clone()),
                (LOOK_HOVER, fill.clone()),
            ],
            false,
        ),
        (
            vec![(LOOK_HOVER, fill.clone()), (LOOK_FOCUS_VISIBLE, outline)],
            true,
        ),
    ] {
        let applied = k.apply(2, 3, &[Op::SetLooks { id: 1, looks }]).is_ok();
        assert_eq!(applied, ok);
    }
    let looks = k.node(1).unwrap().looks();
    assert_eq!(looks.len(), 2);
    assert_eq!(looks[1].1.outline_style, crate::OutlineStyle::Solid);
    assert_eq!(looks[1].1.rare.outline_width, 2.0);
    assert_eq!(looks[1].1.rare.outline_offset, 12.0);

    // Base `Op::SetStyle` refuses `outline-style: solid` while admitting `none`.
    let mut base_solid = StyleProps::default();
    base_solid
        .set_dynamic(StyleId::OutlineStyle, &StyleValue::Text("solid".into()))
        .unwrap();
    assert!(matches!(
        k.apply(
            3,
            4,
            &[Op::SetStyle {
                id: 1,
                patch: Box::new(base_solid),
            }],
        ),
        Err(crate::KernelError::Apply(
            crate::ApplyError::KeywordNotAdmitted {
                style: StyleId::OutlineStyle,
                ..
            },
        ))
    ));
    let mut base_none = StyleProps::default();
    base_none
        .set_dynamic(StyleId::OutlineStyle, &StyleValue::Text("none".into()))
        .unwrap();
    k.apply(
        3,
        4,
        &[Op::SetStyle {
            id: 1,
            patch: Box::new(base_none),
        }],
    )
    .unwrap();
    assert_eq!(
        k.node(1).unwrap().style.outline_style,
        crate::OutlineStyle::None
    );

    k.apply(4, 5, &[Op::DestroyView { id: 1 }]).unwrap();
    assert!(k.node(1).is_none());
}

#[test]
fn has_hairlines_sees_look_only_hairline_rows() {
    use crate::{LOOK_FOCUS_VISIBLE, LOOK_HOVER};
    let mut k = kernel(&[
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::AttachRoot { id: 1 },
    ]);
    let mut hover = StyleProps::default();
    hover
        .set_dynamic(
            StyleId::TextDecorationLine,
            &StyleValue::Text("underline".into()),
        )
        .unwrap();
    hover
        .set_dynamic(
            StyleId::TextDecorationThickness,
            &StyleValue::Text("-exact-hairline".into()),
        )
        .unwrap();
    let mut focus = StyleProps::default();
    focus
        .set_dynamic(StyleId::OutlineStyle, &StyleValue::Text("solid".into()))
        .unwrap();
    focus
        .set_dynamic(
            StyleId::OutlineWidth,
            &StyleValue::Text("-exact-hairline".into()),
        )
        .unwrap();
    k.apply(
        1,
        2,
        &[Op::SetLooks {
            id: 1,
            looks: vec![(LOOK_HOVER, hover), (LOOK_FOCUS_VISIBLE, focus)],
        }],
    )
    .unwrap();
    assert!(k.has_hairlines());
    assert!(k.has_display_lengths());
    assert_eq!(k.set_display_scale(2.0), Ok(true));
    k.apply(2, 3, &[]).unwrap();
    let looks = k.node(1).unwrap().looks();
    assert_eq!(
        looks[0].1.rare.text_decoration_thickness,
        crate::style::TextDecorationThickness::Length(0.5)
    );
    assert_eq!(looks[1].1.rare.outline_width, 0.5);
}
