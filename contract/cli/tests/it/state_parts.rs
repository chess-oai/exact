//! State parts fold runner-known states into ordinary rows and leave press,
//! hover and focus tracking with the host. Active targets may compute;
//! hover and focus targets are literals. List rows admit active parts.

use crate::scratch::Scratch;
use crate::source::{boxed, NoData, Source};
use exact_kernel::{Color, ColorValue, Kernel, RowValue, StyleId};
use exact_runner::Runner;

fn booted(src: &str) -> Runner<Source> {
    let plan = contract::compile(src).unwrap_or_else(|e| panic!("{e:?}"));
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

fn refused(src: &str) -> String {
    contract::compile(src)
        .err()
        .map(|e| e.id.to_string())
        .unwrap_or_else(|| "compiled".into())
}

fn colour(r: &Runner<Source>, id: &str, style: StyleId) -> String {
    let key = r.kernel().find_by_test_id(id)[0];
    match r.kernel().node_by_key(key).unwrap().computed(style) {
        RowValue::ColorValue(ColorValue::Fixed(c)) => hex(c),
        other => format!("{other:?}"),
    }
}

fn hex(c: Color) -> String {
    format!("#{:06x}", c.0 >> 8)
}

fn press(r: &mut Runner<Source>, id: &str) {
    let view = {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id(id)[0]).unwrap().id
    };
    r.dispatch(view, exact_runner::Event::Press).unwrap();
}

const TOGGLE: &str = "style Toggle\n  background-color = \"#ff0000\"\n  :checked\n    background-color = \"#00ff00\"\n  :disabled\n    background-color = \"#0000ff\"\n\ncomponent App\n  state on = false\n  state busy = false\n  action flip\n    on = !on\n  action hold\n    busy = !busy\n  view\n    column\n      button press=flip testId=\"flip\"\n        text \"flip\"\n      button press=hold testId=\"hold\"\n        text \"hold\"\n      button class=Toggle press=flip disabled=busy aria-pressed=on testId=\"t\"\n        text \"t\"\n";

/// A checked, disabled toggle with both parts shows `:disabled`'s (the
/// gate's line); checked alone `:checked`'s; neither the base.
#[test]
fn checked_folds_under_disabled() {
    let mut r = booted(TOGGLE);
    assert_eq!(colour(&r, "t", StyleId::BackgroundColor), "#ff0000");
    press(&mut r, "flip");
    assert_eq!(colour(&r, "t", StyleId::BackgroundColor), "#00ff00");
    press(&mut r, "hold");
    assert_eq!(colour(&r, "t", StyleId::BackgroundColor), "#0000ff");
    press(&mut r, "flip");
    assert_eq!(colour(&r, "t", StyleId::BackgroundColor), "#0000ff");
    press(&mut r, "hold");
    assert_eq!(colour(&r, "t", StyleId::BackgroundColor), "#ff0000");
}

fn checked_aria_tokens(part_on_node: bool) {
    let mut src = String::from(
        "style Toggle\n  background-color = \"#ff0000\"\n  :checked\n    background-color = \"#00ff00\"\n\ncomponent App\n  view\n    column\n",
    );
    let mut expected = Vec::new();
    for (attr, role) in [
        ("aria-checked", "checkbox"),
        ("aria-selected", "tab"),
        ("aria-pressed", "button"),
    ] {
        for value in ["\"true\"", "\"false\"", "true", "false", "\"mixed\""] {
            if value == "\"mixed\"" && attr != "aria-pressed" {
                continue;
            }
            let id = format!("case-{}", expected.len());
            let base = if part_on_node {
                "background-color=\"#ff0000\""
            } else {
                "class=Toggle"
            };
            src.push_str(&format!(
                "      button role=\"{role}\" {attr}={value} {base} testId=\"{id}\"\n"
            ));
            if part_on_node {
                src.push_str("        :checked\n          background-color = \"#00ff00\"\n");
            }
            src.push_str("        text \"toggle\"\n");
            let colour = if matches!(value, "true" | "\"true\"") {
                "#00ff00"
            } else {
                "#ff0000"
            };
            expected.push((id, attr, value, colour));
        }
    }
    let r = booted(&src);
    for (id, attr, value, expected) in expected {
        assert_eq!(
            colour(&r, &id, StyleId::BackgroundColor),
            expected,
            "{attr}={value}"
        );
    }
}

#[test]
fn checked_parts_in_a_style_take_aria_boolean_tokens() {
    checked_aria_tokens(false);
}

#[test]
fn checked_parts_on_a_node_take_aria_boolean_tokens() {
    checked_aria_tokens(true);
}

/// A state's `border-color` overrides each side the base wrote, through
/// `border` or a side's longhand; the node's part wins over its class's.
#[test]
fn a_state_border_colour_is_each_side_and_the_node_wins() {
    let src = "style Box\n  border = \"1px solid #ff0000\"\n  :disabled\n    border-color = \"#00ff00\"\n\ncomponent App\n  state busy = false\n  action hold\n    busy = !busy\n  view\n    column\n      button press=hold testId=\"hold\"\n        text \"hold\"\n      button class=Box disabled=busy border-left-color=\"#111111\" testId=\"b\"\n        :disabled\n          border-top-color = \"#0000ff\"\n        text \"b\"\n";
    let mut r = booted(src);
    assert_eq!(colour(&r, "b", StyleId::BorderColorTop), "#ff0000");
    assert_eq!(colour(&r, "b", StyleId::BorderColorLeft), "#111111");
    press(&mut r, "hold");
    assert_eq!(
        colour(&r, "b", StyleId::BorderColorTop),
        "#0000ff",
        "the node's own part"
    );
    assert_eq!(colour(&r, "b", StyleId::BorderColorRight), "#00ff00");
    assert_eq!(
        colour(&r, "b", StyleId::BorderColorLeft),
        "#00ff00",
        "over the base's longhand"
    );
    press(&mut r, "hold");
    assert_eq!(colour(&r, "b", StyleId::BorderColorLeft), "#111111");
}

/// `:disabled` is the author's own disabled look: no default dim.
#[test]
fn a_disabled_part_marks_the_disabled_look() {
    let plan = contract::compile(TOGGLE).unwrap();
    let marked = plan.nodes.iter().any(|n| {
        n.bindings.iter().any(|b| {
            let b = plan.binding(b);
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_kernel::PropId::DisabledStyled as u16
        })
    });
    assert!(marked);
}

#[test]
fn a_state_part_is_refused_where_it_cannot_be() {
    let node = |part: &str| {
        format!("component App\n  state on = false\n  view\n    column\n      column press=go testId=\"b\"\n        {part}\n        text \"b\"\n  action go\n    on = !on\n")
    };
    assert_eq!(
        refused(&node(":disabled\n          width = \"10px\"")),
        "lower-state-row"
    );
    assert_eq!(
        refused(&node(":active\n          border-color = \"#000000\"")),
        "lower-state-row"
    );
    assert_eq!(
        refused(&node(
            ":active\n          box-shadow = \"0 1px 2px #000000\""
        )),
        "lower-state-row"
    );
    assert_eq!(
        refused(&node(":hover\n          -exact-press-scale = 0.9")),
        "lower-state-row"
    );
    assert_eq!(
        refused(&node(":hover\n          -exact-tint-color = \"#000000\"")),
        "lower-state-row"
    );
    assert_eq!(
        refused(&node(
            ":hover\n          background-color=(on ? \"#000000\" : \"#ffffff\")"
        )),
        "lower-state-literal"
    );
    assert_eq!(
        refused(&node(":pressed\n          opacity = 0.5")),
        "syntax-state"
    );
    assert_eq!(
        refused(&node(":hover:active\n          opacity = 0.5")),
        "syntax-state"
    );
    assert_eq!(
        refused(&node(
            ":hover\n          :active\n            opacity = 0.5"
        )),
        "syntax-state"
    );
    assert_eq!(refused("component App\n  view\n    column\n      text \"a\"\n      :hover\n        opacity = 0.5\n"), "syntax-state");
    assert_eq!(
        refused("component App\n  state on = false\n  view\n    input type=\"checkbox\" checked=on\n      :checked\n        background-color = \"#00ff00\"\n"),
        "lower-state-target"
    );
    assert_eq!(
        refused("component App\n  state rows = [\"a\"]\n  view\n    list flex=1\n      for row in rows key=row\n        column press=go\n          :hover\n            opacity = 0.5\n          text row\n  action go\n    rows = rows\n"),
        "lower-state-target"
    );
    // A host state's literal rows compile (recorded for the hosts).
    assert_eq!(refused(&node(":active\n          background-color = \"#000000\"\n          -exact-press-scale = 0.97")), "compiled");
}

