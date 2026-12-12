//! Differential tests for held later sources (LLP 1103 D5a, R8.3):
//! Subject A (hold armed, replies delivered on schedule) vs a reference whose
//! harness withholds terminal replies until release, plus step-boundary holds
//! vs an unheld runner, enumerated over script shapes with nested loops.

use super::*;
use crate::{Completion, Outcome, RequestOut, ResourceChange};
use exact_kernel::{CommitReceipt, Kernel};
use exact_plan::{Plan, Value};

#[derive(Clone, Copy, Debug)]
enum DiffShape {
    OneReader,
    TwoIndependent,
    TwoDependent,
    TwoHeldSources,
    Family,
}

#[derive(Clone, Copy, Debug)]
enum MidStep {
    None,
    SourceChange,
    ForcedRefresh,
    NewArgs,
    Unmount,
    UnmountRemount,
    Reload,
}

#[derive(Clone, Copy, Debug)]
enum ReplyKind {
    Value,
    Failure,
    PostThenGet,
}

const SHAPES: [DiffShape; 5] = [
    DiffShape::OneReader,
    DiffShape::TwoIndependent,
    DiffShape::TwoDependent,
    DiffShape::TwoHeldSources,
    DiffShape::Family,
];

type ResSnap = (
    String,
    Option<String>,
    Option<Value>,
    bool,
    bool,
    bool,
    Option<String>,
    Option<provenance::Cause>,
);
type ReceiptDelta = (usize, usize, usize, bool);

fn diff_plan(shape: DiffShape, src: &str) -> Plan {
    let common = "component App\n  state arg = \"1\"\n  state mounted = true\n";
    let (res, redo, view) = match shape {
        DiffShape::OneReader => (
            format!(
                "  resource a = {src}(arg) when mounted as shape string\n  resource obs = observe(a, pending(a) ? \"p\" : \"r\", current(a) ? \"c\" : \"s\", failed(a) ? \"f\" : \"o\") as shape string\n"
            ),
            "refresh a",
            "      text a\n      text (pending(a) ? \"p\" : \"r\")\n      text (current(a) ? \"c\" : \"s\")\n      text (failed(a) ? \"f\" : \"o\")\n",
        ),
        DiffShape::TwoIndependent => (
            format!(
                "  resource a = {src}(arg) when mounted as shape string\n  resource b = {src}(\"b\") as shape string\n  resource obs = observe(a, pending(a) ? \"p\" : \"r\", current(a) ? \"c\" : \"s\", failed(a) ? \"f\" : \"o\", b, pending(b) ? \"p\" : \"r\", current(b) ? \"c\" : \"s\", failed(b) ? \"f\" : \"o\") as shape string\n"
            ),
            "refresh a",
            "      text a\n      text b\n      text (pending(a) ? \"p\" : \"r\")\n      text (current(a) ? \"c\" : \"s\")\n      text (failed(a) ? \"f\" : \"o\")\n      text (pending(b) ? \"p\" : \"r\")\n      text (current(b) ? \"c\" : \"s\")\n      text (failed(b) ? \"f\" : \"o\")\n",
        ),
        DiffShape::TwoDependent => (
            format!(
                "  resource a = {src}(arg) when mounted as shape string\n  resource b = {src}(a) as shape string\n  resource obs = observe(a, pending(a) ? \"p\" : \"r\", current(a) ? \"c\" : \"s\", failed(a) ? \"f\" : \"o\", b, pending(b) ? \"p\" : \"r\", current(b) ? \"c\" : \"s\", failed(b) ? \"f\" : \"o\") as shape string\n"
            ),
            "refresh a",
            "      text a\n      text b\n      text (pending(a) ? \"p\" : \"r\")\n      text (current(a) ? \"c\" : \"s\")\n      text (failed(a) ? \"f\" : \"o\")\n      text (pending(b) ? \"p\" : \"r\")\n      text (current(b) ? \"c\" : \"s\")\n      text (failed(b) ? \"f\" : \"o\")\n",
        ),
        DiffShape::TwoHeldSources => (
            format!(
                "  resource a = {src}(arg) when mounted as shape string\n  resource o = other(\"o\") as shape string\n  resource obs = observe(a, pending(a) ? \"p\" : \"r\", current(a) ? \"c\" : \"s\", failed(a) ? \"f\" : \"o\", o, pending(o) ? \"p\" : \"r\", current(o) ? \"c\" : \"s\", failed(o) ? \"f\" : \"o\") as shape string\n"
            ),
            "refresh a",
            "      text a\n      text o\n      text (pending(a) ? \"p\" : \"r\")\n      text (current(a) ? \"c\" : \"s\")\n      text (failed(a) ? \"f\" : \"o\")\n      text (pending(o) ? \"p\" : \"r\")\n      text (current(o) ? \"c\" : \"s\")\n      text (failed(o) ? \"f\" : \"o\")\n",
        ),
        DiffShape::Family => (
            format!(
                "  derive keys = mounted ? [\"x\", \"y\"] : [\"y\"]\n  resource items = {src}(k, k == \"x\" ? arg : \"1\") for k in keys key=k as shape string\n  resource obs = observe(items.join(\",\"), pending(items) ? \"p\" : \"r\", current(items) ? \"c\" : \"s\", failed(items) ? \"f\" : \"o\") as shape string\n"
            ),
            "refresh items",
            "      text items.join(\",\")\n      text (pending(items) ? \"p\" : \"r\")\n      text (current(items) ? \"c\" : \"s\")\n      text (failed(items) ? \"f\" : \"o\")\n",
        ),
    };
    let source = format!(
        "{common}{res}  action redo\n    {redo}\n  action set_arg(v: string)\n    arg = v\n  action toggle\n    mounted = !mounted\n  view\n    column\n{view}"
    );
    contract::compile(&source).unwrap()
}

