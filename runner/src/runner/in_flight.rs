//! What the agent sees in flight: the requests out by target and ticket
//! (`state.pending`), what `settle` waits on, what the server holds
//! (`clock held`) and the open streams (`state.streams`).

use super::*;
use std::collections::HashMap;

#[derive(Clone)]
struct PendingSlot {
    req: PendingReq,
    prev: Option<usize>,
    next: Option<usize>,
}

#[derive(Clone)]
enum TargetSlots {
    One(usize),
    Many(Vec<usize>),
}

/// Checkpoint handle for [`PendingTable`].
pub(in crate::runner) struct PendingCheckpoint {
    undo_len: usize,
}

enum PendingUndo {
    PopPush {
        ticket: u64,
    },
    RestoreRemoved {
        req: PendingReq,
        prev_ticket: Option<u64>,
        target_pos: usize,
        socket_pos: Option<usize>,
    },
    Rekey {
        old_ticket: u64,
        new_ticket: u64,
    },
    RestoreMut {
        ticket: u64,
        old_req: PendingReq,
    },
    RestoreAll(Vec<PendingReq>),
}

/// Requests in flight, preserving insertion order while indexing by ticket,
/// [`Target`], open sockets, and active module instances for O(1) lookup,
/// insertion, removal, and health checks.
#[derive(Default)]
pub(in crate::runner) struct PendingTable {
    slots: Vec<Option<PendingSlot>>,
    free: Vec<usize>,
    head: Option<usize>,
    tail: Option<usize>,
    len: usize,
    socket_slots: Vec<usize>,
    live_modules: Vec<(super::retirement::ModuleInstance, usize)>,
    removed_tickets: Vec<u64>,
    needs_full_origin_prune: bool,
    by_ticket: HashMap<u64, usize>,
    by_target: HashMap<Target, TargetSlots>,
    checkpoint_depth: usize,
    undo: Vec<PendingUndo>,
}

pub(in crate::runner) struct PendingIter<'a> {
    slots: &'a [Option<PendingSlot>],
    cur: Option<usize>,
    #[cfg(test)]
    count_probes: bool,
}

impl<'a> Iterator for PendingIter<'a> {
    type Item = &'a PendingReq;

    fn next(&mut self) -> Option<Self::Item> {
        let idx = self.cur?;
        let slot = self.slots[idx].as_ref().expect("live pending slot");
        self.cur = slot.next;
        #[cfg(test)]
        if self.count_probes {
            super::each::count_pending_probe();
        }
        Some(&slot.req)
    }
}

enum TargetSlice<'a> {
    Empty,
    One(Option<usize>),
    Many(std::slice::Iter<'a, usize>),
}

pub(in crate::runner) struct TargetPendingIter<'a> {
    slots: &'a [Option<PendingSlot>],
    inner: TargetSlice<'a>,
}

impl<'a> Iterator for TargetPendingIter<'a> {
    type Item = &'a PendingReq;

    fn next(&mut self) -> Option<Self::Item> {
        let idx = match &mut self.inner {
            TargetSlice::Empty => return None,
            TargetSlice::One(slot) => slot.take()?,
            TargetSlice::Many(iter) => *iter.next()?,
        };
        #[cfg(test)]
        super::each::count_pending_probe();
        Some(&self.slots[idx].as_ref().expect("live pending slot").req)
    }
}

impl PendingTable {
    #[inline]
    fn is_socket(req: &PendingReq) -> bool {
        req.stream.and_then(|s| s.socket).is_some()
    }

    #[cfg(test)]
    #[inline]
    pub(in crate::runner) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(in crate::runner) fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(in crate::runner) fn open_checkpoint(&mut self) -> PendingCheckpoint {
        self.checkpoint_depth += 1;
        PendingCheckpoint {
            undo_len: self.undo.len(),
        }
    }

    pub(in crate::runner) fn commit_checkpoint(&mut self, c: PendingCheckpoint) {
        debug_assert!(self.checkpoint_depth > 0);
        self.checkpoint_depth -= 1;
        if self.checkpoint_depth == 0 {
            debug_assert_eq!(c.undo_len, 0);
            self.undo.clear();
        }
    }

    pub(in crate::runner) fn rollback_checkpoint(&mut self, c: PendingCheckpoint) {
        debug_assert!(self.checkpoint_depth > 0);
        while self.undo.len() > c.undo_len {
            let entry = self.undo.pop().expect("checked");
            self.apply_undo(entry);
        }
        self.removed_tickets.clear();
        self.needs_full_origin_prune = true;
        self.checkpoint_depth -= 1;
        if self.checkpoint_depth == 0 {
            debug_assert!(self.undo.is_empty());
        }
        #[cfg(debug_assertions)]
        debug_assert!(self.invariants_hold());
    }

    #[cfg(debug_assertions)]
    fn invariants_hold(&self) -> bool {
        let mut count = 0usize;
        let mut prev = None;
        let mut cur = self.head;
        let mut expected_sockets = 0usize;
        let mut expected_modules = 0usize;
        while let Some(idx) = cur {
            let Some(slot) = self.slots.get(idx).and_then(Option::as_ref) else {
                return false;
            };
            if slot.prev != prev {
                return false;
            }
            if self.by_ticket.get(&slot.req.ticket) != Some(&idx) {
                return false;
            }
            let in_target = match self.by_target.get(&slot.req.target) {
                Some(TargetSlots::One(s)) => *s == idx,
                Some(TargetSlots::Many(many)) => many.contains(&idx),
                None => false,
            };
            if !in_target {
                return false;
            }
            if Self::is_socket(&slot.req) {
                expected_sockets += 1;
            }
            if slot.req.module.is_some() {
                expected_modules += 1;
            }
            prev = Some(idx);
            cur = slot.next;
            count += 1;
        }
        let target_total: usize = self
            .by_target
            .values()
            .map(|slots| match slots {
                TargetSlots::One(_) => 1,
                TargetSlots::Many(many) => many.len(),
            })
            .sum();
        let module_total: usize = self.live_modules.iter().map(|(_, c)| *c).sum();
        count == self.len
            && self.len == self.by_ticket.len()
            && target_total == self.len
            && prev == self.tail
            && expected_sockets == self.socket_slots.len()
            && expected_modules == module_total
    }

