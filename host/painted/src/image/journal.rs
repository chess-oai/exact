//! Refusal reason formatting and per-assignment refusal journaling.
//!
//! A refusal is something the host says, never something the host consults:
//! decode, cache, reveal, wait, and draw paths never read [`RefusalJournal`].

use super::{remote, LoadEvent, View};
use exact_kernel::ViewId;
use exact_raster::{Refusal, ViewKey, SUBSCRIPTIONS};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// Maximum pending refusal lines buffered before a presenter drain: one
/// `sync_placed` pass admits at most `SUBSCRIPTIONS` views, each of which can
/// report at most one off-screen decode failure before reassignment and one
/// terminal refusal in its trailing `poll()`.
pub(super) const MAX_PENDING_LINES: usize = SUBSCRIPTIONS * 2;

/// Per-`Images` refusal journal, enabled only when a host drains it.
///
/// Standalone `Images` instances leave `enabled == false` and retain no history.
#[derive(Default)]
pub(super) struct RefusalJournal {
    enabled: bool,
    /// Last `(ViewKey, assignment)` that wrote a refusal line for each view.
    logged: BTreeMap<ViewId, (ViewKey, u64)>,
    /// Bounded pending lines awaiting [`Self::take`] by the owning presenter.
    lines: Vec<String>,
}

impl RefusalJournal {
    pub(super) fn enable(&mut self) {
        self.enabled = true;
    }

    pub(super) fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn forget(&mut self, id: ViewId) {
        self.logged.remove(&id);
    }

    pub(super) fn clear(&mut self) {
        self.logged.clear();
        self.lines.clear();
    }

    pub(super) fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
    }

    pub(super) fn fail(
        &mut self,
        events: &mut Vec<LoadEvent>,
        id: ViewId,
        view: &mut View,
        refusal: Refusal,
    ) {
        self.settle(events, id, view, refusal, None, None);
    }

    /// Journal a terminal raster refusal once per `(id, view.key, view.assignment)`
    /// using only closed-set policy reasons, then settle `view`.
    pub(super) fn settle(
        &mut self,
        events: &mut Vec<LoadEvent>,
        id: ViewId,
        view: &mut View,
        refusal: Refusal,
        budget: Option<(u64, u64)>,
        message: Option<String>,
    ) {
        let reason = refusal_reason(refusal, budget);
        self.record(id, view.key, view.assignment, &view.source, &reason);
        events.extend(view.settle(id, Some(message.unwrap_or(reason))));
    }

    /// An image given a symbol it cannot draw, in the words Apple's and the
    /// web's hosts journal it (`symbols.js`); the caller says it once per
    /// node and source.
    pub(super) fn unknown_symbol(&mut self, source: &str) {
        if self.enabled && self.lines.len() < MAX_PENDING_LINES {
            let source = journal_source(source);
            self.lines
                .push(format!("image {source} refused: unknown symbol role"));
        }
    }

    pub(super) fn note(&mut self, source: &str, reason: &str) {
        if self.enabled && self.lines.len() < MAX_PENDING_LINES {
            let redacted = journal_source(source);
            debug_assert!(!reason.is_empty() && !reason.chars().any(is_journal_control));
            self.lines.push(format!("image {redacted}: {reason}"));
        }
    }

    pub(super) fn record(
        &mut self,
        id: ViewId,
        key: ViewKey,
        assignment: u64,
        source: &str,
        reason: &str,
    ) {
        if !self.enabled {
            return;
        }
        let identity = (key, assignment);
        if self.logged.get(&id) == Some(&identity) {
            return;
        }
        if self.lines.len() >= MAX_PENDING_LINES {
            return;
        }
        let redacted = journal_source(source);
        debug_assert!(!reason.is_empty() && !reason.chars().any(is_journal_control));
        self.lines.push(format!("image {redacted}: {reason}"));
        self.logged.insert(id, identity);
        debug_assert!(self.lines.len() <= MAX_PENDING_LINES);
    }
}

