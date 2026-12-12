use super::{DataError, Store, StoreCheckpoint};

pub(crate) struct WorkerReply {
    store: StoreCheckpoint,
    announced: usize,
    sockets: usize,
    answer_sockets: usize,
}

impl Store {
    /// Open a checkpoint (the last one's undo entries are no longer needed).
    pub(crate) fn checkpoint(&mut self) -> StoreCheckpoint {
        self.undo.clear();
        self.undo_changed.clear();
        self.savepoint()
    }

    pub(crate) fn savepoint(&self) -> StoreCheckpoint {
        StoreCheckpoint {
            revision: self.revision,
            writes: self.writes.len(),
            undo: self.undo.len(),
            undo_changed: self.undo_changed.len(),
        }
    }

    /// Put back every entry written since `c`, newest first.
    pub(crate) fn restore(&mut self, c: StoreCheckpoint) {
        debug_assert!(c.undo <= self.undo.len() && c.undo_changed <= self.undo_changed.len());
        for (name, old) in self.undo.drain(c.undo..).rev() {
            match old {
                Some(value) => self.values.insert(name, value),
                None => self.values.remove(&name),
            };
        }
        for (id, old_rev) in self.undo_changed.drain(c.undo_changed..).rev() {
            let cur = self.changed_at[id];
            if cur > 0 {
                let removed = self.changed_by_rev.remove(&(cur, id));
                debug_assert!(removed);
            }
            self.changed_at[id] = old_rev;
            if old_rev > 0 {
                let inserted = self.changed_by_rev.insert((old_rev, id));
                debug_assert!(inserted);
            }
        }
        self.revision = c.revision;
        self.writes.truncate(c.writes);
        debug_assert!(self
            .changed_by_rev
            .last()
            .is_none_or(|&(rev, _)| rev <= c.revision));
        debug_assert_eq!(
            self.changed_at.iter().filter(|&&rev| rev > 0).count(),
            self.changed_by_rev.len()
        );
    }

    pub(crate) fn start_worker_reply(&mut self, dispatched: Option<u64>) -> Option<WorkerReply> {
        debug_assert!(self.worker_changes.is_empty());
        let revision = dispatched.filter(|&revision| revision != self.revision)?;
        debug_assert!(revision < self.revision);
        self.worker_changes.extend(
            self.granted_index
                .iter()
                .filter(|&(_, &id)| self.changed_at[id] > revision)
                .map(|(name, _)| name.clone()),
        );
        (!self.worker_changes.is_empty()).then(|| WorkerReply {
            store: self.savepoint(),
            announced: self.announced.borrow().len(),
            sockets: self.sockets.len(),
            answer_sockets: self.answer_sockets.len(),
        })
    }

    /// Validate a worker envelope after recording its reads, before applying its writes.
    pub fn check_worker_reads(&self) -> Result<(), DataError> {
        if !self.secret_reads.borrow().intersects(&self.worker_changes) {
            return Ok(());
        }
        Err(DataError::Unavailable(
            "a worker read a secret that changed before its reply could land".into(),
        ))
    }

    pub(crate) fn finish_worker_reply(
        &mut self,
        before: Option<WorkerReply>,
    ) -> Result<(), DataError> {
        let Some(before) = before else {
            debug_assert!(self.worker_changes.is_empty());
            return Ok(());
        };
        let valid = self.check_worker_reads();
        self.worker_changes.clear();
        // A linked source can implement its own turn protocol. Its parse uses
        // the live Store inside this same settlement transaction.
        if valid.is_err() {
            self.restore(before.store);
            self.announced.get_mut().truncate(before.announced);
            self.sockets.truncate(before.sockets);
            self.answer_sockets.truncate(before.answer_sockets);
            self.turn = Default::default();
        }
        valid
    }
}
