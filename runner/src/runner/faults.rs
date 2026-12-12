//! Driver faults (LLP 1103): a fetch whose URL starts with an armed prefix
//! fails as a refused connection does, without going out. The table is the
//! session's: one per runner (a native reload's replacement takes over its
//! predecessor's), shared by every source, placement and lane, and consulted
//! where the host would hand a plain request to its transport
//! (`Runner::fault_dispatch`) and before each long-poll attempt
//! (`Runner::fetch_fault`), so each request is counted once. It is the driver's alone: armed by
//! `EXACT_AGENT_FAIL_FETCH` at launch under the agent, or by the agent's
//! `faults` operation.

#[path = "fault_prefix.rs"]
mod fault_prefix;
#[path = "fault_share.rs"]
mod fault_share;
#[path = "fault_spec.rs"]
mod fault_spec;
#[path = "fetch_log.rs"]
mod fetch_log;
use super::stream_fixture_spec::{
    headers_to_json, parse_fixture_headers, parse_stream_fixture, stream_fixture_json,
    StreamFixture,
};
use super::Runner;
use crate::{
    Advanced, DataSource, Dispatch, FailureKind, Outcome, Request, RequestOut, Response, Timed,
    Work,
};
use exact_grants::same_fault_prefix;
use fault_prefix::url_prefix_match_len;
pub(in crate::runner) use fault_prefix::{canonical_http_url, url_starts_with_prefix};
use fault_share::next_arm;
pub use fault_share::FaultSnapshot;
pub(in crate::runner) use fault_spec::check_hold_method;
use fault_spec::{
    check_hold_source, check_method, is_http_token, parse_response, response_json, table_fits,
    table_fits_extra, table_spec, PAYLOAD_KEYS,
};
use fetch_log::{FetchLog, RecordedRequest};
use std::sync::{Arc, Mutex};

/// A long poll's check before each HTTP attempt: a matching fault's network error.
pub type FetchFault = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub(super) fn stream_url(request: &Request) -> Option<Box<str>> {
    let network = request.url.split_once("://").is_some_and(|(scheme, _)| {
        ["http", "https", "ws", "wss"]
            .iter()
            .any(|s| scheme.eq_ignore_ascii_case(s))
    });
    (request.stream
        && network
        && request.long_poll.is_none()
        && !request.upload_progress
        && request.listen.is_none())
    .then(|| request.url.as_str().into())
}

impl<D: DataSource> Runner<D> {
    pub(crate) fn drop_streams(&mut self, prefix: &str) -> Result<Advanced, String> {
        let tickets: Vec<_> = self
            .pending
            .iter()
            .filter(|p| {
                !self.is_superseded(p.ticket)
                    && p.completion.is_some()
                    && p.refusal.is_none()
                    && !p.refused
                    && p.stream_url
                        .as_deref()
                        .is_some_and(|url| url_starts_with_prefix(url, prefix))
            })
            .map(|p| p.ticket)
            .collect();
        if tickets.is_empty() {
            return Err(format!("drop stream {prefix:?} matched no open stream"));
        }
        let mut receipts = Vec::new();
        let mut error = None;
        for ticket in tickets {
            let message = "stream dropped by test";
            self.cancel_stream_fixture(ticket);
            // The injected end overtakes any frames waiting on an unfinished mapper.
            self.fail_mapper_turn(ticket, message);
            self.explicit_aborts.push(ticket);
            match self.fulfill(
                ticket,
                Outcome::Failed {
                    kind: FailureKind::Network,
                    message: message.into(),
                },
            ) {
                Ok(Some(receipt)) => receipts.push(Timed {
                    at_ms: self.now_ms,
                    receipt,
                }),
                Ok(None) => {}
                Err(e) => {
                    error.get_or_insert(e);
                }
            }
        }
        Ok(Advanced {
            receipts,
            now_ms: self.now_ms,
            error,
            stopped_on_request: false,
            needs_apply: false,
        })
    }
}

/// Which request family a fault table entry governs (LLP 1103).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FaultFamily {
    /// Plain HTTP fetches (`fail fetch`, `answer fetch`, `pass fetch`).
    #[default]
    Fetch,
    /// Parked HTTP fetches (`hold fetch`, `release fetch`; LLP 1158.000).
    Hold,
    /// HTTP(S) `exactStream` requests (`answer stream`, `pass stream`).
    Stream,
    /// Source-boundary failures (`fail source`, `pass source`).
    Source,
    /// Source result holds (`hold source`, `release source`; LLP 1103 D5a).
    HoldSource,
}

/// One armed prefix (D3): how many matching fetches it fails yet (`None`:
/// every one until `pass`), whether it still matches, and how many it has
/// failed since it was armed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Fault {
    /// Request family (`fetch`, `stream`, or `source`).
    pub family: FaultFamily,
    /// Matches a URL prefix (`Fetch`/`Stream`) or exact source name (`Source`).
    pub prefix: String,
    /// The HTTP method selected by this response fixture.
    pub method: Option<String>,
    /// Delay before this fixture answers, in milliseconds on the session clock.
    pub after_ms: u32,
    /// The count given at arming, if any.
    pub times: Option<u32>,
    /// What is left of it.
    pub left: Option<u32>,
    /// Fetches it has failed or answered since it was armed; `pass` keeps it.
    pub hits: u32,
    /// Injected failures across replacements, independent of this entry’s response hits.
    pub failure_hits: u32,
    /// `pass` clears it.
    pub armed: bool,
    /// A final HTTP response instead of a connection failure.
    pub response: Option<Arc<Response>>,
    /// A scripted HTTP stream schedule or buffered stream reply (`family == Stream`).
    pub stream: Option<Arc<StreamFixture>>,
    /// Optional custom error message (`family == Source`, `fail source`).
    pub message: Option<String>,
    /// Scripted JSON answer (`family == Source`, `answer source`, #2322).
    pub source_value: Option<serde_json::Value>,
    /// Unique per-arming identifier so candidate-boot merges never charge a re-armed rule.
    pub(super) arm: u64,
}

