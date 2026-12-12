//! Calls of actions (LLP 1089): a call's arguments against its callee's
//! parameters, after the callee's captures (D8); a call is a statement
//! and gives no value, and an action is never an argument (D1, D10).

use super::{checks, err, infer, routes, ComponentTypes, Ref, Scope, Shapes, Ty, TypeError, Types};
use contract_syntax::inline::calls::{shown, MARK};
use contract_syntax::{
    one_spelling_edit, Action, Component, Expr, Owner, PrunedCaptures, Span, Stmt, UnOp,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The prefix of a lifted action's capture parameters.
pub(crate) const CAPTURE: &str = "@capture:";

/// What the expanded root's check of a call needs from the expansion.
#[derive(Default)]
pub(super) struct Bindings<'a> {
    /// The expression and scope behind each hidden curried parameter.
    pub(super) curried: HashMap<&'a str, (&'a Expr, &'a Scope)>,
    /// The types a lifted callee's own component gave its authored parameters.
    pub(super) component_params: &'a [Option<&'a [Ty]>],
}

/// How many of a lifted action's parameters are its hidden captures: they lead.
pub(super) fn capture_count(action: &Action) -> usize {
    action
        .params
        .iter()
        .take_while(|p| p.name.starts_with(CAPTURE))
        .count()
}

impl Scope {
    pub(super) fn action_captures(&self, target: Ref) -> usize {
        match target {
            Ref::Action(i) => self
                .action_captures
                .as_deref()
                .and_then(|counts| counts.get(i as usize))
                .copied()
                .unwrap_or(0),
            _ => 0,
        }
    }
}

/// The action `e` calls for its value, if it is a call of an action, an
/// action prop or an injected action: what `infer` would type as an action
/// reference (`fn`s and the router's verbs first).
fn action_head<'e>(e: &'e Expr, scope: &Scope, shapes: &Shapes) -> Option<(&'e str, Span)> {
    let Expr::Call(name, args, span) = e else {
        return None;
    };
    if shapes.fns.contains_key(name) || routes::value_call(name, args, scope, shapes) {
        return None;
    }
    matches!(
        callee(name, *span, scope, shapes),
        Some((Ref::Action(_) | Ref::Prop(_), Ty::Action(_)))
    )
    .then_some((name.as_str(), *span))
}

/// What a call of `name` at `span` finds in `scope`. A call a child wrote of
/// a name it holds no action of ([`Shapes::free_calls`]) finds nothing: in
/// the expanded root, the root's action of that name would capture it.
pub(crate) fn callee<'s>(
    name: &str,
    span: Span,
    scope: &'s Scope,
    shapes: &Shapes,
) -> Option<(Ref, &'s Ty)> {
    scope
        .lookup(name)
        .filter(|_| !shapes.free_calls.contains(&span))
}

/// The first call of an action inside `e`, at any depth.
fn inside<'e>(e: &'e Expr, scope: &Scope, shapes: &Shapes) -> Option<(&'e str, Span)> {
    e.walk().find_map(|x| action_head(x, scope, shapes))
}

/// An action called for its value in one of `stmt`'s expressions: `let x =
/// save()`, or a call inside an expression (`type-call-value`). A call's
/// own arguments are [`action_arg`]'s.
pub(super) fn called_for_value(stmt: &Stmt, scope: &Scope, shapes: &Shapes) -> Option<TypeError> {
    let exprs: Vec<&Expr> = match stmt {
        Stmt::Let { expr, .. } | Stmt::Assign { expr, .. } => vec![expr],
        Stmt::If { cond: e, .. } | Stmt::Match { subject: e, .. } => vec![e],
        // A call of an action prop holds its arguments to `action_arg`.
        Stmt::Command { name, .. }
            if matches!(scope.lookup(name), Some((Ref::Prop(_), Ty::Action(_)))) =>
        {
            Vec::new()
        }
        Stmt::Send { args, .. } | Stmt::Command { args, .. } => args.iter().collect(),
        Stmt::Call { .. } | Stmt::Forget { .. } | Stmt::Refresh { .. } => Vec::new(),
    };
    exprs.into_iter().find_map(|e| {
        let (name, span) = inside(e, scope, shapes)?;
        Some(TypeError::rejected("type-call-value", format!(
                "`{name}(…)` is a call of an action: a call is a statement and returns nothing; compute values with `fn`"
            ), span))
    })
}

