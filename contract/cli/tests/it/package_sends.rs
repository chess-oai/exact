//! A package's component sends through its own package's module, and no other
//! (LLP 1035.005.004 D6, D7).

use contract::CompileError;
use std::path::PathBuf;

/// A scratch app with the package `@scratch/comments`, which a test's
/// component is in, and `@scratch/other`.
struct App(PathBuf);

impl App {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("exact-package-sends-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = Self(dir);
        app.package(
            "comments",
            r#"{"source": "commentsLoad", "options": {"post": "string"}, "answers": "Thread"},
    {"send": "commentsPost", "options": {"post": "string"}, "answers": "Thread"},
    {"send": "commentsSeen", "options": {"post": "string"}, "answers": null},
    {"send": "ping", "options": {"post": "string"}, "answers": null}"#,
        );
        app.package(
            "other",
            r#"{"source": "otherLoad", "options": {"post": "string"}, "answers": "Thread"},
    {"send": "otherPost", "options": {"post": "string"}, "answers": "Thread"},
    {"send": "otherSeen", "options": {"post": "string"}, "answers": null},
    {"send": "ping", "options": {"post": "string"}, "answers": null}"#,
        );
        app.write(
            "app/app.contract",
            "use Comments from \"@scratch/comments/ui\"\ncomponent App\n  view\n    Comments(post=\"p1\")\n",
        );
        app
    }

