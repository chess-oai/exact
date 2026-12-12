//! A host's own implementation of a module (LLP 1133.001 D4, LLP 1133.002
//! D5): outside the agent the host binds the extensions it carries, and
//! their names go to the native slot as `{"extension", "source"|"send",
//! "args"}`, which the host's composed module routes to the implementation.
//! Under the agent the host binds those a drive names (`--bind`) as in
//! production, and the rest told they run under the agent: those answer an
//! interface that is its own substitute, behind the runner's tickets
//! (`admit.rs`), and the declared substitute answers every other (LLP 1124
//! D7). The runner keeps each bound live source's readers, and tells the
//! module when the last one goes (`{"extension", "release": name}`), so its
//! acquisition stops.
//!
//! A synchronous form (`geolocationStatusSync`, LLP 1133.002 D14) is a
//! `native.call` that data code makes inside an answer, which the runner
//! cannot be asked during. So the runner keeps each one's answer in the
//! native slot: none when bound as in production (the host's module
//! answers), else the substitute's value now, never held (a request it
//! would hold answers its `cancel`).

use super::super::{DataSource, Runner};
use super::{Decision, Json, ModulesRow, Route};
use crate::request::{Reply, Request};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn parse_json(body: &[u8], exact: bool) -> Result<Json, String> {
    if exact {
        crate::json::parse_exact(body)
    } else {
        serde_json::from_slice(body).map_err(|e| e.to_string())
    }
}

pub(super) fn with_field(body: &[u8], key: &str, value: Json, exact: bool) -> Vec<u8> {
    let mut v = if exact {
        parse_json(body, true).or_else(|_| parse_json(body, false))
    } else {
        parse_json(body, false)
    }
    .expect("forwarded module call");
    v[key] = value;
    v.to_string().into_bytes()
}

pub(super) fn with_authority(body: &[u8], scope: &str) -> Vec<u8> {
    with_field(body, "authority", json!(scope), false)
}

impl<D: DataSource> Runner<D> {
    /// `screen-capture` calls (and `window-management` replies when `replies` is
    /// true) carry scales like 104 % text size and fractional CSS crops that
    /// `serde_json`'s default reader shifts by an ulp; decode them with exact
    /// IEEE-754 floats on both real and agent routes so fixtures and native
    /// hosts compute identical crop geometry.
    pub(super) fn exact_capture_numbers(&self, row: &ModulesRow, replies: bool) -> bool {
        self.route(row) != Route::Substitute
            && match self.plan.str(row.extension) {
                "screen-capture" => true,
                "window-management" => replies,
                _ => false,
            }
    }

    /// Decode `args` with exact IEEE-754 floats when `exact_capture_numbers(row, false)` holds.
    pub(super) fn exact_args(&self, row: &ModulesRow, body: &[u8], v: &Json) -> (bool, Json) {
        let exact = self.exact_capture_numbers(row, false);
        let parsed = exact.then(|| parse_json(body, true).ok()).flatten();
        let args = parsed
            .as_ref()
            .unwrap_or(v)
            .get("args")
            .cloned()
            .unwrap_or_else(|| json!({}));
        (exact, args)
    }

    /// Tag a 200 reply for exact float decoding in `exact_data::modules::reply`
    /// when `exact_capture_numbers(row, true)` holds.
    pub(super) fn mark_exact_reply(
        &self,
        row: &ModulesRow,
        work: crate::request::Dispatch,
    ) -> crate::request::Dispatch {
        if !self.exact_capture_numbers(row, true) {
            return work;
        }
        let crate::request::Dispatch::Run(crate::request::Work::Later(run)) = work else {
            return work;
        };
        crate::request::Dispatch::Run(crate::request::Work::Later(Box::new(move |reply| {
            run(Reply::new(move |mut outcome| {
                if let crate::Outcome::Response(r) = &mut outcome {
                    if r.status == 200 {
                        let (k, v) = crate::json::EXACT_NUMBERS_HEADER;
                        r.headers.push((k.into(), v.into()));
                    }
                }
                reply.send(outcome);
            }));
        })))
    }
    /// Install the host's boot extension roster from [`crate::time::Launch`]
    /// before the first settle: the two sets only, none of `bind_extensions`'s
    /// other effects (LLP 1133 D7).
    pub(super) fn launch_roster_linked(&mut self) {
        let Some((real, agent)) = crate::time::launch_extensions() else {
            debug_assert!(!self.extensions.boot_roster && !self.extensions.boot_routed);
            return;
        };
        self.extensions.bound = real.into_iter().collect();
        self.extensions.agent = agent
            .into_iter()
            .filter(|e| !self.extensions.bound.contains(e))
            .collect();
        self.extensions.boot_roster = true;
        self.extensions.boot_routed = true;
    }

    /// Deliver initial agent preferences once for a boot-routed `Route::Agent`
    /// extension before its first call reaches the host (LLP 1133 D7).
    pub(in crate::runner::modules) fn ensure_boot_preferred(&mut self, extension: &str) {
        if !self.extensions.boot_routed
            || !self.extensions.agent.contains(extension)
            || self.extensions.bound.contains(extension)
            || self.extensions.boot_preferred.contains(extension)
            || self.native_slot().extension_handler().is_none()
        {
            return;
        }
        if self.extensions.boot_preferred.insert(extension.to_owned()) {
            self.tell_preferred(extension);
        }
    }

    pub(in crate::runner::modules) fn ensure_boot_preferred_body(&mut self, body: &[u8]) {
        if !self.extensions.boot_routed {
            return;
        }
        if let Some(ext) = serde_json::from_slice::<Json>(body)
            .ok()
            .and_then(|v| v["extension"].as_str().map(str::to_owned))
        {
            self.ensure_boot_preferred(&ext);
        }
    }

    /// Decline compiled `row.initial` for bound module rows on boot-roster hosts.
    pub(super) fn declines_compiled_linked(&self, source: &str) -> bool {
        self.extensions.boot_roster
            && self
                .plan
                .module_named(source)
                .is_some_and(|row| self.route(row) != Route::Substitute)
    }

