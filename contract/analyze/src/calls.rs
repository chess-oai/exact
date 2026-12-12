//! @ref LLP 1089 D3, LLP 1035.005.002 C2 — a slot read that a call makes
//! stale is warned of, as the same read in the action's own body is.
//!
//! Every statement of an action reads the state the action started with,
//! and its assignments land when it ends (D2). Inside one body that is on
//! the page (`doubled = count * 2` after `count = …`, `rereads.rs`); behind
//! a call, the write and the read are in different bodies and neither
//! shows it. So a read of a state, mutation or router slot in one frame —
//! the action's own body, or one call's — is named when some path to it
//! assigns that slot in another frame. It is one rule with the body's, one
//! id (`analyze-read-after-assign`) at one severity, with the body's
//! exemptions: a read on a path exclusive with the assignment's, a
//! condition the assignment's path decides, and a field a record copy left
//! unchanged. In 1,029 bake-off builds the body's warning was met in 86
//! and this one in 2 (LLP 1035.005.002 §1.2); refusing the rarer frame of
//! the same read was the exception C2 removed.
//!
//! The walk is `sends.rs`'s: each arm starts from what the paths into it
//! wrote, the branch leaves their union, and sequential `if`s testing one
//! unchanged name against disjoint literals are exclusive. It runs on the
//! expanded root, so a child's derive is the slot expression it was
//! substituted as. A derive, a resource and `pending(m)` read settled
//! values no statement changes; a send is not a write (its answer lands
//! before every assignment). A name an arrow, a `match` or a `let` binds is
//! not a slot.

use super::sends::{exclusive, facts, made_in, Frame, Guard};
use super::{AnalyzeError, Related};
use contract_syntax::inline::calls::shown;
use contract_syntax::{BinOp, Component, Expr, Span, Stmt};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// An assignment on some path: its frame, where, under what guard, the
/// frame's call, the action's own statement that holds it, and the fields
/// it replaces when it copies its own slot's record.
#[derive(Clone)]
struct Write<'a> {
    frame: usize,
    span: Span,
    guard: Guard,
    call: Frame<'a>,
    top: Span,
    fields: Option<BTreeSet<&'a str>>,
}

#[derive(Default)]
struct SlotWrites<'a> {
    list: Vec<Write<'a>>,
    index: HashMap<(Span, usize), Vec<usize>>,
}

enum WrittenOp<'a> {
    Push(&'a str),
    Mutate(&'a str, usize, Guard),
}

/// Per-slot writes with rollback across exclusive branch arms, avoiding
/// per-arm map cloning and quadratic merge scans.
#[derive(Default)]
struct Written<'a> {
    slots: BTreeMap<&'a str, SlotWrites<'a>>,
    log: Vec<WrittenOp<'a>>,
}

impl<'a> Written<'a> {
    fn push(&mut self, slot: &'a str, write: Write<'a>) {
        let entry = self.slots.entry(slot).or_default();
        let idx = entry.list.len();
        entry
            .index
            .entry((write.span, write.frame))
            .or_default()
            .push(idx);
        entry.list.push(write);
        self.log.push(WrittenOp::Push(slot));
    }

    fn get(&self, slot: &str) -> Option<&[Write<'a>]> {
        self.slots.get(slot).map(|s| s.list.as_slice())
    }

    fn mark(&self) -> usize {
        self.log.len()
    }

