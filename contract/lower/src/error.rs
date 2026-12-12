//! Lowering's refusals.

use crate::media_rules::{AUTHORED_VALUE_DETAIL, CLASS_VALUE_DETAIL};
use contract_syntax::Span;

/// A typed rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LowerError {
    /// Stable id.
    pub id: &'static str,
    /// What went wrong.
    pub message: String,
    /// Where.
    pub span: Span,
}

/// Deduplicates diagnostics by `(site, message)` in first-occurrence order
/// without allocating a message string on duplicate hits.
pub struct DistinctSet<S> {
    seen: std::collections::HashMap<S, std::collections::HashSet<String>>,
    count: usize,
}

impl<S> Default for DistinctSet<S> {
    fn default() -> Self {
        Self {
            seen: std::collections::HashMap::new(),
            count: 0,
        }
    }
}

impl<S: Eq + std::hash::Hash> DistinctSet<S> {
    /// Admit `(site, message)` if unseen and report whether it is new.
    pub fn admit(&mut self, site: S, message: &str) -> bool {
        #[cfg(test)]
        tests::ADMITS.with(|n| n.set(n.get() + 1));
        let messages = self.seen.entry(site).or_default();
        if messages.contains(message) {
            return false;
        }
        let added = messages.insert(message.to_owned());
        debug_assert!(added);
        self.count += 1;
        true
    }

    /// Number of distinct diagnostics admitted so far.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether no diagnostic has been admitted yet.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
}

type SiteKey = (&'static str, u32, u32, u32);

/// Deduplicates displayed refusals in first-occurrence order.
#[derive(Default)]
pub(crate) struct ShownSet(DistinctSet<SiteKey>);

impl ShownSet {
    pub(crate) fn admit(&mut self, error: &LowerError) -> bool {
        crate::theme::with_shown_message(&error.message, |message| self.admit_shown(error, message))
    }

    fn admit_shown(&mut self, error: &LowerError, message: &str) -> bool {
        // Different class expansions can refuse the same property and query at one style row.
        let (id, detail) = match error.id {
            "lower-media-class" => ("lower-media-value", CLASS_VALUE_DETAIL),
            "lower-media-value" => ("lower-media-value", AUTHORED_VALUE_DETAIL),
            id => (id, ""),
        };
        let key = message
            .strip_suffix(detail)
            .expect("refusal has its detail");
        let span = error.span;
        self.0.admit((id, span.source_id, span.line, span.col), key)
    }

    fn len(&self) -> usize {
        self.0.len()
    }
}

/// Rewrite param tokens with `rewrite`, keeping up to `limit` first occurrences
/// and stopping as soon as the `limit`-th distinct entry is admitted.
pub(crate) fn shown_distinct(
    errors: Vec<LowerError>,
    limit: usize,
    mut rewrite: impl FnMut(&mut String),
) -> Vec<LowerError> {
    if limit == 0 {
        return Vec::new();
    }
    let mut seen = ShownSet::default();
    let mut out = Vec::with_capacity(errors.len().min(limit));
    for mut error in errors {
        rewrite(&mut error.message);
        if seen.admit_shown(&error, &error.message) {
            out.push(error);
            if out.len() >= limit {
                break;
            }
        }
    }
    debug_assert_eq!(out.len(), seen.len());
    out
}

/// Collects distinct refusals in first-occurrence order up to `limit`,
/// stopping once `limit` distinct displayed refusals are held.
pub(crate) struct Refusals {
    out: Vec<LowerError>,
    seen: ShownSet,
    limit: usize,
}

impl Refusals {
    pub(crate) fn new() -> Self {
        Self::with_limit(crate::MAX_REFUSALS)
    }

    fn with_limit(limit: usize) -> Self {
        Self {
            out: Vec::new(),
            seen: ShownSet::default(),
            limit,
        }
    }

    /// Whether `limit` distinct displayed refusals are already held.
    pub(crate) fn at_limit(&self) -> bool {
        self.out.len() >= self.limit
    }

    /// Record `error` if unseen, and report whether `limit` distinct refusals
    /// are now held.
    pub(crate) fn record(&mut self, error: LowerError) -> bool {
        if self.at_limit() {
            return true;
        }
        if self.seen.admit(&error) {
            self.out.push(error);
        }
        debug_assert_eq!(self.out.len(), self.seen.len());
        debug_assert!(self.out.len() <= self.limit);
        self.at_limit()
    }

    pub(crate) fn into_vec(self) -> Vec<LowerError> {
        self.out
    }
}

impl std::fmt::Display for LowerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} [{}] {}", self.span, self.id, self.message)
    }
}