/// Outcome of a live source-boundary fault or answer fixture (`family == Source`).
pub(crate) enum SourceFault {
    Fail(String),
    Answer(serde_json::Value),
}

impl Fault {
    fn escapes_prefix(&self) -> bool {
        self.family == FaultFamily::Fetch
            && self.response.is_none()
            && self.stream.is_none()
            && self.prefix.contains(['\t', '\n'])
    }

    fn has_payload(&self) -> bool {
        self.family == FaultFamily::Hold
            || self.family == FaultFamily::HoldSource
            || self.family == FaultFamily::Source
            || self.response.is_some()
            || self.stream.is_some()
            || self.escapes_prefix()
    }

    pub(super) fn match_priority(
        &self,
        family: FaultFamily,
        url: &str,
        method: &str,
        answers: bool,
    ) -> Option<(usize, bool)> {
        debug_assert!(matches!(
            family,
            FaultFamily::Fetch | FaultFamily::Hold | FaultFamily::Stream
        ));
        if self.family != family
            || !self.live()
            || !answers && self.response.is_some()
            || self
                .method
                .as_deref()
                .is_some_and(|m| !m.eq_ignore_ascii_case(method))
        {
            return None;
        }
        Some((
            url_prefix_match_len(url, &self.prefix)?,
            self.method.is_some(),
        ))
    }

    fn is_source_hold(&self, source: &str) -> bool {
        self.family == FaultFamily::HoldSource && self.armed && self.prefix == source
    }

    fn same_prefix(&self, prefix: &str) -> bool {
        match self.family {
            FaultFamily::Source | FaultFamily::HoldSource => self.prefix == prefix,
            _ => same_fault_prefix(&self.prefix, prefix),
        }
    }

    fn live(&self) -> bool {
        self.armed && self.left != Some(0)
    }

    /// Whether `other` is this rule: a table has one per family, prefix and method.
    fn same(&self, other: &Fault) -> bool {
        self.family == other.family
            && self.same_prefix(&other.prefix)
            && self.method == other.method
    }

    /// Whether arming this rule removes `other`, as `prefer` arms a rule and
    /// a launch line follows the lines before it: the same rule, or a hold on
    /// the source this armed scripted answer answers (LLP 1103 D5a). A
    /// passed answer answers nothing, so it ends no hold.
    fn replaces(&self, other: &Fault) -> bool {
        other.same(self)
            || (self.family == FaultFamily::Source
                && self.armed
                && self.source_value.is_some()
                && other.family == FaultFamily::HoldSource
                && other.prefix == self.prefix)
    }
}

/// The session's fault table.
#[derive(Debug, Default, Clone)]
pub struct Faults {
    entries: Arc<Mutex<Vec<Fault>>>,
    lines: Arc<Mutex<std::collections::VecDeque<String>>>,
    fetches: Arc<Mutex<FetchLog>>,
    /// The entries as parsed, from which `share_faults` tells what this table counted.
    parsed: Arc<[Fault]>,
}

pub(in crate::runner) fn counts_as_failure(response: Option<&Response>) -> bool {
    response.is_none_or(|r| r.status >= 400)
}

impl Faults {
    /// A replacement's table: the rules its predecessor carried, each under
    /// the arming it had there.
    pub(crate) fn for_carried(carried: &super::Carried) -> Result<Faults, String> {
        let mut faults = Faults::for_boot(carried.faults.as_deref())?;
        let arms = &carried.fault_arms;
        let mut table = faults.table().clone();
        debug_assert!(arms.is_empty() || arms.len() == table.len());
        if arms.len() == table.len() {
            for (f, &arm) in table.iter_mut().zip(arms) {
                f.arm = arm;
            }
        }
        faults.parsed = table.clone().into();
        *faults.table() = table;
        Ok(faults)
    }

    /// Boot table: carried faults across reload, else explicit launch faults,
    /// else `EXACT_AGENT_FAIL_FETCH`.
    pub(crate) fn for_boot(carried: Option<&str>) -> Result<Faults, String> {
        if let Some(spec) = carried {
            Faults::parse(spec)
        } else if let Some(spec) = crate::time::launch_faults() {
            Faults::parse(&spec)
        } else {
            Faults::from_env()
        }
    }

    /// The table a launch names: `EXACT_AGENT_FAIL_FETCH`, in
    /// [`Faults::parse`]'s lines, read only in an agent launch.
    pub fn from_env() -> Result<Faults, String> {
        match std::env::var("EXACT_AGENT_FAIL_FETCH")
            .ok()
            .filter(|_| crate::agent::carried())
        {
            Some(spec) => Faults::parse(&spec),
            None => Ok(Faults::default()),
        }
    }

    /// A table from its launch lines, one prefix each: `<prefix>` fails
    /// every fetch, `<prefix>\t<times>` that many; a reload carries the rest
    /// as `<prefix>\t<times>\t<left>\t<hits>\t<armed>\t<response>\t<failureHits>`
    /// (`-` for no count, `armed` 1 or 0, empty response for a failure),
    /// which [`Faults::spec`] writes. The lines arm in order, as `prefer`
    /// arms rules ([`Fault::replaces`]).
    pub fn parse(spec: &str) -> Result<Faults, String> {
        Faults::parse_admitting(spec, |_| Ok(()))
    }

