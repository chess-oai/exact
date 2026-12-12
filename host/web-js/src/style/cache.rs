//! Intra-compile deduplication for static `StyleProps` / looks construction and
//! `template::parts_with` projection across repeated component instances.

use exact_kernel::svg::Paint;
use exact_kernel::{
    Kernel, NodeType, Op, PropId, PropValue, StyleId, StyleMask, StyleProps, ViewId,
};
use exact_plan::{BindingKind, Code, Plan};
use exact_runner::bridge;
use exact_web::host::template::{self, Parts};
use std::collections::HashMap;

pub(super) struct StaticTree {
    pub(super) kernel: Kernel,
    pub(super) tree: Vec<Vec<u32>>,
    pub(super) style_ids: Vec<u32>,
    pub(super) looks_ids: Vec<u32>,
    pub(super) dyn_style: Vec<bool>,
    pub(super) dyn_non_text: Vec<bool>,
    pub(super) bound_press: Vec<StyleMask>,
}

pub(super) fn style_binding_error(node: usize, err: bridge::BridgeError) -> String {
    match err {
        bridge::BridgeError::StyleKind {
            style: StyleId::FontFamily,
            value,
        } => format!(
            "node {node}: computed `font-family` cannot take a CSS family string ({value:?}): declare `style` classes with literal `font-family` stacks (or theme tokens) and switch `class` instead"
        ),
        other => format!("node {node}: {other:?}"),
    }
}

pub(super) fn build_static_tree(
    plan: &Plan,
    sites: &crate::emit::Sites,
) -> Result<StaticTree, String> {
    let mut kernel: Kernel = template::kernel();
    let view = |i: usize| -> ViewId { i as u32 + 1 };
    let n = plan.nodes.len();
    let mut ops = Vec::with_capacity(n * 3 + 1);
    let keyframes = bridge::keyframes(plan);
    let mut style_cache = StyleCache::default();
    let mut style_ids = vec![0u32; n];
    let mut looks_ids = vec![0u32; n];
    let mut dyn_style = vec![false; n];
    let mut dyn_non_text = vec![false; n];
    let mut bound_press = vec![StyleMask::default(); n];
    let mut style_key = Vec::new();
    let has_media = !plan.media.is_empty();
    for (i, node) in plan.nodes.iter().enumerate() {
        let node_type = NodeType::from_wire(node.node_type).ok_or("unknown node type")?;
        ops.push(Op::CreateView {
            id: view(i),
            node_type,
        });
        style_key.clear();
        let mut bound_other = StyleMask::EMPTY;
        if has_media && !plan.media_for(exact_plan::NodesId(i as u32)).is_empty() {
            dyn_style[i] = true;
            dyn_non_text[i] = true;
        }
        for b in node.bindings.iter() {
            let row = plan.binding(b);
            match (row.kind, super::binding_literal(plan, &row)) {
                (BindingKind::Prop, Some(v)) => match bridge::prop_value(node_type, row.id, &v) {
                    Ok((prop, value)) => ops.push(Op::SetProp {
                        id: view(i),
                        prop,
                        value,
                    }),
                    Err(bridge::BridgeError::Unset(_)) => {}
                    Err(e) if crate::emit::said::deferred_prop_refusal(&e) => {}
                    Err(e) => return Err(format!("node {i}: {e:?}")),
                },
                (BindingKind::Prop, None) => {
                    if row.id != PropId::Text as u16 {
                        dyn_non_text[i] = true;
                    }
                    let prop = PropId::from_wire(row.id).ok_or("unknown prop")?;
                    if super::decides_tag(plan, &node, prop) {
                        ops.push(Op::SetProp {
                            id: view(i),
                            prop,
                            value: super::sample(prop.kind()),
                        });
                    }
                }
                (BindingKind::Style, Some(_)) => {
                    style_key.push((row.id, row.expr, row.written));
                }
                (BindingKind::Style, None) => {
                    dyn_style[i] = true;
                    dyn_non_text[i] = true;
                    for (id, _) in exact_web::css::PRESS_ROWS {
                        if id as u16 == row.id {
                            bound_press[i].set(id);
                        }
                    }
                    if row.written {
                        if let Some(other) =
                            StyleId::from_bit(row.id as u32).and_then(super::other_side)
                        {
                            bound_other.set(other);
                        }
                    }
                }
            }
        }
        if !style_key.is_empty() {
            let (sid, patch) = style_cache.resolve_node(
                plan,
                i,
                &style_key,
                bound_other,
                &keyframes,
                style_binding_error,
            )?;
            if sid != 0 {
                style_ids[i] = sid;
                ops.push(Op::SetStyle {
                    id: view(i),
                    patch: Box::new(patch),
                });
            }
        }
        // Its host-known state looks (LLP 1121 D8): literal rows, tokens
        // kept by name, as its own static rows are.
        if !plan.looks.is_empty() {
            let at = plan.looks.partition_point(|l| (l.node.0 as usize) < i);
            let end = at
                + plan.looks[at..]
                    .iter()
                    .take_while(|l| l.node.0 as usize == i)
                    .count();
            if end > at {
                let (lid, looks) = style_cache.resolve_looks(
                    plan,
                    i,
                    &plan.looks[at..end],
                    style_binding_error,
                )?;
                looks_ids[i] = lid;
                ops.push(Op::SetLooks { id: view(i), looks });
            }
        }
    }
    let tree = super::element_children(plan, sites);
    for (i, children) in tree.iter().enumerate() {
        if !children.is_empty() {
            ops.push(Op::SetChildren {
                id: view(i),
                children: children.iter().map(|&c| view(c as usize)).collect(),
            });
        }
    }
    ops.push(Op::AttachRoot {
        id: view(sites.root as usize),
    });
    kernel
        .apply(0, 1, &ops)
        .map_err(|e| format!("kernel refused the static tree: {e:?}"))?;
    Ok(StaticTree {
        kernel,
        tree,
        style_ids,
        looks_ids,
        dyn_style,
        dyn_non_text,
        bound_press,
    })
}

