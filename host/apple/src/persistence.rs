//! Failed store writes remain owed until persisted or superseded by a peer's.
//! Report each pending name once, even when later commits retry it.
use super::*;

impl<D: DataSource> Host<D> {
    /// Persist after the runner commits. I/O failures belong in the journal;
    /// they cannot refuse work the runner has already committed.
    pub(super) fn persist(&mut self) {
        let mut changed = self.runner.data().take_storage_changed();
        if let Some(store) = &self.secrets {
            store.retry_failed();
        }
        for line in self.kept_failures() {
            self.store_failure(line);
        }
        let mut writes = self.runner.take_store_writes();
        writes.retain(|write| {
            let window = write.name.starts_with(exact_runner::Store::WINDOW_STATE);
            self.window_state_changed |= window;
            !window
        });
        if self.secrets.is_none() {
            if changed {
                self.stored = true;
                if let Some(publish) = self.widget_changed {
                    publish(self.runner.data_ref().app_id());
                }
            }
            return;
        }
        for write in writes {
            if !write.name.starts_with(exact_runner::Store::KEPT)
                && !write.name.starts_with(exact_runner::Store::STATE)
            {
                if let Some(preloads) = &self.preloads {
                    preloads.drop_secret(&write.name);
                }
            }
            self.pending_store_stamps.remove(&write.name);
            self.reported_store_failures.remove(&write.name);
            if write.durable {
                self.pending_store_writes
                    .retain(|pending| pending.name != write.name);
                self.pending_store_bases.remove(&write.name);
                if !write.name.starts_with(exact_runner::Store::KEPT) {
                    changed = true;
                }
                continue;
            }
            if let Some(stamp) = self
                .secrets
                .as_ref()
                .and_then(|store| store.stamp(&write.name))
            {
                self.pending_store_stamps.insert(write.name.clone(), stamp);
            }
            if let Some(pending) = self
                .pending_store_writes
                .iter_mut()
                .find(|w| w.name == write.name)
            {
                *pending = write;
            } else {
                self.pending_store_writes.push(write);
            }
        }
        let mut disk = None;
        for write in std::mem::take(&mut self.pending_store_writes) {
            let stamp = self.pending_store_stamps.remove(&write.name);
            let store = self.secrets.as_ref().expect("checked above");
            if let Err(error) = store.write_stamped(&write, stamp.as_ref()) {
                if let Some(stamp) = stamp {
                    self.pending_store_stamps.insert(write.name.clone(), stamp);
                }
                if !self.pending_store_bases.contains_key(&write.name) {
                    // The disk's bytes at the first failure: a refresh that
                    // reads them again finds no peer write since.
                    let read = disk.get_or_insert_with(|| store.snapshot(Vec::new()));
                    if read.complete {
                        let base = read.values.iter().find(|(name, _)| name == &write.name);
                        self.pending_store_bases
                            .insert(write.name.clone(), base.map(|(_, value)| value.clone()));
                    }
                }
                if self.reported_store_failures.insert(write.name.clone()) {
                    self.store_failure(format!("store {} failed: {error}", write.name));
                }
                self.pending_store_writes.push(write);
            } else {
                self.reported_store_failures.remove(&write.name);
                self.pending_store_bases.remove(&write.name);
                if !write.name.starts_with(exact_runner::Store::KEPT) {
                    changed = true;
                }
            }
        }
        if changed {
            self.stored = true;
            if let Some(publish) = self.widget_changed {
                publish(self.runner.data_ref().app_id());
            }
        }
    }

    fn store_failure(&mut self, line: String) {
        self.runner.log(line);
    }

