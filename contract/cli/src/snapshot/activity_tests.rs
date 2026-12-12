use super::*;
use crate::{manifest::Activity, Manifest};
use serde_json::{json, Value};

// Deliberately accepts only the schema vocabulary the state emitter promises.
fn conforms(value: &Value, schema: &Value) -> bool {
    for key in schema.as_object().unwrap().keys() {
        assert!(
            [
                "$schema",
                "type",
                "enum",
                "anyOf",
                "properties",
                "required",
                "additionalProperties",
                "items"
            ]
            .contains(&key.as_str()),
            "uncovered schema keyword: {key}"
        );
    }
    if let Some(choices) = schema.get("anyOf") {
        return choices
            .as_array()
            .unwrap()
            .iter()
            .any(|s| conforms(value, s));
    }
    if let Some(choices) = schema.get("enum") {
        if !choices.as_array().unwrap().contains(value) {
            return false;
        }
    }
    match schema["type"].as_str().unwrap() {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "number" => value.is_number(),
        "string" => value.is_string(),
        "array" => value
            .as_array()
            .is_some_and(|items| items.iter().all(|v| conforms(v, &schema["items"]))),
        "object" => value.as_object().is_some_and(|object| {
            schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .all(|key| object.contains_key(key.as_str().unwrap()))
                && object
                    .iter()
                    .all(|(key, value)| match schema["properties"].get(key) {
                        Some(s) => conforms(value, s),
                        None => schema["additionalProperties"] != false,
                    })
        }),
        unknown => panic!("uncovered schema type: {unknown}"),
    }
}

fn activity() -> Activity {
    Activity {
        kind: "train".into(),
        component: "Activity".into(),
        state: "State".into(),
        preview: json!({"title":"Next train"}),
        title: None,
        description: None,
        push: true,
        frequent: false,
        android: None,
    }
}

fn source(leaf: &str) -> String {
    format!("shape State\n  title: string\nshape Size\n  width: number\n  height: number\ncomponent App\n  view\n    text \"app\"\ncomponent Activity\n  props\n    title: string\n  inject\n    snapshot_viewport: Size\n  view\n    view slot=\"lockScreen\"\n      {leaf}\n    view slot=\"compactLeading\"\n      text title\n    view slot=\"compactTrailing\"\n      text title\n    view slot=\"minimal\"\n      text title\n    view slot=\"expanded\"\n      view slot=\"leading\"\n        text title\n      view slot=\"trailing\"\n        text title\n      view slot=\"center\"\n        text title\n      view slot=\"bottom\"\n        text snapshot_viewport.width.toString()\n")
}

#[test]
fn one_activity_plan_has_all_placements_and_no_refresh() {
    let src = source("text title");
    let p = compile_activity(&src, &activity()).unwrap();
    assert!(p.snapshot_refresh.is_none() && p.actions.is_empty() && p.timers.is_empty());
    assert_eq!(
        p.slots
            .iter()
            .filter(|s| p.str(s.name) == STATE_SLOT)
            .count(),
        1
    );
    assert_eq!(
        p.activity_slots
            .iter()
            .map(|s| p.str(s.name))
            .collect::<Vec<_>>(),
        exact_plan::ACTIVITY_PLACEMENTS
    );
    assert_eq!(p.resources.len(), 1);
    assert_eq!(p.str(p.resources[0].source), "exactViewport");
    assert_eq!(
        exact_plan::Plan::decode_snapshot(&p.encode(), "train").unwrap(),
        p
    );
    assert_eq!(
        exact_plan::Plan::decode(&p.encode()),
        Err(exact_plan::PlanError::WrongEntry)
    );
    let mut bad = p.clone();
    bad.activity_slots[1].root = bad.activity_slots[0].root;
    assert!(exact_plan::Plan::decode_snapshot(&bad.encode(), "train").is_err());
    let mut bad = p.clone();
    bad.activity_slots.clear();
    assert!(exact_plan::Plan::decode_snapshot(&bad.encode(), "train").is_err());
    let mut entries = std::collections::BTreeMap::new();
    entries.insert(
        "train".into(),
        Entry {
            declaration: Declaration::Activity(activity()),
            plan: p,
        },
    );
    check_refreshes(&entries, &mut ()).unwrap();
    let app = crate::compile(&src).unwrap();
    let declared: &exact_plan::Plan = &source_plan(&entries, &app).unwrap();
    assert!(std::ptr::eq(declared, &app));
}

