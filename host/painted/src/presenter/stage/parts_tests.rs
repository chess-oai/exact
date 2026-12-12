//! A route's own entrance and exit on the stage (LLP 1013.001): a page that
//! slides in and turns out, a full-screen route that fades, a route that
//! cuts, and one with no part, which keeps Material's shared axis.
use super::*;

/// Linear parts, so that a test can name where the owner is.
const ROUTES: &str = r##"routes nav
  home "/"
    slide "/slide"
    fade "/fade"
    cut "/cut"
    plain "/plain"
keyframes enter
  from translate="50% 0"
keyframes leave
  to opacity=0 rotate="10deg"
keyframes fade-in
  from opacity=0
keyframes fade-out
  to opacity=0
style Slides
  ::view-transition-new
    animation="enter 400ms linear both"
  ::view-transition-old
    animation="leave 400ms linear both"
style Fades
  ::view-transition-new
    animation="fade-in 400ms linear both"
  ::view-transition-old
    animation="fade-out 400ms linear both"
style Cuts
  ::view-transition-new
    animation="none"
  ::view-transition-old
    animation="none"
component App
  action open(url: string)
    nav = push(nav, url)
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` testId="route-home" position="absolute" inset=0 background-color="#ffffff"
            text "Home" testId="home-body"
            button press=open("/slide") testId="open-slide" height=40
              text "Slide"
            button press=open("/fade") testId="open-fade" height=40
              text "Fade"
            button press=open("/cut") testId="open-cut" height=40
              text "Cut"
            button press=open("/plain") testId="open-plain" height=40
              text "Plain"
        if e.name == "slide"
          column navigationKey=`${e.id}` class=Slides testId="route-slide" position="absolute" inset=0 background-color="#ffffff"
            text "Slides" testId="slide-body"
        if e.name == "fade"
          column navigationKey=`${e.id}` class=Fades navigationPresentation="fullscreen" testId="route-fade" position="absolute" inset=0 background-color="#ffffff"
            text "Fades" testId="fade-body"
        if e.name == "cut"
          column navigationKey=`${e.id}` class=Cuts testId="route-cut" position="absolute" inset=0 background-color="#ffffff"
            text "Cuts" testId="cut-body"
        if e.name == "plain"
          column navigationKey=`${e.id}` testId="route-plain" position="absolute" inset=0 background-color="#ffffff"
            text "Plain" testId="plain-body"
"##;

fn inert(p: &Presenter<()>, name: &str) -> bool {
    p.host().route_visibility(id(p, name)).1
}

fn drawn(p: &Presenter<()>, name: &str) -> bool {
    let route = id(p, name);
    !p.host().route_visibility(route).0 || p.stage_shows().contains(&route)
}

/// The leaving and the arriving route's poses now.
fn poses(p: &Presenter<()>) -> (Pose, Pose) {
    p.shift_poses(p.host().now(), None)
}

fn back(p: &mut Presenter<()>) {
    assert!(p.system_back(p.host().now()));
    p.run_commands(|| ());
}

#[test]
fn a_push_plays_the_entrance_over_the_route_beneath_and_the_pop_its_exit() {
    let mut p = phone_source(ROUTES);
    tap(&mut p, "open-slide");
    after(&mut p, 0.0);
    assert!(p.stage_moving());
    // Halfway, the route is a quarter of the window's width in, from 50 %;
    // the route beneath is drawn, at rest, and the arriving route is inert.
    after(&mut p, 200.0);
    let x = rect(&mut p, "slide-body").0;
    assert!(near(x, 412.0 / 4.0), "{x}");
    assert!(drawn(&p, "route-home") && inert(&p, "route-slide"));
    assert_eq!(poses(&p).0, Pose::REST);
    after(&mut p, 250.0);
    assert!(!p.stage_moving() && !inert(&p, "route-slide"));
    assert!(near(rect(&mut p, "slide-body").0, 0.0));
    // The pop poses the kept drawing of the route that left over the route
    // it reveals, which rests.
    let slide = p.host().kernel().node(id(&p, "route-slide")).unwrap().key;
    assert!(
        p.brush.kept(slide),
        "a route whose exit is declared is kept"
    );
    back(&mut p);
    after(&mut p, 200.0);
    assert!(!has(&p, "route-slide") && p.brush.kept(slide));
    let (out, incoming) = poses(&p);
    assert!(
        near(out.rotate, 5.0) && near(out.opacity * 10.0, 5.0),
        "{out:?}"
    );
    assert_eq!(incoming, Pose::REST);
    assert!(near(rect(&mut p, "home-body").0, 0.0));
    after(&mut p, 250.0);
    assert!(!p.stage_moving());
}

#[test]
fn an_advance_that_finishes_a_crossfade_owes_the_rest_frame() {
    let mut p = phone_source(ROUTES);
    tap(&mut p, "open-fade");
    after(&mut p, 200.0);
    assert!(p.stage_moving());
    assert!(!p.dirty);

    assert!(p.advance(p.host().now() + 250.0).is_none());
    assert!(!p.stage_moving());
    assert!(p.dirty());

    back(&mut p);
    after(&mut p, 200.0);
    assert!(p.stage_moving());
    assert!(!p.dirty);

    assert!(p.advance(p.host().now() + 250.0).is_none());
    assert!(!p.stage_moving());
    assert!(p.dirty());
}

#[test]
fn an_offset_routes_exit_scales_its_bar_about_the_routes_centre() {
    let source = ROUTES
        .replace("to opacity=0 rotate=\"10deg\"", "to scale=0.5")
        .replace(
            "class=Slides testId=\"route-slide\" position=\"absolute\" inset=0",
            "class=Slides testId=\"route-slide\" position=\"absolute\" left=40 top=100 right=0 bottom=0",
        )
        .replace(
            "            text \"Slides\" testId=\"slide-body\"",
            "            header\n              text \"Slides\" role=\"heading\"\n            text \"Slides\" testId=\"slide-body\"",
        );
    for transform in [
        "",
        "scale=0.8 transform-origin=\"0 0\"",
        "rotate=5 transform-origin=\"0 0\"",
    ] {
        let source = source.replace("    main ", &format!("    main {transform} "));
        let mut p = phone_source(&source);
        tap(&mut p, "open-slide");
        after(&mut p, 400.0);
        let key = p.host().kernel().node(id(&p, "route-slide")).unwrap().key;
        let route = rect(&mut p, "route-slide");
        let bar = p.bars().0.unwrap().frame;
        let page = p.chrome().frame;
        let centre = (route.0 + route.2 / 2.0, route.1 + route.3 / 2.0);
        back(&mut p);
        after(&mut p, 200.0);
        assert!(p.host().kernel().node_by_key(key).is_none());
        let bar_ts = *p.brush.stage.bars.last().unwrap();
        // Halfway to 0.5, both page and bar scale by 0.75 about the route's
        // painted centre; its ancestors' transform does not shrink the bar.
        let expected = Transform::from_row(
            0.75,
            0.0,
            0.0,
            0.75,
            (bar[0] - page[0]) * 0.75 + centre.0 * 0.25,
            (bar[1] - page[1]) * 0.75 + centre.1 * 0.25,
        );
        let parts = |t: Transform| [t.sx, t.kx, t.ky, t.sy, t.tx, t.ty];
        for (actual, expected) in parts(bar_ts).into_iter().zip(parts(expected)) {
            assert!((actual - expected).abs() < 0.001, "{transform}: {bar_ts:?}");
        }
    }
}

#[test]
fn a_full_screen_route_fades_in_and_out() {
    let mut p = phone_source(ROUTES);
    tap(&mut p, "open-fade");
    after(&mut p, 100.0);
    let (_, arriving) = poses(&p);
    assert!(near(arriving.opacity * 4.0, 1.0), "{arriving:?}");
    assert!(drawn(&p, "route-home"));
    after(&mut p, 400.0);
    // Predictive Back seeks its exit, which only an exit makes possible on
    // a full-screen route.
    let now = p.host().now();
    assert!(p.back_progress(0, 0.0, 0, now));
    assert!(p.back_progress(1, 0.5, 0, now + 50.));
    after(&mut p, 50.0);
    let (out, _) = poses(&p);
    assert!(near(out.opacity * 2.0, 1.0), "{out:?}");
    p.back_progress(2, 0.0, 0, now + 60.);
    after(&mut p, 400.0);
    back(&mut p);
    after(&mut p, 300.0);
    let (out, _) = poses(&p);
    assert!(near(out.opacity * 4.0, 1.0), "{out:?}");
}

#[test]
fn none_cuts_and_no_part_keeps_the_shared_axis() {
    let mut p = phone_source(ROUTES);
    tap(&mut p, "open-cut");
    after(&mut p, 0.0);
    assert!(!p.stage_moving());
    back(&mut p);
    after(&mut p, 0.0);
    assert!(!p.stage_moving());
    tap(&mut p, "open-plain");
    after(&mut p, 0.0);
    let shift = p.stage.shift.as_ref().expect("the shared axis");
    assert!(shift.authored.is_none());
}

#[test]
fn predictive_back_seeks_the_exit_and_the_pop_plays_on_from_there() {
    let mut p = phone_source(ROUTES);
    tap(&mut p, "open-slide");
    after(&mut p, 1000.0);
    let now = p.host().now();
    assert!(p.back_progress(0, 0.0, 0, now));
    assert!(p.back_progress(1, 0.5, 0, now + 50.));
    after(&mut p, 50.0);
    // Linear in time, square-cornered: halfway is the exit's middle.
    let (out, _) = poses(&p);
    assert!(near(out.rotate, 5.0) && out.radius == 0.0, "{out:?}");
    back(&mut p);
    after(&mut p, 0.0);
    let (out, _) = poses(&p);
    assert!(near(out.rotate, 5.0), "{out:?}");
    after(&mut p, 250.0);
    assert!(!p.stage_moving());
}

#[test]
fn a_second_change_ends_the_first_and_plays_its_own() {
    let mut p = phone_source(ROUTES);
    tap(&mut p, "open-slide");
    after(&mut p, 100.0);
    back(&mut p);
    after(&mut p, 0.0);
    let shift = p.stage.shift.as_ref().expect("the exit");
    assert!(!shift.forward && shift.authored.is_some());
    assert!(!inert(&p, "route-home"));
}

#[test]
fn a_part_cuts_when_the_person_asks_for_less_motion() {
    let mut p = phone_source(ROUTES);
    let mut preferences = p.host().runner().viewport().preferences;
    preferences.reduced_motion = true;
    p.set_preferences(preferences);
    tap(&mut p, "open-slide");
    after(&mut p, 0.0);
    assert!(!p.stage_moving() && !inert(&p, "route-slide"));
    assert!(near(rect(&mut p, "slide-body").0, 0.0));
}

/// A shell with no bars has no motion of its own for routes, and plays the
/// motion an author asks for.
#[test]
fn without_bars_a_part_plays() {
    let mut p = boot_source(ROUTES);
    p.frame();
    tap(&mut p, "open-slide");
    after(&mut p, 200.0);
    assert!(p.stage_moving());
    assert!(near(rect(&mut p, "slide-body").0, 412.0 / 4.0));
    after(&mut p, 250.0);
    back(&mut p);
    after(&mut p, 200.0);
    assert!(p.stage_moving());
    assert!(near(poses(&p).0.rotate, 5.0));
    after(&mut p, 250.0);
    tap(&mut p, "open-plain");
    after(&mut p, 0.0);
    assert!(!p.stage_moving(), "no part, no motion");
}

#[test]
fn a_sheet_at_medium_detent_keeps_its_pinned_footer_inside_the_window() {
    let source = r##"routes nav
  home "/"
    sheet "/sheet"
component App
  state continued = 0
  action open
    nav = push(nav, "/sheet")
  action next
    continued = continued + 1
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0
            button press=open testId="open" height=40
              text "Open"
        if e.name == "sheet"
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium large" position="absolute" inset=0 display="flex" flex-direction="column" testId="route-sheet"
            scroll flex=1 min-height=0 testId="body"
              column height=1200
                text "Top"
            button press=next testId="continue" height=48
              text `Continue ${continued}` testId="continue-label"
"##;
    let mut p = phone_source(source);
    tap(&mut p, "open");
    after(&mut p, 1000.0);
    let footer = rect(&mut p, "continue");
    assert!(
        footer.1 + footer.3 <= H + 0.5,
        "pinned footer at medium detent must lie inside the window (H={H}): {footer:?}"
    );
    let sheet_top = p.top_sheet().unwrap().1 .1;
    assert!(
        footer.1 >= sheet_top + SHEET_HANDLE,
        "footer sits below handle: footer={footer:?} top={sheet_top}"
    );
    tap(&mut p, "continue");
    after(&mut p, 0.0);
    assert_eq!(
        p.host()
            .kernel()
            .node(id(&p, "continue-label"))
            .unwrap()
            .props
            .str(PropId::Text),
        Some("Continue 1")
    );

    // Drag up to `large`: sheet height expands and footer stays pinned to the window's bottom.
    let t = p.host().now();
    let y = sheet_top + 10.0;
    p.pointer_down(206.0, y, t).unwrap();
    for (k, dy) in [-4.0, -10.0, -100.0, -250.0, -300.0].iter().enumerate() {
        p.pointer_move(206.0, y + dy, t + 50.0 * (k + 1) as f64)
            .unwrap();
    }
    p.pointer_up(206.0, y - 300.0, t + 400.0).unwrap();
    after(&mut p, 1000.0);
    let expanded_top = p.top_sheet().unwrap().1 .1;
    assert!(
        near(expanded_top, STATUS),
        "settled at large: {expanded_top}"
    );
    let expanded_footer = rect(&mut p, "continue");
    assert!(
        expanded_footer.1 + expanded_footer.3 <= H + 0.5,
        "pinned footer at large detent stays inside the window: {expanded_footer:?}"
    );
}

#[test]
fn a_full_screen_route_fades_out_over_a_modal_sheet() {
    let source = r##"routes nav
  home "/"
    sheet "/sheet"
      studio "/sheet/studio"
keyframes fade-in
  from opacity=0
keyframes fade-out
  to opacity=0
style Fades
  ::view-transition-new
    animation="fade-in 400ms linear both"
  ::view-transition-old
    animation="fade-out 400ms linear both"
component App
  action open(url: string)
    nav = push(nav, url)
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" viewport-fit="cover" width="100%" height="100%" background-color="#101010"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0 background-color="#101010"
            button press=open("/sheet") testId="open-sheet" height=40
              text "Sheet"
        if e.name == "sheet"
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="large" position="absolute" inset=0 background-color="#202020"
            button press=open("/sheet/studio") testId="open-studio" height=40
              text "Studio"
        if e.name == "studio"
          column navigationKey=`${e.id}` navigationPresentation="fullscreen" class=Fades position="absolute" inset=0 background-color="#f0f0f0"
            text "Studio"
"##;
    let mut p = phone_source(source);
    tap(&mut p, "open-sheet");
    after(&mut p, 1000.0);
    tap(&mut p, "open-studio");
    after(&mut p, 1000.0);
    let mid_rgb = |p: &mut Presenter<()>| {
        let pm = p.frame();
        let px = pm.pixel(pm.width() / 2, pm.height() / 2).unwrap();
        (px.red(), px.green(), px.blue())
    };
    assert_eq!(mid_rgb(&mut p), (0xf0, 0xf0, 0xf0));
    back(&mut p);
    after(&mut p, 200.0);
    let (r, g, b) = mid_rgb(&mut p);
    assert!(
        r > 0x70 && r < 0xb0 && r == g && g == b,
        "halfway through a fullscreen exit over a modal sheet, the exiting route must blend above the sheet (got #{r:02x}{g:02x}{b:02x})"
    );
    after(&mut p, 250.0);
    assert_eq!(mid_rgb(&mut p), (0x20, 0x20, 0x20));
}

#[test]
fn a_leaving_route_keeps_its_fixed_descendant_in_its_tape() {
    let source = r##"routes nav
  home "/"
    studio "/studio"
keyframes fade-in
  from opacity=0
keyframes fade-out
  to opacity=0
style Fades
  ::view-transition-new
    animation="fade-in 400ms linear both"
  ::view-transition-old
    animation="fade-out 400ms linear both"
component App
  action open
    nav = push(nav, "/studio")
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" viewport-fit="cover" width="100%" height="100%" background-color="#000000"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0 background-color="#000000"
            button press=open testId="open" height=40
              text "Open"
        if e.name == "studio"
          column navigationKey=`${e.id}` navigationPresentation="fullscreen" class=Fades position="absolute" inset=0 overflow="hidden" background-color="#000000"
            view position="fixed" left=100 top=200 width=100 height=100 background-color="#ffffff"
"##;
    let mut p = phone_source(source);
    tap(&mut p, "open");
    after(&mut p, 1000.0);
    let sample = |p: &mut Presenter<()>| {
        let pm = p.frame();
        let px = pm.pixel(150, 300).unwrap();
        px.red()
    };
    assert_eq!(sample(&mut p), 255);
    back(&mut p);
    after(&mut p, 200.0);
    let mid = sample(&mut p);
    assert!(
        mid > 90 && mid < 170,
        "fixed descendant inside overflow:hidden leaving route must fade in the tape (got {mid})"
    );
    after(&mut p, 250.0);
    assert_eq!(sample(&mut p), 0);
}

/// The last keyboard request emitted to the shell: `(state, field)`.
pub(super) fn keyboard_request(p: &mut Presenter<()>) -> Option<(i32, i32)> {
    p.tell_shell();
    let words = p.take_requests()?;
    let (mut at, mut last) = (0, None);
    while at + 3 <= words.len() {
        if words[at] == 6 {
            last = Some((words[at + 3], words[at + 4]));
        }
        at += 3 + words[at + 2] as usize;
    }
    last
}

#[test]
fn an_authored_entrance_autofocuses_and_requests_keyboard_on_landing() {
    let source = r##"routes nav
  home "/"
    search "/search"
keyframes enter
  from translate="50% 0"
style Slides
  ::view-transition-new
    animation="enter 400ms linear both"
component App
  state q = ""
  action open
    nav = push(nav, "/search")
  action edit(v: string)
    q = v
  view
    main navigationKey=`${top(nav).id}` viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` testId="route-home" position="absolute" inset=0 background-color="#ffffff"
            button press=open testId="open" height=40
              text "Open"
        if e.name == "search"
          column navigationKey=`${e.id}` class=Slides testId="route-search" position="absolute" inset=0 background-color="#ffffff"
            input id="search-input" testId="search-input" value=q input=edit autofocus=true height=44
