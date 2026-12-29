//! Per-target admission (SCHED-13, `strop_kernel::tickets`): one request
//! holds a target's slot at a time. A request for another window of a held
//! target is deferred, and the deferral is answered when the slot's result
//! lands. The slot, the cancel flag and the deferral live here; what the
//! view does with a landed deferral (ask again) stays with the caller.
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use strop_core::worker::{Ticket, WorkerId};
use strop_kernel::tickets::{admit_slot, defer_slot, land_slot, remove_slot, TargetSlot};

/// The request holding a target's slot: its ticket (with the key it asked
/// for) and the flag its worker polls to stop early.
pub struct Slot<K> {
    pub ticket: Ticket<K>,
    pub cancel: Arc<AtomicBool>,
}

impl<K> Slot<K> {
    pub(crate) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}

pub struct Admission<T, K> {
    slots: HashMap<T, Slot<K>>,
    deferred: HashSet<T>,
}

impl<T, K> Default for Admission<T, K> {
    fn default() -> Self {
        Self {
            slots: HashMap::new(),
            deferred: HashSet::new(),
        }
    }
}

impl<T: Hash + Eq + Clone, K> Admission<T, K> {
    pub(crate) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub(crate) fn get(&self, target: &T) -> Option<&Slot<K>> {
        self.slots.get(target)
    }

    pub fn contains_key(&self, target: &T) -> bool {
        self.slots.contains_key(target)
    }

    pub fn values(&self) -> impl Iterator<Item = &Slot<K>> {
        self.slots.values()
    }

    fn target_slot(&self, target: &T) -> TargetSlot {
        TargetSlot {
            live_request: self.slots.get(target).map(|slot| slot.ticket.request.get()),
            deferred: self.deferred.contains(target),
        }
    }

    fn sync_deferred(&mut self, target: &T, deferred: bool) {
        if deferred {
            self.deferred.insert(target.clone());
        } else {
            self.deferred.remove(target);
        }
    }

    /// Hold the target's slot.
    pub(crate) fn insert(&mut self, target: T, slot: Slot<K>) -> Option<Slot<K>> {
        let (next, _) = admit_slot(self.target_slot(&target), slot.ticket.request.get());
        self.sync_deferred(&target, next.deferred);
        self.slots.insert(target, slot)
    }

    /// Another window of a held target was asked for: remember to answer it
    /// when the slot's result lands.
    pub(crate) fn defer(&mut self, target: &T) {
        let next = defer_slot(self.target_slot(target));
        self.sync_deferred(target, next.deferred);
    }

    /// Free the slot without a result (the target went away). Its worker is
    /// told to stop.
    pub(crate) fn remove(&mut self, target: &T) -> Option<Slot<K>> {
        let (next, _) = remove_slot(self.target_slot(target));
        self.sync_deferred(target, next.deferred);
        let slot = self.slots.remove(target)?;
        slot.cancel();
        Some(slot)
    }

    /// The slot's result landed. `None` when `request` is not the one holding
    /// the slot (a superseded request's late answer). Otherwise the slot is
    /// free, and the answer says whether a deferral is waiting for it.
    pub(crate) fn land(&mut self, target: &T, request: WorkerId) -> Option<bool> {
        let (next, landed) = land_slot(self.target_slot(target), request.get());
        let deferred = landed?;
        self.sync_deferred(target, next.deferred);
        if next.live_request.is_none() {
            self.slots.remove(target);
        }
        Some(deferred)
    }

    /// Tell every worker holding a slot to stop.
    pub(crate) fn cancel_all(&self) {
        for slot in self.slots.values() {
            slot.cancel();
        }
    }

    /// Free every slot, telling its worker to stop.
    pub(crate) fn drain_cancel(&mut self) {
        self.deferred.clear();
        for (_, slot) in self.slots.drain() {
            slot.cancel();
        }
    }
}
