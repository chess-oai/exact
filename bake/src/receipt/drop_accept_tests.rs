//! @ref LLP 1094.002 D7 — `requires.dropAcceptEndings: true` on any plan
//! artifact whose `DropAccept` bindings name a file ending literal, and the
//! same in the compatibility inputs of a binary built from it.

use super::*;

#[test]
fn an_unbaked_source_fallback_requires_a_runner_that_can_boot_it() {
    let plan = contract::compile(
        "component App\n  resource value = load() as shape string else fallback()\n  view\n    text value\n",
    )
    .unwrap();
    let fallback = plan.resources.iter().find_map(|r| r.placeholder).unwrap();
    let old = json!({"platform": "ios"});
    let requires = |plan: &exact_plan::Plan| {
        artifact_graph(plan, &old, &[], false, "aarch64-apple-ios").unwrap()["artifacts"][0]
            ["requires"]["unbakedSourceFallbacks"]
            .clone()
    };
    assert_eq!(requires(&plan), json!(true));

    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
    builder.set_resource_initial(fallback, &exact_plan::Value::str("ready"));
    builder.set_resource_initial_args(fallback, &[]);
    let baked = builder.finish().unwrap();
    assert_eq!(requires(&baked), Value::Null);
}

#[test]
fn drop_accept_endings_require_capability_on_literal_and_computed_bindings() {
    let dir = crate::TempDir(
        std::env::temp_dir().join(format!("exact-drop-endings-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"com.example.csv","name":"Csv"}}"#,
    )
    .unwrap();
    let manifest = Manifest::read(&dir).unwrap();
    let base_inputs = json!({"platform": "ios", "commands": "0000000000000000"});

    let literal_src = "component App\n  action took(e: DragEvent)\n  view\n    box drop=took dropAccept=\".csv\"\n";
    let computed_src = "component App\n  state wide = false\n  action took(e: DragEvent)\n  view\n    box drop=took dropAccept=(wide ? \".csv,.tsv\" : \".csv\")\n";
    let mime_src = "component App\n  action took(e: DragEvent)\n  view\n    box drop=took dropAccept=\"image/*\"\n";

    for (name, src, want) in [
        ("literal", literal_src, true),
        ("computed", computed_src, true),
        ("mime", mime_src, false),
    ] {
        std::fs::write(dir.join("app.contract"), src).unwrap();
        let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
        let compat = crate::compat::compatibility_id(
            &dir,
            "ios",
            "aarch64-apple-ios",
            &manifest,
            Some(""),
            false,
        )
        .unwrap();
        assert_eq!(
            compat.inputs.get("dropAcceptEndings").is_some(),
            want,
            "{name}: {}",
            compat.inputs
        );
        let graph = artifact_graph(&plan, &compat.inputs, &[], false, "aarch64-apple-ios").unwrap();
        let pushed = plan_graph(&plan.encode(), &base_inputs, "aarch64-apple-ios", &dir).unwrap();
        for (label, g) in [("artifact_graph", &graph), ("plan_graph", &pushed)] {
            let req = &g["artifacts"][0]["requires"]["dropAcceptEndings"];
            if want {
                assert_eq!(req, &json!(true), "{name} {label}");
            } else {
                assert!(req.is_null(), "{name} {label}: {req}");
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
