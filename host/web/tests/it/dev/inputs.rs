//! Every file a build reads, or looks for and does not find, is watched, and
//! a save that lands while a build runs, after the compiler read its inputs
//! and before the plan is published, is a change on the next poll. The
//! bake's data source makes the save at that point, so no test sleeps.

use super::{DataError, DataSource, NoData, Session, Value, GOOD};
use crate::TestDir;
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::Path;

thread_local! {
    /// The save the next bake makes.
    static SAVE: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    /// The bakes a session has run on this thread.
    static BAKES: Cell<usize> = const { Cell::new(0) };
}

/// The bake's data source, made after the compile: it makes the pending save.
struct Saving;

impl Default for Saving {
    fn default() -> Self {
        BAKES.set(BAKES.get() + 1);
        if let Some(save) = SAVE.take() {
            save();
        }
        Saving
    }
}

impl DataSource for Saving {
    fn query(&mut self, s: &str, args: &[Value]) -> Result<Value, DataError> {
        NoData.query(s, args)
    }
}

fn during_bake(save: impl FnOnce() + 'static) {
    SAVE.with_borrow_mut(|pending| assert!(pending.replace(Box::new(save)).is_none()));
}

const LOCALIZED: &str = "component App\n  view\n    text t(\"title\")\n";
const EN: &str = r#"{"title":"Home"}"#;
const FR: &str = r#"{"title":"Accueil"}"#;

fn artifacts(dir: &Path, name: &str) -> (Vec<u8>, Vec<u8>) {
    let plan = dir.join(name);
    (
        fs::read(&plan).unwrap(),
        fs::read(plan.with_extension("plan.map.json")).unwrap(),
    )
}

/// The next poll builds again, and leaves published what a new session
/// builds from the files as they are now: its plan and map, published anew
/// unless they are the ones already published, or its refusal. The poll
/// after it builds nothing.
fn builds_as_new(session: &mut Session, dir: &Path) {
    let new = Session::new(dir.join("app.contract"), dir.join("new.plan"))
        .poll::<NoData>()
        .unwrap();
    let bakes = BAKES.get();
    match (session.poll::<Saving>(), new) {
        (Some(Ok(built)), Ok(new)) => {
            assert_eq!(built.bytes, new.bytes);
            assert_eq!(artifacts(dir, "app.plan"), artifacts(dir, "new.plan"));
        }
        (None, Ok(_)) => {
            assert_eq!(BAKES.get(), bakes + 1, "a changed input is a change");
            assert_eq!(artifacts(dir, "app.plan"), artifacts(dir, "new.plan"));
        }
        (Some(Err(built)), Err(new)) => assert_eq!(built, new),
        other => panic!("not what a new session builds: {other:?}"),
    }
    let bakes = BAKES.get();
    assert!(session.poll::<Saving>().is_none(), "nothing changed since");
    assert_eq!(BAKES.get(), bakes, "nothing changed since");
}

#[test]
fn restoring_the_same_source_after_a_read_error_clears_the_error() {
    let dir = TestDir::new("exact-dev-inputs-read-error");
    let app = dir.join("app.contract");
    let mut session = Session::new(&app, dir.join("app.plan"));
    fs::write(&app, GOOD).unwrap();
    let first = session.poll::<NoData>().unwrap().unwrap();

    // An in-place save stops midway through a UTF-8 character, then rolls back.
    fs::write(&app, b"component App\n  view\n    text \"caf\xc3").unwrap();
    assert!(session.poll::<NoData>().unwrap().is_err());
    fs::write(&app, GOOD).unwrap();
    let restored = session
        .poll::<NoData>()
        .expect("publish to clear the error");
    assert_eq!(restored.unwrap().bytes, first.bytes);
    assert!(session.poll::<NoData>().is_none());
}

#[test]
fn a_used_file_saved_during_a_build_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-used");
    let app = dir.join("app.contract");
    let card = dir.join("card.contract");
    let text = |word: &str| format!("component Card\n  view\n    text \"{word}\"\n");
    fs::write(&app, GOOD).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    session.poll::<Saving>().unwrap().unwrap();
    // The first build reads a file it never read before; the second, one
    // the session already watches.
    fs::write(
        &app,
        "use Card from \"./card.contract\"\ncomponent App\n  view\n    Card()\n",
    )
    .unwrap();
    for word in ["one", "two"] {
        fs::write(&card, text(word)).unwrap();
        let (path, saved) = (card.clone(), text("saved"));
        during_bake(move || fs::write(path, saved).unwrap());
        session.poll::<Saving>().unwrap().unwrap();
        builds_as_new(&mut session, &dir);
    }
}

