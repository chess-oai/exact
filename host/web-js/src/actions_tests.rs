//! What a release build keeps of the plan's actions and how it names them (actions.rs).

/// A release build's action trap label is built by `namedActions` when it traps, a component's naming
/// its row in place of its owner's 64-hex SHA-256: one label string a use cost the app 108 KB of brotli.
/// Development keeps the runner's text in the body.
#[test]
fn release_action_labels_are_built_on_the_trap_path_and_name_the_row() {
    let plan = contract::compile("component App\n  view\n    Pill()\ncomponent Pill\n  state n = 1\n  action grow\n    n = range(n).length\n  view\n    button press=grow\n      text \"grow\"\n").unwrap();
    let full = plan
        .actions
        .iter()
        .map(|r| plan.str(r.name))
        .find(|n| n.starts_with("grow#"))
        .unwrap();
    let release = crate::emit::emit(&plan, false, false).unwrap().js;
    let dev = crate::emit::emit(&plan, true, false).unwrap().js;
    assert!(
        dev.contains(&serde_json::to_string(&format!("action {full:?}")).unwrap()),
        "{dev}"
    );
    assert!(!release.contains(&full[5..]), "{release}");
    assert!(release.contains("namedActions(\"grow#*\",$E)"), "{release}");
}

/// A release build declares only the actions something names: a component use wires few of its component's
/// actions (most of the app's ButtonCore uses never call `release`), and each declared one is code to parse.
/// The table keeps every row (`!` for a dropped one), so a trap still names the row of the action that ran.
#[test]
fn a_release_build_drops_the_actions_nothing_names() {
    let src = "component App\n  view\n    column\n      Pill(wired=true)\n      Pill(wired=false)\ncomponent Pill\n  props\n    wired: bool\n  state n = 1\n  action unwired\n    n = 2\n  action grow\n    n = range(n).length\n  view\n    button press=grow\n      text \"grow\"\n";
    let plan = contract::compile(src).unwrap();
    let release = crate::emit::emit(&plan, false, false).unwrap().js;
    let dev = crate::emit::emit(&plan, true, false).unwrap().js;
    let declared = |js: &str| js.matches("const a_").count();
    assert_eq!(declared(&dev), plan.actions.len(), "{dev}");
    assert!(declared(&release) < plan.actions.len(), "{release}");
    let table = release
        .split("namedActions(\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    assert_eq!(table.split(' ').count(), plan.actions.len(), "{release}");
    let (row, _) = (table.split(' ').enumerate())
        .find(|(_, n)| n.starts_with("grow"))
        .unwrap();
    assert!(table.split(' ').any(|n| n == "!"), "{release}");
    assert!(release.contains(&format!("const a_{row}=")), "{release}");
}

/// An action body's string may hold `;const a_`: each action stays its own entry, so the
/// next ones keep their rows and the literal stays whole.
#[test]
fn an_action_string_holding_declaration_text_keeps_every_row() {
    let src = "component App\n  state s = \"\"\n  action odd\n    s = \";const a_2=act(()=>{});\"\n  action unnamed\n    s = \"x\"\n  action plain\n    s = \"y\"\n  view\n    column\n      button press=odd testId=\"odd\"\n        text \"odd\"\n      button press=plain testId=\"plain\"\n        text s\n";
    let plan = contract::compile(src).unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    let row = |name: &str| {
        plan.actions
            .iter()
            .position(|r| plan.str(r.name) == name)
            .unwrap()
    };
    let declared = |i: usize| js.matches(&format!("const a_{i}=")).count();
    assert_eq!(
        (row("odd"), row("unnamed"), row("plain")),
        (0, 1, 2),
        "{js}"
    );
    // The literal's own text is the one `a_2` declaration-looking string; the real a_2 is declared too.
    assert_eq!(declared(0), 1, "{js}");
    assert_eq!(declared(1), 0, "{js}");
    assert_eq!(declared(2), 2, "{js}");
    assert!(
        js.contains(";const a_2=act(()=>{});\""),
        "the literal is whole: {js}"
    );
}

/// A plan whose only trapping action nothing names keeps no trap label, commit-trap report or table.
#[test]
fn dropped_trapping_actions_leave_no_table_or_trap_reports() {
    let plan = contract::compile("component App\n  view\n    Pill()\ncomponent Pill\n  state n = 1\n  action grow\n    n = range(n).length\n  view\n    text \"x\"\n").unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    assert!(!out.js.contains("namedActions("), "{}", out.js);
    assert!(!out.js.contains("$E"), "{}", out.js);
    assert!(
        out.names.contains("export const commitTraps=false;"),
        "{}",
        out.names
    );
}
