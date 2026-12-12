//! Where an action may be held. A prop or an inject of type `action` is an
//! action reference the use site supplies (LLP 1006 §2); nothing else holds
//! one, the plan has no type for an action as a value, and none is compared.

use crate::{ComponentTypes, Shapes, Sink, Ty, TypeError};
use contract_syntax::{Component, Expr, Span, TypeExpr};

impl Shapes {
    /// Resolve a written type that holds a value (a shape's field, a state,
    /// a resource's or mutation's shape, a parameter), refusing `action`
    /// anywhere in it. `holder` names the declaration for the refusal.
    pub fn resolve_value(&self, t: &TypeExpr, holder: &str) -> Result<Ty, TypeError> {
        match self.action_in(t) {
            Some(span) => Err(refusal(&format!("{holder} cannot hold an action"), span)),
            None => self.resolve(t),
        }
    }

    fn action_in(&self, mut t: &TypeExpr) -> Option<Span> {
        loop {
            match t {
                TypeExpr::Named(n, span) => {
                    return (n == "action" && !self.map.contains_key(n)).then_some(*span);
                }
                TypeExpr::Option(inner, _) | TypeExpr::List(inner, _) => t = inner,
                TypeExpr::Enum(..) => return None,
            }
        }
    }
}

/// `[…]`'s item or `some(…)`'s value `x`, of type `t`, refused when it is
/// an action.
pub(crate) fn value(t: &Ty, x: &Expr, holder: &str) -> Result<(), TypeError> {
    match (t, x) {
        (Ty::Action(_), Expr::Ident(name, span)) => Err(refusal(
            &format!("`{name}` is an action, which {holder} cannot hold"),
            *span,
        )),
        (Ty::Action(_), _) => Err(refusal(
            &format!("{holder} cannot hold an action"),
            x.span(),
        )),
        _ => Ok(()),
    }
}

/// The expanded root's derives, of types `types`, each refused where it
/// holds an action. Lowering keeps a derive of the root as a value, which
/// the plan has no type for; a used child's derive that holds one is
/// substituted where it binds it and is not checked here.
pub(crate) fn root_derives(root: &Component, types: &ComponentTypes, sink: &mut Sink) {
    for (d, t) in root.derives.iter().zip(&types.derives) {
        sink.keep_unit(value(t, &d.expr, "a derive of the root"));
    }
}

/// `==` or `!=` on operands of types `ta` and `tb`, refused when either is an
/// action: an action is code, not a value, so it has no equality.
pub(crate) fn compared(ta: &Ty, tb: &Ty, span: Span) -> Result<(), TypeError> {
    if matches!(ta, Ty::Action(_)) || matches!(tb, Ty::Action(_)) {
        let message = if *ta == Ty::Unknown || *tb == Ty::Unknown {
            "cannot compare an action: an action is code, not a value, and has no equality"
                .to_string()
        } else {
            format!(
                "cannot compare `{ta}` with `{tb}`: an action is code, not a value, and has no equality"
            )
        };
        return Err(TypeError::rejected("type-operand", message, span));
    }
    Ok(())
}

fn refusal(lead: &str, span: Span) -> TypeError {
    TypeError::rejected("type-action-held", format!(
            "{lead}: an action is passed to a component only as a prop or an inject (`run: action` under `props`) and bound by a handler (`press=run`); to act on a row, write one action that takes the row's id (`press=open(item.id)`)"
        ), span)
}

#[cfg(test)]
mod tests {
    #[test]
    fn actions_are_not_compared_with_unknown_operands() {
        let root = |derive: &str| {
            format!(
                "component App\n  state n = 0\n  action go\n    n = 1\n  action bump(k: number)\n    n = k\n  derive same = {derive}\n  view\n    text `${{same}}`\n"
            )
        };
        for derive in [
            "match none { case some(v) => v != go(), case none => false }",
            "match none { case some(v) => v != bump, case none => false }",
            "match none { case some(v) => v != bump(1), case none => false }",
            "match none { case some(v) => bump == v, case none => false }",
            "match none { case some(v) => go() == v, case none => false }",
        ] {
            let src = root(derive);
            let file = contract_syntax::parse(&src).unwrap();
            let e = crate::check(&file, |_| false).err().unwrap();
            assert_eq!((e.id, e.span.line), ("type-operand", 7), "{src}: {e}");
            assert!(e.message.contains("has no equality"), "{e}");
        }
        // An unrelated earlier error must not drop an unknown-vs-action refusal
        // through `Sink::is_provisional`.
        let with_prior = "component App\n  state bad: number = \"wrong\"\n  state n = 0\n  action go\n    n = 1\n  derive same = match none { case some(v) => v != go(), case none => false }\n  view\n    text `${same}`\n";
        let file = contract_syntax::parse(with_prior).unwrap();
        let errors = crate::check_all(&file, false, |_| false, None)
            .err()
            .unwrap();
        assert!(
            errors
                .iter()
                .any(|e| e.id == "type-operand" && e.message.contains("has no equality")),
            "{errors:?}"
        );
    }

    #[test]
    fn map_callback_cannot_return_an_action() {
        let app = |derive: &str, view: &str| {
            format!(
                "component App\n  state n = 0\n  action go\n    n = 1\n  action bump\n    n = 2\n  derive out = {derive}\n  view\n    {view}\n"
            )
        };
        for (derive, view, line) in [
            ("[1].map(i => bump)", "text `${n}`", 7),
            (
                "[1].map(v => go()) == [2].map(v => go())",
                "text `${out}`",
                7,
            ),
            ("0", "text `${[1].map(i => bump).length}`", 9),
        ] {
            let file = contract_syntax::parse(&app(derive, view)).unwrap();
            let e = crate::check(&file, |_| false).err().unwrap();
            assert_eq!(
                (e.id, e.span.line),
                ("type-action-held", line),
                "{derive} / {view}: {e}"
            );
        }
    }

    #[test]
    fn twenty_root_derives_holding_an_action_do_not_hide_a_provider_refusal() {
        for count in [1usize, 20] {
            let derives: String = (0..count)
                .map(|i| format!("  derive x{i} = bump\n"))
                .collect();
            let src = format!(
                "component App\n  state n = 0\n  action bump\n    n = n + 1\n{derives}  provide\n    tap = x0\n  view\n    Child()\ncomponent Child\n  inject\n    tap: action\n  view\n    button \"Go\" press=tap\n"
            );
            let file = contract_syntax::parse(&src).unwrap();
            let errors = crate::check_all(&file, false, |_| false, None)
                .err()
                .unwrap();
            assert_eq!(
                errors[0].id, "type-action-provide-shape",
                "count={count}: {errors:?}"
            );
            assert!(
                errors.iter().any(|e| e.id == "type-action-held"),
                "count={count}: {errors:?}"
            );
        }
    }
}
