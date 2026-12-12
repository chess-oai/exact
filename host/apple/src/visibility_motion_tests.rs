//! CSS `visibility` in transitions and `@keyframes` on Apple (CSS Transitions 1 §7).
use super::*;
use exact_kernel::MonospaceMeasurer;
use exact_plan::Value;
use exact_runner::{DataError, Event};

#[derive(Clone, Default)]
struct NoData;
impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

const APP: &str = r##"keyframes blink
  from visibility="hidden"
  to visibility="visible"

component App
  state hidden = false
  state delayed = true
  state animating = false
  action toggleHide
    hidden = not hidden
  action showDelayed
    delayed = false
  action startAnim
    animating = true
  view
    column
      button press=toggleHide testId="hide-btn"
        text "Hide"
      button press=showDelayed testId="show-btn"
        text "Show"
      button press=startAnim testId="anim-btn"
        text "Anim"
      box testId="parent" width=120 height=60 background-color="#ff0000" visibility=(hidden ? "hidden" : "visible") transition="opacity 200ms linear, visibility 200ms linear" opacity=(hidden ? 0 : 1)
        box testId="child" width=40 height=20 background-color="#0000ff"
        box testId="keep" width=40 height=20 background-color="#00ff00" visibility="visible"
        text testId="para"
          text "inside" testId="run"
      box testId="delayed" width=80 height=30 background-color="#00ff00" visibility=(delayed ? "hidden" : "visible") transition="visibility 200ms linear 100ms"
      box testId="keyed" width=80 height=30 background-color="#0088ff" animation=(animating ? "blink 200ms linear forwards" : "none")
"##;

fn id(host: &Host<NoData>, test_id: &str) -> u32 {
    let k = host.runner.kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

fn boot() -> Host<NoData> {
    let plan = contract::compile(APP).unwrap().encode();
    Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        390.0,
        844.0,
    )
    .unwrap()
    .0
}

fn style_ops_visibility(batch: &str, view: u32) -> Vec<Option<String>> {
    let v: serde_json::Value = serde_json::from_str(batch).unwrap();
    v["ops"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|op| op["op"] == "style" && op["id"] == view)
        .map(|op| {
            op["style"]
                .get("visibility")
                .and_then(|s| s.as_str())
                .map(str::to_owned)
        })
        .collect()
}

fn mirror_hidden(host: &Host<NoData>, view: u32) -> bool {
    let style = &host.mirror.get(&view).unwrap().style;
    let v: serde_json::Value = serde_json::from_str(style).unwrap();
    v.get("visibility")
        .and_then(|s| s.as_str())
        .unwrap_or("visible")
        != "visible"
}

#[test]
fn visibility_transition_holds_without_premature_flip_and_propagates_to_descendants() {
    let mut host = boot();
    let parent = id(&host, "parent");
    let child = id(&host, "child");
    let keep = id(&host, "keep");
    let delayed = id(&host, "delayed");
    let keyed = id(&host, "keyed");

    assert!(!mirror_hidden(&host, parent));
    assert!(!mirror_hidden(&host, child));
    assert!(mirror_hidden(&host, delayed));

    // 1. Trigger visible -> hidden (200ms) at t = 100ms: NO premature "hidden" op!
    let start = host.dispatch_at(id(&host, "hide-btn"), Event::Press, 100.0);
    assert!(
        !style_ops_visibility(&start, parent)
            .iter()
            .any(|v| v.as_deref() == Some("hidden")),
        "no premature hidden op in start batch: {start}"
    );
    assert!(!mirror_hidden(&host, parent));
    assert!(!mirror_hidden(&host, child));

    // Mid-transition (t = 200ms): parent and inheriting child stay visible.
    host.tick(200.0);
    assert!(!mirror_hidden(&host, parent));
    assert!(!mirror_hidden(&host, child));
    assert!(!mirror_hidden(&host, keep));

    // End of transition (t = 310ms): parent and inheriting child flip hidden;
    // explicit visibility="visible" child stays visible!
    let end = host.tick(310.0);
    assert!(mirror_hidden(&host, parent));
    assert!(mirror_hidden(&host, child));
    assert!(!mirror_hidden(&host, keep));
    assert!(
        end.contains("\"paragraph\""),
        "paragraph re-emits inline runs when inherited visibility flips: {end}"
    );

    // 2. Delayed hidden -> visible (delay 100ms, duration 200ms).
    host.dispatch_at(id(&host, "show-btn"), Event::Press, 400.0);
    host.tick(450.0);
    assert!(
        mirror_hidden(&host, delayed),
        "stays hidden during 100ms delay"
    );
    host.tick(510.0);
    assert!(
        !mirror_hidden(&host, delayed),
        "flips visible right after delay"
    );
    host.tick(710.0);
    assert!(!mirror_hidden(&host, delayed));

    // 3. @keyframes animating visibility (hidden -> visible).
    host.dispatch_at(id(&host, "anim-btn"), Event::Press, 800.0);
    assert!(
        mirror_hidden(&host, keyed),
        "t=0 of hidden->visible keyframes is hidden"
    );
    host.tick(820.0);
    assert!(
        !mirror_hidden(&host, keyed),
        "t>0 of hidden->visible keyframes flips visible"
    );
}