"##;
    // Phone shell with bars (Android).
    let mut p = phone_source(source);
    p.serve_requests();
    let _ = keyboard_request(&mut p);
    tap(&mut p, "open");
    after(&mut p, 200.0);
    assert!(p.stage_moving() && inert(&p, "route-search"));
    assert_eq!(
        p.focus(),
        None,
        "arriving route stays unfocused mid-entrance"
    );
    assert_eq!(keyboard_request(&mut p), None);

    // On the landing tick itself, autofocus takes focus and emits the keyboard request.
    let field = id(&p, "search-input");
    p.tick(p.host().now() + 250.0);
    assert!(!p.stage_moving() && !inert(&p, "route-search"));
    assert_eq!(p.focus(), Some(field));
    assert_eq!(keyboard_request(&mut p), Some((1, 0)));

    // Desktop painted shell without bars plays ::view-transition-new too.
    let mut desktop = boot_source(source);
    desktop.frame();
    assert!(!desktop.stage_presents());
    tap(&mut desktop, "open");
    after(&mut desktop, 200.0);
    assert!(desktop.stage_moving());
    assert_eq!(desktop.focus(), None);
    let desktop_field = id(&desktop, "search-input");
    desktop.tick(desktop.host().now() + 250.0);
    assert!(!desktop.stage_moving());
    assert_eq!(desktop.focus(), Some(desktop_field));
}

