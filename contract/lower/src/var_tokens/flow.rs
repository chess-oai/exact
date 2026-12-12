//! Runtime-binding and `let`-binding `var(--token)` propagation for [`super::carry`].
//!
//! Tracks how `state`, root `derive`, top-level `fn`, and style-row `let`
//! expressions flow into style rows versus non-style readers (text, conditions,
//! comparisons, quoted CSS strings, action/resource arguments). Style-only
//! bindings rewrite in place so they lower identically to bare token names;
//! dual-use `derive`s and `fn`s clone a rewritten sibling for style rows so
//! non-style readers keep the authored spelling.

use super::{
    mentions, refusal, rewrite_element_attrs, row_mode, value, FileTokens, Mode, Rewritten, Tokens,
};
use crate::{tags, LowerError};
use contract_syntax::{Attr, BinOp, Component, Expr, File, Node, Span, Stmt, TemplatePart};
use contract_types::{Checked, Types};
use std::collections::{BTreeMap, BTreeSet};

/// Advance CSS string-quote state across `text`, ignoring `/* ... */` comments,
/// matching [`super::calls`].
fn advance_quote(text: &str, quote: &mut Option<char>) {
    let mut i = 0;
    while let Some(c) = text[i..].chars().next() {
        if let Some(q) = *quote {
            if c == q {
                *quote = None;
            }
            i += c.len_utf8();
            continue;
        }
        if c == '"' || c == '\'' {
            *quote = Some(c);
            i += 1;
            continue;
        }
        if text[i..].starts_with("/*") {
            i = text[i + 2..]
                .find("*/")
                .map_or(text.len(), |e| i + 2 + e + 2);
            continue;
        }
        i += c.len_utf8();
    }
}

/// How `body` uses a `let`-bound `name` in style-value positions vs any other
/// position (conditions, comparisons, quoted CSS strings, call arguments).
pub(super) fn let_uses(body: &Expr, name: &str) -> (bool, bool) {
    let (mut in_val, mut other) = (false, false);
    walk_let_uses(body, name, true, &mut in_val, &mut other);
    (in_val, other)
}

fn walk_let_uses(e: &Expr, name: &str, in_val: bool, val_use: &mut bool, other_use: &mut bool) {
    if in_val {
        match e {
            Expr::Ident(n, _) if n == name => *val_use = true,
            Expr::Ternary(cond, yes, no, _) => {
                walk_let_uses(cond, name, false, val_use, other_use);
                walk_let_uses(yes, name, true, val_use, other_use);
                walk_let_uses(no, name, true, val_use, other_use);
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                walk_let_uses(subject, name, false, val_use, other_use);
                if var != name {
                    walk_let_uses(some, name, true, val_use, other_use);
                }
                walk_let_uses(none, name, true, val_use, other_use);
            }
            Expr::Let {
                name: inner,
                value: v,
                body,
                ..
            } => {
                let (inner_val, inner_other) = let_uses(body, inner);
                if inner_val {
                    walk_let_uses(v, name, true, val_use, other_use);
                }
                if inner_other || !inner_val {
                    walk_let_uses(v, name, false, val_use, other_use);
                }
                if inner != name {
                    walk_let_uses(body, name, true, val_use, other_use);
                }
            }
            Expr::Binary(BinOp::Add, left, right, _) => {
                walk_let_uses(left, name, true, val_use, other_use);
                walk_let_uses(right, name, true, val_use, other_use);
            }
            Expr::Typed(inner, ..) => walk_let_uses(inner, name, true, val_use, other_use),
            Expr::Template(parts, _) => {
                let mut quote = None;
                for part in parts {
                    match part {
                        TemplatePart::Text(s) => advance_quote(s, &mut quote),
                        TemplatePart::Expr(Expr::Str(s, _)) => advance_quote(s, &mut quote),
                        TemplatePart::Expr(expr) => {
                            walk_let_uses(expr, name, quote.is_none(), val_use, other_use);
                        }
                    }
                }
            }
            _ => {
                for (child, binds) in e.scoped_operands() {
                    if !binds.contains(name) {
                        walk_let_uses(child, name, false, val_use, other_use);
                    }
                }
            }
        }
    } else {
        if let Expr::Ident(n, _) = e {
            if n == name {
                *other_use = true;
            }
            return;
        }
        for (child, binds) in e.scoped_operands() {
            if !binds.contains(name) {
                walk_let_uses(child, name, false, val_use, other_use);
            }
        }
    }
}

/// Rename unshadowed style-value-position occurrences of `Ident(from)` to `to`.
pub(super) fn replace_value_ident(e: &mut Expr, from: &str, to: &str) {
    match e {
        Expr::Ident(n, _) if n == from => *n = to.to_string(),
        Expr::Ternary(_, yes, no, _) => {
            replace_value_ident(yes, from, to);
            replace_value_ident(no, from, to);
        }
        Expr::Match {
            var, some, none, ..
        } => {
            if var != from {
                replace_value_ident(some, from, to);
            }
            replace_value_ident(none, from, to);
        }
        Expr::Let {
            name: inner,
            value: v,
            body,
            ..
        } => {
            let (inner_val, inner_other) = let_uses(body, inner);
            if inner_val && !inner_other {
                replace_value_ident(v, from, to);
            }
            if inner != from {
                replace_value_ident(body, from, to);
            }
        }
        Expr::Binary(BinOp::Add, left, right, _) => {
            replace_value_ident(std::sync::Arc::make_mut(left), from, to);
            replace_value_ident(std::sync::Arc::make_mut(right), from, to);
        }
        Expr::Typed(inner, ..) => replace_value_ident(inner, from, to),
        Expr::Template(parts, _) => {
            let mut quote = None;
            for part in parts {
                match part {
                    TemplatePart::Text(s) => advance_quote(s, &mut quote),
                    TemplatePart::Expr(Expr::Str(s, _)) => advance_quote(s, &mut quote),
                    TemplatePart::Expr(expr) if quote.is_none() => {
                        replace_value_ident(expr, from, to);
                    }
                    TemplatePart::Expr(_) => {}
                }
            }
        }
        _ => {}
    }
}

