import Foundation
import CoreGraphics
import QuartzCore
import ExactKit
import CExact

struct RasterSourceKey: Hashable {
    let name: String
    let resolver: ObjectIdentifier
}
/// One decode of a source: the core's entry, less the source.
struct RasterDecodeKey: Hashable {
    let width: Int, height: Int, variant: UInt32
}

/// Immutable view decode parameters captured on the main thread so a worker
/// can plan and submit `exact_raster_request` right after reading metadata
/// without touching UIKit/AppKit off main (LLP 1178 D3).
struct RasterWantSnapshot: Equatable, Sendable {
    let viewID: UInt32
    let generation: Int
    let boundsSize: CGSize
    /// Not under `display: none`: a picture there is not decoded (LLP 1145 D5).
    let hasDestination: Bool
    let displayScale: CGFloat
    let objectFit: String
    let imageRendering: String?
    let isButtonRaster: Bool
    var mayShow: Bool
    var rank: UInt32
    let allowsHDR: Bool

    /// Whether decode geometry or variant inputs differ from `other` (ignoring scroll rank jitter).
    func planDiffers(from other: RasterWantSnapshot) -> Bool {
        boundsSize != other.boundsSize
            || hasDestination != other.hasDestination
            || displayScale != other.displayScale
            || objectFit != other.objectFit
            || imageRendering != other.imageRendering
            || isButtonRaster != other.isButtonRaster
            || mayShow != other.mayShow
            || allowsHDR != other.allowsHDR
    }

    /// For an SVG under `object-fit: fill` (CSS's initial value), the box's
    /// pixel size, which is the concrete object size the picture is drawn at
    /// (LLP 1011.001 D1); nil for a bitmap or another fit.
    func svgAspect(metadata: RasterMetadata) -> (Int, Int)? {
        let box = isButtonRaster ? metadata.naturalSize : boundsSize
        guard metadata.svg, objectFit == "fill", box.width > 0, box.height > 0 else { return nil }
        return (max(1, Int((box.width * displayScale).rounded())), max(1, Int((box.height * displayScale).rounded())))
    }

    /// The decoded image's longest side: enough device pixels for the box at
    /// its object-fit (`cover` and `fill` scale the image until both axes fill
    /// the box, so the longer one overflows it), as a browser decodes for the
    /// size it paints. Before the metadata, the box's longest side.
    func requestedPixel(metadata: RasterMetadata?) -> Int {
        if let rendering = imageRendering, rendering != "auto", let metadata, !metadata.svg {
            return max(metadata.sourceWidth, metadata.sourceHeight)
        }
        if isButtonRaster, let natural = metadata?.naturalSize {
            return max(64, min(4096, Int(ceil(max(natural.width, natural.height) * displayScale))))
        }
        var longest = max(boundsSize.width, boundsSize.height)
        if let natural = metadata?.naturalSize, natural.width > 0, natural.height > 0,
           boundsSize.width > 0, boundsSize.height > 0 {
            let x = boundsSize.width / natural.width, y = boundsSize.height / natural.height
            let factor: CGFloat
            switch objectFit {
            case "contain": factor = min(x, y)
            case "scale-down": factor = min(1, min(x, y))
            case "none": factor = 1
            default: factor = max(x, y)
            }
            longest = max(natural.width, natural.height) * factor
        }
        return max(64, min(4096, Int(ceil(longest * displayScale))))
    }
}

struct RasterWantOutcome: Sendable {
    let request: UInt64
    let demand: ExactRasterDemand
    let requestedPixel: Int
    let offeredPixel: Int
    let variant: UInt32
    let decode: RasterDecodeKey
    let aspect: [Int]
    let requestedAt: Double
}

enum RasterWantPoll: Sendable {
    case pending
    case completed(RasterWantOutcome)
    case deferred
}

/// What a view will ask for once its source's header is read, while alive
/// (LLP 1178 D3). Strict leaf lock: never acquires `RasterBackend.lock` or
/// calls into `exact_raster_*` while held.
final class RasterWant: @unchecked Sendable {
    enum Finish { case accepted, acceptedRefresh, stale, dropped }
    private enum State {
        case pending(RasterWantSnapshot)
        case submitting(RasterWantSnapshot, stale: Bool, orderChanged: Bool)
        case completed(RasterWantOutcome)
        case deferred
        case killed
    }
    private let lock = NSLock()
    let viewID: UInt32
    let generation: Int
    private var state: State

    init(_ snapshot: RasterWantSnapshot) {
        viewID = snapshot.viewID
        generation = snapshot.generation
        state = .pending(snapshot)
    }

    var isAlive: Bool {
        lock.lock(); defer { lock.unlock() }
        if case .killed = state { return false }
        return true
    }

    func update(_ snapshot: RasterWantSnapshot) {
        lock.lock(); defer { lock.unlock() }
        switch state {
        case .pending:
            state = .pending(snapshot)
        case .submitting(let original, let stale, let orderChanged):
            let nextStale = stale || snapshot.planDiffers(from: original)
            let nextOrderChanged = orderChanged
                || original.mayShow != snapshot.mayShow
                || RasterOrder.rankChanged(original.rank, snapshot.rank)
            if nextStale != stale || nextOrderChanged != orderChanged {
                state = .submitting(original, stale: nextStale, orderChanged: nextOrderChanged)
            }
        case .completed, .deferred, .killed:
            break
        }
    }

    /// Update viewport priority and rank while waiting on a header without
    /// cancelling an in-flight worker submission.
    func updateOrder(_ order: RasterOrder) {
        lock.lock(); defer { lock.unlock() }
        switch state {
        case .pending(var snapshot):
            snapshot.mayShow = order.onScreen
            snapshot.rank = order.rank
            state = .pending(snapshot)
        case .submitting(let original, let stale, let orderChanged):
            if !orderChanged,
               original.mayShow != order.onScreen || RasterOrder.rankChanged(original.rank, order.rank) {
                state = .submitting(original, stale: stale, orderChanged: true)
            }
        case .completed, .deferred, .killed:
            break
        }
    }

