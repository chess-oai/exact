use exact_kernel::bars::{
    fact, header_shape, header_shape_words, site_header, Tree, BACK_IS_PLATFORMS, PROJECTED,
};
use exact_kernel::{
    Kernel, NodeType, Op, PropId, PropValue, StyleId, StyleMask, StyleProps, StyleValue,
};

#[test]
fn unseen_buttons_take_no_room_but_the_platforms_back_and_readouts_do() {
    let words = [
        0,
        1,
        fact::HEADER,
        5,
        fact::PRESS | fact::BACK | fact::UNSEEN,
        0,
        fact::BUTTON | fact::HREF | fact::UNSEEN,
        0,
        fact::PRESS | fact::UNSEEN,
        1,
        fact::HEADING | fact::UNSEEN,
        0,
        fact::STATUS | fact::UNSEEN,
        0,
        fact::PRESS | fact::UNSEEN,
        0,
    ];
    // The hidden title wrapper is the title's tap, the readout trails, and
    // only the platform's Back is a button outside the leading and trailing lists.
    assert_eq!(
        header_shape_words(&words, BACK_IS_PLATFORMS | PROJECTED),
        Some(vec![1, 6, 2, 5, 0, 0, 0, 1, 1, 2, 6, 2, 3, 7])
    );
    assert_eq!(
        header_shape_words(&words, PROJECTED),
        Some(vec![1, 6, 2, 5, 0, 0, 0, 1, 0, 3, 6, 2, 3, 7])
    );

    let untitled = [0, 1, fact::HEADER, 1, fact::PRESS | fact::UNSEEN, 0];
    assert_eq!(
        header_shape_words(&untitled, PROJECTED),
        Some(vec![1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2])
    );
}

#[test]
fn only_a_button_due_its_own_item_is_asked_if_it_is_unseen() {
    use std::cell::Cell;

    struct Header(Cell<u32>);

    impl Tree for Header {
        type Node = usize;

        fn facts(&self, node: usize) -> u32 {
            [
                0,
                fact::HEADER,
                fact::PRESS | fact::BACK,
                fact::PRESS,
                fact::HEADING,
                fact::STATUS,
                fact::PRESS,
            ][node]
        }

        fn unseen(&self, node: usize) -> bool {
            assert_eq!(node, 6);
            self.0.set(self.0.get() + 1);
            true
        }

        fn children(&self, node: usize) -> Vec<usize> {
            match node {
                0 => vec![1],
                1 => vec![2, 3, 5, 6],
                3 => vec![4],
                _ => vec![],
            }
        }
    }

    let tree = Header(Cell::new(0));
    assert!(!site_header(&tree, 1));
    assert_eq!(tree.0.get(), 0);
    let shape = header_shape(&tree, 0, true).unwrap();
    assert_eq!(shape.items, [2]);
    assert_eq!(shape.tap, Some(3));
    assert_eq!(shape.trailing, [5]);
    assert_eq!(shape.unseen, [6]);
    assert_eq!(tree.0.get(), 1);
}

fn prop(id: u32, prop: PropId, value: &str) -> Op {
    Op::SetProp {
        id,
        prop,
        value: PropValue::Str(value.into()),
    }
}

