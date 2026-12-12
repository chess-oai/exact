//! Finite strings: assignment admission differs from expression unification.
use super::{checks, err, infer, Ref, Scope, Shapes, Ty, TypeError};
use contract_syntax::{EnumDecl, Expr};
use exact_plan::Stdlib;

/// A finite string vocabulary, optionally carrying the declared `enum Name`
/// that introduced it (#2290).
///
/// Equality is structural over `values` so a named enum and an identical
/// inline `enum<...>` remain interchangeable everywhere in Contract typing.
#[derive(Debug, Clone)]
pub struct EnumTy {
    /// Declared top-level `enum Name`, or `None` for an inline `enum<...>`.
    pub name: Option<String>,
    /// Allowed string members in declaration order.
    pub values: Vec<String>,
}

impl EnumTy {
    /// An anonymous inline `enum<...>`.
    pub fn unnamed(values: Vec<String>) -> Self {
        Self { name: None, values }
    }

    /// A top-level named `enum Name`.
    pub fn named(name: String, values: Vec<String>) -> Self {
        Self {
            name: Some(name),
            values,
        }
    }
}

impl PartialEq for EnumTy {
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
    }
}

impl Eq for EnumTy {}

impl std::ops::Deref for EnumTy {
    type Target = Vec<String>;

    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

/// Register top-level `enum` declarations into `shapes`, refusing duplicates
/// and collisions with shapes or compiler-declared types.
pub(super) fn declare(decls: &[EnumDecl], shapes: &mut Shapes) -> Result<(), TypeError> {
    for decl in decls {
        if shapes.map.contains_key(&decl.name) {
            let message = if shapes.declared.contains(&decl.name) {
                format!(
                    "`enum {}` has the same name as a declared `shape`",
                    decl.name
                )
            } else {
                format!(
                    "`{}` is a shape the compiler declares; name the app's enum another way",
                    decl.name
                )
            };
            return err("type-duplicate-enum", message, decl.span);
        }
        if shapes.enums.contains_key(&decl.name) {
            return err(
                "type-duplicate-enum",
                format!("enum `{}` declared twice", decl.name),
                decl.span,
            );
        }
        shapes.enums.insert(
            decl.name.clone(),
            decl.values.iter().map(|(v, _)| v.clone()).collect(),
        );
    }
    Ok(())
}

/// Unify two finite vocabularies, preserving the declared name only when both
/// sides carry the same name and member list.
pub(super) fn unify(a: &EnumTy, b: &EnumTy) -> EnumTy {
    if a.values == b.values && a.name == b.name {
        return a.clone();
    }
    let mut values = a.values.clone();
    for value in &b.values {
        if !values.contains(value) {
            values.push(value.clone());
        }
    }
    EnumTy::unnamed(values)
}

/// Format an enum type for diagnostics.
pub(super) fn fmt_ty(e: &EnumTy, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    if let Some(name) = &e.name {
        write!(f, "{name}")
    } else {
        write!(
            f,
            "enum<{}>",
            e.values
                .iter()
                .map(|s| format!("{s:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

pub(super) fn contains(ty: &Ty) -> bool {
    match ty {
        Ty::Enum(_) => true,
        Ty::Option(t) | Ty::List(t) => contains(t),
        Ty::Action(params) => params.iter().any(contains),
        _ => false,
    }
}

/// Only a widened literal can make an otherwise incompatible type fit an
/// enum. Re-inferring every list item or `some` payload at each call would
/// double the work per nesting level even for plain numbers.
pub(super) fn accepts_expr(
    want: &Ty,
    expr: &Expr,
    have: &Ty,
    scope: &Scope,
    shapes: &Shapes,
) -> bool {
    checks::can_unify(want, have)
        || (contains(want) && checks::can_unify(have, want) && narrows(want, expr, scope, shapes))
}

/// Inference checked every argument. Follow the values that widened to strings
/// and use declared return types without checking those arguments again.
fn narrows(want: &Ty, expr: &Expr, scope: &Scope, shapes: &Shapes) -> bool {
    let fits = || infer(expr, scope, shapes).is_ok_and(|ty| checks::can_unify(want, &ty));
    let child = |ty: &Ty, e: &Expr| narrows(ty, e, scope, shapes);
    match (want, expr) {
        (Ty::Enum(values), Expr::Str(value, _)) => values.contains(value),
        (Ty::Option(inner), Expr::Some(value, _)) => child(inner, value),
        (Ty::List(inner), Expr::List(values, _)) => values.iter().all(|v| child(inner, v)),
        (_, Expr::Ternary(_, a, b, _)) => child(want, a) && child(want, b),
        (
            _,
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            },
        ) => {
            let Ok(Ty::Option(inner)) = infer(subject, scope, shapes) else {
                return false;
            };
            let mut inner_scope = scope.clone();
            inner_scope.push(vec![(var.clone(), Ref::Local(0), *inner)]);
            narrows(want, some, &inner_scope, shapes) && child(want, none)
        }
        (
            _,
            Expr::Let {
                name, value, body, ..
            },
        ) => {
            let Ok(t) = infer(value, scope, shapes) else {
                return false;
            };
            let mut inner_scope = scope.clone();
            inner_scope.push(vec![(name.clone(), Ref::Local(0), t)]);
            narrows(want, body, &inner_scope, shapes)
        }
        (_, Expr::Call(name, args, _)) if !args.is_empty() => {
            if let Some((_, ty)) = shapes.fns.get(name) {
                return checks::can_unify(want, ty);
            }
            // Only these list operations retain their input items.
            match (want, Stdlib::from_name(name)) {
                (Ty::List(_), Some(Stdlib::Concat)) => args.iter().all(|a| child(want, a)),
                (Ty::List(_), Some(Stdlib::Slice | Stdlib::Filter | Stdlib::SortBy)) => {
                    child(want, &args[0])
                }
                (Ty::List(_), Some(Stdlib::Flat)) => {
                    child(&Ty::List(Box::new(want.clone())), &args[0])
                }
                (Ty::Option(inner), Some(Stdlib::First | Stdlib::At)) => {
                    child(&Ty::List(inner.clone()), &args[0])
                }
                _ => fits(),
            }
        }
        _ => fits(),
    }
}

/// Infer a comparison operand before a list can widen its individual items.
pub(super) fn operand(
    e: &Expr,
    opposite: &Expr,
    scope: &Scope,
    shapes: &Shapes,
) -> Result<Ty, TypeError> {
    let ty = match (e, opposite) {
        (Expr::List(items, _), Expr::List(others, _)) => {
            super::lists::literal(items, shapes, |i, item| match others.get(i) {
                Some(other) => operand(item, other, scope, shapes),
                None => infer(item, scope, shapes),
            })?
        }
        (Expr::Some(value, _), Expr::Some(other, _)) => {
            let item = operand(value, other, scope, shapes)?;
            super::held::value(&item, value, "`some(…)`")?;
            Ty::Option(Box::new(item))
        }
        _ => {
            let ty = infer(e, scope, shapes)?;
            compare_literal(&ty, opposite, shapes)?;
            return Ok(ty);
        }
    };
    shapes.bounded(&ty, e.span())?;
    Ok(ty)
}

/// Equality with a dynamic string is valid even if its type is wider than the enum.
pub(super) fn compare_literal(ty: &Ty, expr: &Expr, shapes: &Shapes) -> Result<(), TypeError> {
    match (ty, expr) {
        (Ty::Option(item), Expr::Some(value, _)) => compare_literal(item, value, shapes),
        (Ty::List(item), Expr::List(values, _)) if item.contains_enum() => values
            .iter()
            .try_for_each(|value| compare_literal(item, value, shapes)),
        (Ty::Enum(members), Expr::Str(value, span)) if !members.contains(value) => {
            if let Some(candidate) = &shapes.expanded_comparison {
                candidate.store(true, std::sync::atomic::Ordering::Relaxed);
                return Ok(());
            }
            let nearest = members
                .iter()
                .min_by_key(|member| crate::literals::edit_distance(value, member))
                .expect("an enum has at least one member");
            err(
                "type-enum-comparison",
                format!("{value:?} is not a declared member of `{ty}`; did you mean {nearest:?}?"),
                *span,
            )
        }
        _ => Ok(()),
    }
}

/// A child's body was checked with its declared props. Substitution can turn
/// a string read into a literal, or narrow it to an enum. If that produced a
/// candidate, check the root as written, with the handler types its uses inferred.
pub(super) fn check_authored_root(
    file: &contract_syntax::File,
    expanded: &contract_syntax::Expanded,
    types: &mut super::Types,
    sink: &mut super::Sink,
) {
    let Some(candidate) = types.shapes.expanded_comparison.take() else {
        return;
    };
    if candidate.load(std::sync::atomic::Ordering::Relaxed) {
        let mut root = file.components[0].clone();
        if file.routes.is_some() {
            root.states.insert(0, expanded.root.states[0].clone());
        }
        let mut source = super::Sink::default();
        super::component::check_component(
            &root,
            types,
            &super::component::Expansion {
                owners: expanded.owners.get(..root.states.len()),
                ..Default::default()
            },
            &types.components[0].actions,
            &mut source,
        );
        let scope = types.component_scope(&expanded.root, &types.components[0]);
        super::uses::check_uses(&root.view, &scope, types, file, &mut source);
        for b in root.provides.iter().chain(&root.exposes) {
            source.keep(infer(&b.expr, &scope, &types.shapes));
        }
        for error in source.errors {
            if error.id == "type-enum-comparison" {
                sink.push(error);
            }
        }
    }
    types.shapes.expanded_comparison = Some(candidate);
}

/// An assignment diagnostic keeps the rejected literal visible through wrappers.
pub(super) fn assignment_error(
    target: &str,
    want: &Ty,
    expr: &Expr,
    have: &Ty,
    shapes: &Shapes,
) -> String {
    format!(
        "`{target}` is `{want}`, cannot assign `{have}`{}",
        rejection(want, expr, shapes)
    )
}

/// A state's initializer that does not fit its declared type, worded as an
/// assignment's refusal is.
pub(super) fn initializer_error(
    state: &str,
    want: &Ty,
    expr: &Expr,
    have: &Ty,
    shapes: &Shapes,
) -> String {
    format!(
        "state `{state}` is declared `{want}`, and its initializer is `{have}`{}: start it from a value of the declared type, or declare the type it holds",
        rejection(want, expr, shapes)
    )
}

/// The literal in `expr` that `want`'s enum refuses, and the member it most
/// plausibly misspells, as a clause to append; empty when there is none.
pub(super) fn rejection(want: &Ty, expr: &Expr, shapes: &Shapes) -> String {
    let Some((value, members)) = rejected(want, expr, shapes) else {
        return String::new();
    };
    let mut clause = format!("; {value:?} is not a declared member");
    if let Some(meant) = contract_syntax::suggestion(value, members.iter().map(String::as_str)) {
        clause.push_str(&format!("; did you mean {meant:?}?"));
    }
    clause
}

fn rejected<'a>(want: &'a Ty, expr: &'a Expr, shapes: &Shapes) -> Option<(&'a str, &'a [String])> {
    match (want, expr) {
        (Ty::Enum(values), Expr::Str(value, _)) if !values.contains(value) => Some((value, values)),
        (Ty::Option(inner), Expr::Some(value, _)) => rejected(inner, value, shapes),
        (Ty::List(inner), Expr::List(..) | Expr::Call(..)) => rejected_item(inner, expr, shapes),
        (Ty::Option(inner), Expr::Call(name, args, _))
            if matches!(list_call(name, shapes), Some(Stdlib::First | Stdlib::At)) =>
        {
            rejected_item(inner, args.first()?, shapes)
        }
        (_, Expr::Ternary(_, a, b, _)) => {
            rejected(want, a, shapes).or_else(|| rejected(want, b, shapes))
        }
        (_, Expr::Match { some, none, .. }) => {
            rejected(want, some, shapes).or_else(|| rejected(want, none, shapes))
        }
        (_, Expr::Let { body, .. }) => rejected(want, body, shapes),
        _ => None,
    }
}

/// The refused literal among the items of the list `expr`, written out or
/// kept by a list call, for a list of `item`s.
fn rejected_item<'a>(
    item: &'a Ty,
    expr: &'a Expr,
    shapes: &Shapes,
) -> Option<(&'a str, &'a [String])> {
    match expr {
        Expr::List(values, _) => values.iter().find_map(|v| rejected(item, v, shapes)),
        Expr::Call(name, args, _) => match list_call(name, shapes)? {
            Stdlib::Concat => args.iter().find_map(|a| rejected_item(item, a, shapes)),
            Stdlib::Slice | Stdlib::Filter | Stdlib::SortBy => {
                rejected_item(item, args.first()?, shapes)
            }
            Stdlib::Flat => match args.first()? {
                Expr::List(lists, _) => lists.iter().find_map(|l| rejected_item(item, l, shapes)),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// The roster function `name(…)` calls, unless an app's `fn` takes the name.
fn list_call(name: &str, shapes: &Shapes) -> Option<Stdlib> {
    Stdlib::from_name(name).filter(|_| !shapes.fns.contains_key(name))
}

#[cfg(test)]
mod tests {
    #[test]
    fn nested_arguments_are_inferred_once() {
        for (ty, v) in [("number", "0"), ("Kind", r#""a""#)] {
            let expr = (0..8).fold(v.to_owned(), |x, _| format!("read(some([{x}, {v}]))"));
            let source = format!("enum Kind\n  \"a\"\nfn read(xs: option<{ty}[]>): {ty} = {v}\ncomponent App\n  derive n = {expr}\n  view\n    text \"x\"\n");
            let file = contract_syntax::parse(&source).unwrap();
            let shapes = crate::Shapes::from_decls(&file);
            let expr = &file.components[0].derives[0].expr;
            crate::INFER_CALLS.set(0);
            let result = crate::infer(expr, &crate::Scope::default(), &shapes).unwrap();
            assert_eq!(result.to_string(), ty);
            assert_eq!(crate::INFER_CALLS.get(), expr.walk().count());
        }
    }

    fn check(body: &str) -> Result<(), Vec<crate::TypeError>> {
        let source = format!("enum Kind\n  \"apple\"\n  \"b\"\n{body}");
        let file = contract_syntax::parse(&source).unwrap();
        crate::check_all(&file, false, |_| false, None).map(|_| ())
    }

    fn component(states: &str) -> String {
        format!("component App\n{states}  view\n    text \"x\"\n")
    }

    #[test]
    fn a_list_call_keeping_member_literals_is_an_enum_list() {
        let append = "  state ks: Kind[] = []\n  action add()\n    ks = ks.concat([\"apple\"])\n";
        let fn_return = "fn withA(ks: Kind[]): Kind[] = ks.concat([\"apple\"])\n";
        let mut sources = vec![component(append), fn_return.to_owned() + &component("")];
        for init in [
            r#"["apple", "b"].filter(x => x != "b")"#,
            r#"sortBy(["b", "apple"], x => x)"#,
            r#"["b", "apple"].slice(1)"#,
            r#"["apple"].concat(["b"])"#,
            r#"[].concat(["apple"])"#,
            r#"[["apple"], ["b"]].flat()"#,
        ] {
            sources.push(component(&format!("  state ks: Kind[] = {init}\n")));
        }
        for init in [r#"first(["apple", "b"])"#, r#"["apple", "b"].at(1)"#] {
            sources.push(component(&format!("  state k: option<Kind> = {init}\n")));
        }
        for source in sources {
            assert!(check(&source).is_ok(), "{source}\n{:?}", check(&source));
        }
    }

    #[test]
    fn a_list_call_keeping_a_non_member_literal_names_it() {
        // What is not a member literal stays refused: a computed string, a
        // `string[]`, and an app's own `fn concat`, whose arguments are not
        // what it returns and so are not named.
        for (fns, init) in [
            ("", r#"["apple"].concat(["apple" + "!"])"#),
            ("", r#"["apple"].concat("a,b".split(","))"#),
            (
                "fn concat(xs: string[], ys: string[]): string[] = [\"apple\"]\n",
                r#"concat(["aple"], [])"#,
            ),
        ] {
            let source = fns.to_owned() + &component(&format!("  state ks: Kind[] = {init}\n"));
            let errors = check(&source).expect_err(init);
            assert_eq!(errors[0].id, "type-state-initializer", "{errors:?}");
            assert!(
                !errors[0].message.contains("not a declared member"),
                "{errors:?}"
            );
        }
        for (body, id) in [
            (
                "  state ks: Kind[] = []\n  action add()\n    ks = ks.concat([\"aple\"])\n",
                "type-assign",
            ),
            (
                "  state ks: Kind[] = [\"b\"].concat([\"aple\"]).slice(0)\n",
                "type-state-initializer",
            ),
            (
                "  state ks: Kind[] = [[\"b\"], [\"aple\"]].flat()\n",
                "type-state-initializer",
            ),
            (
                "  state k: option<Kind> = first([\"aple\"])\n",
                "type-state-initializer",
            ),
        ] {
            let errors = check(&component(body)).expect_err(body);
            assert_eq!(errors[0].id, id, "{errors:?}");
            let message = &errors[0].message;
            assert!(
                message.contains(r#""aple" is not a declared member; did you mean "apple"?"#),
                "{message}"
            );
        }
    }
}
