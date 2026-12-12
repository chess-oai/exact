//! Private `RouterContext` verb dispatch, location sanitization and external
//! admission, and shape helpers.

use super::{
    change, invalid, DataSource, LaunchedEntry, Reads, RouterChange, RouterContext, Routing, Runner,
};
use crate::RunnerError;
use exact_kernel::SortedSet;
use exact_plan::{Plan, Stdlib, TypeKind, TypesId, Value};
use exact_route::{Destination, Entry, Router, Traversal};

impl RouterContext {
    /// The top's route pattern (`/post/:id`), its bound parameters in table
    /// order (navigation metrics group by both), and its chain's addresses.
    pub(super) fn route_facts(
        &self,
        top: &Entry,
    ) -> (String, Vec<(String, String)>, Vec<Destination>) {
        let pattern = self
            .table
            .routes
            .iter()
            .find(|route| route.name == top.name)
            .map(|route| route.pattern.clone())
            .unwrap_or_default();
        let params = self
            .table
            .param_names()
            .into_iter()
            .filter_map(|n| {
                top.params
                    .get(n)
                    .filter(|v| !v.is_empty())
                    .map(|v| (n.to_string(), v.clone()))
            })
            .collect();
        (pattern, params, self.table.chain(&top.url))
    }

    pub(super) fn entry(&self, value: &Value) -> Option<Entry> {
        let v = record(value)?;
        if v.len() != 6 {
            return None;
        }
        let params = record(&v[4])?;
        if params.len() != self.param_names.len() {
            return None;
        }
        Some(Entry {
            id: integer(&v[0])?,
            name: v[1].as_str()?.into(),
            url: v[2].as_str()?.into(),
            tab: v[3].as_str()?.into(),
            params: self
                .param_names
                .iter()
                .zip(params)
                .map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
                .collect::<Option<_>>()?,
            fragment: v[5].as_str()?.into(),
        })
    }

    pub(super) fn entry_value(&self, e: &Entry) -> Value {
        Value::record(vec![
            Value::Number(e.id as f64),
            Value::str(&e.name),
            Value::str(&e.url),
            Value::str(&e.tab),
            Value::record(
                self.param_names
                    .iter()
                    .map(|n| Value::str(e.params.get(n).map_or("", String::as_str)))
                    .collect(),
            ),
            Value::str(&e.fragment),
        ])
    }

    pub(super) fn value(&self, r: &Router) -> Value {
        Value::record(vec![
            Value::str(&r.tab),
            Value::list(
                r.tabs
                    .iter()
                    .map(|t| {
                        Value::record(vec![
                            Value::str(&t.name),
                            Value::list(t.stack.iter().map(|e| self.entry_value(e)).collect()),
                        ])
                    })
                    .collect(),
            ),
            Value::Number(r.next as f64),
        ])
    }

    /// Whether a carried router's tabs are the table's: every declared tab
    /// in order, or, launched rooted, some of them in order.
    pub(super) fn carries_tabs(&self, old: &Router) -> bool {
        let declared = self.table.tab_names();
        let carried = old.tabs.iter().map(|t| t.name.as_str());
        if !self.rooted {
            return carried.eq(declared);
        }
        let mut rest = declared.into_iter();
        !old.tabs.is_empty() && carried.into_iter().all(|name| rest.any(|d| d == name))
    }

    pub(super) fn refuse_once(&self, intent: &str, message: &str) {
        // @ref LLP 1035.001 D6 / LLP 1038 D4 — settlement may retry a read;
        // each distinct refused intent is journaled once in this commit.
        let line = format!("router {intent} refused: {message}");
        let mut lines = self.refusals.borrow_mut();
        if !lines.contains(&line) {
            lines.push(line);
        }
    }

    /// Track visits whose path changed while covered (`replace` then `push`),
    /// clearing them once shown on top or removed from the router.
    pub(super) fn note_unshown(&mut self, before: Option<&Router>, change: &RouterChange) {
        for id in &change.removed {
            self.unshown.remove(id);
        }
        self.unshown.remove(&change.top);
        let Some((shown, after_url)) = &change.previous else {
            return;
        };
        if *shown == change.top {
            return;
        }
        if let Some(prev) = before.and_then(exact_route::top) {
            if prev.id == *shown
                && prev.url.split(['?', '#']).next() != after_url.split(['?', '#']).next()
            {
                self.unshown.insert(*shown);
            }
        }
    }

