//! @ref LLP 1038 D2–D5, D7, D9 — the plan/value boundary of the router.
//!
//! Chunk (c)'s compiler declares these positional records, in this exact order:
//! Router { tab: string, tabs: Tab[], next: number },
//! Tab { name: string, stack: Entry[] },
//! Entry { id: number, name: string, url: string, tab: string, params: Params, fragment: string },
//! Params { one string field per distinct :name, in first-declaration order }.
//! The header slot's type leads to every shape; global type-row order is immaterial.
//! The compiler checks the route table; its types are checked once at boot.
//! No host interprets slots.

use super::{Carried, CommitReceipt, DataSource, Event, Runner, RunnerError};
use exact_kernel::{SortedSet, ViewId};
use exact_plan::{EventKind, Plan, SlotsId, Stdlib, TypeKind, TypesId, Value};
use exact_route::{Router, Tab, Table};
use router_context::{element, integer, list, primitive, record, shape};
use std::cell::RefCell;

#[path = "router_back.rs"]
mod back;
pub use back::TabBackTarget;
#[path = "router_change.rs"]
mod change;
#[path = "router_launch.rs"]
mod launch;
pub use change::{InputCommit, LaunchedEntry, RouterChange};

/// Share bindings as `(token, visit_id)`, `(token, uuid)`, and `(uuid, file_tokens)` lists.
pub type ShareIdState = (
    Vec<(String, u64)>,
    Vec<(String, String)>,
    Vec<(String, Vec<String>)>,
);

/// The router seam (LLP 1047 D4): what the runner and its VM ask of a plan's
/// router. [`RouterContext`] is the one implementation, built by
/// [`routing`]; a host that links no router passes none, and a plan that
/// declares routes is refused before it boots (LLP 1047 D6).
pub trait Routing {
    /// The root slot the router value lives in.
    fn slot(&self) -> SlotsId;
    /// A router verb or read the VM calls; `None` on a type mismatch.
    /// `traversal`: the Back or Forward the calling action answers, which a
    /// `go` to its destination returns to by id (LLP 1038 §3).
    fn call(
        &self,
        plan: &Plan,
        f: Stdlib,
        args: &[Value],
        traversal: Option<&exact_route::Traversal>,
    ) -> Option<Value>;
    /// Journal a refused intent once per commit.
    fn refuse(&self, intent: &str, message: &str);
    /// The router value a boot starts from: the carried router when the
    /// table still fits it, else a launch at `launch`.
    fn initial(&self, carried: Option<&Router>, launch: &str) -> Result<Value, RunnerError>;
    /// Whether a launch at `location` opens a declared route, not only
    /// `notfound` (LLP 1038 D5, the app's own launch location).
    fn launches(&self, location: &str) -> bool;
    /// Note that the app's `launch=` named where this boot opens.
    fn name_launch(&mut self);
    /// Whether it did (LLP 1038 D5).
    fn launch_named(&self) -> bool;
    /// `value` as a router, when it is a valid one.
    fn read(&self, value: &Value) -> Option<Router>;
    /// Return to an earlier visit in the selected stack, only from its current top.
    fn back_to(&self, value: &Value, source: u64, destination: u64) -> Option<Value>;
    /// Android's cached start-destination Back target for the committed router revision.
    fn tab_back_target(&self) -> Option<&TabBackTarget>;
    /// Arm native Back commit resolution for one `navigate` action body.
    fn begin_back_override(&mut self, location: &str, selection: Value);
    /// Resolve an accepted native Back router assignment and clear pending state.
    fn take_back_override(&mut self, written: Option<&Value>) -> Option<Value>;
    /// `location`'s screen as the only visit ([`exact_route::root`]); `None`
    /// when no route matches it.
    fn root(&self, value: &Value, location: &str) -> Option<Value>;
    /// What a launch at `location` makes, its visit ids continuing from
    /// `value`'s; `None` when no route matches it.
    fn relaunch(&self, value: &Value, location: &str) -> Option<Value>;
    /// What changed since the last commit, for the host (LLP 1038 D7).
    fn change(&self, value: &Value) -> Result<Option<RouterChange>, RunnerError>;
    /// Remember `value` as committed, and keep `change` for the host;
    /// `due`: work that fell due made the commit; `delivery`: the Back or
    /// Forward delivery whose input made it.
    fn commit(
        &mut self,
        value: Value,
        change: Option<RouterChange>,
        due: bool,
        delivery: Option<u64>,
    );
    /// Refusals journaled since the last take.
    fn take_refusals(&self) -> Vec<String>;
    /// The oldest pending change, once.
    fn take_change(&mut self) -> Option<RouterChange>;
    /// The number of committed router assignments that returned a new value, an equal one included: a handler that
    /// leaves the router as it was counts none.
    fn revision(&self) -> u64;
    /// The visit opened as the top, or moved to another location, with that
    /// location, once: the latest commit since the last take that changed the
    /// router decides, read against the router committed before it in every
    /// tab, retained visits included.
    fn take_opened(&mut self) -> Option<(u64, String)>;
    /// The location a native host's Forward goes to, the nearest of the
    /// visits Back left (`history.rs`; LLP 1115.000 D5.5).
    fn ahead(&self) -> Option<&str>;
    /// Mark the current delivery as native Forward, even if its `go` pops visits.
    fn set_forward(&mut self, forward: bool);
    /// Whether `location` names a declared route pattern (LLP 1038 §7).
    fn matches_pattern(&self, location: &str) -> bool;
    /// Resolve an external entry against the route table's `external=` policy
    /// (LLP 1038 D8): `Ok(target)` to open (possibly redirected to a declared
    /// fallback) or `Err(reason)` when refused without a fallback.
    fn resolve_external(&self, location: &str) -> Result<String, String>;
    /// The canonical location an external entry at `location` keeps
    /// (`RouterChange::external`); `None` when the table redirects or
    /// refuses it. Journals nothing.
    fn admitted_external(&self, location: &str) -> Option<String>;
    /// Whether the table declares one location: a single route besides
    /// `notfound`, which is then the root `/` (`Table::check`).
    fn one_location(&self) -> bool;
    /// Set or clear `sharedFiles` for `token` (LLP 1133.024 D3); `Some(prev)` if changed.
    fn share(&self, token: &str, files: Option<Value>) -> Option<Option<Value>>;
    /// Opens admission of one minted `_exact_share` launch token for the single
    /// claim navigation about to run; non-claim navigations always strip it.
    fn begin_share_claim(&self, token: &str);
    /// Closes admission of `token`, binds it to the committed visit carrying it,
    /// and returns whether the committed router retained such a visit.
    fn finish_share_claim(&self, token: &str) -> bool;
    /// Whether the committed router still retains the visit bound to `token`.
    fn has_share_visit(&self, token: &str) -> bool;
    /// Whether `uuid` is still bound to a launch token whose visit exists in the committed router.
    fn has_live_share_uuid(&self, uuid: &str) -> bool;
    /// Removes a staged `_exact_share` launch token and any binding (rollback on failed navigation).
    fn unregister_share_id_token(&self, token: &str);
    /// Binds `token -> uuid` once attachments have landed (`pending == 0`) and records
    /// `file_tokens` belonging to `uuid` so acknowledgement revokes both together.
    fn bind_share_id(&self, token: &str, uuid: &str, file_tokens: &[String]) -> bool;
    /// Rolls back a `bind_share_id` on commit failure.
    fn unbind_share_id(&self, token: &str, uuid: &str);
    /// Revokes the launch token and associated file tokens for `uuid`; returns true if anything changed.
    fn revoke_share_id(&self, uuid: &str) -> bool;
    /// This launch's claims (D3), drawn from `seed` the first time.
    fn claims(&self, seed: f64) -> std::cell::RefMut<'_, crate::share_in::Claims>;
    /// Snapshot share tokens and claim counters across a carried reload.
    fn share_state(&self) -> (Vec<(String, Value)>, Option<crate::share_in::Claims>);
    /// Restore share tokens and claim counters from a carried reload.
    fn restore_share_state(
        &self,
        shared: Vec<(String, Value)>,
        claims: Option<crate::share_in::Claims>,
    );
    /// Snapshot bound `(token, visit_id)`, `(token, uuid)`, and `(uuid, file_tokens)` across a reload.
    fn share_id_state(&self) -> ShareIdState;
    /// Restore bound `(token, visit_id)`, `(token, uuid)`, and `(uuid, file_tokens)` from a reload.
    fn restore_share_id_state(
        &self,
        visits: Vec<(String, u64)>,
        ids: Vec<(String, String)>,
        file_tokens: Vec<(String, Vec<String>)>,
    );
    /// Whether a committed change asked for a scroll to its top's fragment
    /// that no host has been told to make yet (LLP 1153 D5).
    fn fragment_due(&self) -> bool;
    /// That visit's id, fragment and activation, once.
    fn take_fragment(&mut self) -> Option<(u64, String, u64)>;
    /// Whether a verb in the commit being made navigated, by a location
    /// with a fragment, to the visit it left on top.
    fn activated(&self) -> bool;
    /// What a traversal's `go` did when it returned `value` in the commit
    /// being made: the receipt for its delivery (LLP 1038 D7).
    fn traversed(&self, value: &Value) -> Option<exact_route::Traversed>;
    /// A refused commit's navigation goes with it.
    fn forget_activation(&self);
    /// Whether this runner boots on a web host (`BootPlatform::host`), where
    /// ordinary `go` follows without popping to a visit beneath (LLP 1115.000 D4.3).
    fn set_web(&mut self, web: bool);
}

