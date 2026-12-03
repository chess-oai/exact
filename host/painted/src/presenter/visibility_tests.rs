//! CSS `visibility` on the Linux host: a hidden box keeps its geometry and
//! paints, hits and focuses nothing of its own. A descendant that computes
//! `visible` still paints and is hit. One that inherits `hidden` does not.
use super::*;

const APP: &str = r##"component App
  view
    column width=200 height=200 background-color="#ffffff"
      box testId="parent" width=120 height=100 background-color="#ff0000" visibility="hidden" position="relative"
        box testId="shown" width=40 height=30 background-color="#00ff00" visibility="visible" tabindex=0 position="absolute" left=8 top=8
        box testId="kept" width=40 height=30 background-color="#0000ff" tabindex=0 position="absolute" left=72 top=8
"##;

fn boot() -> Presenter<()> {
    let (p, error) = Presenter::boot_with(
        &crate::test_plan(APP),
        (),
        (200., 200.),
        1.,
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

fn id(p: &Presenter<()>, test_id: &str) -> ViewId {
    let k = p.host().kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

fn rgba(p: &mut Presenter<()>, x: f32, y: f32) -> [u8; 4] {
    let c = p.frame().pixel(x as u32, y as u32).unwrap().demultiply();
    [c.red(), c.green(), c.blue(), c.alpha()]
}

fn holds(rect: Rect4, point: (f32, f32)) -> bool {
    point.0 >= rect.0 && point.1 >= rect.1 && point.0 < rect.0 + rect.2 && point.1 < rect.1 + rect.3
}

#[test]
fn a_fullscreen_background_composites_over_the_inert_page() {
    for (presentation, background, hidden, pixel) in [
        ("fullscreen", "", true, None),
        (
            "fullscreen",
            "background-color=\"rgba(0, 0, 0, 0.5)\"",
            false,
            Some([127, 0, 0, 255]),
        ),
        (
            "fullscreen",
            "background-color=\"transparent\"",
            false,
            Some([255, 0, 0, 255]),
        ),
        (
            "fullscreen",
            "background-image=\"linear-gradient(rgba(0, 0, 0, 0.5), rgba(0, 0, 0, 0.5))\"",
            false,
            Some([127, 0, 0, 255]),
        ),
        (
            "fullscreen",
            "background-color=\"#0000ff\"",
            false,
            Some([0, 0, 255, 255]),
        ),
        ("push", "background-color=\"transparent\"", true, None),
    ] {
        let source = format!(
            r##"routes nav
  home "/"
    cover "/cover"
component App
  action open
    nav = push(nav, "/cover")
  action close
    nav = back(nav)
  view
    main navigationKey=`${{top(nav).id}}` width="100%" height="100%"
      for e in stack(nav).filter(x => x.name == "home") key=e.id
        column navigationKey=`${{e.id}}` position="absolute" inset=0 background-color="#ffffff"
          button "Open" testId="open" press=open
          box testId="page" tabindex=0 position="absolute" left=40 top=100 width=200 height=200 background-color="#ff0000"
      for e in stack(nav).filter(x => x.name == "cover") key=e.id
        column navigationKey=`${{e.id}}` navigationPresentation="{presentation}" {background} position="absolute" inset=0
          button "Close" testId="close" press=close
"##
        );
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(&source),
            (),
            (400., 600.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert_eq!(error, None);
        let tap = |p: &mut Presenter<()>, name| {
            let target = id(p, name);
            let (x, y) = p.box_of(target).unwrap().center();
            let now = p.host.now();
            p.pointer_down(x, y, now + 1.).unwrap();
            p.pointer_up(x, y, now + 2.).unwrap();
        };
        let page = id(&p, "page");
        assert_eq!(rgba(&mut p, 100., 150.), [255, 0, 0, 255]);
        tap(&mut p, "open");
        assert_eq!(
            p.host.route_visibility(page),
            (hidden, true),
            "{presentation} {background}"
        );
        assert_eq!(p.box_of(page).is_none(), hidden);
        if let Some(pixel) = pixel {
            assert_eq!(rgba(&mut p, 100., 150.), pixel, "{background}");
        }
        assert!(p.host.runner().inactive(page));
        assert_ne!(p.hit(100., 150.), Some(page));
        tap(&mut p, "close");
        assert_eq!(p.host.route_visibility(page), (false, false));
        assert_eq!(rgba(&mut p, 100., 150.), [255, 0, 0, 255]);
        assert!(!p.host.runner().inactive(page));
        assert_eq!(p.hit(100., 150.), Some(page));
    }
}

#[test]
fn a_visible_descendant_of_a_hidden_box_paints_and_is_hit() {
    let mut p = boot();
    let (parent, shown, kept) = (id(&p, "parent"), id(&p, "shown"), id(&p, "kept"));
    let parent_rect = p.rect_of(parent).unwrap();
    let shown_rect = p.rect_of(shown).unwrap();
    let kept_rect = p.rect_of(kept).unwrap();
    assert!(
        parent_rect.2 > 0. && parent_rect.3 > 0.,
        "the hidden box keeps its geometry"
    );
    assert!(shown_rect.2 > 0. && kept_rect.2 > 0.);
    let mid = |r: Rect4| (r.0 + r.2 / 2., r.1 + r.3 / 2.);
    let (sx, sy) = mid(shown_rect);
    let (kx, ky) = mid(kept_rect);
    // Below both absolutely placed children, still inside the parent.
    let probe = (parent_rect.0 + 4., parent_rect.1 + parent_rect.3 - 4.);
    assert!(
        holds(parent_rect, probe) && !holds(shown_rect, probe) && !holds(kept_rect, probe),
        "the probe must be the parent's own area: {probe:?} shown {shown_rect:?} kept {kept_rect:?}"
    );
    assert_eq!(
        rgba(&mut p, sx, sy),
        [0, 255, 0, 255],
        "the visible child paints"
    );
    let kept_px = rgba(&mut p, kx, ky);
    assert_ne!(
        kept_px,
        [0, 0, 255, 255],
        "an inheriting child paints nothing: {kept_px:?}"
    );
    let own = rgba(&mut p, probe.0, probe.1);
    assert_ne!(
        own,
        [255, 0, 0, 255],
        "the hidden box paints nothing of its own: {own:?}"
    );
    assert_eq!(p.hit(sx, sy), Some(shown));
    let at_kept = p.hit(kx, ky);
    assert_ne!(at_kept, Some(kept));
    assert_ne!(at_kept, Some(parent));
    let at_own = p.hit(probe.0, probe.1);
    assert_ne!(at_own, Some(parent));
    assert!(p.focusable(shown), "a visible tabindex box takes the focus");
    assert!(!p.focusable(kept), "a hidden box is not focusable");
}

#[test]
fn a_visible_descendant_presses_its_hidden_ancestor_with_feedback() {
    for child in ["box tabindex=0", "input value=\"abcd\""] {
        for hidden_on_down in [false, true] {
            for feedback in ["", "-exact-press-scale=0.9"] {
                let source = format!(
                    r#"component App
  state hidden = {initially_hidden}
  state presses = 0
  action down
    hidden = true
  action pressed
    presses = presses + 1
  view
    column width=300 height=300
      input testId="other" value="other" width=180 height=40
      box visibility=(hidden ? "hidden" : "visible") width=200 height=150 press=pressed pointerdown=down {feedback}
        column
          {child} testId="child" visibility="visible" width=180 height=120
      text presses.toString() testId="presses"
"#,
                    initially_hidden = !hidden_on_down
                );
                let (mut p, error) = Presenter::boot_with(
                    &crate::test_plan(&source),
                    (),
                    (300., 300.),
                    1.,
                    PathBuf::new(),
                    PainterChoice::Cpu,
                )
                .unwrap();
                assert!(error.is_none(), "{error:?}");
                let child_id = id(&p, "child");
                p.set_focus(Some(id(&p, "other")), 0.);
                let (x, y, _, _) = p.rect_of(child_id).unwrap();
                assert_eq!(p.hit(x + 20., y + 20.), Some(child_id));
                p.pointer_down(x + 20., y + 20., 1.).unwrap();
                p.pointer_up(x + 20., y + 20., 2.).unwrap();
                assert_eq!(
                    p.focus(),
                    Some(child_id),
                    "{child} {hidden_on_down} {feedback}"
                );
                assert_eq!(
                    p.host
                        .kernel()
                        .node(id(&p, "presses"))
                        .unwrap()
                        .props
                        .str(PropId::Text),
                    Some("1"),
                    "{child} {hidden_on_down} {feedback}"
                );
            }
        }
    }
}

#[test]
fn mouse_click_uses_the_common_ancestor_of_down_and_release() {
    common_ancestor_clicks(false);
}

#[test]
fn mouse_click_common_ancestor_with_an_acknowledged_display() {
    common_ancestor_clicks(true);
}

#[test]
fn a_wheel_during_a_mouse_press_keeps_the_click_if_the_button_stays_under_it() {
    let mut actual = Vec::new();
    let mut expected = Vec::new();
    for attached in [false, true] {
        for (scrolls, wheel, offset, presses) in [
            (false, None, 0., 1.),
            (false, Some(40.), 0., 1.),
            (true, Some(-40.), 0., 1.),
            (true, Some(40.), 40., 1.),
            (true, Some(300.), 300., 0.),
        ] {
            let source = format!(
                r#"component App
  state presses = 0
  state ups = 0
  action pressed
    presses = presses + 1
  action lifted
    ups = ups + 1
  view
    column width=400
      button press=pressed pointerup=lifted testId="button" width=200 height=200
        text "Go"
      box height={height} flex-shrink=0
"#,
                height = if scrolls { 2000 } else { 0 },
            );
            let (mut p, error) = Presenter::boot_with(
                &crate::test_plan(&source),
                (),
                (400., 500.),
                1.,
                PathBuf::new(),
                PainterChoice::Cpu,
            )
            .unwrap();
            assert!(error.is_none(), "{error:?}");
            if attached {
                let frame = p.display_frame().unwrap();
                assert!(p.display_complete(&frame));
            }
            assert_eq!(p.hit(100., 150.), Some(id(&p, "button")));
            p.pointer_down(100., 150., 1.).unwrap();
            if let Some(dy) = wheel {
                p.wheel_at(100., 150., 0., dy);
            }
            let ups_before_release = p.host.runner().slot("ups").cloned();
            if attached {
                let frame = p.display_frame().unwrap();
                assert!(p.display_complete(&frame));
            }
            p.pointer_up(100., 150., 2.).unwrap();
            let label = format!("attached={attached} scrolls={scrolls} wheel={wheel:?}");
            actual.push((
                label.clone(),
                p.page(),
                ups_before_release,
                p.host.runner().slot("ups").cloned(),
                p.host.runner().slot("presses").cloned(),
            ));
            let number = |n| Some(exact_runner::Value::Number(n));
            expected.push((label, (0., offset), number(0.), number(1.), number(presses)));
        }
    }
    assert_eq!(actual, expected);
}

fn common_ancestor_clicks(attached: bool) {
    // Chrome 151, Input.dispatchMouseEvent: removal suppresses click; hiding
    // does not. Pointerup's style changes happen after click target selection.
    let mut actual = Vec::new();
    let mut expected = Vec::new();
    for direct in [false, true]
        .into_iter()
        .filter(|direct| !attached || !direct)
    {
        for feedback in ["", "-exact-press-scale=0.9"] {
            for (down, up, release, press) in [
                ("fieldDisplay = \"none\"", "", (20., 20.), "parent"),
                ("fieldVisibility = \"hidden\"", "", (20., 20.), "parent"),
                ("parentDisplay = \"none\"", "", (20., 20.), "root"),
                ("parentVisibility = \"hidden\"", "", (20., 20.), "root"),
                ("fieldShown = false", "", (20., 20.), ""),
                ("parentShown = false", "", (20., 20.), ""),
                ("", "", (140., 20.), "parent"),
                ("", "", (250., 160.), "root"),
                ("", "fieldDisplay = \"none\"", (20., 20.), "field"),
                ("", "fieldVisibility = \"hidden\"", (20., 20.), "field"),
                ("", "parentDisplay = \"none\"", (20., 20.), "field"),
                ("", "fieldDisplay = \"none\"", (140., 20.), "parent"),
            ] {
                let source = format!(
                    r#"component App
  state fieldDisplay = "block"
  state fieldVisibility = "inherit"
  state parentDisplay = "block"
  state parentVisibility = "visible"
  state fieldShown = true
  state parentShown = true
  state seen = ""
  action down
    {down}
  action up
    {up}
  action pressed(name: string)
    seen = name
  view
    box width=300 height=200 press=pressed("root")
      if parentShown
        box width=220 height=100 display=parentDisplay visibility=parentVisibility press=pressed("parent")
          if fieldShown
            input testId="field" width=100 height=60 display=fieldDisplay visibility=fieldVisibility pointerdown=down pointerup=up press=pressed("field") {feedback}
          input testId="sibling" width=100 height=60 position="absolute" left=120 top=0 press=pressed("sibling")
      text seen testId="seen"
"#,
                    down = if down.is_empty() { "seen = seen" } else { down },
                    up = if up.is_empty() { "seen = seen" } else { up },
                );
                let (mut p, error) = Presenter::boot_with(
                    &crate::test_plan(&source),
                    (),
                    (300., 200.),
                    1.,
                    PathBuf::new(),
                    PainterChoice::Cpu,
                )
                .unwrap();
                assert!(error.is_none(), "{error:?}");
                if attached {
                    let frame = p.display_frame().unwrap();
                    assert!(p.display_complete(&frame));
                }
                assert_eq!(p.hit(20., 20.), Some(id(&p, "field")));
                if direct {
                    p.set_pointer_kind(PointerKind::Touch);
                }
                p.pointer_down(20., 20., 1.).unwrap();
                p.pointer_move(release.0, release.1, 2.).unwrap();
                p.pointer_up(release.0, release.1, 3.).unwrap();
                let label =
                    format!("direct={direct} {feedback} down={down} up={up} release={release:?}");
                actual.push((
                    label.clone(),
                    p.host
                        .kernel()
                        .node(id(&p, "seen"))
                        .unwrap()
                        .props
                        .str(PropId::Text)
                        .unwrap()
                        .to_string(),
                ));
                expected.push((label, if direct { "" } else { press }.to_string()));
            }
        }
    }
    assert_eq!(actual, expected);
}

#[test]
fn captured_mouse_click_respects_link_ancestry_through_a_child_hidden_by_pointerup() {
    const URL: &str = "https://example.com/child";
    let link = format!("link href=\"{URL}\"");
    let mut actual = Vec::new();
    let mut expected = Vec::new();
    for (hidden, value, parent, presses) in [
        ("display", "none", "box", "press "),
        ("visibility", "hidden", "box", "press "),
        ("display", "none", link.as_str(), ""),
    ] {
        for feedback in ["", "-exact-press-opacity=0.5"] {
            let source = format!(
                r#"component App
  state hidden = "inherit"
  state seen = ""
  action up
    hidden = "{value}"
  action pressed
    seen = `${{seen}}press `
  view
    box width=300 height=200 press=pressed {feedback}
      {parent}
        box testId="child" width=100 height=60 {hidden}=hidden pointerup=up
      text seen testId="seen"
"#
            );
            let (mut p, error) = Presenter::boot_with(
                &crate::test_plan(&source),
                (),
                (300., 200.),
                1.,
                PathBuf::new(),
                PainterChoice::Cpu,
            )
            .unwrap();
            assert!(error.is_none());
            let followed = std::rc::Rc::new(std::cell::Cell::new(false));
            let opened = followed.clone();
            p.set_url_opener(move |url| {
                assert_eq!(url, URL);
                opened.set(true);
                Ok(())
            });
            let frame = p.display_frame().unwrap();
            assert!(p.display_complete(&frame));
            assert_eq!(p.hit(20., 20.), Some(id(&p, "child")));
            p.pointer_down(20., 20., 1.).unwrap();
            p.pointer_up(20., 20., 2.).unwrap();
            let run = p.host.runner();
            assert_eq!(
                run.slot("hidden").and_then(exact_runner::Value::as_str),
                Some(value)
            );
            let seen = run.slot("seen").unwrap().as_str().unwrap().to_owned();
            let label = (hidden, parent, feedback);
            actual.push((label, seen, followed.get()));
            expected.push((label, presses.to_owned(), parent != "box"));
        }
    }
    assert_eq!(actual, expected);
}

#[test]
fn layout_distinguishes_display_none_from_unavailable_geometry() {
    let source = r#"component App
  view
    main navigationKey="shown" navigationBack="back"
      column navigationKey="other"
        box testId="covered" display="none"
      column navigationKey="shown"
        box testId="box" width=80 height=40
        column testId="pane" display="none"
          box testId="child" width=20 height=10
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (200., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let layout = |p: &mut Presenter<()>, name| {
        serde_json::from_str::<serde_json::Value>(&p.layout_json(Some(id(p, name)), false)).unwrap()
            ["node"]
            .clone()
    };
    let frame = p.display_frame().unwrap();
    for name in ["box", "pane", "child"] {
        assert!(layout(&mut p, name)["space"].get("viewport").is_none());
    }
    assert!(p.display_complete(&frame));
    assert_eq!(layout(&mut p, "box")["space"]["viewport"]["w"], 80);
    assert!(layout(&mut p, "covered")["space"].get("viewport").is_none());
    for name in ["pane", "child"] {
        let node = layout(&mut p, name);
        assert_eq!(
            node["space"]["viewport"],
            serde_json::json!({"x":0,"y":0,"w":0,"h":0}),
            "{name}"
        );
        assert_eq!(node["visible"]["hidden"], true);
    }
}