    /// Strips any `_exact_share` parameter unless it matches the single token
    /// currently admitted by a cold launch or warm inbox claim (LLP 1133.024 D3).
    pub(super) fn sanitize_location(&self, location: &str) -> String {
        let admitted = self.admitting_share_token.borrow();
        crate::share_in::sanitize_share_id_param(location, |token| {
            admitted.as_deref() == Some(token)
        })
    }

    /// Finds the visit id in `router` carrying `_exact_share == token`, preferring
    /// the selected top entry if present, otherwise the highest visit id.
    pub(super) fn find_share_visit(router: &Router, token: &str) -> Option<u64> {
        if let Some(top) = exact_route::top(router) {
            if exact_route::search_param(top, crate::share_in::SHARE_ID_PARAM) == token {
                return Some(top.id);
            }
        }
        router
            .tabs
            .iter()
            .flat_map(|t| &t.stack)
            .filter(|e| exact_route::search_param(e, crate::share_in::SHARE_ID_PARAM) == token)
            .map(|e| e.id)
            .max()
    }

    /// Removes any share visit, UUID binding, and file token whose visit is no longer
    /// reachable in `router` (e.g. after an incompatible route-table reload drops the route).
    pub(super) fn prune_unreachable_shares(&self, router: &Router) {
        let reachable = |token: &str, bound_id: u64| {
            router.tabs.iter().flat_map(|t| &t.stack).any(|e| {
                e.id == bound_id
                    && exact_route::search_param(e, crate::share_in::SHARE_ID_PARAM) == token
            })
        };
        let stale: Vec<String> = self
            .share_visits
            .borrow()
            .iter()
            .filter(|(tok, id)| !reachable(tok, **id))
            .map(|(tok, _)| tok.clone())
            .collect();
        for tok in stale {
            self.share_visits.borrow_mut().remove(&tok);
            if let Some(uuid) = self.share_ids.borrow_mut().remove(&tok) {
                if let Some(ftoks) = self.share_file_tokens.borrow_mut().remove(&uuid) {
                    let mut shared = self.shared.borrow_mut();
                    for ft in ftoks {
                        shared.remove(&ft);
                    }
                }
            }
        }
    }

    /// Whether `uuid` is still bound to a launch token whose visit exists in the committed router.
    pub(super) fn has_live_share_uuid_ctx(&self, uuid: &str) -> bool {
        let tokens: Vec<String> = self
            .share_ids
            .borrow()
            .iter()
            .filter_map(|(tok, u)| (u == uuid).then_some(tok.clone()))
            .collect();
        tokens
            .iter()
            .any(|tok| super::Routing::has_share_visit(self, tok))
    }

    /// Build the route table from `plan`, including external-entry policy (LLP 1038 D2/D8).
    pub(super) fn table_from_plan(plan: &Plan) -> exact_route::Table {
        let map_ext = |e: exact_plan::ExternalPolicy| match e {
            exact_plan::ExternalPolicy::Link => exact_route::ExternalPolicy::Link,
            exact_plan::ExternalPolicy::None => exact_route::ExternalPolicy::None,
        };
        exact_route::Table {
            routes: plan
                .routes
                .iter()
                .map(|r| exact_route::Route {
                    name: plan.str(r.name).into(),
                    pattern: plan.str(r.pattern).into(),
                    parent: r.parent.map(|p| p.0 as usize),
                    tab: r.tab,
                    notfound: r.notfound,
                    external: map_ext(r.external),
                    external_fallback: r.external_fallback.map(|p| p.0 as usize),
                })
                .collect(),
            external: if plan.routes_external == "none" {
                exact_route::ExternalPolicy::None
            } else {
                exact_route::ExternalPolicy::Link
            },
            external_fallback: plan.routes_external_fallback.map(|p| p.0 as usize),
        }
    }

    /// [`Routing::admitted_external`]: the canonical location an external
    /// entry at `location` keeps.
    pub(super) fn admitted_external_loc(&self, location: &str) -> Option<String> {
        let url = exact_route::canonical(&self.sanitize_location(location));
        self.opens_external(&url).then_some(url)
    }

    /// Whether an external entry at the canonical `url` keeps it
    /// (`RouterChange::external`): the table's `external=` policy admits it,
    /// neither redirected nor refused (LLP 1038 D8).
    pub(super) fn opens_external(&self, url: &str) -> bool {
        matches!(
            self.table.check_external(url),
            exact_route::ExternalEntry::Admit
        )
    }

