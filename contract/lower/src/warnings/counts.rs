//! `lower-count-plural` (LLP 1116.004 D4): a number written straight
//! before a plural noun, `${n} cards`, reads "1 cards" when the count is
//! one. Round after round two or three graded apps showed one ("1 cards",
//! "1 spots left", "1 people"), from builders who never looked the idiom
//! up, so the compiler says it where it is written.
//!
//! The number is the type checker's: a string (`${name} votes`) is never
//! named, nor anything it cannot type. A template under a choice made on
//! the count (`n == 1 ? … : …`, `if n == 1` in a view or an action) is the
//! author's choice already; a unit's abbreviation (`lbs`, `mins`) is the
//! same for one, `%` is no word, and a total after `of` (`${done} of
//! ${total} cards`) is rarely one.

use crate::LowerError;
use contract_checking::{Checking, View};
use contract_syntax::{BinOp, Expr, Span, Stmt, TemplatePart, UnOp};
use contract_types::{infer, Ref, Scope, Shapes, Ty};
use std::{collections::BTreeSet, sync::Arc};

/// Plurals that do not end in `s`.
const IRREGULAR: &[(&str, &str)] = &[
    ("people", "person"),
    ("children", "child"),
    ("men", "man"),
    ("women", "woman"),
    ("feet", "foot"),
    ("teeth", "tooth"),
    ("mice", "mouse"),
    ("geese", "goose"),
];

/// Words ending in `s` that are not a plural noun after a number, and the
/// abbreviations a unit keeps for one (`1 lbs` is how it is written).
const NOT_PLURAL: &[&str] = &[
    "was", "has", "does", "yes", "its", "always", "perhaps", "whereas", "thus", "lbs", "hrs",
    "mins", "secs", "yrs", "pts", "fps", "kbps", "mbps", "gbps", "ozs", "kgs", "pcs",
];

/// The plural noun a template's text opens with after a space, and its
/// singular: `" cards left"` is `cards`, `card`.
fn plural_after(text: &str) -> Option<(String, String)> {
    let word: String = text
        .strip_prefix(' ')?
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    let lower = word.to_ascii_lowercase();
    if let Some((_, one)) = IRREGULAR.iter().find(|(many, _)| *many == lower) {
        return Some((word, (*one).to_string()));
    }
    let plural = lower.len() >= 3
        && lower.ends_with('s')
        && !["ss", "us", "is"].iter().any(|end| lower.ends_with(end))
        && !NOT_PLURAL.contains(&lower.as_str());
    if !plural {
        return None;
    }
    let one = if let Some(stem) = word.strip_suffix("ies") {
        format!("{stem}y")
    } else if ["ches", "shes", "sses", "xes", "zes"]
        .iter()
        .any(|end| lower.ends_with(end))
    {
        word[..word.len() - 2].to_string()
    } else {
        word[..word.len() - 1].to_string()
    };
    Some((word, one))
}

/// Whether a condition chooses on a count being one: a comparison with 1
/// (`n == 1`, `n > 1`), or `n < 2`, `n >= 2`, through `and`, `or`, `not`.
fn on_one(cond: &Expr) -> bool {
    let is = |e: &Expr, v: f64| matches!(e, Expr::Number(n, _) if *n == v);
    match cond {
        Expr::Binary(BinOp::And | BinOp::Or, a, b, _) => on_one(a) || on_one(b),
        Expr::Binary(
            op @ (BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge),
            a,
            b,
            _,
        ) => {
            is(a, 1.0)
                || is(b, 1.0)
                || (matches!(op, BinOp::Lt | BinOp::Ge) && is(b, 2.0))
                || (matches!(op, BinOp::Gt | BinOp::Le) && is(a, 2.0))
        }
        Expr::Unary(UnOp::Not, inner, _) | Expr::Typed(inner, _, _) => on_one(inner),
        _ => false,
    }
}

struct Counts<'a> {
    shapes: &'a Shapes,
    /// A component used twice is inlined twice: one line for its source.
    seen: BTreeSet<(u32, u32, u32, u32)>,
    out: Vec<LowerError>,
    #[cfg(test)]
    bindings: usize,
}

