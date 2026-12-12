use exact_kernel::*;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Cases {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    tree: Element,
    focus: Option<String>,
    key: Option<String>,
    axis: Option<String>,
    expected: Option<Expected>,
    stop: Option<String>,
    remove: Option<Vec<String>>,
    recovered: Option<String>,
}

#[derive(Deserialize)]
struct Expected {
    target: Option<String>,
    press: bool,
}

#[derive(Deserialize)]
struct Element {
    id: String,
    tag: Option<String>,
    contract: Option<String>,
    role: Option<String>,
    direction: Option<String>,
    visibility: Option<String>,
    #[serde(default)]
    attrs: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    children: Vec<Element>,
}

fn tree(element: &Element) -> (Kernel, BTreeMap<String, ViewId>) {
    fn add(e: &Element, ops: &mut Vec<Op>, ids: &mut BTreeMap<String, ViewId>) -> ViewId {
        let id = ids.len() as u32 + 1;
        assert!(ids.insert(e.id.clone(), id).is_none());
        let tag = e.tag.as_deref().unwrap_or("div");
        // A node a Contract element names is built as contract/lower builds
        // it (tags.rs, controls.rs `native_tag`); any other from its tag. A
        // raw HTML `<a>` without `href` is non-interactive, whereas a
        // Pressable without a link destination renders as `<button>`.
        let (node_type, semantic, fixed): (_, _, &[(PropId, &str)]) = match e.contract.as_deref() {
            None if tag == "button" || (tag == "a" && e.attrs.contains_key("href")) => {
                (NodeType::Pressable, Some(tag), &[])
            }
            None => (NodeType::View, Some(tag), &[]),
            Some("button") => (
                NodeType::Control,
                None,
                &[
                    (PropId::AccessibilityRole, "button"),
                    (PropId::Type, "button"),
                ],
            ),
            Some("button appearance=none") => (
                NodeType::Pressable,
                None,
                &[(PropId::AccessibilityRole, "button")],
            ),
            Some("link") => (
                NodeType::Pressable,
                None,
                &[(PropId::AccessibilityRole, "link")],
            ),
            Some("row") => (NodeType::View, None, &[]),
            Some("select") => (
                NodeType::Control,
                None,
                &[
                    (PropId::Type, "select"),
                    (PropId::AccessibilityRole, "combobox"),
                ],
            ),
            // A `text` in a `text` is an inline run of its paragraph.
            Some("text") => (NodeType::Text, None, &[]),
            Some(other) => panic!("unknown Contract element {other}"),
        };
        ops.push(Op::CreateView { id, node_type });
        let mut prop = |prop, value| ops.push(Op::SetProp { id, prop, value });
        if let Some(semantic) = semantic {
            prop(PropId::SemanticTag, PropValue::Str(semantic.into()));
        }
        for (p, value) in fixed {
            prop(*p, PropValue::Str((*value).into()));
        }
        if let Some(role) = &e.role {
            prop(
                PropId::AccessibilityRole,
                PropValue::Str(role.as_str().into()),
            );
        }
        for (name, value) in &e.attrs {
            let p = match name.as_str() {
                "disabled" => PropId::Disabled,
                "aria-disabled" => PropId::AccessibilityDisabled,
                "aria-checked" => PropId::AccessibilityChecked,
                "aria-selected" => PropId::AccessibilitySelected,
                "aria-orientation" => PropId::AccessibilityOrientation,
                "tabindex" => PropId::TabIndex,
                "inert" => PropId::Inert,
                "href" => PropId::Href,
                "aria-label" => PropId::AccessibilityLabel,
                "hidden" => continue,
                _ => panic!("unknown case attribute {name}"),
            };
            let value = match value {
                serde_json::Value::Bool(v) if p.kind() == exact_kernel::PropKind::Str => {
                    PropValue::Str(if *v { "true" } else { "false" }.into())
                }
                serde_json::Value::Bool(v) => PropValue::Bool(*v),
                serde_json::Value::Number(v) => PropValue::Int(v.as_i64().unwrap()),
                serde_json::Value::String(v) => PropValue::Str(v.as_str().into()),
                _ => panic!("not a literal attribute: {value}"),
            };
            prop(p, value);
        }
        let mut style = StyleProps::default();
        if let Some(direction) = &e.direction {
            style
                .set_dynamic(
                    StyleId::Direction,
                    &StyleValue::Text(direction.as_str().into()),
                )
                .unwrap();
        }
        if let Some(visibility) = &e.visibility {
            style
                .set_dynamic(
                    StyleId::Visibility,
                    &StyleValue::Text(visibility.as_str().into()),
                )
                .unwrap();
        }
        if e.attrs.get("hidden").and_then(|v| v.as_bool()) == Some(true) {
            style
                .set_dynamic(StyleId::Display, &StyleValue::Text("none".into()))
                .unwrap();
        }
        ops.push(Op::SetStyle {
            id,
            patch: Box::new(style),
        });
        let children = e.children.iter().map(|e| add(e, ops, ids)).collect();
        ops.push(Op::SetChildren { id, children });
        id
    }
    let mut ops = Vec::new();
    let mut ids = BTreeMap::new();
    let root = add(element, &mut ops, &mut ids);
    ops.push(Op::AttachRoot { id: root });
    let mut kernel = Kernel::new(Box::new(MonospaceMeasurer::default()));
    kernel.apply(0, 1, &ops).unwrap();
    (kernel, ids)
}

