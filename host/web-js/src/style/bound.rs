//! What data can give the plan's elements (LLP 1047.003 D1).

use super::{decides_tag, literal};
use exact_kernel::{NodeType, PropId, StyleId};
use exact_plan::{BindingKind, Plan};
use exact_web::host::template::{attributes_by_data, tags_by_data};
use std::collections::BTreeSet;

/// A folded anchor query in a plain inset row, or a folded bare-node `outline: solid`,
/// still requires a runtime effect to journal its refusal.
pub(crate) fn binding_literal(
    plan: &Plan,
    b: &exact_plan::BindingsRow,
) -> Option<exact_plan::Value> {
    literal(plan, plan.code(b.expr)).filter(|v| {
        b.kind != BindingKind::Style
            || !StyleId::from_bit(b.id as u32)
                .zip(v.as_str())
                .is_some_and(|(row, text)| {
                    exact_kernel::position_try::anchor::refuses_bound(row, text)
                        || (row == StyleId::OutlineStyle
                            && text.trim().eq_ignore_ascii_case("solid"))
                })
    })
}

// A rejected computed declaration journals and returns `fallback` (`"unset"` or `null`).
fn invalid_value(row: &str, fallback: &str) -> String {
    format!("(()=>{{const e=globalThis.exact;e?.journal?.push(`t=${{e.now?.()??0}} invalid {row} value ${{JSON.stringify(v)}}; unset`);return {fallback}}})()")
}

// A rejected computed declaration uses CSS unset, while null removes it.
pub(super) fn invalid_unset(row: &str) -> String {
    invalid_value(row, "\"unset\"")
}

pub(super) static Z_INDEX_MAP: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        "v=>{{const z=({})(v);return Number.isNaN(z)?{}:z}}",
        crate::paint::Z_INDEX,
        invalid_unset("z-index")
    )
});

// The bounded cursor vocabulary is the schema's, including dynamic bindings.
pub(super) static CURSOR_MAP: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        "v=>{{if(v==null)return null;if(typeof v===\"string\"){{v=v.trim().toLowerCase();if({:?}.includes(v)||v===\"inherit\"||v===\"unset\")return v}}return {}}}",
        StyleId::Cursor.enum_names(),
        invalid_unset("cursor")
    )
});

// Match `PositionArea::from_css`: ASCII case/whitespace normalization in the
// admitted keyword order (`StyleId::PositionArea.enum_names()`), plus empty or
// `unset` clears; reject unadmitted CSS strings like `self-inline-start` or
// reordered spellings.
pub(super) static POSITION_AREA_MAP: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        r#"v=>{{if(v==null)return null;if(typeof v==="string"){{const n=v.replace(/^[ \t\n\r\f]+|[ \t\n\r\f]+$/g,"").replace(/[ \t\n\r\f]+/g," ").replace(/[A-Z]/g,c=>c.toLowerCase());if(n===""||n==="unset")return"unset";if({:?}.includes(n))return n}}return {}}}"#,
        StyleId::PositionArea.enum_names(),
        invalid_unset("position-area")
    )
});

// Bare-node `outline` / `outline-style` admits only `none` (and empty/`unset` to clear);
// `solid` belongs in `:focus-visible` looks alone (LLP 1104 D6). Clears and refusals return
// `null` so the inline property is removed rather than setting `outline-style: unset` (which
// computes to `none` and suppresses the UA `:focus-visible` ring).
pub(super) static OUTLINE_STYLE_MAP: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        r#"v=>v==null?null:typeof v==="string"&&/^\s*(?:none|unset)?\s*$/i.test(v)?(/^\s*none\s*$/i.test(v)?"none":null):({})"#,
        invalid_value("outline-style", "null")
    )
});

pub(super) static SCHEME_MAP: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        r#"v=>v==null?v:v==="light"||v==="dark"?v:/^\s*(normal|inherit|unset)\s*$/i.test(v)?"unset":{}"#,
        invalid_unset("color-scheme")
    )
});

