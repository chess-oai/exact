//! The commands Linux refuses say so in the journal, where an agent reads them.
use super::*;
use crate::presenter::{PainterChoice, PAGE};
use std::path::PathBuf;

const APP: &str = r#"component App
  action start
    startTrace_EXPERIMENTAL()
  action stop
    stopTrace_EXPERIMENTAL(7500)
  view
    column
      button press=start testId="start" height=30
        text "Start"
      button press=stop testId="stop" height=30
        text "Stop"
"#;

fn tap(p: &mut Presenter<()>, name: &str) {
    let kernel = p.host().kernel();
    let view = kernel
        .node_by_key(kernel.find_by_test_id(name)[0])
        .unwrap()
        .id;
    p.tap(view).unwrap();
    p.run_commands(|| ());
}

#[test]
fn a_trace_command_is_refused_in_the_journal() {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(APP),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    tap(&mut p, "start");
    tap(&mut p, "stop");
    let journal = crate::agent::handle(&mut p, r#"{"op":"logs"}"#);
    for name in ["startTrace_EXPERIMENTAL", "stopTrace_EXPERIMENTAL"] {
        assert!(
            journal.contains(&format!(
                "{name} refused: trace recording is on Apple hosts only"
            )),
            "{journal}"
        );
    }
}

#[test]
fn window_full_screen_reaches_the_owner_or_names_the_refusal() {
    let app = APP
        .replace("startTrace_EXPERIMENTAL()", "requestFullscreen()")
        .replace("stopTrace_EXPERIMENTAL(7500)", "exitFullscreen()");
    for (window, reason) in [
        (false, "this host has no window"),
        (true, "not built on this host yet"),
    ] {
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(&app),
            (),
            (400., 800.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        if window {
            p.refuse_window_fullscreen();
        }
        tap(&mut p, "start");
        tap(&mut p, "stop");
        let journal = crate::agent::handle(&mut p, r#"{"op":"logs"}"#);
        for name in ["requestFullscreen", "exitFullscreen"] {
            assert!(
                journal.contains(&format!("{name} refused: {reason}")),
                "{journal}"
            );
        }

        let commands = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = commands.clone();
        p.set_window_fullscreen(move |enter| {
            seen.borrow_mut().push(enter);
            Ok(())
        });
        tap(&mut p, "start");
        tap(&mut p, "stop");
        assert_eq!(*commands.borrow(), [true, false]);
    }
}

// `openURL(url, id)`: `change` at `id` hears whether the URL opened; the
// headless host opens nothing, so it hears `failed`.
#[test]
fn an_open_is_answered_at_the_named_element() {
    const OPEN: &str = r#"component App
  state heard = ""
  action open
    openURL("https://example.com/", "opened")
  action answered(value: string)
    heard = value
  view
    column
      button press=open testId="open" height=30
        text "Open"
      input id="opened" display="none" change=answered
      text heard testId="heard"
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(OPEN),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    tap(&mut p, "open");
    let tree = crate::agent::handle(&mut p, r#"{"op":"tree"}"#);
    assert!(tree.contains("\"failed\""), "{tree}");
}

#[test]
fn scroll_by_moves_the_page_clamps_both_ends_and_leaves_child_scrollers_alone() {
    const TALL: &str = r#"component App
  state divisor = 0
  action down
    scrollBy(0, 200)
  action right
    scrollBy(50, 0)
  action nonFinite
    scrollBy(1 / divisor, 1 / divisor)
  action toEnd
    scrollBy(99999, 99999)
  action toStart
    scrollBy(-99999, -99999)
  action childDown
    scrollBy("child", 0, 80)
  action childEnd
    scrollBy("child", 0, 1 / divisor)
  view
    column width=600
      button "Down" press=down testId="down" height=30
      button "Right" press=right testId="right" height=30
      button "NonFinite" press=nonFinite testId="non-finite" height=30
      button "End" press=toEnd testId="end" height=30
      button "Start" press=toStart testId="start" height=30
      button "Child" press=childDown testId="child-down" height=30
      button "Child end" press=childEnd testId="child-end" height=30
      scroll id="child" testId="child" width=200 height=100
        column height=500
          text "inner"
      column height=1500
        text "spacer"
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(TALL),
        (),
        (400., 600.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let _ = p.frame();
    let child = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("child")[0]).unwrap().id
    };
    tap(&mut p, "child-down");
    assert_eq!(p.scroll_of(child), (0., 80.));
    assert_eq!(p.page, (0., 0.));

    // Page moves by (x, y) while the scrollable child stays put; non-finite deltas read as zero.
    tap(&mut p, "down");
    assert_eq!(p.page, (0., 200.));
    assert_eq!(p.scroll_of(child), (0., 80.));
    tap(&mut p, "right");
    assert_eq!(p.page, (50., 200.));
    assert_eq!(p.scroll_of(child), (0., 80.));
    tap(&mut p, "non-finite");
    assert_eq!(p.page, (50., 200.));

    // Clamped at both ends.
    let doc = p.live_document();
    tap(&mut p, "end");
    assert_eq!(p.page, (doc.0 - 400., doc.1 - 600.));
    tap(&mut p, "start");
    assert_eq!(p.page, (0., 0.));
    assert_eq!(p.scroll_of(child), (0., 80.));
    tap(&mut p, "child-end");
    assert_eq!(p.scroll_of(child), (0., 400.));

    // Zero travel moves zero with no refusal.
    const SHORT: &str = r#"component App
  action down
    scrollBy(0, 200)
  view
    column
      button "Down" press=down testId="down" height=30
"#;
    let (mut s, error) = Presenter::boot_with(
        &crate::test_plan(SHORT),
        (),
        (400., 600.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let _ = s.frame();
    tap(&mut s, "down");
    assert_eq!(s.page, (0., 0.));
    let logs = crate::agent::handle(&mut s, r#"{"op":"logs"}"#);
    assert!(!logs.contains("refused"), "{logs}");
}

#[test]
fn scroll_by_on_a_displayed_page_updates_timelines_and_composes_with_later_scrolls() {
    let app = r#"keyframes progress
  from opacity=0.1
  to opacity=1

component App
  action down
    scrollBy(0, 200)
  action downThenTop
    scrollBy(0, 200)
    scrollIntoView("top", behavior="instant")
  action downThenVisible
    scrollBy(0, 200)
    scrollIntoView("mid", block="nearest")
  view
    column
      button "Down" id="top" press=down testId="down" height=30
      button "Then top" press=downThenTop testId="down-top" height=30
      button "Then visible" press=downThenVisible testId="down-visible" height=30
      box testId="bar" width=200 height=10 animation="progress 1s linear both" animation-timeline="scroll(root y)"
      box height=200
      box id="mid" height=40
      box height=1600
"#;
    let plan = crate::test_plan(app);
    for (input, expected) in [
        ("down", 200.),
        ("reveal-top", 0.),
        ("reveal-visible", 200.),
        ("absolute", 500.),
        ("wheel", 250.),
    ] {
        let (mut p, error) = Presenter::boot_with(
            &plan,
            (),
            (400., 600.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert_eq!(error, None);
        let first = p.display_frame().unwrap();
        assert!(p.display_complete(&first));
        let bar = {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("bar")[0]).unwrap().id
        };
        let at_top = p.host().presented(bar).opacity;
        match input {
            "down" => {
                tap(&mut p, "down");
                assert!(p.host().presented(bar).opacity > at_top);
            }
            "reveal-top" => tap(&mut p, "down-top"),
            "reveal-visible" => tap(&mut p, "down-visible"),
            "absolute" => {
                tap(&mut p, "down");
                assert_eq!(p.scroll_to(PAGE, (0., expected)), Some((0., expected)));
            }
            "wheel" => {
                tap(&mut p, "down");
                p.wheel_at(300., 200., 0., 50.);
            }
            _ => unreachable!(),
        }
        let next = p.display_frame().unwrap();
        assert!(p.display_complete(&next));
        assert_eq!((p.boxes_page.1, p.page.1), (expected, expected), "{input}");
    }
}

/// Refocusing an already-focused hosted field with a different `preventScroll`
/// flag must not queue a fresh `Request::Keyboard` (which would reopen a
/// dismissed Android IME); transferring focus to another hosted field carries
/// the flag on that request (expo/exact#2782).
#[test]
fn hosted_keyboard_request_deduplicates_on_editing_and_field_only() {
    struct Metrics;
    impl crate::fields::FieldMetrics for Metrics {
        fn measure(
            &self,
            face: &crate::fields::FieldFace,
            _: &str,
            width: Option<f32>,
        ) -> [f32; 3] {
            [width.unwrap_or(100.0), face.size * 1.25, face.size]
        }
    }
    let metrics: &'static Metrics = Box::leak(Box::new(Metrics));
    let _hosted = crate::fields::host_here(metrics, 1.0);
    const FIELDS: &str = r#"component App
  action focusA
    focus("a")
  action focusAQuiet
    focus("a", preventScroll=true)
  action focusBQuiet
    focus("b", preventScroll=true)
  action focusCQuietThenDefault
    focus("c", preventScroll=true)
    focus("c")
  action focusDDefaultThenQuiet
    focus("d")
    focus("d", preventScroll=true)
  view
    column width=300 height=400
      button "A" press=focusA testId="goA" height=30
      button "A quiet" press=focusAQuiet testId="goAQuiet" height=30
      button "B quiet" press=focusBQuiet testId="goBQuiet" height=30
      button "C" press=focusCQuietThenDefault testId="goC" height=30
      button "D" press=focusDDefaultThenQuiet testId="goD" height=30
      input id="a" testId="a" value="" width=200 height=30
      input id="b" testId="b" value="" width=200 height=30
      input id="c" testId="c" value="" width=200 height=30
      input id="d" testId="d" value="" width=200 height=30
"#;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(FIELDS),
        (),
        (300., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_requests();
    let view_id = |p: &Presenter<()>, name: &str| {
        let kernel = p.host().kernel();
        kernel
            .node_by_key(kernel.find_by_test_id(name)[0])
            .unwrap()
            .id
    };
    let (a, b, c, d) = (
        view_id(&p, "a"),
        view_id(&p, "b"),
        view_id(&p, "c"),
        view_id(&p, "d"),
    );
    let take_keyboard = |p: &mut Presenter<()>| {
        p.tell_shell();
        let reqs: Vec<_> = p
            .requests
            .queued
            .iter()
            .filter_map(|(_, r)| match r {
                Request::Keyboard(kind, field, prevent) => Some((*kind, *field, *prevent)),
                _ => None,
            })
            .collect();
        let _ = p.take_requests();
        reqs
    };
    let _ = take_keyboard(&mut p);

    tap(&mut p, "goA");
    assert_eq!(take_keyboard(&mut p), [(1, a, false)]);

    // Simulate dismissing the IME while `a` keeps focus; flipping preventScroll on `a`
    // must not queue another Keyboard request.
    tap(&mut p, "goAQuiet");
    assert_eq!(take_keyboard(&mut p), []);
    tap(&mut p, "goA");
    assert_eq!(take_keyboard(&mut p), []);

    // Transferring focus to `b` queues one Keyboard request carrying `preventScroll=true`.
    tap(&mut p, "goBQuiet");
    assert_eq!(take_keyboard(&mut p), [(1, b, true)]);

    // A same-turn no-op `focus(id)` after `focus(id, preventScroll=true)` preserves the
    // `preventScroll=true` from the call that moved focus; the reverse preserves `false`.
    tap(&mut p, "goC");
    assert_eq!(take_keyboard(&mut p), [(1, c, true)]);
    tap(&mut p, "goD");
    assert_eq!(take_keyboard(&mut p), [(1, d, false)]);
}

#[test]
fn set_bounds_and_aspect_ratio_dispatch_validate_and_update_headless_viewport() {
    const BOUNDS_APP: &str = r#"component App
  state zero = 0
  action dock
    setBounds(DOMRect(x=12, y=24, width=480, height=302), true)
    setAspectRatio(16 / 9)
  action unlock
    setAspectRatio(0)
  action badBounds
    setBounds(DOMRect(x=0, y=0, width=zero, height=300), false)
  action badRatio
    setAspectRatio(-1 / (zero + 1))
  view
    column
      button "Dock" press=dock testId="dock" height=30
      button "Unlock" press=unlock testId="unlock" height=30
      button "BadBounds" press=badBounds testId="bad-bounds" height=30
      button "BadRatio" press=badRatio testId="bad-ratio" height=30
"#;
    crate::desktop::clear_displays();
    let plan = crate::test_plan(BOUNDS_APP);

    // Without a desktop window or headless displays, both commands refuse by name.
    let (mut p, error) = Presenter::boot_with(
        &plan,
        (),
        (400., 300.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    tap(&mut p, "dock");
    let logs = crate::agent::handle(&mut p, r#"{"op":"logs"}"#);
    assert!(
        logs.contains("setBounds refused: supported on desktop windows only")
            && logs.contains("setAspectRatio refused: supported on desktop windows only"),
        "{logs}"
    );

    // Invalid runtime values log validation refusals before invoking host callbacks.
    let seen_bounds = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen_ratio = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sb = seen_bounds.clone();
    let sr = seen_ratio.clone();
    p.set_window_bounds(move |rect, animate| {
        sb.borrow_mut().push((rect, animate));
        Ok(())
    });
    p.set_window_aspect_ratio(move |ratio| {
        sr.borrow_mut().push(ratio);
        Ok(())
    });
    tap(&mut p, "bad-bounds");
    tap(&mut p, "bad-ratio");
    assert!(seen_bounds.borrow().is_empty());
    assert!(seen_ratio.borrow().is_empty());
    let logs = crate::agent::handle(&mut p, r#"{"op":"logs"}"#);
    assert!(
        logs.contains("setBounds refused: expected a finite DOMRect with positive dimensions")
            && logs.contains("setAspectRatio refused: expected a positive ratio or zero to unlock"),
        "{logs}"
    );

    // Valid commands forward to installed window callbacks in order.
    tap(&mut p, "dock");
    tap(&mut p, "unlock");
    assert_eq!(*seen_bounds.borrow(), [([12.0, 24.0, 480.0, 302.0], true)]);
    assert_eq!(*seen_ratio.borrow(), [16.0 / 9.0, 0.0]);

    // Headless display service applies setBounds to the headless viewport and tracks ratio.
    crate::desktop::install_headless_displays();
    let (mut hp, error) = Presenter::boot_with(
        &plan,
        (),
        (400., 300.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    tap(&mut hp, "dock");
    assert_eq!(hp.viewport(), (480.0, 302.0));
    assert_eq!(
        crate::desktop::displays().unwrap().window_bounds(),
        Ok(crate::desktop::WindowBounds {
            screen_x: 12.0,
            screen_y: 24.0,
            outer_width: 480.0,
            outer_height: 302.0,
        })
    );
    assert_eq!(hp.headless_aspect_ratio(), Some(16.0 / 9.0));
    tap(&mut hp, "unlock");
    assert_eq!(hp.headless_aspect_ratio(), None);
    crate::desktop::clear_displays();
}

#[test]
fn scroll_into_view_skips_page_alignment_for_viewport_fixed_targets() {
    let app = r#"component App
  action revealFixed
    scrollIntoView("bar", block="start", behavior="instant")
  action revealFixedChild
    scrollIntoView("inner-item", block="start", behavior="instant")
  action revealCbFixed
    scrollIntoView("cb-fixed", block="start", behavior="instant")
  view
    column width=400
      button "Fixed" press=revealFixed testId="go-fixed" height=30
      button "Inner" press=revealFixedChild testId="go-inner" height=30
      button "CB Fixed" press=revealCbFixed testId="go-cb" height=30
      box id="bar" position="fixed" top=200 left=0 width=200 height=80 overflow-y="auto" testId="bar"
        box height=150
        box id="inner-item" height=40
        box height=150
      box height=700
      box width=200 height=120 transform="translateX(0px)"
        box id="cb-fixed" position="fixed" top=20 left=0 width=100 height=40
      box height=800
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(app),
        (),
        (400., 500.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let _ = p.frame();
    let bar = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("bar")[0]).unwrap().id
    };

    // Viewport-fixed target leaves self.page unchanged.
    tap(&mut p, "go-fixed");
    assert_eq!(p.page, (0., 0.));

    // Descendant inside a scrollable viewport-fixed box scrolls that box only, not self.page.
    tap(&mut p, "go-inner");
    assert_eq!(p.page, (0., 0.));
    assert_eq!(p.scroll_of(bar).1, 150.);

    // Fixed element inside a transformed containing block still moves with the document.
    tap(&mut p, "go-cb");
    assert!(
        p.page.1 > 0.,
        "fixed box with transformed containing block must align the page"
    );
}

#[test]
fn scroll_by_stages_against_committed_layout_when_content_grows_on_attached_display() {
    let app = r#"component App
  state tall = false
  state wide = false
  action growPageAndScroll
    tall = true
    wide = true
    scrollBy(120, 220)
    scrollBy(30, 80)
  action growBoxAndScroll
    tall = true
    wide = true
    scrollBy("port", 90, 260)
    scrollBy("port", 10, 40)
  view
    column width=(wide ? 800 : 400)
      button "Page" press=growPageAndScroll testId="grow-page" height=30
      button "Box" press=growBoxAndScroll testId="grow-box" height=30
      scroll id="port" testId="port" width=200 height=100 overflow-x="auto" overflow-y="auto"
        box width=(wide ? 500 : 180) height=(tall ? 700 : 80)
      box height=(tall ? 1400 : 200)
"#;
    // Document form: short page grows and calls scrollBy twice in the same commit.
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(app),
        (),
        (400., 500.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let first = p.display_frame().unwrap();
    assert!(p.display_complete(&first));
    assert_eq!(p.page, (0., 0.));
    tap(&mut p, "grow-page");
    assert_eq!(
        p.page,
        (0., 0.),
        "displayed picture keeps its own page offset until ACK"
    );
    assert_eq!(p.model_page(), (150., 300.));
    let next = p.display_frame().unwrap();
    assert!(p.display_complete(&next));
    assert_eq!(p.page, (150., 300.));
    assert_eq!(p.boxes_page, (150., 300.));

    // Element form: short scroller grows and calls scrollBy twice in the same commit.
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(app),
        (),
        (400., 500.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let port = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("port")[0]).unwrap().id
    };
    let first = p.display_frame().unwrap();
    assert!(p.display_complete(&first));
    assert_eq!(p.scroll_of(port), (0., 0.));
    tap(&mut p, "grow-box");
    assert_eq!(
        p.scroll_of(port),
        (0., 0.),
        "displayed picture keeps its own scroller offset until ACK"
    );
    assert_eq!(p.collection_paint_scroll().unwrap()[&port], (100., 300.));
    let next = p.display_frame().unwrap();
    assert!(p.display_complete(&next));
    assert_eq!(p.scroll_of(port), (100., 300.));
}

#[test]
fn scroll_into_view_defers_for_newly_mounted_target_until_display_presents() {
    let app = r#"component App
  state added = false
  state tick = 0
  action add
    added = true
  action bump
    tick = tick + 1
  action reveal
    scrollIntoView("target", block="end", behavior="instant")
  task reveal_after when added
    after(1, reveal)
  view
    column
      button "Add" press=add testId="add" height=30
      button "Bump" press=bump testId="bump" height=30
      text `${tick}`
      scroll id="scroller" testId="scroller" width=300 height=200 overflow-y="auto"
        for i in range(10) key=i
          box height=60
            text `Row ${i}`
        if added
          box id="target" testId="target" height=50
            text "New item"
"#;
    let boot = || {
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(app),
            (),
            (400., 600.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let f0 = p.display_frame().unwrap();
        assert!(p.display_complete(&f0));
        let scroller = {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("scroller")[0]).unwrap().id
        };
        assert_eq!(p.scroll_of(scroller), (0., 0.));
        (p, scroller)
    };

    // Reveal fires after 1 ms before frame 1 is painted or acknowledged.
    let (mut p, scroller) = boot();
    tap(&mut p, "add");
    let now = p.host.now();
    assert!(p.advance(now + 1.).is_none());
    p.run_commands(|| ());
    let journal = crate::agent::handle_for_window(&mut p, r#"{"op":"logs"}"#);
    assert!(!journal.contains("refused"), "{journal}");
    assert_eq!(
        p.scroll_of(scroller),
        (0., 0.),
        "displayed frame 0 keeps its offset until frame 1 is acknowledged"
    );
    let f1 = p.display_frame().unwrap();
    assert_eq!(p.scroll_of(scroller), (0., 0.));
    assert!(p.display_complete(&f1));
    assert_eq!(p.scroll_of(scroller), (0., 450.));
    assert!(
        !p.dirty,
        "frame 1 was already painted at the staged reveal offset"
    );
    let target = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("target")[0]).unwrap().id
    };
    let port_rect = p.rect_of(scroller).unwrap();
    let target_rect = p.rect_of(target).unwrap();
    assert!(
        ((target_rect.1 + target_rect.3) - (port_rect.1 + port_rect.3)).abs() < 0.5,
        "target {target_rect:?} should align with scroller end {port_rect:?}"
    );

    // An intervening commit before ACK must not clamp away the staged reveal.
    let (mut p, scroller) = boot();
    tap(&mut p, "add");
    let now = p.host.now();
    assert!(p.advance(now + 1.).is_none());
    p.run_commands(|| ());
    let f1 = p.display_frame().unwrap();
    tap(&mut p, "bump");
    assert!(p.display_complete(&f1));
    assert_eq!(p.scroll_of(scroller), (0., 450.));

    // Frame 1 is already submitted before the 1 ms reveal fires; ACK resolves it.
    let (mut p, scroller) = boot();
    tap(&mut p, "add");
    let f1 = p.display_frame().unwrap();
    let now = p.host.now();
    assert!(p.advance(now + 1.).is_none());
    p.run_commands(|| ());
    assert_eq!(p.scroll_of(scroller), (0., 0.));
    assert!(p.display_complete(&f1));
    assert_eq!(p.scroll_of(scroller), (0., 450.));
    let f2 = p.display_frame().unwrap();
    assert!(p.display_complete(&f2));
    let target = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("target")[0]).unwrap().id
    };
    let port_rect = p.rect_of(scroller).unwrap();
    let target_rect = p.rect_of(target).unwrap();
    assert!(
        ((target_rect.1 + target_rect.3) - (port_rect.1 + port_rect.3)).abs() < 0.5,
        "target {target_rect:?} should align with scroller end {port_rect:?}"
    );
}

#[test]
fn deferred_scroll_into_view_handles_removal_smooth_glide_and_multiple_scrollers() {
    let app = r#"component App
  state added = false
  action add
    added = true
  action remove
    added = false
  action revealInstant
    scrollIntoView("target", block="end", behavior="instant")
  action revealSmooth
    scrollIntoView("target", block="end", behavior="smooth")
  action revealBoth
    scrollIntoView("target", block="end", behavior="instant")
    scrollIntoView("second", block="end", behavior="instant")
  view
    column
      button "Add" press=add testId="add" height=30
      button "Remove" press=remove testId="remove" height=30
      button "Instant" press=revealInstant testId="instant" height=30
      button "Smooth" press=revealSmooth testId="smooth" height=30
      button "Both" press=revealBoth testId="both" height=30
      scroll testId="port-a" width=200 height=120 overflow-y="auto"
        for i in range(6) key=i
          box height=50
        if added
          box id="target" testId="target" height=40
      scroll testId="port-b" width=200 height=120 overflow-y="auto"
        for i in range(6) key=i
          box height=50
        if added
          box id="second" testId="second" height=40
"#;
    let boot = || {
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(app),
            (),
            (400., 600.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let f0 = p.display_frame().unwrap();
        assert!(p.display_complete(&f0));
        let port_a = {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("port-a")[0]).unwrap().id
        };
        let port_b = {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("port-b")[0]).unwrap().id
        };
        (p, port_a, port_b)
    };

    // Unmounting the queued target before frame 1 presents drops the reveal cleanly.
    let (mut p, port_a, _) = boot();
    tap(&mut p, "add");
    tap(&mut p, "instant");
    tap(&mut p, "remove");
    let f1 = p.display_frame().unwrap();
    assert!(p.display_complete(&f1));
    assert_eq!(p.scroll_of(port_a), (0., 0.));
    assert!(p.pending_scroll_reveals.is_empty());

    // Smooth deferred reveal starts gliding once frame 1 acknowledges the new target.
    let (mut p, port_a, _) = boot();
    let wall = std::rc::Rc::new(std::cell::Cell::new(0.0));
    let read = wall.clone();
    p.set_live_clock(Some(std::rc::Rc::new(move || read.get())));
    tap(&mut p, "add");
    tap(&mut p, "smooth");
    let f1 = p.display_frame().unwrap();
    assert!(p.display_complete(&f1));
    assert!(
        p.gliding(port_a),
        "smooth reveal should glide after frame 1 acknowledges"
    );
    wall.set(400.0);
    p.tick(400.0);
    assert!(!p.gliding(port_a));
    assert_eq!(p.scroll_of(port_a), (0., 220.));

    // Two independent scrollers with newly mounted targets both land on frame 1 ACK.
    let (mut p, port_a, port_b) = boot();
    tap(&mut p, "add");
    tap(&mut p, "both");
    let f1 = p.display_frame().unwrap();
    assert!(p.display_complete(&f1));
    assert_eq!(p.scroll_of(port_a), (0., 220.));
    assert_eq!(p.scroll_of(port_b), (0., 220.));
}
