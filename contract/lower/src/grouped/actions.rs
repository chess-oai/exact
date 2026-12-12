//! A grouped row's actions and disclosures (LLP 1116.019 D6): what the
//! platform's list draws in the tint, and in its disclosure's grey.

use super::{accessory, hidden, over, s, symbol, with, LABEL, MARK, TERTIARY};
use contract_syntax::{Attr, BinOp, Expr, Node, Span};
use contract_types::{Scope, Ty};

/// Whether a row's shown parts are an action cell's: one text, a symbol
/// that is no accessory before it at most. A symbol an `if` shows (every
/// branch a symbol or nothing) is one before it at most too.
/// The sheet's word on whether a grouped `button` row is an action cell,
/// which the lowering sets as `groupedAction`, no author can write, and the
/// kernel takes over the shape it sees (`GroupedRow::action`): the sheet
/// sees every state of the source, a choice row's mark and an `if`'s two
/// branches, where the kernel sees the one that shows.
pub(crate) const ACTION_MARK: &str = "ua:grouped-action";

/// Static action classification for a grouped `button` row, or the dynamic
/// `aria-selected` expression to inspect once lowering knows its type.
pub(super) enum RowAction {
    Static(bool),
    WhenAbsent(Expr),
}

pub(super) fn classify(button: bool, action_shape: bool, attrs: &[Attr]) -> Option<RowAction> {
    if !button {
        return None;
    }
    if !action_shape {
        return Some(RowAction::Static(false));
    }
    match attrs
        .iter()
        .rev()
        .find(|a| a.name == "aria-selected")
        .map(|a| crate::controls::without_ascriptions(&a.value))
    {
        None | Some(Expr::None(_)) => Some(RowAction::Static(true)),
        Some(Expr::Bool(..) | Expr::Str(..) | Expr::Some(..)) => Some(RowAction::Static(false)),
        Some(expr) => Some(RowAction::WhenAbsent(expr.clone())),
    }
}

/// The mark for a `button` row, carrying either its static classification or
/// the dynamic `aria-selected` expression for [`resolve`].
pub(super) fn mark(action: Option<RowAction>, span: Span) -> Option<Attr> {
    let value = match action? {
        RowAction::Static(acting) => Expr::Bool(acting, span),
        RowAction::WhenAbsent(expr) => expr,
    };
    Some(Attr {
        name: ACTION_MARK.into(),
        value,
        span,
        written: crate::IMPLIED,
    })
}

/// Resolve the sheet's `ua:grouped-action` marker once `scope` is known.
/// For a dynamic `option<bool>` `aria-selected`, rewrites the sheet's
/// `color` row to select action ink iff `aria-selected == none` and returns
/// `Some(true)` so the kernel's live `!props.contains(AccessibilitySelected)`
/// check classifies the row.
pub(crate) fn resolve(
    lower: &crate::Lowerer<'_>,
    raw_attrs: &[Attr],
    own_attrs: &[Attr],
    sheet: &mut [Attr],
    scope: &Scope,
) -> Option<bool> {
    let attr = raw_attrs.iter().find(|a| a.name == ACTION_MARK)?;
    if let Expr::Bool(b, _) = attr.value {
        return Some(b);
    }
    let is_option_bool = matches!(
        crate::expr::probe_type(lower, &attr.value, scope),
        Ok(Ty::Option(inner)) if matches!(*inner, Ty::Bool | Ty::Unknown)
    );
    if !is_option_bool {
        return Some(false);
    }
    let span = attr.span;
    let absent = Expr::Binary(
        BinOp::Eq,
        attr.value.clone().into(),
        Expr::None(span).into(),
        span,
    );
    if let Some(color) = sheet.iter_mut().find(|a| a.name == "color") {
        let plain = Expr::Ternary(
            absent.into(),
            super::action_ink(span).into(),
            super::label_ink(span).into(),
            span,
        );
        color.value = super::row_tint(own_attrs, plain, span);
    }
    Some(true)
}

pub(super) fn action_cell(children: &[Node]) -> bool {
    let shown: Vec<&Node> = children.iter().filter(|c| !hidden(c)).collect();
    let text = |n: &Node| matches!(n, Node::Element { tag, .. } if tag == "text");
    match shown.as_slice() {
        [title] => text(title),
        [icon, title] => leading(icon) && text(title),
        _ => false,
    }
}

/// A symbol that is no accessory, or an `if` whose every branch shows one
/// such at most.
fn leading(node: &Node) -> bool {
    match node {
        Node::When {
            then, otherwise, ..
        } => [then, otherwise].iter().all(|branch| {
            let shown: Vec<&Node> = branch.iter().filter(|c| !hidden(c)).collect();
            match shown.as_slice() {
                [] => true,
                [one] => leading(one),
                _ => false,
            }
        }),
        _ => symbol(node).is_some_and(|s| accessory(s).is_none()),
    }
}

/// @ref LLP 1116.019 D6 — a forward chevron anywhere in a row is the
/// platform's disclosure ink, as a hand-built row draws its accessory
/// (UIKit's is `tertiaryLabel`: measured `#c5c5c7` on a white cell, iOS 27),
/// and a `link` that ends in one is a row that pushes, in the label's
/// colour rather than a link's. The chevron's is its `color`, the ink a
/// symbol is drawn in (LLP 1081 stage 2), so a colour its author wrote on
/// it wins, and one on the link does not reach it, as UIKit's disclosure
/// stays grey in a row of any colour. Sheet rows, so the author's win.
pub(super) fn disclosure(node: &Node) -> Node {
    let chevron = |n: &Node| symbol(n).is_some_and(|s| accessory(s) == Some("disclosure"));
    let result = over(node, &(), &mut |el, ()| {
        let Node::Element {
            tag,
            attrs,
            children,
            span,
            ..
        } = el
        else {
            return Ok(el.clone());
        };
        let inked = attrs.iter().any(|a| a.name == format!("{MARK}color"));
        let sheet = if chevron(el) && !inked {
            vec![s("color", TERTIARY, *span)]
        } else if tag == "link"
            && children
                .iter()
                .rfind(|c| !hidden(c))
                .is_some_and(|c| ends_in(c, &chevron))
        {
            vec![s("color", LABEL, *span)]
        } else {
            Vec::new()
        };
        let mut out = with(el, sheet);
        if let Node::Element { children, .. } = &mut out {
            *children = children.iter().map(disclosure).collect();
        }
        Ok(out)
    });
    result.unwrap_or_else(|_| node.clone())
}

/// Whether a row's last shown child is the chevron: the symbol itself, or
/// an `if` whose every branch shows that symbol or nothing, and one shows it.
fn ends_in(node: &Node, chevron: &impl Fn(&Node) -> bool) -> bool {
    match node {
        Node::When {
            then, otherwise, ..
        } => {
            let shown = |branch: &Vec<Node>| -> Option<bool> {
                let shown: Vec<&Node> = branch.iter().filter(|c| !hidden(c)).collect();
                match shown.as_slice() {
                    [] => Some(false),
                    [one] if ends_in(one, chevron) => Some(true),
                    _ => None,
                }
            };
            matches!(
                (shown(then), shown(otherwise)),
                (Some(a), Some(b)) if a || b
            )
        }
        _ => chevron(node),
    }
}
