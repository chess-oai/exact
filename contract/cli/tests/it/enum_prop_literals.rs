//! A literal passed to an inline `enum<…>` prop lowers as that literal
//! written in its place, as it does through a `string` or a named `enum`
//! prop (docs/contract-grammar.md: "A named enum is interchangeable with an
//! inline `enum<…>` of the same members").

use crate::source::{boxed, NoData, Source};
use exact_kernel::{Kernel, StyleProps};
use exact_runner::Runner;

fn boot(src: &str) -> Runner<Source> {
    let plan = contract::compile(src).unwrap_or_else(|e| panic!("{e}"));
    let plan = contract::bake(plan, boxed(NoData)).unwrap();
    Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn style_of(r: &Runner<Source>, id: &str) -> StyleProps {
    let k = r.kernel();
    k.node_by_key(k.find_by_test_id(id)[0])
        .unwrap()
        .style
        .clone()
}

/// `T(p=value)` with `p` declared as `ty`, bound to `attr` on a box.
fn through(ty: &str, attr: &str, value: &str) -> String {
    format!(
        "enum Named\n  \"{value}\"\n  \"zz\"\ncomponent App\n  view\n    T(p=\"{value}\")\ncomponent T\n  props\n    p: {ty}\n  view\n    view testId=\"t\" {attr}=p width=100 height=50\n"
    )
}

fn inline(value: &str) -> String {
    format!("enum<\"{value}\", \"zz\">")
}

#[test]
fn a_box_shorthand_through_an_inline_enum_prop_splits_into_its_sides() {
    for (attr, value) in [
        ("padding", "4px 8px"),
        ("margin", "1px 2px 3px"),
        ("border-radius", "4px 8px"),
        ("gap", "4px 8px"),
    ] {
        let want = style_of(&boot(&through("string", attr, value)), "t");
        let named = style_of(&boot(&through("Named", attr, value)), "t");
        let got = style_of(&boot(&through(&inline(value), attr, value)), "t");
        assert_eq!(format!("{named:?}"), format!("{want:?}"), "{attr}: named");
        assert_eq!(format!("{got:?}"), format!("{want:?}"), "{attr}: inline");
    }
}

#[test]
fn a_split_shorthand_through_an_inline_enum_prop_builds() {
    for (attr, value) in [
        ("text-decoration", "underline"),
        ("border", "1px solid -exact-separator"),
        ("flex", "1 1 0"),
        ("transform", "rotate(10deg) scale(1.2)"),
    ] {
        let want = style_of(&boot(&through("string", attr, value)), "t");
        let got = contract::compile(&through(&inline(value), attr, value))
            .map(|_| style_of(&boot(&through(&inline(value), attr, value)), "t"));
        match got {
            Ok(got) => {
                assert_eq!(format!("{got:?}"), format!("{want:?}"), "{attr}");
                if attr == "transform" {
                    // The `rotate` and `scale` rows are set, so the
                    // decomposition ran rather than the raw `transform` row
                    // being kept.
                    assert_eq!(got.rotate, 10.0, "rotate row");
                    assert_eq!(got.scale.x, 1.2, "scale row");
                    assert_eq!(got.scale.y, 1.2, "scale row");
                }
            }
            Err(e) => panic!("{attr}=\"{value}\" through an inline enum prop: {e}"),
        }
    }
}

/// The compile result of `body` as a component's view, with `T`'s prop `p`
/// declared as `ty` and given `value`: the refusal's id, or `None`.
fn refusal(ty: &str, view: &str, value: &str) -> Option<String> {
    let src = format!(
        "enum Named\n  \"{value}\"\n  \"zz\"\ncomponent App\n  view\n    T(p=\"{value}\")\ncomponent T\n  props\n    p: {ty}\n  view\n{view}\n"
    );
    contract::compile(&src).err().map(|e| e.id.to_string())
}

/// A literal is judged the same through a `string` prop, a named `enum` and
/// an inline `enum<…>`: what one refuses the others refuse, and what one
/// admits the others admit.
fn same_verdict(view: &str, value: &str) -> Option<String> {
    let want = refusal("string", view, value);
    assert_eq!(refusal("Named", view, value), want, "named: {view}");
    assert_eq!(refusal(&inline(value), view, value), want, "inline: {view}");
    want
}

#[test]
fn a_single_token_literal_through_an_inline_enum_prop_is_validated() {
    for (attr, value) in [
        ("padding", "2"),
        ("width", "nonsense"),
        ("transition", "nonsense 1s"),
    ] {
        let view = format!("    view testId=\"t\" {attr}=p");
        let got = same_verdict(&view, value);
        assert_eq!(
            got.as_deref(),
            Some("lower-attr-value"),
            "{attr}=\"{value}\""
        );
    }
}

#[test]
fn a_literal_column_count_through_an_inline_enum_prop_permits_a_trim() {
    // `columns="auto"` makes no columns, so the text may trim.
    let view = "    text \"a\" text-box=\"trim-both cap alphabetic\" columns=p";
    assert_eq!(same_verdict(view, "auto"), None);
    // A count of two does make columns, which the trim is refused with.
    assert_eq!(
        same_verdict(view, "2").as_deref(),
        Some("lower-attr-tag"),
        "columns=\"2\""
    );
}

#[test]
fn an_inline_enum_flex_none_does_not_bound_a_virtualized_list() {
    let view = "    list virtualized=true flex=p\n      for x in range(3) key=x\n        text `${x}` height=20";
    assert_eq!(
        same_verdict(view, "none").as_deref(),
        Some("lower-collection-unbounded")
    );
    assert_eq!(same_verdict(view, "1"), None, "a growing flex bounds it");
}

#[test]
fn glass_group_and_intersect_margin_read_an_inline_enum_literal() {
    assert_eq!(same_verdict("    view glassGroup=p", "auto"), None);
    assert!(same_verdict("    view glassGroup=p", "wide").is_some());
    let margin = "    view intersect=seen intersect-margin=p width=10 height=10";
    let src = |ty: &str, value: &str| {
        format!(
            "enum Named\n  \"{value}\"\n  \"zz\"\ncomponent App\n  state calls = 0\n  action seen\n    calls = calls + 1\n  view\n    T(p=\"{value}\", seen=seen)\ncomponent T\n  props\n    p: {ty}\n    seen: action\n  view\n{margin}\n"
        )
    };
    for ty in ["string", "Named", &inline("200px 0px")] {
        let ok = contract::compile(&src(ty, "200px 0px"));
        assert!(ok.is_ok(), "{ty}: {:?}", ok.err().map(|e| e.to_string()));
    }
    for ty in ["string", "Named", &inline("two px")] {
        let bad = contract::compile(&src(ty, "two px")).unwrap_err();
        assert_eq!(bad.id, "lower-intersect-margin", "{ty}");
    }
}

#[test]
fn an_anchor_inset_arm_in_an_inline_enum_prop_refuses_like_named_and_string() {
    let make = |ty: &str| {
        format!(
            "\
enum Named
  \"anchor(bottom)\"
  \"bogus\"
component App
  state pick = true
  view
    T(p=(pick ? \"anchor(bottom)\" : \"bogus\"))
component T
  props
    p: {ty}
  view
    view top=p
"
        )
    };
    for ty in ["string", "Named", "enum<\"anchor(bottom)\", \"bogus\">"] {
        let bad = contract::compile(&make(ty)).unwrap_err();
        assert_eq!(bad.id, "lower-anchor-inset", "{ty}: {bad}");
    }
}
