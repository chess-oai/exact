//! Undo-logged origin maps behind [`super::Origins`]: every commit records only
//! the entries it touches instead of cloning every in-flight ticket and resource
//! ask on checkpoint.

use super::Cause;
use exact_plan::Value;
use std::collections::{BTreeMap, BTreeSet};

enum OriginUndo {
    Ticket(u64, Option<Cause>),
    Asked(usize, Option<Cause>),
    Deferred(usize, Option<(Cause, Vec<Value>)>),
    Then(usize, Option<Cause>),
    BootAsked(usize, bool),
    Untraced(usize, bool),
    WaitingAtActivation(usize, Option<Vec<Value>>),
    ReplaceWaitingAtActivation(BTreeMap<usize, Vec<Value>>),
    ClearBootAsked(BTreeSet<usize>),
}

/// Checkpoint handle for [`super::Origins`].
pub(in crate::runner) struct OriginsSaved {
    pub(super) undo_len: usize,
    pub(super) let_go: usize,
}

/// Private map container guaranteeing every mutation inside a checkpoint records
/// an undo entry.
#[derive(Default)]
pub(super) struct OriginTables {
    tickets: BTreeMap<u64, Cause>,
    asked: BTreeMap<usize, Cause>,
    deferred: BTreeMap<usize, (Cause, Vec<Value>)>,
    thens: BTreeMap<usize, Cause>,
    boot_asked: BTreeSet<usize>,
    untraced: BTreeSet<usize>,
    waiting_at_activation: BTreeMap<usize, Vec<Value>>,
    checkpoint_depth: usize,
    undo: Vec<OriginUndo>,
}

impl OriginTables {
    #[inline]
    fn record(&mut self, entry: OriginUndo) {
        debug_assert!(self.checkpoint_depth > 0);
        #[cfg(test)]
        super::super::each::count_checkpoint_copy();
        self.undo.push(entry);
    }

    pub(super) fn open_checkpoint(&mut self, let_go: usize) -> OriginsSaved {
        self.checkpoint_depth += 1;
        OriginsSaved {
            undo_len: self.undo.len(),
            let_go,
        }
    }

    pub(super) fn commit_checkpoint(&mut self, saved: OriginsSaved) {
        debug_assert!(self.checkpoint_depth > 0);
        self.checkpoint_depth -= 1;
        if self.checkpoint_depth == 0 {
            debug_assert_eq!(saved.undo_len, 0);
            self.undo.clear();
        }
    }

    pub(super) fn rollback_checkpoint(&mut self, saved: OriginsSaved) {
        debug_assert!(self.checkpoint_depth > 0);
        while self.undo.len() > saved.undo_len {
            match self.undo.pop().expect("checked") {
                OriginUndo::Ticket(k, Some(v)) => {
                    self.tickets.insert(k, v);
                }
                OriginUndo::Ticket(k, None) => {
                    self.tickets.remove(&k);
                }
                OriginUndo::Asked(k, Some(v)) => {
                    self.asked.insert(k, v);
                }
                OriginUndo::Asked(k, None) => {
                    self.asked.remove(&k);
                }
                OriginUndo::Deferred(k, Some(v)) => {
                    self.deferred.insert(k, v);
                }
                OriginUndo::Deferred(k, None) => {
                    self.deferred.remove(&k);
                }
                OriginUndo::Then(k, Some(v)) => {
                    self.thens.insert(k, v);
                }
                OriginUndo::Then(k, None) => {
                    self.thens.remove(&k);
                }
                OriginUndo::BootAsked(k, true) => {
                    self.boot_asked.insert(k);
                }
                OriginUndo::BootAsked(k, false) => {
                    self.boot_asked.remove(&k);
                }
                OriginUndo::Untraced(k, true) => {
                    self.untraced.insert(k);
                }
                OriginUndo::Untraced(k, false) => {
                    self.untraced.remove(&k);
                }
                OriginUndo::WaitingAtActivation(k, Some(v)) => {
                    self.waiting_at_activation.insert(k, v);
                }
                OriginUndo::WaitingAtActivation(k, None) => {
                    self.waiting_at_activation.remove(&k);
                }
                OriginUndo::ReplaceWaitingAtActivation(prev) => {
                    self.waiting_at_activation = prev;
                }
                OriginUndo::ClearBootAsked(prev) => {
                    self.boot_asked = prev;
                }
            }
        }
        self.checkpoint_depth -= 1;
        if self.checkpoint_depth == 0 {
            debug_assert!(self.undo.is_empty());
        }
    }

    #[inline]
    pub(super) fn tickets(&self) -> &BTreeMap<u64, Cause> {
        &self.tickets
    }

    #[inline]
    pub(super) fn asked(&self) -> &BTreeMap<usize, Cause> {
        &self.asked
    }

    #[inline]
    pub(super) fn deferred(&self) -> &BTreeMap<usize, (Cause, Vec<Value>)> {
        &self.deferred
    }

