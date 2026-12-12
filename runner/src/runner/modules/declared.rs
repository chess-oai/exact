//! A send that answers nothing (LLP 1133.004 D5) and the forms of the
//! agent's substitute a module declares for it (§7), so a third party's
//! module is substituted as the standard library's is:
//!
//! - **Admission**, per name: `asks` holds a call under a `permission`
//!   ticket while `prompt` and refuses it while `denied`; `request` asks
//!   while `prompt` and answers the status in every other state; `none` is
//!   never held or refused (`modules.rs`, `decide`).
//! - **A keyed list** in the agent's state: `"list": {"state", "key", "at",
//!   "launch", "tap"}` on a send adds an entry (its options as written, a
//!   `ref`, and `delivered`), replacing the one with its key; `"unlist":
//!   key` takes it away. An entry whose `at` time the agent clock has not
//!   reached is not yet delivered. `tap @ref` on a delivered entry does what
//!   the platform's click would: it opens the entry's `navigate` field, or
//!   raises the declared event as an activation, and retires the entry.
//!   `launch` names the launch flag that hands a relaunched app one entry.
//! - **An app's list** (`"scope": "app"`), with a due time, the person's
//!   choices and `update` (LLP 1133.030 D12 item 2): `app_list.rs`.
//! - **Checks** every supported route holds a call to (`"checks"`, LLP
//!   1133.030 D2; skipped on a target a send's declaration leaves out):
//!   exactly `one` of some options, an instant option `after` now, options
//!   at least a `min`, options `nonEmpty`, each refused with its `error`.
//! - **An entry that changes** (`update.rs`, LLP 1133.033 D21): a list's
//!   `with`, `absent`, `stamp`, `refuse`, `ends` and `inCall`; `when`'s
//!   alternatives, `set`'s value forms, and a choice's own `when`, `set`
//!   and `event`, so a call is listed and its state moves.
//! - **A value** in the agent's state: `"set": {"state", "scope", "from",
//!   "absent", "zero"}` sets it from the option `from` (`absent` when the
//!   call leaves it out, `zero` for 0), or to `value`. `"scope": "app"`
//!   keeps it in the host's app-wide state ([`AppState`]), which every
//!   session of the app reads, as two documents of one web app share one
//!   badge.
//!
//! On a target a send's declaration leaves out (`declared_unsupported_here`),
//! the call does nothing on every route without waiting for its module to
//! bind, notes the absence once per name and target in the journal (never as
//! a refusal), and answers `NotSupportedError` to data code. Otherwise,
//! outside the agent a bound implementation takes the call and journals its
//! own outcome, and a data-code call settles from its reply.

use super::super::provenance::Cause;
use super::super::{CommitReceipt, DataSource, Runner, RunnerError};
use super::{error_code, response, CallOrigin, Json, ModulesRow, Pending, Waits};
use crate::request::{Dispatch, Outcome, Reply, Work};
use crate::HoldAnswer;
use exact_plan::Value;
use serde_json::{json, Map};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

mod app_icon;
mod app_list;
mod desktop;
pub(in crate::runner) use desktop::{Numbers, Registrar};
mod handed;
mod notification_group;
mod reach;
mod region_list;
mod update;
mod wake_list;

pub(in crate::runner) use handed::{CHOSEN, HYDRATED};

/// The host's app-wide state: one per app, shared by its sessions.
pub type AppState = Arc<Mutex<BTreeMap<String, Json>>>;

#[derive(Default)]
pub(in crate::runner) struct Declared {
    /// The registrations open now, oldest first (`desktop.rs`).
    registrations: Vec<desktop::Open>,
    /// The presses heard whose release is owed, oldest first.
    owed: Vec<desktop::Owed>,
    held_shortcuts: std::collections::BTreeSet<u64>,
    /// Each keyed list, by its state name, oldest first.
    lists: BTreeMap<String, Vec<Listed>>,
    /// Pending presentations in reverse deadline order. The oldest due entry is last.
    shows: Vec<ListShow>,
    /// The session's values, by state name.
    values: BTreeMap<String, Json>,
    /// The app's values; a session the host shares none with keeps its own.
    app: Option<AppState>,
    /// Effects held on a permission ticket.
    held: Vec<HeldEffect>,
    /// The host binds its modules after first pixel and has not yet
    /// ([`Runner::hold_modules`]).
    pub(super) modules_held: bool,
    /// The statements stated while the modules are held, in order, each
    /// with its commit's cause: made when the hold ends.
    pub(super) statements_waiting_for_binding: Vec<(ModulesRow, Vec<Value>, Cause)>,
    /// Native statements still awaiting the platform, counted by invocation.
    pub(super) statements: Arc<Mutex<BTreeMap<u64, usize>>>,
    /// What a bound implementation's refusals said, for the journal.
    lines: Arc<Mutex<Vec<String>>>,
    /// What a registration a wake runs for keeps beside its options, by `ref`.
    wake_meta: BTreeMap<u64, wake_list::Meta>,
    /// The shortcut list and the content index (`reach.rs`).
    reach: reach::Reach,
    /// Each app-scoped list's revision this session last heard, by its key.
    seen: BTreeMap<String, u64>,
    /// A launch the login item made (`--login`), and whether its
    /// registration asked `hidden` (`desktop.rs`).
    login_launch: Option<bool>,
    /// The alternate icon the session shows, none for the primary (`app_icon.rs`).
    app_icon: Option<String>,
    /// Answerless sends already noted as unsupported in this session, keyed by
    /// `(declared_name, target)` (bounded by `plan.modules.len()` per target).
    noted_unsupported: std::collections::BTreeSet<(String, String)>,
    /// Committed module effects kept for differential observation (`observe_module_effects`).
    pub(super) observed_effects: Option<Vec<(String, Vec<Value>)>>,
}

impl Declared {
    pub(super) fn has_hold(&self, hold: u64) -> bool {
        self.held.iter().any(|h| h.hold == hold)
    }

    pub(super) fn held_for<'a>(&'a self, permission: &'a str) -> impl Iterator<Item = u64> + 'a {
        self.held
            .iter()
            .filter(move |h| h.permission == permission)
            .map(|h| h.hold)
    }
}

