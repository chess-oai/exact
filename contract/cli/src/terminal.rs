//! The terminal profile (LLP 1101 D2): a terminal entry is checked against
//! the schema's `terminal` column before it compiles, so a row a terminal
//! cannot draw is an error the author sees while writing, never a silent
//! degradation at run time.
//!
//! Each style row the schema marks `cell` takes lengths only in cells (`ch`
//! a column, `lh` a row), a percentage, `auto` or 0 (D3); `admit` and
//! `quantize` rows take what they take everywhere; a row with no mark is
//! refused. The tags a terminal draws nothing for are refused by name.

use super::CompileError;
use contract_lower::tags::{attr_valued, AttrTarget};
use contract_syntax::{Expr, File, Node, Span};
use exact_kernel::StyleId;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// How a terminal entry admits a style row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Lengths in cells only.
    Cell,
    /// As everywhere.
    Admit,
    /// Approximated by the host (colour depth, weight, border widths).
    Quantize,
}

/// The schema's `terminal` column, by row name.
fn column() -> &'static HashMap<String, Admission> {
    static COLUMN: OnceLock<HashMap<String, Admission>> = OnceLock::new();
    COLUMN.get_or_init(|| {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../../../kernel/tables/schema.json"))
                .expect("the schema is JSON");
        schema["styles"]
            .as_array()
            .expect("styles")
            .iter()
            .filter_map(|row| {
                let admission = match row["terminal"].as_str()? {
                    "cell" => Admission::Cell,
                    "admit" => Admission::Admit,
                    "quantize" => Admission::Quantize,
                    other => panic!("schema: unknown terminal admission {other:?}"),
                };
                Some((row["field"].as_str()?.to_string(), admission))
            })
            .collect()
    })
}

/// How a terminal entry admits a row; `None` is refused.
pub fn admission(row: StyleId) -> Option<Admission> {
    column().get(row.name()).copied()
}

/// Tags with no terminal form, and why.
fn refused_tag(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "canvas" => "a terminal has no canvas",
        "video" | "audio" => "a terminal plays no media",
        "iframe" => "a terminal embeds no page",
        "svg" => "a terminal draws no vector graphics",
        "picture" => "a terminal draws one image, not a set of sources: write `image` (kitty, iTerm2 or half-blocks, as the terminal allows)",
        _ => return None,
    })
}

fn refusal(id: &str, message: String, span: Span) -> CompileError {
    CompileError {
        pass: "terminal",
        id: id.into(),
        message,
        span,
        file: None,
        related: Box::new([]),
    }
}

#[path = "terminal_lengths.rs"]
mod lengths;
use lengths::non_cells;

fn expr_words(value: &Expr, accepts: &impl Fn(&str) -> bool) -> bool {
    match value {
        // `none` clears each expanded longhand (`shorthands::component`).
        Expr::None(_) => true,
        Expr::Str(s, _) => accepts(s.trim()),
        Expr::Ternary(cond, yes, no, _) => match contract_syntax::class::eval_const_bool(cond) {
            Some(true) => expr_words(yes, accepts),
            Some(false) => expr_words(no, accepts),
            None => expr_words(yes, accepts) && expr_words(no, accepts),
        },
        Expr::Match {
            some: yes,
            none: no,
            ..
        } => expr_words(yes, accepts) && expr_words(no, accepts),
        Expr::Let { body, .. } | Expr::Typed(body, _, _) => expr_words(body, accepts),
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Layer<'a> {
    media: Option<&'a str>,
    state: Option<&'a str>,
}

/// Separate `@media` and state qualifiers from an attribute name.
/// Keep `:active` and `:focus-visible outline` qualified so `attr_valued` /
/// `style_values` routes them to their state targets; other state qualifiers
/// and `@media` rows check the underlying row.
fn split_attr(name: &str) -> (Layer<'_>, &str, &str) {
    let (media, row_name) = match contract_syntax::media::media_of(name) {
        Some((q, r)) => (Some(q), r),
        None => (None, name),
    };
    let state = contract_syntax::state::state_of(row_name).map(|(s, _)| s);
    let lookup = contract_lower::states::row_name(row_name);
    (Layer { media, state }, row_name, lookup)
}

/// Whether `value` is guaranteed to evaluate to a non-`none` value at runtime.
/// Fails closed on `none`, any reachable `none` branch, and non-literal
/// expressions (identifiers, member reads, calls) that may yield `Option::None`
/// and leave an earlier style binding active (`runner/src/instance/bound.rs`).
pub(crate) fn always_present(value: &Expr) -> bool {
    match value {
        Expr::Number(..) | Expr::Str(..) | Expr::Template(..) | Expr::Bool(..) | Expr::Some(..) => {
            true
        }
        Expr::Ternary(cond, yes, no, _) => match contract_syntax::class::eval_const_bool(cond) {
            Some(true) => always_present(yes),
            Some(false) => always_present(no),
            None => always_present(yes) && always_present(no),
        },
        Expr::Match {
            subject,
            some,
            none,
            ..
        } => match subject.as_ref() {
            Expr::None(_) => always_present(none),
            Expr::Some(..) => always_present(some),
            _ => always_present(some) && always_present(none),
        },
        Expr::Let { body, .. } | Expr::Typed(body, _, _) => always_present(body),
        _ => false,
    }
}

fn normalize_row(id: StyleId) -> StyleId {
    match id {
        StyleId::AnchorTop => StyleId::Top,
        StyleId::AnchorBottom => StyleId::Bottom,
        other => other,
    }
}

/// Every kernel style row `a` writes in its layer, normalizing `AnchorTop`/`AnchorBottom`
/// onto `Top`/`Bottom` to match lowering's cascade deduplication.
fn written_rows(a: &contract_syntax::Attr, lookup: &str) -> Vec<StyleId> {
    let unwrapped = contract_syntax::Attr {
        name: lookup.to_owned(),
        ..a.clone()
    };
    contract_lower::tags::rows(&unwrapped)
        .into_iter()
        .map(normalize_row)
        .collect()
}

/// Expand a style attribute (`Styles`, `Flex`, or `Shorthand`) into per-row
/// `(StyleId, Expr, exempt)` tuples using lowering's shorthand splitter
/// (`style_values`), falling back to the raw attribute expression when splitting errs.
fn expand_style_rows(
    a: &contract_syntax::Attr,
    lookup: &str,
) -> Option<Vec<(StyleId, Expr, bool)>> {
    let target = attr_valued(lookup, &a.value)?;
    if !matches!(
        target,
        AttrTarget::Styles(_) | AttrTarget::Flex | AttrTarget::Shorthand
    ) {
        return None;
    }
    if let Ok(pairs) = contract_lower::style_values(lookup, &a.value) {
        if !pairs.is_empty() {
            // Keep `:focus-visible outline = "none"` / `"unset"` admitted, matching bare `outline`.
            let outline_admitted = lookup == ":focus-visible outline"
                && pairs
                    .iter()
                    .find(|(row, _)| *row == StyleId::OutlineStyle)
                    .is_some_and(|(_, v)| {
                        expr_words(v, &|s| {
                            s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("unset")
                        })
                    });
            return Some(
                pairs
                    .into_iter()
                    .map(|(row, expr)| {
                        let row = normalize_row(row);
                        // Plain `text-decoration="underline"` (or `"line-through"`, `"none"`,
                        // `"unset"`) expands style/color/thickness to their CSS initial defaults,
                        // which the terminal honours; refuse any explicit non-default value.
                        let exempt = outline_admitted
                            || (matches!(target, AttrTarget::Shorthand)
                                && lookup == "text-decoration"
                                && match row {
                                    StyleId::TextDecorationStyle => expr_words(&expr, &|s| {
                                        s.eq_ignore_ascii_case("solid")
                                            || s.eq_ignore_ascii_case("unset")
                                    }),
                                    StyleId::TextDecorationColor => expr_words(&expr, &|s| {
                                        s.eq_ignore_ascii_case("currentcolor")
                                            || s.eq_ignore_ascii_case("unset")
                                    }),
                                    StyleId::TextDecorationThickness => expr_words(&expr, &|s| {
                                        s.eq_ignore_ascii_case("auto")
                                            || s.eq_ignore_ascii_case("unset")
                                    }),
                                    _ => false,
                                });
                        (row, expr, exempt)
                    })
                    .collect(),
            );
        }
    }
    if matches!(target, AttrTarget::Shorthand) {
        return None;
    }
    Some(
        written_rows(a, lookup)
            .into_iter()
            .map(|r| (r, a.value.clone(), false))
            .collect(),
    )
}

/// Style attributes across reachable arms of a conditional `class=` that
/// lowering's `class::by_row` splits into longhands before `own` exact-name
/// suppression (`contract/lower/src/class.rs:240`).
pub(crate) fn split_names<'a>(
    folded: &Expr,
    styles: &[&'a contract_syntax::StyleDecl],
) -> HashSet<&'a str> {
    if !matches!(folded, Expr::Ternary(..)) {
        return HashSet::new();
    }
    let all: Vec<(Layer<'a>, &'a str, Vec<StyleId>)> = styles
        .iter()
        .flat_map(|s| &s.attrs)
        .map(|a| {
            let (layer, _, lookup) = split_attr(&a.name);
            (layer, a.name.as_str(), written_rows(a, lookup))
        })
        .collect();
    all.iter()
        .filter(|(layer, name, rows)| {
            all.iter().any(|(o_layer, o_name, o_rows)| {
                o_name != name && o_layer == layer && o_rows.iter().any(|id| rows.contains(id))
            })
        })
        .map(|(_, name, _)| *name)
        .collect()
}

