/// A game's Android entry connects the hatches as an app's does (expo/exact#1468).
#[test]
fn the_canvas_host_is_handed_the_hatches_with_or_without_an_update_store() {
    for updates in [false, true] {
        let entry = super::android_host(updates);
        assert!(entry.starts_with("include!(concat!(env!(\"OUT_DIR\"), \"/hatches.rs\"));"));
        assert!(
            entry.contains("hatches = crate::exact_hatches()"),
            "{entry}"
        );
        assert_eq!(
            entry.contains("exact_painted_update::open"),
            updates,
            "{entry}"
        );
    }
}

#[test]
fn split_android_sources_take_their_name_from_the_signed_receipt() {
    for source in ["()", "Data"] {
        let entry = |app| {
            let inputs = serde_json::json!({"app": app, "linked": []});
            super::runtime_entry_named(
                source,
                "Default::default()",
                "off",
                &inputs,
                Some(super::ANDROID_MANIFEST_APP),
            )
            .unwrap()
        };
        let first = entry("com.example.one");
        assert_eq!(first, entry("com.example.two"));
        assert!(first.contains(&format!(".named({})", super::ANDROID_MANIFEST_APP)));
        if source == "()" {
            assert!(first.contains(&format!(
                "fn app_id(&self) -> &str {{ {} }}",
                super::ANDROID_MANIFEST_APP
            )));
        }
    }
}

#[test]
fn named_source_carries_the_authored_path_for_both_owned_and_borrowed_traits() {
    use super::{Named, SourceRef, SourceSpec};

    #[derive(Default)]
    struct LocalSource;
    impl contract::DataSource for LocalSource {
        fn query(
            &mut self,
            source: &str,
            _args: &[exact_runner::Value],
        ) -> Result<exact_runner::Value, exact_runner::DataError> {
            Err(exact_runner::DataError::UnknownSource(source.into()))
        }
    }

    let bare = LocalSource;
    let (_, bare_ref_path) = SourceRef::as_source(&bare);
    let (_, bare_path) = SourceSpec::into_source(bare);
    assert_eq!(bare_ref_path, std::any::type_name::<LocalSource>());
    assert_eq!(bare_path, std::any::type_name::<LocalSource>());

    #[derive(Default)]
    struct WorkSource;
    impl contract::DataSource for WorkSource {
        fn query(
            &mut self,
            source: &str,
            _args: &[exact_runner::Value],
        ) -> Result<exact_runner::Value, exact_runner::DataError> {
            Err(exact_runner::DataError::UnknownSource(source.into()))
        }
    }
    impl exact_runner::host_work::HostWork for WorkSource {
        const LOCAL: bool = true;
    }

    let named = Named::new("koma_data::Koma", LocalSource);
    assert!(!crate::hands_out_work!(named));
    assert_eq!(SourceRef::as_source(&named).1, "koma_data::Koma");
    assert_eq!(SourceSpec::into_source(named).1, "koma_data::Koma");

    let work = Named::new("koma_data::Work", WorkSource);
    assert!(crate::hands_out_work!(work));
    assert!(crate::hands_out_work!(&work));
    const { assert!(<Named<WorkSource> as exact_runner::host_work::HostWork>::LOCAL) };
}