#[test]
fn a_single_session_relayouts_slots_at_their_own_proposed_width() {
    use exact_kernel::{Kernel, Offer, PropId};
    use exact_runner::{Runner, Viewport};
    let src = source("text title").replace(
        "text snapshot_viewport.width.toString()",
        "text snapshot_viewport.width.toString() testId=\"region-width\"",
    );
    let plan = compile_activity(&src, &activity()).unwrap();
    let mut session = Runner::boot(
        plan,
        (),
        Kernel::with_monospace(),
        Viewport::sized(338., 200.),
        "/",
    )
    .unwrap();
    let root = session.roots()[0];
    for width in [22., 109., 165., 338.] {
        session.set_viewport(width, 200.).unwrap();
        session
            .kernel_mut()
            .compute_layout(root, Offer::definite(width as f32, 200.))
            .unwrap();
        let key = session.kernel().find_by_test_id("region-width")[0];
        assert_eq!(
            session
                .kernel()
                .node_by_key(key)
                .unwrap()
                .props
                .str(PropId::Text),
            Some(width.to_string().as_str())
        );
        let children = session.kernel().node(root).unwrap().children();
        assert_eq!(children.len(), 8);
        // Each placement root is an absolutely positioned box at the region's
        // top left (LLP 1126.001 WP10): the Lock Screen and the expanded
        // bottom (the first and the last) take the region through `right:
        // 0`, the others CSS 2.1 §10.3.7's shrink-to-fit width.
        for (i, child) in children.into_iter().enumerate() {
            let fills = i == 0 || i == 7;
            session.set_viewport(width, 200.).unwrap();
            session
                .kernel_mut()
                .compute_layout(root, Offer::definite(width as f32, 200.))
                .unwrap();
            let key = session.kernel().node(child).unwrap().key;
            let fit = session.kernel_mut().fit_content_height(key).unwrap();
            assert!(fit.is_finite() && fit > 0.);
            session.set_viewport(width, fit as f64).unwrap();
            session
                .kernel_mut()
                .compute_layout(root, Offer::definite(width as f32, fit))
                .unwrap();
            let frame = session.kernel().laid_out_frame(key).unwrap().0;
            assert_eq!((frame.x, frame.y), (0., 0.), "at the region's top left");
            if fills {
                assert_eq!(frame.width, width as f32);
            } else {
                // A region narrower than the content's minimum (the number
                // in the monospace measurer, 48 pt) cannot hold it: the
                // shrink-to-fit width keeps the minimum (CSS 2.1 §10.3.7).
                assert!(
                    frame.width > 0. && (frame.width <= width as f32 || width < 48.),
                    "placement {i} shrinks to its content at width {width}: {}",
                    frame.width
                );
            }
            assert_eq!(
                frame.height, fit,
                "each slot uses its own fit height at width {width}"
            );
        }
    }
}

