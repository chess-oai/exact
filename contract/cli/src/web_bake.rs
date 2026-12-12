//! The web JS build's partial bake (expo/exact#3608): run a fresh data-source
//! session for each static client route and supported locale on `Platform::Web`,
//! retain launch answers by row and evaluated arguments, defer ambiguous rows
//! whose same arguments yield different values across launches, propagate
//! ambient taint across evaluated arguments and per-key store reads/writes, and
//! refuse any Rust-owned `else source()` row that cannot answer
//! deterministically at build.

mod analysis;

use analysis::{
    any_resource_reads_router, any_rust_gate_or_each_uses_transcendental,
    any_rust_resource_has_device_input, resource_arg_deps,
};
use exact_plan::builder::PlanBuilder;
use exact_plan::{Plan, RenderPolicy, ResourcesId, Value};
use exact_runner::{
    Answer, DataError, DataSource, InFlight, OwnedLaunch, RunnerError, Store, Target,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

const ANSWERS_MAGIC: &[u8; 5] = b"EXBA\x03";
const MAX_ENTRIES_PER_ROW: usize = 4096;
const MAX_BAKE_PASSES: usize = 4096;
const MAX_VALUE_BYTES: usize = 16 << 20;

/// A Rust-owned `else source()` row: its plan row, its owner resource and its
/// source name.
pub struct ElseRow {
    /// Plan row index of the `#else` resource.
    pub row: usize,
    /// Name of the owning resource that declares this placeholder.
    pub owner: String,
    /// Name of the data source answering this placeholder.
    pub source: String,
}

/// One baked argument entry: evaluated arguments and either the settled value
/// (`Some`) or an observed non-settled tuple (`None`) recorded so the browser
/// can distinguish expected pending calls from build-vs-browser argument misses.
pub type BakedEntry = (Vec<Value>, Option<Value>);

/// Multi-route or launch-scoped baked `(args, value)` answers keyed by plan
/// resource row index. Single-answer rows in plans without a router stay in
/// `Plan.resources[i].{initial,initial_args}` alone.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct BakedAnswers {
    /// Canonical static routes baked by `web_bake` (empty when the plan has no
    /// router). Boot-time cached answers apply only when the browser's resolved
    /// launch location (without prior stack visits or a fragment) matches one
    /// of these routes.
    pub routes: Vec<String>,
    /// Settled `(args, Some(value))` answers and observed non-settled
    /// `(args, None)` tuples by plan resource row index.
    pub rows: BTreeMap<usize, Vec<BakedEntry>>,
}

impl BakedAnswers {
    /// Whether no row needed argument- or launch-scoped boot answers.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Canonical length-prefixed encoding over `Value::to_bytes`.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(ANSWERS_MAGIC);
        out.extend_from_slice(&(self.routes.len() as u32).to_le_bytes());
        for route in &self.routes {
            out.extend_from_slice(&(route.len() as u32).to_le_bytes());
            out.extend_from_slice(route.as_bytes());
        }
        out.extend_from_slice(&(self.rows.len() as u32).to_le_bytes());
        for (&row, entries) in &self.rows {
            out.extend_from_slice(&(row as u32).to_le_bytes());
            out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
            for (args, value) in entries {
                let args_bytes = Value::list(args.clone()).to_bytes();
                out.extend_from_slice(&(args_bytes.len() as u32).to_le_bytes());
                out.extend_from_slice(&args_bytes);
                match value {
                    Some(value) => {
                        let val_bytes = value.to_bytes();
                        out.push(1);
                        out.extend_from_slice(&(val_bytes.len() as u32).to_le_bytes());
                        out.extend_from_slice(&val_bytes);
                    }
                    None => out.push(0),
                }
            }
        }
        out
    }

    /// Decode and validate against `plan`'s router, resource table, arities and types.
    pub fn decode(bytes: &[u8], plan: &Plan) -> Result<Self, String> {
        let mut pos = 0usize;
        let take = |pos: &mut usize, n: usize| -> Result<&[u8], String> {
            let end = pos
                .checked_add(n)
                .filter(|&end| end <= bytes.len())
                .ok_or("baked answers truncated")?;
            let slice = &bytes[*pos..end];
            *pos = end;
            Ok(slice)
        };
        let u32_le = |pos: &mut usize| -> Result<u32, String> {
            Ok(u32::from_le_bytes(take(pos, 4)?.try_into().unwrap()))
        };
        if take(&mut pos, ANSWERS_MAGIC.len())? != ANSWERS_MAGIC {
            return Err("invalid baked answers header".into());
        }
        let route_count = u32_le(&mut pos)? as usize;
        if route_count > MAX_BAKE_PASSES {
            return Err(format!(
                "baked answers route count {route_count} exceeds bound"
            ));
        }
        if route_count > 0 && plan.router.is_none() {
            return Err("baked answers carry routes for a plan without a router".into());
        }
        let mut routes = Vec::with_capacity(route_count);
        for _ in 0..route_count {
            let route_len = u32_le(&mut pos)? as usize;
            if route_len == 0 || route_len > MAX_VALUE_BYTES {
                return Err("baked answers route length out of range".into());
            }
            let route = std::str::from_utf8(take(&mut pos, route_len)?)
                .map_err(|e| format!("baked answers route: {e}"))?
                .to_owned();
            if !route.starts_with('/') {
                return Err(format!("baked answers route {route:?} must start with `/`"));
            }
            routes.push(route);
        }
        let row_count = u32_le(&mut pos)? as usize;
        if row_count > plan.resources.len() {
            return Err("baked answers row count exceeds plan resources".into());
        }
        let mut rows = BTreeMap::new();
        for _ in 0..row_count {
            let row = u32_le(&mut pos)? as usize;
            if row >= plan.resources.len() {
                return Err(format!("baked answers row {row} out of bounds"));
            }
            if rows.contains_key(&row) {
                return Err(format!("duplicate baked answers row {row}"));
            }
            let entry_count = u32_le(&mut pos)? as usize;
            if entry_count == 0 || entry_count > MAX_ENTRIES_PER_ROW {
                return Err(format!(
                    "baked answers row {row} entry count {entry_count} out of range"
                ));
            }
            let expected_arity = plan.resources[row].args.len as usize;
            let ty = plan.resources[row].ty;
            let mut entries = Vec::with_capacity(entry_count);
            for _ in 0..entry_count {
                let args_len = u32_le(&mut pos)? as usize;
                if args_len > MAX_VALUE_BYTES {
                    return Err("baked answers arguments exceed byte limit".into());
                }
                let args_val = Value::from_bytes(take(&mut pos, args_len)?)
                    .map_err(|e| format!("baked answers arguments: {e:?}"))?;
                let Value::List(args) = args_val else {
                    return Err("baked answers arguments must be a list".into());
                };
                if args.len() != expected_arity {
                    return Err(format!(
                        "baked answers row {row} expected {expected_arity} arguments, got {}",
                        args.len()
                    ));
                }
                let value = match take(&mut pos, 1)?[0] {
                    0 => None,
                    1 => {
                        let val_len = u32_le(&mut pos)? as usize;
                        if val_len > MAX_VALUE_BYTES {
                            return Err("baked answers value exceeds byte limit".into());
                        }
                        let value = Value::from_bytes(take(&mut pos, val_len)?)
                            .map_err(|e| format!("baked answers value: {e:?}"))?;
                        if !value.conforms(plan, ty) {
                            return Err(format!(
                                "baked answers row {row} value does not conform to its declared shape"
                            ));
                        }
                        Some(value)
                    }
                    _ => return Err("invalid baked answers entry tag".into()),
                };
                entries.push((args.to_vec(), value));
            }
            rows.insert(row, entries);
        }
        if pos != bytes.len() {
            return Err("unexpected trailing bytes in baked answers".into());
        }
        Ok(Self { routes, rows })
    }
}

