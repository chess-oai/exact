//! Input evidence with kinds and a 5 s window (LLP 1133.002 D14, LLP 1133.023 D7a).

use super::super::modules::ListedKinds;
use super::super::Target;
use super::{CallOrigin, Cause, Causes, Evidence, ORIGINS};
use crate::device::Input;
use crate::{
    Answer, DataError, DataSource, Dispatch, Event, KeyModifiers, KeyboardEvent, Outcome,
    PointerEvent, Reply, Request, Response, Runner, Store, Value, Work,
};
use exact_kernel::Kernel;
use exact_plan::{builder::PlanBuilder, Plan, SourcesId};
use serde_json::{json, Value as Json};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

const W: u8 = Input::Window.bit();
const S: u8 = Input::Shortcut.bit();
const P: u8 = Input::Pointer.bit();
const TIMED: u8 = S | P;

struct Plain;

impl DataSource for Plain {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::Number(1.0))
    }

    fn answer(&mut self, _: &mut Store, source: &str, _: &[Value]) -> Result<Answer, DataError> {
        if source == "step" || source == "load" {
            return Ok(Answer::Later(Request::native(b"{}".to_vec())));
        }
        Ok(Answer::Now(Value::str("ok")))
    }

    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        Ok(Answer::Now(Value::Number(1.0)))
    }
}