#[test]
fn activity_slots_keep_snapshot_edits_and_require_known_unique_slots() {
    for (leaf, id, edit) in [
        (
            "text performanceNow().toString()",
            "snapshot-clock",
            "time datetime",
        ),
        ("button title press=go", "snapshot-handler", "link href"),
        ("input value=title", "snapshot-tag", "replace it"),
    ] {
        let src = source(leaf).replace(
            "  view\n    view slot=",
            "  action go\n    navigate(\"/\")\n  view\n    view slot=",
        );
        let errors = compile_activity(&src, &activity()).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.id == id && e.message.contains(edit)),
            "{errors:?}"
        );
    }
    for (from, to, edit) in [
        (
            "slot=\"minimal\"",
            "slot=7",
            "`slot` must be a string literal",
        ),
        ("slot=\"minimal\"", "slot=\"unknown\"", "unknown placement"),
        (
            "view slot=\"minimal\"",
            "text \"x\"",
            "not a placement view",
        ),
        ("slot=\"minimal\"", "slot=\"lockScreen\"", "repeats"),
        (
            "    view slot=\"minimal\"\n      text title\n",
            "",
            "missing placement",
        ),
    ] {
        let errors =
            compile_activity(&source("text title").replace(from, to), &activity()).unwrap_err();
        assert!(
            errors.iter().any(|e| e.id == "snapshot-placement"
                && e.message.contains(edit)
                && e.span != contract_syntax::Span::default()),
            "{errors:?}"
        );
    }
    let mut missing = activity();
    missing.component = "Missing".into();
    let errors = compile_activity(&source("text title"), &missing).unwrap_err();
    assert!(errors
        .iter()
        .any(|e| e.id == "snapshot-entry" && e.message.contains("`Missing`")));
}

#[test]
fn activity_manifest_refuses_unknown_keys_labels_flags_and_colliding_kinds() {
    let mut m = Manifest {
        json: json!({"live_activities":[{"kind":"train","component":"Activity","state":"State","preview":{}}]}),
        id: "test.activities".into(),
        name: "Activities".into(),
        declared: true,
    };
    assert!(m.live_activities().unwrap()[0].title.is_none());
    for (key, value, edit) in [
        ("refresh", json!("refresh"), "unknown; remove it"),
        ("title", json!("bad\nlabel"), "without control"),
        ("description", json!("\u{2028}"), "without control"),
        ("push", json!(1), "Boolean"),
    ] {
        let mut bad = m.clone();
        bad.json["live_activities"][0][key] = value;
        assert!(bad.live_activities().unwrap_err().contains(edit));
    }
    m.json["widgets"] = json!([{"kind":"TRAIN","component":"Card","props":"Props","families":["systemSmall"],"refresh":"refresh","preview":{}}]);
    assert!(m.live_activities().unwrap_err().contains("unique kind"));
}

#[test]
fn preview_shape_and_encoded_envelope_have_actionable_limits() {
    let mut a = activity();
    a.preview["unknown"] = json!(true);
    assert!(compile_activity(&source("text title"), &a)
        .unwrap_err()
        .iter()
        .any(|e| e.message.contains("supply preview")));
    a.preview = json!({"title":"🚆\"\\".repeat(1000)});
    let errors = compile_activity(&source("text title"), &a).unwrap_err();
    let message = &errors
        .iter()
        .find(|e| e.id == "snapshot-activity-size")
        .unwrap()
        .message;
    assert!(
        message.contains("bytes") && message.contains("4096") && message.contains("shorten"),
        "{message}"
    );
    let digest = "a".repeat(64);
    let base = payload_bytes("train", &digest, &digest, &json!({"title":""})).unwrap();
    assert_eq!(
        payload_bytes(
            "train",
            &digest,
            &digest,
            &json!({"title":"x".repeat(4096-base)})
        ),
        Ok(4096)
    );
    assert!(payload_bytes(
        "train",
        &digest,
        &digest,
        &json!({"title":"x".repeat(4097-base)})
    )
    .unwrap_err()
    .contains("4097 bytes"));
}