    fn apply_undo(&mut self, entry: PendingUndo) {
        match entry {
            PendingUndo::PopPush { ticket } => {
                let slot = self.by_ticket.remove(&ticket).expect("pushed ticket");
                let _ = self.remove_slot_raw(slot);
            }
            PendingUndo::RestoreRemoved {
                req,
                prev_ticket,
                target_pos,
                socket_pos,
            } => {
                self.restore_removed_raw(req, prev_ticket, target_pos, socket_pos);
            }
            PendingUndo::Rekey {
                old_ticket,
                new_ticket,
            } => {
                let slot = self.by_ticket.remove(&new_ticket).expect("rekeyed ticket");
                self.by_ticket.insert(old_ticket, slot);
                let req = &mut self.slots[slot].as_mut().expect("ticket slot").req;
                debug_assert_eq!(req.ticket, new_ticket);
                req.ticket = old_ticket;
            }
            PendingUndo::RestoreMut { ticket, old_req } => {
                let &slot = self.by_ticket.get(&ticket).expect("mutated ticket");
                let req = &mut self.slots[slot].as_mut().expect("ticket slot").req;
                debug_assert_eq!(
                    (req.ticket, req.target, Self::is_socket(req), &req.module),
                    (
                        old_req.ticket,
                        old_req.target,
                        Self::is_socket(&old_req),
                        &old_req.module,
                    )
                );
                *req = old_req;
            }
            PendingUndo::RestoreAll(reqs) => {
                self.clear_raw();
                for req in reqs {
                    self.push_raw(req);
                }
            }
        }
    }

    fn clear_raw(&mut self) {
        self.slots.clear();
        self.free.clear();
        self.head = None;
        self.tail = None;
        self.len = 0;
        self.socket_slots.clear();
        self.live_modules.clear();
        self.removed_tickets.clear();
        self.needs_full_origin_prune = true;
        self.by_ticket.clear();
        self.by_target.clear();
    }

    pub(in crate::runner) fn clear(&mut self) {
        if self.checkpoint_depth > 0 && self.len > 0 {
            let snap = self.snapshot();
            #[cfg(test)]
            for _ in 0..snap.len() {
                super::each::count_checkpoint_copy();
            }
            self.undo.push(PendingUndo::RestoreAll(snap));
        }
        self.clear_raw();
    }

    pub(in crate::runner) fn has_failed_module(&self) -> bool {
        self.live_modules.iter().any(|(m, _)| m.failure().is_some())
    }

    pub(in crate::runner) fn prune_tickets<S>(
        &mut self,
        state: &mut S,
        mut remove_one: impl FnMut(&mut S, u64),
        mut retain_missing: impl FnMut(&mut S, &mut dyn FnMut(u64) -> bool),
    ) {
        if std::mem::take(&mut self.needs_full_origin_prune) {
            self.removed_tickets.clear();
            let by_ticket = &self.by_ticket;
            let mut contains = |t: u64| {
                #[cfg(test)]
                super::each::count_pending_probe();
                by_ticket.contains_key(&t)
            };
            retain_missing(state, &mut contains);
        } else {
            for ticket in self.removed_tickets.drain(..) {
                #[cfg(test)]
                super::each::count_pending_probe();
                if !self.by_ticket.contains_key(&ticket) {
                    remove_one(state, ticket);
                }
            }
        }
    }

