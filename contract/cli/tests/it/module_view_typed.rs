//! LLP 1133.021 §9 items 1 and 2, through `@fixture/pinboard`, a package
//! written beside the app as an installed one: a view's record and list
//! props reach the implementation as JSON under their names; a prop's type
//! is held to the declaration (`contract-view-prop`); and an event the view
//! declares beyond the nine runs its handler with the typed record the
//! implementation sent.

use crate::source::{boxed, NoData, Source};
use exact_kernel::{Dimension, ObjectFit, PropId, StyleId};
use exact_runner::{Event, Runner, Value};
use serde_json::json;
use std::path::PathBuf;

const INTERFACE: &str = r#"{
  "kind": "interface",
  "name": "@fixture/pinboard",
  "version": "1.0.0",
  "shapes": {
    "Pin": { "id": "string", "latitude": "number", "longitude": "number", "title": "option<string>" },
    "Camera": { "latitude": "number", "longitude": "number", "zoom": "number" }
  },
  "views": {
    "pin-board": {
      "props": { "latitude": "number", "zoomLevel": "option<number>", "pins": "option<Pin[]>", "focus": "option<Pin>", "object-fit": "option<string>", "fontSize": "option<number>", "mode": "option<enum<rent|order>>" },
      "events": ["change", { "event": "moveend", "args": ["Camera"] }, { "event": "modechange", "args": ["enum<rent|order>"] }]
    }
  },
  "names": []
}"#;

const APP: &str = r#"use Pin, Camera from "@fixture/pinboard"

component App
  state zoom = 11
  state moved = ""
  state picked = ""
  derive pins = [Pin(id="ferry", latitude=37.7955, longitude=-122.3937, title=some("Ferry \"Building\"")), Pin(id="pier", latitude=37.8087, longitude=-122.4098, title=none)]
  action ended(c: Camera)
    moved = `${c.latitude} ${c.longitude} ${c.zoom}`
    zoom = c.zoom
  action pick(id: string)
    picked = id
  view
    column
      pin-board testId="board" latitude=37.8 zoomLevel=zoom pins=pins moveend=ended change=pick
"#;