    /// Carries owed store writes across a state-preserving reload so failed
    /// disk writes remain pending and are retried instead of silently forgotten.
    pub(crate) fn carry_pending_store_writes(&mut self, from: &mut Self) {
        if from.pending_store_writes.is_empty() {
            return;
        }
        for write in std::mem::take(&mut from.pending_store_writes) {
            if !self
                .pending_store_writes
                .iter()
                .any(|w| w.name == write.name)
            {
                if let Some(stamp) = from.pending_store_stamps.remove(&write.name) {
                    self.pending_store_stamps.insert(write.name.clone(), stamp);
                }
                if let Some(base) = from.pending_store_bases.remove(&write.name) {
                    self.pending_store_bases.insert(write.name.clone(), base);
                }
                if from.reported_store_failures.remove(&write.name) {
                    self.reported_store_failures.insert(write.name.clone());
                }
                self.pending_store_writes.push(write);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{KeptStore, Platform};
    use exact_kernel::MonospaceMeasurer;
    use exact_runner::{DataError, Value};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    #[test]
    fn kept_cache_writes_do_not_mark_stored_or_trigger_widget_replication() {
        static WIDGET_NOTICES: AtomicUsize = AtomicUsize::new(0);
        fn notice(_: &str) {
            WIDGET_NOTICES.fetch_add(1, Ordering::SeqCst);
        }

        struct KeptSource {
            ready: bool,
        }
        impl DataSource for KeptSource {
            fn grants(&self) -> &str {
                "secret.keep favourite"
            }
            fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
                unreachable!()
            }
            fn ready(&self) -> bool {
                self.ready
            }
            fn activate(&mut self) -> Result<(), DataError> {
                self.ready = true;
                Ok(())
            }
            fn answer(
                &mut self,
                store: &mut exact_runner::Store,
                _: &str,
                _: &[Value],
            ) -> Result<exact_runner::Answer, DataError> {
                store.get("favourite");
                Ok(exact_runner::Answer::Now(Value::record(vec![Value::str(
                    "cached",
                )])))
            }
        }

        let plan = contract::compile(
            "shape Text\n  value: string\ncomponent App\n  state count = 0 persist\n  resource favourite = favourite() as shape Text\n  action inc\n    count = count + 1\n  view\n    column\n      text favourite.value\n      button \"Inc\" testId=\"inc\" press=inc\n",
        )
        .unwrap()
        .encode();
        crate::store::PLATFORM
            .with(|p| *p.borrow_mut() = Some(Arc::new(ibex2::secrets::MemoryStore::new())));
        let bindings = crate::store::endow("secret.keep favourite").unwrap();
        crate::store::PLATFORM.with(|p| *p.borrow_mut() = None);
        let platform = Platform::of(&bindings);

        let (mut host, boot_json) = Host::boot_stored(
            &plan,
            KeptSource { ready: false },
            Box::new(MonospaceMeasurer::default()),
            300.0,
            200.0,
            None,
            platform.snapshot(Vec::new()).values,
            Some(platform.clone()),
        )
        .unwrap();
        host.widget_changed = Some(notice);

        let before = WIDGET_NOTICES.load(Ordering::SeqCst);
        let batch: serde_json::Value = serde_json::from_str(&host.activate_data()).unwrap();
        crate::store::flush_kept();
        assert!(
            platform
                .snapshot(Vec::new())
                .values
                .iter()
                .any(|(name, _)| name.starts_with(exact_runner::Store::KEPT)),
            "kept answer still persists to storage"
        );
        assert_ne!(
            batch["stored"], true,
            "exact.kept.* writes must not set batch.stored: {batch}"
        );
        assert_eq!(
            WIDGET_NOTICES.load(Ordering::SeqCst),
            before,
            "exact.kept.* writes must not notify widgets or replication"
        );

        // Persisted app state writes still set batch.stored and notify widgets.
        let boot: serde_json::Value = serde_json::from_str(&boot_json).unwrap();
        let button_id = boot["ops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|op| op["op"] == "create" && op["props"]["testId"] == "inc")
            .and_then(|op| op["id"].as_u64())
            .expect("Inc button") as u32;
        let pressed: serde_json::Value =
            serde_json::from_str(&host.dispatch(button_id, Event::Press)).unwrap();
        assert_eq!(
            pressed["stored"], true,
            "persisted state sets batch.stored: {pressed}"
        );
        assert_eq!(WIDGET_NOTICES.load(Ordering::SeqCst), before + 1);
    }
}
