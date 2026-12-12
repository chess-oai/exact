//! A `sequence` send's `precondition` (LLP 1133.006 D2, D8; expo/exact#1588): what a call may hold, asked when the
//! call is made and before it takes its place. The binding's: the generated binding answers it at bake for a target
//! or asks the source's synchronous form in a bake serving several hosts. What this check accepts is what the
//! binding generator (`precondition` in js/bake/src/__exact_binding.mjs) accepts.
use serde_json::Value;

pub(super) const NEEDS: &str = "`precondition` is on a `sequence` send (a non-empty group) with one option of a keyed record shape, and names a source of the interface with a synchronous form (a non-empty name), no options, an answer of `types` (string[]) and `promised` (bool), and, if it names `implementationTargets`, a non-empty list of them";

/// Whether `entry`'s precondition, `value`, names a source of `interface` the binding can ask.
pub(super) fn askable(entry: &Value, interface: &Value, value: &Value) -> bool {
    let named = value.as_str().and_then(|p| {
        (interface["names"].as_array()).and_then(|names| names.iter().find(|n| n["source"] == p))
    });
    let fields = named
        .and_then(|n| n["answers"].as_str())
        .map(|shape| &interface["shapes"][shape]);
    entry["send"].is_string()
        && entry["sequence"]
            .as_str()
            .is_some_and(|group| !group.is_empty())
        && keyed_options(entry, interface) == 1
        && named.is_some_and(|n| {
            n["sync"]["name"]
                .as_str()
                .is_some_and(|name| !name.is_empty())
                && n["options"].as_object().is_none_or(|o| o.is_empty())
                && native_targets(&n["substitute"]["implementationTargets"])
        })
        && fields.is_some_and(|f| f["types"] == "string[]" && f["promised"] == "bool")
}

/// How many of `entry`'s options take a keyed record shape (`{"record": {…}}`), alone or as a list: the record whose
/// keys a target's precondition answer is derived from.
fn keyed_options(entry: &Value, interface: &Value) -> usize {
    let Some(options) = entry["options"].as_object() else {
        return 0;
    };
    options
        .values()
        .filter(|ty| {
            let name = ty
                .as_str()
                .or(ty["type"].as_str())
                .unwrap_or_default()
                .trim();
            let shape = &interface["shapes"][name.strip_suffix("[]").unwrap_or(name)];
            shape.as_object().is_some_and(|s| s.len() == 1) && shape["record"].is_object()
        })
        .count()
}

/// Whether the source's `implementationTargets`, which a failed ask's closed answer is built from, are absent (or
/// `null`, as the runner and the web host read it) or a non-empty list of names: an empty list would make that answer
/// admit everything.
fn native_targets(targets: &Value) -> bool {
    targets.is_null()
        || targets
            .as_array()
            .is_some_and(|t| !t.is_empty() && t.iter().all(Value::is_string))
}
