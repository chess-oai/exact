//! The system's ways into an app under the agent (LLP 1133.023 §10), through
//! this checkout's `@exact/quick-actions` and `@exact/search-index`
//! installed beside the app: the runner keeps the shortcut list and the
//! content index the host's stores would, refuses what the platforms do,
//! and a source of the index's entries is asked again when they change.

use crate::source::{boxed, NoData, Source};
use exact_runner::Runner;
use serde_json::{json, Value as Json};
#[cfg(unix)]
use std::os::unix::fs::symlink as symlink_dir;
#[cfg(windows)]
use std::os::windows::fs::symlink_dir;
use std::path::{Path, PathBuf};

const SOURCE: &str = r#"use setAppShortcuts, clearAppShortcuts, requestPinShortcut, ShortcutItem, PinShortcutResult from "@exact/quick-actions"
use addContentIndexEntry, deleteContentIndexEntry, setContentIndex, contentIndexEntries, ContentDescription, ContentParents from "@exact/search-index"

routes nav
  home "/"
  book "/book/:id"

component App
  derive current = top(nav)
  resource entries = contentIndexEntries() as shape ContentDescription[]
  mutation done as shape PinShortcutResult
  action index(ids: string[])
    setContentIndex(kind="book", entries=ids.map(i => ContentDescription(id=i, kind=none, title=`Bök ${i}`, description=some("Le Guin"), category=none, icons=none, url=`/book/${i}`, apple=none)))
  action add(i: string, url: string)
    addContentIndexEntry(description=ContentDescription(id=i, kind=some("author"), title=i, description=none, category=none, icons=none, url=url, apple=none))
  action place(ids: string[], of: string, parent: string)
    setContentIndex(kind="book", entries=ids.map(i => ContentDescription(id=i, kind=none, title=i, description=none, category=none, icons=none, url=`/book/${i}`, apple=none)), within=[ContentParents(id=of, within=[parent])])
  action placeTwice(ids: string[], of: string, first: string, second: string)
    setContentIndex(kind="book", entries=ids.map(i => ContentDescription(id=i, kind=none, title=i, description=none, category=none, icons=none, url=`/book/${i}`, apple=none)), within=[ContentParents(id=of, within=[first]), ContentParents(id=of, within=[second])])
  action addWithin(i: string, parent: string)
    addContentIndexEntry(description=ContentDescription(id=i, kind=some("author"), title=i, description=none, category=none, icons=none, url=`/book/${i}`, apple=none), within=[parent])
  action remove(i: string)
    deleteContentIndexEntry(id=i)
  action shortcut(url: string)
    setAppShortcuts(shortcuts=[ShortcutItem(name="Open", short_name=none, description=none, url=url, icons=none, apple=none, android=none)])
  action clear
    clearAppShortcuts()
  action pin
    send done = requestPinShortcut(shortcut=ShortcutItem(name="Pinned", short_name=none, description=none, url="/", icons=none, apple=none, android=none))
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${current.id}` navigate=follow
      text `${entries.length}`
"#;

struct App(PathBuf);
impl App {
    fn new(name: &str, source: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("exact-reach-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        let packages = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages");
        std::fs::create_dir_all(path.join("node_modules/@exact")).unwrap();
        for package in ["quick-actions", "search-index"] {
            let to = packages.join(package).canonicalize().unwrap();
            symlink_dir(to, path.join("node_modules/@exact").join(package)).unwrap();
        }
        std::fs::write(path.join("app.contract"), source).unwrap();
        Self(path.canonicalize().unwrap())
    }
}
impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn boot(name: &str) -> (App, Runner<Source>) {
    let app = App::new(name, SOURCE);
    let (plan, _) = contract::compile_path_all(&app.0.join("app.contract"), false)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.set_module_target("ios");
    settle(&mut r);
    (app, r)
}

fn settle(r: &mut Runner<Source>) {
    for _ in 0..8 {
        if r.apply_announced().0.is_empty() {
            return;
        }
    }
}

fn act(r: &mut Runner<Source>, name: &str, args: Vec<exact_runner::Value>) {
    r.act(name, args).unwrap();
    settle(r);
}

fn s(text: &str) -> exact_runner::Value {
    exact_runner::Value::from(text)
}

fn ids(ids: &[&str]) -> exact_runner::Value {
    exact_runner::Value::list(ids.iter().map(|i| s(i)).collect())
}

fn logs(r: &Runner<Source>) -> String {
    exact_runner::agent::handle(r, r#"{"op":"logs"}"#)
}

fn extension(r: &Runner<Source>, name: &str) -> Json {
    let all: Json = serde_json::from_str(&r.extensions_json().unwrap()).unwrap();
    all[name].clone()
}

/// `setContentIndex` replaces one kind's entries and records the
/// difference; an entry added alone keeps its own kind; the source of the
/// entries answers them all, asked again when they change (D4, D9).
#[test]
fn the_index_keeps_entries_by_kind_and_tells_its_readers() {
    let (_app, mut r) = boot("index");
    act(&mut r, "index", vec![ids(&["a", "b", "c"])]);
    let index = extension(&r, "search-index");
    assert_eq!(index["counts"], json!({ "book": 3 }), "{}", logs(&r));
    assert_eq!(index["last"]["added"], json!(["a", "b", "c"]));
    let entries = |r: &Runner<Source>| match r.resource("entries") {
        Some(exact_runner::Value::List(items)) => items.len(),
        other => panic!("{other:?}"),
    };
    assert_eq!(entries(&r), 3);

    act(&mut r, "add", vec![s("ursula"), s("/book/ursula")]);
    act(&mut r, "index", vec![ids(&["c", "d"])]);
    let index = extension(&r, "search-index");
    assert_eq!(entries(&r), 3);
    assert_eq!(index["counts"], json!({ "book": 2, "author": 1 }));
    assert_eq!(index["last"]["added"], json!(["d"]));
    assert_eq!(index["last"]["deleted"], json!(["a", "b"]));
    assert_eq!(index["last"]["updated"], json!([]));

    act(&mut r, "remove", vec![s("ursula")]);
    let index = extension(&r, "search-index");
    assert_eq!(
        index["last"],
        json!({ "kind": "author", "added": [], "updated": [], "deleted": ["ursula"] })
    );

    // The entities a system query reads: title or description, folded.
    let found = r.index_entities("book", Some("BOK"));
    assert_eq!(found.len(), 2);
    assert!(r.index_entities("book", Some("guin")).len() == 2);
    assert!(r.index_entities("book", Some("tolkien")).is_empty());
}

/// The parents of an entry are an option of the call (LLP 1126.005 D2): a
/// publisher that names none is unchanged, and a parent list for an entry
/// the call does not hold, or with an empty id, is refused `TypeError`.
#[test]
fn an_entrys_parents_name_an_entry_of_the_call_and_no_empty_id() {
    let (_app, mut r) = boot("parents");
    act(
        &mut r,
        "place",
        vec![ids(&["a", "b"]), s("a"), s("reading")],
    );
    act(&mut r, "addWithin", vec![s("ursula"), s("fr")]);
    let index = extension(&r, "search-index");
    assert_eq!(
        index["counts"],
        json!({ "book": 2, "author": 1 }),
        "{}",
        logs(&r)
    );
    for (of, parent) in [("c", ""), ("z", "reading"), ("", "reading")] {
        act(&mut r, "place", vec![ids(&["c"]), s(of), s(parent)]);
    }
    let twice = vec![ids(&["c"]), s("c"), s(""), s("reading")];
    act(&mut r, "placeTwice", twice);
    act(&mut r, "addWithin", vec![s("octavia"), s("")]);
    let index = extension(&r, "search-index");
    assert_eq!(
        index["counts"],
        json!({ "book": 2, "author": 1 }),
        "a refused call keeps the index"
    );
    let logs = logs(&r);
    assert_eq!(
        logs.matches("within= names entries of the call by id=")
            .count(),
        5,
        "{logs}"
    );
}

/// An entry whose url the routes do not match is refused `TypeError`, and
/// the index is kept (D4).
#[test]
fn an_entry_outside_the_routes_is_refused() {
    let (_app, mut r) = boot("refused");
    act(&mut r, "add", vec![s("x"), s("/nowhere/x")]);
    act(&mut r, "add", vec![s("y"), s("https://example.com/y")]);
    let index = extension(&r, "search-index");
    assert_eq!(index["counts"], json!({}), "{}", logs(&r));
    let logs = logs(&r);
    assert!(logs.contains("matches none of the routes"), "{logs}");
    assert!(logs.contains("is an absolute app path"), "{logs}");
}

/// The shortcut list is the app's last, after the manifest's; a url the
/// routes do not match keeps the list; a pin is refused off Android, and
/// there requested, or unsupported while the agent says so (D3, D11).
#[test]
fn shortcuts_are_the_last_list_and_a_pin_is_requested() {
    let (_app, mut r) = boot("shortcuts");
    act(&mut r, "shortcut", vec![s("/book/1")]);
    let quick = extension(&r, "quick-actions");
    assert_eq!(quick["shortcuts"][0]["url"], "/book/1", "{}", logs(&r));
    act(&mut r, "shortcut", vec![s("/elsewhere")]);
    let quick = extension(&r, "quick-actions");
    assert_eq!(quick["shortcuts"][0]["url"], "/book/1", "kept");
    act(&mut r, "clear", vec![]);
    assert_eq!(extension(&r, "quick-actions")["shortcuts"], json!([]));

    act(&mut r, "pin", vec![]);
    assert!(
        logs(&r).contains("NotSupportedError"),
        "a pin is Android's alone"
    );
    r.set_module_target("android");
    act(&mut r, "pin", vec![]);
    assert!(
        logs(&r).contains("requestPinShortcut: requested"),
        "{}",
        logs(&r)
    );
    assert_eq!(
        extension(&r, "quick-actions")["pinRequests"][0]["name"],
        "Pinned"
    );
    let unsupported = r#"{"op":"prefer","extension":{"quick-actions.pinSupported":false}}"#;
    r.extension_agent(unsupported).unwrap().1.unwrap();
    act(&mut r, "pin", vec![]);
    assert!(
        logs(&r).contains("requestPinShortcut: unsupported"),
        "{}",
        logs(&r)
    );
    assert_eq!(
        extension(&r, "quick-actions")["pinRequests"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

/// Where the platform has no shortcut list (`web`, `linux`, `tvos`, `terminal`),
/// `setAppShortcuts` and `clearAppShortcuts` do nothing, leave shortcuts empty,
/// note the absence once per send in the journal, and never log a refusal
/// (D3, D17, LLP 1133.004 D5).
#[test]
fn shortcuts_do_nothing_where_the_platform_has_none() {
    for target in ["web", "linux", "tvos", "terminal"] {
        let (_app, mut r) = boot(target);
        r.set_module_target(target);
        act(&mut r, "shortcut", vec![s("/book/1")]);
        act(&mut r, "shortcut", vec![s("/book/2")]);
        assert_eq!(
            extension(&r, "quick-actions")["shortcuts"],
            json!([]),
            "{target}"
        );
        let set_note =
            format!("setAppShortcuts: not supported on {target}, where each call does nothing");
        let journal = logs(&r);
        assert_eq!(journal.matches(&set_note).count(), 1, "{target}: {journal}");
        assert!(!journal.contains("refused"), "{target}: {journal}");

        act(&mut r, "clear", vec![]);
        act(&mut r, "clear", vec![]);
        let clear_note =
            format!("clearAppShortcuts: not supported on {target}, where each call does nothing");
        let journal = logs(&r);
        assert_eq!(
            journal.matches(&clear_note).count(),
            1,
            "{target}: {journal}"
        );
        assert!(!journal.contains("refused"), "{target}: {journal}");
    }
}

#[test]
fn a_file_face_keeps_the_tools_string_parameter() {
    let app = App::new("file-face", "component App\n  state path = \"\"\n  tool save writes closed \"Save a file.\" = save returns path\n  action save(image: string)\n    path = image\n  view\n    main\n      text path\n");
    let good = json!({"tools": {"save": {"title": "Save", "doors": ["apple"],
        "parameters": {"image": {"type": "file", "accept": ["image/png", "image/jpeg", "image/heic"]}}}}});
    let compile = |intents: &Json| {
        std::fs::write(
            app.0.join("app.json"),
            json!({"app": {"id": "com.exact.fileface", "name": "File Face"}, "intents": intents})
                .to_string(),
        )
        .unwrap();
        contract::compile_path_all(&app.0.join("app.contract"), false).map(|(p, _)| p)
    };
    let plan = compile(&good).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(exact_runner::uses(&plan).has(exact_runner::Capability::Picker));
    let face: Json = serde_json::from_str(plan.str(plan.tools[0].face)).unwrap();
    assert_eq!(
        face["parameters"]["image"]["accept"],
        good["tools"]["save"]["parameters"]["image"]["accept"]
    );
    let selected = exact_runner::uses(&plan);
    let mut runner = Runner::boot(
        plan.clone(),
        boxed(NoData),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    runner.set_device_links(exact_runner::DeviceLinks {
        picker: selected
            .has(exact_runner::Capability::Picker)
            .then_some(exact_runner::PickerLinks::LINKED),
        ..exact_runner::DeviceLinks::CORE
    });
    let picked: Json = serde_json::from_str(
        &exact_runner::agent::answer(&mut runner, r#"{"op":"pickedPath","name":"image.png"}"#)
            .unwrap()
            .0,
    )
    .unwrap();
    assert!(picked["path"]
        .as_str()
        .unwrap()
        .starts_with("app:/tmp/picked/"));
    let mut changed = good.clone();
    changed["tools"]["save"]["parameters"]["image"]["accept"] = json!(["application/pdf"]);
    let moved = compile(&changed).unwrap();
    assert_ne!(plan.str(plan.tools[0].face), moved.str(moved.tools[0].face));
    for doors in [json!(["web"]), json!(["android"]), Json::Null] {
        let mut bad = good.clone();
        bad["tools"]["save"]["doors"] = doors;
        assert!(format!("{:?}", compile(&bad).unwrap_err()).contains("intents-file-door"));
    }
    for accept in [
        json!([]),
        json!(["image/unknown"]),
        json!(["inode/directory"]),
        Json::Null,
    ] {
        let mut bad = good.clone();
        bad["tools"]["save"]["parameters"]["image"]["accept"] = accept;
        assert!(format!("{:?}", compile(&bad).unwrap_err()).contains("intents-file-accept"));
    }
    let mut entity = good.clone();
    entity["tools"]["save"]["parameters"]["image"]["entity"] = json!("book");
    assert!(format!("{:?}", compile(&entity).unwrap_err()).contains("intents-face-type"));
}

#[test]
fn a_face_parameter_must_be_an_object() {
    let app = App::new("bad-face", "component App\n  state path = \"\"\n  tool save writes closed \"Save a file.\" = save returns path\n  action save(image: string)\n    path = image\n  view\n    text path\n");
    for parameter in [Json::Null, json!(3), json!("file"), json!([])] {
        std::fs::write(app.0.join("app.json"), json!({"app": {"id": "com.exact.badface", "name": "Bad Face"}, "intents": {"tools": {"save": {"doors": ["apple"], "parameters": {"image": parameter}}}}}).to_string()).unwrap();
        let errors = contract::compile_path_all(&app.0.join("app.contract"), false)
            .err()
            .unwrap();
        assert!(format!("{errors:?}").contains("intents-face-type"));
    }
}

/// LLP 1133.023 D5, D8, D10: `intents.tools` in `app.json` faces a tool. A
/// face is stored with the doors it reaches and its digest; one naming no
/// tool, a parameter of another type, a door with no confirmation for a
/// `destroys` tool, or the web door for a tool with a blank description or a
/// name over 128 characters is refused; and a door is held to its face's
/// digest.
#[test]
fn a_face_is_checked_against_its_tool_and_holds_its_door() {
    let tools = "  state last = \"\"\n  tool log writes closed \"Log a page.\" = log\n  tool drop destroys \"Drop a book.\" = drop\n  action log(id: string, page: number)\n    last = `${id} ${page}`\n  action drop(id: string)\n    last = id\n  action follow(url: string)";
    let source = SOURCE.replacen("  action follow(url: string)", tools, 1);
    let app = App::new("faces", &source);
    let write = |intents: &Json| {
        let manifest =
            json!({ "app": { "id": "com.exact.faces", "name": "Faces" }, "intents": intents });
        std::fs::write(app.0.join("app.json"), manifest.to_string()).unwrap();
    };
    let compile =
        || contract::compile_path_all(&app.0.join("app.contract"), false).map(|(plan, _)| plan);
    let face = |plan: &exact_plan::Plan, tool: &str| -> Json {
        let row = plan
            .tools
            .iter()
            .find(|t| plan.str(t.name) == tool)
            .unwrap();
        serde_json::from_str(plan.str(row.face)).unwrap_or_default()
    };
    let good = json!({
        "entities": { "book": { "title": "Book" } },
        "tools": {
            "log": { "title": "Log", "parameters": { "id": { "entity": "book" }, "page": { "type": "integer" } } },
            "drop": { "title": "Drop" }
        }
    });
    write(&good);
    let plan = compile().unwrap_or_else(|e| panic!("{e:?}"));
    let log = face(&plan, "log");
    assert_eq!(log["doors"], json!(["apple", "android", "web"]));
    assert_eq!(
        face(&plan, "drop")["doors"],
        json!(["apple"]),
        "a destroys tool's default"
    );
    let digest = log["digest"].as_str().unwrap().to_owned();
    assert_eq!(digest.len(), 64);
    // A face on the web door is offered to a browser's agent, so a page
    // that would wait for the reader activates `idle` (LLP 1048.007 D1).
    assert!(exact_runner::activation::offers_tools(&plan));

    // A parameter's description is the face's, and the digest covers it:
    // a door that compiled the old words is refused (`face`).
    let mut described = good.clone();
    described["tools"]["log"]["parameters"]["page"]["description"] = json!("The page reached.");
    write(&described);
    let plan = compile().unwrap_or_else(|e| panic!("{e:?}"));
    let log = face(&plan, "log");
    assert_eq!(
        log["parameters"]["page"]["description"],
        "The page reached."
    );
    assert_ne!(log["digest"], digest);
    let mut native = good.clone();
    native["tools"]["log"]["doors"] = json!(["apple"]);
    write(&native);
    assert!(!exact_runner::activation::offers_tools(&compile().unwrap()));

    let refused = |intents: Json, id: &str| {
        write(&intents);
        let errors = format!("{:?}", compile().unwrap_err());
        assert!(errors.contains(id), "{id}: {errors}");
    };
    let mut destroys = good.clone();
    destroys["tools"]["drop"]["doors"] = json!(["apple", "android"]);
    refused(destroys, "intents-destroys-door");
    let mut no_kind = good.clone();
    no_kind["entities"] = json!({});
    refused(no_kind, "intents-face-type");
    let mut not_number = good.clone();
    not_number["tools"]["log"]["parameters"]["id"] = json!({ "type": "integer" });
    refused(not_number, "intents-face-type");
    let mut missing = good.clone();
    missing["tools"]["nothing"] = json!({ "title": "Nothing" });
    refused(missing, "intents-tool");

    // Through the web door, WebMCP (§3, §4.2) needs a description and a name
    // of at most 128 characters; a face without that door takes an empty
    // description.
    let faced = |name: &str, doors: Option<Json>| {
        let mut intents = good.clone();
        let mut log = intents["tools"]["log"].clone();
        if let Some(doors) = doors {
            log["doors"] = doors;
        }
        intents["tools"] = json!({ name: log, "drop": good["tools"]["drop"] });
        intents
    };
    let with = |name: &str, description: &str| {
        let line = format!("tool {name} writes closed \"{description}\" = log");
        let replaced = source.replacen("tool log writes closed \"Log a page.\" = log", &line, 1);
        std::fs::write(app.0.join("app.contract"), replaced).unwrap();
    };
    with("log", "");
    refused(faced("log", None), "intents-web-description");
    with("log", "   ");
    refused(
        faced("log", Some(json!(["web"]))),
        "intents-web-description",
    );
    with("log", "");
    write(&faced("log", Some(json!(["apple", "android"]))));
    compile().unwrap_or_else(|e| panic!("no web door: {e:?}"));
    let long = format!("l{}", "o".repeat(128));
    with(&long, "Log a page.");
    refused(faced(&long, None), "intents-web-name");
    let longest = &long[1..];
    with(longest, "Log a page.");
    write(&faced(longest, None));
    let plan = compile().unwrap_or_else(|e| panic!("128 characters: {e:?}"));
    assert_eq!(
        face(&plan, longest)["doors"],
        json!(["apple", "android", "web"])
    );

    // The description is part of the signature, so of the digest.
    let moved = source.replace("Log a page.", "Log the page.");
    std::fs::write(app.0.join("app.contract"), moved).unwrap();
    write(&good);
    let plan = compile().unwrap();
    assert_ne!(face(&plan, "log")["digest"], json!(digest));

    let kernel = exact_kernel::Kernel::with_monospace();
    let mut r = Runner::boot(plan, boxed(NoData), kernel, Default::default(), "/").unwrap();
    let mut call = |door: &str, digest: Option<&str>| {
        let how = exact_runner::CallHow {
            door: door.into(),
            digest: digest.map(str::to_owned),
            ..Default::default()
        };
        r.call_tool("log", r#"{"id":"a","page":3}"#, how).unwrap();
        r.advance(r.now_ms()).unwrap();
    };
    call("apple", Some(&digest));
    call("apple", None);
    let state = exact_runner::agent::handle(&r, r#"{"op":"state"}"#);
    let state: Json = serde_json::from_str(&state).unwrap();
    let calls = &state["intents"]["calls"];
    assert_eq!(calls[0]["outcome"], "refused", "a stale digest: {calls}");
    assert!(
        calls[0]["message"].as_str().unwrap().starts_with("face:"),
        "{calls}"
    );
    assert_eq!(calls[1]["outcome"], "ok", "{calls} {}", logs(&r));
}

/// LLP 1111.000 D1: `mcp` is a door a face names, never a default. A face
/// naming it alone keeps the plan's types; naming another door too, it is
/// held to scalars; the entity and unknown-parameter checks hold on every
/// face; a `destroys` tool may name it, since the Mac asks the person.
#[test]
fn an_mcp_face_keeps_the_plans_types() {
    let source = r#"shape Item
  name: string
  aisle: enum<"produce", "dairy">

component App
  state items: Item[] = []
  tool add writes "Add an item." = add
    returns items
  tool drop destroys "Remove every item." = drop
  action add(item: Item, note: option<string>)
    items = items.concat([item])
  action drop
    items = []
  view
    text `${items.length}`
"#;
    let app = App::new("mcp-faces", source);
    let write = |tools: Json| {
        let intents = json!({ "entities": { "book": { "title": "Book" } }, "tools": tools });
        let manifest =
            json!({ "app": { "id": "com.exact.mcp", "name": "Mcp" }, "intents": intents });
        std::fs::write(app.0.join("app.json"), manifest.to_string()).unwrap();
        contract::compile_path_all(&app.0.join("app.contract"), false).map(|(plan, _)| plan)
    };
    let refused = |tools: Json, id: &str| {
        let errors = format!("{:?}", write(tools).unwrap_err());
        assert!(errors.contains(id), "{id}: {errors}");
    };
    let plan = write(json!({
        "add": { "title": "Add", "doors": ["mcp"] },
        "drop": { "title": "Drop", "doors": ["apple", "mcp"] },
    }))
    .unwrap_or_else(|e| panic!("{e:?}"));
    let face = |name: &str| -> Json {
        let row = (plan.tools.iter())
            .find(|t| plan.str(t.name) == name)
            .unwrap();
        serde_json::from_str(plan.str(row.face)).unwrap()
    };
    assert_eq!(face("add")["doors"], json!(["mcp"]));
    assert_eq!(face("drop")["doors"], json!(["apple", "mcp"]));
    assert!(
        !exact_runner::activation::offers_tools(&plan),
        "no face reaches the web"
    );
    let signature = contract::faces::tool_signature(&plan, 0);
    assert_eq!(
        signature["parameters"],
        json!([
            ["item", r#"Item{name:string,aisle:enum<"dairy","produce">}"#],
            ["note", "option<string>"]
        ]),
        "an enum's cases are sorted in the signature"
    );
    assert_eq!(signature["sends"], false);
    let add_digest = face("add")["digest"].clone();
    std::fs::write(
        app.0.join("app.contract"),
        source.replace(r#""produce", "dairy""#, r#""dairy", "produce""#),
    )
    .unwrap();
    let reordered = write(json!({
        "add": { "title": "Add", "doors": ["mcp"] },
        "drop": { "title": "Drop", "doors": ["apple", "mcp"] },
    }))
    .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(contract::faces::tool_signature(&reordered, 0), signature);
    assert_eq!(
        serde_json::from_str::<Json>(reordered.str(reordered.tools[0].face)).unwrap()["digest"],
        add_digest
    );
    std::fs::write(app.0.join("app.contract"), source).unwrap();

    refused(
        json!({ "add": { "title": "Add", "doors": ["mcp", "apple"] } }),
        "intents-face-type",
    );
    refused(
        json!({ "add": { "title": "Add", "doors": ["mcp", "web"] } }),
        "intents-face-type",
    );
    refused(
        json!({ "add": { "title": "Add", "doors": ["mcp"], "parameters": { "note": { "entity": "author" } } } }),
        "intents-face-type",
    );
    refused(
        json!({ "add": { "title": "Add", "doors": ["mcp"], "parameters": { "other": {} } } }),
        "intents-face-type",
    );
    refused(
        json!({ "add": { "title": "Add", "doors": ["tcp"] } }),
        "intents-door",
    );
    refused(
        json!({ "drop": { "title": "Drop", "doors": ["mcp", "android"] } }),
        "intents-destroys-door",
    );
}

#[test]
fn an_alternate_entry_still_checks_reach_modules_it_uses() {
    let app = App::new("alt-modules", SOURCE);
    std::fs::write(
        app.0.join("app.json"),
        json!({ "app": { "id": "com.exact.alt", "name": "Alt" }, "lang": "pt-BR" }).to_string(),
    )
    .unwrap();
    let alt_quick = app.0.join("alt-quick.contract");
    std::fs::write(
        &alt_quick,
        "use clearAppShortcuts from \"@exact/quick-actions\"\ncomponent Alt\n  action clear\n    clearAppShortcuts()\n  view\n    text \"Alt\"\n",
    )
    .unwrap();
    let without_app = contract::compile_path_all_with_warnings(&alt_quick, false)
        .0
        .err()
        .expect("without --app must refuse quick-actions without navigate=");
    assert!(
        format!("{without_app:?}").contains("quick-actions-root"),
        "without --app: {without_app:?}"
    );
    let with_app = contract::compile_path_in_app_with_warnings(&alt_quick, &app.0, false)
        .0
        .err()
        .expect("with --app must refuse quick-actions without navigate=");
    assert!(
        format!("{with_app:?}").contains("quick-actions-root"),
        "with --app: {with_app:?}"
    );
    let alt_search = app.0.join("alt-search.contract");
    std::fs::write(
        &alt_search,
        "use deleteContentIndexEntry from \"@exact/search-index\"\ncomponent Alt\n  action remove\n    deleteContentIndexEntry(id=\"a\")\n  view\n    text \"Alt\"\n",
    )
    .unwrap();
    let with_app_search = contract::compile_path_in_app_with_warnings(&alt_search, &app.0, false)
        .0
        .err()
        .expect("with --app must refuse search-index without navigate=");
    assert!(
        format!("{with_app_search:?}").contains("search-index-root"),
        "with --app: {with_app_search:?}"
    );
}

#[test]
fn an_alternate_entry_ignores_main_entry_manifest_declarations() {
    let main_source = "routes nav\n  home \"/\"\ncomponent App\n  derive current = top(nav)\n  state n = 0\n  tool log writes \"Log.\" = log\n  action log\n    n = n + 1\n  action follow(url: string)\n    nav = go(nav, url)\n  view\n    main navigationKey=`${current.id}` navigate=follow\n      text `${n}`\n";
    let app = App::new("alt-main-only", main_source);
    std::fs::write(
        app.0.join("app.json"),
        json!({
            "app": { "id": "com.exact.altmain", "name": "Alt Main" },
            "lang": "pt-BR",
            "shortcuts": [{ "name": "Home", "url": "/" }],
            "intents": { "tools": { "log": { "title": "Log", "doors": ["apple"] } } },
            "controls": [{ "kind": "log", "title": "Log", "symbol": "plus", "tool": "log" }]
        })
        .to_string(),
    )
    .unwrap();
    let alt = app.0.join("alt.contract");
    std::fs::write(&alt, "component Alt\n  view\n    text \"Alt\"\n").unwrap();
    let (alt_plan, _) = contract::compile_path_in_app_with_warnings(&alt, &app.0, false)
        .0
        .unwrap_or_else(|e| panic!("alternate entry should ignore main-only declarations: {e:?}"));
    assert_eq!(alt_plan.manifest_lang(), "pt-BR");
    assert_eq!(alt_plan.app_id, "com.exact.altmain");
    assert!(alt_plan.controls.is_empty());

    let main_path = app.0.join("app.contract");
    let (main_plan, _) = contract::compile_path_in_app_with_warnings(&main_path, &app.0, false)
        .0
        .unwrap_or_else(|e| panic!("main entry: {e:?}"));
    assert_eq!(main_plan.manifest_lang(), "pt-BR");
    assert!(!main_plan.str(main_plan.tools[0].face).is_empty());
    assert_eq!(main_plan.controls.len(), 1);

    std::fs::write(&main_path, main_source.replace(" navigate=follow", "")).unwrap();
    let refused = contract::compile_path_in_app_with_warnings(&main_path, &app.0, false)
        .0
        .err()
        .expect("main entry without navigate= must be refused");
    assert!(
        format!("{refused:?}").contains("quick-actions-root"),
        "main entry without navigate=: {refused:?}"
    );
}

#[test]
fn watch_and_terminal_entries_ignore_main_entry_shortcuts_and_intents() {
    let main_source = "routes nav\n  home \"/\"\ncomponent App\n  derive current = top(nav)\n  state n = 0\n  tool log writes \"Log.\" = log\n  action log\n    n = n + 1\n  action follow(url: string)\n    nav = go(nav, url)\n  view\n    main navigationKey=`${current.id}` navigate=follow\n      text `${n}`\n";
    let app = App::new("watch-terminal-reach", main_source);
    std::fs::write(
        app.0.join("app.json"),
        json!({
            "app": { "id": "com.exact.wt", "name": "WatchTerminal" },
            "lang": "en",
            "shortcuts": [{ "name": "Home", "url": "/" }],
            "intents": { "tools": { "log": { "title": "Log", "doors": ["apple"] } } },
            "controls": [{ "kind": "log", "title": "Log", "symbol": "plus", "tool": "log" }],
            "watch": { "source": "watch.contract", "component": "WatchApp" }
        })
        .to_string(),
    )
    .unwrap();
    let watch_path = app.0.join("watch.contract");
    std::fs::write(
        &watch_path,
        "component WatchApp\n  view\n    text \"Watch\"\n",
    )
    .unwrap();
    let manifest = contract::Manifest::read(&app.0).unwrap();
    let watch_entry = manifest.watch().unwrap().expect("watch entry");
    let watch_plan = contract::compile_watch(&app.0, &watch_entry)
        .unwrap_or_else(|e| panic!("watch entry should ignore main shortcuts/intents: {e:?}"));
    assert_eq!(watch_plan.app_id, "com.exact.wt");
    assert_eq!(watch_plan.manifest_lang(), "en");
    assert!(watch_plan.controls.is_empty());

    let terminal_path = app.0.join("terminal.contract");
    std::fs::write(
        &terminal_path,
        "component TerminalApp\n  view\n    text \"Term\"\n",
    )
    .unwrap();
    let terminal_plan = contract::compile_path_terminal(&terminal_path)
        .unwrap_or_else(|e| panic!("terminal entry should ignore main shortcuts/intents: {e:?}"));
    assert_eq!(terminal_plan.app_id, "com.exact.wt");
    assert_eq!(terminal_plan.manifest_lang(), "en");
    assert!(terminal_plan.controls.is_empty());
}
