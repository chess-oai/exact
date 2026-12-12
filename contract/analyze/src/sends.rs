//! @ref LLP 1088 D8 (flashcards F4) — a mutation keeps one reply: a second
//! send forgets the first's in-flight reply (LLP 1016 D5), so two sends to
//! one mutation on one path through an action are refused, not warned of.
//!
//! It runs on the root's actions with every call expanded (a caller and
//! its callees are one commit, LLP 1089 D6), and names the calls a send is
//! made through. The walk is path-sensitive, over the body's statements (`Action::effects`
//! flattens branches): each `if`/`match` arm starts from what the paths
//! into it may have sent, and the branch leaves their union, so exclusive
//! arms pass while an arm's send followed by another after the branch is
//! refused. Sequential `if`s whose conditions cannot both hold are
//! exclusive too — a key handler's `if k == "1" …` then `if k == "2" …` —
//! when each tests one name against literals (`k == "m" or k == "M"`, alone
//! or as a conjunct of an `and`), the literals differ, and nothing assigns
//! or sends that name between them. A `match` binder and an outer name
//! with the same spelling have distinct facts (LLP 1089 D3).
//!
//! A `queue` mutation is exempt (LLP 1092 D6): its sends wait in order and
//! each reply reaches its `then`. So is a `parallel` one (LLP 1161.000 D2):
//! its sends run together and each reply lands.

use super::{AnalyzeError, Related};
use contract_syntax::{BinOp, Component, Expr, MutationMode, Span, Stmt};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What a path's enclosing conditions say: each tested name is one of these
/// literals.
pub(super) type Guard = Vec<(Tested, BTreeSet<String>)>;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Tested {
    path: String,
    // Calls already rename binders; the span distinguishes matches within a frame.
    binder: Option<Span>,
}

/// Two guards no one evaluation can satisfy both of.
pub(super) fn exclusive(a: &Guard, b: &Guard) -> bool {
    a.iter().any(|(name, values)| {
        b.iter()
            .any(|(other, given)| name == other && values.is_disjoint(given))
    })
}

/// What `cond` being true says of the names it tests.
pub(super) fn facts(cond: &Expr) -> Guard {
    fn path(e: &Expr) -> Option<String> {
        match e {
            Expr::Ident(n, _) => Some(n.clone()),
            Expr::Member(inner, field, _) => Some(format!("{}.{field}", path(inner)?)),
            _ => None,
        }
    }
    fn literal(e: &Expr) -> Option<String> {
        match e {
            Expr::Str(s, _) => Some(format!("{s:?}")),
            Expr::Number(n, _) => Some(n.to_string()),
            Expr::Bool(b, _) => Some(b.to_string()),
            _ => None,
        }
    }
    // `name ∈ literals`, from `==` and `or`.
    fn one_of(e: &Expr) -> Option<(String, BTreeSet<String>)> {
        match e {
            Expr::Binary(BinOp::Eq, a, b, _) => {
                let (p, l) = match (path(a), literal(b)) {
                    (Some(p), Some(l)) => (p, l),
                    _ => (path(b)?, literal(a)?),
                };
                Some((p, BTreeSet::from([l])))
            }
            Expr::Binary(BinOp::Or, a, b, _) => {
                let (pa, mut la) = one_of(a)?;
                let (pb, lb) = one_of(b)?;
                (pa == pb).then(|| {
                    la.extend(lb);
                    (pa, la)
                })
            }
            _ => None,
        }
    }
    let mut out = Guard::new();
    match cond {
        Expr::Binary(BinOp::And, a, b, _) => {
            out.extend(facts(a));
            out.extend(facts(b));
        }
        _ => out.extend(one_of(cond).map(|(path, values)| (Tested { path, binder: None }, values))),
    }
    out
}

pub(super) fn scoped_facts(cond: &Expr, binders: &[(&str, Span)]) -> Guard {
    let mut guard = facts(cond);
    for (tested, _) in &mut guard {
        tested.binder = binders
            .iter()
            .rev()
            .find(|(name, _)| tested.path.split('.').next() == Some(*name))
            .map(|(_, span)| *span);
    }
    guard
}

/// The call a statement is made in: the callee and the call's span, or
/// the action's own body.
pub(super) type Frame<'a> = Option<(&'a str, Span)>;

