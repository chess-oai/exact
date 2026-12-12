//! An allocation owns this account, never a session, mailbox or payload.
use crate::{Refusal, Stats};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    Arc, Condvar, Mutex, Weak,
};

#[derive(Default)]
pub(crate) struct Wake {
    pub sequence: Mutex<u64>,
    pub changed: Condvar,
    /// Workers waiting on `changed`, counted under `sequence`'s lock: a
    /// notify with none waiting makes no wake system call.
    pub waiters: AtomicUsize,
}
impl Wake {
    pub fn notify(&self) {
        let mut sequence = self.sequence.lock().unwrap();
        *sequence = sequence.wrapping_add(1);
        // The waiters are interchangeable decode workers: one wakes. A busy one
        // looks for work again when it finishes; the sequence covers a wake
        // that found no one waiting, so with none waiting no system call is made.
        if self.waiters.load(Ordering::Relaxed) > 0 {
            self.changed.notify_one();
        }
    }
    pub fn notify_all(&self) {
        let mut sequence = self.sequence.lock().unwrap();
        *sequence = sequence.wrapping_add(1);
        if self.waiters.load(Ordering::Relaxed) > 0 {
            self.changed.notify_all();
        }
    }
    pub fn sequence(&self) -> u64 {
        *self.sequence.lock().unwrap()
    }
    /// Monotonic, sequence-checked timed wait returning once `(sequence & mask)`
    /// differs from `(observed & mask)` or `timeout` elapses.
    pub fn wait_since_mod(&self, observed: u64, mask: u64, timeout: std::time::Duration) -> u64 {
        let deadline = std::time::Instant::now() + timeout;
        let mut seq = self.sequence.lock().unwrap();
        if (*seq & mask) != (observed & mask) {
            return *seq;
        }
        if timeout.is_zero() {
            return *seq;
        }
        self.waiters.fetch_add(1, Ordering::Relaxed);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            let (next, timed) = self.changed.wait_timeout(seq, remaining).unwrap();
            seq = next;
            if (*seq & mask) != (observed & mask) || timed.timed_out() {
                break;
            }
        }
        self.waiters.fetch_sub(1, Ordering::Relaxed);
        *seq
    }
}

pub(crate) struct BudgetAccount {
    pub usage: Mutex<Stats>,
    /// Decoded bytes this session may hold: pinned, cold, retiring, reserved.
    budget: AtomicU64,
    /// Set when any queued decode in this session parks on budget; cleared once
    /// a check under the gate lock observes none waiting.
    pub(crate) budget_wait: AtomicBool,
    /// Incremented whenever the session is cleared (reset, pause, shutdown).
    pub(crate) clear_epoch: AtomicU64,
    wake: Weak<Wake>,
}
impl BudgetAccount {
    pub fn new(wake: &Arc<Wake>, budget: u64) -> Arc<Self> {
        Arc::new(Self {
            usage: Mutex::new(Stats::default()),
            budget: AtomicU64::new(budget),
            budget_wait: AtomicBool::new(false),
            clear_epoch: AtomicU64::new(0),
            wake: Arc::downgrade(wake),
        })
    }
    /// Serialize capacity changes with reservation admission. Existing charges
    /// survive a shrink, and block new allocations until they fit again.
    pub fn set_budget(&self, budget: u64) -> bool {
        let usage = self.usage.lock().unwrap();
        let old = self.budget.swap(budget, Ordering::Relaxed);
        drop(usage);
        self.notify();
        budget < old
    }
    pub fn available(&self) -> u64 {
        let s = self.usage.lock().unwrap();
        self.budget()
            .saturating_sub(s.resident_bytes + s.reserved_bytes)
    }
    /// Atomic snapshot of `(budget, resident + reserved, cold_bytes)` under one
    /// usage lock, so decode admission never combines an older shortfall with a
    /// newer cold-byte count after a concurrent eviction drops.
    pub fn admission_snapshot(&self) -> (u64, u64, u64) {
        let s = self.usage.lock().unwrap();
        (
            self.budget(),
            s.resident_bytes + s.reserved_bytes,
            s.cold_bytes,
        )
    }
    pub fn budget(&self) -> u64 {
        self.budget.load(Ordering::Relaxed)
    }
    pub fn reserve(self: &Arc<Self>, bytes: u64) -> Result<AllocationReservation, Refusal> {
        let mut usage = self.usage.lock().unwrap();
        let budget = self.budget();
        if bytes > budget {
            return Err(Refusal::TooLarge);
        }
        if bytes > budget.saturating_sub(usage.resident_bytes + usage.reserved_bytes) {
            return Err(Refusal::Budget);
        }
        usage.reserved_bytes += bytes;
        usage.peak_bytes = usage
            .peak_bytes
            .max(usage.resident_bytes + usage.reserved_bytes);
        drop(usage);
        Ok(AllocationReservation {
            charge: AllocationCharge(Arc::new(Allocation {
                account: self.clone(),
                bytes: AtomicU64::new(bytes),
                pins: AtomicUsize::new(0),
                state: Mutex::new(AllocationState {
                    bytes,
                    resident: false,
                    cached: false,
                    pins: 0,
                }),
            })),
        })
    }
    fn notify(&self) {
        if let Some(wake) = self.wake.upgrade() {
            wake.notify();
        }
    }
}

