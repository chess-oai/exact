//! Apple Rust host scene serialization and event dispatch tests for SVG shape
//! `focus=`, `blur=`, and `tabindex` (LLP 1055.000 D17).

use crate::host::Host;
use exact_kernel::MonospaceMeasurer;

fn svg_scene(reply: &str) -> serde_json::Value {
    let v: serde_json::Value = serde_json::from_str(reply).unwrap();
    v["ops"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|o| o["op"] == "svg")
        .expect("svg op")["scene"]
        .clone()
}

#[test]
fn svg_focus_blur_tabindex_and_use_isolation_scene_metadata() {
    let src = r##"component App
  state log = ""
  state dynTab = 0
  action onFocus(tag: string)
    log = `${log}[F:${tag}]`
  action onBlur(tag: string)
    log = `${log}[B:${tag}]`
  action onPress(tag: string)
    log = `${log}[P:${tag}]`
  action hideDyn
    dynTab = -1
  view
    column
      svg width=160 height=120 viewBox="0 0 160 120"
        defs
          circle id="def-c" testId="def-c" cx=10 cy=10 r=8 fill="#999999" tabindex=0 focus=onFocus("def") blur=onBlur("def")
          rect id="sym-box" testId="sym-box" x=0 y=0 width=20 height=20 fill="#8b5cf6" tabindex=0 focus=onFocus("sym") blur=onBlur("sym")
        path id="tri-a" testId="tri-a" d="M10 10 L90 10 L90 90 Z" fill="#2563eb" tabindex=0 focus=onFocus("a") blur=onBlur("a") press=onPress("a")
        path id="tri-b" testId="tri-b" d="M10 10 L10 90 L90 90 Z" fill="#16a34a" tabindex=-1 focus=onFocus("b") blur=onBlur("b")
        circle id="dyn" testId="dyn" cx=120 cy=30 r=14 fill="#f59e0b" tabindex=dynTab focus=onFocus("dyn")
        use id="used" testId="used" href="#sym-box" x=110 y=70 tabindex=2 focus=onFocus("u") blur=onBlur("u") press=onPress("u")
        text "Slice" id="lbl" testId="lbl" textX=10 textY=112 fill="#111111" tabindex=0 focus=onFocus("txt")
        rect id="gone" testId="gone" x=0 y=0 width=10 height=10 fill="#ef4444" display="none" tabindex=0 focus=onFocus("gone")
      button "HideDyn" testId="hide-dyn" press=hideDyn
      text log testId="log"
"##;
    let bytes = contract::compile(src).unwrap().encode();
    let (mut host, reply) = Host::boot(
        &bytes,
        (),
        Box::new(MonospaceMeasurer::default()),
        200.,
        200.,
    )
    .unwrap();
    let sc = svg_scene(&reply);
    let els = sc["els"].as_array().expect("els array");
    // Only rendered shapes appear: tri-a, tri-b, dyn, used, lbl (not def-c, sym-box, or display:none gone).
    let tids: Vec<Option<&str>> = els.iter().map(|e| e["tid"].as_str()).collect();
    assert_eq!(
        tids,
        vec![
            Some("tri-a"),
            Some("tri-b"),
            Some("dyn"),
            Some("used"),
            Some("lbl")
        ],
        "rendered interactive elements: {sc}"
    );

    let tri_a = &els[0];
    assert_eq!(tri_a["eid"], "tri-a");
    assert_eq!(tri_a["ti"], 0);
    assert_eq!(tri_a["h"], 1);
    assert_eq!(tri_a["fc"], 1);
    assert_eq!(tri_a["blh"], 1);

    let tri_b = &els[1];
    assert_eq!(tri_b["eid"], "tri-b");
    assert_eq!(tri_b["ti"], -1);
    assert!(tri_b["h"].is_null());
    assert_eq!(tri_b["fc"], 1);
    assert_eq!(tri_b["blh"], 1);

    // `<use>` carries its own focus/tabindex metadata, while its cloned shadow child carries none.
    let used = &els[3];
    assert_eq!(used["eid"], "used");
    assert_eq!(used["ti"], 2);
    assert_eq!(used["h"], 1);
    assert_eq!(used["fc"], 1);
    assert_eq!(used["blh"], 1);
    let shadow_children = used["c"].as_array().expect("use shadow children");
    assert_eq!(shadow_children.len(), 1);
    for key in ["h", "hv", "fc", "blh", "ti", "eid", "tid"] {
        assert!(
            shadow_children[0][key].is_null(),
            "shadow child must not leak {key}: {}",
            shadow_children[0]
        );
    }

    // `<text>` carries its accessible label in `"lb"`.
    assert_eq!(els[4]["lb"], "Slice");

    // Dispatching focus, press, and blur events on an SVG element's node id updates app state.
    let tri_a_id = tri_a["n"].as_u64().unwrap() as u32;
    let _ = host.dispatch(tri_a_id, exact_runner::Event::Focus);
    let _ = host.dispatch(tri_a_id, exact_runner::Event::Press);
    let _ = host.dispatch(tri_a_id, exact_runner::Event::Blur);
    let log_text = |h: &Host<()>| -> String {
        let k = h.runner().kernel();
        let key = k.find_by_test_id("log")[0];
        k.node_by_key(key)
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text)
            .unwrap_or("")
            .to_string()
    };
    assert_eq!(log_text(&host), "[F:a][P:a][B:a]");

    // Updating dynamic `tabindex` re-emits the scene with the new `"ti"` value.
    let hide_id = {
        let k = host.runner().kernel();
        k.node_by_key(k.find_by_test_id("hide-dyn")[0]).unwrap().id
    };
    let next = host.dispatch(hide_id, exact_runner::Event::Press);
    let next_sc = svg_scene(&next);
    assert_eq!(next_sc["els"][2]["tid"], "dyn");
    assert_eq!(next_sc["els"][2]["ti"], -1);
}
