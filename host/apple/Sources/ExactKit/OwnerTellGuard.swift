/// Tracks consecutive synchronous `OwnerBlocks.tell()` passes that re-dirty a clean owner view's
/// layout, breaking any synchronous `CA::Transaction::commit()` feedback oscillation by deferring
/// the next tell asynchronously after `maxSelfDirtyPasses` consecutive self-dirtying passes.
package struct OwnerTellGuard {
    package static let maxSelfDirtyPasses = 6
    package private(set) var streak = 0
    package private(set) var deferNext = false
    package var depth = 0

    package init() {}

    /// Records the end of a non-empty, committed tell pass. Returns `true` on the pass that trips
    /// `deferNext` so the caller can log and assert in debug builds.
    @discardableResult
    package mutating func recordTell(selfDirtied: Bool) -> Bool {
        if selfDirtied {
            streak += 1
            if streak >= Self.maxSelfDirtyPasses {
                deferNext = true
                return true
            }
        } else if depth <= 1 {
            streak = 0
        }
        return false
    }

    /// Records an empty or refused tell pass, clearing any prior streak at the outermost tell.
    package mutating func recordEmptyOrRefused() {
        if depth == 0 { streak = 0 }
    }

    /// Resets deferral state when the deferred async turn runs.
    package mutating func resumeAfterAsync() {
        deferNext = false
        streak = 0
    }

    /// Resets all state on session reset.
    package mutating func reset() {
        depth = 0
        streak = 0
        deferNext = false
    }
}