#[derive(Clone, Copy)]
struct AllocationState {
    bytes: u64,
    resident: bool,
    cached: bool,
    pins: usize,
}
impl AllocationState {
    fn subtract(self, s: &mut Stats) {
        if !self.resident {
            s.reserved_bytes -= self.bytes;
            return;
        }
        s.resident_bytes -= self.bytes;
        if self.pins > 0 {
            s.pinned_bytes -= self.bytes;
        } else if self.cached {
            s.cold_bytes -= self.bytes;
        } else {
            s.retiring_bytes -= self.bytes;
        }
    }
    fn add(self, s: &mut Stats) {
        if !self.resident {
            s.reserved_bytes += self.bytes;
            return;
        }
        s.resident_bytes += self.bytes;
        if self.pins > 0 {
            s.pinned_bytes += self.bytes;
        } else if self.cached {
            s.cold_bytes += self.bytes;
        } else {
            s.retiring_bytes += self.bytes;
        }
    }
}
struct Allocation {
    account: Arc<BudgetAccount>,
    /// Lock-free mirrors of `state.bytes` and `state.pins`, updated under `state`.
    bytes: AtomicU64,
    pins: AtomicUsize,
    state: Mutex<AllocationState>,
}
impl Allocation {
    fn change(&self, f: impl FnOnce(&mut AllocationState)) {
        let mut state = self.state.lock().unwrap();
        let mut usage = self.account.usage.lock().unwrap();
        let before = *state;
        state.subtract(&mut usage);
        f(&mut state);
        self.bytes.store(state.bytes, Ordering::Release);
        self.pins.store(state.pins, Ordering::Release);
        state.add(&mut usage);
        let capacity = state.bytes < before.bytes
            || (before.pins > 0 && state.pins == 0 && state.cached)
            || (before.cached && !state.cached && state.pins == 0);
        drop(usage);
        drop(state);
        if capacity {
            self.account.notify();
        }
    }
}
impl Drop for Allocation {
    fn drop(&mut self) {
        self.state
            .get_mut()
            .unwrap()
            .subtract(&mut self.account.usage.lock().unwrap());
        self.account.notify();
    }
}

/// One physical allocation's debit. Cloning shares a debit, never accounts for
/// a new copy. Safe to retain in a native provider beyond runtime destruction.
#[derive(Clone)]
pub struct AllocationCharge(Arc<Allocation>);
impl std::fmt::Debug for AllocationCharge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AllocationCharge")
            .field("bytes", &self.bytes())
            .finish()
    }
}
impl AllocationCharge {
    pub fn bytes(&self) -> u64 {
        self.0.bytes.load(Ordering::Acquire)
    }
    /// Bytes this allocation currently holds in `Stats::retiring_bytes`
    /// (resident, unpinned and no longer cached).
    pub fn retiring_bytes(&self) -> u64 {
        let s = self.0.state.lock().unwrap();
        if s.resident && s.pins == 0 && !s.cached {
            s.bytes
        } else {
            0
        }
    }
    pub(crate) fn pins(&self) -> usize {
        self.0.pins.load(Ordering::Acquire)
    }
    pub(crate) fn cached(&self, cached: bool) {
        self.0.change(|s| s.cached = cached);
    }
    /// Retires this backing from the cold cache once its cache `Image` has been
    /// dropped. If no external owner survives, drops it straight from
    /// `cold_bytes` without a transient `retiring_bytes` spike; otherwise
    /// reclassifies the surviving charge as `retiring_bytes` and notifies workers.
    pub(crate) fn retire(self) {
        match Arc::try_unwrap(self.0) {
            Ok(allocation) => drop(allocation),
            Err(arc) => AllocationCharge(arc).cached(false),
        }
    }
    pub(crate) fn pin(&self) {
        self.0.change(|s| s.pins += 1);
    }
    pub(crate) fn unpin(&self) {
        self.0.change(|s| s.pins -= 1);
    }
    fn promote(&self, actual_bytes: u64) -> Result<(), Refusal> {
        if actual_bytes > self.bytes() {
            return Err(Refusal::ActualExceedsReservation);
        }
        self.0.change(|s| {
            s.bytes = actual_bytes;
            s.resident = true;
        });
        Ok(())
    }
}

/// Preallocation ownership for an additional native/GPU CPU copy. The backing
/// retains `charge()` BEFORE allocation. Drop does not refund surviving clones.
#[derive(Debug)]
pub struct AllocationReservation {
    pub(crate) charge: AllocationCharge,
}
impl AllocationReservation {
    pub fn charge(&self) -> AllocationCharge {
        self.charge.clone()
    }
    /// The caller has already kept allocation within the admitted upper bound.
    pub fn commit(self, actual_bytes: u64) -> Result<AllocationCharge, Refusal> {
        self.charge.promote(actual_bytes)?;
        Ok(self.charge)
    }
}
