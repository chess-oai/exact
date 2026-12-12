//! `lower-web-unavailable-read` (@ref LLP 1123 D17): in an app that ships the web, a style row or
//! a custom property's declaration that reads through `var()`, with no fallback, a host name the
//! web leaves unavailable. A browser then drops the whole declaration, where a native host draws
//! it, so the warning names the fallback to write.

use super::vars::{expr_var_calls, parse_vars, VarCall, VarReach};
use crate::control_roles::Rows;
use crate::tags::{attr_valued, AttrTarget};
use crate::LowerError;
use contract_checking::View;
use contract_syntax::{media::base_attr, StyleDecl};
use exact_kernel::style::calc::{Family, SegmentRead};
use exact_kernel::style::env::{SegmentVar, Side};
use exact_kernel::style::targets::Target;
use std::collections::BTreeSet;

/// Warns once for each row and name it reads so, a class's row at the class.
pub(super) fn check(
    view: &View<'_>,
    styles: &[StyleDecl],
    reach: VarReach<'_>,
    out: &mut Vec<LowerError>,
) {
    if reach.reach & exact_plan::Plan::hatch_platform_bit("web") == 0
        || !crate::icons::shipped().iter().any(|t| t.name == "web")
    {
        return;
    }
    let mut seen = BTreeSet::new();
    for (node, ()) in view.walk_with((), |_, _| ()) {
        let Some((_, _, attrs)) = node.element() else {
            continue;
        };
        for row in Rows::of(attrs, styles).all().filter(|a| a.written) {
            let name = base_attr(&row.name);
            // Only a style's row is CSS: an `href` or a label that holds the text is not
            let style = matches!(
                attr_valued(name, &row.value),
                Some(AttrTarget::Styles(_) | AttrTarget::Flex | AttrTarget::Shorthand)
            );
            if !style {
                continue;
            }
            let mut calls = Vec::new();
            expr_var_calls(&row.value, reach, &mut calls);
            let mut bare = Vec::new();
            for call in &calls {
                unanswered(call, &mut bare);
            }
            for read in bare {
                let at = (row.span.source_id, row.span.line, row.span.col);
                if !seen.insert((at, read.clone())) {
                    continue;
                }
                let Some(fallback) = fallback(&read) else {
                    continue;
                };
                out.push(LowerError {
                    id: "lower-web-unavailable-read",
                    message: format!("`{name}` reads `var({read})` with no fallback, and the web leaves that name unavailable (LLP 1123 D17): a browser drops the whole declaration, so the box draws there as if `{name}` were unset. Give the read the value the web takes in its place. Write `var({read}, {fallback})`"),
                    span: row.span,
                });
            }
        }
    }
}

/// The names `call` leaves a browser with no value for: its own where the web leaves it
/// unavailable and it has no fallback, else those of its fallback, which the browser reads in
/// its place. A name the web supplies, or an author's, whose value the walk does not follow,
/// names none.
fn unanswered(call: &VarCall, out: &mut Vec<String>) {
    if fallback(&call.name).is_none() {
        return;
    }
    match &call.fallback {
        None => out.push(call.name.clone()),
        Some(text) => parse_vars(text).iter().for_each(|c| unanswered(c, out)),
    }
}

/// The fallback to write for the host name `name` where the web leaves it unavailable (D17);
/// `None` for a name the web supplies, and for any other name. The web supplies a box's
/// physical safe-area insets, its docked keyboard's bottom inset and the bar's inline widths.
fn fallback(name: &str) -> Option<String> {
    // The one segment of a window with no fold is its viewport
    if let Some((field, ..)) = SegmentRead::named(name) {
        let whole = match field {
            SegmentVar::Width | SegmentVar::Right => "100vw",
            SegmentVar::Height | SegmentVar::Bottom => "100vh",
            SegmentVar::Top | SegmentVar::Left => "0px",
        };
        return Some(whole.into());
    }
    let (target, family, side) = Family::observed(name)?;
    let physical = match side {
        Side::Top => "top",
        Side::Bottom => "bottom",
        Side::Left | Side::Start => "left",
        Side::Right | Side::End => "right",
    };
    let logical = matches!(side, Side::Start | Side::End);
    Some(match family {
        Family::Bar => return None,
        Family::SafeArea if target == Target::Box && !logical => return None,
        Family::Keyboard if target == Target::Box && side == Side::Bottom => return None,
        Family::SafeArea | Family::SafeAreaCorners => {
            format!("var(--exact-safe-area-inset-{physical})")
        }
        Family::Keyboard | Family::KeyboardUndocked => "0px".into(),
        Family::LayoutMargins
        | Family::LayoutMarginsCorners
        | Family::ReadableContent
        | Family::ReadableContentCorners
        | Family::ReadableContentGuide
        | Family::SystemMinimum => "16px".into(),
    })
}