#[test]
fn an_authored_entrance_defers_explicit_focus_until_landing_and_cancels_on_blur() {
    let source = r##"routes nav
  home "/"
    search "/search"
keyframes enter
  from translate="50% 0"
style Slides
  ::view-transition-new
    animation="enter 400ms linear both"
component App
  state q = ""
  action open
    nav = push(nav, "/search")
    focus("target")
  action cancel
    blur()
  action back
    nav = back(nav)
  action edit(v: string)
    q = v
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0 background-color="#ffffff"
            button press=open testId="open" height=40
              text "Open"
        if e.name == "search"
          column navigationKey=`${e.id}` class=Slides position="absolute" inset=0 background-color="#ffffff"
            input id="target" testId="target" value=q input=edit height=44
            button press=cancel testId="cancel" height=40
              text "Cancel"
"##;
    let mut p = phone_source(source);
    tap(&mut p, "open");
    after(&mut p, 200.0);
    assert_eq!(p.focus(), None, "deferred focus waits while arriving");
    let journal = crate::agent::handle(&mut p, r#"{"op":"logs"}"#);
    assert!(
        !journal.contains("refused"),
        "focus during arrival must defer, not refuse: {journal}"
    );
    let target = id(&p, "target");
    p.tick(p.host().now() + 250.0);
    assert_eq!(p.focus(), Some(target));

    // A blur before landing cancels the deferred focus.
    back(&mut p);
    after(&mut p, 500.0);
    tap(&mut p, "open");
    after(&mut p, 100.0);
    p.blur_command(&[]);
    p.tick(p.host().now() + 400.0);
    assert_eq!(
        p.focus(),
        None,
        "blur before landing must cancel deferred focus"
    );
}

#[test]
fn an_authored_entrance_without_autofocus_focuses_the_routes_header_heading_on_landing() {
    let source = r##"routes nav
  home "/"
    detail "/detail"
keyframes enter
  from translate="50% 0"
style Slides
  ::view-transition-new
    animation="enter 400ms linear both"
component App
  action open
    nav = push(nav, "/detail")
  view
    main navigationKey=`${top(nav).id}` viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0 background-color="#ffffff"
            button press=open testId="open" height=40
              text "Open"
        if e.name == "detail"
          column navigationKey=`${e.id}` navigationBar="none" class=Slides testId="route-detail" position="absolute" inset=0 background-color="#ffffff"
            header
              text "Detail" role="heading" aria-level=1 testId="detail-heading"
"##;
    let mut p = phone_source(source);
    tap(&mut p, "open");
    after(&mut p, 200.0);
    assert_eq!(
        p.focus(),
        None,
        "inert arriving route does not take route focus yet"
    );
    let heading = id(&p, "detail-heading");
    p.tick(p.host().now() + 250.0);
    assert_eq!(
        p.focus(),
        Some(heading),
        "header heading takes focus on landing"
    );
}

#[test]
fn explicit_and_pointer_blur_during_authored_entrance_suppress_landing_focus_and_autofocus() {
    let source = r##"routes nav
  home "/"
    search "/search"
    explicit "/explicit"
    headed "/headed"
keyframes enter
  from translate="50% 0"
style Slides
  ::view-transition-new
    animation="enter 400ms linear both"
component App
  state q = ""
  state tickCount = 0
  action open(url: string)
    nav = push(nav, url)
  action openExplicit
    nav = push(nav, "/explicit")
    focus("target")
  action nudge
    tickCount = tickCount + 1
  action back
    nav = back(nav)
  action edit(v: string)
    q = v
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" viewport-fit="cover" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0 background-color="#ffffff"
            button press=open("/search") testId="open-search" height=40
              text "Search"
            button press=openExplicit testId="open-explicit" height=40
              text "Explicit"
            button press=open("/headed") testId="open-headed" height=40
              text "Headed"
        if e.name == "search"
          column navigationKey=`${e.id}` navigationBar="none" class=Slides position="absolute" inset=0 background-color="#ffffff"
            input id="search-input" testId="search-input" value=q input=edit autofocus=true height=44
            button press=nudge testId="nudge" height=40
              text `${tickCount}`
        if e.name == "explicit"
          column navigationKey=`${e.id}` navigationBar="none" class=Slides position="absolute" inset=0 background-color="#ffffff"
            input id="target" testId="target" value=q input=edit height=44
        if e.name == "headed"
          column navigationKey=`${e.id}` navigationBar="none" class=Slides position="absolute" inset=0 background-color="#ffffff"
            header
              text "Headed" role="heading" aria-level=1 testId="headed-title"
"##;
    let mut p = phone_source(source);
    p.serve_requests();
    let _ = keyboard_request(&mut p);

    // Explicit blur() during arrival suppresses landing autofocus and does not reopen it on later commits.
    tap(&mut p, "open-search");
    after(&mut p, 100.0);
    p.blur_command(&[]);
    p.tick(p.host().now() + 350.0);
    assert_eq!(
        p.focus(),
        None,
        "explicit blur suppresses landing autofocus"
    );
    assert_eq!(keyboard_request(&mut p), None);
    let _ = p.advance(p.host().now() + 10.0);
    assert_eq!(
        p.focus(),
        None,
        "consumed autofocus stays suppressed after landing"
    );

    // A subsequent push without blur still autofocuses normally.
    back(&mut p);
    after(&mut p, 500.0);
    tap(&mut p, "open-search");
    after(&mut p, 100.0);
    let field = id(&p, "search-input");
    p.tick(p.host().now() + 350.0);
    assert_eq!(p.focus(), Some(field), "next route push still autofocuses");

    // Pointer blank-space blur (set_focus(None)) during arrival suppresses autofocus...
    back(&mut p);
    after(&mut p, 500.0);
    let _ = keyboard_request(&mut p);
    tap(&mut p, "open-search");
    after(&mut p, 100.0);
    assert!(p.set_focus(None, p.host().now()).is_none());
    p.tick(p.host().now() + 350.0);
    assert_eq!(p.focus(), None, "pointer blur suppresses landing autofocus");
    assert_eq!(keyboard_request(&mut p), None);

    // ...clears deferred focus()...
    back(&mut p);
    after(&mut p, 500.0);
    tap(&mut p, "open-explicit");
    after(&mut p, 100.0);
    assert!(p.set_focus(None, p.host().now()).is_none());
    p.tick(p.host().now() + 350.0);
    assert_eq!(p.focus(), None, "pointer blur cancels deferred focus()");

    // ...and clears deferred route-heading arrival.
    back(&mut p);
    after(&mut p, 500.0);
    tap(&mut p, "open-headed");
    after(&mut p, 100.0);
    assert!(p.set_focus(None, p.host().now()).is_none());
    p.tick(p.host().now() + 350.0);
    assert_eq!(
        p.focus(),
        None,
        "pointer blur cancels deferred heading focus"
    );
}
