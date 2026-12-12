//! Which of a turn's writes stand whatever the commit that lands them does.
//! A browser runs a TypeScript answer's code after an `await` outside every
//! commit, so what that code writes is kept when the commit is refused, and
//! asks the name's failed readers again (LLP 1146 §2.3). The executors say
//! which writes those are; the runner keeps them (`module_work.rs`).
use super::{Store, StoreError, StoreWrite};

/// What the executor running a turn said of its writes; each `take_` reads
/// it once, for the next turn to say again.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Turn {
    /// Every write of the turn stands ([`Store::stand_writes`]).
    stand: bool,
    /// Where the turn went on past its answer's first `await`, as
    /// `(revision, writes)` ([`Store::continue_answer`]).
    continued: Option<(u64, usize)>,
    /// How many entries the open transaction's undo held there: what it had
    /// written before that `await`.
    undo_at_continue: usize,
    /// Past that `await` the turn read what the open transaction wrote
    /// before it ([`Store::take_read_uncommitted`]).
    read_uncommitted: std::cell::Cell<bool>,
    /// How many of its writes bring the store to what a lease read, which
    /// are not its answer's ([`Store::sync_leased`]).
    synced: usize,
}

impl Store {
    /// Every write of the turn being run stands, even when the commit that
    /// lands its answer is refused. A TypeScript executor says this of each
    /// turn it resumes; a Rust source's `parse` writes inside that commit
    /// (LLP 1018 D1). A first turn run at dispatch says it when the commit
    /// that asked would have stood had the turn run inline: its answer failed
    /// only its resource or went over its budget (LLP 1027.000 D3;
    /// `exact-data`'s `envelope::first_turn`). The turn says it of itself, so
    /// it is not one of the [`super::CallFacts`] a store made for the call
    /// copies.
    pub fn stand_writes(&mut self) {
        self.turn.stand = true;
    }

    /// Whether every write of the turn just run stands
    /// ([`Store::stand_writes`]); the next turn says so for itself.
    pub fn take_stand_writes(&mut self) -> bool {
        std::mem::take(&mut self.turn.stand)
    }

    /// The turn being run goes on past its answer's first `await` from here.
    /// A browser runs what follows outside every commit, so what it writes
    /// stands whatever the commit that lands it does, and a name it writes
    /// asks that name's failed readers again. An answer's first turn says so
    /// where that `await` falls, or at its end when none did: what it wrote
    /// before is the asking commit's, which leaves a failure standing. A turn
    /// that never says so asks them for every write (a resumed turn, a Rust
    /// `parse`). The first word in a turn counts.
    pub fn continue_answer(&mut self) {
        if self.turn.continued.is_none() {
            self.turn.continued = Some((self.revision, self.writes.len()));
            self.turn.undo_at_continue = self.undo.len();
            self.turn.read_uncommitted.set(false);
        }
    }

    /// Where the turn just run went on past its answer's first `await`
    /// ([`Store::continue_answer`]): the revision then, and how many writes
    /// the store had recorded.
    pub fn take_continued(&mut self) -> Option<(u64, usize)> {
        self.turn.continued.take()
    }

    /// The turn being run read `name` (`None`: every name). Past its answer's
    /// first `await`, a read of what the open transaction wrote before that
    /// `await` is a read of what a refusal of it undoes: a browser runs that
    /// code after the commit, against the store as the commit left it.
    pub(super) fn turn_read(&self, name: Option<&str>) {
        if self.turn.continued.is_some() && !self.turn.read_uncommitted.get() {
            // (`take`: a checkpoint may have cleared the undo since an untaken mark)
            let mut before = self.undo.iter().take(self.turn.undo_at_continue);
            if before.any(|(n, _)| name.is_none_or(|name| n == name)) {
                self.turn.read_uncommitted.set(true);
            }
        }
    }

    /// Whether the turn just run read, past its answer's first `await`, what
    /// the open transaction wrote before it ([`Store::continue_answer`]). A
    /// write it then made may carry what a refusal undoes, so a refusal
    /// undoes that write too (the runner's `rewrite_continued`). Each mark
    /// starts afresh.
    pub fn take_read_uncommitted(&self) -> bool {
        self.turn.read_uncommitted.take()
    }

    /// [`Store::set`] of the value `name` already keeps. Past an answer's
    /// first `await` it is a write: a browser makes it after the commit that
    /// lands it, against the store as that commit left it, which a refusal
    /// may have put back ([`Store::rewrite`]). So is one in a turn whose
    /// executor said, before it wrote, that its writes stand (a resumed
    /// turn): a worker's turn writes a snapshot of the store, and its writes
    /// are made again in the live store, which may hold another value by
    /// then. It changes no revision, so it asks no reader again unless it
    /// changes the store it is made in.
    pub(super) fn unchanged_write(&mut self, name: &str, value: &str) {
        if self.turn.stand || self.turn.continued.is_some() {
            self.writes.push(StoreWrite {
                durable: false,
                name: name.to_string(),
                value: Some(value.into()),
            });
        }
    }

    /// Bring `name` to what its lease read (`None`: nothing kept), as the
    /// lease's holder starts, or as its armed callback fails (LLP 1146 D5).
    /// The write is durable, the lease's own, and not its answer's:
    /// asking the answer again brings the store there again, so it does not
    /// make a turn over its budget fail at once. It is one write.
    pub fn sync_leased(&mut self, name: &str, value: Option<&str>) -> Result<(), StoreError> {
        let before = self.writes.len();
        match value {
            Some(value) => self.set_durable(name, value)?,
            None => self.forget_durable(name)?,
        }
        debug_assert_eq!(self.writes.len(), before + 1, "a lease's sync is one write");
        self.turn.synced += 1;
        Ok(())
    }

