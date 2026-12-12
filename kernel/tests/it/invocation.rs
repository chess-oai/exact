//! What a button invokes (`exact_kernel::Invocation`), by the table the
//! Apple hosts' `InvocationTests.swift` reads too: `fixtures/invocation.tsv`.

use exact_kernel::invocation::Action;
use exact_kernel::{Invocation, Kernel, NodeType, Op, PopoverKind, PropId, PropValue};

const TABLE: &str = include_str!("fixtures/invocation.tsv");

fn props(field: &str) -> Vec<(PropId, String)> {
    field
        .split(';')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').expect("name=value");
            let prop = match name {
                "id" => PropId::Id,
                "popover" => PropId::Popover,
                "semanticTag" => PropId::SemanticTag,
                "commandfor" => PropId::Commandfor,
                "command" => PropId::Command,
                "popovertarget" => PropId::Popovertarget,
                "popovertargetaction" => PropId::Popovertargetaction,
                other => panic!("no prop {other} in the table's vocabulary"),
            };
            (prop, value.to_string())
        })
        .collect()
}

fn create(id: u32, node_type: NodeType, set: &[(PropId, String)], ops: &mut Vec<Op>) {
    ops.push(Op::CreateView { id, node_type });
    for (prop, value) in set {
        ops.push(Op::SetProp {
            id,
            prop: *prop,
            value: PropValue::Str(value.as_str().into()),
        });
    }
}

#[test]
fn a_button_invokes_what_the_shared_table_says() {
    let rows: Vec<Vec<&str>> = TABLE
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .map(|line| line.split('\t').collect())
        .collect();
    let mut kernel = Kernel::with_monospace();
    let (mut ops, mut children) = (Vec::new(), Vec::new());
    for row in rows
        .iter()
        .filter(|row| row[0] == "element" || row[0] == "paragraph")
    {
        let id = row[1].parse().unwrap();
        if row[0] == "paragraph" {
            create(id, NodeType::Text, &[], &mut ops);
            let runs: Vec<u32> = rows
                .iter()
                .filter(|run| run[0] == "run" && run[2] == row[1])
                .map(|run| run[1].parse().unwrap())
                .collect();
            for run in rows
                .iter()
                .filter(|run| run[0] == "run" && run[2] == row[1])
            {
                let mut set = props(run[3]);
                set.push((PropId::Text, "run".to_string()));
                create(run[1].parse().unwrap(), NodeType::Text, &set, &mut ops);
            }
            ops.push(Op::SetChildren { id, children: runs });
        } else {
            create(id, NodeType::View, &props(row[2]), &mut ops);
        }
        children.push(id);
    }
    let cases: Vec<&Vec<&str>> = rows.iter().filter(|row| row[0] == "case").collect();
    ops.push(Op::CreateView {
        id: 1,
        node_type: NodeType::View,
    });
    ops.push(Op::SetChildren {
        id: 1,
        children: children.clone(),
    });
    ops.push(Op::AttachRoot { id: 1 });
    kernel.apply(0, 1, &ops).unwrap();
    for row in rows.iter().filter(|row| row[0] == "rename") {
        let set = Op::SetProp {
            id: row[1].parse().unwrap(),
            prop: PropId::Id,
            value: PropValue::Str(row[2].into()),
        };
        kernel.apply(0, 1, &[set]).unwrap();
    }
    let mut ops = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let id = 100 + index as u32;
        let (node_type, mut set) = match case[1] {
            "button" => (NodeType::Pressable, Vec::new()),
            "nativeButton" => (
                NodeType::Control,
                vec![(PropId::Type, "button".to_string())],
            ),
            "view" => (NodeType::View, Vec::new()),
            other => panic!("no source kind {other}"),
        };
        set.extend(props(case[2]));
        create(id, node_type, &set, &mut ops);
        children.push(id);
    }
    ops.push(Op::SetChildren { id: 1, children });
    kernel.apply(0, 1, &ops).unwrap();

    for (index, case) in cases.iter().enumerate() {
        let why = case[5];
        let source = kernel.node(100 + index as u32).unwrap();
        let got = Invocation::of(&kernel, &source);
        let expect = (case[3] != "-").then(|| {
            let (target, action) = case[3].split_once(' ').unwrap();
            let action = match action {
                "show" => Action::Show,
                "hide" => Action::Hide,
                "toggle" => Action::Toggle,
                "showModal" => Action::ShowModal,
                "close" => Action::Close,
                other => panic!("no action {other}"),
            };
            (target.parse::<u32>().unwrap(), action)
        });
        let got_pair = got.map(|i| (kernel.node_by_key(i.target).unwrap().id, i.action));
        assert_eq!(got_pair, expect, "{why}");
        assert_eq!(
            got.is_some_and(|i| i.opens_popover()),
            case[4] == "menu",
            "{why}: a menu"
        );
    }

    // `source` admits inline runs while `element` still refuses them; both take
    // the first carrier in tree order (`fixtures/invocation.tsv`: run 21 comes
    // before element 23 for `id=ra`, element 19 comes before run 25 for `id=rv`,
    // and run 22 alone has `id=ronly`).
    let resolved =
        |key: Option<exact_kernel::NodeKey>| key.and_then(|k| kernel.node_by_key(k)).map(|n| n.id);
    assert_eq!(exact_kernel::invocation::element(&kernel, "ronly"), None);
    assert_eq!(
        resolved(exact_kernel::invocation::source(&kernel, "ronly")),
        Some(22)
    );
    assert_eq!(exact_kernel::invocation::element(&kernel, "ra"), None);
    assert_eq!(
        resolved(exact_kernel::invocation::source(&kernel, "ra")),
        Some(21)
    );
    assert_eq!(
        resolved(exact_kernel::invocation::element(&kernel, "rv")),
        Some(19)
    );
    assert_eq!(
        resolved(exact_kernel::invocation::source(&kernel, "rv")),
        Some(19)
    );
}

