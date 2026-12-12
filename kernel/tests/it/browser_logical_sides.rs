//! CSS's logical inline sides of `padding` and `margin` (LLP 1001 §1)
//! against literal Chrome: the pair's left and right rows hold the inline
//! start and end, and the node's own `direction` places them.
//!
//! Chrome 159.0.8154.6, 2026-12-05, by the method of `browser_cases.rs`:
//! fixtures/browser_logical_sides.html is the page, and each line of its
//! .tsv a case's name and direction, the root's declarations, its nodes
//! (`id>parent>declarations`, joined by ` & `) and each node's border box
//! relative to the root's (`id=x,y,w,h`).
use crate::browser_cases::{css_rows, lay_out_with, mismatches, props, Rows};
use exact_kernel::{
    Env, HostCover, InlineSides, Kernel, NodeType, Offer, Op, PropId, StyleId, StyleMask,
    StyleProps,
};

/// `case`'s nodes, a fixture's third field.
fn nodes(field: &str) -> Vec<(u32, u32, Rows)> {
    field
        .split(" & ")
        .map(|node| {
            let part: Vec<_> = node.splitn(3, '>').collect();
            let rows = css_rows(part[2]);
            (part[0].parse().unwrap(), part[1].parse().unwrap(), rows)
        })
        .collect()
}