    /// Resolve an external entry against the table's `external=` policy (LLP 1038 D8).
    /// Journals any refusal or redirect once.
    pub(super) fn resolve_external_loc(
        &self,
        intent: &str,
        location: &str,
    ) -> Result<String, String> {
        let loc = self.sanitize_location(location);
        match self.table.check_external(&loc) {
            exact_route::ExternalEntry::Admit => Ok(loc),
            exact_route::ExternalEntry::Redirect { route, fallback } => {
                let url = exact_route::canonical(&loc);
                let why = match route {
                    Some(name) => format!(
                        "route `{name}` does not accept external entry ({url}); opening {fallback}"
                    ),
                    None => format!("no route accepts external entry ({url}); opening {fallback}"),
                };
                self.refuse_once(intent, &why);
                Ok(fallback)
            }
            exact_route::ExternalEntry::Refuse { route } => {
                let url = exact_route::canonical(&loc);
                let why = match route {
                    Some(name) => {
                        format!("route `{name}` does not accept external entry ({url})")
                    }
                    None => format!("no route accepts external entry ({url})"),
                };
                self.refuse_once(intent, &why);
                Err(why)
            }
        }
    }

    /// The launch location, after the visits a reloaded web page's Back returns
    /// to, one per line, oldest first (host/web/wasm/boot.js `launchVisits`; the
    /// JS target's `launch`, host/web-js/router.js). Those that still match are
    /// beneath it, as `go` to each in turn leaves them, so the browser's Back
    /// pops to the visit beneath (#527). A rooted launch and a refused one keep
    /// the location alone.
    pub(super) fn launch(&self, launch: &str) -> Result<Router, RunnerError> {
        self.launched.borrow_mut().clear();
        let mut visits: Vec<String> = launch
            .split('\n')
            .map(|v| self.sanitize_location(v))
            .collect();
        let mut location = visits.pop().unwrap_or_default();
        let start = if self.rooted {
            Router::launch_rooted
        } else {
            Router::launch
        };
        // @ref LLP 1038 D8 (expo/exact#2250) — external cold launches pass through
        // the route table's `external=` policy; normal icon/`start_url` launches and
        // declared share claims do not.
        if crate::time::launch_external() && self.admitting_share_token.borrow().is_none() {
            match self.resolve_external_loc("external launch", &location) {
                Ok(target) => {
                    if target != location {
                        visits.clear();
                        location = target;
                    }
                }
                Err(_) => {
                    let (r, refusal) = start(&self.table, "/");
                    if let Some(reason) = refusal {
                        return Err(invalid(reason.message));
                    }
                    return Ok(r);
                }
            }
        }
        let (r, refusal) = start(&self.table, &location);
        if refusal.is_none() && !self.rooted && !visits.is_empty() {
            let mut replayed: Option<Router> = None;
            let mut entries = Vec::with_capacity(visits.len());
            for v in visits {
                if Router::launch(&self.table, &v).1.is_some() {
                    entries.push(None);
                    continue;
                }
                let next = match replayed {
                    Some(cur) => exact_route::follow(&self.table, cur, &v).0,
                    None => Router::launch(&self.table, &v).0,
                };
                let stack = exact_route::stack(&next);
                let top = stack.last().expect("replayed launch stack has a top");
                let frag = exact_route::fragment_of(&v);
                let url = if frag.is_empty() {
                    top.url.clone()
                } else {
                    format!("{}#{frag}", top.url)
                };
                let beneath = &stack[..stack.len() - 1];
                entries.push(Some(LaunchedEntry {
                    id: top.id,
                    url,
                    tab: next.tab.clone(),
                    beneath: beneath.iter().map(|e| e.id).collect(),
                    under: beneath.iter().map(|e| e.url.clone()).collect(),
                }));
                replayed = Some(next);
            }
            if let Some(cur) = replayed {
                *self.launched.borrow_mut() = entries;
                return Ok(exact_route::follow(&self.table, cur, &location).0);
            }
        }
        match refusal {
            None => Ok(r),
            Some(reason) => {
                self.refuse_once("launch", &reason.message);
                let (r, refusal) = start(&self.table, "/");
                if let Some(reason) = refusal {
                    return Err(invalid(reason.message));
                }
                Ok(r)
            }
        }
    }

