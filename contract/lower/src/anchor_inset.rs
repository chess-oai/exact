//! The authored slice of CSS `anchor()` popover block insets (LLP 1021 D2).
use crate::{err, LowerError};
use contract_syntax::{media::base_attr, Attr, Expr, Span, StyleDecl};
use exact_kernel::{
    position_try::anchor::{names_anchor, plain_inset, AnchorInset},
    StyleId, StyleValue,
};
use exact_plan::{BindingKind, BindingsRow};
use std::borrow::Cow;

const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

/// Enclosing element context for literal `anchor()` placement validation.
#[derive(Clone, Copy)]
pub(crate) enum Parent<'a> {
    /// The app root (no enclosing element).
    Root,
    /// Directly enclosed by an element with this tag.
    Tag(&'a str),
    /// Top level of an uninstantiated non-root component or slot.
    Unknown,
}

/// Accumulated diagnostics and attribute indices rejected by `anchor()` checks.
#[derive(Default)]
pub(crate) struct Checked {
    pub(crate) errors: Vec<LowerError>,
    pub(crate) skip: Vec<usize>,
}

fn inset(name: &str) -> bool {
    let name = base_attr(name);
    matches!(
        name,
        "inset" | "inset-inline" | "inset-inline-start" | "inset-inline-end"
    ) || SIDES.contains(&name)
}

fn unwrap_typed(mut value: &Expr) -> &Expr {
    while let Expr::Typed(inner, _, _) = value {
        value = inner;
    }
    value
}

fn literal_query(a: &Attr) -> bool {
    inset(&a.name) && matches!(unwrap_typed(&a.value), Expr::Str(text, _) if names_anchor(text))
}

fn refusal_error(a: &Attr, reason: &str) -> LowerError {
    LowerError {
        id: "lower-anchor-inset",
        message: format!("`{}`: {reason} is not built for anchor() insets", a.name),
        span: a.span,
    }
}

fn is_none(value: &Expr) -> bool {
    matches!(unwrap_typed(value), Expr::None(_))
}

/// Refuse an `anchor()` query that reached plain inset validation (a literal
/// branch inside a conditional or bound expression, or an unbuilt literal
/// checked directly by lint).
pub(crate) fn refuse_value(a: &Attr, span: Span) -> Result<(), LowerError> {
    if !matches!(unwrap_typed(&a.value), Expr::Str(..)) {
        return err(
            "lower-anchor-inset",
            format!(
                "`{}`: anchor() cannot appear in a conditional or bound expression; \
                 write the literal query directly on the element",
                a.name
            ),
            span,
        );
    }
    err(
        "lower-anchor-inset",
        format!(
            "`{}`: this anchor() form is not built; write literal anchor(top), \
             anchor(bottom), or anchor(center) on a popover's top or bottom",
            a.name
        ),
        span,
    )
}

/// Refuse `anchor()` queries declared inside a reusable `style` block.
pub(crate) fn style(a: &Attr) -> Result<(), LowerError> {
    if literal_query(a) {
        return Err(refusal_error(a, "a class-supplied value"));
    }
    Ok(())
}

/// The cold anchor row and canonical CSS spelling an admitted literal block inset lowers into.
pub(crate) fn row(a: &Attr) -> Option<(StyleId, &'static str)> {
    let Expr::Str(value, _) = unwrap_typed(&a.value) else {
        return None;
    };
    let parsed = AnchorInset::parse(value)?;
    match a.name.as_str() {
        "top" => Some((StyleId::AnchorTop, parsed.css())),
        "bottom" => Some((StyleId::AnchorBottom, parsed.css())),
        _ => None,
    }
}

/// The style rows an attribute writes, mapping admitted literal block `anchor()`
/// queries to `AnchorTop`/`AnchorBottom`.
pub(crate) fn rows_or(a: &Attr, ids: &[StyleId]) -> Vec<StyleId> {
    row(a).map_or_else(|| ids.to_vec(), |(r, _)| vec![r])
}

/// Map `AnchorTop`/`AnchorBottom` onto `Top`/`Bottom` in cascade deduplication
/// so a later `inset`/`top`/`bottom` overrides an earlier anchor row and vice versa.
pub(crate) fn cascade_row(binding: &BindingsRow) -> u16 {
    match binding.id {
        id if binding.kind == BindingKind::Style && id == StyleId::AnchorTop as u16 => {
            StyleId::Top as u16
        }
        id if binding.kind == BindingKind::Style && id == StyleId::AnchorBottom as u16 => {
            StyleId::Bottom as u16
        }
        id => id,
    }
}

/// The winning literal anchor inset attribute on an element, respecting later
/// `inset`/`top`/`bottom` overrides.
pub(crate) fn winning_query(attrs: &[Attr]) -> Option<&Attr> {
    let mut written = [false; 2];
    attrs.iter().rev().find(|a| match a.name.as_str() {
        "inset" => {
            written.fill(true);
            false
        }
        "top" | "bottom" => {
            !std::mem::replace(&mut written[usize::from(a.name == "bottom")], true)
                && row(a).is_some()
        }
        _ => false,
    })
}