fn norm_outbox(qs: &[RequestOut]) -> Vec<RequestOut> {
    qs.iter()
        .map(|q| RequestOut {
            ticket: 0,
            ..q.clone()
        })
        .collect()
}

fn res_snaps(r: &Runner<Fixture>) -> Vec<ResSnap> {
    (0..r.resources.len())
        .filter(|&i| r.member(i).is_none_or(|m| !m.gone))
        .map(|i| {
            let row = &r.resources[i];
            (
                r.target_name(Target::Resource(i)),
                r.member(i).map(|m| m.key.clone()),
                r.shown_resource_at(i).cloned(),
                row.pending,
                row.current,
                row.failed_args.is_some(),
                row.failed_why.as_ref().map(|f| f.message.clone()),
                r.asked_cause(i),
            )
        })
        .collect()
}

fn receipt_delta(rc: &CommitReceipt) -> ReceiptDelta {
    (
        rc.created.len(),
        rc.destroyed.len(),
        rc.touched.len(),
        rc.layout_invalidated,
    )
}

fn replace_digits_after(line: &str, prefix: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(line.len()), line);
    while let Some(at) = rest.find(prefix) {
        let after = at + prefix.len();
        out.push_str(&rest[..after]);
        let tail = &rest[after..];
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            out.push('#');
            rest = &tail[digits..];
        } else {
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}

/// Normalise publication journal lines so ticket numbers, epochs and raw
/// transport summaries do not mask publication order or journal causes.
fn norm_pub_journal(r: &Runner<Fixture>, from: usize) -> Vec<String> {
    r.journal()
        .skip(from)
        .filter(|l| !l.contains("dropped: no such request in flight") && !l.contains("] refused:"))
        .map(|l| {
            let mut s = replace_digits_after(l, "fulfil ");
            s = replace_digits_after(&s, "request ");
            s = replace_digits_after(&s, "epoch ");
            if let Some((open, close)) = s
                .contains("fulfil #")
                .then(|| s.find('[').zip(s.find(']')))
                .flatten()
                .filter(|(open, close)| open < close)
            {
                s.replace_range(open..=close, "[reply]");
            }
            s
        })
        .collect()
}

fn deliver_one(
    r: &mut Runner<Fixture>,
    q: &RequestOut,
    outcome: Outcome,
    via_deliver: bool,
) -> Option<CommitReceipt> {
    if via_deliver {
        let token = q.completion.as_ref().unwrap().take().unwrap();
        let reply = Completion::Reply {
            outcome,
            timing: None,
        };
        r.deliver(token, reply).unwrap()
    } else {
        r.fulfill(q.ticket, outcome).unwrap()
    }
}

fn outcome_for(q: &RequestOut, kind: ReplyKind, seq: usize) -> (Outcome, bool) {
    if q.request.method == "POST" {
        return (reply(&format!("NEXT:s{seq}")), false);
    }
    let fail_target = q.target == "a" || q.request.url.contains("/x/");
    let out = match kind {
        ReplyKind::Failure if fail_target => network_fail(&format!("err{seq}")),
        _ => reply(&format!("{}-{seq}", q.target)),
    };
    (out, true)
}