pub(super) fn contains_action(ty: &Ty) -> bool {
    match ty {
        Ty::Action(_) => true,
        Ty::Option(inner) | Ty::List(inner) => contains_action(inner),
        _ => false,
    }
}

/// An argument that holds an action: a call's arguments are values, and an
/// action is passed only where a view binds it (`type-call-action-arg`).
fn action_arg(
    callee: &str,
    args: &[Expr],
    scope: &Scope,
    shapes: &Shapes,
) -> Result<(), TypeError> {
    for arg in args {
        let named = match arg {
            Expr::Ident(n, _) => matches!(
                scope.lookup(n),
                Some((Ref::Action(_) | Ref::Prop(_), Ty::Action(_)))
            ),
            other => action_head(other, scope, shapes).is_some(),
        };
        if named || infer(arg, scope, shapes).is_ok_and(|ty| contains_action(&ty)) {
            return err(
                "type-call-action-arg",
                format!(
                    "an argument of `{callee}` is an action: a call passes values; call the action itself, or bind it where the view passes it (`go=act`)"
                ),
                arg.span(),
            );
        }
    }
    Ok(())
}

/// Each argument against its parameter's type.
fn arg_types(
    callee: &str,
    args: &[Expr],
    params: &[Ty],
    scope: &Scope,
    shapes: &Shapes,
) -> Result<(), TypeError> {
    for (arg, pt) in args.iter().zip(params) {
        argument_type(callee, arg, pt, scope, shapes, false)?;
    }
    Ok(())
}

pub(super) fn argument_type(
    callee: &str,
    arg: &Expr,
    pt: &Ty,
    scope: &Scope,
    shapes: &Shapes,
    binding: bool,
) -> Result<(), TypeError> {
    let t = infer(arg, scope, shapes)?;
    if checks::accepts_expr(pt, arg, &t, scope, shapes) {
        return Ok(());
    }
    let note = if binding {
        super::shadows::note(callee, Some(scope.component()), shapes)
    } else {
        String::new()
    };
    err(
        "type-argument",
        format!(
            "`{}` expects `{pt}`, given `{t}`{}{note}{}",
            shown(callee),
            super::enums::rejection(pt, arg, shapes),
            super::records::nominal_note(pt, &t, shapes)
        ),
        arg.span(),
    )
}

/// A call of an action prop or injected action in its component's scope,
/// before lifting resolves it (D7): its arguments are values of the types
/// its declaration gives, all of them when it gives any.
pub(super) fn prop_args(
    name: &str,
    params: &[Ty],
    args: &[Expr],
    scope: &Scope,
    shapes: &Shapes,
    span: Span,
) -> Result<(), TypeError> {
    action_arg(name, args, scope, shapes)?;
    for arg in args {
        infer(arg, scope, shapes)?;
    }
    if !params.is_empty() && args.len() != params.len() {
        return err(
            "type-call-arity",
            format!(
                "`{name}` takes {} argument(s), given {}",
                params.len(),
                args.len()
            ),
            span,
        );
    }
    arg_types(name, args, params, scope, shapes)
}

/// Whether two types of the same `option` and `list` structure end in
/// different scalar kinds: `number`, `bool`, or a string. `string` and every
/// enum are one kind, because a use can pass a narrower value than its prop
/// or inject declares: the handler that typed a parameter read that value,
/// and the lifted body sees the declared type.
fn different_scalar_kinds(a: &Ty, b: &Ty) -> bool {
    match (a, b) {
        (Ty::Option(a), Ty::Option(b)) | (Ty::List(a), Ty::List(b)) => different_scalar_kinds(a, b),
        (Ty::Number, Ty::Bool) | (Ty::Bool, Ty::Number) => true,
        (Ty::Number | Ty::Bool, t) | (t, Ty::Number | Ty::Bool) => t.is_string(),
        _ => false,
    }
}

