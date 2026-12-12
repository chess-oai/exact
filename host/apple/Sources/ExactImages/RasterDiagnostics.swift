import CExact
import ExactKit
import Foundation

/// The loader's state, for the agent: the core's accounting and each
/// view's picture.
extension RasterLoader {
    var diagnostics: [String: Any] {
        let s = exact_raster_stats(id)
        backend.lock.lock(); defer { backend.lock.unlock() }
        let activeRequest = { (interest: Interest) -> UInt64 in
            interest.request != 0 ? interest.request : (interest.want?.peekSubmitted()?.request ?? 0)
        }
        return ["residentBytes": s.resident_bytes, "reservedBytes": s.reserved_bytes, "peakBytes": s.peak_bytes,
            "pinnedBytes": s.pinned_bytes, "coldBytes": s.cold_bytes, "retiringBytes": s.retiring_bytes,
            "running": s.process_running, "sessionRunning": s.running, "ready": s.ready, "deliveryCells": s.delivery_cells,
            "pending": s.pending_jobs, "subscribers": s.subscribers, "coldEntries": s.cold_entries,
            "sources": backend.sources.count, "metadataReads": backend.metadataReads, "decoded": backend.decoded,
            "cancelled": s.cancelled, "sourceLimit": backend.sourceLimit,
            "refusals": backend.refusals, "viewInterests": interests.count, "lastRefusal": Self.refusal(s.last_refusal),
            "images": interests.map { view, interest -> [String: Any] in
                ["view": view, "source": String(interest.source.id), "offeredPixel": interest.offeredPixel,
                 "admittedPixel": interest.requestedPixel, "status": exact_raster_status(id, activeRequest(interest)),
                 "resolutionFallback": interest.requestedPixel > 0 && interest.requestedPixel < interest.offeredPixel ? "budget" : NSNull(),
                 "failure": interest.failure ?? "", "declines": interest.declines, "parked": interest.parked,
                 "held": interest.held, "retries": interest.retries, "retrying": interest.retrying, "pixels": [interest.view?.raster?.image.image.width ?? 0, interest.view?.raster?.image.image.height ?? 0],
                 "color": Self.colorFacts(interest), "timing": timings.stamps(view) ?? NSNull()]
            },
            "lateImages": timings.summary,
            "deferred": interests.values.filter { let req = activeRequest($0); return $0.admissionDeferred || $0.failure != nil || (req != 0 && exact_raster_status(id, req) == 2) }.count,
            "deferredAdmission": deferred.count, "parked": interests.values.filter(\.parked).count,
            "watched": parked.count,
            "scope": "Exact-owned RGBA storage plus conservative thumbnail/conversion reservation; ImageIO internals excluded"]
    }
    /// What the agent sees of a picture's storage (LLP 1100 D12).
    private static func colorFacts(_ interest: Interest) -> [String: Any] {
        let names: [UInt32: String] = [RasterVariant.srgb8: "srgb8", RasterVariant.own8: "own8",
                                       RasterVariant.deep: "deep", RasterVariant.hdr: "hdr", RasterVariant.reduced8: "reduced8"]
        var facts: [String: Any] = ["variant": names[interest.variant] ?? String(interest.variant),
                                    "fallback": interest.variant == RasterVariant.reduced8 ? "budget" : NSNull()]
        if let image = interest.view?.raster?.image.image {
            facts["space"] = image.colorSpace.map(colorSpaceName) ?? "none"
            facts["bitsPerComponent"] = image.bitsPerComponent
            facts["bytesPerPixel"] = image.bitsPerPixel / 8
            if let raster = interest.view?.raster?.image, raster.isHDR { facts["headroom"] = raster.headroom }
            if let layer = interest.view?.imageContentLayer {
                var shown = layer.dynamicRangeFacts
                shown["current"] = (layer.contents as AnyObject?) === image
                facts["layer"] = shown
            }
        }
        return facts
    }
}
