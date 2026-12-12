//! Per-instance SVG DOM ids under `for` regions (`RegionKind::Each`) on the JS
//! target (LLP 1055.000 D3, expo/exact#3283).
//!
//! A literal SVG `id` outside any `for` has at most one live instance, so the
//! template names it by its plan node (`NodeTables::view`) and bakes literal
//! references into static classes and `href` attributes. A literal SVG `id`
//! under a `for` repeats per row, so each instance mints its own DOM `id`
//! (`tree.js` `Sid`, keeping a served `id` on adoption), the node table marks
//! it `eachId` so the render host names each copy for its kernel `ViewId`, and
//! literal references targeting it resolve per instance (`Sr` / `Hr`) instead
//! of sharing a static class or `href`.

use super::Em;
use crate::style;
use exact_kernel::svg::filter::FilterFn;
use exact_kernel::svg::Paint;
use exact_kernel::{Kernel, NodeType, PropId, StyleId, StyleMask, ViewId};
use exact_plan::{BindingKind, BindingsRow, NodesId, Plan, RegionKind, Value};
use exact_web::host::template::Parts;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;

/// Plan nodes whose literal SVG `id` repeats under a `for`, together with the
/// literal style rows and `href` props that resolve to one of those ids.
#[derive(Default)]
pub(crate) struct RepeatedSvg {
    ids: Vec<bool>,
    style_refs: HashMap<u32, StyleMask>,
    href_refs: BTreeSet<u32>,
}

impl RepeatedSvg {
    /// Detect repeated literal SVG `id`s and literal references resolving to
    /// them in the static `kernel`, stripping the baked template `id`, `href`,
    /// and CSS declarations from `parts` so the runtime resolves them per row.
    /// Plans with no literal SVG `id` under a `for` return immediately without
    /// modifying `parts`.
    pub(crate) fn detect_and_strip(
        plan: &Plan,
        kernel: &Kernel,
        parts: &mut [Option<Parts>],
    ) -> Self {
        let in_each = in_each(plan);
        let mut ids = vec![false; plan.nodes.len()];
        let mut any = false;
        for (i, node) in plan.nodes.iter().enumerate() {
            if !in_each[i] {
                continue;
            }
            if !NodeType::from_wire(node.node_type).is_some_and(|t| t.is_svg_element()) {
                continue;
            }
            let has_literal_id = node.bindings.iter().map(|b| plan.binding(b)).any(|b| {
                b.kind == BindingKind::Prop
                    && b.id == PropId::Id as u16
                    && style::binding_literal(plan, &b)
                        .and_then(|v| v.as_str().map(str::to_string))
                        .is_some_and(|s| !s.is_empty())
            });
            if has_literal_id {
                ids[i] = true;
                any = true;
            }
        }
        if !any {
            return Self::default();
        }
        let mut style_refs = HashMap::new();
        let mut href_refs = BTreeSet::new();
        for (i, node) in plan.nodes.iter().enumerate() {
            let Some(p) = parts[i].as_mut() else {
                continue;
            };
            let view: ViewId = i as u32 + 1;
            let Some(node_ref) = kernel.node(view) else {
                continue;
            };
            let to_repeated = |name: &str| {
                kernel
                    .resolve_id(view, name)
                    .is_some_and(|target| ids.get(target as usize - 1).copied().unwrap_or(false))
            };
            if ids[i] {
                p.props.remove("id");
            }
            if node_ref.node_type.is_svg_element() {
                let literal_href = node.bindings.iter().map(|b| plan.binding(b)).find_map(|b| {
                    (b.kind == BindingKind::Prop && b.id == PropId::Href as u16)
                        .then(|| style::binding_literal(plan, &b))
                        .flatten()
                        .and_then(|v| v.as_str().map(str::to_string))
                });
                if literal_href
                    .as_deref()
                    .and_then(|h| h.trim().strip_prefix('#'))
                    .is_some_and(&to_repeated)
                {
                    p.props.remove("href");
                    p.svg_refs.retain(|(r, _, _)| *r != 0);
                    href_refs.insert(i as u32);
                }
            }
            let has_literal_style = |id: StyleId| {
                node.bindings.iter().map(|b| plan.binding(b)).any(|b| {
                    b.kind == BindingKind::Style
                        && b.id == id as u16
                        && style::binding_literal(plan, &b).is_some()
                })
            };
            let style = node_ref.style;
            let mut mask = StyleMask::EMPTY;
            let checks: [(StyleId, &str, bool); 8] = [
                (
                    StyleId::Fill,
                    "fill",
                    matches!(&style.fill, Paint::Url(id, _) if to_repeated(id)),
                ),
                (
                    StyleId::Stroke,
                    "stroke",
                    matches!(&style.stroke, Paint::Url(id, _) if to_repeated(id)),
                ),
                (
                    StyleId::ClipPath,
                    "clip-path",
                    style.rare.clip_path.url().is_some_and(&to_repeated),
                ),
                (
                    StyleId::SvgMask,
                    "mask",
                    style.rare.svg_mask.url().is_some_and(&to_repeated),
                ),
                (
                    StyleId::Filter,
                    "filter",
                    style
                        .filter
                        .0
                        .iter()
                        .any(|f| matches!(f, FilterFn::Url(id) if to_repeated(id))),
                ),
                (
                    StyleId::MarkerStart,
                    "marker-start",
                    style.marker_start.url().is_some_and(&to_repeated),
                ),
                (
                    StyleId::MarkerMid,
                    "marker-mid",
                    style.marker_mid.url().is_some_and(&to_repeated),
                ),
                (
                    StyleId::MarkerEnd,
                    "marker-end",
                    style.marker_end.url().is_some_and(&to_repeated),
                ),
            ];
            for (row, prop, matched) in checks {
                if matched && has_literal_style(row) {
                    mask.set(row);
                    remove_css_decl(&mut p.css, prop);
                    p.svg_refs.retain(|(r, _, _)| *r != row as u16 + 1);
                }
            }
            if !mask.is_empty() {
                style_refs.insert(i as u32, mask);
            }
        }
        Self {
            ids,
            style_refs,
            href_refs,
        }
    }

