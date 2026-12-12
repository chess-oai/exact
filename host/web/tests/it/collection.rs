//! The real Contract -> runner -> web batch/ABI path; no synchronous fake list.
use exact_runner::{CollectionFeedback, CollectionSnapshot, RowMeasurement};
use exact_web::{abi::Bridge, Host};

#[derive(Default)]
struct NoData;
impl exact_runner::DataSource for NoData {
    fn query(
        &mut self,
        source: &str,
        args: &[exact_runner::Value],
    ) -> Result<exact_runner::Value, exact_runner::DataError> {
        if source == "rows" {
            Ok(exact_runner::Value::list(
                (0..args
                    .first()
                    .and_then(exact_runner::Value::as_number)
                    .unwrap_or(1000.) as usize)
                    .map(|i| {
                        exact_runner::Value::record(vec![exact_runner::Value::Number(i as f64)])
                    })
                    .collect(),
            ))
        } else {
            Err(exact_runner::DataError::UnknownSource(source.into()))
        }
    }
}

fn plan() -> Vec<u8> {
    let source = r#"shape Row
  index: number
component App
  resource rows = rows() as shape Row[]
  state shown = true
  state rowHeight = 32
  state typed = ""
  action edit(value)
    typed = value
  action grow
    rowHeight = 64
  action hide
    shown = not shown
  view
    column
      button press=hide testId="hide"
        text "Hide"
      button press=grow testId="grow"
        text "Grow"
      text typed testId="echo"
      if shown
        list virtualized=true height=180 width=320 testId="list"
          for x in rows key=x.index
            column height=rowHeight
              input value=typed change=edit testId=`row-${x.index}` height=16
              text `${x.index}` height=16
"#;
    contract::compile(source).unwrap().encode()
}
fn facts(snapshot: &CollectionSnapshot) -> CollectionFeedback {
    CollectionFeedback {
        view: snapshot.view,
        revision: snapshot.revision,
        scroll_sequence: 1,
        offset: 3_000.0,
        port_cross: 320.0,
        port_main: 180.0,
        cross: 305.0,
        padding: [0.0; 2],
        focus_view: None,
        interaction_view: None,
        measurements: snapshot
            .rows
            .iter()
            .map(|row| RowMeasurement {
                view: row.view,
                epoch: row.epoch,
                size: 32.0,
            })
            .collect(),
    }
}
#[test]
fn geometry_commits_bounded_rows_and_metadata_after_extent_then_clears_on_unmount() {
    exact_web::link(exact_web_capabilities::ALL);
    let (mut host, first) = Host::boot(&plan(), NoData, Default::default(), "/").unwrap();
    let before = host.runner().collections().remove(0);
    assert_eq!(before.count, 1_000);
    assert!(before.rows.len() <= 16);
    assert!(
        first.rfind("\"op\":\"collections\"").unwrap() > first.find("\"op\":\"children\"").unwrap()
    );
    let batch = host.collection_feedback(&facts(&before).encode().unwrap());
    assert!(batch.contains("\"error\":null"), "{batch}");
    let after = host.runner().collections().remove(0);
    assert!(after.rows.len() <= 24, "{} rows", after.rows.len());
    assert!(after.rows.iter().any(|row| row.index > 80));
    assert!(
        batch.rfind("\"op\":\"collections\"").unwrap() > batch.find("\"op\":\"children\"").unwrap()
    );
    let kernel = host.runner().kernel();
    let hide = kernel
        .node_by_key(kernel.find_by_test_id("hide")[0])
        .unwrap()
        .id;
    let batch = host.dispatch_at(hide, exact_runner::Event::Press, 0.0);
    assert!(
        batch.contains("{\"op\":\"collections\",\"items\":[]}"),
        "{batch}"
    );
    assert!(host.runner().collections().is_empty());
}
#[test]
fn stale_and_malformed_feedback_do_not_emit_mutations_or_advance_the_clock() {
    exact_web::link(exact_web_capabilities::ALL);
    let (mut host, _) = Host::boot(&plan(), NoData, Default::default(), "/").unwrap();
    let bytes = facts(&host.runner().collections()[0]).encode().unwrap();
    host.collection_feedback(&bytes);
    let before = host.runner().collections();
    let stale = host.collection_feedback(&bytes);
    assert!(stale.contains("\"ops\":[]"), "{stale}");
    let bad = host.collection_feedback(&bytes[..bytes.len() - 1]);
    assert!(bad.contains("malformed collection feedback"), "{bad}");
    assert!(!bad.contains("\"accepted\":true"), "{bad}");
    assert!(bad.contains("\"ops\":[]"), "{bad}");
    assert_eq!(host.runner().collections(), before);
    assert_eq!(host.runner().now_ms(), 0.0);
}
#[test]
fn bridge_rejects_oversized_input_and_uses_the_common_le_decoder() {
    let plan = plan();
    exact_web::link(exact_web_capabilities::ALL);
    let (host, _) = Host::boot(&plan, NoData, Default::default(), "/").unwrap();
    let mut bridge = Bridge::new();
    exact_web::link(exact_web_capabilities::ALL);
    bridge.boot(&plan, NoData, 390.0, 844.0, "/");
    let bytes = facts(&host.runner().collections()[0]).encode().unwrap();
    bridge.advance(25.0, 0);
    bridge.input_write(&bytes);
    let len = bridge.collection_feedback(bytes.len() + 1);
    assert!(String::from_utf8_lossy(bridge.output_bytes(len as usize))
        .contains("collection input length"));
    assert!(String::from_utf8_lossy(bridge.output_bytes(len as usize)).contains("\"clock\":25"));
    let len = bridge.collection_feedback(bytes.len());
    let batch = String::from_utf8_lossy(bridge.output_bytes(len as usize));
    assert!(batch.contains("\"op\":\"collections\""), "{batch}");
    assert!(batch.contains("\"error\":null"), "{batch}");
}