    fn rollback(
        &mut self,
        mark: usize,
        out: &mut Vec<(&'a str, Write<'a>)>,
        intersections: &mut HashMap<(&'a str, usize), Guard>,
    ) {
        let start = out.len();
        let mut touched: HashMap<(&'a str, usize), Guard> = HashMap::new();
        while self.log.len() > mark {
            match self.log.pop().expect("above mark") {
                WrittenOp::Push(slot) => {
                    let entry = self.slots.get_mut(slot).expect("pushed slot");
                    let idx = entry.list.len() - 1;
                    let mut write = entry.list.pop().expect("pushed write");
                    if let Some(final_guard) = touched.remove(&(slot, idx)) {
                        write.guard = final_guard;
                    }
                    if let std::collections::hash_map::Entry::Occupied(mut e) =
                        entry.index.entry((write.span, write.frame))
                    {
                        let pos = e.get_mut().pop();
                        debug_assert_eq!(pos, Some(idx));
                        if e.get().is_empty() {
                            e.remove();
                        }
                    }
                    out.push((slot, write));
                }
                WrittenOp::Mutate(slot, idx, old_guard) => {
                    let entry = self.slots.get_mut(slot).expect("mutated slot");
                    if idx < entry.list.len() {
                        touched
                            .entry((slot, idx))
                            .or_insert_with(|| entry.list[idx].guard.clone());
                        entry.list[idx].guard = old_guard;
                    }
                }
            }
        }
        out[start..].reverse();
        for (key, guard) in touched {
            intersections
                .entry(key)
                .and_modify(|kept| kept.retain(|f| guard.contains(f)))
                .or_insert(guard);
        }
    }

    fn commit(
        &mut self,
        writes: Vec<(&'a str, Write<'a>)>,
        intersections: HashMap<(&'a str, usize), Guard>,
    ) {
        for ((slot, idx), keep) in intersections {
            let entry = self.slots.get_mut(slot).expect("intersected slot");
            let current = &mut entry.list[idx].guard;
            if current.iter().any(|f| !keep.contains(f)) {
                let old = current.clone();
                current.retain(|f| keep.contains(f));
                self.log.push(WrittenOp::Mutate(slot, idx, old));
            }
        }
        for (slot, write) in writes {
            let entry = self.slots.entry(slot).or_default();
            if let Some(&idx) = entry
                .index
                .get(&(write.span, write.frame))
                .and_then(|v| v.first())
            {
                let current = &mut entry.list[idx].guard;
                if current.iter().any(|f| !write.guard.contains(f)) {
                    let old = current.clone();
                    current.retain(|f| write.guard.contains(f));
                    self.log.push(WrittenOp::Mutate(slot, idx, old));
                }
            } else {
                let idx = entry.list.len();
                entry
                    .index
                    .entry((write.span, write.frame))
                    .or_default()
                    .push(idx);
                entry.list.push(write);
                self.log.push(WrittenOp::Push(slot));
            }
        }
    }
}

struct Walk<'a> {
    action: &'a str,
    /// The component's states and mutations, shared by every caller's walk.
    slots: std::rc::Rc<BTreeSet<&'a str>>,
    /// The frame being walked (0 is the action's own body) and its call.
    frame: (usize, Frame<'a>),
    frames: usize,
    /// The action's own statement being walked.
    top: Span,
    read: BTreeSet<Span>,
    errors: Vec<AnalyzeError>,
}

impl<'a> Walk<'a> {
    fn block(
        &mut self,
        stmts: &'a [Stmt],
        guard: &mut Guard,
        written: &mut Written<'a>,
        bound: &mut Vec<&'a str>,
    ) {
        let depth = bound.len();
        for stmt in stmts {
            if self.frame.0 == 0 {
                self.top = stmt.span();
            }
            match stmt {
                Stmt::Let { name, expr, .. } => {
                    self.reads(expr, guard, &Guard::new(), written, bound);
                    bound.push(name);
                }
                // A condition tests the starting state, which no assignment
                // or send changes (`rereads.rs`), so its facts stay on the
                // path: a chain over `phase` steps once an action, behind a
                // call as in the body.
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
                            frame: self.frame.0,
                            span: *span,
                            guard: guard.clone(),
                            call: self.frame.1,
                            top: self.top,
                            fields,
                        },
                    );
                }
                Stmt::Command { args, .. } => {
                    for a in args {
                        self.reads(a, guard, &Guard::new(), written, bound);
                    }
                }
                Stmt::Send { args, .. } => {
                    for a in args {
                        self.reads(a, guard, &Guard::new(), written, bound);
                    }
                }
                Stmt::Refresh { .. } => {}
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    let base_guard = guard.clone();
                    let mark = written.mark();
                    let mut branch = Vec::new();
                    let mut intersections = HashMap::new();
                    let (mut cond, mut then, mut otherwise) =
                        (cond, then.as_slice(), otherwise.as_slice());
                    loop {
                        let tested = facts(cond);
                        self.reads(cond, &base_guard, &tested, written, bound);
                        let mut inner = base_guard.clone();
                        inner.extend(tested);
                        self.block(then, &mut inner, written, bound);
                        guard.retain(|f| inner.contains(f));
                        written.rollback(mark, &mut branch, &mut intersections);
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
                            let mut outer = base_guard;
                            self.block(otherwise, &mut outer, written, bound);
                            guard.retain(|f| outer.contains(f));
                            written.rollback(mark, &mut branch, &mut intersections);
                            break;
                        }
                    }
                    written.commit(branch, intersections);
                }
                Stmt::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    self.reads(subject, guard, &Guard::new(), written, bound);
                    let mark = written.mark();
                    let mut branch = Vec::new();
                    let mut intersections = HashMap::new();
                    let (mut a, mut b) = (guard.clone(), guard.clone());
                    bound.push(&some.0);
                    self.block(&some.1, &mut a, written, bound);
                    bound.pop();
                    written.rollback(mark, &mut branch, &mut intersections);
                    self.block(none, &mut b, written, bound);
                    written.rollback(mark, &mut branch, &mut intersections);
                    written.commit(branch, intersections);
                    guard.retain(|f| a.contains(f) && b.contains(f));
                }
                // A new frame: its parameters' `let`s, its arguments, read
                // in it, then its body.
                Stmt::Call {
                    action, body, span, ..
                } => {
                    self.frames += 1;
                    let outer =
                        std::mem::replace(&mut self.frame, (self.frames, Some((action, *span))));
                    self.block(body, guard, written, bound);
                    self.frame = outer;
                }
            }
        }
        bound.truncate(depth);
    }

    /// Name each slot `e` reads that another frame assigned on a path
    /// here; `tested` is what the condition `e` is part of says.
    fn reads(
        &mut self,
        e: &'a Expr,
        guard: &Guard,
        tested: &Guard,
        written: &Written<'a>,
        bound: &mut Vec<&'a str>,
    ) {
        match e {
            // The right of an `and` runs where its left held, and a
            // ternary's first arm where its test did (`rereads.rs`).
            Expr::Binary(BinOp::And, a, b, _) => {
                self.reads(a, guard, tested, written, bound);
                let mut held = guard.clone();
                held.extend(facts(a));
                self.reads(b, &held, tested, written, bound);
            }
            Expr::Ternary(c, a, b, _) => {
                let test = facts(c);
                self.reads(c, guard, &test, written, bound);
                let mut held = guard.clone();
                held.extend(test);
                self.reads(a, &held, tested, written, bound);
                self.reads(b, guard, tested, written, bound);
            }
            _ => {
                let mut found = Vec::new();
                slot_reads(e, &self.slots, bound, &mut found);
                for (slot, at, field) in found {
                    let stale = |w: &&Write<'_>| {
                        w.frame != self.frame.0
                            && !exclusive(&w.guard, guard)
                            && !exclusive(&w.guard, tested)
                            && !field.is_some_and(|f| {
                                w.fields.as_ref().is_some_and(|set| !set.contains(f))
                            })
                    };
                    let Some(w) = written.get(slot).and_then(|ws| ws.iter().find(stale)) else {
                        continue;
                    };
                    if !self.read.insert(at) {
                        continue;
                    }
                    self.errors.push(self.stale(slot, at, w));
                }
            }
        }
    }

    fn stale(&self, slot: &str, at: Span, w: &Write<'_>) -> AnalyzeError {
        let action = shown(self.action);
        let slot = shown(slot);
        // A call's arguments are read in the callee's frame, but on the
        // call's own line: the caller wrote that read.
        let argument = self.frame.1.filter(|(_, call)| call.line == at.line);
        let reader = match (self.frame.1, argument) {
            (None, _) => format!("`{action}`"),
            (_, Some((callee, _))) => format!("the argument of `{}`", shown(callee)),
            (Some((callee, _)), None) => format!("`{}`", shown(callee)),
        };
        let reads = match (self.frame.1, argument) {
            (None, _) => format!("`{action}` reads `{slot}` at line {}", at.line),
            (_, Some((callee, call))) => format!(
                "an argument of `{}(…)` at line {} reads `{slot}`",
                shown(callee),
                call.line
            ),
            (Some((callee, call)), None) => format!(
                "`{}` (called at line {}) reads `{slot}`",
                shown(callee),
                call.line
            ),
        };
        let assigns = match w.call {
            None => format!("`{action}` assigns at line {}", w.span.line),
            Some((callee, call)) => format!(
                "`{}` (called at line {}) assigns at line {}",
                shown(callee),
                call.line,
                w.span.line
            ),
        };
        let mut related = vec![Related {
            span: w.span,
            note: format!("`{slot}` is assigned here"),
        }];
        if let Some((_, call)) = w.call {
            related.push(Related {
                span: call,
                note: made_in(action, w.call, w.span),
            });
        }
        AnalyzeError {
            id: "analyze-read-after-assign",
            message: format!(
                "{reads}, which {assigns}; {reader} sees the value `{slot}` had when the action started: writes land when the action ends. Pass the value it should see: a `let` bound before line {} keeps the starting value, and the value assigned at line {} gives the new one",
                w.top.line, w.span.line
            ),
            span: at,
            related,
        }
    }
}

