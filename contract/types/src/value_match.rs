//! A value `match`'s rules (@ref LLP 1035.005.005 D1, D2), read from the
//! parser's rewrite where it binds its subject: each case a literal of the
//! subject's type, and without `else`, the arms covering an `enum` or a
//! `bool`.
use super::{err, err_if_unknown, Ty, TypeError};
use contract_syntax::{value_match_cases, value_match_site, Expr, Span};

/// An expression `match`: `name` bound to the subject, around `body`.
pub(crate) fn expr_cases(
    name: &str,
    subject: &Ty,
    body: &Expr,
    span: Span,
) -> Result<(), TypeError> {
    let Some(exhaustive) = value_match_site(name) else {
        return Ok(());
    };
    let cases = value_match_cases(name, body, |e| match e {
        Expr::Ternary(cond, _, no, _) => Some((&**cond, Some(&**no))),
        _ => None,
    });
    value_rules(subject, &cases, exhaustive, true, span)
}

/// A view's or an action's `match`: the subject bound in the option
/// `match`'s `some`, whose block is the chain `link` follows from `first`.
pub(crate) fn block_cases<'a, T>(
    name: &str,
    subject: &Ty,
    first: Option<&'a T>,
    link: impl Fn(&'a T) -> Option<(&'a Expr, Option<&'a T>)>,
    span: Span,
) -> Result<(), TypeError> {
    let (Some(exhaustive), Some(first)) = (value_match_site(name), first) else {
        return Ok(());
    };
    let cases = value_match_cases(name, first, link);
    value_rules(subject, &cases, exhaustive, false, span)
}

fn value_rules(
    subject: &Ty,
    cases: &[&Expr],
    exhaustive: bool,
    needs_value: bool,
    span: Span,
) -> Result<(), TypeError> {
    let members: Option<Vec<String>> = match subject {
        Ty::Enum(e) => Some(e.values.iter().map(|v| format!("{v:?}")).collect()),
        Ty::Bool => Some(vec!["true".into(), "false".into()]),
        Ty::String | Ty::Number => None,
        _ => {
            return err_if_unknown(
                subject,
                "type-match-subject",
                format!(
                    "`match` on a value needs a string, number, bool or enum, given `{subject}`"
                ),
                span,
            )
        }
    };
    let enum_set: Option<std::collections::HashSet<&str>> = match subject {
        Ty::Enum(e) => Some(e.values.iter().map(String::as_str).collect()),
        _ => None,
    };
    for case in cases {
        let fits = match (subject, case) {
            (Ty::Enum(_), Expr::Str(s, _)) => {
                if !enum_set
                    .as_ref()
                    .is_some_and(|set| set.contains(s.as_str()))
                {
                    return err(
                        "type-match-case",
                        format!("{s:?} is not one of `{subject}`"),
                        case.span(),
                    );
                }
                true
            }
            (Ty::String, Expr::Str(..)) | (Ty::Number, Expr::Number(..)) => true,
            (Ty::Bool, Expr::Bool(..)) => true,
            _ => false,
        };
        if !fits {
            return err(
                "type-match-case",
                format!("this `match`'s subject is a `{subject}`, so its cases are too"),
                case.span(),
            );
        }
    }
    if !exhaustive {
        return Ok(());
    }
    match members {
        Some(members) => {
            let written: std::collections::HashSet<String> =
                cases.iter().map(|c| case_text(c)).collect();
            let missing: Vec<&str> = members
                .iter()
                .filter(|m| !written.contains(m.as_str()))
                .map(String::as_str)
                .collect();
            if missing.is_empty() {
                return Ok(());
            }
            err(
                "type-match-missing",
                format!(
                    "this `match` has no case for {}: add {} or an `else`",
                    missing.join(", "),
                    if missing.len() == 1 { "it" } else { "them" }
                ),
                span,
            )
        }
        None if needs_value => err(
            "type-match-missing",
            format!(
                "a `match` on a `{subject}` needs `else => …` as its last arm: no list of cases \
                 covers every {subject}"
            ),
            span,
        ),
        None => Ok(()),
    }
}

/// A case literal as `members` spells it.
fn case_text(e: &Expr) -> String {
    match e {
        Expr::Str(s, _) => format!("{s:?}"),
        Expr::Bool(b, _) => b.to_string(),
        Expr::Number(n, _) => n.to_string(),
        _ => String::new(),
    }
}