/// One entry of a keyed list.
#[derive(Clone)]
struct Listed {
    reference: u64,
    /// The send that listed it, by its source's name in the plan.
    source: String,
    /// Its options as the call wrote them, `null` for one left out.
    fields: Map<String, Json>,
}

struct ListShow {
    state: String,
    at: f64,
    reference: u64,
    extension: String,
    event: String,
    args: Vec<Json>,
}

struct HeldEffect {
    hold: u64,
    source: String,
    args: Json,
    /// The permission its ticket asks: its own, or one its own requires.
    permission: String,
    cause: Cause,
    /// A data-code call's reply, settled when the ticket is answered.
    reply: Option<Arc<Mutex<Pending>>>,
}

/// What a call of a send that answers nothing did now.
enum Effect {
    /// Done, or refused with `{"error": …}`.
    Now(Json),
    /// Held on the permission ticket.
    Held,
}

impl<D: DataSource> Runner<D> {
    /// Share the host's app-wide state with this session (§7: `"scope":
    /// "app"`), before anything sets it.
    pub(super) fn share_app_state_linked(&mut self, state: AppState) {
        self.extensions.declared.app = Some(state);
    }

    pub(in crate::runner) fn app_state(&mut self) -> AppState {
        self.extensions
            .declared
            .app
            .get_or_insert_with(Default::default)
            .clone()
    }

    /// Whether `row` is a send that answers nothing (`"answers": null`).
    pub(in crate::runner) fn is_effect(&self, row: &ModulesRow) -> bool {
        row.send && self.substitute(row)["effect"] == true
    }

    /// The commands of this commit from `first` that are a module's sends
    /// answering nothing: taken off, to run once the commit stands.
    pub(super) fn take_module_effects_linked(
        &mut self,
        first: usize,
    ) -> Vec<(ModulesRow, Vec<Value>)> {
        let mut out = Vec::new();
        let mut i = first;
        while i < self.commands.len() {
            let row = self.plan.module_named(&self.commands[i].name).cloned();
            match row.filter(|r| self.is_effect(r)) {
                Some(row) => out.push((row, self.commands.remove(i).args)),
                None => i += 1,
            }
        }
        out
    }

    /// Run the effects a commit stated, in order, once it stands.
    pub(super) fn run_module_effects_linked(&mut self, effects: Vec<(ModulesRow, Vec<Value>)>) {
        let cause = self.cause();
        for (row, args) in effects {
            if let Some(observed) = &mut self.extensions.declared.observed_effects {
                let name = self
                    .plan
                    .str(self.plan.sources[row.source.0 as usize].name)
                    .to_owned();
                observed.push((name, args.clone()));
            }
            if self.extensions.declared.modules_held && self.waits_for_binding(&row) {
                self.log(super::super::lines::unsent(
                    self.plan.str(row.declared),
                    true,
                ));
                self.extensions
                    .declared
                    .statements_waiting_for_binding
                    .push((row, args, cause));
            } else {
                self.run_module_effect(&row, &args, cause);
            }
        }
    }

    /// Whether a bind can change what answers `row`: it has an
    /// implementation on this target, the runner does not keep its list,
    /// and it is not a statement declared unsupported on this target.
    pub(super) fn waits_for_binding(&self, row: &ModulesRow) -> bool {
        self.implementation_here(row)
            && !self.kept_by_runner(row)
            && !(self.is_effect(row) && self.declared_unsupported_here(row))
    }

    /// End the hold and make the statements that waited, each under the
    /// cause of the commit that stated it.
    pub(super) fn release_modules_linked(&mut self) {
        let declared = &mut self.extensions.declared;
        declared.modules_held = false;
        for (row, args, cause) in std::mem::take(&mut declared.statements_waiting_for_binding) {
            self.as_cause(cause, |r| r.run_module_effect(&row, &args, cause));
        }
    }

    fn run_module_effect(&mut self, row: &ModulesRow, args: &[Value], cause: Cause) {
        let (mut args, non_finite) = self.args_json_checked(row, args);
        self.clamp_bounds(row, &mut args);
        self.resolve_of(row, &mut args);
        let _ = self.module_effect(row, args, &non_finite, None, cause);
    }