    fn push_raw(&mut self, req: PendingReq) {
        let ticket = req.ticket;
        let target = req.target;
        let socket = Self::is_socket(&req);
        if let Some(module) = &req.module {
            if let Some((_, count)) = self.live_modules.iter_mut().find(|(m, _)| m == module) {
                *count += 1;
            } else {
                self.live_modules.push((module.clone(), 1));
            }
        }
        debug_assert!(!self.by_ticket.contains_key(&ticket), "duplicate ticket");
        let prev = self.tail;
        let entry = PendingSlot {
            req,
            prev,
            next: None,
        };
        let slot = match self.free.pop() {
            Some(idx) => {
                debug_assert!(self.slots[idx].is_none());
                self.slots[idx] = Some(entry);
                idx
            }
            None => {
                let idx = self.slots.len();
                self.slots.push(Some(entry));
                idx
            }
        };
        match prev {
            Some(p) => self.slots[p].as_mut().expect("tail slot").next = Some(slot),
            None => self.head = Some(slot),
        }
        self.tail = Some(slot);
        self.len += 1;
        if socket {
            self.socket_slots.push(slot);
        }
        self.by_ticket.insert(ticket, slot);
        match self.by_target.entry(target) {
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(TargetSlots::One(slot));
            }
            std::collections::hash_map::Entry::Occupied(mut o) => match o.get_mut() {
                TargetSlots::One(first) => {
                    let first = *first;
                    *o.get_mut() = TargetSlots::Many(vec![first, slot]);
                }
                TargetSlots::Many(many) => many.push(slot),
            },
        }
        debug_assert_eq!(self.len, self.by_ticket.len());
    }

    pub(in crate::runner) fn push(&mut self, req: PendingReq) {
        if self.checkpoint_depth > 0 {
            #[cfg(test)]
            super::each::count_checkpoint_copy();
            self.undo.push(PendingUndo::PopPush { ticket: req.ticket });
        }
        self.push_raw(req);
    }

    fn restore_removed_raw(
        &mut self,
        req: PendingReq,
        prev_ticket: Option<u64>,
        target_pos: usize,
        socket_pos: Option<usize>,
    ) {
        let ticket = req.ticket;
        let target = req.target;
        debug_assert!(!self.by_ticket.contains_key(&ticket), "duplicate ticket");
        if let Some(module) = &req.module {
            if let Some((_, count)) = self.live_modules.iter_mut().find(|(m, _)| m == module) {
                *count += 1;
            } else {
                self.live_modules.push((module.clone(), 1));
            }
        }
        let prev = prev_ticket.map(|pt| *self.by_ticket.get(&pt).expect("prev_ticket present"));
        let next = match prev {
            Some(p) => self.slots[p].as_ref().expect("prev slot").next,
            None => self.head,
        };
        let entry = PendingSlot { req, prev, next };
        let slot = match self.free.pop() {
            Some(idx) => {
                debug_assert!(self.slots[idx].is_none());
                self.slots[idx] = Some(entry);
                idx
            }
            None => {
                let idx = self.slots.len();
                self.slots.push(Some(entry));
                idx
            }
        };
        match prev {
            Some(p) => self.slots[p].as_mut().expect("prev slot").next = Some(slot),
            None => self.head = Some(slot),
        }
        match next {
            Some(n) => self.slots[n].as_mut().expect("next slot").prev = Some(slot),
            None => self.tail = Some(slot),
        }
        self.len += 1;
        if let Some(pos) = socket_pos {
            self.socket_slots.insert(pos, slot);
        }
        self.by_ticket.insert(ticket, slot);
        match self.by_target.entry(target) {
            std::collections::hash_map::Entry::Vacant(v) => {
                debug_assert_eq!(target_pos, 0);
                v.insert(TargetSlots::One(slot));
            }
            std::collections::hash_map::Entry::Occupied(mut o) => match o.get_mut() {
                TargetSlots::One(existing) => {
                    let existing = *existing;
                    if target_pos == 0 {
                        *o.get_mut() = TargetSlots::Many(vec![slot, existing]);
                    } else {
                        debug_assert_eq!(target_pos, 1);
                        *o.get_mut() = TargetSlots::Many(vec![existing, slot]);
                    }
                }
                TargetSlots::Many(many) => many.insert(target_pos, slot),
            },
        }
        debug_assert_eq!(self.len, self.by_ticket.len());
    }

    fn remove_slot_raw(&mut self, slot: usize) -> (PendingReq, Option<u64>, usize, Option<usize>) {
        let entry = self.slots[slot].take().expect("occupied pending slot");
        let prev_ticket = entry
            .prev
            .map(|p| self.slots[p].as_ref().expect("prev slot").req.ticket);
        match entry.prev {
            Some(p) => self.slots[p].as_mut().expect("prev slot").next = entry.next,
            None => self.head = entry.next,
        }
        match entry.next {
            Some(n) => self.slots[n].as_mut().expect("next slot").prev = entry.prev,
            None => self.tail = entry.prev,
        }
        self.len -= 1;
        let mut socket_pos = None;
        if Self::is_socket(&entry.req) {
            if let Some(pos) = self.socket_slots.iter().position(|&s| s == slot) {
                self.socket_slots.remove(pos);
                socket_pos = Some(pos);
            } else {
                debug_assert!(false, "socket slot missing from socket_slots");
            }
        }
        if let Some(module) = &entry.req.module {
            if let Some(pos) = self.live_modules.iter().position(|(m, _)| m == module) {
                self.live_modules[pos].1 -= 1;
                if self.live_modules[pos].1 == 0 {
                    self.live_modules.swap_remove(pos);
                }
            } else {
                debug_assert!(false, "module missing from live_modules");
            }
        }
        if !self.needs_full_origin_prune {
            self.removed_tickets.push(entry.req.ticket);
        }
        let mut target_pos = 0usize;
        match self.by_target.entry(entry.req.target) {
            std::collections::hash_map::Entry::Occupied(mut o) => match o.get_mut() {
                TargetSlots::One(s) => {
                    debug_assert_eq!(*s, slot);
                    o.remove();
                }
                TargetSlots::Many(many) => {
                    let pos = many
                        .iter()
                        .position(|&s| s == slot)
                        .expect("slot in target index");
                    target_pos = pos;
                    many.remove(pos);
                    if many.len() == 1 {
                        let only = many[0];
                        *o.get_mut() = TargetSlots::One(only);
                    }
                }
            },
            std::collections::hash_map::Entry::Vacant(_) => {
                debug_assert!(false, "target missing from by_target");
            }
        }
        if self.len == 0 {
            self.slots.clear();
            self.free.clear();
            debug_assert!(self.head.is_none() && self.tail.is_none());
            debug_assert!(self.by_ticket.is_empty() && self.by_target.is_empty());
            debug_assert!(self.socket_slots.is_empty());
        } else {
            self.free.push(slot);
        }
        (entry.req, prev_ticket, target_pos, socket_pos)
    }

    fn remove_slot(&mut self, slot: usize) -> PendingReq {
        let (req, prev_ticket, target_pos, socket_pos) = self.remove_slot_raw(slot);
        if self.checkpoint_depth > 0 {
            #[cfg(test)]
            super::each::count_checkpoint_copy();
            self.undo.push(PendingUndo::RestoreRemoved {
                req: req.clone(),
                prev_ticket,
                target_pos,
                socket_pos,
            });
        }
        req
    }

    pub(in crate::runner) fn remove_ticket(&mut self, ticket: u64) -> Option<PendingReq> {
        #[cfg(test)]
        super::each::count_pending_probe();
        let slot = self.by_ticket.remove(&ticket)?;
        let req = self.remove_slot(slot);
        debug_assert_eq!(req.ticket, ticket);
        Some(req)
    }

    pub(in crate::runner) fn remove_first_for_target(
        &mut self,
        target: Target,
    ) -> Option<PendingReq> {
        #[cfg(test)]
        super::each::count_pending_probe();
        let slot = match self.by_target.get(&target)? {
            TargetSlots::One(s) => *s,
            TargetSlots::Many(many) => many[0],
        };
        let ticket = self.slots[slot].as_ref().expect("target slot").req.ticket;
        let removed_slot = self.by_ticket.remove(&ticket);
        debug_assert_eq!(removed_slot, Some(slot));
        Some(self.remove_slot(slot))
    }

    pub(in crate::runner) fn rekey_ticket(
        &mut self,
        old_ticket: u64,
        new_ticket: u64,
    ) -> Option<&mut PendingReq> {
        #[cfg(test)]
        super::each::count_pending_probe();
        let slot = self.by_ticket.remove(&old_ticket)?;
        debug_assert!(!self.by_ticket.contains_key(&new_ticket));
        self.by_ticket.insert(new_ticket, slot);
        let req = &mut self.slots[slot].as_mut().expect("ticket slot").req;
        debug_assert_eq!(req.ticket, old_ticket);
        req.ticket = new_ticket;
        if self.checkpoint_depth > 0 {
            #[cfg(test)]
            super::each::count_checkpoint_copy();
            self.undo.push(PendingUndo::Rekey {
                old_ticket,
                new_ticket,
            });
            let old_req = req.clone();
            #[cfg(test)]
            super::each::count_checkpoint_copy();
            self.undo.push(PendingUndo::RestoreMut {
                ticket: new_ticket,
                old_req,
            });
        }
        Some(req)
    }

    pub(in crate::runner) fn get(&self, ticket: u64) -> Option<&PendingReq> {
        #[cfg(test)]
        super::each::count_pending_probe();
        let &slot = self.by_ticket.get(&ticket)?;
        let req = &self.slots[slot].as_ref().expect("ticket slot").req;
        debug_assert_eq!(req.ticket, ticket);
        Some(req)
    }

    pub(in crate::runner) fn get_mut(&mut self, ticket: u64) -> Option<&mut PendingReq> {
        #[cfg(test)]
        super::each::count_pending_probe();
        let &slot = self.by_ticket.get(&ticket)?;
        let req = &mut self.slots[slot].as_mut().expect("ticket slot").req;
        debug_assert_eq!(req.ticket, ticket);
        if self.checkpoint_depth > 0 {
            #[cfg(test)]
            super::each::count_checkpoint_copy();
            self.undo.push(PendingUndo::RestoreMut {
                ticket,
                old_req: req.clone(),
            });
        }
        Some(req)
    }

    pub(in crate::runner) fn contains_ticket(&self, ticket: u64) -> bool {
        #[cfg(test)]
        super::each::count_pending_probe();
        self.by_ticket.contains_key(&ticket)
    }

    #[cfg(debug_assertions)]
    pub(in crate::runner) fn contains_ticket_unchecked(&self, ticket: u64) -> bool {
        self.by_ticket.contains_key(&ticket)
    }

    pub(in crate::runner) fn has_target(&self, target: Target) -> bool {
        #[cfg(test)]
        super::each::count_pending_probe();
        self.by_target.contains_key(&target)
    }

    pub(in crate::runner) fn target_count(&self, target: Target) -> usize {
        #[cfg(test)]
        super::each::count_pending_probe();
        match self.by_target.get(&target) {
            None => 0,
            Some(TargetSlots::One(_)) => 1,
            Some(TargetSlots::Many(many)) => many.len(),
        }
    }

    pub(in crate::runner) fn first_for_target(&self, target: Target) -> Option<&PendingReq> {
        #[cfg(test)]
        super::each::count_pending_probe();
        let slot = match self.by_target.get(&target)? {
            TargetSlots::One(s) => *s,
            TargetSlots::Many(many) => many[0],
        };
        Some(&self.slots[slot].as_ref().expect("target slot").req)
    }

    pub(in crate::runner) fn first_for_target_mut(
        &mut self,
        target: Target,
    ) -> Option<&mut PendingReq> {
        #[cfg(test)]
        super::each::count_pending_probe();
        let slot = match self.by_target.get(&target)? {
            TargetSlots::One(s) => *s,
            TargetSlots::Many(many) => many[0],
        };
        let req = &mut self.slots[slot].as_mut().expect("target slot").req;
        if self.checkpoint_depth > 0 {
            #[cfg(test)]
            super::each::count_checkpoint_copy();
            self.undo.push(PendingUndo::RestoreMut {
                ticket: req.ticket,
                old_req: req.clone(),
            });
        }
        Some(req)
    }

    pub(in crate::runner) fn for_target(&self, target: Target) -> TargetPendingIter<'_> {
        #[cfg(test)]
        super::each::count_pending_probe();
        let inner = match self.by_target.get(&target) {
            None => TargetSlice::Empty,
            Some(TargetSlots::One(s)) => TargetSlice::One(Some(*s)),
            Some(TargetSlots::Many(many)) => TargetSlice::Many(many.iter()),
        };
        TargetPendingIter {
            slots: &self.slots,
            inner,
        }
    }

    pub(in crate::runner) fn for_target_mut(
        &mut self,
        target: Target,
        mut f: impl FnMut(&mut PendingReq),
    ) {
        #[cfg(test)]
        super::each::count_pending_probe();
        match self.by_target.get(&target) {
            None => {}
            Some(&TargetSlots::One(slot)) => {
                #[cfg(test)]
                super::each::count_pending_probe();
                let record = self.checkpoint_depth > 0;
                let req = &mut self.slots[slot].as_mut().expect("target slot").req;
                let (ticket, old_target, was_socket, old_module) = (
                    req.ticket,
                    req.target,
                    Self::is_socket(req),
                    req.module.clone(),
                );
                if record {
                    #[cfg(test)]
                    super::each::count_checkpoint_copy();
                    self.undo.push(PendingUndo::RestoreMut {
                        ticket,
                        old_req: req.clone(),
                    });
                }
                f(req);
                debug_assert_eq!(
                    (req.ticket, req.target, Self::is_socket(req), &req.module),
                    (ticket, old_target, was_socket, &old_module)
                );
            }
            Some(TargetSlots::Many(many)) => {
                let slots = many.clone();
                let record = self.checkpoint_depth > 0;
                for slot in slots {
                    #[cfg(test)]
                    super::each::count_pending_probe();
                    let req = &mut self.slots[slot].as_mut().expect("target slot").req;
                    let (ticket, old_target, was_socket, old_module) = (
                        req.ticket,
                        req.target,
                        Self::is_socket(req),
                        req.module.clone(),
                    );
                    if record {
                        #[cfg(test)]
                        super::each::count_checkpoint_copy();
                        self.undo.push(PendingUndo::RestoreMut {
                            ticket,
                            old_req: req.clone(),
                        });
                    }
                    f(req);
                    debug_assert_eq!(
                        (req.ticket, req.target, Self::is_socket(req), &req.module),
                        (ticket, old_target, was_socket, &old_module)
                    );
                }
            }
        }
    }

    pub(in crate::runner) fn iter(&self) -> PendingIter<'_> {
        PendingIter {
            slots: &self.slots,
            cur: self.head,
            #[cfg(test)]
            count_probes: true,
        }
    }

    #[cfg(debug_assertions)]
    pub(in crate::runner) fn iter_unchecked(&self) -> PendingIter<'_> {
        PendingIter {
            slots: &self.slots,
            cur: self.head,
            #[cfg(test)]
            count_probes: false,
        }
    }

    pub(in crate::runner) fn for_each_mut(&mut self, mut f: impl FnMut(&mut PendingReq)) {
        let mut cur = self.head;
        let record = self.checkpoint_depth > 0;
        while let Some(idx) = cur {
            #[cfg(test)]
            super::each::count_pending_probe();
            let slot = self.slots[idx].as_mut().expect("live pending slot");
            let next = slot.next;
            let (ticket, target, was_socket, old_module) = (
                slot.req.ticket,
                slot.req.target,
                Self::is_socket(&slot.req),
                slot.req.module.clone(),
            );
            if record {
                #[cfg(test)]
                super::each::count_checkpoint_copy();
                self.undo.push(PendingUndo::RestoreMut {
                    ticket,
                    old_req: slot.req.clone(),
                });
            }
            f(&mut slot.req);
            debug_assert_eq!(
                (
                    slot.req.ticket,
                    slot.req.target,
                    Self::is_socket(&slot.req),
                    &slot.req.module,
                ),
                (ticket, target, was_socket, &old_module)
            );
            cur = next;
        }
    }

    pub(in crate::runner) fn for_each_socket_mut(&mut self, mut f: impl FnMut(&mut PendingReq)) {
        if self.socket_slots.is_empty() {
            return;
        }
        let record = self.checkpoint_depth > 0;
        let mut idx = 0;
        while idx < self.socket_slots.len() {
            #[cfg(test)]
            super::each::count_pending_probe();
            let slot = self.socket_slots[idx];
            let req = &mut self.slots[slot].as_mut().expect("socket slot").req;
            let (ticket, target) = (req.ticket, req.target);
            if record {
                #[cfg(test)]
                super::each::count_checkpoint_copy();
                self.undo.push(PendingUndo::RestoreMut {
                    ticket,
                    old_req: req.clone(),
                });
            }
            f(req);
            debug_assert_eq!((req.ticket, req.target), (ticket, target));
            debug_assert!(Self::is_socket(req));
            idx += 1;
        }
    }

    fn snapshot(&self) -> Vec<PendingReq> {
        let mut out = Vec::with_capacity(self.len);
        let mut cur = self.head;
        while let Some(idx) = cur {
            let slot = self.slots[idx].as_ref().expect("live pending slot");
            out.push(slot.req.clone());
            cur = slot.next;
        }
        debug_assert_eq!(out.len(), self.len);
        out
    }
}

