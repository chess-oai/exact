//! Per-key secret read/write observation and per-name staleness tracking.

use super::Store;

/// Which granted secret names an ask (or resource) observed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum StoreReadSet {
    /// No secret name read (pure, or only entropy/file/db/native/topic/device-fact reads).
    #[default]
    None,
    /// Specific granted secret names, sorted and deduplicated, bounded by `granted.len()`.
    Names(Vec<String>),
    /// Wildcard: unknown reader before this run's first ask, or a nameless seam (`logic/abi`).
    All,
}

impl StoreReadSet {
    pub(crate) fn record(&mut self, name: &str) {
        match self {
            Self::All => {}
            Self::None => *self = Self::Names(vec![name.to_owned()]),
            Self::Names(names) => {
                if let Err(at) = names.binary_search_by(|n| n.as_str().cmp(name)) {
                    names.insert(at, name.to_owned());
                }
                debug_assert!(names.windows(2).all(|w| w[0] < w[1]));
            }
        }
    }

    pub(crate) fn merge(&mut self, other: &Self) {
        match other {
            Self::None => {}
            Self::All => *self = Self::All,
            Self::Names(src) => src.iter().for_each(|name| self.record(name)),
        }
    }

    pub(crate) fn intersects(&self, names: &[String]) -> bool {
        match self {
            Self::None => false,
            Self::All => !names.is_empty(),
            Self::Names(read) => names.iter().any(|n| read.binary_search(n).is_ok()),
        }
    }

    pub(crate) fn retain_granted(self, granted: &[String]) -> Self {
        let Self::Names(mut names) = self else {
            return self;
        };
        names.retain(|n| granted.iter().any(|g| g == n));
        names.sort();
        names.dedup();
        if names.is_empty() {
            Self::None
        } else {
            Self::Names(names)
        }
    }
}

impl Store {
    pub(super) fn record_read_key(&self, name: &str) {
        let mut keys = self.read_keys.borrow_mut();
        if keys.iter().any(|k| k == name) {
            return;
        }
        if keys.len() >= Self::MAX_OBSERVED_KEYS {
            self.unkeyed_secret_read.set(true);
            return;
        }
        keys.push(name.to_owned());
    }

    /// Record exact secret keys read by a delegated executor (a logic module or
    /// TypeScript bake proxy) so per-key taint tracking sees which keys it read.
    pub fn observe_read_keys(&self, keys: &[String]) {
        for key in keys {
            if !self.restricted || self.is_granted(key) {
                self.record_read_key(key);
            }
        }
    }

    /// Mark that a delegated executor reported a secret read without naming
    /// which keys it read.
    pub fn observe_unkeyed_secret_read(&self) {
        self.unkeyed_secret_read.set(true);
    }

    /// The secret keys read since the last take, and whether any unkeyed secret
    /// read also occurred.
    pub fn take_read_keys(&self) -> (Vec<String>, bool) {
        if !self.restricted {
            return (
                std::mem::take(&mut *self.read_keys.borrow_mut()),
                self.unkeyed_secret_read.replace(false),
            );
        }
        // A child cannot inspect or clear another child's secret observations.
        let (visible, hidden) = std::mem::take(&mut *self.read_keys.borrow_mut())
            .into_iter()
            .partition(|key| self.is_granted(key));
        *self.read_keys.borrow_mut() = hidden;
        (visible, self.unkeyed_secret_read.replace(false))
    }

    pub(super) fn record_written_key(&mut self, name: &str) {
        if self.written_keys.iter().any(|k| k == name) {
            return;
        }
        if self.written_keys.len() >= Self::MAX_OBSERVED_KEYS {
            self.unkeyed_secret_write = true;
            return;
        }
        self.written_keys.push(name.to_owned());
    }

    /// Record exact secret keys written by a delegated executor (a logic module
    /// or TypeScript bake proxy), including equal-value assignments.
    pub fn observe_written_keys(&mut self, keys: &[String]) {
        for key in keys {
            if !self.restricted || self.is_granted(key) {
                self.record_written_key(key);
            }
        }
    }

    /// Mark that a delegated executor overflowed its per-key write tracker.
    pub fn observe_unkeyed_secret_write(&mut self) {
        self.unkeyed_secret_write = true;
    }

    /// The secret keys written or forgotten since the last take, and whether
    /// per-key write tracking overflowed.
    pub fn take_written_keys(&mut self) -> (Vec<String>, bool) {
        if !self.restricted {
            return (
                std::mem::take(&mut self.written_keys),
                std::mem::take(&mut self.unkeyed_secret_write),
            );
        }
        // A child cannot inspect or clear another child's secret observations.
        let (visible, hidden) = std::mem::take(&mut self.written_keys)
            .into_iter()
            .partition(|key| self.is_granted(key));
        self.written_keys = hidden;
        (visible, std::mem::take(&mut self.unkeyed_secret_write))
    }

