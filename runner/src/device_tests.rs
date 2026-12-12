use super::*;

#[test]
fn bluetooth_background_needs_bluetooth_and_has_no_purpose_of_its_own() {
    let spec = "device.bluetooth purpose.strap\ndevice.bluetooth-background";
    let grants = device_grants(spec).unwrap();
    assert_eq!(grants[0].purpose, "purpose.strap");
    assert_eq!(
        sandbox::device(grants[0].device),
        Sandbox::Keys(&["device.bluetooth"])
    );
    assert!(permissions_policy(spec).contains("bluetooth=(self)"));
    assert_eq!(grants[1].device.ios_modes, ["bluetooth-central"]);
    assert!(grants[1].purpose.is_empty());
    for bad in [
        "device.bluetooth",
        "device.bluetooth purpose.strap extra",
        "device.bluetooth-background purpose.strap",
        "device.bluetooth-background",
    ] {
        assert!(device_grants(bad).is_err(), "{bad}");
    }
    assert!(device_grants("device.bluetooth-background").unwrap_err()[0].contains("grant-needs"));
}

/// LLP 1133.002 D7: the approximate line is a row of its own, granting
/// the same web feature; an app writes it or the precise one, not both.
#[test]
fn approximate_location_is_its_own_line_and_never_beside_the_precise_one() {
    let one = "device.geolocation-approximate locationPurpose";
    assert!(granted(one, "geolocation-approximate") && !granted(one, "geolocation"));
    let policy = permissions_policy(one);
    assert_eq!(policy.matches("geolocation=").count(), 1, "{policy}");
    assert!(policy.contains("geolocation=(self)"), "{policy}");
    let both = format!("{one}\ndevice.geolocation locationPurpose");
    let errors = device_grants(&both).unwrap_err();
    assert!(errors[0].contains("(grant-twice)"), "{errors:?}");
}

/// LLP 1133.004 §9 P2: a push line names no purpose and stands beside the
/// notifications line, whose authorization it shows under.
#[test]
fn push_needs_notifications_and_names_no_purpose() {
    let ok = device_grants("device.notifications purpose.notifications\ndevice.push").unwrap();
    let push = ok.iter().find(|g| g.device.name == "push").unwrap();
    assert!(push.purpose.is_empty());
    assert_eq!(push.device.ios_entitlements, ["aps-environment"]);
    assert_eq!(
        push.device.macos_profile,
        ["com.apple.developer.aps-environment"]
    );
    assert!(!push.device.tvos && push.device.hardened.is_none() && push.device.macos.is_empty());
    let alone = device_grants("device.push").unwrap_err();
    assert!(alone[0].contains("(grant-needs)"), "{alone:?}");
    let named = device_grants("device.notifications n\ndevice.push purpose.push").unwrap_err();
    assert!(named[0].contains("names no purpose"), "{named:?}");
}

/// LLP 1133.033 D12 (amended 2026-12-01): `device.calls-push` needs
/// `device.calls`, names no purpose, requires no `device.notifications`,
/// and derives `aps-environment` + `ExactCallsPush` on iOS only.
#[test]
fn calls_push_needs_calls_and_names_no_purpose() {
    let ok = device_grants(
        "device.microphone purpose.mic\ndevice.calls purpose.calls\ndevice.calls-push",
    )
    .unwrap();
    let calls = ok.iter().find(|g| g.device.name == "calls").unwrap();
    assert_eq!(calls.device.ios_flags, ["ExactCalls"]);
    let push = ok.iter().find(|g| g.device.name == "calls-push").unwrap();
    assert!(push.purpose.is_empty());
    assert_eq!(push.device.ios_flags, ["ExactCallsPush"]);
    assert_eq!(push.device.ios_entitlements, ["aps-environment"]);
    assert!(!push.device.tvos && push.device.macos_profile.is_empty());
    let alone = device_grants("device.calls-push").unwrap_err();
    assert!(alone[0].contains("(grant-needs)"), "{alone:?}");
    let named =
        device_grants("device.microphone m\ndevice.calls c\ndevice.calls-push purpose.push")
            .unwrap_err();
    assert!(named[0].contains("names no purpose"), "{named:?}");
}

