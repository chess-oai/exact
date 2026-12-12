use crate::{EnumTy, Ty, TypeError};
use contract_syntax::{File, Stmt};
use std::fmt::Write as _;

const ROOT: &str = "component App\n  view\n    A()\n\n";
const UNMOUNTED: &str = "component App\n  view\n    text \"App\"\n\n";
const A: &str = r#"component A
  state picked = "idle"
  action pick(x)
    picked = x
  view
    column
      text picked testId="picked"
      B(run=pick)

"#;
const B: &str = r#"component B
  props
    run: action
  state mode: enum<"idle", "busy"> = "busy"
  view
    button "Go" press=run(mode) testId="go"
"#;
const MIDDLE: &str = "component B\n  props\n    run: action\n  view\n    C(go=run)\n\n";

fn mode() -> Ty {
    Ty::Enum(EnumTy::unnamed(vec!["idle".into(), "busy".into()]))
}

fn leaf() -> String {
    B.replace("component B", "component C").replace("run", "go")
}

fn assert_actions(src: &str, mounted: bool, expected: &[(&str, &[Ty])]) {
    let file = contract_syntax::parse(src).unwrap();
    let checked = crate::check_all(&file, false, |_| false, None)
        .unwrap_or_else(|errors| panic!("{errors:?}\n{src}"));
    let index = file.components.iter().position(|c| c.name == "A").unwrap();
    for &(name, params) in expected {
        let authored = file.components[index]
            .actions
            .iter()
            .position(|a| a.name == name)
            .unwrap();
        assert_eq!(checked.types.components[index].actions[authored], params);
        if mounted {
            let lifted = checked
                .expanded
                .root
                .actions
                .iter()
                .position(|a| a.name.split_once('#').is_some_and(|(own, _)| own == name))
                .unwrap();
            // A lifted action's captures of the child's props lead its own.
            let all = &checked.types.components[0].actions[lifted];
            assert_eq!(all[all.len() - params.len()..], *params);
        }
    }
    if !mounted {
        assert!(checked.expanded.root.actions.is_empty());
    }
}

fn assert_pick(src: &str, params: &[Ty], mounted: bool) {
    assert_actions(src, mounted, &[("pick", params)]);
}

fn refused(file: &File) -> Vec<TypeError> {
    crate::check_all(file, false, |_| false, None)
        .err()
        .expect("expected a refusal")
}

fn assert_cannot_infer_x(file: &File, error: &TypeError) {
    let a = file.components.iter().find(|c| c.name == "A").unwrap();
    assert_eq!(error.id, "type-cannot-infer", "{error}");
    assert_eq!(error.span, a.actions[0].params[0].span);
    assert_eq!(
        error.message,
        "cannot infer the type of parameter `x`; write `x: <type>` or call the action from a handler"
    );
}

#[test]
fn a_child_action_takes_the_enum_from_its_prop_caller() {
    for (src, mounted) in [
        (format!("{ROOT}{A}{B}"), true),
        (format!("{ROOT}{B}\n{A}"), true),
        (format!("{UNMOUNTED}{A}{B}"), false),
    ] {
        assert_pick(&src, &[mode()], mounted);
    }
}

#[test]
fn prop_calls_use_their_row_and_action_scopes() {
    let body = B.replace(
        "  view\n    button \"Go\" press=run(mode)",
        "  action sendMode(value)\n    let answer = some(value)\n    if true\n      match answer\n        case some(v)\n          run(v)\n        case none\n          let unused = value\n  view\n    button \"Go\" press=sendMode(mode)",
    );
    let row = B.replace(
        "    button \"Go\" press=run(mode) testId=\"go\"",
        "    for o in [mode] key=o\n      button \"Go\" press=run(o) testId=\"go\"",
    );
    for target in [body, row] {
        assert_pick(&format!("{ROOT}{A}{target}"), &[mode()], true);
    }
}

#[test]
fn forwarding_is_independent_of_component_declaration_order() {
    let leaf = leaf();
    for [first, second, third] in [
        [A, MIDDLE, &leaf],
        [A, &leaf, MIDDLE],
        [MIDDLE, A, &leaf],
        [MIDDLE, &leaf, A],
        [&leaf, A, MIDDLE],
        [&leaf, MIDDLE, A],
    ] {
        assert_pick(
            &format!("{ROOT}{first}\n{second}\n{third}"),
            &[mode()],
            true,
        );
    }
}

