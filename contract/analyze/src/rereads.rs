//! @ref LLP 1116.003 D6 — a read of a slot its own action assigned before
//! it is warned of.
//!
//! Every statement of an action reads the state the action started with,
//! and its assignments land together when it ends (LLP 1089 D2): after
//! `now = performanceNow()`, `if now >= endsAt` tests the last tick's time.
//! It is on the page, unlike a read behind a call (`calls.rs`, the same
//! rule's other frame since LLP 1035.005.002 C2), yet five builds in the
//! bake-off's rounds 4 and 5 wrote it expecting the new value. It is a
//! warning, not a refusal: a swap, `a = b` then `b = a`, means it.
//!
//! The walk is the action's own frame, path-sensitive as `calls.rs`'s: an
//! arm starts from what the paths into it wrote and the branch leaves their
//! union. A call is another frame, checked there. A condition tests the
//! starting state, which no assignment changes, so its facts hold for the
//! rest of the path: a read is left alone where it runs only on paths
//! exclusive with the assignment's (sequential `if k == …`, the right of an
//! `and`, a ternary's arm), and so is a read in a condition those facts
//! decide on the assignment's path (a chain of `if phase == 1 … phase = 2`
//! then `if phase == 2 …` steps once an action). A field the assignment
//! copied unchanged (`s = S(s, f=…)`, then `s.g`) is the same value.

use super::calls::{copied, slot_reads};
use super::sends::{exclusive, scoped_facts, Guard};
use super::{AnalyzeError, Related};
use contract_syntax::inline::calls::shown;
use contract_syntax::{BinOp, Component, Expr, Span, Stmt};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// An assignment on some path: where, under what tests of the starting
/// state, and the fields it replaces when it copies its own slot's record.
#[derive(Clone)]
struct Write<'a> {
    span: Span,
    guard: Guard,
    fields: Option<BTreeSet<&'a str>>,
}

#[derive(Default)]
struct SlotWrites<'a> {
    list: Vec<Write<'a>>,
    spans: HashMap<Span, usize>,
}

/// Append-only per-slot writes with rollback across exclusive branch arms,
/// avoiding per-arm map cloning and quadratic merge scans.
#[derive(Default)]
struct Written<'a> {
    slots: BTreeMap<&'a str, SlotWrites<'a>>,
    log: Vec<&'a str>,
}

impl<'a> Written<'a> {
    fn push(&mut self, slot: &'a str, write: Write<'a>) {
        let entry = self.slots.entry(slot).or_default();
        *entry.spans.entry(write.span).or_insert(0) += 1;
        entry.list.push(write);
        self.log.push(slot);
    }

    fn get(&self, slot: &str) -> Option<&[Write<'a>]> {
        self.slots.get(slot).map(|s| s.list.as_slice())
    }

    fn mark(&self) -> usize {
        self.log.len()
    }

    fn rollback(&mut self, mark: usize, out: &mut Vec<(&'a str, Write<'a>)>) {
        let start = out.len();
        while self.log.len() > mark {
            let slot = self.log.pop().expect("above mark");
            let entry = self.slots.get_mut(slot).expect("pushed slot");
            let write = entry.list.pop().expect("pushed write");
            if let std::collections::hash_map::Entry::Occupied(mut e) =
                entry.spans.entry(write.span)
            {
                if *e.get() <= 1 {
                    e.remove();
                } else {
                    *e.get_mut() -= 1;
                }
            }
            out.push((slot, write));
        }
        out[start..].reverse();
    }

    fn commit(&mut self, writes: Vec<(&'a str, Write<'a>)>) {
        for (slot, write) in writes {
            let entry = self.slots.entry(slot).or_default();
            if !entry.spans.contains_key(&write.span) {
                entry.spans.insert(write.span, 1);
                entry.list.push(write);
                self.log.push(slot);
            }
        }
    }
}

struct Walk<'a> {
    slots: &'a BTreeSet<&'a str>,
    binders: Vec<(&'a str, Span)>,
    out: Vec<AnalyzeError>,
}