fn cases() -> Vec<Case> {
    serde_json::from_str::<Cases>(include_str!("../../tables/role-key-cases.json"))
        .unwrap()
        .cases
}

#[test]
fn shared_role_key_cases() {
    let cases = cases();
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(16);
    let failures = std::thread::scope(|scope| {
        let handles: Vec<_> = cases
            .chunks(cases.len().div_ceil(threads))
            .map(|chunk| {
                scope.spawn(move || {
                    let mut failures = Vec::new();
                    for case in chunk {
                        let (mut kernel, ids) = tree(&case.tree);
                        let focused = case.focus.as_ref().map(|id| ids[id]);
                        let mismatch = if let Some(key) = &case.key {
                            let axis = case.axis.as_ref().map(|a| match a.as_str() {
                                "vertical" => RoleAxis::Vertical,
                                _ => panic!("unknown orientation override {a}"),
                            });
                            let answer = kernel.role_step(focused.unwrap(), key, axis, |_| true);
                            let want = case.expected.as_ref().unwrap();
                            let expected = want.target.as_ref().map(|id| (ids[id], want.press));
                            (answer != expected).then(|| {
                                format!("{}: got {answer:?}, expected {expected:?}", case.name)
                            })
                        } else if let Some(remove) = &case.remove {
                            let recovery = kernel.role_recovery_order(focused.unwrap());
                            let ops: Vec<Op> = remove
                                .iter()
                                .map(|id| Op::DestroyView { id: ids[id] })
                                .collect();
                            kernel.apply(1, 2, &ops).unwrap();
                            let answer = recovery
                                .as_ref()
                                .and_then(|r| kernel.role_recover(r, |_| true));
                            let expected = case.recovered.as_ref().map(|id| ids[id]);
                            (answer != expected).then(|| {
                                format!("{}: got {answer:?}, expected {expected:?}", case.name)
                            })
                        } else {
                            let stops: Vec<_> = ids
                                .values()
                                .copied()
                                .filter(|id| {
                                    kernel.role_tab_stop(*id, focused, |_| true) == Some(true)
                                })
                                .collect();
                            let expected: Vec<_> = case.stop.iter().map(|id| ids[id]).collect();
                            (stops != expected).then(|| {
                                format!("{}: got stops {stops:?}, expected {expected:?}", case.name)
                            })
                        };
                        failures.extend(mismatch);
                    }
                    failures
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn host_focusability_inert_and_display_filter_destinations_and_entry() {
    let case = cases()
        .into_iter()
        .find(|c| c.name == "tablist unselected entry")
        .unwrap();
    let (mut kernel, ids) = tree(&case.tree);
    let (a, b, c) = (ids["a"], ids["b"], ids["c"]);
    assert_eq!(
        kernel.role_step(a, "ArrowRight", None, |id| id != b),
        Some((c, false))
    );
    assert_eq!(kernel.role_tab_stop(b, None, |id| id != a), Some(true));
    assert_eq!(kernel.role_tab_stop(a, Some(a), |_| false), Some(true));
    for prop in [
        PropId::Inert,
        PropId::Disabled,
        PropId::AccessibilityDisabled,
    ] {
        kernel
            .apply(
                1,
                2,
                &[Op::SetProp {
                    id: b,
                    prop,
                    value: PropValue::Bool(true),
                }],
            )
            .unwrap();
        assert_eq!(
            kernel.role_step(a, "ArrowRight", None, |_| true),
            Some((c, false)),
            "{prop:?}"
        );
        assert_eq!(
            kernel.role_step(b, "ArrowRight", None, |_| true),
            Some((c, false)),
            "{prop:?}"
        );
        kernel
            .apply(
                2,
                3,
                &[Op::SetProp {
                    id: b,
                    prop,
                    value: PropValue::Bool(false),
                }],
            )
            .unwrap();
    }
    kernel
        .apply(
            3,
            4,
            &[Op::SetProp {
                id: ids["group"],
                prop: PropId::Inert,
                value: PropValue::Bool(true),
            }],
        )
        .unwrap();
    assert_eq!(
        kernel.role_step(a, "ArrowRight", None, |_| true),
        Some((a, false))
    );
    assert_eq!(kernel.role_tab_stop(a, None, |_| true), Some(false));
    kernel
        .apply(
            4,
            5,
            &[Op::SetProp {
                id: ids["group"],
                prop: PropId::Inert,
                value: PropValue::Bool(false),
            }],
        )
        .unwrap();
    let mut hidden = StyleProps::default();
    hidden
        .set_dynamic(StyleId::Visibility, &StyleValue::Text("hidden".into()))
        .unwrap();
    kernel
        .apply(
            5,
            6,
            &[Op::SetStyle {
                id: b,
                patch: Box::new(hidden),
            }],
        )
        .unwrap();
    assert_eq!(
        kernel.role_step(a, "ArrowRight", None, |_| true),
        Some((c, false))
    );
    let mut hidden = StyleProps::default();
    hidden
        .set_dynamic(StyleId::Display, &StyleValue::Text("none".into()))
        .unwrap();
    kernel
        .apply(
            6,
            7,
            &[Op::SetStyle {
                id: ids["group"],
                patch: Box::new(hidden),
            }],
        )
        .unwrap();
    assert_eq!(
        kernel.role_step(a, "ArrowRight", None, |_| true),
        Some((a, false))
    );
    assert_eq!(kernel.role_tab_stop(a, None, |_| true), Some(false));
}

/// Home and End go to the first and last member the host can focus, which
/// the kernel cannot tell from its tree: from the first tab, which the host
/// cannot focus (a zero-sized one an action focused), Home goes to the
/// second; from the last, End to the one before. The order holds every
/// eligible member from that end, the focused one in its place.
#[test]
fn home_and_end_reach_the_first_member_the_host_can_focus() {
    let case = cases()
        .into_iter()
        .find(|c| c.name == "tablist unselected entry")
        .unwrap();
    let (kernel, ids) = tree(&case.tree);
    let (a, b, c) = (ids["a"], ids["b"], ids["c"]);
    assert_eq!(
        kernel.role_step(a, "Home", None, |id| id != a),
        Some((b, false))
    );
    assert_eq!(
        kernel.role_step(c, "End", None, |id| id != c),
        Some((b, false))
    );
    assert_eq!(
        kernel.role_step(a, "End", None, |id| id != c),
        Some((b, false))
    );
    // The host can focus it: it is the end, and the key moves nothing.
    assert_eq!(
        kernel.role_step(a, "Home", None, |_| true),
        Some((a, false))
    );
    assert_eq!(kernel.role_step(c, "End", None, |_| true), Some((c, false)));
    // Nothing the host can focus: the key is still the group's.
    assert_eq!(
        kernel.role_step(b, "Home", None, |_| false),
        Some((b, false))
    );
    assert_eq!(
        kernel.role_step_order(b, "Home", None).unwrap().order,
        vec![a, b, c]
    );
    assert_eq!(
        kernel.role_step_order(b, "End", None).unwrap().order,
        vec![c, b, a]
    );
}

/// A native radio's role is the lowering's (`contract/lower/src/controls.rs`):
/// in a `radiogroup` it keeps HTML's group and keys, and is no painted member.
#[test]
fn native_radios_in_a_radiogroup_are_no_painted_members() {
    let mut ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::SetProp {
            id: 1,
            prop: PropId::AccessibilityRole,
            value: PropValue::Str("radiogroup".into()),
        },
    ];
    for id in 2..=4 {
        ops.push(Op::CreateView {
            id,
            node_type: NodeType::Control,
        });
        for (prop, value) in [
            (PropId::Type, PropValue::Str("radio".into())),
            (PropId::AccessibilityRole, PropValue::Str("radio".into())),
            (PropId::Name, PropValue::Str("choice".into())),
            (PropId::Checked, PropValue::Bool(id == 3)),
        ] {
            ops.push(Op::SetProp { id, prop, value });
        }
        ops.push(Op::SetChildren {
            id,
            children: vec![],
        });
    }
    ops.push(Op::SetChildren {
        id: 1,
        children: vec![2, 3, 4],
    });
    ops.push(Op::AttachRoot { id: 1 });
    let mut kernel = Kernel::new(Box::new(MonospaceMeasurer::default()));
    kernel.apply(0, 1, &ops).unwrap();
    for id in 2..=4 {
        for key in [
            "ArrowRight",
            "ArrowLeft",
            "ArrowDown",
            "ArrowUp",
            "Home",
            "End",
        ] {
            assert_eq!(
                kernel.role_step(id, key, None, |_| true),
                None,
                "{id} {key}"
            );
            assert_eq!(kernel.role_step_order(id, key, None), None, "{id} {key}");
        }
        for focused in [None, Some(3), Some(id)] {
            assert_eq!(kernel.role_tab_stop(id, focused, |_| true), None, "{id}");
            assert_eq!(kernel.role_tab_order(id, focused), None, "{id}");
        }
        assert_eq!(kernel.role_recovery_order(id), None, "{id}");
    }
    assert_eq!(kernel.radio_group(3), vec![2, 3, 4]);
    assert_eq!(kernel.radio_step(3, true), Some(4));
}

#[test]
fn role_recover_respects_post_commit_eligibility_group_role_and_host_focusability() {
    let case = cases()
        .into_iter()
        .find(|c| c.name == "tablist remove middle focuses next")
        .unwrap();
    // Host focusability filters candidates in recovery order.
    let (mut kernel, ids) = tree(&case.tree);
    let (group, a, b, c) = (ids["group"], ids["a"], ids["b"], ids["c"]);
    let group_key = kernel.node(group).unwrap().key;
    let a_key = kernel.node(a).unwrap().key;
    let c_key = kernel.node(c).unwrap().key;
    assert_eq!(kernel.role_recovery_order(group), None);
    let recovery = kernel.role_recovery_order(b).unwrap();
    assert_eq!(
        recovery,
        RoleRecovery {
            group,
            group_key,
            role: "tablist",
            order: vec![(c, c_key), (a, a_key)],
        }
    );
    kernel.apply(1, 2, &[Op::DestroyView { id: b }]).unwrap();
    assert_eq!(kernel.role_recover(&recovery, |id| id != c), Some(a));
    assert_eq!(kernel.role_recover(&recovery, |_| false), None);

    // Same commit disabling or hiding the next candidate skips it for the surviving previous one.
    for (name, op) in [
        (
            "disabled",
            Op::SetProp {
                id: c,
                prop: PropId::Disabled,
                value: PropValue::Bool(true),
            },
        ),
        (
            "aria-disabled",
            Op::SetProp {
                id: c,
                prop: PropId::AccessibilityDisabled,
                value: PropValue::Bool(true),
            },
        ),
        (
            "inert",
            Op::SetProp {
                id: c,
                prop: PropId::Inert,
                value: PropValue::Bool(true),
            },
        ),
        (
            "visibility-hidden",
            Op::SetStyle {
                id: c,
                patch: Box::new({
                    let mut s = StyleProps::default();
                    s.set_dynamic(StyleId::Visibility, &StyleValue::Text("hidden".into()))
                        .unwrap();
                    s
                }),
            },
        ),
        (
            "display-none",
            Op::SetStyle {
                id: c,
                patch: Box::new({
                    let mut s = StyleProps::default();
                    s.set_dynamic(StyleId::Display, &StyleValue::Text("none".into()))
                        .unwrap();
                    s
                }),
            },
        ),
    ] {
        let (mut k, _) = tree(&case.tree);
        let rec = k.role_recovery_order(b).unwrap();
        k.apply(1, 2, &[Op::DestroyView { id: b }, op]).unwrap();
        assert_eq!(k.role_recover(&rec, |_| true), Some(a), "{name}");
    }

    // Changing the group's role in the same commit disqualifies recovery.
    let (mut k, _) = tree(&case.tree);
    let rec = k.role_recovery_order(b).unwrap();
    k.apply(
        1,
        2,
        &[
            Op::DestroyView { id: b },
            Op::SetProp {
                id: group,
                prop: PropId::AccessibilityRole,
                value: PropValue::Str("group".into()),
            },
        ],
    )
    .unwrap();
    assert_eq!(k.role_recover(&rec, |_| true), None);

    // Replacing the group with a new allocation reusing its ViewId disqualifies recovery.
    let (mut k, _) = tree(&case.tree);
    let rec = k.role_recovery_order(b).unwrap();
    k.apply(
        1,
        2,
        &[
            Op::DestroyView { id: group },
            Op::CreateView {
                id: group,
                node_type: NodeType::View,
            },
            Op::SetProp {
                id: group,
                prop: PropId::AccessibilityRole,
                value: PropValue::Str("tablist".into()),
            },
            Op::CreateView {
                id: c,
                node_type: NodeType::Control,
            },
            Op::SetProp {
                id: c,
                prop: PropId::AccessibilityRole,
                value: PropValue::Str("tab".into()),
            },
            Op::SetChildren {
                id: group,
                children: vec![c],
            },
            Op::AttachRoot { id: group },
        ],
    )
    .unwrap();
    assert_eq!(k.role_recover(&rec, |_| true), None);

    // Destroying B and C then creating a new tab reusing C's ViewId in the same group skips the replacement.
    let (mut k, _) = tree(&case.tree);
    let rec = k.role_recovery_order(b).unwrap();
    k.apply(
        1,
        2,
        &[
            Op::DestroyView { id: b },
            Op::DestroyView { id: c },
            Op::CreateView {
                id: c,
                node_type: NodeType::Control,
            },
            Op::SetProp {
                id: c,
                prop: PropId::AccessibilityRole,
                value: PropValue::Str("tab".into()),
            },
            Op::SetChildren {
                id: group,
                children: vec![a, c],
            },
        ],
    )
    .unwrap();
    assert_eq!(k.role_recover(&rec, |_| true), Some(a));
}

#[test]
fn watch_focus_captures_reordered_order_at_removal_commit_boundary() {
    let tablist_json = serde_json::json!({
        "id": "group", "role": "tablist",
        "children": [
            { "id": "a", "tag": "button", "role": "tab" },
            { "id": "b", "tag": "button", "role": "tab" },
            { "id": "c", "tag": "button", "role": "tab" },
            { "id": "d", "tag": "button", "role": "tab" }
        ]
    });
    let tablist: Element = serde_json::from_value(tablist_json.clone()).unwrap();
    let (mut k, ids) = tree(&tablist);
    let (group, a, b, c, d) = (ids["group"], ids["a"], ids["b"], ids["c"], ids["d"]);
    k.watch_focus(Some(b), false, None);
    // First commit reorders [a, b, c, d] -> [a, b, d, c] and sets b's id without removing b.
    k.apply(
        1,
        2,
        &[
            Op::SetChildren {
                id: group,
                children: vec![a, b, d, c],
            },
            Op::SetProp {
                id: b,
                prop: PropId::Id,
                value: PropValue::Str("b".into()),
            },
        ],
    )
    .unwrap();
    assert_eq!(k.take_removed_focus(), None);
    // Second commit removes b: recovery must reflect the post-reorder neighbor d.
    k.apply(
        1,
        3,
        &[
            Op::SetChildren {
                id: group,
                children: vec![a, d, c],
            },
            Op::DestroyView { id: b },
        ],
    )
    .unwrap();
    let (rec, id_prop, batch) = k
        .take_removed_focus()
        .expect("captured at removal boundary");
    assert_eq!(id_prop.as_deref(), Some("b"));
    assert_eq!(batch, 3);
    assert_eq!(k.role_recover(&rec, |_| true), Some(d));

    // Multi-phase document commit captures the order from before its first phase.
    let (mut k, ids) = tree(&tablist);
    let (group, a, b, c, d) = (ids["group"], ids["a"], ids["b"], ids["c"], ids["d"]);
    k.watch_focus(Some(b), false, None);
    k.begin_document_commit(
        1,
        7,
        &[Op::SetChildren {
            id: group,
            children: vec![a, b, d, c],
        }],
        None,
    )
    .unwrap();
    k.continue_document_commit(&[
        Op::SetChildren {
            id: group,
            children: vec![a, d, c],
        },
        Op::DestroyView { id: b },
    ])
    .unwrap();
    k.finish_document_commit().unwrap();
    let (rec, _, batch) = k
        .take_removed_focus()
        .expect("captured in multi-phase commit");
    assert_eq!(batch, 7);
    assert_eq!(k.role_recover(&rec, |_| true), Some(c));

    // Disabling or CSS-hiding b in an earlier commit drops the watch before a later removal.
    for keep_disabled in [false, true] {
        let (mut k, ids) = tree(&tablist);
        let (group, a, b, c, d) = (ids["group"], ids["a"], ids["b"], ids["c"], ids["d"]);
        k.watch_focus(Some(b), keep_disabled, None);
        k.apply(
            1,
            2,
            &[Op::SetProp {
                id: b,
                prop: PropId::Disabled,
                value: PropValue::Bool(true),
            }],
        )
        .unwrap();
        k.apply(
            1,
            3,
            &[
                Op::SetChildren {
                    id: group,
                    children: vec![a, c, d],
                },
                Op::DestroyView { id: b },
            ],
        )
        .unwrap();
        let got = k
            .take_removed_focus()
            .and_then(|(r, _, _)| k.role_recover(&r, |_| true));
        assert_eq!(
            got,
            keep_disabled.then_some(c),
            "keep_disabled={keep_disabled}"
        );
    }

    // CSS display:none on an ancestor stops at an open alert root (`stop_at`), not below it.
    let nested: Element = serde_json::from_value(serde_json::json!({
        "id": "outer",
        "children": [{
            "id": "dlg",
            "children": [tablist_json]
        }]
    }))
    .unwrap();
    for hide_outer in [true, false] {
        let (mut k, ids) = tree(&nested);
        let (outer, dlg, group, a, b, c, d) = (
            ids["outer"],
            ids["dlg"],
            ids["group"],
            ids["a"],
            ids["b"],
            ids["c"],
            ids["d"],
        );
        k.watch_focus(Some(b), false, Some(dlg));
        let hide_id = if hide_outer { outer } else { dlg };
        let mut hidden = StyleProps::default();
        hidden
            .set_dynamic(StyleId::Display, &StyleValue::Text("none".into()))
            .unwrap();
        k.apply(
            1,
            2,
            &[Op::SetStyle {
                id: hide_id,
                patch: Box::new(hidden),
            }],
        )
        .unwrap();
        k.apply(
            1,
            3,
            &[
                Op::SetChildren {
                    id: group,
                    children: vec![a, c, d],
                },
                Op::DestroyView { id: b },
            ],
        )
        .unwrap();
        let removed = k.take_removed_focus();
        assert_eq!(removed.is_some(), hide_outer, "hide_outer={hide_outer}");
        if hide_outer {
            let (recovery, _, _) = removed.unwrap();
            let ids: Vec<ViewId> = recovery.order.iter().map(|&(id, _)| id).collect();
            assert_eq!(
                ids,
                vec![c, d, a],
                "open alert boundary must keep sibling recovery order"
            );
            assert_eq!(
                k.role_recover_in(&recovery, &[dlg], |_| true),
                Some(c),
                "open alert boundary must recover to C"
            );
        }
    }

    // Reset and watch_focus(None) clear any pending watch.
    k.watch_focus(Some(d), false, None);
    k.watch_focus(None, false, None);
    k.apply(1, 8, &[Op::DestroyView { id: d }]).unwrap();
    assert_eq!(k.take_removed_focus(), None);
}

/// A menu's type-ahead (#550, as `host/web/tests/role-keys.test.mjs` has the web's): a letter
/// moves to the next item it starts, the same letter again to the one after, wrapping, past a
/// disabled item; more letters within half a second refine the match; a letter no item starts
/// answers no item, and Space starts no search.
#[test]
fn a_letter_in_a_menu_steps_to_the_item_it_starts() {
    let item = |name: &str, disabled: bool| {
        let mut attrs = serde_json::json!({ "aria-label": name });
        if disabled {
            attrs["disabled"] = serde_json::Value::Bool(true);
        }
        serde_json::json!({ "id": name, "tag": "button", "role": "menuitem", "attrs": attrs })
    };
    let names = [
        ("Ada", false),
        ("Bishop", false),
        ("Cortana", false),
        ("Dax", true),
        ("Data", false),
        ("Dora", false),
        ("Eve", false),
    ];
    let menu: Element = serde_json::from_value(serde_json::json!({
        "id": "menu", "role": "menu", "children": names.iter().map(|(n, d)| item(n, *d)).collect::<Vec<_>>()
    }))
    .unwrap();
    let (kernel, ids) = tree(&menu);
    let mut typed = TypeAhead::default();
    let mut at = ids["Cortana"];
    let mut step = |key: &str, now: f64| {
        let order = kernel.role_type_ahead(at, key, now, &mut typed)?.order;
        if let Some(first) = order.first() {
            at = *first;
        }
        Some(
            order
                .first()
                .map(|id| ids.iter().find(|(_, v)| *v == id).unwrap().0.as_str()),
        )
    };
    assert_eq!(step("d", 0.), Some(Some("Data")));
    assert_eq!(step("d", 100.), Some(Some("Dora")));
    assert_eq!(step("d", 200.), Some(Some("Data")));
    assert_eq!(step("a", 800.), Some(Some("Ada")));
    assert_eq!(step("D", 1400.), Some(Some("Data")));
    assert_eq!(step("o", 1500.), Some(Some("Dora")));
    assert_eq!(step("z", 2100.), Some(None));
    assert_eq!(step(" ", 2700.), None);
    assert_eq!(step("Enter", 2800.), None);
    // The menu itself, no item of it focused, searches from its first item.
    let mut typed = TypeAhead::default();
    let from_menu = kernel
        .role_type_ahead(ids["menu"], "d", 0., &mut typed)
        .unwrap()
        .order;
    assert_eq!(from_menu, [ids["Data"], ids["Dora"]]);
    let mut typed = TypeAhead::default();
    assert_eq!(
        kernel.role_type_ahead(ids["Ada"], "Tab", 0., &mut typed),
        None
    );
    assert_eq!(
        typed,
        TypeAhead::default(),
        "a key that starts no search leaves the buffer"
    );
}

#[test]
fn is_reachable_checks_computed_visibility_and_ancestor_display_and_inert() {
    let root: Element = serde_json::from_value(serde_json::json!({
        "id": "root",
        "children": [
            { "id": "visible", "tag": "button" },
            { "id": "disabled", "tag": "button", "attrs": { "disabled": true, "aria-disabled": true } },
            { "id": "inert-self", "tag": "button", "attrs": { "inert": true } },
            {
                "id": "hidden-box",
                "visibility": "hidden",
                "children": [
                    { "id": "inherited-hidden", "tag": "button" },
                    { "id": "override-visible", "tag": "button", "visibility": "visible" }
                ]
            },
            {
                "id": "collapse-box",
                "visibility": "collapse",
                "children": [{ "id": "inherited-collapse", "tag": "button" }]
            },
            {
                "id": "inert-box",
                "visibility": "hidden",
                "attrs": { "inert": true },
                "children": [
                    { "id": "inert-child", "tag": "button" },
                    { "id": "inert-visible-child", "tag": "button", "visibility": "visible" }
                ]
            },
            {
                "id": "none-box",
                "attrs": { "hidden": true },
                "children": [{ "id": "none-child", "tag": "button", "visibility": "visible" }]
            }
        ]
    }))
    .unwrap();
    let (kernel, ids) = tree(&root);
    let expected = [
        ("visible", true),
        ("disabled", true),
        ("inert-self", false),
        ("inherited-hidden", false),
        ("override-visible", true),
        ("inherited-collapse", false),
        ("inert-child", false),
        ("inert-visible-child", false),
        ("none-child", false),
    ];
    for (name, reachable) in expected {
        assert_eq!(kernel.is_reachable(ids[name]), reachable, "{name}");
    }
    assert!(!kernel.is_reachable(99_999));
}

#[test]
fn watch_focus_drops_when_member_or_ancestor_becomes_inert_respecting_top_layer() {
    // Round 6 A5: an intermediate commit making the watched focused member or an ancestor
    // inside its open top-layer root `inert` drops the watch before a later removal commit.
    let page: Element = serde_json::from_value(serde_json::json!({
        "id": "outer",
        "children": [
            {
                "id": "dlg",
                "tag": "dialog",
                "children": [
                    {
                        "id": "group",
                        "role": "tablist",
                        "children": [
                            { "id": "a", "tag": "button", "role": "tab" },
                            { "id": "b", "tag": "button", "role": "tab" },
                            { "id": "c", "tag": "button", "role": "tab" }
                        ]
                    }
                ]
            }
        ]
    }))
    .unwrap();
    for (label, target, stop_at_dlg, expect_removed) in [
        ("member inert", "b", false, false),
        ("group ancestor inert", "group", false, false),
        ("outer inert without top layer", "outer", false, false),
        ("outer inert above open dialog", "outer", true, true),
        ("open dialog itself inert", "dlg", true, false),
        ("group inside open dialog inert", "group", true, false),
    ] {
        let (mut k, ids) = tree(&page);
        let (b, c, dlg, t) = (ids["b"], ids["c"], ids["dlg"], ids[target]);
        k.watch_focus(Some(b), false, stop_at_dlg.then_some(dlg));
        k.apply(
            1,
            2,
            &[Op::SetProp {
                id: t,
                prop: PropId::Inert,
                value: PropValue::Bool(true),
            }],
        )
        .unwrap();
        assert!(!k.has_removed_focus(), "{label}");
        k.apply(1, 3, &[Op::DestroyView { id: b }]).unwrap();
        let removed = k.take_removed_focus();
        assert_eq!(removed.is_some(), expect_removed, "{label}");
        if let Some((rec, _, batch)) = removed {
            assert_eq!(batch, 3, "{label}");
            assert_eq!(
                k.role_recover_in(&rec, &[dlg], |_| true),
                Some(c),
                "{label}"
            );
        }
    }
}
