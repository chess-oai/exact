//! What a refused refresh leaves of its turn's announcements.
use crate::{
    Answer, CallHow, Changed, DataError, DataSource, Native, Runner, RunnerError, Store, Value,
};
use exact_kernel::Kernel;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const APP: &str = r#"
shape Line
  n: number
component App
  state bumps = 0
  resource first = first() as shape Line
  resource second = second() as shape Line
  derive ratio = 1 / first.n
  tool bump writes "Count up." = bump
  action bump
    bumps = bumps + 1
  view
    column
      text `${ratio}`
      text `${second.n}`
"#;

/// Each resource watches the topic `<its source> changed`. While `broken`,
/// `first` answers what makes `ratio` non-finite, so its refresh is refused,
/// and announces `meanwhile` as it answers.
#[derive(Default)]
struct Device {
    broken: bool,
    meanwhile: Vec<String>,
    second_asks: usize,
    native: Native,
    changed: Changed,
}

impl DataSource for Device {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        unreachable!("the fixture implements answer")
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
    ) -> Result<Answer, DataError> {
        store.observe_topic(&format!("{source} changed"));
        let number = if source == "second" {
            self.second_asks += 1;
            1.0
        } else if self.broken {
            for topic in &self.meanwhile {
                self.native.changed(topic);
            }
            0.0
        } else {
            1.0
        };
        Ok(Answer::Now(Value::record(vec![Value::Number(number)])))
    }

    fn native(&self) -> Option<Native> {
        Some(self.native.clone())
    }

    fn changes(&mut self, changed: Changed) {
        self.changed = changed;
    }
}

