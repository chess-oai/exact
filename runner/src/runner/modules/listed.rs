//! Listed input-origin module rows: load validation and admission (LLP 1133.002 D14, LLP 1124 D7 and D9).
//!
//! A row with `"origin": {"input": [...]}` is *listed* and *plain* when `origin` has only `input`
//! (non-empty distinct `window`, `shortcut`, `pointer`), `sync` is `""`, `request` is `"never"`,
//! its source is neither built-in nor shared, its declared name is not reserved (`exact:*`, `#`,
//! empty), settings carry only `origin`, `nameGrants`, `grants`, `unsupported`,
//! `implementationTargets`, `implementationOverrides`, `owner`, `from` naming itself, an
//! optional single non-asking `permission` object with `denied` and `whilePrompt`, and on a
//! live source `raises` (`{"events": [...], "installed": "..."}`), and no other row or view
//! shares its key, sync alias, agent-implementation extension, runner-constructed name or names
//! it in settings. Boot checks every row under its own name; `decide_listed` decides every listed
//! call and opens no ticket.

use super::super::faults::SourceFault;
use super::super::provenance::Cause;
use super::super::{DataError, DataSource, Runner, RunnerError, Target};
use super::{Decision, Json, ModulesRow, Route};
use crate::device::Input;
use crate::failure::FailureCode;
use crate::request::Answer;
use exact_plan::{Plan, TypesId, Value};
use serde_json::json;
use std::collections::BTreeMap;

/// Maximum staged or live issued Contract requests retained at once.
const MAX_ISSUED: usize = 256;

/// Compatibility revision of the listed input-origin reader ([`read_listed`]).
pub const LISTED_INPUT_REVISION: u32 = 3;

/// Input kinds admitted by a listed row (`"origin": {"input": [...]}`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListedKinds(u8);

impl ListedKinds {
    /// Whether `"window"` is listed.
    pub const fn window(self) -> bool {
        self.0 & Input::Window.bit() != 0
    }
    /// Bitmask of listed kinds (`window = 1`, `shortcut = 2`, `pointer = 4`).
    pub const fn bits(self) -> u8 {
        self.0
    }
    #[cfg(test)]
    pub(in crate::runner) const fn from_bits(bits: u8) -> ListedKinds {
        const ALL: u8 = Input::Window.bit() | Input::Shortcut.bit() | Input::Pointer.bit();
        assert!(bits != 0 && bits & !ALL == 0);
        ListedKinds(bits)
    }
}

/// How a `module_call_linked` request arrived from the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Issued {
    /// A Contract read (`Target::Resource`) the runner already admitted once under its ask's cause.
    Read,
    /// A Contract listed send (`Target::Mutation` / `Target::Sent`) keeping its ask's cause.
    Send,
    /// Data code, an unlisted send, or a forged/replayed call judged under `arriving_data_cause`.
    Data,
}

/// Boot-validated listed metadata held on [`Runner`].
pub(in crate::runner) struct Listed {
    rows: Vec<Option<ListedKinds>>,
    raises: Vec<bool>,
    any: bool,
    /// The runner's own requests whose dispatch keeps its ask's cause
    /// (`module_call_cause`), by source and body until `append_request`
    /// numbers them, then by ticket, each taken once (`bool`: Contract read).
    staged: Vec<(String, Vec<u8>, Cause, bool)>,
    issued: BTreeMap<u64, (Vec<u8>, Cause, bool)>,
}

/// Read `plan.modules[index]` from its stored settings text: `Ok(None)` if unlisted,
/// `Ok(Some(kinds))` if plain listed, or `Err(reason)` naming the first defect.
pub fn read_listed(plan: &Plan, index: usize) -> Result<Option<ListedKinds>, String> {
    assert!(index < plan.modules.len(), "row {index} out of bounds");
    let parsed = parse_object(plan.str(plan.modules[index].substitute))?;
    read_listed_with(plan, index, &parsed, None)
}

/// Validate every module row through [`read_listed`] and return the first listed row's
/// `package.declared` name. Target-neutral: the web's refusal is the caller's.
pub fn scan_listed(plan: &Plan) -> Result<Option<String>, String> {
    let rows = read_rows(plan).map_err(|e| format!("{e:?}"))?;
    Ok(rows.iter().position(Option::is_some).map(|i| {
        let r = &plan.modules[i];
        format!("{}.{}", plan.str(r.package), plan.str(r.declared))
    }))
}

