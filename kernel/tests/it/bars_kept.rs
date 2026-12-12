//! A header's search fields and tablists that the author keeps in the page
//! (`appearance: none`, `HeaderShape::kept`; LLP 1141.004 D1), read from the
//! kernel's tree and from a host's mirror of it as words.

use exact_kernel::bars::{fact, header_shape_words, HeaderShape, PROJECTED};
use exact_kernel::{Kernel, NodeType, Op, PropId, PropValue, StyleId, StyleProps, StyleValue};

const ROUTE: u32 = 1;
const HEADER: u32 = 2;
const HEADING: u32 = 3;
const FIRST: u32 = 4;
const SECOND: u32 = 5;
const BOX: u32 = 6;
const KEPT_TABS: u32 = 7;
const BAR_TABS: u32 = 8;
const TAB: u32 = 9;

fn prop(id: u32, prop: PropId, value: &str) -> Op {
    Op::SetProp {
        id,
        prop,
        value: PropValue::Str(value.into()),
    }
}

fn children(id: u32, children: &[u32]) -> Op {
    Op::SetChildren {
        id,
        children: children.to_vec(),
    }
}

fn pressed(id: u32) -> bool {
    id == TAB
}

fn route(parts: &[u32], kept: &[(u32, bool)]) -> Kernel {
    let mut kernel = Kernel::with_monospace();
    let mut ops: Vec<_> = [
        (ROUTE, NodeType::View),
        (HEADER, NodeType::View),
        (HEADING, NodeType::Text),
        (FIRST, NodeType::TextInput),
        (SECOND, NodeType::TextInput),
        (BOX, NodeType::View),
        (KEPT_TABS, NodeType::View),
        (BAR_TABS, NodeType::View),
        (TAB, NodeType::Pressable),
    ]
    .into_iter()
    .map(|(id, node_type)| Op::CreateView { id, node_type })
    .collect();
    ops.extend([
        prop(HEADER, PropId::SemanticTag, "header"),
        prop(HEADING, PropId::AccessibilityRole, "heading"),
        prop(FIRST, PropId::Type, "search"),
        prop(SECOND, PropId::Type, "search"),
        prop(KEPT_TABS, PropId::AccessibilityRole, "tablist"),
        prop(BAR_TABS, PropId::AccessibilityRole, "tablist"),
        prop(TAB, PropId::AccessibilityRole, "tab"),
        children(KEPT_TABS, &[TAB]),
        children(BOX, if parts.contains(&BOX) { &[FIRST] } else { &[] }),
        children(HEADER, parts),
        children(ROUTE, &[HEADER]),
        Op::AttachRoot { id: ROUTE },
    ]);
    for &(id, written) in kept {
        let mut patch = StyleProps::default();
        patch
            .set_dynamic(StyleId::Appearance, &StyleValue::Text("none".into()))
            .unwrap();
        if written {
            patch.written = patch.mask;
        }
        ops.push(Op::SetStyle {
            id,
            patch: Box::new(patch),
        });
    }
    kernel.apply(0, 1, &ops).unwrap();
    kernel
}

/// The route as a host's mirror hands it: its nodes in preorder, and their
/// words.
fn mirror(kernel: &Kernel) -> (Vec<u32>, Vec<u32>) {
    fn walk(kernel: &Kernel, id: u32, nodes: &mut Vec<u32>, words: &mut Vec<u32>) {
        let node = kernel.node(id).unwrap();
        let children = node.children();
        nodes.push(id);
        words.extend([
            fact::of(&node.facts(), pressed(id), false, None),
            children.len() as u32,
        ]);
        for child in children {
            walk(kernel, child, nodes, words);
        }
    }
    let (mut nodes, mut words) = (Vec::new(), Vec::new());
    walk(kernel, ROUTE, &mut nodes, &mut words);
    (nodes, words)
}

fn assert_bar(
    kernel: &Kernel,
    heading: Option<u32>,
    search: Option<u32>,
    segments: Option<u32>,
    kept: &[u32],
) {
    let level = if heading.is_some() { 2 } else { 0 };
    assert_eq!(
        kernel.header_shape(ROUTE, None, false, &pressed).unwrap(),
        HeaderShape {
            header: HEADER,
            heading,
            level,
            leading: vec![],
            trailing: vec![],
            items: vec![],
            unseen: vec![],
            search,
            segments,
            kept: kept.to_vec(),
            tap: None,
        }
    );

    let (nodes, words) = mirror(kernel);
    let place = |id| nodes.iter().position(|&node| node == id).unwrap() as u32;
    let optional = |id: Option<u32>| id.map_or(0, |id| place(id) + 1);
    assert_eq!(
        header_shape_words(&words, PROJECTED).unwrap(),
        [
            place(HEADER),
            optional(heading),
            level,
            0,
            optional(search),
            optional(segments),
            0,
            0,
            0,
            0,
        ]
    );
}

#[test]
fn a_kept_search_field_or_tablist_leaves_its_place_to_the_next() {
    let kernel = route(
        &[HEADING, FIRST, KEPT_TABS, SECOND, BAR_TABS],
        &[(FIRST, true), (KEPT_TABS, true)],
    );
    assert_bar(
        &kernel,
        Some(HEADING),
        Some(SECOND),
        Some(BAR_TABS),
        &[FIRST, KEPT_TABS],
    );
    let kernel = route(&[HEADING, FIRST], &[(FIRST, true)]);
    assert_bar(&kernel, Some(HEADING), None, None, &[FIRST]);
}

