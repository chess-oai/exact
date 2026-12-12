import Foundation

/// Owner publications in order. A synchronous drain can run before the queued
/// one; that queued drain still owns scheduling until it has checked for work.
final class PublishedBatches {
    typealias Item = (kind: ExactSession.Published, completion: RuntimeCompletion)
    enum AppendAction { case none, land, flushDeferred }

    let aligner = FillLandingAligner()
    private let lock = NSLock()
    private var items: [Item?] = []
    private var cursor = 0
    private var count = 0
    private var scheduled = false
    private var deferred = false
    #if DEBUG
    private var drains = 0
    var scheduledDrains: Int { lock.withLock { drains } }
    #endif

    func append(_ item: Item) -> Bool {
        appendItem(item, wakeDeferred: false) == .land
    }

    func appendItem(_ item: Item, wakeDeferred: Bool) -> AppendAction {
        lock.withLock {
            if count == items.count {
                var grown = [Item?](repeating: nil, count: max(1, items.count * 2))
                for offset in 0..<count { grown[offset] = items[(cursor + offset) % items.count] }
                items = grown
                cursor = 0
            }
            items[(cursor + count) % items.count] = item
            count += 1
            if !scheduled {
                scheduled = true
                #if DEBUG
                drains += 1
                #endif
                return .land
            }
            if deferred && wakeDeferred { return .flushDeferred }
            return .none
        }
    }

    var hasNonFill: Bool {
        lock.withLock {
            for offset in 0..<count {
                if case .fill = items[(cursor + offset) % items.count]!.kind { continue }
                return true
            }
            return false
        }
    }

    func deferDrain() -> Bool {
        lock.withLock {
            guard count > 0, scheduled, !deferred else { return false }
            for offset in 0..<count {
                if case .fill = items[(cursor + offset) % items.count]!.kind { continue }
                return false
            }
            deferred = true
            return true
        }
    }

    func takeDeferred() -> Bool {
        lock.withLock {
            guard deferred else { return false }
            deferred = false
            return true
        }
    }

    func cancelDeferred() -> Bool {
        lock.withLock {
            guard deferred else { return false }
            deferred = false
            scheduled = false
            return true
        }
    }

    func contains(_ which: (Batch) -> Bool) -> Bool {
        lock.withLock {
            for offset in 0..<count where which(items[(cursor + offset) % items.count]!.completion.batch) { return true }
            return false
        }
    }

    func peek() -> Item? { lock.withLock { count > 0 ? items[cursor] : nil } }
    /// The first publication's place in the runtime's order (`Batch.sequence`).
    var earliest: UInt64? { peek()?.completion.batch.sequence }

    func next() -> Item? {
        lock.withLock {
            guard count > 0 else { return nil }
            let item = items[cursor]!
            items[cursor] = nil
            cursor = (cursor + 1) % items.count
            count -= 1
            return item
        }
    }

    /// A queued callback ran inside a synchronous landing's run-loop service.
    /// That landing will consume the work; no queued callback remains.
    func yieldDrain() { lock.withLock { scheduled = false } }

    /// A landing left publications made after its batch: true when no turn
    /// is scheduled to land them, and the caller schedules one.
    func claimDrain() -> Bool {
        lock.withLock {
            guard count > 0, !scheduled else { return false }
            scheduled = true
            #if DEBUG
            drains += 1
            #endif
            return true
        }
    }

    /// A publication can arrive after the drain found the queue empty.
    /// Keep its scheduled turn until that publication has landed too.
    func finishDrain() -> Bool {
        lock.withLock {
            if count > 0 {
                #if DEBUG
                drains += 1
                #endif
                return true
            }
            scheduled = false
            return false
        }
    }
}

extension ExactSession {
    /// On the owner: queue a batch for main, in the owner's order.
    func publish(_ kind: Published, _ completion: RuntimeCompletion) {
        var completion = completion
        if completion.batch.sequence == 0 { // a batch the host made, numbered as it is published
            var batch = completion.batch
            batch.sequence = runtime.sequence.next()
            completion = RuntimeCompletion(lease: completion.lease, batch: batch)
        }
        let isFill: Bool
        if case .fill = kind { isFill = true } else { isFill = false }
        switch published.appendItem((kind, completion), wakeDeferred: !isFill) {
        case .land:
            DispatchQueue.main.async { [weak self] in self?.landPublished() }
        case .flushDeferred:
            DispatchQueue.main.async { [weak self] in self?.flushDeferredFillLanding(onlyIfNonFill: true) }
        case .none:
            break
        }
    }
    /// Wait for the slice in flight and land it: what shows, the agent and
    /// every read that must see it (T5, T7, T9).
    /// The outer drain reaches a fixed point with nothing left to land (T13).
    /// A callback inside a landing leaves queued batches to that landing.
    public func drainFill() {
        cancelDeferredFillLanding()
        while true {
            guard !landing, ownerInFlight || hasPublished() || !pending.isEmpty || presenter.collections.waitingForOwner else { return }
            Owner.shared.sync {}
            let hadWork = hasPublished() || !pending.isEmpty || presenter.collections.waitingForOwner
            landFill()
            if presenter.collections.waitingForOwner { presenter.collections.resumeAfterOwnerIdle() }
            if !hasPublished(), pending.isEmpty, !presenter.collections.waitingForOwner, !(ownerInFlight && hadWork) { return }
        }
    }

    /// Before a carrier's request is served: every slice lands, then the views a batch took down leave
    /// the window (§3.5), where `layout agree` calls one a stray. An apply in progress keeps what it holds.
    func drainForRead() {
        drainFill()
        if !applying, !landing { presenter.finishTeardown() }
    }

    func landPublished(aligned: Bool = false) {
        if !aligned, deferLateFillLanding() { return }
        if !aligned { noteImmediatePublishedLanding() }
        if landing { published.yieldDrain(); return }
        landFill()
        if published.finishDrain() { DispatchQueue.main.async { [weak self] in self?.landPublished() } }
    }

    /// A published batch waits to land: any, or one that `which` picks.
    func hasPublished(_ which: (Batch) -> Bool = { _ in true }) -> Bool {
        published.contains(which)
    }
}
