//! A style read asks a node's starts only under the columns that show them:
//! what each read answers stays the cascade's in every column, and a start
//! reaches its rows only where its column shows it. A binary of its own,
//! because the column is the process's.
use exact_kernel::style::metrics::{self, Column};
use exact_kernel::{
    BlockAxis, ControlFont, Direction, FontStyle, HostBlock, HostCover, Kernel, NodeType, Op,
    PropId, PropValue, StyleId, StyleMask, StyleProps, StyleValue, TextAlign, ViewId,
};

const LAST: ViewId = 58;

/// Starts of every kind under one root, which writes its text's colour,
/// size and alignment: a route's header, a tab bar, a header that is also a
/// tablist and one that is also a popover, a tab bar that is also a popover,
/// a segmented control and one that is also a header and a popover, an alert and
/// a grouped one with a field in it, a menu, a popover, a dialog, a field, a
/// button, a button that names a text style, a named and a bare text style,
/// a readout, a button and a named style the bar hosts, authored clears, and a
/// row stored without the mark that the author wrote it.
fn tree() -> Kernel {
    let mut ops = Vec::new();
    let mut node =
        |id, node_type, props: &[(PropId, PropValue)]| node(&mut ops, id, node_type, props);
    let button = prop(PropId::Type, "button");
    let tab = [
        button.clone(),
        prop(PropId::AccessibilityRole, "tab"),
        prop(PropId::AccessibilityControls, "panel"),
    ];
    node(1, NodeType::View, &[]);
    node(2, NodeType::View, &[prop(PropId::NavigationKey, "home")]);
    node(3, NodeType::View, &[prop(PropId::SemanticTag, "header")]);
    node(4, NodeType::Text, &[text("Title")]);
    node(
        5,
        NodeType::View,
        &[prop(PropId::AccessibilityRole, "tablist")],
    );
    for id in [6, 8] {
        node(id, NodeType::Control, &tab);
        node(id + 1, NodeType::Text, &[text("Tab")]);
    }
    node(
        10,
        NodeType::View,
        &[prop(PropId::AccessibilityRole, "radiogroup")],
    );
    for id in [11, 13] {
        node(
            id,
            NodeType::Control,
            &[button.clone(), prop(PropId::AccessibilityRole, "radio")],
        );
        node(id + 1, NodeType::Text, &[text("Segment")]);
    }
    let alert = [
        prop(PropId::SemanticTag, "dialog"),
        prop(PropId::AccessibilityRole, "alertdialog"),
    ];
    node(15, NodeType::View, &alert);
    node(16, NodeType::Text, &[text("Message")]);
    node(17, NodeType::Text, &[text("More")]);
    node(18, NodeType::Control, std::slice::from_ref(&button));
    node(19, NodeType::Text, &[text("OK")]);
    node(20, NodeType::View, &alert);
    node(21, NodeType::View, &[prop(PropId::AlertPart, "message")]);
    node(22, NodeType::Text, &[text("Message")]);
    node(23, NodeType::View, &[prop(PropId::AlertPart, "actions")]);
    node(24, NodeType::Control, std::slice::from_ref(&button));
    node(25, NodeType::Text, &[text("OK")]);
    node(
        26,
        NodeType::View,
        &[
            prop(PropId::Popover, "auto"),
            prop(PropId::AccessibilityRole, "menu"),
        ],
    );
    node(27, NodeType::Text, &[text("Item")]);
    node(
        28,
        NodeType::View,
        &[
            prop(PropId::Popover, "auto"),
            (PropId::DefaultSurface, PropValue::Bool(true)),
        ],
    );
    node(29, NodeType::Text, &[text("Content")]);
    node(30, NodeType::View, &[prop(PropId::SemanticTag, "dialog")]);
    node(31, NodeType::Text, &[text("Dialog")]);
    node(32, NodeType::TextInput, &[]);
    node(33, NodeType::Control, std::slice::from_ref(&button));
    node(34, NodeType::Text, &[text("Button")]);
    node(
        35,
        NodeType::View,
        &[(PropId::FontShorthand, PropValue::Bool(true))],
    );
    node(36, NodeType::Text, &[text("Named")]);
    node(37, NodeType::View, &[]);
    node(38, NodeType::Text, &[text("Bare")]);
    node(39, NodeType::View, &[]);
    node(40, NodeType::Text, &[text("Cleared")]);
    node(
        41,
        NodeType::View,
        &[
            prop(PropId::SemanticTag, "header"),
            prop(PropId::AccessibilityRole, "tablist"),
        ],
    );
    node(42, NodeType::Control, &tab);
    node(43, NodeType::Text, &[text("Tab")]);
    node(
        44,
        NodeType::Control,
        &[button, (PropId::FontShorthand, PropValue::Bool(true))],
    );
    node(45, NodeType::Text, &[text("Styled")]);
    node(46, NodeType::View, &[]);
    node(
        47,
        NodeType::View,
        &[prop(PropId::AccessibilityRole, "status")],
    );
    node(48, NodeType::Text, &[text("Updating")]);
    node(49, NodeType::Control, &[prop(PropId::Type, "button")]);
    node(50, NodeType::Text, &[text("Done")]);
    node(
        51,
        NodeType::View,
        &[
            prop(PropId::SemanticTag, "header"),
            prop(PropId::Popover, "auto"),
            (PropId::DefaultSurface, PropValue::Bool(true)),
        ],
    );
    node(
        52,
        NodeType::View,
        &[(PropId::FontShorthand, PropValue::Bool(true))],
    );
    node(53, NodeType::TextInput, &[]);
    node(54, NodeType::Text, &[text("Kept")]);
    node(
        55,
        NodeType::View,
        &[
            prop(PropId::AccessibilityRole, "tablist"),
            prop(PropId::Popover, "auto"),
            (PropId::DefaultSurface, PropValue::Bool(true)),
        ],
    );
    node(56, NodeType::Control, &tab);
    node(
        57,
        NodeType::View,
        &[
            prop(PropId::SemanticTag, "header"),
            prop(PropId::AccessibilityRole, "radiogroup"),
            prop(PropId::Popover, "auto"),
            (PropId::DefaultSurface, PropValue::Bool(true)),
        ],
    );
    node(
        58,
        NodeType::Control,
        &[
            prop(PropId::Type, "button"),
            prop(PropId::AccessibilityRole, "radio"),
        ],
    );
    let headline = [
        (StyleId::FontStyle, "normal"),
        (StyleId::FontSize, "-exact-headline"),
    ];
    ops.extend([
        style(
            1,
            &[
                (StyleId::TextColor, "#102030"),
                (StyleId::FontSize, "18px"),
                (StyleId::TextAlign, "right"),
            ],
            &[],
        ),
        style(16, &[], &[StyleId::TextColor]),
        style(24, &[(StyleId::TextColor, "#405060")], &[]),
        style(28, &[], &[StyleId::TextColor]),
        stored(30, StyleId::BackgroundColor, "#708090"),
        style(35, &headline, &[]),
        style(37, &[(StyleId::FontSize, "-exact-headline")], &[]),
        style(
            39,
            &[],
            &[StyleId::TextColor, StyleId::FontWeight, StyleId::LineHeight],
        ),
        style(41, &[], &[StyleId::BackgroundColor]),
        style(44, &headline, &[]),
        style(52, &headline, &[]),
    ]);
    let mut k = kernel(
        ops,
        &[
            (
                1,
                vec![2, 10, 15, 20, 26, 28, 30, 32, 33, 35, 37, 39, 44, 46],
            ),
            (2, vec![3, 5, 41, 51, 55, 57]),
            (3, vec![4]),
            (5, vec![6, 8]),
            (6, vec![7]),
            (8, vec![9]),
            (10, vec![11, 13]),
            (11, vec![12]),
            (13, vec![14]),
            (15, vec![16, 17, 18]),
            (18, vec![19]),
            (20, vec![21, 23, 53, 54]),
            (21, vec![22]),
            (23, vec![24]),
            (24, vec![25]),
            (26, vec![27]),
            (28, vec![29]),
            (30, vec![31]),
            (33, vec![34]),
            (35, vec![36]),
            (37, vec![38]),
            (39, vec![40]),
            (41, vec![42]),
            (42, vec![43]),
            (44, vec![45]),
            (46, vec![47, 49, 52]),
            (47, vec![48]),
            (49, vec![50]),
            (55, vec![56]),
            (57, vec![58]),
        ],
    );
    // Readout 47, button 49 and named style 52 are items of the bar that covers box 46
    let mut env = k.env();
    env.bar_item_font = Some(ControlFont {
        family: "system-ui".into(),
        family_id: 0,
        size: 17.0,
        weight: 300,
        style: FontStyle::Normal,
    });
    k.set_env(env).unwrap();
    k.set_host_cover(46, Some(HostCover::Bar)).unwrap();
    for item in [47, 49, 52] {
        k.set_host_block(
            item,
            Some(HostBlock {
                tactic: Default::default(),
                width: BlockAxis::AtMost(300.0),
                height: BlockAxis::AtMost(44.0),
            }),
        )
        .unwrap();
        k.set_bar_item(item, true).unwrap();
    }
    k
}