#[test]
fn a_box_written_appearance_none_keeps_the_field_it_holds() {
    let kernel = route(&[HEADING, BOX, SECOND], &[(BOX, true)]);
    assert_bar(&kernel, Some(HEADING), Some(SECOND), None, &[FIRST]);
}

#[test]
fn appearance_none_implied_and_not_written_keeps_nothing() {
    let kernel = route(&[HEADING, FIRST, SECOND], &[(FIRST, false)]);
    assert_bar(&kernel, Some(HEADING), Some(FIRST), None, &[]);
}

#[test]
fn a_kept_field_counts_toward_a_bar_with_no_title() {
    for first in [FIRST, BOX] {
        let kernel = route(&[first], &[(first, true)]);
        assert_bar(&kernel, None, None, None, &[FIRST]);
        let kernel = route(&[first, SECOND], &[(first, true)]);
        assert_bar(&kernel, None, Some(SECOND), None, &[FIRST]);
    }
}

/// The header's own `appearance: none` makes it no bar (`header_bar`); it
/// does not keep the fields its shape reads.
#[test]
fn a_headers_own_opt_out_keeps_none_of_its_fields() {
    let kernel = route(&[HEADING, FIRST], &[(HEADER, true)]);
    assert_eq!(kernel.header_shape(ROUTE, None, false, &pressed), None);
    let (nodes, words) = mirror(&kernel);
    let first = nodes.iter().position(|&node| node == FIRST).unwrap() as u32;
    assert_eq!(header_shape_words(&words, 0).unwrap()[4], first + 1);
}

#[test]
fn a_heading_inside_a_header_tablist_does_not_make_its_box_the_titles() {
    // Route > Header > GroupBox > [Tablist > [Tab > Heading], NoteBox > NoteText].
    // The header has no heading of its own; Walk::walk never enters a tablist, so
    // holds() must stop there too. Otherwise GroupBox is walked as the title's group,
    // NoteBox is not marked unplaced, and the header becomes a titleless bar covering NoteText.
    const GROUP: u32 = 10;
    const NOTE_BOX: u32 = 11;
    const NOTE_TEXT: u32 = 12;
    let build = |group_children: &[u32]| {
        let mut kernel = Kernel::with_monospace();
        let ops = vec![
            Op::CreateView {
                id: ROUTE,
                node_type: NodeType::View,
            },
            Op::CreateView {
                id: HEADER,
                node_type: NodeType::View,
            },
            Op::CreateView {
                id: GROUP,
                node_type: NodeType::View,
            },
            Op::CreateView {
                id: BAR_TABS,
                node_type: NodeType::View,
            },
            Op::CreateView {
                id: TAB,
                node_type: NodeType::Pressable,
            },
            Op::CreateView {
                id: HEADING,
                node_type: NodeType::Text,
            },
            Op::CreateView {
                id: NOTE_BOX,
                node_type: NodeType::View,
            },
            Op::CreateView {
                id: NOTE_TEXT,
                node_type: NodeType::Text,
            },
            prop(HEADER, PropId::SemanticTag, "header"),
            prop(BAR_TABS, PropId::AccessibilityRole, "tablist"),
            prop(TAB, PropId::AccessibilityRole, "tab"),
            prop(HEADING, PropId::AccessibilityRole, "heading"),
            prop(NOTE_TEXT, PropId::Text, "Note"),
            children(TAB, &[HEADING]),
            children(BAR_TABS, &[TAB]),
            children(NOTE_BOX, &[NOTE_TEXT]),
            children(GROUP, group_children),
            children(HEADER, &[GROUP]),
            children(ROUTE, &[HEADER]),
            Op::AttachRoot { id: ROUTE },
        ];
        kernel.apply(0, 1, &ops).unwrap();
        kernel
    };

    for group_children in [&[BAR_TABS, NOTE_BOX][..], &[BAR_TABS, NOTE_TEXT][..]] {
        let kernel = build(group_children);
        assert_eq!(kernel.header_shape(ROUTE, None, false, &pressed), None);
        let (_, words) = mirror(&kernel);
        assert_eq!(header_shape_words(&words, PROJECTED), None);
    }

    // With only the tablist inside the box, the titleless header still projects its segments.
    let tabs_only = build(&[BAR_TABS]);
    assert_bar(&tabs_only, None, None, Some(BAR_TABS), &[]);

    // A pressable button or status readout wrapping a tablist holding a heading stays an item,
    // never the title's tap or a title group.
    let btn_words = [
        0,
        1,
        fact::HEADER,
        1,
        fact::PRESS | fact::BUTTON,
        1,
        fact::TABLIST,
        1,
        fact::HEADING,
        0,
    ];
    assert_eq!(
        header_shape_words(&btn_words, 0),
        Some(vec![1, 0, 0, 0, 0, 0, 0, 1, 1, 0, 2, 2])
    );
    let status_words = [
        0,
        1,
        fact::HEADER,
        1,
        fact::STATUS | fact::BOX,
        1,
        fact::TABLIST,
        1,
        fact::HEADING,
        0,
    ];
    assert_eq!(
        header_shape_words(&status_words, 0),
        Some(vec![1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 2])
    );
}
