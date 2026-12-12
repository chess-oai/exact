use super::{app, Manifest};

#[test]
fn document_scroll_by_is_refused_on_watchos_and_admitted_on_graphical_hosts() {
    // The element-only command digest must not admit a document-scroll update.
    let element_only = {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        for name in contract_syntax::HOST_COMMANDS {
            let shape = match *name {
                "share" => "3",
                "showFile" => "2",
                "stopSounds" => "1",
                "setSounds" => "5",
                "playSounds" => "1:4|5|6",
                "playSound" => "6",
                "sendMIDI" => "3",
                "scrollIntoView" => "4|7",
                "saveFile" => "3|4",
                _ => "positional",
            };
            h.update(format!("{name}:{shape}\n"));
        }
        h.finalize()[..16]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    assert_ne!(crate::compat::commands_digest(), element_only);

    let dir = app("scroll-by-doc");
    let mut manifest = Manifest::read(&dir).unwrap();
    manifest.json["deploy"]["store"] = serde_json::json!({"windows": "0"});
    let doc = "component App\n  action down\n    scrollBy(0, 200)\n  view\n    column\n      button \"Down\" press=down\n";
    let elem = "component App\n  action down\n    scrollBy(\"port\", 0, 200)\n  view\n    scroll id=\"port\" height=100\n      button \"Down\" press=down\n";
    std::fs::write(dir.join("app.contract"), doc).unwrap();
    for (platform, target) in [
        ("ios", "aarch64-apple-watchos"),
        ("ios", "aarch64-apple-watchos-sim"),
    ] {
        let err = crate::compatibility_id(&dir, platform, target, &manifest, Some(""), false)
            .expect_err(&format!("{platform}/{target}"));
        assert!(
            err.contains("scrollBy(x, y)") && err.contains("watchOS"),
            "{platform}/{target}: {err}"
        );
    }
    for (platform, target, apple_bit) in [
        ("macos", "aarch64-apple-darwin", true),
        ("ios", "aarch64-apple-ios", true),
        ("ios", "aarch64-apple-tvos", true),
        ("macos", "aarch64-linux-android", false),
        ("ios", "aarch64-linux-android", false),
        ("web", "wasm32-unknown-unknown", false),
        ("web", "x86_64-unknown-linux-gnu", false),
        ("web", "aarch64-apple-darwin", false),
        ("web", "aarch64-linux-android", false),
        ("linux", "x86_64-unknown-linux-gnu", false),
        ("linux", "aarch64-apple-darwin", false),
        ("linux", "aarch64-linux-android", false),
        ("android", "aarch64-linux-android", false),
        ("windows", "x86_64-pc-windows-msvc", false),
    ] {
        let compat = crate::compatibility_id(&dir, platform, target, &manifest, Some(""), false)
            .unwrap_or_else(|e| panic!("{platform}/{target}: {e}"));
        assert_eq!(
            compat.inputs.get("documentScrollBy"),
            apple_bit.then_some(&serde_json::json!(true)),
            "{platform}/{target}"
        );
    }

    // A shipped plan without a root `app.contract` (`OUT_DIR/app.plan` or a game's
    // `app/app.contract`) is refused on watchOS and admitted on graphical hosts.
    std::fs::remove_file(dir.join("app.contract")).unwrap();
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let doc_bytes = contract::compile(doc).unwrap().encode();
    std::fs::write(out.join("app.plan"), &doc_bytes).unwrap();
    let shipped = crate::icon_rules::shipped(&dir, None, Some(&out))
        .unwrap()
        .unwrap();
    for (platform, target) in [
        ("watchos", "aarch64-apple-watchos"),
        ("ios", "aarch64-apple-watchos"),
    ] {
        let err = crate::compat::refuse_unrun_commands([&shipped], platform, target)
            .expect_err(&format!("{platform}/{target}"));
        assert!(
            err.contains("scrollBy(x, y)") && err.contains("watchOS"),
            "{platform}/{target}: {err}"
        );
    }
    for (platform, target) in [
        ("macos", "aarch64-apple-darwin"),
        ("ios", "aarch64-apple-ios"),
        ("ios", "aarch64-apple-tvos"),
        ("web", "wasm32-unknown-unknown"),
        ("linux", "x86_64-unknown-linux-gnu"),
        ("android", "aarch64-linux-android"),
        ("windows", "x86_64-pc-windows-msvc"),
    ] {
        assert!(
            crate::compat::refuse_unrun_commands([&shipped], platform, target).is_ok(),
            "{platform}/{target}"
        );
    }

    std::fs::create_dir_all(dir.join("app")).unwrap();
    std::fs::write(dir.join("app/app.contract"), doc).unwrap();
    assert!(
        crate::compatibility_id(&dir, "ios", "aarch64-apple-ios", &manifest, Some(""), false)
            .is_ok()
    );
    let err = crate::compatibility_id(
        &dir,
        "ios",
        "aarch64-apple-watchos",
        &manifest,
        Some(""),
        false,
    )
    .expect_err("watch game");
    assert!(
        err.contains("scrollBy(x, y)") && err.contains("watchOS"),
        "{err}"
    );
    assert!(crate::compatibility_id(
        &dir,
        "web",
        "wasm32-unknown-unknown",
        &manifest,
        Some(""),
        false
    )
    .is_ok());
    std::fs::remove_dir_all(dir.join("app")).unwrap();

    // Three-argument element form keeps main's behavior on every host without
    // adding Apple's `documentScrollBy` cohort bit, while an Apple plan update
    // adding `scrollBy(x, y)` requires `documentScrollBy: true` so older Apple
    // binaries refuse it.
    std::fs::write(dir.join("app.contract"), elem).unwrap();
    let elem_bytes = contract::compile(elem).unwrap().encode();
    for (platform, target, is_apple) in [
        ("macos", "aarch64-apple-darwin", true),
        ("ios", "aarch64-apple-ios", true),
        ("ios", "aarch64-apple-tvos", true),
        ("web", "wasm32-unknown-unknown", false),
        ("linux", "x86_64-unknown-linux-gnu", false),
        ("android", "aarch64-linux-android", false),
        ("windows", "x86_64-pc-windows-msvc", false),
    ] {
        let installed = crate::compatibility_id(&dir, platform, target, &manifest, Some(""), false)
            .unwrap_or_else(|e| panic!("{platform}/{target}: {e}"));
        assert!(
            installed.inputs.get("documentScrollBy").is_none(),
            "{platform}/{target}"
        );
        let elem_graph =
            crate::receipt::plan_graph(&elem_bytes, &installed.inputs, target, &dir).unwrap();
        assert!(elem_graph["artifacts"][0]["requires"]["documentScrollBy"].is_null());
        let doc_graph =
            crate::receipt::plan_graph(&doc_bytes, &installed.inputs, target, &dir).unwrap();
        assert_eq!(
            doc_graph["artifacts"][0]["requires"]["documentScrollBy"],
            if is_apple {
                serde_json::json!(true)
            } else {
                serde_json::Value::Null
            },
            "{platform}/{target}"
        );
    }
    let watch_err = crate::receipt::plan_graph(
        &doc_bytes,
        &serde_json::json!({"platform": "ios"}),
        "aarch64-apple-watchos",
        &dir,
    )
    .expect_err("watchOS plan_graph must refuse scrollBy(x, y)");
    assert!(
        watch_err.contains("scrollBy(x, y)") && watch_err.contains("watchOS"),
        "{watch_err}"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_plan_that_forgets_a_state_requires_a_binary_that_runs_forget() {
    use serde_json::{json, Value};
    let dir = app("forget-state");
    let manifest = Manifest::read(&dir).unwrap();
    let target = "aarch64-apple-darwin";
    let build = |reset: &str| {
        let src = format!("component App\n  state theme = \"light\" persist\n  action reset\n    {reset}\n  view\n    button \"Reset\" press=reset\n");
        std::fs::write(dir.join("app.contract"), src).unwrap();
        let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
        let compat =
            crate::compatibility_id(&dir, "macos", target, &manifest, Some(""), false).unwrap();
        (plan, compat)
    };
    let (assigns, installed) = build("theme = \"light\"");
    let (forgets, forgetting) = build("forget theme");
    assert!(!exact_runner::uses::forgets_state(&assigns));
    assert!(exact_runner::uses::forgets_state(&forgets));
    // An app that never forgets keeps its id; one that does moves to a cohort that runs it.
    assert!(installed.inputs.get("forgetState").is_none());
    assert_ne!(forgetting.id, installed.id);
    let mut inputs = forgetting.inputs;
    assert_eq!(
        inputs.as_object_mut().unwrap().remove("forgetState"),
        Some(json!(true))
    );
    assert_eq!(inputs, installed.inputs);
    for (plan, expected) in [(assigns, Value::Null), (forgets, json!(true))] {
        let graph =
            crate::receipt::plan_graph(&plan.encode(), &installed.inputs, target, &dir).unwrap();
        assert_eq!(graph["artifacts"][0]["requires"]["forgetState"], expected);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_plan_that_reads_an_appended_event_field_requires_a_compatible_binary() {
    use serde_json::{json, Value};
    let dir = crate::TempDir(
        std::env::temp_dir().join(format!("exact-event-fields-{}", std::process::id())),
    );
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"com.example.events","name":"Events"}}"#,
    )
    .unwrap();
    let manifest = super::Manifest::read(&dir).unwrap();
    let target = "aarch64-apple-darwin";
    let test = |field| {
        let path = dir.join("app.contract");
        std::fs::write(&path, format!("fn read(e: MouseEvent): number = e.{field}\ncomponent App\n  state count = 0\n  action countIt(e: MouseEvent)\n    count = read(e)\n  view\n    button \"Count\" press=countIt\n")).unwrap();
        let plan = contract::compile_path(&path).unwrap();
        let compat =
            crate::compatibility_id(&dir, "macos", target, &manifest, Some(""), false).unwrap();
        (plan, compat)
    };
    let (old, installed) = test("clientX");
    let (new, expanded) = test("detail");
    assert!(!old.needs_extended_event_records());
    assert!(new.needs_extended_event_records());
    assert_ne!(expanded.id, installed.id);
    let mut inputs = expanded.inputs;
    assert_eq!(
        inputs.as_object_mut().unwrap().remove("eventRecordFields"),
        Some(json!(true))
    );
    assert_eq!(inputs, installed.inputs);
    for (plan, expected) in [(old, Value::Null), (new, json!(true))] {
        let graph =
            crate::receipt::plan_graph(&plan.encode(), &installed.inputs, target, &dir).unwrap();
        assert_eq!(
            graph["artifacts"][0]["requires"]["eventRecordFields"],
            expected
        );
    }
}