    /// One call of a send that answers nothing, from Contract (`reply`
    /// none) or data code.
    fn module_effect(
        &mut self,
        row: &ModulesRow,
        args: Json,
        non_finite: &[String],
        reply: Option<Arc<Mutex<Pending>>>,
        cause: Cause,
    ) -> Effect {
        let declared = self.plan.str(row.declared).to_owned();
        // The member, person, grant, origin and foreground rules every call
        // is held to (LLP 1133.002 D14), before anything else.
        if let Some(refused) = self.admit_prefix(row, cause) {
            return Effect::Now(refused);
        }
        // Where the declaration leaves this target out, the call does nothing
        // whatever its arguments name (LLP 1133.004 D5).
        let absent = self.is_effect(row) && self.declared_unsupported_here(row);
        if let Err((err, why, person)) = self.admit_gate(row, &args, cause, absent) {
            self.log(format!("{}: refused, {why}", self.key(row)));
            if person {
                self.call_person_required();
            }
            return Effect::Now(err);
        }
        // A send that answers nothing does nothing on a target its declaration
        // leaves out, on every route, noted once per name and target (LLP
        // 1133.004 D5).
        if absent {
            let target = self.host_target().to_owned();
            if self
                .extensions
                .declared
                .noted_unsupported
                .insert((declared.clone(), target.clone()))
            {
                self.log(format!(
                    "{declared}: not supported on {target}, where each call does nothing"
                ));
            }
            return Effect::Now(json!({ "error": "NotSupportedError" }));
        }
        if self.host_target() == "android" && self.substitute(row)["list"]["androidGroups"] == true
        {
            if let Some(message) =
                notification_group::invalid(&self.plan, row, &args["android"], reply.is_some())
            {
                self.log(format!("{declared}: refused: TypeError: {message}"));
                return Effect::Now(json!({ "error": "TypeError", "message": message }));
            }
        }
        if let Some(refusal) = self.effect_refusal(row, &args, non_finite) {
            self.log(format!(
                "{declared}: refused: {}",
                refusal["error"].as_str().unwrap_or_default()
            ));
            return Effect::Now(refusal);
        }
        // The implementation answers: bound as in production, or, for an
        // interface that is its own substitute, told it runs under the agent.
        if self.route(row) != super::Route::Substitute {
            let extension = self.plan.str(row.extension).to_owned();
            self.ensure_boot_preferred(&extension);
            let mut request = self.as_cause(cause, |r| r.bound_request(row, args, None));
            if row.send {
                request.body = super::bound::with_authority(&request.body, self.module_grants());
            }
            let lines = self.extensions.declared.lines.clone();
            let slot = self.native_slot();
            let Some(handler) = slot.extension_handler() else {
                return Effect::Now(json!({ "error": "NotSupportedError" }));
            };
            // A background action owns a native statement until its reply;
            // ordinary wakes keep fire-and-forget statements (LLP 1133.004 stage 2).
            let owner = match reply.is_none() && self.action_owns(cause.owner()) {
                true => cause.owner(),
                false => 0,
            };
            let statements = self.extensions.declared.statements.clone();
            if owner != 0 {
                *statements
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .entry(owner)
                    .or_default() += 1;
            }
            let pending = reply.clone();
            handler(
                request.body,
                Reply::new(move |outcome| {
                    let refused = match &outcome {
                        Outcome::Response(r) => serde_json::from_slice::<Json>(&r.body)
                            .ok()
                            .and_then(|v| error_code(&v).map(str::to_owned)),
                        Outcome::Failed { message, .. } => Some(message.clone()),
                        _ => None,
                    };
                    if let Some(why) = refused {
                        let mut lines = lines.lock().unwrap_or_else(|e| e.into_inner());
                        lines.push(format!("{declared}: refused: {why}"));
                        drop(lines);
                        slot.changed("");
                    }
                    if let Some(pending) = &pending {
                        Pending::complete(pending, outcome);
                    }
                    if owner != 0 {
                        let mut owned = statements.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(count) = owned.get_mut(&owner) {
                            *count -= 1;
                            if *count == 0 {
                                owned.remove(&owner);
                            }
                        }
                        drop(owned);
                        slot.changed("");
                    }
                }),
            );
            return match reply {
                Some(_) => Effect::Held,
                None => Effect::Now(Json::Null),
            };
        }
        let said = self.say_person_required(row, &args, true, cause);
        // The permission that settles the call: its own, or one it requires.
        let sub = self.substitute_for(row, &args);
        let permission = &sub["permission"];
        let state = (permission["name"].as_str())
            .filter(|_| sub["admission"] != "none")
            .map(|name| self.permission_state(name));
        let denied = json!({ "error": permission["denied"] });
        match state.as_deref() {
            Some("denied") => {
                self.log(format!(
                    "{declared}: refused: {}",
                    permission["denied"].as_str().unwrap_or_default()
                ));
                Effect::Now(denied)
            }
            Some("prompt") if self.asks(row, true) && said => Effect::Now(denied),
            Some("prompt") if self.asks(row, true) => {
                let source = self
                    .plan
                    .str(self.plan.sources[row.source.0 as usize].name)
                    .to_owned();
                let permission = self.permission_name(row, &args);
                let hold =
                    self.device_hold(row, declared, Waits::Permission, cause, &permission, &args);
                self.extensions.declared.held.push(HeldEffect {
                    hold,
                    source,
                    args,
                    permission,
                    cause,
                    reply,
                });
                Effect::Held
            }
            // A call naming no entry that can do it fails (`spans.rs`).
            _ => match (self.decide_of(row, &args))
                .map_or_else(|| self.apply_effect(row, &args), Err)
            {
                Ok(()) => {
                    self.effect_played(row, &args, cause);
                    Effect::Now(self.effect_answer(row, &args))
                }
                Err(refusal) => {
                    let code = refusal["error"].as_str().unwrap_or_default();
                    self.log(format!("{declared}: refused: {code}"));
                    Effect::Now(refusal)
                }
            },
        }
    }

    /// Why a call of `row` with `args` is refused before its permission: a
    /// target the send cannot run on (an answering send's, or one where the
    /// app binds another implementation over this name's), a declared check,
    /// or an `update` with nothing in the state it changes.
    fn effect_refusal(&self, row: &ModulesRow, args: &Json, non_finite: &[String]) -> Option<Json> {
        let real = self.route(row) != super::Route::Substitute;
        if self.unsupported_here(row) {
            debug_assert!(
                !(self.is_effect(row) && self.declared_unsupported_here(row)),
                "answerless sends declared unsupported here return before effect_refusal"
            );
            return Some(json!({ "error": "NotSupportedError" }));
        }
        let now = self.time.epoch_at_zero + self.now_ms;
        let sub = self.substitute(row);
        let is_non_finite = |o: &str| non_finite.iter().any(|k| k == o);
        for check in sub["checks"].as_array().into_iter().flatten() {
            let given = |o: &Json| o.as_str().map(|o| &args[o]).filter(|v| !v.is_null());
            let present = |o: &Json| {
                o.as_str()
                    .is_some_and(|o| !args[o].is_null() || is_non_finite(o))
            };
            let names = |k: &str| check[k].as_array().cloned().unwrap_or_default();
            let fails = if check["one"].is_array() {
                names("one").iter().filter(|o| present(o)).count() != 1
            } else if let Some(after) = check["after"].as_str() {
                is_non_finite(after) || args[after].as_f64().is_some_and(|t| t <= now)
            } else if let Some(min) = check["min"].as_object() {
                (min.iter()).any(|(o, m)| {
                    is_non_finite(o)
                        || args[o.as_str()]
                            .as_f64()
                            .zip(m.as_f64())
                            .is_some_and(|(v, m)| v < m)
                })
            } else {
                (names("nonEmpty").iter())
                    .any(|o| given(o).and_then(Json::as_str).is_none_or(str::is_empty))
            };
            if fails {
                return Some(json!({ "error": check["error"] }));
            }
        }
        if sub["list"]["at"].as_str().is_some_and(is_non_finite) {
            return Some(json!({ "error": "TypeError" }));
        }
        if real {
            return None;
        }
        self.update_refusal(row, args)
    }

