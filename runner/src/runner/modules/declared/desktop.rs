//! The desktop's modules substituted (LLP 1133.025 §11): a login item and
//! global shortcuts. Under the agent no login item is written and no hot
//! key registered; the runner keeps what the platform would say.
//!
//! - **`"login": "status"`** on a source answers its value with the
//!   registration the app made laid over it, and `launchedAtLogin` for a
//!   launch the agent's `--login` made. **`"register"`** and
//!   **`"unregister"`** on a send record the registration (`state`
//!   `enabled` with its `hidden`, or `disabled`) for the app, keeping a
//!   preferred `requires-approval`, and answer the status.
//! - **`"shortcut": "register"`** on a live source is a registration while
//!   something reads it: an entry `{id, keys, registered, reason}` of the
//!   source's `list`, answered as the entry. A reader's new `keys` lists the
//!   new entry before the old one goes, and the last reader's release
//!   unlists it (`release_idle`). The preferred value of the source sets
//!   `registered` and `reason` for every registration and check, as another
//!   app holding the chord would. `tap @ref` on a registered entry raises
//!   the list's event with a person's origin, as the press would, and keeps
//!   the entry (`"keep": true`). **`"check"`** on a send answers whether
//!   `keys` could be registered, listing nothing.
//! - On every route, a registration is open, numbered, from its first
//!   reader's read that is answered or sent on until no reader asks with
//!   its `id` and `keys`, a reader refused other keys included; a refused
//!   commit takes back what its readers joined (LLP 1133.002 D14). The
//!   host's dispatch of a read hands it to the implementation at once, so
//!   no release the runner decides later reaches it first, and refuses
//!   one its reader withdrew. A press of it, by reference or by the host
//!   with its number, runs under the causes it keeps ([`Registrar`], LLP
//!   1133.023 D7a). Once it has closed, or a read of it installed nothing,
//!   no press of it is heard; each press heard is owed one release, which
//!   is heard even after it closed ([`Owed`]).

use super::super::super::provenance::Cause;
use super::super::super::{DataSource, Runner, Target};
use super::super::samples::Reader;
use super::super::{error_code, Decision, Json, ModulesRow};
use super::Listed;
use crate::CallOrigin;
use serde_json::json;
use std::any::Any;

/// The registrations open at once, at most: as many as a host's adapter
/// holds (`host/painted/src/presenter/requests/packages.rs`).
const REGISTRATIONS_MAX: usize = 64;

/// ARIA's modifier names (`aria-keyshortcuts`).
const MODIFIERS: &[&str] = &["Alt", "Control", "Shift", "Meta"];

/// Why `keys` is not one `aria-keyshortcuts` chord, or `None` when it is:
/// modifiers from [`MODIFIERS`], each once, then one key, joined by `+`; or
/// a modifier pair (`Shift+Shift`), both of one modifier's keys held (LLP
/// 1133.025 D3). ARIA's space-separated alternatives are refused: one chord
/// per registration.
pub fn chord_refusal(keys: &str) -> Option<&'static str> {
    if crate::desktop::single_side_shortcut(keys).is_err() {
        return Some("invalid");
    }
    if keys.is_empty() || keys.contains(char::is_whitespace) {
        return Some("invalid");
    }
    let parts: Vec<&str> = keys.split('+').collect();
    if let [a, b] = parts[..] {
        if a == b && MODIFIERS.contains(&a) {
            return None;
        }
    }
    let Some((key, modifiers)) = parts.split_last() else {
        return Some("invalid");
    };
    let distinct = modifiers
        .iter()
        .enumerate()
        .all(|(i, m)| MODIFIERS.contains(m) && !modifiers[..i].contains(m));
    if key.is_empty() || MODIFIERS.contains(key) || !distinct {
        return Some("invalid");
    }
    None
}

/// What a press of a registration brings (LLP 1133.023 D7a).
#[derive(Clone, Copy)]
pub(in crate::runner) struct Registrar {
    /// The registration it is a press or release of; `None` for an event
    /// that names none, which carries no input.
    pub(in crate::runner) number: Option<u64>,
    /// Whether it is a press; else a release.
    pub(in crate::runner) press: bool,
    /// The join of every cause admitted to that registration since it
    /// opened.
    pub(in crate::runner) cause: Cause,
    /// The input kinds it carries: those named by the grant lines that
    /// admitted its registration, none where two admissions disagree, and
    /// none for a release.
    pub(in crate::runner) kinds: u8,
    /// Whether its source is a listed input-origin row (`"origin": {"input": [...]}`),
    /// whose admission already proved every cause is app or device.
    pub(in crate::runner) listed: bool,
}

/// A registration open since its first reader was admitted (LLP 1133.002
/// D14): a registration source's argument group, which its events name.
#[derive(Clone)]
pub(super) struct Open {
    /// Given when it opens, never again in the session.
    number: u64,
    /// Its source, by index in the plan.
    source: u32,
    /// Its normalized argument group: `{"id", "keys"}` for a shortcut
    /// registration, or the non-null options object for a `raises` source.
    args: Json,
    /// The join of every cause admitted to it since it opened.
    cause: Cause,
    /// The input kinds its press carries ([`Registrar::kinds`]).
    kinds: u8,
    /// Whether the last answer to a read of it that the runner saw says it
    /// is installed; `None` until one lands, as for data code's read, whose
    /// answer goes to data code.
    installed: Option<bool>,
    /// Whether its source declares `"raises"`: every listed event is an
    /// edge (no owed release) and a runtime reset releases it.
    raises: bool,
    /// Whether its source is a listed input-origin row.
    listed: bool,
}