    @discardableResult func kill() -> UInt64 {
        lock.lock()
        let request: UInt64
        if case .completed(let outcome) = state { request = outcome.request } else { request = 0 }
        state = .killed
        lock.unlock()
        return request
    }

    func beginSubmit() -> RasterWantSnapshot? {
        lock.lock(); defer { lock.unlock() }
        guard case .pending(let snapshot) = state else { return nil }
        state = .submitting(snapshot, stale: false, orderChanged: false)
        return snapshot
    }

    func finishSubmit(_ outcome: RasterWantOutcome?) -> Finish {
        lock.lock(); defer { lock.unlock() }
        guard case .submitting(_, let stale, let orderChanged) = state else { return .dropped }
        if stale { state = .deferred; return .stale }
        if let outcome {
            state = .completed(outcome)
            return orderChanged ? .acceptedRefresh : .accepted
        }
        state = .deferred
        return .dropped
    }

    enum SubmitOutcome {
        case accepted(UInt64), acceptedRefresh(UInt64), stale, killed, refused
    }

    /// Atomically checks liveness and invokes `submit` under `lock` so a
    /// concurrent `kill()` on main either retires the handoff before queue
    /// admission (`killed`, `submit` not called) or observes the submitted
    /// request ID and cancels it.
    func submitIfAlive(_ submit: () -> RasterWantOutcome?) -> SubmitOutcome {
        lock.lock(); defer { lock.unlock() }
        guard case .submitting(_, let stale, let orderChanged) = state else { return .killed }
        if stale { state = .deferred; return .stale }
        guard let outcome = submit() else {
            state = .deferred
            return .refused
        }
        state = .completed(outcome)
        return orderChanged ? .acceptedRefresh(outcome.request) : .accepted(outcome.request)
    }

    func deferToMain() {
        lock.lock(); defer { lock.unlock() }
        if case .pending = state { state = .deferred }
    }

    func poll() -> RasterWantPoll {
        lock.lock(); defer { lock.unlock() }
        switch state {
        case .pending, .submitting:
            return .pending
        case .completed(let outcome):
            state = .deferred
            return .completed(outcome)
        case .deferred, .killed:
            return .deferred
        }
    }

    func peekSubmitted() -> (request: UInt64, requestedAt: Double)? {
        lock.lock(); defer { lock.unlock() }
        guard case .completed(let outcome) = state else { return nil }
        return (outcome.request, outcome.requestedAt)
    }
}

final class RasterSource: RasterSourceOwner, @unchecked Sendable {
    let id: UInt64
    let key: RasterSourceKey
    /// File stamp captured at acquire time for `app:/` paths so overwrites or
    /// removals invalidate live and cold raster cache entries (#2960).
    let appStamp: AppFileStamp?
    var name: String { key.name }
    weak var resolver: AssetResolver?
    // Mutable preparation facts are accessed only under the backend lock.
    var users = 0
    var inspecting = false
    var metadata: RasterMetadata?
    var input: RasterInput?
    /// A remote source's downloaded body, or why not, for a worker to read
    /// the header of (`RasterBackend.inspectOne`).
    var fetched: Result<RasterInput, Error>?
    /// Views waiting for this source's header so the worker can submit their
    /// decode requests directly from `inspectOne` (LLP 1178 D3).
    var wants: [RasterWant] = []
    var cancellation = RasterCancellation()
    var failure: String?
    /// Its download failed in a way asking again may mend: not before this
    /// (its server's `Retry-After`, or the failure's time) (`RasterRetry`).
    var transient: DispatchTime?
    /// Best active viewport order across live views referencing this source.
    var order: RasterOrder = .unplaced
    /// The decodes whose last attempt failed in ImageIO or Core Graphics over
    /// bytes whose size it read (`RasterFailure.decode`): a busy system does
    /// that, so their views ask again before the `error`
    /// (`RasterLoader.declineDelays`). One per decode, as two views can ask
    /// for two sizes and one can land while the other is declined.
    var declined: Set<RasterDecodeKey> = []
    /// An SVG's device pixels per CSS pixel by decode, which the core's work
    /// does not carry (LLP 1011.001 D3): the worker draws the scene at the
    /// plan's size over this. Under the backend lock.
    var svgScales: [RasterDecodeKey: Double] = [:]
    init(id: UInt64, name: String, resolver: AssetResolver, appStamp: AppFileStamp? = nil) {
        self.id = id; self.appStamp = appStamp
        key = RasterSourceKey(name: name, resolver: ObjectIdentifier(resolver)); self.resolver = resolver
    }
}
/// What admission answered: a source (and whether its pending `Want` was
/// registered while metadata was unread), a cap that frees as inspections and
/// views finish (the caller waits), or a refusal no retry changes.
enum RasterAcquire {
    case source(RasterSource, wantRegistered: Bool)
    case busy
    case refused
}
final class WeakRasterSource {
    weak var value: RasterSource?
    init(_ value: RasterSource) { self.value = value }
}

