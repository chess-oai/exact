//! Runtime resource rows; the compiled plan contains declarations only.
use super::*;
use crate::failure::Failure;
use crate::held::Held;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct AskAgain {
    pub(super) context: bool,
    pub(super) refresh: bool,
    /// An announcement or a package's report asked for it: the ask has no
    /// lineage (LLP 1123 D6).
    pub(super) untraced: bool,
}

/// How a replacement ask treats an equal ticket in flight and the HTTP cache.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Enqueue {
    /// Ordinary ask: keeps an equal ticket when arguments move; uses the cache.
    Ordinary,
    /// Marked waiting member on a source change with no independent
    /// invalidation: keeps an equal ticket and its refresh mark; bypasses the
    /// cache if the request changed.
    Waiting,
    /// Forced ask: joins nothing (LLP 1162 D2) and bypasses the cache.
    Forced,
}

/// `ty`'s zero (LLP 1054.000.002 D1): `0`, `""`, `false`, `()`, `none`, `[]`,
/// and a record's fields' zeros in order — the compiler's
/// `contract_types::placeholder::zero`, over the plan's tables.
pub(crate) fn zero(plan: &exact_plan::Plan, ty: exact_plan::TypesId) -> Option<Value> {
    let row = plan.types.get(ty.0 as usize)?;
    Some(match row.kind {
        exact_plan::TypeKind::Number => Value::Number(0.0),
        exact_plan::TypeKind::String => Value::str(
            row.fields
                .iter()
                .next()
                .map_or("", |f| plan.str(plan.field(f).name)),
        ),
        exact_plan::TypeKind::Bool => Value::Bool(false),
        exact_plan::TypeKind::Unit => Value::Unit,
        exact_plan::TypeKind::Option => Value::NONE,
        exact_plan::TypeKind::List => Value::list(Vec::new()),
        exact_plan::TypeKind::Record => Value::record(
            plan.fields
                .get(row.fields.start as usize..(row.fields.start + row.fields.len) as usize)?
                .iter()
                .map(|f| zero(plan, f.ty))
                .collect::<Option<Vec<_>>>()?,
        ),
    })
}

#[derive(Clone, Default)]
pub(crate) struct ResourceRow {
    pub(super) state: Option<ResourceState>,
    pub(super) value: Option<crate::held::Held>,
    /// Failed arguments suppress another ask until they change or refresh.
    pub(super) failed_args: Option<Vec<Value>>,
    pub(super) failed_why: Option<crate::failure::Failure>,
    /// Hold this reply through settlement and the render that updates its owner's props.
    pub(super) landing_read: bool,
    pub(super) pending: bool,
    pub(super) current: bool,
    /// Runtime row (`>= plan.resources.len()`) recorded in `Runner::dirty_members`.
    pub(super) dirty: bool,
    pub(super) overlay: Option<writes::OverlayCache>,
    /// Store dependence determines what the bake may keep.
    pub(super) store_reader: bool,
    /// Once randomness was drawn, even by a refused call, bake cannot keep an answer.
    pub(super) entropy_reader: bool,
    /// Whether the standing answer observed a device fact (LLP 1069.005 D2).
    pub(super) fact_reader: bool,
    /// Whether any turn of the current ask observed a device fact.
    pub(super) ask_fact_reader: bool,
    /// Its current answer landed from an effectful HTTP request and cannot be replayed.
    pub(super) replay_unsafe: bool,
    /// Once the ambient clock was read, bake/carry cannot freeze the answer and
    /// `set_time` re-asks it (LLP 1195.000 D2.2).
    pub(super) clock_reader: bool,
    /// Its ask called native code in this run (`native.call`, or a request
    /// to `exact-native:`), so an app whose grants keep no answers keeps
    /// none for it (LLP 1069.008.000 D7).
    pub(super) native_caller: bool,
    /// Its newest ask's first turn, run in the asking commit, wrote the
    /// store: asked again from its start, it would write again (`overrun.rs`).
    pub(super) first_turn_wrote: bool,
    /// The host has been handed a stream for this resource in this runner.
    pub(super) streamed: bool,
    /// Granted secret names read by this resource's asks in this run.
    pub(super) secret_reads: crate::StoreReadSet,
    /// `secret_reads` is known: it was asked in this run, or a reload
    /// carried, or a rendered page says, what its last ask read.
    pub(super) reads_known: bool,
    /// Topics watched by this answer; an announcement asks this row again.
    pub(super) watching: Vec<String>,
    /// A stand-in waiting for its source to become ready.
    pub(super) stale: bool,
    /// No answer yet because the source is not ready: the resource reads pending.
    pub(super) awaiting: bool,
    /// Its kept entry, waiting for its identifying arguments (LLP 1027.005 D3).
    pub(super) waiting: Option<super::kept_wait::Waiting>,
    /// Its kept seed was admitted this launch: departing its identity
    /// consumes it (LLP 1027.005 D3).
    pub(super) kept_admitted: bool,
    pub(super) member: Option<each::Member>,
    /// An instance's request for a resource a child declares (`owned.rs`).
    pub(super) owned: Option<super::owned::OwnedRow>,
    /// While a boot from a rendered page settles, a list's answers for the
    /// elements it makes (LLP 1048.000 D6). Boxed: every commit copies each
    /// row, and only a list's row during a boot holds them.
    pub(super) page_answers: Option<Box<each::PageAnswers>>,
    pub(super) inspection: crate::perf::ResourceWork,
    /// HTTP inputs recorded only by a document renderer, for selective test revalidation.
    pub(super) render_urls: Vec<String>,
    /// Standing value or standing failure came from a `FaultFamily::Source` rule.
    pub(super) source_fault_value: bool,
    pub(super) source_fault_failure: bool,
    /// Its state was a rendered page's fault row (LLP 1103 §7): while it stands, it
    /// shows, pending, at other arguments until its source answers, failed or not.
    pub(super) fault_row: bool,
}

