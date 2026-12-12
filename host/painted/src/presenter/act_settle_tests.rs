//! What an act's settling finishes: an advance that commits nothing is left to the act's end,
//! unless the act's input could observe what it left.
use super::*;
use crate::presenter::{PainterChoice, PathBuf};
use exact_runner::Event;
use std::{cell::Cell, rc::Rc};

#[test]
fn a_reader_scroll_that_crosses_no_threshold_finishes_two_commits() {
    // Each of the reader's samples runs `slid`, which writes `far` only past 300 points. A sample
    // short of that finishes the scroll's own commit and the act's end. The sample that passes it
    // draws what `far` changes
    let rows = (0..70)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let mut p = boot_source(&format!(
        "component App
  state far = false
  action slid(x: number, y: number)
    if y > 300
      far = true
  view
    main width=\"100%\" height=\"100%\"
      column testId=\"mark\" width=10 height=(far ? 30 : 10)
      list virtualized=true estimated-item-height=20 height=200 testId=\"items\" scroll=slid
        for n in [{rows}] key=n
          text `${{n}}` height=20
"
    ));
    let items = view(&p, "items");
    let b = p.box_of(items).unwrap();
    let rev = p.reader_under(b.rect.0 + 10., b.rect.1 + 10., 1.)[5] as u32;
    let sample = |p: &mut Presenter<()>, by: f32| {
        let (at, before) = (p.host.now() + 16., p.finished_commits);
        let went = p.person(at, |p| p.reader_scrolled(items, (0., by), rev));
        assert_eq!(went, Some((0., by)));
        p.finished_commits - before
    };
    let mark = |p: &Presenter<()>| {
        let kernel = p.host().kernel();
        let key = kernel.find_by_test_id("mark")[0];
        kernel.node_by_key(key).unwrap().frame.height
    };
    let short = [50., 50., 50.].map(|by| sample(&mut p, by));
    assert_eq!((short, mark(&p)), ([2; 3], 10.));
    sample(&mut p, 200.);
    assert_eq!(p.host.runner().slot("far"), Some(&Value::Bool(true)));
    assert_eq!(mark(&p), 30.);
}

/// `p`'s window on a display clock at 0 ms that the test moves, with the person's acts marked.
fn on_a_clock<D: DataSource>(p: &mut Presenter<D>) -> Rc<Cell<f64>> {
    let wall = Rc::new(Cell::new(0.));
    let read = Rc::clone(&wall);
    p.set_live_clock(Some(Rc::new(move || read.get())));
    p.host.mark_inputs();
    wall
}

