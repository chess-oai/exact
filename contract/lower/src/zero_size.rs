//! A pressable box with nothing to press.

use crate::{err, LowerError};
use contract_syntax::Span;

/// A `button` or `link` with nothing to press: no children, no size and no
/// insets that size it (LLP 1017 P1c), refused before layout could find it.
pub(crate) fn check(
    tag: &str,
    attrs: &[contract_syntax::Attr],
    children: &[contract_syntax::Node],
    span: Span,
) -> Result<(), LowerError> {
    const SIZES: &[&str] = &[
        "width",
        "height",
        "flex",
        "flex-grow",
        "flex-basis",
        "padding",
        "padding-top",
        "padding-right",
        "padding-bottom",
        "padding-left",
        "padding-inline",
        "padding-inline-start",
        "padding-inline-end",
        "min-width",
        "min-height",
    ];
    // An absolutely positioned box is sized by its insets (CSS 2 §10.3.7,
    // §10.6.4): `inset=0`, or `top` with `bottom` or `left` with `right`
    // (ledger2 Rough 4: a modal's backdrop button was refused).
    let has = |name: &str| attrs.iter().any(|a| a.name == name);
    let positioned = attrs.iter().any(|a| {
        a.name == "position"
            && !matches!(&a.value, contract_syntax::Expr::Str(s, _)
                if matches!(s.as_str(), "static" | "relative" | "sticky"))
    });
    let inset = positioned
        && (has("inset")
            || has("top") && has("bottom")
            || has("left") && has("right")
            || has("inset-inline")
            || has("inset-inline-start") && has("inset-inline-end"));
    if matches!(tag, "button" | "link")
        && children.is_empty()
        && !inset
        && !attrs.iter().any(|a| SIZES.contains(&a.name.as_str()))
    {
        return err(
            "lower-zero-size",
            format!("`{tag}` has no children and no size, so it has zero area and nothing to press: give it children or a size"),
            span,
        );
    }
    Ok(())
}