/// Checkpoint handle for [`ResourceTable`].
pub(in crate::runner) struct ResourceCheckpoint {
    undo_len: usize,
    len: usize,
    prev_checkpoint_len: usize,
    prev_gen: u64,
}

/// Undo-logged resource row storage: every mutable access inside a commit
/// transaction records at most one pre-image per touched row so commits and
/// rollbacks stay O(touched) instead of cloning all N rows.
#[derive(Default)]
pub(crate) struct ResourceTable {
    rows: Vec<ResourceRow>,
    row_gen: Vec<u64>,
    undo: Vec<(usize, ResourceRow)>,
    checkpoint_depth: usize,
    checkpoint_len: usize,
    gen: u64,
    next_gen: u64,
}

impl ResourceTable {
    pub(in crate::runner) fn new(rows: Vec<ResourceRow>) -> Self {
        let len = rows.len();
        Self {
            rows,
            row_gen: vec![0; len],
            undo: Vec::new(),
            checkpoint_depth: 0,
            checkpoint_len: 0,
            gen: 0,
            next_gen: 1,
        }
    }

    #[inline]
    fn record_before_mut(&mut self, i: usize) {
        if self.checkpoint_depth > 0 && i < self.checkpoint_len && self.row_gen[i] != self.gen {
            self.row_gen[i] = self.gen;
            #[cfg(test)]
            super::each::count_checkpoint_copy();
            self.undo.push((i, self.rows[i].clone()));
        }
    }

    pub(in crate::runner) fn open_checkpoint(&mut self) -> ResourceCheckpoint {
        let prev_gen = self.gen;
        let prev_checkpoint_len = self.checkpoint_len;
        let len = self.rows.len();
        let undo_len = self.undo.len();
        self.checkpoint_depth += 1;
        self.checkpoint_len = len;
        self.gen = self.next_gen;
        self.next_gen = self
            .next_gen
            .checked_add(1)
            .expect("resource checkpoint generation overflow");
        ResourceCheckpoint {
            undo_len,
            len,
            prev_checkpoint_len,
            prev_gen,
        }
    }

    pub(in crate::runner) fn commit_checkpoint(&mut self, c: ResourceCheckpoint) {
        debug_assert!(self.checkpoint_depth > 0);
        self.checkpoint_depth -= 1;
        self.checkpoint_len = c.prev_checkpoint_len;
        self.gen = c.prev_gen;
        if self.checkpoint_depth == 0 {
            debug_assert_eq!(c.undo_len, 0);
            debug_assert_eq!(self.gen, 0);
            self.undo.clear();
        }
    }

    /// Restore rows mutated since `c`, preserving `entropy_reader`,
    /// `clock_reader`, and `native_caller` observed during the refused attempt.
    pub(in crate::runner) fn rollback_checkpoint(&mut self, c: ResourceCheckpoint) {
        debug_assert!(self.checkpoint_depth > 0);
        self.rows.truncate(c.len);
        self.row_gen.truncate(c.len);
        while self.undo.len() > c.undo_len {
            let (i, mut old) = self.undo.pop().expect("checked");
            if i < self.rows.len() {
                let attempted = &self.rows[i];
                old.entropy_reader |= attempted.entropy_reader;
                old.clock_reader |= attempted.clock_reader;
                old.native_caller |= attempted.native_caller;
                self.rows[i] = old;
                self.row_gen[i] = 0;
            }
        }
        self.checkpoint_depth -= 1;
        self.checkpoint_len = c.prev_checkpoint_len;
        self.gen = c.prev_gen;
        if self.checkpoint_depth == 0 {
            debug_assert!(self.undo.is_empty());
            debug_assert_eq!(self.gen, 0);
        }
    }

