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
                ("fieldPointer = \"none\"", "", (20., 20.), "parent"),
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
  state fieldPointer = "auto"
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
            input testId="field" width=100 height=60 display=fieldDisplay visibility=fieldVisibility pointer-events=fieldPointer pointerdown=down pointerup=up press=pressed("field") {feedback}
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

/// A walk's remembered `hidden` answers every node as the climb to the root
/// does, whatever order the walk asks in: under a pushed route, a closed
/// popover, and with the stage still drawing the covered route. It reads each
/// node's own part once per walk, where climbing from every node read its
/// whole ancestry again.
#[test]
fn a_walks_remembered_hidden_matches_the_climb_for_every_node() {
    let source = r##"routes nav
  home "/"
    next "/next"
component App
  action open
    nav = push(nav, "/next")
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for e in stack(nav).filter(x => x.name == "home") key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          button "Open" testId="open" press=open
          column testId="deep"
            row
              column
                box testId="leaf" width=10 height=10
          column id="menu" popover="auto" role="menu"
            row
              text "Inside"
      for e in stack(nav).filter(x => x.name == "next") key=e.id
        column navigationKey=`${e.id}` navigationPresentation="push" position="absolute" inset=0
          row
            text "Next"
"##;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 600.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert_eq!(error, None);
    let check = |p: &Presenter<()>, state: &str| {
        let host = &p.host;
        let kernel = host.kernel();
        let all = kernel.preorder_where(&host.roots(), |_, _| true);
        assert!(all.len() > 10, "{state}: {}", all.len());
        // The home route's root, as a stage drawing it while it is covered names it.
        let home = kernel.node(id(p, "deep")).and_then(|n| n.parent).unwrap();
        let mut hidden_somewhere = false;
        for shown in [vec![], vec![home]] {
            for order in [all.clone(), all.iter().rev().copied().collect()] {
                let mut memo = crate::navigation::HiddenMemo::default();
                for &node in &order {
                    let climbed = host.route_hidden_but(node, &shown);
                    hidden_somewhere |= climbed;
                    assert_eq!(
                        host.route_hidden_memo(node, &shown, &mut memo),
                        climbed,
                        "{state}, shown {shown:?}, node {node:?}"
                    );
                }
                assert!(
                    memo.read <= all.len(),
                    "{state}: read {} for {} nodes",
                    memo.read,
                    all.len()
                );
            }
        }
        hidden_somewhere
    };
    // The closed popover hides its subtree before any push.
    assert!(check(&p, "home"));
    let target = id(&p, "open");
    let (x, y) = p.box_of(target).unwrap().center();
    let now = p.host.now();
    p.pointer_down(x, y, now + 1.).unwrap();
    p.pointer_up(x, y, now + 2.).unwrap();
    assert!(
        p.host.route_visibility(id(&p, "leaf")).0,
        "home covered after the push"
    );
    assert!(check(&p, "pushed"));
}

