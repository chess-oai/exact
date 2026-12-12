//! Dynamic counterparts of the web template's text-style fills.

use crate::style;
use exact_kernel::StyleId;
use exact_plan::{BindingKind, NodesRow, Plan};
use exact_web::host::template::Parts;

type Writes = Vec<(String, String, Option<String>)>;

fn binding(plan: &Plan, row: &NodesRow, id: StyleId) -> Option<bool> {
    row.bindings
        .iter()
        .map(|b| plan.binding(b))
        .find(|b| b.kind == BindingKind::Style && b.id == id as u16)
        .map(|b| style::literal(plan, plan.code(b.expr)).is_none())
}

fn said(name: &str) -> String {
    format!("--exact-said-{name}")
}

/// `map`, reading a value that names a type token or its size property as its
/// text style (fixed tokens via `styles.fixed`) or its mode-resolved fill
/// property (`styles.by_row[row_index]`).
pub(super) fn style_map(
    styles: &crate::emit::answers::SizeStyles,
    row_index: usize,
    map: &str,
) -> String {
    let fixed = &styles.fixed;
    let varying = &styles.by_row[row_index];
    if fixed.is_empty() && varying.is_empty() {
        return map.to_string();
    }
    let encode = |items: &[(String, String)]| -> String {
        items
            .iter()
            .map(|(v, s)| {
                format!(
                    "{}:{}",
                    serde_json::to_string(v).unwrap(),
                    serde_json::to_string(s).unwrap()
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let inner = if fixed.is_empty() {
        map.to_string()
    } else {
        format!(
            "(B=>v=>({map})(typeof v===\"string\"&&Object.hasOwn(B,v)?B[v]:v))({{{}}})",
            encode(fixed)
        )
    };
    if varying.is_empty() {
        inner
    } else {
        format!(
            "(V=>v=>typeof v===\"string\"&&Object.hasOwn(V,v)?V[v]:({inner})(v))({{{}}})",
            encode(varying)
        )
    }
}

/// Whether the element's leading is its shell's: a `select` that is no list, or a date or time field.
pub(super) fn shell_leading(parts: &Parts) -> bool {
    parts.tag == "select" && !parts.props.get("multiple").is_some_and(|v| v == "true")
        || parts.props.contains_key("data-exact-field")
}

pub(super) fn font_size(
    plan: &Plan,
    row: &NodesRow,
    parts: &Parts,
    styles: &crate::emit::answers::SizeStyles,
    control_size: bool,
    share: &mut impl FnMut(String) -> String,
) -> Writes {
    let shorthand = parts.props.contains_key("data-fontshorthand");
    let mut writes = vec![(
        "font-size".into(),
        if control_size { "" } else { "px" }.into(),
        (!control_size).then(|| share(style::TEXT_STYLE_MAP.to_string())),
    )];
    for (row_index, ((id, name), map)) in exact_web::css::text_style::ROWS
        .into_iter()
        .zip(&*style::TEXT_STYLE_ROWS)
        .enumerate()
    {
        let dynamic = binding(plan, row, id);
        if dynamic == Some(false) {
            continue;
        }
        if !shorthand
            && (parts.props.contains_key("data-button-style")
                || id == StyleId::LineHeight && parts.props.contains_key("data-native"))
        {
            continue;
        }
        let map = share(style_map(styles, row_index, map));
        let shell_leading = id == StyleId::LineHeight && shell_leading(parts);
        let fill = if shorthand {
            map.clone()
        } else {
            let marker = if shell_leading {
                exact_web::css::text_style::SHELL_LEADING.to_string()
            } else {
                said(name)
            };
            format!("v=>{{const t=({map})(v);return t==null?null:`var({marker},${{t}})`}}")
        };
        let (property, fill) = if dynamic == Some(true) {
            // No named style exposes the shell's own row, if this control has one.
            let absent = if shell_leading {
                format!("var({})", exact_web::css::text_style::CONTROL_LEADING)
            } else {
                // Custom-property `initial` is invalid, so the inherited row's var() inherits.
                "initial".into()
            };
            (
                style::style_fallback(name),
                format!("v=>({fill})(v)??{absent:?}"),
            )
        } else {
            (name.into(), fill)
        };
        writes.push((property, String::new(), Some(fill)));
        if shorthand && dynamic.is_none() {
            writes.push((
                said(name),
                String::new(),
                Some(format!("v=>({map})(v)==null?null:\" \"")),
            ));
        }
    }
    writes
}

pub(super) fn longhand(
    plan: &Plan,
    row: &NodesRow,
    parts: &Parts,
    id: StyleId,
    normal: &str,
    start: Option<&str>,
    writes: &mut Writes,
) {
    let name = style::css_property(id);
    let shorthand = parts.props.contains_key("data-fontshorthand");
    let control_start = parts.props.contains_key("data-button-style")
        || id == StyleId::LineHeight && parts.props.contains_key("data-native");
    let dynamic_size = binding(plan, row, StyleId::FontSize) == Some(true)
        && parts.tag != "img"
        && (shorthand || !control_start);
    if dynamic_size {
        for (property, _, map) in writes
            .iter_mut()
            .filter(|(property, _, _)| *property == name)
        {
            let fallback = format!("var({})", style::style_fallback(property));
            let inner = map.take().unwrap_or_else(|| "v=>v".into());
            *map = Some(format!("v=>({inner})(v)??{fallback:?}"));
        }
    }
    let absent = if dynamic_size && shorthand {
        format!(
            "({})==null?null:\" \"",
            start.expect("a bound shorthand has its size expression")
        )
    } else {
        "null".into()
    };
    // A clear cancels this node's start, while `none` exposes it again.
    writes.push((
        said(&name),
        String::new(),
        Some(format!(
            "v=>v==null?{absent}:/^\\s*(unset|inherit)\\s*$/i.test(v)||!{normal}({name:?},String(v))?\"inherit\":\" \""
        )),
    ));
}

/// Optional module imports driven by `Uses` outside `rt.js` (`budget.js` and
/// `control-font-size.js`), keeping apps that never use them at zero bytes.
pub(crate) fn extra_imports(uses: &crate::code::Uses) -> String {
    let mut out = String::new();
    if !uses.budget.is_empty() {
        let names: Vec<_> = uses.budget.iter().map(String::as_str).collect();
        out.push_str(&format!(
            "import{{{}}}from\"./budget.js\";",
            names.join(",")
        ));
    }
    if uses.consts.contains_key("$textStyles") {
        out.push_str("import{controlFontSize as $controlFontSize}from\"./control-font-size.js\";");
    }
    out
}
