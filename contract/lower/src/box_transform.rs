//! `transform` on a box (LLP 1055.000 D5). A box takes CSS's 2D function list
//! (`matrix`, `translate`, `translateX/Y`, `scale`, `scaleX/Y`, `rotate`,
//! `skew`, `skewX/Y`, or `none`), at most 32 functions, as a literal or literal
//! choice, composed after `translate`, `rotate` and `scale` (CSS Transforms 2
//! §6.1). While the row rewrite remains, a `transform` alone expressible as
//! `translate`, `rotate` and `scale` in that order still lowers to those rows,
//! byte for byte as before; anything else valid in box CSS grammar (and any
//! valid list beside one of those rows) stays as the `transform` row.

use crate::LowerError;
use contract_syntax::{Attr, Expr, Span, TemplatePart, TypeExpr};
use exact_kernel::style::parse_css_number;
use exact_kernel::svg::transform::strip_unit;
use exact_kernel::{StyleId, StyleValue};
use std::collections::HashMap;
use std::sync::Arc;

const ROWS: [&str; 3] = ["translate", "rotate", "scale"];

/// Whether a box's `transform` stands alone (eligible for the row rewrite) or
/// sits beside `translate`, `rotate` or `scale` (stays on `StyleId::Transform`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoxTransform {
    /// No sibling `translate`, `rotate` or `scale` row is present.
    Alone,
    /// A sibling `translate`, `rotate` or `scale` row keeps `transform` on `StyleId::Transform`.
    Composed,
}

/// The lowered form of a box's `transform` attribute.
pub(crate) enum Lowered {
    Rows(Vec<Attr>),
    List(Option<Expr>),
}

/// Whether `tag` is an SVG element whose `transform` uses SVG's grammar.
pub(crate) fn is_svg(tag: &str, in_svg: bool) -> bool {
    crate::svg::is_element(tag) || tag == "svg" || (tag == "text" && in_svg)
}

/// Names of declared `keyframes` that animate `transform`.
pub(crate) fn keyframe_names_from_map(
    map: &std::collections::BTreeMap<String, exact_motion::Keyframes>,
) -> Vec<&str> {
    map.iter()
        .filter(|(_, f)| f.properties().contains(&exact_motion::Property::Transform))
        .map(|(n, _)| n.as_str())
        .collect()
}

/// Names of scanned `keyframes` that animate `transform`.
pub(crate) fn keyframe_names_from_summaries(
    map: &HashMap<String, crate::keyframes::KeyframeSummary>,
) -> Vec<&str> {
    map.iter()
        .filter(|(_, s)| s.properties.contains(&exact_motion::Property::Transform))
        .map(|(n, _)| n.as_str())
        .collect()
}

/// Names of parsed `keyframes` declarations that write `transform`.
pub(crate) fn keyframe_names_from_decls(decls: &[contract_syntax::KeyframesDecl]) -> Vec<&str> {
    decls
        .iter()
        .filter(|d| {
            d.frames
                .iter()
                .any(|f| f.attrs.iter().any(|a| a.name == "transform"))
        })
        .map(|d| d.name.as_str())
        .collect()
}

fn base_attr_name(name: &str) -> &str {
    let name = contract_syntax::media::base_attr(name);
    contract_syntax::state::state_of(name).map_or(name, |(_, base)| base)
}

fn expr_transitions_transform(e: &Expr) -> bool {
    match e {
        Expr::Str(s, _) => match exact_motion::Transitions::parse(s) {
            Ok(t) => t.0.iter().any(|d| {
                d.property
                    == exact_motion::TransitionProperty::Property(exact_motion::Property::Transform)
            }),
            // Unfolded motion tokens (e.g. `transform duration.fast`): fall back to the first word per item.
            Err(_) => s
                .split(',')
                .any(|item| item.split_ascii_whitespace().next() == Some("transform")),
        },
        Expr::None(_) => false,
        Expr::Ternary(_, a, b, _)
        | Expr::Match {
            some: a, none: b, ..
        } => expr_transitions_transform(a) || expr_transitions_transform(b),
        Expr::Let { body, .. } | Expr::Typed(body, ..) => expr_transitions_transform(body),
        _ => true,
    }
}

fn expr_animates_transform(is_names: bool, e: &Expr, transform_kfs: &[&str]) -> bool {
    match e {
        Expr::Str(s, _) => {
            if is_names {
                s.split(',').any(|n| transform_kfs.contains(&n.trim()))
            } else {
                match exact_motion::Animations::parse(s) {
                    Ok(a) => a.0.iter().any(|e| transform_kfs.contains(&e.name.as_str())),
                    Err(_) => s.split(',').any(|item| {
                        item.split_ascii_whitespace()
                            .any(|w| transform_kfs.contains(&w))
                    }),
                }
            }
        }
        Expr::None(_) => false,
        Expr::Ternary(_, a, b, _)
        | Expr::Match {
            some: a, none: b, ..
        } => {
            expr_animates_transform(is_names, a, transform_kfs)
                || expr_animates_transform(is_names, b, transform_kfs)
        }
        Expr::Let { body, .. } | Expr::Typed(body, ..) => {
            expr_animates_transform(is_names, body, transform_kfs)
        }
        _ => true,
    }
}

