// A scroll container's document view, and what the presenter keeps of a
// list's batches and fill costs: the core's, which every scroller and the
// lists family use (LLP 1047.001 D10; the family is `ListLink`'s).
#if os(macOS)
import AppKit

/// A scroll container's document view. A collection's is also where
/// AppKit's responsive scrolling asks for overdraw (`prepareContent(in:)`):
/// it may carry only the rows the collection has built, so a concurrent
/// scroll pauses at their edge until the main thread builds more, rather
/// than carrying the background into view (LLP 1050.000 D5).
package final class FlippedView: NSView {
    package override var isFlipped: Bool { true }
    /// A finger came down on the trackpad over this document, while it
    /// accepts indirect touches (`CollectionHost.watchContact`).
    package var contactBegan: ((TimeInterval) -> Void)?
    package override func touchesBegan(with event: NSEvent) {
        if !event.touches(matching: .began, in: self).isEmpty { contactBegan?(event.timestamp) }
        super.touchesBegan(with: event)
    }
    package override func hitTest(_ point: NSPoint) -> NSView? { raisedHit(super.hitTest(point), point) }

    /// Tests subviews that reach past the document's laid-out frame into a reached clip strip
    /// (`NSClipView` stops at `documentView.frame` before asking subviews).
    func overflowHit(_ inClip: NSPoint) -> NSView? {
        guard !isHidden else { return nil }
        let local = superview.map { convert(inClip, from: $0) }
            ?? CGPoint(x: inClip.x - frame.minX + bounds.minX, y: inClip.y - frame.minY + bounds.minY)
        for sub in NodeView.hitOrder(subviews) {
            if let hit = sub.hitTest(local) { return hit }
        }
        return nil
    }
    /// What the mounted rows cover, in this view's coordinates; nil: anything.
    package var preparedLimit: (() -> NSRect?)?
    /// AppKit's last request, kept so rows built later can widen the answer.
    private(set) var requestedPrepared: NSRect?
    package override func prepareContent(in rect: NSRect) {
        requestedPrepared = rect
        super.prepareContent(in: clampPrepared(rect))
    }
    /// `rect` within the rows' cover. What shows stays prepared, gap or not:
    /// the scroll callback's rescue builds it.
    func clampPrepared(_ rect: NSRect) -> NSRect {
        guard let limit = preparedLimit?() else { return rect }
        let clamped = rect.intersection(limit)
        return clamped.isNull || clamped.isEmpty ? visibleRect : clamped.union(visibleRect)
    }
    /// The rows changed: offer AppKit what they now cover of its request.
    package func refreshPrepared() {
        guard preparedLimit != nil else { return }
        let target = clampPrepared(requestedPrepared ?? preparedContentRect)
        if preparedContentRect != target { preparedContentRect = target }
    }
}

extension Presenter {
    /// A batch whose geometry and subtree changes stay inside already-mounted
    /// scroll containers (such as virtualized list row fills) or sampled
    /// transforms below a scroller/two-axis clip cannot change the page
    /// document's extent (`fitDocument`).
    func preservesDocumentFit(_ batch: Batch) -> Bool {
        guard !applying, flightHost.isEmpty,
              !batch.ops.isEmpty, batch.rootTabs == nil, batch.routeInspectors == nil, !batch.controls, !batch.layoutProvisional else { return false }
        var created = Set<UInt32>(), unplaced = Set<UInt32>()
        func insideScroller(_ id: UInt32, allowSelf: Bool = false) -> Bool {
            if let v = views[id] {
                if allowSelf, v.scroll != nil { return true }
                var ancestor = v.nodeSuperview
                while let node = ancestor {
                    if node.scroll != nil || (node.overflowClips && !node.clipsOneAxis) { return true }
                    ancestor = node.nodeSuperview
                }
                return false
            }
            return created.contains(id)
        }
        for op in batch.ops {
            switch op.op {
            case .collections, .layoutHits, .layoutHitsWithdrawn, .retireMotion: continue
            case .content:
                if !insideScroller(op.id, allowSelf: true) { return false }
            case .present:
                if op.property == "opacity" { continue }
                guard ["translate", "scale", "rotate", "layout"].contains(op.property),
                      insideScroller(op.id) else { return false }
            case .create:
                // Verified below: every created node must be parented inside a scroller in this batch.
                created.insert(op.id); unplaced.insert(op.id)
            case .children:
                if !insideScroller(op.id, allowSelf: true) { return false }
                for child in op.ids { unplaced.remove(child) }
            case .frame, .style, .props, .paragraph, .renew, .destroy, .rank, .fieldContent, .flow, .fragments:
                if !insideScroller(op.id) { return false }
            default:
                return false
            }
        }
        // Any newly created node not placed under an existing scroller may affect page fit.
        return unplaced.isEmpty
    }

