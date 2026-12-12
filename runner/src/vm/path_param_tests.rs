//! Tests for `PathParameter` route/parameter identification and native
//! development alerts on refused actions, first poisoning and binding-trap
//! onsets.

use crate::{Event, Runner};
use exact_kernel::Kernel;
use exact_plan::Value;

fn boot(source: &str) -> Runner<()> {
    let plan = contract::compile(source).unwrap();
    Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap()
}

#[test]
fn path_parameter_names_route_and_param_across_shapes() {
    let mut r = boot(
        r#"
routes nav
  home "/"
  item "/items/:id"
  edit "/items/:itemId/edit"
  doc "/org/:org/docs/:docId"

component App
  state out = ""
  state flag = true
  state empty = ""
  state maybe: option<string> = none
  state list = ["ok", ""]
  action one(v: string)
    out = path("item", v)
  action editRoute(v: string)
    out = path("edit", v)
  action itemPlusSuffix(v: string)
    out = path("item", v) + "/edit"
  action wrapped(v: string)
    out = "https://example.com" + path("item", v) + "?tab=1"
  action multi(org: string, id: string)
    out = path("doc", org, id)
  action ternary(v: string)
    out = path("item", flag ? v : "ok")
  action coalesce
    out = path("item", match maybe { case some(v) => v, case none => empty })
  action mapped
    out = list.map(x => path("item", x)).join(",")
  action bare(v: string)
    out = encodeRouteSegment(v)
  view
    text out
"#,
    );

    for bad in ["", ".", ".."] {
        let err = format!("{:?}", r.act("one", vec![Value::str(bad)]).unwrap_err());
        assert!(
            err.contains("Trap(PathParameter { pc:")
                && err.contains("in action \"one\": route \"item\" parameter \"id\" cannot be empty, `.` or `..`"),
            "{bad:?}: {err}"
        );
    }

    let edit = format!(
        "{:?}",
        r.act("editRoute", vec![Value::str("")]).unwrap_err()
    );
    assert!(
        edit.contains("route \"edit\" parameter \"itemId\""),
        "{edit}"
    );

    let suffix = format!(
        "{:?}",
        r.act("itemPlusSuffix", vec![Value::str("")]).unwrap_err()
    );
    assert!(
        suffix.contains("route \"item\" parameter \"id\""),
        "{suffix}"
    );

    let wrapped = format!("{:?}", r.act("wrapped", vec![Value::str("")]).unwrap_err());
    assert!(
        wrapped.contains("route \"item\" parameter \"id\""),
        "{wrapped}"
    );

    let first_param = format!(
        "{:?}",
        r.act("multi", vec![Value::str(""), Value::str("42")])
            .unwrap_err()
    );
    assert!(
        first_param.contains("route \"doc\" parameter \"org\""),
        "{first_param}"
    );

    let second_param = format!(
        "{:?}",
        r.act("multi", vec![Value::str("acme"), Value::str("..")])
            .unwrap_err()
    );
    assert!(
        second_param.contains("route \"doc\" parameter \"docId\""),
        "{second_param}"
    );

    let ternary = format!("{:?}", r.act("ternary", vec![Value::str("")]).unwrap_err());
    assert!(
        ternary.contains("route \"item\" parameter \"id\""),
        "{ternary}"
    );

    let coalesce = format!("{:?}", r.act("coalesce", vec![]).unwrap_err());
    assert!(
        coalesce.contains("route \"item\" parameter \"id\""),
        "{coalesce}"
    );

    let mapped = format!("{:?}", r.act("mapped", vec![]).unwrap_err());
    assert!(
        mapped.contains("route \"item\" parameter \"id\""),
        "{mapped}"
    );

    // Bare encodeRouteSegment carries no route detail and never inherits a prior trap's.
    let bare = format!("{:?}", r.act("bare", vec![Value::str("")]).unwrap_err());
    assert!(
        bare.contains("Trap(PathParameter { pc:") && !bare.contains("route "),
        "{bare}"
    );
}