/// What of an element's rows never shows, so is not judged: the parts of the
/// runner-known states it cannot enter ([`contract_lower::states::may_hold`]),
/// and the rows a state that always holds writes over in the layers it folds
/// over ([`contract_lower::states::always_holds`]: `disabled ? D : (checked ?
/// C : B)`).
#[derive(Clone)]
struct Unseen<'a> {
    states: Vec<&'static str>,
    rows: HashSet<(Layer<'a>, StyleId)>,
}

impl<'a> Unseen<'a> {
    /// `attrs` are the element's own; `applied` its own and those of the
    /// style one arm of its `class=` applies.
    fn new(attrs: &[contract_syntax::Attr], applied: &[&[contract_syntax::Attr]]) -> Self {
        let states = ["checked", "disabled"]
            .into_iter()
            .filter(|state| !contract_lower::states::may_hold(state, attrs))
            .collect();
        let mut rows = HashSet::new();
        for state in ["checked", "disabled"]
            .into_iter()
            .filter(|state| contract_lower::states::always_holds(state, attrs))
        {
            let beneath: &[Layer<'static>] = match state {
                "disabled" => &[
                    Layer {
                        media: None,
                        state: None,
                    },
                    Layer {
                        media: None,
                        state: Some("checked"),
                    },
                ],
                _ => &[Layer {
                    media: None,
                    state: None,
                }],
            };
            let target_layer = Layer {
                media: None,
                state: Some(state),
            };
            for a in applied.iter().flat_map(|attrs| attrs.iter()) {
                let (layer, _, lookup) = split_attr(&a.name);
                if layer != target_layer {
                    continue;
                }
                let Some(pairs) = expand_style_rows(a, lookup) else {
                    continue;
                };
                for (row, value, _) in pairs {
                    if always_present(&value) {
                        rows.extend(beneath.iter().map(|&layer| (layer, row)));
                    }
                }
            }
        }
        Self { states, rows }
    }

    fn meet(self, other: &Self) -> Self {
        debug_assert_eq!(self.states, other.states);
        Self {
            rows: self.rows.intersection(&other.rows).copied().collect(),
            ..self
        }
    }

    fn hides(&self, layer: Layer<'_>) -> bool {
        layer.media.is_none() && layer.state.is_some_and(|s| self.states.contains(&s))
    }

    fn hides_row(&self, layer: Layer<'a>, row: StyleId) -> bool {
        self.rows.contains(&(layer, row))
    }
}

