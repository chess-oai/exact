/// Only an action that runs `startViewTransition()` makes a painted host
/// keep its window's drawings; the name in a string does not.
#[test]
fn a_plan_transitions_its_window_only_when_an_action_runs_the_command() {
    let plan = |run: &str| {
        let source = format!(
            "component A\n  state on = false\n  action go\n    on = !on\n{run}  view\n    text \"startViewTransition\"\n"
        );
        contract::compile(&source).unwrap_or_else(|e| panic!("{source}: {e:?}"))
    };
    assert!(super::transitions_window(&plan(
        "    startViewTransition()\n"
    )));
    assert!(!super::transitions_window(&plan("")));
}

#[test]
fn runs_document_scroll_by_distinguishes_two_argument_form_from_element_form() {
    let plan = |run: &str| {
        let source = format!(
            "component A\n  action go\n    {run}\n  view\n    scroll id=\"port\" height=100\n      text \"scrollBy\"\n"
        );
        contract::compile(&source).unwrap_or_else(|e| panic!("{source}: {e:?}"))
    };
    assert!(super::runs_document_scroll_by(&plan("scrollBy(0, 200)")));
    assert!(!super::runs_document_scroll_by(&plan(
        "scrollBy(\"port\", 0, 200)"
    )));
}

/// Native hosts admit set positions and real-table row numbers while
/// refusing box-built grid/row numbers; a virtualized list's own numbering
/// is no binding.
#[test]
fn a_written_aria_number_is_refused_by_name_with_its_reason() {
    let plan = |view: &str| {
        let source = format!("component A\n  state items = [\"a\"]\n  view\n{view}");
        contract::compile(&source).unwrap_or_else(|e| panic!("{source}: {e:?}"))
    };
    let mixed = plan("    column\n      table aria-rowcount=9\n        tr aria-rowindex=3\n          td\n            text \"C\"\n      column role=\"grid\" aria-rowcount=9\n        row role=\"row\" aria-rowindex=2\n      text \"A\" role=\"option\" aria-posinset=1 aria-setsize=5\n");
    let grid = exact_kernel::PropId::AccessibilityRowCount
        .aria_number_refusal(None)
        .unwrap();
    assert_eq!(
        super::refuse_aria_numbers(&mixed, "Apple hosts").unwrap_err(),
        format!("`aria-rowcount`, `aria-rowindex` are unavailable on Apple hosts: {grid}")
    );
    assert_eq!(
        super::native_aria_numbers(&mixed)
            .into_iter()
            .collect::<Vec<_>>(),
        [
            "aria-posinset",
            "aria-rowcount",
            "aria-rowindex",
            "aria-setsize"
        ]
    );
    let native_only = plan("    column\n      table aria-rowcount=9\n        tr aria-rowindex=3\n          td\n            text \"C\"\n      text \"A\" role=\"option\" aria-posinset=1 aria-setsize=-1\n");
    assert_eq!(
        super::refuse_aria_numbers(&native_only, "Apple hosts"),
        Ok(())
    );
    let virt = plan("    list virtualized=true role=\"listbox\" height=100\n      for item in items key=item\n        text item role=\"option\"\n");
    assert_eq!(super::refuse_aria_numbers(&virt, "Apple hosts"), Ok(()));
    assert!(super::native_aria_numbers(&virt).is_empty());
}