fn read_listed_with(
    plan: &Plan,
    index: usize,
    parsed: &Json,
    all: Option<&[Json]>,
) -> Result<Option<ListedKinds>, String> {
    let row = &plan.modules[index];
    let map = parsed.as_object().expect("validated object");
    let origin = map.get("origin").and_then(Json::as_object);
    let Some((origin, input)) = origin.and_then(|o| Some((o, o.get("input")?))) else {
        return Ok(None);
    };
    if let Some(extra) = origin.keys().find(|k| k.as_str() != "input") {
        return Err(format!("listed `origin` has unexpected key `{extra}`"));
    }
    let Some(list) = input.as_array().filter(|a| !a.is_empty()) else {
        return Err("listed `origin.input` must be a non-empty list".into());
    };
    let mut bits = 0u8;
    for item in list {
        let Some(word) = item.as_str() else {
            return Err("listed `origin.input` entries must be strings".into());
        };
        let Some(kind) = Input::named(word) else {
            return Err(format!("unknown input kind `{word}`"));
        };
        let bit = kind.bit();
        if bits & bit != 0 {
            return Err(format!("repeated input kind `{word}`"));
        }
        bits |= bit;
    }
    let (sync, req) = (plan.str(row.sync), plan.str(row.request));
    if !sync.is_empty() {
        return Err(format!("listed row cannot have sync `{sync}`"));
    }
    if req != "never" {
        return Err(format!("listed row must have request `never`, got `{req}`"));
    }
    let Some(src_name) = source_name(plan, row.source) else {
        return Err(format!(
            "listed row source id {} out of bounds",
            row.source.0
        ));
    };
    if exact_plan::runner_owned_source(src_name) || crate::native_geometry::is_geometry(src_name) {
        return Err(format!(
            "listed row cannot use built-in source `{src_name}`"
        ));
    }
    let decl = plan.str(row.declared);
    if decl.is_empty() || decl.starts_with("exact:") || decl.contains('#') {
        return Err(format!("listed row declared name `{decl}` is reserved"));
    }
    let strings = |v: &Json| v.as_array().is_some_and(|a| a.iter().all(Json::is_string));
    for (k, v) in map {
        let ok = match k.as_str() {
            "origin" => true,
            "nameGrants" | "grants" | "unsupported" => strings(v),
            "implementationTargets" | "implementationOverrides" => strings(v),
            "owner" => v.is_string(),
            "from" => v.as_str() == Some(decl),
            "permission" => valid_listed_permission(v, decl),
            "raises" => !row.send && row.live && valid_raises(v),
            _ => return Err(format!("listed row cannot carry setting `{k}`")),
        };
        if !ok {
            return Err(format!("listed row has invalid `{k}`"));
        }
    }
    let (ext, pkg) = (plan.str(row.extension), plan.str(row.package));
    if plan.views.iter().any(|v| plan.str(v.extension) == ext) {
        return Err(format!(
            "listed row `{decl}` shares extension `{ext}` with a module view"
        ));
    }
    let key = row_key(ext, decl, map.get("owner").and_then(Json::as_str));
    let base = row_key(ext, decl, None);
    for (j, other) in plan.modules.iter().enumerate().filter(|(j, _)| *j != index) {
        if other.source == row.source || source_name(plan, other.source) == Some(src_name) {
            return Err(format!(
                "listed row shares source `{src_name}` with row {j}"
            ));
        }
        let owned;
        let ov = match all {
            Some(objs) => &objs[j],
            None => {
                owned = parse_object(plan.str(other.substitute))
                    .map_err(|e| format!("row {j}: {e}"))?;
                &owned
            }
        };
        let (oe, op) = (plan.str(other.extension), plan.str(other.package));
        let (od, osync) = (plan.str(other.declared), plan.str(other.sync));
        let o_owner = ov.get("owner").and_then(Json::as_str);
        if row_key(oe, od, o_owner) == key || (oe == ext && od == decl) {
            return Err(format!("listed row shares key `{key}` with row {j}"));
        }
        let same = op == pkg || oe == ext;
        if !osync.is_empty() && (row_key(oe, osync, o_owner) == key || (same && osync == decl)) {
            return Err(format!(
                "listed row `{decl}` matches sync `{osync}` of `{op}.{od}`"
            ));
        }
        if oe == ext {
            if ov["implementation"] == true {
                return Err(format!(
                    "listed row `{decl}` shares extension `{ext}` with agent implementation `{op}.{od}`"
                ));
            }
            if ov["agent"]
                .as_object()
                .is_some_and(|a| a.contains_key(decl))
            {
                return Err(format!(
                    "listed row `{decl}` collides with agent word of `{op}.{od}`"
                ));
            }
            let implicit = (decl == "icons" && !ov["appIcon"].is_null())
                || (decl == "pinSupported" && ov["shortcuts"] == "pin")
                || (decl == "devices" && (!ov["devices"].is_null() || !ov["device"].is_null()))
                || (decl == "tags" && !ov["arrival"].is_null());
            if implicit {
                return Err(format!(
                    "listed row `{decl}` collides with runner-constructed name of `{op}.{od}`"
                ));
            }
        }
        if contains_string(ov, |s| (same && s == decl) || s == key || s == base) {
            return Err(format!("listed row `{decl}` is named by `{op}.{od}`"));
        }
    }
    const ALL: u8 = Input::Window.bit() | Input::Shortcut.bit() | Input::Pointer.bit();
    debug_assert!(bits != 0 && bits & !ALL == 0);
    Ok(Some(ListedKinds(bits)))
}