/// Output of [`bake`]: the baked plan plus any multi-route or route-specific
/// `(args, value)` answers that cannot fit in a single `initial`/`initial_args`.
pub struct WebBaked {
    /// Plan with first-route baked values and store-reader marks applied.
    pub plan: Plan,
    /// Multi-route or route-specific answers keyed by resource row and arguments.
    pub answers: BakedAnswers,
}

impl std::fmt::Debug for WebBaked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebBaked")
            .field("resources", &self.plan.resources.len())
            .field("answers", &self.answers)
            .finish()
    }
}

/// Options for [`bake_with_options`].
#[derive(Default)]
pub struct BakeOptions<'a> {
    /// Sources owned by the Rust module in a mixed build (`None` for Rust-only).
    pub rust_sources: Option<&'a [String]>,
    /// Granted `secret.keep` names of the JS provider (when known in a mixed build).
    pub js_secrets: Option<BTreeSet<String>>,
    /// Granted `secret.keep` names of the Rust provider (when known in a mixed build).
    pub rust_secrets: Option<BTreeSet<String>>,
    /// When true (a mixed `app.ts` + Rust build), validate Rust-owned `else`
    /// rows across every route and locale without retaining baked answers, so
    /// the page runs them live once Wasm loads.
    pub validate_only: bool,
    /// Delivery facts (`production`, `version`, `build_number`) matching the
    /// web build's runtime `exactDelivery()`.
    pub delivery: exact_runner::Delivery,
    /// Shared fatal-error cell (e.g., an execution deadline timeout) that must
    /// abort the bake instead of deferring a non-`else` row.
    pub fatal: Option<Rc<RefCell<Option<String>>>>,
}

/// Parse the granted `secret.keep` names declared by a provider's grants text.
pub fn secret_names(grants: &str) -> BTreeSet<String> {
    Store::new(grants, []).granted().iter().cloned().collect()
}

/// Whether `source` is answered by the app's Rust module (rather than the
/// runner, geometry facts, a native module, a declared fetch, or `app.ts`).
fn is_rust_source(plan: &Plan, source: &str, owned: Option<&[String]>) -> bool {
    match owned {
        Some(roster) => roster.iter().any(|s| s == source),
        None => {
            !exact_plan::runner_owned_source(source)
                && !exact_runner::native_geometry::is_geometry(source)
                && plan.module_named(source).is_none()
                && plan.fetch_named(source).is_none()
        }
    }
}

/// Every `else source()` row answered by the Rust module. When `owned` is
/// `Some`, only sources in that roster (a mixed app's `RUST_SOURCES`) qualify;
/// when `None`, every non-runner, non-native, non-fetch source qualifies.
pub fn rust_else_rows(plan: &Plan, owned: Option<&[String]>) -> Vec<ElseRow> {
    plan.resources
        .iter()
        .filter_map(|r| {
            let row = r.placeholder?.0 as usize;
            debug_assert!(plan.resources[row].owner.is_none());
            let source = plan.str(plan.resources[row].source);
            is_rust_source(plan, source, owned).then(|| ElseRow {
                row,
                owner: plan.str(r.name).to_owned(),
                source: source.to_owned(),
            })
        })
        .collect()
}

