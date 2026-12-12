//! @ref LLP 1092 D8, D9 — a gated or keyed task's gate, key and computed
//! `after` delay are read at commits, not as the clock moves: one that reads
//! `performanceNow()`, directly, through a derive, through a `fn` body, or
//! through an enclosing view binding, is refused (`analyze-task-gate-clock`).

use super::AnalyzeError;
use contract_syntax::{Component, Expr, FnDecl, Node, Owner, Span, Stmt, TaskKind};
use contract_types::Shapes;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// Every gate, key or computed `after` delay of `c`'s tasks that reads the clock.
pub(super) fn check(
    c: &Component,
    task_owners: &[Owner],
    fns: &[FnDecl],
    shapes: &Shapes,
) -> Vec<AnalyzeError> {
    let mut errors = change_cycles(c);
    let frames = arm_bindings(c, task_owners, fns, shapes);
    for (i, t) in c.tasks.iter().enumerate() {
        let frame = match task_owners.get(i) {
            Some(Owner::Arm { tag, arm }) => {
                frames.get(&(*tag, *arm)).map_or(&[][..], Vec::as_slice)
            }
            _ => &[],
        };
        for (what, e) in [
            ("gate", t.gate.as_ref()),
            ("key", t.key.as_ref()),
            ("delay", t.is_computed_delay().then_some(&t.timer.0)),
        ] {
            let Some(e) = e else { continue };
            let mut seen = BTreeSet::new();
            if let Some(at) = clock(e, c, fns, shapes, &mut seen, &BTreeSet::new(), frame, true) {
                let why = if what == "delay" {
                    "A computed `after` delay is read when the task arms or its `key=` changes, not as the clock moves, and cannot read `performanceNow()`. Compute the delay in milliseconds from state or data rather than from the clock"
                } else {
                    "A gate is read at commits, not as the clock moves, so an `after` gated on `performanceNow()` cannot be dropped before it fires, and an `every` stops up to an interval late. Gate on state (`toast != \"\"`) and let `after(5000, …)` measure the time"
                };
                errors.push(AnalyzeError {
                    id: "analyze-task-gate-clock",
                    message: format!(
                        "`task {}`'s {what} reads `performanceNow()`{}. {why}",
                        shown(&t.name),
                        at.text()
                    ),
                    span: e.span(),
                    related: Vec::new(),
                });
            }
        }
    }
    // @ref LLP 1125 D2 — a sequence's gate and key as a task's; its `play`
    // arguments are re-read after every commit, not as the clock moves, so
    // one that reads the clock would change at commits only.
    for q in &c.sequences {
        let options = q
            .options
            .iter()
            .map(|(name, e, _)| (name.as_str(), Some(e)));
        let gates = [("gate", q.gate.as_ref()), ("key", q.key.as_ref())];
        let play = [("tracks", Some(&q.tracks))].into_iter().chain(options);
        for (what, e) in gates.into_iter().chain(play) {
            let Some(e) = e else { continue };
            let mut seen = BTreeSet::new();
            let Some(at) = clock(e, c, fns, shapes, &mut seen, &BTreeSet::new(), &[], true) else {
                continue;
            };
            let gate = matches!(what, "gate" | "key");
            let through = at.text();
            errors.push(AnalyzeError {
                id: if gate { "analyze-task-gate-clock" } else { "analyze-sequence-clock" },
                message: if gate {
                    format!("`sequence {}`'s {what} reads `performanceNow()`{through}. A gate is read at commits, not as the clock moves; gate on state (`playing`)", shown(&q.name))
                } else {
                    format!("`sequence {}`'s `{what}` reads `performanceNow()`{through}. `play`'s arguments are re-read at commits, not as the clock moves; the runner times each step from the beat, so say where in the pattern a step falls (`beat=`), not when", shown(&q.name))
                },
                span: e.span(),
                related: Vec::new(),
            });
        }
    }
    errors
}

#[derive(Clone)]
enum Through {
    Direct,
    Derive(String),
    Fn(String),
}