fn settings_error(plan: &Plan, row: &ModulesRow, reason: String) -> RunnerError {
    RunnerError::InvalidModuleSettings {
        module: format!("{}.{}", plan.str(row.package), plan.str(row.declared)),
        reason,
    }
}

/// Validate every module row's settings under its own name, then read each row's listed kinds.
fn read_rows(plan: &Plan) -> Result<Vec<Option<ListedKinds>>, RunnerError> {
    let objects = (plan.modules.iter())
        .map(|r| parse_object(plan.str(r.substitute)).map_err(|e| settings_error(plan, r, e)))
        .collect::<Result<Vec<_>, _>>()?;
    let rows = (0..plan.modules.len())
        .map(|i| {
            read_listed_with(plan, i, &objects[i], Some(&objects))
                .map_err(|e| settings_error(plan, &plan.modules[i], e))
        })
        .collect::<Result<Vec<_>, _>>()?;
    debug_assert_eq!(rows.len(), plan.modules.len());
    Ok(rows)
}

/// [`read_rows`] for a boot, which refuses a listed row on the web.
pub(in crate::runner) fn listed_rows(plan: &Plan) -> Result<Listed, RunnerError> {
    let rows = read_rows(plan)?;
    let first = rows.iter().position(Option::is_some);
    if let (crate::page::Platform::Web, Some(i)) = (crate::page::Platform::at_boot(), first) {
        let msg = "[web-listed-input] listed `origin.input` is unavailable on the web";
        return Err(settings_error(plan, &plan.modules[i], msg.into()));
    }
    let raises = plan
        .modules
        .iter()
        .zip(&rows)
        .map(|(r, listed)| {
            listed.is_some()
                && !r.send
                && r.live
                && serde_json::from_str::<Json>(plan.str(r.substitute))
                    .ok()
                    .is_some_and(|v| v["raises"].is_object())
        })
        .collect();
    Ok(Listed {
        rows,
        raises,
        any: first.is_some(),
        staged: Vec::new(),
        issued: BTreeMap::new(),
    })
}

fn source_name(plan: &Plan, id: exact_plan::SourcesId) -> Option<&str> {
    plan.sources.get(id.0 as usize).map(|s| plan.str(s.name))
}

fn valid_raises(v: &Json) -> bool {
    let Some(obj) = v.as_object() else {
        return false;
    };
    if obj.len() != 2 || !obj.contains_key("events") || !obj.contains_key("installed") {
        return false;
    }
    let Some(installed) = obj.get("installed").and_then(Json::as_str) else {
        return false;
    };
    if installed.is_empty() {
        return false;
    }
    let Some(events) = obj.get("events").and_then(Json::as_array) else {
        return false;
    };
    if events.is_empty() {
        return false;
    }
    let mut seen = Vec::with_capacity(events.len());
    for item in events {
        let Some(name) = item.as_str() else {
            return false;
        };
        if name.is_empty()
            || name.starts_with("exact:")
            || name.contains('#')
            || seen.contains(&name)
        {
            return false;
        }
        seen.push(name);
    }
    true
}

fn parse_object(raw: &str) -> Result<Json, String> {
    let v: Json = serde_json::from_str(raw).map_err(|e| format!("settings are not JSON: {e}"))?;
    v.is_object()
        .then_some(v)
        .ok_or_else(|| "settings must be a JSON object".into())
}