/// Refuse `rows` for `why`, naming each row and what to write instead.
pub fn refuse<'a>(rows: impl IntoIterator<Item = &'a ElseRow>, why: &str) -> Result<(), String> {
    let line = |r: &ElseRow| {
        format!(
            "resource `{0}` (`{0}#else`, source `{1}`): {why}; give it a source that answers now (`Answer::Now`), or `else empty(…)`",
            r.owner, r.source
        )
    };
    let lines = rows.into_iter().map(line).collect::<Vec<_>>().join("\n");
    lines.is_empty().then_some(()).ok_or(lines)
}

/// `/` followed by every distinct static client-rendered route in `plan`.
pub fn static_client_routes(plan: &Plan) -> Vec<String> {
    let mut routes = vec!["/".to_owned()];
    for route in &plan.routes {
        if route.render != RenderPolicy::Client || route.notfound {
            continue;
        }
        let pattern = plan.str(route.pattern);
        if pattern.is_empty() || pattern.split('/').any(|s| s.starts_with(':')) {
            continue;
        }
        let canonical = exact_route::canonical(pattern);
        if !routes.contains(&canonical) {
            routes.push(canonical);
        }
    }
    routes
}

/// Unmatched location for a client-rendered `notfound` route that admits
/// external launches. Using strictly more segments than any declared route
/// pattern guarantees `exact_route` resolves it to `notfound`.
fn notfound_client_location(plan: &Plan) -> Option<String> {
    let nf = plan
        .routes
        .iter()
        .find(|r| r.notfound && r.render == RenderPolicy::Client)?;
    if nf.external == exact_plan::ExternalPolicy::None {
        return None;
    }
    let max_segments = plan
        .routes
        .iter()
        .filter(|r| !r.notfound)
        .map(|r| {
            exact_route::canonical(plan.str(r.pattern))
                .split('/')
                .filter(|s| !s.is_empty())
                .count()
        })
        .max()
        .unwrap_or(0);
    let mut path = String::from("/__exact_notfound");
    for _ in 0..max_segments {
        path.push_str("/0");
    }
    Some(path)
}

/// Whether `plan` exceeds the `route × locale` pass bound for web baking.
pub fn exceeds_pass_bound(plan: &Plan) -> bool {
    let route_passes =
        static_client_routes(plan).len() + usize::from(notfound_client_location(plan).is_some());
    route_passes.saturating_mul(bake_locales(plan).len()) > MAX_BAKE_PASSES
}

/// Every locale table to bake (`[None]` when the plan has at most one table,
/// else every table in `plan.locales`, base first).
pub fn bake_locales(plan: &Plan) -> Vec<Option<String>> {
    if plan.locales.len() <= 1 {
        return vec![None];
    }
    plan.locales
        .iter()
        .map(|row| Some(plan.str(row.name).to_owned()))
        .collect()
}

struct Session<D> {
    data: D,
    else_rows: Rc<[usize]>,
    rust_sources: Option<Rc<[String]>>,
    provider_secrets: [Option<BTreeSet<String>>; 2],
    arg_deps: Rc<[Vec<usize>]>,
    resource_taint: Vec<(bool, bool)>,
    unsettled_args: Vec<(usize, Vec<Value>)>,
    read_store: BTreeSet<usize>,
    wrote_store: BTreeSet<usize>,
    deferred: BTreeSet<usize>,
    direct_clock: BTreeSet<usize>,
    direct_entropy: BTreeSet<usize>,
    /// Clock and entropy taint carried by keys written during this launch pass.
    tainted_keys: BTreeMap<String, (bool, bool)>,
    /// Module-sticky taint that entered a provider (0 = JS, 1 = Rust) through a
    /// tainted shared store read or tainted evaluated argument in this launch.
    propagated_taint: [(bool, bool); 2],
    fatal: Option<Rc<RefCell<Option<String>>>>,
}

impl<D> Session<D> {
    fn is_rust(&self, source: &str) -> bool {
        self.rust_sources
            .as_ref()
            .is_none_or(|roster| roster.iter().any(|s| s == source))
    }

    fn provider_can_read(&self, provider: usize, store: &Store, key: &str) -> bool {
        match &self.provider_secrets[provider] {
            Some(secrets) => secrets.contains(key),
            None => store.granted().iter().any(|g| g == key),
        }
    }

    fn fatal_message(&self) -> Option<String> {
        self.fatal.as_ref().and_then(|f| f.borrow().clone())
    }
}

/// Handle to one launch pass's fresh data-source session, preserving
/// deterministic state and sticky/shared-store/argument taint across calls
/// within that launch without leaking state into other routes or locales.
struct WebBake<D> {
    session: Rc<RefCell<Session<D>>>,
    app_id: Rc<str>,
    grants: Rc<str>,
}

impl<D> Clone for WebBake<D> {
    fn clone(&self) -> Self {
        Self {
            session: Rc::clone(&self.session),
            app_id: Rc::clone(&self.app_id),
            grants: Rc::clone(&self.grants),
        }
    }
}