impl Through {
    fn text(&self) -> String {
        match self {
            Through::Direct => String::new(),
            Through::Derive(d) => format!(" through `{d}`"),
            Through::Fn(f) => format!(" through `fn {f}`"),
        }
    }
}

/// Clock dependency of a view binding: clean (`Clean`), whole-value (`All`),
/// O(1) derive/fn attribution (`Via`), or per-field record dependencies
/// (`Record`), so selecting an independent field (`r.ms` on
/// `Row(ms=250, stamp=performanceNow())`) does not taint the task and shared
/// derive/fn DAGs stay linear in size.
///
/// Invariants:
/// - `Clean` is the unique representation with no clock dependency anywhere.
/// - `Record` has at least one non-`Clean` descendant, and `rest` is `Clean`
///   or `All` (never `Record` or `Via`).
/// - `Via` wraps only `Record`.
enum ClockVal {
    Clean,
    All(Through),
    Via(Through, Rc<ClockVal>),
    Record {
        fields: BTreeMap<String, Rc<ClockVal>>,
        rest: Rc<ClockVal>,
    },
}

type RecordParts<'a> = (
    Option<&'a Through>,
    &'a BTreeMap<String, Rc<ClockVal>>,
    &'a Rc<ClockVal>,
);
type JoinMemo =
    BTreeMap<(*const ClockVal, *const ClockVal), (Rc<ClockVal>, Rc<ClockVal>, Rc<ClockVal>)>;
type FnMemo<'a> = BTreeMap<(&'a str, Vec<*const ClockVal>), (Vec<Rc<ClockVal>>, Rc<ClockVal>)>;

impl ClockVal {
    fn from_hit(hit: Option<Through>, clean: &Rc<Self>) -> Rc<Self> {
        match hit {
            Some(via) => Rc::new(Self::All(via)),
            None => Rc::clone(clean),
        }
    }

    fn record(
        mut fields: BTreeMap<String, Rc<Self>>,
        rest: Rc<Self>,
        clean: &Rc<Self>,
    ) -> Rc<Self> {
        debug_assert!(matches!(*rest, Self::Clean | Self::All(_)));
        if matches!(*rest, Self::Clean) {
            fields.retain(|_, v| !matches!(**v, Self::Clean));
            if fields.is_empty() {
                return Rc::clone(clean);
            }
        } else if fields.is_empty() {
            return rest;
        }
        Rc::new(Self::Record { fields, rest })
    }

    fn with_through(val: &Rc<Self>, via: Through) -> Rc<Self> {
        match val.as_ref() {
            Self::Clean => Rc::clone(val),
            Self::All(_) => Rc::new(Self::All(via)),
            Self::Via(_, inner) => Rc::new(Self::Via(via, Rc::clone(inner))),
            Self::Record { .. } => Rc::new(Self::Via(via, Rc::clone(val))),
        }
    }

    fn project(val: &Rc<Self>, field: &str) -> Rc<Self> {
        match val.as_ref() {
            Self::Clean | Self::All(_) => Rc::clone(val),
            Self::Via(via, inner) => Self::with_through(&Self::project(inner, field), via.clone()),
            Self::Record { fields, rest } => fields
                .get(field)
                .map_or_else(|| Self::project(rest, field), Rc::clone),
        }
    }

    fn any(&self) -> Option<Through> {
        match self {
            Self::Clean => None,
            Self::All(hit) | Self::Via(hit, _) => Some(hit.clone()),
            Self::Record { .. } => Self::any_in(self, &mut BTreeSet::new()),
        }
    }

    fn any_in(&self, seen: &mut BTreeSet<*const Self>) -> Option<Through> {
        if !seen.insert(self as *const Self) {
            return None;
        }
        match self {
            Self::Clean => None,
            Self::All(hit) | Self::Via(hit, _) => Some(hit.clone()),
            Self::Record { fields, rest } => fields
                .values()
                .find_map(|v| v.any_in(seen))
                .or_else(|| rest.any_in(seen)),
        }
    }