/// `contract fmt` keeps a state part's block.
#[test]
fn fmt_keeps_a_state_part() {
    let src = "style Toggle\n  background-color=\"#ff0000\"\n  :checked\n    background-color=\"#00ff00\"\n";
    assert_eq!(contract_syntax::fmt::format(src).unwrap(), src);
}

/// A `:hover` look is recorded on its node, its class's and its own rows
/// composed by longhand, each a literal row; `:active` lowers to the press
/// paint on the node, its class's then its own (the node's wins), with no
/// look (LLP 1121 D8 as amended 2026-10-18).
#[test]
fn a_host_states_look_is_recorded_one_a_state() {
    let src = "style Card\n  background-color = \"#ffffff\"\n  :active\n    background-color = \"#eeeeee\"\n    opacity = 0.9\n  :hover\n    border-color = \"#cccccc\"\n\ncomponent App\n  state on = false\n  action go\n    on = !on\n  view\n    column class=Card press=go testId=\"card\"\n      :active\n        background-color = \"#dddddd\"\n        color = \"#ff0000\"\n      text \"c\"\n";
    let plan = contract::compile(src).unwrap_or_else(|e| panic!("{e:?}"));
    let node = plan.looks.first().expect("a node with looks").node;
    let looks: Vec<_> = plan.looks.iter().filter(|l| l.node == node).collect();
    assert_eq!(looks.len(), plan.looks.len(), "one node's looks, by node");
    assert_eq!(
        looks.iter().map(|l| l.state).collect::<Vec<_>>(),
        [1],
        "a :hover look; :active is no look"
    );
    assert_eq!(
        looks[0].bindings.len, 4,
        "a border colour is its four sides"
    );
    let own: Vec<u16> = plan
        .nodes
        .get(node.0 as usize)
        .unwrap()
        .bindings
        .iter()
        .map(|b| plan.binding(b).id)
        .collect();
    for row in [
        StyleId::PressBackgroundColor,
        StyleId::PressColor,
        StyleId::PressOpacityTo,
    ] {
        assert_eq!(
            own.iter().filter(|id| **id == row as u16).count(),
            1,
            "{row:?} once: {own:?}"
        );
    }
    let text = format!("{:?}", plan.strings);
    assert!(
        text.contains("#dddddd") && !text.contains("#eeeeee"),
        "the node's own wins"
    );
}

/// `:active` says each paint of the press once with the node's own press
/// rows (one spelling, the class's counted): a press scale too.
#[test]
fn active_and_the_press_paint_are_one_spelling() {
    let node = |rows: &str, part: &str| {
        format!("style Card\n  {rows}\n\ncomponent App\n  state on = false\n  action go\n    on = !on\n  view\n    column class=Card press=go\n      :active\n        {part}\n      text \"b\"\n")
    };
    for (rows, part) in [
        ("-exact-press-opacity = 0.5", "opacity = 0.9"),
        ("-exact-press-scale = 0.9", "-exact-press-scale = 0.95"),
    ] {
        assert_eq!(
            refused(&node(rows, part)),
            "lower-state-press-paint",
            "{rows}"
        );
    }
    assert_eq!(
        refused(&node("-exact-press-scale = 0.9", "color = \"#ff0000\"")),
        "compiled"
    );
    assert_eq!(
        refused(
            "component App\n  view\n    column -exact-press-opacity-to=0.5\n      text \"b\"\n"
        ),
        "lower-unknown-attr",
        "lowering's row, never an author's"
    );
    assert_eq!(
        refused("style Card\n  -exact-press-opacity-to = 0.5\n\ncomponent App\n  view\n    column\n      text \"b\"\n"),
        "lower-unknown-attr",
        "nor in a style"
    );
}

/// Looks are by node, then state, whatever order the source writes the
/// states in; a plan out of that order is refused (hosts binary-search).
#[test]
fn looks_are_by_node_then_state() {
    let src = "component App\n  state on = false\n  action go\n    on = !on\n  view\n    column\n      column press=go testId=\"a\"\n        :focus-visible\n          opacity = 0.8\n        :hover\n          opacity = 0.5\n        text \"a\"\n      column press=go testId=\"b\"\n        :focus-visible\n          opacity = 0.7\n        :hover\n          opacity = 0.6\n        text \"b\"\n";
    let mut plan = contract::compile(src).unwrap_or_else(|e| panic!("{e:?}"));
    let keys: Vec<_> = plan.looks.iter().map(|l| (l.node.0, l.state)).collect();
    assert_eq!(keys.len(), 4, "{keys:?}");
    assert!(
        keys[0].0 < keys[2].0 && keys[0].0 == keys[1].0 && keys[2].0 == keys[3].0,
        "{keys:?}"
    );
    assert_eq!(
        keys.iter().map(|k| k.1).collect::<Vec<_>>(),
        [1, 2, 1, 2],
        "{keys:?}"
    );
    plan.validate().unwrap();
    plan.looks.swap(0, 1);
    assert!(plan.validate().is_err(), "a state out of order is refused");
    plan.looks.swap(0, 1);
    plan.looks[1] = plan.looks[0].clone();
    assert!(plan.validate().is_err(), "a state twice is refused");
    let mut plan = contract::compile(src).unwrap();
    plan.looks[0].state = 0;
    assert!(plan.validate().is_err(), "`:active` is no look");
}

/// A node's own `:disabled` where it writes no `disabled` never holds: a
/// lint, never a refusal; a class's part on such a node is not judged.
#[test]
fn a_state_its_node_never_meets_is_linted() {
    let src = "style Toggle\n  :disabled\n    opacity = 0.5\n\ncomponent App\n  state on = false\n  action go\n    on = !on\n  view\n    column\n      column press=go testId=\"own\"\n        :disabled\n          opacity = 0.5\n        text \"own\"\n      column class=Toggle press=go testId=\"class\"\n        text \"class\"\n      column press=go disabled=on testId=\"met\"\n        :disabled\n          opacity = 0.5\n        text \"met\"\n";
    let (plan, warnings) = contract::compile_warned(src);
    assert!(plan.is_ok(), "{plan:?}");
    let dead: Vec<_> = warnings
        .iter()
        .filter(|w| w.id == "lower-state-dead")
        .collect();
    assert_eq!(dead.len(), 1, "{warnings:?}");
    assert_eq!(dead[0].span.line, 13, "at its row: {dead:?}");
}

/// A node's own `:active` where it has no `press` never holds: the host's
/// press needs one (theme2's 07:06 question); a lint. A pressable link with
/// no `press` is pressed on every host, as CSS's `:active` holds on a link
/// (LLP 1121 D8), and is not linted; a `text` link is.
#[test]
fn an_active_part_without_a_press_is_linted() {
    let src = "component App\n  state n = 0\n  state url = \"https://example.com\"\n  action go\n    n = n + 1\n  view\n    column\n      column testId=\"dead\"\n        :active\n          opacity = 0.5\n        text \"d\"\n      column press=go testId=\"live\"\n        :active\n          opacity = 0.5\n        text \"l\"\n      text \"link\" href=\"https://example.com\"\n        :active\n          opacity = 0.5\n      link href=\"https://example.com\"\n        :active\n          opacity = 0.5\n        text \"l\"\n      link href=url\n        :active\n          opacity = 0.5\n        text \"b\"\n";
    let (plan, warnings) = contract::compile_warned(src);
    assert!(plan.is_ok(), "{plan:?}");
    let dead: Vec<_> = warnings
        .iter()
        .filter(|w| w.id == "lower-state-dead")
        .collect();
    // The column and the `text` link never hold; the pressable links do.
    assert_eq!(dead.len(), 2, "{warnings:?}");
    let mut lines: Vec<_> = dead.iter().map(|w| w.span.line).collect();
    lines.sort();
    assert_eq!(lines, [10, 18], "{dead:?}");
    assert!(dead.iter().all(|w| w.message.contains("never holds")));
}