struct Pair<'a> {
    left: Runner<Fixture>,
    right: Runner<Fixture>,
    sources: &'a [&'a str],
    primary: &'a str,
    kind: ReplyKind,
    reversed: bool,
    seq: usize,
    withheld: Vec<(String, RequestOut, Outcome)>,
    ctx: String,
}

impl<'a> Pair<'a> {
    fn boot(
        plan: &Plan,
        sources: &'a [&'a str],
        primary: &'a str,
        kind: ReplyKind,
        reversed: bool,
        hold_at_launch: bool,
        ctx: String,
    ) -> (Self, Vec<RequestOut>, Vec<RequestOut>) {
        let right = if hold_at_launch {
            let launch_faults = Faults::default();
            for &src in sources {
                launch_faults.hold_source(src).unwrap();
            }
            crate::time::launching_with(
                crate::time::Launch {
                    faults: Some(launch_faults.spec()),
                    ..crate::time::Launch::NONE
                },
                || {
                    Runner::boot(
                        plan.clone(),
                        Fixture::default(),
                        Kernel::with_monospace(),
                        Default::default(),
                        "/",
                    )
                },
            )
            .unwrap()
        } else {
            boot(plan.clone(), Fixture::default())
        };
        let mut p = Pair {
            left: boot(plan.clone(), Fixture::default()),
            right,
            sources,
            primary,
            kind,
            reversed,
            seq: 0,
            withheld: Vec::new(),
            ctx,
        };
        if hold_at_launch {
            assert!(
                sources.iter().all(|s| p.right.faults().source_held(s)),
                "launch holds armed: {}",
                p.ctx
            );
        }
        let (lq, rq) = p.take();
        p.assert_equal(&lq, &rq, "boot");
        (p, lq, rq)
    }

    fn arm_holds(&self) {
        for &src in self.sources {
            self.right.faults().hold_source(src).unwrap();
        }
    }

    fn take(&mut self) -> (Vec<RequestOut>, Vec<RequestOut>) {
        (self.left.take_requests(), self.right.take_requests())
    }

    fn assert_equal(&self, lq: &[RequestOut], rq: &[RequestOut], label: &str) {
        let ctx = &self.ctx;
        assert_eq!(norm_outbox(rq), norm_outbox(lq), "{label} outbox: {ctx}");
        assert_eq!(
            res_snaps(&self.right),
            res_snaps(&self.left),
            "{label} res: {ctx}"
        );
        assert_eq!(
            tree_nodes(&self.right),
            tree_nodes(&self.left),
            "{label} tree: {ctx}"
        );
        assert_eq!(
            self.right.data_ref().observed,
            self.left.data_ref().observed,
            "{label} obs: {ctx}"
        );
    }

    fn act(&mut self, cause: provenance::Cause, action: &str, args: Vec<Value>) {
        self.left
            .as_cause(cause, |r| r.act_named(action, args.clone()))
            .unwrap();
        self.right
            .as_cause(cause, |r| r.act_named(action, args))
            .unwrap();
    }

    fn reload(&mut self, plan: &Plan) {
        assert_eq!(
            self.right.data_ref().observed,
            self.left.data_ref().observed,
            "pre-reload obs: {}",
            self.ctx
        );
        self.withheld.clear();
        let next = |c: &crate::Carried| {
            Runner::boot_carrying(
                plan.clone(),
                Fixture::default(),
                Kernel::with_monospace(),
                c,
                Default::default(),
                "/",
            )
            .unwrap()
        };
        let (lc, rc) = (self.left.carry(), self.right.carry());
        (self.left, self.right) = (next(&lc), next(&rc));
    }

    fn release_order(&self) -> Vec<&'a str> {
        let mut order: Vec<&str> = self.sources.to_vec();
        if self.reversed {
            order.reverse();
        }
        order
    }

    fn deliver_held(&mut self, mut lq: Vec<RequestOut>, mut rq: Vec<RequestOut>, label: &str) {
        assert_eq!(
            norm_outbox(&rq),
            norm_outbox(&lq),
            "{label} in outbox: {}",
            self.ctx
        );
        if self.reversed {
            lq.reverse();
            rq.reverse();
        }
        let mut queue: Vec<_> = lq.into_iter().zip(rq).collect();
        for step in 1..=16 {
            if queue.is_empty() {
                return;
            }
            let (li, ri) = queue.remove(0);
            self.seq += 1;
            let (out, terminal) = outcome_for(&li, self.kind, self.seq);
            let via_deliver = self.seq.is_multiple_of(2);
            let src = if li.target == "o" {
                "other"
            } else {
                self.primary
            };
            if terminal && self.sources.contains(&src) {
                self.withheld.push((src.to_owned(), li, out.clone()));
                deliver_one(&mut self.right, &ri, out, via_deliver);
            } else {
                deliver_one(&mut self.left, &li, out.clone(), via_deliver);
                deliver_one(&mut self.right, &ri, out, via_deliver);
            }
            let (ln, rn) = self.take();
            self.assert_equal(&ln, &rn, &format!("{label} reply#{step}"));
            queue.extend(ln.into_iter().zip(rn));
        }
        assert!(queue.is_empty(), "bounded multi-turn replies: {}", self.ctx);
    }

    fn release_all_and_drain(&mut self) {
        for src in self.release_order() {
            let (lj0, rj0) = (self.left.journal().count(), self.right.journal().count());
            let (due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.withheld)
                .into_iter()
                .partition(|(s, _, _)| s == src);
            self.withheld = rest;
            let mut l_deltas = Vec::new();
            for (_, req, out) in due {
                if let Some(rc) = self.left.fulfill(req.ticket, out).unwrap() {
                    l_deltas.push(receipt_delta(&rc));
                }
            }
            let released = self.right.release_source(src).unwrap();
            assert!(
                released.error.is_none(),
                "{}: {:?}",
                self.ctx,
                released.error
            );
            let r_deltas: Vec<_> = released
                .receipts
                .iter()
                .map(|t| receipt_delta(&t.receipt))
                .collect();
            assert_eq!(r_deltas, l_deltas, "receipts({src}): {}", self.ctx);
            let (lq, rq) = self.take();
            self.assert_equal(&lq, &rq, &format!("release({src})"));
            assert_eq!(
                norm_pub_journal(&self.right, rj0),
                norm_pub_journal(&self.left, lj0),
                "journal({src}): {}",
                self.ctx
            );
            let mut follow: Vec<_> = lq.into_iter().zip(rq).collect();
            for step in 1..=16 {
                if follow.is_empty() {
                    break;
                }
                let (li, ri) = follow.remove(0);
                self.seq += 1;
                let (out, _) = outcome_for(&li, ReplyKind::Value, self.seq);
                self.left.fulfill(li.ticket, out.clone()).unwrap();
                self.right.fulfill(ri.ticket, out).unwrap();
                let (ln, rn) = self.take();
                self.assert_equal(&ln, &rn, &format!("follow({src})#{step}"));
                follow.extend(ln.into_iter().zip(rn));
            }
            assert!(follow.is_empty(), "bounded follow-up replies: {}", self.ctx);
        }
        assert!(
            self.right.kept_requests().is_empty(),
            "leftover: {}",
            self.ctx
        );
    }

    fn settle_boundary(&mut self, mut lq: Vec<RequestOut>, mut rq: Vec<RequestOut>, step: &str) {
        self.assert_equal(&lq, &rq, &format!("{step} start"));
        for &src in self.sources {
            assert!(
                self.right.faults().source_held(src),
                "{step} armed hold {src}: {}",
                self.ctx
            );
        }
        if lq.is_empty() && rq.is_empty() {
            for src in self.release_order() {
                let res = self.right.release_source(src).unwrap();
                assert!(
                    res.error.is_none() && res.receipts.is_empty(),
                    "{step} empty release({src}): {}",
                    self.ctx
                );
            }
            let (ln, rn) = self.take();
            assert!(
                ln.is_empty() && rn.is_empty(),
                "{step} empty outbox: {}",
                self.ctx
            );
            self.assert_equal(&ln, &rn, &format!("{step} empty"));
            assert!(
                self.sources
                    .iter()
                    .all(|s| !self.right.faults().source_held(s)),
                "{step} leftover hold: {}",
                self.ctx
            );
            return;
        }
        for round in 1..=8 {
            if lq.is_empty() && rq.is_empty() {
                break;
            }
            if round > 1 {
                self.arm_holds();
            }
            if self.reversed {
                lq.reverse();
                rq.reverse();
            }
            let lj0 = self.left.journal().count();
            let (mut l_deltas, mut l_next) = (Vec::new(), Vec::new());
            for (li, ri) in lq.into_iter().zip(rq) {
                self.seq += 1;
                let out = reply(&format!("{}-{}", li.target, self.seq));
                if let Some(rc) = self.left.fulfill(li.ticket, out.clone()).unwrap() {
                    l_deltas.push(receipt_delta(&rc));
                }
                l_next.extend(self.left.take_requests());
                self.right.fulfill(ri.ticket, out).unwrap();
                assert!(self.right.take_requests().is_empty());
            }
            let rj0 = self.right.journal().count();
            let (mut r_deltas, mut r_next) = (Vec::new(), Vec::new());
            for src in self.release_order() {
                let res = self.right.release_source(src).unwrap();
                assert!(res.error.is_none());
                r_deltas.extend(res.receipts.iter().map(|t| receipt_delta(&t.receipt)));
                r_next.extend(self.right.take_requests());
            }
            assert_eq!(r_deltas, l_deltas, "{step} r{round} deltas: {}", self.ctx);
            self.assert_equal(&l_next, &r_next, &format!("{step} r{round}"));
            assert_eq!(
                norm_pub_journal(&self.right, rj0),
                norm_pub_journal(&self.left, lj0),
                "{step} r{round} journal: {}",
                self.ctx
            );
            (lq, rq) = (l_next, r_next);
        }
        assert!(
            lq.is_empty() && rq.is_empty(),
            "bounded settle: {}",
            self.ctx
        );
        assert!(
            self.sources
                .iter()
                .all(|s| !self.right.faults().source_held(s)),
            "{step} post-settle hold: {}",
            self.ctx
        );
        assert!(
            self.right.kept_requests().is_empty(),
            "{step} post-settle kept: {}",
            self.ctx
        );
    }
}

