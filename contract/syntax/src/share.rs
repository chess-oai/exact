//! A `fn` body's repeated calls, bound once. A `fn` is expanded wherever it
//! is called (LLP 1017 P5), so `f1(x) = f0(x) + f0(x)` would expand `f0`
//! twice, and a chain of such functions would grow exponentially. Each
//! call the body repeats with the same arguments is instead evaluated once
//! and read from a local (`Expr::Let`).
//!
//! Only a call some occurrence of which is always evaluated is bound, and
//! at the smallest expression that always evaluates one: the value is
//! computed on exactly the paths that computed it before, once.

use crate::ast::{BinOp, Expr};
use crate::spans::VisitSpans;
use crate::walk::Binds;
use std::collections::HashMap;

/// `body` with its repeated calls to functions `is_fn` names bound once.
pub fn share_calls(body: &Expr, is_fn: &dyn Fn(&str) -> bool) -> Expr {
    let mut next = 0;
    share(body.clone(), is_fn, &mut next)
}

fn share(e: Expr, is_fn: &dyn Fn(&str) -> bool, next: &mut u32) -> Expr {
    // A list can hold thousands of distinct calls. Only repeated calls
    // need a second walk to check for shadowed names.
    let mut counts = HashMap::new();
    for call in e.walk() {
        if matches!(call, Expr::Call(name, ..) if is_fn(name)) {
            *counts.entry(canonical(call)).or_insert(0) += 1;
        }
    }
    if counts.values().all(|&n| n == 1) {
        return e;
    }
    // The calls this expression always evaluates, in evaluation order.
    let mut strict = Vec::new();
    strict_calls(&e, is_fn, &mut strict);
    let repeated = strict.into_iter().find(|call| {
        let key = canonical(call);
        counts[&key] > 1 && count(&e, &key, &free(call)) >= 2
    });
    drop(counts);
    let e = match repeated {
        Some(call) => {
            *next += 1;
            let Expr::Call(callee, _, _) = &call else {
                unreachable!("a strict call")
            };
            let name = format!("{callee}@{next}");
            let key = canonical(&call);
            let body = replace(e, &key, &free(&call), &name);
            Expr::Let {
                name,
                span: call.span(),
                value: Box::new(call),
                body: Box::new(body),
            }
        }
        None => e,
    };
    // Then the same within every part, strict or not.
    map_children(e, &mut |child| share(child, is_fn, next))
}