    /// A batch that says only where lists stand (a report's answer that
    /// moved no view: in a fling, the measurement a slice's rows sent, half
    /// its batches) and nothing of the page's. It changes no view, so none of
    /// a batch's passes over the views runs (`apply`): each list takes its
    /// snapshot and its corrections as in any batch, and its table the rows
    /// the snapshot places.
    static func onlySnapshots(_ batch: Batch) -> Bool {
        !batch.ops.isEmpty && batch.ops.allSatisfy { $0.op == .collections } && batch.error == nil && batch.wakelock == nil && batch.deliveryHold == nil
            && batch.orientation == nil && batch.rootTabs == nil && batch.routeInspectors == nil && !batch.splitChanged && !batch.layoutProvisional && !batch.controls
    }

    /// Fast path for a batch that carries only `.present` motion ticks and
    /// changes no structure, controls, or pending scroll/focus state.
    func applyPresentOnly(_ batch: Batch, languageChanged: Bool) -> Bool {
        guard !applying, !languageChanged, !batch.ops.isEmpty,
              !batch.replacesTree, batch.rides.isEmpty,
              !batch.splitChanged, batch.routeInspectors == nil,
              batch.rootTabs == nil, batch.segmentGroups == nil,
              batch.controlReads?.isEmpty != false, !batch.controls,
              batch.error == nil, batch.wakelock == nil, batch.orientation == nil,
              !batch.layoutProvisional, batch.input == nil,
              waiting.isEmpty, afterBatchWork.isEmpty, pendingScrolls.isEmpty,
              textNamespace == session?.text.namespace,
              batch.ops.allSatisfy({ $0.op == .present }) else { return false }
        let post = Self.signpostLog.signpostsEnabled ? Self.signposts.beginInterval("apply", "\(batch.ops.count) ops") : nil
        let phase = HostPhases.shared.begin(.apply)
        defer { if let post { Self.signposts.endInterval("apply", post) }; HostPhases.shared.end(phase) }
        let keepFit = preservesDocumentFit(batch) && viewport.hasCurrentDocumentFit
        if !keepFit { viewport.invalidateDocumentFit() }
        anchorChanges.reset()
        svg?.seek(clock: session?.clock); boxAnimations.seek(clock: session?.clock)
        applying = true
        var spatial = false
        for op in batch.ops {
            let id = op.id
            guard let v = views[id] ?? leaving[id]?.view else { continue }
            if let boxFilters, !boxFilters.isEmpty { boxFilters.touched(v) }
            if let c = v.paragraphOwner.canvasAbove { c.needsCapture = true }
            let x = CGFloat(op.x)
            switch op.property {
            case "translate": v.translatePx = CGPoint(x: x, y: CGFloat(op.y)); v.translatePercent = CGPoint(x: CGFloat(op.w), y: CGFloat(op.h)); v.applyTransform(); spatial = true
            case "layout": v.layoutOffset = CGPoint(x: x, y: CGFloat(op.y)); v.layoutResize = CGSize(width: CGFloat(op.w), height: CGFloat(op.h)); v.applyTransform(); v.applySurface(); spatial = true
            case "scale": v.scale = CGPoint(x: x, y: CGFloat(op.y)); v.applyTransform(); spatial = true
            case "rotate": v.rotate = x; v.rotationAxis = [op.y, op.w, op.h]; v.applyTransform(); spatial = true
            case "opacity": v.presentedAlpha = x; v.alphaValue = v.disabledShown ? x * NodeView.disabledOpacity : x; v.refreshPressOpacity()
            case "flight": flightHost.present(id, x); spatial = true
            default: break
            }
        }
        if !flightHost.isEmpty { flightHost.batchApplied() }
        if spatial {
            ownerTerms.writeScrollers(geometryChanged: true)
            if !keepFit || !viewport.hasCurrentDocumentFit {
                textViewportIndex = nil
                if session?.view?.transitionHeld != true { fitDocument() }
            } else if batch.ops.contains(where: { $0.property != "opacity" && selection.mayMoveParagraph($0.id) }) {
                textViewportIndex = nil
            }
        }
        if glassGroups.reconcile() { fitDocument() }
        positionContexts()
        applying = false
        if spatial {
            flushCursorRects()
            videoVisibility?.changed()
            ShadowStand.followAll()
            titleBarRegions.sync()
        }
        if let boxFilters, !boxFilters.isEmpty { boxFilters.render() }
        if keepFit && scrollRestFollow != nil && !ExactEnv.agentFreezes { followPointerAfterScroll() }
        else { followPointer() }
        FileDrag.owe()
        return true
    }