    /// Set the declaring plan resource index for the resource call in flight.
    pub fn set_resource_site(&self, site: Option<usize>) {
        self.resource_site.set(site);
    }

    /// Declaring plan resource index for the resource call in flight, if any.
    pub fn resource_site(&self) -> Option<usize> {
        self.resource_site.get()
    }

    /// Record a secret read by name (for example from a worker turn envelope).
    pub fn observe_secret_read(&self, name: &str) {
        if Store::is_kept(name) {
            return;
        }
        self.reads.set(self.reads.get() + 1);
        if self.is_granted(name) {
            self.record_secret_read(name);
            self.record_read_key(name);
        }
    }

    /// Record a read through a nameless seam (`logic/abi`) as reading every granted secret.
    pub fn observe_any_secret_read(&self) {
        self.reads.set(self.reads.get() + 1);
        *self.secret_reads.borrow_mut() = StoreReadSet::All;
        self.turn_read(None);
    }

    /// Granted secret names read since the last take.
    pub fn take_secret_reads(&self) -> StoreReadSet {
        std::mem::take(&mut *self.secret_reads.borrow_mut())
    }

    pub(super) fn record_secret_read(&self, name: &str) {
        debug_assert!(self.is_granted(name));
        self.secret_reads.borrow_mut().record(name);
        self.turn_read(Some(name));
    }

    pub(super) fn secret_name(name: &str) -> Option<&str> {
        name.strip_prefix(Store::PRESENCE)
            .or_else(|| name.strip_prefix(Store::UNAVAILABLE))
            .filter(|s| !s.is_empty() && !Self::runner_owned(s))
            .or_else(|| (!Self::runner_owned(name)).then_some(name))
    }

    pub(super) fn mark_changed(&mut self, name: &str, rev: u64) {
        debug_assert!(!Self::runner_owned(name));
        debug_assert!(rev > 0);
        let id = *self
            .granted_index
            .get(name)
            .expect("changed secret must be in granted_index");
        let prev = self.changed_at[id];
        if prev == rev {
            return;
        }
        if prev > 0 {
            let removed = self.changed_by_rev.remove(&(prev, id));
            debug_assert!(removed);
        }
        self.changed_at[id] = rev;
        let inserted = self.changed_by_rev.insert((rev, id));
        debug_assert!(inserted);
        self.undo_changed.push((id, prev));
    }

    /// Whether any secret name in `reads` changed after `since_rev`.
    pub(crate) fn stale(&self, reads: &StoreReadSet, since_rev: u64) -> bool {
        debug_assert!(since_rev <= self.revision);
        if self.revision <= since_rev {
            return false;
        }
        match reads {
            StoreReadSet::None => false,
            StoreReadSet::All => true,
            StoreReadSet::Names(names) => names.iter().any(|name| {
                self.secret_id(name)
                    .is_some_and(|id| self.changed_at[id] > since_rev)
            }),
        }
    }

    /// Dense root-granted secret IDs whose values changed after `since_rev`.
    pub(crate) fn changed_ids_since(&self, since_rev: u64) -> impl Iterator<Item = usize> + '_ {
        debug_assert!(since_rev <= self.revision);
        self.changed_by_rev
            .range((
                std::ops::Bound::Excluded((since_rev, usize::MAX)),
                std::ops::Bound::Unbounded,
            ))
            .map(|&(_, id)| {
                #[cfg(test)]
                super::count_changed_scan_step();
                id
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_keys_track_equal_value_sets_and_forgets_without_bumping_revision() {
        let mut store = Store::new("secret.keep shared\nsecret.keep other\n", []);
        store.set("shared", "0").unwrap();
        assert_eq!(store.take_written_keys(), (vec!["shared".into()], false));
        let rev = store.revision();
        let _ = store.take_writes();
        // Writing the identical value still records the key without bumping revision or writes.
        store.set("shared", "0").unwrap();
        assert_eq!(store.revision(), rev);
        assert!(store.take_writes().is_empty());
        assert_eq!(store.take_written_keys(), (vec!["shared".into()], false));
        // Forgetting an absent key records it too.
        store.forget("other").unwrap();
        assert_eq!(store.take_written_keys(), (vec!["other".into()], false));
        // Ungranted writes are refused and record nothing.
        assert!(store.set("ungranted", "x").is_err());
        assert_eq!(store.take_written_keys(), (Vec::new(), false));
    }
}