    /// The host's implementations answer `real` as in production, and
    /// `agent`, told they run under the agent, answer an interface that is
    /// its own substitute: their names' readers are asked again, of the
    /// module now, and each `agent` implementation is given the preferred
    /// values the agent set.
    pub(super) fn bind_extensions_linked(&mut self, real: &[&str], agent: &[&str]) {
        let from_boot = std::mem::take(&mut self.extensions.boot_routed);
        let boot_preferred = std::mem::take(&mut self.extensions.boot_preferred);
        let previous: Vec<Route> = self.plan.modules.iter().map(|m| self.route(m)).collect();
        self.extensions.bound = real.iter().map(|e| e.to_string()).collect();
        self.extensions.agent = (agent.iter())
            .filter(|e| !real.contains(e))
            .map(|e| e.to_string())
            .collect();
        // What the substitute registered, the implementation bound now never
        // installed: those registrations close, unlisted (LLP 1133.002 D14).
        let unsubstituted: Vec<ModulesRow> = (self.plan.modules.iter().zip(&previous))
            .filter(|(m, was)| **was == Route::Substitute && self.route(m) != Route::Substitute)
            .filter(|(m, _)| self.registers(m))
            .map(|(m, _)| m.clone())
            .collect();
        for row in unsubstituted {
            self.shortcut_released(&row, None);
        }
        // Rows dropped from the boot roster back to `Route::Substitute` on the
        // first post-boot `bind_extensions`: retire only their in-flight native
        // reads and live subscriptions without disturbing sibling writes
        // (LLP 1133 D7, #3361).
        let dropped: Vec<ModulesRow> = if from_boot {
            (self.plan.modules.iter().zip(&previous))
                .filter(|(m, was)| **was != Route::Substitute && self.route(m) == Route::Substitute)
                .map(|(m, _)| m.clone())
                .collect()
        } else {
            Vec::new()
        };
        if !dropped.is_empty() {
            self.retire_dropped_bindings(&dropped);
        }
        self.publish_view_bindings();
        self.presence_rebound();
        if real.is_empty() && agent.is_empty() {
            if !dropped.is_empty() {
                self.publish_sync();
                for row in &dropped {
                    self.announce(&self.key(row));
                }
            }
            return;
        }
        if !real.is_empty() {
            self.log(format!("modules bound here: {}", real.join(", ")));
        }
        let answering: std::collections::BTreeSet<String> = (self.plan.modules.iter())
            .filter(|m| self.route(m) == Route::Agent)
            .map(|m| self.plan.str(m.extension).to_owned())
            .chain(
                self.plan
                    .views
                    .iter()
                    .map(|v| self.plan.str(v.extension))
                    .filter(|e| {
                        self.extensions.agent.contains(*e) && !self.extensions.bound.contains(*e)
                    })
                    .map(str::to_owned),
            )
            .collect();
        if !answering.is_empty() {
            let names: Vec<&str> = answering.iter().map(String::as_str).collect();
            self.log(format!(
                "modules bound under the agent: {}",
                names.join(", ")
            ));
        }
        for extension in &answering {
            if !boot_preferred.contains(extension) {
                self.tell_preferred(extension);
            }
        }
        self.retell_views(&[real, agent].concat());
        self.hand_over_all();
        if self.page.in_background() {
            self.tell_foreground();
        }
        self.publish_sync();
        let keys: Vec<String> = (self.plan.modules.iter().enumerate())
            .filter(|(i, m)| {
                let route = self.route(m);
                if from_boot {
                    route != previous[*i]
                } else {
                    route != Route::Substitute
                }
            })
            .map(|(_, m)| self.key(m))
            .collect();
        for key in keys {
            self.announce(&key);
        }
    }

    /// Retire in-flight native module reads and live provider subscriptions for
    /// rows whose extension dropped from a bound route to `Route::Substitute`,
    /// leaving sibling writes and still-bound extensions untouched.
    fn retire_dropped_bindings(&mut self, dropped: &[ModulesRow]) {
        let dropped_reads: BTreeSet<String> = dropped
            .iter()
            .filter(|m| !m.send)
            .map(|m| self.key(m))
            .collect();
        if dropped_reads.is_empty() {
            return;
        }
        let tickets: Vec<u64> = self
            .pending
            .iter()
            .filter(|p| matches!(p.target, crate::runner::Target::Resource(_)))
            .filter(|p| {
                p.keepable.as_ref().is_some_and(|r| {
                    r.is_native()
                        && self
                            .module_topic(&r.body)
                            .is_some_and(|k| dropped_reads.contains(&k))
                }) || p.continuation.is_some_and(|tok| {
                    self.extensions.held.iter().any(|h| {
                        h.token == tok
                            && h.forward
                                .as_deref()
                                .and_then(|b| self.module_topic(b))
                                .is_some_and(|k| dropped_reads.contains(&k))
                    })
                })
            })
            .map(|p| p.ticket)
            .collect();
        if !tickets.is_empty() {
            self.requests.retain(|r| !tickets.contains(&r.ticket));
            for ticket in tickets {
                let Some(p) = self.pending.remove_ticket(ticket) else {
                    continue;
                };
                let target = p.target;
                self.note_retired(&p);
                self.cancel_stream_fixture(ticket);
                self.note_let_go(ticket, target);
                self.let_go_request(p);
                self.forgot = true;
                self.log(super::super::lines::forgot(
                    ticket,
                    &self.target_name(target),
                ));
                if let crate::runner::Target::Resource(i) = target {
                    self.mark_member_dirty(i);
                }
                self.sync_pending_after_remove(target);
            }
            let gone: Vec<(u64, u64)> = (self.extensions.held.iter())
                .filter(|h| h.reply.is_none() && !self.sheet_kept(h.token))
                .filter(|h| !self.pending.iter().any(|p| p.continuation == Some(h.token)))
                .map(|h| (h.token, h.hold))
                .collect();
            for (token, hold) in gone {
                self.extensions.held.retain(|h| h.token != token);
                if !self.has_hold_waiter(hold) {
                    self.retire_hold(hold);
                }
            }
        }
        let mut live: BTreeMap<String, (Vec<String>, Vec<ModulesRow>)> = BTreeMap::new();
        for row in dropped.iter().filter(|m| !m.send) {
            let key = self.key(row);
            if !self.extensions.live.contains(&key) {
                self.extensions.readers.remove(&key);
                self.extensions.groups.remove(&key);
                self.extensions.polls.remove(&key);
                continue;
            }
            let provider = key.split('#').next().unwrap_or(&key).to_owned();
            let (keys, rows) = live.entry(provider).or_default();
            keys.push(key);
            rows.push(row.clone());
        }
        let mut released: Vec<Json> = Vec::new();
        for (_, (keys, rows)) in live {
            let key = &keys[0];
            let Some((extension, name)) = key.split_once('.') else {
                continue;
            };
            for key in &keys {
                self.extensions.live.remove(key);
                self.extensions.readers.remove(key);
                self.extensions.groups.remove(key);
                self.extensions.polls.remove(key);
            }
            for row in &rows {
                for (number, args) in self.registrations_closed(row, None) {
                    let release = self.key(row);
                    let release = release.split_once('.').map_or(name, |(_, n)| n);
                    released.push(json!({
                        "extension": extension,
                        "release": release,
                        "args": args,
                        "registration": number
                    }));
                }
            }
            self.log(format!("release {key}: extension unbound"));
            released.push(json!({ "extension": extension, "release": name }));
        }
        let handler = self.native_slot().extension_handler();
        if let Some(handler) = &handler {
            for mut body in released {
                if let Some((name, owner)) = body["release"]
                    .as_str()
                    .and_then(|s| s.split_once('#'))
                    .map(|(n, o)| (n.to_owned(), o.to_owned()))
                {
                    body["release"] = json!(name);
                    body["owner"] = json!(owner);
                }
                handler(body.to_string().into_bytes(), Reply::new(|_| {}));
            }
        }
    }

