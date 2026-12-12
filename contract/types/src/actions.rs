//! Action bodies (LLP 1017 P2): statements through every branch, and the
//! block-scoped, immutable `let` locals of LLP 1035.005.000 D2.

use super::{
    calls, checks, err, err_if_unknown, infer, ComponentTypes, Ref, Scope, Shapes, Sink, Ty,
    TypeError, Types,
};
use contract_syntax::{Action, Component, Expr, Span, Stmt};

/// The `let`s a block sees: those in force (declared above, in it or a
/// block around it) and those declared below, which it may not read yet.
#[derive(Clone, Default)]
struct Lets<'a> {
    bound: Vec<(&'a str, Span)>,
    later: Vec<(&'a str, Span)>,
}

/// A component's states, mutations and actions by name, each to its first
/// declaration's index (as a scan finds it). Built once for all of a pass's
/// bodies and handlers: a scan for each of them is quadratic in a large root.
pub(super) struct Names<'c> {
    /// The component the names are of.
    c: &'c Component,
    states: std::collections::HashMap<&'c str, usize>,
    mutations: std::collections::HashMap<&'c str, usize>,
    pub(super) actions: std::collections::HashMap<&'c str, usize>,
}

impl<'c> Names<'c> {
    pub(super) fn new(c: &'c Component) -> Self {
        let first = |it: &mut dyn Iterator<Item = &'c str>| {
            let mut m = std::collections::HashMap::new();
            for (i, n) in it.enumerate() {
                m.entry(n).or_insert(i);
            }
            m
        };
        Names {
            c,
            states: first(&mut c.states.iter().map(|s| s.name.as_str())),
            mutations: first(&mut c.mutations.iter().map(|m| m.name.as_str())),
            actions: first(&mut c.actions.iter().map(|a| a.name.as_str())),
        }
    }

    /// Keep only the slot types inferred from writes. The final pass checks
    /// every body with the settled types and reports its diagnostics.
    pub(super) fn probe_writes(&self, ct: &mut ComponentTypes, types: &Types) -> bool {
        let mut probe = ct.clone();
        let mut scope = types.component_scope(self.c, &probe);
        self.check_actions(
            &mut scope,
            &mut probe,
            &types.shapes,
            None,
            &mut Sink::default(),
        );
        let changed = probe.slots != ct.slots;
        ct.slots = probe.slots;
        changed
    }

    // A probe keeps only assignments. A complete value type cannot change
    // on unification. Still check invalid action values whose arity can change.
    fn can_refine(&self, action: &Action, ct: &ComponentTypes) -> bool {
        calls::any_statement(&action.body, |stmt| {
            let Stmt::Assign { target, .. } = stmt else {
                return false;
            };
            self.states.get(target.as_str()).is_some_and(|&i| {
                !ct.slots[i].is_complete() || calls::contains_action(&ct.slots[i])
            })
        })
    }

    pub(super) fn check_actions(
        &self,
        scope: &mut Scope,
        ct: &mut ComponentTypes,
        shapes: &Shapes,
        bindings: Option<&calls::Bindings<'_>>,
        sink: &mut Sink,
    ) {
        let empty = Default::default();
        for (ai, action) in self.c.actions.iter().enumerate() {
            if bindings.is_none() && !self.can_refine(action, ct) {
                continue;
            }
            let params = action.params.iter().enumerate().map(|(i, p)| {
                (
                    p.name.clone(),
                    Ref::Param(i as u32),
                    ct.actions[ai][i].clone(),
                )
            });
            scope.push(params.collect());
            scope.enter_action();
            let mut cx = Cx {
                c: self.c,
                names: self,
                ct,
                shapes,
                sink,
                lifted: action.name.contains('#'),
                bindings: bindings.unwrap_or(&empty),
                written: Vec::new(),
            };
            cx.block(&action.body, scope, &Lets::default());
            scope.pop();
            scope.retype_written(self.c, cx.ct, &cx.written);
        }
    }
}

struct Cx<'c, 's> {
    c: &'c Component,
    names: &'c Names<'c>,
    ct: &'c mut ComponentTypes,
    shapes: &'c Shapes,
    sink: &'s mut Sink,
    lifted: bool,
    bindings: &'c calls::Bindings<'c>,
    written: Vec<usize>,
}