fn boot_with<D: DataSource>(source: &str, data: D) -> Presenter<D> {
    let (p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        data,
        (400., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

#[test]
fn a_control_an_overdue_hold_hides_loses_the_focus_before_the_act() {
    // The fade to hidden waits for a present that never comes, so it starts when it is overdue.
    // `tick` may release it before the act's own advance does
    for ticked in [false, true] {
        let mut p = boot_with(
            "component App
  state hide = false
  action conceal
    hide = true
  view
    column
      button \"Target\" testId=\"target\" transition=\"visibility 100ms\" visibility=(hide ? \"hidden\" : \"visible\")
      button \"Hide\" press=conceal testId=\"hide\"
",
            (),
        );
        let wall = on_a_clock(&mut p);
        p.presents_pictures(true);
        p.frame();
        let carried = p.picture_carried();
        assert_eq!(p.picture_presented(carried, 0.), None);
        let target = view(&p, "target");
        p.tap(view(&p, "hide")).unwrap();
        p.set_focus(Some(target), 0.);
        assert!(p.host.engine().held_since().is_some(), "the fade waits");
        assert_eq!(p.focus(), Some(target), "it shows until the fade starts");
        wall.set(5000.);
        if ticked {
            p.tick(5000.);
        }
        assert_eq!(p.person(5000., |p| p.focus()), None, "ticked: {ticked}");
    }
}

#[test]
fn an_answers_timer_due_by_an_act_goes_out_before_its_input() {
    use exact_runner::{Answer, DataError, Dispatch, Request, Store};

    struct Work;
    impl exact_runner::HostWork for Work {}

    /// One answer, which waits for its own timer at 100 ms.
    #[derive(Default)]
    struct Waits {
        dispatched: bool,
    }
    impl DataSource for Waits {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            Ok(Answer::Later(Request::continuation::<Work>(1).due(100)))
        }
        fn dispatch(&mut self, _: u64, _: &Store) -> Dispatch {
            self.dispatched = true;
            Dispatch::Held
        }
    }

    let mut p = boot_with(
        "component App
  resource item = item() as shape number
  view
    text \"x\"
",
        Waits::default(),
    );
    p.host.mark_inputs();
    assert!(!p.person(50., |p| p.host.runner_mut().data().dispatched));
    assert!(p.person(150., |p| p.host.runner_mut().data().dispatched));
}

#[test]
fn a_list_pass_left_over_runs_before_an_acts_input() {
    let mut p = boot_source(
        "component App
  view
    list virtualized=true estimated-item-height=20 height=200
      for n in [1, 2, 3] key=n
        text `${n}` height=20
",
    );
    p.queue_collections();
    assert!(p.collection.pending());
    let at = p.host.now() + 16.;
    assert!(!p.person(at, |p| p.collection.pending()));
}

#[test]
fn what_an_intersection_handler_moved_out_of_view_is_told_before_an_acts_input() {
    // `grow` moves `a` out of view, and its handler moves `b` out, which waits for the next pass
    let mut p = boot_source(
        "component App
  state first = 0
  state second = 0
  state seen = true
  action grow
    first = 300
  action sawA(e: IntersectionObserverEntry)
    second = e.isIntersecting ? 0 : 300
  action sawB(e: IntersectionObserverEntry)
    seen = e.isIntersecting
  view
    column
      button \"Grow\" press=grow testId=\"grow\"
      scroll width=200 height=100
        box height=first width=10 flex-shrink=0
        box height=20 width=20 flex-shrink=0 intersect=sawA
      scroll width=200 height=100
        box height=second width=10 flex-shrink=0
        box height=20 width=20 flex-shrink=0 intersect=sawB
",
    );
    let grow = view(&p, "grow");
    let now = p.host.now();
    assert!(p.host.dispatch_at(grow, Event::Press, now).is_none());
    assert!(p.after_commit().is_none());
    let seen = |p: &Presenter<()>| p.host.runner().slot("seen") == Some(&Value::Bool(true));
    assert!(seen(&p), "`b` waits");
    assert!(!p.person(now + 16., |p| seen(p)));
}

#[test]
fn a_flight_that_landed_is_heard_before_an_acts_input() {
    let mut p = boot_source("component App\n  view\n    text \"x\"\n");
    p.host.flights.landed = true;
    let at = p.host.now() + 16.;
    assert!(!p.person(at, |p| p.host.flights.landed));
}

#[test]
fn an_autofocus_that_motion_showed_takes_the_focus_before_an_acts_input() {
    let mut p = boot_with(
        "component App
  state shown = false
  action show
    shown = true
  view
    column
      button \"Target\" autofocus testId=\"target\" transition=\"visibility 100ms\" visibility=(shown ? \"visible\" : \"hidden\")
      button \"Show\" press=show testId=\"show\"
",
        (),
    );
    let wall = on_a_clock(&mut p);
    p.presents_pictures(true);
    p.frame();
    let carried = p.picture_carried();
    assert_eq!(p.picture_presented(carried, 0.), None);
    let (target, show) = (view(&p, "target"), view(&p, "show"));
    assert!(p.host.dispatch_at(show, Event::Press, 0.).is_none());
    assert_eq!(p.after_commit(), None);
    wall.set(5000.);
    p.tick(5000.);
    assert_eq!(p.focus(), None, "no commit has offered it");
    assert_eq!(p.person(5000., |p| p.focus()), Some(target));
}

#[test]
fn sounds_queued_with_no_commit_to_finish_go_out_before_an_acts_input() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../web-js/conformance/sounds/app.contract");
    let plan = contract::compile_path_source(
        &path,
        "sound \"assets/kick.wav\"
component App
  action play
    playSound(\"assets/kick.wav\", at=5000)
  view
    button \"Play\" press=play testId=\"play\"
",
    )
    .unwrap();
    let (mut p, error) = Presenter::boot_with(
        &plan.encode(),
        (),
        (80., 40.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.host.mark_inputs();
    let play = view(&p, "play");
    assert!(p.host.dispatch_at(play, Event::Press, 0.).is_none());
    assert!(p.after_commit().is_none());
    p.person(8., |_| ());
    // It queues the voice's end and commits nothing, as a sequence's own wake does
    p.host.runner_mut().end_sounds();
    let waits = p.person(16., |p| !p.host.runner_mut().take_sounds().is_empty());
    assert!(!waits);
}
