//! The held input queue has one owner: the loop that services an input runs
//! the work due by its arrival, a wake's expiry included, and then the input,
//! once; an input at NaN, which no cutoff passes, is refused, not held.
use crate::{
    Answer, BackgroundState, DataError, DataSource, DueMode, Event, InputCommit, Request, Runner,
    Store, Value, WakeHow,
};
use exact_kernel::{Kernel, NodeType};
use exact_plan::{asm::Asm, builder::PlanBuilder, EventKind, Opcode, TypeKind};
use std::sync::{Arc, Mutex};

/// Storage that never drains, so a wake whose invocations have ended stays
/// current until its deadline
struct Undrained;

impl DataSource for Undrained {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn background_state(&self) -> Option<BackgroundState> {
        Some(BackgroundState {
            queued: 1,
            ..Default::default()
        })
    }

    fn answer(&mut self, _: &mut Store, source: &str, _: &[Value]) -> Result<Answer, DataError> {
        assert_eq!(source, "yield");
        Ok(Answer::Later(Request::native(vec![]).due(0)))
    }
}

/// A root view whose press runs an empty action, and a wake event with a
/// 100 ms budget whose action is empty too
fn boot(with_answer_timer: bool) -> Runner<Undrained> {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let mut nothing = Asm::new();
    nothing.simple(Opcode::Unit).simple(Opcode::Return);
    let nothing = b.code(nothing);
    let pressed = b.action("pressed", &[], &[], nothing);
    let woke = b.action("woke", &[], &[], nothing);
    b.module_event(
        ("geofencing", "@fixture/geofencing"),
        "geofenceenter",
        woke,
        "wake",
        16,
        100,
    );
    if with_answer_timer {
        let string = b.primitive(TypeKind::String);
        b.resource("greeting", "yield", &[], string, None);
    }
    b.node(
        NodeType::View as u8,
        None,
        None,
        0,
        &[],
        &[(EventKind::Press, pressed, &[])],
        None,
    );
    Runner::boot(
        b.finish().unwrap(),
        Undrained,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

type Told = Arc<Mutex<Vec<InputCommit>>>;

fn press(r: &mut Runner<Undrained>, at: f64, told: &Told) -> crate::Advanced {
    let root = r.roots()[0];
    let told = told.clone();
    r.dispatch_at_with_receipt(root, Event::Press, at, move |committed| {
        told.lock().unwrap().push(committed)
    })
}

#[test]
fn a_press_past_a_wakes_deadline_runs_once_after_the_expiry() {
    let mut r = boot(false);
    r.raise_wake(
        "geofencing",
        "geofenceenter",
        "[]",
        WakeHow {
            id: 1,
            cold: false,
            hidden: false,
        },
    )
    .unwrap();
    let (_, err) = r.step_invocations();
    assert!(err.is_none(), "{err:?}");
    let deadline = r.wake_deadline().expect("the wake runs until its deadline");
    let told = Told::default();
    let at = deadline + 1.;
    let a = press(&mut r, at, &told);
    assert!(a.error.is_none(), "{:?}", a.error);
    let committed = InputCommit::Committed { opened: None };
    assert_eq!(*told.lock().unwrap(), [committed], "told once");
    assert_eq!(r.wake_deadline(), None, "the wake expired");
    let press_commit = a.receipts.last().expect("the press's commit");
    assert_eq!(press_commit.at_ms, at);
}

#[test]
fn clock_data_keeps_an_answer_timer_parked_during_a_hidden_wake() {
    let mut r = boot(true);
    assert!(r.take_requests().is_empty());
    assert!(r.answer_timer_due_now());
    r.raise_wake(
        "geofencing",
        "geofenceenter",
        "[]",
        WakeHow {
            id: 1,
            cold: false,
            hidden: true,
        },
    )
    .unwrap();
    let (_, err) = r.step_invocations();
    assert!(err.is_none(), "{err:?}");
    assert!(r.wake_state().is_some());
    assert!(!r.answer_timer_due_now());
    let advance = r.land_due(DueMode::Data);
    assert!(advance.error.is_none());
    assert!(!advance.stopped_on_request);
    assert!(r.take_requests().is_empty());
    assert_eq!(r.data_timer_due_ms(), Some(0.0));
}

#[test]
fn a_press_at_nan_is_refused_not_held() {
    let mut r = boot(false);
    let told = Told::default();
    let a = press(&mut r, f64::NAN, &told);
    assert!(
        matches!(a.error, Some(crate::RunnerError::NonFiniteClock)),
        "{:?}",
        a.error
    );
    assert!(a.receipts.is_empty());
    assert_eq!(
        std::mem::take(&mut *told.lock().unwrap()),
        [InputCommit::Refused]
    );
    // Nothing waits behind it
    let at = r.now_ms() + 1.;
    let a = press(&mut r, at, &told);
    assert!(a.error.is_none(), "{:?}", a.error);
    assert_eq!(
        *told.lock().unwrap(),
        [InputCommit::Committed { opened: None }]
    );
    assert_eq!(a.receipts.len(), 1);
}

#[test]
fn dispatch_at_yields_when_due_timer_removes_watched_role_member() {
    // Round 5 A4: a due timer that removes the watched focused role member must yield
    // `needs_apply` before independent later timers or the waiting input run.
    let source = r#"component App
  state tabs = ["a", "b", "c", "d"]
  state disableC = false
  state pressed = false
  task dropB mount
    after(10, doDrop)
  task disable mount
    after(20, doDisable)
  action doDrop
    tabs = tabs.filter(t => t != "b")
  action doDisable
    disableC = true
  action onPress
    pressed = true
  view
    column
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t disabled=(disableC && t == "c")
      button "Go" testId="go" press=onPress
"#;
    let plan = contract::compile(source).unwrap();
    let mut r = Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    let view = |r: &Runner<()>, name: &str| {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let b = view(&r, "b");
    let go = view(&r, "go");
    r.kernel_mut().watch_focus(Some(b), false, None);
    let first = r.dispatch_at(go, Event::Press, 20.);
    assert!(first.error.is_none(), "{:?}", first.error);
    assert!(first.needs_apply, "must yield on watched-focus removal");
    assert_eq!(first.now_ms, 10.);
    assert!(r.kernel().has_removed_focus());
    assert_eq!(r.slot("disableC"), Some(&Value::Bool(false)));
    assert_eq!(r.slot("pressed"), Some(&Value::Bool(false)));
    assert!(r.kernel_mut().take_removed_focus().is_some());
    let rest = r.advance_timed(20.);
    assert!(rest.error.is_none(), "{:?}", rest.error);
    assert!(!rest.needs_apply);
    assert_eq!(r.slot("disableC"), Some(&Value::Bool(true)));
    assert_eq!(r.slot("pressed"), Some(&Value::Bool(true)));
}

#[test]
fn held_input_removal_yields_before_later_held_input_and_later_timer() {
    // Round 6 B5: a held Press removing the watched focused role member must yield `needs_apply`
    // before a second held input or a later timer runs.
    let source = r#"component App
  state tabs = ["a", "b", "c", "d"]
  state seed = 0
  state seen = 0
  state disableC = false
  state second = false
  task bump mount
    after(5, doBump)
  task onSeed key=seed
    change(doSeed)
  task disable mount
    after(20, doDisable)
  action doBump
    seed = 1
  action doSeed
    seen = seed
  action doDrop
    tabs = tabs.filter(t => t != "b")
  action doDisable
    disableC = true
  action doSecond
    second = true
  view
    column
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t disabled=(disableC && t == "c")
      button "Drop" testId="drop" press=doDrop
      button "Second" testId="second" press=doSecond
"#;
    let plan = contract::compile(source).unwrap();
    let mut r = Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    let view = |r: &Runner<()>, name: &str| {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let (b, drop, second_btn) = (view(&r, "b"), view(&r, "drop"), view(&r, "second"));
    r.kernel_mut().watch_focus(Some(b), false, None);
    // Drain the initial mount firing of `onSeed` at 0 ms so `doBump` at 5 ms triggers `change`.
    let boot_change = r.advance_timed(0.);
    assert!(boot_change.error.is_none());
    // 10 ms Press is held behind the 5 ms bump/change yield; 15 ms Press queues behind it.
    let a1 = r.dispatch_at(drop, Event::Press, 10.);
    assert!(a1.needs_apply && a1.error.is_none());
    let a2 = r.dispatch_at(second_btn, Event::Press, 15.);
    assert!(a2.needs_apply && a2.error.is_none());
    assert_eq!(r.slot("seen"), Some(&Value::Number(1.)));
    assert_eq!(r.slot("disableC"), Some(&Value::Bool(false)));
    assert_eq!(r.slot("second"), Some(&Value::Bool(false)));
    // Advancing to 20 ms runs the 10 ms held Press (removing B) and must yield before the 15 ms
    // held Press and before the 20 ms doDisable timer.
    let a3 = r.advance_timed(20.);
    assert!(a3.error.is_none(), "{:?}", a3.error);
    assert!(
        a3.needs_apply,
        "held Press removal must yield before next held input"
    );
    assert!(r.kernel().has_removed_focus());
    assert_eq!(r.slot("second"), Some(&Value::Bool(false)));
    assert_eq!(r.slot("disableC"), Some(&Value::Bool(false)));
    assert!(r.kernel_mut().take_removed_focus().is_some());
    let a4 = r.advance_timed(20.);
    assert!(a4.error.is_none(), "{:?}", a4.error);
    assert!(!a4.needs_apply);
    assert_eq!(r.slot("second"), Some(&Value::Bool(true)));
    assert_eq!(r.slot("disableC"), Some(&Value::Bool(true)));
}

#[test]
fn two_announced_sources_yield_after_first_removes_watched_focus() {
    struct BoolSources;
    impl DataSource for BoolSources {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, crate::DataError> {
            Ok(Value::Bool(false))
        }
    }
    let source = r#"component App
  resource dropB = s1() as shape bool
  resource disableC = s2() as shape bool
  view
    column
      row role="tablist" aria-label="Views"
        button "a" id="a" role="tab" testId="a"
        if not dropB
          button "b" id="b" role="tab" testId="b"
        button "c" id="c" role="tab" testId="c" disabled=disableC
        button "d" id="d" role="tab" testId="d"
"#;
    let plan = contract::compile(source).unwrap();
    let mut r = Runner::boot(
        plan,
        BoolSources,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let b = {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id("b")[0]).unwrap().id
    };
    r.kernel_mut().watch_focus(Some(b), false, None);
    r.faults()
        .answer_source("s1", serde_json::json!(true))
        .unwrap();
    r.faults()
        .answer_source("s2", serde_json::json!(true))
        .unwrap();
    r.announce_source("s1");
    r.announce_source("s2");
    let first = r.land_then();
    assert!(first.error.is_none(), "{:?}", first.error);
    assert!(first.needs_apply, "must yield after first source removes B");
    assert!(r.kernel().has_removed_focus());
    assert!(r.has_announced(), "second source must remain queued");
    let c = {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id("c")[0]).unwrap().id
    };
    assert_ne!(
        r.kernel()
            .node(c)
            .unwrap()
            .props
            .bool(exact_kernel::PropId::Disabled),
        Some(true),
        "second source must not disable C before recovery"
    );
    assert!(r.kernel_mut().take_removed_focus().is_some());
    let rest = r.land_then();
    assert!(rest.error.is_none(), "{:?}", rest.error);
    assert!(!rest.needs_apply);
    assert_eq!(
        r.kernel()
            .node(c)
            .unwrap()
            .props
            .bool(exact_kernel::PropId::Disabled),
        Some(true)
    );
}

#[test]
fn a_live_clock_hidden_wake_parks_a_zero_delay_answer_timer_until_it_ends() {
    use std::sync::atomic::{AtomicU64, Ordering};
    struct ArmOnWake(Arc<AtomicU64>);
    impl DataSource for ArmOnWake {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn background_state(&self) -> Option<BackgroundState> {
            Some(BackgroundState {
                queued: self.0.load(Ordering::Relaxed),
                ..Default::default()
            })
        }
        fn answer(
            &mut self,
            _: &mut Store,
            source: &str,
            args: &[Value],
        ) -> Result<Answer, DataError> {
            assert_eq!(source, "yield");
            if matches!(args.first(), Some(Value::Bool(true))) {
                Ok(Answer::Later(Request::native(vec![]).due(10)))
            } else {
                Ok(Answer::Now(Value::str("init")))
            }
        }
    }

    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let bool_ty = b.primitive(TypeKind::Bool);
    let mut init_false = Asm::new();
    init_false.bool(false).simple(Opcode::Return);
    let init_false = b.code(init_false);
    let armed = b.slot("armed", bool_ty, init_false);
    let mut set_armed = Asm::new();
    set_armed
        .bool(true)
        .store_slot(armed)
        .simple(Opcode::Unit)
        .simple(Opcode::Return);
    let set_armed = b.code(set_armed);
    let mut nothing = Asm::new();
    nothing.simple(Opcode::Unit).simple(Opcode::Return);
    let nothing = b.code(nothing);
    let woke = b.action("woke", &[], &[], nothing);
    let arm = b.action("arm", &[], &[armed], set_armed);
    let _ = arm;
    b.module_event(
        ("geofencing", "@fixture/geofencing"),
        "geofenceenter",
        woke,
        "wake",
        16,
        100,
    );
    let mut read_armed = Asm::new();
    read_armed.load_slot(armed).simple(Opcode::Return);
    let read_armed = b.code(read_armed);
    let string = b.primitive(TypeKind::String);
    b.resource("greeting", "yield", &[read_armed], string, None);
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);

    let queued = Arc::new(AtomicU64::new(1));
    let mut r = Runner::boot(
        b.finish().unwrap(),
        ArmOnWake(queued.clone()),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.set_live_clock(Some(Box::new(|| 10.25)));
    r.advance(10.25).unwrap();
    assert!(r.take_requests().is_empty());

    r.raise_wake(
        "geofencing",
        "geofenceenter",
        "[]",
        WakeHow {
            id: 1,
            cold: false,
            hidden: true,
        },
    )
    .unwrap();
    let (_, err) = r.step_invocations();
    assert!(err.is_none(), "{err:?}");
    assert!(r.wake_deadline().is_some());
    // An app answer arms a zero-delay timer (`due_ms = 10` at `10.25 ms`) while the wake hides timers.
    r.act_named("arm", vec![]).unwrap();
    assert!(
        r.take_requests().is_empty(),
        "a zero-delay timer armed at fractional ms during a hidden wake must stay parked"
    );
    assert_eq!(r.data_timer_due_ms(), Some(10.0));
    assert_eq!(r.data_timer_waits().len(), 1);
    assert!(!r.answer_timer_due_now());
    r.advance(10.25).unwrap();
    assert!(r.take_requests().is_empty());

    queued.store(0, Ordering::Relaxed);
    let (_, err) = r.step_invocations();
    assert!(err.is_none(), "{err:?}");
    assert_eq!(r.wake_deadline(), None, "the hidden wake completed");
    assert!(r.answer_timer_due_now());
    r.advance(10.25).unwrap();
    assert_eq!(
        r.take_requests().len(),
        1,
        "the parked answer timer must release once the hidden wake ends"
    );
}

/// An arriving dialog `cancel` tells the host whether its own dispatch called
/// `preventDefault()`, which keeps the dialog open (LLP 1021 §4). Due work's
/// `preventDefault()` is not the cancel's, and a `cancel` held behind a due
/// `change()` task answers nothing, neither then nor when it later runs.
#[test]
fn an_arriving_cancel_tells_whether_its_own_dispatch_prevented() {
    const SOURCE: &str = r#"component App
  state refuse = true
  state timed = 0
  state armed = 0
  state log = ""
  action asked
    log = `${log}cancel;`
    if refuse
      preventDefault()
  action allow
    refuse = false
  action time
    timed = timed + 1
  action sneak
    log = `${log}sneak;`
    preventDefault()
  action arm
    armed = armed + 1
  action changed
    log = `${log}changed;`
  task late when timed > 0 key=timed
    after(5, sneak)
  task watch when armed > 0 key=armed
    change(changed)
  view
    dialog testId="d" cancel=asked
      text "Draft"
"#;
    let plan = contract::compile(SOURCE).unwrap();
    let mut r = Runner::boot(
        plan,
        Undrained,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let dialog = {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id("d")[0]).unwrap().id
    };
    assert!(r.dispatch_at(dialog, Event::Cancel, 10.).error.is_none());
    assert_eq!(r.take_arrival_prevented(), Some(true));
    assert_eq!(r.take_arrival_prevented(), None, "told once");
    r.act("allow", vec![]).unwrap();
    r.dispatch_at(dialog, Event::Cancel, 20.);
    assert_eq!(r.take_arrival_prevented(), Some(false));
    r.act("time", vec![]).unwrap();
    r.dispatch_at(dialog, Event::Cancel, 30.);
    assert_eq!(r.take_arrival_prevented(), Some(false), "the timer's own");
    r.act("arm", vec![]).unwrap();
    assert!(r.dispatch_at(dialog, Event::Cancel, 40.).needs_apply);
    assert_eq!(r.take_arrival_prevented(), None, "held");
    assert!(!r.advance_timed(40.).needs_apply);
    assert_eq!(r.take_arrival_prevented(), None, "run late");
    let log = r.slot("log").and_then(|v| v.as_str().map(str::to_owned));
    assert_eq!(
        log.as_deref(),
        Some("cancel;cancel;sneak;cancel;changed;cancel;")
    );
}

#[test]
fn unapplied_receipts_yield_before_change_action_in_run_held_land_then_and_frame() {
    // 1. `run_held`: a held input's receipt must yield before a change action due in the next held input's prelude.
    {
        const APP: &str = r#"component App
  state armed = 0
  state log = ""
  action arm
    armed = armed + 1
  action first
    log = `${log}first;`
    armed = armed + 1
  action second
    log = `${log}second;`
  action changed
    log = `${log}changed;`
  task watch when armed > 0 key=armed
    change(changed)
  view
    column
      button "First" testId="b1" press=first
      button "Second" testId="b2" press=second
"#;
        let mut r = Runner::boot(
            contract::compile(APP).unwrap(),
            Undrained,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let view_of = |r: &Runner<Undrained>, id: &str| {
            let k = r.kernel();
            k.node_by_key(k.find_by_test_id(id)[0]).unwrap().id
        };
        let b1 = view_of(&r, "b1");
        let b2 = view_of(&r, "b2");
        r.act("arm", vec![]).unwrap();
        // `b1` runs the initial `changed` and yields, holding `b1`.
        let held1 = r.dispatch_at(b1, Event::Press, 10.);
        assert!(held1.needs_apply);
        assert_eq!(r.slot("log").and_then(Value::as_str), Some("changed;"));
        // `b2` arrives: `run_held` runs `b1` (`first`, which arms `changed` again), then must yield
        // with `b1`'s receipt before `b2`'s prelude runs the new `changed`.
        let held2 = r.dispatch_at(b2, Event::Press, 10.);
        assert!(
            held2.needs_apply,
            "run_held must yield with b1's receipt before b2's prelude runs change action"
        );
        assert!(held2.error.is_none(), "{:?}", held2.error);
        assert_eq!(
            r.slot("log").and_then(Value::as_str),
            Some("changed;first;")
        );
        let next1 = r.advance_timed(10.);
        assert!(next1.needs_apply);
        assert_eq!(
            r.slot("log").and_then(Value::as_str),
            Some("changed;first;changed;")
        );
        let next2 = r.advance_timed(10.);
        assert!(!next2.needs_apply);
        assert!(next2.error.is_none(), "{:?}", next2.error);
        assert_eq!(
            r.slot("log").and_then(Value::as_str),
            Some("changed;first;changed;second;")
        );
    }

    // 2. `land_then`: an announced source's receipt must yield before a change action it made due.
    {
        struct Bump(f64);
        impl DataSource for Bump {
            fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
                Ok(Value::Number(self.0))
            }
        }
        const APP: &str = r#"component App
  state log = ""
  resource n = src() as shape number
  action changed
    log = `${log}changed;`
  task watch when n > 0 key=n
    change(changed)
  view
    text `${n}`
"#;
        let mut r = Runner::boot(
            contract::compile(APP).unwrap(),
            Bump(0.0),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        r.data().0 = 1.0;
        r.announce_source("src");
        let landed = r.land_then();
        assert!(
            landed.needs_apply,
            "land_then must yield with announced source receipts before running change action"
        );
        assert_eq!(landed.receipts.len(), 1);
        assert_eq!(r.slot("log").and_then(Value::as_str), Some(""));
        let next = r.land_then();
        assert!(next.needs_apply, "change action itself yields its receipt");
        assert_eq!(r.slot("log").and_then(Value::as_str), Some("changed;"));
        let done = r.land_then();
        assert!(!done.needs_apply);
        assert!(done.receipts.is_empty());
    }

    // 3. `Runner::frame`: after a refused `next` whose receipt made a change action due, yield without firing frame tasks.
    {
        struct Queued {
            calls: usize,
        }
        impl DataSource for Queued {
            fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
                unreachable!()
            }
            fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
                self.calls += 1;
                if self.calls == 1 {
                    Ok(Answer::Later(Request::post_json(
                        "https://example.test/q",
                        "1",
                    )))
                } else {
                    Ok(Answer::Now(Value::str("wrong-shape")))
                }
            }
            fn parse(
                &mut self,
                _: &mut Store,
                _: &str,
                _: &[Value],
                _: crate::Outcome,
            ) -> Result<Answer, DataError> {
                Ok(Answer::Now(Value::Number(1.0)))
            }
        }
        const APP: &str = r#"component App
  state kicked = false
  state log = ""
  mutation q as shape number queue
  action kick
    kicked = true
    send q = push()
    send q = push()
  action on_change
    log = `${log}changed;`
  action on_frame
    log = `${log}frame;`
  task watch when kicked && !pending(q) key=pending(q)
    change(on_change)
  task frames mount
    every(frame, on_frame)
  view
    text "ok"
"#;
        let mut r = Runner::boot(
            contract::compile(APP).unwrap(),
            Queued { calls: 0 },
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        r.present_frames(true);
        r.act("kick", vec![]).unwrap();
        let req = r.take_requests().pop().unwrap();
        r.advance(10.0).unwrap();
        r.fulfill(
            req.ticket,
            crate::Outcome::Response(crate::Response {
                status: 200,
                headers: vec![],
                body: vec![],
            }),
        )
        .unwrap()
        .unwrap();
        let framed = r.frame(20.0);
        assert!(framed.error.is_some());
        assert!(
            framed.needs_apply,
            "frame must yield for due change action after refused next's receipt"
        );
        assert_eq!(
            r.slot("log").and_then(Value::as_str),
            Some(""),
            "frame tasks must not fire before the due change action runs"
        );
        let after = r.frame(20.0);
        assert!(
            after.needs_apply,
            "change action yields before frame task runs"
        );
        assert!(after.error.is_none(), "{:?}", after.error);
        assert_eq!(r.slot("log").and_then(Value::as_str), Some("changed;"));
        let final_frame = r.frame(20.0);
        assert!(!final_frame.needs_apply);
        assert!(final_frame.error.is_none(), "{:?}", final_frame.error);
        assert_eq!(
            r.slot("log").and_then(Value::as_str),
            Some("changed;frame;")
        );
    }
}
