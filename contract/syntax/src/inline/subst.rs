//! Capture-avoiding substitution of names by expressions (or by other
//! names), the one operation inlining is built from.
//!
//! A [`Subst`] holds its replacements by reference and the binders in force
//! where it is being applied. A binder hides a replacement of its own name;
//! when some replacement mentions the binder's name, the binder is renamed
//! apart — to `x@1`, a spelling no author can write — so an expression a
//! parent passes in can never be captured by a child's `match` or `let`.

use crate::ast::{Expr, Stmt, TemplatePart};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub(super) enum Replacement<'a> {
    Name(&'a str),
    Expr(&'a Expr),
}

pub(super) trait SubstitutionValue {
    fn replacement(&self) -> Replacement<'_>;
}

impl SubstitutionValue for String {
    fn replacement(&self) -> Replacement<'_> {
        Replacement::Name(self)
    }
}

impl SubstitutionValue for Expr {
    fn replacement(&self) -> Replacement<'_> {
        match self {
            Expr::Ident(name, _) => Replacement::Name(name),
            expr => Replacement::Expr(expr),
        }
    }
}

/// Replacements by name, applied under the binders in force.
pub(super) struct Subst<'m, T> {
    map: &'m BTreeMap<String, T>,
    /// Every name free in some replacement, computed at the first binder.
    free: OnceCell<BTreeSet<&'m str>>,
    /// Binders in force, innermost last: each hides its name's replacement,
    /// and a renamed one replaces its name by the new spelling.
    binders: Vec<(String, Option<String>)>,
    /// Whether a call's name is replaced too. Renamed locals (a view's loop
    /// and `match` variables) are values, never callable, so a call that
    /// spells one names a function (`t("key")` beside `for t in …`).
    calls: bool,
    /// During action composition, freshen every statement binder in source order.
    locals: Option<(char, u32)>,
    /// Value props, injects, states, device facts and derives replace value
    /// reads only, even when a derive's body looks like a curried action.
    pub(super) value_only: &'m BTreeSet<String>,
    /// The declared record constructors: shapes that are not `fn`s. A call
    /// spelling one constructs that record ahead of any scoped name (LLP
    /// 1035.005.000 D3), so its head is never replaced — its arguments are.
    records: &'m BTreeSet<String>,
    /// What a called action's body is substituted with past its parameters'
    /// `let`s (LLP 1089 D2): nothing, when this substitution is of the
    /// caller's own names, which the callee never reads; the component's
    /// names, when lifting substitutes them into caller and callee alike.
    callee: Option<&'m BTreeMap<String, T>>,
}

impl<'m, T: SubstitutionValue> Subst<'m, T> {
    pub(super) fn new(map: &'m BTreeMap<String, T>, records: &'m BTreeSet<String>) -> Self {
        static EMPTY: BTreeSet<String> = BTreeSet::new();
        Subst {
            map,
            free: OnceCell::new(),
            binders: Vec::new(),
            calls: true,
            value_only: &EMPTY,
            locals: None,
            records,
            callee: None,
        }
    }

    /// The same substitution, and `map` into the bodies of the calls it
    /// meets: the component's own names, which a callee of the same
    /// component reads as its caller does.
    pub(super) fn into_calls(self, map: &'m BTreeMap<String, T>) -> Self {
        Subst {
            callee: Some(map),
            ..self
        }
    }

    /// Renamed values only: a call's head names a function, never these.
    pub(super) fn values(map: &'m BTreeMap<String, T>, records: &'m BTreeSet<String>) -> Self {
        Subst {
            calls: false,
            ..Self::new(map, records)
        }
    }

    pub(super) fn with_value_only(mut self, names: &'m BTreeSet<String>) -> Self {
        self.value_only = names;
        self
    }

