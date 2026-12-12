//! A module's events (LLP 1133.004 D6): a click on a notification, which
//! a value cannot carry, since two clicks are two openings. The plan names
//! each event the root hears and the action it runs (`module_events`).
//!
//! - **Raised** by the host, never during a commit: queued, the host woken,
//!   and delivered by [`Runner::apply_announced`], each as its own commit,
//!   in order, once. None is coalesced.
//! - **Held, and bounded:** up to the event's `hold`, the oldest dropped
//!   and journaled past it.
//! - **Origin** (LLP 1133.002 D12): an activation, a person's act on the
//!   platform's own UI that only the host raises, runs its action with a
//!   person's origin; an event a package emits runs with the device's, so a
//!   request it leads to while `prompt` fails, reason `person-required`.
//! - **Registrations** (LLP 1133.002 D14): an event naming the
//!   registration that raised it is judged again when heard. A press of
//!   one closed, or one whose installation was refused, is dropped, and
//!   carries its input only once an answer said it is installed; a
//!   release is heard once for each press heard (`declared/desktop.rs`).

use super::super::provenance::Cause;
use super::super::{CommitReceipt, DataSource, Runner, RunnerError};
use super::declared::Registrar;
use super::{CallOrigin, Json, ModulesRow};
use std::collections::VecDeque;

/// The prefix of a `changed` topic that is an event a bound implementation
/// emitted, `{"extension", "event", "args", "seq"}` after it: a module's one
/// channel to the runner carries it, and `seq` keeps two alike from
/// coalescing as two announcements of one topic do.
pub(in crate::runner) const EMITTED: &str = "exact-event:";

#[derive(Default)]
pub(in crate::runner) struct Events {
    queued: VecDeque<Raised>,
}

struct Raised {
    presentation: bool,
    row: usize,
    args: Vec<Json>,
    origin: CallOrigin,
    cause: Cause,
    /// The registration it is a press or release of, where it names one,
    /// which decides again when it is heard (LLP 1133.002 D14).
    registrar: Option<Registrar>,
}

impl<D: DataSource> Runner<D> {
    /// The host raises event `name` of `extension` with `args`, a JSON
    /// array: `origin` is [`CallOrigin::App`], a person's, only for an
    /// activation the host's own platform callback reported. Queued for
    /// [`Runner::apply_announced`]; `Err` for an event the plan does not
    /// know or arguments that are not an array.
    ///
    /// `registration` is the number of the registration whose platform
    /// callback raised it (LLP 1133.023 D7a); one not open, but for a
    /// release owed to a press heard, is dropped and journaled.
    /// `received_ms` is when an emitted event arrived on the runner's
    /// clock, where the runner dated it while it waited
    /// (`AnnouncedQueue::receive`).
    pub(super) fn raise_module_event_linked(
        &mut self,
        extension: &str,
        name: &str,
        args: &str,
        origin: CallOrigin,
        registration: Option<u64>,
        received_ms: Option<f64>,
    ) -> Result<(), String> {
        let args: Vec<Json> = serde_json::from_str(args)
            .map_err(|_| format!("{extension}.{name}: the arguments are a JSON array"))?;
        match self.native_registrar(extension, name, &args, registration) {
            Ok(registrar) => {
                let received = (origin, received_ms);
                self.queue_module_event(extension, name, args, received, false, registrar)
            }
            Err(why) => {
                self.log(format!("{extension}.{name}: dropped, {why}"));
                Ok(())
            }
        }
    }

