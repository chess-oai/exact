//! Programmatic scrolling (`scrollBy`, `scrollIntoView`, `focus`) on
//! `Overflow::Hidden` axes vs user scrolling and `Overflow::Clip` (#3514).
use super::*;

fn boot(source: &str) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert_eq!(error, None);
    p.frame();
    p
}

fn id(p: &Presenter<()>, test_id: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

#[test]
fn programmatic_scroll_by_scroll_into_view_and_focus_move_overflow_hidden_axes() {
    let source = r#"component App
  action byHidden
    scrollBy("hid", 40, 120)
  action byClip
    scrollBy("clp", 40, 120)
  action intoHidden
    scrollIntoView("hid-target", block="start", inline="start", behavior="instant")
  action intoClip
    scrollIntoView("clp-target", block="start", inline="start", behavior="instant")
  action focusHidden
    focus("hid-field")
  action focusClip
    focus("clp-field")
  view
    column width=400 height=400
      row gap=4 height=28
        button "ByH" press=byHidden testId="by-h"
        button "ByC" press=byClip testId="by-c"
        button "IntoH" press=intoHidden testId="into-h"
        button "IntoC" press=intoClip testId="into-c"
        button "FocusH" press=focusHidden testId="focus-h"
        button "FocusC" press=focusClip testId="focus-c"
      box id="hid" testId="hid" width=150 height=100 overflow="hidden"
        box position="relative" width=500 height=600
          box id="hid-target" testId="hid-target" position="absolute" left=180 top=260 width=60 height=30
          input id="hid-field" testId="hid-field" position="absolute" left=220 top=420 width=80 height=28
      box id="clp" testId="clp" width=150 height=100 overflow="clip"
        box position="relative" width=500 height=600
          box id="clp-target" testId="clp-target" position="absolute" left=180 top=260 width=60 height=30
          input id="clp-field" testId="clp-field" position="absolute" left=220 top=420 width=80 height=28
"#;
    let mut p = boot(source);
    let (hid, clp) = (id(&p, "hid"), id(&p, "clp"));

    // User wheel and person `scroll_to` must NOT scroll `overflow: hidden`.
    p.wheel(hid, 30., 80.).unwrap();
    assert_eq!(p.scroll_to(hid, (30., 80.)), None);
    assert_eq!(p.scroll_of(hid), (0., 0.));

    // Programmatic `scrollBy` moves `overflow: hidden` on both axes, never `overflow: clip`.
    p.tap(id(&p, "by-h")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.scroll_of(hid), (40., 120.));
    p.tap(id(&p, "by-c")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.scroll_of(clp), (0., 0.));

    // Programmatic `scrollIntoView` aligns `overflow: hidden`, never `overflow: clip`.
    p.tap(id(&p, "into-h")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.scroll_of(hid), (180., 260.));
    p.tap(id(&p, "into-c")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.scroll_of(clp), (0., 0.));

    // Programmatic `focus` reveals the focused field inside `overflow: hidden`, never `overflow: clip`.
    p.tap(id(&p, "focus-h")).unwrap();
    p.run_commands(|| ());
    let off = p.scroll_of(hid);
    assert!(
        off.0 >= 150. && off.1 >= 348.,
        "focus reveal must scroll overflow:hidden to show field at (220..300, 420..448), got {off:?}"
    );
    p.tap(id(&p, "focus-c")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.scroll_of(clp), (0., 0.));
}

#[test]
fn mixed_overflow_hidden_axis_scrolls_programmatically_while_blocking_wheel_on_hidden_axis() {
    let source = r#"component App
  action byMixed
    scrollBy("mix", 50, 90)
  view
    column width=400 height=400
      button "ByM" press=byMixed testId="by-m" height=28
      box id="mix" testId="mix" width=150 height=100 overflow-x="auto" overflow-y="hidden"
        box width=400 height=400
"#;
    let mut p = boot(source);
    let mix = id(&p, "mix");

    // User wheel moves the `auto` x axis only; the `hidden` y axis stays at 0.
    p.wheel(mix, 20., 60.).unwrap();
    assert_eq!(p.scroll_of(mix), (20., 0.));

    // Programmatic `scrollBy` moves both the `auto` x axis and the `hidden` y axis.
    p.tap(id(&p, "by-m")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.scroll_of(mix), (70., 90.));
}