    /// Fast path for a batch that carries only collection snapshots and changes
    /// no views: apply snapshots, sync native tables, settle offsets and skip
    /// the presenter's full finalization, transaction and text passes.
    func applySnapshots(_ batch: Batch) -> Bool {
        guard !applying, Self.onlySnapshots(batch),
              waiting.isEmpty, afterBatchWork.isEmpty, pendingScrolls.isEmpty,
              textNamespace == session?.text.namespace else { return false }
        applying = true
        defer { applying = false }
        PaintOrder.begin()
        defer { PaintOrder.end() }
        collections.beginBatch(batch)
        tables.sync(batch)
        positionContexts()
        PaintOrder.flush()
        collections.endBatch()
        settleOwedSnaps(true)
        collections.observeKnobDrags()
        collections.limitPrepared()
        return true
    }

    /// Scroll notifications can arrive repeatedly before the next refresh.
    /// One queued turn leaves AppKit's synchronizer first; the display link
    /// remains the fallback when notifications stop. Tokens retire old turns
    /// without allowing them to consume a new session's pending work.
    struct PumpSchedule {
        private(set) var refreshInterval: TimeInterval = 1.0 / 60
        private var queued: UInt64?
        private var serial: UInt64 = 0
        private var lastPostSyncSlice: TimeInterval?

        mutating func updateInterval(_ interval: TimeInterval) {
            if interval.isFinite && interval > 0 { refreshInterval = interval }
        }
        private func recentPostSyncSlice(at time: TimeInterval) -> Bool {
            lastPostSyncSlice.map { time - $0 < refreshInterval * 0.75 } ?? false
        }
        mutating func queuePostSync(at time: TimeInterval) -> UInt64? {
            guard queued == nil, !recentPostSyncSlice(at: time) else { return nil }
            serial &+= 1
            queued = serial
            return serial
        }
        mutating func takePostSync(_ token: UInt64, at time: TimeInterval) -> Bool {
            guard queued == token else { return false }
            queued = nil
            lastPostSyncSlice = time
            return true
        }
        mutating func takeDisplayLink(interval: TimeInterval, at time: TimeInterval) -> Bool {
            updateInterval(interval)
            return queued == nil && !recentPostSyncSlice(at: time)
        }
        mutating func cancel() {
            queued = nil
            // Emptying or settling the pump cancels its queued turn, but
            // fresh work in this same frame still shares the slice allowance.
        }
        /// Record a heavy frame (such as a collection rebase shift) so the next
        /// overscan slice waits for the following display refresh instead of
        /// stacking onto the same run-loop turn.
        mutating func deferPostSync(at time: TimeInterval) {
            queued = nil
            lastPostSyncSlice = time
        }
    }

    /// Charge the report (decode, layout and apply) to the
    /// rows it created. Cheap rows share those fixed costs in the next report.
    /// Grow at most twofold and retain recent expensive samples conservatively.
    struct ListFillCost {
        private(set) var secondsPerRow: TimeInterval?
        private var lastRows = 1
        private var lastSeconds: TimeInterval = .infinity
        mutating func record(seconds: TimeInterval, rows: Int, requested: UInt32? = nil) {
            guard rows > 0 else { return }
            let sample = max(0.000001, seconds / Double(rows))
            // A demand-limited tail slice (fewer rows built than requested) carries
            // full report fixed overhead over a tiny tail; do not let it collapse a
            // learned batch size unless the slice itself ran long.
            if let requested, rows < Int(requested), let prev = secondsPerRow,
               seconds <= prev * Double(requested) {
                return
            }
            secondsPerRow = max(sample, (secondsPerRow ?? sample) * 0.75 + sample * 0.25)
            lastRows = rows
            lastSeconds = seconds
        }
        func rows(within remaining: TimeInterval) -> UInt32 {
            guard remaining > 0 else { return 0 }
            guard let secondsPerRow else { return 1 }
            let fitting = floor(remaining * 0.9 / secondsPerRow)
            // When the last slice finished inside budget (fixed report overhead
            // plus row cost), keep or probe a 2-row batch so amortized per-row
            // cost can converge instead of locking at 1 row per report.
            if fitting <= 1, lastSeconds < remaining * 0.9 {
                return 2
            }
            return UInt32(max(0, min(Double(lastRows) * 2, fitting, Double(UInt32.max - 1))))
        }
    }
}
#endif