#[test]
fn an_action_prop_can_be_forwarded_with_more_curried_arguments() {
    let a = A
        .replace("pick(x)", "pick(n, label, x)")
        .replace("picked = x", "picked = `${n} ${label} ${x}`")
        .replace("B(run=pick)", "for n in [2] key=n\n        B(run=pick(n))");
    let middle = MIDDLE.replace(
        "    C(go=run)",
        "    match some(\"L\")\n      case some(label)\n        C(go=run(label))\n      case none\n        text \"None\"",
    );
    assert_pick(
        &format!("{ROOT}{a}{middle}{}", leaf()),
        &[Ty::Number, Ty::String, mode()],
        true,
    );
}

#[test]
fn prop_handlers_type_payloads_and_the_optional_event_record() {
    for (handler, params, action) in [
        ("input change=run", vec![Ty::String], "pick(x)"),
        (
            "input type=\"checkbox\" change=run",
            vec![Ty::Bool],
            "pick(x)",
        ),
        (
            "input change=run",
            vec![Ty::String, Ty::Record("InputEvent".into())],
            "pick(x, event)",
        ),
    ] {
        let a = A
            .replace("pick(x)", action)
            .replace("picked = x", "picked = `${x}`");
        let b = format!("component B\n  props\n    run: action\n  view\n    {handler}\n");
        assert_pick(&format!("{ROOT}{a}{b}"), &params, true);
    }
}

#[test]
fn a_handler_types_the_caller_before_its_body_types_the_helper() {
    let a = A.replace(
        "    picked = x",
        "    helper(x)\n  action helper(x)\n    picked = x",
    );
    assert_actions(
        &format!("{ROOT}{a}{B}"),
        true,
        &[("pick", &[mode()]), ("helper", &[mode()])],
    );
}

#[test]
fn all_view_handlers_type_parameters_before_any_child_body() {
    // B's earlier use contains a body call. C's view handler supplies the enum first.
    let a = A
        .replace("B(run=pick)", "B(run=pick)\n      C(go=pick)")
        .replace(
            "  state picked = \"idle\"",
            "  state picked: enum<\"idle\", \"busy\"> = \"idle\"",
        );
    let b = "component B\n  props\n    run: action\n  action sendMode\n    run(\"idle\")\n  view\n    button \"Go\" press=sendMode\n";
    assert_pick(&format!("{ROOT}{a}{b}\n{}", leaf()), &[mode()], true);
}

#[test]
fn an_own_call_is_rechecked_against_the_expanded_parameter_types() {
    // The expanded handler types x as string. The authored call passes a number.
    let a = A
        .replace("pick(x)", "pick(x, y)")
        .replace("picked = x", "picked = `${x}`\n    let unused = y")
        .replace("  view", "  action local\n    pick(123, none)\n  view");
    let b = B.replace("run(mode)", "run(\"hello\", some(1))");
    let file = contract_syntax::parse(&format!("{ROOT}{a}{b}")).unwrap();
    let Stmt::Command { args, .. } = &file.components[1].actions[1].body[0] else {
        panic!("expected the authored call to pick");
    };
    let errors = refused(&file);
    assert_eq!(errors[0].id, "type-argument", "{errors:?}");
    assert_eq!(errors[0].message, "`pick` expects `string`, given `number`");
    assert_eq!(errors[0].span, args[0].span());
}

#[test]
fn a_control_type_supplied_as_a_literal_types_its_payload() {
    // Substituting kind yields a checkbox before the event's payload is typed.
    let a = A
        .replace("B(run=pick)", "B(run=pick, kind=\"checkbox\")")
        .replace("picked = x", "picked = `${x}`");
    let b = "component B\n  props\n    run: action\n    kind: string\n  view\n    input type=kind change=run\n";
    assert_pick(&format!("{ROOT}{a}{b}"), &[Ty::Bool], true);
}