impl<D: DataSource> WebBake<D> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        arg_deps: Rc<[Vec<usize>]>,
        data: D,
        else_rows: Rc<[usize]>,
        rust_sources: Option<Rc<[String]>>,
        js_secrets: Option<BTreeSet<String>>,
        rust_secrets: Option<BTreeSet<String>>,
        fatal: Option<Rc<RefCell<Option<String>>>>,
    ) -> Self {
        let app_id: Rc<str> = Rc::from(data.app_id());
        let grants: Rc<str> = Rc::from(data.grants());
        let n_res = arg_deps.len();
        Self {
            session: Rc::new(RefCell::new(Session {
                data,
                else_rows,
                rust_sources,
                provider_secrets: [js_secrets, rust_secrets],
                arg_deps,
                resource_taint: vec![(false, false); n_res],
                unsettled_args: Vec::new(),
                read_store: BTreeSet::new(),
                wrote_store: BTreeSet::new(),
                deferred: BTreeSet::new(),
                direct_clock: BTreeSet::new(),
                direct_entropy: BTreeSet::new(),
                tainted_keys: BTreeMap::new(),
                propagated_taint: [(false, false); 2],
                fatal,
            })),
            app_id,
            grants,
        }
    }

    fn read_store(&self, row: usize) -> bool {
        self.session.borrow().read_store.contains(&row)
    }

    fn wrote_store(&self, row: usize) -> bool {
        self.session.borrow().wrote_store.contains(&row)
    }

    fn deferred(&self, row: usize) -> bool {
        self.session.borrow().deferred.contains(&row)
    }

    fn arg_taint(&self, row: usize) -> (bool, bool) {
        let s = self.session.borrow();
        let (mut clock, mut entropy) = (false, false);
        if let Some(deps) = s.arg_deps.get(row) {
            for &u in deps {
                let (uc, ue) = s.resource_taint[u];
                clock |= uc;
                entropy |= ue;
            }
        }
        (clock, entropy)
    }

    fn resource_taint(&self, row: usize) -> (bool, bool) {
        self.session
            .borrow()
            .resource_taint
            .get(row)
            .copied()
            .unwrap_or((false, false))
    }

    fn direct_clock(&self, row: usize) -> bool {
        self.session.borrow().direct_clock.contains(&row)
    }

    fn direct_entropy(&self, row: usize) -> bool {
        self.session.borrow().direct_entropy.contains(&row)
    }

    fn fatal_message(&self) -> Option<String> {
        self.session.borrow().fatal_message()
    }

    fn take_unsettled_args(&self) -> Vec<(usize, Vec<Value>)> {
        std::mem::take(&mut self.session.borrow_mut().unsettled_args)
    }
}

impl<D: DataSource> DataSource for WebBake<D> {
    fn app_id(&self) -> &str {
        &self.app_id
    }

    fn grants(&self) -> &str {
        &self.grants
    }

    fn ready(&self) -> bool {
        self.session.borrow().data.ready()
    }

    fn bind(&mut self, plan: &Plan) {
        self.session.borrow_mut().data.bind(plan);
    }

    fn render_web(&mut self, render: Option<std::sync::Arc<exact_runner::RenderWeb>>) {
        self.session.borrow_mut().data.render_web(render);
    }

    fn discard(&mut self, token: u64) {
        self.session.borrow_mut().data.discard(token);
    }