/// The calls `e` evaluates on every path through it.
fn strict_calls(e: &Expr, is_fn: &dyn Fn(&str) -> bool, out: &mut Vec<Expr>) {
    match e {
        Expr::Binary(BinOp::And | BinOp::Or, a, _, _) => strict_calls(a, is_fn, out),
        // A call both branches make is made on every path.
        Expr::Ternary(c, a, b, _) => {
            strict_calls(c, is_fn, out);
            both(a, b, &[], is_fn, out);
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => {
            strict_calls(subject, is_fn, out);
            both(some, none, std::slice::from_ref(var), is_fn, out);
        }
        // A bound value is always evaluated; its body's calls may read the
        // bound name, so they stay where they are.
        Expr::Let { value, .. } => strict_calls(value, is_fn, out),
        // A callback runs once per item, perhaps never (LLP 1017.003).
        Expr::Arrow { .. } => {}
        _ => {
            if matches!(e, Expr::Call(name, ..) if is_fn(name)) {
                out.push(e.clone());
            }
            for child in e.operands() {
                strict_calls(child, is_fn, out);
            }
        }
    }
}

/// The calls both `a` and `b` always make, except those reading a name the
/// first binds (`bound`).
fn both(a: &Expr, b: &Expr, bound: &[String], is_fn: &dyn Fn(&str) -> bool, out: &mut Vec<Expr>) {
    let (mut left, mut right) = (Vec::new(), Vec::new());
    strict_calls(a, is_fn, &mut left);
    strict_calls(b, is_fn, &mut right);
    let right: Vec<String> = right.iter().map(canonical).collect();
    out.extend(left.into_iter().filter(|call| {
        !free(call).iter().any(|n| bound.contains(n)) && right.contains(&canonical(call))
    }));
}

/// An expression's structure without its source positions.
pub(crate) fn canonical(e: &Expr) -> String {
    let mut e = e.clone();
    e.visit_spans(&mut |span| *span = Default::default());
    format!("{e:?}")
}

fn free(e: &Expr) -> Vec<String> {
    e.walk()
        .filter_map(|e| match e {
            Expr::Ident(n, _) => Some(n.clone()),
            _ => None,
        })
        .collect()
}

/// How many times `key` occurs in `e` where none of `free` is rebound.
fn count(e: &Expr, key: &str, free: &[String]) -> usize {
    if matches!(e, Expr::Call(..)) && canonical(e) == key {
        return 1;
    }
    e.scoped_operands()
        .filter(|(_, binds)| !rebinds(*binds, free))
        .map(|(child, _)| count(child, key, free))
        .sum()
}

/// `e` with every occurrence of `key` not under a rebinding of `free`
/// replaced by the name `with`.
fn replace(mut e: Expr, key: &str, free: &[String], with: &str) -> Expr {
    if matches!(e, Expr::Call(..)) && canonical(&e) == key {
        return Expr::Ident(with.to_owned(), e.span());
    }
    for (child, binds) in e.scoped_operands_mut() {
        if !rebinds(binds, free) {
            *child = replace(take(child), key, free, with);
        }
    }
    e
}

fn rebinds(binds: Binds<'_>, free: &[String]) -> bool {
    free.iter().any(|name| binds.contains(name))
}

/// `e` with `f` applied to each child.
fn map_children(mut e: Expr, f: &mut dyn FnMut(Expr) -> Expr) -> Expr {
    for child in e.operands_mut() {
        *child = f(take(child));
    }
    e
}

fn take(e: &mut Expr) -> Expr {
    std::mem::replace(e, Expr::None(Default::default()))
}

#[cfg(test)]
mod tests {
    use super::share_calls;
    use crate::ast::Expr;

    fn body(src: &str) -> Expr {
        let file = crate::parse(&format!(
            "fn g(x: number): number = {src}\ncomponent A\n  view\n    text \"a\"\n"
        ))
        .unwrap();
        file.fns[0].body.clone()
    }

    fn lets(e: &Expr) -> Vec<(String, bool)> {
        // Each bound name, and whether its let is the whole body.
        let mut out = Vec::new();
        fn walk(e: &Expr, top: bool, out: &mut Vec<(String, bool)>) {
            if let Expr::Let {
                name, value, body, ..
            } = e
            {
                out.push((name.clone(), top));
                walk(value, false, out);
                walk(body, top, out);
                return;
            }
            let mut e = e.clone();
            super::map_children(
                std::mem::replace(&mut e, Expr::None(Default::default())),
                &mut |c| {
                    walk(&c, false, out);
                    c
                },
            );
        }
        walk(e, true, &mut out);
        out
    }

    #[test]
    fn distinct_calls_need_one_lookup_each() {
        let lookups = std::cell::Cell::new(0);
        share_calls(&body("[f(1), f(2), f(3)]"), &|_| {
            lookups.set(lookups.get() + 1);
            true
        });
        assert_eq!(lookups.get(), 3);
    }

    #[test]
    fn a_call_made_on_every_path_is_bound_once_where_it_is_always_made() {
        let is_fn = |n: &str| n == "f";
        for (src, expected) in [
            ("f(x) + f(x)", vec![("f@1", true)]),
            ("f(x) + f(x + 1)", vec![]),
            ("[f(1), f(2), f(3), f(2)]", vec![("f@1", true)]),
            ("f(x) + xs.map(x => f(x)).length", vec![]),
            ("(x > 0 ? f(x) : 0) + f(x)", vec![("f@1", true)]),
            ("x > 0 ? f(x) : f(x)", vec![("f@1", true)]),
            // Only one branch makes it twice: bound inside that branch.
            ("x > 0 ? f(x) + f(x) : 0", vec![("f@1", false)]),
            // Neither path always makes it: left alone.
            ("x > 0 and f(x) > 0 ? 1 : f(x)", vec![]),
            ("f(f(x)) + f(f(x))", vec![("f@1", true)]),
            ("max(f(x), f(x))", vec![("f@1", true)]),
        ] {
            let shared = share_calls(&body(src), &is_fn);
            let found = lets(&shared);
            let found: Vec<(&str, bool)> = found.iter().map(|(n, t)| (n.as_str(), *t)).collect();
            assert_eq!(found, expected, "{src}: {shared:?}");
        }
    }
}