    /// A data-code call of a send that answers nothing, substituted: it
    /// settles once the effect is done or refused.
    pub(super) fn effect_call(
        &mut self,
        row: &ModulesRow,
        args: Json,
        non_finite: &[String],
        cause: Cause,
    ) -> Dispatch {
        let slot = Arc::new(Mutex::new(Pending::default()));
        if let Effect::Now(answer) =
            self.module_effect(row, args, non_finite, Some(slot.clone()), cause)
        {
            return Dispatch::Run(Work::Now(Box::new(move || response(&answer))));
        }
        Dispatch::Run(Work::Later(Box::new(move |reply| {
            let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
            match s.outcome.take() {
                Some(outcome) => reply.send(outcome),
                None => s.reply = Some(reply),
            }
        })))
    }

    /// What `row`'s declaration says its call does to the agent's state: a
    /// refusal where an `update` finds nothing in the state it changes.
    fn apply_effect(&mut self, row: &ModulesRow, args: &Json) -> Result<(), Json> {
        if let Some(answer) = self.device_effect(row, args) {
            return match error_code(&answer) {
                Some(_) => Err(answer),
                None => Ok(()),
            };
        }
        if let Some(answer) = self.apply_reach(row, args) {
            return if answer.is_null() {
                Ok(())
            } else {
                Err(answer)
            };
        }
        if self.apply_stops(row) {
            return Ok(());
        }
        let sub = self.substitute(row);
        let declared = self.plan.str(row.declared).to_owned();
        let extension = self.plan.str(row.extension).to_owned();
        // A call the platform answers with its own UI and nothing else
        // (`openLoginItemSettings`): journaled.
        if sub["journal"] == true {
            self.log(format!("{declared}: {args}"));
        }
        let mut fields = args.as_object().cloned().unwrap_or_default();
        fields.values_mut().for_each(whole);
        if sub["update"].is_object() {
            self.apply_update(row, args)?;
        }
        if let Some(list) = sub["list"].as_object() {
            let android_groups =
                self.host_target() == "android" && sub["list"]["androidGroups"] == true;
            if android_groups {
                fields.insert("android".into(), notification_group::listed(args));
            }
            let insert = match self.listing(&extension, list, &mut fields) {
                Ok(insert) => insert,
                Err(code) => {
                    self.log(format!("{declared}: refused: {code}"));
                    return Err(json!({ "error": code }));
                }
            };
            if !insert {
                self.log(format!("{declared}: already listed"));
                return Ok(());
            }
            let state = list["state"].as_str().unwrap_or("listed").to_owned();
            let key = list["key"].as_str().unwrap_or_default().to_owned();
            let value = fields.get(&key).cloned().unwrap_or(Json::Null);
            // Notifications read an empty tag as no tag; other lists can name an entry "".
            let keyed = !value.is_null()
                && !(list.get("launch").and_then(Json::as_str) == Some("notification")
                    && value == "");
            // A registration's kind keys it beside its key (LLP 1133.017 §10).
            let kind = list.get("kind").cloned();
            if let Some(kind) = &kind {
                fields.insert("kind".into(), kind.clone());
            }
            self.due_fields(&sub["list"], &mut fields);
            // What an entry starts with beside its options (`initial`), and
            // the most a list holds of its kind (`most`, LLP 1133.021 D11).
            for (field, v) in list
                .get("initial")
                .and_then(Json::as_object)
                .into_iter()
                .flatten()
            {
                fields.entry(field.clone()).or_insert_with(|| v.clone());
            }
            self.list_room(&extension, list, &value)?;
            let reference = if list.get("scope").and_then(Json::as_str) == Some("app") {
                self.app_reference()
            } else {
                self.next_ticket += 1;
                self.next_ticket - 1
            };
            let source = self
                .plan
                .str(self.plan.sources[row.source.0 as usize].name)
                .to_owned();
            let now = self.time.epoch_at_zero + self.now_ms;
            let presentation = sub["list"]["show"]["event"].as_str().map(|event| {
                let at = list
                    .get("at")
                    .and_then(Json::as_str)
                    .and_then(|key| fields.get(key))
                    .and_then(Json::as_f64)
                    .unwrap_or(now);
                fields.insert("delivered".into(), json!(at <= now));
                (event, at)
            });
            let entry = Listed {
                reference,
                source,
                fields: fields.clone(),
            };
            let replaced = self.with_list(&extension, &state, |entries| {
                if android_groups {
                    return (notification_group::post(entries, entry), true);
                }
                let same = |e: &Listed| {
                    e.fields.get(&key) == Some(&value) && e.fields.get("kind") == kind.as_ref()
                };
                let replaced = entries.iter().find(|e| same(e)).map(|e| e.reference);
                if keyed {
                    entries.retain(|e| !same(e));
                }
                entries.push(entry);
                (replaced, true)
            });
            let named = value
                .as_str()
                .map(|v| format!(" ({v})"))
                .unwrap_or_default();
            self.log(format!("{declared}: listed{named} @{reference}"));
            if kind.is_some() {
                self.registered(reference, replaced.filter(|_| keyed));
            }
            self.announce_listed(&state);
            if let Some(old) = replaced.filter(|_| keyed) {
                self.extensions
                    .declared
                    .shows
                    .retain(|show| show.reference != old);
            }
            if let Some((event, at)) = presentation {
                let args = keyed_args(
                    &sub["list"],
                    &sub["list"]["show"],
                    Json::Object(fields.clone()),
                );
                if at <= now {
                    if !self.page.hidden {
                        self.emit_list_show(&extension, event, args);
                    }
                } else {
                    let shows = &mut self.extensions.declared.shows;
                    let index = shows.partition_point(|entry| entry.at > at);
                    shows.insert(
                        index,
                        ListShow {
                            state,
                            at,
                            reference,
                            extension: extension.clone(),
                            event: event.into(),
                            args,
                        },
                    );
                }
            }
        }
        // `"unlist": key`, or `{"key", "kind"}` for the entries of one kind.
        let (unlist, unkind) = match &sub["unlist"] {
            Json::Object(u) => (u.get("key").and_then(Json::as_str), u.get("kind")),
            u => (u.as_str(), None),
        };
        if let Some(key) = unlist {
            let value = fields.get(key).cloned().unwrap_or(Json::Null);
            let lists = self.lists_of(row);
            for state in lists {
                let list = self.list_decl(&extension, &state);
                if list["launch"] == "notification" && value == "" {
                    continue;
                }
                let android_groups =
                    self.host_target() == "android" && list["androidGroups"] == true;
                let removed = self.with_list(&extension, &state, |entries| {
                    if android_groups {
                        let removed = notification_group::close(entries, &value);
                        let changed = !removed.is_empty();
                        return (removed, changed);
                    }
                    let mut removed = Vec::new();
                    entries.retain(|e| {
                        let keep = e.fields.get(key) != Some(&value)
                            || unkind.is_some_and(|k| e.fields.get("kind") != Some(k));
                        if !keep {
                            removed.push(e.reference);
                        }
                        keep
                    });
                    let changed = !removed.is_empty();
                    (removed, changed)
                });
                for reference in removed {
                    self.extensions
                        .declared
                        .shows
                        .retain(|show| show.reference != reference);
                }
                self.announce_listed(&state);
            }
            self.log(format!("{declared}: unlisted"));
        }
        if let Some(set) = sub["set"].as_object() {
            let state = set["state"].as_str().unwrap_or("value").to_owned();
            let value = match set.get("from").and_then(Json::as_str) {
                Some(from) => match fields.get(from) {
                    None | Some(Json::Null) => set.get("absent").cloned().unwrap_or(Json::Null),
                    Some(n) if n.as_f64() == Some(0.0) => {
                        set.get("zero").cloned().unwrap_or(Json::Null)
                    }
                    Some(n) => n.clone(),
                },
                None => set.get("value").cloned().unwrap_or(Json::Null),
            };
            let key = self.value_key(row, &state);
            if set.get("scope").and_then(Json::as_str) == Some("app") {
                let app = self.app_state();
                app.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(key, value.clone());
            } else {
                self.extensions.declared.values.insert(key, value.clone());
            }
            self.log(format!("{declared}: {state} {value}"));
        }
        Ok(())
    }