type StyleLookup = (Vec<(u16, Code, bool)>, StyleMask);
type LooksLookup = Vec<(u8, Vec<(u16, Code, bool)>)>;

/// Deduplicated `StyleProps` and `looks` cache for `static_tree`.
#[derive(Default)]
pub(crate) struct StyleCache {
    entries: HashMap<StyleLookup, (u32, StyleProps)>,
    next_id: u32,
    looks_entries: HashMap<LooksLookup, (u32, Vec<(u8, StyleProps)>)>,
    next_looks_id: u32,
}

impl StyleCache {
    /// Build or reuse a node's `StyleProps` from its literal style bindings and
    /// bound-other-side written mask.
    pub(crate) fn resolve_node(
        &mut self,
        plan: &Plan,
        node_index: usize,
        style_key: &[(u16, Code, bool)],
        bound_other: StyleMask,
        keyframes: &exact_runner::bridge::KeyframesTable,
        binding_error: fn(usize, exact_runner::bridge::BridgeError) -> String,
    ) -> Result<(u32, StyleProps), String> {
        let lookup = (style_key.to_vec(), bound_other);
        if let Some((id, props)) = self.entries.get(&lookup) {
            return Ok((*id, props.clone()));
        }
        let mut patch = StyleProps::default();
        let mut styled = false;
        for &(id, expr, written) in style_key {
            let row = exact_plan::BindingsRow {
                kind: exact_plan::BindingKind::Style,
                id,
                expr,
                written,
            };
            let v = super::binding_literal(plan, &row).expect("literal style");
            if exact_runner::bridge::unsets(row.id, &v) {
                if row.written {
                    patch
                        .written
                        .set(StyleId::from_bit(row.id as u32).ok_or("unknown style")?);
                    styled = true;
                }
            } else {
                exact_runner::bridge::set_binding_style(&mut patch, &row, &v, plan)
                    .map_err(|e| binding_error(node_index, e))?;
                styled = true;
            }
        }
        if !bound_other.is_empty() {
            for bit in 0..StyleId::COUNT {
                if let Some(other) = StyleId::from_bit(bit as u32) {
                    if bound_other.has(other) && patch.mask.has(other) {
                        patch.written.set(other);
                    }
                }
            }
        }
        if styled {
            let _ = keyframes.resolve(&mut patch.animation);
            let _ = keyframes.resolve(&mut patch.rare.exit_animation);
            self.next_id += 1;
            let sid = self.next_id;
            self.entries.insert(lookup, (sid, patch.clone()));
            Ok((sid, patch))
        } else {
            Ok((0, patch))
        }
    }