/// Pick a fresh local name derived from `base` not occurring in `body`.
pub(super) fn fresh_local(base: &str, body: &Expr) -> String {
    let used: BTreeSet<&str> = body
        .walk()
        .filter_map(|e| match e {
            Expr::Ident(n, _) | Expr::Let { name: n, .. } | Expr::Match { var: n, .. } => {
                Some(n.as_str())
            }
            _ => None,
        })
        .collect();
    let mut candidate = format!("{base}$var");
    let mut n = 1usize;
    while used.contains(candidate.as_str()) {
        n += 1;
        candidate = format!("{base}$var{n}");
    }
    candidate
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    State(usize),
    Derive(usize),
    Fn(usize),
}

struct NameIndex<'a> {
    states: BTreeMap<&'a str, usize>,
    derives: BTreeMap<&'a str, usize>,
    fns: BTreeMap<&'a str, usize>,
}

impl<'a> NameIndex<'a> {
    fn new(root: &'a Component, file: &'a File) -> Self {
        Self {
            states: root
                .states
                .iter()
                .enumerate()
                .map(|(i, s)| (s.name.as_str(), i))
                .collect(),
            derives: root
                .derives
                .iter()
                .enumerate()
                .map(|(i, d)| (d.name.as_str(), i))
                .collect(),
            fns: file
                .fns
                .iter()
                .enumerate()
                .map(|(i, f)| (f.name.as_str(), i))
                .collect(),
        }
    }

    fn ident(&self, name: &str, shadows: &[String]) -> Option<Target> {
        if shadows.iter().any(|s| s == name) {
            return None;
        }
        if let Some(&i) = self.derives.get(name) {
            return Some(Target::Derive(i));
        }
        self.states.get(name).copied().map(Target::State)
    }

    fn call(&self, name: &str) -> Option<Target> {
        self.fns.get(name).copied().map(Target::Fn)
    }
}

/// Whether any state initializer, action assignment, root derive, or top-level
/// `fn` body contains a string or template literal naming `var(`.
fn any_runtime_var(root: &Component, file: &File) -> bool {
    let has_var = |e: &Expr| mentions(e, &|_| true);
    if root.states.iter().any(|s| has_var(&s.expr))
        || root.derives.iter().any(|d| has_var(&d.expr))
        || file.fns.iter().any(|f| has_var(&f.body))
    {
        return true;
    }
    root.actions.iter().any(|a| {
        Stmt::walk(&a.body).any(|s| matches!(s, Stmt::Assign { expr, .. } if has_var(expr)))
    })
}

/// Collect references from `e` to states, derives, and top-level fns,
/// distinguishing style-value positions (`in_val`) from non-style positions.
fn collect_expr_refs(
    e: &Expr,
    in_val: bool,
    names: &NameIndex<'_>,
    shadows: &mut Vec<String>,
    on_ref: &mut impl FnMut(Target, bool),
) {
    if in_val {
        match e {
            Expr::Ident(n, _) => {
                if let Some(t) = names.ident(n, shadows) {
                    on_ref(t, true);
                }
            }
            Expr::Call(n, args, _) => {
                if let Some(t) = names.call(n) {
                    on_ref(t, true);
                }
                for arg in args {
                    collect_expr_refs(arg, false, names, shadows, on_ref);
                }
            }
            Expr::Ternary(cond, yes, no, _) => {
                collect_expr_refs(cond, false, names, shadows, on_ref);
                collect_expr_refs(yes, true, names, shadows, on_ref);
                collect_expr_refs(no, true, names, shadows, on_ref);
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                collect_expr_refs(subject, false, names, shadows, on_ref);
                shadows.push(var.clone());
                collect_expr_refs(some, true, names, shadows, on_ref);
                shadows.pop();
                collect_expr_refs(none, true, names, shadows, on_ref);
            }
            Expr::Let {
                name,
                value: v,
                body,
                ..
            } => {
                let (iv, io) = let_uses(body, name);
                if iv {
                    collect_expr_refs(v, true, names, shadows, on_ref);
                }
                if io || !iv {
                    collect_expr_refs(v, false, names, shadows, on_ref);
                }
                shadows.push(name.clone());
                collect_expr_refs(body, true, names, shadows, on_ref);
                shadows.pop();
            }
            Expr::Binary(BinOp::Add, left, right, _) => {
                collect_expr_refs(left, true, names, shadows, on_ref);
                collect_expr_refs(right, true, names, shadows, on_ref);
            }
            Expr::Typed(inner, ..) => collect_expr_refs(inner, true, names, shadows, on_ref),
            Expr::Template(parts, _) => {
                let mut quote = None;
                for part in parts {
                    match part {
                        TemplatePart::Text(s) => advance_quote(s, &mut quote),
                        TemplatePart::Expr(Expr::Str(s, _)) => advance_quote(s, &mut quote),
                        TemplatePart::Expr(expr) => {
                            collect_expr_refs(expr, quote.is_none(), names, shadows, on_ref);
                        }
                    }
                }
            }
            _ => collect_expr_refs(e, false, names, shadows, on_ref),
        }
    } else {
        match e {
            Expr::Ident(n, _) => {
                if let Some(t) = names.ident(n, shadows) {
                    on_ref(t, false);
                }
            }
            Expr::Call(n, args, _) => {
                if let Some(t) = names.call(n) {
                    on_ref(t, false);
                }
                for arg in args {
                    collect_expr_refs(arg, false, names, shadows, on_ref);
                }
            }
            _ => {
                for (child, binds) in e.scoped_operands() {
                    let prev = shadows.len();
                    shadows.extend(binds.iter().map(str::to_string));
                    collect_expr_refs(child, false, names, shadows, on_ref);
                    shadows.truncate(prev);
                }
            }
        }
    }
}