    pub(in crate::runner) fn clear_overlays_after_rollback(&mut self) {
        for i in 0..self.rows.len() {
            if self.rows[i].overlay.is_some() {
                self.record_before_mut(i);
                self.rows[i].overlay = None;
            }
        }
    }

    #[inline]
    pub(in crate::runner) fn push(&mut self, row: ResourceRow) {
        self.rows.push(row);
        self.row_gen.push(0);
    }

    #[inline]
    pub(in crate::runner) fn get_mut(&mut self, i: usize) -> Option<&mut ResourceRow> {
        if i < self.rows.len() {
            self.record_before_mut(i);
            self.rows.get_mut(i)
        } else {
            None
        }
    }

    pub(in crate::runner) fn iter_mut(&mut self) -> std::slice::IterMut<'_, ResourceRow> {
        if self.checkpoint_depth > 0 {
            for i in 0..self.checkpoint_len {
                self.record_before_mut(i);
            }
        }
        self.rows.iter_mut()
    }
}

impl std::ops::Deref for ResourceTable {
    type Target = [ResourceRow];

    #[inline]
    fn deref(&self) -> &[ResourceRow] {
        &self.rows
    }
}

impl<I: std::slice::SliceIndex<[ResourceRow]>> std::ops::Index<I> for ResourceTable {
    type Output = I::Output;

    #[inline]
    fn index(&self, index: I) -> &Self::Output {
        &self.rows[index]
    }
}

impl std::ops::IndexMut<usize> for ResourceTable {
    #[inline]
    fn index_mut(&mut self, index: usize) -> &mut ResourceRow {
        self.record_before_mut(index);
        &mut self.rows[index]
    }
}

impl<'a> IntoIterator for &'a ResourceTable {
    type Item = &'a ResourceRow;
    type IntoIter = std::slice::Iter<'a, ResourceRow>;

    fn into_iter(self) -> Self::IntoIter {
        self.rows.iter()
    }
}

impl<'a> IntoIterator for &'a mut ResourceTable {
    type Item = &'a mut ResourceRow;
    type IntoIter = std::slice::IterMut<'a, ResourceRow>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl ResourceState {
    pub(super) fn same_as(&self, other: &Self) -> bool {
        self.inspection_generation == other.inspection_generation
            && self.store_revision == other.store_revision
            && self.placeholder == other.placeholder
            && self.kept_seed == other.kept_seed
            && self.from_page == other.from_page
            && self.origin == other.origin
            && self.asleep == other.asleep
            && self.slept == other.slept
            && self.value.ptr_eq(&other.value)
            && crate::compare::unchanged_arguments(&self.args, &other.args)
            && match (&self.answered_for, &other.answered_for) {
                (None, None) => true,
                (Some(a), Some(b)) => crate::compare::unchanged_arguments(a, b),
                _ => false,
            }
    }
}

impl ResourceRow {
    /// Secret names whose changes ask this row again (LLP 1146 / 1069.005).
    /// A plan-marked or page-checkpoint reader whose names this run has not
    /// recorded yet counts as reading every name (`StoreReadSet::All`).
    pub(super) fn effective_secret_reads(&self) -> &crate::StoreReadSet {
        if self.store_reader && !self.reads_known {
            &crate::StoreReadSet::All
        } else {
            &self.secret_reads
        }
    }
}

impl<D: DataSource> Runner<D> {
    /// Whether declared resource `name` is currently asleep behind a closed `when` gate.
    pub fn resource_is_asleep(&self, name: &str) -> bool {
        self.resource_rows()
            .position(|r| self.plan.str(r.name) == name)
            .and_then(|i| self.resources[i].state.as_ref())
            .is_some_and(|r| r.asleep)
    }

    /// The plan row declaring a resource, shared by its runtime members and instances.
    pub(super) fn resource_site(&self, i: usize) -> usize {
        let i = self.member(i).map_or(i, |m| m.family);
        self.owned_row(i).map_or(i, |o| o.site)
    }

    /// Runtime rows include list members; declaration walks use the plan.
    pub(super) fn resource_row(&self, i: usize) -> &exact_plan::ResourcesRow {
        if let Some(member) = &self.resources[i].member {
            &member.row
        } else if let Some(owned) = &self.resources[i].owned {
            &self.plan.resources[owned.site]
        } else {
            &self.plan.resources[i]
        }
    }

    pub(super) fn resource_rows(&self) -> impl Iterator<Item = &exact_plan::ResourcesRow> {
        (0..self.resources.len()).map(|i| self.resource_row(i))
    }

