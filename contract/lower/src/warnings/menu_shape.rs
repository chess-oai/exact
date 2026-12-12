//! `lower-menu-shape`: a `popover="auto" role="menu"` whose rows break the
//! native menu shape (LLP 1021 D3). On iOS and macOS any non-menu row falls
//! the entire menu back to a painted popover (with no default surface on iOS);
//! on Android, Linux and Windows non-button rows become separators or fall the
//! menu back.

use super::{computed, has, literal};
use crate::platform_reach::has_solving_host;
use crate::LowerError;
use contract_checking::{Structure, View, Visit};
use contract_syntax::{Attr, Expr, Span};
use std::collections::BTreeSet;

/// Warn when a `popover="auto" role="menu"` has a row that prevents native
/// menu presentation on native hosts.
pub(super) fn check(view: &View<'_>, targets: u16, out: &mut Vec<LowerError>) {
    if !has_solving_host(targets) {
        return;
    }
    let mut seen_menus = BTreeSet::new();
    let mut seen_rows = BTreeSet::new();
    for visit in view.walk() {
        let Some((_, _, attrs)) = visit.element() else {
            continue;
        };
        if literal(attrs, "role") != Some("menu") || !is_auto_popover(attrs) {
            continue;
        }
        let span = visit.span();
        if !seen_menus.insert(span_key(span)) {
            continue;
        }
        let labelledby = id_refs(attrs, "aria-labelledby");
        let computed_label = computed(attrs, "aria-labelledby");
        let body = visit.regions()[0];
        let has_title_child = has_labelled_child(body, &labelledby, computed_label);
        let mut seen_leading = false;
        check_menu_region(
            body,
            &mut seen_leading,
            false,
            &labelledby,
            computed_label,
            has_title_child,
            &mut seen_rows,
            out,
        );
    }
}

fn span_key(span: Span) -> (u32, u32, u32, u32) {
    (span.source_id, span.line, span.col, span.end_col)
}

fn is_auto_popover(attrs: &[Attr]) -> bool {
    matches!(
        literal(attrs, "popover"),
        Some(v) if v.is_empty() || v.eq_ignore_ascii_case("auto")
    )
}

fn id_refs<'a>(attrs: &'a [Attr], name: &str) -> BTreeSet<&'a str> {
    literal(attrs, name)
        .map(|s| s.split_ascii_whitespace().collect())
        .unwrap_or_default()
}

fn is_context_preview(attrs: &[Attr]) -> bool {
    attrs
        .iter()
        .rev()
        .find(|a| a.name == "contextPreview")
        .is_some_and(|a| match &a.value {
            Expr::Bool(false, _) => false,
            Expr::Str(s, _) if s == "false" => false,
            _ => true,
        })
}

fn is_ignored_row(attrs: &[Attr], labelledby: &BTreeSet<&str>, computed_label: bool) -> bool {
    is_context_preview(attrs)
        || has(attrs, "popover")
        || literal(attrs, "id").is_some_and(|id| labelledby.contains(id))
        || (computed_label && has(attrs, "id"))
}

fn has_labelled_child(
    region: Structure<'_>,
    labelledby: &BTreeSet<&str>,
    computed_label: bool,
) -> bool {
    if labelledby.is_empty() && !computed_label {
        return false;
    }
    for node in region.roots() {
        if node.is_choice() {
            let [a, b] = node.regions();
            if has_labelled_child(a, labelledby, computed_label)
                || has_labelled_child(b, labelledby, computed_label)
            {
                return true;
            }
        } else if node.repetition().is_some() {
            if has_labelled_child(node.regions()[0], labelledby, computed_label) {
                return true;
            }
        } else if let Some((_, _, attrs)) = node.element() {
            if !is_context_preview(attrs)
                && !has(attrs, "popover")
                && (literal(attrs, "id").is_some_and(|id| labelledby.contains(id))
                    || (computed_label && has(attrs, "id")))
            {
                return true;
            }
        }
    }
    false
}

fn is_interactive_role(attrs: &[Attr]) -> bool {
    literal(attrs, "role").is_some_and(|r| {
        matches!(
            r,
            "button"
                | "link"
                | "checkbox"
                | "radio"
                | "switch"
                | "menuitem"
                | "menuitemcheckbox"
                | "menuitemradio"
        )
    })
}

fn is_plain_text_attrs(attrs: &[Attr]) -> bool {
    !has(attrs, "press")
        && !has(attrs, "href")
        && !has(attrs, "popovertarget")
        && !has(attrs, "commandfor")
        && !has(attrs, "contextPopover")
        && !is_interactive_role(attrs)
}