fn bare_runner() -> Runner<Plain> {
    let plan = contract::compile("component App\n  view\n    text \"x\"\n").unwrap();
    Runner::boot(
        plan,
        Plain,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn evidence_of(kinds: u8, at_ms: f64) -> Option<Evidence> {
    if kinds == 0 {
        return None;
    }
    let at_ms = (kinds & TIMED != 0).then_some(at_ms);
    Some(Evidence { kinds, at_ms })
}

fn cause_with_mask(mask: u8, input: Option<Evidence>) -> Cause {
    assert!(mask != 0 && mask < (1 << ORIGINS.len()));
    let causes = Causes(mask);
    let origin = ORIGINS
        .into_iter()
        .find(|o| causes.has(*o))
        .expect("non-empty cause mask");
    Cause {
        causes,
        input,
        ..Cause::raised(origin)
    }
}

/// Independent pure oracle written straight from LLP 1133.002 D14 and LLP 1133.023 D7a.
fn rule_current(has_window: bool, has_shortcut: bool, has_pointer: bool, age: f64) -> bool {
    let any = has_window || has_shortcut || has_pointer;
    if !any {
        return false;
    }
    let timed = has_shortcut || has_pointer;
    if timed {
        age.is_finite() && (0.0..5_000.0).contains(&age)
    } else {
        true
    }
}

#[allow(clippy::too_many_arguments)]
fn rule_admits(
    has_window: bool,
    has_shortcut: bool,
    has_pointer: bool,
    lists_window: bool,
    lists_shortcut: bool,
    lists_pointer: bool,
    has_wake: bool,
    has_tool: bool,
    has_action: bool,
    age: f64,
    hidden: bool,
) -> bool {
    if !rule_current(has_window, has_shortcut, has_pointer, age) {
        return false;
    }
    if has_window && !lists_window {
        return false;
    }
    if has_shortcut && !lists_shortcut {
        return false;
    }
    if has_pointer && !lists_pointer {
        return false;
    }
    if has_wake || has_tool || has_action {
        return false;
    }
    if has_window && hidden {
        return false;
    }
    true
}

fn rule_join(a_kinds: u8, a_at: f64, b_kinds: u8, b_at: f64) -> Option<(u8, Option<f64>)> {
    if a_kinds == 0 || b_kinds == 0 {
        return None;
    }
    let kinds = a_kinds | b_kinds;
    let a_timed = (a_kinds & TIMED != 0).then_some(a_at);
    let b_timed = (b_kinds & TIMED != 0).then_some(b_at);
    let at_ms = match (a_timed, b_timed) {
        (None, None) => None,
        (Some(t), None) | (None, Some(t)) => Some(t),
        (Some(x), Some(y)) => {
            if x.is_finite() && y.is_finite() {
                Some(if x <= y { x } else { y })
            } else if super::key_ms(x) == super::key_ms(y) {
                Some(x)
            } else {
                Some(f64::NAN)
            }
        }
    };
    Some((kinds, at_ms))
}

/// Table 1: every evidence subset (8) × listed subset (7) × non-empty cause mask (31)
/// × age in {-1, 0, 4_999, 5_000} × page hidden (2), plus non-finite times and the join
/// and scheduled tables, each checked against a pure oracle written from the rule.
#[test]
fn enumerated_evidence_admission_and_join_tables_match_oracle() {
    let r = bare_runner();
    let at = 1_000.0;
    let ages = [-1.0, 0.0, 4_999.0, 5_000.0];
    let mut cells = 0usize;

    for ev_bits in 0u8..8 {
        let (hw, hs, hp) = (ev_bits & W != 0, ev_bits & S != 0, ev_bits & P != 0);
        let ev = evidence_of(ev_bits, at);

        for age in ages {
            let now = at + age;
            let expected_current = rule_current(hw, hs, hp, age);
            let sample = cause_with_mask(Causes::bit(CallOrigin::App), ev);
            assert_eq!(
                sample.input_current(now),
                expected_current,
                "input_current ev={ev_bits} age={age}"
            );
        }
        // Non-finite clock or timestamp must refuse timed evidence and never panic.
        for bad_now in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let sample = cause_with_mask(Causes::bit(CallOrigin::App), ev);
            let expected = ev_bits == W;
            assert_eq!(sample.input_current(bad_now), expected);
            assert_eq!(
                sample.admits_input(ListedKinds::from_bits(W | S | P), bad_now, false),
                expected
            );
        }
        if ev_bits & TIMED != 0 {
            for bad_at in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                let bad_ev = evidence_of(ev_bits, bad_at);
                let sample = cause_with_mask(Causes::bit(CallOrigin::Device), bad_ev);
                assert!(!sample.input_current(1_000.0));
                assert!(!sample.admits_input(ListedKinds::from_bits(W | S | P), 1_000.0, false));
            }
        }

        for listed_bits in 1u8..8 {
            let listed = ListedKinds::from_bits(listed_bits);
            let (lw, ls, lp) = (
                listed_bits & W != 0,
                listed_bits & S != 0,
                listed_bits & P != 0,
            );
            for cause_mask in 1u8..(1 << ORIGINS.len()) {
                let c = cause_with_mask(cause_mask, ev);
                let has_wake = c.causes().has(CallOrigin::Wake);
                let has_tool = c.causes().has(CallOrigin::Tool);
                let has_action = c.causes().has(CallOrigin::Action);
                let sched = c.scheduled();
                let expected_sched = (ev_bits == W).then(Evidence::window);
                assert_eq!(sched.input, expected_sched, "scheduled ev={ev_bits}");
                assert_eq!(sched.scheduled(), sched, "scheduled is idempotent");

                for age in ages {
                    let now = at + age;
                    for hidden in [false, true] {
                        let expected = rule_admits(
                            hw, hs, hp, lw, ls, lp, has_wake, has_tool, has_action, age, hidden,
                        );
                        let got = c.admits_input(listed, now, hidden);
                        assert_eq!(
                            got, expected,
                            "ev={ev_bits} listed={listed_bits} causes={cause_mask} age={age} hidden={hidden}"
                        );
                        // Scheduling must never grant authority the arming commit lacked.
                        if sched.admits_input(listed, now, hidden) {
                            assert!(
                                got,
                                "scheduled escalated authority: ev={ev_bits} listed={listed_bits} causes={cause_mask} age={age} hidden={hidden}"
                            );
                        }
                        cells += 1;
                    }
                }
            }
        }
    }
    assert_eq!(cells, 8 * 7 * 31 * 4 * 2);

    // Join table over all 8 × 8 evidence subsets × timestamp orderings × representative causes.
    let time_pairs = [
        (100.0, 200.0),
        (200.0, 100.0),
        (100.0, 100.0),
        (0.0, -0.0),
        (f64::NAN, 100.0),
        (100.0, f64::NAN),
        (f64::INFINITY, 100.0),
        (f64::INFINITY, f64::INFINITY),
    ];
    let bases = [
        Cause::person(),
        Cause::device(),
        Cause::call(false, 1),
        Cause::wake(1),
        Cause::background_action(1),
    ];
    let mut joins = 0usize;
    for a_bits in 0u8..8 {
        for b_bits in 0u8..8 {
            for (ta, tb) in time_pairs {
                let ea = evidence_of(a_bits, ta);
                let eb = evidence_of(b_bits, tb);
                let expected =
                    rule_join(a_bits, ta, b_bits, tb).map(|(k, t)| Evidence { kinds: k, at_ms: t });
                for &ba in &bases {
                    for &bb in &bases {
                        let ca = Cause { input: ea, ..ba };
                        let cb = Cause { input: eb, ..bb };
                        let jab = r.join_causes(ca, cb);
                        let jba = r.join_causes(cb, ca);
                        assert_eq!(
                            jab.input, expected,
                            "join a=({a_bits},{ta}) b=({b_bits},{tb})"
                        );
                        assert_eq!(jab.input, jba.input, "evidence join is commutative");
                        assert_eq!(
                            jab.scheduled().input,
                            r.join_causes(ca.scheduled(), cb.scheduled()).input,
                            "scheduled commutes with join: a={a_bits} b={b_bits}"
                        );
                        joins += 1;
                    }
                }
            }
        }
    }
    assert_eq!(joins, 8 * 8 * time_pairs.len() * bases.len() * bases.len());

    // Associativity and idempotence over finite timestamps.
    for a_bits in 0u8..8 {
        let ca = Cause {
            input: evidence_of(a_bits, 300.0),
            ..Cause::person()
        };
        assert_eq!(r.join_causes(ca, ca).input, ca.input, "idempotent");
        for b_bits in 0u8..8 {
            let cb = Cause {
                input: evidence_of(b_bits, 100.0),
                ..Cause::device()
            };
            for c_bits in 0u8..8 {
                let cc = Cause {
                    input: evidence_of(c_bits, 200.0),
                    ..Cause::person()
                };
                let lhs = r.join_causes(r.join_causes(ca, cb), cc);
                let rhs = r.join_causes(ca, r.join_causes(cb, cc));
                assert_eq!(
                    lhs.input, rhs.input,
                    "associative {a_bits}/{b_bits}/{c_bits}"
                );
            }
        }
    }

    // End-to-end `decide_listed` table over all 7 listed subsets × all 8 evidence subsets ×
    // representative causes × age in {-1, 0, 4_999, 5_000} × hidden in {false, true}.
    let decide_src = "component App\n  mutation out as shape string\n  action run\n    send out = get()\n  view\n    text \"x\"\n";
    let decide_base = contract::compile(decide_src).unwrap();
    let words = ["window", "shortcut", "pointer"];
    let rep_causes = [
        Cause::person(),
        Cause::device(),
        r.join_causes(Cause::person(), Cause::device()),
        Cause::call(false, 1),
        Cause::wake(1),
        Cause::background_action(1),
    ];
    let mut runner_cells = 0usize;
    for listed_bits in 1u8..8 {
        let ks: Vec<_> = (0..3)
            .filter_map(|i| (listed_bits & (1 << i) != 0).then_some(words[i]))
            .collect();
        let sub = json!({"origin": {"input": ks}, "from": "get"}).to_string();
        let mut runner = Runner::boot(
            with_listed_module(&decide_base, "get", true, &sub),
            Plain,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let calls = attach_counter(&runner);
        runner.bind_extensions(&["listed"], &[]);
        let (lw, ls, lp) = (
            listed_bits & W != 0,
            listed_bits & S != 0,
            listed_bits & P != 0,
        );
        for ev_bits in 0u8..8 {
            let (hw, hs, hp) = (ev_bits & W != 0, ev_bits & S != 0, ev_bits & P != 0);
            let ev = evidence_of(ev_bits, at);
            for &base in &rep_causes {
                let c = Cause { input: ev, ..base };
                let has_wake = c.causes().has(CallOrigin::Wake);
                let has_tool = c.causes().has(CallOrigin::Tool);
                let has_action = c.causes().has(CallOrigin::Action);
                for age in ages {
                    runner.now_ms = at + age;
                    for hidden in [false, true] {
                        runner.page.hidden = hidden;
                        *calls.lock().unwrap() = 0;
                        let expected = rule_admits(
                            hw, hs, hp, lw, ls, lp, has_wake, has_tool, has_action, age, hidden,
                        );
                        runner.as_cause(c, |r| r.act_named("run", vec![]).unwrap());
                        pump_all(&mut runner);
                        assert_eq!(
                            *calls.lock().unwrap(),
                            usize::from(expected),
                            "decide_listed ev={ev_bits} listed={listed_bits} base={base:?} age={age} hidden={hidden}"
                        );
                        runner_cells += 1;
                    }
                }
            }
        }
    }
    assert_eq!(runner_cells, 7 * 8 * rep_causes.len() * 4 * 2);
}

/// Mirror of `origin/main`'s `Cause` where `input` was a plain `bool`.
#[derive(Clone, Copy, Debug)]
struct MainCause {
    origin: CallOrigin,
    id: u64,
    causes: Causes,
    call: bool,
    background_action: bool,
    owner: u64,
    data: bool,
    input: bool,
    independent: bool,
}

impl PartialEq for MainCause {
    fn eq(&self, other: &Self) -> bool {
        (
            self.origin,
            self.id,
            self.causes,
            self.call,
            self.background_action,
            self.owner,
            self.data,
            self.input,
        ) == (
            other.origin,
            other.id,
            other.causes,
            other.call,
            other.background_action,
            other.owner,
            other.data,
            other.input,
        )
    }
}

impl MainCause {
    fn from_actual(c: Cause) -> Self {
        let input = match c.input {
            None => false,
            Some(e) => {
                assert_eq!(e, Evidence::window(), "expected window-only evidence");
                true
            }
        };
        MainCause {
            origin: c.origin,
            id: c.id,
            causes: c.causes,
            call: c.call,
            background_action: c.background_action,
            owner: c.owner,
            data: c.data,
            input,
            independent: c.independent,
        }
    }

    fn only(self, origin: CallOrigin) -> bool {
        self.causes == Causes(Causes::bit(origin))
    }

    fn input_started(self) -> bool {
        self.input && self.only(CallOrigin::App)
    }

    fn admits_listed(self, kinds: ListedKinds, hidden: bool) -> bool {
        let allowed = Causes::bit(CallOrigin::App) | Causes::bit(CallOrigin::Device);
        self.input && kinds.window() && !hidden && self.causes.0 & !allowed == 0
    }

    fn ordinary_app(self) -> bool {
        MainCause {
            input: false,
            ..self
        } == MainCause::from_actual(Cause::person())
    }

    fn with_input_from(self, ticket: MainCause) -> MainCause {
        MainCause {
            input: ticket.input_started(),
            ..self
        }
    }

    fn join(self, other: MainCause, r: &Runner<Plain>) -> MainCause {
        let grants = |c: MainCause| matches!(c.origin, CallOrigin::App | CallOrigin::Action);
        let persons = |c: MainCause| match c.origin {
            CallOrigin::App => true,
            CallOrigin::Action => r.invocation_live(c.id),
            _ => false,
        };
        let rank = |c: MainCause| (c.origin, !grants(c) || persons(c));
        let least = if rank(other) < rank(self) {
            other
        } else {
            self
        };
        MainCause {
            causes: self.causes.union(other.causes),
            call: self.call || other.call,
            background_action: self.background_action || other.background_action,
            data: self.data || other.data,
            input: self.input && other.input,
            independent: self.independent && other.independent,
            owner: if self.owner == other.owner {
                self.owner
            } else {
                0
            },
            ..least
        }
    }
}

fn assert_matches_main(actual: Cause, expected: MainCause, label: &str) {
    let converted = MainCause::from_actual(actual);
    assert_eq!(converted, expected, "{label}: authority");
    assert_eq!(
        actual.independent(),
        expected.independent,
        "{label}: lineage"
    );
    assert_eq!(
        actual.input_started(),
        expected.input_started(),
        "{label}: input_started"
    );
    assert_eq!(
        actual.ordinary_app(),
        expected.ordinary_app(),
        "{label}: ordinary_app"
    );
    assert_eq!(actual.is_call(), expected.call, "{label}: is_call");
    assert_eq!(actual.is_data(), expected.data, "{label}: is_data");
    assert_eq!(actual.owner(), expected.owner, "{label}: owner");
    assert_eq!(actual.invocation(), expected.id, "{label}: invocation");
    assert_eq!(actual.causes(), expected.causes, "{label}: causes");
    for o in ORIGINS {
        assert_eq!(actual.only(o), expected.only(o), "{label}: only({o:?})");
    }
}

/// Property 2: over every Cause constructor and operation, window-only evidence
/// gives `origin/main`'s exact answer.
#[test]
fn window_only_evidence_matches_origin_main_over_every_cause_operation() {
    let mut r = bare_runner();
    let mut base_causes = vec![
        Cause::person(),
        Cause::boot(),
        Cause::person_act(),
        Cause::device(),
        Cause::none(),
        Cause::wake(1),
        Cause::background_action(2),
        Cause::call(false, 3),
        Cause::call(true, 4),
        Cause::control(5, true),
        Cause::control(6, false),
        Cause::remote_control(),
        Cause::model_tool(),
        r.as_person(|r| r.data_cause()),
    ];
    for origin in ORIGINS {
        base_causes.push(Cause::wake_event(origin, 7));
        base_causes.push(Cause::of_origin(origin));
        base_causes.push(Cause::raised(origin));
    }
    for mask in 1u8..(1 << ORIGINS.len()) {
        base_causes.push(Cause::marked(Causes(mask)));
    }

    let mut pairs: Vec<(Cause, MainCause)> = Vec::new();
    for base in base_causes {
        assert_eq!(base.input, None, "constructors start with no input");
        let m0 = MainCause::from_actual(base);
        pairs.push((base, m0));
        let with_win = Cause {
            input: Some(Evidence::window()),
            ..base
        };
        let m1 = MainCause { input: true, ..m0 };
        pairs.push((with_win, m1));
    }

    for (i, &(c, m)) in pairs.iter().enumerate() {
        assert_matches_main(c, m, &format!("base[{i}]"));
        assert_matches_main(
            c.untraced(),
            MainCause {
                independent: false,
                ..m
            },
            "untraced",
        );
        assert_matches_main(c.unowned(), MainCause { owner: 0, ..m }, "unowned");
        assert_matches_main(c.owned_by(9), MainCause { owner: 9, ..m }, "owned_by");
        assert_matches_main(
            c.fresh(11),
            MainCause {
                id: 11,
                owner: 11,
                ..m
            },
            "fresh",
        );
        assert_matches_main(
            c.without_invocation(),
            MainCause {
                id: 0,
                owner: 0,
                ..m
            },
            "without_invocation",
        );
        // Scheduled work keeps window evidence identically to origin/main.
        assert_matches_main(c.scheduled(), m, "scheduled");

        // `input_current` and `admits_input` ignore clock age for window-only evidence.
        for now in [-1.0, 0.0, 4_999.0, 5_000.0, 1_000_000.0] {
            assert_eq!(
                c.input_current(now),
                m.input,
                "input_current[{i}] now={now}"
            );
            for bits in 1u8..8 {
                let kinds = ListedKinds::from_bits(bits);
                for hidden in [false, true] {
                    assert_eq!(
                        c.admits_input(kinds, now, hidden),
                        m.admits_listed(kinds, hidden),
                        "admits[{i}] bits={bits} now={now} hidden={hidden}"
                    );
                }
            }
        }

        // `cause_for` clears input on resources and preserves it on mutations.
        let res_c = r.as_cause(c, |r| r.cause_for(Target::Resource(0)));
        assert_matches_main(
            res_c,
            MainCause { input: false, ..m },
            "cause_for(Resource)",
        );
        let mut_c = r.as_cause(c, |r| r.cause_for(Target::Mutation(0)));
        assert_matches_main(mut_c, m, "cause_for(Mutation)");
    }

    // Binary operations over a representative slice covering every distinct origin/flag/input shape.
    let subset: Vec<(Cause, MainCause)> = pairs.iter().take(28).copied().collect();
    for &(ca, ma) in &subset {
        for &(cb, mb) in &subset {
            assert_eq!(ca == cb, ma == mb, "PartialEq");
            assert_matches_main(
                ca.lineage_with(cb),
                MainCause {
                    independent: ma.independent && mb.independent,
                    ..ma
                },
                "lineage_with",
            );
            assert_matches_main(
                ca.with_input_from(cb),
                ma.with_input_from(mb),
                "with_input_from",
            );
            assert_matches_main(r.join_causes(ca, cb), ma.join(mb, &r), "join_causes");
        }
    }

    // `note_input` across events and differing clock times produces identical window Causes.
    let key = |k: &str| Event::Key(KeyboardEvent::chord(k));
    let pointer = |ty: &str| PointerEvent {
        offset_x: 0.0,
        offset_y: 0.0,
        button: 0.0,
        buttons: 1.0,
        pressure: 0.5,
        pointer_type: ty.into(),
        pointer_id: 1.0,
        client_x: 0.0,
        client_y: 0.0,
        held: KeyModifiers::default(),
        is_primary: true,
    };
    let events = [
        (Event::Press, true),
        (Event::Dblclick, true),
        (Event::Submit, true),
        (Event::Contextmenu, true),
        (key("Enter"), true),
        (key("Escape"), false),
        (Event::Pointerdown(pointer("mouse")), true),
        (Event::Pointerdown(pointer("touch")), false),
        (Event::Pointerup(pointer("touch")), true),
        (Event::Pointerup(pointer("mouse")), false),
        (Event::Input("a".into()), false),
        (Event::Change("a".into()), false),
        (Event::Load(None), false),
        (Event::Message("hi".into()), false),
    ];
    for (ev, expects_input) in events {
        r.now_ms = 10.0;
        let c1 = r.as_person(|r| {
            r.note_input(&ev);
            r.cause()
        });
        r.now_ms = 50_000.0;
        let c2 = r.as_person(|r| {
            r.note_input(&ev);
            r.cause()
        });
        assert_eq!(c1, c2, "window evidence carries no timestamp: {ev:?}");
        assert_eq!(c1.input_started(), expects_input, "{ev:?}");
        assert_eq!(c1.input, expects_input.then(Evidence::window), "{ev:?}");
    }
}

fn outcome_json(dispatch: Dispatch) -> Json {
    let settled = match dispatch {
        Dispatch::Run(Work::Now(work)) => work(),
        Dispatch::Run(Work::Later(work)) => {
            let slot = Arc::new(Mutex::new(None));
            let out = slot.clone();
            work(Reply::new(move |o| *out.lock().unwrap() = Some(o)));
            let answer = slot.lock().unwrap().take().expect("settled");
            answer
        }
        _ => panic!("expected module dispatch"),
    };
    let Outcome::Response(resp) = settled else {
        panic!("expected response: {settled:?}");
    };
    serde_json::from_slice(&resp.body).unwrap()
}

fn ok_response(value: &Json) -> Outcome {
    Outcome::Response(Response {
        status: 200,
        headers: Vec::new(),
        body: serde_json::to_vec(value).unwrap(),
    })
}

fn src_id(plan: &Plan, name: &str) -> SourcesId {
    SourcesId(
        plan.sources
            .iter()
            .position(|s| plan.str(s.name) == name)
            .unwrap() as u32,
    )
}

fn attach_counter(r: &Runner<Plain>) -> Arc<Mutex<usize>> {
    let calls: Arc<Mutex<usize>> = Default::default();
    let seen = calls.clone();
    r.native_slot()
        .host(Some(Arc::new(move |body, reply: Reply| {
            let v: Json = serde_json::from_slice(&body).unwrap();
            if v["send"].is_string() || v["source"].is_string() {
                *seen.lock().unwrap() += 1;
            }
            reply.send(ok_response(&json!("provider")));
        })));
    calls
}

fn pump_all(r: &mut Runner<Plain>) -> Vec<Json> {
    let mut answers = Vec::new();
    for out in r.take_requests() {
        let body = if out.target == "prep" {
            json!(1)
        } else {
            outcome_json(r.native_work(&out.request))
        };
        let _ = r.fulfill(out.ticket, ok_response(&body));
        answers.push(body);
    }
    answers
}

fn mut_failure<'a>(r: &'a Runner<Plain>, name: &str) -> Option<&'a crate::failure::Failure> {
    let idx = r
        .plan
        .mutations
        .iter()
        .position(|m| r.plan.str(m.name) == name)
        .unwrap();
    r.failed_mut[idx].as_ref()
}