/// The fields `target = S(target, f=…, g=…)` replaces; `None` for any other
/// value.
pub(super) fn copied<'a>(target: &str, expr: &'a Expr) -> Option<BTreeSet<&'a str>> {
    let Expr::Call(_, args, _) = expr else {
        return None;
    };
    let (Some(Expr::Ident(from, _)), rest) = (args.first(), args.get(1..)?) else {
        return None;
    };
    if from != target {
        return None;
    }
    rest.iter()
        .map(|a| match a {
            Expr::NamedArg(field, _, _) => Some(field.as_str()),
            _ => None,
        })
        .collect()
}

/// The slots `e` reads, outside the binders in force and written in it,
/// each with the field read of it when it is a record's (`s.f`).
pub(super) fn slot_reads<'e>(
    e: &'e Expr,
    slots: &BTreeSet<&str>,
    bound: &mut Vec<&'e str>,
    out: &mut Vec<(&'e str, Span, Option<&'e str>)>,
) {
    match e {
        Expr::Ident(n, span) => {
            if slots.contains(n.as_str()) && !bound.contains(&n.as_str()) {
                out.push((n, *span, None));
            }
        }
        Expr::Member(x, field, _) if matches!(&**x, Expr::Ident(..)) => {
            let at = out.len();
            slot_reads(x, slots, bound, out);
            if let Some(read) = out.get_mut(at) {
                read.2 = Some(field);
            }
        }
        // A settled value: the pending map changes after the body runs.
        Expr::Call(name, _, _) if name == "pending" => {}
        _ => {
            for (x, binds) in e.scoped_operands() {
                let depth = bound.len();
                bound.extend(binds.iter());
                slot_reads(x, slots, bound, out);
                bound.truncate(depth);
            }
        }
    }
}

