//! Session reads, delivery, reclaim and admission checks over the gate's state.
use super::*;

/// Evicted images dropped outside the gate lock: keeps each charge in
/// `cold_bytes` until its payload finishes dropping so concurrent workers and
/// `unheld_bytes()` never observe a transient `retiring_bytes` spike.
pub(super) struct Garbage(Vec<Arc<Image>>);
impl Garbage {
    pub(super) fn new() -> Self {
        Self(Vec::new())
    }
    pub(super) fn push(&mut self, image: Arc<Image>) {
        self.0.push(image);
    }
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
impl Drop for Garbage {
    fn drop(&mut self) {
        for image in self.0.drain(..) {
            let output = image.output.clone();
            let copy = image.copy.clone();
            drop(image);
            output.retire();
            if let Some(copy) = copy {
                copy.retire();
            }
        }
    }
}

pub(super) enum Reclaim {
    Evicted,
    Pending,
    Insufficient,
}

/// Evicts just enough oldest cold entries to cover `short`, accounting for cold
/// bytes already removed into another thread's `Garbage` mid-drop, from the
/// same accounting snapshot that computed `short`.
pub(super) fn reclaim_for_decode(
    session: &mut SessionState,
    short: u64,
    cold_bytes: u64,
    garbage: &mut Garbage,
) -> Reclaim {
    let cold = session.cold_keys();
    let cold_entries: u64 = cold.iter().map(|key| session.entries[key].bytes()).sum();
    debug_assert!(cold_bytes >= cold_entries);
    let reclaiming = cold_bytes.saturating_sub(cold_entries);
    if short > cold_entries.saturating_add(reclaiming) {
        return Reclaim::Insufficient;
    }
    let mut need = short.saturating_sub(reclaiming);
    for cold in cold {
        if need == 0 {
            break;
        }
        need = need.saturating_sub(session.entries[&cold].bytes());
        remove_entry(session, cold, garbage);
        session.evicted += 1;
    }
    if !garbage.is_empty() {
        Reclaim::Evicted
    } else {
        Reclaim::Pending
    }
}

impl RasterLease {
    /// Resident bytes charged to this backing (output plus any CPU copy).
    pub fn resident_bytes(&self) -> u64 {
        self.image.output.bytes() + self.image.copy.as_ref().map_or(0, |c| c.bytes())
    }
    /// Whether another lease or active subscription also pins this backing
    /// (so dropping this lease frees neither bytes nor a subscription slot).
    pub fn is_shared(&self) -> bool {
        let pins = self.image.output.pins();
        debug_assert!(pins >= 1);
        pins > 1
    }
}

impl RasterSession {
    /// Register an optional decode (a zoomed picture's part or whole) excluded
    /// from ordinary [`Self::covering`] reuse until an ordinary request asks.
    pub fn request_optional(&self, demand: Demand) -> Result<RequestId, Refusal> {
        self.subscribe(demand, false, true, true)
    }
    /// Subscribe to an already-ready entry while preserving its `optional`
    /// status; returns [`Refusal::Stale`] if evicted instead of queuing a
    /// decode.
    pub fn request_cached_optional(&self, demand: Demand) -> Result<RequestId, Refusal> {
        self.subscribe(demand, true, false, true)
    }
    /// Ready entries of `source` in `generation` matching `accept` that may
    /// serve, as they are, where an optional decode is wanted: each pinned
    /// one, which [`Self::pin_ready`] shares at no cost in bytes or
    /// subscriptions, and each cold optional one, which
    /// [`Self::request_cached_optional`] attaches. Reports each key, its
    /// resident bytes and whether it is pinned.
    pub fn shareable(
        &self,
        source: u64,
        generation: u64,
        mut accept: impl FnMut(&RasterKey) -> bool,
    ) -> Vec<(RasterKey, u64, bool)> {
        let state = self.owner.gate.inner.state.lock().unwrap();
        let Some(session) = state.sessions.get(&self.id()) else {
            return Vec::new();
        };
        let from = RasterKey {
            source,
            generation,
            pixels: PixelSize::default(),
            variant: 0,
            crop: Crop::default(),
        };
        let max_px = PixelSize {
            width: u32::MAX,
            height: u32::MAX,
        };
        let to = RasterKey {
            source,
            generation,
            pixels: max_px,
            variant: u32::MAX,
            crop: Crop {
                x: u32::MAX,
                y: u32::MAX,
                full: max_px,
            },
        };
        session
            .entries
            .range(from..=to)
            .filter_map(|(key, entry)| {
                let Phase::Ready { image, .. } = &entry.phase else {
                    return None;
                };
                let pinned = image.output.pins() > 0;
                debug_assert!(entry.requests.is_empty() || pinned);
                ((pinned || entry.optional) && accept(key)).then(|| (*key, entry.bytes(), pinned))
            })
            .collect()
    }
    /// `(unheld_bytes(), potential)` from one accounting snapshot: `potential`
    /// subtracts `releasing` unshared held bytes from resident held charges
    /// before clamping to zero, so over-budget sessions after a shrink never
    /// predict capacity that releasing a crop cannot free.
    pub fn unheld_bytes_releasing(&self, releasing: u64) -> (u64, u64) {
        let s = *self.owner.account.usage.lock().unwrap();
        let budget = self.budget();
        let held = s.resident_bytes.saturating_sub(s.cold_bytes);
        (
            budget.saturating_sub(held),
            budget.saturating_sub(held.saturating_sub(releasing)),
        )
    }
    /// Clones a lease from an already-ready, already-pinned entry whose
    /// resident bytes fit the session budget, taking no subscription slot and
    /// leaving `optional` status unchanged. It delivers an undelivered entry,
    /// as [`Self::take_ready`] does: the delivery cell frees, and the entry
    /// stays indexed while the lease lives, whatever its subscribers do.
    pub fn pin_ready(&self, key: RasterKey) -> Option<RasterLease> {
        let mut state = self.owner.gate.inner.state.lock().unwrap();
        let session = state.sessions.get_mut(&self.id())?;
        if session.closed || session.paused {
            return None;
        }
        let budget = session.account.budget();
        let entry = session.entries.get_mut(&key)?;
        let resident = entry.bytes();
        let Phase::Ready { image, delivery } = &mut entry.phase else {
            return None;
        };
        if image.output.pins() == 0 || resident > budget {
            return None;
        }
        let lease = RasterLease::new(image.clone());
        let released = std::mem::take(delivery);
        entry.touched = identity();
        if entry.retain == Retain::Lent {
            entry.retain = Retain::Held;
        }
        if released {
            session.cells -= 1;
        }
        drop(state);
        if released {
            self.owner.gate.inner.wake.notify();
        }
        Some(lease)
    }
    /// Whether subscribing to `key` for a decode peaking at `peak_bytes` needs
    /// more than currently available plus cold-reclaimable bytes. Returns
    /// `false` when `key` is already decoding, ready, or failed and thus joins
    /// without a new decode reservation.
    pub fn decode_needs_reclaim(&self, key: RasterKey, peak_bytes: u64) -> bool {
        let state = self.owner.gate.inner.state.lock().unwrap();
        let Some(session) = state.sessions.get(&self.id()) else {
            return false;
        };
        if session.entries.get(&key).is_some_and(|e| {
            matches!(
                e.phase,
                Phase::Decoding(_) | Phase::Ready { .. } | Phase::Failed(_)
            )
        }) {
            return false;
        }
        let (budget, used, cold_bytes) = session.account.admission_snapshot();
        peak_bytes.saturating_add(used.saturating_sub(cold_bytes)) > budget
    }
    /// Take the next ready result whose delivery cell is still occupied,
    /// freeing its delivery cell immediately and pinning a lease for one of
    /// its subscribers. Returns `None` once no delivery cell is ready.
    pub fn take_next_delivery(&self) -> Option<(RequestId, ViewKey, RasterLease)> {
        let mut state = self.owner.gate.inner.state.lock().unwrap();
        let session = state.sessions.get_mut(&self.id())?;
        let key = session
            .entries
            .iter()
            .find(|(_, e)| {
                !e.requests.is_empty() && matches!(e.phase, Phase::Ready { delivery: true, .. })
            })
            .map(|(k, _)| *k)?;
        let entry = session.entries.get_mut(&key)?;
        let req = *entry.requests.iter().next()?;
        let view = session.requests.get(&req)?.demand.view;
        let Phase::Ready { image, delivery } = &mut entry.phase else {
            return None;
        };
        if *delivery {
            *delivery = false;
            session.cells -= 1;
        }
        let lease = RasterLease::new(image.clone());
        entry.touched = identity();
        if entry.retain == Retain::Lent {
            entry.retain = Retain::Held;
        }
        drop(state);
        self.owner.gate.inner.wake.notify();
        Some((req, view, lease))
    }
    /// Monotonic sequence bumped whenever a session's ready results, failures,
    /// budget waits or cancellations occur.
    pub fn session_sequence(&self) -> u64 {
        self.owner.session_wake.sequence()
    }
    /// Waits, up to `timeout`, for any session change since `observed` (a
    /// [`Self::session_sequence`]), and returns the sequence then.
    pub fn wait_session_since(&self, observed: u64, timeout: Duration) -> u64 {
        self.owner
            .session_wake
            .wait_since_mod(observed, u64::MAX, timeout)
    }
    /// Snapshot of requests parked on budget along with `(held, reserved, budget)`.
    /// Lock-free when no request in this session has parked on budget.
    pub fn budget_wait_notice(&self) -> Option<(Vec<u64>, u64, u64, u64)> {
        if !self.owner.account.budget_wait.load(Ordering::Acquire) {
            return None;
        }
        let state = self.owner.gate.inner.state.lock().unwrap();
        let Some(session) = state.sessions.get(&self.id()) else {
            self.owner
                .account
                .budget_wait
                .store(false, Ordering::Release);
            return None;
        };
        let mut ids = Vec::new();
        for entry in session.entries.values() {
            if matches!(entry.phase, Phase::Queued { budget: true }) {
                ids.extend(entry.requests.iter().map(|id| id.get()));
            }
        }
        if ids.is_empty() {
            self.owner
                .account
                .budget_wait
                .store(false, Ordering::Release);
            return None;
        }
        ids.sort_unstable();
        let usage = *self.owner.account.usage.lock().unwrap();
        let held = usage.pinned_bytes + usage.retiring_bytes;
        Some((ids, held, usage.reserved_bytes, self.budget()))
    }
    /// Monotonic counter incremented on session reset, pause, or shutdown.
    pub fn clear_epoch(&self) -> u64 {
        self.owner.account.clear_epoch.load(Ordering::Acquire)
    }
    /// Whether this session currently holds any completed decode waiting in a
    /// delivery cell.
    pub fn has_ready_deliveries(&self) -> bool {
        let state = self.owner.gate.inner.state.lock().unwrap();
        let Some(session) = state.sessions.get(&self.id()) else {
            return false;
        };
        session.cells > 0
            && session
                .entries
                .values()
                .any(|e| matches!(e.phase, Phase::Ready { delivery: true, .. }))
    }
}

pub(super) fn enforce_cold_limit(s: &mut SessionState, garbage: &mut Garbage) {
    if s.entries.len() <= COLD_ENTRIES {
        return;
    }
    // Under the limit (most calls) nothing is gathered. Over it, the oldest
    // `excess` are selected, not the whole list sorted; which go is the same.
    let excess = s.cold_count().saturating_sub(COLD_ENTRIES);
    if excess == 0 {
        return;
    }
    let mut cold = s.cold();
    if excess < cold.len() {
        cold.select_nth_unstable(excess - 1);
    }
    for (_, key) in cold.into_iter().take(excess) {
        remove_entry(s, key, garbage);
        s.evicted += 1;
    }
}

pub(super) fn validate(d: Demand) -> Result<(), Refusal> {
    let natural = d.metadata.natural;
    if natural.width == 0
        || natural.height == 0
        || d.key.pixels.width == 0
        || d.key.pixels.height == 0
    {
        return Err(Refusal::InvalidDimensions);
    }
    if d.metadata.encoded_bytes > MAX_ENCODED_BYTES {
        return Err(Refusal::EncodedLimit);
    }
    if d.metadata.header_bytes > MAX_HEADER_BYTES
        || d.metadata.header_bytes > d.metadata.encoded_bytes
    {
        return Err(Refusal::HeaderLimit);
    }
    if u64::from(natural.width) * u64::from(natural.height) > MAX_SOURCE_PIXELS {
        return Err(Refusal::SourcePixels);
    }
    // The variant names the output's storage, and with it the bytes a pixel
    // costs (LLP 1100 D7); an unknown one is refused.
    let bytes = variant::bytes_per_pixel(d.key.variant).ok_or(Refusal::InvalidDimensions)?;
    let minimum = u64::from(d.key.pixels.width)
        .checked_mul(bytes)
        .ok_or(Refusal::Overflow)?;
    let output = d
        .cost
        .stride
        .checked_mul(u64::from(d.cost.height))
        .ok_or(Refusal::Overflow)?;
    if d.cost.height != d.key.pixels.height
        || d.cost.stride < minimum
        || d.cost.output_bytes != output
    {
        return Err(Refusal::InvalidDimensions);
    }
    d.cost.peak()?;
    Ok(())
}