/// Whether `attrs` keeps a box's `transform` on `StyleId::Transform` rather
/// than rewriting it to `translate`/`rotate`/`scale` rows.
fn keeps_list<'a>(
    tag: &str,
    attrs: impl Iterator<Item = &'a Attr>,
    transform_kfs: &[&str],
) -> bool {
    attrs.into_iter().any(|a| {
        if crate::native::leftover(tag, a) {
            return false;
        }
        if ROWS.contains(&a.name.as_str()) {
            return true;
        }
        match base_attr_name(&a.name) {
            "transition" => expr_transitions_transform(&a.value),
            "animation" | "animation-name" | "-exact-exit-animation" => {
                !transform_kfs.is_empty()
                    && expr_animates_transform(
                        base_attr_name(&a.name) == "animation-name",
                        &a.value,
                        transform_kfs,
                    )
            }
            _ => false,
        }
    })
}

/// The first box `transform` in `attrs` (the one [`lower`] transforms) and its
/// lowering mode, or `None` on SVG elements or when `attrs` has no box `transform`.
pub(crate) fn find_in<'a>(
    tag: &str,
    in_svg: bool,
    attrs: impl Iterator<Item = &'a Attr> + Clone,
    transform_kfs: &[&str],
) -> Option<(usize, BoxTransform)> {
    if is_svg(tag, in_svg) {
        return None;
    }
    let index = attrs
        .clone()
        .position(|a| a.name == "transform" && !crate::native::leftover(tag, a))?;
    let mode = if keeps_list(tag, attrs, transform_kfs) {
        BoxTransform::Composed
    } else {
        BoxTransform::Alone
    };
    Some((index, mode))
}

/// Canonical span-free key for `value` so identical transforms (including
/// dynamic choices) on different source lines share one bucket in `theme::rows`.
pub(crate) fn attr_key(value: &Expr) -> String {
    let mut out = String::new();
    value_key(value, &mut out);
    out
}

fn type_key(ty: &TypeExpr, out: &mut String) {
    use std::fmt::Write;
    match ty {
        TypeExpr::Enum(cases, _) => {
            let _ = write!(out, "E{}(", cases.len());
            for c in cases {
                let _ = write!(out, "{}:{c},", c.len());
            }
            out.push(')');
        }
        TypeExpr::Named(name, _) => {
            let _ = write!(out, "N{}:{name}", name.len());
        }
        TypeExpr::Option(inner, _) => {
            out.push_str("O(");
            type_key(inner, out);
            out.push(')');
        }
        TypeExpr::List(inner, _) => {
            out.push_str("L(");
            type_key(inner, out);
            out.push(')');
        }
    }
}

/// Append an exhaustive span-free structural key for `value` (no `Debug`
/// formatting of `Expr`, so source `Span`s can never leak into keys).
pub(crate) fn value_key(value: &Expr, out: &mut String) {
    use std::fmt::Write;
    match value {
        Expr::Str(s, _) => {
            let _ = write!(out, "S{}:{s}", s.len());
        }
        Expr::None(_) => out.push('N'),
        Expr::Number(n, _) => {
            let _ = write!(out, "D{:?};", n.to_bits());
        }
        Expr::Bool(b, _) => out.push(if *b { 'T' } else { 'F' }),
        Expr::Ident(s, _) => {
            let _ = write!(out, "I{}:{s}", s.len());
        }
        Expr::Template(parts, _) => {
            let _ = write!(out, "P{}(", parts.len());
            for part in parts {
                match part {
                    TemplatePart::Text(s) => {
                        let _ = write!(out, "t{}:{s},", s.len());
                    }
                    TemplatePart::Expr(e) => {
                        out.push('e');
                        value_key(e, out);
                        out.push(',');
                    }
                }
            }
            out.push(')');
        }
        Expr::List(items, _) => {
            let _ = write!(out, "[{}:", items.len());
            for item in items {
                value_key(item, out);
                out.push(',');
            }
            out.push(']');
        }
        Expr::Some(inner, _) => {
            out.push_str("U(");
            value_key(inner, out);
            out.push(')');
        }
        Expr::Member(obj, field, _) => {
            out.push_str(".(");
            value_key(obj, out);
            let _ = write!(out, ",{}:{field})", field.len());
        }
        Expr::Call(name, args, _) => {
            let _ = write!(out, "C{}:{name}[{}:", name.len(), args.len());
            for arg in args {
                value_key(arg, out);
                out.push(',');
            }
            out.push(']');
        }
        Expr::NamedArg(name, val, _) => {
            let _ = write!(out, "K{}:{name}(", name.len());
            value_key(val, out);
            out.push(')');
        }
        Expr::Unary(op, inner, _) => {
            let _ = write!(out, "u{op:?}(");
            value_key(inner, out);
            out.push(')');
        }
        Expr::Binary(op, lhs, rhs, _) => {
            let _ = write!(out, "b{op:?}(");
            value_key(lhs, out);
            out.push(',');
            value_key(rhs, out);
            out.push(')');
        }
        Expr::Ternary(c, a, b, _) => {
            out.push_str("?(");
            value_key(c, out);
            out.push(',');
            value_key(a, out);
            out.push(',');
            value_key(b, out);
            out.push(')');
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => {
            let _ = write!(out, "M{}:{var}(", var.len());
            value_key(subject, out);
            out.push(',');
            value_key(some, out);
            out.push(',');
            value_key(none, out);
            out.push(')');
        }
        Expr::Arrow { params, body, .. } => {
            let _ = write!(out, "A{}(", params.len());
            for p in params {
                let _ = write!(out, "{}:{p},", p.len());
            }
            value_key(body, out);
            out.push(')');
        }
        Expr::Let {
            name, value, body, ..
        } => {
            let _ = write!(out, "L{}:{name}(", name.len());
            value_key(value, out);
            out.push(',');
            value_key(body, out);
            out.push(')');
        }
        Expr::Typed(inner, ty, _) => {
            out.push_str("Y(");
            type_key(ty, out);
            out.push(',');
            value_key(inner, out);
            out.push(')');
        }
    }
}

/// Persistent interned chain of enclosing box `transform`s. Each depth pushes
/// one link sharing its parent via `Arc` (O(1) push, O(depth) space, O(1) id).
#[derive(Debug, Clone)]
pub struct TransformChain(Arc<TransformLink>);

#[derive(Debug)]
struct TransformLink {
    id: u32,
    elem_id: u32,
    attr: Attr,
    mode: BoxTransform,
    parent: Option<TransformChain>,
}

impl PartialEq for TransformChain {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
            || (self.0.id == other.0.id
                && self.0.elem_id == other.0.elem_id
                && self.0.mode == other.0.mode
                && self.0.attr == other.0.attr
                && self.0.parent == other.0.parent)
    }
}