    pub(super) fn build_change(&self, value: &Value) -> Result<Option<RouterChange>, RunnerError> {
        // A committed value was validated, so it holds no NaN: the same
        // object is an equal one.
        if self
            .committed
            .as_ref()
            .is_some_and(|c| crate::compare::same(c, value) || c == value)
        {
            return Ok(None);
        }
        // A value the reads hold was validated (or built valid) when read.
        let read = self
            .reads
            .borrow()
            .as_ref()
            .filter(|reads| crate::compare::same(&reads.value, value))
            .map(|reads| reads.router.clone());
        let r = match read {
            Some(r) => r,
            None => self
                .router(value)
                .ok_or_else(|| invalid("invalid router value"))?,
        };
        let top = exact_route::top(&r).ok_or_else(|| invalid("router has no top"))?;
        let ids: SortedSet<_> = r.tabs.iter().flat_map(|t| &t.stack).map(|e| e.id).collect();
        let committed = self.committed.as_ref().and_then(|v| self.router(v));
        let shown = committed.as_ref().and_then(exact_route::top).map(|e| e.id);
        let before: Vec<Entry> = committed
            .into_iter()
            .flat_map(|r| r.tabs)
            .flat_map(|t| t.stack)
            .collect();
        // @ref LLP 1153 D5, D5.1 — a new visit with a fragment, a fragment
        // that changed, a navigation to the top's fragment, or the top at
        // another path (a new page in the same visit) scrolls; a visit
        // returned to, or given only a new query, keeps its place.
        let scroll = self.activates(value, top)
            || self.unshown.contains(&top.id)
            || match before.iter().find(|e| e.id == top.id) {
                Some(old) => {
                    old.fragment != top.fragment
                        || old.url.split('?').next() != top.url.split('?').next()
                }
                None => !top.fragment.is_empty(),
            };
        let removed = before
            .iter()
            .filter(|e| !ids.contains(&e.id))
            .map(|e| e.id)
            .collect();
        let (pattern, params, chain) = self.route_facts(top);
        let launched = if self.committed.is_none() {
            self.launched.borrow().clone()
        } else {
            Vec::new()
        };
        Ok(Some(RouterChange {
            top: top.id,
            url: top.url.clone(),
            external: self.opens_external(&top.url),
            fragment: top.fragment.clone(),
            scroll,
            activation: 0,
            removed,
            visits: r
                .tabs
                .iter()
                .flat_map(|t| &t.stack)
                .map(|e| (e.id, e.url.clone()))
                .collect(),
            roots: change::roots(&r),
            previous: change::previous(&r, shown),
            tab: r.tab.clone(),
            chain,
            pattern,
            params,
            due: false,
            traversed: self.traversed(value),
            delivery: None,
            launched,
        }))
    }

    pub(super) fn relaunch_external(&self, value: &Value, location: &str) -> Option<Value> {
        let loc = self
            .resolve_external_loc("external launch", location)
            .ok()?;
        let empty = Router {
            next: self.router(value)?.next,
            ..Router::default()
        };
        let launch = if self.rooted {
            exact_route::root
        } else {
            exact_route::open
        };
        match launch(&self.table, empty, &loc) {
            (r, None) => Some(self.value(&r)),
            (_, Some(refusal)) => {
                self.refuse_once("launch", &refusal.message);
                None
            }
        }
    }