#[test]
fn swapping_prop_arguments_keeps_the_view_handler_order() {
    // Both props invoke pick. The enum handler precedes the literal in the view.
    let b = B.replace("    run: action", "    first: action\n    second: action").replace(
        "    button \"Go\" press=run(mode) testId=\"go\"",
        "    column\n      button \"Second\" press=second(mode)\n      button \"First\" press=first(\"busy\")",
    );
    for binding in ["B(first=pick, second=pick)", "B(second=pick, first=pick)"] {
        let a = A.replace("B(run=pick)", binding);
        assert_pick(&format!("{ROOT}{a}{b}"), &[mode()], true);
    }
}

#[test]
fn a_derive_can_forward_an_action_prop() {
    let middle = MIDDLE
        .replace("  view", "  derive forward = run\n  view")
        .replace("go=run", "go=forward");
    assert_pick(&format!("{ROOT}{A}{middle}{}", leaf()), &[mode()], true);
}

#[test]
fn an_injected_action_is_typed_by_its_descendants_handler() {
    let a = A
        .replace("  view", "  provide\n    run = pick\n  view")
        .replace("B(run=pick)", "B()");
    let b = B.replace("  props", "  inject");
    assert_pick(&format!("{ROOT}{a}{b}"), &[mode()], true);
}

#[test]
fn a_discarded_slot_fill_supplies_no_handler_types() {
    // Discard never places its fill, so C's number handler cannot type pick.
    let a = A.replace(
        "      B(run=pick)",
        "      Discard()\n        C(go=pick)\n      B(run=pick)",
    );
    let discard = "component Discard\n  slot\n  view\n    text \"Empty\"\n";
    let fill = leaf().replace("go(mode)", "go(1)");
    assert_pick(&format!("{ROOT}{a}{discard}\n{fill}\n{B}"), &[mode()], true);
}

#[test]
fn substitution_retains_an_enum_passed_through_a_string_prop() {
    // The child's own `nav` is not the router's slot, which only the app's
    // root reads.
    let a = A
        .replace(
            "  state picked",
            "  state nav: enum<\"idle\", \"busy\"> = \"busy\"\n  state picked",
        )
        .replace("B(run=pick)", "B(run=pick, mode=nav)");
    let b = B.replace(
        "  state mode: enum<\"idle\", \"busy\"> = \"busy\"",
        "    mode: string",
    );
    let routes = "routes nav\n  home \"/\"\n\n";
    assert_pick(&format!("{routes}{ROOT}{a}{b}"), &[mode()], true);
}

#[test]
fn a_literal_compared_with_a_substituted_enum_is_the_used_components_to_judge() {
    // `value == "other"` is legal in `B`, where `value` is a string. It
    // types `x`, and it does not stop the handlers after it.
    let a = A
        .replace(
            "  state picked = \"idle\"",
            "  state mode: enum<\"idle\", \"busy\"> = \"busy\"\n  state picked = false",
        )
        .replace("B(run=pick)", "B(value=mode, run=pick)");
    let b = "component B\n  props\n    value: string\n    run: action\n  view\n    button \"Go\" press=run(value == \"other\")\n";
    assert_pick(&format!("{ROOT}{a}{b}"), &[Ty::Bool], true);

    let a = A
        .replace(
            "  state picked = \"idle\"",
            "  state mode: enum<\"idle\", \"busy\"> = \"busy\"\n  state picked = \"idle\"\n  action note(flag: bool)\n    let unused = flag",
        )
        .replace("B(run=pick)", "B(value=mode, onFlag=note, run=pick)");
    let b = B
        .replace("    run: action", "    value: string\n    onFlag: action\n    run: action")
        .replace(
            "    button \"Go\"",
            "    column\n      button \"Check\" press=onFlag(value == \"other\")\n      button \"Go\"",
        );
    assert_actions(&format!("{ROOT}{a}{b}"), true, &[("pick", &[mode()])]);
}