#[test]
fn watch_app_keeps_installed_and_symlinked_packages_under_node_modules() {
    let root = crate::TempDir(
        std::env::temp_dir().join(format!("exact-bake-pkg-paths-{}", std::process::id())),
    );
    let app = root.join("app");
    let put = |path: std::path::PathBuf, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    put(
        app.join("app.json"),
        r#"{"app":{"id":"com.example.cards","name":"Cards"}}"#,
    );
    put(
        app.join("cards/index.contract"),
        "component LocalCard\n  view\n    text \"local\"\n",
    );
    put(
        app.join("node_modules/cards/package.json"),
        r#"{"name":"cards","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        app.join("node_modules/cards/index.contract"),
        "component InstalledCard\n  view\n    text \"installed\"\n",
    );
    let external = root.join("packages/linked");
    put(
        external.join("package.json"),
        r#"{"name":"linked","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        external.join("index.contract"),
        "component LinkedCard\n  view\n    text \"linked\"\n",
    );
    let vendored = app.join("vendor/internal");
    put(
        vendored.join("package.json"),
        r#"{"name":"vendored","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        vendored.join("index.contract"),
        "component VendoredCard\n  view\n    text \"vendored\"\n",
    );
    put(
        app.join("node_modules/inner/package.json"),
        r#"{"name":"inner","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        app.join("node_modules/inner/index.contract"),
        "component TopInner\n  view\n    text \"top\"\n",
    );
    put(
        app.join("node_modules/outer/package.json"),
        r#"{"name":"outer","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        app.join("node_modules/outer/index.contract"),
        "use NestedInner from \"inner\"\ncomponent Outer\n  view\n    NestedInner()\n",
    );
    let nested_target = root.join("packages/nested-inner");
    put(
        nested_target.join("package.json"),
        r#"{"name":"inner","version":"2.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        nested_target.join("index.contract"),
        "component NestedInner\n  view\n    text \"nested\"\n",
    );
    put(
        app.join("feature/node_modules/cards/package.json"),
        r#"{"name":"cards","version":"2.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        app.join("feature/node_modules/cards/index.contract"),
        "component FeatureCard\n  view\n    text \"feature\"\n",
    );
    let feature_external = root.join("packages/feature-linked");
    put(
        feature_external.join("package.json"),
        r#"{"name":"linked-sub","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        feature_external.join("index.contract"),
        "component FeatureLinkedCard\n  view\n    text \"feature-linked\"\n",
    );
    put(
        app.join("feature/panel.contract"),
        concat!(
            "use FeatureCard from \"cards\"\n",
            "use FeatureLinkedCard from \"linked-sub\"\n",
            "component FeaturePanel\n  view\n    column\n      FeatureCard()\n      FeatureLinkedCard()\n",
        ),
    );
    std::fs::create_dir_all(app.join("node_modules/outer/node_modules")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&external, app.join("node_modules/linked")).unwrap();
        std::os::unix::fs::symlink(&vendored, app.join("node_modules/vendored")).unwrap();
        std::os::unix::fs::symlink(
            &nested_target,
            app.join("node_modules/outer/node_modules/inner"),
        )
        .unwrap();
        std::os::unix::fs::symlink(
            &feature_external,
            app.join("feature/node_modules/linked-sub"),
        )
        .unwrap();
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_dir(&external, app.join("node_modules/linked")).unwrap();
        std::os::windows::fs::symlink_dir(&vendored, app.join("node_modules/vendored")).unwrap();
        std::os::windows::fs::symlink_dir(
            &nested_target,
            app.join("node_modules/outer/node_modules/inner"),
        )
        .unwrap();
        std::os::windows::fs::symlink_dir(
            &feature_external,
            app.join("feature/node_modules/linked-sub"),
        )
        .unwrap();
    }
    let main = app.join("app.contract");
    put(
        main.clone(),
        concat!(
            "use LocalCard from \"./cards/index.contract\"\n",
            "use InstalledCard from \"cards\"\n",
            "use FeaturePanel from \"./feature/panel.contract\"\n",
            "use LinkedCard from \"linked\"\n",
            "use VendoredCard from \"vendored\"\n",
            "use TopInner from \"inner\"\n",
            "use Outer from \"outer\"\n",
            "component App\n  view\n    column\n      LocalCard()\n      InstalledCard()\n      FeaturePanel()\n      LinkedCard()\n      VendoredCard()\n      TopInner()\n      Outer()\n",
        ),
    );
    let manifest = contract::Manifest::read(&app).unwrap();
    let (sources, _) = super::watch_app(&app, &manifest, Some(&main), false, |_| ()).unwrap();
    let local_card = app.join("cards/index.contract").canonicalize().unwrap();
    let installed_card = app
        .join("node_modules/cards/index.contract")
        .canonicalize()
        .unwrap();
    let feature_card = app
        .join("feature/node_modules/cards/index.contract")
        .canonicalize()
        .unwrap();
    let feature_linked = feature_external
        .join("index.contract")
        .canonicalize()
        .unwrap();
    let linked_card = external.join("index.contract").canonicalize().unwrap();
    let vendored_card = vendored.join("index.contract").canonicalize().unwrap();
    let top_inner = app
        .join("node_modules/inner/index.contract")
        .canonicalize()
        .unwrap();
    let outer = app
        .join("node_modules/outer/index.contract")
        .canonicalize()
        .unwrap();
    let nested_inner = nested_target.join("index.contract").canonicalize().unwrap();
    assert!(!sources.app_names.contains_key(&local_card));
    assert_eq!(
        sources.app_names.get(&installed_card).map(String::as_str),
        Some("node_modules/cards/index.contract")
    );
    assert_eq!(
        sources.app_names.get(&feature_card).map(String::as_str),
        Some("feature/node_modules/cards/index.contract")
    );
    assert_eq!(
        sources.app_names.get(&feature_linked).map(String::as_str),
        Some("feature/node_modules/linked-sub/index.contract")
    );
    assert_eq!(
        sources.app_names.get(&linked_card).map(String::as_str),
        Some("node_modules/linked/index.contract")
    );
    assert_eq!(
        sources.app_names.get(&vendored_card).map(String::as_str),
        Some("node_modules/vendored/index.contract")
    );
    assert_eq!(
        sources.app_names.get(&top_inner).map(String::as_str),
        Some("node_modules/inner/index.contract")
    );
    assert_eq!(
        sources.app_names.get(&outer).map(String::as_str),
        Some("node_modules/outer/index.contract")
    );
    assert_eq!(
        sources.app_names.get(&nested_inner).map(String::as_str),
        Some("node_modules/outer/node_modules/inner/index.contract")
    );
}

