//! What an `animation` may name where: keyframes that are declared, that
//! move nothing its element cannot draw, and, under an `animation-timeline`,
//! that move paint rows alone and end (LLP 1055 D5, LLP 1057.003 Q1, LLP
//! 1003.003 D4). A literal is checked against the rules it names; a computed
//! name may name any declared rule.

use crate::svg::{each_literal, is_element};
use crate::{err, LowerError, Lowerer};
use contract_checking::value_leaves;
use contract_syntax::media::{media_of, WidthQuery};
use contract_syntax::{Attr, Expr, Span};
use exact_motion::animation::LONGHANDS;
use exact_motion::{Animations, Keyframes, Property};
use std::rc::Rc;

/// The rows these checks read, besides `animation` and its longhands.
const READ: [&str; 3] = ["-exact-exit-animation", "animation-timeline", "rotate"];

impl Lowerer<'_> {
    /// Check an element's animations from its rows before the longhands
    /// compose, where a computed timing part leaves the names literal, at
    /// each viewport width its `@media` blocks tell apart.
    pub(crate) fn check_animations(
        &self,
        tag: &str,
        in_svg: bool,
        attrs: &[Attr],
    ) -> Result<(), LowerError> {
        let animation = |name: &str| name == "animation" || LONGHANDS.contains(&name);
        let read = |name: &str| animation(name) || READ.contains(&name);
        let names_keyframes = |a: &Attr| {
            let row = media_of(&a.name).map_or(a.name.as_str(), |(_, row)| row);
            animation(row) || row == "-exact-exit-animation"
        };
        if !attrs.iter().any(names_keyframes) {
            return Ok(());
        }
        let base: Vec<&Attr> = attrs
            .iter()
            .filter(|a| media_of(&a.name).is_none())
            .collect();
        // An invalid query is refused where `@media` rows lower.
        let media: Vec<(WidthQuery, Attr)> = attrs
            .iter()
            .filter_map(|a| {
                let (query, row) = media_of(&a.name).filter(|(_, row)| read(row))?;
                let row = Attr {
                    name: row.to_string(),
                    ..a.clone()
                };
                Some((WidthQuery::parse_canonical(query)?, row))
            })
            .collect();
        for width in widths(&media) {
            // A matching block's row replaces the base's and an earlier
            // block's. Any of `animation` and its longhands there is the
            // node's whole `animation` row, so it replaces all of them.
            let mut rows = base.clone();
            for (_, row) in media.iter().filter(|(query, _)| query.matches(width)) {
                debug_assert!(
                    !LONGHANDS.contains(&row.name.as_str()),
                    "media animation longhands must compose before target checks: {}",
                    row.name
                );
                rows.retain(|r| {
                    r.name != row.name && !(animation(&r.name) && animation(&row.name))
                });
                rows.push(row);
            }
            self.check_rows(tag, in_svg, &rows)?;
        }
        Ok(())
    }

    /// The checks of [`Lowerer::check_animations`] on the rows in effect at
    /// one width.
    fn check_rows(&self, tag: &str, in_svg: bool, rows: &[&Attr]) -> Result<(), LowerError> {
        let named = |name: &'static str| rows.iter().copied().filter(move |a| a.name == name);
        // A longhand replaces its part of the shorthand; an arm that leaves
        // it unset (a class choice's `none`) keeps the shorthand's, as
        // composition does.
        let unset = |a: &Attr| value_leaves(&a.value).any(|leaf| matches!(leaf, Expr::None(_)));
        let with_shorthand = |longhand: &'static str| -> Vec<&Attr> {
            let long: Vec<&Attr> = named(longhand).collect();
            let short = long.is_empty() || long.iter().any(|a| unset(a));
            long.into_iter()
                .chain(named("animation").filter(|_| short))
                .collect()
        };
        let names = with_shorthand("animation-name");
        let mut spatial_axis = false;
        for row in named("rotate") {
            each_literal(&row.value, &mut |text, _| {
                spatial_axis |=
                    exact_motion::rotation::parse(text).is_some_and(|v| v.y != 0.0 || v.z != 0.0);
                Ok(())
            })?;
        }
        for a in names.iter().copied().chain(named("-exact-exit-animation")) {
            self.check_animation_names(tag, in_svg, spatial_axis, a)?;
        }
        for a in named("-exact-exit-animation") {
            exit_ends(&a.value)?;
        }
        if timeline_bound(rows) {
            self.check_timeline(rows)?;
        }
        Ok(())
    }

    /// Each name a literal of `row` gives is a declared rule that moves
    /// nothing `tag` cannot draw; a computed name is refused where a literal
    /// naming a declared rule that moves `clip-path` would be.
    fn check_animation_names(
        &self,
        tag: &str,
        in_svg: bool,
        spatial_axis: bool,
        row: &Attr,
    ) -> Result<(), LowerError> {
        each_literal(&row.value, &mut |text, span| {
            for name in literal_names(&row.name, text).iter().flatten().flatten() {
                let Some(frames) = self.keyframes.get(name) else {
                    return err(
                        "lower-animation-name",
                        format!(
                            "`animation` names `{name}`, and no `keyframes {name}` is declared"
                        ),
                        span,
                    );
                };
                check_animation_target(
                    tag,
                    in_svg,
                    is_element(tag),
                    spatial_axis,
                    name,
                    frames,
                    span,
                )?;
            }
            Ok(())
        })?;
        match self.computed_clip_keyframes(&row.value) {
            Some((name, span)) if in_svg_scene(tag, in_svg, is_element(tag)) => err(
                "lower-animation-target",
                format!("this `animation`'s name is computed, so it may name `keyframes {name}`, which animates `clip-path`: a box's clip (LLP 1003.003), but `{tag}` is drawn in its SVG scene. Name its keyframes with literals here (a choice of literals is checked), or give a surrounding box the `animation`"),
                span,
            ),
            _ => Ok(()),
        }
    }

    /// When `value` is computed, the first declared keyframes that move
    /// `clip-path` and where the computed part is: such a value may name
    /// any declared rule, so it is refused wherever a literal naming that
    /// rule would be.
    fn computed_clip_keyframes(&self, value: &Expr) -> Option<(&str, Span)> {
        let span = value_leaves(value)
            .find(|leaf| !matches!(leaf, Expr::Str(..) | Expr::None(_)))?
            .span();
        let moves_clip = |frames: &Keyframes| frames.properties().contains(&Property::ClipPath);
        let (name, _) = self.keyframes.iter().find(|(_, f)| moves_clip(f))?;
        Some((name, span))
    }

    /// A timeline-bound animation animates paint rows only (LLP 1057.003
    /// Q1): what a compositor applies (opacity and the transform rows) or a
    /// paint pass repaints (the colours and `box-shadow`, LLP 1062 D2). A
    /// layout or geometry row would lay the page out in every frame the
    /// source moves, which v1 does not take.
    fn check_timeline_row_scoped(
        &self,
        row_name: &str,
        value: &Scoped<'_>,
    ) -> Result<(), LowerError> {
        for leaf in scoped_leaves(value) {
            match leaf {
                Expr::Str(text, span) => {
                    for name in literal_names(row_name, text).iter().flatten().flatten() {
                        let unpainted = self.keyframes.get(name).and_then(|properties| {
                            properties.properties().into_iter().find(|p| {
                                !matches!(
                                    p,
                                    Property::Opacity
                                        | Property::Translate
                                        | Property::Scale
                                        | Property::Rotate
                                        | Property::Transform
                                        | Property::Visibility
                                ) && !Property::PAINT.contains(p)
                            })
                        });
                        if let Some(p) = unpainted {
                            return err(
                                "lower-timeline-row",
                                format!(
                                    "`keyframes {name}` animates `{}`, and this `animation` follows an `animation-timeline`: a timeline drives paint rows only (opacity, translate, scale, rotate, transform, the colours, box-shadow), never layout or geometry (LLP 1057.003 Q1)",
                                    p.name()
                                ),
                                *span,
                            );
                        }
                    }
                }
                Expr::None(_) => {}
                other => {
                    if let Some((name, _)) = self
                        .keyframes
                        .iter()
                        .find(|(_, f)| f.properties().contains(&Property::ClipPath))
                    {
                        return err(
                            "lower-timeline-row",
                            format!("this `animation`'s name is computed, so it may name `keyframes {name}`, which animates `clip-path`, and it follows an `animation-timeline`: a timeline drives paint rows only (opacity, translate, scale, rotate, transform, the colours, box-shadow) (LLP 1057.003 Q1). Name its keyframes with literals here (a choice of literals is checked)"),
                            other.span(),
                        );
                    }
                }
            }
        }
        Ok(())
    }

    /// Check timeline rules (`lower-timeline-endless` and `lower-timeline-row`)
    /// over correlated branches of `animation-timeline`, `animation`,
    /// `animation-name` and `animation-iteration-count` so mutually exclusive
    /// branches are never cross-checked.
    fn check_timeline(&self, rows: &[&Attr]) -> Result<(), LowerError> {
        let exprs = |name: &'static str| -> Vec<Scoped<'_>> {
            rows.iter()
                .filter(|a| a.name == name)
                .map(|a| Scoped::root(&a.value))
                .collect()
        };
        let initial = BranchState {
            timelines: exprs("animation-timeline"),
            shorts: exprs("animation"),
            names: exprs("animation-name"),
            counts: exprs("animation-iteration-count"),
            env: Vec::new(),
        };
        let mut stack = vec![initial];
        let mut checked = 0usize;
        while let Some(mut state) = stack.pop() {
            resolve_state(&mut state);
            if let Some(cond) = next_branch_cond(&state) {
                if checked + stack.len() + 2 <= MAX_BRANCH_STATES {
                    for polarity in [false, true] {
                        let mut next = state.clone();
                        next.env.push((cond.clone(), polarity));
                        stack.push(next);
                    }
                    continue;
                }
            }
            checked += 1;
            if !timeline_bound_scoped(&state.timelines) {
                continue;
            }
            let (name_longs, name_shorts) = effective_rows(&state.names, &state.shorts);
            let (count_longs, count_shorts) = effective_rows(&state.counts, &state.shorts);
            check_timeline_ends_state(&name_longs, &name_shorts, &count_longs, &count_shorts)?;
            for (row_name, expr) in name_longs
                .into_iter()
                .map(|e| ("animation-name", e))
                .chain(name_shorts.into_iter().map(|e| ("animation", e)))
            {
                self.check_timeline_row_scoped(row_name, expr)?;
            }
        }
        Ok(())
    }
}

