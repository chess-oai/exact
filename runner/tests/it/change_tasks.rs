use exact_kernel::{Kernel, ViewId};
use exact_plan::Value;
use exact_runner::{
    Advanced, CollectionFeedback, CollectionFill, Event, RowMeasurement, Runner, RunnerError,
};

fn boot(source: &str) -> Runner<()> {
    Runner::boot(
        contract::compile(source).unwrap(),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

const SOURCE: &str = r#"component App
  state input = 1
  state enabled = true
  state seen = 0
  state fired = 0
  state at = -1
  action apply
    seen = input
    fired = fired + 1
    at = performanceNow()
  action set(value: number)
    input = value
  action enable(value: bool)
    enabled = value
  task sync when enabled key=input
    change(apply)
  view
    text `${seen}`
"#;

#[test]
fn first_active_commit_and_latest_key_run_once_without_advancing_time() {
    let mut r = boot(SOURCE);
    assert_eq!(r.slot("fired"), Some(&Value::Number(0.0)));
    assert_eq!(r.timer_due_ms(), Some(0.0));
    assert_eq!(r.land_then().receipts.len(), 1);
    assert_eq!(r.slot("seen"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("at"), Some(&Value::Number(0.0)));
    assert_eq!(r.timer_due_ms(), None);
    r.act("set", vec![Value::Number(2.0)]).unwrap();
    r.act("set", vec![Value::Number(3.0)]).unwrap();
    assert_eq!(r.slot("fired"), Some(&Value::Number(1.0)));
    assert_eq!(r.land_then().receipts.len(), 1);
    assert_eq!(r.slot("seen"), Some(&Value::Number(3.0)));
    assert_eq!(r.slot("fired"), Some(&Value::Number(2.0)));
    r.act("set", vec![Value::Number(3.0)]).unwrap();
    assert!(r.land_then().receipts.is_empty());
    assert_eq!(r.now_ms(), 0.0);
}

#[test]
fn closed_gate_discards_pending_work_and_reactivation_runs_the_current_key() {
    let mut r = boot(SOURCE);
    r.act("enable", vec![Value::Bool(false)]).unwrap();
    assert!(r.land_then().receipts.is_empty());
    r.act("set", vec![Value::Number(9.0)]).unwrap();
    assert!(r.advance(10000.0).unwrap().is_empty());
    r.act("enable", vec![Value::Bool(true)]).unwrap();
    assert_eq!(r.slot("seen"), Some(&Value::Number(0.0)));
    r.land_then();
    assert_eq!(r.slot("seen"), Some(&Value::Number(9.0)));
    assert_eq!(r.slot("at"), Some(&Value::Number(10000.0)));
    assert_eq!(r.timer_due_ms(), None);
}

#[test]
fn refused_keys_and_actions_restore_state_without_requeuing_the_firing() {
    let mut r = boot(&SOURCE.replace("key=input", "key=1 / input"));
    r.land_then();
    assert!(r.act("set", vec![Value::Number(0.0)]).is_err());
    assert_eq!(r.slot("input"), Some(&Value::Number(1.0)));
    assert!(r.land_then().receipts.is_empty());
    let mut r = boot(&SOURCE.replace(
        "  view\n",
        "  task valid key=1 / (input - fired)\n    after(100, apply)\n  view\n",
    ));
    assert!(r.land_then().error.is_some());
    assert_eq!(r.slot("fired"), Some(&Value::Number(0.0)));
    assert_eq!(r.tasks()[0].1, None);
    r.act("set", vec![Value::Number(2.0)]).unwrap();
    assert!(r.land_then().error.is_none());
    assert_eq!(r.slot("seen"), Some(&Value::Number(2.0)));
}

#[test]
fn each_change_yields_its_receipt_before_the_next_action() {
    let source = SOURCE.replace("  view\n", "  state copied = -1\n  action copy\n    copied = seen\n  task following key=seen\n    change(copy)\n  task later mount\n    after(5, apply)\n  view\n");
    let mut r = boot(&source);
    let first = r.advance_timed(10.0);
    assert_eq!(first.receipts.len(), 1);
    assert!(first.needs_apply);
    assert_eq!(first.now_ms, 0.0);
    assert_eq!(r.slot("copied"), Some(&Value::Number(-1.0)));
    let second = r.advance_timed(10.0);
    assert_eq!(second.receipts.len(), 1);
    assert!(second.needs_apply);
    assert_eq!(r.slot("copied"), Some(&Value::Number(1.0)));
    let last = r.advance_timed(10.0);
    assert_eq!(last.receipts.len(), 1);
    assert_eq!(last.now_ms, 10.0);
    assert_eq!(r.slot("at"), Some(&Value::Number(5.0)));
}

#[test]
fn ordinary_timer_receipts_precede_the_change_they_queue() {
    let source = SOURCE.replace("enabled = true", "enabled = false").replace(
        "  view\n",
        "  action start\n    enabled = true\n  task later mount\n    after(5, start)\n  view\n",
    );
    let mut r = boot(&source);
    let first = r.advance_timed(20.0);
    assert_eq!(first.receipts.len(), 1);
    assert!(first.needs_apply);
    assert_eq!(first.now_ms, 5.0);
    assert_eq!(r.slot("fired"), Some(&Value::Number(0.0)));
    let second = r.advance_timed(20.0);
    assert_eq!(second.receipts.len(), 1);
    assert!(second.needs_apply);
    assert_eq!(second.now_ms, 5.0);
    assert_eq!(r.slot("at"), Some(&Value::Number(5.0)));
    assert_eq!(r.advance_timed(20.0).now_ms, 20.0);
}

#[test]
fn live_delivery_keeps_changes_out_of_native_timers() {
    let mut r = boot(SOURCE);
    r.set_live_clock(Some(Box::new(|| 100.0)));
    r.use_native_timers(true);
    assert!(r.native_timers().is_empty());
    assert_eq!(r.land_due(exact_runner::DueMode::First).receipts.len(), 1);
    assert_eq!(r.slot("fired"), Some(&Value::Number(1.0)));
    assert_eq!(r.timer_due_ms(), None);
}

#[test]
fn change_tasks_require_keys_and_reject_direct_and_indirect_cycles() {
    for source in [
        SOURCE.replace(" when enabled key=input", " mount"),
        SOURCE.replace("change(apply)", "change(apply, wait=frame)"),
    ] {
        assert!(contract::compile(&source)
            .unwrap_err()
            .to_string()
            .contains("lower-change-task"));
    }
    for source in [
        SOURCE.replace("seen = input", "input = input + 1"),
        SOURCE
            .replace("key=input", "key=derived")
            .replace("  view\n", "  derive derived = input + 1\n  view\n")
            .replace("seen = input", "input = input + 1"),
        SOURCE.replace(
            "  view\n",
            "  action back\n    input = seen + 1\n  task loop key=seen\n    change(back)\n  view\n",
        ),
        SOURCE.replace("key=input", "key=value").replace("seen = input", "input = input + 1").replace("  view\n", "  resource value = read(input) as shape number\n  view\n"),
        SOURCE.replace("key=input", "key=pending(saved)").replace("seen = input", "send saved = save()").replace("  view\n", "  mutation saved as shape number\n  view\n"),
        SOURCE.replace("seen = input", "send saved = save()").replace("  view\n", "  mutation saved as shape number then back\n  action back\n    input = input + 1\n  view\n"),
        SOURCE.replace("key=input", "key=pending(saved)").replace("seen = input", "saved = none").replace("  view\n", "  mutation saved as shape number\n  view\n"),
        SOURCE.replace("seen = input", "mutate()").replace(
            "  view\n",
            "  action mutate\n    input = input + 1\n  view\n",
        ),
    ] {
        assert!(contract::compile(&source)
            .unwrap_err()
            .to_string()
            .contains("analyze-change-cycle"));
    }
}

#[test]
fn clearing_a_mutation_result_does_not_follow_its_then_action() {
    let source = SOURCE.replace("seen = input", "saved = none").replace(
        "  view\n",
        "  mutation saved as shape number then back\n  action back\n    input = input + 1\n  view\n",
    );
    let mut r = boot(&source);
    assert_eq!(r.land_then().receipts.len(), 1);
    assert_eq!(r.slot("input"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("fired"), Some(&Value::Number(1.0)));
    assert_eq!(r.timer_due_ms(), None);
}

const INPUT: &str = r#"component App
  state seed = 1
  state other = 1
  state shown = true
  state changes = ""
  state timerSeen = -1
  state eventSeen = -1
  state eventAt = -1
  action changed
    changes = `${changes}a`
  action otherChanged
    changes = `${changes}b`
  action timed
    timerSeen = performanceNow()
  action tapped
    eventSeen = timerSeen
    eventAt = performanceNow()
  task changeSeed key=seed
    change(changed)
  task changeOther key=other
    change(otherChanged)
  task timer mount
    after(50, timed)
  view
    column
      if shown
        button "Tap" testId="tap" press=tapped
"#;

fn view(r: &Runner<()>, test_id: &str) -> ViewId {
    let key = r.kernel().find_first_by_test_id(test_id).unwrap();
    r.kernel().node_by_key(key).unwrap().id
}

/// The host's part after a batch that needs applying: apply it (here,
/// nothing to apply) and advance again toward the same time.
fn resume(r: &mut Runner<()>, mut a: Advanced, now_ms: f64) -> (usize, Advanced) {
    let mut yields = 0;
    while a.needs_apply {
        yields += 1;
        assert_eq!(r.timer_due_ms().map(|due| due <= now_ms), Some(true));
        a = r.advance_timed(now_ms);
    }
    (yields, a)
}

/// An input behind due change actions waits for each one's receipt, then the
/// timer due before it, and runs at its own time last.
#[test]
fn an_input_waits_for_the_change_actions_and_timers_due_before_it() {
    let mut r = boot(INPUT);
    let tap = view(&r, "tap");
    let first = r.dispatch_at(tap, Event::Press, 100.0);
    assert!(
        first.needs_apply && first.error.is_none(),
        "{:?}",
        first.error
    );
    assert_eq!(r.slot("eventSeen"), Some(&Value::Number(-1.0)), "held");
    let (yields, last) = resume(&mut r, first, 100.0);
    assert!(yields >= 1 && last.error.is_none(), "{:?}", last.error);
    assert_eq!(r.slot("changes"), Some(&Value::str("ab")));
    assert_eq!(r.slot("timerSeen"), Some(&Value::Number(50.0)));
    assert_eq!(
        r.slot("eventSeen"),
        Some(&Value::Number(50.0)),
        "after the timer"
    );
    assert_eq!(
        r.slot("eventAt"),
        Some(&Value::Number(100.0)),
        "at its arrival"
    );
    assert_eq!(last.receipts.last().map(|t| t.at_ms), Some(100.0));
    assert_eq!(r.timer_due_ms(), None);
}

/// A change action that removes the input's target refuses the input when
/// it runs; the change's commit stands.
#[test]
fn an_input_whose_target_a_change_action_removed_is_refused() {
    let mut r = boot(&INPUT.replace(
        "    changes = `${changes}a`\n",
        "    changes = `${changes}a`\n    shown = false\n",
    ));
    let tap = view(&r, "tap");
    let first = r.dispatch_at(tap, Event::Press, 100.0);
    let (_, last) = resume(&mut r, first, 100.0);
    assert!(
        matches!(last.error, Some(RunnerError::UnknownView(v)) if v == tap),
        "{:?}",
        last.error
    );
    assert_eq!(r.slot("shown"), Some(&Value::Bool(false)));
    assert_eq!(r.slot("eventSeen"), Some(&Value::Number(-1.0)));
    assert_eq!(r.timer_due_ms(), None, "nothing is held");
}

/// A timer refused before an input rides along: the work due after it still
/// runs, and the input observes its own arrival.
#[test]
fn an_input_after_a_refused_timer_runs_at_its_arrival() {
    let source = INPUT
        .replace("  task changeSeed key=seed\n    change(changed)\n", "")
        .replace(
            "  task changeOther key=other\n    change(otherChanged)\n",
            "",
        )
        .replace(
            "  action timed\n",
            "  action broken\n    seed = 1 / 0\n  action timed\n",
        )
        .replace(
            "  task timer mount\n",
            "  task early mount\n    after(10, broken)\n  task timer mount\n",
        );
    let mut r = boot(&source);
    let tap = view(&r, "tap");
    let a = r.dispatch_at(tap, Event::Press, 100.0);
    assert!(!a.needs_apply);
    assert!(a.error.is_some(), "the timer's refusal rides along");
    assert_eq!(r.slot("timerSeen"), Some(&Value::Number(50.0)));
    assert_eq!(r.slot("eventSeen"), Some(&Value::Number(50.0)));
    assert_eq!(r.slot("eventAt"), Some(&Value::Number(100.0)));
    assert_eq!(r.now_ms(), 100.0);
}

/// A list whose report reaches its end while a change action is due waits
/// for the action, which may move it, and its next report offers the edge
/// from where the action left it (LLP 1092 D14).
#[test]
fn a_list_edge_waits_for_a_due_change_and_comes_from_the_next_report() {
    let mut r = boot(LIST);
    report(&mut r, 0.);
    r.act("go", vec![Value::Number(5.0)]).unwrap();
    report(&mut r, 960.);
    assert_eq!(r.slot("ends"), Some(&Value::Number(0.0)), "waits");
    let revision = r.collections()[0].revision;
    assert_eq!(r.land_then().receipts.len(), 1);
    assert_eq!(r.slot("revealed"), Some(&Value::Number(1.0)));
    assert!(r.collections()[0].revision > revision, "a report asked for");
    report(&mut r, 960.);
    assert_eq!(r.slot("ends"), Some(&Value::Number(1.0)));
}

/// A change action the list's own `visiblerangechange` makes due holds the
/// edge the same report reached.
#[test]
fn a_list_edge_waits_for_a_change_its_range_handler_made_due() {
    let mut r = boot(
        &LIST
            .replace(
                " reachend=onEnd",
                " reachend=onEnd visiblerangechange=onRange",
            )
            .replace(
                "  view\n",
                "  action onRange(start: number, end: number)\n    target = start\n  view\n",
            ),
    );
    report(&mut r, 0.);
    r.land_then();
    report(&mut r, 960.);
    assert_eq!(r.slot("target"), Some(&Value::Number(30.0)));
    assert_eq!(r.slot("ends"), Some(&Value::Number(0.0)), "waits");
    r.land_then();
    assert_eq!(r.slot("revealed"), Some(&Value::Number(2.0)));
    report(&mut r, 960.);
    assert_eq!(r.slot("ends"), Some(&Value::Number(1.0)));
}

/// A refused change action releases the list it held.
#[test]
fn a_refused_change_releases_the_list_edge_it_held() {
    let mut r = boot(&LIST.replace(
        "    revealed = revealed + 1\n",
        "    revealed = 1 / (target - 5)\n",
    ));
    report(&mut r, 0.);
    r.act("go", vec![Value::Number(5.0)]).unwrap();
    report(&mut r, 960.);
    assert_eq!(r.slot("ends"), Some(&Value::Number(0.0)), "waits");
    let revision = r.collections()[0].revision;
    assert!(r.land_then().error.is_some(), "refused");
    assert_eq!(r.timer_due_ms(), None);
    assert!(r.collections()[0].revision > revision, "a report asked for");
    report(&mut r, 960.);
    assert_eq!(r.slot("ends"), Some(&Value::Number(1.0)));
}

/// 40 rows of 32 px in a 320 px list, and a change action due whenever
/// `target` changes.
const LIST: &str = "component App
  state target = -1
  state revealed = 0
  state ends = 0
  action reveal
    revealed = revealed + 1
  action go(row: number)
    target = row
  action onEnd
    ends = ends + 1
  task jump when target >= 0 key=target
    change(reveal)
  view
    list virtualized=true height=320 estimated-item-height=32 reachend=onEnd
      for x in range(40) key=x
        text `${x}` height=32
";

/// A report on the first list at `offset`, every mounted row 32 px.
fn report(r: &mut Runner<()>, offset: f64) {
    let c = &r.collections()[0];
    let feedback = CollectionFeedback {
        view: c.view,
        revision: c.revision,
        scroll_sequence: c.scroll_sequence + 1,
        offset,
        port_cross: 640.,
        port_main: 320.,
        cross: 640.,
        padding: [0.0; 2],
        measurements: (c.rows.iter())
            .map(|row| RowMeasurement {
                view: row.view,
                epoch: row.epoch,
                size: 32.,
            })
            .collect(),
        focus_view: None,
        interaction_view: None,
    };
    let result = r
        .collection_feedback_filled(feedback, CollectionFill::default())
        .unwrap();
    assert!(result.error.is_none(), "{:?}", result.error);
}