/// A send: where, the guard it was made under, the call it is made in, and
/// whether an `if` or `match` arm encloses it.
type SendEntry<'a> = (Span, Guard, Frame<'a>, bool);

enum SentOp<'a> {
    Push(&'a str),
    Mutate(&'a str, usize, Guard),
    Clear(&'a str, usize, SendEntry<'a>),
    Arm(&'a str, usize, bool),
}

/// Per-mutation sends with rollback across exclusive branch arms and an index
/// of entries whose guards mention non-binder slots so `changed` skips value-`match` arms.
#[derive(Default)]
struct Sent<'a> {
    entries: BTreeMap<&'a str, Vec<Option<SendEntry<'a>>>>,
    slot_facts: Vec<(&'a str, usize)>,
    log: Vec<SentOp<'a>>,
}

fn guard_mentions_slot(guard: &Guard, name: &str) -> bool {
    guard
        .iter()
        .any(|(tested, _)| tested.binder.is_none() && tested.path.split('.').next() == Some(name))
}

fn guard_has_slot_fact(guard: &Guard) -> bool {
    guard.iter().any(|(tested, _)| tested.binder.is_none())
}

fn forget_guard(name: &str, guard: &mut Guard) {
    guard.retain(|(tested, _)| {
        tested.binder.is_some() || tested.path.split('.').next() != Some(name)
    });
}

impl<'a> Sent<'a> {
    fn first_non_exclusive(&self, target: &str, guard: &Guard) -> Option<&SendEntry<'a>> {
        self.entries
            .get(target)?
            .iter()
            .flatten()
            .find(|(_, g, _, _)| !exclusive(g, guard))
    }

    fn push(&mut self, target: &'a str, entry: SendEntry<'a>) {
        let list = self.entries.entry(target).or_default();
        let idx = list.len();
        if guard_has_slot_fact(&entry.1) {
            self.slot_facts.push((target, idx));
        }
        list.push(Some(entry));
        self.log.push(SentOp::Push(target));
    }

    fn changed(&mut self, name: &str, guard: &mut Guard) {
        forget_guard(name, guard);
        for &(target, idx) in &self.slot_facts {
            let Some(Some((_, g, _, _))) =
                self.entries.get_mut(target).and_then(|v| v.get_mut(idx))
            else {
                continue;
            };
            if guard_mentions_slot(g, name) {
                let old = g.clone();
                forget_guard(name, g);
                self.log.push(SentOp::Mutate(target, idx, old));
            }
        }
    }

    fn mark(&self) -> usize {
        self.log.len()
    }

    fn rollback(
        &mut self,
        mark: usize,
        additions: &mut BTreeMap<&'a str, Vec<SendEntry<'a>>>,
        mutated_base: &mut HashMap<(&'a str, usize), usize>,
    ) {
        let mut arm_pushed: BTreeMap<&'a str, Vec<SendEntry<'a>>> = BTreeMap::new();
        let mut arm_mutated: HashMap<(&'a str, usize), Option<SendEntry<'a>>> = HashMap::new();
        while self.log.len() > mark {
            match self.log.pop().expect("above mark") {
                SentOp::Push(target) => {
                    let list = self.entries.get_mut(target).expect("pushed target");
                    let idx = list.len() - 1;
                    if self.slot_facts.last() == Some(&(target, idx)) {
                        self.slot_facts.pop();
                    }
                    let popped = list.pop().expect("pushed entry");
                    let final_entry = match arm_mutated.remove(&(target, idx)) {
                        Some(state) => state,
                        None => popped,
                    };
                    if let Some(entry) = final_entry {
                        arm_pushed.entry(target).or_default().push(entry);
                    }
                }
                SentOp::Mutate(target, idx, old_guard) => {
                    let list = self.entries.get_mut(target).expect("mutated target");
                    if idx < list.len() {
                        if let Some(cur) = list[idx].as_mut() {
                            arm_mutated
                                .entry((target, idx))
                                .or_insert_with(|| Some(cur.clone()));
                            cur.1 = old_guard;
                        }
                    }
                }
                SentOp::Clear(target, idx, old_entry) => {
                    let list = self.entries.get_mut(target).expect("cleared target");
                    if idx < list.len() {
                        arm_mutated.entry((target, idx)).or_insert(None);
                        list[idx] = Some(old_entry);
                    }
                }
                SentOp::Arm(target, idx, old_armed) => {
                    let list = self.entries.get_mut(target).expect("armed target");
                    if idx < list.len() {
                        if let Some(cur) = list[idx].as_mut() {
                            arm_mutated
                                .entry((target, idx))
                                .or_insert_with(|| Some(cur.clone()));
                            cur.3 = old_armed;
                        }
                    }
                }
            }
        }
        for (target, mut pushed) in arm_pushed {
            pushed.reverse();
            additions.entry(target).or_default().extend(pushed);
        }
        for ((target, idx), final_state) in arm_mutated {
            let base = self.entries[target][idx].as_ref();
            if base != final_state.as_ref() {
                *mutated_base.entry((target, idx)).or_insert(0) += 1;
                if let Some(entry) = final_state {
                    additions.entry(target).or_default().push(entry);
                }
            }
        }
    }

    fn commit(
        &mut self,
        additions: BTreeMap<&'a str, Vec<SendEntry<'a>>>,
        mutated_base: HashMap<(&'a str, usize), usize>,
        total_arms: usize,
    ) {
        for ((target, idx), count) in mutated_base {
            if count == total_arms {
                if let Some(old) = self.entries.get_mut(target).and_then(|v| v[idx].take()) {
                    self.log.push(SentOp::Clear(target, idx, old));
                }
            }
        }
        for (target, added) in additions {
            let mut existing: HashMap<(Span, Guard, Frame<'a>), usize> = self
                .entries
                .get(target)
                .into_iter()
                .flat_map(|v| v.iter().enumerate())
                .filter_map(|(i, e)| e.as_ref().map(|(s, g, f, _)| ((*s, g.clone(), *f), i)))
                .collect();
            for (span, guard, frame, armed) in added {
                let key = (span, guard, frame);
                if let Some(&idx) = existing.get(&key) {
                    let list = self.entries.get_mut(target).expect("existing target");
                    if let Some(cur) = list[idx].as_mut() {
                        if !cur.3 && armed {
                            self.log.push(SentOp::Arm(target, idx, cur.3));
                            cur.3 = true;
                        }
                    }
                } else {
                    let (span, guard, frame) = key;
                    let idx = self.entries.entry(target).or_default().len();
                    existing.insert((span, guard.clone(), frame), idx);
                    self.push(target, (span, guard, frame, armed));
                }
            }
        }
    }
}

/// Where a send or an assignment is made, for a refusal: in the action's
/// own body, or in the call it is made through.
pub(super) fn made_in(action: &str, frame: Frame<'_>, at: Span) -> String {
    match frame {
        None => format!("in `{action}` at line {}", at.line),
        Some((callee, call)) => format!(
            "in `{}` (called at line {})",
            contract_syntax::inline::calls::shown(callee),
            call.line
        ),
    }
}

struct Walk<'a> {
    c: &'a Component,
    action: &'a str,
    /// The call being walked, innermost.
    frame: Frame<'a>,
    /// The `if` and `match` arms around the statement being walked.
    arms: usize,
    binders: Vec<(&'a str, Span)>,
    /// The slots the action assigns anywhere, its calls included.
    assigns: BTreeSet<&'a str>,
    errors: Vec<AnalyzeError>,
}

/// Every name `stmts` assigns, on any path, through calls too.
fn assigned<'a>(stmts: &'a [Stmt], into: &mut BTreeSet<&'a str>) {
    for stmt in Stmt::walk(stmts) {
        if let Stmt::Assign { target, .. } | Stmt::Forget { target, .. } = stmt {
            into.insert(target);
        }
    }
}

impl<'a> Walk<'a> {
    /// The block's statements on every path, from `guard` and what was sent
    /// before it; `guard` leaves holding what still holds after the block.
    fn block(&mut self, stmts: &'a [Stmt], guard: &mut Guard, sent: &mut Sent<'a>) {
        for stmt in stmts {
            match stmt {
                Stmt::Send { target, span, .. } => {
                    let mutation = self.c.mutations.iter().find(|m| &m.name == target);
                    // @ref LLP 1092 D2, LLP 1161.000 D2 — a queue's sends
                    // each wait their turn, a parallel one's run together:
                    // none forgets another's reply.
                    if mutation.is_some_and(|m| m.mode != MutationMode::Newest) {
                        continue;
                    }
                    if let Some((first, _, frame, armed)) = sent.first_non_exclusive(target, guard)
                    {
                        // A lifted child's names as it wrote them.
                        let shown = contract_syntax::inline::calls::shown;
                        let written = target.as_str();
                        let target = shown(target);
                        let reaches = match mutation {
                            Some(m) => match &m.then {
                                Some((then, _)) => format!("`then {}`", shown(then)),
                                None => format!("`{target}`"),
                            },
                            None => format!("`{target}`"),
                        };
                        let action = contract_syntax::inline::calls::shown(self.action);
                        // The fix names `queue` (LLP 1092 D6) unless the
                        // action also assigns the slot: a reply it means to
                        // drop, which a queue would land anyway (D4).
                        let fix = if self.assigns.contains(written) {
                            "send once, or use a mutation per request".to_string()
                        } else {
                            format!("send once, use a mutation per request, or declare `mutation {target} … queue` to run both in order")
                        };
                        // Through a call, the refusal names the calls (LLP
                        // 1089 D6): neither body shows both sends.
                        // A send in an arm: say why both can run (chess #2).
                        let message = if *armed || self.arms > 0 {
                            let both = if frame.is_none() && self.frame.is_none() {
                                format!("at lines {} and {}", first.line, span.line)
                            } else {
                                format!(
                                    "{} and {}",
                                    made_in(action, *frame, *first),
                                    made_in(action, self.frame, *span)
                                )
                            };
                            let fix = if self.assigns.contains(written) {
                                "send once, make the sends arms of one `if … else if`, or use a mutation per request".to_string()
                            } else {
                                format!("send once, make the sends arms of one `if … else if`, use a mutation per request, or declare `mutation {target} … queue` to run both in order")
                            };
                            format!(
                                "`{action}` sends `{target}` twice on one path, {both}: every `if` is read as one that can run, unless the two sends are arms of one `if`/`else` or `match`, or sit in `if`s testing one unchanged name against different literals. Only the last send's reply reaches {reaches} (LLP 1016 D5): {fix}"
                            )
                        } else if frame.is_none() && self.frame.is_none() {
                            let mut fix = fix;
                            fix[..1].make_ascii_uppercase();
                            format!(
                                "`{action}` sends `{target}` twice; only the last send's reply reaches {reaches} (LLP 1016 D5). {fix}"
                            )
                        } else {
                            format!(
                                "`{action}` sends `{target}` twice on one path: {} and {}. Only the last send's reply reaches {reaches} (LLP 1016 D5): {fix}",
                                made_in(action, *frame, *first),
                                made_in(action, self.frame, *span)
                            )
                        };
                        self.errors.push(AnalyzeError {
                            id: "analyze-send-twice",
                            message,
                            span: *span,
                            related: vec![Related {
                                span: *first,
                                note: format!("`{target}` is sent here first"),
                            }],
                        });
                    }
                    sent.push(target, (*span, guard.clone(), self.frame, self.arms > 0));
                    sent.changed(target, guard);
                }
                Stmt::Call {
                    action, body, span, ..
                } => {
                    let outer = self.frame.replace((action, *span));
                    self.block(body, guard, sent);
                    self.frame = outer;
                }
                Stmt::Assign { target, .. } | Stmt::Forget { target, .. } => {
                    sent.changed(target, guard)
                }
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    let base_guard = guard.clone();
                    let mark = sent.mark();
                    let mut additions = BTreeMap::new();
                    let mut mutated_base = HashMap::new();
                    let mut total_arms = 0usize;
                    let (mut cond, mut then, mut otherwise) =
                        (cond, then.as_slice(), otherwise.as_slice());
                    self.arms += 1;
                    loop {
                        let mut inner = base_guard.clone();
                        inner.extend(scoped_facts(cond, &self.binders));
                        self.block(then, &mut inner, sent);
                        guard.retain(|f| inner.contains(f));
                        sent.rollback(mark, &mut additions, &mut mutated_base);
                        total_arms += 1;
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
                            self.block(otherwise, &mut outer, sent);
                            guard.retain(|f| outer.contains(f));
                            sent.rollback(mark, &mut additions, &mut mutated_base);
                            total_arms += 1;
                            break;
                        }
                    }
                    self.arms -= 1;
                    sent.commit(additions, mutated_base, total_arms);
                }
                Stmt::Match {
                    some, none, span, ..
                } => {
                    let mark = sent.mark();
                    let mut additions = BTreeMap::new();
                    let mut mutated_base = HashMap::new();
                    let (mut a, mut b) = (guard.clone(), guard.clone());
                    self.arms += 1;
                    self.binders.push((&some.0, *span));
                    self.block(&some.1, &mut a, sent);
                    self.binders.pop();
                    sent.rollback(mark, &mut additions, &mut mutated_base);
                    self.block(none, &mut b, sent);
                    sent.rollback(mark, &mut additions, &mut mutated_base);
                    self.arms -= 1;
                    sent.commit(additions, mutated_base, 2);
                    guard.retain(|f| a.contains(f) && b.contains(f));
                }
                Stmt::Let { .. } | Stmt::Command { .. } | Stmt::Refresh { .. } => {}
            }
        }
    }
}

/// Every action's second send to one mutation on one path.
pub(super) fn check(c: &Component) -> Vec<AnalyzeError> {
    let mut errors = Vec::new();
    for a in &c.actions {
        let mut assigns = BTreeSet::new();
        assigned(&a.body, &mut assigns);
        let mut walk = Walk {
            c,
            action: &a.name,
            frame: None,
            arms: 0,
            binders: Vec::new(),
            assigns,
            errors: Vec::new(),
        };
        walk.block(&a.body, &mut Guard::new(), &mut Sent::default());
        // A callee expanded at a call repeats its own refusal there.
        for e in walk.errors {
            if !errors.iter().any(|x: &AnalyzeError| x.span == e.span) {
                errors.push(e);
            }
        }
    }
    errors
}

/// A send or an assignment of a mutation on some path: where, the guard it
/// was made under, and the call it is made in.
type MadeEntry<'a> = (Span, Guard, Frame<'a>);

enum MadeOp<'a> {
    Push(&'a str),
    Mutate(&'a str, usize, Guard),
}

#[derive(Default)]
struct Made<'a> {
    entries: BTreeMap<&'a str, Vec<MadeEntry<'a>>>,
    index: BTreeMap<&'a str, HashMap<(Span, Frame<'a>), Vec<usize>>>,
    slot_facts: Vec<(&'a str, usize)>,
    log: Vec<MadeOp<'a>>,
}

impl<'a> Made<'a> {
    fn first_non_exclusive(&self, target: &str, guard: &Guard) -> Option<&MadeEntry<'a>> {
        self.entries
            .get(target)?
            .iter()
            .find(|(_, g, _)| !exclusive(g, guard))
    }

    fn push(&mut self, target: &'a str, entry: MadeEntry<'a>) {
        let list = self.entries.entry(target).or_default();
        let idx = list.len();
        if guard_has_slot_fact(&entry.1) {
            self.slot_facts.push((target, idx));
        }
        self.index
            .entry(target)
            .or_default()
            .entry((entry.0, entry.2))
            .or_default()
            .push(idx);
        list.push(entry);
        self.log.push(MadeOp::Push(target));
    }

    fn moved(&mut self, name: &str) {
        for &(target, idx) in &self.slot_facts {
            let Some((_, g, _)) = self.entries.get_mut(target).and_then(|v| v.get_mut(idx)) else {
                continue;
            };
            if guard_mentions_slot(g, name) {
                let old = g.clone();
                forget_guard(name, g);
                self.log.push(MadeOp::Mutate(target, idx, old));
            }
        }
    }

    fn mark(&self) -> usize {
        self.log.len()
    }

    fn rollback(
        &mut self,
        mark: usize,
        out: &mut Vec<(&'a str, MadeEntry<'a>)>,
        intersections: &mut HashMap<(&'a str, usize), Guard>,
    ) {
        let start = out.len();
        let mut touched: HashMap<(&'a str, usize), Guard> = HashMap::new();
        while self.log.len() > mark {
            match self.log.pop().expect("above mark") {
                MadeOp::Push(target) => {
                    let list = self.entries.get_mut(target).expect("pushed target");
                    let idx = list.len() - 1;
                    if self.slot_facts.last() == Some(&(target, idx)) {
                        self.slot_facts.pop();
                    }
                    let mut entry = list.pop().expect("pushed entry");
                    if let Some(final_guard) = touched.remove(&(target, idx)) {
                        entry.1 = final_guard;
                    }
                    if let Some(map) = self.index.get_mut(target) {
                        if let std::collections::hash_map::Entry::Occupied(mut e) =
                            map.entry((entry.0, entry.2))
                        {
                            let pos = e.get_mut().pop();
                            debug_assert_eq!(pos, Some(idx));
                            if e.get().is_empty() {
                                e.remove();
                            }
                        }
                    }
                    out.push((target, entry));
                }
                MadeOp::Mutate(target, idx, old_guard) => {
                    let list = self.entries.get_mut(target).expect("mutated target");
                    if idx < list.len() {
                        touched
                            .entry((target, idx))
                            .or_insert_with(|| list[idx].1.clone());
                        list[idx].1 = old_guard;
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
        additions: Vec<(&'a str, MadeEntry<'a>)>,
        intersections: HashMap<(&'a str, usize), Guard>,
    ) {
        for ((target, idx), keep) in intersections {
            let current = &mut self.entries.get_mut(target).expect("target")[idx].1;
            if current.iter().any(|f| !keep.contains(f)) {
                let old = current.clone();
                current.retain(|f| keep.contains(f));
                self.log.push(MadeOp::Mutate(target, idx, old));
            }
        }
        for (target, entry) in additions {
            if let Some(&idx) = self
                .index
                .get(target)
                .and_then(|m| m.get(&(entry.0, entry.2)))
                .and_then(|v| v.first())
            {
                let current = &mut self.entries.get_mut(target).expect("target")[idx].1;
                if current.iter().any(|f| !entry.1.contains(f)) {
                    let old = current.clone();
                    current.retain(|f| entry.1.contains(f));
                    self.log.push(MadeOp::Mutate(target, idx, old));
                }
            } else {
                self.push(target, entry);
            }
        }
    }
}

struct Both<'a> {
    c: &'a Component,
    action: &'a str,
    frame: Frame<'a>,
    binders: Vec<(&'a str, Span)>,
    /// One warning per mutation an action.
    said: BTreeSet<&'a str>,
    out: Vec<AnalyzeError>,
}

impl<'a> Both<'a> {
    fn block(
        &mut self,
        stmts: &'a [Stmt],
        guard: &mut Guard,
        sent: &mut Made<'a>,
        assigned: &mut Made<'a>,
    ) {
        for stmt in stmts {
            match stmt {
                Stmt::Send { target, span, .. } => {
                    if self.newest_wins(target) {
                        self.meet(target, *span, guard, assigned, "sends", "assigns");
                        sent.push(target, (*span, guard.clone(), self.frame));
                    }
                    forget_guard(target, guard);
                    sent.moved(target);
                    assigned.moved(target);
                }
                Stmt::Assign { target, span, .. } | Stmt::Forget { target, span } => {
                    if self.newest_wins(target) {
                        self.meet(target, *span, guard, sent, "assigns", "sends");
                        assigned.push(target, (*span, guard.clone(), self.frame));
                    }
                    forget_guard(target, guard);
                    sent.moved(target);
                    assigned.moved(target);
                }
                Stmt::Call {
                    action, body, span, ..
                } => {
                    let outer = self.frame.replace((action, *span));
                    self.block(body, guard, sent, assigned);
                    self.frame = outer;
                }
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    let base_guard = guard.clone();
                    let (sent_mark, assigned_mark) = (sent.mark(), assigned.mark());
                    let (mut sent_add, mut assigned_add) = (Vec::new(), Vec::new());
                    let (mut sent_int, mut assigned_int) = (HashMap::new(), HashMap::new());
                    let (mut cond, mut then, mut otherwise) =
                        (cond, then.as_slice(), otherwise.as_slice());
                    loop {
                        let mut inner = base_guard.clone();
                        inner.extend(scoped_facts(cond, &self.binders));
                        self.block(then, &mut inner, sent, assigned);
                        guard.retain(|f| inner.contains(f));
                        sent.rollback(sent_mark, &mut sent_add, &mut sent_int);
                        assigned.rollback(assigned_mark, &mut assigned_add, &mut assigned_int);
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
                            self.block(otherwise, &mut outer, sent, assigned);
                            guard.retain(|f| outer.contains(f));
                            sent.rollback(sent_mark, &mut sent_add, &mut sent_int);
                            assigned.rollback(assigned_mark, &mut assigned_add, &mut assigned_int);
                            break;
                        }
                    }
                    sent.commit(sent_add, sent_int);
                    assigned.commit(assigned_add, assigned_int);
                }
                Stmt::Match {
                    some, none, span, ..
                } => {
                    let (sent_mark, assigned_mark) = (sent.mark(), assigned.mark());
                    let (mut sent_add, mut assigned_add) = (Vec::new(), Vec::new());
                    let (mut sent_int, mut assigned_int) = (HashMap::new(), HashMap::new());
                    let (mut a, mut b) = (guard.clone(), guard.clone());
                    self.binders.push((&some.0, *span));
                    self.block(&some.1, &mut a, sent, assigned);
                    self.binders.pop();
                    sent.rollback(sent_mark, &mut sent_add, &mut sent_int);
                    assigned.rollback(assigned_mark, &mut assigned_add, &mut assigned_int);
                    self.block(none, &mut b, sent, assigned);
                    sent.rollback(sent_mark, &mut sent_add, &mut sent_int);
                    assigned.rollback(assigned_mark, &mut assigned_add, &mut assigned_int);
                    sent.commit(sent_add, sent_int);
                    assigned.commit(assigned_add, assigned_int);
                    guard.retain(|f| a.contains(f) && b.contains(f));
                }
                Stmt::Let { .. } | Stmt::Command { .. } | Stmt::Refresh { .. } => {}
            }
        }
    }

    /// A newest-wins mutation: an assignment forgets its request in flight.
    fn newest_wins(&self, name: &str) -> bool {
        (self.c.mutations.iter()).any(|m| m.name == name && m.mode == MutationMode::Newest)
    }

    /// `target` is sent (or assigned) here, after being assigned (or sent)
    /// on a path here: say what the runner does with both, once an action.
    fn meet(
        &mut self,
        target: &'a str,
        at: Span,
        guard: &Guard,
        earlier: &Made<'a>,
        this: &str,
        that: &str,
    ) {
        let Some((first, _, frame)) = earlier.first_non_exclusive(target, guard) else {
            return;
        };
        if !self.said.insert(target) {
            return;
        }
        let action = contract_syntax::inline::calls::shown(self.action);
        let target = contract_syntax::inline::calls::shown(target);
        let (first_where, this_where) = (
            made_in(action, *frame, *first),
            made_in(action, self.frame, at),
        );
        self.out.push(AnalyzeError {
            id: "analyze-send-assigned",
            message: format!(
                "`{action}` both sends `{target}` and assigns it on one path: it {that} {first_where} and {this} {this_where}. A send is asked when the action runs; once the writes land, a request still in flight for a mutation the action assigned is forgotten and its reply dropped, and `{target}` keeps the assigned value (LLP 1016 D5), whichever line comes first. To clear an old result before a retry, keep the send and hide the result while `pending({target})`; to sign out, forget the sign-in mutation here and send the logout through a mutation of its own; to dismiss an answer, assign alone"
            ),
            span: at,
            related: vec![Related {
                span: *first,
                note: format!("`{target}` is {} here", if that == "sends" { "sent" } else { "assigned" }),
            }],
        });
    }
}

/// @ref LLP 1035.005.002 C1 — every action that both sends a newest-wins
/// mutation and assigns it on one path, through calls too, in either order:
/// a warning, once a mutation an action. In 1,029 bake-off builds no action
/// did; the one in the apps is Weird Castle's logout, which means it.
pub(super) fn send_assigned(c: &Component) -> Vec<AnalyzeError> {
    let mut out: Vec<AnalyzeError> = Vec::new();
    for a in &c.actions {
        let mut walk = Both {
            c,
            action: &a.name,
            frame: None,
            binders: Vec::new(),
            said: BTreeSet::new(),
            out: Vec::new(),
        };
        walk.block(
            &a.body,
            &mut Guard::new(),
            &mut Made::default(),
            &mut Made::default(),
        );
        for e in walk.out {
            if !out.iter().any(|x| x.span == e.span) {
                out.push(e);
            }
        }
    }
    out
}