    pub(super) fn queue_module_event(
        &mut self,
        extension: &str,
        name: &str,
        args: Vec<Json>,
        (origin, received_ms): (CallOrigin, Option<f64>),
        presentation: bool,
        registered: Option<Registrar>,
    ) -> Result<(), String> {
        let key = format!("{extension}.{name}");
        let Some(row) = (self.plan.module_events.iter()).position(|e| {
            self.plan.str(e.extension) == extension && self.plan.str(e.declared) == name
        }) else {
            self.log(format!("{key}: no handler hears it"));
            return Ok(());
        };
        let declared = &self.plan.module_events[row];
        if self.plan.str(declared.raised) == "wake" {
            return Err(format!(
                "{key}: a wake raises it, at the platform's call (`raise_wake`)"
            ));
        }
        // An activation is the host's to raise: a package's own raising of
        // one has the device's origin, the least privileged.
        let origin = match (self.plan.str(declared.raised), origin) {
            ("activation", origin) => origin,
            _ => CallOrigin::Device,
        };
        // Each event's own bound: past it, its own oldest is dropped.
        let hold = declared.hold.max(1) as usize;
        let mut raised = Cause::raised(origin);
        // A press heard from a live registration carries the input its
        // registrar names, from when the runner received it, unless a cause
        // other than the app's own traced work was admitted to that
        // registration: a join keeps evidence only where every contributor
        // has it (LLP 1133.023 D7a).
        let heard = registered.filter(|r| {
            let allowed = if r.listed {
                r.cause.only_app_or_device()
            } else {
                r.cause.only(CallOrigin::App)
            };
            r.kinds != 0
                && matches!(origin, CallOrigin::App | CallOrigin::Device)
                && allowed
                && !r.cause.is_data()
        });
        if let Some(registrar) = heard {
            self.sample();
            // No later than now: a sample may not have dated it yet.
            let at_ms = received_ms.map_or(self.now_ms, |at| at.min(self.now_ms));
            raised = raised.heard(registrar.kinds, at_ms);
        }
        let cause = (registered.map(|r| r.cause))
            .filter(|c| c.hidden_show_reason().is_some())
            .map_or(raised, |c| self.join_causes(raised, c));
        let queued = &mut self.extensions.events.queued;
        queued.push_back(Raised {
            row,
            args,
            origin,
            presentation,
            cause,
            registrar: registered.filter(|r| r.number.is_some()),
        });
        let mut dropped = Vec::new();
        while queued.iter().filter(|r| r.row == row).count() > hold {
            let Some(at) = queued.iter().position(|r| r.row == row) else {
                break;
            };
            let old = queued.remove(at).expect("found above");
            let first = old.args.first().cloned().unwrap_or(Json::Null);
            dropped.push(
                first
                    .as_str()
                    .map_or_else(|| first.to_string(), str::to_owned),
            );
        }
        for first in dropped {
            self.log(format!("{key}: dropped ({first})"));
        }
        self.log(format!("{key}: raised"));
        self.native_slot().changed("");
        Ok(())
    }

    /// An event a bound implementation emitted, dated `received_ms`, its
    /// arrival on the runner's clock where the runner dated it: the
    /// device's origin, whatever it claims, and the registration it names
    /// (LLP 1133.023 D7a).
    pub(super) fn raise_emitted_linked(&mut self, body: &str, received_ms: Option<f64>) {
        let v: Json = serde_json::from_str(body).unwrap_or_default();
        let (Some(extension), Some(event)) = (v["extension"].as_str(), v["event"].as_str()) else {
            self.log(format!("an emitted event is unreadable: {body}"));
            return;
        };
        // A number no host would send names no registration the runner holds.
        let registration = match v.get("registration") {
            None => None,
            Some(n) => match n.as_u64().filter(|n| (1..1 << 53).contains(n)) {
                Some(n) => Some(n),
                None => {
                    self.log(format!(
                        "{extension}.{event}: dropped, registration {n} is no number"
                    ));
                    return;
                }
            },
        };
        let args = v["args"].to_string();
        let origin = CallOrigin::Device;
        let raised = self.raise_module_event_linked(
            extension,
            event,
            &args,
            origin,
            registration,
            received_ms,
        );
        if let Err(e) = raised {
            self.log(e);
        }
    }

    /// Each queued event, in order, one commit each: its action run with as
    /// many of its arguments as the action takes, under its origin.
    pub(super) fn deliver_module_events_linked(
        &mut self,
    ) -> (Vec<CommitReceipt>, Option<RunnerError>) {
        self.journal_effect_lines();
        let mut receipts = Vec::new();
        // A handler's new event already has its place in the FIFO and its own wake.
        for _ in 0..self.extensions.events.queued.len() {
            match self.hear_module_event() {
                Ok(Some(receipt)) => receipts.push(receipt),
                Ok(None) => (),
                Err(error) => return (receipts, Some(error)),
            }
        }
        (receipts, None)
    }