impl Cx<'_, '_> {
    fn block<'a>(&mut self, stmts: &'a [Stmt], scope: &Scope, outer: &Lets<'a>) {
        let mut scope = scope.clone();
        let mut lets = outer.clone();
        let mut here: Vec<(&str, Span)> = Vec::new();
        for (i, stmt) in stmts.iter().enumerate() {
            lets.later = outer.later.clone();
            lets.later
                .extend(stmts[i + 1..].iter().filter_map(|s| match s {
                    Stmt::Let { name, span, .. } => Some((name.as_str(), *span)),
                    _ => None,
                }));
            if let Some(e) = read_too_early(stmt, &scope, &lets) {
                self.sink.push(e);
                continue;
            }
            if let Some(e) = calls::called_for_value(stmt, &scope, self.shapes) {
                self.sink.push(e);
                continue;
            }
            if let Stmt::Let { name, expr, span } = stmt {
                let declared = self.declare(name, *span, &here, &scope);
                self.sink.keep_unit(declared);
                let ty = self.sink.keep(infer(expr, &scope, self.shapes));
                // A refused `let` still binds, so what reads it is not
                // refused again as an unknown name.
                scope.push(vec![(name.clone(), Ref::Local(0), ty)]);
                here.push((name, *span));
                lets.bound.push((name, *span));
                continue;
            }
            let checked = self.stmt(stmt, &scope, &lets);
            self.sink.keep_unit(checked);
        }
    }

    /// A `let`'s name: new in its block, and naming nothing already in scope.
    fn declare(
        &self,
        name: &str,
        span: Span,
        here: &[(&str, Span)],
        scope: &Scope,
    ) -> Result<(), TypeError> {
        if let Some((_, first)) = here.iter().find(|(n, _)| *n == name) {
            return err(
                "type-let-duplicate",
                format!(
                    "`{name}` is already declared by the `let` on line {}: a block declares a local once; give this value its own name",
                    first.line
                ),
                span,
            );
        }
        if self.lifted {
            return Ok(());
        }
        let Some((r, _)) = scope.lookup(name) else {
            return Ok(());
        };
        let what = match r {
            Ref::Slot(_) => "a state",
            Ref::Derive(_) => "a derive",
            Ref::Resource(_) => "a resource",
            Ref::Mutation(_) => "a mutation",
            Ref::Action(_) => "an action",
            Ref::Prop(_) => "a prop",
            Ref::Param(_) => "a parameter",
            Ref::Item(_) | Ref::Index(_) | Ref::Bound(_) | Ref::Local(_) => "a local",
        };
        err(
            "type-let-shadow",
            format!(
                "`{name}` is already {what} here: a `let` never shadows a name in scope; give the local its own name"
            ),
            span,
        )
    }

    fn stmt<'a>(
        &mut self,
        stmt: &'a Stmt,
        scope: &Scope,
        lets: &Lets<'a>,
    ) -> Result<(), TypeError> {
        let (c, shapes) = (self.c, self.shapes);
        match stmt {
            Stmt::Let { .. } => unreachable!("bound by the block"),
            Stmt::Assign { target, expr, span } => {
                if let Some((_, at)) = lets.bound.iter().rev().find(|(n, _)| n == target) {
                    return err(
                        "type-let-reassign",
                        format!(
                            "`{target}` is the `let` on line {}, and a local is never reassigned: choose its value where it is bound, `let {target} = cond ? this : that`; or give the new value its own `let`, or make `{target}` a `state`",
                            at.line
                        ),
                        *span,
                    );
                }
                let Some(si) = self.names.states.get(target.as_str()).copied() else {
                    // A mutation's slot may be assigned (`session = none`);
                    // its type is `option<T>` and is never inferred from here.
                    if let Some(mi) = self.names.mutations.get(target.as_str()).copied() {
                        let t = infer(expr, scope, shapes)?;
                        let mt = Ty::Option(Box::new(self.ct.mutations[mi].clone()));
                        if !super::enums::accepts_expr(&mt, expr, &t, scope, shapes) {
                            return assign_error(target, &mt, expr, &t, *span, shapes);
                        }
                        return Ok(());
                    }
                    return err(
                        "type-assign-not-state",
                        format!("`{target}` is not a state or a mutation"),
                        *span,
                    );
                };
                let t = infer(expr, scope, shapes)?;
                if super::enums::contains(&self.ct.slots[si]) {
                    if !super::enums::accepts_expr(&self.ct.slots[si], expr, &t, scope, shapes) {
                        return assign_error(target, &self.ct.slots[si], expr, &t, *span, shapes);
                    }
                    self.written.push(si);
                    return Ok(());
                }
                match self.ct.slots[si].unify(&t) {
                    Some(u) => {
                        self.ct.slots[si] = u;
                        self.written.push(si);
                    }
                    None => {
                        return assign_error(target, &self.ct.slots[si], expr, &t, *span, shapes)
                    }
                }
            }
            Stmt::Forget { target, span } => {
                if c.persist.iter().any(|p| p.name == *target) {
                    return Ok(());
                }
                let target = contract_syntax::inline::calls::shown(target);
                return err("type-forget-state", format!("`forget {target}` requires a root state declared `persist` or `persist window`"), *span);
            }
            Stmt::Command { name, args, span } => {
                // A native module's send that answers nothing (LLP 1133.004
                // D5): its one options record, as a `send`'s arguments are.
                if shapes.effects.contains(name) {
                    let mut params = Vec::with_capacity(args.len());
                    for (i, arg) in args.iter().enumerate() {
                        params.push(crate::source_argument(arg, i, name, scope, shapes)?);
                    }
                    return crate::record_source(
                        self.ct,
                        name,
                        params,
                        Ty::Unit,
                        false,
                        *span,
                        shapes,
                    );
                }
                // An action prop or injected action, called anywhere (LLP
                // 1089 D1, D7): its arguments here, against its declared
                // type; the action it names is run, and checked, after
                // lifting.
                if !contract_syntax::HOST_COMMANDS.contains(&name.as_str()) {
                    if let Some((Ref::Prop(_), Ty::Action(params))) = scope.lookup(name) {
                        return calls::prop_args(name, params, args, scope, shapes, *span);
                    }
                }
                // Refused as ambiguous (LLP 1089 D1): not a host command's too.
                if shapes.ambiguous.contains(span) {
                    return Ok(());
                }
                return checks::check_command(name, args, scope, shapes, &c.name, *span);
            }
            Stmt::Call { .. } => {
                return calls::check(
                    stmt,
                    self.lifted,
                    self.names,
                    self.ct,
                    scope,
                    shapes,
                    self.bindings,
                )
            }
            Stmt::Send {
                target,
                source,
                args,
                span,
                ..
            } => {
                let Some(mi) = self.names.mutations.get(target.as_str()).copied() else {
                    return err(
                        "type-send-not-mutation",
                        format!(
                            "`{target}` is not a mutation: declare `mutation {target} as shape T`"
                        ),
                        *span,
                    );
                };
                if matches!(
                    source.as_str(),
                    "startActivity" | "updateActivity" | "endActivity"
                ) {
                    crate::activities::send(
                        source,
                        args,
                        scope,
                        shapes,
                        &self.ct.mutations[mi],
                        *span,
                    )?;
                }
                let mut params = Vec::with_capacity(args.len());
                for (i, arg) in args.iter().enumerate() {
                    params.push(match crate::activity_option_type(source, i) {
                        Some(ty) => ty,
                        None => crate::source_argument(arg, i, source, scope, shapes)?,
                    });
                }
                let result = self.ct.mutations[mi].clone();
                crate::record_source(self.ct, source, params, result, false, *span, shapes)?;
            }
            Stmt::Refresh { target, span } => {
                if !c.resources.iter().any(|r| &r.name == target) {
                    return err(
                        "type-refresh-not-resource",
                        format!("`{target}` is not a resource"),
                        *span,
                    );
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                // Unwind `else if` and value-`match` chains iteratively so
                // long chains stay off the call stack.
                let (mut cond, mut then, mut otherwise) =
                    (cond, then.as_slice(), otherwise.as_slice());
                loop {
                    match infer(cond, scope, shapes) {
                        Ok(Ty::Bool) => {}
                        Ok(t) => self.sink.push(
                            TypeError::rejected("type-condition", "`if` needs a bool", cond.span())
                                .provisional_if(&t),
                        ),
                        Err(e) => self.sink.push(e),
                    }
                    self.block(then, scope, lets);
                    let [next @ Stmt::If {
                        cond: next_cond,
                        then: next_then,
                        otherwise: next_otherwise,
                        ..
                    }] = otherwise
                    else {
                        self.block(otherwise, scope, lets);
                        break;
                    };
                    if let Some(e) = read_too_early(next, scope, lets) {
                        self.sink.push(e);
                        break;
                    }
                    if let Some(e) = calls::called_for_value(next, scope, self.shapes) {
                        self.sink.push(e);
                        break;
                    }
                    cond = next_cond;
                    then = next_then.as_slice();
                    otherwise = next_otherwise.as_slice();
                }
            }
            Stmt::Match {
                subject,
                some,
                none,
                span,
            } => {
                let ts = infer(subject, scope, shapes)?;
                let Ty::Option(inner) = ts else {
                    return err_if_unknown(
                        &ts,
                        "type-match-subject",
                        format!("`match` needs an option, given `{ts}`"),
                        subject.span(),
                    );
                };
                crate::value_match::block_cases(
                    &some.0,
                    &inner,
                    some.1.first(),
                    |s| match s {
                        Stmt::If {
                            cond, otherwise, ..
                        } => Some((cond, otherwise.first())),
                        _ => None,
                    },
                    *span,
                )?;
                let mut inner_scope = scope.clone();
                inner_scope.push(vec![(some.0.clone(), Ref::Local(0), (*inner).clone())]);
                self.block(&some.1, &inner_scope, lets);
                self.block(none, scope, lets);
            }
        }
        Ok(())
    }
}

