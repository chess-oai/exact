import Foundation
import QuartzCore
import ExactKit
import ExactCore
import CExact
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The pictures a batch affects, and the decoded results taken from the core
/// ahead of their views' own turn, so a change that shows content puts the
/// pixels already decoded for it in the same frame (LLP 1145 D6).
final class RevealCoordinator {
    struct WeakContainer {
        weak var view: NodeView?
    }

    var affectedViews = Set<UInt32>()
    private(set) var affectedSubtrees: [WeakContainer] = []
    private var subtreeIndex: [ObjectIdentifier: Int] = [:]
    var affectedAll = false

    /// Ready results taken from delivery cells for views outside the current
    /// affected pass, held until their normal wake reconcile turn.
    var stagedReady: [UInt64: NativeRasterLease] = [:]
    #if DEBUG
    var testReadyPixelScans = 0
    #endif

    func noteAffected(under root: NodeView?) {
        if let root {
            let identity = ObjectIdentifier(root)
            if let at = subtreeIndex[identity], affectedSubtrees[at].view === root { return }
            // A later view may reuse a released root's address within this batch.
            subtreeIndex[identity] = affectedSubtrees.count
            affectedSubtrees.append(WeakContainer(view: root))
        } else {
            affectedAll = true
        }
    }

    func takeStaged(_ request: UInt64) -> NativeRasterLease? {
        guard request != 0 else { return nil }
        return stagedReady.removeValue(forKey: request)
    }

    func hasStaged(_ request: UInt64) -> Bool {
        request != 0 && stagedReady[request] != nil
    }

    func clearBatchAffected() {
        affectedViews.removeAll()
        affectedSubtrees.removeAll()
        subtreeIndex.removeAll()
        affectedAll = false
    }

    func reset() {
        clearBatchAffected()
        stagedReady.removeAll()
    }
}

extension RasterLoader {
    func affected(under root: NodeView) {
        reveal.noteAffected(under: root)
    }

    /// `view` moved into or out of a window (`NodeView.didMoveToWindow`).
    /// UIKit delivers `didMoveToWindow` to every descendant in a moved subtree,
    /// so update `view` alone in O(1) without walking descendants or recording
    /// every view as an affected subtree root.
    func viewMovedToWindow(_ view: NodeView) {
        guard !destroyed else { return }
        guard view.window != nil else {
            leftScreen()
            return
        }
        let hasInterest = interests[view.id] != nil
        let hasWait = pictureWaits[view.id] != nil
        let hasDeferred = deferred[view.id] != nil
        if hasInterest || hasWait || hasDeferred {
            reveal.affectedViews.insert(view.id)
            if hasInterest, liveWants.contains(view.id), !destinationCheckQueued {
                if let presenter = view.presenter, presenter.applying {
                    destinationCheckQueued = true
                    presenter.afterBatch { [weak self] in
                        guard let self else { return }
                        destinationCheckQueued = false; killHiddenWants(under: nil)
                    }
                } else if var item = interests[view.id], item.activeDecode, !Self.hasDestination(view) {
                    killWant(view.id, &item); interests[view.id] = item
                }
            }
            if hasWait, let presenter = view.presenter, presenter.applying {
                schedulePackageBatchCheck(on: presenter)
            }
            if (hasInterest || hasWait), !mainWakeQueued {
                mainWakeQueued = true
                backend.wake()
            }
        }
    }