#[test]
fn a_component_state_is_dead_only_if_no_use_can_enter_it() {
    for (first, second, count) in [("", "/read", 0), ("/read", "", 0), ("", "", 1)] {
        let src = format!(
            r#"component App
  view
    column
      Link(url="{first}")
      Link(url="{second}")
component Link
  props
    url: string
  view
    link href=url
      :active
        opacity = 0.5
      text "Read"
"#
        );
        let (plan, warnings) = contract::compile_warned(&src);
        plan.unwrap();
        let sites: Vec<_> = warnings
            .iter()
            .filter(|w| w.id == "lower-state-dead")
            .map(|w| w.span.line)
            .collect();
        assert_eq!(sites, vec![12; count], "{src}");
    }
}

/// Review round 1: a state that leaves a row unwritten in some arm keeps
/// the base's; a link keeps its colour, an `hr` its separator, unless the
/// state holds; a `:checked` row is no disabled look.
#[test]
fn a_state_keeps_the_base_it_does_not_write() {
    let src = "style A\n  background-color = \"#111111\"\n  :disabled\n    background-color = \"#0000ff\"\n\nstyle B\n  background-color = \"#222222\"\n\ncomponent App\n  state pick = true\n  state busy = false\n  action swap\n    pick = !pick\n  action hold\n    busy = !busy\n  view\n    column\n      column press=swap testId=\"swap\"\n        text \"swap\"\n      column press=hold testId=\"hold\"\n        text \"hold\"\n      column class=(pick ? A : B) disabled=busy testId=\"c\"\n        text \"c\"\n      text testId=\"p\"\n        text \"link\" href=\"https://example.com\" disabled=busy testId=\"link\"\n          :disabled\n            color = \"#808080\"\n";
    let mut r = booted(src);
    press(&mut r, "hold");
    assert_eq!(colour(&r, "c", StyleId::BackgroundColor), "#0000ff");
    press(&mut r, "swap");
    assert_eq!(
        colour(&r, "c", StyleId::BackgroundColor),
        "#222222",
        "B's base, B writing no :disabled row"
    );
    assert_eq!(colour(&r, "link", StyleId::TextColor), "#808080");
    press(&mut r, "hold");
    assert_ne!(colour(&r, "link", StyleId::TextColor), "#808080");
    let enabled = colour(&r, "link", StyleId::TextColor);
    let plain = booted("component App\n  view\n    text testId=\"p\"\n      text \"link\" href=\"https://example.com\" testId=\"link\"\n");
    assert_eq!(
        enabled,
        colour(&plain, "link", StyleId::TextColor),
        "the link's own colour while enabled"
    );
    // `:checked` opacity alone: no disabled look.
    let checked = contract::compile("component App\n  state on = false\n  action go\n    on = !on\n  view\n    column press=go disabled=on aria-pressed=on\n      :checked\n        opacity = 0.5\n      text \"c\"\n").unwrap();
    let styled = checked.nodes.iter().any(|n| {
        n.bindings.iter().any(|b| {
            let b = checked.binding(b);
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_kernel::PropId::DisabledStyled as u16
        })
    });
    assert!(!styled);
}

#[test]
fn round_one_refusals_and_typing() {
    // A grouped list's row is a cell.
    assert_eq!(
        refused("component App\n  view\n    list appearance=\"auto\"\n      section\n        button press=go\n          :hover\n            opacity = 0.5\n          text \"r\"\n  state n = 0\n  action go\n    n = n + 1\n"),
        "lower-state-target"
    );
    // A component's element as a list's row and elsewhere: refused only as the row.
    let card = "component Card\n  state n = 0\n  action go\n    n = n + 1\n  view\n    column press=go\n      :hover\n        background-color = \"#0000ff\"\n      text \"x\"\n";
    assert_eq!(
        refused(&format!(
            "component App\n  view\n    column\n      Card()\n\n{card}"
        )),
        "compiled"
    );
    // As a list's row first, then elsewhere: the row is refused, the other is not
    // judged as one (the refusal names the row, at its instance).
    assert_eq!(refused(&format!("component App\n  view\n    column\n      Card()\n      list flex=1\n        Card()\n\n{card}")), "lower-state-target");
    // A computed list in a state's border-color, as on the node: a template of
    // interpolations alone and a concatenation are refused.
    assert_ne!(refused("component App\n  state c = \"#ff0000\"\n  state busy = false\n  view\n    column disabled=busy\n      :disabled\n        border-color=`${c} ${c}`\n      text \"b\"\n"), "compiled");
    assert_ne!(refused("component App\n  state c = \"#ff0000\"\n  state busy = false\n  view\n    column disabled=busy\n      :disabled\n        border-color=c + \" \" + c\n      text \"b\"\n"), "compiled");
    // A row typed as the node's own rows are: `none` an arm.
    assert_eq!(refused("component App\n  state on = false\n  state busy = false\n  view\n    column disabled=busy\n      :disabled\n        opacity=(on ? 0.5 : none)\n      text \"b\"\n"), "compiled");
    // A child in a state.
    assert_eq!(
        refused("component App\n  view\n    column\n      :hover\n        text \"x\"\n"),
        "syntax-state"
    );
    // fmt keeps a continuation after a state block on its own line.
    let src = "component App\n  state busy = false\n  view\n    column press=go disabled=busy background-color=\"#ff0000\" padding-top=10 padding-bottom=10 padding-left=12 padding-right=12\n      :disabled\n        opacity=0.5\n      testId=\"b\"\n      text \"b\"\n  action go\n    busy = !busy\n";
    let once = contract_syntax::fmt::format(src).unwrap();
    assert_eq!(contract_syntax::fmt::format(&once).unwrap(), once);
}

