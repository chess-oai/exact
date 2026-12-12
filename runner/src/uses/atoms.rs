use exact_kernel::PropId;
use exact_plan::{BindingKind, Plan};

/// Whether a reader or editor declares inline atoms over literal source.
pub fn uses_plain_atoms(plan: &Plan) -> bool {
    plan.nodes.iter().any(|node| {
        let props = || {
            node.bindings
                .iter()
                .map(|b| plan.binding(b))
                .filter(|b| b.kind == BindingKind::Prop)
        };
        props().any(|b| b.id == PropId::Atoms as u16)
            && !props()
                .filter(|b| b.id == PropId::Markup as u16)
                .last()
                .is_some_and(|b| super::constant_str(plan, plan.code(b.expr)) == Some("markdown"))
    })
}