impl TransformChain {
    /// Construct a single-link chain (used by unit tests).
    pub fn single(attr: Attr, mode: BoxTransform) -> Self {
        Self(Arc::new(TransformLink {
            id: 0,
            elem_id: 0,
            attr,
            mode,
            parent: None,
        }))
    }

    /// Interned chain identity within one scan (0 for uninterned test chains).
    pub(crate) fn id(&self) -> u32 {
        self.0.id
    }

    /// Allocation identity of this chain's head link (for memoization & tests).
    pub fn link_ptr(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }

    /// Number of links in this chain.
    pub fn depth(&self) -> usize {
        let mut n = 0;
        let mut cur = Some(self);
        while let Some(link) = cur {
            n += 1;
            cur = link.0.parent.as_ref();
        }
        n
    }

    /// Parent link, if any.
    pub fn parent(&self) -> Option<&TransformChain> {
        self.0.parent.as_ref()
    }
}

/// Per-scan interner deduplicating semantically identical transform chains.
#[derive(Default)]
pub(crate) struct TransformInterner {
    elems: HashMap<(String, BoxTransform), u32>,
    chains: HashMap<(u32, u32), TransformChain>,
}

impl TransformInterner {
    pub(crate) fn push(
        &mut self,
        parent: Option<&TransformChain>,
        attr: Attr,
        mode: BoxTransform,
    ) -> TransformChain {
        let key = attr_key(&attr.value);
        let next_elem = (self.elems.len() + 1) as u32;
        let elem_id = *self.elems.entry((key, mode)).or_insert(next_elem);
        if let Some(p) = parent.filter(|p| p.0.elem_id == elem_id) {
            return p.clone();
        }
        let parent_id = parent.map_or(0, TransformChain::id);
        if let Some(existing) = self.chains.get(&(parent_id, elem_id)) {
            return existing.clone();
        }
        let id = (self.chains.len() + 1) as u32;
        let chain = TransformChain(Arc::new(TransformLink {
            id,
            elem_id,
            attr,
            mode,
            parent: parent.cloned(),
        }));
        self.chains.insert((parent_id, elem_id), chain.clone());
        chain
    }
}

/// Judge a box `transform` attribute under `mode` with the currently bound
/// theme, checking every emitted row with `values::check_style_value`.
/// On error, the boolean is `true` when `lower_attr` itself rejected the
/// attribute (`nodes.rs`'s pre-row check, preceding every row on the element).
pub(crate) fn judge(
    a: &Attr,
    mode: BoxTransform,
    uses: &[crate::FontUse],
    scope: &contract_types::Scope,
    shapes: &contract_types::Shapes,
    literal_ty: fn(&Expr) -> contract_types::Ty,
) -> Result<bool, (LowerError, bool)> {
    match lower_attr(a, mode).map_err(|e| (e, true))? {
        Lowered::Rows(rows) => {
            for row in &rows {
                let ids = crate::tags::rows(row);
                let ty = literal_ty(&row.value);
                crate::values::check_style_value(row, &ids, &ty, uses, scope, shapes)
                    .map_err(|e| (e, false))?;
            }
        }
        Lowered::List(normalized) => {
            let attr;
            let checked = match normalized {
                Some(value) => {
                    attr = Attr { value, ..a.clone() };
                    &attr
                }
                None => a,
            };
            let ids = crate::tags::rows(checked);
            let ty = literal_ty(&checked.value);
            crate::values::check_style_value(checked, &ids, &ty, uses, scope, shapes)
                .map_err(|e| (e, false))?;
        }
    }
    Ok(true)
}

/// Whether every transform in `chain` lowers and passes style-row validation
/// under the currently bound theme, evaluated iteratively and memoized per
/// link in `cache`.
pub(crate) fn chain_ok(
    chain: &TransformChain,
    scope: &contract_types::Scope,
    shapes: &contract_types::Shapes,
    literal_ty: fn(&Expr) -> contract_types::Ty,
    cache: &mut HashMap<usize, bool>,
) -> bool {
    let mut stack = Vec::new();
    let mut cur = Some(chain);
    let mut ok = true;
    while let Some(node) = cur {
        let ptr = node.link_ptr();
        if let Some(&cached) = cache.get(&ptr) {
            ok = cached;
            break;
        }
        stack.push(node);
        cur = node.0.parent.as_ref();
    }
    for node in stack.into_iter().rev() {
        ok = ok && judge(&node.0.attr, node.0.mode, &[], scope, shapes, literal_ty).is_ok();
        cache.insert(node.link_ptr(), ok);
    }
    ok
}