#[test]
fn what_a_component_below_injects_from_above_the_child_has_its_declared_type() {
    // `Header`'s handler captures its injected `theme`, ahead of `B`'s.
    let root = "component App\n  state theme = \"dark\"\n  provide\n    theme = theme\n  view\n    A()\n\n";
    let a = A.replace("      B(run=pick)", "      Header()\n      B(run=pick)");
    let header = "component Header\n  inject\n    theme: string\n  state clicks = 0\n  action bump\n    clicks = clicks + 1\n  view\n    button theme press=bump\n\n";
    assert_pick(&format!("{root}{a}{header}{B}"), &[mode()], true);

    // `B` passes what it injects.
    let root = "component App\n  state mode: enum<\"idle\", \"busy\"> = \"busy\"\n  provide\n    mode = mode\n  view\n    A()\n\n";
    let b = B.replace(
        "  state mode: enum<\"idle\", \"busy\"> = \"busy\"",
        "  inject\n    mode: enum<\"idle\", \"busy\">",
    );
    assert_pick(&format!("{root}{A}{b}"), &[mode()], true);
}

#[test]
fn an_inject_from_above_that_a_descendant_shadows_with_another_type_still_types_the_action() {
    // `B` injects `val` from above `A` and provides another to `C`: the
    // path-aware walk sees `C`'s `val` is shadowed by `B`'s `provide`, so
    // `B`'s escape inject supplies `enum<"idle", "busy">` whichever is
    // declared first.
    let root = "component App\n  state mode: enum<\"idle\", \"busy\"> = \"busy\"\n  provide\n    val = mode\n  view\n    A()\n\n";
    let b = "component B\n  props\n    run: action\n  inject\n    val: enum<\"idle\", \"busy\">\n  state n = 1\n  provide\n    val = n\n  view\n    column\n      C()\n      button \"Go\" press=run(val)\n\n";
    let c = "component C\n  inject\n    val: number\n  view\n    text `${val}`\n\n";
    for below in [format!("{c}{b}"), format!("{b}{c}")] {
        assert_pick(&format!("{root}{A}{below}"), &[mode()], true);
    }
}

#[test]
fn a_childs_own_props_and_annotations_stay_as_written() {
    // `A`'s `label` is a capture of the lifted `pick`, and no parameter of
    // the promoted one; `tag`'s annotation stands, and `x` completes what
    // `A`'s own handler began.
    let root = ROOT.replace("A()", "A(label=\"L\")");
    let a = A
        .replace("component A\n", "component A\n  props\n    label: string\n")
        .replace("pick(x)", "pick(tag: string, x)")
        .replace("picked = x", "picked = `${label}${tag}`\n    let unused = x")
        .replace(
            "      B(run=pick)",
            "      button \"Own\" press=pick(\"own\", none)\n      Card()\n        B(run=pick(\"b\"))",
        );
    let card = "component Card\n  slot\n  view\n    column\n      children\n\n";
    let b = B.replace("run(mode)", "run(some(mode))");
    assert_pick(
        &format!("{root}{a}{card}{b}"),
        &[Ty::String, Ty::Option(Box::new(mode()))],
        true,
    );
}

#[test]
fn a_check_that_is_dropped_or_run_again_leaves_no_length_read() {
    // Expanded under `A`, `item.length` reads `Rec`'s field; in `B` it
    // counts a string. `B`'s own check must not meet the first.
    let head = "shape Rec\n  length: number\n\n";
    let a = A
        .replace(
            "  state picked",
            "  state r = Rec(length=1)\n  state picked",
        )
        .replace("B(run=pick)", "B(item=r, run=pick)");
    let b = B
        .replace("    run: action", "    item: string\n    run: action")
        .replace("  view", "  derive n = item.length\n  view");
    for children in [format!("{a}{b}"), format!("{b}\n{a}")] {
        let file = contract_syntax::parse(&format!("{head}{ROOT}{children}")).unwrap();
        let errors = refused(&file);
        assert_eq!(errors[0].id, "type-prop", "{errors:?}");
        assert_eq!(errors[0].message, "`item` expects `string`, given `Rec`");
    }

    // `x.length` counts a string in the first check of `A` and reads
    // `Rec`'s field in the second.
    let a = A
        .replace("  state picked = \"idle\"", "  state picked = 0")
        .replace("pick(x)", "pick(x, y)")
        .replace("picked = x", "picked = x.length\n    let unused = y")
        .replace(
            "      B(run=pick)",
            "      B(run=pick)\n      button \"Own\" press=pick(\"hello\", none)",
        );
    let b = B
        .replace(
            "  state mode: enum<\"idle\", \"busy\"> = \"busy\"",
            "  state r = Rec(length=1)",
        )
        .replace("run(mode)", "run(r, some(1))");
    let file = contract_syntax::parse(&format!("{head}{ROOT}{a}{b}")).unwrap();
    let errors = refused(&file);
    assert_eq!(errors[0].id, "type-argument", "{errors:?}");
    assert_eq!(errors[0].message, "`pick` expects `Rec`, given `string`");
}