#[test]
fn path_parameter_names_route_in_unsettled_derive_binding_and_poisoning() {
    let mut r = boot(
        r#"
routes nav
  home "/"
  item "/items/:id"

component App
  state slug = "ok"
  state empty = ""
  state rows = ["ok"]
  state poison = false
  derive link = path("item", slug)
  action badSlug
    slug = ""
  action poisonRows
    poison = true
  view
    column
      link href=path("item", slug) testId="go"
        text "Go"
      for row in (poison ? [path("item", empty)] : rows) key=row
        text row
"#,
    );
    r.measure(true, false);
    r.take_alerts();

    // Action that triggers a PathParameter trap inside a settled derive alerts with route & param.
    let err = format!("{:?}", r.act("badSlug", vec![]).unwrap_err());
    assert!(
        err.contains(
            "in derive \"link\": route \"item\" parameter \"id\" cannot be empty, `.` or `..`"
        ),
        "{err}"
    );
    let alerts = r.take_alerts();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(
        alerts[0].contains("act badSlug refused:")
            && alerts[0].contains("route \"item\" parameter \"id\""),
        "{alerts:?}"
    );

    // Poisoning the runner in an `each` subject alerts once, naming route & param.
    let err = format!("{:?}", r.act("poisonRows", vec![]).unwrap_err());
    assert!(
        err.contains("Instance(Trap(PathParameter { pc:")
            && err.contains("route \"item\" parameter \"id\""),
        "{err}"
    );
    let alerts = r.take_alerts();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(
        alerts[0].contains("poisoned the runner:")
            && alerts[0].contains("route \"item\" parameter \"id\""),
        "{alerts:?}"
    );

    // A later attempt on the already-poisoned runner stays in the journal without alerting again.
    assert!(r.act("badSlug", vec![]).is_err());
    assert!(r.take_alerts().is_empty());
}

#[test]
fn dev_alerts_cover_binding_trap_onsets_and_stay_silent_when_unmeasured() {
    let source = r#"
routes nav
  home "/"
  item "/items/:id"

component App
  state slug = "ok"
  state empty = ""
  state bump = 0
  action setSlug(v: string)
    slug = v
  action tick
    bump = bump + 1
  action openEmpty
    slug = path("item", empty)
  view
    column testId="root"
      text path("item", slug) testId="go"
      text `${bump}`
"#;

    // Development build (measuring): binding trap onset alerts once, re-alerts after recovery,
    // refused action alerts, and NoHandler / UnknownView stay journal-only.
    let mut dev = boot(source);
    dev.measure(true, false);
    dev.take_alerts();

    dev.act("setSlug", vec![Value::str("")]).unwrap();
    let alerts = dev.take_alerts();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(
        alerts[0].contains("text trapped Trap(PathParameter { pc:")
            && alerts[0].contains("route \"item\" parameter \"id\"")
            && alerts[0].ends_with("; unset"),
        "{alerts:?}"
    );

    // Staying trapped across another commit does not alert again.
    dev.act("tick", vec![]).unwrap();
    assert!(dev.take_alerts().is_empty());

    // Recovering and trapping again alerts on the new onset.
    dev.act("setSlug", vec![Value::str("ok")]).unwrap();
    assert!(dev.take_alerts().is_empty());
    dev.act("setSlug", vec![Value::str(".")]).unwrap();
    assert_eq!(dev.take_alerts().len(), 1);

    // NoHandler and UnknownView do not alert.
    let root = dev
        .kernel()
        .node_by_key(dev.kernel().find_by_test_id("root")[0])
        .unwrap()
        .id;
    assert!(dev.dispatch(root, Event::Press).is_err());
    assert!(dev.dispatch(999_999, Event::Press).is_err());
    assert!(dev.take_alerts().is_empty());

    // Refused action alerts once and is also in the journal.
    assert!(dev.act("openEmpty", vec![]).is_err());
    let alerts = dev.take_alerts();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(
        alerts[0].contains("act openEmpty refused:")
            && alerts[0].contains("route \"item\" parameter \"id\""),
        "{alerts:?}"
    );
    assert!(dev.journal().any(|l| l.contains("act openEmpty refused:")));

    // Production/release build (not measuring): zero alerts, journal still records everything.
    let mut prod = boot(source);
    prod.act("setSlug", vec![Value::str("")]).unwrap();
    assert!(prod.act("openEmpty", vec![]).is_err());
    assert!(prod.take_alerts().is_empty());
    assert!(prod
        .journal()
        .any(|l| l.contains("text trapped Trap(PathParameter")));
    assert!(prod.journal().any(|l| l.contains("act openEmpty refused:")));
}