#[test]
fn edge_action_receipts_and_refusal_keep_committed_feedback_in_the_host_batch() {
    struct RefusingData;
    impl exact_runner::DataSource for RefusingData {
        fn query(
            &mut self,
            source: &str,
            args: &[exact_runner::Value],
        ) -> Result<exact_runner::Value, exact_runner::DataError> {
            if args == [exact_runner::Value::Bool(true)] {
                return Err(exact_runner::DataError::BadArguments("edge refused".into()));
            }
            NoData.query(source, args)
        }
    }
    for refuse in [false, true] {
        let source = format!(
            r#"shape Row
  index: number
component App
  state refused = false
  state reached = false
  resource rows = rows(refused) as shape Row[]
  action end
    refused = {refuse}
    reached = true
  view
    column
      text (reached ? "edge committed" : "before") testId="status"
      list virtualized=true height=180 width=320 reachend=end
        for x in rows key=x.index
          text `${{x.index}}` height=32
"#
        );
        exact_web::link(exact_web_capabilities::ALL);
        let (mut host, boot) = Host::boot(
            &contract::compile(&source).unwrap().encode(),
            RefusingData,
            Default::default(),
            "/",
        )
        .unwrap();
        assert!(
            !boot.contains("reachend"),
            "runner edge must not attach a listener"
        );
        let before = host.runner().collections().remove(0);
        let mut feedback = facts(&before);
        feedback.offset = before.total_extent - 180.;
        let batch = host.collection_feedback(&feedback.encode().unwrap());
        let after = host.runner().collections().remove(0);
        assert_eq!(after.rows.last().unwrap().index, 999);
        for row in &after.rows {
            for id in [row.view, row.root] {
                assert!(
                    batch.contains(&format!("\"op\":\"create\",\"id\":{id},")),
                    "feedback create missing after edge action: {batch}"
                );
            }
        }
        assert!(batch.contains("\"op\":\"collections\""));
        assert!(batch.contains("\"accepted\":true"), "{batch}");
        assert_eq!(batch.contains("edge refused"), refuse);
        assert_eq!(
            host.runner().slot("reached"),
            Some(&exact_runner::Value::Bool(!refuse))
        );
        assert!(!host.runner().is_poisoned());
        if !refuse {
            assert!(batch.contains("edge committed"));
        }
        let mut repeat = facts(&after);
        repeat.scroll_sequence = 2;
        repeat.offset = feedback.offset;
        let batch = host.collection_feedback(&repeat.encode().unwrap());
        assert_eq!(batch.contains("edge refused"), refuse, "{batch}");
        assert!(batch.contains("\"accepted\":true"), "{batch}");
    }
}