/// The plan's router, if it declares one (LLP 1038 D2): what a host that
/// links the router passes as `RunnerLinks.router`.
pub fn routing(plan: &Plan) -> Result<Option<Box<dyn Routing>>, RunnerError> {
    Ok(RouterContext::from_plan(plan)?.map(|r| Box::new(r) as Box<dyn Routing>))
}

pub use router_context::launch_matches;

/// The checked table and shape metadata shared by the runner's VM evaluations.
/// Constructed by boot from the plan; no additional declaration authority.
pub struct RouterContext {
    slot: SlotsId,
    router_ty: TypesId,
    entry_ty: TypesId,
    param_names: Vec<String>,
    first_tab: Option<usize>,
    table: Table,
    committed: Option<Value>,
    revision: u64,
    tab_back_target: Option<TabBackTarget>,
    /// The changes no host has taken yet, oldest first: the commits a Back
    /// or Forward's delivery made stay apart from others (`delivery`).
    pending: std::collections::VecDeque<RouterChange>,
    /// What [`Routing::take_opened`] gives
    opened: Option<(u64, String)>,
    /// What [`Routing::launch_named`] gives
    named: bool,
    /// The visit, fragment and activation a host scrolls to once the
    /// content settles.
    fragment: Option<(u64, String, u64)>,
    pub(super) unshown: SortedSet<u64>,
    /// The activations made so far.
    activations: u64,
    /// The locations of the visits Back left, the nearest last: where a
    /// native host's Forward goes (`history.rs`).
    ahead: Vec<String>,
    forward: bool,
    back_override: Option<back::BackOverride>,
    /// Recent pure `go(source, location)` results for the committed router
    /// (from derives as well as action bodies) so native Back overrides match
    /// inline and derived `go` expressions identically without affecting
    /// declining writes (`nav = nav`) or `select`.
    go_returns: RefCell<Vec<(Value, Value, String)>>,
    /// What each `open`, `push`, `replace` or `go` to a location with a
    /// fragment returned in the commit being made, with the visit and
    /// fragment it left on top: an explicit navigation, which scrolls even
    /// to a fragment the visit already shows, where a return by `back` or
    /// `select` does not. It counts only when the router is assigned that
    /// very value (`compare::same`), never for a value merely computed
    /// (LLP 1153 D5; LLP 1038's verbs stay pure).
    navigations: RefCell<Vec<(Value, u64, String)>>,
    /// What each traversal's `go` returned in the commit being made, with
    /// what it did: the host's receipt for that delivery, when the router is
    /// assigned that very value (LLP 1038 D7).
    traversals: RefCell<Vec<(Value, exact_route::Traversed)>>,
    refusals: RefCell<Vec<String>>,
    /// The last router value a call read, checked and converted once, with
    /// the reads made of it: a binding that calls `stack(nav)` or `top(nav)`
    /// on an unchanged router gets the same object back, not a rebuilt one.
    reads: RefCell<Option<Reads>>,
    /// A second value checked and converted: the one `reads` last replaced,
    /// or the last one `read` was asked for. A verb's read of another router
    /// (`top(push(nav, url))`) replaces `reads`, while the hosts read the
    /// committed value after every commit.
    decoded: RefCell<Option<(Value, Router)>>,
    /// Each share token set this launch and its `SharedFiles` record.
    shared: RefCell<std::collections::BTreeMap<String, Value>>,
    /// Single `_exact_share` token currently admitted during a cold launch or warm claim dispatch.
    admitting_share_token: RefCell<Option<String>>,
    /// Cold-boot `_exact_share` token waiting for `initial()` to admit and bind to the launch visit.
    launch_share_id_token: RefCell<Option<String>>,
    /// Visit identity bound to each minted `_exact_share` launch token (`token -> entry.id`).
    share_visits: RefCell<std::collections::BTreeMap<String, u64>>,
    /// Bound acknowledged inbox shares: `_exact_share` token -> canonical lowercase UUID.
    share_ids: RefCell<std::collections::BTreeMap<String, String>>,
    /// File member tokens associated with each acknowledged share UUID, for revocation on ack.
    share_file_tokens: RefCell<std::collections::BTreeMap<String, Vec<String>>>,
    /// The counters this launch's shares draw tokens and names from.
    claims: RefCell<Option<crate::share_in::Claims>>,
    /// The launch was rooted (LLP 1030.004 D2): a launch or relaunch opens
    /// the location's screen alone, and only the tabs selected are retained.
    rooted: bool,
    /// Earlier browser entries replayed by the initial launch, published once
    /// on the boot [`RouterChange`] and cleared on commit (LLP 1038 D7).
    pub(super) launched: RefCell<Vec<Option<LaunchedEntry>>>,
    pub(super) web: bool,
}