#[test]
fn logical_inline_sides_land_where_chrome_puts_them() {
    let mut wrong = Vec::new();
    for line in include_str!("fixtures/browser_logical_sides.tsv").lines() {
        let field: Vec<_> = line.split('\t').collect();
        // Chrome's `flow-root` outer box is the kernel's root `block`.
        let root = field[1].replace("flow-root", "block");
        let k = lay_out_with(props(&css_rows(&root)), nodes(field[2]), &[], &[]);
        // Chrome's boxes are from the outer box's, which right to left
        // stands at the right of the kernel's 800px offer.
        let origin = k.node(1).unwrap().frame;
        let expected: Vec<(u32, [f32; 4])> = field[3]
            .split(' ')
            .map(|b| {
                let (id, rect) = b.split_once('=').unwrap();
                let r: Vec<f32> = rect.split(',').map(|v| v.parse().unwrap()).collect();
                (
                    id.parse().unwrap(),
                    [origin.x + r[0], origin.y + r[1], r[2], r[3]],
                )
            })
            .collect();
        wrong.extend(mismatches(field[0], &k, &expected));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// An ancestor's `direction` changed at run time moves a logical side: no
/// row of the box that wrote it is written again.
#[test]
fn an_ancestors_direction_moves_a_logical_side_without_rewriting_a_row() {
    let nodes = vec![
        (2, 1, css_rows("height:30px")),
        (
            3,
            2,
            css_rows("padding-inline-start:8px;margin-inline-end:20px;height:10px"),
        ),
        (4, 3, css_rows("height:10px")),
    ];
    let mut k = lay_out_with(props(&css_rows("direction:ltr")), nodes, &[], &[]);
    let frame = |k: &Kernel, id| {
        let f = k.node(id).unwrap().frame;
        [f.x, f.y, f.width, f.height]
    };
    assert_eq!(frame(&k, 3), [0.0, 0.0, 780.0, 10.0]);
    assert_eq!(frame(&k, 4), [8.0, 0.0, 772.0, 10.0]);
    let written: StyleProps = k.node(3).unwrap().style.clone();
    assert_eq!(written.rare.padding_inline_sides, InlineSides::Logical);
    assert_eq!(written.rare.margin_inline_sides, InlineSides::Logical);
    let rtl = props(&css_rows("direction:rtl"));
    let receipt = k.apply(
        0,
        2,
        &[Op::SetStyle {
            id: 1,
            patch: Box::new(rtl),
        }],
    );
    receipt.unwrap();
    k.compute_layout(1, Offer::definite(800.0, 600.0)).unwrap();
    assert_eq!(frame(&k, 3), [20.0, 0.0, 780.0, 10.0]);
    assert_eq!(frame(&k, 4), [20.0, 0.0, 772.0, 10.0]);
    assert!(*k.node(3).unwrap().style == written, "node 3's rows moved");
    // And a box that wrote its sides physically keeps them where they are.
    let k = lay_out_with(
        props(&css_rows("direction:rtl")),
        vec![
            (
                2,
                1,
                css_rows("padding-left:8px;margin-right:20px;height:10px"),
            ),
            (3, 2, css_rows("height:10px")),
        ],
        &[],
        &[],
    );
    assert_eq!(frame(&k, 2), [0.0, 0.0, 780.0, 10.0]);
    assert_eq!(frame(&k, 3), [8.0, 0.0, 772.0, 10.0]);
}

/// A host cover adds to a logical pair's sides where layout placed them (LLP
/// 1123 D3): right to left, the shorthand's left inset beside a logical start
/// stays on the left and takes the left cover there, as its physical twin does.
#[test]
fn a_cover_adds_to_a_logical_pairs_sides_where_layout_placed_them() {
    let read = |css: &str| {
        let nodes = vec![(2, 1, css_rows(css)), (3, 2, css_rows("height:10px"))];
        let mut k = lay_out_with(props(&css_rows("direction:rtl")), nodes, &[], &[]);
        k.set_env(Env::new(0.0, 0.0, 0.0, 20.0)).unwrap();
        let cover = HostCover::Edges([0.0, 0.0, 0.0, 30.0]);
        k.set_host_cover(2, Some(cover)).unwrap();
        k.compute_layout(1, Offer::definite(800.0, 600.0)).unwrap();
        let inner = k.node(3).unwrap().frame;
        let key = k.node(2).unwrap().key;
        (k.resolved_padding(key).unwrap(), [inner.x, inner.width])
    };
    let logical = read("padding:0 env(safe-area-inset-left);padding-inline-start:8px");
    // The author's 20 on the left plus the cover's 30 on the left, and 8 on the right
    assert_eq!(logical, ((20.0, 0.0, 8.0, 0.0), [50.0, 742.0]));
    assert_eq!(
        logical,
        read("padding:0 env(safe-area-inset-left);padding-right:8px")
    );
}

/// The UA sheet's sides (HTML §15.3.3, §15.3.7) yield to a side its author
/// sets, a logical one where its direction places it: right to left, a
/// list's start padding is its right. A side its author clears (`unset`,
/// `written: true`) resolves to 0 (CSS Cascading 4 §7.3.3), while an
/// unauthored clear (`written: false`) restores the sheet's value.
#[test]
fn a_user_agent_side_yields_to_a_set_side_where_its_direction_places_it() {
    // Node 2, a `tag` with `css` and the row `cleared`, under a flex column
    // of `direction`: a `p` reading "First", or a list holding node 3. Node
    // 2's top, and node 3's inset from the list's left and right.
    let lay_out = |direction: &str, tag: &str, css: &str, cleared: Option<(StyleId, bool)>| {
        let list = tag != "p";
        let mut ops = Vec::new();
        let root = format!("direction:{direction};display:flex;flex-direction:column");
        let rows = [(1, root.as_str()), (2, css), (3, "height:10px")];
        for (id, rows) in &rows[..if list { 3 } else { 2 }] {
            let node_type = match (id, list) {
                (2, false) => NodeType::Text,
                _ => NodeType::View,
            };
            ops.push(Op::CreateView { id: *id, node_type });
            let patch = Box::new(props(&css_rows(rows)));
            ops.push(Op::SetStyle { id: *id, patch });
        }
        ops.push(Op::SetProp {
            id: 2,
            prop: PropId::SemanticTag,
            value: tag.into(),
        });
        if !list {
            ops.push(Op::SetProp {
                id: 2,
                prop: PropId::Text,
                value: "First".into(),
            });
        }
        if let Some((row, written)) = cleared {
            let mask = StyleMask::of(row);
            ops.push(Op::ClearStyle {
                id: 2,
                mask,
                written,
            });
        }
        ops.push(Op::SetChildren {
            id: 1,
            children: vec![2],
        });
        if list {
            ops.push(Op::SetChildren {
                id: 2,
                children: vec![3],
            });
        }
        ops.push(Op::AttachRoot { id: 1 });
        let mut k = crate::support::reader::kernel();
        k.apply(0, 1, &ops).unwrap();
        k.compute_layout(1, Offer::definite(800.0, 600.0)).unwrap();
        let outer = k.node(2).unwrap().frame;
        let indent = list.then(|| {
            let item = k.node(3).unwrap().frame;
            [
                item.x - outer.x,
                outer.x + outer.width - item.x - item.width,
            ]
        });
        (outer.y, indent)
    };
    // A paragraph's 1em top margin yields to an authored clear (`unset`),
    // while an unauthored clear restores the UA margin.
    assert_eq!(lay_out("ltr", "p", "", None).0, 16.0);
    assert_eq!(
        lay_out("ltr", "p", "", Some((StyleId::MarginTop, true))).0,
        0.0
    );
    assert_eq!(
        lay_out("ltr", "p", "", Some((StyleId::MarginTop, false))).0,
        16.0
    );
    let indent = |direction, css, cleared| lay_out(direction, "ul", css, cleared).1.unwrap();
    assert_eq!(indent("rtl", "", None), [0.0, 40.0]);
    let (start, end) = ("padding-inline-start:12px", "padding-inline-end:12px");
    assert_eq!(indent("rtl", start, None), [0.0, 12.0]);
    assert_eq!(indent("ltr", start, None), [12.0, 0.0]);
    assert_eq!(indent("rtl", end, None), [12.0, 40.0]);
    assert_eq!(indent("ltr", end, None), [40.0, 12.0]);
    let logical = "padding-inline-start:0px";
    let cleared = indent("rtl", logical, Some((StyleId::PaddingLeft, true)));
    assert_eq!(cleared, [0.0, 0.0]);
    assert_eq!(
        cleared,
        indent("rtl", "", Some((StyleId::PaddingRight, true)))
    );
    assert_eq!(
        indent("rtl", logical, Some((StyleId::PaddingLeft, false))),
        [0.0, 40.0]
    );
}

#[test]
fn inset_inline_sides_follow_direction_across_position_modes() {
    let nodes = vec![
        // 2: absolute start 10px in 400px CB
        (
            2,
            1,
            css_rows("position:absolute;top:0px;inset-inline-start:10px;width:40px;height:20px"),
        ),
        // 3: absolute end 15px
        (
            3,
            1,
            css_rows("position:absolute;top:20px;inset-inline-end:15px;width:40px;height:20px"),
        ),
        // 4: absolute shorthand 2-value stretching width
        (
            4,
            1,
            css_rows("position:absolute;top:40px;inset-inline:10px 30px;height:20px"),
        ),
        // 5: absolute shorthand 1-value with negative & percentage
        (
            5,
            1,
            css_rows("position:absolute;top:60px;inset-inline-start:10%;width:40px;height:20px"),
        ),
        // 6: own direction overrides containing block direction (CSS Logical Properties 1 §4.3)
        (
            6,
            1,
            css_rows("direction:ltr;position:absolute;top:80px;inset-inline-start:10px;width:40px;height:20px"),
        ),
        // 7: symmetric `inset` overridden by `inset-inline-start`
        (
            7,
            1,
            css_rows("position:absolute;inset:0px;inset-inline-start:25px;height:20px"),
        ),
        // 8: relative inset-inline-start (moves +12 LTR, -12 RTL from static position)
        (
            8,
            1,
            css_rows("position:relative;inset-inline-start:12px;width:40px;height:20px"),
        ),
        // 9: negative inset-inline-end
        (
            9,
            1,
            css_rows("position:absolute;top:100px;inset-inline-end:-8px;width:40px;height:20px"),
        ),
        // 10: fixed inset-inline-start
        (
            10,
            1,
            css_rows("position:fixed;top:0px;inset-inline-start:14px;width:40px;height:20px"),
        ),
        // 11: top-layer popover inset-inline-start (`viewport_origin` in `block_placement`)
        (
            11,
            1,
            css_rows("top:0px;inset-inline-start:14px;width:40px;height:20px"),
        ),
    ];
    let mut k = lay_out_with(
        props(&css_rows(
            "direction:ltr;position:relative;width:400px;height:200px",
        )),
        nodes,
        &[],
        &[],
    );
    k.apply(
        0,
        2,
        &[Op::SetProp {
            id: 11,
            prop: PropId::Popover,
            value: "auto".into(),
        }],
    )
    .unwrap();
    k.compute_layout(1, Offer::definite(800.0, 600.0)).unwrap();
    let rel = |k: &Kernel, id| {
        let o = k.node(1).unwrap().frame;
        let f = k.node(id).unwrap().frame;
        [f.x - o.x, f.width]
    };
    assert_eq!(rel(&k, 2), [10.0, 40.0]);
    assert_eq!(rel(&k, 3), [345.0, 40.0]);
    assert_eq!(rel(&k, 4), [10.0, 360.0]);
    assert_eq!(rel(&k, 5), [40.0, 40.0]);
    assert_eq!(rel(&k, 6), [10.0, 40.0]);
    assert_eq!(rel(&k, 7), [25.0, 375.0]);
    assert_eq!(rel(&k, 8), [12.0, 40.0]);
    assert_eq!(rel(&k, 9), [368.0, 40.0]);
    assert_eq!(k.node(10).unwrap().frame.x, 14.0);
    assert_eq!(k.viewport_origin(11, (800.0, 600.0)), Some((14.0, 0.0)));
    assert_eq!(
        k.node(2).unwrap().style.rare.inset_inline_sides,
        InlineSides::Logical
    );

    // Flip ancestor `direction` to `rtl` without rewriting any child row!
    let written = k.node(2).unwrap().style.clone();
    k.apply(
        0,
        3,
        &[Op::SetStyle {
            id: 1,
            patch: Box::new(props(&css_rows("direction:rtl"))),
        }],
    )
    .unwrap();
    k.compute_layout(1, Offer::definite(800.0, 600.0)).unwrap();
    assert_eq!(rel(&k, 2), [350.0, 40.0]);
    assert_eq!(rel(&k, 3), [15.0, 40.0]);
    assert_eq!(rel(&k, 4), [30.0, 360.0]);
    assert_eq!(rel(&k, 5), [320.0, 40.0]);
    assert_eq!(rel(&k, 6), [10.0, 40.0], "own direction:ltr stays on left");
    assert_eq!(rel(&k, 7), [0.0, 375.0]);
    assert_eq!(rel(&k, 8), [348.0, 40.0]);
    assert_eq!(rel(&k, 9), [-8.0, 40.0]);
    assert_eq!(k.node(10).unwrap().frame.x, 746.0);
    assert_eq!(k.viewport_origin(11, (800.0, 600.0)), Some((746.0, 0.0)));
    assert!(*k.node(2).unwrap().style == written);

    // Sticky inset-inline-start maps to left under LTR and right under RTL.
    let sticky_insets = |dir: &str| {
        let k = lay_out_with(
            props(&css_rows(&format!(
                "direction:{dir};overflow:scroll;width:200px;height:60px"
            ))),
            vec![
                (2, 1, css_rows("width:600px;height:40px")),
                (
                    3,
                    2,
                    css_rows("position:sticky;inset-inline-start:12px;width:40px;height:40px"),
                ),
            ],
            &[],
            &[],
        );
        k.sticky_constraint(k.node(3).unwrap().key).unwrap().insets
    };
    assert_eq!(sticky_insets("ltr"), [None, None, None, Some(12.0)]);
    assert_eq!(sticky_insets("rtl"), [None, Some(12.0), None, None]);
}