/// The backend holds bounded metadata/descriptors only. A worker obtains its
/// own bytes after admission. Sources never retain a resolver or encoded blob.
final class RasterBackend: @unchecked Sendable {
    let id: UInt64
    let lock = NSLock()
    weak var loader: RasterLoader?
    var sources: [UInt64: WeakRasterSource] = [:]
    var byName: [RasterSourceKey: UInt64] = [:]
    private var cold: [RasterSource] = []
    static let defaultSourceLimit = 1152
    let sourceLimit: Int
    let metadataLimit: Int
    private var budget: UInt64
    private var hasDeferred = false
    var serial: UInt64 = 0
    var stopped = false
    var paused = false
    var wakePending = false
    /// Set when the session's first tree is in or its first boot failed (LLP 1011 §4,
    /// "A window's first show"); under `lock`. Until then a decode a worker starts for
    /// a picture on screen, other than an SVG's, runs at the main thread's QoS inside
    /// `firstShowDecodes`. A decode counts by its source's best order, so a size that
    /// an off-screen view asks of a source also on screen counts too.
    private var firstShowEnded = false
    private let firstShowDecodes = DispatchGroup()
    var metadataReads = 0
    var decoded = 0
    var refusals = 0
    #if DEBUG
    /// Decodes still to fail as ImageIO's do on a busy system.
    var testDeclines = 0
    private var hasTestRequest = false
    private(set) var testWorkerRequests = 0
    var testBeforeInspect: ((String) -> Void)?
    var testBeforeSubmit: ((String) -> Void)?
    var testBeforeDecode: (() -> Void)?
    /// An applied boot is about to end the first show and wait for its decodes.
    var testFirstShowWaits: (() -> Void)?
    var testAfterInspect: ((String) -> Void)?
    func setHasTestRequest(_ value: Bool) { lock.lock(); hasTestRequest = value; lock.unlock() }
    #endif
    private var budgetNotice: [UInt64] = []
    /// A picture on screen waits for room to grow into (`RasterLoader.regrow`):
    /// a change in the bytes views hold wakes a pass that looks again.
    private var roomWanted = false
    private var roomChanged = false
    init(id: UInt64, budget: UInt64 = RasterLoader.minimumBudget, sourceLimit: Int = defaultSourceLimit, metadataLimit: Int = 64) {
        self.id = id; self.budget = budget; self.sourceLimit = sourceLimit; self.metadataLimit = metadataLimit
    }
    func setBudget(_ bytes: UInt64) { lock.lock(); budget = bytes; lock.unlock() }
    func setHasDeferred(_ value: Bool) { lock.lock(); hasDeferred = value; lock.unlock() }
    func setRoomWanted(_ value: Bool) { lock.lock(); roomWanted = value; lock.unlock() }
    /// Whether the bytes views hold changed while a picture waited for room, cleared as it is read.
    func takeRoomChanged() -> Bool { lock.lock(); defer { roomChanged = false; lock.unlock() }; return roomChanged }