fn row_key(ext: &str, decl: &str, owner: Option<&str>) -> String {
    owner.map_or_else(|| format!("{ext}.{decl}"), |o| format!("{ext}.{decl}#{o}"))
}

fn valid_listed_permission(v: &Json, decl: &str) -> bool {
    let Some(map) = v.as_object() else {
        return false;
    };
    let non_empty = |v: &Json| v.as_str().is_some_and(|s| !s.is_empty());
    let state = |v: &Json| {
        v.as_str()
            .is_some_and(|s| matches!(s, "granted" | "prompt" | "denied"))
    };
    let strings = |v: &Json| v.as_array().is_some_and(|a| a.iter().all(Json::is_string));
    let Some(name) = map.get("name").and_then(Json::as_str) else {
        return false;
    };
    if name.is_empty() || name.ends_with('*') || !map.get("denied").is_some_and(non_empty) {
        return false;
    }
    let Some(while_prompt) = map.get("whilePrompt").and_then(Json::as_object) else {
        return false;
    };
    if !while_prompt.get("error").is_some_and(non_empty)
        || !while_prompt.iter().all(|(k, v)| match k.as_str() {
            "error" => non_empty(v),
            "message" => v.is_string(),
            _ => false,
        })
    {
        return false;
    }
    map.iter().all(|(k, v)| match k.as_str() {
        "name" | "denied" | "whilePrompt" => true,
        "status" => v.as_str().is_some_and(|s| !s.is_empty() && s != decl),
        "field" => non_empty(v),
        "initial" => {
            state(v)
                || v.as_object()
                    .is_some_and(|m| !m.is_empty() && m.values().all(state))
        }
        "targets" | "grants" => strings(v),
        _ => false,
    })
}

fn contains_string(root: &Json, matches: impl Fn(&str) -> bool) -> bool {
    let mut stack = vec![root];
    while let Some(v) = stack.pop() {
        match v {
            Json::String(s) if matches(s) => return true,
            Json::Array(items) => stack.extend(items),
            Json::Object(map) => stack.extend(map.values()),
            _ => {}
        }
    }
    false
}

impl<D: DataSource> Runner<D> {
    pub(super) fn listed_kinds(&self, row: &ModulesRow) -> Option<ListedKinds> {
        if !self.listed.any {
            return None;
        }
        debug_assert_eq!(self.listed.rows.len(), self.plan.modules.len());
        let rows = &self.plan.modules;
        self.listed.rows[rows.iter().position(|m| m.source == row.source)?]
    }

    pub(in crate::runner) fn is_listed_source(&self, source: &str) -> bool {
        if !self.listed.any {
            return false;
        }
        debug_assert_eq!(self.listed.rows.len(), self.plan.modules.len());
        self.plan.modules.iter().enumerate().any(|(i, m)| {
            self.listed.rows[i].is_some()
                && self.plan.str(self.plan.sources[m.source.0 as usize].name) == source
        })
    }

    /// Whether any module row in the plan is a listed live registration source.
    pub(in crate::runner) fn has_listed_registrations(&self) -> bool {
        self.listed.any && self.listed.raises.iter().any(|&r| r)
    }

    /// Whether `source` is a listed live registration source (`"origin": {"input": [...]}`
    /// with `"raises"`), whose joining resource read keeps the commit's input evidence
    /// (LLP 1133.002 D14).
    pub(in crate::runner) fn is_listed_registration_source(&self, source: &str) -> bool {
        if !self.listed.any {
            return false;
        }
        debug_assert_eq!(self.listed.raises.len(), self.plan.modules.len());
        self.plan.modules.iter().enumerate().any(|(i, m)| {
            self.listed.raises[i]
                && self.plan.str(self.plan.sources[m.source.0 as usize].name) == source
        })
    }

    /// Stage a Contract forward until `append_request` assigns its ticket:
    /// a listed mutation's, and a registration's read (`declared/desktop.rs`),
    /// Stage a runner-issued Contract forward so its dispatch (`module_call_cause`)
    /// keeps its ask's cause instead of falling through to `arriving_data_cause`.
    pub(super) fn stage_listed_forward(
        &mut self,
        row: &ModulesRow,
        target: Target,
        body: &[u8],
        cause: Cause,
    ) {
        let is_read = matches!(target, Target::Resource(_));
        let staged = is_read || self.listed_kinds(row).is_some();
        if staged {
            let src = self.plan.str(self.plan.sources[row.source.0 as usize].name);
            if self.listed.staged.len() >= MAX_ISSUED {
                self.listed.staged.remove(0);
            }
            self.listed
                .staged
                .push((src.to_owned(), body.to_vec(), cause, is_read));
        }
    }

