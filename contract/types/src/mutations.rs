//! A mutation's refreshes, continuation mode and reply parameter.

use super::{ComponentTypes, Sink, TypeError};
use crate::actions::Names;
use contract_syntax::{Component, MutationDecl, MutationMode};

/// Check mutation `m` of `c`.
pub(crate) fn check(c: &Component, m: &MutationDecl, sink: &mut Sink) {
    // @ref LLP 1161.000 D2 — a parallel mutation's replies land in any
    // order, so a `then` some of them armed would lose the others.
    if let (MutationMode::Parallel, Some((_, span))) = (m.mode, &m.then) {
        sink.push(TypeError::rejected("type-parallel-then", format!(
                "`{}` is `parallel`, which takes no `then`: its replies land in any order. Show a write through `refreshes`, or declare it `queue` to handle each reply in order",
                m.name
            ), *span));
    }
    // @ref LLP 1054.000.000 D1 — what a send to this mutation refreshes.
    for (i, (name, span)) in m.refreshes.iter().enumerate() {
        if !c.resources.iter().any(|r| &r.name == name) {
            sink.push(TypeError::rejected(
                "type-refreshes-not-resource",
                format!("`{name}` is not a resource: `refreshes` names this component's resources"),
                *span,
            ));
        } else if m.refreshes[..i].iter().any(|(n, _)| n == name) {
            sink.push(TypeError::rejected(
                "type-refreshes-duplicate",
                format!("`{name}` is already named in `refreshes`"),
                *span,
            ));
        }
    }
}

/// @ref LLP 1016.001 D2 — the reply has the answer type, before the slot wraps it.
/// Seed the parameter before its action can type a write or a call.
pub(crate) fn type_then_replies(
    c: &Component,
    names: &Names<'_>,
    types: &mut ComponentTypes,
    sink: &mut Sink,
) {
    for (m, answer) in c.mutations.iter().zip(&types.mutations) {
        if !answer.is_complete() {
            continue;
        }
        let Some((name, span)) = &m.then else {
            continue;
        };
        let Some(&ai) = names.actions.get(name.as_str()) else {
            continue;
        };
        let captures = crate::calls::capture_count(&c.actions[ai]);
        let declared = &mut types.actions[ai][captures..];
        let [param] = declared else {
            // Analysis reports typed arity errors. It cannot reach a body
            // that reads an untyped parameter the `then` cannot supply.
            if declared.len() > 1 && declared.iter().any(|t| !t.is_complete()) {
                sink.push(TypeError::rejected(
                    "analyze-handler-arity",
                    then_arity_message(name, declared.len(), answer),
                    *span,
                ));
            }
            continue;
        };
        if !param.is_complete() && param.unify(answer).as_ref() == Some(answer) {
            *param = answer.clone();
        } else if param != answer {
            let shown = contract_syntax::inline::calls::shown;
            sink.push(TypeError::rejected(
                "type-then-reply",
                format!(
                    "`{}` takes `{param}`. The `then` for `{}` passes a reply of type `{answer}`",
                    shown(name),
                    shown(&m.name)
                ),
                *span,
            ));
        }
    }
}

/// Explain the arity a mutation continuation accepts.
pub fn then_arity_message(action: &str, declared: usize, answer: &crate::Ty) -> String {
    format!(
        "`{}` takes {declared} parameters; a `then` passes none, or the reply (`r: {answer}`)",
        contract_syntax::inline::calls::shown(action),
    )
}