struct App(PathBuf);
impl App {
    fn new(name: &str, app: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("exact-typed-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let at = path.join("node_modules/@fixture/pinboard");
        std::fs::create_dir_all(&at).unwrap();
        let manifest = json!({ "name": "@fixture/pinboard", "version": "1.0.0", "exports": { ".": "./exact.json" } });
        std::fs::write(at.join("package.json"), manifest.to_string()).unwrap();
        std::fs::write(at.join("exact.json"), INTERFACE).unwrap();
        let manifest = json!({ "name": "app", "dependencies": { "@fixture/pinboard": "1.0.0" } });
        std::fs::write(path.join("package.json"), manifest.to_string()).unwrap();
        std::fs::write(path.join("app.contract"), app).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn compile(&self) -> Result<exact_plan::Plan, Vec<contract::CompileError>> {
        contract::compile_path_all(&self.0.join("app.contract"), false).map(|(plan, _)| plan)
    }
}
impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn boot(app: &App) -> Runner<Source> {
    Runner::boot(
        app.compile().unwrap_or_else(|e| panic!("{e:?}")),
        boxed(NoData),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn props(r: &Runner<Source>) -> serde_json::Value {
    let key = r.kernel().find_by_test_id("board")[0];
    let node = r.kernel().node_by_key(key).unwrap();
    serde_json::from_str(node.props.str(PropId::NativeViewProps).unwrap()).unwrap()
}

#[test]
fn a_record_list_prop_reaches_the_view_as_its_json() {
    let app = App::new("props", APP);
    let r = boot(&app);
    let props = props(&r);
    assert_eq!(props["latitude"], "37.8");
    assert_eq!(props["zoomLevel"], "11");
    let pins: serde_json::Value = serde_json::from_str(props["pins"].as_str().unwrap()).unwrap();
    assert_eq!(
        pins,
        json!([
            { "id": "ferry", "latitude": 37.7955, "longitude": -122.3937, "title": "Ferry \"Building\"" },
            { "id": "pier", "latitude": 37.8087, "longitude": -122.4098 }
        ])
    );
}

#[test]
fn an_implementation_dependency_keeps_the_interfaces_view_declaration() {
    for package in ["@acme/pinboard-web", "@zoo/pinboard-web"] {
        let app = App::new("implementation", APP);
        let at = app.0.join("node_modules").join(package);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(
            at.join("package.json"),
            json!({ "name": package, "version": "1.0.0", "exports": { ".": "./exact.json" } })
                .to_string(),
        )
        .unwrap();
        std::fs::write(
            at.join("exact.json"),
            json!({
                "kind": "implementation", "implements": "@fixture/pinboard@^1.0",
                "platform": "web", "views": ["pin-board"]
            })
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            app.0.join("package.json"),
            json!({ "dependencies": { package: "1.0.0", "@fixture/pinboard": "1.0.0" } })
                .to_string(),
        )
        .unwrap();
        let mut declaration: serde_json::Value = serde_json::from_str(INTERFACE).unwrap();
        declaration["views"]["pin-board"]["displayed"] = json!(true);
        declaration["views"]["pin-board"]["props"]["latitude"] =
            json!({ "type": "number", "binds": true });
        std::fs::write(
            app.0.join("node_modules/@fixture/pinboard/exact.json"),
            declaration.to_string(),
        )
        .unwrap();
        let mut r = boot(&app);
        assert_eq!(props(&r)["latitude"], "37.8");
        let pins: serde_json::Value =
            serde_json::from_str(props(&r)["pins"].as_str().unwrap()).unwrap();
        assert_eq!(pins[0]["id"], "ferry");
        let view = &r.plan().views[0];
        assert!(view.displayed);
        assert_eq!(r.plan().str(view.binds), "latitude");
        let key = r.kernel().find_by_test_id("board")[0];
        let id = r.kernel().node_by_key(key).unwrap().id;
        let sent = json!({ "exact:event": "moveend", "args": [{ "latitude": 1, "longitude": 2, "zoom": 13 }] });
        r.dispatch(id, Event::Message(sent.to_string())).unwrap();
        assert_eq!(r.slot("moved"), Some(&Value::str("1 2 13")));
        for (before, after, name) in [
            (
                "latitude=37.8 zoomLevel=",
                "latitdue=37.8 zoomLevel=",
                "latitdue",
            ),
            ("moveend=ended", "zoomend=ended", "zoomend"),
        ] {
            std::fs::write(app.0.join("app.contract"), APP.replace(before, after)).unwrap();
            let refused = app.compile().map(|_| ()).unwrap_err();
            assert!(
                refused.iter().any(
                    |e| e.id == "lower-native-attr" && e.message.contains(&format!("`{name}`"))
                ),
                "{package}: {refused:?}"
            );
        }
    }
}

/// A non-layout prop may share a known attribute's name, as `exact-camera`'s
/// `object-fit` does; layout attributes still bind to the box.
#[test]
fn a_declared_prop_the_table_also_names_reaches_the_view() {
    let app = App::new(
        "table",
        &APP.replace(
            "  state picked = \"\"\n",
            "  state picked = \"\"\n  state fit = \"cover\"\n",
        )
        .replace(
            "testId=\"board\"",
            "testId=\"board\" object-fit=fit width=200 height=200",
        ),
    );
    let r = boot(&app);
    let props = props(&r);
    assert_eq!(props["object-fit"], "cover", "{props}");
    assert!(props.get("width").is_none(), "{props}");
    assert!(props.get("height").is_none(), "{props}");
    let key = r.kernel().find_by_test_id("board")[0];
    let style = &r.kernel().node_by_key(key).unwrap().style;
    assert!(style.mask.has(StyleId::Width));
    assert_eq!(style.width, Dimension::Points(200.0));
    assert_eq!(style.height, Dimension::Points(200.0));
}

#[test]
fn a_package_cannot_declare_a_layout_attribute_as_a_view_prop() {
    for name in ["width", "min-width", "padding", "flex", "border"] {
        for attr in ["", " width=200", " class=Wide"] {
            let app = App::new(
                "layout",
                &APP.replace(
                    "\ncomponent App",
                    "\nstyle Wide\n  width=\"100%\"\n\ncomponent App",
                )
                .replace("testId=\"board\"", &format!("testId=\"board\"{attr}")),
            );
            let mut declaration: serde_json::Value = serde_json::from_str(INTERFACE).unwrap();
            declaration["views"]["pin-board"]["props"][name] =
                json!({ "type": "option<number>", "binds": true });
            std::fs::write(
                app.0.join("node_modules/@fixture/pinboard/exact.json"),
                declaration.to_string(),
            )
            .unwrap();
            let errors = app.compile().expect_err("a layout prop must be refused");
            assert!(
                errors.iter().any(|e| e.id == "bake-view-prop-layout"
                    && e.message.contains("@fixture/pinboard")
                    && e.message.contains("`pin-board`")
                    && e.message.contains(&format!("`{name}`"))),
                "{name}{attr}: {errors:?}"
            );
        }
    }
}

#[test]
fn a_class_styles_the_box_without_setting_a_declared_view_prop() {
    for (attr, expected) in [("", None), (" object-fit=\"cover\"", Some("cover"))] {
        let app = App::new(
            "classed",
            &APP.replace(
                "\ncomponent App",
                "\nstyle Preview\n  width=\"100%\"\n  object-fit=\"contain\"\n\ncomponent App",
            )
            .replace(
                "testId=\"board\"",
                &format!("testId=\"board\" class=Preview{attr}"),
            ),
        );
        let r = boot(&app);
        assert_eq!(props(&r)["object-fit"].as_str(), expected);
        let key = r.kernel().find_by_test_id("board")[0];
        let style = &r.kernel().node_by_key(key).unwrap().style;
        assert!(style.mask.has(StyleId::Width));
        assert_eq!(style.width, Dimension::Percent(100.0));
        assert!(style.mask.has(StyleId::ObjectFit));
        assert_eq!(style.object_fit, ObjectFit::Contain);
    }
}

#[test]
fn the_camera_declaration_still_accepts_object_fit() {
    let app = App::new(
        "camera",
        "component App\n  state fit = \"cover\"\n  view\n    exact-camera testId=\"board\" object-fit=fit width=200\n",
    );
    std::fs::write(
        app.0.join("node_modules/@fixture/pinboard/exact.json"),
        include_str!("../../../../packages/camera/exact.json"),
    )
    .unwrap();
    let r = boot(&app);
    assert_eq!(props(&r)["object-fit"], "cover");
    let key = r.kernel().find_by_test_id("board")[0];
    assert_eq!(
        r.kernel().node_by_key(key).unwrap().style.width,
        Dimension::Points(200.0)
    );
}

/// A renamed spelling is refused with its CSS name even where the view
/// declares it: `fontSize` is `font-size` whatever a package says.
#[test]
fn a_declared_prop_under_a_renamed_spelling_is_still_refused() {
    let app = App::new(
        "renamed",
        &APP.replace("testId=\"board\"", "testId=\"board\" fontSize=16"),
    );
    let refused = app.compile().unwrap_err();
    assert!(
        refused.iter().any(|e| e.message.contains("`font-size`")),
        "{refused:?}"
    );
}

#[test]
fn a_prop_is_held_to_its_declared_type() {
    let wrong = App::new(
        "wrong",
        &APP.replace("latitude=37.8 zoomLevel", "latitude=\"north\" zoomLevel"),
    );
    let refused = wrong.compile().unwrap_err();
    assert!(
        refused
            .iter()
            .any(|e| e.id == "contract-view-prop" && e.message.contains("`latitude`")),
        "{refused:?}"
    );
    let record = App::new("record", &APP.replace("pins=pins", "pins=first(pins)"));
    let refused = record.compile().unwrap_err();
    assert!(
        refused
            .iter()
            .any(|e| e.id == "contract-view-prop" && e.message.contains("`pins`")),
        "{refused:?}"
    );
}

/// An enum is held to a declared enum by its cases: a prop takes one whose
/// every case the package names, and an event's handler one that holds
/// every case the event carries.
#[test]
fn an_enum_is_held_to_the_cases_a_view_declares() {
    let with = |state: &str, param: &str| {
        APP.replace(
            "  state picked = \"\"\n",
            &format!("  state picked = \"\"\n  state mode: {state} = \"rent\"\n  action switched(m: {param})\n    picked = m\n"),
        )
        .replace(" change=pick", " change=pick mode=mode modechange=switched")
    };
    let refused = |name: &str, src: &str| -> Vec<String> {
        match App::new(name, src).compile() {
            Ok(_) => Vec::new(),
            Err(errors) => errors.iter().map(|e| e.id.to_string()).collect(),
        }
    };
    let rent = "enum<\"rent\">";
    let wide = "enum<\"rent\", \"order\", \"late\">";
    assert_eq!(
        refused("enum-fits", &with(rent, wide)),
        Vec::<String>::new()
    );
    assert_eq!(
        refused("enum-prop", &with(wide, wide)),
        ["contract-view-prop"]
    );
    assert_eq!(
        refused("enum-event", &with(rent, rent)),
        ["lower-handler-type"]
    );
}

#[test]
fn a_package_view_refuses_undeclared_props() {
    for (before, after, name) in [
        (
            "latitude=37.8 zoomLevel=",
            "latitdue=37.8 zoomLevel=",
            "latitdue",
        ),
        ("zoomLevel=zoom", "zoomLevell=zoom", "zoomLevell"),
    ] {
        let app = App::new("unknown-prop", &APP.replace(before, after));
        let refused = app
            .compile()
            .map(|_| ())
            .expect_err("an undeclared prop must be refused");
        assert!(
            refused.iter().any(|e| e.id == "lower-native-attr"
                && e.message.contains(&format!("`{name}`"))
                && e.message.contains("`pin-board`")),
            "{after}: {refused:?}"
        );
    }
}

#[test]
fn a_package_view_refuses_undeclared_handlers() {
    for handler in ["zoomend=\"ended\"", "zoomend=ended"] {
        let app = App::new("unknown-event", &APP.replace("moveend=ended", handler));
        let refused = app
            .compile()
            .map(|_| ())
            .expect_err("an undeclared handler must be refused");
        assert!(
            refused.iter().any(|e| e.id == "lower-native-attr"
                && e.message.contains("`zoomend`")
                && e.message.contains("`pin-board`")),
            "{handler}: {refused:?}"
        );
    }
}

#[test]
fn an_empty_package_view_declaration_still_refuses_unknown_attributes() {
    let app = App::new(
        "empty-view",
        "component App\n  view\n    pin-board latitude=37.8\n",
    );
    let mut declaration: serde_json::Value = serde_json::from_str(INTERFACE).unwrap();
    declaration["views"]["pin-board"] = json!({});
    std::fs::write(
        app.0.join("node_modules/@fixture/pinboard/exact.json"),
        declaration.to_string(),
    )
    .unwrap();
    let refused = app
        .compile()
        .map(|_| ())
        .expect_err("no package props are declared");
    assert!(
        refused.iter().any(|e| e.id == "lower-native-attr"
            && e.message.contains("`latitude`")
            && e.message.contains("`pin-board`")),
        "{refused:?}"
    );
}

#[test]
fn a_package_view_keeps_box_attributes_and_common_events() {
    let app = App::new(
        "common-event",
        &APP.replace(
            "testId=\"board\"",
            "testId=\"board\" width=200 height=100 role=\"img\" aria-label=\"Pins\" message=pick",
        ),
    );
    let mut r = boot(&app);
    let key = r.kernel().find_by_test_id("board")[0];
    let node = r.kernel().node_by_key(key).unwrap();
    assert_eq!(node.style.width, Dimension::Points(200.0));
    assert_eq!(node.style.height, Dimension::Points(100.0));
    assert_eq!(node.props.str(PropId::AccessibilityRole), Some("img"));
    assert_eq!(node.props.str(PropId::AccessibilityLabel), Some("Pins"));
    r.dispatch(node.id, Event::Message("ferry".into())).unwrap();
    assert_eq!(r.slot("picked"), Some(&Value::str("ferry")));
    assert_eq!(props(&r)["latitude"], "37.8");
    assert!(props(&r).get("message").is_none());
}

#[test]
fn an_app_module_keeps_arbitrary_scalar_props() {
    let app = App::new(
        "app-module",
        "component App\n  state zoom = 11\n  view\n    local-board testId=\"board\" latitdue=37.8 zoomLevell=zoom zoomend=\"ended\" enabled=true\n",
    );
    std::fs::write(
        app.0.join("app.json"),
        json!({
            "app": { "id": "com.exact.typed", "name": "Typed" },
            "modules": ["local-board"]
        })
        .to_string(),
    )
    .unwrap();
    let r = boot(&app);
    assert_eq!(
        props(&r),
        json!({ "latitdue": "37.8", "zoomLevell": "11", "zoomend": "ended", "enabled": "true" })
    );
}

#[test]
fn a_declared_event_runs_its_handler_with_the_record_sent() {
    let app = App::new("event", APP);
    let mut r = boot(&app);
    let key = r.kernel().find_by_test_id("board")[0];
    let id = r.kernel().node_by_key(key).unwrap().id;
    let sent = json!({ "exact:event": "moveend", "args": [{ "latitude": 37.79, "longitude": -122.4, "zoom": 13 }] });
    r.dispatch(id, Event::Message(sent.to_string())).unwrap();
    assert_eq!(r.slot("moved"), Some(&Value::str("37.79 -122.4 13")));
    assert_eq!(props(&r)["zoomLevel"], "13");
    // An event the view does not declare runs nothing.
    let other = json!({ "exact:event": "zoomend", "args": [] });
    r.dispatch(id, Event::Message(other.to_string())).unwrap();
    assert_eq!(r.slot("moved"), Some(&Value::str("37.79 -122.4 13")));
    // A handler whose action does not take the event's record is refused.
    let wrong = App::new(
        "arity",
        &APP.replace("action ended(c: Camera)", "action ended(c: Pin)")
            .replace(
                "    moved = `${c.latitude} ${c.longitude} ${c.zoom}`\n    zoom = c.zoom\n",
                "    moved = c.id\n",
            ),
    );
    let refused = wrong.compile().unwrap_err();
    assert!(
        refused.iter().any(|e| e.id == "lower-handler-type"),
        "{refused:?}"
    );
}

#[test]
fn a_views_declared_event_runs_its_action_without_the_person_for_the_geometry_fence() {
    // `moveend` is the view's own event, which its implementation sends, so an action it runs
    // that focuses by a geometry fact is refused as a task's would be (LLP 1123 D6)
    let src = APP
        .replace(
            "component App\n",
            "shape G\n  available: bool\ncomponent App\n  resource g = exactGeometry(\"hero\") as shape G\n",
        )
        .replace(
            "    zoom = c.zoom\n",
            "    zoom = c.zoom\n    if g.available\n      focus(\"name\")\n",
        )
        .replace("    column\n", "    column id=\"hero\"\n")
        + "      input aria-label=\"Name\" id=\"name\"\n";
    let app = App::new("fence", &src);
    let errors = app.compile().map(|_| ()).unwrap_err();
    let fenced = errors.iter().find(|e| e.id == "bake-geometry-feedback");
    let message = fenced.map(|e| e.message.as_str()).unwrap_or_default();
    assert!(
        message.contains("`moveend` runs `ended` without the person"),
        "{errors:?}"
    );
}

const MAP_STYLE: &str = r#" apple.mapType="satellite" apple.emphasisStyle="muted" android.mapType="terrain" android.mapId="8e0a97af9386fef""#;
fn map_src(extra: &str) -> String {
    format!("use MapMarker from \"@exact/maps\"\ncomponent App\n  derive pins = [MapMarker(id=\"ferry\", latitude=37.7955, longitude=-122.3937, title=some(\"Ferry\"), badge=none, image=none, zIndex=none)]\n  view\n    column\n      exact-map testId=\"board\" latitude=37.7946 longitude=-122.404 zoomLevel=15 markers=pins{extra} width=\"100%\" height=240\n")
}
fn put(path: PathBuf, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}
fn maps_app(name: &str, src: &str, legacy: bool) -> App {
    let app = App::new(name, src);
    let m = app.0.join("node_modules/@exact/maps");
    let pkg = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/maps");
    let load = |f| std::fs::read_to_string(pkg.join(f)).unwrap();
    let mut iface: serde_json::Value = serde_json::from_str(&load("exact.json")).unwrap();
    let current = iface["version"].as_str().unwrap().to_string();
    let ver = if legacy { "1.1.0" } else { &current };
    if legacy {
        iface["version"] = json!(ver);
        let p = iface["views"]["exact-map"]["props"]
            .as_object_mut()
            .unwrap();
        for key in [
            "apple.mapType",
            "apple.emphasisStyle",
            "android.mapType",
            "android.mapId",
        ] {
            p.remove(key);
        }
    }
    put(m.join("exact.json"), &iface.to_string());
    let pkg_json = load("package.json").replace(&current, ver);
    put(m.join("package.json"), &pkg_json);
    for rel in ["apple/exact.json", "web/exact.json", "android/exact.json"] {
        put(m.join(rel), &load(rel));
    }
    let deps = format!(r#"{{"name":"app","dependencies":{{"@exact/maps":"{ver}"}}}}"#);
    put(app.0.join("package.json"), &deps);
    app
}
fn check_styled(plan: exact_plan::Plan) -> Result<(), ()> {
    let k = exact_kernel::Kernel::with_monospace();
    let p = props(&Runner::boot(plan, boxed(NoData), k, Default::default(), "/").unwrap());
    assert!(
        p["apple.mapType"] == "satellite"
            && p["apple.emphasisStyle"] == "muted"
            && p["android.mapType"] == "terrain"
            && p["android.mapId"] == "8e0a97af9386fef"
    );
    Ok(())
}
fn add_second_provider(app: &App) {
    let d = app.0.join("node_modules/@acme/maps-ios");
    let pkg = r#"{"name":"@acme/maps-ios","version":"1.0.0","exports":{".":"./exact.json"},"forma":"maps-ios.forma"}"#;
    let decl = r#"{"kind":"implementation","implements":"@exact/maps@^1.0","platform":"apple","targets":["ios"],"views":["exact-map"]}"#;
    let iface: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(app.0.join("node_modules/@exact/maps/exact.json")).unwrap(),
    )
    .unwrap();
    let ver = iface["version"].as_str().unwrap();
    let deps = format!(
        r#"{{"name":"app","dependencies":{{"@exact/maps":"{ver}","@acme/maps-ios":"1.0.0"}}}}"#
    );
    put(d.join("package.json"), pkg);
    put(d.join("maps-ios.forma"), "color accent = #123456\n");
    put(d.join("exact.json"), decl);
    put(app.0.join("package.json"), &deps);
}
fn same_as_legacy(name: &str, setup: impl FnOnce(&App, &App)) {
    let src = map_src("");
    let base = maps_app(&format!("{name}-base"), &src, true);
    let app = maps_app(name, &src, false);
    setup(&base, &app);
    let (a, b) = (app.compile().unwrap(), base.compile().unwrap());
    assert_eq!(a.encode(), b.encode());
}

#[test]
fn an_unstyled_map_builds_when_app_json_names_a_missing_ios_provider() {
    same_as_legacy("maps-missing-ios", |base, app| {
        let plain = r#"{"app":{"id":"com.exact.maptest","name":"Map Test"}}"#;
        let missing = r#"{"app":{"id":"com.exact.maptest","name":"Map Test"},"implementations":{"@exact/maps":{"ios":"@missing/maps-ios"}}}"#;
        put(base.0.join("app.json"), plain);
        put(app.0.join("app.json"), missing);
    });
}

#[test]
fn an_unused_second_maps_provider_with_its_own_design_changes_nothing() {
    same_as_legacy("maps-second-provider", |_, app| add_second_provider(app));
}

#[test]
fn a_styled_map_reads_no_file_an_unstyled_one_does_not() {
    let app = maps_app("maps-sources", &map_src(""), false);
    add_second_provider(&app);
    let path = app.0.join("app.contract");
    let unstyled = contract::source_graph(&path);
    std::fs::write(&path, map_src(MAP_STYLE)).unwrap();
    let styled = contract::source_graph(&path);
    assert!(unstyled.errors.is_empty() && styled.errors.is_empty());
    assert!(styled.sources == unstyled.sources && styled.consulted == unstyled.consulted);
    let iface = app.0.join("node_modules/@exact/maps/exact.json");
    assert!(styled.sources.iter().any(|s| s.path == iface));
    let ok = |p: &PathBuf| {
        !p.ends_with("apple/exact.json")
            && !p.ends_with("android/exact.json")
            && !p.to_string_lossy().contains("@acme")
    };
    assert!(styled.sources.iter().all(|s| ok(&s.path)) && styled.consulted.iter().all(ok));
}

#[test]
fn a_word_under_a_platform_test_has_no_executor_guard() {
    use exact_runner::page::Platform;
    use exact_runner::time::{launching_with, Launch};
    let src = format!("shape Page\n  platform: string\ncomponent App\n  resource page = exactPage() as shape Page\n  view\n    column\n      exact-map testId=\"outside\" latitude=37.7946 longitude=-122.404 zoomLevel=15{MAP_STYLE}\n      if page.platform == \"ios\"\n        exact-map testId=\"board\" latitude=37.7946 longitude=-122.404 zoomLevel=15{MAP_STYLE}\n");
    let app = maps_app("maps-platform-branch", &src, false);
    let plan = app.compile().unwrap();
    let mut codes = Vec::new();
    for b in plan.bindings.iter() {
        if b.kind == exact_plan::BindingKind::Prop && b.id == PropId::NativeViewProps as u16 {
            codes.push(plan.read_code(plan.code(b.expr)).0);
        }
    }
    assert!(codes.len() == 2 && codes[0] == codes[1]);
    let mut launch = Launch::NONE;
    launch.platform = Some(Platform::Ios);
    let run = || launching_with(launch, || check_styled(plan));
    Platform::Macos.boot(run).unwrap();
}

#[test]
fn a_styled_plan_is_the_same_for_every_target() {
    let (s_env, o_env) = ("EXACT_MAP_STYLE_TARGET_SRC", "EXACT_MAP_STYLE_TARGET_OUT");
    if let (Some(src), Some(out)) = (std::env::var_os(s_env), std::env::var_os(o_env)) {
        let (plan, _) = contract::compile_path_all(std::path::Path::new(&src), false).unwrap();
        let bytes = contract::bake(plan, boxed(NoData)).unwrap().encode();
        return std::fs::write(out, bytes).unwrap();
    }
    let app = maps_app("maps-target-invariant", &map_src(MAP_STYLE), false);
    let (src, exe) = (app.0.join("app.contract"), std::env::current_exe().unwrap());
    let test = "module_view_typed::a_styled_plan_is_the_same_for_every_target";
    let build = |target: &str| {
        let out = app.0.join(format!("{target}.plan"));
        let envs = std::env::vars_os()
            .filter(|(k, _)| !k.to_string_lossy().starts_with("CARGO_CFG_TARGET_"));
        let mut cmd = std::process::Command::new(&exe);
        cmd.args(["--exact", test, "--test-threads=1"]);
        cmd.env_clear().envs(envs);
        cmd.env(s_env, &src).env(o_env, &out).env("TARGET", target);
        assert!(cmd.output().unwrap().status.success(), "{target}");
        std::fs::read(&out).unwrap()
    };
    let ios = build("aarch64-apple-ios-sim");
    assert_eq!(ios, build("aarch64-linux-android"));
    check_styled(exact_plan::Plan::decode(&ios).unwrap()).unwrap();
}

#[test]
fn apple_map_style_props_follow_the_interface_enum_declaration() {
    let (mt, mts) = ("apple.mapType", "standard|satellite|hybrid|mutedStandard");
    for (st, name, val, want) in [
        ("", mt, "\"roadmap\"", mts),
        ("", "apple.emphasisStyle", "\"bold\"", "default|muted"),
        ("  state k = \"satellite\"\n", mt, "k", ""),
        (
            "  state on = true\n",
            mt,
            "(on ? \"satellite\" : \"roadmap\")",
            mts,
        ),
        (
            "  state on = true\n  state k = \"satellite\"\n",
            mt,
            "(on ? k : \"hybrid\")",
            mts,
        ),
    ] {
        let src = format!("component App\n{st}  view\n    column\n      exact-map testId=\"board\" latitude=37.8 longitude=-122.4 {name}={val}\n");
        let err = maps_app("maps-bad", &src, false).compile().unwrap_err();
        let ok = |e: &contract::CompileError| {
            e.id == "contract-view-prop"
                && e.message.contains(name)
                && e.message.contains(want)
                && e.span.end_col - e.span.col == name.len() as u32
        };
        assert!(err.iter().any(ok), "{err:?}");
    }
    let cond_src = "component App\n  state on = true\n  action flip\n    on = !on\n  view\n    column\n      exact-map testId=\"board\" latitude=37.8 longitude=-122.4 apple.mapType=(on ? \"satellite\" : \"hybrid\") apple.emphasisStyle=(on ? some(\"muted\") : none)\n      button testId=\"flip\" press=flip\n        text \"Flip\"\n";
    let mut r = boot(&maps_app("maps-cond", cond_src, false));
    assert_eq!(props(&r)["apple.mapType"], "satellite");
    assert_eq!(props(&r)["apple.emphasisStyle"], "muted");
    let key = r.kernel().find_by_test_id("flip")[0];
    let btn = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(btn, Event::Press).unwrap();
    assert_eq!(props(&r)["apple.mapType"], "hybrid");
    assert!(props(&r).get("apple.emphasisStyle").is_none());

    let dyn_src = "component App\n  state k: option<enum<\"standard\", \"satellite\">> = some(\"satellite\")\n  action clear\n    k = none\n  view\n    column\n      exact-map testId=\"board\" latitude=37.8 longitude=-122.4 apple.mapType=k\n      button testId=\"clear\" press=clear\n        text \"Clear\"\n";
    let mut r = boot(&maps_app("maps-dyn", dyn_src, false));
    assert_eq!(props(&r)["apple.mapType"], "satellite");
    let key = r.kernel().find_by_test_id("clear")[0];
    let btn = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(btn, Event::Press).unwrap();
    assert!(props(&r).get("apple.mapType").is_none());
}

#[test]
fn android_map_style_props_follow_the_interface_declaration() {
    for word in ["normal", "satellite", "hybrid", "terrain"] {
        let src = map_src(&format!(
            r#" android.mapType="{word}" android.mapId="8e0a97af9386fef""#
        ));
        let r = boot(&maps_app("maps-android-ok", &src, false));
        let p = props(&r);
        assert_eq!(p["android.mapType"], word);
        assert_eq!(p["android.mapId"], "8e0a97af9386fef");
    }
    let (mt, mts) = ("android.mapType", "normal|satellite|hybrid|terrain");
    for (st, name, val, want) in [
        ("", mt, "\"roadmap\"", mts),
        ("", mt, "\"mutedStandard\"", mts),
        ("  state k = \"satellite\"\n", mt, "k", ""),
        (
            "  state on = true\n",
            mt,
            "(on ? \"satellite\" : \"mutedStandard\")",
            mts,
        ),
        (
            "  state on = true\n  state k = \"satellite\"\n",
            mt,
            "(on ? k : \"hybrid\")",
            mts,
        ),
        ("", "android.mapId", "42", ""),
    ] {
        let src = format!("component App\n{st}  view\n    column\n      exact-map testId=\"board\" latitude=37.8 longitude=-122.4 {name}={val}\n");
        let err = maps_app("maps-android-bad", &src, false)
            .compile()
            .unwrap_err();
        let ok = |e: &contract::CompileError| {
            e.id == "contract-view-prop"
                && e.message.contains(name)
                && e.message.contains(want)
                && e.span.end_col - e.span.col == name.len() as u32
        };
        assert!(err.iter().any(ok), "{name}={val}: {err:?}");
    }
    let cond_src = "component App\n  state on = true\n  action flip\n    on = !on\n  view\n    column\n      exact-map testId=\"board\" latitude=37.8 longitude=-122.4 android.mapType=(on ? \"satellite\" : \"hybrid\")\n      button testId=\"flip\" press=flip\n        text \"Flip\"\n";
    let mut r = boot(&maps_app("maps-android-cond", cond_src, false));
    assert_eq!(props(&r)["android.mapType"], "satellite");
    let key = r.kernel().find_by_test_id("flip")[0];
    let btn = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(btn, Event::Press).unwrap();
    assert_eq!(props(&r)["android.mapType"], "hybrid");
    let dyn_src = "component App\n  state mt: option<enum<\"normal\", \"satellite\", \"hybrid\", \"terrain\">> = some(\"satellite\")\n  state mid: option<string> = some(\"8e0a97af9386fef\")\n  action clear\n    mt = none\n    mid = none\n  view\n    column\n      exact-map testId=\"board\" latitude=37.8 longitude=-122.4 android.mapType=mt android.mapId=mid\n      button testId=\"clear\" press=clear\n        text \"Clear\"\n";
    let mut r = boot(&maps_app("maps-android-dyn", dyn_src, false));
    assert_eq!(props(&r)["android.mapType"], "satellite");
    assert_eq!(props(&r)["android.mapId"], "8e0a97af9386fef");
    let key = r.kernel().find_by_test_id("clear")[0];
    let btn = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(btn, Event::Press).unwrap();
    assert!(props(&r).get("android.mapType").is_none());
    assert!(props(&r).get("android.mapId").is_none());
}

#[test]
fn map_marker_image_shape_compiles_and_serializes_into_native_props() {
    let src = r#"use MapBadge, MapMarker, MapMarkerAnchor, MapMarkerImage from "@exact/maps"
component App
  derive pins = [
    MapMarker(
      id="cafe",
      latitude=37.7955,
      longitude=-122.3937,
      title=some("Cafe"),
      badge=none,
      image=some(MapMarkerImage(src="assets/pin-cafe.png", width=32, height=40, anchor=none, selected=none)),
      zIndex=some(10)
    ),
    MapMarker(
      id="area",
      latitude=37.8024,
      longitude=-122.4058,
      title=some("North Beach"),
      badge=some(MapBadge(label="$24", backgroundColor=none, color=none, borderColor=none, selected=none)),
      image=some(MapMarkerImage(src="assets/area.png", width=96, height=96, anchor=some(MapMarkerAnchor(x=0.5, y=0.5)), selected=some("assets/area-selected.png"))),
      zIndex=none
    )
  ]
  view
    column
      exact-map testId="board" latitude=37.7946 longitude=-122.404 zoomLevel=15 markers=pins width="100%" height=240
"#;
    let app = maps_app("maps-marker-image", src, false);
    let r = boot(&app);
    let p = props(&r);
    let markers: serde_json::Value = serde_json::from_str(p["markers"].as_str().unwrap()).unwrap();
    assert_eq!(markers[0]["id"], "cafe");
    assert_eq!(
        markers[0]["image"],
        json!({"src": "assets/pin-cafe.png", "width": 32, "height": 40})
    );
    assert_eq!(markers[1]["id"], "area");
    assert_eq!(
        markers[1]["image"],
        json!({
            "src": "assets/area.png",
            "width": 96,
            "height": 96,
            "anchor": {"x": 0.5, "y": 0.5},
            "selected": "assets/area-selected.png"
        })
    );

    // Missing required width/height or wrong field types are refused by the compiler.
    for bad in [
        r#"MapMarkerImage(src="assets/pin.png", anchor=none, selected=none)"#,
        r#"MapMarkerImage(src="assets/pin.png", width="32", height=40, anchor=none, selected=none)"#,
    ] {
        let bad_src = format!(
            "use MapMarker, MapMarkerImage from \"@exact/maps\"\ncomponent App\n  derive pins = [MapMarker(id=\"a\", latitude=1.0, longitude=2.0, title=none, badge=none, image=some({bad}), zIndex=none)]\n  view\n    exact-map testId=\"board\" latitude=1.0 longitude=2.0 markers=pins\n"
        );
        assert!(
            maps_app("maps-marker-image-bad", &bad_src, false)
                .compile()
                .is_err(),
            "{bad}"
        );
    }
}

#[test]
fn lean_omits_declared_package_view_navigation_key_prop() {
    let app = App::new(
        "lean-nav-key",
        r#"component App
  state selected = "a"
  action pick(name: string)
    selected = name
  view
    main navigationKey=selected navigationBack="back"
      row role="tablist"
        button "A" role="tab" aria-controls="panel-a" aria-selected=(selected == "a") press=pick("a") testId="tab-a"
        button "B" role="tab" aria-controls="panel-b" aria-selected=(selected == "b") press=pick("b") testId="tab-b"
      column role="tabpanel" id="panel-a"
        column navigationKey="a"
          text "first" testId="first"
      column role="tabpanel" id="panel-b"
        pin-board testId="board" latitude=37.8 navigationKey="a"
"#,
    );
    let mut declaration: serde_json::Value = serde_json::from_str(INTERFACE).unwrap();
    declaration["views"]["pin-board"]["props"]["navigationKey"] = json!("option<string>");
    std::fs::write(
        app.0.join("node_modules/@fixture/pinboard/exact.json"),
        declaration.to_string(),
    )
    .unwrap();

    // The runner sends `navigationKey` to the module alone, so `panel-b` waits at boot.
    let r = boot(&app);
    assert!(
        r.kernel().find_by_test_id("board").is_empty(),
        "panel-b should not open at boot"
    );

    let entry = app.0.join("app.contract");
    for (label, emitted) in [
        ("flat", contract::lean::lean_path(&entry, "nav").unwrap()),
        (
            "components",
            contract::lean::lean_components_path(&entry, "nav").unwrap(),
        ),
    ] {
        let board = emitted
            .find(r#"(.element "pin-board""#)
            .unwrap_or_else(|| panic!("{label}: missing pin-board element:\n{emitted}"));
        let tail = &emitted[board..];
        let end = tail.find("[] [])").unwrap_or(tail.len());
        let element = &tail[..end];
        assert!(
            !element.contains(r#"("navigationKey""#),
            "{label}: declared package prop `navigationKey` must not reach Contract.Tabs:\n{element}"
        );
        assert!(
            element.contains(r#"("testId", (.str "board"))"#),
            "{label}: box attributes remain on pin-board:\n{element}"
        );
    }
}
