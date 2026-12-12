//! One wake's fulfillment budget (LLP 1162 D3, LLP 1041 D3).
use exact_runner::{CompletionTiming, DataSource, Outcome, Runner};
use std::time::{Duration, Instant};

/// A reply and the transport timing retained for its transaction.
pub type Completion = (u64, Outcome, Option<CompletionTiming>);

/// The count and observed fulfillment cost of one wake.
pub struct Pump<C> {
    clock: C,
    started: Option<Instant>,
    taken: usize,
}

impl<C: Fn() -> Instant> Pump<C> {
    /// Start a pump with a monotonic clock, held by deterministic tests.
    pub fn new(clock: C) -> Self {
        Self {
            clock,
            started: None,
            taken: 0,
        }
    }

    /// Take lazily: the preceding transaction finishes before the next
    /// budget check, and a shaping error leaves later replies queued.
    pub fn take<T>(&mut self, next: impl FnOnce() -> Option<T>) -> Option<T> {
        let now = (self.clock)();
        let started = *self.started.get_or_insert(now);
        if self.taken == 32 || now.saturating_duration_since(started) >= Duration::from_millis(4) {
            return None;
        }
        let outcome = next()?;
        self.taken += 1;
        Some(outcome)
    }

    /// Alternate refusal opportunities and the executor's next ready lane.
    pub fn ready<D: DataSource>(
        &mut self,
        runner: &mut Runner<D>,
        refusal_turn: &mut bool,
        idle: impl Fn() -> bool,
        drain: impl Fn() -> Vec<Completion>,
    ) -> Option<Completion> {
        self.take(|| {
            *refusal_turn = !*refusal_turn;
            let refusal = |runner: &mut Runner<D>| {
                runner
                    .take_request_refusal(idle())
                    .map(|(ticket, outcome)| (ticket, outcome, None))
            };
            if *refusal_turn {
                refusal(runner).or_else(|| drain().pop())
            } else {
                drain().pop().or_else(|| refusal(runner))
            }
        })
    }
}

/// Guard for one host pump turn: suppresses redundant per-drain wakes and emits
/// at most one trailing wake on drop if ready completions still remain.
pub struct PumpScope {
    shared: std::sync::Arc<super::Shared>,
}

impl Drop for PumpScope {
    fn drop(&mut self) {
        end_pump_state(&self.shared);
    }
}

fn end_pump_state(shared: &super::Shared) {
    let mut state = shared.state.lock().unwrap();
    state.pumping = state.pumping.saturating_sub(1);
    if state.pumping == 0 && super::has_ready(&state) {
        super::wake(&mut state);
    }
}

impl super::Core {
    /// Acknowledge a coalesced wake, including turns used by refusal
    /// settlement.
    pub fn begin_pump(&self) {
        // A refusal made by waiting admission keeps its wake (LLP 1162 D1).
        self.shared.state.lock().unwrap().notified = false;
        self.resume_waiting();
        let mut state = self.shared.state.lock().unwrap();
        // A refusal may use this turn instead of a completion. Preserve the
        // completion wake even in that case. An extra empty pump is harmless.
        if super::has_ready(&state) {
            super::wake(&mut state);
        }
    }

    /// Acknowledge a coalesced wake for a pump turn without re-arming wakes
    /// after each drained item. Pair with [`Self::end_pump_batch`] or use
    /// [`Self::pump_scope`].
    pub fn begin_pump_batch(&self) {
        {
            let mut state = self.shared.state.lock().unwrap();
            state.notified = false;
            state.pumping = state.pumping.saturating_add(1);
        }
        self.resume_waiting();
    }

    /// End a pump turn started by [`Self::begin_pump_batch`], emitting one
    /// wake if ready completions still remain.
    pub fn end_pump_batch(&self) {
        end_pump_state(&self.shared);
    }

    /// Begin a pump turn and automatically call [`Self::end_pump_batch`] on drop.
    pub fn pump_scope(&self) -> PumpScope {
        self.begin_pump_batch();
        PumpScope {
            shared: std::sync::Arc::clone(&self.shared),
        }
    }
}
