//! The journal's lines (what the agent API's `logs` reads), written piece by
//! piece: boot and a first press journal, and `exact_num::text!` keeps
//! `core::fmt` off those paths (LLP 1047 §10). Each line is the `format!`
//! text it was, byte for byte; the tests hold them to it.

use crate::request::Request;
use exact_num::text;

impl<D: super::DataSource> super::Runner<D> {
    /// The retained journal lines, oldest first.
    pub fn journal(&self) -> impl Iterator<Item = &str> {
        self.journal.iter().map(String::as_str)
    }

    /// The index (since boot) of the first retained journal line: how many
    /// were dropped by the ring.
    pub fn journal_start(&self) -> usize {
        self.journal_start
    }

    /// The retained journal lines not yet echoed by the host, marked through
    /// the current end. Lines dropped by the ring are skipped.
    pub fn journal_echo(&self) -> impl Iterator<Item = &str> {
        let from = self.journal_echoed.get().max(self.journal_start);
        self.journal_echoed
            .set(self.journal_start + self.journal.len());
        self.journal().skip(from - self.journal_start)
    }
}

/// A line as the journal keeps it: stamped with the clock.
#[cfg(test)]
pub(super) fn stamped(now_ms: f64, line: &str) -> String {
    let mut out = String::new();
    stamp_into(&mut out, now_ms, line);
    out
}

pub(super) fn stamp_into(out: &mut String, now_ms: f64, line: &str) {
    exact_num::push_text!(out, "t={} {}", crate::json::num(now_ms), line);
}

pub(super) fn push_stamped(
    journal: &mut std::collections::VecDeque<String>,
    journal_start: &mut usize,
    ring: usize,
    now_ms: f64,
    line: &str,
) {
    if ring == 0 {
        *journal_start += 1;
        return;
    }
    let mut buf = if journal.len() >= ring {
        *journal_start += 1;
        let mut old = journal.pop_front().unwrap_or_default();
        old.clear();
        old
    } else {
        String::new()
    };
    stamp_into(&mut buf, now_ms, line);
    journal.push_back(buf);
}

pub(super) fn boot(carried: bool, nodes: usize, epoch: u64) -> String {
    let carried = if carried { " (carried)" } else { "" };
    text!("boot{}: {} nodes, epoch {}", carried, nodes, epoch)
}

/// A commit that stood: `what` it was and what it changed.
pub(super) fn committed(
    what: &str,
    epoch: u64,
    created: usize,
    destroyed: usize,
    touched: usize,
) -> String {
    text!(
        "{} → epoch {} (+{} −{} ~{})",
        what,
        epoch,
        created,
        destroyed,
        touched
    )
}

pub(super) fn query(resource: &str, source: &str) -> String {
    text!("query {}: {}", resource, source)
}

/// A source not ready at boot: the bake's answer shows until it is ready
/// and answers again (LLP 1048.003 D6; feed F24). The web JS target says
/// the same (`rt.js`).
pub(super) fn build_time(resource: &str) -> String {
    text!(
        "{} shows its build-time answer until its source answers",
        resource
    )
}

/// A store reader's build-time answer is the bake's empty store's; a store
/// holding secrets shows its placeholder instead (LLP 1027 D4, 2026-10-10).
pub(super) fn secrets_unseen(resource: &str) -> String {
    text!(
        "{} shows its placeholder until its source answers: the store holds secrets its build-time answer did not see",
        resource
    )
}

/// That ask answered: the line says whether the first frame was right.
pub(super) fn revalidated(resource: &str, same: bool) -> String {
    let what = if same {
        "equal to its build-time answer"
    } else {
        "replaces its build-time answer"
    };
    text!("{} answered: {}", resource, what)
}

/// A kept answer the first frame shows. Identifying values never enter the
/// journal (LLP 1027.005 D3).
pub(super) fn kept_shown(resource: &str) -> String {
    text!("{} shows its kept answer from the last session", resource)
}

/// A kept answer the first frame does not show, and why (LLP 1027 D4,
/// LLP 1027.005 D3).
/// Worded as what happened, not as a refusal: a new launch identity or shape
/// is ordinary, and `verify` counts refusals (LLP 1156.001 D2).
pub(super) fn kept_refused(resource: &str, why: &str) -> String {
    text!("{} did not use its kept answer: {}", resource, why)
}

/// A kept answer whose identifying arguments are not known yet (LLP
/// 1027.005 D3, 2026-11-13): their first known match shows it.
pub(super) fn kept_waiting(resource: &str) -> String {
    text!(
        "{}'s kept answer is waiting for its identifying arguments",
        resource
    )
}

/// One identifying argument a refused kept answer differs in: its 1-based
/// position and the states and resources it reads (LLP 1027.005 D3).
pub(super) fn kept_argument(n: usize, inputs: &[String]) -> String {
    if inputs.is_empty() {
        text!(
            "identifying argument {} differs from the one it was kept for",
            n
        )
    } else {
        text!(
            "identifying argument {} differs from the one it was kept for, reading {}",
            n,
            inputs.join(" and ")
        )
    }
}

