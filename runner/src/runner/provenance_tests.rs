use crate::request::{Request, Response};
use crate::{Answer, CallOrigin, DataError, DataSource, Outcome, Runner, Store, Value};
use exact_kernel::Kernel;

/// Every send answers later.
struct Later;

impl DataSource for Later {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        unreachable!("answers through answer")
    }

    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Ok(Answer::Later(Request::native(b"{}".to_vec())))
    }

    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        Ok(Answer::Now(Value::Number(0.0)))
    }
}

#[test]
fn a_module_less_session_forgets_the_origin_of_a_request_that_landed() {
    let source = "component App\n  mutation m as shape number\n  action go\n    send m = save(1)\n  view\n    text \"x\"\n";
    let plan = contract::compile(source).unwrap();
    let mut r = Runner::boot(
        plan,
        Later,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.take_requests();
    r.act_from(CallOrigin::Tool, "go", vec![]).unwrap();
    let sent = r.take_requests();
    assert_eq!(sent.len(), 1);
    assert_eq!(r.origins.tables.tickets().len(), 1);
    let ok = Outcome::Response(Response {
        status: 200,
        headers: Vec::new(),
        body: b"{}".to_vec(),
    });
    r.fulfill(sent[0].ticket, ok).unwrap();
    assert!(r.origins.tables.tickets().is_empty());
}

#[test]
fn a_press_only_marks_the_native_request_of_its_mutation() {
    let source = "component App\n  resource mounted = load() as shape number\n  mutation m as shape number\n  action paste\n    send m = save(1)\n  view\n    text \"x\"\n";
    let plan = contract::compile(source).unwrap();
    let mut r = Runner::boot(
        plan,
        Later,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mount = r.take_requests().remove(0);
    r.as_person(|r| {
        r.note_input(&crate::Event::Press);
        r.act_named("paste", vec![])
    })
    .unwrap();
    let press = r.take_requests().remove(0);
    assert_eq!(press.request.mutation_ticket, Some(press.ticket));
    assert!(r.ticket_cause(press.ticket).input_started());
    assert!(mount.request.mutation_ticket.is_none());
    assert!(!r.ticket_cause(mount.ticket).input_started());
    for origin in [CallOrigin::App, CallOrigin::Tool, CallOrigin::Wake] {
        r.act_from(origin, "paste", vec![]).unwrap();
        let request = r.take_requests().remove(0);
        assert!(!r.ticket_cause(request.ticket).input_started());
    }
}

/// LLP 1133.023 D7a: the device's re-ask of a resource an invocation
/// asked carries that invocation's cause, but is not its work.
#[test]
fn a_device_reask_keeps_the_invocation_s_cause_and_is_not_its_work() {
    let source = "component App\n  state k = 0\n  resource v = load(k) as shape number\n  action go\n    k = 1\n  view\n    text \"x\"\n";
    let plan = contract::compile(source).unwrap();
    let mut r = Runner::boot(
        plan,
        Later,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let ok = || {
        Outcome::Response(Response {
            status: 200,
            headers: Vec::new(),
            body: b"{}".to_vec(),
        })
    };
    let boot = r.take_requests();
    r.fulfill(boot[0].ticket, ok()).unwrap();
    let tool = super::Cause::call(false, 7);
    r.as_cause(tool, |r| r.act_named("go", vec![])).unwrap();
    let asked = r.take_requests();
    assert_eq!(r.ticket_id(asked[0].ticket), 7, "the call's own ask");
    r.fulfill(asked[0].ticket, ok()).unwrap();
    r.reasking(|r| r.commit_again(vec![0], "changed")).unwrap();
    let again = r.take_requests();
    let cause = r.ticket_cause(again[0].ticket);
    assert_eq!((cause.origin, cause.id), (CallOrigin::Tool, 7));
    assert!(!r.invocation_owns(7), "a re-ask is no invocation's work");
}

fn runner_holding_modules() -> Runner<()> {
    let path = std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../apps/module-fixture/app.contract"
    ));
    let source = "use requestReview from \"@exact/store-review\"\ncomponent App\n  action ask\n    requestReview()\n  view\n    text \"Review\"\n";
    let plan = contract::compile_path_source(path, source).unwrap();
    let mut r = Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
    r.set_module_target("ios");
    r.hold_modules();
    r
}

#[test]
fn waiting_module_statements_are_dropped_on_poison() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let mut r = runner_holding_modules();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    r.native_slot().host(Some(Arc::new(move |_, _| {
        seen.fetch_add(1, Ordering::Relaxed);
    })));
    r.act("ask", vec![]).unwrap();
    assert!(r.holds_replacement());

    r.poison();
    assert!(!r.holds_replacement());
    r.bind_extensions(&["store-review"], &[]);
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn waiting_module_statements_belong_to_their_invocation() {
    let mut r = runner_holding_modules();
    for id in [7, 8] {
        r.as_cause(super::Cause::call(true, id), |r| r.act_named("ask", vec![]))
            .unwrap();
        assert!(r.invocation_owns(id));
    }

    r.drop_statements_of(7);
    assert!(!r.invocation_owns(7));
    assert!(r.invocation_owns(8));
    r.drop_statements_of(8);
    assert!(!r.holds_replacement());
}
