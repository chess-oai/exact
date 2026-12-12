//! Shared header-bar fixture parity table: `kernel/tests/bar-headers.json` is run here against
//! `Kernel::header_bar` (`kernel/src/bars.rs` `Walk::walk`) and in
//! `host/web/tests/bar-items-parity.test.mjs` against `host/web/navigation/routes.js` `barItems`.

use exact_kernel::{
    wire::Op, Appearance, Display, Kernel, NodeType, PropId, StyleId, StyleProps, ViewId,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

fn build_node(
    spec: &Value,
    next_id: &mut ViewId,
    ops: &mut Vec<Op>,
    pressed: &mut HashSet<ViewId>,
    names: &mut HashMap<ViewId, String>,
) -> ViewId {
    let id = *next_id;
    *next_id += 1;
    let kind = spec["kind"].as_str().unwrap();
    let node_type = match kind {
        "view" | "tablist" | "status" | "popover" | "dialog" => NodeType::View,
        "text" | "heading" => NodeType::Text,
        "button" | "link" => NodeType::Pressable,
        "search" => NodeType::TextInput,
        "image" => NodeType::Image,
        other => panic!("unknown node kind: {other}"),
    };
    ops.push(Op::CreateView { id, node_type });
    if let Some(name) = spec["id"].as_str() {
        names.insert(id, name.to_string());
    }
    if let Some(tag) = spec["tag"].as_str() {
        ops.push(Op::SetProp {
            id,
            prop: PropId::SemanticTag,
            value: tag.into(),
        });
    }
    match kind {
        "heading" => {
            ops.push(Op::SetProp {
                id,
                prop: PropId::AccessibilityRole,
                value: "heading".into(),
            });
            ops.push(Op::SetProp {
                id,
                prop: PropId::AccessibilityHeadingLevel,
                value: 2i64.into(),
            });
        }
        "button" => {
            ops.push(Op::SetProp {
                id,
                prop: PropId::AccessibilityRole,
                value: "button".into(),
            });
        }
        "search" => {
            ops.push(Op::SetProp {
                id,
                prop: PropId::Type,
                value: "search".into(),
            });
        }
        "tablist" => {
            ops.push(Op::SetProp {
                id,
                prop: PropId::AccessibilityRole,
                value: "tablist".into(),
            });
        }
        "status" => {
            ops.push(Op::SetProp {
                id,
                prop: PropId::AccessibilityRole,
                value: "status".into(),
            });
        }
        "popover" => {
            ops.push(Op::SetProp {
                id,
                prop: PropId::Popover,
                value: "auto".into(),
            });
        }
        "dialog" => {
            ops.push(Op::SetProp {
                id,
                prop: PropId::SemanticTag,
                value: "dialog".into(),
            });
        }
        _ => {}
    }
    if let Some(href) = spec["href"].as_str() {
        ops.push(Op::SetProp {
            id,
            prop: PropId::Href,
            value: href.into(),
        });
    }
    if spec["disabled"].as_bool() == Some(true) {
        ops.push(Op::SetProp {
            id,
            prop: PropId::Disabled,
            value: true.into(),
        });
    }
    if spec["press"].as_bool() == Some(true) {
        pressed.insert(id);
    }
    let mut patch = StyleProps::default();
    if spec["appearanceNone"].as_bool() == Some(true) {
        patch.appearance = Appearance::None;
        patch.mask.set(StyleId::Appearance);
        patch.written.set(StyleId::Appearance);
    }
    if spec["hidden"].as_bool() == Some(true) {
        patch.display = Display::None;
        patch.mask.set(StyleId::Display);
        patch.written.set(StyleId::Display);
    }
    if patch.mask != exact_kernel::StyleMask::EMPTY {
        ops.push(Op::SetStyle {
            id,
            patch: Box::new(patch),
        });
    }
    if let Some(children) = spec["children"].as_array() {
        let ids: Vec<ViewId> = children
            .iter()
            .map(|c| build_node(c, next_id, ops, pressed, names))
            .collect();
        ops.push(Op::SetChildren { id, children: ids });
    }
    id
}

#[test]
fn shared_header_bar_table_matches_kernel_walk() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("../bar-headers.json")).unwrap();
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let mut kernel = Kernel::with_monospace();
        let mut ops = vec![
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
                value: "header".into(),
            },
        ];
        if let Some(nav_bar) = case["navBar"].as_str() {
            ops.push(Op::SetProp {
                id: 1,
                prop: PropId::NavigationBar,
                value: nav_bar.into(),
            });
        }
        if case["headerAppearanceNone"].as_bool() == Some(true) {
            let mut patch = StyleProps::default();
            patch.appearance = Appearance::None;
            patch.mask.set(StyleId::Appearance);
            patch.written.set(StyleId::Appearance);
            ops.push(Op::SetStyle {
                id: 2,
                patch: Box::new(patch),
            });
        }
        let mut next_id = 3;
        let mut pressed = HashSet::new();
        let mut names = HashMap::new();
        let header_children: Vec<ViewId> = case["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| build_node(c, &mut next_id, &mut ops, &mut pressed, &mut names))
            .collect();
        ops.push(Op::SetChildren {
            id: 2,
            children: header_children,
        });
        ops.push(Op::SetChildren {
            id: 1,
            children: vec![2],
        });
        ops.push(Op::AttachRoot { id: 1 });
        kernel.apply(0, 1, &ops).unwrap();

        let want_bar = case["bar"].as_bool().unwrap();
        let want_items: Vec<String> = case["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        let shape = kernel.header_shape(1, None, false, &|id| pressed.contains(&id));
        assert_eq!(shape.is_some(), want_bar, "bar mismatch on case: {name}");
        if let Some(shape) = shape {
            let got_items: Vec<String> = shape
                .items
                .iter()
                .map(|id| names.get(id).cloned().unwrap_or_else(|| id.to_string()))
                .collect();
            assert_eq!(got_items, want_items, "items mismatch on case: {name}");
        }
    }
}