    /// The plan's `i`th resource answer, without writes laid over it.
    pub fn resource_at(&self, i: usize) -> Option<&Value> {
        if i >= self.plan.resources.len() {
            return None;
        }
        self.resources
            .get(i)?
            .state
            .as_ref()
            .map(|r| r.value.get(&self.plan))
    }

    /// How many of resource `i`'s arguments identify its answer: the call's
    /// own, before its `with` context (LLP 1027.005 D1, D6).
    pub(super) fn identity_len(&self, i: usize) -> usize {
        let row = self.resource_row(i);
        row.args.len as usize - usize::from(row.context)
    }

    /// Secret names whose changes ask resource `i` again (LLP 1146 / 1069.005).
    pub(super) fn effective_secret_reads(&self, i: usize) -> &crate::StoreReadSet {
        self.resources[i].effective_secret_reads()
    }

    /// Effective committed store revision for resource `i`: a live, non-asleep
    /// keyed-family member skipped by an earlier sparse settlement was verified
    /// fresh at `settled.store_revision`.
    pub(super) fn effective_state_store_revision(&self, i: usize, state: &ResourceState) -> u64 {
        if !state.asleep && self.member(i).is_some_and(|m| !m.gone) {
            if let Some(base) = self.settled.as_ref() {
                if base.store_revision > state.store_revision && !self.asks_again_after_reply(i) {
                    return base.store_revision;
                }
            }
        }
        state.store_revision
    }

    /// Whether any secret resource `i` reads changed after `since_rev`.
    pub(super) fn store_stale(&self, i: usize, since_rev: u64) -> bool {
        self.store.stale(self.effective_secret_reads(i), since_rev)
    }

    /// Whether any secret change could ask resource `i` again.
    pub(super) fn asks_on_store_change(&self, i: usize) -> bool {
        !matches!(self.effective_secret_reads(i), crate::StoreReadSet::None)
    }

    /// Whether settlement detected an invalidation of waiting member `i`
    /// beyond its family's source change. On any such invalidation, its
    /// replacement ask is forced as on `origin/main` rather than keeping the
    /// pre-invalidation ticket.
    pub(super) fn waiting_invalidated(
        &self,
        i: usize,
        row: &exact_plan::ResourcesRow,
        secrets_unseen: bool,
    ) -> bool {
        exact_plan::runner_owned_source(self.plan.str(row.source))
            || self.resources[i].state.as_ref().is_none_or(|s| {
                let rev = self.effective_state_store_revision(i, s);
                (self.store_stale(i, rev) && !self.asks_again_after_reply(i))
                    || (s.value.is_compiled() && secrets_unseen)
            })
    }

    /// Push elapsed `clock_ms`, launch `epoch_at_zero`, and current `app_origin`
    /// onto the store before calling into a data source (LLP 1195.000 D2.1, LLP 1133.006 D2).
    pub(super) fn sync_store_clock(&mut self) {
        self.store.set_clock_ms(self.now_ms);
        self.store.set_epoch_at_zero(self.time.epoch_at_zero);
        self.store.set_app_origin(self.persons(self.cause()));
    }