    /// The replacements, for a view's substitution (no binder is in force
    /// over a view: its binders are renamed apart, never entered).
    pub(super) fn map(&self) -> &'m BTreeMap<String, T> {
        debug_assert!(self.binders.is_empty());
        self.map
    }

    fn get(&self, name: &str) -> Option<Replacement<'_>> {
        for (bound, spelled) in self.binders.iter().rev() {
            if bound == name {
                return spelled.as_deref().map(Replacement::Name);
            }
        }
        self.map.get(name).map(SubstitutionValue::replacement)
    }

    /// A value binder protects call heads from prop substitution but cannot
    /// rename them. Freshening appends `@…`, retaining the authored name so
    /// later substitutions can preserve that protection.
    fn binds_call(&self, name: &str) -> bool {
        self.binders.iter().any(|(bound, _)| {
            bound == name
                || bound
                    .split_once('@')
                    .is_some_and(|(authored, _)| authored == name)
        })
    }

    fn free(&self) -> &BTreeSet<&'m str> {
        self.free.get_or_init(|| {
            let mut out = BTreeSet::new();
            let mut bound = Vec::new();
            for value in self.map.values() {
                match value.replacement() {
                    Replacement::Name(name) => {
                        out.insert(name);
                    }
                    Replacement::Expr(e) => free_names(e, &mut bound, &mut out),
                }
            }
            out
        })
    }

    fn introduced(&self, name: &str) -> bool {
        self.binders
            .iter()
            .any(|(_, spelled)| spelled.as_deref() == Some(name))
    }

    /// Enter a binder `var` whose scope mentions a name when `occurs` says
    /// so; returns the binder's spelling in the result. Renaming whenever a
    /// replacement mentions `var` is conservative and always correct.
    fn enter(&mut self, var: &str, occurs: &dyn Fn(&str) -> bool) -> String {
        let spelled = if self.free().contains(var) || self.introduced(var) {
            (1u32..)
                .map(|k| format!("{var}@{k}"))
                .find(|c| !occurs(c) && !self.free().contains(c.as_str()) && !self.introduced(c))
                .expect("an unused binder name")
        } else {
            var.to_owned()
        };
        let renamed = (spelled != var).then(|| spelled.clone());
        self.binders.push((var.to_owned(), renamed));
        spelled
    }

    fn enter_stmt(&mut self, var: &str, body: &[Stmt]) -> String {
        let Some((tag, next)) = &mut self.locals else {
            return self.enter(var, &|n| body.iter().any(|st| stmt_occurs(st, n)));
        };
        *next += 1;
        let name = format!("{var}@{tag}{next}");
        self.binders.push((var.to_owned(), Some(name.clone())));
        name
    }

    fn leave(&mut self) {
        self.binders.pop();
    }
}

/// `e` with renamed locals substituted: every reference, but no call's name.
pub(super) fn renamed_locals(e: &Expr, map: &BTreeMap<String, String>) -> Expr {
    if map.is_empty() {
        return e.clone();
    }
    // No call's head is replaced here, so no record constructor need be known.
    let none = BTreeSet::new();
    let mut s = Subst::new(map, &none);
    s.calls = false;
    subst_expr(e, &mut s)
}

/// `e` with `map` substituted, for a one-off substitution; a call naming one
/// of `records` keeps its head.
#[cfg(test)]
pub(super) fn substituted<T: SubstitutionValue>(
    e: &Expr,
    map: &BTreeMap<String, T>,
    records: &BTreeSet<String>,
) -> Expr {
    if map.is_empty() {
        return e.clone();
    }
    subst_expr(e, &mut Subst::new(map, records))
}