#[test]
fn only_different_scalar_kinds_under_the_same_wrappers_conflict() {
    let first = Ty::Enum(crate::EnumTy::unnamed(vec!["first".into()]));
    let second = Ty::Enum(crate::EnumTy::unnamed(vec!["second".into()]));
    let option = |t| Ty::Option(Box::new(t));
    let list = |t| Ty::List(Box::new(t));
    for (a, b, expected) in [
        (Ty::Number, Ty::String, true),
        (Ty::Bool, Ty::String, true),
        (Ty::Bool, Ty::Number, true),
        (Ty::Number, first.clone(), true),
        (option(list(Ty::Bool)), option(list(first.clone())), true),
        (Ty::Number, Ty::Number, false),
        (Ty::Bool, Ty::Bool, false),
        (Ty::String, Ty::String, false),
        (Ty::String, first.clone(), false),
        (list(first), list(second), false),
        (Ty::Bool, Ty::Unknown, false),
        (Ty::Bool, Ty::Unit, false),
        (Ty::Bool, Ty::Record("Row".into()), false),
        (Ty::Bool, Ty::Action(vec![Ty::Number]), false),
        (Ty::String, option(Ty::Number), false),
        (option(Ty::String), list(Ty::Number), false),
        (list(Ty::String), list(Ty::Unknown), false),
    ] {
        assert_eq!(different_scalar_kinds(&a, &b), expected, "{a} and {b}");
        assert_eq!(different_scalar_kinds(&b, &a), expected, "{b} and {a}");
    }
}

/// A call's own arguments, then the arguments curried where the action was
/// passed, against the callee's parameters after its captures (D8). The
/// callee's body is checked as its own action.
///
/// A lifted action's call of its own component was checked in its component.
/// The expanded root compares an argument of it again only where that can
/// neither be wrong nor repeat a refusal: the argument was written in the
/// call (its span is on the call's line; a read replaced by a `derive`'s
/// expression carries the derive's), and the root types the parameter with
/// another scalar kind than the component did (`string` for `number`). A
/// curried argument is compared in its binding's scope, where expansion
/// recorded it (`Expanded::curried_args`).
pub(super) fn check(
    stmt: &Stmt,
    lifted: bool,
    names: &crate::actions::Names<'_>,
    ct: &ComponentTypes,
    scope: &Scope,
    shapes: &Shapes,
    bindings: &Bindings<'_>,
) -> Result<(), TypeError> {
    let Stmt::Call {
        action,
        args,
        authored,
        curried,
        binding,
        span,
        ..
    } = stmt
    else {
        return Ok(());
    };
    // Expansion could not resolve it, and said why.
    if action.starts_with(MARK) {
        return Ok(());
    }
    let lifted_own = lifted && binding.is_none();
    // Look up the callee action directly rather than through `scope.lookup`:
    // before `calls::hygiene` renames locals apart, a lifted child action's
    // own `let`, parameter, or `match` binding may share a root action's name.
    let Some(ci) = names.actions.get(action.as_str()).copied() else {
        if lifted_own {
            return Ok(());
        }
        return Err(TypeError::rejected(
            "syntax-call-target",
            format!("`{}` is not an action", shown(action)),
            *span,
        )
        .provisional_if_absent(action));
    };
    let types = &ct.actions[ci];
    let captures = scope.action_captures(Ref::Action(ci as u32));
    let own = &types[captures..];
    let name = shown(action);
    let given = &args[args.len().saturating_sub(*authored)..];
    if lifted_own {
        if own.len() == *authored {
            if let Some(Some(params)) = bindings.component_params.get(ci) {
                for ((arg, pt), component_pt) in given.iter().zip(own).zip(*params) {
                    let at = arg.span();
                    // An argument that does not type is its component's to
                    // refuse, in the scope its author wrote it in.
                    if at.source_id == span.source_id
                        && at.line == span.line
                        && different_scalar_kinds(component_pt, pt)
                        && infer(arg, scope, shapes).is_ok()
                    {
                        argument_type(name, arg, pt, scope, shapes, false)?;
                    }
                }
            }
        }
        return Ok(());
    }
    action_arg(name, given, scope, shapes)?;
    let open = own.len().saturating_sub(*curried);
    if own.len() != curried + authored {
        let message = match binding {
            Some(at) if *curried > 0 => format!(
                "`{name}` takes {open} argument(s) after the {curried} curried at line {}, given {authored}",
                at.line
            ),
            _ => format!("`{name}` takes {open} argument(s), given {authored}"),
        };
        return err("type-call-arity", message, *span);
    }
    arg_types(name, given, &own[*curried..], scope, shapes)?;
    for (arg, pt) in args.iter().skip(captures).take(*curried).zip(own) {
        if let Expr::Ident(n, _) = arg {
            if let Some((bound, binder)) = bindings.curried.get(n.as_str()) {
                argument_type(action, bound, pt, binder, shapes, true)?;
            }
        }
    }
    Ok(())
}

