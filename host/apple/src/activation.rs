//! Deferred data activation after first pixel. A source still loading its
//! executable image answers pending and wakes the session when it can answer.
use super::*;
use exact_kernel::CommitReceipt;

impl<D: DataSource> Host<D> {
    pub(crate) fn launch_store_pending(&self) -> bool {
        self.store_refresh_pending
            || self
                .launch_store
                .as_ref()
                .is_some_and(|store| store.pending())
    }

    /// Take the mark a launch function's durable write left. The write reached the
    /// store without a runner store write, so the batch that adopts it says
    /// `stored`: the presenter relays that to whatever replicates the store.
    pub(crate) fn take_launch_store_change(&mut self) -> bool {
        let changed = self
            .launch_store
            .as_ref()
            .is_some_and(|store| store.take_changed());
        self.stored |= changed;
        changed
    }

    /// The common post-pixel activation order for committed sources.
    pub(crate) fn activate_source(source: &mut D) -> Result<(), exact_runner::DataError> {
        Self::configure_storage(source)?;
        source.activate()
    }

    /// Activate the source (a TypeScript module evaluates its top level
    /// here) without committing, so the presenter can run this on the owner
    /// thread while its own thread stays free, then commit with
    /// `activate_data`. A source this makes able to answer is held until
    /// that commit (`Runner::hold_source`). Does nothing once activated, or
    /// while the source is still loading its image: `activate_data` answers
    /// pending then.
    pub fn prepare_data(&mut self) {
        if self.data_activated || self.source_prepared.is_some() {
            return;
        }
        if !matches!(self.runner.data_ref().preload(), Ok(true)) {
            return;
        }
        let answered = self.runner.data_ref().ready();
        let prepared = Self::activate_source(self.runner.data()).map_err(|e| format!("{e:?}"));
        if !answered && prepared.is_ok() && self.runner.data_ref().ready() {
            self.runner.hold_source();
            self.source_held_for_activation = true;
        }
        self.source_prepared = Some(prepared);
    }

    /// Whether `prepare_data` evaluates a TypeScript module on this thread,
    /// so the presenter may post it from the first draw's own callback (LLP
    /// 1027.008 D1, D3). A Rust source's activation runs no module, and a
    /// worker-placed module's engine is made on its worker when it
    /// activates: both take the path after the main thread's first turn. So
    /// does a module that keeps documents (on a Mac): its engine opens its
    /// storage session with the document owner when it loads, after the
    /// kept documents are restored. A source with a native slot is one that
    /// has a TypeScript module: only TypeScript calls `native`.
    pub fn evaluates_from_draw(&self) -> bool {
        let data = self.runner.data_ref();
        data.native().is_some()
            && data.placement() == exact_runner::Placement::Main
            && !crate::documents::keeps(data.grants())
    }