/// Whether `target` (an element's own `top`/`bottom` `anchor()` attribute) is not
/// overridden by a later `inset` or same-side declaration on `attrs`.
pub(crate) fn is_winning_side(attrs: &[Attr], target: &Attr) -> bool {
    attrs
        .iter()
        .rev()
        .find(|a| a.name == "inset" || a.name == target.name)
        .is_some_and(|winner| std::ptr::eq(winner, target))
}

/// Validate all literal `anchor()` inset forms and surrounding popover
/// constraints, accumulating every refusal and returning rejected indices.
pub(crate) fn check(
    attrs: &[Attr],
    parent: Parent<'_>,
    is_substituted: impl Fn(&Expr) -> bool,
) -> Checked {
    let mut out = Checked::default();
    let mut valid_queries = Vec::new();
    for (i, a) in attrs.iter().enumerate() {
        if !literal_query(a) {
            continue;
        }
        let name = base_attr(&a.name);
        if name != a.name {
            let form = if a.name.starts_with("@media ") {
                "a media rule"
            } else {
                "a state look"
            };
            out.errors.push(refusal_error(a, form));
            out.skip.push(i);
            continue;
        }
        if matches!(
            name,
            "left" | "right" | "inset-inline" | "inset-inline-start" | "inset-inline-end"
        ) {
            out.errors.push(refusal_error(a, "inline-axis placement"));
            out.skip.push(i);
            continue;
        }
        if name == "inset" {
            out.errors.push(refusal_error(a, "the inset shorthand"));
            out.skip.push(i);
            continue;
        }
        let Expr::Str(value, _) = unwrap_typed(&a.value) else {
            out.errors.push(refusal_error(a, "a bound value"));
            out.skip.push(i);
            continue;
        };
        if AnchorInset::parse(value).is_none() {
            out.errors.push(LowerError {
                id: "lower-anchor-inset",
                message: format!(
                    "`{name}`: this anchor() form is not built. Calculations, fallback arguments, \
                     percentages and logical sides are unavailable. Use literal anchor(top), \
                     anchor(bottom), or anchor(center)"
                ),
                span: a.span,
            });
            out.skip.push(i);
            continue;
        }
        valid_queries.push(i);
    }
    if valid_queries.is_empty() {
        return out;
    }
    let query = &attrs[valid_queries[0]];
    if attrs
        .iter()
        .rev()
        .find(|a| a.name == "popover")
        .is_none_or(|a| is_none(&a.value))
    {
        out.errors.push(refusal_error(
            query,
            "placement outside the popover's own box",
        ));
        out.skip.extend(valid_queries);
        out.errors
            .sort_by_key(|e| (e.span.source_id, e.span.line, e.span.col));
        return out;
    }
    let bad_parent = match parent {
        Parent::Root => true,
        Parent::Tag(tag) => {
            debug_assert!(!crate::prose::text_container(tag) || crate::prose::lowers_to_text(tag));
            crate::prose::lowers_to_text(tag)
        }
        Parent::Unknown => false,
    };
    if bad_parent {
        out.errors.push(refusal_error(
            query,
            "placement on an app root or inline run",
        ));
        out.skip.extend(valid_queries);
        out.errors
            .sort_by_key(|e| (e.span.source_id, e.span.line, e.span.col));
        return out;
    }
    if winning_query(attrs).is_none() {
        out.errors
            .sort_by_key(|e| (e.span.source_id, e.span.line, e.span.col));
        return out;
    }
    let (mut seen_area, mut seen_position, mut seen_fallbacks) = (false, false, false);
    for (i, a) in attrs.iter().enumerate().rev() {
        let name = base_attr(&a.name);
        let conditional = name != a.name;
        if !conditional && is_substituted(&a.value) {
            match name {
                "position-area" => seen_area = true,
                "position" => seen_position = true,
                "position-try-fallbacks" => seen_fallbacks = true,
                _ => {}
            }
            continue;
        }
        let literal = |word: &str| matches!(unwrap_typed(&a.value), Expr::Str(v, _) if v.trim().eq_ignore_ascii_case(word));
        let none = is_none(&a.value);
        let reason = match name {
            "position-area" if conditional => "combining position-area with anchor()",
            "position-area" if !std::mem::replace(&mut seen_area, true) && !none => {
                "combining position-area with anchor()"
            }
            "position" if conditional => "placement other than fixed",
            "position"
                if !std::mem::replace(&mut seen_position, true) && !literal("fixed") && !none =>
            {
                "placement other than fixed"
            }
            "position-try-fallbacks" if conditional => {
                "fallbacks other than literal flip-block or none"
            }
            "position-try-fallbacks"
                if !std::mem::replace(&mut seen_fallbacks, true)
                    && !(literal("none") || literal("flip-block") || none) =>
            {
                "fallbacks other than literal flip-block or none"
            }
            _ => continue,
        };
        out.errors.push(refusal_error(a, reason));
        out.skip.push(i);
    }
    check_accompanying(attrs, &is_substituted, &mut out);
    out.errors
        .sort_by_key(|e| (e.span.source_id, e.span.line, e.span.col));
    out
}