    fn forgotten(&mut self, store: &Store, in_flight: &[InFlight<'_>]) {
        self.session.borrow_mut().data.forgotten(store, in_flight);
    }

    fn keep_sent(
        &mut self,
        store: &Store,
        let_go: &[InFlight<'_>],
        refused: bool,
    ) -> Vec<Option<u64>> {
        self.session
            .borrow_mut()
            .data
            .keep_sent(store, let_go, refused)
    }

    fn ambient_taint(&self, source: &str) -> (bool, bool) {
        if exact_plan::runner_owned_source(source) {
            return (false, false);
        }
        let s = self.session.borrow();
        let (mod_clock, mod_entropy) = s.data.ambient_taint(source);
        if source.is_empty() {
            let prop = s.propagated_taint;
            return (
                mod_clock || prop[0].0 || prop[1].0,
                mod_entropy || prop[0].1 || prop[1].1,
            );
        }
        let provider = usize::from(s.is_rust(source));
        (
            mod_clock || s.propagated_taint[provider].0,
            mod_entropy || s.propagated_taint[provider].1,
        )
    }

    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        self.session.borrow_mut().data.query(source, args)
    }

    fn answer_for(
        &mut self,
        target: Target,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        let mut s = self.session.borrow_mut();
        // Resolve dynamic `each` members and child-owned instances to their
        // declaring plan row so dependency lookup and taint recording never
        // index past `plan.resources.len()`.
        let site = match target {
            Target::Resource(i) => {
                let site = store.resource_site().unwrap_or(i);
                debug_assert!(site < s.arg_deps.len());
                Some(site)
            }
            _ => None,
        };
        let required = site.is_some_and(|site| s.else_rows.contains(&site));
        let provider = usize::from(s.is_rust(source));

        // Taint carried into this call by evaluated arguments enters the
        // receiving provider's session immediately (even if it saves the
        // argument in module state and answers cleanly now or later).
        let (mut arg_clock, mut arg_entropy) = (false, false);
        if let Some(site) = site {
            if let Some(deps) = s.arg_deps.get(site) {
                for &u in deps {
                    let (uc, ue) = s.resource_taint[u];
                    arg_clock |= uc;
                    arg_entropy |= ue;
                }
            }
        }
        if arg_clock {
            s.propagated_taint[provider].0 = true;
            store.observe_clock();
        }
        if arg_entropy {
            s.propagated_taint[provider].1 = true;
            store.observe_entropy();
        }

        let _ = store.take_read_keys();
        let _ = store.take_written_keys();
        let (reads_before, draws_before, clocks_before, natives_before) = store.observations();
        let facts_before = store.fact_reads();
        let answer = s.data.answer_for(target, store, source, args);
        let (keys_read, unkeyed_read) = store.take_read_keys();
        let (keys_written, unkeyed_write) = store.take_written_keys();
        let (reads_after, draws_after, clocks_after, natives_after) = store.observations();
        let facts_after = store.fact_reads();

        let direct_clock = clocks_after > clocks_before;
        let direct_entropy = draws_after > draws_before;
        let read_delta = reads_after.saturating_sub(reads_before);
        let non_store = draws_after
            .saturating_sub(draws_before)
            .saturating_add(facts_after.saturating_sub(facts_before))
            .saturating_add(natives_after.saturating_sub(natives_before));
        let read_store = read_delta > non_store;
        if let Some(site) = site {
            if read_store {
                s.read_store.insert(site);
            }
            if !keys_written.is_empty() || unkeyed_write {
                s.wrote_store.insert(site);
            }
        }

        let mut read_clock = false;
        let mut read_entropy = false;
        for key in &keys_read {
            if s.provider_can_read(provider, store, key) {
                if let Some(&(tc, te)) = s.tainted_keys.get(key) {
                    read_clock |= tc;
                    read_entropy |= te;
                }
            }
        }
        if unkeyed_read && read_store {
            for (key, &(tc, te)) in &s.tainted_keys {
                if s.provider_can_read(provider, store, key) {
                    read_clock |= tc;
                    read_entropy |= te;
                }
            }
        }
        if read_clock {
            store.observe_clock();
            s.propagated_taint[provider].0 = true;
        }
        if read_entropy {
            store.observe_entropy();
            s.propagated_taint[provider].1 = true;
        }

        let (mod_clock, mod_entropy) = s.data.ambient_taint(source);
        let (prop_clock, prop_entropy) = s.propagated_taint[provider];
        let call_clock = direct_clock || mod_clock || prop_clock || read_clock || arg_clock;
        let call_entropy =
            direct_entropy || mod_entropy || prop_entropy || read_entropy || arg_entropy;

        if let Some(site) = site {
            if site < s.resource_taint.len() {
                s.resource_taint[site].0 |= call_clock;
                s.resource_taint[site].1 |= call_entropy;
            }
            if direct_clock || read_clock || arg_clock {
                s.direct_clock.insert(site);
            }
            if direct_entropy || read_entropy || arg_entropy {
                s.direct_entropy.insert(site);
            }
        }

        // Every granted store write or forget (equal-value assignments included)
        // replaces that key's clock and entropy taint for subsequent readers in
        // this launch pass.
        for key in keys_written {
            if call_clock || call_entropy {
                s.tainted_keys.insert(key, (call_clock, call_entropy));
            } else {
                s.tainted_keys.remove(&key);
            }
        }
        if unkeyed_write && (call_clock || call_entropy) {
            let granted: Vec<String> = match &s.provider_secrets[provider] {
                Some(secrets) => secrets.iter().cloned().collect(),
                None => store.granted().to_vec(),
            };
            for key in granted {
                let entry = s.tainted_keys.entry(key).or_insert((false, false));
                entry.0 |= call_clock;
                entry.1 |= call_entropy;
            }
        }

        if s.fatal_message().is_some() {
            return answer;
        }

        if let Some(site) = site {
            if !args.is_empty()
                && !matches!(answer, Ok(Answer::Now(_)))
                && s.unsettled_args.len() < MAX_ENTRIES_PER_ROW
            {
                s.unsettled_args.push((site, args.to_vec()));
            }
        }

        // Non-`else` rows that hit interpreter limits or are unavailable stay
        // for the browser to ask once the module loads; an `else` row must
        // answer now.
        match answer {
            Err(DataError::Unavailable(message) | DataError::Interface(message)) if !required => {
                if let Some(site) = site {
                    s.deferred.insert(site);
                }
                Err(DataError::DeferredAtBake {
                    message,
                    warning: false,
                    fact: facts_after > facts_before,
                })
            }
            answer => answer,
        }
    }
}

enum ArgOutcome {
    Settled(Value),
    Pending,
    Conflict,
}

#[derive(Default)]
struct RowAnswers {
    entries: Vec<(Vec<Value>, ArgOutcome)>,
    conflict: bool,
    overflow: bool,
}

fn record_outcome(
    by_args: &mut BTreeMap<usize, RowAnswers>,
    row: usize,
    args: Vec<Value>,
    next: Option<Value>,
) {
    let slot = by_args.entry(row).or_default();
    let key = Value::list(args.clone()).to_bytes();
    if let Some((_, existing)) = slot
        .entries
        .iter_mut()
        .find(|(existing_args, _)| Value::list(existing_args.clone()).to_bytes() == key)
    {
        match (existing, next) {
            (ArgOutcome::Conflict, _) => {}
            (ArgOutcome::Pending, None) => {}
            (slot_outcome @ ArgOutcome::Pending, Some(_)) => {
                *slot_outcome = ArgOutcome::Conflict;
                slot.conflict = true;
            }
            (slot_outcome @ ArgOutcome::Settled(_), None) => {
                *slot_outcome = ArgOutcome::Conflict;
                slot.conflict = true;
            }
            (slot_outcome @ ArgOutcome::Settled(_), Some(value)) => {
                if let ArgOutcome::Settled(existing_value) = slot_outcome {
                    if existing_value.to_bytes() != value.to_bytes() {
                        *slot_outcome = ArgOutcome::Conflict;
                        slot.conflict = true;
                    }
                }
            }
        }
        return;
    }
    if slot.entries.len() < MAX_ENTRIES_PER_ROW {
        let outcome = match next {
            Some(value) => ArgOutcome::Settled(value),
            None => ArgOutcome::Pending,
        };
        slot.entries.push((args, outcome));
    } else {
        slot.overflow = true;
    }
}

fn record_answer(
    by_args: &mut BTreeMap<usize, RowAnswers>,
    row: usize,
    args: Vec<Value>,
    value: Value,
) {
    record_outcome(by_args, row, args, Some(value));
}

fn record_pending(by_args: &mut BTreeMap<usize, RowAnswers>, row: usize, args: Vec<Value>) {
    record_outcome(by_args, row, args, None);
}

/// Bake `plan` through a fresh `make_data` session for each static client route
/// and supported locale on `Platform::Web`, returning both the baked plan and
/// any multi-route or argument-keyed `(args, value)` answers.
pub fn bake<D: DataSource>(
    plan: Plan,
    make_data: impl FnMut() -> Result<D, String>,
    rust_sources: Option<&[String]>,
    validate_only: bool,
) -> Result<WebBaked, String> {
    bake_with_options(
        plan,
        make_data,
        BakeOptions {
            rust_sources,
            validate_only,
            ..BakeOptions::default()
        },
    )
}

/// [`bake`] with explicit provider secret sets and fatal deadline hook.
pub fn bake_with_options<D: DataSource>(
    plan: Plan,
    mut make_data: impl FnMut() -> Result<D, String>,
    options: BakeOptions<'_>,
) -> Result<WebBaked, String> {
    let else_rows = rust_else_rows(&plan, options.rust_sources);
    let original = plan;
    let router_scoped = any_resource_reads_router(&original);
    let routes = static_client_routes(&original);
    let notfound_loc = notfound_client_location(&original);
    let mut passes: Vec<(String, bool)> = routes.iter().cloned().map(|r| (r, false)).collect();
    if let Some(nf) = notfound_loc {
        passes.push((nf, true));
    }
    let locales = bake_locales(&original);
    let total_passes = passes.len().saturating_mul(locales.len());
    if total_passes > MAX_BAKE_PASSES {
        if else_rows.is_empty() {
            return Ok(WebBaked {
                plan: original,
                answers: BakedAnswers::default(),
            });
        }
        return Err(format!(
            "web bake exceeds pass bound ({total_passes} route×locale passes, max {MAX_BAKE_PASSES})"
        ));
    }
    let required: Rc<[usize]> = else_rows.iter().map(|r| r.row).collect();
    let arg_deps: Rc<[Vec<usize>]> = resource_arg_deps(&original).into();
    let rust_sources: Option<Rc<[String]>> = options.rust_sources.map(Rc::from);

    let mut by_args: BTreeMap<usize, RowAnswers> = BTreeMap::new();
    let mut readers: BTreeSet<usize> = BTreeSet::new();
    let mut all_readers: BTreeSet<usize> = BTreeSet::new();
    let mut wrote_store: BTreeSet<usize> = BTreeSet::new();
    let mut deferred: BTreeSet<usize> = BTreeSet::new();
    // First pass on which each required `else` row failed to settle: `(pending, pass_label)`.
    let mut pass_failures: BTreeMap<usize, (bool, String)> = BTreeMap::new();
    let mut tainted_clock = vec![false; original.resources.len()];
    let mut tainted_entropy = vec![false; original.resources.len()];

    exact_runner::page::Platform::Web.boot(|| {
        for locale in &locales {
            for (location, is_notfound) in &passes {
                let pass_label = if *is_notfound {
                    match locale.as_deref() {
                        Some(tag) => format!(" on route `notfound` (locale `{tag}`)"),
                        None => " on route `notfound`".to_owned(),
                    }
                } else {
                    match (locale.as_deref(), routes.len() > 1 || location != "/") {
                        (Some(tag), true) => format!(" on route `{location}` (locale `{tag}`)"),
                        (Some(tag), false) => format!(" (locale `{tag}`)"),
                        (None, true) => format!(" on route `{location}`"),
                        (None, false) => String::new(),
                    }
                };
                // On a router-scoped plan, `answers.routes` covers only static
                // client routes so unmatched 404 launches wait for Wasm and run
                // live; still validate `else` rows and taint on `notfound`
                // without conflicting with static routes' cached values.
                let record_answers = !(*is_notfound && router_scoped);
                let data = make_data()?;
                let pass = WebBake::new(
                    Rc::clone(&arg_deps),
                    data,
                    Rc::clone(&required),
                    rust_sources.clone(),
                    options.js_secrets.clone(),
                    options.rust_secrets.clone(),
                    options.fatal.clone(),
                );
                let mut pass_plan = original.clone();
                let booted = match locale.as_deref() {
                    Some(tag) => {
                        let place = exact_runner::time::Place {
                            locale: tag.to_owned(),
                            ..exact_runner::time::Place::default()
                        };
                        exact_runner::time::launching_with(
                            exact_runner::time::Launch {
                                place: Some(place),
                                ..exact_runner::time::Launch::NONE
                            },
                            || {
                                crate::boot_for_bake(
                                    &mut pass_plan,
                                    pass.clone(),
                                    false,
                                    location,
                                    options.delivery.clone(),
                                )
                            },
                        )
                    }
                    None => crate::boot_for_bake(
                        &mut pass_plan,
                        pass.clone(),
                        false,
                        location,
                        options.delivery.clone(),
                    ),
                };
                if let Some(fatal) = pass.fatal_message() {
                    return Err(fatal);
                }
                let runner = booted.map_err(|e| refusal(e, &else_rows, &pass_label))?;
                let pending: BTreeSet<String> =
                    runner.pending().into_iter().map(|(n, _)| n).collect();
                let dated = runner.resources_tainted_for_bake();

                for i in 0..original.resources.len() {
                    let source = original.str(original.resources[i].source);
                    let (mod_c, mod_e) = pass.ambient_taint(source);
                    let (arg_c, arg_e) = pass.arg_taint(i);
                    let (res_c, res_e) = pass.resource_taint(i);
                    tainted_clock[i] |= mod_c || arg_c || pass.direct_clock(i) || res_c;
                    tainted_entropy[i] |= mod_e || arg_e || pass.direct_entropy(i) || res_e;
                    if pass.read_store(i) {
                        all_readers.insert(i);
                    }
                    if pass.wrote_store(i) {
                        wrote_store.insert(i);
                    }
                    if pass.deferred(i) {
                        deferred.insert(i);
                    }
                }

                for i in 0..runner.declared_resources().len() {
                    let row = &runner.plan().resources[i];
                    if row.each.len != 0 || row.owner.is_some() {
                        continue;
                    }
                    let name = runner.plan().str(row.name).to_string();
                    if record_answers && runner.resource_reads_store(&name) {
                        readers.insert(i);
                    }
                    // A closed `when` gate never evaluates its arguments, so its
                    // sleeping state holds `args: []` regardless of arity.
                    if runner.resource_is_asleep(&name) {
                        debug_assert!(!else_rows.iter().any(|r| r.row == i));
                        continue;
                    }
                    let is_pending = pending.contains(&name);
                    let skip = is_pending
                        || runner.resource_is_placeholder(&name)
                        || runner.resource_draws_entropy(&name)
                        || runner.resource_reads_fact(&name)
                        || runner.resource_reads_clock(&name)
                        || dated.get(i) == Some(&true)
                        || pass.direct_clock(i)
                        || pass.direct_entropy(i);
                    if skip {
                        if else_rows.iter().any(|r| r.row == i) {
                            pass_failures
                                .entry(i)
                                .or_insert_with(|| (is_pending, pass_label.clone()));
                        } else if record_answers {
                            if let Some(args) = runner.resource_args(&name) {
                                debug_assert_eq!(args.len(), row.args.len as usize);
                                record_pending(&mut by_args, i, args.to_vec());
                            }
                        }
                        continue;
                    }
                    if let Some(v) = runner.resource(&name) {
                        if record_answers {
                            let args = runner
                                .resource_args(&name)
                                .expect("settled resource")
                                .to_vec();
                            debug_assert_eq!(args.len(), row.args.len as usize);
                            record_answer(&mut by_args, i, args, v.clone());
                        }
                    } else if else_rows.iter().any(|r| r.row == i) {
                        pass_failures
                            .entry(i)
                            .or_insert_with(|| (false, pass_label.clone()));
                    }
                }

                if record_answers {
                    for (site, outcome) in runner.launch_owned_answers(&dated) {
                        match outcome {
                            Some(OwnedLaunch::Settled(args, val))
                                if !pass.direct_clock(site) && !pass.direct_entropy(site) =>
                            {
                                debug_assert_eq!(
                                    args.len(),
                                    original.resources[site].args.len as usize
                                );
                                record_answer(&mut by_args, site, args, val);
                            }
                            Some(OwnedLaunch::Settled(args, _))
                            | Some(OwnedLaunch::Unsettled(args)) => {
                                debug_assert_eq!(
                                    args.len(),
                                    original.resources[site].args.len as usize
                                );
                                record_pending(&mut by_args, site, args);
                            }
                            None => {}
                        }
                    }
                    for (site, args) in pass.take_unsettled_args() {
                        debug_assert_eq!(args.len(), original.resources[site].args.len as usize);
                        record_pending(&mut by_args, site, args);
                    }
                }
            }
        }
        Ok::<(), String>(())
    })?;

    let mut refused = Vec::new();
    for r in &else_rows {
        let clock = tainted_clock[r.row];
        let entropy = tainted_entropy[r.row];
        let pass_fail = pass_failures.get(&r.row);
        let unbaked = by_args
            .get(&r.row)
            .is_none_or(|row| !row.conflict && row.entries.is_empty());
        if clock || entropy || pass_fail.is_some() || unbaked {
            let why = match (clock, entropy) {
                (true, true) => {
                    "it reads the ambient clock and draws randomness, which no build answers for every install".to_owned()
                }
                (true, false) => {
                    "it reads the ambient clock, which no build answers for every install".to_owned()
                }
                (false, true) => {
                    "it draws randomness, which no build answers for every install".to_owned()
                }
                (false, false) => match pass_fail {
                    Some((true, at)) => format!("it answers later{at}"),
                    Some((false, at)) => format!("the build could not answer it{at}"),
                    None => "the build could not answer it".to_owned(),
                },
            };
            refused.push(refuse([r], &why).unwrap_err());
        }
    }
    if !refused.is_empty() {
        return Err(refused.join("\n"));
    }
    if options.validate_only {
        return Ok(WebBaked {
            plan: original,
            answers: BakedAnswers::default(),
        });
    }

    // When any `else` row requires a live Wasm launch (conflicting values for
    // the same arguments across launches, writing/forgetting the store,
    // running beside a Rust resource with a device-specific launch input, or
    // running beside another Rust store reader), leave all `else` rows unbaked
    // (`wait=true`) so every fallback in that provider session executes live in
    // dependency order once Wasm loads.
    let any_ambiguous_else = else_rows
        .iter()
        .any(|r| by_args.get(&r.row).is_some_and(|row| row.conflict));
    let any_else_wrote_store = else_rows.iter().any(|r| wrote_store.contains(&r.row));
    let any_rust_overflow = by_args.iter().any(|(&row, ans)| {
        ans.overflow
            && is_rust_source(
                &original,
                original.str(original.resources[row].source),
                options.rust_sources,
            )
    });
    let device_input_in_rust = !else_rows.is_empty()
        && (any_rust_overflow
            || any_rust_gate_or_each_uses_transcendental(&original, options.rust_sources)
            || any_rust_resource_has_device_input(
                &original,
                options.rust_sources,
                &all_readers,
                &by_args,
                &tainted_clock,
                &tainted_entropy,
                &deferred,
            ));
    let any_else_other_store_reader = else_rows.iter().any(|r| {
        all_readers.iter().any(|&idx| {
            idx != r.row
                && is_rust_source(
                    &original,
                    original.str(original.resources[idx].source),
                    options.rust_sources,
                )
        })
    });
    let keep_else = !(any_ambiguous_else
        || any_else_wrote_store
        || device_input_in_rust
        || any_else_other_store_reader);

    let keep: Vec<bool> = (0..original.resources.len())
        .map(|i| {
            if !keep_else && else_rows.iter().any(|r| r.row == i) {
                return false;
            }
            !tainted_clock[i] && !tainted_entropy[i]
        })
        .collect();

    let any_kept_else = else_rows.iter().any(|r| keep[r.row]);
    let deferrable_else = any_kept_else
        && original.resources.iter().any(|r| {
            r.args.len > 0
                && r.each.len == 0
                && is_rust_source(&original, original.str(r.source), options.rust_sources)
        });
    let mut b = PlanBuilder::from_plan(original);
    let mut answers = BakedAnswers::default();
    for (i, &keep_i) in keep.iter().enumerate() {
        if !keep_i {
            continue;
        }
        let id = ResourcesId(i as u32);
        if readers.contains(&i) {
            b.set_resource_reader(id, true);
        }
        let is_else = else_rows.iter().any(|r| r.row == i);
        let row_ref = &b.plan().resources[i];
        let track_pending = any_kept_else
            && !is_else
            && row_ref.args.len > 0
            && row_ref.each.len == 0
            && is_rust_source(b.plan(), b.plan().str(row_ref.source), options.rust_sources);
        if let Some(row_answers) = by_args.remove(&i) {
            let entries: Vec<(Vec<Value>, Option<Value>)> = row_answers
                .entries
                .into_iter()
                .filter_map(|(args, outcome)| match outcome {
                    ArgOutcome::Settled(val) => Some((args, Some(val))),
                    ArgOutcome::Pending | ArgOutcome::Conflict if track_pending => {
                        Some((args, None))
                    }
                    ArgOutcome::Pending | ArgOutcome::Conflict => None,
                })
                .collect();
            if !entries.is_empty() {
                if !router_scoped
                    && entries.len() == 1
                    && entries[0].0.is_empty()
                    && !(is_else && deferrable_else)
                {
                    if let Some(first_val) = &entries[0].1 {
                        b.set_resource_initial(id, first_val);
                        b.set_resource_initial_args(id, &entries[0].0);
                        continue;
                    }
                }
                // Keep route-scoped, multi-entry, argument-taking, and
                // deferrable fallback answers in the JS sidecar only (never in
                // `Plan.resources[i].initial`) so a Rust renderer (`render=build`)
                // evaluates non-client routes live and a runtime cache miss can
                // roll back and run every fallback live once Wasm loads.
                answers.rows.insert(i, entries);
            }
        }
    }
    if router_scoped && !answers.rows.is_empty() {
        answers.routes = routes;
    }

    let plan = b.finish().map_err(|e| format!("{e:?}"))?;
    Ok(WebBaked { plan, answers })
}

/// Format a bake refusal, naming the `else source()` row it was asking. One
/// that answers later refuses its owner resource's boot (`unanswerable`).
fn refusal(error: crate::BakeError, else_rows: &[ElseRow], pass_label: &str) -> String {
    let crate::BakeError::Runner(RunnerError::Data { resource, error: e }) = &error else {
        return error.to_string();
    };
    let later = matches!(e, DataError::Unavailable(m) if m.contains("placeholder answers later"));
    let own = |r: &ElseRow| *resource == format!("{}#else", r.owner);
    match (else_rows.iter()).find(|r| own(r) || later && *resource == r.owner) {
        Some(row) if own(row) => refuse([row], &format!("{e}{pass_label}")).unwrap_err(),
        Some(row) => refuse([row], &format!("it answers later{pass_label}")).unwrap_err(),
        None => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_answer_caps_at_max_entries_without_panicking_and_flags_ambiguity() {
        let mut by_args = BTreeMap::new();
        for i in 0..(MAX_ENTRIES_PER_ROW + 32) {
            record_answer(
                &mut by_args,
                0,
                vec![Value::Number(i as f64)],
                Value::from(format!("v{i}")),
            );
        }
        match by_args.get(&0) {
            Some(row) => {
                assert_eq!(row.entries.len(), MAX_ENTRIES_PER_ROW);
                assert!(!row.conflict);
            }
            None => panic!("expected capped entries"),
        }
        // Re-recording an existing key with the same value stays non-ambiguous.
        record_answer(&mut by_args, 0, vec![Value::Number(0.0)], Value::str("v0"));
        assert!(!by_args[&0].conflict);
        // Re-recording an existing key with a different value marks that entry conflicting.
        record_answer(
            &mut by_args,
            0,
            vec![Value::Number(0.0)],
            Value::str("different"),
        );
        assert!(by_args[&0].conflict);
        assert!(matches!(by_args[&0].entries[0].1, ArgOutcome::Conflict));
        // Recording a pending outcome for a previously settled key marks it conflicting too.
        record_pending(&mut by_args, 0, vec![Value::Number(1.0)]);
        assert!(matches!(by_args[&0].entries[1].1, ArgOutcome::Conflict));
        // Pending followed by settled also conflicts.
        record_pending(&mut by_args, 1, vec![]);
        record_answer(&mut by_args, 1, vec![], Value::str("home-only"));
        assert!(by_args[&1].conflict);
        assert!(matches!(by_args[&1].entries[0].1, ArgOutcome::Conflict));
    }
}