/// One identifying argument whose value still comes from an input not known
/// for this launch (LLP 1027.005 D3).
pub(super) fn kept_argument_unknown(n: usize, inputs: &[String]) -> String {
    if inputs.is_empty() {
        text!("identifying argument {} is not yet known", n)
    } else {
        text!(
            "identifying argument {} is not yet known, reading {}",
            n,
            inputs.join(" and ")
        )
    }
}

/// A page's answer the fresh one contradicts (LLP 1048.000 D6, LLP 1102
/// §3.17).
pub(super) fn page_contradicted(resource: &str) -> String {
    text!(
        "{} answered differently from the page's answer: the first frame showed the rendered page's value until its source answered",
        resource
    )
}

/// A kept answer the fresh one contradicts (LLP 1027 D4, LLP 1102 §3.17).
pub(super) fn kept_contradicted(resource: &str) -> String {
    text!(
        "{} answered differently from its kept answer: the first frame showed the last session's value until its source answered",
        resource
    )
}

pub(super) fn advanced(fired: usize, epoch: u64) -> String {
    let plural = if fired == 1 { "" } else { "s" };
    text!("advance → {} timer{} fired, epoch {}", fired, plural, epoch)
}

/// A store write, by name only (never the value).
pub(super) fn store_write(name: &str, kept: bool) -> String {
    text!("{} {}", if kept { "store" } else { "forget" }, name)
}

/// A write past an answer's first `await` that the store refused to make
/// again after a refused commit (`module_work.rs`), by name only.
pub(super) fn store_write_lost(name: &str, why: &str) -> String {
    text!("store {} lost with the refused commit: {}", name, why)
}

pub(super) fn kept(ticket: u64, name: &str) -> String {
    text!(
        "keep request {} ({}): the same request for newer arguments",
        ticket,
        name
    )
}

/// A watched topic changed while a request was in flight (LLP 1016.002 D4).
pub(super) fn waits_for(topic: &str, ticket: u64, name: &str) -> String {
    text!(
        "changed {}: request {} ({}) lands first, then it is asked again",
        topic,
        ticket,
        name
    )
}

/// That request's reply landed (or failed): the resource is asked again.
pub(super) fn asked_again(ticket: u64, name: &str, context: bool) -> String {
    let why = if context {
        "a with value changed"
    } else {
        "a watched topic changed or module work wrote the store"
    };
    text!(
        "{}: asked again, {} while request {} was in flight",
        name,
        why,
        ticket
    )
}

pub(super) fn forgot(ticket: u64, name: &str) -> String {
    text!("forget request {} ({})", ticket, name)
}

/// Sends that waited and were never asked (LLP 1092 D4).
pub(super) fn forgot_waiting(n: usize, name: &str) -> String {
    text!(
        "forgot {} waiting send{} ({})",
        n,
        if n == 1 { "" } else { "s" },
        name
    )
}

pub(super) fn enqueued(ticket: u64, name: &str, request: &Request) -> String {
    match request.continuation {
        Some(token) => text!(
            "continuation {} ({}): executor token {}",
            ticket,
            name,
            token
        ),
        None if request.storage.is_some() => text!("storage {} ({})", ticket, name),
        // A child's program, never its arguments or environment (LLP 1133.007 D2).
        None if request.is_process() => {
            let (kind, program) = crate::process::summary(&request.body);
            let program = program.map_or(String::new(), |p| format!(" {p}"));
            let origin = match request.reach.origin {
                crate::CallOrigin::App => String::new(),
                other => format!(" (origin {})", other.word()),
            };
            format!("process {ticket} ({name}): {kind}{program}{origin}")
        }
        None => text!(
            "request {} ({}): {} {}",
            ticket,
            name,
            request.method,
            request.url
        ),
    }
}

pub(super) fn fulfilling(ticket: u64, name: &str, summary: &str) -> String {
    text!("fulfil {} ({}) [{}]", ticket, name, summary)
}

pub(super) fn fulfilling_batch(count: usize, first: u64, last: u64, name: &str) -> String {
    text!("fulfil {} replies ({}, {}..={})", count, name, first, last)
}

pub(super) fn dropped(ticket: u64, summary: &str) -> String {
    text!(
        "reply {} dropped: no such request in flight [{}]",
        ticket,
        summary
    )
}

pub(super) fn unsent(name: &str, module: bool) -> String {
    let until = if module {
        "its module is bound"
    } else {
        "the data source is ready"
    };
    text!("send {}: waits until {}", name, until)
}

pub(super) fn unsent_refused(name: &str, error: &str) -> String {
    text!(
        "send {}, made before the data source was ready, refused: {}",
        name,
        error
    )
}

pub(super) fn one_more(name: &str) -> String {
    text!("{}: the reply asks for one more request", name)
}

