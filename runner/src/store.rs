//! The store: durable client state as the runner holds it.
//!
//! @ref LLP 1018 D1 (snapshot in, writes out) / D3 (the grant is the load list)
//!
//! The host reads the app's kept secrets into a snapshot before boot and
//! persists the writes after each commit; the runner never reaches a
//! platform. A read is a map lookup; a write is a map update and a
//! [`StoreWrite`] for the host. The `secret.keep <name>` lines of the data
//! crate's grants say which names exist: an ungranted name reads as absent
//! and refuses a write, identically on every host. The grants are read by
//! one parse of the whole set ([`crate::grants`]): a set that does not parse
//! names nothing, as a native host holds nothing, and each refusal says why.

use crate::runner::DataError;

mod facts;
mod observations;
mod presence;
mod socket;
mod standing;
mod worker;
pub use facts::CallFacts;
pub use observations::StoreReadSet;
pub use socket::{Socket, SocketCall};

/// Durable client state as the runner holds it (LLP 1018 D1): the host's
/// snapshot of the app's kept secrets, read before boot, and the writes
/// since, which the host persists after each commit. The runner never
/// reaches a platform — a read is a map lookup; a write is a map update and
/// a [`StoreWrite`] for the host. The grant (`secret.keep <name>` lines in
/// [`DataSource::grants`]) is the load list: an ungranted name reads as
/// absent and refuses a write, identically on every host.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Store {
    granted: Vec<String>,
    /// Stable dense ID (`0..granted_index.len()`) per root-granted secret name.
    granted_index: exact_kernel::SortedMap<String, usize>,
    read_only: Vec<String>,
    scope_reader: ScopeReader,
    /// Why nothing is granted: the grants did not parse.
    unparsed: Option<String>,
    /// A child executor may see only the intersection with its own grants.
    restricted: bool,
    values: exact_kernel::SortedMap<String, Vec<u8>>,
    /// The granted names whose line carries a presence policy (LLP 1133.010
    /// D4), in declaration order: each one's occupancy is a runner-owned
    /// entry of `values` (`exact.presence.<name>`), and its bytes are never
    /// there while it is locked or pending (D5).
    presence: Vec<(String, exact_grants::Presence)>,
    /// The snapshot it opened with held a granted secret (LLP 1027 D4,
    /// 2026-10-10): a launch's fact, unchanged by later writes.
    opened_with_secrets: bool,
    /// It opened with a presence name locked or pending: the launch shows no
    /// kept answer (LLP 1133.010 D5).
    opened_locked: bool,
    /// A refused read (`StoreError::Locked` or `StoreError::Unavailable`)
    /// this answer made through `get` or `has`, which a Rust source's answer
    /// fails for, as data code's `store.get`/`store.has` throw.
    failed_read: std::cell::RefCell<Option<StoreError>>,
    writes: Vec<StoreWrite>,
    /// Monotonic within a transaction; restored with a refused transaction.
    revision: u64,
    /// Last revision at which each root-granted secret ID changed (`0` = never),
    /// indexed by `granted_index` (`len == granted_index.len()`).
    changed_at: Vec<u64>,
    /// Latest `(revision, secret_id)` for each secret with `changed_at[id] > 0`,
    /// ordered by revision so `changed_ids_since(rev)` reads only changes after `rev`.
    changed_by_rev: std::collections::BTreeSet<(u64, usize)>,
    /// Previous `(secret_id, prev_revision)` entries changed since the open checkpoint.
    undo_changed: Vec<(usize, u64)>,
    /// Device-state observations: secrets and external storage both make
    /// resources device-dependent at bake (LLP 1018 D4 / LLP 1027 D4).
    reads: std::cell::Cell<usize>,
    /// Granted secret names read since the last `take_secret_reads()`.
    secret_reads: std::cell::RefCell<StoreReadSet>,
    worker_changes: Vec<String>,
    /// Of those, draws of secure randomness (LLP 1069.005 D2).
    entropy: std::cell::Cell<usize>,
    /// Device-fact reads (`exactHost()`, `exactProcess()`, `native.available`, `authCallback()`).
    facts: std::cell::Cell<usize>,
    /// Ambient wall/monotonic clock reads (LLP 1195.000 D2.2): tracked
    /// separately from `reads` and `entropy` so a clock read never makes a
    /// resource a store-contents reader.
    clock_reads: std::cell::Cell<usize>,
    /// Calls of native code from data code (`native.call`), which may answer
    /// from a store the platform protects (LLP 1069.008.000 D7).
    native_calls: std::cell::Cell<usize>,
    /// Secret keys read through `read`, `try_has`, or `locked` since the last
    /// [`Store::take_read_keys`] (used by web-bake per-key taint propagation).
    read_keys: std::cell::RefCell<Vec<String>>,
    /// Set when a secret read occurred without exact per-key attribution (for
    /// example, when per-call tracked keys overflowed the bound).
    unkeyed_secret_read: std::cell::Cell<bool>,
    /// Secret keys written or forgotten through granted `set`/`forget` calls
    /// since the last [`Store::take_written_keys`], including equal-value writes.
    written_keys: Vec<String>,
    /// Set when per-call tracked written keys overflowed the bound.
    unkeyed_secret_write: bool,
    /// Declaring plan resource index for the targeted resource call in flight,
    /// mapping dynamic `each` members and child-owned instances to their site.
    resource_site: std::cell::Cell<Option<usize>>,
    /// Device topics the answer being made watches (`native.watch`, LLP
    /// 1016.002): taken by the runner after each answer.
    topics: std::cell::RefCell<Vec<String>>,
    /// The delivery's `web_callback`, for `authCallback()` (`auth::carrier_callback`).
    web_callback: Option<String>,
    /// Topics the app's durable writes announced (`sqlite:<path>`,
    /// `app:/<path>`, LLP 1030.004 D2): the host takes them and tells the
    /// app's other sessions, never this one.
    announced: std::cell::RefCell<Vec<String>>,
    /// Socket operations the mutation being answered, or the mapper of the
    /// frame being parsed, staged, by the index of the resource that owns
    /// each socket (LLP 1016.000 D7): taken by the runner after each such
    /// turn, which publishes them only if its commit stands.
    sockets: Vec<(usize, crate::SocketOp)>,
    /// Socket operations a turn of an answer sent, by the same index (the
    /// amendment of 2026-10-18): taken by the runner after the turn, and
    /// sent once its commit stands, whatever becomes of the answer.
    answer_sockets: Vec<(usize, crate::SocketOp)>,
    /// Each open socket's buffered bytes at the start of the turn, by its
    /// resource's index: what its handle's `bufferedAmount` starts from.
    socket_buffered: Vec<(usize, u64)>,
    /// Each open socket's queued outbound data frames at the start of the turn
    /// (transport + unpublished batches), by its resource's index.
    socket_buffered_messages: Vec<(usize, u32)>,
    /// Each open socket's stream ticket at the start of the turn, by its
    /// resource's index: a Rust handle on another ticket is stale.
    socket_open: Vec<(usize, u64)>,
    /// Resource indices whose active socket was synchronously latched closed
    /// after accepted data frames were discarded (#3003).
    socket_closed: Vec<usize>,
    /// Which sockets the call being made may send on (LLP 1016.003 D4).
    socket_call: SocketCall,
    /// The runner's clock as the call being made started, ms: when a timer
    /// a TypeScript answer arms now is due (LLP 1027.000 D1). The runner
    /// sets it before each call into its data source.
    clock_ms: f64,
    /// Unix milliseconds at which `clock_ms` read zero (LLP 1027.000.000 /
    /// LLP 1195.000 D2.1); zero at bake or until the host reports `set_time`.
    epoch_at_zero: f64,
    /// Whether the runner's current call lacks app origin (LLP 1133.002 D12, LLP 1133.006 D2),
    /// stored negated so `Default::default()` defaults to app origin for direct unit callers.
    non_app_origin: std::cell::Cell<bool>,
    /// The host's id for the targeted call being made ([`Store::call`]): a
    /// cell, so a wrapper dispatching a recorded turn scopes its call on the
    /// store it was handed.
    call: std::cell::Cell<Option<u64>>,
    /// Which writes of the turn being run stand, and which are not its answer's.
    turn: standing::Turn,
    /// Each entry's value before its first write since the open checkpoint:
    /// what a refused transaction puts back. A checkpoint costs what the
    /// transaction writes, not the store's size.
    undo: Vec<(String, Option<Vec<u8>>)>,
    /// Bytes copied into `undo` since the store was made.
    copied: usize,
}

