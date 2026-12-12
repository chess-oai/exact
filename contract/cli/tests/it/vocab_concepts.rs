use super::{stdout, vocab};

#[test]
fn right_to_left_leads_to_the_strings_table() {
    for name in ["rtl", "dir", "right-to-left"] {
        let out = stdout(&vocab(&[name]));
        assert!(out.contains("rtl (a concept)"), "{name}: {out}");
        assert!(
            out.contains("\"strings\": { \"base\": \"ur\" }"),
            "{name}: {out}"
        );
    }
    let out = stdout(&vocab(&["direction"]));
    assert!(out.contains("`contract vocab rtl`"), "{out}");
}

#[test]
fn host_safe_area_custom_properties_look_up_the_safe_area_concept() {
    for name in [
        "--exact-safe-area-inset-top",
        "--exact-safe-area-inset-bottom",
        "--exact-safe-area-inset-left",
        "--exact-safe-area-inset-right",
        "--exact-owner-safe-area-inset-top",
        "--exact-owner-safe-area-inset-bottom",
    ] {
        let out = stdout(&vocab(&[name]));
        assert!(out.contains("safe-area (a concept)"), "{name}: {out}");
        assert!(
            out.contains("--exact-owner-safe-area-inset-"),
            "{name}: {out}"
        );
        assert!(out.contains("docs/recipes/safe-areas.md"), "{name}: {out}");
    }
    assert_eq!(vocab(&["--unknown-flag"]).status.code(), Some(2));
}
