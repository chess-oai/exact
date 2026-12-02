//! Helpers for `class=` style-choice trees and pure constant-boolean folding.
//!
//! `class=` accepts a single style name (`class=Card`), `none`, or an arbitrary
//! nested ternary tree whose leaves are style names or `none` (up to
//! [`MAX_CLASS_LEAVES`] leaves). Style names are syntax, not value bindings, so
//! condition walking and substitution only touch ternary conditions.

use crate::{BinOp, Expr, Span, TemplatePart, UnOp};

/// Maximum number of style/`none` leaves allowed in one `class=` choice tree.
pub const MAX_CLASS_LEAVES: usize = 16;

/// One leaf of a `class=` choice tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassLeaf<'a> {
    /// A declared `style Name`.
    Style(&'a str, Span),
    /// An explicit `none` arm applying no class rows.
    None(Span),
}

/// Structural rejection for a `class=` expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassError {
    /// A leaf is neither a style identifier nor `none`.
    Invalid(Span),
    /// The choice tree has more than [`MAX_CLASS_LEAVES`] leaves.
    TooManyLeaves {
        /// Total leaf count found.
        count: usize,
        /// Configured cap ([`MAX_CLASS_LEAVES`]).
        limit: usize,
        /// Span of the `class=` expression.
        span: Span,
    },
}

/// Validate `expr` as a `class=` choice tree and return its leaves left to right.
pub fn leaves(expr: &Expr) -> Result<Vec<ClassLeaf<'_>>, ClassError> {
    fn walk<'a>(expr: &'a Expr, out: &mut Vec<ClassLeaf<'a>>) -> Result<(), ClassError> {
        match expr {
            Expr::Ident(name, span) => {
                out.push(ClassLeaf::Style(name, *span));
                Ok(())
            }
            Expr::None(span) => {
                out.push(ClassLeaf::None(*span));
                Ok(())
            }
            Expr::Ternary(_, yes, no, _) => {
                walk(yes, out)?;
                walk(no, out)
            }
            other => Err(ClassError::Invalid(other.span())),
        }
    }
    let mut out = Vec::new();
    walk(expr, &mut out)?;
    if out.len() > MAX_CLASS_LEAVES {
        return Err(ClassError::TooManyLeaves {
            count: out.len(),
            limit: MAX_CLASS_LEAVES,
            span: expr.span(),
        });
    }
    Ok(out)
}