/// A width in each run of viewport widths over which the same `@media`
/// rows match: zero, each bound, and a width after each bound.
fn widths(media: &[(WidthQuery, Attr)]) -> Vec<f64> {
    let mut bounds: Vec<f64> = media
        .iter()
        .flat_map(|(query, _)| [query.min, query.max])
        .flatten()
        .map(|bound| bound.px)
        .collect();
    bounds.sort_by(f64::total_cmp);
    bounds.dedup();
    debug_assert!(bounds.iter().all(|px| px.is_finite() && *px >= 0.0));
    let mut out = vec![0.0];
    for (i, px) in bounds.iter().enumerate() {
        out.push(*px);
        out.push(bounds.get(i + 1).map_or(px + 1.0, |next| (px + next) / 2.0));
    }
    out
}

/// True if `animation-timeline` can resolve to a progress timeline (anything
/// other than clock, `auto`, `none`, `unset`, or blank; LLP 1055.002).
fn timeline_bound(rows: &[&Attr]) -> bool {
    let detached_or_clock = |v: &str| {
        let t = v.trim();
        t.is_empty()
            || t.eq_ignore_ascii_case("auto")
            || t.eq_ignore_ascii_case("none")
            || t.eq_ignore_ascii_case("unset")
            || t.starts_with("-exact-clock(")
    };
    rows.iter()
        .filter(|a| a.name == "animation-timeline")
        .any(|a| {
            let mut leaves = value_leaves(&a.value).peekable();
            leaves.peek().is_none()
                || !leaves.all(|leaf| match leaf {
                    Expr::None(_) => true,
                    Expr::Str(v, _) => detached_or_clock(v),
                    _ => false,
                })
        })
}