    pub(super) fn call_verb(
        &self,
        plan: &Plan,
        f: Stdlib,
        args: &[Value],
        traversal: Option<&Traversal>,
    ) -> Option<Value> {
        let first = args.first()?;
        if f == Stdlib::Fragment {
            if !first.conforms(plan, self.entry_ty) {
                return None;
            }
            return Some(Value::str(&self.entry(first)?.fragment));
        }
        if f == Stdlib::SearchParam {
            if !first.conforms(plan, self.entry_ty) {
                return None;
            }
            return Some(Value::str(&exact_route::search_param(
                &self.entry(first)?,
                args.get(1)?.as_str()?,
            )));
        }
        if f == Stdlib::SharedFiles {
            if !first.conforms(plan, self.entry_ty) {
                return None;
            }
            let name = args.get(1)?.as_str()?;
            let token = exact_route::search_param(&self.entry(first)?, name);
            return Some(match self.shared.borrow().get(&token) {
                Some(files) => files.clone(),
                None => {
                    if !token.is_empty() {
                        self.refuse_once(
                            "sharedFiles",
                            &format!("no share under `{name}` this launch"),
                        );
                    }
                    crate::share_in::SharedFiles::default().value()
                }
            });
        }
        if f == Stdlib::ShareId {
            if !first.conforms(plan, self.entry_ty) {
                return None;
            }
            let entry = self.entry(first)?;
            let token = exact_route::search_param(&entry, crate::share_in::SHARE_ID_PARAM);
            let admitted_now =
                self.admitting_share_token.borrow().as_deref() == Some(token.as_str());
            let bound = self.share_visits.borrow().get(&token).copied() == Some(entry.id);
            if !admitted_now && !bound {
                return Some(Value::str(""));
            }
            return Some(Value::str(
                self.share_ids
                    .borrow()
                    .get(&token)
                    .map_or("", String::as_str),
            ));
        }
        let mut reads = self.reads.borrow_mut();
        let reads = match &mut *reads {
            Some(reads) if crate::compare::same(&reads.value, first) => reads,
            slot => {
                if !first.conforms(plan, self.router_ty) {
                    return None;
                }
                let router = match self.decoded.take() {
                    Some((held, router)) if crate::compare::same(&held, first) => router,
                    _ => self.router(first)?,
                };
                if let Some(old) = slot.take() {
                    *self.decoded.borrow_mut() = Some((old.value, old.router));
                }
                slot.insert(Reads {
                    value: first.clone(),
                    router,
                    stack: None,
                    top: None,
                })
            }
        };
        let arg = || args.get(1)?.as_str();
        match f {
            Stdlib::Stack => {
                return Some(
                    reads
                        .stack
                        .get_or_insert_with(|| {
                            Value::list(
                                exact_route::stack(&reads.router)
                                    .iter()
                                    .map(|e| self.entry_value(e))
                                    .collect(),
                            )
                        })
                        .clone(),
                )
            }
            Stdlib::Top => {
                if reads.top.is_none() {
                    reads.top = Some(self.entry_value(exact_route::top(&reads.router)?));
                }
                return reads.top.clone();
            }
            Stdlib::Depth => return Some(Value::Number(exact_route::depth(&reads.router) as f64)),
            Stdlib::Params => {
                return Some(Value::list(
                    exact_route::params(&reads.router, arg()?)
                        .into_iter()
                        .map(Value::str)
                        .collect(),
                ))
            }
            _ => {}
        }
        let raw_arg = arg();
        let sanitized = match f {
            Stdlib::Open | Stdlib::Push | Stdlib::Replace | Stdlib::Go => {
                Some(self.sanitize_location(raw_arg?))
            }
            _ => None,
        };
        // @ref LLP 1038 §3, a traversal's `go` — the Back or Forward the
        // action answers returns to its entry's visit by id (`open` too, when
        // a `navigate` handler opens declared chains on links and deep links)
        let traversed = traversal
            .filter(|_| matches!(f, Stdlib::Go | Stdlib::Open))
            .and_then(|t| {
                exact_route::traverse(&self.table, &reads.router, t, sanitized.as_deref()?)
            });
        let answers_traversal = f == Stdlib::Go
            && traversal.is_some_and(|t| {
                sanitized
                    .as_deref()
                    .is_some_and(|loc| t.answers(&reads.router, loc))
            });
        let r = reads.router.clone();
        let (after, refusal, traversed) = match (f, traversed) {
            (_, Some((after, traversed))) => (after, None, Some(traversed)),
            (Stdlib::Open, _) => verb(exact_route::open(&self.table, r, sanitized.as_deref()?)),
            (Stdlib::Push, _) => verb(exact_route::push(&self.table, r, sanitized.as_deref()?)),
            (Stdlib::Replace, _) => {
                verb(exact_route::replace(&self.table, r, sanitized.as_deref()?))
            }
            (Stdlib::Back, _) => verb(exact_route::back(&self.table, r)),
            (Stdlib::Select, _) => verb(exact_route::select(&self.table, r, raw_arg?)),
            (Stdlib::Go, _) if self.web && !answers_traversal => {
                verb(exact_route::follow(&self.table, r, sanitized.as_deref()?))
            }
            (Stdlib::Go, _) => verb(exact_route::go(&self.table, r, sanitized.as_deref()?)),
            _ => return None,
        };
        if let Some(reason) = refusal {
            self.refuse_once(f.name(), &reason.message);
            return Some(first.clone());
        }
        let value = self.value(&after);
        if let Some(traversed) = traversed {
            let traversal = (value.clone(), traversed);
            self.traversals.borrow_mut().push(traversal);
        }
        if f != Stdlib::Back
            && f != Stdlib::Select
            && !exact_route::fragment_of(sanitized.as_deref().unwrap_or_default()).is_empty()
        {
            if let Some(top) = exact_route::top(&after) {
                let navigation = (value.clone(), top.id, top.fragment.clone());
                self.navigations.borrow_mut().push(navigation);
            }
        }
        // Record pure `go(r, location)` results (including those evaluated in
        // derives before a commit finishes or before a handler runs) so native
        // Back overrides recognize inline and derived `go` identically.
        if f == Stdlib::Go {
            if let Some(loc) = raw_arg {
                let mut returns = self.go_returns.borrow_mut();
                let already = returns
                    .iter()
                    .any(|(_, returned, l)| l == loc && crate::compare::same(returned, &value));
                if !already {
                    if returns.len() >= 128 {
                        returns.remove(0);
                    }
                    returns.push((first.clone(), value.clone(), loc.to_owned()));
                }
            }
        }
        Some(value)
    }