/// A runner whose `first` is broken, and how often its host was woken.
fn runner() -> (Runner<Device>, Arc<AtomicUsize>) {
    let plan = contract::compile(APP).unwrap();
    let mut r = Runner::boot(
        plan,
        Device::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let listener_wakes = wakes.clone();
    r.listen(Arc::new(move || {
        listener_wakes.fetch_add(1, Ordering::Relaxed);
    }));
    r.data().broken = true;
    (r, wakes)
}

/// The control word by which a module emits its event `name`.
fn event(name: &str) -> String {
    format!(r#"exact-event:{{"extension":"bell","event":"{name}","args":[],"seq":1}}"#)
}

/// What the journal shows handled since line `from`, in order: `second` for
/// each ask of it, and each emitted event's name (the plan hears none, and
/// the journal says so as each is raised).
fn handled(r: &Runner<Device>, from: usize) -> Vec<&str> {
    r.journal()
        .skip(from)
        .filter_map(|line| line.split_once(' ').map(|(_, line)| line))
        .filter_map(|line| match line.strip_prefix("bell.") {
            Some(event) => event.split_once(':').map(|(name, _)| name),
            None => line.starts_with("query second:").then_some("second"),
        })
        .collect()
}

fn assert_ratio_refused(error: Option<RunnerError>) {
    assert!(
        matches!(error.as_ref(), Some(RunnerError::NonFiniteValue { name }) if name == "ratio"),
        "{error:?}"
    );
}

#[test]
fn a_refused_topic_refresh_leaves_later_words_and_topics_in_order() {
    let (mut r, _) = runner();
    let second_asks = r.data_ref().second_asks;
    let journal_start = r.journal().count();
    let native = r.native_slot();
    for topic in [
        "first changed",
        &event("chime"),
        "second changed",
        &event("toll"),
    ] {
        native.changed(topic);
    }
    // Said during the refused refresh: a repeat of the waiting tail word
    // (coalesced), a non-adjacent repeat of an earlier word (kept in order),
    // and a new word.
    r.data().meanwhile = vec![event("toll"), event("chime"), event("late")];

    assert_ratio_refused(r.apply_announced().1);
    assert_eq!(r.data_ref().second_asks, second_asks);
    assert!(handled(&r, journal_start).is_empty());
    assert!(r.has_announced());

    // Said again while they wait: an adjacent repeat of the tail word and a
    // waiting topic both coalesce.
    native.changed(&event("late"));
    native.changed("second changed");
    let (receipts, error) = r.apply_announced();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(receipts.len(), 1);
    assert_eq!(r.data_ref().second_asks, second_asks + 1);
    let expected = ["chime", "second", "toll", "chime", "late"];
    assert_eq!(handled(&r, journal_start), expected);
    assert!(!r.has_announced());

    let (receipts, error) = r.apply_announced();
    assert!(error.is_none(), "{error:?}");
    assert!(receipts.is_empty());
    assert_eq!(handled(&r, journal_start), expected);
}

#[test]
fn a_refused_source_refresh_leaves_later_topics_and_words_in_order() {
    let (mut r, wakes) = runner();
    let journal_start = r.journal().count();
    let native = r.native_slot();
    native.changed("second changed");
    r.announce_source("first");
    r.data_ref().changed.topic("second changed");
    native.changed(&event("chime"));

    // The commit made before the refusal is handed over with the error.
    let before = wakes.load(Ordering::Relaxed);
    let (receipts, error) = r.apply_announced();
    assert_ratio_refused(error);
    assert_eq!(receipts.len(), 1);
    assert_eq!(handled(&r, journal_start), ["second"]);
    assert!(r.has_announced());
    assert!(wakes.load(Ordering::Relaxed) > before);

    let (receipts, error) = r.apply_announced();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(receipts.len(), 1);
    assert_eq!(handled(&r, journal_start), ["second", "second", "chime"]);
    assert!(!r.has_announced());
}

#[test]
fn a_topic_refresh_refused_ahead_of_a_source_leaves_the_source() {
    let (mut r, _) = runner();
    let journal_start = r.journal().count();
    let native = r.native_slot();
    native.changed("first changed");
    r.announce_source("second");
    r.data_ref().changed.topic("second changed");
    native.changed(&event("chime"));

    assert_ratio_refused(r.apply_announced().1);
    assert!(handled(&r, journal_start).is_empty());

    // The source's refresh, then its topic's, each a commit, then the event.
    let (receipts, error) = r.apply_announced();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(receipts.len(), 2);
    assert_eq!(handled(&r, journal_start), ["second", "second", "chime"]);
}

#[test]
fn a_refused_turn_leaves_a_waiting_call_to_the_next_call_it_asks_for() {
    let (mut r, wakes) = runner();
    let agent = CallHow {
        door: "agent".into(),
        ..CallHow::default()
    };
    r.call_tool("bump", "{}", agent).unwrap();
    r.native_slot().changed("first changed");
    r.announce_source("second");

    let before = wakes.load(Ordering::Relaxed);
    assert_ratio_refused(r.apply_announced().1);
    assert_eq!(r.slot("bumps"), Some(&Value::Number(0.)));
    assert!(wakes.load(Ordering::Relaxed) > before);

    // The call is owed whatever else waits: the source's refresh can go first.
    assert!(r.apply_announced_sources().1.is_none());
    assert!(r.has_announced());
    let (_, error) = r.apply_announced();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(r.slot("bumps"), Some(&Value::Number(1.)));
}

#[test]
fn the_events_left_by_a_refused_turn_stay_within_the_queue_s_bound() {
    let (mut r, _) = runner();
    let journal_start = r.journal().count();
    let native = r.native_slot();
    native.changed("first changed");
    for seq in 0..256 {
        native.changed(&event(&format!("e{seq}")));
    }
    r.data().meanwhile = vec![event("e256"), event("e257")];

    assert_ratio_refused(r.apply_announced().1);
    assert!(handled(&r, journal_start).is_empty());

    // The two said meanwhile displaced the two oldest that waited.
    let (_, error) = r.apply_announced();
    assert!(error.is_none(), "{error:?}");
    let expected: Vec<_> = (2..258).map(|seq| format!("e{seq}")).collect();
    assert_eq!(handled(&r, journal_start), expected);
    assert!(r
        .journal()
        .any(|line| line.ends_with("module announcements: dropped 2 emitted events")));
}

#[test]
fn a_poisoned_runner_keeps_nothing_of_a_refused_turn() {
    let (mut r, wakes) = runner();
    let journal_start = r.journal().count();
    let native = r.native_slot();
    native.changed("second changed");
    native.changed(&event("chime"));
    r.poison();

    let before = wakes.load(Ordering::Relaxed);
    let (_, error) = r.apply_announced();
    assert!(matches!(error, Some(RunnerError::Poisoned)), "{error:?}");
    assert!(handled(&r, journal_start).is_empty());
    assert!(!r.has_announced());
    assert_eq!(wakes.load(Ordering::Relaxed), before);
}

#[test]
fn land_then_leaves_later_sources_where_they_wait() {
    let (mut r, wakes) = runner();
    let journal_start = r.journal().count();
    let native = r.native_slot();
    native.changed(&event("chime"));
    r.announce_source("first");
    r.announce_source("second");
    native.changed(&event("toll"));

    let before = wakes.load(Ordering::Relaxed);
    assert_ratio_refused(r.land_then().error);
    assert!(handled(&r, journal_start).is_empty());
    assert_eq!(wakes.load(Ordering::Relaxed), before);

    let (_, error) = r.apply_announced();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(handled(&r, journal_start), ["chime", "second", "toll"]);
}

#[test]
fn a_refused_module_event_leaves_queued_events_and_calls_owed_and_wakes_host() {
    use exact_kernel::NodeType;
    use exact_plan::{asm::Asm, builder::PlanBuilder, Opcode, TypeKind};

    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let num = b.primitive(TypeKind::Number);
    let mut init_one = Asm::new();
    init_one.number(1.0).simple(Opcode::Return);
    let init_one = b.code(init_one);
    let mut init_zero = Asm::new();
    init_zero.number(0.0).simple(Opcode::Return);
    let init_zero = b.code(init_zero);
    let denom = b.slot("denom", num, init_one);
    let heard = b.slot("heard", num, init_zero);
    let bumps = b.slot("bumps", num, init_zero);

    let mut ratio_code = Asm::new();
    ratio_code
        .number(1.0)
        .load_slot(denom)
        .simple(Opcode::Div)
        .simple(Opcode::Return);
    let ratio_code = b.code(ratio_code);
    b.derive("ratio", num, ratio_code);

    let mut break_code = Asm::new();
    break_code
        .number(0.0)
        .store_slot(denom)
        .simple(Opcode::Unit)
        .simple(Opcode::Return);
    let break_code = b.code(break_code);
    let fail_action = b.action("fail_action", &[], &[denom], break_code);

    let mut after_code = Asm::new();
    after_code
        .load_slot(heard)
        .number(1.0)
        .simple(Opcode::Add)
        .store_slot(heard)
        .simple(Opcode::Unit)
        .simple(Opcode::Return);
    let after_code = b.code(after_code);
    let after_action = b.action("after_action", &[], &[heard], after_code);

    let mut bump_code = Asm::new();
    bump_code
        .load_slot(bumps)
        .number(1.0)
        .simple(Opcode::Add)
        .store_slot(bumps)
        .simple(Opcode::Unit)
        .simple(Opcode::Return);
    let bump_code = b.code(bump_code);
    let bump_action = b.action("bump", &[], &[bumps], bump_code);

    b.tool(
        "bump",
        "writes",
        [false, false, false],
        "Count up.",
        bump_action,
        [None, None, None],
    );
    b.module_event(
        ("bell", "@fixture/bell"),
        "fail",
        fail_action,
        "emitted",
        8,
        0,
    );
    b.module_event(
        ("bell", "@fixture/bell"),
        "after",
        after_action,
        "emitted",
        8,
        0,
    );
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);

    let mut r = Runner::boot(
        b.finish().unwrap(),
        Device::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    r.listen(Arc::new(move || {
        w.fetch_add(1, Ordering::Relaxed);
    }));

    // Queue a refusing event, a second event behind it, and a tool call.
    r.raise_module_event("bell", "fail", "[]", crate::CallOrigin::Device)
        .unwrap();
    r.raise_module_event("bell", "after", "[]", crate::CallOrigin::Device)
        .unwrap();
    r.call_tool(
        "bump",
        "{}",
        CallHow {
            door: "agent".into(),
            ..CallHow::default()
        },
    )
    .unwrap();

    let before = wakes.load(Ordering::Relaxed);
    assert_ratio_refused(r.apply_announced().1);
    assert_eq!(r.slot("heard"), Some(&Value::Number(0.0)));
    assert_eq!(r.slot("bumps"), Some(&Value::Number(0.0)));
    assert!(
        r.has_announced(),
        "queued events and tool calls behind a refused module event must stay owed"
    );
    assert!(
        wakes.load(Ordering::Relaxed) > before,
        "refused module event must wake the host for queued work behind it"
    );

    let (_, error) = r.apply_announced();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(r.slot("heard"), Some(&Value::Number(1.0)));
    assert_eq!(r.slot("bumps"), Some(&Value::Number(1.0)));
    let (tail, error) = r.apply_announced();
    assert!(error.is_none(), "{error:?}");
    assert!(tail.is_empty());
    assert!(!r.has_announced());
}