/// The entries a literal of `row` gives, in its list's order: each the
/// keyframes name it holds, or `None` for an `animation-name` item `none`,
/// which keeps its place. `None` when an `animation` text does not parse,
/// which the row's own check names.
fn literal_names(row: &str, text: &str) -> Option<Vec<Option<String>>> {
    if row == "animation-name" {
        return Some(exact_motion::animation::longhand_names(text));
    }
    let list = Animations::parse(text).ok()?;
    Some(list.0.into_iter().map(|a| Some(a.name)).collect())
}

/// Explicit bound on branch states when pairing correlated ternaries/matches
/// across `animation-name`, `animation-iteration-count`, `animation`, and
/// `animation-timeline`. Past this bound, remaining branches fall back to
/// leaf-wise checking.
const MAX_BRANCH_STATES: usize = 64;

/// Explicit recursion and lexical-scope depth bound when proving two branch
/// conditions denote the same runtime value. Past this bound, conditions are
/// conservatively treated as distinct so no forbidden branch pair is skipped.
const MAX_EXPR_DEPTH: usize = 64;

type Scope<'a> = Option<Rc<Frame<'a>>>;

#[derive(Clone)]
struct Scoped<'a> {
    expr: &'a Expr,
    scope: Scope<'a>,
}

impl<'a> Scoped<'a> {
    fn root(expr: &'a Expr) -> Self {
        Self { expr, scope: None }
    }