    func acquire(_ name: String, resolver: AssetResolver, order: RasterOrder = .unplaced, want: RasterWant? = nil) -> RasterAcquire {
        RasterWorkers.shared.start()
        let isAppFile = name.hasPrefix("app:/")
        let appStamp = isAppFile ? AppFiles.stamp(name) : nil
        var evicted: [RasterSource] = []
        var priorityUpdate: (String, RasterOrder)?
        lock.lock(); defer {
            lock.unlock()
            if let (urlName, nextOrder) = priorityUpdate, let url = RasterInput.remote(urlName) {
                RasterInput.setPriority(url, taskPriority: nextOrder.taskPriority, urgent: nextOrder.urgent)
            }
            retire(evicted)
        }
        guard !stopped, name.utf8.count <= (name.hasPrefix("data:") ? RasterInput.dataLimit : 4096) else { return .refused }
        pruneLocked()
        let key = RasterSourceKey(name: name, resolver: ObjectIdentifier(resolver))
        if let known = byName[key], let source = sources[known]?.value, source.resolver === resolver,
           !source.cancellation.isCancelled {
            // Share a known missing `app:/` source (both stamps nil) until the file arrives;
            // evict when the file appears, disappears, or changes stamp on disk.
            if isAppFile && source.appStamp != appStamp {
                cold.removeAll { $0 === source }
                byName.removeValue(forKey: key)
                sources.removeValue(forKey: source.id)
                evicted.append(source)
            } else {
                // A retained private spool reuses its validated metadata and pixels,
                // even for no-store: HTML §4.8.4.3.1's list of available images
                // ignores HTTP cache freshness within a document.
                // https://html.spec.whatwg.org/multipage/images.html#list-of-available-images
                cold.removeAll { $0 === source }
                source.users += 1
                let previousOrder = source.order
                if source.users == 1 || order < source.order { source.order = order }
                if source.inspecting,
                   source.order.taskPriority != previousOrder.taskPriority || (source.order.urgent && !previousOrder.urgent) {
                    priorityUpdate = (source.name, source.order)
                }
                var registered = false
                if let want, source.metadata == nil, source.failure == nil {
                    source.wants.removeAll { !$0.isAlive }
                    source.wants.append(want)
                    registered = true
                }
                // Released before its header was read: a worker reads it now.
                if source.users == 1 && source.metadata == nil && source.failure == nil {
                    exact_raster_session_control(self.id, 5)
                }
                return .source(source, wantRegistered: registered)
            }
        }
        var live = sources.values.compactMap(\.value)
        // Cold metadata is a cache, never what keeps a shown image out at the
        // source cap: its identity goes first (a painted lease keeps pixels).
        if live.count >= sourceLimit {
            evicted.append(contentsOf: evictColdLocked(live.count - sourceLimit + 1))
            live = sources.values.compactMap(\.value)
        }
        guard live.count < sourceLimit,
              pendingMetadataLocked() < metadataLimit else {
            refusals += 1; return .busy
        }
        serial += 1
        let source = RasterSource(id: serial, name: name, resolver: resolver, appStamp: appStamp)
        source.users = 1; source.order = order
        let registered = want != nil
        if let want { source.wants.append(want) }
        sources[serial] = WeakRasterSource(source); byName[key] = serial
        // A worker waiting on the gate wakes to read this source's metadata.
        exact_raster_session_control(id, 5)
        return .source(source, wantRegistered: registered)
    }
    /// Registers `want` on `source` if its header has not landed yet; returns
    /// false once metadata or failure is present so the caller can plan now.
    func want(_ source: RasterSource, _ want: RasterWant) -> Bool {
        lock.lock(); defer { lock.unlock() }
        guard !stopped, !paused, source.metadata == nil, source.failure == nil else { return false }
        source.wants.removeAll { !$0.isAlive || $0 === want }
        source.wants.append(want)
        return true
    }
    func release(_ id: UInt64) {
        lock.lock()
        let source = sources[id]?.value
        var cancellation: RasterCancellation?
        var evicted: [RasterSource] = []
        if let source {
            source.users = max(0, source.users - 1)
            source.wants.removeAll { !$0.isAlive }
            if source.users == 0 && source.inspecting { cancellation = source.cancellation }
            if source.users == 0 && !source.inspecting { source.order = .unplaced }
            if source.users == 0 && source.metadata == nil && source.failure == nil {
                // Retire an abandoned inspection from the caps at once so a held
                // reply (e.g. a package picture) never blocks other loads.
                sources.removeValue(forKey: source.id)
                if byName[source.key] == source.id { byName.removeValue(forKey: source.key) }
                evicted.append(source)
            } else if source.users == 0 && source.metadata != nil && !cold.contains(where: { $0 === source }) {
                cold.append(source)
            }
        }
        // Detach strong cold owners and their cache identities under lock;
        // destroy them after unlocking. A painted lease keeps its pixels.
        evicted.append(contentsOf: evictColdLocked(max(0, cold.count - RasterLoader.coldSources)))
        pruneLocked()
        lock.unlock(); cancellation?.cancel()
        retire(evicted)
        withExtendedLifetime(source) {}
        // A freed source may admit an image waiting at a cap.
        wake()
    }
    private func pruneLocked() {
        var deadSources = false
        for box in sources.values where box.value == nil { deadSources = true; break }
        if deadSources { sources = sources.filter { $0.value.value != nil } }
        var deadNames = false
        for id in byName.values where sources[id]?.value == nil { deadNames = true; break }
        if deadNames { byName = byName.filter { sources[$0.value]?.value != nil } }
    }
    private func pendingMetadataLocked() -> Int {
        var n = 0
        for box in sources.values {
            if let s = box.value, s.metadata == nil && s.failure == nil { n += 1 }
        }
        return n
    }
    private func retire(_ sources: [RasterSource]) {
        for source in sources { exact_raster_session_retire_generation(id, source.id) }
    }
    private func evictColdLocked(_ count: Int, keepingReusableInputs: Bool = false) -> [RasterSource] {
        guard count > 0 else { return [] }
        var evicted: [RasterSource] = [], retained: [RasterSource] = []
        for source in cold {
            if evicted.count < count && source.users == 0 &&
                (!keepingReusableInputs || source.input?.reusableAtRest != true) {
                sources.removeValue(forKey: source.id)
                if byName[source.key] == source.id { byName.removeValue(forKey: source.key) }
                evicted.append(source)
            } else { retained.append(source) }
        }
        cold = retained
        return evicted
    }
    func invalidate(_ name: String) {
        var evicted: [RasterSource] = []
        lock.lock()
        let matching = byName.filter { $0.key.name == name }
        for (key, sourceID) in matching {
            byName.removeValue(forKey: key)
            if let source = sources.removeValue(forKey: sourceID)?.value {
                cold.removeAll { $0 === source }
                evicted.append(source)
            }
        }
        for source in cold where source.name == name {
            sources.removeValue(forKey: source.id)
            evicted.append(source)
        }
        cold.removeAll { $0.name == name }
        lock.unlock()
        retire(evicted)
    }
    /// The scale an SVG's decode draws at, for the worker (`svgScales`).
    func noteScale(_ source: RasterSource, _ key: RasterDecodeKey, _ scale: Double) {
        lock.lock(); source.svgScales[key] = scale; lock.unlock()
    }
    func metadata(_ source: RasterSource) -> (RasterMetadata?, String?) {
        lock.lock(); defer { lock.unlock() }; return (source.metadata, source.failure)
    }
    func declined(_ source: RasterSource, _ key: RasterDecodeKey) -> Bool {
        lock.lock(); defer { lock.unlock() }; return source.declined.contains(key)
    }
    /// Why `source` failed, if it did, and the earliest it may be asked
    /// again if asking again may mend it: read together.
    func retry(_ source: RasterSource) -> (failure: String?, after: DispatchTime?) {
        lock.lock(); defer { lock.unlock() }; return (source.failure, source.failure == nil ? nil : source.transient)
    }
    /// Asks again for `source`, whose download failed in a way asking again
    /// may mend: a worker downloads it anew. Whether it was still failed
    /// (another view's retry may have asked already).
    func reset(_ source: RasterSource) -> Bool {
        lock.lock()
        guard source.failure != nil, source.transient != nil, !source.inspecting else { lock.unlock(); return false }
        // Within the metadata cap, as a first ask is (`acquire`): else it
        // waits, its attempt not spent (`askAgain`).
        let pending = pendingMetadataLocked()
        guard pending < metadataLimit else { lock.unlock(); return false }
        source.failure = nil; source.transient = nil; source.fetched = nil; source.metadata = nil; source.input = nil
        source.wants.removeAll()
        // Asked again as its views are now (`updateOrders`), not as they were.
        source.order = .unplaced
        lock.unlock()
        exact_raster_session_control(id, 5); wake()
        return true
    }
    /// Update each source's best viewport order under one lock and push changed
    /// priorities to active `URLSessionDataTask`s outside the lock.
    func updateOrders(_ updates: [(RasterSource, RasterOrder)]) {
        guard !updates.isEmpty else { return }
        var remoteChanges: [(String, RasterOrder)] = []
        lock.lock()
        for (source, order) in updates {
            let previous = source.order
            source.order = order
            if source.inspecting,
               order.taskPriority != previous.taskPriority || (order.urgent && !previous.urgent) {
                remoteChanges.append((source.name, order))
            }
        }
        lock.unlock()
        for (name, order) in remoteChanges {
            if let url = RasterInput.remote(name) {
                RasterInput.setPriority(url, taskPriority: order.taskPriority, urgent: order.urgent)
            }
        }
    }
    /// A view that fills the screen shows `source`: its download goes first,
    /// one under way too.
    func urge(_ source: RasterSource) {
        updateOrders([(source, RasterOrder(priority: 0, rank: RasterOrder.fillsScreenRank, urgent: true))])
    }
    func inspectOne() -> Bool {
        lock.lock()
        let source = stopped || paused ? nil : sources.values.compactMap(\.value).filter {
            $0.users > 0 && !$0.inspecting && $0.metadata == nil && $0.failure == nil
        }.min { lhs, rhs in
            if lhs.order != rhs.order { return lhs.order < rhs.order }
            return lhs.id < rhs.id
        }
        source?.inspecting = true
        let cancellation = source?.cancellation
        let fetched = source?.fetched
        source?.fetched = nil
        lock.unlock()
        guard let source, let cancellation else { return false }
        // A remote source downloads on URLSession's queue, never on a worker,
        // and stays `inspecting` (so its release cancels it) until its body
        // is here: the workers go on reading headers and decoding meanwhile.
        if fetched == nil, let url = RasterInput.remote(source.name) {
            // Read live viewport order as the download starts, so a scroll meanwhile counts.
            let currentOrder = { [weak self, weak source] () -> RasterOrder in
                guard let self, let source else { return .unplaced }
                self.lock.lock(); defer { self.lock.unlock() }; return source.order
            }
            RasterInput.fetch(url, order: currentOrder, cancellation: cancellation) { [weak self] result in self?.downloaded(source, cancellation, result) }
            return true
        }
        // A package's picture is asked of its implementation, on the main thread.
        if fetched == nil, let pictures = loader?.pictures, pictures.isPackage(source.name) {
            DispatchQueue.main.async { [weak self] in
                guard let self, let loader = self.loader else { return }
                self.lock.lock()
                let live = self.sources[source.id]?.value === source && !cancellation.isCancelled
                self.lock.unlock()
                if !live || !loader.askPicture(source.name, sourceID: source.id, done: { [weak self] result in self?.downloaded(source, cancellation, result) }) {
                    cancellation.cancel()
                    self.downloaded(source, cancellation, .failure(RasterFailure.unresolved))
                }
            }
            return true
        }
        #if DEBUG
        let beforeInspect: ((String) -> Void)?
        let afterInspect: ((String) -> Void)?
        lock.lock(); beforeInspect = testBeforeInspect; afterInspect = testAfterInspect; lock.unlock()
        beforeInspect?(source.name)
        #endif
        var metadata: RasterMetadata?, input: RasterInput?, failure: String?, transient: DispatchTime?
        do {
            guard let resolver = source.resolver else { throw RasterFailure.decode }
            input = try fetched?.get() ?? RasterInput.open(source.name, resolver: resolver, cancellation: cancellation)
            metadata = try input!.metadata()
        } catch {
            // A body that came with a status that is not 2xx and is not an image fails as that status.
            let error = input?.failure(error) ?? error
            // (A link the reason quotes loses its query: a CDN's signature.)
            failure = RasterRetry.redacted(error is RasterFailure || error is RasterHTTPStatus || error is RasterEmptyResponse
                ? String(describing: error) : error.localizedDescription, source: source.name)
            // A download's failure, or its status's: a header that fails to read fails again.
            if RasterInput.remote(source.name) != nil, input == nil || error is RasterHTTPStatus, RasterRetry.transient(error) {
                transient = (error as? RasterHTTPStatus)?.retryAfter ?? .now()
            }
        }
        lock.lock()
        let pendingWants: [RasterWant]
        let users: Int
        let deferred = hasDeferred
        #if DEBUG
        let allowAsk = !stopped && !paused && !hasTestRequest
        #else
        let allowAsk = !stopped && !paused
        #endif
        let live = sources[source.id]?.value === source
        let cancelled = cancellation.isCancelled || !live
        if cancelled {
            if live { source.cancellation = RasterCancellation() }
            source.wants.removeAll { !$0.isAlive }
            pendingWants = []
            users = 0
        } else {
            source.metadata = metadata; source.input = input; source.failure = failure; source.transient = transient
            pendingWants = source.wants; source.wants.removeAll()
            users = source.users
        }
        source.inspecting = false
        if live {
            metadataReads += 1
            if failure != nil { refusals += 1 }
        }
        pruneLocked()
        lock.unlock()
        var needWake = cancelled || failure != nil || deferred || !allowAsk
        if !cancelled, let metadata, allowAsk {
            let (submitted, wantNeedsWake) = askWants(pendingWants, source: source, metadata: metadata)
            if wantNeedsWake || submitted < users { needWake = true }
        } else {
            for want in pendingWants { want.deferToMain() }
        }
        if needWake { wake() }
        #if DEBUG
        afterInspect?(source.name)
        #endif
        return true
    }
    /// Submits decode requests on the worker for views that registered a
    /// `Want` before the header landed (LLP 1178 D3), skipping the main-thread
    /// hop between header read and decode. Defers to main when off-screen
    /// parking or releasing off-screen views is needed, or when the core
    /// refuses admission.
    private func askWants(_ wants: [RasterWant], source: RasterSource, metadata: RasterMetadata) -> (submitted: Int, needsWake: Bool) {
        var submitted = 0, needsWake = false
        for want in wants {
            guard let snap = want.beginSubmit() else { continue }
            // A picture under `display: none` is judged on main (LLP 1145 D5).
            guard snap.hasDestination else { _ = want.finishSubmit(nil); needsWake = true; continue }
            let offered = snap.requestedPixel(metadata: metadata)
            var pixel = offered
            lock.lock(); let currentBudget = budget; lock.unlock()
            let hdr = metadata.hdr && snap.allowsHDR
            let aspect = snap.svgAspect(metadata: metadata)
            // As `RasterLoader.available`: the budget less the pixels views hold.
            let available = Int(currentBudget - min(currentBudget, exact_raster_stats(id).pinned_bytes))
            // Its size and depth with the budget to itself (LLP 1100 D7).
            var plan = RasterDecodePlan.fit(metadata, pixel: pixel, available: Int(currentBudget), hdr: hdr, aspect: aspect)
            if plan == nil || plan!.peakBytes > available {
                // Off-screen views park on main; on-screen views ask main to
                // release off-screen pictures first when other views hold bytes.
                if !snap.mayShow || available < Int(currentBudget) {
                    _ = want.finishSubmit(nil); needsWake = true; continue
                }
                guard let fitted = RasterDecodePlan.fitWithinBudget(metadata, upTo: pixel, available: available, hdr: hdr, aspect: aspect) else {
                    _ = want.finishSubmit(nil); needsWake = true; continue
                }
                pixel = fitted.pixel; plan = fitted.plan
            }
            guard var plan else { _ = want.finishSubmit(nil); needsWake = true; continue }
            let decodeKey = RasterDecodeKey(width: plan.width, height: plan.height, variant: plan.variant)
            if metadata.svg {
                plan.scale = Double(snap.displayScale)
                noteScale(source, decodeKey, plan.scale)
            }
            var demand = ExactRasterDemand()
            demand.view = UInt64(snap.viewID); demand.view_generation = UInt64(snap.generation)
            demand.source = source.id; demand.generation = source.id
            demand.width = UInt32(plan.width); demand.height = UInt32(plan.height)
            demand.priority = snap.mayShow ? 0 : 1
            demand.rank = snap.rank
            demand.natural_width = UInt32(metadata.naturalSize.width); demand.natural_height = UInt32(metadata.naturalSize.height)
            demand.encoded_bytes = UInt64(metadata.encodedBytes); demand.header_bytes = UInt64(metadata.headerBytes)
            demand.stride = UInt64(plan.stride); demand.scratch_bytes = UInt64(plan.scratchBytes)
            demand.variant = plan.variant
            lock.lock()
            #if DEBUG
            let allow = !stopped && !paused && !hasTestRequest
            let beforeSubmit = testBeforeSubmit
            #else
            let allow = !stopped && !paused
            #endif
            lock.unlock()
            guard allow else { _ = want.finishSubmit(nil); needsWake = true; continue }
            #if DEBUG
            beforeSubmit?(source.name)
            #endif
            let request: UInt64
            switch want.submitIfAlive({
                let request = exact_raster_request(id, demand)
                guard request != 0 else { return nil }
                return RasterWantOutcome(
                    request: request,
                    demand: demand,
                    requestedPixel: pixel,
                    offeredPixel: offered,
                    variant: plan.variant,
                    decode: decodeKey,
                    aspect: aspect.map { [$0.0, $0.1] } ?? [],
                    requestedAt: CACurrentMediaTime()
                )
            }) {
            case .accepted(let id):
                request = id
            case .acceptedRefresh(let id):
                request = id
                needsWake = true
            case .stale, .refused:
                needsWake = true
                continue
            case .killed:
                continue
            }
            #if DEBUG
            lock.lock(); testWorkerRequests += 1; lock.unlock()
            #endif
            submitted += 1
            // A cache hit, budget wait, or immediate failure has no decode
            // completion to wake main.
            let state = exact_raster_status(id, request)
            if state == 2 || state >= 4 { needsWake = true }
        }
        return (submitted, needsWake)
    }
    /// A remote source's body arrived: a worker reads its header next. One
    /// let go of meanwhile is asked for again from the start, and the room
    /// it held at the metadata cap may admit a waiting image.
    private func downloaded(_ source: RasterSource, _ cancellation: RasterCancellation, _ result: Result<RasterInput, Error>) {
        lock.lock()
        let live = sources[source.id]?.value === source
        let cancelled = cancellation.isCancelled || !live
        if live {
            if cancelled { source.cancellation = RasterCancellation() } else { source.fetched = result }
            source.inspecting = false
        }
        lock.unlock()
        if live { exact_raster_session_control(id, 5) }
        if cancelled { wake() }
    }
    /// A boot's tree is in, or the boot failed. The first call ends the window's first
    /// show (LLP 1011 §4): a decode that starts later runs at its worker's own QoS. If
    /// that tree applied, it waits, at most 100 ms, until each decode the first show
    /// counted has landed or failed, so the boot pass that follows takes its picture.
    func endFirstShow(applied: Bool) {
        #if DEBUG
        if applied, lock.withLock({ !firstShowEnded }) { testFirstShowWaits?() }
        #endif
        lock.lock(); let first = !firstShowEnded; firstShowEnded = true; lock.unlock()
        if first, applied { _ = firstShowDecodes.wait(timeout: .now() + .milliseconds(100)) }
    }
    func decode(_ work: ExactRasterWork) {
        // Pixels are made on a worker only: no pass on main, a mount pass included, decodes.
        assert(!Thread.isMainThread, "a raster decode on the main thread")
        let charge = NativeRasterCharge(work.charge)
        lock.lock()
        let source = sources[work.source]?.value
        let metadata = source?.metadata
        let input = source?.input
        let stopped = self.stopped
        // Count no SVG's decode: one with text renders on main (`RasterImage.decodeSVG`), which the first show's wait holds
        let awaited = !firstShowEnded && source?.order.onScreen == true && metadata?.svg != true
        if awaited { firstShowDecodes.enter() }
        lock.unlock()
        // Run a counted decode at the waiting main thread's QoS, leave the group at that QoS, then drop back
        let qos = qos_class_self()
        if awaited {
            let raised = pthread_set_qos_class_self_np(qos_class_main(), 0)
            assert(raised == 0, "a first-show decode was not raised to the main thread's QoS")
        }
        defer {
            if awaited {
                firstShowDecodes.leave()
                let restored = pthread_set_qos_class_self_np(qos, 0)
                assert(restored == 0, "a first-show decode did not drop back to its worker's QoS")
            }
        }
        guard !stopped, exact_raster_is_cancelled(work.permit) == 0,
              let source, let metadata, let input, let resolver = source.resolver else {
            exact_raster_fail(work.permit); return
        }
        let key = RasterDecodeKey(width: Int(work.width), height: Int(work.height), variant: work.variant)
        do {
            // Decode scope drops encoded data, source and staging before complete.
            let image: RasterImage = try autoreleasepool {
                // An SVG's plan is the work's own size (the box's, under `fill`), at the scale the request noted.
                var plan = try RasterDecodePlan(metadata: metadata, maxPixel: Int(max(work.width, work.height)), variant: work.variant,
                                                aspect: metadata.svg ? (Int(work.width), Int(work.height)) : nil)
                guard plan.width == work.width, plan.height == work.height else { throw RasterFailure.reservation }
                if metadata.svg { lock.lock(); plan.scale = source.svgScales[key] ?? 1; lock.unlock() }
                if let name = input.catalog, exact_raster_is_cancelled(work.permit) == 0,
                   let image = RasterImage.catalog(name, metadata: metadata, plan: plan, charge: charge, sourceOwner: source) {
                    return image
                }
                if let picture = input.decoded {
                    return try RasterImage.picture(picture, metadata: metadata, plan: plan, charge: charge, sourceOwner: source)
                }
                return try withExtendedLifetime(resolver) {
                    try input.withBytes { bytes, file in
                        guard exact_raster_is_cancelled(work.permit) == 0 else { throw RasterFailure.decode }
                        #if DEBUG
                        lock.lock(); let decline = testDeclines > 0, beforeDecode = testBeforeDecode
                        testDeclines = max(0, testDeclines - 1); lock.unlock()
                        beforeDecode?()
                        if decline { throw RasterFailure.decode }
                        #endif
                        return try RasterImage.decode(bytes, metadata: metadata, plan: plan, charge: charge, sourceOwner: source,
                                                      file: file, recheckMetadata: input.rechecksMetadata)
                    }
                }
            }
            let owner = UInt64(UInt(bitPattern: Unmanaged.passRetained(image).toOpaque()))
            _ = exact_raster_complete(work.permit, owner, { value in
                if let pointer = UnsafeRawPointer(bitPattern: UInt(value)) {
                    Unmanaged<RasterImage>.fromOpaque(pointer).release()
                }
            }, UInt64(image.residentBytes))
            lock.lock(); decoded += 1; source.declined.remove(key); lock.unlock()
        } catch {
            // Set before the core's failure is visible to the pass that reads both.
            lock.lock(); refusals += 1
            if error as? RasterFailure == .decode { source.declined.insert(key) } else { source.declined.remove(key) }
            lock.unlock()
            exact_raster_fail(work.permit)
        }
        wake()
    }
    func wake() {
        lock.lock()
        guard !wakePending, !stopped else { lock.unlock(); return }
        wakePending = true; lock.unlock()
        // Only an ID/weak backend crosses to main; no image is captured here.
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            lock.lock(); wakePending = false; let loader = self.loader; lock.unlock()
            loader?.reconcile(.wake)
        }
    }
    func notifyBudgetChange() {
        let s = exact_raster_stats(id)
        // A lease let go of moves its bytes from pinned to cold, which is room.
        let signature = [s.waiting_budget, s.resident_bytes + s.reserved_bytes, s.pinned_bytes]
        lock.lock(); pruneLocked()
        let changed = signature != budgetNotice
        budgetNotice = signature
        let room = changed && roomWanted
        if room { roomChanged = true }
        lock.unlock()
        if changed && (s.waiting_budget > 0 || room) { wake() }
    }
    func reset(stop: Bool) {
        lock.lock(); stopped = stop
        let owners = sources.values.compactMap(\.value)
        let cancellations = owners.map(\.cancellation)
        let wants = owners.flatMap { source -> [RasterWant] in
            let pending = source.wants; source.wants.removeAll(); return pending
        }
        let evicted = cold; cold.removeAll()
        sources.removeAll(); byName.removeAll(); hasDeferred = false; roomWanted = false; roomChanged = false; lock.unlock()
        for want in wants {
            let req = want.kill()
            if req != 0 { exact_raster_cancel(id, req) }
        }
        cancellations.forEach { $0.cancel() }
        withExtendedLifetime(evicted) {}
        withExtendedLifetime(owners) {}
    }
    func setPaused(_ paused: Bool) {
        lock.lock(); self.paused = paused
        var wants: [RasterWant] = []
        // Asked again on resume as its views are then (`updateOrders`).
        if paused {
            for source in sources.values.compactMap(\.value) {
                source.order = .unplaced
                wants += source.wants
                source.wants.removeAll()
            }
        }
        let cancellations = paused ? sources.values.compactMap(\.value).filter(\.inspecting).map(\.cancellation) : []
        lock.unlock()
        for want in wants {
            let req = want.kill()
            if req != 0 { exact_raster_cancel(id, req) }
        }
        cancellations.forEach { $0.cancel() }
    }
    func trim(keeping bytes: UInt64 = 0) {
        lock.lock()
        // A mutable file needs a fresh identity after rest so a cache hit
        // cannot hide a replacement's pixels and natural size.
        let evicted = evictColdLocked(cold.count, keepingReusableInputs: bytes > 0)
        // Another size may still be live: its file's unused sizes must also
        // go, so their next decode checks the file for replacement.
        let mutable = sources.values.compactMap(\.value).filter { $0.input?.reusableAtRest == false }.map(\.id)
        lock.unlock()
        retire(evicted)
        for generation in mutable { exact_raster_session_trim_generation(id, generation) }
        exact_raster_session_trim(id, bytes)
        withExtendedLifetime(evicted) {}
        wake()
    }
}