/// Search an action's own statements, skipping inlined call bodies. Each
/// callee is checked separately with its own parameters in scope.
pub(super) fn any_statement(body: &[Stmt], test: impl Fn(&Stmt) -> bool) -> bool {
    let mut stack = vec![body];
    while let Some(stmts) = stack.pop() {
        for stmt in stmts {
            if test(stmt) {
                return true;
            }
            match stmt {
                Stmt::If {
                    then, otherwise, ..
                } => {
                    if !otherwise.is_empty() {
                        stack.push(otherwise);
                    }
                    if !then.is_empty() {
                        stack.push(then);
                    }
                }
                Stmt::Match { some, none, .. } => {
                    if !none.is_empty() {
                        stack.push(none);
                    }
                    if !some.1.is_empty() {
                        stack.push(&some.1);
                    }
                }
                _ => {}
            }
        }
    }
    false
}

/// Each call in `body` (not in a call's body: that is its callee's own),
/// with the scope where it stands: what [`refine`] types parameters from.
fn each_call<'b>(
    body: &'b [Stmt],
    scope: &Scope,
    shapes: &Shapes,
    out: &mut Vec<(&'b Stmt, Scope)>,
) {
    let mut scope = scope.clone();
    for stmt in body {
        match stmt {
            Stmt::Let { name, expr, .. } => {
                let ty = infer(expr, &scope, shapes).unwrap_or(Ty::Unknown);
                scope.push(vec![(name.clone(), Ref::Local(0), ty)]);
            }
            Stmt::If {
                then, otherwise, ..
            } => {
                let (mut then, mut otherwise) = (then.as_slice(), otherwise.as_slice());
                loop {
                    each_call(then, &scope, shapes, out);
                    if let [Stmt::If {
                        then: next_then,
                        otherwise: next_otherwise,
                        ..
                    }] = otherwise
                    {
                        then = next_then.as_slice();
                        otherwise = next_otherwise.as_slice();
                    } else {
                        each_call(otherwise, &scope, shapes, out);
                        break;
                    }
                }
            }
            Stmt::Match {
                subject,
                some,
                none,
                ..
            } => {
                let inner = match infer(subject, &scope, shapes) {
                    Ok(Ty::Option(t)) => *t,
                    _ => Ty::Unknown,
                };
                let mut arm = scope.clone();
                arm.push(vec![(some.0.clone(), Ref::Local(0), inner)]);
                each_call(&some.1, &arm, shapes, out);
                each_call(none, &scope, shapes, out);
            }
            Stmt::Call { .. } => out.push((stmt, scope.clone())),
            _ => {}
        }
    }
}