    /// A provider reports its physical name; every active declaration of
    /// that name watches its own qualified topic.
    pub(super) fn declaration_topics_linked(&self, topics: Vec<String>) -> Vec<String> {
        let mut out = topics.clone();
        for topic in topics {
            for row in &self.plan.modules {
                if self.route(row) != Route::Substitute
                    && self.substitute(row)["owner"].is_string()
                    && topic
                        == format!(
                            "{}.{}",
                            self.plan.str(row.extension),
                            self.plan.str(row.declared)
                        )
                {
                    out.push(self.key(row));
                }
            }
        }
        out
    }

    /// Each synchronous form's answer, by `extension.syncName`, into the
    /// native slot.
    pub(in crate::runner) fn publish_sync(&self) {
        let mut table = std::collections::BTreeMap::new();
        table.insert(
            "exact.target".into(),
            Some(serde_json::to_vec(self.host_target()).unwrap()),
        );
        if self.host_target() == "android"
            && self.plan.modules.iter().any(|row| {
                row.send
                    && self.key(row) == "clipboard.write"
                    && self.route(row) != Route::Substitute
            })
        {
            // Reserve a write before promised data resolves. Synchronous admission in exact-js
            // checks origin and resolved path grants before reaching Android's clipboard reader
            // (LLP 1133.006 D2).
            table.insert("clipboard.writeOrder".into(), None);
        }
        for row in self
            .plan
            .modules
            .iter()
            .filter(|m| !self.plan.str(m.sync).is_empty())
        {
            let owner = self.substitute(row)["owner"]
                .as_str()
                .map(|s| format!("#{s}"))
                .unwrap_or_default();
            let key = format!(
                "{}.{}{owner}",
                self.plan.str(row.extension),
                self.plan.str(row.sync)
            );
            let answer = (self.route(row) != Route::Real).then(|| {
                let answer = match self.decide(row, row.send, &json!({})) {
                    Decision::Now(answer) => answer,
                    Decision::Hold(_) | Decision::Forward => {
                        match &self.substitute(row)["cancel"] {
                            Json::Null => json!({ "error": "NotSupportedError" }),
                            cancel => cancel.clone(),
                        }
                    }
                };
                self.completed(row, answer).to_string().into_bytes()
            });
            table.insert(key, answer);
        }
        self.native_slot().sync(table);
    }

    /// A bound name's read or send, for the native slot.
    pub(in crate::runner) fn bound_request(
        &mut self,
        row: &ModulesRow,
        args: Json,
        reader: Option<usize>,
    ) -> Request {
        let cause = self.cause();
        let body = self.forward_body(row, args, reader);
        self.anchor_body(row, &body, cause);
        Request::native(body)
    }

    /// The body of a call of `row` for its implementation, `{"extension",
    /// "source"|"send", "args"}`; under the agent with the preferred value
    /// the agent set for it, as `preferred` (LLP 1133.009 D10 item 11); with
    /// its `origin` when a tool or a wake made it, so an implementation that
    /// starts a device on a read (a track's first lease, D6) can refuse. A
    /// live source's reader is counted, so its release can be said, and a
    /// Contract reader (`reader`, its resource) with its arguments, so each
    /// argument group's can.
    pub(in crate::runner) fn forward_body(
        &mut self,
        row: &ModulesRow,
        args: Json,
        reader: Option<usize>,
    ) -> Vec<u8> {
        let verb = if row.send { "send" } else { "source" };
        // An option the call omits is left out, so it stays the platform's (D2).
        let mut args = args;
        written(&mut args);
        // The options its declaration names strings keys are sent as their
        // text, which the platform shows (a sheet's reason, LLP 1133.010 D1).
        let strings = self.substitute(row)["strings"].clone();
        for path in strings
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
        {
            let pointer = format!("/{}", path.replace('.', "/"));
            let key = args
                .pointer(&pointer)
                .and_then(Json::as_str)
                .map(str::to_owned);
            if let (Some(key), Some(at)) = (key, args.pointer_mut(&pointer)) {
                *at = Json::String(self.strings_text(&key));
            }
        }
        // A colour reaches an implementation as its sRGB channels, 0 to 255.
        for option in self.substitute(row)["colorOptions"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let at = option.as_str().and_then(|o| args.get_mut(o));
            if let Some(at) = at {
                let rgb = at
                    .as_str()
                    .and_then(exact_kernel::Color::parse)
                    .map(|c| c.0);
                *at = rgb.map_or(
                    Json::Null,
                    |c| json!({ "r": c >> 24, "g": c >> 16 & 255, "b": c >> 8 & 255 }),
                );
            }
        }
        let key = self.key(row);
        let member = self.member_forward(row, &args);
        let (name, implementation) = member
            .as_ref()
            .map(|(option, member)| (option.as_str(), member))
            .unwrap_or((self.plan.str(row.declared), row));
        let mut body = json!({ "extension": self.plan.str(implementation.extension), verb: name, "args": args });
        if let Some(owner) = self.substitute(implementation)["owner"].as_str() {
            body["owner"] = json!(owner);
        }
        // A read of a registration names its number, which the
        // implementation's events of it name back (LLP 1133.002 D14).
        if self.registers(row) {
            let number = self.registration_number(row, &body["args"]);
            assert!(number.is_some(), "{key}: a read with no registration open");
            body["registration"] = json!(number);
        }
        if self.route(implementation) == Route::Agent {
            if let Some(preferred) = self.extensions.preferred.get(&self.key(implementation)) {
                body["preferred"] = preferred.clone();
            } else if let Some(from) = self.substitute(implementation)["from"]
                .as_str()
                .and_then(|key| self.plan.modules.iter().find(|row| self.key(row) == key))
            {
                // A substitute may consume another package's fixture, as
                // still capture consumes window management's display list.
                if let Some(value) = self.value_of(from) {
                    body["preferred"] = value;
                }
            }
        }
        let cause = match reader {
            Some(i) => self.cause_for(crate::runner::Target::Resource(i)),
            None => self.cause(),
        };
        let origin = cause.origin();
        // A capture a live recording press may start (LLP 1126.004 D4): the
        // implementation opens the microphone for it as for the app. Every
        // call names its origin, so a host reads a call that names none as no
        // one's (LLP 1133.023 D7a).
        let press =
            origin == super::CallOrigin::Action && self.press_starts_audio(row, &args, cause);
        body["origin"] = json!(if press { "press" } else { origin.word() });
        // Which press, so a host can ask whether it still runs where it
        // acquires the device.
        if press {
            body["press"] = json!(cause.invocation());
        }
        if origin != super::CallOrigin::App {
            // A call not the app's that would ask (LLP 1133.002 D12): the
            // host reads the status first and refuses it while `prompt`,
            // since only the implementation knows the platform's state.
            let sub = self.substitute(row);
            if self.asks(row, row.send)
                && sub["admission"] != "none"
                && sub["permission"]["status"].is_string()
            {
                body["admit"] = json!({
                    "status": sub["permission"]["status"],
                    "field": sub["permission"]["field"],
                    "denied": sub["permission"]["denied"],
                });
            }
        }
        // A person's input stands (`provenance.rs`): the implementation may take
        // the call as their act.
        if self.user_activation(cause) {
            body["userActivation"] = json!(true);
        }
        // A send's number, which `cancel` names if it is let go (LLP 1133.016 D15 item 2).
        if row.send {
            self.extensions.requests += 1;
            body["request"] = json!(self.extensions.requests);
        }
        if row.live && !row.send {
            self.note_poll(row);
            if let Some(i) = reader {
                let args = body["args"].clone();
                let group = args.to_string();
                let readers = self.extensions.readers.entry(key.clone()).or_default();
                readers.insert(i, group.clone());
                self.extensions
                    .groups
                    .entry(key.clone())
                    .or_default()
                    .insert(group, args);
            }
            self.extensions.live.insert(key);
        }
        // A sampled source's reader carries its cursor (LLP 1133.013 D5),
        // outside the group its arguments make.
        if let Some(after) = self.cursor(row) {
            body["args"]["after"] = json!(after);
        }
        body.to_string().into_bytes()
    }

