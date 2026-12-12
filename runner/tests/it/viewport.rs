//! @ref LLP 1039 D3 / LLP 1030 D7 — host facts must not enter kept storage.
use exact_kernel::{Kernel, NodeType};
use exact_plan::{asm::Asm, builder::PlanBuilder, TypeKind, Value};
use exact_runner::{DataError, DataSource, Runner, RunnerError, Viewport};

#[derive(Default)]
struct Deferred {
    ready: bool,
    queries: Vec<Vec<Value>>,
}
impl DataSource for Deferred {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        assert!(
            self.ready,
            "deferred application source ran before activation"
        );
        assert_eq!(
            source, "value",
            "runner fact reached application data source"
        );
        self.queries.push(args.to_vec());
        Ok(args[0].clone())
    }
    fn ready(&self) -> bool {
        self.ready
    }
}

#[test]
fn runner_facts_never_write_kept_answers() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let number = b.primitive(TypeKind::Number);
    let string = b.primitive(TypeKind::String);
    let viewport = b.record("Viewport", &[("width", number), ("height", number)]);
    let delivery = b.record("Delivery", &[("stream", string)]);
    b.resource(
        "viewport",
        exact_runner::viewport::SOURCE,
        &[],
        viewport,
        Some(&Value::record(vec![Value::Number(1.), Value::Number(1.)])),
    );
    b.resource(
        "delivery",
        exact_runner::delivery::SOURCE,
        &[],
        delivery,
        Some(&Value::record(vec![Value::str("baked stream")])),
    );
    let zero = b.constant(&Value::Number(0.));
    let revision = b.slot("revision", number, zero);
    let mut arg = Asm::new();
    arg.load_slot(revision);
    let arg = b.code(arg);
    let value = b.resource("value", "value", &[arg], number, Some(&Value::Number(0.)));
    b.set_resource_initial_args(value, &[Value::Number(0.)]);
    b.set_resource_reader(value, true);
    let mut change = Asm::new();
    change.load_param(0).store_slot(revision);
    let change = b.code(change);
    b.action("change", &[("revision", number)], &[revision], change);
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut runner = Runner::boot(
        b.finish().unwrap(),
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert!(runner.take_router_change().is_none());
    assert!(runner.carry().keeps_answers);
    assert!(runner.take_store_writes().is_empty());
    // Timers can change arguments while the host is still loading its module.
    // Each change must keep the compiled placeholder, without invoking app code.
    for revision in [1., 2.] {
        runner.act("change", vec![Value::Number(revision)]).unwrap();
        assert_eq!(runner.resource("value"), Some(&Value::Number(0.)));
    }
    assert!(runner.data().queries.is_empty());
    assert!(runner.data_ready().unwrap().is_none());
    assert!(runner.set_viewport(1280.0, 900.0).unwrap().is_some());
    assert_eq!(
        runner.resource("viewport"),
        Some(&Value::record(vec![
            Value::Number(1280.0),
            Value::Number(900.0)
        ]))
    );
    assert!(runner.take_store_writes().is_empty());
    let mut delivery = runner.delivery().clone();
    delivery.stream = "updated".into();
    assert!(runner.set_delivery(delivery).unwrap().is_some());
    assert!(runner.take_store_writes().is_empty());
    assert!(runner.carry().store.is_empty());
    assert_eq!(
        runner.resource("delivery"),
        Some(&Value::record(vec![Value::str("updated")]))
    );
    runner.data().ready = true;
    assert!(runner.data_ready().unwrap().is_some());
    assert_eq!(runner.resource("value"), Some(&Value::Number(2.)));
    assert_eq!(runner.data().queries, vec![vec![Value::Number(2.)]]);
    assert!(runner.data_ready().unwrap().is_none());
    assert_eq!(runner.data().queries.len(), 1);
    assert_eq!(
        runner
            .take_store_writes()
            .iter()
            .map(|write| write.name.as_str())
            .collect::<Vec<_>>(),
        ["exact.kept.value"]
    );
}