#[test]
fn visibility_transition_and_keyframes_gate_paint_hit_focus_and_access() {
    let source = r##"keyframes blink
  from visibility="hidden"
  to visibility="visible"

component App
  state hidden = false
  state delayed = true
  state animating = false
  state clicks = 0
  state childClicks = 0
  state overrideClicks = 0
  action toggleHide
    hidden = not hidden
  action showDelayed
    delayed = false
  action startAnim
    animating = true
  action hitTarget
    clicks = clicks + 1
  action hitChild
    childClicks = childClicks + 1
  action hitOverride
    overrideClicks = overrideClicks + 1
  view
    column width=300 height=400 background-color="#ffffff"
      row height=40
        button "Hide" testId="hide-btn" press=toggleHide width=80 height=30
        button "Show" testId="show-btn" press=showDelayed width=80 height=30
        button "Anim" testId="anim-btn" press=startAnim width=80 height=30
      text `${clicks} ${childClicks} ${overrideClicks}` testId="counts" height=20
      box testId="parent" width=240 height=80 background-color="#ff0000" visibility=(hidden ? "hidden" : "visible") transition="opacity 200ms linear, visibility 200ms linear" opacity=(hidden ? 0 : 1) position="relative"
        button "Target" testId="target" press=hitTarget position="absolute" left=4 top=4 width=60 height=40 background-color="#00aa00"
        button "Child" testId="child" press=hitChild position="absolute" left=80 top=4 width=60 height=40 background-color="#0000ff"
        button "Keep" testId="keep" press=hitOverride visibility="visible" position="absolute" left=160 top=4 width=60 height=40 background-color="#ff00ff"
      button "Delayed" testId="delayed" press=hitTarget width=100 height=40 background-color="#00ff00" visibility=(delayed ? "hidden" : "visible") transition="visibility 200ms linear 100ms"
      button "Keyed" testId="keyed" press=hitTarget width=100 height=40 background-color="#0088ff" animation=(animating ? "blink 200ms linear forwards" : "none")
"##;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (300., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let tap_id = |p: &mut Presenter<()>, name: &str, t: f64| {
        let target = id(p, name);
        let (x, y) = p.box_of(target).unwrap().center();
        p.pointer_down(x, y, t).unwrap();
        p.pointer_up(x, y, t + 1.).unwrap();
    };
    let tap_center_of = |p: &mut Presenter<()>, rect: Rect4, t: f64| {
        let (x, y) = (rect.0 + rect.2 / 2., rect.1 + rect.3 / 2.);
        p.pointer_down(x, y, t).unwrap();
        p.pointer_up(x, y, t + 1.).unwrap();
    };
    let counts = |p: &Presenter<()>| {
        let k = p.host().kernel();
        k.node(id(p, "counts"))
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text)
            .unwrap()
            .to_string()
    };
    let access_has = |p: &mut Presenter<()>, test_id: &str| {
        let _ = p.reader_access(1., false);
        p.access_told().iter().any(|n| n.test_id == test_id)
    };

    // Initial frame & accessibility tree.
    let _ = p.frame();
    let _ = p.reader_access(1., true);
    let parent_id = id(&p, "parent");
    let target_id = id(&p, "target");
    let child_id = id(&p, "child");
    let keep_id = id(&p, "keep");
    let delayed_id = id(&p, "delayed");
    let keyed_id = id(&p, "keyed");
    let parent_box = p.box_of(parent_id).unwrap().rect;
    let target_box = p.box_of(target_id).unwrap().rect;
    let child_box = p.box_of(child_id).unwrap().rect;
    let keep_box = p.box_of(keep_id).unwrap().rect;
    let delayed_box = p.box_of(delayed_id).unwrap().rect;

    assert!(access_has(&mut p, "target"));
    assert!(access_has(&mut p, "child"));
    assert!(access_has(&mut p, "keep"));
    assert!(!access_has(&mut p, "delayed"));

    // 1. Trigger visible -> hidden (200ms) at t = 100ms, then focus target while mid-transition.
    tap_id(&mut p, "hide-btn", 100.);
    assert!(p.set_focus(Some(target_id), 110.).is_none());
    assert_eq!(p.focus(), Some(target_id));
    // Halfway through (t = 200ms, elapsed 99ms): still painted, hit-testable, focused, and in a11y!
    p.tick(200.);
    let _ = p.frame();
    assert_ne!(
        rgba(&mut p, parent_box.0 + 2., parent_box.1 + 60.),
        [255, 255, 255, 255],
        "parent stays painted during visible->hidden transition"
    );
    assert_eq!(p.focus(), Some(target_id), "focus survives while visible");
    assert!(
        access_has(&mut p, "target"),
        "a11y keeps target mid-transition"
    );
    assert!(
        access_has(&mut p, "child"),
        "a11y keeps inheriting child mid-transition"
    );
    tap_center_of(&mut p, child_box, 210.);
    assert_eq!(
        counts(&p),
        "0 1 0",
        "inheriting child still hit-tests mid-transition"
    );

    // End of transition (t = 310ms, elapsed > 200ms): flips to hidden!
    p.tick(310.);
    let _ = p.frame();
    assert_eq!(
        rgba(&mut p, parent_box.0 + 2., parent_box.1 + 60.),
        [255, 255, 255, 255],
        "parent unpaints at end of visible->hidden"
    );
    assert_eq!(
        p.focus(),
        None,
        "focus drops automatically when visibility flips hidden"
    );
    assert!(
        !access_has(&mut p, "target"),
        "target leaves a11y at transition end"
    );
    assert!(
        !access_has(&mut p, "child"),
        "inheriting child leaves a11y at transition end"
    );
    assert!(
        access_has(&mut p, "keep"),
        "explicit visibility=visible child stays in a11y"
    );
    tap_center_of(&mut p, target_box, 320.);
    tap_center_of(&mut p, child_box, 325.);
    assert_eq!(
        counts(&p),
        "0 1 0",
        "hidden parent & inheriting child refuse clicks"
    );
    tap_center_of(&mut p, keep_box, 330.);
    assert_eq!(
        counts(&p),
        "0 1 1",
        "explicit visibility=visible child still takes clicks"
    );

    // 2. Mid-transition reversal: visible -> hidden interrupted back to visible stays visible.
    tap_id(&mut p, "hide-btn", 400.); // hidden -> visible (200ms)
    p.tick(450.);
    assert!(
        access_has(&mut p, "target"),
        "hidden->visible flips at start"
    );
    tap_id(&mut p, "hide-btn", 460.); // reverse back to hidden (~60ms shortened)
    p.tick(480.);
    assert!(
        access_has(&mut p, "target"),
        "reversing back to hidden stays visible until end"
    );
    p.tick(600.);
    assert!(
        !access_has(&mut p, "target"),
        "reversed transition settles hidden"
    );

    // 3. Delayed hidden -> visible (delay 100ms, duration 200ms).
    tap_id(&mut p, "show-btn", 700.);
    p.tick(750.);
    let _ = p.frame();
    assert_eq!(
        rgba(&mut p, delayed_box.0 + 10., delayed_box.1 + 10.),
        [255, 255, 255, 255],
        "delayed hidden->visible stays unpainted during delay"
    );
    assert!(!access_has(&mut p, "delayed"));
    tap_center_of(&mut p, delayed_box, 760.);
    assert_eq!(counts(&p), "0 1 1", "unclickable during delay");
    p.tick(820.);
    let _ = p.frame();
    assert_eq!(
        rgba(&mut p, delayed_box.0 + 10., delayed_box.1 + 10.),
        [0, 255, 0, 255],
        "delayed hidden->visible paints immediately after delay"
    );
    assert!(access_has(&mut p, "delayed"));
    tap_center_of(&mut p, delayed_box, 830.);
    assert_eq!(counts(&p), "1 1 1", "clickable immediately after delay");

    // 4. @keyframes animating visibility (hidden -> visible).
    tap_id(&mut p, "anim-btn", 1000.);
    let _ = p.frame();
    assert!(
        !access_has(&mut p, "keyed"),
        "at t=0 of hidden->visible keyframes, hidden"
    );
    assert!(!p.host().paints(keyed_id));
    p.tick(1020.);
    let _ = p.frame();
    assert!(
        p.host().paints(keyed_id),
        "after t>0 of hidden->visible keyframes, visible"
    );
    assert!(access_has(&mut p, "keyed"));
}