#[cfg(test)]
impl std::fmt::Debug for PendingTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut list = f.debug_list();
        let mut cur = self.head;
        while let Some(idx) = cur {
            let slot = self.slots[idx].as_ref().expect("live pending slot");
            list.entry(&slot.req);
            cur = slot.next;
        }
        list.finish()
    }
}

impl PendingReq {
    /// In flight: every request, a stream until its first value commits, and an
    /// upload until its reply. What `pending(…)` reads, held requests included.
    pub(super) fn in_flight(&self) -> bool {
        self.upload || self.stream.is_none_or(|s| s.messages == 0)
    }

    pub(super) fn unsent(&self) -> bool {
        self.reask_at.is_some() || self.kept.is_some()
    }

    /// Waited on by a clock (a jump, `clock settle`, `clock data`): sent and in
    /// flight, with a reply the clock still needs (D8, D9).
    pub(super) fn waited(&self) -> bool {
        self.in_flight() && !self.quiet() && !self.replied && !self.fixture_opened && !self.unsent()
    }

    /// A sent request with effects that may reach its server: one let go is
    /// offered to its source to keep, and the app stays open while it is out
    /// (LLP 1146 D2).
    pub(super) fn admitted_effects(&self) -> bool {
        self.effects && self.refusal.is_none() && !self.refused && !self.unsent()
    }

