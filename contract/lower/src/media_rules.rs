//! Width media rules (`@media`, LLP 1048.003 D3, reopened 2026-11-30, expo/exact#2256):
//! extract `@media <query> <prop>` rows from an element's attributes, validate that they
//! target literal CSS style properties without colliding with computed base bindings on the
//! same property, and lower them into `Plan.media` in source cascade order.

use crate::tags::{self, AttrTarget};
use crate::{err, FontUse, LowerError, Lowerer, Scope};
use contract_syntax::media::{media_attr, media_of, WidthQuery};
use contract_syntax::{Attr, Expr, Span};
use exact_kernel::StyleId;
use exact_motion::animation::LONGHANDS;
use exact_plan::{BindingKind, BindingsRow};
use std::collections::BTreeSet;

pub(crate) type LoweredMediaRule = (u8, f64, f64, Vec<BindingsRow>);

pub(crate) const CLASS_VALUE_DETAIL: &str = " differs across the arms of a conditional `class=`. \
    Differing rows become computed values, which are inline styles on the web and take precedence \
    over `@media` (LLP 1048.003 D3). Use a plain `class=Name` to keep the media rule, or move the \
    breakpoint into the class condition, as in `class=(cond and vp.width >= 900 ? A : B)`. \
    In an app component, declare `resource vp = exactViewport() as shape V`. In a snapshot, \
    write `inject` with `snapshot_viewport: V` and use `snapshot_viewport.width` in the condition.";
pub(crate) const AUTHORED_VALUE_DETAIL: &str = " must be a literal constant so static pages \
    (`render=build`) can emit CSS `@media` rules without JavaScript";

/// One `@media` block's normalized width query and its unwrapped style attributes.
pub(crate) struct MediaBlock {
    pub query: WidthQuery,
    pub canonical: String,
    pub attrs: Vec<Attr>,
}

/// Refusal when `prop` with `value` is not admitted inside `@media {query}`.
/// `style` names the enclosing `style` declaration when checked there.
pub(crate) fn refuse_attr(
    prop: &str,
    query: &str,
    value: &Expr,
    span: Span,
    style: Option<&str>,
) -> Option<LowerError> {
    let in_style = style.map_or(String::new(), |s| format!(" in `style {s}`"));
    if exact_kernel::style::safe_area_properties::is_author_name(prop) {
        return Some(LowerError {
            id: "lower-media-attr",
            message: format!(
                "`{prop}` cannot be declared inside `@media {query}`{in_style}: a node's custom property declarations are lowered as one row, which a `@media` block would replace; write the varying length in the reader's own `@media` row"
            ),
            span,
        });
    }
    if matches!(
        tags::attr_valued(prop, value),
        Some(AttrTarget::Styles(_) | AttrTarget::Flex | AttrTarget::Shorthand)
    ) {
        return None;
    }
    Some(LowerError {
        id: "lower-media-attr",
        message: format!(
            "`{prop}` cannot be used inside `@media {query}`{in_style}: `@media` sets CSS style properties only{}",
            crate::lint::css_hint(prop).unwrap_or_default()
        ),
        span,
    })
}

fn is_media_literal(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Number(..) | Expr::Str(..) | Expr::Bool(..) | Expr::None(_)
    )
}

/// Conditional `class=` ternary whose leaves are all `@media` literals or `none`.
fn is_literal_class_choice(e: &Expr, depth: usize) -> bool {
    let ok = |arm| is_media_literal(arm) || is_literal_class_choice(arm, depth - 1);
    matches!(e, Expr::Ternary(_, y, n, _) if depth > 0 && ok(y) && ok(n))
}

pub(crate) type ExtractedMedia<'a> = (std::borrow::Cow<'a, [Attr]>, Vec<MediaBlock>, usize);