/// Substitute prop names by argument expressions. A curried handler
/// `prop(args)` where the prop's argument is an action `f` or `f(a…)`
/// becomes `f(a…, args)`.
pub(super) fn subst_expr<T: SubstitutionValue>(e: &Expr, s: &mut Subst<'_, T>) -> Expr {
    if s.map.is_empty() && s.binders.is_empty() {
        return e.clone();
    }
    match e {
        Expr::Ident(n, span) => match s.get(n) {
            // Renaming a child state does not move its reference to the use
            // site. Keep the expression's source span for diagnostics.
            Some(Replacement::Name(name)) => Expr::Ident(name.to_owned(), *span),
            Some(Replacement::Expr(r)) => r.clone(),
            None => e.clone(),
        },
        Expr::Call(n, args, span) => {
            let args: Vec<Expr> = args.iter().map(|a| subst_expr(a, s)).collect();
            if !s.calls || s.value_only.contains(n) || s.records.contains(n) || s.binds_call(n) {
                return Expr::Call(n.clone(), args, *span);
            }
            match s.get(n) {
                Some(Replacement::Name(f)) => Expr::Call(f.to_owned(), args, *span),
                Some(Replacement::Expr(Expr::Call(f, first, _))) => {
                    let mut all = first.clone();
                    all.extend(args);
                    Expr::Call(f.clone(), all, *span)
                }
                // Types refuses a non-callable action binding at its supplier.
                // Keep that value instead of leaving an unknown callee here.
                Some(Replacement::Expr(value)) => value.clone(),
                _ => Expr::Call(n.clone(), args, *span),
            }
        }
        Expr::Member(o, f, span) => Expr::Member(Arc::new(subst_expr(o, s)), f.clone(), *span),
        Expr::Typed(value, ty, span) => {
            Expr::Typed(Box::new(subst_expr(value, s)), ty.clone(), *span)
        }
        Expr::NamedArg(n, value, span) => {
            Expr::NamedArg(n.clone(), Box::new(subst_expr(value, s)), *span)
        }
        Expr::Some(x, span) => Expr::Some(Box::new(subst_expr(x, s)), *span),
        Expr::Unary(op, x, span) => Expr::Unary(*op, Box::new(subst_expr(x, s)), *span),
        Expr::Binary(op, a, b, span) => {
            Expr::Binary(*op, subst_expr(a, s).into(), subst_expr(b, s).into(), *span)
        }
        Expr::Ternary(a, b, c, span) => Expr::Ternary(
            Box::new(subst_expr(a, s)),
            Box::new(subst_expr(b, s)),
            Box::new(subst_expr(c, s)),
            *span,
        ),
        Expr::Match {
            subject,
            var,
            some,
            none,
            span,
        } => {
            let subject = Box::new(subst_expr(subject, s));
            let none = Box::new(subst_expr(none, s));
            let var = s.enter(var, &|name| occurs(some, name));
            let some = Box::new(subst_expr(some, s));
            s.leave();
            Expr::Match {
                subject,
                var,
                some,
                none,
                span: *span,
            }
        }
        Expr::Let {
            name,
            value,
            body,
            span,
        } => {
            let value = Box::new(subst_expr(value, s));
            let name = s.enter(name, &|n| occurs(body, n));
            let body = Box::new(subst_expr(body, s));
            s.leave();
            Expr::Let {
                name,
                value,
                body,
                span: *span,
            }
        }
        Expr::Arrow { params, body, span } => {
            let spelled: Vec<String> = params
                .iter()
                .map(|p| s.enter(p, &|n| occurs(body, n) || params.iter().any(|q| q == n)))
                .collect();
            let body = Box::new(subst_expr(body, s));
            for _ in params {
                s.leave();
            }
            Expr::Arrow {
                params: spelled,
                body,
                span: *span,
            }
        }
        Expr::Template(parts, span) => Expr::Template(
            parts
                .iter()
                .map(|p| match p {
                    TemplatePart::Text(t) => TemplatePart::Text(t.clone()),
                    TemplatePart::Expr(x) => TemplatePart::Expr(subst_expr(x, s)),
                })
                .collect(),
            *span,
        ),
        Expr::List(items, span) => {
            Expr::List(items.iter().map(|x| subst_expr(x, s)).collect(), *span)
        }
        Expr::Number(..) | Expr::Str(..) | Expr::Bool(..) | Expr::None(_) => e.clone(),
    }
}

/// Rename an action's parameters and statement binders together. Revisiting
/// the remaining statements at each `let` makes a chain of locals quadratic.
pub(super) fn rename_stmts(
    body: &[Stmt],
    params: &BTreeMap<String, Expr>,
    records: &BTreeSet<String>,
    tag: char,
    fresh: &mut u32,
) -> Vec<Stmt> {
    let mut s = Subst::values(params, records);
    s.locals = Some((tag, *fresh));
    let body = subst_stmts(body, &mut s, &BTreeMap::new());
    *fresh = s.locals.unwrap().1;
    body
}