/// The calls in `c`'s action bodies give an untyped parameter of the
/// callee its type, as a handler's arguments do (D8): `action move(dr, dc)`
/// called only as `move(1, 0)`. Once, in declaration order; a type learned
/// later does not flow back (LLP 1088 §9.2).
pub(super) fn refine(
    c: &Component,
    ct: &mut ComponentTypes,
    types: &Types,
    names: &crate::actions::Names<'_>,
) {
    let shapes = &types.shapes;
    // One declarations scope for every caller, its callees' types refreshed
    // as calls refine them: building it again for each caller is quadratic
    // in a large root.
    let mut declarations = types.component_scope(c, ct);
    let first_action = declarations.frames[0].names.len() - c.actions.len();
    for ai in 0..c.actions.len() {
        if !any_statement(&c.actions[ai].body, |s| matches!(s, Stmt::Call { .. })) {
            continue;
        }
        #[cfg(test)]
        crate::scope_tests::same_declarations(&declarations, &types.component_scope(c, ct));
        let mut scope = declarations.clone();
        scope.push(
            c.actions[ai]
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    (
                        p.name.clone(),
                        Ref::Param(i as u32),
                        ct.actions[ai][i].clone(),
                    )
                })
                .collect(),
        );
        scope.enter_action();
        let mut calls = Vec::new();
        each_call(&c.actions[ai].body, &scope, shapes, &mut calls);
        let mut refined = Vec::new();
        for (stmt, scope) in calls {
            let Stmt::Call {
                action,
                args,
                authored,
                curried,
                ..
            } = stmt
            else {
                continue;
            };
            let Some(ci) = names.actions.get(action.as_str()).copied() else {
                continue;
            };
            // The whole list when it fits (a lifted callee's captures are
            // passed too); else the call's own, at the cut.
            let captures = declarations.action_captures(Ref::Action(ci as u32));
            let (given, from) = if args.len() == ct.actions[ci].len() {
                (&args[..], 0)
            } else {
                (
                    &args[args.len().saturating_sub(*authored)..],
                    captures + curried,
                )
            };
            for (i, arg) in given.iter().enumerate() {
                let at = from + i;
                if at >= ct.actions[ci].len() {
                    break;
                }
                if let Ok(t) = infer(arg, &scope, shapes) {
                    // Actions are not call arguments (D1). Propagating their
                    // unknown parameter types can double a type at each call.
                    if contains_action(&t) || ct.actions[ci][at].contains_enum() {
                        continue;
                    }
                    if let Some(u) = ct.actions[ci][at].unify(&t) {
                        if ct.actions[ci][at] != u {
                            ct.actions[ci][at] = u;
                            refined.push(ci);
                        }
                    }
                }
            }
        }
        // This caller's scope shares the declarations; let it go first, or
        // the refresh copies them.
        drop(scope);
        refined.sort_unstable();
        refined.dedup();
        for ci in refined {
            declarations.retype(first_action + ci, Ty::Action(ct.actions[ci].clone()));
        }
    }
}

