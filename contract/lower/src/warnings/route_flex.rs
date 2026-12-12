//! `lower-route-flex`: a `navigationKey` route that relies on `flex` or
//! `flex-grow` without `position="absolute"` (or `"fixed"`) or a definite
//! `height`.
//!
//! Native hosts lay each active route out in its own block containing block
//! (`HostBlock`), never in the navigation root's flex formatting context.
//! Inside a block containing block, `flex` and `flex-grow` with `height: auto`
//! have no effect, so the route expands to its content height and an inner
//! `scroll` stops scrolling. On the web the route remains inside the parent
//! flex container, so the same markup silently scrolls there while breaking on
//! native hosts.
//!
//! Only the certain case is named: the route is definitely in flow (not
//! `position: absolute` or `fixed`), has no definite `height` (unwritten or
//! `auto`), and sets a positive flex grow factor (directly, through a static
//! `class`, or in an arm of a conditional expression). Computed `position`,
//! `height`, or unreadable `class` attributes are given the benefit of the
//! doubt.

use super::width::{last, rows};
use crate::LowerError;
use contract_syntax::{Attr, Expr, Span, StyleDecl};
use std::collections::BTreeSet;

pub(super) fn check(
    tag: &str,
    attrs: &[Attr],
    styles: &[StyleDecl],
    span: Span,
    seen: &mut BTreeSet<(u32, u32, u32, u32)>,
    out: &mut Vec<LowerError>,
) {
    if tag == "dialog" || attrs.iter().any(|a| a.name == "popover") {
        return;
    }
    let Some(all) = rows(attrs, styles) else {
        return;
    };
    if matches!(
        last(&all, "display").map(|a| crate::routes::untyped(&a.value)),
        Some(Expr::Str(v, _)) if v.trim() == "none"
    ) {
        return;
    }
    if !in_flow(&all) || !auto_height(&all) {
        return;
    }
    let Some(prop) = growing_flex_prop(&all) else {
        return;
    };
    if !seen.insert((span.source_id, span.line, span.col, span.end_col)) {
        return;
    }
    out.push(LowerError {
        id: "lower-route-flex",
        message: format!(
            "`{prop}` on this `{tag}` route does not bound its height on native hosts: native hosts lay a `navigationKey` route out in its own block containing block, where `{prop}` with `height: auto` has no effect (so an inner `scroll` expands to content height instead of scrolling, while the web still sizes it in the parent flex container). Write `position=\"absolute\" inset=0` or a definite `height` (such as `height=\"100%\"`) on this route (docs/agent-pitfalls.md)"
        ),
        span,
    });
}

fn in_flow(rows: &[&Attr]) -> bool {
    match last(rows, "position") {
        None => true,
        Some(attr) => expr_in_flow(&attr.value),
    }
}

fn expr_in_flow(expr: &Expr) -> bool {
    match crate::routes::untyped(expr) {
        Expr::Let { body, .. } => expr_in_flow(body),
        Expr::None(_) => true,
        Expr::Str(v, _) => matches!(
            v.trim(),
            "static" | "relative" | "sticky" | "initial" | "unset" | "revert"
        ),
        Expr::Ternary(_, yes, no, _) => expr_in_flow(yes) && expr_in_flow(no),
        Expr::Match { some, none, .. } => expr_in_flow(some) && expr_in_flow(none),
        _ => false,
    }
}

fn auto_height(rows: &[&Attr]) -> bool {
    match last(rows, "height") {
        None => true,
        Some(attr) => expr_auto_height(&attr.value),
    }
}

fn expr_auto_height(expr: &Expr) -> bool {
    match crate::routes::untyped(expr) {
        Expr::Let { body, .. } => expr_auto_height(body),
        Expr::None(_) => true,
        Expr::Str(v, _) => matches!(v.trim(), "auto" | "initial" | "unset" | "revert"),
        Expr::Ternary(_, yes, no, _) => expr_auto_height(yes) && expr_auto_height(no),
        Expr::Match { some, none, .. } => expr_auto_height(some) && expr_auto_height(none),
        _ => false,
    }
}