#[test]
fn a_table_added_or_removed_during_a_build_is_built_next() {
    for add in [true, false] {
        let dir = TestDir::new(&format!("exact-dev-inputs-table-{add}"));
        let app = dir.join("app.contract");
        let tables = dir.join("strings");
        let fr = tables.join("fr.json");
        fs::create_dir(&tables).unwrap();
        fs::write(&app, LOCALIZED).unwrap();
        fs::write(tables.join("en.json"), EN).unwrap();
        if !add {
            fs::write(&fr, FR).unwrap();
        }
        let mut session = Session::new(&app, dir.join("app.plan"));
        during_bake(move || {
            if add {
                fs::write(fr, FR).unwrap();
            } else {
                fs::remove_file(fr).unwrap();
            }
        });
        session.poll::<Saving>().unwrap().unwrap();
        builds_as_new(&mut session, &dir);
    }
}

#[test]
fn a_table_saved_during_a_build_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-table-saved");
    let app = dir.join("app.contract");
    let en = dir.join("strings/en.json");
    fs::create_dir(dir.join("strings")).unwrap();
    fs::write(&app, LOCALIZED).unwrap();
    fs::write(&en, EN).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    during_bake(move || fs::write(en, r#"{"title":"Away"}"#).unwrap());
    session.poll::<Saving>().unwrap().unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn the_tables_a_build_reads_are_watched_by_directory() {
    let dir = TestDir::new("exact-dev-inputs-tables");
    let app = dir.join("app.contract");
    let tables = dir.join("strings");
    fs::write(&app, GOOD).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    session.poll::<Saving>().unwrap().unwrap();
    // An empty directory is a base with no table: a refusal.
    fs::create_dir(&tables).unwrap();
    builds_as_new(&mut session, &dir);
    fs::write(tables.join("en.json"), EN).unwrap();
    builds_as_new(&mut session, &dir);
    // A file that is no table is not read.
    fs::write(tables.join("fr.json.tmp"), FR).unwrap();
    assert!(session.poll::<Saving>().is_none());
    fs::rename(tables.join("fr.json.tmp"), tables.join("fr.json")).unwrap();
    builds_as_new(&mut session, &dir);
    fs::rename(tables.join("fr.json"), tables.join("es.json")).unwrap();
    builds_as_new(&mut session, &dir);
    fs::remove_dir_all(&tables).unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn a_design_removed_during_a_build_or_made_after_it_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-design");
    let app = dir.join("app.contract");
    let design = dir.join("app.forma");
    let text = "forma colors\n\ntheme\n  colors.ink = #112233\n";
    fs::write(
        &app,
        "component App\n  view\n    text \"Home\" color=\"colors.ink\"\n",
    )
    .unwrap();
    fs::write(&design, text).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    let path = design.clone();
    during_bake(move || fs::remove_file(path).unwrap());
    session.poll::<Saving>().unwrap().unwrap();
    builds_as_new(&mut session, &dir);
    fs::write(&design, text).unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn a_bundled_svg_saved_during_a_build_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-svg");
    let app = dir.join("app.contract");
    let svg = dir.join("assets/badge.svg");
    fs::create_dir(dir.join("assets")).unwrap();
    // A native target makes an SVG the parser refuses an error.
    fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"org.example.devinputs","name":"Inputs"},"deploy":{"store":{"ios":"0"}}}"#,
    )
    .unwrap();
    fs::write(
        &svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>"#,
    )
    .unwrap();
    fs::write(
        &app,
        "component App\n  view\n    image \"assets/badge.svg\" width=12 height=12 alt=\"Badge\"\n",
    )
    .unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    let path = svg.clone();
    during_bake(move || fs::write(path, "not svg").unwrap());
    session.poll::<Saving>().unwrap().unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn a_file_written_during_a_build_is_built_next_whatever_its_bytes() {
    let dir = TestDir::new("exact-dev-inputs-rewritten");
    let app = dir.join("app.contract");
    let en = dir.join("strings/en.json");
    fs::create_dir(dir.join("strings")).unwrap();
    fs::write(&app, LOCALIZED).unwrap();
    fs::write(&en, EN).unwrap();
    // Last written long ago, so a write during the build marks it anew on
    // any filesystem.
    let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(86_400);
    let file = fs::File::options().write(true).open(&en).unwrap();
    file.set_modified(long_ago).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    // The bake comes after the compile, so this write, which leaves the
    // bytes as they were, stands for a save and its undo on either side of
    // the compiler's read.
    during_bake(move || fs::write(en, EN).unwrap());
    session.poll::<Saving>().unwrap().unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn a_manifest_made_and_removed_during_a_build_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-made-and-removed");
    let app = dir.join("app.contract");
    fs::create_dir(dir.join("strings")).unwrap();
    fs::write(dir.join("strings/en.json"), EN).unwrap();
    fs::write(dir.join("strings/fr.json"), FR).unwrap();
    fs::write(&app, LOCALIZED).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    // Made and gone again while the build runs: nothing there before or
    // after it shows the French base a compile in between would read.
    let shells = dir.join(".shells");
    during_bake(move || {
        fs::create_dir(&shells).unwrap();
        let manifest =
            r#"{"app":{"id":"org.example.devinputs","name":"Inputs"},"strings":{"base":"fr"}}"#;
        fs::write(shells.join("app.json"), manifest).unwrap();
        fs::remove_dir_all(shells).unwrap();
    });
    session.poll::<Saving>().unwrap().unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn a_directory_above_the_app_changing_during_a_build_is_no_change() {
    let dir = TestDir::new("exact-dev-inputs-above-the-app");
    let home = dir.join("a/b/app");
    let package = dir.join("node_modules/pkg");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("package.json"),
        r#"{"name":"pkg","version":"1.0.0"}"#,
    )
    .unwrap();
    let card = "component Card\n  view\n    text \"c\"\n";
    fs::write(package.join("index.contract"), card).unwrap();
    let app = home.join("app.contract");
    let uses = "use Card from \"pkg\"\ncomponent App\n  view\n    Card()\n";
    fs::write(&app, uses).unwrap();
    let mut session = Session::new(&app, home.join("app.plan"));
    // The build looks for the package in `a/b/node_modules` first, which is
    // not there; the entries of `a/b` are not the app's.
    let above = dir.join("a/b/scratch");
    during_bake(move || {
        fs::write(&above, "").unwrap();
        fs::remove_file(above).unwrap();
    });
    session.poll::<Saving>().unwrap().unwrap();
    let bakes = BAKES.get();
    assert!(session.poll::<Saving>().is_none());
    assert_eq!(BAKES.get(), bakes, "built again");
}