#[test]
fn a_child_that_reaches_the_apps_root_is_not_expanded() {
    // `App`'s `toString(mode)` is the standard function; expanded under
    // `A` it would read as `A`'s action of that name.
    let src = r#"component App
  inject
    run: action
  state mode: enum<"idle", "busy"> = "busy"
  view
    button "Go" press=run(toString(mode))

component A
  state out = ""
  action pick(x)
    out = x
  action toString(s: string)
    out = s
  provide
    run = pick
  view
    App()
"#;
    let file = contract_syntax::parse(src).unwrap();
    assert_cannot_infer_x(&file, &refused(&file)[0]);
}

#[test]
fn an_unused_prop_cannot_type_an_action_at_any_depth() {
    let a = A.replace("B(run=pick)", "B(run=pick(2))");
    let unused = B.replace(" press=run(mode)", "");
    let leaf = unused
        .replace("component B", "component C")
        .replace("run:", "go:");
    for src in [
        format!("{ROOT}{A}{unused}"),
        format!("{ROOT}{a}{MIDDLE}{leaf}"),
    ] {
        let file = contract_syntax::parse(&src).unwrap();
        assert_cannot_infer_x(&file, &refused(&file)[0]);
    }
}

#[test]
fn a_bound_input_type_leaves_the_payload_untyped_and_names_the_authored_action() {
    let b = "component B\n  props\n    run: action\n    kind: string\n  view\n    input type=kind change=run\n";
    let a = A.replace("B(run=pick)", "B(run=pick, kind=picked)");
    let file = contract_syntax::parse(&format!("{ROOT}{a}{b}")).unwrap();
    let errors = refused(&file);
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert_cannot_infer_x(&file, &errors[0]);
    assert_eq!(errors[1].id, "type-cannot-infer");
    assert_eq!(
        errors[1].message,
        "cannot infer what `change=` carries to `pick`: this `input`'s `type` is neither a literal nor a choice between text fields' (`shown ? \"text\" : \"password\"`)"
    );
}

fn assert_root_and_child_cannot_infer_x(subtree: &str) {
    for root in [ROOT, UNMOUNTED, ""] {
        let file = contract_syntax::parse(&format!("{root}{subtree}")).unwrap();
        assert_cannot_infer_x(&file, &refused(&file)[0]);
    }
}

#[test]
fn a_prop_handler_reads_state_before_later_writes_complete_its_type() {
    let a = A.replace("picked = x", "let unused = x");
    let b = r#"component B
  props
    run: action
  state v = none
  action set(x)
    v = some(x)
  view
    column
      button "Set" press=set("a")
      button "Go" press=run(v)
"#;
    assert_root_and_child_cannot_infer_x(&format!("{a}{b}"));
}

#[test]
fn a_later_action_body_call_does_not_retype_an_earlier_relay() {
    let a = A.replace("picked = x", "let unused = x");
    let b = r#"component B
  props
    run: action
  action relay(value)
    run(value)
  view
    C(go=relay)

component C
  props
    go: action
  action sendMode(value)
    go(value)
  state mode: enum<"idle", "busy"> = "busy"
  view
    button "Go" press=sendMode(mode)
"#;
    assert_root_and_child_cannot_infer_x(&format!("{a}{b}"));
}

#[test]
fn recursive_uses_supply_no_types() {
    let root = "component App\n  action idle\n    let unused = 0\n  view\n    A(again=idle)\n\n";
    let a = A
        .replace("component A\n", "component A\n  props\n    again: action\n")
        .replace("      B(run=pick)", "      B(run=pick)\n      B(run=again)");
    let b = "component B\n  props\n    run: action\n  view\n    A(again=run)\n";
    let file = contract_syntax::parse(&format!("{root}{a}{b}")).unwrap();
    let errors = refused(&file);
    assert_cannot_infer_x(&file, &errors[0]);
    assert!(
        errors.iter().any(|e| {
            e.id == "syntax-inline-depth"
                && e.message
                    .starts_with("component `A` uses itself (through `B`)")
        }),
        "{errors:?}"
    );
}

