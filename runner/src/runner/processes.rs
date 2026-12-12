//! What the runner keeps for desktop processes (LLP 1133.007): the
//! admission of what data code asks of a child by the origin of the commit
//! that asks it (D13), and the clock a host's process work keeps under the
//! agent (§7).
use super::provenance::CallOrigin;
use super::{DataSource, Request, Runner, Target};
use crate::process::WorkClock;
use exact_plan::Value;
use serde_json::Value as Json;
use std::sync::Arc;

/// `@exact/child-process`'s declaration: the `origin` of each name in its
/// `data` list is held as a module name's is (`admit.rs`).
const DECLARATION: &str = include_str!("../../../packages/child-process/exact.json");

/// The runner's process state for this session.
#[derive(Default)]
pub(in crate::runner) struct Processes {
    /// The host's process work under the agent ([`Runner::set_work_clock`]).
    pub(super) clock: Option<Arc<dyn WorkClock>>,
    /// Each child stream's facts as its messages told them, by ticket.
    children: std::collections::BTreeMap<u64, ChildState>,
    /// Live child stream tickets mapped to their owning target (pruned against
    /// `self.pending` before settlement so live child rows activate individually,
    /// independently of retained diagnostics in `children`).
    live: std::collections::BTreeMap<u64, Target>,
    /// The arguments of each resource a tool, a wake or the device asked a
    /// child of: while it ran, or when its start was refused. Asked again
    /// with them, by any origin, the resource keeps what it has, or its
    /// start is refused (D13). A refused commit puts the list back.
    refused: Refused,
}

/// [`Processes`]'s refused arguments, by resource.
pub(in crate::runner) type Refused = Vec<(Target, Vec<Value>)>;

/// Rollback state for [`Processes`]: refused arguments, live child tickets,
/// and child stream records.
pub(in crate::runner) struct Saved {
    refused: Refused,
    live: std::collections::BTreeMap<u64, Target>,
    children: std::collections::BTreeMap<u64, ChildState>,
}

/// The refusal a host never sees: a program from any origin but the app's.
const PERSON_REQUIRED: &str =
    "person-required: only a person's input or the app's own code starts a program (LLP 1133.007 D13)";

/// What `state.streams` shows of a child process (LLP 1133.007 D2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChildState {
    /// The program as its grant line names it.
    pub program: String,
    /// What ran for it: `real`, or under the agent the drive's substitute.
    pub ran: String,
    /// The current incarnation's pid.
    pub pid: Option<u64>,
    /// The current incarnation, from 1.
    pub incarnation: u32,
    /// Restarts so far (D4).
    pub restarts: u32,
    /// Bytes read from its stdout and stderr.
    pub bytes_out: u64,
    /// Bytes the host accepted for its stdin.
    pub bytes_in: u64,
    /// Its last exit: the code, or the signal that ended it.
    pub exit: Option<(Option<i64>, Option<String>)>,
    /// Whether its last incarnation's pipes drained before `close`.
    pub drained: Option<bool>,
}

impl<D: DataSource> Runner<D> {
    pub(in crate::runner) fn has_work_clock(&self) -> bool {
        self.processes.clock.is_some()
    }

    /// Hand the host's process work its clock under the agent (LLP
    /// 1133.007 §7): each advance runs what is due on it, its next deadline
    /// is a due time `clock settle` reaches, and outcomes it owes keep a
    /// settle waiting. `None` (the default) leaves that work on the wall.
    pub fn set_work_clock(&mut self, clock: Option<Arc<dyn WorkClock>>) {
        if let Some(clock) = &clock {
            clock.advance(self.now_ms);
        }
        self.processes.clock = clock;
    }

    /// Why data code may not call `name` of `@exact/child-process` now
    /// ([`held`]): a name held to the app's origin is refused from any
    /// other (`person-required`, LLP 1133.007 D13). `asked` is the origin
    /// the calling request carries (`Reach`), else the commit's is read.
    pub(in crate::runner) fn admit_process(
        &self,
        name: &str,
        asked: Option<CallOrigin>,
    ) -> Result<(), String> {
        let Some(link) = self.links.grants else {
            return Err(format!(
                "{name}: this archive links no I/O, which runs programs"
            ));
        };
        let cause = self.cause();
        let (app, word) = match asked {
            Some(origin) => (origin == CallOrigin::App, origin.word()),
            None => (cause.origin() == CallOrigin::App, cause.origin().word()),
        };
        match (link.process)(name)? {
            true if !app => Err(format!(
                "person-required ({word} origin): {name} (LLP 1133.007 D13)"
            )),
            _ => Ok(()),
        }
    }