    /// Whether this round or an earlier round of the answer had admitted effects.
    pub(super) fn is_replay_unsafe(&self) -> bool {
        self.replay_unsafe
            || self.admitted_effects()
            || (self.held_http_write
                && self.completion.is_some()
                && self.refusal.is_none()
                && !self.refused)
    }

    /// A pending request with all transport, stream and retry fields cleared.
    pub(super) fn new(
        ticket: u64,
        target: Target,
        source: String,
        args: Vec<Value>,
        origin: u64,
        launch: bool,
    ) -> Self {
        PendingReq {
            completion: None,
            module: None,
            inspection_generation: 0,
            refusal: None,
            refused: false,
            ticket,
            target,
            source,
            args,
            asked_args: None,
            continuation: None,
            continuation_dispatched: false,
            source_turn: false,
            worker_revision: None,
            fetch: None,
            call: None,
            keepable: None,
            stream: None,
            stream_url: None,
            upload: false,
            sent: false,
            grant: None,
            ask_again: Default::default(),
            module_again: None,
            effects: false,
            held_http_write: false,
            replay_unsafe: false,
            origin,
            write: None,
            held: false,
            long_poll: false,
            replied: false,
            fixture_opened: false,
            stream_meta: None,
            reask_at: None,
            kept: None,
            faulted: false,
            launch,
            reasks: 0,
            stand_in: false,
        }
    }

    /// The arguments its source was last asked at, which it answers at.
    pub(super) fn source_args(&self) -> &[Value] {
        self.asked_args.as_deref().unwrap_or(&self.args)
    }

    /// The request as its source knows it.
    pub(super) fn source_flight(&self) -> InFlight<'_> {
        InFlight {
            target: self.target,
            source: &self.source,
            args: self.source_args(),
            fetch: self.fetch,
            continuation: self.continuation,
            call: self.call,
        }
    }

    /// An upload the host has not refused at admission, through its reply's
    /// turns. It holds the app open as a request with effects does, but one
    /// let go is aborted, never kept (LLP 1133.008.000 D8).
    fn admitted_upload(&self) -> bool {
        self.upload && self.refusal.is_none() && !self.refused
    }

    /// Stripped stand-in kept across early POST delivery while settlement
    /// still owes a scripted source refresh for `self.target`.
    pub(super) fn superseded_stand_in(&self, ticket: u64) -> Self {
        debug_assert!(self.stream.is_none() && !self.upload);
        Self {
            completion: None,
            module: None,
            inspection_generation: self.inspection_generation,
            refusal: None,
            refused: false,
            ticket,
            target: self.target,
            source: self.source.clone(),
            args: self.args.clone(),
            asked_args: None,
            continuation: None,
            continuation_dispatched: false,
            source_turn: false,
            worker_revision: None,
            fetch: None,
            call: None,
            keepable: None,
            stream: None,
            stream_url: None,
            upload: false,
            sent: false,
            grant: None,
            ask_again: Default::default(),
            module_again: None,
            effects: false,
            held_http_write: false,
            replay_unsafe: false,
            origin: self.origin,
            write: None,
            held: false,
            long_poll: false,
            replied: false,
            fixture_opened: false,
            stream_meta: None,
            reask_at: None,
            kept: None,
            faulted: false,
            launch: false,
            reasks: 0,
            stand_in: true,
        }
    }
}