#[test]
fn caltrain_activities_bake_with_state_schemas_and_unchanged_app_plan() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/caltrain");
    let manifest = Manifest::read(&app).unwrap();
    let before = crate::compile_path(&app.join("app.contract"))
        .unwrap()
        .encode();
    let all = compile_entries(&app, &manifest).unwrap();
    // A widget, two activities and the watch entry (LLP 1126.002 D4).
    assert_eq!(all.len(), 4);
    for a in manifest.live_activities().unwrap() {
        let plan = &all[&a.kind].plan;
        assert_eq!(plan.activity_slots.len(), 8);
        assert_eq!(shape_digest(plan).len(), 64);
        let schema = state_schema(plan);
        assert!(
            conforms(&a.preview, &schema),
            "{} preview: {schema}",
            a.kind
        );
        let field = a.preview.as_object().unwrap().keys().next().unwrap();
        let mut missing = a.preview.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(!conforms(&missing, &schema));
        let mut extra = a.preview.clone();
        extra["unexpected"] = json!(true);
        assert!(!conforms(&extra, &schema));
        let mut wrong = a.preview.clone();
        let field_schema = &schema["properties"][field];
        let field_type = field_schema
            .get("anyOf")
            .map_or(field_schema, |choices| &choices[0]);
        wrong[field] = match field_type["type"].as_str().unwrap() {
            "array" | "object" | "string" => json!(false),
            "number" | "boolean" | "null" => json!([]),
            unknown => panic!("uncovered schema type: {unknown}"),
        };
        assert!(!conforms(&wrong, &schema));
    }
    assert!(
        before
            == crate::compile_path(&app.join("app.contract"))
                .unwrap()
                .encode(),
        "compiling the activity entries must not change the app plan"
    );
}

#[test]
fn shape_digest_tracks_nested_order_types_enums_and_not_presentation() {
    let a = activity();
    let base = compile_activity(&source("text title"), &a).unwrap();
    let paint = compile_activity(&source("text title color=\"red\""), &a).unwrap();
    assert_eq!(shape_digest(&base), shape_digest(&paint));
    let mut a = a;
    a.preview = json!({"title":"Next train", "extra":[{"status":"ready", "value":null}]});
    let src = source("text title").replace("  title: string\nshape Size", "  title: string\n  extra: Nested[]\nshape Nested\n  status: enum<\"ready\", \"done\">\n  value: option<number>\nshape Size").replace("    title: string\n  inject", "    title: string\n    extra: Nested[]\n  inject");
    let nested = compile_activity(&src, &a).unwrap();
    let schema = state_schema(&nested);
    assert_eq!(
        schema["properties"]["extra"]["items"]["properties"]["status"]["enum"],
        json!(["ready", "done"])
    );
    assert_eq!(
        schema["properties"]["extra"]["items"]["properties"]["value"]["anyOf"][1]["type"],
        "null"
    );
    assert!(conforms(&a.preview, &schema));
    let mut changed = a.preview.clone();
    changed["extra"][0]["value"] = json!(42.);
    assert!(conforms(&changed, &schema));
    changed["extra"][0]["value"] = json!("wrong type");
    assert!(!conforms(&changed, &schema));
    changed = a.preview.clone();
    changed["extra"][0]["status"] = json!("unknown");
    assert!(!conforms(&changed, &schema));
    let reordered = compile_activity(
        &src.replace(
            "  status: enum<\"ready\", \"done\">\n  value: option<number>",
            "  value: option<number>\n  status: enum<\"ready\", \"done\">",
        ),
        &a,
    )
    .unwrap();
    assert_ne!(shape_digest(&nested), shape_digest(&reordered));
}

#[test]
fn shared_envelope_fixtures_bound_both_encoders_without_rejecting_routes() {
    // XCTest bundles these files; include that same source so the two rules cannot drift.
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../host/apple/tests/ExactKitTests/SnapshotFixtures/activity-envelope.json"
    ))
    .unwrap();
    let attributes = &fixture["attributes"];
    for case in fixture["cases"].as_array().unwrap() {
        let state = &case["state"];
        let budget = case["budget"].as_u64().unwrap() as usize;
        let content = json!({"shape": attributes["shape"], "state": state});
        let measured = payload_bytes(
            attributes["kind"].as_str().unwrap(),
            attributes["generation"].as_str().unwrap(),
            attributes["shape"].as_str().unwrap(),
            state,
        );
        let encoded = serde_json::to_vec(attributes).unwrap().len()
            + serde_json::to_vec(&content).unwrap().len();
        assert!(encoded <= budget, "{}: {encoded} > {budget}", case["name"]);
        if budget <= 4096 {
            assert_eq!(measured, Ok(budget), "{}", case["name"]);
        } else {
            assert_eq!(budget, 4097);
            assert_eq!(encoded, 4097);
            assert!(measured.unwrap_err().contains("4097 bytes"));
        }
    }
}