#[test]
fn watch_app_carries_linked_package_logical_path_through_nested_dependencies() {
    let root = crate::TempDir(
        std::env::temp_dir().join(format!("exact-bake-nested-linked-{}", std::process::id())),
    );
    let stage = root.join("stage");
    let put = |path: std::path::PathBuf, text: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let link = |src: &std::path::Path, dst: &std::path::Path| {
        std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(src, dst).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(src, dst).unwrap();
    };

    put(
        stage.join("app.json"),
        r#"{"app":{"id":"com.example.nested","name":"Nested"}}"#,
    );

    // Linked outer inside stage/CI_BUILDER with a real nested inner and a linked mid -> scoped leaf.
    let outer_target = stage.join("CI_BUILDER/packages/outer");
    let mid_target = stage.join("CI_BUILDER/packages/mid");
    put(
        outer_target.join("package.json"),
        r#"{"name":"outer","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        outer_target.join("index.contract"),
        concat!(
            "use Inner from \"inner\"\n",
            "use Mid from \"mid\"\n",
            "component Outer\n  view\n    column\n      Inner()\n      Mid()\n",
        ),
    );
    put(
        outer_target.join("node_modules/inner/package.json"),
        r#"{"name":"inner","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        outer_target.join("node_modules/inner/index.contract"),
        "component Inner\n  view\n    text \"inner\"\n",
    );
    put(
        mid_target.join("package.json"),
        r#"{"name":"mid","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        mid_target.join("index.contract"),
        "use Leaf from \"@acme/leaf\"\ncomponent Mid\n  view\n    Leaf()\n",
    );
    put(
        mid_target.join("node_modules/@acme/leaf/package.json"),
        r#"{"name":"@acme/leaf","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        mid_target.join("node_modules/@acme/leaf/index.contract"),
        "component Leaf\n  view\n    text \"leaf\"\n",
    );
    link(&mid_target, &outer_target.join("node_modules/mid"));
    link(&outer_target, &stage.join("node_modules/outer"));

    // External linked outer outside stage with its own nested inner.
    let ext_outer = root.join("CI_BUILDER/ext-outer");
    put(
        ext_outer.join("package.json"),
        r#"{"name":"ext-outer","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        ext_outer.join("index.contract"),
        "use ExtInner from \"inner\"\ncomponent ExtOuter\n  view\n    ExtInner()\n",
    );
    put(
        ext_outer.join("node_modules/inner/package.json"),
        r#"{"name":"inner","version":"2.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        ext_outer.join("node_modules/inner/index.contract"),
        "component ExtInner\n  view\n    text \"ext-inner\"\n",
    );
    link(&ext_outer, &stage.join("node_modules/ext-outer"));

    // Subdirectory linked outer inside feature/node_modules.
    let sub_outer = stage.join("CI_BUILDER/packages/sub-outer");
    put(
        sub_outer.join("package.json"),
        r#"{"name":"sub-outer","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        sub_outer.join("index.contract"),
        "use SubInner from \"inner\"\ncomponent SubOuter\n  view\n    SubInner()\n",
    );
    put(
        sub_outer.join("node_modules/inner/package.json"),
        r#"{"name":"inner","version":"3.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        sub_outer.join("node_modules/inner/index.contract"),
        "component SubInner\n  view\n    text \"sub-inner\"\n",
    );
    link(&sub_outer, &stage.join("feature/node_modules/sub-outer"));
    put(
        stage.join("feature/panel.contract"),
        "use SubOuter from \"sub-outer\"\ncomponent FeaturePanel\n  view\n    SubOuter()\n",
    );

    // Linked outer whose canonical target also sits under a builder node_modules directory.
    let nm_outer = stage.join("CI_BUILDER/workspace/node_modules/nm-outer");
    put(
        nm_outer.join("package.json"),
        r#"{"name":"nm-outer","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        nm_outer.join("index.contract"),
        "use NmInner from \"inner\"\ncomponent NmOuter\n  view\n    NmInner()\n",
    );
    put(
        nm_outer.join("node_modules/inner/package.json"),
        r#"{"name":"inner","version":"4.0.0","exports":{".":"./index.contract"}}"#,
    );
    put(
        nm_outer.join("node_modules/inner/index.contract"),
        "component NmInner\n  view\n    text \"nm-inner\"\n",
    );
    link(&nm_outer, &stage.join("node_modules/nm-outer"));

    let main = stage.join("app.contract");
    put(
        main.clone(),
        concat!(
            "use Outer from \"outer\"\n",
            "use ExtOuter from \"ext-outer\"\n",
            "use FeaturePanel from \"./feature/panel.contract\"\n",
            "use NmOuter from \"nm-outer\"\n",
            "component App\n  view\n    column\n      Outer()\n      ExtOuter()\n      FeaturePanel()\n      NmOuter()\n",
        ),
    );

    let manifest = contract::Manifest::read(&stage).unwrap();
    let (sources, _) = super::watch_app(&stage, &manifest, Some(&main), false, |_| ()).unwrap();
    let canon = |p: std::path::PathBuf| p.canonicalize().unwrap();

    assert_eq!(
        sources
            .app_names
            .get(&canon(outer_target.join("index.contract")))
            .map(String::as_str),
        Some("node_modules/outer/index.contract")
    );
    assert_eq!(
        sources
            .app_names
            .get(&canon(
                outer_target.join("node_modules/inner/index.contract")
            ))
            .map(String::as_str),
        Some("node_modules/outer/node_modules/inner/index.contract")
    );
    assert_eq!(
        sources
            .app_names
            .get(&canon(mid_target.join("index.contract")))
            .map(String::as_str),
        Some("node_modules/outer/node_modules/mid/index.contract")
    );
    assert_eq!(
        sources
            .app_names
            .get(&canon(
                mid_target.join("node_modules/@acme/leaf/index.contract")
            ))
            .map(String::as_str),
        Some("node_modules/outer/node_modules/mid/node_modules/@acme/leaf/index.contract")
    );
    assert_eq!(
        sources
            .app_names
            .get(&canon(ext_outer.join("node_modules/inner/index.contract")))
            .map(String::as_str),
        Some("node_modules/ext-outer/node_modules/inner/index.contract")
    );
    assert_eq!(
        sources
            .app_names
            .get(&canon(sub_outer.join("node_modules/inner/index.contract")))
            .map(String::as_str),
        Some("feature/node_modules/sub-outer/node_modules/inner/index.contract")
    );
    assert_eq!(
        sources
            .app_names
            .get(&canon(nm_outer.join("index.contract")))
            .map(String::as_str),
        Some("node_modules/nm-outer/index.contract")
    );
    assert_eq!(
        sources
            .app_names
            .get(&canon(nm_outer.join("node_modules/inner/index.contract")))
            .map(String::as_str),
        Some("node_modules/nm-outer/node_modules/inner/index.contract")
    );
    for name in sources.app_names.values() {
        assert!(
            !name.contains("CI_BUILDER"),
            "builder path leaked into logical source name: {name}"
        );
    }
}