    /// Load deferred app logic only after the presenter reports first pixel.
    pub fn activate_data(&mut self) -> String {
        if self.take_launch_store_change() {
            self.store_refresh_pending = true;
        }
        if self.data_activated {
            return self.refresh_store_after(!self.store_refresh_pending);
        }
        match self.runner.data_ref().preload() {
            Ok(false) => {
                self.preload_wake.ask(self.runner.data_ref());
                return self.quiet_reply("\"pending\":true");
            }
            Err(error) => {
                self.activation_failed = true;
                return self.commit(&[], Some(format!("prepare data: {error:?}")));
            }
            Ok(true) => {}
        }
        let (activated, deferred) = match self.source_prepared.take() {
            Some(prepared) => (prepared, self.source_held_for_activation),
            None => {
                let answered = self.runner.data_ref().ready();
                let activated =
                    Self::activate_source(self.runner.data()).map_err(|e| format!("{e:?}"));
                let deferred = !answered && activated.is_ok() && self.runner.data_ref().ready();
                (activated, deferred)
            }
        };
        if let Err(error) = activated {
            self.source_held_for_activation = false;
            self.activation_failed = true;
            return self.commit(&[], Some(format!("activate data: {error}")));
        }
        self.activation_failed = false;
        self.data_activated = true;
        self.store_activation_pending = true;
        let mut changed = exact_runner::StoreChange {
            any: false,
            read: std::mem::take(&mut self.pre_activation_store_read),
        };
        let mut error = None;
        if self.store_refresh_pending {
            if let Some(read) = self.read_shared_store(false) {
                match self.runner.adopt_store(read.values.clone()) {
                    Ok(adopted) => {
                        changed.any |= adopted.any;
                        changed.read |= adopted.read;
                        self.store_read_finished(read);
                    }
                    Err(refused) => error = Some(format!("store changed: {refused:?}")),
                }
            }
        }
        // Adoption never asks. Even a refused read must reach data_ready,
        // including the mutations queued before first pixel.
        let receipt = match self.runner.data_ready_after_store(changed) {
            Ok(receipt) => {
                self.source_held_for_activation = false;
                self.store_activation_pending = !self.runner.data_ref().ready();
                receipt
            }
            Err(refused) => {
                // Only a session with a shared store retries `data_ready_after_store`
                // through `refresh_store_after`; re-hold a deferred source until that
                // retry succeeds, and never hold a session that will not retry.
                self.source_held_for_activation = deferred && self.secrets.is_some();
                if self.source_held_for_activation {
                    self.runner.hold_source();
                }
                error = Some(format!("data ready: {refused:?}"));
                None
            }
        };
        self.store_commit(receipt, error, false)
    }

    /// A moved counter always reads every endowed name, including own writes.
    pub fn refresh_store(&mut self) -> String {
        self.refresh_store_after(false)
    }

    /// An unchanged counter may retry just the kept names the cap omitted.
    pub(crate) fn refresh_store_after(&mut self, retry_only: bool) -> String {
        if self.secrets.is_none() {
            return self.quiet_reply("\"unchanged\":true");
        }
        if !self.data_activated {
            // A declared source never waits for the data module (LLP 1162.001 D4):
            // apply peer writes now so declared store readers ask at once, while
            // unready module readers stay deferred for `data_ready_after_store`.
            if self.runner.plan().fetches.is_empty() {
                self.store_refresh_pending = true;
                self.store_activation_pending = true;
                return self.store_commit(None, None, true);
            }
            let read = self.read_shared_store(retry_only).expect("endowed store");
            return match self.runner.store_changed(
                read.values.clone(),
                exact_plan::PersistScope::App,
                None,
            ) {
                Ok(receipt) => {
                    self.store_read_finished(read);
                    self.pre_activation_store_read |= receipt.is_some();
                    self.store_activation_pending = true;
                    self.store_commit(receipt, None, true)
                }
                Err(error) => {
                    self.store_refresh_pending = true;
                    self.store_activation_pending = true;
                    self.store_commit(None, Some(format!("store changed: {error:?}")), false)
                }
            };
        }
        let read = self.read_shared_store(retry_only).expect("endowed store");
        let result = if self.store_activation_pending {
            // A different store receipt cannot discharge the owed data_ready.
            self.runner
                .adopt_store(read.values.clone())
                .and_then(|change| self.runner.data_ready_after_store(change))
        } else {
            // A refresh names no key: the shared store publishes only a counter. So a slot
            // showing a value too large to store misses a peer's store-then-forget of its key
            // between two refreshes, since both reads find it absent.
            self.runner
                .store_changed(read.values.clone(), exact_plan::PersistScope::App, None)
        };
        match result {
            Ok(receipt) => {
                self.store_read_finished(read);
                self.source_held_for_activation = false;
                self.store_activation_pending = !self.runner.data_ref().ready();
                self.store_commit(receipt, None, true)
            }
            Err(error) => {
                self.store_refresh_pending = true;
                if self.store_activation_pending && self.source_held_for_activation {
                    self.runner.hold_source();
                }
                self.store_commit(None, Some(format!("store changed: {error:?}")), false)
            }
        }
    }