/// Walk `stmts` iteratively, collecting assignments to states in `assigns` and
/// non-style reads in `non_style`.
fn collect_stmts<'a>(
    stmts: &'a [Stmt],
    initial_shadows: Vec<String>,
    names: &NameIndex<'_>,
    assigns: &mut BTreeMap<usize, Vec<(&'a Expr, Vec<String>)>>,
    non_style: &mut BTreeSet<Target>,
) {
    let mut stack = vec![(stmts.iter(), initial_shadows)];
    while let Some((iter, shadows)) = stack.last_mut() {
        let Some(stmt) = iter.next() else {
            stack.pop();
            continue;
        };
        let mut mark_non_style = |expr: &Expr, sh: &mut Vec<String>| {
            collect_expr_refs(expr, false, names, sh, &mut |t, _| {
                non_style.insert(t);
            });
        };
        match stmt {
            Stmt::Let { name, expr, .. } => {
                mark_non_style(expr, shadows);
                shadows.push(name.clone());
            }
            Stmt::Assign { target, expr, .. } => {
                if let Some(&si) = names.states.get(target.as_str()) {
                    assigns.entry(si).or_default().push((expr, shadows.clone()));
                } else {
                    mark_non_style(expr, shadows);
                }
            }
            Stmt::Forget { .. } | Stmt::Refresh { .. } => {}
            Stmt::Command { args, .. } | Stmt::Send { args, .. } => {
                for arg in args {
                    mark_non_style(arg, shadows);
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                mark_non_style(cond, shadows);
                let saved = shadows.clone();
                if !otherwise.is_empty() {
                    stack.push((otherwise.iter(), saved.clone()));
                }
                if !then.is_empty() {
                    stack.push((then.iter(), saved));
                }
            }
            Stmt::Match {
                subject,
                some,
                none,
                ..
            } => {
                mark_non_style(subject, shadows);
                let saved = shadows.clone();
                if !none.is_empty() {
                    stack.push((none.iter(), saved.clone()));
                }
                if !some.1.is_empty() {
                    let mut some_shadows = saved;
                    some_shadows.push(some.0.clone());
                    stack.push((some.1.iter(), some_shadows));
                }
            }
            Stmt::Call { args, body, .. } => {
                for arg in args {
                    mark_non_style(arg, shadows);
                }
                if !body.is_empty() {
                    let saved = shadows.clone();
                    stack.push((body.iter(), saved));
                }
            }
        }
    }
}

/// Add `attr` to `reads[target]` unless an attr with the same name and mode is
/// already recorded. Returns whether a new entry was added.
fn add_style_read(reads: &mut BTreeMap<Target, Vec<Attr>>, target: Target, attr: &Attr) -> bool {
    let list = reads.entry(target).or_default();
    let mode = row_mode(attr);
    if list
        .iter()
        .any(|existing| existing.name == attr.name && row_mode(existing) == mode)
    {
        return false;
    }
    list.push(attr.clone());
    true
}

/// Choose the rewriting mode and representative style attribute for a binding
/// read by `attrs`.
fn combined_mode(attrs: &[Attr]) -> (Mode, &Attr) {
    if attrs.iter().all(|a| row_mode(a) == Mode::Declaration) {
        return (Mode::Declaration, &attrs[0]);
    }
    if let Some(strict) = attrs.iter().find(|a| row_mode(a) == Mode::Row(false)) {
        return (Mode::Row(false), strict);
    }
    if let Some(row) = attrs.iter().find(|a| matches!(row_mode(a), Mode::Row(_))) {
        return (Mode::Row(true), row);
    }
    (row_mode(&attrs[0]), &attrs[0])
}

/// Redirect value-position references to cloned dual-use derives and fns.
fn redirect_expr(
    e: &mut Expr,
    shadows: &mut Vec<String>,
    derives: &BTreeMap<String, String>,
    fns: &BTreeMap<String, String>,
) {
    match e {
        Expr::Ident(n, _) => {
            if !shadows.iter().any(|s| s == n) {
                if let Some(next) = derives.get(n.as_str()) {
                    *n = next.clone();
                }
            }
        }
        Expr::Call(n, _, _) => {
            if let Some(next) = fns.get(n.as_str()) {
                *n = next.clone();
            }
        }
        Expr::Ternary(_, yes, no, _) => {
            redirect_expr(yes, shadows, derives, fns);
            redirect_expr(no, shadows, derives, fns);
        }
        Expr::Match {
            var, some, none, ..
        } => {
            shadows.push(var.clone());
            redirect_expr(some, shadows, derives, fns);
            shadows.pop();
            redirect_expr(none, shadows, derives, fns);
        }
        Expr::Let {
            name,
            value: v,
            body,
            ..
        } => {
            let (iv, io) = let_uses(body, name);
            if iv && !io {
                redirect_expr(v, shadows, derives, fns);
            }
            shadows.push(name.clone());
            redirect_expr(body, shadows, derives, fns);
            shadows.pop();
        }
        Expr::Binary(BinOp::Add, left, right, _) => {
            redirect_expr(std::sync::Arc::make_mut(left), shadows, derives, fns);
            redirect_expr(std::sync::Arc::make_mut(right), shadows, derives, fns);
        }
        Expr::Typed(inner, ..) => redirect_expr(inner, shadows, derives, fns),
        Expr::Template(parts, _) => {
            let mut quote = None;
            for part in parts {
                match part {
                    TemplatePart::Text(s) => advance_quote(s, &mut quote),
                    TemplatePart::Expr(Expr::Str(s, _)) => advance_quote(s, &mut quote),
                    TemplatePart::Expr(expr) if quote.is_none() => {
                        redirect_expr(expr, shadows, derives, fns);
                    }
                    TemplatePart::Expr(_) => {}
                }
            }
        }
        _ => {}
    }
}

/// Apply `f` to every `Stmt::Assign` RHS targeting `target_name` inside `stmts`.
fn rewrite_state_assigns(stmts: &mut [Stmt], target_name: &str, mut f: impl FnMut(&mut Expr)) {
    let mut stack = vec![stmts];
    while let Some(slice) = stack.pop() {
        for stmt in slice {
            match stmt {
                Stmt::Assign { target, expr, .. } if target == target_name => f(expr),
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
                        stack.push(&mut some.1);
                    }
                }
                Stmt::Call { body, .. } => {
                    if !body.is_empty() {
                        stack.push(body);
                    }
                }
                Stmt::Assign { .. }
                | Stmt::Let { .. }
                | Stmt::Forget { .. }
                | Stmt::Command { .. }
                | Stmt::Send { .. }
                | Stmt::Refresh { .. } => {}
            }
        }
    }
}

