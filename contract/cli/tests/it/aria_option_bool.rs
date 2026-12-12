//! Optional-bool ARIA attribute lowering and runtime tests (LLP 1021, #2780).

use crate::source::{boxed, NoData, Source};
use exact_kernel::{Kernel, PropId};
use exact_runner::{Event, Runner};

fn boot(src: &str) -> Runner<Source> {
    Runner::boot(
        contract::compile(src).unwrap_or_else(|e| panic!("{e}")),
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn view_of(r: &Runner<Source>, test_id: &str) -> u32 {
    let key = r.kernel().find_by_test_id(test_id)[0];
    r.kernel().node_by_key(key).unwrap().id
}

/// Issue #2780 (part 2): all 9 bool ARIA attributes and all 4 bool-accepting
/// string ARIA attributes admit `option<bool>` (`none` clears/omits the prop
/// silently; `some(b)` sets the bool or `"true"`/`"false"`), `:checked` holds
/// only on `some(true)`, and non-bool options or non-admitting props are refused.
#[test]
fn optional_bool_aria_attributes_set_clear_and_drive_checked_state() {
    let mut r = boot(
        r##"component App
  state opt: option<bool> = none
  state hasChildren = false
  state open = false
  action toFalse
    opt = some(false)
    hasChildren = true
    open = false
  action toTrue
    opt = some(true)
    hasChildren = true
    open = true
  action clear
    opt = none
    hasChildren = false
  view
    column
      button "False" press=toFalse testId="to-false"
      button "True" press=toTrue testId="to-true"
      button "Clear" press=clear testId="clear"
      column role="listbox" testId="lit-none" aria-checked=none aria-selected=none aria-expanded=none aria-disabled=none aria-busy=none aria-hidden=none aria-modal=none aria-required=none aria-atomic=none aria-multiselectable=none aria-readonly=none aria-pressed=none aria-invalid=none aria-haspopup=none aria-current=none
      column role="listbox" testId="lit-true" aria-checked=some(true) aria-selected=some(true) aria-expanded=some(true) aria-disabled=some(true) aria-busy=some(true) aria-hidden=some(true) aria-modal=some(true) aria-required=some(true) aria-atomic=some(true) aria-multiselectable=some(true) aria-readonly=some(true) aria-pressed=some(true) aria-invalid=some(true) aria-haspopup=some(true) aria-current=some(true)
      column role="listbox" testId="lit-false" aria-checked=some(false) aria-selected=some(false) aria-expanded=some(false) aria-disabled=some(false) aria-busy=some(false) aria-hidden=some(false) aria-modal=some(false) aria-required=some(false) aria-atomic=some(false) aria-multiselectable=some(false) aria-readonly=some(false) aria-pressed=some(false) aria-invalid=some(false) aria-haspopup=some(false) aria-current=some(false)
      column role="listbox" testId="dyn" aria-checked=opt aria-selected=opt aria-expanded=opt aria-disabled=opt aria-busy=opt aria-hidden=opt aria-modal=opt aria-required=opt aria-atomic=opt aria-multiselectable=opt aria-readonly=opt aria-pressed=opt aria-invalid=opt aria-haspopup=opt aria-current=opt
      text "notes.txt" role="treeitem" aria-expanded=(hasChildren ? some(open) : none) testId="leaf"
      box role="checkbox" aria-checked=opt background-color="#111111" testId="chk-box"
        :checked
          background-color = "#222222"
      box role="option" aria-selected=opt background-color="#111111" testId="sel-box"
        :checked
          background-color = "#333333"
      box role="button" aria-pressed=opt background-color="#111111" testId="prs-box"
        :checked
          background-color = "#444444"
      box role="checkbox" aria-checked=none background-color="#111111" testId="none-box"
        :checked
          background-color = "#555555"
"##,
    );
    let bool_props = [
        PropId::AccessibilitySelected,
        PropId::AccessibilityExpanded,
        PropId::AccessibilityDisabled,
        PropId::AccessibilityBusy,
        PropId::AccessibilityElementsHidden,
        PropId::AccessibilityModal,
        PropId::AccessibilityRequired,
        PropId::AccessibilityAtomic,
        PropId::AccessibilityMultiselectable,
        PropId::AccessibilityReadOnly,
    ];
    let str_props = [
        PropId::AccessibilityChecked,
        PropId::AccessibilityPressed,
        PropId::AccessibilityInvalid,
        PropId::AccessibilityHasPopup,
        PropId::AccessibilityCurrent,
    ];
    let check_all = |r: &Runner<Source>, id: &str, want: Option<bool>| {
        let node = r.kernel().node(view_of(r, id)).unwrap();
        for p in bool_props {
            assert_eq!(node.props.bool(p), want, "{id} {p:?}");
        }
        let want_str = want.map(|b| if b { "true" } else { "false" });
        for p in str_props {
            assert_eq!(node.props.str(p), want_str, "{id} {p:?}");
        }
    };
    let bg = |r: &Runner<Source>, id: &str| {
        r.kernel()
            .node(view_of(r, id))
            .unwrap()
            .style
            .background_color
    };
    let rgb = |v: u8| Some(exact_kernel::Color::rgba(v, v, v, 255).into());

    check_all(&r, "lit-none", None);
    check_all(&r, "lit-true", Some(true));
    check_all(&r, "lit-false", Some(false));
    check_all(&r, "dyn", None);
    assert_eq!(
        r.kernel()
            .node(view_of(&r, "leaf"))
            .unwrap()
            .props
            .bool(PropId::AccessibilityExpanded),
        None
    );
    assert_eq!(bg(&r, "chk-box"), rgb(0x11));
    assert_eq!(bg(&r, "sel-box"), rgb(0x11));
    assert_eq!(bg(&r, "prs-box"), rgb(0x11));
    assert_eq!(bg(&r, "none-box"), rgb(0x11));

    let dyn_id = view_of(&r, "dyn");
    let to_false = view_of(&r, "to-false");
    let to_true = view_of(&r, "to-true");
    let clear = view_of(&r, "clear");

    r.dispatch(to_false, Event::Press).unwrap();
    assert_eq!(view_of(&r, "dyn"), dyn_id);
    check_all(&r, "dyn", Some(false));
    assert_eq!(
        r.kernel()
            .node(view_of(&r, "leaf"))
            .unwrap()
            .props
            .bool(PropId::AccessibilityExpanded),
        Some(false)
    );
    assert_eq!(bg(&r, "chk-box"), rgb(0x11));
    assert_eq!(bg(&r, "sel-box"), rgb(0x11));
    assert_eq!(bg(&r, "prs-box"), rgb(0x11));

    r.dispatch(to_true, Event::Press).unwrap();
    assert_eq!(view_of(&r, "dyn"), dyn_id);
    check_all(&r, "dyn", Some(true));
    assert_eq!(
        r.kernel()
            .node(view_of(&r, "leaf"))
            .unwrap()
            .props
            .bool(PropId::AccessibilityExpanded),
        Some(true)
    );
    assert_eq!(bg(&r, "chk-box"), rgb(0x22));
    assert_eq!(bg(&r, "sel-box"), rgb(0x33));
    assert_eq!(bg(&r, "prs-box"), rgb(0x44));

    r.dispatch(clear, Event::Press).unwrap();
    assert_eq!(view_of(&r, "dyn"), dyn_id);
    check_all(&r, "dyn", None);
    assert_eq!(
        r.kernel()
            .node(view_of(&r, "leaf"))
            .unwrap()
            .props
            .bool(PropId::AccessibilityExpanded),
        None
    );
    assert_eq!(bg(&r, "chk-box"), rgb(0x11));
    assert_eq!(bg(&r, "sel-box"), rgb(0x11));
    assert_eq!(bg(&r, "prs-box"), rgb(0x11));
    assert!(
        !r.journal().any(|line| line.contains("invalid")),
        "{:?}",
        r.journal().collect::<Vec<_>>()
    );

    for (attr, value, expected_phrase) in [
        (
            "aria-expanded",
            "some(\"true\")",
            "`aria-expanded` takes a bool or `option<bool>` (`none` leaves the attribute out)",
        ),
        (
            "aria-checked",
            "some(\"false\")",
            "`aria-checked` takes a string, a bool or `option<bool>` (`none` leaves the attribute out)",
        ),
        (
            "aria-selected",
            "some(1)",
            "`aria-selected` takes a bool or `option<bool>` (`none` leaves the attribute out)",
        ),
        (
            "aria-pressed",
            "some(\"mixed\")",
            "`aria-pressed` takes a string, a bool or `option<bool>` (`none` leaves the attribute out)",
        ),
        (
            "aria-invalid",
            "some(\"spelling\")",
            "`aria-invalid` takes a string, a bool or `option<bool>` (`none` leaves the attribute out)",
        ),
        (
            "aria-current",
            "some(\"page\")",
            "`aria-current` takes a string, a bool or `option<bool>` (`none` leaves the attribute out)",
        ),
        (
            "aria-haspopup",
            "some(\"menu\")",
            "`aria-haspopup` takes a string, a bool or `option<bool>` (`none` leaves the attribute out)",
        ),
        ("aria-label", "none", "`aria-label` takes a string;"),
        ("aria-sort", "none", "`aria-sort` takes a string;"),
        ("aria-live", "none", "`aria-live` takes a string;"),
        ("disabled", "none", "`disabled` takes a bool;"),
        ("disabled", "some(true)", "`disabled` takes a bool;"),
        ("inert", "none", "`inert` takes a bool;"),
    ] {
        let err = contract::compile(&format!(
            "component App\n  view\n    button \"X\" {attr}={value}\n"
        ))
        .unwrap_err();
        assert_eq!(err.id, "lower-attr-type", "{attr}={value}: {err}");
        assert!(
            err.message.contains(expected_phrase),
            "{attr}={value}: expected `{expected_phrase}` in `{}`",
            err.message
        );
        if !expected_phrase.contains("option<bool>") {
            assert!(
                !err.message.contains("leaves the attribute out"),
                "{attr}={value}: unexpected absence hint in `{}`",
                err.message
            );
        }
    }
    let dyn_opt_str = contract::compile(
        "component App\n  state s: option<string> = none\n  view\n    button \"X\" aria-expanded=s\n",
    )
    .unwrap_err();
    assert_eq!(dyn_opt_str.id, "lower-attr-type", "{dyn_opt_str}");
    assert!(
        dyn_opt_str.message.contains(
            "`aria-expanded` takes a bool or `option<bool>` (`none` leaves the attribute out)"
        ),
        "{dyn_opt_str}"
    );
}

/// A native checkbox's accessibility state is its `checked` on every host
/// (LLP 1069.001 D8), as Chromium exposes a checkbox's native state whatever
/// its `aria-checked` says: `none` is the same as leaving `aria-checked` out.
#[test]
fn checkbox_checked_is_its_accessibility_state_whatever_aria_checked_says() {
    let mut r = boot(
        r#"component App
  state on = false
  state opt: option<bool> = none
  action flip
    on = true
    opt = some(false)
  action clear
    opt = none
  view
    column
      input type="checkbox" checked=on aria-checked=none testId="none-box"
      input type="checkbox" checked=on aria-checked=some(true) testId="some-box"
      input type="checkbox" checked=on aria-checked=opt testId="dyn-box"
      input type="checkbox" checked=on aria-checked=false testId="bool-box"
      input type="checkbox" checked=on testId="implied-box"
      button "Flip" press=flip testId="flip"
      button "Clear" press=clear testId="clear"
"#,
    );
    let boxes = ["none-box", "some-box", "dyn-box", "bool-box", "implied-box"];
    let check_props = |r: &Runner<Source>, id: &str| {
        let node = r.kernel().node(view_of(r, id)).unwrap();
        (
            node.props.bool(PropId::Checked),
            node.props
                .str(PropId::AccessibilityChecked)
                .map(str::to_owned),
        )
    };
    for id in boxes {
        assert_eq!(
            check_props(&r, id),
            (Some(false), Some("false".into())),
            "{id}"
        );
    }
    let flip = view_of(&r, "flip");
    r.dispatch(flip, Event::Press).unwrap();
    for id in boxes {
        assert_eq!(
            check_props(&r, id),
            (Some(true), Some("true".into())),
            "{id}"
        );
    }
    let clear = view_of(&r, "clear");
    r.dispatch(clear, Event::Press).unwrap();
    assert_eq!(
        check_props(&r, "dyn-box"),
        (Some(true), Some("true".into()))
    );
}

#[test]
fn unlabelled_button_warns_when_aria_hidden_is_none_or_some_false() {
    let warnings_for = |attr: &str| -> Vec<String> {
        let src = format!("component App\n  view\n    button width=44 height=44 {attr}\n");
        let (plan, warnings) = contract::compile_warned(&src);
        plan.unwrap_or_else(|e| panic!("{attr}: {e}"));
        warnings.into_iter().map(|w| w.id).collect()
    };
    assert!(warnings_for("aria-hidden=none")
        .iter()
        .any(|id| id == "lower-button-unlabelled"));
    assert!(warnings_for("aria-hidden=some(false)")
        .iter()
        .any(|id| id == "lower-button-unlabelled"));
    assert!(!warnings_for("aria-hidden=some(true)")
        .iter()
        .any(|id| id == "lower-button-unlabelled"));

    // A match over the prop follows only the arm its value runs.
    for hidden in [
        "hidden",
        "(match hidden { case some(h) => some(h), case none => none })",
    ] {
        let prop_warnings = |arg: &str| -> Vec<String> {
            let src = format!(
                "component App\n  view\n    IconButton(hidden={arg})\n\ncomponent IconButton\n  props\n    hidden: option<bool>\n  view\n    button width=44 height=44 aria-hidden={hidden}\n"
            );
            let (plan, warnings) = contract::compile_warned(&src);
            plan.unwrap_or_else(|e| panic!("{arg}: {e}"));
            warnings.into_iter().map(|w| w.id).collect()
        };
        assert!(
            prop_warnings("none")
                .iter()
                .any(|id| id == "lower-button-unlabelled"),
            "{hidden}"
        );
        assert!(
            prop_warnings("some(false)")
                .iter()
                .any(|id| id == "lower-button-unlabelled"),
            "{hidden}"
        );
        assert!(
            !prop_warnings("some(true)")
                .iter()
                .any(|id| id == "lower-button-unlabelled"),
            "{hidden}"
        );
    }
    let dynamic_unlabelled = r#"component App
  state flag = false
  view
    column
      button width=44 height=44 aria-hidden=(flag ? some(false) : none)
      button width=44 height=44 aria-label=(match some("") { case some(v) => v, case none => "" })
"#;
    let (plan, warnings) = contract::compile_warned(dynamic_unlabelled);
    plan.unwrap();
    let count = warnings
        .iter()
        .filter(|w| w.id == "lower-button-unlabelled")
        .count();
    assert_eq!(count, 2, "{warnings:?}");
}
