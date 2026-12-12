import Foundation
import ExactKit
import CExact
import ExactCore
#if os(macOS)
import AppKit
#else
import UIKit
#endif

final class NativeRasterCharge: RasterBackingCharge, @unchecked Sendable {
    let id: UInt64
    init(_ id: UInt64) { self.id = id }
    deinit { exact_raster_charge_release(id) }
}

/// View ownership pins the core lease; the provider separately owns its charge.
final class NativeRasterLease: ImageLease {
    let id: UInt64
    let decoded: RasterImage
    var image: any ImageBitmap { decoded }
    init?(_ ready: ExactRasterReady) {
        guard ready.lease != 0, let pointer = UnsafeRawPointer(bitPattern: UInt(ready.payload)) else { return nil }
        id = ready.lease
        decoded = Unmanaged<RasterImage>.fromOpaque(pointer).takeUnretainedValue()
    }
    deinit { exact_raster_lease_release(id) }
}

/// Main-thread view interests. Replacement keeps the old lease/natural size
/// until this exact generation accepts a new lease, or fails for good;
/// metadata alone never paints. A picture under `display: none` is not
/// decoded (LLP 1145 D5).
final class RasterLoader: ImageLoader {
    /// An image waiting at the source or metadata cap. Weak: it keeps no
    /// removed view, resolver generation or session alive while it waits.
    final class DeferredInterest {
        weak var view: NodeView?
        weak var resolver: AssetResolver?
        let generation: Int
        let source: String
        let announced: Bool
        let sizeReported: Bool
        let shown: Bool
        /// Its view let its picture go off screen (`park`): admitted, it asks
        /// for it again only on screen.
        var parked: Bool
        init(view: NodeView, resolver: AssetResolver, source: String,
             announced: Bool = false, sizeReported: Bool = false, shown: Bool = false, parked: Bool = false) {
            self.view = view; self.resolver = resolver; generation = view.loadGeneration; self.source = source
            self.announced = announced; self.sizeReported = sizeReported; self.shown = shown; self.parked = parked
        }
    }
    /// A decode that painted on a view: what it asks for again once a
    /// replacement that failed has let its picture go off screen (`park`).
    struct LandedDecode {
        let pixel: Int
        let variant: UInt32
        let aspect: (Int, Int)?
        init(_ item: Interest) {
            pixel = item.requestedPixel; variant = item.variant
            aspect = item.aspect.count == 2 ? (item.aspect[0], item.aspect[1]) : nil
        }
    }
    struct Interest {
        weak var view: NodeView?
        let generation: Int
        let source: RasterSource
        /// Pending or worker-submitted header → decode handoff (LLP 1178 D3).
        var want: RasterWant? = nil
        var order: RasterOrder = .unplaced
        var request: UInt64 = 0
        var demand: ExactRasterDemand?
        var variant = RasterVariant.own8
        var requestedPixel = 0
        /// The decode its request asked for.
        var decode: RasterDecodeKey?
        var offeredPixel = 0
        var failure: String?
        var delivered = false
        /// Its `load` or `error` went out: once per source, as `<img>`'s.
        var announced = false
        /// The core's request queue was full: asked again on the next pass.
        var admissionDeferred = false
        /// Declined decodes since it last painted, and the delay it waits out
        /// before asking again: its token, which a reset or a new wait retires.
        var declines = 0
        var waiting: Int?
        /// Off screen, its picture let go of or its decode not asked for
        /// (`park`): asked for again once its view is on screen.
        var parked = false
        /// Its download failed in a way asking again may mend, its `error`
        /// held while it is asked again on screen (`hold`): the retries this
        /// showing, the wait's token, and whether it waits off screen.
        var held = false
        var retries = 0
        var retryWaiting: Int?
        var offscreen = false
        /// A retry's download is under way: still watched, so leaving the
        /// screen meanwhile starts the count over.
        var retrying = false
        /// A first download whose box could fill the screen, off screen:
        /// watched, so a scroll that brings it on screen hurries it (`urge`).
        var watching = false
        /// An SVG under `object-fit: fill`: the box's pixel size its plan
        /// took, a different picture once either axis moves (LLP 1011.001 D1).
        var aspect: [Int] = []
        /// Under `display: none` with its header read: nothing is decoded
        /// until it shows, its natural size and `load` went out from the
        /// header (LLP 1145 D5).
        var noDestination = false
        /// Its natural size went out (from its header or its pixels).
        var sizeReported = false
        /// Its pixels went on its view at some size: a later decode that
        /// fails leaves them.
        var shown = false
        /// The last decode it asked for that painted on its view.
        var lastLanded: LandedDecode?
        /// Its replacement failed and `park` let go of the picture it kept:
        /// on screen it asks for `lastLanded` again, not for its box.
        var restoring = false
        /// It asks for a decode that has not landed: one that failed asks for
        /// none, unless it is restoring.
        var activeDecode: Bool { !delivered && (failure == nil || restoring) }
    }
    /// How long a view waits after each declined decode before asking again;
    /// past the last, the decline is its `error`, as a page's `<img>` errs
    /// for a file and never for a busy machine. ImageIO says only that a
    /// decode failed; a JPEG or PNG it cannot decode fails its header read
    /// first (macOS 27), so a file that fails here anyway errs 1.75 s late,
    /// inside the agent's 3 s bound.
    static let declineDelays: [Double] = [0.25, 0.5, 1]
    /// Eight viewport-sized RGBA bitmaps, bounded to 32–192 MiB. Start at
    /// the floor until the owning view has geometry, never a process screen.
    static let minimumBudget: UInt64 = 32 * 1024 * 1024
    static func viewportBudget(size: CGSize, scale: CGFloat) -> UInt64 {
        let pixels = size.width * size.height * scale * scale
        guard pixels.isFinite, pixels >= 0 else { return minimumBudget }
        return UInt64(min(192 * 1024 * 1024, max(CGFloat(minimumBudget), pixels * 4 * 8)))
    }
    /// Sources no view shows whose metadata stays for the cache's keys.
    static let coldSources = 256
    private(set) var budget: UInt64
    let id: UInt64
    let backend: RasterBackend
    /// Package pictures admitted and revoked (PackagePictures.swift).
    let pictures = PackagePictures()
    var interests: [UInt32: Interest] = [:]
    var deferred: [UInt32: DeferredInterest] = [:]
    /// The source each view's last refusal before a fetch named: its `error`
    /// goes out once, though every props op asks for that source again.
    var refused: [UInt32: String] = [:]
    /// Package pictures refused admission, by view: asked again after each
    /// commit, since an implementation bound or a permission granted since
    /// may let one in (LLP 1133.019 D2).
    var refusedPictures: [UInt32: RefusedPicture] = [:]
    private var deferredCursor: UInt32 = 0
    /// Package pictures waiting until their view shows and is laid out (LLP 1145 D5).
    var pictureWaits: [UInt32: PackageWait] = [:]
    /// Views currently displaying a package picture, so revocation withdraws a
    /// displayed raster even while a replacement loads (LLP 1133.019 D2).
    var displayedPictures: [UInt32: (source: String, view: () -> NodeView?)] = [:]
    /// Interests that currently hold a worker handoff (`want`), for fast
    /// cancellation when a view hides (`destinationsChanged`).
    var liveWants = Set<UInt32>()
    var destinationCheckQueued = false
    var mainWakeQueued = false
    var packageBatchCheckQueued = false
    let reveal = RevealCoordinator()
    /// The views parked off screen (`park`), for the scroll check.
    var parked = Set<UInt32>()
    /// The pictures decoded smaller than their boxes for want of room (RasterRoom.swift).
    var room = RasterRoom()
    /// Scroll travel tracker for viewport-order ranking.
    let scrollTracker = RasterScrollTracker()
    #if os(macOS)
    private var scrollObserver: NSObjectProtocol?
    #else
    private final class ScrollWatch {
        weak var scroller: UIScrollView?
        var lastOffset: CGPoint
        let observation: NSKeyValueObservation
        init(_ scroller: UIScrollView, _ observation: NSKeyValueObservation) {
            self.scroller = scroller
            self.lastOffset = scroller.contentOffset
            self.observation = observation
        }
    }
    private var scrollWatches: [ObjectIdentifier: ScrollWatch] = [:]
    #if DEBUG
    package var scrollWatchCount: Int { scrollWatches.count }
    #endif
    #endif
    var paused = false
    var destroyed = false
    private var pressure: DispatchSourceMemoryPressure?
    #if DEBUG
    var testBackend: RasterBackend { backend }
    private(set) var testReconciliations = 0
    /// Each `load` (nil) or `error` (its reason) a pass announced or delivered, by view.
    private(set) var testAnnounced: [(view: UInt32, failure: String?)] = []
    private(set) var testDelivered: [(view: UInt32, failure: String?)] = []
    /// Stands in for the core's request: a request id, or 0 and its refusal.
    var testRequest: ((ExactRasterDemand) -> (request: UInt64, refusal: UInt64?))? {
        didSet { backend.setHasTestRequest(testRequest != nil) }
    }
    /// Decode requests submitted directly on a worker from `inspectOne`.
    var testWorkerRequests: Int { backend.lock.lock(); defer { backend.lock.unlock() }; return backend.testWorkerRequests }
    /// The next `count` decodes fail as ImageIO's do on a busy system.
    func testDecline(next count: Int) { backend.lock.lock(); backend.testDeclines = count; backend.lock.unlock() }
    /// Whether the core holds the picture a view asked for ready, not yet taken.
    func testReady(_ view: UInt32) -> Bool {
        let active = interests[view]?.request ?? 0
        let request = active != 0 ? active : (interests[view]?.want?.peekSubmitted()?.request ?? 0)
        guard request != 0 else { return false }
        return exact_raster_status(id, request) == 4
    }
    var testPictureWaits: Int { pictureWaits.count }
    func testHasInterest(_ view: UInt32) -> Bool { interests[view] != nil }
    func testHasRequest(_ view: UInt32) -> Bool {
        (interests[view]?.request ?? 0) != 0 || (interests[view]?.want?.peekSubmitted()?.request ?? 0) != 0
    }
    #endif
    init(budget: UInt64 = RasterLoader.minimumBudget,
         sourceLimit: Int = 1152, metadataLimit: Int = 64) {
        self.budget = max(Self.minimumBudget, budget)
        id = exact_raster_session_create(self.budget)
        backend = RasterBackend(id: id, budget: self.budget, sourceLimit: sourceLimit, metadataLimit: metadataLimit); backend.loader = self
        RasterWorkers.shared.add(backend)
        let pressure = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .global(qos: .utility))
        pressure.setEventHandler { [weak backend] in backend?.trim() }
        pressure.resume(); self.pressure = pressure
    }
    deinit { shutdown() }
    func fit(size: CGSize, scale: CGFloat) {
        let next = Self.viewportBudget(size: size, scale: scale)
        guard !destroyed, next != budget else { return }
        let grew = next > budget
        budget = next
        backend.setBudget(next)
        exact_raster_session_budget(id, next)
        if grew { lookForRoom() }
    }
    /// Reconsider decode resolution even when the boxes kept their point
    /// sizes, and HDR against the display (LLP 1100 D9).
    func displayChanged() {
        for interest in Array(interests.values) {
            if let view = interest.view { resized(view); rangeChanged(view) }
        }
    }
    /// Re-plan an HDR picture whose decode no longer matches its node's
    /// limit or display (LLP 1100 D8, D9).
    func rangeChanged(_ view: NodeView) {
        guard var interest = interests[view.id] else { return }
        takeReady(view, &interest)
        if interest.request == 0 && !interest.delivered {
            let order = viewOrder(view)
            interest.order = order
            interests[view.id] = interest
            interest.want?.update(Self.snapshot(view, generation: interest.generation, order: order))
            return
        }
        guard let metadata = backend.metadata(interest.source).0, metadata.hdr else { return }
        if Self.wantsHDR(view, metadata) != (interest.variant == RasterVariant.hdr) { retry(view.id) }
    }
    static func snapshot(_ view: NodeView, generation: Int, order: RasterOrder = .unplaced) -> RasterWantSnapshot {
        #if os(iOS) || os(tvOS)
        let isButtonRaster = view.buttonRasterView != nil
        #else
        let isButtonRaster = false
        #endif
        return RasterWantSnapshot(
            viewID: view.id,
            generation: generation,
            boundsSize: view.bounds.size,
            hasDestination: hasDestination(view),
            displayScale: displayScale(view),
            objectFit: view.style["object_fit"]?.string ?? "fill",
            imageRendering: view.style["image_rendering"]?.string,
            isButtonRaster: isButtonRaster,
            mayShow: order.onScreen,
            rank: order.rank,
            allowsHDR: DisplayRange.showsHDR(view, limit: view.style["dynamic_range_limit"]?.string)
        )
    }
    func makeWant(_ view: NodeView, generation: Int, order: RasterOrder) -> RasterWant? {
        guard !paused else { return nil }
        #if DEBUG
        if testRequest != nil { return nil }
        #endif
        return RasterWant(Self.snapshot(view, generation: generation, order: order))
    }
    func adoptWant(_ viewID: UInt32, _ item: inout Interest, view: NodeView?) {
        guard let want = item.want else { return }
        switch want.poll() {
        case .pending:
            return
        case .deferred:
            item.want = nil
            liveWants.remove(viewID)
            interests[viewID] = item
        case .completed(let outcome):
            item.want = nil
            liveWants.remove(viewID)
            if item.request == 0 {
                item.request = outcome.request
                item.demand = outcome.demand
                item.requestedPixel = outcome.requestedPixel
                item.offeredPixel = outcome.offeredPixel
                item.variant = outcome.variant
                item.decode = outcome.decode
                item.aspect = outcome.aspect
                item.admissionDeferred = false
                if item.watching { unwatch(viewID, &item) }
                timings.requested(viewID, at: outcome.requestedAt)
                if outcome.requestedPixel < outcome.offeredPixel {
                    view?.presenter?.session?.log("image resolution reduced for budget: \(outcome.offeredPixel) to \(outcome.requestedPixel) pixels on the longest side")
                }
            } else if outcome.request != item.request {
                cancelRequest(outcome.request)
            }
            interests[viewID] = item
        }
    }
    func killWant(_ viewID: UInt32, _ item: inout Interest) {
        liveWants.remove(viewID)
        guard let want = item.want else { return }
        item.want = nil
        let request = want.kill()
        if request != 0 && request != item.request { cancelRequest(request) }
    }
    /// The core lets go of `request`, and its finished picture a reveal
    /// staged for a later pass (`drainReadyDeliveries`) goes with it: nothing
    /// takes that picture once its request is gone, and it would hold its
    /// bytes against the budget until a reset.
    func cancelRequest(_ request: UInt64) {
        assert(request != 0, "no request to cancel")
        _ = reveal.takeStaged(request)
        exact_raster_cancel(id, request)
    }
    @discardableResult func load(_ view: NodeView, source: String, resolver: AssetResolver) -> Bool {
        load(view, source: source, resolver: resolver, countPicture: true)
    }
    /// `countPicture` false: a package picture admitted before, which a
    /// retry checks without counting again. `announced`/`sizeReported`/`shown`
    /// preserve the assignment's prior outcome when re-admitting from `pictureWaits`,
    /// and `parked` that its view let its picture go off screen.
    @discardableResult func load(_ view: NodeView, source: String, resolver: AssetResolver, countPicture: Bool,
                                 announced: Bool = false, sizeReported: Bool = false, shown: Bool = false, parked: Bool = false) -> Bool {
        func refuse(_ reason: String) {
            if !shown { withdraw(view) } else { drop(view.id) }
            if !announced, refused[view.id] != source { refused[view.id] = source; announce([(view, view.loadGeneration, reason)]) }
        }
        refusedPictures[view.id] = nil
        pictureWaits[view.id] = nil
        #if os(iOS) || os(tvOS)
        view.hasRasterInterest = true
        #endif
        if source.hasPrefix("data:"), source.utf8.count > RasterInput.dataLimit {
            view.presenter?.session?.log("image refused: a data: source is over \(RasterInput.dataLimit) bytes (LLP 1011 §2)")
            refuse("a data: source over \(RasterInput.dataLimit) bytes"); return false
        }
        if let session = view.presenter?.session, let refusal = pictures.admit(source, session: session, count: countPicture) {
            refusePackage(view, generation: view.loadGeneration, source: source, resolver: resolver,
                          reason: refusal, counted: !countPicture, announced: announced, parked: parked)
            return false
        }
        // Admission asks the runner, never the implementation: a hidden package
        // picture waits until it shows, and a shown one with an empty box waits
        // until presenter layout has run (LLP 1145 D5).
        if pictures.isPackage(source), !Self.packageReady(view) {
            cancel(view.id)
            pictureWaits[view.id] = PackageWait(view: { [weak view] in view }, generation: view.loadGeneration,
                                                source: source, resolver: resolver,
                                                announced: announced, sizeReported: sizeReported, shown: shown, parked: parked)
            if let presenter = view.presenter, presenter.applying { schedulePackageBatchCheck(on: presenter) }
            return true
        }
        let retained = interests[view.id] != nil || deferred[view.id] != nil
        guard !destroyed, retained || interests.count + deferred.count < 1024 else {
            view.presenter?.session?.log("image deferred: raster subscriber limit")
            refuse("raster subscriber limit"); return false
        }
        let inBatch = view.presenter?.applying == true
        let order = viewOrder(view)
        // A parked view's worker handoff would decode it off screen.
        let want = inBatch || parked ? nil : makeWant(view, generation: view.loadGeneration, order: order)
        var wantRegistered = false
        switch backend.acquire(source, resolver: resolver, order: order, want: want) {
        case .source(let record, let registered):
            cancel(view.id)
            var interest = Interest(view: view, generation: view.loadGeneration, source: record, order: order,
                                    announced: announced, parked: parked, sizeReported: sizeReported, shown: shown)
            if parked { self.parked.insert(view.id) }
            if registered { interest.want = want; liveWants.insert(view.id); wantRegistered = true }
            if registered, !order.urgent, !order.onScreen, Self.fillsScreen(view, anywhere: true), RasterInput.remote(source) != nil {
                interest.watching = true; watch(view.id, view)
            }
            interests[view.id] = interest; reveal.affectedViews.insert(view.id)
            if !inBatch { ensureScrollWatch(for: view) }
            timings.asked(view.id); timings.admitted(view.id)
        case .busy:
            // The caps free as inspections land and views go; each wakes a
            // pass that admits it (`admitDeferred`), with no prop change.
            cancel(view.id)
            deferred[view.id] = DeferredInterest(view: view, resolver: resolver, source: source,
                                                 announced: announced, sizeReported: sizeReported, shown: shown, parked: parked)
            reveal.affectedViews.insert(view.id); backend.setHasDeferred(true)
            if !inBatch { ensureScrollWatch(for: view) }
            timings.asked(view.id)
            view.presenter?.session?.log("image queued: raster metadata/source admission")
        case .refused:
            view.presenter?.session?.log("image deferred: invalid raster source or stopped loader")
            refuse("invalid raster source"); return false
        }
        refused.removeValue(forKey: view.id)
        // Initial props run before Presenter registers the new view. Reconcile
        // after the batch, when identity checks can distinguish it from removal:
        // at its end, before the transaction commits, so a picture the core
        // already holds shows with its row (`mountPass`); and on the next turn,
        // as before, for one that must still be read or decoded. When a `Want`
        // was registered outside a batch, the worker hands off straight to
        // decode and wakes main once the pixels land (LLP 1178 D3).
        if !paused && !wantRegistered {
            if let presenter = view.presenter, presenter.applying {
                if mounting.isEmpty { presenter.afterBatch { [weak self] in self?.mountPass() } }
                mounting.insert(view.id)
            } else {
                backend.wake()
            }
        }
        return true
    }
    /// After a batch that mounted images: a reconcile of the views it loaded, whose
    /// pictures go on their layers in the batch's transaction, the row and its
    /// photo in one frame.
    /// It only takes what the core holds ready: a request it makes is decoded
    /// on a worker as any other, nothing here waits, and the sizes and events
    /// it lands go out on the next main turn, as the asynchronous pass's do
    /// (LLP 1011, "Events").
    func mountPass() {
        reconcile(.mount)
    }
    /// At the end of a boot's apply: the pictures already decoded go on their
    /// layers in the boot's own transaction, its first frame, instead of on the
    /// wake that would bring them a turn later. It takes only what the core holds
    /// ready: a window's first tree has already waited for the decodes under way for
    /// it (`endFirstShow`, LLP 1011 §4). It asks for nothing, and what it lands is
    /// reported on the next turn (LLP 1011).
    func bootPass() {
        reconcile(.boot)
    }
    func endFirstShow(applied: Bool) { backend.endFirstShow(applied: applied) }
    /// The views a batch under way asked to load: its mount pass's.
    private var mounting = Set<UInt32>()
    func cancel(_ view: UInt32) {
        refusedPictures.removeValue(forKey: view)
        refused.removeValue(forKey: view)
        pictureWaits.removeValue(forKey: view)
        drop(view)
    }
    /// The view's load in flight, waiting or under way, goes.
    func drop(_ view: UInt32) {
        timings.retired(view)
        deferred.removeValue(forKey: view)
        backend.setHasDeferred(!deferred.isEmpty)
        unpark(view); room.reduced.remove(view)
        if displayedPictures[view]?.view()?.raster == nil { displayedPictures[view] = nil }
        guard var interest = interests.removeValue(forKey: view) else { syncScrollWatch(); return }
        killWant(view, &interest)
        if interest.request != 0 { cancelRequest(interest.request) }
        backend.release(interest.source.id)
        syncSourceOrder(interest.source)
        syncScrollWatch()
    }
    /// A source refused at once fails for good: the load before it goes, and
    /// its pixels and natural size with it, a replaced source's included
    /// (LLP 1145 D5). The size is cleared on the next turn, never inside the
    /// batch that set the source.
    func withdraw(_ view: NodeView) {
        drop(view.id); displayedPictures[view.id] = nil
        if view.raster != nil { view.withdrawRaster() }
        #if os(iOS) || os(tvOS)
        let reported = view.buttonRasterView ?? view.id
        #else
        let reported = view.id
        #endif
        let generation = view.loadGeneration
        DispatchQueue.main.async { [weak view, weak presenter = view.presenter] in
            if let view, let presenter, view.loadGeneration == generation, presenter.views[view.id] === view { presenter.onIntrinsic?([(reported, nil)]) }
        }
    }
    func invalidate(_ source: String) { backend.invalidate(source) }
    /// When each image arrived, and which arrived late (LLP 1145 D2).
    let timings = RasterTimings()
    /// A presented frame (the frame sampler's, or a passive recording's update):
    /// each loading image whose box shows starts its blank time.
    func sampleBlank() {
        guard HatchDiagnosticsLink.available else { return }
        timings.sampled()
        let loading = interests.filter {
            !$0.value.delivered && ($0.value.failure == nil || $0.value.held || $0.value.restoring) && $0.value.view.map(Self.hasDestination) == true
        }
        guard !loading.isEmpty || !deferred.isEmpty else { return }
        // A decode that finished waits here for the main thread to deliver it:
        // its `decoded` is the first frame that saw it ready.
        for (key, i) in loading {
            var request = i.request
            if request == 0, let submitted = i.want?.peekSubmitted() {
                request = submitted.request
                timings.requested(key, at: submitted.requestedAt)
            }
            if request != 0 && exact_raster_status(id, request) == 4 { timings.decoded(key) }
        }
        timings.showing(loading.compactMap { key, i in i.view.map(Self.mayShow) == true ? key : nil }
            + deferred.compactMap { key, d in d.view.map(Self.mayShow) == true ? key : nil })
    }
    /// Images on screen still loading (the agent's `clock` and `screenshot`
    /// wait for them). Uses current destination so newly shown pictures count
    /// immediately before the asynchronous wake runs.
    var loadingOnScreen: Int {
        // (One held for a retry is still loading.)
        interests.values.filter { i in
            guard !i.delivered, i.failure == nil || i.held || i.restoring, let view = i.view,
                  view.loadGeneration == i.generation, view.presenter?.views[view.id] === view else { return false }
            return Self.hasDestination(view) && Self.mayShow(view)
        }.count
            + deferred.values.filter { d in
                guard let view = d.view, view.loadGeneration == d.generation, view.presenter?.views[view.id] === view else { return false }
                return Self.hasDestination(view) && Self.mayShow(view)
            }.count
            + pictureWaits.values.filter { w in
                guard let view = w.view(), view.loadGeneration == w.generation, view.presenter?.views[view.id] === view else { return false }
                return Self.packageReady(view) && Self.mayShow(view)
            }.count
    }
    /// A fragment follows its route's pictures until their first load or error,
    /// including ones above the port, and one whose `load` came from its
    /// header under `display: none` until its first pixels once it shows
    /// (LLP 1145 D5). Resolution changes and parking keep that outcome.
    /// A picture waiting to be on screen (parked, a retry held off screen, or
    /// one under `display: none`) asks for nothing meanwhile, so it is not loading.
    func loading(inside root: NodeView) -> Bool {
        interests.values.contains { item in
            guard let view = item.view, view.loadGeneration == item.generation else { return false }
            let owed = !item.announced || (!item.shown && !item.delivered && item.failure == nil)
            return owed && !item.parked && !(item.held && item.offscreen) && view.isDescendant(of: root) && Self.hasDestination(view)
        } || deferred.values.contains { item in
            guard let view = item.view, view.loadGeneration == item.generation else { return false }
            return (!item.announced || !item.shown) && view.isDescendant(of: root) && Self.hasDestination(view)
        } || pictureWaits.values.contains { wait in
            guard let view = wait.view(), view.loadGeneration == wait.generation, view.presenter?.views[view.id] === view else { return false }
            return (!wait.announced || !wait.shown) && view.isDescendant(of: root) && Self.packageReady(view)
        }
    }
    /// A loading image's box is on screen. An image sized on one axis
    /// (`width=96`, no height) has an empty box until its natural size
    /// lands, so an empty side counts as one point.
    static func mayShow(_ view: NodeView) -> Bool {
        guard view.window != nil else { return false }
        #if !os(macOS)
        if view.drawnByBar { return true }
        #endif
        let probe = CGRect(origin: view.bounds.origin, size: CGSize(width: max(1, view.bounds.width), height: max(1, view.bounds.height)))
        var root: MediaPlatformView = view
        while let parent = root.superview {
            if root.isHidden { return false }
            root = parent
        }
        var clipped = view.convert(probe, to: root).intersection(root.bounds)
        var ancestor = view.superview
        while let current = ancestor, !clipped.isEmpty {
            #if os(macOS)
            let clips = current is NSClipView || current.clipsToBounds || current.layer?.masksToBounds == true
            #else
            let clips = current.clipsToBounds
            #endif
            if clips { clipped = clipped.intersection(current.convert(current.bounds, to: root)) }
            ancestor = current.superview
        }
        return !clipped.isEmpty
    }
    /// A layout box to draw into: none under `display: none`, its own or an
    /// ancestor's, or in a pane its native container hides. A picture with
    /// none shows nothing, so it is not decoded (LLP 1145 D5).
    static func hasDestination(_ view: NodeView) -> Bool { view.hasLayoutBox }
    /// The views' interests and waits may have gained or lost a box: a
    /// `display` changed, a pane was hidden or shown, or a view moved, none of
    /// which need lay a view out. A hidden view's worker handoff is ended at
    /// once (at the batch's end during one), and a pass judges each again.
    func destinationsChanged(under root: NodeView? = nil) {
        reveal.noteAffected(under: root)
        if !liveWants.isEmpty, !destinationCheckQueued {
            if let presenter = root?.presenter ?? liveWants.lazy.compactMap({ self.interests[$0]?.view?.presenter }).first, presenter.applying {
                destinationCheckQueued = true
                presenter.afterBatch { [weak self] in
                    guard let self else { return }
                    destinationCheckQueued = false; killHiddenWants(under: nil)
                }
            } else { killHiddenWants(under: root) }
        }
        if !pictureWaits.isEmpty, let presenter = root?.presenter ?? pictureWaits.values.lazy.compactMap({ $0.view()?.presenter }).first, presenter.applying {
            schedulePackageBatchCheck(on: presenter)
        }
        if !pictureWaits.isEmpty || !interests.isEmpty { backend.wake() }
    }
    func killHiddenWants(under root: NodeView?) {
        if let root, root.kind == "image" {
            guard liveWants.contains(root.id), var item = interests[root.id], item.activeDecode, !Self.hasDestination(root) else { return }
            killWant(root.id, &item); interests[root.id] = item; return
        }
        for viewID in Array(liveWants) {
            guard var item = interests[viewID], let view = item.view else { liveWants.remove(viewID); continue }
            if let root, view !== root && !view.isDescendant(of: root) { continue }
            guard item.activeDecode, !Self.hasDestination(view) else { continue }
            killWant(viewID, &item); interests[viewID] = item
        }
    }
    /// Viewport-order rank and priority for `view`, incorporating ancestor clips
    /// and enclosing scroll travel direction (LLP 1145 D1).
    func viewOrder(_ view: NodeView) -> RasterOrder {
        var cache: [ObjectIdentifier: RasterScrollTracker.AncestorOrder] = [:]
        return scrollTracker.viewOrder(view, cache: &cache, now: CFAbsoluteTimeGetCurrent())
    }
    /// Rest keeps cold pictures within three eighths of the eight-viewport
    /// budget and drops cold mutable-file decodes. Memory pressure drops all cold metadata.
    func trimCold(keeping bytes: UInt64? = nil) { backend.trim(keeping: bytes ?? budget * 3 / 8) }
    func resized(_ view: NodeView) {
        picturesMoved()
        guard var interest = interests[view.id] else {
            if pictureWaits[view.id] != nil, Self.packageReady(view) { backend.wake() }
            return
        }
        takeReady(view, &interest)
        // Shown or hidden by `display: none` before its pixels land: a pass
        // judges it again (LLP 1145 D5).
        if interest.activeDecode, interest.noDestination == Self.hasDestination(view) {
            if !Self.hasDestination(view) { killWant(view.id, &interest); interests[view.id] = interest }
            backend.wake(); return
        }
        if interest.activeDecode {
            let order = viewOrder(view)
            interest.order = order
            interests[view.id] = interest
            // Give the backend the order before a re-ranked demand reaches the core: the first show counts by it (LLP 1011 §4)
            syncSourceOrder(interest.source)
            if interest.request == 0 {
                interest.want?.update(Self.snapshot(view, generation: interest.generation, order: order))
            } else {
                reprioritizeQueued(view.id, &interest, order: order)
            }
        }
        // Laid out to fill the screen while it loads (a viewer's picture): its download goes first.
        if !interest.delivered, Self.fillsScreen(view) { backend.urge(interest.source) }
        // A held picture laid out on or off screen: a pass sees it (`hold`).
        if interest.held || interest.retrying { backend.wake(); return }
        // A first download laid out large enough to fill the screen: a pass
        // watches it off screen, or hurries it on (`watching`).
        if !interest.delivered, !interest.watching, interest.offeredPixel == 0, Self.fillsScreen(view, anywhere: true) { backend.wake() }
        // Laid out on screen, a parked view asks for its picture.
        if interest.parked { if Self.mayShow(view) { backend.wake() }; return }
        // A box hidden by `display: none` asks for no other size.
        guard interest.offeredPixel > 0, Self.hasDestination(view) else { return }
        let metadata = backend.metadata(interest.source).0
        let pixel = requestedPixel(view, metadata)
        let rendering = view.style["image_rendering"]?.string ?? "auto"
        // Avoid re-decoding for every one-pixel live resize or small rounding.
        if (rendering != "auto" && pixel != interest.offeredPixel)
            || pixel > interest.offeredPixel * 5 / 4 || pixel * 5 / 4 < interest.offeredPixel {
            if !keepBitmapDecode(&interest, offered: pixel, metadata: metadata, view: view) { retry(view.id) }
            return
        }
        // An SVG filling its box is drawn at the box's ratio: either axis past the band is another picture.
        if let aspect = metadata.flatMap({ Self.svgAspect(view, $0) }), interest.aspect.count == 2 {
            let moved = zip([aspect.0, aspect.1], interest.aspect).contains { now, was in now > was * 5 / 4 || now * 5 / 4 < was }
            if moved { retry(view.id) }
        }
    }
    /// Adopts the view's worker handoff and puts a picture the core holds
    /// ready on it (`acceptReadyIfAvailable`), which may ask for one, then
    /// reads its interest again: a copy from before would drop that request,
    /// which nothing would then cancel.
    private func takeReady(_ view: NodeView, _ interest: inout Interest) {
        adoptWant(view.id, &interest, view: view); acceptReadyIfAvailable(view)
        guard let current = interests[view.id] else { preconditionFailure("taking a ready picture keeps its interest") }
        interest = current
    }
    /// The view's device pixels per point.
    static func displayScale(_ view: NodeView) -> CGFloat {
        #if os(macOS)
        return view.pixelScale ?? 1
        #else
        return view.traitCollection.displayScale
        #endif
    }
    static func svgAspect(_ view: NodeView, _ metadata: RasterMetadata) -> (Int, Int)? {
        snapshot(view, generation: 0).svgAspect(metadata: metadata)
    }
    func requestedPixel(_ view: NodeView, _ metadata: RasterMetadata?) -> Int {
        Self.snapshot(view, generation: 0).requestedPixel(metadata: metadata)
    }
    private func retry(_ view: UInt32) { if replan(view) { reconcile() } }
    /// The view's decode goes and the next pass plans it again; its pixels
    /// stay on it until the new decode lands. False when it has no interest.
    func replan(_ view: UInt32) -> Bool {
        guard var item = interests[view] else { return false }
        killWant(view, &item)
        if item.request != 0 { cancelRequest(item.request) }
        item.request = 0; item.demand = nil; item.requestedPixel = 0; item.failure = nil; item.restoring = false; item.delivered = false
        item.admissionDeferred = false; item.waiting = nil
        if item.held || item.retrying || item.watching { unwatch(view, &item) }
        interests[view] = item
        if let node = item.view { ensureScrollWatch(for: node) }
        return true
    }
    /// Ask again for a decode ImageIO declined, unless the wait was retired
    /// (a reset, a new source or view under the same id, another wait).
    private func decodeAgain(_ view: UInt32, token: Int) {
        guard var item = interests[view], item.waiting == token else { return }
        item.waiting = nil; interests[view] = item
        reconcile()
    }
    /// A picture whose download failed in a way asking again may mend, its
    /// `error` held (LLP 1011 §4, the same rules as the Linux host's): on
    /// screen it is asked again after the next of `RasterRetry.steps`, never
    /// before its server's `Retry-After`; off screen it waits, its count
    /// from nothing, until it shows. Whether it is still held; false once
    /// its retries are spent, or its server's wait is past what a picture
    /// waits: its `error` goes out.
    private func hold(_ viewID: UInt32, _ item: inout Interest, _ view: NodeView) -> Bool {
        let (failure, after) = backend.retry(item.source)
        guard let failure else {
            // Another view of the URL asked again: this one joins that
            // download, with no retry of its own counted.
            item.held = false; item.failure = nil; item.retryWaiting = nil; item.offscreen = false; item.retrying = true
            interests[viewID] = item; backend.wake()
            return true
        }
        item.failure = failure
        guard let after else { return false }
        // Watched, so leaving the screen or coming back is seen (`scrolled`).
        if !parked.contains(viewID) { watch(viewID, view) }
        defer { interests[viewID] = item }
        guard Self.mayShow(view) else {
            item.retryWaiting = nil; item.retries = 0; item.offscreen = true
            return true
        }
        item.offscreen = false
        if item.retryWaiting != nil { return true }
        let now = DispatchTime.now()
        let wait = after > now ? Double(after.uptimeNanoseconds - now.uptimeNanoseconds) / 1e9 : 0
        guard item.retries < RasterRetry.steps.count else { return false }
        // Further off than a picture waits: no more this showing.
        guard wait <= RasterRetry.most else { return false }
        let delay = max(RasterRetry.steps[item.retries], wait)
        nextWait += 1; item.retryWaiting = nextWait
        let token = nextWait
        view.presenter?.session?.log("image queued: \(failure); asked again in \(Int(delay * 1000)) ms")
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in self?.askAgain(viewID, token: token) }
        return true
    }
    /// A held picture's wait is out: asked again if it is still on screen
    /// (the next pass sees it left otherwise), unless the wait was retired.
    private func askAgain(_ viewID: UInt32, token: Int) {
        guard var item = interests[viewID], item.held, item.retryWaiting == token, let view = item.view else { return }
        item.retryWaiting = nil
        if Self.mayShow(view), backend.reset(item.source) {
            item.retries += 1; item.held = false; item.failure = nil; item.retrying = true
        }
        interests[viewID] = item
        reconcile()
    }
    /// Its retry tracking or its watch for the screen ends: the watch goes,
    /// unless it is parked for real (`park`).
    func unwatch(_ viewID: UInt32, _ item: inout Interest) {
        item.held = false; item.retryWaiting = nil; item.retrying = false; item.watching = false
        if !item.parked { unpark(viewID) }
    }
    private func watch(_ viewID: UInt32, _ view: NodeView) {
        ensureScrollWatch(for: view)
        parked.insert(viewID)
    }
    /// A box on screen that fills it (`RasterRetry.fills`); `anywhere`, one
    /// that would if it were on screen.
    private static func fillsScreen(_ view: NodeView, anywhere: Bool = false) -> Bool {
        #if os(macOS)
        guard let root = view.window?.contentView else { return false }
        #else
        guard let root = view.window else { return false }
        #endif
        return (anywhere || mayShow(view)) && RasterRetry.fills(view.convert(view.bounds, to: root), window: root.bounds)
    }
    private var nextWait = 0
    /// Who asks for a pass. The wake (`RasterBackend.wake`) runs one on its own
    /// main turn; a mount pass runs in a batch's epilogue, over the views that
    /// batch loaded; a direct pass (a retry, a resize, a display change) may run
    /// inside a batch or a layout. The wake and mount passes take a cache hit as
    /// they ask for it; a direct pass leaves it to the wake, as before. A boot
    /// pass (`bootPass`) only takes what is ready.
    enum Pass { case wake, mount, direct, boot }
    func reconcile(_ pass: Pass = .direct) {
        #if DEBUG
        testReconciliations += 1
        #endif
        // A mount pass takes its batch's views even when it then does nothing:
        // left behind, they would keep every later batch from asking for one. A
        // wake runs between batches, never inside one, so views still listed then
        // are a pass that never came (an epilogue not run), and it lets them go.
        let batch = pass == .mount ? mounting : []
        if pass == .wake || pass == .mount { mounting.removeAll() }
        if pass == .wake { destinationCheckQueued = false; packageBatchCheckQueued = false; mainWakeQueued = false }
        guard !destroyed, !paused else { return }
        // Decoded pictures put on their layers: a late frame's `image` (LLP 1144 D2).
        let began = HostPhases.shared.begin(.image)
        defer { HostPhases.shared.end(began) }
        if pass != .boot { admitDeferred() }
        // Every image this turn lands reports its natural size together,
        // after the loop: one layout for them all, not one each.
        var landed: [(view: NodeView, generation: Int, size: CGSize?)] = []
        // A view whose pixels a pass put on it, for its fragment (`publish`).
        var tookFor: Presenter?
        var settled: [(view: NodeView, generation: Int?, failure: String?)] = []
        // Whether this pass gave the core's queue room: a picture taken, a
        // request let go of.
        var progress = false
        defer {
            // A mount pass runs inside the batch's epilogue, a boot pass at the
            // boot's end and a direct pass may run inside a layout: what it
            // landed is reported, and its `load`s sent, on the next turn.
            if pass != .wake {
                if !landed.isEmpty || !settled.isEmpty || tookFor != nil {
                    DispatchQueue.main.async { [weak self, landed, settled, weak tookFor] in self?.publish(landed, settled, presenter: tookFor) }
                }
            } else { publish(landed, settled, presenter: tookFor) }
            // The interests a full queue refused ask again on the next pass.
            // A decode landing wakes one, but the last may already have
            // landed, so a pass that made room wakes one itself.
            if progress && interests.values.contains(where: \.admissionDeferred) { backend.wake() }
            if pass == .mount {
                var needsWake = false
                for viewID in batch {
                    if let item = interests[viewID], let view = item.view, item.activeDecode, !item.noDestination {
                        ensureScrollWatch(for: view); needsWake = true
                    } else if let def = deferred[viewID], let view = def.view {
                        ensureScrollWatch(for: view); needsWake = true
                    }
                }
                if needsWake { backend.wake() }
            }
            syncScrollWatch()
        }
        // Each source's first outcome, its `load` or its `error`.
        func settle(_ item: inout Interest, _ view: NodeView) {
            // Its `load` or `error`: retry tracking ends.
            if item.retrying || item.held || item.watching { unwatch(view.id, &item) }
            if !item.announced { item.announced = true; settled.append((view, item.generation, item.failure)) }
            // A source that fails for good leaves no picture and no natural
            // size, a replaced source's old pixels included (LLP 1145 D5).
            if item.failure != nil, !item.held, !item.shown {
                if view.raster != nil { view.withdrawRaster() }
                landed.append((view, item.generation, nil))
            }
        }
        // The picture the core holds ready for the item's request, on its view:
        // false when there is none to take, the request not ready.
        func take(_ viewID: UInt32, _ item: inout Interest, _ view: NodeView) -> Bool {
            guard let lease = reveal.takeStaged(item.request) ?? NativeRasterLease(exact_raster_take_ready(id, item.request)) else { return false }
            // A restore keeps the decode it restored as the one to restore.
            let restored = item.restoring
            item.delivered = true; item.declines = 0; item.restoring = false
            if item.retrying || item.watching { unwatch(viewID, &item) }
            timings.decoded(viewID) // if no frame saw it ready first (`sampleBlank`)
            if let size = view.acceptRaster(lease, generation: item.generation) {
                view.displayedSource = item.source.name
                displayedPictures[viewID] = pictures.isPackage(item.source.name) ? (item.source.name, { [weak view] in view }) : nil
                if !item.sizeReported { item.sizeReported = true; landed.append((view, item.generation, size)) }
                if !restored, item.requestedPixel > 0 { item.lastLanded = LandedDecode(item) }
                item.shown = true; tookFor = view.presenter
                settle(&item, view)
            }
            timings.delivered(viewID)
            interests[viewID] = item; noteLanded(viewID, item)
            return true
        }
        let rawIds = pass == .mount ? batch.filter { interests[$0] != nil } : Array(interests.keys)
        var orderByView: [UInt32: RasterOrder] = [:]
        let ids: [UInt32]
        if pass == .boot {
            ids = rawIds
        } else {
            var bySource: [UInt64: (RasterSource, RasterOrder)] = [:]
            var ranked: [(id: UInt32, order: RasterOrder)] = []
            var ancestorCache: [ObjectIdentifier: RasterScrollTracker.AncestorOrder] = [:]
            ancestorCache.reserveCapacity(64)
            let orderNow = CFAbsoluteTimeGetCurrent()
            ranked.reserveCapacity(rawIds.count)
            for viewID in rawIds {
                guard let item = interests[viewID], let view = item.view,
                      view.loadGeneration == item.generation, view.presenter?.views[viewID] === view else {
                    ranked.append((viewID, .unplaced))
                    continue
                }
                let order = item.delivered ? item.order : scrollTracker.viewOrder(view, cache: &ancestorCache, now: orderNow)
                if !item.delivered { orderByView[viewID] = order }
                ranked.append((viewID, order))
                if item.activeDecode && !item.noDestination {
                    if pass != .mount { ensureScrollWatch(for: view) }
                    if let existing = bySource[item.source.id] {
                        if order < existing.1 { bySource[item.source.id] = (item.source, order) }
                    } else {
                        bySource[item.source.id] = (item.source, order)
                    }
                }
            }
            if pass == .mount && !bySource.isEmpty {
                for (viewID, item) in interests where orderByView[viewID] == nil && item.activeDecode && !item.noDestination {
                    if let existing = bySource[item.source.id], item.order < existing.1 {
                        bySource[item.source.id] = (item.source, item.order)
                    }
                }
            }
            if !bySource.isEmpty { backend.updateOrders(Array(bySource.values)) }
            ranked.sort { lhs, rhs in
                if lhs.order != rhs.order { return lhs.order < rhs.order }
                return lhs.id < rhs.id
            }
            ids = ranked.map(\.id)
        }
        for viewID in ids {
            guard var item = interests[viewID], let view = item.view,
                  view.loadGeneration == item.generation, view.presenter?.views[viewID] === view else { cancel(viewID); continue }
            adoptWant(viewID, &item, view: view)
            // A boot pass takes a ready picture and leaves everything else as it is.
            if pass == .boot {
                if !item.delivered, item.failure == nil, item.request != 0,
                   exact_raster_status(id, item.request) == 4, take(viewID, &item, view) { progress = true }
                continue
            }
            // LLP 1145 D5: under `display: none` a picture has no box and is not
            // decoded. What it asked for goes; its natural size and its `load`
            // go out from its header; it asks again once it shows, and one that
            // let its picture go off screen (`park`) once it shows on screen.
            if item.activeDecode, !Self.hasDestination(view) {
                killWant(viewID, &item)
                if item.request != 0 {
                    cancelRequest(item.request)
                    item.request = 0; item.demand = nil; item.requestedPixel = 0; item.offeredPixel = 0; progress = true
                }
                item.admissionDeferred = false; item.waiting = nil
                if item.watching { unwatch(viewID, &item) }
                let (metadata, failure) = backend.metadata(item.source)
                // A package's picture fires `load` when drawn, never from a header while hidden (LLP 1145 D5).
                if pictures.isPackage(item.source.name) {
                    if failure == nil, let resolver = item.source.resolver {
                        drop(viewID)
                        pictureWaits[viewID] = PackageWait(view: { [weak view] in view }, generation: item.generation,
                                                           source: item.source.name, resolver: resolver,
                                                           announced: item.announced, sizeReported: item.sizeReported, shown: item.shown,
                                                           parked: item.parked)
                        continue
                    }
                } else if let metadata {
                    if !item.sizeReported { item.sizeReported = true; landed.append((view, item.generation, metadata.naturalSize)) }
                    if !item.noDestination { item.noDestination = true; timings.retired(viewID) }
                    settle(&item, view)
                    interests[viewID] = item; continue
                }
                if failure == nil { interests[viewID] = item; continue }
            }
            if item.noDestination, Self.hasDestination(view) {
                item.noDestination = false; interests[viewID] = item; timings.asked(viewID); timings.admitted(viewID)
            }
            // A delivered view keeps the order it was planned at. A view
            // `release` let go of earlier in this pass was ranked by that
            // order; it is judged where it is now.
            let order = item.delivered ? item.order : orderByView[viewID] ?? viewOrder(view)
            if item.order != order {
                item.order = order
                interests[viewID] = item
            }
            if item.parked {
                guard order.onScreen else { continue }
                item.parked = false; interests[viewID] = item; unpark(viewID)
            }
            if item.held {
                if hold(viewID, &item, view) { continue }
                item.held = false; unpark(viewID); settle(&item, view); interests[viewID] = item
                view.presenter?.session?.log("image deferred: \(item.failure ?? "")"); continue
            }
            // A retry under way whose picture left the screen: the count starts over.
            if item.retrying, !order.onScreen { item.retries = 0; interests[viewID] = item }
            if !item.activeDecode || item.waiting != nil { continue }
            if order.urgent { backend.urge(item.source) }
            // A first download that could fill the screen, off screen: a scroll may bring it on.
            else if !item.watching, item.request == 0, !order.onScreen, Self.fillsScreen(view, anywhere: true),
                    RasterInput.remote(item.source.name) != nil, backend.metadata(item.source).0 == nil,
                    backend.metadata(item.source).1 == nil {
                item.watching = true; watch(viewID, view); interests[viewID] = item
            }
            if item.request != 0 {
                let state = exact_raster_status(id, item.request)
                if state == 4 || reveal.hasStaged(item.request), take(viewID, &item, view) {
                    progress = true
                } else if state == 115, item.declines < Self.declineDelays.count,
                          let decode = item.decode, backend.declined(item.source, decode) {
                    // Cancelled now, so the core forgets the failed decode once
                    // every view of it has let go, and the next request decodes.
                    let delay = Self.declineDelays[item.declines]
                    cancelRequest(item.request); item.request = 0; item.demand = nil; item.requestedPixel = 0; progress = true
                    nextWait += 1
                    item.declines += 1; item.waiting = nextWait; interests[viewID] = item
                    view.presenter?.session?.log("image queued: ImageIO declined a decode; again in \(Int(delay * 1000)) ms")
                    let token = nextWait
                    DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
                        self?.decodeAgain(viewID, token: token)
                    }
                    continue
                } else if state >= 100 {
                    item.failure = Self.refusal(UInt64(state - 100)); item.restoring = false; settle(&item, view)
                    // A failed decode is let go of, its error kept: held, it
                    // is the core's answer to the next view that asks for it.
                    if state == 115 { cancelRequest(item.request); item.request = 0; item.demand = nil; progress = true }
                    interests[viewID] = item
                    view.presenter?.session?.log("image deferred: \(item.failure!)")
                } else if state == 1 {
                    reprioritizeQueued(viewID, &item, order: order)
                }
                if state != 2 { continue }
                reprioritizeQueued(viewID, &item, order: order)
                if order.onScreen { watchHolderScrolls() }
                // Waiting on the budget. The decodes in flight hold
                // reservations `available` does not count: once they land
                // it may fit, at the size it asked for.
                let plan = backend.metadata(item.source).0.flatMap {
                    try? RasterDecodePlan(metadata: $0, maxPixel: item.requestedPixel, variant: item.variant, aspect: Self.svgAspect(view, $0))
                }
                if let plan, plan.peakBytes <= available() { continue }
                // The pictures views hold leave it no room. Off screen it
                // holds no place in the queue and takes no lower resolution:
                // it asks again on screen. On screen, the pictures held off
                // screen make room, and the core retries it as they go.
                if !order.onScreen { park(viewID, &item, view); progress = true; continue }
                // One that asked for less than its box's size or depth makes
                // room for them and is planned again in the room made.
                let reduced = isReduced(item, view: view)
                let target = reduced ? backend.metadata(item.source).0.flatMap {
                    RasterDecodePlan.fit($0, pixel: item.offeredPixel, available: Int(budget), hdr: Self.wantsHDR(view, $0), aspect: Self.svgAspect(view, $0))
                } : plan
                if let target, release(target.peakBytes - available()) > 0 {
                    progress = true
                    guard reduced else { continue }
                    item.requestedPixel = 0
                } else if item.requestedPixel <= 1 { continue }
                // Planned again: in the room made, or, with nothing off screen
                // to let go of, against the room left. A worker's changed-budget
                // notice or a look for room (`lookForRoom`) brought it here.
                cancelRequest(item.request); item.request = 0; item.demand = nil; progress = true
                interests[viewID] = item
            }
            // Worker still owns this view's header → decode handoff (either
            // inspecting or inside `askWants`); do not submit a duplicate request.
            if let existing = item.want {
                existing.update(Self.snapshot(view, generation: item.generation, order: order))
                continue
            }
            var (metadata, failure) = backend.metadata(item.source)
            if metadata == nil, failure == nil {
                if let want = makeWant(view, generation: item.generation, order: order) {
                    if backend.want(item.source, want) {
                        item.want = want; liveWants.insert(viewID); interests[viewID] = item
                        continue
                    }
                    (metadata, failure) = backend.metadata(item.source)
                }
            }
            if let failure {
                item.failure = failure
                // Asking again may mend it: its `error` waits (`hold`).
                if !item.announced, backend.retry(item.source).after != nil {
                    item.held = true; item.retrying = false
                    if hold(viewID, &item, view) { continue }
                    item.held = false
                }
                if item.retrying { item.retrying = false }
                unpark(viewID)
                settle(&item, view); interests[viewID] = item
                view.presenter?.session?.log("image deferred: \(failure)"); continue
            }
            guard let metadata else { continue }
            if item.watching { unwatch(viewID, &item); interests[viewID] = item }
            // Restoring, it asks for the decode its failed replacement left
            // on it, HDR only if that one was; its box's size stays what it
            // was offered, which `resized` compares a new box with.
            let boxPixel = requestedPixel(view, metadata)
            let restore = item.restoring ? item.lastLanded : nil
            let offered = restore?.pixel ?? boxPixel
            var pixel = item.requestedPixel > 0 ? min(offered, item.requestedPixel) : offered
            var available = available()
            let hdr = Self.wantsHDR(view, metadata) && (restore.map { $0.variant == RasterVariant.hdr } ?? true)
            let aspect = restore.map(\.aspect) ?? Self.svgAspect(view, metadata)
            var plan = RasterDecodePlan.fit(metadata, pixel: pixel, available: available, hdr: hdr, aspect: aspect)
            // The pictures views hold leave it no room at its size and depth
            // (LLP 1100 D7): off screen it waits for its turn on screen; on
            // screen the pictures held off screen make room, and it is
            // planned again.
            if let need = RasterDecodePlan.fit(metadata, pixel: pixel, available: Int(budget), hdr: hdr, aspect: aspect)?.peakBytes,
               need > available {
                guard order.onScreen else { park(viewID, &item, view); continue }
                if release(need - available) > 0 {
                    available = self.available(); plan = RasterDecodePlan.fit(metadata, pixel: pixel, available: available, hdr: hdr, aspect: aspect)
                }
            }
            if plan == nil || plan!.peakBytes > available {
                if let fitted = RasterDecodePlan.fitWithinBudget(metadata, upTo: pixel, available: available, hdr: hdr, aspect: aspect) {
                    pixel = fitted.pixel; plan = fitted.plan
                } else {
                    plan = nil
                }
            }
            guard var plan else {
                item.failure = "decode plan too large"; item.restoring = false; settle(&item, view); interests[viewID] = item; continue
            }
            if pixel < offered, item.offeredPixel != boxPixel || item.requestedPixel != pixel {
                view.presenter?.session?.log("image resolution reduced for budget: \(offered) to \(pixel) pixels on the longest side")
            }
            let decodeKey = RasterDecodeKey(width: plan.width, height: plan.height, variant: plan.variant)
            if metadata.svg {
                plan.scale = Double(Self.displayScale(view))
                backend.noteScale(item.source, decodeKey, plan.scale)
            }
            item.aspect = aspect.map { [$0.0, $0.1] } ?? []
            var demand = ExactRasterDemand()
            demand.view = UInt64(viewID); demand.view_generation = UInt64(item.generation)
            demand.source = item.source.id; demand.generation = item.source.id
            demand.width = UInt32(plan.width); demand.height = UInt32(plan.height)
            demand.priority = order.priority
            demand.rank = order.rank
            demand.natural_width = UInt32(metadata.naturalSize.width); demand.natural_height = UInt32(metadata.naturalSize.height)
            demand.encoded_bytes = UInt64(metadata.encodedBytes); demand.header_bytes = UInt64(metadata.headerBytes)
            demand.stride = UInt64(plan.stride); demand.scratch_bytes = UInt64(plan.scratchBytes)
            demand.variant = plan.variant
            let submitted = submitDemand(demand)
            item.request = submitted.request
            item.demand = item.request != 0 ? demand : nil
            if item.request != 0 { timings.requested(viewID) }
            item.requestedPixel = pixel; item.offeredPixel = boxPixel
            item.variant = plan.variant
            item.decode = decodeKey
            if item.request == 0 {
                let refusal = submitted.refusal ?? exact_raster_stats(id).last_refusal
                if Self.transientRequestRefusal(refusal) {
                    if !item.admissionDeferred { view.presenter?.session?.log("image queued: raster request admission") }
                    item.admissionDeferred = true
                } else {
                    item.failure = Self.refusal(refusal); item.restoring = false; settle(&item, view)
                    view.presenter?.session?.log("image deferred: \(item.failure!)")
                }
            } else {
                item.admissionDeferred = false
            }
            interests[viewID] = item
            // A cache hit has no worker completion to wake delivery: the wake and
            // mount passes take it now. A direct pass, which may run inside a batch
            // or a layout, and any other settled state (a refusal) leave it to the
            // next wake, as a worker's completion would.
            guard item.request != 0 else { continue }
            let state = exact_raster_status(id, item.request)
            if state == 4, pass != .direct, take(viewID, &item, view) { progress = true } else if state >= 4 { backend.wake() }
            else if state == 2, order.onScreen { watchHolderScrolls() }
        }
        // Room for a picture reduced for want of it: pictures left the screen,
        // one landed, or the bytes views hold changed (RasterRoom.swift).
        if pass != .boot, backend.takeRoomChanged() || room.mayRegrow { regrow() }
    }
    func unpark(_ viewID: UInt32) {
        guard parked.remove(viewID) != nil else { return }
        syncScrollWatch()
    }
    private var hasActiveLoads: Bool {
        !deferred.isEmpty || interests.values.contains { $0.activeDecode && !$0.noDestination }
    }
    func submitDemand(_ demand: ExactRasterDemand) -> (request: UInt64, refusal: UInt64?) {
        #if DEBUG
        if let submitted = testRequest?(demand) { return submitted }
        #endif
        return (exact_raster_request(id, demand), nil)
    }
    /// Update a queued or budget-waiting `exact-raster` request in place when
    /// its priority or rank changes meaningfully.
    private func reprioritizeQueued(_ viewID: UInt32, _ item: inout Interest, order: RasterOrder) {
        guard item.request != 0, var demand = item.demand else { return }
        let state = exact_raster_status(id, item.request)
        guard state == 1 || state == 2 else { return }
        guard demand.priority != order.priority || RasterOrder.rankChanged(demand.rank, order.rank) else { return }
        demand.priority = order.priority
        demand.rank = order.rank
        let submitted = submitDemand(demand)
        if submitted.request != 0 {
            item.request = submitted.request
            item.demand = demand
            interests[viewID] = item
        }
    }
    /// Recompute the best viewport order for `source` across remaining active views.
    func syncSourceOrder(_ source: RasterSource) {
        var best: RasterOrder?
        var ancestorCache: [ObjectIdentifier: RasterScrollTracker.AncestorOrder] = [:]
        let now = CFAbsoluteTimeGetCurrent()
        for item in interests.values where item.source === source && item.activeDecode && !item.noDestination {
            guard let view = item.view else { continue }
            let order = scrollTracker.viewOrder(view, cache: &ancestorCache, now: now)
            best = best.map { min($0, order) } ?? order
        }
        if let best { backend.updateOrders([(source, best)]) }
    }
    /// Re-rank pending sources, active downloads, and queued decodes after a scroll.
    private func reprioritizePending() {
        var bySource: [UInt64: (RasterSource, RasterOrder)] = [:]
        var ranked: [(UInt32, RasterOrder)] = []
        var ancestorCache: [ObjectIdentifier: RasterScrollTracker.AncestorOrder] = [:]
        let now = CFAbsoluteTimeGetCurrent()
        for viewID in Array(interests.keys) {
            guard var item = interests[viewID], let view = item.view,
                  view.loadGeneration == item.generation, view.presenter?.views[viewID] === view else { continue }
            guard item.activeDecode && !item.noDestination else { continue }
            adoptWant(viewID, &item, view: view)
            let order = scrollTracker.viewOrder(view, cache: &ancestorCache, now: now)
            if item.order != order {
                item.order = order
                interests[viewID] = item
            }
            if bySource[item.source.id].map({ order < $0.1 }) ?? true { bySource[item.source.id] = (item.source, order) }
            ranked.append((viewID, order))
        }
        // Give the backend each source's order before a re-ranked demand reaches the core: the first show counts by it (LLP 1011 §4)
        if !bySource.isEmpty { backend.updateOrders(Array(bySource.values)) }
        for (viewID, order) in ranked {
            guard var item = interests[viewID] else { continue }
            if let want = item.want { want.updateOrder(order) } else { reprioritizeQueued(viewID, &item, order: order) }
        }
    }
    private func scrollMoved(_ scroller: RasterScrollTracker.Scroller?) {
        if let scroller, scroller.window != nil {
            var root: RasterScrollTracker.PlatformView = scroller
            while let parent = root.superview { root = parent }
            _ = scrollTracker.travel(for: scroller, in: root)
        }
        visibilityChanged()
    }
    /// A scroll container moved, or the bar marked a picture it draws
    /// (`NodeView.drawnByBar`): re-rank pending loads/downloads/decodes, wake
    /// if a parked or watched view may show now, and look for room
    /// (`picturesMoved`).
    func visibilityChanged() {
        if !destroyed && !paused && hasActiveLoads { reprioritizePending() }
        picturesMoved()
        guard !parked.isEmpty else { return }
        // A held picture may have left the screen or come back (`hold`).
        if parked.contains(where: { interests[$0].map { $0.held || $0.retrying || $0.watching } == true }) { backend.wake(); return }
        for viewID in parked where interests[viewID]?.view.map(Self.mayShow) == true { backend.wake(); return }
    }
    func ensureScrollWatch(for view: NodeView) {
        #if os(macOS)
        if scrollObserver == nil { watchScrolls() }
        #else
        watchScrolls(above: view)
        #endif
    }
    private func syncScrollWatch() {
        if parked.isEmpty && !hasActiveLoads && room.reduced.isEmpty { stopWatchingScrolls() }
    }
    #if os(macOS)
    /// Every clip view that posts its bounds (the viewport's, a node's
    /// scroller's), while a view is parked or loading; none otherwise.
    private func watchScrolls() {
        scrollObserver = NotificationCenter.default.addObserver(forName: NSView.boundsDidChangeNotification, object: nil, queue: .main) { [weak self] note in
            self?.scrollMoved(note.object as? NSClipView)
        }
    }
    private func stopWatchingScrolls() {
        if let scrollObserver { NotificationCenter.default.removeObserver(scrollObserver) }
        scrollObserver = nil
        room.watchingHolders = false
        scrollTracker.prune()
    }
    #else
    /// Each scroll view above a parked or loading view (the viewport, a node's,
    /// a grouped list's), while one is parked or loading; none otherwise.
    private func watchScrolls(above view: NodeView) {
        var pruned = false
        var ancestor = view.superview
        while let current = ancestor {
            if let scroller = current as? UIScrollView, scrollWatches[ObjectIdentifier(scroller)] == nil {
                if !pruned {
                    pruned = true
                    if scrollWatches.values.contains(where: { $0.scroller == nil }) {
                        scrollWatches = scrollWatches.filter { $0.value.scroller != nil }
                    }
                }
                let id = ObjectIdentifier(scroller)
                scrollWatches[id] = ScrollWatch(scroller, scroller.observe(\.contentOffset) { [weak self, weak scroller] _, _ in
                    guard let self, let scroller, let watch = self.scrollWatches[id] else { return }
                    let offset = scroller.contentOffset
                    guard offset != watch.lastOffset else { return }
                    watch.lastOffset = offset
                    self.scrollMoved(scroller)
                })
            }
            ancestor = current.superview
        }
    }
    private func stopWatchingScrolls() {
        scrollWatches.removeAll()
        room.watchingHolders = false
        scrollTracker.prune()
    }
    #endif
    static func wantsHDR(_ view: NodeView, _ metadata: RasterMetadata) -> Bool {
        metadata.hdr && DisplayRange.showsHDR(view, limit: view.style["dynamic_range_limit"]?.string)
    }
    /// The metadata and source caps are an admission queue, not a refusal.
    /// Admitted in viewport order, with equal-rank ties broken round-robin
    /// from after the last admitted view.
    private func admitDeferred() {
        // A package's picture whose view now shows and is laid out is asked for (LLP 1145 D5).
        for (viewID, wait) in pictureWaits {
            guard let view = wait.view(), view.loadGeneration == wait.generation, view.presenter?.views[viewID] === view else {
                pictureWaits[viewID] = nil; continue
            }
            if Self.packageReady(view) {
                pictureWaits[viewID] = nil
                load(view, source: wait.source, resolver: wait.resolver, countPicture: false,
                     announced: wait.announced, sizeReported: wait.sizeReported, shown: wait.shown, parked: wait.parked)
            }
        }
        guard !deferred.isEmpty else { return }
        var candidates: [(viewID: UInt32, order: RasterOrder)] = []
        candidates.reserveCapacity(deferred.count)
        var ancestorCache: [ObjectIdentifier: RasterScrollTracker.AncestorOrder] = [:]
        let now = CFAbsoluteTimeGetCurrent()
        for viewID in deferred.keys {
            guard let item = deferred[viewID], let view = item.view,
                  view.loadGeneration == item.generation, item.resolver != nil else {
                deferred.removeValue(forKey: viewID); continue
            }
            candidates.append((viewID, scrollTracker.viewOrder(view, cache: &ancestorCache, now: now)))
        }
        candidates.sort { lhs, rhs in
            if lhs.order != rhs.order { return lhs.order < rhs.order }
            let lhsWrapped = lhs.viewID <= deferredCursor
            let rhsWrapped = rhs.viewID <= deferredCursor
            if lhsWrapped != rhsWrapped { return !lhsWrapped }
            return lhs.viewID < rhs.viewID
        }
        for (viewID, order) in candidates {
            guard let item = deferred[viewID], let view = item.view,
                  view.loadGeneration == item.generation, let resolver = item.resolver else {
                deferred.removeValue(forKey: viewID); continue
            }
            if pictures.isPackage(item.source) {
                if let session = view.presenter?.session, let refusal = pictures.admit(item.source, session: session, count: false) {
                    deferred.removeValue(forKey: viewID)
                    refusePackage(view, generation: item.generation, source: item.source, resolver: resolver,
                                  reason: refusal, counted: true, announced: item.announced, parked: item.parked)
                    continue
                }
                if !Self.packageReady(view) {
                    deferred.removeValue(forKey: viewID)
                    pictureWaits[viewID] = PackageWait(view: { [weak view] in view }, generation: item.generation,
                                                       source: item.source, resolver: resolver,
                                                       announced: item.announced, sizeReported: item.sizeReported, shown: item.shown,
                                                       parked: item.parked)
                    continue
                }
            }
            let want = item.parked ? nil : makeWant(view, generation: item.generation, order: order)
            switch backend.acquire(item.source, resolver: resolver, order: order, want: want) {
            case .source(let source, let registered):
                deferred.removeValue(forKey: viewID)
                var interest = Interest(view: view, generation: item.generation, source: source, order: order,
                                        announced: item.announced, parked: item.parked, sizeReported: item.sizeReported, shown: item.shown)
                if item.parked { parked.insert(viewID) }
                if registered { interest.want = want; liveWants.insert(viewID) }
                interests[viewID] = interest
                timings.admitted(viewID)
                deferredCursor = viewID
            case .busy:
                continue
            case .refused:
                deferred.removeValue(forKey: viewID)
                view.presenter?.session?.log("image deferred: invalid raster source or stopped loader")
                if !item.shown { withdraw(view) }
                if !item.announced { announce([(view, item.generation, "invalid raster source")]) }
            }
        }
        backend.setHasDeferred(!deferred.isEmpty)
    }
    /// What a decode can have without lowering its resolution: the budget
    /// less the pixels views hold (pinned). Cold pixels are evicted before a
    /// decode waits (LLP 1010 §6.3). Pixels let go of (retiring) leave memory
    /// once the layers that showed them let go, after the turn. A
    /// reservation is a decode in flight, released as it lands. The core
    /// queues a request until they make room.
    func available() -> Int { Int(budget - min(budget, exact_raster_stats(id).pinned_bytes)) }
    /// HTML `<img>`'s `load`, or its `error` with the reason (LLP 1011 §4),
    /// to a node that hears it: on the next main turn, after the batch that
    /// set the source, and only while the view still shows that load
    /// (`generation`; nil for a source refused before it had one). It waits
    /// as the sizes reported before it do (`whenIdle`), so they are in the
    /// kernel when it is sent: a `load`'s `ImageLoadEvent` (LLP 1011 §2).
    /// The natural sizes a pass landed, then each source's first `load` or `error`.
    func publish(_ landed: [(view: NodeView, generation: Int, size: CGSize?)], _ settled: [(view: NodeView, generation: Int?, failure: String?)],
                         presenter delivered: Presenter? = nil) {
        report(landed); announce(settled)
        // (Pixels that land with no size or event to report still end a fragment's wait.)
        let presenter = landed.lazy.compactMap { $0.view.presenter }.first ?? settled.lazy.compactMap { $0.view.presenter }.first ?? delivered
        presenter?.flushFragment()
    }
    func announce(_ events: [(view: NodeView, generation: Int?, failure: String?)]) {
        #if DEBUG
        testAnnounced = Array((testAnnounced + events.map { ($0.view.id, $0.failure) }).suffix(64))
        #endif
        for (view, generation, failure) in events {
            DispatchQueue.main.async { [weak self, weak view] in
                view?.presenter?.session?.whenIdle(bound: true) { [weak self, weak view] in
                    guard let view, generation.map({ $0 == view.loadGeneration }) ?? true,
                          let session = view.presenter?.session, view.presenter?.views[view.id] === view else { return }
                    #if DEBUG
                    if let self { self.testDelivered = Array((self.testDelivered + [(view.id, failure)]).suffix(64)) }
                    #endif
                    guard view.handlers.contains(failure == nil ? "load" : "error") else { return }
                    session.apply(failure.map { session.runtime.media(view.id, event: "error", payload: $0, now: session.now()) }
                                  ?? session.runtime.load(view.id, now: session.now()))
                }
            }
        }
    }
    private func report(_ landed: [(view: NodeView, generation: Int, size: CGSize?)]) {
        // The first still shown: a view gone by a deferred report has no presenter.
        guard let presenter = landed.lazy.compactMap({ $0.view.presenter }).first else { return }
        let sizes = landed.compactMap { item -> (UInt32, CGSize?)? in
            guard item.view.loadGeneration == item.generation, presenter.views[item.view.id] === item.view else { return nil }
            #if os(iOS) || os(tvOS)
            return (item.view.buttonRasterView ?? item.view.id, item.size)
            #else
            return (item.view.id, item.size)
            #endif
        }
        if !sizes.isEmpty { presenter.onIntrinsic?(sizes) }
    }
    func setPaused(_ paused: Bool) {
        guard self.paused != paused, !destroyed else { return }
        // Paused, every request goes, and with them the pictures staged for them.
        if paused { reveal.stagedReady.removeAll() }; self.paused = paused
        for key in interests.keys {
            if var item = interests[key] {
                killWant(key, &item)
                item.request = 0; item.demand = nil; item.failure = nil; item.restoring = false; item.delivered = false
                item.admissionDeferred = false; item.waiting = nil
                // Paused, a picture is off screen: its count starts over.
                if item.held || item.retrying || item.watching { unwatch(key, &item) }
                item.retries = 0; interests[key] = item
            }
        }
        backend.setPaused(paused)
        exact_raster_session_control(id, paused ? 1 : 2)
        if !paused { reconcile() }
    }
    func reset() {
        for key in interests.keys { if var item = interests[key] { killWant(key, &item) } }
        room = RasterRoom()
        interests.removeAll(); deferred.removeAll(); refused.removeAll(); refusedPictures.removeAll(); pictureWaits.removeAll(); displayedPictures.removeAll(); liveWants.removeAll(); destinationCheckQueued = false; packageBatchCheckQueued = false; mainWakeQueued = false; deferredCursor = 0
        parked.removeAll(); mounting.removeAll(); reveal.reset(); stopWatchingScrolls(); scrollTracker.reset(); timings.reset()
        #if DEBUG
        testAnnounced.removeAll(); testDelivered.removeAll()
        #endif
        backend.reset(stop: false); exact_raster_session_control(id, 0)
    }
    func shutdown() {
        guard !destroyed else { return }; destroyed = true
        pressure?.cancel(); pressure = nil
        for key in interests.keys { if var item = interests[key] { killWant(key, &item) } }
        room = RasterRoom()
        interests.removeAll(); deferred.removeAll(); parked.removeAll(); reveal.reset(); pictureWaits.removeAll(); displayedPictures.removeAll(); liveWants.removeAll(); destinationCheckQueued = false; packageBatchCheckQueued = false; mainWakeQueued = false; stopWatchingScrolls(); scrollTracker.reset(); timings.reset()
        backend.reset(stop: true); exact_raster_session_control(id, 3)
    }
    var encodedHTTPCache: Any { RasterInput.httpCacheUsage }
    static func refusal(_ code: UInt64) -> String {
        let names = ["none", "overflow", "invalid dimensions", "encoded limit", "header limit", "source pixels",
            "too large", "budget", "queue full", "subscriber limit", "conflicting metadata", "paused", "shutdown",
            "stale", "actual exceeds reservation", "decode failed"]
        return code < names.count ? names[Int(code)] : "unknown refusal"
    }
    /// A full request queue is temporary: every decode that lands or fails
    /// wakes reconciliation, which asks again, and a pass that makes room
    /// wakes one itself. Any other refusal stands.
    static func transientRequestRefusal(_ code: UInt64) -> Bool { code == 8 }
}
