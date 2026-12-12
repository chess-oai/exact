//! Compiler acceptance and single-reader validation of listed `"origin": {"input": [...]}`
//! declarations (LLP 1133.002 D14, #1583).

use crate::scratch::Scratch;
use crate::source::{boxed, NoData};
use exact_kernel::Kernel;
use exact_runner::runner::read_listed;
use exact_runner::Runner;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

fn scratch(label: &str) -> Scratch {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    Scratch::new(format!(
        "exact-listed-origin-{label}-{}-{n}",
        std::process::id()
    ))
}

fn write_pkg(root: &Path, name: &str, exact_json: &str) {
    let dir = root.join("node_modules").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("package.json"),
        format!(r#"{{"name":"{name}","version":"1.0.0","exports":{{".":"./exact.json"}}}}"#),
    )
    .unwrap();
    std::fs::write(dir.join("exact.json"), exact_json).unwrap();
}

#[test]
fn compiler_accepts_valid_listed_input_declarations_and_boots_them() {
    let dir = scratch("valid");
    let app = dir.join("app.contract");

    // 1. Plain source with ["window"]
    write_pkg(
        &dir,
        "@scratch/listed",
        r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]}}]}"#,
    );
    std::fs::write(
        &app,
        "use peek from \"@scratch/listed\"\ncomponent App\n  resource r = peek() as shape string\n  view\n    text r\n",
    )
    .unwrap();
    let plan = contract::compile_path(&app).expect("valid window source compiles");
    assert_eq!(read_listed(&plan, 0).unwrap().map(|k| k.bits()), Some(1));
    assert!(Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/"
    )
    .is_ok());

    // 2. Live source with all three kinds, allowed settings, plus sibling event and answering send.
    write_pkg(
        &dir,
        "@scratch/listed",
        r#"{
            "kind": "interface",
            "name": "@scratch/listed",
            "grants": ["device.global-pointer"],
            "shapes": { "State": { "active": "bool" } },
            "names": [
                {
                    "source": "watch",
                    "live": true,
                    "answers": "State",
                    "origin": { "input": ["window", "shortcut", "pointer"] },
                    "grants": ["device.global-pointer"],
                    "substitute": { "unsupported": ["web"], "from": "watch" }
                },
                {
                    "send": "ping",
                    "answers": "bool",
                    "origin": { "input": ["shortcut", "pointer"] }
                },
                {
                    "event": "globalpointerdown",
                    "raised": "emit",
                    "on": "root",
                    "hold": 8,
                    "args": ["number"]
                }
            ]
        }"#,
    );
    std::fs::write(
        &app,
        concat!(
            "use watch, ping, globalpointerdown, State from \"@scratch/listed\"\n",
            "component App\n",
            "  resource w = watch() as shape State\n",
            "  mutation m as shape bool\n",
            "  state hits = 0\n",
            "  action go\n",
            "    send m = ping()\n",
            "  action onDown(x: number)\n",
            "    hits = x\n",
            "  view\n",
            "    column globalpointerdown=onDown\n",
            "      button \"Go\" press=go\n",
            "      text (w.active ? \"on\" : \"off\")\n",
        ),
    )
    .unwrap();
    let plan =
        contract::compile_path(&app).expect("valid multi-kind source + send + event compiles");
    let bits: Vec<(String, Option<u8>)> = (0..plan.modules.len())
        .map(|i| {
            (
                plan.str(plan.modules[i].declared).to_owned(),
                read_listed(&plan, i).unwrap().map(|k| k.bits()),
            )
        })
        .collect();
    assert!(bits.contains(&("watch".into(), Some(7))), "{bits:?}");
    assert!(bits.contains(&("ping".into(), Some(6))), "{bits:?}");
    assert!(Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/"
    )
    .is_ok());

    // 3. Implementation declaration adding `owner` and `implementationTargets`.
    let impl_dir = dir.join("node_modules/@scratch/listed/mac");
    std::fs::create_dir_all(&impl_dir).unwrap();
    std::fs::write(
        dir.join("node_modules/@scratch/listed/package.json"),
        r#"{"name":"@scratch/listed","version":"1.0.0","exports":{".":"./exact.json","./mac":"./mac/exact.json"}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("node_modules/@scratch/listed/exact.json"),
        r#"{"kind":"interface","name":"@scratch/listed","names":[]}"#,
    )
    .unwrap();
    std::fs::write(
        impl_dir.join("exact.json"),
        r#"{"kind":"implementation","implements":"@scratch/listed@^1.0.0","targets":["macos"],"names":[{"source":"macPeek","answers":"string","origin":{"input":["window"]}}]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"com.example.listed","name":"Listed"},"implementations":{"@scratch/listed":{"macos":"@scratch/listed/mac"}}}"#,
    )
    .unwrap();
    std::fs::write(
        &app,
        "use macPeek from \"@scratch/listed/mac\"\ncomponent App\n  resource r = macPeek() as shape string\n  view\n    text r\n",
    )
    .unwrap();
    let plan = contract::compile_path(&app).expect("valid implementation listed source compiles");
    assert_eq!(read_listed(&plan, 0).unwrap().map(|k| k.bits()), Some(1));
    assert!(Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/"
    )
    .is_ok());

    // 4. Scalar `"origin": "input"` stays unlisted, both on the entry and inside `substitute`.
    let _ = std::fs::remove_file(dir.join("app.json"));
    for (label, exact_json) in [
        (
            "entry scalar origin",
            r#"{"kind":"interface","name":"@scratch/scalar","names":[{"source":"read","answers":"string","origin":"input"}]}"#,
        ),
        (
            "substitute scalar origin",
            r#"{"kind":"interface","name":"@scratch/scalar","names":[{"source":"read","answers":"string","substitute":{"origin":"input"}}]}"#,
        ),
    ] {
        write_pkg(&dir, "@scratch/scalar", exact_json);
        std::fs::write(
            &app,
            "use read from \"@scratch/scalar\"\ncomponent App\n  resource r = read() as shape string\n  view\n    text r\n",
        )
        .unwrap();
        let plan = contract::compile_path(&app)
            .unwrap_or_else(|e| panic!("{label} must still compile: {e}"));
        assert_eq!(read_listed(&plan, 0), Ok(None), "{label}");
    }

    // 5. Unplaced package views (object or array spelling) do not collide with a listed source.
    std::fs::write(
        dir.join("package.json"),
        r#"{"name":"app","dependencies":{"@scratch/listed":"*"}}"#,
    )
    .unwrap();
    for (label, views_json) in [
        ("object views", r#"{"listed-box":{}}"#),
        ("array views", r#"["listed-box"]"#),
    ] {
        write_pkg(
            &dir,
            "@scratch/listed",
            &format!(
                r#"{{"kind":"interface","name":"@scratch/listed","views":{views_json},"names":[{{"source":"peek","answers":"string","origin":{{"input":["window"]}}}}]}}"#
            ),
        );
        std::fs::write(
            &app,
            "use peek from \"@scratch/listed\"\ncomponent App\n  resource r = peek() as shape string\n  view\n    text r\n",
        )
        .unwrap();
        let plan = contract::compile_path(&app)
            .unwrap_or_else(|e| panic!("unplaced {label} must compile: {e}"));
        assert_eq!(read_listed(&plan, 0).unwrap().map(|k| k.bits()), Some(1));
        assert!(Runner::boot(
            plan,
            boxed(NoData),
            Kernel::with_monospace(),
            Default::default(),
            "/"
        )
        .is_ok());
    }
}

#[test]
fn compiler_refuses_invalid_listed_spellings_and_disallowed_settings_via_single_reader() {
    let dir = scratch("invalid");
    let app = dir.join("app.contract");
    std::fs::write(
        &app,
        "use peek from \"@scratch/listed\"\ncomponent App\n  resource r = peek() as shape string\n  view\n    text r\n",
    )
    .unwrap();

    let cases: &[(&str, &str, &str)] = &[
        // Invalid `origin.input` spellings -> single reader diagnostics
        (
            "empty list",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":[]}}]}"#,
            "non-empty",
        ),
        (
            "non-array input",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":"window"}}]}"#,
            "non-empty",
        ),
        (
            "non-string entry",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":[1]}}]}"#,
            "strings",
        ),
        (
            "duplicate kind",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window","window"]}}]}"#,
            "repeated input kind `window`",
        ),
        (
            "unknown kind",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["mouse"]}}]}"#,
            "unknown input kind `mouse`",
        ),
        (
            "extra origin key",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"],"extra":true}}]}"#,
            "unexpected key `extra`",
        ),
        (
            "mixed whenAny and input",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"is":"app","whenAny":[],"input":["window"]}}]}"#,
            "unexpected key",
        ),
        (
            "mixed none and input",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"none":["tool"],"input":["window"]}}]}"#,
            "unexpected key `none`",
        ),
        (
            "smuggled listed inside substitute",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","substitute":{"origin":{"input":["window"]}}}]}"#,
            "origin",
        ),
        (
            "invalid scalar inside substitute",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","substitute":{"origin":"bogus"}}]}"#,
            "origin",
        ),
        // Disallowed row properties and settings keys -> single reader diagnostics
        (
            "foreground setting",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"foreground":true}]}"#,
            "cannot carry setting `foreground`",
        ),
        (
            "inCall setting",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"inCall":true}]}"#,
            "cannot carry setting `inCall`",
        ),
        (
            "join setting",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"join":true}]}"#,
            "cannot carry setting `join`",
        ),
        (
            "person setting",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"person":true}]}"#,
            "cannot carry setting `person`",
        ),
        (
            "when setting",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"when":{}}]}"#,
            "cannot carry setting `when`",
        ),
        (
            "withhold setting",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"withhold":["a"]}]}"#,
            "cannot carry setting `withhold`",
        ),
        (
            "kept setting",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","live":true,"answers":"string","origin":{"input":["window"]},"kept":true}]}"#,
            "cannot carry setting `kept`",
        ),
        (
            "dataOnly setting",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"contract":false}]}"#,
            "cannot carry setting `dataOnly`",
        ),
        (
            "bytes setting",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"bytes","origin":{"input":["window"]}}]}"#,
            "cannot carry setting `bytes`",
        ),
        (
            "request always",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"request":true}]}"#,
            "request `never`, got `always`",
        ),
        (
            "request when-prompt",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"request":"when-prompt"}]}"#,
            "request `never`, got `when-prompt`",
        ),
        (
            "sync alias",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"sync":{"name":"peekSync"}}]}"#,
            "cannot have sync `peekSync`",
        ),
        (
            "permission without whilePrompt or denied",
            r#"{"kind":"interface","name":"@scratch/listed","permission":{"name":"p","status":"peek"},"names":[{"source":"peek","answers":"string","origin":{"input":["window"]}}]}"#,
            "invalid `permission`",
        ),
        (
            "permission with requires",
            r#"{"kind":"interface","name":"@scratch/listed","permission":{"name":"p","denied":"NotAllowedError","whilePrompt":{"error":"NotAllowedError"},"requires":{"macos":["other"]}},"names":[{"source":"peek","answers":"string","origin":{"input":["window"]}}]}"#,
            "invalid `permission`",
        ),
        (
            "permission with choices",
            r#"{"kind":"interface","name":"@scratch/listed","permission":{"name":"p","denied":"NotAllowedError","whilePrompt":{"error":"NotAllowedError"},"choices":{"limited":{}}},"names":[{"source":"peek","answers":"string","origin":{"input":["window"]}}]}"#,
            "invalid `permission`",
        ),
        (
            "permission with wildcard name",
            r#"{"kind":"interface","name":"@scratch/listed","permission":{"name":"p.*","denied":"NotAllowedError","whilePrompt":{"error":"NotAllowedError"}},"names":[{"source":"peek","answers":"string","origin":{"input":["window"]}}]}"#,
            "invalid `permission`",
        ),
        (
            "permission status names listed row",
            r#"{"kind":"interface","name":"@scratch/listed","permission":{"name":"p","status":"peek","denied":"NotAllowedError","whilePrompt":{"error":"NotAllowedError"}},"names":[{"source":"peek","answers":"string","origin":{"input":["window"]}}]}"#,
            "invalid `permission`",
        ),
        (
            "permission list on interface",
            r#"{"kind":"interface","name":"@scratch/listed","permission":[{"name":"a","status":"st","field":"state","denied":"NotAllowedError","whilePrompt":{"error":"NotAllowedError"}},{"name":"b","status":"st","field":"b","denied":"NotAllowedError","whilePrompt":{"error":"NotAllowedError"}}],"names":[{"source":"st","answers":"string"},{"source":"peek","answers":"string","permission":"a","origin":{"input":["window"]}}]}"#,
            "cannot carry setting `permissionList`",
        ),
        (
            "object nameGrants",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"grants":{"a":"device.x"}}]}"#,
            "invalid `nameGrants`",
        ),
        (
            "from naming other",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"substitute":{"from":"other"}}]}"#,
            "invalid `from`",
        ),
        (
            "substitute answers",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]},"substitute":{"answers":"other"}}]}"#,
            "cannot carry setting `answers`",
        ),
        (
            "answerless send effect",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string"},{"send":"ping","answers":null,"origin":{"input":["window"]}}]}"#,
            "cannot carry setting `effect`",
        ),
        (
            "event with listed origin",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string"},{"event":"ev","raised":"emit","on":"root","hold":4,"origin":{"input":["window"]}}]}"#,
            "origin",
        ),
        (
            "reserved exact prefix",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string"},{"source":"exact:bad","answers":"string","origin":{"input":["window"]}}]}"#,
            "reserved",
        ),
        (
            "reserved hash",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string"},{"source":"bad#own","answers":"string","origin":{"input":["window"]}}]}"#,
            "reserved",
        ),
        (
            "built-in source name",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string"},{"source":"exactViewport","answers":"string","origin":{"input":["window"]}}]}"#,
            "built-in source `exactViewport`",
        ),
        (
            "sibling sync matches listed",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]}},{"source":"other","answers":"string","sync":{"name":"peek"}}]}"#,
            "matches sync `peek`",
        ),
        (
            "sibling names listed in substitute",
            r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]}},{"source":"other","answers":"string","substitute":{"from":"peek"}}]}"#,
            "is named by",
        ),
        (
            "interface agent word collides",
            r#"{"kind":"interface","name":"@scratch/listed","agent":{"peek":"string"},"names":[{"source":"peek","answers":"string","origin":{"input":["window"]}}]}"#,
            "cannot carry setting `agent`",
        ),
        (
            "interface substitute implementation",
            r#"{"kind":"interface","name":"@scratch/listed","substitute":"implementation","names":[{"source":"peek","answers":"string","origin":{"input":["window"]}}]}"#,
            "cannot carry setting `implementation`",
        ),
        (
            "raises inside substitute",
            r#"{"kind":"interface","name":"@scratch/listed","shapes":{"S":{"ok":"bool"}},"names":[{"source":"peek","live":true,"answers":"S","origin":{"input":["window"]},"substitute":{"raises":{"events":["ev"],"installed":"ok"}}},{"event":"ev","raised":"emit","on":"root","hold":4,"args":[]}]}"#,
            "not inside `substitute`",
        ),
        (
            "raises on non-live source",
            r#"{"kind":"interface","name":"@scratch/listed","shapes":{"S":{"ok":"bool"}},"names":[{"source":"peek","answers":"S","origin":{"input":["window"]},"raises":{"events":["ev"],"installed":"ok"}},{"event":"ev","raised":"emit","on":"root","hold":4,"args":[]}]}"#,
            "valid only on a live source",
        ),
        (
            "raises undeclared event",
            r#"{"kind":"interface","name":"@scratch/listed","shapes":{"S":{"ok":"bool"}},"names":[{"source":"peek","live":true,"answers":"S","origin":{"input":["window"]},"raises":{"events":["missing"],"installed":"ok"}}]}"#,
            "undeclared event `missing`",
        ),
        (
            "raises non-bool installed field",
            r#"{"kind":"interface","name":"@scratch/listed","shapes":{"S":{"ok":"string"}},"names":[{"source":"peek","live":true,"answers":"S","origin":{"input":["window"]},"raises":{"events":["ev"],"installed":"ok"}},{"event":"ev","raised":"emit","on":"root","hold":4,"args":[]}]}"#,
            "not a `bool` field",
        ),
    ];

    for (label, manifest, expected) in cases {
        write_pkg(&dir, "@scratch/listed", manifest);
        let err = contract::compile_path(&app).expect_err(&format!("{label} must fail"));
        assert!(
            err.message.contains(expected),
            "{label}: expected `{expected}` in `{}`",
            err.message
        );
    }

    // Cross-package collision caught on the compiled plan.
    write_pkg(
        &dir,
        "@scratch/listed",
        r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]}}]}"#,
    );
    write_pkg(
        &dir,
        "@scratch/other",
        r#"{"kind":"interface","name":"@scratch/other","names":[{"source":"watch","answers":"string","substitute":{"from":"listed.peek"}}]}"#,
    );
    std::fs::write(
        &app,
        concat!(
            "use peek from \"@scratch/listed\"\n",
            "use watch from \"@scratch/other\"\n",
            "component App\n",
            "  resource a = peek() as shape string\n",
            "  resource b = watch() as shape string\n",
            "  view\n",
            "    column\n",
            "      text a\n",
            "      text b\n",
        ),
    )
    .unwrap();
    let err = contract::compile_path(&app).expect_err("cross-package reference must fail");
    assert!(
        err.message.contains("is named by"),
        "cross-package: {}",
        err.message
    );

    // Placed package views collide for both object and array `"views"` spellings.
    std::fs::write(
        dir.join("package.json"),
        r#"{"name":"app","dependencies":{"@scratch/listed":"*"}}"#,
    )
    .unwrap();
    std::fs::write(
        &app,
        "use peek from \"@scratch/listed\"\ncomponent App\n  resource r = peek() as shape string\n  view\n    column\n      text r\n      listed-box\n",
    )
    .unwrap();
    for (label, views_json) in [
        ("placed object view", r#"{"listed-box":{}}"#),
        ("placed array view", r#"["listed-box"]"#),
    ] {
        write_pkg(
            &dir,
            "@scratch/listed",
            &format!(
                r#"{{"kind":"interface","name":"@scratch/listed","views":{views_json},"names":[{{"source":"peek","answers":"string","origin":{{"input":["window"]}}}}]}}"#
            ),
        );
        let err = contract::compile_path(&app).expect_err(&format!("{label} must fail"));
        assert!(
            err.message.contains("module view"),
            "{label}: {}",
            err.message
        );
    }
}

#[test]
fn snapshot_entries_check_listed_origin_collisions() {
    let snap = scratch("snapshot-entries");
    write_pkg(
        &snap,
        "@scratch/listed",
        r#"{"kind":"interface","name":"@scratch/listed","names":[{"source":"peek","answers":"string","origin":{"input":["window"]}}]}"#,
    );
    write_pkg(
        &snap,
        "@scratch/other",
        r#"{"kind":"interface","name":"@scratch/other","names":[{"source":"watch","answers":"string","substitute":{"from":"listed.peek"}}]}"#,
    );
    std::fs::write(
        snap.join("app.ts"),
        "import { peek } from \"@scratch/listed\";\nimport { watch } from \"@scratch/other\";\nexport async function refresh() { return { peek, watch }; }\n",
    )
    .unwrap();
    std::fs::write(
        snap.join("app.contract"),
        concat!(
            "shape CardProps\n  label: string\n",
            "shape LiveState\n  label: string\n",
            "component App\n  view\n    text \"ok\"\n",
            "component Card\n  props\n    label: string\n  view\n    text label\n",
            "component Live\n  props\n    label: string\n  view\n",
            "    view slot=\"lockScreen\"\n      text label\n",
            "    view slot=\"compactLeading\"\n      text label\n",
            "    view slot=\"compactTrailing\"\n      text label\n",
            "    view slot=\"minimal\"\n      text label\n",
            "    view slot=\"expanded\"\n",
            "      view slot=\"leading\"\n        text label\n",
            "      view slot=\"trailing\"\n        text label\n",
            "      view slot=\"center\"\n        text label\n",
            "      view slot=\"bottom\"\n        text label\n",
        ),
    )
    .unwrap();
    for (label, manifest_json) in [
        (
            "widget",
            r#"{"app":{"id":"com.example.snaplisted","name":"SnapListed"},"widgets":[{"kind":"card","component":"Card","props":"CardProps","families":["systemSmall"],"refresh":"refresh","preview":{"label":"hi"}}]}"#,
        ),
        (
            "live activity",
            r#"{"app":{"id":"com.example.snaplisted","name":"SnapListed"},"live_activities":[{"kind":"live","component":"Live","state":"LiveState","preview":{"label":"hi"}}]}"#,
        ),
    ] {
        std::fs::write(snap.join("app.json"), manifest_json).unwrap();
        let manifest = contract::Manifest::read(&snap).unwrap();
        let errors = contract::snapshot::compile_entries(&snap, &manifest).expect_err(&format!(
            "{label} with cross-package listed collision must fail"
        ));
        assert!(
            errors.iter().any(|e| e.message.contains("is named by")),
            "{label}: expected cross-package collision, got {errors:?}"
        );
    }

    // Removing the colliding reference lets both widget and live activity entries compile cleanly.
    std::fs::write(
        snap.join("app.json"),
        r#"{"app":{"id":"com.example.snaplisted","name":"SnapListed"},"widgets":[{"kind":"card","component":"Card","props":"CardProps","families":["systemSmall"],"refresh":"refresh","preview":{"label":"hi"}}],"live_activities":[{"kind":"live","component":"Live","state":"LiveState","preview":{"label":"hi"}}]}"#,
    )
    .unwrap();
    let manifest = contract::Manifest::read(&snap).unwrap();
    write_pkg(
        &snap,
        "@scratch/other",
        r#"{"kind":"interface","name":"@scratch/other","names":[{"source":"watch","answers":"string"}]}"#,
    );
    let entries = contract::snapshot::compile_entries(&snap, &manifest)
        .expect("non-colliding snapshot entries compile");
    assert!(entries.contains_key("card") && entries.contains_key("live"));
}