    /// Build or reuse a node's state `looks` vector from its plan look rows.
    pub(crate) fn resolve_looks(
        &mut self,
        plan: &Plan,
        node_index: usize,
        looks_slice: &[exact_plan::LooksRow],
        binding_error: fn(usize, exact_runner::bridge::BridgeError) -> String,
    ) -> Result<(u32, Vec<(u8, StyleProps)>), String> {
        let mut key: LooksLookup = Vec::with_capacity(looks_slice.len());
        for look in looks_slice {
            let mut rows = Vec::with_capacity(look.bindings.len as usize);
            for b in look.bindings.iter() {
                let row = plan.binding(b);
                rows.push((row.id, row.expr, row.written));
            }
            key.push((look.state, rows));
        }
        if let Some((id, cached)) = self.looks_entries.get(&key) {
            return Ok((*id, cached.clone()));
        }
        let mut looks = Vec::with_capacity(looks_slice.len());
        for look in looks_slice {
            let mut patch = StyleProps::default();
            for row in look.bindings.iter().map(|b| plan.binding(b)) {
                let v =
                    super::literal(plan, plan.code(row.expr)).ok_or("a look's row is literal")?;
                if exact_runner::bridge::unsets(row.id, &v) {
                    let style = StyleId::from_bit(row.id as u32).ok_or("unknown style")?;
                    if row.written {
                        patch.written.set(style);
                    }
                    continue;
                }
                exact_runner::bridge::set_look_style(
                    &mut patch,
                    look.state,
                    row.id,
                    row.written,
                    &v,
                    plan,
                )
                .map_err(|e| binding_error(node_index, e))?;
            }
            looks.push((look.state, patch));
        }
        self.next_looks_id += 1;
        let id = self.next_looks_id;
        self.looks_entries.insert(key, (id, looks.clone()));
        Ok((id, looks))
    }
}

#[derive(Hash, PartialEq, Eq)]
enum PropValKey {
    Str(Box<str>),
    Bool(bool),
    Int(i64),
    Float(u64),
}