    fn with(&self, expr: &'a Expr) -> Self {
        Self {
            expr,
            scope: self.scope.clone(),
        }
    }
}

enum Frame<'a> {
    /// `match subject { case some(name) => ... }`: `name` is the unwrapped
    /// payload of `subject` in its enclosing lexical scope.
    MatchSome {
        name: &'a str,
        subject: Scoped<'a>,
        parent: Scope<'a>,
    },
    /// `let name = value in body`: `name` denotes `value` in its enclosing scope.
    Let {
        name: &'a str,
        value: Scoped<'a>,
        parent: Scope<'a>,
    },
    /// `(params) => body`: parameter list tracked by de Bruijn depth.
    Arrow {
        params: &'a [String],
        parent: Scope<'a>,
    },
}

enum Bound<'a> {
    Free(&'a str),
    MatchSome(Scoped<'a>),
    Let(Scoped<'a>),
    Arrow(usize, usize),
    Unknown,
}

#[derive(Clone)]
enum BranchCond<'a> {
    Bool(Scoped<'a>),
    Match(Scoped<'a>),
}

#[derive(Clone)]
struct BranchState<'a> {
    timelines: Vec<Scoped<'a>>,
    shorts: Vec<Scoped<'a>>,
    names: Vec<Scoped<'a>>,
    counts: Vec<Scoped<'a>>,
    env: Vec<(BranchCond<'a>, bool)>,
}

fn unwrap_typed(mut e: &Expr) -> &Expr {
    while let Expr::Typed(inner, ..) = e {
        e = inner;
    }
    e
}

fn peel<'a>(mut s: Scoped<'a>) -> Scoped<'a> {
    for _ in 0..MAX_EXPR_DEPTH {
        match s.expr {
            Expr::Typed(inner, ..) => s.expr = inner,
            Expr::Let {
                name, value, body, ..
            } => {
                let bound = Scoped {
                    expr: value,
                    scope: s.scope.clone(),
                };
                s = Scoped {
                    expr: body,
                    scope: Some(Rc::new(Frame::Let {
                        name,
                        value: bound,
                        parent: s.scope,
                    })),
                };
            }
            _ => break,
        }
    }
    s
}

fn lookup<'a>(name: &'a str, scope: &Scope<'a>) -> Bound<'a> {
    let mut cur = scope.as_deref();
    let mut arrow_depth = 0usize;
    for _ in 0..MAX_EXPR_DEPTH {
        let Some(frame) = cur else {
            return Bound::Free(name);
        };
        match frame {
            Frame::MatchSome {
                name: bound,
                subject,
                parent,
            } => {
                if *bound == name {
                    return Bound::MatchSome(subject.clone());
                }
                cur = parent.as_deref();
            }
            Frame::Let {
                name: bound,
                value,
                parent,
            } => {
                if *bound == name {
                    return Bound::Let(value.clone());
                }
                cur = parent.as_deref();
            }
            Frame::Arrow { params, parent } => {
                if let Some(idx) = params.iter().position(|p| p == name) {
                    return Bound::Arrow(arrow_depth, idx);
                }
                arrow_depth += 1;
                cur = parent.as_deref();
            }
        }
    }
    Bound::Unknown
}

fn resolve_let<'a>(mut s: Scoped<'a>, depth: usize) -> Option<Scoped<'a>> {
    for _ in 0..depth {
        s = peel(s);
        if let Expr::Ident(name, _) = s.expr {
            if let Bound::Let(value) = lookup(name, &s.scope) {
                s = value;
                continue;
            }
        }
        return Some(s);
    }
    None
}