#[test]
fn control_size_predicates_classify_fields_file_and_color_inputs() {
    let compile = |src: &str| contract::compile(src).unwrap_or_else(|e| panic!("{src}: {e:?}"));

    // `field_uses_control_size` flags select and single-line inputs (direct or @media)
    // and ignores native buttons, segmented containers, and implied grouped-list switches.
    for src in [
        "component A\n  view\n    select -exact-control-size=\"small\"\n      option \"One\"\n",
        "component A\n  view\n    input -exact-control-size=\"mini\" value=\"\"\n",
        "component A\n  view\n    select\n      @media (min-width: 600px)\n        -exact-control-size = \"large\"\n      option \"One\"\n",
        "component A\n  view\n    input type=\"checkbox\" switch -exact-control-size=\"small\" checked=false\n",
    ] {
        assert!(super::field_uses_control_size(&compile(src)), "{src}");
    }
    assert!(!super::field_uses_control_size(&compile(
        "component A\n  view\n    column\n      select\n        option \"One\"\n      button \"Go\" appearance=\"auto\" -exact-control-size=\"small\"\n      row role=\"tablist\" -exact-control-size=\"large\"\n        button role=\"tab\" \"A\"\n      row role=\"radiogroup\" -exact-control-size=\"small\"\n        button role=\"radio\" \"A\"\n      list appearance=\"auto\"\n        section\n          row\n            text \"Wi-Fi\"\n            input type=\"checkbox\" switch checked=false aria-label=\"Wi-Fi\"\n"
    )));

    // `file_input_uses_control_size` flags direct and @media file inputs only.
    assert!(super::file_input_uses_control_size(&compile(
        "component A\n  view\n    input type=\"file\" id=\"f\" -exact-control-size=\"large\"\n"
    )));
    assert!(super::file_input_uses_control_size(&compile(
        "component A\n  view\n    input type=\"file\" id=\"f\"\n      @media (min-width: 600px)\n        -exact-control-size = \"small\"\n"
    )));
    assert!(!super::file_input_uses_control_size(&compile(
        "component A\n  view\n    column\n      input type=\"file\" id=\"f\"\n      select -exact-control-size=\"small\"\n        option \"One\"\n      input value=\"\" -exact-control-size=\"mini\"\n"
    )));

    // `color_input_uses_control_size` flags direct, class/conditional, and @media color
    // inputs while ignoring unsized color inputs and dynamic text/password inputs.
    assert!(super::color_input_uses_control_size(&compile(
        "component A\n  view\n    input type=\"color\" value=\"#000000\" -exact-control-size=\"small\"\n"
    )));
    assert!(super::color_input_uses_control_size(&compile(
        "style Small\n  -exact-control-size = \"small\"\nstyle Plain\n  opacity = 1\ncomponent A\n  state dense = true\n  view\n    input type=\"color\" value=\"#000000\" class=(dense ? Small : Plain)\n"
    )));
    assert!(super::color_input_uses_control_size(&compile(
        "component A\n  view\n    input type=\"color\" value=\"#000000\"\n      @media (min-width: 600px)\n        -exact-control-size = \"large\"\n"
    )));
    assert!(!super::color_input_uses_control_size(&compile(
        "component A\n  state show = false\n  view\n    column\n      input type=\"color\" value=\"#000000\"\n      input type=(show ? \"text\" : \"password\") value=\"\" -exact-control-size=\"small\"\n      input value=\"\" -exact-control-size=\"mini\"\n"
    )));
    // Constant-folded input types ignore unreachable `"color"` arms, while reachable ones still flag.
    assert!(!super::color_input_uses_control_size(&compile(
        "component A\n  state show = false\n  view\n    column\n      input type=(true ? \"text\" : \"color\") value=\"\" -exact-control-size=\"small\"\n      input type=(show ? (true ? \"text\" : \"color\") : \"password\") value=\"\" -exact-control-size=\"small\"\n"
    )));
    assert!(!super::color_input_uses_control_size(&compile(
        "component A\n  view\n    F(isText=true)\ncomponent F\n  props\n    isText: bool\n  derive useText = isText\n  view\n    input type=(useText ? \"text\" : \"color\") value=\"\" -exact-control-size=\"small\"\n"
    )));
    assert!(super::color_input_uses_control_size(&compile(
        "component A\n  view\n    input type=(false ? \"text\" : \"color\") value=\"#000000\" -exact-control-size=\"small\"\n"
    )));
    // Statically inactive `-exact-control-size` clears emit no binding and trigger no refusal or cohort bit.
    let inactive = compile(
        "style Small\n  -exact-control-size = \"small\"\nstyle Clear\n  -exact-control-size = \"unset\"\ncomponent A\n  state flag = false\n  view\n    column\n      input type=\"file\" id=\"f1\" -exact-control-size=\"unset\"\n      input type=\"file\" id=\"f2\" -exact-control-size=(false ? \"small\" : \"unset\")\n      input type=\"file\" id=\"f3\" class=Small -exact-control-size=\"unset\"\n      input type=\"file\" id=\"f4\" class=(flag ? Clear : none)\n      input type=\"file\" id=\"f5\"\n        @media (min-width: 600px)\n          -exact-control-size = \"unset\"\n      input type=\"file\" id=\"f6\"\n        @media (min-width: 800px)\n          -exact-control-size = \"large\"\n        @media (min-width: 600px)\n          -exact-control-size = \"unset\"\n      input type=\"file\" id=\"f7\" -exact-control-size=(match some(\"unset\") { case some(x) => x, case none => \"unset\" })\n      input type=\"file\" id=\"f8\" -exact-control-size=(match (flag ? some(\"unset\") : none) { case some(x) => x, case none => \"unset\" })\n      input type=\"file\" id=\"f9\" -exact-control-size=(\"un\" + \"set\")\n      input value=\"\" -exact-control-size=\"unset\"\n      input value=\"\" -exact-control-size=(flag ? \"unset\" : \"\")\n      input type=\"color\" value=\"#000000\" -exact-control-size=\"unset\"\n      select\n        @media (min-width: 600px)\n          -exact-control-size = \"unset\"\n        option \"One\"\n      list appearance=\"auto\"\n        section\n          row\n            text \"Wi-Fi\"\n            input type=\"checkbox\" switch -exact-control-size=\"unset\" checked=false aria-label=\"Wi-Fi\"\n"
    );
    assert!(!super::file_input_uses_control_size(&inactive));
    assert!(!super::color_input_uses_control_size(&inactive));
    assert!(!super::field_uses_control_size(&inactive));
    // Partial @media override still leaves `large` active on [600, 800).
    let partial_file = compile(
        "component A\n  view\n    input type=\"file\" id=\"f\"\n      @media (min-width: 600px)\n        -exact-control-size = \"large\"\n      @media (min-width: 800px)\n        -exact-control-size = \"unset\"\n"
    );
    assert!(super::file_input_uses_control_size(&partial_file));
    assert!(super::field_uses_control_size(&partial_file));
    // Clears that override an earlier active size are preserved.
    let active_clear = compile(
        "style Clear\n  -exact-control-size = \"unset\"\ncomponent A\n  state flag = false\n  view\n    column\n      select -exact-control-size=\"small\"\n        @media (min-width: 600px)\n          -exact-control-size = \"unset\"\n        option \"One\"\n      list appearance=\"auto\"\n        section\n          row\n            text \"Wi-Fi\"\n            input type=\"checkbox\" switch class=(flag ? Clear : none) checked=false aria-label=\"Wi-Fi\"\n"
    );
    assert!(super::field_uses_control_size(&active_clear));
    assert!(
        active_clear.media.iter().any(|m| {
            m.bindings.iter().any(|b| {
                let row = active_clear.binding(b);
                row.kind == exact_plan::BindingKind::Style
                    && row.id == exact_kernel::StyleId::ControlSize as u16
            })
        }),
        "@media clear overriding an earlier base size must be preserved"
    );
}