    fn read_shared_store(&self, retry_only: bool) -> Option<crate::store::StoreRead> {
        let store = self.secrets.as_ref()?;
        let previous = self.runner.store().snapshot();
        let mut read = if retry_only && !self.store_retry_names.is_empty() {
            store.retry_snapshot(previous, &self.store_retry_names)
        } else {
            store.snapshot(previous)
        };
        // A name the disk still holds as it was when its write failed has no
        // peer write to adopt: the session keeps the value it still owes.
        for write in &self.pending_store_writes {
            let unavailable = format!("{}{}", exact_runner::Store::UNAVAILABLE, write.name);
            if read.values.iter().any(|(name, _)| name == &unavailable) {
                continue;
            }
            let held = read.values.iter().position(|(name, _)| name == &write.name);
            let on_disk = held.map(|i| &read.values[i].1);
            if self
                .pending_store_bases
                .get(&write.name)
                .map(Option::as_ref)
                != Some(on_disk)
            {
                continue;
            }
            match (held, &write.value) {
                (Some(i), Some(value)) => read.values[i].1 = value.clone(),
                (Some(i), None) => drop(read.values.remove(i)),
                (None, Some(value)) => read.values.push((write.name.clone(), value.clone())),
                (None, None) => {}
            }
        }
        Some(read)
    }

    fn store_read_finished(&mut self, read: crate::store::StoreRead) {
        // An accepted peer value supersedes the local value still owed to disk.
        self.pending_store_writes.retain(|write| {
            let unavailable = format!("{}{}", exact_runner::Store::UNAVAILABLE, write.name);
            if read.values.iter().any(|(name, _)| name == &unavailable) {
                return true;
            }
            let retained = read
                .values
                .iter()
                .find(|(name, _)| name == &write.name)
                .map(|(_, value)| value.as_slice())
                == write.value.as_deref();
            if !retained {
                self.reported_store_failures.remove(&write.name);
                self.pending_store_bases.remove(&write.name);
            }
            retained
        });
        self.store_refresh_pending = !read.complete || !read.omitted.is_empty();
        self.store_retry_names = if read.complete {
            read.omitted
        } else {
            Vec::new()
        };
        if self.store_refresh_pending {
            self.runner
                .log("store changed: incomplete read; will retry");
        }
    }

    fn store_commit(
        &mut self,
        receipt: Option<CommitReceipt>,
        error: Option<String>,
        allow_unchanged: bool,
    ) -> String {
        if allow_unchanged && receipt.is_none() && error.is_none() {
            // A store write this session does not read is still one to relay.
            let stored = if std::mem::take(&mut self.stored) {
                ",\"stored\":true"
            } else {
                ""
            };
            return self.quiet_reply(&format!(
                "\"unchanged\":true{stored},\"storeReadPending\":{},\"storeActivationPending\":{}",
                self.store_refresh_pending, self.store_activation_pending
            ));
        }
        let mut batch = Batch::new();
        batch.store_status = Some((self.store_refresh_pending, self.store_activation_pending));
        let receipts: Vec<_> = receipt
            .into_iter()
            .map(|receipt| Timed {
                at_ms: self.now_ms,
                receipt,
            })
            .collect();
        self.commit_into(&receipts, error, batch)
    }

    /// Every non-busy reply states the session's next deadline; its absence
    /// means the app has no timer.
    fn quiet_reply(&self, fields: &str) -> String {
        use std::fmt::Write as _;
        debug_assert!(!fields.is_empty());
        let deadline = self.route_overflow_due(self.runner.timer_due_ms());
        let native = self
            .runner
            .uses_native_timers()
            .then(|| self.runner.native_timers());
        let mut out = String::with_capacity(fields.len() + 64);
        out.push_str("{\"ops\":[],");
        out.push_str(fields);
        let timers = crate::batch::write_timer_schedule_json(&mut out, deadline, native.as_deref());
        let _ = write!(out, ",\"timers\":{timers}}}");
        out
    }
}

/// The process's app-wide module state, which every session shares: an
/// embedder's sessions are one app (LLP 1133.004 §7, `"scope": "app"`).
pub(super) fn app_state() -> exact_runner::AppState {
    static STATE: std::sync::OnceLock<exact_runner::AppState> = std::sync::OnceLock::new();
    STATE.get_or_init(Default::default).clone()
}