// A module mirror must remain importless. Its host already enforced the whole
// grant set; scopes there read only secret names. Ordinary stores retain the
// strict reader, including for nested child scopes.
// The strict reader reads through the archive's grant grammar (LLP
// 1047.001), so a store names none when the archive links no I/O.
#[derive(Debug, Clone, Copy, Default)]
enum ScopeReader {
    #[default]
    Module,
    Strict(crate::grants::GrantsLink),
}
impl ScopeReader {
    fn read(self, grants: &str) -> Vec<String> {
        match self {
            ScopeReader::Module => module_secret_names(grants),
            ScopeReader::Strict(link) => crate::grants::parse_with(grants, link)
                .map(|set| set.secrets().map(str::to_string).collect())
                .unwrap_or_default(),
        }
    }
}
impl PartialEq for ScopeReader {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (ScopeReader::Module, ScopeReader::Module) => true,
            (ScopeReader::Strict(a), ScopeReader::Strict(b)) => match (a, b) {
                (Some(a), Some(b)) => std::ptr::fn_addr_eq(a.validate, b.validate),
                (None, None) => true,
                _ => false,
            },
            _ => false,
        }
    }
}
fn module_secret_names(grants: &str) -> Vec<String> {
    module_secret_lines(grants)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

/// [`module_secret_names`] with each name's presence policy.
fn module_secret_lines(grants: &str) -> Vec<(String, Option<exact_grants::Presence>)> {
    grants
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            if words.next()? != "secret.keep" {
                return None;
            }
            let name = words.next()?;
            let policy: Vec<&str> = words.collect();
            if !exact_grants::valid_name(name) || name.starts_with(exact_grants::PRESENCE_PREFIX) {
                return None;
            }
            let presence = exact_grants::presence_words(&policy).ok()?;
            Some((name.to_string(), presence))
        })
        .collect()
}

/// One write for the host to persist, in order: `value` `None` forgets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreWrite {
    /// The secret's name.
    pub name: String,
    /// The value to keep, or `None` to forget: a secret's or a state's text, a kept answer's canonical bytes.
    pub value: Option<Vec<u8>>,
    /// Already persisted through an exclusive lease. Hosts update their
    /// snapshots and discard older retries without writing it again.
    pub durable: bool,
}

/// Why the store refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// The name is not in the app's `secret.keep` grants.
    Refused(String),
    /// The app's grants did not parse, so they name nothing: the name, then
    /// why ([`crate::grants::refusal`]).
    Unparsed(String, String),
    /// The name is locked behind the person's presence: its value is read
    /// with `store.unlock` (LLP 1133.010 D5).
    Locked(String),
    /// The name would be kept locked, and this device keeps no locked
    /// secret now (D5, D15).
    NotSupported(String),
    /// The platform secret store refused the read (for example, iOS Keychain
    /// before the device's first unlock, `errSecInteractionNotAllowed`).
    Unavailable(String),
}

impl From<StoreError> for DataError {
    fn from(e: StoreError) -> Self {
        DataError::Unavailable(match e {
            StoreError::Refused(name) => format!("secret {name} is not granted"),
            StoreError::Unparsed(name, why) => format!("secret {name} is not granted: {why}"),
            StoreError::Locked(name) => presence::locked_message(&name),
            StoreError::NotSupported(name) => presence::unsupported_message(&name),
            StoreError::Unavailable(name) => format!(
                "NotReadableError: secret {name} is temporarily unavailable (protected storage is locked)"
            ),
        })
    }
}