/// LLP 1133.004.000 D5: Android's notifications line derives the runtime
/// permission and the boot permission a timed post is armed again with.
#[test]
fn notifications_derive_the_post_and_boot_permissions_on_android() {
    let grants = device_grants("device.notifications n").unwrap();
    assert_eq!(
        grants[0].device.android,
        [
            "android.permission.POST_NOTIFICATIONS",
            "android.permission.RECEIVE_BOOT_COMPLETED"
        ]
    );
}

/// LLP 1133.021 D13: background location adds to precise location, and
/// is refused without it and beside the approximate line.
#[test]
fn background_location_needs_precise_location() {
    let ok = "device.geolocation where\ndevice.geolocation-background arrival";
    assert!(granted(ok, "geolocation-background") && granted(ok, "geolocation"));
    let alone = device_grants("device.geolocation-background arrival").unwrap_err();
    assert!(alone[0].contains("(grant-needs)"), "{alone:?}");
    let approximate = "device.geolocation-approximate where\ndevice.geolocation-background arrival";
    let errors = device_grants(approximate).unwrap_err();
    assert!(
        errors.iter().any(|e| e.contains("(grant-needs)")),
        "{errors:?}"
    );
    assert!(
        errors.iter().any(|e| e.contains("(grant-conflict)")),
        "{errors:?}"
    );
}

#[test]
fn a_device_line_names_a_row_and_one_key() {
    let spec = "net.fetch https://x/\ndevice.microphone purpose.mic\ndevice.speech-recognition purpose.speech";
    let all = device_grants(spec).unwrap();
    assert_eq!(
        all.iter()
            .map(|g| (g.device.name, g.purpose))
            .collect::<Vec<_>>(),
        [
            ("microphone", "purpose.mic"),
            ("speech-recognition", "purpose.speech")
        ]
    );
    assert!(all[0].device.android.is_empty());
    assert!(granted(spec, "microphone") && !granted(spec, "camera"));
    let errors = device_grants(
        "device.lidar purpose.x\ndevice.camera\ndevice.camera \"Takes photos.\"\ndevice.microphone a b\ndevice.geolocation a\ndevice.geolocation b",
    )
    .unwrap_err();
    assert_eq!(errors.len(), 5, "{errors:?}");
    assert!(errors[0].contains("not a device grant"));
    assert!(errors[2].contains("not a literal"));
    assert!(errors[4].contains("two purposes"));
    // A row nothing asks about names no purpose (LLP 1133.017 D14).
    let quiet = device_grants("device.background-sync\ndevice.periodic-background-sync").unwrap();
    assert!(quiet.iter().all(|g| g.purpose.is_empty()));
    let errors = device_grants("device.background-fetch purpose.x").unwrap_err();
    assert!(errors[0].contains("names no purpose"), "{errors:?}");
    // LLP 1133.028 D6, D10, D13: attestation and the age range ask
    // nothing; tracking names the alert's purpose.
    let rows =
        device_grants("device.attestation\ndevice.age-range\ndevice.tracking purpose.ads").unwrap();
    assert_eq!(
        rows.iter()
            .map(|g| (g.device.name, g.purpose))
            .collect::<Vec<_>>(),
        [
            ("attestation", ""),
            ("age-range", ""),
            ("tracking", "purpose.ads")
        ]
    );
    assert!(!rows[1].device.tvos && rows[0].device.tvos && rows[2].device.tvos);
}