/// Refine untyped curried action-prop captures on every instance's actions
/// whenever at least one action of the instance is bound or called (LLP 1089 D7).
#[allow(clippy::too_many_arguments)]
pub(crate) fn refine_pruned_captures(
    c: &Component,
    action_instances: &[u32],
    pruned_captures: &PrunedCaptures,
    bound_view_actions: &BTreeSet<usize>,
    scope: &Scope,
    names: &crate::actions::Names<'_>,
    ct: &mut ComponentTypes,
    types: &Types,
) {
    if pruned_captures.is_empty() {
        return;
    }
    let mut reachable = bound_view_actions.clone();
    for t in &c.tasks {
        if let Some(&ai) = names.actions.get(t.timer.1.as_str()) {
            reachable.insert(ai);
        }
    }
    for m in &c.mutations {
        if let Some((a, _)) = &m.then {
            if let Some(&ai) = names.actions.get(a.as_str()) {
                reachable.insert(ai);
            }
        }
    }
    for q in &c.sequences {
        if let Some((a, _)) = &q.ended {
            if let Some(&ai) = names.actions.get(a.as_str()) {
                reachable.insert(ai);
            }
        }
    }
    fn collect_calls<'a>(body: &'a [Stmt], out: &mut Vec<&'a str>) {
        for s in Stmt::walk(body) {
            if let Stmt::Call { action, .. } = s {
                out.push(action.as_str());
            }
        }
    }
    let mut queue: Vec<usize> = reachable.iter().copied().collect();
    while let Some(ai) = queue.pop() {
        let mut called = Vec::new();
        collect_calls(&c.actions[ai].body, &mut called);
        for callee in called {
            if let Some(&ci) = names.actions.get(callee) {
                if reachable.insert(ci) {
                    queue.push(ci);
                }
            }
        }
    }
    let active: BTreeSet<u32> = reachable
        .iter()
        .filter_map(|&ai| action_instances.get(ai).copied())
        .filter(|inst| pruned_captures.contains_key(inst))
        .collect();
    if active.is_empty() {
        return;
    }
    let owners: Vec<Owner> = active
        .iter()
        .flat_map(|inst| pruned_captures[inst].iter().map(|(_, _, o)| *o))
        .collect();
    let arms = crate::checks::owned_scopes(c, ct, types, &owners);
    let mut known: BTreeMap<&str, Ty> = BTreeMap::new();
    for inst in &active {
        for (name, arg, owner) in &pruned_captures[inst] {
            if known.contains_key(name.as_str()) {
                continue;
            }
            let arg_scope = match *owner {
                Owner::Root | Owner::Instance => Some(scope),
                Owner::Arm { tag, arm } => arms.get(&(tag, arm)),
            };
            let Some(arg_scope) = arg_scope else { continue };
            if let Ok(t) = infer(arg, arg_scope, &types.shapes) {
                if !contains_action(&t) {
                    known.insert(name.as_str(), t);
                }
            }
        }
    }
    for (ai, a) in c.actions.iter().enumerate() {
        let Some(inst) = action_instances.get(ai) else {
            continue;
        };
        if !active.contains(inst) {
            continue;
        }
        for (j, p) in a.params.iter().enumerate() {
            if j >= ct.actions[ai].len() || ct.actions[ai][j].is_complete() {
                continue;
            }
            if let Some(t) = known.get(p.name.as_str()) {
                if let Some(u) = ct.actions[ai][j].unify(t) {
                    ct.actions[ai][j] = u;
                }
            }
        }
    }
}

/// `-exact-label` unquoted, which reads as a minus and an unknown name: a
/// platform token is a string. Not when a name in scope ends at a later
/// hyphen (`-exact-a-exact-b`): that reads as a subtraction missing its
/// spaces, which the unknown name's own refusal says. The span runs from
/// the minus through the name.
pub(super) fn unquoted_token(
    op: UnOp,
    inner: &Expr,
    scope: &Scope,
    minus: Span,
) -> Option<TypeError> {
    let (UnOp::Neg, Expr::Ident(name, at)) = (op, inner) else {
        return None;
    };
    let subtraction = name
        .match_indices('-')
        .any(|(i, _)| i > "exact".len() && scope.lookup(&name[..i]).is_some());
    if !name.starts_with("exact-") || scope.lookup(name).is_some() || subtraction {
        return None;
    }
    let span = match at.line == minus.line {
        true => Span {
            end_col: at.end_col,
            ..minus
        },
        false => *at,
    };
    Some(TypeError::rejected("type-unknown-name", format!("unknown name `{name}`: `-{name}` reads as a minus and a name; if it is a platform token, it is a string: write `\"-{name}\"`"), span))
}

