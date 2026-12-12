use exact_kernel::Kernel;
use exact_plan::Value;
use exact_runner::{Runner, RunnerError, WaitKinds};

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

const RETRY_SOURCE: &str = r#"component App
  state sseRetryNeeded = false
  state sseRetryAttempts = 0
  state sseRetryDelayMs = 250
  state fired = 0
  state firedAt = -1
  action arm(delay: number, attempt: number)
    sseRetryDelayMs = delay
    sseRetryAttempts = attempt
    sseRetryNeeded = true
  action setDelay(delay: number)
    sseRetryDelayMs = delay
  action setAttempt(attempt: number)
    sseRetryAttempts = attempt
  action disarm
    sseRetryNeeded = false
  action retryStreamNow
    fired = fired + 1
    firedAt = performanceNow()
  task sseRetry when sseRetryNeeded key=sseRetryAttempts
    after(sseRetryDelayMs, retryStreamNow)
  view
    text `${fired}`
"#;

/// A gated and keyed computed-delay retry task fires at arm time + delay,
/// ignores delay changes while armed with an unchanged key, re-arms on key
/// change from that commit's time, and re-reads the delay when the gate closes
/// and reopens.
#[test]
fn computed_delay_arms_rearms_on_key_change_and_reopens_on_gate() {
    let mut r = boot(RETRY_SOURCE);
    assert_eq!(r.timer_due_ms(), None);
    assert_eq!(r.tasks(), vec![("sseRetry".into(), None)]);

    // Arm at t = 100 with delay 250 -> due at 350.
    assert!(r.advance(100.0).unwrap().is_empty());
    r.act("arm", vec![Value::Number(250.0), Value::Number(1.0)])
        .unwrap();
    assert_eq!(r.timer_due_ms(), Some(350.0));
    assert_eq!(r.tasks(), vec![("sseRetry".into(), Some(350.0))]);

    // Delay state changes while armed with key unchanged: deadline does not move.
    assert!(r.advance(150.0).unwrap().is_empty());
    r.act("setDelay", vec![Value::Number(9000.0)]).unwrap();
    assert_eq!(r.timer_due_ms(), Some(350.0));

    // Key changes at t = 200: re-armed from 200 with the current delay (500 -> 700).
    assert!(r.advance(200.0).unwrap().is_empty());
    r.act("arm", vec![Value::Number(500.0), Value::Number(2.0)])
        .unwrap();
    assert_eq!(r.timer_due_ms(), Some(700.0));

    // Fires once at 700 and stays spent while gate and key stay unchanged.
    assert!(r.advance(699.0).unwrap().is_empty());
    assert_eq!(r.slot("fired"), Some(&Value::Number(0.0)));
    assert_eq!(r.advance(700.0).unwrap().len(), 1);
    assert_eq!(r.slot("fired"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("firedAt"), Some(&Value::Number(700.0)));
    assert_eq!(r.timer_due_ms(), None);

    // Changing delay while spent (gate still true, key unchanged) keeps it spent.
    r.act("setDelay", vec![Value::Number(100.0)]).unwrap();
    assert_eq!(r.timer_due_ms(), None);

    // Gate closes and reopens at t = 1000: delay is read again (1000 -> 2000).
    assert!(r.advance(1000.0).unwrap().is_empty());
    r.act("disarm", vec![]).unwrap();
    assert_eq!(r.timer_due_ms(), None);
    r.act("arm", vec![Value::Number(1000.0), Value::Number(2.0)])
        .unwrap();
    assert_eq!(r.timer_due_ms(), Some(2000.0));
    assert_eq!(r.advance(2000.0).unwrap().len(), 1);
    assert_eq!(r.slot("fired"), Some(&Value::Number(2.0)));
    assert_eq!(r.slot("firedAt"), Some(&Value::Number(2000.0)));

    // Boundary literals: 1 and u32::MAX both arm.
    r.act("arm", vec![Value::Number(1.0), Value::Number(3.0)])
        .unwrap();
    assert_eq!(r.timer_due_ms(), Some(2001.0));
    r.act(
        "arm",
        vec![Value::Number(f64::from(u32::MAX)), Value::Number(4.0)],
    )
    .unwrap();
    assert_eq!(r.timer_due_ms(), Some(2000.0 + f64::from(u32::MAX)));
}

/// Invalid delays refuse the arming commit with `TaskInterval` and roll back
/// state and timers to the checkpoint, leaving sibling `every` phase and a
/// spent `after` untouched.
#[test]
fn invalid_delays_refuse_with_task_interval_and_restore_timers() {
    let source = r#"component App
  state on = true
  state key = 1
  state mode = "valid"
  state delay = 250
  state ticks = 0
  state beats = 0
  state onceFired = 0
  action rekey(m: string, d: number, k: number)
    mode = m
    delay = d
    key = k
  action tick
    ticks = ticks + 1
  action beat
    beats = beats + 1
  action onceDone
    onceFired = onceFired + 1
  task retry when on key=key
    after(mode == "nan" ? 0 / 0 : mode == "inf" ? 1 / 0 : delay, tick)
  task pulse when on
    every(100, beat)
  task spent when on
    after(50, onceDone)
  view
    text `${ticks}`
"#;
    let mut r = boot(source);
    // Spend the 50 ms `after` and advance `pulse` to its first beat at 100 ms.
    assert_eq!(r.advance(100.0).unwrap().len(), 2);
    assert_eq!(r.slot("onceFired"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("beats"), Some(&Value::Number(1.0)));
    assert_eq!(r.timer_due_ms(), Some(200.0));
    let before_tasks = r.tasks();
    let before_due = r.timer_due_ms();

    for (label, mode, value) in [
        ("zero", "valid", 0.0),
        ("fraction", "valid", 0.5),
        ("negative", "valid", -1.0),
        ("nan", "nan", 1.0),
        ("infinity", "inf", 1.0),
        ("past-u32", "valid", f64::from(u32::MAX) + 1.0),
    ] {
        let err = r
            .act(
                "rekey",
                vec![Value::str(mode), Value::Number(value), Value::Number(2.0)],
            )
            .unwrap_err();
        assert!(
            matches!(&err, RunnerError::TaskInterval { task } if task == "retry"),
            "{label}: expected TaskInterval, got {err:?}"
        );
        assert_eq!(r.slot("key"), Some(&Value::Number(1.0)), "{label}");
        assert_eq!(r.slot("delay"), Some(&Value::Number(250.0)), "{label}");
        assert_eq!(r.tasks(), before_tasks, "{label}");
        assert_eq!(r.timer_due_ms(), before_due, "{label}");
    }

    // `pulse` keeps its 200 ms beat, `spent` stays spent, and `retry` fires at 250 ms.
    assert_eq!(r.advance(250.0).unwrap().len(), 2);
    assert_eq!(r.slot("beats"), Some(&Value::Number(2.0)));
    assert_eq!(r.slot("onceFired"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("ticks"), Some(&Value::Number(1.0)));
}

/// A delay expression that traps is evaluated only on arming rows; commits on
/// idle and "as it was" rows stand.
#[test]
fn trapping_delay_is_evaluated_only_on_arming_rows() {
    let source = r#"component App
  state on = false
  state key = 1
  state trap = true
  state delay = 200
  state ticks = 0
  action setTrap(v: bool)
    trap = v
  action arm(k: number, v: bool)
    trap = v
    key = k
    on = true
  action disarm
    on = false
  action tick
    ticks = ticks + 1
  task retry when on key=key
    after(range(trap ? -1 : 1).length * delay, tick)
  view
    text `${ticks}`
"#;
    // Idle row at boot: trap == true does not run while gate is false.
    let mut r = boot(source);
    assert_eq!(r.timer_due_ms(), None);

    // Idle row on commit: stays untrapped.
    r.act("setTrap", vec![Value::Bool(true)]).unwrap();

    // Arming row with trap == false succeeds.
    r.act("arm", vec![Value::Number(1.0), Value::Bool(false)])
        .unwrap();
    assert_eq!(r.timer_due_ms(), Some(200.0));

    // "As it was" row (gate true, key unchanged): setting trap = true stands.
    r.act("setTrap", vec![Value::Bool(true)]).unwrap();
    assert_eq!(r.slot("trap"), Some(&Value::Bool(true)));
    assert_eq!(r.timer_due_ms(), Some(200.0));

    // Arming row (key changes while trap == true): evaluates and traps, rolling back.
    let err = r
        .act("arm", vec![Value::Number(2.0), Value::Bool(true)])
        .unwrap_err();
    assert!(
        matches!(err, RunnerError::Evaluation { .. } | RunnerError::Trap(_)),
        "expected trap on re-arm, got {err:?}"
    );
    assert_eq!(r.slot("key"), Some(&Value::Number(1.0)));
    assert_eq!(r.timer_due_ms(), Some(200.0));

    // Closing the gate on an idle row stands even while trap == true.
    r.act("disarm", vec![]).unwrap();
    assert_eq!(r.timer_due_ms(), None);
}

/// A child component's task reads its own props, derives and top-level `fn`
/// (even when a root action shares that `fn`'s name) for the computed delay,
/// both unconditionally mounted and inside an `if` arm.
#[test]
fn child_task_reads_its_props_and_derives_for_computed_delay() {
    let source = r#"fn pad(ms: number): number = ms + 50
component App
  state show = false
  state key = 1
  state ms = 300
  state hits = 0
  state directHits = 0
  state directOn = false
  action pad
    hits = hits + 100
  action open(delay: number, k: number)
    ms = delay
    key = k
    show = true
  action setMs(delay: number)
    ms = delay
  action bumpKey(k: number)
    key = k
  action hit
    hits = hits + 1
  action armDirect(delay: number)
    ms = delay
    directOn = true
  action directHit
    directHits = directHits + 1
  view
    column
      DirectChild(armed=directOn, delay=ms, onHit=directHit)
      if show
        Child(delay=ms, step=key, onHit=hit)
      text `${hits}:${directHits}`
component DirectChild
  props
    armed: bool
    delay: number
    onHit: action
  action fire
    onHit()
  task directBackoff when armed
    after(pad(delay), fire)
  view
    text "direct"
component Child
  props
    delay: number
    step: number
    onHit: action
  derive effectiveDelay = pad(delay)
  action fire
    onHit()
  task backoff when true key=step
    after(effectiveDelay, fire)
  view
    text `${step}`
"#;
    let mut r = boot(source);
    assert_eq!(r.timer_due_ms(), None);

    // Refused initial mount of `if`-arm child rolls back `show`.
    let err = r
        .act("open", vec![Value::Number(-50.0), Value::Number(1.0)])
        .unwrap_err();
    assert!(
        matches!(&err, RunnerError::TaskInterval { task } if task.starts_with("backoff")),
        "expected TaskInterval on initial arm mount, got {err:?}"
    );
    assert_eq!(r.slot("show"), Some(&Value::Bool(false)));
    assert_eq!(r.timer_due_ms(), None);

    // Mounting the child at t = 10 arms with delay pad(300) = 350 -> due at 360.
    assert!(r.advance(10.0).unwrap().is_empty());
    r.act("open", vec![Value::Number(300.0), Value::Number(1.0)])
        .unwrap();
    assert_eq!(r.timer_due_ms(), Some(360.0));

    // Changing the prop without changing key does not move the deadline.
    r.act("setMs", vec![Value::Number(500.0)]).unwrap();
    assert_eq!(r.timer_due_ms(), Some(360.0));

    // Invalid prop (-50 -> effectiveDelay = 0) refuses when key changes and rolls back.
    r.act("setMs", vec![Value::Number(-50.0)]).unwrap();
    let err = r.act("bumpKey", vec![Value::Number(2.0)]).unwrap_err();
    assert!(
        matches!(&err, RunnerError::TaskInterval { task } if task.starts_with("backoff")),
        "expected TaskInterval, got {err:?}"
    );
    assert_eq!(r.slot("key"), Some(&Value::Number(1.0)));
    assert_eq!(r.timer_due_ms(), Some(360.0));

    // Changing to valid prop and rekeying at t = 100 arms at 100 + pad(400) = 550.
    assert!(r.advance(100.0).unwrap().is_empty());
    r.act("open", vec![Value::Number(400.0), Value::Number(2.0)])
        .unwrap();
    assert_eq!(r.timer_due_ms(), Some(550.0));
    // Unconditionally-mounted child calls `fn pad` (not root action `pad`): 100 + pad(150) = 300.
    r.act("armDirect", vec![Value::Number(150.0)]).unwrap();
    assert_eq!(r.timer_due_ms(), Some(300.0));
    assert_eq!(r.advance(300.0).unwrap().len(), 1);
    assert_eq!(r.slot("directHits"), Some(&Value::Number(1.0)));
    assert_eq!(r.advance(550.0).unwrap().len(), 1);
    assert_eq!(r.slot("hits"), Some(&Value::Number(1.0)));
}

/// `wait=idle` without `max=` caps at max(armed_delay, 1000), a native timer
/// reports the armed delay, and `outstanding()` reads the armed delay.
#[test]
fn idle_cap_native_timers_and_outstanding_use_the_armed_delay() {
    let source = r#"component App
  state on = false
  state key = 0
  state delay = 250
  state fired = 0
  action arm(d: number, k: number)
    delay = d
    key = k
    on = true
  action done
    fired = fired + 1
  task idleTask when on key=key
    after(delay, done, wait=idle)
  task nativeTask when on key=key
    after(delay, done)
  view
    text `${fired}`
"#;
    let mut r = boot(source);
    r.hold_waits(WaitKinds::ALL);
    r.use_native_timers(true);
    r.set_live_clock(Some(Box::new(|| 100.0)));

    // Arm at t = 100 with delay = 250:
    // - idleTask due at 350, default idle cap = 350 + max(250, 1000) = 1350.
    // - nativeTask reports interval_ms = 250, due_ms = 350, once = true.
    // - both are <= 1000 ms so both appear in outstanding().one_shots.
    r.act("arm", vec![Value::Number(250.0), Value::Number(1.0)])
        .unwrap();
    let timing = r.task_timing();
    let idle = timing.iter().find(|t| t.name == "idleTask").unwrap();
    assert_eq!(idle.due_ms, Some(350.0));
    assert_eq!(idle.cap_ms, Some(1350.0));
    assert_eq!(r.timer_due_ms(), Some(1350.0));
    let native = r.native_timers();
    assert_eq!(native.len(), 1);
    assert_eq!(native[0].interval_ms, 250);
    assert_eq!(native[0].due_ms, 350.0);
    assert!(native[0].once);
    assert_eq!(r.outstanding().one_shots.len(), 2);

    // Re-arm with delay = 5000:
    // - idleTask due at 5100, default idle cap = 5100 + max(5000, 1000) = 10100.
    // - nativeTask reports interval_ms = 5000, due_ms = 5100, incremented generation.
    // - both are > 1000 ms so neither holds outstanding().one_shots.
    let gen0 = native[0].generation;
    r.act("arm", vec![Value::Number(5000.0), Value::Number(2.0)])
        .unwrap();
    let timing = r.task_timing();
    let idle = timing.iter().find(|t| t.name == "idleTask").unwrap();
    assert_eq!(idle.due_ms, Some(5100.0));
    assert_eq!(idle.cap_ms, Some(10100.0));
    assert_eq!(r.timer_due_ms(), Some(10100.0));
    let native = r.native_timers();
    assert_eq!(native.len(), 1);
    assert_eq!(native[0].interval_ms, 5000);
    assert_eq!(native[0].due_ms, 5100.0);
    assert_ne!(native[0].generation, gen0);
    assert!(r.outstanding().one_shots.is_empty());
}

/// Firing a child's computed-delay timer or a sibling timer omits unread props
/// and curried action-prop arguments (including record props and trapping
/// curried args), so neither evaluates an unused trapping delay prop.
#[test]
fn child_timer_fire_does_not_reevaluate_unused_trapping_delay_prop() {
    let source = r#"shape Box
  n: number
component App
  state on = true
  state trap = false
  state tag = "ok"
  state hits = 0
  state beats = 0
  state seen = ""
  action enableTrap
    trap = true
  action note(prefix: string, v: string)
    hits = hits + 1
    seen = `${prefix}:${v}`
  action spareNote(x: number)
    hits = hits + x
  action countBeat
    beats = beats + 1
  view
    column
      Child(on=on, ms=range(trap ? -1 : 250).length, boxed=Box(n=range(trap ? -1 : 1).length), tag=tag, onDone=note("done"), onBeat=countBeat, spare=spareNote(range(trap ? -1 : 42).length))
component Child
  props
    on: bool
    ms: number
    boxed: Box
    tag: string
    onDone: action
    onBeat: action
    spare: action
  state lastMs = 0
  action record
    onDone(tag)
  action fire
    record()
  action tick
    onBeat()
  action useSpare
    spare()
  action readMs
    lastMs = ms + boxed.n
  task retry when on
    after(ms, fire)
  task heartbeat when true
    every(50, tick)
  view
    column
      text `${lastMs}`
      button "read" press=readMs testId="read"
      button "spare" press=useSpare testId="spare"
"#;
    let mut r = boot(source);
    assert_eq!(r.timer_due_ms(), Some(50.0));

    // Enabling `trap` while armed with gate and key unchanged stands. At 50 ms
    // the sibling `every` fires without evaluating `ms`, `boxed` or `spare`; at
    // 250 ms `retry` fires `fire -> record -> onDone(tag)` the same way.
    r.act("enableTrap", vec![]).unwrap();
    assert_eq!(r.advance(50.0).unwrap().len(), 1);
    assert_eq!(r.slot("beats"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("hits"), Some(&Value::Number(0.0)));
    assert_eq!(r.advance(250.0).unwrap().len(), 5);
    assert_eq!(r.slot("beats"), Some(&Value::Number(5.0)));
    assert_eq!(r.slot("hits"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("seen"), Some(&Value::str("done:ok")));
}

/// Nested forwarding (`Parent -> Child`), a record prop carrying a `unit`
/// field, and an unread 12-level nested record prop all omit unused captures
/// without evaluating traps or growing the plan exponentially.
#[test]
fn nested_forwarding_unit_record_and_deep_record_props_omit_unused_captures() {
    let source = r#"shape Box
  ms: number
  tag: unit
component App
  state trap = false
  state parentBeats = 0
  state doneCount = 0
  state logged = 0
  resource base = seed() when false as shape Box else empty(ms=250)
  action enableTrap
    trap = true
  action incBeat
    parentBeats = parentBeats + 1
  action incDone
    doneCount = doneCount + 1
  action recordMs(v: number)
    logged = v
  view
    Parent(ms=range(trap ? -1 : 250).length, boxed=Box(base, ms=range(trap ? -1 : 250).length), onBeat=incBeat, onDone=incDone, onLog=recordMs)
component Parent
  props
    ms: number
    boxed: Box
    onBeat: action
    onDone: action
    onLog: action
  action tick
    onBeat()
  action note
    onLog(ms)
  task pulse when true
    every(50, tick)
  view
    Child(boxed=boxed, onDone=onDone, tell=note)
component Child
  props
    boxed: Box
    onDone: action
    tell: action
  action done
    onDone()
  action notify
    tell()
  task retry when true
    after(boxed.ms, done)
  view
    button "notify" press=notify testId="notify"
"#;
    let mut r = boot(source);
    r.act("enableTrap", vec![]).unwrap();
    assert_eq!(r.advance(50.0).unwrap().len(), 1);
    assert_eq!(r.slot("parentBeats"), Some(&Value::Number(1.0)));
    assert_eq!(r.advance(250.0).unwrap().len(), 5);
    assert_eq!(r.slot("parentBeats"), Some(&Value::Number(5.0)));
    assert_eq!(r.slot("doneCount"), Some(&Value::Number(1.0)));

    // 12 nested record shapes (each holding two fields of the preceding shape):
    // changing `after(250, go)` to `after(200 + 50, go)` keeps O(1) plan size.
    let mut shapes = String::from("shape S0\n  x: number\n");
    for i in 1..=12 {
        shapes.push_str(&format!("shape S{i}\n  a: S{}\n  b: S{}\n", i - 1, i - 1));
    }
    let make = |delay: &str| {
        format!(
            "{shapes}component App\n  resource big = big() when false as shape S12 else empty()\n  state hits = 0\n  action inc\n    hits = hits + 1\n  view\n    Child(big=big, onGo=inc)\ncomponent Child\n  props\n    big: S12\n    onGo: action\n  action go\n    onGo()\n  task retry when true\n    after({delay}, go)\n  view\n    text \"ok\"\n"
        )
    };
    let lit_bytes = contract::compile(&make("250")).unwrap().encode();
    let comp_plan = contract::compile(&make("200 + 50")).unwrap();
    let comp_bytes = comp_plan.encode();
    assert!(
        comp_bytes.len() <= lit_bytes.len() + 512,
        "expected O(1) plan growth, literal={} bytes, computed={} bytes",
        lit_bytes.len(),
        comp_bytes.len()
    );
    let mut r = Runner::boot(
        comp_plan,
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(r.advance(250.0).unwrap().len(), 1);
    assert_eq!(r.slot("hits"), Some(&Value::Number(1.0)));
}

/// A child's computed `after` delay whose prop, `provide`/`inject`, or child
/// `derive` substitutes to a numeric literal (`0`) stays a computed delay —
/// idle under a false gate and refusing arming commits with `TaskInterval`,
/// never rejected at compile time with `lower-timer-interval`.
#[test]
fn child_computed_delay_substituted_to_literal_zero_stays_computed() {
    let source = r#"component App
  provide
    injectedZero = 0
  state armProp = false
  state armInject = false
  state armDerive = false
  action openProp
    armProp = true
  action openInject
    armInject = true
  action openDerive
    armDerive = true
  view
    column
      ByProp(on=armProp, ms=0)
      ByInject(on=armInject)
      ByDerive(on=armDerive)
component ByProp
  props
    on: bool
    ms: number
  state n = 0
  action fire
    n = n + 1
  task propRetry when on
    after(ms, fire)
  view
    text `${n}`
component ByInject
  props
    on: bool
  inject
    injectedZero: number
  state n = 0
  action fire
    n = n + 1
  task injectRetry when on
    after(injectedZero, fire)
  view
    text `${n}`
component ByDerive
  props
    on: bool
  derive derivedZero = 0
  state n = 0
  action fire
    n = n + 1
  task deriveRetry when on
    after(derivedZero, fire)
  view
    text `${n}`
"#;
    let mut r = boot(source);
    assert_eq!(r.timer_due_ms(), None);

    for (action, slot, prefix) in [
        ("openProp", "armProp", "propRetry"),
        ("openInject", "armInject", "injectRetry"),
        ("openDerive", "armDerive", "deriveRetry"),
    ] {
        let err = r.act(action, vec![]).unwrap_err();
        assert!(
            matches!(&err, RunnerError::TaskInterval { task } if task.starts_with(prefix)),
            "{action}: expected TaskInterval({prefix}…), got {err:?}"
        );
        assert_eq!(r.slot(slot), Some(&Value::Bool(false)), "{action}");
        assert_eq!(r.timer_due_ms(), None, "{action}");
    }
}

/// A lifted action takes only the props it reads, whatever its instance
/// encloses: an unread trapping prop refuses no press, under a literal or a
/// computed delay, through a `slot` component and a nested slot forwarder
/// (expo/exact#3935).
#[test]
fn an_unread_trapping_prop_refuses_no_press() {
    let make = |delay: &str| {
        format!(
            r#"component App
  state bad = true
  state count = 0
  action inc
    count = count + 1
  view
    column
      Panel(id="plain", unused=range(bad ? -1 : 5).length, onClick=inc)
        text "plain"
      Outer(id="outer-plain", unused=range(bad ? -1 : 5).length, onClick=inc)
        text "outer-plain"
      Panel(id="enclosing", unused=range(bad ? -1 : 5).length, onClick=inc)
        Retry()
      Outer(id="outer-enclosing", unused=range(bad ? -1 : 5).length, onClick=inc)
        Retry()
      if false
        Retry()
component Panel
  slot
  props
    id: string
    unused: number
    onClick: action
  action tap
    onClick()
  view
    column
      button "go" press=tap testId=id
      children
component Outer
  slot
  props
    id: string
    unused: number
    onClick: action
  action tap
    onClick()
  view
    column
      button "go" press=tap testId=id
      Inner(id=`inner-${{id}}`, unused=unused, onClick=onClick)
        children
component Inner
  slot
  props
    id: string
    unused: number
    onClick: action
  action tap
    onClick()
  view
    column
      button "go" press=tap testId=id
      children
component Retry
  state hits = 0
  action hit
    hits = hits + 1
  task retry when true
    after({delay}, hit)
  view
    text `${{hits}}`
"#
        )
    };
    let press_id = |r: &mut Runner<()>, id: &str| {
        let key = r.kernel().find_by_test_id(id)[0];
        let view = r.kernel().node_by_key(key).unwrap().id;
        r.dispatch(view, exact_runner::Event::Press)
    };

    for delay in ["250", "200 + 50"] {
        let mut r = boot(&make(delay));
        for id in [
            "plain",
            "outer-plain",
            "inner-outer-plain",
            "enclosing",
            "outer-enclosing",
            "inner-outer-enclosing",
        ] {
            press_id(&mut r, id).unwrap_or_else(|e| panic!("{delay}: {id}: {e:?}"));
        }
        assert_eq!(r.slot("count"), Some(&Value::Number(6.0)), "{delay}");
    }
}