#[test]
fn popover_kind_matches_html_ascii_case_insensitively_and_defaults_invalid_to_manual() {
    let mut kernel = Kernel::with_monospace();
    let cases: &[(Option<&str>, Option<PopoverKind>)] = &[
        (None, None),
        (Some(""), Some(PopoverKind::Auto)),
        (Some("auto"), Some(PopoverKind::Auto)),
        (Some("AUTO"), Some(PopoverKind::Auto)),
        (Some("Auto"), Some(PopoverKind::Auto)),
        (Some("hint"), Some(PopoverKind::Hint)),
        (Some("HINT"), Some(PopoverKind::Hint)),
        (Some("Hint"), Some(PopoverKind::Hint)),
        (Some("manual"), Some(PopoverKind::Manual)),
        (Some("MANUAL"), Some(PopoverKind::Manual)),
        (Some("bogus"), Some(PopoverKind::Manual)),
        (Some(" auto"), Some(PopoverKind::Manual)),
        (Some("hint "), Some(PopoverKind::Manual)),
    ];
    let mut ops = vec![Op::CreateView {
        id: 1,
        node_type: NodeType::View,
    }];
    let mut children = Vec::with_capacity(cases.len());
    for (i, (raw, _)) in cases.iter().enumerate() {
        let id = 2 + i as u32;
        children.push(id);
        ops.push(Op::CreateView {
            id,
            node_type: NodeType::View,
        });
        if let Some(word) = raw {
            ops.push(Op::SetProp {
                id,
                prop: PropId::Popover,
                value: PropValue::Str((*word).into()),
            });
        }
    }
    ops.push(Op::SetChildren { id: 1, children });
    ops.push(Op::AttachRoot { id: 1 });
    kernel.apply(0, 1, &ops).unwrap();
    for (i, (raw, expected)) in cases.iter().enumerate() {
        let node = kernel.node(2 + i as u32).unwrap();
        assert_eq!(PopoverKind::of(&node), *expected, "raw={raw:?}");
    }
}

/// Several views carrying one `id` name the first in tree order, as
/// `document.getElementById` takes it, whatever their node ids: a view deep
/// in an earlier subtree before a shallow one after it, and any view in the
/// tree before one under no root. An action's command journals the
/// duplicate, counting the views in the tree.
#[test]
fn a_shared_id_names_the_first_in_tree_order() {
    let mut kernel = Kernel::with_monospace();
    let edit = |id| Op::SetProp {
        id,
        prop: PropId::Id,
        value: PropValue::Str("edit".into()),
    };
    let mut ops: Vec<Op> = [1, 2, 3, 4, 5, 9]
        .map(|id| Op::CreateView {
            id,
            node_type: NodeType::View,
        })
        .into();
    ops.extend([edit(4), edit(5), edit(9)]);
    ops.extend([
        Op::SetChildren {
            id: 1,
            children: vec![2, 5],
        },
        Op::SetChildren {
            id: 2,
            children: vec![3],
        },
        Op::SetChildren {
            id: 3,
            children: vec![9],
        },
        Op::AttachRoot { id: 1 },
    ]);
    kernel.apply(0, 1, &ops).unwrap();
    let named = |kernel: &Kernel| {
        let key = exact_kernel::invocation::element(kernel, "edit").unwrap();
        kernel.node_by_key(key).unwrap().id
    };
    assert_eq!(named(&kernel), 9, "9 is under 2, before 5");
    assert_eq!(kernel.first_in_tree_order([5, 9]), Some(9));
    assert_eq!(
        kernel.first_in_tree_order([4, 5]),
        Some(5),
        "4 is under no root"
    );
    assert_eq!(
        kernel.first_in_tree_order([99, 4]),
        Some(4),
        "99 is no view"
    );
    assert_eq!(kernel.first_in_tree_order([]), None);
    assert_eq!(
        exact_kernel::invocation::duplicate_note(&kernel, "showModal", "edit").as_deref(),
        Some("showModal \"edit\": 2 elements have that id; it names the first in tree order")
    );

    let moved = Op::SetChildren {
        id: 1,
        children: vec![5, 2],
    };
    kernel.apply(0, 2, &[moved]).unwrap();
    assert_eq!(named(&kernel), 5, "moved before 2");
    let cleared = Op::ClearProp {
        id: 5,
        prop: PropId::Id,
    };
    kernel.apply(0, 3, &[cleared]).unwrap();
    assert_eq!(named(&kernel), 9);
    assert_eq!(
        exact_kernel::invocation::duplicate_note(&kernel, "close", "edit"),
        None,
        "one in the tree"
    );
}