#[test]
fn shared_number_spellings_cover_format_boundaries_and_double_extremes() {
    // These are the same bit patterns and encoder spellings XCTest checks.
    let cases: Value = serde_json::from_str(include_str!(
        "../../../../host/apple/tests/ExactKitTests/SnapshotFixtures/activity-numbers.json"
    ))
    .unwrap();
    let digest = "a".repeat(64);
    let overhead = payload_bytes("train", &digest, &digest, &Value::Null).unwrap() - 4;
    for case in cases.as_array().unwrap() {
        let value =
            f64::from_bits(u64::from_str_radix(case["bits"].as_str().unwrap(), 16).unwrap());
        let budget = case["budget"].as_u64().unwrap() as usize;
        assert_eq!(
            serde_json::to_string(&value).unwrap(),
            case["serde"].as_str().unwrap()
        );
        assert_eq!(
            payload_bytes("train", &digest, &digest, &json!(value)),
            Ok(overhead + budget),
            "{case}"
        );
        assert!(budget <= 24);
    }
    // serde_json can retain an integer literal longer than its Double spelling.
    for value in [
        json!(10_000_000_000_000_000_000_u64),
        json!(i64::MIN),
        json!(u64::MAX),
    ] {
        assert!(
            payload_bytes("train", &digest, &digest, &value).unwrap()
                >= overhead + serde_json::to_vec(&value).unwrap().len()
        );
    }
}

#[test]
fn a_source_text_activity_names_no_members_file() {
    // A text has no path to read members from (LLP 1091.002).
    let src =
        source("text title").replace("  inject\n", "  members \"./more.contract\"\n  inject\n");
    let errors = compile_activity(&src, &activity()).unwrap_err();
    assert_eq!(errors[0].id, "contract-use-unresolved", "{errors:?}");
}

#[test]
fn android_mapping_names_state_fields_of_the_kind_shown() {
    // The state is `title: string` with these added fields.
    let src = source("text title").replacen(
        "shape State\n  title: string\n",
        "shape State\n  title: string\n  done: number\n  eta: option<string>\n  late: option<number>\n",
        1,
    )
    .replacen(
        "  props\n    title: string\n",
        "  props\n    title: string\n    done: number\n    eta: option<string>\n    late: option<number>\n",
        1,
    );
    let mut a = activity();
    a.preview = json!({"title":"Next train","done":40,"eta":null,"late":null});
    let android = |title: &str, text: Option<&str>, progress: Option<&str>| {
        crate::manifest::AndroidActivity {
            channel: "default".into(),
            title: title.into(),
            text: text.map(Into::into),
            progress: progress.map(Into::into),
            chip: None,
            when: None,
        }
    };
    a.android = Some(android("title", Some("eta"), Some("late")));
    compile_activity(&src, &a).unwrap();
    let mut timed = android("title", None, None);
    timed.when = Some("done".into());
    a.android = Some(timed.clone());
    compile_activity(&src, &a).unwrap();
    timed.when = Some("eta".into());
    for (mapping, edit) in [
        (timed, "android.when names `eta`, which is not a number of Unix milliseconds"),
        (android("titel", None, None), "android.title names `titel`, which the state shape does not declare; use one of title, done, eta, late"),
        (android("title", None, Some("eta")), "android.progress names `eta`, which is not a number from 0 to 1"),
        (android("done", None, None), "android.title names `done`, which is not a string"),
        (android("eta", None, None), "android.title names `eta`, which is not a string"),
        (android("title", Some("done"), None), "android.text names `done`, which is not a string or option<string>"),
    ] {
        a.android = Some(mapping);
        let errors = compile_activity(&src, &a).unwrap_err();
        assert!(
            errors.iter().any(|e| e.id == "snapshot-activity-android" && e.message.contains(edit)),
            "{errors:?}"
        );
    }
}