    /// The refusal of process request `request` by its kind and origin,
    /// said; a host never sees a refused one. A `spawn` is a two-way
    /// stream and nothing else is; a person-required refusal in a tool's
    /// call ends the call `person-required` (LLP 1111 D4a).
    pub(in crate::runner) fn process_refusal(&mut self, request: &Request) -> Option<&'static str> {
        if !request.is_process() {
            return None;
        }
        let (kind, _) = crate::process::summary(&request.body);
        let streams = request.stream && request.socket;
        let why = match crate::process::declared_name(&kind) {
            Some(_) if (kind == "spawn") != streams || request.stream != request.socket => {
                format!("{kind}: a spawn is a two-way stream and nothing else is")
            }
            Some(name) => self.admit_process(name, Some(request.reach.origin)).err()?,
            None => format!("{kind}: not a call @exact/child-process declares"),
        };
        self.log(format!("process refused, {why}"));
        Some(match why.starts_with("person-required") {
            true => {
                self.call_person_required();
                PERSON_REQUIRED
            }
            false => "process: a call @exact/child-process does not declare (LLP 1133.007 D12)",
        })
    }

    /// [`Self::process_refusal`] of `target`'s request asked at `args`: a
    /// resource asked again at arguments a tool, a wake or the device asked
    /// is refused from any origin, and a person-required refusal of a
    /// resource's ask keeps its arguments refused, until they change (D13).
    pub(in crate::runner) fn ask_refusal(
        &mut self,
        target: Target,
        args: &[Value],
        request: &Request,
    ) -> Option<&'static str> {
        if request.is_process() && self.args_refused(target, args) {
            let (kind, _) = crate::process::summary(&request.body);
            self.log(format!("process refused, person-required: {kind} at arguments a tool, a wake or the device asked (LLP 1133.007 D13)"));
            self.call_person_required();
            return Some(PERSON_REQUIRED);
        }
        let why = self.process_refusal(request)?;
        if why == PERSON_REQUIRED {
            self.refuse_args(target, args);
        }
        Some(why)
    }

    /// Whether resource `target` was refused at `args` (D13).
    fn args_refused(&self, target: Target, args: &[Value]) -> bool {
        let refused = &self.processes.refused;
        refused.iter().any(|(t, a)| *t == target && a == args)
    }

    /// Resource `target`'s arguments `args` stay refused, by any origin,
    /// until they change: the one set it keeps. A send is asked anew.
    fn refuse_args(&mut self, target: Target, args: &[Value]) {
        if let Target::Resource(_) = target {
            let refused = &mut self.processes.refused;
            refused.retain(|(t, _)| *t != target);
            refused.push((target, args.to_vec()));
        }
    }

    /// Prune live child tickets that have left `self.pending`, leaving
    /// diagnostics in `self.processes.children` intact.
    pub(in crate::runner) fn prune_live_children(&mut self) {
        if !self.processes.live.is_empty() {
            let pending = &self.pending;
            self.processes
                .live
                .retain(|t, _| pending.contains_ticket(*t));
        }
    }

    /// Resource rows that currently own a live child stream or refused child
    /// arguments and must be settled individually in sparse mode.
    pub(in crate::runner) fn active_process_resource_rows(
        &self,
    ) -> impl Iterator<Item = usize> + '_ {
        self.processes
            .live
            .values()
            .chain(self.processes.refused.iter().map(|(t, _)| t))
            .filter_map(|t| match *t {
                Target::Resource(r) => Some(r),
                Target::Mutation(_) | Target::Sent(..) => None,
            })
    }

    #[cfg(debug_assertions)]
    pub(in crate::runner) fn live_children_in_sync(&self) -> bool {
        let live = &self.processes.live;
        let children = &self.processes.children;
        let all_live_present = live.iter().all(|(&t, &target)| {
            children.contains_key(&t)
                && self
                    .pending
                    .iter_unchecked()
                    .any(|p| p.ticket == t && p.target == target)
        });
        let all_pending_tracked = self
            .pending
            .iter_unchecked()
            .filter(|p| children.contains_key(&p.ticket))
            .all(|p| live.get(&p.ticket) == Some(&p.target));
        all_live_present && all_pending_tracked
    }

    /// The refused arguments, live child tickets, and child stream records,
    /// for a commit's checkpoint.
    pub(in crate::runner) fn refused_saved(&self) -> Saved {
        Saved {
            refused: self.processes.refused.clone(),
            live: self.processes.live.clone(),
            children: self.processes.children.clone(),
        }
    }

    /// A refused commit's: the refused arguments, live child tickets, and child
    /// stream records as it found them.
    pub(in crate::runner) fn refused_restore(&mut self, saved: Saved) {
        self.processes.refused = saved.refused;
        self.processes.live = saved.live;
        self.processes.children = saved.children;
    }

    #[cfg(test)]
    pub(in crate::runner) fn set_refused(&mut self, refused: Refused) {
        self.processes.refused = refused;
    }

    /// Read-only check matching [`Self::keeps_resource`]: whether a refresh
    /// for resource `i` at `args` will keep its standing state and ticket.
    pub(in crate::runner) fn will_keep_resource(&self, i: usize, args: &[Value]) -> bool {
        if self.resources[i].state.is_none() {
            return false;
        }
        let target = Target::Resource(i);
        self.args_refused(target, args)
            || (self.child_of(target).is_some()
                && self.cause_for(target).origin() != CallOrigin::App)
    }

    /// Whether resource `i`, which settlement would ask again at `args`
    /// (`forced` for a refresh), keeps what it has instead (LLP 1133.007
    /// D13). A tool's, a wake's or the device's ask would let go of the
    /// child a person's input or the app's own code started, ending its
    /// group, whatever the new answer is: the child keeps running under its
    /// ticket, said, and a tool's call ends `person-required` (LLP 1111
    /// D4a). The arguments it asked stay refused, by any origin and after
    /// the child ends, until the arguments change ([`Self::forget_refused`]).
    pub(in crate::runner) fn keeps_resource(
        &mut self,
        i: usize,
        args: &[Value],
        forced: bool,
    ) -> bool {
        let target = Target::Resource(i);
        if self.args_refused(target, args) {
            return true;
        }
        let Some((running, asked)) = self.child_of(target) else {
            return false;
        };
        let cause = self.cause_for(target);
        let origin = cause.origin();
        if origin == CallOrigin::App {
            return false;
        }
        if asked != args {
            self.refuse_args(target, args);
        }
        self.call_person_required();
        let (resource, what) = (
            self.target_name(target),
            ["re-ask", "refresh"][usize::from(forced)],
        );
        self.log(format!(
            "process {running} ({resource}): kept running, its {what} refused, person-required ({} origin): letting it go would end its group (LLP 1133.007 D13)",
            origin.word()
        ));
        true
    }

    /// Settlement asks resource `i` at `args`: arguments refused earlier
    /// stay refused only while they are asked (D13).
    pub(in crate::runner) fn forget_refused(&mut self, i: usize, args: &[Value]) {
        let target = Target::Resource(i);
        (self.processes.refused).retain(|(t, a)| *t != target || a == args);
    }

    /// Resource `i`'s refused arguments, whatever they are, go: its row is
    /// a new member's.
    pub(in crate::runner) fn forget_refused_row(&mut self, i: usize) {
        let target = Target::Resource(i);
        (self.processes.refused).retain(|(t, _)| *t != target);
    }

    /// Whether `target`'s request in flight is a child this commit's origin
    /// may not let go (D13): a tool's, a wake's or the device's would end
    /// its group. Every path that lets a ticket go asks first; a kept child
    /// is said, and a tool's call ends `person-required`.
    pub(in crate::runner) fn holds_child(&mut self, target: Target) -> bool {
        let Some((running, _)) = self.child_of(target) else {
            return false;
        };
        let cause = self.cause_for(target);
        let origin = cause.origin();
        if origin == CallOrigin::App {
            return false;
        }
        self.call_person_required();
        let resource = self.target_name(target);
        self.log(format!(
            "process {running} ({resource}): kept running, person-required ({} origin): letting it go would end its group (LLP 1133.007 D13)",
            origin.word()
        ));
        true
    }

    /// `target`'s child stream in flight: its ticket and the arguments it
    /// was asked with.
    fn child_of(&self, target: Target) -> Option<(u64, Vec<Value>)> {
        let children = &self.processes.children;
        self.pending
            .for_target(target)
            .find(|p| children.contains_key(&p.ticket))
            .map(|p| (p.ticket, p.args.clone()))
    }

    /// When the host's process work is next due on the agent's clock.
    pub(in crate::runner) fn work_due(&self) -> Option<f64> {
        self.processes.clock.as_ref()?.due()
    }

    /// Whether that work has outcomes the runner has not taken.
    pub(in crate::runner) fn work_owed(&self) -> bool {
        (self.processes.clock.as_ref()).is_some_and(|clock| clock.owed())
    }

    /// The agent's clock reads `now_ms`: the host's process work due by
    /// then runs.
    pub(in crate::runner) fn advance_work(&self, now_ms: f64) {
        if let Some(clock) = &self.processes.clock {
            clock.advance(now_ms);
        }
    }

    /// A child stream asked for: its program, for `state.streams`.
    pub(in crate::runner) fn note_child(&mut self, ticket: u64, target: Target, request: &Request) {
        if !(request.is_process() && request.stream) {
            return;
        }
        let program = crate::process::summary(&request.body).1.unwrap_or_default();
        let pending = &self.pending;
        let children = &mut self.processes.children;
        children.retain(|t, _| pending.contains_ticket(*t));
        children.insert(
            ticket,
            ChildState {
                program,
                ..ChildState::default()
            },
        );
        self.processes
            .live
            .retain(|t, _| pending.contains_ticket(*t));
        self.processes.live.insert(ticket, target);
    }

    /// What one outcome of a child stream tells of it: its messages.
    pub(in crate::runner) fn note_child_outcome(&mut self, ticket: u64, outcome: &crate::Outcome) {
        let children = &mut self.processes.children;
        let (crate::Outcome::Message(message), Some(child)) = (outcome, children.get_mut(&ticket))
        else {
            return;
        };
        let data: serde_json::Value = serde_json::from_str(&message.data).unwrap_or_default();
        match message.event.as_str() {
            "spawn" => {
                child.pid = data["pid"].as_u64();
                child.incarnation = data["incarnation"].as_u64().unwrap_or(1) as u32;
                child.restarts = data["restarts"].as_u64().unwrap_or(0) as u32;
                child.ran = data["ran"].as_str().unwrap_or("real").to_string();
                child.exit = None;
                child.drained = None;
            }
            "stdout" | "stderr" => {
                let n = message.binary.as_ref().map_or(message.data.len(), Vec::len);
                child.bytes_out += n as u64;
            }
            "exit" => {
                child.exit = Some((
                    data["code"].as_i64(),
                    data["signal"].as_str().map(str::to_string),
                ));
            }
            "close" => child.drained = data["drained"].as_bool(),
            _ => {}
        }
    }

    /// Bytes a host accepted for a child's stdin.
    pub(in crate::runner) fn note_child_sent(&mut self, ticket: u64, bytes: u64) {
        if let Some(child) = self.processes.children.get_mut(&ticket) {
            child.bytes_in += bytes;
        }
    }

    /// What `state.streams` shows of the child stream `ticket`.
    pub(crate) fn child_state(&self, ticket: u64) -> Option<&ChildState> {
        self.processes.children.get(&ticket)
    }
}