// Bound `animation-range` matches `kernel/src/timeline/range.rs::AnimationRange::parse_text`
// and `StyleValue::text_unsets`: clears on null/empty/`unset`/normal, canonicalizes valid
// ranges, and returns `false` on anything the kernel refuses.
const ANIMATION_RANGE_PARSE: &str = r#"v=>{if(v==null)return null;if(typeof v!=="string")return false;if(/^\s*(?:unset)?\s*$/i.test(v))return null;const t=v.replace(/^[ \t\n\r\f]+|[ \t\n\r\f]+$/g,"");const ws=t?t.split(/[ \t\n\r\f]+/):[];const off=s=>{let u="",n=s;if(s.endsWith("%")){u="%";n=s.slice(0,-1)}else if(s.length>=2&&/px$/i.test(s)){u="px";n=s.slice(0,-2)}if(!/^[+-]?(?:\d+(?:\.\d+)?|\.\d+)(?:[eE][+-]?\d+)?$/.test(n))return null;const f=Math.fround(+n);if(!Number.isFinite(f))return null;const val=+n||0;if(!u)return f===0?["px",0,0]:null;return[u,f===0?0:f,val]};const names=["cover","contain","entry","exit","entry-crossing","exit-crossing"];const edges=[];for(let i=0;i<ws.length;){const tok=ws[i++],lo=tok.replace(/[A-Z]/g,c=>c.toLowerCase()),atStart=!edges.length;if(lo==="normal")edges.push([null,"%",atStart?0:100,atStart?0:100]);else if(names.includes(lo)){const o=i<ws.length?off(ws[i]):null;if(o){i++;edges.push([lo,o[0],o[1],o[2]])}else edges.push([lo,"%",atStart?0:100,atStart?0:100])}else{const o=off(tok);if(!o)return false;edges.push([null,o[0],o[1],o[2]])}}const eq=(a,b)=>a[0]===b[0]&&a[1]===b[1]&&a[2]===b[2];const S=[null,"%",0,0],E=[null,"%",100,100];let ends;if(edges.length===1){if(eq(edges[0],S))return null;ends=[edges[0],[edges[0][0],"%",100,100]]}else if(edges.length===2){if(eq(edges[0],S)&&eq(edges[1],E))return null;ends=edges}else return false;const fmt=(e,w)=>!e[0]&&eq(e,w)?"normal":(e[0]?`${e[0]} `:"")+`${e[3]}${e[1]}`;return`${fmt(ends[0],S)} ${fmt(ends[1],E)}`}"#;

pub(super) static ANIMATION_RANGE_MAP: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| {
        format!(
            "v=>{{const r=({ANIMATION_RANGE_PARSE})(v);return r===false?{}:r}}",
            invalid_value("animation-range", "null")
        )
    });

pub(super) static ANIMATION_RANGE_SILENT: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| {
        format!("v=>{{const r=({ANIMATION_RANGE_PARSE})(v);return r===false?null:r}}")
    });

pub(super) static CORNER_MAP: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        r#"v=>v==null?v:typeof v!=="string"||/-apple-continuous/i.test(v)?{}:v.replace(/-exact-continuous/gi,"superellipse(1.6)")"#,
        invalid_unset("corner-shape")
    )
});

/// Page-style tokens for every tag a bound prop can select and every attribute
/// the web host can derive from a bound row. The build keeps their CSS whether
/// the Bun renderer or the Rust renderer writes the page (LLP 1047.003 D1).
pub fn bound_tokens(plan: &Plan) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    for node in plan.nodes.iter() {
        let Some(node_type) = NodeType::from_wire(node.node_type) else {
            continue;
        };
        let mut bound = false;
        for row in node.bindings.iter().map(|b| plan.binding(b)) {
            if !matches!(row.kind, BindingKind::Prop | BindingKind::Style)
                || binding_literal(plan, &row).is_some()
            {
                continue;
            }
            bound = true;
            if row.kind != BindingKind::Prop {
                continue;
            }
            if let Some(prop) = PropId::from_wire(row.id).filter(|p| {
                decides_tag(plan, &node, *p)
                    || matches!(
                        p,
                        PropId::AccessibilityRole | PropId::AccessibilityHeadingLevel
                    )
            }) {
                tokens.extend(
                    tags_by_data(node_type, prop)
                        .iter()
                        .map(|t| format!("t:{t}")),
                );
            }
        }
        if bound {
            tokens.extend(
                attributes_by_data(node_type)
                    .into_iter()
                    .map(|a| format!("a:{}", a.to_lowercase())),
            );
        }
    }
    tokens
}

/// A bound `popover` is no prop of the static tree, where the node's implied
/// position is therefore written as any box's: `css` with it as a popover's
/// (exact-web `as_popover_position`). `positioned`: its author wrote one.
pub(super) fn popover_position(
    plan: &Plan,
    node: &exact_plan::NodesRow,
    positioned: bool,
    css: &mut String,
) {
    let binds = node.bindings.iter().map(|b| plan.binding(b)).any(|b| {
        b.kind == BindingKind::Prop
            && b.id == PropId::Popover as u16
            && literal(plan, plan.code(b.expr)).is_none()
    });
    if binds && !positioned {
        *css = exact_web::host::template::as_popover_position(css);
    }
}