/// A press heard whose release is owed: its registration's, raised on this
/// target, heard once even after the registration closed (LLP 1133.002
/// D14).
pub(super) struct Owed {
    number: u64,
    /// Its registration's source, by index in the plan.
    source: u32,
    /// The press's registration's cause, which its release runs under.
    cause: Cause,
}

/// The registration numbers a session gives (LLP 1133.002 D14): from 1,
/// never twice, the count carried across reloads.
#[derive(Clone)]
pub(in crate::runner) struct Numbers {
    /// Those the runner this one replaced held open, or owed a release,
    /// at most [`REGISTRATIONS_MAX`] of each. A host may keep their
    /// installations, so an event naming one names none of this runner's.
    before: Vec<u64>,
    /// The last given.
    pub(in crate::runner) last: u64,
}

impl Numbers {
    /// A runner's numbers, after the last the runner it replaces gave,
    /// whose registrations open or owed a release then `carried` names.
    pub(in crate::runner) fn carried(carried: Option<&crate::runner::Carried>) -> Self {
        let Some(carried) = carried else {
            return Self {
                before: Vec::new(),
                last: 0,
            };
        };
        let (last, live) = (carried.registrations, &carried.live_registrations);
        assert!(live.len() <= 2 * REGISTRATIONS_MAX, "{} live", live.len());
        debug_assert!(live.iter().all(|n| (1..=last).contains(n)));
        Self {
            before: live.clone(),
            last,
        }
    }
}

impl<D: DataSource> Runner<D> {
    /// Where the app's login item registration is kept: in the app's
    /// state, which every session reads.
    fn login_key(&self) -> String {
        format!("{}/login-item/registration", self.data.app_id())
    }

    /// The status a `"login": "status"` source answers, from `value`, its
    /// default and preferred value.
    pub(in crate::runner) fn login_status(&self, mut value: Json) -> Json {
        if super::super::error_code(&value).is_some() || !value.is_object() {
            return value;
        }
        let app = self.extensions.declared.app.as_ref();
        let kept = app.and_then(|a| {
            let a = a.lock().unwrap_or_else(|e| e.into_inner());
            a.get(&self.login_key()).cloned()
        });
        if let Some(kept) = kept {
            if value["state"] != "requires-approval" {
                value["state"] = kept["state"].clone();
            }
            value["hidden"] = kept["hidden"].clone();
        }
        let launch = self.extensions.declared.login_launch;
        value["launchedAtLogin"] = json!(launch.is_some());
        if let (Some(hidden), Json::Null) = (launch, &value["hidden"]) {
            value["hidden"] = json!(hidden);
        }
        value
    }

    /// Whether `row` is answered by this file's forms, here.
    pub(in crate::runner) fn desktop_form(&self, row: &ModulesRow) -> bool {
        let sub = self.substitute(row);
        let form = matches!(sub["login"].as_str(), Some("register" | "unregister"))
            || matches!(sub["shortcut"].as_str(), Some("register" | "check"));
        form && !self.unsupported_here(row)
    }

    /// A call of a desktop form: its answer, and what it changes.
    pub(in crate::runner) fn desktop_answer(&mut self, row: &ModulesRow, args: &Json) -> Json {
        let sub = self.substitute(row);
        match (sub["login"].as_str(), sub["shortcut"].as_str()) {
            (Some(op), _) => self.login_change(row, op == "register", args),
            (_, Some("register")) => self.shortcut_register(row, args),
            _ => self.shortcut_check(row, args),
        }
    }