/// Kernels whose one kind of candidate prop is a role (a segmented
/// control), a popover (a raised one, in a right-to-left document), or a tag
/// (a dialog), and a menu, whose popover is the Mac's one candidate: a style
/// read still asks each of their starts.
fn lone_candidates() -> [Kernel; 4] {
    let mut roles = vec![];
    node(&mut roles, 1, NodeType::View, &[]);
    node(
        &mut roles,
        2,
        NodeType::View,
        &[prop(PropId::AccessibilityRole, "radiogroup")],
    );
    node(
        &mut roles,
        3,
        NodeType::Control,
        &[
            prop(PropId::Type, "button"),
            prop(PropId::AccessibilityRole, "radio"),
        ],
    );
    let mut popover = vec![];
    node(&mut popover, 1, NodeType::View, &[]);
    node(
        &mut popover,
        2,
        NodeType::View,
        &[
            prop(PropId::Popover, "auto"),
            (PropId::DefaultSurface, PropValue::Bool(true)),
        ],
    );
    node(&mut popover, 3, NodeType::Text, &[text("Content")]);
    let mut menu = vec![];
    node(&mut menu, 1, NodeType::View, &[]);
    node(
        &mut menu,
        2,
        NodeType::View,
        &[
            prop(PropId::Popover, "auto"),
            prop(PropId::AccessibilityRole, "menu"),
        ],
    );
    let mut tag = vec![];
    node(&mut tag, 1, NodeType::View, &[]);
    node(
        &mut tag,
        2,
        NodeType::View,
        &[prop(PropId::SemanticTag, "dialog")],
    );
    [
        kernel(roles, &[(1, vec![2]), (2, vec![3])]),
        right_to_left(kernel(popover, &[(1, vec![2]), (2, vec![3])])),
        kernel(menu, &[(1, vec![2])]),
        kernel(tag, &[(1, vec![2])]),
    ]
}

