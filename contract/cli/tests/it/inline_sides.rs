//! CSS's logical inline sides of `padding` and `margin` (LLP 1001 §1): a
//! node writes a pair's left and right physically or logically, and its own
//! `direction` places a logical one.

use crate::source::{boxed, NoData};
use exact_kernel::{Kernel, Offer};
use exact_runner::Runner;

const STYLES: &str = "style Left\n  padding-left=4\nstyle Start\n  padding-inline-start=8\nstyle Even\n  padding=4\nstyle Wide\n  padding-left=4\n  @media (min-width: 900px)\n    padding-inline-end=8\nstyle Hover\n  :hover\n    padding-inline-start=8\n";

fn app(attrs: &str) -> String {
    format!(
        "{STYLES}component App\n  state on = true\n  view\n    column {attrs}\n      text \"a\"\n"
    )
}

/// `src` laid out in 800 by 600, and each node's `[x, width]` by test id.
fn frames<const N: usize>(src: &str, ids: [&str; N]) -> [[f32; 2]; N] {
    let mut r = Runner::boot(
        contract::compile(src).unwrap(),
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let root = r.roots()[0];
    r.kernel_mut()
        .compute_layout(root, Offer::definite(800.0, 600.0))
        .unwrap();
    let k = r.kernel();
    ids.map(|id| {
        let f = k.node_by_key(k.find_by_test_id(id)[0]).unwrap().frame;
        [f.x, f.width]
    })
}

#[test]
fn a_logical_side_lowers_and_follows_the_direction() {
    let src = "component App\n  view\n    column direction=\"rtl\"\n      column padding-inline-start=8 margin-inline-end=20 testId=\"box\"\n        column height=10 testId=\"inner\"\n";
    // Right to left the end margin is on the left and the start padding on the right.
    assert_eq!(
        frames(src, ["box", "inner"]),
        [[20.0, 780.0], [20.0, 772.0]]
    );
}

/// A prop's argument that compares with `none` comes typed; a shorthand
/// splits it into its sides as it splits a literal.
#[test]
fn a_shorthand_splits_a_typed_argument_into_its_sides() {
    for (sides, value, x) in [
        ("padding-inline", "8px 16px", 16.0),
        ("padding", "0 16px 0 8px", 8.0),
    ] {
        let src = format!("component App\n  state opt: option<string> = none\n  view\n    column direction=\"rtl\"\n      Inset(pad=(opt == none ? \"{value}\" : \"2px\"))\n\ncomponent Inset\n  props\n    pad: string\n  view\n    column {sides}=pad\n      column height=10 testId=\"inner\"\n");
        assert_eq!(frames(&src, ["inner"]), [[x, 776.0]], "{sides}");
    }
}

#[test]
fn a_symmetric_shorthand_stands_beside_a_logical_side() {
    for attrs in [
        "padding-inline-start=8 padding-inline-end=(on ? 4 : none)",
        "padding-inline=\"8 16\" margin-inline=\"auto\" margin-inline-start=\"10%\"",
        "padding=4 padding-inline-start=12",
        "padding-inline-start=12 padding=\"4 6\"",
        "padding=\"4 6 8\" padding-inline-end=12",
        "class=Even padding-inline-start=12",
        "class=(on ? Even : Start)",
        "class=Start padding=4",
    ] {
        contract::compile(&app(attrs)).unwrap_or_else(|e| panic!("{attrs}: {e}"));
    }
}

#[test]
fn a_physical_side_beside_a_logical_one_is_refused_naming_both() {
    for (attrs, names, repair) in [
        (
            "padding-left=4 padding-inline-end=8",
            "`padding-left` and `padding-inline-end`",
            "write `padding-inline-start` for `padding-left`",
        ),
        (
            "padding-inline-start=8 padding=\"1 2 3 4\"",
            "`padding` and `padding-inline-start`",
            "write `padding-top`, `padding-bottom` and `padding-inline` for `padding`",
        ),
        (
            "margin-inline=\"4 8\" margin-right=2",
            "`margin-right` and `margin-inline`",
            "write `margin-inline-end` for `margin-right`",
        ),
        (
            "class=Left padding-inline-end=8",
            "`padding-left` and `padding-inline-end`",
            "",
        ),
        (
            "class=(on ? Left : Start)",
            "`padding-left` and `padding-inline-start`",
            "",
        ),
        ("class=Wide", "`padding-left` and `padding-inline-end`", ""),
    ] {
        let error = contract::compile(&app(attrs)).unwrap_err();
        assert_eq!(error.id, "lower-logical-sides", "{attrs}: {error}");
        assert!(error.message.starts_with(names), "{attrs}: {error}");
        assert!(error.message.contains(repair), "{attrs}: {error}");
    }
    // A state look lays out no side at all, and says so.
    let error = contract::compile(&app("class=Hover")).unwrap_err();
    assert!(error.message.contains("padding-inline-start"), "{error}");
}

#[test]
fn a_logical_side_that_reads_an_edge_is_refused() {
    // Past the texts the build spells whole, each part is read on its own.
    let many = format!(
        "`calc(env(safe-area-inset-left){})`",
        "${(on ? \" + 1px\" : \"\")}".repeat(7)
    );
    for value in [
        many.as_str(),
        "\"env(safe-area-inset-left)\"",
        "\"env(keyboard-inset-left)\"",
        "\"max(8px, var(--exact-safe-area-inset-right))\"",
        "`max(${8}px, var(--exact-layout-margins-inset-left))`",
        "\"var(--exact-viewport-segment-left-1-0, 4px)\"",
        "(on ? \"8px\" : \"env(-exact-readable-content-inset-right)\")",
        "`max(8px, ${(on ? \"env(safe-area-inset-left)\" : \"0px\")})`",
        "`env(safe-area-inset-${(on ? \"left\" : \"right\")})`",
        "(\"calc(env(safe-area-inset-left) + \" + (on ? \"4px)\" : \"8px)\"))",
        "(\"env(safe-area-\" + (on ? \"inset-left)\" : \"inset-right)\"))",
    ] {
        let attrs = format!("padding-inline-start={value}");
        let error = contract::compile(&app(&attrs)).unwrap_err();
        assert_eq!(error.id, "lower-logical-sides", "{value}: {error}");
        assert!(
            error.message.contains(
                "write it on the physical side it pads, `padding-left` or `padding-right`"
            ),
            "{value}: {error}"
        );
    }
}

#[test]
fn the_block_forms_and_motion_of_a_logical_side_stay_out() {
    for (attrs, says) in [
        (
            "padding-block=8",
            "write `padding-top` and `padding-bottom`",
        ),
        ("margin-block-start=8", "write `margin-top`"),
        ("inset-block-start=0", "write `top`"),
        ("inset-block=0", "write `top` and `bottom`"),
        ("inset-inline=\"8 16 4\"", "one or two values (start, end)"),
        (
            "inset-inline-start=8 transition=\"inset-inline-start 200ms\"",
            "inset-inline-start",
        ),
        (
            "padding-inline=\"8 16 4\"",
            "one or two values (start, end)",
        ),
        (
            "padding-inline-start=8 transition=\"padding-inline-start 200ms\"",
            "padding-inline-start",
        ),
    ] {
        let error = contract::compile(&app(attrs)).unwrap_err();
        assert!(error.message.contains(says), "{attrs}: {error}");
    }
    let keyframes = format!(
        "keyframes grow\n  from padding-inline-start=0\n  to padding-inline-start=8\n{}",
        app("animation=\"grow 1s\"")
    );
    let error = contract::compile(&keyframes).unwrap_err();
    assert!(error.message.contains("padding-inline-start"), "{error}");
}

/// What reads no edge, or reads the inline start or end, is a logical
/// side's like any length. A computed string is placed where CSS places
/// it, as a custom property's value is.
#[test]
fn a_logical_side_takes_a_length_that_names_no_edge() {
    for value in [
        "\"env(titlebar-area-width, 8px)\"",
        "\"env(keyboard-inset-width)\"",
        "\"env(keyboard-inset-height, 0px)\"",
        "\"max(8px, var(--exact-bar-inset-start))\"",
        "\"calc(env(viewport-segment-width 0 0) - 8px)\"",
        "`calc(${(on ? 8 : 4)}px + var(--exact-bar-inset-end))`",
    ] {
        let attrs = format!("padding-inline-start={value}");
        contract::compile(&app(&attrs)).unwrap_or_else(|e| panic!("{value}: {e}"));
    }
    let computed = "component App\n  state gutter = \"8px\"\n  view\n    column padding-inline-start=gutter\n      text \"a\"\n";
    contract::compile(computed).unwrap();
}

/// A prop's argument is read where the box that takes it writes a logical
/// side, whatever the argument's arms are typed as.
#[test]
fn a_logical_side_reads_the_arguments_of_its_props() {
    let source = |arg: &str| {
        format!("component App\n  state opt: option<string> = none\n  state on = true\n  view\n    column\n      Inset(pad={arg})\n\ncomponent Inset\n  props\n    pad: string\n  view\n    column padding-inline-start=pad\n      text \"a\"\n")
    };
    for arg in [
        "(opt == none ? \"env(safe-area-inset-left)\" : \"8px\")",
        "(on ? \"env(safe-area-inset-left)\" : \"8px\")",
    ] {
        let error = contract::compile(&source(arg)).unwrap_err();
        assert_eq!(error.id, "lower-logical-sides", "{arg}: {error}");
    }
    contract::compile(&source("(opt == none ? \"4px\" : \"8px\")")).unwrap();
}

/// A logical side that reads its own box's inset can move what it reads, as
/// its physical twin can, and is warned for alike (LLP 1123 D9).
#[test]
fn a_logical_side_that_moves_its_reader_is_warned_for_as_its_twin() {
    let lines = |rows: &str| {
        let source = format!("component App\n  state on = true\n  view\n    column height=844\n      column {rows}\n");
        let warned = crate::warnings::warned(&source).into_iter();
        let lines = warned.filter(|(id, _)| id == "lower-value-moves-reader");
        lines.map(|(_, line)| line).collect::<Vec<_>>()
    };
    let start = "\"var(--exact-layout-margins-inset-start)\"";
    let left = "--t=\"var(--exact-safe-area-inset-left)\"";
    let right = "--t=\"var(--exact-safe-area-inset-right)\"";
    let either = "direction=(on ? \"rtl\" : \"ltr\")";
    for (logical, physical, warns) in [
        (
            format!("margin-inline-start={start}"),
            format!("margin-left={start}"),
            true,
        ),
        (
            "margin-inline=\"var(--exact-layout-margins-inset-start) 0px\"".into(),
            format!("margin-left={start} margin-right=0"),
            true,
        ),
        (
            format!("direction=\"rtl\" margin-inline-end={start}"),
            format!("direction=\"rtl\" margin-left={start}"),
            false,
        ),
        (
            format!("direction=\"rtl\" {left} margin-inline-end=\"var(--t)\""),
            format!("direction=\"rtl\" {left} margin-left=\"var(--t)\""),
            true,
        ),
        (
            format!("direction=\"rtl\" {left} margin-inline-start=\"var(--t)\""),
            format!("direction=\"rtl\" {left} margin-right=\"var(--t)\""),
            false,
        ),
        (
            "margin-inline=\"auto\" width=\"var(--exact-safe-area-inset-left)\"".into(),
            "margin-left=\"auto\" margin-right=\"auto\" width=\"var(--exact-safe-area-inset-left)\"".into(),
            true,
        ),
        (
            format!("align-self=\"center\" padding-inline-start={start}"),
            format!("align-self=\"center\" padding-left={start}"),
            true,
        ),
        // Beside a logical margin, `margin`'s left and right are its start and end.
        (
            format!("direction=\"rtl\" {left} margin=\"0 var(--t)\" margin-inline-start=0"),
            format!("direction=\"rtl\" {left} margin=\"0 var(--t)\" margin-right=0"),
            true,
        ),
        (
            format!("direction=\"rtl\" {right} margin=\"0 var(--t)\" margin-inline-start=0"),
            format!("direction=\"rtl\" {right} margin=\"0 var(--t)\" margin-right=0"),
            false,
        ),
        // With the direction unknown, one `auto` side centres nothing; both do.
        (
            format!("{either} margin=\"0 auto\" margin-inline-start=0 width=\"var(--exact-safe-area-inset-left)\""),
            format!("{either} margin=\"0 auto\" margin-left=0 width=\"var(--exact-safe-area-inset-left)\""),
            false,
        ),
        (
            format!("{either} margin-inline=\"auto\" width=\"var(--exact-safe-area-inset-left)\""),
            format!("{either} margin=\"0 auto\" width=\"var(--exact-safe-area-inset-left)\""),
            true,
        ),
    ] {
        let twin = lines(&physical);
        assert_eq!(lines(&logical), twin, "{logical}");
        assert_eq!(!twin.is_empty(), warns, "{physical}: {twin:?}");
    }
}

/// `padding-inline` reads each of its values on its own side, so a later
/// side that replaces one leaves the other's read (LLP 1123 D9).
#[test]
fn a_logical_shorthands_reads_are_its_sides() {
    let observed = |rows: &str| {
        let source = format!("routes nav\n  home \"/\"\ncomponent App\n  view\n    main id=\"root\" navigationKey=`${{top(nav).id}}` width=\"100%\" height=\"100%\"\n      for e in stack(nav) key=e.id\n        column navigationKey=`${{e.id}}` navigationBar=\"transparent\" position=\"absolute\" inset=0\n          header\n            text \"Explore\" role=\"heading\" aria-level=1\n          scroll flex=1 min-height=0\n            column --t=\"var(--exact-safe-area-inset-top)\" {rows}\n");
        let warned = crate::warnings::warned(&source);
        warned
            .iter()
            .any(|(id, _)| id == "lower-safe-area-observed-max")
    };
    assert!(observed("padding-inline=\"var(--t) 0px\""));
    assert!(observed(
        "padding-inline=\"0px var(--t)\" padding-inline-start=0"
    ));
    assert!(!observed(
        "padding-inline=\"var(--t) 0px\" padding-inline-start=0"
    ));
}

/// A declaration that may be `none` after another that writes the same
/// side: CSS gives the side the earlier value where it is `none`, which a
/// node's one binding a side cannot carry, so it is refused beside a
/// logical side. The physical form builds as before.
#[test]
fn a_none_arm_over_an_earlier_side_is_refused_beside_a_logical_one() {
    for (attrs, names) in [
        (
            "padding=8 padding-inline-start=(on ? 16 : none)",
            "`padding-inline-start` may be `none` and comes after `padding`",
        ),
        (
            "padding-inline-start=12 padding=(on ? 8 : none)",
            "`padding` may be `none` and comes after `padding-inline-start`",
        ),
        (
            "class=Even margin-inline-start=4 padding-inline-end=(on ? 2 : none)",
            "`padding-inline-end` may be `none` and comes after `padding`",
        ),
    ] {
        let error = contract::compile(&app(attrs)).unwrap_err();
        assert_eq!(error.id, "lower-logical-sides", "{attrs}: {error}");
        assert!(error.message.starts_with(names), "{attrs}: {error}");
    }
    for attrs in [
        "padding=(on ? 8 : none) padding-inline-start=12",
        "padding=8 padding-left=(on ? 16 : none)",
        "padding=4 padding-inline-start=(on ? 16 : none) padding-inline=8",
        "padding=4 padding-inline=(on ? 16 : none) padding-inline-start=8 padding-inline-end=8",
    ] {
        contract::compile(&app(attrs)).unwrap_or_else(|e| panic!("{attrs}: {e}"));
    }
    // Overwriting only one of the two sides leaves the other side's optional fallback refused.
    let partial = contract::compile(&app(
        "padding=4 padding-inline=(on ? 16 : none) padding-inline-end=8",
    ))
    .unwrap_err();
    assert_eq!(partial.id, "lower-logical-sides", "{partial}");

    // Overwriting a class's padding with an optional logical side is accepted when a later
    // declaration on the node writes that side unconditionally, and refused otherwise.
    let conditional = "style A\n  padding=4\ncomponent App\n  state on = true\n  view\n    column class=(on ? A : none) padding-inline-start=(on ? 16 : none)\n      text \"a\"\n";
    let err = contract::compile(conditional).unwrap_err();
    assert_eq!(err.id, "lower-logical-sides", "{err}");
    let overwritten = "style A\n  padding=4\ncomponent App\n  state on = true\n  view\n    column class=(on ? A : none) padding-inline-start=(on ? 16 : none) padding-inline=8\n      text \"a\"\n";
    contract::compile(overwritten).unwrap();
}

#[test]
fn a_long_template_naming_an_edge_across_parts_is_still_refused() {
    let tail = "${(on ? \" + 1px\" : \"\")}";
    let six = tail.repeat(6);
    for value in [
        // More than 64 spellings with the edge split before six interpolations.
        format!("`calc(env(safe-area-inset-${{(on ? \"left\" : \"right\")}}){six})`"),
        // More than 64 spellings with six interpolations before the split edge.
        format!("`calc(1px{six} + env(safe-area-inset-${{(on ? \"left\" : \"right\")}}))`"),
        // More than 64 spellings entirely inside `env(...)`.
        "`calc(env(safe-area-inset-${(on ? \"l\" : \"r\")}${(on ? \"e\" : \"i\")}${(on ? \"f\" : \"g\")}${(on ? \"t\" : \"h\")}${(on ? \"\" : \"t\")}${(on ? \"\" : \" \")}${(on ? \"\" : \" \")}))`".into(),
    ] {
        let attrs = format!("padding-inline-start={value}");
        let err = contract::compile(&app(&attrs)).unwrap_err();
        assert_eq!(err.id, "lower-logical-sides", "{value}: {err}");
    }
    // Benign long templates past 64 spellings still compile.
    for value in [
        format!("`calc(1px{six}{tail})`"),
        format!("`calc(env(titlebar-area-${{(on ? \"width\" : \"height\")}}){six})`"),
    ] {
        let attrs = format!("padding-inline-start={value}");
        contract::compile(&app(&attrs)).unwrap_or_else(|e| panic!("{value}: {e}"));
    }
}

/// A row list's inline start and end are on its axis, so a logical side
/// of its padding takes what `padding-left` takes there: no percentage.
#[test]
fn a_row_lists_logical_padding_is_a_length() {
    for padding in [
        "padding-inline-start=\"10%\"",
        "padding-inline=\"4 10%\"",
        "padding-inline-end=(on ? \"8px\" : \"5%\")",
    ] {
        let source = format!("component App\n  state on = true\n  view\n    list virtualized=true display=\"flex\" height=100 {padding}\n      for n in range(10) key=n\n        view width=50\n");
        let error = contract::compile(&source).unwrap_err();
        assert_eq!(error.id, "lower-collection-flow", "{padding}: {error}");
    }
    // A logical side's `@media` row is held to it alike.
    for padding in ["padding-inline=\"4px 10%\"", "padding-inline-end=\"10%\""] {
        let source = format!("component App\n  view\n    list virtualized=true display=\"flex\" height=100\n      @media (min-width: 900px)\n        {padding}\n      for n in range(10) key=n\n        view width=50\n");
        let error = contract::compile(&source).unwrap_err();
        assert_eq!(error.id, "lower-collection-flow", "{padding}: {error}");
    }
    let source = "component App\n  view\n    list virtualized=true display=\"flex\" height=100 padding-inline=\"4 8\"\n      for n in range(10) key=n\n        view width=50\n";
    contract::compile(source).unwrap();
}

#[test]
fn inset_inline_lowers_refuses_mixes_and_follows_direction() {
    let src = "component App\n  view\n    column direction=\"rtl\" position=\"relative\" width=400 height=100 testId=\"stage\"\n      view position=\"absolute\" top=0 inset-inline-start=10 width=40 height=20 testId=\"start\"\n      view position=\"absolute\" top=20 inset-inline-end=15 width=40 height=20 testId=\"end\"\n      view position=\"absolute\" top=40 inset-inline=\"10 30\" height=20 testId=\"stretch\"\n      view position=\"relative\" inset-inline-start=12 width=40 height=20 testId=\"rel\"\n";
    let [stage, start, end, stretch, rel] =
        frames(src, ["stage", "start", "end", "stretch", "rel"]);
    assert_eq!(
        [start, end, stretch, rel].map(|[x, w]| [x - stage[0], w]),
        [[350.0, 40.0], [15.0, 40.0], [30.0, 360.0], [348.0, 40.0],]
    );
    // Symmetric `inset` stands beside logical inset sides.
    for attrs in [
        "position=\"absolute\" inset=0 inset-inline-start=12",
        "position=\"absolute\" inset=\"4 8\" inset-inline-end=16",
        "position=\"absolute\" inset=\"4 8 12\" inset-inline=\"2 6\"",
        "position=\"absolute\" inset-inline=\"10px auto\"",
        "position=\"absolute\" inset-inline-start=\"-8px\" inset-inline-end=(on ? \"10%\" : none)",
    ] {
        contract::compile(&app(attrs)).unwrap_or_else(|e| panic!("{attrs}: {e}"));
    }
    // Mixing physical `left`/`right` or asymmetric 4-value `inset` with logical inset is refused.
    for (attrs, names, repair) in [
        (
            "position=\"absolute\" left=4 inset-inline-end=8",
            "`left` and `inset-inline-end`",
            "write `inset-inline-start` for `left`",
        ),
        (
            "position=\"absolute\" right=4 inset-inline-start=8",
            "`right` and `inset-inline-start`",
            "write `inset-inline-end` for `right`",
        ),
        (
            "position=\"absolute\" inset-inline-start=8 inset=\"1 2 3 4\"",
            "`inset` and `inset-inline-start`",
            "write `top`, `bottom` and `inset-inline` for `inset`",
        ),
        (
            "position=\"absolute\" inset-inline=\"4 8\" right=2",
            "`right` and `inset-inline`",
            "write `inset-inline-end` for `right`",
        ),
    ] {
        let error = contract::compile(&app(attrs)).unwrap_err();
        assert_eq!(error.id, "lower-logical-sides", "{attrs}: {error}");
        assert!(error.message.starts_with(names), "{attrs}: {error}");
        assert!(error.message.contains(repair), "{attrs}: {error}");
    }
    // `none` after an earlier declaration writing the same inset side is refused.
    let error = contract::compile(&app(
        "position=\"absolute\" inset=0 inset-inline-start=(on ? 8 : none)",
    ))
    .unwrap_err();
    assert_eq!(error.id, "lower-logical-sides", "{error}");
    // Reading an edge's inset on a logical inset side is refused.
    let error = contract::compile(&app(
        "position=\"absolute\" inset-inline-start=\"env(safe-area-inset-left)\"",
    ))
    .unwrap_err();
    assert_eq!(error.id, "lower-logical-sides", "{error}");
    assert!(error.message.contains("`left` or `right`"), "{error}");
    // `anchor()` on logical inline inset sides is refused.
    let anchor_src = "component App\n  view\n    column\n      button \"Open\" popovertarget=\"p\"\n      view popover=\"auto\" id=\"p\" inset-inline-start=\"anchor(bottom)\"\n        text \"hi\"\n";
    let error = contract::compile(anchor_src).unwrap_err();
    assert_eq!(error.id, "lower-anchor-inset", "{error}");
    // Backdrop button sized by `inset-inline` + `top`/`bottom` passes `lower-zero-size`.
    let backdrop = "component App\n  action dismiss\n    let x = 1\n  view\n    column position=\"relative\" width=200 height=200\n      button press=dismiss position=\"absolute\" top=0 bottom=0 inset-inline=0\n";
    contract::compile(backdrop).unwrap();
}
