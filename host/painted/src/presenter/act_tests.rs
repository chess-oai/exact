//! The person's acts in a painted window (LLP 1123 D6): with them marked, the session keeps one
//! budget of geometry corrections, which their acts renew and nothing else does.
use super::*;
use exact_kernel::ViewId;
use exact_plan::Value;

#[path = "act_settle_tests.rs"]
mod settle;

/// `hero` is one wider than it last read, so every delivery moves it again; a press arms a
/// timer that widens another box.
const GROWING: &str = "shape Rect
  x: number
  y: number
  width: number
  height: number
shape G
  frame: option<Rect>
component App
  state armed = false
  state grows = 0
  action arm
    armed = true
  action grow
    grows = grows + 1
  task tick when armed
    after(10, grow)
  resource g = exactGeometry(\"hero\") as shape G
  derive last = match g.frame { case some(f) => f.width, case none => 0 }
  view
    main width=\"100%\" height=\"100%\"
      column id=\"hero\" testId=\"hero\" width=(last + 1) height=40
      column width=grows height=1
      button \"Arm\" press=arm testId=\"arm\"
";

/// [`GROWING`] with the person's acts marked, its boot's own deliveries made.
fn boot() -> Presenter<()> {
    boot_source(GROWING)
}

/// `source` booted as a shell that marks the person's acts boots it, its boot's own deliveries
/// made.
fn boot_source(source: &str) -> Presenter<()> {
    let plan = crate::test_plan(source);
    let services = crate::app::Services::default().marking_acts();
    let mut config = crate::app::Config::from_bake::<true>(&plan, "{}", services);
    config.mark_the_persons_acts();
    let (p, error) = crate::app::boot_presenter(&mut config, (400., 800.)).unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

fn hero(p: &Presenter<()>) -> f32 {
    let kernel = p.host().kernel();
    kernel
        .node_by_key(kernel.find_by_test_id("hero")[0])
        .unwrap()
        .frame
        .width
}

fn view(p: &Presenter<()>, test_id: &str) -> ViewId {
    let kernel = p.host().kernel();
    kernel
        .node_by_key(kernel.find_by_test_id(test_id)[0])
        .unwrap()
        .id
}

#[test]
fn only_the_persons_act_renews_the_corrections() {
    // Resizes no input identifies, as the agent's, spend the budget and then hold the fact; the
    // same resize made as the person's act renews it for eight more
    let mut p = boot();
    assert!(p.resize(400., 700.).is_none());
    let spent = hero(&p);
    assert!(p.resize(400., 600.).is_none());
    assert_eq!(hero(&p), spent, "held");
    let now = p.host.now();
    assert!(p.person_changed(now, |p| p.resize(400., 500.)).is_none());
    assert_eq!(hero(&p), spent + 8.);
}

#[test]
fn work_the_persons_act_starts_carries_its_mark() {
    // A press made as the person's act arms a timer: the press's dispatch carries the act's
    // mark, so the timer's commit, which moves the layout, renews the spent budget
    let mut p = boot();
    assert!(p.resize(400., 700.).is_none());
    let arm = view(&p, "arm");
    let now = p.host.now();
    p.person(now, |p| p.tap(arm)).unwrap();
    let renewed = hero(&p);
    assert!(p.advance(now + 1_000.).is_none());
    assert_eq!(hero(&p), renewed + 8.);
}

#[test]
fn what_layout_observes_within_an_act_is_not_the_persons() {
    // The person's resize narrows a box whose `resize` handler arms a timer once the boot's own
    // resize event has passed: the host dispatches that event after layout, which carries no
    // mark, so the timer's commit renews nothing
    let source = GROWING
        .replace("state armed = false", "state resizes = 0")
        .replace(
            "action arm\n    armed = true",
            "action sized(width: number, height: number)\n    resizes = resizes + 1",
        )
        .replace("task tick when armed", "task tick when resizes > 1")
        .replace(
            "      button \"Arm\" press=arm testId=\"arm\"\n",
            "      column width=\"50%\" height=10 resize=sized\n",
        );
    let mut p = boot_source(&source);
    assert!(p.resize(400., 700.).is_none());
    let now = p.host.now();
    assert!(p.person_changed(now, |p| p.resize(300., 700.)).is_none());
    let spent = hero(&p);
    assert!(p.advance(now + 1_000.).is_none());
    assert_eq!(hero(&p), spent);
}

#[test]
fn a_timer_due_before_the_persons_input_starts_no_work_of_theirs() {
    // `reveal` is due when the person's tap arrives, so it fires first, as the timer's own work,
    // and moves the focus to `field`; the focus arms `grow`, whose commit moves the layout and
    // renews nothing
    let source = GROWING
        .replace(
            "  task tick when armed\n    after(10, grow)\n",
            "  state looping = false
  action reveal
    focus(\"field\")
  action focused
    looping = true
  task first when armed
    after(150, reveal)
  task second when looping
    after(1000, grow)
",
        )
        .replace(
            "      button \"Arm\" press=arm testId=\"arm\"\n",
            "      button \"Arm\" press=arm testId=\"arm\"
      input id=\"field\" value=\"\" focus=focused
      button \"Other\" testId=\"other\"
",
        );
    let mut p = boot_source(&source);
    assert!(p.resize(400., 700.).is_none());
    let arm = view(&p, "arm");
    p.tap(arm).unwrap();
    let at = p.host.now() + 200.;
    let other = view(&p, "other");
    p.person(at, |p| p.tap(other)).unwrap();
    assert_eq!(p.host.runner().slot("looping"), Some(&Value::Bool(true)));
    let after = hero(&p);
    assert!(p.advance(at + 2_000.).is_none());
    assert_eq!(p.host.runner().slot("grows"), Some(&Value::Number(1.)));
    assert_eq!(hero(&p), after);
}

#[test]
fn the_acts_end_delivers_what_is_owed_when_due_work_yields_before_it() {
    // The person's press changes `seen`, so `copy`, and after it `copyAgain`, are due when the
    // act ends, each yielding its receipt ahead of the end: the end still lands within the act
    // and delivers the comparison the spent budget held
    let source = GROWING
        .replace(
            "  task tick when armed\n    after(10, grow)\n",
            "  state seen = 0
  state copied = 0
  state again = 0
  action bump
    seen = seen + 1
  action copy
    copied = seen
  action copyAgain
    again = copied
  task following key=seen
    change(copy)
  task next key=copied
    change(copyAgain)
",
        )
        .replace("press=arm testId=\"arm\"", "press=bump testId=\"bump\"");
    let mut p = boot_source(&source);
    assert!(p.resize(400., 700.).is_none());
    let spent = hero(&p);
    let bump = view(&p, "bump");
    let now = p.host.now();
    p.person(now, |p| p.tap(bump)).unwrap();
    assert_eq!(p.host.runner().slot("again"), Some(&Value::Number(1.)));
    assert_eq!(hero(&p), spent + 8.);
}

/// [`GROWING`] with a list whose `reachend` arms `grow`, and a press that starts `hero` growing
/// toward a width that shows all of `items`.
fn listing(items: usize) -> String {
    let rows = (0..items)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    GROWING
        .replace(
            "  task tick when armed\n    after(10, grow)\n",
            "  state looping = false
  action end
    looping = true
  task tick when looping
    after(10, grow)
",
        )
        .replace(
            "      button \"Arm\" press=arm testId=\"arm\"\n",
            &format!(
                "      button \"Arm\" press=arm testId=\"arm\"
      list virtualized=true estimated-item-height=60 height=(armed && last > 300 ? 400 : 20) testId=\"items\" reachend=end
        for n in [{rows}] key=n
          text `row ${{n}}`
"
            ),
        )
}

#[test]
fn a_list_edge_the_persons_wheel_reaches_is_their_acts_dispatch() {
    // The wheel scrolls `items` a few rows at a time to its end, whose `reachend` arms `grow`.
    // The rows are shorter than the list estimates, so a scroll may reach the edge only in a
    // later report of its pass. Made by the person, the edge is their act's dispatch, so `grow`
    // renews the budget; made by no input anyone identifies, it renews nothing
    for person in [true, false] {
        let mut p = boot_source(&listing(200));
        assert!(p.resize(400., 700.).is_none());
        let items = view(&p, "items");
        let looping =
            |p: &Presenter<()>| p.host.runner().slot("looping") == Some(&Value::Bool(true));
        for _ in 0..400 {
            let now = p.host.now();
            match person {
                true => drop(p.person(now, |p| p.wheel(items, 0., 60.)).unwrap()),
                false => drop(p.wheel(items, 0., 60.).unwrap()),
            }
            if looping(&p) {
                break;
            }
        }
        assert!(looping(&p));
        let before = hero(&p);
        assert!(p.advance(p.host.now() + 1_000.).is_none());
        assert_eq!(p.host.runner().slot("grows"), Some(&Value::Number(1.)));
        let renewed = if person { 8. } else { 0. };
        assert_eq!(hero(&p), before + renewed, "person {person}");
    }
}

#[test]
fn the_focus_an_acts_handler_moves_is_the_acts() {
    // The person's tap runs `reveal`, whose `focus(...)` moves the focus to `field`; that focus
    // is the act's dispatch, so `grow`, which it arms, renews the budget when its commit moves
    // the layout
    let source = GROWING
        .replace(
            "  task tick when armed\n    after(10, grow)\n",
            "  state looping = false
  action reveal
    focus(\"field\")
  action focused
    looping = true
  task second when looping
    after(1000, grow)
",
        )
        .replace(
            "      button \"Arm\" press=arm testId=\"arm\"\n",
            "      button \"Reveal\" press=reveal testId=\"reveal\"
      input id=\"field\" value=\"\" focus=focused
",
        );
    let mut p = boot_source(&source);
    assert!(p.resize(400., 700.).is_none());
    let reveal = view(&p, "reveal");
    let now = p.host.now();
    p.person(now, |p| p.tap(reveal)).unwrap();
    assert_eq!(p.host.runner().slot("looping"), Some(&Value::Bool(true)));
    let after = hero(&p);
    assert!(p.advance(now + 2_000.).is_none());
    assert_eq!(p.host.runner().slot("grows"), Some(&Value::Number(1.)));
    assert_eq!(hero(&p), after + 8.);
}

#[test]
fn a_command_no_act_issued_runs_bare_within_one() {
    // The person's tap widens a box, whose `resize` handler, a dispatch of what layout observed,
    // opens a URL; the opener answers at once, and the answer's `change` arms `grow`. The answer
    // runs in the act's drain of commands, but the command is not the act's, so `grow`'s commit
    // renews nothing
    let source = GROWING
        .replace(
            "  task tick when armed",
            "  state looping = false
  action sized(width: number, height: number)
    if width == 100
      openURL(\"https://example.com\", \"answer\")
  action answered(status: string)
    looping = true
  task tick when looping",
        )
        .replace(
            "      button \"Arm\" press=arm testId=\"arm\"",
            "      column width=(armed ? 100 : 50) height=10 resize=sized
      input id=\"answer\" value=\"\" change=answered
      button \"Arm\" press=arm testId=\"arm\"",
        );
    let mut p = boot_source(&source);
    p.set_url_opener(|_| Ok(()));
    assert!(p.resize(400., 700.).is_none());
    let arm = view(&p, "arm");
    p.person(p.host.now(), |p| p.tap(arm)).unwrap();
    assert_eq!(p.host.runner().slot("looping"), Some(&Value::Bool(true)));
    let after = hero(&p);
    assert!(p.advance(p.host.now() + 1_000.).is_none());
    assert_eq!(p.host.runner().slot("grows"), Some(&Value::Number(1.)));
    assert_eq!(hero(&p), after);
}

#[test]
fn the_focus_an_acts_due_change_moves_lands_before_its_end() {
    // The person's press makes `next` due, whose change action moves the focus: the presenter
    // runs that command before it sends the act's end, so the focus has landed when the act
    // returns
    let source = GROWING
        .replace(
            "  task tick when armed\n    after(10, grow)\n",
            "  state focused = false
  action reveal
    focus(\"field\")
  action heard
    focused = true
  task next key=armed
    change(reveal)
",
        )
        .replace(
            "      button \"Arm\" press=arm testId=\"arm\"",
            "      input id=\"field\" value=\"\" focus=heard
      button \"Arm\" press=arm testId=\"arm\"",
        );
    let mut p = boot_source(&source);
    assert!(p.resize(400., 700.).is_none());
    assert_eq!(p.host.runner().slot("focused"), Some(&Value::Bool(false)));
    let arm = view(&p, "arm");
    p.person(p.host.now(), |p| p.tap(arm)).unwrap();
    assert_eq!(p.host.runner().slot("focused"), Some(&Value::Bool(true)));
}

#[test]
fn a_replaced_runner_keeps_the_persons_acts_marked() {
    // A live reload installs a runner of its own: it still keeps the session's one budget, so
    // resizes no input identifies spend it and then hold the fact
    let mut p = boot();
    let reloaded = p.reload(&crate::test_plan(GROWING), ()).unwrap();
    assert!(matches!(
        reloaded,
        super::super::replacement::ReloadResult::Applied(None)
    ));
    assert!(p.resize(400., 700.).is_none());
    let spent = hero(&p);
    assert!(p.resize(400., 600.).is_none());
    assert_eq!(hero(&p), spent, "held");
}

#[test]
fn a_resize_the_presenter_refuses_renews_nothing() {
    // A scale of zero is refused and installs nothing, so the spent budget stays spent; the same
    // size at a real new scale renews it
    let mut p = boot();
    assert!(p.resize(400., 700.).is_none());
    let held = hero(&p);
    assert!(p.person_resized(p.host.now(), (400., 700.), 0.).is_some());
    assert_eq!(hero(&p), held);
    assert!(p.person_resized(p.host.now(), (400., 700.), 2.).is_none());
    assert!(hero(&p) > held);
}

#[test]
fn a_back_by_the_roots_navigate_starts_no_work_of_the_persons() {
    // The person's Back key goes back by the root's `navigate`, which arms `grow`: that dispatch
    // is the host's and not the person's, so `grow`'s commit renews nothing. The authored Back
    // control the same key presses is the person's, and the same `grow` renews the budget
    let app = |root: &str, back: &str| {
        format!(
            "routes nav
  home \"/\"
    detail \"/detail\"
{}",
            GROWING
                .replace(
                    "  action arm\n    armed = true\n",
                    "  action open
    nav = push(nav, \"/detail\")
  action follow(url: string)
    armed = true
    nav = go(nav, url)
  action back
    armed = true
    nav = back(nav)
",
                )
                .replace(
                    "    main width=\"100%\" height=\"100%\"",
                    &format!("    main navigationKey=`${{top(nav).id}}` {root} width=\"100%\" height=\"100%\""),
                )
                .replace(
                    "      button \"Arm\" press=arm testId=\"arm\"\n",
                    &format!(
                        "      for e in stack(nav) key=e.id
        column navigationKey=`${{e.id}}` position=\"absolute\" inset=0
          if e.name == \"home\"
            button \"Open\" press=open testId=\"open\"
          if e.name == \"detail\"
            text \"Detail\"
            {back}
"
                    ),
                )
        )
    };
    let control = "button \"Back\" id=\"back\" press=back";
    for (root, back, renewed) in [
        ("navigate=follow", "text \"no control\"", 0.),
        ("navigationBack=\"back\" navigate=follow", control, 8.),
    ] {
        let mut p = boot_source(&app(root, back));
        let open = view(&p, "open");
        p.dispatch_press(open, 0., false);
        assert!(p.resize(400., 700.).is_none());
        let now = p.host.now();
        assert!(p.person(now, |p| p.system_back(now)), "{root}");
        assert_eq!(p.host.runner().slot("armed"), Some(&Value::Bool(true)));
        let after = hero(&p);
        assert!(p.advance(now + 1_000.).is_none());
        assert_eq!(p.host.runner().slot("grows"), Some(&Value::Number(1.)));
        assert_eq!(hero(&p), after + renewed, "{root}");
    }
}

#[test]
fn a_list_edge_a_clamp_reaches_where_the_acts_scroll_began_is_not_the_acts() {
    // The person's wheel scrolls `items`, whose `scroll` handler grows the list until every row
    // fits, so the offset clamps back to where it began and the report reaches the end: the clamp
    // moved the list, not the act, so `grow`, which the edge arms, renews nothing, on a display
    // that acknowledged its picture too. A list that still scrolls keeps the act's move to its
    // end, and its edge renews the budget
    for (fits, renewed, attached) in [(true, 0., false), (true, 0., true), (false, 8., false)] {
        let height = if fits { 400 } else { 150 };
        let source = GROWING
            .replace(
                "  task tick when armed\n    after(10, grow)\n",
                "  state reached = false
  action edge
    reached = true
  action slid(x: number, y: number)
    armed = true
  task tick when reached
    after(10, grow)
",
            )
            .replace(
                "      button \"Arm\" press=arm testId=\"arm\"\n",
                &format!(
                    "      list virtualized=true estimated-item-height=20 height=(armed ? {height} : 40) testId=\"items\" reach-margin=\"0px\" reachend=edge scroll=slid
        for n in [0, 1, 2, 3, 4, 5, 6, 7] key=n
          text `${{n}}` height=20
"
                ),
            );
        let mut p = boot_source(&source);
        assert!(p.resize(400., 700.).is_none());
        // (a display that acknowledged its picture reports the offset that picture shows)
        if attached {
            let frame = p.display_frame().expect("a picture");
            assert!(p.display_complete(&frame));
        }
        let items = view(&p, "items");
        let now = p.host.now();
        p.person(now, |p| p.wheel(items, 0., 15.)).unwrap();
        if !attached {
            assert_eq!(p.scroll_of(items).1 == 0., fits, "fits {fits}");
        }
        assert_eq!(p.host.runner().slot("reached"), Some(&Value::Bool(true)));
        let after = hero(&p);
        assert!(p.advance(now + 1_000.).is_none());
        assert_eq!(p.host.runner().slot("grows"), Some(&Value::Number(1.)));
        assert_eq!(hero(&p), after + renewed, "fits {fits}");
    }
}

#[test]
fn a_dispatch_of_the_act_held_behind_due_work_lands_within_it() {
    // The person's tap on `bump` makes `copy` due, so the runner holds their tap on `reveal`
    // behind it. The presenter lands both before it sends the act's end, so the focus `reveal`
    // moves is the act's, and `grow`, which the focus arms, renews the budget
    let source = GROWING
        .replace(
            "  task tick when armed\n    after(10, grow)\n",
            "  state seen = 0
  state copied = 0
  state looping = false
  action bump
    seen = seen + 1
  action copy
    copied = seen
  action reveal
    focus(\"field\")
  action focused
    looping = true
  task following key=seen
    change(copy)
  task second when looping
    after(1000, grow)
",
        )
        .replace(
            "      button \"Arm\" press=arm testId=\"arm\"\n",
            "      button \"Bump\" press=bump testId=\"bump\"
      button \"Reveal\" press=reveal testId=\"reveal\"
      input id=\"field\" value=\"\" focus=focused
",
        );
    let mut p = boot_source(&source);
    assert!(p.resize(400., 700.).is_none());
    let (bump, reveal) = (view(&p, "bump"), view(&p, "reveal"));
    let now = p.host.now();
    p.person(now, |p| {
        p.tap(bump)?;
        p.tap(reveal)
    })
    .unwrap();
    assert_eq!(p.host.runner().slot("looping"), Some(&Value::Bool(true)));
    let after = hero(&p);
    assert!(p.advance(now + 2_000.).is_none());
    assert_eq!(p.host.runner().slot("grows"), Some(&Value::Number(1.)));
    assert_eq!(hero(&p), after + 8.);
}

#[test]
fn an_act_that_renews_a_spent_budget_raises_no_alert() {
    // `hero` stops growing at the width the budget's last correction publishes, so resizes no
    // input identifies leave it settled with the budget spent. The person's tap then widens it:
    // the deliveries within the act are skipped, since they could publish nothing, and the one
    // after the act's end publishes, so the development alert says nothing
    let mut p = boot();
    assert!(p.resize(400., 700.).is_none());
    let cap = hero(&p) - 1.;
    let source = GROWING
        .replace("state armed = false", "state wide = false")
        .replace(
            "action arm\n    armed = true",
            "action widen\n    wide = true",
        )
        .replace("  task tick when armed\n    after(10, grow)\n", "")
        .replace(
            "derive last = match g.frame { case some(f) => f.width, case none => 0 }",
            &format!(
                "derive last = match g.frame {{ case some(f) => f.width, case none => 0 }}
  derive next = last < {cap} ? last + 1 : last"
            ),
        )
        .replace(
            "width=(last + 1) height=40",
            "width=(wide ? 300 : next) height=40",
        )
        .replace("press=arm testId=\"arm\"", "press=widen testId=\"widen\"");
    let mut p = boot_source(&source);
    p.host.runner_mut().admit_live(None);
    let said = |p: &Presenter<()>| {
        (p.host.runner().journal())
            .filter(|line| line.contains("geometry-feedback"))
            .count()
    };
    assert!(p.resize(400., 700.).is_none());
    assert!(p.resize(400., 600.).is_none());
    assert!(p.host.runner().geometry_spent());
    let before = said(&p);
    let widen = view(&p, "widen");
    p.person(p.host.now(), |p| p.tap(widen)).unwrap();
    assert_eq!(said(&p), before);
    assert_eq!(hero(&p), 300.);
}

/// [`GROWING`] with a field whose focus arms `grow`, and a change task the press makes due that
/// moves the focus there.
fn revealing() -> String {
    GROWING
        .replace(
            "  task tick when armed\n    after(10, grow)\n",
            "  state focused = false
  action reveal
    focus(\"field\")
  action heard
    focused = true
  task next when armed key=armed
    change(reveal)
  task later when focused
    after(1000, grow)
",
        )
        .replace(
            "      button \"Arm\" press=arm testId=\"arm\"\n",
            "      button \"Arm\" press=arm testId=\"arm\"
      input id=\"field\" value=\"\" focus=heard
",
        )
}

#[test]
fn the_focus_a_change_task_of_the_act_moves_keeps_its_lineage() {
    // The person's press makes `next` due, whose change action moves the focus within the act:
    // its commit carries the press's lineage, so the focus is the act's, and `grow`, which the
    // focus arms, renews the budget
    let mut p = boot_source(&revealing());
    assert!(p.resize(400., 700.).is_none());
    let arm = view(&p, "arm");
    p.person(p.host.now(), |p| p.tap(arm)).unwrap();
    assert_eq!(p.host.runner().slot("focused"), Some(&Value::Bool(true)));
    let after = hero(&p);
    assert!(p.advance(p.host.now() + 2_000.).is_none());
    assert_eq!(p.host.runner().slot("grows"), Some(&Value::Number(1.)));
    assert_eq!(hero(&p), after + 8.);
}

#[test]
fn on_a_live_clock_the_act_ends_after_what_its_commits_made_due() {
    // The tap arrives at 100 ms and its commit samples the live clock at 101, where the change
    // task it makes due falls: the act settles to the latest time its commits took, so the focus
    // has landed when it returns
    let mut p = boot_source(&revealing());
    assert!(p.resize(400., 700.).is_none());
    let wall = std::rc::Rc::new(std::cell::Cell::new(100.));
    let sample = wall.clone();
    p.set_live_clock(Some(std::rc::Rc::new(move || sample.get())));
    let arm = view(&p, "arm");
    p.person(100., |p| {
        wall.set(101.);
        p.tap(arm)
    })
    .unwrap();
    assert_eq!(p.host.runner().slot("focused"), Some(&Value::Bool(true)));
}

#[test]
fn an_act_that_spends_the_last_corrections_raises_no_alert() {
    // The tap starts `hero` growing to 110, ten corrections from 100, with the budget unspent:
    // the deliveries within the act spend eight and stop, and the act's end renews for the rest,
    // so the development alert says nothing
    let source = GROWING.replace(
        "width=(last + 1) height=40",
        "width=(armed ? (last < 110 ? last + 1 : last) : 100) height=40",
    );
    let mut p = boot_source(&source);
    p.host.runner_mut().admit_live(None);
    let said = |p: &Presenter<()>| {
        (p.host.runner().journal())
            .filter(|line| line.contains("geometry-feedback"))
            .count()
    };
    let before = said(&p);
    let arm = view(&p, "arm");
    p.person(p.host.now(), |p| p.tap(arm)).unwrap();
    assert_eq!(hero(&p), 110.);
    assert_eq!(said(&p), before);
}

#[test]
fn a_change_within_a_change_of_the_persons_ends_once() {
    // A change of the person's made inside another renews the spent budget once, for eight
    // corrections, not twice
    let mut p = boot();
    assert!(p.resize(400., 700.).is_none());
    let spent = hero(&p);
    let now = p.host.now();
    let inner = p.person_changed(now, |p| p.person_changed(now, |p| p.resize(400., 500.)));
    assert!(inner.is_none());
    assert_eq!(hero(&p), spent + 8.);
}

#[test]
fn on_a_live_clock_the_act_settles_through_what_an_answer_makes_due_later() {
    // The tap's commit samples 101 ms and makes `first` due, which opens a URL; the opener answers
    // at once, at 102 ms, and the answer makes `second` due there, which moves the focus. The act
    // settles to each later time its commits take, so the focus has landed when it returns
    let source = revealing()
        .replace(
            "  task next when armed key=armed\n    change(reveal)\n",
            "  state answered = false
  action ask
    openURL(\"https://example.com\", \"answer\")
  action answer(status: string)
    answered = true
  task first when armed key=armed
    change(ask)
  task second when answered key=answered
    change(reveal)
",
        )
        .replace(
            "      input id=\"field\" value=\"\" focus=heard\n",
            "      input id=\"answer\" value=\"\" change=answer
      input id=\"field\" value=\"\" focus=heard
",
        );
    let mut p = boot_source(&source);
    assert!(p.resize(400., 700.).is_none());
    let wall = std::rc::Rc::new(std::cell::Cell::new(100.));
    let sample = wall.clone();
    p.set_live_clock(Some(std::rc::Rc::new(move || sample.get())));
    let answered = wall.clone();
    p.set_url_opener(move |_| {
        answered.set(102.);
        Ok(())
    });
    let arm = view(&p, "arm");
    p.person(100., |p| {
        wall.set(101.);
        p.tap(arm)
    })
    .unwrap();
    assert_eq!(p.host.runner().slot("answered"), Some(&Value::Bool(true)));
    assert_eq!(p.host.runner().slot("focused"), Some(&Value::Bool(true)));
}

#[test]
fn a_dispatch_of_the_act_held_behind_a_long_chain_keeps_its_lineage() {
    // The tap on `bump` starts a chain of twenty change tasks, longer than the act's settlement
    // takes turns, and the runner holds the tap on `reveal` behind it. The focus `reveal` moves
    // still carries the act's lineage, so `grow`, which the focus arms, renews the budget
    let mut chain = String::from(
        "  state focused = false
  action reveal
    focus(\"field\")
  action heard
    focused = true
  task later when focused
    after(1000, grow)
  action bump
    step_0 = true
",
    );
    for n in 0..20 {
        chain.push_str(&format!(
            "  state step_{n} = false
  action advance_{n}
    step_{} = true
  task next_{n} when step_{n} key=step_{n}
    change(advance_{n})
",
            n + 1
        ));
    }
    chain.push_str("  state step_20 = false\n");
    let source = GROWING
        .replace("  task tick when armed\n    after(10, grow)\n", &chain)
        .replace(
            "      button \"Arm\" press=arm testId=\"arm\"\n",
            "      button \"Bump\" press=bump testId=\"bump\"
      button \"Reveal\" press=reveal testId=\"reveal\"
      input id=\"field\" value=\"\" focus=heard
",
        );
    let mut p = boot_source(&source);
    assert!(p.resize(400., 700.).is_none());
    let (bump, reveal) = (view(&p, "bump"), view(&p, "reveal"));
    let now = p.host.now();
    p.person(now, |p| {
        p.tap(bump)?;
        p.tap(reveal)
    })
    .unwrap();
    assert_eq!(p.host.runner().slot("step_20"), Some(&Value::Bool(true)));
    assert_eq!(p.host.runner().slot("focused"), Some(&Value::Bool(true)));
    let after = hero(&p);
    assert!(p.advance(now + 2_000.).is_none());
    assert_eq!(p.host.runner().slot("grows"), Some(&Value::Number(1.)));
    assert_eq!(hero(&p), after + 8.);
}

#[test]
fn an_act_ends_after_its_long_chain_and_the_focus_held_behind_it() {
    // The tap on `bump` starts a chain of twenty change tasks, and the runner holds the tap on
    // `reveal` behind it, whose focus sets `hero` to 200 wide. The act settles all of it before it
    // ends, so the renewal is spent on the layout the act left and the fact reads 200
    let mut chain = String::from(
        "  state focused = false
  action reveal
    focus(\"field\")
  action heard
    focused = true
  action bump
    step_0 = true
",
    );
    for n in 0..20 {
        chain.push_str(&format!(
            "  state step_{n} = false
  action advance_{n}
    step_{} = true
  task next_{n} when step_{n} key=step_{n}
    change(advance_{n})
",
            n + 1
        ));
    }
    chain.push_str("  state step_20 = false\n");
    let source = GROWING
        .replace("  task tick when armed\n    after(10, grow)\n", &chain)
        .replace(
            "width=(last + 1) height=40",
            "width=(focused ? 200 : (last + 1)) height=40",
        )
        .replace(
            "      button \"Arm\" press=arm testId=\"arm\"\n",
            "      button \"Bump\" press=bump testId=\"bump\"
      button \"Reveal\" press=reveal testId=\"reveal\"
      input id=\"field\" value=\"\" focus=heard
",
        );
    let mut p = boot_source(&source);
    assert!(p.resize(400., 700.).is_none());
    let (bump, reveal) = (view(&p, "bump"), view(&p, "reveal"));
    let now = p.host.now();
    p.person(now, |p| {
        p.tap(bump)?;
        p.tap(reveal)
    })
    .unwrap();
    assert_eq!(p.host.runner().slot("focused"), Some(&Value::Bool(true)));
    assert_eq!(hero(&p), 200.);
    assert_eq!(p.host.runner().derive("last"), Some(&Value::Number(200.)));
}

#[test]
fn on_a_live_clock_a_timer_slower_than_its_period_fires_once_per_settlement() {
    // Each tick of `every(10, grow)` commits for longer than its period, so each sample of the
    // live clock finds the next tick due. An input settles before it opens its act and again
    // before it ends; each settlement fires the timer once and leaves its later ticks to the timer
    // loop, rather than chasing the clock
    let source = GROWING.replace(
        "  task tick when armed\n    after(10, grow)\n",
        "  task tick mount\n    every(10, grow)\n",
    );
    let mut p = boot_source(&source);
    let wall = std::rc::Rc::new(std::cell::Cell::new(1000.));
    let sample = wall.clone();
    p.set_live_clock(Some(std::rc::Rc::new(move || {
        sample.set(sample.get() + 15.);
        sample.get()
    })));
    let grows = |p: &Presenter<()>| match p.host.runner().slot("grows") {
        Some(Value::Number(n)) => *n,
        other => panic!("{other:?}"),
    };
    let before = grows(&p);
    p.person(wall.get(), |_| ());
    assert!(grows(&p) - before <= 2., "{}", grows(&p) - before);
}

#[test]
fn on_a_live_clock_a_waited_timer_elsewhere_fires_no_timer_in_the_settlement() {
    // A timer with a `wait=`, however far off, makes applying a batch admit the timers' waits,
    // which fires what is due: the settlement applies its later turns at the input's time, so the
    // slow `every(10, grow)` still fires at most once per settlement
    let source = GROWING.replace(
        "  task tick when armed\n    after(10, grow)\n",
        "  action idle
    armed = armed
  task tick mount
    every(10, grow)
  task far mount
    after(1000000, idle, wait=idle)
",
    );
    let mut p = boot_source(&source);
    let wall = std::rc::Rc::new(std::cell::Cell::new(1000.));
    let sample = wall.clone();
    p.set_live_clock(Some(std::rc::Rc::new(move || {
        sample.set(sample.get() + 15.);
        sample.get()
    })));
    let grows = |p: &Presenter<()>| match p.host.runner().slot("grows") {
        Some(Value::Number(n)) => *n,
        other => panic!("{other:?}"),
    };
    let before = grows(&p);
    p.person(wall.get(), |_| ());
    assert!(grows(&p) - before <= 2., "{}", grows(&p) - before);
}

#[test]
fn person_window_display_renews_only_on_an_installed_change() {
    use exact_runner::viewport::DisplayMode;

    let mut p = boot();
    assert!(p.resize(400., 700.).is_none());
    let spent = hero(&p);
    assert!(p.resize(400., 600.).is_none());
    assert_eq!(hero(&p), spent);

    // Non-person display update (e.g. a queued full-screen command) never renews the budget.
    assert!(p
        .set_window_display((960., 540.), 1., DisplayMode::Fullscreen, true, None)
        .is_none());
    assert_eq!(hero(&p), spent);

    // Refused and unchanged person updates renew nothing.
    let now = p.host.now();
    assert!(p
        .person_window_display(now, (0., 540.), 1., DisplayMode::Fullscreen, true, None)
        .is_some());
    assert_eq!(hero(&p), spent);
    assert!(p
        .person_window_display(now, (960., 540.), 1., DisplayMode::Fullscreen, true, None)
        .is_none());
    assert_eq!(hero(&p), spent);

    // An installed native scale-and-size change renews once even when mode and area stay equal.
    assert!(p
        .person_window_display(now, (640., 360.), 1.5, DisplayMode::Fullscreen, true, None)
        .is_none());
    assert_eq!(hero(&p), spent + 8.);
}

#[test]
fn viewport_translate_starts_with_sibling_resize_transition_and_survives_layout_error() {
    use crate::content_region::{test_service, ContentRegionRegistration};
    use crate::presenter::PainterChoice;
    use exact_kernel::style::relative::TranslateLength::{Points, Viewport};
    use exact_kernel::{Op, StyleId, StyleProps, StyleValue, ViewportUnit};
    use std::path::PathBuf;

    // 1. Retained 50vh translate starts at the same moment as a sibling transition
    //    started by the same resize, on both a driven resize and a marked idle
    //    person_resized, while an unrelated due timer fade keeps main's order.
    let src = r#"shape Viewport
  width: number
  height: number
component App
  resource v = exactViewport() as shape Viewport
  state timer_faded = false
  action fade_timer
    timer_faded = true
  task arm mount
    after(100, fade_timer)
  view
    column width="100%" height="100%"
      box testId="mover" width=20 height=20
      box testId="peer" width=20 height=20 opacity=(v.height >= 500 ? 0 : 1) transition="opacity 1s linear"
      box testId="timed" width=20 height=20 opacity=(timer_faded ? 0 : 1) transition="opacity 1s linear"
"#;
    let attach_vh50 = |p: &mut Presenter<()>| {
        let mover = view(p, "mover");
        let apply = |p: &mut Presenter<()>, patch: StyleProps| {
            let (root, epoch) = (p.host.roots()[0], p.host.kernel().epoch() + 1);
            let receipt = p
                .host
                .runner_mut()
                .kernel_mut()
                .apply(
                    root,
                    epoch,
                    &[Op::SetStyle {
                        id: mover,
                        patch: Box::new(patch),
                    }],
                )
                .unwrap();
            assert_eq!(
                p.host.commit(
                    &[exact_runner::Timed {
                        at_ms: p.host.now(),
                        receipt,
                    }],
                    None
                ),
                None
            );
        };
        let mut vh50 = StyleProps::default();
        vh50.set_viewport_translate(
            StyleId::Translate,
            [Points(0.), Viewport(ViewportUnit::Vh, 50.)],
        )
        .unwrap();
        apply(p, vh50);
        let mut tr = StyleProps::default();
        tr.set_dynamic(
            StyleId::Transition,
            &StyleValue::Text("translate 1s linear".into()),
        )
        .unwrap();
        apply(p, tr);
        mover
    };

    // Driven resize at current clock: both start together and end at restated targets.
    let boot_200 = || {
        let (mut p, err) = Presenter::boot_with(
            &crate::test_plan(src),
            (),
            (400., 200.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(err.is_none(), "{err:?}");
        p.host.pin_lowering(false);
        p.host.mark_inputs();
        p
    };
    let mut driven = boot_200();
    let mover = attach_vh50(&mut driven);
    let peer = view(&driven, "peer");
    let _ = driven.clock(1000.);
    assert_eq!(driven.host.presented(mover).translate, (0., 100.));
    assert_eq!(driven.host.presented(peer).opacity, 1.);
    assert_eq!(driven.resize(400., 600.), None);
    for t in [1000., 1250., 1500., 1750., 2000.] {
        let _ = driven.clock(t);
        let tr_progress = (driven.host.presented(mover).translate.1 - 100.) / 200.;
        let op_progress = 1. - driven.host.presented(peer).opacity;
        assert!(
            (tr_progress - op_progress).abs() < 1e-3,
            "at {t} ms translate progress {tr_progress} differed from peer opacity progress {op_progress}"
        );
    }
    assert_eq!(driven.host.presented(mover).translate, (0., 300.));
    assert_eq!(driven.host.presented(peer).opacity, 0.);

    // Marked idle person_resized at 600 ms: translate starts at the exact same moment as
    // the sibling resize transition, and the 100 ms timer fade is already at 0.5 (main's order).
    let mut marked = boot_200();
    let mover = attach_vh50(&mut marked);
    let peer = view(&marked, "peer");
    let timed = view(&marked, "timed");
    assert_eq!(marked.host.presented(mover).translate, (0., 100.));
    assert_eq!(marked.host.presented(peer).opacity, 1.);
    assert_eq!(marked.person_resized(600., (400., 600.), 1.), None);
    assert!(
        (marked.host.presented(timed).opacity - 0.5).abs() < 1e-2,
        "unrelated 100 ms fade at 600 ms report must stay at 0.5, got {}",
        marked.host.presented(timed).opacity
    );
    for (t, expected) in [(600., 0.), (800., 0.2), (1000., 0.4), (1600., 1.)] {
        if t > 600. {
            let _ = marked.clock(t);
        }
        let tr_progress = (marked.host.presented(mover).translate.1 - 100.) / 200.;
        let op_progress = 1. - marked.host.presented(peer).opacity;
        assert!(
            (tr_progress - expected).abs() < 1e-3,
            "at {t} ms marked translate progress {tr_progress} expected {expected}"
        );
        assert!(
            (tr_progress - op_progress).abs() < 1e-3,
            "at {t} ms marked translate progress {tr_progress} differed from peer opacity progress {op_progress}"
        );
    }
    assert_eq!(marked.host.presented(mover).translate, (0., 300.));
    assert_eq!(marked.host.presented(peer).opacity, 0.);

    // 2. A layout error after an accepted resize (removing a content-region owner)
    //    never panics, never rewinds the clock, and leaves restated_is_empty().
    let _service = test_service();
    let region_src = r#"shape Viewport
  width: number
  height: number
component App
  resource v = exactViewport() as shape Viewport
  view
    column width="100%" height="100%"
      box testId="mover" width=20 height=20
      if v.height < 600
        view id="owner" width=400 height=200 overflow-x="hidden" overflow-y="hidden"
          scroll id="content" width=400 height=200
            view height=300
              text "Body" font-size=20
          text "Pending" id="pending" position="absolute"
"#;
    let (mut rp, err) = Presenter::boot_region_with_fixture_fonts(
        &crate::test_plan(region_src),
        (),
        (400., 500.),
        1.,
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
        ContentRegionRegistration {
            activate: None,
            owner: "owner",
            content: "content",
            pending: "pending",
        },
    )
    .unwrap();
    assert!(err.is_none(), "{err:?}");
    rp.host.pin_lowering(false);
    rp.host.mark_inputs();
    let rmover = attach_vh50(&mut rp);
    let err = rp.person_resized(600., (400., 600.), 1.);
    assert!(
        err.is_some(),
        "removing content-region owner must return layout error"
    );
    assert!(rp.host.kernel().restated_is_empty());
    assert!(rp.host.now() >= rp.host.engine().now() * 1000. - 1e-6);
    assert_eq!(
        rp.host.kernel().node(rmover).unwrap().style.translate.y,
        300.
    );
    assert_eq!(rp.host.presented(rmover).translate.1, 250.);
    assert!(rp.host.motion());
}

#[test]
fn deferred_held_tap_carries_act_lineage_and_person_window_ignores_keyboard_only() {
    // A touch tap inside a zoomable container is held for DOUBLE_TAP_MS before firing `press`:
    // when started inside `person`, the timer `press` arms carries lineage and renews the budget;
    // an unmarked tap does not.
    let zoom_src = GROWING.replace(
        "      button \"Arm\" press=arm testId=\"arm\"\n",
        "      scroll width=300 height=120 -exact-max-zoom=3\n        box testId=\"arm\" width=200 height=80 press=arm\n",
    );
    for person in [true, false] {
        let mut p = boot_source(&zoom_src);
        p.set_pointer_kind(crate::presenter::PointerKind::Touch);
        assert!(p.resize(400., 700.).is_none());
        let arm = view(&p, "arm");
        let (x, y, w, h) = p.rect_of(arm).unwrap();
        let (cx, cy) = (x + w / 2., y + h / 2.);
        let t0 = p.host.now();
        if person {
            p.person(t0, |p| p.pointer_down(cx, cy, t0)).unwrap();
            p.person(t0 + 10., |p| p.pointer_up(cx, cy, t0 + 10.))
                .unwrap();
        } else {
            p.pointer_down(cx, cy, t0).unwrap();
            p.pointer_up(cx, cy, t0 + 10.).unwrap();
        }
        assert_eq!(
            p.host.runner().slot("armed"),
            Some(&Value::Bool(false)),
            "held for double tap"
        );
        assert!(p.advance(t0 + 400.).is_none());
        assert_eq!(
            p.host.runner().slot("armed"),
            Some(&Value::Bool(true)),
            "released after window"
        );
        let before = hero(&p);
        assert!(p.advance(t0 + 1_000.).is_none());
        assert_eq!(p.host.runner().slot("grows"), Some(&Value::Number(1.)));
        assert_eq!(
            hero(&p),
            before + if person { 8. } else { 0. },
            "person={person}"
        );
    }

    // `person_window`: keyboard-only inset change renews nothing; resize/hinge change renews once
    let mut p = boot();
    let base = crate::presenter::Window {
        size: (400., 800.),
        bars: [0.; 4],
        cutout: [0.; 4],
        keyboard: [0.; 4],
        gestures: [0.; 4],
    };
    assert!(p.set_window(base).is_none());
    assert!(p.resize(400., 700.).is_none());
    let spent = hero(&p);
    let t = p.host.now();
    // Keyboard-only change must NOT renew the spent budget
    assert!(p
        .person_window(
            t,
            None,
            (0, 0, [0., 0.]),
            crate::presenter::Window {
                keyboard: [0., 0., 280., 0.],
                ..base
            },
        )
        .is_none());
    assert_eq!(
        hero(&p),
        spent,
        "keyboard-only window change must not renew"
    );
    // Size change renews the budget once
    assert!(p
        .person_window(
            t + 10.,
            None,
            (0, 0, [0., 0.]),
            crate::presenter::Window {
                size: (400., 650.),
                ..base
            },
        )
        .is_none());
    assert_eq!(hero(&p), spent + 8., "window resize renews budget");
}

#[test]
fn authored_viewport_translate_and_press_follow_resize() {
    let src = r#"component App
  action go
    let x = 1
  view
    column width="100%" height="100%"
      view press=go testId="card" width=40 height=40 translate="1rem 50vh"
        :active
          translate = "5vw 10dvh"
"#;
    let (mut p, err) = Presenter::boot_with(
        &crate::test_plan(src),
        (),
        (400., 200.),
        1.,
        std::path::PathBuf::new(),
        crate::presenter::PainterChoice::Cpu,
    )
    .unwrap();
    assert!(err.is_none(), "{err:?}");
    let card = view(&p, "card");
    assert_eq!(p.host.presented(card).translate, (16., 100.));
    assert_eq!(
        p.host
            .runner()
            .kernel()
            .node(card)
            .unwrap()
            .style
            .press_translate,
        exact_kernel::Vec2 { x: 20., y: 20. }
    );
    assert_eq!(p.resize(800., 600.), None);
    assert_eq!(p.host.presented(card).translate, (16., 300.));
    assert_eq!(
        p.host
            .runner()
            .kernel()
            .node(card)
            .unwrap()
            .style
            .press_translate,
        exact_kernel::Vec2 { x: 40., y: 60. }
    );
}

#[test]
fn scaled_resize_and_person_window_commit_scale_and_viewport_atomically() {
    use crate::presenter::{PainterChoice, Presenter, Window};
    let src = r#"shape Viewport
  width: number
  height: number
  devicePixelRatio: option<number>
component App
  resource v = exactViewport() as shape Viewport
  derive dpr = match v.devicePixelRatio { case some(d) => d, case none => 0 }
  derive guard = 1 / (v.height - 500)
  view
    column width="100%" height="100%"
      box testId="mover" width=20 height=20 translate=(v.height >= 400 ? "50vw 0" : "0 0") transition="translate 1s linear"
      text `${v.width}:${v.height}:${dpr}:${guard}`
"#;
    let boot = || {
        let (mut p, err) = Presenter::boot_with(
            &crate::test_plan(src),
            (),
            (400., 200.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(err.is_none(), "{err:?}");
        p.host.pin_lowering(false);
        p
    };

    // 1. Desktop `resize_scaled` commits scale + viewport in ONE commit (no intermediate dpr=2 @ height=200),
    //    and a refused viewport leaves `brush.scale` and `display_scale()` at 1.0.
    let mut p = boot();
    let mover = view(&p, "mover");
    let epoch0 = p.host.kernel().epoch();
    assert!(p.resize_scaled(400., 500., 2.).is_some());
    assert_eq!(
        p.brush.scale, 1.,
        "refused resize_scaled must not leak scale"
    );
    assert_eq!(p.host.runner().display_scale(), 1.);
    assert_eq!(p.viewport(), (400., 200.));
    assert_eq!(p.host.kernel().epoch(), epoch0);

    // Start a 50vw transition at 400×400 @1x -> mid-transition resize to 400×600 @2x keeps target 200px without snapping.
    assert_eq!(p.resize(400., 400.), None);
    let _ = p.clock(500.);
    assert!((p.host.presented(mover).translate.0 - 100.).abs() < 1e-2);
    let before = p.host.runner().journal().count();
    assert_eq!(p.resize_scaled(400., 600., 2.), None);
    assert_eq!(
        p.host.runner().journal().count() - before,
        1,
        "resize_scaled must publish scale and viewport in one atomic commit"
    );
    assert_eq!(p.brush.scale, 2.);
    assert!((p.host.presented(mover).translate.0 - 100.).abs() < 1e-2);
    let _ = p.clock(750.);
    assert!((p.host.presented(mover).translate.0 - 150.).abs() < 1e-2);

    // 2. Android `person_window` commits scale + window atomically and leaves scale untouched on refusal.
    let mut a = boot();
    let base = Window {
        size: (400., 200.),
        ..Window::default()
    };
    assert_eq!(a.set_window(base), None);
    assert!(a
        .person_window(
            100.,
            Some(2.),
            (0, 0, [0., 0.]),
            Window {
                size: (400., 500.),
                ..base
            }
        )
        .is_some());
    assert_eq!(
        a.brush.scale, 1.,
        "refused person_window must not leak scale"
    );
    assert_eq!(a.host.runner().display_scale(), 1.);
    assert_eq!(a.viewport(), (400., 200.));
    let before = a.host.runner().journal().count();
    assert_eq!(
        a.person_window(
            600.,
            Some(2.),
            (0, 0, [0., 0.]),
            Window {
                size: (400., 600.),
                ..base
            }
        ),
        None
    );
    assert_eq!(
        a.host.runner().journal().count() - before,
        1,
        "person_window must publish scale and viewport in one atomic commit"
    );
    assert_eq!(a.brush.scale, 2.);
    assert_eq!(a.viewport(), (400., 600.));
    assert_eq!(a.host.now(), 600.);
}

#[test]
fn refused_window_retries_with_fresh_timestamp_and_starts_transition_then() {
    use crate::presenter::{PainterChoice, Presenter, Window};
    use std::cell::Cell;
    use std::rc::Rc;
    let src = r#"shape Viewport
  width: number
  height: number
  devicePixelRatio: option<number>
component App
  resource v = exactViewport() as shape Viewport
  state block = true
  action unblock
    block = false
  derive dpr = match v.devicePixelRatio { case some(d) => d, case none => 0 }
  derive guard = block ? 1 / (v.height - 500) : 1
  view
    column width="100%" height="100%"
      button "Unblock" testId="unblock" press=unblock
      box testId="peer" width=20 height=20 opacity=(v.height >= 450 ? 0 : 1) transition="opacity 1s linear"
      text `${v.height}:${dpr}:${guard}`
"#;
    let (mut p, err) = Presenter::boot_with(
        &crate::test_plan(src),
        (),
        (400., 200.),
        1.,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(err.is_none(), "{err:?}");
    p.host.pin_lowering(false);
    let wall = Rc::new(Cell::new(100.0_f64));
    let w = wall.clone();
    p.set_live_clock(Some(Rc::new(move || w.get())));
    let peer = view(&p, "peer");
    let refused = Window {
        size: (400., 500.),
        ..Window::default()
    };
    assert!(p
        .person_window(100., Some(2.), (0, 0, [0., 0.]), refused)
        .is_some());
    assert_eq!(
        p.host.now(),
        0.,
        "pre-commit refusal must not advance host clock"
    );
    assert_eq!(p.brush.scale, 1.);

    // Unblock while still at t=200, then retry the refused window at fresh live timestamp t=600.
    wall.set(200.);
    p.tap(view(&p, "unblock")).unwrap();
    wall.set(600.);
    assert_eq!(p.fit_window(), None);
    assert_eq!(p.viewport(), (400., 500.));
    assert_eq!(p.brush.scale, 2.);
    assert_eq!(p.host.now(), 600.);
    assert!((p.host.presented(peer).opacity - 1.).abs() < 1e-3);
    p.tick(1100.);
    assert!(
        (p.host.presented(peer).opacity - 0.5).abs() < 1e-2,
        "retried window transition must start at 600 ms, got opacity {}",
        p.host.presented(peer).opacity
    );
}

#[test]
fn person_window_display_separates_post_commit_layout_error_from_refusal() {
    use crate::content_region::{test_service, ContentRegionRegistration};
    use crate::presenter::PainterChoice;
    use exact_runner::viewport::DisplayMode;
    use std::path::PathBuf;
    let _service = test_service();
    let src = r#"shape Viewport
  width: number
  height: number
component App
  resource v = exactViewport() as shape Viewport
  derive guard = 1 / (v.height - 550)
  view
    column width="100%" height="100%"
      text `${guard}`
      if v.height < 600
        view id="owner" width=400 height=200 overflow-x="hidden" overflow-y="hidden"
          scroll id="content" width=400 height=200
            view height=300
              text "Body" font-size=20
          text "Pending" id="pending" position="absolute"
"#;
    let (mut p, err) = Presenter::boot_region_with_fixture_fonts(
        &crate::test_plan(src),
        (),
        (400., 500.),
        1.,
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
        ContentRegionRegistration {
            activate: None,
            owner: "owner",
            content: "content",
            pending: "pending",
        },
    )
    .unwrap();
    assert!(err.is_none(), "{err:?}");
    p.host.pin_lowering(false);
    p.host.mark_inputs();
    // Pre-commit refusal leaves viewport, scale, and clock untouched.
    assert!(p
        .person_window_display(500., (400., 550.), 2., DisplayMode::Fullscreen, true, None)
        .is_some());
    assert_eq!(p.viewport(), (400., 500.));
    assert_eq!(p.brush.scale, 1.);
    assert_eq!(p.host.now(), 0.);
    // Post-commit layout error still installs viewport, scale, and report timestamp.
    assert!(p
        .person_window_display(600., (400., 600.), 2., DisplayMode::Fullscreen, true, None)
        .is_some());
    assert_eq!(p.viewport(), (400., 600.));
    assert_eq!(p.brush.scale, 2.);
    assert_eq!(p.host.now(), 600.);
}
