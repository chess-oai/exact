//! `style-undrawn` (LLP 1159.000 D4): for each target the app ships, each
//! style row the app sets that the target's host does not draw there, from
//! the schema's `hosts` column (`vocab::style_hosts`). A lint: the app runs
//! and the node draws as if the row were unset. A `best-effort` entry says
//! nothing here; `contract vocab` prints it.

use crate::control_roles::Rows;
use crate::{vocab, LowerError};
use contract_checking::View;
use contract_syntax::{Expr, Span, StyleDecl};
use exact_kernel::StyleId;

/// One row a declaration sets where a host does not draw it.
struct Found<'t> {
    /// The row and the scope its entry has, with why: one line each.
    row: StyleId,
    on: Option<&'static str>,
    why: &'static str,
    /// The attribute as first written and every distinct declaration span that sets it.
    name: String,
    spans: Vec<Span>,
    targets: Vec<&'t crate::icons::Target>,
}

/// The host whose column judges a target: tvOS runs iOS's presenter. A
/// target with no column (the web, which is the oracle; the terminal, which
/// has its own; watchOS, whose presenter the column was not read for) is
/// not judged.
fn column(target: &str) -> Option<&'static str> {
    Some(match target {
        "ios" | "tvos" => "ios",
        "macos" => "macos",
        "linux" => "linux",
        "windows" => "windows",
        "android" => "android",
        _ => return None,
    })
}

/// Whether a value may set the row: anything but a literal `none`, `normal`
/// or the row's default.
fn sets(row: StyleId, value: &Expr) -> bool {
    match value {
        Expr::None(_) => false,
        Expr::Str(v, _) => {
            let v = v.trim();
            !(v.eq_ignore_ascii_case("none")
                || v.eq_ignore_ascii_case("normal")
                || vocab::default(row).is_some_and(|d| d.eq_ignore_ascii_case(v)))
        }
        _ => true,
    }
}