/// Separate `@media` attributes from base/`:state`/`::part` attributes, grouping contiguous
/// runs of the same canonical query so `class=`'s media blocks precede the element's own
/// in CSS cascade order. Returns `(non_media, blocks, updated_class_len)`.
pub(crate) fn extract<'a>(
    attrs: &'a [Attr],
    class_len: usize,
    class_spans: &BTreeSet<Span>,
) -> Result<ExtractedMedia<'a>, LowerError> {
    if !attrs.iter().any(|a| media_of(&a.name).is_some()) {
        return Ok((std::borrow::Cow::Borrowed(attrs), Vec::new(), class_len));
    }
    let mut base = Vec::with_capacity(attrs.len());
    let mut blocks: Vec<MediaBlock> = Vec::new();
    let mut class_media = 0usize;
    for (idx, a) in attrs.iter().enumerate() {
        let Some((query_str, prop)) = media_of(&a.name) else {
            base.push(a.clone());
            continue;
        };
        if idx < class_len {
            class_media += 1;
        }
        let Some(query) = WidthQuery::parse_canonical(query_str) else {
            return err(
                "lower-media-query",
                format!("invalid `@media` query `{query_str}`"),
                a.span,
            );
        };
        if !is_media_literal(&a.value) {
            let (id, detail) = if a.written
                && class_spans.contains(&a.span)
                && is_literal_class_choice(&a.value, contract_syntax::class::MAX_CLASS_LEAVES)
            {
                ("lower-media-class", CLASS_VALUE_DETAIL)
            } else {
                ("lower-media-value", AUTHORED_VALUE_DETAIL)
            };
            return err(
                id,
                format!("`{prop}` inside `@media {query_str}`{detail}"),
                a.span,
            );
        }
        if let Some(e) = refuse_attr(prop, query_str, &a.value, a.span, None) {
            return Err(e);
        }
        let unwrapped = Attr {
            name: prop.to_string(),
            ..a.clone()
        };
        if let Some(last) = blocks.last_mut().filter(|b| b.canonical == query_str) {
            last.attrs.push(unwrapped);
        } else {
            blocks.push(MediaBlock {
                query,
                canonical: query_str.to_string(),
                attrs: vec![unwrapped],
            });
        }
    }
    Ok((
        std::borrow::Cow::Owned(base),
        blocks,
        class_len.saturating_sub(class_media),
    ))
}

/// Representative viewport widths covering every equivalence class of
/// non-negative widths induced by `queries`.
pub(crate) fn media_widths(queries: impl IntoIterator<Item = WidthQuery>) -> Vec<f64> {
    let mut bounds: Vec<f64> = queries
        .into_iter()
        .flat_map(|q| [q.min, q.max])
        .flatten()
        .map(|b| b.px)
        .collect();
    bounds.sort_by(f64::total_cmp);
    bounds.dedup();
    let mut widths = Vec::with_capacity(bounds.len() * 2 + 2);
    if bounds.first().is_none_or(|&first| first > 0.0) {
        widths.push(0.0);
    }
    for (i, &px) in bounds.iter().enumerate() {
        widths.push(px);
        if let Some(&next) = bounds.get(i + 1) {
            let mid = px + (next - px) * 0.5;
            if mid > px && mid < next {
                widths.push(mid);
            }
        }
    }
    if let Some(&last) = bounds.last() {
        let above = if last + 1.0 > last {
            last + 1.0
        } else {
            last.next_up()
        };
        if above.is_finite() {
            widths.push(above);
        }
    }
    widths
}