#[test]
fn subject_a_matches_withheld_reference_across_enumerated_shapes() {
    let mids = [
        MidStep::None,
        MidStep::SourceChange,
        MidStep::ForcedRefresh,
        MidStep::NewArgs,
        MidStep::Unmount,
        MidStep::UnmountRemount,
        MidStep::Reload,
    ];
    let kinds = [ReplyKind::Value, ReplyKind::Failure, ReplyKind::PostThenGet];
    let causes = [
        provenance::Cause::person(),
        provenance::Cause::device(),
        provenance::Cause::call(false, 42),
    ];
    let person = provenance::Cause::person();
    for shape in SHAPES {
        for kind in kinds {
            let primary = if matches!(kind, ReplyKind::PostThenGet) {
                "post_get"
            } else {
                "feed"
            };
            let plan = diff_plan(shape, primary);
            let sources: &[&str] = if matches!(shape, DiffShape::TwoHeldSources) {
                &[primary, "other"]
            } else {
                &[primary]
            };
            for reversed in [false, true] {
                for mid in mids {
                    for (ci, cause) in causes.iter().copied().enumerate() {
                        if ci > 0
                            && !matches!(
                                mid,
                                MidStep::None | MidStep::SourceChange | MidStep::NewArgs
                            )
                        {
                            continue;
                        }
                        let ctx = format!("{shape:?}/{kind:?}/rev={reversed}/{mid:?}/cause={ci}");
                        let (mut p, mut lq, mut rq) =
                            Pair::boot(&plan, sources, primary, kind, reversed, false, ctx);
                        p.arm_holds();
                        if ci > 0 {
                            p.act(cause, "redo", vec![]);
                            let (lq2, rq2) = p.take();
                            p.assert_equal(&lq2, &rq2, "cause");
                            lq.retain(|q| p.left.holds(q.ticket));
                            rq.retain(|q| p.right.holds(q.ticket));
                            lq.extend(lq2);
                            rq.extend(rq2);
                        }
                        p.deliver_held(lq, rq, "pre");
                        match mid {
                            MidStep::None => {}
                            MidStep::SourceChange => {
                                p.left.changed(ResourceChange::Source(primary)).unwrap();
                                p.right.changed(ResourceChange::Source(primary)).unwrap();
                            }
                            MidStep::ForcedRefresh => p.act(cause, "redo", vec![]),
                            MidStep::NewArgs => p.act(cause, "set_arg", vec![Value::str("2")]),
                            MidStep::Unmount => p.act(person, "toggle", vec![]),
                            MidStep::UnmountRemount => {
                                p.act(person, "toggle", vec![]);
                                let (lq, rq) = p.take();
                                p.assert_equal(&lq, &rq, "unmount");
                                p.act(person, "toggle", vec![]);
                            }
                            MidStep::Reload => {
                                p.reload(&plan);
                                assert!(sources.iter().all(|s| p.right.faults().source_held(s)));
                            }
                        }
                        let (mlq, mrq) = p.take();
                        p.assert_equal(&mlq, &mrq, "mid");
                        p.deliver_held(mlq, mrq, "mid-reply");
                        p.release_all_and_drain();
                        if matches!((kind, mid), (ReplyKind::Value, MidStep::None)) && ci == 0 {
                            let expected: Option<&[&str]> = match (shape, reversed) {
                                (DiffShape::TwoIndependent, false) => Some(&[
                                    "|p|s|o||p|s|o",
                                    "a-1|r|c|o||p|s|o",
                                    "a-1|r|c|o|b-2|r|c|o",
                                ]),
                                (DiffShape::TwoIndependent, true) => Some(&[
                                    "|p|s|o||p|s|o",
                                    "|p|s|o|b-1|r|c|o",
                                    "a-2|r|c|o|b-1|r|c|o",
                                ]),
                                (DiffShape::TwoDependent, false) => Some(&[
                                    "|p|s|o||p|s|o",
                                    "a-1|r|c|o||p|s|o",
                                    "a-1|r|c|o|b-3|r|c|o",
                                ]),
                                (DiffShape::TwoDependent, true) => Some(&[
                                    "|p|s|o||p|s|o",
                                    "|p|s|o|b-1|r|c|o",
                                    "a-2|r|c|o|b-1|p|s|o",
                                    "a-2|r|c|o|b-3|r|c|o",
                                ]),
                                (DiffShape::Family, false) => {
                                    Some(&[",|p|s|o", "items-1,|p|s|o", "items-1,items-2|r|c|o"])
                                }
                                (DiffShape::Family, true) => {
                                    Some(&[",|p|s|o", ",items-1|p|s|o", "items-2,items-1|r|c|o"])
                                }
                                _ => None,
                            };
                            if let Some(expected) = expected {
                                assert_eq!(
                                    p.right.data_ref().observed,
                                    expected,
                                    "per-commit publication order: {}",
                                    p.ctx
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn hold_armed_and_released_at_each_step_boundary_matches_unheld() {
    let causes = [provenance::Cause::person(), provenance::Cause::device()];
    let person = provenance::Cause::person();
    for shape in SHAPES {
        let plan = diff_plan(shape, "feed");
        let sources: &[&str] = if matches!(shape, DiffShape::TwoHeldSources) {
            &["feed", "other"]
        } else {
            &["feed"]
        };
        for reversed in [false, true] {
            for cause in causes {
                let ctx = format!("{shape:?}/rev={reversed}/cause={cause:?}");
                let (mut p, lq, rq) = Pair::boot(
                    &plan,
                    sources,
                    "feed",
                    ReplyKind::Value,
                    reversed,
                    true,
                    ctx,
                );
                assert!(!lq.is_empty(), "boot must ask: {}", p.ctx);
                p.settle_boundary(lq, rq, "boot");
                for (step, action, args) in [
                    ("refresh", "redo", vec![]),
                    ("new-args", "set_arg", vec![Value::str("2")]),
                ] {
                    p.arm_holds();
                    p.act(cause, action, args);
                    let (lq, rq) = p.take();
                    assert!(!lq.is_empty(), "{step} must ask: {}", p.ctx);
                    p.settle_boundary(lq, rq, step);
                }
                for &src in sources {
                    p.arm_holds();
                    p.left.changed(ResourceChange::Source(src)).unwrap();
                    p.right.changed(ResourceChange::Source(src)).unwrap();
                    let (lq, rq) = p.take();
                    assert!(!lq.is_empty(), "changed({src}) must ask: {}", p.ctx);
                    p.settle_boundary(lq, rq, &format!("changed-{src}"));
                }
                p.arm_holds();
                p.act(person, "toggle", vec![]);
                let (lq, rq) = p.take();
                assert!(lq.is_empty(), "unmount asks nothing: {}", p.ctx);
                p.settle_boundary(lq, rq, "unmount");
                p.arm_holds();
                p.act(person, "toggle", vec![]);
                let (lq, rq) = p.take();
                assert!(!lq.is_empty(), "remount must ask: {}", p.ctx);
                p.settle_boundary(lq, rq, "remount");
                // Arm holds, ask fresh, and reload carrying the holds into a new boot.
                p.arm_holds();
                p.act(cause, "redo", vec![]);
                let (lq, rq) = p.take();
                assert!(!lq.is_empty(), "pre-reload must ask: {}", p.ctx);
                p.assert_equal(&lq, &rq, "pre-reload");
                p.reload(&plan);
                assert!(
                    sources.iter().all(|s| p.right.faults().source_held(s)),
                    "reload carry: {}",
                    p.ctx
                );
                let (lq, rq) = p.take();
                assert!(
                    !lq.is_empty(),
                    "reload must re-ask pending resource: {}",
                    p.ctx
                );
                p.settle_boundary(lq, rq, "reload-boot");
            }
        }
    }
}

/// When a timer beats an admitted POST (`timer_before_reply`),
/// clearing `p.effects` must fold `admitted_effects()` into `p.replay_unsafe` so a
/// subsequent overrun, `DeferredAtBake`, or landed fact read never replays the POST.
#[test]
fn timer_raced_post_preserves_replay_unsafe_across_overrun_and_landing() {
    #[derive(Clone, Copy)]
    enum AfterTimer {
        Overrun,
        Deferred,
        LandWithFact,
    }
    struct RacedPost {
        mode: AfterTimer,
        posts: usize,
    }
    impl DataSource for RacedPost {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            self.posts += 1;
            let mut req = Request::post_json("https://example.test/order", "{}");
            req.wake_ms = Some(100);
            Ok(Answer::Later(req))
        }
        fn timer_before_reply(
            &mut self,
            _: &Store,
            _: crate::InFlight<'_>,
            _: Option<u64>,
        ) -> Option<(u64, Request)> {
            Some((1, Request::get("https://example.test/timer-resume")))
        }
        fn parse(
            &mut self,
            store: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            match self.mode {
                AfterTimer::Overrun => Err(DataError::Overrun("budget exceeded".into())),
                AfterTimer::Deferred => Err(DataError::DeferredAtBake {
                    message: "deferred".into(),
                    warning: false,
                    fact: false,
                }),
                AfterTimer::LandWithFact => {
                    store.observe_fact();
                    Ok(Answer::Now(Value::str("timed-out")))
                }
            }
        }
    }
    let plan = contract::compile(
        "component App\n  resource order = order() as shape string\n  view\n    text order\n",
    )
    .unwrap();
    let run = |mode| {
        let mut r = Runner::boot(
            plan.clone(),
            RacedPost { mode, posts: 0 },
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let reqs = r.take_requests();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].request.method, "POST");
        r.advance(200.0).unwrap();
        let resumed = r.take_requests();
        assert_eq!(
            resumed.len(),
            1,
            "timer_before_reply must enqueue continuation"
        );
        let _ = r.fulfill(
            resumed[0].ticket,
            Outcome::Response(crate::Response {
                status: 200,
                headers: vec![],
                body: b"ok".to_vec(),
            }),
        );
        r
    };

    let overrun = run(AfterTimer::Overrun);
    assert!(
        !overrun.pending().iter().any(|(n, _)| n == "order") && overrun.reask_due_ms().is_none(),
        "overrun after timer-raced POST must not schedule re-ask wait: {:?}",
        overrun.pending()
    );
    assert_eq!(overrun.data_ref().posts, 1);

    let deferred = run(AfterTimer::Deferred);
    assert!(
        deferred
            .failed_resources()
            .iter()
            .any(|(n, _)| *n == "order"),
        "DeferredAtBake after timer-raced POST must fail instead of re-pending"
    );
    assert!(
        !deferred
            .document_checkpoint("/")
            .pending
            .iter()
            .any(|n| n == "order"),
        "DeferredAtBake after timer-raced POST must not enter checkpoint.pending: {:?}",
        deferred.document_checkpoint("/")
    );

    let landed = run(AfterTimer::LandWithFact);
    assert!(
        landed.document_checkpoint("/").open.is_empty(),
        "fact-reading landing after timer-raced POST must not enter checkpoint.open: {:?}",
        landed.document_checkpoint("/")
    );
}