/// A child action's body, its names substituted: assignment targets renamed
/// with `names`, expressions through `s` (props, injects, renamed states
/// and actions, derives as expressions). A `let` binds for the rest of its
/// block (LLP 1035.005.000 D2) and is renamed apart, as a `match` binding
/// is, when a replacement mentions its name.
pub(super) fn subst_stmts(
    stmts: &[Stmt],
    s: &mut Subst<'_, Expr>,
    names: &BTreeMap<String, String>,
) -> Vec<Stmt> {
    // Calls in this block share the component's replacements and free names.
    // Each body pops its binders before the next call.
    let mut callee = None;
    let mut lets = 0;
    let out = stmts
        .iter()
        .enumerate()
        .map(|(i, st)| match st {
            Stmt::Let { name, expr, span } => {
                let expr = subst_expr(expr, s);
                let name = s.enter_stmt(name, &stmts[i + 1..]);
                lets += 1;
                Stmt::Let {
                    name,
                    expr,
                    span: *span,
                }
            }
            Stmt::Assign { target, expr, span } => Stmt::Assign {
                target: names.get(target).cloned().unwrap_or_else(|| target.clone()),
                expr: subst_expr(expr, s),
                span: *span,
            },
            Stmt::Forget { target, span } => Stmt::Forget {
                target: names.get(target).cloned().unwrap_or_else(|| target.clone()),
                span: *span,
            },
            Stmt::Command { name, args, span } => Stmt::Command {
                name: name.clone(),
                args: args.iter().map(|a| subst_expr(a, s)).collect(),
                span: *span,
            },
            Stmt::Send {
                target,
                source,
                args,
                span,
            } => Stmt::Send {
                target: names.get(target).cloned().unwrap_or_else(|| target.clone()),
                source: source.clone(),
                args: args.iter().map(|a| subst_expr(a, s)).collect(),
                span: *span,
            },
            Stmt::Refresh { target, span } => Stmt::Refresh {
                // A name that stands for another resource (a child's device
                // fact, the root's `name@Component`) refreshes that one.
                target: match s.get(target) {
                    Some(Replacement::Name(name)) => name.to_owned(),
                    Some(Replacement::Expr(Expr::Ident(name, _))) => name.clone(),
                    _ => target.clone(),
                },
                span: *span,
            },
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
                    links.push((subst_expr(c, s), subst_stmts(t, s, names), sp));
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
                        break subst_stmts(o, s, names);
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
            } => {
                let subject = subst_expr(subject, s);
                let var = s.enter_stmt(&some.0, &some.1);
                let body = subst_stmts(&some.1, s, names);
                s.leave();
                let none = subst_stmts(none, s, names);
                Stmt::Match {
                    subject,
                    some: (var, body),
                    none,
                    span: *span,
                }
            }
            // The arguments, and the parameters' `let`s that bind them, are
            // the caller's expressions. The rest of the body is the callee's,
            // closed over the caller's names (LLP 1089 D2), so a
            // substitution of those stops at the `let`s; lifting carries the
            // component's own names on into it.
            Stmt::Call {
                action,
                args,
                body,
                authored,
                curried,
                binding,
                span,
            } => {
                let params = args.len().min(body.len());
                let mut inner: Vec<Stmt> = body[..params]
                    .iter()
                    .map(|st| match st {
                        Stmt::Let { name, expr, span } => Stmt::Let {
                            name: name.clone(),
                            expr: subst_expr(expr, s),
                            span: *span,
                        },
                        other => other.clone(),
                    })
                    .collect();
                match s.callee {
                    Some(map) => {
                        let deep = callee.get_or_insert_with(|| {
                            let mut deep = Subst::new(map, s.records)
                                .with_value_only(s.value_only)
                                .into_calls(map);
                            deep.calls = s.calls;
                            deep
                        });
                        inner.extend(subst_stmts(&body[params..], deep, names));
                    }
                    None => inner.extend(body[params..].iter().cloned()),
                }
                Stmt::Call {
                    action: names.get(action).cloned().unwrap_or_else(|| action.clone()),
                    args: args.iter().map(|a| subst_expr(a, s)).collect(),
                    body: inner,
                    authored: *authored,
                    curried: *curried,
                    binding: *binding,
                    span: *span,
                }
            }
        })
        .collect();
    for _ in 0..lets {
        s.leave();
    }
    out
}