    /// Put already-ready pixels onto `view` inside `resized` (such as a
    /// collection view cell bound during UIKit commit) without forcing layout.
    func acceptReadyIfAvailable(_ view: NodeView) {
        reveal.affectedViews.insert(view.id)
        guard !destroyed, !paused, view.raster == nil,
              view.bounds.width > 0, view.bounds.height > 0,
              var item = interests[view.id], !item.delivered, item.failure == nil,
              view.loadGeneration == item.generation, view.presenter?.views[view.id] === view,
              Self.hasDestination(view) else { return }
        // A view parked off screen (`park`) takes its picture back only on
        // screen: laid out off screen, it would hold again the room it gave up.
        if item.parked {
            guard viewOrder(view).onScreen else { return }
            item.parked = false; interests[view.id] = item; unpark(view.id)
        }
        if item.request == 0, case (let metadata?, nil) = backend.metadata(item.source), !metadata.svg {
            let offered = requestedPixel(view, metadata)
            let hdr = Self.wantsHDR(view, metadata)
            let aspect = Self.svgAspect(view, metadata)
            if let plan = RasterDecodePlan.fit(metadata, pixel: offered, available: Int(budget), hdr: hdr, aspect: aspect) {
                let order = viewOrder(view)
                var demand = ExactRasterDemand()
                demand.view = UInt64(view.id); demand.view_generation = UInt64(item.generation)
                demand.source = item.source.id; demand.generation = item.source.id
                demand.width = UInt32(plan.width); demand.height = UInt32(plan.height)
                demand.priority = order.priority; demand.rank = order.rank
                demand.natural_width = UInt32(metadata.naturalSize.width)
                demand.natural_height = UInt32(metadata.naturalSize.height)
                demand.encoded_bytes = UInt64(metadata.encodedBytes)
                demand.header_bytes = UInt64(metadata.headerBytes)
                demand.stride = UInt64(plan.stride); demand.scratch_bytes = UInt64(plan.scratchBytes)
                demand.variant = plan.variant
                // Give the backend the view's order before a worker can take the demand, as `reconcile` does: the first show counts by it (LLP 1011 §4)
                syncSourceOrder(item.source)
                let submitted = submitDemand(demand)
                if submitted.request != 0 {
                    item.request = submitted.request; item.demand = demand
                    item.requestedPixel = offered; item.offeredPixel = offered
                    item.variant = plan.variant
                    item.decode = RasterDecodeKey(width: plan.width, height: plan.height, variant: plan.variant)
                    item.admissionDeferred = false
                    interests[view.id] = item
                }
            }
        }
        guard item.request != 0 else { return }
        let lease = reveal.takeStaged(item.request)
            ?? (exact_raster_status(id, item.request) == 4
                ? NativeRasterLease(exact_raster_take_ready(id, item.request))
                : nil)
        guard let lease else { return }
        var landed: [(view: NodeView, generation: Int, size: CGSize?)] = []
        var settled: [(view: NodeView, generation: Int?, failure: String?)] = []
        var deliveredPresenter: Presenter?
        acceptPixels(viewID: view.id, item: &item, view: view, lease: lease,
                     landed: &landed, settled: &settled, tookFor: &deliveredPresenter)
        if !landed.isEmpty || !settled.isEmpty || deliveredPresenter != nil {
            DispatchQueue.main.async { [weak self, landed, settled, weak deliveredPresenter] in
                self?.publish(landed, settled, presenter: deliveredPresenter)
            }
        }
    }

    /// Take ready pixels for laid-out views under `root` (or all affected
    /// views when `root == nil`) without forcing layout. Used for projections
    /// and transition destination snapshots before they show (LLP 1145 D6).
    func takeReadyPixels(under root: NodeView?) {
        guard !destroyed, !paused else { return }
        guard !reveal.stagedReady.isEmpty || !liveWants.isEmpty
            || interests.values.contains(where: { !$0.delivered && $0.failure == nil && $0.request != 0 }) else { return }
        #if DEBUG
        reveal.testReadyPixelScans &+= 1
        #endif
        var landed: [(view: NodeView, generation: Int, size: CGSize?)] = []
        var settled: [(view: NodeView, generation: Int?, failure: String?)] = []
        var tookFor: Presenter?
        let targetIDs = affectedInterestIDs(under: root)
        drainReadyDeliveries(accepting: targetIDs, landed: &landed, settled: &settled, tookFor: &tookFor)
        for viewID in targetIDs {
            acceptReadyForInterest(viewID, landed: &landed, settled: &settled, tookFor: &tookFor)
        }
        if !landed.isEmpty || !settled.isEmpty || tookFor != nil {
            DispatchQueue.main.async { [weak self, landed, settled, weak tookFor] in
                self?.publish(landed, settled, presenter: tookFor)
            }
        }
    }

    /// After the outermost `Presenter.apply`: the pictures the batch affected
    /// that are laid out take the results ready for them (LLP 1145 D6).
    func finishBatchReveal() {
        guard !destroyed, !paused else { reveal.clearBatchAffected(); return }
        // The batch's layout may have moved pictures off screen.
        picturesMoved()
        let affectedIDs = affectedInterestIDs(under: nil)
        reveal.clearBatchAffected()
        var landed: [(view: NodeView, generation: Int, size: CGSize?)] = []
        var settled: [(view: NodeView, generation: Int?, failure: String?)] = []
        var tookFor: Presenter?
        drainReadyDeliveries(accepting: affectedIDs, landed: &landed, settled: &settled, tookFor: &tookFor)
        for viewID in affectedIDs {
            acceptReadyForInterest(viewID, landed: &landed, settled: &settled, tookFor: &tookFor)
        }
        if !landed.isEmpty || !settled.isEmpty || tookFor != nil {
            DispatchQueue.main.async { [weak self, landed, settled, weak tookFor] in
                self?.publish(landed, settled, presenter: tookFor)
            }
        }
    }