/// Whether `name` of `@exact/child-process` is held to the app's origin
/// (LLP 1133.007 D13), or why it is refused from every origin: a name its
/// declaration does not list.
pub(crate) fn held(name: &str) -> Result<bool, String> {
    static NAMES: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    let declaration = NAMES.get_or_init(|| serde_json::from_str(DECLARATION).unwrap_or_default());
    let declared =
        (declaration["data"].as_array().into_iter().flatten()).find(|d| d["data"] == name);
    match declared {
        None => Err(format!("{name}: not a call @exact/child-process declares")),
        Some(d) => Ok(held_to_app(d, &serde_json::json!({}))),
    }
}

/// Whether a name declared `sub` holds a call giving `args` to the `app`
/// origin: `"origin": "app"`, or `{"whenAny": [options], "is": "app"}` when
/// the call gives one of them (LLP 1133.012 D12 item 5).
pub(in crate::runner) fn held_to_app(sub: &Json, args: &Json) -> bool {
    match &sub["origin"] {
        Json::Object(o) if o.contains_key("none") => false,
        Json::Object(o) => o
            .get("whenAny")
            .and_then(Json::as_array)
            .is_some_and(|any| {
                any.iter()
                    .any(|a| a.as_str().is_some_and(|a| given(args, a)))
            }),
        o => o == "app",
    }
}