/// Strip leading `!` so `(on ? a : b)` and `(!on ? b : a)` share one condition,
/// resolving any `let`-bound alias while preserving lexical scope.
fn normalize_bool<'a>(mut s: Scoped<'a>) -> (Scoped<'a>, bool) {
    let mut inverted = false;
    for _ in 0..MAX_EXPR_DEPTH {
        s = peel(s);
        if let Expr::Ident(name, _) = s.expr {
            if let Bound::Let(value) = lookup(name, &s.scope) {
                s = value;
                continue;
            }
        }
        if let Expr::Unary(contract_syntax::UnOp::Not, inner, _) = s.expr {
            inverted = !inverted;
            s = s.with(inner);
        } else {
            return (s, inverted);
        }
    }
    (s, inverted)
}

fn top_branch<'a>(s: &Scoped<'a>) -> Option<(BranchCond<'a>, Scoped<'a>, Scoped<'a>)> {
    let s = resolve_let(s.clone(), MAX_EXPR_DEPTH)?;
    match s.expr {
        Expr::Ternary(cond, yes, no, _) => {
            let (base, inverted) = normalize_bool(s.with(cond));
            let (yes, no) = (s.with(yes), s.with(no));
            let (t, f) = if inverted { (no, yes) } else { (yes, no) };
            Some((BranchCond::Bool(base), t, f))
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => {
            let subj = peel(s.with(subject));
            let some_scope = Some(Rc::new(Frame::MatchSome {
                name: var,
                subject: subj.clone(),
                parent: s.scope.clone(),
            }));
            Some((
                BranchCond::Match(subj),
                Scoped {
                    expr: some,
                    scope: some_scope,
                },
                s.with(none),
            ))
        }
        _ => None,
    }
}

fn same_cond(a: &BranchCond<'_>, b: &BranchCond<'_>) -> bool {
    match (a, b) {
        (BranchCond::Bool(x), BranchCond::Bool(y))
        | (BranchCond::Match(x), BranchCond::Match(y)) => same_scoped(x, y, MAX_EXPR_DEPTH),
        _ => false,
    }
}

fn same_scoped(a: &Scoped<'_>, b: &Scoped<'_>, depth: usize) -> bool {
    use contract_syntax::TemplatePart;
    if depth == 0 {
        return false;
    }
    let (Some(a), Some(b)) = (resolve_let(a.clone(), depth), resolve_let(b.clone(), depth)) else {
        return false;
    };
    let next = depth - 1;
    match (a.expr, b.expr) {
        (Expr::Number(x, _), Expr::Number(y, _)) => x.to_bits() == y.to_bits(),
        (Expr::Str(x, _), Expr::Str(y, _)) => x == y,
        (Expr::Ident(nx, _), Expr::Ident(ny, _)) => {
            match (lookup(nx, &a.scope), lookup(ny, &b.scope)) {
                (Bound::Free(x), Bound::Free(y)) => x == y,
                (Bound::MatchSome(sx), Bound::MatchSome(sy)) => same_scoped(&sx, &sy, next),
                (Bound::Arrow(dx, ix), Bound::Arrow(dy, iy)) => dx == dy && ix == iy,
                _ => false,
            }
        }
        (Expr::Bool(x, _), Expr::Bool(y, _)) => x == y,
        (Expr::None(_), Expr::None(_)) => true,
        (Expr::Some(x, _), Expr::Some(y, _)) => same_scoped(&a.with(x), &b.with(y), next),
        (Expr::List(xs, _), Expr::List(ys, _)) => {
            xs.len() == ys.len()
                && xs
                    .iter()
                    .zip(ys)
                    .all(|(x, y)| same_scoped(&a.with(x), &b.with(y), next))
        }
        (Expr::Member(x, fx, _), Expr::Member(y, fy, _)) => {
            fx == fy && same_scoped(&a.with(x), &b.with(y), next)
        }
        (Expr::Call(nx, xs, _), Expr::Call(ny, ys, _)) => {
            nx == ny
                && xs.len() == ys.len()
                && xs
                    .iter()
                    .zip(ys)
                    .all(|(x, y)| same_scoped(&a.with(x), &b.with(y), next))
        }
        (Expr::NamedArg(nx, x, _), Expr::NamedArg(ny, y, _)) => {
            nx == ny && same_scoped(&a.with(x), &b.with(y), next)
        }
        (Expr::Unary(ox, x, _), Expr::Unary(oy, y, _)) => {
            ox == oy && same_scoped(&a.with(x), &b.with(y), next)
        }
        (Expr::Binary(ox, lx, rx, _), Expr::Binary(oy, ly, ry, _)) => {
            ox == oy
                && same_scoped(&a.with(lx), &b.with(ly), next)
                && same_scoped(&a.with(rx), &b.with(ry), next)
        }
        (Expr::Ternary(cx, yx, nx, _), Expr::Ternary(cy, yy, ny, _)) => {
            same_scoped(&a.with(cx), &b.with(cy), next)
                && same_scoped(&a.with(yx), &b.with(yy), next)
                && same_scoped(&a.with(nx), &b.with(ny), next)
        }
        (
            Expr::Match {
                subject: sx,
                var: vx,
                some: tx,
                none: fx,
                ..
            },
            Expr::Match {
                subject: sy,
                var: vy,
                some: ty,
                none: fy,
                ..
            },
        ) => {
            let subj_x = a.with(sx);
            let subj_y = b.with(sy);
            if !same_scoped(&subj_x, &subj_y, next) {
                return false;
            }
            let some_x = Scoped {
                expr: tx,
                scope: Some(Rc::new(Frame::MatchSome {
                    name: vx,
                    subject: subj_x,
                    parent: a.scope.clone(),
                })),
            };
            let some_y = Scoped {
                expr: ty,
                scope: Some(Rc::new(Frame::MatchSome {
                    name: vy,
                    subject: subj_y,
                    parent: b.scope.clone(),
                })),
            };
            same_scoped(&some_x, &some_y, next) && same_scoped(&a.with(fx), &b.with(fy), next)
        }
        (
            Expr::Arrow {
                params: px,
                body: bx,
                ..
            },
            Expr::Arrow {
                params: py,
                body: by,
                ..
            },
        ) => {
            if px.len() != py.len() {
                return false;
            }
            let body_x = Scoped {
                expr: bx,
                scope: Some(Rc::new(Frame::Arrow {
                    params: px,
                    parent: a.scope.clone(),
                })),
            };
            let body_y = Scoped {
                expr: by,
                scope: Some(Rc::new(Frame::Arrow {
                    params: py,
                    parent: b.scope.clone(),
                })),
            };
            same_scoped(&body_x, &body_y, next)
        }
        (Expr::Template(xs, _), Expr::Template(ys, _)) => {
            xs.len() == ys.len()
                && xs.iter().zip(ys).all(|(x, y)| match (x, y) {
                    (TemplatePart::Text(tx), TemplatePart::Text(ty)) => tx == ty,
                    (TemplatePart::Expr(ex), TemplatePart::Expr(ey)) => {
                        same_scoped(&a.with(ex), &b.with(ey), next)
                    }
                    _ => false,
                })
        }
        _ => false,
    }
}

fn resolve_expr<'a>(mut s: Scoped<'a>, env: &[(BranchCond<'a>, bool)]) -> Scoped<'a> {
    for _ in 0..MAX_BRANCH_STATES {
        let Some((cond, t, f)) = top_branch(&s) else {
            break;
        };
        let Some(&(_, polarity)) = env.iter().find(|(c, _)| same_cond(c, &cond)) else {
            break;
        };
        s = if polarity { t } else { f };
    }
    peel(s)
}

fn resolve_state<'a>(state: &mut BranchState<'a>) {
    for list in [
        &mut state.timelines,
        &mut state.shorts,
        &mut state.names,
        &mut state.counts,
    ] {
        for s in list.iter_mut() {
            *s = resolve_expr(s.clone(), &state.env);
        }
    }
}

fn next_branch_cond<'a>(state: &BranchState<'a>) -> Option<BranchCond<'a>> {
    state
        .timelines
        .iter()
        .chain(&state.names)
        .chain(&state.counts)
        .chain(&state.shorts)
        .find_map(|s| top_branch(s).map(|(c, _, _)| c))
}