/// A read of a `let` declared below it, in this block or one around it:
/// statements run in order, and a local is read only after its line.
fn read_too_early(stmt: &Stmt, scope: &Scope, lets: &Lets<'_>) -> Option<TypeError> {
    if lets.later.is_empty() {
        return None;
    }
    let mut reads = Vec::new();
    match stmt {
        Stmt::Let { expr, .. } | Stmt::Assign { expr, .. } => {
            names(expr, &mut Vec::new(), &mut reads)
        }
        Stmt::Command { args, .. } | Stmt::Send { args, .. } | Stmt::Call { args, .. } => {
            for a in args {
                names(a, &mut Vec::new(), &mut reads);
            }
        }
        Stmt::If { cond: e, .. } | Stmt::Match { subject: e, .. } => {
            names(e, &mut Vec::new(), &mut reads)
        }
        Stmt::Forget { .. } | Stmt::Refresh { .. } => {}
    }
    reads.into_iter().find_map(|(name, span)| {
        let (_, at) = lets.later.iter().find(|(n, _)| *n == name)?;
        scope.lookup(name).is_none().then(|| {
            TypeError::rejected(
                "type-let-before-declaration",
                format!(
                    "`{name}` is read before the `let` on line {} declares it: a local is visible only to the statements after it",
                    at.line
                ),
                span,
            )
        })
    })
}