fn fresh_global(base: &str, existing: &BTreeSet<String>) -> String {
    let mut candidate = format!("{base}$var");
    let mut n = 1usize;
    while existing.contains(&candidate) {
        n += 1;
        candidate = format!("{base}$var{n}");
    }
    candidate
}

/// One node's expression slots surfaced by [`view_scoped_nodes`] so callers
/// never touch `Node` directly.
pub(super) enum ViewStep<'a> {
    Element {
        positional: &'a [Expr],
        attrs: &'a [Attr],
    },
    Expr(&'a Expr),
    Each {
        list: &'a Expr,
        key: &'a Expr,
        var: &'a str,
        index: Option<&'a str>,
    },
    Use(&'a [Attr]),
    Empty,
}

/// Shared scoped walk over `tree_nodes`: calls no compiler helper name so the walk
/// census (`contract-checking`) sees only the shared `Node::walk_with` traversal.
pub(super) fn view_scoped_nodes(tree_nodes: &[Node]) -> Vec<(ViewStep<'_>, Vec<String>)> {
    let mut out = Vec::from_iter([]);
    for (tree_node, shadows) in Node::walk_with(
        tree_nodes,
        Vec::<String>::from_iter([]),
        |tree_node, cur| {
            let [(.., first), (.., second)] = tree_node.scoped_child_lists();
            let mut a = cur.clone();
            for bound in first.iter() {
                a.extend([bound.to_string()]);
            }
            let mut b = cur.clone();
            for bound in second.iter() {
                b.extend([bound.to_string()]);
            }
            [Some(a), Some(b)]
        },
    ) {
        let step = match tree_node {
            Node::Element {
                positional, attrs, ..
            } => ViewStep::Element {
                positional: positional.as_slice(),
                attrs: attrs.as_slice(),
            },
            Node::When { cond, .. } => ViewStep::Expr(cond),
            Node::Each {
                list,
                key,
                var,
                index,
                ..
            } => ViewStep::Each {
                list,
                key,
                var: &var[..],
                index: index.as_deref(),
            },
            Node::Match { subject, .. } => ViewStep::Expr(subject),
            Node::Use { args, .. } => ViewStep::Use(args.as_slice()),
            Node::Children { .. } => ViewStep::Empty,
        };
        out.extend([(step, shadows)]);
    }
    out
}

/// Component instances can share a span but substitute different values.
fn non_style_reads<'a>(steps: Vec<(ViewStep<'a>, Vec<String>)>) -> BTreeMap<Span, Vec<&'a Expr>> {
    let mut reads = BTreeMap::<_, Vec<_>>::new();
    let mut record = |expr: &'a Expr| {
        for part in expr.walk() {
            reads.entry(part.span()).or_default().push(part);
        }
    };
    for (step, _) in steps {
        match step {
            ViewStep::Element { positional, attrs } => {
                positional.iter().for_each(&mut record);
                for a in attrs.iter().filter(|a| !tags::style(&a.name)) {
                    record(&a.value);
                }
            }
            ViewStep::Expr(e) => record(e),
            ViewStep::Each { list, key, .. } => {
                record(list);
                record(key);
            }
            ViewStep::Use(args) => args.iter().for_each(|a| record(&a.value)),
            ViewStep::Empty => {}
        }
    }
    reads
}

/// Rewrite carried `expanded.thunks` entries that were only matched by rewritten
/// style rows so `sharing.rs` continues to hoist shared child derives identically
/// to bare token names.
pub(super) fn sync_carried_thunks(
    expanded: &mut contract_syntax::Expanded,
    rewritten: &[(Expr, Expr, Mode)],
    tokens: &Tokens,
) {
    if rewritten.is_empty() || expanded.thunks.is_empty() {
        return;
    }
    let reads =
        std::cell::LazyCell::new(|| non_style_reads(view_scoped_nodes(&expanded.root.view)));
    for thunk in &mut expanded.thunks {
        if !thunk.cached || !mentions(&thunk.expr, &|_| true) {
            continue;
        }
        let Some((_, after, mode)) = rewritten
            .iter()
            .find(|(before, _, _)| before.walk().any(|s| s == &thunk.expr))
        else {
            continue;
        };
        if reads
            .get(&thunk.expr.span())
            .is_some_and(|at| at.contains(&&thunk.expr))
        {
            continue;
        }
        let mut candidate = thunk.expr.clone();
        let (mut out, mut refused) = (Rewritten::default(), None);
        value(&mut candidate, tokens, *mode, &mut out, &mut refused);
        if refused.is_none() && candidate != thunk.expr && after.walk().any(|s| s == &candidate) {
            thunk.expr = candidate;
            if let Some(action_expr) = &mut thunk.action_expr {
                let (mut a_out, mut a_refused) = (Rewritten::default(), None);
                value(action_expr, tokens, *mode, &mut a_out, &mut a_refused);
            }
        }
    }
}