    /// Request `ticket` went out with `body`: a send to an implementation
    /// is kept by its number until its reply lands.
    pub(super) fn note_send_linked(&mut self, ticket: u64, body: &[u8]) {
        let Ok(v) = serde_json::from_slice::<Json>(body) else {
            return;
        };
        if let (Some(extension), Some(send), Some(n)) = (
            v["extension"].as_str(),
            v["send"].as_str(),
            v["request"].as_u64(),
        ) {
            let owner = v["owner"]
                .as_str()
                .map(|s| format!("#{s}"))
                .unwrap_or_default();
            (self.extensions.sent).insert(ticket, (format!("{extension}.{send}{owner}"), n));
        }
    }

    /// Request `ticket`'s reply landed: its send is no longer cancelled.
    pub(super) fn landed_send_linked(&mut self, ticket: u64) {
        if let Some((_, n)) = self.extensions.sent.remove(&ticket) {
            self.unanchor(n);
        }
    }

    /// Request `ticket` runs on with no answer awaiting it (module work): its
    /// send is not cancelled, and its anchor goes with its reply.
    pub(super) fn keep_send_linked(&mut self, ticket: u64) {
        self.extensions.sent.remove(&ticket);
    }

    /// Each send let go before its reply landed (superseded, its commit
    /// refused): its implementation is told `{"extension", "cancel": n}`,
    /// so the work no one reads stops (LLP 1133.016 D15 item 2).
    pub(in crate::runner) fn cancel_let_go(&mut self) {
        // A call whose final handler runs is held until it answers (LLP
        // 1133.034 D16 item 1): its cancel goes once that ends.
        let gone: Vec<u64> = (self.extensions.sent.iter())
            .filter(|(t, (_, n))| !self.pending.contains_ticket(**t) && !self.final_running(*n))
            .map(|(t, _)| *t)
            .collect();
        let handler = self.native_slot().extension_handler();
        for ticket in gone {
            let Some((key, n)) = self.extensions.sent.remove(&ticket) else {
                continue;
            };
            self.log(format!("cancel {key} request {n}: its call was let go"));
            self.unanchor(n);
            let extension = key.split_once('.').map_or(key.as_str(), |(e, _)| e);
            if let Some(handler) = &handler {
                let body = json!({ "extension": extension, "cancel": n });
                handler(body.to_string().into_bytes(), Reply::new(|_| {}));
            }
        }
    }

    /// The preferred values the agent set for `extension`'s names, for its
    /// implementation bound under the agent: given when it is bound and
    /// whenever one changes, whether or not anything reads the name (LLP
    /// 1133.008 D8 item 9), as `{"extension", "preferred": {name: value}}`.
    pub(in crate::runner) fn tell_preferred(&self, extension: &str) {
        let Some(handler) = self.native_slot().extension_handler() else {
            return;
        };
        let prefix = format!("{extension}.");
        let values: serde_json::Map<String, Json> = (self.extensions.preferred.iter())
            .filter_map(|(k, v)| {
                let name = k.strip_prefix(&prefix)?;
                let name = if name.contains('#') {
                    let row = self
                        .plan
                        .modules
                        .iter()
                        .find(|m| self.key(m) == *k && self.route(m) == Route::Agent)?;
                    self.plan.str(row.declared)
                } else {
                    name
                };
                Some((name.to_owned(), v.clone()))
            })
            .collect();
        // And the state of each permission it declares, which its answers
        // follow (LLP 1133.019 §10: under `limited`, only the selection).
        let permissions: serde_json::Map<String, Json> = (self.plan.modules.iter())
            .filter(|m| self.plan.str(m.extension) == extension)
            .flat_map(|m| {
                let list = self.substitute(m)["permissionList"].clone();
                list.as_array().cloned().unwrap_or_default()
            })
            .filter_map(|p| {
                let name = p["name"].as_str()?.to_owned();
                // A `<prefix>.*` permission stands for each one set under it.
                let under: Vec<String> = match name.strip_suffix('*') {
                    Some(pre) => (self.extensions.permission.keys())
                        .filter(|k| k.starts_with(pre))
                        .cloned()
                        .collect(),
                    None => vec![name],
                };
                Some(
                    under
                        .into_iter()
                        .map(|n| (n.clone(), json!(self.permission_state(&n)))),
                )
            })
            .flatten()
            .collect();
        // The facts a person's answer kept beside a state the platform
        // hides (`keyed.rs`), as the `facts` word.
        let mut values = values;
        if let Some(facts) = self.facts_of(extension) {
            values.insert("facts".into(), facts);
        }
        // The app's catalogue, which a synthetic store sells (LLP 1133.015 §9).
        let catalog = (self.plan.modules.iter())
            .filter(|m| self.plan.str(m.extension) == extension)
            .map(|m| self.substitute(m)["catalog"].clone())
            .find(|c| !c.is_null());
        if let Some(catalog) = catalog {
            values.insert("catalog".into(), catalog);
        }
        let body =
            json!({ "extension": extension, "preferred": values, "permissions": permissions });
        handler(body.to_string().into_bytes(), Reply::new(|_| {}));
    }