/// Check the rows of `attrs` that survive later overrides within `attrs`, exact
/// attribute-name suppression (`overridden_names`, matching `class.rs:173`),
/// row-split longhand suppression (`split_names`/`own_single_rows`), guaranteed
/// non-`none` row overrides in `overridden`, and `unseen` state pruning.
#[allow(clippy::too_many_arguments)]
fn check_attrs<'a>(
    tag: &str,
    attrs: &'a [contract_syntax::Attr],
    overridden: &HashSet<(Layer<'a>, StyleId)>,
    overridden_names: &HashSet<&'a str>,
    split: &HashSet<&'a str>,
    own_single_rows: &HashSet<(Layer<'a>, StyleId)>,
    unseen: &Unseen<'a>,
    errors: &mut Vec<CompileError>,
) {
    // Walk backwards so later guaranteed-present declarations in the same layer override earlier ones.
    let mut covered = overridden.clone();
    let mut surviving: Vec<Option<Vec<(StyleId, Expr, bool)>>> = vec![None; attrs.len()];
    for (idx, a) in attrs.iter().enumerate().rev() {
        let is_split = split.contains(a.name.as_str());
        if !is_split && overridden_names.contains(a.name.as_str()) {
            continue;
        }
        let (layer, _, lookup) = split_attr(&a.name);
        if unseen.hides(layer) {
            continue;
        }
        if let Some(pairs) = expand_style_rows(a, lookup) {
            let kept: Vec<(StyleId, Expr, bool)> = pairs
                .iter()
                .filter(|(row, _, _)| {
                    !covered.contains(&(layer, *row))
                        && !unseen.hides_row(layer, *row)
                        && !(is_split && own_single_rows.contains(&(layer, *row)))
                })
                .cloned()
                .collect();
            for (row, value, _) in &pairs {
                if always_present(value) {
                    covered.insert((layer, *row));
                }
            }
            surviving[idx] = Some(kept);
        }
    }

    for (a, kept) in attrs.iter().zip(surviving) {
        if !split.contains(a.name.as_str()) && overridden_names.contains(a.name.as_str()) {
            continue;
        }
        let (layer, row_name, _) = split_attr(&a.name);
        if unseen.hides(layer) {
            continue;
        }
        if matches!(a.name.as_str(), "compositionstart" | "compositionend") {
            let msg = format!(
                "`{}` on `{tag}`: a terminal receives finished text with no IME composition",
                a.name
            );
            errors.push(refusal("terminal-refused", msg, a.span));
            continue;
        }
        let Some(rows) = kept else {
            continue;
        };
        for (row, value, exempt) in rows {
            if exempt {
                continue;
            }
            let mut inner = &value;
            while let Expr::Typed(v, _, _) = inner {
                inner = v;
            }
            if matches!(
                row,
                StyleId::Top | StyleId::Right | StyleId::Bottom | StyleId::Left
            ) && matches!(inner, Expr::Str(v, _) if exact_kernel::position_try::anchor::names_anchor(v))
            {
                errors.push(refusal(
                    "terminal-anchor-inset",
                    "anchor() popover insets are not built for terminal entries".into(),
                    a.span,
                ));
                break;
            }
            match admission(row) {
                None => {
                    errors.push(refusal(
                        "terminal-refused",
                        format!(
                            "`{row_name}` on `{tag}`: a terminal entry cannot draw `{}` (LLP 1101 §4)",
                            row.name().replace('_', "-")
                        ),
                        a.span,
                    ));
                    break;
                }
                Some(Admission::Cell) => {
                    let mut bad = Vec::new();
                    non_cells(&value, row, &mut bad);
                    if let Some(first) = bad.first() {
                        errors.push(refusal(
                            "terminal-length",
                            format!(
                                "`{row_name}={first}` on `{tag}`: a terminal length is in cells — `Nch` (columns), `Nlh` (rows), a percentage, `auto` or 0; a number is pixels (LLP 1101 D3)",
                            ),
                            a.span,
                        ));
                        break;
                    }
                }
                Some(Admission::Admit | Admission::Quantize) => {}
            }
        }
    }
}

fn own_unseen<'a>(file: &'a File, own: &'a [contract_syntax::Attr]) -> Unseen<'a> {
    let mut arms: Vec<(Option<&str>, &[contract_syntax::Attr])> = Vec::new();
    for a in own.iter().filter(|a| a.name == "class") {
        let folded = contract_syntax::class::fold_expr(&a.value);
        let Ok(leaves) = contract_syntax::class::leaves(&folded) else {
            continue;
        };
        for leaf in leaves {
            let arm = match leaf {
                contract_syntax::class::ClassLeaf::Style(name, _) => file
                    .styles
                    .iter()
                    .find(|s| s.name == name)
                    .map(|s| (Some(s.name.as_str()), s.attrs.as_slice()))
                    .unwrap_or((None, &[][..])),
                contract_syntax::class::ClassLeaf::None(_) => (None, &[][..]),
            };
            if !arms.iter().any(|(name, _)| *name == arm.0) {
                arms.push(arm);
            }
        }
    }
    if arms.is_empty() {
        arms.push((None, &[]));
    }
    let per_arm: Vec<Unseen<'_>> = arms
        .iter()
        .map(|&(_, style)| Unseen::new(own, &[own, style]))
        .collect();
    per_arm[1..]
        .iter()
        .fold(per_arm[0].clone(), |acc, arm| acc.meet(arm))
}

/// Check rows that reachable `class=` style arms contribute to an element after
/// prop substitution, constant-boolean folding, exact attribute-name suppression
/// (`class.rs:173`), `class::by_row` shorthand splits, guaranteed non-`none`
/// shorthand override resolution, and `Unseen` state pruning.
fn classes<'a>(file: &'a File, own: &'a [contract_syntax::Attr], errors: &mut Vec<CompileError>) {
    // Base/media exact-name attributes suppress the class's same-named attribute
    // (`class.rs:173`), while state parts with a `none` arm fall back to the class
    // (`states::over`).
    let own_names: HashSet<&'a str> = own
        .iter()
        .filter(|o| split_attr(&o.name).0.state.is_none() || always_present(&o.value))
        .map(|o| o.name.as_str())
        .collect();
    let mut own_rows: HashSet<(Layer<'a>, StyleId)> = HashSet::new();
    let mut own_single_rows: HashSet<(Layer<'a>, StyleId)> = HashSet::new();
    for o in own {
        let (layer, _, lookup) = split_attr(&o.name);
        if let Some(pairs) = expand_style_rows(o, lookup) {
            if pairs.len() == 1 && (layer.state.is_none() || always_present(&pairs[0].1)) {
                own_single_rows.insert((layer, pairs[0].0));
            }
            for (row, value, _) in pairs {
                if always_present(&value) {
                    own_rows.insert((layer, row));
                }
            }
        }
    }
    for a in own.iter().filter(|a| a.name == "class") {
        if contract_syntax::class::leaves(&a.value).is_err() {
            continue;
        }
        let folded = contract_syntax::class::fold_expr(&a.value);
        let Ok(leaves) = contract_syntax::class::leaves(&folded) else {
            continue;
        };
        let mut seen: Vec<&str> = Vec::new();
        for leaf in leaves {
            if let contract_syntax::class::ClassLeaf::Style(name, _) = leaf {
                if !seen.contains(&name) {
                    seen.push(name);
                }
            }
        }
        let arm_styles: Vec<&contract_syntax::StyleDecl> = seen
            .iter()
            .flat_map(|name| file.styles.iter().filter(move |s| s.name == *name))
            .collect();
        let split = split_names(&folded, &arm_styles);
        for style in arm_styles {
            let unseen = Unseen::new(own, &[own, &style.attrs]);
            check_attrs(
                &format!("style {}", style.name),
                &style.attrs,
                &own_rows,
                &own_names,
                &split,
                &own_single_rows,
                &unseen,
                errors,
            );
        }
    }
}

/// Every refusal in a terminal entry, in source order.
pub(super) fn check(file: &File) -> Result<(), Vec<CompileError>> {
    let mut errors = Vec::new();
    let empty = HashSet::new();
    let empty_names = HashSet::new();
    let folder = contract_lower::TemplateFolder::new(file);
    contract_lower::with_lint_scope(file, || {
        let mut check_view = |view: &[Node]| {
            for n in Node::walk(view) {
                let Node::Element {
                    tag, attrs, span, ..
                } = n
                else {
                    continue;
                };
                if let Some(why) = refused_tag(tag) {
                    errors.push(refusal(
                        "terminal-tag",
                        format!("`{tag}` in a terminal entry: {why}"),
                        *span,
                    ));
                }
                let folded = folder.fold_attrs(attrs);
                let attrs = folded.as_ref();
                let unseen = own_unseen(file, attrs);
                check_attrs(
                    tag,
                    attrs,
                    &empty,
                    &empty_names,
                    &empty_names,
                    &empty,
                    &unseen,
                    &mut errors,
                );
                classes(file, attrs, &mut errors);
            }
        };
        match contract_syntax::inline::expand(file) {
            Ok(expanded) => {
                check_view(&expanded.root.view);
                let used: HashSet<&str> = expanded
                    .instances
                    .iter()
                    .map(|i| i.component.as_str())
                    .collect();
                for c in &file.components {
                    if !used.contains(c.name.as_str()) {
                        check_view(&c.view);
                    }
                }
            }
            Err(_) => {
                for c in &file.components {
                    check_view(&c.view);
                }
            }
        }
    });
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CompileError::distinct(errors, usize::MAX))
    }
}