/// Closed-set policy reason for a raster refusal, including exact byte counts
/// for [`Refusal::TooLarge`] when the refused demand's peak cost is known.
pub(super) fn refusal_reason(refusal: Refusal, budget: Option<(u64, u64)>) -> String {
    if refusal == Refusal::TooLarge {
        if let Some((needed_bytes, budget_bytes)) = budget {
            debug_assert!(
                needed_bytes > budget_bytes,
                "TooLarge demand must exceed session budget ({needed_bytes} <= {budget_bytes})"
            );
            return format!(
                "too large for the image budget: needs {needed_bytes} bytes, budget {budget_bytes}"
            );
        }
    }
    refusal_text(refusal).to_owned()
}

/// The core's refusal as an image's `error` says it (Apple's names).
pub(super) fn refusal_text(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Overflow => "overflow",
        Refusal::InvalidDimensions => "invalid dimensions",
        Refusal::EncodedLimit => "encoded limit",
        Refusal::HeaderLimit => "header limit",
        Refusal::SourcePixels => "source pixels",
        Refusal::TooLarge => "too large",
        Refusal::Budget => "budget",
        Refusal::QueueFull => "queue full",
        Refusal::SubscriberLimit => "subscriber limit",
        Refusal::ConflictingMetadata => "conflicting metadata",
        Refusal::Paused => "paused",
        Refusal::Shutdown => "shutdown",
        Refusal::Stale => "stale",
        Refusal::ActualExceedsReservation => "actual exceeds reservation",
        Refusal::DecodeFailed => "decode failed",
    }
}

/// A refusal that asking again in a later pass may get past: no `error`.
pub(super) fn passing(refusal: Refusal) -> bool {
    matches!(
        refusal,
        Refusal::Budget | Refusal::QueueFull | Refusal::Paused | Refusal::Stale
    )
}