/// LLP 1133.001.000 D3: SharePlay names no purpose and signs Group
/// Activities' Boolean entitlement, on iOS and under a Mac profile.
#[test]
fn shareplay_signs_the_group_session_entitlement() {
    let rows = device_grants("device.shareplay").unwrap();
    let row = rows[0].device;
    assert!(rows[0].purpose.is_empty());
    assert_eq!(row.ios_entitlements, ["com.apple.developer.group-session"]);
    assert!(row.entitlement_values.is_empty(), "a Boolean");
    assert_eq!(row.macos_profile, ["com.apple.developer.group-session"]);
    assert!(!row.tvos && row.ios.is_empty() && row.macos.is_empty() && row.web.is_none());
    let errors = device_grants("device.shareplay purpose.play").unwrap_err();
    assert!(errors[0].contains("names no purpose"), "{errors:?}");
}

/// The iCloud key-value store names no purpose and signs one entitlement,
/// whose value the Apple build derives, on iOS, tvOS and under a Mac profile.
#[test]
fn icloud_kv_signs_the_key_value_store_entitlement() {
    let rows = device_grants("device.icloud-kv").unwrap();
    let row = rows[0].device;
    let key = "com.apple.developer.ubiquity-kvstore-identifier";
    assert!(rows[0].purpose.is_empty());
    assert_eq!(row.ios_entitlements, [key]);
    assert!(row.entitlement_values.is_empty(), "derived at signing");
    assert_eq!(row.macos_profile, [key]);
    assert!(row.tvos && row.ios.is_empty() && row.android.is_empty() && row.web.is_none());
    let errors = device_grants("device.icloud-kv purpose.sync").unwrap_err();
    assert!(errors[0].contains("names no purpose"), "{errors:?}");
}

#[test]
fn cloudkit_signs_one_container_without_requesting_push_or_a_purpose() {
    let keys = [
        "com.apple.developer.icloud-services",
        "com.apple.developer.icloud-container-identifiers",
        "com.apple.developer.icloud-container-environment",
    ];
    for line in [
        "device.cloudkit",
        "device.cloudkit iCloud.com.example.boards",
    ] {
        let rows = device_grants(line).unwrap();
        let row = rows[0].device;
        assert!(rows[0].purpose.is_empty());
        assert_eq!(rows[0].container, line.split_whitespace().nth(1));
        assert_eq!(row.ios_entitlements, keys);
        assert_eq!(row.macos_profile, keys);
        assert!(!row.tvos && row.ios.is_empty() && row.macos.is_empty());
        assert!(row.ios_modes.is_empty() && row.needs.is_none());
        assert_eq!(device_grants(&format!("{line}\n{line}")).unwrap().len(), 1);
    }
    let errors = device_grants(
        "device.cloudkit iCloud.com.example.one\ndevice.cloudkit iCloud.com.example.two",
    )
    .unwrap_err();
    assert!(errors[0].contains("iCloud.com.example.one"), "{errors:?}");
    assert!(errors[0].contains("iCloud.com.example.two"), "{errors:?}");
    for invalid in [
        "device.cloudkit purpose.sync",
        "device.cloudkit iCloud.",
        "device.cloudkit iCloud.com..example",
        "device.cloudkit iCloud.com.example other",
    ] {
        assert!(device_grants(invalid).is_err(), "{invalid}");
    }
}

/// expo/exact#708: Sensitive Content Analysis names no purpose and signs
/// its client entitlement, valued `["analysis"]`, on iOS and under a Mac
/// profile; not on tvOS.
#[test]
fn sensitive_content_analysis_signs_the_client_entitlement() {
    let rows = device_grants("device.sensitive-content-analysis").unwrap();
    let row = rows[0].device;
    let key = "com.apple.developer.sensitivecontentanalysis.client";
    assert!(rows[0].purpose.is_empty());
    assert_eq!(row.ios_entitlements, [key]);
    assert_eq!(row.macos_profile, [key]);
    assert_eq!(row.entitlement_values, [(key, &["analysis"][..])]);
    assert!(!row.tvos && row.ios.is_empty() && row.macos.is_empty());
    assert!(row.android.is_empty() && row.web.is_none());
    let errors = device_grants("device.sensitive-content-analysis purpose.nudity").unwrap_err();
    assert!(errors[0].contains("names no purpose"), "{errors:?}");
}

