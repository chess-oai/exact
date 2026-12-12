//! Action composition (LLP 1089): an action calls an action of its own
//! component, an `action` prop or an injected action, as a statement, where
//! any statement may stand. A host command keeps its name (D1). A call is
//! its callee's statements expanded in place (D2): one commit, every
//! statement reading the state as the action found it, the writes landing
//! in statement order. LLP 1017 §11's tail call is one case of it.
//!
//! Expansion runs in three steps:
//!
//! 1. [`expand_file`], before any component is checked: a call of the same
//!    component becomes a [`Stmt::Call`] holding the callee's statements,
//!    each in its own component's scope (D7). Its parameters are `let`s of
//!    the call's arguments; every name the callee binds is renamed apart.
//! 2. [`resolve`], after lifting: a prop or inject call, which lifting marked
//!    with the action the prop or the `provide` named ([`MARK`]), becomes the
//!    same, the owner's lifted statements run in the owner's scope.
//! 3. [`hygiene`], after the type pass: a caller's own parameters and
//!    binders are renamed apart, so no callee's read of the component's
//!    names is captured by one of them where lowering puts the callee.
//!    The type pass reads the authored names first, so its refusals of a
//!    `let` speak in them.
//!
//! A call's body is closed over its caller's names: only the arguments,
//! and the parameters' `let`s that bind them, are the caller's expressions.
//! Cycles are refused (D4), and so is a body that grows past [`LIMIT`]
//! statements, as soon as it does.

use super::subst::rename_stmts;
use crate::ast::{Action, Component, Expr, File, Stmt};
use crate::parser::SyntaxError;
use crate::{Span, HOST_COMMANDS};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// A prop or inject call between lifting and [`resolve`]: the action the
/// prop named, after this prefix (`@` cannot begin an authored name), on a
/// [`Stmt::Call`] with no body yet.
pub const MARK: &str = "@call:";

/// The statements one action may grow to as its calls expand (D4).
pub const LIMIT: usize = 1024;

/// The prefix of a lifted action's capture parameters (`inline.rs`).
const CAPTURE: &str = "@capture:";

/// Every statement node in `body`, the arms' and the calls' included.
pub fn size(body: &[Stmt]) -> usize {
    Stmt::walk(body).count()
}

/// A statement `name(…)` whose name is both a host command and an action,
/// an `action` prop or an injected action of the component it is written
/// in (LLP 1089 D1, as amended 2026-10-05). It is refused at every
/// statement position, whatever its arguments, in a same-named action too:
/// a host command added later must never silently take a call over.
/// Declaring or binding such a name stays legal.
#[derive(Debug, Clone, PartialEq)]
pub struct Ambiguous {
    /// The call statement.
    pub span: Span,
    /// The name it calls.
    pub name: String,
    /// `action`, `action prop` or `injected action`.
    pub what: &'static str,
    /// The component it is written in.
    pub owner: String,
    /// Where that component declares the name.
    pub declared: Span,
}

impl Ambiguous {
    /// The refusal's id.
    pub const ID: &'static str = "syntax-call-ambiguous";

    /// What the refusal says.
    pub fn message(&self) -> String {
        let (name, owner, what) = (&self.name, &self.owner, self.what);
        let rename = match what {
            "action" => "Rename the action and update its bindings",
            "action prop" => "Rename the prop and update its bindings",
            _ => "Rename the inject and the `provide` that fills it",
        };
        format!(
            "`{name}()` names both a host command and {what} `{owner}.{name}`. {rename}. Call the renamed {what} to invoke it; keep `{name}()` to invoke the host command"
        )
    }
}

/// Every ambiguous call statement in `file`'s actions, each checked against
/// the component it is written in, before any expansion or lifting.
pub fn ambiguous(file: &File) -> Vec<Ambiguous> {
    let mut out = Vec::new();
    for c in &file.components {
        for a in &c.actions {
            for s in Stmt::walk(&a.body) {
                let Stmt::Command { name, span, .. } = s else {
                    continue;
                };
                if !HOST_COMMANDS.contains(&name.as_str()) {
                    continue;
                }
                // The primitive `action`, not a shape the file names so.
                let action = |p: &&crate::ast::Param| {
                    p.name == *name
                        && p.ty.as_ref().is_some_and(super::is_action)
                        && !file.shapes.iter().any(|s| s.name == "action")
                };
                let found = c
                    .actions
                    .iter()
                    .find(|a| a.name == *name)
                    .map(|a| ("action", a.span))
                    .or_else(|| c.props.iter().find(action).map(|p| ("action prop", p.span)))
                    .or_else(|| {
                        c.injects
                            .iter()
                            .find(action)
                            .map(|p| ("injected action", p.span))
                    });
                if let Some((what, declared)) = found {
                    out.push(Ambiguous {
                        span: *span,
                        name: name.clone(),
                        what,
                        owner: c.name.clone(),
                        declared,
                    });
                }
            }
        }
    }
    out
}