    /// [`Faults::parse`] for a consumer that carries only the families
    /// `admits` takes: a line of another family is refused with its reason
    /// even when a later line would replace it.
    pub fn parse_admitting(
        spec: &str,
        admits: impl Fn(FaultFamily) -> Result<(), String>,
    ) -> Result<Faults, String> {
        let count = |field: Option<&str>| -> Result<Option<u32>, String> {
            match field.unwrap_or("-") {
                "-" => Ok(None),
                n => n
                    .parse::<u32>()
                    .map(Some)
                    .map_err(|_| format!("fail fetch: `{n}` is not a count")),
            }
        };
        let mut faults: Vec<Fault> = Vec::new();
        for line in spec.lines().filter(|l| !l.trim().is_empty()) {
            let mut fields = line.split('\t');
            let mut prefix = fields.next().unwrap_or_default().to_string();
            let times_field = fields.next();
            let left_field = fields.next();
            let hits_field = fields.next();
            let armed_field = fields.next();
            let mut payload_field = fields.next().filter(|s| !s.is_empty());
            if prefix.is_empty() {
                let Some(raw) = payload_field else {
                    return Err("fail fetch: each line names a non-empty prefix".into());
                };
                let value = crate::json::parse_value(raw)?;
                if let Some(object) = value.as_object() {
                    if let Some(key) = object.keys().find(|key| {
                        key.as_str() != "prefix" && !PAYLOAD_KEYS.contains(&key.as_str())
                    }) {
                        return Err(format!("fault entry kind `{key}` is unavailable"));
                    }
                    if object.len() == 1 {
                        if let Some(decoded) = object
                            .get("prefix")
                            .and_then(serde_json::Value::as_str)
                            .filter(|s| s.contains(['\t', '\n']))
                        {
                            prefix = decoded.to_string();
                            payload_field = None;
                        }
                    }
                }
            }
            if prefix.is_empty() {
                return Err("fail fetch: each line names a non-empty prefix".into());
            }
            // Check entry kind before count validation so unknown or refused entry kinds name the kind.
            let payload_parsed = payload_field.map(crate::json::parse_value);
            let mut is_hold_source = false;
            if let Some(Ok(v)) = &payload_parsed {
                if let Some(object) = v.as_object() {
                    if let Some(key) = object
                        .keys()
                        .find(|key| !PAYLOAD_KEYS.contains(&key.as_str()))
                    {
                        return Err(format!("fault entry kind `{key}` is unavailable"));
                    }
                    is_hold_source = object.contains_key("holdSource");
                    if is_hold_source {
                        admits(FaultFamily::HoldSource)?;
                    }
                }
            }
            let times = count(times_field)?;
            if times == Some(0) && !is_hold_source {
                return Err("fail fetch: `times` is a positive integer".into());
            }
            let left = match left_field {
                Some(field) => count(Some(field))?,
                None => times,
            };
            let hits = count(hits_field)?.unwrap_or(0);
            let armed = armed_field != Some("0");
            let payload = payload_parsed.transpose()?;
            let (family, response, after_ms, stream, message, source_value) = match payload {
                None => (FaultFamily::Fetch, None, 0, None, None, None),
                Some(v) if v.get("holdSource").is_some() => {
                    if v.get("holdSource") != Some(&serde_json::Value::Bool(true))
                        || v.as_object().is_none_or(|o| o.len() != 1)
                    {
                        return Err("hold source: invalid launch fixture".into());
                    }
                    check_hold_source(&prefix)?;
                    (FaultFamily::HoldSource, None, 0, None, None, None)
                }
                Some(v) if v.get("hold") == Some(&serde_json::Value::Bool(true)) => {
                    (FaultFamily::Hold, None, 0, None, None, None)
                }
                Some(v) if v.get("source") == Some(&serde_json::Value::Bool(true)) => {
                    if let Some(answer) = v.get("answer") {
                        (
                            FaultFamily::Source,
                            None,
                            0,
                            None,
                            None,
                            Some(answer.clone()),
                        )
                    } else {
                        let message = match v.get("message") {
                            None | Some(serde_json::Value::Null) => None,
                            Some(serde_json::Value::String(s)) => Some(s.clone()),
                            Some(_) => return Err("fail source: message must be a string".into()),
                        };
                        (FaultFamily::Source, None, 0, None, message, None)
                    }
                }
                Some(v) if v.get("stream").is_some() && v.get("status").is_none() => {
                    let parsed = parse_stream_fixture(&v["stream"])?;
                    (
                        FaultFamily::Stream,
                        None,
                        0,
                        Some(Arc::new(parsed)),
                        None,
                        None,
                    )
                }
                Some(v) => {
                    let (r, ms) = parse_response(&v)?;
                    (FaultFamily::Fetch, Some(Arc::new(r)), ms, None, None, None)
                }
            };
            admits(family)?;
            let default_failures = match family {
                FaultFamily::Fetch => {
                    if counts_as_failure(response.as_deref()) {
                        hits
                    } else {
                        0
                    }
                }
                FaultFamily::Hold | FaultFamily::HoldSource => 0,
                FaultFamily::Stream => {
                    if stream
                        .as_deref()
                        .is_some_and(StreamFixture::is_buffered_failure)
                    {
                        hits
                    } else {
                        0
                    }
                }
                FaultFamily::Source => {
                    if source_value.is_some() {
                        0
                    } else {
                        hits
                    }
                }
            };
            let failure_hits = count(fields.next())?.unwrap_or(default_failures);
            let method = fields
                .next()
                .map(|m| {
                    if family == FaultFamily::Hold {
                        check_hold_method(m)
                    } else {
                        check_method(m)
                    }
                })
                .transpose()?;
            if fields.next().is_some()
                || (method.is_some()
                    && (matches!(family, FaultFamily::Source | FaultFamily::HoldSource)
                        || (family != FaultFamily::Hold && response.is_none() && stream.is_none())))
            {
                return Err("answer fetch: invalid method in launch fixture".into());
            }
            if family == FaultFamily::HoldSource && (times.is_some() || left.is_some()) {
                return Err("hold source does not take a count".into());
            }
            if family == FaultFamily::Stream
                && method
                    .as_deref()
                    .is_some_and(|m| m.eq_ignore_ascii_case("HEAD"))
                && stream.as_deref().is_some_and(StreamFixture::is_streaming)
            {
                return Err(
                    "answer stream: explicit `method HEAD` cannot declare a streaming 2xx schedule"
                        .into(),
                );
            }
            let fault = Fault {
                family,
                prefix: prefix.to_string(),
                method,
                after_ms,
                times,
                left,
                hits,
                failure_hits,
                armed,
                response,
                stream,
                message,
                source_value,
                arm: next_arm(),
            };
            faults.retain(|f| !fault.replaces(f));
            faults.push(fault);
        }
        table_fits(&faults)?;
        Ok(Faults {
            parsed: faults.clone().into(),
            entries: Arc::new(Mutex::new(faults)),
            ..Default::default()
        })
    }

