//! CSS UI 4 `outline` shorthand in `:focus-visible` (LLP 1104 D6, LLP 1121 D8).
//! Admits `none`, `unset`, or `<width>? solid <color>?` (in any component order).
use super::{err, unset, words};
use crate::LowerError;
use contract_syntax::Span;
use exact_kernel::StyleId;

pub(super) fn parse(text: &str, span: Span) -> Result<[String; 3], LowerError> {
    if let Some(rows) = unset::<3>(text) {
        return Ok(rows);
    }
    let tokens = words(text);
    if tokens.is_empty() {
        return err(
            "lower-css-shorthand",
            "`:focus-visible outline` needs `none` or `<width> solid <color>`",
            span,
        );
    }
    let mut width: Option<String> = None;
    let mut style: Option<&'static str> = None;
    let mut color: Option<String> = None;
    for word in tokens {
        let lower = word.to_ascii_lowercase();
        match lower.as_str() {
            "none" | "solid" => {
                let kind = if lower == "solid" { "solid" } else { "none" };
                if style.replace(kind).is_some() {
                    return err(
                        "lower-css-shorthand",
                        "`:focus-visible outline` has more than one outline style",
                        span,
                    );
                }
            }
            "dotted" | "dashed" | "double" | "groove" | "ridge" | "inset" | "outset" | "auto"
            | "hidden" => {
                return err(
                    "lower-css-shorthand",
                    format!(
                        "`:focus-visible outline`: `{word}` is not supported; `:focus-visible outline` takes `solid` (e.g. `\"2px solid AccentColor\"`) or `none`"
                    ),
                    span,
                );
            }
            "thin" | "medium" | "thick" => {
                let px = match lower.as_str() {
                    "thin" => "1px",
                    "medium" => "3px",
                    _ => "5px",
                };
                if width.replace(px.into()).is_some() {
                    return err(
                        "lower-css-shorthand",
                        "`:focus-visible outline` has more than one width",
                        span,
                    );
                }
            }
            "currentcolor" => {
                if color.replace("currentcolor".into()).is_some() {
                    return err(
                        "lower-css-shorthand",
                        "`:focus-visible outline` has more than one color",
                        span,
                    );
                }
            }
            _ => {
                let mut probe = exact_kernel::StyleProps::default();
                let val = exact_kernel::StyleValue::Text(word.into());
                if probe.set_dynamic(StyleId::OutlineWidth, &val).is_ok() {
                    if width.replace(word.into()).is_some() {
                        return err(
                            "lower-css-shorthand",
                            "`:focus-visible outline` has more than one width",
                            span,
                        );
                    }
                    continue;
                }
                if probe.set_dynamic(StyleId::OutlineColor, &val).is_ok() {
                    if color.replace(word.into()).is_some() {
                        return err(
                            "lower-css-shorthand",
                            "`:focus-visible outline` has more than one color",
                            span,
                        );
                    }
                    continue;
                }
                if let Some(edit) = crate::edits::role_hint(word, true) {
                    let edit = edit.shifted(text.find(word).unwrap_or(0));
                    return err("lower-css-shorthand", edit.lead("outline", text), span);
                }
                use exact_kernel::style::{scale, theme};
                let length = scale::is_base(word)
                    || crate::theme::measure_named(word) == Some(exact_forma::Kind::Length);
                if crate::theme::scan::dotted_name(word)
                    && theme::bound()
                    && !theme::names(word)
                    && !length
                {
                    return err(
                        "forma-unknown-token",
                        format!(
                            "`outline=\"{text}\"`: `{word}` is no token of this app's design and no role"
                        ),
                        span,
                    );
                }
                return err(
                    "lower-css-shorthand",
                    format!(
                        "`{word}` is not an admitted `:focus-visible outline` width, style or color; write `none` or `<width> solid <color>` (e.g. `\"2px solid AccentColor\"`)"
                    ),
                    span,
                );
            }
        }
    }
    match style {
        Some("none") => {
            if width.is_some() || color.is_some() {
                return err(
                    "lower-css-shorthand",
                    "`:focus-visible outline=\"none\"` takes no width or color; write `outline=\"none\"` alone",
                    span,
                );
            }
            Ok(["0px".into(), "none".into(), "currentcolor".into()])
        }
        Some("solid") => Ok([
            width.unwrap_or_else(|| "3px".into()),
            "solid".into(),
            color.unwrap_or_else(|| "currentcolor".into()),
        ]),
        _ => err(
            "lower-css-shorthand",
            "`:focus-visible outline` needs `solid` (CSS's initial `outline-style` is `none`): e.g. `outline=\"2px solid AccentColor\"`, or `none`",
            span,
        ),
    }
}