/// One router value, validated, and what has been read of it.
struct Reads {
    value: Value,
    router: Router,
    stack: Option<Value>,
    top: Option<Value>,
}

/// Each tab's root visit, in tab order (`RouterChange::roots`).
fn invalid(message: impl Into<String>) -> RunnerError {
    RunnerError::Router(message.into())
}

impl RouterContext {
    pub(super) fn from_plan(plan: &Plan) -> Result<Option<Self>, RunnerError> {
        let Some(slot) = plan.router else {
            return Ok(None);
        };
        let table = Self::table_from_plan(plan);
        // The compiler checked this table (`exact_route::Table::check`, in
        // `contract/types`) before it wrote the plan, as it checked the rest.
        let router_ty = plan.slot(slot).ty;
        let fields = shape(plan, router_ty, "Router", &["tab", "tabs", "next"])?;
        primitive(plan, fields[0], TypeKind::String)?;
        primitive(plan, fields[2], TypeKind::Number)?;
        let tab_ty = element(plan, fields[1])?;
        let fields = shape(plan, tab_ty, "Tab", &["name", "stack"])?;
        primitive(plan, fields[0], TypeKind::String)?;
        let entry_ty = element(plan, fields[1])?;
        let fields = shape(
            plan,
            entry_ty,
            "Entry",
            &["id", "name", "url", "tab", "params", "fragment"],
        )?;
        primitive(plan, fields[0], TypeKind::Number)?;
        for field in fields[1..4].iter().chain(&fields[5..]) {
            primitive(plan, *field, TypeKind::String)?;
        }
        let names = table.param_names();
        let params = shape(plan, fields[4], "Params", &names)?;
        for ty in params {
            primitive(plan, ty, TypeKind::String)?;
        }
        let param_names = names.into_iter().map(str::to_owned).collect();
        Ok(Some(Self {
            slot,
            router_ty,
            entry_ty,
            param_names,
            first_tab: table.routes.iter().position(|route| route.tab),
            table,
            committed: None,
            revision: 0,
            tab_back_target: None,
            pending: std::collections::VecDeque::new(),
            opened: None,
            named: false,
            fragment: None,
            unshown: SortedSet::new(),
            activations: 0,
            ahead: Vec::new(),
            forward: false,
            back_override: None,
            go_returns: RefCell::new(Vec::new()),
            navigations: RefCell::new(Vec::new()),
            traversals: RefCell::new(Vec::new()),
            refusals: RefCell::new(Vec::new()),
            reads: RefCell::new(None),
            decoded: RefCell::new(None),
            // A cold share's tokens arrive with the boot's other facts.
            shared: RefCell::new(
                crate::time::launch_shared()
                    .into_iter()
                    .map(|(token, files)| (token, files.value()))
                    .collect(),
            ),
            admitting_share_token: RefCell::new(None),
            launch_share_id_token: RefCell::new(
                crate::time::launch_share_id_tokens().into_iter().next(),
            ),
            share_visits: RefCell::new(std::collections::BTreeMap::new()),
            share_ids: RefCell::new(crate::time::launch_share_ids().into_iter().collect()),
            share_file_tokens: RefCell::new(std::collections::BTreeMap::new()),
            claims: RefCell::new(crate::time::launch_claims()),
            rooted: crate::time::launch_rooted(),
            launched: RefCell::new(Vec::new()),
            web: false,
        }))
    }