/// Collect style-value reads, non-style reads, and per-element shadowed local
/// names across `steps`.
fn collect_view_reads<'a>(
    steps: impl Iterator<Item = (ViewStep<'a>, Vec<String>)>,
    names: &NameIndex<'_>,
) -> (
    BTreeMap<Target, Vec<Attr>>,
    BTreeSet<Target>,
    Vec<Vec<String>>,
) {
    let mut style_reads: BTreeMap<Target, Vec<Attr>> = BTreeMap::new();
    let mut non_style: BTreeSet<Target> = BTreeSet::new();
    let mut elem_shadows: Vec<Vec<String>> = Vec::new();
    for (step, shadows) in steps {
        match step {
            ViewStep::Element { positional, attrs } => {
                elem_shadows.push(shadows.clone());
                let mut sh = shadows;
                for expr in positional {
                    collect_expr_refs(expr, false, names, &mut sh, &mut |t, _| {
                        non_style.insert(t);
                    });
                }
                for a in attrs {
                    if tags::style(&a.name) {
                        collect_expr_refs(&a.value, true, names, &mut sh, &mut |t, in_val| {
                            if in_val {
                                add_style_read(&mut style_reads, t, a);
                            } else {
                                non_style.insert(t);
                            }
                        });
                    } else {
                        collect_expr_refs(&a.value, false, names, &mut sh, &mut |t, _| {
                            non_style.insert(t);
                        });
                    }
                }
            }
            ViewStep::Expr(expr) => {
                let mut sh = shadows;
                collect_expr_refs(expr, false, names, &mut sh, &mut |t, _| {
                    non_style.insert(t);
                });
            }
            ViewStep::Each {
                list,
                key,
                var,
                index,
            } => {
                let mut sh = shadows;
                collect_expr_refs(list, false, names, &mut sh, &mut |t, _| {
                    non_style.insert(t);
                });
                sh.push(var.to_string());
                if let Some(idx) = index {
                    sh.push(idx.to_string());
                }
                collect_expr_refs(key, false, names, &mut sh, &mut |t, _| {
                    non_style.insert(t);
                });
            }
            ViewStep::Use(args) => {
                let mut sh = shadows;
                for a in args {
                    collect_expr_refs(&a.value, false, names, &mut sh, &mut |t, _| {
                        non_style.insert(t);
                    });
                }
            }
            ViewStep::Empty => {}
        }
    }
    (style_reads, non_style, elem_shadows)
}