impl<D: DataSource> Runner<D> {
    /// Whether resource `i` has a stream open that has committed a value: it is not
    /// pending, but a newer answer must still let its ticket go.
    pub(super) fn streaming(&self, i: usize) -> bool {
        self.pending
            .for_target(Target::Resource(i))
            .any(|p| !p.in_flight())
    }

    /// The flags `current(x)` reads (LLP 1161.001 D1), from the shown
    /// answers and the arguments of the last settlement.
    pub(super) fn sync_current_flags(&mut self) {
        for i in 0..self.resources.len() {
            #[cfg(test)]
            super::each::count_publish_visit();
            let current = {
                let args = self
                    .settled
                    .as_ref()
                    .and_then(|s| s.resource_args(i))
                    .unwrap_or(&[]);
                self.is_current(i, self.resources[i].state.as_ref(), args)
            };
            if self.resources[i].current != current {
                self.resources[i].current = current;
            }
        }
        // A family is current when every member it lists is.
        let declared = self.plan.resources.len();
        for i in 0..declared {
            if self.is_family(i) {
                let next = if self.geometry.list_latched(i) {
                    let members: Vec<usize> = (declared..self.resources.len())
                        .filter(|&m| self.member(m).is_some_and(|x| x.family == i && !x.gone))
                        .collect();
                    let all = members.iter().all(|&m| self.resources[m].current);
                    self.list_current(i, &members, all)
                } else {
                    (declared..self.resources.len())
                        .filter(|&m| self.member(m).is_some_and(|x| x.family == i && !x.gone))
                        .all(|m| self.resources[m].current)
                };
                if self.resources[i].current != next {
                    self.resources[i].current = next;
                }
            }
        }
    }

    /// Whether `state` answers resource `i`'s arguments `now`: an answer, not
    /// its placeholder, asked with the call arguments it has now. `with`
    /// values are context, not identity (LLP 1027.005 D1), so they are not
    /// compared.
    pub(super) fn is_current(
        &self,
        i: usize,
        state: Option<&ResourceState>,
        now: &[Value],
    ) -> bool {
        if let Some(current) = self.geometry_current(i, state, now) {
            return current;
        }
        let Some(s) = state else { return false };
        if s.placeholder || s.slept {
            return false;
        }
        // The row's count, not each list's: a kept seed's list holds only
        // the identifying arguments (LLP 1027.005 D6).
        let n = self.identity_len(i);
        let asked = s.answered_args().get(..n);
        asked.is_some_and(|asked| now.get(..n) == Some(asked))
    }

    /// The pending flags `pending(x)` reads, from the tickets in flight and
    /// what waits for its source.
    pub(super) fn sync_pending_flags(&mut self) {
        let mut next_pending = vec![false; self.resources.len()];
        self.pending_mut = vec![false; self.mutation_rows()];
        // A stream is pending until its first value commits (LLP 1016.000 D1).
        for p in self.pending.iter().filter(|p| p.in_flight()) {
            match p.target {
                Target::Resource(i) => next_pending[i] = true,
                Target::Mutation(m) | Target::Sent(m, _) => self.pending_mut[m] = true,
            }
        }
        // A queue's waiting send is pending too (LLP 1092 D4).
        for m in 0..self.pending_mut.len() {
            self.pending_mut[m] |= self.queues.waits(m);
        }
        // A placeholder shown until the source can answer is pending too,
        // and so is a send waiting for it.
        for i in 0..self.resources.len() {
            #[cfg(test)]
            super::each::count_publish_visit();
            let pending = next_pending[i] || self.resources[i].awaiting;
            if self.resources[i].pending != pending {
                self.resources[i].pending = pending;
            }
        }
        for m in self.unsent.iter().filter_map(|u| u.0.mutation()) {
            self.pending_mut[m] = true;
        }
        self.pending_families();
        self.sync_current_flags();
    }

    /// A target's resource or mutation name.
    pub(super) fn target_name(&self, t: Target) -> String {
        match t {
            // A child's resource by the name its component declares
            // (LLP 1035.005.004 D8).
            Target::Resource(i) if self.owned_row(i).is_some() => {
                crate::agent::declared_name(self.plan.str(self.resource_row(i).name)).to_string()
            }
            Target::Resource(i) => self.plan.str(self.resource_row(i).name).to_string(),
            Target::Mutation(m) | Target::Sent(m, _) => self.mutation_name(m).to_string(),
        }
    }

    /// Drop the requests in flight for `target`: their replies are dropped too
    /// (a `POST` already sent is not unsent — LLP 1016 D5). Returns whether any
    /// ticket or waiting send was removed.
    pub(super) fn forget(&mut self, target: Target) -> bool {
        let (_, mut removed) = self.forget_ticket_removed(target);
        if let Target::Mutation(_) = target {
            let before = self.unsent.len();
            self.unsent.retain(|u| u.0 != target);
            removed |= self.unsent.len() != before;
        }
        if removed {
            self.sync_pending_after_remove(target);
        }
        removed
    }

