//! A resource a turn over its budget refused waits to be asked again
//! (exact-runner's `overrun.rs`): the frozen clock's `clock settle` goes to
//! each re-ask, rather than stopping with the resource pending.
use super::*;

/// Answers `number(n)` with `n`, its first two turns for 2 over its budget.
#[derive(Default)]
struct Busy(usize);
impl DataSource for Busy {
    fn query(&mut self, _: &str, args: &[Value]) -> Result<Value, DataError> {
        if args[0] == Value::Number(2.) && self.0 > 0 {
            self.0 -= 1;
            return Err(DataError::Overrun(
                "took 180.0 ms, over the 100 ms budget for one turn".into(),
            ));
        }
        Ok(args[0].clone())
    }
}

#[test]
fn settle_waits_for_each_reask() {
    let plan = contract::compile(
        "component App\n  state n = 1\n  resource value = number(n) as shape number\n  action next\n    n = n + 1\n  view\n    text value.toString()\n",
    )
    .unwrap();
    let (mut p, boot_error) = Presenter::boot_with(
        &plan.encode(),
        Busy(2),
        (300.0, 300.0),
        1.0,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(boot_error.is_none(), "{boot_error:?}");
    p.host_mut().runner_mut().act("next", vec![]).unwrap();
    let value = |p: &Presenter<Busy>| p.host().runner().resource("value").cloned();
    assert_eq!(value(&p), Some(Value::Number(1.)), "it keeps what it shows");
    let reply = handle(&mut p, r#"{"op":"clock","settle":true}"#);
    // Asked again at 250 ms, refused again, and answered at 1250.
    assert!(reply.contains("\"clock\":1250"), "{reply}");
    assert_eq!(value(&p), Some(Value::Number(2.)), "{reply}");
}

#[test]
fn settle_rechecks_motion_at_timed_commit_instead_of_seeking_past_removal() {
    // A view fades over 200 ms while `after(100)` removes it (#3242).
    // `clock settle` must recheck motion at 100 ms and stop there rather than
    // seeking past the removed view's original 200 ms end.
    let plan = contract::compile(
        r#"component App
  state active = false
  state keep = false
  state shown = true
  state ticks = 0
  task drop when active
    after(100, hide)
  action startDrop
    active = true
    keep = false
  action startKeep
    active = true
    keep = true
  action hide
    ticks = ticks + 1
    if not keep
      shown = false
  view
    column
      button "Drop" press=startDrop testId="drop"
      button "Keep" press=startKeep testId="keep"
      if shown
        view width=40 height=40 opacity=(active ? 0 : 1) transition="opacity 200ms linear" testId="fader"
"#,
    )
    .unwrap();
    let boot = || {
        let (mut p, err) = Presenter::boot_with(
            &plan.encode(),
            (),
            (300.0, 300.0),
            1.0,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(err.is_none(), "{err:?}");
        let _ = p.frame();
        p
    };
    let tap = |p: &mut Presenter<()>, tid: &str| {
        let key = p.host().kernel().find_by_test_id(tid)[0];
        let id = p.host().kernel().node_by_key(key).unwrap().id;
        let r = handle(p, &format!(r#"{{"op":"tap","id":{id}}}"#));
        assert!(!r.contains("\"error\""), "tap {tid}: {r}");
    };

    // Removing the transitioning view at 100 ms settles at 100 ms.
    let mut removed = boot();
    tap(&mut removed, "drop");
    let reply = handle(&mut removed, r#"{"op":"clock","settle":true}"#);
    let parsed: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(parsed["settled"], true, "{reply}");
    assert_eq!(parsed["clock"], 100.0, "{reply}");
    assert!(removed.host().kernel().find_by_test_id("fader").is_empty());

    // When the 100 ms timer keeps the view, the 200 ms transition finishes at 200 ms.
    let mut kept = boot();
    tap(&mut kept, "keep");
    let reply = handle(&mut kept, r#"{"op":"clock","settle":true}"#);
    let parsed: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(parsed["settled"], true, "{reply}");
    assert_eq!(parsed["clock"], 200.0, "{reply}");
    assert_eq!(kept.host().kernel().find_by_test_id("fader").len(), 1);
}
