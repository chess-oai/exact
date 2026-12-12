//! @ref LLP 1069.000 D3 — `rem` and `em` from a Contract source to the
//! kernel, and the root font size a host sets through the runner.
use crate::source::{boxed, Source};
use exact_kernel::{Dimension, Kernel, RowValue, StyleId};
use exact_runner::{DataError, DataSource, Runner, RunnerError, Value};

struct NoData;

impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        panic!("no data: {source}")
    }
}

const SOURCE: &str = "component App\n  view\n    column testId=\"box\" padding-top=\"1rem\" font-size=\"0.875rem\"\n      text \"Offline\" testId=\"label\" letter-spacing=\"0.1em\" margin-top=\"8px\"\n";

fn node<'a>(r: &'a Runner<Source>, id: &str) -> exact_kernel::NodeRef<'a> {
    let key = r.kernel().find_by_test_id(id)[0];
    r.kernel().node_by_key(key).unwrap()
}

fn font(r: &Runner<Source>, id: &str) -> f64 {
    match node(r, id).computed(StyleId::FontSize) {
        RowValue::Number(n) => n,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_root_font_size_rescales_rem_and_em_in_one_commit() {
    let plan = contract::bake(contract::compile(SOURCE).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(r.root_font_size(), 16.0);
    assert_eq!(font(&r, "label"), 14.0);
    assert_eq!(node(&r, "box").style.padding_top, Dimension::Points(16.0));
    assert!(r.set_root_font_size(24.0).unwrap().is_some());
    assert_eq!(font(&r, "label"), 21.0);
    assert_eq!(node(&r, "box").style.padding_top, Dimension::Points(24.0));
    assert!((node(&r, "label").style.letter_spacing - 2.1).abs() < 1e-5);
    assert_eq!(node(&r, "label").style.margin_top, Dimension::Points(8.0));
    assert!(
        r.set_root_font_size(24.0).unwrap().is_none(),
        "the same size"
    );
    assert!(matches!(
        r.set_root_font_size(f64::NAN),
        Err(RunnerError::Kernel(_))
    ));
    assert_eq!(r.root_font_size(), 24.0);
}

const APP: &str = "component App\n  action pick(v: number)\n    setRootFontSize(v)\n  action reset\n    setRootFontSize(\"medium\")\n  view\n    column testId=\"box\" padding-top=\"1rem\" font-size=\"1.5rem\"\n      text \"rem\" testId=\"label\"\n      text \"px\" testId=\"px\" font-size=\"24px\"\n";

#[test]
fn the_apps_root_font_size_lands_in_its_commit_over_the_hosts() {
    let plan = contract::bake(contract::compile(APP).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.act("pick", vec![Value::Number(20.0)]).unwrap();
    assert_eq!(r.root_font_size(), 20.0, "in the action's own commit");
    assert_eq!(font(&r, "label"), 30.0);
    assert_eq!(node(&r, "box").style.padding_top, Dimension::Points(20.0));
    assert_eq!(font(&r, "px"), 24.0, "px never scales");
    let commands = r.take_commands();
    assert_eq!(
        commands[0].name, "setRootFontSize",
        "kept for the web's document"
    );
    // The host's size changes beneath the app's, which stands (Dynamic Type
    // under `html { font-size: 20px }`), and comes back with "medium".
    assert!(r.set_root_font_size(24.0).unwrap().is_none());
    assert_eq!(font(&r, "label"), 30.0);
    assert_eq!(r.host_root_font_size(), 24.0, "what a new runner is told");
    assert!(r.set_root_font_size(f64::NAN).is_err());
    r.act("reset", vec![]).unwrap();
    assert_eq!(r.root_font_size(), 24.0, "the host's again");
    assert_eq!(font(&r, "label"), 36.0);
    // A computed size of 0 or less is refused, journaled, and never reaches a host.
    r.take_commands();
    let before = r.journal().count();
    r.act("pick", vec![Value::Number(0.0)]).unwrap();
    assert_eq!(r.root_font_size(), 24.0);
    assert!(r.take_commands().is_empty());
    let said: Vec<&str> = r.journal().skip(before).collect();
    assert!(
        said.iter()
            .any(|l| l.contains("setRootFontSize(0) refused")),
        "{said:?}"
    );
    assert!(
        !said.iter().any(|l| l.contains("command setRootFontSize")),
        "{said:?}"
    );
    // With the app's size gone, the host's moves the root again.
    assert!(r.set_root_font_size(16.0).unwrap().is_some());
    assert_eq!(font(&r, "label"), 24.0);
}

const SHARE: &str = "component App\n  action larger\n    setRootFontSize(\"125%\")\n  action pick(v: string)\n    setRootFontSize(v)\n  action fixed\n    setRootFontSize(20)\n  action reset\n    setRootFontSize(\"medium\")\n  view\n    column testId=\"box\" padding-top=\"1rem\" font-size=\"1.5rem\"\n      text \"rem\" testId=\"label\"\n";

#[test]
fn the_apps_percentage_follows_the_hosts_size() {
    let plan = contract::bake(contract::compile(SHARE).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    // Two Dynamic Type sizes under one stored percentage.
    assert!(r.set_root_font_size(17.0).unwrap().is_some());
    r.act("larger", vec![]).unwrap();
    assert_eq!(r.root_font_size(), 21.25, "in the action's own commit");
    assert_eq!(font(&r, "label"), 31.875);
    assert_eq!(
        r.take_commands()[0].args,
        vec![Value::str("125%")],
        "kept for the web's document"
    );
    assert!(r.set_root_font_size(20.0).unwrap().is_some(), "re-resolves");
    assert_eq!(r.root_font_size(), 25.0);
    assert_eq!(node(&r, "box").style.padding_top, Dimension::Points(25.0));
    assert_eq!(r.host_root_font_size(), 20.0, "what a new runner is told");
    assert!(
        r.set_root_font_size(20.0).unwrap().is_none(),
        "the same size"
    );
    // A host size whose share does not fit is refused; the share stands.
    assert!(r.set_root_font_size(3e38).is_err());
    assert_eq!(r.root_font_size(), 25.0);
    assert_eq!(r.host_root_font_size(), 20.0);
    // So does an app string that is no percentage.
    r.act("pick", vec![Value::str("1e-100%")]).unwrap();
    r.act("pick", vec![Value::str("125")]).unwrap();
    assert_eq!(r.root_font_size(), 25.0);
    assert!(r.set_root_font_size(16.0).unwrap().is_some());
    assert_eq!(r.root_font_size(), 20.0, "still a share of the host's");
    assert!(r.set_root_font_size(20.0).unwrap().is_some());
    // A computed percentage, then px, which stands, then the host's again.
    r.act("pick", vec![Value::str("80%")]).unwrap();
    assert_eq!(r.root_font_size(), 16.0);
    r.act("fixed", vec![]).unwrap();
    assert!(r.set_root_font_size(24.0).unwrap().is_none());
    assert_eq!(r.root_font_size(), 20.0);
    r.act("pick", vec![Value::str("50%")]).unwrap();
    assert_eq!(
        r.root_font_size(),
        12.0,
        "a share of the host's, not the app's px"
    );
    r.act("reset", vec![]).unwrap();
    assert_eq!(r.root_font_size(), 24.0);
    // A computed string that is no percentage is refused and journaled.
    r.take_commands();
    let before = r.journal().count();
    for bad in ["0%", "125", "1e400%", "125 %"] {
        r.act("pick", vec![Value::str(bad)]).unwrap();
    }
    assert_eq!(r.root_font_size(), 24.0);
    assert!(r.take_commands().is_empty());
    let said: Vec<&str> = r.journal().skip(before).collect();
    assert!(
        said.iter()
            .any(|l| l.contains("setRootFontSize(\"125\") refused")),
        "{said:?}"
    );
}

#[test]
fn a_literal_size_of_zero_and_a_string_are_refused_by_the_compiler() {
    for good in ["setRootFontSize(\"125%\")", "setRootFontSize(\".5e2%\")"] {
        let source = format!("component App\n  action pick\n    {good}\n  view\n    text \"x\"\n");
        assert!(contract::compile(&source).is_ok(), "{good}");
    }
    for bad in [
        "setRootFontSize(0)",
        "setRootFontSize(\"20px\")",
        "setRootFontSize(\"0%\")",
        "setRootFontSize(\"125\")",
        "setRootFontSize()",
    ] {
        let source = format!("component App\n  action pick\n    {bad}\n  view\n    text \"x\"\n");
        let errors = contract::compile(&source).unwrap_err();
        assert!(
            format!("{errors:?}").contains("type-root-font-size"),
            "{bad}: {errors:?}"
        );
    }
}

/// LLP 1021 §5.3.1: `setPageZoom(factor)` takes one number above 0.
#[test]
fn a_page_zoom_is_one_factor_above_zero() {
    for good in ["setPageZoom(1.25)", "setPageZoom(n)"] {
        let source = format!(
            "component App\n  action pick(n: number)\n    {good}\n  view\n    text \"x\"\n"
        );
        assert!(contract::compile(&source).is_ok(), "{good}");
    }
    for bad in [
        "setPageZoom(0)",
        "setPageZoom(\"125%\")",
        "setPageZoom()",
        "setPageZoom(1, 2)",
    ] {
        let source =
            format!("component App\n  action pick(n: number)\n    {bad}\n  view\n    text \"x\"\n");
        let errors = contract::compile(&source).unwrap_err();
        assert!(
            format!("{errors:?}").contains("type-page-zoom"),
            "{bad}: {errors:?}"
        );
    }
}

#[test]
fn translate_and_active_translate_resolve_rem_and_calc_against_root() {
    use exact_kernel::Vec2;

    let src = r#"component App
  state on = false
  action flip
    on = not on
  action pick(v: number)
    setRootFontSize(v)
  action reset
    setRootFontSize("medium")
  view
    main
      view press=flip role="switch" aria-checked=on width="2.5rem" height="1.5rem" testId="sw"
        :active
          translate = (on ? "calc(50% + 1rem - 4px) 0.5rem" : "0.25rem 0px")
        view width="1.125rem" height="1.125rem" testId="thumb" translate=(on ? "calc(1rem - 4px) 0px" : "0px 0px")
      view testId="static" width=40 height=40 translate="calc(50% + 1rem - 4px) -0.5rem calc(2rem - 6px)"
"#;
    let plan = contract::bake(contract::compile(src).unwrap(), boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();

    // At 16px root: on == false.
    assert_eq!(node(&r, "thumb").style.translate, Vec2 { x: 0.0, y: 0.0 });
    assert_eq!(
        node(&r, "sw").style.press_translate,
        Vec2 { x: 4.0, y: 0.0 }
    );
    assert_eq!(
        node(&r, "sw").style.press_translate_percent,
        Vec2 { x: 0.0, y: 0.0 }
    );
    assert_eq!(
        node(&r, "static").style.translate,
        Vec2 { x: 12.0, y: -8.0 }
    );
    assert_eq!(
        node(&r, "static").style.translate_percent,
        Vec2 { x: 50.0, y: 0.0 }
    );
    assert_eq!(node(&r, "static").style.translate_z, 26.0);

    // Flip on: thumb moves to calc(1rem - 4px) = 12px; press offset has 50% + 12px, 8px.
    r.act("flip", vec![]).unwrap();
    assert_eq!(node(&r, "thumb").style.translate, Vec2 { x: 12.0, y: 0.0 });
    assert_eq!(
        node(&r, "sw").style.press_translate,
        Vec2 { x: 12.0, y: 8.0 }
    );
    assert_eq!(
        node(&r, "sw").style.press_translate_percent,
        Vec2 { x: 50.0, y: 0.0 }
    );

    // Host root font size changes to 24px -> 1rem - 4px = 20px, 2rem - 6px = 42px.
    assert!(r.set_root_font_size(24.0).unwrap().is_some());
    assert_eq!(node(&r, "thumb").style.translate, Vec2 { x: 20.0, y: 0.0 });
    assert_eq!(
        node(&r, "sw").style.press_translate,
        Vec2 { x: 20.0, y: 12.0 }
    );
    assert_eq!(
        node(&r, "static").style.translate,
        Vec2 { x: 20.0, y: -12.0 }
    );
    assert_eq!(node(&r, "static").style.translate_z, 42.0);

    // App setRootFontSize(20) -> 1rem - 4px = 16px, toggling off and back on keeps 16px.
    r.act("pick", vec![Value::Number(20.0)]).unwrap();
    assert_eq!(node(&r, "thumb").style.translate, Vec2 { x: 16.0, y: 0.0 });
    r.act("flip", vec![]).unwrap();
    assert_eq!(node(&r, "thumb").style.translate, Vec2 { x: 0.0, y: 0.0 });
    assert_eq!(
        node(&r, "sw").style.press_translate,
        Vec2 { x: 5.0, y: 0.0 }
    );
    r.act("flip", vec![]).unwrap();
    assert_eq!(node(&r, "thumb").style.translate, Vec2 { x: 16.0, y: 0.0 });

    // Reset to host root (24px).
    r.act("reset", vec![]).unwrap();
    assert_eq!(node(&r, "thumb").style.translate, Vec2 { x: 20.0, y: 0.0 });

    // Viewport units in `translate` and `:active translate` compile and retain viewport length specs.
    let vp_plan = contract::compile(
        r#"component App
  state open = false
  action toggle
    open = not open
  view
    main
      view testId="card" press=toggle translate=(open ? "0 calc(50svh - 25%)" : "5vw 50vh")
        :active
          translate = "5vw calc(10dvh + 25%)"
      view testId="mixed" translate="1rem 50vh 2rem"
"#,
    )
    .unwrap();
    let mut vp_runner = Runner::boot(
        vp_plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    vp_runner
        .kernel_mut()
        .set_viewport_basis(400.0, 200.0)
        .unwrap();
    assert_eq!(
        node(&vp_runner, "card").style.translate,
        Vec2 { x: 20.0, y: 100.0 }
    );
    assert_eq!(
        node(&vp_runner, "card").style.press_translate,
        Vec2 { x: 20.0, y: 20.0 }
    );
    assert_eq!(
        node(&vp_runner, "card").style.press_translate_percent,
        Vec2 { x: 0.0, y: 25.0 }
    );
    assert_eq!(
        node(&vp_runner, "mixed").style.translate,
        Vec2 { x: 16.0, y: 100.0 }
    );
    assert_eq!(node(&vp_runner, "mixed").style.translate_z, 32.0);
    vp_runner
        .kernel_mut()
        .set_viewport_basis(800.0, 600.0)
        .unwrap();
    assert_eq!(
        node(&vp_runner, "card").style.translate,
        Vec2 { x: 40.0, y: 300.0 }
    );
    assert_eq!(
        node(&vp_runner, "card").style.press_translate,
        Vec2 { x: 40.0, y: 60.0 }
    );
    vp_runner.act("toggle", vec![]).unwrap();
    assert_eq!(
        node(&vp_runner, "card").style.translate,
        Vec2 { x: 0.0, y: 300.0 }
    );
    assert_eq!(
        node(&vp_runner, "card").style.translate_percent,
        Vec2 { x: 0.0, y: -25.0 }
    );

    // Refused forms stay refused with clear diagnostics.
    for (bad, needle) in [
        ("translate=\"1em 0px\"", "lower-attr-value"),
        ("translate=\"50cqw 0px\"", "lower-attr-value"),
        ("translate=\"calc(50vh - 12px) 0px\"", "lower-attr-value"),
        ("translate=\"calc(10vw + 20vh) 0px\"", "lower-attr-value"),
        ("translate=\"0 0 50vh\"", "lower-attr-value"),
        ("translate=\"0 0 calc(10% + 1rem)\"", "lower-attr-value"),
    ] {
        let src = format!("component App\n  view\n    view {bad}\n");
        let errors = contract::compile(&src).unwrap_err();
        assert!(format!("{errors:?}").contains(needle), "{bad}: {errors:?}");
    }
    let bad_press = "component App\n  action go\n    let x = 1\n  view\n    view press=go\n      :active\n        translate = \"1rem 0px 1rem\"\n";
    let errors = contract::compile(bad_press).unwrap_err();
    assert!(
        format!("{errors:?}").contains("a press is a 2D offset"),
        "{errors:?}"
    );
}