    /// Update pending flags after removing one or more tickets for `target`
    /// from `self.pending` without rescanning unrelated rows or recomputing
    /// `current` (removing a ticket never changes `state`, `settled`, or `geometry`).
    pub(super) fn sync_pending_after_remove(&mut self, target: Target) {
        let Target::Resource(i) = target else {
            self.sync_pending_flags();
            return;
        };
        let only_self_dirty = self.dirty_members.is_empty() || self.dirty_members.as_slice() == [i];
        let was = self.resources[i].pending;
        let now = self.resources[i].awaiting
            || self
                .pending
                .for_target(Target::Resource(i))
                .any(PendingReq::in_flight);
        self.resources[i].pending = now;
        if was != now {
            if let Some(family) = self.member(i).filter(|m| !m.gone).map(|m| m.family) {
                self.resources[family].pending = if now {
                    true
                } else if only_self_dirty
                    && self.settled.as_ref().is_some_and(|s| {
                        s.pending_res().get(i) == Some(&true)
                            && s.families
                                .get(family)
                                .and_then(Option::as_ref)
                                .is_some_and(|sf| sf.positions.contains_key(&i))
                    })
                {
                    self.settled.as_ref().expect("checked").families[family]
                        .as_ref()
                        .expect("checked")
                        .pending_count
                        > 1
                } else {
                    (self.plan.resources.len()..self.resources.len()).any(|m| {
                        #[cfg(test)]
                        super::each::count_publish_visit();
                        self.resources[m].pending
                            && self
                                .member(m)
                                .is_some_and(|x| x.family == family && !x.gone)
                    })
                };
            }
        }
        self.mark_member_dirty(i);
    }

    /// Update pending flags in O(1) after pushing a newly created request for
    /// `target` onto `self.pending` (every newly pushed request starts in flight).
    pub(super) fn sync_pending_after_append(&mut self, target: Target) {
        match target {
            Target::Resource(i) => {
                self.resources[i].pending = true;
                if let Some(family) = self.member(i).filter(|m| !m.gone).map(|m| m.family) {
                    self.resources[family].pending = true;
                }
                self.mark_member_dirty(i);
            }
            Target::Mutation(m) | Target::Sent(m, _) => {
                if m >= self.pending_mut.len() {
                    self.pending_mut.resize(self.mutation_rows(), false);
                }
                self.pending_mut[m] = true;
            }
        }
    }

    /// Let go of `target`'s requests in flight, keeping a send that waits
    /// for the source; `false` keeps a child (LLP 1133.007 D13).
    pub(super) fn forget_ticket(&mut self, target: Target) -> bool {
        self.forget_ticket_removed(target).0
    }

    /// [`Self::forget_ticket`], also reporting whether any ticket was removed.
    pub(super) fn forget_ticket_removed(&mut self, target: Target) -> (bool, bool) {
        if self.holds_child(target) {
            return (false, false);
        }
        let mut removed = false;
        while let Some(p) = self.pending.remove_first_for_target(target) {
            self.note_retired(&p);
            let t = p.ticket;
            self.cancel_stream_fixture(t);
            self.note_let_go(t, target);
            self.let_go_request(p);
            self.forgot = true;
            removed = true;
            self.log(super::lines::forgot(t, &self.target_name(target)));
        }
        if removed {
            if let Target::Resource(i) = target {
                self.mark_member_dirty(i);
            }
        }
        (true, removed)
    }

    /// Monotonic counter of request tickets allocated by this runner.
    pub fn next_ticket(&self) -> u64 {
        self.next_ticket
    }

    /// Whether queued commands or a ready pending fragment can change element focus.
    pub fn has_focus_command(&self) -> bool {
        self.commands.iter().any(crate::Command::affects_focus) || self.fragment_ready()
    }

    /// Every request in flight: the resource's or mutation's name and its ticket.
    pub fn pending(&self) -> Vec<(String, u64)> {
        let mut out: Vec<(String, u64)> = self
            .pending
            .iter()
            .filter(|p| {
                !self.is_superseded(p.ticket)
                    && !self.device_holds.iter().any(|h| h.ticket == p.ticket)
            })
            .map(|p| (self.target_name(p.target), p.ticket))
            .collect();
        out.extend(
            self.background_ticket()
                .map(|t| (super::background::NAME.to_string(), t)),
        );
        out.extend(self.tool_tickets());
        out.extend(self.module_work_tickets());
        out.extend(self.mapper_turn_tickets());
        out
    }

    /// Work an answer started that the app must finish before it is
    /// suspended or ends: a request with effects in flight, an answer's, a
    /// kept one or a handler's (LLP 1146 D2), an upload the host admitted
    /// (LLP 1133.008.000 D8), an unfinished `queue` mutation (LLP 1092 D2),
    /// or the module's storage still landing (LLP 1097 D10). A host keeps
    /// the app running while there is (an iOS background task, a quit held),
    /// so replies, queued turns and what they write are persisted.
    pub fn must_finish(&self) -> bool {
        !self.poisoned
            && (self.effects_in_flight()
                || self.pending.iter().any(PendingReq::admitted_upload)
                || self.has_unfinished_queues()
                || self.background_operations() > 0)
    }

    /// Whether a request with effects the host has not refused is in flight
    /// (`PendingReq::admitted_effects`).
    pub fn effects_in_flight(&self) -> bool {
        self.module_work_effects()
            || self.pending.iter().any(PendingReq::admitted_effects)
            || self.tool_effects()
    }

    /// Whether any request is in flight (the agent's `settle` waits on it).
    /// An open stream counts until its first value commits (LLP 1016.000
    /// D5): after that it is open, not in flight, or `settle` never ends.
    /// A request held for the agent (LLP 1069.007 D3) is not I/O either: no
    /// clock waits on it, nor on one the server holds (LLP 1016.000 D9,
    /// [`Runner::held_requests`]), nor an answer's wait for its own timer
    /// (`data_timers.rs`). The module's background round is (LLP 1097 D9).
    pub fn has_pending(&self) -> bool {
        self.background_ticket().is_some()
            || (self.tool_tickets().iter())
                .any(|(_, t)| !self.data_timer_held(*t) && !self.is_held_fetch(*t))
            || (self.module_work_tickets().iter())
                .any(|(_, t)| !self.data_timer_held(*t) && !self.is_held_fetch(*t))
            || !self.mapper_turn_tickets().is_empty()
            // A child's outcomes its work owes on the agent's clock (LLP 1133.007 §7).
            || self.work_owed()
            || self.pending.iter().any(|p| {
                p.waited()
                    && !self.is_superseded(p.ticket)
                    && !self.held_for_agent(p)
                    && !self.data_timer_held(p.ticket)
                    && !self.is_held_fetch(p.ticket)
            })
    }