/// Every read, in an action of the expanded root, of a slot another frame
/// assigns on a path to it: the one rule's cross-frame case, a warning.
pub(super) fn check(c: &Component) -> Vec<AnalyzeError> {
    let slots: std::rc::Rc<BTreeSet<&str>> = std::rc::Rc::new(
        c.states
            .iter()
            .map(|s| s.name.as_str())
            .chain(c.mutations.iter().map(|m| m.name.as_str()))
            .collect(),
    );
    let mut errors = Vec::new();
    for a in &c.actions {
        if !has_call(&a.body) {
            continue;
        }
        let mut walk = Walk {
            action: &a.name,
            slots: std::rc::Rc::clone(&slots),
            frame: (0, None),
            frames: 0,
            top: a.span,
            read: BTreeSet::new(),
            errors: Vec::new(),
        };
        walk.block(
            &a.body,
            &mut Guard::new(),
            &mut Written::default(),
            &mut Vec::new(),
        );
        // A callee expanded in two callers repeats its warning at one read.
        for e in walk.errors {
            if !errors.iter().any(|x: &AnalyzeError| x.span == e.span) {
                errors.push(e);
            }
        }
    }
    errors
}

fn has_call(body: &[Stmt]) -> bool {
    let mut stack = vec![body];
    while let Some(stmts) = stack.pop() {
        for s in stmts {
            match s {
                Stmt::Call { .. } => return true,
                Stmt::If {
                    then, otherwise, ..
                } => {
                    if !otherwise.is_empty() {
                        stack.push(otherwise);
                    }
                    if !then.is_empty() {
                        stack.push(then);
                    }
                }
                Stmt::Match { some, none, .. } => {
                    if !none.is_empty() {
                        stack.push(none);
                    }
                    if !some.1.is_empty() {
                        stack.push(&some.1);
                    }
                }
                _ => {}
            }
        }
    }
    false
}