/// Value leaves of `s`, resolving `let` and `match some(...)` bindings in `s.scope`.
fn scoped_leaves<'a>(s: &Scoped<'a>) -> Vec<&'a Expr> {
    let mut pending = vec![(s.clone(), MAX_EXPR_DEPTH)];
    let mut leaves = Vec::new();
    while let Some((cur, depth)) = pending.pop() {
        if depth == 0 {
            leaves.push(cur.expr);
            continue;
        }
        match cur.expr {
            Expr::Ternary(_, yes, no, _) => {
                pending.push((cur.with(no), depth - 1));
                pending.push((cur.with(yes), depth - 1));
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                pending.push((cur.with(none), depth - 1));
                let some_scope = Some(Rc::new(Frame::MatchSome {
                    name: var,
                    subject: cur.with(subject),
                    parent: cur.scope.clone(),
                }));
                pending.push((
                    Scoped {
                        expr: some,
                        scope: some_scope,
                    },
                    depth - 1,
                ));
            }
            Expr::Typed(inner, ..) => pending.push((cur.with(inner), depth - 1)),
            Expr::Let {
                name, value, body, ..
            } => {
                let bound = cur.with(value);
                pending.push((
                    Scoped {
                        expr: body,
                        scope: Some(Rc::new(Frame::Let {
                            name,
                            value: bound,
                            parent: cur.scope,
                        })),
                    },
                    depth - 1,
                ));
            }
            Expr::Ident(name, _) => match lookup(name, &cur.scope) {
                Bound::Let(value) => pending.push((value, depth - 1)),
                Bound::MatchSome(subject) => {
                    if let Some(resolved) = resolve_let(subject, depth - 1) {
                        if let Expr::Some(payload, _) = resolved.expr {
                            pending.push((resolved.with(payload), depth - 1));
                            continue;
                        }
                    }
                    leaves.push(cur.expr);
                }
                _ => leaves.push(cur.expr),
            },
            other => leaves.push(other),
        }
    }
    leaves
}