    /// Where a declared value is kept: by the app, the module and its state
    /// name, so two modules' `count`s, or two apps an embedder hosts, never
    /// share one.
    fn value_key(&self, row: &ModulesRow, state: &str) -> String {
        format!(
            "{}/{}/{state}",
            self.data.app_id(),
            self.plan.str(row.extension)
        )
    }

    /// The list states the sends of `row`'s extension list into.
    fn lists_of(&self, row: &ModulesRow) -> Vec<String> {
        let extension = self.plan.str(row.extension);
        (self.plan.modules.iter())
            .filter(|m| self.plan.str(m.extension) == extension)
            .filter_map(|m| {
                self.substitute(m)["list"]["state"]
                    .as_str()
                    .map(str::to_owned)
            })
            .collect()
    }

    /// Apply a permission ticket's tap choice (`allow`, `deny`, or a declared
    /// choice such as `limited`). Returns `false` when the tap dismissed the
    /// prompt instead of settling the permission.
    pub(super) fn apply_permission_choice(
        &mut self,
        row: &ModulesRow,
        name: &str,
        choice: &str,
    ) -> bool {
        let chosen = self.permission_named(row, name)["choices"][choice].is_object();
        // The access the request asked (`asks`, LLP 1133.018 D13 item 3).
        let asked = self.asked_line(row);
        match choice {
            "allow" => self.set_permission_asked(name, "granted", "allow", asked.as_deref()),
            "deny" => self.set_permission(name, "denied"),
            // A grant of less than all (`limited`, LLP 1133.019 D11 item 3).
            choice if chosen => {
                self.set_permission_asked(name, "granted", choice, asked.as_deref())
            }
            _ => return false,
        }
        true
    }

    /// The agent answered `hold`: an effect held on it is done or refused.
    /// False when the hold is no effect's (or when a dismissed shared hold
    /// still has non-effect waiters to fail).
    pub(super) fn effect_answered(&mut self, hold: u64, answer: &HoldAnswer) -> bool {
        let Some(h) = self
            .extensions
            .declared
            .held
            .iter()
            .find(|h| h.hold == hold)
        else {
            return false;
        };
        let row = self.module_row(&h.source);
        let name = h.permission.clone();
        if let HoldAnswer::Choice(c) = answer {
            if self.apply_permission_choice(&row, &name, c) {
                return true;
            }
        }
        let (mine, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.extensions.declared.held)
            .into_iter()
            .partition(|h| h.hold == hold);
        self.extensions.declared.held = keep;
        for h in mine {
            let row = self.module_row(&h.source);
            let code = self.permission_named(&row, &h.permission)["denied"].clone();
            self.finish_effect(h, json!({ "error": code }));
        }
        !self.extensions.held.iter().any(|h| h.hold == hold)
    }

    /// Permission `name` became `state`: its held effects are done
    /// (`granted`) or refused (`denied`). One whose own permission requires
    /// another asks the next still `prompt` first (LLP 1133.030 D12 item 1).
    pub(super) fn settle_effects(&mut self, name: &str, state: &str) {
        if state == "prompt" {
            return;
        }
        let (mine, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.extensions.declared.held)
            .into_iter()
            .partition(|h| h.permission == name);
        self.extensions.declared.held = keep;
        for mut h in mine {
            self.retire_hold(h.hold);
            let row = self.module_row(&h.source);
            let next = self.substitute_for(&row, &h.args)["permission"].clone();
            let next_name = next["name"].as_str().unwrap_or_default().to_owned();
            let answer = match (state, self.permission_state(&next_name).as_str()) {
                ("granted", "prompt") if next_name != name => {
                    let declared = self.plan.str(row.declared).to_owned();
                    h.hold = self.device_hold(
                        &row,
                        declared,
                        Waits::Permission,
                        h.cause,
                        &next_name,
                        &h.args,
                    );
                    h.permission = next_name;
                    self.extensions.declared.held.push(h);
                    continue;
                }
                ("granted", "denied") => json!({ "error": next["denied"] }),
                ("granted", _) => match self.apply_effect(&row, &h.args) {
                    Ok(()) => self.effect_answer(&row, &h.args),
                    Err(refusal) => refusal,
                },
                _ => json!({ "error": self.permission_named(&row, name)["denied"] }),
            };
            self.finish_effect(h, answer);
        }
    }