#[test]
fn game_apple_host_links_from_baked_set_and_shared_entry_requires_all_capabilities() {
    let game = super::Shape {
        replacement: false,
        composed: false,
    };
    let plan = contract::compile("component App\n  view\n    text \"hi\"\n").unwrap();
    let manifest = contract::Manifest {
        json: serde_json::json!({}),
        id: "dev.exact.kept-game".into(),
        name: "Game".into(),
        declared: true,
    };
    let make_compat = |platform: &str, linked: Vec<&str>| crate::Compat {
        inputs: serde_json::json!({
            "platform": platform,
            "store": { "L": "0" },
            "linked": linked,
        }),
        ..Default::default()
    };
    for platform in ["ios", "macos"] {
        let without = make_compat(platform, vec!["surfaces", "sqlite"]);
        let entry = super::host(
            platform,
            &game,
            std::path::Path::new("."),
            &plan,
            "",
            &without,
            &manifest,
            std::path::Path::new("."),
        );
        assert!(
            entry.contains("exact_apple::host!(AppData, PLAN, COMPAT; linked = EXACT_LINKED);"),
            "{platform}: {entry}"
        );
        assert!(
            !entry.contains("Capability::FoldAccents"),
            "{platform}: {entry}"
        );
        assert!(
            entry.contains("Capability::Surfaces"),
            "{platform}: {entry}"
        );

        let with = make_compat(platform, vec!["surfaces", "fold_accents"]);
        let entry = super::host(
            platform,
            &game,
            std::path::Path::new("."),
            &plan,
            "",
            &with,
            &manifest,
            std::path::Path::new("."),
        );
        assert!(
            entry.contains("Capability::FoldAccents"),
            "{platform}: {entry}"
        );
    }

    let all_ios: Vec<&str> = exact_runner::Capability::ALL
        .iter()
        .map(|c| c.name())
        .collect();
    let all_macos: Vec<&str> = exact_runner::Capability::ALL
        .into_iter()
        .filter(|c| !exact_runner::Uses::MAC_CORE.has(*c))
        .map(exact_runner::Capability::name)
        .collect();
    let without_fold: Vec<&str> = exact_runner::Capability::ALL
        .into_iter()
        .filter(|&c| c != exact_runner::Capability::FoldAccents)
        .map(exact_runner::Capability::name)
        .collect();
    let check = |platform: &str, inputs: serde_json::Value| {
        super::Entry {
            platform,
            constructor: "Default::default()",
            inputs: &inputs,
        }
        .links_all_apple()
    };
    assert!(check("ios", serde_json::json!({"linked": all_ios})));
    assert!(check("ios", serde_json::json!({})));
    assert!(!check("ios", serde_json::json!({"linked": all_macos})));
    assert!(!check("ios", serde_json::json!({"linked": without_fold})));
    assert!(check("macos", serde_json::json!({"linked": all_macos})));
    assert!(check("macos", serde_json::json!({"linked": all_ios})));
    assert!(!check("macos", serde_json::json!({"linked": without_fold})));
    assert!(!check("macos", serde_json::json!({"linked": ["sqlite"]})));
}