    /// Whether the router was assigned `value`, a navigation to `top` by a
    /// location with its fragment, in the commit being made.
    pub(super) fn activates(&self, value: &Value, top: &Entry) -> bool {
        (self.navigations.borrow().iter()).any(|(v, id, fragment)| {
            crate::compare::same(v, value) && *id == top.id && *fragment == top.fragment
        })
    }
}

/// A verb's answer and its refusal, with no traversal's receipt.
fn verb(
    (r, refusal): (Router, Option<exact_route::Refusal>),
) -> (
    Router,
    Option<exact_route::Refusal>,
    Option<exact_route::Traversed>,
) {
    (r, refusal, None)
}

pub(super) fn shape(
    plan: &Plan,
    ty: TypesId,
    name: &str,
    names: &[&str],
) -> Result<Vec<TypesId>, RunnerError> {
    let row = plan.type_(ty);
    if row.kind != TypeKind::Record
        || plan.str(row.name) != name
        || row.fields.len as usize != names.len()
    {
        return Err(invalid(format!("expected {name} shape")));
    }
    row.fields
        .iter()
        .zip(names)
        .map(|(f, name)| {
            let field = plan.field(f);
            if plan.str(field.name) != *name {
                return Err(invalid(format!("expected {name} field in declared order")));
            }
            Ok(field.ty)
        })
        .collect()
}

pub(super) fn primitive(plan: &Plan, ty: TypesId, kind: TypeKind) -> Result<(), RunnerError> {
    if plan.type_(ty).kind == kind {
        Ok(())
    } else {
        Err(invalid(format!("expected {} field", kind.name())))
    }
}

pub(super) fn element(plan: &Plan, ty: TypesId) -> Result<TypesId, RunnerError> {
    primitive(plan, ty, TypeKind::List)?;
    plan.type_(ty)
        .elem
        .ok_or_else(|| invalid("list needs an element type"))
}

pub(super) fn record(v: &Value) -> Option<&[Value]> {
    let Value::Record(v) = v else { return None };
    Some(v)
}

pub(super) fn list(v: &Value) -> Option<&[Value]> {
    let Value::List(v) = v else { return None };
    Some(v)
}

pub(super) fn integer(v: &Value) -> Option<u64> {
    let n = v.as_number()?;
    (n.fract() == 0.0 && (0.0..=9_007_199_254_740_991.0).contains(&n)).then_some(n as u64)
}

/// Whether a launch at `location` lands on a route, asked before boot so a
/// command line refuses a location before anything starts (LLP 1101.003
/// D3): a declared pattern matches it, or the table declares `notfound`.
/// A plan with no router has one location, `/`, with any query.
pub fn launch_matches(plan: &Plan, location: &str) -> Result<bool, RunnerError> {
    match RouterContext::from_plan(plan)? {
        Some(router) => {
            Ok(router.matches_pattern(location) || router.table.routes.iter().any(|r| r.notfound))
        }
        None => Ok(exact_route::canonical(location).split(['?', '#']).next() == Some("/")),
    }
}

impl<D: DataSource> Runner<D> {
    /// The canonical location an external entry at `location` (a push's tap)
    /// opens, when the route table's `external=` policy admits it unchanged
    /// (`RouterChange::external`); `None` when the table redirects or refuses
    /// it, and without a router. Where the entry then goes, a navigation
    /// root's `navigate` or a route, is the host's (LLP 1133.004 §9 P5).
    /// Journals nothing.
    pub fn admitted_external(&self, location: &str) -> Option<String> {
        self.router.as_deref()?.admitted_external(location)
    }
}