/// Whether a call gave option `argument`: set and not `false`. The grant
/// key `"*"` is given by every call.
pub(in crate::runner) fn given(args: &Json, argument: &str) -> bool {
    argument == "*" || (!args[argument].is_null() && args[argument] != false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{ProcessOp, KINDS};

    #[test]
    fn every_kind_and_operation_is_a_declared_name_and_app_names_are_held() {
        let ops = [
            ProcessOp::Write {
                data: Vec::new(),
                drain: false,
            },
            ProcessOp::End,
            ProcessOp::Kill("SIGTERM".into()),
        ];
        let names: Vec<&str> = (KINDS.iter().map(|(_, n)| *n))
            .chain(ops.iter().map(ProcessOp::declared))
            .collect();
        for name in &names {
            assert!(held(name).is_ok(), "{name} is declared");
        }
        let declaration: serde_json::Value = serde_json::from_str(DECLARATION).unwrap();
        for d in declaration["data"].as_array().unwrap() {
            let name = d["data"].as_str().unwrap();
            // `processStatus` is a fact the binding answers; it asks the host nothing.
            assert!(
                names.contains(&name) || name == "processStatus",
                "{name} reaches the runner"
            );
            assert_eq!(
                held(name),
                Ok(held_to_app(d, &serde_json::json!({}))),
                "{name}"
            );
        }
        assert!(held("shell").is_err(), "an undeclared kind");
    }
}