/// Whether a statement `name(…)` in `c`'s actions calls one of them.
fn calls_own(c: &Component, name: &str) -> bool {
    !HOST_COMMANDS.contains(&name) && c.actions.iter().any(|a| a.name == name)
}

/// Whether any statement of `body`, in a call's body too, is a call `want`
/// accepts.
fn any_call(body: &[Stmt], want: &dyn Fn(&Stmt) -> bool) -> bool {
    Stmt::walk(body).any(want)
}

/// The file with every same-component call expanded, each component's in
/// its own scope, and what could not be. Running it again changes nothing.
pub fn expand_file(file: &File) -> (Cow<'_, File>, Vec<SyntaxError>) {
    let records = super::record_constructors(file);
    let mut out = Cow::Borrowed(file);
    let mut errors = Vec::new();
    for (ci, c) in file.components.iter().enumerate() {
        let own = |s: &Stmt| matches!(s, Stmt::Command { name, .. } if calls_own(c, name));
        if !c.actions.iter().any(|a| any_call(&a.body, &own)) {
            continue;
        }
        let mut cx = Cx::for_actions(&c.actions, Some(c), &records, ('s', 'v'));
        for (ai, action) in c.actions.iter().enumerate() {
            if !any_call(&action.body, &own) {
                continue;
            }
            let body = cx.action(ai);
            out.to_mut().components[ci].actions[ai].body = body;
        }
        errors.extend(cx.errors);
    }
    dedup(&mut errors);
    (out, errors)
}

/// Resolve every marked prop and inject call in the lifted `actions`, in
/// place: the owner's statements, run where the call stands.
pub(super) fn resolve(
    actions: &mut [Action],
    records: &BTreeSet<String>,
    curried_args: &mut BTreeMap<String, (Expr, super::Owner)>,
    errors: &mut Vec<SyntaxError>,
) {
    let marked = |s: &Stmt| matches!(s, Stmt::Call { action, .. } if action.starts_with(MARK));
    if !actions.iter().any(|a| any_call(&a.body, &marked)) {
        curried_args.clear();
        return;
    }
    // Each caller reads the original bodies, even when its callee also calls a prop.
    let mut cx = Cx::for_actions(actions, None, records, ('t', 'u'));
    let mut resolved = Vec::new();
    for (i, action) in actions.iter().enumerate() {
        if any_call(&action.body, &marked) {
            resolved.push((i, cx.action(i)));
        }
    }
    curried_args.retain(|name, _| cx.curried_args.contains(name));
    let mut found = cx.errors;
    for (i, body) in resolved {
        actions[i].body = body;
    }
    dedup(&mut found);
    errors.extend(found);
}

/// Rename every caller's own parameters and binders apart (`name@c{k}`,
/// `name@b{k}`; expansion's are `@s`/`@v` and `@t`/`@u`), the arguments and the parameters' `let`s of its calls with
/// them. A callee reads the component's names in the caller's block, where
/// lowering puts it; renamed, no parameter, `let` or `match` binding of the
/// caller spells one of them.
///
/// `k` is drawn as LLP 1017 §11's tail call drew it, a caller's statements
/// and then each callee's, so a plan built before calls existed keeps its
/// parameters' names, and its bytes (LLP 1089 D8).
pub fn hygiene(actions: &mut [Action], records: &BTreeSet<String>) {
    let mut fresh = 0;
    for action in actions.iter_mut() {
        if !any_call(&action.body, &|s| matches!(s, Stmt::Call { .. })) {
            continue;
        }
        fresh += 1;
        let k = fresh;
        let mut map = BTreeMap::new();
        for p in action.params.iter_mut().filter(|p| !p.name.contains('@')) {
            let renamed = format!("{}@c{k}", p.name);
            map.insert(p.name.clone(), Expr::Ident(renamed.clone(), p.span));
            p.name = renamed;
        }
        action.body = rename_stmts(&action.body, &map, records, 'b', &mut fresh);
        fresh += drawn(&action.body);
    }
}