private final class WeakRasterBackend {
    weak var value: RasterBackend?
    init(_ value: RasterBackend) { self.value = value }
}

/// Process workers do both bounded metadata inspection and pixel decode,
/// sized from active processor cores (`clamp(cores / 2, 2, 4)`). The gate's
/// wait does not demand UI frames or retain Runtime objects, and enforces
/// live concurrency caps for thermal pressure and fast scroll without polling.
final class RasterWorkers: @unchecked Sendable {
    static let shared = RasterWorkers()
    /// Matches `exact_raster::MAX_RUNNING_DECODES` and `exact_raster::DELIVERY_CELLS`.
    static let maxConcurrency = 4
    static let deliveryCells = 8
    /// Process decode workers sized from active cores: 2 on 2–4 core devices,
    /// 3 on 6–7 core devices, 4 on 8+ core devices.
    static func concurrency(cores: Int) -> Int {
        max(2, min(maxConcurrency, cores / 2))
    }
    /// Active decode limit under current cores, thermal state and fast scroll.
    /// `.serious` caps at 2, `.critical` drops to 1, and fast scroll caps at 2
    /// on multi-core devices (1 on 2-core devices) so ImageIO peak buffers stay
    /// bounded without collapsing multi-core devices to a single decoder.
    static func decodeLimit(cores: Int, thermal: ProcessInfo.ThermalState, travelling: Bool) -> Int {
        let base = concurrency(cores: cores)
        let thermalCap: Int
        switch thermal {
        case .nominal, .fair: thermalCap = base
        case .serious: thermalCap = min(base, 2)
        case .critical: thermalCap = 1
        @unknown default: thermalCap = min(base, 2)
        }
        guard travelling else { return thermalCap }
        return min(thermalCap, cores <= 2 ? 1 : 2)
    }