impl From<LowerError> for Vec<LowerError> {
    fn from(e: LowerError) -> Self {
        vec![e]
    }
}

/// One refusal, as the plural result lowering returns.
pub(crate) fn err_one(id: &'static str, message: impl Into<String>, span: Span) -> Vec<LowerError> {
    vec![LowerError {
        id,
        message: message.into(),
        span,
    }]
}

pub(crate) fn err<T>(
    id: &'static str,
    message: impl Into<String>,
    span: Span,
) -> Result<T, LowerError> {
    Err(LowerError {
        id,
        message: message.into(),
        span,
    })
}

const _: () = assert!(contract_syntax::MAX_SITE_DEPTH == exact_plan::MAX_SITE_DEPTH);

/// Map a plan validation failure at the end of lowering to its diagnostic.
/// Over-limit counts take `lower-plan-too-large` and acyclic over-depth sites
/// take `lower-site-depth`, both with actionable advice; any other failure
/// stays `lower-invalid-plan`.
pub(crate) fn plan_error(error: exact_plan::PlanError, span: Span) -> LowerError {
    match &error {
        exact_plan::PlanError::BadCount { table, count }
            if *count > exact_plan::bytes::MAX_COUNT =>
        {
            LowerError {
                id: "lower-plan-too-large",
                message: format!("{error}. {}", plan_too_large_advice(table)),
                span,
            }
        }
        exact_plan::PlanError::SiteTooDeep {
            depth: Some(_), ..
        } => LowerError {
            id: "lower-site-depth",
            message: format!(
                "{error}. Flatten deeply nested wrappers or component uses, or replace a long `if` / `else if` chain with `match`"
            ),
            span,
        },
        _ => LowerError {
            id: "lower-invalid-plan",
            message: error.to_string(),
            span,
        },
    }
}