    fn unpack_record(&self) -> Option<RecordParts<'_>> {
        match self {
            Self::Record { fields, rest } => Some((None, fields, rest)),
            Self::Via(via, inner) => match inner.as_ref() {
                Self::Record { fields, rest } => Some((Some(via), fields, rest)),
                _ => {
                    debug_assert!(false, "Via wraps only Record");
                    None
                }
            },
            Self::Clean | Self::All(_) => None,
        }
    }

    fn join(a: Rc<Self>, b: Rc<Self>, clean: &Rc<Self>, memo: &mut JoinMemo) -> Rc<Self> {
        if Rc::ptr_eq(&a, &b) {
            return a;
        }
        match (a.as_ref(), b.as_ref()) {
            (Self::Clean, _) => return b,
            (_, Self::Clean) => return a,
            (Self::All(_), _) => return a,
            (_, Self::All(_)) => return b,
            _ => {}
        }
        let key = (Rc::as_ptr(&a), Rc::as_ptr(&b));
        if let Some((_, _, hit)) = memo.get(&key) {
            return Rc::clone(hit);
        }
        let (va, fa, ra) = a.unpack_record().expect("record or via");
        let (vb, fb, rb) = b.unpack_record().expect("record or via");
        let lift = |via: Option<&Through>, v: &Rc<Self>| match via {
            Some(t) => Self::with_through(v, t.clone()),
            None => Rc::clone(v),
        };
        let mut fields = BTreeMap::new();
        let keys: BTreeSet<&str> = fa.keys().chain(fb.keys()).map(String::as_str).collect();
        for k in keys {
            let lhs = lift(va, fa.get(k).unwrap_or(ra));
            let rhs = lift(vb, fb.get(k).unwrap_or(rb));
            fields.insert(k.to_string(), Self::join(lhs, rhs, clean, memo));
        }
        let rest = Self::join(lift(va, ra), lift(vb, rb), clean, memo);
        let out = Self::record(fields, rest, clean);
        memo.insert(key, (a, b, Rc::clone(&out)));
        out
    }
}

type Frame<'a> = Vec<(&'a str, Rc<ClockVal>)>;

struct ClockCx<'a> {
    c: &'a Component,
    fns: &'a [FnDecl],
    shapes: &'a Shapes,
    clean: Rc<ClockVal>,
    derives: BTreeMap<&'a str, Rc<ClockVal>>,
    // Retain key `Rc`s alongside each memo entry so their addresses stay unique
    // for the lifetime of `ClockCx` and cannot be reused by a later allocation.
    fn_cache: FnMemo<'a>,
    active_derives: BTreeSet<&'a str>,
    active_fns: BTreeSet<&'a str>,
    join_memo: JoinMemo,
}

impl<'a> ClockCx<'a> {
    fn new(c: &'a Component, fns: &'a [FnDecl], shapes: &'a Shapes) -> Self {
        Self {
            c,
            fns,
            shapes,
            clean: Rc::new(ClockVal::Clean),
            derives: BTreeMap::new(),
            fn_cache: BTreeMap::new(),
            active_derives: BTreeSet::new(),
            active_fns: BTreeSet::new(),
            join_memo: BTreeMap::new(),
        }
    }

    fn join(&mut self, a: Rc<ClockVal>, b: Rc<ClockVal>) -> Rc<ClockVal> {
        ClockVal::join(a, b, &self.clean, &mut self.join_memo)
    }