#[test]
fn apple_host_bake_counts_tvos_target_in_safe_area_warnings() {
    const MODE: &str = "EXACT_TEST_HOST_TVOS_WARN";
    if std::env::var_os(MODE).is_some() {
        super::bake(
            "apple",
            "",
            &super::Shape::APP,
            (),
            false,
            "()",
            "()",
            |_| Some(String::new()),
        );
        return;
    }
    let app = crate::TempDir(
        std::env::temp_dir().join(format!("exact-host-tvos-warn-{}", std::process::id())),
    );
    let out = crate::TempDir(
        std::env::temp_dir().join(format!("exact-host-tvos-out-{}", std::process::id())),
    );
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"dev.test.tvos","name":"Tvos"},"rust":false,"host":{"web":{},"ios":{}}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        concat!(
            "shape Page\n  platform: string\n",
            "component App\n",
            "  resource page = exactPage() as shape Page\n",
            "  derive ios = page.platform == \"ios\"\n",
            "  view\n",
            "    main\n",
            "      scroll id=\"page\" flex=1\n",
            "        if page.platform == \"tvos\"\n",
            "          view margin-top=\"var(--exact-safe-area-inset-top)\" height=10\n",
            "        view margin-top=(ios ? \"0px\" : \"calc(-56px - var(--exact-safe-area-inset-top))\") height=10\n",
            "        text \"Content\"\n",
        ),
    )
    .unwrap();
    for (target_os, triple, expected) in [
        ("tvos", "aarch64-apple-tvos-sim", 2usize),
        ("ios", "aarch64-apple-ios-sim", 0usize),
    ] {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "host::tests::apple_host_bake_counts_tvos_target_in_safe_area_warnings",
                "--nocapture",
            ])
            .env(MODE, "1")
            .env("CARGO_MANIFEST_DIR", &app.0)
            .env("OUT_DIR", &out.0)
            .env("CARGO_CFG_TARGET_OS", target_os)
            .env("TARGET", triple)
            .env_remove("EXACT_UPDATE_TRUST")
            .env_remove("EXACT_FORMA_SWIFT")
            .output()
            .unwrap();
        let stdout = String::from_utf8(result.stdout).unwrap();
        assert!(
            result.status.success(),
            "{target_os}: {stdout}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let warned: Vec<_> = stdout
            .lines()
            .filter_map(|line| line.strip_prefix("cargo:warning="))
            .filter(|line| line.contains("[lower-value-moves-reader]"))
            .collect();
        assert_eq!(warned.len(), expected, "{target_os}: {warned:?}");
    }
}