    pub(crate) fn has_id(&self, node: u32) -> bool {
        self.ids.get(node as usize).copied().unwrap_or(false)
    }

    pub(crate) fn has_href_ref(&self, node: u32) -> bool {
        self.href_refs.contains(&node)
    }

    pub(crate) fn has_style_ref(&self, node: u32, row_id: u16) -> bool {
        let Some(mask) = self.style_refs.get(&node) else {
            return false;
        };
        StyleId::from_bit(u32::from(row_id)).is_some_and(|id| mask.has(id))
    }
}

/// Whether a literal style text is a bare `url(#…)` with no colour fallback or
/// companion filter function (so it needs no colour map).
pub(crate) fn is_plain_url_ref(text: &str) -> bool {
    let t = text.trim();
    if t.len() < 6
        || !t.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("url("))
        || !t.ends_with(')')
    {
        return false;
    }
    let inner = &t[4..t.len() - 1];
    if inner.contains('(') || inner.contains(')') {
        return false;
    }
    inner
        .trim()
        .trim_matches(['"', '\''])
        .trim()
        .starts_with('#')
}

/// Whether each plan node lies anywhere inside a `for` (`RegionKind::Each`),
/// through nested regions and elements.
fn in_each(plan: &Plan) -> Vec<bool> {
    let mut node_each: Vec<Option<bool>> = vec![None; plan.nodes.len()];
    let mut region_each: Vec<Option<bool>> = vec![None; plan.regions.len()];
    fn region_in_each(
        plan: &Plan,
        r: usize,
        node_each: &mut [Option<bool>],
        region_each: &mut [Option<bool>],
    ) -> bool {
        if let Some(v) = region_each[r] {
            return v;
        }
        let reg = &plan.regions[r];
        let v = if reg.kind == RegionKind::Each {
            true
        } else if let Some(p) = reg.parent {
            node_in_each(plan, p.0 as usize, node_each, region_each)
        } else if let Some(a) = reg.arm {
            let parent_r = plan.arms[a.0 as usize].region.0 as usize;
            region_in_each(plan, parent_r, node_each, region_each)
        } else {
            false
        };
        region_each[r] = Some(v);
        v
    }
    fn node_in_each(
        plan: &Plan,
        i: usize,
        node_each: &mut [Option<bool>],
        region_each: &mut [Option<bool>],
    ) -> bool {
        if let Some(v) = node_each[i] {
            return v;
        }
        let n = plan.node(NodesId(i as u32));
        let v = if let Some(p) = n.parent {
            node_in_each(plan, p.0 as usize, node_each, region_each)
        } else if let Some(a) = n.arm {
            let parent_r = plan.arms[a.0 as usize].region.0 as usize;
            region_in_each(plan, parent_r, node_each, region_each)
        } else {
            false
        };
        node_each[i] = Some(v);
        v
    }
    (0..plan.nodes.len())
        .map(|i| node_in_each(plan, i, &mut node_each, &mut region_each))
        .collect()
}