    /// Drop a staged listed forward whose commit or send was discarded before `append_request`.
    pub(in crate::runner) fn discard_listed_forward(&mut self, body: &[u8]) {
        if self.listed.staged.is_empty() {
            return;
        }
        if let Some(i) = self
            .listed
            .staged
            .iter()
            .rposition(|(_, b, _, _)| b == body)
        {
            self.listed.staged.remove(i);
        }
    }

    /// Bind a staged Contract forward to its `append_request` ticket:
    /// whether one was.
    pub(in crate::runner) fn bind_listed_forward(
        &mut self,
        ticket: u64,
        source: &str,
        body: &[u8],
    ) -> bool {
        if self.listed.staged.is_empty() {
            return false;
        }
        let Some(i) = (self.listed.staged.iter()).position(|(s, b, _, _)| s == source && b == body)
        else {
            return false;
        };
        let (_, body, cause, is_read) = self.listed.staged.remove(i);
        self.prune_listed_issued();
        if self.listed.issued.len() >= MAX_ISSUED {
            let oldest = *self.listed.issued.keys().next().expect("non-empty");
            self.listed.issued.remove(&oldest);
        }
        self.listed.issued.insert(ticket, (body, cause, is_read));
        true
    }

    fn prune_listed_issued(&mut self) {
        if self.listed.issued.is_empty() {
            return;
        }
        let pending = &self.pending;
        let aborts = &self.module_aborts;
        self.listed.issued.retain(|ticket, _| {
            !aborts.contains(ticket)
                && pending
                    .iter()
                    .any(|p| p.ticket == *ticket && !p.refused && p.refusal.is_none())
        });
    }

    /// Clear `mutation_ticket` on any outgoing request that is not a live mutation's own
    /// native call or an issued forward (`append_request`), so no data-source request can
    /// forge another ticket.
    pub(in crate::runner) fn clear_unowned_mutation_tickets(
        &self,
        requests: &mut [crate::RequestOut],
    ) {
        for r in requests {
            let issued = self.listed.issued.contains_key(&r.ticket);
            let owned = r.request.mutation_ticket == Some(r.ticket)
                && r.request.is_native()
                && self
                    .pending
                    .iter()
                    .any(|p| p.ticket == r.ticket && (p.target.mutation().is_some() || issued));
            if !owned {
                r.request.mutation_ticket = None;
            }
        }
    }

    /// Cause for `module_call_linked`, and whether the call is a runner-issued Contract
    /// read or listed send: each keeps its exact bound cause once at dispatch; data-code,
    /// forged, replayed and other calls fall through to `arriving_data_cause`.
    pub(super) fn module_call_cause(
        &mut self,
        row: &ModulesRow,
        native: &crate::Request,
    ) -> (Cause, Issued) {
        let ticket = native.mutation_ticket;
        let issues = !row.send || self.listed_kinds(row).is_some();
        if let (true, Some(t)) = (issues, ticket) {
            self.prune_listed_issued();
            let src = self.plan.str(self.plan.sources[row.source.0 as usize].name);
            let own = !self.module_aborts.contains(&t)
                && self
                    .pending
                    .iter()
                    .any(|p| p.ticket == t && p.source == src && !p.refused && p.refusal.is_none());
            if own
                && self
                    .listed
                    .issued
                    .get(&t)
                    .is_some_and(|(body, _, _)| body.as_slice() == native.body.as_slice())
            {
                self.sample();
                let (_, cause, is_read) = self.listed.issued.remove(&t).expect("checked");
                return (cause, if is_read { Issued::Read } else { Issued::Send });
            }
        }
        let from = ticket.map_or(Cause::none(), |t| self.ticket_cause(t));
        (
            self.arriving_data_cause().with_input_from(from),
            Issued::Data,
        )
    }