/// Pre-parsed store grants shared across turns of a worker or mixed child
/// source so `grants` text is parsed once at construction instead of per turn.
#[derive(Clone, Debug)]
pub struct ParsedGrants {
    granted: Vec<String>,
    presence: Vec<(String, exact_grants::Presence)>,
    unparsed: Option<String>,
    scope_reader: ScopeReader,
}

impl ParsedGrants {
    /// Parse `grants` once with the linked grant parser.
    pub fn parse(grants: &str) -> Self {
        Self::parse_linked(grants, Some(&crate::grants::LINKED))
    }

    /// Parse `grants` once with an explicit grant parser link.
    pub fn parse_linked(grants: &str, link: crate::grants::GrantsLink) -> Self {
        let (granted, presence, unparsed): (Vec<String>, Vec<_>, _) =
            match crate::grants::parse_with(grants, link) {
                Ok(set) => (
                    set.secrets().map(str::to_string).collect(),
                    set.presence().map(|(n, p)| (n.to_string(), p)).collect(),
                    None,
                ),
                Err(errors) => (
                    Vec::new(),
                    Vec::new(),
                    Some(crate::grants::refusal(&errors)),
                ),
            };
        Self {
            granted,
            presence,
            unparsed,
            scope_reader: ScopeReader::Strict(link),
        }
    }

    /// Secret names admitted by the parsed grant set.
    pub fn granted(&self) -> &[String] {
        &self.granted
    }
}

pub(crate) struct StoreCheckpoint {
    pub(crate) revision: u64,
    /// How many writes stood at the checkpoint: the ones after it are new.
    pub(crate) writes: usize,
    undo: usize,
    undo_changed: usize,
}

/// What a host's store snapshot changed (LLP 1126.001 WP12): anything at all,
/// and whether a name a resource reads did. Only the second re-asks readers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreChange {
    /// Some kept name differed.
    pub any: bool,
    /// A name a resource reads differed: not a kept answer or a persisted slot.
    pub read: bool,
}
impl Store {
    /// Maximum per-call secret read or write keys carried across the ABI or
    /// tracked in-process before spilling to an unkeyed observation flag.
    pub const MAX_OBSERVED_KEYS: usize = 4096;

    /// Names whose durable owner is another host. Reads remain granted.
    pub fn read_only(&mut self, names: Vec<String>) {
        self.writes.retain(|w| !names.contains(&w.name));
        self.read_only = names;
    }

    /// The store for `grants` (its `secret.keep <name>` lines, when the whole
    /// set parses), filled from `snapshot`; an entry the grant does not name
    /// is dropped. A value is bytes: a secret's text, or the runner's own.
    pub fn new(grants: &str, snapshot: impl IntoIterator<Item = (String, Vec<u8>)>) -> Store {
        // One body for every caller's snapshot type (LLP 1047 §6).
        Store::from_snapshot(
            grants,
            snapshot.into_iter().collect(),
            Some(&crate::grants::LINKED),
        )
    }

    /// [`Store::new`] reading I/O grants through what the archive links
    /// (LLP 1047.001).
    pub fn new_linked(
        grants: &str,
        snapshot: impl IntoIterator<Item = (String, Vec<u8>)>,
        link: crate::grants::GrantsLink,
    ) -> Store {
        Store::from_snapshot(grants, snapshot.into_iter().collect(), link)
    }

    /// [`Store::new`] reusing grants already parsed by [`ParsedGrants::parse`].
    pub fn new_parsed(
        grants: &ParsedGrants,
        snapshot: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) -> Store {
        Self::from_names(
            grants.granted.clone(),
            grants.presence.clone(),
            grants.unparsed.clone(),
            grants.scope_reader,
            snapshot.into_iter().collect(),
        )
    }

    fn from_snapshot(
        grants: &str,
        snapshot: Vec<(String, Vec<u8>)>,
        link: crate::grants::GrantsLink,
    ) -> Store {
        let (granted, presence, unparsed): (Vec<String>, Vec<_>, _) =
            match crate::grants::parse_with(grants, link) {
                Ok(set) => (
                    set.secrets().map(str::to_string).collect(),
                    set.presence().map(|(n, p)| (n.to_string(), p)).collect(),
                    None,
                ),
                Err(errors) => (
                    Vec::new(),
                    Vec::new(),
                    Some(crate::grants::refusal(&errors)),
                ),
            };
        Self::from_names(
            granted,
            presence,
            unparsed,
            ScopeReader::Strict(link),
            snapshot,
        )
    }

    /// Local mirror inside an importless logic module (LLP 1029): the host
    /// validates the complete declaration before loading the snapshot and
    /// atomically validates every returned write. This grants no host access.
    /// Host runners must use `new`, which validates the declaration itself.
    pub fn module_mirror(grants: &str, snapshot: Vec<(String, Vec<u8>)>) -> Store {
        let lines = module_secret_lines(grants);
        let presence = (lines.iter())
            .filter_map(|(n, p)| Some((n.clone(), p.clone()?)))
            .collect();
        Self::from_names(
            lines.into_iter().map(|(n, _)| n).collect(),
            presence,
            None,
            ScopeReader::default(),
            snapshot,
        )
    }