#[cfg(unix)]
#[test]
fn a_link_that_loops_where_the_tables_are_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-looped-tables");
    let app = dir.join("app.contract");
    fs::write(&app, GOOD).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    session.poll::<Saving>().unwrap().unwrap();
    // Unreadable is not absent: the build refuses it.
    std::os::unix::fs::symlink("strings", dir.join("strings")).unwrap();
    builds_as_new(&mut session, &dir);
}

#[cfg(unix)]
#[test]
fn a_table_linked_to_another_file_is_built_next() {
    use std::os::unix::fs::symlink;
    let dir = TestDir::new("exact-dev-inputs-linked-table");
    let app = dir.join("app.contract");
    let tables = dir.join("strings");
    fs::create_dir(dir.join("texts")).unwrap();
    fs::create_dir(&tables).unwrap();
    fs::write(&app, LOCALIZED).unwrap();
    fs::write(dir.join("texts/home.json"), EN).unwrap();
    fs::write(dir.join("texts/away.json"), r#"{"title":"Away"}"#).unwrap();
    symlink("../texts/home.json", tables.join("en.json")).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    session.poll::<Saving>().unwrap().unwrap();
    // Retargeted by one rename: the directory lists `en.json` throughout,
    // and the file it named is as it was.
    symlink("../texts/away.json", tables.join("en.json.next")).unwrap();
    fs::rename(tables.join("en.json.next"), tables.join("en.json")).unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn a_resolved_manifest_made_after_a_build_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-resolved-manifest");
    let app = dir.join("app.contract");
    fs::write(&app, GOOD).unwrap();
    fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"org.example.devinputs","name":"Inputs"}}"#,
    )
    .unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    session.poll::<Saving>().unwrap().unwrap();
    // Read in place of `app.json` once it is there.
    fs::create_dir(dir.join(".shells")).unwrap();
    fs::write(dir.join(".shells/app.json"), "{").unwrap();
    builds_as_new(&mut session, &dir);
}