fn with_listed_module(base: &Plan, name: &str, send: bool, sub: &str) -> Plan {
    let mut b = PlanBuilder::from_plan(base.clone());
    b.module(
        src_id(base, name),
        ("listed", "@fixture/listed"),
        name,
        send,
        false,
        "never",
        "",
        sub,
    );
    b.finish().unwrap()
}

/// Test 3: timed input evidence (`shortcut`, `pointer`) stands for `0 <= age < 5_000`,
/// works while the page is hidden, expires in flight and across `then`/queues, and is
/// dropped by tasks, boot timers, sequences, resource asks, world posts, and scalar `"input"`.
#[test]
fn timed_input_evidence_expires_and_survives_only_the_work_that_carries_it() {
    let listed_all = r#"{"origin":{"input":["window","shortcut","pointer"]},"from":"get"}"#;
    let listed_win = r#"{"origin":{"input":["window"]},"from":"winOnly"}"#;
    let scalar_input = r#"{"origin":"input"}"#;

    // 1. Direct send across ages {-1, 0, 4_999, 5_000}, hidden page, wrong listed kinds,
    //    scalar `"origin": "input"`, in-flight expiry (seek and live clock), and `then`.
    let main_src = r#"component App
  state armed = false
  state armedMixed = false
  state open = false
  resource r = get() when open as shape string else empty()
  mutation out as shape string
  mutation winOut as shape string
  mutation clipOut as shape string
  mutation prep as shape number then follow
  mutation q as shape string queue
  action direct
    send out = get()
  action tryWin
    send winOut = winOnly()
  action tryClip
    send clipOut = clip()
  action tryAll
    send out = get()
    send winOut = winOnly()
    send clipOut = clip()
  action startThen
    send prep = step()
  action follow
    send out = get()
  action enqueue
    send q = get()
  action armTask
    armed = true
  action armMixed
    armedMixed = true
  action openRes
    open = true
  action postWorld
    postMessage("ping", "world")
  action heard(msg: string)
    send out = get()
  task delayed when armed
    after(1, direct)
  task delayedMixed when armedMixed
    after(1, tryAll)
  view
    column
      button press=armTask testId="arm"
        text "arm"
      canvas surface=world() width=50 height=50 message=heard testId="world"
"#;
    let base = contract::compile(main_src).unwrap();
    let mut b = PlanBuilder::from_plan(base.clone());
    b.module(
        src_id(&base, "get"),
        ("listed", "@fixture/listed"),
        "get",
        true,
        false,
        "never",
        "",
        listed_all,
    );
    b.module(
        src_id(&base, "winOnly"),
        ("winpkg", "@fixture/winpkg"),
        "winOnly",
        true,
        false,
        "never",
        "",
        listed_win,
    );
    b.module(
        src_id(&base, "clip"),
        ("clippkg", "@fixture/clippkg"),
        "clip",
        true,
        false,
        "never",
        "",
        scalar_input,
    );
    let plan = b.finish().unwrap();

    for kind in [Input::Shortcut, Input::Pointer] {
        let mut r = Runner::boot(
            plan.clone(),
            Plain,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let calls = attach_counter(&r);
        r.bind_extensions(&["listed", "winpkg", "clippkg"], &[]);

        // Direct send at exact age boundaries on a hidden page: -1 refused, 0 & 4_999 admitted,
        // 5_000 refused.
        let at = 1_000.0;
        let ev = Cause::device().heard(kind.bit(), at);
        for (age, hidden, should_admit) in [
            (-1.0, false, false),
            (0.0, true, true),
            (4_999.0, true, true),
            (5_000.0, false, false),
        ] {
            r.page.hidden = hidden;
            r.now_ms = at + age;
            *calls.lock().unwrap() = 0;
            r.as_cause(ev, |r| r.act_named("direct", vec![]).unwrap());
            pump_all(&mut r);
            assert_eq!(
                *calls.lock().unwrap(),
                usize::from(should_admit),
                "{kind:?} age={age} hidden={hidden}"
            );
        }

        // Wrong listed kind (`["window"]`) and scalar `"origin": "input"` refuse timed evidence
        // even at age 0 on a visible page, whether the cause is device-origin, app-only, or
        // joined `window | kind` on an app cause.
        r.page.hidden = false;
        r.now_ms = at;
        let win_app = r.as_person(|r| {
            r.note_input(&Event::Press);
            r.cause()
        });
        let person_ev = Cause::person().heard(kind.bit(), at);
        let mixed_app = r.join_causes(win_app, person_ev);
        for (label, cause) in [
            ("device timed", ev),
            ("person timed", person_ev),
            ("person window|timed", mixed_app),
        ] {
            *calls.lock().unwrap() = 0;
            r.journal.clear();
            r.failed_mut.fill(None);
            r.as_cause(cause, |r| r.act_named("tryWin", vec![]).unwrap());
            r.as_cause(cause, |r| r.act_named("tryClip", vec![]).unwrap());
            assert!(pump_all(&mut r).is_empty(), "{kind:?} {label}");
            assert_eq!(
                *calls.lock().unwrap(),
                0,
                "{kind:?} {label} must not admit window-only or scalar input"
            );
            assert!(
                r.journal
                    .iter()
                    .any(|l| l.contains("winpkg.winOnly: refused, person-required")),
                "{kind:?} {label} winOnly refused person-required: {:?}",
                r.journal
            );
            assert!(
                r.journal
                    .iter()
                    .any(|l| l.contains("clippkg.clip: refused, person-required")),
                "{kind:?} {label} scalar clip refused person-required: {:?}",
                r.journal
            );
            for m in ["winOut", "clipOut"] {
                let fail = mut_failure(&r, m).expect("refusal recorded as mutation failure");
                assert_eq!(fail.reason(), "NotAllowedError", "{kind:?} {label} {m}");
                assert!(
                    fail.message.contains("person-required"),
                    "{kind:?} {label} {m}: {}",
                    fail.message
                );
            }
        }
        // Positive control: window-only evidence on an app cause admits scalar `"origin": "input"`.
        *calls.lock().unwrap() = 0;
        r.as_cause(win_app, |r| r.act_named("tryClip", vec![]).unwrap());
        assert_eq!(pump_all(&mut r), vec![json!("provider")]);
        assert_eq!(*calls.lock().unwrap(), 1);
        assert!(mut_failure(&r, "clipOut").is_none());

        // In-flight expiry between staging (age 0) and `native_work` (age 4_999 vs 5_000).
        for (deliver_age, should_admit) in [(4_999.0, true), (5_000.0, false)] {
            r.now_ms = at;
            *calls.lock().unwrap() = 0;
            r.as_cause(ev, |r| r.act_named("direct", vec![]).unwrap());
            let pending = r.take_requests();
            assert_eq!(pending.len(), 1);
            r.now_ms = at + deliver_age;
            let ans = outcome_json(r.native_work(&pending[0].request));
            let _ = r.fulfill(pending[0].ticket, ok_response(&ans));
            assert_eq!(
                *calls.lock().unwrap(),
                usize::from(should_admit),
                "in-flight {kind:?} deliver_age={deliver_age}"
            );
            if !should_admit {
                assert_eq!(ans["error"], "NotAllowedError");
                assert_eq!(ans["message"], "person-required");
            }
        }

        // Live clock: `module_call_cause` samples the live clock before admission so a request
        // staged fresh is refused if the live clock reaches expiry before `native_work` runs.
        let live_start = r.now_ms() + 10_000.0;
        let live_ev = Cause::device().heard(kind.bit(), live_start);
        let clock = Rc::new(Cell::new(live_start));
        let reader = clock.clone();
        r.set_live_clock(Some(Box::new(move || reader.get())));
        *calls.lock().unwrap() = 0;
        r.as_cause(live_ev, |r| r.act_named("direct", vec![]).unwrap());
        let pending = r.take_requests();
        assert_eq!(pending.len(), 1);
        clock.set(live_start + 5_000.0);
        let ans = outcome_json(r.native_work(&pending[0].request));
        let _ = r.fulfill(pending[0].ticket, ok_response(&ans));
        assert_eq!(
            *calls.lock().unwrap(),
            0,
            "live clock expiry must refuse {kind:?}"
        );
        assert_eq!(ans["message"], "person-required");
        r.set_live_clock(None);

        // Mutation reply + `then` carries timed evidence while current and expires at 5_000 ms.
        for (land_age, should_admit) in [(4_999.0, true), (5_000.0, false)] {
            let start = r.now_ms() + 10_000.0;
            r.now_ms = start;
            let c = Cause::device().heard(kind.bit(), start);
            *calls.lock().unwrap() = 0;
            r.as_cause(c, |r| r.act_named("startThen", vec![]).unwrap());
            let prep = r.take_requests();
            assert_eq!(prep.len(), 1);
            r.now_ms = start + land_age;
            r.fulfill(prep[0].ticket, ok_response(&json!(1))).unwrap();
            r.advance(start + land_age).unwrap();
            pump_all(&mut r);
            assert_eq!(
                *calls.lock().unwrap(),
                usize::from(should_admit),
                "then {kind:?} land_age={land_age}"
            );
        }

        // Queued mutation send carries timed evidence while current and expires at 5_000 ms.
        for (drain_age, should_admit) in [(4_999.0, true), (5_000.0, false)] {
            let start = r.now_ms() + 10_000.0;
            r.now_ms = start;
            let c = Cause::device().heard(kind.bit(), start);
            *calls.lock().unwrap() = 0;
            r.as_cause(c, |r| r.act_named("enqueue", vec![]).unwrap());
            let first = r.take_requests();
            assert_eq!(first.len(), 1);
            r.as_cause(c, |r| r.act_named("enqueue", vec![]).unwrap());
            assert!(r.take_requests().is_empty(), "second send waits in queue");
            // Settle the first send at `start` (counts as 1), then let the queued send run at `drain_age`.
            let first_ans = outcome_json(r.native_work(&first[0].request));
            r.now_ms = start + drain_age;
            r.fulfill(first[0].ticket, ok_response(&first_ans)).unwrap();
            r.advance(start + drain_age).unwrap();
            *calls.lock().unwrap() = 0;
            pump_all(&mut r);
            assert_eq!(
                *calls.lock().unwrap(),
                usize::from(should_admit),
                "queued send {kind:?} drain_age={drain_age}"
            );
        }

        // Task / timer armed under timed evidence drops it immediately (even at age = 1 ms).
        let start = r.now_ms() + 10_000.0;
        r.now_ms = start;
        let c = Cause::device().heard(kind.bit(), start);
        *calls.lock().unwrap() = 0;
        r.journal.clear();
        r.as_cause(c, |r| r.act_named("armTask", vec![]).unwrap());
        r.advance(start + 1.0).unwrap();
        pump_all(&mut r);
        assert_eq!(
            *calls.lock().unwrap(),
            0,
            "task armed under {kind:?} must not carry timed evidence"
        );
        assert!(
            r.journal.iter().any(|l| l.contains("person-required")),
            "task fired and was refused person-required"
        );

        // Task armed under joined `window | kind` evidence drops evidence to `None` even 1 ms
        // later on a visible page: D7a's join keeps only what every contributor allows, and
        // preserving `window` would escalate `window | kind` into `["window"]` / `"origin": "input"`.
        let mix_start = r.now_ms() + 10_000.0;
        r.page.hidden = false;
        r.now_ms = mix_start;
        let mix = r.join_causes(win_app, Cause::person().heard(kind.bit(), mix_start));
        *calls.lock().unwrap() = 0;
        r.as_cause(mix, |r| r.act_named("direct", vec![]).unwrap());
        assert_eq!(pump_all(&mut r), vec![json!("provider")]);
        assert_eq!(*calls.lock().unwrap(), 1, "direct joined {kind:?} admitted");
        *calls.lock().unwrap() = 0;
        r.journal.clear();
        r.failed_mut.fill(None);
        r.as_cause(mix, |r| r.act_named("armMixed", vec![]).unwrap());
        r.advance(mix_start + 1.0).unwrap();
        assert!(pump_all(&mut r).is_empty(), "{kind:?} mixed task forwarded");
        assert_eq!(
            *calls.lock().unwrap(),
            0,
            "task armed under joined window|{kind:?} must carry no input evidence"
        );
        for (key, m) in [
            ("listed.get", "out"),
            ("winpkg.winOnly", "winOut"),
            ("clippkg.clip", "clipOut"),
        ] {
            assert!(
                r.journal
                    .iter()
                    .any(|l| l.contains(&format!("{key}: refused, person-required"))),
                "{kind:?} mixed task refused {key} person-required: {:?}",
                r.journal
            );
            let fail = mut_failure(&r, m).expect("mixed task refusal recorded");
            assert_eq!(fail.reason(), "NotAllowedError", "{kind:?} mixed task {m}");
            assert!(
                fail.message.contains("person-required"),
                "{kind:?} mixed task {m}: {}",
                fail.message
            );
        }

        // Resource ask opened under timed evidence drops it immediately (even at age = 0).
        let mut res_r = Runner::boot(
            with_listed_module(&base, "get", false, listed_all),
            Plain,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let res_calls = attach_counter(&res_r);
        res_r.bind_extensions(&["listed"], &[]);
        res_r.now_ms = at;
        res_r.journal.clear();
        res_r.as_cause(ev, |r| r.act_named("openRes", vec![]).unwrap());
        pump_all(&mut res_r);
        assert_eq!(
            *res_calls.lock().unwrap(),
            0,
            "resource ask under {kind:?} must not carry timed evidence"
        );
        assert!(
            res_r.journal.iter().any(|l| l.contains("person-required")),
            "resource ask ran and was refused person-required"
        );

        // World `postMessage` & reply carries no timed evidence even at age = 0.
        let world_at = r.now_ms() + 10_000.0;
        r.now_ms = world_at;
        let world_ev = Cause::device().heard(kind.bit(), world_at);
        *calls.lock().unwrap() = 0;
        r.journal.clear();
        r.take_commands();
        r.as_cause(world_ev, |r| r.act_named("postWorld", vec![]).unwrap());
        let posted = r.take_commands();
        assert_eq!(posted.len(), 1);
        let msg = posted[0].args[0].as_str().unwrap().to_owned();
        let world_key = r.kernel().find_by_test_id("world")[0];
        let world_view = r.kernel().node_by_key(world_key).unwrap().id;
        r.dispatch(world_view, Event::Message(msg)).unwrap();
        pump_all(&mut r);
        assert_eq!(
            *calls.lock().unwrap(),
            0,
            "world message from {kind:?} must not carry timed evidence"
        );
        assert!(
            r.journal.iter().any(|l| l.contains("person-required")),
            "world message handler ran and was refused person-required"
        );

        // Notification, wake, and tool call never carry input evidence.
        for bad in [
            Cause::background_action(1),
            Cause::wake(1),
            Cause::call(false, 1),
        ] {
            *calls.lock().unwrap() = 0;
            r.as_cause(bad, |r| r.act_named("direct", vec![]).unwrap());
            pump_all(&mut r);
            assert_eq!(*calls.lock().unwrap(), 0, "{bad:?} must never be admitted");
        }
    }

    // Contrast: a task armed under `window` evidence keeps it past 5_000 ms (and `boot_timers`
    // keeps `window` while dropping timed kinds via `.scheduled()`).
    {
        let mut r = Runner::boot(
            plan.clone(),
            Plain,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let calls = attach_counter(&r);
        r.bind_extensions(&["listed", "winpkg", "clippkg"], &[]);
        let btn_key = r.kernel().find_by_test_id("arm")[0];
        let btn = r.kernel().node_by_key(btn_key).unwrap().id;
        r.dispatch(btn, Event::Press).unwrap();
        r.advance(10_000.0).unwrap();
        pump_all(&mut r);
        assert_eq!(
            *calls.lock().unwrap(),
            1,
            "task armed under window press keeps window evidence past 5_000 ms"
        );

        let boot_timed = r.as_cause(Cause::device().heard(Input::Shortcut.bit(), 0.0), |r| {
            r.boot_timers()
        });
        assert!(
            boot_timed.iter().all(|t| t.cause.input.is_none()),
            "boot_timers drops timed evidence"
        );
        let boot_win = r.as_person(|r| {
            r.note_input(&Event::Press);
            r.boot_timers()
        });
        assert!(
            boot_win
                .iter()
                .all(|t| t.cause.input == Some(Evidence::window())),
            "boot_timers keeps window evidence"
        );
    }

    // Sequence `ended=`: armed under timed evidence drops it even when ending at 500 ms (< 5_000 ms);
    // armed under window evidence keeps it.
    let seq_src = r#"shape Step
  beat: number
  src: string
  gain: number
  group: string
  note: number
  velocity: number
  channel: number
  duration: number
  haptic: string

shape Track
  beats: number
  loops: number
  offset: number
  output: string
  steps: Step[]

fn buzz(beat: number): Step = Step(beat=beat, src="", gain=1, group="", note=-1, velocity=100, channel=0, duration=0.25, haptic="impact-light")

component App
  state playing = false
  mutation out as shape string
  action start
    playing = true
  action finished
    send out = get()
  sequence groove when playing
    play([Track(beats=1, loops=1, offset=0, output="", steps=[buzz(0)])], bpm=120, from=0, ended=finished)
  view
    button press=start testId="play"
      text "play"
"#;
    let seq_base = contract::compile(seq_src).unwrap();
    let seq_plan = with_listed_module(&seq_base, "get", true, listed_all);

    for kind in [Input::Shortcut, Input::Pointer] {
        let mut r = Runner::boot(
            seq_plan.clone(),
            Plain,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let calls = attach_counter(&r);
        r.bind_extensions(&["listed"], &[]);
        r.now_ms = 1_000.0;
        r.journal.clear();
        let c = Cause::device().heard(kind.bit(), 1_000.0);
        r.as_cause(c, |r| r.act_named("start", vec![]).unwrap());
        r.advance(2_000.0).unwrap();
        pump_all(&mut r);
        assert_eq!(
            *calls.lock().unwrap(),
            0,
            "sequence ended= under {kind:?} must not carry timed evidence"
        );
        assert!(
            r.journal.iter().any(|l| l.contains("person-required")),
            "sequence ended= ran and was refused person-required"
        );
    }
    {
        let mut r = Runner::boot(
            seq_plan,
            Plain,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let calls = attach_counter(&r);
        r.bind_extensions(&["listed"], &[]);
        let play_key = r.kernel().find_by_test_id("play")[0];
        let play_btn = r.kernel().node_by_key(play_key).unwrap().id;
        r.dispatch(play_btn, Event::Press).unwrap();
        r.advance(2_000.0).unwrap();
        pump_all(&mut r);
        assert_eq!(
            *calls.lock().unwrap(),
            1,
            "sequence ended= under window press keeps window evidence"
        );
    }
}