/// The final flex-growing attribute (`"flex"` or `"flex-grow"`) in cascade
/// order when it sets a positive grow factor (including in a conditional arm).
fn growing_flex_prop(rows: &[&Attr]) -> Option<&'static str> {
    let mut growing: Option<bool> = None;
    let mut prop: Option<&'static str> = None;
    for a in rows {
        match a.name.as_str() {
            "flex" => {
                growing = flex_grows(&a.value);
                prop = Some("flex");
            }
            "flex-grow" => {
                growing = flex_grow_positive(&a.value);
                prop = Some("flex-grow");
            }
            _ => {}
        }
    }
    (growing == Some(true)).then_some(prop).flatten()
}

fn flex_grows(expr: &Expr) -> Option<bool> {
    match crate::routes::untyped(expr) {
        Expr::Let { body, .. } => flex_grows(body),
        Expr::None(_) => Some(false),
        Expr::Ternary(_, yes, no, _) => combine_arms(flex_grows(yes), flex_grows(no)),
        Expr::Match { some, none, .. } => combine_arms(flex_grows(some), flex_grows(none)),
        e => crate::values::flex_longhands(e).map(|(grow, _, _)| grow > 0.0),
    }
}

fn flex_grow_positive(expr: &Expr) -> Option<bool> {
    match crate::routes::untyped(expr) {
        Expr::Let { body, .. } => flex_grow_positive(body),
        Expr::None(_) => Some(false),
        Expr::Ternary(_, yes, no, _) => {
            combine_arms(flex_grow_positive(yes), flex_grow_positive(no))
        }
        Expr::Match { some, none, .. } => {
            combine_arms(flex_grow_positive(some), flex_grow_positive(none))
        }
        Expr::Str(s, _) => s.trim().parse::<f64>().ok().map(|n| n > 0.0),
        e => crate::values::numeric_literal(e).map(|n| n > 0.0),
    }
}

fn combine_arms(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), Some(false)) => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::warnings::{warnings, WarningSelection};

    fn ids(src: &str) -> Vec<String> {
        let file = contract_syntax::parse(src).unwrap();
        let checked = contract_types::check(&file, |_| false).unwrap();
        warnings(&checked, &WarningSelection::new(20, [src]))
            .into_iter()
            .filter(|w| w.id == "lower-route-flex")
            .map(|w| w.message)
            .collect()
    }

    #[test]
    fn warns_on_in_flow_flex_route_and_stays_silent_when_bounded_or_root() {
        assert_eq!(crate::warning_rank::rank("lower-route-flex", ""), 0);

        let repro = "\
component App
  view
    main navigationKey=\"home\" width=\"100%\" height=\"100%\" display=\"flex\" flex-direction=\"column\"
      column navigationKey=\"home\" position=\"relative\" flex=1 min-height=0 width=\"100%\" display=\"flex\" flex-direction=\"column\"
        scroll flex=1 min-height=0 width=\"100%\"
          box height=2000 background-color=\"#eee\"
";
        let hit = ids(repro);
        assert_eq!(hit.len(), 1, "{hit:?}");
        assert!(
            hit[0].contains("`flex` on this `column` route"),
            "{}",
            hit[0]
        );
        assert!(
            hit[0].contains("position=\"absolute\" inset=0"),
            "{}",
            hit[0]
        );

        let abs = repro.replace("position=\"relative\"", "position=\"absolute\" inset=0");
        assert!(ids(&abs).is_empty());

        let sized = repro.replace("min-height=0", "height=\"100%\" min-height=0");
        assert!(ids(&sized).is_empty());

        let zero = repro.replace("flex=1", "flex-grow=0");
        assert!(ids(&zero).is_empty());

        let root_flex = "\
component App
  view
    column width=\"100%\" height=\"100%\"
      main navigationKey=\"home\" flex=1 min-height=0
        column navigationKey=\"home\" position=\"absolute\" inset=0
          text \"ok\"
";
        assert!(ids(root_flex).is_empty());
    }
}