    private let lock = NSLock()
    private var backends: [UInt64: WeakRasterBackend] = [:]
    private var cursor: UInt64 = 0
    private var fast = Set<ObjectIdentifier>()
    private var thermalState: ProcessInfo.ThermalState = ProcessInfo.processInfo.thermalState
    private var thermalObserver: NSObjectProtocol?
    private var started = false
    let workerCount: Int = RasterWorkers.concurrency(cores: ProcessInfo.processInfo.activeProcessorCount)

    private func activeDecodeLimitLocked() -> Int {
        Self.decodeLimit(cores: ProcessInfo.processInfo.activeProcessorCount,
                         thermal: thermalState, travelling: !fast.isEmpty)
    }
    private func syncConcurrencyLocked() {
        exact_raster_session_control(UInt64(activeDecodeLimitLocked()), 6)
    }
    /// Whether `owner` (a scroll pump) has a list travelling fast.
    func travelling(_ owner: AnyObject, _ value: Bool) {
        lock.lock()
        let wasTravelling = !fast.isEmpty
        if value { fast.insert(ObjectIdentifier(owner)) } else { fast.remove(ObjectIdentifier(owner)) }
        if !fast.isEmpty != wasTravelling { syncConcurrencyLocked() }
        lock.unlock()
    }
    func setThermalState(_ state: ProcessInfo.ThermalState) {
        lock.lock()
        if thermalState != state {
            thermalState = state
            syncConcurrencyLocked()
        }
        lock.unlock()
    }
    var isTravelling: Bool { lock.lock(); defer { lock.unlock() }; return !fast.isEmpty }
    var activeDecodeLimit: Int { lock.lock(); defer { lock.unlock() }; return activeDecodeLimitLocked() }
    /// The workers start with the process's first image source: an app that
    /// shows no picture keeps no decode threads.
    func start() {
        lock.lock(); let first = !started; started = true; lock.unlock()
        guard first else { return }
        let observer = NotificationCenter.default.addObserver(
            forName: ProcessInfo.thermalStateDidChangeNotification, object: nil, queue: nil
        ) { [weak self] _ in
            self?.setThermalState(ProcessInfo.processInfo.thermalState)
        }
        lock.lock()
        thermalObserver = observer
        thermalState = ProcessInfo.processInfo.thermalState
        syncConcurrencyLocked()
        lock.unlock()
        for _ in 0..<workerCount { Thread.detachNewThread { [self] in run() } }
    }
    func add(_ backend: RasterBackend) { lock.lock(); backends[backend.id] = WeakRasterBackend(backend); lock.unlock() }
    private func backend(_ id: UInt64) -> RasterBackend? {
        lock.lock(); defer { lock.unlock() }; return backends[id]?.value
    }
    private func metadataTurn() -> Bool {
        lock.lock()
        backends = backends.filter { $0.value.value != nil }
        let all = backends.keys.sorted()
        let order = all.filter { $0 > cursor } + all.filter { $0 <= cursor }
        let candidates = order.compactMap { backends[$0]?.value }
        if let first = candidates.first { cursor = first.id }
        lock.unlock()
        for item in candidates {
            item.notifyBudgetChange()
            if item.inspectOne() { return true }
        }
        return false
    }
    private func run() {
        var metadataFirst = false
        // Whether this worker decoded or inspected since it last went idle.
        var worked = false
        while true {
            autoreleasepool {
                // Each decode earns a metadata turn, even under continuous
                // ready-metadata traffic from another session.
                if metadataFirst { metadataFirst = false; if metadataTurn() { worked = true; return } }
                let work = exact_raster_next_decode(0, 0)
                if work.permit != 0 { metadataFirst = true; worked = true; deliver(work); return }
                // Read before looking: a source acquired while this worker
                // looks wakes the gate after it, and the wait returns at once.
                let since = exact_raster_wake_sequence()
                if metadataTurn() { worked = true; return }
                // Going idle: the pages ImageIO's frames reached (up to 64 KB
                // in euxy's launch) are dead until the next decode.
                if worked { worked = false; releaseStackBelowCaller() }
                // Work wakes the gate: a decode admitted or freed, a source
                // acquired, a session resumed, or the decode limit raised. The
                // timeout is a backstop, long enough not to be a poll, so an
                // idle app's workers sleep.
                let waited = exact_raster_next_decode(1000, since)
                if waited.permit != 0 { metadataFirst = true; worked = true; deliver(waited) }
            }
        }
    }
    private func deliver(_ work: ExactRasterWork) {
        if let backend = backend(work.session) { backend.decode(work) }
        else { exact_raster_fail(work.permit); exact_raster_charge_release(work.charge) }
    }
}