#[test]
fn a_chain_of_relays_deeper_than_uses_may_nest_is_refused() {
    let mut source = UNMOUNTED.to_owned();
    for i in 0..40 {
        let next = i + 1;
        writeln!(
            source,
            "component C{i}\n  props\n    run: action\n  action relay(value)\n    run(value)\n  action seed\n    relay(none)\n  view\n    C{next}(run=relay)\n"
        )
        .unwrap();
    }
    source.push_str(
        "component C40\n  props\n    run: action\n  view\n    button \"Go\" press=run(some(\"leaf\"))\n",
    );
    let file = contract_syntax::parse(&source).unwrap();
    assert_eq!(refused(&file)[0].id, "type-cannot-infer");
}

#[test]
fn a_promoted_child_can_have_a_slot() {
    let root = ROOT.replace("    A()", "    A()\n      text \"Fill\"");
    let a = A
        .replace("component A\n", "component A\n  slot\n")
        .replace("      B(run=pick)", "      children\n      B(run=pick)");
    assert_pick(&format!("{root}{a}{B}"), &[mode()], true);
}

#[test]
fn a_promoted_child_can_inject_an_action_from_above_its_subtree() {
    let root = ROOT.replace(
        "  view",
        "  action close\n    let unused = 0\n  provide\n    dismiss = close\n  view",
    );
    let a = A
        .replace(
            "component A\n",
            "component A\n  inject\n    dismiss: action\n",
        )
        .replace(
            "text picked testId=\"picked\"",
            "button \"Close\" press=dismiss",
        );
    assert_pick(&format!("{root}{a}{B}"), &[mode()], true);
}

#[test]
fn a_childs_own_derive_forwards_its_untyped_action_without_widening() {
    let a = A
        .replace("  view", "  derive forward = pick\n  view")
        .replace("B(run=pick)", "B(run=forward)");
    for (root, mounted) in [(ROOT, true), (UNMOUNTED, false)] {
        assert_pick(&format!("{root}{a}{B}"), &[mode()], mounted);
    }

    // With a second direct caller passing a plain string after the derive
    // caller, the child's inferred type stays the narrower enum (matching the
    // root) instead of widening to `string`.
    let a_both = A
        .replace("  view", "  derive forward = pick\n  view")
        .replace("B(run=pick)", "B(run=forward)\n      C(go=pick)");
    let c = "component C\n  props\n    go: action\n  view\n    button \"C\" press=go(\"busy\")\n";
    for (root, mounted) in [(ROOT, true), (UNMOUNTED, false)] {
        assert_pick(&format!("{root}{a_both}{B}\n{c}"), &[mode()], mounted);
    }
}

#[test]
fn two_escape_injects_with_compatible_types_take_the_narrower_type() {
    let root = "component App\n  state mode: enum<\"idle\", \"busy\"> = \"busy\"\n  provide\n    val = mode\n  view\n    A()\n\n";
    let a = A.replace("B(run=pick)", "D()\n      B(run=pick)");
    let b = B
        .replace(
            "  state mode: enum<\"idle\", \"busy\"> = \"busy\"",
            "  inject\n    val: enum<\"idle\", \"busy\">",
        )
        .replace("run(mode)", "run(val)");
    let d = "component D\n  inject\n    val: string\n  view\n    text val\n\n";
    for below in [format!("{d}{b}"), format!("{b}{d}")] {
        assert_pick(&format!("{root}{a}{below}"), &[mode()], true);
    }
}