/// Whether `value` is a literal or literal choice that [`lower_attr`] can read.
pub(crate) fn is_literal(value: &Expr) -> bool {
    match value {
        Expr::Str(..) | Expr::None(_) => true,
        Expr::Ternary(_, a, b, _)
        | Expr::Match {
            some: a, none: b, ..
        } => is_literal(a) && is_literal(b),
        Expr::Let { body, .. } => is_literal(body),
        _ => false,
    }
}

fn trim_css(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_ascii_whitespace())
}

/// Individual rows `transform` rewrites to when alone on a box, or `None` when
/// it stays on the `transform` row.
pub(crate) fn rewrite_rows(
    tag: &str,
    attrs: &[Attr],
    transform: &Attr,
    transform_kfs: &[&str],
) -> Option<Vec<Attr>> {
    if keeps_list(tag, attrs.iter(), transform_kfs) {
        return None;
    }
    rewrite_rows_alone(transform)
}

fn rewrite_rows_alone(transform: &Attr) -> Option<Vec<Attr>> {
    Some(
        ROWS.into_iter()
            .zip(split(&transform.value).ok()?)
            .filter(|(_, value)| !matches!(value, Expr::None(_)))
            .map(|(name, value)| Attr {
                name: name.into(),
                value,
                span: transform.span,
                written: transform.written,
            })
            .collect(),
    )
}

/// Lower one box `transform` attribute under `mode`. Shared by element
/// lowering and the design server's row check so both run under a bound theme.
pub(crate) fn lower_attr(transform: &Attr, mode: BoxTransform) -> Result<Lowered, LowerError> {
    if mode == BoxTransform::Alone {
        if let Some(rows) = rewrite_rows_alone(transform) {
            return Ok(Lowered::Rows(rows));
        }
    }
    Ok(Lowered::List(normalize_box(
        &transform.value,
        transform.span,
    )?))
}

/// Rewrite a box's `transform` using `keyframes`, computing keyframe names only
/// when `attrs` actually writes a `transform` row.
pub(crate) fn lower_with_map(
    keyframes: &std::collections::BTreeMap<String, exact_motion::Keyframes>,
    tag: &str,
    in_svg: bool,
    attrs: &[Attr],
) -> Result<Option<Vec<Attr>>, LowerError> {
    if !attrs.iter().any(|a| base_attr_name(&a.name) == "transform") {
        return Ok(None);
    }
    let transform_kfs = if keyframes.is_empty() {
        Vec::new()
    } else {
        keyframe_names_from_map(keyframes)
    };
    lower(tag, in_svg, attrs, &transform_kfs)
}

/// Rewrite a box's `transform` to individual rows when expressible alone, or
/// validate and normalize it as a box-grammar 2D list on `StyleId::Transform`.
pub(crate) fn lower(
    tag: &str,
    in_svg: bool,
    attrs: &[Attr],
    transform_kfs: &[&str],
) -> Result<Option<Vec<Attr>>, LowerError> {
    let Some((index, mode)) = find_in(tag, in_svg, attrs.iter(), transform_kfs) else {
        return Ok(None);
    };
    match lower_attr(&attrs[index], mode)? {
        Lowered::Rows(rows) => {
            let mut out = attrs.to_vec();
            out.remove(index);
            for row in rows {
                out.insert(index, row);
            }
            Ok(Some(out))
        }
        Lowered::List(value) => Ok(value.map(|value| {
            let mut out = attrs.to_vec();
            out[index].value = value;
            out
        })),
    }
}

fn zip3(
    [a0, a1, a2]: [Expr; 3],
    [b0, b1, b2]: [Expr; 3],
    span: Span,
    f: impl Fn(Box<Expr>, Box<Expr>) -> Expr,
) -> [Expr; 3] {
    [
        choice(a0, b0, span, &f),
        choice(a1, b1, span, &f),
        choice(a2, b2, span, &f),
    ]
}

fn split(value: &Expr) -> Result<[Expr; 3], ()> {
    match value {
        Expr::Str(text, span) => literal(text, *span),
        Expr::None(span) => Ok([Expr::None(*span), Expr::None(*span), Expr::None(*span)]),
        Expr::Ternary(cond, yes, no, span) => Ok(zip3(split(yes)?, split(no)?, *span, |a, b| {
            Expr::Ternary(cond.clone(), a, b, *span)
        })),
        Expr::Match {
            subject,
            var,
            some,
            none,
            span,
        } => Ok(zip3(split(some)?, split(none)?, *span, |some, none| {
            Expr::Match {
                subject: subject.clone(),
                var: var.clone(),
                some,
                none,
                span: *span,
            }
        })),
        Expr::Let {
            name,
            value,
            body,
            span,
        } => Ok(split(body)?.map(|row| match row {
            Expr::None(_) => row,
            body => Expr::Let {
                name: name.clone(),
                value: value.clone(),
                body: Box::new(body),
                span: *span,
            },
        })),
        // A literal given to an inline `enum<…>` prop, which expansion ascribes.
        Expr::Typed(inner, ..) => split(inner),
        _ => Err(()),
    }
}