    fn router(&self, value: &Value) -> Option<Router> {
        #[cfg(test)]
        tests::DECODES.set(tests::DECODES.get() + 1);
        let v = record(value)?;
        if v.len() != 3 {
            return None;
        }
        let tabs = list(&v[1])?
            .iter()
            .map(|tab| {
                let t = record(tab)?;
                if t.len() != 2 {
                    return None;
                }
                Some(Tab {
                    name: t[0].as_str()?.into(),
                    stack: list(&t[1])?
                        .iter()
                        .map(|entry| self.entry(entry))
                        .collect::<Option<_>>()?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let r = Router {
            tab: v[0].as_str()?.into(),
            tabs,
            next: integer(&v[2])?,
        };
        // A shape-correct forged value must preserve identities, a total top,
        // and the canonical URL/name/params round trip for every retained entry.
        let mut ids = SortedSet::new();
        let mut tabs = SortedSet::new();
        if exact_route::top(&r).is_none()
            || r.tabs.iter().any(|t| {
                !tabs.insert(&t.name)
                    || t.stack.is_empty()
                    || t.stack.iter().any(|e| {
                        e.tab != t.name
                            || e.id >= r.next
                            || !ids.insert(e.id)
                            || exact_route::canonical(&e.url) != e.url
                            || self
                                .table
                                .matches(&e.url)
                                .is_none_or(|m| m.name != e.name || m.params != e.params)
                    })
            })
        {
            return None;
        }
        Some(r)
    }
}

impl Routing for RouterContext {
    fn slot(&self) -> SlotsId {
        self.slot
    }

    fn share(&self, token: &str, files: Option<Value>) -> Option<Option<Value>> {
        let mut s = self.shared.borrow_mut();
        if s.get(token) == files.as_ref() {
            return None;
        }
        Some(match files {
            Some(v) => s.insert(token.into(), v),
            None => s.remove(token),
        })
    }

    fn begin_share_claim(&self, token: &str) {
        *self.admitting_share_token.borrow_mut() = Some(token.into());
    }

    fn finish_share_claim(&self, token: &str) -> bool {
        if self.admitting_share_token.borrow().as_deref() == Some(token) {
            *self.admitting_share_token.borrow_mut() = None;
        }
        let visit_id = self
            .committed
            .as_ref()
            .and_then(|v| self.router(v))
            .and_then(|r| Self::find_share_visit(&r, token));
        match visit_id {
            Some(id) => {
                self.share_visits.borrow_mut().insert(token.into(), id);
                true
            }
            None => {
                self.share_visits.borrow_mut().remove(token);
                if let Some(uuid) = self.share_ids.borrow_mut().remove(token) {
                    self.share_file_tokens.borrow_mut().remove(&uuid);
                }
                false
            }
        }
    }

    fn has_share_visit(&self, token: &str) -> bool {
        let Some(bound_id) = self.share_visits.borrow().get(token).copied() else {
            return false;
        };
        let Some(r) = self.committed.as_ref().and_then(|v| self.router(v)) else {
            return false;
        };
        r.tabs.iter().flat_map(|t| &t.stack).any(|e| {
            e.id == bound_id
                && exact_route::search_param(e, crate::share_in::SHARE_ID_PARAM) == token
        })
    }

    fn has_live_share_uuid(&self, uuid: &str) -> bool {
        self.has_live_share_uuid_ctx(uuid)
    }

    fn unregister_share_id_token(&self, token: &str) {
        if self.admitting_share_token.borrow().as_deref() == Some(token) {
            *self.admitting_share_token.borrow_mut() = None;
        }
        self.share_visits.borrow_mut().remove(token);
        if let Some(uuid) = self.share_ids.borrow_mut().remove(token) {
            self.share_file_tokens.borrow_mut().remove(&uuid);
        }
    }

    fn bind_share_id(&self, token: &str, uuid: &str, file_tokens: &[String]) -> bool {
        if !file_tokens.is_empty() {
            let mut map = self.share_file_tokens.borrow_mut();
            let entry = map.entry(uuid.into()).or_default();
            for ft in file_tokens {
                if !entry.contains(ft) {
                    entry.push(ft.clone());
                }
            }
        }
        let mut ids = self.share_ids.borrow_mut();
        if ids.get(token).map(String::as_str) == Some(uuid) {
            return false;
        }
        ids.insert(token.into(), uuid.into());
        true
    }

    fn unbind_share_id(&self, token: &str, uuid: &str) {
        let mut ids = self.share_ids.borrow_mut();
        if ids.get(token).map(String::as_str) == Some(uuid) {
            ids.remove(token);
        }
    }

    fn revoke_share_id(&self, uuid: &str) -> bool {
        let mut changed = false;
        let matching: Vec<String> = self
            .share_ids
            .borrow()
            .iter()
            .filter_map(|(k, v)| (v == uuid).then_some(k.clone()))
            .collect();
        if !matching.is_empty() {
            let mut ids = self.share_ids.borrow_mut();
            let mut visits = self.share_visits.borrow_mut();
            for token in matching {
                ids.remove(&token);
                visits.remove(&token);
                changed = true;
            }
        }
        if let Some(file_tokens) = self.share_file_tokens.borrow_mut().remove(uuid) {
            let mut shared = self.shared.borrow_mut();
            for token in file_tokens {
                if shared.remove(&token).is_some() {
                    changed = true;
                }
            }
        }
        changed
    }

    fn claims(&self, seed: f64) -> std::cell::RefMut<'_, crate::share_in::Claims> {
        std::cell::RefMut::map(self.claims.borrow_mut(), |c| {
            c.get_or_insert_with(|| crate::share_in::Claims::new(seed))
        })
    }

    fn share_state(&self) -> (Vec<(String, Value)>, Option<crate::share_in::Claims>) {
        (
            self.shared
                .borrow()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            self.claims.borrow().clone(),
        )
    }

    fn restore_share_state(
        &self,
        shared: Vec<(String, Value)>,
        claims: Option<crate::share_in::Claims>,
    ) {
        let mut s = self.shared.borrow_mut();
        for (k, v) in shared {
            s.insert(k, v);
        }
        if let Some(c) = claims {
            *self.claims.borrow_mut() = Some(c);
        }
    }

    fn share_id_state(&self) -> ShareIdState {
        (
            self.share_visits
                .borrow()
                .iter()
                .map(|(k, v)| (k.clone(), *v))
                .collect(),
            self.share_ids
                .borrow()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            self.share_file_tokens
                .borrow()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        )
    }

    fn restore_share_id_state(
        &self,
        visits: Vec<(String, u64)>,
        ids: Vec<(String, String)>,
        file_tokens: Vec<(String, Vec<String>)>,
    ) {
        let mut v = self.share_visits.borrow_mut();
        for (token, visit_id) in visits {
            v.insert(token, visit_id);
        }
        let mut m = self.share_ids.borrow_mut();
        for (token, uuid) in ids {
            m.insert(token, uuid);
        }
        let mut f = self.share_file_tokens.borrow_mut();
        for (uuid, list) in file_tokens {
            let entry = f.entry(uuid).or_default();
            for ft in list {
                if !entry.contains(&ft) {
                    entry.push(ft);
                }
            }
        }
    }

    fn call(
        &self,
        plan: &Plan,
        f: Stdlib,
        args: &[Value],
        traversal: Option<&exact_route::Traversal>,
    ) -> Option<Value> {
        self.call_verb(plan, f, args, traversal)
    }

    fn refuse(&self, intent: &str, message: &str) {
        self.refuse_once(intent, message);
    }

    fn initial(&self, carried: Option<&Router>, launch: &str) -> Result<Value, RunnerError> {
        let cold_token = self.launch_share_id_token.borrow_mut().take();
        let launch_with_cold = |loc: &str| -> Result<Router, RunnerError> {
            if let Some(ref token) = cold_token {
                *self.admitting_share_token.borrow_mut() = Some(token.clone());
            }
            let result = self.launch(loc);
            *self.admitting_share_token.borrow_mut() = None;
            if let (Ok(ref r), Some(ref token)) = (&result, &cold_token) {
                if let Some(id) = Self::find_share_visit(r, token) {
                    self.share_visits.borrow_mut().insert(token.clone(), id);
                }
            }
            result
        };
        let (r, was_carried) =
            match carried {
                Some(old)
                    if self.carries_tabs(old)
                        && old.tabs.iter().flat_map(|t| &t.stack).all(|e| {
                            self.table.matches(&e.url).is_some_and(|m| m.name == e.name)
                        }) =>
                {
                    // Params may have been reordered/renamed by a table edit.
                    let mut kept = old.clone();
                    for e in kept.tabs.iter_mut().flat_map(|t| &mut t.stack) {
                        let visits = self.share_visits.borrow();
                        let sanitized = exact_route::canonical(
                            &crate::share_in::sanitize_share_id_param(&e.url, |token| {
                                visits.get(token).copied() == Some(e.id)
                            }),
                        );
                        drop(visits);
                        if sanitized != e.url {
                            e.url = sanitized;
                        }
                        e.params = self.table.matches(&e.url).expect("checked").params;
                    }
                    (kept, true)
                }
                Some(old) => {
                    let top = exact_route::top(old);
                    let carried_tok = top.and_then(|e| {
                        let t = exact_route::search_param(e, crate::share_in::SHARE_ID_PARAM);
                        (!t.is_empty() && self.share_visits.borrow().get(&t).copied() == Some(e.id))
                            .then_some(t)
                    });
                    if let Some(ref t) = carried_tok {
                        *self.admitting_share_token.borrow_mut() = Some(t.clone());
                    }
                    let res = launch_with_cold(top.map_or(launch, |e| &e.url));
                    *self.admitting_share_token.borrow_mut() = None;
                    let r = res?;
                    if let Some(t) = carried_tok {
                        if let Some(id) = Self::find_share_visit(&r, &t) {
                            self.share_visits.borrow_mut().insert(t, id);
                        }
                    }
                    (r, false)
                }
                None => (launch_with_cold(launch)?, false),
            };
        let value = self.value(&r);
        // Launched from the table, it is valid by construction; carried across
        // a reload, it is checked against the table it meets.
        let router = if was_carried {
            self.router(&value)
                .ok_or_else(|| invalid("invalid router value at boot"))?
        } else {
            r
        };
        if carried.is_some() {
            self.prune_unreachable_shares(&router);
        }
        // The view reads it at once, and the first commit publishes it: both
        // are served from what was just built.
        *self.reads.borrow_mut() = Some(Reads {
            value: value.clone(),
            router,
            stack: None,
            top: None,
        });
        Ok(value)
    }

    fn launches(&self, location: &str) -> bool {
        !location.contains(['\n', '\r']) && self.table.matches_pattern(location).is_some()
    }

    fn name_launch(&mut self) {
        self.named = true;
    }

    fn launch_named(&self) -> bool {
        self.named
    }

    fn read(&self, value: &Value) -> Option<Router> {
        if let Some(reads) = self.reads.borrow().as_ref() {
            if crate::compare::same(&reads.value, value) {
                return Some(reads.router.clone());
            }
        }
        if let Some((held, router)) = self.decoded.borrow().as_ref() {
            if crate::compare::same(held, value) {
                return Some(router.clone());
            }
        }
        let router = self.router(value)?;
        *self.decoded.borrow_mut() = Some((value.clone(), router.clone()));
        Some(router)
    }

    fn tab_back_target(&self) -> Option<&TabBackTarget> {
        self.tab_back_target.as_ref()
    }

    fn begin_back_override(&mut self, location: &str, selection: Value) {
        debug_assert!(self.back_override.is_none());
        self.back_override = Some(back::BackOverride {
            location: location.to_owned(),
            selection,
        });
    }

    fn take_back_override(&mut self, written: Option<&Value>) -> Option<Value> {
        let back = self.back_override.take()?;
        let written = written?;
        let committed = self.committed.as_ref()?;
        let returns = self.go_returns.borrow();
        returns
            .iter()
            .any(|(source, returned, loc)| {
                loc == &back.location
                    && crate::compare::equivalent(committed, source)
                    && crate::compare::same(returned, written)
            })
            .then_some(back.selection)
    }

    fn back_to(&self, value: &Value, source: u64, destination: u64) -> Option<Value> {
        let mut router = self.router(value)?;
        let tab = router.tabs.iter_mut().find(|tab| tab.name == router.tab)?;
        if tab.stack.last()?.id != source {
            return None;
        }
        let at = tab.stack.iter().position(|entry| entry.id == destination)?;
        if at + 1 == tab.stack.len() {
            return None;
        }
        tab.stack.truncate(at + 1);
        Some(self.value(&router))
    }

    fn root(&self, value: &Value, location: &str) -> Option<Value> {
        let loc = self.sanitize_location(location);
        match exact_route::root(&self.table, self.router(value)?, &loc) {
            (r, None) => Some(self.value(&r)),
            (_, Some(refusal)) => {
                self.refuse_once("root", &refusal.message);
                None
            }
        }
    }

    fn relaunch(&self, value: &Value, location: &str) -> Option<Value> {
        self.relaunch_external(value, location)
    }

    fn resolve_external(&self, location: &str) -> Result<String, String> {
        self.resolve_external_loc("external", location)
    }

    fn admitted_external(&self, location: &str) -> Option<String> {
        self.admitted_external_loc(location)
    }

    fn change(&self, value: &Value) -> Result<Option<RouterChange>, RunnerError> {
        self.build_change(value)
    }

    fn commit(
        &mut self,
        value: Value,
        change: Option<RouterChange>,
        due: bool,
        delivery: Option<u64>,
    ) {
        // A fresh but equal value can still consume Forward or activate a
        // fragment. Only the already committed object needs no work.
        if change.is_none()
            && self.navigations.borrow().is_empty()
            && self.traversals.borrow().is_empty()
            && self
                .committed
                .as_ref()
                .is_some_and(|old| crate::compare::same(old, &value))
        {
            self.forward = false;
            return;
        }
        // A navigation to the fragment the top already shows changes no
        // value, and scrolls again, as a browser's link to it does: it is
        // published as a change of its own, so a host arms it as any other.
        // A traversal to the visit shown is one too: the history settles it
        // by its receipt (LLP 1038 D7).
        let change = change.or_else(|| {
            let r = self.router(&value)?;
            let top = exact_route::top(&r)?;
            let (pattern, params, chain) = self.route_facts(top);
            let (scroll, traversed) = (self.activates(&value, top), self.traversed(&value));
            (scroll || traversed.is_some()).then(|| RouterChange {
                top: top.id,
                url: top.url.clone(),
                external: self.opens_external(&top.url),
                fragment: top.fragment.clone(),
                scroll,
                activation: 0,
                removed: Vec::new(),
                visits: (r.tabs.iter().flat_map(|t| &t.stack))
                    .map(|e| (e.id, e.url.clone()))
                    .collect(),
                roots: change::roots(&r),
                previous: None,
                tab: r.tab.clone(),
                chain,
                pattern,
                params,
                due: false,
                traversed,
                delivery: None,
                launched: Vec::new(),
            })
        });
        self.navigations.borrow_mut().clear();
        self.traversals.borrow_mut().clear();
        self.launched.borrow_mut().clear();
        self.go_returns
            .borrow_mut()
            .retain(|(source, _, _)| crate::compare::equivalent(source, &value));
        let revised = self
            .committed
            .as_ref()
            .is_none_or(|old| !crate::compare::same(old, &value));
        let after = self.read(&value);
        if revised {
            self.revision += 1;
            self.tab_back_target =
                self.first_tab
                    .zip(after.as_ref())
                    .and_then(|(index, router)| {
                        back::tab_back_target(&self.table.routes[index], router)
                    });
        }
        if let Some(after) = after {
            let before = self.committed.as_ref().and_then(|v| self.read(v));
            // Record the top as opened, or moved, when the router committed
            // before this held no visit of its id at its location in any tab
            if let Some(change) = &change {
                let mut held = before.iter().flat_map(|r| &r.tabs).flat_map(|t| &t.stack);
                let opened = held
                    .find(|e| e.id == change.top)
                    .is_none_or(|old| old.url != change.url);
                self.opened = opened.then(|| (change.top, change.url.clone()));
                self.note_unshown(before.as_ref(), change);
            }
            // A successful verb returns a fresh value, even `go` to the
            // current location. An ignored handler leaves the same object.
            let forward = std::mem::take(&mut self.forward)
                && self
                    .committed
                    .as_ref()
                    .is_some_and(|old| !crate::compare::same(old, &value));
            super::history::step(before.as_ref(), &after, &mut self.ahead, forward);
            let mut reads = self.reads.borrow_mut();
            if !reads
                .as_ref()
                .is_some_and(|r| crate::compare::same(&r.value, &value))
            {
                *reads = Some(Reads {
                    value: value.clone(),
                    router: after,
                    stack: None,
                    top: None,
                });
            }
        }
        self.committed = Some(value);
        if let Some(mut change) = change {
            change.due = due;
            change.delivery = delivery;
            if let Some(pending) = self.pending.pop_back_if(|p| p.delivery == delivery) {
                // A clock seek may commit more than once before a host drains
                // effects. Keep every removed id and the latest selected top,
                // and its scroll while it shows the same fragment.
                let mut removed = pending.removed;
                for id in change.removed {
                    if !removed.contains(&id) {
                        removed.push(id);
                    }
                }
                change.removed = removed;
                // The visit shown before the first of them, where it stands now
                if let Some((id, _)) = pending.previous {
                    let r = self.committed.as_ref().and_then(|v| self.router(v));
                    change.previous = r.and_then(|r| change::previous(&r, Some(id)));
                }
                if change.launched.is_empty() && !pending.launched.is_empty() {
                    change.launched = pending.launched;
                }
                if !change.scroll
                    && pending.scroll
                    && pending.top == change.top
                    && pending.fragment == change.fragment
                {
                    change.scroll = true;
                    change.activation = pending.activation;
                }
            }
            if change.scroll && change.activation == 0 {
                self.activations += 1;
                change.activation = self.activations;
            }
            if change.scroll {
                self.fragment = Some((change.top, change.fragment.clone(), change.activation));
            } else if self
                .fragment
                .as_ref()
                .is_some_and(|(id, ..)| *id != change.top)
            {
                self.fragment = None;
            }
            self.pending.push_back(change);
        }
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    fn fragment_due(&self) -> bool {
        self.fragment.is_some()
    }

    fn take_fragment(&mut self) -> Option<(u64, String, u64)> {
        self.fragment.take()
    }

    fn activated(&self) -> bool {
        !self.navigations.borrow().is_empty()
    }

    fn traversed(&self, value: &Value) -> Option<exact_route::Traversed> {
        (self.traversals.borrow().iter())
            .find(|(v, _)| crate::compare::same(v, value))
            .map(|(_, traversed)| traversed.clone())
    }

    fn forget_activation(&self) {
        self.navigations.borrow_mut().clear();
        self.traversals.borrow_mut().clear();
    }

    fn set_web(&mut self, web: bool) {
        self.web = web;
    }

    fn take_refusals(&self) -> Vec<String> {
        std::mem::take(&mut *self.refusals.borrow_mut())
    }

    fn ahead(&self) -> Option<&str> {
        self.ahead.last().map(String::as_str)
    }

    fn set_forward(&mut self, forward: bool) {
        self.forward = forward;
    }

    fn take_change(&mut self) -> Option<RouterChange> {
        self.pending.pop_front()
    }

    fn take_opened(&mut self) -> Option<(u64, String)> {
        self.opened.take()
    }

    fn matches_pattern(&self, location: &str) -> bool {
        self.table.matches_pattern(location).is_some()
    }

    fn one_location(&self) -> bool {
        self.table.routes.iter().filter(|r| !r.notfound).count() == 1
    }
}

impl<D: DataSource> Runner<D> {
    /// The root slots of children used outside every region, initialized
    /// as the root instance first renders: after boot settlement, so an
    /// initializer may read derives and resources (LLP 1017 P4c). A carried
    /// value still wins, as for any root slot.
    pub(super) fn init_late_slots(&mut self, carried: Option<&Carried>) -> Result<(), RunnerError> {
        for i in 0..self.plan.slots.len() {
            if self.plan.slots[i].late {
                self.init_slot(i, carried)?;
            }
        }
        Ok(())
    }

    fn init_slot(&mut self, i: usize, carried: Option<&Carried>) -> Result<(), RunnerError> {
        let row = &self.plan.slots[i];
        let name = self.plan.str(row.name);
        let mut kept = carried
            .and_then(|c| c.slots.iter().find(|(n, _)| n == name))
            .map(|(_, v)| v.clone())
            .filter(|v| v.conforms(&self.plan, row.ty));
        // A persisted slot's initial value, which `forget` restores, is
        // evaluated once and carried while it fits (LLP 1018 D2).
        let initial = match row.is_persisted() {
            true => carried.and_then(|c| self.carried_value(i, &c.persist_initial)),
            false => kept.take(),
        };
        let evaluated = initial.is_none();
        let v = match initial {
            Some(v) => v,
            None => self
                .eval(row.init, &[], &[])
                .map_err(|e| e.evaluated(|| crate::RunnerError::state_initializer(name)))?,
        };
        if !v.conforms(&self.plan, row.ty) {
            return Err(RunnerError::slot_type(&self.plan, &v, row.ty, name));
        }
        if row.late && evaluated && self.data.rendering_document() {
            let facts = crate::instance::InitializerFacts::provenance(self, row.init, &[]);
            self.render_initializer_facts.insert(i, facts);
        }
        // A persisted slot takes the store's value over its initial one
        // (LLP 1116 D5); a carried value is this session's and wins.
        self.slots[i] = match row.is_persisted() {
            true => self.init_persisted(i, v, kept, carried),
            false => v,
        };
        Ok(())
    }

    pub(super) fn carry_router(&self) -> Option<(String, Router)> {
        let context = self.router.as_ref()?;
        let slot = context.slot();
        Some((
            self.plan.str(self.plan.slot(slot).name).into(),
            context.read(&self.slots[slot.0 as usize])?,
        ))
    }

    pub(super) fn router_change(&self) -> Result<Option<RouterChange>, RunnerError> {
        let Some(context) = &self.router else {
            return Ok(None);
        };
        context.change(&self.slots[context.slot().0 as usize])
    }

    pub(super) fn commit_router(&mut self, change: Option<RouterChange>) {
        if let Some(context) = &mut self.router {
            let value = self.slots[context.slot().0 as usize].clone();
            context.commit(value, change, self.clock.due, self.clock.delivery);
        }
        self.log_router_refusals();
    }

    pub(in crate::runner) fn fragment_ready(&self) -> bool {
        self.router.as_ref().is_some_and(|r| r.fragment_due())
            && self.data_source_ready()
            && !self.has_pending()
            && !self.commands.iter().any(|c| c.name == "scrollIntoView")
    }

    /// The host's scroll to the selected visit's fragment, as the command
    /// `scrollToFragment(visit, fragment, activation)`, once the content it
    /// waits for has arrived: the data source is ready and no request is in
    /// flight, a mutation's included and a held one not (`has_pending`; LLP
    /// 1153 D5, LLP 1113). The host finds the element in that visit's route
    /// and holds it in place while pictures load. An author's own
    /// `scrollIntoView` before then wins.
    pub(super) fn fragment_command(&mut self) {
        if !self.router.as_ref().is_some_and(|r| r.fragment_due()) {
            return;
        }
        let authored = self.commands.iter().any(|c| c.name == "scrollIntoView");
        if !authored && (!self.data_source_ready() || self.has_pending()) {
            return;
        }
        let Some((visit, fragment, activation)) =
            self.router.as_mut().and_then(|r| r.take_fragment())
        else {
            return;
        };
        if authored {
            self.log(format!(
                "fragment #{fragment}: the app's own scrollIntoView took its place"
            ));
            return;
        }
        let args = vec![
            Value::Number(visit as f64),
            Value::str(&fragment),
            Value::Number(activation as f64),
        ];
        let lineage = self.issued_with_lineage();
        let mut command = super::Command::own("scrollToFragment", args, lineage);
        command.batch = self.batch;
        self.commands.push(command);
    }

    /// A refused commit's navigation intent and speculative refusals go with it
    /// (LLP 1153 D5). When `log_path_refusals` is set (`Trap::PathParameter`),
    /// journal only the `router path refused:` entry that caused the trap.
    pub(super) fn conclude_router(&mut self, refused: bool, log_path_refusals: bool) {
        if !refused {
            return;
        }
        let refusals = if let Some(router) = self.router.as_deref() {
            router.forget_activation();
            router.take_refusals()
        } else {
            return;
        };
        if log_path_refusals {
            for line in refusals {
                if line.starts_with("router path refused:") {
                    self.log(line);
                }
            }
        }
    }

    pub(super) fn log_router_refusals(&mut self) {
        let lines = self
            .router
            .as_ref()
            .map(|r| r.take_refusals())
            .unwrap_or_default();
        for line in lines {
            self.log(line);
        }
    }

    /// Take the navigation change published by successful commits, including boot.
    /// @ref LLP 1038 D7 — drained beside commands; kernel receipts stay unchanged.
    /// Multiple commits before a take retain the latest top/url and every removed
    /// id in first-removal order. Unchanged or refused commits leave it alone.
    /// Returns `None` after a take until navigation changes again, or without a router.
    pub fn take_router_change(&mut self) -> Option<RouterChange> {
        self.router.as_mut()?.take_change()
    }

    /// The router's committed revision (`Routing::revision`).
    pub fn router_revision(&self) -> u64 {
        self.router.as_ref().map_or(0, |r| r.revision())
    }

    /// What [`Routing::take_opened`] gives, for an input's own commit (`run_held`)
    pub(super) fn take_router_opened(&mut self) -> Option<(u64, String)> {
        self.router.as_mut()?.take_opened()
    }

    /// Whether `location` names a pattern the plan's route table declares —
    /// never only its notfound fallback (LLP 1038 §7). `false` without a router.
    pub fn route_matches(&self, location: &str) -> bool {
        self.router
            .as_ref()
            .is_some_and(|r| r.matches_pattern(location))
    }

    /// Whether the router takes `location`, including its `notfound` fallback.
    /// `false` without a router.
    pub fn route_accepts(&self, location: &str) -> bool {
        self.router.is_some()
            && (self.route_matches(location) || self.plan.routes.iter().any(|r| r.notfound))
    }

    /// Resolve an external entry (universal link, custom scheme, push tap,
    /// shortcut, or agent URL open) against the route table's `external=`
    /// policy (LLP 1038 D8). Journals any refusal or redirect.
    pub fn resolve_external(&mut self, location: &str) -> Result<String, String> {
        let Some(context) = self.router.as_deref() else {
            return Ok(location.to_owned());
        };
        let result = context.resolve_external(location);
        self.log_router_refusals();
        result
    }

    /// Whether the route table declares one location besides `notfound`
    /// (which the compiler writes for most apps, LLP 1116.009 D2). A push of
    /// the location on top is no new visit (LLP 1038), so only a push of it
    /// with another query, or of a location nothing matches, puts a route
    /// above the root. `false` without a router. The Mac's toolbar shows no
    /// Back for such an app until one does (LLP 1115.000 D5.1).
    pub fn route_one_location(&self) -> bool {
        self.router.as_ref().is_some_and(|r| r.one_location())
    }

    /// The canonical location of a retained visit, or `None` when it is
    /// absent. Without its fragment: a `go` there returns to the visit as it
    /// was, where a fragment would scroll it again (LLP 1153 D5).
    pub fn visit_location(&self, id: u64) -> Option<String> {
        let (_, router) = self.carry_router()?;
        router
            .tabs
            .iter()
            .flat_map(|tab| &tab.stack)
            .find(|entry| entry.id == id)
            .map(|entry| entry.url.clone())
    }

    /// The name of the tab whose stack holds visit `id`, or `None` (no router, or no such visit).
    pub fn visit_tab(&self, id: u64) -> Option<String> {
        let (_, router) = self.carry_router()?;
        let mut tabs = router.tabs.into_iter();
        tabs.find(|tab| tab.stack.iter().any(|e| e.id == id))
            .map(|tab| tab.name)
    }

    /// The selected tab's name, or `None` (no router).
    pub fn selected_tab(&self) -> Option<String> {
        self.carry_router().map(|(_, router)| router.tab)
    }

    /// The location ahead of the selected top on native hosts (`None` with
    /// nothing ahead): the nearest location Back left on the selected
    /// stack, as a browser's session history keeps it. A native host
    /// delivers it with [`Runner::host_forward`] so the commit retains its
    /// direction even when `go` shortens the stack (LLP 1115.000 D5.5).
    pub fn location_ahead(&self) -> Option<String> {
        self.router.as_deref()?.ahead().map(String::from)
    }

    /// Deliver native Forward to the root's `navigate`, or the runner's
    /// own `go` when it has no handler. The direction belongs to this
    /// delivery alone, including when the handler refuses the commit.
    pub fn host_forward(&mut self, root: ViewId) -> Result<Option<CommitReceipt>, RunnerError> {
        let Some(location) = self.location_ahead() else {
            return Ok(None);
        };
        self.find(root).ok_or(RunnerError::UnknownView(root))?;
        self.router.as_mut().unwrap().set_forward(true);
        let result = if self.handlers_of(root).contains(&EventKind::Navigate) {
            self.dispatch(root, Event::Navigate(location)).map(Some)
        } else {
            self.host_navigate(&location, true, None)
        };
        self.router.as_mut().unwrap().set_forward(false);
        result
    }

    /// A link that targets this window from elsewhere at another location
    /// (LLP 1030.004 D2): the location's screen becomes the window's only
    /// visit, as a navigation of the whole document replaces it on the web,
    /// in one commit journaled as `host root`. The host has asked the page's
    /// `beforeunload` first. `None` (nothing done) without a router, or
    /// when no route matches `location`.
    pub fn host_root(&mut self, location: &str) -> Result<Option<CommitReceipt>, RunnerError> {
        let Some(context) = self.router.as_deref() else {
            return Ok(None);
        };
        let slot = context.slot().0 as usize;
        let next = context.root(&self.slots[slot], location);
        self.log_router_refusals();
        match next {
            Some(next) => self.host_commit(slot, next, "host root"),
            None => Ok(None),
        }
    }

    /// The launch location of an app that booted with nothing showing it
    /// (LLP 1133.017 D7: Android's boot for a wake), given by the first
    /// window to show it: the router becomes what a boot at `location`
    /// makes, every tab at its root and the location's chain on its own,
    /// with fresh visits, in one commit journaled as `host launch`. `None`
    /// (nothing done) without a router, or when no route matches `location`.
    pub fn host_launch(&mut self, location: &str) -> Result<Option<CommitReceipt>, RunnerError> {
        let Some(context) = self.router.as_deref() else {
            return Ok(None);
        };
        let slot = context.slot().0 as usize;
        let next = context.relaunch(&self.slots[slot], location);
        self.log_router_refusals();
        match next {
            Some(next) => self.host_commit(slot, next, "host launch"),
            None => Ok(None),
        }
    }

    /// The platform's own navigation to `location` under a navigation root
    /// with no `navigate` handler, such as a same-origin link to a declared
    /// route (LLP 1115.000 D4.3). Native Forward uses [`Runner::host_forward`].
    /// It is the router's `go`, written as one commit, as the app's
    /// `nav = go(nav, location)` would be — journaled as `host go`, refused
    /// like any commit. `None` (nothing done) without a router, or when
    /// `go` leaves the router as it is: no route matches `location`, or it
    /// is already the selected top. With the web's Back or Forward it
    /// answers (`traversal`), a `go` to the entry's location returns to the
    /// visit the entry holds, or makes it again where the entry recorded it
    /// (LLP 1038 §3, a traversal's `go`), and its change carries the receipt
    /// the history settles the traversal by; it commits a return to the
    /// visit already shown too, for that receipt.
    pub fn host_go(
        &mut self,
        location: &str,
        traversal: Option<&exact_route::Traversal>,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        self.host_navigate(location, false, traversal)
    }

    fn host_navigate(
        &mut self,
        location: &str,
        forward: bool,
        traversal: Option<&exact_route::Traversal>,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let Some(context) = self.router.as_deref() else {
            return Ok(None);
        };
        let slot = context.slot().0 as usize;
        let current = self.slots[slot].clone();
        let Some(router) = context.read(&current) else {
            return Ok(None);
        };
        let next = context
            .call(
                &self.plan,
                Stdlib::Go,
                &[current.clone(), Value::str(location)],
                traversal,
            )
            .filter(|next| {
                context.read(next).is_some_and(|r| r != router)
                    || context.activated()
                    || context.traversed(next).is_some()
                    // Forward must commit even when only its history changes.
                    || (forward && !crate::compare::same(&current, next))
            });
        self.log_router_refusals();
        match next {
            Some(next) => self.host_commit(slot, next, "host go"),
            None => Ok(None),
        }
    }

    /// One commit of the runner's own that writes the router `next`.
    /// The platform's own navigation is the person's act (LLP 1133.023 D7a).
    fn host_commit(
        &mut self,
        slot: usize,
        next: Value,
        what: &str,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        self.as_person(|r| r.host_commit_as(slot, next, what))
    }

    fn host_commit_as(
        &mut self,
        slot: usize,
        next: Value,
        what: &str,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let was_poisoned = self.poisoned;
        let checkpoint = self.checkpoint();
        let result = if self.poisoned {
            Err(RunnerError::Poisoned)
        } else {
            self.slots[slot] = next;
            self.router_change()
                .and_then(|_| self.settle(false))
                .and_then(|_| self.gate_step())
                .and_then(|_| self.update())
        };
        self.conclude(checkpoint, &result, was_poisoned);
        self.arm_then(result.is_ok());
        self.arm_next(result.is_ok());
        self.log_outcome(what, &result, was_poisoned);
        result.map(Some)
    }

    /// The evaluated arguments of a settled resource (the bake's cache key).
    /// @ref LLP 1038 D5 — written beside `resources.initial`.
    pub fn resource_args(&self, name: &str) -> Option<&[Value]> {
        let i = self
            .resource_rows()
            .position(|r| self.plan.str(r.name) == name)?;
        self.resources[i].state.as_ref().map(|r| r.args.as_slice())
    }

    /// Whether resource `name` shows a placeholder, not an answer (LLP
    /// 1054.000.002 D4): the bake compiles no value for it.
    pub fn resource_is_placeholder(&self, name: &str) -> bool {
        self.resource_rows()
            .position(|r| self.plan.str(r.name) == name)
            .and_then(|i| self.resources[i].state.as_ref())
            .is_some_and(|r| r.placeholder)
    }
}

#[path = "router_context.rs"]
mod router_context;

#[cfg(test)]
#[path = "../../tests/it/support/router.rs"]
mod test_fixture;

#[cfg(test)]
#[path = "router_tests.rs"]
mod tests;