    /// Run one call into the data source with the store's clock and `call` set,
    /// restoring the prior `call` on normal return or unwind.
    pub(super) fn with_source_store<T>(
        &mut self,
        call: Option<u64>,
        run: impl FnOnce(&mut Self) -> T,
    ) -> T {
        struct Reset<'a, D: DataSource>(&'a mut Runner<D>, Option<u64>);
        impl<D: DataSource> Drop for Reset<'_, D> {
            fn drop(&mut self) {
                self.0.store.set_call(self.1);
            }
        }
        debug_assert_eq!(self.store.call(), None);
        self.sync_store_clock();
        let prior = self.store.call();
        self.store.set_call(call);
        let guard = Reset(self, prior);
        run(guard.0)
    }

    /// [`Runner::with_source_store`] for a call that answers or parses for
    /// `source`. While measuring (a development build), a call that held
    /// this thread, which the UI waits on, past a TypeScript turn's default
    /// budget is held for [`Runner::take_data_logs`] to journal as exact-js
    /// journals such a turn (`turn.rs`), so a Rust source's slow `answer` or
    /// `parse` is named as a TypeScript one's is. wasm32 has no
    /// `Instant::now`; a production build times nothing.
    pub(super) fn source_turn<T>(
        &mut self,
        call: Option<u64>,
        source: &str,
        run: impl FnOnce(&mut Self) -> Result<T, DataError>,
    ) -> Result<T, DataError> {
        if self.ids.work.sites.is_empty() || cfg!(target_arch = "wasm32") {
            return self.with_source_store(call, run);
        }
        // Time the page spent in the background is no UI's wait. `Native`
        // can move it there from any thread, so both ends are read as they
        // pass.
        let slot = self.native_slot();
        let started = std::time::Instant::now();
        let background = slot.background_time_at(started);
        let out = self.with_source_store(call, run);
        let ended = std::time::Instant::now();
        let background = slot.background_time_at(ended).saturating_sub(background);
        let held = (ended.saturating_duration_since(started)).saturating_sub(background);
        let held_ms = held.as_secs_f64() * 1e3;
        // A TypeScript turn refused as an overrun has its own alert.
        if held_ms > lines::HELD_MS && !matches!(out, Err(DataError::Overrun(_))) {
            self.ids.work.held.push((source.to_owned(), held_ms));
        }
        out
    }

    /// Ask for `target` as a new call, whose id the request it answers with
    /// carries to its ticket.
    pub(super) fn answer_call(
        &mut self,
        target: Target,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        let call = self.next_call;
        self.next_call = call.checked_add(1).expect("call id counter exhausted");
        let site = match target {
            Target::Resource(i) => Some(self.resource_site(i)),
            Target::Mutation(_) | Target::Sent(_, _) => None,
        };
        let writes_before = self.store.writes().len();
        self.store.take_continued();
        let answer = self.source_turn(Some(call), source, |r| {
            r.store.set_resource_site(site);
            let out = r
                .data
                .answer_for_site(target, site, &mut r.store, source, args);
            r.store.set_resource_site(None);
            out
        });
        // A first turn run here, in the asking commit: what it wrote past its
        // answer's first `await` (an `await` of a settled promise) a browser
        // writes outside every commit, so it stands when this commit is
        // refused (`rewrite_continued`) and asks the name's failed readers
        // again (LLP 1146 §2.3).
        if let Some((since, at)) = self.store.take_continued() {
            debug_assert!((writes_before..=self.store.writes().len()).contains(&at));
            self.hold_continued(target, at);
            if self.store.revision() != since {
                self.ask_failed_readers(Some(target), since);
            }
        }
        if let Target::Resource(i) = target {
            self.resources[i].first_turn_wrote = self.store.writes().len() != writes_before;
        }
        let mut answer = answer?;
        if let Answer::Later(request) = &mut answer {
            request.call = crate::CallId(Some(call));
        }
        Ok(answer)
    }

    /// Join to `force` the resources the settlement pass being made asked
    /// again ([`Runner::answer_call`]), which its end would otherwise
    /// overwrite: whether there were any.
    pub(super) fn take_forced(&mut self, force: &mut Vec<usize>) -> bool {
        let asked = std::mem::take(&mut self.refresh_next);
        for &i in &asked {
            if !force.contains(&i) {
                force.push(i);
            }
        }
        !asked.is_empty()
    }

    pub(super) fn keepable(target: Target, request: &Request) -> bool {
        matches!(target, Target::Resource(_))
            && request.continuation.is_none()
            && request.storage.is_none()
            && request.surface.is_none()
    }

    /// Effective `(clock, entropy)` taint for resource `i`, combining its own
    /// runtime flags with its owning module's sticky ambient taint (LLP 1195.000 D2.5).
    /// A source the runner answers never reaches a module, so no module's taint is its.
    pub(super) fn resource_ambient_taint(&self, i: usize) -> (bool, bool) {
        let row = &self.resources[i];
        let source = self.plan.str(self.resource_row(i).source);
        if exact_plan::runner_owned_source(source) || crate::native_geometry::is_geometry(source) {
            return (row.clock_reader, row.entropy_reader);
        }
        let (mod_clock, mod_entropy) = self.data.ambient_taint(source);
        (
            row.clock_reader || mod_clock,
            row.entropy_reader || mod_entropy,
        )
    }

    /// Per-declared-site `(clock, entropy)` taint, aggregating every runtime
    /// instance (`each` members and `owned` rows) onto its declared site.
    pub(super) fn site_ambient_taint(&self) -> Vec<(bool, bool)> {
        let mut sites = vec![(false, false); self.plan.resources.len()];
        for i in 0..self.resources.len() {
            let (clock, entropy) = self.resource_ambient_taint(i);
            if let Some(slot) = sites.get_mut(self.resource_site(i)) {
                slot.0 |= clock;
                slot.1 |= entropy;
            }
        }
        sites
    }

    /// Validate bake-time decisions against the final per-site taint mask.
    pub fn check_bake(&mut self, tainted: &[bool]) -> Result<(), RunnerError> {
        self.data
            .check_bake(tainted)
            .map_err(|(resource, error)| RunnerError::Data { resource, error })
    }

    /// What an ask of resource `i` read, from the store's counts before it:
    /// any read makes it the device's, only secret reads enter `secret_reads`,
    /// and an ambient clock read sets `clock_reader` (LLP 1195.000 D2.2).
    /// Returns the secret names read during this ask.
    pub(super) fn note_reads(
        &mut self,
        i: usize,
        before: (usize, usize, usize, usize),
        facts_before: usize,
    ) -> crate::StoreReadSet {
        let (reads, draws, clocks, natives) = self.store.observations();
        let facts = self.store.fact_reads() - facts_before;
        let secrets = self.store.take_secret_reads();
        let reads = reads - before.0;
        let draws = draws - before.1;
        let clocks = clocks - before.2;
        debug_assert!(reads >= draws.saturating_add(facts));
        let first_clock = clocks > 0 && !self.resources[i].clock_reader;
        let row = &mut self.resources[i];
        row.store_reader |= reads > 0;
        row.entropy_reader |= draws > 0;
        row.ask_fact_reader |= facts > 0;
        row.clock_reader |= clocks > 0;
        row.native_caller |= natives > before.3;
        row.secret_reads.merge(&secrets);
        row.reads_known = true;
        if let crate::StoreReadSet::Names(names) = &row.secret_reads {
            debug_assert!(names.len() <= self.store.granted().len());
        }
        if first_clock {
            let source = self.plan.str(self.resource_row(i).source);
            if !exact_plan::runner_owned_source(source) {
                let name = self.plan.str(self.resource_row(i).name).to_string();
                let warning = format!(
                    "warning [ambient-clock] resource `{name}` read the ambient clock; its answer is excluded from bake and will not auto-refresh on elapsed time (use exactTime or every(...) for reactive time)"
                );
                self.log(warning.clone());
                if !self.bake_warnings.contains(&warning) {
                    self.bake_warnings.push(warning);
                }
            }
        }
        secrets
    }

    /// What resource `i`'s answer from a rendered page read, which the render
    /// knew: secret names are not carried in `Checkpoint`, so a page reader
    /// stays conservative (`reads_known = false`) until this run asks it.
    pub(super) fn seed_reads(&mut self, i: usize, contents: bool) {
        let row = &mut self.resources[i];
        row.store_reader |= contents;
        row.secret_reads = crate::StoreReadSet::None;
        row.reads_known = !contents;
    }

    /// The names the store holds a value for — never the values (LLP 1018
    /// D5: a token is not the agent's to see).
    /// A presence name is listed with its occupancy, `token: locked,
    /// user-presence`, `pending`, `plain` or `absent` (LLP 1133.010 §7).
    pub fn store_names(&self) -> Vec<String> {
        let presence = self.presence_list();
        let mut names: Vec<String> = (self.store.names().into_iter())
            .filter(|n| {
                !n.starts_with(Store::PRESENCE)
                    && !n.starts_with(Store::UNAVAILABLE)
                    && !presence.iter().any(|(p, _)| p == n)
            })
            .map(str::to_string)
            .collect();
        names.extend(
            presence
                .into_iter()
                .map(|(name, said)| format!("{name}: {said}")),
        );
        names.sort();
        names
    }

    /// The store, for a test that reads what an action kept.
    pub fn store(&self) -> &Store {
        &self.store
    }

    fn resource_index(&self, name: &str) -> Option<usize> {
        self.resource_rows()
            .position(|r| self.plan.str(r.name) == name)
    }

    /// Whether resource `name` observed device state (secrets, filesystem,
    /// or SQLite). Bake marks its compiled value as a placeholder, refreshed
    /// when the data source becomes ready (LLP 1018 D4 / LLP 1027 D4).
    pub fn resource_reads_store(&self, name: &str) -> bool {
        self.resource_index(name)
            .is_some_and(|i| self.resources[i].store_reader)
    }

    /// Whether resource `name` drew randomness directly or via module-sticky
    /// `Math.random()` taint (LLP 1069.005 D2, LLP 1195.000 D2.5).
    pub fn resource_draws_entropy(&self, name: &str) -> bool {
        self.resource_index(name)
            .is_some_and(|i| self.resource_ambient_taint(i).1)
    }

    /// Whether the standing answer or current ask read a device fact (LLP 1069.005 D2).
    pub fn resource_reads_fact(&self, name: &str) -> bool {
        self.resource_index(name).is_some_and(|i| {
            let row = &self.resources[i];
            row.fact_reader || row.ask_fact_reader
        })
    }

    /// Whether resource `name` read the ambient clock directly or via
    /// module-sticky clock taint (LLP 1195.000 D2.2, D2.5).
    pub fn resource_reads_clock(&self, name: &str) -> bool {
        self.resource_index(name)
            .is_some_and(|i| self.resource_ambient_taint(i).0)
    }
}

