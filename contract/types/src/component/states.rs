//! Propagate and re-check state initializers once earlier untyped states
//! settle from writes (including handler-typed writes).
use super::state_type;
use crate::{ComponentTypes, Ref, Scope, Sink, Ty, TypeError, Types};
use contract_syntax::{Binding, Component, Expr, Owner};

/// Build the initial scope visible to root state initializers: props and injects.
fn root_base_scope(c: &Component, ct: &ComponentTypes) -> Scope {
    let mut scope = Scope::default();
    let mut names: Vec<(String, Ref, Ty)> = c
        .props
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.clone(), Ref::Prop(i as u32), ct.props[i].clone()))
        .collect();
    for (j, p) in c.injects.iter().enumerate() {
        let i = c.props.len() + j;
        names.push((p.name.clone(), Ref::Prop(i as u32), ct.props[i].clone()));
    }
    scope.push(names);
    scope
}

/// Refine incomplete root state slots whose initializers read earlier slots
/// that have since settled (for example, `state copy = raw` after `raw`
/// settled from `[]` to `string[]`). Returns whether any slot changed.
pub(super) fn settle_root_initializers(
    c: &Component,
    ct: &mut ComponentTypes,
    types: &Types,
    root_init_ok: &[bool],
) -> bool {
    if !root_init_ok
        .iter()
        .enumerate()
        .any(|(i, &ok)| ok && !ct.slots[i].is_complete())
    {
        return false;
    }
    let shapes = &types.shapes;
    let mut scope = root_base_scope(c, ct);
    let mut changed = false;
    for (i, s) in c.states.iter().enumerate() {
        if root_init_ok[i] && !ct.slots[i].is_complete() {
            if let Ok(t) = state_type(s, &scope, shapes) {
                if let Some(u) = ct.slots[i].unify(&t) {
                    if u != ct.slots[i] {
                        ct.slots[i] = u;
                        changed = true;
                    }
                }
            }
        }
        scope.push_name((s.name.clone(), Ref::Slot(i as u32), ct.slots[i].clone()));
    }
    changed
}

/// Re-check state initializers admitted while an earlier state still held an
/// unknown type (`[]` or `none`), once every write and handler has settled
/// `ct.slots`.
#[allow(clippy::too_many_arguments)]
pub(super) fn recheck_initializers(
    c: &Component,
    ct: &mut ComponentTypes,
    types: &Types,
    owners: Option<&[Owner]>,
    root_init_ok: &[bool],
    initial_slots: &[Ty],
    owned_init_ok: bool,
    owned_slots: &[Ty],
    sink: &mut Sink,
) {
    let shapes = &types.shapes;
    if ct.slots != initial_slots
        && root_init_ok
            .iter()
            .enumerate()
            .any(|(i, &ok)| ok && ct.slots[..i] != initial_slots[..i])
    {
        let mut scope = root_base_scope(c, ct);
        for (i, s) in c.states.iter().enumerate() {
            if root_init_ok[i] && ct.slots[..i] != initial_slots[..i] {
                recheck_one(s, i, &scope, ct, shapes, sink);
            }
            scope.push_name((s.name.clone(), Ref::Slot(i as u32), ct.slots[i].clone()));
        }
    }
    let Some(owners) = owners.filter(|o| owned_init_ok && o.iter().any(|x| *x != Owner::Root))
    else {
        return;
    };
    if ct.slots == owned_slots {
        return;
    }
    let scopes = crate::checks::owned_scopes(c, ct, types, owners);
    let mut names: Vec<(String, Ref, Ty)> = c
        .props
        .iter()
        .enumerate()
        .map(|(i, p)| (p.name.clone(), Ref::Prop(i as u32), ct.props[i].clone()))
        .collect();
    for (j, p) in c.injects.iter().enumerate() {
        let i = c.props.len() + j;
        names.push((p.name.clone(), Ref::Prop(i as u32), ct.props[i].clone()));
    }
    let mut settled = Vec::new();
    for (i, d) in c.derives.iter().enumerate() {
        settled.push((d.name.clone(), Ref::Derive(i as u32), ct.derives[i].clone()));
    }
    for (i, r) in c.resources.iter().enumerate() {
        settled.push((
            r.name.clone(),
            Ref::Resource(i as u32),
            ct.resources[i].clone(),
        ));
    }
    for (i, m) in c.mutations.iter().enumerate() {
        let t = Ty::Option(Box::new(ct.mutations[i].clone()));
        settled.push((m.name.clone(), Ref::Mutation(i as u32), t));
    }
    let mut base = Scope::default();
    base.push(settled);
    base.push(names);
    for (i, state) in c.states.iter().enumerate() {
        let regions = match owners.get(i).copied().unwrap_or(Owner::Root) {
            Owner::Root => None,
            Owner::Instance => Some(Vec::new()),
            Owner::Arm { tag, arm } => scopes.get(&(tag, arm)).map(|owner_scope| {
                owner_scope
                    .frames
                    .iter()
                    .filter(|frame| frame.region)
                    .cloned()
                    .collect()
            }),
        };
        if let Some(regions) = regions {
            let mut scope = base.clone();
            scope.frames.extend(regions);
            recheck_one(state, i, &scope, ct, shapes, sink);
        }
        base.push_name_at(
            1,
            (state.name.clone(), Ref::Slot(i as u32), ct.slots[i].clone()),
        );
    }
}

fn recheck_one(
    s: &Binding,
    i: usize,
    scope: &Scope,
    ct: &mut ComponentTypes,
    shapes: &crate::Shapes,
    sink: &mut Sink,
) {
    match state_type(s, scope, shapes) {
        Err(e) => sink.push(e),
        Ok(t) => {
            if matches!(s.expr, Expr::Typed(..)) {
                return;
            }
            match crate::fits(&ct.slots[i], &t, &s.expr, scope, shapes) {
                Some(u) => {
                    if !ct.slots[i].is_complete() && u != ct.slots[i] {
                        ct.slots[i] = u;
                    }
                }
                None => sink.push(TypeError::rejected(
                    "type-state-initializer",
                    format!(
                        "{}{}",
                        crate::enums::initializer_error(&s.name, &ct.slots[i], &s.expr, &t, shapes),
                        crate::records::nominal_note(&ct.slots[i], &t, shapes)
                    ),
                    s.expr.span(),
                )),
            }
        }
    }
}