impl Counts<'_> {
    fn number(&self, e: &Expr, scope: &Scope) -> bool {
        matches!(infer(e, scope, self.shapes), Ok(Ty::Number))
    }

    fn candidates(parts: &[TemplatePart]) -> impl Iterator<Item = (&Expr, String, String)> {
        parts.windows(2).enumerate().filter_map(|(i, pair)| {
            let [TemplatePart::Expr(x), TemplatePart::Text(text)] = pair else {
                return None;
            };
            // `${done} of ${total} cards`: the noun counts a total, which is
            // rarely one.
            if i > 0
                && matches!(&parts[i - 1], TemplatePart::Text(before) if before.ends_with(" of "))
            {
                return None;
            }
            let (many, one) = plural_after(text)?;
            Some((x, many, one))
        })
    }

    fn template(&mut self, parts: &[TemplatePart], span: Span, scope: &Scope) {
        for (x, many, one) in Self::candidates(parts) {
            if !self.number(x, scope)
                || !self
                    .seen
                    .insert((span.source_id, span.line, span.col, span.end_col))
            {
                continue;
            }
            self.out.push(LowerError {
                id: "lower-count-plural",
                message: format!(
                    "this count reads \"1 {many}\" when it is 1: choose the noun by the number, `${{n}} ${{n == 1 ? \"{one}\" : \"{many}\"}}` with the count as `n`, or a `fn` that words every count (`contract vocab plural`)"
                ),
                span: x.span(),
            });
        }
    }

    /// Every template in `e`, with what its choices and bindings say.
    fn expr(&mut self, e: &Expr, scope: &Scope, chosen: bool) {
        // Most expanded expressions contain no count. Look for a noun once
        // before inferring the types of nested match and let bindings.
        if !chosen
            && e.walk().any(|part| match part {
                Expr::Template(parts, _) => Self::candidates(parts).next().is_some(),
                _ => false,
            })
        {
            self.visit(e, scope);
        }
    }

    fn visit(&mut self, e: &Expr, scope: &Scope) {
        match e {
            Expr::Template(parts, span) => {
                self.template(parts, *span, scope);
                for p in parts {
                    if let TemplatePart::Expr(x) = p {
                        self.visit(x, scope);
                    }
                }
            }
            Expr::Ternary(cond, yes, no, _) => {
                self.visit(cond, scope);
                if on_one(cond) {
                    return;
                }
                self.visit(yes, scope);
                self.visit(no, scope);
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                self.visit(subject, scope);
                #[cfg(test)]
                {
                    self.bindings += 1;
                }
                let bound = match infer(subject, scope, self.shapes) {
                    Ok(Ty::Option(t)) => *t,
                    _ => Ty::Unknown,
                };
                let mut inner = scope.clone();
                inner.push_region(Some((var.clone(), Ref::Bound(0), bound)));
                self.visit(some, &inner);
                self.visit(none, scope);
            }
            Expr::Let {
                name, value, body, ..
            } => {
                self.visit(value, scope);
                let mut inner = scope.clone();
                let ty = infer(value, scope, self.shapes).unwrap_or(Ty::Unknown);
                inner.push(vec![(name.clone(), Ref::Bound(0), ty)]);
                self.visit(body, &inner);
            }
            Expr::Arrow { params, body, .. } => {
                let mut inner = scope.clone();
                inner.push(
                    params
                        .iter()
                        .map(|p| (p.clone(), Ref::Bound(0), Ty::Unknown))
                        .collect(),
                );
                self.visit(body, &inner);
            }
            _ => {
                for x in e.operands() {
                    self.visit(x, scope);
                }
            }
        }
    }

    fn nodes(&mut self, view: &View<'_>) {
        for _ in view.structure().walk_regions_with(
            (Arc::new(view.scope().clone()), false),
            |node, (scope, chosen)| {
                if let Some((_, positional, attrs)) = node.element() {
                    for e in positional.iter().chain(attrs.iter().map(|a| &a.value)) {
                        self.expr(e, scope, *chosen);
                    }
                } else if let Some((_, _, args)) = node.component_use() {
                    for a in args {
                        self.expr(&a.value, scope, *chosen);
                    }
                } else if let Some((_, var, index, list, _)) = node.repetition() {
                    self.expr(list, scope, *chosen);
                    let ty = infer(list, scope, self.shapes).unwrap_or(Ty::Unknown);
                    let mut inner = (**scope).clone();
                    inner.push_each_of(var, index, ty);
                    return [Some((Arc::new(inner), *chosen)), None];
                } else if node.is_choice() {
                    let subject = node.expressions().next().unwrap();
                    self.expr(subject, scope, *chosen);
                    if let Some(name) = node.bindings()[0].iter().next() {
                        let ty = infer(subject, scope, self.shapes).unwrap_or(Ty::Unknown);
                        let mut inner = (**scope).clone();
                        inner.push_some_of(name, ty);
                        let mut none = (**scope).clone();
                        none.push_none();
                        return [
                            Some((Arc::new(inner), *chosen)),
                            Some((Arc::new(none), *chosen)),
                        ];
                    }
                    let chosen = *chosen || on_one(subject);
                    return [Some((scope.clone(), chosen)), Some((scope.clone(), chosen))];
                }
                [Some((scope.clone(), *chosen)), None]
            },
        ) {}
    }

    fn stmts(&mut self, body: &[Stmt], scope: &Scope, chosen: bool) {
        let mut scope = scope.clone();
        for s in body {
            match s {
                Stmt::Let { name, expr, .. } => {
                    self.expr(expr, &scope, chosen);
                    let ty = infer(expr, &scope, self.shapes).unwrap_or(Ty::Unknown);
                    scope.push(vec![(name.clone(), Ref::Bound(0), ty)]);
                }
                Stmt::Assign { expr, .. } => self.expr(expr, &scope, chosen),
                Stmt::Command { args, .. } | Stmt::Send { args, .. } => {
                    for a in args {
                        self.expr(a, &scope, chosen);
                    }
                }
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    let (mut cond, mut then, mut otherwise) =
                        (cond, then.as_slice(), otherwise.as_slice());
                    let mut chosen = chosen;
                    loop {
                        self.expr(cond, &scope, chosen);
                        chosen = chosen || on_one(cond);
                        self.stmts(then, &scope, chosen);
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
                            self.stmts(otherwise, &scope, chosen);
                            break;
                        }
                    }
                }
                Stmt::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    self.expr(subject, &scope, chosen);
                    let bound = match infer(subject, &scope, self.shapes) {
                        Ok(Ty::Option(t)) => *t,
                        _ => Ty::Unknown,
                    };
                    let mut inner = scope.clone();
                    inner.push_region(Some((some.0.clone(), Ref::Bound(0), bound)));
                    self.stmts(&some.1, &inner, chosen);
                    self.stmts(none, &scope, chosen);
                }
                Stmt::Call { args, body, .. } => {
                    for a in args {
                        self.expr(a, &scope, chosen);
                    }
                    self.stmts(body, &scope, chosen);
                }
                Stmt::Forget { .. } | Stmt::Refresh { .. } => {}
            }
        }
    }
}