fn choice(a: Expr, b: Expr, span: Span, build: impl FnOnce(Box<Expr>, Box<Expr>) -> Expr) -> Expr {
    match (&a, &b) {
        (Expr::None(_), Expr::None(_)) => Expr::None(span),
        (Expr::Str(x, _), Expr::Str(y, _)) if x == y => a,
        (Expr::Number(x, _), Expr::Number(y, _)) if x == y => a,
        _ => build(Box::new(a), Box::new(b)),
    }
}

fn literal(text: &str, span: Span) -> Result<[Expr; 3], ()> {
    let mut rows = [Expr::None(span), Expr::None(span), Expr::None(span)];
    let mut rest = text.trim();
    if rest.is_empty() || rest.eq_ignore_ascii_case("none") {
        return Ok(rows);
    }
    let mut last: Option<usize> = None;
    while !rest.is_empty() {
        let open = rest.find('(').ok_or(())?;
        let close = closing(rest, open).ok_or(())?;
        let args: Vec<&str> = arguments_with(&rest[open + 1..close], str::trim)
            .into_iter()
            .filter(|a| !a.is_empty())
            .collect();
        let (index, value) = function(rest[..open].trim(), &args, span)?;
        if last.is_some_and(|l| l >= index) {
            return Err(());
        }
        last = Some(index);
        rows[index] = value;
        rest = rest[close + 1..].trim_start();
    }
    Ok(rows)
}

fn closing(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in text[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 1 => return Some(open + i),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn arguments_with(text: &str, trim: fn(&str) -> &str) -> Vec<&str> {
    let (mut out, mut depth, mut start) = (Vec::new(), 0usize, 0);
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(trim(&text[start..i]));
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(trim(&text[start..]));
    out
}

fn row_accepts(rows: &[StyleId], v: StyleValue<'_>) -> bool {
    let mut probe = exact_kernel::StyleProps::default();
    rows.iter()
        .all(|&row| v.unsets(row) || probe.set_dynamic(row, &v).is_ok())
}

fn function(name: &str, args: &[&str], span: Span) -> Result<(usize, Expr), ()> {
    const TX: &[StyleId] = &[
        StyleId::Translate,
        StyleId::TranslatePercent,
        StyleId::TranslateZ,
    ];
    const ROT: &[StyleId] = &[StyleId::Rotate, StyleId::RotateAxis];
    let tx = |s: &str| {
        let v = s
            .strip_suffix('%')
            .and_then(|p| p.parse().ok())
            .map_or_else(|| StyleValue::Text(s.into()), StyleValue::Percent);
        row_accepts(TX, v)
    };
    let factor = |a: &str| -> Result<f64, ()> {
        let (n, k) = a.strip_suffix('%').map_or((a, 1.0), |n| (n, 0.01));
        exact_num::parse_f64(n)
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| n * k)
            .ok_or(())
    };
    Ok(match (name.to_ascii_lowercase().as_str(), args) {
        ("translate" | "translatex", [x]) if tx(x) => (0, Expr::Str((*x).into(), span)),
        ("translate", [x, y]) if tx(&format!("{x} {y}")) => {
            (0, Expr::Str(format!("{x} {y}"), span))
        }
        ("translatey", [y]) if tx(&format!("0 {y}")) => (0, Expr::Str(format!("0 {y}"), span)),
        ("rotate" | "rotatez", [a]) if row_accepts(ROT, StyleValue::Text((*a).into())) => {
            (1, Expr::Str((*a).into(), span))
        }
        ("scale", [n]) => (2, Expr::Number(factor(n)?, span)),
        ("scale", [x, y]) => (2, Expr::Str(format!("{} {}", factor(x)?, factor(y)?), span)),
        ("scalex", [x]) => (2, Expr::Str(format!("{} 1", factor(x)?), span)),
        ("scaley", [y]) => (2, Expr::Str(format!("1 {}", factor(y)?), span)),
        _ => return Err(()),
    })
}

/// Validate a box's `transform` expression against CSS's 2D box grammar
/// (LLP 1055.000 D5), normalizing absolute lengths, non-`deg` angles,
/// percentage scale factors, and `none`.
pub(crate) fn normalize_box(value: &Expr, span: Span) -> Result<Option<Expr>, LowerError> {
    let mut out = value.clone();
    normalize_expr(&mut out)
        .map(|changed| changed.then_some(out))
        .map_err(|clause| LowerError {
            id: "lower-attr-tag",
            message: format!("{}; here {clause}", crate::vocab::BOX_TRANSFORM_REFUSAL),
            span,
        })
}

fn normalize_expr(value: &mut Expr) -> Result<bool, String> {
    match value {
        Expr::Str(text, _) => Ok(validate_literal(text)?.is_some_and(|n| {
            *text = n;
            true
        })),
        Expr::None(_) => Ok(false),
        Expr::Ternary(_, a, b, _) | Expr::Match { some: a, none: b, .. } => {
            Ok(normalize_expr(a)? | normalize_expr(b)?)
        }
        Expr::Let { body, .. } | Expr::Typed(body, _, _) => normalize_expr(body),
        _ => Err("the value is a bound string the compiler cannot read; write a literal `transform` or bind `translate`, `rotate` or `scale` instead".into()),
    }
}

pub(crate) fn validate_literal(text: &str) -> Result<Option<String>, String> {
    let t = trim_css(text);
    if t.eq_ignore_ascii_case("none") {
        return Ok((text != "none").then(|| "none".into()));
    }
    if t.is_empty() {
        return Err(
            "an empty string is not a CSS `transform`; write `none` or a 2D transform function"
                .into(),
        );
    }
    let (mut rest, mut parts, mut changed) = (t, Vec::new(), false);
    while !rest.is_empty() {
        if rest.starts_with(',') {
            return Err("a comma separates functions (SVG's grammar); in CSS separate transform functions with spaces".into());
        }
        let open = rest
            .find('(')
            .ok_or_else(|| format!("`{rest}` is not a transform function"))?;
        let name = &rest[..open];
        if name.ends_with(|c: char| c.is_ascii_whitespace()) {
            let trimmed = trim_css(name);
            return Err(format!("`{trimmed} (…)` has whitespace before `(`; in CSS write `{trimmed}(…)` with no space"));
        }
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(format!("`{name}(…)` is not a transform function"));
        }
        let close =
            closing(rest, open).ok_or_else(|| format!("`{name}(` has no closing parenthesis"))?;
        if parts.len() >= exact_kernel::svg::TransformList::MAX {
            return Err(format!("the list has more than {} transform functions; fold static steps into fewer functions or a `matrix(…)`", exact_kernel::svg::TransformList::MAX));
        }
        let norm = validate_function(name, &rest[open + 1..close])?;
        changed |= norm.is_some();
        parts.push(norm.unwrap_or_else(|| rest[..=close].to_string()));
        rest = rest[close + 1..].trim_start_matches(|c: char| c.is_ascii_whitespace());
    }
    let normalized = changed.then(|| parts.join(" "));
    let parsed = exact_kernel::svg::TransformList::parse(normalized.as_deref().unwrap_or(t))
        .ok_or_else(|| format!("`{t}` is not a valid 2D CSS transform list"))?;
    parsed
        .is_finite()
        .then_some(normalized)
        .ok_or_else(|| "the list's composed matrix is not finite".into())
}