    fn clock_of(
        &self,
        e: &'a Expr,
        frame: &[(&'a str, Rc<ClockVal>)],
        allow_derives: bool,
    ) -> Option<Through> {
        clock(
            e,
            self.c,
            self.fns,
            self.shapes,
            &mut BTreeSet::new(),
            &BTreeSet::new(),
            frame,
            allow_derives,
        )
    }

    fn fn_frame(
        &mut self,
        f: &'a FnDecl,
        args: &'a [Expr],
        frame: &[(&'a str, Rc<ClockVal>)],
        allow_derives: bool,
    ) -> Frame<'a> {
        f.params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let val = match args.get(i) {
                    Some(a) => self.clock_val(a, frame, allow_derives),
                    None => Rc::clone(&self.clean),
                };
                (p.name.as_str(), val)
            })
            .collect()
    }

    fn option_presence_clock(
        &mut self,
        e: &'a Expr,
        frame: &[(&'a str, Rc<ClockVal>)],
        allow_derives: bool,
    ) -> Option<Through> {
        match e {
            Expr::Typed(inner, _, _) => self.option_presence_clock(inner, frame, allow_derives),
            Expr::Some(..) | Expr::None(_) => None,
            Expr::Ternary(cond, a, b, _) => self
                .clock_of(cond, frame, allow_derives)
                .or_else(|| self.option_presence_clock(a, frame, allow_derives))
                .or_else(|| self.option_presence_clock(b, frame, allow_derives)),
            Expr::Call(name, args, _) => {
                let Some(f) = self.fns.iter().find(|f| &f.name == name) else {
                    return self.clock_of(e, frame, allow_derives);
                };
                if !self.active_fns.insert(f.name.as_str()) {
                    return None;
                }
                let callee_frame = self.fn_frame(f, args, frame, allow_derives);
                let hit = self
                    .option_presence_clock(&f.body, &callee_frame, false)
                    .map(|_| Through::Fn(shown(name)));
                self.active_fns.remove(f.name.as_str());
                hit
            }
            _ => self.clock_of(e, frame, allow_derives),
        }
    }

    fn list_len_clock(
        &mut self,
        e: &'a Expr,
        frame: &[(&'a str, Rc<ClockVal>)],
        allow_derives: bool,
    ) -> Option<Through> {
        match e {
            Expr::Typed(inner, _, _) => self.list_len_clock(inner, frame, allow_derives),
            Expr::List(..) => None,
            Expr::Ternary(cond, a, b, _) => self
                .clock_of(cond, frame, allow_derives)
                .or_else(|| self.list_len_clock(a, frame, allow_derives))
                .or_else(|| self.list_len_clock(b, frame, allow_derives)),
            Expr::Call(name, args, _) => {
                let Some(f) = self.fns.iter().find(|f| &f.name == name) else {
                    return self.clock_of(e, frame, allow_derives);
                };
                if !self.active_fns.insert(f.name.as_str()) {
                    return None;
                }
                let callee_frame = self.fn_frame(f, args, frame, allow_derives);
                let hit = self
                    .list_len_clock(&f.body, &callee_frame, false)
                    .map(|_| Through::Fn(shown(name)));
                self.active_fns.remove(f.name.as_str());
                hit
            }
            _ => self.clock_of(e, frame, allow_derives),
        }
    }

    fn clock_val(
        &mut self,
        e: &'a Expr,
        frame: &[(&'a str, Rc<ClockVal>)],
        allow_derives: bool,
    ) -> Rc<ClockVal> {
        if let Some((obj, field)) = member_access(e, self.shapes) {
            let base = self.clock_val(obj, frame, allow_derives);
            return ClockVal::project(&base, field);
        }
        match e {
            Expr::Typed(inner, _, _) | Expr::Some(inner, _) => {
                self.clock_val(inner, frame, allow_derives)
            }
            Expr::Ident(name, _) => {
                if let Some((_, val)) = frame.iter().rev().find(|(n, _)| *n == name.as_str()) {
                    return Rc::clone(val);
                }
                if !allow_derives {
                    return Rc::clone(&self.clean);
                }
                if let Some(val) = self.derives.get(name.as_str()) {
                    return Rc::clone(val);
                }
                if let Some(d) = self.c.derives.iter().find(|d| d.name == *name) {
                    if !self.active_derives.insert(name.as_str()) {
                        return Rc::clone(&self.clean);
                    }
                    let raw = self.clock_val(&d.expr, &[], true);
                    let val = ClockVal::with_through(&raw, Through::Derive(shown(name)));
                    self.active_derives.remove(name.as_str());
                    self.derives.insert(name.as_str(), Rc::clone(&val));
                    return val;
                }
                Rc::clone(&self.clean)
            }
            Expr::Call(name, args, _)
                if contract_types::records::is_record_call(name, self.shapes) =>
            {
                let (mut fields, rest) = match contract_types::records::base(args) {
                    Some(base) => {
                        let b = self.clock_val(base, frame, allow_derives);
                        match b.unpack_record() {
                            Some((via, bf, br)) => {
                                let lift = |v: &Rc<ClockVal>| match via {
                                    Some(t) => ClockVal::with_through(v, t.clone()),
                                    None => Rc::clone(v),
                                };
                                (
                                    bf.iter().map(|(k, v)| (k.clone(), lift(v))).collect(),
                                    lift(br),
                                )
                            }
                            None => (BTreeMap::new(), b),
                        }
                    }
                    None => (BTreeMap::new(), Rc::clone(&self.clean)),
                };
                for a in args {
                    if let Expr::NamedArg(field, value, _) = a {
                        fields.insert(field.clone(), self.clock_val(value, frame, allow_derives));
                    }
                }
                ClockVal::record(fields, rest, &self.clean)
            }
            Expr::Call(name, args, _) if self.fns.iter().any(|f| &f.name == name) => {
                let f = self.fns.iter().find(|f| &f.name == name).unwrap();
                let callee_frame = self.fn_frame(f, args, frame, allow_derives);
                let key = (
                    f.name.as_str(),
                    callee_frame.iter().map(|(_, v)| Rc::as_ptr(v)).collect(),
                );
                if let Some((_, hit)) = self.fn_cache.get(&key) {
                    return Rc::clone(hit);
                }
                if !self.active_fns.insert(f.name.as_str()) {
                    return Rc::clone(&self.clean);
                }
                let raw = self.clock_val(&f.body, &callee_frame, false);
                let val = ClockVal::with_through(&raw, Through::Fn(shown(name)));
                self.active_fns.remove(f.name.as_str());
                let held: Vec<Rc<ClockVal>> = callee_frame.into_iter().map(|(_, v)| v).collect();
                self.fn_cache.insert(key, (held, Rc::clone(&val)));
                val
            }
            Expr::Ternary(cond, a, b, _) => {
                if let Some(hit) = self.clock_of(cond, frame, allow_derives) {
                    return Rc::new(ClockVal::All(hit));
                }
                let va = self.clock_val(a, frame, allow_derives);
                let vb = self.clock_val(b, frame, allow_derives);
                self.join(va, vb)
            }
            Expr::Let {
                name, value, body, ..
            } => {
                let val = self.clock_val(value, frame, allow_derives);
                let mut next = frame.to_vec();
                next.push((name.as_str(), val));
                self.clock_val(body, &next, allow_derives)
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                if let Some(hit) = self.option_presence_clock(subject, frame, allow_derives) {
                    return Rc::new(ClockVal::All(hit));
                }
                let inner = self.clock_val(subject, frame, allow_derives);
                let mut next = frame.to_vec();
                next.push((var.as_str(), inner));
                let va = self.clock_val(some, &next, allow_derives);
                let vb = self.clock_val(none, frame, allow_derives);
                self.join(va, vb)
            }
            _ => ClockVal::from_hit(self.clock_of(e, frame, allow_derives), &self.clean),
        }
    }

    fn list_item_val(
        &mut self,
        e: &'a Expr,
        frame: &[(&'a str, Rc<ClockVal>)],
        allow_derives: bool,
    ) -> Rc<ClockVal> {
        match e {
            Expr::Typed(inner, _, _) => self.list_item_val(inner, frame, allow_derives),
            Expr::List(items, _) => items.iter().fold(Rc::clone(&self.clean), |acc, item| {
                let val = self.clock_val(item, frame, allow_derives);
                self.join(acc, val)
            }),
            Expr::Ternary(cond, a, b, _) => {
                if let Some(hit) = self.clock_of(cond, frame, allow_derives) {
                    return Rc::new(ClockVal::All(hit));
                }
                let va = self.list_item_val(a, frame, allow_derives);
                let vb = self.list_item_val(b, frame, allow_derives);
                self.join(va, vb)
            }
            Expr::Let {
                name, value, body, ..
            } => {
                let val = self.clock_val(value, frame, allow_derives);
                let mut next = frame.to_vec();
                next.push((name.as_str(), val));
                self.list_item_val(body, &next, allow_derives)
            }
            Expr::Call(name, args, _) if self.fns.iter().any(|f| &f.name == name) => {
                let f = self.fns.iter().find(|f| &f.name == name).unwrap();
                if !self.active_fns.insert(f.name.as_str()) {
                    return Rc::clone(&self.clean);
                }
                let callee_frame = self.fn_frame(f, args, frame, allow_derives);
                let raw = self.list_item_val(&f.body, &callee_frame, false);
                let val = ClockVal::with_through(&raw, Through::Fn(shown(name)));
                self.active_fns.remove(f.name.as_str());
                val
            }
            _ => ClockVal::from_hit(self.clock_of(e, frame, allow_derives), &self.clean),
        }
    }
}

/// Record field access, including `.length` resolved as a record member by the
/// type checker (`Shapes::reads_length_field`, LLP 1116.015 D2).
fn member_access<'a>(e: &'a Expr, shapes: &Shapes) -> Option<(&'a Expr, &'a str)> {
    match e {
        Expr::Member(obj, field, _) => Some((obj, field.as_str())),
        Expr::Call(name, args, span)
            if name == "length" && args.len() == 1 && shapes.reads_length_field(*span) =>
        {
            Some((&args[0], "length"))
        }
        _ => None,
    }
}

/// Collect each region arm's enclosing `match` and `for` bindings, computing
/// each binding's clock dependency once in its enclosing scope.
fn arm_bindings<'a>(
    c: &'a Component,
    task_owners: &[Owner],
    fns: &'a [FnDecl],
    shapes: &'a Shapes,
) -> BTreeMap<(u32, u8), Frame<'a>> {
    let mut out = BTreeMap::new();
    if !task_owners.iter().any(|o| matches!(o, Owner::Arm { .. })) {
        return out;
    }
    let mut cx = ClockCx::new(c, fns, shapes);
    for _ in Node::walk_with(&c.view, Vec::new(), |node, stack| match node {
        Node::When { tag, .. } => {
            out.insert((*tag, 0), stack.clone());
            out.insert((*tag, 1), stack.clone());
            [Some(stack.clone()), Some(stack.clone())]
        }
        Node::Match {
            tag, subject, some, ..
        } => {
            let mut first = stack.clone();
            let val = cx.clock_val(subject, stack, true);
            first.push((some.0.as_str(), val));
            out.insert((*tag, 0), first.clone());
            out.insert((*tag, 1), stack.clone());
            [Some(first), Some(stack.clone())]
        }
        Node::Each {
            tag,
            var,
            index,
            list,
            ..
        } => {
            let mut first = stack.clone();
            let item = cx.list_item_val(list, stack, true);
            first.push((var.as_str(), item));
            if let Some(idx) = index.as_deref() {
                let len = cx.list_len_clock(list, stack, true);
                first.push((idx, ClockVal::from_hit(len, &cx.clean)));
            }
            out.insert((*tag, 0), first.clone());
            [Some(first), None]
        }
        _ => [Some(stack.clone()), None],
    }) {}
    out
}

fn member_in_frame<'a>(
    mut e: &'a Expr,
    bound: &BTreeSet<&'a str>,
    frame: &[(&'a str, Rc<ClockVal>)],
    shapes: &Shapes,
) -> Option<Rc<ClockVal>> {
    let mut fields = Vec::new();
    loop {
        if let Expr::Typed(inner, _, _) = e {
            e = inner;
            continue;
        }
        if let Some((obj, field)) = member_access(e, shapes) {
            fields.push(field);
            e = obj;
            continue;
        }
        if let Expr::Ident(name, _) = e {
            if !bound.contains(name.as_str()) {
                let mut val = Rc::clone(&frame.iter().rev().find(|(n, _)| *n == name.as_str())?.1);
                for field in fields.into_iter().rev() {
                    val = ClockVal::project(&val, field);
                }
                return Some(val);
            }
        }
        return None;
    }
}

/// Where `e` reads the clock, if it does: `performanceNow()` itself, or the first
/// derive or `fn` whose value does (following view bindings in `frame` back to
/// their subjects, including per-field projections of record bindings).
#[allow(clippy::too_many_arguments)]
fn clock<'a>(
    e: &'a Expr,
    c: &'a Component,
    fns: &'a [FnDecl],
    shapes: &Shapes,
    seen: &mut BTreeSet<(&'static str, &'a str)>,
    bound: &BTreeSet<&'a str>,
    frame: &[(&'a str, Rc<ClockVal>)],
    allow_derives: bool,
) -> Option<Through> {
    if let Some((obj, _)) = member_access(e, shapes) {
        if let Some(val) = member_in_frame(e, bound, frame, shapes) {
            return val.any();
        }
        return clock(obj, c, fns, shapes, seen, bound, frame, allow_derives);
    }
    match e {
        Expr::Call(name, args, _)
            if name == "performanceNow"
                && args.is_empty()
                && !fns.iter().any(|f| f.name == "performanceNow") =>
        {
            Some(Through::Direct)
        }
        Expr::Call(name, args, _) => {
            if let Some(f) = fns.iter().find(|f| &f.name == name) {
                if seen.insert(("fn", &f.name)) {
                    let locals = f.params.iter().map(|p| p.name.as_str()).collect();
                    if clock(&f.body, c, fns, shapes, seen, &locals, &[], false).is_some() {
                        return Some(Through::Fn(shown(name)));
                    }
                }
            }
            args.iter()
                .find_map(|a| clock(a, c, fns, shapes, seen, bound, frame, allow_derives))
        }
        Expr::Ident(name, _) if !bound.contains(name.as_str()) => {
            if let Some((_, val)) = frame.iter().rev().find(|(n, _)| *n == name.as_str()) {
                return val.any();
            }
            if allow_derives && seen.insert(("derive", name)) {
                if let Some(d) = c.derives.iter().find(|d| d.name == *name) {
                    // A derive's inputs belong to its declaration, not the caller's locals.
                    return clock(&d.expr, c, fns, shapes, seen, &BTreeSet::new(), &[], true)
                        .map(|_| Through::Derive(shown(name)));
                }
            }
            None
        }
        _ => e.scoped_operands().find_map(|(x, binds)| {
            if binds.is_empty() {
                return clock(x, c, fns, shapes, seen, bound, frame, allow_derives);
            }
            let mut locals = bound.clone();
            locals.extend(binds.iter());
            clock(x, c, fns, shapes, seen, &locals, frame, allow_derives)
        }),
    }
}

/// A name as written: a lifted child's `name#N` without its suffix.
fn shown(name: &str) -> String {
    name.split('#').next().unwrap_or(name).to_string()
}

/// A change action cannot feed its own trigger, even through another change
/// task, derive, resource argument, called action, or mutation's `then`.
fn change_cycles(c: &Component) -> Vec<AnalyzeError> {
    let tasks: Vec<_> = c
        .tasks
        .iter()
        .filter(|t| t.kind == TaskKind::Change)
        .collect();
    if tasks.is_empty() {
        return Vec::new();
    }
    let names: BTreeSet<&str> = c
        .states
        .iter()
        .map(|s| s.name.as_str())
        .chain(c.derives.iter().map(|d| d.name.as_str()))
        .chain(c.resources.iter().map(|r| r.name.as_str()))
        .chain(c.mutations.iter().map(|m| m.name.as_str()))
        .collect();
    fn inputs<'a>(
        e: &'a Expr,
        names: &BTreeSet<&str>,
        out: &mut BTreeSet<&'a str>,
        bound: &[&'a str],
    ) {
        let mut found = Vec::new();
        trigger_reads(e, names, &mut bound.to_vec(), &mut found);
        out.extend(found.into_iter().map(|(n, _, _)| n));
    }
    let reads: Vec<_> = tasks
        .iter()
        .map(|t| {
            let mut read = BTreeSet::new();
            for e in t.gate.iter().chain(t.key.iter()) {
                inputs(e, &names, &mut read, &[]);
            }
            loop {
                let before = read.len();
                for d in &c.derives {
                    if read.contains(d.name.as_str()) {
                        inputs(&d.expr, &names, &mut read, &[]);
                    }
                }
                for r in &c.resources {
                    if !read.contains(r.name.as_str()) {
                        continue;
                    }
                    let bound: Vec<_> = r.each.iter().map(|e| e.item.as_str()).collect();
                    for e in &r.args {
                        inputs(e, &names, &mut read, &bound);
                    }
                    if let Some(e) = &r.gate {
                        inputs(e, &names, &mut read, &[]);
                    }
                    if let Some(each) = &r.each {
                        inputs(&each.list, &names, &mut read, &[]);
                        if let Some(e) = &each.key {
                            inputs(e, &names, &mut read, &bound);
                        }
                    }
                }
                if read.len() == before {
                    break;
                }
            }
            read
        })
        .collect();
    // `sends` holds the mutations a body sends. Only a send runs a mutation's refreshes and
    // `then`; assigning its result slot writes the slot and nothing more.
    fn effects<'a>(body: &'a [Stmt], out: &mut BTreeSet<&'a str>, sends: &mut BTreeSet<&'a str>) {
        for s in Stmt::walk(body) {
            match s {
                Stmt::Send { target, .. } => {
                    out.insert(target);
                    sends.insert(target);
                }
                Stmt::Assign { target, .. }
                | Stmt::Forget { target, .. }
                | Stmt::Refresh { target, .. } => {
                    out.insert(target);
                }
                _ => {}
            }
        }
    }
    let writes: Vec<_> = tasks
        .iter()
        .map(|t| {
            let mut out = BTreeSet::new();
            let mut sends = BTreeSet::new();
            if let Some(a) = c.actions.iter().find(|a| a.name == t.timer.1) {
                effects(&a.body, &mut out, &mut sends);
            }
            let mut seen = BTreeSet::new();
            loop {
                let before = seen.len();
                for m in &c.mutations {
                    if !sends.contains(m.name.as_str()) || !seen.insert(m.name.as_str()) {
                        continue;
                    }
                    out.extend(m.refreshes.iter().map(|(n, _)| n.as_str()));
                    if let Some((name, _)) = &m.then {
                        if let Some(a) = c.actions.iter().find(|a| &a.name == name) {
                            effects(&a.body, &mut out, &mut sends);
                        }
                    }
                }
                if seen.len() == before {
                    break;
                }
            }
            out
        })
        .collect();
    let edges: Vec<Vec<usize>> = writes
        .iter()
        .map(|written| {
            reads
                .iter()
                .enumerate()
                .filter_map(|(i, read)| (!written.is_disjoint(read)).then_some(i))
                .collect()
        })
        .collect();
    let mut errors = Vec::new();
    for (start, task) in tasks.iter().enumerate() {
        let mut pending = edges[start].clone();
        let mut visited = BTreeSet::new();
        while let Some(i) = pending.pop() {
            if i == start {
                errors.push(AnalyzeError { id: "analyze-change-cycle",
                    message: format!("`task {}` can change its own gate or key through its action or another change task. Use a derive for pure values; a change action must not write or refresh an input of its trigger", shown(&task.name)),
                    span: task.span, related: Vec::new() });
                break;
            }
            if visited.insert(i) {
                pending.extend(&edges[i]);
            }
        }
    }
    errors
}

fn trigger_reads<'e>(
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
            trigger_reads(x, slots, bound, out);
            if let Some(read) = out.get_mut(at) {
                read.2 = Some(field);
            }
        }
        _ => {
            for (x, binds) in e.scoped_operands() {
                let depth = bound.len();
                bound.extend(binds.iter());
                trigger_reads(x, slots, bound, out);
                bound.truncate(depth);
            }
        }
    }
}