    fn finish_effect(&mut self, h: HeldEffect, answer: Json) {
        if let Some(code) = error_code(&answer) {
            let row = self.module_row(&h.source);
            self.log(format!("{}: refused: {code}", self.plan.str(row.declared)));
        }
        if let Some(slot) = h.reply {
            Pending::complete(&slot, response(&answer));
        }
    }

    /// A bound implementation's refusals since the last call, journaled.
    pub(in crate::runner) fn journal_effect_lines(&mut self) {
        let lines = std::mem::take(
            &mut *self
                .extensions
                .declared
                .lines
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        );
        for line in lines {
            self.log(line);
        }
    }

    /// Each list and value the plan's modules declare, by its state name:
    /// [`Self::declared_state`]'s module part.
    pub(super) fn module_declared_state_linked(&self) -> BTreeMap<String, Json> {
        let mut out: BTreeMap<String, Json> = BTreeMap::new();
        let app = self.extensions.declared.app.clone();
        for row in &self.plan.modules {
            let sub = self.substitute(row);
            if let Some(state) = sub["list"]["state"].as_str() {
                let extension = self.plan.str(row.extension);
                let entries = (self.entries(extension, state).iter())
                    .map(|e| {
                        let mut v = e.fields.clone();
                        v.insert("delivered".into(), json!(self.delivered(e)));
                        v.insert("ref".into(), json!(e.reference));
                        self.wake_fields(e, &mut v);
                        Json::Object(v)
                    })
                    .collect();
                out.insert(state.to_owned(), Json::Array(entries));
            }
            if let Some(state) = sub["set"]["state"].as_str() {
                if self.declared_unsupported_here(row) {
                    continue;
                }
                let key = self.value_key(row, state);
                let value = if sub["set"]["scope"] == "app" {
                    (app.as_ref()).and_then(|a| {
                        a.lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(&key)
                            .cloned()
                    })
                } else {
                    self.extensions.declared.values.get(&key).cloned()
                };
                out.insert(state.to_owned(), value.unwrap_or(Json::Null));
            }
        }
        out
    }

    /// Whether the agent clock has reached an entry's declared `at` time;
    /// for a list with a due time, whether it has fired (`app_list.rs`).
    fn delivered(&self, e: &Listed) -> bool {
        if let Some(fired) = e.fields.get("delivered").and_then(Json::as_bool) {
            return fired;
        }
        let row = self.module_row(&e.source);
        let at = self.substitute(&row)["list"]["at"]
            .as_str()
            .map(str::to_owned);
        let now = self.time.epoch_at_zero + self.now_ms;
        match at.and_then(|f| e.fields.get(&f).and_then(Json::as_f64)) {
            Some(t) => t <= now,
            None => true,
        }
    }

    pub(super) fn next_list_show(&self) -> Option<f64> {
        // A queued handler can start a request before the clock reaches the next deadline.
        if self.has_module_event()
            && (!self.extensions.declared.shows.is_empty() || self.has_queued_presentation())
        {
            return Some(self.now_ms);
        }
        self.extensions
            .declared
            .shows
            .last()
            .map(|show| show.at - self.time.epoch_at_zero)
    }

    pub(super) fn show_listed(&mut self) -> Result<Option<CommitReceipt>, RunnerError> {
        // Earlier raised events have the first commits. The clock can stop on each one's request.
        if !self.has_module_event() {
            if let Some(show) = self.extensions.declared.shows.pop() {
                let android_groups = self.host_target() == "android"
                    && self.list_decl(&show.extension, &show.state)["androidGroups"] == true;
                let listed = self.with_list(&show.extension, &show.state, |entries| {
                    let Some(i) = entries
                        .iter()
                        .position(|entry| entry.reference == show.reference)
                    else {
                        return (false, false);
                    };
                    entries[i].fields.insert("delivered".into(), json!(true));
                    if android_groups {
                        let due = entries.remove(i);
                        notification_group::post(entries, due);
                    }
                    (true, true)
                });
                if listed && !self.page.hidden {
                    self.emit_list_show(&show.extension, &show.event, show.args);
                }
            }
        }
        self.hear_module_event()
    }

    fn emit_list_show(&mut self, extension: &str, event: &str, args: Vec<Json>) {
        if let Err(why) = self.queue_module_event(
            extension,
            event,
            args,
            (CallOrigin::Device, None),
            true,
            None,
        ) {
            self.log(why);
        }
    }

    /// The agent's operations on listed entries (§7): `{"op":"tap","ticket":ref}`
    /// on one, or `{"op":"launchEntry","launch","entry"}`. `None` for any other.
    pub(super) fn listed_op_linked(
        &mut self,
        op: &str,
        request: &str,
    ) -> Option<Result<String, String>> {
        let v: Json = serde_json::from_str(request).ok()?;
        match op {
            "launchEntry" if v["launch"] == "wake" => {
                let entry = match &v["entry"] {
                    Json::String(text) => serde_json::from_str(text).unwrap_or(Json::Null),
                    entry => entry.clone(),
                };
                Some(if entry.is_object() {
                    self.launch_wake(&entry)
                } else {
                    Err("--wake: the entry is a JSON object, as `state` printed it".into())
                })
            }
            // A cold call is the calls' (`calls.rs`).
            "launchEntry" if v["launch"] == "call" => None,
            "launchEntry" if v["launch"] == "login" => {
                Some(self.launch_login(v["entry"] == "hidden"))
            }
            "launchEntry" => {
                let entry = v["entry"]
                    .as_str()
                    .map_or_else(|| v["entry"].to_string(), str::to_owned);
                Some(self.launch_listed(v["launch"].as_str().unwrap_or_default(), &entry))
            }
            "tap" => {
                let reference = v["ticket"].as_u64()?;
                // A ticket this session holds is its own (an app's list
                // counts its refs across sessions).
                if self.device_holds().iter().any(|h| h.ticket == reference) {
                    return None;
                }
                let choice = v["choice"].as_str();
                self.is_listed(reference)
                    .then(|| self.tap_listed_as(reference, choice))
            }
            _ => None,
        }
    }

    /// Whether `reference` is a listed entry's `ref`.
    pub(super) fn is_listed_linked(&self, reference: u64) -> bool {
        self.listed_at(reference).is_some()
    }

