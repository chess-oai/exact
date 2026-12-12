//! LLP 1075.003 §9.10: a drawn face's box (a filled, fixed-size box with one
//! child: a title's avatar) carries its authored points as `faceBoxSize`,
//! since a header the bar replaces is laid out as `display: none`. The test
//! reads the box alone, so a box moved into a header, or nine wrappers deep,
//! keeps it; a box that stops being one loses it.

use exact_apple::Host;
use exact_kernel::MonospaceMeasurer;
use exact_runner::{DataError, DataSource, Event, Value};

struct NoData;
impl DataSource for NoData {
    fn query(&mut self, s: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(s.into()))
    }
}

/// The JSON object of the op for `id` in a batch, and its `props`.
fn props_of(batch: &str, id: u32) -> Option<serde_json::Value> {
    let v: serde_json::Value = serde_json::from_str(batch)
        .map_err(|e| eprintln!("not JSON: {e}"))
        .ok()?;
    v["ops"]
        .as_array()?
        .iter()
        .find(|op| op["id"] == id && op.get("props").is_some())
        .map(|op| op["props"].clone())
}

#[test]
fn a_face_box_carries_its_authored_size_and_loses_it() {
    let src = "component App\n  state wide = false\n  action widen\n    wide = not wide\n  view\n    column\n      header\n        row press=widen testId=\"go\"\n          column\n            column\n              column\n                column\n                  column\n                    column\n                      column\n                        column\n                          column width=(wide ? \"auto\" : 40) height=40 background-color=\"#dcfce7\" testId=\"avatar\"\n                            text \"MC\"\n          text \"Maya\" aria-level=2\n      column width=40 height=40 background-color=\"transparent\" testId=\"empty\"\n        text \"no fill\"\n      column width=40 height=40 testId=\"plain\"\n        text \"unstyled\"\n      column width=32 height=32 background-color=\"#e0e7ff\" testId=\"two\"\n        text \"AK\"\n        box width=8 height=8\n      column color=\"#123456\"\n        column width=28 height=28 background-color=\"currentcolor\" testId=\"current\"\n          text \"C\"\n      column width=10 height=10 background-color=\"#ff0000\" testId=\"dot\"\n";
    let plan = contract::bake(contract::compile(src).unwrap(), NoData).unwrap();
    let (mut host, first) = Host::boot(
        &plan.encode(),
        NoData,
        Box::new(MonospaceMeasurer::default()),
        402.0,
        874.0,
    )
    .unwrap();
    let id = |host: &Host<NoData>, t: &str| {
        let k = host.runner().kernel();
        k.node_by_key(k.find_by_test_id(t)[0]).unwrap().id
    };
    let avatar = id(&host, "avatar");
    let props = props_of(&first, avatar).expect("the avatar is created with props");
    assert_eq!(
        props["faceBoxSize"], "40x40",
        "nine wrappers below the header: {first}"
    );
    let empty =
        props_of(&first, id(&host, "empty")).expect("the unfilled box is created with props");
    assert!(
        empty.get("faceBoxSize").is_none(),
        "a transparent box is no face"
    );
    let plain =
        props_of(&first, id(&host, "plain")).expect("the unstyled box is created with props");
    assert!(
        plain.get("faceBoxSize").is_none(),
        "nor is a box with no background-color"
    );
    // A width that stops being authored points clears it.
    let go = id(&host, "go");
    let next = host.dispatch_at(go, Event::Press, 0.0);
    let v: serde_json::Value = serde_json::from_str(&next).unwrap();
    let cleared = v["ops"].as_array().unwrap().iter().any(|op| {
        op["op"] == "props"
            && op["id"] == avatar
            && op["clear"]
                .as_array()
                .is_some_and(|c| c.iter().any(|k| k == "faceBoxSize"))
    });
    assert!(cleared, "no longer a fixed box: {next}");
}

