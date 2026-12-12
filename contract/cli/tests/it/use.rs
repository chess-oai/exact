//! LLP 1017 P8: `use Name from "./file.contract"`, resolved by path.

use crate::scratch::Scratch;
use crate::source::boxed;
use exact_kernel::Kernel;
use exact_plan::Value;
use exact_runner::{DataError, DataSource, Runner};
#[cfg(unix)]
use std::os::unix::fs::symlink as symlink_file;
#[cfg(windows)]
use std::os::windows::fs::symlink_file;
use std::path::{Path, PathBuf};

const NOMINAL_SHAPE_NOTE: &str = ". The two shapes have the same fields and are distinct types.";

#[derive(Default)]
struct Stations;

impl DataSource for Stations {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        match source {
            "stations" => Ok(Value::list(vec![
                Value::record(vec![Value::str("mv"), Value::str("Mountain View")]),
                Value::record(vec![Value::str("pa"), Value::str("Palo Alto")]),
            ])),
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}

fn corpus(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../corpus")
        .join(name)
}

#[test]
fn a_used_component_brings_its_shape_and_style_and_the_using_file_stays_the_root() {
    let plan = contract::compile_path(&corpus("use/app.contract")).unwrap();
    let plan = contract::bake(plan, boxed(Stations)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(Stations),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let k = r.kernel();
    assert_eq!(k.find_by_test_id("station-mv").len(), 1);
    assert_eq!(k.find_by_test_id("station-pa").len(), 1);
    let line = k.find_by_test_id("line-mv")[0];
    assert_eq!(
        k.node_by_key(line).unwrap().style.padding_top,
        exact_kernel::Dimension::Points(10.0)
    );
    r.act("pick", vec![Value::str("pa")]).unwrap();
    assert_eq!(r.slot("picked"), Some(&Value::str("pa")));
}

#[test]
fn provided_root_bytes_keep_their_path_for_uses() {
    let path = corpus("use/app.contract");
    let src = std::fs::read_to_string(&path).unwrap();
    let plan = contract::compile_path_source(&path, &src).unwrap();
    let plan = contract::bake(plan, boxed(Stations)).unwrap();
    let r = Runner::boot(
        plan,
        boxed(Stations),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(r.kernel().find_by_test_id("station-mv").len(), 1);
}

#[test]
fn a_use_in_a_text_has_no_path_to_resolve_from() {
    let src = std::fs::read_to_string(corpus("use/app.contract")).unwrap();
    let e = contract::compile(&src).unwrap_err();
    assert_eq!(e.id, "contract-use-unresolved");
}

fn temp_dir(name: &str) -> Scratch {
    Scratch::new(format!("exact2-use-{name}-{}", std::process::id()))
}

#[test]
fn an_unknown_name_an_unreadable_file_and_a_cycle_are_refused_by_name() {
    let dir = temp_dir("refusals");
    std::fs::write(
        dir.join("row.contract"),
        "component Row\n  props\n    n: number\n  view\n    text `${n}`\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("unknown.contract"),
        "use Column from \"./row.contract\"\ncomponent A\n  view\n    text \"a\"\n",
    )
    .unwrap();
    let e = contract::compile_path(&dir.join("unknown.contract")).unwrap_err();
    assert_eq!(e.id, "contract-use-unknown", "{e}");
    std::fs::write(
        dir.join("missing.contract"),
        "use Row from \"./nowhere.contract\"\ncomponent A\n  view\n    text \"a\"\n",
    )
    .unwrap();
    let e = contract::compile_path(&dir.join("missing.contract")).unwrap_err();
    assert_eq!(e.id, "contract-use-unreadable", "{e}");
    std::fs::write(
        dir.join("a.contract"),
        "use B from \"./b.contract\"\ncomponent A\n  view\n    B()\ncomponent Root\n  view\n    text \"a\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.contract"),
        "use A from \"./a.contract\"\ncomponent B\n  view\n    text \"b\"\n",
    )
    .unwrap();
    let e = contract::compile_path(&dir.join("a.contract")).unwrap_err();
    assert_eq!(e.id, "contract-use-cycle", "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The euxy port: `Port` here and an identical `PortRow` in a used file
/// met `expects PortRow[], given Port[]` alone. The refusal explains the
/// mismatch, and passing a value of the shared shape compiles.
#[test]
fn two_shapes_with_the_same_fields_are_told_a_shape_is_its_name() {
    let dir = temp_dir("nominal");
    std::fs::write(
        dir.join("lib.contract"),
        "shape PortRow\n  name: string\n  on: bool\n\ncomponent PortList\n  props\n    rows: PortRow[]\n  view\n    column\n      for r in rows key=r.name\n        text r.name\n",
    )
    .unwrap();
    let app = |shape: &str, uses: &str| {
        format!("use PortList{uses} from \"./lib.contract\"\n{shape}component App\n  state ports = [{}(name=\"a\", on=true)]\n  view\n    PortList(rows=ports)\n", if shape.is_empty() { "PortRow" } else { "Port" })
    };
    std::fs::write(
        dir.join("app.contract"),
        app(
            "shape Port\n  name: string\n  on: bool\n\nshape PortRow\n  label: string\n\n",
            "",
        ),
    )
    .unwrap();
    let e = contract::compile_path(&dir.join("app.contract")).unwrap_err();
    assert_eq!(
        e.message.strip_suffix(NOMINAL_SHAPE_NOTE),
        Some("`rows` expects `PortRow__lib[]`, given `Port[]`"),
        "{e}"
    );
    std::fs::write(dir.join("app.contract"), app("", ", PortRow")).unwrap();
    contract::compile_path(&dir.join("app.contract")).unwrap_or_else(|e| panic!("{e}"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nominal_shape_notes_after_aliasing() {
    let dir = temp_dir("nominal-alias");
    std::fs::write(dir.join("row.contract"), "shape Station\n  id: number\n").unwrap();
    let app = dir.join("app.contract");
    let cases = [
        (
            "type-branches",
            "OtherStation",
            "fn choose(a: Station, b: OtherStation): Station = true ? a : b",
        ),
        (
            "type-argument",
            "OtherStation",
            "fn convert(a: OtherStation): number = id(a)",
        ),
        (
            "type-fn-return",
            "OtherStation",
            "fn convert(a: Station): OtherStation = a",
        ),
        (
            "type-argument",
            "OtherStation",
            "fn search(a: Station, b: OtherStation): bool = [b].includes(a)",
        ),
        (
            "type-argument",
            "OtherStation",
            "fn search(a: Station, b: OtherStation): number = [b].indexOf(a)",
        ),
        (
            "type-fn-return",
            "number",
            "fn convert(): Station = number(id=1)",
        ),
    ];
    for (id, alias, function) in cases {
        let error = contract::compile_path_source(
            &app,
            &format!(
                r#"use Station as {alias} from "./row.contract"
shape Station
  id: number
fn id(s: Station): number = s.id
{function}
component App
  view
    text "ok"
"#
            ),
        )
        .unwrap_err();
        assert_eq!(error.id, id, "{error}");
        assert!(
            error.message.ends_with(NOMINAL_SHAPE_NOTE),
            "{function}\n{error}"
        );
    }
}

#[test]
fn nominal_shape_note_for_an_imported_function_returning_a_hidden_shape() {
    let dir = temp_dir("nominal-return");
    std::fs::write(
        dir.join("records-options.contract"),
        "shape P\n  x: number\n  y: number\nfn origin(): P = P(x=0, y=0)\n",
    )
    .unwrap();
    let error = contract::compile_path_source(
        &dir.join("app.contract"),
        "use origin from \"./records-options.contract\"\nshape P\n  label: string\nshape Local\n  x: number\n  y: number\n\
         fn make(): Local = origin()\ncomponent App\n  view\n    text \"ok\"\n",
    )
    .unwrap_err();
    assert_eq!(error.id, "type-fn-return", "{error}");
    assert!(error.message.ends_with(NOMINAL_SHAPE_NOTE), "{error}");
}

#[test]
fn nominal_shape_note_for_a_prop_with_local_and_library_shapes_of_the_same_name() {
    let dir = temp_dir("nominal-prop");
    std::fs::write(
        dir.join("lib.contract"),
        "shape Row\n  name: string\ncomponent List\n  props\n    rows: Row[]\n  view\n    text \"ok\"\n",
    )
    .unwrap();
    let error = contract::compile_path_source(
        &dir.join("app.contract"),
        "use List from \"./lib.contract\"\nshape Row\n  name: string\n\
         component App\n  state rows = [Row(name=\"a\")]\n  view\n    List(rows=rows)\n",
    )
    .unwrap_err();
    assert_eq!(error.id, "type-prop", "{error}");
    assert!(error.message.ends_with(NOMINAL_SHAPE_NOTE), "{error}");
}

#[test]
fn a_name_this_file_declares_and_uses_is_refused_and_as_renames_it() {
    let dir = temp_dir("dup");
    std::fs::write(
        dir.join("row.contract"),
        "component Row\n  props\n    n: number\n  view\n    text `${n}`\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "use Row from \"./row.contract\"\ncomponent App\n  view\n    Row(n=1)\ncomponent Row\n  props\n    n: number\n  view\n    text \"mine\"\n",
    )
    .unwrap();
    let e = contract::compile_path(&dir.join("app.contract")).unwrap_err();
    assert_eq!(e.id, "contract-use-shadows", "{e}");
    std::fs::write(
        dir.join("app.contract"),
        "use Row as TheirRow from \"./row.contract\"\ncomponent App\n  view\n    column\n      TheirRow(n=1)\n      Row(n=2)\ncomponent Row\n  props\n    n: number\n  view\n    text \"mine\"\n",
    )
    .unwrap();
    contract::compile_path(&dir.join("app.contract")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn uses_are_dot_relative_contained_and_relative_to_the_using_file() {
    let base = temp_dir("containment");
    let app = base.join("app");
    std::fs::create_dir_all(app.join("lib")).unwrap();
    let outside = base.join("outside.contract");
    std::fs::write(
        &outside,
        "component Outside\n  view\n    text \"outside\"\n",
    )
    .unwrap();
    let entry = app.join("app.contract");

    for path in [
        "../outside.contract".to_string(),
        outside.display().to_string(),
        "outside.contract".to_string(),
    ] {
        std::fs::write(
            &entry,
            format!(
                "use Outside from {}\ncomponent App\n  view\n    Outside()\n",
                serde_json::to_string(&path).unwrap()
            ),
        )
        .unwrap();
        let error = contract::compile_path(&entry).unwrap_err();
        assert_eq!(error.id, "contract-use-path", "{path}: {error}");
    }

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, app.join("linked.contract")).unwrap();
        std::fs::write(
            &entry,
            "use Outside from \"./linked.contract\"\ncomponent App\n  view\n    Outside()\n",
        )
        .unwrap();
        let error = contract::compile_path(&entry).unwrap_err();
        assert_eq!(error.id, "contract-use-path", "{error}");

        let text_target = app.join("row.txt");
        std::fs::write(
            &text_target,
            "component Outside\n  view\n    text \"not contract\"\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(&text_target, app.join("alias.contract")).unwrap();
        std::fs::write(
            &entry,
            "use Outside from \"./alias.contract\"\ncomponent App\n  view\n    Outside()\n",
        )
        .unwrap();
        let error = contract::compile_path(&entry).unwrap_err();
        assert_eq!(error.id, "contract-use-path", "{error}");
    }

    std::fs::write(
        app.join("lib/row.contract"),
        "component Row\n  view\n    text \"row\"\n",
    )
    .unwrap();
    std::fs::write(
        app.join("lib/outer.contract"),
        "use Row from \"./row.contract\"\ncomponent Outer\n  view\n    Row()\n",
    )
    .unwrap();
    std::fs::write(
        &entry,
        "use Outer from \"./lib/outer.contract\"\ncomponent App\n  view\n    Outer()\n",
    )
    .unwrap();
    contract::compile_path(&entry).unwrap();
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn two_files_of_the_same_names_load_together_and_each_reads_its_own() {
    // LLP 1091 D1/D4/D5: a shape, a fn, a style, keyframes and a component
    // of one name in each file. The root keeps its names; the library's are
    // renamed where they are written.
    let dir = temp_dir("same-names");
    std::fs::write(
        dir.join("ui.contract"),
        "shape Item\n  n: number\nfn clamp(x: number): number = x + 100\nstyle Pad\n  padding-top=10\nkeyframes pulse\n  to opacity=0\ncomponent Card\n  view\n    column testId=\"ui-card\" class=Pad width=clamp(Item(n=1).n) animation=\"pulse 1s\"\ncomponent Button\n  view\n    Card()\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "use Button from \"./ui.contract\"\nshape Item\n  s: string\nfn clamp(x: number): number = x + 1\nstyle Pad\n  padding-top=20\nkeyframes pulse\n  to opacity=1\ncomponent App\n  view\n    column\n      Button()\n      Card()\ncomponent Card\n  view\n    column testId=\"app-card\" class=Pad width=clamp(1) animation=`pulse ${Item(s=\"x\").s.length}s`\n",
    )
    .unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let text = format!("{plan:?}");
    assert!(text.contains("\"pulse__ui 1s\""), "{text}");
    let plan = contract::bake(plan, boxed(Stations)).unwrap();
    let r = Runner::boot(
        plan,
        boxed(Stations),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let k = r.kernel();
    let style = |id: &str| {
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .style
            .clone()
    };
    let (ui, app) = (style("ui-card"), style("app-card"));
    assert_eq!(ui.padding_top, exact_kernel::Dimension::Points(10.0));
    assert_eq!(app.padding_top, exact_kernel::Dimension::Points(20.0));
    assert_eq!(ui.width, exact_kernel::Dimension::Points(101.0));
    assert_eq!(app.width, exact_kernel::Dimension::Points(2.0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_name_reached_only_through_another_file_is_refused_with_its_use() {
    let dir = temp_dir("transitive");
    std::fs::write(
        dir.join("icons.contract"),
        "component Icon\n  view\n    text \"i\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("ui.contract"),
        "use Icon from \"./icons.contract\"\ncomponent Card\n  view\n    Icon()\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "use Card from \"./ui.contract\"\ncomponent App\n  view\n    column\n      Card()\n      Icon()\n",
    )
    .unwrap();
    let e = contract::compile_path(&dir.join("app.contract")).unwrap_err();
    assert_eq!(e.id, "contract-use-missing", "{e}");
    assert!(e.message.contains("`icons.contract`"), "{}", e.message);
    assert_eq!(e.span.line, 6);
    // Named through the file that uses it, it is the same declaration.
    std::fs::write(
        dir.join("app.contract"),
        "use Card, Icon from \"./ui.contract\"\ncomponent App\n  view\n    column\n      Card()\n      Icon()\n",
    )
    .unwrap();
    contract::compile_path(&dir.join("app.contract")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// LLP 1091 D1 for an app written before module scope (19 x2apps apps):
/// every file's references to names it does not see are refused in one
/// compile, one refusal a file naming each `use` line it lacks — the one
/// it has for that file, extended, or a new one — and `fix_uses` writes
/// exactly those, after which the program compiles to the bytes the lines
/// written by hand give. What no rule decides is said, never written.
#[test]
fn the_missing_use_lines_are_named_and_written() {
    let dir = temp_dir("missing");
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write("icons.contract", "component Icon\n  view\n    text \"i\"\n");
    write(
        "shapes.contract",
        "shape Row\n  id: string\nfn twice(n: number): number = n * 2\nstyle Muted\n  opacity=0.5\nkeyframes rise\n  from opacity=0\n  to opacity=1\n",
    );
    write(
        "ui.contract",
        "// The card.\nuse Icon from \"./icons.contract\"\nuse Row from \"./shapes.contract\" // its rows\ncomponent Card\n  props\n    row: Row\n  view\n    text `${twice(1)}` class=Muted animation=\"rise 1s\"\n",
    );
    let app = "// The app.\nuse Card from \"./ui.contract\"\ncomponent App\n  view\n    column\n      Card(row=Row(id=\"a\"))\n      Icon()\n";
    write("app.contract", app);
    let root = dir.join("app.contract");
    let Err(all) = contract::compile_path_all(&root, false) else {
        panic!("compiled")
    };
    assert_eq!(all.len(), 2, "one refusal a file: {all:?}");
    assert!(all.iter().all(|e| e.id == "contract-use-missing"));
    let message = |file: &str| {
        all.iter()
            .find(|e| {
                e.file.as_deref() == Some(dir.join(file).as_path())
                    || e.file.as_deref().is_some_and(|f| f.ends_with(file))
            })
            .unwrap_or_else(|| panic!("no refusal in {file}: {all:?}"))
            .message
            .clone()
    };
    let at_app = message("app.contract");
    assert!(
        at_app.contains("`Row` is a shape or function declared in `shapes.contract`"),
        "{at_app}"
    );
    assert!(
        at_app.contains("a new line: use Row from \"./shapes.contract\""),
        "{at_app}"
    );
    assert!(
        at_app.contains("a new line: use Icon from \"./icons.contract\""),
        "{at_app}"
    );
    assert!(
        at_app.contains("`contract fmt --uses app.contract`"),
        "{at_app}"
    );
    let at_ui = message("ui.contract");
    assert!(
        at_ui.contains("change line 3 to `use Row, twice, Muted, rise from \"./shapes.contract\"`"),
        "{at_ui}"
    );
    let (written, refused) = contract::fix_uses(&root).unwrap();
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(written.len(), 2, "{written:?}");
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    assert_eq!(
        read("ui.contract"),
        "// The card.\nuse Icon from \"./icons.contract\"\nuse Row, twice, Muted, rise from \"./shapes.contract\" // its rows\ncomponent Card\n  props\n    row: Row\n  view\n    text `${twice(1)}` class=Muted animation=\"rise 1s\"\n"
    );
    assert!(read("app.contract").starts_with("// The app.\nuse Card from \"./ui.contract\"\nuse Row from \"./shapes.contract\"\nuse Icon from \"./icons.contract\"\ncomponent App\n"));
    let fixed = contract::compile_path(&root).unwrap().encode();
    // Nothing more to write, and the bytes are the hand-written lines'.
    assert_eq!(contract::fix_uses(&root).unwrap().0.len(), 0);
    write(
        "app.contract",
        "// The app.\nuse Card from \"./ui.contract\"\nuse Icon from \"./icons.contract\"\nuse Row from \"./shapes.contract\"\ncomponent App\n  view\n    column\n      Card(row=Row(id=\"a\"))\n      Icon()\n",
    );
    assert_eq!(contract::compile_path(&root).unwrap().encode(), fixed);
    // A name two other files declare is the author's to choose; a
    // generated name is written as the declaration's own.
    write("more.contract", "component Icon\n  view\n    text \"j\"\n");
    write(
        "app.contract",
        "use Spare from \"./spare.contract\"\nuse Card from \"./ui.contract\"\ncomponent App\n  view\n    column\n      Card(row=Row(id=\"a\"))\n      Icon()\n      text `${twice__shapes(1)}`\n",
    );
    write("spare.contract", "use Icon from \"./more.contract\"\nfn twice(n: number): number = n\ncomponent Spare\n  view\n    Icon()\n");
    let (written, refused) = contract::fix_uses(&root).unwrap();
    assert_eq!(written.len(), 1, "Row still is: {written:?}");
    let left = &refused[0].message;
    assert!(
        left.contains("by hand: `Icon` is declared in `more.contract` and `icons.contract`"),
        "{left}"
    );
    assert!(
        left.contains(
            "by hand: `twice__shapes` is a name the compiler gave `twice` of `shapes.contract`"
        ),
        "{left}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A root split into files that names none of them (the euxy port): its
/// neighbours are read too, so `fix_uses` writes the lines the root lacks,
/// and what stays unreached (another entry) is named, not passed over.
#[test]
fn a_root_that_names_no_file_has_its_lines_written() {
    let dir = temp_dir("unnamed");
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write("model.contract", "shape Pattern\n  name: string\n");
    write(
        "ui.contract",
        "component Row\n  props\n    p: Pattern\n  view\n    text p.name\n",
    );
    // Another entry that lacks its own lines, and a link to a file outside
    // the app that lacks them too: candidates at most, never written.
    let widget = "component Widget\n  view\n    Row(p=Pattern(name=\"w\"))\n";
    write("widget.contract", widget);
    write("broken.contract", "component\n");
    let shared_dir = temp_dir("unnamed-shared");
    let shared = "component Shared\n  view\n    Row(p=Pattern(name=\"s\"))\n";
    std::fs::write(shared_dir.join("x.contract"), shared).unwrap();
    symlink_file(shared_dir.join("x.contract"), dir.join("shared.contract")).unwrap();
    write("app.test.contract", "test \"a\"\n  clock settle\n");
    write(
        "app.contract",
        "component App\n  view\n    column\n      Row(p=Pattern(name=\"a\"))\n",
    );
    let root = dir.join("app.contract");
    assert!(contract::compile_path(&root).is_err());
    let (written, refused) = contract::fix_uses(&root).unwrap();
    assert!(refused.is_empty(), "{refused:?}");
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    let app = read("app.contract");
    assert!(
        app.contains("use Pattern from \"./model.contract\"\n")
            && app.contains("use Row from \"./ui.contract\"\n"),
        "{written:?}"
    );
    assert!(read("ui.contract").starts_with("use Pattern from \"./model.contract\"\n"));
    contract::compile_path(&root).unwrap();
    let unreached: Vec<String> = contract::unreached(&root)
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(unreached, ["broken.contract", "widget.contract"]);
    assert_eq!(read("widget.contract"), widget);
    assert_eq!(read("broken.contract"), "component\n");
    assert_eq!(
        std::fs::read_to_string(shared_dir.join("x.contract")).unwrap(),
        shared
    );
    assert!(
        written
            .iter()
            .all(|(p, _)| p.starts_with(dir.canonicalize().unwrap())),
        "{written:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&shared_dir);
}

/// Review round 2's case: app → Panel, panel → Widget, widget → Panel and
/// Icon. The Panel/Widget lines would make a cycle and are not written, so
/// the root never reaches widget.contract, and its `use Icon` is not
/// written either: only an edge a fix writes makes a file the root's.
#[test]
fn a_file_reached_only_through_a_refused_cycle_is_not_written() {
    let dir = temp_dir("cycle-reach");
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write("icon.contract", "component Icon\n  view\n    text \"i\"\n");
    let widget = "component Widget\n  view\n    column\n      Panel()\n      Icon()\n";
    write("widget.contract", widget);
    let panel = "component Panel\n  view\n    Widget()\n";
    write("panel.contract", panel);
    write(
        "app.contract",
        "component App\n  view\n    column\n      Panel()\n",
    );
    let root = dir.join("app.contract");
    let (written, refused) = contract::fix_uses(&root).unwrap();
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap();
    assert_eq!(read("widget.contract"), widget, "{written:?}");
    assert_eq!(read("panel.contract"), panel, "{written:?}");
    assert_eq!(
        read("icon.contract"),
        "component Icon\n  view\n    text \"i\"\n"
    );
    assert!(
        read("app.contract").starts_with("use Panel from \"./panel.contract\"\n"),
        "{written:?}"
    );
    assert!(
        refused
            .iter()
            .any(|e| e.message.contains("would make a cycle")),
        "{refused:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn same_name_across_namespaces_orders_symbols_and_collisions_deterministically() {
    let dir = temp_dir("namespace-order");
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write(
        "ui.contract",
        "style Badge\n  color=\"red\"\ncomponent Badge\n  view\n    text \"b\"\n",
    );
    write(
        "app.contract",
        "use Badge from \"./ui.contract\"\ncomponent App\n  view\n    column class=Badge\n      Badge()\n",
    );
    let root = dir.join("app.contract");
    for _ in 0..20 {
        let json: serde_json::Value =
            serde_json::from_str(&contract::symbols_json(&root, None).unwrap()).unwrap();
        let defs = json["definitions"].as_array().unwrap();
        let kinds: Vec<&str> = json["references"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["line"] == 1)
            .map(|r| {
                let to = r["to"].as_u64().unwrap() as usize;
                defs[to]["kind"].as_str().unwrap()
            })
            .collect();
        assert_eq!(kinds, ["component", "style"]);
    }
    // Shadowing both namespaces always reports `component` first.
    write(
        "app.contract",
        "use Badge from \"./ui.contract\"\nstyle Badge\n  color=\"blue\"\ncomponent Badge\n  view\n    text \"local\"\ncomponent App\n  view\n    Badge()\n",
    );
    for _ in 0..20 {
        let err = contract::compile_path(&root).unwrap_err();
        assert_eq!(err.id, "contract-use-shadows");
        assert!(err.message.contains("component"), "{err}");
    }
    // Two-file duplicate across both namespaces always blames `./a.contract` (`component`).
    write("a.contract", "component Badge\n  view\n    text \"a\"\n");
    write("b.contract", "style Badge\n  color=\"green\"\n");
    write(
        "app.contract",
        "use Badge from \"./a.contract\"\nuse Badge from \"./b.contract\"\nuse Badge from \"./ui.contract\"\ncomponent App\n  view\n    Badge()\n",
    );
    for _ in 0..20 {
        let err = contract::compile_path(&root).unwrap_err();
        assert_eq!(err.id, "contract-use-duplicate");
        assert!(
            err.message.contains("component") && err.message.contains("a.contract"),
            "{err}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
fn write_files(root: &Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

#[cfg(unix)]
fn link(from: impl AsRef<Path>, to: PathBuf) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    symlink_file(from, to).unwrap();
}

#[cfg(unix)]
fn param_ids(entry: &Path) -> Vec<String> {
    let p = contract::forma_params::params_of(entry);
    p.tokens.into_iter().map(|t| t.identity).collect()
}

#[cfg(unix)]
fn plan_bytes(entry: &Path) -> Vec<u8> {
    contract::compile_path(entry).unwrap().encode()
}

#[cfg(unix)]
#[test]
fn symlink_forest_compiles_to_the_in_place_plan() {
    let base = temp_dir("symlink-forest");
    let (src, sb) = (base.join("src/app"), base.join("sb/app"));
    let (hop, alt) = (base.join("sb/hop"), base.join("sb/alt"));
    let miss = "use Sub from \"./parts/sub.contract\"\ncomponent App\n  view\n    column\n      Sub()\n      Extra()\n      Leaf()\n";
    let forest = [
        ("leaf.contract", "component Leaf\n  view\n    text \"leaf\"\n"),
        ("parts/sub.contract", "use Leaf from \"../leaf.contract\"\ncomponent Sub\n  params\n    gap: length = \"4px\"\n  view\n    column gap=\"param.gap\"\n      Leaf()\ncomponent Extra\n  view\n    text \"extra\"\n"),
        ("extra.contract", "members App\n  state count = 1\n"),
        ("app.contract", "use Sub from \"./parts/sub.contract\"\ncomponent App\n  members \"./extra.contract\"\n  view\n    column\n      Sub()\n      text `${count}`\n"),
        ("miss.contract", miss),
        ("term.contract", "use Sub from \"./parts/sub.contract\"\ncomponent Term\n  view\n    Sub()\n"),
    ];
    write_files(&src, &forest);
    for (rel, _) in &forest[..5] {
        link(src.join(rel), sb.join(rel));
    }
    let outside = base.join("src/outside.contract");
    std::fs::write(&outside, "component Out\n  view\n    text \"o\"\n").unwrap();
    link(src.join("term.contract"), alt.join("term.contract"));
    link(src.join("app.contract"), base.join("src/entry.contract"));
    link(base.join("src/entry.contract"), hop.join("app.contract"));

    let (orig, staged) = (src.join("app.contract"), sb.join("app.contract"));
    let orig_plan = plan_bytes(&orig);
    assert_eq!(plan_bytes(&staged), orig_plan);
    let g = contract::source_graph(&staged);
    let og = contract::source_graph(&orig);
    assert!(g.errors.is_empty(), "{:?}", g.errors);
    assert_eq!((&g.sources, &g.consulted), (&og.sources, &og.consulted));
    let leaf_p = src.join("leaf.contract").canonicalize().unwrap();
    assert!(g.consulted.contains(&leaf_p));
    assert_eq!(param_ids(&staged), ["parts/sub.contract#Sub"]);
    assert_eq!(param_ids(&staged), param_ids(&orig));

    // Missing `use` suggests imports in `real`; `fix_uses` does not write outside `app_root`.
    let fail = |s: &str| contract::compile_path_source(&staged, s).unwrap_err();
    let err = fail(miss);
    let ok = |m: &str| {
        m.contains("use Sub, Extra from \"./parts/sub.contract\"")
            && m.contains("use Leaf from \"./leaf.contract\"")
            && !m.contains("no `use` here can reach")
            && !m.contains("contract fmt --uses")
    };
    assert_eq!(err.id, "contract-use-missing");
    assert!(ok(&err.message), "{err}");
    let (written, refused) = contract::fix_uses(&sb.join("miss.contract")).unwrap();
    assert!(written.is_empty() && refused.len() == 1 && ok(&refused[0].message));
    let on_disk = std::fs::read_to_string(src.join("miss.contract")).unwrap();
    assert_eq!(on_disk, miss);

    // App-level `package.json`, two-hop entry, and alternate entry without `app.contract`.
    write_files(&src, &[("package.json", r#"{"name": "demo-app"}"#)]);
    link(src.join("package.json"), sb.join("package.json"));
    assert_eq!(param_ids(&staged), ["parts/sub.contract#Sub"]);
    assert_eq!(plan_bytes(&hop.join("app.contract")), orig_plan);
    let (st_t, or_t) = (alt.join("term.contract"), src.join("term.contract"));
    assert_eq!(plan_bytes(&st_t), plan_bytes(&or_t));

    // Escapes out of the source tree (by `../` or by link) and staging-only links are refused.
    link(&outside, src.join("parts/evil.contract"));
    for spec in ["../outside.contract", "./parts/evil.contract"] {
        let s = format!("use Out from \"{spec}\"\ncomponent App\n  view\n    Out()\n");
        let err = fail(&s);
        assert_eq!(err.id, "contract-use-path", "{spec}: {err}");
        assert!(err.message.contains("leaves the app directory"), "{err}");
    }
    let bad = "component App\n  members \"../outside.contract\"\n  view\n    text \"x\"\n";
    assert_eq!(fail(bad).id, "contract-use-path");
    link(src.join("leaf.contract"), sb.join("staged_only.contract"));
    let only = "use Leaf from \"./staged_only.contract\"\ncomponent App\n  view\n    Leaf()\n";
    assert_eq!(fail(only).id, "contract-use-unreadable");
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn linked_entry_preserves_packages_identities_and_in_app_targets() {
    let base = temp_dir("linked-invariants");
    let p = |r: &str| base.join(r);
    let svg = "<svg viewBox=\"0 0 16 16\"><path d=\"M2 2h12v12H2Z\"/></svg>\n";
    let gap = |n, txt| {
        format!("component {n}\n  params\n    gap: length = \"4px\"\n  view\n    column gap=\"param.gap\"\n      text \"{txt}\"\n")
    };
    write_files(
        &base,
        &[
            ("pkg/app/node_modules/pkg/package.json", r#"{"name":"pkg","version":"1.0.0","exports":{".":"./ui/index.contract"}}"#),
            ("pkg/app/node_modules/pkg/ui/leaf.contract", "component Leaf\n  view\n    text \"leaf\"\n"),
            ("pkg/app/node_modules/pkg/ui/index.contract", "use Leaf from \"../ui/leaf.contract\"\ncomponent Card\n  view\n    Leaf()\n"),
            ("pkg/app/app.contract", "use Card from \"pkg\"\ncomponent App\n  view\n    Card()\n"),
            ("ver/shared/node_modules/demo/package.json", r#"{"name":"demo","version":"1.0.0"}"#),
            ("ver/shared/node_modules/demo/index.contract", "component Btn\n  view\n    text \"v1\"\n"),
            ("ver/app/node_modules/demo/package.json", r#"{"name":"demo","version":"2.0.0"}"#),
            ("ver/app/node_modules/demo/index.contract", "component Btn\n  view\n    text \"v2\"\n"),
            ("ver/shared/ui/main.contract", "use Btn from \"demo\"\ncomponent App\n  view\n    Btn()\n"),
            ("tpl/app/package.json", r#"{"name":"@me/app"}"#),
            ("tpl/shared/package.json", r#"{"name":"@me/template"}"#),
            ("tpl/shared/app.contract", &gap("App", "tpl")),
            ("tpl/shared/assets/pin.svg", svg),
            ("tpl/shared/code/exact.json", "component App\n  params\n    pic: icon = \"icon(svg \\\"pin.svg\\\")\"\n  view\n    image \"symbol:param.pic\"\n"),
            ("inapp/app/internal.contract", &gap("Leaf", "in")),
            ("inapp/shared/template.contract", "use Leaf from \"./leaf.contract\"\ncomponent App\n  params\n    pad: length = \"8px\"\n  view\n    column padding=\"param.pad\"\n      Leaf()\n"),
            ("nest/assets/a.svg", svg),
            ("nest/row.contract", "component Row\n  params\n    gap: length = \"4px\"\n    pic: icon = \"icon(svg \\\"a.svg\\\")\"\n  view\n    column gap=\"param.gap\"\n      image \"symbol:param.pic\"\n"),
            ("nest/stage/row.contract", &gap("Row", "r")),
            ("nest/stage/pin.contract", "component Pin\n  params\n    pic: icon = \"icon(svg \\\"pin.svg\\\")\"\n  view\n    image \"symbol:param.pic\"\n"),
            ("nest/stage/assets/pin.svg", svg),
            ("nest/stage/node_modules/unm/package.json", "{}"),
            ("nest/stage/node_modules/unm/index.contract", &gap("Card", "u")),
            ("nest/stage/node_modules/unm/esc.contract", "use Row from \"../../../row.contract\"\ncomponent Esc\n  view\n    Row()\n"),
            ("nest/stage/wrapper.contract", "use Card from \"unm\"\ncomponent Wrap\n  view\n    Card()\n"),
            ("nest/stage/esc_wrap.contract", "use Esc from \"unm/esc.contract\"\ncomponent EscW\n  view\n    Esc()\n"),
            ("nest/node_modules/pkg/package.json", r#"{"name":"pkg","version":"1.0.0"}"#),
            ("nest/node_modules/pkg/index.contract", "component Card\n  view\n    text \"c\"\n"),
            ("nest/only.contract", "use Row from \"./stage/row.contract\"\nuse Wrap from \"./stage/wrapper.contract\"\ncomponent App\n  view\n    column\n      Row()\n      Wrap()\n"),
            ("nest/unm.contract", "use Row from \"./row.contract\"\nuse Wrap from \"./stage/wrapper.contract\"\ncomponent App\n  view\n    column\n      Row()\n      Wrap()\n"),
            ("nest/unm_esc.contract", "use Row from \"./row.contract\"\nuse EscW from \"./stage/esc_wrap.contract\"\ncomponent App\n  view\n    column\n      Row()\n      EscW()\n"),
            ("nest/app.contract", "use Row from \"./row.contract\"\nuse Row as S from \"./stage/row.contract\"\ncomponent App\n  view\n    column\n      Row()\n      S()\n"),
            ("nest/rev.contract", "use Row as S from \"./stage/row.contract\"\nuse Row from \"./row.contract\"\ncomponent App\n  view\n    column\n      S()\n      Row()\n"),
            ("nest/pkg_first.contract", "use Card from \"pkg\"\nuse Card as C2 from \"./node_modules/pkg/index.contract\"\nuse Row from \"./stage/row.contract\"\ncomponent App\n  view\n    column\n      Card()\n      C2()\n      Row()\n"),
            ("nest/rel_first.contract", "use Card as C2 from \"./node_modules/pkg/index.contract\"\nuse Card from \"pkg\"\nuse Row from \"./stage/row.contract\"\ncomponent App\n  view\n    column\n      Card()\n      C2()\n      Row()\n"),
            ("nest/vend.contract", "use Row from \"./row.contract\"\nuse Pin from \"./stage/pin.contract\"\ncomponent App\n  view\n    column\n      Row()\n      Pin()\n"),
        ],
    );
    contract::compile_path(&p("pkg/app/app.contract")).unwrap();
    for (from, to) in [
        ("../shared/ui/main.contract", "ver/app/app.contract"),
        ("../shared/app.contract", "tpl/app/app.contract"),
        ("../shared/code/exact.json", "tpl/app/exact_entry.contract"),
        ("../app/internal.contract", "inapp/shared/leaf.contract"),
        ("../shared/template.contract", "inapp/app/app.contract"),
        ("../../assets/a.svg", "nest/stage/assets/a.svg"),
    ] {
        link(from, p(to));
    }
    let (va, vs) = (p("ver/app/app.contract"), p("ver/shared/ui/main.contract"));
    assert_eq!(plan_bytes(&va), plan_bytes(&vs));
    let (tpl, ia) = (p("tpl/app/app.contract"), p("inapp/app/app.contract"));
    assert_eq!(param_ids(&tpl), ["@me/template/app.contract#App"]);
    assert_eq!(
        param_ids(&ia),
        ["app.contract#App", "internal.contract#Leaf"]
    );
    let has_c = |g: &contract::SourceGraph, end| g.consulted.iter().any(|x| x.ends_with(end));
    // Entry linked to `exact.json` is still named as Contract source in build and source graph.
    let ex = p("tpl/app/exact_entry.contract");
    plan_bytes(&ex);
    let eg = contract::source_graph(&ex);
    let pin = p("tpl/shared/assets/pin.svg").canonicalize().unwrap();
    assert!(eg.sources.iter().any(|x| x.path == pin) && !has_c(&eg, "code/assets/pin.svg"));

    // Nested `app_root` inside `real`: in-place names (including unnamed packages) and assets
    // iff a relative app import needed `real`, regardless of import order or package cache hits.
    let (nest, stage) = (p("nest"), p("nest/stage"));
    for n in "only unm unm_esc app rev pkg_first rel_first vend".split_whitespace() {
        let f = format!("{n}.contract");
        link(format!("../{f}"), stage.join(&f));
    }
    let (r, s) = ("row.contract#Row", "stage/row.contract#Row");
    let unm = "node_modules/unm/index.contract#Card";
    let u = "stage/node_modules/unm/index.contract#Card";
    assert_eq!(param_ids(&stage.join("only.contract")), [r, unm]);
    for (name, ids) in [
        ("app.contract", &[r, r, s][..]),
        ("rev.contract", &[s, r, r]),
        ("unm.contract", &[r, r, u]),
        ("pkg_first.contract", &[s]),
        ("rel_first.contract", &[s]),
    ] {
        let (st, or) = (stage.join(name), nest.join(name));
        assert_eq!(plan_bytes(&st), plan_bytes(&or), "{name}");
        assert_eq!(param_ids(&st), ids, "{name}");
    }
    let esc = contract::compile_path(&stage.join("unm_esc.contract")).unwrap_err();
    assert_eq!(esc.id, "contract-use-path", "{esc}");
    assert!(esc.message.contains("leaves the package `unm`"), "{esc}");
    // A link's graph is its target's, file for file, but names an app
    // icon's SVG under the link's own `assets/`, where its build reads it:
    // in the link's directory resolved, the SVG's own link not followed.
    let real_stage = stage.canonicalize().unwrap();
    let check_graph = |name: &str, svg: PathBuf| {
        let real = |g: &contract::SourceGraph| {
            let real = |s: &contract::Source| (s.path.canonicalize().unwrap(), s.origin.clone());
            g.sources.iter().map(real).collect::<Vec<_>>()
        };
        let g = contract::source_graph(&stage.join(name));
        assert_eq!(real(&g), real(&contract::source_graph(&nest.join(name))));
        assert!(g.sources.iter().any(|x| x.path == svg), "{name}");
        g
    };
    check_graph("app.contract", real_stage.join("assets/a.svg"));
    // Named `stage/package.json`: `source_graph` reports `stage/assets/pin.svg`, not `nest/assets/pin.svg`.
    write_files(&stage, &[("package.json", r#"{"name":"stage-pkg"}"#)]);
    let (vs, vn) = (stage.join("vend.contract"), nest.join("vend.contract"));
    assert_eq!(plan_bytes(&vs), plan_bytes(&vn));
    let vg = check_graph("vend.contract", real_stage.join("assets/pin.svg"));
    assert!(!has_c(&vg, "nest/assets/pin.svg"));
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn staged_forma_params_and_linked_out_use_hints() {
    let base = temp_dir("staged-forma-and-hints");
    let (src, stage) = (base.join("real"), base.join("stage"));
    let sub = |name, tok| {
        format!(
            "component {name}\n  params\n    {tok}: length = \"4px\"\n  view\n    column padding=\"param.{tok}\"\n      text \"{name}\"\n"
        )
    };
    write_files(
        &src,
        &[
            (
                "a/sub.contract",
                &format!("use SubB from \"../b/sub.contract\"\n{}", sub("SubA", "gapA")),
            ),
            ("b/sub.contract", &sub("SubB", "gapB")),
            (
                "app.contract",
                "use SubA from \"./a/sub.contract\"\nuse SubB from \"./b/sub.contract\"\ncomponent App\n  view\n    column\n      SubA()\n      SubB()\n",
            ),
            (
                "miss_one.contract",
                "use SubA from \"./a/sub.contract\"\ncomponent App\n  view\n    column\n      SubA()\n      SubB()\n",
            ),
            (
                "miss_in_app.contract",
                "use Local from \"./local.contract\"\ncomponent App\n  view\n    column\n      Local()\n      Helper()\n",
            ),
        ],
    );
    write_files(
        &stage,
        &[
            (
                "local.contract",
                "use Helper from \"./helper.contract\"\ncomponent Local\n  view\n    Helper()\n",
            ),
            ("helper.contract", "component Helper\n  view\n    text \"h\"\n"),
            (
                "in_app_miss.contract",
                "use Local from \"./local.contract\"\ncomponent App\n  view\n    column\n      Local()\n      Helper()\n",
            ),
        ],
    );
    for name in ["app.contract", "miss_one.contract", "miss_in_app.contract"] {
        std::os::unix::fs::symlink(src.join(name), stage.join(name)).unwrap();
    }
    std::os::unix::fs::symlink(stage.join("local.contract"), src.join("local.contract")).unwrap();

    // `forma_params::params_of` reports staged real-dir imports relative to the entry's real dir.
    let params = contract::forma_params::params_of(&stage.join("app.contract"));
    assert!(!params.failed);
    assert_eq!(
        params.files,
        vec!["app.contract", "a/sub.contract", "b/sub.contract"]
    );

    // Linked-out entries missing a single `use` (target in real dir or in `app_root`) suggest
    // the `use` line without advertising `contract fmt --uses`, which `fix_uses` refuses.
    for (entry, expected_use) in [
        ("miss_one.contract", "use SubB from \"./b/sub.contract\""),
        (
            "miss_in_app.contract",
            "use Helper from \"../stage/helper.contract\"",
        ),
    ] {
        let path = stage.join(entry);
        let err = contract::compile_path(&path).unwrap_err();
        assert_eq!(err.id, "contract-use-missing", "{entry}: {err}");
        assert!(err.message.contains(expected_use), "{entry}: {err}");
        assert!(
            !err.message.contains("contract fmt --uses"),
            "{entry} should not suggest fmt --uses: {err}"
        );
        let (written, refused) = contract::fix_uses(&path).unwrap();
        assert!(written.is_empty() && refused.len() == 1, "{entry}");
    }

    // An ordinary unlinked entry inside `app_root` still suggests `contract fmt --uses`.
    let in_app_err = contract::compile_path(&stage.join("in_app_miss.contract")).unwrap_err();
    assert_eq!(in_app_err.id, "contract-use-missing", "{in_app_err}");
    assert!(
        in_app_err
            .message
            .contains("`contract fmt --uses in_app_miss.contract` writes it"),
        "{in_app_err}"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(unix)]
#[test]
fn staged_app_admits_frames_fonts_sounds_and_property_program() {
    let base = temp_dir("staged-assets-frame-props");
    let src = base.join("src");
    let stage = base.join("stage");
    let outside = base.join("outside");
    let font_fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/fixtures/fonts/assets/DejaVuSans.ttf");
    let minimal_wav = || {
        let (rate, block, data): (u32, u16, u32) = (44_100, 2, 16);
        let mut body = b"WAVEfmt ".to_vec();
        body.extend_from_slice(&16u32.to_le_bytes());
        for x in [1u16, 1] {
            body.extend_from_slice(&x.to_le_bytes());
        }
        body.extend_from_slice(&rate.to_le_bytes());
        body.extend_from_slice(&(rate * u32::from(block)).to_le_bytes());
        for x in [block, 16u16] {
            body.extend_from_slice(&x.to_le_bytes());
        }
        body.extend_from_slice(b"data");
        body.extend_from_slice(&data.to_le_bytes());
        body.resize(body.len() + data as usize, 0);
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        out
    };
    let wav_bytes = minimal_wav();
    let app_json = r#"{"app":{"id":"dev.test.staged","name":"Staged"},"host":{"web":{}}}"#;

    write_files(
        &src,
        &[
            ("app.json", app_json),
            (
                "shared.contract",
                "component Badge\n  view\n    text \"real\"\n",
            ),
            (
                "frame.contract",
                "use Badge from \"./shared.contract\"\ncomponent Frame\n  view\n    column\n      Badge()\n",
            ),
            (
                "node_modules/pkg/bad_frame.contract",
                "component Bad\n  view\n    text \"bad\"\n",
            ),
            (
                "app.contract",
                "use Badge from \"./shared.contract\"\ncomponent App\n  state count = 0\n  action inc\n    count = count + 1\n  view\n    column\n      Badge()\n      button \"+\" press=inc\n",
            ),
        ],
    );
    write_files(
        &stage,
        &[
            ("app.json", app_json),
            (
                "staged_frame.contract",
                "component StagedFrame\n  view\n    text \"staged\"\n",
            ),
            (
                "staged_only.contract",
                "component Banner\n  view\n    text \"only-in-stage\"\n",
            ),
        ],
    );
    write_files(
        &outside,
        &[(
            "escape.contract",
            "component Esc\n  view\n    text \"esc\"\n",
        )],
    );
    std::fs::create_dir_all(src.join("assets")).unwrap();
    std::fs::create_dir_all(stage.join("assets")).unwrap();
    std::fs::create_dir_all(outside.join("assets")).unwrap();

    // Symlink forest entry and linked frame.
    link(src.join("app.contract"), stage.join("app.contract"));
    link(src.join("shared.contract"), stage.join("shared.contract"));
    link(src.join("frame.contract"), stage.join("frame.contract"));
    link(
        outside.join("escape.contract"),
        stage.join("escape.contract"),
    );

    // 1. Frames: linked frame in real dir matches in-place bytes; staged-only frame builds;
    // escapes, real/node_modules, and self are refused with `contract-frame-path`.
    let staged_frame_plan = contract::compile_frame_with_warnings(
        &stage.join("app.contract"),
        &stage.join("frame.contract"),
        false,
    )
    .0
    .expect("linked staged frame builds")
    .0;
    let inplace_frame_plan = contract::compile_frame_with_warnings(
        &src.join("app.contract"),
        &src.join("frame.contract"),
        false,
    )
    .0
    .expect("in-place frame builds")
    .0;
    assert_eq!(staged_frame_plan.encode(), inplace_frame_plan.encode());

    let fg =
        contract::frame_source_graph(&stage.join("app.contract"), &stage.join("frame.contract"));
    assert!(fg
        .sources
        .iter()
        .any(|s| s.path == src.join("frame.contract").canonicalize().unwrap()));

    contract::compile_frame_with_warnings(
        &stage.join("app.contract"),
        &stage.join("staged_frame.contract"),
        false,
    )
    .0
    .expect("staged-only frame builds");

    for (label, bad_frame) in [
        ("escape", stage.join("escape.contract")),
        (
            "real-node-modules",
            src.join("node_modules/pkg/bad_frame.contract"),
        ),
        ("same-as-entry", stage.join("app.contract")),
    ] {
        let errs =
            contract::compile_frame_with_warnings(&stage.join("app.contract"), &bad_frame, false)
                .0
                .err()
                .expect(label);
        assert_eq!(errs[0].id, "contract-frame-path", "{label}: {errs:?}");
    }

    // 2. Fonts: staged-only, symlinked into real, and real-only all build; outside escapes and
    // broken staged links are refused.
    std::fs::copy(&font_fixture, stage.join("assets/StagedOnly.ttf")).unwrap();
    std::fs::copy(&font_fixture, src.join("assets/Linked.ttf")).unwrap();
    std::fs::copy(&font_fixture, src.join("assets/RealOnly.ttf")).unwrap();
    std::fs::copy(&font_fixture, src.join("assets/Broken.ttf")).unwrap();
    std::fs::copy(&font_fixture, outside.join("assets/Escape.ttf")).unwrap();
    link(
        src.join("assets/Linked.ttf"),
        stage.join("assets/Linked.ttf"),
    );
    link(
        outside.join("assets/Escape.ttf"),
        stage.join("assets/Escape.ttf"),
    );
    link(base.join("missing.ttf"), stage.join("assets/Broken.ttf"));

    write_files(
        &src,
        &[(
            "fonts_app.contract",
            "font \"Staged\" = \"assets/StagedOnly.ttf\"\nfont \"Linked\" = \"assets/Linked.ttf\"\nfont \"Real\" = \"assets/RealOnly.ttf\"\ncomponent App\n  view\n    column\n      text \"a\" font-family=\"Staged\"\n      text \"b\" font-family=\"Linked\"\n      text \"c\" font-family=\"Real\"\n",
        )],
    );
    link(
        src.join("fonts_app.contract"),
        stage.join("fonts_app.contract"),
    );
    let font_plan =
        contract::compile_path(&stage.join("fonts_app.contract")).expect("staged fonts build");
    assert_eq!(font_plan.faces.len(), 3);

    for (label, file_name, asset) in [
        ("escape", "fonts_escape.contract", "assets/Escape.ttf"),
        ("broken", "fonts_broken.contract", "assets/Broken.ttf"),
    ] {
        write_files(
            &src,
            &[(
                file_name,
                &format!(
                    "font \"Bad\" = \"{asset}\"\ncomponent App\n  view\n    text \"x\" font-family=\"Bad\"\n"
                ),
            )],
        );
        link(src.join(file_name), stage.join(file_name));
        let err = contract::compile_path(&stage.join(file_name)).expect_err(label);
        assert_eq!(err.id, "lower-font-unreadable", "{label}: {err}");
    }

    // 3. Sounds: staged-only, symlinked into real, and real-only all build; outside escapes and
    // broken staged links are refused.
    std::fs::write(stage.join("assets/staged.wav"), &wav_bytes).unwrap();
    std::fs::write(src.join("assets/linked.wav"), &wav_bytes).unwrap();
    std::fs::write(src.join("assets/real.wav"), &wav_bytes).unwrap();
    std::fs::write(src.join("assets/broken.wav"), &wav_bytes).unwrap();
    std::fs::write(outside.join("assets/escape.wav"), &wav_bytes).unwrap();
    link(
        src.join("assets/linked.wav"),
        stage.join("assets/linked.wav"),
    );
    link(
        outside.join("assets/escape.wav"),
        stage.join("assets/escape.wav"),
    );
    link(base.join("missing.wav"), stage.join("assets/broken.wav"));

    write_files(
        &src,
        &[(
            "sounds_app.contract",
            "sound \"assets/staged.wav\"\nsound \"assets/linked.wav\"\nsound \"assets/real.wav\"\ncomponent App\n  action beep\n    playSound(\"assets/staged.wav\")\n    playSound(\"assets/linked.wav\")\n    playSound(\"assets/real.wav\")\n  view\n    button \"Beep\" press=beep\n",
        )],
    );
    link(
        src.join("sounds_app.contract"),
        stage.join("sounds_app.contract"),
    );
    let sound_plan =
        contract::compile_path(&stage.join("sounds_app.contract")).expect("staged sounds build");
    assert_eq!(sound_plan.sounds.len(), 3);

    for (label, file_name, asset) in [
        ("escape", "sounds_escape.contract", "assets/escape.wav"),
        ("broken", "sounds_broken.contract", "assets/broken.wav"),
    ] {
        write_files(
            &src,
            &[(
                file_name,
                &format!("sound \"{asset}\"\ncomponent App\n  view\n    text \"x\"\n"),
            )],
        );
        link(src.join(file_name), stage.join(file_name));
        let err = contract::compile_path(&stage.join(file_name)).expect_err(label);
        assert_eq!(err.id, "lower-sound-unreadable", "{label}: {err}");
    }

    // 4. `property_program`: keeps the staging directory as `app_root` so staged-only files and
    // `app.forma` load alongside files in the entry's real directory.
    write_files(&stage, &[("app.forma", "forma Staged\n  space.sm = 4px\n")]);
    link(
        stage.join("staged_only.contract"),
        src.join("staged_only.contract"),
    );
    write_files(
        &src,
        &[(
            "app.contract",
            "use Badge from \"./shared.contract\"\nuse Banner from \"./staged_only.contract\"\ncomponent App\n  state count = 0\n  action inc\n    count = count + 1\n  view\n    column padding=\"space.sm\"\n      Badge()\n      Banner()\n      button \"+\" press=inc\n",
        )],
    );
    let (file, expanded) =
        contract::property_program(&stage.join("app.contract")).expect("staged property_program");
    assert!(file.design.is_some(), "reads staged-only app.forma");
    assert!(expanded.root.states.iter().any(|s| s.name == "count"));
    let props = contract::properties("always \"nonneg\"\n  expect state count >= 0\n").unwrap();
    contract::check_properties_path(&stage.join("app.contract"), &props)
        .expect("check_properties_path succeeds on staged app");

    let _ = std::fs::remove_dir_all(&base);
}