/// Check effective `appearance` and `-exact-control-size` / `-exact-corner-style`
/// across every viewport-width region induced by `blocks` and every reachable
/// conditional-class branch.
pub(crate) fn check(
    tag: &str,
    base: &[Attr],
    blocks: &[MediaBlock],
    native_button: bool,
    branches: &crate::controls::ClassBranches<'_>,
) -> Result<(), LowerError> {
    let is_control_row = |a: &Attr| {
        a.written
            && matches!(
                a.name.as_str(),
                "-exact-control-size" | "-exact-corner-style"
            )
    };
    if blocks.is_empty()
        || (!base.iter().any(is_control_row)
            && !blocks.iter().any(|b| b.attrs.iter().any(is_control_row)))
    {
        return Ok(());
    }
    let text_field = tag == "textarea" || (tag == "input" && crate::fields::is_text_input(base));
    if tag != "button" {
        crate::controls::validate_appearance_attrs(
            blocks.iter().flat_map(|b| &b.attrs),
            text_field,
        )?;
    }
    let widths = media_widths(blocks.iter().map(|b| b.query));
    let blocks_have_control = blocks.iter().any(|b| b.attrs.iter().any(is_control_row));
    crate::controls::each_branch(base, branches, |branch_base| {
        if !blocks_have_control && !branch_base.iter().any(|a| is_control_row(a)) {
            return Ok(());
        }
        // Hosts decide native control chrome from the base appearance, so a base
        // `appearance="none"` control cannot become native in a `@media` block.
        let base_bare =
            crate::controls::appearance_may_be_none_in(branch_base.iter().copied(), text_field);
        for &w in &widths {
            let matching: Vec<&Attr> = blocks
                .iter()
                .filter(|b| b.query.matches(w))
                .flat_map(|b| &b.attrs)
                .collect();
            let active = branch_base.iter().copied().chain(matching.iter().copied());
            if let Some(corner) = matching
                .iter()
                .copied()
                .chain(branch_base.iter().copied())
                .find(|a| a.written && a.name == "-exact-corner-style")
            {
                let effective =
                    crate::controls::effective_control_row(active.clone(), "-exact-corner-style");
                if !native_button
                    || base_bare
                    || (effective.is_some()
                        && crate::controls::appearance_may_be_none_in(active.clone(), text_field))
                {
                    let span = matching
                        .iter()
                        .find(|a| a.name == "-exact-corner-style" || a.name == "appearance")
                        .map_or(corner.span, |a| a.span);
                    return Err(crate::controls::button_style_attr_error(
                        "-exact-corner-style",
                        span,
                    ));
                }
            }
            if let Some(sized) = matching
                .iter()
                .copied()
                .chain(branch_base.iter().copied())
                .find(|a| a.written && a.name == "-exact-control-size")
            {
                let effective =
                    crate::controls::effective_control_row(active.clone(), "-exact-control-size");
                let media_devolves = effective.is_some()
                    && tag == "input"
                    && crate::fields::is_text_input(branch_base.iter().copied())
                    && matching
                        .iter()
                        .copied()
                        .filter(|a| !matches!(a.value, Expr::None(_)))
                        .flat_map(crate::tags::rows)
                        .any(crate::fields::disables);
                let invalid = base_bare
                    || if effective.is_some() {
                        media_devolves
                            || !crate::controls::admits_control_size(tag, active, native_button)
                    } else {
                        !crate::controls::tag_admits_control_size(tag, active, native_button)
                    };
                if invalid {
                    let span = matching
                        .iter()
                        .find(|a| {
                            a.name == "-exact-control-size"
                                || a.name == "appearance"
                                || (media_devolves
                                    && !matches!(a.value, Expr::None(_))
                                    && crate::tags::rows(a)
                                        .into_iter()
                                        .any(crate::fields::disables))
                        })
                        .map_or(sized.span, |a| a.span);
                    return Err(crate::controls::button_style_attr_error(
                        "-exact-control-size",
                        span,
                    ));
                }
            }
        }
        Ok(())
    })
}

