//! Scheme, iframe-sandbox, and native-only prop predicates for JS row emission.

use exact_kernel::PropId;

/// Whether `src` begins with a scheme a package may serve: a lowercase word
/// that is neither a web scheme nor a host's own (LLP 1133.019 D11 item 1;
/// the bake's `HOST_SCHEMES`).
pub(super) fn package_scheme(src: &str) -> bool {
    let Some((scheme, _)) = src.split_once(':') else {
        return false;
    };
    scheme.starts_with(|c: char| c.is_ascii_lowercase())
        && scheme
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && ![
            "http", "https", "data", "blob", "app", "doc", "symbol", "asset", "file", "about",
        ]
        .contains(&scheme)
}

/// Literal `data:` iframe `src` without literal `sandbox` (deferred to `rt.js`).
pub(super) fn sandboxed_source<'a>(
    element: &str,
    props: &'a exact_kernel::SortedMap<String, String>,
) -> Option<&'a String> {
    use exact_web::host::document::{frame_navigable, navigable};
    props.get("src").filter(|v| {
        element == "iframe"
            && !props.contains_key("sandbox")
            && !navigable(v)
            && frame_navigable(v, Some(""))
    })
}

/// Native-only props carrying no web DOM representation (LLP 1105 D7, 1035.006.000 D4,
/// 1116.003 D7).
pub(crate) fn native_only_prop(id: u16) -> bool {
    matches!(
        PropId::from_wire(id),
        Some(
            PropId::AppleMagnification
                | PropId::AppleAllowsMagnification
                | PropId::AppleAllowsBackForwardNavigationGestures
                | PropId::AppleInactiveSchedulingPolicy
                | PropId::StatusBarStyle
                | PropId::StatusBarAnimation
                | PropId::SystemBarsHidden
                | PropId::GlassInteractive
                | PropId::MenuOrder
                | PropId::KeepsMenuPresented
                | PropId::Arrangement
                | PropId::Tip
                | PropId::TipMessage
                | PropId::TipImage
                | PropId::TipDone
                | PropId::DeliveryHold
                | PropId::KeyboardDoneButton
        )
    )
}