/// Add the names free in `e` (a call's head included: substitution
/// replaces it too), skipping those `bound` holds.
fn free_names<'a>(e: &'a Expr, bound: &mut Vec<&'a str>, out: &mut BTreeSet<&'a str>) {
    if let Expr::Ident(n, _) | Expr::Call(n, _, _) = e {
        if !bound.contains(&n.as_str()) {
            out.insert(n);
        }
    }
    for (child, binds) in e.scoped_operands() {
        let depth = bound.len();
        bound.extend(binds.iter());
        free_names(child, bound, out);
        bound.truncate(depth);
    }
}

/// Whether `name` is written anywhere in `e`, free or bound.
fn occurs(e: &Expr, name: &str) -> bool {
    let here = match e {
        Expr::Ident(n, _) | Expr::Call(n, _, _) => n == name,
        _ => false,
    };
    here || e
        .scoped_operands()
        .any(|(child, binds)| binds.contains(name) || occurs(child, name))
}

pub(super) fn stmt_occurs(st: &Stmt, name: &str) -> bool {
    Stmt::walk(std::slice::from_ref(st)).any(|s| match s {
        Stmt::Assign { target, expr, .. } => target == name || occurs(expr, name),
        Stmt::Forget { target, .. } => target == name,
        Stmt::Let { name: n, expr, .. } => n == name || occurs(expr, name),
        Stmt::Command { args, .. } | Stmt::Send { args, .. } | Stmt::Call { args, .. } => {
            args.iter().any(|a| occurs(a, name))
        }
        Stmt::Refresh { .. } => false,
        Stmt::If { cond, .. } => occurs(cond, name),
        Stmt::Match { subject, some, .. } => some.0 == name || occurs(subject, name),
    })
}

/// A literal through the type ascriptions typed expansion puts on a prop's
/// argument (`expand_typed`), so both expansions make the same arm.
pub(super) fn literal(mut e: &Expr) -> &Expr {
    while let Expr::Typed(inner, _, _) = e {
        e = inner;
    }
    e
}

fn constant_string(e: &Expr, out: &mut String) -> bool {
    match literal(e) {
        Expr::Str(s, _) => {
            out.push_str(s);
            true
        }
        Expr::Template(parts, _) => parts.iter().all(|part| match part {
            TemplatePart::Text(s) => {
                out.push_str(s);
                true
            }
            TemplatePart::Expr(inner) => constant_string(inner, out),
        }),
        _ => false,
    }
}

/// Whether `e` is a constant string (literal or constant template, matching
/// lowering's template folding) equal to `"tabpanel"`.
pub(super) fn is_tabpanel(e: &Expr) -> bool {
    let mut text = String::new();
    constant_string(e, &mut text) && text == "tabpanel"
}

#[test]
fn free_names_borrow_call_heads_and_respect_arrow_scope() {
    let span = crate::Span::default();
    let callback = Expr::Arrow {
        params: vec!["row".into()],
        body: Box::new(Expr::Ident("row".into(), span)),
        span,
    };
    let map = BTreeMap::from([
        (
            "first".into(),
            Expr::Call("load".into(), vec![callback], span),
        ),
        ("second".into(), Expr::Ident("next".into(), span)),
    ]);
    let records = BTreeSet::new();
    let mut s = Subst::new(&map, &records);
    let Expr::Call(head, ..) = &map["first"] else {
        unreachable!()
    };
    let stored: &str = s.free().get("load").unwrap();
    assert!(std::ptr::eq(stored, head.as_str()));
    assert_eq!(s.enter("row", &|_| false), "row");
    assert_eq!(s.enter("load", &|_| false), "load@1");
    assert_eq!(s.enter("next", &|_| false), "next@1");
}