impl<'a> Walk<'a> {
    fn block(
        &mut self,
        stmts: &'a [Stmt],
        guard: &Guard,
        written: &mut Written<'a>,
        bound: &mut Vec<&'a str>,
    ) {
        let depth = bound.len();
        for stmt in stmts {
            match stmt {
                Stmt::Let { name, expr, .. } => {
                    self.reads(expr, guard, &Guard::new(), written, bound);
                    bound.push(name);
                }
                Stmt::Assign { target, span, .. } | Stmt::Forget { target, span } => {
                    let fields = if let Stmt::Assign { expr, .. } = stmt {
                        self.reads(expr, guard, &Guard::new(), written, bound);
                        copied(target, expr)
                    } else {
                        None
                    };
                    written.push(
                        target,
                        Write {
                            span: *span,
                            guard: guard.clone(),
                            fields,
                        },
                    );
                }
                Stmt::Command { args, .. } | Stmt::Send { args, .. } => {
                    for a in args {
                        self.reads(a, guard, &Guard::new(), written, bound);
                    }
                }
                Stmt::Refresh { .. } | Stmt::Call { .. } => {}
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    let mark = written.mark();
                    let mut branch = Vec::new();
                    let (mut cond, mut then, mut otherwise) =
                        (cond, then.as_slice(), otherwise.as_slice());
                    loop {
                        let tested = scoped_facts(cond, &self.binders);
                        self.reads(cond, guard, &tested, written, bound);
                        let mut inner = guard.clone();
                        inner.extend(tested);
                        self.block(then, &inner, written, bound);
                        written.rollback(mark, &mut branch);
                        if let [Stmt::If {
                            cond: nc,
                            then: nt,
                            otherwise: no,
                            ..
                        }] = otherwise
                        {
                            cond = nc;
                            then = nt.as_slice();
                            otherwise = no.as_slice();
                        } else {
                            self.block(otherwise, guard, written, bound);
                            written.rollback(mark, &mut branch);
                            break;
                        }
                    }
                    written.commit(branch);
                }
                Stmt::Match {
                    subject,
                    some,
                    none,
                    span,
                } => {
                    self.reads(subject, guard, &Guard::new(), written, bound);
                    let mark = written.mark();
                    let mut branch = Vec::new();
                    self.binders.push((&some.0, *span));
                    bound.push(&some.0);
                    self.block(&some.1, guard, written, bound);
                    bound.pop();
                    self.binders.pop();
                    written.rollback(mark, &mut branch);
                    self.block(none, guard, written, bound);
                    written.rollback(mark, &mut branch);
                    written.commit(branch);
                }
            }
        }
        bound.truncate(depth);
    }

    /// Warn of each slot `e` reads that the action assigned before it on a
    /// path here; `tested` is what the condition `e` is part of says.
    fn reads(
        &mut self,
        e: &'a Expr,
        guard: &Guard,
        tested: &Guard,
        written: &Written<'a>,
        bound: &mut Vec<&'a str>,
    ) {
        match e {
            Expr::Binary(BinOp::And, a, b, _) => {
                self.reads(a, guard, tested, written, bound);
                let mut held = guard.clone();
                held.extend(scoped_facts(a, &self.binders));
                self.reads(b, &held, tested, written, bound);
            }
            Expr::Ternary(c, a, b, _) => {
                let test = scoped_facts(c, &self.binders);
                self.reads(c, guard, &test, written, bound);
                let mut held = guard.clone();
                held.extend(test);
                self.reads(a, &held, tested, written, bound);
                self.reads(b, guard, tested, written, bound);
            }
            _ => {
                let mut found = Vec::new();
                slot_reads(e, self.slots, bound, &mut found);
                for (slot, at, field) in found {
                    let stale = |w: &&Write<'_>| {
                        // A read written before the assignment (a child's
                        // derive, substituted where it is read) is a
                        // settled value, as a root's derive is.
                        w.span.source_id == at.source_id
                            && (w.span.line, w.span.col) < (at.line, at.col)
                            && !exclusive(&w.guard, guard)
                            && !exclusive(&w.guard, tested)
                            && !field.is_some_and(|f| {
                                w.fields.as_ref().is_some_and(|set| !set.contains(f))
                            })
                    };
                    let Some(w) = written.get(slot).and_then(|ws| ws.iter().rev().find(stale))
                    else {
                        continue;
                    };
                    let slot = shown(slot);
                    let read = field.map_or("next".to_string(), |f| format!("next.{f}"));
                    self.out.push(AnalyzeError {
                        id: "analyze-read-after-assign",
                        message: format!(
                            "`{slot}` here is its value from before the action, not the one assigned at line {}: writes land when the action ends. Bind the new value and read it: `let next = …`, `{slot} = next`, then `{read}`",
                            w.span.line
                        ),
                        span: at,
                        related: vec![Related {
                            span: w.span,
                            note: format!("`{slot}` is assigned here"),
                        }],
                    });
                }
            }
        }
    }
}

/// Every read, in an action of the expanded root, of a state or mutation
/// slot the action's own body assigned before it on a path to it.
pub(super) fn check(c: &Component) -> Vec<AnalyzeError> {
    let slots: BTreeSet<&str> = c
        .states
        .iter()
        .map(|s| s.name.as_str())
        .chain(c.mutations.iter().map(|m| m.name.as_str()))
        .collect();
    let mut out: Vec<AnalyzeError> = Vec::new();
    for a in &c.actions {
        let mut walk = Walk {
            slots: &slots,
            binders: Vec::new(),
            out: Vec::new(),
        };
        walk.block(
            &a.body,
            &Guard::new(),
            &mut Written::default(),
            &mut Vec::new(),
        );
        // A child's action, lifted once a use, repeats its warning at one read.
        for e in walk.out {
            if !out.iter().any(|x| x.span == e.span) {
                out.push(e);
            }
        }
    }
    out
}
