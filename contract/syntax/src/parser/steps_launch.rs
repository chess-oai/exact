//! Authored test launch lines, host rosters and preference aliases.

use super::*;

/// The hosts a test's `on` names, as the driver names them.
pub const TEST_HOSTS: [&str; 7] = ["web", "macos", "ios", "tvos", "linux", "windows", "android"];

/// The executor names `exactPage().platform` reports (`runner/src/page.rs` `Platform::name`).
pub const PLATFORMS: [&str; 10] = [
    "android", "ios", "linux", "macos", "terminal", "tvos", "web", "windows", "watchos", "headless",
];

/// The words of a test's launch lines, which a test file may also write at
/// its top level for every test in it (habits F7, calendar F13).
pub(super) const LAUNCH: [&str; 15] = [
    "size",
    "at",
    "epoch",
    "time-zone",
    "locale",
    "seed",
    "signed-in",
    "secret",
    "stored",
    "fresh",
    "before",
    "fail",
    "answer",
    "hold",
    "prefer",
];

/// A launch line's word, or `""` for any other step.
pub(super) fn launch_word(step: &Step) -> &'static str {
    match step {
        Step::Prefer { .. } => "prefer",
        Step::PreferExtension { .. } => "prefer extension",
        Step::PreferPlatform { .. } => "prefer platform",
        Step::Size { .. } => "size",
        Step::At { .. } => "at",
        Step::Epoch { .. } => "epoch",
        Step::TimeZone { .. } => "time-zone",
        Step::Locale { .. } => "locale",
        Step::Seed { .. } => "seed",
        Step::SignedIn { .. } => "signed-in",
        Step::Secret { .. } => "secret",
        Step::Stored { .. } => "stored",
        Step::Fresh { .. } => "fresh",
        Step::BeforeData { .. } => "before data",
        Step::FailFetch { .. } => "fail fetch",
        Step::FailSource { .. } => "fail source",
        Step::AnswerFetch { .. } => "answer fetch",
        Step::AnswerStream { .. } => "answer stream",
        Step::AnswerSource { .. } => "answer source",
        Step::HoldFetch { .. } => "hold fetch",
        Step::HoldSource { .. } => "hold source",
        _ => "",
    }
}

/// Whether a step is a launch line where it leads a test's steps.
pub fn is_launch(step: &Step) -> bool {
    !launch_word(step).is_empty()
}

/// File-level launch lines inherited by a test whose steps are `steps`
/// (excluding any fact overridden by the test's own leading launch lines).
pub fn inherited_launch<'a>(
    launch: &'a [Step],
    steps: &'a [Step],
) -> impl Iterator<Item = &'a Step> {
    let leading_end = steps.iter().take_while(|s| is_launch(s)).count();
    let leading = &steps[..leading_end];
    launch
        .iter()
        .filter(move |l| !leading.iter().any(|s| same_launch(s, l)))
}

/// Whether two launch lines set the same fact: `fail fetch` lines, the same
/// prefix; preferences, the same fact after resolving drive aliases.
pub fn same_launch(a: &Step, b: &Step) -> bool {
    fn fetch_rule(step: &Step) -> Option<(&str, Option<String>)> {
        match step {
            Step::FailFetch { prefix, .. } => Some((prefix, None)),
            Step::AnswerFetch { prefix, method, .. } => {
                Some((prefix, method.as_deref().map(str::to_ascii_uppercase)))
            }
            _ => None,
        }
    }
    fn hold_rule(step: &Step) -> Option<(&str, Option<String>)> {
        match step {
            Step::HoldFetch { prefix, method, .. } => {
                Some((prefix, method.as_deref().map(str::to_ascii_uppercase)))
            }
            _ => None,
        }
    }
    fn stream_rule(step: &Step) -> Option<(&str, Option<String>)> {
        match step {
            Step::AnswerStream { prefix, method, .. } => {
                Some((prefix, method.as_deref().map(str::to_ascii_uppercase)))
            }
            _ => None,
        }
    }
    fn secret_slot(step: &Step) -> Option<&str> {
        match step {
            Step::SignedIn { key, .. } => Some(key),
            Step::Secret { name, .. } => Some(name),
            _ => None,
        }
    }
    for (a, b) in [
        (fetch_rule(a), fetch_rule(b)),
        (hold_rule(a), hold_rule(b)),
        (stream_rule(a), stream_rule(b)),
    ] {
        if let (Some((prefix, method)), Some((other_prefix, other_method))) = (a, b) {
            return method == other_method && exact_grants::same_fault_prefix(prefix, other_prefix);
        }
    }
    if let (Step::FailSource { source: x, .. }, Step::FailSource { source: y, .. }) = (a, b) {
        return x == y;
    }
    if let (Step::AnswerSource { source: x, .. }, Step::AnswerSource { source: y, .. }) = (a, b) {
        return x == y;
    }
    if let (Step::HoldSource { source: x, .. }, Step::HoldSource { source: y, .. }) = (a, b) {
        return x == y;
    }
    if let (Some(x), Some(y)) = (secret_slot(a), secret_slot(b)) {
        return x == y;
    }
    if let (Step::Stored { name: x, .. }, Step::Stored { name: y, .. }) = (a, b) {
        return x == y;
    }
    if let (Step::Prefer { name: x, .. }, Step::Prefer { name: y, .. }) = (a, b) {
        return prefer_key(x) == prefer_key(y);
    }
    if let (Step::PreferExtension { key: x, .. }, Step::PreferExtension { key: y, .. }) = (a, b) {
        return x == y;
    }
    let word = launch_word(a);
    !word.is_empty() && word == launch_word(b)
}