const ANGLES: &[(&str, f64)] = &[
    ("deg", 1.0),
    ("grad", 0.9),
    ("rad", 180.0 / std::f64::consts::PI),
    ("turn", 360.0),
];

fn validate_function(name: &str, inner: &str) -> Result<Option<String>, String> {
    let lower = name.to_ascii_lowercase();
    let d3 = |h| Err(format!("`{name}(…)` is a 3D function; {h}"));
    let (min, max, kind, tag) = match lower.as_str() {
        "perspective" => return d3("use the `perspective` row on the parent box (LLP 1077 D8)"),
        "translatez" | "translate3d" => {
            return d3("use the `translate` row for a z offset (LLP 1077 D8)")
        }
        "rotatex" | "rotatey" | "rotate3d" => {
            return d3(
                "use the `rotate` row with an axis such as `rotate=\"45deg x\"` (LLP 1077 D8)",
            )
        }
        "rotatez" => return d3("write 2D `rotate(…)` or the `rotate` row"),
        "scalez" | "scale3d" | "matrix3d" => {
            return d3("a box's `transform` is 2D (LLP 1055.000 D5, LLP 1077 D8)")
        }
        "matrix" => (6, 6, "number", 0u8),
        "translate" | "translatex" | "translatey" => {
            (1, 1 + usize::from(lower == "translate"), "length", 2)
        }
        "scale" | "scalex" | "scaley" => (
            1,
            1 + usize::from(lower == "scale"),
            "number or percentage",
            1,
        ),
        "skew" | "skewx" | "skewy" | "rotate" => (1, 1 + usize::from(lower == "skew"), "angle", 3),
        _ => return Err(format!("`{name}(…)` is not a 2D CSS transform function")),
    };
    let args = arguments_with(inner, trim_css);
    if lower == "rotate"
        && (args.len() == 3 || (args.len() == 1 && args[0].split_ascii_whitespace().count() == 3))
    {
        return Err("three-argument `rotate(a cx cy)` is SVG's grammar; on a box write `rotate(a)` and set `transform-origin`".into());
    }
    if args.iter().any(|a| a.is_empty()) {
        return Err(format!("`{name}({inner})` has an empty argument"));
    }
    if args
        .iter()
        .any(|a| !a.contains('(') && a.contains(|c: char| c.is_ascii_whitespace()))
    {
        return Err(format!("`{name}({inner})` separates arguments with spaces (SVG's grammar); on a box separate CSS arguments with commas"));
    }
    if !(min..=max).contains(&args.len()) {
        let n = match (min, max) {
            (6, 6) => "six",
            (1, 2) => "one or two",
            _ => "one",
        };
        return Err(format!(
            "`{name}(…)` takes {n} {kind}{}",
            if max > 1 { "s" } else { "" }
        ));
    }
    let (mut out, mut changed) = (Vec::with_capacity(args.len()), false);
    for &a in &args {
        let norm = box_arg(tag, name, a)?;
        changed |= norm.is_some();
        out.push(norm.unwrap_or_else(|| a.to_string()));
    }
    Ok(changed.then(|| format!("{name}({})", out.join(", "))))
}