    /// Whether a superseded request with effects still keeps transport
    /// ownership until settlement decides whether its source keeps it as
    /// module work (`Self::holds` stays true while `Self::has_pending` excludes it).
    fn has_superseded_effects(&self) -> bool {
        !self.poisoned
            && self
                .pending
                .iter()
                .any(|p| self.is_superseded(p.ticket) && p.admitted_effects())
    }

    /// Whether in-flight requests hold a module replacement back:
    /// [`Self::has_pending`], plus any superseded request with effects whose
    /// transport is still owned while settlement decides its disposition.
    pub fn has_replacement_pending(&self) -> bool {
        self.has_pending() || self.has_superseded_effects()
    }

    /// Whether a module replacement waits: for a request in flight
    /// ([`Self::has_replacement_pending`]), a send made before its source or
    /// its module could answer, a `queue` mutation's send waiting for its turn
    /// with no request of that queue in flight, or a statement waiting for its
    /// module ([`Self::hold_modules`]). They hold the replacement back and
    /// are not carried across it: a waiting send is the runner's that
    /// accepted it (its mutation row, its optimistic write, its cause), and
    /// the wait ends at activation, soon after first pixel. `let_go` drops
    /// them as it drops requests in flight, and the new runner says what was
    /// let go (`Carried::forgot_waiting`). A host whose activation failed
    /// asks [`Self::has_replacement_pending`] instead: its waiting sends would
    /// hold for the rest of the session.
    pub fn holds_replacement(&self) -> bool {
        self.has_replacement_pending()
            || !self.unsent.is_empty()
            || self.has_waiting_queue_heads()
            || !self.waiting_statements().is_empty()
    }

    /// Whether one-shot work is armed (LLP 1101.003 D2): an `after` timer
    /// not yet fired (a spent one is set to infinity), a mutation's `then`,
    /// or a queued mutation's next send. A repeating timer is not: an
    /// `every` spinner never ends, so it cannot hold a run open.
    pub fn one_shot_armed(&self) -> bool {
        self.timers
            .iter()
            .enumerate()
            .any(|(i, t)| self.timer_row(i).once && t.next_ms.is_finite())
            || self.then_due.iter().any(Option::is_some)
            || self.queues.next_due.iter().any(|due| due.is_finite())
    }

    /// Replies landed for held requests, by target, whatever they said (LLP
    /// 1016.000 D9): what `clock held` waits on to rise. A request let go
    /// (superseded, forgotten) never counts: its late reply is dropped.
    pub fn held_replies(&self) -> &[(String, u64)] {
        &self.held_replies
    }

    /// The requests the server holds (LLP 1016.000 D9): in flight, but no
    /// clock waits on them; each reply that leaves them out names them, as
    /// `state.pending` does (`held: true`).
    pub fn held_requests(&self) -> Vec<(String, u64)> {
        self.pending
            .iter()
            .filter(|p| {
                (p.in_flight() && p.held || p.replied)
                    && !self.is_superseded(p.ticket)
                    && !self.held_for_agent(p)
            })
            .map(|p| (self.target_name(p.target), p.ticket))
            .collect()
    }

    /// The results kept while their source is held (LLP 1103 D5a): pending,
    /// but no clock waits on them, nor are they a server's held requests.
    pub(crate) fn kept_requests(&self) -> Vec<(String, u64)> {
        self.pending
            .iter()
            .filter(|p| p.kept.is_some() && !self.is_superseded(p.ticket))
            .map(|p| (self.target_name(p.target), p.ticket))
            .collect()
    }

    /// A request held for the agent: a device's, or a module's (LLP 1133.002 §6).
    fn held_for_agent(&self, p: &PendingReq) -> bool {
        self.device_holds.iter().any(|h| h.ticket == p.ticket)
            || self.holds_token(p.continuation)
            || self.holds_data_request(p.ticket)
            || self.presence_holds(p.ticket)
    }

    /// The requests in flight, as `has_pending` counts them: the agent's
    /// `state.pending` (a held request is listed there under `device`).
    /// The module's background round is listed last, as `background`.
    pub fn in_flight(&self) -> Vec<(String, u64)> {
        let mut out: Vec<(String, u64)> = self
            .pending
            .iter()
            .filter(|p| {
                p.waited()
                    && !self.is_superseded(p.ticket)
                    && !self.held_for_agent(p)
                    && !self.data_timer_held(p.ticket)
                    && !self.is_held_fetch(p.ticket)
            })
            .map(|p| (self.target_name(p.target), p.ticket))
            .collect();
        // Child processes' outcomes their work owes on the agent's clock
        // (LLP 1133.007 §7), listed as `processes`.
        if self.work_owed() {
            out.push(("processes".into(), 0));
        }
        out.extend(
            self.background_ticket()
                .map(|t| (super::background::NAME.to_string(), t)),
        );
        out.extend(
            (self.tool_tickets().into_iter())
                .filter(|(_, t)| !self.data_timer_held(*t) && !self.is_held_fetch(*t)),
        );
        out.extend(
            self.module_work_tickets()
                .into_iter()
                .filter(|(_, t)| !self.data_timer_held(*t) && !self.is_held_fetch(*t)),
        );
        out.extend(self.mapper_turn_tickets());
        out
    }

    /// Whether request `ticket` is a stream that has answered: open, no
    /// longer in flight (LLP 1016.000 D5). An upload is in flight until its
    /// reply (D10).
    pub fn is_open_stream(&self, ticket: u64) -> bool {
        !self.is_superseded(ticket) && self.pending.get(ticket).is_some_and(|p| !p.in_flight())
    }

    /// Every open stream: its resource, ticket, and counts (the agent's
    /// `state.streams`, LLP 1016.000 D5).
    pub fn streams(&self) -> Vec<(String, u64, StreamCount)> {
        self.pending
            .iter()
            .filter(|p| !self.is_superseded(p.ticket))
            .filter_map(|p| Some((self.target_name(p.target), p.ticket, p.stream?)))
            .collect()
    }

    /// The grant line that admitted stream `ticket`, when one of the app's
    /// does (`state.streams`).
    pub fn stream_grant(&self, ticket: u64) -> Option<&str> {
        if self.is_superseded(ticket) {
            return None;
        }
        let p = self.pending.get(ticket)?;
        p.grant.as_deref()
    }
}