impl<D: DataSource> Runner<D> {
    /// Release each compiled resource value that nothing outside the
    /// runner holds any more (`crate::held`): a live answer replaced it on
    /// screen, or a source adopted it and answers its edits another way.
    /// The plan's bytes stay; a later read decodes them again. After an
    /// update, when what the tree shows is what it last saw.
    pub(super) fn release_compiled(&mut self) {
        let declared = self.plan.resources.len();
        let release_one = |runner: &mut Self, i: usize| {
            // Check read-only first so untouched rows do not record undo snapshots.
            let released = {
                let row = &runner.resources[i];
                let (Some(state), Some(read)) = (row.state.as_ref(), row.value.as_ref()) else {
                    return;
                };
                if !crate::held::Held::same(read, &state.value) {
                    return;
                }
                match state.value.released() {
                    Some(released) => released,
                    None => return,
                }
            };
            let row = &mut runner.resources[i];
            // Every copy must go, or the value stays: the settled state and
            // what expressions read share one cell (settle_pass).
            row.state.as_mut().expect("checked").value = released.clone();
            row.value = Some(released.clone());
            if let Some(tree) = runner.tree.as_mut() {
                tree.release_resource(i, &released);
            }
        };
        for i in 0..declared {
            release_one(self, i);
        }
        // Only child-owned runtime rows can carry compiled `row.initial` values;
        // keyed-family members never have compiled initial bytes.
        if let Some(settled) = self.settled.as_ref() {
            if !settled.live_owned.is_empty() {
                let live_owned = settled.live_owned.clone();
                for i in live_owned {
                    release_one(self, i);
                }
            }
        } else {
            for i in declared..self.resources.len() {
                if self.resources[i].owned.is_some() {
                    release_one(self, i);
                }
            }
        }
    }