/// The names LLP 1017 §11's resolver drew for the calls in `body`: one for
/// each call's parameters, one for each binder of its body, and its own
/// calls' in turn.
fn drawn(body: &[Stmt]) -> u32 {
    fn binders(body: &[Stmt]) -> u32 {
        let mut count = 0;
        let mut stack = vec![body];
        while let Some(stmts) = stack.pop() {
            for s in stmts {
                match s {
                    Stmt::Let { .. } => count += 1,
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
                        count += 1;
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
        count
    }
    let mut count = 0;
    let mut stack = vec![body];
    while let Some(stmts) = stack.pop() {
        for s in stmts {
            match s {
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
                Stmt::Call { args, body, .. } => {
                    let own = &body[args.len().min(body.len())..];
                    count += 1 + binders(own);
                    if !own.is_empty() {
                        stack.push(own);
                    }
                }
                _ => {}
            }
        }
    }
    count
}

/// Keep one refusal per place: a cycle met from each action on it is one
/// cycle.
fn dedup(errors: &mut Vec<SyntaxError>) {
    let mut seen = BTreeSet::new();
    errors.retain(|e| seen.insert((e.span, e.id, e.message.clone())));
}

struct Cx<'a> {
    /// The actions a call may name: the component's (step 1), or the
    /// expanded root's (step 2).
    actions: &'a [Action],
    /// Step 1's component: a statement naming one of its actions is a call.
    /// Step 2 expands only the calls lifting marked.
    component: Option<&'a Component>,
    records: &'a BTreeSet<String>,
    /// The letters a callee's parameters and binders are renamed with:
    /// each step its own, so a name one step draws never spells another's.
    tags: (char, char),
    /// The actions on the way to this call, the caller first.
    path: Vec<String>,
    fresh: u32,
    /// The statements the action being expanded holds so far.
    size: usize,
    /// It passed [`LIMIT`]: no further call of it expands.
    over: bool,
    errors: Vec<SyntaxError>,
    curried_args: BTreeSet<String>,
    /// Each action's size were its calls expanded, measured for a refusal
    /// and kept for the next.
    sizes: BTreeMap<String, u128>,
    /// [`Cx::actions`] by name, the first of a name declared twice: the
    /// action a call of the name expands, and the one a refusal measures.
    named: BTreeMap<&'a str, &'a Action>,
    /// The action being expanded, by its place in [`Cx::actions`].
    root: usize,
    /// Each action a refusal found on the way to a call back, with the way
    /// on from it to that call, so the next refusal to reach it stops there.
    cycles: BTreeMap<String, Vec<String>>,
}

impl<'a> Cx<'a> {
    fn for_actions(
        actions: &'a [Action],
        component: Option<&'a Component>,
        records: &'a BTreeSet<String>,
        tags: (char, char),
    ) -> Self {
        let mut named = BTreeMap::new();
        for a in actions {
            named.entry(a.name.as_str()).or_insert(a);
        }
        Cx {
            actions,
            component,
            records,
            tags,
            path: Vec::new(),
            fresh: 0,
            size: 0,
            over: false,
            errors: Vec::new(),
            curried_args: BTreeSet::new(),
            sizes: BTreeMap::new(),
            named,
            root: 0,
            cycles: BTreeMap::new(),
        }
    }

    /// The action `name` calls, as expansion and a refusal both read it.
    fn callee(&self, name: &str) -> Option<&'a Action> {
        self.named.get(name).copied()
    }

    /// The body of the action at `root` with its calls expanded.
    fn action(&mut self, root: usize) -> Vec<Stmt> {
        let action = &self.actions[root];
        self.root = root;
        self.path = vec![action.name.clone()];
        self.size = size(&action.body);
        self.over = false;
        self.block(&action.body)
    }

    fn refuse(&mut self, id: &'static str, message: String, span: Span) {
        self.errors.push(SyntaxError {
            id,
            message,
            span,
            related: Vec::new(),
        });
    }

    /// A block with every call in it expanded, at every position: a call's
    /// own body too, where step 2 finds the prop calls of a callee of the
    /// same component.
    fn block(&mut self, body: &[Stmt]) -> Vec<Stmt> {
        body.iter().map(|s| self.stmt(s)).collect()
    }

    fn stmt(&mut self, stmt: &Stmt) -> Stmt {
        match stmt {
            Stmt::If {
                cond,
                then,
                otherwise,
                span,
            } => {
                let mut links = Vec::new();
                let (mut c, mut t, mut o, mut sp) =
                    (cond, then.as_slice(), otherwise.as_slice(), *span);
                let tail = loop {
                    links.push((c.clone(), self.block(t), sp));
                    if let [Stmt::If {
                        cond: nc,
                        then: nt,
                        otherwise: no,
                        span: nsp,
                    }] = o
                    {
                        c = nc;
                        t = nt.as_slice();
                        o = no.as_slice();
                        sp = *nsp;
                    } else {
                        break self.block(o);
                    }
                };
                let mut iter = links.into_iter().rev();
                let (last_c, last_t, last_sp) = iter.next().expect("at least one link");
                iter.fold(
                    Stmt::If {
                        cond: last_c,
                        then: last_t,
                        otherwise: tail,
                        span: last_sp,
                    },
                    |next, (cond, then, span)| Stmt::If {
                        cond,
                        then,
                        otherwise: vec![next],
                        span,
                    },
                )
            }
            Stmt::Match {
                subject,
                some,
                none,
                span,
            } => Stmt::Match {
                subject: subject.clone(),
                some: (some.0.clone(), self.block(&some.1)),
                none: self.block(none),
                span: *span,
            },
            Stmt::Command { name, args, span }
                if self.component.is_some_and(|c| calls_own(c, name)) =>
            {
                self.call(name, args.clone(), args.len(), None, *span)
            }
            Stmt::Call {
                action,
                args,
                authored,
                binding,
                span,
                ..
            } if action.starts_with(MARK) => self.call(
                &action[MARK.len()..],
                args.clone(),
                *authored,
                *binding,
                *span,
            ),
            Stmt::Call {
                action,
                args,
                body,
                authored,
                curried,
                binding,
                span,
            } if self.component.is_none() => {
                self.path.push(action.clone());
                let body = self.block(body);
                self.path.pop();
                Stmt::Call {
                    action: action.clone(),
                    args: args.clone(),
                    body,
                    authored: *authored,
                    curried: *curried,
                    binding: *binding,
                    span: *span,
                }
            }
            other => other.clone(),
        }
    }

    /// The call of `target` with `args` (`authored` of them the call's own,
    /// the rest held where the action was passed): the callee's parameters
    /// as `let`s of the arguments, then its statements, every name it binds
    /// renamed apart and its own calls expanded in turn. A call that cannot
    /// be expanded keeps no body: its refusal is made here, or by the type
    /// pass from its counts.
    fn call(
        &mut self,
        target: &str,
        args: Vec<Expr>,
        authored: usize,
        binding: Option<Span>,
        span: Span,
    ) -> Stmt {
        let callee = self.callee(target);
        let captures = callee.map_or(0, |c| {
            c.params
                .iter()
                .take_while(|p| p.name.starts_with(CAPTURE))
                .count()
        });
        let curried = (args.len() - authored).saturating_sub(captures);
        for arg in args.iter().skip(captures).take(curried) {
            if let Expr::Ident(name, _) = arg {
                self.curried_args.insert(name.clone());
            }
        }
        let body = self.body(callee, target, &args, span);
        Stmt::Call {
            action: target.to_string(),
            args,
            body,
            authored,
            curried,
            binding,
            span,
        }
    }

    fn body(
        &mut self,
        callee: Option<&Action>,
        target: &str,
        args: &[Expr],
        span: Span,
    ) -> Vec<Stmt> {
        let Some(callee) = callee else {
            // "?" is expansion's stand-in for an action prop already refused at the use site.
            if target != "?" {
                self.refuse(
                    "syntax-call-target",
                    format!("`{target}` is not an action"),
                    span,
                );
            }
            return Vec::new();
        };
        if self.over {
            return Vec::new();
        }
        if self.path.iter().any(|p| p == target) {
            let mut way: Vec<&str> = self.path.iter().map(|p| shown(p)).collect();
            way.push(shown(target));
            let message = format!(
                "calling `{}` comes back to an action already on the way: {}; an action never calls itself, directly or through others",
                shown(target),
                way.join(" → ")
            );
            self.refuse("syntax-call-cycle", message, span);
            return Vec::new();
        }
        // An arity the type pass refuses (`type-call-arity`), from the counts.
        if args.len() != callee.params.len() {
            return Vec::new();
        }
        self.size += callee.params.len() + size(&callee.body);
        if self.size > LIMIT {
            self.over = true;
            let message = self.oversize(target);
            self.refuse("syntax-call-size", message, span);
            return Vec::new();
        }
        self.fresh += 1;
        let k = self.fresh;
        let tag = self.tags.0;
        let renamed = |p: &str| format!("{p}@{tag}{k}");
        let map: BTreeMap<String, Expr> = callee
            .params
            .iter()
            .map(|p| (p.name.clone(), Expr::Ident(renamed(&p.name), p.span)))
            .collect();
        let own = rename_stmts(
            &callee.body,
            &map,
            self.records,
            self.tags.1,
            &mut self.fresh,
        );
        self.path.push(target.to_string());
        let inner = self.block(&own);
        self.path.pop();
        let mut body: Vec<Stmt> = callee
            .params
            .iter()
            .zip(args)
            .map(|(p, arg)| Stmt::Let {
                name: renamed(&p.name),
                // A `none` or `[]` is typed by the parameter's declaration,
                // as a use's argument is by its prop's, so the callee's
                // reads of it are not reads of `?`.
                expr: match &p.ty {
                    Some(ty) if super::untyped_leaf(arg) => {
                        Expr::Typed(Box::new(arg.clone()), ty.clone(), arg.span())
                    }
                    _ => arg.clone(),
                },
                span,
            })
            .collect();
        body.extend(inner);
        body
    }
}

/// A body measured with its calls expanded: the statements it holds
/// itself, a call counting one, and each call's callee, the size of its
/// copy and where the call is written.
struct Measured {
    own: u128,
    calls: Vec<(String, u128, Span)>,
}

/// The actions on the way to a call, as expansion's [`Cx::path`] holds
/// them, with a count of each for a lookup that does not walk them all.
struct Way {
    names: Vec<String>,
    count: BTreeMap<String, usize>,
}

impl Way {
    fn from_root(root: &str) -> Self {
        let mut way = Way {
            names: Vec::new(),
            count: BTreeMap::new(),
        };
        way.step_on(root);
        way
    }

    fn step_on(&mut self, name: &str) {
        self.names.push(name.to_string());
        *self.count.entry(name.to_string()).or_default() += 1;
    }

    fn step_off(&mut self) {
        if let Some(name) = self.names.pop() {
            if let Some(n) = self.count.get_mut(&name) {
                *n -= 1;
            }
        }
    }

    fn on_way(&self, name: &str) -> bool {
        self.count.get(name).is_some_and(|n| *n > 0)
    }

    /// The way, then `on`, the way on from its last action to a call back
    /// to one already on it, cut at the first action met twice.
    fn back_to(&self, on: &[String]) -> Vec<String> {
        let mut seen = BTreeSet::new();
        let mut way = Vec::new();
        for name in self.names.iter().chain(on) {
            way.push(name.clone());
            if !seen.insert(name.as_str()) {
                break;
            }
        }
        way
    }
}

impl<'a> Cx<'a> {
    /// The refusal of the action being expanded, which passed [`LIMIT`] at
    /// a call of `target`: the size it would expand to, and the actions it
    /// calls, the largest share first. An action that reaches a call back
    /// to one on the way would grow without end, and is told so instead.
    fn oversize(&mut self, target: &str) -> String {
        let actions = self.actions;
        let root = &actions[self.root];
        let target = shown(target);
        let measured = match self.measured(root) {
            Ok(measured) => measured,
            Err(cycle) => {
                let cycle: Vec<&str> = cycle.iter().map(|n| shown(n)).collect();
                return format!(
                    "`{}` grows past {LIMIT} statements as its calls expand, at this call of `{target}`, and calls an action already on the way: {}; an action never calls itself, directly or through others",
                    shown(&root.name),
                    cycle.join(" → ")
                );
            }
        };
        let Measured { own, calls } = measured;
        // Each callee, by name as written and declaration: its calls, the
        // statements their copies hold, the size of each when all are one,
        // and where the first is written.
        type CalleeKey<'a> = (&'a str, Option<Span>);
        type CalleeStats = (u128, u128, Option<u128>, Span);
        let mut parts: BTreeMap<CalleeKey<'_>, CalleeStats> = BTreeMap::new();
        for (name, size, span) in &calls {
            let at = self.callee(name).map(|a| a.span);
            let part = parts
                .entry((shown(name), at))
                .or_insert((0, 0, Some(*size), *span));
            part.0 += 1;
            part.1 = part.1.saturating_add(*size);
            part.2 = part.2.filter(|each| each == size);
        }
        let total = parts.values().fold(own, |n, p| n.saturating_add(p.1));
        let mut parts: Vec<_> = parts.into_iter().collect();
        parts.sort_by(|a, b| b.1 .1.cmp(&a.1 .1).then_with(|| a.0.cmp(&b.0)));
        let mut said: Vec<String> = parts
            .iter()
            .take(3)
            .map(|((name, _), (n, statements, each, first))| {
                // Two actions of one name, in two components: say which by
                // a call, which is written in this action's own file.
                let twice = parts.iter().filter(|p| p.0 .0 == *name).count() > 1;
                let statements = count(*statements);
                match (n, twice) {
                    (1, false) => format!("its call of `{name}` {statements}"),
                    (1, true) => {
                        format!("its call of `{name}` (at line {}) {statements}", first.line)
                    }
                    (n, twice) => {
                        let at = match twice {
                            true => format!(" (the first at line {})", first.line),
                            false => String::new(),
                        };
                        let each = each.map_or(String::new(), |e| format!(" ({} each)", count(e)));
                        format!("its {n} calls of `{name}`{at} {statements}{each}")
                    }
                }
            })
            .collect();
        if let Some(rest) = parts.get(3..).filter(|r| !r.is_empty()) {
            let held = count(rest.iter().fold(0u128, |n, p| n.saturating_add(p.1 .1)));
            said.push(match rest.len() {
                1 => format!("its calls of one other action {held}"),
                n => format!("its calls of {n} other actions {held}"),
            });
        }
        let said = match said.split_last() {
            None => String::new(),
            Some((last, [])) => format!(", and {last}"),
            Some((last, rest)) => format!(", {}, and {last}", rest.join(", ")),
        };
        format!(
            "`{root}` grows to {} statements as its calls expand, past the {LIMIT} one action may hold, at this call of `{target}`: an action and every action it calls are one body, each call a copy of its callee. Of those, `{root}` holds {} itself{said}. Call the actions that hold the most from fewer places, passing what differs as arguments",
            count(total),
            count(own),
            root = shown(&root.name),
        )
    }

    /// `root`'s body measured once every action it reaches is in
    /// [`Cx::sizes`], or the way to the first call back to an action on it.
    fn measured(&mut self, root: &'a Action) -> Result<Measured, Vec<String>> {
        let mut way = Way::from_root(&root.name);
        let mut pending = Vec::new();
        let measured = self
            .measure(&root.body, &mut way, &mut pending)
            .and_then(|_| {
                for name in pending {
                    self.expanded(&name, &mut way)?;
                }
                self.measure(&root.body, &mut way, &mut Vec::new())
            });
        if let Err(way) = &measured {
            self.remember(way, root);
        }
        measured
    }

    /// Keep, for each action on `way` (which ends where a call came back
    /// to an action on it), the way on from it to a call back. The root is
    /// kept only when it is the declaration a call of its name expands.
    fn remember(&mut self, way: &[String], root: &'a Action) {
        let Some((last, before)) = way.split_last() else {
            return;
        };
        let Some(back) = before.iter().position(|n| n == last) else {
            return;
        };
        for (i, name) in before.iter().enumerate() {
            if i == 0 && !self.callee(name).is_some_and(|a| std::ptr::eq(a, root)) {
                continue;
            }
            let mut on = way[i + 1..].to_vec();
            if i > back {
                on.extend_from_slice(&way[back + 1..=i]);
            }
            self.cycles.entry(name.clone()).or_insert(on);
        }
    }

    /// Fill [`Cx::sizes`] for `name` and every action it reaches, callees
    /// first, with a stack of its own rather than the thread's: a chain of
    /// calls may be as long as the file. A size is kept only when no call
    /// under it came back to an action on the way, so it holds for any way.
    fn expanded(&mut self, name: &str, way: &mut Way) -> Result<(), Vec<String>> {
        let mut stack = vec![name.to_string()];
        while let Some(name) = stack.last().cloned() {
            if self.sizes.contains_key(&name) {
                stack.pop();
                continue;
            }
            let Some(action) = self.callee(&name) else {
                stack.pop();
                continue;
            };
            // Met again once its callees are measured, it is the last on
            // the way; no call puts an action on the way in `pending`.
            if way.names.last() != Some(&name) {
                way.step_on(&name);
            }
            let mut pending = Vec::new();
            let measured = self.measure(&action.body, way, &mut pending)?;
            if pending.is_empty() {
                let held = measured
                    .calls
                    .iter()
                    .fold(measured.own, |n, c| n.saturating_add(c.1));
                self.sizes.insert(
                    name.clone(),
                    (action.params.len() as u128).saturating_add(held),
                );
                way.step_off();
                stack.pop();
            } else {
                stack.extend(pending);
            }
        }
        Ok(())
    }

    /// `body` measured with the sizes [`Cx::sizes`] holds, a callee it
    /// lacks counting nothing and added to `pending`; or the way to a call
    /// back to an action on `way`. Each call is read as [`Cx::body`] reads
    /// it: a call of no action counts one, a call back is refused before
    /// its arguments are counted, and a call with the wrong number of them
    /// counts one.
    fn measure(
        &self,
        body: &[Stmt],
        way: &mut Way,
        pending: &mut Vec<String>,
    ) -> Result<Measured, Vec<String>> {
        let mut out = Measured {
            own: 0,
            calls: Vec::new(),
        };
        for s in body {
            out.own += 1;
            let (name, args, span) = match s {
                Stmt::If {
                    then, otherwise, ..
                } => {
                    for arm in [then, otherwise] {
                        let inner = self.measure(arm, way, pending)?;
                        out.own += inner.own;
                        out.calls.extend(inner.calls);
                    }
                    continue;
                }
                Stmt::Match { some, none, .. } => {
                    for arm in [&some.1, none] {
                        let inner = self.measure(arm, way, pending)?;
                        out.own += inner.own;
                        out.calls.extend(inner.calls);
                    }
                    continue;
                }
                // [`calls_own`], by the index.
                Stmt::Command { name, args, span }
                    if self.component.is_some()
                        && !HOST_COMMANDS.contains(&name.as_str())
                        && self.callee(name).is_some() =>
                {
                    (name.as_str(), args.len(), *span)
                }
                Stmt::Call {
                    action, args, span, ..
                } if action.starts_with(MARK) => (&action[MARK.len()..], args.len(), *span),
                // Expanded already (step 1's, met in step 2): its body is
                // the copy, expanded with its action on the way.
                Stmt::Call {
                    action, body, span, ..
                } => {
                    way.step_on(action);
                    let inner = self.measure(body, way, pending);
                    way.step_off();
                    let inner = inner?;
                    let held = inner
                        .calls
                        .iter()
                        .fold(inner.own, |n, c| n.saturating_add(c.1));
                    out.calls.push((action.clone(), held, *span));
                    continue;
                }
                _ => continue,
            };
            let Some(callee) = self.callee(name) else {
                continue;
            };
            if way.on_way(name) {
                return Err(way.back_to(&[name.to_string()]));
            }
            if callee.params.len() != args {
                continue;
            }
            // Expanded, it would come to the call back a refusal found.
            if let Some(on) = self.cycles.get(name) {
                let mut from = vec![name.to_string()];
                from.extend_from_slice(on);
                return Err(way.back_to(&from));
            }
            match self.sizes.get(name) {
                Some(size) => out.calls.push((name.to_string(), *size, span)),
                None => {
                    pending.push(name.to_string());
                    out.calls.push((name.to_string(), 0, span));
                }
            }
        }
        Ok(out)
    }
}

/// A count of statements; past `u128`, said as a bound.
fn count(n: u128) -> String {
    if n == u128::MAX {
        "more than 10^38".to_string()
    } else {
        n.to_string()
    }
}

/// A name as its author wrote it, without its component or view suffix.
pub fn shown(name: &str) -> &str {
    name.split('#').next().unwrap_or(name)
}