    /// The app went to the foreground or left it: each implementation that
    /// answers here is told, `{"extension", "foreground": bool}`, as the
    /// fact admission reads (LLP 1133.009 D10 item 3). An implementation
    /// begins in the foreground.
    pub(super) fn tell_foreground_linked(&self) {
        let Some(handler) = self.native_slot().extension_handler() else {
            return;
        };
        let told: std::collections::BTreeSet<&str> = (self.plan.modules.iter())
            .filter(|m| self.route(m) != Route::Substitute)
            .map(|m| self.plan.str(m.extension))
            .collect();
        for extension in told {
            let body = json!({ "extension": extension, "foreground": !self.page.in_background() });
            handler(body.to_string().into_bytes(), Reply::new(|_| {}));
        }
    }

    /// A data-code read of a bound live source, counted as a reader too.
    pub(in crate::runner) fn bound_read(&mut self, key: &str) {
        let live = (self.plan.modules.iter())
            .any(|m| m.live && !m.send && self.route(m) != Route::Substitute && self.key(m) == key);
        if live {
            self.extensions.live.insert(key.to_owned());
        }
    }

    /// Each bound live source no answer reads any longer: released, once
    /// (after a commit), `{"extension", "release": name}`. Before that, each
    /// argument group no Contract reader asks with any longer, `{"extension",
    /// "release": name, "args"}` (LLP 1133.009 D10 item 12): only once no
    /// request of the source is in flight, so the implementation has a
    /// reader's new arguments before it hears the old ones are gone. A
    /// group data code asks for is released only with the whole name.
    pub(in crate::runner) fn release_idle(&mut self) {
        // Each provider's keys, and the rows they name.
        let mut live: BTreeMap<String, (Vec<String>, Vec<ModulesRow>)> = BTreeMap::new();
        for key in &self.extensions.live {
            let row = self.plan.modules.iter().find(|m| self.key(m) == *key);
            let provider = match row {
                Some(row) if self.route(row) != Route::Substitute => {
                    format!("bound:{}", key.split('#').next().unwrap_or(key))
                }
                _ => format!("substitute:{key}"),
            };
            let (keys, rows) = live.entry(provider).or_default();
            keys.push(key.clone());
            rows.extend(row.cloned());
        }
        let mut released: Vec<Json> = Vec::new();
        for (provider, (keys, rows)) in live {
            let key = &keys[0];
            let Some((extension, name)) = key.split_once('.') else {
                continue;
            };
            let registration = (rows.iter()).find(|r| self.registers(r));
            let bound = provider.starts_with("bound:");
            if !keys.iter().any(|key| self.read_by_any(key)) {
                for key in &keys {
                    self.extensions.live.remove(key);
                    self.extensions.readers.remove(key);
                    self.extensions.groups.remove(key);
                    // A reader asking again polls it again (`note_poll`).
                    self.extensions.polls.remove(key);
                }
                // Each registration still open closes by its number before
                // the whole-name release (LLP 1133.002 D14).
                for row in rows.iter().filter(|_| bound) {
                    for (number, args) in self.registrations_closed(row, None) {
                        let release = self.key(row);
                        let release = release.split_once('.').map_or(name, |(_, n)| n);
                        released.push(json!({ "extension": extension, "release": release,
                            "args": args, "registration": number }));
                    }
                }
                self.log(format!("release {key}: no reader is left"));
                released.push(json!({ "extension": extension, "release": name }));
                continue;
            }
            if keys.iter().any(|key| self.asking(key)) {
                continue;
            }
            let mut current = BTreeSet::new();
            let mut told: BTreeMap<String, Json> = BTreeMap::new();
            for key in &keys {
                let wanted = self.read_by_any(key);
                let resources = &self.resources;
                let readers = self.extensions.readers.entry(key.clone()).or_default();
                readers.retain(|i, _| {
                    wanted
                        && (resources.get(*i))
                            .is_some_and(|row| row.state.as_ref().is_some_and(|s| !s.asleep))
                });
                current.extend(readers.values().cloned());
                if let Some(groups) = self.extensions.groups.get(key) {
                    for (group, args) in groups {
                        told.entry(group.clone()).or_insert_with(|| args.clone());
                    }
                }
            }
            let gone: Vec<(String, Json)> = told
                .iter()
                .filter(|(group, _)| !current.contains(*group))
                .map(|(group, args)| (group.clone(), args.clone()))
                .collect();
            for key in &keys {
                if let Some(groups) = self.extensions.groups.get_mut(key) {
                    groups.retain(|g, _| current.contains(g));
                }
            }
            for (group, args) in gone {
                let mut body = json!({ "extension": extension, "release": name, "args": args });
                if let Some(row) = registration {
                    // Another reader group may still hold the same registration.
                    let same = |g: &String| {
                        let parsed;
                        let g = match told.get(g) {
                            Some(g) => g,
                            None => {
                                parsed = serde_json::from_str(g).unwrap_or_default();
                                &parsed
                            }
                        };
                        self.same_registration(row, g, &args)
                    };
                    if current.iter().any(same) {
                        continue;
                    }
                    if bound {
                        let closed = self.registrations_closed(row, Some(&args));
                        debug_assert!(closed.len() <= 1);
                        if let Some((number, _)) = closed.first() {
                            body["registration"] = json!(number);
                        }
                    }
                }
                self.log(format!("release {key} {group}: no reader asks with it"));
                released.push(body);
            }
        }
        let handler = self.native_slot().extension_handler();
        for mut body in released {
            let key = format!(
                "{}.{}",
                body["extension"].as_str().unwrap_or_default(),
                body["release"].as_str().unwrap_or_default()
            );
            let row = (self.plan.modules.iter())
                .find(|m| self.key(m) == key)
                .cloned();
            // A registration the substitute answers is unlisted rather than
            // told (`declared/desktop.rs`).
            match row {
                Some(row) if self.route(&row) == Route::Substitute => {
                    self.shortcut_released(&row, body.get("args"));
                }
                _ => {
                    if let Some(handler) = &handler {
                        if let Some((name, owner)) = body["release"]
                            .as_str()
                            .and_then(|s| s.split_once('#'))
                            .map(|(n, o)| (n.to_owned(), o.to_owned()))
                        {
                            body["release"] = json!(name);
                            body["owner"] = json!(owner);
                        }
                        handler(body.to_string().into_bytes(), Reply::new(|_| {}));
                    }
                }
            }
        }
    }

    /// Whether a request of `key` is in flight.
    pub(super) fn asking(&self, key: &str) -> bool {
        (self.pending.iter()).any(|p| {
            (p.keepable.as_ref())
                .and_then(|r| self.module_topic(&r.body))
                .as_deref()
                == Some(key)
        })
    }

