//! What the sources' syntax refused while the rest of them was still
//! checked (`contract_syntax::Partial`): one run reports a refused line and
//! what the later passes find in the declarations around it.

use crate::CompileError;
use contract_syntax::Hidden;

impl CompileError {
    /// Keep up to `limit` first occurrences in the order they were reported.
    pub fn distinct(all: impl IntoIterator<Item = Self>, limit: usize) -> Vec<Self> {
        if limit == 0 {
            return Vec::new();
        }
        let mut seen = contract_lower::DistinctSet::default();
        let mut out = Vec::new();
        for error in all {
            let site = (
                error.id.clone(),
                error.file.clone().ok_or(error.span.source_id),
                error.span.line,
                error.span.col,
            );
            if seen.admit(site, &error.message) {
                out.push(error);
                if out.len() >= limit {
                    break;
                }
            }
        }
        debug_assert_eq!(out.len(), seen.len());
        out
    }
}

/// The syntax refusals of every source the loader read, and the names the
/// refused declarations and members declared.
#[derive(Debug, Default)]
pub(crate) struct Refused {
    pub(crate) errors: Vec<CompileError>,
    /// Refusals from the independent check for undeclared data words.
    pub(crate) data_words: Vec<CompileError>,
    /// With the source each was refused in.
    pub(crate) hidden: Vec<(u32, Hidden)>,
    /// A source whose declarations could not all be told apart: nothing after
    /// the syntax is checked.
    pub(crate) whole: bool,
}

impl Refused {
    /// Undeclared data words (collected from the merged `File`, or from parsed
    /// units when loading fails after parsing) lead the report in discovery
    /// order. Whole-file parser refusals have no parsed `File`, so no word
    /// check runs there. Syntax refusals follow, then later passes in
    /// their usual order; during syntax recovery, omit consequences of missing
    /// declarations and `type-cannot-infer`, since a refused statement may
    /// determine the type.
    pub(crate) fn join<T>(
        &self,
        result: Result<T, Vec<CompileError>>,
    ) -> Result<T, Vec<CompileError>> {
        let recovering = !self.errors.is_empty();
        if !recovering && self.data_words.is_empty() {
            return result.map_err(|all| CompileError::distinct(all, usize::MAX));
        }
        let later = if self.whole {
            Vec::new()
        } else {
            result.err().unwrap_or_default()
        };
        let all = self.data_words.iter().chain(&self.errors).cloned().chain(
            later
                .into_iter()
                .filter(|e| !recovering || (!self.hides(e) && e.id != "type-cannot-infer")),
        );
        Err(CompileError::distinct(all, usize::MAX))
    }

    /// Whether `e` reports what a refused declaration would have answered.
    pub(crate) fn hides(&self, e: &CompileError) -> bool {
        self.hidden.iter().any(|(source, h)| caused(e, *source, h))
    }
}