#[test]
fn a_literal_supplied_by_the_childs_own_mount_types_its_input_payload() {
    // Passed through `A(kind="checkbox")` to `B(kind=kind)` -> `input type=kind`.
    let root = "component App\n  view\n    A(kind=\"checkbox\")\n\n";
    let a = A
        .replace("component A\n", "component A\n  props\n    kind: string\n")
        .replace("picked = x", "picked = `${x}`")
        .replace("B(run=pick)", "B(run=pick, kind=kind)");
    let b = "component B\n  props\n    run: action\n    kind: string\n  view\n    input type=kind change=run\n";
    assert_pick(&format!("{root}{a}{b}"), &[Ty::Bool], true);

    // Handled directly inside `A`'s own view (`input type=kind change=pick`).
    let a_direct = A
        .replace("component A\n", "component A\n  props\n    kind: string\n")
        .replace("picked = x", "picked = `${x}`")
        .replace("B(run=pick)", "input type=kind change=pick");
    assert_pick(&format!("{root}{a_direct}"), &[Ty::Bool], true);

    // Forwarded transitively through an intermediate component `Mid(k="checkbox")`.
    let root_mid = "component App\n  view\n    Mid(k=\"checkbox\")\n\ncomponent Mid\n  props\n    k: string\n  view\n    A(kind=k)\n\n";
    assert_pick(&format!("{root_mid}{a}{b}"), &[Ty::Bool], true);
}

#[test]
fn an_unmounted_child_keeps_single_pass_parity_with_the_mounted_root() {
    // State write `v = some(x)` settles only after view handlers run, so a
    // sibling view handler `relay(v)` cannot infer `y` in the root's single
    // pass (LLP 1088 §9.2) — nor when `A` is unmounted.
    let a_state = r#"component A
  state v = none
  action pick(x)
    v = some(x)
  action relay(y)
    let unused = y
  view
    column
      B(run=pick)
      button "Relay" press=relay(v)

"#;
    for root in [ROOT, UNMOUNTED] {
        let file = contract_syntax::parse(&format!("{root}{a_state}{B}")).unwrap();
        let errors = refused(&file);
        assert!(
            errors
                .iter()
                .any(|e| { e.id == "type-cannot-infer" && e.message.contains("parameter `y`") }),
            "{root}: {errors:?}"
        );
    }

    // Earlier action body `first(y)` calls `second(y)` before `pick(x)` calls
    // `first(x)`: one pass types `first`, leaving `second` untyped on both
    // mounted and unmounted programs.
    let a_call = r#"component A
  action first(y)
    second(y)
  action second(z)
    let unused = z
  action pick(x)
    first(x)
  view
    B(run=pick)

"#;
    for root in [ROOT, UNMOUNTED] {
        let file = contract_syntax::parse(&format!("{root}{a_call}{B}")).unwrap();
        let errors = refused(&file);
        assert!(
            errors
                .iter()
                .any(|e| { e.id == "type-cannot-infer" && e.message.contains("parameter `z`") }),
            "{root}: {errors:?}"
        );
    }
}

#[test]
fn a_promoted_check_refusal_does_not_put_child_cannot_infer_ahead_of_the_real_error() {
    // `B` references an unknown name in `run(missing)`, stopping the promoted
    // check from typing `pick(x)`. The real `type-unknown-name` refusal must
    // precede `A`'s cascade `type-cannot-infer`.
    let b = "component B\n  props\n    run: action\n  view\n    button \"Go\" press=run(missing)\n";
    let file = contract_syntax::parse(&format!("{ROOT}{A}{b}")).unwrap();
    let errors = refused(&file);
    assert_eq!(errors[0].id, "type-unknown-name", "{errors:?}");
    assert!(errors[0].message.contains("missing"), "{errors:?}");

    // Same when `App` provides the wrong type for an inject `B` passes to `run`.
    let root_bad = "component App\n  state n = 1\n  provide\n    val = n\n  view\n    A()\n\n";
    let b_inject = "component B\n  props\n    run: action\n  inject\n    val: string\n  view\n    button \"Go\" press=run(val)\n";
    let a_bad = A.replace("B(run=pick)", "B(run=pick)\n      D()");
    let d_conflict = "component D\n  inject\n    val: number\n  view\n    text `${val}`\n";
    let file = contract_syntax::parse(&format!("{root_bad}{a_bad}{b_inject}{d_conflict}")).unwrap();
    let errors = refused(&file);
    assert_ne!(errors[0].id, "type-cannot-infer", "{errors:?}");
}