    /// Whether any resource reads `key`: its source's own reader, an answer
    /// whose data code read it, or one asked again that is reading it now.
    /// A fresh answer's topics replace the last one's before its module
    /// request lands (`settlement.rs`), so that request is a reader too. A
    /// resource whose gate closed is idle and reads nothing; it keeps its
    /// value, not its source (LLP 1161.002 D2).
    fn read_by_any(&self, key: &str) -> bool {
        let Some(row) = self.plan.modules.iter().find(|m| self.key(m) == key) else {
            return false;
        };
        let source = self.plan.sources[row.source.0 as usize].name;
        // A child's declared row and a destroyed instance's read nothing
        // (LLP 1035.005.004 D4).
        (0..self.resources.len()).any(|i| {
            let asleep = (self.resources[i].state.as_ref()).is_some_and(|s| s.asleep);
            !asleep
                && !self.settles_to_nothing(i)
                && (self.resource_row(i).source == source
                    || self.resources[i].watching.iter().any(|t| t == key))
        }) || self.pending.iter().any(|p| {
            (p.keepable.as_ref())
                .and_then(|r| self.module_topic(&r.body))
                .as_deref()
                == Some(key)
        })
    }
}

/// `value` without its `null` fields, at every depth, records inside lists
/// included: what the call wrote. A list's own `null` elements stay, since
/// their places are meaningful.
fn written(value: &mut Json) {
    match value {
        Json::Object(map) => {
            map.retain(|_, v| !v.is_null());
            map.values_mut().for_each(written);
        }
        Json::Array(items) => items.iter_mut().for_each(written),
        _ => {}
    }
}

#[cfg(test)]
mod written_tests {
    use super::written;
    use serde_json::json;

    /// A record inside a list loses its `null` fields as a top-level one does,
    /// so a platform reads an option the call left out as absent: Android's
    /// `optString` reads a `null` it is handed as the text "null".
    #[test]
    fn null_fields_are_dropped_inside_lists_and_null_elements_kept() {
        let mut call = json!({
            "shortcuts": [{ "name": "Open", "short_name": null, "icons": [{ "src": "a", "sizes": null }] }],
            "records": [null, { "id": null }],
            "limit": null,
        });
        written(&mut call);
        assert_eq!(
            call,
            json!({ "shortcuts": [{ "name": "Open", "icons": [{ "src": "a" }] }], "records": [null, {}] })
        );
    }