    /// Decide a call to a plain listed row after `admitted()`'s shared checks; opens no ticket.
    /// A listed registration source judges input evidence once when a reader joins: a refresh
    /// by an already-joined reader is not judged again, while data code is always refused
    /// (LLP 1133.002 D14).
    pub(super) fn decide_listed(
        &mut self,
        row: &ModulesRow,
        args: &Json,
        cause: Cause,
        kinds: ListedKinds,
    ) -> Decision {
        if self.unavailable(row) || self.unsupported_here(row) {
            return Decision::Now(json!({ "error": "NotSupportedError" }));
        }
        let joined = self.registers(row) && self.reader_joined_registration(row, args);
        if cause.is_data() || (!joined && !cause.admits_input(kinds, self.now_ms, self.page.hidden))
        {
            let key = self.key(row);
            let origin = cause.origin().word();
            self.log(format!("{key}: refused, person-required ({origin} origin)"));
            self.call_person_required();
            let err = json!({ "error": "NotAllowedError", "message": "person-required" });
            return Decision::Now(err);
        }
        if let Some(refused) = self.listed_permission(row) {
            return Decision::Now(refused);
        }
        if self.registers(row) && !self.registration_room(row, args) {
            self.log(format!(
                "{}: refused, too many open registrations",
                self.key(row)
            ));
            let message = "too many open registrations";
            return Decision::Now(json!({ "error": "QuotaExceededError", "message": message }));
        }
        if let Some(value) = self.preferred(row) {
            if self.registers(row) && super::error_code(&value).is_none() {
                self.note_registration_reader(row, args);
            }
            return Decision::Now(value);
        }
        if self.route(row) == Route::Real {
            return Decision::Forward;
        }
        let msg = format!("{}: no implementation bound", self.plan.str(row.package));
        Decision::Now(json!({ "error": "NotSupportedError", "message": msg }))
    }

    /// Permission refusal for a listed row's single non-asking permission, checked after input
    /// evidence without opening a ticket. On `Route::Real` the platform decides unless the drive
    /// set the permission state explicitly.
    fn listed_permission(&self, row: &ModulesRow) -> Option<Json> {
        let sub = self.substitute(row);
        let permission = &sub["permission"];
        let name = permission["name"].as_str()?;
        if self.route(row) == Route::Real && !self.extensions.permission.contains_key(name) {
            return None;
        }
        match self.own_permission_state(name, permission).as_str() {
            "denied" => Some(json!({ "error": permission["denied"] })),
            "prompt" => Some(permission["whilePrompt"].clone()),
            _ => None,
        }
    }

    /// Scripted `source_answer` hook or `answer source` / `fail source` for a Contract listed call,
    /// consulted only when admission selected `Decision::Forward`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn listed_scripted(
        &mut self,
        row: &ModulesRow,
        decision: &Decision,
        target: Target,
        source: &str,
        args_json: &Json,
        args: &[Value],
        ty: TypesId,
    ) -> Option<Result<Answer, DataError>> {
        if self.listed_kinds(row).is_none() || !matches!(decision, Decision::Forward) {
            return None;
        }
        if let Some(answer) = self
            .seams
            .source_answer
            .and_then(|f| f(&mut self.data, source, args, ty))
        {
            if let Target::Resource(i) = target {
                let res = self.plan.str(self.resource_row(i).name).to_owned();
                self.log(super::super::lines::query(&res, source));
                self.count_ask(i);
            }
            if self.registers(row) {
                self.note_registration_reader(row, args_json);
                let json = answer.as_ref().ok().and_then(|v| {
                    exact_js_value::Shape::from_plan(&self.plan, ty)
                        .ok()
                        .and_then(|s| exact_js_value::to_json(v, &s).ok())
                });
                self.registration_answered(row, target, json.as_ref());
            }
            return Some(answer.map(Answer::Now));
        }
        let fault = self.faults.take_source(source, false)?;
        if let Target::Resource(i) = target {
            self.source_fault_ask = Some(i);
            let res = self.plan.str(self.resource_row(i).name).to_owned();
            self.log(super::super::lines::query(&res, source));
            self.count_ask(i);
        }
        self.take_fault_logs();
        let out = match &fault {
            SourceFault::Fail(msg) => Err(DataError::Failed(
                FailureCode::Error,
                msg.clone(),
                String::new(),
            )),
            SourceFault::Answer(json) => crate::entry::decode_source_answer(&self.plan, ty, json)
                .map(Answer::Now)
                .map_err(|e| DataError::Interface(format!("answer source {source}: {e}"))),
        };
        if self.registers(row) {
            self.note_registration_reader(row, args_json);
            let answered = match (&fault, &out) {
                (SourceFault::Answer(json), Ok(_)) => Some(json),
                _ => None,
            };
            self.registration_answered(row, target, answered);
        }
        Some(out)
    }
}
