//! The id a TypeScript module is baked with (LLP 1030 D2, LLP 1030.008 D2): `app.json`'s when `app.ts` names none,
//! the app or under a variant its base, and its receipt carries it; an `app.ts` naming another app is refused.
use exact_js::Paired;
use exact_js_bake::{bake, Tools};

#[test]
fn a_module_takes_the_manifests_id_when_it_names_none_the_app_or_its_base() {
    if !exact_js::ENGINE_LINKED {
        return;
    }
    let dir = std::env::temp_dir().join(format!("exact-manifest-id-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write(
        "app.json",
        r#"{"app": {"id": "test.exact.manifest", "name": "Manifest"}}"#,
    );
    write(
        "app.contract",
        "component App\n  resource message = message() as shape string\n  view\n    text message\n",
    );
    let module = "import type { Sources, Answer } from './app.contract.d.ts';\nexport const grants = '';\nconst sources: Sources = { message: () => 'hi' };\nexport const answer: Answer = (source, args, store, storage) => sources[source](args, store, storage);\n";
    write("app.ts", module);
    let baked = bake(&dir, &Tools::default()).unwrap();
    let receipt: serde_json::Value = serde_json::from_str(&baked.receipt).unwrap();
    assert_eq!(receipt["appId"], "test.exact.manifest");
    Paired::decode(
        &baked.receipt,
        &baked.plan,
        baked.bytecode.clone(),
        "test.exact.manifest",
        "",
    )
    .unwrap();

    // Under a variant the entry reads an `appId` as `exact_runner::names_app` rules, by the cases the hosts and the
    // web build share. This binary has one test, so the selection is its own.
    write(
        "app.json",
        r#"{"app": {"id": "test.mixed", "name": "Mixed"}, "variants": {"dev": {"idSuffix": ".dev", "name": "Mixed Dev"}}}"#,
    );
    std::env::set_var("EXACT_VARIANT", "dev");
    std::env::set_var("EXACT_VARIANT_APP", &dir);
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("../../../scripts/fixtures/app-identity.json")).unwrap();
    for case in cases.as_array().unwrap() {
        if case["app"] != "test.mixed.dev" || case["base"] != "test.mixed" {
            continue;
        }
        write(
            "app.ts",
            &format!("export const appId = {};\n{module}", case["named"]),
        );
        let baked = bake(&dir, &Tools::default());
        if case["namesApp"] == true {
            let receipt: serde_json::Value =
                serde_json::from_str(&baked.unwrap_or_else(|err| panic!("{case}: {err}")).receipt)
                    .unwrap();
            assert_eq!(receipt["appId"], "test.mixed.dev", "{case}");
        } else {
            let error = baked.map(|_| ()).err().unwrap_or_else(|| panic!("{case}"));
            assert!(error.contains("AppMismatch"), "{case}: {error}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
