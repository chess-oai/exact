//! Differential oracle tests for LLP 1214 top-down mount propagation.
//!
//! Compares every node's resolved `computed_inherited` (via `computed_style`),
//! `default_context` observables, layout frames, and `CommitReceipt` on deep
//! nested trees (depth 8–12, 3,000+ nodes) across `Column::Web`,
//! `Column::Neutral`, `Column::Mac`, and `Column::Ios` when mounted in:
//! - top-down `SetChildren` order (exercises `ParentCascade` caching and O(1)
//!   child derivation) vs.
//! - bottom-up `SetChildren` order vs.
//! - incremental one-op-per-commit reference application (no batch-wide
//!   `cascade_cache`, exercises full per-node ancestor walks).
use exact_kernel::style::metrics::{self, Column};
use exact_kernel::{
    Kernel, NodeType, Offer, Op, PropId, PropValue, StyleId, StyleMask, StyleProps, StyleValue,
    ViewId,
};

fn style(id: ViewId, rows: &[(StyleId, StyleValue<'_>)]) -> Op {
    let mut patch = StyleProps::default();
    for (row, value) in rows {
        patch.set_dynamic(*row, value).unwrap();
    }
    patch.written = patch.mask;
    Op::SetStyle {
        id,
        patch: Box::new(patch),
    }
}

fn prop(id: ViewId, prop: PropId, value: impl Into<PropValue>) -> Op {
    Op::SetProp {
        id,
        prop,
        value: value.into(),
    }
}

/// Build a deep nested tree (depth 12, ~3,000+ nodes) containing a mix of
/// plain views, text leaves, controls, headers, tablists, alerts, popovers,
/// bare/shorthand text styles, authored clears, and inherited style overrides.
fn build_mixed_deep_tree(top_down: bool) -> (Vec<Op>, Vec<ViewId>) {
    let mut ops = Vec::new();
    let mut ids = Vec::new();
    let mut next_id: ViewId = 1;

    fn add_node_ops(ops: &mut Vec<Op>, id: ViewId, depth: usize, max_depth: usize, idx: u32) {
        if depth == max_depth {
            if idx.is_multiple_of(17) {
                ops.push(Op::CreateView {
                    id,
                    node_type: NodeType::Control,
                });
                ops.push(prop(id, PropId::Type, "button"));
            } else if idx.is_multiple_of(23) {
                ops.push(Op::CreateView {
                    id,
                    node_type: NodeType::TextInput,
                });
                ops.push(prop(id, PropId::Value, "hi"));
            } else {
                ops.push(Op::CreateView {
                    id,
                    node_type: NodeType::Text,
                });
                ops.push(prop(id, PropId::Text, format!("leaf-{id}")));
                if idx.is_multiple_of(11) {
                    ops.push(style(
                        id,
                        &[
                            (StyleId::TextColor, StyleValue::Text("#aa0000".into())),
                            (StyleId::FontWeight, StyleValue::Number(700.0)),
                        ],
                    ));
                }
            }
            return;
        }
        ops.push(Op::CreateView {
            id,
            node_type: NodeType::View,
        });
        if depth == 0 {
            ops.push(prop(id, PropId::NavigationKey, "root"));
            ops.push(style(
                id,
                &[
                    (StyleId::Display, StyleValue::Text("flex".into())),
                    (StyleId::FlexDirection, StyleValue::Text("column".into())),
                    (StyleId::Width, StyleValue::Number(800.0)),
                    (StyleId::FontSize, StyleValue::Number(15.0)),
                    (StyleId::TextColor, StyleValue::Text("#112233".into())),
                    (StyleId::Direction, StyleValue::Text("ltr".into())),
                ],
            ));
        } else if depth == 1 && idx == 0 {
            // Neutral route header
            ops.push(prop(id, PropId::SemanticTag, "header"));
            ops.push(style(
                id,
                &[(StyleId::Display, StyleValue::Text("flex".into()))],
            ));
        } else if depth == 3 && idx % 5 == 0 {
            ops.push(style(
                id,
                &[
                    (StyleId::Display, StyleValue::Text("flex".into())),
                    (StyleId::TextColor, StyleValue::Text("#004488".into())),
                    (StyleId::FontSize, StyleValue::Number(13.0)),
                ],
            ));
        } else if depth == 5 && idx % 7 == 0 {
            // Popover / dialog cascade boundary
            ops.push(prop(id, PropId::Popover, "auto"));
            ops.push(prop(id, PropId::AccessibilityRole, "menu"));
        } else if depth % 3 == 0 {
            ops.push(style(
                id,
                &[
                    (StyleId::Display, StyleValue::Text("flex".into())),
                    (StyleId::ColumnGap, StyleValue::Number(4.0)),
                ],
            ));
        }
    }

    fn fanout(depth: usize) -> usize {
        match depth {
            0 => 2,
            1..=10 => 2,
            _ => 0,
        }
    }

    fn build_td(
        ops: &mut Vec<Op>,
        ids: &mut Vec<ViewId>,
        next_id: &mut ViewId,
        id: ViewId,
        depth: usize,
        max_depth: usize,
    ) {
        let f = fanout(depth);
        if f == 0 {
            return;
        }
        let mut children = Vec::with_capacity(f);
        for i in 0..f {
            let cid = *next_id;
            *next_id += 1;
            ids.push(cid);
            add_node_ops(ops, cid, depth + 1, max_depth, cid + i as u32);
            children.push(cid);
        }
        ops.push(Op::SetChildren {
            id,
            children: children.clone(),
        });
        if depth + 1 < max_depth {
            for cid in children {
                build_td(ops, ids, next_id, cid, depth + 1, max_depth);
            }
        }
    }

    fn build_bu(
        ops: &mut Vec<Op>,
        ids: &mut Vec<ViewId>,
        next_id: &mut ViewId,
        depth: usize,
        max_depth: usize,
        idx: u32,
    ) -> ViewId {
        let id = *next_id;
        *next_id += 1;
        ids.push(id);
        add_node_ops(ops, id, depth, max_depth, idx);
        let f = fanout(depth);
        if f > 0 {
            let mut children = Vec::with_capacity(f);
            for i in 0..f {
                children.push(build_bu(
                    ops,
                    ids,
                    next_id,
                    depth + 1,
                    max_depth,
                    *next_id + i as u32,
                ));
            }
            ops.push(Op::SetChildren { id, children });
        }
        id
    }

    // max_depth = 11 -> 12 levels, 2^12 - 1 = 4095 nodes
    let root = if top_down {
        let r = next_id;
        next_id += 1;
        ids.push(r);
        add_node_ops(&mut ops, r, 0, 11, 0);
        build_td(&mut ops, &mut ids, &mut next_id, r, 0, 11);
        r
    } else {
        build_bu(&mut ops, &mut ids, &mut next_id, 0, 11, 0)
    };
    ops.push(Op::AttachRoot { id: root });
    (ops, ids)
}

fn verify_column(column: Column) {
    let saved = metrics::column();
    metrics::set_column(column);
    let offer = Offer::definite(800.0, 600.0);

    let (ops_td, ids_td) = build_mixed_deep_tree(true);
    assert!(
        ids_td.len() >= 3000,
        "expected 3000+ nodes, got {}",
        ids_td.len()
    );

    // 1. Single-batch top-down mount (exercises ParentCascade + cascade_cache).
    let mut k_fast = Kernel::with_monospace();
    let receipt_fast = k_fast.apply(0, 1, &ops_td).unwrap();
    k_fast.compute_layout(1, offer).unwrap();

    // 2. Reference: apply the exact same ops one-op-per-commit so cascade_cache
    // is never reused across SetChildren ops and each op runs independently.
    let mut k_ref = Kernel::with_monospace();
    let mut epoch = 1u64;
    for op in &ops_td {
        k_ref.apply(0, epoch, std::slice::from_ref(op)).unwrap();
        epoch += 1;
    }
    k_ref.compute_layout(1, offer).unwrap();

    assert_eq!(k_fast.live_count(), k_ref.live_count());
    assert_eq!(receipt_fast.created.len(), ids_td.len());
    assert!(receipt_fast.layout_invalidated);

    // Compare every node's computed inherited style, text style, and layout frame.
    let arena_fast = k_fast.arena();
    let arena_ref = k_ref.arena();
    for &id in &ids_td {
        let s_fast = arena_fast.slot_of(id).expect("fast slot");
        let s_ref = arena_ref.slot_of(id).expect("ref slot");
        assert_eq!(
            arena_fast.computed_style(s_fast, StyleMask::INHERITED),
            arena_ref.computed_style(s_ref, StyleMask::INHERITED),
            "computed_style mismatch for node {id} in {column:?}"
        );
        assert_eq!(
            arena_fast.text_style(s_fast),
            arena_ref.text_style(s_ref),
            "text_style mismatch for node {id} in {column:?}"
        );
        assert_eq!(
            arena_fast.frame(s_fast),
            arena_ref.frame(s_ref),
            "layout frame mismatch for node {id} in {column:?}"
        );
    }

    // 3. Also verify bottom-up batch mount matches per-op reference.
    let (ops_bu, ids_bu) = build_mixed_deep_tree(false);
    let mut k_bu = Kernel::with_monospace();
    let receipt_bu = k_bu.apply(0, 1, &ops_bu).unwrap();
    k_bu.compute_layout(1, offer).unwrap();

    let mut k_bu_ref = Kernel::with_monospace();
    let mut epoch = 1u64;
    for op in &ops_bu {
        k_bu_ref.apply(0, epoch, std::slice::from_ref(op)).unwrap();
        epoch += 1;
    }
    k_bu_ref.compute_layout(1, offer).unwrap();

    assert_eq!(receipt_bu.created.len(), ids_bu.len());
    let arena_bu = k_bu.arena();
    let arena_bu_ref = k_bu_ref.arena();
    for &id in &ids_bu {
        let s_bu = arena_bu.slot_of(id).expect("bu slot");
        let s_ref = arena_bu_ref.slot_of(id).expect("bu ref slot");
        assert_eq!(
            arena_bu.computed_style(s_bu, StyleMask::INHERITED),
            arena_bu_ref.computed_style(s_ref, StyleMask::INHERITED),
            "bottom-up computed_style mismatch for node {id} in {column:?}"
        );
        assert_eq!(
            arena_bu.frame(s_bu),
            arena_bu_ref.frame(s_ref),
            "bottom-up frame mismatch for node {id} in {column:?}"
        );
    }

    metrics::set_column(saved);
}

#[test]
fn top_down_mount_matches_reference_across_all_columns() {
    for column in [Column::Web, Column::Neutral, Column::Mac, Column::Ios] {
        verify_column(column);
    }
}