    /// The table as launch lines, for a reload to carry as it is.
    pub fn spec(&self) -> String {
        table_spec(&self.table())
    }

    pub(super) fn table(&self) -> std::sync::MutexGuard<'_, Vec<Fault>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn push_log(&self, line: String) {
        let mut lines = self.lines.lock().unwrap_or_else(|e| e.into_inner());
        lines.push_back(line);
        if lines.len() > super::JOURNAL_RING {
            lines.pop_front();
        }
    }

    /// Serialized launch-table size including hit-count growth, for bounding a
    /// combined wasm fault table across the runner and page halves.
    pub fn table_bytes(&self) -> usize {
        fault_spec::table_bytes(&self.table())
    }

    /// Whether any entry in this table carries a fixture payload subject to the
    /// 64 KiB reload bound.
    pub fn has_payload(&self) -> bool {
        self.table().iter().any(Fault::has_payload)
    }

    fn replace_entry(&self, entry: Fault) -> Result<(), String> {
        self.replace_entry_extra(entry, 0)
    }

    fn replace_entry_extra(&self, mut entry: Fault, extra_bytes: usize) -> Result<(), String> {
        let mut table = self.table();
        let old = table.iter().find(|f| f.same(&entry));
        entry.failure_hits = old.map_or(0, |f| f.failure_hits);
        (entry.armed, entry.arm) = (true, next_arm());
        let mut next = table.clone();
        next.retain(|f| !entry.replaces(f));
        next.push(entry);
        table_fits_extra(&next, extra_bytes)?;
        *table = next;
        Ok(())
    }

    /// Arms `prefix` for `times` fetches, or every one; arming it again
    /// replaces its entry.
    pub fn arm(&self, prefix: &str, times: Option<u32>) -> Result<(), String> {
        if prefix.is_empty() {
            return Err("fail fetch needs a URL prefix".into());
        }
        if times == Some(0) {
            return Err("fail fetch: `times` is a positive integer".into());
        }
        self.replace_entry(Fault {
            family: FaultFamily::Fetch,
            prefix: prefix.into(),
            times,
            left: times,
            ..Default::default()
        })
    }

    /// Replace a prefix with an immediate response. Validation precedes mutation.
    pub fn answer(&self, prefix: &str, value: &serde_json::Value) -> Result<(), String> {
        self.answer_method(prefix, None, value)
    }

    /// Install a response for a prefix and an optional HTTP method.
    pub fn answer_method(
        &self,
        prefix: &str,
        method: Option<&str>,
        value: &serde_json::Value,
    ) -> Result<(), String> {
        let method = method.map(check_method).transpose()?;
        let (response, after_ms) = parse_response(value)?;
        if prefix.is_empty() || prefix.contains(['\t', '\r', '\n']) {
            return Err("answer fetch needs a URL prefix without tabs or newlines".into());
        }
        self.replace_entry(Fault {
            family: FaultFamily::Fetch,
            prefix: prefix.into(),
            method,
            after_ms,
            response: Some(Arc::new(response)),
            ..Default::default()
        })
    }

    /// Install a scripted HTTP stream fixture for a prefix and optional HTTP method (LLP 1103).
    pub fn answer_stream_method(
        &self,
        prefix: &str,
        method: Option<&str>,
        value: &serde_json::Value,
    ) -> Result<(), String> {
        let method = method
            .map(check_method)
            .transpose()?
            .map(|m| m.to_ascii_uppercase());
        let parsed = parse_stream_fixture(value)?;
        if prefix.is_empty() || prefix.contains(['\t', '\r', '\n']) {
            return Err("answer stream needs a URL prefix without tabs or newlines".into());
        }
        if method.as_deref() == Some("HEAD") && parsed.is_streaming() {
            return Err(
                "answer stream: explicit `method HEAD` cannot declare a streaming 2xx schedule"
                    .into(),
            );
        }
        self.replace_entry(Fault {
            family: FaultFamily::Stream,
            prefix: prefix.into(),
            method,
            stream: Some(Arc::new(parsed)),
            ..Default::default()
        })
    }

    /// Arm a prefix-scoped fetch hold (`hold fetch "<prefix>" [method <M>]`; LLP 1158.000).
    /// Lives in `FaultFamily::Hold`, orthogonal to `answer`/`fail`/`pass` fetch rules.
    pub fn hold_method(&self, prefix: &str, method: Option<&str>) -> Result<(), String> {
        let method = method.map(check_hold_method).transpose()?;
        if prefix.is_empty() || prefix.contains(['\t', '\r', '\n']) {
            return Err("hold fetch needs a URL prefix without tabs or newlines".into());
        }
        self.replace_entry(Fault {
            family: FaultFamily::Hold,
            prefix: prefix.into(),
            method,
            ..Default::default()
        })
    }

    /// Disarm armed `hold fetch` rule(s) for exact `prefix` (and optional `method`).
    pub(super) fn disarm_hold(&self, prefix: &str, method: Option<&str>) -> bool {
        let mut table = self.table();
        let mut found = false;
        for entry in table.iter_mut().filter(|f| {
            f.family == FaultFamily::Hold
                && f.armed
                && f.same_prefix(prefix)
                && method.is_none_or(|m| f.method.as_deref() == Some(m))
        }) {
            entry.armed = false;
            found = true;
        }
        found
    }

    pub(super) fn match_hold(&self, url: &str, method: &str) -> Option<(String, Option<String>)> {
        self.table()
            .iter()
            .filter_map(|f| {
                f.match_priority(FaultFamily::Hold, url, method, true)
                    .map(|p| (p, f))
            })
            .max_by_key(|(p, _)| *p)
            .map(|(_, f)| (f.prefix.clone(), f.method.clone()))
    }

    pub(super) fn count_hold_hit(&self, prefix: &str, method: Option<&str>) {
        if let Some(entry) = self.table().iter_mut().find(|f| {
            f.family == FaultFamily::Hold && f.same_prefix(prefix) && f.method.as_deref() == method
        }) {
            entry.hits += 1;
        }
    }

    pub(super) fn count_hold_timeout(&self, prefix: &str, method: Option<&str>) {
        if let Some(entry) = self.table().iter_mut().find(|f| {
            f.family == FaultFamily::Hold && f.same_prefix(prefix) && f.method.as_deref() == method
        }) {
            entry.failure_hits += 1;
        }
    }

    pub(super) fn log_url(url: &str) -> &str {
        url.split(['?', '#']).next().unwrap_or(url)
    }

    pub(super) fn count_fetch_delivery(
        &self,
        prefix: &str,
        fixture: &Arc<Response>,
        timed_out: bool,
        url: &str,
    ) {
        if let Some(entry) = self.table().iter_mut().find(|f| {
            f.family == FaultFamily::Fetch
                && f.same_prefix(prefix)
                && f.response.as_ref().is_some_and(|r| Arc::ptr_eq(r, fixture))
        }) {
            entry.hits += 1;
            if timed_out || counts_as_failure(Some(fixture)) {
                entry.failure_hits += 1;
            }
        }
        let logged = Self::log_url(url);
        self.push_log(if timed_out {
            format!("fetch timed out (driver fixture): {logged}")
        } else {
            format!("fetch answered (driver fixture): {logged}")
        });
    }

    /// Stops `prefix` failing or answering plain fetches; its hits stay for the test's check.
    pub fn pass(&self, prefix: &str) -> bool {
        let mut table = self.table();
        let mut found = false;
        for entry in table
            .iter_mut()
            .filter(|f| f.family == FaultFamily::Fetch && f.same_prefix(prefix))
        {
            entry.armed = false;
            found = true;
        }
        found
    }

    /// Stops `prefix` answering HTTP streams; its hits stay for the test's check.
    pub fn pass_stream(&self, prefix: &str) -> bool {
        let mut table = self.table();
        let mut found = false;
        for entry in table
            .iter_mut()
            .filter(|f| f.family == FaultFamily::Stream && f.same_prefix(prefix))
        {
            entry.armed = false;
            found = true;
        }
        found
    }

    /// Arms a source-boundary fault for `source` with an optional error message and count.
    #[cfg(test)]
    pub(crate) fn arm_source(
        &self,
        source: &str,
        message: Option<&str>,
        times: Option<u32>,
    ) -> Result<(), String> {
        self.arm_source_extra(source, message, times, 0)
    }

    /// Arms a source-boundary fault for `source`, bounded alongside `extra_bytes`
    /// of page-side rules on the wasm web target.
    pub(crate) fn arm_source_extra(
        &self,
        source: &str,
        message: Option<&str>,
        times: Option<u32>,
        extra_bytes: usize,
    ) -> Result<(), String> {
        if source.is_empty() || source.contains(['\t', '\r', '\n']) {
            return Err("fail source needs a source name without tabs or newlines".into());
        }
        if exact_plan::is_geometry_source(source) {
            return Err(format!(
                "fail source {source}: `{source}` is a geometry fact and cannot be failed"
            ));
        }
        if times == Some(0) {
            return Err("fail source: `times` is a positive integer".into());
        }
        self.set_source_entry(
            "fail",
            source,
            times,
            message.map(str::to_string),
            None,
            extra_bytes,
        )
    }

    /// Install a scripted JSON answer for `source` (#2322).
    #[cfg(test)]
    pub(crate) fn answer_source(
        &self,
        source: &str,
        value: serde_json::Value,
    ) -> Result<(), String> {
        self.answer_source_extra(source, value, 0)
    }

    /// Installs a scripted JSON answer for `source` (#2322), bounded alongside
    /// `extra_bytes` of page-side rules on the wasm web target.
    pub(crate) fn answer_source_extra(
        &self,
        source: &str,
        value: serde_json::Value,
        extra_bytes: usize,
    ) -> Result<(), String> {
        self.set_source_entry("answer", source, None, None, Some(value), extra_bytes)
    }

    fn set_source_entry(
        &self,
        verb: &str,
        source: &str,
        times: Option<u32>,
        message: Option<String>,
        source_value: Option<serde_json::Value>,
        extra_bytes: usize,
    ) -> Result<(), String> {
        if source.is_empty() || source.contains(['\t', '\r', '\n']) {
            return Err(format!(
                "{verb} source needs a source name without tabs or newlines"
            ));
        }
        self.replace_entry_extra(
            Fault {
                family: FaultFamily::Source,
                prefix: source.into(),
                times,
                left: times,
                message,
                source_value,
                ..Default::default()
            },
            extra_bytes,
        )
    }

    /// Arms `hold source <source>` (LLP 1103 D5a). Arming an armed hold
    /// changes nothing.
    pub(crate) fn hold_source(&self, source: &str) -> Result<(), String> {
        check_hold_source(source)?;
        if self.source_held(source) {
            return Ok(());
        }
        self.replace_entry(Fault {
            family: FaultFamily::HoldSource,
            prefix: source.into(),
            ..Default::default()
        })
    }

    /// Whether `source` is held (LLP 1103 D5a).
    pub(super) fn source_held(&self, source: &str) -> bool {
        self.table().iter().any(|f| f.is_source_hold(source))
    }

    /// Whether `source` has an armed scripted answer (`answer source`).
    pub(super) fn has_source_answer(&self, source: &str) -> bool {
        self.table().iter().any(|f| {
            f.family == FaultFamily::Source
                && f.live()
                && f.prefix == source
                && f.source_value.is_some()
        })
    }

    /// Whether the table has any `holdSource` entry, armed or not (a render refuses it).
    pub fn has_source_hold(&self) -> bool {
        (self.table().iter()).any(|f| f.family == FaultFamily::HoldSource)
    }

    /// The asks `fail source` has failed for `source`: re-arming keeps the
    /// count, so it rises exactly when one fails an ask of `source`.
    pub(super) fn source_failures(&self, source: &str) -> u64 {
        (self.table().iter())
            .filter(|f| f.family == FaultFamily::Source && f.prefix == source)
            .map(|f| u64::from(f.failure_hits))
            .sum()
    }

    /// Whether `other` holds the same sources under the same armings. A
    /// native replacement booted under the holds it was carried commits only
    /// while the live table has exactly those (LLP 1103 D5a): a result it kept
    /// under a hold released or armed again since would wait for a release
    /// that never publishes it, and one it published under a hold armed since
    /// was never held.
    pub fn same_holds(&self, other: &Faults) -> bool {
        let holds = |faults: &Faults| {
            let mut holds: Vec<(String, u64)> = (faults.table().iter())
                .filter(|f| f.family == FaultFamily::HoldSource && f.armed)
                .map(|f| (f.prefix.clone(), f.arm))
                .collect();
            holds.sort_unstable();
            holds
        };
        holds(self) == holds(other)
    }

    /// Whether the table has a source rule (`fail source` or `answer source`) for `source`.
    pub fn has_source_rule(&self, source: &str) -> bool {
        (self.table().iter()).any(|f| f.family == FaultFamily::Source && f.prefix == source)
    }

    /// The `Source` entries as launch lines, or `None` when the table holds none.
    pub fn source_spec(&self) -> Option<String> {
        let entries: Vec<_> = (self.table().iter())
            .filter(|f| f.family == FaultFamily::Source)
            .cloned()
            .collect();
        (!entries.is_empty()).then(|| table_spec(&entries))
    }

    /// Parse `spec`, refusing empty tables and entries outside [`FaultFamily::Source`].
    pub fn parse_source_only(spec: &str) -> Result<Faults, String> {
        const ONLY: &str = "faults: only source rules are allowed in a checkpoint";
        let parsed = Faults::parse_admitting(spec, |family| match family {
            FaultFamily::Source => Ok(()),
            _ => Err(ONLY.into()),
        })?;
        (!parsed.is_empty())
            .then_some(parsed)
            .ok_or_else(|| ONLY.into())
    }

    /// Launch fault table merged with a development checkpoint's remaining `Source` rules by name,
    /// bounded alongside `extra_bytes` of page-side non-source rules on a driven Wasm boot.
    pub(crate) fn for_checkpoint(spec: Option<&str>, extra_bytes: usize) -> Result<Faults, String> {
        let mut faults = Faults::for_boot(None)?;
        if let Some(spec) = spec {
            let carried = Faults::parse_source_only(spec)?;
            let mut table = faults.table();
            let mut next = table.clone();
            for rule in carried.table().iter() {
                next.retain(|f| f.family != FaultFamily::Source || f.prefix != rule.prefix);
                next.push(rule.clone());
            }
            table_fits_extra(&next, extra_bytes)?;
            *table = next.clone();
            drop(table);
            faults.parsed = next.into();
        }
        Ok(faults)
    }

    /// Removes `source`'s hold; whether one was armed.
    pub(super) fn release_source_hold(&self, source: &str) -> bool {
        let mut table = self.table();
        let before = table.len();
        table.retain(|f| !f.is_source_hold(source));
        table.len() < before
    }

    /// One more result kept under `source`'s hold. A carried table may
    /// already hold the largest count, which then stays.
    pub(super) fn count_hold_source_hit(&self, source: &str) {
        if let Some(f) = self.table().iter_mut().find(|f| f.is_source_hold(source)) {
            f.hits = f.hits.saturating_add(1);
        }
    }

    /// Stops failing `source`; its hits stay for the test's check.
    pub(crate) fn pass_source(&self, source: &str) -> bool {
        let mut table = self.table();
        let mut found = false;
        for entry in table
            .iter_mut()
            .filter(|f| f.family == FaultFamily::Source && f.prefix == source)
        {
            entry.armed = false;
            found = true;
        }
        found
    }

    /// Consume a live source-boundary fault or scripted answer for `source`.
    /// When `answers_only` is true, `fail source` entries are ignored (reserved sources).
    pub(crate) fn take_source(&self, source: &str, answers_only: bool) -> Option<SourceFault> {
        let mut table = self.table();
        let entry = table.iter_mut().find(|f| {
            f.family == FaultFamily::Source
                && f.live()
                && f.prefix == source
                && (!answers_only || f.source_value.is_some())
        })?;
        entry.hits += 1;
        entry.left = entry.left.map(|n| n - 1);
        if let Some(value) = entry.source_value.clone() {
            drop(table);
            self.push_log(format!("source answered (driver fixture): {source}"));
            return Some(SourceFault::Answer(value));
        }
        entry.failure_hits += 1;
        let msg = entry
            .message
            .clone()
            .unwrap_or_else(|| "source failed (driver fault)".into());
        drop(table);
        self.push_log(format!("source failed (driver fault): {source}: {msg}"));
        Some(SourceFault::Fail(msg))
    }

    pub(super) fn count_stream_hit(&self, prefix: &str, method: Option<&str>, is_failure: bool) {
        if let Some(entry) = self.table().iter_mut().find(|f| {
            f.family == FaultFamily::Stream
                && f.same_prefix(prefix)
                && f.method.as_deref() == method
        }) {
            entry.hits += 1;
            if is_failure {
                entry.failure_hits += 1;
            }
        }
    }

    pub(super) fn count_stream_failure(&self, prefix: &str, method: Option<&str>) {
        if let Some(entry) = self.table().iter_mut().find(|f| {
            f.family == FaultFamily::Stream
                && f.same_prefix(prefix)
                && f.method.as_deref() == method
        }) {
            entry.failure_hits += 1;
        }
    }

    /// Whether a fetch of `url` fails, counting it: the longest live prefix
    /// it starts with decides.
    pub fn take(&self, url: &str) -> bool {
        self.take_response(url, false).is_some()
    }

    fn take_response(&self, url: &str, answers: bool) -> Option<Option<Response>> {
        self.take_method(url, "GET", answers)
    }

    fn take_method(&self, url: &str, method: &str, answers: bool) -> Option<Option<Response>> {
        let mut table = self.table();
        let hit = table
            .iter_mut()
            .filter_map(|f| {
                f.match_priority(FaultFamily::Fetch, url, method, answers)
                    .map(|p| (p, f))
            })
            .max_by_key(|(p, _)| *p)
            .map(|(_, f)| f);
        match hit {
            Some(f) => {
                f.hits += 1;
                if counts_as_failure(f.response.as_deref()) {
                    f.failure_hits += 1;
                }
                f.left = f.left.map(|n| n - 1);
                Some(f.response.as_deref().cloned())
            }
            _ => None,
        }
    }

    /// Whether a live fault is armed for exactly `point`, uncounted: it holds
    /// a presence move there until it is passed (LLP 1133.010 §9, drive 4).
    pub fn holds(&self, point: &str) -> bool {
        self.table().iter().any(|f| {
            f.family == FaultFamily::Fetch
                && f.live()
                && f.response.is_none()
                && f.same_prefix(point)
        })
    }

    /// Whether the table holds nothing.
    pub fn is_empty(&self) -> bool {
        self.table().is_empty()
    }

    /// The table as `state.faults` shows it: `prefix`, `times`, `left`
    /// (`null` without a count), `hits`, cumulative `failureHits`, `armed`
    /// and, for an answer, `response`.
    pub fn json(&self) -> String {
        self.json_with_parked(|_, _| 0)
    }

    pub(super) fn json_with_parked(&self, parked: impl Fn(&str, Option<&str>) -> u32) -> String {
        let n = |c: Option<u32>| c.map_or("null".to_string(), |n| n.to_string());
        let mut out = String::from("[");
        for (i, f) in self.table().iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"prefix\":");
            crate::json::quote(&f.prefix, &mut out);
            if f.family == FaultFamily::Hold {
                out.push_str(",\"family\":\"hold\"");
            } else if f.family == FaultFamily::Stream {
                out.push_str(",\"family\":\"stream\"");
            } else if f.family == FaultFamily::Source {
                out.push_str(",\"family\":\"source\"");
            } else if f.family == FaultFamily::HoldSource {
                out.push_str(",\"family\":\"holdSource\"");
            }
            if let Some(message) = &f.message {
                out.push_str(",\"message\":");
                crate::json::quote(message, &mut out);
            }
            if let Some(method) = &f.method {
                out.push_str(",\"method\":");
                crate::json::quote(method, &mut out);
            }
            out.push_str(&format!(
                ",\"times\":{},\"left\":{},\"hits\":{},\"armed\":{}",
                n(f.times),
                n(f.left),
                f.hits,
                f.armed
            ));
            out.push_str(&format!(",\"failureHits\":{}", f.failure_hits));
            if f.family == FaultFamily::Hold {
                out.push_str(&format!(
                    ",\"parked\":{}",
                    parked(&f.prefix, f.method.as_deref())
                ));
            }
            if let Some(response) = &f.response {
                out.push_str(&format!(
                    ",\"response\":{}",
                    response_json(response, f.after_ms)
                ));
            }
            if let Some(stream) = &f.stream {
                out.push_str(&format!(",\"stream\":{}", stream_fixture_json(stream)));
            }
            if let Some(answer) = &f.source_value {
                out.push_str(&format!(",\"hasAnswer\":true,\"answer\":{answer}"));
            }
            out.push('}');
        }
        out.push(']');
        out
    }

    /// Share the live fault table across an in-process reload while starting a
    /// fresh fetch log isolated from retiring requests of the replaced runner.
    pub(crate) fn share_table(&self) -> Self {
        Self {
            entries: self.entries.clone(),
            lines: self.lines.clone(),
            ..Default::default()
        }
    }

    pub(crate) fn fetches_empty(&self) -> bool {
        self.fetches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    /// `state.fetches` (#3518): each `answer fetch` fixture's count, and with
    /// `reveal` its last request, which only the test runner's revealed read sees.
    pub(crate) fn fetches_json(&self, reveal: bool) -> String {
        self.fetches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .to_json(reveal)
    }

    fn record_fetch(
        &self,
        prefix: &str,
        method: Option<&str>,
        seq: u64,
        request: Arc<RecordedRequest>,
    ) {
        self.fetches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .record(prefix, method, seq, request);
    }
}