/// Collect every style identifier leaf in `expr` left to right (lenient; ignores
/// `none` and malformed leaves).
pub fn style_names(expr: &Expr) -> Vec<(&str, Span)> {
    fn walk<'a>(expr: &'a Expr, out: &mut Vec<(&'a str, Span)>) {
        match expr {
            Expr::Ident(name, span) => out.push((name, *span)),
            Expr::Ternary(_, yes, no, _) => {
                walk(yes, out);
                walk(no, out);
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(expr, &mut out);
    out
}

/// Visit every condition expression in a `class=` ternary tree in source order.
pub fn for_each_cond<'a>(expr: &'a Expr, f: &mut impl FnMut(&'a Expr)) {
    if let Expr::Ternary(cond, yes, no, _) = expr {
        f(cond);
        for_each_cond(yes, f);
        for_each_cond(no, f);
    }
}

/// Map every condition in a `class=` ternary tree while preserving style and
/// `none` leaves unchanged.
pub fn map_conds(expr: &Expr, f: &mut impl FnMut(&Expr) -> Expr) -> Expr {
    match expr {
        Expr::Ternary(cond, yes, no, span) => Expr::Ternary(
            Box::new(f(cond)),
            Box::new(map_conds(yes, f)),
            Box::new(map_conds(no, f)),
            *span,
        ),
        other => other.clone(),
    }
}

/// Fold any ternary in `expr` whose condition is a pure constant boolean.
pub fn fold_expr(expr: &Expr) -> Expr {
    match expr {
        Expr::Ternary(cond, yes, no, span) => {
            if let Some(b) = eval_const_bool(cond) {
                fold_expr(if b { yes } else { no })
            } else {
                Expr::Ternary(
                    cond.clone(),
                    Box::new(fold_expr(yes)),
                    Box::new(fold_expr(no)),
                    *span,
                )
            }
        }
        other => other.clone(),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum ConstScalar {
    Bool(bool),
    Number(f64),
    Str(String),
    None,
    Some(Box<ConstScalar>),
}

fn eval_const_scalar_in(expr: &Expr, env: &[(&str, ConstScalar)]) -> Option<ConstScalar> {
    match expr {
        Expr::Typed(inner, _, _) => eval_const_scalar_in(inner, env),
        Expr::Ident(name, _) => env
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone()),
        Expr::Bool(b, _) => Some(ConstScalar::Bool(*b)),
        Expr::Number(n, _) if n.is_finite() => Some(ConstScalar::Number(*n)),
        Expr::Str(s, _) => Some(ConstScalar::Str(s.clone())),
        Expr::Template(parts, _) => {
            let mut s = String::new();
            for part in parts {
                match part {
                    TemplatePart::Text(t) => s.push_str(t),
                    TemplatePart::Expr(_) => return None,
                }
            }
            Some(ConstScalar::Str(s))
        }
        Expr::None(_) => Some(ConstScalar::None),
        Expr::Some(inner, _) => {
            eval_const_scalar_in(inner, env).map(|v| ConstScalar::Some(Box::new(v)))
        }
        Expr::Unary(UnOp::Neg, inner, _) => match eval_const_scalar_in(inner, env)? {
            ConstScalar::Number(n) => Some(ConstScalar::Number(-n)),
            _ => None,
        },
        Expr::Unary(UnOp::Not, inner, _) => {
            eval_const_bool_in(inner, env).map(|b| ConstScalar::Bool(!b))
        }
        Expr::Ternary(cond, yes, no, _) => {
            let b = eval_const_bool_in(cond, env)?;
            eval_const_scalar_in(if b { yes } else { no }, env)
        }
        Expr::Let {
            name, value, body, ..
        } => {
            let bound = eval_const_scalar_in(value, env)?;
            let mut next = env.to_vec();
            next.push((name.as_str(), bound));
            eval_const_scalar_in(body, &next)
        }
        Expr::Binary(..) => eval_const_bool_in(expr, env).map(ConstScalar::Bool),
        _ => None,
    }
}

/// Evaluate `expr` to a constant boolean when it depends only on pure literal
/// scalars, boolean operators, comparisons, constant `let` bindings, and
/// constant ternaries. Returns `None` for any runtime value (free identifiers,
/// member accesses, calls).
pub fn eval_const_bool(expr: &Expr) -> Option<bool> {
    eval_const_bool_in(expr, &[])
}

fn eval_const_bool_in(expr: &Expr, env: &[(&str, ConstScalar)]) -> Option<bool> {
    match expr {
        Expr::Typed(inner, _, _) => eval_const_bool_in(inner, env),
        Expr::Ident(name, _) => match env.iter().rev().find(|(k, _)| k == name) {
            Some((_, ConstScalar::Bool(b))) => Some(*b),
            _ => None,
        },
        Expr::Bool(b, _) => Some(*b),
        Expr::Unary(UnOp::Not, inner, _) => eval_const_bool_in(inner, env).map(|b| !b),
        Expr::Ternary(cond, yes, no, _) => {
            let b = eval_const_bool_in(cond, env)?;
            eval_const_bool_in(if b { yes } else { no }, env)
        }
        Expr::Let {
            name, value, body, ..
        } => {
            let bound = eval_const_scalar_in(value, env)?;
            let mut next = env.to_vec();
            next.push((name.as_str(), bound));
            eval_const_bool_in(body, &next)
        }
        Expr::Binary(BinOp::And, lhs, rhs, _) => match eval_const_bool_in(lhs, env) {
            Some(false) => Some(false),
            Some(true) => eval_const_bool_in(rhs, env),
            None => None,
        },
        Expr::Binary(BinOp::Or, lhs, rhs, _) => match eval_const_bool_in(lhs, env) {
            Some(true) => Some(true),
            Some(false) => eval_const_bool_in(rhs, env),
            None => None,
        },
        Expr::Binary(op @ (BinOp::Eq | BinOp::Ne), lhs, rhs, _) => {
            let (a, b) = (
                eval_const_scalar_in(lhs, env)?,
                eval_const_scalar_in(rhs, env)?,
            );
            let same = match (a, b) {
                (ConstScalar::Bool(x), ConstScalar::Bool(y)) => x == y,
                (ConstScalar::Number(x), ConstScalar::Number(y)) => x == y,
                (ConstScalar::Str(x), ConstScalar::Str(y)) => x == y,
                (ConstScalar::None, ConstScalar::None) => true,
                (ConstScalar::Some(x), ConstScalar::Some(y)) => x == y,
                (ConstScalar::None, ConstScalar::Some(_))
                | (ConstScalar::Some(_), ConstScalar::None) => false,
                _ => return None,
            };
            Some(if *op == BinOp::Eq { same } else { !same })
        }
        Expr::Binary(op @ (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), lhs, rhs, _) => {
            let (ConstScalar::Number(x), ConstScalar::Number(y)) = (
                eval_const_scalar_in(lhs, env)?,
                eval_const_scalar_in(rhs, env)?,
            ) else {
                return None;
            };
            Some(match op {
                BinOp::Lt => x < y,
                BinOp::Le => x <= y,
                BinOp::Gt => x > y,
                BinOp::Ge => x >= y,
                _ => unreachable!(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sp() -> Span {
        Span::point(1, 1)
    }

    #[test]
    fn const_bool_folds_literals_and_leaves_runtime_alone() {
        let eq = Expr::Binary(
            BinOp::Eq,
            Expr::Str("ghost".into(), sp()).into(),
            Expr::Str("ghost".into(), sp()).into(),
            sp(),
        );
        assert_eq!(eval_const_bool(&eq), Some(true));

        let ne = Expr::Binary(
            BinOp::Eq,
            Expr::Str("primary".into(), sp()).into(),
            Expr::Str("ghost".into(), sp()).into(),
            sp(),
        );
        assert_eq!(eval_const_bool(&ne), Some(false));

        let runtime = Expr::Binary(
            BinOp::Eq,
            Expr::Ident("variant".into(), sp()).into(),
            Expr::Str("ghost".into(), sp()).into(),
            sp(),
        );
        assert_eq!(eval_const_bool(&runtime), None);

        // Short-circuiting `&&` and `||`.
        let short_and = Expr::Binary(BinOp::And, ne.clone().into(), runtime.clone().into(), sp());
        assert_eq!(eval_const_bool(&short_and), Some(false));
        let short_or = Expr::Binary(BinOp::Or, eq.clone().into(), runtime.into(), sp());
        assert_eq!(eval_const_bool(&short_or), Some(true));
    }
}