#[test]
fn refused_delivery_facts_are_restored_and_can_be_retried() {
    let plan = contract::compile(
        r#"shape Delivery
  seq: number
component App
  state limit = 5
  resource delivery = exactDelivery() as shape Delivery
  derive spare = 1 / (limit - delivery.seq)
  action allow
    limit = 6
  view
    text `${spare}`
"#,
    )
    .unwrap();
    let mut runner = Runner::boot(
        plan,
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    let previous = runner.delivery().clone();
    let mut delivery = previous.clone();
    delivery.seq = 5;
    for _ in 0..2 {
        assert!(matches!(
            runner.set_delivery(delivery.clone()),
            Err(RunnerError::NonFiniteValue { name }) if name == "spare"
        ));
        assert_eq!(runner.delivery(), &previous);
        assert_eq!(
            runner.resource("delivery"),
            Some(&Value::record(vec![Value::Number(0.)]))
        );
        let state: serde_json::Value =
            serde_json::from_str(&exact_runner::agent::state(&runner)).unwrap();
        assert_eq!(state["delivery"]["seq"], 0);
    }
    assert!(runner.set_delivery(previous).unwrap().is_none());
    runner.act("allow", vec![]).unwrap();
    assert!(runner.set_delivery(delivery.clone()).unwrap().is_some());
    assert_eq!(runner.delivery(), &delivery);
    assert_eq!(
        runner.resource("delivery"),
        Some(&Value::record(vec![Value::Number(5.)]))
    );
    assert!(runner.set_delivery(delivery).unwrap().is_none());
}

// The page was set after the commit, so a resource it re-asked read the previous delivery's page.
#[test]
fn a_delivery_commit_reads_its_own_web_callback_and_a_refused_one_keeps_the_previous() {
    struct Page;
    impl DataSource for Page {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(
            &mut self,
            store: &mut exact_runner::Store,
            _: &str,
            _: &[Value],
        ) -> Result<exact_runner::Answer, DataError> {
            let page = store.web_callback().unwrap_or("none");
            Ok(exact_runner::Answer::Now(Value::str(page)))
        }
    }
    let plan = contract::compile(
        r#"shape Delivery
  seq: number
component App
  resource delivery = exactDelivery() as shape Delivery
  resource page = page() with delivery.seq as shape string
  derive spare = 1 / (5 - delivery.seq)
  view
    text `${page} ${spare}`
"#,
    )
    .unwrap();
    let mut runner = Runner::boot(
        plan,
        Page,
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    let mut next = runner.delivery().clone();
    (next.seq, next.web_callback) = (1, Some("https://app.example/one".into()));
    runner.set_delivery(next.clone()).unwrap();
    assert_eq!(
        runner.resource("page"),
        Some(&Value::str("https://app.example/one"))
    );
    (next.seq, next.web_callback) = (5, Some("https://app.example/refused".into()));
    assert!(runner.set_delivery(next).is_err());
    assert_eq!(
        runner.store().web_callback(),
        Some("https://app.example/one")
    );
}

#[test]
fn corrupt_unicode_kept_answers_do_not_prevent_boot() {
    for stored in ["€x|00", "é|00", "💬|00", "0500000000|€x", "0500000000|€"] {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let number = b.primitive(TypeKind::Number);
        let mut arg = Asm::new();
        arg.number(0.);
        let arg = b.code(arg);
        let value = b.resource("value", "value", &[arg], number, Some(&Value::Number(0.)));
        b.set_resource_initial_args(value, &[Value::Number(0.)]);
        b.set_resource_reader(value, true);
        b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
        let mut runner = Runner::boot_stored(
            b.finish().unwrap(),
            Deferred::default(),
            Kernel::with_monospace(),
            vec![("exact.kept.value".into(), stored.into())],
            Viewport::default(),
            "/",
        )
        .unwrap();
        assert_eq!(runner.resource("value"), Some(&Value::Number(0.)));
        runner.data().ready = true;
        runner.data_ready().unwrap();
        assert_eq!(runner.data().queries.len(), 1);
    }
}

/// #114: a focus change re-answers the `exactPage` readers whose shape
/// names `hasFocus`; a reader of `onLine` alone asks nothing, and with no
/// reader of it the change commits nothing, though the runner keeps it.
#[test]
fn page_focus_reanswers_only_the_readers_of_it() {
    let boot = |fields: &[&str]| {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let boolean = b.primitive(TypeKind::Bool);
        for field in fields {
            let shape = b.record(&format!("{field}Shape"), &[(field, boolean)]);
            b.resource(field, exact_runner::page::SOURCE, &[], shape, None);
        }
        b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
        let data = Deferred {
            ready: true,
            ..Deferred::default()
        };
        let viewport = Viewport::default();
        Runner::boot(
            b.finish().unwrap(),
            data,
            Kernel::with_monospace(),
            viewport,
            "/",
        )
        .unwrap()
    };
    let one = |v: bool| Some(Value::record(vec![Value::Bool(v)]));
    let mut both = boot(&["hasFocus", "onLine"]);
    assert_eq!(both.resource("hasFocus").cloned(), one(true));
    let blurred = exact_runner::Page {
        has_focus: false,
        ..both.page()
    };
    assert!(both.set_page(blurred).unwrap().is_some());
    assert_eq!(both.resource("hasFocus").cloned(), one(false));
    assert_eq!(both.resource("onLine").cloned(), one(true));
    assert!(
        both.set_page(blurred).unwrap().is_none(),
        "the same facts again"
    );
    let mut online = boot(&["onLine"]);
    assert!(online.reads_page_field("onLine") && !online.reads_page_field("hasFocus"));
    assert!(
        !boot(&["hasFocus"]).reads_page_field("onLine"),
        "a host need not watch the network"
    );
    assert!(online.set_page(blurred).unwrap().is_none());
    assert!(!online.page().has_focus);
    let offline = exact_runner::Page {
        on_line: false,
        ..blurred
    };
    assert!(online.set_page(offline).unwrap().is_some());
    assert_eq!(online.resource("onLine").cloned(), one(false));
}

/// LLP 1069.000 D2 r7: `presented` is false on a host that presents until
/// it hears the first picture's present, then true for the runner's life;
/// only its readers are asked; `prefer presented` stands in for it; a new
/// runner starts over; a host with nothing to present answers true at once.
#[test]
fn presented_latches_once_and_asks_only_its_readers() {
    let boot = |fields: &[&str]| {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let boolean = b.primitive(TypeKind::Bool);
        for field in fields {
            let shape = b.record(&format!("{field}Shape"), &[(field, boolean)]);
            b.resource(field, exact_runner::page::SOURCE, &[], shape, None);
        }
        b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
        let data = Deferred {
            ready: true,
            ..Deferred::default()
        };
        Runner::boot(
            b.finish().unwrap(),
            data,
            Kernel::with_monospace(),
            Viewport::default(),
            "/",
        )
        .unwrap()
    };
    let one = |v: bool| Some(Value::record(vec![Value::Bool(v)]));
    assert_eq!(
        boot(&["presented"]).resource("presented").cloned(),
        one(true),
        "nothing will present: true from the first commit"
    );
    exact_runner::page::set_awaits_present(true);
    let mut page = boot(&["presented", "onLine"]);
    let mut other = boot(&["onLine"]);
    exact_runner::page::set_awaits_present(false);
    assert_eq!(page.resource("presented").cloned(), one(false));
    assert!(page.reads_page_field("presented"));
    let receipt = page.page_presented().unwrap();
    assert!(receipt.is_some());
    assert_eq!(page.resource("presented").cloned(), one(true));
    assert!(page.page_presented().unwrap().is_none(), "once a world");
    assert!(
        other.page_presented().unwrap().is_none(),
        "no reader, no commit"
    );
    assert!(other.presented().value());
    // A hidden page keeps it.
    let hidden = exact_runner::Page {
        hidden: true,
        frozen: true,
        ..page.page()
    };
    page.set_page(hidden).unwrap();
    assert_eq!(page.resource("presented").cloned(), one(true));
    // `prefer presented false` holds it, `true` and none release it.
    assert!(page.prefer_presented(Some(false)).unwrap().is_some());
    assert_eq!(page.resource("presented").cloned(), one(false));
    assert!(
        page.page_presented().unwrap().is_none(),
        "held while preferred"
    );
    assert!(page.prefer_presented(None).unwrap().is_some());
    assert_eq!(page.resource("presented").cloned(), one(true));
}

/// LLP 1139.003 D2: `exactViewport().gpuTier` is the page facts' tier,
/// `high` until a host tells another, and a change re-answers its readers.
#[test]
fn gpu_tier_is_a_page_fact_read_through_the_viewport() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let string = b.primitive(TypeKind::String);
    let shape = b.record("Viewport", &[("gpuTier", string)]);
    b.resource("viewport", "exactViewport", &[], shape, None);
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut runner = Runner::boot(
        b.finish().unwrap(),
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    let tier = |w: &str| Some(Value::record(vec![Value::str(w)]));
    assert_eq!(runner.resource("viewport").cloned(), tier("high"));
    let low = exact_runner::Page::from_bits(runner.page().bits() | 2 << 11);
    assert!(runner.set_page(low).unwrap().is_some());
    assert_eq!(runner.resource("viewport").cloned(), tier("low"));
    assert!(
        runner.set_page(low).unwrap().is_none(),
        "the same tier again"
    );
}

#[test]
fn display_mode_changes_reanswer_without_resize_or_app_data() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let string = b.primitive(TypeKind::String);
    let shape = b.record("Viewport", &[("displayMode", string)]);
    b.resource("viewport", "exactViewport", &[], shape, None);
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut runner = Runner::boot(
        b.finish().unwrap(),
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    for (bits, expected) in [
        (0, "standalone"),
        (2 << 11, "fullscreen"),
        (0, "standalone"),
    ] {
        let preferences = exact_runner::Preferences::from_bits(bits);
        runner.set_preferences(preferences).unwrap();
        assert_eq!(
            runner.resource("viewport"),
            Some(&Value::record(vec![Value::str(expected)]))
        );
        assert!(runner.set_preferences(preferences).unwrap().is_none());
        let state = exact_runner::agent::state(&runner);
        assert!(
            state.contains(&format!("\"displayMode\":\"{expected}\"")),
            "{state}"
        );
    }
    assert_eq!(runner.viewport().width, 390.0);
    assert!(runner.data().queries.is_empty());
}

#[test]
fn fullscreen_updates_device_and_readers_and_set_view_leaves_it_alone() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let boolean = b.primitive(TypeKind::Bool);
    let string = b.primitive(TypeKind::String);
    let shape = b.record(
        "Viewport",
        &[("fullscreen", boolean), ("displayMode", string)],
    );
    b.resource("viewport", "exactViewport", &[], shape, None);
    b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut runner = Runner::boot(
        b.finish().unwrap(),
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    let device = |r: &Runner<Deferred>| -> serde_json::Value {
        serde_json::from_str(&exact_runner::agent::state(r)).unwrap()
    };
    assert_eq!(
        runner.resource("viewport"),
        Some(&Value::record(vec![
            Value::Bool(false),
            Value::str("standalone")
        ]))
    );
    assert_eq!(device(&runner)["device"]["fullscreen"], false);
    // `set_view` with a display mode leaves `fullscreen` alone.
    runner
        .set_view(
            Some((1280.0, 800.0)),
            None,
            None,
            Some((exact_runner::viewport::DisplayMode::Fullscreen, Some(2.0))),
            None,
        )
        .unwrap()
        .unwrap();
    assert!(!runner.viewport().preferences.fullscreen);
    assert_eq!(device(&runner)["device"]["displayMode"], "fullscreen");
    assert_eq!(device(&runner)["device"]["fullscreen"], false);
    // Bit 28 enters and leaves fullscreen without resizing.
    let entered = exact_runner::Preferences {
        fullscreen: true,
        ..runner.viewport().preferences
    };
    assert!(runner.set_preferences(entered).unwrap().is_some());
    assert!(runner.set_preferences(entered).unwrap().is_none());
    assert_eq!(device(&runner)["resources"]["viewport"]["fullscreen"], true);
    assert_eq!(device(&runner)["device"]["fullscreen"], true);
    // `set_view` changing display mode back to standalone still leaves `fullscreen` true.
    runner
        .set_view(
            Some((900.0, 600.0)),
            None,
            None,
            Some((exact_runner::viewport::DisplayMode::Standalone, Some(1.0))),
            None,
        )
        .unwrap()
        .unwrap();
    assert!(runner.viewport().preferences.fullscreen);
    assert_eq!(device(&runner)["device"]["displayMode"], "standalone");
    assert_eq!(device(&runner)["device"]["fullscreen"], true);
    // Even without an app reader, `state.device.fullscreen` follows preferences.
    let mut bare = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    bare.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let mut no_reader = Runner::boot(
        bare.finish().unwrap(),
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert_eq!(device(&no_reader)["device"]["fullscreen"], false);
    assert!(no_reader
        .set_preferences(exact_runner::Preferences::from_bits(1 << 28))
        .unwrap()
        .is_none());
    assert_eq!(device(&no_reader)["device"]["fullscreen"], true);
}

#[test]
fn resize_preserves_bold_text() {
    let plan =
        contract::compile("component App\n  view\n    text \"Hello\" testId=\"label\"\n").unwrap();
    let mut runner = Runner::boot(
        plan,
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    let weight = |r: &Runner<Deferred>| {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id("label")[0])
            .unwrap()
            .computed_style(exact_kernel::StyleMask::of(
                exact_kernel::StyleId::FontWeight,
            ))
            .font_weight
    };
    assert_eq!(weight(&runner), 400);
    assert!(runner.set_bold_text(true).unwrap().is_some());
    assert_eq!(weight(&runner), 600);
    assert!(runner.kernel().bold_text_weights(0));
    // A geometry-only resize must not clobber Bold Text.
    let _ = runner.set_viewport(800.0, 600.0).unwrap();
    assert_eq!(weight(&runner), 600);
    assert!(runner.kernel().bold_text_weights(0));
}

#[test]
fn fullscreen_only_report_skips_readers_without_fullscreen() {
    let device = |r: &Runner<Deferred>| -> serde_json::Value {
        serde_json::from_str(&exact_runner::agent::state(r)).unwrap()
    };
    // Reader declaring only `prefersReducedMotion` and `pointer` (no `fullscreen`).
    let plan = contract::compile(
        "shape V\n  prefersReducedMotion: bool\n  pointer: string\ncomponent App\n  resource v = exactViewport() as shape V\n  view\n    text v.pointer\n",
    )
    .unwrap();
    let mut runner = Runner::boot(
        plan,
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    let log_count = runner.journal().count();
    let entered = exact_runner::Preferences {
        fullscreen: true,
        ..runner.viewport().preferences
    };
    assert!(runner.set_preferences(entered).unwrap().is_none());
    assert_eq!(runner.journal().count(), log_count);
    assert_eq!(device(&runner)["device"]["fullscreen"], true);
    assert!(runner
        .set_view(None, None, None, None, Some(false))
        .unwrap()
        .is_none());
    assert_eq!(runner.journal().count(), log_count);
    assert_eq!(device(&runner)["device"]["fullscreen"], false);

    // When one reader declares `fullscreen` and another does not, only the `fullscreen`
    // reader is asked again on a fullscreen-only change.
    let mixed = contract::compile(
        "shape Motion\n  prefersReducedMotion: bool\nshape Full\n  fullscreen: bool\ncomponent App\n  resource motion = exactViewport() as shape Motion\n  resource full = exactViewport() as shape Full\n  view\n    text (full.fullscreen ? \"f\" : \"w\")\n",
    )
    .unwrap();
    let mut runner = Runner::boot(
        mixed,
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    let before = runner.journal().count();
    assert!(runner
        .set_preferences(exact_runner::Preferences {
            fullscreen: true,
            ..runner.viewport().preferences
        })
        .unwrap()
        .is_some());
    let added: Vec<&str> = runner.journal().skip(before).collect();
    assert!(
        added
            .iter()
            .any(|l| l.contains("preferences (1 asked again)")),
        "only the fullscreen reader should be asked again: {added:?}"
    );
}

#[test]
fn deferred_mutations_are_counted_when_the_source_activates() {
    #[derive(Default)]
    struct Writes {
        ready: bool,
        calls: usize,
    }
    impl DataSource for Writes {
        fn ready(&self) -> bool {
            self.ready
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            self.calls += 1;
            Ok(Value::Number(self.calls as f64))
        }
    }
    let plan = contract::compile("component App\n  mutation saved as shape number\n  task auto mount\n    after(1, save)\n  action save\n    send saved = save()\n  view\n    text \"hello\"\n").unwrap();
    let mut r = Runner::boot(
        plan,
        Writes::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert!(r.advance_timed(1.).error.is_none());
    assert_eq!(r.data_ref().calls, 0);
    assert_eq!(
        r.mutation_requests(),
        0,
        "an unissued send has no request yet"
    );
    r.data().ready = true;
    r.data_ready().unwrap();
    assert_eq!(r.data_ref().calls, 1);
    assert_eq!(r.mutation_requests(), 1);
    assert!(exact_runner::agent::state(&r).contains("\"mutationRequests\":1"));
    r.data_ready().unwrap();
    assert_eq!(
        r.mutation_requests(),
        1,
        "activation does not resend a settled write"
    );
}

#[test]
fn refused_host_facts_restore_the_fact_and_retry_the_same_update() {
    let mut r = Runner::boot(
        contract::compile(
            r#"shape Delivery
  seq: number
shape Acts
  frequentPushesEnabled: bool
  linked: bool
component App
  resource delivery = exactDelivery() as shape Delivery
  resource acts = exactActivities() as shape Acts
  derive spare = 1 / (5 - delivery.seq) + 1 / (acts.frequentPushesEnabled ? 0 : 1)
  view
    text spare.toString()
"#,
        )
        .unwrap(),
        Deferred::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let original = r.delivery().clone();
    let mut next = original.clone();
    next.seq = 5;
    for _ in 0..2 {
        assert!(r.set_delivery(next.clone()).is_err());
        assert_eq!(r.delivery(), &original);
        assert_eq!(
            r.resource("delivery"),
            Some(&Value::record(vec![Value::Number(0.)]))
        );
    }
    for _ in 0..2 {
        assert!(r
            .set_activities(r#"{"frequentPushesEnabled":true}"#)
            .is_err());
        assert_eq!(
            r.resource("acts"),
            Some(&Value::record(vec![Value::Bool(false), Value::Bool(false)]))
        );
    }
    assert!(r
        .set_activities(r#"{"activities":[],"frequentPushesEnabled":false}"#)
        .unwrap()
        .is_none());
    next.seq = 4;
    assert!(r.set_delivery(next.clone()).unwrap().is_some());
    assert!(r.set_delivery(next).unwrap().is_none());
}

#[test]
fn freezing_without_a_reader_commits_nothing() {
    let plan = contract::compile("shape Page\n  onLine: bool\ncomponent App\n  resource page = exactPage() as shape Page\n  view\n    text `${page.onLine}`\n").unwrap();
    let mut r = Runner::boot(
        plan,
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert!(!r.reads_page_field("frozen"));
    assert!(r
        .set_page(exact_runner::Page {
            frozen: true,
            ..r.page()
        })
        .unwrap()
        .is_none());
    assert!(r.page().frozen);
}

#[test]
fn page_lang_and_dir_answer_from_resolved_table_or_manifest() {
    use std::{cell::RefCell, rc::Rc};
    struct RecordingMeasurer {
        inner: exact_kernel::MonospaceMeasurer,
        languages: Rc<RefCell<Vec<String>>>,
    }
    impl exact_kernel::TextMeasurer for RecordingMeasurer {
        fn set_language(&mut self, language: &str) {
            self.languages.borrow_mut().push(language.to_owned());
            self.inner.set_language(language);
        }
        fn measure(
            &mut self,
            req: &exact_kernel::TextMeasureRequest<'_>,
        ) -> exact_kernel::TextMetrics {
            self.inner.measure(req)
        }
    }
    let source = "shape Time\n  resolvedLocale: string\nshape Page\n  lang: string\n  dir: enum<\"ltr\", \"rtl\">\ncomponent App\n  resource time = exactTime() as shape Time\n  resource page = exactPage() as shape Page\n  view\n    text `${time.resolvedLocale}|${page.lang}|${page.dir}` testId=\"out\"\n";
    let plan = contract::compile(source).unwrap();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut r = Runner::boot(
        plan.clone(),
        Deferred::default(),
        Kernel::new(Box::new(RecordingMeasurer {
            inner: exact_kernel::MonospaceMeasurer::default(),
            languages: seen.clone(),
        })),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert!(r.reads_page_field("lang") && r.reads_page_field("dir"));
    assert!(!r.reads_page_field("onLine"));
    assert_eq!(r.resolved_locale(), "");
    assert_eq!(r.page_lang(), "en");
    assert_eq!(seen.borrow().as_slice(), &["en"]);
    assert_eq!(
        r.resource("time"),
        Some(&Value::record(vec![Value::str("")]))
    );
    assert_eq!(
        r.resource("page"),
        Some(&Value::record(vec![Value::str("en"), Value::str("ltr")]))
    );
    // Changing unrelated page facts does not recommit a lang/dir-only reader.
    assert!(r
        .set_page(exact_runner::Page {
            has_focus: false,
            on_line: false,
            ..r.page()
        })
        .unwrap()
        .is_none());

    // A plan carrying app.json's `lang` answers it for `exactPage().lang` and
    // hands it to the kernel's measurer while `exactTime().resolvedLocale` stays `""`.
    let mut with_lang = plan;
    with_lang.set_lang("pt-BR");
    let seen = Rc::new(RefCell::new(Vec::new()));
    let r = Runner::boot(
        with_lang,
        Deferred::default(),
        Kernel::new(Box::new(RecordingMeasurer {
            inner: exact_kernel::MonospaceMeasurer::default(),
            languages: seen.clone(),
        })),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert_eq!(r.resolved_locale(), "");
    assert_eq!(r.page_lang(), "pt-BR");
    assert_eq!(seen.borrow().as_slice(), &["pt-BR"]);
    assert_eq!(
        r.resource("time"),
        Some(&Value::record(vec![Value::str("")]))
    );
    assert_eq!(
        r.resource("page"),
        Some(&Value::record(vec![Value::str("pt-BR"), Value::str("ltr")]))
    );
}

#[test]
fn any_pointer_and_any_hover_commit_once_and_equal_answers_commit_nothing() {
    use exact_runner::{Hover, Pointer, Preferences};
    let source = concat!(
        "shape VP\n  pointer: string\n  hover: string\n  anyPointer: string[]\n  anyHover: string\n",
        "component App\n  resource vp = exactViewport() as shape VP\n  view\n",
        "    text `${vp.pointer} ${vp.anyPointer.includes(\"coarse\")} ${vp.anyHover}` testId=\"out\"\n",
    );
    let plan = contract::compile(source).unwrap();
    let text = |r: &Runner<Deferred>| {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id("out")[0])
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text)
            .unwrap()
            .to_owned()
    };

    // Every two words with equal answers boot and transition with zero commits,
    // even when one carries redundant primary bits in `extra_input`.
    let mut all = Vec::new();
    for (p_bits, pointer) in [
        (0u32, Pointer::Fine),
        (32, Pointer::Coarse),
        (64, Pointer::None),
    ] {
        for (h_bits, hover) in [(0u32, Hover::Hover), (128, Hover::None)] {
            for extra in 0u32..8 {
                let raw = p_bits | h_bits | (extra << 25);
                let literal = Preferences {
                    pointer,
                    hover,
                    extra_input: extra as u8,
                    ..Preferences::NONE
                };
                let vp = Viewport {
                    preferences: literal,
                    ..Viewport::default()
                };
                let answer = (
                    pointer,
                    hover,
                    vp.field("anyPointer").unwrap(),
                    vp.field("anyHover").unwrap(),
                );
                all.push((raw, literal, answer));
            }
        }
    }
    for (raw_a, lit_a, ans_a) in &all {
        let mut r = Runner::boot(
            plan.clone(),
            Deferred::default(),
            Kernel::with_monospace(),
            Viewport {
                preferences: *lit_a,
                ..Viewport::default()
            },
            "/",
        )
        .unwrap();
        for (raw_b, lit_b, ans_b) in &all {
            if ans_a == ans_b {
                assert_eq!(
                    Preferences::from_bits(*raw_a),
                    Preferences::from_bits(*raw_b)
                );
                assert_eq!(lit_a.bits(), lit_b.bits());
                assert!(
                    r.set_preferences(*lit_b).unwrap().is_none(),
                    "equal answers {raw_a:#x} -> {raw_b:#x} must not commit"
                );
                assert!(
                    r.set_preferences(Preferences::from_bits(*raw_b))
                        .unwrap()
                        .is_none(),
                    "equal answers {raw_a:#x} -> from_bits({raw_b:#x}) must not commit"
                );
            }
        }
    }

    // A real change commits once and updates both the text and resource record.
    let mut r = Runner::boot(
        plan,
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text(&r), "fine false hover");
    let mut next = r.viewport().preferences;
    next.extra_input = Preferences::EXTRA_COARSE;
    assert!(r.set_preferences(next).unwrap().is_some(), "commits once");
    assert_eq!(text(&r), "fine true hover");
    assert_eq!(
        r.resource("vp"),
        Some(&Value::record(vec![
            Value::str("fine"),
            Value::str("hover"),
            Value::list(vec![Value::str("coarse"), Value::str("fine")]),
            Value::str("hover"),
        ]))
    );
    // Same effective set again (even with redundant fine bit): no recommit.
    next.extra_input |= Preferences::EXTRA_FINE;
    assert!(r.set_preferences(next).unwrap().is_none());
    // With no `exactViewport` reader, changing `extra_input` commits nothing.
    let mut plain = Runner::boot(
        contract::compile("component App\n  view\n    text \"hi\"\n").unwrap(),
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert!(plain.set_preferences(next).unwrap().is_none());

    // A primary-only `exactViewport` reader keeps the current `extra_input` without
    // committing on secondary-only changes, while primary changes still commit once.
    let primary_only = contract::compile(concat!(
        "shape Media\n  prefersReducedMotion: bool\n  pointer: string\n",
        "component App\n  resource media = exactViewport() as shape Media\n  view\n",
        "    text media.pointer testId=\"out\"\n",
    ))
    .unwrap();
    let mut primary = Runner::boot(
        primary_only,
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert!(
        primary.set_preferences(next).unwrap().is_none(),
        "secondary-only extra_input change must not commit a primary-only reader"
    );
    assert_eq!(
        primary.viewport().field("anyPointer"),
        Some(Value::list(vec![Value::str("coarse"), Value::str("fine")]))
    );
    let mut to_coarse = next;
    to_coarse.pointer = Pointer::Coarse;
    assert!(primary.set_preferences(to_coarse).unwrap().is_some());
    assert_eq!(text(&primary), "coarse");

    // An `anyHover`-only reader skips secondary changes that leave `anyHover` unchanged
    // and commits once when `anyHover` actually changes.
    let hover_only = contract::compile(concat!(
        "shape HoverOnly\n  anyHover: string\n",
        "component App\n  resource vp = exactViewport() as shape HoverOnly\n  view\n",
        "    text vp.anyHover testId=\"out\"\n",
    ))
    .unwrap();
    let mut hover_reader = Runner::boot(
        hover_only,
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert!(
        hover_reader.set_preferences(next).unwrap().is_none(),
        "adding coarse on desktop leaves anyHover at hover"
    );
    assert_eq!(
        hover_reader.viewport().field("anyPointer"),
        Some(Value::list(vec![Value::str("coarse"), Value::str("fine")]))
    );
    let touch_only = Preferences {
        pointer: Pointer::Coarse,
        hover: Hover::None,
        ..Preferences::NONE
    };
    assert!(hover_reader.set_preferences(touch_only).unwrap().is_some());
    assert_eq!(text(&hover_reader), "none");
    let touch_with_hover = Preferences {
        extra_input: Preferences::EXTRA_HOVER,
        ..touch_only
    };
    assert!(hover_reader
        .set_preferences(touch_with_hover)
        .unwrap()
        .is_some());
    assert_eq!(text(&hover_reader), "hover");
}

#[test]
fn single_field_viewport_filter_covers_unrelated_mixed_gated_and_gone_readers() {
    let text = |r: &Runner<Deferred>| {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id("out")[0])
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text)
            .unwrap()
            .to_owned()
    };

    // 1. Unrelated record reader: keyboardHeight-only changes keep the updated
    // fact without committing, while changing viewport size still commits once.
    let unrelated = contract::compile(concat!(
        "shape V\n  width: number\n  height: number\n  prefersReducedMotion: bool\n",
        "component App\n  resource v = exactViewport() as shape V\n  view\n",
        "    text `${v.width}x${v.height}` testId=\"out\"\n",
    ))
    .unwrap();
    let mut runner = Runner::boot(
        unrelated,
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    let log_count = runner.journal().count();
    assert!(runner.set_keyboard_height(300.0).unwrap().is_none());
    assert_eq!(runner.journal().count(), log_count);
    assert_eq!(runner.viewport().keyboard_height, 300.0);
    assert!(runner
        .set_view(None, Some(0.0), None, None, None)
        .unwrap()
        .is_none());
    assert_eq!(runner.journal().count(), log_count);
    assert_eq!(runner.viewport().keyboard_height, 0.0);
    assert!(runner
        .set_view(Some((400.0, 844.0)), Some(250.0), None, None, None)
        .unwrap()
        .is_some());
    assert_eq!(runner.viewport().keyboard_height, 250.0);
    assert_eq!(text(&runner), "400x844");

    // 2. Mixed plan: only the reader declaring `keyboardHeight` is asked again.
    let mixed = contract::compile(concat!(
        "shape Size\n  width: number\n",
        "shape Kb\n  keyboardHeight: number\n",
        "component App\n",
        "  resource size = exactViewport() as shape Size\n",
        "  resource kb = exactViewport() as shape Kb\n",
        "  view\n",
        "    text `${size.width}:${kb.keyboardHeight}` testId=\"out\"\n",
    ))
    .unwrap();
    let mut runner = Runner::boot(
        mixed,
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    let before = runner.journal().count();
    assert!(runner.set_keyboard_height(280.0).unwrap().is_some());
    assert_eq!(text(&runner), "390:280");
    let added: Vec<&str> = runner.journal().skip(before).collect();
    assert!(
        added.iter().any(|l| l.contains("viewport (1 asked again)")),
        "only the keyboardHeight reader should be asked again: {added:?}"
    );
    assert!(runner.set_keyboard_height(280.0).unwrap().is_none());

    // 3. Gated (`when`) reader: closed gate skips commits for keyboardHeight,
    // fullscreen, and extra_input; opening the gate wakes with the updated facts.
    let gated = contract::compile(concat!(
        "shape Live\n  keyboardHeight: number\n  fullscreen: bool\n  anyPointer: string[]\n",
        "component App\n",
        "  state open = false\n",
        "  resource vp = exactViewport() when open as shape Live else empty(keyboardHeight=0, fullscreen=false, anyPointer=[])\n",
        "  action openGate\n    open = true\n",
        "  view\n",
        "    text `${vp.keyboardHeight}:${vp.fullscreen ? \"f\" : \"w\"}:${vp.anyPointer.includes(\"coarse\") ? \"c\" : \"n\"}` testId=\"out\"\n",
    ))
    .unwrap();
    let mut runner = Runner::boot(
        gated,
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    let before = runner.journal().count();
    assert!(runner.set_keyboard_height(260.0).unwrap().is_none());
    let prefs = exact_runner::Preferences {
        fullscreen: true,
        extra_input: exact_runner::Preferences::EXTRA_COARSE,
        ..runner.viewport().preferences
    };
    assert!(runner.set_preferences(prefs).unwrap().is_none());
    assert_eq!(runner.journal().count(), before);
    assert_eq!(runner.viewport().keyboard_height, 260.0);
    assert!(runner.viewport().preferences.fullscreen);
    runner.act("openGate", vec![]).unwrap();
    assert_eq!(text(&runner), "260:f:c");
    assert!(runner.set_keyboard_height(120.0).unwrap().is_some());
    assert_eq!(text(&runner), "120:f:c");

    // 4. Gone (unmounted `if` branch) instance-owned reader: unmounting marks the
    // instance row gone and skips commits for all filtered fields, and remounting
    // observes the latest stored viewport facts.
    let unmounted = contract::compile(concat!(
        "shape Live\n  keyboardHeight: number\n  fullscreen: bool\n  anyPointer: string[]\n",
        "component App\n",
        "  state shown = true\n",
        "  action hide\n    shown = false\n",
        "  action show\n    shown = true\n",
        "  view\n",
        "    column\n",
        "      if shown\n        Reader()\n      else\n        text \"off\" testId=\"out\"\n",
        "component Reader\n",
        "  resource vp = exactViewport() when true as shape Live else empty(keyboardHeight=0, fullscreen=false, anyPointer=[])\n",
        "  view\n",
        "    text `${vp.keyboardHeight}:${vp.fullscreen ? \"f\" : \"w\"}:${vp.anyPointer.includes(\"coarse\") ? \"c\" : \"n\"}` testId=\"out\"\n",
    ))
    .unwrap();
    let mut runner = Runner::boot(
        unmounted,
        Deferred::default(),
        Kernel::with_monospace(),
        Viewport::default(),
        "/",
    )
    .unwrap();
    assert!(runner.set_keyboard_height(200.0).unwrap().is_some());
    assert_eq!(text(&runner), "200:w:n");
    runner.act("hide", vec![]).unwrap();
    assert_eq!(text(&runner), "off");
    let before = runner.journal().count();
    assert!(runner.set_keyboard_height(320.0).unwrap().is_none());
    let prefs = exact_runner::Preferences {
        fullscreen: true,
        extra_input: exact_runner::Preferences::EXTRA_COARSE,
        ..runner.viewport().preferences
    };
    assert!(runner.set_preferences(prefs).unwrap().is_none());
    assert_eq!(runner.journal().count(), before);
    runner.act("show", vec![]).unwrap();
    assert_eq!(text(&runner), "320:f:c");
    assert!(runner.set_keyboard_height(0.0).unwrap().is_some());
    assert_eq!(text(&runner), "0:f:c");
}
