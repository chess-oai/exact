//! SVG element attribute admission, named refusals, and staged host checks
//! (LLP 1055.000 D17).

use crate::{err, svg, tags, LowerError};
use contract_syntax::{Attr, Span};
use std::borrow::Cow;

const DEFS: &str =
    "defs linearGradient radialGradient stop symbol clipPath marker mask pattern filter";

/// Decide an attribute on an SVG element (`tag`) that `svg::owners` does not
/// claim: admit it (subject to staged host support), or refuse it with its
/// named diagnostic (`lower-svg-attr`).
pub(crate) fn check(tag: &str, a: &Attr) -> Result<(), LowerError> {
    debug_assert!(svg::is_element(tag) || matches!(tag, "svg" | "text"));
    debug_assert!(svg::owners(&a.name).is_none());
    let fe = svg::FE.contains(&tag);
    // @ref LLP 1055.000 D17 — rendering elements handle `press`, `hover`,
    // `focus` and `blur`, and take `tabindex`.
    let event = matches!(
        tags::attr(&a.name),
        Some(tags::AttrTarget::Handler(
            "press" | "hover" | "focus" | "blur"
        ))
    );
    let tabindex = a.name == "tabindex";
    let renders = !fe && tag != "tspan" && !DEFS.split(' ').any(|d| d == tag);
    let sized =
        matches!(
            tag,
            "rect" | "svg" | "use" | "mask" | "pattern" | "foreignObject" | "filter"
        ) || (fe && !tag.starts_with("feFunc") && !tag.ends_with("Light") && tag != "feMergeNode");
    let admitted = svg::shared(&a.name)
        || ((event || tabindex) && renders)
        || (sized && matches!(a.name.as_str(), "width" | "height"))
        || (matches!(tag, "use" | "linearGradient" | "radialGradient" | "pattern")
            && a.name == "href")
        || (tag == "svg" && matches!(a.name.as_str(), "overflow" | "overflow-x" | "overflow-y"))
        || (fe && (svg::is_length_prop(&a.name) || a.name == "type"));
    if admitted {
        return check_focus_host(&a.name, a.span);
    }
    let why: Cow<'static, str> = match a.name.as_str() {
        _ if event && tag == "tspan" => format!(
            "a `tspan` is a text run inside `text` and handles no events of its own (LLP 1055.000 D17). Put `{}` on its parent `text` or the `svg`",
            a.name
        )
        .into(),
        _ if tabindex && tag == "tspan" => {
            "a `tspan` is a text run inside `text` and takes no focus of its own (LLP 1055.000 D17). Put `tabindex` on its parent `text` or the `svg`"
                .into()
        }
        _ if event => "a definition handles no events: it renders only where it is referenced (LLP 1055.000 D17)".into(),
        _ if tabindex => "a definition takes no focus: it renders only where it is referenced (LLP 1055.000 D17)".into(),
        n if n == "role" || n.starts_with("aria-") => "a shape is not an accessibility element yet (owed to LLP 1055.000 D17). Today, name the drawing on its `svg` and give each part a row outside it".into(),
        _ if matches!(tags::attr_valued(&a.name, &a.value), Some(tags::AttrTarget::Handler(_))) => {
            handler_refusal(&a.name)
        }
        n if contract_syntax::state::state_of(n).is_some() => "a state block on an SVG element is a later stage (LLP 1055.000 D17). Today, `hover=` sets a state that `fill` or `opacity` reads".into(),
        _ => "it does not apply to an SVG element".into(),
    };
    err(
        "lower-svg-attr",
        format!("`{}` on `{tag}`: {why}", a.name),
        a.span,
    )
}

/// Refusal for a handler other than `press`, `hover`, `focus`, `blur`: suggest
/// the outer `svg` only when `svg` accepts that handler.
fn handler_refusal(event: &str) -> Cow<'static, str> {
    const LATER: &str = "an SVG element takes `press`, `hover`, `focus` and `blur`; its other handlers are a later stage (LLP 1055.000 D17)";
    match event {
        "pointerdown" | "pointerup" | "pointercancel" | "pointermove" | "dblclick"
        | "contextmenu" | "wheel" | "focusin" | "focusout" | "key" | "keycapture" | "keyup"
        | "copy" | "cut" | "paste" | "drop" | "dragenter" | "dragover" | "dragleave" | "pan"
        | "panrelease" | "pinch" | "pinchrelease" | "heightrelease" | "intersect" | "resize"
        | "beforeunload" | "scroll" | "scrollend" | "scrolldragstart" | "scrolldragend"
        | "midimessage" => format!("{LATER}. Today, put `{event}` on the `svg`").into(),
        "swipe" => {
            format!("{LATER}. Today, put `swipe` with `swipe-flick` or `swipe-follow` on the `svg`")
                .into()
        }
        "transformgeometry" | "transformrelease" => {
            format!("{LATER}. Today, put `transformgeometry` and `transformrelease` on the `svg`")
                .into()
        }
        "beforeinput" | "compositionstart" | "compositionend" => {
            "it requires a plain text `input` or `textarea`".into()
        }
        "selectionchange" => "it belongs to `text`, a plain text `input` or `textarea`".into(),
        "input" | "change" => "it belongs to `input`, `textarea` or `select`".into(),
        "select" => "it belongs to `input` or `textarea`".into(),
        "submit" => "it belongs to `input`".into(),
        _ => "it does not apply to an SVG element".into(),
    }
}

/// watchOS has no keyboard focus or per-shape SVG focus (LLP 1055.000 D17).
fn check_focus_host(attr: &str, span: Span) -> Result<(), LowerError> {
    if !matches!(attr, "focus" | "blur" | "tabindex") {
        return Ok(());
    }
    let targets: Vec<_> = crate::icons::shipped()
        .into_iter()
        .filter(|t| t.name == "watchos")
        .map(|t| t.described())
        .collect();
    if targets.is_empty() {
        return Ok(());
    }
    err(
        "lower-svg-focus-host",
        format!(
            "`{attr}` on an SVG element is unavailable on {} (LLP 1055.000 D17); put `{attr}` on a box or the `svg` instead",
            targets.join(", "),
        ),
        span,
    )
}