/// Every undrawn row, once a row, scope and reason, naming each target.
pub(crate) fn undrawn(
    view: &View<'_>,
    styles: &[StyleDecl],
    constants: &crate::keyframes::Context<'_>,
    out: &mut Vec<LowerError>,
) {
    let targets = crate::icons::shipped();
    if !targets.iter().any(|t| column(&t.name).is_some()) {
        return;
    }
    let mut found: Vec<Found> = Vec::new();
    for (node, scope, in_svg) in view.scoped_with(false, |node, _, in_svg, _| {
        match node.element().map(|(tag, _, _)| tag) {
            Some("svg") => true,
            Some("foreignObject") => false,
            _ => *in_svg,
        }
    }) {
        if let Some((tag, _, attrs)) = node.element() {
            // The `svg` element and `foreignObject` itself are SVG elements;
            // boxes inside `foreignObject` are boxes again.
            let here = in_svg || tag == "svg" || tag == "foreignObject";
            let scope_name = if here { "svg" } else { "box" };
            let mut folded = std::borrow::Cow::Borrowed(attrs);
            let ctx = constants.with_borrowed_scope(&scope);
            crate::values::fold_attr_templates(&mut folded, &|e, string_only| {
                ctx.template_constant(e, string_only)
            });
            let attrs = folded.as_ref();
            let node_rows = Rows::of(attrs, styles);
            for a in node_rows.all().filter(|a| a.written) {
                for row in crate::tags::rows(a)
                    .into_iter()
                    .filter(|row| sets(*row, &a.value))
                {
                    if matches!(row, StyleId::AnchorTop | StyleId::AnchorBottom)
                        && !crate::anchor_inset::is_winning_side(attrs, a)
                    {
                        continue;
                    }
                    for entry in vocab::style_hosts(row) {
                        if !entry.none || entry.on.is_some_and(|on| on != scope_name) {
                            continue;
                        }
                        for target in targets
                            .iter()
                            .filter(|t| column(&t.name) == Some(entry.host))
                        {
                            match found
                                .iter_mut()
                                .find(|f| f.row == row && f.on == entry.on && f.why == entry.why)
                            {
                                Some(f) => {
                                    if !f.targets.iter().any(|t| t.name == target.name) {
                                        f.targets.push(target);
                                    }
                                    if !f.spans.contains(&a.span) {
                                        f.spans.push(a.span);
                                    }
                                }
                                None => found.push(Found {
                                    row,
                                    on: entry.on,
                                    why: entry.why,
                                    name: a.name.clone(),
                                    spans: vec![a.span],
                                    targets: vec![target],
                                }),
                            }
                        }
                    }
                }
            }
        }
    }
    for f in found {
        let ships: Vec<String> = f.targets.iter().map(|t| t.described()).collect();
        let first = f.spans[0];
        let set = match f.spans.len() {
            1 => format!("set at line {}", first.line),
            n => format!("set {n} times, the first at line {}", first.line),
        };
        out.push(LowerError {
            id: "style-undrawn",
            message: format!(
                "`{}` is not drawn on {}: {}. The node draws there as if it were unset ({set}; LLP 1159.000). `contract vocab {}` says what each host does",
                f.name,
                ships.join(" and "),
                f.why,
                f.name
            ),
            span: first,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use contract_checking::Checking;

    #[test]
    fn undrawn_folds_constant_templates_for_unset_and_anchor_rows() {
        let dir =
            std::env::temp_dir().join(format!("exact-style-hosts-unit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("app.json"),
            r#"{"app":{"id":"dev.test.sh","name":"SH"},"host":{"ios":{}}}"#,
        )
        .unwrap();
        crate::icons::clear(Some(&dir));

        let run = |src: &str| {
            let file = contract_syntax::parse(src).unwrap();
            let checked = contract_types::check(&file, crate::tags::style).unwrap();
            let checking = Checking::new(&checked);
            let view = checking.expanded();
            let constants = crate::keyframes::Context::checked(&checked);
            let mut out = Vec::new();
            undrawn(&view, &checked.file.styles, &constants, &mut out);
            out
        };

        // Constant template folding resolves `${mode}` to "normal" (unset -> no warning) vs
        // "multiply" (undrawn on ios box -> one warning).
        let normal = "component App\n  view\n    column\n      Card(mode=\"normal\")\ncomponent Card\n  props\n    mode: string\n  view\n    box mix-blend-mode=`${mode}` width=20 height=20\n";
        assert!(
            run(normal).is_empty(),
            "folded normal template must not warn"
        );
        let mult = normal.replace("mode=\"normal\"", "mode=\"multiply\"");
        let warns = run(&mult);
        assert_eq!(warns.len(), 1, "{warns:?}");
        assert_eq!(warns[0].id, "style-undrawn");

        // Constant template anchor() inset folds to AnchorTop and respects `inset` override.
        let anchor_src = "component App\n  view\n    column\n      Card(side=\"bottom\")\ncomponent Card\n  props\n    side: string\n  view\n    column\n      column popover=\"auto\" left=14 right=14 top=`anchor(${side})`\n      column popover=\"auto\" left=14 right=14 top=`anchor(${side})` inset=10\n";
        let file = contract_syntax::parse(anchor_src).unwrap();
        let checked = contract_types::check(&file, crate::tags::style).unwrap();
        let checking = Checking::new(&checked);
        let view = checking.expanded();
        let constants = crate::keyframes::Context::checked(&checked);
        let mut winning = Vec::new();
        for (node, scope, _) in view.scoped_with((), |_, _, _, _| ()) {
            if let Some((_, _, attrs)) = node.element() {
                let mut folded = std::borrow::Cow::Borrowed(attrs);
                let ctx = constants.with_borrowed_scope(&scope);
                crate::values::fold_attr_templates(&mut folded, &|e, s| {
                    ctx.template_constant(e, s)
                });
                let attrs = folded.as_ref();
                for a in attrs {
                    if crate::tags::rows(a).contains(&StyleId::AnchorTop) {
                        winning.push(crate::anchor_inset::is_winning_side(attrs, a));
                    }
                }
            }
        }
        assert_eq!(winning, [true, false]);

        crate::icons::clear(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