// Match `scripts/agent-prefer.mjs`'s `preferGroups`. Unknown names, including
// module permissions, keep their exact spelling for the driver's validation.
pub(super) fn prefer_key(name: &str) -> &str {
    fn norm(name: &str) -> String {
        let letters: String = name
            .chars()
            .flat_map(char::to_lowercase)
            .filter(char::is_ascii_lowercase)
            .collect();
        letters
            .strip_prefix("prefers")
            .or_else(|| letters.strip_prefix("prefer"))
            .unwrap_or(&letters)
            .to_owned()
    }
    let normalized = norm(name);
    [
        "display-mode",
        "prefers-reduced-motion",
        "prefers-reduced-transparency",
        "prefers-contrast",
        "prefers-color-scheme",
        "color-gamut",
        "dynamic-range",
        "pointer",
        "hover",
        "any-pointer",
        "any-hover",
        "frozen",
        "visibility-state",
        "online",
        "can-share",
        "can-share-files",
        "can-share-pictures",
        "can-open-files",
        "iframe-partition",
        "has-focus",
        "keyboard-navigation",
        "bold-text",
        "root-font-size",
        "safe-area",
        "display-scale",
        "gpu-tier",
        "ask-siri",
        "posture",
        "segments",
        "gap",
        "mode",
        "extension",
        "platform",
        "midi.state",
        "midi.inputs",
        "midi.outputs",
    ]
    .into_iter()
    .find(|key| norm(key) == normalized)
    .unwrap_or(name)
}

/// `YYYY-MM-DD`, alone or before a `T` time: what the driver's epoch reads.
pub(super) fn iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 10
        && b[..10].iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
        && (b.len() == 10 || b[10] == b'T')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_fetch_defaults_and_expectations_use_canonical_prefixes() {
        let file = parse(
            r#"answer fetch "https://Api.Example:443/recipes" method GET with 201
answer fetch "https://api.example/recipes" method POST with 202

test "canonical overrides"
  answer fetch "https://api.example/recipes" method GET with 200
  expect fetch "https://Api.Example:443/recipes" method GET times == 1
"#,
        )
        .unwrap();
        let inherited: Vec<_> = inherited_launch(&file.launch, &file.tests[0].steps).collect();
        assert!(matches!(
            inherited.as_slice(),
            [Step::AnswerFetch { method: Some(method), .. }] if method == "POST"
        ));
    }

    #[test]
    fn launch_prefer_any_pointer_and_any_hover_deduplicate_near_spellings() {
        let file = parse(
            r#"prefer any-pointer "coarse fine"
prefer any-hover hover

test "override any-pointer"
  prefer anyPointer fine
  expect state ok == "ok"
"#,
        )
        .unwrap();
        let inherited: Vec<_> = inherited_launch(&file.launch, &file.tests[0].steps).collect();
        assert!(matches!(
            inherited.as_slice(),
            [Step::Prefer { name, value, .. }] if name == "any-hover" && value == "hover"
        ));
    }
}