    /// Hand resource `i`'s source the compiled value it just took, with the
    /// arguments the bake answered it for (LLP 1027 D11): the one decoded
    /// copy, shared.
    pub(super) fn adopt_one(&mut self, i: usize) {
        let row = self.resource_row(i);
        let (Ok(Value::List(args)), Some(state)) = (
            Value::from_bytes(self.plan.bytes(row.initial_args)),
            self.resources[i].state.as_ref(),
        ) else {
            return;
        };
        self.data.adopt(
            self.plan.str(row.source),
            &args,
            state.value.get(&self.plan),
        );
    }

    /// Resource `i`'s answer now. Outside its shape it fails the resource
    /// with `shape`, as a TypeScript source's answer does: the commit that
    /// asked stands, and the resource keeps what it showed, whose shape was
    /// checked when it was taken. A runner-owned source's answer outside its
    /// shape is the runner's own fault and refuses the commit.
    pub(super) fn shaped_answer(&self, i: usize, value: Value) -> Result<Answer, RunnerError> {
        let Err(refusal) = self.check_shape(i, &value) else {
            return Ok(Answer::Now(value));
        };
        if exact_plan::runner_owned_source(self.plan.str(self.resource_row(i).source)) {
            return Err(refusal);
        }
        Err(RunnerError::Data {
            resource: self.plan.str(self.resource_row(i).name).to_string(),
            error: crate::failure::Failure::of(&refusal).into(),
        })
    }

    pub(super) fn seed_fault(
        &mut self,
        i: usize,
        fail: Option<(Vec<Value>, Failure)>,
        value_fault: bool,
    ) {
        let r = &mut self.resources[i];
        (r.source_fault_value, r.fault_row) = (value_fault, true);
        if let Some((fa, why)) = fail {
            (r.failed_args, r.failed_why, r.source_fault_failure) = (Some(fa), Some(why), true);
        }
    }

    pub(super) fn clear_failed(&mut self, i: usize) {
        self.resources[i].failed_args = None;
        self.resources[i].source_fault_failure = false;
    }

    pub(super) fn clear_resource_readers(&mut self, i: usize) {
        let r = &self.resources[i];
        if r.store_reader
            || r.fact_reader
            || r.ask_fact_reader
            || r.reads_known
            || !matches!(r.secret_reads, crate::StoreReadSet::None)
        {
            let r = &mut self.resources[i];
            r.store_reader = false;
            r.fact_reader = false;
            r.ask_fact_reader = false;
            r.secret_reads = crate::StoreReadSet::None;
            r.reads_known = false;
        }
    }

    pub(super) fn finish_settled_fault(&mut self, i: usize, clear: bool) {
        self.source_fault_ask = None;
        if clear && self.resources[i].source_fault_value {
            self.resources[i].source_fault_value = false;
        }
    }