    fn from_names(
        granted: Vec<String>,
        presence: Vec<(String, exact_grants::Presence)>,
        unparsed: Option<String>,
        scope_reader: ScopeReader,
        snapshot: Vec<(String, Vec<u8>)>,
    ) -> Store {
        let mut values = snapshot
            .into_iter()
            .filter(|(n, _)| {
                granted.iter().any(|g| g == n)
                    || n.strip_prefix(Store::UNAVAILABLE)
                        .is_some_and(|secret| granted.iter().any(|g| g == secret))
                    || (Store::is_kept(n)
                        && !n.starts_with(Store::UNAVAILABLE)
                        && presence::admits_entry(n, &presence))
            })
            .collect::<exact_kernel::SortedMap<_, _>>();
        let stale: Vec<String> = values
            .keys()
            .filter(|n| {
                n.strip_prefix(Store::UNAVAILABLE)
                    .is_some_and(|secret| values.contains_key(secret))
            })
            .cloned()
            .collect();
        for key in stale {
            values.remove(&key);
        }
        let opened_locked = presence::settle_entries(&mut values, &presence);
        let opened_unavailable = values.keys().any(|n| n.starts_with(Store::UNAVAILABLE));
        let opened_with_secrets =
            opened_locked || opened_unavailable || values.keys().any(|n| !Store::is_kept(n));
        let mut granted_index = exact_kernel::SortedMap::new();
        for name in &granted {
            if !granted_index.contains_key(name) {
                let id = granted_index.len();
                granted_index.insert(name.clone(), id);
            }
        }
        let changed_at = vec![0; granted_index.len()];
        Store {
            read_only: Vec::new(),
            granted,
            granted_index,
            scope_reader,
            unparsed,
            restricted: false,
            values,
            presence,
            opened_with_secrets,
            opened_locked,
            failed_read: Default::default(),
            writes: Vec::new(),
            revision: 0,
            changed_at,
            changed_by_rev: std::collections::BTreeSet::new(),
            undo_changed: Vec::new(),
            reads: std::cell::Cell::new(0),
            secret_reads: Default::default(),
            worker_changes: Vec::new(),
            entropy: std::cell::Cell::new(0),
            facts: std::cell::Cell::new(0),
            clock_reads: std::cell::Cell::new(0),
            native_calls: std::cell::Cell::new(0),
            read_keys: Default::default(),
            unkeyed_secret_read: std::cell::Cell::new(false),
            written_keys: Vec::new(),
            unkeyed_secret_write: false,
            resource_site: std::cell::Cell::new(None),
            topics: Default::default(),
            web_callback: None,
            announced: Default::default(),
            sockets: Vec::new(),
            answer_sockets: Vec::new(),
            socket_buffered: Vec::new(),
            socket_buffered_messages: Vec::new(),
            socket_open: Vec::new(),
            socket_closed: Vec::new(),
            socket_call: SocketCall::None,
            clock_ms: 0.0,
            epoch_at_zero: 0.0,
            non_app_origin: std::cell::Cell::new(false),
            call: std::cell::Cell::new(None),
            turn: standing::Turn::default(),
            undo: Vec::new(),
            copied: 0,
        }
    }

    /// The names the grant allows, in declaration order.
    pub fn granted(&self) -> &[String] {
        &self.granted
    }

    /// Why no name is granted, when the grants did not parse: what a host
    /// journals once and each refusal carries.
    pub fn unparsed(&self) -> Option<&str> {
        self.unparsed.as_deref()
    }

    fn refused(&self, name: &str) -> StoreError {
        match &self.unparsed {
            Some(why) => StoreError::Unparsed(name.to_string(), why.clone()),
            None => StoreError::Refused(name.to_string()),
        }
    }