    /// Exact dispatch preserves 17-digit IEEE-754 doubles (such as 104 % text
    /// size and a 1.5x crop edge) across `number_data_call` and `module_call`
    /// for Windows native screen capture, while `Route::Agent` and non-Windows
    /// hosts keep `serde_json`'s default reader.
    #[test]
    fn windows_capture_dispatch_preserves_each_double_exactly() {
        use std::sync::{Arc, Mutex};
        for value in [
            f64::from(1.04f32),
            90.33333333333333,
            985.6906946328695,
            0.10000000000000005,
        ] {
            let call = json!({ "args": { "screen": { "devicePixelRatio": value } } });
            let forwarded =
                super::with_field(call.to_string().as_bytes(), "authority", json!("app"), true);
            let numbered = super::with_field(&forwarded, "request", json!(7), true);
            let read = super::parse_json(&numbered, true).unwrap();
            let arrived = read["args"]["screen"]["devicePixelRatio"].as_f64();
            assert_eq!(arrived.map(f64::to_bits), Some(value.to_bits()), "{value}");
            assert_eq!(read["authority"], "app");
            assert_eq!(read["request"], 7);
        }
        // Default `with_authority` keeps `serde_json`'s default float reader.
        let crop_x = json!({ "args": { "rect": { "x": 90.33333333333333_f64 } } });
        let default_forwarded = super::with_authority(crop_x.to_string().as_bytes(), "app");
        let default_read: serde_json::Value = serde_json::from_slice(&default_forwarded).unwrap();
        assert_ne!(
            default_read["args"]["rect"]["x"].as_f64().map(f64::to_bits),
            Some(90.33333333333333_f64.to_bits())
        );

        // Runner dispatch enables exact decoding for bound `screen-capture` /
        // `window-management` calls on both `Route::Real` and `Route::Agent`
        // across hosts so fixtures and native hosts compute identical crops,
        // while keeping unrelated extensions like `geolocation` on `serde_json`.
        let mut b = exact_plan::builder::PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let string = b.primitive(exact_plan::TypeKind::String);
        for (ext, name, send, sub) in [
            ("window-management", "getScreenDetails", false, "{}"),
            (
                "screen-capture",
                "captureScreens",
                true,
                r#"{"implementation":true}"#,
            ),
            ("geolocation", "getCurrentPosition", false, "{}"),
        ] {
            let source = b.source(name, &[], string);
            b.module(source, (ext, ext), name, send, false, "never", "", sub);
        }
        b.node(
            exact_kernel::NodeType::View as u8,
            None,
            None,
            0,
            &[],
            &[],
            None,
        );
        let plan = b.finish().unwrap();
        let mut runner = crate::Runner::boot(
            plan,
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let captured = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let seen = captured.clone();
        runner
            .native_slot()
            .host_packages(Some(Arc::new(move |body, reply| {
                seen.lock().unwrap().push(body);
                reply.send(crate::Outcome::Response(crate::Response {
                    status: 200,
                    headers: vec![],
                    body: b"{}".to_vec(),
                }));
            })));
        let wm = runner.plan.modules[0].clone();
        let sc = runner.plan.modules[1].clone();
        let geo = runner.plan.modules[2].clone();
        let scale = f64::from(1.04_f32);
        let x = 90.33333333333333_f64;
        let call_bytes = json!({
            "extension": "screen-capture",
            "send": "captureScreens",
            "args": {"screen": {"devicePixelRatio": scale}, "rect": {"x": x}}
        })
        .to_string()
        .into_bytes();
        let wm_call = json!({
            "extension": "window-management",
            "source": "getScreenDetails",
            "args": {}
        })
        .to_string()
        .into_bytes();
        let geo_call = json!({
            "extension": "geolocation",
            "source": "getCurrentPosition",
            "args": {}
        })
        .to_string()
        .into_bytes();
        let reply_bytes = json!({"currentScreen": {"devicePixelRatio": scale}})
            .to_string()
            .into_bytes();

        let dispatch =
            |runner: &mut crate::Runner<()>, raw: &[u8]| -> (serde_json::Value, crate::Response) {
                let mut req = crate::Request::native(raw.to_vec());
                runner.number_data_call(&mut req);
                let Some(crate::request::Dispatch::Run(crate::request::Work::Later(work))) =
                    runner.module_call(&req)
                else {
                    panic!("expected forwarded module call");
                };
                let reply_box = Arc::new(Mutex::new(None));
                let slot = reply_box.clone();
                work(crate::request::Reply::new(move |o| {
                    *slot.lock().unwrap() = Some(o);
                }));
                let body = captured.lock().unwrap().pop().expect("forwarded body");
                let Some(crate::Outcome::Response(resp)) = reply_box.lock().unwrap().take() else {
                    panic!("expected module response");
                };
                (super::parse_json(&body, true).unwrap(), resp)
            };
        let has_exact_header = |r: &crate::Response| {
            r.headers
                .iter()
                .any(|(k, v)| (k.as_str(), v.as_str()) == crate::json::EXACT_NUMBERS_HEADER)
        };

        // Windows `Route::Real`: `number_data_call` + `module_call` preserve both doubles
        // and mark only display/capture replies, never unrelated modules like geolocation.
        runner.set_module_target("windows");
        runner.extensions.bound.insert("screen-capture".into());
        runner.extensions.bound.insert("window-management".into());
        runner.extensions.bound.insert("geolocation".into());
        assert!(runner.route(&sc) == super::Route::Real);
        assert!(runner.route(&wm) == super::Route::Real);
        assert!(runner.route(&geo) == super::Route::Real);
        let (forwarded, sc_resp) = dispatch(&mut runner, &call_bytes);
        assert!(forwarded["request"].as_u64().is_some());
        assert!(has_exact_header(&sc_resp));
        assert_eq!(
            forwarded["args"]["screen"]["devicePixelRatio"]
                .as_f64()
                .map(f64::to_bits),
            Some(scale.to_bits())
        );
        assert_eq!(
            forwarded["args"]["rect"]["x"].as_f64().map(f64::to_bits),
            Some(x.to_bits())
        );
        // A boundary decimal that `serde_json` accepts as `f64::MAX` while
        // `exact_num` rejects as overflow must fall back without panicking.
        let boundary = br#"{"extension":"screen-capture","send":"captureScreens","args":{"rect":{"x":179769313486231581e291}}}"#;
        let boundary_with_field = super::with_field(boundary, "request", json!(7), true);
        let boundary_field_val = super::parse_json(&boundary_with_field, true).unwrap();
        assert_eq!(boundary_field_val["request"], 7);
        assert_eq!(
            boundary_field_val["args"]["rect"]["x"].as_f64(),
            Some(f64::MAX)
        );
        let (boundary_forwarded, boundary_resp) = dispatch(&mut runner, boundary);
        assert!(boundary_forwarded["request"].as_u64().is_some());
        assert!(has_exact_header(&boundary_resp));
        assert_eq!(
            boundary_forwarded["args"]["rect"]["x"].as_f64(),
            Some(f64::MAX)
        );
        let (_, wm_resp) = dispatch(&mut runner, &wm_call);
        assert!(has_exact_header(&wm_resp));
        let (_, geo_resp) = dispatch(&mut runner, &geo_call);
        assert!(!has_exact_header(&geo_resp));
        let parsed_reply =
            super::parse_json(&reply_bytes, runner.exact_capture_numbers(&wm, true)).unwrap();
        assert_eq!(
            parsed_reply["currentScreen"]["devicePixelRatio"]
                .as_f64()
                .map(f64::to_bits),
            Some(scale.to_bits())
        );

        // `Route::Agent` on `screen-capture` uses the same exact decoding so
        // fixture crops match native hosts bit-for-bit.
        runner.extensions.bound.clear();
        runner.extensions.agent.insert("screen-capture".into());
        runner.extensions.agent.insert("window-management".into());
        assert!(runner.route(&sc) == super::Route::Agent);
        let (agent_forwarded, agent_resp) = dispatch(&mut runner, &call_bytes);
        assert!(has_exact_header(&agent_resp));
        assert_eq!(
            agent_forwarded["args"]["rect"]["x"]
                .as_f64()
                .map(f64::to_bits),
            Some(x.to_bits())
        );

        // Non-Windows `Route::Real` also preserves exact capture geometry while
        // unrelated modules like `geolocation` remain on default `serde_json`.
        runner.set_module_target("macos");
        runner.extensions.agent.clear();
        runner.extensions.bound.insert("screen-capture".into());
        runner.extensions.bound.insert("window-management".into());
        runner.extensions.bound.insert("geolocation".into());
        assert!(runner.route(&sc) == super::Route::Real);
        let (mac_forwarded, mac_resp) = dispatch(&mut runner, &call_bytes);
        assert!(has_exact_header(&mac_resp));
        assert_eq!(
            mac_forwarded["args"]["rect"]["x"]
                .as_f64()
                .map(f64::to_bits),
            Some(x.to_bits())
        );
        let (_, mac_wm_resp) = dispatch(&mut runner, &wm_call);
        assert!(has_exact_header(&mac_wm_resp));
        let (_, mac_geo_resp) = dispatch(&mut runner, &geo_call);
        assert!(!has_exact_header(&mac_geo_resp));
    }

    /// A first post-boot `bind_extensions` that drops a boot-roster extension
    /// retires its in-flight native reads, releases its live providers, and
    /// announces its transition to `Route::Substitute` without disturbing
    /// sibling writes or still-bound extensions (#3361).
    #[test]
    fn first_bind_dropping_boot_extension_retires_reads_releases_live_and_keeps_writes() {
        use crate::time::{launching_with, Launch};
        use crate::{Dispatch, Outcome, Reply, Response, Runner, Value, Work};
        use exact_kernel::{Kernel, NodeType};
        use exact_plan::{asm::Asm, builder::PlanBuilder, TypeKind};
        use serde_json::Value as Json;
        use std::sync::{Arc, Mutex};

        let make_plan = || {
            let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
            let string = b.primitive(TypeKind::String);
            let opt_string = b.option(string);
            let auth_src = b.source("localAuthStatus", &[], string);
            b.module(
                auth_src,
                ("local-auth", "@exact/local-auth"),
                "localAuthStatus",
                false,
                true,
                "never",
                "",
                &json!({ "default": "sub-auth" }).to_string(),
            );
            let auth_send = b.source("authenticate", &[], string);
            b.module(
                auth_send,
                ("local-auth", "@exact/local-auth"),
                "authenticate",
                true,
                false,
                "never",
                "",
                &json!({ "default": "sub-send" }).to_string(),
            );
            let bat_src = b.source("getBattery", &[], string);
            b.module(
                bat_src,
                ("battery", "@exact/battery"),
                "getBattery",
                false,
                true,
                "never",
                "",
                &json!({ "default": "sub-bat" }).to_string(),
            );
            let bat_send = b.source("pingBattery", &[], string);
            b.module(
                bat_send,
                ("battery", "@exact/battery"),
                "pingBattery",
                true,
                false,
                "never",
                "",
                &json!({ "default": "sub-ping" }).to_string(),
            );
            b.resource("status", "localAuthStatus", &[], string, None);
            b.resource("battery", "getBattery", &[], string, None);
            let none = b.constant(&Value::NONE);
            let auth_slot = b.slot("authResult", opt_string, none);
            let auth_mut = b.mutation("authResult", auth_slot, string);
            let auth_name = b.str("authenticate");
            let mut auth_body = Asm::new();
            auth_body.send(auth_mut, auth_name, 0);
            let auth_body = b.code(auth_body);
            b.action("doAuth", &[], &[auth_slot], auth_body);
            let bat_slot = b.slot("batResult", opt_string, none);
            let bat_mut = b.mutation("batResult", bat_slot, string);
            let bat_name = b.str("pingBattery");
            let mut bat_body = Asm::new();
            bat_body.send(bat_mut, bat_name, 0);
            let bat_body = b.code(bat_body);
            b.action("doBat", &[], &[bat_slot], bat_body);
            b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
            b.finish().unwrap()
        };
        let ok = |s: &str| {
            Outcome::Response(Response {
                status: 200,
                headers: vec![],
                body: json!(s).to_string().into_bytes(),
            })
        };

        // Case 1: Narrowing boot roster `["local-auth", "battery"]` -> `["battery"]`
        // while `localAuthStatus` read and sibling writes are in flight.
        let mut r = launching_with(
            Launch {
                module_target: Some("android"),
                bound_extensions: vec!["local-auth".into(), "battery".into()],
                ..Launch::NONE
            },
            || {
                Runner::boot(
                    make_plan(),
                    (),
                    Kernel::with_monospace(),
                    Default::default(),
                    "/",
                )
                .unwrap()
            },
        );
        let calls: Arc<Mutex<Vec<Json>>> = Arc::new(Mutex::new(Vec::new()));
        let held: Arc<Mutex<Vec<(String, Reply)>>> = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        let parked = held.clone();
        r.native_slot()
            .host_packages(Some(Arc::new(move |body, reply| {
                let req: Json = serde_json::from_slice(&body).unwrap();
                seen.lock().unwrap().push(req.clone());
                if req.get("release").is_some() {
                    reply.send(ok("released"));
                } else if req.get("source").and_then(Json::as_str) == Some("getBattery") {
                    reply.send(ok("real-bat"));
                } else {
                    let key = req
                        .get("source")
                        .or_else(|| req.get("send"))
                        .and_then(Json::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    parked.lock().unwrap().push((key, reply));
                }
            })));
        r.act("doAuth", Vec::new()).unwrap();
        r.act("doBat", Vec::new()).unwrap();

        let mut in_flight: Vec<(String, u64, Arc<Mutex<Option<Outcome>>>)> = Vec::new();
        for out in r.take_requests() {
            let body: Json = serde_json::from_slice(&out.request.body).unwrap();
            let name = body
                .get("source")
                .or_else(|| body.get("send"))
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_owned();
            let Dispatch::Run(Work::Later(work)) = r.native_work(&out.request) else {
                panic!("expected native work for {name}");
            };
            let slot = Arc::new(Mutex::new(None));
            let writer = slot.clone();
            work(Reply::new(move |o| *writer.lock().unwrap() = Some(o)));
            let immediate = slot.lock().unwrap().take();
            if let Some(outcome) = immediate {
                let _ = r.fulfill(out.ticket, outcome);
            } else {
                in_flight.push((name, out.ticket, slot));
            }
        }
        assert_eq!(r.resource("battery"), Some(&Value::str("real-bat")));
        assert_eq!(in_flight.len(), 3, "auth read + 2 sibling writes in flight");

        // Drop `local-auth`, keep `battery`.
        r.bind_extensions(&["battery"], &[]);
        // Live provider for `localAuthStatus` was released; `battery` was not.
        let releases: Vec<String> = calls
            .lock()
            .unwrap()
            .iter()
            .filter_map(|c| {
                Some(format!(
                    "{}.{}",
                    c.get("extension")?.as_str()?,
                    c.get("release")?.as_str()?
                ))
            })
            .collect();
        assert_eq!(releases, ["local-auth.localAuthStatus"]);

        // Applying announced updates settles `status` to `Route::Substitute`.
        let _ = r.apply_announced();
        assert_eq!(r.resource("status"), Some(&Value::str("sub-auth")));
        assert_eq!(r.resource("battery"), Some(&Value::str("real-bat")));
        assert!(
            r.take_requests().is_empty(),
            "kept battery must not be re-read"
        );

        // Late reply to the retired read is ignored; both sibling writes still land.
        for (name, reply) in held.lock().unwrap().drain(..) {
            reply.send(ok(&format!("late-{name}")));
        }
        for (name, ticket, slot) in in_flight {
            let outcome = slot.lock().unwrap().take().expect("replied");
            let res = r.fulfill(ticket, outcome);
            if name == "localAuthStatus" {
                assert!(res.is_ok());
            } else {
                assert!(res.is_ok(), "sibling write {name} must still land");
            }
        }
        assert_eq!(r.resource("status"), Some(&Value::str("sub-auth")));
        assert_eq!(
            r.slot("authResult"),
            Some(&Value::some(Value::str("late-authenticate")))
        );
        assert_eq!(
            r.slot("batResult"),
            Some(&Value::some(Value::str("late-pingBattery")))
        );

        // Case 2: Dropping ALL boot extensions (`&[], &[]`) releases live providers
        // and announces transition to `Route::Substitute`.
        let mut r2 = launching_with(
            Launch {
                module_target: Some("android"),
                bound_extensions: vec!["local-auth".into()],
                ..Launch::NONE
            },
            || {
                Runner::boot(
                    make_plan(),
                    (),
                    Kernel::with_monospace(),
                    Default::default(),
                    "/",
                )
                .unwrap()
            },
        );
        let calls2: Arc<Mutex<Vec<Json>>> = Arc::new(Mutex::new(Vec::new()));
        let seen2 = calls2.clone();
        r2.native_slot()
            .host_packages(Some(Arc::new(move |body, reply| {
                let req: Json = serde_json::from_slice(&body).unwrap();
                seen2.lock().unwrap().push(req);
                reply.send(ok("real-auth"));
            })));
        for out in r2.take_requests() {
            if let Dispatch::Run(Work::Later(work)) = r2.native_work(&out.request) {
                let slot = Arc::new(Mutex::new(None));
                let writer = slot.clone();
                work(Reply::new(move |o| *writer.lock().unwrap() = Some(o)));
                let outcome = slot.lock().unwrap().take().unwrap();
                let _ = r2.fulfill(out.ticket, outcome);
            }
        }
        assert_eq!(r2.resource("status"), Some(&Value::str("real-auth")));
        r2.bind_extensions(&[], &[]);
        let releases2: Vec<String> = calls2
            .lock()
            .unwrap()
            .iter()
            .filter_map(|c| {
                Some(format!(
                    "{}.{}",
                    c.get("extension")?.as_str()?,
                    c.get("release")?.as_str()?
                ))
            })
            .collect();
        assert_eq!(releases2, ["local-auth.localAuthStatus"]);
        let _ = r2.apply_announced();
        assert_eq!(r2.resource("status"), Some(&Value::str("sub-auth")));
    }
}
