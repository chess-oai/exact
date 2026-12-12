//! CSS's logical inline sides of `padding`, `margin` and `inset` (CSS Logical
//! Properties 1 §4.2, §4.3; LLP 1001 §1, "Logical inline sides"). A logical
//! name writes its pair's left and right rows, which then hold the inline start
//! and end, and the row that marks the pair so (`style::sides::Pair`); the
//! node's own `direction` places them on every host.

use crate::anatomy::rows_of;
use crate::LowerError;
use contract_syntax::class::{leaves, ClassLeaf};
use contract_syntax::{media::media_of, state::state_of, Attr, BinOp, Expr, TemplatePart};
use exact_kernel::style::sides::{reads_edge, Pair};

/// The pair a logical name writes, if `name`, without its `@media` part, is one.
pub(crate) fn pair(name: &str) -> Option<Pair> {
    let name = media_of(name).map_or(name, |(_, row)| row);
    match name
        .strip_suffix("-start")
        .or_else(|| name.strip_suffix("-end"))
        .unwrap_or(name)
    {
        "padding-inline" => Some(Pair::Padding),
        "margin-inline" => Some(Pair::Margin),
        "inset-inline" => Some(Pair::Inset),
        _ => None,
    }
}

fn property(pair: Pair) -> &'static str {
    match pair {
        Pair::Padding => "padding",
        Pair::Margin => "margin",
        Pair::Inset => "inset",
    }
}

/// The row name of a declaration, without its `@media` part.
fn row_name(a: &Attr) -> &str {
    media_of(&a.name).map_or(a.name.as_str(), |(_, row)| row)
}

/// Whether declaration `a` gives `pair`'s left and right sides values of
/// their own: `padding-left`/`left`, or a four-side shorthand whose right and
/// left differ.
fn physical(a: &Attr, pair: Pair) -> bool {
    let p = property(pair);
    let name = row_name(a);
    if name == p {
        return crate::shorthands::sides(p, &a.value)
            .is_ok_and(|s| s.is_some_and(|s| s[1] != s[3]));
    }
    match pair {
        Pair::Inset => name == "left" || name == "right",
        Pair::Padding | Pair::Margin => name
            .strip_prefix(p)
            .is_some_and(|side| side == "-left" || side == "-right"),
    }
}

/// The most texts a sequence (a template, a `+`) is spelled in whole.
const MOST_SPELLINGS: usize = 64;

/// The trailing fragment of `s` that can still combine with a following part
/// into an `env(...)` or `var(...)` edge reference across a flush boundary:
/// any trailing partial identifier or escape plus an immediately preceding
/// `func(`, or an unclosed `env(` / `var(` / escaped function call after the
/// last `)`.
fn boundary_carry(s: &str) -> &str {
    let bytes = s.as_bytes();
    let is_ident =
        |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'\\') || b >= 0x80;
    let is_ws = |b: u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c);
    let mut i = bytes.len();
    while i > 0 && is_ident(bytes[i - 1]) {
        i -= 1;
    }
    let ident_start = i;
    while i > 0 && is_ws(bytes[i - 1]) {
        i -= 1;
    }
    let mut start = if i > 0 && bytes[i - 1] == b'(' {
        i -= 1;
        while i > 0 && is_ident(bytes[i - 1]) {
            i -= 1;
        }
        i
    } else {
        ident_start
    };
    let after_close = s.rfind(')').map_or(0, |p| p + 1);
    if let Some(open) = s[after_close..start].rfind('(') {
        let mut j = after_close + open;
        while j > 0 && is_ident(bytes[j - 1]) {
            j -= 1;
        }
        let fname = &s[j..after_close + open];
        if fname.eq_ignore_ascii_case("env")
            || fname.eq_ignore_ascii_case("var")
            || fname.contains('\\')
        {
            start = j;
        }
    }
    &s[start..]
}

/// Whether a carried boundary fragment could still complete an `env(...)` or
/// `var(...)` edge reference when concatenated with following parts.
fn may_start_edge(carry: &str) -> bool {
    if carry.is_empty() {
        return false;
    }
    if carry.contains('\\') {
        return true;
    }
    if let Some((fname, _)) = carry.split_once('(') {
        return fname.eq_ignore_ascii_case("env") || fname.eq_ignore_ascii_case("var");
    }
    let lower = carry.to_ascii_lowercase();
    "env".starts_with(&lower) || "var".starts_with(&lower)
}

