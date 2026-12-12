//! What a store says about the call being made, beside its entries.
use super::Store;

/// A store's facts about the call being made ([`Store::facts`]), which a store
/// made for that call (a child's, a worker's) copies whole, so none is left
/// behind: a field added to [`Store`] for the call belongs here too.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CallFacts {
    /// [`Store::clock_ms`].
    pub clock_ms: f64,
    /// [`Store::epoch_at_zero`].
    pub epoch_at_zero: f64,
    /// [`Store::call`].
    pub call: Option<u64>,
    /// [`Store::web_callback`].
    pub web_callback: Option<String>,
    /// [`Store::app_origin`].
    pub app_origin: bool,
}

impl Store {
    /// What this store says about the call being made, beside its entries.
    pub fn facts(&self) -> CallFacts {
        CallFacts {
            clock_ms: self.clock_ms,
            epoch_at_zero: self.epoch_at_zero,
            call: self.call(),
            web_callback: self.web_callback.clone(),
            app_origin: self.app_origin(),
        }
    }

    /// Take `facts` whole: a store made for a call another store is making.
    pub fn set_facts(&mut self, facts: CallFacts) {
        self.clock_ms = facts.clock_ms;
        self.epoch_at_zero = facts.epoch_at_zero;
        self.set_call(facts.call);
        self.web_callback = facts.web_callback;
        self.set_app_origin(facts.app_origin);
    }
}
