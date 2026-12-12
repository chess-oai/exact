// Batches reach the presenter in the order the runtime made them (LLP 1072
// T13, §3.5).
import ExactCore
import Foundation

extension ExactSession {
    /// Whether a batch the runtime made still waits to apply.
    package var batchesWaiting: Bool { !pending.isEmpty }
    /// Every batch the session applies comes here (`order`). Invokes `onLanded` only once
    /// the batch actually applies, or `onDropped` if dropped by reset/teardown.
    package func apply(_ batch: Batch, onLanded: (() -> Void)? = nil, onDropped: (() -> Void)? = nil) {
        order(PendingBatch(batch: batch, landed: onLanded, dropped: onDropped))
    }
    #if os(macOS)
    func applyAppKitEvent(_ batch: Batch, scrolled: Bool = false) {
        order(PendingBatch(batch: batch, presentation: .appKitEvent, scrolled: scrolled))
    }
    #endif
    /// `apply` for a batch that may change nothing (`applyUnlessEmptyNow`).
    func applyUnlessEmpty(_ batch: Batch, scrolled: Bool = false, resized: Bool = false) {
        order(PendingBatch(batch: batch, presentation: .unlessEmpty, scrolled: scrolled, resized: resized))
    }

    func presentation(for batch: Batch, published: Published) -> PendingBatch.Presentation? {
        if batch.unchanged {
            // Match the original intake. An admission wait alone did not force a pass.
            let scheduled = frames.motion || frames.spatial || frames.presentOnly || canvasOwed
                || frames.canvas2d || frames.tasks || timerDue != nil || taskTimers.hasReady
            return scheduled ? .full : nil
        }
        if case .advance = published { return .unlessEmpty }
        if case .covers = published { return .unlessEmpty }
        #if os(macOS)
        if !hasEarlierBatch(than: batch.sequence), batch.hasStoreEffects || batch.layoutProvisional || batch.replacesTree {
            if case .reply = published { return .appKitEvent }
            return .full
        }
        #endif
        return changesNothing(batch) && clockUnchanged(batch) ? nil : .full
    }

    func hasEarlierBatch(than sequence: UInt64) -> Bool {
        pending.contains { $0.batch.sequence < sequence }
    }

    func canSkipAppKitPresentation(_ batch: Batch) -> Bool {
        !hasEarlierBatch(than: batch.sequence)
            && clock == nil && !ExactEnv.agentFreezes && clockUnchanged(batch)
            && !batch.layoutProvisional && !batch.replacesTree && rasters?.hasRefusedPictures != true
    }

    /// Batches apply in the order the runtime made them (`Batch.sequence`,
    /// LLP 1072 T13). One applies at once when nothing made before it waits
    /// and no batch is being applied; else it waits in `pending`, which
    /// `landFill` applies merged with the owner's publications by number,
    /// after the batch being applied (`applyNow`). A handler's event results
    /// reach the presenter here, whenever the batch applies
    /// (`takeEventResults`).
    func order(_ entry: PendingBatch) {
        var entry = entry
        // A person's act's own dispatch: the act ends once this lands or is dropped (`PersonActs.swift`)
        (entry.landed, entry.dropped) = actLanding(entry.landed, entry.dropped)
        guard state != .destroyed, !entry.batch.busy, !entry.batch.held else {
            entry.dropped?()
            return
        }
        entry.cause = coversCause
        #if os(iOS) || os(tvOS)
        entry.fromOwners = presenter.owners.isInTell
        entry.ownerResizedIDs = presenter.owners.currentResizedOwners
        #else
        entry.fromOwners = presenter.blocks.isInTell
        entry.ownerResizedIDs = presenter.blocks.currentResizedOwners
        #endif
        takeEventResults(&entry.batch)
        if entry.batch.sequence == 0 { entry.batch.sequence = runtime.sequence.next() }
        let made = entry.batch.sequence
        let publicationsClear = published.earliest.map { $0 > made } ?? true
        if entry.presentation == .appKitEvent, !publicationsClear || hasEarlierBatch(than: made) {
            entry.presentation = .full
        }
        if !landing, !insideApply, publicationsClear, pending.isEmpty { return land(entry) }
        wait(entry)
        if !landing, !insideApply { landFill() }
    }
    /// Queues a batch in number order (`landFill` applies it), with the views epoch it belongs to.
    /// A motion or paint sample it carries supersedes one that waits before it (`supersede`).
    func wait(_ entry: PendingBatch) {
        var entry = entry
        entry.footprint = BatchFootprint(entry.batch)
        entry.epoch = viewsEpoch
        supersede(entry.footprint, before: entry.batch.sequence)
        let at = pending.lastIndex { $0.batch.sequence <= entry.batch.sequence }.map { $0 + 1 } ?? 0
        pending.insert(entry, at: at)
    }
    /// The first waiting batch, taken from the queue, if it was made before
    /// `limit` (`landFill`). Nothing waits ahead of it, so it may always go;
    /// a batch from an earlier views epoch is dropped.
    func nextLanding(before limit: UInt64) -> PendingBatch? {
        for entry in pending where entry.epoch != viewsEpoch { entry.dropped?() }
        pending.removeAll { $0.epoch != viewsEpoch }
        guard let first = pending.first, first.batch.sequence < limit else { return nil }
        return pending.removeFirst()
    }
    /// A batch waiting after those made before it: a motion sample it carries
    /// is newer than theirs of the same property, and a style it gives a node
    /// newer than a tick's paint sample of it, which they then leave.
    func supersede(_ later: BatchFootprint, before made: UInt64) {
        guard !later.samples.isEmpty || !later.styled.isEmpty else { return }
        for i in pending.indices where pending[i].batch.sequence < made {
            let count = pending[i].batch.ops.count, paints = pending[i].footprint.paints
            pending[i].batch.ops.removeAll {
                $0.op == .present ? later.samples.contains(BatchFootprint.sample($0)) : $0.op == .style && paints.contains($0.id) && later.styled.contains($0.id)
            }
            if pending[i].batch.ops.count != count { pending[i].footprint = BatchFootprint(pending[i].batch) }
        }
    }
    /// Applies a batch that may (`order`).
    func land(_ entry: PendingBatch) {
        let run = {
            if entry.presentation == .full {
                self.applyNow(entry.batch, landed: entry.landed, dropped: entry.dropped)
            } else {
                self.applyUnlessEmptyNow(entry.batch, presentation: entry.presentation, scrolled: entry.scrolled, resized: entry.resized, landed: entry.landed, dropped: entry.dropped)
            }
        }
        inCoversChain(entry.cause) {
            #if os(iOS) || os(tvOS)
            if entry.fromOwners { presenter.owners.applyFromOwners(resizedOwners: entry.ownerResizedIDs, run) } else { run() }
            #else
            if entry.fromOwners { presenter.blocks.applyFromOwners(resizedOwners: entry.ownerResizedIDs, run) } else { run() }
            #endif
        }
    }
    /// Whether a tick's or an advance's batch waits. The next advance is held
    /// until it applies, as a slice in flight holds it; a tick is not, since
    /// the next tick's samples supersede a waiting one's (`wait`).
    func waits(_ kind: Batch.ClockWork) -> Bool { pending.contains { $0.clock == kind } }