/// A bar item's drawn face (`ChipFace`, BarFaceIOS.swift): a header the bar
/// replaces is laid out as `display: none`, so the style a childless box is
/// sent carries its authored size, and a row's its authored gap; a box with
/// children, or a size the author did not write, sends neither.
#[test]
fn a_dots_authored_size_and_a_rows_gap_are_sent() {
    let src = "component App\n  view\n    column\n      header\n        button testId=\"chip\"\n          row gap=2 testId=\"row\"\n            box width=14 height=6 border-radius=2 background-color=\"#34c759\" testId=\"dot\"\n            text \"Clock\" font-size=12\n      column width=40 height=40 background-color=\"#dcfce7\" testId=\"parent\"\n        text \"MC\"\n      box background-color=\"#ff0000\" flex=1 testId=\"unsized\"\n";
    let plan = contract::bake(contract::compile(src).unwrap(), NoData).unwrap();
    let (host, first) = Host::boot(
        &plan.encode(),
        NoData,
        Box::new(MonospaceMeasurer::default()),
        402.0,
        874.0,
    )
    .unwrap();
    let id = |t: &str| {
        let k = host.runner().kernel();
        k.node_by_key(k.find_by_test_id(t)[0]).unwrap().id
    };
    let v: serde_json::Value = serde_json::from_str(&first).unwrap();
    let style = |id: u32| -> serde_json::Value {
        let op = v["ops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|op| op["op"] == "create" && op["id"] == id)
            .unwrap_or_else(|| panic!("no create for #{id}: {first}"));
        match &op["style"] {
            serde_json::Value::String(s) => serde_json::from_str(s).unwrap(),
            other => other.clone(),
        }
    };
    let dot = style(id("dot"));
    assert_eq!(
        (dot["width"].as_f64(), dot["height"].as_f64()),
        (Some(14.0), Some(6.0)),
        "{dot}"
    );
    assert_eq!(
        style(id("row"))["column_gap"].as_f64(),
        Some(2.0),
        "the row's gap"
    );
    let parent = style(id("parent"));
    assert!(
        parent.get("width").is_none(),
        "a box with children: its frame says ({parent})"
    );
    let bare = style(id("unsized"));
    assert!(bare.get("width").is_none(), "an unwritten size ({bare})");
}

/// An image's `faceBoxSize` reads its ancestors, so an image inside a box
/// moved into or out of a `<header>` re-reads it, not only an image that is
/// the moved box itself (LLP 1075.003 §9.10).
#[test]
fn an_image_inside_a_moved_row_re_reads_its_face_size() {
    let src = "component App\n  state inside = false\n  action move\n    inside = not inside\n  view\n    column\n      header\n        box id=\"in-header\" testId=\"inside\"\n      box id=\"outside\" testId=\"outside\"\n      button press=move testId=\"go\"\n        text \"Move\"\n      row portal=(inside ? \"in-header\" : \"outside\") testId=\"carrier\"\n        image \"symbol:star\" width=20 height=20 testId=\"icon\"\n";
    let plan = contract::bake(contract::compile(src).unwrap(), NoData).unwrap();
    let (mut host, first) = Host::boot(
        &plan.encode(),
        NoData,
        Box::new(MonospaceMeasurer::default()),
        402.0,
        874.0,
    )
    .unwrap();
    let id = |host: &Host<NoData>, t: &str| {
        let k = host.runner().kernel();
        k.node_by_key(k.find_by_test_id(t)[0]).unwrap().id
    };
    let icon = id(&host, "icon");
    let initial = props_of(&first, icon).expect("the icon is created with props");
    assert!(
        initial.get("faceBoxSize").is_none(),
        "an image outside a header carries no size: {first}"
    );
    let go = id(&host, "go");
    let into = host.dispatch_at(go, Event::Press, 0.0);
    let v: serde_json::Value = serde_json::from_str(&into).unwrap();
    let sized =
        v["ops"].as_array().unwrap().iter().any(|op| {
            op["op"] == "props" && op["id"] == icon && op["set"]["faceBoxSize"] == "20x20"
        });
    assert!(sized, "moved into the header: {into}");
    let out = host.dispatch_at(go, Event::Press, 0.0);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let cleared = v["ops"].as_array().unwrap().iter().any(|op| {
        op["op"] == "props"
            && op["id"] == icon
            && op["clear"]
                .as_array()
                .is_some_and(|c| c.iter().any(|k| k == "faceBoxSize"))
    });
    assert!(cleared, "moved out of the header: {out}");
}

/// LLP 1123 D5/D9: a face's size that reads a custom property declared on its
/// ancestor is resolved in the box's own environment (`env_of`), not the
/// document's default environment.
#[test]
fn a_faces_size_reads_the_boxes_own_inset() {
    let src = concat!(
        "component App\n  view\n    column --avatar-size=\"36px\"\n",
        "      column width=\"var(--avatar-size)\" ",
        "height=\"var(--avatar-size)\" background-color=\"#dcfce7\" testId=\"avatar\"\n",
        "        text \"MC\"\n",
    );
    let plan = contract::bake(contract::compile(src).unwrap(), NoData).unwrap();
    let (host, first) = Host::boot(
        &plan.encode(),
        NoData,
        Box::new(MonospaceMeasurer::default()),
        402.0,
        874.0,
    )
    .unwrap();
    let k = host.runner().kernel();
    let avatar = k.node_by_key(k.find_by_test_id("avatar")[0]).unwrap().id;
    let props = props_of(&first, avatar).expect("the avatar is created with props");
    assert_eq!(props["faceBoxSize"], "36x36", "{first}");
}

/// #3417: a bar button's badge box carries its authored sizing and corner rows
/// across `Bridge::press_face` without widening badge admission on non-bar headers,
/// non-box controls, or panel tabs.
#[test]
fn a_bar_buttons_badge_box_carries_its_authored_geometry() {
    let src = r##"
component App
  view
    column
      header
        text "Home" role="heading" aria-level=1
        button popovertarget="filters" aria-label="Filters" aria-pressed=true buttonStyle="glass" testId="filter"
          image "symbol:filter"
          box width=6 height=6 border-radius=3 background-color="#ff00ff"
        button press=noop aria-label="Bounded" buttonStyle="glass" testId="bounded"
          image "symbol:filter"
          box width="50%" max-width=4 aspect-ratio=1 background-color="#ff0000" aria-hidden=true
            text "7"
        button press=noop aria-label="Described" buttonStyle="glass" testId="described"
          image "symbol:filter"
          box width=20 background-color="#ff0000"
            text "3" aria-label="three active filters"
        link href="/inbox" aria-label="Inbox 10"
          image "symbol:filter"
          box width=20 background-color="red" testId="link-badge"
            text "1"
        column popover="auto" id="filters" role="menu" aria-label="Filters"
          button press=noop
            text "Item"
      header appearance="none"
        button press=noop testId="in-page-grad"
          image "symbol:filter"
          box width=6 height=6 background-image="linear-gradient(180deg, #ff0000, #0000ff)"
      row role="tablist"
        button role="tab" aria-controls="panel-a" press=noop testId="tab-outline"
          image "symbol:filter"
          box border="1px solid red"
      column role="tabpanel" id="panel-a"
        text "Panel"
  action noop
    let _ = 0
"##;
    let plan = contract::compile(src).unwrap().encode();
    let mut bridge: exact_apple::abi::Bridge<NoData> = exact_apple::abi::Bridge::new();
    let len = bridge.boot(&plan, NoData, exact_apple::abi::Hooks::none(), 402.0, 874.0);
    let first: serde_json::Value =
        serde_json::from_slice(bridge.output_bytes(len as usize)).unwrap();
    let op_of = |tid: &str| -> serde_json::Value {
        first["ops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|op| op["op"] == "create" && op["props"]["testId"] == tid)
            .unwrap_or_else(|| panic!("no {tid}: {first}"))
            .clone()
    };
    let mut face = |tid: &str| -> serde_json::Value {
        let id = op_of(tid)["id"].as_u64().unwrap() as u32;
        let n = bridge.press_face(id);
        serde_json::from_slice(bridge.output_bytes(n as usize)).unwrap()
    };

    let dot = face("filter");
    let dot_style = &dot["itemBadge"]["style"];
    assert_eq!(dot_style["width"], 6, "{dot}");
    assert_eq!(dot_style["height"], 6, "{dot}");
    assert_eq!(dot_style["border_radius_top_left"], 3, "{dot}");
    assert!(dot["itemBadge"].get("accessibilityText").is_none(), "{dot}");

    let bounded = face("bounded");
    let bounded_style = &bounded["itemBadge"]["style"];
    assert_eq!(bounded_style["width"]["pct"], 50, "{bounded}");
    assert_eq!(bounded_style["max_width"], 4, "{bounded}");
    assert_eq!(
        bounded_style["aspect_ratio"],
        serde_json::json!([1, 0]),
        "{bounded}"
    );
    assert_eq!(bounded["itemBadge"]["text"], "7", "{bounded}");
    assert!(
        bounded["itemBadge"]["accessibilityText"].is_null(),
        "{bounded}"
    );

    let described = face("described");
    assert_eq!(described["itemBadge"]["text"], "3", "{described}");
    assert_eq!(
        described["itemBadge"]["accessibilityText"], "three active filters",
        "{described}"
    );

    let link_badge = op_of("link-badge");
    let link_style: serde_json::Value = match &link_badge["style"] {
        serde_json::Value::String(s) => serde_json::from_str(s).unwrap(),
        other => other.clone(),
    };
    assert_eq!(link_style["width"], 20, "{link_badge}");

    // Regressions guarded against origin/main: neither an in-page gradient box nor a
    // border-only panel tab is promoted to a native control.
    assert_eq!(op_of("in-page-grad")["kind"], "button");
    assert_eq!(op_of("tab-outline")["kind"], "button");

    // A progress child with a shadow inside a glass bottom-toolbar button is refused with
    // `lower-button-style`, while the same toolbar with a filled badge box compiles cleanly.
    let toolbar_fixture = |child: &str| {
        format!(
            r##"
component App
  view
    main navigationKey="home"
      column navigationKey="home"
        row role="toolbar" toolbarPlacement="bottom"
          button buttonStyle="glass" aria-label="Filter" press=noop
            image "symbol:filter"
            {child}
  action noop
    let _ = 0
"##
        )
    };
    let valid_toolbar = toolbar_fixture(r##"box width=6 height=6 background-color="#ff00ff""##);
    assert!(
        contract::compile(&valid_toolbar).is_ok(),
        "filled badge box in a glass bottom-toolbar button should compile: {:?}",
        contract::compile(&valid_toolbar).err()
    );
    let err = contract::compile(&toolbar_fixture(
        r##"progress box-shadow="0 1px 2px black""##,
    ))
    .expect_err("progress child with box-shadow must not be admitted as a bar badge");
    assert_eq!(
        err.id, "lower-button-style",
        "progress child must fail with lower-button-style, got {}: {}",
        err.id, err.message
    );
    assert!(
        err.message.contains("progress") || err.message.contains("face"),
        "expected face refusal for progress child, got: {}",
        err.message
    );
}

/// A header's sized image is the title's mark, and a header the bar replaces
/// is laid out as `display: none`: its authored points cross as
/// `faceBoxSize`, where the bar draws it at that size. A page's image is laid
/// out and needs none.
#[test]
fn a_headers_sized_image_carries_its_points() {
    let src = "component App\n  view\n    column\n      header\n        row backgroundMaterial=\"glass\" height=44 display=\"flex\" flex-direction=\"row\"\n          image \"symbol:sf/checkmark.seal.fill\" width=32 height=32 testId=\"mark\"\n          text \"Studio\" role=\"heading\" aria-level=2\n      image \"symbol:sf/checkmark.seal.fill\" width=24 height=24 testId=\"page-mark\"\n";
    let plan = contract::bake(contract::compile(src).unwrap(), NoData).unwrap();
    let (host, first) = Host::boot(
        &plan.encode(),
        NoData,
        Box::new(MonospaceMeasurer::default()),
        402.0,
        874.0,
    )
    .unwrap();
    let id = |t: &str| {
        let k = host.runner().kernel();
        k.node_by_key(k.find_by_test_id(t)[0]).unwrap().id
    };
    let mark = props_of(&first, id("mark")).expect("the mark is created with props");
    assert_eq!(mark["faceBoxSize"], "32x32", "{first}");
    let page = props_of(&first, id("page-mark")).expect("the page image is created with props");
    assert!(
        page.get("faceBoxSize").is_none(),
        "a page's image is laid out: {first}"
    );
}