/// The names `e` reads, outside the binders written inside it.
fn names<'e>(e: &'e Expr, bound: &mut Vec<&'e str>, out: &mut Vec<(&'e str, Span)>) {
    if let Expr::Ident(n, span) = e {
        if !bound.contains(&n.as_str()) {
            out.push((n, *span));
        }
    }
    for (child, binds) in e.scoped_operands() {
        let depth = bound.len();
        bound.extend(binds.iter());
        names(child, bound, out);
        bound.truncate(depth);
    }
}

fn assign_error(
    target: &str,
    want: &Ty,
    expr: &Expr,
    have: &Ty,
    span: Span,
    shapes: &Shapes,
) -> Result<(), TypeError> {
    let target = contract_syntax::inline::calls::shown(target);
    err(
        "type-assign",
        format!(
            "{}{}",
            super::enums::assignment_error(target, want, expr, have, shapes),
            super::records::nominal_note(want, have, shapes)
        ),
        span,
    )
}

#[test]
fn probes_only_follow_writes_to_unsettled_slots() {
    let source = r#"component App
  state count = 0
  state copy = none
  state value = none
  action increment
    count = count + 1
  action saveCopy
    save()
  action save
    if count > 0
      copy = value
  action selectItem(item)
    value = some(item)
  view
    button "Select" press=selectItem(42)
"#;
    let file = contract_syntax::parse(source).unwrap();
    let expanded = contract_syntax::inline::calls::expand_file(&file).0;
    let c = &expanded.components[0];
    let names = Names::new(c);
    let pending = Ty::Option(Box::new(Ty::Unknown));
    let ct = ComponentTypes {
        slots: vec![Ty::Number, pending.clone(), pending],
        ..Default::default()
    };
    assert!(!names.can_refine(&c.actions[0], &ct));
    assert!(!names.can_refine(&c.actions[1], &ct));
    assert!(names.can_refine(&c.actions[2], &ct));

    let checked = crate::check(&file, |_| false).unwrap();
    let settled = &checked.types.components[0];
    assert_eq!(settled.slots[1], Ty::Option(Box::new(Ty::Number)));
    assert!(!names.can_refine(&c.actions[2], settled));

    // The final pass still checks the assignment skipped by every probe.
    let invalid = contract_syntax::parse(&source.replace("count + 1", "false")).unwrap();
    assert_eq!(
        crate::check(&invalid, |_| false).err().unwrap().id,
        "type-assign"
    );
}