/// Check `anchor()` insets on a lowering element, accumulating errors and
/// stripping rejected declarations so remaining attributes and children check.
pub(crate) fn filter_element(
    expanded: &[Attr],
    class_len: usize,
    parent_tag: Option<&str>,
    errors: &mut Vec<LowerError>,
) -> (Option<Vec<Attr>>, usize) {
    let checked = check(
        expanded,
        parent_tag.map_or(Parent::Root, Parent::Tag),
        |_| false,
    );
    errors.extend(checked.errors);
    if checked.skip.is_empty() {
        return (None, class_len);
    }
    let removed = checked.skip.iter().filter(|&&i| i < class_len).count();
    let kept = expanded
        .iter()
        .enumerate()
        .filter(|(i, _)| !checked.skip.contains(i))
        .map(|(_, a)| a.clone())
        .collect();
    (Some(kept), class_len - removed)
}

/// Check `anchor()` insets during lint (unused components or after type
/// failure), expanding known literal classes and deferring prop-supplied values.
pub(crate) fn check_lint(
    attrs: &[Attr],
    styles: &[StyleDecl],
    parent: Parent<'_>,
    is_substituted: impl Fn(&Expr) -> bool,
    class_has_prop: impl Fn(&Expr) -> bool,
) -> Checked {
    if !attrs.iter().any(literal_query) {
        return Checked::default();
    }
    let has_static_class = attrs
        .iter()
        .any(|a| a.name == "class" && !class_has_prop(&a.value));
    let mut class_rows = if has_static_class {
        crate::class::rows(attrs, &|name| {
            styles
                .iter()
                .find(|s| s.name == name)
                .map(|s| s.attrs.as_slice())
        })
        .ok()
        .flatten()
        .map(|(_, rows)| rows)
        .unwrap_or_default()
    } else {
        Vec::new()
    };
    class_rows.retain(|a| style(a).is_ok());
    let prefix = class_rows.len();
    let combined: Cow<'_, [Attr]> = if prefix == 0 {
        Cow::Borrowed(attrs)
    } else {
        class_rows.extend_from_slice(attrs);
        Cow::Owned(class_rows)
    };
    let checked = check(&combined, parent, is_substituted);
    let skip = checked
        .skip
        .into_iter()
        .filter_map(|i| i.checked_sub(prefix))
        .collect();
    Checked {
        errors: checked.errors,
        skip,
    }
}

fn check_accompanying(attrs: &[Attr], is_substituted: &impl Fn(&Expr) -> bool, out: &mut Checked) {
    let mut written = [false; 4];
    for (idx, a) in attrs.iter().enumerate().rev() {
        if !inset(&a.name) || out.skip.contains(&idx) {
            continue;
        }
        let name = base_attr(&a.name);
        let conditional = name != a.name;
        if !conditional && is_substituted(&a.value) {
            for (i, side) in SIDES.into_iter().enumerate() {
                if name == side || name == "inset" {
                    written[i] = true;
                }
            }
            continue;
        }
        let sides = if name == "inset" {
            match crate::shorthands::sides(name, &a.value) {
                Ok(sides) => sides,
                // Let downstream shorthand validation report malformed `inset`.
                Err(_) => continue,
            }
        } else {
            None
        };
        let mut bad = false;
        for (i, side) in SIDES.into_iter().enumerate() {
            if name != side && name != "inset" || !conditional && written[i] {
                continue;
            }
            let value = sides.as_ref().map_or(&a.value, |values| &values[i]);
            if conditional
                || row(a).is_none()
                    && !plain(
                        [StyleId::Top, StyleId::Right, StyleId::Bottom, StyleId::Left][i],
                        value,
                    )
            {
                bad = true;
            }
            if !conditional {
                written[i] = true;
            }
        }
        if bad {
            out.errors.push(refusal_error(
                a,
                "an accompanying inset other than a plain length",
            ));
            out.skip.push(idx);
        }
    }
}

fn plain(row: StyleId, value: &Expr) -> bool {
    let value = unwrap_typed(value);
    if matches!(value, Expr::None(_)) {
        return true;
    }
    match value {
        Expr::Str(text, _) => {
            if let Some((kind, values)) = crate::theme::measure_values(text) {
                return kind == exact_forma::Kind::Length
                    && !values.is_empty()
                    && values
                        .iter()
                        .all(|v| plain_inset(row, &StyleValue::Text(v.as_str().into())));
            }
            plain_inset(row, &StyleValue::Text(text.as_str().into()))
        }
        _ => crate::values::numeric_literal(value)
            .is_some_and(|n| plain_inset(row, &StyleValue::Number(n))),
    }
}
