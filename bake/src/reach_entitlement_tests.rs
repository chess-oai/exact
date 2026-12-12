//! Rows whose entitlement takes a value that is no Boolean.

use super::{
    derive,
    tests::{app, compat},
};
use serde_json::json;

#[test]
fn cloudkit_derives_its_arrays_without_usage_strings_or_push() {
    let dir = app(&[("en", "{}")]);
    let services = "com.apple.developer.icloud-services";
    let containers = "com.apple.developer.icloud-container-identifiers";
    let environment = "com.apple.developer.icloud-container-environment";
    for target in [None, Some("iCloud.com.example.shared")] {
        let line = format!(
            "device.cloudkit{}",
            target.map_or(String::new(), |t| format!(" {t}"))
        );
        for platform in ["ios", "macos", "linux"] {
            let mut c = compat(&line);
            derive(&dir.0, platform, None, &mut c).unwrap();
            assert_eq!(c.reach["usage"], json!({}));
            assert!(c.reach.get("backgroundModes").is_none());
            if platform == "linux" {
                assert!(c.reach.get("entitlementValues").is_none());
                continue;
            }
            let keys = json!([environment, containers, services]);
            assert_eq!(
                c.reach[if platform == "ios" {
                    "entitlements"
                } else {
                    "profileEntitlements"
                }],
                keys
            );
            assert_eq!(c.reach["entitlementValues"][services], json!(["CloudKit"]));
            assert_eq!(
                c.reach["entitlementValues"][containers],
                target.map_or(json!(null), |t| json!([t]))
            );
            assert!(c.reach["entitlementValues"].get(environment).is_none());
            if platform == "ios" {
                assert_eq!(c.reach["tvOmits"], keys);
            }
        }
    }
}

#[test]
fn nfc_signs_its_formats_array_on_ios_and_leaves_tvos_out() {
    // LLP 1133.035 D15, D16 item 2.
    let dir = app(&[("en", r#"{"nfc": "Reads the tags on your books."}"#)]);
    let derive_for = |platform: &str| {
        let mut c = compat("device.nfc nfc");
        derive(&dir.0, platform, None, &mut c).unwrap();
        c.reach
    };
    let formats = "com.apple.developer.nfc.readersession.formats";
    let ios = derive_for("ios");
    assert_eq!(
        ios["usage"],
        json!({"NFCReaderUsageDescription": {"en": "Reads the tags on your books."}})
    );
    assert_eq!(ios["entitlements"], json!([formats]));
    assert_eq!(ios["entitlementValues"], json!({formats: ["TAG"]}));
    assert_eq!(
        ios["tvOmits"],
        json!(["NFCReaderUsageDescription", formats])
    );
    // Android's bake derives as `linux`.
    assert_eq!(
        derive_for("linux")["android"],
        json!(["android.permission.NFC"])
    );
    let mac = derive_for("macos");
    assert_eq!(mac["entitlements"], json!([]));
    assert!(mac.get("entitlementValues").is_none());
}

#[test]
fn sensitive_content_analysis_signs_its_array_on_ios_and_the_mac_and_leaves_tvos_out() {
    // expo/exact#708.
    let dir = app(&[("en", "{}")]);
    let derive_for = |platform: &str| {
        let mut c = compat("device.sensitive-content-analysis");
        derive(&dir.0, platform, None, &mut c).unwrap();
        c.reach
    };
    let key = "com.apple.developer.sensitivecontentanalysis.client";
    let ios = derive_for("ios");
    assert_eq!(ios["usage"], json!({}));
    assert_eq!(ios["entitlements"], json!([key]));
    assert_eq!(ios["entitlementValues"], json!({key: ["analysis"]}));
    assert_eq!(ios["tvOmits"], json!([key]));
    let mac = derive_for("macos");
    assert_eq!(mac["entitlements"], json!([]));
    assert_eq!(mac["profileEntitlements"], json!([key]));
    assert_eq!(mac["entitlementValues"], json!({key: ["analysis"]}));
    assert_eq!(derive_for("linux")["android"], json!([]));
}

/// A loopback https callback is the device's own, which no associated
/// domain names: `[::1]` with or without a port, as `127.0.0.1` and
/// `localhost` are.
#[test]
fn a_loopback_callback_claims_no_webcredentials() {
    let dir = app(&[("en", "{}")]);
    for callback in [
        "https://127.0.0.1:8443/cb",
        "https://localhost/cb",
        "https://[::1]/cb",
        "https://[::1]:8443/cb",
    ] {
        assert!(
            exact_runner::grants::parse(&format!("auth.callback {callback}")).is_ok(),
            "{callback} is a grant line"
        );
        let mut ios = compat(&format!("auth.callback {callback}"));
        derive(&dir.0, "ios", None, &mut ios).unwrap();
        assert_eq!(
            ios.reach["auth"]["associatedDomains"],
            json!([]),
            "{callback}"
        );
    }
}

#[test]
fn calls_push_derives_aps_environment_and_requires_callincoming_handler() {
    let dir = app(&[("en", r#"{"mic": "Mic.", "calls": "Voice calls."}"#)]);
    let grants = "device.microphone mic\ndevice.calls calls\ndevice.calls-push";
    let mut ios = compat(grants);
    derive(&dir.0, "ios", None, &mut ios).unwrap();
    assert_eq!(ios.reach["entitlements"], json!(["aps-environment"]));
    assert_eq!(ios.reach["tvOmits"], json!(["aps-environment"]));
    assert_eq!(ios.reach["flags"], json!(["ExactCalls", "ExactCallsPush"]));
    assert_eq!(ios.reach["backgroundModes"], json!(["audio", "voip"]));
    // A plan lacking a root `callincoming` handler from `@exact/calls` is refused.
    let plan = contract::compile("component A\n  view\n    text \"hi\"\n").unwrap();
    let mut missing = compat(grants);
    let err = derive(&dir.0, "ios", Some(&plan), &mut missing).unwrap_err();
    assert!(
        err.contains("grant-calls-push") && err.contains("callincoming"),
        "{err}"
    );
    // Android (`linux` bake platform) records `device.calls-push`, derives the `Call` service,
    // and enforces the same root `callincoming` requirement.
    let mut android = compat(grants);
    derive(&dir.0, "linux", None, &mut android).unwrap();
    assert!(
        android.reach["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["grant"] == "device.calls-push"),
        "{}",
        android.reach["rows"]
    );
    assert_eq!(
        android.reach["androidServices"]["call"]["types"],
        json!(["phoneCall", "microphone"])
    );
    let mut android_missing = compat(grants);
    let android_err = derive(&dir.0, "linux", Some(&plan), &mut android_missing).unwrap_err();
    assert!(
        android_err.contains("grant-calls-push") && android_err.contains("callincoming"),
        "{android_err}"
    );
}

// The web popup's moved return (`host.web.authCallback`) is the browser's: the AASA names no webcredentials for it,
// and the signed app asked for webcredentials:<app.origin> anyway.
#[test]
fn the_moved_web_callback_signs_no_webcredentials() {
    let dir = app(&[("en", "{}")]);
    let grants = "auth.session https://bsky.social\nauth.callback https://app.example/oauth/callback\nauth.callback https://auth.example/native";
    let mut moved = compat(grants);
    moved.inputs["webAuthCallback"] = json!("https://app.example/oauth/callback");
    derive(&dir.0, "ios", None, &mut moved).unwrap();
    assert_eq!(
        moved.reach["auth"]["associatedDomains"],
        json!(["webcredentials:auth.example"])
    );
}