    fn write(&self, name: &str, source: &str) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
    }

    fn package(&self, name: &str, names: &str) {
        let at = format!("app/node_modules/@scratch/{name}");
        self.write(
            &format!("{at}/package.json"),
            &format!(
                r#"{{"name":"@scratch/{name}","version":"1.0.0","exports":{{".":"./exact.json","./ui":{{"contract":"./ui.contract"}}}}}}"#
            ),
        );
        self.write(
            &format!("{at}/exact.json"),
            &format!(
                r#"{{
  "kind": "interface", "name": "@scratch/{name}", "version": "1.0.0",
  "shapes": {{"Thread": {{"count": "number"}}}},
  "names": [{names}]
}}"#
            ),
        );
    }

    /// Compiles the app with a `Comments` whose file has `uses`, whose body
    /// starts with `declarations` and whose `submit` action is `body`.
    fn compile(&self, uses: &str, declarations: &str, body: &str) -> Result<(), CompileError> {
        self.write(
            "app/node_modules/@scratch/comments/ui.contract",
            &format!(
                "{uses}\ncomponent Comments\n  props\n    post: string\n  {declarations}\n  state busy: bool = false\n  action submit\n    {body}\n  view\n    button press=submit\n      text \"Post\"\n"
            ),
        );
        contract::compile_path(&self.0.join("app/app.contract")).map(|_| ())
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const POSTED: &str = "mutation posted as shape Thread";

#[test]
fn a_package_component_sends_through_its_own_packages_sends() {
    let app = App::new("own");
    let uses = "use commentsPost, commentsSeen, Thread from \"@scratch/comments\"";
    for body in [
        "send posted = commentsPost(post=post)",
        // Nested in the action's control flow.
        "if busy\n      busy = false\n    else\n      send posted = commentsPost(post=post)",
        // One that answers nothing is a statement (LLP 1133.004 D5).
        "commentsSeen(post=post)",
    ] {
        app.compile(uses, POSTED, body)
            .unwrap_or_else(|e| panic!("{body}: {e}"));
    }
    // Renamed by its `use`.
    app.compile(
        "use commentsPost as publish, Thread from \"@scratch/comments\"",
        POSTED,
        "send posted = publish(post=post)",
    )
    .unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_package_component_sends_through_no_other_module() {
    let app = App::new("foreign");
    let undeclared = "which `@scratch/comments`'s module does not declare";
    let declare =
        |name: &str| format!("Declare `{name}` in `@scratch/comments`'s `exact.json`, or make");
    let other = format!("`@scratch/other`'s `otherPost`, {undeclared}");
    for (uses, declarations, body, call, asked, repair) in [
        (
            "use Thread from \"@scratch/comments\"",
            POSTED,
            "send posted = appPost(post)",
            "send posted = appPost(…)",
            format!("`appPost`, {undeclared}"),
            declare("appPost"),
        ),
        (
            "use otherPost, Thread from \"@scratch/other\"",
            POSTED,
            "send posted = otherPost(post=post)",
            "send posted = otherPost(…)",
            other.clone(),
            declare("otherPost"),
        ),
        // Renamed by its `use`: the call as written, the send as declared.
        (
            "use otherPost as publish, Thread from \"@scratch/other\"",
            POSTED,
            "send posted = publish(post=post)",
            "send posted = publish(…)",
            other,
            declare("otherPost"),
        ),
        // Its package's send, without the `use` that makes it the module's.
        (
            "use Thread from \"@scratch/comments\"",
            POSTED,
            "send posted = commentsPost(post)",
            "send posted = commentsPost(…)",
            "`commentsPost`, which no `use` makes `@scratch/comments`'s own".to_owned(),
            "Use `@scratch/comments`'s own `commentsPost`, or make".to_owned(),
        ),
        // A resource's refusal reads the same way.
        (
            "use otherLoad as load, Thread from \"@scratch/other\"",
            "resource thread = load(post=post) as shape Thread",
            "busy = true",
            "resource thread = load(…)",
            format!("`@scratch/other`'s `otherLoad`, {undeclared}"),
            declare("otherLoad"),
        ),
    ] {
        let e = app.compile(uses, declarations, body).unwrap_err();
        assert_eq!(e.id, "type-package-source", "{e}");
        assert_eq!(
            e.message,
            format!("`Comments` comes from the package `@scratch/comments`, and its `{call}` asks {asked}: a package's component owns requests only to its own package's sources, which the app grants. {repair} the request in the app and pass `Comments` its answer as a prop")
        );
    }
}

#[test]
fn a_package_components_bare_send_stays_in_its_own_package() {
    let app = App::new("foreign-bare");
    for (uses, name) in [
        ("use otherSeen from \"@scratch/other\"", "otherSeen"),
        // Renamed twice: the refusal quotes the name the call wrote.
        (
            "use otherSeen as markSeen, otherSeen as last from \"@scratch/other\"",
            "markSeen",
        ),
    ] {
        for body in [
            format!("{name}(post=post)"),
            format!("if busy\n      busy = false\n    else\n      {name}(post=post)"),
            format!("match some(post)\n      case some(p)\n        {name}(post=p)\n      case none\n        busy = false"),
        ] {
            let e = app.compile(uses, "", &body).unwrap_err();
            assert_eq!(e.id, "type-package-source", "{body}: {e}");
            assert!(
                e.message.starts_with(&format!("`Comments` comes from the package `@scratch/comments`, and its `{name}(…)` asks `@scratch/other`'s `otherSeen`")),
                "{e}"
            );
            assert!(
                e.message
                    .contains("Declare `otherSeen` in `@scratch/comments`'s `exact.json`"),
                "{e}"
            );
            assert!(e.message.ends_with("an action prop that sends it"), "{e}");
        }
    }
    app.compile(
        "use commentsSeen as markSeen from \"@scratch/comments\"",
        "action local\n    busy = true",
        "local()\n    markSeen(post=post)",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    // Both packages declare `ping` and the app has a `Comments` of its own, so
    // the loader generates a name for one of each (`ping__exact`,
    // `Comments__ui`): the refusal shows neither, and its repair is the
    // package's own `ping`.
    app.write(
        "app/app.contract",
        r#"use Comments as PackageComments from "@scratch/comments/ui"
component App
  view
    PackageComments(post="p1")
component Comments
  view
    text "Local comments"
"#,
    );
    let e = app
        .compile(
            "use ping as mine from \"@scratch/comments\"\nuse ping from \"@scratch/other\"",
            "",
            "mine(post=post)\n    ping(post=post)",
        )
        .unwrap_err();
    assert_eq!(e.id, "type-package-source", "{e}");
    assert_eq!((e.span.line, e.span.col), (10, 5), "{e}");
    assert!(
        e.message.starts_with("`Comments` comes from the package `@scratch/comments`, and its `ping(…)` asks `@scratch/other`'s `ping`, not `@scratch/comments`'s own: "),
        "{e}"
    );
    assert!(
        e.message.ends_with("Use `@scratch/comments`'s own `ping`, or make the request in the app and pass `Comments` an action prop that sends it"),
        "{e}"
    );
    assert!(!e.message.contains("__"), "{e}");
    // Only data code calls a `"contract": false` send: its own package's
    // `ping` then fits no call, and an interface declares a name once.
    app.package(
        "comments",
        r#"{"send": "ping", "options": {"post": "string"}, "answers": null, "contract": false}"#,
    );
    let e = app
        .compile(
            "use Thread from \"@scratch/comments\"\nuse ping from \"@scratch/other\"",
            "",
            "ping(post=post)",
        )
        .unwrap_err();
    assert!(
        e.message.ends_with("which the app grants. Make the request in the app and pass `Comments` an action prop that sends it"),
        "{e}"
    );
    // Apply the diagnostic's repair: the app sends through an action prop.
    app.write(
        "app/node_modules/@scratch/comments/ui.contract",
        "component Comments\n  props\n    post: string\n    seen: action\n  action submit\n    seen()\n  view\n    button press=submit\n      text post\n",
    );
    app.write(
        "app/app.contract",
        "use Comments from \"@scratch/comments/ui\"\nuse otherSeen from \"@scratch/other\"\ncomponent App\n  action seen\n    otherSeen(post=\"p1\")\n  view\n    Comments(post=\"p1\", seen=seen)\n",
    );
    contract::compile_path(&app.0.join("app/app.contract")).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_package_components_request_matches_the_kind_its_module_declares() {
    let app = App::new("kind");
    let uses = "use commentsLoad, commentsPost, commentsSeen, Thread from \"@scratch/comments\"";
    for (declarations, body, id) in [
        (
            "resource thread = commentsPost(post=post) as shape Thread",
            "busy = true",
            "contract-module-kind",
        ),
        (
            POSTED,
            "send posted = commentsLoad(post=post)",
            "contract-module-kind",
        ),
        (
            POSTED,
            "send posted = commentsSeen(post=post)",
            "contract-module-answers",
        ),
    ] {
        let e = app.compile(uses, declarations, body).unwrap_err();
        assert_eq!(e.id, id, "{e}");
    }
    // Renamed imports (`use X as Y`) write the file's written name in the example call.
    let renamed = "use commentsLoad as fetchComments, commentsPost as publish, commentsSeen as markSeen, Thread from \"@scratch/comments\"";
    for (declarations, body, id, expected_call) in [
        (
            "",
            "publish(post=post)",
            "contract-module-kind",
            "`send m = publish(…)`",
        ),
        (
            "resource thread = publish(post=post) as shape Thread",
            "busy = true",
            "contract-module-kind",
            "`send m = publish(…)`",
        ),
        (
            POSTED,
            "send posted = fetchComments(post=post)",
            "contract-module-kind",
            "`resource r = fetchComments(…) as shape …`",
        ),
        (
            "",
            "fetchComments(post=post)",
            "contract-module-kind",
            "`resource r = fetchComments(…) as shape …`",
        ),
        (
            POSTED,
            "send posted = markSeen(post=post)",
            "contract-module-answers",
            "`markSeen(…)`",
        ),
    ] {
        let e = app.compile(renamed, declarations, body).unwrap_err();
        assert_eq!(e.id, id, "{e}");
        assert!(
            e.message.contains(expected_call),
            "expected {expected_call} in: {e}"
        );
    }
}

#[test]
fn repeated_package_component_reports_declared_name_not_generated_name() {
    let app = App::new("repeated-pkg-owner");
    app.write(
        "app/node_modules/@scratch/comments/ui.contract",
        "use commentsLoad, Thread from \"@scratch/comments\"\ncomponent Comments\n  props\n    post: string\n  resource thread = commentsLoad(post=post) as shape Thread\n  view\n    text `${thread.count}`\n",
    );
    app.write(
        "app/app.contract",
        r#"use Comments as PackageComments from "@scratch/comments/ui"
component App
  state posts = ["p1", "p2"]
  view
    column
      for p in posts key=p
        PackageComments(post=p)
component Comments
  view
    text "Local comments"
"#,
    );
    let e = contract::compile_path(&app.0.join("app/app.contract")).unwrap_err();
    assert_eq!(e.id, "type-child-resource", "{e}");
    assert!(
        e.message.contains("`Comments` declares `resource thread`"),
        "{e}"
    );
    assert!(
        e.message
            .contains("resource commentsThread = commentsLoad(x) for x in"),
        "{e}"
    );
    assert!(!e.message.contains("__"), "{e}");
}

#[test]
fn same_named_foreign_source_and_send_are_refused_in_either_use_order() {
    let app = App::new("same-name-order");
    app.package(
        "comments",
        r#"{"source": "load", "options": {"post": "string"}, "answers": "Thread"},
    {"source": "sharedSend", "options": {"post": "string"}, "answers": "Thread"},
    {"source": "sharedEffect", "options": {"post": "string"}, "answers": "Thread"}"#,
    );
    app.package(
        "other",
        r#"{"source": "load", "options": {"post": "string"}, "answers": "Thread"},
    {"send": "sharedSend", "options": {"post": "string"}, "answers": "Thread"},
    {"send": "sharedEffect", "options": {"post": "string"}, "answers": null}"#,
    );
    let orders = |other_use: &str, own_use: &str| {
        [
            format!("{other_use}\n{own_use}"),
            format!("{own_use}\n{other_use}"),
        ]
    };

    // Foreign source whose declared name matches own package's source: refused identically in both `use` orders.
    let mut read_messages = Vec::new();
    for uses in orders(
        r#"use load as remote, Thread as OtherThread from "@scratch/other""#,
        r#"use Thread from "@scratch/comments""#,
    ) {
        let e = app
            .compile(
                &uses,
                "resource thread = remote(post=post) as shape OtherThread",
                "busy = true",
            )
            .unwrap_err();
        assert_eq!(e.id, "type-package-source", "{uses}: {e}");
        assert!(
            e.message
                .contains("asks `@scratch/other`'s `load`, not `@scratch/comments`'s own"),
            "{uses}: {e}"
        );
        assert!(
            e.message
                .contains("Use `@scratch/comments`'s own `load`, or make"),
            "{uses}: {e}"
        );
        read_messages.push(e.message);
    }
    assert_eq!(read_messages[0], read_messages[1]);

    // Own source name written without `use` is an app source, not the package's own.
    let no_use = app
        .compile(
            r#"use Thread from "@scratch/comments""#,
            "resource thread = load(post) as shape Thread",
            "busy = true",
        )
        .unwrap_err();
    assert_eq!(no_use.id, "type-package-source", "{no_use}");
    assert!(
        no_use
            .message
            .contains("asks `load`, which no `use` makes `@scratch/comments`'s own"),
        "{no_use}"
    );

    // Foreign answering send whose declared name matches own package's source: refused identically in both `use` orders.
    let mut send_messages = Vec::new();
    for uses in orders(
        r#"use sharedSend as remote, Thread as OtherThread from "@scratch/other""#,
        r#"use Thread from "@scratch/comments""#,
    ) {
        let e = app
            .compile(
                &uses,
                "mutation posted as shape OtherThread",
                "send posted = remote(post=post)",
            )
            .unwrap_err();
        assert_eq!(e.id, "type-package-source", "{uses}: {e}");
        assert!(
            e.message
                .contains("asks `@scratch/other`'s `sharedSend`, not `@scratch/comments`'s own"),
            "{uses}: {e}"
        );
        send_messages.push(e.message);
    }
    assert_eq!(send_messages[0], send_messages[1]);

    // Foreign no-answer send (statement) whose declared name matches own package's source: refused in both `use` orders.
    let mut effect_messages = Vec::new();
    for uses in orders(
        r#"use sharedEffect as remote from "@scratch/other""#,
        r#"use Thread from "@scratch/comments""#,
    ) {
        let e = app.compile(&uses, "", "remote(post=post)").unwrap_err();
        assert_eq!(e.id, "type-package-source", "{uses}: {e}");
        assert!(
            e.message
                .contains("asks `@scratch/other`'s `sharedEffect`, not `@scratch/comments`'s own"),
            "{uses}: {e}"
        );
        effect_messages.push(e.message);
    }
    assert_eq!(effect_messages[0], effect_messages[1]);

    // Using own package's `load` still succeeds in either `use` order even when `@scratch/other`'s `load` is also imported.
    for uses in orders(
        r#"use load as remote from "@scratch/other""#,
        r#"use load as ownLoad, Thread from "@scratch/comments""#,
    ) {
        app.compile(
            &uses,
            "resource thread = ownLoad(post=post) as shape Thread",
            "busy = true",
        )
        .unwrap_or_else(|e| panic!("{uses}: {e}"));
    }
}