pub(super) fn seeded(taken: usize, answers: usize) -> String {
    text!("checkpoint: {} of {} answers taken", taken, answers)
}

/// An event delivered to a view, before its action is known.
pub(super) fn event(kind: &str, view: u32) -> String {
    text!("{} view {}", kind, view)
}

/// The action an event ran, appended to its line.
pub(super) fn ran(what: &mut String, action: &str) {
    exact_num::push_text!(what, " ({})", action);
}

pub(super) fn send_failed_now(name: &str, why: &str) -> String {
    text!("send {} failed: {}; it ends unsent", name, why)
}

pub(super) fn failed_now(name: &str, why: &str) -> String {
    text!("resource {} failed: {}", name, why)
}

/// Past this, a call into the data source held the UI thread: a TypeScript
/// turn's default budget (exact-js `DEFAULT_BUDGET_MS`).
pub(super) const HELD_MS: f64 = 100.0;
/// How exact-js begins its line for a TypeScript turn that held the UI
/// thread (`turn.rs`), which [`held`] begins with too.
pub(super) const HELD: &str = "a data turn held the UI thread";

/// A call into the data source that held the UI thread for `ms`.
pub(super) fn held(ms: f64, source: &str) -> String {
    text!("{} {} ms: `{}`", HELD, ms.round() as u64, source)
}

/// Whether a module's journal `line` is exact-js's for a turn of `source`
/// that held the UI thread, which it hands over as a runtime line:
/// ``console: a data turn held the UI thread 150 ms (0 ms of its own): `rows` ``.
pub(super) fn says_held(line: &str, source: &str) -> bool {
    (line.strip_prefix("console: "))
        .filter(|line| line.starts_with(HELD))
        .and_then(|line| line.strip_suffix('`')?.strip_suffix(source))
        .is_some_and(|line| line.ends_with(": `"))
}

/// A resource a turn over its budget refused, asked again (`overrun.rs`).
pub(super) fn overrun_reask(name: &str, why: &str, after_ms: f64, nth: usize, of: usize) -> String {
    text!(
        "resource {}: {}; asked again in {} ms ({} of {})",
        name,
        why,
        after_ms as u64,
        nth,
        of
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const NUMBERS: [u64; 6] = [0, 1, 9, 10, 4_294_967_295, u64::MAX];

    #[test]
    fn each_line_is_the_text_format_wrote() {
        for now in [0.0, 16.0, 1234.5, -0.0, 1e15, 1e16, 0.1 + 0.2, f64::NAN] {
            let n = crate::json::num(now);
            assert_eq!(
                stamped(now, "boot: 3 nodes"),
                format!("t={n} boot: 3 nodes")
            );
        }
        for n in NUMBERS {
            let u = n as usize;
            for carried in [false, true] {
                let c = if carried { " (carried)" } else { "" };
                assert_eq!(
                    boot(carried, u, n),
                    format!("boot{c}: {u} nodes, epoch {n}")
                );
            }
            assert_eq!(
                committed("press view 7 (select)", n, u, 2, 30),
                format!("press view 7 (select) → epoch {n} (+{u} −2 ~30)")
            );
            for fired in [0, 1, 2, u] {
                let s = if fired == 1 { "" } else { "s" };
                assert_eq!(
                    advanced(fired, n),
                    format!("advance → {fired} timer{s} fired, epoch {n}")
                );
            }
            assert_eq!(forgot(n, "feed"), format!("forget request {n} (feed)"));
            assert_eq!(
                fulfilling(n, "feed", "HTTP 200, 5 bytes"),
                format!("fulfil {n} (feed) [HTTP 200, 5 bytes]")
            );
            assert_eq!(
                dropped(n, "storage, 0 bytes"),
                format!("reply {n} dropped: no such request in flight [storage, 0 bytes]")
            );
            assert_eq!(seeded(u, 4), format!("checkpoint: {u} of 4 answers taken"));
            assert_eq!(
                event("hover in", n as u32),
                format!("hover in view {}", n as u32)
            );
            let mut get = Request::get("https://api.example/x?y=1");
            get.method = "POST".into();
            assert_eq!(
                enqueued(n, "feed", &get),
                format!("request {n} (feed): POST https://api.example/x?y=1")
            );
            assert_eq!(
                enqueued(n, "s", &Request::storage(vec![1])),
                format!("storage {n} (s)")
            );
            assert_eq!(
                enqueued(
                    n,
                    "m",
                    &Request::continuation::<crate::host_work::TestWork>(n / 3)
                ),
                format!("continuation {n} (m): executor token {}", n / 3)
            );
        }
        assert_eq!(query("feed", "articles"), "query feed: articles");
        assert_eq!(store_write("jwt", true), "store jwt");
        assert_eq!(store_write("jwt", false), "forget jwt");
        assert_eq!(
            one_more("feed"),
            "feed: the reply asks for one more request"
        );
        let mut what = event("press", 12);
        ran(&mut what, "select");
        assert_eq!(what, format!("press view 12 ({})", "select"));
    }
}