    /// Free delivery cells currently held ready by the core (up to snapshot
    /// bound `DELIVERY_CELLS`). Results for views in `accepting` go straight on
    /// their layers if laid out; all others are staged as leases for their
    /// normal wake turn (scheduled on the first staged result).
    private func drainReadyDeliveries(accepting: Set<UInt32>,
                                      landed: inout [(view: NodeView, generation: Int, size: CGSize?)],
                                      settled: inout [(view: NodeView, generation: Int?, failure: String?)],
                                      tookFor: inout Presenter?) {
        var stagedAny = false
        for _ in 0..<RasterWorkers.deliveryCells {
            let ready = exact_raster_take_ready(id, 0)
            guard let lease = NativeRasterLease(ready), ready.request != 0 else { break }
            if let viewID = viewID(forRequest: ready.request), accepting.contains(viewID),
               var item = interests[viewID], let view = item.view,
               view.loadGeneration == item.generation, view.presenter?.views[viewID] === view,
               view.bounds.width > 0, view.bounds.height > 0 {
                adoptWant(viewID, &item, view: view)
                acceptPixels(viewID: viewID, item: &item, view: view, lease: lease,
                             landed: &landed, settled: &settled, tookFor: &tookFor)
            } else {
                let firstStaged = reveal.stagedReady.isEmpty
                reveal.stagedReady[ready.request] = lease
                if firstStaged { stagedAny = true }
            }
        }
        if stagedAny { backend.wake() }
    }

    private func acceptReadyForInterest(_ viewID: UInt32,
                                        landed: inout [(view: NodeView, generation: Int, size: CGSize?)],
                                        settled: inout [(view: NodeView, generation: Int?, failure: String?)],
                                        tookFor: inout Presenter?) {
        guard var item = interests[viewID], let view = item.view,
              !item.delivered, item.failure == nil,
              view.loadGeneration == item.generation, view.presenter?.views[viewID] === view,
              view.bounds.width > 0, view.bounds.height > 0, Self.hasDestination(view) else { return }
        adoptWant(viewID, &item, view: view)
        guard item.request != 0 else { return }
        let lease = reveal.takeStaged(item.request)
            ?? (exact_raster_status(id, item.request) == 4
                ? NativeRasterLease(exact_raster_take_ready(id, item.request))
                : nil)
        guard let lease else { return }
        acceptPixels(viewID: viewID, item: &item, view: view, lease: lease,
                     landed: &landed, settled: &settled, tookFor: &tookFor)
    }

    private func acceptPixels(viewID: UInt32, item: inout Interest, view: NodeView, lease: NativeRasterLease,
                              landed: inout [(view: NodeView, generation: Int, size: CGSize?)],
                              settled: inout [(view: NodeView, generation: Int?, failure: String?)],
                              tookFor: inout Presenter?) {
        let restored = item.restoring
        item.delivered = true; item.declines = 0; item.restoring = false
        if item.retrying || item.watching { unwatch(viewID, &item) }
        timings.decoded(viewID)
        if let size = view.acceptRaster(lease, generation: item.generation) {
            view.displayedSource = item.source.name
            displayedPictures[viewID] = pictures.isPackage(item.source.name) ? (item.source.name, { [weak view] in view }) : nil
            if !item.sizeReported { item.sizeReported = true; landed.append((view, item.generation, size)) }
            if !restored, item.requestedPixel > 0 { item.lastLanded = LandedDecode(item) }
            item.shown = true; tookFor = view.presenter
            if !item.announced { item.announced = true; settled.append((view, item.generation, nil)) }
        }
        timings.delivered(viewID)
        interests[viewID] = item; noteLanded(viewID, item)
    }

    private func viewID(forRequest request: UInt64) -> UInt32? {
        for (viewID, item) in interests {
            if item.request == request || item.want?.peekSubmitted()?.request == request { return viewID }
        }
        return nil
    }

    private static func isUnder(_ view: NodeView, ancestors: Set<ObjectIdentifier>) -> Bool {
        var cur: PlatformView? = view
        while let v = cur {
            if ancestors.contains(ObjectIdentifier(v)) { return true }
            cur = v.superview
        }
        return false
    }

    private func affectedInterestIDs(under root: NodeView?) -> Set<UInt32> {
        if let root {
            var ids = Set<UInt32>()
            for (viewID, item) in interests {
                if let view = item.view, view === root || view.isDescendant(of: root) { ids.insert(viewID) }
            }
            return ids
        }
        if reveal.affectedAll { return Set(interests.keys) }
        var ids = reveal.affectedViews.filter { interests[$0] != nil }
        let subtrees = reveal.affectedSubtrees.compactMap(\.view)
        if !subtrees.isEmpty && interests.count > ids.count {
            let subtreeIDs = Set(subtrees.map(ObjectIdentifier.init))
            for (viewID, item) in interests where !ids.contains(viewID) {
                if let view = item.view, Self.isUnder(view, ancestors: subtreeIDs) {
                    ids.insert(viewID)
                }
            }
        }
        return ids
    }
}