/// `lower-count-plural`'s sites in the expanded root: its view, derives,
/// states and actions, and the file's `fn`s.
pub(super) fn count_plural(checking: &Checking<'_>) -> Vec<LowerError> {
    let view = checking.expanded();
    let shapes = checking.shapes();
    let mut counts = Counts {
        shapes,
        seen: BTreeSet::new(),
        out: Vec::new(),
        #[cfg(test)]
        bindings: 0,
    };
    let scope = view.scope();
    for f in checking.functions() {
        let params = shapes
            .fns
            .get(&f.name)
            .map(|(p, _)| p.as_slice())
            .unwrap_or_default();
        let mut inner = Scope::default();
        inner.push(
            f.params
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let ty = params.get(i).cloned().unwrap_or(Ty::Unknown);
                    (p.name.clone(), Ref::Param(i as u32), ty)
                })
                .collect(),
        );
        counts.expr(&f.body, &inner, false);
    }
    for b in checking.states().iter().chain(checking.derives()) {
        counts.expr(&b.expr, scope, false);
    }
    for (i, a) in checking.actions(0).iter().enumerate() {
        let params = checking
            .action_types()
            .get(i)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut inner = scope.clone();
        inner.enter_action();
        inner.push(
            a.params
                .iter()
                .enumerate()
                .map(|(j, p)| {
                    let ty = params.get(j).cloned().unwrap_or(Ty::Unknown);
                    (p.name.clone(), Ref::Param(j as u32), ty)
                })
                .collect(),
        );
        counts.stmts(&a.body, &inner, false);
    }
    counts.nodes(&view);
    let mut out = counts.out;
    out.sort_by_key(|e| (e.span.source_id, e.span.line, e.span.col));
    out
}

#[test]
fn only_a_possible_plural_needs_the_match_binding() {
    let source = r#"fn label(n: option<number>): string = match n { case some(v) => `${v} left`, case none => "" }
fn votes(n: option<number>): string = match n { case some(v) => `${v} votes`, case none => "" }
component App
  view
    text "ok"
"#;
    let file = contract_syntax::parse(source).unwrap();
    let mut scope = Scope::default();
    scope.push(vec![(
        "n".into(),
        Ref::Param(0),
        Ty::Option(Box::new(Ty::Number)),
    )]);
    let mut counts = Counts {
        shapes: &Shapes::default(),
        seen: BTreeSet::new(),
        out: Vec::new(),
        bindings: 0,
    };
    for function in &file.fns {
        counts.expr(&function.body, &scope, false);
    }
    assert_eq!(counts.out.len(), 1);
    assert_eq!(counts.out[0].span.line, 2);
    assert_eq!(counts.bindings, 1);
}