#[cfg(test)]
#[path = "terminal_length_tests.rs"]
mod length_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(src: &str) -> Vec<String> {
        let file = contract_syntax::parse(src).expect("parses");
        check(&file)
            .err()
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.id)
            .collect()
    }

    #[test]
    fn cells_pass_and_pixels_shadows_and_canvases_are_refused() {
        let ok = "component A\n  view\n    column padding=\"0 1ch\" gap=\"1lh\" width=\"50%\" min-height=0 color=\"#fff\" font-weight=700\n      text \"hi\" margin-left=\"auto\"\n";
        // The base scale's names are cells in the terminal's column (stage 11 B2).
        assert_eq!(ids("component A\n  view\n    column padding=\"space.lg\" gap=\"space.sm\"\n      text \"hi\"\n"), Vec::<String>::new());
        assert_eq!(ids(ok), Vec::<String>::new());
        let bad = "component A\n  view\n    column padding=16 box-shadow=\"0 1px #000\"\n      text \"hi\" font-size=20 margin=\"1lh 2px\"\n      canvas width=\"1ch\"\n";
        assert_eq!(
            ids(bad),
            [
                "terminal-length",
                "terminal-refused",
                "terminal-refused",
                "terminal-length",
                "terminal-tag"
            ]
        );
    }

    #[test]
    fn the_document_scroll_by_is_refused_and_a_named_one_compiles() {
        let document =
            "component A\n  action go\n    scrollBy(0, 16)\n  view\n    button \"Go\" press=go\n";
        let err = crate::compile_terminal(document).unwrap_err();
        assert_eq!(err.id, "lower-scroll-by-host", "{err}");
        let named = "component A\n  action go\n    scrollBy(\"page\", 0, 16)\n  view\n    scroll id=\"page\" height=\"10lh\"\n      button \"Go\" press=go\n";
        crate::compile_terminal(named).expect("a named scroller's scrollBy");
    }

    #[test]
    fn every_admitted_row_names_a_schema_row() {
        assert!(column().len() >= 70, "the schema's terminal column is read");
        for name in column().keys() {
            assert!(StyleId::from_name(name).is_some(), "{name}");
        }
        assert_eq!(admission(StyleId::PaddingTop), Some(Admission::Cell));
        assert_eq!(admission(StyleId::BoxShadow), None);
    }

    #[test]
    fn anchor_inset_continues_checking_remaining_attributes() {
        assert_eq!(
            ids("component A\n  view\n    column\n      column popover=\"auto\" height=30 top=\"anchor(bottom)\"\n"),
            ["terminal-length", "terminal-anchor-inset"]
        );
        assert_eq!(
            ids("component A\n  view\n    column\n      column popover=\"auto\" top=\"anchor(bottom)\" height=30\n"),
            ["terminal-anchor-inset", "terminal-length"]
        );
        assert_eq!(
            ids("component A\n  view\n    column\n      column popover=\"auto\" left=\"1ch\" right=\"1ch\" top=\"anchor(bottom)\"\n"),
            ["terminal-anchor-inset"]
        );
    }

    #[test]
    fn constant_template_anchor_insets_and_lengths_hit_terminal_admission() {
        assert_eq!(
            ids("component A\n  view\n    column\n      column popover=\"auto\" height=`30px` top=`anchor(bottom)`\n"),
            ["terminal-length", "terminal-anchor-inset"]
        );
        assert_eq!(
            ids("fn edge(): string = \"bottom\"\ncomponent A\n  view\n    column\n      column popover=\"auto\" left=\"1ch\" right=\"1ch\" top=`anchor(${edge()})`\n"),
            ["terminal-anchor-inset"]
        );
        assert_eq!(
            ids("component A\n  view\n    column\n      column popover=\"auto\" left=\"1ch\" right=\"1ch\" top=`anchor(bottom)` inset=\"1lh\"\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn composition_events_are_refused_by_name() {
        let src = "component A\n  action a(v: string)\n    let x = v\n  view\n    column\n      input value=\"\" compositionstart=a compositionend=a\n      textarea value=\"\" compositionstart=a compositionend=a\n";
        let errs = check(&contract_syntax::parse(src).unwrap()).unwrap_err();
        let names = ["compositionstart", "compositionend"].into_iter().cycle();
        assert_eq!(errs.len(), 4);
        for (e, n) in errs.iter().zip(names) {
            assert!(e.id == "terminal-refused" && e.message.contains(n), "{e}");
        }
    }

    #[test]
    fn control_size_on_select_and_input_is_refused_by_name() {
        let src = "style Compact\n  -exact-control-size = \"small\"\nstyle MediaCompact\n  @media (min-width: 600px)\n    -exact-control-size = \"small\"\ncomponent A\n  state dense = true\n  view\n    column\n      select -exact-control-size=\"small\"\n        option \"One\"\n      input value=\"\" -exact-control-size=\"small\"\n      input value=\"\"\n        @media (min-width: 600px)\n          -exact-control-size = \"small\"\n      select\n        @media (min-width: 600px)\n          -exact-control-size = \"small\"\n        option \"One\"\n      input value=\"\" class=Compact\n      select class=(dense ? MediaCompact : none)\n        option \"One\"\n";
        let errs = check(&contract_syntax::parse(src).unwrap()).unwrap_err();
        assert_eq!(errs.len(), 6, "{errs:?}");
        for e in &errs {
            assert!(
                e.id == "terminal-refused" && e.message.contains("-exact-control-size"),
                "{e}"
            );
        }
        // Full `compile_terminal` refuses `@media` and `class=` spellings too.
        for case in [
            "component A\n  view\n    input value=\"\"\n      @media (min-width: 600px)\n        -exact-control-size = \"small\"\n",
            "style Compact\n  -exact-control-size = \"small\"\ncomponent A\n  view\n    input value=\"\" class=Compact\n",
            "style Compact\n  -exact-control-size = \"small\"\ncomponent A\n  view\n    select class=Compact\n      option \"One\"\n",
        ] {
            let err = crate::compile_terminal(case).unwrap_err();
            assert!(
                err.id == "terminal-refused" && err.message.contains("-exact-control-size"),
                "{err}"
            );
        }
    }

    #[test]
    fn unreachable_class_arms_and_overridden_shorthands_do_not_block_terminal_builds() {
        // Constant-folded unreachable `class=` arm and element shorthand overriding a class longhand.
        let ok = "\
style Desktop
  -exact-control-size = \"small\"
style PadTop
  padding-top = \"8px\"
style SplitPad
  padding = \"8px 1ch\"
style MediaPad
  @media (min-width: 600px)
    padding-top = \"8px\"
style FlexPx
  flex-basis = \"8px\"
component A
  view
    column
      input value=\"\" class=(false ? Desktop : none)
      column class=PadTop padding=\"1ch\"
        text \"hi\"
      column class=SplitPad padding-top=\"1ch\" padding-bottom=\"1ch\"
        text \"hi\"
      column class=MediaPad
        @media (min-width: 600px)
          padding = \"1ch\"
        text \"hi\"
      column class=FlexPx flex=1
        text \"hi\"
      column padding=(false ? \"8px\" : \"1ch\")
        text \"hi\"
";
        assert_eq!(ids(ok), Vec::<String>::new());
        crate::compile_terminal(ok).expect("unreachable/overridden terminal rows compile");

        // Partially overridden shorthand still refuses surviving pixel side.
        let partial = "\
style SplitPad
  padding = \"8px 1ch\"
component A
  view
    column class=SplitPad padding-top=\"1ch\"
      text \"hi\"
";
        assert_eq!(ids(partial), ["terminal-length"]);

        // Base `padding="1ch"` does not override `@media` `padding-top="8px"`.
        let media_survives = "\
style MediaPad
  @media (min-width: 600px)
    padding-top = \"8px\"
component A
  view
    column class=MediaPad padding=\"1ch\"
      text \"hi\"
";
        assert_eq!(ids(media_survives), ["terminal-length"]);
    }

    #[test]
    fn flex_shorthand_basis_and_conditional_none_overrides_are_validated() {
        // `flex` shorthand expands into its longhands and refuses a pixel basis even
        // when overriding an earlier `flex-basis`.
        let bad_flex = "\
component A
  view
    column flex-basis=\"8px\" flex=\"1 1 32px\"
      text \"hi\"
";
        assert_eq!(ids(bad_flex), ["terminal-length"]);
        assert_eq!(
            crate::compile_terminal(bad_flex).unwrap_err().id,
            "terminal-length"
        );

        let good_flex = "\
component A
  view
    column
      column flex-basis=\"8px\" flex=\"1 1 10ch\"
        text \"hi\"
      column flex=\"1 1 32px\" flex-basis=\"10ch\"
        text \"hi\"
";
        assert_eq!(ids(good_flex), Vec::<String>::new());
        crate::compile_terminal(good_flex).expect("cell flex-basis overrides pixel basis");

        // An overriding shorthand that can evaluate to `none` leaves the earlier refused
        // row active at runtime (`emit_layered_styles`), so terminal validation refuses it.
        for (case, expected) in [
            (
                "component A\n  state c = false\n  view\n    column padding-top=\"8px\" padding=(c ? \"1ch\" : none)\n      text \"hi\"\n",
                "terminal-length",
            ),
            (
                "style Bad\n  padding-top = \"8px\"\ncomponent A\n  state c = false\n  view\n    column class=Bad padding=(c ? \"1ch\" : none)\n      text \"hi\"\n",
                "terminal-length",
            ),
            (
                "style Bad\n  flex-basis = \"8px\"\ncomponent A\n  state c = false\n  view\n    column class=Bad flex=(c ? 1 : none)\n      text \"hi\"\n",
                "terminal-length",
            ),
            (
                "component A\n  state c = false\n  view\n    column\n      view popover=\"auto\" position=\"fixed\" top=\"anchor(bottom)\" inset=(c ? \"1lh\" : none)\n        text \"hi\"\n",
                "terminal-anchor-inset",
            ),
            (
                "component A\n  state c = false\n  view\n    column flex=\"1 1 32px\" flex-basis=(c ? \"10ch\" : none)\n      text \"hi\"\n",
                "terminal-length",
            ),
            (
                "style Bad\n  padding-top = \"8px\"\ncomponent A\n  state opt = (false ? \"1ch\" : none)\n  view\n    column class=Bad padding=opt\n      text \"hi\"\n",
                "terminal-length",
            ),
            (
                "component A\n  view\n    column font-size=\"12px\" font=\"12px sans-serif\"\n      text \"hi\"\n",
                "terminal-refused",
            ),
        ] {
            assert_eq!(ids(case), [expected], "{case}");
            assert_eq!(crate::compile_terminal(case).unwrap_err().id, expected, "{case}");
        }

        // Exact attribute-name override drops the style row in lowering (`class.rs:173`),
        // and a constant-folded non-`none` shorthand override suppresses the class row.
        let exact_and_const = "\
style Bad
  padding-top = \"8px\"
component A
  state c = false
  view
    column
      column class=Bad padding-top=(c ? \"1ch\" : none)
        text \"hi\"
      column class=Bad padding=(true ? \"1ch\" : none)
        text \"hi\"
";
        assert_eq!(ids(exact_and_const), Vec::<String>::new());
        crate::compile_terminal(exact_and_const)
            .expect("exact-name and constant non-none overrides compile");
    }

    #[test]
    fn prop_substituted_classes_unitless_flex_basis_and_split_shorthands() {
        // Component prop substitution makes `Compact` unreachable in `Field(dense=false)`.
        let prop_false = "\
style Compact
  -exact-control-size = \"small\"
component App
  view
    column
      Field(dense=false)
      DerivedField(dense=false)
      OuterField(dense=false)
component Field
  props
    dense: bool
  view
    input value=\"\" class=(dense ? Compact : none)
component DerivedField
  props
    dense: bool
  derive isDense = dense && dense
  view
    input value=\"\" class=(isDense ? Compact : none)
component OuterField
  props
    dense: bool
  view
    Field(dense=dense)
";
        assert_eq!(ids(prop_false), Vec::<String>::new());
        crate::compile_terminal(prop_false).expect("unreachable prop-substituted class compiles");

        for bad in [
            "\
style Compact
  -exact-control-size = \"small\"
component App
  view
    Field(dense=true)
component Field
  props
    dense: bool
  view
    input value=\"\" class=(dense ? Compact : none)
",
            "\
style Compact
  -exact-control-size = \"small\"
component App
  state flag = false
  view
    Field(dense=flag)
component Field
  props
    dense: bool
  view
    input value=\"\" class=(dense ? Compact : none)
",
        ] {
            assert_eq!(ids(bad), ["terminal-refused"], "{bad}");
            assert_eq!(
                crate::compile_terminal(bad).unwrap_err().id,
                "terminal-refused",
                "{bad}"
            );
        }

        // Unitless zero flex-basis in `flex` shorthand stays unitless zero (`0`), not `0px`.
        let unitless_zero = "\
component App
  view
    column
      column flex=\"1 1 0\"
        text \"hi\"
      column flex=\"0 0 0\"
        text \"hi\"
      column flex-basis=\"8px\" flex=\"1 1 0\"
        text \"hi\"
";
        assert_eq!(ids(unitless_zero), Vec::<String>::new());
        crate::compile_terminal(unitless_zero).expect("unitless zero flex-basis compiles");

        let px_zero = "component App\n  view\n    column flex=\"1 1 0px\"\n      text \"hi\"\n";
        assert_eq!(ids(px_zero), ["terminal-length"]);
        assert_eq!(
            crate::compile_terminal(px_zero).unwrap_err().id,
            "terminal-length"
        );

        // Conditional `class=` arms split by `class::by_row` are not suppressed by an
        // element shorthand that can evaluate to `none`.
        for split_case in [
            "\
style A
  padding = \"8px\"
style B
  padding-top = \"1ch\"
component App
  state cond = true
  state c = false
  view
    column class=(cond ? A : B) padding=(c ? \"1ch\" : none)
      text \"hi\"
",
            "\
style A
  padding = \"8px\"
  padding-top = \"1ch\"
component App
  state cond = true
  state c = false
  view
    column class=(cond ? A : none) padding=(c ? \"1ch\" : none)
      text \"hi\"
",
        ] {
            assert_eq!(ids(split_case), ["terminal-length"], "{split_case}");
            assert_eq!(
                crate::compile_terminal(split_case).unwrap_err().id,
                "terminal-length",
                "{split_case}"
            );
        }
    }

    #[test]
    fn state_part_outlines_decorations_and_style_blocks_obey_terminal_admission() {
        for (label, src) in [
            (
                "solid outline in :focus-visible",
                "component A\n  action go\n    let x = 0\n  view\n    column\n      view press=go role=\"button\" tabindex=0\n        :focus-visible\n          outline = \"2px solid #ff0000\"\n        text \"Go\"\n",
            ),
            (
                "outline-offset in :focus-visible",
                "component A\n  action go\n    let x = 0\n  view\n    column\n      view press=go role=\"button\" tabindex=0\n        :focus-visible\n          outline-offset = \"2px\"\n        text \"Go\"\n",
            ),
            (
                "text-decoration-style in :hover",
                "component A\n  action go\n    let x = 0\n  view\n    column\n      view press=go role=\"button\" tabindex=0\n        :hover\n          text-decoration-style = \"wavy\"\n        text \"Go\"\n",
            ),
            (
                "wavy/colored text-decoration shorthand in :checked",
                "component A\n  state on = false\n  action go\n    on = not on\n  view\n    column\n      view press=go role=\"option\" aria-selected=on\n        :checked\n          text-decoration = \"underline wavy #ff0000 2px\"\n        text \"Go\"\n",
            ),
            (
                "un-admitted row inside a style block applied via class=",
                "style Ring\n  :focus-visible\n    outline = \"2px solid #ff0000\"\n\ncomponent A\n  action go\n    let x = 0\n  view\n    column\n      view class=Ring press=go role=\"button\" tabindex=0\n        text \"Go\"\n",
            ),
            (
                "theme color token inside :focus-visible outline shorthand",
                "theme\n  ring = \"#ff0000\"\n\ncomponent A\n  action go\n    let x = 0\n  view\n    column\n      view press=go role=\"button\" tabindex=0\n        :focus-visible\n          outline = \"2px solid ring\"\n        text \"Go\"\n",
            ),
            (
                "theme length token inside :focus-visible outline shorthand",
                "theme\n  gap = \"2px\"\n\ncomponent A\n  action go\n    let x = 0\n  view\n    column\n      view press=go role=\"button\" tabindex=0\n        :focus-visible\n          outline = \"gap solid AccentColor\"\n        text \"Go\"\n",
            ),
            (
                "theme length token inside :hover text-decoration shorthand",
                "theme\n  gap = \"2px\"\n\ncomponent A\n  action go\n    let x = 0\n  view\n    column\n      view press=go role=\"button\" tabindex=0\n        :hover\n          text-decoration = \"underline gap\"\n        text \"Go\"\n",
            ),
            (
                "theme color token inside :hover text-decoration shorthand in a style block",
                "theme\n  ring = \"#ff0000\"\n\nstyle Under\n  :hover\n    text-decoration = \"underline ring\"\n\ncomponent A\n  action go\n    let x = 0\n  view\n    column\n      view class=Under press=go role=\"button\" tabindex=0\n        text \"Go\"\n",
            ),
            (
                "component param color token inside :focus-visible outline shorthand",
                "component A\n  params\n    ring: color = \"#ff0000\"\n  action go\n    let x = 0\n  view\n    column\n      view press=go role=\"button\" tabindex=0\n        :focus-visible\n          outline = \"2px solid param.ring\"\n        text \"Go\"\n",
            ),
            (
                "component param length token inside :hover text-decoration shorthand",
                "component A\n  params\n    gap: length = \"2px\"\n  action go\n    let x = 0\n  view\n    column\n      view press=go role=\"button\" tabindex=0\n        :hover\n          text-decoration = \"underline param.gap\"\n        text \"Go\"\n",
            ),
            (
                "bare outline=none does not override a class's :focus-visible solid outline",
                "style Ring\n  :focus-visible\n    outline = \"2px solid #ff0000\"\n\ncomponent A\n  action go\n    let x = 0\n  view\n    column\n      view class=Ring outline=\"none\" press=go role=\"button\" tabindex=0\n        text \"Go\"\n",
            ),
        ] {
            let err = crate::compile_terminal(src).unwrap_err();
            assert_eq!(err.id, "terminal-refused", "{label}: {err}");
        }

        // Un-overridden class `terminal-length` still fails, including in a conditional class arm.
        let unoverridden_len = "style Desktop\n  width = \"40px\"\n\nstyle Compact\n  width = \"12ch\"\n\ncomponent A\n  state wide = false\n  view\n    column class=(wide ? Desktop : Compact)\n      text \"Hi\"\n";
        let err = crate::compile_terminal(unoverridden_len).unwrap_err();
        assert_eq!(err.id, "terminal-length", "{err}");

        // `none` and `unset` outlines in `:focus-visible`, plain `text-decoration="underline"`
        // (and `text-decoration-line`), unused styles, and class rows overridden by the node
        // (including conditional classes and per-side shorthand overrides) stay admitted.
        let ok = "style Unused\n  width = \"40px\"\n  box-shadow = \"0 1px #000\"\n\nstyle Desktop\n  width = \"40px\"\n  padding-left = \"16px\"\n  margin = \"1lh 2px\"\n\nstyle Compact\n  width = \"10ch\"\n\nstyle Ring\n  :focus-visible\n    outline = \"2px solid #ff0000\"\n\nstyle Plain\n  :focus-visible\n    outline = \"none\"\n  :hover\n    text-decoration-line = \"underline\"\n\ncomponent A\n  state wide = false\n  action go\n    wide = not wide\n  view\n    column class=(wide ? Desktop : Compact) width=\"12ch\" padding=\"1ch\" margin-left=\"1ch\" margin-right=\"1ch\"\n      view class=Plain press=go role=\"button\" tabindex=0\n        text \"Go\"\n      view class=Ring press=go role=\"button\" tabindex=0\n        :focus-visible\n          outline = \"none\"\n        text \"Overridden\"\n      view press=go role=\"button\" tabindex=0\n        :focus-visible\n          outline = \"unset\"\n        :hover\n          text-decoration = \"underline\"\n        text \"Go2\"\n";
        crate::compile_terminal(ok).expect("admitted terminal state-part rows compile");

        // `compile_path_terminal` binds `app.forma` design tokens before terminal admission.
        let dir = std::env::temp_dir().join(format!(
            "exact-terminal-forma-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("app.json"), r#"{"forma":"app.forma"}"#).unwrap();
        std::fs::write(
            dir.join("app.forma"),
            "forma term\n\ntheme\n  ring = #ff0000\n  gap = 2px\n",
        )
        .unwrap();
        let entry = dir.join("terminal.contract");
        std::fs::write(
            &entry,
            "component A\n  action go\n    let x = 0\n  view\n    column\n      view press=go role=\"button\" tabindex=0\n        :focus-visible\n          outline = \"gap solid ring\"\n        text \"Go\"\n",
        )
        .unwrap();
        let errs = crate::compile_path_terminal(&entry).unwrap_err();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            errs.iter().any(|e| e.id == "terminal-refused"),
            "expected terminal-refused with app.forma tokens, got: {errs:?}"
        );
    }

    #[test]
    fn conditional_none_arms_on_terminal_shorthands_admit_clears_and_refuse_non_defaults() {
        let ok = r#"style Under
  text-decoration = "underline"

style Plain
  font-weight = 400

component A
  state on = false
  state alt = false
  action flip
    on = not on
  view
    column
      text "Hi" text-decoration=(on ? "underline" : none)
      text "Lo" text-decoration=(on ? none : "underline")
      text "Cls" class=(on ? Under : Plain)
      view press=flip role="option" aria-selected=on
        :checked
          text-decoration = (alt ? "underline" : none)
        :disabled
          text-decoration = (alt ? none : "line-through")
        text "Item"
"#;
        crate::compile_terminal(ok).expect("none arms on admitted text-decoration shorthands");
        // Bare `none` passes terminal admission without `terminal-refused` (lowering owns its type).
        assert_eq!(
            ids("component A\n  view\n    column\n      text \"Clear\" text-decoration=none\n"),
            Vec::<String>::new()
        );

        for (label, src) in [
            (
                "wavy arm beside none",
                "component A\n  state on = false\n  view\n    column\n      text \"Hi\" text-decoration=(on ? \"underline wavy\" : none)\n",
            ),
            (
                "colored arm beside none",
                "component A\n  state on = false\n  view\n    column\n      text \"Hi\" text-decoration=(on ? none : \"underline #ff0000\")\n",
            ),
            (
                "thickness arm beside none in :checked",
                "component A\n  state on = false\n  state alt = false\n  action flip\n    on = not on\n  view\n    column\n      view press=flip role=\"option\" aria-selected=on\n        :checked\n          text-decoration = (alt ? \"underline 2px\" : none)\n        text \"Item\"\n",
            ),
        ] {
            let err = crate::compile_terminal(src).unwrap_err();
            assert_eq!(err.id, "terminal-refused", "{label}: {err}");
        }
    }

    #[test]
    fn a_state_part_that_never_holds_is_not_judged_and_a_bound_one_is() {
        let row = |attrs: &str, part: &str| {
            format!("style Red\n  {part}\n    text-decoration = \"underline red\"\n\ncomponent A\n  state on = false\n  action go\n    on = not on\n  view\n    column\n      view press=go role=\"option\" {attrs}\n        {part}\n          text-decoration = \"underline wavy\"\n        text \"Row\"\n      view class=Red press=go role=\"option\" {attrs}\n        text \"Styled\"\n")
        };
        // Unwritten (`lower-state-dead`) or written as a literal `false`, the state never holds.
        for (attrs, part) in [
            ("", ":checked"),
            ("aria-selected=false", ":checked"),
            ("aria-checked=\"false\"", ":checked"),
            ("aria-pressed=\"mixed\"", ":checked"),
            ("checked=false aria-selected=false", ":checked"),
            ("aria-selected=on", ":disabled"),
            ("disabled=false", ":disabled"),
        ] {
            assert_eq!(
                ids(&row(attrs, part)),
                Vec::<String>::new(),
                "{attrs} {part}"
            );
        }
        crate::compile_terminal(&row("aria-selected=false", ":checked"))
            .expect("an unselected option's `:checked` rows are never drawn");
        for (attrs, part) in [
            ("aria-selected=on", ":checked"),
            ("checked=false aria-selected=on", ":checked"),
            ("aria-pressed=\"true\"", ":checked"),
            ("disabled=on", ":disabled"),
        ] {
            assert_eq!(
                ids(&row(attrs, part)),
                ["terminal-refused", "terminal-refused"],
                "{attrs} {part}"
            );
        }
    }

    #[test]
    fn a_state_that_always_holds_hides_the_rows_it_writes_over() {
        let row = |class: &str, attrs: &str, own: &str| {
            let class = if class.is_empty() {
                String::new()
            } else {
                format!("class={class} ")
            };
            format!("style Off\n  :disabled\n    text-decoration = \"underline\"\n\nstyle Strike\n  :disabled\n    text-decoration = \"line-through\"\n\nstyle Pick\n  :checked\n    text-decoration = \"underline\"\n\nstyle Line\n  :disabled\n    text-decoration-line = \"underline\"\n\ncomponent A\n  state on = false\n  action go\n    on = not on\n  view\n    column\n      view {class}press=go role=\"checkbox\" {attrs}\n        {own}\n        text \"Row\"\n")
        };
        let wavy = "text-decoration-style = \"wavy\"";
        let wavy_checked = ":checked\n          text-decoration-style = \"wavy\"";
        let both = ":checked\n          text-decoration-style = \"wavy\"\n        :disabled\n          text-decoration = \"underline\"";
        let fallback = "text-decoration-style = \"wavy\"\n        :disabled\n          text-decoration = (on ? \"underline\" : none)";
        // `disabled ? D : (checked ? C : B)`: a literal `disabled=true` shows D's
        // longhands, never C's or B's; a literal checked shows C's over B's.
        for (class, attrs, own) in [
            ("", "aria-checked=true disabled=true", both),
            ("Off", "aria-checked=true disabled=true", wavy_checked),
            ("Off", "aria-checked=true disabled=true", wavy),
            ("Pick", "aria-checked=\"true\"", wavy),
            ("(true ? Pick : none)", "aria-selected=true", wavy),
            // Every arm writes over it.
            ("(on ? Off : Strike)", "disabled=true", wavy),
        ] {
            let src = row(class, attrs, own);
            assert_eq!(ids(&src), Vec::<String>::new(), "{class} {attrs} {own}");
            crate::compile_terminal(&src).expect("a row written over is never drawn");
        }
        for (class, attrs, own) in [
            // The state may not hold, so what it writes over shows.
            ("", "aria-checked=true disabled=on", both),
            ("Pick", "aria-checked=on", wavy),
            // A choice of class may apply none of its rows, or an arm that
            // writes over less.
            (
                "(on ? Off : none)",
                "aria-checked=true disabled=true",
                wavy_checked,
            ),
            ("(on ? Off : Line)", "disabled=true", wavy),
            // A `none` arm keeps what it falls back to; a longhand writes only itself.
            ("", "disabled=true", fallback),
            ("Line", "disabled=true", wavy),
        ] {
            let src = row(class, attrs, own);
            assert_eq!(ids(&src), ["terminal-refused"], "{class} {attrs} {own}");
        }
    }

    #[test]
    fn terminal_admission_follows_declaration_order_for_shorthand_resets() {
        // `text-decoration="underline"` resets color/style/thickness to CSS initial defaults,
        // so an earlier `text-decoration-color="red"` in the same part is overwritten.
        let reset = r#"style ResetInStyle
  :focus-visible
    text-decoration-color = "red"
    text-decoration = "underline"

component A
  action go
    let x = 0
  view
    column
      view press=go role="button" tabindex=0
        :focus-visible
          text-decoration-color = "red"
          text-decoration = "underline"
        text "Go"
      view class=ResetInStyle press=go role="button" tabindex=0
        text "Styled"
"#;
        crate::compile_terminal(reset)
            .expect("later shorthand resetting color to currentcolor compiles");

        // Reversing those declarations keeps `text-decoration-color="red"` surviving -> refused.
        for (label, src) in [
            (
                "element reversed",
                "component A\n  action go\n    let x = 0\n  view\n    column\n      view press=go role=\"button\" tabindex=0\n        :focus-visible\n          text-decoration = \"underline\"\n          text-decoration-color = \"red\"\n        text \"Go\"\n",
            ),
            (
                "style block reversed",
                "style BadOrder\n  :focus-visible\n    text-decoration = \"underline\"\n    text-decoration-color = \"red\"\n\ncomponent A\n  action go\n    let x = 0\n  view\n    column\n      view class=BadOrder press=go role=\"button\" tabindex=0\n        text \"Go\"\n",
            ),
            (
                "checked none arm falls back to earlier color",
                "component A\n  state on = true\n  state alt = false\n  action flip\n    on = not on\n  view\n    column\n      view press=flip role=\"option\" aria-selected=on text-decoration=\"underline\"\n        :checked\n          text-decoration-color = \"red\"\n          text-decoration = (alt ? \"underline\" : none)\n        text \"Row\"\n",
            ),
            (
                "element checked none arm falls back to class color",
                "style RedChecked\n  :checked\n    text-decoration-color = \"red\"\n\ncomponent A\n  state on = true\n  state alt = false\n  action flip\n    on = not on\n  view\n    column\n      view class=RedChecked press=flip role=\"option\" aria-selected=on text-decoration=\"underline\"\n        :checked\n          text-decoration = (alt ? \"underline\" : none)\n        text \"Row\"\n",
            ),
            (
                "element checked same-attr none arm falls back to class shorthand color",
                "style RedChecked\n  :checked\n    text-decoration = \"underline red\"\n\ncomponent A\n  state on = true\n  state alt = false\n  action flip\n    on = not on\n  view\n    column\n      view class=RedChecked press=flip role=\"option\" aria-selected=on text-decoration=\"underline\"\n        :checked\n          text-decoration = (alt ? \"underline\" : none)\n        text \"Row\"\n",
            ),
        ] {
            let err = crate::compile_terminal(src).unwrap_err();
            assert_eq!(err.id, "terminal-refused", "{label}: {err}");
        }
    }
}