impl<D: DataSource> Runner<D> {
    /// The session's driver faults (LLP 1103).
    pub fn faults(&self) -> &Faults {
        &self.faults
    }

    /// `state.faults` JSON including live `parked` counts for `hold fetch` entries.
    pub fn faults_json(&self) -> String {
        self.faults
            .json_with_parked(|prefix, method| self.held_fetch_parked_count(prefix, method))
    }

    fn request_admits_hold(&self, request: &Request, answers: bool) -> bool {
        if !answers
            || request.storage.is_some()
            || request.continuation.is_some()
            || !request.url.split_once("://").is_some_and(|(s, _)| {
                s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https")
            })
        {
            return false;
        }
        if !is_http_token(&request.method)
            || ["CONNECT", "TRACE", "TRACK"]
                .iter()
                .any(|m| request.method.eq_ignore_ascii_case(m))
        {
            return false;
        }
        if request.headers.iter().any(|(name, value)| {
            !is_http_token(name) || value.bytes().any(|b| matches!(b, 0 | b'\r' | b'\n'))
        }) {
            return false;
        }
        if request.body_from_refusal().is_some()
            || request.body_to_refusal().is_some()
            || request.long_poll_refusal().is_some()
            || request.keepalive_refusal().is_some()
        {
            return false;
        }
        if let Some(path) = request.body_from.as_deref() {
            if !self.covers_in(&self.grants(), "fs.read", path)
                || request
                    .grants
                    .as_deref()
                    .is_some_and(|g| !self.covers_in(g, "fs.read", path))
            {
                return false;
            }
        }
        if let Some(path) = request.body_to.as_deref() {
            if !self.covers_in(&self.grants(), "fs.write", path)
                || request
                    .grants
                    .as_deref()
                    .is_some_and(|g| !self.covers_in(g, "fs.write", path))
            {
                return false;
            }
        }
        true
    }

