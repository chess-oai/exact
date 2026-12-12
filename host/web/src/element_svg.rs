//! SVG attributes shared by the live host, documents and JS templates.

use super::{dom_id, Resolve};
use exact_kernel::svg::Paint;
use exact_kernel::{Kernel, NodeFacts, NodeRef, NodeType, PropId, SortedMap, StyleId, ViewId};

/// Nested viewports, use instances and paint servers do not consistently
/// read geometry CSS across browsers. Project these rows as SVG attributes
/// (LLP 1055.000 D4, D7).
pub fn attribute_rows(t: NodeType) -> &'static [(exact_kernel::StyleId, &'static str)] {
    use exact_kernel::StyleId::*;
    match t {
        NodeType::SvgViewport
        | NodeType::SvgUse
        | NodeType::SvgMask
        | NodeType::SvgPattern
        | NodeType::SvgForeignObject
        | NodeType::SvgFilter
        | NodeType::SvgFe => &[(X, "x"), (Y, "y"), (Width, "width"), (Height, "height")],
        NodeType::SvgRadialGradient => &[(Cx, "cx"), (Cy, "cy"), (R, "r")],
        _ => &[],
    }
}

/// Preserve the authored `id` of a live SVG element on `data-exact-id` after
/// [`svg_props`] rewrites its DOM `id` for reference isolation (LLP 1055.000 D3),
/// so `focus(id)` and `blur(id)` match the authored name.
pub(crate) fn svg_authored_id(node: &NodeRef<'_>, out: &mut SortedMap<String, String>) {
    if node.node_type.is_svg_element() {
        if let Some(authored) = node.props.str(PropId::Id) {
            out.insert("data-exact-id".into(), authored.into());
        }
    }
}

/// Static SVG reference targets resolved in the template tree: `(row, authored_id, target_view)`,
/// where `row == 0` is SVG `href` and `row == style_id as u16 + 1` is a CSS URL reference row.
pub(crate) fn svg_refs(kernel: &Kernel, node: &NodeRef<'_>) -> Vec<(u16, String, ViewId)> {
    let mut out = Vec::new();
    let mut push = |row: u16, id: &str| {
        if let Some(target) = kernel.resolve_id(node.id, id) {
            if !out.iter().any(|(r, s, _)| *r == row && s == id) {
                out.push((row, id.into(), target));
            }
        }
    };
    if node.node_type.is_svg_element() {
        if let Some(id) = node
            .props
            .str(PropId::Href)
            .and_then(|h| h.strip_prefix('#'))
        {
            push(0, id);
        }
    }
    let style = node.style;
    if let Some(id) = style.rare.clip_path.url() {
        push(StyleId::ClipPath as u16 + 1, id);
    }
    for f in &style.filter.0 {
        if let exact_kernel::svg::filter::FilterFn::Url(id) = f {
            push(StyleId::Filter as u16 + 1, id);
        }
    }
    if let Some(id) = style.rare.svg_mask.url() {
        push(StyleId::SvgMask as u16 + 1, id);
    }
    for (row, marker) in [
        (StyleId::MarkerStart, &style.marker_start),
        (StyleId::MarkerMid, &style.marker_mid),
        (StyleId::MarkerEnd, &style.marker_end),
    ] {
        if let Some(id) = marker.url() {
            push(row as u16 + 1, id);
        }
    }
    for (row, paint) in [
        (StyleId::Fill, &style.fill),
        (StyleId::Stroke, &style.stroke),
    ] {
        if let Paint::Url(id, _) = paint {
            push(row as u16 + 1, id);
        }
    }
    out
}