fn remove_css_decl(css: &mut String, property: &str) {
    let bytes = css.as_bytes();
    let mut kept = String::with_capacity(css.len());
    let (mut start, mut depth, mut quote, mut i) = (0, 0u32, 0u8, 0);
    while i <= bytes.len() {
        if i < bytes.len() {
            let b = bytes[i];
            if quote != 0 {
                if b == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if b == quote {
                    quote = 0;
                }
                i += 1;
                continue;
            }
            match b {
                b'"' | b'\'' => quote = b,
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                b';' if depth == 0 => {
                    let decl = &css[start..i];
                    if !decl.is_empty() && !decl.split_once(':').is_some_and(|(n, _)| n == property)
                    {
                        kept.push_str(decl);
                        kept.push(';');
                    }
                    start = i + 1;
                }
                _ => {}
            }
            i += 1;
        } else {
            let decl = &css[start..];
            if !decl.is_empty() && !decl.split_once(':').is_some_and(|(n, _)| n == property) {
                kept.push_str(decl);
                kept.push(';');
            }
            break;
        }
    }
    *css = kept;
}

impl Em<'_> {
    pub(super) fn emit_repeated_svg_id(&mut self, i: u32, e: &str) {
        if self.repeated_svg.has_id(i) {
            let sid = self.uses.rt("Sid");
            let _ = write!(self.out, "{sid}({e});");
            self.nodes.each_id(i);
        }
    }

    pub(super) fn skip_literal_binding(
        &mut self,
        i: u32,
        b: &BindingsRow,
        v: &Value,
        e: &str,
        markdown: bool,
        defer_src: bool,
    ) -> bool {
        if b.kind == BindingKind::Prop
            && b.id == PropId::Href as u16
            && self.repeated_svg.has_href_ref(i)
        {
            let hr = self.uses.rt("Hr");
            let href = serde_json::to_string(v.as_str().unwrap_or_default()).unwrap();
            let _ = write!(self.out, "{hr}({e},{href});");
            return true;
        }
        if b.kind == BindingKind::Style && self.repeated_svg.has_style_ref(i, b.id) {
            return false;
        }
        let defer_img_src =
            defer_src && b.kind == BindingKind::Prop && b.id == PropId::ImageSource as u16;
        if markdown && b.kind == BindingKind::Prop && b.id == PropId::Text as u16 {
            let source = serde_json::to_string(v.as_str().unwrap_or_default()).unwrap();
            self.markdown(i, e, &format!("()=>{source}"), self.plan.code(b.expr));
        }
        let node_type =
            NodeType::from_wire(self.plan.node(NodesId(i)).node_type).expect("node type");
        // Refused SVG literals still run their binding to journal the refusal.
        let svg_animation = self.needs_svg_animation_guard(node_type, b.kind, b.id);
        let scheme_link_href = b.kind == BindingKind::Prop
            && b.id == PropId::Href as u16
            && v.as_str()
                .is_some_and(exact_web::host::document::scheme_dependent_navigable);
        !defer_img_src
            && !svg_animation
            && !scheme_link_href
            && !(b.kind == BindingKind::Prop
                && b.id == PropId::AccessibilityKeyShortcuts as u16
                && v.as_str().is_some_and(exact_plan::shortcut::portable))
            && (b.kind != BindingKind::Prop
                || !exact_runner::bridge::prop_value(node_type, b.id, v)
                    .is_err_and(|err| super::said::deferred_prop_refusal(&err)))
    }
}
