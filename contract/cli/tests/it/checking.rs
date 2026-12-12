//! Baseline compiler diagnostics, including imported and related locations.
//! Each batch is captured before migration; the fixture records its baseline.
//! @ref LLP 1172.019 §2 item 4.

use crate::scratch::Scratch;
use serde_json::Value;
use std::process::Command;

#[test]
fn checking_preserves_baseline_acceptance_and_diagnostic_provenance() {
    let corpus: Value = serde_json::from_str(include_str!("../fixtures/checking.json")).unwrap();
    let mut failures = Vec::new();
    for case in corpus["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let dir = Scratch::new(format!(
            "exact-checking-oracle-{}-{name}",
            std::process::id()
        ));
        let root = dir.canonicalize().unwrap();
        for (path, text) in case["files"].as_object().unwrap() {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text.as_str().unwrap()).unwrap();
        }
        let output = Command::new(env!("CARGO_BIN_EXE_contract"))
            .args([
                "build",
                root.join("app.contract").to_str().unwrap(),
                "--json",
            ])
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        // Only the temporary app directory varies. Keep every primary and
        // related file, range, message, severity and diagnostic order.
        let text = text.replace(root.to_str().unwrap(), "$APP");
        let diagnostics: Value =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}: {text}"));
        if output.status.code().map(i64::from) != case["status"].as_i64()
            || diagnostics != case["diagnostics"]
            || !output.stderr.is_empty()
        {
            failures.push(format!(
                "{name}: exit {:?}; {diagnostics:#}; stderr {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn accepted_lowering_warnings_free_places_in_text_and_leave_the_json_inventory() {
    let dir = Scratch::new(format!("exact-warning-selection-{}", std::process::id()));
    let path = dir.join("app.contract");
    let app =
        "use Icon from \"./icon.contract\"\ncomponent App\n  view\n    column\n      Icon()\n";
    let icon = "component Icon\n  view\n    column\n      text \"icon\"\n";
    let image = "      image \"symbol:sf/plus\"\n";
    let comment = "      // exact-accept lower-symbol-alias\n";
    // Both files report an alias on line seven. Only the import accepts it.
    std::fs::write(
        dir.join("icon.contract"),
        format!("{icon}\n{comment}{image}{image}"),
    )
    .unwrap();
    std::fs::write(
        &path,
        format!(
            "{app}\n{}      view align-items=\"center\"\n        text \"hello\"\n",
            format!("{image}{comment}{image}").repeat(24)
        ),
    )
    .unwrap();
    let build = |flags: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_contract"))
            .arg("build")
            .arg(&path)
            .args(flags)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        output
    };
    let json = |flags: &[&str]| {
        let output = build(flags);
        assert!(output.stderr.is_empty());
        serde_json::from_slice::<Vec<Value>>(&output.stdout).unwrap()
    };
    let all = json(&["--json"]);
    assert_eq!(all.len(), 26);
    assert_eq!(all[0]["id"], "lower-flex-on-block");
    let lines = |file: &str| {
        all.iter()
            .filter(|w| {
                w["id"] == "lower-symbol-alias" && w["file"].as_str().unwrap().ends_with(file)
            })
            .map(|w| w["line"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(lines("icon.contract"), [8]);
    assert!(lines("app.contract").contains(&7));
    assert!(json(&["--json", "--errors-only"]).is_empty());

    let text = build(&[]);
    let text = String::from_utf8(text.stderr).unwrap();
    assert_eq!(
        text.matches("warning [lower-symbol-alias]").count(),
        19,
        "{text}"
    );
    assert_eq!(text.matches("warning [lower-flex-on-block]").count(), 1);
}

/// A comment that looks like an accept and accepts nothing is a warning at
/// the word that is wrong, saying why, in the text build's limit. One that
/// accepts, one in a component the build does not use, one a frame's build
/// leaves out, and one a build for another host needs are not.
#[test]
fn an_accept_comment_that_accepts_nothing_says_why() {
    let dir = Scratch::new(format!("exact-accept-unused-{}", std::process::id()));
    let path = dir.join("app.contract");
    let plus = "      image \"symbol:sf/plus\"\n";
    let lines = [
        "use Part from \"./part.contract\"\ncomponent App\n  view\n    column\n",
        "      // exact-accept lower-symbol-alias\n",
        plus,
        "      // exact-accept lower-symbol-alias: the plus reads better\n",
        plus,
        "      // exact-accept lower-symbl-alias\n",
        plus,
        "      image \"symbol:sf/plus\" // exact-accept lower-symbol-alias\n",
        "      // exact-accept lower-symbol-alias\n\n",
        plus,
        "      // exact-accept: lower-symbol-alias\n",
        plus,
        "      // exact-accept:lower-symbol-alias\n",
        plus,
        "      // exact-accept\n      text \"a\"\n",
        "      // exact-accept lower-flex-on-block\n      text \"b\"\n",
        "      // exact-accept lower-symbol-alias as the design asks\n",
        plus,
        "      text `${`// exact-accept lower-flex-on-block`}`\n",
        "      text (\n\"a\"\n)\n      // exact-accept lower-flex-on-block\n      text \"e\"\n",
        "      Part()\n",
        "component Unused\n  view\n    // exact-accept lower-symbol-alias\n    text \"c\"\n",
    ];
    std::fs::write(&path, lines.concat()).unwrap();
    let part = "component Part\n  view\n    // exact-accept lower-symbol-alias\n    text \"d\"\n";
    std::fs::write(dir.join("part.contract"), part).unwrap();
    // Without a manifest naming the app's hosts, ids are not judged.
    let (result, warned) = contract::compile_path_all_warned(&path, false);
    result.unwrap();
    let unused = warned.iter().filter(|w| w.id == "lower-accept-unused");
    assert_eq!(unused.count(), 5, "{warned:#?}");
    let manifest = r#"{"app":{"id":"dev.t","name":"T"},"host":{"web":{},"ios":{}}}"#;
    std::fs::write(dir.join("app.json"), manifest).unwrap();
    let (result, warned) = contract::compile_path_all_warned(&path, false);
    result.unwrap();
    let said = |id: &str| {
        warned
            .iter()
            .filter(|w| w.id == id)
            .map(|w| {
                let file = w.file.as_ref().unwrap().file_name().unwrap();
                let file = file.to_str().unwrap().to_owned();
                (file, w.span.line, w.span.col, w.message.as_str())
            })
            .collect::<Vec<_>>()
    };
    let aliases: Vec<u32> = said("lower-symbol-alias").iter().map(|w| w.1).collect();
    assert_eq!(aliases, [8, 10, 11, 14, 16, 18]);
    let app = |line, col, message| ("app.contract".to_owned(), line, col, message);
    assert_eq!(
        said("lower-accept-unused"),
        [
            app(7, 23, "`lower-symbol-alias:` accepts nothing: write the id `lower-symbol-alias` with no `:`, and any reason in a comment of its own"),
            app(9, 23, "`lower-symbl-alias` accepts nothing: of the warnings a comment can accept, line 10 reports only `lower-symbol-alias`"),
            app(11, 33, "`exact-accept` after code accepts nothing: write the comment on its own line, immediately above the line it accepts"),
            app(12, 23, "`lower-symbol-alias` accepts nothing: a comment accepts warnings only on the line immediately below it, and line 13 is blank"),
            app(15, 10, "`exact-accept:` accepts nothing: write `// exact-accept` and the warning ids, separated by spaces, with no `:`"),
            app(17, 10, "`exact-accept:lower-symbol-alias` accepts nothing: write `// exact-accept` and the warning ids, separated by spaces, with no `:`"),
            app(19, 10, "`// exact-accept` names no warning id: write the ids of the warnings on line 20 after it, separated by spaces"),
            app(21, 23, "`lower-flex-on-block` accepts nothing: line 22 reports no warning a comment can accept"),
            app(29, 23, "`lower-flex-on-block` accepts nothing: line 30 reports no warning a comment can accept"),
            ("part.contract".to_owned(), 3, 21, "`lower-symbol-alias` accepts nothing: line 4 reports no warning a comment can accept"),
        ]
    );

    // A frame's build leaves the app's components out but reads its text.
    let accepted = "component App\n  view\n    column\n      // exact-accept lower-symbol-alias\n      image \"symbol:sf/plus\"\n";
    std::fs::write(&path, accepted).unwrap();
    let frame = dir.join("frames/card.contract");
    std::fs::create_dir_all(frame.parent().unwrap()).unwrap();
    std::fs::write(&frame, "component Card\n  view\n    text \"card\"\n").unwrap();
    let (result, warned) = contract::compile_frame_with_warnings(&path, &frame, false);
    result.unwrap();
    assert!(warned.is_empty(), "{warned:#?}");

    // A text build shows the first 20 warnings and counts the rest.
    let stale = "      // exact-accept lower-symbol-alias\n      text \"plain\"\n";
    let many = format!("component App\n  view\n    column\n{}", stale.repeat(21));
    std::fs::write(&path, many).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_contract"))
        .args(["build", path.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        text.matches("warning [lower-accept-unused]").count(),
        20,
        "{text}"
    );
    assert!(text.contains("… and 1 more"), "{text}");

    // Line 11 warns only in a build for Apple TV, which the manifest leaves
    // out; the comment above it accepts that warning there.
    let tvos = concat!(
        "shape Page\n  platform: string\n",
        "component App\n",
        "  resource page = exactPage() as shape Page\n",
        "  view\n",
        "    main\n",
        "      scroll id=\"page\" flex=1\n",
        "        if page.platform == \"tvos\"\n",
        "          // exact-accept lower-value-moves-reader\n",
        "          view margin-top=\"var(--exact-safe-area-inset-top)\" height=10\n",
        "        text \"Content\"\n",
    );
    std::fs::write(&path, tvos).unwrap();
    for (target, (result, warned)) in [
        ("none", contract::compile_path_all_warned(&path, false)),
        (
            "tvos",
            contract::compile_path_for_target_with_warnings(&path, "tvos", false),
        ),
    ] {
        result.unwrap();
        assert!(warned.is_empty(), "{target}: {warned:#?}");
    }
}