/// Rewrite SVG `url(#…)` style references to their resolved DOM ids (`x<view>`).
pub(crate) fn rewrite_svg_urls(
    resolve: &dyn Fn(ViewId, StyleId, &str) -> Option<ViewId>,
    node_id: ViewId,
    style: &mut exact_kernel::StyleProps,
) {
    // @ref LLP 1055.000 D10 — a clipPath by the id the page gives it.
    if let Some(target) = style
        .rare
        .clip_path
        .url()
        .and_then(|id| resolve(node_id, StyleId::ClipPath, id))
    {
        if let Some(c) = exact_kernel::clip::ClipPath::parse(&format!("url(#{})", dom_id(target))) {
            style.rare.clip_path = c;
        }
    }
    // @ref LLP 1055.000 D14 — a filter by the id the page gives it.
    for f in style.filter.0.iter_mut() {
        if let exact_kernel::svg::filter::FilterFn::Url(id) = f {
            if let Some(target) = resolve(node_id, StyleId::Filter, id) {
                *id = dom_id(target).into();
            }
        }
    }
    // @ref LLP 1055.000 D10 — a mask by the id the page gives it.
    if let Some(target) = style
        .rare
        .svg_mask
        .url()
        .and_then(|id| resolve(node_id, StyleId::SvgMask, id))
    {
        style.rare.svg_mask = exact_kernel::svg::MarkerRef(Some(dom_id(target).into()));
    }
    // @ref LLP 1055.000 D9 — a marker by the id the page gives it.
    let rows = &mut *style.ordinary;
    for (row, marker) in [
        (StyleId::MarkerStart, &mut rows.marker_start),
        (StyleId::MarkerMid, &mut rows.marker_mid),
        (StyleId::MarkerEnd, &mut rows.marker_end),
    ] {
        if let Some(target) = marker.url().and_then(|id| resolve(node_id, row, id)) {
            *marker = exact_kernel::svg::MarkerRef(Some(dom_id(target).into()));
        }
    }
    // @ref LLP 1055.000 D3 — a paint server by the id the page gives it.
    for (row, paint) in [
        (StyleId::Fill, &mut rows.fill),
        (StyleId::Stroke, &mut rows.stroke),
    ] {
        if let Paint::Url(id, fallback) = paint {
            if let Some(target) = resolve(node_id, row, id) {
                *paint = Paint::Url(dom_id(target).into(), *fallback);
            }
        }
    }
}

/// An SVG element's references and attribute rows as the page takes them:
/// its `id` rewritten to its DOM id, `href` to its target's, and the rows
/// of [`attribute_rows`] as attributes.
pub(crate) fn svg_props(kernel: &Kernel, node: &NodeRef<'_>, out: &mut SortedMap<String, String>) {
    svg_props_of(
        &|from, id| kernel.resolve_id(from, id),
        &node.facts(),
        out,
        Some(node.id),
    )
}

/// [`svg_props`], from a node's facts and its tree's references. `named` is the view the node's DOM id is
/// named for ([`Resolve`]). Without one the `id` stays the one the node holds, as a document for the JavaScript
/// runtime has a bound one (`NodeTables::binds_id`).
pub fn svg_props_of(
    resolve: Resolve<'_>,
    node: &NodeFacts<'_>,
    out: &mut SortedMap<String, String>,
    named: Option<exact_kernel::ViewId>,
) {
    if !node.node_type.is_svg_element() {
        return;
    }
    if let Some(view) = named.filter(|_| node.props.str(PropId::Id).is_some()) {
        out.insert("id".into(), dom_id(view));
    }
    if let Some(target) = node
        .props
        .str(PropId::Href)
        .and_then(|h| h.strip_prefix('#'))
        .and_then(|h| resolve(node.id, h))
    {
        out.insert("href".into(), format!("#{}", dom_id(target)));
    }
    for (row, name) in attribute_rows(node.node_type) {
        if !node.style.mask.has(*row) {
            continue;
        }
        // Templates follow live fonts; use instances resolve these lengths
        // against the instance's inherited font.
        if let Some((unit, n)) = node.style.relative.get(*row) {
            let suffix = match unit {
                exact_kernel::style::relative::Unit::Rem => Some("rem"),
                exact_kernel::style::relative::Unit::Em => Some("em"),
                _ => None,
            };
            if let Some(suffix) = suffix {
                out.insert((*name).into(), format!("{}{suffix}", crate::css::num(n)));
                continue;
            }
        }
        let text = match node.style.get(*row) {
            exact_kernel::RowValue::Dimension(exact_kernel::Dimension::Points(v)) => {
                exact_num::Shortest(v as f64).to_string()
            }
            exact_kernel::RowValue::Dimension(exact_kernel::Dimension::Percent(p)) => {
                format!("{}%", exact_num::Shortest(p as f64))
            }
            exact_kernel::RowValue::Dimension(
                d @ exact_kernel::Dimension::Viewport(
                    exact_kernel::ViewportUnit::Vw
                    | exact_kernel::ViewportUnit::Vh
                    | exact_kernel::ViewportUnit::Vmin
                    | exact_kernel::ViewportUnit::Vmax,
                    _,
                ),
            ) => {
                let mut text = String::new();
                crate::css::dimension(&mut text, d);
                text
            }
            _ => continue,
        };
        out.insert((*name).into(), text);
    }
}
