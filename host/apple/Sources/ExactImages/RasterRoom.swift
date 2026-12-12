import CExact
import Foundation
import ExactKit
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// The pictures on screen the budget decoded smaller or shallower than their
/// boxes ask, and when they look for room again (`RasterLoader.regrow`).
struct RasterRoom {
    /// A scroll or a layout looks for room at most this often, and once after
    /// its last move: never on each of its frames.
    static let moveCheckSeconds: TimeInterval = 0.1
    /// Views whose picture landed smaller or shallower than its box asks, for
    /// want of the room pictures on screen held (`isReduced`). A route a push
    /// covers stays in the window until its transition ends, so a pushed
    /// route's picture planned during the push is one.
    var reduced = Set<UInt32>()
    /// Pictures left the screen, the budget grew, or a reduced picture
    /// landed since the last pass: the next one tries each reduced picture
    /// at its size.
    var mayRegrow = false
    /// A look for room is queued (`lookForRoomSoon`).
    var checkQueued = false
    /// The scrollers above the views holding pictures are watched
    /// (`watchHolderScrolls`), until the loader stops watching scrolls.
    var watchingHolders = false
}

/// Pictures views hold off screen give up their room before a picture on
/// screen is decoded smaller or shallower than its box asks, and one decoded
/// so asks again once room appears (LLP 1010 §6.3).
extension RasterLoader {
    /// Keep a live decode when a different box still needs its pixels (LLP 1145 D5).
    func keepBitmapDecode(_ item: inout Interest, offered pixel: Int, metadata: RasterMetadata?, view: NodeView) -> Bool {
        guard let metadata, !metadata.svg, let decode = item.decode, !room.reduced.contains(view.id),
              item.failure == nil, item.request != 0 || item.delivered,
              item.requestedPixel >= item.offeredPixel else { return false }
        let variant = Self.wantsHDR(view, metadata) ? RasterVariant.hdr : metadata.variant
        guard let plan = try? RasterDecodePlan(metadata: metadata, maxPixel: pixel, variant: variant),
              decode == RasterDecodeKey(width: plan.width, height: plan.height, variant: plan.variant),
              plan.peakBytes <= available() else { return false }
        item.requestedPixel = pixel
        item.offeredPixel = pixel
        interests[view.id] = item
        return true
    }