    /// `registerLoginItem` or `unregisterLoginItem`: the registration kept
    /// for the app, the status answered and its readers asked again.
    fn login_change(&mut self, row: &ModulesRow, register: bool, args: &Json) -> Json {
        let Some(status) = (self.plan.modules.iter())
            .find(|m| {
                self.plan.str(m.extension) == self.plan.str(row.extension)
                    && self.substitute(m)["login"] == "status"
            })
            .cloned()
        else {
            return json!({ "error": "NotSupportedError" });
        };
        let kept = json!({
            "state": if register { "enabled" } else { "disabled" },
            "hidden": register && args["hidden"] == true,
        });
        let key = self.login_key();
        let app = self.app_state();
        app.lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, kept.clone());
        let answer = self.login_status(self.value_of(&status).unwrap_or(json!({})));
        let declared = self.plan.str(row.declared).to_owned();
        self.log(format!(
            "{declared}: {}",
            answer["state"].as_str().unwrap_or("")
        ));
        self.announce(&self.key(&status));
        answer
    }

    /// `--login`: this launch is the login item's (LLP 1133.025 §11), and
    /// `hidden` what its registration asked.
    pub(in crate::runner::modules) fn launch_login_linked(
        &mut self,
        hidden: bool,
    ) -> Result<String, String> {
        self.extensions.declared.login_launch = Some(hidden);
        self.log(format!(
            "launch --login{}",
            if hidden { " hidden" } else { "" }
        ));
        let keys: Vec<String> = (self.plan.modules.iter())
            .filter(|m| self.substitute(m)["login"] == "status")
            .map(|m| self.key(m))
            .collect();
        for key in keys {
            self.announce(&key);
        }
        Ok(json!({ "launch": "login", "hidden": hidden }).to_string())
    }

    /// The registered and reason a chord answers: invalid, else the
    /// preferred value's, else registered.
    fn chord_answer(&self, row: &ModulesRow, keys: &str) -> (bool, Json) {
        if let Some(reason) = chord_refusal(keys) {
            return (false, json!(reason));
        }
        if crate::desktop::single_side_shortcut(keys) == Ok(true) && self.host_target() != "macos" {
            return (false, json!("unsupported"));
        }
        let register = (self.plan.modules.iter())
            .find(|m| {
                self.plan.str(m.extension) == self.plan.str(row.extension)
                    && !m.send
                    && self.substitute(m)["shortcut"] == "register"
            })
            .cloned();
        let preferred = register.and_then(|r| self.preferred(&r));
        match preferred {
            Some(p) if p["registered"] == false => (false, p["reason"].clone()),
            _ => (true, Json::Null),
        }
    }

    /// A Contract read of a registration counts its reader with its
    /// arguments, as a bound live source's does (`bound.rs`), so a change of
    /// `keys` and the last reader's going can be told apart; a data-code
    /// read holds the registration until no reader of the name is left.
    pub(in crate::runner) fn note_registration_reader(&mut self, row: &ModulesRow, args: &Json) {
        let key = self.key(row);
        let mut args = args.clone();
        if let Some(map) = args.as_object_mut() {
            map.retain(|_, v| !v.is_null());
        }
        let group = args.to_string();
        if let Some((super::super::samples::Reader::Resource(i), _)) =
            &self.extensions.samples.asking
        {
            let i = *i;
            (self.extensions.readers.entry(key.clone()).or_default()).insert(i, group.clone());
            (self.extensions.groups.entry(key.clone()).or_default()).insert(group, args);
        }
        self.extensions.live.insert(key);
    }

    /// A read of a registration: listed (replacing the entry of its `id`
    /// with other `keys` only once that reader's old keys are released) and
    /// answered as the entry.
    fn shortcut_register(&mut self, row: &ModulesRow, args: &Json) -> Json {
        let id = args["id"].as_str().unwrap_or_default().to_owned();
        let keys = args["keys"].as_str().unwrap_or_default().to_owned();
        let (registered, reason) = self.chord_answer(row, &keys);
        let fields = json!({ "id": id, "keys": keys, "registered": registered, "reason": reason });
        let extension = self.plan.str(row.extension).to_owned();
        let state = self.substitute(row)["list"]["state"]
            .as_str()
            .unwrap_or("globalShortcuts")
            .to_owned();
        let source = self
            .plan
            .str(self.plan.sources[row.source.0 as usize].name)
            .to_owned();
        let same = |e: &Listed| {
            e.fields.get("id") == Some(&fields["id"])
                && e.fields.get("keys") == Some(&fields["keys"])
        };
        let listed = self.entries(&extension, &state).into_iter().find(same);
        let reference = match &listed {
            Some(e) => e.reference,
            None => {
                self.next_ticket += 1;
                self.next_ticket - 1
            }
        };
        if !registered {
            if let Some(old) = &listed {
                self.end_shortcut_hold(row, old);
            }
        }
        let entry = Listed {
            reference,
            source,
            fields: fields.as_object().cloned().unwrap_or_default(),
        };
        self.with_list(&extension, &state, |entries| {
            entries.retain(|e| !same(e));
            entries.push(entry);
            ((), true)
        });
        if listed.is_none() {
            let how = if registered {
                "registered".to_owned()
            } else {
                format!("not registered ({})", reason.as_str().unwrap_or(""))
            };
            self.log(format!(
                "{}: {keys} for {id}: {how} @{reference}",
                self.key(row)
            ));
        }
        fields
    }

    /// Whether `row` is a registration source, whose reads hold
    /// registrations: `"shortcut": "register"` or a live source declaring
    /// `"raises"` (LLP 1133.002 D14).
    pub(in crate::runner) fn registers(&self, row: &ModulesRow) -> bool {
        if row.send {
            return false;
        }
        let sub = self.substitute(row);
        sub["shortcut"] == "register" || (row.live && sub["raises"].is_object())
    }

    /// Whether `row` is a live source declaring `"raises"`.
    fn is_raises_source(&self, row: &ModulesRow) -> bool {
        !row.send && row.live && self.substitute(row)["raises"].is_object()
    }

    /// Whether `extension` declares a live `"raises"` source that raises `event`.
    fn raises_event(&self, extension: &str, event: &str) -> bool {
        self.plan.modules.iter().any(|m| {
            self.plan.str(m.extension) == extension
                && self.is_raises_source(m)
                && self.substitute(m)["raises"]["events"]
                    .as_array()
                    .is_some_and(|es| es.iter().any(|e| e == event))
        })
    }

    /// The answer field that says whether a registration of `row` was installed.
    fn installed_field(&self, row: &ModulesRow) -> String {
        self.substitute(row)["raises"]["installed"]
            .as_str()
            .unwrap_or("registered")
            .to_owned()
    }

    /// Normalized registration group key for `row` and `args`: `{"id", "keys"}`
    /// for a shortcut registration, or the non-null options object for a
    /// `"raises"` live source.
    fn registration_key(&self, row: &ModulesRow, args: &Json) -> Json {
        if self.substitute(row)["shortcut"] == "register" {
            return json!({ "id": args["id"], "keys": args["keys"] });
        }
        let mut group = args.clone();
        match group.as_object_mut() {
            Some(map) => {
                map.retain(|_, v| !v.is_null());
                group
            }
            None => json!({}),
        }
    }

    /// Whether two argument groups identify the same registration of `row`.
    pub(in crate::runner) fn same_registration(
        &self,
        row: &ModulesRow,
        a: &Json,
        b: &Json,
    ) -> bool {
        self.registration_key(row, a) == self.registration_key(row, b)
    }

    /// Why a read of `row` with `args` names no registration: a shortcut
    /// registration requires string `id` and `keys` (LLP 1133.002 D14).
    /// Data code's arguments reach here unshaped.
    pub(in crate::runner::modules) fn registration_malformed(
        &self,
        row: &ModulesRow,
        args: &Json,
    ) -> Option<&'static str> {
        let shortcut = !row.send && self.substitute(row)["shortcut"] == "register";
        let named = args["id"].is_string() && args["keys"].is_string();
        (shortcut && !named).then_some("a registration's id and keys are strings")
    }

    /// The refusal of the host's dispatch of the runner's read of `row`,
    /// `native`, which its reader withdrew after it left the runner: it
    /// installs nothing (LLP 1133.002 D14). A read the runner issued
    /// carries its ticket (`listed.rs`), which no data code's does.
    pub(in crate::runner::modules) fn registration_withdrawn(
        &mut self,
        row: &ModulesRow,
        native: &crate::Request,
    ) -> Option<Json> {
        let ticket = native.mutation_ticket.filter(|_| self.registers(row))?;
        if self.pending.iter().any(|p| p.ticket == ticket) {
            return None;
        }
        self.log(format!(
            "{}: refused, request {ticket} was withdrawn",
            self.key(row)
        ));
        Some(json!({ "error": "AbortError", "message": "the read was withdrawn" }))
    }

    /// Whether a reader of `row` with `args` can join its registration:
    /// one is open, or one more fits under [`REGISTRATIONS_MAX`].
    pub(in crate::runner::modules) fn registration_room(
        &self,
        row: &ModulesRow,
        args: &Json,
    ) -> bool {
        let open = &self.extensions.declared.registrations;
        open.len() < REGISTRATIONS_MAX || self.open_at(row, args).is_some()
    }

    /// Whether the Contract resource currently being asked has already joined
    /// an open registration of `row` with `args` and is still awake (LLP
    /// 1133.002 D14): a refresh is not re-judged for input evidence.
    pub(in crate::runner::modules) fn reader_joined_registration(
        &self,
        row: &ModulesRow,
        args: &Json,
    ) -> bool {
        let Some((Reader::Resource(i), _)) = self.extensions.samples.asking else {
            return false;
        };
        let awake = self
            .resources
            .get(i)
            .is_some_and(|r| r.state.as_ref().is_some_and(|s| !s.asleep));
        if !awake || self.open_at(row, args).is_none() {
            return false;
        }
        let key = self.key(row);
        self.extensions
            .readers
            .get(&key)
            .and_then(|readers| readers.get(&i))
            .is_some_and(|group| {
                let parsed;
                let group = match self
                    .extensions
                    .groups
                    .get(&key)
                    .and_then(|gs| gs.get(group))
                {
                    Some(g) => g,
                    None => {
                        parsed = serde_json::from_str(group).unwrap_or_default();
                        &parsed
                    }
                };
                self.same_registration(row, group, args)
            })
    }

    fn open_at(&self, row: &ModulesRow, args: &Json) -> Option<usize> {
        let key = self.registration_key(row, args);
        self.extensions
            .declared
            .registrations
            .iter()
            .position(|o| o.source == row.source.0 && o.args == key)
    }

    /// A read of registration source `row` with `args`, by the reader
    /// asking now, was decided (LLP 1133.002 D14). One answered, or sent on
    /// to be, joins the registration of its argument group. One refused
    /// leaves its reader holding nothing of other arguments, so the
    /// registration it read before closes once no other reader asks with
    /// them (`release_idle`).
    pub(in crate::runner::modules) fn registration_decided(
        &mut self,
        row: &ModulesRow,
        args: &Json,
        cause: Cause,
        decision: &Decision,
    ) {
        match decision {
            Decision::Now(answer) if error_code(answer).is_some() => {
                self.leave_registration(row, args)
            }
            Decision::Now(answer) => {
                let field = self.installed_field(row);
                let installed = answer[&field] == true;
                self.join_registration(row, args, cause, Some(installed));
            }
            Decision::Forward | Decision::Hold(_) => self.join_registration(row, args, cause, None),
        }
    }

    /// The Contract reader asking `row` now, refused its read with `args`,
    /// has left the registration it read before where that was of another
    /// argument group.
    fn leave_registration(&mut self, row: &ModulesRow, args: &Json) {
        let Some((Reader::Resource(i), _)) = self.extensions.samples.asking else {
            return;
        };
        let key = self.key(row);
        let group = self
            .extensions
            .readers
            .get(&key)
            .and_then(|readers| readers.get(&i))
            .cloned();
        let kept = group.is_some_and(|group| {
            let parsed;
            let group = match self
                .extensions
                .groups
                .get(&key)
                .and_then(|gs| gs.get(&group))
            {
                Some(g) => g,
                None => {
                    parsed = serde_json::from_str(&group).unwrap_or_default();
                    &parsed
                }
            };
            self.same_registration(row, group, args)
        });
        if !kept {
            if let Some(readers) = self.extensions.readers.get_mut(&key) {
                readers.remove(&i);
            }
        }
    }

    /// A reader of `row` admitted under `cause` joins the registration of
    /// its argument group, which opens with it, numbered, when none is open;
    /// `installed` is what its answer said, where it has one.
    fn join_registration(
        &mut self,
        row: &ModulesRow,
        args: &Json,
        cause: Cause,
        installed: Option<bool>,
    ) {
        assert!(
            self.registration_room(row, args),
            "no room for {}",
            self.key(row)
        );
        // Input evidence is no authority: what a press carries is `kinds`.
        let cause = cause.unowned().without_input();
        let kinds = self.admitted_kinds(row, args);
        let raises = self.is_raises_source(row);
        let listed = self.listed_kinds(row).is_some();
        match self.open_at(row, args) {
            Some(at) => {
                let joined =
                    self.join_causes(self.extensions.declared.registrations[at].cause, cause);
                let open = &mut self.extensions.declared.registrations[at];
                open.cause = joined;
                if open.kinds != kinds {
                    open.kinds = 0;
                }
                open.installed = installed.or(open.installed);
            }
            None => {
                self.registrations.last += 1;
                let number = self.registrations.last;
                // The hosts take a number from 1 through 2^53 - 1.
                assert!(number < 1 << 53, "registration {number}");
                let reg_args = self.registration_key(row, args);
                self.extensions.declared.registrations.push(Open {
                    number,
                    source: row.source.0,
                    args: reg_args,
                    cause,
                    kinds,
                    installed,
                    raises,
                    listed,
                });
            }
        }
        debug_assert!(self.extensions.declared.registrations.len() <= REGISTRATIONS_MAX);
    }

    /// A read of `row` for `target` settled with `answer`, `None` for a
    /// read that failed: what it says, for a Contract reader, of the
    /// registration it read (LLP 1133.002 D14). A refusal or a failure
    /// installed nothing.
    pub(in crate::runner::modules) fn registration_answered(
        &mut self,
        row: &ModulesRow,
        target: Target,
        answer: Option<&Json>,
    ) {
        let Target::Resource(reader) = target else {
            return;
        };
        if !self.registers(row) {
            return;
        }
        let readers = self.extensions.readers.get(&self.key(row));
        let Some(group) = readers.and_then(|r| r.get(&reader)) else {
            return;
        };
        let group: Json = serde_json::from_str(group).unwrap_or_default();
        if let Some(at) = self.open_at(row, &group) {
            let field = self.installed_field(row);
            let installed = answer.is_some_and(|a| error_code(a).is_none() && a[&field] == true);
            self.extensions.declared.registrations[at].installed = Some(installed);
        }
    }

    /// The number of `row`'s open registration of `args`, which a read of
    /// it names to the implementation, and the implementation names on
    /// each of its events.
    pub(in crate::runner) fn registration_number(
        &self,
        row: &ModulesRow,
        args: &Json,
    ) -> Option<u64> {
        let at = self.open_at(row, args)?;
        Some(self.extensions.declared.registrations[at].number)
    }

    /// The input kinds a press of `row`'s registration carries (LLP 1133.023
    /// D7a): those the grant rows name of the lines a read with `args` needs
    /// and its admission holds.
    fn admitted_kinds(&self, row: &ModulesRow, args: &Json) -> u8 {
        let held: Vec<&str> = (self.module_grants().lines())
            .filter_map(|l| l.split_whitespace().next())
            .collect();
        let sub = self.substitute(row);
        let mut kinds = 0;
        for (_, line) in self.named_grants(row, &sub, args) {
            let lines: Vec<&str> = match line {
                Json::Array(any) => any.iter().filter_map(Json::as_str).collect(),
                Json::String(one) => vec![one.as_str()],
                spec => spec["line"].as_str().into_iter().collect(),
            };
            for line in lines.into_iter().filter(|line| held.contains(line)) {
                kinds |= crate::device::heard_input(line).map_or(0, |input| input.bit());
            }
        }
        kinds
    }

    /// `row`'s registration of `args`, or each of its registrations (`None`),
    /// closes: no reader asks with them any longer. What closed, by number,
    /// with the arguments that name it.
    pub(in crate::runner) fn registrations_closed(
        &mut self,
        row: &ModulesRow,
        args: Option<&Json>,
    ) -> Vec<(u64, Json)> {
        let source = row.source.0;
        let match_key = args.map(|a| self.registration_key(row, a));
        let closes =
            |o: &mut Open| o.source == source && match_key.as_ref().is_none_or(|k| &o.args == k);
        let open = &mut self.extensions.declared.registrations;
        let named = |o: Open| (o.number, o.args);
        open.extract_if(.., closes).map(named).collect()
    }

    /// The registrations open, for a commit's checkpoint; `None` for none.
    pub(in crate::runner::modules) fn registrations_saved(&self) -> Option<Box<dyn Any>> {
        let open = &self.extensions.declared.registrations;
        (!open.is_empty()).then(|| Box::new(open.clone()) as Box<dyn Any>)
    }

    /// A refused commit's: the registrations open as it found them, with
    /// the joins its readers made taken back (LLP 1133.023 D7a). A number
    /// it gave stays given, and what an answer said of an installation
    /// stands, since the host made it: a read's refusal is itself a
    /// refused commit.
    pub(in crate::runner::modules) fn registrations_restore(
        &mut self,
        saved: Option<Box<dyn Any>>,
    ) {
        let mut open = saved.map_or_else(Vec::new, |saved| {
            *saved
                .downcast::<Vec<Open>>()
                .expect("a checkpoint saves the open registrations")
        });
        let now = &self.extensions.declared.registrations;
        for o in &mut open {
            if let Some(answered) = now.iter().find(|n| n.number == o.number) {
                o.installed = answered.installed;
            }
        }
        self.extensions.declared.registrations = open;
    }

    /// What a press of `open` brings; its release carries none of its
    /// kinds.
    fn registrar_of(open: &Open, press: bool) -> Registrar {
        Registrar {
            number: Some(open.number),
            press,
            cause: open.cause,
            kinds: if press { open.kinds } else { 0 },
            listed: open.listed,
        }
    }

    /// What a press of `row`'s open registration of `id` and `keys` brings.
    fn registrar(&self, row: &ModulesRow, id: &str, keys: &str, press: bool) -> Option<Registrar> {
        let at = self.open_at(row, &json!({ "id": id, "keys": keys }))?;
        Some(Self::registrar_of(
            &self.extensions.declared.registrations[at],
            press,
        ))
    }

    /// What a host's event of `extension` brings from a registration (LLP
    /// 1133.023 D7a). One that names its registration's `number` runs under
    /// it, and a release owed to a press heard runs under that press's
    /// registration's cause after it closed ([`Owed`]). One naming a
    /// registration not open or not `extension`'s, or one whose read
    /// answered that it installed nothing, is refused, for the caller to
    /// drop. One that names none, or one the runner this one replaced held
    /// ([`Numbers`]), runs under the join of each open shortcut registration
    /// of its `id` and chord without input; a `"raises"` event always needs
    /// its own open registration and is dropped otherwise.
    pub(in crate::runner::modules) fn native_registrar(
        &self,
        extension: &str,
        event: &str,
        args: &[Json],
        number: Option<u64>,
    ) -> Result<Option<Registrar>, String> {
        let raises_event = self.raises_event(extension, event);
        let Some(number) = number.filter(|n| !self.registrations.before.contains(n)) else {
            if raises_event {
                return Err(match number {
                    Some(n) => format!("registration {n} is not open"),
                    None => format!("{event} names no open registration"),
                });
            }
            return Ok(self.unnumbered_registrar(extension, event, args));
        };
        let declared = &self.extensions.declared;
        let open = declared.registrations.iter().find(|o| o.number == number);
        let owed = declared.owed.iter().find(|o| o.number == number);
        let source = (open.map(|o| o.source))
            .or(owed.map(|o| o.source))
            .ok_or_else(|| format!("registration {number} is not open"))?;
        let row = (self.plan.modules.iter())
            .find(|m| m.source.0 == source && self.plan.str(m.extension) == extension)
            .ok_or_else(|| format!("registration {number} is not {extension}'s"))?;
        let sub = self.substitute(row);
        let press = if let Some(events) = sub["raises"]["events"].as_array() {
            if !events.iter().any(|e| e == event) {
                return Err(format!("registration {number} raises no {event}"));
            }
            true
        } else {
            let tap = &sub["list"]["tap"];
            let press = tap["event"] == event;
            if !press && tap["releaseEvent"] != event {
                return Err(format!("registration {number} raises no {event}"));
            }
            press
        };
        match (open, owed) {
            (_, Some(owed)) if !press => Ok(Some(Registrar {
                number: Some(number),
                press,
                cause: owed.cause,
                kinds: 0,
                listed: false,
            })),
            (Some(open), _) if open.installed == Some(false) => {
                Err(format!("registration {number} installed nothing"))
            }
            (Some(open), _) => Ok(Some(Self::registrar_of(open, press))),
            (None, _) => Err(format!("registration {number} is not open")),
        }
    }

    /// Whether a registration's event, queued with `registrar`, is heard now
    /// (LLP 1133.002 D14), and if so whether a press of it may carry the
    /// input it was queued with: only once its read's answer said it is
    /// installed. A press is heard while its registration is open and no
    /// answer said it installed nothing, and is owed its release where its
    /// source raises one here; a release is heard once for each press heard,
    /// whether its registration is open or not.
    pub(in crate::runner::modules) fn registration_hears(
        &mut self,
        registrar: &Registrar,
    ) -> Result<bool, String> {
        let Some(number) = registrar.number else {
            return Ok(true);
        };
        let declared = &mut self.extensions.declared;
        if !registrar.press {
            let at = (declared.owed.iter().position(|o| o.number == number))
                .ok_or_else(|| format!("registration {number} has no press heard"))?;
            declared.owed.remove(at);
            return Ok(true);
        }
        let open = (declared.registrations.iter().find(|o| o.number == number))
            .ok_or_else(|| format!("registration {number} is not open"))?;
        if open.installed == Some(false) {
            return Err(format!("registration {number} installed nothing"));
        }
        let (installed, source) = (open.installed == Some(true), open.source);
        let row = (self.plan.modules.iter()).find(|m| m.source.0 == source);
        let releases = row.is_some_and(|row| {
            let tap = &self.substitute(row)["list"]["tap"];
            tap["releaseEvent"].is_string()
                && (tap["releaseTargets"].as_array())
                    .is_some_and(|ts| ts.iter().any(|t| t == self.host_target()))
        });
        if releases {
            let cause = registrar.cause;
            self.owe_release(Owed {
                number,
                source,
                cause,
            });
        }
        Ok(installed)
    }

    /// A press heard is owed its release, once. Past [`REGISTRATIONS_MAX`]
    /// owed, the oldest is owed no longer: a release that never came.
    fn owe_release(&mut self, owed: Owed) {
        let all = &mut self.extensions.declared.owed;
        if all.iter().any(|o| o.number == owed.number) {
            return;
        }
        if all.len() == REGISTRATIONS_MAX {
            let oldest = all.remove(0).number;
            self.log(format!(
                "registration {oldest}: its release is no longer owed"
            ));
        }
        self.extensions.declared.owed.push(owed);
        debug_assert!(self.extensions.declared.owed.len() <= REGISTRATIONS_MAX);
    }

    /// The numbers whose installations a host may keep past this runner,
    /// for the one that replaces it ([`Numbers`]): the shortcut registrations
    /// open, and those owed a release. `"raises"` registrations end at reset
    /// (LLP 1133.025 D3a).
    pub(in crate::runner) fn registrations_live_linked(&self) -> Vec<u64> {
        let declared = &self.extensions.declared;
        let open = declared
            .registrations
            .iter()
            .filter(|o| !o.raises)
            .map(|o| o.number);
        open.chain(declared.owed.iter().map(|o| o.number)).collect()
    }

    /// Release open `"raises"` registrations on bound routes when a runner is
    /// dropped at reload or session end, so host observers stop immediately
    /// (LLP 1133.025 D3a).
    pub(in crate::runner) fn release_dropped_registrations_linked(&mut self) {
        let Some(handler) = self.native_slot().extension_handler() else {
            return;
        };
        let open: Vec<Open> = self
            .extensions
            .declared
            .registrations
            .extract_if(.., |o| o.raises)
            .collect();
        if open.is_empty() {
            return;
        }
        let mut names = std::collections::BTreeSet::new();
        for o in open {
            let Some(row) = self
                .plan
                .modules
                .iter()
                .find(|m| m.source.0 == o.source)
                .cloned()
            else {
                continue;
            };
            if self.route(&row) == super::super::Route::Substitute {
                continue;
            }
            let extension = self.plan.str(row.extension).to_owned();
            let declared = self.plan.str(row.declared).to_owned();
            let owner = self.substitute(&row)["owner"].as_str().map(str::to_owned);
            let mut body = json!({
                "extension": extension,
                "release": declared,
                "args": o.args,
                "registration": o.number,
            });
            if let Some(owner) = &owner {
                body["owner"] = json!(owner);
            }
            handler(body.to_string().into_bytes(), crate::Reply::new(|_| {}));
            names.insert((extension, declared, owner));
        }
        for (extension, declared, owner) in names {
            let mut body = json!({ "extension": extension, "release": declared });
            if let Some(owner) = owner {
                body["owner"] = json!(owner);
            }
            handler(body.to_string().into_bytes(), crate::Reply::new(|_| {}));
        }
    }

    fn unnumbered_registrar(
        &self,
        extension: &str,
        event: &str,
        args: &[Json],
    ) -> Option<Registrar> {
        let [id, shortcut] = args else { return None };
        let keys = shortcut.get("keys")?.as_str()?;
        let id = id.as_str()?;
        if shortcut["id"] != id {
            return None;
        }
        let (mut installed, mut press) = (false, false);
        let mut heard: Option<Cause> = None;
        for row in (self.plan.modules.iter()).filter(|m| self.plan.str(m.extension) == extension) {
            let tap = &self.substitute(row)["list"]["tap"];
            if !self.registers(row) || tap["event"] != event && tap["releaseEvent"] != event {
                continue;
            }
            let Some(at) = self.open_at(row, &json!({ "id": id, "keys": keys })) else {
                continue;
            };
            let open = &self.extensions.declared.registrations[at];
            if open.installed == Some(false) {
                continue;
            }
            installed = true;
            press |= tap["event"] == event;
            heard = Some(heard.map_or(open.cause, |h| self.join_causes(h, open.cause)));
        }
        let cause = heard.filter(|_| installed)?;
        Some(Registrar {
            number: None,
            press,
            cause,
            kinds: 0,
            listed: false,
        })
    }

    /// `checkGlobalShortcut`: whether `keys` could be registered now.
    fn shortcut_check(&mut self, row: &ModulesRow, args: &Json) -> Json {
        let keys = args["keys"].as_str().unwrap_or_default().to_owned();
        let (registered, reason) = self.chord_answer(row, &keys);
        self.log(format!(
            "{}: {keys}: {}",
            self.key(row),
            if registered {
                "registered"
            } else {
                reason.as_str().unwrap_or("")
            }
        ));
        json!({ "keys": keys, "registered": registered, "reason": reason })
    }

    /// A registration source's readers no longer ask with `args`, or none
    /// is left (`None`): its entries go from the list, a held one released
    /// first, and its registrations close.
    pub(in crate::runner) fn shortcut_released(&mut self, row: &ModulesRow, args: Option<&Json>) {
        let extension = self.plan.str(row.extension).to_owned();
        let state = self.substitute(row)["list"]["state"]
            .as_str()
            .map(str::to_owned);
        let gone = |e: &Listed| {
            args.is_none_or(|a| {
                e.fields.get("id") == Some(&a["id"]) && e.fields.get("keys") == Some(&a["keys"])
            })
        };
        let removed = state.map_or_else(Vec::new, |state| {
            self.with_list(&extension, &state, |entries| {
                let removed: Vec<_> = entries.extract_if(.., |entry| gone(entry)).collect();
                let changed = !removed.is_empty();
                (removed, changed)
            })
        });
        for entry in removed {
            let reference = entry.reference;
            self.end_shortcut_hold(row, &entry);
            self.log(format!("{}: unregistered @{reference}", self.key(row)));
        }
        self.registrations_closed(row, args);
    }

    fn end_shortcut_hold(&mut self, row: &ModulesRow, entry: &Listed) {
        if self
            .extensions
            .declared
            .held_shortcuts
            .contains(&entry.reference)
        {
            if let Err(reason) = self.tap_registration(row, entry, Some("up")) {
                self.log(reason);
            }
        }
    }

    /// `tap @ref` on a registration (`"keep": true`): its event raised, as
    /// a press of the chord would, the entry kept; refused on one that is
    /// not registered.
    pub(super) fn tap_registration(
        &mut self,
        row: &ModulesRow,
        entry: &Listed,
        edge: Option<&str>,
    ) -> Result<String, String> {
        if entry.fields.get("registered") != Some(&json!(true)) {
            return Err(format!(
                "@{} is not registered ({}): no press reaches it",
                entry.reference,
                entry
                    .fields
                    .get("reason")
                    .and_then(Json::as_str)
                    .unwrap_or("unknown")
            ));
        }
        let tap = &self.substitute(row)["list"]["tap"];
        let edge = edge.filter(|_| tap["releaseEvent"].is_string());
        let up = tap["releaseEvent"].as_str().filter(|_| {
            tap["releaseTargets"]
                .as_array()
                .is_some_and(|ts| ts.iter().any(|t| t == self.host_target()))
        });
        let reference = entry.reference;
        let held = self.extensions.declared.held_shortcuts.contains(&reference);
        match edge {
            Some("down" | "up") if up.is_none() => {
                return Err("separate shortcut edges are unsupported here".into())
            }
            None | Some("down") if held => return Err(format!("@{reference} is already held")),
            Some("up") if !held => return Err(format!("@{reference} is not held")),
            None | Some("down" | "up") => (),
            Some(_) => return Err("a shortcut tap takes down, up, or no choice".into()),
        }
        let field = |name: &str| entry.fields.get(name).and_then(Json::as_str);
        let (id, keys) = (
            field("id").unwrap_or_default(),
            field("keys").unwrap_or_default(),
        );
        let press = self.registrar(row, id, keys, true);
        let fields = Json::Object(entry.fields.clone());
        let mut result = String::new();
        if edge != Some("up") {
            result = self.activate_entry(row, &fields, reference, press)?;
            if edge == Some("down") {
                self.extensions.declared.held_shortcuts.insert(reference);
                return Ok(result);
            }
        }
        if let Some(up) = up {
            let extension = self.plan.str(row.extension).to_owned();
            self.queue_module_event(
                &extension,
                up,
                super::entry_args(tap, &fields),
                (CallOrigin::App, None),
                false,
                press.map(|r| Registrar {
                    press: false,
                    kinds: 0,
                    ..r
                }),
            )?;
            if edge == Some("up") {
                self.extensions.declared.held_shortcuts.remove(&reference);
                return Ok(json!({"ref":reference,"event":up,"delivery":"substituted"}).to_string());
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::chord_refusal;

    #[test]
    fn a_chord_is_one_aria_shortcut_or_a_modifier_pair() {
        for ok in [
            "Meta+Shift+2",
            "Control+Alt+K",
            "F12",
            "Shift+Shift",
            "Meta+Meta",
        ] {
            assert_eq!(chord_refusal(ok), None, "{ok}");
        }
        for bad in [
            "",
            "Meta+K Control+K",
            "Meta+",
            "Shift",
            "Meta+Meta+K",
            "Shift+Control",
            "Hyper+K",
        ] {
            assert_eq!(chord_refusal(bad), Some("invalid"), "{bad}");
        }
    }
}
