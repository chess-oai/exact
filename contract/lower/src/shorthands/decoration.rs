//! CSS Text Decoration 3/4 `text-decoration` 4-part shorthand parser (LLP 1001).
use super::{err, words};
use crate::LowerError;
use contract_syntax::Span;
use exact_kernel::StyleId;

pub(super) fn parse(text: &str, span: Span, authored_ok: bool) -> Result<[String; 4], LowerError> {
    if let Some(rows) = super::unset::<4>(text) {
        return Ok(rows);
    }
    let tokens = words(text);
    if tokens.is_empty() {
        return err(
            "lower-css-shorthand",
            "text-decoration needs a CSS component",
            span,
        );
    }
    let mut none = false;
    let mut underline = false;
    let mut strike = false;
    let mut style: Option<String> = None;
    let mut color: Option<String> = None;
    let mut thickness: Option<String> = None;
    let mut unknowns: Vec<&str> = Vec::new();
    for word in tokens {
        let lower = word.to_ascii_lowercase();
        match lower.as_str() {
            "none" => {
                if none || underline || strike {
                    return err(
                        "lower-css-shorthand",
                        "`text-decoration` cannot mix `none` with another line keyword",
                        span,
                    );
                }
                none = true;
            }
            "underline" => {
                if underline || none {
                    return err(
                        "lower-css-shorthand",
                        "`text-decoration` has duplicate or conflicting line keywords",
                        span,
                    );
                }
                underline = true;
            }
            "line-through" => {
                if strike || none {
                    return err(
                        "lower-css-shorthand",
                        "`text-decoration` has duplicate or conflicting line keywords",
                        span,
                    );
                }
                strike = true;
            }
            "underline-line-through" => {
                return err(
                    "lower-css-shorthand",
                    "`underline-line-through` is spelled `underline line-through`, CSS's two keywords (LLP 1081)",
                    span,
                );
            }
            "solid" | "double" | "dotted" | "dashed" | "wavy" => {
                if style.replace(lower).is_some() {
                    return err(
                        "lower-css-shorthand",
                        "`text-decoration` has more than one decoration style",
                        span,
                    );
                }
            }
            "auto" | "from-font" => {
                if thickness.replace(lower).is_some() {
                    return err(
                        "lower-css-shorthand",
                        "`text-decoration` has more than one decoration thickness",
                        span,
                    );
                }
            }
            "currentcolor" => {
                if color.replace("currentcolor".into()).is_some() {
                    return err(
                        "lower-css-shorthand",
                        "`text-decoration` has more than one decoration color",
                        span,
                    );
                }
            }
            _ => {
                use exact_kernel::style::{relative, scale, TextDecorationThickness};
                let length = scale::is_base(word)
                    || crate::theme::measure_named(word) == Some(exact_forma::Kind::Length);
                let is_thickness = word == "0"
                    || length
                    || ((lower.ends_with('%') || lower.ends_with("px"))
                        && TextDecorationThickness::parse(word).is_some())
                    || relative::parse(word).is_some_and(|(u, n)| {
                        !matches!(
                            u,
                            relative::Unit::TextStyle(_) | relative::Unit::TextStyleAtMost(_)
                        ) && n >= 0.0
                    })
                    || lower.starts_with("calc(")
                    || lower.starts_with("min(")
                    || lower.starts_with("max(")
                    || lower.starts_with("clamp(");
                if is_thickness {
                    if thickness.replace(word.into()).is_some() {
                        return err(
                            "lower-css-shorthand",
                            "`text-decoration` has more than one decoration thickness",
                            span,
                        );
                    }
                    continue;
                }
                let mut probe = exact_kernel::StyleProps::default();
                if probe
                    .set_dynamic(
                        StyleId::TextDecorationColor,
                        &exact_kernel::StyleValue::Text(word.into()),
                    )
                    .is_ok()
                {
                    if color.replace(word.into()).is_some() {
                        return err(
                            "lower-css-shorthand",
                            "`text-decoration` has more than one decoration color",
                            span,
                        );
                    }
                    continue;
                }
                unknowns.push(word);
            }
        }
    }
    if let Some(&word) = unknowns.first() {
        if let Some(edit) = crate::edits::role_hint(word, true) {
            let edit = edit.shifted(text.find(word).unwrap_or(0));
            return err(
                "lower-css-shorthand",
                edit.lead("text-decoration", text),
                span,
            );
        }
        if let Some(e) = crate::theme::shorthand_unknown_token(
            "text-decoration",
            text,
            span,
            thickness.is_none(),
            color.is_none(),
            &unknowns,
            authored_ok,
        ) {
            return Err(e);
        }
        return err(
            "lower-css-shorthand",
            format!(
                "`{word}` is not an admitted `text-decoration` line, style, color or thickness{}",
                crate::edits::role_hint(word, false)
                    .map(|e| format!("; {}", e.clause()))
                    .unwrap_or_default()
            ),
            span,
        );
    }
    let line = match (underline, strike) {
        (true, true) => "underline line-through",
        (true, false) => "underline",
        (false, true) => "line-through",
        _ => "none",
    };
    Ok([
        line.into(),
        style.unwrap_or_else(|| "solid".into()),
        color.unwrap_or_else(|| "currentcolor".into()),
        thickness.unwrap_or_else(|| "auto".into()),
    ])
}