#[test]
#[ignore = "build a pure Rust web dist with EXACT_WEB_LINK=all; set EXACT_COLLECTION_DIST and CHROME"]
fn real_browser_collection_feedback_and_navigation() {
    use std::{path::Path, process::Command};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = crate::TestDir::new("exact-collection-browser");
    // Bake the constant data: the carrier wasm supplies only the host, never a
    // fixture-specific data implementation or an authored scroll event handler.
    let baked = contract::bake(exact_plan::Plan::decode(&plan()).unwrap(), NoData).unwrap();
    std::fs::write(dir.join("app.plan"), baked.encode()).unwrap();
    let output = Command::new(std::env::var_os("BUN").unwrap_or_else(|| "bun".into()))
        .arg("host/web/tests/collection.mjs")
        .env("EXACT_COLLECTION_TEST", &*dir)
        .current_dir(root)
        .output()
        .unwrap();
    eprintln!("{}", String::from_utf8_lossy(&output.stdout));
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "build a pure Rust web dist with EXACT_WEB_LINK=all; set EXACT_COLLECTION_DIST and CHROME"]
fn real_browser_bidirectional_edges_and_state_only_deferral_become_idle() {
    use std::{path::Path, process::Command};
    let source = r#"shape Row
  index: number
component App
  state first = 0
  state ended = 0
  resource rows = rows(2) as shape Row[]
  action start
    if first > 0
      first = 0
  action end
    ended = ended + 1
    first = 6
  view
    column
      text `${first}` testId="steps"
      text `${ended}` testId="ends"
      list virtualized=true height=180 width=320 reachstart=start reachend=end testId="list"
        for x in rows key=x.index + first * 2
          text `${x.index + first * 2}` height=1
"#;
    for (case, source) in [
        ("bidirectional", source.to_owned()),
        (
            "state",
            source
                .replace("if first > 0\n      first = 0", "first = 1")
                .replace("    first = 6\n", "")
                .replace("key=x.index + first * 2", "key=x.index")
                .replace("`${x.index + first * 2}`", "`${x.index}`"),
        ),
    ] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let dir = crate::TestDir::new("exact-collection-edges");
        let baked = contract::bake(contract::compile(&source).unwrap(), NoData).unwrap();
        std::fs::write(dir.join("app.plan"), baked.encode()).unwrap();
        let output = Command::new(std::env::var_os("BUN").unwrap_or_else(|| "bun".into()))
            .arg("host/web/tests/collection.mjs")
            .env("EXACT_COLLECTION_TEST", &*dir)
            .env("EXACT_COLLECTION_EDGES", case)
            .current_dir(root)
            .output()
            .unwrap();
        eprintln!("{}", String::from_utf8_lossy(&output.stdout));
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
#[ignore = "build a pure Rust web dist with EXACT_WEB_LINK=all; set EXACT_COLLECTION_DIST and CHROME"]
fn real_browser_authored_jump_builds_its_rows_before_it_moves() {
    use std::{path::Path, process::Command};
    let source = r#"shape Row
  index: number
component App
  resource rows = rows() as shape Row[]
  state target = 0
  action go
    target = 20000
  view
    column
      button press=go testId="go"
        text "Go"
      list virtualized=true height=180 width=320 scrollTop=target testId="list"
        for x in rows key=x.index
          text `${x.index}` height=32
"#;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = crate::TestDir::new("exact-collection-jump");
    let baked = contract::bake(contract::compile(source).unwrap(), NoData).unwrap();
    std::fs::write(dir.join("app.plan"), baked.encode()).unwrap();
    let output = Command::new(std::env::var_os("BUN").unwrap_or_else(|| "bun".into()))
        .arg("host/web/tests/collection.mjs")
        .env("EXACT_COLLECTION_TEST", &*dir)
        .env("EXACT_COLLECTION_JUMP", "1")
        .current_dir(root)
        .output()
        .unwrap();
    eprintln!("{}", String::from_utf8_lossy(&output.stdout));
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn virtualized_list_suppresses_raw_css_align_content_while_plain_scroll_keeps_it() {
    exact_web::link(exact_web_capabilities::ALL);
    let source = r#"shape Row
  index: number
component App
  resource rows = rows(2) as shape Row[]
  view
    column width=300 height=400
      list virtualized=true align-content="end" height=200 testId="vlist"
        for x in rows key=x.index
          text `${x.index}` height=32
      scroll align-content="end" height=200 testId="plain"
        text "hello"
"#;
    let encoded = contract::compile(source).unwrap().encode();
    let (host, first) = Host::boot(&encoded, NoData, Default::default(), "/").unwrap();
    let k = host.runner().kernel();
    let id_of = |tid: &str| k.node_by_key(k.find_by_test_id(tid)[0]).unwrap().id;
    let vlist = id_of("vlist");
    let plain = id_of("plain");
    let batch: serde_json::Value = serde_json::from_str(&first).unwrap();
    let css_of = |target: u32| -> String {
        batch["ops"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|op| {
                matches!(op["op"].as_str(), Some("create" | "style")) && op["id"] == target
            })
            .filter_map(|op| op["css"].as_str())
            .collect()
    };
    let vlist_css = css_of(vlist);
    let plain_css = css_of(plain);
    assert!(
        !vlist_css.contains("align-content"),
        "virtualized list must not emit unsafe raw CSS align-content: {vlist_css}"
    );
    assert!(
        plain_css.contains("align-content:end"),
        "plain scroll keeps CSS align-content: {plain_css}"
    );
}

#[test]
fn visiblerangechange_omits_dom_handler_and_dispatches_via_collection_feedback() {
    exact_web::link(exact_web_capabilities::ALL);
    let source = r#"component App
  state start = -1
  state end = -1
  state calls = 0
  action shown(s: number, e: number)
    start = s
    end = e
    calls = calls + 1
  view
    column width=400 height=890
      text `${start}:${end}:${calls}` testId="status" height=40
      list virtualized=true height=850 estimated-item-height=170 visiblerangechange=shown testId="grid"
        for r in range(4000) key=r
          box height=170
            text `${r}`
"#;
    let encoded = contract::compile(source).unwrap().encode();
    let (mut host, first) = Host::boot(&encoded, NoData, Default::default(), "/").unwrap();
    assert!(
        !first.contains("\"visiblerangechange\""),
        "runner-only event must not emit a DOM event listener: {first}"
    );
    let mut seq = 0u64;
    let mut send = |host: &mut Host<NoData>, offset: f64, port_main: f64| {
        seq += 1;
        let snap = host.runner().collections().remove(0);
        let fb = CollectionFeedback {
            view: snap.view,
            revision: snap.revision,
            scroll_sequence: seq,
            offset,
            port_main,
            port_cross: 400.0,
            cross: 400.0,
            padding: [0.0; 2],
            focus_view: None,
            interaction_view: None,
            measurements: snap
                .rows
                .iter()
                .map(|row| RowMeasurement {
                    view: row.view,
                    epoch: row.epoch,
                    size: 170.0,
                })
                .collect(),
        };
        host.collection_feedback(&fb.encode().unwrap())
    };
    let status = |host: &Host<NoData>| {
        (
            host.runner().slot("start").unwrap().as_number().unwrap(),
            host.runner().slot("end").unwrap().as_number().unwrap(),
            host.runner().slot("calls").unwrap().as_number().unwrap(),
        )
    };
    let b1 = send(&mut host, 0.0, 850.0);
    assert!(b1.contains("\"error\":null"), "{b1}");
    assert_eq!(status(&host), (0.0, 5.0, 1.0));
    let b2 = send(&mut host, 1.0, 850.0);
    assert!(b2.contains("\"error\":null"), "{b2}");
    assert_eq!(status(&host), (0.0, 6.0, 2.0));
    // Sub-row scroll produces no DOM ops and no calls.
    for y in [10.0, 50.0, 100.0, 169.0] {
        let b = send(&mut host, y, 850.0);
        let v: serde_json::Value = serde_json::from_str(&b).unwrap();
        let dom_ops: Vec<_> = v["ops"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|op| op["op"] != "collections")
            .collect();
        assert!(dom_ops.is_empty(), "sub-row scroll emitted DOM ops: {b}");
    }
    assert_eq!(status(&host), (0.0, 6.0, 2.0));
    let b3 = send(&mut host, 170.0, 850.0);
    assert!(b3.contains("\"error\":null"), "{b3}");
    assert_eq!(status(&host), (1.0, 6.0, 3.0));
}