#[test]
fn portable_rel_prefixes_drive_like_posix_dirs_and_watch_app_includes_watch_entry_root() {
    assert_eq!(
        super::portable_rel(std::path::Path::new("C:/report.contract")),
        "./C:/report.contract"
    );
    assert_eq!(
        super::portable_rel(std::path::Path::new("views/report.contract")),
        "views/report.contract"
    );
    #[cfg(unix)]
    {
        let root = crate::TempDir(
            std::env::temp_dir().join(format!("exact-bake-watch-root-{}", std::process::id())),
        );
        let stage = root.join("stage");
        let phone = stage.join("CI_BUILDER/phone");
        let watch = stage.join("CI_BUILDER/watch");
        std::fs::create_dir_all(&phone).unwrap();
        std::fs::create_dir_all(watch.join("node_modules/dial")).unwrap();
        std::fs::write(
            stage.join("app.json"),
            r#"{"app":{"id":"com.example.w","name":"W"},"watch":{"source":"watch.contract","component":"Watch"}}"#,
        )
        .unwrap();
        std::fs::write(
            phone.join("app.contract"),
            "component App\n  view\n    text \"p\"\n",
        )
        .unwrap();
        std::fs::write(
            watch.join("node_modules/dial/package.json"),
            r#"{"name":"dial","version":"1.0.0","exports":{".":"./index.contract"}}"#,
        )
        .unwrap();
        std::fs::write(
            watch.join("node_modules/dial/index.contract"),
            "component Dial\n  view\n    text \"d\"\n",
        )
        .unwrap();
        std::fs::write(
            watch.join("watch.contract"),
            "use Dial from \"dial\"\ncomponent Watch\n  view\n    Dial()\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(phone.join("app.contract"), stage.join("app.contract")).unwrap();
        std::os::unix::fs::symlink(watch.join("watch.contract"), stage.join("watch.contract"))
            .unwrap();
        let manifest = contract::Manifest::read(&stage).unwrap();
        let (sources, _) = super::watch_app(
            &stage,
            &manifest,
            Some(&stage.join("app.contract")),
            false,
            |_| (),
        )
        .unwrap();
        let dial = watch
            .join("node_modules/dial/index.contract")
            .canonicalize()
            .unwrap();
        assert_eq!(
            sources.watch_names.get(&dial).map(String::as_str),
            Some("node_modules/dial/index.contract")
        );
    }
}

/// A game's Linux and Windows host entries compose Rust hatches (`write_desktop_hatches`)
/// while keeping a game's packages from the plan (expo/exact#1468).
#[test]
fn game_desktop_hosts_compose_hatches_while_keeping_plan_packages() {
    let dir = std::env::temp_dir().join(format!(
        "exact-bake-game-hatch-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let out = dir.join("out");
    std::fs::create_dir_all(dir.join("modules/linux")).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        dir.join("app.json"),
        serde_json::json!({
            "name": "HatchGame",
            "app": { "id": "dev.exact.hatch-game", "name": "HatchGame" },
            "hatches": { "beacon": ["linux"] }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.join("modules/linux/hatches.rs"),
        "pub struct ExactHatches;\n",
    )
    .unwrap();

    let game = super::Shape {
        replacement: false,
        composed: false,
    };
    let plan = contract::compile("component App\n  view\n    text \"hi\"\n").unwrap();
    let manifest = contract::Manifest::read(&dir).unwrap();
    let compat = crate::Compat {
        inputs: serde_json::json!({
            "platform": "linux",
            "store": { "L": "0" },
        }),
        ..Default::default()
    };
    let entry = super::host(
        "linux",
        &game,
        &dir,
        &plan,
        "x86_64-unknown-linux-gnu",
        &compat,
        &manifest,
        &out,
    );
    assert!(
        entry.contains(r#"include!(concat!(env!("OUT_DIR"), "/hatches.rs"));"#),
        "game Linux entry must include hatches.rs: {entry}"
    );
    assert!(
        entry.contains(
            "exact_painted::Composed { packages: exact_packages(), hatches: exact_hatches() }"
        ),
        "game Linux entry must pass exact_hatches(): {entry}"
    );
    assert!(
        !entry.contains(r#"include!(concat!(env!("OUT_DIR"), "/packages.rs"));"#),
        "game Linux entry must keep plan_packages inline rather than packages.rs: {entry}"
    );
    assert!(
        entry.contains("fn exact_packages()"),
        "game Linux entry must still define exact_packages() from the plan: {entry}"
    );
    let hatches = std::fs::read_to_string(out.join("hatches.rs")).unwrap();
    assert!(
        hatches.contains("beacon") && hatches.contains("fn exact_hatches()"),
        "hatches.rs must expose the declared Linux hatch word: {hatches}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