/// Rewrite `var(--token)` in `state`, root `derive`, action assignment, and
/// top-level `fn` expressions that flow into style rows.
#[allow(clippy::too_many_arguments)]
pub(super) fn rewrite_runtime(
    checked: &Checked<'_>,
    file_tokens: &FileTokens<'_>,
    next_file: &mut Option<File>,
    next_checked: &mut Option<(Types, contract_syntax::Expanded)>,
    said: &mut Vec<Span>,
    carried_rows: &mut Vec<Attr>,
    fallbacks: &mut Vec<(Span, String)>,
    errors: &mut Vec<LowerError>,
) {
    let root = next_checked
        .as_ref()
        .map_or(&checked.expanded.root, |(_, ex)| &ex.root);
    if !any_runtime_var(root, checked.file) {
        return;
    }

    let names = NameIndex::new(root, checked.file);
    let (mut style_reads, mut non_style, elem_shadows) =
        collect_view_reads(view_scoped_nodes(&root.view).into_iter(), &names);

    if style_reads.is_empty() {
        return;
    }

    let mut mark_expr_non_style = |expr: &Expr, shadows: &[String]| {
        let mut sh = shadows.to_vec();
        collect_expr_refs(expr, false, &names, &mut sh, &mut |t, _| {
            non_style.insert(t);
        });
    };
    for r in &root.resources {
        let mut sh = Vec::new();
        if let Some(each) = &r.each {
            mark_expr_non_style(&each.list, &[]);
            sh.push(each.item.clone());
            if let Some(key) = &each.key {
                mark_expr_non_style(key, &sh);
            }
        }
        for arg in &r.args {
            mark_expr_non_style(arg, &sh);
        }
        if let Some(gate) = &r.gate {
            mark_expr_non_style(gate, &[]);
        }
        if let Some(ph) = &r.placeholder {
            for arg in &ph.args {
                mark_expr_non_style(arg, &[]);
            }
        }
    }
    for task in &root.tasks {
        if let Some(gate) = &task.gate {
            mark_expr_non_style(gate, &[]);
        }
        if let Some(key) = &task.key {
            mark_expr_non_style(key, &[]);
        }
        mark_expr_non_style(&task.timer.0, &[]);
        for (_, opt, _) in &task.options {
            mark_expr_non_style(opt, &[]);
        }
    }
    for seq in &root.sequences {
        if let Some(gate) = &seq.gate {
            mark_expr_non_style(gate, &[]);
        }
        if let Some(key) = &seq.key {
            mark_expr_non_style(key, &[]);
        }
        mark_expr_non_style(&seq.tracks, &[]);
        for (_, opt, _) in &seq.options {
            mark_expr_non_style(opt, &[]);
        }
    }
    for tool in &root.tools {
        for expr in [&tool.returns, &tool.fails, &tool.available]
            .into_iter()
            .flatten()
        {
            mark_expr_non_style(expr, &[]);
        }
    }
    let expanded = next_checked
        .as_ref()
        .map_or(&checked.expanded, |(_, ex)| ex);
    for (expr, _) in expanded.curried_args.values() {
        mark_expr_non_style(expr, &[]);
    }
    for captures in &expanded.action_captures {
        for expr in captures {
            mark_expr_non_style(expr, &[]);
        }
    }

    let mut state_assigns: BTreeMap<usize, Vec<(&Expr, Vec<String>)>> = BTreeMap::new();
    for action in &root.actions {
        let params: Vec<String> = action.params.iter().map(|p| p.name.clone()).collect();
        collect_stmts(
            &action.body,
            params,
            &names,
            &mut state_assigns,
            &mut non_style,
        );
    }

    // Bounded fixpoint propagation across states, derives, and top-level fns.
    let target_bound = root.states.len() + root.derives.len() + checked.file.fns.len() + 1;
    for _ in 0..target_bound {
        let mut progressed = false;
        let current_style: Vec<(Target, Vec<Attr>)> = style_reads
            .iter()
            .map(|(&t, attrs)| (t, attrs.clone()))
            .collect();
        for (target, attrs) in current_style {
            let mut visit_val = |expr: &Expr, base_shadows: &[String]| {
                let mut sh = base_shadows.to_vec();
                collect_expr_refs(expr, true, &names, &mut sh, &mut |u, in_val| {
                    if in_val {
                        for a in &attrs {
                            if add_style_read(&mut style_reads, u, a) {
                                progressed = true;
                            }
                        }
                    } else if non_style.insert(u) {
                        progressed = true;
                    }
                });
            };
            match target {
                Target::State(i) => {
                    visit_val(&root.states[i].expr, &[]);
                    if let Some(list) = state_assigns.get(&i) {
                        for (expr, sh) in list {
                            visit_val(expr, sh);
                        }
                    }
                }
                Target::Derive(i) => visit_val(&root.derives[i].expr, &[]),
                Target::Fn(i) => {
                    let params: Vec<String> = checked.file.fns[i]
                        .params
                        .iter()
                        .map(|p| p.name.clone())
                        .collect();
                    visit_val(&checked.file.fns[i].body, &params);
                }
            }
        }
        let current_non_style: Vec<Target> = non_style.iter().copied().collect();
        for target in current_non_style {
            let mut visit_non = |expr: &Expr, base_shadows: &[String]| {
                let mut sh = base_shadows.to_vec();
                collect_expr_refs(expr, false, &names, &mut sh, &mut |u, _| {
                    if non_style.insert(u) {
                        progressed = true;
                    }
                });
            };
            match target {
                Target::State(i) => {
                    visit_non(&root.states[i].expr, &[]);
                    if let Some(list) = state_assigns.get(&i) {
                        for (expr, sh) in list {
                            visit_non(expr, sh);
                        }
                    }
                }
                Target::Derive(i) => visit_non(&root.derives[i].expr, &[]),
                Target::Fn(i) => {
                    let params: Vec<String> = checked.file.fns[i]
                        .params
                        .iter()
                        .map(|p| p.name.clone())
                        .collect();
                    visit_non(&checked.file.fns[i].body, &params);
                }
            }
        }
        if !progressed {
            break;
        }
    }

    // Check whether any reachable style-read target actually mentions `var(`.
    let target_mentions_var = |target: Target| -> bool {
        match target {
            Target::State(i) => {
                mentions(&root.states[i].expr, &|_| true)
                    || state_assigns
                        .get(&i)
                        .is_some_and(|list| list.iter().any(|(e, _)| mentions(e, &|_| true)))
            }
            Target::Derive(i) => mentions(&root.derives[i].expr, &|_| true),
            Target::Fn(i) => mentions(&checked.file.fns[i].body, &|_| true),
        }
    };
    if !style_reads.keys().any(|&t| target_mentions_var(t)) {
        return;
    }

    let tokens = file_tokens.get();
    let own = file_tokens.own_literals();
    let mut record_fallbacks = |out: Rewritten| {
        let fresh: Vec<_> = out
            .fallbacks
            .into_iter()
            .filter(|(span, _)| !own.contains(span) && !said.contains(span))
            .collect();
        said.extend(fresh.iter().map(|(span, _)| *span));
        fallbacks.extend(fresh);
    };

    // Compute which dual-use derives/fns need rewritten clones (directly or transitively).
    let mut dual_rewritten: BTreeMap<Target, Expr> = BTreeMap::new();
    let mut dual_clones: BTreeSet<Target> = BTreeSet::new();
    for (&target, attrs) in &style_reads {
        if !non_style.contains(&target) {
            continue;
        }
        if matches!(target, Target::State(_)) {
            continue;
        }
        if !target_mentions_var(target) {
            continue;
        }
        let (mode, rep_attr) = combined_mode(attrs);
        let original = match target {
            Target::Derive(i) => &root.derives[i].expr,
            Target::Fn(i) => &checked.file.fns[i].body,
            Target::State(_) => unreachable!(),
        };
        let mut written = original.clone();
        let (mut out, mut refused) = (Rewritten::default(), None);
        value(&mut written, tokens, mode, &mut out, &mut refused);
        if let Some((why, literal, span)) = refused {
            errors.push(refusal(rep_attr, why, &literal, span, tokens, true));
            continue;
        }
        if written != *original {
            record_fallbacks(out);
            dual_rewritten.insert(target, written);
            dual_clones.insert(target);
        }
    }
    for _ in 0..target_bound {
        let mut added = false;
        for &target in style_reads.keys() {
            if !non_style.contains(&target)
                || matches!(target, Target::State(_))
                || dual_clones.contains(&target)
            {
                continue;
            }
            let (expr, params): (&Expr, Vec<String>) = match target {
                Target::Derive(i) => (&root.derives[i].expr, Vec::new()),
                Target::Fn(i) => (
                    &checked.file.fns[i].body,
                    checked.file.fns[i]
                        .params
                        .iter()
                        .map(|p| p.name.clone())
                        .collect(),
                ),
                Target::State(_) => unreachable!(),
            };
            let mut sh = params;
            let mut touches_clone = false;
            collect_expr_refs(expr, true, &names, &mut sh, &mut |u, in_val| {
                if in_val && dual_clones.contains(&u) {
                    touches_clone = true;
                }
            });
            if touches_clone {
                dual_clones.insert(target);
                added = true;
            }
        }
        if !added {
            break;
        }
    }

    // Collect style-only rewrites in memory before mutating `next_checked`/`next_file`.
    let mut state_init_updates: Vec<(usize, Expr)> = Vec::new();
    let mut state_assign_updates: BTreeSet<usize> = BTreeSet::new();
    let mut derive_updates: Vec<(usize, Expr)> = Vec::new();
    let mut fn_updates: Vec<(usize, Expr)> = Vec::new();

    for (&target, attrs) in &style_reads {
        if non_style.contains(&target) || !target_mentions_var(target) {
            continue;
        }
        let (mode, rep_attr) = combined_mode(attrs);
        match target {
            Target::State(i) => {
                if mentions(&root.states[i].expr, &|_| true) {
                    let mut written = root.states[i].expr.clone();
                    let (mut out, mut refused) = (Rewritten::default(), None);
                    value(&mut written, tokens, mode, &mut out, &mut refused);
                    if let Some((why, literal, span)) = refused {
                        errors.push(refusal(rep_attr, why, &literal, span, tokens, true));
                    } else if written != root.states[i].expr {
                        record_fallbacks(out);
                        state_init_updates.push((i, written));
                    }
                }
                if state_assigns
                    .get(&i)
                    .is_some_and(|list| list.iter().any(|(e, _)| mentions(e, &|_| true)))
                {
                    state_assign_updates.insert(i);
                }
            }
            Target::Derive(i) => {
                let mut written = root.derives[i].expr.clone();
                let (mut out, mut refused) = (Rewritten::default(), None);
                value(&mut written, tokens, mode, &mut out, &mut refused);
                if let Some((why, literal, span)) = refused {
                    errors.push(refusal(rep_attr, why, &literal, span, tokens, true));
                } else if written != root.derives[i].expr {
                    record_fallbacks(out);
                    derive_updates.push((i, written));
                }
            }
            Target::Fn(i) => {
                let mut written = checked.file.fns[i].body.clone();
                let (mut out, mut refused) = (Rewritten::default(), None);
                value(&mut written, tokens, mode, &mut out, &mut refused);
                if let Some((why, literal, span)) = refused {
                    errors.push(refusal(rep_attr, why, &literal, span, tokens, true));
                } else if written != checked.file.fns[i].body {
                    record_fallbacks(out);
                    fn_updates.push((i, written));
                }
            }
        }
    }

    if state_init_updates.is_empty()
        && state_assign_updates.is_empty()
        && derive_updates.is_empty()
        && fn_updates.is_empty()
        && dual_clones.is_empty()
    {
        return;
    }

    for (i, expr) in state_init_updates {
        let (_, ex) =
            next_checked.get_or_insert_with(|| (checked.types.clone(), checked.expanded.clone()));
        let span = ex.root.states[i].span;
        let name = ex.root.states[i].name.clone();
        ex.root.states[i].expr = expr.clone();
        carried_rows.push(Attr {
            name: format!("state:{name}"),
            value: expr,
            span,
            written: false,
        });
    }
    for i in state_assign_updates {
        let attrs = &style_reads[&Target::State(i)];
        let (mode, rep_attr) = combined_mode(attrs);
        let (_, ex) =
            next_checked.get_or_insert_with(|| (checked.types.clone(), checked.expanded.clone()));
        let state_name = ex.root.states[i].name.clone();
        for action in &mut ex.root.actions {
            rewrite_state_assigns(&mut action.body, &state_name, |expr| {
                if !mentions(expr, &|_| true) {
                    return;
                }
                let mut written = expr.clone();
                let (mut out, mut refused) = (Rewritten::default(), None);
                value(&mut written, tokens, mode, &mut out, &mut refused);
                if let Some((why, literal, span)) = refused {
                    errors.push(refusal(rep_attr, why, &literal, span, tokens, true));
                } else if written != *expr {
                    record_fallbacks(out);
                    let span = written.span();
                    *expr = written.clone();
                    carried_rows.push(Attr {
                        name: format!("assign:{state_name}"),
                        value: written,
                        span,
                        written: false,
                    });
                }
            });
        }
    }
    for (i, expr) in derive_updates {
        let (_, ex) =
            next_checked.get_or_insert_with(|| (checked.types.clone(), checked.expanded.clone()));
        let span = ex.root.derives[i].span;
        let name = ex.root.derives[i].name.clone();
        ex.root.derives[i].expr = expr.clone();
        carried_rows.push(Attr {
            name: format!("derive:{name}"),
            value: expr,
            span,
            written: false,
        });
    }
    for (i, body) in fn_updates {
        let owned = next_file.get_or_insert_with(|| checked.file.clone());
        let span = owned.fns[i].span;
        let name = owned.fns[i].name.clone();
        owned.fns[i].body = body.clone();
        carried_rows.push(Attr {
            name: format!("fn:{name}"),
            value: body,
            span,
            written: false,
        });
    }

    // Materialize dual-use clones and redirect style-value references to them.
    if !dual_clones.is_empty() {
        let (types, ex) =
            next_checked.get_or_insert_with(|| (checked.types.clone(), checked.expanded.clone()));
        let mut used_derives: BTreeSet<String> = ex
            .root
            .derives
            .iter()
            .map(|d| d.name.clone())
            .chain(ex.root.states.iter().map(|s| s.name.clone()))
            .collect();
        let mut used_fns: BTreeSet<String> =
            checked.file.fns.iter().map(|f| f.name.clone()).collect();
        let mut derive_redirects: BTreeMap<String, String> = BTreeMap::new();
        let mut fn_redirects: BTreeMap<String, String> = BTreeMap::new();
        let mut cloned_derives: Vec<usize> = Vec::new();
        let mut cloned_fns: Vec<usize> = Vec::new();

        for &target in &dual_clones {
            match target {
                Target::Derive(i) => {
                    let old = ex.root.derives[i].name.clone();
                    let new_name = fresh_global(&old, &used_derives);
                    used_derives.insert(new_name.clone());
                    let expr = dual_rewritten
                        .remove(&target)
                        .unwrap_or_else(|| ex.root.derives[i].expr.clone());
                    let span = ex.root.derives[i].span;
                    let idx = ex.root.derives.len();
                    ex.root.derives.push(contract_syntax::Binding {
                        name: new_name.clone(),
                        expr: expr.clone(),
                        span,
                    });
                    if let Some(ty) = types
                        .components
                        .first()
                        .and_then(|c| c.derives.get(i))
                        .cloned()
                    {
                        types.components[0].derives.push(ty);
                    }
                    derive_redirects.insert(old, new_name.clone());
                    cloned_derives.push(idx);
                    carried_rows.push(Attr {
                        name: format!("derive:{new_name}"),
                        value: expr,
                        span,
                        written: false,
                    });
                }
                Target::Fn(i) => {
                    let owned = next_file.get_or_insert_with(|| checked.file.clone());
                    let old = owned.fns[i].name.clone();
                    let new_name = fresh_global(&old, &used_fns);
                    used_fns.insert(new_name.clone());
                    let mut cloned = owned.fns[i].clone();
                    cloned.name = new_name.clone();
                    if let Some(body) = dual_rewritten.remove(&target) {
                        cloned.body = body;
                    }
                    let span = cloned.span;
                    let body = cloned.body.clone();
                    let idx = owned.fns.len();
                    owned.fns.push(cloned);
                    if let Some(sig) = types.shapes.fns.get(&old).cloned() {
                        types.shapes.fns.insert(new_name.clone(), sig);
                    }
                    fn_redirects.insert(old, new_name.clone());
                    cloned_fns.push(idx);
                    carried_rows.push(Attr {
                        name: format!("fn:{new_name}"),
                        value: body,
                        span,
                        written: false,
                    });
                }
                Target::State(_) => {}
            }
        }

        // Redirect style-value references inside view style rows, style-only
        // bindings, and newly cloned dual-use bodies.
        let mut elem_idx = 0usize;
        let view = std::mem::take(&mut ex.root.view);
        ex.root.view = rewrite_element_attrs(view, |attrs| {
            let base = elem_shadows.get(elem_idx).cloned().unwrap_or_default();
            elem_idx += 1;
            for a in attrs {
                if tags::style(&a.name) {
                    let mut sh = base.clone();
                    redirect_expr(&mut a.value, &mut sh, &derive_redirects, &fn_redirects);
                }
            }
        });
        for &target in style_reads.keys() {
            if non_style.contains(&target) {
                continue;
            }
            match target {
                Target::State(i) => {
                    let mut sh = Vec::new();
                    redirect_expr(
                        &mut ex.root.states[i].expr,
                        &mut sh,
                        &derive_redirects,
                        &fn_redirects,
                    );
                    let state_name = ex.root.states[i].name.clone();
                    for action in &mut ex.root.actions {
                        let params: Vec<String> =
                            action.params.iter().map(|p| p.name.clone()).collect();
                        rewrite_state_assigns(&mut action.body, &state_name, |expr| {
                            let mut sh = params.clone();
                            redirect_expr(expr, &mut sh, &derive_redirects, &fn_redirects);
                        });
                    }
                }
                Target::Derive(i) => {
                    let mut sh = Vec::new();
                    redirect_expr(
                        &mut ex.root.derives[i].expr,
                        &mut sh,
                        &derive_redirects,
                        &fn_redirects,
                    );
                }
                Target::Fn(i) => {
                    let owned = next_file.get_or_insert_with(|| checked.file.clone());
                    let mut sh: Vec<String> =
                        owned.fns[i].params.iter().map(|p| p.name.clone()).collect();
                    redirect_expr(
                        &mut owned.fns[i].body,
                        &mut sh,
                        &derive_redirects,
                        &fn_redirects,
                    );
                }
            }
        }
        for idx in cloned_derives {
            let mut sh = Vec::new();
            redirect_expr(
                &mut ex.root.derives[idx].expr,
                &mut sh,
                &derive_redirects,
                &fn_redirects,
            );
        }
        if !cloned_fns.is_empty() {
            let owned = next_file.get_or_insert_with(|| checked.file.clone());
            for idx in cloned_fns {
                let mut sh: Vec<String> = owned.fns[idx]
                    .params
                    .iter()
                    .map(|p| p.name.clone())
                    .collect();
                redirect_expr(
                    &mut owned.fns[idx].body,
                    &mut sh,
                    &derive_redirects,
                    &fn_redirects,
                );
            }
        }
    }
}