fn timeline_bound_scoped(timelines: &[Scoped<'_>]) -> bool {
    let detached_or_clock = |v: &str| {
        let t = v.trim();
        t.is_empty()
            || t.eq_ignore_ascii_case("auto")
            || t.eq_ignore_ascii_case("none")
            || t.eq_ignore_ascii_case("unset")
            || t.starts_with("-exact-clock(")
    };
    timelines.iter().any(|expr| {
        let leaves = scoped_leaves(expr);
        leaves.is_empty()
            || !leaves.into_iter().all(|leaf| match leaf {
                Expr::None(_) => true,
                Expr::Str(v, _) => detached_or_clock(v),
                _ => false,
            })
    })
}

fn effective_rows<'a, 'b>(
    longs: &'b [Scoped<'a>],
    shorts: &'b [Scoped<'a>],
) -> (Vec<&'b Scoped<'a>>, Vec<&'b Scoped<'a>>) {
    let mut active_long = Vec::new();
    let mut falls_through = true;
    for s in longs.iter().rev() {
        let resolved = resolve_let(s.clone(), MAX_EXPR_DEPTH).unwrap_or_else(|| s.clone());
        if matches!(unwrap_typed(resolved.expr), Expr::None(_)) {
            continue;
        }
        active_long.push(s);
        if !scoped_leaves(s)
            .into_iter()
            .any(|leaf| matches!(leaf, Expr::None(_)))
        {
            falls_through = false;
            break;
        }
    }
    let active_short = if falls_through {
        shorts.iter().collect()
    } else {
        Vec::new()
    };
    (active_long, active_short)
}