    /// How many of the writes of the turn just run brought the store to what
    /// a lease read ([`Store::sync_leased`]); the next turn counts its own.
    pub fn take_synced(&mut self) -> usize {
        std::mem::take(&mut self.turn.synced)
    }

    /// `writes` of the writes just applied from another store's turn were
    /// lease syncs there ([`Store::sync_leased`]): `exact-data`'s envelope.
    pub fn count_synced(&mut self, writes: usize) {
        debug_assert!(writes <= self.writes.len());
        self.turn.synced += writes;
    }

    /// Make `write` again once a refused transaction has put the store back
    /// to before it: a write past an answer's first `await`, which stands
    /// whatever that transaction does ([`Store::continue_answer`]).
    pub(crate) fn rewrite(&mut self, write: &StoreWrite) -> Result<(), StoreError> {
        debug_assert!(
            !Store::is_kept(&write.name),
            "an answer's write, never one of the runner's own names"
        );
        let name = write.name.as_str();
        // An answer writes text (`Store::set`); only the runner's names hold bytes.
        let value = (write.value.as_deref())
            .map(|value| std::str::from_utf8(value).expect("an answer's write is text"));
        match (value, write.durable) {
            (Some(value), false) => self.set(name, value),
            (Some(value), true) => self.set_durable(name, value),
            (None, false) => self.forget(name),
            (None, true) => self.forget_durable(name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A write made again after a restore lands as it was first made, a
    /// removal and a durable write included, and changes the revision.
    #[test]
    fn a_write_made_again_lands_as_it_was_made() {
        let mut store = Store::new("secret.keep a\nsecret.keep b", []);
        let c = store.checkpoint();
        store.set("a", "1").unwrap();
        store.set_durable("b", "2").unwrap();
        store.forget("a").unwrap();
        let writes = store.writes().to_vec();
        store.restore(c);
        assert_eq!(
            (store.get("a"), store.get("b"), store.revision()),
            (None, None, 0)
        );
        for write in &writes {
            store.rewrite(write).unwrap();
        }
        assert_eq!((store.get("a"), store.get("b")), (None, Some("2")));
        assert_eq!(store.writes(), writes);
        assert_eq!(store.revision(), 3);
    }

    /// Past an answer's first `await`, keeping the value a name keeps is a
    /// write, which a restore to before the first one leaves to be made
    /// again; before it, it is none.
    #[test]
    fn past_the_first_await_an_unchanged_value_is_a_write() {
        let mut store = Store::new("secret.keep a", []);
        let c = store.checkpoint();
        store.set("a", "1").unwrap();
        store.set("a", "1").unwrap();
        assert_eq!(store.writes().len(), 1);
        store.continue_answer();
        store.set("a", "1").unwrap();
        assert_eq!((store.writes().len(), store.revision()), (2, 1));
        let (_, at) = store.take_continued().unwrap();
        let continued = store.writes()[at..].to_vec();
        store.restore(c);
        for write in &continued {
            store.rewrite(write).unwrap();
        }
        assert_eq!((store.get("a"), store.revision()), (Some("1"), 1));
    }

    /// In a turn whose writes stand, said before it writes, keeping the value
    /// a name keeps is a write too, as past an answer's first `await`.
    #[test]
    fn in_a_standing_turn_an_unchanged_value_is_a_write() {
        let mut store = Store::new("secret.keep a", [("a".into(), b"1".to_vec())]);
        store.set("a", "1").unwrap();
        assert!(store.writes().is_empty());
        store.stand_writes();
        store.set("a", "1").unwrap();
        assert_eq!((store.writes().len(), store.revision()), (1, 0));
    }

    /// Past an answer's first `await`, a read of what the open transaction
    /// wrote before it is told; a read of anything else is not, nor one of
    /// what the turn wrote past it. Each mark counts afresh.
    #[test]
    fn a_read_past_the_first_await_of_what_came_before_it_is_told() {
        let mut store = Store::new("secret.keep a\nsecret.keep b\nsecret.keep c", []);
        store.checkpoint();
        store.set("a", "1").unwrap();
        store.get("a");
        store.continue_answer();
        store.set("b", "2").unwrap();
        store.get("b");
        store.get("c");
        assert!(!store.take_read_uncommitted());
        store.get("a");
        assert!(store.take_read_uncommitted());
        store.take_continued();
        store.checkpoint();
        store.continue_answer();
        store.get("a");
        assert!(!store.take_read_uncommitted(), "a commit before the mark");
        store.take_continued();
        store.set("c", "3").unwrap();
        store.continue_answer();
        store.observe_any_secret_read();
        assert!(store.take_read_uncommitted(), "a read of every name");
    }

    /// A lease's sync is one durable write, counted apart from the answer's.
    #[test]
    fn a_lease_s_sync_is_one_write_apart_from_the_answer_s() {
        let mut store = Store::new("secret.keep a", [("a".into(), b"1".to_vec())]);
        store.sync_leased("a", Some("1")).unwrap();
        store.sync_leased("a", None).unwrap();
        store.set("a", "2").unwrap();
        let durable: Vec<_> = store.writes().iter().map(|w| w.durable).collect();
        assert_eq!(durable, [true, true, false]);
        assert_eq!((store.take_synced(), store.take_synced()), (2, 0));
    }
}