fn node(ops: &mut Vec<Op>, id: ViewId, node_type: NodeType, props: &[(PropId, PropValue)]) {
    ops.push(Op::CreateView { id, node_type });
    for (prop, value) in props {
        ops.push(Op::SetProp {
            id,
            prop: *prop,
            value: value.clone(),
        });
    }
}

fn prop(prop: PropId, value: &str) -> (PropId, PropValue) {
    (prop, PropValue::Str(value.into()))
}

fn text(value: &str) -> (PropId, PropValue) {
    prop(PropId::Text, value)
}

/// The rows' values from their CSS text, and `clears` written without a value
fn style(id: ViewId, rows: &[(StyleId, &str)], clears: &[StyleId]) -> Op {
    let mut patch = StyleProps::default();
    for (row, value) in rows {
        patch
            .set_dynamic(*row, &StyleValue::Text((*value).into()))
            .unwrap();
    }
    patch.written = patch.mask;
    for row in clears {
        patch.written.set(*row);
    }
    Op::SetStyle {
        id,
        patch: Box::new(patch),
    }
}

/// The kernel with its document's fallback direction set right to left
fn right_to_left(mut k: Kernel) -> Kernel {
    k.apply_document(1, 2, &[], Some(("ar", Direction::Rtl)))
        .unwrap();
    k
}

/// One row set without the mark that the author wrote it
fn stored(id: ViewId, row: StyleId, value: &str) -> Op {
    let mut patch = StyleProps::default();
    patch
        .set_dynamic(row, &StyleValue::Text(value.into()))
        .unwrap();
    patch.written = StyleMask::EMPTY;
    Op::SetStyle {
        id,
        patch: Box::new(patch),
    }
}

/// A kernel of `ops` with `children` set and root 1 attached
fn kernel(mut ops: Vec<Op>, children: &[(ViewId, Vec<ViewId>)]) -> Kernel {
    for (parent, children) in children {
        ops.push(Op::SetChildren {
            id: *parent,
            children: children.clone(),
        });
    }
    ops.push(Op::AttachRoot { id: 1 });
    let mut k = Kernel::with_monospace();
    k.apply(0, 1, &ops).unwrap();
    k
}