/// A timeline spans the whole animation, so no animation the rows compose
/// may repeat forever: CSS would show the end at every position, and the
/// hosts hold the start (LLP 1057.003).
fn check_timeline_ends_state(
    name_longs: &[&Scoped<'_>],
    name_shorts: &[&Scoped<'_>],
    count_longs: &[&Scoped<'_>],
    count_shorts: &[&Scoped<'_>],
) -> Result<(), LowerError> {
    // Each list of entries a row can give, true where the entry is an
    // animation and not `none`.
    let mut lists: Vec<Vec<bool>> = Vec::new();
    for (row_name, expr) in name_longs
        .iter()
        .copied()
        .map(|e| ("animation-name", e))
        .chain(name_shorts.iter().copied().map(|e| ("animation", e)))
    {
        for leaf in scoped_leaves(expr) {
            match leaf {
                Expr::Str(text, _) => lists.extend(
                    literal_names(row_name, text)
                        .map(|list| list.iter().map(Option::is_some).collect()),
                ),
                // An arm that leaves the longhand unset takes the
                // shorthand's names; a `none` shorthand names nothing.
                Expr::None(_) => {}
                // A computed name is one animation (`compose_animation`).
                _ if row_name == "animation-name" => lists.push(vec![true]),
                // A computed shorthand's entries are unknown here.
                _ => {}
            }
        }
    }
    for (row_name, expr) in count_longs
        .iter()
        .copied()
        .map(|e| ("animation-iteration-count", e))
        .chain(count_shorts.iter().copied().map(|e| ("animation", e)))
    {
        for leaf in scoped_leaves(expr) {
            let Expr::Str(text, span) = leaf else {
                continue;
            };
            let span = *span;
            // The shorthand's entries, or the longhand's items, which repeat.
            let shorthand = if row_name == "animation" {
                let Ok(list) = Animations::parse(text) else {
                    continue;
                };
                Some(list.0)
            } else {
                None
            };
            let items: Vec<bool> = match &shorthand {
                Some(entries) => entries.iter().map(|a| a.iterations.is_infinite()).collect(),
                None => (text.split(','))
                    .map(|count| count.trim().eq_ignore_ascii_case("infinite"))
                    .collect(),
            };
            debug_assert!(
                shorthand.is_some() || !items.is_empty(),
                "a split has an item"
            );
            // An entry past the shorthand's takes the initial count, 1.
            let endless = |i: usize| match &shorthand {
                Some(_) => items.get(i).copied().unwrap_or(false),
                None => items[i % items.len()],
            };
            let first = lists.iter().find_map(|list| {
                let mut entries = list.iter().enumerate();
                entries
                    .find(|(i, named)| **named && endless(*i))
                    .map(|(i, _)| i)
            });
            let Some(i) = first else {
                continue;
            };
            let what = match &shorthand {
                Some(entries) => format!("`{}`", entries[i].name),
                None => format!("`{row_name}=\"{text}\"`"),
            };
            return err(
                "lower-timeline-endless",
                format!("{what} repeats forever, and this `animation` follows an `animation-timeline`: a timeline spans an animation's whole length, so it must end (LLP 1057.003)"),
                span,
            );
        }
    }
    Ok(())
}

/// An `-exact-exit-animation` must end (LLP 1063 D2): its node is removed when it
/// does, so an `infinite` or `paused` literal is refused here.
fn exit_ends(value: &Expr) -> Result<(), LowerError> {
    each_literal(value, &mut |text, span| {
        match Animations::parse(text) {
        Ok(list) if list.validate_ending().is_err() => err(
            "lower-exit-endless",
            "an `-exact-exit-animation` must end: its node is removed when it does, so it cannot be `infinite` or `paused`",
            span,
        ),
        _ => Ok(()),
    }
    })
}

/// Enforce per-element animation target rules: spatial rotations stay off SVG
/// elements, `r` belongs to `circle`, and `clip-path` animations move a box's
/// clip, never an SVG element's scene (outer `svg` included, LLP 1003.003 D1,
/// D4).
pub(crate) fn check_animation_target(
    tag: &str,
    in_svg: bool,
    svg_element: bool,
    spatial_axis: bool,
    name: &str,
    frames: &exact_motion::Keyframes,
    span: Span,
) -> Result<(), LowerError> {
    use exact_motion::Property;
    let takes_axis = frames.0.iter().any(|f| {
        f.values
            .iter()
            .any(|(p, v)| *p == Property::Rotate && [v.y, v.z, v.w] == [0.0; 3])
    });
    if in_svg && (frames.spatial_rotation() || spatial_axis && takes_axis) {
        return err(
            "lower-animation-target",
            format!("`keyframes {name}` rotates outside the screen plane, which an SVG element cannot draw on Apple or painted hosts (Linux, Android, Windows); animate a box around the `svg` instead"),
            span,
        );
    }
    let properties = frames.properties();
    if properties.contains(&Property::R) && !matches!(tag, "circle") && svg_element {
        return err(
            "lower-animation-target",
            format!("`keyframes {name}` animates `r`, which only a `circle` has"),
            span,
        );
    }
    if properties.contains(&Property::ClipPath) && in_svg_scene(tag, in_svg, svg_element) {
        return err(
            "lower-animation-target",
            format!(
                "`keyframes {name}` animates `clip-path`, which moves a box's clip (LLP 1003.003), but `{tag}` is drawn in its SVG scene. Give a surrounding box the `animation` instead"
            ),
            span,
        );
    }
    Ok(())
}

/// Whether `tag` is drawn in an SVG scene, which draws its authored clip,
/// so keyframes that move a box's `clip-path` move nothing there (LLP
/// 1003.003 D1, D4): an SVG element, the outer `svg` and its `text`.
pub(crate) fn in_svg_scene(tag: &str, in_svg: bool, svg_element: bool) -> bool {
    svg_element || tag == "svg" || (tag == "text" && in_svg)
}