fn box_arg(tag: u8, name: &str, arg: &str) -> Result<Option<String>, String> {
    let f32_num = |s: &str| parse_css_number(s).filter(|v| (*v as f32).is_finite());
    match tag {
        0 => f32_num(arg)
            .map(|_| None)
            .ok_or_else(|| format!("`matrix(…)` argument `{arg}` is not a finite number")),
        1 => {
            let (n, pct) = arg.strip_suffix('%').map_or((arg, false), |n| (n, true));
            let r = f32_num(n)
                .map(|v| if pct { v / 100.0 } else { v })
                .filter(|v| (*v as f32).is_finite())
                .ok_or_else(|| format!("`{name}({arg})` is not a finite number or percentage"))?;
            Ok(pct.then(|| exact_num::Shortest(r).to_string()))
        }
        _ => {
            let is_len = tag == 2;
            if is_len && arg.contains('%') {
                return Err(format!("`{name}({arg})` uses a percentage; a box's `transform` takes absolute lengths only, so use the `translate` row instead"));
            }
            if is_len && arg.contains('(') {
                return Err(format!("`{name}({arg})` uses a CSS function; a box's `transform` takes absolute lengths only, so write a length or use the `translate` row"));
            }
            let canon = if is_len { "px" } else { "deg" };
            let matched = if is_len {
                exact_kernel::svg::Length::ABSOLUTE_UNITS
                    .iter()
                    .chain(&[("q", 96.0 / 101.6)])
                    .filter(|(u, _)| !u.is_empty())
                    .find_map(|&(u, s)| strip_unit(arg, u).map(|n| (u, n, f64::from(s))))
            } else {
                ANGLES
                    .iter()
                    .find_map(|&(u, s)| strip_unit(arg, u).map(|n| (u, n, s)))
            };
            if let Some((u, n, s)) = matched {
                let v = f32_num(n)
                    .map(|v| v * s)
                    .filter(|v| (*v as f32).is_finite())
                    .ok_or_else(|| format!("`{name}({arg})` is not a valid `{u}` value"))?;
                let fmt = if is_len { f64::from(v as f32) } else { v };
                return Ok((u != canon).then(|| format!("{}{canon}", exact_num::Shortest(fmt))));
            }
            if parse_css_number(arg).is_some() {
                let zero = arg
                    .split(['e', 'E'])
                    .next()
                    .is_some_and(|m| !m.bytes().any(|b| b.is_ascii_digit() && b != b'0'));
                return zero.then_some(None).ok_or_else(|| match is_len {
                    true => format!("`{name}({arg})` has a unitless non-zero length (SVG's grammar); on a box write `{arg}px`"),
                    false => format!("`{name}({arg})` has a unitless non-zero angle (SVG's grammar); on a box write a unit such as `{arg}deg`"),
                });
            }
            Err(match is_len {
                true => format!("`{name}({arg})` is not a CSS absolute length (or `0`); write pixels such as `10px`"),
                false => format!("`{name}({arg})` is not a CSS angle; write an angle in `deg`, `rad`, `grad` or `turn` (or `0`)"),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::rows::{check, Place, Row};
    use exact_forma as forma;

    fn attr(name: &str, value: &str) -> Attr {
        Attr {
            name: name.into(),
            value: Expr::Str(value.into(), Span::default()),
            span: Span::default(),
            written: true,
        }
    }

    fn transform_row(value: &str, mode: BoxTransform) -> Row {
        Row {
            attr: attr("transform", value),
            places: vec![Place::plain(Span::default())],
            fonts: None,
            computed: None,
            within: None,
            box_transform: Some(mode),
            within_transforms: None,
            within_icons: None,
            whole: true,
        }
    }

    fn sibling_padding(transform: &str, mode: BoxTransform) -> Row {
        Row {
            attr: attr("padding", "gap"),
            places: vec![Place::plain(Span::default())],
            fonts: None,
            computed: None,
            within: None,
            box_transform: None,
            within_transforms: Some(TransformChain::single(attr("transform", transform), mode)),
            within_icons: None,
            whole: true,
        }
    }

    #[test]
    fn find_in_distinguishes_alone_composed_and_svg() {
        let t = attr("transform", "translate(10px)");
        let s = attr("scale", "2");
        assert_eq!(
            find_in("view", false, [&t].into_iter(), &[]),
            Some((0, BoxTransform::Alone))
        );
        assert_eq!(
            find_in("view", false, [&s, &t].into_iter(), &[]),
            Some((1, BoxTransform::Composed))
        );
        let tr = attr("transition", "transform 300ms ease");
        assert_eq!(
            find_in("view", false, [&t, &tr].into_iter(), &[]),
            Some((0, BoxTransform::Composed))
        );
        let an = attr("animation", "tilt 1s linear");
        assert_eq!(
            find_in("view", false, [&t, &an].into_iter(), &["tilt"]),
            Some((0, BoxTransform::Composed))
        );
        assert_eq!(
            find_in("view", false, [&t, &an].into_iter(), &["other"]),
            Some((0, BoxTransform::Alone))
        );
        assert_eq!(find_in("rect", true, [&t].into_iter(), &[]), None);
        assert_eq!(find_in("svg", false, [&t].into_iter(), &[]), None);
    }

    #[test]
    fn rows_check_judges_box_transform_under_real_bound_themes() {
        let parse = |src: &str| forma::parse(src).unwrap();
        let fold =
            |d: &forma::Design| forma::check_design(d.clone(), &crate::theme::vocab()).unwrap();

        // `calc(50% + (offset - 1px) / 3)` resolves `offset = 1px` under the
        // bound theme so both `offset` removal and sibling `gap` retyping match.
        let before = parse("forma t\n\ntheme\n  offset = 1px\n  gap = 8px\n");
        let removed = parse("forma t\n\ntheme\n  gap = 8px\n");
        let retyped_gap = parse("forma t\n\ntheme\n  offset = 1px\n  gap = #444444\n");
        let expr = "translate(calc(50% + (offset - 1px) / 3))";
        let broken = check(
            &[transform_row(expr, BoxTransform::Alone)],
            &["offset"],
            &removed,
            &fold(&removed),
            || Some(before.clone()),
            &[],
            &[],
        );
        assert_eq!(broken.len(), 1, "{broken:?}");
        assert_eq!(broken[0].error.id, "lower-attr-tag");
        let sibling_broken = check(
            &[sibling_padding(expr, BoxTransform::Alone)],
            &["gap"],
            &retyped_gap,
            &fold(&retyped_gap),
            || Some(before),
            &[],
            &[],
        );
        assert_eq!(sibling_broken.len(), 1, "{sibling_broken:?}");

        // CSS math constant `pi` vs Forma token `pi = 8px`: removing token `pi`
        // breaks `calc(pi + 4px)`, while adding token `pi = 8px` breaks
        // `calc(space.row * pi)`.
        let with_pi = parse("forma t\n\ntheme\n  pi = 8px\n  space.row = 12px\n");
        let without_pi = parse("forma t\n\ntheme\n  space.row = 12px\n");
        assert_eq!(
            check(
                &[transform_row(
                    "translate(calc(pi + 4px))",
                    BoxTransform::Alone
                )],
                &["pi"],
                &without_pi,
                &fold(&without_pi),
                || Some(with_pi.clone()),
                &[],
                &[],
            )
            .len(),
            1
        );
        assert_eq!(
            check(
                &[transform_row(
                    "translate(calc(space.row * pi))",
                    BoxTransform::Alone,
                )],
                &["pi"],
                &with_pi,
                &fold(&with_pi),
                || Some(without_pi),
                &[],
                &[],
            )
            .len(),
            1
        );

        // An already-failing box transform (`missing` or reserved `red`) leaves
        // sibling rows to the build instead of blaming unrelated token writes.
        let gap_before = parse("forma t\n\ntheme\n  gap = 8px\n");
        let gap_after = parse("forma t\n\ntheme\n  gap = #444444\n");
        let gap_folded = fold(&gap_after);
        for bad in ["translate(missing)", "translate(red)"] {
            assert!(
                check(
                    &[sibling_padding(bad, BoxTransform::Alone)],
                    &["gap"],
                    &gap_after,
                    &gap_folded,
                    || Some(gap_before.clone()),
                    &[],
                    &[],
                )
                .is_empty(),
                "{bad}"
            );
        }

        // Composed `transform` (`translate(1in)` beside `scale`) accepts adding
        // an unrelated token named `translate`.
        let added = parse("forma t\n\ntheme\n  translate = #444444\n");
        assert!(check(
            &[transform_row("translate(1in)", BoxTransform::Composed)],
            &["translate"],
            &added,
            &fold(&added),
            || Some(gap_before),
            &[],
            &[],
        )
        .is_empty());
    }

    #[test]
    fn distinct_transforms_group_linearly_and_nested_chains_share_links() {
        use crate::theme::rows::{grouped, Said};
        use std::collections::HashSet;

        // 4,000 distinct literal transforms group in O(n) via hash lookup.
        let said: Vec<Said> = (0..4_000u32)
            .map(|i| {
                let span = Span::point(i + 1, 1);
                Said {
                    attr: Attr {
                        name: "transform".into(),
                        value: Expr::Str(format!("scale(1.{i:04})"), span),
                        span,
                        written: true,
                    },
                    fonts: None,
                    computed: None,
                    within: None,
                    box_transform: Some(BoxTransform::Alone),
                    within_transforms: None,
                    within_icons: None,
                    element: 0,
                    order: i as usize + 1,
                    index: 0,
                    authored_whole: true,
                }
            })
            .collect();
        let rows = grouped(said);
        assert_eq!(rows.len(), 4_000);

        // 128 nested identical transforms collapse to 1 link; 128 distinct
        // nested transforms allocate 128 shared links (O(depth), not O(depth²)).
        let mut intern = TransformInterner::default();
        let mut same_chain: Option<TransformChain> = None;
        for i in 0..128u32 {
            let a = Attr {
                name: "transform".into(),
                value: Expr::Str("scale(2)".into(), Span::point(i + 1, 1)),
                span: Span::point(i + 1, 1),
                written: true,
            };
            same_chain = Some(intern.push(same_chain.as_ref(), a, BoxTransform::Alone));
        }
        assert_eq!(same_chain.as_ref().unwrap().depth(), 1);

        let mut distinct_chains = Vec::with_capacity(128);
        let mut cur: Option<TransformChain> = None;
        for i in 0..128u32 {
            let a = Attr {
                name: "transform".into(),
                value: Expr::Str(format!("scale(1.{i:03})"), Span::point(i + 1, 1)),
                span: Span::point(i + 1, 1),
                written: true,
            };
            let next = intern.push(cur.as_ref(), a, BoxTransform::Alone);
            distinct_chains.push(next.clone());
            cur = Some(next);
        }
        let mut unique = HashSet::new();
        for c in &distinct_chains {
            let mut p = Some(c);
            while let Some(node) = p {
                unique.insert(node.link_ptr());
                p = node.parent();
            }
        }
        assert_eq!(unique.len(), 128);
    }
}