/// Whether `e` is a consequence of `h`'s declaration being refused: a
/// diagnostic only that declaration's kind answers, about its name, within
/// the component a member belongs to. An action passed down as an `action`
/// prop is checked where the child calls it, so what says the name is no
/// action is not held to the component.
fn caused(e: &CompileError, source: u32, h: &Hidden) -> bool {
    let passed = matches!(
        e.id.as_str(),
        "syntax-call-target" | "analyze-unknown-action" | "type-unknown-command"
    );
    if let Some((first, last)) = h.lines.filter(|_| !passed) {
        if e.span.source_id != source || !(first..=last).contains(&e.span.line) {
            return false;
        }
    }
    let (name, message) = (h.name.as_str(), &e.message);
    let member = h.component.is_some();
    let kind = |kinds: &[&str]| kinds.contains(&h.kind.as_str());
    // A `use` line's names may be of any kind.
    let declared = |kinds: &[&str]| !member && (h.kind == "use" || kind(kinds));
    // What a call of the name reaches without the declaration: the `path()`
    // intrinsic, a roster function or no function at all.
    let callable = declared(&["fn", "source"]) || member && kind(&["action"]);
    match e.id.as_str() {
        "contract-use-unknown" => {
            !member
                && message
                    .split_once("` declares no component, shape, style, function, keyframes, or timeline ")
                    .is_some_and(|(_, subject)| subject.starts_with(&format!("`{name}`;")))
        }
        "type-unknown-name" => {
            (member || declared(&["fn", "source", "shape", "routes"]))
                && message.starts_with(&format!("unknown name `{name}`"))
        }
        "type-unknown" => {
            declared(&["shape"]) && message.starts_with(&format!("unknown type `{name}`"))
        }
        "syntax-unknown-component" | "type-unknown-component" | "analyze-unknown-component" => {
            declared(&["component"]) && message.starts_with(&format!("unknown component `{name}`"))
        }
        "type-unknown-function" => {
            (callable || declared(&["shape"]))
                && message.starts_with(&format!("`{name}` is not in the stdlib roster"))
                || callable
                    && (message == &format!("declare `routes` to use `{name}`")
                        || name == "empty"
                            && message
                                == "write `[]` for an empty list; `empty()` is only a resource's `else`")
        }
        "lower-unknown-class" => {
            declared(&["style"]) && message == &format!("`class={name}`: no `style {name}` in this file")
        }
        "lower-animation-name" => {
            declared(&["keyframes"])
                && message == &format!("`animation` names `{name}`, and no `keyframes {name}` is declared")
        }
        "syntax-call-target" | "analyze-unknown-action" | "type-unknown-command" => {
            (callable || member) && message.starts_with(&format!("`{name}` is "))
        }
        "type-assign-not-state" => {
            member && kind(&["state", "mutation"]) && message.starts_with(&format!("`{name}` is "))
        }
        "type-send-not-mutation" => {
            member && kind(&["mutation"]) && message.starts_with(&format!("`{name}` is "))
        }
        "type-refresh-not-resource"
        | "type-refreshes-not-resource"
        | "type-current-argument" => {
            member && kind(&["resource"]) && message.starts_with(&format!("`{name}` is "))
        }
        "type-pending-argument" | "type-failed-argument" | "type-failure-argument" => {
            member
                && kind(&["resource", "mutation"])
                && message.starts_with(&format!("`{name}` is "))
        }
        // `path()` is the intrinsic unless a `fn path` is declared; an
        // action never replaces it. Every `route-unknown` is the intrinsic's,
        // some about the route table without naming `path`.
        "route-unknown" => name == "path" && declared(&["fn"]),
        "type-now-renamed" => {
            callable && name == "now" && message == contract_syntax::idioms::NOW_REFUSED
        }
        "type-refused-idiom" => {
            callable
                && (contract_syntax::idioms::refusal(name).is_some_and(|why| message == &why)
                    || name == "replace"
                        && message.starts_with("`replace(nav, location)` is the router's"))
        }
        // The roster function of the same name checked the call instead.
        "type-argument" => {
            name == "path"
                && declared(&["fn"])
                && message.starts_with("`path()` expects a string or number, given `")
                || callable
                    && message.starts_with("argument ")
                    && message.contains(&format!(" of `{name}` expects "))
        }
        "type-arity" => callable && message.starts_with(&format!("`{name}` takes ")),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use contract_syntax::Span;
    use std::path::PathBuf;

    #[test]
    fn the_diagnostic_limit_counts_first_occurrences() {
        let mut seed = 0x3272_u64;
        for len in 0..=128 {
            let mut input = Vec::new();
            let mut expected = Vec::<CompileError>::new();
            let mut stop = len;
            for occurrence in 0..len {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let bit = |shift: u32| ((seed >> shift) & 1) as u32;
                let error = CompileError {
                    pass: "lower",
                    id: format!("lower-test-{}", bit(59)),
                    file: Some(PathBuf::from(format!("part-{}.contract", bit(60))).into()),
                    span: Span {
                        line: 1 + bit(61),
                        col: 1 + bit(62),
                        end_col: 3 + occurrence,
                        source_id: occurrence,
                    },
                    message: format!("diagnostic {}", bit(63)),
                    related: Box::new([]),
                };
                if !expected.iter().any(|first| {
                    first.id == error.id
                        && first.file == error.file
                        && first.span.line == error.span.line
                        && first.span.col == error.span.col
                        && first.message == error.message
                }) {
                    expected.push(error.clone());
                    if expected.len() == crate::MAX_DIAGNOSTICS {
                        stop = occurrence + 1;
                    }
                }
                input.push(error);
            }
            expected.truncate(crate::MAX_DIAGNOSTICS);
            let mut consumed = 0;
            let input = input.into_iter().inspect(|_| consumed += 1);
            assert_eq!(
                CompileError::distinct(input, crate::MAX_DIAGNOSTICS),
                expected,
                "{len} diagnostics"
            );
            assert_eq!(consumed, stop, "{len} diagnostics");
        }
    }
}