/// Review round 1 (Astra): a state row that computes a token's name keeps
/// every colour token, as the node's own computed row does (D7).
#[test]
fn a_computed_state_row_keeps_the_tokens_it_may_name() {
    let dir = Scratch::new(format!("exact2-state-retained-{}", std::process::id()));
    std::fs::write(
        dir.join("app.forma"),
        "forma t\n\ntheme\n  brand-on = #0a7aff\n  brand-off = #888888\n",
    )
    .unwrap();
    std::fs::write(dir.join("app.contract"), "component App\n  state suffix = \"on\"\n  state busy = false\n  view\n    column disabled=busy\n      :disabled\n        background-color=`brand-${suffix}`\n      text \"b\"\n").unwrap();
    let plan =
        contract::compile_path(&dir.join("app.contract")).unwrap_or_else(|e| panic!("{e:?}"));
    let names: Vec<&str> = plan.theme.iter().map(|t| plan.str(t.name)).collect();
    assert!(
        names.contains(&"brand-on") && names.contains(&"brand-off"),
        "{names:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Review round 2: a grouped list's implied ground stays implied under a
/// state; a `match` with no value in an arm and no base is said; a `match`
/// arm with no value over a base keeps it; a refused look leaves a source
/// map's sites in step.
#[test]
fn round_two_edges() {
    // A `:disabled` background on a grouped list: its ground is a metric
    // the compiler writes, kept implied in the fold.
    assert_eq!(
        refused("component App\n  state busy = false\n  view\n    list appearance=\"auto\" disabled=busy\n      :disabled\n        background-color = \"#eeeeee\"\n      section\n        text \"r\"\n"),
        "compiled"
    );
    // No base and a match arm with no value: said, not a type error.
    assert_eq!(
        refused("component App\n  state busy = false\n  state opt: option<number> = none\n  view\n    column disabled=busy\n      :disabled\n        opacity=match opt { case some(x) => x, case none => none }\n      text \"b\"\n"),
        "lower-state-row"
    );
    // A ternary with none in its first arm and no base: a chain.
    assert_eq!(
        refused("component App\n  state busy = false\n  state on = false\n  view\n    column disabled=busy\n      :disabled\n        opacity=(on ? none : 0.5)\n      text \"b\"\n"),
        "compiled"
    );
    // A refused look in a mapped build: the compile says why, and panics not.
    let src = "component App\n  view\n    column\n      column press=go\n        :hover\n          opacity=true\n        text \"a\"\n      column\n        text \"b\"\n  state n = 0\n  action go\n    n = n + 1\n";
    let dir = Scratch::new(format!("exact2-state-mapped-{}", std::process::id()));
    std::fs::write(dir.join("app.contract"), src).unwrap();
    assert!(contract::compile_path_mapped(&dir.join("app.contract")).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Review round 3: a swipe row is still a row; a grouped section's header
/// text is none; a `match` binding the name its base reads keeps the base;
/// an author's state colour over an implied one is written.
#[test]
fn round_three_edges() {
    assert_eq!(
        refused("component App\n  state rows = [\"a\"]\n  view\n    list flex=1\n      for row in rows key=row\n        column press=go delete=go aria-pressed=true\n          :checked\n            background-color = \"#00ff00\"\n          text row\n  action go\n    rows = rows\n"),
        "lower-state-target"
    );
    assert_eq!(
        refused("component App\n  state busy = false\n  view\n    list appearance=\"auto\"\n      section\n        header\n          text \"H\" disabled=busy\n            :disabled\n              opacity = 0.5\n        text \"r\"\n"),
        "compiled"
    );
    let src = "component App\n  state x = 0.7\n  state busy = false\n  state opt: option<number> = some(0.2)\n  action hold\n    busy = !busy\n  view\n    column\n      column press=hold testId=\"hold\"\n        text \"hold\"\n      column opacity=x disabled=busy testId=\"m\"\n        :disabled\n          opacity=match opt { case some(x) => none, case none => 0.5 }\n        text \"m\"\n";
    let mut r = booted(src);
    press(&mut r, "hold");
    let key = r.kernel().find_by_test_id("m")[0];
    let o = format!(
        "{:?}",
        r.kernel()
            .node_by_key(key)
            .unwrap()
            .computed(StyleId::Opacity)
    );
    assert!(
        o.contains("0.69999"),
        "none in the some arm keeps the base x, though the arm binds x: {o}"
    );
}

/// Stage 8 F: a param read only by a state part is reached (D15's
/// `PostButton.pressed`, read by `:active` alone), kept by the plan, and
/// named by the look's row as a static row names a token; one read by
/// `:disabled` folds into the node's row.
#[test]
fn a_param_read_only_by_a_state_part_is_reached() {
    let dir = Scratch::new(format!("exact2-state-params-{}", std::process::id()));
    std::fs::write(
        dir.join("app.forma"),
        "forma t\n\ntheme\n  accent.fill = #0a7aff\n  ink = #111111\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  view\n    PostButton()\n\ncomponent PostButton\n  state busy = false\n  action post\n    busy = !busy\n  params\n    fill: color = \"accent.fill\"  control=\"color\"\n    pressed: color = \"color-mix(in oklab, param.fill 88%, ink)\"  control=\"none\"\n    faded: number = \"0.4\"\n  view\n    column press=post disabled=busy background-color=\"param.fill\" testId=\"post\"\n      :active\n        background-color = \"param.pressed\"\n      :disabled\n        opacity = \"param.faded\"\n      text \"Post\"\n",
    )
    .unwrap();
    let plan =
        contract::compile_path(&dir.join("app.contract")).unwrap_or_else(|e| panic!("{e:?}"));
    let names: Vec<&str> = plan.theme.iter().map(|t| plan.str(t.name)).collect();
    let pressed = contract_lower::params::token_name("app.contract#PostButton", "pressed");
    let faded = contract_lower::params::token_name("app.contract#PostButton", "faded");
    assert!(
        names.contains(&pressed.as_str()) && names.contains(&faded.as_str()),
        "{names:?}"
    );
    assert!(
        plan.bindings
            .iter()
            .any(|b| b.id == StyleId::PressBackgroundColor as u16
                && b.kind == exact_plan::BindingKind::Style),
        "the :active row, the press's background"
    );
    // The :disabled row folded over the param: 0.4 once disabled.
    let plan = contract::bake(plan, boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let post = {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id("post")[0]).unwrap().id
    };
    r.dispatch(post, exact_runner::Event::Press).unwrap();
    let key = r.kernel().find_by_test_id("post")[0];
    let o = format!(
        "{:?}",
        r.kernel()
            .node_by_key(key)
            .unwrap()
            .computed(StyleId::Opacity)
    );
    assert!(o.contains("0.4"), "{o}");
    // A live edit of the param (set-param's value) reaches the folded row.
    r.set_token(&faded, "0.6", &[]).unwrap();
    let o = format!(
        "{:?}",
        r.kernel()
            .node_by_key(key)
            .unwrap()
            .computed(StyleId::Opacity)
    );
    assert!(o.contains("0.6") || o.contains("0.59999"), "{o}");
    // In a style's state part, which another component applies too, a
    // param is out of scope, as in a style's row; one component alone
    // applying it reads its params (LLP 1139 D3).
    std::fs::write(dir.join("app.contract"), "component App\n  view\n    PostButton()\n    column class=Look\n      text \"x\"\n\nstyle Look\n  :active\n    background-color = \"param.fill\"\n\ncomponent PostButton\n  params\n    fill: color = \"accent.fill\"\n  view\n    column class=Look background-color=\"param.fill\"\n      text \"Post\"\n").unwrap();
    let e = contract::compile_path(&dir.join("app.contract")).unwrap_err();
    assert_eq!(e.id, "forma-param-scope", "{e:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// theme2's 08:13 ruling: a run inside a paragraph has no box of its own on
/// every host, so a host-known part on it is `lower-state-target`; a
/// runner-known one folds as on any node.
#[test]
fn a_host_state_on_a_run_is_refused() {
    let para = |part: &str| {
        format!("component App\n  state off = false\n  view\n    text testId=\"p\"\n      text \"a \"\n      text \"run\" disabled=off\n        {part}\n")
    };
    for part in [
        ":hover\n          background-color = \"#ff0000\"",
        ":focus-visible\n          opacity = 0.5",
        ":active\n          background-color = \"#ff0000\"",
    ] {
        assert_eq!(refused(&para(part)), "lower-state-target", "{part}");
    }
    assert_eq!(
        refused(&para(":disabled\n          color = \"#888888\"")),
        "compiled"
    );
    // Under `time` too (a run of its fallback), from a class too, through a region.
    let timed = "component App\n  view\n    time datetime=0\n      text \"x\"\n        :hover\n          opacity = 0.5\n";
    assert_eq!(refused(timed), "lower-state-target");
    let classed = "style Glow\n  :hover\n    opacity = 0.5\n\ncomponent App\n  state on = true\n  view\n    text\n      if on\n        text \"x\" class=Glow\n";
    assert_eq!(refused(classed), "lower-state-target");
    // A paragraph itself takes one.
    assert_eq!(
        refused("component App\n  view\n    text \"p\"\n      :hover\n        opacity = 0.5\n"),
        "compiled"
    );
    // An SVG `tspan` in SVG `text` is no paragraph run.
    let svg = "component App\n  view\n    svg viewBox=\"0 0 10 10\"\n      text\n        tspan \"x\"\n          :hover\n            opacity = 0.5\n";
    assert_ne!(refused(svg), "lower-state-target");
}

#[test]
fn active_targets_follow_regular_commits_and_clear() {
    let mut r = booted(
        r##"component App
  state on = false
  action flip
    on = !on
  view
    column press=flip testId="paint"
      :active
        background-color = (on ? "#ff0000" : none)
        color = (on ? "#00ff00" : "#0000ff")
        opacity = (on ? 0.4 : 0.8)
        -exact-press-scale = (on ? 0.92 : 0.97)
      text "Paint"
"##,
    );
    let style = |r: &Runner<Source>| {
        let k = r.kernel();
        let s = k.node_by_key(k.find_by_test_id("paint")[0]).unwrap().style;
        (
            s.mask.has(StyleId::PressBackgroundColor),
            s.press_opacity_to,
            s.press_scale,
        )
    };
    assert_eq!(style(&r), (false, 0.8, 0.97));
    assert_eq!(colour(&r, "paint", StyleId::PressColor), "#0000ff");
    press(&mut r, "paint");
    assert_eq!(style(&r), (true, 0.4, 0.92));
    assert_eq!(
        colour(&r, "paint", StyleId::PressBackgroundColor),
        "#ff0000"
    );
    assert_eq!(colour(&r, "paint", StyleId::PressColor), "#00ff00");
    press(&mut r, "paint");
    assert_eq!(style(&r), (false, 0.8, 0.97));
    assert_eq!(colour(&r, "paint", StyleId::PressColor), "#0000ff");
}

#[test]
fn active_targets_from_conditional_classes_keep_node_precedence() {
    let mut r = booted(
        r##"style Cold
  :active
    background-color = "#111111"
    color = "#ffffff"
style Hot
  :active
    background-color = "#333333"
    color = "#000000"
component App
  state on = false
  action flip
    on = !on
  view
    column class=(on ? Hot : Cold) press=flip testId="paint"
      :active
        color = "#abcdef"
      text "Paint"
"##,
    );
    assert_eq!(
        colour(&r, "paint", StyleId::PressBackgroundColor),
        "#111111"
    );
    assert_eq!(colour(&r, "paint", StyleId::PressColor), "#abcdef");
    press(&mut r, "paint");
    assert_eq!(
        colour(&r, "paint", StyleId::PressBackgroundColor),
        "#333333"
    );
    assert_eq!(colour(&r, "paint", StyleId::PressColor), "#abcdef");
}

#[test]
fn active_targets_can_belong_to_list_rows() {
    let mut r = booted(
        r##"component App
  state on = false
  state rows = ["a", "b"]
  action flip
    on = !on
  view
    list virtualized=true estimated-item-height=40 height=120
      for row in rows key=row
        column press=flip testId="paint" height=40
          :active
            background-color = (on ? none : "#ff0000")
            color = (row == "a" ? "#111111" : "#222222")
          text row
"##,
    );
    let fills = |r: &Runner<Source>| {
        let k = r.kernel();
        k.find_by_test_id("paint")
            .into_iter()
            .map(|key| {
                k.node_by_key(key)
                    .unwrap()
                    .style
                    .mask
                    .has(StyleId::PressBackgroundColor)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(fills(&r), [true, true]);
    assert_eq!(colour(&r, "paint", StyleId::PressColor), "#111111");
    press(&mut r, "paint");
    assert_eq!(fills(&r), [false, false]);
}

#[test]
fn active_targets_keep_default_buttons_native() {
    let r = booted(
        r##"component App
  state n = 0
  action go
    n = n + 1
  view
    button press=go testId="paint"
      :active
        background-color = "#ff0000"
      text "Paint"
"##,
    );
    let k = r.kernel();
    let node = k.node_by_key(k.find_by_test_id("paint")[0]).unwrap();
    assert_eq!(node.node_type, exact_kernel::NodeType::Control);
    assert!(node.style.mask.has(StyleId::PressBackgroundColor));
}

#[test]
fn active_translate_compiles_without_changing_the_base_transform() {
    let r = booted(
        r#"component App
  view
    view translate="10px 20px" testId="slab"
      :active
        translate = "4px 4px"
"#,
    );
    let k = r.kernel();
    let node = k.node_by_key(k.find_by_test_id("slab")[0]).unwrap();
    assert_eq!(node.style.translate.x, 10.);
    assert_eq!(node.style.translate.y, 20.);
    assert_eq!(node.style.press_translate.x, 4.);
    assert_eq!(node.style.press_translate.y, 4.);
}

#[test]
fn active_translate_refuses_a_third_axis() {
    for value in [
        r#""4px 4px 8px""#,
        r#""0 0 0""#,
        r#"(on ? "4px 4px" : "0 0 8px")"#,
        r#"(match some(on) { case some(n) => "0 0 8px", case none => "4px 4px" })"#,
        r#"(match some("0 0 8px") { case some(offset) => offset, case none => "4px 4px" })"#,
        "offset",
        r#"(on ? "4px 4px" : offset)"#,
    ] {
        let source = format!("component App\n  state on = false\n  derive offset = (on ? \"4px 4px\" : \"0 0 8px\")\n  view\n    view\n      :active\n        translate = {value}\n");
        let error = contract::compile(&source).expect_err("a press is two-dimensional");
        assert!(
            error.to_string().contains("a press is a 2D offset"),
            "{error}"
        );
    }
    // Viewport units are admitted in `:active translate`, while container units stay refused.
    for ok in [
        "component App\n  view\n    view\n      :active\n        translate = \"50vh\"\n",
        "component App\n  view\n    view\n      :active\n        translate = \"5vw calc(10dvh + 25%)\"\n",
    ] {
        contract::compile(ok).expect("viewport :active translate should compile");
    }
    let error = contract::compile(
        "component App\n  view\n    view\n      :active\n        translate = \"50cqw\"\n",
    )
    .expect_err("container units in translate remain refused");
    let message = error.to_string();
    assert!(
        message.contains("x and optional y") && !message.contains("optional z"),
        "{message}"
    );
}

#[test]
fn state_folds_preserve_per_arm_written_provenance() {
    use exact_kernel::style::roles::role;
    use exact_kernel::{Color, ColorValue, StyleMask};
    let mut r = booted(
        r##"style Muted
  color = "#888888"
style Plain
  opacity = 0.8
component App
  state off = false
  state muted = false
  action flip_off
    off = !off
  action flip_muted
    muted = !muted
  view
    column
      list appearance="auto" disabled=off testId="list"
        :disabled
          background-color = "#ff0000"
        section
          row
            text "Item"
      link href="/next" disabled=off testId="link"
        :disabled
          color = "#888888"
        image "symbol:star" testId="sym"
        text "Next"
      link href="/next" class=(muted ? Muted : Plain) disabled=off testId="combo"
        :disabled
          color = "#000000"
        text "Combo"
"##,
    );
    let red = ColorValue::Fixed(Color::rgba(255, 0, 0, 255));
    let link_color = ColorValue::Role(role("LinkText").unwrap());
    let muted_color = ColorValue::Fixed(Color::rgba(0x88, 0x88, 0x88, 255));
    let black = ColorValue::Fixed(Color::rgba(0, 0, 0, 255));

    // Grouped list ground (`-exact-grouped-ground`) stays unwritten when
    // enabled, while `:disabled background-color="#ff0000"` arrives written.
    // Link `LinkText` stays unwritten when enabled, while `:disabled color`
    // arrives written and sets `symbol_color_said()`.
    for off in [false, true, false] {
        let k = r.kernel();
        let list = k.node_by_key(k.find_by_test_id("list")[0]).unwrap();
        assert!(list.style.mask.has(StyleId::BackgroundColor));
        assert_eq!(list.style.written.has(StyleId::BackgroundColor), off);
        if off {
            assert_eq!(list.style.background_color, Some(red));
        } else {
            assert_ne!(list.style.background_color, Some(red));
        }
        let link = k.node_by_key(k.find_by_test_id("link")[0]).unwrap();
        let sym = k.node_by_key(k.find_by_test_id("sym")[0]).unwrap();
        assert_eq!(
            link.computed_style(StyleMask::of(StyleId::TextColor))
                .text_color,
            if off { muted_color } else { link_color }
        );
        assert_eq!(link.style.written.has(StyleId::TextColor), off);
        assert_eq!(sym.symbol_color_said(), off);
        r.act("flip_off", vec![]).unwrap();
    }
    // Restore `off = false` after 3 flips.
    r.act("flip_off", vec![]).unwrap();

    // Combined `class=(muted ? Muted : Plain)` + `:disabled` over implied `LinkText`.
    let combo = |r: &Runner<Source>| {
        let k = r.kernel();
        let node = k.node_by_key(k.find_by_test_id("combo")[0]).unwrap();
        (
            node.computed_style(StyleMask::of(StyleId::TextColor))
                .text_color,
            node.style.written.has(StyleId::TextColor),
        )
    };
    assert_eq!(combo(&r), (link_color, false));
    r.act("flip_muted", vec![]).unwrap();
    assert_eq!(combo(&r), (muted_color, true));
    r.act("flip_off", vec![]).unwrap();
    assert_eq!(combo(&r), (black, true));
    r.act("flip_muted", vec![]).unwrap();
    assert_eq!(combo(&r), (black, true));
    r.act("flip_off", vec![]).unwrap();
    assert_eq!(combo(&r), (link_color, false));
}

#[test]
fn active_transition_lowers_beside_node_transition_and_refuses_longhands_and_other_states() {
    // Issue #3306 reproduction: two press speeds in one style.
    let mut r = booted(
        r#"style Press
  transition = "translate 280ms cubic-bezier(0.34, 1.56, 0.64, 1)"
  :active
    translate = "0px 5px"
    transition = "translate 60ms ease-out"

component Repro
  state n = 0
  state fast = true
  action hit
    n = n + 1
  action toggle
    fast = !fast
  view
    main testId="root" padding="80px 24px"
      button class=Press testId="press" press=hit
        text "Press me"
      column press=toggle testId="dyn"
        :active
          translate = "0px 5px"
          transition = (fast ? "translate 60ms ease-out" : none)
        text "Dyn"
"#,
    );
    {
        let k = r.kernel();
        let press_node = k.node_by_key(k.find_by_test_id("press")[0]).unwrap();
        assert_eq!(press_node.node_type, exact_kernel::NodeType::Control);
        assert!(press_node.style.mask.has(StyleId::Transition));
        assert!(press_node.style.mask.has(StyleId::PressTransition));
        assert_eq!(press_node.style.transition.0.len(), 1);
        assert!((press_node.style.transition.0[0].duration - 0.28).abs() < 1e-6);
        assert_eq!(press_node.style.press_transition.0.len(), 1);
        assert!((press_node.style.press_transition.0[0].duration - 0.06).abs() < 1e-6);

        let dyn_node = k.node_by_key(k.find_by_test_id("dyn")[0]).unwrap();
        assert!(dyn_node.style.mask.has(StyleId::PressTransition));
        assert!(dyn_node.style.written.has(StyleId::PressTransition));
    }
    press(&mut r, "dyn");
    {
        let k = r.kernel();
        let dyn_node = k.node_by_key(k.find_by_test_id("dyn")[0]).unwrap();
        assert!(!dyn_node.style.mask.has(StyleId::PressTransition));
        assert!(!dyn_node.style.written.has(StyleId::PressTransition));
    }

    // Transition longhands are still refused everywhere; in `:active` the message names the shorthand.
    for longhand in [
        "transition-duration = \"60ms\"",
        "transition-timing-function = \"ease-out\"",
        "transition-delay = \"10ms\"",
        "transition-property = \"translate\"",
        "transition-behavior = \"normal\"",
    ] {
        let on_node = format!(
            "component App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    column press=go\n      :active\n        translate = \"0px 5px\"\n        {longhand}\n"
        );
        let err = contract::compile(&on_node).expect_err(longhand);
        assert_eq!(err.id, "lower-state-row", "{longhand}: {err}");
        assert!(
            err.message.contains("write the `transition` shorthand"),
            "{longhand}: {}",
            err.message
        );
        for in_style in [
            format!("style Press\n  :active\n    {longhand}\n\ncomponent App\n  view\n    column class=Press\n"),
            format!("style Unused\n  :active\n    {longhand}\n\ncomponent App\n  view\n    column\n"),
        ] {
            let err = contract::compile(&in_style).expect_err(longhand);
            assert_eq!(err.id, "lower-unknown-attr", "{longhand}: {err}");
            assert!(
                err.message.contains("write the `transition` shorthand"),
                "{longhand}: {}",
                err.message
            );
        }
    }

    // Other state parts still refuse `transition`.
    for state in ["hover", "focus-visible", "disabled", "checked"] {
        let src = format!(
            "component App\n  state on = false\n  view\n    column disabled=on aria-pressed=on\n      :{state}\n        transition = \"opacity 60ms\"\n"
        );
        assert_eq!(refused(&src), "lower-state-row", ":{state}");
    }

    // Lowering's press transition row is never an author's name.
    for src in [
        "component App\n  view\n    column -exact-press-transition=\"translate 60ms\"\n",
        "style Press\n  -exact-press-transition = \"translate 60ms\"\n\ncomponent App\n  view\n    column class=Press\n",
    ] {
        assert_eq!(refused(src), "lower-unknown-attr", "{src}");
    }

    // Native button limits apply to `:active transition` too (opacity and transforms only, literal).
    for ok in [
        "\"translate 60ms ease-out\"",
        "(on ? \"translate 60ms\" : \"none\")",
    ] {
        let src = format!(
            "component App\n  state on = false\n  action go\n    on = !on\n  view\n    button appearance=\"auto\" press=go\n      :active\n        translate = \"0px 4px\"\n        transition = {ok}\n      text \"OK\"\n"
        );
        assert_eq!(refused(&src), "compiled", "{ok}");
    }
    for bad in ["\"background-color 60ms\"", "\"all 60ms\"", "timing"] {
        let src = format!(
            "component App\n  state timing = \"translate 60ms\"\n  action go\n    timing = timing\n  view\n    button appearance=\"auto\" press=go\n      :active\n        transition = {bad}\n      text \"OK\"\n"
        );
        assert_eq!(refused(&src), "lower-button-style-attr", "{bad}");
    }
    // Invalid transition property in `:active` is still refused by the transition grammar.
    assert_eq!(
        refused(
            "component App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    column press=go\n      :active\n        transition = \"width 60ms\"\n"
        ),
        "lower-attr-value"
    );
}

#[test]
fn a_native_button_checks_transitions_in_present_class_branches() {
    let src = r#"style Timing
  :active
    translate = "0px 5px"
    transition = "translate 60ms"

component App
  state enabled = true
  action toggle
    enabled = !enabled
  view
    button class=(enabled ? Timing : none) transition="translate 280ms" appearance="auto" press=toggle testId="press"
      text "Press"
"#;
    let mut r = booted(src);
    let transitions = |r: &Runner<Source>| {
        let k = r.kernel();
        let node = k.node_by_key(k.find_by_test_id("press")[0]).unwrap();
        assert_eq!(node.node_type, exact_kernel::NodeType::Control);
        [StyleId::Transition, StyleId::PressTransition].map(|id| node.style.written.has(id))
    };
    assert_eq!(transitions(&r), [true; 2]);
    press(&mut r, "press");
    assert_eq!(transitions(&r), [true, false]);
    assert_eq!(
        refused(&src.replace("translate 60ms", "color 60ms")),
        "lower-button-style-attr"
    );
}

/// Issue #3623 (LLP 1121 D8): `select` accepts `:hover` and `:focus-visible`
/// (inline or via a shared field style with `input`), `appearance="none"`
/// controls accept all state parts as author-styled boxes, and remaining
/// native controls still refuse disallowed state parts with element tag, line,
/// style origin, and escape hatches.
#[test]
fn select_hover_focus_and_appearance_none_controls_build() {
    let issue_3623 = r#"style Field
  border-radius=8
  :hover
    border-color="GrayText"
  :focus-visible
    border-color="AccentColor"

component App
  state kind = "a"
  action pick(x: string)
    kind = x
  view
    main
      input class=Field aria-label="Name"
      select class=Field value=kind change=pick aria-label="Kind"
        option value="a"
          text "A"
        option value="b"
          text "B"
"#;
    let plan = contract::compile(issue_3623).unwrap_or_else(|e| panic!("{e}"));
    let mut by_node: std::collections::BTreeMap<u32, Vec<u8>> = Default::default();
    for look in &plan.looks {
        by_node.entry(look.node.0).or_default().push(look.state);
    }
    assert_eq!(by_node.len(), 2, "both input and select carry looks");
    for states in by_node.values() {
        assert_eq!(states.as_slice(), &[1, 2], "hover and focus-visible looks");
    }
    // Inline `:hover` and `:focus-visible` directly under `select` compile too.
    let inline_select = r#"component App
  state kind = "a"
  action pick(x: string)
    kind = x
  view
    select value=kind change=pick aria-label="Kind"
      :hover
        border-color="GrayText"
      :focus-visible
        border-color="AccentColor"
      option value="a"
        text "A"
"#;
    let inline_plan = contract::compile(inline_select).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        inline_plan
            .looks
            .iter()
            .map(|l| l.state)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    // `appearance="none"` controls (direct or via a style) accept all state parts as boxes.
    let bare_controls = r##"style CustomCheck
  appearance="none"
  border="1px solid #888888"
  :hover
    border-color="#ff0000"
  :focus-visible
    border-color="#00aa00"
  :checked
    background-color="#00ff00"

component App
  state on = false
  state level = 50
  state kind = "a"
  state off = false
  action toggle(v: bool)
    on = v
  action slide(v: number)
    level = v
  action pick(v: string)
    kind = v
  view
    main
      input type="checkbox" class=CustomCheck checked=on change=toggle aria-label="Agree"
      input type="range" appearance="none" value=level change=slide aria-label="Level"
        :hover
          opacity=0.8
        :focus-visible
          border-color="#00aa00"
      select appearance="none" value=kind change=pick disabled=off aria-label="Kind"
        :hover
          border-color="#ff0000"
        :disabled
          opacity=0.5
        option value="a"
          text "A"
"##;
    contract::compile(bare_controls).unwrap_or_else(|e| panic!("{e}"));
    // Conditional `appearance` can still render natively, so state parts are refused.
    let cond_bare = r##"component App
  state bare = true
  state on = false
  action toggle(v: bool)
    on = v
  view
    input type="checkbox" appearance=(bare ? "none" : "auto") checked=on change=toggle aria-label="Agree"
      :hover
        border-color="#ff0000"
"##;
    assert_eq!(
        contract::compile(cond_bare).unwrap_err().id,
        "lower-state-target"
    );
    // `@media` switching `appearance` back to native also refuses state parts.
    let media_native = r##"component App
  state on = false
  action toggle(v: bool)
    on = v
  view
    input type="checkbox" appearance="none" checked=on change=toggle aria-label="Agree"
      @media (min-width: 900px)
        appearance="auto"
      :hover
        border-color="#ff0000"
"##;
    assert_eq!(
        contract::compile(media_native).unwrap_err().id,
        "lower-state-target"
    );
    // The cascade decides each width: a later block that sets `none` again
    // over every width the class's `auto` holds leaves the control bare; one
    // that leaves a gap does not.
    for (element_from, bare) in [(500, true), (800, false)] {
        let src = format!(
            "style Wide\n  @media (min-width: 700px)\n    appearance=\"auto\"\n\ncomponent App\n  state on = false\n  action toggle(v: bool)\n    on = v\n  view\n    input type=\"checkbox\" class=Wide appearance=\"none\" checked=on change=toggle aria-label=\"Agree\"\n      @media (min-width: {element_from}px)\n        appearance=\"none\"\n      :hover\n        border-color=\"#ff0000\"\n"
        );
        match contract::compile(&src) {
            Ok(_) => assert!(bare, "native from 700 to {element_from}px must refuse"),
            Err(e) => {
                assert!(!bare, "bare at every width: {e}");
                assert_eq!(e.id, "lower-state-target");
            }
        }
    }
    // A component's typed prop passes its literal, and an `@media` block that
    // covers every width makes a button bare as it does a control.
    let typed_bare = "component App\n  view\n    Check(mode=\"none\")\ncomponent Check\n  props\n    mode: enum<\"auto\", \"none\">\n  view\n    input type=\"checkbox\" appearance=mode aria-label=\"Done\"\n      :hover\n        border-color=\"#ff0000\"\n";
    contract::compile(typed_bare).unwrap_or_else(|e| panic!("{e}"));
    let media_button = "component App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    button press=go\n      @media (min-width: 0px)\n        appearance=\"none\"\n      :hover\n        background-color=\"#ff0000\"\n      text \"Go\"\n";
    contract::compile(media_button).unwrap_or_else(|e| panic!("{e}"));
    // A select or a native button that is a list's row is told the row's way
    // out first, which builds; `appearance="none"` alone the row refuses too.
    for (row, bare) in [
        ("select class=Field value=kind change=pick aria-label=\"Kind\"\n          option value=\"a\"\n            text \"A\"", false),
        ("button class=Field press=pick(\"b\")\n          text \"B\"", true),
    ] {
        let src = format!("style Field\n  :hover\n    border-color=\"GrayText\"\n\ncomponent App\n  state kind = \"a\"\n  action pick(x: string)\n    kind = x\n  view\n    list\n        {row}\n");
        let e = contract::compile(&src).unwrap_err();
        assert_eq!(e.id, "lower-state-target", "{e}");
        assert!(e.message.contains("is a list's row"), "{e}");
        assert_eq!(e.message.contains("appearance=\"none\""), bare, "{e}");
        let mut boxed = src.replace("    list\n", "    list\n      box\n");
        if bare {
            boxed = boxed.replace("class=Field", "class=Field appearance=\"none\"");
        }
        contract::compile(&boxed).unwrap_or_else(|e| panic!("{e}"));
    }
    // Native `select` still refuses `:disabled`, `:active`, and `:checked`.
    for part in [
        ":disabled\n        opacity=0.5",
        ":active\n        opacity=0.8",
        ":checked\n        opacity=0.8",
    ] {
        let src = format!(
            "component App\n  state kind = \"a\"\n  state off = false\n  action pick(v: string)\n    kind = v\n  view\n    select value=kind change=pick disabled=off aria-label=\"Kind\"\n      {part}\n      option value=\"a\"\n        text \"A\"\n"
        );
        let e = contract::compile(&src).unwrap_err();
        assert_eq!(e.id, "lower-state-target", "{part}: {e}");
        assert!(
            e.message.contains("`select` (line 7)") && e.message.contains("appearance=\"none\""),
            "{part}: {e}"
        );
    }
    // Native `button` still refuses base `background-color`/`border-color`/`box-shadow` via
    // NATIVE_ROWS, and refuses `:hover`/`:focus-visible` looks with `lower-state-target`.
    for row in [
        "background-color=\"#ff0000\"",
        "border-color=\"#ff0000\"",
        "box-shadow=\"0 2px 4px #000000\"",
    ] {
        let base_src = format!(
            "component App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    button appearance=\"auto\" press=go {row}\n      text \"Go\"\n"
        );
        assert_eq!(
            contract::compile(&base_src).unwrap_err().id,
            "lower-button-style-attr",
            "{row}"
        );
        let look_src = format!(
            "component App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    button appearance=\"auto\" press=go\n      :hover\n        {row}\n      text \"Go\"\n"
        );
        assert_eq!(
            contract::compile(&look_src).unwrap_err().id,
            "lower-state-target",
            "hover {row}"
        );
    }
    // Date picker without `appearance="none"` still refuses state parts.
    let date_ctrl = "component App\n  state d = \"2026-12-06\"\n  view\n    input type=\"date\" value=d aria-label=\"Due\"\n      :hover\n        border-color=\"#ff0000\"\n";
    let date_err = contract::compile(date_ctrl).unwrap_err();
    assert_eq!(date_err.id, "lower-state-target");
    assert!(date_err.message.contains("`input` (line 4)"), "{date_err}");
}

#[test]
fn a_class_state_part_refused_on_a_control_points_at_the_element() {
    let checkbox = r#"style Field
  border="1px solid -exact-separator"
  :hover
    border-color="GrayText"
  :focus-visible
    border-color="AccentColor"

component App
  state on = false
  action toggle(v: bool)
    on = v
  view
    main
      input type="checkbox" class=Field checked=on change=toggle aria-label="Agree"
"#;
    let e = contract::compile(checkbox).unwrap_err();
    assert_eq!(e.id, "lower-state-target", "{e}");
    assert_eq!((e.span.line, e.span.col), (14, 7), "{e}");
    for phrase in [
        "`input` (line 14)",
        "`:hover`",
        "`style Field` (line 4)",
        "appearance=\"none\"",
        "wrap it in a box",
    ] {
        assert!(e.message.contains(phrase), "missing {phrase:?}: {e}");
    }
    assert!(e.related.is_empty(), "{e}");
    // Slider (`input type="range"`) and conditional class also report element tag, line, and style.
    let conditional = checkbox
        .replace(
            "style Field",
            "style Plain\n  border=\"1px solid -exact-separator\"\n\nstyle Field",
        )
        .replace(
            "input type=\"checkbox\" class=Field checked=on change=toggle aria-label=\"Agree\"",
            "input type=\"range\" class=(on ? Field : Plain) value=50 aria-label=\"Level\"",
        );
    let ce = contract::compile(&conditional).unwrap_err();
    assert_eq!(ce.id, "lower-state-target", "{ce}");
    assert_eq!((ce.span.line, ce.span.col), (17, 7), "{ce}");
    assert!(
        ce.message.contains("`input` (line 17)") && ce.message.contains("`style Field` (line 7)"),
        "{ce}"
    );
    // Two-function `transform` in a style keeps class attribution intact (`class_spans`).
    let two_fn = "style Fancy\n  transform=\"translateX(2px) scale(1.05)\"\n  :hover\n    opacity=0.5\n\ncomponent App\n  view\n    input type=\"checkbox\" class=Fancy aria-label=\"A\"\n";
    let te = contract::compile(two_fn).unwrap_err();
    assert_eq!(te.id, "lower-state-target", "{te}");
    assert_eq!((te.span.line, te.span.col), (8, 5), "{te}");
    assert!(
        te.message.contains("`input` (line 8)") && te.message.contains("`style Fancy` (line 4)"),
        "{te}"
    );
    // Native button, list row, and nested text run from a class report element tag, line, and style.
    let native_btn = "style Btn\n  :hover\n    opacity=0.5\n\ncomponent App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    button class=Btn press=go\n      text \"Go\"\n";
    let be = contract::compile(native_btn).unwrap_err();
    assert_eq!(be.id, "lower-state-target", "{be}");
    assert_eq!((be.span.line, be.span.col), (10, 5), "{be}");
    assert!(
        be.message.contains("`button` (line 10)")
            && be.message.contains("`style Btn` (line 3)")
            && be.message.contains("appearance=\"none\""),
        "{be}"
    );
    let list_row = "style Row\n  :hover\n    opacity=0.5\n\ncomponent App\n  state rows = [\"a\"]\n  view\n    list flex=1\n      for r in rows key=r\n        column class=Row\n          text r\n";
    let re = contract::compile(list_row).unwrap_err();
    assert_eq!(re.id, "lower-state-target", "{re}");
    assert_eq!((re.span.line, re.span.col), (10, 9), "{re}");
    assert!(
        re.message.contains("`column` (line 10)") && re.message.contains("`style Row` (line 3)"),
        "{re}"
    );
    let text_run = "style Glow\n  :hover\n    opacity=0.5\n\ncomponent App\n  view\n    text\n      text \"x\" class=Glow\n";
    let ne = contract::compile(text_run).unwrap_err();
    assert_eq!(ne.id, "lower-state-target", "{ne}");
    assert_eq!((ne.span.line, ne.span.col), (8, 7), "{ne}");
    assert!(
        ne.message.contains("`text` (line 8)") && ne.message.contains("`style Glow` (line 3)"),
        "{ne}"
    );
    // Direct state part on a native control keeps the row's span and names element tag, line, and escape hatches.
    let direct = "component App\n  state on = false\n  view\n    input type=\"checkbox\" checked=on aria-label=\"Agree\"\n      :hover\n        border-color=\"GrayText\"\n";
    let de = contract::compile(direct).unwrap_err();
    assert_eq!(de.id, "lower-state-target", "{de}");
    assert_eq!((de.span.line, de.span.col), (6, 9), "{de}");
    assert!(
        de.message.contains("`:hover` on `input` (line 4)")
            && de.message.contains("appearance=\"none\""),
        "{de}"
    );
    // Imported aliased, unaliased, conditional, and imported-component styles keep authored spelling.
    let dir = Scratch::new(format!("exact2-state-target-alias-{}", std::process::id()));
    let imported = dir.join("action_row.contract");
    let app = dir.join("app.contract");
    std::fs::write(
        &imported,
        "style ActionButton\n  border=\"1px solid -exact-separator\"\n  :hover\n    border-color=\"GrayText\"\n",
    )
    .unwrap();
    let canon = |p: &std::path::Path| std::fs::canonicalize(p).unwrap();
    std::fs::write(
        &app,
        "use ActionButton as Field from \"./action_row.contract\"\n\nstyle ActionButton\n  padding=8\n\ncomponent App\n  view\n    main\n      input type=\"checkbox\" class=Field aria-label=\"Agree\"\n",
    )
    .unwrap();
    let (app_canon, imported_canon) = (canon(&app), canon(&imported));
    let ie = contract::compile_path(&app).unwrap_err();
    assert_eq!(ie.id, "lower-state-target", "{ie}");
    assert_eq!(ie.file.as_deref().map(canon), Some(app_canon), "{ie}");
    assert_eq!((ie.span.line, ie.span.col), (9, 7), "{ie}");
    assert!(
        ie.message.contains("`input` (line 9)")
            && ie
                .message
                .contains("imported class `Field` (`style ActionButton`, line 4)")
            && !ie.message.contains("ActionButton__"),
        "{ie}"
    );
    std::fs::write(
        &app,
        "use ActionButton from \"./action_row.contract\"\n\ncomponent App\n  view\n    main\n      input type=\"checkbox\" class=ActionButton aria-label=\"Agree\"\n",
    )
    .unwrap();
    let ue = contract::compile_path(&app).unwrap_err();
    assert_eq!(ue.id, "lower-state-target", "{ue}");
    assert!(
        ue.message.contains("`input` (line 6)")
            && ue
                .message
                .contains("imported `style ActionButton` (line 4)"),
        "{ue}"
    );
    std::fs::write(
        &imported,
        "style ActionButton\n  border=\"1px solid -exact-separator\"\n  :hover\n    border-color=\"GrayText\"\n\ncomponent Picker\n  view\n    input type=\"checkbox\" class=ActionButton aria-label=\"Agree\"\n",
    )
    .unwrap();
    std::fs::write(
        &app,
        "use Picker from \"./action_row.contract\"\n\nstyle ActionButton\n  padding=8\n\ncomponent App\n  view\n    main\n      Picker()\n",
    )
    .unwrap();
    let oe = contract::compile_path(&app).unwrap_err();
    assert_eq!(oe.id, "lower-state-target", "{oe}");
    assert_eq!(oe.file.as_deref().map(canon), Some(imported_canon), "{oe}");
    assert_eq!((oe.span.line, oe.span.col), (8, 5), "{oe}");
    assert!(
        oe.message.contains("`input` (line 8)")
            && oe.message.contains("`style ActionButton` (line 4)")
            && !oe.message.contains("ActionButton__"),
        "{oe}"
    );
}