#[cfg(unix)]
#[test]
fn a_design_made_beside_a_linked_root_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-linked-root");
    let app = dir.join("app.contract");
    fs::create_dir(dir.join("src")).unwrap();
    fs::write(dir.join("src/fixture.contract"), GOOD).unwrap();
    std::os::unix::fs::symlink("src/fixture.contract", &app).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    session.poll::<Saving>().unwrap().unwrap();
    // The design is looked for beside `app.contract`, not beside the file it
    // links to.
    fs::write(dir.join("app.forma"), "forma broken\n???\n").unwrap();
    builds_as_new(&mut session, &dir);
}

#[cfg(unix)]
#[test]
fn a_fifo_where_the_tables_are_is_never_opened() {
    use std::os::unix::ffi::OsStrExt;
    let dir = TestDir::new("exact-dev-inputs-fifo");
    let app = dir.join("app.contract");
    let tables = dir.join("strings");
    fs::write(&app, LOCALIZED).unwrap();
    let fifo = std::ffi::CString::new(tables.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    // Opening a FIFO waits for a writer, so a poll that opened it would not
    // return; the bound only ends a test that hangs.
    let (polled, poll) = std::sync::mpsc::channel();
    let (source, out) = (app.clone(), dir.join("app.plan"));
    std::thread::spawn(move || {
        let mut session = Session::new(source, out);
        let built = session.poll::<Saving>();
        polled.send((session, built)).unwrap();
    });
    let wait = std::time::Duration::from_secs(60);
    let (mut session, built) = poll.recv_timeout(wait).expect("the poll returns");
    let refused = built.unwrap().unwrap_err();
    assert!(refused.contains("[strings-unreadable]"), "{refused}");
    fs::remove_file(&tables).unwrap();
    fs::create_dir(&tables).unwrap();
    fs::write(tables.join("en.json"), EN).unwrap();
    builds_as_new(&mut session, &dir);
}

#[cfg(unix)]
#[test]
fn a_link_a_table_is_reached_through_set_back_during_a_build_is_built_next() {
    use std::os::unix::fs::symlink;
    let dir = TestDir::new("exact-dev-inputs-inner-link");
    let app = dir.join("app.contract");
    let texts = dir.join("texts");
    fs::create_dir(dir.join("strings")).unwrap();
    fs::create_dir(&texts).unwrap();
    fs::write(&app, LOCALIZED).unwrap();
    fs::write(texts.join("home.json"), EN).unwrap();
    fs::write(texts.join("away.json"), r#"{"title":"Away"}"#).unwrap();
    symlink("home.json", texts.join("current")).unwrap();
    symlink("../texts/current", dir.join("strings/en.json")).unwrap();
    // Kept, so the link set back is another one even within one tick of
    // the filesystem's clock.
    fs::hard_link(texts.join("current"), texts.join("first")).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    // The table, its directory and the file it leads to are as they were.
    during_bake(move || {
        for target in ["away.json", "home.json"] {
            symlink(target, texts.join("next")).unwrap();
            fs::rename(texts.join("next"), texts.join("current")).unwrap();
        }
    });
    session.poll::<Saving>().unwrap().unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn a_file_where_the_tables_are_is_not_read() {
    let dir = TestDir::new("exact-dev-inputs-tables-file");
    let app = dir.join("app.contract");
    let tables = dir.join("strings");
    fs::write(&app, LOCALIZED).unwrap();
    fs::write(&tables, "one").unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    let refused = session.poll::<Saving>().unwrap().unwrap_err();
    assert!(refused.contains("[strings-unreadable]"), "{refused}");
    // The build lists it and cannot: what it holds is nothing a build reads.
    fs::write(&tables, "two").unwrap();
    assert!(session.poll::<Saving>().is_none());
    fs::remove_file(&tables).unwrap();
    fs::create_dir(&tables).unwrap();
    fs::write(tables.join("en.json"), EN).unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn surfaces_rewritten_with_their_time_kept_are_built_next() {
    let dir = TestDir::new("exact-dev-inputs-surfaces");
    let app = dir.join("app.contract");
    let surfaces = dir.join(".shells/surfaces.json");
    fs::create_dir(dir.join(".shells")).unwrap();
    fs::write(&app, GOOD).unwrap();
    fs::write(&surfaces, "{}").unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    session.poll::<Saving>().unwrap().unwrap();
    // As long as it was, and last modified when it was.
    let modified = fs::metadata(&surfaces).unwrap().modified().unwrap();
    fs::write(&surfaces, "[]").unwrap();
    let file = fs::File::options().write(true).open(&surfaces).unwrap();
    file.set_modified(modified).unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn code_made_beside_the_app_after_a_build_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-code-beside");
    let app = dir.join("app.contract");
    fs::write(
        &app,
        "component App\n  view\n    text \"Home\" color=\"colors.ink\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("app.forma"),
        "forma colors\n\ntheme\n  colors.ink = #112233\n  colors.away = #445566\n",
    )
    .unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    let alone = session.poll::<Saving>().unwrap().unwrap();
    // Code beside the app may name any token, so the plan keeps them all.
    fs::write(dir.join("app.ts"), "export {};\n").unwrap();
    builds_as_new(&mut session, &dir);
    assert_ne!(fs::read(dir.join("app.plan")).unwrap(), alone.bytes);
    fs::remove_file(dir.join("app.ts")).unwrap();
    builds_as_new(&mut session, &dir);
    fs::create_dir(dir.join("data")).unwrap();
    fs::write(dir.join("data/Cargo.toml"), "").unwrap();
    builds_as_new(&mut session, &dir);
}

#[cfg(unix)]
#[test]
fn a_table_linked_to_its_own_directory_is_refused_until_it_is_a_table() {
    let dir = TestDir::new("exact-dev-inputs-table-is-its-directory");
    let app = dir.join("app.contract");
    let en = dir.join("strings/en.json");
    fs::create_dir(dir.join("strings")).unwrap();
    fs::write(&app, LOCALIZED).unwrap();
    // Read as a file, it is the directory listed for the tables.
    std::os::unix::fs::symlink(".", &en).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    let refused = session.poll::<Saving>().unwrap().unwrap_err();
    assert!(refused.contains("[strings-table]"), "{refused}");
    fs::remove_file(&en).unwrap();
    fs::write(&en, EN).unwrap();
    builds_as_new(&mut session, &dir);
}

#[cfg(unix)]
#[test]
fn a_directory_a_table_is_read_through_swapped_and_set_back_during_a_build_is_built_again() {
    let dir = TestDir::new("exact-dev-inputs-swapped-directory");
    let app = dir.join("app.contract");
    let texts = dir.join("texts");
    fs::create_dir(dir.join("strings")).unwrap();
    fs::create_dir_all(texts.join("current")).unwrap();
    fs::create_dir(texts.join("other")).unwrap();
    fs::write(&app, LOCALIZED).unwrap();
    fs::write(texts.join("current/en.json"), EN).unwrap();
    fs::write(texts.join("other/en.json"), r#"{"title":"Away"}"#).unwrap();
    std::os::unix::fs::symlink("../texts/current/en.json", dir.join("strings/en.json")).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    // The compiler may have read the other directory's table: the table, its
    // link and the file it leads to are as they were.
    during_bake(move || {
        fs::rename(texts.join("current"), texts.join("kept")).unwrap();
        fs::rename(texts.join("other"), texts.join("current")).unwrap();
        fs::rename(texts.join("current"), texts.join("other")).unwrap();
        fs::rename(texts.join("kept"), texts.join("current")).unwrap();
    });
    session.poll::<Saving>().unwrap().unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn a_directory_a_source_is_read_in_swapped_and_set_back_during_a_build_is_built_again() {
    let dir = TestDir::new("exact-dev-inputs-swapped-parts");
    let app = dir.join("app.contract");
    let ui = dir.join("ui");
    let card = |word: &str| format!("component Card\n  view\n    text \"{word}\"\n");
    fs::create_dir_all(ui.join("parts")).unwrap();
    fs::create_dir(ui.join("other")).unwrap();
    fs::write(ui.join("parts/card.contract"), card("one")).unwrap();
    fs::write(ui.join("other/card.contract"), card("two")).unwrap();
    fs::write(
        &app,
        "use Card from \"./ui/parts/card.contract\"\ncomponent App\n  view\n    Card()\n",
    )
    .unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    // The compiler may have read the other directory's source: the source
    // is as it was, and nothing in the app's own directory moved.
    during_bake(move || {
        fs::rename(ui.join("parts"), ui.join("kept")).unwrap();
        fs::rename(ui.join("other"), ui.join("parts")).unwrap();
        fs::rename(ui.join("parts"), ui.join("other")).unwrap();
        fs::rename(ui.join("kept"), ui.join("parts")).unwrap();
    });
    session.poll::<Saving>().unwrap().unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn a_file_made_and_removed_beside_the_app_during_a_build_publishes_nothing() {
    let dir = TestDir::new("exact-dev-inputs-unrelated");
    let app = dir.join("app.contract");
    fs::write(&app, GOOD).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    // The app has no design, and where it would be is looked for in the
    // app's directory, which this moves.
    let made_and_removed = || {
        let scratch = dir.join("unrelated.tmp");
        during_bake(move || {
            fs::write(&scratch, "").unwrap();
            fs::remove_file(scratch).unwrap();
        });
    };
    made_and_removed();
    session.poll::<Saving>().unwrap().unwrap();
    let published = artifacts(&dir, "app.plan");
    for _ in 0..3 {
        made_and_removed();
        assert!(session.poll::<Saving>().is_none());
    }
    assert_eq!(artifacts(&dir, "app.plan"), published);
}

#[test]
fn a_design_saved_by_rename_during_a_build_is_still_a_value_only_edit() {
    let dir = TestDir::new("exact-dev-inputs-design-renamed");
    let app = dir.join("app.contract");
    let design = dir.join("app.forma");
    let ink = |value: &str| format!("forma colors\n\ntheme\n  colors.ink = {value}\n");
    fs::write(
        &app,
        "component App\n  view\n    text \"Home\" color=\"colors.ink\"\n",
    )
    .unwrap();
    fs::write(&design, ink("#112233")).unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    session.poll::<Saving>().unwrap().unwrap();
    fs::write(&design, ink("#223344")).unwrap();
    // Saved as many editors save, through a file beside it renamed over
    // it: an entry made and removed in the app's directory.
    let (staged, path) = (dir.join(".app.forma.tmp"), design.clone());
    during_bake(move || {
        fs::write(&staged, ink("#334455")).unwrap();
        fs::rename(staged, path).unwrap();
    });
    let built = session.poll::<Saving>().unwrap().unwrap();
    assert!(built.live.is_some(), "a value-only edit");
    let built = session.poll::<Saving>().unwrap().unwrap();
    assert!(built.live.is_some(), "a value-only edit");
    let new = Session::new(&app, dir.join("new.plan"))
        .poll::<NoData>()
        .unwrap()
        .unwrap();
    assert_eq!(built.bytes, new.bytes);
}

#[test]
fn a_script_or_tsconfig_edited_during_or_after_a_build_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-ts-config");
    let app = dir.join("app.contract");
    let pkg = dir.join("node_modules/acme-sensor");
    fs::create_dir_all(&pkg).unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("alt")).unwrap();
    fs::write(
        pkg.join("package.json"),
        r#"{"name":"acme-sensor","version":"1.0.0","exports":{".":"./exact.json"}}"#,
    )
    .unwrap();
    fs::write(
        pkg.join("exact.json"),
        r#"{"kind":"interface","name":"acme-sensor","version":"1.0.0","grants":[],"shapes":{"Reading":{"v":"number"}},"names":[{"source":"readSensor","answers":"Reading","substitute":{"default":{"v":1}}}]}"#,
    )
    .unwrap();
    fs::write(&app, GOOD).unwrap();
    fs::write(dir.join("app.ts"), "import '@/helper';\n").unwrap();
    let tsconfig = dir.join("tsconfig.json");
    fs::write(
        &tsconfig,
        r#"{"compilerOptions":{"paths":{"@/*":["./src/*"]}}}"#,
    )
    .unwrap();
    let helper = dir.join("src/helper.ts");
    fs::write(&helper, "export {};\n").unwrap();
    fs::write(dir.join("alt/helper.ts"), "export {};\n").unwrap();

    let mut session = Session::new(&app, dir.join("app.plan"));
    let without = session.poll::<Saving>().unwrap().unwrap();
    // Editing an imported TypeScript module adds a module package to the plan.
    fs::write(&helper, "import 'acme-sensor';\n").unwrap();
    builds_as_new(&mut session, &dir);
    assert_ne!(fs::read(dir.join("app.plan")).unwrap(), without.bytes);

    // Editing `tsconfig.json` during a build whose comment-only trigger
    // publishes nothing still leaves the config change pending for the next poll.
    fs::write(&helper, "import 'acme-sensor';\n// second\n").unwrap();
    let cfg = tsconfig.clone();
    during_bake(move || {
        fs::write(cfg, r#"{"compilerOptions":{"paths":{"@/*":["./alt/*"]}}}"#).unwrap();
    });
    let bakes = BAKES.get();
    assert!(session.poll::<Saving>().is_none());
    assert_eq!(BAKES.get(), bakes + 1);
    builds_as_new(&mut session, &dir);
    assert_eq!(fs::read(dir.join("app.plan")).unwrap(), without.bytes);
}

#[test]
fn a_purchases_catalog_saved_during_or_after_a_build_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-catalog");
    let app = dir.join("app.contract");
    let catalog = dir.join("store/catalog.json");
    let valid = r#"[{"itemId":"pro","title":"Pro","type":"product","price":{"currency":"USD","value":"4.99"}}]"#;
    fs::create_dir(dir.join("store")).unwrap();
    fs::write(&app, GOOD).unwrap();
    fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"org.example.devinputs","name":"Inputs"},"purchases":{"catalog":"store/catalog.json"}}"#,
    )
    .unwrap();
    fs::write(&catalog, valid).unwrap();

    let mut session = Session::new(&app, dir.join("app.plan"));
    let path = catalog.clone();
    during_bake(move || fs::write(path, "{").unwrap());
    session.poll::<Saving>().unwrap().unwrap();
    builds_as_new(&mut session, &dir);
    fs::write(&catalog, valid).unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn a_target_crate_cargo_toml_added_during_or_after_a_build_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-target-crate");
    let app = dir.join("app.contract");
    fs::create_dir(dir.join("assets")).unwrap();
    fs::write(dir.join("assets/badge.svg"), "not svg").unwrap();
    fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"org.example.devinputs","name":"Inputs"},"host":{"web":{}}}"#,
    )
    .unwrap();
    fs::write(
        &app,
        "component App\n  view\n    image \"assets/badge.svg\" width=12 height=12 alt=\"Badge\"\n",
    )
    .unwrap();

    let mut session = Session::new(&app, dir.join("app.plan"));
    let android = dir.join("android");
    let cargo = android.join("Cargo.toml");
    let (dir_for_bake, cargo_for_bake) = (android.clone(), cargo.clone());
    during_bake(move || {
        fs::create_dir(dir_for_bake).unwrap();
        fs::write(cargo_for_bake, "").unwrap();
    });
    session.poll::<Saving>().unwrap().unwrap();
    builds_as_new(&mut session, &dir);
    fs::remove_dir_all(&android).unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn a_declared_sound_saved_during_a_build_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-sound");
    let app = dir.join("app.contract");
    let wav = dir.join("assets/ping.wav");
    fs::create_dir(dir.join("assets")).unwrap();
    // Minimal valid 1-frame, 16-bit mono 44.1 kHz RIFF/WAVE.
    let mut valid = Vec::new();
    valid.extend_from_slice(b"RIFF");
    valid.extend_from_slice(&38u32.to_le_bytes());
    valid.extend_from_slice(b"WAVEfmt ");
    valid.extend_from_slice(&16u32.to_le_bytes());
    valid.extend_from_slice(&1u16.to_le_bytes());
    valid.extend_from_slice(&1u16.to_le_bytes());
    valid.extend_from_slice(&44100u32.to_le_bytes());
    valid.extend_from_slice(&88200u32.to_le_bytes());
    valid.extend_from_slice(&2u16.to_le_bytes());
    valid.extend_from_slice(&16u16.to_le_bytes());
    valid.extend_from_slice(b"data");
    valid.extend_from_slice(&2u32.to_le_bytes());
    valid.extend_from_slice(&0i16.to_le_bytes());
    fs::write(&wav, &valid).unwrap();
    fs::write(
        &app,
        "sound \"assets/ping.wav\"\ncomponent App\n  view\n    text \"hi\"\n",
    )
    .unwrap();

    let mut session = Session::new(&app, dir.join("app.plan"));
    let path = wav.clone();
    during_bake(move || fs::write(path, b"not wav").unwrap());
    session.poll::<Saving>().unwrap().unwrap();
    builds_as_new(&mut session, &dir);
    fs::write(&wav, &valid).unwrap();
    builds_as_new(&mut session, &dir);
}