    /// A key, pointer or `beforeinput` handler's `preventDefault()` and
    /// `stopPropagation()` reach the presenter as its batch comes, waiting or
    /// not: the dispatch reads them as it returns (`KeyEvents`, `FieldInput`).
    func takeEventResults(_ batch: inout Batch) {
        func result(_ op: BatchOp) -> String? {
            guard op.op == .command, let name = op.payload["name"] as? String, name == "preventDefault" || name == "stopPropagation" else { return nil }
            return name
        }
        guard batch.ops.contains(where: { result($0) != nil }) else { return }
        for op in batch.ops {
            if result(op) == "preventDefault" { presenter.defaultPrevented = true } else if result(op) == "stopPropagation" { presenter.propagationStopped = true }
        }
        batch.ops.removeAll { result($0) != nil }
    }

    /// Drops every batch that waits: a reset or reboot replaces the tree they
    /// were made for, and destruction ends it. The views a batch took down
    /// leave at once (`Teardown`).
    func dropWaiting() {
        let dropped = pending
        pending = []
        presenter.finishTeardown()
        for entry in dropped { entry.dropped?() }
    }

    /// What a batch says of the runner as a whole as of when it was made:
    /// its timers and the frames it wants, and whether a canvas draw is owed.
    /// Batches apply in the order the runtime made them (`order`), so the
    /// one applied last says it. The hatches' frames report the last commit
    /// (`ExactFrame.seq`): most batches, a tick's among them, commit nothing.
    func followRunner(_ batch: Batch) {
        newestApplied = batch
        if let q = batch.seq { natives.hatchSeq(q.1) }
        frames.motion = !drainingForQuit && batch.motion
        frames.spatial = !drainingForQuit && batch.spatial
        frames.presentOnly = !drainingForQuit && batch.presentOnly
        frames.canvas2d = !drainingForQuit && batch.canvas
        frames.tasks = !drainingForQuit && batch.frames
        updateTimerState(batch)
        timerDue = batch.timerDueMs; timerLanding = batch.landing
        scheduleClock(due: batch.timerDueMs)
        canvasOwed = !drainingForQuit && batch.canvasOwed
        if canvasOwed { askCanvasDraw() }
    }
}

/// A batch on its way to the presenter (`ExactSession.order`), and what its
/// caller does once it has applied (a publication's landing) or if it is
/// dropped (a reset's).
struct PendingBatch {
    enum Presentation { case full, unlessEmpty, appKitEvent }
    var batch: Batch
    var presentation: Presentation = .full
    var scrolled = false, resized = false
    /// A frame's tick or a timer's advance, as the bridge read it: no path to `order` can leave it off.
    var clock: Batch.ClockWork? { batch.clockWork }
    var landed: (() -> Void)? = nil
    var dropped: (() -> Void)? = nil
    var footprint = BatchFootprint()
    /// A navigation correction keeps its chain across the wait. An owner publication has none.
    var cause: AnyObject?
    var fromOwners = false
    var ownerResizedIDs: Set<UInt32> = []
    var epoch = 0
}

/// The samples a waiting batch carries, which a newer batch's supersede (`ExactSession.supersede`).
struct BatchFootprint {
    /// The motion samples it carries (`present` ops), which a newer one supersedes.
    private(set) var samples = Set<String>()
    static func sample(_ op: BatchOp) -> String { "\(op.id) \(op.property)" }
    /// The nodes it styles; those whose style is a tick's paint sample,
    /// which a newer style supersedes.
    private(set) var styled = Set<UInt32>(), paints = Set<UInt32>()

    init() {}
    init(_ batch: Batch) {
        let sampling = batch.clockWork == .tick && batch.seq == nil
        for op in batch.ops {
            if op.op == .style { styled.insert(op.id); if sampling { paints.insert(op.id) } }
            if op.op == .present { samples.insert(Self.sample(op)) }
        }
    }
}