#[test]
fn android_mapping_refuses_unknown_keys_and_needs_a_title() {
    let m = Manifest {
        json: json!({"live_activities":[{"kind":"train","component":"Activity","state":"State","preview":{},
            "android":{"title":"title","progress":"done"}}]}),
        id: "test.activities".into(),
        name: "Activities".into(),
        declared: true,
    };
    let android = m.live_activities().unwrap()[0].android.clone().unwrap();
    assert_eq!(
        (android.channel.as_str(), android.progress.as_deref()),
        ("default", Some("done"))
    );
    for (value, edit) in [
        (
            json!({"title":"title","subtitle":"x"}),
            "android.subtitle is unknown; use channel, title, text, progress, chip, when",
        ),
        (json!({"text":"title"}), "android.title is required"),
        (json!({"title":""}), "android.title must name a field"),
        (
            json!({"title":"title","channel":""}),
            "android.channel must be a channel id",
        ),
        (json!("title"), "android must be an object"),
    ] {
        let mut bad = m.clone();
        bad.json["live_activities"][0]["android"] = value;
        let error = bad.live_activities().unwrap_err();
        assert!(error.contains(edit), "{error}");
    }
}

#[test]
fn snapshot_widget_and_activity_plans_carry_manifest_lang() {
    let dir = std::env::temp_dir().join(format!(
        "exact-snapshot-lang-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let source = r#"shape CardProps
  title: string

component App
  view
    text "App"

component Card
  props
    title: string
  view
    text title

component Activity
  props
    title: string
  view
    view slot="lockScreen"
      text title
    view slot="compactLeading"
      text title
    view slot="compactTrailing"
      text title
    view slot="minimal"
      text title
    view slot="expanded"
      view slot="leading"
        text title
      view slot="trailing"
        text title
      view slot="center"
        text title
      view slot="bottom"
        text title
"#;
    std::fs::write(dir.join("app.contract"), source).unwrap();
    std::fs::write(
        dir.join("watch.contract"),
        "shape Page\n  lang: string\ncomponent WatchApp\n  resource page = exactPage() as shape Page\n  view\n    text page.lang\n",
    )
    .unwrap();
    // A stray app.json beside a nested entry must be ignored in favour of the owning app's.
    std::fs::create_dir_all(dir.join("views")).unwrap();
    std::fs::write(
        dir.join("views/app.json"),
        r#"{"app":{"id":"test.stray","name":"Stray"},"lang":"fr"}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("views/detail.contract"),
        "shape Page\n  lang: string\n  dir: string\ncomponent Detail\n  resource page = exactPage() as shape Page\n  view\n    text `${page.lang}|${page.dir}`\n",
    )
    .unwrap();
    let manifest_json = json!({
        "app": { "id": "test.snapshot.lang", "name": "Snapshot Lang" },
        "lang": "pt-BR",
        "widgets": [{
            "kind": "card",
            "component": "Card",
            "props": "CardProps",
            "refresh": "refreshCard",
            "families": ["systemSmall"],
            "preview": { "title": "Olá" }
        }],
        "live_activities": [{
            "kind": "live-card",
            "component": "Activity",
            "state": "CardProps",
            "preview": { "title": "Olá" }
        }],
        "watch": {
            "source": "watch.contract",
            "component": "WatchApp"
        }
    });
    std::fs::write(dir.join("app.json"), manifest_json.to_string()).unwrap();
    struct NoData;
    impl exact_runner::DataSource for NoData {
        fn query(
            &mut self,
            source: &str,
            _: &[exact_runner::Value],
        ) -> Result<exact_runner::Value, exact_runner::DataError> {
            Err(exact_runner::DataError::UnknownSource(source.into()))
        }
    }
    let manifest = Manifest::read(&dir).unwrap();
    let app_plan = crate::compile_path(&dir.join("app.contract")).unwrap();
    let (nested_plan, _) =
        crate::compile_path_in_app_with_warnings(&dir.join("views/detail.contract"), &dir, false)
            .0
            .unwrap();
    let direct_watch = crate::compile_watch(&dir, &manifest.watch().unwrap().unwrap()).unwrap();
    let entries = compile_entries(&dir, &manifest).unwrap();
    assert_eq!(app_plan.manifest_lang(), "pt-BR");
    assert_eq!(nested_plan.manifest_lang(), "pt-BR");
    assert_eq!(nested_plan.app_id, "test.snapshot.lang");
    assert_eq!(direct_watch.manifest_lang(), "pt-BR");
    assert_eq!(entries["watch"].plan.manifest_lang(), "pt-BR");
    for kind in ["card", "live-card"] {
        let plan = &entries[kind].plan;
        assert_eq!(
            plan.manifest_lang(),
            "pt-BR",
            "snapshot entry {kind} carries manifest lang"
        );
        let decoded = exact_plan::Plan::decode_snapshot(&plan.encode(), kind).unwrap();
        assert_eq!(decoded.manifest_lang(), "pt-BR");
        let runner = exact_runner::Runner::boot(
            decoded,
            NoData,
            exact_kernel::Kernel::with_monospace(),
            exact_runner::Viewport::sized(320.0, 200.0),
            "/",
        )
        .unwrap();
        assert_eq!(runner.page_lang(), "pt-BR");
    }
    let nested_runner = exact_runner::Runner::boot(
        nested_plan,
        NoData,
        exact_kernel::Kernel::with_monospace(),
        exact_runner::Viewport::sized(320.0, 200.0),
        "/",
    )
    .unwrap();
    assert_eq!(nested_runner.page_lang(), "pt-BR");
    let mut bad = manifest.clone();
    bad.json["lang"] = json!("pt_BR");
    let errors = compile_entries(&dir, &bad).unwrap_err();
    assert!(
        errors.iter().any(|e| e.id == "snapshot-manifest"),
        "{errors:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nested_contract_entry_reads_owning_app_strings_and_ignores_invalid_sibling_manifest() {
    let dir = std::env::temp_dir().join(format!(
        "exact-nested-strings-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("views")).unwrap();
    std::fs::create_dir_all(dir.join("strings")).unwrap();
    // Invalid stray `views/app.json` missing `app.id` must be ignored in favour of owning `app.json`.
    std::fs::write(dir.join("views/app.json"), r#"{"lang":"fr"}"#).unwrap();
    // Relative `use` import stays anchored to `views/`.
    std::fs::write(
        dir.join("views/part.contract"),
        "component Badge\n  view\n    text t(\"hello\")\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("views/detail.contract"),
        "use Badge from \"./part.contract\"\nshape Page\n  lang: string\n  dir: string\ncomponent Detail\n  resource page = exactPage() as shape Page\n  view\n    column\n      text `${page.lang}|${page.dir}` testId=\"facts\"\n      Badge()\n",
    )
    .unwrap();
    std::fs::write(dir.join("strings/ar.json"), r#"{"hello":"مرحبا"}"#).unwrap();
    std::fs::write(
        dir.join("app.json"),
        json!({
            "app": { "id": "test.nested.strings", "name": "Nested Strings" },
            "lang": "pt-BR",
            "strings": { "base": "ar" }
        })
        .to_string(),
    )
    .unwrap();
    let (plan, _) =
        crate::compile_path_in_app_with_warnings(&dir.join("views/detail.contract"), &dir, false)
            .0
            .expect(
                "nested entry compiles with owning strings and ignores invalid sibling app.json",
            );
    assert_eq!(plan.app_id, "test.nested.strings");
    assert_eq!(plan.manifest_lang(), "pt-BR");
    struct NoData;
    impl exact_runner::DataSource for NoData {
        fn query(
            &mut self,
            source: &str,
            _: &[exact_runner::Value],
        ) -> Result<exact_runner::Value, exact_runner::DataError> {
            Err(exact_runner::DataError::UnknownSource(source.into()))
        }
    }
    let runner = exact_runner::Runner::boot(
        plan,
        NoData,
        exact_kernel::Kernel::with_monospace(),
        exact_runner::Viewport::sized(320.0, 200.0),
        "/",
    )
    .unwrap();
    let facts = runner.kernel().find_by_test_id("facts")[0];
    assert_eq!(
        runner
            .kernel()
            .node_by_key(facts)
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text),
        Some("ar|rtl")
    );
    let _ = std::fs::remove_dir_all(&dir);
}