#[test]
fn a_dropped_use_file_is_no_longer_watched_and_an_icon_svg_saved_during_build_is_built_next() {
    let dir = TestDir::new("exact-dev-inputs-drop-and-icon");
    let app = dir.join("app.contract");
    let card = dir.join("card.contract");
    let svg = dir.join("assets/star.svg");
    fs::create_dir(dir.join("assets")).unwrap();
    fs::write(&card, "component Card\n  view\n    text \"card\"\n").unwrap();
    fs::write(
        &app,
        "use Card from \"./card.contract\"\ncomponent App\n  view\n    Card()\n",
    )
    .unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    session.poll::<Saving>().unwrap().unwrap();

    // Removing the `use` drops `card.contract` from the watched set.
    fs::write(
        &app,
        "component App\n  view\n    image \"symbol:icon.star\" width=16 height=16 alt=\"Star\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("app.forma"),
        "forma t\n\ntheme\n  ink = #000000\n\nicons\n  icon.star = icon(svg \"star.svg\")\n",
    )
    .unwrap();
    fs::write(
        &svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M0 0h16v16H0z"/></svg>"#,
    )
    .unwrap();
    let svg_for_bake = svg.clone();
    during_bake(move || fs::write(svg_for_bake, "not svg").unwrap());
    session.poll::<Saving>().unwrap().unwrap();
    // Icon SVG saved during the build is caught on the next poll.
    builds_as_new(&mut session, &dir);

    // Restoring the icon SVG makes it green again; editing the dropped `card.contract` does nothing.
    fs::write(
        &svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M0 0h16v16H0z"/></svg>"#,
    )
    .unwrap();
    builds_as_new(&mut session, &dir);
    let bakes = BAKES.get();
    fs::write(&card, "component Card\n  view\n    text \"unused\"\n").unwrap();
    assert!(session.poll::<Saving>().is_none());
    assert_eq!(BAKES.get(), bakes, "dropped input should not rebuild");
}

#[test]
fn design_edits_match_fresh_plans_maps_and_refusals() {
    let dir = TestDir::new("exact-dev-design-reuse");
    let app = dir.join("app.contract");
    let design = dir.join("app.forma");
    fs::write(&app, "component App\n  view\n    column transition=\"opacity dur.fast\"\n      text \"ok\" color=\"ink\"\n").unwrap();
    let mut session = Session::new(&app, dir.join("app.plan"));
    // An ordinary edit, then one the loader writes into the view itself,
    // a broken design and recovery. All edits leave the Contract untouched.
    for (ink, duration) in [
        ("#111111", "200ms"),
        ("#222222", "200ms"),
        ("#222222", "400ms"),
        ("#zzzzzz", "400ms"),
        ("#333333", "400ms"),
    ] {
        fs::write(
            &design,
            format!("forma t\n\ntheme\n  ink = {ink}\n  dur.fast = {duration}\n"),
        )
        .unwrap();
        let bakes = BAKES.get();
        builds_as_new(&mut session, &dir);
        assert_eq!(BAKES.get() > bakes, ink != "#zzzzzz");
    }
}