    pub(super) fn has_module_event(&self) -> bool {
        !self.extensions.events.queued.is_empty()
    }

    pub(super) fn has_queued_presentation(&self) -> bool {
        self.extensions
            .events
            .queued
            .iter()
            .any(|event| event.presentation)
    }

    pub(super) fn hear_module_event(&mut self) -> Result<Option<CommitReceipt>, RunnerError> {
        let Some(mut raised) = self.extensions.events.queued.pop_front() else {
            return Ok(None);
        };
        let row = self.plan.module_events[raised.row].clone();
        let key = format!(
            "{}.{}",
            self.plan.str(row.extension),
            self.plan.str(row.declared)
        );
        let action = self.plan.action(row.action).clone();
        let mut args = Vec::new();
        let mut refused = None;
        for (i, p) in action.params.iter().enumerate() {
            let ty = self.plan.param(p).ty;
            let json = raised.args.get(i).cloned().unwrap_or(Json::Null);
            match self.event_arg(ty, &json) {
                Ok(v) => args.push(v),
                Err(why) => refused = Some(why),
            }
        }
        if let Some(why) = refused {
            self.log(format!("{key}: refused: {why}"));
            return Ok(None);
        }
        // What its registration decided while it waited: closed, refused
        // its installation, or not yet confirmed it.
        if let Some(registrar) = raised.registrar {
            match self.registration_hears(&registrar) {
                Ok(true) => (),
                Ok(false) => raised.cause = raised.cause.without_input(),
                Err(why) => {
                    self.log(format!("{key}: dropped, {why}"));
                    return Ok(None);
                }
            }
        }
        let action_name = self.plan.str(action.name).to_owned();
        self.log(format!("{key}: heard by {action_name}"));
        // Only an activation the host raised is queued as the app's.
        if raised.origin == CallOrigin::App {
            self.note_activation();
        }
        self.as_cause(raised.cause, |r| r.run_action(row.action, args, &[]))
            .map(Some)
    }

    /// Journal a request a commit not the app's made while `prompt`, which
    /// [`Self::decide`] refuses (LLP 1133.002 D12); whether it was one.
    pub(super) fn say_person_required(
        &mut self,
        row: &ModulesRow,
        args: &Json,
        send: bool,
        cause: Cause,
    ) -> bool {
        let origin = cause.origin();
        if origin == CallOrigin::App {
            return false;
        }
        let sub = self.substitute_for(row, args);
        let Some(name) = sub["permission"]["name"].as_str() else {
            return false;
        };
        let refused = self.permission_state(name) == "prompt"
            && self.asks(row, send)
            && sub["admission"] != "none";
        if refused {
            self.call_person_required();
            self.log(format!(
                "{}: refused, person-required ({} origin)",
                self.key(row),
                origin.word()
            ));
        }
        refused
    }

    /// The session ends: each event still queued is journaled, unheard (D6).
    pub(super) fn journal_unheard_events_linked(&mut self) {
        while let Some(raised) = self.extensions.events.queued.pop_front() {
            let row = &self.plan.module_events[raised.row];
            let key = format!(
                "{}.{}",
                self.plan.str(row.extension),
                self.plan.str(row.declared)
            );
            self.log(format!("{key}: unheard at the session's end"));
        }
    }

    /// `state.extensions`'s queued events, by extension.
    pub(super) fn queued_events(&self) -> Vec<(String, Json)> {
        (self.extensions.events.queued.iter())
            .map(|r| {
                let row = &self.plan.module_events[r.row];
                (
                    self.plan.str(row.extension).to_owned(),
                    serde_json::json!({
                        "event": self.plan.str(row.declared),
                        "args": r.args,
                        "origin": r.origin.word(),
                    }),
                )
            })
            .collect()
    }
}