    /// What a resource shows while its source hasn't answered and nothing
    /// is kept (LLP 1048.003 D6): its declared placeholder row's value this
    /// pass, or a list's or an option's empty value.
    pub(super) fn placeholder(
        &self,
        i: usize,
        row: &exact_plan::ResourcesRow,
        resources: &[Option<Held>],
    ) -> Option<Value> {
        match row.placeholder {
            Some(p) => resources[p.0 as usize]
                .as_ref()
                .map(|h| h.get(&self.plan).clone()),
            // @ref LLP 1054.000.002 D1/D3 — a declared `else empty(…)`, or
            // the type's zero.
            None if row.placeholder_value.len > 0 => {
                Value::from_bytes(self.plan.bytes(row.placeholder_value)).ok()
            }
            // A declared `else source()` row must answer now once ready: no zero hides one.
            None if self.is_placeholder_row(i) && self.source_ready(self.plan.str(row.source)) => {
                None
            }
            None => zero(&self.plan, row.ty),
        }
    }

    /// A store reader whose build-time answer, the bake's empty store's,
    /// is passed over for its declared placeholder: before its source is
    /// ready, at a launch whose store held granted secrets the bake never
    /// saw (LLP 1027 D4, approved 2026-10-10). Without an `else` it stands.
    pub(super) fn secrets_unseen(
        &self,
        i: usize,
        row: &exact_plan::ResourcesRow,
        resources: &[Option<Held>],
        ready: bool,
    ) -> bool {
        !ready
            && self.resources[i].store_reader
            && row.placeholder.map_or(row.placeholder_value.len > 0, |p| {
                resources[p.0 as usize].is_some()
            })
            && self.store.opened_with_secrets()
    }

    /// Whether resource `i` is another's `else` row (LLP 1048.003 D6).
    pub(super) fn is_placeholder_row(&self, i: usize) -> bool {
        self.resource_rows()
            .any(|r| r.placeholder.is_some_and(|p| p.0 as usize == i))
    }

    /// A resource whose source answers later with nothing to show: no
    /// answer kept for its arguments and no placeholder (LLP 1048.003 D6).
    pub(super) fn unanswerable(&self, i: usize) -> RunnerError {
        let name = self.plan.str(self.resource_row(i).name);
        let owner = self
            .resource_rows()
            .find(|r| r.placeholder.is_some_and(|p| p.0 as usize == i));
        let (resource, message) = match owner {
            Some(owner) => (
                self.plan.str(owner.name),
                "its placeholder answers later; a placeholder answers now".to_string(),
            ),
            None => (
                name,
                format!("answers later, with nothing kept for these arguments: declare a placeholder, `resource {name} = … else source()`"),
            ),
        };
        RunnerError::Data {
            resource: resource.to_string(),
            error: DataError::Unavailable(message),
        }
    }

    /// Keep a rendered page's answer pending until an unready source can ask
    /// (LLP 1048.000 D6, LLP 1161.002 D2).
    pub(super) fn keep_page_answer(
        &self,
        i: usize,
        state: Option<&ResourceState>,
        hold: bool,
        launch: bool,
        ready: bool,
    ) -> bool {
        !hold
            && !launch
            && !ready
            && !self.answers_unready(self.plan.str(self.resource_row(i).source))
            && state.is_some_and(|s| s.from_page && !s.placeholder)
    }

    /// What resource `i` shows while pending, failed, unready or projecting.
    pub(super) fn stand_in(
        &self,
        i: usize,
        args: &[Value],
        state: Option<&ResourceState>,
        resources: &[Option<Held>],
        keep_state: bool,
        compiled: bool,
    ) -> Option<StandIn> {
        if let Some(s) = state.filter(|_| keep_state) {
            let value = if s.placeholder && self.resource_row(i).placeholder.is_some() {
                self.placeholder(i, self.resource_row(i), resources)
                    .map_or_else(|| s.value.clone(), Held::new)
            } else {
                s.value.clone()
            };
            return Some((value, s.placeholder, s.args.clone(), s.answered_for.clone()));
        }
        let row = self.resource_row(i);
        let b = |r| Value::from_bytes(self.plan.bytes(r)).ok();
        let eq = compiled
            && !self.declines_compiled(self.plan.str(row.source))
            && row.initial.len > 0
            && b(row.initial_args) == Some(Value::list(args.to_vec()));
        let (value, placeholder) = match eq.then(|| b(row.initial)).flatten() {
            Some(v) => (Held::compiled(v, row.initial), false),
            None => (Held::new(self.placeholder(i, row, resources)?), true),
        };
        Some((value, placeholder, args.to_vec(), None))
    }
}

pub(super) type StandIn = (Held, bool, Vec<Value>, Option<Vec<Value>>);