fn is_plain_heading_text(node: Visit<'_>) -> bool {
    let Some(("text", _, attrs)) = node.element() else {
        return false;
    };
    if !is_plain_text_attrs(attrs) {
        return false;
    }
    for region in node.regions() {
        for inner in region.walk() {
            if let Some((tag, _, inner_attrs)) = inner.element() {
                if tag != "text" || !is_plain_text_attrs(inner_attrs) {
                    return false;
                }
            }
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn check_menu_region(
    region: Structure<'_>,
    seen_leading: &mut bool,
    in_for: bool,
    labelledby: &BTreeSet<&str>,
    computed_label: bool,
    has_title_child: bool,
    seen_rows: &mut BTreeSet<(u32, u32, u32, u32)>,
    out: &mut Vec<LowerError>,
) {
    for node in region.roots() {
        if node.is_choice() {
            let [a, b] = node.regions();
            let mut a_seen = *seen_leading;
            let mut b_seen = *seen_leading;
            check_menu_region(
                a,
                &mut a_seen,
                in_for,
                labelledby,
                computed_label,
                has_title_child,
                seen_rows,
                out,
            );
            check_menu_region(
                b,
                &mut b_seen,
                in_for,
                labelledby,
                computed_label,
                has_title_child,
                seen_rows,
                out,
            );
            *seen_leading = a_seen || b_seen;
            continue;
        }
        if node.repetition().is_some() {
            let mut r_seen = *seen_leading;
            check_menu_region(
                node.regions()[0],
                &mut r_seen,
                true,
                labelledby,
                computed_label,
                has_title_child,
                seen_rows,
                out,
            );
            *seen_leading = r_seen;
            continue;
        }
        if node.component_use().is_some() || node.is_slot() {
            continue;
        }
        let Some((tag, _, attrs)) = node.element() else {
            continue;
        };
        if is_ignored_row(attrs, labelledby, computed_label) {
            continue;
        }
        match tag {
            "button" | "link" | "hr" => {
                *seen_leading = true;
            }
            _ if literal(attrs, "role") == Some("group") => {
                *seen_leading = true;
                let group_labels = id_refs(attrs, "aria-labelledby");
                let group_computed = computed(attrs, "aria-labelledby");
                check_section_region(
                    node.regions()[0],
                    &group_labels,
                    group_computed,
                    seen_rows,
                    out,
                );
            }
            _ if computed(attrs, "role") => {
                *seen_leading = true;
            }
            "text" => {
                let plain = is_plain_heading_text(node);
                if !*seen_leading && !has_title_child && !in_for && plain {
                    *seen_leading = true;
                    continue;
                }
                let reason = if !plain {
                    "this interactive `text` row keeps this `role=\"menu\"` popover from presenting as a native menu on iOS and macOS (it falls back to a painted popover with no default surface on iOS). Make interactive rows `button` or `link`, or use a single leading plain `text` for the menu title"
                } else if in_for {
                    "this `text` row inside `for` can repeat and keeps this `role=\"menu\"` popover from presenting as a native menu on iOS and macOS (it falls back to a painted popover with no default surface on iOS). Only a single leading plain `text` titles a `role=\"menu\"`, or omit `role=\"menu\"` if you want a custom popover"
                } else if has_title_child {
                    "this `text` row keeps this `role=\"menu\"` popover from presenting as a native menu on iOS and macOS (its `aria-labelledby` already titles the menu, so extra `text` rows fall back to a painted popover with no default surface on iOS). Put section headings in `role=\"group\"` sections with `aria-labelledby`, or omit `role=\"menu\"` if you want a custom popover"
                } else {
                    "this `text` row keeps this `role=\"menu\"` popover from presenting as a native menu on iOS and macOS (it falls back to a painted popover with no default surface on iOS). Only a single leading plain `text` titles a `role=\"menu\"`; use `role=\"group\"` with `aria-labelledby` for section headings, or omit `role=\"menu\"` if you want a custom popover"
                };
                if seen_rows.insert(span_key(node.span())) {
                    out.push(LowerError {
                        id: "lower-menu-shape",
                        message: reason.into(),
                        span: node.span(),
                    });
                }
                *seen_leading = true;
            }
            other => {
                if seen_rows.insert(span_key(node.span())) {
                    out.push(LowerError {
                        id: "lower-menu-shape",
                        message: format!(
                            "this `{other}` row keeps this `role=\"menu\"` popover from presenting as a native menu on iOS and macOS (it falls back to a painted popover with no default surface on iOS). A native menu holds `button`/`link` rows, `hr` separators, `role=\"group\"` sections of buttons, and at most one leading plain `text` title (or omit `role=\"menu\"` if you want a custom popover)"
                        ),
                        span: node.span(),
                    });
                }
                *seen_leading = true;
            }
        }
    }
}

fn check_section_region(
    region: Structure<'_>,
    labelledby: &BTreeSet<&str>,
    computed_label: bool,
    seen_rows: &mut BTreeSet<(u32, u32, u32, u32)>,
    out: &mut Vec<LowerError>,
) {
    for node in region.roots() {
        if node.is_choice() {
            let [a, b] = node.regions();
            check_section_region(a, labelledby, computed_label, seen_rows, out);
            check_section_region(b, labelledby, computed_label, seen_rows, out);
            continue;
        }
        if node.repetition().is_some() {
            check_section_region(
                node.regions()[0],
                labelledby,
                computed_label,
                seen_rows,
                out,
            );
            continue;
        }
        if node.component_use().is_some() || node.is_slot() {
            continue;
        }
        let Some((tag, _, attrs)) = node.element() else {
            continue;
        };
        if is_ignored_row(attrs, labelledby, computed_label) {
            continue;
        }
        if matches!(tag, "button" | "link") {
            continue;
        }
        if seen_rows.insert(span_key(node.span())) {
            let what = if literal(attrs, "role") == Some("group") {
                "nested `role=\"group\"`".to_string()
            } else {
                format!("`{tag}`")
            };
            out.push(LowerError {
                id: "lower-menu-shape",
                message: format!(
                    "this {what} inside a `role=\"group\"` section keeps this `role=\"menu\"` popover from presenting as a native menu. A `role=\"group\"` menu section holds `button`/`link` rows only (plus any title child named by its `aria-labelledby`)"
                ),
                span: node.span(),
            });
        }
    }
}
