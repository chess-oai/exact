//! LLP 1055.000 D5 on Apple: a box's `transform` transitions and `@keyframes`
//! are sampled per frame and delivered via `style` ops as `[a,b,c,d,e,f]` in
//! `f64` (omitted when `none`, zero matrix when singular), while keeping
//! `translate`/`rotate`/`scale` out of Core Animation whenever `transform`
//! moves on the box.
use super::super::*;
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

fn id(host: &Host<NoData>, test_id: &str) -> u32 {
    let k = host.runner.kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

/// The `transform` entry of the last style op for `view` in a batch:
/// `Some(None)` for a style op without `"transform"`, `None` for no style op.
fn transform_of(batch: &str, view: u32) -> Option<Option<[f64; 6]>> {
    let v: serde_json::Value = serde_json::from_str(batch).unwrap();
    v["ops"]
        .as_array()?
        .iter()
        .rev()
        .find(|op| op["op"] == "style" && op["id"] == view)
        .map(|op| {
            op["style"].get("transform").map(|t| {
                let arr = t.as_array().expect("6-element matrix");
                assert_eq!(arr.len(), 6);
                [
                    arr[0].as_f64().unwrap(),
                    arr[1].as_f64().unwrap(),
                    arr[2].as_f64().unwrap(),
                    arr[3].as_f64().unwrap(),
                    arr[4].as_f64().unwrap(),
                    arr[5].as_f64().unwrap(),
                ]
            })
        })
}

const TRANSITION_APP: &str = r##"component A
  state tilted = false
  action toggle
    tilted = not tilted
  view
    column
      button press=toggle testId="go"
        text "Go"
      box testId="card" width=120 height=60 background-color="#2563eb" transform=(tilted ? "skewX(-6deg) scaleY(1.1)" : "none") transition="transform 1s linear"
"##;

#[test]
fn box_transform_transition_sends_f64_matrix_and_clears_to_none() {
    let plan = contract::compile(TRANSITION_APP).unwrap().encode();
    let (mut host, _) = Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        390.0,
        844.0,
    )
    .unwrap();
    let card = id(&host, "card");
    host.dispatch_at(id(&host, "go"), Event::Press, 100.0);
    let mid = host.tick(600.0);
    let m = transform_of(&mid, card)
        .expect("style op at midpoint")
        .expect("sheared matrix");
    let expected_c = 1.05 * (-3.0_f64).to_radians().tan();
    assert!((m[0] - 1.0).abs() < 1e-6 && m[1].abs() < 1e-6, "{m:?}");
    assert!((m[2] - expected_c).abs() < 1e-5, "{m:?}");
    assert!((m[3] - 1.05).abs() < 1e-5, "{m:?}");

    let end = host.tick(1200.0);
    let m_end = transform_of(&end, card)
        .expect("style op at end")
        .expect("final matrix");
    assert!((m_end[3] - 1.1).abs() < 1e-5, "{m_end:?}");

    // Toggle back to `none`: midpoint shears halfway back, end omits `"transform"`.
    host.dispatch_at(id(&host, "go"), Event::Press, 1300.0);
    let back_mid = host.tick(1800.0);
    let m_back = transform_of(&back_mid, card)
        .expect("style op returning")
        .expect("halfway back");
    assert!((m_back[3] - 1.05).abs() < 1e-5, "{m_back:?}");

    let back_end = host.tick(2400.0);
    assert_eq!(
        transform_of(&back_end, card),
        Some(None),
        "returning to none omits transform key"
    );
}

const AWNING_APP: &str = r##"keyframes awning
  from transform="skewX(-3deg) scaleY(1.06)"
  to transform="none"

keyframes squash
  from transform="scale(0)"
  to transform="scale(1)"

component A
  state count = 0
  action bump
    count = count + 1
  view
    column
      button press=bump testId="bump"
        text `count: ${count}`
      box testId="awning" width=120 height=60 background-color="#2563eb" animation="awning 1s linear both"
        text `${count}`
      box testId="squash" width=120 height=60 background-color="#ef4444" animation="squash 1s linear both"
"##;

#[test]
fn box_transform_keyframes_emit_matrix_singular_zero_and_survive_unrelated_commit() {
    let plan = contract::compile(AWNING_APP).unwrap().encode();
    let (mut host, boot_batch) = Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        390.0,
        844.0,
    )
    .unwrap();
    let awning = id(&host, "awning");
    let squash = id(&host, "squash");
    // At t = 0, `squash` is at `scale(0)` -> singular zero matrix.
    let z = transform_of(&boot_batch, squash)
        .expect("boot style op for squash")
        .expect("zero matrix for scale(0)");
    assert_eq!(z, [0.0; 6]);

    // At t = 500ms, `awning` is at skewX(-1.5deg) scaleY(1.03), and `squash` is scale(0.5).
    let mid = host.tick(500.0);
    let m = transform_of(&mid, awning)
        .expect("awning midpoint style op")
        .expect("awning midpoint matrix");
    assert!(
        (m[2] - 1.03 * (-1.5_f64).to_radians().tan()).abs() < 1e-5,
        "{m:?}"
    );
    assert!((m[3] - 1.03).abs() < 1e-5, "{m:?}");
    let s = transform_of(&mid, squash)
        .expect("squash midpoint style op")
        .expect("squash midpoint matrix");
    assert!(
        (s[0] - 0.5).abs() < 1e-5 && (s[3] - 0.5).abs() < 1e-5,
        "{s:?}"
    );

    // An unrelated commit at t = 500ms does not clobber the animated transform.
    let commit = host.dispatch_at(id(&host, "bump"), Event::Press, 500.0);
    if let Some(tf) = transform_of(&commit, awning) {
        let m2 = tf.expect("must keep presented matrix across unrelated commit");
        assert!((m2[3] - 1.03).abs() < 1e-5, "{m2:?}");
    }

    // At t = 1000ms, `awning` finishes at `none` (omits `"transform"`).
    let end = host.tick(1000.0);
    assert_eq!(transform_of(&end, awning), Some(None));
}

#[test]
fn box_transform_animation_prevents_ca_lowering_of_translate() {
    let source = r##"keyframes combo
  from translate="0px 0px" transform="none"
  to translate="40px 0px" transform="skewX(-6deg)"

component A
  view
    box testId="combo" width=100 height=60 background-color="#2563eb" animation="combo 1s linear both"
"##;
    let plan = contract::compile(source).unwrap().encode();
    let (host, _) = Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        390.0,
        844.0,
    )
    .unwrap();
    let combo = id(&host, "combo");
    let key = exact_kernel::motion::motion_node(host.runner.kernel().node(combo).unwrap().key);
    assert!(
        host.engine.node_sampled(key),
        "box animating transform alongside translate must stay sampled, not CA-lowered"
    );
}
