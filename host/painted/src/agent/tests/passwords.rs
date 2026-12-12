use super::*;

#[test]
fn a_password_value_is_masked_in_every_reply() {
    let plan = contract::compile(
        r#"component App
  state secret = ""
  state draft = ""
  state publicText = "visible"
  action onInput(v: string)
    secret = v
  action keep(v: string)
    draft = v
  view
    column width=300
      input type="password" value=secret input=onInput testId="bound" height=24
      input type="password" input=keep testId="loose" height=24
      input type="password" testId="empty" height=24
"#,
    )
    .unwrap();
    let bytes = contract::bake(plan, ()).unwrap().encode();
    let (mut p, _) = Presenter::boot_with(
        &bytes,
        (),
        (300.0, 300.0),
        1.0,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    let tree: serde_json::Value =
        serde_json::from_str(&handle(&mut p, r#"{"op":"tree"}"#)).unwrap();
    let id = |name: &str| {
        tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["props"]["testId"] == name)
            .unwrap()["id"]
            .as_u64()
            .unwrap()
    };
    let (bound, loose, empty) = (id("bound"), id("loose"), id("empty"));
    for (field, text) in [(bound, "hunter2"), (loose, "draft-only")] {
        let reply = handle(
            &mut p,
            &format!(r#"{{"op":"type","id":{field},"text":"{text}"}}"#),
        );
        assert!(reply.contains(r#""value":"•••""#), "{reply}");
    }
    let tree = handle(&mut p, r#"{"op":"tree"}"#);
    assert!(
        !tree.contains("hunter2") && !tree.contains("draft-only"),
        "{tree}"
    );
    let value = |id: u64| -> serde_json::Value {
        let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
        tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == id)
            .unwrap()["props"]["value"]
            .clone()
    };
    assert_eq!(value(bound), "•••");
    assert_eq!(value(loose), "•••");
    // An empty field shows that it is empty.
    assert!(value(empty).is_null() || value(empty) == "", "{tree}");
    // `layout <field>`'s runner half too.
    let node = handle(&mut p, &format!(r#"{{"op":"node","id":{bound}}}"#));
    assert!(
        node.contains(r#""value":"•••""#) && !node.contains("hunter2"),
        "{node}"
    );
    let request = r#"{"op":"state","passwords":["visible"]}"#;
    let state = |reply: String| serde_json::from_str::<serde_json::Value>(&reply).unwrap();
    let assert_masked = |reply| {
        let slots = &state(reply)["slots"];
        assert_eq!(slots["secret"], "•••");
        assert_eq!(slots["draft"], "•••");
        assert_eq!(slots["publicText"], "visible");
    };
    assert_masked(handle(&mut p, request));
    for request in [
        request,
        r#"{"op":"state","\u0072eveal":true}"#,
        r#"{"op":"state","reveal":false,"reveal":true}"#,
    ] {
        assert_masked(crate::agent::attached::passive(&mut p, request));
    }
    let refused = crate::agent::attached::passive(&mut p, r#"{"op":"state","reveal":true}"#);
    assert!(refused.starts_with(r#"{"error":"unsupported"#), "{refused}");
    let revealed: serde_json::Value =
        serde_json::from_str(&handle(&mut p, r#"{"op":"state","reveal":true}"#)).unwrap();
    assert_eq!(revealed["slots"]["secret"], "hunter2");
    assert_eq!(revealed["slots"]["draft"], "draft-only");

    // Host-appended sections (`storage.store`) mask matching live password
    // values (both bound and unbound editor text) and leave other stores alone.
    for secret in ["hunter2", "draft-only"] {
        let masked_store = state(handle_state(&mut p, request, Some(secret)));
        assert_eq!(masked_store["storage"]["store"], "•••", "{secret}");
        let revealed_store = state(handle_state(
            &mut p,
            r#"{"op":"state","reveal":true}"#,
            Some(secret),
        ));
        assert_eq!(revealed_store["storage"]["store"], secret);
    }
    let plain_store = state(handle_state(&mut p, request, Some("visible")));
    assert_eq!(plain_store["storage"]["store"], "visible");
}
