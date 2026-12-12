//! Route external-entry policy binding in the compatibility cohort
//! (LLP 1038 D8, expo/exact#2250).
//!
//! When a plan declares any external-entry restriction (`external=none` on the
//! `routes` header or any route, or any fallback), its external admission
//! surface enters `compat.inputs["externalRoutes"]` so an OTA update cannot
//! silently widen external admission on an installed binary cohort. Plans with
//! no restriction omit the field, leaving existing compatibility ids unchanged.

use exact_kernel::PropId;
use exact_plan::{BindingKind, EventKind, ExternalPolicy, Plan, RoutesId};
use serde_json::{json, Value};

/// Whether any node in `plan` binds `cancel` alongside `navigationPresentation`
/// (a presented route's refused-dismissal handler). Older native binaries ignore
/// `cancel` on presented routes, so plans using it start a new native cohort.
pub(crate) fn binds_modal_route_cancel(plan: &Plan) -> bool {
    plan.nodes.iter().any(|node| {
        node.handlers
            .iter()
            .any(|h| plan.handler(h).event == EventKind::Cancel)
            && node.bindings.iter().any(|b| {
                let b = plan.binding(b);
                b.kind == BindingKind::Prop && b.id == PropId::NavigationPresentation as u16
            })
    })
}

pub(crate) fn apply(compat: &mut super::Compat, plan: &Plan) {
    let Some(policy) = external_routes_of(plan) else {
        return;
    };
    compat.inputs["externalRoutes"] = policy;
    compat.id = super::compatibility_digest(&compat.inputs);
}

pub(crate) fn external_routes_of(plan: &Plan) -> Option<Value> {
    let default_none = plan.routes_external == "none";
    let has_restriction = default_none
        || plan.routes_external_fallback.is_some()
        || plan
            .routes
            .iter()
            .any(|r| r.external == ExternalPolicy::None || r.external_fallback.is_some());
    if !has_restriction {
        return None;
    }
    let pattern_of = |id: RoutesId| -> String {
        let r = &plan.routes[id.0 as usize];
        plan.str(r.pattern).to_owned()
    };
    let table_fallback = plan.routes_external_fallback.map(pattern_of);
    let label = |r: &exact_plan::RoutesRow| -> String {
        if r.notfound {
            "*".into()
        } else {
            plan.str(r.pattern).to_owned()
        }
    };
    if default_none {
        let mut admitted: Vec<String> = plan
            .routes
            .iter()
            .filter(|r| r.external == ExternalPolicy::Link)
            .map(label)
            .collect();
        admitted.sort();
        let mut overrides: Vec<Value> = plan
            .routes
            .iter()
            .filter(|r| r.external == ExternalPolicy::None)
            .filter_map(|r| {
                let fb = r.external_fallback.map(pattern_of);
                (fb != table_fallback).then(|| json!({ "pattern": label(r), "fallback": fb }))
            })
            .collect();
        overrides.sort_by(|a, b| a["pattern"].as_str().cmp(&b["pattern"].as_str()));
        Some(json!({
            "default": "none",
            "fallback": table_fallback,
            "admitted": admitted,
            "overrides": overrides,
        }))
    } else {
        // Preserve declaration order under default-link so moving a parameter
        // route ahead of an `external=none` route also moves the cohort id.
        let routes: Vec<Value> = plan
            .routes
            .iter()
            .map(|r| {
                json!({
                    "pattern": label(r),
                    "external": r.external.name(),
                    "fallback": r.external_fallback.map(pattern_of),
                })
            })
            .collect();
        Some(json!({
            "default": "link",
            "fallback": table_fallback,
            "routes": routes,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binds_modal_route_cancel_detects_presented_route_cancel_only() {
        let with_modal_cancel = contract::compile(
            r#"routes nav
  home "/"
    edit "/edit"
component App
  state dirty = true
  action ask
    dirty = true
  view
    main navigationKey=`${top(nav).id}` navigationBack="back"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}`
            text "Home"
        if e.name == "edit"
          column navigationKey=`${e.id}` navigationPresentation="modal" closedby=(dirty ? "none" : "any") cancel=ask
            text "Edit"
"#,
        )
        .unwrap();
        assert!(binds_modal_route_cancel(&with_modal_cancel));

        let with_dialog_cancel = contract::compile(
            r#"component App
  state n = 0
  action onCancel
    n = n + 1
  view
    column
      dialog id="d" cancel=onCancel
        text "Dialog"
"#,
        )
        .unwrap();
        assert!(!binds_modal_route_cancel(&with_dialog_cancel));

        let without_cancel = contract::compile(
            r#"routes nav
  home "/"
    edit "/edit"
component App
  view
    main navigationKey=`${top(nav).id}` navigationBack="back"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}`
            text "Home"
        if e.name == "edit"
          column navigationKey=`${e.id}` navigationPresentation="modal" closedby="none"
            text "Edit"
"#,
        )
        .unwrap();
        assert!(!binds_modal_route_cancel(&without_cancel));
    }
}
