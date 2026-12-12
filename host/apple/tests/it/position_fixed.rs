//! Apple host `position: fixed` batch emission: `fixedHost` / `fixedHidden` derived props,
//! viewport-relative frames, non-flattening, and persistence across authored prop updates
//! (LLP 1083.001 D4).

use crate::host::{view, NoData};
use exact_apple::Host;
use exact_kernel::MonospaceMeasurer;
use exact_runner::Event;
use serde_json::Value;

fn ops(batch: &str) -> Vec<Value> {
    let json: Value = serde_json::from_str(batch).unwrap();
    json["ops"].as_array().unwrap().clone()
}

fn prop_set(batch: &str, id: u32, key: &str) -> Option<Value> {
    ops(batch)
        .into_iter()
        .filter(|op| op["op"] == "props" && op["id"] == id)
        .filter_map(|op| op["set"].get(key).cloned())
        .next_back()
}

fn frame_of(batch: &str, id: u32) -> Option<(f64, f64, f64, f64)> {
    ops(batch)
        .into_iter()
        .find(|op| op["op"] == "frame" && op["id"] == id)
        .map(|op| {
            (
                op["x"].as_f64().unwrap(),
                op["y"].as_f64().unwrap(),
                op["w"].as_f64().unwrap(),
                op["h"].as_f64().unwrap(),
            )
        })
}

#[test]
fn fixed_emits_host_derived_props_viewport_frame_and_survives_prop_update() {
    let plan = contract::compile(
        r#"component App
  state alt = false
  state hide = false
  action toggleLabel
    alt = not alt
  action toggleHide
    hide = not hide
  view
    column width="100%"
      box testId="wrap" display=(hide ? "none" : "block")
        row testId="bar" position="fixed" left=0 right=0 bottom=0 height=48 aria-label=(alt ? "Updated" : "Initial")
          text "Docked"
      box testId="cb" translate="10px 0px" width=200 height=120
        box testId="badge" position="fixed" right=8 bottom=8 width=20 height=20
      button testId="labelBtn" press=toggleLabel height=44
        text "Label"
      button testId="hideBtn" press=toggleHide height=44
        text "Hide"
      box height=1500 width="100%"
"#,
    )
    .unwrap();
    let (mut host, first) = Host::boot(
        &plan.encode(),
        NoData,
        Box::new(MonospaceMeasurer::default()),
        390.0,
        600.0,
    )
    .unwrap();

    let wrap = view(&host, "wrap");
    let bar = view(&host, "bar");
    let cb = view(&host, "cb");
    let badge = view(&host, "badge");

    assert_eq!(
        prop_set(&first, bar, "fixedHost"),
        Some(Value::String(format!("viewport:{wrap}")))
    );
    assert_eq!(
        frame_of(&first, bar),
        Some((0.0, 552.0, 390.0, 48.0)),
        "bottom=0 viewport-fixed bar lands at viewport height (600 - 48 = 552)"
    );
    assert_eq!(
        prop_set(&first, badge, "fixedHost"),
        Some(Value::String(format!("cb:{cb}:{cb}")))
    );
    assert_eq!(
        frame_of(&first, badge),
        Some((172.0, 92.0, 20.0, 20.0)),
        "fixed badge frame is relative to its fixed containing block (200x120)"
    );

    // Updating an authored prop on the fixed node must not clear derived `fixedHost`.
    let updated = host.dispatch_at(view(&host, "labelBtn"), Event::Press, 0.0);
    let bar_props: Vec<Value> = ops(&updated)
        .into_iter()
        .filter(|op| op["op"] == "props" && op["id"] == bar)
        .collect();
    assert!(
        bar_props
            .iter()
            .any(|op| op["set"]["accessibilityLabel"] == "Updated"),
        "{bar_props:?}"
    );
    for op in &bar_props {
        let cleared = op["clear"].as_array().unwrap();
        assert!(
            !cleared
                .iter()
                .any(|k| k == "fixedHost" || k == "fixedHidden"),
            "authored prop update cleared fixed derived props: {op}"
        );
    }

    // Hiding an ancestor sets `fixedHidden: "true"` on the reparented fixed node.
    let hidden = host.dispatch_at(view(&host, "hideBtn"), Event::Press, 16.0);
    assert_eq!(
        prop_set(&hidden, bar, "fixedHidden"),
        Some(Value::String("true".into())),
        "hidden ancestor propagates fixedHidden to fixed overlay"
    );
}

#[test]
fn same_size_block_grant_and_cb_toggle_update_nested_fixed_host() {
    let plan = contract::compile(
        r#"component App
  state cb = false
  action toggleCb
    cb = not cb
  view
    box width=390 height=600
      box testId="route" width=390 height=600
        box testId="wrap" width=390 height=600 translate=(cb ? "0px 0px" : none)
          row testId="bar" position="fixed" left=0 right=0 bottom=0 height=48
            text "Docked"
          button testId="cbBtn" press=toggleCb height=44
            text "CB"
"#,
    )
    .unwrap();
    let (mut host, first) = Host::boot(
        &plan.encode(),
        NoData,
        Box::new(MonospaceMeasurer::default()),
        390.0,
        600.0,
    )
    .unwrap();

    let route = view(&host, "route");
    let wrap = view(&host, "wrap");
    let bar = view(&host, "bar");
    let expected_frame = (0.0, 552.0, 390.0, 48.0);
    assert_eq!(
        prop_set(&first, bar, "fixedHost"),
        Some(Value::String(format!("viewport:{wrap}")))
    );
    assert_eq!(frame_of(&first, bar), Some(expected_frame));

    // Granting a HostBlock whose size matches the viewport leaves `bar`'s geometry unchanged,
    // yet must still emit its updated `fixedHost` onto the block's holder.
    let same_size = exact_kernel::HostBlock {
        tactic: Default::default(),
        width: exact_kernel::BlockAxis::Is(390.0),
        height: exact_kernel::BlockAxis::Is(600.0),
    };
    let granted = host.set_blocks(&[(route, Some(same_size))]);
    assert_eq!(
        prop_set(&granted, bar, "fixedHost"),
        Some(Value::String(format!("block:{route}:{wrap}"))),
        "same-size block grant must refresh nested fixedHost: {granted}"
    );

    // Releasing that same-size HostBlock must restore `fixedHost` back to the viewport holder.
    let released = host.set_blocks(&[(route, None)]);
    assert_eq!(
        prop_set(&released, bar, "fixedHost"),
        Some(Value::String(format!("viewport:{wrap}"))),
        "same-size block release must refresh nested fixedHost: {released}"
    );

    // Toggling a zero-offset CSS fixed containing block at the same size must also refresh `fixedHost`.
    let with_cb = host.dispatch_at(view(&host, "cbBtn"), Event::Press, 16.0);
    assert_eq!(
        prop_set(&with_cb, bar, "fixedHost"),
        Some(Value::String(format!("cb:{wrap}:{wrap}"))),
        "same-size CSS CB addition must refresh nested fixedHost: {with_cb}"
    );
    let without_cb = host.dispatch_at(view(&host, "cbBtn"), Event::Press, 32.0);
    assert_eq!(
        prop_set(&without_cb, bar, "fixedHost"),
        Some(Value::String(format!("viewport:{wrap}"))),
        "same-size CSS CB removal must refresh nested fixedHost: {without_cb}"
    );
}