/// The texts `e` can spell, one per way its choices go. A `none` arm spells
/// nothing, and a part that is no string the text `constant` folds it to,
/// or `0` where it is computed. A sequence past [`MOST_SPELLINGS`] flushes
/// completed chunks while carrying open `env(`/`var(`/identifier boundaries
/// across parts, refusing conservatively when an open edge-capable prefix
/// itself exceeds the bound.
fn spell(e: &Expr, constant: &dyn Fn(&Expr) -> Option<String>) -> Vec<String> {
    let cross = |left: &[String], right: &[String]| -> Vec<String> {
        left.iter()
            .flat_map(|t| right.iter().map(move |p| format!("{t}{p}")))
            .collect()
    };
    let sequence = |parts: Vec<Vec<String>>| {
        if parts.iter().any(Vec::is_empty) {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut acc = vec![String::new()];
        for mut pieces in parts {
            pieces.sort();
            pieces.dedup();
            if acc
                .len()
                .checked_mul(pieces.len())
                .is_some_and(|n| n <= MOST_SPELLINGS)
            {
                acc = cross(&acc, &pieces);
                continue;
            }
            let mut carried: Vec<String> =
                acc.iter().map(|t| boundary_carry(t).to_owned()).collect();
            carried.sort();
            carried.dedup();
            out.append(&mut acc);
            if carried
                .len()
                .checked_mul(pieces.len())
                .is_some_and(|n| n <= MOST_SPELLINGS)
            {
                acc = cross(&carried, &pieces);
            } else {
                if carried.iter().any(|c| may_start_edge(c)) {
                    out.push("env(safe-area-inset-left)".into());
                }
                if pieces.len() <= MOST_SPELLINGS {
                    acc = pieces;
                } else {
                    let mut next_carried: Vec<String> = pieces
                        .iter()
                        .map(|t| boundary_carry(t).to_owned())
                        .collect();
                    next_carried.sort();
                    next_carried.dedup();
                    out.extend(pieces);
                    if next_carried.len() <= MOST_SPELLINGS {
                        acc = next_carried;
                    } else {
                        if next_carried.iter().any(|c| may_start_edge(c)) {
                            out.push("env(safe-area-inset-left)".into());
                        }
                        acc = vec![String::new()];
                    }
                }
            }
        }
        out.append(&mut acc);
        out
    };
    match e {
        Expr::Str(s, _) => vec![s.clone()],
        Expr::None(_) => Vec::new(),
        Expr::Ternary(_, yes, no, _)
        | Expr::Match {
            some: yes,
            none: no,
            ..
        } => [spell(yes, constant), spell(no, constant)].concat(),
        // A prop's argument that may be `none` comes typed.
        Expr::Let { body, .. } | Expr::Typed(body, ..) => spell(body, constant),
        Expr::Template(parts, _) => sequence(
            (parts.iter())
                .map(|part| match part {
                    TemplatePart::Text(t) => vec![t.clone()],
                    TemplatePart::Expr(e) => spell(e, constant),
                })
                .collect(),
        ),
        Expr::Binary(BinOp::Add, l, r, _) => sequence(vec![spell(l, constant), spell(r, constant)]),
        _ => vec![constant(e).unwrap_or_else(|| "0".into())],
    }
}

/// Whether an arm of `e` is `none`, which writes no declaration.
fn may_be_none(e: &Expr) -> bool {
    match e {
        Expr::None(_) => true,
        Expr::Ternary(_, yes, no, _)
        | Expr::Match {
            some: yes,
            none: no,
            ..
        } => may_be_none(yes) || may_be_none(no),
        Expr::Let { body, .. } | Expr::Typed(body, ..) => may_be_none(body),
        _ => false,
    }
}

/// Refuses, once for all a component's uses (those `seen` has), the logical
/// sides of one node that it and each style its `class` names (every arm of
/// a choice) write, their `@media` rows included. On one node a pair's left
/// and right are written physically or logically: a physical declaration
/// stands beside a logical one only where it gives left and right one value
/// (`padding` with one, two or three values), since CSS's answer is then the
/// same in both directions; with any other, which of the two wins would
/// depend on it. Where both write a side, the later wins, so it may not be
/// `none`: CSS would give the side the earlier one's value, which the plan,
/// keeping one binding a side, cannot. A logical side whose value names an
/// edge's inset (`sides::reads_edge`) in a text the build can spell, its
/// constants folded (`constant`), is refused too: that inset is the edge's
/// in either direction. A computed string is placed where CSS places it.
pub(crate) fn refuse<'s>(
    attrs: &[Attr],
    style: &dyn Fn(&str) -> Option<&'s [Attr]>,
    constant: &dyn Fn(&Expr) -> Option<String>,
    seen: &[LowerError],
) -> Vec<LowerError> {
    let class = attrs.iter().find(|a| a.name == "class");
    let styles = class
        .and_then(|c| leaves(&c.value).ok())
        .unwrap_or_default();
    let classes = styles
        .iter()
        .enumerate()
        .filter_map(|(i, leaf)| match leaf {
            ClassLeaf::Style(name, _) => style(name).map(|attrs| (Some(i), attrs)),
            ClassLeaf::None(_) => None,
        });
    let all: Vec<(Option<usize>, &Attr)> = classes
        .flat_map(|(owner, attrs)| attrs.iter().map(move |a| (owner, a)))
        .chain(
            attrs
                .iter()
                .filter(|a| a.name != "class")
                .map(|a| (None, a)),
        )
        // A state part lays nothing out (`states`), and says so itself.
        .filter(|(_, a)| a.written && state_of(&a.name).is_none())
        .collect();
    let mut out = Vec::new();
    for (a, p) in all.iter().filter_map(|(_, a)| Some((*a, pair(&a.name)?))) {
        if spell(&a.value, constant).iter().any(|t| reads_edge(t)) {
            let name = row_name(a);
            let target = match p {
                Pair::Inset => "offsets, `left` or `right`".into(),
                _ => {
                    let side = property(p);
                    format!("pads, `{side}-left` or `{side}-right`")
                }
            };
            out.push(LowerError {
                id: "lower-logical-sides",
                message: format!("`{name}` reads an edge's inset, which is that edge's in either direction: write it on the physical side it {target}"),
                span: a.span,
            });
        }
    }
    for p in Pair::ALL
        .into_iter()
        .filter(|p| all.iter().any(|(_, a)| pair(&a.name) == Some(*p)))
    {
        let [left, right, _] = p.rows();
        // A `@media` row is a binding of its own, which no other replaces.
        let sides = |a: &Attr| match media_of(&a.name) {
            Some(_) => Vec::new(),
            None => rows_of(a)
                .into_iter()
                .filter(|r| [left, right].contains(r))
                .collect(),
        };
        for (at, &(owner, a)) in all.iter().enumerate() {
            if !may_be_none(&a.value) {
                continue;
            }
            // Only sides this declaration is the last to write (within its
            // class arm, or on the node itself) need a fallback when it is `none`.
            let last_sides: Vec<_> = sides(a)
                .into_iter()
                .filter(|r| {
                    !all[at + 1..].iter().any(|&(later_owner, later)| {
                        (later_owner.is_none() || later_owner == owner) && sides(later).contains(r)
                    })
                })
                .collect();
            if last_sides.is_empty() {
                continue;
            }
            if let Some((_, earlier)) = all[..at].iter().rev().find(|&&(e_owner, e)| {
                (owner.is_none() || e_owner == owner)
                    && sides(e).iter().any(|r| last_sides.contains(r))
            }) {
                let (name, before) = (row_name(a), row_name(earlier));
                out.push(LowerError {
                    id: "lower-logical-sides",
                    message: format!("`{name}` may be `none` and comes after `{before}`, which writes the same side. Where it is `none`, CSS gives that side `{before}`'s value, which a node with a logical side cannot carry: write that value in place of `none`"),
                    span: a.span,
                });
            }
        }
    }
    for p in Pair::ALL {
        let logical = all.iter().position(|(_, a)| pair(&a.name) == Some(p));
        let (Some(l), Some(s)) = (logical, all.iter().position(|(_, a)| physical(a, p))) else {
            continue;
        };
        let (phys, logic, name) = (row_name(all[s].1), row_name(all[l].1), property(p));
        let repair = if phys == "left" || phys.ends_with("-left") {
            format!("`{name}-inline-start` for `{phys}`")
        } else if phys == "right" || phys.ends_with("-right") {
            format!("`{name}-inline-end` for `{phys}`")
        } else if p == Pair::Inset {
            "`top`, `bottom` and `inset-inline` for `inset`".into()
        } else {
            format!("`{name}-top`, `{name}-bottom` and `{name}-inline` for `{name}`")
        };
        let section = if p == Pair::Inset { "§4.3" } else { "§4.2" };
        out.push(LowerError {
            id: "lower-logical-sides",
            message: format!("`{phys}` and `{logic}` on one node: its left and right {name} are written either physically or logically, since which of the two wins would depend on the direction (CSS Logical Properties 1 {section}); write {repair}, which says the same left to right and follows the direction right to left"),
            span: all[l.max(s)].1.span,
        });
    }
    let mut new: Vec<LowerError> = Vec::new();
    for e in out {
        if !seen
            .iter()
            .chain(&new)
            .any(|x| x.id == e.id && x.span == e.span)
        {
            new.push(e);
        }
    }
    new
}
