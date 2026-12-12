// Deferring synchronous collection feedback while `exact.owner` finishes
// unrelated work (a timer commit, reply, or another session's job) so moving
// frames on iOS never stall in `Owner.shared.sync` (#3868).
import ExactCore
import ExactKit

extension CollectionHost {
    /// Whether synchronous collection work may defer while `exact.owner` is busy.
    /// Disabled when fills are synchronous (`onFill == nil`, e.g. `EXACT_FILL_SYNC=1`,
    /// `EXACT_AGENT=1`, macOS), while the driver owns the clock (`session.clock != nil`),
    /// or inside an explicit `settle()`.
    var canDeferForBusyOwner: Bool {
        guard onFill != nil, !settling else { return false }
        if let session = presenter?.session, session.clock != nil { return false }
        return true
    }

    /// Defer if `exact.owner` is busy and arm a single main-thread wake for when
    /// it empties. A gap rescue (`forRescue: true`) defers only for non-fill work,
    /// preserving synchronous drainage of a pure off-main fill slice (LLP 1072 T7).
    func deferIfOwnerBusy(forRescue: Bool = false) -> Bool {
        guard canDeferForBusyOwner else { return false }
        guard forRescue ? Owner.shared.hasNonFillWork : Owner.shared.isBusy else { return false }
        if !waitingForOwner {
            waitingForOwner = true
            requestFill?()
            let captured = generation
            Owner.shared.whenIdle { [weak self] in
                guard let self, self.generation == captured else { return }
                self.resumeAfterOwnerIdle()
            }
        }
        return true
    }

    func resumeAfterOwnerIdle() {
        guard waitingForOwner else { return }
        waitingForOwner = false
        guard batchDepth == 0 else { return }
        if deferIfOwnerBusy() { return }
        if filling?() == true {
            if !fillPending.isEmpty { requestFill?() }
            return
        }
        budget.nextTurn()
        // Rescue lists left uncovered while the owner was busy first so rows
        // appear on the first frame after the owner job finishes.
        let uncovered = dirty.union(fillPending).filter { entries[$0] != nil && !covers($0) }
        if !uncovered.isEmpty {
            for id in uncovered {
                dirty.insert(id)
                if motion != nil { sliceLimits[id] = 2 }
                rescuing.insert(id)
            }
            flushIfNeeded()
            for id in uncovered {
                rescuing.remove(id)
                sliceLimits[id] = nil
            }
            if motion != nil { rescued?() }
        }
        // Covered lists that only owe a pump slice return to the pump so they
        // build off main (`onFill`) instead of sending a sync `limit = 0` flush.
        let pumped: Set<UInt32> = motion != nil
            ? dirty.intersection(fillPending).filter {
                retireOwed[$0] == nil && !resting.contains($0) && !shiftedUncovered.contains($0) && covers($0)
            }
            : []
        dirty.subtract(pumped)
        if !dirty.isEmpty { flushIfNeeded() }
        dirty.formUnion(pumped.intersection(fillPending))
        if !fillPending.isEmpty { requestFill?() }
    }
}