    /// The extension and list state of the entry `reference`, in this
    /// session's lists or the app's.
    fn listed_at(&self, reference: u64) -> Option<(String, String)> {
        let mut lists: Vec<(String, String)> = Vec::new();
        for row in &self.plan.modules {
            if let Some(state) = self.substitute(row)["list"]["state"].as_str() {
                let at = (self.plan.str(row.extension).to_owned(), state.to_owned());
                if !lists.contains(&at) {
                    lists.push(at);
                }
            }
        }
        (lists.into_iter()).find(|(extension, state)| {
            (self.entries(extension, state).iter()).any(|e| e.reference == reference)
        })
    }

    /// `tap @ref` on a listed entry (§7): what the platform's click would
    /// do. `Ok` is the reply: `{"navigate": location}` for the host to open,
    /// or the event raised; the entry is retired either way.
    pub(super) fn tap_listed_linked(&mut self, reference: u64) -> Result<String, String> {
        self.tap_listed_as(reference, None)
    }

    /// [`Self::tap_listed`] with the person's choice, for an entry whose
    /// list declares choices (LLP 1133.030 D12 item 2).
    pub(super) fn tap_listed_as_linked(
        &mut self,
        reference: u64,
        choice: Option<&str>,
    ) -> Result<String, String> {
        if let Some((extension, state)) = self.listed_at(reference) {
            if self.list_decl(&extension, &state)["tap"]["choices"].is_object() {
                return self.tap_choice(&extension, &state, reference, choice);
            }
        }
        let Some((state, at)) = (self.extensions.declared.lists.iter()).find_map(|(s, l)| {
            l.iter()
                .position(|e| e.reference == reference)
                .map(|i| (s.clone(), i))
        }) else {
            return Err(format!("@{reference} is no listed entry"));
        };
        let entry = &self.extensions.declared.lists[&state][at];
        if !self.delivered(entry) {
            return Err(format!(
                "@{reference} is not delivered yet: advance the clock past its time"
            ));
        }
        // A registration's tap is a wake, and leaves it listed.
        let row = self.module_row(&entry.source);
        if self.substitute(&row)["list"]["tap"]["keep"] == true {
            let entry = entry.clone();
            return self.tap_registration(&row, &entry, choice);
        }
        if self.substitute(&row)["list"]["tap"]["as"] == "wake" {
            return self.tap_wake(&state, at);
        }
        if let Some(choice) =
            choice.filter(|_| self.substitute(&row)["list"]["tap"]["actions"].is_string())
        {
            return self.tap_action(&row, &state, at, choice);
        }
        let entry = self.take_tapped(&row, &state, at);
        self.log(format!("{state} @{reference}: tapped"));
        self.activate_entry(&row, &Json::Object(entry.fields), reference, None)
    }

    fn take_tapped(&mut self, row: &ModulesRow, state: &str, at: usize) -> Listed {
        let android_groups = self.host_target() == "android"
            && self.substitute(row)["list"]["androidGroups"] == true;
        let entries = self
            .extensions
            .declared
            .lists
            .get_mut(state)
            .expect("found above");
        if android_groups {
            notification_group::take(entries, at, None)
        } else {
            entries.remove(at)
        }
    }

    /// `tap @ref <action>[=<reply>]` on an entry that shows actions (LLP
    /// 1133.004 stage 2): the person chose one of the entry's actions, and
    /// typed `reply` into a text action. The event carries the action's
    /// name and the reply, and never opens the entry's `navigate`. A
    /// foreground action is the click's activation; one with `foreground`
    /// false runs as a background action, as the host raises it.
    fn tap_action(
        &mut self,
        row: &ModulesRow,
        state: &str,
        at: usize,
        choice: &str,
    ) -> Result<String, String> {
        let entry = &self.extensions.declared.lists[state][at];
        let reference = entry.reference;
        let tap = self.substitute(row)["list"]["tap"].clone();
        let field = tap["actions"].as_str().unwrap_or_default();
        let actions = entry.fields.get(field).cloned().unwrap_or(Json::Null);
        let (name, typed) = match choice.split_once('=') {
            Some((name, typed)) => (name, Some(typed)),
            None => (choice, None),
        };
        let names: Vec<&str> = (actions.as_array().into_iter().flatten())
            .filter_map(|a| a["action"].as_str())
            .collect();
        let Some(action) = (actions.as_array().into_iter().flatten()).find(|a| a["action"] == name)
        else {
            let shows = match names.is_empty() {
                true => "it shows none".to_owned(),
                false => format!("it shows {}", names.join(", ")),
            };
            return Err(format!("@{reference}: no action `{name}`; {shows}"));
        };
        let reply = match (action["placeholder"].is_string(), typed) {
            (true, typed) => json!(typed.unwrap_or_default()),
            (false, None) => Json::Null,
            (false, Some(_)) => return Err(format!("@{reference}: `{name}` takes no typed reply")),
        };
        let foreground = action["foreground"] != false;
        let mut fields = self.take_tapped(row, state, at).fields;
        fields.remove("navigate");
        fields.insert("action".into(), json!(name));
        fields.insert("reply".into(), reply);
        self.log(format!("{state} @{reference}: {name} chosen"));
        if foreground {
            return self.activate_entry(row, &Json::Object(fields), reference, None);
        }
        let Some(event) = tap["event"].as_str() else {
            return Err(format!("@{reference}: its list raises no event"));
        };
        let args = Json::Array(entry_args(&tap, &Json::Object(fields))).to_string();
        let extension = self.plan.str(row.extension).to_owned();
        let how = super::WakeHow {
            id: 0,
            cold: false,
            hidden: true,
        };
        self.queue_action(
            &extension,
            event,
            &args,
            how,
            &format!("@{reference}"),
            false,
        )?;
        Ok(
            json!({ "ref": reference, "event": event, "as": "action", "delivery": "substituted" })
                .to_string(),
        )
    }