#[test]
fn health_is_two_rows_that_keep_no_answers() {
    // LLP 1069.008.000 D1, D7.
    let spec = "device.health-read purpose.read\ndevice.health-write purpose.write";
    let all = device_grants(spec).unwrap();
    assert_eq!(
        all.iter().map(|g| g.device.name).collect::<Vec<_>>(),
        ["health-read", "health-write"]
    );
    assert!(all.iter().all(|g| !g.device.tvos && g.device.web.is_none()));
    assert!(keeps_no_answers("device.health-read purpose.read"));
    assert!(!keeps_no_answers("device.microphone purpose.mic"));
    assert!(
        device_grants("device.health purpose.read purpose.write").is_err(),
        "the fork's one row with two keys"
    );
}

#[test]
fn local_network_writes_the_apple_key_and_no_web_policy() {
    let all = device_grants("device.local-network purpose.lan").unwrap();
    let row = all[0].device;
    assert_eq!(row.ios, ["NSLocalNetworkUsageDescription"]);
    assert_eq!(row.macos, ["NSLocalNetworkUsageDescription"]);
    assert!(row.web.is_none() && row.android.is_empty() && row.hardened.is_none() && row.tvos);
    assert!(!permissions_policy("device.local-network purpose.lan").contains("local"));
}

/// LLP 1178 D4: the display list's line names no purpose and turns on
/// the web's policy feature; the capture's names one and writes the Mac's key.
#[test]
fn window_management_and_screen_recording_are_desktop_lines() {
    let all = device_grants("device.window-management").unwrap();
    assert!(!all[0].device.purpose && !all[0].device.tvos);
    assert!(permissions_policy("device.window-management").contains("window-management=(self)"));
    assert!(device_grants("device.window-management purpose.screens").is_err());
    let all = device_grants("device.screen-recording purpose.shot").unwrap();
    assert_eq!(all[0].device.macos, ["NSScreenCaptureUsageDescription"]);
    assert!(all[0].device.web.is_none() && all[0].device.ios.is_empty());
    assert!(device_grants("device.screen-recording").is_err());
    let all = device_grants("device.accessibility").unwrap();
    let row = all[0].device;
    assert!(!row.purpose && !row.tvos && row.web.is_none());
    assert!(row.ios.is_empty() && row.macos.is_empty() && row.android.is_empty());
    assert!(matches!(sandbox::device(row), Sandbox::Refused(_)));
    assert!(device_grants("device.accessibility purpose.ax").is_err());
}

#[test]
fn system_audio_recording_is_a_mac_line_with_a_purpose() {
    assert!(device_grants("device.system-audio-recording").is_err());
    let all = device_grants("device.system-audio-recording purpose.tap").unwrap();
    let row = all[0].device;
    assert_eq!(row.macos, ["NSAudioCaptureUsageDescription"]);
    assert!(row.ios.is_empty() && row.android.is_empty() && !row.tvos);
    assert!(row.web.is_none() && row.hardened.is_none());
    assert_eq!(sandbox::device(row), sandbox::NONE);
}

#[test]
fn the_policy_allows_what_is_granted_and_denies_the_rest() {
    assert_eq!(
        permissions_policy("device.microphone p\ndevice.speech-recognition q"),
        "bluetooth=(), microphone=(self), camera=(), geolocation=(), midi=(), accelerometer=(), gyroscope=(), magnetometer=(), window-management=(), serial=(), hid=(), usb=()"
    );
    assert_eq!(
        permissions_policy(""),
        "bluetooth=(), microphone=(), camera=(), geolocation=(), midi=(), accelerometer=(), gyroscope=(), magnetometer=(), window-management=(), serial=(), hid=(), usb=()"
    );
}