// Suggestions change only a refusal's text. Global functions have authored
// names here; lifted child actions do not, so scoped actions only disambiguate.
pub(super) fn unknown_function(
    name: &str,
    scope: &Scope,
    shapes: &Shapes,
    span: Span,
) -> TypeError {
    if name == "color" {
        return TypeError::rejected(
            "type-surface-color",
            "color() belongs in a surface argument and takes one literal design colour token name",
            span,
        );
    }
    if name == "now" {
        return TypeError::rejected(
            "type-now-renamed",
            contract_syntax::idioms::NOW_REFUSED,
            span,
        );
    }
    // The web's list operations and number formatters Contract refuses
    // (LLP 1017.003 §Diagnostics) say what to do instead.
    if let Some(why) = contract_syntax::idioms::refusal(name) {
        return TypeError::rejected("type-refused-idiom", why, span);
    }
    // @ref LLP 1116.014 D1 — an `empty()` outside a resource's `else` is a list's `[]`.
    if name == crate::placeholder::EMPTY {
        return TypeError::rejected(
            "type-unknown-function",
            "write `[]` for an empty list; `empty()` is only a resource's `else`",
            span,
        );
    }
    let mut message = format!(
        "`{name}` is not in the stdlib roster and is not an action; data comes from a `resource`"
    );
    // The runner's own sources (the `SOURCE` of runner/src/time.rs, viewport.rs, page.rs,
    // delivery.rs, surface_record.rs, transport.rs, midi.rs), called like functions (r34 t7:
    // `exactTime().epochAtZero`).
    if matches!(
        name,
        "exactTime"
            | "exactViewport"
            | "exactPage"
            | "exactDelivery"
            | "exactSurface"
            | "exactCanvasPerformance"
            | "exactTransport"
            | "exactMIDI"
            | "exactActivities"
    ) {
        let call = if matches!(name, "exactSurface" | "exactCanvasPerformance") {
            format!("{name}(\"world\")")
        } else {
            format!("{name}()")
        };
        // A child may declare the device's facts itself (`reads_device`, contract/syntax
        // inline.rs); every other source is the root's.
        let owner = if matches!(name, "exactViewport" | "exactPage") {
            "this component"
        } else {
            "the root component"
        };
        message.push_str(&format!(
            "; `{name}` is a source the runner answers: declare `resource r = {call} as shape S` in \
             {owner}, with a shape S of the fields you read, and read `r.field`"
        ));
    } else if let Some(candidate) = similar_function(name, scope, shapes) {
        // A method's name is offered as the method (LLP 1116.015 D2).
        let candidate = match candidate {
            "length" => "x.length".to_string(),
            c if contract_syntax::idioms::is_method(c) => format!("x.{c}(…)"),
            c => c.to_string(),
        };
        message.push_str(&format!("; did you mean `{candidate}`?"));
    }
    TypeError::rejected("type-unknown-function", message, span).provisional_if_absent(name)
}

fn similar_function<'a>(name: &str, scope: &'a Scope, shapes: &'a Shapes) -> Option<&'a str> {
    if !name.is_ascii() || !(3..=64).contains(&name.len()) {
        return None;
    }
    let global = |candidate: &str| {
        matches!(candidate, "pending" | "failed" | "failure" | "current")
            || (candidate == "path" && shapes.routes.is_some())
            || shapes.fns.contains_key(candidate)
            || super::Stdlib::from_name(candidate)
                .is_some_and(|f| super::routes::require_table(f, shapes, Span::default()).is_ok())
    };
    let names = shapes
        .fns
        .keys()
        .map(String::as_str)
        .chain(super::Stdlib::ALL.iter().map(|f| f.name()))
        .chain(["pending", "failed", "failure", "current", "path"]);
    let mut found = None;
    for candidate in names {
        if !one_spelling_edit(name.as_bytes(), candidate.as_bytes()) || !global(candidate) {
            continue;
        }
        if found.is_some_and(|previous| previous != candidate) {
            return None;
        }
        found = Some(candidate);
    }
    let candidate = found?;
    for frame in &scope.frames {
        for (scoped, _, _) in &frame.names {
            // Expansion can append instance suffixes. The stem is only a
            // conservative ambiguity veto, never an offered correction.
            let authored = scoped.split('#').next().unwrap();
            if authored != candidate
                && one_spelling_edit(name.as_bytes(), authored.as_bytes())
                && matches!(
                    scope.lookup(scoped),
                    Some((Ref::Action(_) | Ref::Prop(_), Ty::Action(_)))
                )
            {
                return None;
            }
        }
    }
    Some(candidate)
}