impl Lowerer<'_> {
    /// Validate and compose `animation` and `animation-*` longhands within each
    /// contiguous `@media` block (matching [`extract`]'s grouping) before
    /// animation target checks and media lowering, so both read the exact same
    /// composed `animation` row.
    pub(crate) fn compose_media_animations(
        &self,
        attrs: &[Attr],
        class_len: usize,
        class_spans: &BTreeSet<Span>,
    ) -> Result<(Option<Vec<Attr>>, usize), LowerError> {
        let is_longhand = |name: &str| LONGHANDS.contains(&name);
        let is_anim = |name: &str| name == "animation" || is_longhand(name);
        let has_media_longhand = attrs
            .iter()
            .any(|a| media_of(&a.name).is_some_and(|(_, prop)| is_longhand(prop)));
        if !has_media_longhand {
            return Ok((None, class_len));
        }
        // Group `@media` attrs by contiguous same canonical query (ignoring
        // intervening non-media attrs), mirroring `extract`.
        let mut groups: Vec<(&str, Vec<(usize, Attr)>)> = Vec::new();
        for (idx, a) in attrs.iter().enumerate() {
            let Some((query_str, prop)) = media_of(&a.name) else {
                continue;
            };
            let entry = is_anim(prop).then(|| {
                (
                    idx,
                    Attr {
                        name: prop.to_string(),
                        ..a.clone()
                    },
                )
            });
            if let Some(last) = groups.last_mut().filter(|(q, _)| *q == query_str) {
                if let Some(e) = entry {
                    last.1.push(e);
                }
            } else {
                groups.push((query_str, entry.into_iter().collect()));
            }
        }
        let base_has_anim = attrs
            .iter()
            .any(|a| a.name == "animation" || a.name == "animation-name");
        let mut replace: Vec<Option<Option<Attr>>> = vec![None; attrs.len()];
        for (g_idx, (query_str, anim_attrs)) in groups.iter().enumerate() {
            let Some((_, first_long)) = anim_attrs.iter().find(|(_, a)| is_longhand(&a.name))
            else {
                continue;
            };
            for (_, a) in anim_attrs {
                if !is_media_literal(&a.value) {
                    let (id, detail) = if a.written
                        && class_spans.contains(&a.span)
                        && is_literal_class_choice(
                            &a.value,
                            contract_syntax::class::MAX_CLASS_LEAVES,
                        ) {
                        ("lower-media-class", CLASS_VALUE_DETAIL)
                    } else {
                        ("lower-media-value", AUTHORED_VALUE_DETAIL)
                    };
                    return err(
                        id,
                        format!("`{}` inside `@media {query_str}`{detail}", a.name),
                        a.span,
                    );
                }
                if !matches!(a.value, Expr::Str(..) | Expr::Number(..)) {
                    return err(
                        "lower-animation-longhand",
                        format!(
                            "`{}` inside `@media {query_str}`: expected a literal CSS value",
                            a.name
                        ),
                        a.span,
                    );
                }
            }
            let unwrapped: Vec<Attr> = anim_attrs.iter().map(|(_, a)| a.clone()).collect();
            let composed = crate::svg::compose_animation(&unwrapped)?
                .expect("group has at least one animation longhand");
            let composed_attr = composed
                .into_iter()
                .find(|a| a.name == "animation")
                .expect("compose_animation emits an animation attr");
            let has_name_here = anim_attrs
                .iter()
                .any(|(_, a)| a.name == "animation" || a.name == "animation-name");
            if !has_name_here {
                let other_has_anim = base_has_anim
                    || groups
                        .iter()
                        .enumerate()
                        .any(|(other_i, (_, other_attrs))| {
                            other_i != g_idx
                                && other_attrs.iter().any(|(_, a)| {
                                    a.name == "animation" || a.name == "animation-name"
                                })
                        });
                if other_has_anim {
                    return err(
                        "lower-animation-longhand",
                        format!(
                            "`{}` inside `@media {query_str}` replaces the element's whole `animation` row: include `animation-name` or write the `animation` shorthand inside `@media {query_str}`",
                            first_long.name
                        ),
                        first_long.span,
                    );
                }
            }
            let last_idx = anim_attrs.last().expect("non-empty").0;
            for (idx, _) in anim_attrs {
                replace[*idx] = Some(None);
            }
            replace[last_idx] = Some(Some(Attr {
                name: media_attr(query_str, "animation"),
                ..composed_attr
            }));
        }
        let mut out = Vec::with_capacity(attrs.len());
        let mut new_class_len = 0usize;
        for (idx, a) in attrs.iter().enumerate() {
            match replace[idx].take() {
                None => {
                    if idx < class_len {
                        new_class_len += 1;
                    }
                    out.push(a.clone());
                }
                Some(Some(composed)) => {
                    if idx < class_len {
                        new_class_len += 1;
                    }
                    out.push(composed);
                }
                Some(None) => {}
            }
        }
        Ok((Some(out), new_class_len))
    }

    /// Lower an element's extracted `@media` blocks into `Plan.media` tuples, refusing
    /// any style property that is also dynamically computed on the same element's base.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lower_media_blocks<O>(
        &mut self,
        tag: &str,
        in_svg: bool,
        blocks: &[MediaBlock],
        base_bindings: &mut Vec<BindingsRow>,
        base_origins: &mut Option<Vec<O>>,
        base_control_sizes: &[Option<crate::controls::ControlRowBinding>],
        scope: &Scope,
        locals: u16,
        font: &[FontUse],
    ) -> Result<Vec<LoweredMediaRule>, LowerError> {
        if blocks.is_empty() {
            return Ok(Vec::new());
        }
        let computed_base: BTreeSet<u16> = base_bindings
            .iter()
            .filter(|b| b.kind == BindingKind::Style && !self.b.is_literal_code(b.expr))
            .map(|b| b.id)
            .collect();
        let mut lowered = Vec::with_capacity(blocks.len());
        for block in blocks {
            let mut m_bindings = Vec::new();
            let mut cs_states: Vec<Option<crate::controls::ControlRowBinding>> = Vec::new();
            for a in &block.attrs {
                debug_assert!(
                    !LONGHANDS.contains(&a.name.as_str()),
                    "media animation longhands must compose before lowering: {}",
                    a.name
                );
                let normalized;
                let a = if a.name == "transform" && !crate::box_transform::is_svg(tag, in_svg) {
                    if let Some(value) = crate::box_transform::normalize_box(&a.value, a.span)? {
                        normalized = Attr { value, ..a.clone() };
                        &normalized
                    } else {
                        a
                    }
                } else {
                    a
                };
                let before = m_bindings.len();
                let (mut handlers, mut surface) = (Vec::new(), None);
                self.attr(
                    tag,
                    None,
                    a,
                    scope,
                    locals,
                    &mut m_bindings,
                    &mut handlers,
                    &mut surface,
                    font,
                    true,
                )?;
                let cs = (a.name == "-exact-control-size")
                    .then(|| crate::controls::control_row_binding(&a.value, scope));
                cs_states.resize(m_bindings.len(), cs);
                if !handlers.is_empty() || surface.is_some() {
                    return err(
                        "lower-media-attr",
                        format!(
                            "`{}` cannot be used inside `@media {}`: `@media` sets CSS style properties only",
                            a.name, block.canonical
                        ),
                        a.span,
                    );
                }
                for b in &m_bindings[before..] {
                    if b.kind != BindingKind::Style {
                        return err(
                            "lower-media-attr",
                            format!(
                                "`{}` cannot be used inside `@media {}`: `@media` sets CSS style properties only",
                                a.name, block.canonical
                            ),
                            a.span,
                        );
                    }
                    if computed_base.contains(&b.id) {
                        let css_name =
                            StyleId::from_bit(b.id as u32).map_or(a.name.as_str(), |s| s.name());
                        return err(
                            "lower-media-dynamic",
                            format!(
                                "`{css_name}` is both computed on this element and set in `@media {}`: in CSS an inline style beats `@media`, so make the base value static or compute the breakpoint with `exactViewport()`",
                                block.canonical
                            ),
                            a.span,
                        );
                    }
                }
            }
            lowered.push(crate::controls::MediaControlBlock {
                query: block.query,
                bindings: m_bindings,
                states: cs_states,
            });
        }
        crate::controls::prune_media_control_size(
            base_bindings,
            base_origins,
            base_control_sizes,
            &mut lowered,
        );
        let mut out = Vec::with_capacity(lowered.len());
        for block in lowered {
            if !block.bindings.is_empty() {
                let (flags, min_px, max_px) = block.query.to_flags();
                out.push((flags, min_px, max_px, block.bindings));
            }
        }
        Ok(out)
    }
}