impl PropValKey {
    fn from_value(v: &PropValue) -> Self {
        match v {
            PropValue::Str(s) => Self::Str(Box::from(s.as_str())),
            PropValue::Bool(b) => Self::Bool(*b),
            PropValue::Int(i) => Self::Int(*i),
            PropValue::Float(f) => Self::Float(f.to_bits()),
        }
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct LocalSig {
    node_type: u8,
    style_id: u32,
    looks_id: u32,
    props_id: u32,
    has_text_prop: bool,
    inline_run: bool,
}

#[derive(Hash, PartialEq, Eq)]
struct PartsKey {
    chain_id: u32,
    parent_one_child: bool,
    only_child_chain: Option<u32>,
    multi_children: bool,
    may_fold: bool,
    child_may_fold: bool,
    bound_press: StyleMask,
}

fn is_non_svg(node_type: NodeType) -> bool {
    node_type != NodeType::Svg && !node_type.is_svg_element()
}

fn is_plain_css_style(style: &StyleProps) -> bool {
    let url = |p: &Paint| matches!(p, Paint::Url(..));
    !url(&style.fill)
        && !url(&style.stroke)
        && style.rare.clip_path.url().is_none()
        && style.rare.svg_mask.url().is_none()
        && style.filter.is_none()
        && style.marker_start.url().is_none()
        && style.marker_mid.url().is_none()
        && style.marker_end.url().is_none()
}

/// Memoizes `template::parts_with` for repeated non-SVG, plain-style static nodes
/// with identical root-to-node ancestor chain signatures and child-folding shape.
///
/// Keying on the full root-to-node `chain_id` guarantees that every ancestor's
/// node type, authored style, looks, and non-text props match, so kernel style
/// inheritance, `in_button`, `touch_scoped`, `parent`, and `grandparent` facts
/// are identical whenever `chain_id` matches.
pub(crate) struct PartsCache {
    chain_ids: Vec<Option<u32>>,
    plain_text: Vec<Option<String>>,
    cache: HashMap<PartsKey, Parts>,
}

impl PartsCache {
    pub(crate) fn new(
        kernel: &Kernel,
        tree: &[Vec<u32>],
        root: u32,
        style_ids: &[u32],
        looks_ids: &[u32],
    ) -> Self {
        let n = tree.len();
        let mut local_sigs: Vec<Option<LocalSig>> = vec![None; n];
        let mut plain_text: Vec<Option<String>> = vec![None; n];
        let mut prop_intern: HashMap<Vec<(PropId, PropValKey)>, u32> = HashMap::new();
        let mut next_prop_id = 0u32;

        for i in 0..n {
            let Some(node) = kernel.node(i as u32 + 1) else {
                continue;
            };
            if !is_non_svg(node.node_type) || !is_plain_css_style(node.style) {
                continue;
            }
            let mut uncacheable = false;
            let mut text_val: Option<&str> = None;
            let mut other_props: Vec<(PropId, PropValKey)> = Vec::new();
            for (prop_id, prop_val) in node.props.iter() {
                if prop_id == PropId::Text {
                    if let PropValue::Str(s) = prop_val {
                        text_val = Some(s.as_ref());
                    } else {
                        uncacheable = true;
                        break;
                    }
                } else if matches!(prop_id, PropId::Markup | PropId::Atoms) {
                    // Markdown / atom rendering derives `markupPieces` from `PropId::Text`.
                    uncacheable = true;
                    break;
                } else {
                    other_props.push((prop_id, PropValKey::from_value(prop_val)));
                }
            }
            if uncacheable {
                continue;
            }
            let props_id = if other_props.is_empty() {
                0
            } else if let Some(&id) = prop_intern.get(&other_props) {
                id
            } else {
                next_prop_id += 1;
                prop_intern.insert(other_props, next_prop_id);
                next_prop_id
            };
            local_sigs[i] = Some(LocalSig {
                node_type: node.node_type as u8,
                style_id: style_ids[i],
                looks_id: looks_ids[i],
                props_id,
                has_text_prop: text_val.is_some(),
                inline_run: node.is_inline_run(),
            });
            if let Some(s) = text_val {
                plain_text[i] = Some(s.to_owned());
            }
        }

        let mut chain_ids: Vec<Option<u32>> = vec![None; n];
        let mut chain_intern: HashMap<(u32, LocalSig), u32> = HashMap::new();
        let mut next_chain_id = 0u32;
        let mut stack: Vec<(usize, Option<u32>)> = Vec::with_capacity(n.min(64));
        if (root as usize) < n {
            stack.push((root as usize, Some(0)));
        }
        while let Some((idx, parent_chain)) = stack.pop() {
            let cid = match (parent_chain, local_sigs[idx]) {
                (Some(parent), Some(local)) => {
                    let id = *chain_intern.entry((parent, local)).or_insert_with(|| {
                        next_chain_id += 1;
                        next_chain_id
                    });
                    chain_ids[idx] = Some(id);
                    Some(id)
                }
                _ => None,
            };
            for &child in &tree[idx] {
                stack.push((child as usize, cid));
            }
        }

        Self {
            chain_ids,
            plain_text,
            cache: HashMap::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn parts_with(
        &mut self,
        kernel: &Kernel,
        plan: &Plan,
        i: usize,
        view: ViewId,
        tree: &[Vec<u32>],
        parents: &[Option<usize>],
        may_fold: bool,
        child_may_fold: bool,
        bound_press: StyleMask,
    ) -> Option<Parts> {
        let key = self.key_for(i, tree, parents, may_fold, child_may_fold, bound_press);
        if let Some(key) = key {
            if let Some(cached) = self.cache.get(&key) {
                let mut parts = cached.clone();
                if let Some(text) = &self.plain_text[i] {
                    parts.props.insert("text".into(), text.clone());
                }
                return Some(parts);
            }
            let parts =
                template::parts_with(kernel, plan, view, may_fold, child_may_fold, bound_press)?;
            let mut template_parts = parts.clone();
            if self.plain_text[i].is_some() {
                template_parts.props.remove("text");
            }
            self.cache.insert(key, template_parts);
            return Some(parts);
        }
        template::parts_with(kernel, plan, view, may_fold, child_may_fold, bound_press)
    }

    fn key_for(
        &self,
        i: usize,
        tree: &[Vec<u32>],
        parents: &[Option<usize>],
        may_fold: bool,
        child_may_fold: bool,
        bound_press: StyleMask,
    ) -> Option<PartsKey> {
        let chain_id = self.chain_ids[i]?;
        let parent_one_child = parents[i].is_some_and(|p| tree[p].len() == 1);
        let (only_child_chain, multi_children) = match tree[i].as_slice() {
            [] => (None, false),
            [c] => (Some(self.chain_ids[*c as usize]?), false),
            _ => (None, true),
        };
        Some(PartsKey {
            chain_id,
            parent_one_child,
            only_child_chain,
            multi_children,
            may_fold,
            child_may_fold,
            bound_press,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_cache_matches_uncached_across_repeated_buttons_looks_and_inherited_ancestors() {
        exact_kernel::style::link_all();
        exact_web::link(exact_web_capabilities::ALL);
        let src = "\
style B
  padding = 8
  background-color = \"#2563eb\"
  color = \"#ffffff\"
  border-radius = 6
  :hover
    opacity = 0.85

component App
  view
    column
      column color=\"#111111\"
        text \"Dark 1\"
        text \"Dark 2\"
      column color=\"#eeeeee\"
        text \"Light 1\"
        text \"Light 2\"
      Button(label=\"One\")
      Button(label=\"Two\")
      Button(label=\"Three\")

component Button
  props
    label: string
  view
    button class=B
      text label
";
        let plan = contract::compile(src).expect("compile");
        let sites = crate::emit::Sites::new(&plan).expect("sites");
        let built = build_static_tree(&plan, &sites).expect("static tree");
        let mut cache = PartsCache::new(
            &built.kernel,
            &built.tree,
            sites.root,
            &built.style_ids,
            &built.looks_ids,
        );
        let mut parents = vec![None; plan.nodes.len()];
        for (i, children) in built.tree.iter().enumerate() {
            for &c in children {
                parents[c as usize] = Some(i);
            }
        }
        for i in 0..plan.nodes.len() {
            let view = i as u32 + 1;
            let cached = cache
                .parts_with(
                    &built.kernel,
                    &plan,
                    i,
                    view,
                    &built.tree,
                    &parents,
                    false,
                    false,
                    built.bound_press[i],
                )
                .expect("cached parts");
            let fresh = template::parts_with(
                &built.kernel,
                &plan,
                view,
                false,
                false,
                built.bound_press[i],
            )
            .expect("fresh parts");
            assert_eq!(cached.tag, fresh.tag, "node {i} tag");
            assert_eq!(cached.props, fresh.props, "node {i} props");
            assert_eq!(cached.css, fresh.css, "node {i} css");
            assert_eq!(cached.looks, fresh.looks, "node {i} looks");
            assert_eq!(cached.skipped, fresh.skipped, "node {i} skipped");
        }
        // Cache must deduplicate repeated buttons/texts while keeping distinct ancestor colors separate.
        assert!(cache.cache.len() < plan.nodes.len());
    }
}