fn plan_too_large_advice(table: &str) -> &'static str {
    match table {
        "code" => {
            "Each use of a component expands its view expressions into the plan's code pool; split the app (or gallery) into smaller entries, or reduce how many places expand the largest components and `fn` calls"
        }
        "data" => {
            "Split the app into smaller entries, or move large static data out of compiled plan values"
        }
        "member_name" => {
            "Expanding a component qualifies each member name with its instance namespace; shorten that declaration's name"
        }
        "declaration_name" => {
            "Shorten that declaration's name so it stays under the plan format's limit"
        }
        "string" => {
            "Shorten the string literal or load large text from a data source or asset instead of embedding it in the plan"
        }
        "strings" | "member_names" => {
            "Each use of a component expands its members' names; split the app (or gallery) into smaller entries, or reduce how many places expand the largest components"
        }
        _ if table.starts_with("header.") => {
            "Shorten this header value so it stays under the plan format's limit"
        }
        _ => {
            "Each use of a component expands its nodes, bindings and members into the plan; split the app (or gallery) into smaller entries, or reduce how many places expand the largest components"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        pub(super) static ADMITS: Cell<usize> = const { Cell::new(0) };
    }

    fn reset_admits() {
        ADMITS.with(|n| n.set(0));
    }

    fn admits() -> usize {
        ADMITS.with(Cell::get)
    }

    fn error(message: impl Into<String>, line: u32) -> LowerError {
        LowerError {
            id: "lower-aria-action-target",
            message: message.into(),
            span: Span {
                source_id: 0,
                line,
                col: 1,
                end_col: 2,
            },
        }
    }

    struct RestoreShown(crate::theme::ShownParams);
    impl Drop for RestoreShown {
        fn drop(&mut self) {
            crate::theme::restore_shown(std::mem::take(&mut self.0));
        }
    }

    #[test]
    fn refusals_keeps_one_seen_set_across_duplicates_and_caps_at_distinct_limit() {
        let _saved = RestoreShown(crate::theme::take_shown());
        let mut refusals = Refusals::new();
        assert!(!refusals.record(error("b".repeat(8192), 1)));
        for i in 0..18 {
            assert!(!refusals.record(error(format!("m{i}"), 1)));
        }
        for _ in 0..8_000 {
            assert!(!refusals.record(error("m0", 1)));
        }
        assert_eq!(refusals.seen.len(), 19);
        assert!(refusals.record(error("final", 1)));
        reset_admits();
        assert!(refusals.record(error("ignored-past-limit", 1)));
        assert_eq!(admits(), 0);
        let out = refusals.into_vec();
        assert_eq!(out.len(), crate::MAX_REFUSALS);
        assert_eq!(out[0].message.len(), 8192);
        assert_eq!(out[1].message, "m0");
        assert_eq!(out[crate::MAX_REFUSALS - 1].message, "final");
    }

    #[test]
    fn shown_distinct_stops_indexing_at_the_twentieth_distinct_error() {
        let _saved = RestoreShown(crate::theme::take_shown());
        let out: Vec<LowerError> = (0..8_000).map(|i| error(format!("s{i}"), i + 1)).collect();
        reset_admits();
        let capped = crate::theme::shown_distinct(out, crate::MAX_REFUSALS);
        assert_eq!(admits(), crate::MAX_REFUSALS);
        assert_eq!(capped.len(), crate::MAX_REFUSALS);
        assert_eq!(capped[0].message, "s0");
        assert_eq!(capped[crate::MAX_REFUSALS - 1].message, "s19");
    }

    #[test]
    fn generated_refusal_streams_with_supersede_match_reference_oracle_and_stop_at_cap() {
        let _saved = RestoreShown(crate::theme::take_shown());
        let token = crate::params::token_name("part.contract#App", "radius");
        let param = crate::params::ParamToken {
            token: token.clone(),
            full: crate::params::full_name("part.contract#App", "radius"),
            identity: "part.contract#App".into(),
            param: contract_syntax::params::ComponentParam {
                name: "radius".into(),
                kind: "length".into(),
                default: "8px".into(),
                default_span: Span::default(),
                attrs: Vec::new(),
                span: Span::default(),
            },
            package: None,
            root: None,
        };
        crate::theme::set_shown(vec![param.clone()]);
        let shown_index = crate::params::Shown::new(&[param]);
        let naive = |all: &[LowerError], limit: usize| -> (Vec<LowerError>, usize) {
            let mut expected = Vec::<LowerError>::new();
            let mut inspected = all.len();
            for (idx, item) in all.iter().enumerate() {
                let mut e = item.clone();
                if e.message.contains(crate::params::PREFIX) {
                    e.message = shown_index.text(&e.message);
                }
                if !expected.iter().any(|first| {
                    first.id == e.id
                        && first.span.source_id == e.span.source_id
                        && first.span.line == e.span.line
                        && first.span.col == e.span.col
                        && first.message == e.message
                }) {
                    expected.push(e);
                    if expected.len() == limit {
                        inspected = idx + 1;
                        break;
                    }
                }
            }
            (expected, inspected)
        };

        let mut seed = 0x3272_0008_u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            seed
        };
        let target_ids = [
            "lower-aria-action-target",
            "lower-attr-value",
            "lower-transform-drag-handlers",
        ];

        for case in 0..128 {
            let pre_len = (next() % 80) as usize;
            let rec_len = (next() % 120) as usize;
            let later_len = (next() % 60) as usize;
            let alphabet = 1 + (next() % 28) as usize;
            let make_target = |n: u64| {
                let sym = (n as usize) % alphabet;
                let message = match sym {
                    0 if (n >> 8) & 1 == 0 => format!("x-{token}"),
                    0 => "x-part.contract#App.radius".to_string(),
                    k => format!("msg-{k}"),
                };
                LowerError {
                    id: target_ids[((n >> 16) as usize) % target_ids.len()],
                    message,
                    span: Span {
                        source_id: ((n >> 24) & 1) as u32,
                        line: 1 + ((n >> 25) & 3) as u32,
                        col: 1 + ((n >> 27) & 1) as u32,
                        end_col: 2 + ((n >> 28) & 7) as u32,
                    },
                }
            };
            let preexisting: Vec<LowerError> = (0..pre_len)
                .map(|_| {
                    let n = next();
                    if (n & 1) == 0 {
                        // Provisional style refusal at a swipe-attribute span (lines 100..130).
                        let slot = 100 + ((n >> 8) % 30) as u32;
                        LowerError {
                            id: "lower-unknown-attr",
                            message: format!("style S{slot} has no attribute `swipe-flick`"),
                            span: Span {
                                source_id: 0,
                                line: slot,
                                col: 3,
                                end_col: 14,
                            },
                        }
                    } else {
                        make_target(n)
                    }
                })
                .collect();
            let recorded: Vec<LowerError> = (0..rec_len).map(|_| make_target(next())).collect();
            let later: Vec<LowerError> = (0..later_len)
                .map(|_| {
                    let n = next();
                    if (n & 1) == 0 {
                        let slot = 100 + ((n >> 8) % 30) as u32;
                        LowerError {
                            id: "lower-swipe-direction",
                            message: "`swipe-flick` needs `swipe=action`".into(),
                            span: Span {
                                source_id: 0,
                                line: slot,
                                col: 3,
                                end_col: 14,
                            },
                        }
                    } else {
                        make_target(n)
                    }
                })
                .collect();

            let mut oracle_all = preexisting.clone();
            oracle_all.extend(recorded.iter().cloned());
            oracle_all.extend(later.iter().cloned());
            crate::handlers::swipe::supersede(&mut oracle_all);
            let (expected, _) = naive(&oracle_all, crate::MAX_REFUSALS);
            let (_, expected_rec_admits) = naive(&recorded, crate::MAX_REFUSALS);

            reset_admits();
            let mut refusals = Refusals::new();
            for item in &recorded {
                if refusals.record(item.clone()) {
                    break;
                }
            }
            assert_eq!(
                admits(),
                expected_rec_admits,
                "case {case}: target collector must stop at cap"
            );
            let mut all = preexisting;
            all.extend(refusals.into_vec());
            all.extend(later);
            crate::handlers::swipe::supersede(&mut all);
            let (_, expected_final_admits) = naive(&all, crate::MAX_REFUSALS);
            reset_admits();
            let actual = crate::theme::shown_distinct(all, crate::MAX_REFUSALS);
            assert_eq!(
                admits(),
                expected_final_admits,
                "case {case}: shown_distinct must stop at cap"
            );
            assert_eq!(actual, expected, "case {case}");
        }
    }

    #[test]
    fn plan_error_maps_over_limit_counts_to_lower_plan_too_large() {
        use exact_plan::{bytes::MAX_COUNT, PlanError};
        let span = Span {
            source_id: 0,
            line: 1,
            col: 1,
            end_col: 10,
        };

        let member = plan_error(
            PlanError::BadCount {
                table: "member_names",
                count: MAX_COUNT + 37,
            },
            span,
        );
        assert_eq!(member.id, "lower-plan-too-large");
        assert_eq!(member.span, span);
        assert!(member.message.contains("expanded member names"), "{member}");
        assert!(member.message.contains("67,108,901"), "{member}");
        assert!(member.message.contains("67,108,864"), "{member}");
        assert!(member.message.contains("MAX_COUNT"), "{member}");
        assert!(member.message.contains("split the app"), "{member}");

        let code = plan_error(
            PlanError::BadCount {
                table: "code",
                count: MAX_COUNT + 1,
            },
            span,
        );
        assert_eq!(code.id, "lower-plan-too-large");
        assert!(code.message.contains("code pool"), "{code}");
        assert!(code.message.contains("67,108,865"), "{code}");
        assert!(code.message.contains("`fn` calls"), "{code}");

        let data = plan_error(
            PlanError::BadCount {
                table: "data",
                count: MAX_COUNT + 1,
            },
            span,
        );
        assert_eq!(data.id, "lower-plan-too-large");
        assert!(data.message.contains("data pool"), "{data}");

        let member_name = plan_error(
            PlanError::BadCount {
                table: "member_name",
                count: MAX_COUNT + 1,
            },
            span,
        );
        assert_eq!(member_name.id, "lower-plan-too-large");
        assert!(
            member_name.message.contains("generated member name"),
            "{member_name}"
        );
        assert!(
            member_name
                .message
                .contains("shorten that declaration's name"),
            "{member_name}"
        );

        let decl_name = plan_error(
            PlanError::BadCount {
                table: "declaration_name",
                count: MAX_COUNT + 1,
            },
            span,
        );
        assert_eq!(decl_name.id, "lower-plan-too-large");
        assert!(
            decl_name.message.contains("declaration name"),
            "{decl_name}"
        );
        assert!(
            decl_name
                .message
                .contains("Shorten that declaration's name"),
            "{decl_name}"
        );

        let string = plan_error(
            PlanError::BadCount {
                table: "string",
                count: MAX_COUNT + 1,
            },
            span,
        );
        assert_eq!(string.id, "lower-plan-too-large");
        assert!(
            string.message.contains("Shorten the string literal"),
            "{string}"
        );

        let table = plan_error(
            PlanError::BadCount {
                table: "nodes",
                count: MAX_COUNT + 1,
            },
            span,
        );
        assert_eq!(table.id, "lower-plan-too-large");
        assert!(table.message.contains("`nodes` table"), "{table}");

        let header = plan_error(
            PlanError::BadCount {
                table: "header.app_id",
                count: MAX_COUNT + 1,
            },
            span,
        );
        assert_eq!(header.id, "lower-plan-too-large");
        assert!(header.message.contains("`app_id` field"), "{header}");

        // A count within MAX_COUNT (wire shortfall) and non-BadCount errors stay lower-invalid-plan.
        let truncated = plan_error(
            PlanError::BadCount {
                table: "strings",
                count: 100,
            },
            span,
        );
        assert_eq!(truncated.id, "lower-invalid-plan");
        assert!(
            truncated
                .message
                .contains("exceeding the remaining input bytes"),
            "{truncated}"
        );

        let too_deep = plan_error(
            PlanError::SiteTooDeep {
                table: "nodes",
                row: 256,
                depth: Some(257),
            },
            span,
        );
        assert_eq!(too_deep.id, "lower-site-depth");
        assert!(
            too_deep
                .message
                .contains("view sites nest 257 levels deep (at `nodes` row 256), over the limit of 256 (MAX_SITE_DEPTH)"),
            "{too_deep}"
        );
        assert!(
            too_deep.message.contains("Flatten deeply nested"),
            "{too_deep}"
        );

        let cycle = plan_error(
            PlanError::SiteTooDeep {
                table: "nodes",
                row: 0,
                depth: None,
            },
            span,
        );
        assert_eq!(cycle.id, "lower-invalid-plan");
        assert!(
            cycle
                .message
                .contains("site parent links form a cycle at `nodes` row 0"),
            "{cycle}"
        );
    }
}