fn is_valid_scheme(scheme: &str) -> bool {
    let mut bytes = scheme.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

fn is_flexible_slash_scheme(scheme: &str) -> bool {
    scheme.eq_ignore_ascii_case("http")
        || scheme.eq_ignore_ascii_case("https")
        || scheme.eq_ignore_ascii_case("ws")
        || scheme.eq_ignore_ascii_case("wss")
        || scheme.eq_ignore_ascii_case("ftp")
}

/// Byte range of a URL authority inside a query-free, tab/CR/LF-free source
/// (WHATWG URL §4.3: scheme-relative, special schemes, `file://`, `scheme://`).
fn authority_range(source: &str) -> Option<(usize, usize)> {
    let bytes = source.as_bytes();
    if matches!(bytes, [b'/' | b'\\', b'/' | b'\\', ..]) {
        let start = bytes
            .iter()
            .position(|b| !matches!(b, b'/' | b'\\'))
            .unwrap_or(bytes.len());
        let end = bytes[start..]
            .iter()
            .position(|b| matches!(b, b'/' | b'\\'))
            .map_or(bytes.len(), |offset| start + offset);
        return Some((start, end));
    }
    let colon = source.find(':')?;
    let scheme = &source[..colon];
    if !is_valid_scheme(scheme) {
        return None;
    }
    let after_colon = colon + 1;
    if is_flexible_slash_scheme(scheme) {
        let start = bytes[after_colon..]
            .iter()
            .position(|b| !matches!(b, b'/' | b'\\'))
            .map_or(bytes.len(), |offset| after_colon + offset);
        let end = bytes[start..]
            .iter()
            .position(|b| matches!(b, b'/' | b'\\'))
            .map_or(bytes.len(), |offset| start + offset);
        return Some((start, end));
    }
    if scheme.eq_ignore_ascii_case("file") {
        if matches!(&bytes[after_colon..], [b'/' | b'\\', b'/' | b'\\', ..]) {
            let start = after_colon + 2;
            let end = bytes[start..]
                .iter()
                .position(|b| matches!(b, b'/' | b'\\'))
                .map_or(bytes.len(), |offset| start + offset);
            return Some((start, end));
        }
        return None;
    }
    if bytes[after_colon..].starts_with(b"//") {
        let start = after_colon + 2;
        let end = bytes[start..]
            .iter()
            .position(|&b| b == b'/')
            .map_or(bytes.len(), |offset| start + offset);
        return Some((start, end));
    }
    None
}

fn is_url_trim(c: char) -> bool {
    c.is_ascii_control() || c.is_whitespace()
}

/// Recognize a `data:` scheme under WHATWG URL rules (leading ASCII control or
/// whitespace trimmed, ASCII tab/CR/LF ignored, stopped by `?` or `#`) without
/// scanning the payload or allocating.
fn is_data_scheme(raw: &str) -> bool {
    let mut matched = 0usize;
    for ch in raw.chars().skip_while(|&c| is_url_trim(c)) {
        if matches!(ch, '\t' | '\n' | '\r') {
            continue;
        }
        if matches!(ch, '?' | '#') {
            return false;
        }
        let target = b"data:"[matched];
        if !ch.is_ascii() || !(ch as u8).eq_ignore_ascii_case(&target) {
            return false;
        }
        matched += 1;
        if matched == 5 {
            return true;
        }
    }
    false
}

/// Normalize a query-free source per WHATWG URL rules (trim leading/trailing
/// ASCII control/whitespace and strip ASCII tab/CR/LF) solely to recognize
/// authority userinfo, returning each normalized byte's offset in `cut`.
fn normalize_for_url(cut: &str) -> (String, Vec<usize>) {
    let Some(trim_start) = cut.find(|c: char| !is_url_trim(c)) else {
        return (String::new(), Vec::new());
    };
    let trimmed = cut[trim_start..].trim_end_matches(is_url_trim);
    let mut norm = String::with_capacity(trimmed.len());
    let mut map = Vec::with_capacity(trimmed.len());
    for (byte_idx, ch) in trimmed.char_indices() {
        if matches!(ch, '\t' | '\n' | '\r') {
            continue;
        }
        let orig = trim_start + byte_idx;
        let before = norm.len();
        norm.push(ch);
        for offset in 0..(norm.len() - before) {
            map.push(orig + offset);
        }
    }
    debug_assert_eq!(norm.len(), map.len());
    (norm, map)
}

fn strip_userinfo<'a>(cut: &'a str, norm: &str, map: &[usize]) -> Option<Cow<'a, str>> {
    let (start, end) = authority_range(norm)?;
    let at = norm[start..end].rfind('@')?;
    if start + at + 1 < end {
        let orig_start = map[start];
        let orig_host = map[start + at + 1];
        debug_assert!(
            orig_start < orig_host
                && cut.is_char_boundary(orig_start)
                && cut.is_char_boundary(orig_host)
        );
        Some(Cow::Owned(format!(
            "{}{}",
            &cut[..orig_start],
            &cut[orig_host..]
        )))
    } else {
        Some(Cow::Borrowed("invalid URL"))
    }
}

fn is_journal_control(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')
}

fn escape_controls<'a>(text: Cow<'a, str>) -> Cow<'a, str> {
    if !text.chars().any(is_journal_control) {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_journal_control(c) {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

fn redact_source(raw: &str) -> Cow<'_, str> {
    if is_data_scheme(raw) {
        return Cow::Borrowed("data:");
    }
    let cut = remote::without_query(raw);
    if !cut.contains('@') {
        debug_assert!(!cut.contains(['?', '#']));
        return Cow::Borrowed(cut);
    }
    let (norm, map) = normalize_for_url(cut);
    let redacted = strip_userinfo(cut, &norm, &map).unwrap_or(Cow::Borrowed(cut));
    debug_assert!(!redacted.contains(['?', '#']));
    debug_assert!({
        let (check, _) = normalize_for_url(&redacted);
        authority_range(&check).is_none_or(|(start, end)| !check[start..end].contains('@'))
    });
    redacted
}

/// Redact inline payloads, credentials, queries, and fragments before writing a
/// source name to the session journal, preserving readable path text.
pub(super) fn journal_source(raw: &str) -> Cow<'_, str> {
    let redacted = redact_source(raw);
    let result = escape_controls(redacted);
    debug_assert!(!result.chars().any(is_journal_control));
    debug_assert!(!result.contains(['?', '#']));
    result
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;