fn style(id: u32, rows: &[(StyleId, &str)]) -> Op {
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

#[test]
fn computed_visibility_includes_descendants_and_painted_inline_runs() {
    use NodeType::{Control, Image, Pressable, Svg, SvgCircle, Text, View};
    use StyleId::{Display, Visibility};

    let mut kernel = Kernel::with_monospace();
    let mut ops = Vec::new();
    let nodes = [
        (1, View, &[2][..]),
        (2, View, &[3, 6, 8, 11, 14, 16, 18, 20, 21, 24, 27, 32]),
        (3, Pressable, &[4, 5]),
        (4, Text, &[]),
        (5, Text, &[]),
        (6, Pressable, &[7]),
        (7, Text, &[]),
        (8, View, &[9]),
        (9, Pressable, &[10]),
        (10, Text, &[]),
        (11, Pressable, &[12]),
        (12, Text, &[13]),
        (13, Text, &[30]),
        (14, Control, &[15]),
        (15, Text, &[]),
        (16, Pressable, &[17]),
        (17, View, &[31]),
        (18, Pressable, &[19]),
        (19, View, &[]),
        (20, Pressable, &[]),
        (21, Pressable, &[22]),
        (22, Text, &[23]),
        (23, Image, &[]),
        (24, Pressable, &[25]),
        (25, Svg, &[26]),
        (26, SvgCircle, &[]),
        (27, Pressable, &[28]),
        (28, Control, &[29]),
        (29, Text, &[]),
        (30, Text, &[]),
        (31, Text, &[]),
        (32, Pressable, &[33]),
        (33, Text, &[34]),
        (34, Text, &[]),
    ];
    for &(id, node_type, children) in &nodes {
        ops.push(Op::CreateView { id, node_type });
        if node_type == Text && children.is_empty() {
            ops.push(prop(id, PropId::Text, "Label"));
        }
    }
    for (id, _, children) in nodes {
        if !children.is_empty() {
            ops.push(Op::SetChildren {
                id,
                children: children.to_vec(),
            });
        }
    }
    ops.extend([
        prop(2, PropId::SemanticTag, "header"),
        prop(14, PropId::Type, "button"),
        prop(17, PropId::Popover, "auto"),
        prop(19, PropId::SemanticTag, "dialog"),
        prop(23, PropId::ImageSource, "image.png"),
        prop(28, PropId::Type, "checkbox"),
        prop(34, PropId::Popover, "manual"),
        Op::AttachRoot { id: 1 },
        style(3, &[(Visibility, "hidden")]),
        style(5, &[(Visibility, "visible"), (Display, "none")]),
        style(6, &[(Visibility, "hidden")]),
        style(7, &[(Visibility, "visible")]),
        style(8, &[(Visibility, "hidden")]),
        style(11, &[(Visibility, "hidden")]),
        style(13, &[(Visibility, "visible")]),
        style(14, &[(Visibility, "hidden")]),
        style(15, &[(Visibility, "visible")]),
        style(16, &[(Visibility, "hidden")]),
        style(18, &[(Visibility, "hidden")]),
        style(19, &[(Visibility, "visible")]),
        style(20, &[(Visibility, "collapse")]),
        style(21, &[(Visibility, "hidden")]),
        style(23, &[(Visibility, "visible")]),
        style(24, &[(Visibility, "hidden")]),
        style(26, &[(Visibility, "visible")]),
        style(27, &[(Visibility, "hidden")]),
        style(29, &[(Visibility, "visible")]),
        style(31, &[(Visibility, "visible")]),
        style(32, &[(Visibility, "hidden")]),
        style(34, &[(Visibility, "visible")]),
    ]);
    kernel.apply(0, 1, &ops).unwrap();

    let shape = |kernel: &Kernel| {
        kernel
            .header_shape(1, None, false, &|id| {
                matches!(id, 3 | 6 | 9 | 11 | 14 | 16 | 18 | 20 | 21 | 24 | 27 | 32)
            })
            .unwrap()
    };
    let hidden = shape(&kernel);
    assert_eq!(hidden.unseen, [3, 9, 14, 16, 18, 20, 24, 27]);
    assert!(hidden.leading.is_empty());
    assert_eq!(hidden.trailing, [6, 11, 21, 32]);
    assert_eq!(hidden.items, hidden.trailing);

    let clear = [3, 8, 14, 16, 18, 20, 24, 27].map(|id| Op::ClearStyle {
        id,
        mask: StyleMask::of(Visibility),
        written: true,
    });
    kernel.apply(0, 2, &clear).unwrap();
    let shown = shape(&kernel);
    assert!(shown.unseen.is_empty());
    assert_eq!(
        shown.trailing,
        [3, 6, 9, 11, 14, 16, 18, 20, 21, 24, 27, 32]
    );
    assert_eq!(shown.items, shown.trailing);
}

#[test]
fn header_shape_and_words_skip_leading_head_nodes() {
    let mut kernel = Kernel::with_monospace();
    let ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::Head,
        },
        Op::CreateView {
            id: 3,
            node_type: NodeType::View,
        },
        Op::CreateView {
            id: 4,
            node_type: NodeType::Text,
        },
        Op::CreateView {
            id: 5,
            node_type: NodeType::Pressable,
        },
        Op::CreateView {
            id: 6,
            node_type: NodeType::View,
        },
        prop(3, PropId::SemanticTag, "header"),
        prop(4, PropId::AccessibilityRole, "heading"),
        Op::SetProp {
            id: 4,
            prop: PropId::AccessibilityHeadingLevel,
            value: PropValue::Int(1),
        },
        Op::SetChildren {
            id: 3,
            children: vec![4, 5],
        },
        Op::SetChildren {
            id: 1,
            children: vec![2, 3, 6],
        },
        Op::AttachRoot { id: 1 },
    ];
    kernel.apply(0, 1, &ops).unwrap();

    let shape = kernel
        .header_shape(1, None, false, &|id| id == 5)
        .expect("a leading head does not prevent header_shape from finding the header");
    assert_eq!(shape.header, 3);
    assert_eq!(shape.heading, Some(4));
    assert_eq!(shape.level, 1);
    assert_eq!(shape.trailing, [5]);
    assert_eq!(shape.items, [5]);

    // A non-metadata view before the header still disqualifies the route.
    kernel
        .apply(
            0,
            2,
            &[Op::SetChildren {
                id: 1,
                children: vec![2, 6, 3],
            }],
        )
        .unwrap();
    assert_eq!(kernel.header_shape(1, None, false, &|id| id == 5), None);

    // The word-mirror entry (`header_shape_words`) applies the same head filter.
    let words = [
        0,
        2,
        fact::HEAD,
        0,
        fact::HEADER,
        2,
        fact::HEADING | (1 << fact::LEVEL),
        0,
        fact::PRESS | fact::BUTTON,
        0,
    ];
    assert_eq!(
        header_shape_words(&words, PROJECTED),
        Some(vec![2, 4, 1, 0, 0, 0, 0, 1, 1, 0, 4, 4])
    );

    let blocked = [
        0,
        3,
        fact::HEAD,
        0,
        fact::BOX,
        0,
        fact::HEADER,
        1,
        fact::HEADING | (1 << fact::LEVEL),
        0,
    ];
    assert_eq!(header_shape_words(&blocked, PROJECTED), None);
}