    /// A relaunched app's launch flag (`--notification '<entry>'`): the
    /// entry as the agent's state printed it, delivered as its tap would be
    /// (LLP 1133.004 §7), held until the session can hear it.
    pub(super) fn launch_listed_linked(
        &mut self,
        launch: &str,
        entry: &str,
    ) -> Result<String, String> {
        let entry: Json =
            serde_json::from_str(entry).map_err(|e| format!("--{launch}: not JSON: {e}"))?;
        let Some(row) = (self.plan.modules.iter())
            .find(|m| self.substitute(m)["list"]["launch"].as_str() == Some(launch))
            .cloned()
        else {
            return Err(format!(
                "--{launch}: no module of this app lists entries a launch hands over"
            ));
        };
        self.log(format!("launch --{launch}"));
        self.activate_entry(&row, &entry, 0, None)
    }

    /// An entry's click: its `navigate` field opened, else its event raised.
    fn activate_entry(
        &mut self,
        row: &ModulesRow,
        entry: &Json,
        reference: u64,
        registered_by: Option<Registrar>,
    ) -> Result<String, String> {
        let tap = self.substitute(row)["list"]["tap"].clone();
        if let Some(location) = (tap["navigate"].as_str())
            .and_then(|f| entry.get(f))
            .and_then(Json::as_str)
        {
            return Ok(
                json!({ "ref": reference, "navigate": location, "delivery": "substituted" })
                    .to_string(),
            );
        }
        let Some(event) = tap["event"].as_str() else {
            return Ok(json!({ "ref": reference, "delivery": "substituted" }).to_string());
        };
        let args = keyed_args(&self.substitute(row)["list"], &tap, entry.clone());
        let extension = self.plan.str(row.extension).to_owned();
        self.queue_module_event(
            &extension,
            event,
            args,
            (CallOrigin::App, None),
            false,
            registered_by,
        )?;
        Ok(json!({ "ref": reference, "event": event, "delivery": "substituted" }).to_string())
    }
}

/// A presentation or tap carries the empty string for an untagged post.
fn keyed_args(list: &Json, event: &Json, mut entry: Json) -> Vec<Json> {
    if let Some(key) = list["key"].as_str() {
        if entry.is_object() && entry.get(key).is_none_or(Json::is_null) {
            entry[key] = json!("");
        }
    }
    entry_args(event, &entry)
}

/// The event's arguments a listed entry's tap declares: each a field of the
/// entry, an object of its fields (or literals, where a value is no field's
/// name), or a literal.
pub(super) fn entry_args(tap: &Json, entry: &Json) -> Vec<Json> {
    (tap["args"].as_array().into_iter().flatten())
        .map(|a| match a {
            Json::String(field) => entry.get(field).cloned().unwrap_or(Json::Null),
            Json::Object(map) => entry_record(map, entry),
            other => other.clone(),
        })
        .collect()
}

/// An object of an entry's fields, each named by its field, a record of
/// them in turn (a `GeofenceEvent`'s `geofence`), or a literal.
fn entry_record(map: &Map<String, Json>, entry: &Json) -> Json {
    Json::Object(
        map.iter()
            .map(|(k, f)| {
                let v = match f {
                    Json::Object(inner) => entry_record(inner, entry),
                    Json::String(f) => entry.get(f).cloned().unwrap_or(Json::Null),
                    literal => literal.clone(),
                };
                (k.clone(), v)
            })
            .collect(),
    )
}

/// A number the plan holds as a float, written as JSON writes a whole
/// number: `3`, not `3.0`, as the app passed it.
fn whole(value: &mut Json) {
    match value {
        Json::Number(n) => {
            if let Some(f) = n.as_f64().filter(|f| f.fract() == 0.0 && f.abs() < 9.0e15) {
                *value = json!(f as i64);
            }
        }
        Json::Object(map) => map.values_mut().for_each(whole),
        Json::Array(items) => items.iter_mut().for_each(whole),
        _ => {}
    }
}

#[cfg(test)]
#[path = "declared_tests.rs"]
mod declared_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DataError;
    use exact_kernel::{Kernel, NodeType};
    use exact_plan::{builder::PlanBuilder, TypeKind, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct NotificationsGrant;
    impl DataSource for NotificationsGrant {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::Unit)
        }
        fn grants(&self) -> &str {
            "device.notifications purpose.badge"
        }
    }

    #[test]
    fn bound_unsupported_command_returns_not_supported_before_checks() {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let unit = b.primitive(TypeKind::Unit);
        let source = b.source("setAppBadge", &[], unit);
        let sub = json!({
            "unsupported": ["android", "linux", "tvos", "windows", "terminal"],
            "checks": [{ "min": { "contents": 0 }, "error": "TypeError" }],
            "set": { "state": "badge", "scope": "app", "from": "contents", "zero": null }
        });
        b.module(
            source,
            ("notifications", "setAppBadge"),
            "device.notifications",
            true,
            false,
            "never",
            "",
            &sub.to_string(),
        );
        b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
        let plan = b.finish().unwrap();
        let mut runner = Runner::boot(
            plan,
            NotificationsGrant,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let row = runner.plan.modules[0].clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        runner.native_slot().set(Some(Arc::new(move |_, reply| {
            seen.fetch_add(1, Ordering::SeqCst);
            reply.send(Outcome::Response(crate::request::Response {
                status: 200,
                headers: Vec::new(),
                body: b"{}".to_vec(),
            }));
        })));
        runner.set_module_target("android");

        // Substituted route: unsupported_here beats checks.
        let sub_out = runner.effect_refusal(&row, &json!({ "contents": -1 }), &[]);
        assert_eq!(sub_out, Some(json!({ "error": "NotSupportedError" })));

        // Bound route: unsupported_here also beats checks and never invokes the handler.
        runner.bind_extensions(&["notifications"], &[]);
        assert!(matches!(runner.route(&row), super::super::Route::Real));
        let bound_out = runner.effect_refusal(&row, &json!({ "contents": -1 }), &[]);
        assert_eq!(bound_out, Some(json!({ "error": "NotSupportedError" })));
        let effect =
            runner.module_effect(&row, json!({ "contents": -1 }), &[], None, Cause::none());
        assert!(matches!(
            effect,
            super::Effect::Now(ref v) if v["error"] == "NotSupportedError"
        ));
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        // On a supported target (ios), checks still refuse TypeError on the bound route.
        runner.set_module_target("ios");
        assert_eq!(
            runner.effect_refusal(&row, &json!({ "contents": -1 }), &[]),
            Some(json!({ "error": "TypeError" }))
        );
    }
}