    /// Run one child executor with only its admitted secret grants. Values,
    /// observations, and writes remain in this transaction; even unwinding
    /// restores the caller's grant scope. Nested scopes can only narrow access.
    pub fn with_grants<T>(&mut self, grants: &str, call: impl FnOnce(&mut Store) -> T) -> T {
        struct Scope<'a> {
            store: &'a mut Store,
            granted: Vec<String>,
            presence: Vec<(String, exact_grants::Presence)>,
            restricted: bool,
            unkeyed_read: bool,
            unkeyed_write: bool,
        }
        impl Drop for Scope<'_> {
            fn drop(&mut self) {
                self.store.granted = std::mem::take(&mut self.granted);
                self.store.presence = std::mem::take(&mut self.presence);
                self.store.restricted = self.restricted;
                if self.unkeyed_read {
                    self.store.unkeyed_secret_read.set(true);
                }
                self.store.unkeyed_secret_write |= self.unkeyed_write;
            }
        }
        let admitted = self.scope_reader.read(grants);
        let narrowed = self
            .granted
            .iter()
            .filter(|name| admitted.contains(name))
            .cloned()
            .collect();
        let granted = std::mem::replace(&mut self.granted, narrowed);
        let narrowed_presence = (self.presence.iter())
            .filter(|(name, _)| admitted.contains(name))
            .cloned()
            .collect();
        let presence = std::mem::replace(&mut self.presence, narrowed_presence);
        let restricted = std::mem::replace(&mut self.restricted, true);
        let unkeyed_read = self.unkeyed_secret_read.replace(false);
        let unkeyed_write = std::mem::take(&mut self.unkeyed_secret_write);
        let scope = Scope {
            store: self,
            granted,
            presence,
            restricted,
            unkeyed_read,
            unkeyed_write,
        };
        call(scope.store)
    }

    fn is_granted(&self, name: &str) -> bool {
        !Self::is_kept(name)
            && if self.restricted {
                self.granted.iter().any(|g| g == name)
            } else {
                self.granted_index.contains_key(name)
            }
    }

    /// Number of distinct root-granted secret names indexed by [`Self::secret_id`].
    pub(crate) fn secret_id_len(&self) -> usize {
        self.granted_index.len()
    }

    /// Stable dense ID (`0..self.secret_id_len()`) for a root-granted secret name.
    pub(crate) fn secret_id(&self, name: &str) -> Option<usize> {
        self.granted_index.get(name).copied()
    }

    /// The runner's own names (LLP 1027 D4): a kept answer for a
    /// store-reading resource lives beside the app's secrets under this
    /// prefix, persisted by the host like any write, never granted to the
    /// app — `get` sees nothing there, `set` refuses — and never counted as
    /// a read or a revision.
    pub const KEPT: &'static str = "exact.kept.";
    /// The most the kept answers hold together: the runner keeps no more,
    /// and a host's snapshot need read no more (LLP 1027 D4, 2026-10-16).
    pub const KEPT_TOTAL_BYTES: usize = crate::runner::kept::KEPT_TOTAL_BYTES;

    /// The runner's persisted states (LLP 1116 D5): `state … persist`'s
    /// value lives under this prefix and the state's name, as JSON text,
    /// owned by the runner as a kept answer is. A host keeps these in the
    /// platform's preference store, never its secret store.
    pub const STATE: &'static str = "exact.state.";
    /// Window restoration owns this part of the state namespace. A Contract
    /// state name cannot start with `#`.
    pub const WINDOW_STATE: &'static str = "exact.state.#window.";
    /// A secret whose platform read failed (for example Keychain before first
    /// unlock) lives under `exact.unavailable.<name>` until a later read or
    /// write resolves it: reads fail closed (`NotReadableError`) rather than
    /// returning absent.
    pub const UNAVAILABLE: &'static str = "exact.unavailable.";

    fn is_kept(name: &str) -> bool {
        Store::runner_owned(name)
    }

    /// Whether `name` is the runner's own — a kept answer, persisted state,
    /// presence occupancy or unavailable marker — which no grant reaches.
    pub fn runner_owned(name: &str) -> bool {
        name.starts_with(Store::KEPT)
            || name.starts_with(Store::STATE)
            || name.starts_with(Store::PRESENCE)
            || name.starts_with(Store::UNAVAILABLE)
    }

    /// Whether any granted secret is currently unreadable from the platform store.
    pub fn has_unavailable(&self) -> bool {
        self.values
            .keys()
            .any(|n| n.starts_with(Store::UNAVAILABLE))
    }

    pub(crate) fn is_unavailable(&self, name: &str) -> bool {
        self.values
            .contains_key(&format!("{}{name}", Store::UNAVAILABLE))
    }

    /// A kept answer, by the runner (uncounted, ungated).
    pub(crate) fn kept(&self, name: &str) -> Option<&[u8]> {
        self.values.get(name).map(Vec::as_slice)
    }

    /// Every kept answer's name and length, by the runner.
    pub(crate) fn kept_lengths(&self) -> Vec<(String, usize)> {
        self.values
            .iter()
            .filter(|(name, _)| name.starts_with(Store::KEPT))
            .map(|(name, value)| (name.clone(), value.len()))
            .collect()
    }

    /// Keep an answer for the next boot, by the runner: a write for the host
    /// to persist that bumps no revision, so store-reading resources do not
    /// re-answer because one of them was answered.
    pub(crate) fn keep(&mut self, name: &str, value: Vec<u8>) {
        if self.read_only.iter().any(|n| n == name) {
            return;
        }
        debug_assert!(Store::is_kept(name));
        if self.values.get(name) == Some(&value) {
            return;
        }
        self.remember(name);
        self.values.insert(name.to_string(), value.clone());
        self.writes.push(StoreWrite {
            durable: false,
            name: name.to_string(),
            value: Some(value),
        });
    }

    /// Discard an incompatible runner-owned answer without dirtying app secrets.
    pub(crate) fn forget_kept(&mut self, name: &str) {
        debug_assert!(Store::is_kept(name));
        self.remember(name);
        if self.values.remove(name).is_some() {
            self.push_removal(name);
        }
    }

    /// Remove a persisted state's value (`forget`, LLP 1018 D2), from the host
    /// even when this snapshot holds none: another window may have kept one.
    /// A phone-owned value a watch reads is never removed.
    pub(crate) fn forget_state(&mut self, name: &str) {
        debug_assert!(name.starts_with(Store::STATE));
        if !self.read_only.iter().any(|n| n == name) {
            self.remember(name);
            self.values.remove(name);
            self.push_removal(name);
        }
    }

    /// Forget a kept answer the host has and did not read: nothing in
    /// memory, so only the write for the host to persist.
    pub(crate) fn forget_unread_kept(&mut self, name: &str) {
        debug_assert!(Store::is_kept(name) && !self.values.contains_key(name));
        self.push_removal(name);
    }

    /// A removal of `name` for the host to persist.
    fn push_removal(&mut self, name: &str) {
        self.writes.push(StoreWrite {
            durable: false,
            name: name.to_string(),
            value: None,
        });
    }

    /// Whether the snapshot this store opened with held a granted secret:
    /// then an empty-store answer the bake computed does not describe this
    /// device (LLP 1027 D4, 2026-10-10). Uncounted, the runner's question.
    pub(crate) fn opened_with_secrets(&self) -> bool {
        self.opened_with_secrets
    }

    /// The kept value under `name` — `None` when nothing is kept, or when
    /// `name` is not granted (the same fact, as `process.env` has it), or
    /// when what is kept is not text.
    ///
    /// A presence name that is locked or pending reads `None` here, and the
    /// answer that read it fails with `InvalidAccessError`, as data code's
    /// `store.get` throws ([`Store::read`]): its value is `store.unlock`'s.
    pub fn get(&self, name: &str) -> Option<&str> {
        match self.read(name) {
            Ok(value) => value,
            Err(err) => {
                *self.failed_read.borrow_mut() = Some(err);
                None
            }
        }
    }

    /// [`Store::get`], refusing a locked, pending, or unreadable secret by name.
    pub fn read(&self, name: &str) -> Result<Option<&str>, StoreError> {
        if Store::is_kept(name) {
            return Ok(None);
        }
        self.reads.set(self.reads.get() + 1);
        if !self.is_granted(name) {
            return Ok(None);
        }
        self.record_read_key(name);
        self.record_secret_read(name);
        if self.occupancy(name).is_some_and(|o| o.locked()) {
            return Err(StoreError::Locked(name.to_owned()));
        }
        if self.is_unavailable(name) {
            return Err(StoreError::Unavailable(name.to_owned()));
        }
        Ok(self
            .values
            .get(name)
            .and_then(|v| std::str::from_utf8(v).ok()))
    }

    /// Keep `value` under `name`, replacing what was there; refused outside
    /// the grant. Keeping what is already kept changes nothing, as Web
    /// Storage's `setItem` does nothing then: no revision and no write, so a
    /// source that writes as it answers does not make the store's readers
    /// stale with a value they already have. In code past an answer's first
    /// `await` it is still a write (`standing.rs`).
    ///
    /// A presence name in its locked state (locked, pending, or absent under
    /// a mandatory line) keeps nothing here: the write carries the value to
    /// the host's backend, which keeps it locked (LLP 1133.010 D5).
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), StoreError> {
        if self.read_only.iter().any(|n| n == name) {
            return Err(StoreError::Refused(name.into()));
        }
        if !self.is_granted(name) {
            return Err(self.refused(name));
        }
        if self.writes_locked(name) {
            return self.set_locked(name, value);
        }
        self.record_written_key(name);
        let unavailable = format!("{}{name}", Store::UNAVAILABLE);
        if !self.values.contains_key(&unavailable)
            && self.values.get(name).map(Vec::as_slice) == Some(value.as_bytes())
        {
            self.unchanged_write(name, value);
            return Ok(());
        }
        if self.values.contains_key(&unavailable) {
            self.remember(&unavailable);
            self.values.remove(&unavailable);
        }
        self.remember(name);
        self.values.insert(name.to_string(), value.into());
        self.written_plain(name);
        self.revision += 1;
        self.mark_changed(name, self.revision);
        self.writes.push(StoreWrite {
            durable: false,
            name: name.to_string(),
            value: Some(value.into()),
        });
        Ok(())
    }

    /// Forget `name` (the host forgets it too, whether or not anything was
    /// kept); refused outside the grant. Forgetting an absent name leaves
    /// the revision unchanged, so its readers stay current.
    pub fn forget(&mut self, name: &str) -> Result<(), StoreError> {
        if self.read_only.iter().any(|n| n == name) {
            return Err(StoreError::Refused(name.into()));
        }
        if !self.is_granted(name) {
            return Err(self.refused(name));
        }
        self.record_written_key(name);
        let unavailable = format!("{}{name}", Store::UNAVAILABLE);
        let was_unavailable = self.values.contains_key(&unavailable);
        if self.values.contains_key(name)
            || was_unavailable
            || self
                .occupancy(name)
                .is_some_and(|state| state != crate::presence::Occupancy::Absent)
        {
            if was_unavailable {
                self.remember(&unavailable);
                self.values.remove(&unavailable);
            }
            self.remember(name);
            self.values.remove(name);
            self.absent(name);
            self.revision += 1;
            self.mark_changed(name, self.revision);
        }
        self.push_removal(name);
        Ok(())
    }

    /// Validate a lease for a plain secret. Presence-protected names use the
    /// presence backend, whose unlock and occupancy cannot be bypassed.
    pub fn check_exclusive(&self, name: &str) -> Result<(), StoreError> {
        if self.read_only.iter().any(|n| n == name) {
            return Err(StoreError::Refused(name.into()));
        }
        if !self.is_granted(name) || Store::is_kept(name) {
            return Err(self.refused(name));
        }
        if self.writes_locked(name) {
            return Err(StoreError::Locked(name.to_owned()));
        }
        self.read(name).map(|_| ())
    }

    /// Update a snapshot with a value already persisted under an exclusive lease.
    pub fn set_durable(&mut self, name: &str, value: &str) -> Result<(), StoreError> {
        let first = self.writes.len();
        self.set(name, value)?;
        if self.writes.len() == first {
            self.writes.push(StoreWrite {
                name: name.into(),
                value: Some(value.into()),
                durable: true,
            });
        }
        for write in &mut self.writes[first..] {
            write.durable = true;
        }
        Ok(())
    }

    /// Update a snapshot after an exclusive lease removed its persisted value.
    pub fn forget_durable(&mut self, name: &str) -> Result<(), StoreError> {
        let first = self.writes.len();
        self.forget(name)?;
        for write in &mut self.writes[first..] {
            write.durable = true;
        }
        Ok(())
    }

    /// The names with a kept value, sorted — never the values.
    pub fn names(&self) -> Vec<&str> {
        self.values
            .keys()
            .filter(|name| self.visible(name))
            .map(String::as_str)
            .collect()
    }

    /// Whether this scope sees entry `name`: everything, or in a child's
    /// narrowed scope its granted names and their occupancy.
    fn visible(&self, name: &str) -> bool {
        !self.restricted
            || self.is_granted(name)
            || presence::presence_entry(name, &self.presence)
            || name
                .strip_prefix(Store::UNAVAILABLE)
                .is_some_and(|secret| self.is_granted(secret))
    }

    /// Adopt a host snapshot without publishing its values as new writes.
    /// The open checkpoint can restore it if settlement refuses the change.
    /// With `window` only the persisted states a web tab's frames share in
    /// its `sessionStorage` are adopted (LLP 1018 D2), else all but those.
    ///
    /// Presence occupancy is the backend's, never a snapshot's: the entries
    /// stay, and a locked or pending name's bytes in the snapshot are dropped
    /// (LLP 1133.010 D4).
    pub(crate) fn refresh_snapshot(
        &mut self,
        snapshot: Vec<(String, Vec<u8>)>,
        window: bool,
    ) -> StoreChange {
        let scoped = |name: &str| name.starts_with(Store::WINDOW_STATE) == window;
        let mut next: exact_kernel::SortedMap<_, _> = snapshot
            .into_iter()
            .filter(|(name, _)| {
                scoped(name)
                    && (window
                        || self.is_granted(name)
                        || name
                            .strip_prefix(Store::UNAVAILABLE)
                            .is_some_and(|secret| self.is_granted(secret))
                        || (Self::runner_owned(name)
                            && !name.starts_with(Store::PRESENCE)
                            && !name.starts_with(Store::UNAVAILABLE)))
            })
            .collect();
        let stale: Vec<String> = next
            .keys()
            .filter(|name| {
                name.strip_prefix(Store::UNAVAILABLE)
                    .is_some_and(|secret| next.contains_key(secret))
            })
            .cloned()
            .collect();
        for key in stale {
            next.remove(&key);
        }
        for (name, value) in self.values.iter() {
            if name.starts_with(Store::PRESENCE) || !scoped(name) {
                next.insert(name.clone(), value.clone());
            }
        }
        if !window {
            presence::settle_entries(&mut next, &self.presence);
        }
        let mut names: Vec<String> = self.values.keys().chain(next.keys()).cloned().collect();
        names.sort();
        names.dedup();
        let (mut change, next_rev) = (StoreChange::default(), self.revision + 1);
        for name in names {
            if self.values.get(&name) == next.get(&name) {
                continue;
            }
            change.any = true;
            if let Some(secret) = Self::secret_name(&name) {
                change.read = true;
                self.mark_changed(secret, next_rev);
            }
            self.remember(&name);
            match next.get(&name) {
                Some(value) => {
                    self.values.insert(name, value.clone());
                }
                None => {
                    self.values.remove(&name);
                }
            }
        }
        // A kept answer or a persisted slot is the runner's own record, never
        // a reader's input: two sessions keeping different answers to one
        // reader would otherwise re-ask each other without end.
        if change.read {
            self.revision = next_rev;
        }
        change
    }

    /// Everything kept: what a reload carries (`Carried::store`).
    pub fn snapshot(&self) -> Vec<(String, Vec<u8>)> {
        self.values
            .iter()
            .filter(|(name, _)| self.visible(name))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// The writes since the last take, in order.
    pub fn take_writes(&mut self) -> Vec<StoreWrite> {
        if !self.restricted {
            return std::mem::take(&mut self.writes);
        }
        // A child cannot inspect another child's pending secret values.
        let (visible, hidden) = std::mem::take(&mut self.writes)
            .into_iter()
            .partition(|write: &StoreWrite| self.is_granted(&write.name));
        self.writes = hidden;
        visible
    }

    /// The app's configured web callback page, which no native carrier takes.
    pub fn web_callback(&self) -> Option<&str> {
        self.web_callback.as_deref()
    }

    /// Take the delivery's `web_callback` (at boot, when the host sets
    /// delivery, and in a logic module's mirror).
    pub fn set_web_callback(&mut self, page: Option<String>) {
        self.web_callback = page;
    }

    /// Observe app filesystem or database access without reading a secret.
    /// Marks the resource device-dependent at bake/SSR without adding any secret
    /// name to its invalidation set.
    pub fn observe_external_read(&self) {
        self.reads.set(self.reads.get() + 1);
    }

    /// The answer being made drew secure randomness (LLP 1069.005 D2): a
    /// device read like any other, and one bake compiles no value for, since
    /// that value would be one draw shared by every install.
    pub fn observe_entropy(&self) {
        self.observe_entropy_draws(1);
    }

    /// Record `count` draws of secure randomness at once (for example from a
    /// let-go worker turn whose reply was dropped).
    pub fn observe_entropy_draws(&self, count: usize) {
        if count == 0 {
            return;
        }
        self.reads.set(self.reads.get().saturating_add(count));
        self.entropy.set(self.entropy.get().saturating_add(count));
    }

    /// How many draws of secure randomness so far.
    pub fn entropy_draws(&self) -> usize {
        self.entropy.get()
    }

    /// Record a device-fact read (LLP 1069.005 D2): counted in `reads`, not `secret_reads`.
    pub fn observe_fact(&self) {
        self.observe_fact_reads(1);
    }

    /// Record `count` device-fact reads at once (for example from a worker turn envelope).
    pub fn observe_fact_reads(&self, count: usize) {
        self.reads.set(self.reads.get().saturating_add(count));
        self.facts.set(self.facts.get().saturating_add(count));
    }

    /// How many reads of a device fact so far.
    pub fn fact_reads(&self) -> usize {
        self.facts.get()
    }

    /// Record an ambient clock read (LLP 1195.000 D2.2). Distinct from
    /// [`Self::observe_external_read`] and [`Self::observe_entropy`].
    pub fn observe_clock(&self) {
        self.observe_clock_reads(1);
    }

    /// Record `count` ambient clock reads at once.
    pub fn observe_clock_reads(&self, count: usize) {
        if count == 0 {
            return;
        }
        self.clock_reads
            .set(self.clock_reads.get().saturating_add(count));
    }

    /// How many ambient clock reads so far.
    pub fn clock_reads(&self) -> usize {
        self.clock_reads.get()
    }

    /// The answer being made called native code (`native.call`): a device
    /// read, whose reply may hold a private store's data.
    pub fn observe_native_call(&self) {
        self.observe_native_calls(1);
    }

    /// Record `count` synchronous native calls at once (for example from a
    /// worker or ordered turn envelope).
    pub fn observe_native_calls(&self, count: usize) {
        if count == 0 {
            return;
        }
        self.reads.set(self.reads.get().saturating_add(count));
        self.native_calls
            .set(self.native_calls.get().saturating_add(count));
    }

    /// How many synchronous native calls so far.
    pub fn native_calls(&self) -> usize {
        self.native_calls.get()
    }

    /// Snapshot of `(reads, entropy_draws, clock_reads, native_calls)` before an ask.
    pub fn observations(&self) -> (usize, usize, usize, usize) {
        (
            self.reads.get(),
            self.entropy.get(),
            self.clock_reads.get(),
            self.native_calls.get(),
        )
    }

    /// The answer being made watches `topic`: the device announces when it
    /// changes, and the resource is asked again (LLP 1016.002). A watched
    /// answer is the device's, so it counts as a read too.
    pub fn observe_topic(&self, topic: &str) {
        self.observe_external_read();
        let mut topics = self.topics.borrow_mut();
        if !topics.iter().any(|t| t == topic) {
            topics.push(topic.to_owned());
        }
    }

    /// Stage `op` on the socket of resource `resource` for the mutation
    /// being answered or the frame being parsed (LLP 1016.000 D7).
    pub fn stage_socket(&mut self, resource: usize, op: crate::SocketOp) {
        self.sockets.push((resource, op));
    }

    /// Stage `op` on the socket of resource `resource` for the turn of an
    /// answer being run (LLP 1016.000 D7, the amendment of 2026-10-18).
    pub fn stage_answer_socket(&mut self, resource: usize, op: crate::SocketOp) {
        self.answer_sockets.push((resource, op));
    }

    /// The operations turns of answers sent since the last take.
    pub fn take_answer_sockets(&mut self) -> Vec<(usize, crate::SocketOp)> {
        std::mem::take(&mut self.answer_sockets)
    }

    /// Set the turn's socket snapshot (see `socket_buffered`).
    pub fn set_socket_buffered(&mut self, snapshot: Vec<(usize, u64)>) {
        self.socket_buffered = snapshot;
    }

    /// Each open socket's buffered bytes at the start of this turn, by the
    /// index of the resource that owns it.
    pub fn socket_buffered(&self) -> &[(usize, u64)] {
        &self.socket_buffered
    }

    /// Set the turn's queued outbound data-frame snapshot (see `socket_buffered_messages`).
    pub fn set_socket_buffered_messages(&mut self, snapshot: Vec<(usize, u32)>) {
        self.socket_buffered_messages = snapshot;
    }

    /// Each open socket's queued outbound data frames at the start of this turn.
    pub fn socket_buffered_messages(&self) -> &[(usize, u32)] {
        &self.socket_buffered_messages
    }

    /// Set the resources whose active socket was latched closed (#3003).
    pub fn set_socket_closed(&mut self, closed: Vec<usize>) {
        self.socket_closed = closed;
    }

    /// Resources whose active socket was latched closed (#3003).
    pub fn socket_closed(&self) -> &[usize] {
        &self.socket_closed
    }

    /// Set the runner's clock for the call about to be made ([`Store::clock_ms`]).
    pub fn set_clock_ms(&mut self, ms: f64) {
        self.clock_ms = ms;
    }

    /// The runner's clock as the call being made started, ms; zero where no
    /// runner set it (a bake's store).
    pub fn clock_ms(&self) -> f64 {
        self.clock_ms
    }

    /// Set the launch wall-clock epoch at `clock_ms == 0` (LLP 1195.000 D2.1).
    pub fn set_epoch_at_zero(&mut self, epoch: f64) {
        self.epoch_at_zero = epoch;
    }

    /// Unix ms at `clock_ms == 0`; zero at bake or until told by `set_time`.
    pub fn epoch_at_zero(&self) -> f64 {
        self.epoch_at_zero
    }

    /// Set whether the runner's current call has app origin ([`Store::app_origin`]).
    pub fn set_app_origin(&self, app: bool) {
        self.non_app_origin.set(!app);
    }

    /// Whether the runner's current call has app origin (person-initiated or live action).
    pub fn app_origin(&self) -> bool {
        !self.non_app_origin.get()
    }

    /// Set the host's id for the call about to be made ([`Store::call`]).
    pub fn set_call(&self, call: Option<u64>) {
        self.call.set(call);
    }

    /// The host's id for the targeted call being made: the same number at its
    /// `answer_for`, its continuation `dispatch`, and each `parse_for` and
    /// `parse_fetch_for` of its replies; `None` in an untargeted `answer`,
    /// background work, or kept-reply delivery. A source parks a call's state
    /// under it.
    pub fn call(&self) -> Option<u64> {
        self.call.get()
    }

    /// The socket operations staged since the last take, left staged.
    pub fn staged_sockets(&self) -> &[(usize, crate::SocketOp)] {
        &self.sockets
    }

    /// The socket operations staged since the last take.
    pub fn take_sockets(&mut self) -> Vec<(usize, crate::SocketOp)> {
        std::mem::take(&mut self.sockets)
    }

    /// The topics watched since the last take.
    pub fn take_topics(&self) -> Vec<String> {
        std::mem::take(&mut self.topics.borrow_mut())
    }

    /// A durable write changed what `topic` names (LLP 1030.004 D2).
    pub fn announce_topic(&self, topic: &str) {
        let mut announced = self.announced.borrow_mut();
        if !announced.iter().any(|t| t == topic) {
            announced.push(topic.to_owned());
        }
    }

    /// The topics announced since the last take.
    pub fn take_announced(&self) -> Vec<String> {
        std::mem::take(&mut self.announced.borrow_mut())
    }

    pub(crate) fn has_announced(&self) -> bool {
        !self.announced.borrow().is_empty()
    }

    /// How many device-state observations so far, including secret reads.
    pub fn reads(&self) -> usize {
        self.reads.get()
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Record `name`'s value before a write, for `restore`.
    fn remember(&mut self, name: &str) {
        let old = self.values.get(name).cloned();
        self.copied += name.len() + old.as_ref().map_or(0, Vec::len);
        self.undo.push((name.to_string(), old));
    }

    /// Bytes copied to make transactions refusable, since the store was made.
    pub fn copied_bytes(&self) -> usize {
        self.copied
    }
}

impl Store {
    /// The writes recorded so far, in order (the runner journals the new
    /// ones once a commit stands).
    pub(crate) fn writes(&self) -> &[StoreWrite] {
        &self.writes
    }
}

#[cfg(test)]
thread_local! {
    static CHANGED_SCAN_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn take_changed_scan_steps() -> usize {
    CHANGED_SCAN_STEPS.with(|c| c.replace(0))
}

#[cfg(test)]
#[inline]
fn count_changed_scan_step() {
    CHANGED_SCAN_STEPS.with(|c| c.set(c.get() + 1));
}

#[cfg(test)]
mod tests;
