//! HTML text-field types, value sanitization, and UTF-16 `maxlength` truncation.

use crate::generated::{NodeType, PropId};
use crate::props::PropList;

/// A textarea's API value has one LF for each CRLF or lone CR in its raw
/// value. Selection, editing and layout use those same characters.
pub fn textarea_value(value: &str) -> std::borrow::Cow<'_, str> {
    if value.contains('\r') {
        value.replace("\r\n", "\n").replace('\r', "\n").into()
    } else {
        value.into()
    }
}

/// HTML's resolved `<input>` `type` keyword (HTML Living Standard §4.10.5):
/// known keywords ASCII-case-insensitively, and any absent or unrecognized
/// value falling back to `"text"`.
pub fn resolved_input_type(props: &PropList) -> &'static str {
    let Some(raw) = props.str(PropId::Type) else {
        return "text";
    };
    const KNOWN: [&str; 22] = [
        "hidden",
        "text",
        "search",
        "tel",
        "url",
        "email",
        "password",
        "date",
        "month",
        "week",
        "time",
        "datetime-local",
        "number",
        "range",
        "color",
        "checkbox",
        "radio",
        "file",
        "submit",
        "image",
        "reset",
        "button",
    ];
    KNOWN
        .into_iter()
        .find(|kind| raw.eq_ignore_ascii_case(kind))
        .unwrap_or("text")
}

/// Whether an input's `type` is one whose value HTML holds as a line of text
/// (including absent or unrecognized types, which HTML treats as `"text"`).
pub fn is_text_input_type(props: &PropList) -> bool {
    matches!(
        resolved_input_type(props),
        "text" | "search" | "url" | "tel" | "email" | "password"
    )
}

/// Whether an input's `type` supports HTML's text-selection APIs
/// (`selectionStart`, `selectionEnd`, `setSelectionRange`, `setRangeText`):
/// `text`, `search`, `url`, `tel`, `password`, and any unrecognized `type`
/// (which falls back to `"text"`), excluding `email`, `number`, and non-text
/// controls.
pub fn has_text_selection_api(props: &PropList) -> bool {
    matches!(
        resolved_input_type(props),
        "text" | "search" | "url" | "tel" | "password"
    )
}

/// Whether an input's `type` is a plain (non-password) single-line text field
/// (`text`, `search`, `url`, `tel`, `email`, or an unrecognized `type` falling
/// back to `"text"`).
pub fn is_plain_text_input_type(props: &PropList) -> bool {
    matches!(
        resolved_input_type(props),
        "text" | "search" | "url" | "tel" | "email"
    )
}

/// The value a text field shows when its binding supplies its text: its
/// [`field_value`].
pub fn bound_field_value(props: &PropList) -> std::borrow::Cow<'_, str> {
    field_value(props, props.str(PropId::Value).unwrap_or(""))
}

/// The bound `value` prop as a node holds it: [`bound_field_value`] for a
/// `TextInput`, and the raw `value` string for any other control (such as a
/// `select`, whose `type` prop is `"select"`).
pub fn bound_value(node_type: NodeType, props: &PropList) -> std::borrow::Cow<'_, str> {
    if node_type == NodeType::TextInput {
        bound_field_value(props)
    } else {
        props.str(PropId::Value).unwrap_or("").into()
    }
}

/// `value` as a field holds it: a textarea's API value, and a text input's
/// value without U+000A and U+000D (and, for `url` and `email`, without
/// leading or trailing ASCII tab, form feed, or space), per HTML's
/// [value sanitization algorithm]. A number field holds its bound value as
/// written. The result borrows `value` where the field holds it as written,
/// so an owned one differs from it.
///
/// [value sanitization algorithm]: https://html.spec.whatwg.org/multipage/input.html#value-sanitization-algorithm
pub fn field_value<'a>(props: &PropList, value: &'a str) -> std::borrow::Cow<'a, str> {
    if props.str(PropId::SemanticTag) == Some("textarea") {
        textarea_value(value)
    } else if is_text_input_type(props) {
        let trims = matches!(resolved_input_type(props), "url" | "email");
        const OUTER: [char; 3] = ['\t', '\u{c}', ' '];
        if value.contains(['\n', '\r']) {
            let stripped = value.replace(['\n', '\r'], "");
            if trims {
                stripped.trim_matches(OUTER).to_owned().into()
            } else {
                stripped.into()
            }
        } else if trims {
            let trimmed = value.trim_matches(OUTER);
            if trimmed.len() == value.len() {
                value.into()
            } else {
                trimmed.to_owned().into()
            }
        } else {
            value.into()
        }
    } else {
        value.into()
    }
}

/// Whether `value` is a valid finite HTML floating-point number (WHATWG HTML
/// §2.4.4.3), used by `<input type="number">` value sanitization.
pub fn is_valid_floating_point_number(value: &str) -> bool {
    let body = value.strip_prefix('-').unwrap_or(value);
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(at) => (&body[..at], Some(&body[at + 1..])),
        None => (body, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mantissa_ok = match mantissa.split_once('.') {
        Some((whole, frac)) => (whole.is_empty() || digits(whole)) && digits(frac),
        None => digits(mantissa),
    };
    let exponent_ok = exponent.is_none_or(|e| digits(e.strip_prefix(['-', '+']).unwrap_or(e)));
    mantissa_ok && exponent_ok && value.parse::<f64>().is_ok_and(f64::is_finite)
}

/// HTML's maxlength applies to text field types and textarea, not number or controls.
pub fn text_maxlength(props: &crate::PropList) -> Option<usize> {
    if props.str(PropId::SemanticTag) != Some("textarea") && !is_text_input_type(props) {
        return None;
    }
    props
        .get(PropId::Maxlength)
        .and_then(crate::PropValue::as_int)
        .and_then(|n| usize::try_from(n).ok())
}

/// A user-entered replacement truncated on a scalar boundary to the HTML UTF-16 limit.
/// Authored value updates never call this; they may be longer than maxlength.
pub fn limit_text<'a>(props: &crate::PropList, text: &'a str) -> &'a str {
    let Some(limit) = text_maxlength(props) else {
        return text;
    };
    let mut length = 0;
    for (index, scalar) in text.char_indices() {
        length += scalar.len_utf16();
        if length > limit {
            return &text[..index];
        }
    }
    text
}