    /// The item asked for less than its box's size, or for less depth than
    /// the picture has (HDR or 16-bit to 8-bit, LLP 1100 D7). One whose
    /// replacement failed asks for its box no more.
    func isReduced(_ item: Interest, view: NodeView, metadata: RasterMetadata? = nil) -> Bool {
        guard item.failure == nil else { return false }
        if item.requestedPixel > 0 && item.requestedPixel < item.offeredPixel { return true }
        guard let metadata = metadata ?? backend.metadata(item.source).0 else { return false }
        let wanted = Self.wantsHDR(view, metadata) ? RasterVariant.hdr : metadata.variant
        return RasterDecodePlan.variantRank(item.variant) < RasterDecodePlan.variantRank(wanted)
    }
    /// A picture on screen is reduced or waits on the budget: a scroll that
    /// takes the pictures views hold off screen makes its room, so the
    /// scrollers above them are watched. On iOS a scroller is otherwise
    /// watched only above a view that loads or is parked.
    func watchHolderScrolls() {
        guard !room.watchingHolders else { return }
        room.watchingHolders = true
        for holder in interests.values { if let view = holder.view, view.raster != nil { ensureScrollWatch(for: view) } }
        for wait in pictureWaits.values { if let view = wait.view(), view.raster != nil { ensureScrollWatch(for: view) } }
        for item in deferred.values { if let view = item.view, view.raster != nil { ensureScrollWatch(for: view) } }
    }
    /// A picture landed: a reduced one waits for room.
    func noteLanded(_ viewID: UInt32, _ item: Interest) {
        assert(item.delivered, "a picture noted as landed before it landed")
        guard let view = item.view, isReduced(item, view: view) else { room.reduced.remove(viewID); return }
        room.mayRegrow = true
        room.reduced.insert(viewID)
        watchHolderScrolls()
    }
    /// Views left the window or were hidden: the pictures they hold are off
    /// screen. Each view of a route that leaves says so, and one look follows.
    func leftScreen() { lookForRoomSoon(after: 0) }
    /// A scroll or a layout moved pictures, perhaps off screen: a look for
    /// room follows once the next `moveCheckSeconds` are out.
    func picturesMoved() { lookForRoomSoon(after: RasterRoom.moveCheckSeconds) }
    private func lookForRoomSoon(after seconds: TimeInterval) {
        guard !destroyed, !interests.isEmpty, !room.checkQueued else { return }
        room.checkQueued = true
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { [weak self] in
            guard let self else { return }
            room.checkQueued = false; lookForRoom()
        }
    }
    /// Room may have appeared: the next pass tries each reduced picture at its
    /// size, and a request waiting on the budget makes room from the pictures
    /// off screen (`reconcile`). It wakes a pass even when `mayRegrow` is set,
    /// as a picture a reveal lands outside a pass sets it with no pass to follow.
    /// A layout that brings a parked view back on screen wakes one too: no
    /// scroll told the pass.
    func lookForRoom() {
        guard !destroyed else { return }
        if !room.reduced.isEmpty || exact_raster_stats(id).waiting_budget > 0 {
            room.mayRegrow = true; backend.wake()
        } else if parked.contains(where: { interests[$0]?.view.map { Self.hasDestination($0) && Self.mayShow($0) } == true }) {
            backend.wake()
        }
    }
    /// Each reduced picture on screen asks again for a larger or deeper decode
    /// once the room beside it, with the pictures off screen let go of, holds
    /// one. Its pixels stay until the new decode lands. One off screen is
    /// planned again as any picture off screen is: decoded at its size if
    /// there is room, and otherwise let go of until it shows (`park`). While
    /// one on screen finds no room, a change in the bytes views hold (a lease
    /// a flight held let go of) wakes a pass that looks again
    /// (`RasterBackend.notifyBudgetChange`).
    func regrow() {
        room.mayRegrow = false
        var waiting = false
        for viewID in room.reduced {
            guard let item = interests[viewID], item.delivered,
                  let view = item.view, view.loadGeneration == item.generation,
                  let metadata = backend.metadata(item.source).0,
                  isReduced(item, view: view, metadata: metadata) else { room.reduced.remove(viewID); continue }
            // A flying picture is its flight's stand-in until it lands, and
            // the layout it lands in looks again (`resized`).
            if view.flightLook != nil { continue }
            var preview: Int?
            if viewOrder(view).onScreen {
                let hdr = Self.wantsHDR(view, metadata), aspect = Self.svgAspect(view, metadata)
                // The most the whole budget holds: a picture there already
                // has nothing to wait for.
                guard let best = RasterDecodePlan.fitWithinBudget(metadata, upTo: item.offeredPixel, available: Int(budget), hdr: hdr, aspect: aspect),
                      best.plan.peakBytes <= Int(budget), Self.isBetter(best, than: item) else { continue }
                release(best.plan.peakBytes - available())
                let left = available()
                if best.plan.peakBytes > left {
                    // No room for that decode beside its pixels, but room once
                    // they go: a smaller picture takes their place first,
                    // leaving that room, and that decode follows it
                    // (`noteLanded`). The picture never goes blank.
                    let previewRoom = left + bytesOnlyShownBy(view) - best.plan.peakBytes
                    if previewRoom > 0, let small = RasterDecodePlan.fitWithinBudget(metadata, upTo: item.requestedPixel, available: previewRoom, hdr: hdr, aspect: aspect),
                       small.plan.peakBytes <= previewRoom {
                        assert(small.pixel < item.requestedPixel, "a picture that leaves room beside its own pixels is smaller")
                        preview = small.pixel
                    } else {
                        guard let grown = RasterDecodePlan.fitWithinBudget(metadata, upTo: item.offeredPixel, available: left, hdr: hdr, aspect: aspect),
                              grown.plan.peakBytes <= left, Self.isBetter(grown, than: item) else { waiting = true; continue }
                    }
                }
            }
            let replanned = replan(viewID)
            assert(replanned, "a reduced picture with an interest is planned again")
            if let preview { interests[viewID]?.requestedPixel = preview }
            room.reduced.remove(viewID); backend.wake()
        }
        backend.setRoomWanted(waiting)
    }
    /// Larger, or as large and deeper (LLP 1100 D7).
    private static func isBetter(_ candidate: (pixel: Int, plan: RasterDecodePlan), than item: Interest) -> Bool {
        candidate.pixel > item.requestedPixel
            || (candidate.pixel == item.requestedPixel
                && RasterDecodePlan.variantRank(candidate.plan.variant) > RasterDecodePlan.variantRank(item.variant))
    }
    /// The bytes the budget gains when `view` lets go of its picture: none
    /// while another view, a flight or a staged reveal holds that decode.
    private func bytesOnlyShownBy(_ view: NodeView) -> Int {
        guard let lease = view.raster as? NativeRasterLease else { return 0 }
        let decode = ObjectIdentifier(lease.decoded)
        func shares(_ other: NodeView?) -> Bool {
            guard let other, other !== view else { return false }
            if let held = other.raster as? NativeRasterLease, ObjectIdentifier(held.decoded) == decode { return true }
            if let stand = other.flightLook?.stand as? NativeRasterLease, ObjectIdentifier(stand.decoded) == decode { return true }
            return false
        }
        if interests.values.contains(where: { shares($0.view) })
            || pictureWaits.values.contains(where: { shares($0.view()) })
            || deferred.values.contains(where: { shares($0.view) })
            || reveal.stagedReady.values.contains(where: { ObjectIdentifier($0.decoded) == decode }) {
            return 0
        }
        return lease.decoded.residentBytes
    }
    /// The view lets go of its picture and its request while off screen,
    /// keeping its interest. The pixels it held go cold, for the core to
    /// evict when a decode needs their room, and `reconcile` asks for them
    /// again once the view is on screen (`scrolled`, `resized`).
    func park(_ viewID: UInt32, _ item: inout Interest, _ view: NodeView) {
        killWant(viewID, &item)
        if item.request != 0 { cancelRequest(item.request) }
        item.request = 0; item.demand = nil; item.requestedPixel = 0; item.delivered = false
        item.admissionDeferred = false; item.waiting = nil; item.parked = true
        if item.failure != nil, item.lastLanded != nil { item.restoring = true }
        interests[viewID] = item
        room.reduced.remove(viewID)
        letGo(view)
        ensureScrollWatch(for: view)
        parked.insert(viewID)
    }
    /// Pictures views hold off screen, let go of until the budget gains
    /// `bytes`, those behind travel and farthest from the window first (LLP
    /// 1145 D1). Views showing one decode share its bytes, which go only once
    /// every view holding it lets go, so a decode a view on screen shows is
    /// kept. Returns the bytes the budget gained.
    @discardableResult func release(_ bytes: Int) -> Int {
        guard bytes > 0 else { return 0 }
        // A view whose next decode is under way, or waits for its box or the
        // source cap, holds its last picture meanwhile and asks again on
        // screen. One whose replacement failed asks for the decode it kept
        // (`restoring`); one with none to ask for keeps its picture, and a
        // flying picture is a flight's stand-in.
        var holders: [(view: NodeView, asksAgain: Bool)] = []
        for item in interests.values { if let view = item.view { holders.append((view, item.failure == nil || item.lastLanded != nil)) } }
        for wait in pictureWaits.values { if let view = wait.view() { holders.append((view, true)) } }
        for item in deferred.values { if let view = item.view { holders.append((view, true)) } }
        var decodes: [ObjectIdentifier: (rank: UInt32, bytes: Int, views: [NodeView])] = [:]
        var kept = Set<ObjectIdentifier>()
        var ancestorCache: [ObjectIdentifier: RasterScrollTracker.AncestorOrder] = [:]
        let now = CFAbsoluteTimeGetCurrent()
        for (view, asksAgain) in holders {
            guard let lease = view.raster as? NativeRasterLease else { continue }
            let decode = ObjectIdentifier(lease.decoded)
            let order = scrollTracker.viewOrder(view, cache: &ancestorCache, now: now)
            guard asksAgain, view.flightLook == nil, !order.onScreen else { kept.insert(decode); continue }
            var entry = decodes[decode] ?? (order.rank, lease.decoded.residentBytes, [])
            entry.rank = min(entry.rank, order.rank); entry.views.append(view)
            decodes[decode] = entry
        }
        let start = available()
        var gained = 0
        for (decode, entry) in decodes.sorted(by: { $0.value.rank > $1.value.rank }) where !kept.contains(decode) {
            // A lease held where no view shows it (a flight's) keeps its
            // bytes: what the budget gained decides whether to go on.
            if gained >= bytes { gained = available() - start; if gained >= bytes { break } }
            for view in entry.views { giveUpPicture(view) }
            gained += entry.bytes
        }
        return max(0, available() - start)
    }
    /// The view off screen lets go of its picture and asks for it again only
    /// on screen, whether its interest, a package wait or the source cap's
    /// queue holds it.
    private func giveUpPicture(_ view: NodeView) {
        if var item = interests[view.id], item.view === view { park(view.id, &item, view); return }
        if pictureWaits[view.id]?.view() === view { pictureWaits[view.id]?.parked = true }
        if let wait = deferred[view.id], wait.view === view { wait.parked = true }
        letGo(view)
    }
    /// The picture leaves the view: the sublayer's contents and a player's
    /// frames hold its pixels too.
    private func letGo(_ view: NodeView) {
        guard view.raster != nil else { return }
        view.raster = nil; view.applyImageLayer(); AnimatedRasters.shared.attach(view)
        #if os(macOS)
        view.needsDisplay = true
        #else
        view.setNeedsDisplay()
        #endif
    }
}
