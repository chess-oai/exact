//! @ref LLP 1019 D5 — `fontFormats`: a native binary built before WOFF2
//! faces cannot read one, and draws its family in a fallback face. A plan
//! that declares a WOFF2 face requires `["woff2"]` of a native binary
//! (`receipt.rs`), and a binary built from such a plan advertises it in
//! `compat.inputs`, so the app's id moves exactly when it declares one. The
//! compiler refuses a face whose bytes are not the format its name says, so
//! the name decides. The web leaves WOFF2 to the browser and neither
//! requires nor advertises it.

use serde_json::Value;

/// The font formats beyond TrueType and OpenType that `plan`'s faces need
/// of a binary of this platform: `["woff2"]` when one is a WOFF2 file and
/// the host is native.
pub(crate) fn required(plan: &exact_plan::Plan, platform: &str, target: &str) -> Option<Value> {
    let native = platform != "web" || target.contains("android");
    let woff2 = plan.faces.iter().any(|face| {
        std::path::Path::new(plan.str(face.source))
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("woff2"))
    });
    (native && woff2).then(|| serde_json::json!(["woff2"]))
}

/// `fontFormats` into `compat`'s inputs, and its id again, when the plan
/// that ships [`required`] it; nothing otherwise.
pub(crate) fn apply(
    compat: &mut crate::compat::Compat,
    platform: &str,
    target: &str,
    main: Option<&exact_plan::Plan>,
) {
    if let Some(formats) = main.and_then(|plan| required(plan, platform, target)) {
        compat.inputs["fontFormats"] = formats;
        compat.id = crate::compat::compatibility_digest(&compat.inputs);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use std::path::Path;

    /// An app whose one face is `file`, a copy of `fixture`.
    fn app(name: &str, file: &str, fixture: &str) -> crate::TempDir {
        let dir = crate::TempDir(
            std::env::temp_dir().join(format!("exact-font-formats-{name}-{}", std::process::id())),
        );
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(
            dir.join("app.json"),
            r#"{"app":{"id":"dev.test.fonts","name":"Fonts"},"deploy":{"store":{"windows":"0"}}}"#,
        )
        .unwrap();
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join(fixture),
            dir.join("assets").join(file),
        )
        .unwrap();
        std::fs::write(
            dir.join("app.contract"),
            format!(
                "font \"Brand\" = \"assets/{file}\"\ncomponent App\n  view\n    text \"Hi\" font-family=\"Brand\"\n"
            ),
        )
        .unwrap();
        dir
    }

    /// The issue's case: the same app with its face changed from TTF to
    /// WOFF2. On a native host the cohort's id moves by `fontFormats`
    /// alone, and the WOFF2 plan requires it, so a binary built before
    /// WOFF2 faces, or from the TTF plan, is refused the update rather than
    /// drawing the family in a fallback face. The web's id and requirements
    /// stay as they were.
    #[test]
    fn a_woff2_face_needs_a_native_binary_that_reads_one() {
        let ttf = app(
            "ttf",
            "Brand.ttf",
            "../host/woff2/fixtures/DejaVuSans-Hi.ttf",
        );
        let woff2 = app(
            "woff2",
            "Brand.woff2",
            "../host/woff2/fixtures/DejaVuSans-Hi.woff2",
        );
        let plan = contract::compile_path(&woff2.join("app.contract")).unwrap();
        for (platform, target) in [
            ("macos", "aarch64-apple-darwin"),
            ("ios", "aarch64-apple-ios"),
            ("linux", "x86_64-unknown-linux-gnu"),
            ("windows", "x86_64-pc-windows-msvc"),
            ("android", "aarch64-linux-android"),
            ("web", "wasm32-unknown-unknown"),
        ] {
            let compat = |dir: &Path| {
                let manifest = contract::Manifest::read(dir).unwrap();
                crate::compat::compatibility_id(dir, platform, target, &manifest, Some(""), false)
                    .unwrap()
            };
            let (before, after) = (compat(&ttf), compat(&woff2));
            let graph =
                crate::receipt::plan_graph(&plan.encode(), &before.inputs, target, &woff2).unwrap();
            let required = &graph["artifacts"][0]["requires"]["fontFormats"];
            if platform == "web" {
                assert_eq!(after.id, before.id, "{platform}");
                assert!(required.is_null(), "{platform}: {required}");
                continue;
            }
            assert_eq!(after.inputs["fontFormats"], json!(["woff2"]), "{platform}");
            let mut without = after.inputs.clone();
            without.as_object_mut().unwrap().remove("fontFormats");
            assert_eq!(without, before.inputs, "{platform}: nothing else differs");
            assert_ne!(after.id, before.id, "{platform}");
            assert_eq!(required, &after.inputs["fontFormats"], "{platform}");
        }
    }
}
