//! The authored geometry rows `kept_geometry` sends though the presenter reads
//! sizes from a frame.

use super::*;
use exact_runner::{DataError, DataSource};

struct NoData;

impl DataSource for NoData {
    fn query(
        &mut self,
        source: &str,
        _: &[exact_plan::Value],
    ) -> Result<exact_plan::Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

fn style_of(source: &str, test_id: &str) -> serde_json::Value {
    let plan = contract::compile(source).unwrap().encode();
    let (host, _) = crate::Host::boot(
        &plan,
        NoData,
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        400.,
        800.,
    )
    .unwrap();
    let kernel = host.runner().kernel();
    let node = kernel
        .node_by_key(kernel.find_by_test_id(test_id)[0])
        .unwrap();
    serde_json::from_str(&style_json_for(&node, &Env::default()).0).unwrap()
}

/// A bar button's direct child face keeps its authored size on the wire: the
/// bar draws that face inside the button's box, where the replaced header
/// gives it no frame. A size outside a bar is still layout's alone.
#[test]
fn a_bar_face_buttons_child_keeps_its_authored_size() {
    let source = r#"component App
  view
    column
      header
        button testId="face" width=44 height=44
          image "symbol:star" testId="face-image" width=24 height=24
      image "symbol:star" testId="plain-image" width=24 height=24
"#;
    let face = style_of(source, "face-image");
    assert_eq!(face["width"], 24, "{face}");
    assert_eq!(face["height"], 24, "{face}");
    let plain = style_of(source, "plain-image");
    assert!(plain.get("width").is_none(), "{plain}");
    assert!(plain.get("height").is_none(), "{plain}");
}