    /// What a host runs for a plain request instead of its transport, when
    /// a driver fault matches its URL (LLP 1103 D1, D2): the failure a
    /// refused connection is, `Failed { kind: Network }`, which a
    /// TypeScript source's `fetch` rejects with as `FetchError('Network')`.
    /// Long polls check each attempt through [`Runner::fetch_fault`]; other
    /// streams are not matched (D5). The journal says so.
    pub fn fault_dispatch(&mut self, r: &RequestOut) -> Option<Dispatch> {
        let request = &r.request;
        if request.is_native()
            || request.is_auth()
            || request.is_share_ack()
            || request.surface.is_some()
            || request.keepalive_refusal().is_some()
        {
            return None;
        }
        if self.faults.is_empty() {
            return None;
        }
        if request.stream {
            return self.stream_fault_dispatch(r);
        }
        // A fixture must not turn an ungranted request into a successful one.
        let answers = self.links.grants.is_some_and(|link| {
            (link.admitting)(&self.grants(), request.grants.as_deref(), &request.url).is_some()
        });
        // `hold fetch` sits in its own orthogonal family and wins before `answer`/`fail`,
        // after grants and request validation pass (LLP 1158.000, #2899).
        if let Some((hold_prefix, hold_method)) =
            self.faults.match_hold(&request.url, &request.method)
        {
            if !self.request_admits_hold(request, answers) {
                return None;
            }
            self.park_held_fetch(r.clone(), hold_prefix, hold_method);
            return Some(Dispatch::Held);
        }
        let (prefix, rule_method, response, after_ms) = self
            .faults
            .table()
            .iter()
            .filter_map(|f| {
                f.match_priority(FaultFamily::Fetch, &request.url, &request.method, answers)
                    .map(|p| (p, f))
            })
            .max_by_key(|(p, _)| *p)
            .map(|(_, f)| {
                (
                    f.prefix.clone(),
                    f.method.clone(),
                    f.response.clone(),
                    f.after_ms,
                )
            })?;
        if let Some(fixture) = response {
            let seq = r.ticket;
            let deferred = after_ms > 0 && self.now_ms.is_finite() && self.holds(r.ticket);
            // An immediate fixture's failure is counted where its work runs.
            if !deferred && counts_as_failure(Some(&fixture)) {
                self.fault_failed(r.ticket);
            }
            if deferred {
                self.delay_fetch_fixture_credit(
                    r.ticket,
                    self.now_ms,
                    after_ms,
                    request.timeout_ms,
                    Some(super::advance::fixture_replies::FetchCredit {
                        prefix: prefix.clone(),
                        fixture: fixture.clone(),
                        url: request.url.clone(),
                    }),
                );
            }
            let will_timeout = after_ms > 0 && request.timeout_ms.is_some_and(|ms| ms <= after_ms);
            let (faults, request) = (self.faults.clone(), request.clone());
            return Some(Dispatch::Run(Work::HttpResponse(Arc::new(move || {
                // Record the validated request when it reaches the substitute, before
                // checking response limits or parking an `after_ms` reply, using the
                // issue ticket so held/delayed completions preserve issue order.
                faults.record_fetch(
                    &prefix,
                    rule_method.as_deref(),
                    seq,
                    Arc::new(RecordedRequest::from_request(&request)),
                );
                let mut response = (*fixture).clone();
                if request.method.eq_ignore_ascii_case("HEAD") {
                    response.body.clear();
                }
                let ceiling = match request.http {
                    crate::HttpScheduling::Independent { max_response_bytes } => {
                        max_response_bytes as usize
                    }
                    _ if request.body_to.is_some() => {
                        if (200..300).contains(&response.status) {
                            crate::MAX_BODY_TO_BYTES as usize
                        } else {
                            crate::BODY_TO_HELD_BYTES as usize
                        }
                    }
                    _ => 64 * 1024 * 1024,
                };
                if response.body.len() > ceiling {
                    return Outcome::Failed {
                        kind: FailureKind::Refused,
                        message: "answer fetch exceeds the request's maxResponseBytes".into(),
                    };
                }
                // A delayed `exactBodyTo` fixture whose request timeout beats
                // `after_ms` skips writing the destination file; `park_fixture_reply`
                // holds this timeout until the virtual clock reaches `timeout_ms`.
                if request.body_to.is_some() && will_timeout {
                    let ms = request.timeout_ms.unwrap_or(0);
                    return Outcome::Failed {
                        kind: FailureKind::Timeout,
                        message: format!("the request timed out after {ms} ms"),
                    };
                }
                // Immediate fixtures credit hits/failures now; delayed fixtures
                // defer accounting until delivery/timeout in `fixture_replies.rs`
                // so a timeout credits `failureHits` once and an abort credits 0.
                if !deferred {
                    faults.count_fetch_delivery(&prefix, &fixture, false, &request.url);
                }
                Outcome::Response(response)
            }))));
        }
        self.faults
            .take_method(&request.url, &request.method, answers)?;
        self.fault_failed(r.ticket);
        let logged = Faults::log_url(&request.url);
        self.log(format!("fetch failed (driver fault): {logged}"));
        let message = format!("fetch failed (driver fault): {}", request.url);
        Some(Dispatch::Run(Work::Now(Box::new(move || {
            Outcome::Failed {
                kind: FailureKind::Network,
                message,
            }
        }))))
    }
}

#[cfg(test)]
#[test]
fn fixture_journal_strips_url_query_and_fragment() {
    let faults = Faults::default();
    faults
        .answer(
            "https://api.test/items",
            &serde_json::json!({ "status": 200, "headers": {}, "body": "{}" }),
        )
        .unwrap();
    let fixture = faults.table()[0].response.clone().unwrap();
    let url = "https://api.test/items?key=secret#access_token=tok";
    faults.count_fetch_delivery("https://api.test/items", &fixture, false, url);
    faults.count_fetch_delivery("https://api.test/items", &fixture, true, url);
    let logged: Vec<String> = faults.lines.lock().unwrap().drain(..).collect();
    assert_eq!(
        logged,
        vec![
            "fetch answered (driver fixture): https://api.test/items",
            "fetch timed out (driver fixture): https://api.test/items",
        ]
    );
}

#[cfg(test)]
#[path = "fault_prefix_tests.rs"]
mod prefix_tests;
#[cfg(test)]
#[path = "faults_tests.rs"]
mod tests;