/// LLP 1133.033 D3: the background line stands beside the capture's own.
#[test]
fn a_capture_in_the_background_needs_the_microphone_line() {
    let errors = device_grants("device.microphone-background purpose.bg").unwrap_err();
    assert!(
        errors[0].contains("needs `device.microphone <purposeKey>` beside it (grant-needs)"),
        "{errors:?}"
    );
    let both =
        device_grants("device.microphone purpose.mic\ndevice.microphone-background purpose.bg")
            .unwrap();
    let row = both[1].device;
    assert_eq!(row.ios_modes, ["audio"]);
    assert_eq!(row.ios_flags, ["ExactCapturesInBackground"]);
    assert_eq!(row.android_services, ["capture:microphone"]);
    assert!(row.web.is_none() && !row.tvos && row.macos.is_empty());
}

/// LLP 1133.013 D11: one line turns on the three sensors' features.
#[test]
fn motion_is_one_line_for_three_policy_features() {
    let policy = permissions_policy("device.motion purpose.motion");
    for feature in ["accelerometer", "gyroscope", "magnetometer"] {
        assert!(policy.contains(&format!("{feature}=(self)")), "{policy}");
    }
    assert!(policy.contains("microphone=()"), "{policy}");
}

/// LLP 1156.008.001 B2: host-owned foreground location service grant row.
#[test]
fn geolocation_service_derives_host_foreground_location_service() {
    let alone = device_grants("device.geolocation-service purpose.track").unwrap_err();
    assert!(alone[0].contains("grant-needs"), "{alone:?}");
    let conflict = device_grants(
        "device.geolocation purpose.loc\ndevice.geolocation-approximate purpose.approx\ndevice.geolocation-service purpose.track",
    )
    .unwrap_err();
    assert!(
        conflict.iter().any(|e| e.contains("grant-conflict")),
        "{conflict:?}"
    );
    let ok =
        device_grants("device.geolocation purpose.loc\ndevice.geolocation-service purpose.track")
            .unwrap();
    let row = ok[1].device;
    assert_eq!(row.name, "geolocation-service");
    assert_eq!(
        row.android,
        [
            "android.permission.FOREGROUND_SERVICE",
            "android.permission.FOREGROUND_SERVICE_LOCATION"
        ]
    );
    assert_eq!(row.android_services, ["location:location"]);
    assert_eq!(row.ios_modes, ["location"]);
    assert!(!row.tvos);
    // `geolocation-background` remains geofencing-only without FGS-location.
    let bg =
        device_grants("device.geolocation purpose.loc\ndevice.geolocation-background purpose.geo")
            .unwrap();
    assert!(bg[1].device.android_services.is_empty());
}

#[test]
fn input_kinds_map_manifest_words_to_distinct_bits() {
    assert_eq!(Input::named("window"), Some(Input::Window));
    assert_eq!(Input::named("shortcut"), Some(Input::Shortcut));
    assert_eq!(Input::named("pointer"), Some(Input::Pointer));
    for bad in ["", "Window", "mouse", "key", " window", "shortcut "] {
        assert_eq!(Input::named(bad), None, "{bad:?}");
    }
    assert_eq!(
        (
            Input::Window.bit(),
            Input::Shortcut.bit(),
            Input::Pointer.bit()
        ),
        (1, 2, 4)
    );
}

/// LLP 1133.023 D7a and LLP 1133.025 D3a: registered global shortcuts name
/// `shortcut` and outside pointer button subscriptions name `pointer`.
#[test]
fn only_the_global_shortcuts_and_pointer_lines_name_heard_input() {
    assert_eq!(
        heard_input("device.global-shortcuts"),
        Some(Input::Shortcut)
    );
    assert_eq!(heard_input("device.global-pointer"), Some(Input::Pointer));
    let named: Vec<_> = (DEVICES.iter())
        .filter(|d| d.input.is_some())
        .map(|d| d.name)
        .collect();
    assert_eq!(named, ["global-shortcuts", "global-pointer"]);
    for line in [
        "",
        "global-shortcuts",
        "global-pointer",
        "device.global-shortcut",
        "device.login-item",
        "fs.read app:/",
    ] {
        assert_eq!(heard_input(line), None, "{line:?}");
    }
}