#[test]
fn each_style_read_answers_as_the_cascade_in_every_column() {
    for column in [
        Column::Neutral,
        Column::Mac,
        Column::Ios,
        Column::Material,
        Column::Terminal,
        Column::Web,
    ] {
        metrics::set_column(column);
        let k = tree();
        let computed = |id: ViewId, rows: StyleMask| k.node(id).unwrap().computed_style(rows);
        let root = computed(1, StyleMask::ALL);
        let initial = StyleProps::default();
        let row = |id: ViewId, row: StyleId| computed(id, StyleMask::of(row));
        // What each start gives where its column shows it, and only there
        let neutral = column == Column::Neutral;
        assert_eq!(
            row(4, StyleId::TextColor).text_color != root.text_color,
            neutral,
            "{column:?}: a route header's colour reaches its title"
        );
        assert_eq!(
            row(10, StyleId::BorderRadiusTopLeft).get(StyleId::BorderRadiusTopLeft)
                != initial.get(StyleId::BorderRadiusTopLeft),
            neutral,
            "{column:?}: a segmented control rounds its track"
        );
        assert_eq!(
            row(17, StyleId::TextAlign).text_align != root.text_align,
            neutral,
            "{column:?}: an alert aligns its text to the start"
        );
        assert_eq!(
            row(26, StyleId::PaddingTop).get(StyleId::PaddingTop)
                != initial.get(StyleId::PaddingTop),
            column == Column::Mac,
            "{column:?}: a menu keeps the Mac's inset"
        );
        let size = |id| row(id, StyleId::FontSize).font_size;
        assert_eq!(
            (size(48), size(50), root.font_size),
            (17.0, 17.0, 18.0),
            "{column:?}: a readout and a button the bar hosts take the bar's size"
        );
        let set = |id: ViewId, at: StyleId| row(id, at).mask.has(at);
        assert_eq!(
            (set(17, StyleId::MarginBottom), set(28, StyleId::PaddingTop)),
            (neutral, false),
            "{column:?}: an alert's last message keeps its gap above the buttons, and a raised popover takes no menu's inset"
        );
        let own = |id: ViewId| {
            k.node(id)
                .unwrap()
                .effective_style()
                .mask
                .has(StyleId::TextColor)
        };
        assert_eq!(
            (own(17), own(22)),
            (neutral, neutral),
            "{column:?}: an alert's message holds its colour among its own rows, before any inherit, beside box rows or alone"
        );
        assert_eq!(
            row(33, StyleId::TextAlign).text_align,
            TextAlign::Center,
            "{column:?}: a button centres its text"
        );
        let weight = |id| row(id, StyleId::FontWeight).font_weight;
        let color = |id| row(id, StyleId::TextColor).text_color;
        if neutral {
            assert_eq!(
                (weight(49), weight(33) != 300),
                (weight(33), true),
                "a button the bar hosts keeps a button's weight over the bar's 300"
            );
            assert!(
                !row(26, StyleId::OverflowX).mask.has(StyleId::OverflowX),
                "a menu takes no overflow from a popover's start"
            );
        }
        assert_eq!(
            row(5, StyleId::BorderStyleTop).get(StyleId::BorderStyleTop)
                != initial.get(StyleId::BorderStyleTop),
            neutral,
            "{column:?}: a tab bar draws its top edge"
        );
        assert_eq!(
            (weight(52), weight(35) != 300),
            (weight(35), true),
            "{column:?}: a style the author names beats the bar's 300"
        );
        assert_eq!(
            (color(52), color(47) != root.text_color),
            (color(47), true),
            "{column:?}: a named style the bar hosts still takes the bar's colour"
        );
        assert_eq!(
            (weight(44), weight(35) != weight(33)),
            (weight(35), true),
            "{column:?}: a style the author names beats a button's own"
        );
        assert_eq!(
            row(44, StyleId::TextAlign).text_align,
            TextAlign::Center,
            "{column:?}: a button that names a style still centres its text"
        );
        if neutral {
            let background = |id| row(id, StyleId::BackgroundColor).background_color;
            assert_ne!(background(28), background(3), "a raised popover's surface");
            assert_eq!(
                (
                    background(51),
                    row(51, StyleId::OverflowX).mask.has(StyleId::OverflowX)
                ),
                (background(3), true),
                "a header that is also a popover takes the header's background and the popover's overflow"
            );
            assert_eq!(
                (
                    background(55),
                    background(5) != background(28),
                    row(55, StyleId::OverflowX).mask.has(StyleId::OverflowX)
                ),
                (background(5), true, true),
                "a tab bar that is also a popover takes the tab bar's background and the popover's overflow"
            );
            let edges = |id| {
                (
                    row(id, StyleId::BorderStyleBottom).border_style_bottom,
                    row(id, StyleId::BorderStyleTop).border_style_top,
                )
            };
            assert_eq!(
                edges(41),
                (edges(3).0, edges(5).1),
                "a header that is also a tablist keeps the header's bottom edge and the tab bar's top edge"
            );
            let same_corners = |a, b| {
                row(a, StyleId::BorderRadiusTopLeft).get(StyleId::BorderRadiusTopLeft)
                    == row(b, StyleId::BorderRadiusTopLeft).get(StyleId::BorderRadiusTopLeft)
            };
            assert_eq!(
                (
                    background(57),
                    same_corners(57, 10),
                    same_corners(10, 28),
                    row(57, StyleId::OverflowX).mask.has(StyleId::OverflowX)
                ),
                (background(3), true, false, true),
                "a header that is also a segmented control and a popover takes the header's background, the track's corners and the popover's overflow"
            );
            assert_ne!(color(54), color(32), "an alert's text and a field's");
            assert_eq!(
                color(53),
                color(54),
                "a field in an alert takes the alert's colour over a field's"
            );
        }
        let source = |id: ViewId, row: StyleId| {
            let arena = k.arena();
            arena
                .inherited_source(arena.slot_of(id).unwrap(), row)
                .map(|slot| arena.local_id(slot))
        };
        assert_eq!(
            (
                source(4, StyleId::TextColor),
                source(38, StyleId::TextColor),
                source(28, StyleId::TextColor),
                source(30, StyleId::BackgroundColor),
                source(31, StyleId::BackgroundColor),
                source(48, StyleId::FontSize),
            ),
            (
                (!neutral).then_some(1),
                Some(1),
                Some(1),
                Some(30),
                None,
                None
            ),
            "{column:?}: a title's colour comes from the header's start where one shows, bare text's from the root, and so does a popover's that clears its start's; a dialog's stored background comes from the dialog and its child's from no ancestor, and a hosted readout's size from the bar's start"
        );
        let [roles, popover, menu, tag] = lone_candidates();
        let lone = |k: &Kernel, row: StyleId| {
            k.node(2)
                .unwrap()
                .computed_style(StyleMask::of(row))
                .get(row)
                != initial.get(row)
        };
        assert_eq!(
            (
                lone(&roles, StyleId::BorderRadiusTopLeft),
                lone(&popover, StyleId::BackgroundColor),
                lone(&menu, StyleId::PaddingTop),
                lone(&tag, StyleId::OverflowX),
            ),
            (
                neutral,
                neutral,
                column == Column::Mac,
                neutral || column == Column::Material
            ),
            "{column:?}: a segmented control, a raised popover and a dialog where the arena holds one kind of candidate prop, and a menu whose popover is the Mac's (Material also styles a plain dialog)"
        );
        for (k, last) in [
            (&k, LAST),
            (&roles, 3),
            (&popover, 3),
            (&menu, 2),
            (&tag, 2),
        ] {
            agrees_with_the_cascade(k, last, column);
        }
    }
}

/// Each row of each view answers the same read alone and through
/// `computed_source`, and an inherited row the same read with every row.
fn agrees_with_the_cascade(k: &Kernel, last: ViewId, column: Column) {
    let arena = k.arena();
    for id in 1..=last {
        let node = k.node(id).unwrap();
        let slot = arena.slot_of(id).unwrap();
        let every = node.computed_style(StyleMask::ALL);
        for row in StyleId::ALL {
            let one = node.computed_style(StyleMask::of(row));
            let source = arena.computed_source(slot, row);
            let at = format!("{column:?}: view {id}'s {row:?}");
            assert_eq!(source.get(row), one.get(row), "{at}");
            assert_eq!(source.mask.has(row), one.mask.has(row), "{at}");
            if row.inherited() {
                assert_eq!(every.get(row), one.get(row), "{at}, read with every row");
                assert_eq!(
                    every.mask.has(row),
                    one.mask.has(row),
                    "{at}, read with every row"
                );
            }
        }
    }
}