    #[inline]
    pub(super) fn thens(&self) -> &BTreeMap<usize, Cause> {
        &self.thens
    }

    #[inline]
    pub(super) fn boot_asked(&self) -> &BTreeSet<usize> {
        &self.boot_asked
    }

    #[inline]
    pub(super) fn untraced(&self) -> &BTreeSet<usize> {
        &self.untraced
    }

    #[inline]
    pub(super) fn waiting_at_activation(&self) -> &BTreeMap<usize, Vec<Value>> {
        &self.waiting_at_activation
    }

    pub(super) fn insert_ticket(&mut self, ticket: u64, cause: Cause) {
        let prev = self.tickets.insert(ticket, cause);
        if self.checkpoint_depth > 0 {
            self.record(OriginUndo::Ticket(ticket, prev));
        }
    }

    pub(super) fn remove_ticket(&mut self, ticket: u64) -> Option<Cause> {
        let prev = self.tickets.remove(&ticket)?;
        if self.checkpoint_depth > 0 {
            self.record(OriginUndo::Ticket(ticket, Some(prev)));
        }
        Some(prev)
    }

    pub(super) fn insert_asked(&mut self, row: usize, cause: Cause) {
        let prev = self.asked.insert(row, cause);
        if self.checkpoint_depth > 0 {
            self.record(OriginUndo::Asked(row, prev));
        }
    }

    pub(super) fn remove_asked(&mut self, row: usize) {
        if let Some(prev) = self.asked.remove(&row) {
            if self.checkpoint_depth > 0 {
                self.record(OriginUndo::Asked(row, Some(prev)));
            }
        }
    }

    pub(super) fn insert_deferred(&mut self, row: usize, value: (Cause, Vec<Value>)) {
        let prev = self.deferred.insert(row, value);
        if self.checkpoint_depth > 0 {
            self.record(OriginUndo::Deferred(row, prev));
        }
    }

    pub(super) fn remove_deferred(&mut self, row: usize) {
        if let Some(prev) = self.deferred.remove(&row) {
            if self.checkpoint_depth > 0 {
                self.record(OriginUndo::Deferred(row, Some(prev)));
            }
        }
    }

    pub(super) fn insert_then(&mut self, mutation: usize, cause: Cause) {
        let prev = self.thens.insert(mutation, cause);
        if self.checkpoint_depth > 0 {
            self.record(OriginUndo::Then(mutation, prev));
        }
    }

    pub(super) fn remove_then(&mut self, mutation: usize) -> Option<Cause> {
        let prev = self.thens.remove(&mutation)?;
        if self.checkpoint_depth > 0 {
            self.record(OriginUndo::Then(mutation, Some(prev)));
        }
        Some(prev)
    }

    pub(super) fn insert_boot_asked(&mut self, row: usize) {
        if self.boot_asked.insert(row) && self.checkpoint_depth > 0 {
            self.record(OriginUndo::BootAsked(row, false));
        }
    }

    pub(super) fn remove_boot_asked(&mut self, row: usize) {
        if self.boot_asked.remove(&row) && self.checkpoint_depth > 0 {
            self.record(OriginUndo::BootAsked(row, true));
        }
    }

    pub(super) fn clear_boot_asked(&mut self) {
        if self.boot_asked.is_empty() {
            return;
        }
        let prev = std::mem::take(&mut self.boot_asked);
        if self.checkpoint_depth > 0 {
            self.record(OriginUndo::ClearBootAsked(prev));
        }
    }

    pub(super) fn insert_untraced(&mut self, row: usize) {
        if self.untraced.insert(row) && self.checkpoint_depth > 0 {
            self.record(OriginUndo::Untraced(row, false));
        }
    }

    pub(super) fn remove_untraced(&mut self, row: usize) {
        if self.untraced.remove(&row) && self.checkpoint_depth > 0 {
            self.record(OriginUndo::Untraced(row, true));
        }
    }

    #[cfg(test)]
    pub(super) fn insert_waiting_at_activation(&mut self, row: usize, args: Vec<Value>) {
        let prev = self.waiting_at_activation.insert(row, args);
        if self.checkpoint_depth > 0 {
            self.record(OriginUndo::WaitingAtActivation(row, prev));
        }
    }

    pub(super) fn remove_waiting_at_activation(&mut self, row: usize) {
        if let Some(prev) = self.waiting_at_activation.remove(&row) {
            if self.checkpoint_depth > 0 {
                self.record(OriginUndo::WaitingAtActivation(row, Some(prev)));
            }
        }
    }

    pub(super) fn replace_waiting_at_activation(
        &mut self,
        next: BTreeMap<usize, Vec<Value>>,
    ) -> BTreeMap<usize, Vec<Value>> {
        let prev = std::mem::replace(&mut self.waiting_at_activation, next);
        if self.checkpoint_depth > 0 {
            self.record(OriginUndo::ReplaceWaitingAtActivation(prev.clone()));
        }
        prev
    }
}