#[test]
fn inset_inline_places_and_hit_tests_by_direction() {
    let source = r##"component App
  state rtl = false
  state hits = 0
  action flip
    rtl = not rtl
  action hit
    hits = hits + 1
  view
    main width=400 height=200
      button "Flip" press=flip testId="flip"
      text `${hits}` testId="hits"
      view testId="stage" direction=(rtl ? "rtl" : "ltr") position="relative" width=400 height=100
        button "Go" press=hit testId="btn" position="absolute" top=0 inset-inline-start=10 width=60 height=40
        view testId="stretch" position="absolute" top=50 inset-inline="10 30" height=20
"##;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert_eq!(error, None);
    let _ = p.frame();
    let rel_x = |p: &mut Presenter<()>, name: &str| {
        let sid = id(p, "stage");
        let bid = id(p, name);
        let s = p.box_of(sid).unwrap().rect;
        let b = p.box_of(bid).unwrap().rect;
        (b.0 - s.0, b.2)
    };
    assert_eq!(rel_x(&mut p, "btn"), (10., 60.));
    assert_eq!(rel_x(&mut p, "stretch"), (10., 360.));

    // Flip direction to RTL: button moves to right edge (x = 330) and hit-tests there.
    let flip_id = id(&p, "flip");
    let (fx, fy) = p.box_of(flip_id).unwrap().center();
    p.pointer_down(fx, fy, 10.).unwrap();
    p.pointer_up(fx, fy, 11.).unwrap();
    let _ = p.frame();
    assert_eq!(rel_x(&mut p, "btn"), (330., 60.));
    assert_eq!(rel_x(&mut p, "stretch"), (30., 360.));

    // Clicking the old LTR position misses; clicking the placed RTL position hits!
    let stage_id = id(&p, "stage");
    let stage = p.box_of(stage_id).unwrap().rect;
    p.pointer_down(stage.0 + 30., stage.1 + 20., 20.).unwrap();
    p.pointer_up(stage.0 + 30., stage.1 + 20., 21.).unwrap();
    let hits = |p: &Presenter<()>| {
        p.host()
            .kernel()
            .node(id(p, "hits"))
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text)
            .unwrap()
            .to_string()
    };
    assert_eq!(hits(&p), "0", "old LTR spot misses under RTL");
    p.pointer_down(stage.0 + 360., stage.1 + 20., 30.).unwrap();
    p.pointer_up(stage.0 + 360., stage.1 + 20., 31.).unwrap();
    assert_eq!(hits(&p), "1", "placed RTL spot takes click");
}
